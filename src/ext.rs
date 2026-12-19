//! Static-linked extension registry for external modules.
//!
//! Public core contains zero proprietary simulation, rendering, or licensing logic.
//! Downstream workspaces register concrete handlers via [`ExtensionRegistry`] and launch
//! the CLI with [`crate::run_cli_with_extensions`].

use crate::{
    R,
    contract_types::TunableDomain,
    fail,
    gate::GateIssue,
    gpu::gl::{GLuint, Gl},
    json::{J, obj, st},
    math::{M, V},
    model::Model,
    ops::HookFields,
};
use std::{
    any::Any,
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::{Arc, OnceLock},
};

/// Source compatibility level of the statically linked Rust hooks.
/// Increment on breaking changes. Independent of the JSON schema version.
pub const EXT_API_VERSION: u32 = 1;

/// Contact for availability and module licensing.
pub const PRO_PURCHASE: &str = "skue1004@gmail.com (FormFrame commercial license inquiry)";
/// How a bought key is installed; the command exists only in the FormFrame Pro build.
pub const PRO_INSTALL: &str = "formframe auth <KEY>";

/// A paid FormFrame Pro add-in as the open-core build describes it.
#[derive(Debug)]
pub struct Addin {
    /// License module id, also the `PRO_LICENSE_REQUIRED[<id>]` tag.
    pub id: &'static str,
    pub title: &'static str,
    /// Discovery domain whose `tool domain` card lists it.
    pub domain: &'static str,
    /// What the add-in makes possible, one line.
    pub enables: &'static str,
    /// Job fields (shot / score) the add-in owns.
    pub fields: &'static [&'static str],
    pub ops: &'static [&'static str],
    /// Older names that still route to the add-in.
    pub aliases: &'static [&'static str],
    /// The closest open-core path, one line.
    pub free_alternative: &'static str,
}

pub const ADDINS: &[Addin] = &[
    Addin {
        id: "cosmos",
        title: "Cosmos",
        domain: "lookdev",
        enables: "mutual gravity for orbital flybys, ringed planets, nebulae and black-hole lensing via shot.cosmos or the cosmos op",
        fields: &["cosmos"],
        ops: &["cosmos"],
        aliases: &[],
        free_alternative: "actors[].flight_6dof or motion_6dof for orbits and launches, background, point_lights and bloom for stars, vfx_particles for exhaust (no Cosmos optical layers)",
    },
    Addin {
        id: "terra_fsi",
        title: "Terra FSI",
        domain: "motion",
        enables: "two-way water and body interaction, wind, smoke, fire, deformable cables and fracture via shot.terra_fsi or the terra-fsi op",
        fields: &["terra_fsi"],
        ops: &["terra-fsi"],
        aliases: &["fsi_2way", "fsi-2way"],
        free_alternative: "vfx_fluid_2d, vfx_particles, wind, cloth_sway and spring_chains in shot (one-way: the scene does not push back)",
    },
];

/// CLI-only content stays out of the job schema, shot controls and batch guards.
pub const SHORTFORM: Addin = Addin {
    id: "shortform",
    title: "Shortform",
    domain: "motion",
    enables: "four production guides for interior blocking, motion setup, lighting cues and multi-cut continuity. Requires a Pro build with the guides bundled and shortform entitlement",
    fields: &[],
    ops: &[],
    aliases: &[],
    free_alternative: "direct the same shots manually with Core camera, motion, lighting and cut controls",
};

