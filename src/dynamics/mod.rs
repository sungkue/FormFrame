pub mod arc;
pub mod flight_trajectory;
pub mod kinetics;
pub mod mass;
pub mod solver6dof;

use crate::{
    R, fail,
    json::*,
    math::V,
    model::{Model, World},
};
use std::collections::BTreeMap;

/// Both 6-DOF solvers keep every step in memory, so a track must fit the job's working-memory
/// budget (`--mem-mb`); that, not a fixed duration, is their length limit.
pub(crate) fn check_track_size(what: &str, steps: f64, step_bytes: usize, fix: &str) -> R<()> {
    let need = steps * step_bytes as f64;
    let budget = crate::system::mem_budget_bytes() as f64;
    if need > budget {
        let mb = |b: f64| b / (1 << 20) as f64;
        return fail(&format!(
            "{what} keeps {steps:.0} steps x {step_bytes} B = {:.0} MB, over the {:.0} MB working-memory budget; {fix} or raise --mem-mb",
            mb(need),
            mb(budget)
        ));
    }
    Ok(())
}

/// One rule for every solve aimed at a target: it converged when its final `error` is within
/// `tolerance` (same unit; a NaN error never is). The result carries both, and a solve that did
/// not converge adds one line to the result `warnings` (computed outcomes go there; input advice
/// goes to metrics.warnings).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Convergence {
    pub error: f64,
    pub tolerance: f64,
}

impl Convergence {
    pub(crate) fn converged(&self) -> bool {
        self.error <= self.tolerance
    }
    /// `what: missed its target by <error> <unit> (tolerance <tolerance> <unit>); <fix>`, or None when it converged.
    pub(crate) fn warning(&self, what: &str, unit: &str, fix: &str) -> Option<String> {
        (!self.converged()).then(|| {
            format!(
                "{what}: missed its target by {} {unit} (tolerance {} {unit}); {fix}",
                short(self.error),
                short(self.tolerance)
            )
        })
    }
}

