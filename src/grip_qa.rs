use crate::{
    R,
    body::Body,
    fail,
    gate::merge_frames,
    json::*,
    math::{M, Q, V},
    mesh_bvh::{Aabb, FlatBvh, MeshCollisionAsset, mesh_display_name, tri_tri_intersect},
    model::{Model, World},
    motion_diff::round4,
};
use std::collections::BTreeSet;

/// Orthonormalizes a 3x3 basis in `M.0` and converts it to a unit quaternion `[x, y, z, w]`.
pub fn mat_to_quat(m: M) -> Q {
    let c0 = m.0[0];
    let c1 = m.0[1];
    let c2 = m.0[2];
    let x = if c0.len() > 1e-12 {
        c0.unit()
    } else {
        V(1.0, 0.0, 0.0)
    };
    let y_raw = c1 - x * c1.dot(x);
    let y = if y_raw.len() > 1e-12 {
        y_raw.unit()
    } else {
        x.perp()
    };
    let mut z = x.cross(y);
    if z.dot(c2) < 0.0 {
        z = -z;
    }
    let m00 = x.0;
    let m01 = y.0;
    let m02 = z.0;
    let m10 = x.1;
    let m11 = y.1;
    let m12 = z.1;
    let m20 = x.2;
    let m21 = y.2;
    let m22 = z.2;

    let tr = m00 + m11 + m22;
    if tr > 0.0 {
        let s = (tr + 1.0).sqrt() * 2.0;
        Q(
            V((m21 - m12) / s, (m02 - m20) / s, (m10 - m01) / s),
            0.25 * s,
        )
        .unit()
    } else if m00 > m11 && m00 > m22 {
        let s = (1.0 + m00 - m11 - m22).sqrt() * 2.0;
        Q(
            V(0.25 * s, (m01 + m10) / s, (m02 + m20) / s),
            (m21 - m12) / s,
        )
        .unit()
    } else if m11 > m22 {
        let s = (1.0 + m11 - m00 - m22).sqrt() * 2.0;
        Q(
            V((m01 + m10) / s, 0.25 * s, (m12 + m21) / s),
            (m02 - m20) / s,
        )
        .unit()
    } else {
        let s = (1.0 + m22 - m00 - m11).sqrt() * 2.0;
        Q(
            V((m02 + m20) / s, (m12 + m21) / s, 0.25 * s),
            (m10 - m01) / s,
        )
        .unit()
    }
}

#[inline]
fn quat_angle_deg(a: Q, b: Q) -> f64 {
    2.0 * a.dot(b).abs().clamp(0.0, 1.0).acos().to_degrees()
}

fn resolve_bone(m: &Model, body: &Body, name: &str) -> R<usize> {
    if let Ok(id) = m.id(name) {
        return Ok(id);
    }
    let stripped = crate::rig::strip_rig_prefix(name);
    if let Some(id) = m.names.iter().position(|n| {
        crate::rig::strip_rig_prefix(n).eq_ignore_ascii_case(stripped)
            || n.eq_ignore_ascii_case(name)
    }) {
        return Ok(id);
    }
    let low = name.to_ascii_lowercase().replace(['_', '-', ':'], "");
    let role = match low.as_str() {
        "righthand" | "handr" | "rhand" => "hand.R",
        "lefthand" | "handl" | "lhand" => "hand.L",
        "rightfoot" | "footr" | "rfoot" => "foot.R",
        "leftfoot" | "footl" | "lfoot" => "foot.L",
        "head" => "head",
        "pelvis" | "hips" => "pelvis",
        _ => name,
    };
    body.role(role)
        .ok_or_else(|| format!("grip_checks: unknown hand_bone '{name}'").into())
}

fn collect_bone_subtree(m: &Model, root: usize) -> BTreeSet<usize> {
    let mut set = BTreeSet::new();
    set.insert(root);
    for &node in &m.order {
        if let Some(p) = m.parent.get(node).copied().flatten()
            && set.contains(&p)
        {
            set.insert(node);
        }
    }
    set
}

