use super::score_input::Setup;
use super::score_scan::{self, FidelityRows, GeometryScan, Metrics, PoseScan, SilhouetteRows};
use super::{GateAccum, Peak, score_report};
use crate::{R, json::*, model::*};
use std::collections::BTreeMap;

/// Analyzer 1: scan per-frame poses and compute dynamics, kinetics, and arc metrics.
pub(super) fn analyze_pose_and_arc_kinematics(
    m: &Model,
    j: &J,
    s: &Setup,
    gate_acc: &mut GateAccum,
    metrics: &mut Metrics,
) -> R<(PoseScan, crate::dynamics::DynamicsOutput)> {
    let scan = score_scan::scan_poses(m, s, gate_acc, metrics)?;
    // kinetics reads its detection limits from the request `thresholds` (same defaults as the
    // bundled table) and returns a patch only for a key the request names
    let dyn_out = crate::dynamics::analyze(m, j, &s.cfg, &scan.worlds, s.fps, &s.dyn_markers)?;
    score_report::kinetic_peaks(&dyn_out.kinetics, metrics);
    Ok((scan, dyn_out))
}

/// Analyzer 2: skinned-mesh BVH penetration, floor/apparel penetration, and grip checks.
pub(super) fn analyze_bvh_and_apparel_penetration(
    m: &Model,
    j: &J,
    s: &Setup,
    worlds: &[World],
    load: &dyn Fn(&std::path::Path) -> R<std::sync::Arc<Model>>,
    gate_acc: &mut GateAccum,
    metrics: &mut Metrics,
) -> R<GeometryScan> {
    score_scan::scan_geometry(m, j, s, worlds, load, gate_acc, metrics)
}

/// Analyzer 3: timing, reference fidelity, and silhouette IoU detail summaries.
#[allow(clippy::too_many_arguments)]
pub(super) fn analyze_reference_and_silhouette_iou(
    s: &Setup,
    event_speed: &[f64],
    event_peak: &Peak,
    fidelity: FidelityRows,
    silhouette: SilhouetteRows,
    detail: &mut J,
    metrics: &mut Metrics,
) -> R<BTreeMap<&'static str, (f64, usize)>> {
    score_report::timing_detail(s, event_speed, event_peak, detail, metrics)?;
    let FidelityRows {
        sums,
        peak_bones,
        worst,
    } = fidelity;
    if s.fidelity.is_some() {
        score_report::fidelity_detail(worst, &sums, detail, metrics);
    }
    if let Some(r) = &s.silhouette {
        score_report::silhouette_detail(r, silhouette, s.n, s.frame_parts, detail, metrics)?;
    }
    Ok(peak_bones)
}
