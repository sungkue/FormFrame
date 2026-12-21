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
    time::Instant,
};

fn has_gpu(dir: &Path, model_s: &str) -> bool {
    let probe_p = dir.join("gpu_probe.png");
    let out = run_json(&format!(
        r#"{{"op":"shot","model":"{model_s}","renderer":"auto","frame":0,"width":64,"height":64,"output":"{}"}}"#,
        probe_p.to_string_lossy().replace('\\', "\\\\")
    ));
    let gpu = extract_str(&out, "renderer") == Some("gpu");
    if !gpu {
        common::gpu_skip("GPU probe rendered on the CPU");
    }
    gpu
}

fn build_marker_hero(dir: &Path) -> PathBuf {
    let glb = dir.join("hero_marker.glb");
    let mut b = SceneGlbBuilder::new();
    b.add_box(
        [0.0, 0.7, 0.0],
        [0.6, 1.4, 0.6],
        &PbrMat::new("tower", [0.62, 0.65, 0.70], 0.65, 0.30),
    );
    fs::write(&glb, b.build()).unwrap();
    glb
}

fn build_tree_prop(dir: &Path) -> PathBuf {
    let glb = dir.join("tree_prop.glb");
    let mut b = SceneGlbBuilder::new();
    b.add_cylinder(
        [0.0, 0.6, 0.0],
        0.14,
        1.2,
        16,
        &PbrMat::new("bark", [0.24, 0.16, 0.10], 0.0, 0.9),
    );
    b.add_ellipsoid(
        [0.0, 1.7, 0.0],
        [0.75 * 1.1, 0.75 * 1.1, 0.75 * 0.9],
        14,
        20,
        &PbrMat::new("leaves", [0.30, 0.42, 0.18], 0.0, 0.6),
    );
    fs::write(&glb, b.build()).unwrap();
    glb
}

#[test]
fn procedural_terrain_alpine_and_baked_shadows_gpu_and_cpu() {
    let tmp = TempDir::new("phase3_terrain");
    let hero = build_marker_hero(tmp.path());
    let hero_s = hero.to_string_lossy().replace('\\', "\\\\");
    let gpu_ok = has_gpu(tmp.path(), &hero_s);

    let renderers: &[&str] = if gpu_ok { &["cpu", "gpu"] } else { &["cpu"] };
    let w = 192usize;
    let h = 112usize;
    for r in renderers {
        let render_case = |name: &str, terr: &str| {
            let p = tmp.path().join(format!("{name}_{r}.png"));
            let out = run_json(&format!(
                r#"{{
                    "op":"shot",
                    "model":"{hero_s}",
                    "renderer":"{r}",
                    "look_preset":"cine_epic_exterior",
                    "terrain":{terr},
                    "frame":0,
                    "width":{w},
                    "height":{h},
                    "camera_keys":[{{"frame":0,"yaw_deg":-32,"pitch_deg":8,"distance":9.0,"target":[0,1.2,0]}}],
                    "output":"{}"
                }}"#,
                p.to_string_lossy().replace('\\', "\\\\")
            ));
            assert_eq!(extract_str(&out, "renderer"), Some(*r));
            decode_png_rgb24(&p)
        };

        let bare = render_case("no_terr", "false");
        let lit_terr = render_case(
            "lit_terr",
            r#"{"preset":"alpine","radius":1200,"height":180,"flat_radius":6,"bake_shadows":true}"#,
        );
        let nobake_terr = render_case(
            "nobake_terr",
            r#"{"preset":"alpine","radius":1200,"height":180,"flat_radius":6,"bake_shadows":false}"#,
        );

        let diff_bare: f64 = lit_terr
            .iter()
            .zip(&bare)
            .map(|(&a, &b)| (a as f64 - b as f64).abs())
            .sum::<f64>()
            / bare.len() as f64;
        assert!(
            diff_bare > 4.0,
            "{r}: procedural alpine terrain should substantially change frame vs terrain=false (diff={diff_bare})"
        );

        let diff_bake: f64 = lit_terr
            .iter()
            .zip(&nobake_terr)
            .map(|(&a, &b)| (a as f64 - b as f64).abs())
            .sum::<f64>()
            / lit_terr.len() as f64;
        assert!(
            diff_bake > 0.4,
            "{r}: baked terrain self-shadowing should modulate terrain appearance (diff={diff_bake})"
        );
    }
}

