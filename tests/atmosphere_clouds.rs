#![allow(clippy::chunks_exact_to_as_chunks)]
mod common;

#[test]
fn atmosphere_tracks_camera_and_reference_altitude() {
    let tmp = common::TempDir::new("atmosphere_altitude");
    let model = build_exterior_scene(tmp.path())
        .to_string_lossy()
        .replace('\\', "\\\\");
    let render = |world_y: i32, reference: i32| {
        let output = tmp.path().join(format!("sky_{world_y}_{reference}.png"));
        common::run_json(&format!(
            r#"{{"op":"shot","model":"{model}","renderer":"cpu","frame":0,"width":64,"height":64,"floor":false,"atmosphere":{{"altitude_m":{reference},"sun_elevation_deg":35,"clouds":false}},"camera":{{"pos":[0,{world_y},3],"target":[0,{},3],"up":[0,0,-1],"fov_deg":60}},"output":"{}"}}"#,
            world_y + 1,
            output.to_string_lossy().replace('\\', "\\\\")
        ));
        let pixels = common::png::decode_png_rgb24(&output);
        let i = (32 * 64 + 32) * 3;
        [pixels[i], pixels[i + 1], pixels[i + 2]]
    };
    let ground = render(0, 0);
    let high = render(12000, 0);
    let offset = render(0, 12000);
    let higher = render(30000, 0);
    let orbit = render(0, 2000000);
    assert!(ground[2] > ground[0] && high[2] > high[0] && higher[2] > higher[0]);
    assert!(
        ground[1] > high[1] && high[1] > higher[1],
        "{ground:?} {high:?} {higher:?}"
    );
    assert_eq!(high, offset);
    assert_eq!(orbit, [0, 0, 0]);
}

use common::{
    TempDir, extract_str,
    glb::{PbrMat, SceneGlbBuilder},
    png::decode_png_rgb24,
    run_json,
};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Instant,
};

fn has_gpu(dir: &Path, model_s: &str) -> bool {
    let probe_p = dir.join("gpu_probe.png");
    let out = run_json(&format!(
        r#"{{"op":"shot","model":"{model_s}","renderer":"auto","frame":0,"width":64,"height":64,"output":"{}"}}"#,
        probe_p.to_string_lossy().replace('\\', "\\\\")
    ));
    let ok = extract_str(&out, "renderer") == Some("gpu");
    if !ok {
        common::gpu_skip(format!("GPU probe fallback: {out}"));
    }
    ok
}

fn build_exterior_scene(dir: &Path) -> PathBuf {
    let glb = dir.join("exterior_rig.glb");
    let mut b = SceneGlbBuilder::new();
    b.add_box(
        [0.0, 0.1, 0.0],
        [1.8, 0.2, 1.8],
        &PbrMat::new("stone", [0.35, 0.36, 0.38], 0.0, 0.85),
    );
    b.add_box(
        [0.0, 1.0, 0.0],
        [0.6, 1.6, 0.6],
        &PbrMat::new("hull", [0.68, 0.72, 0.76], 0.88, 0.22),
    );
    fs::write(&glb, b.build()).unwrap();
    glb
}

#[test]
fn cine_epic_exterior_gpu_and_cpu_render_cleanly() {
    let tmp = TempDir::new("phase2_epic");
    let model = build_exterior_scene(tmp.path());
    let model_s = model.to_string_lossy().replace('\\', "\\\\");
    let gpu_ok = has_gpu(tmp.path(), &model_s);

    let renderers: &[&str] = if gpu_ok { &["cpu", "gpu"] } else { &["cpu"] };
    for r in renderers {
        let out_p = tmp.path().join(format!("epic_{r}.png"));
        let w = 160usize;
        let h = 96usize;
        run_json(&format!(
            r#"{{
                "op":"shot",
                "model":"{model_s}",
                "renderer":"{r}",
                "look_preset":"cine_epic_exterior",
                "floor":true,
                "frame":0,
                "width":{w},
                "height":{h},
                "camera_keys":[{{"frame":0,"yaw_deg":-28,"pitch_deg":6,"distance":5.0}}],
                "output":"{}"
            }}"#,
            out_p.to_string_lossy().replace('\\', "\\\\")
        ));
        let rgb = decode_png_rgb24(&out_p);
        assert_eq!(rgb.len(), w * h * 3);
        // Verify non-flat image with bright sky/lighting and non-black render
        let mut min_l = 255.0f64;
        let mut max_l = 0.0f64;
        let mut mean_l = 0.0f64;
        for px in rgb.chunks_exact(3) {
            let lum = 0.2126 * px[0] as f64 + 0.7152 * px[1] as f64 + 0.0722 * px[2] as f64;
            min_l = min_l.min(lum);
            max_l = max_l.max(lum);
            mean_l += lum;
        }
        mean_l /= (w * h) as f64;
        assert!(
            max_l - min_l > 40.0 && mean_l > 12.0,
            "{r} cine_epic_exterior produced flat/black frame: min={min_l}, max={max_l}, mean={mean_l}"
        );
    }
}

