use super::{Scene, path, scene::over_budget, world::World};
use crate::{R, fail, json::*};
use std::path::{Path, PathBuf};

pub(super) enum Frames {
    Stills(Vec<PathBuf>),
    Sequence { new_dir: bool },
    Video(Vec<PathBuf>),
}

pub(super) struct OutputPlan<'j> {
    pub(super) out: &'j Path,
    /// None when the shot has no passes and writes only tracks and world files.
    pub(super) frames: Option<Frames>,
}

impl<'j> OutputPlan<'j> {
    pub(super) fn check(j: &'j J, scene: &mut Scene, world: &World) -> R<Self> {
        let World { start, end, .. } = *world;
        let (w, h, mem_limit) = (scene.w, scene.h, scene.mem_limit);
        // a dry run plans no frames, so an existing output does not block it
        let zero = scene.names.is_empty() || j["dry_run"] == J::Bool(true);
        let out = Path::new(j["output"].s().unwrap_or(""));
        // validate::output_extension has matched the output path to this kind
        let kind = super::output_ext(j);
        let seq = !zero && kind.is_none();
        let video = !zero && kind == Some("mp4");
        if video && scene.film.transparent {
            return fail("transparent background requires PNG output");
        }
        for a in scene.actors.iter().filter(|a| a.physics.active()) {
            scene.budget = scene
                .budget
                .saturating_add(a.physics.snapshot_bytes().saturating_mul(end - start + 1));
        }
        if scene.budget > mem_limit {
            return over_budget(
                &format!("physics snapshots of {} frames", end - start + 1),
                scene.budget,
                mem_limit,
            );
        }
        let encoder = scene.budget + scene.names.len() * (w * h * 12 + (12 << 20));
        if video && encoder > scene.video_limit() {
            return over_budget("the MP4 encoder working set", encoder, scene.video_limit());
        }
        if video {
            crate::validate::mp4_even(w, h)?;
        }
        if !video && !zero && j["audio"] != J::Null {
            return fail("audio requires MP4");
        }
        let new_dir = seq && !out.exists();
        let paths = if seq || zero {
            vec![]
        } else {
            scene
                .names
                .iter()
                .enumerate()
                .map(|(i, n)| path(out, n, i))
                .collect::<R<Vec<_>>>()?
        };
        if let Some(p) = paths.iter().find(|p| p.exists()) {
            return fail(&format!(
                "shot output already exists: {}; pass --final to replace it, or --override output=<new_path>",
                p.display()
            ));
        }
        let frames = if zero {
            None
        } else if seq {
            Some(Frames::Sequence { new_dir })
        } else if video {
            Some(Frames::Video(paths))
        } else {
            Some(Frames::Stills(paths))
        };
        Ok(Self { out, frames })
    }

    pub(super) fn codec(&self, j: &J, w: usize, h: usize) -> R<&'static [&'static str]> {
        let allow_hw = j["renderer"]
            .s()
            .unwrap_or(crate::system::default_renderer())
            != "cpu";
        Ok(match self.frames {
            Some(Frames::Video(_)) => {
                crate::render_types::codec_for(j["codec"].s().unwrap_or("h264"), w, h, allow_hw)?
            }
            Some(_) => &["png"],
            None => &["none"],
        })
    }
}