impl Addin {
    /// The paragraph a user sees: what the add-in adds, where to buy it, how to install, the free path.
    /// Pro license errors (`PRO_MODULE_NOT_ENTITLED`, `PRO_LICENSE_EXPIRED`, ...) append the same text.
    pub fn offer(&self) -> String {
        format!(
            "The paid {} add-in ({}, FormFrame Pro) adds {}. Availability and licensing: {PRO_PURCHASE}. Install a key with `{PRO_INSTALL}` in the FormFrame Pro build. Free alternative: {}.",
            self.title, self.id, self.enables, self.free_alternative
        )
    }
    /// Op and field names match in either role (`terra_fsi` as an op, `terra-fsi` as a field).
    fn owns(&self, name: &str) -> bool {
        self.fields.contains(&name) || self.ops.contains(&name) || self.aliases.contains(&name)
    }
    fn installed(&self, reg: &ExtensionRegistry) -> bool {
        self.fields.iter().any(|f| reg.allows_extra_field(f))
            || self.ops.iter().any(|op| reg.find_op(op).is_some())
    }
}

/// The add-in that owns a job op or field name (`cosmos`, `terra-fsi`, `fsi_2way`, ...).
pub fn addin_for(name: &str) -> Option<&'static Addin> {
    ADDINS.iter().find(|a| a.owns(name))
}

/// The add-in behind `name` when this build does not register it.
pub(crate) fn missing_addin(name: &str) -> Option<&'static Addin> {
    let a = addin_for(name)?;
    let reg = current();
    (!reg.is_some_and(|r| a.installed(&r))).then_some(a)
}

#[test]
fn shortform_is_paid_cli_content_only() {
    assert!(addin_for(SHORTFORM.id).is_none());
    assert!(addin_for("playbook").is_none());
    let index = crate::discovery::index().unwrap();
    assert!(index["addins"].s().unwrap().contains("shortform=Shortform"));
    let result = crate::discovery::search(&["숏폼".into()], None, 1).unwrap();
    assert_eq!(result["cli"], st("formframe playbook list"));
    assert!(result["ops"].items().unwrap().is_empty());
    assert!(result["fields"].items().unwrap().is_empty());
}

/// `PRO_LICENSE_REQUIRED[<id>]: ...` for a paid op or field `name` this build cannot run.
pub fn pro_required_error<T>(addin: &Addin, name: &str) -> R<T> {
    fail(&format!(
        "PRO_LICENSE_REQUIRED[{}]: '{name}' needs a FormFrame Pro license. {}",
        addin.id,
        addin.offer()
    ))
}

/// One extension preset family for `tool preset`, in the bundle shape of the built-in families.
#[derive(Clone, Debug)]
pub struct PresetFamilySpec {
    /// `tool preset <id>`; must differ from the built-in family ids (those win).
    pub id: &'static str,
    /// Job field the names go into.
    pub field: &'static str,
    pub summary: &'static str,
    pub presets: Vec<PresetSpec>,
}

#[derive(Clone, Debug)]
pub struct PresetSpec {
    pub name: String,
    pub description: String,
    /// The fields the name stands for, printed as `fields` by `tool preset <family> <name>`.
    pub fields: J,
}

#[derive(Clone, Debug)]
pub struct CustomOpSpec {
    pub op: &'static str,
    /// A core domain id or a new domain listed after core domains in tool index.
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

    /// Optional quality and speed patches, each replacing only the returned job fields.
    fn recommendations(&self, _job: &J) -> Option<(J, J)> {
        None
    }
    fn resolve(&self, _job: &mut J, _dir: &Path) -> R<()> {
        Ok(())
    }
    fn execute(&self, job: &J) -> R<J>;
    /// Dry-run estimate of this op's job, like [`RenderPassHook::cost`]; it lands in the plan as
    /// `cost.<op>`, built with [`crate::cost::entry`] for the shared warning rule.
    fn cost(&self, _job: &J) -> R<Option<J>> {
        Ok(None)
    }
    /// Preset families this module adds to `tool preset` (names, descriptions, expanded fields).
    fn presets(&self) -> Vec<PresetFamilySpec> {
        Vec::new()
    }
}

