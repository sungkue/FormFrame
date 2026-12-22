use super::score_input::Setup;
use super::{angle, local};
use crate::gate::GateIssue;
use crate::{R, fail, json::*, math::*, model::*};
use std::collections::BTreeMap;
use std::path::Path;

pub(super) struct DiagOutput {
    pub(super) frame_jumps: J,
    pub(super) provenance: J,
    pub(super) support_checks: Option<Vec<J>>,
    pub(super) support_handoffs: Vec<J>,
    pub(super) cloth_checks: Option<Vec<J>>,
    pub(super) gate_issues: Vec<GateIssue>,
    pub(super) failed: bool,
}

pub(super) fn evaluate(
    m: &Model,
    j: &J,
    s: &Setup,
    worlds: &[World],
    load: &dyn Fn(&Path) -> R<std::sync::Arc<Model>>,
) -> R<DiagOutput> {
    let mut gate_issues = Vec::new();
    let mut failed = false;

    let provenance = build_provenance(j, s);
    let (frame_jumps, jump_failed) = evaluate_frame_jumps(m, j, s, worlds, &mut gate_issues)?;
    failed |= jump_failed;

    let (support_checks, support_handoffs, support_failed) = if j["support_checks"] != J::Null {
        let (rows, handoffs, f) = evaluate_support_checks(m, j, s, worlds, load, &mut gate_issues)?;
        (Some(rows), handoffs, f)
    } else {
        (None, Vec::new(), false)
    };
    failed |= support_failed;

    let (cloth_checks, cloth_failed) = if j["cloth_checks"] != J::Null {
        let (rows, f) = evaluate_cloth_checks(m, j, s, worlds, &mut gate_issues)?;
        (Some(rows), f)
    } else {
        (None, false)
    };
    failed |= cloth_failed;

    Ok(DiagOutput {
        frame_jumps,
        provenance,
        support_checks,
        support_handoffs,
        cloth_checks,
        gate_issues,
        failed,
    })
}

fn build_provenance(j: &J, s: &Setup) -> J {
    let model_sha256 = j["model"]
        .s()
        .ok()
        .and_then(|p| crate::batch::sha256::hash_file(Path::new(p)).ok());
    obj([
        ("model", j["model"].clone()),
        ("model_sha256", model_sha256.map_or(J::Null, |h| st(&h))),
        ("clip", j["clip"].clone()),
        ("fps", J::Num(s.fps)),
        ("frame_range", arr([num(0), num(s.n.saturating_sub(1))])),
    ])
}

#[derive(Clone, Default)]
struct PeakRec {
    bone: String,
    bone_idx: usize,
    frame: usize,
    value: f64,
}

impl PeakRec {
    fn see(&mut self, bone: &str, bone_idx: usize, frame: usize, value: f64) {
        if value > self.value {
            self.bone = bone.to_owned();
            self.bone_idx = bone_idx;
            self.frame = frame;
            self.value = value;
        }
    }
    fn to_json(&self) -> J {
        if self.bone.is_empty() {
            obj([("bone", J::Null), ("frame", num(0)), ("value", J::Num(0.0))])
        } else {
            obj([
                ("bone", st(&self.bone)),
                ("frame", num(self.frame)),
                ("value", J::Num(round3(self.value))),
            ])
        }
    }
}

fn round3(v: f64) -> f64 {
    if !v.is_finite() {
        return 0.0;
    }
    let r = (v * 1000.0).round() / 1000.0;
    if r == 0.0 { 0.0 } else { r }
}

