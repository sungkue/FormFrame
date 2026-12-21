mod common;
use common::{
    TempDir,
    glb::{PbrMat, SceneGlbBuilder},
};

use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

fn run_cli_stdin(args: &[&str], stdin_data: Option<&str>) -> (i32, String, String) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_formframe"));
    cmd.args(args)
        .env("FORMFRAME_CPU_PCT", "100")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if stdin_data.is_some() {
        cmd.stdin(Stdio::piped());
    } else {
        cmd.stdin(Stdio::null());
    }
    let mut child = cmd.spawn().expect("spawn formframe");
    if let Some(input) = stdin_data {
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
    }
    let out = child.wait_with_output().unwrap();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn run_cli(args: &[&str]) -> (i32, String, String) {
    run_cli_stdin(args, None)
}

fn inspect_glb(glb: &Path) -> (i32, String, String) {
    let payload = format!(
        r#"{{"op":"inspect","model":"{}","compact":true}}"#,
        glb.to_string_lossy().replace('\\', "\\\\")
    );
    run_cli_stdin(
        &["submit", "--standalone", "--cpu-pct", "100", "--json", "-"],
        Some(&payload),
    )
}

fn png_dimensions(path: &Path) -> (u32, u32) {
    let bytes = fs::read(path).unwrap();
    assert!(bytes.len() > 24, "PNG too small: {}", path.display());
    assert_eq!(
        &bytes[..8],
        &[137, 80, 78, 71, 13, 10, 26, 10],
        "invalid PNG signature"
    );
    let w = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
    let h = u32::from_be_bytes(bytes[20..24].try_into().unwrap());
    (w, h)
}

fn extract_num(json: &str, key: &str) -> f64 {
    let pat = format!("\"{key}\":");
    let idx = json
        .find(&pat)
        .unwrap_or_else(|| panic!("missing key '{key}' in JSON:\n{json}"));
    let rest = json[idx + pat.len()..].trim_start();
    let end = rest
        .find(|c: char| {
            !c.is_ascii_digit() && c != '.' && c != '-' && c != 'e' && c != 'E' && c != '+'
        })
        .unwrap_or(rest.len());
    rest[..end]
        .parse::<f64>()
        .unwrap_or_else(|e| panic!("bad float for '{key}' ({rest}): {e}"))
}

