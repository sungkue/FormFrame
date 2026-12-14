use crate::{
    R,
    autorig::skeleton::{BranchFrom, branch_of, branch_report, branches_incompatible},
    fail,
    gate::GateIssue,
    json::*,
    math::*,
    model::{Model, facing},
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug)]
struct JointStress {
    id: usize,
    bone: String,
    angle_deg: f64,
    volume_collapse_pct: f64,
    opposite_limb_pull_verts: usize,
    weight_spike_verts: usize,
}

/// Mesh-wide measurements a request `thresholds` object may bound, each with the per-joint value
/// `problem_joints` compares against the same bound.
const BOUNDED: [(&str, Option<&str>); 4] = [
    (
        "total_opposite_pull_verts",
        Some("opposite_limb_pull_verts"),
    ),
    ("max_volume_collapse_pct", Some("volume_collapse_pct")),
    ("total_weight_spike_verts", Some("weight_spike_verts")),
    ("weight_spike_pct", None),
];

/// (0 within, 1 past warn, 2 past fail, the bound crossed) of one `qa_threshold` (direction max:
/// above is past).
fn level(v: f64, t: &J) -> R<(usize, f64)> {
    let min = t["direction"].s().ok() == Some("min");
    let past = |b: f64| if min { v < b } else { v > b };
    let (warn, fail) = (t["warn"].f()?, t["fail"].f()?);
    Ok(if past(fail) {
        (2, fail)
    } else if past(warn) {
        (1, warn)
    } else {
        (0, warn)
    })
}

/// Gate-report order: pull first, then collapse, then spikes.
fn severity(metric: &str, v: f64) -> f64 {
    match metric {
        "opposite_limb_pull_verts" | "total_opposite_pull_verts" => 100.0 + v,
        "volume_collapse_pct" | "max_volume_collapse_pct" => v,
        _ => v.max(1.0),
    }
}

/// `j` with every bound its `thresholds` does not name taken from the built-in gate table
/// (output_mode gate is a request for a verdict).
pub(super) fn gate_request(model: &Model, j: &J) -> J {
    let total_verts: usize = model.meshes.iter().map(|m| m.verts.len()).sum();
    let t = |warn: f64, fail: f64| obj([("warn", J::Num(warn)), ("fail", J::Num(fail))]);
    let mut out = j.clone();
    if out["thresholds"] == J::Null {
        out["thresholds"] = obj([]);
    }
    for (key, bound) in [
        ("total_opposite_pull_verts", t(0.0, 5.0)),
        ("max_volume_collapse_pct", t(18.0, 35.0)),
        // warn-only: no fail bound
        (
            "total_weight_spike_verts",
            t((total_verts / 100).max(8) as f64, f64::INFINITY),
        ),
        ("weight_spike_pct", t(5.0, 5.0)),
    ] {
        if out["thresholds"][key] == J::Null {
            out["thresholds"][key] = bound;
        }
    }
    out
}

fn axis_q(axis: V, deg: f64) -> Q {
    let (s, c) = (deg.to_radians() * 0.5).sin_cos();
    Q(axis.unit() * s, c)
}

fn local_area(verts: &[V], tris: &[[usize; 3]], active: &[bool]) -> f64 {
    let mut sum = 0.0;
    for &[a, b, c] in tris {
        if active[a] || active[b] || active[c] {
            let area = 0.5 * (verts[b] - verts[a]).cross(verts[c] - verts[a]).len();
            sum += area;
        }
    }
    sum
}

