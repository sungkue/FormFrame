use super::Peak;
use super::score_input::Setup;
use super::score_scan::{FootTrack, LimitScan, Metrics, SilhouetteRows};
use crate::gate::GateIssue;
use crate::grip_qa::{GripConstraintSummary, GripFix, GripMode, GripSpec};
use crate::mesh_bvh::PairAggregate;
use crate::{R, fail, json::*, math::*, model::*};
use std::{collections::BTreeMap, path::Path};

pub(super) fn contact_detail(s: &Setup, feet: &[FootTrack], limits: LimitScan) -> J {
    let mut detail = obj([]);
    detail["feet"] = arr(s.feet.iter().zip(feet).map(|(foot, t)| {
        obj([
            ("node", num(foot.id)),
            ("contact_frames", num(t.contact_frames)),
            ("slide", t.slide.report()),
            ("sole", t.sole_report()),
        ])
    }));
    detail["joint_limit_violations"] = num(limits.count);
    detail["joint_limit_last_frame_by_node"] = limits.last_frame_by_node;
    detail
}

pub(super) fn timing_detail(
    s: &Setup,
    event_speed: &[f64],
    event_peak: &Peak,
    detail: &mut J,
    metrics: &mut Metrics,
) -> R<()> {
    if s.event.is_some() && event_peak.value > 0. {
        detail["observed_peak_frame"] = num(event_peak.frame);
        if let Some(target) = s.expected {
            metrics.set(
                "hit_error_f",
                Peak {
                    value: target.abs_diff(event_peak.frame) as f64,
                    frame: event_peak.frame,
                },
            );
        }
    }
    if let (Some(until), Some(_)) = (s.expected, s.event) {
        let threshold = s.cfg["hold_speed_m_s"].opt_f(0.035)?;
        let (mut longest, mut current, mut end) = (0, 0, 0);
        for (f, &speed) in event_speed.iter().enumerate().take(until.min(s.n)).skip(1) {
            if speed <= threshold {
                current += 1;
                if current > longest {
                    longest = current;
                    end = f
                }
            } else {
                current = 0
            }
        }
        detail["tell_hold_frames"] = num(longest);
        metrics.set(
            "tell_hold_frames",
            Peak {
                value: longest as f64,
                frame: end,
            },
        );
    }
    if let Some(d) = s.game {
        if d <= 0. {
            return fail("game_duration_s must be positive");
        }
        detail["game_duration_ratio"] = J::Num(s.clip.duration / d);
        metrics.set(
            "duration_error_pct",
            Peak {
                value: (s.clip.duration / d - 1.).abs() * 100.,
                frame: s.n - 1,
            },
        );
    }
    Ok(())
}

pub(super) fn fidelity_detail(
    worst: Vec<(f64, J)>,
    sums: &BTreeMap<&'static str, (f64, usize)>,
    detail: &mut J,
    metrics: &Metrics,
) {
    detail["worst_frames"] = arr(worst.into_iter().map(|(_, v)| v));
    for (&k, &(sum, count)) in sums {
        detail[k] = obj([
            ("peak", J::Num(metrics.peaks[k].value)),
            ("mean", J::Num(sum / count as f64)),
            ("samples", num(count)),
        ]);
    }
}

