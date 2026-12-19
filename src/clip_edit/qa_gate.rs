use super::{columns, lap};
use crate::{R, json::*, math::*, model::*};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Instant;

fn write_reach_keys(
    m: &Model,
    poses: &[Vec<Tr>],
    reach: &crate::reach::ReachOut,
    output: &Path,
    clip: &J,
    fps: f64,
    n: usize,
) -> R<J> {
    let mut nodes = BTreeMap::new();
    let (mut lo, mut hi) = (usize::MAX, 0usize);
    for (&node, &(a, b)) in &reach.spans {
        lo = lo.min(a);
        hi = hi.max(b);
        nodes.insert(
            m.bone_ref(node),
            obj([
                ("frames", arr([num(a), num(b)])),
                (
                    "translation",
                    arr((a..=b).map(|f| nums(poses[f][node].t.a()))),
                ),
                ("rotation", arr((a..=b).map(|f| nums(poses[f][node].q.a())))),
                ("scale", arr((a..=b).map(|f| nums(poses[f][node].s.a())))),
            ]),
        );
    }
    let path = output.with_extension("reach_keys.json");
    let data = obj([
        ("clip", clip.clone()),
        ("fps", J::Num(fps)),
        ("frames", num(n)),
        ("entries", arr(reach.baked_entries.clone())),
        ("nodes", J::Obj(nodes)),
    ]);
    crate::batch::save(&path, &data)?;
    Ok(obj([
        ("path", st(path.to_str().ok_or("invalid sidecar path")?)),
        ("nodes", num(reach.spans.len())),
        ("frames", arr([num(lo), num(hi)])),
    ]))
}

/// Validate a proposed value against a copy. The exported clip always uses the request as supplied.
fn reach_candidates(m: &Model, spec: &J, gate: &J, n: usize, unit_cm: f64) -> R<(Vec<J>, Vec<J>)> {
    let failures = gate["failures"].list()?;
    let max_val = |metric: &str, target: Option<&str>| {
        failures
            .iter()
            .find(|f| {
                f["metric"].s().ok() == Some(metric)
                    && target.is_none_or(|t| f["target"].s().ok() == Some(t))
            })
            .and_then(|f| f["max_val"].f().ok())
    };
    let mesh = max_val("mesh_penetration_cm", None).map(|v| v + 0.3);
    let mut rejected = vec![];
    let mut out = vec![];
    for (i, entry) in spec.list()?.iter().enumerate() {
        if entry["mode"].s().unwrap_or("hand_to_prop") != "hand_to_prop"
            || (entry["prop"] == J::Null && entry["prop_socket"] == J::Null)
        {
            continue;
        }
        let id = entry["id"]
            .s()
            .map_or_else(|_| format!("reach_{i}"), str::to_owned);
        let (issue, delta) = match (max_val("grip_penetration_cm", Some(id.as_str())), mesh) {
            (Some(d), _) => ("grip_penetration_cm", d),
            (None, Some(d)) => ("mesh_penetration_cm", d),
            (None, None) => continue,
        };
        let value = entry["palm_clearance_cm"].opt_f(0.)? + delta.clamp(0.2, 1.5);
        let mut candidate = entry.clone();
        candidate["palm_clearance_cm"] = J::Num(value);
        let mut row = obj([
            ("op", st("clip-edit")),
            ("issue", st(issue)),
            ("path", st(&format!("reach_ik.{i}.palm_clearance_cm"))),
            ("value", J::Num(value)),
        ]);
        match crate::reach::check_entry(m, &candidate, n, unit_cm) {
            Ok(()) => out.push(row),
            Err(e) => {
                row["error"] = st(&e.to_string());
                rejected.push(row);
            }
        }
    }
    Ok((out, rejected))
}

/// `keyposes[].ik` rows (one per goal): the count of goals reached on every judged frame, and a
/// row only for each goal clamped out of reach.
pub(super) fn keypose_misses(rows: Vec<J>) -> J {
    const COLS: [&str; 5] = [
        "keypose",
        "frame",
        "bones",
        "unreachable_deficit_m",
        "unreachable_frames",
    ];
    let (reached, missed): (Vec<J>, Vec<J>) = rows
        .into_iter()
        .partition(|r| r["target_reached"] == J::Bool(true));
    let mut out = columns(
        &COLS,
        missed.iter().map(|r| arr(COLS.map(|c| r[c].clone()))),
    );
    out["reached"] = num(reached.len());
    out
}

