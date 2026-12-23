/// `println!` for every module below. A reader that has seen enough (`head`, `Select-Object -First`)
/// closes the pipe. The job is done by then, so that must not panic.
#[cfg(not(test))]
macro_rules! println {
    ($($part:tt)*) => { $crate::write_stdout(format_args!("{}\n", format_args!($($part)*))) };
}
#[cfg(not(test))]
macro_rules! print {
    ($($part:tt)*) => { $crate::write_stdout(format_args!($($part)*)) };
}

#[doc(hidden)]
pub fn write_stdout(text: std::fmt::Arguments<'_>) {
    use std::io::Write;
    accept_write(std::io::stdout().lock().write_fmt(text));
}

fn accept_write(result: std::io::Result<()>) {
    match result {
        Err(e) if e.kind() != std::io::ErrorKind::BrokenPipe => {
            panic!("failed printing to stdout: {e}")
        }
        _ => {}
    }
}

#[test]
fn only_a_closed_pipe_is_a_quiet_end_of_output() {
    use std::io::{Error, ErrorKind};
    accept_write(Err(ErrorKind::BrokenPipe.into()));
    #[cfg(windows)]
    for code in [109, 232] {
        accept_write(Err(Error::from_raw_os_error(code)));
    }
    let full = || accept_write(Err(Error::from(ErrorKind::StorageFull)));
    assert!(std::panic::catch_unwind(full).is_err());
}

mod acting;
mod anim_layers;
mod assemble;
mod audio;
mod autorig;
use pal::autostart;
mod autotune;
pub(crate) mod backend_caps;
mod bake;
pub mod bake_cache;
mod batch;
mod bind;
pub mod body;
mod buffers;
mod cli;
mod clip_edit;
mod color;
mod constraints;
pub mod contract_types;
pub mod cost;
mod coverage;
pub mod discovery;
mod dynamics;
mod edit;
mod environment;
pub mod explore;
pub mod ext;
pub mod film;
mod fluid2d;
mod framing;
pub mod gate;
pub mod gpu;
mod grip_qa;
mod guide;
pub mod image;
pub mod img_decode;
mod inspect;
mod job_script;
mod jobs;
pub mod json;
mod keys;
mod kinematics;
mod landmarks;
mod locomotion;
mod material;
pub mod math;
mod media;
mod mesh_bvh;
mod mesh_health;
mod mesh_polish;
mod mesh_qa;
mod mesh_simplify;
mod micro_motion;
mod mjcore;
pub mod model;
pub mod modeler;
mod motion;
mod motion_diff;
mod motion_sheet;
mod multiview;
pub mod nedo;
pub mod noise;
mod observation;
pub mod ops;
mod output;
pub mod override_merge;
mod pal;
pub mod parallel;
mod physics;
mod pose_synth;
mod preset_pack;
pub mod probe;
pub mod quality;
mod reach;
mod readability;
mod recommend;
mod reference;
mod render;
mod render_types;
mod replay;
mod retention;
mod retopo;
pub mod rig;
pub(crate) mod sample;
mod screen_shader;
pub mod server;
pub mod shader_contract;
mod shadow;
mod shape_diff;
mod shell;
pub mod shot;
pub mod shot_beats;
mod shot_world;
mod silhouette;
pub mod sound;
pub mod spec;
mod stages;
mod staging;
mod surface;
pub mod system;
mod take;
mod text;
mod timeline;
pub mod tracks;
mod trails;
mod tx;
mod ui;
pub mod validate;
mod vfx;
mod vfx_physics;
mod vfx_presets;
mod video;

pub use cli::{run_cli_with_extensions, run_cli_with_registry};
pub use dynamics::flight_trajectory;
pub use ext::{
    EXT_API_VERSION, GateScoreHook as GateTelemetryHook, PhysicsStepHook as PhysicsSubstepHook,
};
pub use json::{J, arr, num, nums, obj, parse, st};
pub use math::{M, Q, Tr, V};
pub use model::{Model, World};
pub use output::Output;
pub(crate) use output::tick;

use std::path::Path;
use validate::request as validate;

pub type R<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;
pub fn fail<T>(s: &str) -> R<T> {
    Err(s.to_string().into())
}

#[derive(Debug, Clone)]
pub struct HintError {
    pub error: String,
    pub hint: String,
    pub did_you_mean: Option<String>,
}
impl std::fmt::Display for HintError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.error)
    }
}
impl std::error::Error for HintError {}

pub fn fail_hint<T>(error: impl Into<String>, hint: impl Into<String>) -> R<T> {
    Err(Box::new(HintError {
        error: error.into(),
        hint: hint.into(),
        did_you_mean: None,
    }))
}

pub fn fail_heal<T>(
    error: impl Into<String>,
    did_you_mean: Option<String>,
    hint: impl Into<String>,
) -> R<T> {
    Err(Box::new(HintError {
        error: error.into(),
        hint: hint.into(),
        did_you_mean,
    }))
}
// Every error names the file: `read_file` names it for open and size, these for the JSON.
pub(crate) fn read_config(p: &Path) -> R<J> {
    parse(&buffers::read_file(p, 48 << 20)?).map_err(|e| format!("{}: {e}", p.display()).into())
}
pub fn read_json(p: &Path) -> R<J> {
    parse(&buffers::read_file(p, 4 << 20)?).map_err(|e| format!("{}: {e}", p.display()).into())
}
/// Job input `field`: its inline JSON, or the content of the JSON file it names. File content must
/// have the shape the op documents for the inline form (`tracks`: the joint-track layout), checked
/// here once; every file error reads `<field>: <path>: <what is wrong where>`.
pub(crate) fn input_doc(j: &J, field: &str) -> R<J> {
    let Ok(p) = j[field].s() else {
        return Ok(j[field].clone());
    };
    let doc = read_config(Path::new(p)).and_then(|doc| {
        let shape = if field == "tracks" {
            tracks::check(&doc, 3..=3)
        } else {
            crate::validate::file_content(j["op"].s().unwrap_or(""), field, &doc)
        };
        shape.map_err(|e| format!("{p}: {e}"))?;
        Ok(doc)
    });
    doc.map_err(|e| format!("{field}: {e}").into())
}
pub mod pt_export;
pub use film::atmosphere::pt_sky;
