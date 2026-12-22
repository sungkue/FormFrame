#![allow(clippy::chunks_exact_to_as_chunks)]
mod common;
use common::png::write_png_rgba;
use common::{TempDir, esc_path as jstr, mae_rgb, png::decode_png_rgb24, run_cli};
use std::{fs, path::Path};

// This file's runs keep `--cpu-pct 100` (no CPU cap, full thread count), as before the shared harness.
fn run_json_res(job: &str) -> (bool, String, String) {
    let out = run_cli(
        &["submit", "--standalone", "--cpu-pct", "100", "--json", "-"],
        Some(job),
        None,
    );
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// A call's `error`, read from its `--standalone --json` reply on stdout.
fn run_err(job: &str) -> (bool, String) {
    let (ok, stdout, _) = run_json_res(job);
    let err = formframe::parse(stdout.trim().as_bytes())
        .ok()
        .and_then(|r| r["error"].s().ok().map(str::to_owned))
        .unwrap_or(stdout);
    (ok, err)
}

fn run_json(job: &str) -> String {
    let (ok, stdout, stderr) = run_json_res(job);
    assert!(ok, "formframe failed:\nstdout: {stdout}\nstderr: {stderr}");
    stdout
}

fn has_gpu(dir: &Path) -> bool {
    let model = dir.join("probe.glb");
    if !model.exists() {
        write_quad_glb(
            &model,
            0.0,
            0.5,
            0.0,
            0.25,
            [1.0, 1.0, 1.0, 1.0],
            "ProbeMat",
        );
    }
    let out = dir.join("probe.png");
    let res = run_json(&format!(
        r#"{{"op":"shot","model":"{}","renderer":"auto","frame":0,"width":64,"height":64,"output":"{}"}}"#,
        jstr(&model),
        jstr(&out)
    ));
    let gpu = res.contains(r#""renderer":"gpu""#);
    if !gpu {
        common::gpu_skip("GPU probe rendered on the CPU");
    }
    gpu
}

fn write_quad_glb(
    path: &Path,
    cx: f32,
    cy: f32,
    z: f32,
    half: f32,
    base_factor: [f32; 4],
    mat_name: &str,
) {
    let positions: [[f32; 3]; 4] = [
        [cx - half, cy - half, z],
        [cx + half, cy - half, z],
        [cx + half, cy + half, z],
        [cx - half, cy + half, z],
    ];
    let normals: [[f32; 3]; 4] = [[0.0, 0.0, 1.0]; 4];
    let uvs: [[f32; 2]; 4] = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    let indices: [u16; 6] = [0, 1, 2, 0, 2, 3];

    let mut bin = Vec::new();
    let pos_off = bin.len();
    for p in positions {
        for f in p {
            bin.extend_from_slice(&f.to_le_bytes());
        }
    }
    let norm_off = bin.len();
    for n in normals {
        for f in n {
            bin.extend_from_slice(&f.to_le_bytes());
        }
    }
    let uv_off = bin.len();
    for u in uvs {
        for f in u {
            bin.extend_from_slice(&f.to_le_bytes());
        }
    }
    let idx_off = bin.len();
    for idx in indices {
        bin.extend_from_slice(&idx.to_le_bytes());
    }
    while bin.len() % 4 != 0 {
        bin.push(0);
    }

    let mut min_p = [f32::INFINITY; 3];
    let mut max_p = [f32::NEG_INFINITY; 3];
    for p in positions {
        for k in 0..3 {
            min_p[k] = min_p[k].min(p[k]);
            max_p[k] = max_p[k].max(p[k]);
        }
    }

    let json = format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],"nodes":[{{"mesh":0,"name":"Quad"}}],"meshes":[{{"primitives":[{{"attributes":{{"POSITION":0,"NORMAL":1,"TEXCOORD_0":2}},"indices":3,"material":0}}]}}],"materials":[{{"name":"{mat_name}","doubleSided":true,"pbrMetallicRoughness":{{"baseColorFactor":[{},{},{},{}],"metallicFactor":0.0,"roughnessFactor":0.9}}}}],"buffers":[{{"byteLength":{}}}],"bufferViews":[{{"buffer":0,"byteOffset":{pos_off},"byteLength":48}},{{"buffer":0,"byteOffset":{norm_off},"byteLength":48}},{{"buffer":0,"byteOffset":{uv_off},"byteLength":32}},{{"buffer":0,"byteOffset":{idx_off},"byteLength":12}}],"accessors":[{{"bufferView":0,"componentType":5126,"count":4,"type":"VEC3","min":[{},{},{}],"max":[{},{},{}]}},{{"bufferView":1,"componentType":5126,"count":4,"type":"VEC3"}},{{"bufferView":2,"componentType":5126,"count":4,"type":"VEC2"}},{{"bufferView":3,"componentType":5123,"count":6,"type":"SCALAR"}}]}}"#,
        base_factor[0],
        base_factor[1],
        base_factor[2],
        base_factor[3],
        bin.len(),
        min_p[0],
        min_p[1],
        min_p[2],
        max_p[0],
        max_p[1],
        max_p[2],
    );
    fs::write(path, common::glb::build_glb(&json, &bin)).unwrap();
}