/// 2. Expands a shot field into core scene fields (`terrain`, `instances`, `actors`, materials) before any frame is evaluated.
pub trait SceneSynthesisHook: Send + Sync {
    fn name(&self) -> &str;
    fn shot_field(&self) -> &str;
    fn resolve_fields(&self, _job: &mut J, _dir: &Path) -> R<()> {
        Ok(())
    }
    /// Submit-time check of `job[shot_field()]` (shot jobs only, field present).
    fn validate(&self, _job: &J) -> R<()> {
        Ok(())
    }
    /// Runs once per shot on a private copy of the job when `job[shot_field()]` is set.
    fn synthesize(&self, job: &mut J) -> R<()>;
}

#[derive(Clone, Copy, Debug)]
pub struct PhysicsFrameSample {
    pub frame: usize,
    /// Shot clock (time_scale_keys and hitstops applied), the time actors move on.
    pub time_s: f64,
    /// Shot-clock time since the previous frame: 0 during a hitstop, half a frame at scale 0.5.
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
    /// Lands in the shot result as `telemetry.<hook name>[] = {"frame": f, "data": telemetry}`.
    pub telemetry: Option<J>,
}

pub type WorldTransformFn = Arc<dyn Fn(f64) -> M + Send + Sync>;
pub type ActorPoseFn = Arc<dyn Fn(f64, &Model, &mut crate::model::World, M) + Send + Sync>;
pub type AirFlowFn = Arc<dyn Fn(f64, V) -> V + Send + Sync>;

/// Actor-clock samples after staging, animation, script, IK and secondary motion.
pub struct PhysicsMotion {
    pub model: Arc<Model>,
    pub frames: Vec<(crate::model::World, M)>,
    pub skin: Vec<Vec<V>>,
}

#[derive(Default)]
pub struct PhysicsBinding {
    pub correction: Option<WorldTransformFn>,
    pub pose: Option<ActorPoseFn>,
    pub air: Option<AirFlowFn>,
}

#[derive(Default)]
pub struct PreparedMotion {
    pub actors: Vec<PhysicsBinding>,
    pub render: Option<Arc<dyn PreparedRenderShot>>,
}

thread_local! {
    static MOTION: RefCell<Option<Vec<Arc<PhysicsMotion>>>> = const { RefCell::new(None) };
}

pub fn physics_motion(index: usize) -> Option<Arc<PhysicsMotion>> {
    MOTION.with_borrow(|cast| cast.as_ref()?.get(index).cloned())
}

pub(crate) fn with_motion<T>(cast: Vec<Arc<PhysicsMotion>>, f: impl FnOnce() -> T) -> T {
    struct Restore(Option<Vec<Arc<PhysicsMotion>>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            MOTION.replace(self.0.take());
        }
    }
    let _restore = Restore(MOTION.replace(Some(cast)));
    f()
}

pub fn actor_time(job: &J, output_s: f64) -> R<f64> {
    Ok(crate::vfx::Clock::from_job(job)?.at(output_s))
}

/// Solves a declarative `flight_6dof` block in memory (f64 RK4 + 2-stage shooting) and returns
/// its rigid world transform track, the solved samples (velocity, mass, throttle; read by
/// `trajectory_out`) and solve time in ms. Core `actors[].flight_6dof` and Pro `cosmos.flight`
/// share this one engine; no keyframe files are written.
pub fn flight_anchor(
    spec: &J,
) -> R<(
    WorldTransformFn,
    Arc<crate::dynamics::flight_trajectory::InMemoryFlightTrack>,
    f64,
)> {
    use crate::dynamics::flight_trajectory::{parse_flight_spec, solve_flight_trajectory};
    let t0 = std::time::Instant::now();
    let track = Arc::new(solve_flight_trajectory(&parse_flight_spec(spec)?)?);
    let ms = t0.elapsed().as_secs_f64() * 1e3;
    let anchor = track.clone();
    Ok((Arc::new(move |t| anchor.transform_at(t)), track, ms))
}

/// World-space air velocity (m/s). Debug must include every parameter affecting
/// the sample because the particle solver uses it in its bake cache key.
pub trait ParticleWind: Send + Sync + std::fmt::Debug {
    fn velocity(&self, actor_s: f64, pos: V) -> V;
}

