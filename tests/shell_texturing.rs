use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};

struct TempDir(PathBuf);
impl TempDir {
    fn new(name: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let p = std::env::temp_dir().join(format!(
            "formframe_test_{name}_{}_{}",
            std::process::id(),
            nanos
        ));
        fs::create_dir_all(&p).unwrap();
        Self(p)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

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
    let script = tmp.path().join("creature.forma");
    let glb = tmp.path().join("creature.glb");
    fs::write(
        &script,
        r#"
body = sphere(0.55) | scale(1.1, 0.85, 1.35) | mat("fur_coat", color=(0.45, 0.35, 0.25))
eye = sphere(0.11) | move(0.22, 0.22, 0.62) | mat("eye", color=(0.05, 0.05, 0.06))
scene = body | add(eye)
"#,
    )
    .unwrap();

    let (fc, fout, ferr) = run_cli(&[
        "forma",
        "eval",
        "--strict",
        "--out",
        glb.to_str().unwrap(),
        script.to_str().unwrap(),
    ]);
    assert_eq!(fc, 0, "forma eval failed: {fout}\n{ferr}");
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
    let script = tmp.path().join("beast.forma");
    let src_glb = tmp.path().join("beast.glb");
    fs::write(
        &script,
        r#"
body = sphere(0.55) | scale(1.1, 0.85, 1.35) | mat("fur_coat", color=(0.45, 0.35, 0.25))
eye = sphere(0.11) | move(0.22, 0.22, 0.62) | mat("eye", color=(0.05, 0.05, 0.06))
scene = body | add(eye)
"#,
    )
    .unwrap();

    let (fc, fout, ferr) = run_cli(&[
        "forma",
        "eval",
        "--strict",
        "--out",
        src_glb.to_str().unwrap(),
        script.to_str().unwrap(),
    ]);
    assert_eq!(fc, 0, "forma eval failed: {fout}\n{ferr}");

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

#[test]
fn shot_renders_dynamic_moving_shell_fur_from_engine_ready_glb() {
    let tmp = TempDir::new("shell_dynamic_shot");
    let script = tmp.path().join("critter.forma");
    let src_glb = tmp.path().join("critter.glb");
    fs::write(
        &script,
        r#"
body = sphere(0.45) | scale(1.0, 1.1, 1.2) | mat("fur_body", color=(0.76, 0.32, 0.12))
eye = sphere(0.08) | move(0.16, -0.38, 0.16) | mat("eye", color=(0.04, 0.04, 0.05))
scene = body | add(eye)
"#,
    )
    .unwrap();

    let (fc, fout, ferr) = run_cli(&[
        "forma",
        "eval",
        "--strict",
        "--out",
        src_glb.to_str().unwrap(),
        script.to_str().unwrap(),
    ]);
    assert_eq!(fc, 0, "forma eval failed: {fout}\n{ferr}");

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