#[test]
fn phase3a_fluid_2d_cpu_gpu_parity_and_standing_clear() {
    let dir = TempDir::new("phase3a_fluid");
    let pillar = dir.path().join("pillar.glb");
    // Standing panel at x=0, y in [0.0..1.4], z=0 so top sits above standing_clear [0.10, 0.35]
    write_quad_glb(
        &pillar,
        0.0,
        0.7,
        0.0,
        0.35,
        [0.95, 0.90, 0.85, 1.0],
        "Pillar",
    );

    let base_out = dir.path().join("base.png");
    let cpu_out = dir.path().join("cpu_fluid.png");
    let gpu_out = dir.path().join("gpu_fluid.png");

    let common = r#""floor":true,"floor_y":0.0,"background":[230,222,208],"camera":{"pos":[0.0,3.2,4.5],"target":[0.0,0.4,0.0],"fov_deg":45},"width":128,"height":128,"fps":30,"frame":6"#;
    let fluid_cfg = r#","vfx_fluid_2d":[{"vel_n":48,"gas_n":96,"size_m":6.0,"center":[0.0,0.0],"floor_y":0.0,"rows":24,"color":[0.02,0.02,0.02],"opacity":0.95,"wash_steps":[0.35,0.28,0.25],"standing_clear":[0.10,0.35],"vents":[{"from":[-0.8,0.05,0.5],"to":[0.8,0.05,-0.5],"t0":0.0,"t1":0.3,"vel":[1.2,0.0],"dose":1.5,"radius":0.45}],"colliders":[{"actor":0,"radius":0.35}]}]"#;

    run_json(&format!(
        r#"{{"op":"shot","model":"{}","renderer":"cpu",{common},"output":"{}"}}"#,
        jstr(&pillar),
        jstr(&base_out)
    ));
    run_json(&format!(
        r#"{{"op":"shot","model":"{}","renderer":"cpu",{common}{fluid_cfg},"output":"{}"}}"#,
        jstr(&pillar),
        jstr(&cpu_out)
    ));

    let base_rgb = decode_png_rgb24(&base_out);
    let cpu_rgb = decode_png_rgb24(&cpu_out);
    let mut darkened = 0usize;
    for (a, b) in base_rgb.chunks_exact(3).zip(cpu_rgb.chunks_exact(3)) {
        if a[0].saturating_sub(b[0]) > 8 {
            darkened += 1;
        }
    }
    assert!(
        darkened > 40,
        "expected fluid ink to darken surrounding floor pixels, got darkened={darkened}"
    );
    // Standing body center pixel above standing_clear ceiling (y > 0.5m) must stay clean
    let chest_px = (52 * 128 + 64) * 3;
    let chest_diff = mae_rgb(
        &base_rgb[chest_px..chest_px + 3],
        &cpu_rgb[chest_px..chest_px + 3],
    );
    assert!(
        chest_diff <= 1.0,
        "standing_clear should keep upper body clear, got chest_diff={chest_diff:.2}"
    );

    if has_gpu(dir.path()) {
        let gpu_base_out = dir.path().join("gpu_base.png");
        run_json(&format!(
            r#"{{"op":"shot","model":"{}","renderer":"gpu",{common},"output":"{}"}}"#,
            jstr(&pillar),
            jstr(&gpu_base_out)
        ));
        run_json(&format!(
            r#"{{"op":"shot","model":"{}","renderer":"gpu",{common}{fluid_cfg},"output":"{}"}}"#,
            jstr(&pillar),
            jstr(&gpu_out)
        ));
        let gpu_base_rgb = decode_png_rgb24(&gpu_base_out);
        let gpu_rgb = decode_png_rgb24(&gpu_out);
        let base_mae = mae_rgb(&base_rgb, &gpu_base_rgb);
        let mae = mae_rgb(&cpu_rgb, &gpu_rgb);
        let delta_mae = base_rgb
            .iter()
            .zip(&cpu_rgb)
            .zip(gpu_base_rgb.iter().zip(&gpu_rgb))
            .map(|((&cb, &cf), (&gb, &gf))| {
                ((cb as f64 - cf as f64) - (gb as f64 - gf as f64)).abs()
            })
            .sum::<f64>()
            / base_rgb.len() as f64;
        eprintln!(
            "phase3a base_mae={base_mae:.3}, total_mae={mae:.3}, fluid_delta_mae={delta_mae:.3}"
        );
        assert!(
            delta_mae < 2.0,
            "CPU vs GPU vfx_fluid_2d delta MAE too high: {delta_mae:.3} (total={mae:.3}, base={base_mae:.3})"
        );
    }
}

