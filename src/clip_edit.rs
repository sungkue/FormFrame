use crate::{R, fail, json::*, math::*, model::*, tracks::rate};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Instant;

mod qa_gate;
mod stages;

fn blend(a: Tr, b: Tr, w: f64) -> Tr {
    Tr {
        q: a.q.slerp(b.q, w),
        t: a.t.lerp(b.t, w),
        s: a.s.lerp(b.s, w),
    }
}

fn lap(stages: &mut BTreeMap<&'static str, f64>, stage: &'static str, since: Instant) {
    *stages.entry(stage).or_default() += since.elapsed().as_secs_f64() * 1e3;
}

/// A table as `{cols, rows}`: the column names once, one array per row.
fn columns(cols: &[&str], rows: impl IntoIterator<Item = J>) -> J {
    obj([
        ("cols", arr(cols.iter().map(|c| st(c)))),
        ("rows", arr(rows)),
    ])
}

pub(crate) fn metadata(src: &J, clip: &Clip, n: usize, fps: f64) -> R<(J, J)> {
    stages::retimed_metadata(
        src["extras"]["formframe_events"].clone(),
        clip.qa.clone(),
        n,
        fps,
        None,
    )
}

/// Reserve the solved poses and their export copy. Small clips always fit the historical allowance.
pub(crate) fn pose_budget(last: f64, m: &Model) -> R<()> {
    let bones = m.rest.len();
    if last <= crate::validate::MAX_FRAMES as f64 && (last + 1.) * bones as f64 <= 1e6 {
        return Ok(());
    }
    crate::dynamics::check_track_size(
        "clip-edit poses",
        last + 1.,
        2 * bones * std::mem::size_of::<Tr>(),
        "shorten the clip or lower fps",
    )
}

