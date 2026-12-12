//! mesh-qa / shape-diff measure by default; a verdict appears only when the request asks for one.
mod common;
use common::{
    TempDir, esc_path,
    glb::{PbrMat, SceneGlbBuilder},
    json::{Val, parse_result},
    run_json,
};
use std::{fs, path::Path};

const GREY: PbrMat<'static> = PbrMat::new("grey", [0.7, 0.7, 0.7], 0.0, 0.5);

fn result(job: &str) -> Val {
    parse_result(&run_json(job))
}

/// A unit box (90 degree razor edges) and, when `debris` is set, a 5 cm box 2 m away.
fn boxes(path: &Path, debris: bool) {
    let mut b = SceneGlbBuilder::new();
    b.add_box([0.0, 0.5, 0.0], [1.0, 1.0, 1.0], &GREY);
    if debris {
        b.add_box([2.0, 0.5, 0.0], [0.05, 0.05, 0.05], &GREY);
    }
    fs::write(path, b.build()).unwrap();
}

fn codes(v: &Val) -> Vec<String> {
    v.as_arr_or_empty()
        .iter()
        .map(|c| c.as_str().to_owned())
        .collect()
}

#[test]
fn mesh_qa_without_stage_or_thresholds_reports_numbers_only() {
    let tmp = TempDir::new("thin_m1_numbers");
    let glb = tmp.path().join("box.glb");
    boxes(&glb, false);
    let model = esc_path(&glb);

    let c = result(&format!(
        r#"{{"op":"mesh-qa","model":"{model}","compact":true}}"#
    ));
    for verdict in ["passed", "failed_checks", "suggested_patches", "gate"] {
        assert_eq!(
            c.get(verdict),
            &Val::Null,
            "{verdict} without a request: {c:?}"
        );
    }
    let summary = c.get("summary").as_str();
    assert!(
        !["PASS", "WARN", "FAIL"].iter().any(|w| summary.contains(w)),
        "{summary}"
    );
    let topo = c.get("topology");
    assert!(topo.get("watertight").as_bool(), "{topo:?}");
    for k in ["non_manifold_edges", "boundary_edges", "degenerate_faces"] {
        assert_eq!(topo.get(k).as_f64(), 0.0, "{k}");
    }
    assert_eq!(topo.get("disconnected_parts").as_f64(), 1.0);
    assert_eq!(topo.get("components").get("rows").as_arr().len(), 1);
    assert_eq!(topo.get("floating_islands"), &Val::Null);
    assert!(c.get("edge_finish").get("razor_edge_ratio").as_f64() > 0.4);
    for k in [
        "shading_pinch_count",
        "sliver_face_ratio",
        "curvature_spike_count",
    ] {
        assert!(c.get("surface_flow").get(k).as_f64() >= 0.0, "{k}");
    }
    let hier = c.get("detail_hierarchy");
    for k in ["rest_pct", "secondary_pct", "micro_pct"] {
        let pct = hier.get(k).as_f64();
        assert!((0.0..=100.0).contains(&pct), "{k} {pct}");
    }
    assert_eq!(hier.get("status"), &Val::Null);

    let full = result(&format!(r#"{{"op":"mesh-qa","model":"{model}"}}"#));
    for verdict in ["passed", "gate", "suggested_patches"] {
        assert_eq!(full.get(verdict), &Val::Null, "{verdict}: {full:?}");
    }
    assert!(
        !full
            .get("edge_finish")
            .get("worst_razor_spans")
            .as_arr()
            .is_empty()
    );
}

#[test]
fn mesh_qa_reports_which_side_of_the_razor_limit_the_box_is_on() {
    let tmp = TempDir::new("thin_m1_razor_precision");
    let glb = tmp.path().join("tile.glb");
    let model = esc_path(&glb);
    result(&format!(
        r#"{{"op":"make-model","script":"tile = box(2,4,6) | move(0,7,12)","output":"{model}"}}"#
    ));
    for limit in [0.5712, 0.5713, 0.5714] {
        let r = result(&format!(
            r#"{{"op":"mesh-qa","model":"{model}","compact":true,"thresholds":{{"razor_edge_ratio":{limit}}}}}"#
        ));
        let value = r.get("edge_finish").get("razor_edge_ratio").as_f64();
        assert_eq!(r.get("passed").as_bool(), value <= limit, "{limit}: {r:?}");
    }
}

#[test]
fn mesh_qa_stage_gives_a_verdict_without_the_detail_share_rule() {
    let tmp = TempDir::new("thin_m1_stage");
    let glb = tmp.path().join("box.glb");
    boxes(&glb, false);
    let model = esc_path(&glb);

    let c = result(&format!(
        r#"{{"op":"mesh-qa","model":"{model}","stage":3,"compact":true}}"#
    ));
    assert!(!c.get("passed").as_bool(), "{c:?}");
    assert!(c.get("summary").as_str().starts_with("STAGE3=FAIL "));
    let failed = codes(c.get("failed_checks"));
    assert!(failed.contains(&"RAZOR_EDGES".into()), "{failed:?}");
    // every box face touches a 90 degree edge: rest_pct 0, judged only on a caller limit
    assert_eq!(c.get("detail_hierarchy").get("rest_pct").as_f64(), 0.0);
    assert!(!failed.contains(&"NOISY_OVERDETAIL".into()), "{failed:?}");

    let limited = result(&format!(
        r#"{{"op":"mesh-qa","model":"{model}","stage":3,"compact":true,"thresholds":{{"rest_pct_min":45}}}}"#
    ));
    assert!(codes(limited.get("failed_checks")).contains(&"NOISY_OVERDETAIL".into()));

    // a caller limit alone (no stage) judges only that check
    let razor_only = result(&format!(
        r#"{{"op":"mesh-qa","model":"{model}","compact":true,"thresholds":{{"razor_edge_ratio":0.9}}}}"#
    ));
    assert!(razor_only.get("passed").as_bool(), "{razor_only:?}");
    assert!(
        razor_only
            .get("summary")
            .as_str()
            .starts_with("MESH_QA=PASS ")
    );
}

#[test]
fn mesh_qa_thresholds_change_the_classification() {
    let tmp = TempDir::new("thin_m1_thresholds");
    let glb = tmp.path().join("box.glb");
    boxes(&glb, false);
    let model = esc_path(&glb);

    let wide_rest = result(&format!(
        r#"{{"op":"mesh-qa","model":"{model}","compact":true,"thresholds":{{"rest_dihedral_deg":120}}}}"#
    ));
    assert_eq!(
        wide_rest.get("detail_hierarchy").get("rest_pct").as_f64(),
        100.0
    );
    // classification settings alone ask for no verdict
    assert_eq!(wide_rest.get("passed"), &Val::Null);

    let debris = tmp.path().join("debris.glb");
    boxes(&debris, true);
    let model = esc_path(&debris);
    let staged = result(&format!(
        r#"{{"op":"mesh-qa","model":"{model}","stage":1,"compact":true}}"#
    ));
    let topo = staged.get("topology");
    assert_eq!(
        topo.get("floating_islands").get("count").as_f64(),
        1.0,
        "{topo:?}"
    );
    assert!(codes(staged.get("failed_checks")).contains(&"FLOATING_ISLANDS".into()));
    let rows = topo.get("components").get("rows").as_arr();
    assert_eq!(rows.len(), 2);
    let small = rows[1].as_arr();
    assert_eq!(
        small[0].as_f64(),
        12.0,
        "triangles of the 5 cm box: {small:?}"
    );
    assert!(
        small[1].as_f64() < 0.01 && small[3].as_f64() > 0.3,
        "{small:?}"
    );

    let wider = result(&format!(
        r#"{{"op":"mesh-qa","model":"{model}","stage":1,"compact":true,"thresholds":{{"floating_area_ratio":0.001}}}}"#
    ));
    assert_eq!(
        wider
            .get("topology")
            .get("floating_islands")
            .get("count")
            .as_f64(),
        0.0
    );
    assert!(wider.get("passed").as_bool(), "{wider:?}");
}

/// Gate output without stage keeps the baseline stage-less table (WARN, debris row) and each row
/// whose value is the judged count carries its bound.
#[test]
fn mesh_qa_gate_without_stage_keeps_the_baseline_status() {
    let tmp = TempDir::new("thin_m1_gate");
    let debris = tmp.path().join("debris.glb");
    boxes(&debris, true);
    let model = esc_path(&debris);
    let g = result(&format!(
        r#"{{"op":"mesh-qa","model":"{model}","output_mode":"gate"}}"#
    ));
    assert_eq!(g.get("status").as_str(), "WARN", "{g:?}");
    let rows = g.get("failures").as_arr();
    let island = rows
        .iter()
        .find(|r| r.get("code").as_str() == "FLOATING_ISLANDS")
        .unwrap_or_else(|| panic!("no debris row: {g:?}"));
    assert_eq!(island.get("max_val").as_f64(), 1.0, "{island:?}");
    assert_eq!(island.get("threshold").as_f64(), 0.0, "{island:?}");
    // a razor row's value is a span's dihedral, not the judged ratio, so it has no bound
    let razor = rows
        .iter()
        .find(|r| r.get("code").as_str() == "RAZOR_EDGES")
        .unwrap_or_else(|| panic!("no razor row: {g:?}"));
    assert_eq!(razor.get("threshold"), &Val::Null, "{razor:?}");
}

#[test]
fn shape_diff_counts_aligned_geometry_outside_the_reference_frame() {
    let tmp = TempDir::new("shape_diff_extent");
    let make = |name: &str, size| {
        let glb = tmp.path().join(name);
        let mut b = SceneGlbBuilder::new();
        b.add_box([0.0; 3], size, &GREY);
        fs::write(&glb, b.build()).unwrap();
        esc_path(&glb)
    };
    for (axis, target, actual) in [
        ("y", [2.0, 1.0, 0.25], [2.0, 0.25, 1.0]),
        ("x", [1.0, 2.0, 0.25], [0.25, 2.0, 1.0]),
    ] {
        let source = make(&format!("source-{axis}.glb"), target);
        let model = make(&format!("test-{axis}.glb"), actual);
        for scale in [2.06, 4.0] {
            let reference = esc_path(&tmp.path().join(format!("ref-{axis}-{scale}.png")));
            let camera = format!(
                r#"{{"projection":"ortho","ortho_scale":{scale},"pos":[0,0,8],"target":[0,0,0]}}"#
            );
            run_json(&format!(
                r#"{{"op":"shot","model":"{source}","frame":0,"output":"{reference}","width":128,"height":128,"renderer":"cpu","background":"transparent","floor":false,"camera":{camera}}}"#
            ));
            let request = format!(
                r#""op":"shape-diff","model":"{model}","reference":"{reference}","camera":{camera},"axis":"{axis}""#
            );
            let metrics = result(&format!("{{{request}}}"));
            assert!(metrics.get("silhouette_iou").as_f64() < 0.30, "{metrics:?}");
            assert!(
                metrics.get("slice_width_err_pct").as_f64() > 250.0,
                "{metrics:?}"
            );
            assert!(
                metrics.get("aspect_ratio_err_pct").as_f64().abs() > 70.0,
                "{metrics:?}"
            );
            let gate = result(&format!(r#"{{{request},"output_mode":"gate"}}"#));
            assert_eq!(gate.get("status").as_str(), "FAIL", "{gate:?}");
            if axis == "y" && scale == 2.06 {
                for (field, limit, pass) in [
                    ("silhouette_iou", 0.25809, false),
                    ("contour_chamfer_px", 17.4599, true),
                ] {
                    let report = result(&format!(
                        r#"{{{request},"auto_align":false,"thresholds":{{"{field}":{limit}}}}}"#
                    ));
                    assert_eq!(report.get("passed").as_bool(), pass, "{report:?}");
                    assert!(report.get(field).as_f64() < limit, "{report:?}");
                }
            }
        }
    }
}

#[test]
fn shape_diff_of_a_model_against_its_own_render_is_identity() {
    let tmp = TempDir::new("thin_m1_self_diff");
    let glb = tmp.path().join("sphere.glb");
    let png = tmp.path().join("ref.png");
    let mut b = SceneGlbBuilder::new();
    b.add_sphere([0.0, 0.5, 0.0], 0.45, 16, 24, &GREY);
    fs::write(&glb, b.build()).unwrap();
    let model = esc_path(&glb);
    let reference = esc_path(&png);
    let camera = r#"{"projection":"ortho","ortho_scale":1.25,"yaw_deg":0,"pitch_deg":0,"distance":4.0,"target":[0,0.5,0]}"#;
    run_json(&format!(
        r#"{{"op":"shot","model":"{model}","frame":0,"output":"{reference}","width":256,"height":256,"renderer":"cpu","background":"transparent","camera":{camera}}}"#
    ));

    let d = result(&format!(
        r#"{{"op":"shape-diff","model":"{model}","reference":"{reference}","camera":{camera},"compact":true}}"#
    ));
    assert_eq!(d.get("passed"), &Val::Null, "{d:?}");
    assert_eq!(d.get("suggested_patches"), &Val::Null);
    assert!(d.get("silhouette_iou").as_f64() >= 0.98, "{d:?}");
    assert!(d.get("contour_chamfer_px").as_f64() <= 1.0, "{d:?}");
    assert!(d.get("contour_chamfer_diag_pct").as_f64() <= 0.3, "{d:?}");
    assert!(d.get("aspect_ratio_err_pct").as_f64().abs() <= 2.0, "{d:?}");
    d.get("slice_width_err_pct").as_f64();

    let judged = result(&format!(
        r#"{{"op":"shape-diff","model":"{model}","reference":"{reference}","camera":{camera},"compact":true,"thresholds":{{"silhouette_iou":0.9,"contour_chamfer_px":4,"aspect_ratio_err_pct":5}}}}"#
    ));
    assert!(judged.get("passed").as_bool(), "{judged:?}");
    assert!(
        judged
            .get("summary")
            .as_str()
            .starts_with("SHAPE_DIFF=PASS ")
    );
}
