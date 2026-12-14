use crate::{
    R,
    dynamics::mass::{MassModel, MassPreset, is_weapon_or_prop_name},
    fail,
    json::*,
    math::*,
    model::{Model, World, side},
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug)]
pub struct JerkSpike {
    pub frame: usize,
    pub time_s: f64,
    pub bone: String,
    pub linear_jerk_m_s3: f64,
    pub angular_accel_deg_s2: f64,
}

#[derive(Clone, Debug)]
pub struct PoppingSpan {
    pub bone: String,
    pub from_frame: usize,
    pub to_frame: usize,
    pub peak_frame: usize,
    pub peak_time_s: f64,
    pub peak_angular_accel_deg_s2: f64,
    pub peak_delta_deg: f64,
    pub cause_hint: &'static str,
}

#[derive(Clone, Debug)]
pub struct ComDriftSpan {
    pub from_frame: usize,
    pub to_frame: usize,
    pub peak_frame: usize,
    pub max_margin_m: f64,
    pub mean_margin_m: f64,
    pub peak_drift_world_xz: [f64; 2],
    pub balance_bone: String,
    pub recommended_trans: [f64; 3],
    pub support_bones: Vec<String>,
    pub contact_source: &'static str,
    pub phase_hint: &'static str,
}

#[derive(Clone, Debug)]
pub struct KineticChainReport {
    pub name: String,
    pub bones: Vec<String>,
    pub peak_times_s: Vec<f64>,
    pub step_delays_ms: Vec<f64>,
    pub total_delay_ms: f64,
    pub pattern: &'static str,
}

/// What `detect_popping_spans` measured on non-exempt frames, the bound it judged the angular
/// acceleration by, and the spans past it.
struct PoppingScan {
    max_accel_deg_s2: f64,
    max_step_deg: f64,
    median_active_accel_deg_s2: f64,
    bound_deg_s2: f64,
    spans: Vec<PoppingSpan>,
}

/// Checks skipped on exempt frames (hitstops, impact_frames, hit_frame, each widened by
/// impact_margin_frames).
const EXEMPT_CHECKS: [&str; 9] = [
    "jerk_spikes",
    "popping_spans",
    "fall_frames",
    "floating_frames",
    "tipping_frames",
    "drift_spans",
    "dash_lean",
    "follow_through_ms",
    "arc_kinks",
];

#[derive(Clone, Debug)]
pub struct KineticsReport {
    pub exempt_frames: Vec<usize>,
    pub max_linear_speed_m_s: f64,
    pub max_linear_accel_m_s2: f64,
    pub max_angular_speed_deg_s: f64,
    pub max_local_angular_accel_deg_s2: f64,
    pub max_local_step_deg: f64,
    pub popping_median_active_accel_deg_s2: f64,
    pub popping_bound_deg_s2: f64,
    pub max_linear_jerk_m_s3: f64,
    pub max_non_exempt_jerk_m_s3: f64,
    pub jerk_spikes: Vec<JerkSpike>,
    pub popping_spans: Vec<PoppingSpan>,
    pub floating_frames: Vec<usize>,
    pub min_floating_clearance_m: f64,
    pub tipping_frames: Vec<(usize, f64)>,
    pub fall_frames: Vec<(usize, f64, f64)>,
    pub reference_height_m: f64,
    pub pelvis_stand_height_m: f64,
    pub max_slow_airborne_clearance_m: f64,
    pub max_support_margin_m: f64,
    pub max_spine_tilt_deg: f64,
    pub max_pelvis_drop_ratio: f64,
    pub up_axis: [f64; 3],
    pub calibrated_floor: f64,
    pub contact_source: &'static str,
    pub drift_spans: Vec<ComDriftSpan>,
    pub dash_lean_active_frames: usize,
    pub dash_expected_lean_deg: f64,
    pub dash_actual_lean_deg: f64,
    pub dash_alignment_error_deg: f64,
    pub kinetic_chains: Vec<KineticChainReport>,
    pub peak_linear_momentum_kg_m_s: f64,
    pub peak_angular_momentum_kg_m2_s: f64,
    pub peak_distal_momentum_kg_m2_s: f64,
    pub peak_momentum_frame: usize,
    pub peak_distal_bone: Option<String>,
    pub peak_distal_speed_m_s: f64,
    pub follow_through_ms: f64,
    pub expected_follow_through_ms: f64,
    pub follow_through_ratio: f64,
    pub braking_torque_nm: f64,
}

pub fn build_exempt_frames(j: &J, cfg: &J, n: usize, fps: f64) -> R<BTreeSet<usize>> {
    let mut out = BTreeSet::new();
    if n == 0 {
        return Ok(out);
    }
    let margin = j["impact_margin_frames"].opt_u(2)?;

    if j["hitstops"] != J::Null {
        for hs in j["hitstops"].items()? {
            let t0 = hs["t"].f()?;
            let dur = hs["duration_s"].f()?;
            let lo = ((t0 - 1.5 / fps) * fps).floor().max(0.0) as usize;
            let hi = ((t0 + dur + 1.5 / fps) * fps).ceil().max(0.0) as usize;
            for f in lo..=hi.min(n - 1) {
                out.insert(f);
            }
        }
    }

    let mut impacts = Vec::new();
    if j["impact_frames"] != J::Null {
        for v in j["impact_frames"].items()? {
            impacts.push(v.u()?);
        }
    }
    for src in [j, cfg] {
        if let Ok(hf) = src["hit_frame"].u() {
            impacts.push(hf);
        }
    }
    for fi in impacts {
        if fi < n {
            for f in fi.saturating_sub(margin)..=fi.saturating_add(margin).min(n - 1) {
                out.insert(f);
            }
        }
    }
    Ok(out)
}