#[test]
fn gpu_instancing_scatter_on_terrain_and_wind_foliage() {
    let tmp = TempDir::new("phase3_inst");
    let hero = build_marker_hero(tmp.path());
    let tree = build_tree_prop(tmp.path());
    let hero_s = hero.to_string_lossy().replace('\\', "\\\\");
    let tree_s = tree.to_string_lossy().replace('\\', "\\\\");
    if !has_gpu(tmp.path(), &hero_s) {
        common::gpu_skip("Skipping GPU instancing scatter test (no hardware OpenGL GPU active)");
        return;
    }

    let w = 320usize;
    let h = 180usize;
    let terrain_only_p = tmp.path().join("terr_only.png");
    run_json(&format!(
        r#"{{
            "op":"shot",
            "model":"{hero_s}",
            "renderer":"gpu",
            "look_preset":"cine_epic_exterior",
            "terrain":{{"preset":"valley","radius":1200,"height":140,"flat_radius":6,"snow_line":0}},
            "frame":0,
            "width":{w},
            "height":{h},
            "camera_keys":[{{"frame":0,"yaw_deg":-20,"pitch_deg":10,"distance":16.0,"target":[0,1.5,0]}}],
            "output":"{}"
        }}"#,
        terrain_only_p.to_string_lossy().replace('\\', "\\\\")
    ));

    let seq_dir = tmp.path().join("inst_seq");
    let t0 = Instant::now();
    let out = run_json(&format!(
        r#"{{
            "op":"shot",
            "model":"{hero_s}",
            "renderer":"gpu",
            "look_preset":"cine_epic_exterior",
            "format":"png_seq",
            "terrain":{{"preset":"valley","radius":1200,"height":140,"flat_radius":6,"snow_line":0}},
            "instances":[{{
                "model":"{tree_s}",
                "material_overrides":[{{"match":"*leaves*","preset":"foliage"}}],
                "wind_sway":0.85,
                "crown_shadow":true,
                "cast_shadows":true,
                "scatter":{{"count":2000,"radius":140,"min_radius":3.5,"seed":11,"scale_range":[0.8,1.5],"tint_lo":[0.82,0.85,0.75],"tint_hi":[1.08,0.92,0.68]}}
            }}],
            "start_frame":0,
            "end_frame":11,
            "width":{w},
            "height":{h},
            "camera_keys":[
                {{"frame":0,"yaw_deg":-20,"pitch_deg":10,"distance":16.0,"target":[0,1.5,0]}},
                {{"frame":11,"yaw_deg":-20,"pitch_deg":10,"distance":16.0,"target":[0,1.5,0]}}
            ],
            "output":"{}"
        }}"#,
        seq_dir.to_string_lossy().replace('\\', "\\\\")
    ));
    let dt = t0.elapsed().as_secs_f64();
    eprintln!("Phase 3 GPU 2000-instance foliage + terrain 320x180x12f elapsed: {dt:.3}s");
    assert_eq!(extract_str(&out, "renderer"), Some("gpu"));

    let f0 = decode_png_rgb24(&seq_dir.join("rgb_0000.png"));
    let f11 = decode_png_rgb24(&seq_dir.join("rgb_0011.png"));
    let empty_terr = decode_png_rgb24(&terrain_only_p);

    let inst_diff: f64 = f0
        .iter()
        .zip(&empty_terr)
        .map(|(&a, &b)| (a as f64 - b as f64).abs())
        .sum::<f64>()
        / f0.len() as f64;
    assert!(
        inst_diff > 2.5,
        "2000 scattered instances should visibly populate terrain (diff={inst_diff})"
    );

    let wind_diff: f64 = f0
        .iter()
        .zip(&f11)
        .map(|(&a, &b)| (a as f64 - b as f64).abs())
        .sum::<f64>()
        / f0.len() as f64;
    assert!(
        wind_diff > 0.15,
        "wind_sway=0.85 should animate scattered foliage across frames (wind_diff={wind_diff})"
    );
}