#[test]
fn volumetric_clouds_and_ground_shadows_respond_to_params() {
    let tmp = TempDir::new("phase2_clouds");
    let model = build_exterior_scene(tmp.path());
    let model_s = model.to_string_lossy().replace('\\', "\\\\");
    if !has_gpu(tmp.path(), &model_s) {
        common::gpu_skip("Skipping GPU volumetric cloud test (no hardware OpenGL GPU active)");
        return;
    }

    let w = 256usize;
    let h = 144usize;
    let render_atmo = |name: &str, clouds_json: &str| {
        let p = tmp.path().join(format!("{name}.png"));
        run_json(&format!(
            r#"{{
                "op":"shot",
                "model":"{model_s}",
                "renderer":"gpu",
                "quality":"balanced",
                "tonemap_mode":"hable",
                "floor":true,
                "floor_color":[0.45,0.45,0.45],
                "atmosphere":{{
                    "sun_elevation_deg":13.0,
                    "sun_azimuth_deg":-125.0,
                    "clouds":{clouds_json}
                }},
                "frame":0,
                "width":{w},
                "height":{h},
                "camera_keys":[{{"frame":0,"yaw_deg":-15,"pitch_deg":2,"distance":6.5,"target":[0,1.6,0]}}],
                "output":"{}"
            }}"#,
            p.to_string_lossy().replace('\\', "\\\\")
        ));
        decode_png_rgb24(&p)
    };

    let cloudy_sh = render_atmo(
        "cloudy_sh",
        r#"{"coverage":0.68,"erosion":0.35,"alto":0.35,"cirrus":0.25,"shadow_strength":0.85,"seed":3.0}"#,
    );
    let cloudy_no_sh = render_atmo(
        "cloudy_no_sh",
        r#"{"coverage":0.68,"erosion":0.35,"alto":0.35,"cirrus":0.25,"shadow_strength":0.0,"seed":3.0}"#,
    );
    let clear = render_atmo("clear", "false");

    // Top 30% band (sky) should differ substantially between cloudy and clear sky
    let top_bytes = (h * 30 / 100) * w * 3;
    let sky_diff: f64 = cloudy_sh[..top_bytes]
        .iter()
        .zip(&clear[..top_bytes])
        .map(|(&a, &b)| (a as f64 - b as f64).abs())
        .sum::<f64>()
        / top_bytes as f64;
    assert!(
        sky_diff > 3.0,
        "volumetric clouds should visibly alter upper sky (sky_diff={sky_diff})"
    );

    // Bottom 25% band (ground/plinth) should darken/differ when cloud shadow_strength=0.85 vs 0.0
    let bot_start = (h * 75 / 100) * w * 3;
    let shadow_diff: f64 = cloudy_sh[bot_start..]
        .iter()
        .zip(&cloudy_no_sh[bot_start..])
        .map(|(&a, &b)| (a as f64 - b as f64).abs())
        .sum::<f64>()
        / (cloudy_sh.len() - bot_start) as f64;
    assert!(
        shadow_diff > 0.3,
        "cloud shadow_strength should modulate ground brightness (shadow_diff={shadow_diff})"
    );
}