pub(crate) fn convex_hull_xz(mut pts: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
    pts.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    pts.dedup_by(|a, b| (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9);
    if pts.len() <= 2 {
        return pts;
    }
    let cross = |o: (f64, f64), a: (f64, f64), b: (f64, f64)| {
        (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
    };
    let mut lower = Vec::new();
    for p in &pts {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], *p) <= 0.0 {
            lower.pop();
        }
        lower.push(*p);
    }
    let mut upper = Vec::new();
    for p in pts.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], *p) <= 0.0 {
            upper.pop();
        }
        upper.push(*p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

fn nearest_on_segment_2d(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> (f64, f64, f64) {
    let dx = b.0 - a.0;
    let dy = b.1 - a.1;
    let len_sq = dx * dx + dy * dy;
    if len_sq < 1e-14 {
        return (a.0, a.1, (p.0 - a.0).hypot(p.1 - a.1));
    }
    let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len_sq).clamp(0.0, 1.0);
    let qx = a.0 + t * dx;
    let qy = a.1 + t * dy;
    (qx, qy, (p.0 - qx).hypot(p.1 - qy))
}

/// Closest XZ point on convex hull and outside Euclidean distance (`0.0` when inside).
pub(crate) fn pick_balance_target(
    m: &Model,
    mass_model: &MassModel,
    tracked: &[usize],
    foot_ids: &[usize],
) -> (usize, String, f64) {
    let pelvis_node = tracked
        .iter()
        .copied()
        .find(|&b| {
            let s = m.names[b].to_ascii_lowercase();
            s.contains("pelvis") || s.contains("hips")
        })
        .or_else(|| tracked.first().copied())
        .unwrap_or(0);
    let foot_ancestors: BTreeSet<usize> = foot_ids
        .iter()
        .copied()
        .flat_map(|fid| std::iter::successors(Some(fid), |&x| m.parent.get(x).copied().flatten()))
        .collect();
    let balance_node = m
        .order
        .iter()
        .copied()
        .find(|&id| {
            if foot_ancestors.contains(&id) {
                return false;
            }
            let s = m.names[id].to_ascii_lowercase();
            s.contains("spine") || s.contains("chest") || s.contains("torso")
        })
        .unwrap_or(pelvis_node);
    let balance_name = if balance_node < m.names.len() && !m.names[balance_node].is_empty() {
        m.names[balance_node].clone()
    } else {
        format!("#{balance_node}")
    };
    let in_balance_subtree = |mut id: usize| -> bool {
        loop {
            if id == balance_node {
                return true;
            }
            match m.parent.get(id).copied().flatten() {
                Some(p) => id = p,
                None => return false,
            }
        }
    };
    let total_m = mass_model.total_mass_kg.max(1e-6);
    let upper_mass_kg: f64 = if !mass_model.bones.is_empty() {
        mass_model
            .bones
            .iter()
            .filter(|(b, _)| in_balance_subtree(**b))
            .map(|(_, bm)| bm.mass_kg)
            .sum()
    } else {
        let sub_cnt = tracked.iter().filter(|&&b| in_balance_subtree(b)).count() as f64;
        total_m * (sub_cnt / tracked.len().max(1) as f64)
    };
    let gain = (total_m / upper_mass_kg.max(0.15 * total_m)).clamp(1.0, 4.0);
    (balance_node, balance_name, gain)
}

pub(crate) fn nearest_point_on_hull_xz(p: (f64, f64), hull: &[(f64, f64)]) -> (f64, f64, f64) {
    match hull.len() {
        0 => (p.0, p.1, f64::INFINITY),
        1 => (
            hull[0].0,
            hull[0].1,
            (p.0 - hull[0].0).hypot(p.1 - hull[0].1),
        ),
        2 => nearest_on_segment_2d(p, hull[0], hull[1]),
        _ => {
            let mut inside = true;
            let mut min_d = f64::INFINITY;
            let mut best_q = p;
            for i in 0..hull.len() {
                let a = hull[i];
                let b = hull[(i + 1) % hull.len()];
                let cross = (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0);
                if cross < -1e-9 {
                    inside = false;
                }
                let (qx, qy, d) = nearest_on_segment_2d(p, a, b);
                if d < min_d {
                    min_d = d;
                    best_q = (qx, qy);
                }
            }
            if inside {
                (p.0, p.1, 0.0)
            } else {
                (best_q.0, best_q.1, min_d)
            }
        }
    }
}

/// Support margin of the ground point `p`: how far it lies outside the support polygon, the convex
/// `hull` of the contact points dilated by `pad` (every contact a disc of that radius), 0 inside;
/// and the closest hull point.
pub(crate) fn support_margin(p: (f64, f64), hull: &[(f64, f64)], pad: f64) -> ((f64, f64), f64) {
    let (x, z, d) = nearest_point_on_hull_xz(p, hull);
    ((x, z), (d - pad).max(0.0))
}

/// Two unit axes spanning the ground plane under `up`: world X and Z when `up` is within 26 deg
/// of +-Y, so ground coordinates of a Y-up rig are its world (x, z).
pub(crate) fn ground_axes(up: V) -> (V, V) {
    if up.1.abs() > 0.9 {
        return (V(1.0, 0.0, 0.0), V(0.0, 0.0, 1.0));
    }
    let ref_v = if up.0.abs() < 0.9 {
        V(1.0, 0.0, 0.0)
    } else {
        V::Y
    };
    let u = up.cross(ref_v).unit();
    (u, up.cross(u).unit())
}

fn sub_frame_peak(v: &[f64]) -> Option<(usize, f64)> {
    let mut best_i = None;
    let mut best_v = 0.0;
    for (i, &x) in v.iter().enumerate() {
        if x > best_v {
            best_v = x;
            best_i = Some(i);
        }
    }
    let f = best_i?;
    if f > 0 && f + 1 < v.len() {
        let y0 = v[f - 1];
        let y1 = v[f];
        let y2 = v[f + 1];
        let denom = 2.0 * (y0 - 2.0 * y1 + y2);
        if denom.abs() > 1e-9 {
            let shift = ((y0 - y2) / denom).clamp(-0.5, 0.5);
            return Some((f, f as f64 + shift));
        }
    }
    Some((f, f as f64))
}

fn discover_chains(m: &Model, tracked: &[usize]) -> Vec<(String, Vec<usize>)> {
    let tracked_set: BTreeSet<usize> = tracked.iter().copied().collect();
    let find_bone = |terms: &[&str], lr: Option<bool>| -> Option<usize> {
        tracked.iter().copied().find(|&id| {
            let name = &m.names[id];
            let low = name.to_ascii_lowercase();
            side(name) == lr && terms.iter().any(|t| low.contains(t))
        })
    };

    let pelvis = find_bone(&["pelvis", "hips", "root"], None).or_else(|| tracked.first().copied());
    let chest = find_bone(&["chest", "upperchest", "spine2", "spine1", "spine"], None);

    let mut out = Vec::new();
    for (label, lr) in [("L", Some(true)), ("R", Some(false))] {
        let mut arm = Vec::new();
        if let Some(p) = pelvis {
            arm.push(p);
        }
        if let Some(c) = chest
            && !arm.contains(&c)
        {
            arm.push(c);
        }
        for terms in [
            &["upper_arm", "upperarm", "shoulder"][..],
            &["forearm", "lower_arm", "elbow"][..],
            &["hand", "wrist"][..],
        ] {
            if let Some(b) = find_bone(terms, lr)
                && !arm.contains(&b)
            {
                arm.push(b);
            }
        }
        if let Some(&last) = arm.last()
            && let Some(&prop) = tracked
                .iter()
                .find(|&&id| m.parent[id] == Some(last) && is_weapon_or_prop_name(&m.names[id]))
        {
            arm.push(prop);
        }
        if arm.len() >= 3 {
            out.push((format!("arm.{label}"), arm));
        }

        let mut leg = Vec::new();
        if let Some(p) = pelvis {
            leg.push(p);
        }
        for terms in [
            &["thigh", "upleg", "upper_leg", "hip"][..],
            &["shin", "calf", "lower_leg", "knee"][..],
            &["foot", "ankle"][..],
        ] {
            if let Some(b) = find_bone(terms, lr)
                && !leg.contains(&b)
            {
                leg.push(b);
            }
        }
        if leg.len() >= 3 {
            out.push((format!("leg.{label}"), leg));
        }

        let mut quad_front = Vec::new();
        if let Some(p) = pelvis {
            quad_front.push(p);
        }
        if let Some(c) = chest
            && !quad_front.contains(&c)
        {
            quad_front.push(c);
        }
        for terms in [
            &[
                "front_left_thai",
                "front_right_thai",
                "foreleg",
                "front_upper",
            ][..],
            &["front_left_knee", "front_right_knee", "front_lower"][..],
            &["front_left_paw", "front_right_paw", "front_paw"][..],
        ] {
            if let Some(b) = find_bone(terms, lr)
                && !quad_front.contains(&b)
            {
                quad_front.push(b);
            }
        }
        if quad_front.len() >= 3 {
            out.push((format!("front.{label}"), quad_front));
        }
    }

    if out.is_empty() {
        let mut best_chain: Vec<usize> = Vec::new();
        for &id in tracked {
            let mut chain: Vec<usize> = std::iter::successors(Some(id), |&x| m.parent[x])
                .filter(|x| tracked_set.contains(x))
                .collect();
            chain.reverse();
            if chain.len() > best_chain.len() {
                best_chain = chain;
            }
        }
        if best_chain.len() >= 3 {
            out.push(("primary_chain".into(), best_chain));
        }
    }
    out
}

fn resolve_contact_bone(m: &Model, key: &str, tracked: &[usize]) -> Option<usize> {
    if let Ok(id) = m.id(key) {
        return Some(id);
    }
    let low = key.to_ascii_lowercase();
    let want_side = match low.as_str() {
        "l" | "left" => Some(true),
        "r" | "right" => Some(false),
        _ => side(key),
    };
    let is_foot_name = |name: &str| {
        let s = name.to_ascii_lowercase();
        ["foot", "ankle", "toe", "paw"]
            .iter()
            .any(|t| s.contains(t))
    };
    let mut best = None;
    for &id in tracked.iter().chain(m.order.iter()) {
        if !is_foot_name(&m.names[id]) {
            continue;
        }
        let s = m.names[id].to_ascii_lowercase();
        if (s == low || s.contains(&low))
            && (want_side.is_none() || side(&m.names[id]) == want_side)
        {
            return Some(id);
        }
        if best.is_none() && want_side.is_some() && side(&m.names[id]) == want_side {
            best = Some(id);
        }
    }
    best
}

fn parse_contact_entry(val: &J, n: usize) -> R<Option<Vec<bool>>> {
    let Ok(items) = val.items() else {
        return Ok(None);
    };
    if items.is_empty() {
        return Ok(Some(vec![false; n]));
    }
    if items[0].flag().is_ok() {
        let flags: Vec<bool> = items.iter().map(J::flag).collect::<R<_>>()?;
        return Ok((flags.len() == n).then_some(flags));
    }
    if items[0].items().is_ok() {
        let mut flags = vec![false; n];
        for span in items {
            let [a, b] = crate::timeline::pair(span)?;
            if a < n {
                flags[a..=b.min(n - 1)].fill(true);
            }
        }
        return Ok(Some(flags));
    }
    Ok(None)
}

type ContactMasks = Vec<(usize, Vec<bool>)>;

fn parse_explicit_contacts(
    m: &Model,
    j: &J,
    cfg: &J,
    n: usize,
    tracked: &[usize],
) -> R<(ContactMasks, &'static str)> {
    let mut by_bone: BTreeMap<usize, Vec<bool>> = BTreeMap::new();
    let merge_mask = |by_bone: &mut BTreeMap<usize, Vec<bool>>, bone_id: usize, mask: Vec<bool>| {
        by_bone
            .entry(bone_id)
            .and_modify(|prev| {
                for (dst, src) in prev.iter_mut().zip(&mask) {
                    *dst |= *src;
                }
            })
            .or_insert(mask);
    };

    if j["contacts"] != J::Null {
        let doc = crate::input_doc(j, "contacts")?;
        let mut parsed_any_container = false;
        for key in ["contact_spans", "contacts"] {
            if let Ok(map) = doc[key].obj() {
                parsed_any_container = true;
                for (name, val) in map {
                    if let Some(id) = resolve_contact_bone(m, name, tracked)
                        && let Some(mask) = parse_contact_entry(val, n)?
                    {
                        merge_mask(&mut by_bone, id, mask);
                    }
                }
            }
        }
        if !parsed_any_container && let Ok(map) = doc.obj() {
            for (name, val) in map {
                if let Some(id) = resolve_contact_bone(m, name, tracked)
                    && let Some(mask) = parse_contact_entry(val, n)?
                {
                    merge_mask(&mut by_bone, id, mask);
                }
            }
        }
    }

    if by_bone.is_empty() {
        for foot in cfg["feet"].list()? {
            if let Ok(name) = foot["bone"].s()
                && let Some(id) = resolve_contact_bone(m, name, tracked)
                && foot["contacts"] != J::Null
                && let Some(mask) = parse_contact_entry(&foot["contacts"], n)?
            {
                merge_mask(&mut by_bone, id, mask);
            }
        }
    }

    if by_bone.is_empty() {
        Ok((Vec::new(), "inferred"))
    } else {
        Ok((by_bone.into_iter().collect(), "contact_detect"))
    }
}

/// `accel_bounds` [low, high] hold the adaptive bound 3.5 x the median active local angular
/// acceleration; a frame pops past that bound with a local step of at least `min_step_deg`.
fn detect_popping_spans(
    m: &Model,
    worlds: &[World],
    tracked: &[usize],
    fps: f64,
    exempt: &BTreeSet<usize>,
    accel_bounds: [f64; 2],
    min_step_deg: f64,
) -> PoppingScan {
    let n = worlds.len();
    if n < 3 {
        return PoppingScan {
            max_accel_deg_s2: 0.0,
            max_step_deg: 0.0,
            median_active_accel_deg_s2: 0.0,
            bound_deg_s2: accel_bounds[0],
            spans: Vec::new(),
        };
    }
    let dt = 1.0 / fps.max(1.0);
    let mut per_bone = Vec::with_capacity(tracked.len());
    let mut active_alphas = Vec::new();
    let mut max_local_alpha = 0.0_f64;
    let mut max_step_deg = 0.0_f64;

    for &b in tracked {
        let mut lqs = Vec::with_capacity(n);
        let mut prev_q: Option<Q> = None;
        for w in worlds {
            let q = m.parent[b].map_or(Q::default(), |p| w[p].decomp().q.inv()) * w[b].decomp().q;
            let q = if let Some(pq) = prev_q
                && q.dot(pq) < 0.0
            {
                Q(-q.0, -q.1)
            } else {
                q
            }
            .unit();
            prev_q = Some(q);
            lqs.push(q);
        }
        let mut ws = vec![V::default(); n];
        for f in 1..n {
            let dq = lqs[f - 1].inv() * lqs[f];
            let dq = if dq.1 < 0.0 { Q(-dq.0, -dq.1) } else { dq }.unit();
            let sin_half = dq.0.len();
            let ang = 2.0 * sin_half.atan2(dq.1);
            if sin_half > 1e-10 {
                ws[f] = dq.0 * (ang / (sin_half * dt));
            }
        }
        ws[0] = ws[1];

        let mut alphas = vec![0.0_f64; n];
        let mut step_jumps = vec![0.0_f64; n];
        for f in 1..n.saturating_sub(1) {
            let d0 = (ws[f] - ws[f - 1]).len();
            let d1 = (ws[f + 1] - ws[f]).len();
            let step_jump_deg = (d0.max(d1) * dt).to_degrees();
            let al_deg_s2 = (d0.max(d1) * fps).to_degrees();
            alphas[f] = al_deg_s2;
            step_jumps[f] = step_jump_deg;
            if !exempt.contains(&f) {
                max_local_alpha = max_local_alpha.max(al_deg_s2);
                max_step_deg = max_step_deg.max(step_jump_deg);
                if ws[f].len().to_degrees() > 20.0 {
                    active_alphas.push(al_deg_s2);
                }
            }
        }
        let max_om = ws
            .iter()
            .map(|v| v.len().to_degrees())
            .fold(0.0_f64, f64::max);
        per_bone.push((b, alphas, step_jumps, max_om, ws));
    }

    let median_alpha = if active_alphas.is_empty() {
        0.0
    } else {
        active_alphas.sort_by(f64::total_cmp);
        active_alphas[active_alphas.len() / 2]
    };
    let pop_thresh = accel_bounds[0].max(3.5 * median_alpha).min(accel_bounds[1]);

    let mut spans = Vec::new();
    for (b, alphas, step_jumps, max_om, ws) in per_bone {
        let flagged: Vec<usize> = (1..n.saturating_sub(1))
            .filter(|&f| {
                !exempt.contains(&f) && alphas[f] > pop_thresh && step_jumps[f] >= min_step_deg
            })
            .collect();
        if flagged.is_empty() {
            continue;
        }
        let mut groups: Vec<(usize, usize)> = Vec::new();
        for f in flagged {
            if let Some(last) = groups.last_mut()
                && f <= last.1 + 2
            {
                last.1 = f;
            } else {
                groups.push((f, f));
            }
        }
        for (lo, hi) in groups {
            let mut peak_frame_val = lo;
            let mut peak_al = 0.0_f64;
            let mut peak_step = 0.0_f64;
            for f in lo..=hi {
                if alphas[f] > peak_al {
                    peak_al = alphas[f];
                    peak_frame_val = f;
                }
                peak_step = peak_step.max(step_jumps[f]);
            }
            let peak_f = peak_frame_val;
            let prev_w = ws[peak_f];
            let next_w = ws[(peak_f + 1).min(n - 1)];
            let reverses = prev_w.len() > 1e-4
                && next_w.len() > 1e-4
                && prev_w.unit().dot(next_w.unit()) < -0.25;
            let cause_hint = if !reverses && (hi - lo + 1) <= 3 && max_om >= 120.0 {
                "abrupt_transition_timing"
            } else {
                "isolated_pop"
            };
            spans.push(PoppingSpan {
                bone: m.names[b].clone(),
                from_frame: lo,
                to_frame: hi,
                peak_frame: peak_f,
                peak_time_s: peak_f as f64 / fps,
                peak_angular_accel_deg_s2: peak_al,
                peak_delta_deg: peak_step,
                cause_hint,
            });
        }
    }
    spans.sort_by(|a, b| {
        b.peak_angular_accel_deg_s2
            .total_cmp(&a.peak_angular_accel_deg_s2)
            .then(a.peak_frame.cmp(&b.peak_frame))
    });
    PoppingScan {
        max_accel_deg_s2: max_local_alpha,
        max_step_deg,
        median_active_accel_deg_s2: median_alpha,
        bound_deg_s2: pop_thresh,
        spans,
    }
}

/// `thresholds` keys of the popping detection: naming one asks for the patches that answer it
/// (score's non_hit_angular_pop and abrupt_transition_timing, the clip-edit motion_diff snap patch).
pub(crate) const POPPING_KEYS: [&str; 3] = ["popping", "popping_accel_deg_s2", "popping_min_deg"];

pub fn analyze_kinetics(
    m: &Model,
    j: &J,
    cfg: &J,
    worlds: &[World],
    fps: f64,
    mass_model: &MassModel,
    exempt: &BTreeSet<usize>,
) -> R<KineticsReport> {
    let n = worlds.len();
    let dt = 1.0 / fps.max(1.0);
    let th = crate::input_doc(j, "thresholds")?;
    let popping_accel = if th["popping_accel_deg_s2"] == J::Null {
        [4500.0, 24000.0]
    } else {
        th["popping_accel_deg_s2"].numbers::<2>()?
    };
    if popping_accel[0] > popping_accel[1] {
        return fail(&format!(
            "thresholds.popping_accel_deg_s2: [{}, {}] has low above high; give [low, high]",
            popping_accel[0], popping_accel[1]
        ));
    }
    let popping_min_deg = th["popping_min_deg"].opt_f(10.0)?;
    let floating_ratio = th["floating_height_ratio"].opt_f(0.08)?;
    let drift_ratio = th["drift_height_ratio"].opt_f(0.10)?;
    let fall_tilt_deg = th["fall_tilt_deg"].opt_f(60.0)?;
    let fall_drop_ratio = th["fall_pelvis_drop_ratio"].opt_f(0.35)?;

    let tracked: Vec<usize> = if !mass_model.bones.is_empty() {
        mass_model.bones.keys().copied().collect()
    } else {
        m.order.clone()
    };

    let mut vel: BTreeMap<usize, Vec<V>> = BTreeMap::new();
    let mut acc: BTreeMap<usize, Vec<V>> = BTreeMap::new();
    let mut jerk: BTreeMap<usize, Vec<V>> = BTreeMap::new();
    let mut omega: BTreeMap<usize, Vec<V>> = BTreeMap::new();
    let mut alpha: BTreeMap<usize, Vec<V>> = BTreeMap::new();

    for &b in &tracked {
        let mut ps = Vec::with_capacity(n);
        let mut qs = Vec::with_capacity(n);
        let mut prev_q: Option<Q> = None;
        for w in worlds {
            let dc = w[b].decomp();
            let q = if let Some(pq) = prev_q
                && dc.q.dot(pq) < 0.0
            {
                Q(-dc.q.0, -dc.q.1)
            } else {
                dc.q
            };
            prev_q = Some(q);
            ps.push(w[b].1);
            qs.push(q);
        }

        let mut vs = vec![V::default(); n];
        let mut ws = vec![V::default(); n];
        for f in 0..n {
            if n >= 2 {
                if f == 0 {
                    vs[f] = (ps[1] - ps[0]) * fps;
                } else if f + 1 == n {
                    vs[f] = (ps[n - 1] - ps[n - 2]) * fps;
                } else {
                    vs[f] = (ps[f + 1] - ps[f - 1]) * (0.5 * fps);
                }
            }
            if f > 0 {
                let dq = qs[f - 1].inv() * qs[f];
                let mut dq = if dq.1 < 0.0 { Q(-dq.0, -dq.1) } else { dq };
                dq = dq.unit();
                let sin_half = dq.0.len();
                let ang = 2.0 * sin_half.atan2(dq.1);
                if sin_half > 1e-10 {
                    ws[f] = dq.0 * (ang / (sin_half * dt));
                }
            }
        }
        if n >= 2 {
            ws[0] = ws[1];
        }

        let mut as_vec = vec![V::default(); n];
        let mut alphas = vec![V::default(); n];
        for f in 1..n.saturating_sub(1) {
            as_vec[f] = (ps[f + 1] - ps[f] * 2.0 + ps[f - 1]) * (fps * fps);
            alphas[f] = (ws[f + 1] - ws[f - 1]) * (0.5 * fps);
        }

        let mut js = vec![V::default(); n];
        for f in 2..n.saturating_sub(2) {
            js[f] = (as_vec[f + 1] - as_vec[f - 1]) * (0.5 * fps);
        }

        vel.insert(b, vs);
        acc.insert(b, as_vec);
        jerk.insert(b, js);
        omega.insert(b, ws);
        alpha.insert(b, alphas);
    }

    let mut max_lin_speed = 0.0f64;
    let mut max_lin_accel = 0.0f64;
    let mut max_ang_speed = 0.0f64;
    let mut max_lin_jerk = 0.0f64;
    let mut max_non_exempt_jerk = 0.0f64;

    let mut active_jerks = Vec::new();
    let mut active_alphas = Vec::new();
    for &b in &tracked {
        for f in 0..n {
            let sp = vel[&b][f].len();
            let ac = acc[&b][f].len();
            let om = omega[&b][f].len().to_degrees();
            let jk = jerk[&b][f].len();
            let al = alpha[&b][f].len().to_degrees();
            max_lin_speed = max_lin_speed.max(sp);
            max_lin_accel = max_lin_accel.max(ac);
            max_ang_speed = max_ang_speed.max(om);
            max_lin_jerk = max_lin_jerk.max(jk);
            if !exempt.contains(&f) {
                max_non_exempt_jerk = max_non_exempt_jerk.max(jk);
                if sp > 0.1 {
                    active_jerks.push(jk);
                    active_alphas.push(al);
                }
            }
        }
    }

    let p25 = |mut xs: Vec<f64>| -> f64 {
        if xs.is_empty() {
            return 0.0;
        }
        xs.sort_by(f64::total_cmp);
        xs[xs.len() / 4]
    };
    let jerk_thresh = 250.0f64.max(4.0 * p25(active_jerks)).min(2000.0);
    let alpha_thresh = 8000.0f64.max(4.0 * p25(active_alphas)).min(45000.0);
    let mut spike_by_frame: BTreeMap<usize, JerkSpike> = BTreeMap::new();
    for f in 2..n.saturating_sub(2) {
        if exempt.contains(&f) {
            continue;
        }
        for &b in &tracked {
            let jk = jerk[&b][f].len();
            let al = alpha[&b][f].len().to_degrees();
            if jk > jerk_thresh || al > alpha_thresh {
                let score = jk / jerk_thresh + al / alpha_thresh;
                let replace = spike_by_frame.get(&f).is_none_or(|old| {
                    let old_score = old.linear_jerk_m_s3 / jerk_thresh
                        + old.angular_accel_deg_s2 / alpha_thresh;
                    score > old_score
                });
                if replace {
                    spike_by_frame.insert(
                        f,
                        JerkSpike {
                            frame: f,
                            time_s: f as f64 / fps,
                            bone: m.names[b].clone(),
                            linear_jerk_m_s3: jk,
                            angular_accel_deg_s2: al,
                        },
                    );
                }
            }
        }
    }
    let mut jerk_spikes: Vec<JerkSpike> = spike_by_frame.into_values().collect();
    jerk_spikes.sort_by(|a, b| {
        b.linear_jerk_m_s3
            .total_cmp(&a.linear_jerk_m_s3)
            .then(a.frame.cmp(&b.frame))
    });
    let popping = detect_popping_spans(
        m,
        worlds,
        &tracked,
        fps,
        exempt,
        popping_accel,
        popping_min_deg,
    );

    // CoM trajectory, support polygon, floating/tipping & dash lean
    let coms: Vec<V> = worlds.iter().map(|w| mass_model.com(w, &tracked)).collect();

    let mut com_vel = vec![V::default(); n];
    let mut com_acc = vec![V::default(); n];
    for f in 0..n {
        if n >= 2 {
            com_vel[f] = if f == 0 {
                (coms[1] - coms[0]) * fps
            } else if f + 1 == n {
                (coms[n - 1] - coms[n - 2]) * fps
            } else {
                (coms[f + 1] - coms[f - 1]) * (0.5 * fps)
            };
        }
        if f > 0 && f + 1 < n {
            com_acc[f] = (coms[f + 1] - coms[f] * 2.0 + coms[f - 1]) * (fps * fps);
        }
    }

    let body = crate::body::Body::for_job(m, j, cfg)?;
    let rest_w = m.world(&m.rest);
    let up_axis = body.up_axis(&rest_w);
    let (hu, hv) = ground_axes(up_axis);

    let mut y_lo = f64::INFINITY;
    let mut y_hi = f64::NEG_INFINITY;
    for w in worlds {
        for &b in &tracked {
            let h = w[b].1.dot(up_axis);
            y_lo = y_lo.min(h);
            y_hi = y_hi.max(h);
        }
    }
    let height = (y_hi - y_lo).max(0.5);

    // Collect explicit contact masks from j["contacts"] or cfg["feet"], else auto-detect foot bones
    let (foot_masks, contact_source) = parse_explicit_contacts(m, j, cfg, n, &tracked)?;
    let foot_candidates: Vec<usize> = if foot_masks.is_empty() {
        let mut fc = body.contact_bones();
        if fc.is_empty() {
            fc = tracked
                .iter()
                .copied()
                .filter(|&id| {
                    let s = m.names[id].to_ascii_lowercase();
                    ["foot", "ankle", "toe", "paw"]
                        .iter()
                        .any(|t| s.contains(t))
                })
                .collect();
        }
        fc
    } else {
        vec![]
    };
    // Without explicit contacts a frame stands on every foot candidate and every chain end (a tracked
    // node with no tracked descendant: toes, paws, hands, head, tail tip) within contact height of
    // the floor, so the support polygon follows any body plan, four-legged included.
    let contact_candidates: Vec<usize> = if foot_masks.is_empty() {
        let mut inner = BTreeSet::new();
        for &b in &tracked {
            inner.extend(std::iter::successors(m.parent[b], |&p| m.parent[p]));
        }
        let mut c: BTreeSet<usize> = foot_candidates.iter().copied().collect();
        c.extend(tracked.iter().copied().filter(|b| !inner.contains(b)));
        c.into_iter().collect()
    } else {
        vec![]
    };

    let pelvis_node = body.pelvis.or_else(|| {
        tracked
            .iter()
            .copied()
            .find(|&b| {
                let s = m.names[b].to_ascii_lowercase();
                s.contains("pelvis") || s.contains("hips")
            })
            .or_else(|| tracked.first().copied())
    });
    let upper_node = body
        .chest
        .or(body.spine.get(2).copied())
        .or(body.neck.first().copied())
        .or(body.spine.get(1).copied())
        .or(body.spine.first().copied())
        .or_else(|| {
            tracked
                .iter()
                .copied()
                .find(|&b| {
                    let s = m.names[b].to_ascii_lowercase();
                    s.contains("chest") || s.contains("head") || s.contains("spine2")
                })
                .or_else(|| tracked.last().copied())
        });

    let all_feet: Vec<usize> = foot_masks
        .iter()
        .map(|(id, _)| *id)
        .chain(foot_candidates.iter().copied())
        .collect();
    let floor_y = if cfg["floor_y"] != J::Null {
        cfg["floor_y"].f()?
    } else {
        let foot_ref: Vec<usize> = if !all_feet.is_empty() {
            all_feet.clone()
        } else {
            body.contact_bones()
        };
        let mut init_foot_h = f64::INFINITY;
        if !foot_ref.is_empty() {
            if let Some(w0) = worlds.first() {
                for &id in &foot_ref {
                    init_foot_h = init_foot_h.min(w0[id].1.dot(up_axis));
                }
            }
            for &id in &foot_ref {
                init_foot_h = init_foot_h.min(rest_w[id].1.dot(up_axis));
            }
        }
        if init_foot_h.is_finite() {
            init_foot_h
        } else {
            y_lo
        }
    };
    let pelvis_stand_h = pelvis_node
        .map(|p| {
            let r_h = rest_w[p].1.dot(up_axis) - floor_y;
            let f0_h = worlds
                .first()
                .map_or(r_h, |w0| w0[p].1.dot(up_axis) - floor_y);
            r_h.max(f0_h).max(0.25 * height)
        })
        .unwrap_or(0.5 * height);
    let (balance_node, balance_bone_name, mass_shift_gain) =
        pick_balance_target(m, mass_model, &tracked, &all_feet);

    struct RawDriftPoint {
        frame: usize,
        margin_m: f64,
        drift_xz: [f64; 2],
        balance_trans: [f64; 3],
        support_bones: Vec<String>,
        is_static: bool,
    }

    let mut floating_frames = Vec::new();
    let mut min_floating_clearance_m = f64::INFINITY;
    let mut max_slow_airborne_clearance_m = 0.0_f64;
    let mut max_support_margin_m = 0.0_f64;
    let mut max_spine_tilt_deg = 0.0_f64;
    let mut max_pelvis_drop_ratio = 0.0_f64;
    let mut tipping_frames = Vec::new();
    let mut fall_frames = Vec::new();
    let mut drift_points: Vec<RawDriftPoint> = Vec::new();
    let mut dash_lean_active_frames = 0usize;
    let mut sum_expected_lean = 0.0;
    let mut sum_actual_lean = 0.0;
    let mut sum_align_err = 0.0;

    for (f, w) in worlds.iter().enumerate() {
        let mut contacts = Vec::new();
        let mut contact_names: BTreeSet<String> = BTreeSet::new();
        let mut lowest_y = f64::INFINITY;
        for &b in &tracked {
            lowest_y = lowest_y.min(w[b].1.dot(up_axis));
        }
        if !foot_masks.is_empty() {
            for (id, mask) in &foot_masks {
                if mask[f] {
                    contacts.push((w[*id].1.dot(hu), w[*id].1.dot(hv)));
                    contact_names.insert(m.names[*id].clone());
                }
            }
        } else {
            for &id in &contact_candidates {
                let p = w[id].1;
                let sp = vel.get(&id).map_or(0.0, |v| v[f].len());
                if (p.dot(up_axis) - floor_y) <= 0.08 * height && sp <= 0.55 {
                    contacts.push((p.dot(hu), p.dot(hv)));
                    contact_names.insert(m.names[id].clone());
                }
            }
        }

        let spine_tilt_deg = match (pelvis_node, upper_node) {
            (Some(p), Some(u)) if p != u => {
                let sv = w[u].1 - w[p].1;
                if sv.len() > 1e-6 {
                    sv.unit().dot(up_axis).clamp(-1.0, 1.0).acos().to_degrees()
                } else {
                    0.0
                }
            }
            _ => 0.0,
        };
        let pelvis_drop_ratio = pelvis_node
            .map(|p| {
                let ph = w[p].1.dot(up_axis) - floor_y;
                ((pelvis_stand_h - ph) / pelvis_stand_h.max(0.1)).clamp(0.0, 1.0)
            })
            .unwrap_or(0.0);

        if !exempt.contains(&f) {
            max_spine_tilt_deg = max_spine_tilt_deg.max(spine_tilt_deg);
            max_pelvis_drop_ratio = max_pelvis_drop_ratio.max(pelvis_drop_ratio);
            if spine_tilt_deg > fall_tilt_deg && pelvis_drop_ratio > fall_drop_ratio {
                fall_frames.push((f, spine_tilt_deg, pelvis_drop_ratio));
            }
        }

        let a_horiz = com_acc[f] - up_axis * com_acc[f].dot(up_axis);
        let a_horiz_mag = a_horiz.len();
        let com_speed = com_vel[f].len();
        let is_slow = com_speed < 0.35 && a_horiz_mag < 1.5;
        let is_grounded_eval = com_speed < 0.85 && a_horiz_mag < 2.2;

        if !exempt.contains(&f) && (!foot_masks.is_empty() || !foot_candidates.is_empty()) {
            if contacts.is_empty() {
                let clearance = lowest_y - floor_y;
                if is_slow {
                    max_slow_airborne_clearance_m = max_slow_airborne_clearance_m.max(clearance);
                }
                if is_slow && clearance > floating_ratio * height {
                    if floating_frames.len() < 8 {
                        floating_frames.push(f);
                    }
                    min_floating_clearance_m = min_floating_clearance_m.min(clearance);
                }
            } else if is_grounded_eval {
                let hull = convex_hull_xz(contacts.clone());
                let pad = if hull.len() == 1 {
                    0.08 * height
                } else {
                    0.04 * height
                };
                let ((cx, cz), margin) =
                    support_margin((coms[f].dot(hu), coms[f].dot(hv)), &hull, pad);
                max_support_margin_m = max_support_margin_m.max(margin);
                if is_slow
                    && margin > 0.12 * height
                    && (spine_tilt_deg > 35.0 || margin > 0.25 * height)
                {
                    tipping_frames.push((f, margin));
                }
                if margin > drift_ratio * height {
                    let hx_avg = hull.iter().map(|c| c.0).sum::<f64>() / hull.len() as f64;
                    let hz_avg = hull.iter().map(|c| c.1).sum::<f64>() / hull.len() as f64;
                    let du = hx_avg - coms[f].dot(hu);
                    let dv = hz_avg - coms[f].dot(hv);
                    let inward = hu * du + hv * dv;
                    let nudge = if inward.len() > 1e-6 {
                        inward.unit() * 0.02
                    } else {
                        V::default()
                    };
                    let shift_w =
                        (hu * (cx - coms[f].dot(hu)) + hv * (cz - coms[f].dot(hv)) + nudge)
                            * mass_shift_gain;
                    let shift_local = m
                        .parent
                        .get(balance_node)
                        .and_then(|p| *p)
                        .map_or(shift_w, |par| w[par].inv_dir(shift_w));
                    drift_points.push(RawDriftPoint {
                        frame: f,
                        margin_m: margin,
                        drift_xz: [coms[f].dot(hu) - cx, coms[f].dot(hv) - cz],
                        balance_trans: shift_local.a(),
                        support_bones: contact_names.into_iter().collect(),
                        is_static: is_slow,
                    });
                }
            }
        }

        if !exempt.contains(&f) && a_horiz_mag > 2.5 {
            let expected_lean = (a_horiz_mag / 9.81).atan().to_degrees();
            let lean_vec = match (pelvis_node, upper_node) {
                (Some(p), Some(u)) if p != u => w[u].1 - w[p].1,
                _ => {
                    if !contacts.is_empty() {
                        let cx = contacts.iter().map(|c| c.0).sum::<f64>() / contacts.len() as f64;
                        let cz = contacts.iter().map(|c| c.1).sum::<f64>() / contacts.len() as f64;
                        coms[f] - (hu * cx + hv * cz + up_axis * floor_y)
                    } else {
                        up_axis
                    }
                }
            };
            let forward_comp = (lean_vec - up_axis * lean_vec.dot(up_axis)).dot(a_horiz.unit());
            let actual_lean = forward_comp
                .atan2(lean_vec.dot(up_axis).max(0.05))
                .to_degrees();
            dash_lean_active_frames += 1;
            sum_expected_lean += expected_lean;
            sum_actual_lean += actual_lean;
            sum_align_err += (expected_lean - actual_lean).abs();
        }
    }
    tipping_frames.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));

    let mut drift_groups: Vec<Vec<RawDriftPoint>> = Vec::new();
    for pt in drift_points {
        if let Some(last) = drift_groups.last_mut()
            && pt.frame <= last.last().unwrap().frame + 2
        {
            last.push(pt);
        } else {
            drift_groups.push(vec![pt]);
        }
    }
    let mut drift_spans: Vec<ComDriftSpan> = drift_groups
        .into_iter()
        .map(|grp| {
            let from_frame = grp.first().unwrap().frame;
            let to_frame = grp.last().unwrap().frame;
            let mean_margin_m = grp.iter().map(|p| p.margin_m).sum::<f64>() / grp.len() as f64;
            let peak = grp
                .iter()
                .max_by(|a, b| {
                    a.margin_m
                        .total_cmp(&b.margin_m)
                        .then(b.frame.cmp(&a.frame))
                })
                .unwrap();
            ComDriftSpan {
                from_frame,
                to_frame,
                peak_frame: peak.frame,
                max_margin_m: peak.margin_m,
                mean_margin_m,
                peak_drift_world_xz: peak.drift_xz,
                balance_bone: balance_bone_name.clone(),
                recommended_trans: peak.balance_trans,
                support_bones: peak.support_bones.clone(),
                contact_source,
                phase_hint: if peak.is_static {
                    "static_stance"
                } else {
                    "grounded_transition"
                },
            }
        })
        .collect();
    drift_spans.sort_by(|a, b| {
        b.max_margin_m
            .total_cmp(&a.max_margin_m)
            .then(a.peak_frame.cmp(&b.peak_frame))
    });
    if !min_floating_clearance_m.is_finite() {
        min_floating_clearance_m = 0.0;
    }

    // Kinetic chain delay analysis
    let mut kinetic_chains = Vec::new();
    for (cname, c_bones) in discover_chains(m, &tracked) {
        let distal = *c_bones.last().unwrap();
        let distal_speeds: Vec<f64> = vel[&distal].iter().map(|v| v.len()).collect();
        let distal_peak = distal_speeds.iter().copied().fold(0.0f64, f64::max);
        if distal_peak <= 0.5 {
            continue;
        }
        let min_link_speed = (0.03 * distal_peak).max(0.05);
        let mut peak_times = Vec::with_capacity(c_bones.len());
        let mut bone_names = Vec::with_capacity(c_bones.len());
        for &b in &c_bones {
            let sp: Vec<f64> = vel[&b].iter().map(|v| v.len()).collect();
            let b_peak = sp.iter().copied().fold(0.0f64, f64::max);
            if b_peak < min_link_speed {
                continue;
            }
            bone_names.push(m.names[b].clone());
            let t = sub_frame_peak(&sp).map_or(0.0, |(_, ff)| ff / fps);
            peak_times.push(t);
        }
        if bone_names.len() < 2 {
            continue;
        }
        let step_delays_ms: Vec<f64> = peak_times
            .windows(2)
            .map(|w| (w[1] - w[0]) * 1000.0)
            .collect();
        let total_delay_ms = (peak_times.last().unwrap() - peak_times.first().unwrap()) * 1000.0;
        let max_abs_step = step_delays_ms
            .iter()
            .map(|d| d.abs())
            .fold(0.0f64, f64::max);
        let non_neg_steps = step_delays_ms.iter().filter(|&&d| d >= -5.0).count();
        let pattern = if total_delay_ms.abs() < 15.0 && max_abs_step < 15.0 {
            "simultaneous_stiff"
        } else if total_delay_ms <= -15.0 {
            "reversed"
        } else if total_delay_ms >= 15.0 && non_neg_steps * 2 >= step_delays_ms.len() {
            "sequential"
        } else {
            "mixed"
        };
        kinetic_chains.push(KineticChainReport {
            name: cname,
            bones: bone_names,
            peak_times_s: peak_times,
            step_delays_ms,
            total_delay_ms,
            pattern,
        });
    }

    // Whole-body & distal momentum vs follow-through duration
    let mut peak_lin_mom = 0.0f64;
    let mut peak_ang_mom = 0.0f64;
    for f in 0..n {
        let mut p_sum = V::default();
        let mut l_sum = V::default();
        for (&b, bm) in &mass_model.bones {
            let vb = vel[&b][f];
            p_sum = p_sum + vb * bm.mass_kg;
            let r = worlds[f][b].pt(bm.local_com) - coms[f];
            l_sum = l_sum + r.cross(vb * bm.mass_kg) + omega[&b][f] * (bm.mass_kg * bm.gyration_sq);
        }
        peak_lin_mom = peak_lin_mom.max(p_sum.len());
        peak_ang_mom = peak_ang_mom.max(l_sum.len());
    }

    // Select primary distal / weapon node by max peak angular/linear momentum
    let mut primary_node = None;
    let mut peak_distal_mom = 0.0f64;
    let mut peak_distal_frame = 0usize;
    let mut peak_distal_speed = 0.0f64;
    for &b in &tracked {
        let bm = mass_model.bones.get(&b);
        let mass_kg = bm.map_or(2.0, |x| x.mass_kg);
        let inertia = bm.map_or(0.25, |x| x.inertia_pivot);
        let eff_lever = bm.map_or(0.3, |x| x.local_com.len().max(0.25));
        for f in 0..n {
            let sp = vel[&b][f].len();
            let om = omega[&b][f].len();
            let l_est = inertia * om + mass_kg * eff_lever * sp * 0.35;
            if l_est > peak_distal_mom || (primary_node.is_none() && sp > peak_distal_speed) {
                peak_distal_mom = l_est;
                peak_distal_frame = f;
                peak_distal_speed = sp;
                primary_node = Some(b);
            }
        }
    }
    if let Some(b) = primary_node {
        peak_distal_speed = vel[&b][peak_distal_frame].len();
    }

    let (follow_through_ms, braking_torque_nm) = if let Some(b) = primary_node {
        let vs: Vec<f64> = vel[&b].iter().map(|v| v.len()).collect();
        let target_speed = 0.25 * peak_distal_speed;
        let mut non_exempt_steps = 0usize;
        let mut prev_v = peak_distal_speed;
        for (f, &cur_v) in vs.iter().enumerate().take(n).skip(peak_distal_frame + 1) {
            if !exempt.contains(&f) {
                non_exempt_steps += 1;
            }
            if cur_v <= target_speed {
                break;
            }
            if f > peak_distal_frame + 2 && cur_v > prev_v + 0.05 && cur_v < 0.7 * peak_distal_speed
            {
                break;
            }
            prev_v = cur_v;
        }
        let follow_s = non_exempt_steps as f64 * dt;
        let bm = mass_model.bones.get(&b);
        let inertia = bm.map_or(0.25, |x| x.inertia_pivot);
        let peak_decel_alpha = ((peak_distal_frame + 1)..n.min(peak_distal_frame + 6))
            .map(|f| alpha[&b][f].len())
            .fold(0.0f64, f64::max);
        let tau = (inertia * peak_decel_alpha).max(peak_distal_mom / follow_s.max(dt));
        (follow_s * 1000.0, tau)
    } else {
        (0.0, 0.0)
    };

    let mut expected_s = (peak_distal_mom / 80.0).clamp(0.08, 0.65);
    if mass_model.preset == MassPreset::HeavyWeapon || mass_model.prop_mass_kg >= 2.5 {
        expected_s = expected_s.max(0.18);
    }
    let expected_follow_through_ms = expected_s * 1000.0;
    let follow_through_ratio = (follow_through_ms / 1000.0) / expected_s;

    Ok(KineticsReport {
        exempt_frames: exempt.iter().copied().collect(),
        max_linear_speed_m_s: max_lin_speed,
        max_linear_accel_m_s2: max_lin_accel,
        max_angular_speed_deg_s: max_ang_speed,
        max_local_angular_accel_deg_s2: popping.max_accel_deg_s2,
        max_local_step_deg: popping.max_step_deg,
        popping_median_active_accel_deg_s2: popping.median_active_accel_deg_s2,
        popping_bound_deg_s2: popping.bound_deg_s2,
        max_linear_jerk_m_s3: max_lin_jerk,
        max_non_exempt_jerk_m_s3: max_non_exempt_jerk,
        jerk_spikes,
        popping_spans: popping.spans,
        floating_frames,
        min_floating_clearance_m,
        tipping_frames,
        fall_frames,
        reference_height_m: height,
        pelvis_stand_height_m: pelvis_stand_h,
        max_slow_airborne_clearance_m,
        max_support_margin_m,
        max_spine_tilt_deg,
        max_pelvis_drop_ratio,
        up_axis: up_axis.a(),
        calibrated_floor: floor_y,
        contact_source,
        drift_spans,
        dash_lean_active_frames,
        dash_expected_lean_deg: if dash_lean_active_frames > 0 {
            sum_expected_lean / dash_lean_active_frames as f64
        } else {
            0.0
        },
        dash_actual_lean_deg: if dash_lean_active_frames > 0 {
            sum_actual_lean / dash_lean_active_frames as f64
        } else {
            0.0
        },
        dash_alignment_error_deg: if dash_lean_active_frames > 0 {
            sum_align_err / dash_lean_active_frames as f64
        } else {
            0.0
        },
        kinetic_chains,
        peak_linear_momentum_kg_m_s: peak_lin_mom,
        peak_angular_momentum_kg_m2_s: peak_ang_mom,
        peak_distal_momentum_kg_m2_s: peak_distal_mom,
        peak_momentum_frame: peak_distal_frame,
        peak_distal_bone: primary_node.map(|b| m.names[b].clone()),
        peak_distal_speed_m_s: peak_distal_speed,
        follow_through_ms,
        expected_follow_through_ms,
        follow_through_ratio,
        braking_torque_nm,
    })
}