#[test]
fn phase3b_custom_shader_failfast_and_validation() {
    let dir = TempDir::new("phase3b_val");
    let quad = dir.path().join("quad.glb");
    write_quad_glb(&quad, 0.0, 0.5, 0.0, 0.4, [1.0, 1.0, 1.0, 1.0], "InkQuad");

    let valid_glsl = dir.path().join("ok.glsl");
    fs::write(
        &valid_glsl,
        "vec4 shade_custom() { return vec4(u_tint * u_age, 1.0); }\n",
    )
    .unwrap();

    // 1. CPU renderer must fail fast when custom_shader is used
    let out_cpu = dir.path().join("cpu_fail.png");
    let (ok, err) = run_err(&format!(
        r#"{{"op":"shot","model":"{}","renderer":"cpu","frame":0,"width":64,"height":64,"material_overrides":[{{"match":"InkQuad","custom_shader":{{"glsl":"{}","uniforms":{{"u_age":0.5,"u_tint":[1.0,0.2,0.1]}}}}}}],"output":"{}"}}"#,
        jstr(&quad),
        jstr(&valid_glsl),
        jstr(&out_cpu)
    ));
    assert!(!ok, "renderer: cpu must reject custom_shader");
    assert!(
        err.to_lowercase().contains("gpu"),
        "expected GPU fail-fast error, got: {err}"
    );

    // 2. Reject #version directive & missing shade_custom entry
    let bad_ver = dir.path().join("bad_ver.glsl");
    fs::write(
        &bad_ver,
        "#version 330 core\nvec4 shade_custom() { return vec4(1.0); }\n",
    )
    .unwrap();
    let (ok, err) = run_err(&format!(
        r#"{{"op":"shot","model":"{}","renderer":"cpu","frame":0,"width":64,"height":64,"material_overrides":[{{"match":"InkQuad","custom_shader":{{"glsl":"{}"}}}}],"output":"{}"}}"#,
        jstr(&quad),
        jstr(&bad_ver),
        jstr(&out_cpu)
    ));
    assert!(!ok && err.contains("#version"), "unexpected err: {err}");

    let no_entry = dir.path().join("no_entry.glsl");
    fs::write(&no_entry, "vec4 helper() { return vec4(1.0); }\n").unwrap();
    let (ok, err) = run_err(&format!(
        r#"{{"op":"shot","model":"{}","renderer":"cpu","frame":0,"width":64,"height":64,"material_overrides":[{{"match":"InkQuad","custom_shader":{{"glsl":"{}"}}}}],"output":"{}"}}"#,
        jstr(&quad),
        jstr(&no_entry),
        jstr(&out_cpu)
    ));
    assert!(!ok && err.contains("shade_custom"), "unexpected err: {err}");

    // 3. Reject reserved built-in / gl_ uniform names in both override & material_keys
    let (ok, err) = run_err(&format!(
        r#"{{"op":"shot","model":"{}","renderer":"cpu","frame":0,"width":64,"height":64,"material_overrides":[{{"match":"InkQuad","custom_shader":{{"glsl":"{}","uniforms":{{"u_time":1.0}}}}}}],"output":"{}"}}"#,
        jstr(&quad),
        jstr(&valid_glsl),
        jstr(&out_cpu)
    ));
    assert!(!ok && err.contains("reserved"), "unexpected err: {err}");

    let (ok, err) = run_err(&format!(
        r#"{{"op":"shot","model":"{}","renderer":"cpu","frame":0,"width":64,"height":64,"material_keys":[{{"match":"InkQuad","keys":[{{"frame":0,"uniforms":{{"gl_Position":1.0}}}}]}}],"output":"{}"}}"#,
        jstr(&quad),
        jstr(&out_cpu)
    ));
    assert!(!ok && err.contains("gl_"), "unexpected err: {err}");

    // 4. The file against what the engine declares around it, checked before any GPU work:
    //    declaring a uniforms key with its JSON type is fine (only the GPU fail-fast remains);
    //    another type, a prelude name or main() is an error naming the file line.
    let job = |path: &Path| {
        format!(
            r#"{{"op":"shot","model":"{}","renderer":"cpu","frame":0,"width":64,"height":64,"material_overrides":[{{"match":"InkQuad","custom_shader":{{"glsl":"{}","uniforms":{{"u_age":0.5,"u_tint":[1.0,0.2,0.1]}}}}}}],"output":"{}"}}"#,
            jstr(&quad),
            jstr(path),
            jstr(&out_cpu)
        )
    };
    let own = dir.path().join("own_decl.glsl");
    fs::write(
        &own,
        "uniform vec3 u_tint;\nvec4 shade_custom() { return vec4(u_tint * u_age, 1.0); }\n",
    )
    .unwrap();
    let (ok, err) = run_err(&job(&own));
    assert!(
        !ok && err.to_lowercase().contains("gpu") && !err.contains("declares"),
        "own declaration of a uniforms key must pass the file check: {err}"
    );
    for (file, glsl, needle) in [
        (
            "mismatch.glsl",
            "\nuniform float u_tint;\nvec4 shade_custom() { return vec4(vec3(u_tint * u_age), 1.0); }\n",
            "custom_shader.uniforms.u_tint is vec3 in JSON but the shader declares it float (line 2)",
        ),
        (
            "prelude.glsl",
            "uniform float u_time;\nvec4 shade_custom() { return vec4(u_tint * u_age * u_time, 1.0); }\n",
            "line 1 declares uniform float u_time, but the engine already declares",
        ),
        (
            "main.glsl",
            "vec4 shade_custom() { return vec4(u_tint * u_age, 1.0); }\nvoid main() { }\n",
            "line 2 declares function void main(), but the engine already declares",
        ),
    ] {
        let path = dir.path().join(file);
        fs::write(&path, glsl).unwrap();
        let (ok, err) = run_err(&job(&path));
        assert!(!ok && err.contains(needle), "{file}: unexpected err: {err}");
    }
}