/// The `rig_qa` measurements and, when `thresholds` bounds them, the gate rows: each value past a
/// bound with the bound it crossed.
pub fn run_rig_qa(model: &Model, j: &J) -> R<(J, Vec<GateIssue>)> {
    if model.meshes.iter().all(|m| m.binds.is_empty()) {
        return fail("rig_qa requires a skinned model");
    }
    let rest_world = model.world(&model.rest);
    // the facing only picks the bend axes, so a vertical `front` falls back as it always did
    let front = facing(model, &rest_world, j).unwrap_or_else(|_| {
        crate::system::adjusted(
            "front",
            j["front"].clone(),
            nums([0.0, 0.0, 1.0]),
            "front_not_horizontal",
        );
        V(0.0, 0.0, 1.0)
    });
    let hints = model.axis_hints(&rest_world, front);

    let rest_verts: Vec<Vec<V>> = model.meshes.iter().map(|m| m.skin(&rest_world)).collect();
    let (lo, hi) = crate::model::bounds(&rest_verts)?;
    let height = (hi.1 - lo.1).max(0.1);
    let pull_thresh = (0.008 * height).max(0.004);

    let mut angles = Vec::new();
    for v in j["qa_angles_deg"].list()? {
        angles.push(v.f()?);
    }
    if angles.is_empty() {
        angles = vec![90.0, 120.0];
    }
    let twist_deg = j["qa_twist_deg"].opt_f(90.0)?;
    let branches: Vec<(&str, BranchFrom)> = model
        .names
        .iter()
        .map(|n| branch_of(n, &j["branches"]))
        .collect();

    // Dominant bone + branch per vertex
    let mut total_verts = 0usize;
    let mut dom_bone: Vec<Vec<Option<usize>>> = Vec::with_capacity(model.meshes.len());
    for mesh in &model.meshes {
        total_verts += mesh.verts.len();
        let mut d = Vec::with_capacity(mesh.verts.len());
        for ws in &mesh.weights {
            let best = ws
                .iter()
                .max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)))
                .and_then(|&(j_i, _)| mesh.binds.get(j_i).map(|x| x.0));
            d.push(best);
        }
        dom_bone.push(d);
    }

    // Check weight spikes across nearby mesh edges
    let max_edge_len = 0.08 * height;
    let mut spike_verts_by_bone: BTreeMap<usize, BTreeSet<(usize, usize)>> = BTreeMap::new();
    let mut all_spike_verts: BTreeSet<(usize, usize)> = BTreeSet::new();
    for (mi, mesh) in model.meshes.iter().enumerate() {
        if mesh.binds.is_empty() {
            continue;
        }
        let rv = &rest_verts[mi];
        let dense_w = |vi: usize| -> BTreeMap<usize, f64> {
            let mut m = BTreeMap::new();
            for &(bi, w) in mesh.weights.get(vi).into_iter().flatten() {
                if let Some(&(bone_id, _)) = mesh.binds.get(bi) {
                    *m.entry(bone_id).or_default() += w;
                }
            }
            m
        };
        let mut seen_edges = BTreeSet::new();
        for &[a, b, c] in &mesh.triangles {
            for (u, v) in [(a, b), (b, c), (c, a)] {
                let key = if u < v { (u, v) } else { (v, u) };
                if !seen_edges.insert(key) {
                    continue;
                }
                if (rv[u] - rv[v]).len() > max_edge_len {
                    continue;
                }
                let wu = dense_w(u);
                let wv = dense_w(v);
                if wu.is_empty() || wv.is_empty() {
                    continue;
                }
                let mut l1 = 0.0;
                let mut keys: BTreeSet<usize> = wu.keys().copied().collect();
                keys.extend(wv.keys().copied());
                for k in keys {
                    l1 += (wu.get(&k).copied().unwrap_or(0.0) - wv.get(&k).copied().unwrap_or(0.0))
                        .abs();
                }
                if 0.5 * l1 > 0.72 {
                    for vert in [u, v] {
                        all_spike_verts.insert((mi, vert));
                        if let Some(db) = dom_bone[mi][vert] {
                            spike_verts_by_bone
                                .entry(db)
                                .or_default()
                                .insert((mi, vert));
                        }
                    }
                }
            }
        }
    }

    // Discover skinned joints to stress test (exclude leaves without mesh weight and twist helpers)
    let mut has_skinned_child = BTreeSet::new();
    let mut skinned_joints = BTreeSet::new();
    for mesh in &model.meshes {
        for &(j_id, _) in &mesh.binds {
            skinned_joints.insert(j_id);
        }
    }
    for &i in &skinned_joints {
        if let Some(p) = model.parent[i] {
            has_skinned_child.insert(p);
        }
    }

    let mut twist_children: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for &i in &skinned_joints {
        let low = model.names[i].to_ascii_lowercase();
        if (low.contains("twist") || low.contains("roll"))
            && let Some(p) = model.parent[i]
        {
            twist_children.entry(p).or_default().push(i);
        }
    }

    let mut test_joints = Vec::new();
    for &i in &skinned_joints {
        let low = model.names[i].to_ascii_lowercase();
        if low.contains("twist") || low.contains("roll") || low.contains("toe") {
            continue;
        }
        let major = [
            "upper_arm",
            "upperarm",
            "forearm",
            "thigh",
            "shin",
            "calf",
            "spine",
            "chest",
            "head",
            "front_upper",
            "front_shin",
            "hind_upper",
            "hind_shin",
        ]
        .iter()
        .any(|k| low.contains(k));
        if major || has_skinned_child.contains(&i) {
            test_joints.push(i);
        }
    }
    if test_joints.is_empty() {
        test_joints.extend(skinned_joints.iter().copied());
    }
    test_joints.truncate(j["qa_max_joints"].opt_u(test_joints.len())?);

    // Precompute rest seam areas around each bone's vertices
    let mut stress_results = Vec::new();
    let mut max_collapse = 0.0f64;
    let mut total_pull_verts = 0usize;

    for j_id in test_joints {
        let (flex_v, twist_v) = hints.get(&j_id).map_or_else(
            || (V(1.0, 0.0, 0.0), V::Y),
            |h| (V::from(h.flexion_vec), V::from(h.twist_vec)),
        );
        let j_branch = branches[j_id].0;
        let child_twists = twist_children.get(&j_id).cloned().unwrap_or_default();

        // Build active vertex masks (vertices touching j_id or its direct twist children with >= 0.05 weight)
        let mut active_masks = Vec::with_capacity(model.meshes.len());
        for mesh in &model.meshes {
            let mut active = vec![false; mesh.verts.len()];
            for (vi, ws) in mesh.weights.iter().enumerate() {
                for &(bi, w) in ws {
                    if let Some(&(bone_id, _)) = mesh.binds.get(bi)
                        && (bone_id == j_id || child_twists.contains(&bone_id))
                        && w >= 0.05
                    {
                        active[vi] = true;
                    }
                }
            }
            active_masks.push(active);
        }

        let mut worst_pull = 0usize;
        let mut worst_angle = angles[0];
        let mut worst_collapse = 0.0f64;

        // 1. Bend sweep (+angle and -angle around local flexion axis)
        for &ang in &angles {
            for sign in [-1.0, 1.0] {
                let mut pose = model.rest.clone();
                pose[j_id].q = (pose[j_id].q * axis_q(flex_v, ang * sign)).unit();
                let wp = model.world(&pose);
                let mut pull = 0usize;
                for (mi, mesh) in model.meshes.iter().enumerate() {
                    if mesh.binds.is_empty() {
                        continue;
                    }
                    let posed = mesh.skin(&wp);
                    for vi in 0..posed.len() {
                        if let Some(db) = dom_bone[mi][vi]
                            && branches_incompatible(j_branch, branches[db].0)
                            && (posed[vi] - rest_verts[mi][vi]).len() > pull_thresh
                        {
                            pull += 1;
                        }
                    }
                }
                if pull > worst_pull {
                    worst_pull = pull;
                    worst_angle = ang * sign;
                }
            }
        }

        // 2. Twist sweep (+qa_twist_deg around local twist axis — detects candy-wrapper collapse)
        // Distribute 50% roll across all direct children (including child twist bones + limb chain), matching motion::distribute_twist
        let mut pose = model.rest.clone();
        if !child_twists.is_empty() {
            let half_q = axis_q(twist_v, twist_deg * 0.5);
            pose[j_id].q = (pose[j_id].q * half_q).unit();
            for &ci in &model.order {
                if model.parent[ci] == Some(j_id) {
                    pose[ci].q = (half_q * pose[ci].q).unit();
                    pose[ci].t = half_q.rot(pose[ci].t);
                }
            }
        } else {
            pose[j_id].q = (pose[j_id].q * axis_q(twist_v, twist_deg)).unit();
        }
        let wp_tw = model.world(&pose);
        let mut rest_a = 0.0;
        let mut posed_a = 0.0;
        for (mi, mesh) in model.meshes.iter().enumerate() {
            if mesh.binds.is_empty() || mesh.triangles.is_empty() {
                continue;
            }
            let posed = mesh.skin(&wp_tw);
            rest_a += local_area(&rest_verts[mi], &mesh.triangles, &active_masks[mi]);
            posed_a += local_area(&posed, &mesh.triangles, &active_masks[mi]);
        }
        if rest_a > 1e-8 {
            // Check vertex radial pinch toward bone axis as additional volume indicator
            let bone_origin = rest_world[j_id].1;
            let world_tw = rest_world[j_id].dir(twist_v).unit();
            let mut rest_r_sum = 0.0;
            let mut posed_r_sum = 0.0;
            let mut r_cnt = 0usize;
            for (mi, mesh) in model.meshes.iter().enumerate() {
                if mesh.binds.is_empty() {
                    continue;
                }
                let posed = mesh.skin(&wp_tw);
                for (vi, (&p0, &p1)) in rest_verts[mi].iter().zip(&posed).enumerate() {
                    if !active_masks[mi][vi] {
                        continue;
                    }
                    let d0 = p0 - bone_origin;
                    let r0 = (d0 - world_tw * d0.dot(world_tw)).len();
                    let d1 = p1 - bone_origin;
                    let r1 = (d1 - world_tw * d1.dot(world_tw)).len();
                    rest_r_sum += r0;
                    posed_r_sum += r1;
                    r_cnt += 1;
                }
            }
            let area_drop = (1.0 - posed_a / rest_a).clamp(0.0, 1.0);
            let radial_drop = if r_cnt > 0 && rest_r_sum > 1e-8 {
                (1.0 - (posed_r_sum / rest_r_sum).powi(2)).clamp(0.0, 1.0)
            } else {
                0.0
            };
            worst_collapse = area_drop.max(radial_drop) * 100.0;
        }

        let spike_v = spike_verts_by_bone.get(&j_id).map_or(0, |s| s.len());
        max_collapse = max_collapse.max(worst_collapse);
        total_pull_verts += worst_pull;

        stress_results.push(JointStress {
            id: j_id,
            bone: model.names[j_id].clone(),
            angle_deg: worst_angle,
            volume_collapse_pct: worst_collapse,
            opposite_limb_pull_verts: worst_pull,
            weight_spike_verts: spike_v,
        });
    }

    let total_spike_verts = all_spike_verts.len();
    let spike_pct = if total_verts > 0 {
        100.0 * total_spike_verts as f64 / total_verts as f64
    } else {
        0.0
    };

    let thresholds = &j["thresholds"];
    let bound = |key: &str| Some(&thresholds[key]).filter(|t| **t != J::Null);
    let judged = *thresholds != J::Null;
    let measured = [
        total_pull_verts as f64,
        max_collapse,
        total_spike_verts as f64,
        spike_pct,
    ];
    let mut worst = 0;
    let mut over_all = Vec::new();
    let mut issues = Vec::new();
    for (&(key, _), v) in BOUNDED.iter().zip(measured) {
        if let Some(t) = bound(key) {
            let (l, crossed) = level(v, t)?;
            worst = worst.max(l);
            if l > 0 {
                over_all.push(st(key));
                issues.push(
                    GateIssue::target(key, "mesh", severity(key, v), v, 0, vec![0], None)
                        .with_threshold(crossed),
                );
            }
        }
    }

    // Without thresholds every tested joint is listed; with them, those past a warn bound.
    let mut problems = Vec::new();
    for s in &stress_results {
        let per_joint = [
            s.opposite_limb_pull_verts as f64,
            s.volume_collapse_pct,
            s.weight_spike_verts as f64,
        ];
        let mut over = Vec::new();
        for (&(key, joint_key), v) in BOUNDED.iter().zip(per_joint) {
            if let (Some(t), Some(jk)) = (bound(key), joint_key) {
                let (l, crossed) = level(v, t)?;
                // one gate row per joint: the first metric past its bound
                if l > 0 && over.is_empty() {
                    let pos = Some(rest_world[s.id].1.a());
                    issues.push(
                        GateIssue::target(jk, &s.bone, severity(jk, v), v, 0, vec![0], pos)
                            .with_threshold(crossed),
                    );
                }
                if l > 0 {
                    over.push(st(jk));
                }
            }
        }
        if !judged || !over.is_empty() {
            problems.push((s, over));
        }
    }
    problems.sort_by(|(a, _), (b, _)| {
        (b.opposite_limb_pull_verts * 100 + b.weight_spike_verts)
            .cmp(&(a.opposite_limb_pull_verts * 100 + a.weight_spike_verts))
            .then(b.volume_collapse_pct.total_cmp(&a.volume_collapse_pct))
            .then(a.bone.cmp(&b.bone))
    });

    let status = ["pass", "warn", "fail"][worst];
    let mut summary = format!(
        "tested {} joints, max_collapse={max_collapse:.1}%, opposite_pull={total_pull_verts} verts, weight_spikes={total_spike_verts} verts",
        stress_results.len()
    );
    if judged {
        summary = format!("rig_qa {status}: {summary}");
    }

    let mut out = obj([
        ("summary", st(&summary)),
        ("tested_joints", num(stress_results.len())),
        ("max_volume_collapse_pct", J::Num(max_collapse)),
        ("total_opposite_pull_verts", num(total_pull_verts)),
        ("total_weight_spike_verts", num(total_spike_verts)),
        ("weight_spike_pct", J::Num(spike_pct)),
    ]);
    if judged {
        out["status"] = st(status);
    }
    if !over_all.is_empty() {
        out["over"] = arr(over_all);
    }
    let branch_source = branch_report(
        skinned_joints
            .iter()
            .map(|&i| (model.names[i].as_str(), branches[i].1)),
    );
    if branch_source != J::Null {
        out["branch_source"] = branch_source;
    }
    if !problems.is_empty() {
        out["problem_joints"] = arr(problems.into_iter().map(|(p, over)| {
            let mut row = obj([
                ("bone", st(&p.bone)),
                ("tested_angle_deg", J::Num(p.angle_deg)),
                ("volume_collapse_pct", J::Num(p.volume_collapse_pct)),
                ("opposite_limb_pull_verts", num(p.opposite_limb_pull_verts)),
                ("weight_spike_verts", num(p.weight_spike_verts)),
            ]);
            if !over.is_empty() {
                row["over"] = arr(over);
            }
            row
        }));
    }
    // Only one patch is offered: smoothing alone would undo branch isolation, and a re-bind
    // would replace the caller's rig.
    if let Some(t) = bound("total_opposite_pull_verts")
        && level(total_pull_verts as f64, t)?.0 > 0
    {
        out["suggested_patches"] = arr([obj([
            ("op", st("rig")),
            (
                "patch",
                obj([("weight_edit", obj([("isolate_branches", J::Bool(true))]))]),
            ),
            ("reason", st("total_opposite_pull_verts")),
        ])]);
    }
    Ok((out, issues))
}