impl KineticsReport {
    pub fn to_json(&self, mass_json: J) -> J {
        let mut kin = obj([
            ("exempt_frames_count", num(self.exempt_frames.len())),
            ("max_linear_speed_m_s", J::Num(self.max_linear_speed_m_s)),
            ("max_linear_accel_m_s2", J::Num(self.max_linear_accel_m_s2)),
            (
                "max_angular_speed_deg_s",
                J::Num(self.max_angular_speed_deg_s),
            ),
            (
                "max_local_angular_accel_deg_s2",
                J::Num(self.max_local_angular_accel_deg_s2),
            ),
            ("max_local_step_deg", J::Num(self.max_local_step_deg)),
            (
                "popping_median_active_accel_deg_s2",
                J::Num(self.popping_median_active_accel_deg_s2),
            ),
            ("popping_bound_deg_s2", J::Num(self.popping_bound_deg_s2)),
            ("max_linear_jerk_m_s3", J::Num(self.max_linear_jerk_m_s3)),
            (
                "max_non_exempt_jerk_m_s3",
                J::Num(self.max_non_exempt_jerk_m_s3),
            ),
            ("jerk_spike_count", num(self.jerk_spikes.len())),
            ("popping_span_count", num(self.popping_spans.len())),
        ]);
        if !self.exempt_frames.is_empty() {
            kin["exempt_frames"] = st(&crate::gate::merge_frames(&self.exempt_frames));
            kin["exempt_checks"] = arr(EXEMPT_CHECKS.map(st));
        }
        if !self.jerk_spikes.is_empty() {
            kin["jerk_spikes"] = arr(self.jerk_spikes.iter().map(|s| {
                obj([
                    ("frame", num(s.frame)),
                    ("time_s", J::Num(s.time_s)),
                    ("bone", st(&s.bone)),
                    ("linear_jerk_m_s3", J::Num(s.linear_jerk_m_s3)),
                    ("angular_accel_deg_s2", J::Num(s.angular_accel_deg_s2)),
                ])
            }));
        }
        if !self.popping_spans.is_empty() {
            kin["popping_spans"] = arr(self.popping_spans.iter().map(|s| {
                obj([
                    ("bone", st(&s.bone)),
                    ("from_frame", num(s.from_frame)),
                    ("to_frame", num(s.to_frame)),
                    ("peak_frame", num(s.peak_frame)),
                    ("peak_time_s", J::Num(s.peak_time_s)),
                    (
                        "peak_angular_accel_deg_s2",
                        J::Num(s.peak_angular_accel_deg_s2),
                    ),
                    ("peak_delta_deg", J::Num(s.peak_delta_deg)),
                    ("cause_hint", st(s.cause_hint)),
                ])
            }));
        }

        let mut com = obj([
            ("floating_count", num(self.floating_frames.len())),
            ("tipping_count", num(self.tipping_frames.len())),
            ("fall_count", num(self.fall_frames.len())),
            ("reference_height_m", J::Num(self.reference_height_m)),
            ("pelvis_stand_height_m", J::Num(self.pelvis_stand_height_m)),
            (
                "max_slow_airborne_clearance_m",
                J::Num(self.max_slow_airborne_clearance_m),
            ),
            ("max_support_margin_m", J::Num(self.max_support_margin_m)),
            ("max_spine_tilt_deg", J::Num(self.max_spine_tilt_deg)),
            ("max_pelvis_drop_ratio", J::Num(self.max_pelvis_drop_ratio)),
            ("up_axis", nums(self.up_axis)),
            ("calibrated_floor", J::Num(self.calibrated_floor)),
            ("contact_source", st(self.contact_source)),
            ("drift_span_count", num(self.drift_spans.len())),
        ]);
        if !self.floating_frames.is_empty() {
            com["floating_frames"] = arr(self.floating_frames.iter().copied().map(num));
        }
        if !self.tipping_frames.is_empty() {
            com["tipping_frames"] = arr(self
                .tipping_frames
                .iter()
                .map(|&(f, d)| obj([("frame", num(f)), ("support_margin_m", J::Num(d))])));
        }
        if !self.fall_frames.is_empty() {
            com["fall_frames"] = arr(self.fall_frames.iter().map(|&(f, tilt, drop)| {
                obj([
                    ("frame", num(f)),
                    ("spine_tilt_deg", J::Num(tilt)),
                    ("pelvis_drop_ratio", J::Num(drop)),
                ])
            }));
        }
        if !self.drift_spans.is_empty() {
            com["drift_spans"] = arr(self.drift_spans.iter().map(|d| {
                obj([
                    ("from_frame", num(d.from_frame)),
                    ("to_frame", num(d.to_frame)),
                    ("peak_frame", num(d.peak_frame)),
                    ("max_margin_m", J::Num(d.max_margin_m)),
                    ("mean_margin_m", J::Num(d.mean_margin_m)),
                    ("peak_drift_world_xz", nums(d.peak_drift_world_xz)),
                    ("balance_bone", st(&d.balance_bone)),
                    ("recommended_trans", nums(d.recommended_trans)),
                    ("support_bones", arr(d.support_bones.iter().map(|s| st(s)))),
                    ("contact_source", st(d.contact_source)),
                    ("phase_hint", st(d.phase_hint)),
                ])
            }));
        }
        if self.dash_lean_active_frames > 0 {
            com["dash_lean"] = obj([
                ("active_frames", num(self.dash_lean_active_frames)),
                (
                    "mean_expected_lean_deg",
                    J::Num(self.dash_expected_lean_deg),
                ),
                ("mean_actual_lean_deg", J::Num(self.dash_actual_lean_deg)),
                (
                    "mean_alignment_error_deg",
                    J::Num(self.dash_alignment_error_deg),
                ),
            ]);
        }

        let chains = arr(self.kinetic_chains.iter().map(|c| {
            obj([
                ("name", st(&c.name)),
                ("bones", arr(c.bones.iter().map(|s| st(s)))),
                (
                    "peak_times_s",
                    arr(c.peak_times_s.iter().map(|&t| J::Num(t))),
                ),
                (
                    "step_delays_ms",
                    arr(c.step_delays_ms.iter().map(|&d| J::Num(d))),
                ),
                ("total_delay_ms", J::Num(c.total_delay_ms)),
                ("pattern", st(c.pattern)),
            ])
        }));

        let momentum = obj([
            (
                "peak_linear_kg_m_s",
                J::Num(self.peak_linear_momentum_kg_m_s),
            ),
            (
                "peak_angular_kg_m2_s",
                J::Num(self.peak_angular_momentum_kg_m2_s),
            ),
            (
                "peak_distal_angular_kg_m2_s",
                J::Num(self.peak_distal_momentum_kg_m2_s),
            ),
            ("peak_frame", num(self.peak_momentum_frame)),
            (
                "primary_bone",
                self.peak_distal_bone.as_deref().map_or(J::Null, st),
            ),
            ("peak_speed_m_s", J::Num(self.peak_distal_speed_m_s)),
            ("follow_through_ms", J::Num(self.follow_through_ms)),
            (
                "expected_follow_through_ms",
                J::Num(self.expected_follow_through_ms),
            ),
            ("follow_through_ratio", J::Num(self.follow_through_ratio)),
            ("braking_torque_nm", J::Num(self.braking_torque_nm)),
        ]);

        obj([
            ("mass_summary", mass_json),
            ("kinematics", kin),
            ("com_support", com),
            ("kinetic_chains", chains),
            ("momentum", momentum),
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dynamics::mass::{MassOptions, estimate};
    use crate::model::{Mesh, Model};

    fn arm_chain_model(with_weapon: bool) -> Model {
        let mut names = vec![
            "pelvis".into(),
            "chest".into(),
            "upper_arm.R".into(),
            "forearm.R".into(),
            "hand.R".into(),
        ];
        let mut parent = vec![None, Some(0), Some(1), Some(2), Some(3)];
        let mut order = vec![0, 1, 2, 3, 4];
        let mut rest = vec![
            Tr {
                t: V(0., 0.9, 0.),
                ..Tr::default()
            },
            Tr {
                t: V(0., 0.4, 0.),
                ..Tr::default()
            },
            Tr {
                t: V(-0.2, 0.1, 0.),
                ..Tr::default()
            },
            Tr {
                t: V(-0.3, 0.0, 0.),
                ..Tr::default()
            },
            Tr {
                t: V(-0.25, 0.0, 0.),
                ..Tr::default()
            },
        ];
        let mut meshes = vec![];
        if with_weapon {
            names.push("heavy_greatsword".into());
            parent.push(Some(4));
            order.push(5);
            rest.push(Tr {
                t: V(-0.6, 0., 0.),
                ..Tr::default()
            });
            // Closed box 0.2 x 0.2 x 1.0 => volume 0.04 m^3 => steel ~312 kg or ~31 kg for 0.1x0.1x0.4
            let (hx, hy, hz) = (0.05, 0.05, 0.4);
            let verts = vec![
                V(-hx, -hy, -hz),
                V(hx, -hy, -hz),
                V(hx, hy, -hz),
                V(-hx, hy, -hz),
                V(-hx, -hy, hz),
                V(hx, -hy, hz),
                V(hx, hy, hz),
                V(-hx, hy, hz),
            ];
            let tris = vec![
                [0, 2, 1],
                [0, 3, 2],
                [4, 5, 6],
                [4, 6, 7],
                [0, 1, 5],
                [0, 5, 4],
                [2, 3, 7],
                [2, 7, 6],
                [0, 4, 7],
                [0, 7, 3],
                [1, 2, 6],
                [1, 6, 5],
            ];
            meshes.push(Mesh {
                targets: vec![],
                defaults: vec![],
                material: None,
                double_sided: false,
                uv: vec![],
                node: 5,
                verts,
                normals: vec![],
                colors: vec![],
                shell_mask: vec![],
                triangles: tris,
                weights: vec![],
                binds: vec![],
            });
        }
        Model {
            deps: vec![],
            doc: J::Null,
            bin: vec![],
            names,
            parent,
            order,
            rest,
            meshes,
        }
    }

    fn world_from_angles(m: &Model, angles: &[f64]) -> World {
        let mut pose = m.rest.clone();
        for (i, &deg) in angles.iter().enumerate() {
            let (s, c) = (deg.to_radians() * 0.5).sin_cos();
            pose[i].q = pose[i].q * Q(V::Y * s, c);
        }
        m.world(&pose)
    }

    #[test]
    fn hitstop_and_impact_frames_exempt_jerk_spikes() {
        let m = arm_chain_model(false);
        let fps = 30.0;
        let worlds: Vec<World> = (0..30)
            .map(|f| {
                let a = if f < 15 { 0.0 } else { 120.0 };
                world_from_angles(&m, &[0.0, 0.0, a, 0.0, 0.0])
            })
            .collect();
        let rest = m.world(&m.rest);
        let mm = estimate(&m, &rest, &MassOptions::default());
        let rep =
            analyze_kinetics(&m, &J::Null, &J::Null, &worlds, fps, &mm, &BTreeSet::new()).unwrap();
        assert!(!rep.jerk_spikes.is_empty());

        let job = parse(br#"{"impact_frames":[15],"impact_margin_frames":2}"#).unwrap();
        let exempt = build_exempt_frames(&job, &J::Null, 30, fps).unwrap();
        let ex_rep = analyze_kinetics(&m, &J::Null, &J::Null, &worlds, fps, &mm, &exempt).unwrap();
        assert!(ex_rep.jerk_spikes.is_empty());
        assert_eq!(ex_rep.exempt_frames, vec![13, 14, 15, 16, 17]);
    }

    #[test]
    fn report_counts_all_repeated_spikes() {
        let m = arm_chain_model(false);
        let worlds = (0..120)
            .map(|f| {
                let angle = if (f / 10) % 2 == 0 { 0. } else { 120. };
                world_from_angles(&m, &[0., 0., angle, 0., 0.])
            })
            .collect::<Vec<_>>();
        let mass = estimate(&m, &m.world(&m.rest), &MassOptions::default());
        let report = analyze_kinetics(
            &m,
            &J::Null,
            &J::Null,
            &worlds,
            30.,
            &mass,
            &BTreeSet::new(),
        )
        .unwrap();
        assert!(report.jerk_spikes.len() > 8);
        assert!(report.popping_spans.len() > 6);
        let json = report.to_json(J::Null);
        assert_eq!(
            json["kinematics"]["jerk_spike_count"],
            num(report.jerk_spikes.len())
        );
    }

    #[test]
    fn heavy_weapon_sudden_stop_measures_short_follow_through() {
        let m = arm_chain_model(true);
        let fps = 30.0;
        // Wind up, fast slash peak at f=14..15, dead stop at f=16
        let worlds: Vec<World> = (0..30)
            .map(|f| {
                let deg = if f <= 10 {
                    0.0
                } else if f <= 16 {
                    let u = (f - 10) as f64 / 6.0;
                    u * u * 160.0
                } else {
                    160.0
                };
                world_from_angles(&m, &[0.0, deg * 0.2, deg * 0.5, deg * 0.3, 0.0, 0.0])
            })
            .collect();
        let rest = m.world(&m.rest);
        let heavy = MassOptions {
            preset: MassPreset::HeavyWeapon,
            ..MassOptions::default()
        };
        let mm = estimate(&m, &rest, &heavy);
        let rep =
            analyze_kinetics(&m, &J::Null, &J::Null, &worlds, fps, &mm, &BTreeSet::new()).unwrap();
        assert!(rep.peak_distal_speed_m_s > 1.5, "{rep:?}");
        assert!(
            rep.follow_through_ratio < 0.65 || rep.follow_through_ms < 120.0,
            "{rep:?}"
        );
    }

    #[test]
    fn kinetic_chain_distinguishes_sequential_vs_stiff() {
        let m = arm_chain_model(false);
        let fps = 30.0;
        let gauss = |f: usize, center: f64| (-0.5 * ((f as f64 - center) / 2.0).powi(2)).exp();
        let stiff_worlds: Vec<World> = (0..30)
            .map(|f| {
                let s: f64 = (0..=f).map(|k| gauss(k, 15.0)).sum::<f64>() * 15.0;
                world_from_angles(&m, &[0.0, s * 0.3, s * 0.4, s * 0.3, 0.0])
            })
            .collect();
        let seq_worlds: Vec<World> = (0..30)
            .map(|f| {
                let c1: f64 = (0..=f).map(|k| gauss(k, 8.0)).sum::<f64>() * 6.0;
                let c2: f64 = (0..=f).map(|k| gauss(k, 14.0)).sum::<f64>() * 22.0;
                let c3: f64 = (0..=f).map(|k| gauss(k, 20.0)).sum::<f64>() * 60.0;
                world_from_angles(&m, &[0.0, c1, c2, c3, 0.0])
            })
            .collect();
        let rest = m.world(&m.rest);
        let mm = estimate(&m, &rest, &MassOptions::default());
        let stiff = analyze_kinetics(
            &m,
            &J::Null,
            &J::Null,
            &stiff_worlds,
            fps,
            &mm,
            &BTreeSet::new(),
        )
        .unwrap();
        let seq = analyze_kinetics(
            &m,
            &J::Null,
            &J::Null,
            &seq_worlds,
            fps,
            &mm,
            &BTreeSet::new(),
        )
        .unwrap();
        assert_eq!(stiff.kinetic_chains[0].pattern, "simultaneous_stiff");
        assert_eq!(seq.kinetic_chains[0].pattern, "sequential");
        assert!(
            seq.kinetic_chains[0].total_delay_ms > 50.0,
            "total_delay_ms={}",
            seq.kinetic_chains[0].total_delay_ms
        );
    }
}