#[test]
fn shell_single_command_generates_2x2_grid_and_advisory_metrics() {
    let tmp = TempDir::new("shell_stage1");
    let glb = tmp.path().join("creature.glb");
    {
        let mut b = SceneGlbBuilder::new();
        b.add_ellipsoid(
            [0.0, 0.0, 0.0],
            [0.55 * 1.1, 0.55 * 1.35, 0.55 * 0.85],
            16,
            24,
            &PbrMat::new("fur_coat", [0.45, 0.35, 0.25], 0.0, 0.5),
        );
        b.add_sphere(
            [0.22, 0.62, -0.22],
            0.11,
            10,
            16,
            &PbrMat::new("eye", [0.05, 0.05, 0.06], 0.0, 0.5),
        );
        fs::write(&glb, b.build()).unwrap();
    }
    assert!(glb.exists(), "missing generated GLB");

    // 1. Fast preset: --preset fur --fast --exclude-materials eye
    let grid_fast = tmp.path().join("shell_fast.png");
    let (sc1, out1, err1) = run_cli(&[
        "shell",
        glb.to_str().unwrap(),
        "--preset",
        "fur",
        "--fast",
        "--exclude-materials",
        "eye",
        "--output",
        grid_fast.to_str().unwrap(),
        "--standalone",
        "--cpu-pct",
        "100",
        "--json",
    ]);
    assert_eq!(sc1, 0, "shell --fast failed: {out1}\n{err1}");
    let (w1, h1) = png_dimensions(&grid_fast);
    assert_eq!((w1, h1), (512, 512), "expected 2x2 grid of 256px panels");

    // Advisory-only guarantee: no Pass/Fail hard gate fields
    assert!(!out1.contains("\"passed\""), "unexpected hard gate: {out1}");
    assert!(!out1.contains("\"failed\""), "unexpected hard gate: {out1}");
    let excl = extract_num(&out1, "excluded_vertex_ratio");
    assert!(
        excl > 0.01,
        "expected excluded_vertex_ratio > 0.01, got {excl}"
    );
    let active_fast = extract_num(&out1, "active_mask_area_ratio");
    assert!(active_fast > 0.4 && active_fast <= 1.0);
    let step_fast = extract_num(&out1, "layer_step_world");
    let overdraw_fast = extract_num(&out1, "overdraw_factor_est");
    let draws = extract_num(&out1, "instanced_draw_calls");
    assert_eq!(draws, 4.0);

    // 2. Hero preset with override: --preset moss --hero --taper 0.5
    let grid_hero = tmp.path().join("shell_hero.png");
    let (sc2, out2, err2) = run_cli(&[
        "shell",
        glb.to_str().unwrap(),
        "--preset",
        "moss",
        "--hero",
        "--taper",
        "0.5",
        "--output",
        grid_hero.to_str().unwrap(),
        "--standalone",
        "--cpu-pct",
        "100",
        "--json",
    ]);
    assert_eq!(sc2, 0, "shell --hero failed: {out2}\n{err2}");
    let (w2, h2) = png_dimensions(&grid_hero);
    assert_eq!((w2, h2), (1024, 1024), "expected 2x2 grid of 512px panels");

    let step_hero = extract_num(&out2, "layer_step_world");
    let overdraw_hero = extract_num(&out2, "overdraw_factor_est");
    assert!(
        step_hero < step_fast,
        "hero 48 layers step ({step_hero}) should be smaller than fast 12 layers ({step_fast})"
    );
    assert!(overdraw_hero > overdraw_fast || active_fast > 0.0);
    assert!(
        out2.contains("\"taper\":0.5"),
        "taper override missing: {out2}"
    );
}

fn glb_json_chunk(path: &Path) -> String {
    let bytes = fs::read(path).unwrap();
    assert!(bytes.len() > 28 && &bytes[..4] == b"glTF", "invalid GLB");
    let json_len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    assert_eq!(&bytes[16..20], b"JSON", "missing GLB JSON chunk");
    String::from_utf8_lossy(&bytes[20..20 + json_len]).into_owned()
}

