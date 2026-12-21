#![allow(clippy::too_many_arguments, clippy::chunks_exact_to_as_chunks)]
mod common;
use common::png::write_png_rgba;
use common::run_json_res;

use common::{TempDir, esc_path as jstr, mae_rgb, png::decode_png_rgb24, run_json};
use std::{fs, path::Path};

fn has_gpu(dir: &Path) -> bool {
    let model = dir.join("probe.glb");
    if !model.exists() {
        write_quad_glb(&model, 0.2, [1.0, 1.0, 1.0, 1.0], None, false, false);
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

/// Write a standalone quad GLB on the XY plane centered at (0, cy, z), spanning [-half, +half],
/// with optional per-vertex COLOR_0 gradient (bottom=0 -> vcol_top on top), optional base color factor,
/// doubleSided, and KHR_materials_unlit.
fn write_quad_glb_ex(
    path: &Path,
    cx: f32,
    cy: f32,
    z: f32,
    half: f32,
    base_factor: [f32; 4],
    vcols: Option<[[f32; 4]; 4]>,
    double_sided: bool,
    khr_unlit: bool,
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
    let col_off = bin.len();
    if let Some(cols) = vcols {
        for c in cols {
            for f in c {
                bin.extend_from_slice(&f.to_le_bytes());
            }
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

    let mut bvs = vec![
        format!(r#"{{"buffer":0,"byteOffset":{pos_off},"byteLength":48}}"#),
        format!(r#"{{"buffer":0,"byteOffset":{norm_off},"byteLength":48}}"#),
        format!(r#"{{"buffer":0,"byteOffset":{uv_off},"byteLength":32}}"#),
    ];
    let mut accs = vec![
        format!(
            r#"{{"bufferView":0,"componentType":5126,"count":4,"type":"VEC3","min":[{},{},{}],"max":[{},{},{}]}}"#,
            min_p[0], min_p[1], min_p[2], max_p[0], max_p[1], max_p[2]
        ),
        r#"{"bufferView":1,"componentType":5126,"count":4,"type":"VEC3"}"#.to_string(),
        r#"{"bufferView":2,"componentType":5126,"count":4,"type":"VEC2"}"#.to_string(),
    ];
    let mut attrs = r#""POSITION":0,"NORMAL":1,"TEXCOORD_0":2"#.to_string();
    if vcols.is_some() {
        let bv_i = bvs.len();
        bvs.push(format!(
            r#"{{"buffer":0,"byteOffset":{col_off},"byteLength":64}}"#
        ));
        let ac_i = accs.len();
        accs.push(format!(
            r#"{{"bufferView":{bv_i},"componentType":5126,"count":4,"type":"VEC4"}}"#
        ));
        attrs.push_str(&format!(r#","COLOR_0":{ac_i}"#));
    }
    let idx_bv = bvs.len();
    bvs.push(format!(
        r#"{{"buffer":0,"byteOffset":{idx_off},"byteLength":12}}"#
    ));
    let idx_ac = accs.len();
    accs.push(format!(
        r#"{{"bufferView":{idx_bv},"componentType":5123,"count":6,"type":"SCALAR"}}"#
    ));

    let ext_mat = if khr_unlit {
        r#","extensions":{"KHR_materials_unlit":{}}"#
    } else {
        ""
    };
    let ext_used = if khr_unlit {
        r#","extensionsUsed":["KHR_materials_unlit"]"#
    } else {
        ""
    };

    let json = format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],"nodes":[{{"mesh":0,"name":"Quad"}}],"meshes":[{{"primitives":[{{"attributes":{{{attrs}}},"indices":{idx_ac},"material":0}}]}}],"materials":[{{"name":"{mat_name}","doubleSided":{double_sided},"pbrMetallicRoughness":{{"baseColorFactor":[{},{},{},{}],"metallicFactor":0.0,"roughnessFactor":0.9}}{ext_mat}}}],"buffers":[{{"byteLength":{}}}],"bufferViews":[{}],"accessors":[{}]{ext_used}}}"#,
        base_factor[0],
        base_factor[1],
        base_factor[2],
        base_factor[3],
        bin.len(),
        bvs.join(","),
        accs.join(","),
    );
    fs::write(path, common::glb::build_glb(&json, &bin)).unwrap();
}

fn write_quad_glb(
    path: &Path,
    half: f32,
    base_factor: [f32; 4],
    vcols: Option<[[f32; 4]; 4]>,
    double_sided: bool,
    khr_unlit: bool,
) {
    write_quad_glb_ex(
        path,
        0.0,
        0.5,
        0.0,
        half,
        base_factor,
        vcols,
        double_sided,
        khr_unlit,
        "InkMat",
    );
}

#[test]
fn phase1a_alpha_bolt_darkens_hanji_floor() {
    let tmp = TempDir::new("phase1a_bolt");
    let model = tmp.path().join("tiny.glb");
    write_quad_glb(&model, 0.04, [0.1, 0.1, 0.1, 1.0], None, false, true);

    let bolt_job = |renderer: &str, name: &str| {
        let out = tmp.path().join(format!("{name}.png"));
        format!(
            r#"{{
                "op":"shot",
                "model":"{}",
                "renderer":"{renderer}",
                "frame":3,
                "width":128,
                "height":128,
                "floor":true,
                "floor_y":0.0,
                "floor_color":[0.687, 0.521, 0.371],
                "camera":{{"pos":[0.0, 0.8, 2.2],"target":[0.0, 0.6, 0.0],"projection":"ortho","ortho_scale":1.6}},
                "vfx_particles":[{{
                    "kind":"bolt",
                    "pos":[0.0, 1.4, 0.0],
                    "target":[0.0, 0.0, 0.0],
                    "color":[[0.02, 0.02, 0.02], [0.02, 0.02, 0.02]],
                    "blend":"alpha",
                    "opacity":1.0,
                    "size":[0.04, 0.04],
                    "jitter":0.16,
                    "branches":2,
                    "sub_branches":2,
                    "min_px_width":1.5,
                    "taper_over_life":0.6,
                    "sway_amp":0.06,
                    "sway_hz":3.0,
                    "t0":0.0,
                    "life_s":0.5,
                    "seed":17
                }}],
                "output":"{}"
            }}"#,
            jstr(&model),
            jstr(&out)
        )
    };

    let cpu_a = tmp.path().join("cpu_a.png");
    let cpu_b = tmp.path().join("cpu_b.png");
    run_json(&bolt_job("cpu", "cpu_a"));
    run_json(&bolt_job("cpu", "cpu_b"));
    let rgb_a = decode_png_rgb24(&cpu_a);
    let rgb_b = decode_png_rgb24(&cpu_b);
    assert_eq!(
        rgb_a, rgb_b,
        "alpha bolt simulation/sway must be deterministic"
    );

    // Hanji corner pixel luminance is bright (~200+ sRGB), while alpha ink bolt pixels must darken it sharply (< 60).
    let dark_pixels = rgb_a
        .chunks_exact(3)
        .filter(|px| px[0] < 60 && px[1] < 60 && px[2] < 60)
        .count();
    assert!(
        dark_pixels >= 35,
        "alpha bolt must darken bright hanji floor pixels (found {dark_pixels})"
    );

    if has_gpu(tmp.path()) {
        run_json(&bolt_job("gpu", "gpu_a"));
        let gpu_rgb = decode_png_rgb24(&tmp.path().join("gpu_a.png"));
        let gpu_dark = gpu_rgb
            .chunks_exact(3)
            .filter(|px| px[0] < 60 && px[1] < 60 && px[2] < 60)
            .count();
        assert!(
            gpu_dark >= 35,
            "GPU alpha bolt must darken hanji floor too (found {gpu_dark})"
        );
    }
}

#[test]
fn phase1b_vcol_unlit_floor_color_and_material_keys_parity() {
    let tmp = TempDir::new("phase1b");
    let model = tmp.path().join("vcol_unlit.glb");
    // Left dark red, right bright white via COLOR_0
    let vcols = [
        [0.15, 0.05, 0.05, 1.0],
        [0.95, 0.90, 0.85, 1.0],
        [0.95, 0.90, 0.85, 1.0],
        [0.15, 0.05, 0.05, 1.0],
    ];
    write_quad_glb(&model, 0.45, [1.0, 1.0, 1.0, 1.0], Some(vcols), true, true);

    let make_job = |renderer: &str, frame: usize, name: &str| {
        let out = tmp.path().join(format!("{name}.png"));
        format!(
            r#"{{
                "op":"shot",
                "model":"{}",
                "renderer":"{renderer}",
                "frame":{frame},
                "width":96,
                "height":96,
                "floor":true,
                "floor_y":0.0,
                "floor_color":[0.68, 0.52, 0.37],
                "camera":{{"pos":[0.0, 0.5, 2.0],"target":[0.0, 0.5, 0.0],"projection":"ortho","ortho_scale":1.4}},
                "material_keys":[{{
                    "match":"InkMat",
                    "keys":[
                        {{"frame":0,"visible":true,"opacity":1.0}},
                        {{"frame":1,"visible":true,"opacity":0.5,"color":[0.2,0.8,0.4]}},
                        {{"frame":2,"visible":false}}
                    ]
                }}],
                "output":"{}"
            }}"#,
            jstr(&model),
            jstr(&out)
        )
    };

    run_json(&make_job("cpu", 0, "cpu_f0"));
    run_json(&make_job("cpu", 1, "cpu_f1"));
    run_json(&make_job("cpu", 2, "cpu_f2"));

    let rgb0 = decode_png_rgb24(&tmp.path().join("cpu_f0.png"));
    let rgb2 = decode_png_rgb24(&tmp.path().join("cpu_f2.png"));
    // Compare left vs right pixel inside quad at frame 0 to verify COLOR_0 gradient
    let px = |buf: &[u8], x: usize, y: usize| -> [u8; 3] {
        let o = (y * 96 + x) * 3;
        [buf[o], buf[o + 1], buf[o + 2]]
    };
    let left_px = px(&rgb0, 32, 48);
    let right_px = px(&rgb0, 64, 48);
    assert!(
        right_px[0] > left_px[0] + 60,
        "COLOR_0 gradient missing: left={left_px:?} right={right_px:?}"
    );
    // At frame 2 visible=false -> center matches floor color, differs strongly from frame 0
    assert!(
        mae_rgb(&rgb0, &rgb2) > 5.0,
        "material_keys visible=false did not hide mesh"
    );

    if has_gpu(tmp.path()) {
        run_json(&make_job("gpu", 0, "gpu_f0"));
        run_json(&make_job("gpu", 1, "gpu_f1"));
        run_json(&make_job("gpu", 2, "gpu_f2"));
        for f in 0..=2 {
            let c = decode_png_rgb24(&tmp.path().join(format!("cpu_f{f}.png")));
            let g = decode_png_rgb24(&tmp.path().join(format!("gpu_f{f}.png")));
            let mae = mae_rgb(&c, &g);
            assert!(
                mae < 1.5,
                "Phase 1-B CPU/GPU parity exceeded on frame {f}: MAE={mae:.3}"
            );
        }
    }
}

#[test]
fn phase2a_erosion_back_texture_and_depth_bias() {
    let tmp = TempDir::new("phase2a");
    let model = tmp.path().join("card.glb");
    write_quad_glb(&model, 0.5, [0.05, 0.05, 0.05, 1.0], None, true, true);

    // 16x16 horizontal ramp erosion PNG (left=0, right=255)
    let mut er_rgba = Vec::with_capacity(16 * 16 * 4);
    for _y in 0..16 {
        for x in 0..16 {
            let v = ((x * 255) / 15) as u8;
            er_rgba.extend_from_slice(&[v, v, v, 255]);
        }
    }
    let er_png = tmp.path().join("erosion.png");
    write_png_rgba(&er_png, 16, 16, &er_rgba);

    // Solid blue back texture (4x4)
    let mut bk_rgba = Vec::with_capacity(4 * 4 * 4);
    for _ in 0..16 {
        bk_rgba.extend_from_slice(&[20, 60, 230, 255]);
    }
    let bk_png = tmp.path().join("back.png");
    write_png_rgba(&bk_png, 4, 4, &bk_rgba);

    let er_job = |renderer: &str, er_val: f64, cam_z: f64, name: &str| {
        let out = tmp.path().join(format!("{name}.png"));
        format!(
            r#"{{
                "op":"shot",
                "model":"{}",
                "renderer":"{renderer}",
                "frame":0,
                "width":96,
                "height":96,
                "floor":false,
                "background":[240,235,225],
                "camera":{{"pos":[0.0, 0.5, {cam_z}],"target":[0.0, 0.5, 0.0],"projection":"ortho","ortho_scale":1.2}},
                "material_overrides":[{{
                    "match":"InkMat",
                    "unlit":true,
                    "erosion_map":"{}",
                    "erosion":{er_val},
                    "erosion_softness":0.05,
                    "edge_color":[0.9, 0.25, 0.08],
                    "edge_width":0.08,
                    "alpha_bands":[0.2, 0.6, 1.0],
                    "back_texture":"{}"
                }}],
                "output":"{}"
            }}"#,
            jstr(&model),
            jstr(&er_png),
            jstr(&bk_png),
            jstr(&out)
        )
    };

    run_json(&er_job("cpu", 0.5, 2.0, "front_cpu"));
    run_json(&er_job("cpu", 0.0, -2.0, "back_cpu"));

    let front = decode_png_rgb24(&tmp.path().join("front_cpu.png"));
    let back = decode_png_rgb24(&tmp.path().join("back_cpu.png"));
    // Left quarter of front quad must be eroded away to background (~240,235,225), right side dark ink
    let left_o = (48 * 96 + 24) * 3;
    let right_o = (48 * 96 + 72) * 3;
    assert!(
        front[left_o] > 210 && front[right_o] < 80,
        "erosion failed: left={:?} right={:?}",
        &front[left_o..left_o + 3],
        &front[right_o..right_o + 3]
    );
    // Back face shows blue from back_texture
    let mid_o = (48 * 96 + 48) * 3;
    assert!(
        back[mid_o + 2] > back[mid_o] + 40 && back[mid_o + 2] > back[mid_o + 1] + 35,
        "back_texture not sampled on back face: {:?}",
        &back[mid_o..mid_o + 3]
    );

    let gpu = has_gpu(tmp.path());
    if gpu {
        run_json(&er_job("gpu", 0.5, 2.0, "front_gpu"));
        run_json(&er_job("gpu", 0.0, -2.0, "back_gpu"));
        let fg = decode_png_rgb24(&tmp.path().join("front_gpu.png"));
        let bg = decode_png_rgb24(&tmp.path().join("back_gpu.png"));
        assert!(
            mae_rgb(&front, &fg) < 2.5,
            "front erosion GPU parity failed"
        );
        assert!(mae_rgb(&back, &bg) < 2.5, "back_texture GPU parity failed");
    }

    // Coplanar depth_bias_m test: Quad A at z=0 (red) vs Quad B at z=0 (green with depth_bias_m=0.05)
    let qa = tmp.path().join("qa.glb");
    let qb = tmp.path().join("qb.glb");
    write_quad_glb_ex(
        &qa,
        0.0,
        0.5,
        0.0,
        0.4,
        [0.9, 0.1, 0.1, 1.0],
        None,
        true,
        true,
        "MatA",
    );
    write_quad_glb_ex(
        &qb,
        0.0,
        0.5,
        0.0,
        0.4,
        [0.1, 0.9, 0.1, 1.0],
        None,
        true,
        true,
        "MatB",
    );
    let bias_job = |renderer: &str, name: &str| {
        let out = tmp.path().join(format!("{name}.png"));
        format!(
            r#"{{
                "op":"shot",
                "renderer":"{renderer}",
                "actors":[{{"model":"{}"}},{{"model":"{}"}}],
                "frame":0,
                "width":64,
                "height":64,
                "floor":false,
                "camera":{{"pos":[0.0, 0.5, 2.0],"target":[0.0, 0.5, 0.0],"projection":"ortho","ortho_scale":1.0}},
                "material_overrides":[{{"match":"MatB","depth_bias_m":0.05}}],
                "output":"{}"
            }}"#,
            jstr(&qa),
            jstr(&qb),
            jstr(&out)
        )
    };
    run_json(&bias_job("cpu", "bias_cpu"));
    let bc = decode_png_rgb24(&tmp.path().join("bias_cpu.png"));
    let center = (32 * 64 + 32) * 3;
    assert!(
        bc[center + 1] > bc[center] + 100,
        "depth_bias_m failed on CPU: {:?}",
        &bc[center..center + 3]
    );
    if gpu {
        run_json(&bias_job("gpu", "bias_gpu"));
        let bg = decode_png_rgb24(&tmp.path().join("bias_gpu.png"));
        let mae = mae_rgb(&bc, &bg);
        assert!(mae < 1.0, "depth_bias_m GPU parity failed: {mae:.3}");
    }
}

