//! Static-linked extension registry for external modules.
//!
//! Public core contains zero proprietary simulation, rendering, or licensing logic.
//! Downstream workspaces register concrete handlers via [`ExtensionRegistry`] and launch
//! the CLI with [`crate::run_cli_with_registry`].

use crate::{
    R, fail,
    gate::GateIssue,
    gpu::gl::{GLuint, Gl},
    json::J,
    math::{M, V},
    model::Model,
};
use std::{
    any::Any,
    cell::RefCell,
    path::Path,
    sync::{Arc, OnceLock},
};

pub const PRO_MODULE_REQUIRED_MSG: &str =
    "PRO_MODULE_REQUIRED: This physics simulation module requires FormFrame Pro.";

pub fn pro_required_error<T>() -> R<T> {
    fail(PRO_MODULE_REQUIRED_MSG)
}

#[derive(Clone, Debug)]
pub struct CustomOpSpec {
    pub op: &'static str,
    pub domain: &'static str,
    pub summary: &'static str,
    pub schema: J,
    pub result_schema: Option<J>,
    pub uses_render_slot: bool,
    pub batch_product: Option<(&'static str, &'static str)>,
}

/// 1. Registers an additional top-level operation (`op`) + its JSON schema into discovery & CLI.
pub trait CustomOpHandler: Send + Sync {
    fn spec(&self) -> CustomOpSpec;
    fn resolve(&self, _job: &mut J, _dir: &Path) -> R<()> {
        Ok(())
    }
    fn execute(&self, job: &J) -> R<J>;
}

#[derive(Clone, Copy, Debug)]
pub struct PhysicsFrameSample {
    pub frame: usize,
    pub time_s: f64,
    pub dt_s: f64,
    pub substep_hz: f64,
}

pub struct PhysicsActorState<'a> {
    pub label: &'a str,
    pub world_verts: &'a [V],
    pub rest_verts: &'a [V],
    pub root_transform: M,
}

#[derive(Clone, Debug, Default)]
pub struct PhysicsStepResult {
    /// Per-actor world-space coupling force / impulse `(actor_index, impulse_world)`.
    pub actor_impulses: Vec<(usize, V)>,
    pub telemetry: Option<J>,
}

pub type WorldTransformFn = Arc<dyn Fn(f64) -> M + Send + Sync>;

/// 2. Registers physics substep / 2-Way FSI / floating-origin actor coupling hooks.
pub trait PhysicsStepHook: Send + Sync {
    fn name(&self) -> &str;
    fn shot_field(&self) -> Option<&str> {
        None
    }
    fn resolve_fields(&self, _job: &mut J, _dir: &Path) -> R<()> {
        Ok(())
    }
    fn validate_framing(&self, _job: &J) -> R<()> {
        Ok(())
    }
    fn validate_score(&self, _job: &J) -> R<()> {
        Ok(())
    }
    fn prepare_actor_anchors(
        &self,
        _job: &J,
        _actor_specs: &[&J],
        actor_labels: &[String],
        _fps: f64,
    ) -> R<Vec<Option<WorldTransformFn>>> {
        Ok(vec![None; actor_labels.len()])
    }
    fn step(
        &self,
        _job: &J,
        _sample: &PhysicsFrameSample,
        _actors: &[PhysicsActorState<'_>],
    ) -> R<PhysicsStepResult> {
        Ok(PhysicsStepResult::default())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenderStage {
    PreOpaque,
    PostVfx,
}

#[derive(Clone, Copy, Debug)]
pub struct RenderViewUniforms {
    pub time: f32,
    pub frame: usize,
    pub width: usize,
    pub height: usize,
    pub focal: f32,
    pub near: f32,
    pub far: f32,
    pub eye: [f64; 3],
    pub view_right: [f32; 3],
    pub view_up: [f32; 3],
    pub view_back: [f32; 3],
    pub key_dir: [f32; 3],
    pub key_color: [f32; 3],
    pub key_intensity: f32,
    pub exposure: f32,
}

pub trait GpuRenderPassState: Send {
    fn stage(&self) -> RenderStage;
    fn draw(
        &self,
        gl: &Gl,
        view: &RenderViewUniforms,
        frame_payload: Option<&dyn Any>,
        empty_vao: GLuint,
    );
    fn destroy(&self, gl: &Gl);
}

pub struct CpuRenderContext<'a> {
    pub view: &'a RenderViewUniforms,
    pub width: usize,
    pub height: usize,
    pub rgb_linear: &'a mut [[f32; 3]],
    pub depth: &'a mut [f32],
}

pub trait PreparedRenderShot: Send + Sync {
    fn stage(&self) -> RenderStage;
    fn create_gpu_state(
        &self,
        gl: &Gl,
        fullscreen_vs: &str,
    ) -> Result<Box<dyn GpuRenderPassState>, String>;
    fn prepare_frame(&self, frame: usize, eye: V) -> Box<dyn Any + Send + Sync>;
    fn render_cpu(&self, _frame: usize, _ctx: &mut CpuRenderContext<'_>) -> R<()> {
        Ok(())
    }
}

/// 3. Injects custom volumetric / raymarched / refraction passes into CPU & OpenGL GPU renderers.
pub trait RenderPassHook: Send + Sync {
    fn name(&self) -> &str;
    fn shot_field(&self) -> &str;
    fn requires_gpu(&self, _job: &J) -> bool {
        false
    }
    fn gpu_required_error(&self) -> String {
        format!("{} requires the GPU renderer (\"renderer\": \"gpu\")", self.shot_field())
    }
    fn resolve_fields(&self, _job: &mut J, _dir: &Path) -> R<()> {
        Ok(())
    }
    fn prepare_shot(&self, job: &J) -> R<Option<Box<dyn PreparedRenderShot>>>;
}

#[derive(Clone, Debug)]
pub struct GateScoreEvent {
    pub name: String,
    pub issue: Option<GateIssue>,
    pub summary: Option<J>,
}

/// 4. Merges domain-specific physics telemetry and QA failures into `score` & Gate reports.
pub trait GateScoreHook: Send + Sync {
    fn name(&self) -> &str;
    fn evaluate(&self, m: &Model, job: &J, fps: f64, frames: usize) -> R<Vec<GateScoreEvent>>;
}

/// Optional CLI subcommand hook (e.g. `formframe auth <KEY>` in private builds).
pub trait CliHook: Send + Sync {
    fn handle_cli(&self, args: &[String]) -> Option<R<()>>;
}

#[derive(Default)]
pub struct ExtensionRegistry {
    ops: Vec<Arc<dyn CustomOpHandler>>,
    physics: Vec<Arc<dyn PhysicsStepHook>>,
    renders: Vec<Arc<dyn RenderPassHook>>,
    gates: Vec<Arc<dyn GateScoreHook>>,
    clis: Vec<Arc<dyn CliHook>>,
}

impl ExtensionRegistry {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn register_op<T: CustomOpHandler + 'static>(&mut self, h: T) -> &mut Self {
        self.ops.push(Arc::new(h));
        self
    }
    pub fn register_physics<T: PhysicsStepHook + 'static>(&mut self, h: T) -> &mut Self {
        self.physics.push(Arc::new(h));
        self
    }
    pub fn register_render<T: RenderPassHook + 'static>(&mut self, h: T) -> &mut Self {
        self.renders.push(Arc::new(h));
        self
    }
    pub fn register_gate<T: GateScoreHook + 'static>(&mut self, h: T) -> &mut Self {
        self.gates.push(Arc::new(h));
        self
    }
    pub fn register_cli<T: CliHook + 'static>(&mut self, h: T) -> &mut Self {
        self.clis.push(Arc::new(h));
        self
    }

    pub fn ops(&self) -> &[Arc<dyn CustomOpHandler>] {
        &self.ops
    }
    pub fn find_op(&self, name: &str) -> Option<&Arc<dyn CustomOpHandler>> {
        self.ops.iter().find(|h| h.spec().op == name)
    }
    pub fn physics_hooks(&self) -> &[Arc<dyn PhysicsStepHook>] {
        &self.physics
    }
    pub fn render_hooks(&self) -> &[Arc<dyn RenderPassHook>] {
        &self.renders
    }
    pub fn gate_hooks(&self) -> &[Arc<dyn GateScoreHook>] {
        &self.gates
    }
    pub fn cli_hooks(&self) -> &[Arc<dyn CliHook>] {
        &self.clis
    }
    pub fn allows_extra_field(&self, field: &str) -> bool {
        self.renders.iter().any(|r| r.shot_field() == field)
            || self
                .physics
                .iter()
                .any(|p| p.shot_field() == Some(field))
    }
}