pub(super) fn silhouette_detail(
    r: &crate::silhouette::Reference,
    rows: SilhouetteRows,
    n: usize,
    frame_parts: bool,
    detail: &mut J,
    metrics: &mut Metrics,
) -> R<()> {
    let SilhouetteRows {
        report,
        measurements,
        mut part_frames,
    } = rows;
    let mut silhouette_frames = vec![];
    let mut panel_summary = obj([]);
    let mut legacy = obj([]);
    let mut frame_summary = vec![];
    let mut max_shift = Peak::default();
    let mut shift_sum = 0.;
    let mut first_shift: f64 = 0.;
    for (k, name) in r.names().enumerate() {
        let mut sum = 0.;
        let mut min = 100_f64;
        let mut shifts = 0.;
        let mut peak = 0_f64;
        for (f, row) in measurements.iter().enumerate() {
            let (iou, [dx, dy]) = row[k];
            let shift = dx.hypot(dy);
            sum += iou;
            min = min.min(iou);
            shifts += shift;
            peak = peak.max(shift);
            max_shift.see(shift, f);
        }
        let [x, y] = measurements[0][k].1;
        first_shift = first_shift.max(x.hypot(y));
        legacy[name] = J::Num(sum / n as f64);
        panel_summary[name] = obj([
            ("mean_iou_pct", legacy[name].clone()),
            ("min_iou_pct", J::Num(min)),
            ("mean_shift_px", J::Num(shifts / n as f64)),
            ("max_shift_px", J::Num(peak)),
            ("f0_shift_px", J::Num(x.hypot(y))),
        ]);
    }
    for (f, row) in measurements.iter().enumerate() {
        let mut panels = obj([]);
        let mut sum = 0.;
        let mut shifts = 0.;
        for (name, &(iou, [dx, dy])) in r.names().zip(row) {
            let d = dx.hypot(dy);
            sum += iou;
            shifts += d;
            panels[name] = obj([
                ("iou_pct", J::Num(iou)),
                ("shift_xy_px", nums([dx, dy])),
                ("shift_px", J::Num(d)),
            ]);
        }
        let avg = sum / row.len() as f64;
        let drift = shifts / row.len() as f64;
        shift_sum += drift;
        silhouette_frames.push((avg, f));
        frame_summary.push(obj([
            ("frame", num(f)),
            ("source_frame", num(r.source_frame(f))),
            ("mean_iou_pct", J::Num(avg)),
            ("mean_shift_px", J::Num(drift)),
            ("panels", panels),
        ]));
        if frame_parts {
            frame_summary.last_mut().unwrap()["parts"] =
                std::mem::replace(&mut part_frames[f], J::Null);
        }
    }
    let mean = silhouette_frames.iter().map(|x| x.0).sum::<f64>() / n as f64;
    silhouette_frames.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (min, frame) = silhouette_frames[0];
    detail["silhouette"] = obj([
        ("mean_iou_pct", J::Num(mean)),
        ("min_iou_pct", J::Num(min)),
        ("min_iou_frame", num(frame)),
        ("mean_shift_px", J::Num(shift_sum / n as f64)),
        ("max_shift_px", J::Num(max_shift.value)),
        ("max_shift_frame", num(max_shift.frame)),
        ("f0_shift_px", J::Num(first_shift)),
        ("per_panel_mean_pct", legacy),
        ("per_panel", panel_summary),
        ("per_frame", arr(frame_summary)),
    ]);
    detail["silhouette"]["parts"] = report.parts(false);
    detail["silhouette"]["panel_reliability"] = report.reliability();
    metrics.set("silhouette_shift_px", max_shift);
    let mut frames = detail["worst_frames"].list()?.to_vec();
    frames.extend(silhouette_frames.iter().take(8).map(|&(v, f)| {
        obj([
            ("frame", num(f)),
            ("metric", st("silhouette_iou_pct")),
            ("value", J::Num(v)),
        ])
    }));
    detail["worst_frames"] = arr(frames);
    metrics.set("silhouette_iou_pct", Peak { value: mean, frame });
    Ok(())
}

pub(super) fn silhouette_patches(j: &J, detail: &J, patches: &mut Vec<J>) -> R<()> {
    if let J::Obj(parts) = &detail["silhouette"]["parts"] {
        let torso = ["lower_torso", "upper_torso"]
            .iter()
            .filter_map(|k| parts.get(*k))
            .filter_map(|v| v["mean_local_iou_pct"].f().ok())
            .reduce(f64::min);
        if let Some(good) = torso
            && good >= 75.
            && let Some((part, row, _)) = parts
                .iter()
                .filter(|(k, _)| !matches!(k.as_str(), "lower_torso" | "upper_torso" | "other"))
                .filter_map(|(k, v)| {
                    Some((
                        k,
                        v,
                        v["mean_local_iou_pct"]
                            .f()
                            .ok()?
                            .min(v["mean_coverage_pct"].f().ok()?),
                    ))
                })
                .filter(|(_, _, x)| *x < good - 15.)
                .min_by(|a, b| a.2.total_cmp(&b.2))
        {
            patches.push(obj([
                ("op", st("silhouette-fit")),
                (
                    "patch",
                    obj([("part_weights", obj([(part.as_str(), J::Num(2.))]))]),
                ),
                ("frame", row["min_frame"].clone()),
                (
                    "reason",
                    st(&format!("Low local silhouette agreement on {part}")),
                ),
            ]));
        }
    }
    if let Ok(drift) = detail["silhouette"]["f0_shift_px"].f()
        && drift > 6.
    {
        let mut patch = obj([
            ("output", st("calibrated.cameras.json")),
            (
                "video_frame",
                detail["silhouette"]["per_frame"].items()?[0]["source_frame"].clone(),
            ),
        ]);
        for key in [
            "model",
            "clip",
            "video",
            "cameras",
            "fps",
            "bg_color",
            "bg_threshold",
            "mask_video",
        ] {
            if j[key] != J::Null {
                patch[key] = j[key].clone()
            }
        }
        if j["silhouette_panels"] != J::Null {
            patch["panels"] = j["silhouette_panels"].clone()
        }
        patches.insert(
            0,
            obj([
                ("op", st("calibrate-camera")),
                ("patch", patch),
                (
                    "reason",
                    st(&format!(
                        "f0 silhouette centroid shifted by {drift:.2} px; calibrate cameras before pose fitting"
                    )),
                ),
            ]),
        );
    }
    Ok(())
}