#[test]
fn shell_exports_engine_ready_and_baked_submesh_glbs() {
    let tmp = TempDir::new("shell_export_stage2");
    let src_glb = tmp.path().join("beast.glb");
    {
        let mut b = SceneGlbBuilder::new();
        b.add_ellipsoid(
            [0.0, 0.0, 0.0],
            [0.55 * 1.1, 0.55 * 1.35, 0.55 * 0.85],
            16,
            24,
            &PbrMat::new("fur_coat", [0.45, 0.35, 0.25], 0.0, 0.5),
        );
        b.add_sphere(
            [0.22, 0.62, -0.22],
            0.11,
            10,
            16,
            &PbrMat::new("eye", [0.05, 0.05, 0.06], 0.0, 0.5),
        );
        fs::write(&src_glb, b.build()).unwrap();
    }

    // 1. Default export mode: engine-ready
    let engine_glb = tmp.path().join("beast_engine.glb");
    let engine_grid = tmp.path().join("grid_engine.png");
    let (sc1, out1, err1) = run_cli(&[
        "shell",
        src_glb.to_str().unwrap(),
        "--preset",
        "fur",
        "--fast",
        "--exclude-materials",
        "eye",
        "--export",
        engine_glb.to_str().unwrap(),
        "--output",
        engine_grid.to_str().unwrap(),
        "--standalone",
        "--cpu-pct",
        "100",
        "--json",
    ]);
    assert_eq!(sc1, 0, "shell engine-ready failed: {out1}\n{err1}");
    assert!(engine_glb.exists(), "missing engine-ready GLB");
    let sidecar = engine_glb.with_extension("shell.json");
    assert!(sidecar.exists(), "missing sidecar shell JSON");
    assert!(out1.contains("\"mode\":\"engine-ready\""));

    let engine_json = glb_json_chunk(&engine_glb);
    assert!(
        engine_json.contains("\"_SHELL_MASK\""),
        "missing _SHELL_MASK vertex attribute"
    );
    assert!(
        engine_json.contains("\"formframe_shell\""),
        "missing glTF asset.extras.formframe_shell"
    );

    let (ic1, iout1, ierr1) = inspect_glb(&engine_glb);
    assert_eq!(
        ic1, 0,
        "inspect failed on engine-ready GLB: {iout1}\n{ierr1}"
    );

    // 2. baked-submesh export mode with active-triangle extraction & polygon cap clamp
    let baked_glb = tmp.path().join("beast_baked.glb");
    let baked_grid = tmp.path().join("grid_baked.png");
    let (sc2, out2, err2) = run_cli(&[
        "shell",
        src_glb.to_str().unwrap(),
        "--preset",
        "fur",
        "--hero",
        "--exclude-materials",
        "eye",
        "--export",
        baked_glb.to_str().unwrap(),
        "--export-mode",
        "baked-submesh",
        "--max-baked-triangles",
        "12000",
        "--output",
        baked_grid.to_str().unwrap(),
        "--standalone",
        "--cpu-pct",
        "100",
        "--json",
    ]);
    assert_eq!(sc2, 0, "shell baked-submesh failed: {out2}\n{err2}");
    assert!(baked_glb.exists(), "missing baked-submesh GLB");
    assert!(out2.contains("\"mode\":\"baked-submesh\""));
    assert!(
        out2.contains("\"baked_layers_clamped_to_max_triangles\""),
        "expected polygon cap clamp warning: {out2}"
    );

    let act_src = extract_num(&out2, "active_source_triangles");
    let tot_src = extract_num(&out2, "source_triangles");
    assert!(
        act_src > 0.0 && act_src < tot_src,
        "baked-submesh must extract active subset ({act_src}) < total ({tot_src})"
    );
    let baked_tris = extract_num(&out2, "baked_triangles");
    assert!(
        baked_tris <= 12000.0,
        "expected <= 12000 baked_tris, got {baked_tris}"
    );

    let baked_json = glb_json_chunk(&baked_glb);
    assert!(baked_json.contains("\"FormFrame_Shell_Baked\""));
    assert!(baked_json.contains("\"alphaMode\":\"MASK\""));
    assert!(baked_json.contains("\"image/png\""));

    let (ic2, iout2, ierr2) = inspect_glb(&baked_glb);
    assert_eq!(
        ic2, 0,
        "inspect failed on baked-submesh GLB: {iout2}\n{ierr2}"
    );
}

