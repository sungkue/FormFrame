mod common;
use common::{
    TempDir, esc_path as path,
    glb::{Gltf, build_glb, closed_box_data},
};

use formframe::{Model, json::J};
use std::{fs, path::Path};

/// Runs one job; returns (exit ok, whole response: result, metrics, adjusted or error).
fn submit(job: &str) -> (bool, J) {
    let o = common::run_cli(&["submit", "--standalone", "--json", "-"], Some(job), None);
    let x = formframe::parse(&o.stdout).unwrap_or_else(|e| {
        panic!(
            "{e}: {} {}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        )
    });
    (o.status.success(), x)
}

fn ok(job: &str) -> J {
    let (success, x) = submit(job);
    assert!(success, "{x:?}");
    x
}

/// Unit cube with 8 shared corners (watertight, one shell) carrying a TEXCOORD_0 attribute.
fn uv_cube(p: &Path) {
    let (pos, nrm, idx, lo, hi) = closed_box_data([-0.5, -0.5, -0.5], [0.5, 0.5, 0.5]);
    let uv: Vec<f32> = pos
        .chunks(3)
        .flat_map(|v| [v[0] + 0.5, v[1] + 0.5])
        .collect();
    let mut g = Gltf {
        bin: Vec::new(),
        bvs: Vec::new(),
        accs: Vec::new(),
    };
    let pa = g.f32s(&pos, "VEC3", 8, Some((lo, hi)));
    let na = g.f32s(&nrm, "VEC3", 8, None);
    let ta = g.f32s(&uv, "VEC2", 8, None);
    let ia = g.u16s(&idx, "SCALAR", idx.len());
    let doc = format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],"nodes":[{{"name":"cube","mesh":0}}],"meshes":[{{"primitives":[{{"attributes":{{"POSITION":{pa},"NORMAL":{na},"TEXCOORD_0":{ta}}},"indices":{ia}}}]}}],"buffers":[{{"byteLength":{}}}],"bufferViews":[{}],"accessors":[{}]}}"#,
        g.bin.len(),
        g.bvs.join(","),
        g.accs.join(",")
    );
    fs::write(p, build_glb(&doc, &g.bin)).unwrap();
}

fn adjusted_row<'a>(x: &'a J, field: &str) -> Option<&'a J> {
    x["adjusted"]
        .items()
        .unwrap_or(&[])
        .iter()
        .find(|r| r["field"] == J::Str(field.into()))
}

#[test]
fn polishing_a_uv_mesh_reports_the_dropped_attribute() {
    let tmp = TempDir::new("thin_m2_uv");
    let input = tmp.path().join("cube.glb");
    let output = tmp.path().join("out.glb");
    uv_cube(&input);
    let x = ok(&format!(
        r#"{{"op":"mesh-polish","model":"{}","output":"{}"}}"#,
        path(&input),
        path(&output)
    ));
    // one row on the request field the data came from, counting the primitives that lost it
    let row =
        adjusted_row(&x, "model").unwrap_or_else(|| panic!("TEXCOORD_0 drop not reported: {x:?}"));
    assert_eq!(
        row["got"]["attributes"]["TEXCOORD_0"],
        J::Num(1.0),
        "{row:?}"
    );
    assert_eq!(row["got"]["targets"], J::Null, "{row:?}");
    assert_eq!(row["used"], J::Null);
    assert_eq!(row["why"], J::Str("dropped_by_remesh".into()));
    // No style or stage was asked for, so no verdict.
    assert_eq!(x["result"]["passed"], J::Null, "{x:?}");
    let m = Model::load(&output).unwrap();
    let prim = &m.doc["meshes"].items().unwrap()[0]["primitives"]
        .items()
        .unwrap()[0];
    assert_eq!(prim["attributes"]["TEXCOORD_0"], J::Null);
}

#[test]
fn radius_over_the_edge_span_cap_reports_the_applied_radius() {
    let tmp = TempDir::new("thin_m2_cap");
    let input = tmp.path().join("cube.glb");
    let output = tmp.path().join("out.glb");
    uv_cube(&input);
    // Edges are 1 m, so 0.1 x 1 m caps every edge offset below the 0.5 m asked for.
    let x = ok(&format!(
        r#"{{"op":"mesh-polish","model":"{}","output":"{}","mode":"edge_bevel","bevel_radius":0.5,"bevel_span_fraction":0.1}}"#,
        path(&input),
        path(&output)
    ));
    let r = &x["result"];
    let part = &r["parts"].items().unwrap()[0];
    assert_eq!(
        part["algorithm"],
        J::Str("edge_bevel".into()),
        "edge_bevel fell back, so the span cap never applied: {x:?}"
    );
    for key in ["bevel_radius_applied_min", "bevel_radius_applied_mean"] {
        assert!((r[key].f().unwrap() - 0.1).abs() < 1e-9, "{key}: {r:?}");
        assert!(
            (part[key].f().unwrap() - 0.1).abs() < 1e-9,
            "{key}: {part:?}"
        );
    }
    assert_eq!(part["bevel_radius"].f().unwrap(), 0.5);
    let row = adjusted_row(&x, "bevel_radius")
        .unwrap_or_else(|| panic!("radius cap not reported: {x:?}"));
    assert_eq!(row["got"].f().unwrap(), 0.5);
    assert!((row["used"].f().unwrap() - 0.1).abs() < 1e-9, "{row:?}");
    assert_eq!(row["why"], J::Str("capped_by_edge_span".into()));
}