/// Gate issues of the mesh penetration pairs and failed grip checks. Their fix hints ride on the
/// issue and on the advisory `mesh_penetrations` / `grip_checks` rows, not in suggested_patches:
/// they are not requests of any op.
pub(super) fn contact_issues(
    mesh_pen_aggs: &[PairAggregate],
    grip_summaries: &[GripConstraintSummary],
    grip_specs: &[GripSpec],
    allow_penetration: bool,
    issues: &mut Vec<GateIssue>,
) {
    for p in mesh_pen_aggs.iter().filter(|_| !allow_penetration) {
        let mut issue = GateIssue::pair(
            "mesh_penetration_cm",
            &p.label,
            100.0 + p.max_depth_cm * 10.0,
            p.max_depth_cm,
            p.peak_frame,
            p.frames.clone(),
            Some(p.focus_pos),
        );
        issue.fix = Some(obj([
            ("move", st(&p.mover)),
            (
                "escape_vector_cm",
                nums(crate::gate::round1_pos(p.escape_cm)),
            ),
        ]));
        issues.push(issue);
    }
    for (g, spec) in grip_summaries.iter().zip(grip_specs) {
        if g.status != "FAIL" {
            continue;
        }
        let (metric, val, bound, fix) = grip_failure(g, spec);
        let mut issue = GateIssue::target(
            metric,
            &g.id,
            100.0 + val * 10.0,
            val,
            g.peak_frame,
            g.failed_frames.clone(),
            Some(g.focus_pos),
        )
        .with_threshold(bound);
        issue.fix = fix;
        issues.push(issue);
    }
}

/// The measurement a failed grip check failed on, its value, the check's own bound for it and the
/// fix hint: palm_clearance_cm_delta + lifts a buried palm out of the surface, - closes an air
/// gap; a pure rotation error gets none.
fn grip_failure(g: &GripConstraintSummary, spec: &GripSpec) -> (&'static str, f64, f64, Option<J>) {
    let (metric, val) =
        if g.failed_pen && (!g.failed_dist || g.max_penetration_cm >= g.max_drift_cm) {
            ("grip_penetration_cm", g.max_penetration_cm)
        } else if g.failed_dist {
            ("grip_drift_cm", g.max_drift_cm)
        } else {
            ("grip_angle_deg", g.max_angle_deg)
        };
    let bound = match (&spec.mode, metric) {
        (_, "grip_angle_deg") => spec.max_angle_deg,
        (
            GripMode::SurfaceContact {
                max_penetration_cm, ..
            },
            "grip_penetration_cm",
        ) => *max_penetration_cm,
        (GripMode::SurfaceContact { max_gap_cm, .. }, _) => *max_gap_cm,
        _ => spec.max_distance_cm,
    };
    let fix = match (g.fix, metric) {
        (GripFix::Snap(v), "grip_drift_cm") => {
            Some(("snap_vector_cm", nums(crate::gate::round1_pos(v))))
        }
        (GripFix::PalmClearance, "grip_penetration_cm") => {
            Some(("palm_clearance_cm_delta", J::Num(crate::gate::round1(val))))
        }
        (GripFix::PalmClearance, "grip_drift_cm") => {
            Some(("palm_clearance_cm_delta", J::Num(crate::gate::round1(-val))))
        }
        _ => None,
    };
    (metric, val, bound, fix.map(|(k, v)| obj([(k, v)])))
}