fn evaluate_frame_jumps(
    m: &Model,
    j: &J,
    s: &Setup,
    worlds: &[World],
    gate_issues: &mut Vec<GateIssue>,
) -> R<(J, bool)> {
    let explicit = j["jump_checks"] != J::Null;
    let jc = &j["jump_checks"];
    if explicit && !matches!(jc, J::Obj(_)) {
        return fail("jump_checks must be an object");
    }
    let max_pos_cm = jc["max_pos_cm"].opt_f(10.0)?;
    let max_rot_deg = jc["max_rot_deg"].opt_f(30.0)?;
    if !max_pos_cm.is_finite() || max_pos_cm < 0.0 || !max_rot_deg.is_finite() || max_rot_deg < 0.0
    {
        return fail("jump_checks thresholds must be non-negative finite numbers");
    }
    let bone_filters: Option<Vec<String>> = if jc["bones"] == J::Null {
        None
    } else {
        Some(
            jc["bones"]
                .list()?
                .iter()
                .map(|v| v.s().map(|name| name.to_ascii_lowercase()))
                .collect::<R<Vec<_>>>()?,
        )
    };
    let matches_filter = |name: &str| -> bool {
        let Some(filters) = &bone_filters else {
            return true;
        };
        let lower = name.to_ascii_lowercase();
        filters.iter().any(|f| lower.contains(f))
    };

    let left_hand = s.rig.arms[0].as_ref().map(|l| l.end);
    let right_hand = s.rig.arms[1].as_ref().map(|l| l.end);
    let mut max_pos = PeakRec::default();
    let mut max_rot = PeakRec::default();
    let mut left_peak = PeakRec::default();
    let mut right_peak = PeakRec::default();
    let mut spikes: Vec<(f64, J)> = Vec::new();
    let mut pos_by_bone: BTreeMap<usize, (PeakRec, Vec<usize>)> = BTreeMap::new();
    let mut rot_by_bone: BTreeMap<usize, (PeakRec, Vec<usize>)> = BTreeMap::new();

    for f in 1..s.n {
        let prev = &worlds[f - 1];
        let curr = &worlds[f];
        for &i in &s.ids {
            let name = m.names[i].as_str();
            if !matches_filter(name) {
                continue;
            }
            let step_cm = (curr[i].1 - prev[i].1).len() * s.unit_scale_to_cm;
            let rot_deg = angle(local(m, curr, i), local(m, prev, i));
            max_pos.see(name, i, f, step_cm);
            max_rot.see(name, i, f, rot_deg);
            if Some(i) == left_hand {
                left_peak.see(name, i, f, step_cm);
            }
            if Some(i) == right_hand {
                right_peak.see(name, i, f, step_cm);
            }
            if step_cm > max_pos_cm {
                let sev = if max_pos_cm > 0.0 {
                    step_cm / max_pos_cm
                } else {
                    1.0 + step_cm
                };
                spikes.push((
                    sev,
                    obj([
                        ("kind", st("pos_cm")),
                        ("bone", st(name)),
                        ("frame", num(f)),
                        ("value", J::Num(round3(step_cm))),
                        ("threshold", J::Num(max_pos_cm)),
                        ("unit", st("cm")),
                    ]),
                ));
                let entry = pos_by_bone.entry(i).or_default();
                entry.0.see(name, i, f, step_cm);
                entry.1.push(f);
            }
            if rot_deg > max_rot_deg {
                let sev = if max_rot_deg > 0.0 {
                    rot_deg / max_rot_deg
                } else {
                    1.0 + rot_deg
                };
                spikes.push((
                    sev,
                    obj([
                        ("kind", st("rot_deg")),
                        ("bone", st(name)),
                        ("frame", num(f)),
                        ("value", J::Num(round3(rot_deg))),
                        ("threshold", J::Num(max_rot_deg)),
                        ("unit", st("deg")),
                    ]),
                ));
                let entry = rot_by_bone.entry(i).or_default();
                entry.0.see(name, i, f, rot_deg);
                entry.1.push(f);
            }
        }
    }

    spikes.sort_by(|a, b| b.0.total_cmp(&a.0));
    spikes.truncate(32);

    let failed = explicit && (!pos_by_bone.is_empty() || !rot_by_bone.is_empty());
    if explicit {
        for (idx, (pk, frames)) in pos_by_bone {
            let sev = if max_pos_cm > 0.0 {
                pk.value / max_pos_cm
            } else {
                10.0 + pk.value
            };
            let focus = worlds
                .get(pk.frame)
                .and_then(|w| w.get(idx))
                .map(|t| t.1.a());
            gate_issues.push(
                GateIssue::target(
                    "frame_jump_pos_cm",
                    &pk.bone,
                    sev + 10.0,
                    pk.value,
                    pk.frame,
                    frames,
                    focus,
                )
                .with_threshold(max_pos_cm),
            );
        }
        for (idx, (pk, frames)) in rot_by_bone {
            let sev = if max_rot_deg > 0.0 {
                pk.value / max_rot_deg
            } else {
                10.0 + pk.value
            };
            let focus = worlds
                .get(pk.frame)
                .and_then(|w| w.get(idx))
                .map(|t| t.1.a());
            gate_issues.push(
                GateIssue::target(
                    "frame_jump_rot_deg",
                    &pk.bone,
                    sev + 10.0,
                    pk.value,
                    pk.frame,
                    frames,
                    focus,
                )
                .with_threshold(max_rot_deg),
            );
        }
    }

    let report = obj([
        ("unit_pos", st("cm")),
        ("unit_rot", st("deg")),
        ("max_pos_step_cm", max_pos.to_json()),
        ("max_rot_step_deg", max_rot.to_json()),
        (
            "hands",
            obj([
                ("left", left_peak.to_json()),
                ("right", right_peak.to_json()),
            ]),
        ),
        ("spikes", arr(spikes.into_iter().map(|(_, v)| v))),
    ]);
    Ok((report, failed))
}

enum SupportTarget {
    Box {
        lo: V,
        hi: V,
    },
    Point(V),
    External {
        shells: crate::surface::Shells,
        lo: V,
        hi: V,
    },
}

struct ContactSpan {
    label: String,
    part: usize,
    first_contact_frame: Option<usize>,
    last_contact_frame: Option<usize>,
    liftoff_frame: Option<usize>,
}