#[test]
fn mesh_sequence_alone_and_as_an_actor_obeys_hitstops() {
    let tmp = TempDir::new("sequence_clock");
    for (i, color) in [[1., 0., 0., 1.], [0., 0., 1., 1.]].into_iter().enumerate() {
        let path = tmp.path().join(format!("seq_{i}.glb"));
        write_quad_glb(&path, 0.2, color, None, true, true);
    }
    let pattern = jstr(&tmp.path().join("seq_{frame}.glb"));
    let seq = format!(r#""mesh_sequence":{{"pattern":"{pattern}","start":0,"end":1}}"#);
    let nested = format!(r#""actors":[{{{seq}}}]"#);
    let render = |name: &str, actor: &str, frame: usize, extra: &str| {
        let out = tmp.path().join(format!("{name}.png"));
        run_json(&format!(
            r#"{{"op":"shot","renderer":"cpu",{actor},"fps":10,"frame":{frame},
                "width":64,"height":64,"floor":false,"output":"{}"{extra}}}"#,
            jstr(&out)
        ));
        decode_png_rgb24(&out)
    };
    let first = render("first", &nested, 0, "");
    assert!(first == render("standalone", &seq, 0, ""));
    assert!(first != render("next", &nested, 1, ""));
    let stop = r#","hitstops":[{"t":0,"duration_s":0.5}]"#;
    assert!(first == render("held", &nested, 1, stop));
    let keyed = format!(r#"{stop},"time_scale_keys":[{{"t":0,"scale":1}}]"#);
    assert!(first == render("keyed", &seq, 1, &keyed));
}

#[test]
fn phase2b_mesh_particles_splat_and_mesh_sequence() {
    let tmp = TempDir::new("phase2b");
    let drop_glb = tmp.path().join("drop.glb");
    // Build a 0.5-half-extent 3D octahedron-like double quad / centered card so it covers XZ + XY
    write_quad_glb_ex(
        &drop_glb,
        0.0,
        0.0,
        0.0,
        0.5,
        [0.02, 0.02, 0.02, 1.0],
        None,
        true,
        true,
        "InkDrop",
    );

    let seq0 = tmp.path().join("seq_0000.glb");
    let seq1 = tmp.path().join("seq_0001.glb");
    write_quad_glb_ex(
        &seq0,
        -0.35,
        0.5,
        0.0,
        0.22,
        [0.85, 0.12, 0.12, 1.0],
        None,
        true,
        true,
        "SeqMat",
    );
    write_quad_glb_ex(
        &seq1,
        0.35,
        0.5,
        0.0,
        0.22,
        [0.12, 0.15, 0.90, 1.0],
        None,
        true,
        true,
        "SeqMat",
    );

    let pattern = tmp.path().join("seq_{:04d}.glb");
    let seq_job = |renderer: &str, frame: usize, mode: &str, name: &str| {
        let out = tmp.path().join(format!("{name}.png"));
        format!(
            r#"{{
                "op":"shot",
                "renderer":"{renderer}",
                "actors":[{{
                    "mesh_sequence":{{
                        "pattern":"{}",
                        "start":0,
                        "end":1,
                        "mode":"{mode}"
                    }}
                }}],
                "frame":{frame},
                "width":96,
                "height":96,
                "floor":true,
                "floor_y":0.0,
                "floor_color":[0.68, 0.52, 0.37],
                "camera":{{"pos":[0.0, 0.5, 2.0],"target":[0.0, 0.5, 0.0],"projection":"ortho","ortho_scale":1.4}},
                "vfx_particles":[{{
                    "kind":"mesh",
                    "model":"{}",
                    "pos":[0.0, 0.18, 0.0],
                    "dir":[0.0, -1.0, 0.0],
                    "speed":1.2,
                    "spread_deg":12,
                    "gravity":-9.8,
                    "count":8,
                    "scale_range":[0.14, 0.18],
                    "floor_mode":"splat",
                    "floor_y":0.0,
                    "splat_scale":[2.2, 0.15, 2.2],
                    "color":[[0.02,0.02,0.02],[0.02,0.02,0.02]],
                    "t0":0.0,
                    "life_s":0.6,
                    "seed":5
                }}],
                "output":"{}"
            }}"#,
            jstr(&pattern),
            jstr(&drop_glb),
            jstr(&out)
        )
    };

    run_json(&seq_job("cpu", 0, "hide", "f0_hide"));
    run_json(&seq_job("cpu", 1, "hide", "f1_hide"));
    run_json(&seq_job("cpu", 2, "hide", "f2_hide"));
    run_json(&seq_job("cpu", 2, "loop", "f2_loop"));

    let f0 = decode_png_rgb24(&tmp.path().join("f0_hide.png"));
    let f1 = decode_png_rgb24(&tmp.path().join("f1_hide.png"));
    let f2h = decode_png_rgb24(&tmp.path().join("f2_hide.png"));
    let f2l = decode_png_rgb24(&tmp.path().join("f2_loop.png"));
    assert!(
        mae_rgb(&f0, &f1) > 4.0,
        "mesh_sequence frame 0 vs 1 did not swap"
    );
    assert!(
        mae_rgb(&f1, &f2h) > 4.0,
        "mesh_sequence hide mode did not hide at frame 2"
    );
    assert!(
        mae_rgb(&f2l, &f2h) > 4.0,
        "mesh_sequence loop mode did not wrap to frame 0 at frame 2"
    );

    // Verify mesh particle splats darkened pixels around floor center (lower half of frame)
    let splat_dark = f2h[f2h.len() / 2..]
        .chunks_exact(3)
        .filter(|px| px[0] < 40 && px[1] < 40 && px[2] < 40)
        .count();
    assert!(
        splat_dark >= 20,
        "mesh particle splat should appear dark on floor (found {splat_dark} dark px)"
    );

    if has_gpu(tmp.path()) {
        run_json(&seq_job("gpu", 1, "hide", "gpu_f1_hide"));
        let gf1 = decode_png_rgb24(&tmp.path().join("gpu_f1_hide.png"));
        let mae = mae_rgb(&f1, &gf1);
        assert!(
            mae < 2.5,
            "Phase 2-B CPU/GPU parity diverged on mesh particle/sequence frame 1: MAE={mae:.3}"
        );
    }

    // Schema negative validation check: kind=mesh without model must fail validation cleanly
    let bad_job = format!(
        r#"{{"op":"shot","model":"{}","frame":0,"output":"{}","vfx_particles":[{{"kind":"mesh","pos":[0,1,0]}}]}}"#,
        jstr(&drop_glb),
        jstr(&tmp.path().join("bad.png"))
    );
    // with --json the error response is on stdout
    let (ok, out, _) = run_json_res(&bad_job);
    assert!(!ok, "mesh particle without model must be rejected");
    assert!(
        out.contains("model") || out.contains("mesh"),
        "unexpected validation error: {out}"
    );
}