/// The kinetics detections rated like any metric. Each value is the number its gate issue reports
/// (0 when nothing was detected): fall = peak spine tilt deg over fall frames, popping = peak step
/// deg over popping spans, floating = lowest clearance cm over floating frames, com_drift = largest
/// support margin cm over drift spans.
pub(super) fn kinetic_peaks(
    kin: &crate::dynamics::kinetics::KineticsReport,
    metrics: &mut Metrics,
) {
    fn peak(rows: impl Iterator<Item = (f64, usize)>) -> Peak {
        let mut p = Peak::default();
        for (v, f) in rows {
            p.see(v, f)
        }
        p
    }
    metrics.set(
        "fall",
        peak(kin.fall_frames.iter().map(|&(f, tilt, _)| (tilt, f))),
    );
    metrics.set(
        "popping",
        peak(
            kin.popping_spans
                .iter()
                .map(|s| (s.peak_delta_deg, s.peak_frame)),
        ),
    );
    metrics.set(
        "floating",
        kin.floating_frames
            .first()
            .map_or(Peak::default(), |&f| Peak {
                value: kin.min_floating_clearance_m * 100.0,
                frame: f,
            }),
    );
    metrics.set(
        "com_drift",
        peak(
            kin.drift_spans
                .iter()
                .map(|s| (s.max_margin_m * 100.0, s.peak_frame)),
        ),
    );
}

/// A gate issue stays only while the metric it belongs to rates warn or fail, and then carries the
/// bound it was judged against; an issue with no rated entry is judged by its own source.
pub(super) fn rate_issue(results: &J, thresholds: &J, issue: &mut GateIssue) -> bool {
    let metric = issue.metric.as_str();
    // grip issues report a distance or angle; their rated count is grip_failed_frames
    let key = if metric.starts_with("grip_") {
        "grip_failed_frames"
    } else {
        metric
    };
    let status = match &results[key] {
        J::Null => return true,
        entry => entry["status"].s().unwrap_or(""),
    };
    if key == metric {
        let bound = if status == "fail" { "fail" } else { "warn" };
        issue.threshold = thresholds[key][bound].f().ok();
    }
    matches!(status, "warn" | "fail")
}

pub(super) fn motion_issues(
    m: &Model,
    s: &Setup,
    worlds: &[World],
    kin: &crate::dynamics::kinetics::KineticsReport,
    results: &J,
    metrics: &Metrics,
    issues: &mut Vec<GateIssue>,
) {
    let pelvis_idx = s
        .rig
        .pelvis
        .or_else(|| m.order.first().copied())
        .unwrap_or(0);
    let pelvis_name = m
        .names
        .get(pelvis_idx)
        .map(String::as_str)
        .unwrap_or("root");
    let pos_at = |frame: usize, bone_idx: usize| -> Option<[f64; 3]> {
        worlds
            .get(frame)
            .and_then(|w| w.get(bone_idx))
            .map(|t| t.1.a())
    };
    let bone_idx_by_name = |name: &str| -> usize { m.id(name).unwrap_or(pelvis_idx) };

    if !kin.fall_frames.is_empty() {
        let mut frames = Vec::with_capacity(kin.fall_frames.len());
        let mut peak_f = kin.fall_frames[0].0;
        let mut max_tilt = kin.fall_frames[0].1;
        for &(ff, tilt, _) in &kin.fall_frames {
            frames.push(ff);
            if tilt > max_tilt {
                max_tilt = tilt;
                peak_f = ff;
            }
        }
        issues.push(GateIssue::target(
            "fall",
            pelvis_name,
            100.0 + max_tilt,
            max_tilt,
            peak_f,
            frames,
            pos_at(peak_f, pelvis_idx),
        ));
    }
    if s.gate_mode {
        for metric in [
            "silhouette_iou_pct",
            "silhouette_shift_px",
            "hit_error_f",
            "tell_hold_frames",
            "duration_error_pct",
        ] {
            let status = results[metric]["status"].s().unwrap_or("pass");
            if matches!(status, "warn" | "fail")
                && let Some(pk) = metrics.peaks.get(metric)
            {
                let thr = s.thresholds[metric]["warn"]
                    .opt_f(1.0)
                    .unwrap_or(1.0)
                    .abs()
                    .max(1e-6);
                let sev = if status == "fail" {
                    10.0 + (pk.value / thr)
                } else {
                    (pk.value / thr).max(1.0)
                };
                issues.push(GateIssue::target(
                    metric,
                    pelvis_name,
                    sev,
                    pk.value,
                    pk.frame,
                    vec![pk.frame],
                    pos_at(pk.frame, pelvis_idx),
                ));
            }
        }
        if let Some(&pf) = kin.floating_frames.first() {
            issues.push(GateIssue::target(
                "floating",
                pelvis_name,
                (kin.min_floating_clearance_m / 0.03).max(1.0),
                kin.min_floating_clearance_m * 100.0,
                pf,
                kin.floating_frames.clone(),
                pos_at(pf, pelvis_idx),
            ));
        }
        for sp in &kin.drift_spans {
            let bi = bone_idx_by_name(&sp.balance_bone);
            issues.push(GateIssue::target(
                "com_drift",
                &sp.balance_bone,
                (sp.max_margin_m / 0.05).max(1.0),
                sp.max_margin_m * 100.0,
                sp.peak_frame,
                (sp.from_frame..=sp.to_frame).collect(),
                pos_at(sp.peak_frame, bi),
            ));
        }
        for sp in &kin.popping_spans {
            let bi = bone_idx_by_name(&sp.bone);
            issues.push(GateIssue::target(
                "popping",
                &sp.bone,
                (sp.peak_delta_deg / 30.0).max(1.0),
                sp.peak_delta_deg,
                sp.peak_frame,
                (sp.from_frame..=sp.to_frame).collect(),
                pos_at(sp.peak_frame, bi),
            ));
        }
    }
}

