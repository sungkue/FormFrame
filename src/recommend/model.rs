use crate::{J, num, obj};

/// Tune sampling and refinement, leaving dimensions, face targets and algorithms intact.
pub(super) fn choices(op: &str, j: &J) -> Option<(J, J)> {
    let (mut quality, mut speed) = (obj([]), obj([]));
    let mut tune = |key: &str, hi: usize, lo: usize| {
        let current = j[key].f().ok().map(|v| v.round() as usize);
        if current != Some(0) {
            quality[key] = num(current.unwrap_or(hi).max(hi));
            speed[key] = num(current.unwrap_or(lo).min(lo));
        }
    };
    let mode = j["mode"].s().unwrap_or("auto");
    match op {
        "make-model" => {
            if ["preview", "render"]
                .iter()
                .any(|&k| j[k].s().is_ok_and(|v| !v.trim().is_empty()))
                && j["ref_depth"] == J::Null
                && j["ref_normal"] == J::Null
            {
                tune("preview_size", 1024, 512);
            }
            if j["output"] != J::Null
                && (matches!(j["edge_wear"], J::Obj(_))
                    || ["edge_wear", "wear"]
                        .iter()
                        .any(|&k| j[k].f().is_ok_and(|v| v > 0.)))
            {
                tune("wear_size", 1024, 256);
            }
        }
        "bake-maps" => {
            tune("size", 1024, 256);
            if j["maps"] == J::Null
                || j["maps"]
                    .items()
                    .ok()?
                    .iter()
                    .any(|m| m.s().ok() == Some("ao"))
            {
                tune("ao_samples", 24, 4);
            }
        }
        "mesh-polish"
            if j["simplify_target_ratio"] == J::Null && j["simplify_max_tris"] == J::Null =>
        {
            // Auto picks one of the two algorithms per part after topology inspection.
            if matches!(mode, "auto" | "edge_bevel") {
                tune("segments", 4, 1);
            }
            if matches!(mode, "auto" | "sdf_fillet") {
                tune("sdf_resolution", 80, 40);
            }
        }
        "retopo"
            if j["mode"].s().unwrap_or("skin_aware") == "skin_aware"
                && j["purify_slivers"] != J::Bool(false) =>
        {
            tune("edge_flip_iters", 6, 1);
            if j["smooth_iters"].opt_u(1).ok()? > 0 && j["edge_flip_iters"].opt_u(4).ok()? > 0 {
                tune("post_smooth_flip_iters", 3, 1);
            }
        }
        "rig"
            if matches!(mode, "auto" | "bind")
                && j["weights_from"] == J::Null
                && j["binding"].s().unwrap_or("geodesic") == "geodesic" =>
        {
            tune("voxel_res", 64, 32)
        }
        _ => return None,
    }
    (quality != speed).then_some((quality, speed))
}

#[test]
fn preferences_respect_disabled_model_work() {
    let job=crate::parse(br#"{"maps":["normal"],"simplify_max_tris":500,"binding":"euclidean","purify_slivers":false}"#).unwrap();
    for op in ["make-model", "mesh-polish", "retopo", "rig"] {
        assert!(choices(op, &job).is_none());
    }
    let (quality, speed) = choices("bake-maps", &job).unwrap();
    assert_eq!(quality, obj([("size", num(1024))]));
    assert_eq!(speed, obj([("size", num(256))]));
}