/// 3. Registers physics substep / 2-Way FSI / floating-origin actor coupling hooks.
pub trait PhysicsStepHook: Send + Sync {
    fn name(&self) -> &str;
    /// A wind profile for airborne VFX without their own explicit wind.
    fn particle_wind(&self, _job: &J) -> R<Option<Arc<dyn ParticleWind>>> {
        Ok(None)
    }
    /// Baked events in actor seconds, named CODE or CODE:target.
    fn event_marks(&self, _job: &J, _fps: f64) -> R<Vec<(String, f64)>> {
        Ok(Vec::new())
    }
    /// Full-motion solvers run once after pose evaluation instead of stepping again on output frames.
    fn uses_motion(&self) -> bool {
        false
    }
    /// Anchor providers can skip the full per-frame skinning and step pass.
    fn anchors_only(&self) -> bool {
        false
    }
    fn skin_budget(&self, _job: &J, _actor: usize) -> usize {
        0
    }
    fn prepare_motion(&self, _job: &J, _labels: &[String], _fps: f64) -> R<PreparedMotion> {
        Ok(PreparedMotion::default())
    }
    /// Per-actor mass for a returned world impulse in N·s. The default is a unit-mass actor.
    fn mass_kg(&self, _actor: usize) -> f64 {
        1.
    }
    fn shot_field(&self) -> Option<&str> {
        None
    }
    fn resolve_fields(&self, _job: &mut J, _dir: &Path) -> R<()> {
        Ok(())
    }
    /// Submit-time check of a shot job this hook steps (`shot_field()` is `None` or set).
    fn validate(&self, _job: &J) -> R<()> {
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
    /// Called once per shot frame, in frame order, before rendering (GPU and CPU alike), when
    /// `shot_field()` is `None` or set in the job.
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
    /// Before meshes: the background layer (see [`PreparedRenderShot::draws_background`]).
    PreOpaque,
    PostVfx,
}

#[derive(Clone, Copy, Debug)]
pub struct RenderViewUniforms {
    /// VFX clock: time_scale_keys applied, hitstops not (as for vfx_particles); the actors'
    /// clock is [`PhysicsFrameSample::time_s`].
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
    /// Opt-in to `volumetric_scale`: the pass then draws into a reduced-res premultiplied RGBA
    /// target (scaled `width`/`height`/`focal`, min/max-downsampled depth bound) that is
    /// bilateral-upsampled over the scene. Passes that read the scene color must keep `false`.
    fn supports_reduced_res(&self) -> bool {
        false
    }
}

pub struct CpuRenderContext<'a> {
    pub view: &'a RenderViewUniforms,
    pub width: usize,
    pub height: usize,
    pub rgb_linear: &'a mut [[f32; 3]],
    pub depth: &'a mut [f32],
}

/// What an extension pass sees of one frame, the same on the GPU and CPU renderers.
pub struct FrameSample<'a> {
    pub frame: usize,
    /// Simulation time `clock.at(frame / fps)`: the clock actors move on, so it follows
    /// `time_scale_keys` and `hitstops`.
    pub time_s: f64,
    pub eye: V,
    /// `(label, world transform)` of every actor at `time_s`, in `actors[]` order (f64).
    pub actors: &'a [(&'a str, M)],
}

pub trait PreparedRenderShot: Send + Sync {
    /// World-space air velocity (m/s) at the ink sheet, sampled on the actor clock.
    fn fluid_air(&self, _actor_s: f64, _p: V) -> Option<V> {
        None
    }

    /// Events from the actual motion bake, in actor frames. Avoid a second solve or a truncated report.
    fn physics_events(&self, _emit: &mut dyn FnMut(&str, &str, usize, V)) {}