/// The bone of `part` (an alias, a bone name or a body role) and the subtrees its patch leaves out:
/// a torso role is that part of the torso alone, without the head, the limbs and the other parts.
fn resolve_part_bone(m: &Model, s: &Setup, part: &str, path: &str) -> R<(usize, Vec<usize>)> {
    let role_hit = match part.to_ascii_lowercase().as_str() {
        "left_foot" | "foot.l" | "l_foot" => s.rig.legs[0].as_ref().map(|l| l.end),
        "right_foot" | "foot.r" | "r_foot" => s.rig.legs[1].as_ref().map(|l| l.end),
        "left_hand" | "hand.l" | "l_hand" => s.rig.arms[0].as_ref().map(|l| l.end),
        "right_hand" | "hand.r" | "r_hand" => s.rig.arms[1].as_ref().map(|l| l.end),
        "head" => s.rig.head,
        _ => None,
    };
    if let Some(id) = role_hit {
        return Ok((id, vec![]));
    }
    let id = s.rig.bone(m, part, path)?;
    let mut cut = vec![];
    if matches!(part, "chest" | "spine" | "pelvis") && s.rig.role(part) == Some(id) {
        let rig = &s.rig;
        cut.extend([rig.pelvis, rig.chest, rig.head]);
        cut.push(rig.neck.first().copied());
        cut.push(rig.tail.first().copied());
        cut.extend(
            rig.arms
                .iter()
                .chain(&rig.legs)
                .flatten()
                .map(|l| l.girdle.or(l.upper).or(Some(l.end))),
        );
        if part == "pelvis" {
            cut.push(rig.spine.first().copied());
        }
    }
    Ok((id, cut.into_iter().flatten().filter(|&i| i != id).collect()))
}

fn part_vertex_patch(m: &Model, bone: usize, cut: &[usize]) -> Vec<(usize, Vec<usize>)> {
    let mut subtree = vec![false; m.names.len()];
    for &i in &m.order {
        subtree[i] = i == bone || m.parent[i].is_some_and(|p| subtree[p]) && !cut.contains(&i);
    }
    let mut patch = Vec::new();
    for (k, mesh) in m.meshes.iter().enumerate() {
        let mut ids: Vec<usize> = mesh
            .weights
            .iter()
            .enumerate()
            .filter_map(|(vi, weights)| {
                let &(j, w) = weights.iter().max_by(|a, b| a.1.total_cmp(&b.1))?;
                (w > 0. && subtree[*mesh.binds.get(j).map(|b| &b.0)?]).then_some(vi)
            })
            .collect();
        if ids.is_empty() && subtree.get(mesh.node).copied().unwrap_or(false) {
            ids = (0..mesh.verts.len()).collect();
        }
        if !ids.is_empty() {
            patch.push((k, ids));
        }
    }
    patch
}

fn point_to_aabb_signed(p: V, lo: V, hi: V) -> f64 {
    let dx = (lo.0 - p.0).max(0.0).max(p.0 - hi.0);
    let dy = (lo.1 - p.1).max(0.0).max(p.1 - hi.1);
    let dz = (lo.2 - p.2).max(0.0).max(p.2 - hi.2);
    if dx > 0.0 || dy > 0.0 || dz > 0.0 {
        (dx * dx + dy * dy + dz * dz).sqrt()
    } else {
        let inside = (p.0 - lo.0)
            .min(hi.0 - p.0)
            .min((p.1 - lo.1).min(hi.1 - p.1))
            .min((p.2 - lo.2).min(hi.2 - p.2));
        -inside
    }
}

