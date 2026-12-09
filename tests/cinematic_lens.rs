mod common;

use common::{TempDir, extract_str, json_quote, png::decode_png_rgb24, run_json};
use std::path::{Path, PathBuf};

fn build_hero_scene(dir: &Path) -> PathBuf {
    let glb = dir.join("hero_tower.glb");
    let forma = r#"
base = cyl(0.9, 0.2) | move(0, 0.1, 0) | mat("stone", color=(0.24, 0.25, 0.28), metallic=0.05, roughness=0.82)
tower = box(0.42, 1.4, 0.42) | bevel(sharp, 0.03) | move(0, 0.9, 0) | mat("steel", color=(0.76, 0.78, 0.82), metallic=0.88, roughness=0.22)
beacon = sphere(0.14) | move(0, 1.72, 0) | mat("ember", color=(1.0, 0.65, 0.25), metallic=0.1, roughness=0.2)
s = base | add(tower) | add(beacon)
"#;
    run_json(&format!(
        r#"{{"op":"forma","args":["eval","--strict","--out","{}","-"],"stdin":{}}}"#,
        glb.to_string_lossy().replace('\\', "\\\\"),
        json_quote(forma)
    ));
    glb
}

#[test]
fn cine_presets_and_lens_motion_blur_cut_reset() {
    let tmp = TempDir::new("cine_phase1");
    let model = build_hero_scene(tmp.path());
    let model_s = model.to_string_lossy().replace('\\', "\\\\");

    for preset in ["cine_golden_hour", "cine_anamorphic", "cine_storm"] {
        let out_p = tmp.path().join(format!("{preset}.png"));
        run_json(&format!(
            r#"{{
                "op":"shot",
                "model":"{model_s}",
                "look_preset":"{preset}",
                "frame":0,
                "width":192,
                "height":108,
                "output":"{}"
            }}"#,
            out_p.to_string_lossy().replace('\\', "\\\\")
        ));
        assert!(out_p.exists(), "preset {preset} did not produce PNG");
    }

    // Motion blur pan + hard step cut verification
    let seq_mb = tmp.path().join("seq_mb");
    let seq_no = tmp.path().join("seq_no");
    let make_pan_job = |out_dir: &Path, mb: &str| {
        format!(
            r#"{{
                "op":"shot",
                "model":"{model_s}",
                "format":"png_seq",
                "start_frame":0,
                "end_frame":3,
                "width":160,
                "height":96,
                "quality":"balanced",
                "tonemap_mode":"hable",
                "background":[24,36,54],
                "camera_keys":[
                    {{"frame":0,"yaw_deg":-35,"pitch_deg":8,"distance":3.2}},
                    {{"frame":2,"yaw_deg":25,"pitch_deg":8,"distance":3.2}},
                    {{"frame":3,"yaw_deg":125,"pitch_deg":18,"distance":3.5,"curve":"step"}}
                ],
                "lens":{mb},
                "output":"{}"
            }}"#,
            out_dir.to_string_lossy().replace('\\', "\\\\")
        )
    };

    run_json(&make_pan_job(
        &seq_mb,
        r#"{"motion_blur":{"shutter":1.5,"samples":16,"max_px":48}}"#,
    ));
    run_json(&make_pan_job(&seq_no, r#"{}"#));

    // Frame 0 has no previous frame -> identical with/without motion blur
    assert_eq!(
        decode_png_rgb24(&seq_mb.join("rgb_0000.png")),
        decode_png_rgb24(&seq_no.join("rgb_0000.png")),
        "frame 0 must not blur"
    );

    // Frame 1 is mid-pan -> motion blur must change pixels significantly
    let f1_mb = decode_png_rgb24(&seq_mb.join("rgb_0001.png"));
    let f1_no = decode_png_rgb24(&seq_no.join("rgb_0001.png"));
    let diff1: f64 = f1_mb
        .iter()
        .zip(&f1_no)
        .map(|(&a, &b)| (a as f64 - b as f64).abs())
        .sum::<f64>()
        / f1_mb.len() as f64;
    assert!(
        diff1 > 0.5,
        "pan frame 1 expected motion blur, diff={diff1}"
    );

    // Frame 3 is a 100-deg step cut -> camera cut detector resets prev_view -> identical
    assert_eq!(
        decode_png_rgb24(&seq_mb.join("rgb_0003.png")),
        decode_png_rgb24(&seq_no.join("rgb_0003.png")),
        "hard camera cut must reset motion blur"
    );
}

#[test]
fn cine_golden_hour_cpu_gpu_parity() {
    let tmp = TempDir::new("cine_parity");
    let model = build_hero_scene(tmp.path());
    let model_s = model.to_string_lossy().replace('\\', "\\\\");

    let probe_p = tmp.path().join("probe.png");
    let probe_out = run_json(&format!(
        r#"{{"op":"shot","model":"{model_s}","renderer":"auto","frame":0,"width":96,"height":96,"output":"{}"}}"#,
        probe_p.to_string_lossy().replace('\\', "\\\\")
    ));
    if extract_str(&probe_out, "renderer") != Some("gpu") {
        eprintln!("Skipping cine GPU parity test (no hardware OpenGL GPU active)");
        return;
    }

    let make_seq = |renderer: &str, dir: &Path| {
        run_json(&format!(
            r#"{{
                "op":"shot",
                "model":"{model_s}",
                "renderer":"{renderer}",
                "look_preset":"cine_golden_hour",
                "format":"png_seq",
                "start_frame":0,
                "end_frame":1,
                "width":256,
                "height":144,
                "grain":{{"strength":0.0,"size":1.0}},
                "camera_keys":[
                    {{"frame":0,"yaw_deg":-18,"pitch_deg":10,"distance":3.4}},
                    {{"frame":1,"yaw_deg":12,"pitch_deg":10,"distance":3.4}}
                ],
                "dof":{{"focus_distance":3.4,"aperture":1.4}},
                "material_overrides":[
                    {{"match":"*ember*","emissive":[6.0,3.2,0.8]}}
                ],
                "output":"{}"
            }}"#,
            dir.to_string_lossy().replace('\\', "\\\\")
        ));
    };

    let cpu_dir = tmp.path().join("cpu");
    let gpu_dir = tmp.path().join("gpu");
    make_seq("cpu", &cpu_dir);
    make_seq("gpu", &gpu_dir);

    let cpu_rgb = decode_png_rgb24(&cpu_dir.join("rgb_0001.png"));
    let gpu_rgb = decode_png_rgb24(&gpu_dir.join("rgb_0001.png"));
    assert_eq!(cpu_rgb.len(), gpu_rgb.len());
    let mae: f64 = cpu_rgb
        .iter()
        .zip(&gpu_rgb)
        .map(|(&a, &b)| (a as f64 - b as f64).abs())
        .sum::<f64>()
        / cpu_rgb.len() as f64;
    eprintln!("cine_golden_hour CPU vs GPU RGB MAE (frame 1): {mae:.2} / 255");
    assert!(
        mae < 18.0,
        "cine_golden_hour CPU vs GPU parity diverged: MAE = {mae:.2}"
    );
}