    fn stage(&self) -> RenderStage;
    fn create_gpu_state(
        &self,
        gl: &Gl,
        fullscreen_vs: &str,
    ) -> Result<Box<dyn GpuRenderPassState>, String>;
    fn prepare_frame(&self, s: &FrameSample<'_>) -> Box<dyn Any + Send + Sync>;
    fn render_cpu(&self, _s: &FrameSample<'_>, _ctx: &mut CpuRenderContext<'_>) -> R<()> {
        Ok(())
    }
    /// Called once after the shot rendered; the object is merged into the shot result
    /// (see [`merge_fragment`]: `warnings` append, object values such as `cost` merge one level).
    fn report(&self) -> Option<J> {
        None
    }
    /// Whether this pass paints the background: every pixel, scene-referred radiance already
    /// times `view.exposure`. The first such pass owns the shot background (`result.background_source`
    /// `extension:<shot field>`): the core sky, backdrop and floor are not drawn, the depth it writes
    /// still hides meshes behind its solids, and the film treats every pixel no mesh covers as sky
    /// (tonemapped; no fog, haze, AO or exposure). By default a PreOpaque pass draws the background.
    fn draws_background(&self) -> bool {
        self.stage() == RenderStage::PreOpaque
    }
}

/// 4. Injects custom volumetric / raymarched / refraction passes into CPU & OpenGL GPU renderers.
pub trait RenderPassHook: Send + Sync {
    fn name(&self) -> &str;
    fn shot_field(&self) -> &str;
    fn requires_gpu(&self, _job: &J) -> bool {
        false
    }
    fn gpu_required_error(&self) -> String {
        format!(
            "{} requires the GPU renderer (\"renderer\": \"gpu\")",
            self.shot_field()
        )
    }
    fn resolve_fields(&self, _job: &mut J, _dir: &Path) -> R<()> {
        Ok(())
    }
    /// Submit-time check of `job[shot_field()]` (shot jobs only, field present).
    fn validate(&self, _job: &J) -> R<()> {
        Ok(())
    }
    fn prepare_shot(&self, job: &J) -> R<Option<Box<dyn PreparedRenderShot>>>;
    /// Dry-run estimate, called only when `job[shot_field()]` is set; it lands in the plan as
    /// `cost.<name()>`, next to the core entries (e.g. `{"steps":n,"samples":n}`).
    fn cost(&self, _job: &J) -> R<Option<J>> {
        Ok(None)
    }
    /// GLSL this pass compiles, if any; it is shader-checked and reflected before the GPU starts.
    fn glsl_source(&self) -> Option<&str> {
        None
    }
    /// Declared tuning surface; the default declares nothing, so params are inferred from the GLSL / job.
    fn tunable(&self) -> &dyn TunableDomain {
        &InferredDomain
    }
}

/// Zero-declaration domain: every hook binds to it until it declares its own params / masks.
pub struct InferredDomain;
impl TunableDomain for InferredDomain {}

#[derive(Clone, Debug)]
pub struct GateScoreEvent {
    pub name: String,
    pub issue: Option<GateIssue>,
    pub summary: Option<J>,
}

/// 5. Merges domain-specific physics telemetry and QA failures into `score` & Gate reports.
pub trait GateScoreHook: Send + Sync {
    fn name(&self) -> &str;
    fn evaluate(&self, m: &Model, job: &J, fps: f64, frames: usize) -> R<Vec<GateScoreEvent>>;
}

/// Optional CLI subcommand hook (e.g. `formframe auth <KEY>` in private builds).
pub trait CliHook: Send + Sync {
    fn handle_cli(&self, args: &[String]) -> Option<R<()>>;
}

pub(crate) type BatchGuard = fn(&J, Option<&J>) -> R<Vec<String>>;

#[derive(Default)]
pub struct ExtensionRegistry {
    pub(crate) batch_guard: Option<BatchGuard>,
    ops: Vec<Arc<dyn CustomOpHandler>>,
    scenes: Vec<Arc<dyn SceneSynthesisHook>>,
    physics: Vec<Arc<dyn PhysicsStepHook>>,
    renders: Vec<Arc<dyn RenderPassHook>>,
    gates: Vec<Arc<dyn GateScoreHook>>,
    clis: Vec<Arc<dyn CliHook>>,
    /// [`job_schema`] of this registry, built on first use.
    schema: OnceLock<RegisteredSchema>,
    op_identity: OnceLock<u64>,
}

struct RegisteredSchema {
    job: Arc<J>,
    results: BTreeMap<&'static str, bool>,
}

impl ExtensionRegistry {
    pub fn new() -> Self {
        Self::default()
    }
    /// With no result, return extra input files for the step digest. With a cached
    /// result, verify the current caller may reuse it, returning an error on denial.
    pub fn register_batch_guard(&mut self, guard: BatchGuard) -> &mut Self {
        self.batch_guard = Some(guard);
        self
    }
    pub fn register_op<T: CustomOpHandler + 'static>(&mut self, h: T) -> &mut Self {
        self.op_identity.take();
        self.ops.push(Arc::new(h));
        self
    }
    pub fn register_scene<T: SceneSynthesisHook + 'static>(&mut self, h: T) -> &mut Self {
        self.scenes.push(Arc::new(h));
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
    /// Clients must not submit a newly discovered operation to an older daemon.
    pub(crate) fn op_identity(&self) -> u64 {
        use crate::contract_types::fnv1a64;
        *self.op_identity.get_or_init(|| {
            self.op_specs().fold(1, |id: u64, spec| {
                id.rotate_left(1)
                    ^ fnv1a64(spec.op.as_bytes())
                    ^ fnv1a64(spec.schema.dump().as_bytes())
            })
        })
    }
    /// Discovery and validation must use the first registration, just like find_op.
    pub(crate) fn op_specs(&self) -> impl Iterator<Item = CustomOpSpec> + '_ {
        let mut seen = BTreeSet::new();
        self.ops
            .iter()
            .map(|h| h.spec())
            .filter(move |spec| seen.insert(spec.op))
    }
    pub fn scene_hooks(&self) -> &[Arc<dyn SceneSynthesisHook>] {
        &self.scenes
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
            || self.scenes.iter().any(|s| s.shot_field() == field)
            || self.physics.iter().any(|p| p.shot_field() == Some(field))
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

/// The job schema this build accepts. Validation, `tool describe`, `tool template` and `tool domain`
/// all read this one schema: the core schema, plus [`merge_schema`] of the registry when there is one.
pub fn job_schema() -> Arc<J> {
    match current() {
        Some(reg) => reg.schema.get_or_init(|| merge_schema(&reg)).job.clone(),
        None => crate::discovery::core_schema().clone(),
    }
}

// None for a built-in op, Some(false) for an override with no published result.
pub(crate) fn extension_has_result(op: &str) -> Option<bool> {
    let reg = current()?;
    reg.schema
        .get_or_init(|| merge_schema(&reg))
        .results
        .get(op)
        .copied()
}

/// The core schema plus each extension op as `$defs/op_<op>` (and `result_<op>`, a `oneOf` entry)
/// with its own `$defs` hoisted as `<op>.<name>` so they never meet a core def and the `dry_run` key
/// the server plans for every op, then each extension shot field on the core ops whose
/// [`HookFields`] take it (an existing core field keeps its schema).
fn merge_schema(reg: &ExtensionRegistry) -> RegisteredSchema {
    let mut s = crate::discovery::schema().clone();
    let mut results = BTreeMap::new();
    for spec in reg.op_specs() {
        let op = spec.op;
        results.insert(op, spec.result_schema.is_some());
        let (mut def, mut result) = (spec.schema, spec.result_schema);
        let own = match &mut def {
            J::Obj(m) => {
                if let Some(J::Obj(p)) = m.get_mut("properties") {
                    p.entry("dry_run".into())
                        .or_insert_with(|| obj([("type", st("boolean"))]));
                }
                m.remove("$defs")
            }
            _ => None,
        };
        if let Some(J::Obj(own)) = own {
            let names: BTreeSet<String> = own.keys().cloned().collect();
            for (name, mut d) in own {
                rename_refs(&mut d, op, &names);
                s["$defs"][format!("{op}.{name}").as_str()] = d;
            }
            rename_refs(&mut def, op, &names);
            if let Some(r) = &mut result {
                rename_refs(r, op, &names);
            }
        }
        s["$defs"][format!("op_{op}").as_str()] = def;
        if let Some(r) = result {
            s["$defs"][format!("result_{op}").as_str()] = r;
        }
        let entry = obj([("$ref", st(&format!("#/$defs/op_{op}")))]);
        if let J::Arr(one_of) = &mut s["oneOf"]
            && !one_of.contains(&entry)
        {
            one_of.push(entry);
        }
    }
    let physics: Vec<&str> = reg.physics.iter().filter_map(|h| h.shot_field()).collect();
    let scene: Vec<&str> = reg.scenes.iter().map(|h| h.shot_field()).collect();
    let render: Vec<&str> = reg.renders.iter().map(|h| h.shot_field()).collect();
    let schemas: std::collections::BTreeMap<&str, J> = physics
        .iter()
        .chain(&scene)
        .chain(&render)
        .map(|&f| (f, field_schema(&s, reg, f)))
        .collect();
    for d in crate::ops::OPS {
        let takes = match d.hook_fields {
            HookFields::None => continue,
            HookFields::Physics => physics.clone(),
            HookFields::PhysicsScene => [&physics[..], &scene[..]].concat(),
            HookFields::All => [&physics[..], &scene[..], &render[..]].concat(),
        };
        // an extension op of the same name replaced this def above
        if results.contains_key(d.name) {
            continue;
        }
        if let J::Obj(props) = &mut s["$defs"][format!("op_{}", d.name).as_str()]["properties"] {
            for f in takes {
                props
                    .entry(f.to_owned())
                    .or_insert_with(|| schemas[f].clone());
            }
        }
    }
    RegisteredSchema {
        job: Arc::new(s),
        results,
    }
}

/// What extension shot field `f` takes: the object of the registered op named `f` or of the add-in
/// that owns `f` (`terra_fsi` -> `terra-fsi`), without what only a standalone job has (`op`,
/// `dry_run`, `required`); free-form when no op describes it.
fn field_schema(s: &J, reg: &ExtensionRegistry, f: &str) -> J {
    let owner = std::iter::once(f)
        .chain(addin_for(f).map_or(&[][..], |a| a.ops).iter().copied())
        .find(|op| reg.find_op(op).is_some());
    let Some(op) = owner else {
        return obj([(
            "description",
            st(&format!(
                "free-form: read by the extension that registered '{f}', which publishes no schema for it"
            )),
        )]);
    };
    // shortcut: op-only fields (fps, output_mode, ...) stay listed; upgrade when a hook can publish
    // the schema of its own field
    let mut def = s["$defs"][format!("op_{op}").as_str()].clone();
    if let J::Obj(m) = &mut def {
        if let Some(J::Obj(p)) = m.get_mut("properties") {
            p.remove("op");
            p.remove("dry_run");
        }
        m.remove("required");
        let about = m
            .get("description")
            .and_then(|d| d.s().ok())
            .unwrap_or_default();
        let about = format!(
            "{about} The fields of the {op} op without `op`: formframe tool describe --op {op}"
        );
        m.insert("description".into(), st(about.trim_start()));
    }
    def
}

/// Points `#/$defs/<name>` at the hoisted `<op>.<name>` for each of the extension's own def names.
fn rename_refs(v: &mut J, op: &str, names: &BTreeSet<String>) {
    match v {
        J::Arr(items) => items.iter_mut().for_each(|x| rename_refs(x, op, names)),
        J::Obj(m) => {
            for (k, x) in m.iter_mut() {
                match x {
                    J::Str(r) if k == "$ref" => {
                        if let Some(name) = r.strip_prefix("#/$defs/")
                            && names.contains(name)
                        {
                            let hoisted = format!("#/$defs/{op}.{name}");
                            *r = hoisted;
                        }
                    }
                    _ => rename_refs(x, op, names),
                }
            }
        }
        _ => {}
    }
}

/// Folds one extension fragment into a core result object (shot result or dry-run plan):
/// `warnings` entries append after the core ones, an object merges one level into the core object
/// of the same key (`cost`, `telemetry`), a new key is added. A key that would replace a core value
/// is dropped with a warning, so an extension never rewrites what the core reported.
pub(crate) fn merge_fragment(result: &mut J, source: &str, fragment: J) -> R<()> {
    let J::Obj(fields) = fragment else {
        result["warnings"].push(st(&format!(
            "extension {source}: result fragment is not a JSON object; dropped"
        )))?;
        return Ok(());
    };
    let mut clashes = Vec::new();
    for (k, v) in fields {
        if v == J::Null {
            continue;
        }
        match (k == "warnings", &mut result[k.as_str()], v) {
            (true, slot @ (J::Null | J::Arr(_)), J::Arr(items)) => {
                for w in items {
                    slot.push(w)?;
                }
            }
            (true, _, _) => clashes.push(k),
            (_, slot @ J::Null, v) => *slot = v,
            (_, J::Obj(dst), J::Obj(src)) => {
                for (sk, sv) in src {
                    match dst.entry(sk) {
                        std::collections::btree_map::Entry::Occupied(entry) => {
                            clashes.push(format!("{k}.{}", entry.key()));
                        }
                        std::collections::btree_map::Entry::Vacant(entry) => {
                            entry.insert(sv);
                        }
                    }
                }
            }
            _ => clashes.push(k),
        }
    }
    for c in clashes {
        result["warnings"].push(st(&format!(
            "extension {source}: '{c}' would replace a core result value; dropped"
        )))?;
    }
    Ok(())
}

/// Dry-run `cost` of an extension op's job (`cost.<op>`) and of every render hook whose field is set
/// (`cost.<hook name>`), merged into `plan`.
pub(crate) fn merge_hook_costs(job: &J, plan: &mut J) -> R<()> {
    let Some(reg) = current() else {
        return Ok(());
    };
    if let Some(h) = reg.find_op(job["op"].s()?)
        && let Some(c) = h.cost(job)?
    {
        crate::cost::attach(plan, vec![(h.spec().op, c)]);
    }
    for h in reg.render_hooks() {
        if job[h.shot_field()] != J::Null
            && let Some(c) = h.cost(job)?
        {
            // the core cost format and warning rule apply to extension entries too
            crate::cost::attach(plan, vec![(h.name(), c)]);
        }
    }
    Ok(())
}

/// Applies every registered scene hook whose field is set; `None` when nothing was synthesized.
pub(crate) fn synthesize_scene(j: &J) -> R<Option<J>> {
    let Some(reg) = current() else {
        return Ok(None);
    };
    let mut out: Option<J> = None;
    for h in reg.scene_hooks() {
        if out.as_ref().unwrap_or(j)[h.shot_field()] != J::Null {
            h.synthesize(out.get_or_insert_with(|| j.clone()))?;
        }
    }
    Ok(out)
}

/// Only operation names and top-level shot/score controls can refer to the retired product.
/// Other appearances of "world" (coordinate spaces, nested data) are independent.
pub(crate) fn check_addin(name: &str, field_of: Option<&str>) -> R<()> {
    if name == "world" && matches!(field_of, None | Some("shot" | "score")) {
        return fail(
            "WORLD_RETIRED: World was retired. Remove the world op or field. Use shot.terrain, shot.instances and shot.actors, or load an existing GLB with shot.model.",
        );
    }
    if let Some(addin) = missing_addin(name) {
        return pro_required_error(addin, name);
    }
    Ok(())
}

pub(crate) fn check_community_pro_request(j: &J) -> R<()> {
    let op = j["op"].s().unwrap_or_default();
    check_addin(op, None)?;
    if let Ok(fields) = j.obj() {
        for (k, v) in fields {
            if *v != J::Null {
                check_addin(k, Some(op))?;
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
