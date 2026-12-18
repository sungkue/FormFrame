use crate::model::Model;
use crate::{R, json::*};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Clone, Copy)]
pub struct OpMeta {
    pub uses_render_slot: bool,
    pub needs_ffmpeg_hash: bool,
    // the op runs an external tool whose binary belongs in the batch cache key
    pub needs_tool_hash: bool,
    pub batch_product: Option<(&'static str, &'static str)>,
    pub metrics_sidecar: Sidecar,
}

// `<output>.metrics.json`, scored right after the op writes its clip
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Sidecar {
    None,
    Always,
    // only when the job or its batch action supplies `config`
    WithConfig,
}

pub type Load<'a> = &'a dyn Fn(&Path) -> R<Arc<Model>>;

// `preview`: a dry run returns the op's result, not only a plan
pub enum Exec {
    Job {
        run: fn(&J) -> R<J>,
        preview: bool,
    },
    Loader(fn(&J, Load<'_>) -> R<J>),
    Model(ModelExec),
    // needs the server's model cache or transaction log
    Runtime {
        run: fn(&crate::server::Runtime, &J) -> R<J>,
        preview: bool,
    },
    // run by the server itself
    Batch,
    JobControl,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CamerasOut {
    None,
    // job.cameras is written, not read; batch places it beside the product
    Field,
    // the product is the camera file
    Product,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MotionEdit {
    None,
    Edit,
    // the saved motion is compared against job.source_clip
    FromSourceClip,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum HookFields {
    None,
    Physics,
    // scene fields are synthesized by shot and read by score's gate hooks
    PhysicsScene,
    All,
}

pub struct ModelExec {
    pub run: fn(&Model, &J) -> R<J>,
    pub preview: bool,
    // `mode` value that makes the op read-only
    pub analysis_mode: Option<&'static str>,
    // `mode` value, also the default, that the model resolves to `analysis_mode` or to a writing mode
    pub model_decides_mode: Option<&'static str>,
    pub motion: MotionEdit,
}

impl ModelExec {
    pub fn is_analysis(&self, mode: &J) -> bool {
        self.analysis_mode.is_some_and(|v| mode.s().ok() == Some(v))
    }
}

const fn model(run: fn(&Model, &J) -> R<J>) -> ModelExec {
    ModelExec {
        run,
        preview: false,
        analysis_mode: None,
        model_decides_mode: None,
        motion: MotionEdit::None,
    }
}

pub struct OpDef {
    pub name: &'static str,
    pub domain: &'static str,
    pub meta: OpMeta,
    pub exec: Exec,
    pub fast: bool,
    pub compact_flag: bool,
    pub batch_defaults: &'static [&'static str],
    pub check: Option<fn(&J) -> R<()>>,
    pub pre_run_check: Option<fn(&J) -> R<()>>,
    pub hook_fields: HookFields,
    pub cameras: CamerasOut,
}

impl OpMeta {
    pub const NONE: OpMeta = OpMeta {
        uses_render_slot: false,
        needs_ffmpeg_hash: false,
        needs_tool_hash: false,
        batch_product: None,
        metrics_sidecar: Sidecar::None,
    };
}

impl Default for OpMeta {
    fn default() -> Self {
        Self::NONE
    }
}

const fn row(name: &'static str, domain: &'static str, exec: Exec) -> OpDef {
    OpDef {
        name,
        domain,
        meta: OpMeta::NONE,
        exec,
        fast: false,
        compact_flag: false,
        batch_defaults: &[],
        check: None,
        pre_run_check: None,
        hook_fields: HookFields::None,
        cameras: CamerasOut::None,
    }
}
pub static OPS: &[OpDef] = &[
    OpDef {
        meta: OpMeta {
            batch_product: Some(("assets", "glb")),
            ..OpMeta::NONE
        },
        compact_flag: true,
        check: Some(crate::modeler::check_shot_camera),
        ..row(
            "make-model",
            "modeling",
            Exec::Job {
                run: crate::modeler::execute,
                preview: true,
            },
        )
    },
    OpDef {
        meta: OpMeta {
            uses_render_slot: true,
            batch_product: Some(("assets", "glb")),
            ..OpMeta::NONE
        },
        compact_flag: true,
        ..row(
            "mesh-polish",
            "modeling",
            Exec::Model(model(crate::mesh_polish::execute)),
        )
    },
    OpDef {
        meta: OpMeta {
            uses_render_slot: true,
            needs_tool_hash: true,
            batch_product: Some(("assets", "glb")),
            ..OpMeta::NONE
        },
        ..row(
            "retopo",
            "modeling",
            Exec::Model(model(crate::retopo::execute)),
        )
    },
    OpDef {
        meta: OpMeta {
            uses_render_slot: true,
            needs_ffmpeg_hash: true,
            batch_product: Some(("assets", "glb")),
            ..OpMeta::NONE
        },
        // a batch `@step` value is checked when the step runs
        pre_run_check: Some(|j| {
            if crate::batch::dependencies(j).is_empty() {
                crate::bake::pre_run(j)
            } else {
                Ok(())
            }
        }),
        ..row(
            "bake-maps",
            "modeling",
            Exec::Loader(|j, load| crate::bake::execute(j, load)),
        )
    },
    OpDef {
        meta: OpMeta {
            uses_render_slot: true,
            batch_product: Some(("clip", "glb")),
            ..OpMeta::NONE
        },
        ..row(
            "assemble",
            "modeling",
            Exec::Loader(|j, load| crate::assemble::execute(j, load)),
        )
    },
    OpDef {
        fast: true,
        compact_flag: true,
        batch_defaults: &["output_mode", "max_issues"],
        ..row(
            "mesh-qa",
            "modeling",
            Exec::Model(ModelExec {
                preview: true,
                ..model(crate::mesh_qa::execute)
            }),
        )
    },
    OpDef {
        meta: OpMeta {
            uses_render_slot: true,
            needs_ffmpeg_hash: true,
            ..OpMeta::NONE
        },
        compact_flag: true,
        batch_defaults: &["output_mode", "max_issues"],
        ..row(
            "shape-diff",
            "modeling",
            Exec::Model(model(crate::shape_diff::execute)),
        )
    },
    OpDef {
        meta: OpMeta {
            batch_product: Some(("assets", "glb")),
            ..OpMeta::NONE
        },
        batch_defaults: &["output_mode", "max_issues"],
        ..row(
            "rig",
            "rigging",
            Exec::Model(ModelExec {
                preview: true,
                analysis_mode: Some("qa_only"),
                // a skinned model keeps its rig (qa_only); an unskinned one is bound
                model_decides_mode: Some("auto"),
                ..model(crate::autorig::execute)
            }),
        )
    },
    OpDef {
        fast: true,
        compact_flag: true,
        ..row(
            "inspect",
            "rigging",
            Exec::Runtime {
                run: crate::server::Runtime::inspect,
                preview: true,
            },
        )
    },
    OpDef {
        fast: true,
        ..row(
            "sync-check",
            "motion",
            Exec::Job {
                run: crate::stages::sync,
                preview: true,
            },
        )
    },
    row(
        "triangulate",
        "motion",
        Exec::Job {
            run: crate::multiview::triangulate,
            preview: true,
        },
    ),
    row(
        "contact-detect",
        "motion",
        Exec::Job {
            run: crate::stages::clean,
            preview: true,
        },
    ),
    row(
        "mirror-fix",
        "motion",
        Exec::Job {
            run: crate::stages::clean,
            preview: true,
        },
    ),
    OpDef {
        fast: true,
        ..row(
            "game-timing",
            "motion",
            Exec::Job {
                run: crate::stages::timing,
                preview: true,
            },
        )
    },
    OpDef {
        meta: OpMeta {
            batch_product: Some(("clip", "glb")),
            metrics_sidecar: Sidecar::Always,
            ..OpMeta::NONE
        },
        batch_defaults: &["config", "thresholds"],
        ..row(
            "retarget",
            "motion",
            Exec::Model(ModelExec {
                motion: MotionEdit::Edit,
                ..model(crate::motion::retarget)
            }),
        )
    },
    OpDef {
        meta: OpMeta {
            needs_ffmpeg_hash: true,
            batch_product: Some(("clip", "glb")),
            metrics_sidecar: Sidecar::Always,
            ..OpMeta::NONE
        },
        ..row(
            "align",
            "motion",
            Exec::Model(ModelExec {
                motion: MotionEdit::FromSourceClip,
                ..model(crate::reference::align)
            }),
        )
    },
    OpDef {
        meta: OpMeta {
            batch_product: Some(("clip", "glb")),
            metrics_sidecar: Sidecar::Always,
            ..OpMeta::NONE
        },
        ..row(
            "root-motion",
            "motion",
            Exec::Model(ModelExec {
                preview: true,
                analysis_mode: Some("extract"),
                motion: MotionEdit::FromSourceClip,
                ..model(crate::stages::root)
            }),
        )
    },
    OpDef {
        meta: OpMeta {
            batch_product: Some(("clip", "glb")),
            metrics_sidecar: Sidecar::WithConfig,
            ..OpMeta::NONE
        },
        batch_defaults: &["config", "thresholds"],
        check: Some(crate::validate::ik_rules),
        ..row(
            "clip-edit",
            "motion",
            Exec::Model(ModelExec {
                motion: MotionEdit::FromSourceClip,
                ..model(crate::clip_edit::edit)
            }),
        )
    },
    OpDef {
        meta: OpMeta {
            uses_render_slot: true,
            needs_ffmpeg_hash: true,
            batch_product: Some(("assets", "json")),
            ..OpMeta::NONE
        },
        check: Some(crate::validate::pyramid_rules),
        cameras: CamerasOut::Product,
        ..row(
            "calibrate-camera",
            "motion",
            Exec::Model(model(crate::silhouette::calibrate)),
        )
    },
    OpDef {
        meta: OpMeta {
            uses_render_slot: true,
            needs_ffmpeg_hash: true,
            batch_product: Some(("clip", "glb")),
            ..OpMeta::NONE
        },
        batch_defaults: &["config", "thresholds"],
        check: Some(crate::validate::pyramid_rules),
        ..row(
            "silhouette-fit",
            "motion",
            Exec::Model(ModelExec {
                motion: MotionEdit::Edit,
                ..model(crate::silhouette::fit)
            }),
        )
    },
    OpDef {
        fast: true,
        ..row(
            "sample",
            "motion",
            Exec::Model(ModelExec {
                preview: true,
                ..model(crate::sample::run)
            }),
        )
    },
    OpDef {
        fast: true,
        ..row(
            "undo",
            "motion",
            Exec::Runtime {
                run: crate::server::Runtime::undo,
                preview: false,
            },
        )
    },
    OpDef {
        meta: OpMeta {
            uses_render_slot: true,
            needs_ffmpeg_hash: true,
            ..OpMeta::NONE
        },
        check: Some(crate::validate::shot_rules),
        compact_flag: true,
        pre_run_check: Some(crate::validate::shot_async_rules),
        hook_fields: HookFields::All,
        ..row(
            "shot",
            "lookdev",
            Exec::Loader(|j, load| crate::shot::execute(j, load)),
        )
    },
    OpDef {
        meta: OpMeta {
            uses_render_slot: true,
            needs_ffmpeg_hash: true,
            batch_product: Some(("sheets", "png")),
            ..OpMeta::NONE
        },
        pre_run_check: Some(crate::validate::size_async_rules),
        cameras: CamerasOut::Field,
        ..row(
            "start",
            "lookdev",
            Exec::Model(model(crate::render::render)),
        )
    },
    OpDef {
        meta: OpMeta {
            uses_render_slot: true,
            batch_product: Some(("sheets", "png")),
            ..OpMeta::NONE
        },
        pre_run_check: Some(crate::validate::size_async_rules),
        ..row(
            "sheet",
            "lookdev",
            Exec::Model(model(crate::render::render)),
        )
    },
    OpDef {
        meta: OpMeta {
            uses_render_slot: true,
            batch_product: Some(("sheets", "png")),
            ..OpMeta::NONE
        },
        ..row(
            "motion-sheet",
            "lookdev",
            Exec::Model(model(crate::motion_sheet::execute)),
        )
    },
    OpDef {
        meta: OpMeta {
            uses_render_slot: true,
            needs_ffmpeg_hash: true,
            batch_product: Some(("video", "mp4")),
            ..OpMeta::NONE
        },
        pre_run_check: Some(crate::validate::size_async_rules),
        ..row(
            "compare",
            "lookdev",
            Exec::Model(model(crate::render::render)),
        )
    },
    OpDef {
        meta: OpMeta {
            uses_render_slot: true,
            needs_ffmpeg_hash: true,
            batch_product: Some(("sheets", "png")),
            ..OpMeta::NONE
        },
        batch_defaults: &["output_mode", "max_issues"],
        pre_run_check: Some(crate::validate::size_async_rules),
        ..row(
            "trails",
            "lookdev",
            Exec::Model(model(crate::render::render)),
        )
    },
    OpDef {
        meta: OpMeta {
            uses_render_slot: true,
            batch_product: Some(("sheets", "png")),
            ..OpMeta::NONE
        },
        ..row(
            "shell",
            "lookdev",
            Exec::Model(model(crate::shell::execute)),
        )
    },
    OpDef {
        meta: OpMeta {
            uses_render_slot: true,
            needs_ffmpeg_hash: true,
            batch_product: Some(("video", "mp4")),
            ..OpMeta::NONE
        },
        ..row(
            "edit",
            "cinematic",
            Exec::Job {
                run: crate::edit::execute,
                preview: true,
            },
        )
    },
    OpDef {
        batch_defaults: &["output_mode", "max_issues"],
        check: Some(|j| {
            crate::validate::model_or_actors(j, false)?;
            crate::framing::check(j)
        }),
        hook_fields: HookFields::Physics,
        ..row(
            "framing-qa",
            "cinematic",
            Exec::Loader(|j, load| crate::framing::execute(j, load)),
        )
    },
    OpDef {
        meta: OpMeta {
            needs_ffmpeg_hash: true,
            ..OpMeta::NONE
        },
        ..row(
            "beat-detect",
            "cinematic",
            Exec::Job {
                run: crate::audio::execute,
                preview: false,
            },
        )
    },
    OpDef {
        meta: OpMeta {
            batch_product: Some(("audio", "wav")),
            ..OpMeta::NONE
        },
        // every reject before the job runs; a batch `@step` value waits for its step
        pre_run_check: Some(crate::sound::check),
        ..row(
            "sound",
            "cinematic",
            Exec::Job {
                run: crate::sound::execute,
                preview: true,
            },
        )
    },
    OpDef {
        meta: OpMeta {
            uses_render_slot: true,
            needs_ffmpeg_hash: true,
            batch_product: Some(("sheets", "png")),
            ..OpMeta::NONE
        },
        ..row(
            "reference",
            "cinematic",
            Exec::Job {
                run: crate::reference::review,
                preview: false,
            },
        )
    },
    OpDef {
        meta: OpMeta {
            uses_render_slot: true,
            needs_ffmpeg_hash: true,
            batch_product: Some(("sheets", "png")),
            ..OpMeta::NONE
        },
        ..row(
            "overlay",
            "cinematic",
            Exec::Job {
                run: crate::reference::review,
                preview: true,
            },
        )
    },
    row("batch", "pipeline", Exec::Batch),
    OpDef {
        batch_defaults: &["config", "thresholds", "output_mode", "max_issues"],
        hook_fields: HookFields::PhysicsScene,
        ..row(
            "score",
            "pipeline",
            Exec::Runtime {
                run: crate::server::Runtime::score,
                preview: true,
            },
        )
    },
    OpDef {
        batch_defaults: &["output_mode", "max_issues"],
        ..row(
            "diff",
            "pipeline",
            Exec::Model(ModelExec {
                preview: true,
                ..model(crate::quality::diff)
            }),
        )
    },
    row("job-status", "pipeline", Exec::JobControl),
    row("job-wait", "pipeline", Exec::JobControl),
    row("job-cancel", "pipeline", Exec::JobControl),
    row("job-list", "pipeline", Exec::JobControl),
];
impl OpDef {
    pub fn is_analysis(&self, mode: &J) -> bool {
        matches!(&self.exec, Exec::Model(m) if m.is_analysis(mode))
    }
    /// Whether a run may leave `output` unwritten: in the analysis mode, or in the mode the model
    /// decides.
    pub fn may_skip_output(&self, mode: &J) -> bool {
        matches!(&self.exec, Exec::Model(m)
            if m.is_analysis(mode) || m.model_decides_mode.is_some_and(|v| mode.s().unwrap_or(v) == v))
    }
    pub fn metrics_sidecar(&self, job: &J, inherited_config: &J) -> bool {
        !self.is_analysis(&job["mode"])
            && match self.meta.metrics_sidecar {
                Sidecar::None => false,
                Sidecar::Always => true,
                Sidecar::WithConfig => job["config"] != J::Null || *inherited_config != J::Null,
            }
    }
}
pub enum Op {
    Builtin(&'static OpDef),
    Ext(Arc<dyn crate::ext::CustomOpHandler>),
}
// a registered extension op wins over a built-in op of the same name
pub fn lookup(op: &str) -> Option<Op> {
    if let Some(reg) = crate::ext::current()
        && let Some(h) = reg.find_op(op)
    {
        return Some(Op::Ext(h.clone()));
    }
    OPS.iter().find(|d| d.name == op).map(Op::Builtin)
}
impl Op {
    pub fn def(&self) -> Option<&'static OpDef> {
        match self {
            Op::Builtin(d) => Some(d),
            Op::Ext(_) => None,
        }
    }
    pub fn meta(&self) -> OpMeta {
        match self {
            Op::Builtin(d) => d.meta,
            Op::Ext(h) => {
                let spec = h.spec();
                OpMeta {
                    uses_render_slot: spec.uses_render_slot,
                    batch_product: spec.batch_product,
                    ..OpMeta::NONE
                }
            }
        }
    }
    pub fn batch_product(&self, mode: &J) -> Option<(&'static str, &'static str)> {
        if self.def().is_some_and(|d| d.is_analysis(mode)) {
            return None;
        }
        self.meta().batch_product
    }
}
// Top-level path fields. Inputs first, in the order `validate::inputs` reports a missing one.
pub(crate) const INPUT_FIELDS: [&str; 18] = [
    "model",
    "high",
    "low",
    "tool_path",
    "tracks",
    "mapping",
    "cameras",
    "mask_video",
    "video",
    "audio",
    "views",
    "views2d",
    "timing",
    "config",
    "thresholds",
    "contacts",
    "initial_state",
    "weights_from",
];
// Arrays whose items carry path fields; `layer` and `look_at.target_actor` are such items too.
// `resolve` and `validate::collect_input_paths` walk the same lists.
pub(crate) const PATH_ITEM_ARRAYS: [&str; 11] = [
    "clips",
    "actors",
    "instances",
    "audio_tracks",
    "vfx_trails",
    "ribbon_trails",
    "vfx_particles",
    "material_overrides",
    "attach",
    "cuts",
    "shots",
];
// Input path fields of such an item, besides `overlay.video|cameras` and `custom_shader`.
pub(crate) const ITEM_INPUT_FIELDS: [&str; 9] = [
    "texture",
    "erosion_map",
    "back_texture",
    "video",
    "image",
    "audio",
    "model",
    "events",
    "trajectory",
];
pub(crate) const OVERLAY_INPUT_FIELDS: [&str; 2] = ["video", "cameras"];
pub(crate) const SPEECH_INPUT_FIELDS: [&str; 3] = ["audio", "words_file", "syllables_file"];
pub(crate) const UI_GROUPS: [&str; 2] = ["group", "mockup"];
pub(crate) const SCREEN_INPUT_FIELDS: [&str; 2] = ["glsl", "to"];
// Top-level paths that never fall back to the cwd: outputs, and `humanoid_rig`.
const OTHER_PATH_FIELDS: [&str; 13] = [
    "facts_out",
    "output",
    "output_overlay",
    "output_json",
    "camera_out",
    "light_track_out",
    "humanoid_rig",
    "root_dir",
    "export",
    "state_out",
    "events_out",
    "trajectory_out",
    "probe_json",
];
/// Relative paths resolve against `dir`: the job file's folder, or the cwd for stdin. When `dir` is not the
/// cwd, an input missing in `dir` and present in the cwd is taken from the cwd (`resolved_from_cwd`), and one
/// present in both is kept (`ambiguous_relative_path`); each gives one `{field, got, used, why}` note.
/// Outputs, and inputs naming a path the request (or another step of its batch) writes, never move.
pub fn resolve(j: &mut J, dir: &Path) -> R<Vec<J>> {
    let fallback = match std::env::current_dir() {
        Ok(cwd) if cwd != dir => {
            let mut written = Vec::new();
            writes(j, dir, &mut written)?;
            Some((cwd, written))
        }
        _ => None,
    };
    let mut base = Base {
        dir,
        fallback,
        notes: Vec::new(),
    };
    base.job(j, "")?;
    Ok(base.notes)
}
pub(crate) fn camera_role(found: Option<&Op>) -> CamerasOut {
    found
        .and_then(Op::def)
        .map_or(CamerasOut::None, |d| d.cameras)
}
pub(crate) fn writes_cameras(op: &str) -> bool {
    camera_role(lookup(op).as_ref()) == CamerasOut::Field
}
// The paths a request and its batch steps write, as `Base::path` resolves them.
pub(crate) fn writes(j: &J, dir: &Path, out: &mut Vec<PathBuf>) -> R<()> {
    for s in OTHER_PATH_FIELDS
        .into_iter()
        .chain(j["op"].s().is_ok_and(writes_cameras).then_some("cameras"))
        .filter_map(|k| j[k].s().ok())
        .chain(crate::batch::side_outputs(j))
    {
        if is_path(s) {
            out.push(std::path::absolute(dir.join(s))?);
        }
    }
    for action in j["actions"].list().unwrap_or_default() {
        for step in action["steps"].list().unwrap_or_default() {
            writes(step, dir, out)?;
        }
    }
    Ok(())
}
// `@step` references and `builtin:` models stay as written
fn is_path(s: &str) -> bool {
    !s.starts_with('@') && !s.starts_with("builtin:")
}
struct Base<'a> {
    dir: &'a Path,
    // the cwd when it is not `dir`, with the paths the request writes
    fallback: Option<(PathBuf, Vec<PathBuf>)>,
    notes: Vec<J>,
}
impl Base<'_> {
    // resolved against `dir` only
    fn path(&self, s: &str) -> R<J> {
        Ok(if is_path(s) {
            st(&std::path::absolute(self.dir.join(s))?.to_string_lossy())
        } else {
            st(s)
        })
    }
    fn input(&mut self, field: &str, s: &str) -> R<J> {
        if !is_path(s) {
            return Ok(st(s));
        }
        let mut used = std::path::absolute(self.dir.join(s))?;
        if let Some((cwd, written)) = &self.fallback
            && !Path::new(s).is_absolute()
            && !written.iter().any(|w| used.starts_with(w))
        {
            let alt = std::path::absolute(cwd.join(s))?;
            let why = match (used.exists(), alt.exists()) {
                (false, true) => {
                    used = alt;
                    "resolved_from_cwd"
                }
                // the same file under two spellings is not ambiguous
                (true, true)
                    if std::fs::canonicalize(&used).ok() != std::fs::canonicalize(&alt).ok() =>
                {
                    "ambiguous_relative_path"
                }
                _ => return Ok(st(&used.to_string_lossy())),
            };
            self.notes.push(obj([
                ("field", st(field)),
                ("got", st(s)),
                ("used", st(&used.to_string_lossy())),
                ("why", st(why)),
            ]));
        }
        Ok(st(&used.to_string_lossy()))
    }
    // `at` is the dotted request path of `j`, empty for the request itself
    fn job(&mut self, j: &mut J, at: &str) -> R<()> {
        let field = |k: &str| {
            if at.is_empty() {
                k.to_owned()
            } else {
                format!("{at}.{k}")
            }
        };
        if j["op"].s().ok() == Some("make-model") {
            for k in ["script_file", "ref_depth", "ref_normal"] {
                if let Ok(s) = j[k].s() {
                    j[k] = self.input(&field(k), s)?
                }
            }
            if let J::Obj(parts) = &mut j["surface_maps"] {
                for (part, spec) in parts {
                    for k in ["base_color", "normal", "metallic_roughness"] {
                        if let Ok(s) = spec[k].s() {
                            spec[k] = self.input(&field(&format!("surface_maps.{part}.{k}")), s)?;
                        }
                    }
                }
            }
            for k in ["preview", "render", "shot", "ref_diff"] {
                if let Ok(s) = j[k].s() {
                    j[k] = self.path(s)?
                }
            }
        }
        let cameras_written = j["op"].s().is_ok_and(writes_cameras);
        for k in INPUT_FIELDS {
            if let Ok(s) = j[k].s() {
                j[k] = if k == "cameras" && cameras_written {
                    self.path(s)?
                } else {
                    self.input(&field(k), s)?
                }
            }
        }
        for k in OTHER_PATH_FIELDS {
            if let Ok(s) = j[k].s() {
                j[k] = self.path(s)?
            }
        }
        if let Ok(s) = j["direct"]["lut"].s() {
            j["direct"]["lut"] = self.input(&field("direct.lut"), s)?;
        }
        if let Ok(s) = j["hdri"]["path"].s() {
            j["hdri"]["path"] = self.input(&field("hdri.path"), s)?;
        }
        if let Ok(s) = j["background"]["image"].s() {
            j["background"]["image"] = self.input(&field("background.image"), s)?;
        }
        let J::Obj(fields) = j else {
            return crate::fail("expected job object");
        };
        if let Some(J::Obj(dir)) = fields.get_mut("direct")
            && let Some(lips) = dir.get_mut("lips")
        {
            match lips {
                J::Obj(_) => {
                    if let Ok(s) = lips["audio"].s() {
                        lips["audio"] = self.input(&field("direct.lips.audio"), s)?;
                    }
                }
                J::Arr(items) => {
                    for (i, item) in items.iter_mut().enumerate() {
                        if let Ok(s) = item["audio"].s() {
                            item["audio"] =
                                self.input(&field(&format!("direct.lips.{i}.audio")), s)?;
                        }
                    }
                }
                _ => {}
            }
        }
        if let Some(J::Obj(mp)) = fields.get_mut("mesh_penetration")
            && let Some(J::Arr(exts)) = mp.get_mut("external")
        {
            for (i, ext) in exts.iter_mut().enumerate() {
                if let Ok(s) = ext["model"].s() {
                    ext["model"] =
                        self.input(&field(&format!("mesh_penetration.external.{i}.model")), s)?;
                }
            }
        }
        if let Some(J::Arr(sup_checks)) = fields.get_mut("support_checks") {
            for (i, item) in sup_checks.iter_mut().enumerate() {
                if let Some(J::Obj(target)) = item.get_mut("target")
                    && let Some(J::Obj(ext)) = target.get_mut("external")
                    && let Some(s) = ext.get("model").and_then(|v| v.s().ok())
                {
                    let resolved = self.input(
                        &field(&format!("support_checks.{i}.target.external.model")),
                        s,
                    )?;
                    ext.insert("model".into(), resolved);
                }
            }
        }
        if let Some(J::Arr(spots)) = fields.get_mut("spot_lights") {
            for (i, l) in spots.iter_mut().enumerate() {
                if let Ok(s) = l["ies"].s() {
                    l["ies"] = self.input(&field(&format!("spot_lights.{i}.ies")), s)?;
                }
            }
        }
        if let Some(ref_val) = fields.get_mut("reference") {
            match ref_val {
                J::Str(s) => {
                    *ref_val = self.input(&field("reference"), s)?;
                }
                J::Arr(items) => {
                    for (i, item) in items.iter_mut().enumerate() {
                        if let Ok(s) = item["image"].s() {
                            item["image"] =
                                self.input(&field(&format!("reference.{i}.image")), s)?;
                        }
                    }
                }
                _ => {}
            }
        }
        for key in ["views", "views2d"] {
            if let Some(J::Obj(v)) = fields.get_mut(key) {
                for (name, item) in v.iter_mut() {
                    if let Ok(s) = item.s() {
                        *item = self.input(&field(&format!("{key}.{name}")), s)?
                    }
                }
            }
        }
        if let Some(layer) = fields.get_mut("layer") {
            self.item(layer, &field("layer"))?;
        }
        if let Some(J::Obj(la)) = fields.get_mut("look_at")
            && let Some(ta) = la.get_mut("target_actor")
        {
            self.item(ta, &field("look_at.target_actor"))?;
        }
        if let Some(J::Arr(passes)) = fields.get_mut("screen_shaders") {
            for (i, pass) in passes.iter_mut().enumerate() {
                let at = field(&format!("screen_shaders.{i}"));
                // `to` is a picture path or a colour
                for k in SCREEN_INPUT_FIELDS {
                    if let Ok(s) = pass[k].s() {
                        pass[k] = self.input(&format!("{at}.{k}"), s)?
                    }
                }
                if let J::Obj(o) = pass
                    && let Some(tex) = o.get_mut("textures")
                {
                    self.textures(tex, &format!("{at}.textures"))?;
                }
            }
        }
        if let Some(ui @ J::Obj(_)) = fields.get_mut("ui") {
            if ui["speech"] != J::Null
                && let J::Obj(speech) = &mut ui["speech"]
            {
                for k in SPEECH_INPUT_FIELDS {
                    if let Some(v) = speech.get_mut(k)
                        && let Ok(s) = v.s()
                    {
                        *v = self.input(&field(&format!("ui.speech.{k}")), s)?;
                    }
                }
            }
            self.graphics_files(ui, &field("ui"))?;
        }
        if let Some(J::Obj(ui)) = fields.get_mut("ui")
            && let Some(sub) = ui.get_mut("subtitles")
        {
            if let Ok(s) = sub["file"].s() {
                sub["file"] = self.input(&field("ui.subtitles.file"), s)?
            }
            for k in ["srt_out", "vtt_out"] {
                if let Ok(s) = sub[k].s() {
                    sub[k] = self.path(s)?
                }
            }
        }
        if let Some(J::Arr(beats)) = fields.get_mut("beats") {
            self.beat_models(beats, &field("beats"))?;
        }
        if let Some(J::Arr(actors)) = fields.get_mut("actors") {
            for (a, actor) in actors.iter_mut().enumerate() {
                if let J::Obj(actor) = actor
                    && let Some(J::Arr(beats)) = actor.get_mut("beats")
                {
                    self.beat_models(beats, &field(&format!("actors.{a}.beats")))?;
                }
            }
        }
        // the sample op's `actor`: one shot `actors[]` item
        if let Some(actor) = fields.get_mut("actor") {
            self.item(actor, &field("actor"))?;
            if let J::Obj(o) = actor
                && let Some(J::Arr(beats)) = o.get_mut("beats")
            {
                self.beat_models(beats, &field("actor.beats"))?;
            }
        }
        if let Some(reg) = crate::ext::current() {
            if let Some(Op::Ext(h)) = j["op"].s().ok().and_then(lookup) {
                h.resolve(j, self.dir)?;
            }
            for hook in reg.scene_hooks() {
                hook.resolve_fields(j, self.dir)?;
            }
            for hook in reg.physics_hooks() {
                hook.resolve_fields(j, self.dir)?;
            }
            for hook in reg.render_hooks() {
                hook.resolve_fields(j, self.dir)?;
            }
        }
        let J::Obj(fields) = j else {
            return crate::fail("expected job object");
        };
        for key in PATH_ITEM_ARRAYS {
            if let Some(J::Arr(cs)) = fields.get_mut(key) {
                for (i, c) in cs.iter_mut().enumerate() {
                    self.item(c, &field(&format!("{key}.{i}")))?;
                    if key == "instances"
                        && let J::Obj(group) = c
                        && let Some(J::Arr(overrides)) = group.get_mut("material_overrides")
                    {
                        for (n, entry) in overrides.iter_mut().enumerate() {
                            self.item(entry, &field(&format!("{key}.{i}.material_overrides.{n}")))?;
                        }
                    }
                }
            }
        }
        // a file pattern, not a file: resolved, never looked up
        if let Some(ms) = fields.get_mut("mesh_sequence")
            && let Ok(pat) = ms["pattern"].s()
        {
            ms["pattern"] = self.path(pat)?;
        }
        if let Some(J::Obj(ea)) = fields.get_mut("event_audio") {
            if let Some(ev) = ea.get_mut("events")
                && let Ok(s) = ev.s()
            {
                *ev = self.input(&field("event_audio.events"), s)?;
            }
            if let Some(J::Obj(sounds)) = ea.get_mut("sounds") {
                for (k, val) in sounds.iter_mut() {
                    self.sound(val, &field(&format!("event_audio.sounds.{k}")))?;
                }
            }
            for (k, val) in ea.iter_mut() {
                if !matches!(k.as_str(), "events" | "only_kind" | "sounds") {
                    self.sound(val, &field(&format!("event_audio.{k}")))?;
                }
            }
        }
        if let Some(J::Arr(actions)) = fields.get_mut("actions") {
            for (a, action) in actions.iter_mut().enumerate() {
                for key in ["config", "thresholds"] {
                    if let Ok(s) = action[key].s() {
                        action[key] = self.input(&field(&format!("actions.{a}.{key}")), s)?
                    }
                }
                if let J::Arr(steps) = &mut action["steps"] {
                    for (i, step) in steps.iter_mut().enumerate() {
                        self.job(step, &field(&format!("actions.{a}.steps.{i}")))?
                    }
                }
            }
        }
        Ok(())
    }
    fn graphics_files(&mut self, j: &mut J, field: &str) -> R<()> {
        match j {
            J::Obj(m) => {
                for (k, v) in m {
                    let key = format!("{field}.{k}");
                    if (k == "svg" || k == "file" && field.ends_with(".image"))
                        && let Ok(s) = v.s()
                    {
                        *v = self.input(&key, s)?;
                    } else if matches!(k.as_str(), "layers" | "defs" | "image")
                        || UI_GROUPS.contains(&k.as_str())
                        || field.ends_with(".defs")
                    {
                        self.graphics_files(v, &key)?;
                    }
                }
            }
            J::Arr(a) => {
                for (i, v) in a.iter_mut().enumerate() {
                    self.graphics_files(v, &format!("{field}.{i}"))?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    // path fields of one `PATH_ITEM_ARRAYS` item, `layer` or `look_at.target_actor`
    fn item(&mut self, c: &mut J, at: &str) -> R<()> {
        for k in ITEM_INPUT_FIELDS {
            if let Ok(s) = c[k].s() {
                c[k] = self.input(&format!("{at}.{k}"), s)?
            }
        }
        if let Ok(s) = c["camera_out"].s() {
            c["camera_out"] = self.path(s)?
        }
        for k in OVERLAY_INPUT_FIELDS {
            if let Ok(s) = c["overlay"][k].s() {
                c["overlay"][k] = self.input(&format!("{at}.overlay.{k}"), s)?
            }
        }
        if let Ok(s) = c["mesh_sequence"]["pattern"].s() {
            c["mesh_sequence"]["pattern"] = self.path(s)?
        }
        if let J::Obj(o) = c
            && let Some(J::Obj(cs)) = o.get_mut("custom_shader")
        {
            if let Some(p) = cs.get("glsl").and_then(|v| v.s().ok()).map(str::to_owned) {
                cs.insert(
                    "glsl".into(),
                    self.input(&format!("{at}.custom_shader.glsl"), &p)?,
                );
            }
            if let Some(tex) = cs.get_mut("textures") {
                self.textures(tex, &format!("{at}.custom_shader.textures"))?;
            }
        }
        Ok(())
    }
    // `textures` of a custom or screen shader: an array or an object of paths
    fn textures(&mut self, tex: &mut J, at: &str) -> R<()> {
        match tex {
            J::Arr(arr) => {
                for (i, item) in arr.iter_mut().enumerate() {
                    if let Ok(p) = item.s() {
                        *item = self.input(&format!("{at}.{i}"), p)?;
                    }
                }
            }
            J::Obj(map) => {
                for (n, item) in map.iter_mut() {
                    if let Ok(p) = item.s() {
                        *item = self.input(&format!("{at}.{n}"), p)?;
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
    fn beat_models(&mut self, beats: &mut [J], at: &str) -> R<()> {
        for (i, b) in beats.iter_mut().enumerate() {
            if let Ok(s) = b["model"].s() {
                b["model"] = self.input(&format!("{at}.{i}.model"), s)?;
            }
        }
        Ok(())
    }
    // an `event_audio` sound: a path, or an object whose `audio` is one
    fn sound(&mut self, val: &mut J, at: &str) -> R<()> {
        match val {
            J::Str(s) => *val = self.input(at, s)?,
            J::Obj(so) => {
                if let Some(au) = so.get_mut("audio")
                    && let Ok(s) = au.s()
                {
                    *au = self.input(&format!("{at}.audio"), s)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resolving_a_shot_preserves_its_documented_fields() -> R<()> {
        let mut job = parse(br#"{"op":"shot","model":"robot.glb","frame":0,"output":"shot.png","point_lights":[{"id":"led","pos":[0,1,0]}]}"#)?;
        let fields = job.obj()?.keys().cloned().collect::<Vec<_>>();
        resolve(&mut job, &std::env::current_dir()?)?;
        assert!(Path::new(job["model"].s()?).is_absolute());
        assert_eq!(fields, job.obj()?.keys().cloned().collect::<Vec<_>>());
        crate::validate::request(&job)
    }

    #[test]
    fn every_schema_operation_has_metadata() {
        use std::collections::BTreeSet;
        let schema = crate::json::parse(include_bytes!("../job.schema.json")).unwrap();
        let def_ops: BTreeSet<&str> = schema["$defs"]
            .obj()
            .unwrap()
            .keys()
            .filter_map(|s| s.strip_prefix("op_"))
            .collect();
        let names: Vec<&str> = OPS.iter().map(|d| d.name).collect();
        let table_ops: BTreeSet<&str> = names.iter().copied().collect();
        assert_eq!(names.len(), table_ops.len(), "duplicate operation names");
        assert_eq!(table_ops, def_ops, "operation table and schema differ");
        let oneof_ops: BTreeSet<&str> = schema["oneOf"]
            .items()
            .unwrap()
            .iter()
            .filter_map(|entry| entry["$ref"].s().ok()?.strip_prefix("#/$defs/op_"))
            .collect();
        assert_eq!(def_ops, oneof_ops, "root oneOf and $defs/op_* drifted");
        assert!(lookup("unknown-operation").is_none());
    }
}
