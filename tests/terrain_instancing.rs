mod common;

use common::{TempDir, extract_str, json_quote, png::decode_png_rgb24, run_json};
use std::{
    path::{Path, PathBuf},
    time::Instant,
};

fn has_gpu(dir: &Path, model_s: &str) -> bool {
    let probe_p = dir.join("gpu_probe.png");
    let out = run_json(&format!(
        r#"{{"op":"shot","model":"{model_s}","renderer":"auto","frame":0,"width":64,"height":64,"output":"{}"}}"#,
        probe_p.to_string_lossy().replace('\\', "\\\\")
    ));
    extract_str(&out, "renderer") == Some("gpu")
}

fn build_marker_hero(dir: &Path) -> PathBuf {
    let glb = dir.join("hero_marker.glb");
    let forma = r#"
s = box(0.6, 1.4, 0.6) | move(0, 0.7, 0) | mat("tower", color=(0.62, 0.65, 0.70), metallic=0.65, roughness=0.30)
"#;
    run_json(&format!(
        r#"{{"op":"forma","args":["eval","--strict","--out","{}","-"],"stdin":{}}}"#,
        glb.to_string_lossy().replace('\\', "\\\\"),
        json_quote(forma)
    ));
    glb
}

fn build_tree_prop(dir: &Path) -> PathBuf {
    let glb = dir.join("tree_prop.glb");
    let forma = r#"
trunk = cyl(0.14, 1.2) | move(0, 0.6, 0) | mat("bark", color=(0.24, 0.16, 0.10), roughness=0.9)
crown = sphere(0.75) | scale(1.1, 0.9, 1.1) | move(0, 1.7, 0) | mat("leaves", color=(0.30, 0.42, 0.18), roughness=0.6)
s = trunk | add(crown)
"#;
    run_json(&format!(
        r#"{{"op":"forma","args":["eval","--strict","--out","{}","-"],"stdin":{}}}"#,
        glb.to_string_lossy().replace('\\', "\\\\"),
        json_quote(forma)
    ));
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
        eprintln!("Skipping GPU instancing scatter test (no hardware OpenGL GPU active)");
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