/// Model-space yaw (degrees about +Y, 0 = +Z, positive toward +X) of the body's rest front carried
/// by the root (as keyposes.root_rot_deg turns it) and the head, at each keypose that sets
/// root_rot_deg, torso_tilt_deg, bone_rot_deg or turn_deg; None when none does.
pub(super) fn facing(
    m: &Model,
    body: &crate::body::Body,
    keyposes: &J,
    poses: &[Vec<Tr>],
) -> R<Option<J>> {
    let mut keys = vec![];
    for (k, key) in keyposes.list()?.iter().enumerate() {
        if ["root_rot_deg", "torso_tilt_deg", "bone_rot_deg", "turn_deg"]
            .iter()
            .any(|f| key[*f] != J::Null)
        {
            keys.push((k, key["frame"].u()?));
        }
    }
    if keys.is_empty() {
        return Ok(None);
    }
    let root = body.legacy_root(m);
    let rest = m.world(&m.rest);
    let yaw = |w: &World, b: usize| {
        let f = (w[b].decomp().q * rest[b].decomp().q.inv()).rot(body.frame.front);
        J::Num(crate::motion_diff::round4(f.0.atan2(f.2).to_degrees()))
    };
    let rows = keys.into_iter().map(|(k, f)| {
        let w = m.world(&poses[f]);
        arr([
            num(k),
            num(f),
            yaw(&w, root),
            body.head.map_or(J::Null, |h| yaw(&w, h)),
        ])
    });
    Ok(Some(columns(
        &["keypose", "frame", "root_yaw_deg", "head_yaw_deg"],
        rows,
    )))
}

fn verify_gate(j: &J, fps: f64, checks: Vec<J>) -> R<J> {
    let out = Model::load(Path::new(j["output"].s()?))?;
    let mut q = obj([
        ("clip", j["clip"].clone()),
        ("fps", J::Num(fps)),
        ("output_mode", st("gate")),
        ("max_issues", num(crate::gate::max_issues(j))),
    ]);
    if !checks.is_empty() {
        q["grip_checks"] = arr(checks);
    }
    for k in ["config", "thresholds"] {
        if j[k] != J::Null {
            q[k] = j[k].clone();
        }
    }
    crate::quality::reach_gate(&out, &q)
}

pub(super) struct GateStageOut {
    pub(super) total_ms: f64,
    pub(super) physics_baked: Option<J>,
    pub(super) baked_keys: Option<J>,
    pub(super) reach_report: Option<J>,
    pub(super) reach_ms: f64,
    pub(super) gate: J,
    pub(super) suggested_patches: Vec<J>,
    pub(super) auto_rejected_patches: Vec<J>,
}

/// Stage 6: run optional gate verification, emit reach key sidecar, and attach validated patch suggestions.
#[allow(clippy::too_many_arguments)]
pub(super) fn verify_and_suggest_patches(
    m: &Model,
    j: &J,
    poses: &[Vec<Tr>],
    output: &Path,
    fps: f64,
    n: usize,
    unit_cm: f64,
    bake_keys: bool,
    sec: super::stages::SecondaryOut,
    applied: &mut Vec<J>,
    warnings: &mut Vec<J>,
    stage_ms: &mut BTreeMap<&'static str, f64>,
) -> R<GateStageOut> {
    let gate = if j["verify_with_gate"] == J::Bool(true) {
        let t = Instant::now();
        let gate = verify_gate(
            j,
            fps,
            sec.reach
                .as_ref()
                .map_or_else(Vec::new, |r| r.checks.clone()),
        )?;
        lap(stage_ms, "gate", t);
        gate
    } else {
        J::Null
    };
    if sec.reach.is_some() {
        applied.push(st("reach_ik"));
    }
    if let Some(r) = &sec.reach {
        warnings.extend(r.warnings.iter().cloned());
    }
    if sec.reach.is_some() && j["compress_tol_deg"] != J::Null {
        warnings.push(st(
            "compress_tol_deg is lossy: reach_ik contact accuracy is no longer exact",
        ));
    }
    if let Some((_, ws)) = &sec.physics {
        applied.push(st("bake_physics"));
        warnings.extend(ws.iter().map(|w| st(w)));
    }
    let total_ms = sec.total_start.elapsed().as_secs_f64() * 1e3;
    let physics_baked = sec.physics.map(|(pb, _)| pb);
    let baked_keys = if let Some(r) = &sec.reach
        && bake_keys
    {
        Some(write_reach_keys(m, poses, r, output, &j["clip"], fps, n)?)
    } else {
        None
    };
    let reach_report = sec.reach.map(|r| r.report);
    let (suggested_patches, auto_rejected_patches) = if gate != J::Null {
        reach_candidates(m, &j["reach_ik"], &gate, n, unit_cm)?
    } else {
        (vec![], vec![])
    };
    Ok(GateStageOut {
        total_ms,
        physics_baked,
        baked_keys,
        reach_report,
        reach_ms: sec.reach_ms,
        gate,
        suggested_patches,
        auto_rejected_patches,
    })
}