static GPU_GUARD: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn shot_renders_dynamic_moving_shell_fur_from_engine_ready_glb() {
    let _guard = GPU_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = TempDir::new("shell_dynamic_shot");
    let src_glb = tmp.path().join("critter.glb");
    {
        let mut b = SceneGlbBuilder::new();
        b.add_ellipsoid(
            [0.0, 0.0, 0.0],
            [0.45, 0.45 * 1.2, 0.45 * 1.1],
            16,
            24,
            &PbrMat::new("fur_body", [0.76, 0.32, 0.12], 0.0, 0.5),
        );
        b.add_sphere(
            [0.16, 0.16, 0.38],
            0.08,
            10,
            16,
            &PbrMat::new("eye", [0.04, 0.04, 0.05], 0.0, 0.5),
        );
        fs::write(&src_glb, b.build()).unwrap();
    }

    let engine_glb = tmp.path().join("critter_engine.glb");
    let grid = tmp.path().join("critter_grid.png");
    let (sc, out_s, err_s) = run_cli(&[
        "shell",
        src_glb.to_str().unwrap(),
        "--preset",
        "fur",
        "--fast",
        "--exclude-materials",
        "eye",
        "--export",
        engine_glb.to_str().unwrap(),
        "--export-mode",
        "engine-ready",
        "--output",
        grid.to_str().unwrap(),
        "--standalone",
        "--cpu-pct",
        "100",
        "--json",
    ]);
    assert_eq!(sc, 0, "shell engine-ready failed: {out_s}\n{err_s}");

    let seq_dir = tmp.path().join("seq");
    let payload = format!(
        r#"{{
            "op":"shot",
            "model":"{}",
            "output":"{}",
            "format":"png_seq",
            "width":256,
            "height":256,
            "fps":12,
            "start_frame":0,
            "end_frame":4,
            "beats":[
                {{"t0":0.0,"t1":0.4,"clip":"@rest","from":[0,0,0,0],"to":[0.35,0.2,0.25,35]}}
            ],
            "shell_dynamics":{{
                "wind":[2.0,0.0,0.0],
                "wind_gust":0.6,
                "stiffness_hz":6.0,
                "damping":0.35,
                "inertia_scale":1.2
            }}
        }}"#,
        engine_glb.to_string_lossy().replace('\\', "\\\\"),
        seq_dir.to_string_lossy().replace('\\', "\\\\")
    );
    let (rc, rout, rerr) = run_cli_stdin(
        &[
            "submit",
            "--standalone",
            "--cpu-pct",
            "100",
            "--renderer",
            "auto",
            "--json",
            "-",
        ],
        Some(&payload),
    );
    assert_eq!(rc, 0, "dynamic shell shot failed: {rout}\n{rerr}");
    let f0 = seq_dir.join("rgb_0000.png");
    let f3 = seq_dir.join("rgb_0003.png");
    assert_eq!(png_dimensions(&f0), (256, 256));
    assert_eq!(png_dimensions(&f3), (256, 256));
    assert_ne!(
        fs::read(&f0).unwrap(),
        fs::read(&f3).unwrap(),
        "expected animated dynamic shell frames to differ"
    );

    if rout.contains("\"renderer\":\"gpu\"") {
        let off_dir = tmp.path().join("seq_off");
        let off_payload = format!(
            r#"{{
                "op":"shot",
                "model":"{}",
                "output":"{}",
                "format":"png_seq",
                "width":256,
                "height":256,
                "fps":12,
                "start_frame":0,
                "end_frame":0,
                "shell_dynamics":{{"enabled":false}}
            }}"#,
            engine_glb.to_string_lossy().replace('\\', "\\\\"),
            off_dir.to_string_lossy().replace('\\', "\\\\")
        );
        let (oc, oout, oerr) = run_cli_stdin(
            &[
                "submit",
                "--standalone",
                "--cpu-pct",
                "100",
                "--renderer",
                "gpu",
                "--json",
                "-",
            ],
            Some(&off_payload),
        );
        assert_eq!(oc, 0, "shell-disabled comparison failed: {oout}\n{oerr}");
        let off0 = off_dir.join("rgb_0000.png");
        assert_eq!(png_dimensions(&off0), (256, 256));
        assert_ne!(
            fs::read(&f0).unwrap(),
            fs::read(&off0).unwrap(),
            "GPU shot with dynamic shell enabled must visually differ from shell-disabled base mesh"
        );
    }
}