/// A number for a warning line: 3 decimals, trailing zeros dropped.
pub(crate) fn short(x: f64) -> String {
    let s = format!("{x:.3}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// A finite number, or null (a diverged solve must not write NaN into the result).
pub(crate) fn finite(x: f64) -> J {
    if x.is_finite() { J::Num(x) } else { J::Null }
}

/// Distance from `c` to segment `a..b` and the segment parameter (0..=1) of the closest point.
pub(crate) fn closest_on_segment(a: V, b: V, c: V) -> (f64, f64) {
    let d = b - a;
    let u = ((c - a).dot(d) / d.dot(d).max(1e-30)).clamp(0., 1.);
    ((a + d * u - c).len(), u)
}

/// Closest pass of a solved track to one body; `impact_s` is the first time it is below the surface.
#[derive(Clone, Copy, Debug)]
pub(crate) struct BodyPass {
    pub radius: f64,
    pub min_altitude: f64,
    pub min_altitude_s: f64,
    pub impact_s: Option<f64>,
}

impl BodyPass {
    /// Result row; times are `t0` + solve time (the actor or clip time the solve runs on).
    pub(crate) fn to_json(&self, body: usize, t0: f64) -> J {
        obj([
            ("body", num(body)),
            ("radius_m", J::Num(self.radius)),
            ("min_altitude_m", finite(self.min_altitude)),
            ("min_altitude_t_s", finite(t0 + self.min_altitude_s)),
            (
                "impact_t_s",
                self.impact_s.map_or(J::Null, |t| finite(t0 + t)),
            ),
        ])
    }
    /// The result warning for a track that goes below the body's surface (nothing stops it there).
    pub(crate) fn warning(&self, what: &str, body: usize, t0: f64) -> Option<String> {
        let t = self.impact_s?;
        Some(format!(
            "{what}: the track goes below the surface of body {body} (radius {} m) at t={} s and reaches altitude {} m at t={} s; no surface stops it, so change the start state, burns or target to clear the body",
            short(self.radius),
            short(t0 + t),
            short(self.min_altitude),
            short(t0 + self.min_altitude_s)
        ))
    }
}

/// One pass over a track's `(t, pos)` samples against `bodies` `(center, radius)`: every segment is
/// measured at its closest point, so a fast pass cannot skip through a surface between samples.
pub(crate) fn body_passes(
    track: impl IntoIterator<Item = (f64, V)>,
    bodies: &[(V, f64)],
) -> Vec<BodyPass> {
    let mut out: Vec<BodyPass> = bodies
        .iter()
        .map(|&(_, radius)| BodyPass {
            radius,
            min_altitude: f64::INFINITY,
            min_altitude_s: 0.,
            impact_s: None,
        })
        .collect();
    let mut prev: Option<(f64, V)> = None;
    for (t, p) in track {
        let (ta, a) = prev.unwrap_or((t, p));
        for (pass, &(c, r)) in out.iter_mut().zip(bodies) {
            let (d, u) = closest_on_segment(a, p, c);
            if d - r < pass.min_altitude {
                pass.min_altitude = d - r;
                pass.min_altitude_s = ta + (t - ta) * u;
            }
            if pass.impact_s.is_none() && d < r {
                // where the segment enters the sphere: smallest s with |a + s (p - a) - c| = r
                let (f, dv) = (a - c, p - a);
                let (qa, qb, qc) = (dv.dot(dv), f.dot(dv), f.dot(f) - r * r);
                let s = if qc <= 0. || qa <= 0. {
                    0.
                } else {
                    ((-qb - (qb * qb - qa * qc).max(0.).sqrt()) / qa).clamp(0., 1.)
                };
                pass.impact_s = Some(ta + (t - ta) * s);
            }
        }
        prev = Some((t, p));
    }
    out
}

pub struct DynamicsOutput {
    pub arc_metrics_json: J,
    pub dynamics_json: J,
    pub suggested_patches: Vec<J>,
    pub kinetics: kinetics::KineticsReport,
}

pub fn parse_options(m: &Model, j: &J) -> R<(mass::MassPreset, BTreeMap<usize, f64>)> {
    let preset = mass::MassPreset::parse(&j["mass_preset"])?;
    let mut overrides = BTreeMap::new();
    if j["density_overrides"] != J::Null {
        for (name, val) in j["density_overrides"].obj()? {
            let v = val.f()?;
            if !v.is_finite() || v <= 0.0 {
                return fail("density_overrides values must be positive numbers");
            }
            overrides.insert(m.id(name)?, v);
        }
    }
    Ok((preset, overrides))
}

fn infer_primary_marker(
    m: &Model,
    worlds: &[World],
    mass_model: &mass::MassModel,
) -> Option<(String, usize, V)> {
    // Prefer rigid weapon/prop farthest vertex
    for mesh in &m.meshes {
        if mesh.binds.is_empty() && mass::is_weapon_or_prop_name(&m.names[mesh.node]) {
            let bone = m.parent[mesh.node].unwrap_or(mesh.node);
            if let Some(rest) = worlds.first() {
                let far = mesh
                    .verts
                    .iter()
                    .map(|&v| rest[mesh.node].pt(v))
                    .max_by(|a, b| {
                        (*a - rest[bone].1)
                            .len()
                            .total_cmp(&(*b - rest[bone].1).len())
                    });
                if let Some(tip) = far {
                    return Some((
                        format!("{}:tip", m.names[mesh.node]),
                        bone,
                        rest[bone].inv_dir(tip - rest[bone].1),
                    ));
                }
            }
        }
    }
    // Else pick tracked node with highest travel across the clip
    let mut best: Option<(f64, usize)> = None;
    let candidates: Vec<usize> = if !mass_model.bones.is_empty() {
        mass_model.bones.keys().copied().collect()
    } else {
        m.order.clone()
    };
    for b in candidates {
        let travel: f64 = worlds
            .windows(2)
            .map(|w| (w[1][b].1 - w[0][b].1).len())
            .sum();
        if best.is_none_or(|(t, _)| travel > t) {
            best = Some((travel, b));
        }
    }
    best.map(|(_, b)| (m.names[b].clone(), b, V::default()))
}

pub fn analyze(
    m: &Model,
    j: &J,
    cfg: &J,
    worlds: &[World],
    fps: f64,
    markers: &[(String, usize, V)],
) -> R<DynamicsOutput> {
    let (preset, overrides) = parse_options(m, j)?;
    let rest = m.world(&m.rest);
    let mass_model = mass::estimate(m, &rest, preset, &overrides);
    let exempt = kinetics::build_exempt_frames(j, cfg, worlds.len(), fps)?;
    let kin = kinetics::analyze_kinetics(m, j, cfg, worlds, fps, &mass_model, &exempt)?;

    let mut effective_markers = markers.to_vec();
    if effective_markers.is_empty()
        && let Some(auto) = infer_primary_marker(m, worlds, &mass_model)
    {
        effective_markers.push(auto);
    }

    let mut marker_reports = obj([]);
    let mut primary_arc: Option<(String, usize, arc::ArcMetrics)> = None;
    for (label, bone, offset) in &effective_markers {
        let pts: Vec<V> = worlds.iter().map(|w| w[*bone].pt(*offset)).collect();
        let metrics = arc::analyze_trajectory(&pts, fps, &exempt);
        marker_reports[label] = metrics.to_json();
        if primary_arc
            .as_ref()
            .is_none_or(|(_, _, prev)| metrics.total_arc_m > prev.total_arc_m)
        {
            primary_arc = Some((label.clone(), *bone, metrics));
        }
    }

    let arc_metrics_json = if let Some((label, _, primary)) = &primary_arc {
        let mut root = primary.to_json();
        root["primary_marker"] = st(label);
        if effective_markers.len() > 1 {
            root["markers"] = marker_reports;
        }
        root
    } else {
        obj([("active_frames", num(0)), ("markers", marker_reports)])
    };

    let mut patches = Vec::new();
    let n = worlds.len();
    let total_s = (n.saturating_sub(1) as f64 / fps.max(1.0)).max(3.0 / fps.max(1.0));

    if let Some((label, bone, primary)) = &primary_arc {
        let bone_name = &m.names[*bone];
        if primary.robotic_linear {
            let [lo, hi] = primary
                .active_window_frames
                .unwrap_or([0, n.saturating_sub(1)]);
            let mid = ((lo + hi) / 2).clamp(1.min(n.saturating_sub(1)), n.saturating_sub(1));
            patches.push(obj([
                ("op", st("game-timing")),
                (
                    "patch",
                    obj([
                        ("source_tell", num(lo)),
                        ("source_hit", num(mid)),
                        ("source_end", num(hi.max(mid))),
                        (
                            "timing",
                            obj([
                                ("tell_s", J::Num(total_s * 0.30)),
                                ("hit_s", J::Num(total_s * 0.25)),
                                ("recovery_s", J::Num(total_s * 0.45)),
                            ]),
                        ),
                    ]),
                ),
                (
                    "reason",
                    st(&format!(
                        "Robotic uniform spacing on '{label}' (uniformity={:.2}, peak/median={:.2}); remap timing with anticipation and follow-through.",
                        primary.uniformity_index, primary.peak_to_median_spacing
                    )),
                ),
            ]));
            patches.push(obj([
                ("op", st("clip-edit")),
                (
                    "patch",
                    obj([
                        ("interpolation", st("bezier")),
                        (
                            "deltas",
                            arr([obj([
                                ("bone", st(bone_name)),
                                ("from_frame", num(lo)),
                                ("to_frame", num(mid)),
                                ("rot_deg", nums([0.0, 0.0, 0.0])),
                                ("ease_in_f", num(3)),
                                ("ease_out_f", num(4)),
                            ])]),
                        ),
                    ]),
                ),
                (
                    "reason",
                    st(&format!(
                        "Add anticipation curve and bezier easing to uniform linear arc on '{label}'."
                    )),
                ),
            ]));
        }

        if let Some(kink) = primary.kink_frames.first() {
            let from_f = kink.frame.saturating_sub(2);
            let to_f = (kink.frame + 2).min(n.saturating_sub(1));
            patches.push(obj([
                ("op", st("clip-edit")),
                (
                    "patch",
                    obj([
                        ("compress_tol_deg", J::Num(0.6)),
                        (
                            "deltas",
                            arr([obj([
                                ("bone", st(bone_name)),
                                ("from_frame", num(from_f)),
                                ("to_frame", num(to_f)),
                                ("rot_deg", nums([0.0, 0.0, 0.0])),
                                ("ease_in_f", num(2)),
                                ("ease_out_f", num(2)),
                            ])]),
                        ),
                    ]),
                ),
                (
                    "reason",
                    st(&format!(
                        "Trajectory kink detected on '{label}' at frame {} (turn={:.1} deg, kappa={:.2}); smooth window [{from_f}..{to_f}].",
                        kink.frame, kink.turn_deg, kink.curvature
                    )),
                ),
            ]));
        }
    }

    let end_f = n.saturating_sub(1);
    let mut hit_protect_frames = Vec::new();
    if let Ok(list) = j["impact_frames"].items() {
        for v in list {
            if let Ok(f) = v.u()
                && f < n
                && !hit_protect_frames.contains(&f)
            {
                hit_protect_frames.push(f);
            }
        }
    }
    for src in [j, cfg] {
        if let Ok(hf) = src["hit_frame"].u()
            && hf < n
            && !hit_protect_frames.contains(&hf)
        {
            hit_protect_frames.push(hf);
        }
    }
    if let Ok(hs_list) = j["hitstops"].items() {
        for hs in hs_list {
            if let (Ok(t0), Ok(dur)) = (hs["t"].f(), hs["duration_s"].f()) {
                let mid = ((t0 + 0.5 * dur) * fps).round().max(0.0) as usize;
                if mid < n && !hit_protect_frames.contains(&mid) {
                    hit_protect_frames.push(mid);
                }
            }
        }
    }
    let smooth_span_patch =
        |bone: &str, from_f: usize, to_f: usize, peak_f: usize, issue: &str, why: String| -> J {
            let mut sp = obj([
                ("bone", st(bone)),
                ("from_frame", num(from_f)),
                ("to_frame", num(to_f)),
                ("sigma", J::Num(1.4)),
            ]);
            if !hit_protect_frames.is_empty() {
                sp["hit_protect_frames"] = arr(hit_protect_frames.iter().copied().map(num));
                sp["hit_protect_margin"] = num(2);
            }
            obj([
                ("op", st("clip-edit")),
                ("issue", st(issue)),
                ("bone", st(bone)),
                ("span", arr([num(from_f), num(to_f)])),
                ("peak_frame", num(peak_f)),
                (
                    "patch",
                    obj([("interpolation", st("bezier")), ("smooth_spans", arr([sp]))]),
                ),
                ("reason", st(&why)),
            ])
        };
    let round4 = |x: f64| -> f64 {
        let r = (x * 10_000.0).round() / 10_000.0;
        if r == 0.0 { 0.0 } else { r }
    };
    let timing_ease_patch = |anchor_f: usize, extra_frames: usize, issue: &str, why: String| -> J {
        let src_hit = anchor_f.clamp(2, end_f - 2);
        let src_tell = (src_hit - 1).clamp(1, src_hit - 1);
        let tell_s = (src_tell as f64 / fps.max(1.0)).max(1.0 / fps.max(1.0));
        let hit_s = ((src_hit + extra_frames / 2 + 1) as f64 / fps.max(1.0))
            .max(tell_s + 2.0 / fps.max(1.0));
        let rec_s = ((end_f - src_hit).max(2) + (extra_frames - extra_frames / 2 + 1)) as f64
            / fps.max(1.0);
        obj([
            ("op", st("game-timing")),
            ("issue", st(issue)),
            ("frame", num(anchor_f)),
            (
                "patch",
                obj([
                    ("source_start", num(0)),
                    ("source_tell", num(src_tell)),
                    ("source_hit", num(src_hit)),
                    ("source_end", num(end_f)),
                    ("fps", J::Num(fps)),
                    (
                        "timing",
                        obj([
                            ("tell_s", J::Num(round4(tell_s))),
                            ("hit_s", J::Num(round4(hit_s))),
                            ("recovery_s", J::Num(round4(rec_s))),
                        ]),
                    ),
                ]),
            ),
            ("reason", st(&why)),
        ])
    };

    for sp in kin.popping_spans.iter().take(2) {
        let from_f = sp.from_frame.saturating_sub(2);
        let to_f = (sp.to_frame + 2).min(end_f);
        patches.push(smooth_span_patch(
            &sp.bone,
            from_f,
            to_f,
            sp.peak_frame,
            "non_hit_angular_pop",
            format!(
                "Non-hit angular-acceleration pop on '{}' frames {}..{} (peak {:.0} deg/s^2, {:.1} deg @f{}); smooth span with bezier interpolation.",
                sp.bone, sp.from_frame, sp.to_frame, sp.peak_angular_accel_deg_s2, sp.peak_delta_deg, sp.peak_frame
            ),
        ));
        if sp.cause_hint == "abrupt_transition_timing" && end_f >= 6 {
            patches.push(timing_ease_patch(
                sp.peak_frame,
                4,
                "abrupt_transition_timing",
                format!(
                    "Abrupt transition timing on '{}' @f{}; expand ease spacing via game-timing + clip-edit.retime.",
                    sp.bone, sp.peak_frame
                ),
            ));
        }
    }

    if kin.popping_spans.is_empty()
        && let Some(spike) = kin.jerk_spikes.first()
    {
        let from_f = spike.frame.saturating_sub(2);
        let to_f = (spike.frame + 2).min(end_f);
        patches.push(smooth_span_patch(
            &spike.bone,
            from_f,
            to_f,
            spike.frame,
            "non_hit_jerk_spike",
            format!(
                "Non-exempt jerk spike on '{}' at frame {} ({:.1} m/s^3); smooth span.",
                spike.bone, spike.frame, spike.linear_jerk_m_s3
            ),
        ));
        if j["tracks"] != J::Null || j["views2d"] != J::Null {
            patches.push(obj([
                ("op", st("retarget")),
                (
                    "patch",
                    obj([
                        ("rotation_sigma", J::Num(1.4)),
                        ("hit_frame", num(kin.peak_momentum_frame)),
                        ("hit_protect", num(2)),
                    ]),
                ),
                (
                    "reason",
                    st(&format!(
                        "Filter high-frequency popping near frame {} while protecting impact peak frame {}.",
                        spike.frame, kin.peak_momentum_frame
                    )),
                ),
            ]));
        }
    }

    if kin.style_hint == "heavy_follow_through_deficit" {
        let extra_s = ((kin.expected_follow_through_ms - kin.follow_through_ms) / 1000.0).max(0.15);
        let hit_t = (kin.peak_momentum_frame as f64 / fps.max(1.0)).clamp(1.0 / fps, total_s);
        let tell_s = (hit_t * 0.6).max(0.05);
        let hit_s = (hit_t - tell_s).max(0.05);
        let rec_s = ((total_s - hit_t) + extra_s).max(kin.expected_follow_through_ms / 1000.0);
        let end_f = n.saturating_sub(1);
        patches.push(obj([
            ("op", st("game-timing")),
            (
                "patch",
                obj([
                    ("source_tell", num((tell_s * fps).round() as usize)),
                    ("source_hit", num(kin.peak_momentum_frame)),
                    ("source_end", num(end_f)),
                    (
                        "timing",
                        obj([
                            ("tell_s", J::Num(tell_s)),
                            ("hit_s", J::Num(hit_s)),
                            ("recovery_s", J::Num(rec_s)),
                        ]),
                    ),
                ]),
            ),
            (
                "reason",
                st(&format!(
                    "Heavy momentum follow-through deficit (ratio={:.2}, braking_torque={:.0} Nm); extend recovery duration for weighty deceleration.",
                    kin.follow_through_ratio, kin.braking_torque_nm
                )),
            ),
        ]));
        if let Some(bone) = &kin.peak_distal_bone {
            let from_f = kin.peak_momentum_frame;
            let to_f = (from_f + ((extra_s * fps).ceil() as usize).max(4)).min(end_f.max(from_f));
            patches.push(obj([
                ("op", st("clip-edit")),
                (
                    "patch",
                    obj([(
                        "deltas",
                        arr([obj([
                            ("bone", st(bone)),
                            ("from_frame", num(from_f)),
                            ("to_frame", num(to_f)),
                            ("rot_deg", nums([0.0, 0.0, 0.0])),
                            ("ease_in_f", num(1)),
                            ("ease_out_f", num(5)),
                        ])]),
                    )]),
                ),
                (
                    "reason",
                    st(&format!(
                        "Extend heavy follow-through arc on '{bone}' over frames [{from_f}..{to_f}] instead of abrupt stop."
                    )),
                ),
            ]));
        }
    }

    if let Some(chain) = kin
        .kinetic_chains
        .iter()
        .find(|c| matches!(c.pattern, "simultaneous_stiff" | "reversed"))
        && chain.bones.len() >= 3
    {
        let mut weights = obj([]);
        let last_idx = chain.bones.len() - 1;
        for (idx, name) in chain.bones.iter().enumerate() {
            let w = 1.0 - 0.25 * (idx as f64 / last_idx as f64);
            weights[name] = J::Num(w);
        }
        patches.push(obj([
            ("op", st("retarget")),
            ("patch", obj([("bone_weights", weights)])),
            (
                "reason",
                st(&format!(
                    "Kinetic chain '{}' has {} timing (total lag {:.1} ms); stagger proximal-to-distal follow weights.",
                    chain.name, chain.pattern, chain.total_delay_ms
                )),
            ),
        ]));
    }

    let pelvis_name = m
        .names
        .iter()
        .find(|name| {
            let l = name.to_ascii_lowercase();
            l.contains("pelvis") || l.contains("hips")
        })
        .map(String::as_str)
        .unwrap_or_else(|| &m.names[0]);

    for sp in kin.drift_spans.iter().take(2) {
        let trans = sp.recommended_trans.map(round4);
        patches.push(obj([
            ("op", st("clip-edit")),
            ("issue", st("com_support_drift")),
            ("span", arr([num(sp.from_frame), num(sp.to_frame)])),
            ("peak_frame", num(sp.peak_frame)),
            ("contact_source", st(sp.contact_source)),
            (
                "patch",
                obj([(
                    "deltas",
                    arr([obj([
                        ("bone", st(&sp.balance_bone)),
                        ("from_frame", num(sp.from_frame)),
                        ("to_frame", num(sp.to_frame)),
                        ("trans", nums(trans)),
                        ("ease_in_f", num(2)),
                        ("ease_out_f", num(2)),
                    ])]),
                )]),
            ),
            (
                "reason",
                st(&format!(
                    "CoM drifted {:.3}m outside {} support polygon ({}) over frames {}..{} (peak @f{}); counter-shift '{}' over planted foot.",
                    sp.max_margin_m,
                    sp.contact_source,
                    if sp.support_bones.is_empty() {
                        "feet".to_string()
                    } else {
                        sp.support_bones.join("+")
                    },
                    sp.from_frame,
                    sp.to_frame,
                    sp.peak_frame,
                    sp.balance_bone
                )),
            ),
        ]));
        if sp.phase_hint == "grounded_transition" && end_f >= 6 {
            patches.push(timing_ease_patch(
                sp.peak_frame,
                4,
                "com_weight_shift_timing",
                format!(
                    "Grounded CoM weight shift @f{} lacks settle time; extend transition pacing with game-timing.",
                    sp.peak_frame
                ),
            ));
        }
    }

    if !kin.floating_frames.is_empty() && kin.min_floating_clearance_m > 0.01 {
        let bad_f = kin.floating_frames[0];
        let drop_m = -round4(kin.min_floating_clearance_m.clamp(0.01, 1.0));
        patches.push(obj([
            ("op", st("clip-edit")),
            ("issue", st("floating_root")),
            ("frame", num(bad_f)),
            (
                "patch",
                obj([(
                    "deltas",
                    arr([obj([
                        ("bone", st(pelvis_name)),
                        ("from_frame", num(bad_f.saturating_sub(2))),
                        ("to_frame", num((bad_f + 2).min(end_f))),
                        ("trans", nums([0.0, drop_m, 0.0])),
                        ("ease_in_f", num(2)),
                        ("ease_out_f", num(2)),
                    ])]),
                )]),
            ),
            (
                "reason",
                st(&format!(
                    "Character floats {:.3}m above floor around frame {bad_f}; ground '{pelvis_name}'.",
                    kin.min_floating_clearance_m
                )),
            ),
        ]));
    }

    let dynamics_json = kin.to_json(mass_model.summary_json(m));
    Ok(DynamicsOutput {
        arc_metrics_json,
        dynamics_json,
        suggested_patches: patches,
        kinetics: kin,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pass_between_two_samples_still_enters_the_body() {
        // samples at x = -10 and +10, 0.5 above the center of a radius-1 body: both outside it,
        // the segment inside; it enters where (-10 + 20 s)^2 + 0.25 = 1, s = (10 - sqrt(0.75)) / 20
        let track = [(0., V(-10., 0.5, 0.)), (1., V(10., 0.5, 0.))];
        let [hit, miss] = body_passes(track, &[(V::default(), 1.), (V(0., 4., 0.), 1.)])[..] else {
            panic!("one pass per body")
        };
        assert!((hit.min_altitude + 0.5).abs() < 1e-12 && (hit.min_altitude_s - 0.5).abs() < 1e-12);
        let entry = (10. - 0.75f64.sqrt()) / 20.;
        assert!((hit.impact_s.unwrap() - entry).abs() < 1e-12, "{hit:?}");
        assert!((miss.min_altitude - 2.5).abs() < 1e-12 && miss.impact_s.is_none());
        assert!(miss.warning("x", 1, 0.).is_none());
        let w = hit.warning("actor 'a' flight_6dof", 0, 2.).unwrap();
        assert!(w.starts_with("actor 'a' flight_6dof: the track goes below the surface of body 0 (radius 1 m) at t=2.457 s"), "{w}");
    }

    #[test]
    fn a_nan_error_never_converges() {
        let c = |error| Convergence {
            error,
            tolerance: 1.,
        };
        assert!(c(1.).converged() && c(1.).warning("s", "m", "fix").is_none());
        assert!(!c(f64::NAN).converged());
        assert_eq!(
            c(2.5).warning("s", "m", "fix").unwrap(),
            "s: missed its target by 2.5 m (tolerance 1 m); fix"
        );
    }
}