/// `crown_shadow` is a fake shadow: a backlit opaque trunk must not gain leaf transmission from it.
#[test]
fn crown_shadow_only_darkens_an_opaque_trunk() {
    let tmp = TempDir::new("crown_shadow_trunk");
    let hero = build_marker_hero(tmp.path());
    let trunk = tmp.path().join("trunk.glb");
    let mut b = SceneGlbBuilder::new();
    b.add_box(
        [0.0, 1.0, 0.0],
        [1.0, 2.0, 1.0],
        &PbrMat::new("bark", [0.5, 0.5, 0.5], 0.0, 0.9),
    );
    fs::write(&trunk, b.build()).unwrap();
    let hero_s = hero.to_string_lossy().replace('\\', "\\\\");
    let trunk_s = trunk.to_string_lossy().replace('\\', "\\\\");
    if !has_gpu(tmp.path(), &hero_s) {
        common::gpu_skip("Skipping crown shadow trunk test (no hardware OpenGL GPU active)");
        return;
    }
    let render = |crown: bool| {
        let p = tmp.path().join(format!("trunk_{crown}.png"));
        run_json(&format!(
            r#"{{"op":"shot","model":"{hero_s}","renderer":"gpu","render_profile":"cinematic","pbr":true,
                "floor":false,"shadows":false,"frame":0,"width":96,"height":96,
                "light_keys":[{{"frame":0,"key_dir":[0,0.3,-0.95],"key_intensity":8}}],
                "instances":[{{"model":"{trunk_s}","crown_shadow":{crown},"cast_shadows":false,
                    "transforms":[{{"pos":[6,0,0]}}]}}],
                "camera":{{"pos":[6,1,5],"target":[6,1,0],"fov_deg":40}},"output":"{}"}}"#,
            p.to_string_lossy().replace('\\', "\\\\")
        ));
        decode_png_rgb24(&p)
    };
    let off = render(false);
    let on = render(true);
    let brighter = on
        .iter()
        .zip(&off)
        .map(|(&a, &b)| a.saturating_sub(b))
        .max()
        .unwrap();
    assert!(
        brighter <= 2,
        "crown_shadow brightened the trunk by {brighter}"
    );
    let sum = |rgb: &[u8]| rgb.iter().map(|&c| u64::from(c)).sum::<u64>();
    assert!(sum(&on) < sum(&off), "crown_shadow no longer darkens");
}

#[test]
fn explicit_instance_transforms_and_cpu_fallback() {
    let tmp = TempDir::new("phase3_explicit");
    let hero = build_marker_hero(tmp.path());
    let prop = build_tree_prop(tmp.path());
    let hero_s = hero.to_string_lossy().replace('\\', "\\\\");
    let prop_s = prop.to_string_lossy().replace('\\', "\\\\");
    let gpu_ok = has_gpu(tmp.path(), &hero_s);

    let render_explicit = |r: &str| {
        let p = tmp.path().join(format!("explicit_{r}.png"));
        run_json(&format!(
            r#"{{
                "op":"shot",
                "model":"{hero_s}",
                "renderer":"{r}",
                "quality":"balanced",
                "floor":true,
                "grain":{{"strength":0.0,"size":1.0}},
                "instances":[{{
                    "model":"{prop_s}",
                    "transforms":[
                        {{"pos":[-2.4,0.0,-0.8],"rot_deg":[0,15,0],"scale":0.9,"tint":[1.0,0.85,0.7]}},
                        {{"pos":[2.4,0.0,-0.6],"rot_deg":[0,95,0],"scale":1.1,"tint":[0.85,1.0,0.78]}},
                        {{"pos":[-1.5,0.0,1.8],"rot_deg":[0,210,0],"scale":0.8,"tint":[0.95,0.92,0.80]}},
                        {{"pos":[1.6,0.0,1.9],"rot_deg":[0,305,0],"scale":1.0,"tint":[1.0,0.75,0.65]}}
                    ]
                }}],
                "frame":0,
                "width":192,
                "height":112,
                "camera_keys":[{{"frame":0,"yaw_deg":0,"pitch_deg":14,"distance":7.5,"target":[0,1.0,0]}}],
                "output":"{}"
            }}"#,
            p.to_string_lossy().replace('\\', "\\\\")
        ));
        decode_png_rgb24(&p)
    };

    let cpu_rgb = render_explicit("cpu");
    if gpu_ok {
        let gpu_rgb = render_explicit("gpu");
        let mae: f64 = cpu_rgb
            .iter()
            .zip(&gpu_rgb)
            .map(|(&a, &b)| (a as f64 - b as f64).abs())
            .sum::<f64>()
            / cpu_rgb.len() as f64;
        eprintln!("Phase 3 explicit instances CPU vs GPU RGB MAE: {mae:.2} / 255");
        assert!(mae < 3.5, "CPU/GPU explicit instances diverged: MAE={mae}");
    }
}