fn load_external_target(
    ext: &J,
    load: &dyn Fn(&Path) -> R<std::sync::Arc<Model>>,
) -> R<SupportTarget> {
    let model_path = ext["model"].s()?;
    let ext_model = load(Path::new(model_path))?;
    let xf = crate::assemble::transform(ext)?.mat();
    let world = ext_model.world(&ext_model.rest);
    let filter_nodes: Option<Vec<String>> = if ext["nodes"] == J::Null {
        None
    } else {
        Some(
            ext["nodes"]
                .list()?
                .iter()
                .map(|v| v.s().map(|s| s.to_ascii_lowercase()))
                .collect::<R<Vec<_>>>()?,
        )
    };
    let mut all = Vec::new();
    let mut tris = Vec::new();
    let mut lo = V(f64::INFINITY, f64::INFINITY, f64::INFINITY);
    let mut hi = V(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for mesh in &ext_model.meshes {
        let node_name = ext_model.names[mesh.node].to_ascii_lowercase();
        if let Some(filters) = &filter_nodes
            && !filters.iter().any(|f| node_name.contains(f))
        {
            continue;
        }
        let verts: Vec<V> = mesh.skin(&world).into_iter().map(|v| xf.pt(v)).collect();
        for &v in &verts {
            lo = V(lo.0.min(v.0), lo.1.min(v.1), lo.2.min(v.2));
            hi = V(hi.0.max(v.0), hi.1.max(v.1), hi.2.max(v.2));
        }
        let base = all.len();
        tris.extend(mesh.triangles.iter().map(|t| t.map(|i| i + base)));
        all.extend(verts);
    }
    if tris.is_empty() {
        return fail("support_checks.target.external matched no triangles");
    }
    // one weld over every matched mesh: a body split into primitives by material stays closed
    let shells = crate::surface::Shells::build(&all, &tris);
    Ok(SupportTarget::External { shells, lo, hi })
}

fn parse_frame_span(
    val: &J,
    n: usize,
    default_start: usize,
    default_end: usize,
) -> R<(usize, usize)> {
    if *val == J::Null {
        return Ok((
            default_start.min(n.saturating_sub(1)),
            default_end.min(n.saturating_sub(1)),
        ));
    }
    let arr = val.list()?;
    if arr.len() != 2 {
        return fail("frames span must be [start, end]");
    }
    let start = arr[0].u()?.min(n.saturating_sub(1));
    let end = arr[1].u()?.min(n.saturating_sub(1));
    if start > end {
        return fail("frames start must not exceed end");
    }
    Ok((start, end))
}

fn evaluate_support_checks(
    m: &Model,
    j: &J,
    s: &Setup,
    worlds: &[World],
    load: &dyn Fn(&Path) -> R<std::sync::Arc<Model>>,
    gate_issues: &mut Vec<GateIssue>,
) -> R<(Vec<J>, Vec<J>, bool)> {
    let to_mm = s.unit_scale_to_cm * 10.0;
    let items = j["support_checks"].list()?;
    let mut rows = Vec::with_capacity(items.len());
    let mut contact_spans: Vec<ContactSpan> = Vec::new();
    let mut any_failed = false;

    for (idx, item) in items.iter().enumerate() {
        let part_str = item["part"].s()?;
        let label = item["label"]
            .s()
            .map(str::to_owned)
            .unwrap_or_else(|_| part_str.to_owned());
        let (bone_id, cut) =
            resolve_part_bone(m, s, part_str, &format!("support_checks[{idx}].part"))?;
        let mode = item["mode"].s().unwrap_or("contact");
        if !matches!(mode, "contact" | "clearance") {
            return fail(&format!(
                "support_checks[{idx}].mode must be contact or clearance"
            ));
        }
        let (start_f, end_f) = parse_frame_span(&item["frames"], s.n, 0, s.n.saturating_sub(1))?;
        let default_tol = if mode == "contact" { 5.0 } else { 0.0 };
        let tol_mm = item["tolerance_mm"].opt_f(default_tol)?;
        let required = item["required"] == J::Bool(true);
        let max_gap_limit = if item["max_gap_mm"] != J::Null {
            Some(item["max_gap_mm"].f()?)
        } else {
            None
        };

        let target_obj = &item["target"];
        let target = if target_obj["box"] != J::Null {
            let b = &target_obj["box"];
            let mn: [f64; 3] = b["min"].numbers()?;
            let mx: [f64; 3] = b["max"].numbers()?;
            SupportTarget::Box {
                lo: V(mn[0].min(mx[0]), mn[1].min(mx[1]), mn[2].min(mx[2])),
                hi: V(mn[0].max(mx[0]), mn[1].max(mx[1]), mn[2].max(mx[2])),
            }
        } else if target_obj["point"] != J::Null {
            let pt: [f64; 3] = target_obj["point"].numbers()?;
            SupportTarget::Point(V::from(pt))
        } else if target_obj["external"] != J::Null {
            load_external_target(&target_obj["external"], load)?
        } else {
            return fail(&format!(
                "support_checks[{idx}].target must specify box, point, or external"
            ));
        };

        let patch = part_vertex_patch(m, bone_id, &cut);
        let mut min_signed_dist_mm = f64::INFINITY;
        let mut min_dist_frame = start_f;
        let mut max_gap_mm = 0.0_f64;
        let mut peak_gap_frame = start_f;
        let mut max_aabb_overlap_mm = 0.0_f64;
        let mut max_aabb_overlap_frame = start_f;
        let mut first_contact_frame: Option<usize> = None;
        let mut last_contact_frame: Option<usize> = None;
        let mut liftoff_frame: Option<usize> = None;
        let mut unsupported_frames = Vec::new();
        let mut clearance_failed_frames = Vec::new();
        let mut aabb_only_fp_frames = Vec::new();
        // frames an open target surface leaves the depth, and frames it leaves the verdict, unknown
        let mut depth_unknown_frames = Vec::new();
        let mut unmeasured_frames = Vec::new();

        for (f, w) in worlds.iter().enumerate().take(end_f + 1).skip(start_f) {
            let mut pts = Vec::new();
            for (k, ids) in &patch {
                pts.extend(m.meshes[*k].skin_indices(w, ids.iter().copied()));
            }
            if pts.is_empty() {
                pts.push(w[bone_id].1);
            }

            let mut plo = V(f64::INFINITY, f64::INFINITY, f64::INFINITY);
            let mut phi = V(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
            for &p in &pts {
                plo = V(plo.0.min(p.0), plo.1.min(p.1), plo.2.min(p.2));
                phi = V(phi.0.max(p.0), phi.1.max(p.1), phi.2.max(p.2));
            }

            let aabb_overlap_mm = match &target {
                SupportTarget::Box { lo, hi } | SupportTarget::External { lo, hi, .. } => {
                    let ox = (phi.0.min(hi.0) - plo.0.max(lo.0)).max(0.0);
                    let oy = (phi.1.min(hi.1) - plo.1.max(lo.1)).max(0.0);
                    let oz = (phi.2.min(hi.2) - plo.2.max(lo.2)).max(0.0);
                    if ox > 0.0 && oy > 0.0 && oz > 0.0 {
                        ox.min(oy).min(oz) * to_mm
                    } else {
                        0.0
                    }
                }
                SupportTarget::Point(_) => 0.0,
            };
            if aabb_overlap_mm > max_aabb_overlap_mm {
                max_aabb_overlap_mm = aabb_overlap_mm;
                max_aabb_overlap_frame = f;
            }

            let signed_dist_mm = match &target {
                SupportTarget::Box { lo, hi } => pts
                    .iter()
                    .map(|&p| point_to_aabb_signed(p, *lo, *hi) * to_mm)
                    .fold(f64::INFINITY, f64::min),
                SupportTarget::Point(pt) => pts
                    .iter()
                    .map(|&p| (p - *pt).len() * to_mm)
                    .fold(f64::INFINITY, f64::min),
                SupportTarget::External { shells, .. } => {
                    pts.iter()
                        .map(|&p| shells.signed_distance(p))
                        .fold(f64::INFINITY, f64::min)
                        * to_mm
                }
            };

            if signed_dist_mm < min_signed_dist_mm {
                min_signed_dist_mm = signed_dist_mm;
                min_dist_frame = f;
            }
            if signed_dist_mm > max_gap_mm {
                max_gap_mm = signed_dist_mm;
                peak_gap_frame = f;
            }
            // inside a closed piece the depth is known whatever an open one next to it does
            let depth_unknown = signed_dist_mm >= 0.
                && matches!(&target, SupportTarget::External { shells, .. }
                    if shells.may_be_behind_open(plo, phi));
            if depth_unknown {
                depth_unknown_frames.push(f);
            }

            if mode == "contact" {
                if signed_dist_mm <= tol_mm {
                    first_contact_frame.get_or_insert(f);
                    last_contact_frame = Some(f);
                } else if depth_unknown {
                    unmeasured_frames.push(f);
                } else {
                    if first_contact_frame.is_some() && liftoff_frame.is_none() {
                        liftoff_frame = Some(f);
                    }
                    unsupported_frames.push(f);
                }
            } else {
                if signed_dist_mm < tol_mm {
                    clearance_failed_frames.push(f);
                } else if depth_unknown {
                    unmeasured_frames.push(f);
                } else if aabb_overlap_mm > 0.0 && signed_dist_mm > tol_mm {
                    aabb_only_fp_frames.push(f);
                }
            }
        }

        let focus = worlds
            .get(peak_gap_frame)
            .and_then(|w| w.get(bone_id))
            .map(|t| t.1.a());
        let row_failed = if mode == "contact" {
            (required && !unsupported_frames.is_empty())
                || max_gap_limit.is_some_and(|lim| max_gap_mm > lim)
        } else {
            (required && !clearance_failed_frames.is_empty())
                || max_gap_limit.is_some_and(|lim| -min_signed_dist_mm > lim)
        };
        if row_failed {
            any_failed = true;
            let (metric, val, frames) = if mode == "contact" {
                ("support_gap_mm", max_gap_mm, unsupported_frames.clone())
            } else {
                (
                    "clearance_penetration_mm",
                    (-min_signed_dist_mm).max(0.0),
                    clearance_failed_frames.clone(),
                )
            };
            let pk_f = if mode == "contact" {
                peak_gap_frame
            } else {
                min_dist_frame
            };
            let mut issue = GateIssue::target(metric, &label, 10.0 + val, val, pk_f, frames, focus);
            if let Some(lim) = max_gap_limit {
                issue = issue.with_threshold(lim);
            }
            gate_issues.push(issue);
        }
        let row_unmeasured = !row_failed && !unmeasured_frames.is_empty();
        if row_unmeasured && required {
            // a required check that could not be made is not a pass
            any_failed = true;
            gate_issues.push(GateIssue::target(
                "support_unmeasured",
                &label,
                10.0,
                unmeasured_frames.len() as f64,
                unmeasured_frames[0],
                unmeasured_frames.clone(),
                focus,
            ));
        }

        let mut row = obj([
            ("label", st(&label)),
            ("part", st(&m.names[bone_id])),
            ("mode", st(mode)),
            (
                "status",
                st(if row_failed {
                    "FAIL"
                } else if row_unmeasured {
                    "UNMEASURED"
                } else {
                    "PASS"
                }),
            ),
            ("frames", arr([num(start_f), num(end_f)])),
            ("tolerance_mm", J::Num(round3(tol_mm))),
        ]);
        if !depth_unknown_frames.is_empty() {
            row["open_surface_frames"] = st(&crate::gate::merge_frames(&depth_unknown_frames));
            row["unmeasured_frames"] = st(&crate::gate::merge_frames(&unmeasured_frames));
        }
        if mode == "contact" {
            row["first_contact_frame"] = first_contact_frame.map_or(J::Null, num);
            row["last_contact_frame"] = last_contact_frame.map_or(J::Null, num);
            row["liftoff_frame"] = liftoff_frame.map_or(J::Null, num);
            row["min_gap_mm"] = J::Num(round3(min_signed_dist_mm));
            row["max_gap_mm"] = J::Num(round3(max_gap_mm));
            row["peak_gap_frame"] = num(peak_gap_frame);
            row["unsupported_frames"] = st(&crate::gate::merge_frames(&unsupported_frames));
            if first_contact_frame.is_some() {
                contact_spans.push(ContactSpan {
                    label,
                    part: bone_id,
                    first_contact_frame,
                    last_contact_frame,
                    liftoff_frame,
                });
            }
        } else {
            row["max_aabb_overlap_mm"] = J::Num(round3(max_aabb_overlap_mm));
            row["max_aabb_overlap_frame"] = num(max_aabb_overlap_frame);
            row["min_surface_gap_mm"] = J::Num(round3(min_signed_dist_mm));
            row["min_surface_gap_frame"] = num(min_dist_frame);
            row["max_surface_penetration_mm"] =
                if min_signed_dist_mm >= 0.0 && !depth_unknown_frames.is_empty() {
                    J::Null
                } else {
                    J::Num(round3((-min_signed_dist_mm).max(0.0)))
                };
            row["aabb_only_false_positive_frames"] =
                st(&crate::gate::merge_frames(&aabb_only_fp_frames));
            row["clearance_failed_frames"] =
                st(&crate::gate::merge_frames(&clearance_failed_frames));
        }
        rows.push(row);
    }

    contact_spans.sort_by_key(|c| c.first_contact_frame.unwrap_or(usize::MAX));
    let mut handoffs = Vec::new();
    for pair in contact_spans.windows(2) {
        let prev = &pair[0];
        let next = &pair[1];
        if prev.part == next.part && prev.label == next.label {
            continue;
        }
        let prev_liftoff = prev
            .liftoff_frame
            .unwrap_or_else(|| prev.last_contact_frame.unwrap_or(0) + 1);
        let next_contact = next.first_contact_frame.unwrap_or(0);
        let overlap_frames = prev_liftoff.saturating_sub(next_contact);
        let double_airborne_frames = next_contact.saturating_sub(prev_liftoff);
        handoffs.push(obj([
            ("prev", st(&prev.label)),
            ("next", st(&next.label)),
            ("prev_liftoff_frame", num(prev_liftoff)),
            ("next_contact_frame", num(next_contact)),
            ("overlap_frames", num(overlap_frames)),
            ("double_airborne_frames", num(double_airborne_frames)),
        ]));
    }

    Ok((rows, handoffs, any_failed))
}

fn find_matching_meshes(m: &Model, filters: &[String]) -> Vec<usize> {
    let lower: Vec<String> = filters.iter().map(|s| s.to_ascii_lowercase()).collect();
    m.meshes
        .iter()
        .enumerate()
        .filter(|(_, mesh)| {
            let name = m.names[mesh.node].to_ascii_lowercase();
            lower.iter().any(|f| name.contains(f))
        })
        .map(|(idx, _)| idx)
        .collect()
}

fn cloth_frame_vertices(m: &Model, mesh_ids: &[usize], w: &World) -> Vec<V> {
    let mut verts = Vec::new();
    for &mid in mesh_ids {
        verts.extend(m.meshes[mid].skin(w));
    }
    verts
}

fn evaluate_cloth_checks(
    m: &Model,
    j: &J,
    s: &Setup,
    worlds: &[World],
    gate_issues: &mut Vec<GateIssue>,
) -> R<(Vec<J>, bool)> {
    let to_mm = s.unit_scale_to_cm * 10.0;
    let items = j["cloth_checks"].list()?;
    let mut rows = Vec::with_capacity(items.len());
    let mut any_failed = false;

    for (idx, item) in items.iter().enumerate() {
        let filters: Vec<String> = item["meshes"]
            .list()?
            .iter()
            .map(|v| v.s().map(str::to_owned))
            .collect::<R<Vec<_>>>()?;
        if filters.is_empty() {
            return fail(&format!("cloth_checks[{idx}].meshes must not be empty"));
        }
        let mesh_ids = find_matching_meshes(m, &filters);
        if mesh_ids.is_empty() {
            return fail(&format!("cloth_checks[{idx}].meshes matched no meshes"));
        }
        let label = item["label"]
            .s()
            .map(str::to_owned)
            .unwrap_or_else(|_| filters.join("+"));
        let (start_f, end_f) = parse_frame_span(&item["frames"], s.n, 0, s.n.saturating_sub(1))?;
        let base_f = item["baseline_frame"]
            .opt_u(start_f)?
            .min(s.n.saturating_sub(1));

        // Build unique canonical edges over the concatenated vertex array for `mesh_ids`.
        let mut edges = Vec::new();
        let mut v_offset = 0usize;
        for &mid in &mesh_ids {
            let mesh = &m.meshes[mid];
            for &[a, b, c] in &mesh.triangles {
                for (u, v) in [(a, b), (b, c), (c, a)] {
                    let gu = v_offset + u;
                    let gv = v_offset + v;
                    edges.push((gu.min(gv), gu.max(gv)));
                }
            }
            v_offset += mesh.verts.len();
        }
        edges.sort_unstable();
        edges.dedup();

        let base_verts = cloth_frame_vertices(m, &mesh_ids, &worlds[base_f]);
        let rest_edges: Vec<(usize, usize, f64)> = edges
            .into_iter()
            .filter_map(|(u, v)| {
                let d = (base_verts[u] - base_verts[v]).len();
                (d > 1e-7).then_some((u, v, d))
            })
            .collect();

        let mut max_step_mm = 0.0_f64;
        let mut max_step_frame = start_f;
        let mut max_stretch_ratio = 1.0_f64;
        let mut max_stretch_frame = start_f;
        let mut min_stretch_ratio = if rest_edges.is_empty() {
            1.0
        } else {
            f64::INFINITY
        };

        let mut prev_verts = if start_f > 0 {
            Some(cloth_frame_vertices(m, &mesh_ids, &worlds[start_f - 1]))
        } else {
            None
        };
        for f in start_f..=end_f {
            let verts = cloth_frame_vertices(m, &mesh_ids, &worlds[f]);
            if f > start_f
                && let Some(pv) = &prev_verts
            {
                for (a, b) in verts.iter().zip(pv.iter()) {
                    let d_mm = (*a - *b).len() * to_mm;
                    if d_mm > max_step_mm {
                        max_step_mm = d_mm;
                        max_step_frame = f;
                    }
                }
            }
            for &(u, v, rest_len) in &rest_edges {
                let ratio = (verts[u] - verts[v]).len() / rest_len;
                if ratio > max_stretch_ratio {
                    max_stretch_ratio = ratio;
                    max_stretch_frame = f;
                }
                if ratio < min_stretch_ratio {
                    min_stretch_ratio = ratio;
                }
            }
            prev_verts = Some(verts);
        }

        let (settle_rms_speed, settle_max_speed) = if item["settle_end_frame"] != J::Null {
            let sf = item["settle_end_frame"].u()?.min(s.n.saturating_sub(1));
            if sf == 0 {
                (Some(0.0), Some(0.0))
            } else {
                let v0 = cloth_frame_vertices(m, &mesh_ids, &worlds[sf - 1]);
                let v1 = cloth_frame_vertices(m, &mesh_ids, &worlds[sf]);
                let mut sum_sq = 0.0;
                let mut mx = 0.0_f64;
                for (a, b) in v0.iter().zip(v1.iter()) {
                    let sp = (*b - *a).len() * s.fps * s.units;
                    sum_sq += sp * sp;
                    mx = mx.max(sp);
                }
                let rms = if v0.is_empty() {
                    0.0
                } else {
                    (sum_sq / v0.len() as f64).sqrt()
                };
                (Some(rms), Some(mx))
            }
        } else {
            (None, None)
        };

        let mut transitions = Vec::new();
        if item["transition_frames"] != J::Null {
            for tv in item["transition_frames"].list()? {
                let tf = tv.u()?.min(s.n.saturating_sub(1));
                let vc = cloth_frame_vertices(m, &mesh_ids, &worlds[tf]);
                let before_disp = if tf > 0 {
                    let vp = cloth_frame_vertices(m, &mesh_ids, &worlds[tf - 1]);
                    vc.iter()
                        .zip(vp.iter())
                        .map(|(a, b)| (*a - *b).len() * to_mm)
                        .fold(0.0, f64::max)
                } else {
                    0.0
                };
                let after_disp = if tf + 1 < s.n {
                    let vn = cloth_frame_vertices(m, &mesh_ids, &worlds[tf + 1]);
                    vn.iter()
                        .zip(vc.iter())
                        .map(|(a, b)| (*a - *b).len() * to_mm)
                        .fold(0.0, f64::max)
                } else {
                    0.0
                };
                transitions.push(obj([
                    ("frame", num(tf)),
                    ("before_max_disp_mm", J::Num(round3(before_disp))),
                    ("after_max_disp_mm", J::Num(round3(after_disp))),
                ]));
            }
        }

        let seam_json = if item["seam_meshes"] != J::Null {
            let sm = item["seam_meshes"].list()?;
            if sm.len() != 2 {
                return fail(&format!(
                    "cloth_checks[{idx}].seam_meshes must have 2 entries"
                ));
            }
            let ids_a = find_matching_meshes(m, &[sm[0].s()?.to_owned()]);
            let ids_b = find_matching_meshes(m, &[sm[1].s()?.to_owned()]);
            if ids_a.is_empty() || ids_b.is_empty() {
                return fail(&format!(
                    "cloth_checks[{idx}].seam_meshes matched no meshes"
                ));
            }
            let rest_max_mm = item["seam_rest_max_mm"].opt_f(10.0)?;
            let va0 = cloth_frame_vertices(m, &ids_a, &worlds[base_f]);
            let vb0 = cloth_frame_vertices(m, &ids_b, &worlds[base_f]);
            let mut pairs = Vec::new();
            let mut rest_gap_mm = 0.0_f64;
            for (ia, pa) in va0.iter().enumerate() {
                let mut best: Option<(usize, f64)> = None;
                for (ib, pb) in vb0.iter().enumerate() {
                    let d_mm = (*pa - *pb).len() * to_mm;
                    if d_mm <= rest_max_mm && best.is_none_or(|(_, bd)| d_mm < bd) {
                        best = Some((ib, d_mm));
                    }
                }
                if let Some((ib, d_mm)) = best {
                    rest_gap_mm = rest_gap_mm.max(d_mm);
                    pairs.push((ia, ib));
                }
            }
            let mut seam_max_gap_mm = 0.0_f64;
            let mut seam_max_frame = start_f;
            if !pairs.is_empty() {
                for (f, w) in worlds.iter().enumerate().take(end_f + 1).skip(start_f) {
                    let va = cloth_frame_vertices(m, &ids_a, w);
                    let vb = cloth_frame_vertices(m, &ids_b, w);
                    for &(ia, ib) in &pairs {
                        let d_mm = (va[ia] - vb[ib]).len() * to_mm;
                        if d_mm > seam_max_gap_mm {
                            seam_max_gap_mm = d_mm;
                            seam_max_frame = f;
                        }
                    }
                }
            }
            Some((
                obj([
                    ("seam_pair_count", num(pairs.len())),
                    ("rest_gap_mm", J::Num(round3(rest_gap_mm))),
                    ("max_gap_mm", J::Num(round3(seam_max_gap_mm))),
                    ("max_gap_frame", num(seam_max_frame)),
                ]),
                seam_max_gap_mm,
                seam_max_frame,
            ))
        } else {
            None
        };

        let mut row_failed = false;
        if item["max_stretch_ratio"] != J::Null {
            let thr = item["max_stretch_ratio"].f()?;
            if max_stretch_ratio > thr {
                row_failed = true;
                gate_issues.push(
                    GateIssue::target(
                        "cloth_stretch_ratio",
                        &label,
                        10.0 + (max_stretch_ratio - thr),
                        max_stretch_ratio,
                        max_stretch_frame,
                        vec![max_stretch_frame],
                        None,
                    )
                    .with_threshold(thr),
                );
            }
        }
        if item["max_step_mm"] != J::Null {
            let thr = item["max_step_mm"].f()?;
            if max_step_mm > thr {
                row_failed = true;
                gate_issues.push(
                    GateIssue::target(
                        "cloth_step_mm",
                        &label,
                        10.0 + max_step_mm,
                        max_step_mm,
                        max_step_frame,
                        vec![max_step_frame],
                        None,
                    )
                    .with_threshold(thr),
                );
            }
        }
        if let (Some((_, sg, sf)), true) = (&seam_json, item["max_seam_gap_mm"] != J::Null) {
            let thr = item["max_seam_gap_mm"].f()?;
            if *sg > thr {
                row_failed = true;
                gate_issues.push(
                    GateIssue::target(
                        "cloth_seam_gap_mm",
                        &label,
                        10.0 + *sg,
                        *sg,
                        *sf,
                        vec![*sf],
                        None,
                    )
                    .with_threshold(thr),
                );
            }
        }
        if let (Some(max_sp), true) = (settle_max_speed, item["max_settle_speed_m_s"] != J::Null) {
            let thr = item["max_settle_speed_m_s"].f()?;
            if max_sp > thr {
                let sf = item["settle_end_frame"].opt_u(0)?;
                row_failed = true;
                gate_issues.push(
                    GateIssue::target(
                        "cloth_settle_speed_m_s",
                        &label,
                        10.0 + max_sp,
                        max_sp,
                        sf,
                        vec![sf],
                        None,
                    )
                    .with_threshold(thr),
                );
            }
        }
        any_failed |= row_failed;

        let mut row = obj([
            ("label", st(&label)),
            ("status", st(if row_failed { "FAIL" } else { "PASS" })),
            ("frames", arr([num(start_f), num(end_f)])),
            ("baseline_frame", num(base_f)),
            ("max_vertex_step_mm", J::Num(round3(max_step_mm))),
            ("max_vertex_step_frame", num(max_step_frame)),
            ("max_edge_stretch_ratio", J::Num(round3(max_stretch_ratio))),
            ("max_edge_stretch_frame", num(max_stretch_frame)),
            ("min_edge_stretch_ratio", J::Num(round3(min_stretch_ratio))),
        ]);
        if let (Some(rms), Some(mx)) = (settle_rms_speed, settle_max_speed) {
            row["settle_rms_speed_m_s"] = J::Num(round3(rms));
            row["settle_max_speed_m_s"] = J::Num(round3(mx));
        }
        if !transitions.is_empty() {
            row["transitions"] = arr(transitions);
        }
        if let Some((sj, _, _)) = seam_json {
            row["seam"] = sj;
        }
        rows.push(row);
    }

    Ok((rows, any_failed))
}
