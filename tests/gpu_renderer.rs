use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Instant,
};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_formframe")
}

struct TempDir(PathBuf);
impl TempDir {
    fn new(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!(
            "formframe_{name}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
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

fn run_json(job: &str) -> String {
    let mut child = Command::new(bin())
        .args(["submit", "--standalone", "--json", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(job.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(
        out.status.success(),
        "formframe failed:\nstdout: {stdout}\nstderr: {stderr}"
    );
    stdout
}

fn build_test_scene(dir: &Path) -> PathBuf {
    let glb = dir.join("scene.glb");
    let src_forma = r#"
pedestal = cyl(0.55, 0.14) | move(0, 0.07, 0) | mat("stone", color=(0.35, 0.36, 0.40), metallic=0.0, roughness=0.8)
body = box(0.32, 0.85, 0.24) | bevel(sharp, 0.02) | move(0, 0.56, 0) | mat("armor", color=(0.72, 0.74, 0.78), metallic=0.85, roughness=0.28)
blade = box(0.06, 0.92, 0.03) | move(0.34, 0.92, 0.1) | mat("steel", color=(0.82, 0.86, 0.94), metallic=0.95, roughness=0.18)
s = pedestal | add(body) | add(blade)
"#;
    let forma_job = format!(
        r#"{{"op":"forma","args":["eval","--strict","--out","{}","-"],"stdin":{}}}"#,
        glb.to_string_lossy().replace('\\', "\\\\"),
        json_quote(src_forma)
    );
    run_json(&forma_job);
    glb
}

fn json_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn decode_png_rgb24(path: &Path) -> Vec<u8> {
    let out = Command::new("ffmpeg")
        .args(["-nostdin", "-v", "error", "-i"])
        .arg(path)
        .args(["-f", "rawvideo", "-pix_fmt", "rgb24", "pipe:1"])
        .output()
        .unwrap();
    assert!(out.status.success(), "ffmpeg decode failed for {:?}", path);
    out.stdout
}

fn extract_str<'a>(json: &'a str, key: &str) -> Option<&'a str> {
    let pat = format!("\"{key}\":\"");
    let idx = json.find(&pat)? + pat.len();
    let end = json[idx..].find('"')?;
    Some(&json[idx..idx + end])
}

fn extract_num(json: &str, key: &str) -> Option<f64> {
    let pat = format!("\"{key}\":");
    let idx = json.find(&pat)? + pat.len();
    let rest = json[idx..].trim_start();
    let len = rest
        .find(|c: char| {
            !c.is_ascii_digit() && c != '.' && c != '-' && c != 'e' && c != 'E' && c != '+'
        })
        .unwrap_or(rest.len());
    rest[..len].parse().ok()
}

#[test]
fn explicit_cpu_and_auto_default_renderer_modes() {
    let tmp = TempDir::new("gpu_modes");
    let model = build_test_scene(tmp.path());
    let model_s = model.to_string_lossy().replace('\\', "\\\\");
    let out = |name: &str| {
        tmp.path()
            .join(name)
            .to_string_lossy()
            .replace('\\', "\\\\")
    };

    // Explicit cpu stays the deterministic 0-VRAM path.
    let cpu_out = run_json(&format!(
        r#"{{"op":"shot","model":"{model_s}","renderer":"cpu","frame":0,"width":160,"height":160,"output":"{}"}}"#,
        out("cpu.png")
    ));
    assert_eq!(extract_str(&cpu_out, "renderer"), Some("cpu"));
    assert_eq!(
        extract_num(&cpu_out, "gpu_dedicated_sample_peak_bytes"),
        Some(0.0)
    );
    assert!(extract_str(&cpu_out, "renderer_fallback").is_none());

    // Omitted renderer means auto: GPU when available, otherwise CPU with a fallback reason.
    let default_out = run_json(&format!(
        r#"{{"op":"shot","model":"{model_s}","frame":0,"width":160,"height":160,"output":"{}"}}"#,
        out("default.png")
    ));
    let used = extract_str(&default_out, "renderer").unwrap();
    let fb = extract_str(&default_out, "renderer_fallback");
    eprintln!("default renderer resolved -> renderer={used}, fallback={fb:?}");
    match used {
        "gpu" => assert!(extract_str(&default_out, "gpu_device").is_some()),
        "cpu" => assert!(fb.is_some(), "auto CPU fallback must report renderer_fallback"),
        other => panic!("unexpected renderer {other}"),
    }

    // Host-independent proof that the default is auto, not cpu: diagnostic passes force the
    // CPU path and only report renderer_fallback when GPU was requested.
    let diag_out = run_json(&format!(
        r#"{{"op":"shot","model":"{model_s}","frame":0,"width":96,"height":96,"passes":["rgb","zebra"],"output":"{}"}}"#,
        out("diag.png")
    ));
    assert_eq!(extract_str(&diag_out, "renderer"), Some("cpu"));
    assert!(extract_str(&diag_out, "renderer_fallback").is_some());

    // --renderer cpu on the CLI overrides the auto default.
    let mut child = Command::new(bin())
        .args(["submit", "--standalone", "--renderer", "cpu", "--json", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(
            format!(
                r#"{{"op":"shot","model":"{model_s}","frame":0,"width":96,"height":96,"passes":["rgb","zebra"],"output":"{}"}}"#,
                out("cli_cpu.png")
            )
            .as_bytes(),
        )
        .unwrap();
    let cli = child.wait_with_output().unwrap();
    assert!(cli.status.success());
    let cli_out = String::from_utf8_lossy(&cli.stdout);
    assert_eq!(extract_str(&cli_out, "renderer"), Some("cpu"));
    assert!(extract_str(&cli_out, "renderer_fallback").is_none());
}

#[test]
fn concurrent_default_renderer_shots_never_fail() {
    // Parallel shots share one GL worker; auto must serialize or fall back, never error.
    let tmp = TempDir::new("gpu_concurrent");
    let model = build_test_scene(tmp.path());
    let model_s = model.to_string_lossy().replace('\\', "\\\\");
    let root = tmp.path().join("batch").to_string_lossy().replace('\\', "\\\\");
    let actions: Vec<String> = [0, 45, 90, 135]
        .iter()
        .map(|yaw| {
            format!(
                r#"{{"name":"v{yaw}","version":"v1","steps":[{{"op":"shot","id":"seq","model":"{model_s}","width":96,"height":96,"start_frame":0,"end_frame":11,"format":"png_seq","quality":"fast","passes":["rgb"],"camera":{{"yaw_deg":{yaw}}}}}]}}"#
            )
        })
        .collect();
    let job = format!(
        r#"{{"op":"batch","root_dir":"{root}","max_parallel":4,"actions":[{}]}}"#,
        actions.join(",")
    );
    let mut child = Command::new(bin())
        .args(["submit", "--standalone", "--renders", "4", "--json", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(job.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{stdout}");
    assert_eq!(stdout.matches(r#""status":"executed""#).count(), 4, "{stdout}");
}

#[test]
fn gpu_matches_cpu_visual_parity() {
    let tmp = TempDir::new("gpu_parity");
    let model = build_test_scene(tmp.path());
    let model_s = model.to_string_lossy().replace('\\', "\\\\");

    let probe_png = tmp.path().join("probe.png");
    let probe_out = run_json(&format!(
        r#"{{"op":"shot","model":"{model_s}","renderer":"auto","frame":0,"width":128,"height":128,"output":"{}"}}"#,
        probe_png.to_string_lossy().replace('\\', "\\\\")
    ));
    if extract_str(&probe_out, "renderer") != Some("gpu") {
        eprintln!("Skipping hardware GPU parity test (no hardware OpenGL GPU active)");
        return;
    }

    let make_job = |renderer: &str, stem: &str| {
        let out_p = tmp.path().join(format!("{stem}.png"));
        format!(
            r#"{{
                "op":"shot",
                "model":"{model_s}",
                "renderer":"{renderer}",
                "frame":15,
                "width":256,
                "height":256,
                "quality":"high",
                "lighting":"dramatic",
                "tonemap_mode":"agx",
                "floor":true,
                "material_overrides":[
                    {{"match":"*armor*","preset":"painted_steel"}},
                    {{"match":"*stone*","preset":"concrete_dry"}}
                ],
                "point_lights":[
                    {{"id":"rim_l","pos":[1.4,1.3,1.2],"color":[0.4,0.8,1.0],"intensity":2.2,"range":4.5,"cast_shadows":true,"shadow_size":256}}
                ],
                "bloom":{{"threshold":1.0,"intensity":0.4,"radius":8}},
                "vfx_particles":[
                    {{"kind":"smoke","pos":[0.2,0.5,0.2],"t0":0.0,"life_s":2.0,"count":6,"seed":7}}
                ],
                "passes":["rgb","alpha","depth","normal","mask"],
                "output":"{}"
            }}"#,
            out_p.to_string_lossy().replace('\\', "\\\\")
        )
    };

    run_json(&make_job("cpu", "cpu"));
    run_json(&make_job("gpu", "gpu"));

    let cpu_rgb = decode_png_rgb24(&tmp.path().join("cpu.png"));
    let gpu_rgb = decode_png_rgb24(&tmp.path().join("gpu.png"));
    assert_eq!(cpu_rgb.len(), gpu_rgb.len());
    let mae_rgb: f64 = cpu_rgb
        .iter()
        .zip(&gpu_rgb)
        .map(|(&a, &b)| (a as f64 - b as f64).abs())
        .sum::<f64>()
        / cpu_rgb.len() as f64;
    eprintln!("CPU vs GPU parity RGB MAE: {mae_rgb:.2} / 255");
    assert!(
        mae_rgb < 18.0,
        "CPU vs GPU RGB parity diverged too far: MAE = {mae_rgb:.2}"
    );

    let cpu_mask = decode_png_rgb24(&tmp.path().join("cpu_mask.png"));
    let gpu_mask = decode_png_rgb24(&tmp.path().join("gpu_mask.png"));
    let mask_diff_frac = cpu_mask
        .as_chunks::<3>()
        .0
        .iter()
        .zip(gpu_mask.as_chunks::<3>().0)
        .filter(|(a, b)| a != b)
        .count() as f64
        / (256.0 * 256.0);
    eprintln!("CPU vs GPU mask edge diff fraction: {:.4}", mask_diff_frac);
    assert!(
        mask_diff_frac < 0.04,
        "mask rasterization mismatch: {mask_diff_frac}"
    );
}

#[test]
fn gpu_540x960_video_benchmark() {
    let tmp = TempDir::new("gpu_bench");
    let model = build_test_scene(tmp.path());
    let model_s = model.to_string_lossy().replace('\\', "\\\\");

    let probe_png = tmp.path().join("probe.png");
    let probe_out = run_json(&format!(
        r#"{{"op":"shot","model":"{model_s}","renderer":"auto","frame":0,"width":128,"height":128,"output":"{}"}}"#,
        probe_png.to_string_lossy().replace('\\', "\\\\")
    ));
    let has_gpu = extract_str(&probe_out, "renderer") == Some("gpu");

    let make_video_job = |renderer: &str, mp4: &Path| {
        format!(
            r#"{{
                "op":"shot",
                "model":"{model_s}",
                "renderer":"{renderer}",
                "start_frame":0,
                "end_frame":119,
                "fps":30,
                "width":540,
                "height":960,
                "quality":"high",
                "lighting":"dramatic",
                "tonemap_mode":"agx",
                "floor":true,
                "camera_keys":[
                    {{"frame":0,"pos":[1.8,1.2,2.4],"target":[0,0.6,0],"fov_deg":38}},
                    {{"frame":119,"pos":[-1.8,1.3,2.2],"target":[0,0.6,0],"fov_deg":36}}
                ],
                "point_lights":[
                    {{"id":"key_p","pos":[1.2,1.5,1.3],"color":[0.4,0.8,1.0],"intensity":2.0,"range":4.5,"cast_shadows":true,"shadow_size":256}}
                ],
                "bloom":{{"threshold":1.0,"intensity":0.35,"radius":8}},
                "vfx_particles":[
                    {{"kind":"sparks","pos":[0.0,0.8,0.0],"t0":0.1,"life_s":2.5,"count":12,"seed":5}}
                ],
                "output":"{}"
            }}"#,
            mp4.to_string_lossy().replace('\\', "\\\\")
        )
    };

    let cpu_mp4 = tmp.path().join("bench_cpu.mp4");
    let t_cpu0 = Instant::now();
    let cpu_res = run_json(&make_video_job("cpu", &cpu_mp4));
    let cpu_s = t_cpu0.elapsed().as_secs_f64();
    assert_eq!(extract_str(&cpu_res, "renderer"), Some("cpu"));
    assert_eq!(extract_num(&cpu_res, "frames"), Some(120.0));

    if !has_gpu {
        eprintln!("CPU 540x960x120 = {cpu_s:.3}s (GPU benchmark skipped on headless CI)");
        return;
    }

    let gpu_mp4 = tmp.path().join("bench_gpu.mp4");
    let t_gpu0 = Instant::now();
    let gpu_res = run_json(&make_video_job("gpu", &gpu_mp4));
    let gpu_s = t_gpu0.elapsed().as_secs_f64();
    assert_eq!(extract_str(&gpu_res, "renderer"), Some("gpu"));
    assert_eq!(extract_num(&gpu_res, "frames"), Some(120.0));
    let enc = extract_str(&gpu_res, "encoder").unwrap_or("unknown");
    let dev = extract_str(&gpu_res, "gpu_device").unwrap_or("unknown");
    let vram = extract_num(&gpu_res, "gpu_dedicated_sample_peak_bytes");
    let speedup = cpu_s / gpu_s.max(1e-4);
    eprintln!(
        "540x960x120 MP4 Benchmark -> CPU: {cpu_s:.3}s | GPU ({dev}, {enc}): {gpu_s:.3}s | Speedup: {speedup:.2}x | Sampled VRAM: {vram:?}"
    );
    assert!(
        gpu_mp4.exists() && fs::metadata(&gpu_mp4).unwrap().len() > 1000,
        "GPU MP4 output missing or empty"
    );
    assert!(
        speedup > 1.3,
        "expected significant GPU speedup over CPU (got {speedup:.2}x: cpu={cpu_s:.3}s, gpu={gpu_s:.3}s)"
    );
}

#[test]
fn gpu_near_plane_spanning_corridor_not_clipped() {
    let tmp = TempDir::new("gpu_near_clip");
    let glb = tmp.path().join("corridor.glb");
    let src_forma = r#"
floor = box(3.2, 60.0, 0.2, at=(0.0, 20.0, -0.1)) | mat("floor_mat", color=(0.55, 0.58, 0.62), roughness=0.8)
wall_l = box(0.2, 60.0, 3.0, at=(-1.7, 20.0, 1.5)) | mat("wall_l_mat", color=(0.75, 0.72, 0.64), roughness=0.85)
wall_r = box(0.2, 60.0, 3.0, at=(1.7, 20.0, 1.5)) | mat("wall_r_mat", color=(0.68, 0.76, 0.70), roughness=0.85)
ceiling = box(3.2, 60.0, 0.2, at=(0.0, 20.0, 3.1)) | mat("ceil_mat", color=(0.62, 0.64, 0.68), roughness=0.9)
s = floor | add(wall_l) | add(wall_r) | add(ceiling)
"#;
    let forma_job = format!(
        r#"{{"op":"forma","args":["eval","--strict","--out","{}","-"],"stdin":{}}}"#,
        glb.to_string_lossy().replace('\\', "\\\\"),
        json_quote(src_forma)
    );
    run_json(&forma_job);
    let model_s = glb.to_string_lossy().replace('\\', "\\\\");

    let probe_png = tmp.path().join("probe.png");
    let probe_out = run_json(&format!(
        r#"{{"op":"shot","model":"{model_s}","renderer":"auto","frame":0,"width":64,"height":64,"output":"{}"}}"#,
        probe_png.to_string_lossy().replace('\\', "\\\\")
    ));
    if extract_str(&probe_out, "renderer") != Some("gpu") {
        eprintln!("Skipping GPU near-plane clipping test (no hardware OpenGL GPU active)");
        return;
    }

    let make_job = |renderer: &str, stem: &str| {
        let out_p = tmp.path().join(format!("{stem}.png"));
        format!(
            r#"{{
                "op":"shot",
                "model":"{model_s}",
                "renderer":"{renderer}",
                "frame":0,
                "width":160,
                "height":120,
                "floor":false,
                "background":[0,0,0],
                "camera":{{"pos":[0.0,1.4,-5.0],"target":[0.0,1.4,-30.0],"fov_deg":50}},
                "point_lights":[
                    {{"id":"corridor_l1","pos":[0.0,2.4,-14.0],"color":[1.0,0.95,0.85],"intensity":14.0,"range":35.0}}
                ],
                "output":"{}"
            }}"#,
            out_p.to_string_lossy().replace('\\', "\\\\")
        )
    };

    run_json(&make_job("cpu", "cpu"));
    run_json(&make_job("gpu", "gpu"));

    let cpu_rgb = decode_png_rgb24(&tmp.path().join("cpu.png"));
    let gpu_rgb = decode_png_rgb24(&tmp.path().join("gpu.png"));
    assert_eq!(cpu_rgb.len(), gpu_rgb.len());

    let gpu_nonblack = gpu_rgb
        .as_chunks::<3>()
        .0
        .iter()
        .filter(|px| px[0] > 10 || px[1] > 10 || px[2] > 10)
        .count() as f64
        / (160.0 * 120.0);
    let mae_rgb: f64 = cpu_rgb
        .iter()
        .zip(&gpu_rgb)
        .map(|(&a, &b)| (a as f64 - b as f64).abs())
        .sum::<f64>()
        / cpu_rgb.len() as f64;
    eprintln!(
        "Near-plane spanning corridor -> GPU non-black: {:.1}%, CPU vs GPU MAE: {mae_rgb:.2} / 255",
        gpu_nonblack * 100.0
    );
    assert!(
        gpu_nonblack > 0.70,
        "corridor geometry spanning camera plane clipped on GPU (non-black ratio={gpu_nonblack:.3})"
    );
    assert!(
        mae_rgb < 25.0,
        "corridor CPU vs GPU parity diverged: MAE = {mae_rgb:.2}"
    );
}