#[test]
fn terrain_casts_directional_shadows_on_gpu() {
    let tmp = TempDir::new("terrain_directional_shadow");
    let marker = tmp.path().join("marker.glb");
    let mut builder = SceneGlbBuilder::new();
    builder.add_box(
        [0.0, 0.05, 0.0],
        [0.2, 0.1, 0.2],
        &PbrMat::new("marker", [0.6, 0.6, 0.6], 0.0, 0.8),
    );
    fs::write(&marker, builder.build()).unwrap();
    let model = marker.to_string_lossy().replace('\\', "\\\\");
    if !has_gpu(tmp.path(), &model) {
        common::gpu_skip("Skipping terrain shadow parity test (no hardware OpenGL GPU active)");
        return;
    }
    let mut masks = Vec::new();
    for renderer in ["cpu", "gpu"] {
        let mut frames = Vec::new();
        for shadows in [false, true] {
            let image = tmp.path().join(format!("{renderer}_{shadows}.png"));
            let output = image.to_string_lossy().replace('\\', "\\\\");
            let job = format!(
                r#"{{"op":"shot","model":"{model}","renderer":"{renderer}","look_preset":"daylight_exterior","terrain":{{"preset":"canyon","radius":500,"height":120,"bake_shadows":false}},"frame":0,"width":320,"height":180,"camera":{{"pos":[150,160,320],"target":[0,15,0]}},"shadows":{shadows},"output":"{output}"}}"#
            );
            let result = common::run_cli(
                &["submit", "--standalone", "--no-autotune", "--json", "-"],
                Some(&job),
                None,
            );
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
            assert_eq!(
                extract_str(&String::from_utf8_lossy(&result.stdout), "renderer"),
                Some(renderer)
            );
            frames.push(decode_png_rgb24(&image));
        }
        masks.push(
            frames[0]
                .as_chunks::<3>()
                .0
                .iter()
                .zip(frames[1].as_chunks::<3>().0)
                .map(|(off, on)| {
                    off.iter()
                        .zip(on)
                        .map(|(&a, &b)| i32::from(a).saturating_sub(i32::from(b)).max(0))
                        .sum::<i32>()
                        >= 9
                })
                .collect::<Vec<_>>(),
        );
    }
    let intersection = masks[0]
        .iter()
        .zip(&masks[1])
        .filter(|(a, b)| **a && **b)
        .count();
    let union = masks[0]
        .iter()
        .zip(&masks[1])
        .filter(|(a, b)| **a || **b)
        .count();
    assert!(union > 100, "terrain shadow mask is empty: {union}");
    assert!(
        intersection as f64 / union as f64 > 0.7,
        "CPU/GPU terrain shadow masks differ: {intersection}/{union}"
    );
}

#[test]
fn instances_cast_local_shadows_on_gpu() {
    let tmp = TempDir::new("instances_local_shadow");
    let marker = build_marker_hero(tmp.path());
    let cube = tmp.path().join("caster.glb");
    let mut builder = SceneGlbBuilder::new();
    builder.add_box(
        [0.0, 12.0, 0.0],
        [10.0, 24.0, 10.0],
        &PbrMat::new("caster", [0.6, 0.6, 0.6], 0.0, 0.8),
    );
    fs::write(&cube, builder.build()).unwrap();
    let model = marker.to_string_lossy().replace('\\', "\\\\");
    let instance = cube.to_string_lossy().replace('\\', "\\\\");
    if !has_gpu(tmp.path(), &model) {
        common::gpu_skip("Skipping local instance shadow test (no hardware OpenGL GPU active)");
        return;
    }
    let mut frames = Vec::new();
    for cast in [false, true] {
        let image = tmp.path().join(format!("{cast}.png"));
        let output = image.to_string_lossy().replace('\\', "\\\\");
        let job = format!(
            r#"{{"op":"shot","model":"{model}","renderer":"gpu","look_preset":"daylight_exterior","terrain":{{"preset":"canyon","radius":500,"height":120,"bake_shadows":false}},"frame":0,"width":320,"height":180,"camera":{{"pos":[150,160,320],"target":[0,15,0]}},"shadows":false,"point_lights":[{{"id":"probe","pos":[80,150,40],"color":[1,1,1],"intensity":25000,"range":450,"cast_shadows":true,"shadow_size":512}}],"instances":[{{"model":"{instance}","cast_shadows":{cast},"scatter":{{"count":18,"radius":120,"min_radius":20,"seed":11,"scale_range":[0.7,1.2]}}}}],"output":"{output}"}}"#
        );
        let result = common::run_cli(
            &["submit", "--standalone", "--no-autotune", "--json", "-"],
            Some(&job),
            None,
        );
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(
            extract_str(&String::from_utf8_lossy(&result.stdout), "renderer"),
            Some("gpu")
        );
        frames.push(decode_png_rgb24(&image));
    }
    let darkened = frames[0]
        .as_chunks::<3>()
        .0
        .iter()
        .zip(frames[1].as_chunks::<3>().0)
        .filter(|(off, on)| {
            off.iter()
                .zip(*on)
                .map(|(&a, &b)| (i32::from(a) - i32::from(b)).max(0))
                .sum::<i32>()
                >= 9
        })
        .count();
    assert!(
        darkened > 20,
        "local instance shadows did not darken the receiver: {darkened} pixels"
    );
}

