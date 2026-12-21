mod common;

use common::{
    TempDir, extract_str,
    glb::{PbrMat, SceneGlbBuilder},
    png::decode_png_rgb24,
    run_json,
};
use std::{
    fs,
    path::{Path, PathBuf},
};

fn build_hero_scene(dir: &Path) -> PathBuf {
    let glb = dir.join("hero_tower.glb");
    let mut b = SceneGlbBuilder::new();
    b.add_cylinder(
        [0.0, 0.1, 0.0],
        0.9,
        0.2,
        24,
        &PbrMat::new("stone", [0.24, 0.25, 0.28], 0.05, 0.82),
    );
    b.add_box(
        [0.0, 0.9, 0.0],
        [0.42, 1.4, 0.42],
        &PbrMat::new("steel", [0.76, 0.78, 0.82], 0.88, 0.22),
    );
    b.add_sphere(
        [0.0, 1.72, 0.0],
        0.14,
        12,
        18,
        &PbrMat::new("ember", [1.0, 0.65, 0.25], 0.1, 0.2),
    );
    fs::write(&glb, b.build()).unwrap();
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
    let make_pan_job = |out_dir: &Path, mb: &str, start: usize| {
        format!(
            r#"{{
                "op":"shot",
                "model":"{model_s}",
                "format":"png_seq",
                "start_frame":{start},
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

    let blur = r#"{"motion_blur":{"shutter":1.5,"samples":16,"max_px":48}}"#;
    run_json(&make_pan_job(&seq_mb, blur, 0));
    run_json(&make_pan_job(&seq_no, r#"{}"#, 0));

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
    for start in [1, 3] {
        let slice = tmp.path().join(format!("from_{start}"));
        let result = run_json(&make_pan_job(&slice, blur, start));
        assert!(result.contains("motion_blur_cut_frames"));
        assert!(!slice.join(format!("rgb_{:04}.png", start - 1)).exists());
        for f in start..=3 {
            let name = format!("rgb_{f:04}.png");
            assert_eq!(
                decode_png_rgb24(&slice.join(&name)),
                decode_png_rgb24(&seq_mb.join(&name)),
                "motion blur at frame {f} differs when starting at {start}"
            );
        }
    }
    // The camera has no direction before the requested interval.
    let single = tmp.path().join("valid_frame.png");
    run_json(&format!(
        r#"{{"op":"shot","model":"{model_s}","frame":1,"width":80,"height":64,
             "camera_keys":[{{"frame":0,"pos":[0,0,0],"target":[0,0,0]}},{{"frame":1,"pos":[0,1,4]}}],
             "lens":{blur},"output":"{}"}}"#,
        single.to_string_lossy().replace('\\', "\\\\")
    ));
    assert!(single.exists());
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
        common::gpu_skip("Skipping cine GPU parity test (no hardware OpenGL GPU active)");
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

fn gpu_available(dir: &Path, model_s: &str) -> bool {
    let probe_p = dir.join("gpu_probe.png");
    let probe_out = run_json(&format!(
        r#"{{"op":"shot","model":"{model_s}","renderer":"auto","frame":0,"width":64,"height":64,"output":"{}"}}"#,
        probe_p.to_string_lossy().replace('\\', "\\\\")
    ));
    let gpu = extract_str(&probe_out, "renderer") == Some("gpu");
    if !gpu {
        common::gpu_skip("GPU probe rendered on the CPU");
    }
    gpu
}

fn rgb_mae(a: &[u8], b: &[u8]) -> f64 {
    assert_eq!(a.len(), b.len());
    a.iter()
        .zip(b)
        .map(|(&x, &y)| (x as f64 - y as f64).abs())
        .sum::<f64>()
        / a.len() as f64
}

#[test]
fn default_lights_false_suppresses_implicit_rig_and_matches_cpu_gpu() {
    let tmp = TempDir::new("cine_default_lights");
    let model = build_hero_scene(tmp.path());
    let model_s = model.to_string_lossy().replace('\\', "\\\\");
    let has_gpu = gpu_available(tmp.path(), &model_s);

    let render_case = |name: &str, renderer: &str, extra: &str| -> Vec<u8> {
        let out_p = tmp.path().join(format!("{name}_{renderer}.png"));
        run_json(&format!(
            r#"{{
                "op":"shot",
                "model":"{model_s}",
                "renderer":"{renderer}",
                "frame":0,
                "width":160,
                "height":112,
                "background":[0,0,0],
                "camera":{{"pos":[0.0,1.0,3.2],"target":[0.0,0.85,0.0],"fov_deg":45}},
                {extra}
                "output":"{}"
            }}"#,
            out_p.to_string_lossy().replace('\\', "\\\\")
        ));
        decode_png_rgb24(&out_p)
    };

    let renderers: &[&str] = if has_gpu { &["cpu", "gpu"] } else { &["cpu"] };
    let mut point_lit_outputs: Vec<Vec<u8>> = Vec::new();

    for &r in renderers {
        let dark = render_case("dark", r, r#""default_lights":false,"#);
        let max_px = dark.iter().copied().max().unwrap_or(0);
        assert!(
            max_px <= 1,
            "{r}: default_lights:false without user lights must be pitch-black, max_pixel={max_px}"
        );

        let default_on = render_case("default_on", r, r#""default_lights":true,"#);
        let mean_on = default_on.iter().map(|&v| v as f64).sum::<f64>() / default_on.len() as f64;
        assert!(
            mean_on > 15.0,
            "{r}: default_lights:true expected clearly lit scene, mean_pixel={mean_on:.2}"
        );

        let point_only = render_case(
            "point_only",
            r,
            r#""default_lights":false,"point_lights":[{"id":"torch","pos":[1.1,1.35,1.5],"color":[1.0,0.82,0.58],"intensity":3.8,"range":5.5}],"#,
        );
        let max_lit = point_only.iter().copied().max().unwrap_or(0);
        let mean_lit = point_only.iter().map(|&v| v as f64).sum::<f64>() / point_only.len() as f64;
        assert!(
            max_lit > 80 && mean_lit > 3.0,
            "{r}: user point_lights under default_lights:false should illuminate scene (max={max_lit}, mean={mean_lit:.2})"
        );
        point_lit_outputs.push(point_only);
    }

    if point_lit_outputs.len() == 2 {
        let mae = rgb_mae(&point_lit_outputs[0], &point_lit_outputs[1]);
        eprintln!("default_lights:false + point_light CPU vs GPU MAE: {mae:.2} / 255");
        assert!(
            mae < 8.0,
            "default_lights:false + point_light CPU vs GPU parity diverged: MAE={mae:.2}"
        );
    }
}

#[test]
fn actor_velocity_motion_blur_stationary_camera_and_cpu_gpu_parity() {
    let tmp = TempDir::new("cine_actor_mb");
    let model = build_hero_scene(tmp.path());
    let model_s = model.to_string_lossy().replace('\\', "\\\\");
    let has_gpu = gpu_available(tmp.path(), &model_s);

    let render_seq = |name: &str, renderer: &str, lens: &str| -> PathBuf {
        let out_dir = tmp.path().join(format!("{name}_{renderer}"));
        run_json(&format!(
            r#"{{
                "op":"shot",
                "model":"{model_s}",
                "renderer":"{renderer}",
                "format":"png_seq",
                "fps":10,
                "start_frame":0,
                "end_frame":2,
                "width":192,
                "height":112,
                "quality":"balanced",
                "tonemap_mode":"hable",
                "floor":false,
                "background":[18,24,36],
                "camera":{{"pos":[0.0,0.9,3.6],"target":[0.0,0.9,0.0],"fov_deg":46}},
                "beats":[
                    {{"t0":0.0,"t1":0.3,"clip":"@rest","from":[-1.2,0.0,0.0,0.0],"to":[1.2,0.0,0.0,0.0]}}
                ],
                "lens":{lens},
                "output":"{}"
            }}"#,
            out_dir.to_string_lossy().replace('\\', "\\\\")
        ));
        out_dir
    };

    let cpu_no = render_seq("no_mb", "cpu", r#"{}"#);
    let cpu_cam_only = render_seq(
        "cam_only",
        "cpu",
        r#"{"motion_blur":{"shutter":1.5,"samples":16,"max_px":48}}"#,
    );
    let cpu_actor = render_seq(
        "actor_vel",
        "cpu",
        r#"{"motion_blur":{"shutter":1.5,"samples":16,"max_px":48,"actor_velocity":true}}"#,
    );

    let f2_no = decode_png_rgb24(&cpu_no.join("rgb_0002.png"));
    let f2_cam = decode_png_rgb24(&cpu_cam_only.join("rgb_0002.png"));
    assert_eq!(
        f2_cam, f2_no,
        "camera-only motion_blur default (actor_scale=0) must leave stationary-camera frames unchanged"
    );

    // Frame 0 has no previous frame even with actor_velocity: true
    assert_eq!(
        decode_png_rgb24(&cpu_actor.join("rgb_0000.png")),
        decode_png_rgb24(&cpu_no.join("rgb_0000.png")),
        "frame 0 must not blur with actor_velocity:true"
    );

    let f2_actor_cpu = decode_png_rgb24(&cpu_actor.join("rgb_0002.png"));
    let diff_cpu = rgb_mae(&f2_actor_cpu, &f2_no);
    assert!(
        diff_cpu > 1.0,
        "CPU actor_velocity:true expected pronounced motion blur on fast-moving actor, MAE={diff_cpu:.3}"
    );

    // Single-frame render ("frame": 2) still blurs the moving actor.
    let single_p = tmp.path().join("single_f2_cpu.png");
    run_json(&format!(
        r#"{{
            "op":"shot",
            "model":"{model_s}",
            "renderer":"cpu",
            "fps":10,
            "frame":2,
            "width":192,
            "height":112,
            "quality":"balanced",
            "tonemap_mode":"hable",
            "floor":false,
            "background":[18,24,36],
            "camera":{{"pos":[0.0,0.9,3.6],"target":[0.0,0.9,0.0],"fov_deg":46}},
            "beats":[
                {{"t0":0.0,"t1":0.3,"clip":"@rest","from":[-1.2,0.0,0.0,0.0],"to":[1.2,0.0,0.0,0.0]}}
            ],
            "lens":{{"motion_blur":{{"shutter":1.5,"samples":16,"max_px":48,"actor_scale":1.0}}}},
            "output":"{}"
        }}"#,
        single_p.to_string_lossy().replace('\\', "\\\\")
    ));
    assert_eq!(
        decode_png_rgb24(&single_p),
        f2_actor_cpu,
        "single-frame actor motion blur must match sequence frame 2"
    );

    if has_gpu {
        let gpu_no = render_seq("no_mb", "gpu", r#"{}"#);
        let gpu_actor = render_seq(
            "actor_vel",
            "gpu",
            r#"{"motion_blur":{"shutter":1.5,"samples":16,"max_px":48,"actor_velocity":true}}"#,
        );
        let f2_no_gpu = decode_png_rgb24(&gpu_no.join("rgb_0002.png"));
        let f2_actor_gpu = decode_png_rgb24(&gpu_actor.join("rgb_0002.png"));
        let diff_gpu = rgb_mae(&f2_actor_gpu, &f2_no_gpu);
        assert!(
            diff_gpu > 1.0,
            "GPU actor_velocity:true expected pronounced motion blur on fast-moving actor, MAE={diff_gpu:.3}"
        );
        let parity_mae = rgb_mae(&f2_actor_cpu, &f2_actor_gpu);
        eprintln!("actor_velocity motion_blur CPU vs GPU MAE (frame 2): {parity_mae:.2} / 255");
        assert!(
            parity_mae < 8.0,
            "actor_velocity motion_blur CPU vs GPU parity diverged: MAE={parity_mae:.2}"
        );
    }
}

#[test]
fn radial_blur_preserves_inner_radius_and_matches_cpu_gpu() {
    let tmp = TempDir::new("cine_radial_blur");
    let glb = tmp.path().join("radial_targets.glb");
    let mut b = SceneGlbBuilder::new();
    // High-contrast center target inside inner_radius = 0.15
    b.add_box(
        [0.0, 0.8, 0.0],
        [0.20, 0.20, 0.20],
        &PbrMat::new("center_box", [0.95, 0.90, 0.30], 0.05, 0.35),
    );
    // Outer targets well outside inner_radius = 0.15
    for (i, pos) in [
        [-1.15, 1.42, 0.0],
        [1.15, 1.42, 0.0],
        [-1.15, 0.18, 0.0],
        [1.15, 0.18, 0.0],
        [-1.45, 0.80, 0.0],
        [1.45, 0.80, 0.0],
    ]
    .into_iter()
    .enumerate()
    {
        b.add_box(
            pos,
            [0.36, 0.36, 0.36],
            &PbrMat::new(&format!("outer_{i}"), [0.92, 0.35, 0.22], 0.08, 0.4),
        );
    }
    fs::write(&glb, b.build()).unwrap();
    let model_s = glb.to_string_lossy().replace('\\', "\\\\");
    let has_gpu = gpu_available(tmp.path(), &model_s);

    let (w, h) = (192usize, 128usize);
    let render_rb = |name: &str, renderer: &str, lens: &str| -> Vec<u8> {
        let out_p = tmp.path().join(format!("{name}_{renderer}.png"));
        run_json(&format!(
            r#"{{
                "op":"shot",
                "model":"{model_s}",
                "renderer":"{renderer}",
                "frame":0,
                "width":{w},
                "height":{h},
                "quality":"balanced",
                "tonemap_mode":"hable",
                "floor":false,
                "background":[12,16,26],
                "camera":{{"pos":[0.0,0.8,3.4],"target":[0.0,0.8,0.0],"fov_deg":48}},
                "lens":{lens},
                "output":"{}"
            }}"#,
            out_p.to_string_lossy().replace('\\', "\\\\")
        ));
        decode_png_rgb24(&out_p)
    };

    let region_stats = |base: &[u8], blurred: &[u8]| -> (u8, f64) {
        let aspect = w as f64 / h as f64;
        let mut max_inner_diff = 0u8;
        let mut outer_sum = 0.0f64;
        let mut outer_cnt = 0usize;
        for y in 0..h {
            let v = (y as f64 + 0.5) / h as f64;
            let dv = 0.5 - v;
            for x in 0..w {
                let u = (x as f64 + 0.5) / w as f64;
                let du = (0.5 - u) * aspect;
                let dist = (du * du + dv * dv).sqrt();
                let idx = (y * w + x) * 3;
                for c in 0..3 {
                    let d = base[idx + c].abs_diff(blurred[idx + c]);
                    if dist <= 0.145 {
                        max_inner_diff = max_inner_diff.max(d);
                    } else if dist >= 0.25 {
                        outer_sum += d as f64;
                        outer_cnt += 1;
                    }
                }
            }
        }
        (max_inner_diff, outer_sum / outer_cnt.max(1) as f64)
    };

    let rb_json =
        r#"{"radial_blur":{"strength":0.35,"center":[0.5,0.5],"inner_radius":0.15,"samples":16}}"#;
    let cpu_base = render_rb("base", "cpu", r#"{}"#);
    let cpu_rb = render_rb("rb", "cpu", rb_json);
    let (cpu_inner_max, cpu_outer_mae) = region_stats(&cpu_base, &cpu_rb);
    assert_eq!(
        cpu_inner_max, 0,
        "CPU pixels inside inner_radius must remain completely sharp"
    );
    assert!(
        cpu_outer_mae > 1.0,
        "CPU outer pixels expected radial blur streaking, outer_mae={cpu_outer_mae:.3}"
    );

    if has_gpu {
        let gpu_base = render_rb("base", "gpu", r#"{}"#);
        let gpu_rb = render_rb("rb", "gpu", rb_json);
        let (gpu_inner_max, gpu_outer_mae) = region_stats(&gpu_base, &gpu_rb);
        assert_eq!(
            gpu_inner_max, 0,
            "GPU pixels inside inner_radius must remain completely sharp"
        );
        assert!(
            gpu_outer_mae > 1.0,
            "GPU outer pixels expected radial blur streaking, outer_mae={gpu_outer_mae:.3}"
        );
        let parity_mae = rgb_mae(&cpu_rb, &gpu_rb);
        eprintln!("radial_blur CPU vs GPU MAE: {parity_mae:.2} / 255");
        assert!(
            parity_mae < 6.0,
            "radial_blur CPU vs GPU parity diverged: MAE={parity_mae:.2}"
        );
    }
}

#[test]
fn motion_blur_translation_keeps_infinite_background_sharp() {
    let tmp = TempDir::new("motion_blur_infinite_background");
    let model = tmp.path().join("offscreen.glb");
    let mut b = SceneGlbBuilder::new();
    b.add_box(
        [1000000.0, 0.0, -200000.0],
        [200000.0, 200000.0, 200000.0],
        &PbrMat::new("offscreen", [0.5, 0.5, 0.5], 0.0, 0.8),
    );
    fs::write(&model, b.build()).unwrap();
    let model_s = model.to_string_lossy().replace('\\', "\\\\");
    let gpu = gpu_available(tmp.path(), &model_s);
    for renderer in ["cpu", "gpu"] {
        if renderer == "gpu" && !gpu {
            continue;
        }
        let render = |mode: &str, lens: &str| {
            let out = tmp.path().join(format!("{renderer}_{mode}"));
            run_json(&format!(
                r#"{{"op":"shot","model":"{model_s}","renderer":"{renderer}","format":"png_seq","start_frame":0,"end_frame":1,"width":192,"height":108,"floor":false,"tonemap_mode":"hable","background":{{"top":[4,8,18],"bottom":[16,24,42],"horizon":[40,56,82],"horizon_y":0.6,"clouds":0.5,"stars":0.6,"seed":1.2}},"camera_keys":[{{"frame":0,"pos":[-20000,0,0],"target":[-20000,0,-1]}},{{"frame":1,"pos":[0,0,0],"target":[0,0,-1]}}],"lens":{lens},"output":"{}"}}"#,
                out.to_string_lossy().replace('\\', "\\\\")
            ));
            decode_png_rgb24(&out.join("rgb_0001.png"))
        };
        let sharp = render("sharp", "{}");
        for (mode, lens) in [
            ("camera", r#"{"motion_blur":{"shutter":1}}"#),
            (
                "actor",
                r#"{"motion_blur":{"shutter":1,"actor_velocity":true}}"#,
            ),
        ] {
            assert_eq!(
                render(mode, lens),
                sharp,
                "{renderer} {mode}: translation blurred infinite background"
            );
        }
    }
}