pub fn edit(m: &Model, j: &J) -> R<J> {
    if j["auto_apply_safe"] == J::Bool(true) {
        return fail(
            "auto_apply_safe is retired; use verify_with_gate and submit any chosen changes explicitly",
        );
    }
    if m.rest.is_empty() {
        return fail("clip-edit needs at least one node");
    }
    let has_source = j["source_clip"] != J::Null;
    let has_keyposes = j["keyposes"] != J::Null;
    let has_6dof = j["solve_6dof"] != J::Null;
    let has_loco = j["locomotion"] != J::Null;
    if !has_source && !has_keyposes && !has_6dof && !has_loco {
        return fail("clip-edit requires source_clip, keyposes, solve_6dof, or locomotion");
    }
    if has_loco
        && let Some(other) = ["keyposes", "source_clip", "solve_6dof"]
            .into_iter()
            .find(|k| j[*k] != J::Null)
    {
        return fail(&format!(
            "locomotion and {other}: one base-pose source; put attack keys in locomotion.moves[].keyposes"
        ));
    }
    crate::reach::report_ignored(&j["reach_ik"])?;
    let fps = rate(&j["fps"], 30.)?;
    let config = crate::input_doc(j, "config")?;
    let mpu = config["meters_per_unit"].opt_f(1.)?;
    let mut max_morph_f = 0usize;
    for entry in j["morph_keys"].list()? {
        for key in entry["keys"].items()? {
            max_morph_f = max_morph_f.max(key.items()?.first().ok_or("empty morph key")?.u()?);
        }
    }
    let (src_clip, src_anim) = if has_source {
        let source = j["source_clip"].s()?;
        let clip = m.clip(source)?;
        let anim = if source == "@rest" {
            None
        } else {
            Some(m.animation(source)?)
        };
        (Some(clip), anim)
    } else {
        (None, None)
    };

    let mut applied = vec![];
    let mut warnings = vec![];
    let mut stage_ms = BTreeMap::new();

    let base = stages::synthesize_base_poses(
        m,
        j,
        src_clip.as_ref(),
        fps,
        mpu,
        max_morph_f,
        has_loco,
        has_keyposes,
        has_source,
        &mut applied,
        &mut stage_ms,
    )?;
    let mut poses = base.poses;
    let timeline = stages::apply_retime_and_appends(
        m,
        j,
        &mut poses,
        fps,
        &mut applied,
        &mut warnings,
        &mut stage_ms,
    )?;
    let n = poses.len();
    let layers = stages::apply_pose_layers(
        m,
        j,
        &mut poses,
        fps,
        &config,
        src_clip.as_ref(),
        src_anim,
        base.loco_events,
        timeline.retime.as_ref(),
        has_6dof,
        &mut applied,
        &mut warnings,
        &mut stage_ms,
    )?;
    let morph = stages::build_morph_tracks(
        m,
        j,
        src_clip.as_ref(),
        src_anim,
        base.src_n,
        &timeline,
        n,
        fps,
        layers.loop_blend_count,
        &mut applied,
    )?;

    let unit_cm = 100. * mpu;
    let bake_keys = j["bake_to_clip"] == J::Bool(true);
    let output = Path::new(j["output"].s()?);
    let sec = stages::apply_secondary_and_export(
        m,
        j,
        &mut poses,
        fps,
        unit_cm,
        &layers.qa,
        &layers.events,
        layers.tolerance,
        src_anim,
        morph,
        output,
        bake_keys,
        &mut stage_ms,
    )?;
    let (before, after) = (sec.before, sec.after);
    let qa = qa_gate::verify_and_suggest_patches(
        m,
        j,
        &poses,
        output,
        fps,
        n,
        unit_cm,
        bake_keys,
        sec,
        &mut applied,
        &mut warnings,
        &mut stage_ms,
    )?;

    let mut res = obj([
        ("frames", num(n)),
        ("fps", J::Num(fps)),
        ("keyframes_before", num(before)),
        ("keyframes_after", num(after)),
        ("warnings", arr(warnings)),
        ("applied_edits", arr(applied)),
        ("total_ms", J::Num(qa.total_ms)),
        (
            "stage_ms",
            J::Obj(
                stage_ms
                    .into_iter()
                    .map(|(k, v)| (k.to_string(), J::Num(v)))
                    .collect(),
            ),
        ),
    ]);
    if let Some(pb) = qa.physics_baked {
        res["physics_baked"] = pb;
    }
    if let Some(s6) = layers.solve_6dof_report {
        res["solve_6dof_report"] = s6;
    }
    if let Some(r) = layers.ik_report {
        res["ik_report"] = r;
    }
    if !base.keypose_ik_report.is_empty() {
        res["keypose_ik_report"] = qa_gate::keypose_misses(base.keypose_ik_report);
    }
    if let Some(f) = base.keypose_facing {
        res["keypose_facing"] = f;
    }
    if let Some(r) = layers.look_at {
        res["look_at"] = r;
    }
    if let Some(r) = base.loco_report {
        res["locomotion"] = r;
    }
    if let Some(bk) = qa.baked_keys {
        res["baked_keys"] = bk;
    }
    if let Some(r) = qa.reach_report {
        res["reach_report"] = r;
        res["reach_solve_ms"] = J::Num(qa.reach_ms);
    }
    if qa.gate != J::Null {
        if !qa.suggested_patches.is_empty() {
            res["suggested_patches"] = arr(qa.suggested_patches);
        }
        if !qa.auto_rejected_patches.is_empty() {
            res["auto_rejected_patches"] = arr(qa.auto_rejected_patches);
        }
        res["gate"] = qa.gate;
    }
    Ok(res)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::smoothstep;
    #[test]
    fn curve_reduction_and_loop_endpoints() {
        let mut keys = [[0.; 4]; 5];
        for (i, k) in keys.iter_mut().enumerate() {
            k[0] = i as f64;
        }
        for cubic in [false, true] {
            assert_eq!(reduce(&keys, "translation", cubic, 0.), [0, 4]);
        }
        keys[2][1] = 3.;
        assert!(reduce(&keys, "translation", false, 0.01).contains(&2));
        let a = Tr::default();
        let b = Tr {
            t: V(4., 0., 0.),
            ..a
        };
        for (u, x) in [(-1., 0.), (0., 0.), (0.5, 2.), (1., 4.), (2., 4.)] {
            assert_eq!(blend(a, b, smoothstep(u)).t.0, x);
        }
    }
}
