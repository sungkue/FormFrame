mod common;
use common::glb::{Gltf, PbrMat, SceneGlbBuilder, build_glb};
use common::json::{Val, parse_json};
use common::png::write_png_rgba;
use common::{TempDir, esc_path, run_cli, run_json, run_json_res};
use std::{fs, path::Path};

/// A unit box (node "Box", no material, no UVs).
fn write_box(path: &Path) {
    let mut g = Gltf {
        bin: vec![],
        bvs: vec![],
        accs: vec![],
    };
    let mesh = g.mesh([-0.5, 0.0, -0.5], [0.5, 1.0, 0.5], None);
    let doc = format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],"nodes":[{{"mesh":0,"name":"Box"}}],"meshes":[{mesh}],"buffers":[{{"byteLength":{}}}],"bufferViews":[{}],"accessors":[{}]}}"#,
        g.bin.len(),
        g.bvs.join(","),
        g.accs.join(",")
    );
    fs::write(path, build_glb(&doc, &g.bin)).unwrap();
}

fn adjusted_row<'a>(response: &'a Val, field: &str, why: &str) -> &'a Val {
    response
        .get("adjusted")
        .as_arr_or_empty()
        .iter()
        .find(|r| {
            r.get("field") == &Val::Str(field.into()) && r.get("why") == &Val::Str(why.into())
        })
        .unwrap_or_else(|| panic!("no adjusted row {field}/{why} in {response:?}"))
}

#[test]
fn texture_larger_than_default_texture_max_is_reported() {
    let tmp = TempDir::new("thin_s3_texmax");
    let model = tmp.path().join("box.glb");
    write_box(&model);
    let tex = tmp.path().join("big.png");
    write_png_rgba(&tex, 1024, 1024, &vec![200u8; 1024 * 1024 * 4]);
    let out = run_json(&format!(
        r#"{{"op":"shot","model":"{}","renderer":"cpu","frame":0,"width":32,"height":32,"output":"{}","material_overrides":[{{"match":"box","back_texture":"{}"}}]}}"#,
        esc_path(&model),
        esc_path(&tmp.path().join("frame.png")),
        esc_path(&tex)
    ));
    let reply = parse_json(&out);
    let row = adjusted_row(&reply, "texture_max", "texture_downsized");
    assert_eq!(row.get("got"), &Val::Null, "{row:?}");
    assert_eq!(row.get("used").as_f64(), 512.0, "{row:?}");
}

#[test]
fn vfx_png_without_alpha_reports_luminance_alpha() {
    let tmp = TempDir::new("thin_s3_lumalpha");
    let model = tmp.path().join("box.glb");
    write_box(&model);
    // the engine writes a frame as an 8-bit RGB PNG without alpha
    let tex = tmp.path().join("rgb.png");
    run_json(&format!(
        r#"{{"op":"shot","model":"{}","renderer":"cpu","frame":0,"width":32,"height":32,"output":"{}"}}"#,
        esc_path(&model),
        esc_path(&tex)
    ));
    let out = run_json(&format!(
        r#"{{"op":"shot","model":"{}","renderer":"cpu","frame":0,"width":32,"height":32,"output":"{}","vfx_particles":[{{"kind":"dust","pos":[0,0.5,0],"texture":"{}"}}]}}"#,
        esc_path(&model),
        esc_path(&tmp.path().join("frame.png")),
        esc_path(&tex)
    ));
    let reply = parse_json(&out);
    let row = adjusted_row(&reply, "texture", "png_without_alpha");
    assert_eq!(row.get("used").as_str(), "luminance", "{row:?}");
    assert!(row.get("got").as_str().ends_with("rgb.png"), "{row:?}");
}

#[test]
fn shell_size_and_baked_triangles_past_old_caps_are_accepted_in_dry_run() {
    let tmp = TempDir::new("thin_s3_shell_dry");
    let model = tmp.path().join("box.glb");
    write_box(&model);
    let out = run_json(&format!(
        r#"{{"op":"shell","model":"{}","size":1024,"max_baked_triangles":10000000,"dry_run":true}}"#,
        esc_path(&model)
    ));
    assert!(out.contains("planned"), "{out}");
}

#[test]
fn shell_size_over_the_memory_budget_is_rejected_with_numbers() {
    let tmp = TempDir::new("thin_s3_shell_mem");
    let model = tmp.path().join("box.glb");
    write_box(&model);
    let (ok, stdout, stderr) = run_json_res(&format!(
        r#"{{"op":"shell","model":"{}","renderer":"cpu","size":400000,"output":"{}"}}"#,
        esc_path(&model),
        esc_path(&tmp.path().join("grid.png"))
    ));
    let text = format!("{stdout}{stderr}");
    assert!(!ok, "expected rejection: {text}");
    assert!(
        text.contains("400000 px") && text.contains("working-memory budget"),
        "{text}"
    );
    assert!(!tmp.path().join("grid.png").exists());
}

#[test]
fn shell_baked_export_within_the_old_caps_runs_whatever_the_memory_estimate() {
    let tmp = TempDir::new("thin_s3_shell_old_caps");
    let model = tmp.path().join("ball.glb");
    let mut b = SceneGlbBuilder::new();
    // 8064 triangles x 127 baked layers: the estimate says ~320 MB, over the 280 MB budget floor
    b.add_sphere(
        [0.0, 1.0, 0.0],
        1.0,
        64,
        64,
        &PbrMat::new("fur", [0.5, 0.5, 0.5], 0.0, 0.8),
    );
    fs::write(&model, b.build()).unwrap();
    let export = tmp.path().join("baked.glb");
    // the box excludes every vertex, so the written GLB stays small; the estimate counts all triangles
    let job = format!(
        r#"{{"op":"shell","model":"{}","renderer":"cpu","size":128,"layers":128,"max_baked_triangles":5000000,"export":"{}","export_mode":"baked-submesh","exclude_boxes":[{{"min":[-5,-5,-5],"max":[5,5,5]}}],"output":"{}"}}"#,
        esc_path(&model),
        esc_path(&export),
        esc_path(&tmp.path().join("grid.png"))
    );
    // --mem-mb 256 holds the budget at its 280 MB floor on any machine
    let out = run_cli(
        &["submit", "--standalone", "--mem-mb", "256", "--json", "-"],
        Some(job.as_str()),
        None,
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stdout}{stderr}");
    assert!(export.exists(), "{stdout}");
}