#[test]
fn hero_metal_glint_cap_suppresses_blowout() {
    let tmp = TempDir::new("phase2_metal");
    let glb = tmp.path().join("metal_sphere.glb");
    let mut b = SceneGlbBuilder::new();
    b.add_sphere(
        [0.0, 0.0, 0.0],
        0.95,
        24,
        36,
        &PbrMat::new("chrome", [0.82, 0.84, 0.88], 0.95, 0.06),
    );
    fs::write(&glb, b.build()).unwrap();
    let model_s = glb.to_string_lossy().replace('\\', "\\\\");
    let gpu_ok = has_gpu(tmp.path(), &model_s);

    let mut renderers = vec!["cpu"];
    if gpu_ok {
        renderers.push("gpu");
    }

    for r in renderers {
        let render_mat = |name: &str, ov: &str| {
            let p = tmp.path().join(format!("{name}_{r}.png"));
            run_json(&format!(
                r#"{{
                    "op":"shot",
                    "model":"{model_s}",
                    "renderer":"{r}",
                    "quality":"balanced",
                    "tonemap":false,
                    "floor":false,
                    "background":[12,14,18],
                    "light_keys":[{{"frame":0,"key_dir":[0.0,0.45,0.89],"key_intensity":14.0}}],
                    "material_overrides":[{ov}],
                    "frame":0,
                    "width":128,
                    "height":128,
                    "camera_keys":[{{"frame":0,"yaw_deg":0,"pitch_deg":12,"distance":2.8}}],
                    "output":"{}"
                }}"#,
                p.to_string_lossy().replace('\\', "\\\\")
            ));
            decode_png_rgb24(&p)
        };

        let uncapped = render_mat(
            "uncapped",
            r#"{"match":"*","shader":"weathered_metal","metallic":0.92,"roughness":0.08,"wear":0.25,"glint_cap":0.0}"#,
        );
        let capped = render_mat(
            "capped",
            r#"{"match":"*","preset":"hero_metal","metallic":0.92,"roughness":0.08,"wear":0.25,"glint_cap":1.8}"#,
        );

        let clipped_px = |buf: &[u8]| -> usize {
            buf.chunks_exact(3)
                .filter(|px| px[0] >= 250 && px[1] >= 250 && px[2] >= 250)
                .count()
        };
        let uncapped_clip = clipped_px(&uncapped);
        let capped_clip = clipped_px(&capped);
        let capped_peak = capped.iter().copied().max().unwrap_or(0);
        assert!(
            capped_peak > 80,
            "{r} hero_metal should retain bright sheen (peak={capped_peak})"
        );
        assert!(
            capped_clip <= uncapped_clip && uncapped != capped,
            "{r} glint_cap=1.8 should tame specular blowout: uncapped_clip={uncapped_clip}, capped_clip={capped_clip}"
        );
    }
}

#[test]
fn gpu_volumetric_sky_24f_timing_fast() {
    let tmp = TempDir::new("phase2_bench");
    let model = build_exterior_scene(tmp.path());
    let model_s = model.to_string_lossy().replace('\\', "\\\\");
    if !has_gpu(tmp.path(), &model_s) {
        common::gpu_skip(
            "Skipping GPU volumetric sky 24f benchmark (no hardware OpenGL GPU active)",
        );
        return;
    }

    let mp4 = tmp.path().join("epic_24f.mp4");
    let t0 = Instant::now();
    let out = run_json(&format!(
        r#"{{
            "op":"shot",
            "model":"{model_s}",
            "renderer":"gpu",
            "look_preset":"cine_epic_exterior",
            "format":"mp4",
            "start_frame":0,
            "end_frame":23,
            "width":640,
            "height":360,
            "camera_keys":[
                {{"frame":0,"yaw_deg":-30,"pitch_deg":8,"distance":5.0}},
                {{"frame":23,"yaw_deg":25,"pitch_deg":10,"distance":4.6}}
            ],
            "output":"{}"
        }}"#,
        mp4.to_string_lossy().replace('\\', "\\\\")
    ));
    let dt = t0.elapsed().as_secs_f64();
    eprintln!("Phase 2 GPU cine_epic_exterior 640x360x24f elapsed: {dt:.3}s");
    assert_eq!(
        extract_str(&out, "renderer"),
        Some("gpu"),
        "expected hardware gpu renderer, got: {out}"
    );
    assert!(mp4.exists(), "24f mp4 was not created");
    let mp4_bytes = fs::metadata(&mp4).unwrap().len();
    assert!(
        mp4_bytes > 2048,
        "24f mp4 unexpectedly small ({mp4_bytes} bytes)"
    );
    assert!(
        dt < 30.0,
        "24f volumetric sky GPU render took too long ({dt:.3}s >= 30.0s)"
    );
}