fn resolve_prop_target(m: &Model, prop_name: &str) -> R<(usize, Vec<usize>)> {
    let low = prop_name.to_ascii_lowercase();
    let mut matched_meshes = Vec::new();
    for (idx, _) in m.meshes.iter().enumerate() {
        let dn = mesh_display_name(m, idx).to_ascii_lowercase();
        if dn == low || dn.contains(&low) {
            matched_meshes.push(idx);
        }
    }
    let node_id = m
        .id(prop_name)
        .ok()
        .or_else(|| {
            m.names
                .iter()
                .position(|n| n.to_ascii_lowercase().contains(&low))
        })
        .or_else(|| matched_meshes.first().map(|&mi| m.meshes[mi].node));
    let Some(node) = node_id else {
        return fail(&format!("grip_checks: unknown prop '{prop_name}'"));
    };
    if matched_meshes.is_empty() {
        let sub = collect_bone_subtree(m, node);
        for (idx, mesh) in m.meshes.iter().enumerate() {
            if sub.contains(&mesh.node) {
                matched_meshes.push(idx);
            }
        }
    }
    Ok((node, matched_meshes))
}

#[derive(Clone, Debug)]
pub enum GripMode {
    LocalAnchor {
        prop_node: usize,
        prop_anchor: V,
        hand_offset: V,
    },
    Socket {
        socket_node: usize,
        hand_offset: V,
    },
    SurfaceContact {
        prop_meshes: Vec<usize>,
        prop_double_sided: Vec<bool>,
        hand_verts: Vec<(usize, Vec<usize>)>,
        hand_fallback_nodes: Vec<usize>,
        max_gap_cm: f64,
        max_penetration_cm: f64,
    },
}

#[derive(Clone, Debug)]
pub struct GripSpec {
    pub id: String,
    pub mode_label: &'static str,
    pub hand_bone: usize,
    pub active_start: usize,
    pub active_end: usize,
    pub max_distance_cm: f64,
    pub max_angle_deg: f64,
    pub expected_rel_rot: Option<Q>,
    pub rot_ref_node: Option<usize>,
    pub mode: GripMode,
}

/// Non-destructive correction candidate for a grip error (never applied to the scene).
#[derive(Clone, Copy, Debug)]
pub enum GripFix {
    /// Hand-point -> prop anchor/socket translation (cm) that would close the drift.
    Snap([f64; 3]),
    /// surface_contact: fix via a `palm_clearance_cm` delta sized from the reported metric.
    PalmClearance,
}

#[derive(Clone, Copy, Debug)]
pub struct GripFrameSample {
    pub fix: GripFix,
    pub drift_cm: f64,
    pub pen_cm: f64,
    pub angle_deg: f64,
    pub failed_dist: bool,
    pub failed_pen: bool,
    pub failed_angle: bool,
    pub focus_pos: [f64; 3],
}

#[derive(Clone, Debug)]
pub struct GripConstraintSummary {
    pub id: String,
    pub mode: &'static str,
    pub status: &'static str,
    pub active_frames: [usize; 2],
    pub failed_frames: Vec<usize>,
    pub frame_ranges: String,
    pub max_drift_cm: f64,
    pub mean_drift_cm: f64,
    pub max_penetration_cm: f64,
    pub max_angle_deg: f64,
    pub failed_dist: bool,
    pub failed_pen: bool,
    pub failed_angle: bool,
    pub peak_frame: usize,
    pub focus_pos: [f64; 3],
    pub fix: GripFix,
}

impl GripConstraintSummary {
    pub fn to_json(&self) -> J {
        let mut out = obj([
            ("id", st(&self.id)),
            ("mode", st(self.mode)),
            ("status", st(self.status)),
            (
                "active_frames",
                arr([num(self.active_frames[0]), num(self.active_frames[1])]),
            ),
            ("frame_ranges", st(&self.frame_ranges)),
            // 1e-4 steps: tolerances go down to 0.05 cm, below a 0.1 rounding step.
            ("max_drift_cm", J::Num(round4(self.max_drift_cm))),
            ("mean_drift_cm", J::Num(round4(self.mean_drift_cm))),
            ("peak_frame", num(self.peak_frame)),
            ("focus_pos", nums(crate::gate::round1_pos(self.focus_pos))),
        ]);
        if self.mode == "surface_contact" || self.max_penetration_cm > 0.0 {
            out["max_penetration_cm"] = J::Num(round4(self.max_penetration_cm));
        }
        if self.max_angle_deg > 0.0 || self.failed_angle {
            out["max_angle_deg"] = J::Num(round4(self.max_angle_deg));
        }
        out
    }
}

pub struct GripConstraintSet {
    pub specs: Vec<GripSpec>,
    pub prop_names: BTreeSet<String>,
    pub unit_scale_to_cm: f64,
}