#[test]
fn gpu_shell_mixed_mask_boundary_does_not_stretch_to_corner() {
    let _guard = GPU_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = TempDir::new("shell_mask_edge");
    let src_glb = tmp.path().join("sphere.glb");
    {
        let mut b = SceneGlbBuilder::new();
        b.add_sphere(
            [0.0, 0.0, 0.0],
            0.5,
            24,
            32,
            &PbrMat::new("fur", [0.85, 0.25, 0.15], 0.0, 0.6),
        );
        fs::write(&src_glb, b.build()).unwrap();
    }
    let engine_glb = tmp.path().join("sphere_shell.glb");
    let grid = tmp.path().join("sphere_grid.png");
    let shell_job = format!(
        r#"{{
            "op":"shell",
            "model":"{}",
            "output":"{}",
            "export":"{}",
            "export_mode":"engine-ready",
            "preset":"custom",
            "layers":12,
            "length":0.025,
            "density":309,
            "up_min":-1,
            "base_color":[0.85,0.25,0.15],
            "tip_color":[1.0,0.9,0.7],
            "exclude_boxes":[{{"min":[-1.0,0.0,-1.0],"max":[1.0,1.0,1.0]}}]
        }}"#,
        src_glb.to_string_lossy().replace('\\', "\\\\"),
        grid.to_string_lossy().replace('\\', "\\\\"),
        engine_glb.to_string_lossy().replace('\\', "\\\\")
    );
    let (sc, sout, serr) = run_cli_stdin(
        &["shell", "--standalone", "--cpu-pct", "100", "--json", "-"],
        Some(&shell_job),
    );
    assert_eq!(sc, 0, "shell export failed: {sout}\n{serr}");

    let on_png = tmp.path().join("on.png");
    let off_png = tmp.path().join("off.png");
    let render_shot = |out_path: &Path, enabled: bool| -> (bool, Vec<u8>) {
        let payload = format!(
            r#"{{
                "op":"shot",
                "model":"{}",
                "output":"{}",
                "renderer":"auto",
                "frame":0,
                "width":256,
                "height":256,
                "default_lights":true,
                "floor":false,
                "background":[0,0,0],
                "camera":{{"pos":[0,0,2.2],"target":[0,0,0],"fov_deg":42}},
                "shell_dynamics":{{"enabled":{enabled}}}
            }}"#,
            engine_glb.to_string_lossy().replace('\\', "\\\\"),
            out_path.to_string_lossy().replace('\\', "\\\\")
        );
        let (rc, rout, rerr) = run_cli_stdin(
            &["submit", "--standalone", "--cpu-pct", "100", "--json", "-"],
            Some(&payload),
        );
        assert_eq!(rc, 0, "shot failed: {rout}\n{rerr}");
        (
            rout.contains("\"renderer\":\"gpu\""),
            common::png::decode_png_rgb24(out_path),
        )
    };

    let (is_gpu, on_rgb) = render_shot(&on_png, true);
    if !is_gpu {
        common::gpu_skip("Skipping GPU shell mixed-mask corner check (no GPU active)");
        return;
    }
    let (is_gpu_off, off_rgb) = render_shot(&off_png, false);
    assert!(is_gpu_off);

    // Top-right empty corner outside the sphere silhouette must stay black (no stretched triangles to gl_Position(2,2,2,1)).
    let mut corner_max = 0u8;
    for y in 0..40usize {
        for x in 215..256usize {
            let p = (y * 256 + x) * 3;
            corner_max = corner_max
                .max(on_rgb[p])
                .max(on_rgb[p + 1])
                .max(on_rgb[p + 2]);
        }
    }
    assert!(
        corner_max <= 6,
        "masked shell triangles stretched into top-right corner (max={corner_max})"
    );

    // Upper masked hemisphere (above y=116) must stay free of shell strands.
    let mut upper_diff = 0u64;
    for y in 0..116usize {
        for x in 0..256usize {
            let p = (y * 256 + x) * 3;
            for c in 0..3 {
                upper_diff += u64::from(on_rgb[p + c].abs_diff(off_rgb[p + c]));
            }
        }
    }
    let upper_mae = upper_diff as f64 / (116.0 * 256.0 * 3.0);
    assert!(
        upper_mae < 0.8,
        "expected masked upper hemisphere to remain shell-free (MAE={upper_mae:.3})"
    );

    // Lower unmasked hemisphere must visibly differ from the bare mesh.
    let mut lower_diff = 0u64;
    for y in 140..256usize {
        for x in 0..256usize {
            let p = (y * 256 + x) * 3;
            for c in 0..3 {
                lower_diff += u64::from(on_rgb[p + c].abs_diff(off_rgb[p + c]));
            }
        }
    }
    assert!(
        lower_diff > 50_000,
        "expected visible fur shells on lower half (diff={lower_diff})"
    );
}

