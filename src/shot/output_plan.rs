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
    pub(super) encoder_bytes: usize,
    pub(super) codec: &'static [&'static str],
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
        let mut encoder_bytes = 0;
        let mut codec: &[&str] = if zero { &["none"] } else { &["png"] };
        if video {
            crate::validate::mp4_even(w, h)?;
            let allow_hw = j["renderer"]
                .s()
                .unwrap_or(crate::system::default_renderer())
                != "cpu";
            let profile = crate::media::EncodingProfile::from_job(j);
            codec =
                crate::media::codec_for(j["codec"].s().unwrap_or("h264"), w, h, allow_hw, profile)?;
            // The slow x264 preset buffers up to 50 lookahead frames plus references.
            let buffered =
                if codec[0] == "libx264" && profile == crate::media::EncodingProfile::Quality {
                    (end - start + 1).min(56)
                } else {
                    0
                };
            let buffered = buffered + queued_frames(w, h, scene.fps, end - start + 1, codec[0]);
            encoder_bytes = scene.names.len() * (w * h * (12 + 3 * buffered) + (12 << 20));
            if scene.budget + encoder_bytes > scene.video_limit() {
                return over_budget(
                    "the MP4 encoder working set",
                    scene.budget + encoder_bytes,
                    scene.video_limit(),
                );
            }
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
        for p in &paths {
            crate::validate::new_output(j, p)?;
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
        Ok(Self {
            out,
            frames,
            encoder_bytes,
            codec,
        })
    }
}

/// RGB copies the writer, sender and bounded queue own in addition to the codec.
fn queued_frames(w: usize, h: usize, fps: f64, frames: usize, codec: &str) -> usize {
    2 + super::Movie::queue_depth(w, h, fps, codec).min(frames)
}

#[test]
fn a_short_movie_reserves_only_the_frames_it_can_queue() {
    assert_eq!(queued_frames(1920, 1080, 24., 2, "h264_nvenc"), 4);
    assert_eq!(queued_frames(1920, 1080, 24., 240, "libx264"), 26);
    assert_eq!(queued_frames(960, 540, 24., 48, "h264_nvenc"), 50);
    assert_eq!(queued_frames(960, 540, 24., 144, "h264_nvenc"), 98);
    assert_eq!(queued_frames(1920, 1080, 24., 240, "h264_nvenc"), 28);
}
