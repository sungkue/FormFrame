use crate::{
    R,
    autorig::skeleton::{branch_of_bone, branches_incompatible},
    fail,
    json::*,
    math::*,
    model::{Model, facing},
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug)]
struct JointStress {
    bone: String,
    angle_deg: f64,
    volume_collapse_pct: f64,
    opposite_limb_pull_verts: usize,
    weight_spike_verts: usize,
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

pub fn run_rig_qa(model: &Model, j: &J) -> R<J> {
    if model.meshes.iter().all(|m| m.binds.is_empty()) {
        return fail("rig_qa requires a skinned model");
    }
    let rest_world = model.world(&model.rest);
    let front = facing(model, &rest_world, j).unwrap_or(V(0.0, 0.0, 1.0));
    let hints = model.axis_hints(&rest_world, front);

    let rest_verts: Vec<Vec<V>> = model.meshes.iter().map(|m| m.skin(&rest_world)).collect();
    let (lo, hi) = crate::model::bounds(&rest_verts)?;
    let height = (hi.1 - lo.1).max(0.1);
    let pull_thresh = (0.008 * height).max(0.004);

    let mut angles = Vec::new();
    if j["qa_angles_deg"] != J::Null {
        for v in j["qa_angles_deg"].items()? {
            let d = v.f()?;
            if !(15.0..=150.0).contains(&d) {
                return fail("qa_angles_deg entries must be 15..=150");
            }
            angles.push(d);
        }
    }
    if angles.is_empty() {
        angles = vec![90.0, 120.0];
    }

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
        test_joints.extend(skinned_joints.iter().copied().take(8));
    }
    test_joints.truncate(14);

    // Precompute rest seam areas around each bone's vertices
    let mut stress_results = Vec::new();
    let mut max_collapse = 0.0f64;
    let mut total_pull_verts = 0usize;

    for j_id in test_joints {
        let (flex_v, twist_v) = hints.get(&j_id).map_or_else(
            || (V(1.0, 0.0, 0.0), V::Y),
            |h| (V::from(h.flexion_vec), V::from(h.twist_vec)),
        );
        let j_branch = branch_of_bone(&model.names[j_id]);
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
                            && branches_incompatible(j_branch, branch_of_bone(&model.names[db]))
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

        // 2. Twist sweep (+90 deg around local twist axis — detects candy-wrapper collapse)
        // Distribute 50% roll across all direct children (including child twist bones + limb chain), matching motion::distribute_twist
        let twist_deg = 90.0;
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

    let mut problems: Vec<&JointStress> = stress_results
        .iter()
        .filter(|s| {
            s.opposite_limb_pull_verts > 0
                || s.volume_collapse_pct > 18.0
                || s.weight_spike_verts > 8
        })
        .collect();
    problems.sort_by(|a, b| {
        (b.opposite_limb_pull_verts * 100 + b.weight_spike_verts)
            .cmp(&(a.opposite_limb_pull_verts * 100 + a.weight_spike_verts))
            .then(b.volume_collapse_pct.total_cmp(&a.volume_collapse_pct))
            .then(a.bone.cmp(&b.bone))
    });
    problems.truncate(8);

    let status = if total_pull_verts > 5 || max_collapse > 35.0 || spike_pct > 5.0 {
        "fail"
    } else if total_pull_verts > 0
        || max_collapse > 18.0
        || total_spike_verts > 8.max(total_verts / 100)
    {
        "warn"
    } else {
        "pass"
    };

    let summary = format!(
        "rig_qa {status}: tested {} joints, max_collapse={max_collapse:.1}%, opposite_pull={total_pull_verts} verts, weight_spikes={total_spike_verts} verts",
        stress_results.len()
    );

    let mut patches = Vec::new();
    if total_pull_verts > 0 {
        patches.push(obj([
            ("op", st("rig")),
            (
                "patch",
                obj([
                    ("mode", st("weight_edit")),
                    ("weight_edit", obj([("isolate_branches", J::Bool(true))])),
                ]),
            ),
            (
                "reason",
                st(&format!(
                    "Extreme bend displaced {total_pull_verts} vertices on opposite/incompatible limbs; apply weight_edit with isolate_branches."
                )),
            ),
        ]));
    }
    if max_collapse > 18.0 {
        patches.push(obj([
            ("op", st("rig")),
            (
                "patch",
                obj([
                    ("mode", st("bind")),
                    ("twist_bones", J::Bool(true)),
                    (
                        "weight_edit",
                        obj([(
                            "falloff_curve",
                            obj([("mode", st("smooth")), ("strength", J::Num(1.5))]),
                        )]),
                    ),
                ]),
            ),
            (
                "reason",
                st(&format!(
                    "Candy-wrapper twist collapse reached {max_collapse:.1}%; rebuild with mode 'bind', twist_bones, and smooth joint falloff."
                )),
            ),
        ]));
    }
    if total_spike_verts > 8.max(total_verts / 100) {
        patches.push(obj([
            ("op", st("rig")),
            (
                "patch",
                obj([
                    ("mode", st("weight_edit")),
                    (
                        "weight_edit",
                        obj([
                            (
                                "falloff_curve",
                                obj([("mode", st("smooth")), ("strength", J::Num(1.0))]),
                            ),
                            ("max_influences", num(4)),
                        ]),
                    ),
                ]),
            ),
            (
                "reason",
                st(&format!(
                    "Detected {total_spike_verts} vertices with abrupt neighboring weight transitions; apply gentle smooth pass."
                )),
            ),
        ]));
    }

    let mut out = obj([
        ("status", st(status)),
        ("summary", st(&summary)),
        ("tested_joints", num(stress_results.len())),
        ("max_volume_collapse_pct", J::Num(max_collapse)),
        ("total_opposite_pull_verts", num(total_pull_verts)),
        ("total_weight_spike_verts", num(total_spike_verts)),
    ]);
    if !problems.is_empty() {
        out["problem_joints"] = arr(problems.into_iter().map(|p| {
            obj([
                ("bone", st(&p.bone)),
                ("tested_angle_deg", J::Num(p.angle_deg)),
                ("volume_collapse_pct", J::Num(p.volume_collapse_pct)),
                ("opposite_limb_pull_verts", num(p.opposite_limb_pull_verts)),
                ("weight_spike_verts", num(p.weight_spike_verts)),
            ])
        }));
    }
    if !patches.is_empty() {
        out["suggested_patches"] = arr(patches);
    }
    Ok(out)
}