impl GripConstraintSet {
    pub fn parse(
        m: &Model,
        j: &J,
        body: &Body,
        worlds: &[World],
        unit_scale_to_cm: f64,
    ) -> R<Self> {
        let mut specs = Vec::new();
        let mut prop_names = BTreeSet::new();
        let last_f = worlds.len().saturating_sub(1);

        if j["grip_checks"] == J::Null {
            return Ok(Self {
                specs,
                prop_names,
                unit_scale_to_cm,
            });
        }

        for (idx, item) in j["grip_checks"].items()?.iter().enumerate() {
            let id = item["id"]
                .s()
                .map(str::to_owned)
                .unwrap_or_else(|_| format!("grip_{idx}"));
            let hand_name = item["hand_bone"].s()?;
            let hand_bone = resolve_bone(m, body, hand_name)?;

            let (active_start, active_end) = if item["active_frames"] != J::Null {
                let ab = item["active_frames"].numbers::<2>()?;
                let s = (ab[0].round().max(0.0) as usize).min(last_f);
                let e = (ab[1].round().max(0.0) as usize).min(last_f);
                if e < s {
                    return fail(&format!("grip_checks[{id}]: active_frames end < start"));
                }
                (s, e)
            } else {
                (0, last_f)
            };

            let max_distance_cm = item["max_distance_cm"].opt_f(1.5)?;
            let max_angle_deg = item["max_angle_deg"].opt_f(15.0)?;
            let hand_offset = if item["hand_offset"] != J::Null {
                V::from(item["hand_offset"].numbers::<3>()?)
            } else {
                V::default()
            };

            let mode_str = item["mode"].s().unwrap_or("");
            let (mode_label, mode, rot_ref_node) = if mode_str == "surface_contact" {
                let prop_name = item["prop"].s()?;
                prop_names.insert(prop_name.to_string());
                let (prop_node, prop_meshes) = resolve_prop_target(m, prop_name)?;
                if prop_meshes.is_empty() {
                    return fail(&format!(
                        "grip_checks[{id}]: prop '{prop_name}' has no triangle mesh for surface_contact"
                    ));
                }
                let subtree = collect_bone_subtree(m, hand_bone);
                let mut hand_verts = Vec::new();
                for (mi, mesh) in m.meshes.iter().enumerate() {
                    if prop_meshes.contains(&mi) || mesh.binds.is_empty() {
                        continue;
                    }
                    let hand_binds: BTreeSet<usize> = mesh
                        .binds
                        .iter()
                        .enumerate()
                        .filter_map(|(bi, &(bn, _))| subtree.contains(&bn).then_some(bi))
                        .collect();
                    if hand_binds.is_empty() {
                        continue;
                    }
                    let mut vis = Vec::new();
                    for (vi, ws) in mesh.weights.iter().enumerate() {
                        let hw: f64 = ws
                            .iter()
                            .filter(|&&(bi, _)| hand_binds.contains(&bi))
                            .map(|&(_, w)| w)
                            .sum();
                        if hw >= 0.4 {
                            vis.push(vi);
                        }
                    }
                    if !vis.is_empty() {
                        hand_verts.push((mi, vis));
                    }
                }
                let mut fallback_nodes: Vec<usize> = subtree.into_iter().collect();
                if fallback_nodes.is_empty() {
                    fallback_nodes.push(hand_bone);
                }
                let prop_double_sided: Vec<bool> = prop_meshes
                    .iter()
                    .map(|&pmi| m.meshes[pmi].double_sided)
                    .collect();
                let max_gap_cm = item["max_gap_cm"].opt_f(max_distance_cm)?;
                let max_penetration_cm = item["max_penetration_cm"].opt_f(0.5)?;
                (
                    "surface_contact",
                    GripMode::SurfaceContact {
                        prop_meshes,
                        prop_double_sided,
                        hand_verts,
                        hand_fallback_nodes: fallback_nodes,
                        max_gap_cm,
                        max_penetration_cm,
                    },
                    Some(prop_node),
                )
            } else if item["prop_socket"] != J::Null {
                let sock_name = item["prop_socket"].s()?;
                let socket_node = m
                    .id(sock_name)
                    .map_err(|_| format!("grip_checks[{id}]: unknown prop_socket '{sock_name}'"))?;
                if let Ok(prop_name) = item["prop"].s() {
                    prop_names.insert(prop_name.to_string());
                } else if let Some(pn) = m.parent.get(socket_node).copied().flatten() {
                    prop_names.insert(m.names[pn].clone());
                }
                (
                    "socket",
                    GripMode::Socket {
                        socket_node,
                        hand_offset,
                    },
                    Some(socket_node),
                )
            } else {
                let prop_name = item["prop"].s()?;
                prop_names.insert(prop_name.to_string());
                let (prop_node, _) = resolve_prop_target(m, prop_name)?;
                let prop_anchor = if item["prop_anchor"] != J::Null {
                    V::from(item["prop_anchor"].numbers::<3>()?)
                } else {
                    V::default()
                };
                (
                    "local_anchor",
                    GripMode::LocalAnchor {
                        prop_node,
                        prop_anchor,
                        hand_offset,
                    },
                    Some(prop_node),
                )
            };

            let expected_rel_rot = if item["expected_rel_rot"] != J::Null {
                Some(Q::from(item["expected_rel_rot"].numbers::<4>()?))
            } else if item["lock_initial_grip_rotation"] == J::Bool(true) {
                if let (Some(rn), Some(w0)) = (rot_ref_node, worlds.get(active_start)) {
                    let q_hand = mat_to_quat(w0[hand_bone]);
                    let q_prop = mat_to_quat(w0[rn]);
                    Some(q_prop.inv() * q_hand)
                } else {
                    None
                }
            } else {
                None
            };

            specs.push(GripSpec {
                id,
                mode_label,
                hand_bone,
                active_start,
                active_end,
                max_distance_cm,
                max_angle_deg,
                expected_rel_rot,
                rot_ref_node,
                mode,
            });
        }

        Ok(Self {
            specs,
            prop_names,
            unit_scale_to_cm,
        })
    }