#[test]
fn phase3b_custom_shader_gpu_render_and_uniform_keys() {
    let dir = TempDir::new("phase3b_gpu");
    if !has_gpu(dir.path()) {
        return;
    }

    let quad = dir.path().join("quad.glb");
    write_quad_glb(&quad, 0.0, 0.5, 0.0, 0.45, [1.0, 1.0, 1.0, 1.0], "InkQuad");

    // 4x4 bright white+red custom texture
    let tex_path = dir.path().join("custom.png");
    let mut rgba = Vec::with_capacity(4 * 4 * 4);
    for _ in 0..16 {
        rgba.extend_from_slice(&[255, 220, 200, 255]);
    }
    write_png_rgba(&tex_path, 4, 4, &rgba);

    // Alpha custom shader mixing u_col0 -> u_col1 by animated u_age, modulated by u_tex0
    let shader_alpha = dir.path().join("anim.glsl");
    fs::write(
        &shader_alpha,
        r#"
vec4 shade_custom() {
    vec3 t = u_has_custom_tex[0] != 0 ? texture(u_tex0, v_uv0).rgb : vec3(1.0);
    vec3 c = mix(u_col0, u_col1, clamp(u_age, 0.0, 1.0)) * t;
    return vec4(c, 0.92);
}
"#,
    )
    .unwrap();

    let seq_dir = dir.path().join("seq_alpha");
    run_json(&format!(
        r#"{{"op":"shot","model":"{}","renderer":"gpu","format":"png_seq","start_frame":0,"end_frame":4,"fps":30,"width":96,"height":96,"floor":false,"background":[10,10,10],"camera":{{"pos":[0.0,0.5,2.0],"target":[0.0,0.5,0.0],"fov_deg":45}},"material_overrides":[{{"match":"InkQuad","custom_shader":{{"glsl":"{}","blend":"alpha","textures":{{"u_tex0":"{}"}},"uniforms":{{"u_age":0.0,"u_col0":[1.0,0.1,0.1],"u_col1":[0.1,0.2,1.0]}}}}}}],"material_keys":[{{"match":"InkQuad","keys":[{{"frame":0,"uniforms":{{"u_age":0.0}}}},{{"frame":4,"uniforms":{{"u_age":1.0}}}}]}}],"output":"{}"}}"#,
        jstr(&quad),
        jstr(&shader_alpha),
        jstr(&tex_path),
        jstr(&seq_dir)
    ));

    let f0 = decode_png_rgb24(&seq_dir.join("rgb_0000.png"));
    let f4 = decode_png_rgb24(&seq_dir.join("rgb_0004.png"));
    let center = (48 * 96 + 48) * 3;
    assert!(
        f0[center] > f0[center + 2] + 30,
        "frame 0 should be red-dominant via u_col0: {:?}",
        &f0[center..center + 3]
    );
    assert!(
        f4[center + 2] > f4[center] + 30,
        "frame 4 should be blue-dominant via animated u_age=1.0 -> u_col1: {:?}",
        &f4[center..center + 3]
    );

    // Additive blend shader test + GLSL compile error test
    let shader_add = dir.path().join("add.glsl");
    fs::write(
        &shader_add,
        "vec4 shade_custom() { return vec4(0.4, 0.5, 0.2, 1.0); }\n",
    )
    .unwrap();
    let add_out = dir.path().join("add.png");
    run_json(&format!(
        r#"{{"op":"shot","model":"{}","renderer":"gpu","frame":0,"width":64,"height":64,"floor":false,"background":[40,40,40],"camera":{{"pos":[0.0,0.5,2.0],"target":[0.0,0.5,0.0],"fov_deg":45}},"material_overrides":[{{"match":"InkQuad","custom_shader":{{"glsl":"{}","blend":"add","depth_write":false}}}}],"output":"{}"}}"#,
        jstr(&quad),
        jstr(&shader_add),
        jstr(&add_out)
    ));
    let add_rgb = decode_png_rgb24(&add_out);
    let ac = (32 * 64 + 32) * 3;
    assert!(
        add_rgb[ac + 1] > 100,
        "additive shader should brighten center pixel: {:?}",
        &add_rgb[ac..ac + 3]
    );

    // The file declares the uniforms key itself with the JSON type: compiles (no second engine
    // declaration) and still receives the JSON value.
    let own_decl = dir.path().join("own_decl.glsl");
    fs::write(
        &own_decl,
        "uniform vec4 u_xtra;\nvec4 shade_custom() { return vec4(u_xtra.rgb, 1.0); }\n",
    )
    .unwrap();
    let own_out = dir.path().join("own_decl.png");
    run_json(&format!(
        r#"{{"op":"shot","model":"{}","renderer":"gpu","frame":0,"width":64,"height":64,"floor":false,"background":[10,10,10],"camera":{{"pos":[0.0,0.5,2.0],"target":[0.0,0.5,0.0],"fov_deg":45}},"material_overrides":[{{"match":"InkQuad","custom_shader":{{"glsl":"{}","blend":"opaque","uniforms":{{"u_xtra":[0.1,0.9,0.2,1.0]}}}}}}],"output":"{}"}}"#,
        jstr(&quad),
        jstr(&own_decl),
        jstr(&own_out)
    ));
    let own_rgb = decode_png_rgb24(&own_out);
    assert!(
        own_rgb[ac + 1] > own_rgb[ac] + 30,
        "u_xtra from JSON should make the centre green: {:?}",
        &own_rgb[ac..ac + 3]
    );

    let bad_glsl = dir.path().join("compile_err.glsl");
    fs::write(
        &bad_glsl,
        "vec4 shade_custom() { return vec4(undefined_symbol, 1.0); }\n",
    )
    .unwrap();
    let err_out = dir.path().join("err.png");
    let (ok, err) = run_err(&format!(
        r#"{{"op":"shot","model":"{}","renderer":"gpu","frame":0,"width":64,"height":64,"material_overrides":[{{"match":"InkQuad","custom_shader":{{"glsl":"{}"}}}}],"output":"{}"}}"#,
        jstr(&quad),
        jstr(&bad_glsl),
        jstr(&err_out)
    ));
    assert!(!ok, "bad GLSL must fail compilation on GPU");
    assert!(
        err.contains("line 1"),
        "expected the error on line 1 of the user's file, got: {err}"
    );
}