#[test]
fn procedural_override_color_is_visible_on_cpu_and_gpu() {
    let tmp = TempDir::new("terrain_override_color");
    let glb = tmp.path().join("ground.glb");
    let mut b = SceneGlbBuilder::new();
    b.add_box(
        [0., -0.05, 0.],
        [8., 0.1, 8.],
        &PbrMat::new("ground", [1., 1., 1.], 0., 0.8),
    );
    fs::write(&glb, b.build()).unwrap();
    let model = glb.to_string_lossy().replace('\\', "\\\\");
    let gpu = has_gpu(tmp.path(), &model);
    for shader in ["terrain", "weathered_wall"] {
        for renderer in if gpu {
            &["cpu", "gpu"][..]
        } else {
            &["cpu"][..]
        } {
            let mut means = Vec::new();
            for (name, color) in [("green", "[0.08,0.65,0.08]"), ("blue", "[0.08,0.08,0.65]")] {
                let path = tmp.path().join(format!("{shader}_{renderer}_{name}.png"));
                let out = run_json(&format!(
                    r#"{{"op":"shot","model":"{model}","renderer":"{renderer}","frame":0,"width":96,"height":96,"floor":false,"quality":"fast","camera":{{"pos":[0,5,5],"target":[0,0,0],"fov_deg":45}},"material_overrides":[{{"match":"ground","shader":"{shader}","color":{color},"secondary_color":[0.4,0.2,0.1]}}],"output":"{}"}}"#,
                    path.to_string_lossy().replace('\\', "\\\\")
                ));
                assert_eq!(extract_str(&out, "renderer"), Some(*renderer));
                let rgb = decode_png_rgb24(&path);
                let mut sum = [0u64; 3];
                for y in 36..60 {
                    for x in 36..60 {
                        for c in 0..3 {
                            sum[c] += rgb[(y * 96 + x) * 3 + c] as u64;
                        }
                    }
                }
                means.push(sum);
            }
            let threshold = if shader == "terrain" { 20 } else { 2 };
            assert!(
                means[0][1] > means[1][1] + threshold * 24 * 24,
                "{shader} {renderer}: {means:?}"
            );
            assert!(
                means[1][2] > means[0][2] + threshold * 24 * 24,
                "{shader} {renderer}: {means:?}"
            );
        }
    }
}

#[test]
fn terrain_secondary_color_is_visible_on_flat_ground_cpu_and_gpu() {
    let tmp = TempDir::new("terrain_secondary_color");
    let glb = tmp.path().join("ground.glb");
    let mut b = SceneGlbBuilder::new();
    b.add_box(
        [0., -0.05, 0.],
        [8., 0.1, 8.],
        &PbrMat::new("ground", [1., 1., 1.], 0., 0.8),
    );
    fs::write(&glb, b.build()).unwrap();
    let model = glb.to_string_lossy().replace('\\', "\\\\");
    let gpu = has_gpu(tmp.path(), &model);
    for renderer in if gpu {
        &["cpu", "gpu"][..]
    } else {
        &["cpu"][..]
    } {
        let mut means = Vec::new();
        for (name, color) in [("red", "[0.65,0.08,0.08]"), ("blue", "[0.08,0.08,0.65]")] {
            let path = tmp.path().join(format!("{renderer}_{name}.png"));
            let out = run_json(&format!(
                r#"{{"op":"shot","model":"{model}","renderer":"{renderer}","frame":0,"width":96,"height":96,"floor":false,"quality":"fast","camera":{{"pos":[0,5,5],"target":[0,0,0],"fov_deg":45}},"material_overrides":[{{"match":"ground","shader":"terrain","color":[0.08,0.65,0.08],"secondary_color":{color},"dado_height":20}}],"output":"{}"}}"#,
                path.to_string_lossy().replace('\\', "\\\\")
            ));
            assert_eq!(extract_str(&out, "renderer"), Some(*renderer));
            let rgb = decode_png_rgb24(&path);
            let mut sum = [0u64; 3];
            for y in 36..60 {
                for x in 36..60 {
                    for c in 0..3 {
                        sum[c] += rgb[(y * 96 + x) * 3 + c] as u64;
                    }
                }
            }
            means.push(sum);
        }
        assert!(
            means[0][0] > means[1][0] + 2 * 24 * 24,
            "{renderer}: {means:?}"
        );
        assert!(
            means[1][2] > means[0][2] + 2 * 24 * 24,
            "{renderer}: {means:?}"
        );
    }
}