pub(super) fn render_anomaly_crops(
    m: &Model,
    j: &J,
    s: &Setup,
    worlds: &[World],
    gate_issues: &mut [GateIssue],
    load: &dyn Fn(&Path) -> R<std::sync::Arc<Model>>,
) -> R<Vec<J>> {
    let mut rendered_crops: Vec<J> = Vec::new();
    if j["render_anomaly_crops"] != J::Bool(true) || j["model"] == J::Null || gate_issues.is_empty()
    {
        return Ok(rendered_crops);
    }
    let (fps, up_axis) = (s.fps, s.up_axis);
    let crop_limit = j["anomaly_crop_limit"].opt_u(3)?;
    let crop_size = j["anomaly_crop_size"].opt_u(384)?;
    if crop_limit == 0 || crop_size < 128 {
        return fail("anomaly_crop_limit must be positive and anomaly_crop_size at least 128");
    }
    crate::render_types::dimensions(crop_size, crop_size)?;
    let base_dir = if let Ok(cd) = j["anomaly_crop_dir"].s() {
        std::path::PathBuf::from(cd)
    } else {
        Path::new(j["model"].s()?)
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."))
            .join("anomaly_crops")
    };
    std::fs::create_dir_all(&base_dir)?;

    let mut order: Vec<usize> = (0..gate_issues.len())
        .filter(|&i| gate_issues[i].focus_pos.is_some())
        .collect();
    order.sort_by(|&ia, &ib| {
        gate_issues[ib]
            .severity
            .total_cmp(&gate_issues[ia].severity)
            .then_with(|| {
                gate_issues[ib]
                    .max_val
                    .abs()
                    .total_cmp(&gate_issues[ia].max_val.abs())
            })
    });
    for (slot_idx, &gi) in order.iter().take(crop_limit).enumerate() {
        crate::system::check_canceled()?;
        let pf = gate_issues[gi]
            .peak_frame
            .min(worlds.len().saturating_sub(1));
        let focus = gate_issues[gi].focus_pos.unwrap();
        let front = facing(m, &worlds[pf], j).unwrap_or(V(0.0, 0.0, 1.0));
        let right = up_axis.cross(front);
        let right_u = if right.len() > 1e-6 {
            right.unit()
        } else {
            V(1.0, 0.0, 0.0)
        };
        let cam_dir = (front * 0.82 + right_u * 0.45 + up_axis * 0.30).unit();
        let span_m = ((gate_issues[gi].max_val.abs() / s.unit_scale_to_cm) * 6.0).clamp(0.42, 1.35);
        let eye = V::from(focus) + cam_dir * span_m;

        let mut crop_path = base_dir.join(format!("crop_{slot_idx}_f{pf}.png"));
        if crop_path.exists() {
            let mut rev = 1usize;
            loop {
                let cand_p = base_dir.join(format!("crop_{slot_idx}_f{pf}_{rev}.png"));
                if !cand_p.exists() {
                    crop_path = cand_p;
                    break;
                }
                rev += 1;
            }
        }
        let crop_path_s = crop_path.to_string_lossy().replace('\\', "/");
        let mut crop_job = obj([
            ("op", st("shot")),
            ("model", j["model"].clone()),
            ("fps", J::Num(fps)),
            ("frame", num(pf)),
            ("width", num(crop_size)),
            ("height", num(crop_size)),
            ("quality", st("fast")),
            ("appearance", st("material")),
            ("floor", J::Bool(false)),
            ("output", st(&crop_path_s)),
            (
                "camera",
                obj([
                    ("pos", nums(eye.a())),
                    ("target", nums(focus)),
                    ("up", nums(up_axis.a())),
                    ("fov_deg", J::Num(32.0)),
                ]),
            ),
        ]);
        if j["clip"] != J::Null {
            crop_job["clip"] = j["clip"].clone();
        }
        crate::shot::execute(&crop_job, load)?;
        let short_name = crop_path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| crop_path_s.clone());
        gate_issues[gi].crop = Some(crop_path_s.clone());
        rendered_crops.push(obj([
            ("metric", st(&gate_issues[gi].metric)),
            ("target", st(&gate_issues[gi].target)),
            ("frame", num(pf)),
            ("focus_pos", nums(crate::gate::round1_pos(focus))),
            ("file", st(&crop_path_s)),
            ("name", st(&short_name)),
        ]));
    }
    Ok(rendered_crops)
}