#[test]
fn cpu_cloud_layers_respond_like_gpu() {
    let tmp = TempDir::new("cpu_cloud_layers");
    let model = build_exterior_scene(tmp.path());
    let model_s = model.to_string_lossy().replace('\\', "\\\\");
    let gpu = has_gpu(tmp.path(), &model_s);
    for param in ["erosion", "alto", "cirrus"] {
        let render = |renderer: &str, value: u8| {
            let output = tmp.path().join(format!("{param}_{renderer}_{value}.png"));
            let mut fields = vec![
                "\"coverage\":0.599".to_string(),
                "\"storm\":0.189".to_string(),
                "\"seed\":1.911".to_string(),
            ];
            for (name, default) in [("erosion", 0.667), ("alto", 0.929), ("cirrus", 0.827)] {
                fields.push(format!(
                    "\"{name}\":{}",
                    if name == param { value as f64 } else { default }
                ));
            }
            run_json(&format!(
                r#"{{"op":"shot","model":"{model_s}","renderer":"{renderer}","quality":"balanced","tonemap_mode":"hable","floor":false,"frame":0,"width":320,"height":180,"atmosphere":{{"sun_elevation_deg":45.03,"sun_azimuth_deg":140.6,"clouds":{{{}}}}},"camera":{{"pos":[0,10,0],"target":[0,12.975415,-9.547089],"fov_deg":50}},"output":"{}"}}"#,
                fields.join(","),
                output.to_string_lossy().replace('\\', "\\\\")
            ));
            decode_png_rgb24(&output)
        };
        let delta = |a: &[u8], b: &[u8]| -> f64 {
            a[..320 * 72 * 3]
                .chunks_exact(3)
                .zip(b[..320 * 72 * 3].chunks_exact(3))
                .map(|(x, y)| {
                    0.2126 * (y[0] as f64 - x[0] as f64)
                        + 0.7152 * (y[1] as f64 - x[1] as f64)
                        + 0.0722 * (y[2] as f64 - x[2] as f64)
                })
                .sum()
        };
        let (cpu0, cpu1) = (render("cpu", 0), render("cpu", 1));
        assert_ne!(cpu0, cpu1, "CPU ignored {param}");
        if gpu {
            let (gpu0, gpu1) = (render("gpu", 0), render("gpu", 1));
            assert!(
                delta(&cpu0, &cpu1) * delta(&gpu0, &gpu1) > 0.0,
                "CPU and GPU respond in opposite directions to {param}"
            );
        }
    }
}

#[test]
fn cloud_decks_remain_below_a_high_observer() {
    let tmp = TempDir::new("high_observer_clouds");
    let model = build_exterior_scene(tmp.path())
        .to_string_lossy()
        .replace('\\', "\\\\");
    let render = |up: bool, clouds: bool| {
        let out = tmp.path().join(format!("{up}_{clouds}.png"));
        let cloud = if clouds {
            r#"{"coverage":1,"erosion":0,"alto":1,"cirrus":1,"storm":1,"seed":23}"#
        } else {
            "false"
        };
        run_json(&format!(
            r#"{{"op":"shot","model":"{model}","renderer":"cpu","frame":0,"width":96,"height":64,"floor":false,"atmosphere":{{"altitude_m":12000,"sun_elevation_deg":45,"clouds":{cloud}}},"camera":{{"pos":[0,0,3],"target":[0,{},3],"up":[0,0,-1],"fov_deg":60}},"output":"{}"}}"#,
            if up { 1 } else { -1 },
            out.to_string_lossy().replace('\\', "\\\\")
        ));
        decode_png_rgb24(&out)
    };
    assert_eq!(render(true, false), render(true, true));
    assert_ne!(render(false, false), render(false, true));
}

#[test]
fn mesh_haze_uses_the_same_absolute_altitude_as_the_camera() {
    let tmp = TempDir::new("mesh_haze_altitude");
    let render = |world_y: i32, reference: i32| {
        let model = tmp.path().join(format!("mesh_{world_y}_{reference}.glb"));
        let mut b = SceneGlbBuilder::new();
        b.add_box(
            [0.0, world_y as f32, -300.0],
            [180.0, 180.0, 1.0],
            &PbrMat::new("grey", [0.4, 0.4, 0.4], 0.0, 0.8),
        );
        fs::write(&model, b.build()).unwrap();
        let out = tmp.path().join(format!("mesh_{world_y}_{reference}.png"));
        run_json(&format!(
            r#"{{"op":"shot","model":"{}","renderer":"cpu","frame":0,"width":64,"height":64,"floor":false,"atmosphere":{{"altitude_m":{reference},"sun_elevation_deg":35,"haze_density":0.01,"height_fog_density":0,"volumetric_scatter":0,"clouds":false}},"camera":{{"pos":[0,{world_y},0],"target":[0,{world_y},-300],"fov_deg":45}},"output":"{}"}}"#,
            model.to_string_lossy().replace('\\', "\\\\"),
            out.to_string_lossy().replace('\\', "\\\\")
        ));
        decode_png_rgb24(&out)
    };
    let a = render(0, 12000);
    let b = render(12000, 0);
    assert!(
        common::mae_rgb(&a, &b) < 1.0,
        "same physical altitude must render the same haze"
    );
}