    pub fn evaluate_frame(
        &self,
        m: &Model,
        frame: usize,
        w: &World,
        frame_verts: &[Vec<V>],
        frame_bvhs: &[FlatBvh],
        asset: &MeshCollisionAsset,
    ) -> Vec<Option<GripFrameSample>> {
        let mut out = Vec::with_capacity(self.specs.len());
        for spec in &self.specs {
            if frame < spec.active_start || frame > spec.active_end {
                out.push(None);
                continue;
            }
            let (drift_cm, pen_cm, failed_dist, failed_pen, focus_pos, fix) = match &spec.mode {
                GripMode::LocalAnchor {
                    prop_node,
                    prop_anchor,
                    hand_offset,
                } => {
                    let hp = w[spec.hand_bone].pt(*hand_offset);
                    let pp = w[*prop_node].pt(*prop_anchor);
                    let d_cm = (hp - pp).len() * self.unit_scale_to_cm;
                    (
                        d_cm,
                        0.0,
                        d_cm > spec.max_distance_cm,
                        false,
                        ((hp + pp) * 0.5).a(),
                        GripFix::Snap(((pp - hp) * self.unit_scale_to_cm).a()),
                    )
                }
                GripMode::Socket {
                    socket_node,
                    hand_offset,
                } => {
                    let hp = w[spec.hand_bone].pt(*hand_offset);
                    let pp = w[*socket_node].1;
                    let d_cm = (hp - pp).len() * self.unit_scale_to_cm;
                    (
                        d_cm,
                        0.0,
                        d_cm > spec.max_distance_cm,
                        false,
                        ((hp + pp) * 0.5).a(),
                        GripFix::Snap(((pp - hp) * self.unit_scale_to_cm).a()),
                    )
                }
                GripMode::SurfaceContact {
                    prop_meshes,
                    prop_double_sided,
                    hand_verts,
                    hand_fallback_nodes,
                    max_gap_cm,
                    max_penetration_cm,
                } => {
                    let mut min_gap_m = f64::INFINITY;
                    let mut max_pen_m = 0.0f64;
                    let mut focus_gap = w[spec.hand_bone].1;
                    let mut focus_pen = w[spec.hand_bone].1;

                    for (p_idx, &pmi) in prop_meshes.iter().enumerate() {
                        let ma = &asset.meshes[pmi];
                        let pverts = &frame_verts[pmi];
                        let ptris = &m.meshes[pmi].triangles;
                        let pbvh = &frame_bvhs[pmi];
                        let ds_open =
                            !ma.is_closed && prop_double_sided.get(p_idx).copied().unwrap_or(false);
                        if ds_open {
                            let mut min_interior_sd = f64::INFINITY;
                            let mut max_interior_sd = f64::NEG_INFINITY;
                            let mut min_interior_pt = V::default();
                            let mut max_interior_pt = V::default();
                            let mut eval_ds_pt = |p: V| {
                                let (dist, closest, face_n) =
                                    pbvh.nearest_surface(p, pverts, ptris);
                                if !dist.is_finite() {
                                    return;
                                }
                                if dist < min_gap_m {
                                    min_gap_m = dist;
                                    focus_gap = p;
                                }
                                let out_n = face_n * ma.normal_sign;
                                let delta = p - closest;
                                let nd = delta.dot(out_n);
                                let tang = delta - out_n * nd;
                                if tang.dot(tang) <= 1e-12 {
                                    if nd < min_interior_sd {
                                        min_interior_sd = nd;
                                        min_interior_pt = p;
                                    }
                                    if nd > max_interior_sd {
                                        max_interior_sd = nd;
                                        max_interior_pt = p;
                                    }
                                }
                            };
                            if !hand_verts.is_empty() {
                                for (mi, vis) in hand_verts {
                                    for &vi in vis {
                                        eval_ds_pt(frame_verts[*mi][vi]);
                                    }
                                }
                            } else {
                                for &bn in hand_fallback_nodes {
                                    eval_ds_pt(w[bn].1);
                                }
                            }
                            if min_interior_sd < -1e-4 && max_interior_sd > 1e-4 {
                                min_gap_m = min_gap_m.min(0.0);
                                let (depth, pt) = if -min_interior_sd <= max_interior_sd {
                                    (-min_interior_sd, min_interior_pt)
                                } else {
                                    (max_interior_sd, max_interior_pt)
                                };
                                if depth > max_pen_m {
                                    max_pen_m = depth;
                                    focus_pen = pt;
                                }
                            }
                            for (mi, vis) in hand_verts {
                                let mut in_hand = vec![false; m.meshes[*mi].verts.len()];
                                for &vi in vis {
                                    in_hand[vi] = true;
                                }
                                let hverts = &frame_verts[*mi];
                                for &[a0, a1, a2] in &m.meshes[*mi].triangles {
                                    if !(in_hand[a0] || in_hand[a1] || in_hand[a2]) {
                                        continue;
                                    }
                                    let (va0, va1, va2) = (hverts[a0], hverts[a1], hverts[a2]);
                                    let tri_bb = Aabb::from_tri(va0, va1, va2);
                                    pbvh.visit_overlaps(tri_bb, |ti| {
                                        let [b0, b1, b2] = ptris[ti as usize];
                                        let (vb0, vb1, vb2) = (pverts[b0], pverts[b1], pverts[b2]);
                                        if let Some(hit_pt) =
                                            tri_tri_intersect(va0, va1, va2, vb0, vb1, vb2)
                                        {
                                            let pn = (vb1 - vb0).cross(vb2 - vb0);
                                            if pn.dot(pn) > 1e-22 {
                                                let pn_u = pn.unit();
                                                let d0 = (va0 - vb0).dot(pn_u);
                                                let d1 = (va1 - vb0).dot(pn_u);
                                                let d2 = (va2 - vb0).dot(pn_u);
                                                let d_min = d0.min(d1).min(d2);
                                                let d_max = d0.max(d1).max(d2);
                                                if d_min < -1e-6 && d_max > 1e-6 {
                                                    min_gap_m = min_gap_m.min(0.0);
                                                    let depth = (-d_min).min(d_max);
                                                    if depth > max_pen_m {
                                                        max_pen_m = depth;
                                                        focus_pen = hit_pt;
                                                    }
                                                }
                                            }
                                        }
                                    });
                                }
                            }
                        } else {
                            let mut eval_pt = |p: V| {
                                let (sd, _) = pbvh.signed_distance(
                                    p,
                                    pverts,
                                    ptris,
                                    ma.is_closed,
                                    ma.normal_sign,
                                );
                                if sd >= 0.0 {
                                    if sd < min_gap_m {
                                        min_gap_m = sd;
                                        focus_gap = p;
                                    }
                                } else {
                                    min_gap_m = min_gap_m.min(0.0);
                                    let pd = -sd;
                                    if pd > max_pen_m {
                                        max_pen_m = pd;
                                        focus_pen = p;
                                    }
                                }
                            };
                            if !hand_verts.is_empty() {
                                for (mi, vis) in hand_verts {
                                    for &vi in vis {
                                        eval_pt(frame_verts[*mi][vi]);
                                    }
                                }
                            } else {
                                for &bn in hand_fallback_nodes {
                                    eval_pt(w[bn].1);
                                }
                            }
                        }
                    }

                    let gap_cm = if min_gap_m.is_finite() {
                        min_gap_m.max(0.0) * self.unit_scale_to_cm
                    } else {
                        0.0
                    };
                    let pen_cm = max_pen_m * self.unit_scale_to_cm;
                    let fd = gap_cm > *max_gap_cm;
                    let fp = pen_cm > *max_penetration_cm;
                    let fpos = if fp && (!fd || pen_cm >= gap_cm) {
                        focus_pen.a()
                    } else {
                        focus_gap.a()
                    };
                    (gap_cm, pen_cm, fd, fp, fpos, GripFix::PalmClearance)
                }
            };

            let (angle_deg, failed_angle) =
                if let (Some(exp), Some(rn)) = (spec.expected_rel_rot, spec.rot_ref_node) {
                    let q_hand = mat_to_quat(w[spec.hand_bone]);
                    let q_prop = mat_to_quat(w[rn]);
                    let q_rel = q_prop.inv() * q_hand;
                    let deg = quat_angle_deg(q_rel, exp);
                    (deg, deg > spec.max_angle_deg)
                } else {
                    (0.0, false)
                };

            out.push(Some(GripFrameSample {
                fix,
                drift_cm,
                pen_cm,
                angle_deg,
                failed_dist,
                failed_pen,
                failed_angle,
                focus_pos,
            }));
        }
        out
    }

