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
fn texture_preserves_source_unless_a_cap_is_requested() {
    let tmp = TempDir::new("thin_s3_texmax");
    let model = tmp.path().join("box.glb");
    write_box(&model);
    let tex = tmp.path().join("big.png");
    write_png_rgba(&tex, 1024, 1024, &vec![200u8; 1024 * 1024 * 4]);
    let small = tmp.path().join("small-source.png");
    write_png_rgba(&small, 8, 4, &[200; 8 * 4 * 4]);
    for (name, source, cap, resized) in [
        ("native", &tex, "", false),
        ("material", &tex, r#","texture_max":512"#, true),
        ("sprite", &tex, r#","texture_max":512"#, true),
        ("small", &small, r#","texture_max":8192"#, false),
    ] {
        let texture_field = if name == "sprite" {
            format!(
                r#""vfx_particles":[{{"kind":"dust","pos":[0,0.5,0],"texture":"{}"}}]"#,
                esc_path(source)
            )
        } else {
            format!(
                r#""material_overrides":[{{"match":"box","back_texture":"{}"}}]"#,
                esc_path(source)
            )
        };
        let path = tmp.path().join(format!("{name}.png"));
        let job = format!(
            r#"{{"op":"shot","model":"{}","renderer":"cpu","frame":0,"width":32,"height":32,"output":"{}",{texture_field}{cap}}}"#,
            esc_path(&model),
            esc_path(&path)
        );
        let out = run_cli(
            &["submit", "--standalone", "--mem-mb", "256", "--json", "-"],
            Some(&job),
            None,
        );
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success() && path.exists(),
            "{stdout}{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let reply = parse_json(&stdout);
        if resized {
            let row = adjusted_row(&reply, "texture_max", "texture_downsized");
            assert_eq!(row.get("got").as_f64(), 512.0, "{row:?}");
            assert_eq!(row.get("used").as_f64(), 512.0, "{row:?}");
        } else {
            assert!(!stdout.contains("texture_downsized"), "{stdout}");
        }
    }
}

#[test]
fn image_layers_and_shape_diff_preserve_source_dimensions() {
    let tmp = TempDir::new("thin_s3_native_image");
    let wide = tmp.path().join("wide.png");
    write_png_rgba(&wide, 9000, 8, &vec![200; 9000 * 8 * 4]);
    let dry = run_json(&format!(
        r#"{{"op":"shot","renderer":"cpu","width":64,"height":64,"frame":0,"output":"unused.png","dry_run":true,"ui":{{"layers":[{{"name":"wide","image":{{"file":"{}","h":0.01}}}}],"report":["layout"],"report_at":[0]}}}}"#,
        esc_path(&wide),
    ));
    let response = parse_json(&dry);
    let row = response
        .get("result")
        .get("preview")
        .get("ui")
        .get("layout")
        .get("boxes")
        .get("rows")
        .as_arr()[0]
        .as_arr();
    let width = row[4].as_f64() - row[2].as_f64();
    assert!((width - 720.0).abs() < 0.01, "{row:?}");

    let model = tmp.path().join("box.glb");
    write_box(&model);
    let reference = tmp.path().join("ref.png");
    let overlay = tmp.path().join("overlay.png");
    let model = esc_path(&model);
    let ref_path = esc_path(&reference);
    let camera = r#"{"projection":"ortho","ortho_scale":1.75,"yaw_deg":0,"pitch_deg":0,"distance":4.0,"target":[0,0.5,0]}"#;
    run_json(&format!(
        r#"{{"op":"shot","model":"{model}","renderer":"cpu","frame":0,"width":1280,"height":192,"background":"transparent","camera":{camera},"output":"{ref_path}"}}"#,
    ));
    run_json(&format!(
        r#"{{"op":"shape-diff","model":"{model}","reference":"{ref_path}","camera":{camera},"output_overlay":"{}"}}"#,
        esc_path(&overlay),
    ));
    assert_eq!(
        formframe::img_decode::probe_image_header(&fs::read(overlay).unwrap()),
        Some(("image/png", 1280, 192))
    );
}

#[test]
fn bake_map_size_does_not_cap_the_source_texture() {
    let tmp = TempDir::new("thin_s3_bake_source_texture");
    let source = tmp.path().join("source.png");
    write_png_rgba(&source, 64, 16, &vec![100; 64 * 16 * 4]);
    let image_bytes = fs::read(source).unwrap();
    let mut g = Gltf {
        bin: vec![],
        bvs: vec![],
        accs: vec![],
    };
    let pos = g.f32s(
        &[-1., -1., 0., 1., -1., 0., 1., 1., 0., -1., 1., 0.],
        "VEC3",
        4,
        Some(([-1., -1., 0.], [1., 1., 0.])),
    );
    let normal = g.f32s(&[0., 0., 1.].repeat(4), "VEC3", 4, None);
    let uv = g.f32s(&[0., 0., 1., 0., 1., 1., 0., 1.], "VEC2", 4, None);
    let indices = g.u16s(&[0, 1, 2, 0, 2, 3], "SCALAR", 6);
    let offset = g.bin.len();
    g.bin.extend_from_slice(&image_bytes);
    let image = g.view((offset, image_bytes.len()));
    let doc = format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],"nodes":[{{"mesh":0}}],"meshes":[{{"primitives":[{{"attributes":{{"POSITION":{pos},"NORMAL":{normal},"TEXCOORD_0":{uv}}},"indices":{indices},"material":0}}]}}],"materials":[{{"pbrMetallicRoughness":{{"baseColorTexture":{{"index":0}}}}}}],"images":[{{"bufferView":{image},"mimeType":"image/png"}}],"textures":[{{"source":0}}],"buffers":[{{"byteLength":{}}}],"bufferViews":[{}],"accessors":[{}]}}"#,
        g.bin.len(),
        g.bvs.join(","),
        g.accs.join(",")
    );
    let input = tmp.path().join("quad.glb");
    fs::write(&input, build_glb(&doc, &g.bin)).unwrap();
    let output = tmp.path().join("baked.glb");
    let input = esc_path(&input);
    let reply = run_json(&format!(
        r#"{{"op":"bake-maps","high":"{input}","low":"{input}","output":"{}","maps":["base_color"],"size":16,"export_pngs":true}}"#,
        esc_path(&output),
    ));
    assert!(!reply.contains("texture_downsized"), "{reply}");
    let response = parse_json(&reply);
    let result = response.get("result");
    assert!(result.get("coverage_pct").as_f64() > 0.0, "{reply}");
    let png_outputs = result.get("png_outputs").as_arr();
    assert_eq!(
        formframe::img_decode::probe_image_header(&fs::read(png_outputs[0].as_str()).unwrap()),
        Some(("image/png", 16, 16))
    );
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