static GLOBAL_REGISTRY: OnceLock<Arc<ExtensionRegistry>> = OnceLock::new();
thread_local! {
    static TEST_REGISTRY: RefCell<Option<Arc<ExtensionRegistry>>> = const { RefCell::new(None) };
}

pub fn install_global(reg: ExtensionRegistry) {
    let _ = GLOBAL_REGISTRY.set(Arc::new(reg));
}

pub fn current() -> Option<Arc<ExtensionRegistry>> {
    if let Some(r) = TEST_REGISTRY.with(|c| c.borrow().clone()) {
        return Some(r);
    }
    GLOBAL_REGISTRY.get().cloned()
}

pub fn with_test_registry<T>(reg: ExtensionRegistry, f: impl FnOnce() -> T) -> T {
    struct Guard(Option<Arc<ExtensionRegistry>>);
    impl Drop for Guard {
        fn drop(&mut self) {
            TEST_REGISTRY.with(|c| *c.borrow_mut() = self.0.take());
        }
    }
    let prev = TEST_REGISTRY.with(|c| c.borrow_mut().replace(Arc::new(reg)));
    let _g = Guard(prev);
    f()
}

pub(crate) fn is_reserved_pro_op(op: &str) -> bool {
    matches!(
        op,
        "cosmos" | "terra-fsi" | "terra_fsi" | "fsi-2way" | "fsi_2way"
    )
}

pub(crate) fn is_reserved_pro_field(field: &str) -> bool {
    matches!(
        field,
        "cosmos" | "terra_fsi" | "terra-fsi" | "fsi_2way" | "fsi-2way"
    )
}

pub(crate) fn check_community_pro_request(j: &J) -> R<()> {
    if current().is_some() {
        return Ok(());
    }
    if let Ok(op) = j["op"].s()
        && is_reserved_pro_op(op)
    {
        return pro_required_error();
    }
    if let Ok(obj) = j.obj() {
        for (k, v) in obj {
            if is_reserved_pro_field(k) && *v != J::Null {
                return pro_required_error();
            }
        }
    }
    if let Ok(actions) = j["actions"].items() {
        for a in actions {
            if let Ok(steps) = a["steps"].items() {
                for step in steps {
                    check_community_pro_request(step)?;
                }
            }
        }
    }
    if let Ok(cuts) = j["cuts"].items() {
        for cut in cuts {
            check_community_pro_request(cut)?;
        }
    }
    Ok(())
}