    pub fn aggregate(
        &self,
        per_frame: &[Vec<Option<GripFrameSample>>],
    ) -> Vec<GripConstraintSummary> {
        let mut summaries = Vec::with_capacity(self.specs.len());
        for (ci, spec) in self.specs.iter().enumerate() {
            let mut count = 0usize;
            let mut sum_drift = 0.0f64;
            let mut max_drift = 0.0f64;
            let mut max_pen = 0.0f64;
            let mut max_angle = 0.0f64;
            let mut any_fd = false;
            let mut any_fp = false;
            let mut any_fa = false;
            let mut failed_frames = Vec::new();
            let mut peak_frame = spec.active_start;
            let mut peak_score = (0, -1.0, false);
            let mut focus_pos = [0.0; 3];
            let mut fix = GripFix::PalmClearance;

            for (f, row) in per_frame.iter().enumerate() {
                let Some(Some(s)) = row.get(ci) else {
                    continue;
                };
                count += 1;
                sum_drift += s.drift_cm;
                max_drift = max_drift.max(s.drift_cm);
                max_pen = max_pen.max(s.pen_cm);
                max_angle = max_angle.max(s.angle_deg);
                any_fd |= s.failed_dist;
                any_fp |= s.failed_pen;
                any_fa |= s.failed_angle;
                let any_fail = s.failed_dist || s.failed_pen || s.failed_angle;
                if any_fail {
                    failed_frames.push(f);
                }
                // Match grip_failure: failed distances outrank angles, with penetration
                // winning equal distances. Keep the composite score for passing checks.
                let score = if s.failed_pen {
                    (2, s.pen_cm, true)
                } else if s.failed_dist {
                    (2, s.drift_cm, false)
                } else if s.failed_angle {
                    (1, s.angle_deg, false)
                } else {
                    (0, s.drift_cm.max(s.pen_cm) + s.angle_deg * 0.25, false)
                };
                if score > peak_score {
                    peak_score = score;
                    peak_frame = f;
                    focus_pos = s.focus_pos;
                    fix = s.fix;
                }
            }

            let status = if failed_frames.is_empty() {
                "PASS"
            } else {
                "FAIL"
            };
            summaries.push(GripConstraintSummary {
                id: spec.id.clone(),
                mode: spec.mode_label,
                status,
                active_frames: [spec.active_start, spec.active_end],
                frame_ranges: merge_frames(&failed_frames),
                failed_frames,
                max_drift_cm: max_drift,
                mean_drift_cm: if count > 0 {
                    sum_drift / count as f64
                } else {
                    0.0
                },
                max_penetration_cm: max_pen,
                max_angle_deg: max_angle,
                failed_dist: any_fd,
                failed_pen: any_fp,
                failed_angle: any_fa,
                peak_frame,
                focus_pos,
                fix,
            });
        }
        summaries
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mat_to_quat_matches_axis_angle_rotation() {
        let q = Q::arc(
            V::Y,
            V(
                0.0,
                std::f64::consts::FRAC_1_SQRT_2,
                std::f64::consts::FRAC_1_SQRT_2,
            ),
        );
        let m = crate::math::Tr {
            q,
            ..Default::default()
        }
        .mat();
        let recovered = mat_to_quat(m);
        let err = quat_angle_deg(q, recovered);
        assert!(err < 1e-6, "quaternion roundtrip error: {err} deg");
    }
}
