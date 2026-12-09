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
mod constraints;
pub mod contract_types;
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
mod jobs;
pub mod json;
pub mod ledger;
mod kinematics;
mod landmarks;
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
mod output;
pub mod override_merge;
pub mod ops;
pub mod parallel;
mod physics;
pub mod probe;
mod pose_synth;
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
mod shadow;
pub mod shader_contract;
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

pub use dynamics::flight_trajectory;
pub use ext::{GateScoreHook as GateTelemetryHook, PhysicsStepHook as PhysicsSubstepHook};
pub use json::{J, arr, num, nums, obj, parse, st};
pub use math::{M, Q, Tr, V};
pub use model::{Model, World};
pub use cli::{run_cli_with_extensions, run_cli_with_registry};
pub(crate) use cli::setting;
pub use output::Output;
pub(crate) use output::tick;

// server.rs (and its tests, for `fs`) still reaches these through `use super::*`.
#[cfg(test)]
use std::fs;
use std::{
    fs::{File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
};
use validate::request as validate;

pub type R<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;
pub fn fail<T>(s: &str) -> R<T> {
    Err(s.to_string().into())
}
pub(crate) fn read_config(p: &Path) -> R<J> {
    parse(&buffers::read_file(p, 48 << 20)?)
}
pub fn read_json(p: &Path) -> R<J> {
    parse(&buffers::read_file(p, 4 << 20)?)
}
pub(crate) fn run(j: &J, m: &model::Model) -> R<J> {
    let op = j["op"].s()?;
    if let Some(reg) = ext::current()
        && let Some(handler) = reg.find_op(op)
    {
        return handler.execute(j);
    }
    if let Some(ops::OpDef {
        exec: ops::Exec::Model(execute),
        ..
    }) = ops::find(op)
    {
        return execute(m, j);
    }
    if ext::current().is_none() && ext::is_reserved_pro_op(op) {
        ext::pro_required_error()
    } else {
        fail("unknown op")
    }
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