#[test]
fn noise_glsl_compiles() {
    let dir = TempDir::new("noise_glsl");
    if !has_gpu(dir.path()) {
        common::gpu_skip("Skipping noise GLSL compile: no GPU context");
        return;
    }
    let model = dir.path().join("quad.glb");
    write_quad_glb(&model, 0.0, 0.5, 0.0, 0.45, [1.0; 4], "InkQuad");
    let shader = dir.path().join("noise.glsl");
    fs::write(&shader, format!("{}\nvec4 shade_custom() {{ return vec4(vec3(ff_fbm(1u, vec3(0.2), 2, 2.0, 0.5)), 1.0); }}", formframe::noise::GLSL)).unwrap();
    let output = dir.path().join("noise.png");
    run_json(&format!(
        r#"{{"op":"shot","model":"{}","renderer":"gpu","frame":0,"width":64,"height":64,"material_overrides":[{{"match":"InkQuad","custom_shader":{{"glsl":"{}"}}}}],"output":"{}"}}"#,
        jstr(&model),
        jstr(&shader),
        jstr(&output)
    ));
    assert!(output.exists());
}

#[test]
fn combustion_validates_and_replays_at_the_same_depth_and_time() {
    let tmp = TempDir::new("combustion");
    let dir = tmp.path();
    let panel = dir.join("panel.glb");
    write_quad_glb(&panel, 0., 0.5, 1.1, 2., [0.3, 0.3, 0.3, 1.], "Panel");
    let shot = |name: &str, renderer: &str, frames: &str, z: f32, end: f32| {
        format!(
            r#"{{
                "op":"shot","renderer":"{renderer}","model":"{}","output":"{}",
                "width":96,"height":96,"floor":false,"fps":10,{frames},
                "camera":{{"pos":[0,0.5,4],"target":[0,0.5,0],"fov_deg":45}},
                "vfx_combustion":{{"pos":[0,0,{z}],"width":1,"resolution":32,"light":0,"t0":0.1,"t1":{end}}}
            }}"#,
            jstr(&panel),
            jstr(&dir.join(name))
        )
    };
    let still = r#""frame":5"#;
    let (ok, error) = run_err(&shot("late.png", "gpu", still, 2., 0.05));
    assert!(!ok && error.contains("vfx_combustion.t1"), "{error}");
    let (ok, error) = run_err(&shot("cpu.png", "cpu", still, 2., 1.));
    assert!(
        !ok && error.contains("vfx_combustion") && error.contains("GPU"),
        "{error}"
    );
    if !has_gpu(dir) {
        return;
    }
    let seq = r#""format":"png_seq","start_frame":0,"end_frame":5"#;
    let reply = run_json(&shot("seq", "gpu", seq, 2., 1.));
    assert!(reply.contains(r#""grid":[32,64,32]"#), "{reply}");
    run_json(&shot("still.png", "gpu", still, 2., 1.));
    run_json(&shot("hidden.png", "gpu", still, 0., 1.));
    let pixels = |file: &str| decode_png_rgb24(&dir.join(file));
    let cold = pixels("seq/rgb_0000.png");
    let hot = pixels("seq/rgb_0005.png");
    assert!(pixels("hidden.png") == cold, "fire leaked through panel");
    assert!(pixels("still.png") == hot, "single-frame warmup diverged");
    assert!(cold != pixels("seq/rgb_0003.png") && hot != pixels("seq/rgb_0003.png"));
    assert!(
        hot.chunks_exact(3)
            .zip(cold.chunks_exact(3))
            .any(|(a, b)| a[0].saturating_sub(b[0]) > 30)
    );
    // An empty background exercises the alpha readback rather than mesh coverage.
    run_json(&format!(
        r#"{{
            "op":"shot","renderer":"gpu","format":"png_seq","start_frame":5,"end_frame":5,
            "passes":["rgb","alpha"],"background":"transparent","floor":false,"fps":10,
            "width":96,"height":96,"camera":{{"pos":[0,0.5,3],"target":[0,0.5,0],"fov_deg":45}},
            "vfx_combustion":{{"pos":[0,0,0],"width":1,"resolution":32}},"output":"{}"
        }}"#,
        jstr(&dir.join("layers"))
    ));
    let alpha = pixels("layers/alpha_0005.png");
    assert!(alpha.contains(&0) && alpha.iter().any(|a| (1..255).contains(a)));
}