pub(super) fn wants_framing_qa(j: &J) -> bool {
    j["framing_qa"] == J::Bool(true) || j["camera"] != J::Null || j["camera_keys"] != J::Null
}

/// The gate report's failures of a framing-qa run in gate mode, as score issues.
pub(super) fn framing_issues(fqa: &J, issues: &mut Vec<GateIssue>) {
    let last_frame = fqa["frames_checked"]
        .items()
        .ok()
        .and_then(|a| a.last())
        .and_then(|v| v.u().ok());
    let failed = fqa["status"]
        .s()
        .is_ok_and(|s| s.eq_ignore_ascii_case("fail"));
    for item in fqa["failures"].list().unwrap_or(&[]) {
        let max_val = item["max_val"].f().unwrap_or(0.0);
        let pk_f = item["peak_frame"].u().unwrap_or(0);
        // Framing emits one contiguous span per issue, starting at peak_frame.
        let end = item["frames"]
            .s()
            .ok()
            .and_then(|frames| frames.split_once('-'))
            .and_then(|(_, end)| end.parse::<usize>().ok())
            .filter(|&end| end >= pk_f && end <= last_frame.unwrap_or(pk_f))
            .unwrap_or(pk_f);
        issues.push(GateIssue::target(
            item["metric"].s().unwrap_or("framing"),
            item["target"].s().unwrap_or("camera"),
            if failed {
                50.0 + max_val
            } else {
                10.0 + max_val
            },
            max_val,
            pk_f,
            (pk_f..=end).collect(),
            item["focus_pos"].numbers::<3>().ok(),
        ));
    }
}

pub(super) fn framing_qa(m: &Model, j: &J, fps: f64, n: usize) -> R<J> {
    let mut fj = j.clone();
    if let J::Obj(map) = &mut fj {
        if !map.contains_key("start_frame") {
            map.insert("start_frame".into(), num(0));
        }
        if !map.contains_key("end_frame") {
            map.insert("end_frame".into(), num(n.saturating_sub(1)));
        }
    }
    let clock = crate::vfx::Clock::from_job(&fj)?;
    let (w_f, h_f) = crate::shot::dimensions(&fj)?;
    let mut tl = crate::shot_beats::Timeline::new(&fj, m)?;
    tl.set_fps(m, fps);
    let actor_ref: [(&Model, &crate::shot_beats::Timeline); 1] = [(m, &tl)];
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    let world_rest = m.world(&m.rest);
    for mesh in &m.meshes {
        for p in mesh.skin(&world_rest) {
            tl.bounds(p, &mut lo, &mut hi);
        }
    }
    let (lo_v, hi_v) = (V::from(lo), V::from(hi));
    let mut samples = Vec::with_capacity(n);
    for f in 0..n {
        let sim_t = clock.at(f as f64 / fps);
        let (ws, ps) = tl.at(m, sim_t);
        let subj = crate::shot::SubjectFrame::from_actor(m, &tl.body, &ws, ps, lo_v, hi_v, None);
        let view = crate::shot::evaluate_camera(
            &fj,
            f as f64,
            fps,
            &subj,
            V::default(),
            w_f,
            h_f,
            None,
            &[],
        )?;
        samples.push(crate::framing::FrameCameraSample {
            frame: f,
            source_frame: f,
            view,
            cut_before: false,
        });
    }
    let floor_y = if fj["floor"] == J::Bool(true) || fj["floor_y"] != J::Null {
        Some(fj["floor_y"].opt_f(lo[1])?)
    } else {
        None
    };
    crate::framing::analyze_shot(&actor_ref, &samples, fps, &clock, floor_y, &fj)
}