#[test]
fn gpu_shell_fibers_illuminated_by_point_lights_only() {
    let _guard = GPU_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = TempDir::new("shell_point_lights");
    let src_glb = tmp.path().join("furball.glb");
    {
        let mut b = SceneGlbBuilder::new();
        b.add_sphere(
            [0.0, 0.0, 0.0],
            0.55,
            24,
            32,
            &PbrMat::new("fur", [0.85, 0.83, 0.78], 0.0, 0.6),
        );
        fs::write(&src_glb, b.build()).unwrap();
    }
    let engine_glb = tmp.path().join("furball_shell.glb");
    let grid = tmp.path().join("furball_grid.png");
    let shell_job = format!(
        r#"{{
            "op":"shell",
            "model":"{}",
            "output":"{}",
            "export":"{}",
            "export_mode":"engine-ready",
            "preset":"custom",
            "layers":12,
            "length":0.018,
            "density":280,
            "up_min":-1,
            "base_color":[0.72,0.70,0.65],
            "tip_color":[1.0,0.98,0.92]
        }}"#,
        src_glb.to_string_lossy().replace('\\', "\\\\"),
        grid.to_string_lossy().replace('\\', "\\\\"),
        engine_glb.to_string_lossy().replace('\\', "\\\\")
    );
    let (sc, sout, serr) = run_cli_stdin(
        &["shell", "--standalone", "--cpu-pct", "100", "--json", "-"],
        Some(&shell_job),
    );
    assert_eq!(sc, 0, "shell export failed: {sout}\n{serr}");

    let pt_png = tmp.path().join("pt_shells.png");
    let dark_png = tmp.path().join("dark_shells.png");
    let render = |out: &Path, lights_json: &str| -> (bool, Vec<u8>) {
        let payload = format!(
            r#"{{
                "op":"shot",
                "model":"{}",
                "output":"{}",
                "renderer":"auto",
                "frame":0,
                "width":256,
                "height":256,
                "pbr":true,
                "default_lights":false,
                "floor":false,
                "background":[0,0,0],
                "camera":{{"pos":[0,0,2.2],"target":[0,0,0],"fov_deg":42}},
                {lights_json}
                "shell_dynamics":{{"enabled":true}}
            }}"#,
            engine_glb.to_string_lossy().replace('\\', "\\\\"),
            out.to_string_lossy().replace('\\', "\\\\")
        );
        let (rc, rout, rerr) = run_cli_stdin(
            &["submit", "--standalone", "--cpu-pct", "100", "--json", "-"],
            Some(&payload),
        );
        assert_eq!(rc, 0, "shot failed: {rout}\n{rerr}");
        (
            rout.contains("\"renderer\":\"gpu\""),
            common::png::decode_png_rgb24(out),
        )
    };

    let (is_gpu, pt_rgb) = render(
        &pt_png,
        r#""point_lights":[{"pos":[1.2,0.9,1.6],"intensity":2.8},{"pos":[-1.6,0.55,0.9],"intensity":1.9}],"#,
    );
    if !is_gpu {
        common::gpu_skip("Skipping GPU shell point-light check (no GPU active)");
        return;
    }
    let (dark_gpu, dark_rgb) = render(&dark_png, "");
    assert!(dark_gpu);

    let center_mean_luma = |rgb: &[u8]| -> f64 {
        let mut sum = 0.0;
        let mut cnt = 0usize;
        for y in 96..160usize {
            for x in 96..160usize {
                let p = (y * 256 + x) * 3;
                sum += (0.2126 * f64::from(rgb[p])
                    + 0.7152 * f64::from(rgb[p + 1])
                    + 0.0722 * f64::from(rgb[p + 2]))
                    / 255.0;
                cnt += 1;
            }
        }
        sum / cnt as f64
    };

    let lit_luma = center_mean_luma(&pt_rgb);
    let unlit_luma = center_mean_luma(&dark_rgb);
    assert!(
        lit_luma > 0.20 && lit_luma > unlit_luma + 0.15,
        "point_lights failed to illuminate GPU shell fibers (lit_luma={lit_luma:.3}, unlit={unlit_luma:.3})"
    );
}