#[test]
fn values_past_the_old_caps_run() {
    let tmp = TempDir::new("thin_m2_open");
    let input = tmp.path().join("cube.glb");
    let output = tmp.path().join("out.glb");
    uv_cube(&input);
    // segments was capped at 4 and angle_deg at 170 before.
    let x = ok(&format!(
        r#"{{"op":"mesh-polish","model":"{}","output":"{}","mode":"edge_bevel","segments":6,"part_rules":[{{"match":"*","angle_deg":175,"segments":6}}],"compact":true}}"#,
        path(&input),
        path(&output)
    ));
    let r = &x["result"];
    assert_eq!(r["passed"], J::Null, "{x:?}");
    assert_eq!(r["mode"], J::Str("edge_bevel".into()), "{x:?}");
    // 90 degree edges stay below a 175 degree threshold: nothing beveled, no applied radius.
    assert_eq!(r["bevel_radius_applied_min"], J::Null, "{x:?}");
    assert!(output.is_file());

    let output2 = tmp.path().join("out2.glb");
    let x = ok(&format!(
        r#"{{"op":"mesh-polish","model":"{}","output":"{}","mode":"edge_bevel","segments":6}}"#,
        path(&input),
        path(&output2)
    ));
    let part = &x["result"]["parts"].items().unwrap()[0];
    // Whatever ran is what the result names; a fallback is listed in adjusted.
    assert_eq!(x["result"]["mode"], part["algorithm"], "{x:?}");
    if part["algorithm"] != J::Str("edge_bevel".into()) {
        let row =
            adjusted_row(&x, "mode").unwrap_or_else(|| panic!("fallback not reported: {x:?}"));
        assert_eq!(row["why"], J::Str("edge_bevel_failed".into()), "{x:?}");
    }
    assert!(x["result"]["faces_after"].u().unwrap() > 12, "{x:?}");
}

/// A resolution the old schema allowed (<= 128) whose grid passes the budget runs as on the
/// baseline: the grid is cropped to 148 cells per axis and the crop is listed.
#[test]
fn sdf_grid_at_an_old_resolution_over_the_budget_is_cropped_and_runs() {
    let tmp = TempDir::new("thin_m2_crop");
    let input = tmp.path().join("cube.glb");
    let output = tmp.path().join("out.glb");
    uv_cube(&input);
    // 1 m cube, radius 0.5: 391 cells per axis x 32 B = 1.9 GB, over the 280 MB budget
    let job = format!(
        r#"{{"op":"mesh-polish","model":"{}","output":"{}","mode":"sdf_fillet","sdf_resolution":128,"bevel_radius":0.5,"compact":true}}"#,
        path(&input),
        path(&output)
    );
    let o = common::run_cli(
        &["submit", "--standalone", "--mem-mb", "256", "--json", "-"],
        Some(&job),
        None,
    );
    let x = formframe::parse(&o.stdout).unwrap();
    assert!(o.status.success(), "{x:?}");
    let row =
        adjusted_row(&x, "bevel_radius").unwrap_or_else(|| panic!("crop not reported: {x:?}"));
    assert_eq!(row["why"], J::Str("sdf_grid_cropped".into()));
    assert_eq!(row["got"], J::Num(0.5));
    let dims: Vec<f64> = row["used"]
        .items()
        .unwrap()
        .iter()
        .map(|d| d.f().unwrap())
        .collect();
    assert_eq!(dims, [148.0, 148.0, 148.0], "{row:?}");
    assert!(output.is_file());
}

#[test]
fn sdf_grid_over_the_memory_budget_is_rejected_with_numbers() {
    let tmp = TempDir::new("thin_m2_mem");
    let input = tmp.path().join("cube.glb");
    let output = tmp.path().join("out.glb");
    uv_cube(&input);
    let (success, x) = submit(&format!(
        r#"{{"op":"mesh-polish","model":"{}","output":"{}","mode":"sdf_fillet","sdf_resolution":100000}}"#,
        path(&input),
        path(&output)
    ));
    assert!(!success, "{x:?}");
    let err = x["error"].s().unwrap();
    assert!(
        err.contains("sdf_resolution 100000")
            && err.contains("MB, over the")
            && err.contains("working-memory budget"),
        "{err}"
    );
    assert!(!output.exists());
}