/// An extension hook issue as a report row.
pub(super) fn issue_json(i: &GateIssue) -> J {
    let mut row = obj([
        ("metric", st(&i.metric)),
        ("target", st(&i.target)),
        ("max_val", J::Num(i.max_val)),
        ("peak_frame", num(i.peak_frame)),
        ("frames", st(&crate::gate::merge_frames(&i.frames))),
    ]);
    if let Some(p) = i.focus_pos {
        row["focus_pos"] = nums(p);
    }
    if let Some(fix) = &i.fix {
        row["fix"] = fix.clone();
    }
    row
}

pub(super) struct Advisory {
    pub(super) status: &'static str,
    pub(super) patches: Vec<J>,
    pub(super) measured_metrics: usize,
    pub(super) results: J,
    pub(super) detail: J,
    pub(super) dyn_out: crate::dynamics::DynamicsOutput,
    pub(super) col_enabled: bool,
    pub(super) mesh_pen_aggs: Vec<PairAggregate>,
    pub(super) grip_summaries: Vec<GripConstraintSummary>,
    pub(super) grip_specs: Vec<GripSpec>,
}

pub(super) fn advisory_report(j: &J, s: &Setup, a: Advisory) -> R<J> {
    let Advisory {
        status,
        mut patches,
        measured_metrics,
        results,
        detail,
        dyn_out,
        col_enabled,
        mesh_pen_aggs,
        grip_summaries,
        grip_specs,
    } = a;
    // no patch for a detection whose metric passes or is waived (allow_fall: the intended loss of
    // balance)
    patches.extend(
        dyn_out
            .suggested_patches
            .into_iter()
            .filter(|(metric, _)| {
                !matches!(
                    results[*metric]["status"].s(),
                    Ok("pass" | "not_applicable")
                )
            })
            .map(|(_, p)| p),
    );
    // metric names per status that carries no verdict
    let names_with = |status: &str| -> R<Vec<J>> {
        Ok(results
            .obj()?
            .iter()
            .filter(|(_, v)| v["status"].s().ok() == Some(status))
            .map(|(k, _)| st(k))
            .collect())
    };
    let unjudged = [
        ("unmeasured", names_with("unmeasured")?),
        ("unrated", names_with("unrated")?),
        ("not_applicable", names_with("not_applicable")?),
    ];
    let mut out = obj([
        ("status", st(status)),
        ("suggested_patches", arr(patches)),
        ("warnings", arr(s.warnings.clone())),
        ("measured_metrics", num(measured_metrics)),
        ("score_measured_100", {
            let ratings: Vec<_> = results
                .obj()?
                .values()
                .filter_map(|x| match x["status"].s().ok()? {
                    "pass" => Some(1.),
                    "warn" => Some(0.5),
                    "fail" => Some(0.),
                    _ => None,
                })
                .collect();
            if ratings.is_empty() {
                J::Null
            } else {
                J::Num(100. * ratings.iter().sum::<f64>() / ratings.len() as f64)
            }
        }),
        ("clip", j["clip"].clone()),
        ("frames", num(s.n)),
        ("duration_s", J::Num(s.clip.duration)),
        // the plane floor_penetration_cm is measured against: config.floor_y, else the clip's
        // qa floor_y, else the lowest point of frame 0 along up_axis
        ("floor_height", J::Num(s.floor)),
        ("up_axis", nums(s.up_axis.a())),
        ("metrics", results),
        ("detail", detail),
        ("arc_metrics", dyn_out.arc_metrics_json),
        ("dynamics", dyn_out.dynamics_json),
        (
            "apparel_method",
            st(if s.surfaces.is_empty() {
                "animated body capsules"
            } else if s.collisions.is_empty() {
                "closed animated triangle mesh, ray parity and nearest surface"
            } else {
                "closed triangle surfaces and body capsules"
            }),
        ),
    ]);
    for (key, names) in unjudged {
        if !names.is_empty() {
            out[key] = arr(names);
        }
    }
    if col_enabled || !mesh_pen_aggs.is_empty() {
        out["mesh_penetrations"] = arr(mesh_pen_aggs.iter().map(|p| {
            let mut row = obj([
                ("pair", st(&p.label)),
                ("frame_ranges", st(&crate::gate::merge_frames(&p.frames))),
                ("max_depth_cm", J::Num(crate::gate::round1(p.max_depth_cm))),
                ("peak_frame", num(p.peak_frame)),
                ("focus_pos", nums(crate::gate::round1_pos(p.focus_pos))),
                ("move", st(&p.mover)),
                (
                    "escape_vector_cm",
                    nums(crate::gate::round1_pos(p.escape_cm)),
                ),
            ]);
            // the pair's overlap in the baseline pose (bind pose or mesh_penetration.baseline_frame),
            // already subtracted from max_depth_cm
            if p.rest_depth > 0. {
                row["rest_depth_cm"] =
                    J::Num(crate::gate::round1(p.rest_depth * s.unit_scale_to_cm));
            }
            row
        }));
    }
    if !grip_summaries.is_empty() {
        out["grip_checks"] = arr(grip_summaries.iter().zip(&grip_specs).map(|(g, spec)| {
            let mut row = g.to_json();
            if g.status == "FAIL" {
                let (_, _, bound, fix) = grip_failure(g, spec);
                row["threshold"] = J::Num(bound);
                if let Some(fix) = fix {
                    row["fix"] = fix;
                }
            }
            row
        }));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grip_peak_and_fix_follow_the_reported_metric() {
        use crate::grip_qa::{GripConstraintSet, GripFrameSample};
        let set = GripConstraintSet {
            specs: vec![GripSpec {
                id: "hold".into(),
                mode_label: "socket",
                hand_bone: 0,
                active_start: 0,
                active_end: 3,
                max_distance_cm: 1.5,
                max_angle_deg: 15.,
                expected_rel_rot: Some(Q::default()),
                rot_ref_node: Some(1),
                mode: GripMode::Socket {
                    socket_node: 1,
                    hand_offset: V::default(),
                },
            }],
            prop_names: Default::default(),
            unit_scale_to_cm: 100.,
        };
        let sample = |drift_cm: f64, angle_deg: f64| {
            vec![Some(GripFrameSample {
                drift_cm,
                angle_deg,
                pen_cm: 0.,
                failed_dist: drift_cm > 1.5,
                failed_pen: false,
                failed_angle: angle_deg > 15.,
                focus_pos: [drift_cm, 0., 0.],
                fix: GripFix::Snap([-drift_cm, 0., 0.]),
            })]
        };
        let rows = [
            sample(1., 90.),
            sample(2., 80.),
            sample(13., 0.),
            sample(13., 40.),
        ];
        let g = &set.aggregate(&rows)[0];
        assert_eq!(g.frame_ranges, "0-3");
        assert_eq!(g.peak_frame, 2);
        assert_eq!(g.focus_pos, [13., 0., 0.]);
        let (metric, value, _, fix) = grip_failure(g, &set.specs[0]);
        assert_eq!((metric, value), ("grip_drift_cm", 13.));
        assert_eq!(fix.unwrap()["snap_vector_cm"], nums([-13., 0., 0.]));

        let angle = &set.aggregate(&[sample(1., 20.), sample(0., 30.)])[0];
        assert_eq!(angle.peak_frame, 1);
        assert_eq!(grip_failure(angle, &set.specs[0]).3, None);
    }

    #[test]
    fn score_gate_preserves_the_full_framing_span() {
        let issue = GateIssue::target(
            "out_of_frame_pct",
            "head",
            1.,
            2.,
            7,
            (7..=99).collect(),
            None,
        );
        let report = crate::gate::build_gate_report("warn", [0, 100], vec![issue], 1);
        let mut issues = Vec::new();
        framing_issues(&report, &mut issues);
        assert_eq!(issues[0].frames, (7..=99).collect::<Vec<_>>());
    }
}
