mod anim_layers;
mod assemble;
mod audio;
mod autorig;
mod autostart;
mod autotune;
mod bake;
mod batch;
mod buffers;
mod cli;
mod clip_edit;
mod color;
mod constraints;
pub mod contract_types;
pub mod cost;
pub mod discovery;
mod dynamics;
mod edit;
mod environment;
pub mod explore;
pub mod ext;
pub mod film;
mod fluid2d;
mod forma;
mod framing;
pub mod gate;
pub mod gpu;
mod grip_qa;
pub mod image;
pub mod img_decode;
mod inspect;
mod jobs;
pub mod json;
mod keys;
mod kinematics;
mod landmarks;
pub mod ledger;
mod material;
pub mod math;
mod mesh_bvh;
mod mesh_health;
mod mesh_polish;
mod mesh_qa;
mod mesh_simplify;
mod micro_motion;
pub mod model;
mod motion;
mod motion_diff;
mod motion_sheet;
mod multiview;
pub mod noise;
mod observation;
pub mod ops;
mod output;
pub mod override_merge;
pub mod parallel;
mod physics;
mod pose_synth;
pub mod probe;
pub mod quality;
mod reach;
mod readability;
mod reference;
mod render;
mod render_types;
mod replay;
mod retopo;
pub mod rig;
pub mod server;
pub mod shader_contract;
mod shadow;
mod shape_diff;
mod shell;
pub mod shot;
pub mod shot_beats;
mod shot_world;
mod silhouette;
mod stages;
mod surface;
pub mod system;
mod take;
mod text;
mod timeline;
pub mod tracks;
mod trails;
mod tx;
pub mod validate;
mod vfx;
mod video;

pub use cli::{run_cli_with_extensions, run_cli_with_registry};
pub use dynamics::flight_trajectory;
pub use ext::{GateScoreHook as GateTelemetryHook, PhysicsStepHook as PhysicsSubstepHook};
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
pub(crate) fn sample(m: &model::Model, j: &J) -> R<J> {
    let clip = m.clip(j["clip"].s()?)?;
    let fps = tracks::rate(&j["fps"], 30.)?;
    let mut rows = vec![];
    let bones = j["bones"]
        .items()?
        .iter()
        .map(|b| m.id(b.s()?))
        .collect::<R<Vec<_>>>()?;
    for t in j["frames"].items()? {
        let w = m.world(&clip.pose(m, t.f()? / fps));
        let mut row = obj([]);
        for (k, &id) in j["bones"].items()?.iter().zip(&bones) {
            row[k.s()?] = nums(w[id].1.a())
        }
        rows.push(row);
        tick()?
    }
    Ok(arr(rows))
}