#[test]
fn moving_gpu_sky_matches_fresh_render_at_seam_and_pole() {
    let tmp = TempDir::new("sky_region_views");
    let model = build_exterior_scene(tmp.path());
    let model_s = model.to_string_lossy().replace('\\', "\\\\");
    if !has_gpu(tmp.path(), &model_s) {
        eprintln!("GPU unavailable; sky region comparison requires hardware");
        return;
    }
    for (name, y, target, up, fov) in [
        ("seam", 3000, [0.01, 3000.0, -1.0], [0.0, 1.0, 0.0], 68),
        ("pole", 3000, [0.01, 3001.0, -0.01], [0.0, 0.0, -1.0], 68),
        ("below", 200, [0.1, 199.6, -1.0], [0.0, 1.0, 0.0], 80),
        ("wide", 3000, [0.4, 3000.1, -1.0], [0.0, 1.0, 0.0], 140),
    ] {
        let dir = tmp.path().join(format!("seq_{name}"));
        let fresh = tmp.path().join(format!("fresh_{name}.png"));
        let [tx, ty, tz] = target;
        let [ux, uy, uz] = up;
        let camera = format!(
            r#""pos":[0,{y},0],"target":[{tx},{ty},{tz}],"up":[{ux},{uy},{uz}],"fov_deg":{fov}"#
        );
        run_json(&format!(
            r#"{{"op":"shot","model":"{model_s}","renderer":"gpu","format":"png_seq","start_frame":0,"end_frame":1,"width":96,"height":64,"floor":false,"atmosphere":{{"sun_elevation_deg":37,"sun_azimuth_deg":-161,"clouds":false}},"camera":{{{camera}}},"camera_keys":[{{"frame":0,"pos":[0,0,0],"target":[1,0,0]}},{{"frame":1,{camera}}}],"output":"{}"}}"#,
            dir.to_string_lossy().replace('\\', "\\\\")
        ));
        run_json(&format!(
            r#"{{"op":"shot","model":"{model_s}","renderer":"gpu","frame":0,"width":96,"height":64,"floor":false,"atmosphere":{{"sun_elevation_deg":37,"sun_azimuth_deg":-161,"clouds":false}},"camera":{{{camera}}},"output":"{}"}}"#,
            fresh.to_string_lossy().replace('\\', "\\\\")
        ));
        let actual = decode_png_rgb24(&dir.join("rgb_0001.png"));
        let expected = decode_png_rgb24(&fresh);
        let max = actual
            .iter()
            .zip(&expected)
            .map(|(&a, &b)| a.abs_diff(b))
            .max()
            .unwrap();
        assert!(
            max <= 2,
            "{name}: moving sky differs from a fresh render by {max} RGB levels"
        );
    }
}

#[test]
fn gpu_cloud_reflections_stop_with_the_world_clock() {
    let tmp = TempDir::new("cloud_reflection_clock");
    let model = tmp.path().join("chrome.glb");
    let mut b = SceneGlbBuilder::new();
    b.add_sphere(
        [0.0, 0.0, 0.0],
        0.95,
        24,
        36,
        &PbrMat::new("chrome", [0.9, 0.9, 0.9], 1.0, 0.05),
    );
    fs::write(&model, b.build()).unwrap();
    let model_s = model.to_string_lossy().replace('\\', "\\\\");
    if !has_gpu(tmp.path(), &model_s) {
        eprintln!("GPU unavailable; cloud reflection clock requires hardware");
        return;
    }
    // The sphere fills the view, so only its reflections can show the clouds.
    let render = |name: &str, speed: u32, clock: &str| {
        let out = tmp.path().join(format!("{name}_{speed}.png"));
        run_json(&format!(
            r#"{{"op":"shot","model":"{model_s}","renderer":"gpu","frame":96,"fps":24,"width":64,"height":64,"pbr":true,"shadows":false,"floor":false,"atmosphere":{{"sun_elevation_deg":35,"clouds":{{"coverage":0.6,"shadow_strength":0,"speed":{speed}}}}},"camera":{{"pos":[0,0.6,1.1],"target":[0,0,0],"fov_deg":40}}{clock},"output":"{}"}}"#,
            out.to_string_lossy().replace('\\', "\\\\")
        ));
        decode_png_rgb24(&out)
    };
    let frozen = r#","time_scale_keys":[{"t":0,"scale":0,"curve":"hold"},{"t":10,"scale":1}]"#;
    assert_ne!(
        render("running", 0, ""),
        render("running", 40, ""),
        "the sphere must mirror moving clouds"
    );
    assert_eq!(
        render("frozen", 0, frozen),
        render("frozen", 40, frozen),
        "mirrored clouds moved while the world clock was stopped"
    );
}

