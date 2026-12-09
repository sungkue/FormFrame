mod common;

use common::{TempDir, extract_str, json_quote, png::decode_png_rgb24, run_json};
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
        eprintln!("GPU probe fallback: {out}");
    }
    ok
}

fn build_exterior_scene(dir: &Path) -> PathBuf {
    let glb = dir.join("exterior_rig.glb");
    let forma = r#"
plinth = box(1.8, 0.2, 1.8) | move(0, 0.1, 0) | mat("stone", color=(0.35, 0.36, 0.38), metallic=0.0, roughness=0.85)
monolith = box(0.6, 1.6, 0.6) | bevel(sharp, 0.04) | move(0, 1.0, 0) | mat("hull", color=(0.68, 0.72, 0.76), metallic=0.88, roughness=0.22)
s = plinth | add(monolith)
"#;
    run_json(&format!(
        r#"{{"op":"forma","args":["eval","--strict","--out","{}","-"],"stdin":{}}}"#,
        glb.to_string_lossy().replace('\\', "\\\\"),
        json_quote(forma)
    ));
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
        eprintln!("Skipping GPU volumetric cloud test (no hardware OpenGL GPU active)");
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
    let forma = r#"
s = sphere(0.95) | mat("chrome", color=(0.82, 0.84, 0.88), metallic=0.95, roughness=0.06)
"#;
    run_json(&format!(
        r#"{{"op":"forma","args":["eval","--strict","--out","{}","-"],"stdin":{}}}"#,
        glb.to_string_lossy().replace('\\', "\\\\"),
        json_quote(forma)
    ));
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
        eprintln!("Skipping GPU volumetric sky 24f benchmark (no hardware OpenGL GPU active)");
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