#[test]
fn overhead_sun_haze_matches_cpu_and_gpu() {
    let tmp = TempDir::new("overhead_sun_haze");
    let mut bin = Vec::new();
    let (v, vl) = common::glb::push_f32(
        &mut bin,
        &[
            -7000.0, 0.0, -7000.0, 7000.0, 0.0, -7000.0, 7000.0, 0.0, 7000.0, -7000.0, 0.0, 7000.0,
        ],
    );
    let (i, il) = common::glb::push_u16(&mut bin, &[0, 1, 2, 0, 2, 3]);
    let gltf = format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],"nodes":[{{"mesh":0}}],"meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}},"indices":1,"material":0}}]}}],"materials":[{{"doubleSided":true,"pbrMetallicRoughness":{{"baseColorFactor":[0,0,0,1],"metallicFactor":0,"roughnessFactor":1}},"emissiveFactor":[0.08,0.08,0.08]}}],"buffers":[{{"byteLength":{}}}],"bufferViews":[{{"buffer":0,"byteOffset":{v},"byteLength":{vl}}},{{"buffer":0,"byteOffset":{i},"byteLength":{il}}}],"accessors":[{{"bufferView":0,"componentType":5126,"count":4,"type":"VEC3","min":[-7000,0,-7000],"max":[7000,0,7000]}},{{"bufferView":1,"componentType":5123,"count":6,"type":"SCALAR"}}]}}"#,
        bin.len()
    );
    let model = tmp.path().join("ground.glb");
    fs::write(&model, common::glb::build_glb(&gltf, &bin)).unwrap();
    let model_s = model.to_string_lossy().replace('\\', "\\\\");
    if !has_gpu(tmp.path(), &model_s) {
        eprintln!("GPU unavailable; overhead sun comparison requires hardware");
        return;
    }
    for (name, target, up) in [
        ("ground", "[0,0,0]", "[0,0,-1]"),
        ("sky", "[0,12000,-1]", "[0,1,0]"),
    ] {
        let render = |renderer: &str| {
            let out = tmp.path().join(format!("{name}_{renderer}.png"));
            run_json(&format!(
                r#"{{"op":"shot","model":"{model_s}","renderer":"{renderer}","frame":0,"width":64,"height":64,"floor":false,"tonemap":false,"background":[0,0,0],"atmosphere":{{"sun_elevation_deg":90,"sun_azimuth_deg":0,"haze_density":0.0001,"height_fog_density":0,"volumetric_scatter":0,"clouds":false}},"camera":{{"pos":[0,12000,0],"target":{target},"up":{up},"fov_deg":45}},"output":"{}"}}"#,
                out.to_string_lossy().replace('\\', "\\\\")
            ));
            decode_png_rgb24(&out)
        };
        let cpu = render("cpu");
        let gpu = render("gpu");
        if name == "ground" {
            let i = (32 * 64 + 32) * 3;
            assert!(
                cpu[i..i + 3]
                    .iter()
                    .zip(&gpu[i..i + 3])
                    .all(|(&a, &b)| a.abs_diff(b) <= 3),
                "ground center CPU {:?}, GPU {:?}",
                &cpu[i..i + 3],
                &gpu[i..i + 3]
            );
        } else {
            assert!(
                common::mae_rgb(&cpu[..64 * 16 * 3], &gpu[..64 * 16 * 3]) < 1.0,
                "sky differs under an overhead sun"
            );
        }
    }
}
