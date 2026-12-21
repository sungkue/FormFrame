mod common;
use common::{
    TempDir, bin, esc_path, extract_str,
    fixtures::build_action_gltf,
    glb::{PbrMat, SceneGlbBuilder, build_glb, push_f32, push_pad4, push_u16},
    mae_rgb,
    png::{decode_png_rgb24, decode_stored_png_rgb, write_png_rgba},
    run_cli, run_json,
};

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Instant,
};

fn build_test_scene(dir: &Path) -> PathBuf {
    let glb = dir.join("scene.glb");
    let mut b = SceneGlbBuilder::new();
    b.add_cylinder(
        [0.0, 0.07, 0.0],
        0.55,
        0.14,
        24,
        &PbrMat::new("stone", [0.35, 0.36, 0.40], 0.0, 0.8),
    );
    b.add_box(
        [0.0, 0.56, 0.0],
        [0.32, 0.85, 0.24],
        &PbrMat::new("armor", [0.72, 0.74, 0.78], 0.85, 0.28),
    );
    b.add_box(
        [0.34, 0.92, -0.1],
        [0.06, 0.92, 0.03],
        &PbrMat::new("steel", [0.82, 0.86, 0.94], 0.95, 0.18),
    );
    fs::write(&glb, b.build()).unwrap();
    glb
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
    let _guard = GPU_BENCH_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = TempDir::new("gpu_modes");
    let model = build_test_scene(tmp.path());
    let model_s = model.to_string_lossy().replace('\\', "\\\\");
    let out = |name: &str| {
        tmp.path()
            .join(name)
            .to_string_lossy()
            .replace('\\', "\\\\")
    };

    // A different suite can already own a shared server started with --renderer cpu.
    let daemon = common::TestDaemon::start(None);
    let run_json = |job: &str| {
        let output = daemon.submit(job, None);
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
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
        "cpu" => assert!(
            fb.is_some(),
            "auto CPU fallback must report renderer_fallback"
        ),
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
    let cli = daemon.submit_with(
        &format!(
            r#"{{"op":"shot","model":"{model_s}","frame":0,"width":96,"height":96,"passes":["rgb","zebra"],"output":"{}"}}"#,
            out("cli_cpu.png")
        ), None, &["--renderer", "cpu"]);
    assert!(cli.status.success());
    let cli_out = String::from_utf8_lossy(&cli.stdout);
    assert_eq!(extract_str(&cli_out, "renderer"), Some("cpu"));
    assert!(extract_str(&cli_out, "renderer_fallback").is_none());
}

#[test]
fn concurrent_default_renderer_sequences_wait_for_the_gpu() {
    let _guard = GPU_BENCH_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    // Parallel shots share one GL worker; an auto sequence waits its turn, it neither errors nor
    // drops to the far slower CPU path because another shot holds the GPU.
    let tmp = TempDir::new("gpu_concurrent");
    let model = build_test_scene(tmp.path());
    let model_s = model.to_string_lossy().replace('\\', "\\\\");
    let root = tmp
        .path()
        .join("batch")
        .to_string_lossy()
        .replace('\\', "\\\\");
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
    assert_eq!(
        stdout.matches(r#""status":"executed""#).count(),
        4,
        "{stdout}"
    );
    for yaw in [0, 45, 90, 135] {
        let receipt = tmp
            .path()
            .join(format!("batch/v{yaw}/v1/steps/seq.receipt.json"));
        let receipt = fs::read_to_string(receipt).unwrap();
        assert!(!receipt.contains("GPU busy"), "{receipt}");
    }
}

#[test]
fn gpu_matches_cpu_visual_parity() {
    let _guard = GPU_BENCH_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = TempDir::new("gpu_parity");
    let model = build_test_scene(tmp.path());
    let model_s = model.to_string_lossy().replace('\\', "\\\\");

    let probe_png = tmp.path().join("probe.png");
    let probe_out = run_json(&format!(
        r#"{{"op":"shot","model":"{model_s}","renderer":"auto","frame":0,"width":128,"height":128,"output":"{}"}}"#,
        probe_png.to_string_lossy().replace('\\', "\\\\")
    ));
    if extract_str(&probe_out, "renderer") != Some("gpu") {
        common::gpu_skip("Skipping hardware GPU parity test (no hardware OpenGL GPU active)");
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

    let cpu_normal = decode_png_rgb24(&tmp.path().join("cpu_normal.png"));
    let gpu_normal = decode_png_rgb24(&tmp.path().join("gpu_normal.png"));
    let mae_normal = common::mae_rgb(&cpu_normal, &gpu_normal);
    eprintln!("CPU vs GPU parity normal AOV MAE: {mae_normal:.2} / 255");
    assert!(
        mae_normal < 8.0,
        "CPU vs GPU normal AOV parity diverged too far: MAE = {mae_normal:.2}"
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

static GPU_BENCH_GUARD: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn gpu_540x960_video_benchmark() {
    let _guard = GPU_BENCH_GUARD.lock().unwrap_or_else(|e| e.into_inner());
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
        common::gpu_skip(format!(
            "CPU 540x960x120 = {cpu_s:.3}s (GPU benchmark skipped on headless CI)"
        ));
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
    let _guard = GPU_BENCH_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = TempDir::new("gpu_near_clip");
    let glb = tmp.path().join("corridor.glb");
    let mut b = SceneGlbBuilder::new();
    // Z-up (x, y, z) maps to glTF Y-up (x, z, -y)
    b.add_box(
        [0.0, -0.1, -20.0],
        [3.2, 0.2, 60.0],
        &PbrMat::new("floor_mat", [0.55, 0.58, 0.62], 0.0, 0.8),
    );
    b.add_box(
        [-1.7, 1.5, -20.0],
        [0.2, 3.0, 60.0],
        &PbrMat::new("wall_l_mat", [0.75, 0.72, 0.64], 0.0, 0.85),
    );
    b.add_box(
        [1.7, 1.5, -20.0],
        [0.2, 3.0, 60.0],
        &PbrMat::new("wall_r_mat", [0.68, 0.76, 0.70], 0.0, 0.85),
    );
    b.add_box(
        [0.0, 3.1, -20.0],
        [3.2, 0.2, 60.0],
        &PbrMat::new("ceil_mat", [0.62, 0.64, 0.68], 0.0, 0.9),
    );
    fs::write(&glb, b.build()).unwrap();
    let model_s = glb.to_string_lossy().replace('\\', "\\\\");

    let probe_png = tmp.path().join("probe.png");
    let probe_out = run_json(&format!(
        r#"{{"op":"shot","model":"{model_s}","renderer":"auto","frame":0,"width":64,"height":64,"output":"{}"}}"#,
        probe_png.to_string_lossy().replace('\\', "\\\\")
    ));
    if extract_str(&probe_out, "renderer") != Some("gpu") {
        common::gpu_skip("Skipping GPU near-plane clipping test (no hardware OpenGL GPU active)");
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

fn run_json_no_autotune(job: &str) -> String {
    let out = run_cli(
        &["submit", "--standalone", "--no-autotune", "--json", "-"],
        Some(job),
        None,
    );
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(
        out.status.success(),
        "formframe failed:\nstdout: {stdout}\nstderr: {stderr}"
    );
    stdout
}

fn build_normal_mapped_panel_glb(dir: &Path) -> PathBuf {
    let mut rgba = Vec::with_capacity(32 * 32 * 4);
    for _y in 0..32 {
        for x in 0..32 {
            if x < 16 {
                rgba.extend_from_slice(&[204, 191, 207, 255]);
            } else {
                rgba.extend_from_slice(&[51, 64, 207, 255]);
            }
        }
    }
    let norm_png = dir.join("norm_src.png");
    write_png_rgba(&norm_png, 32, 32, &rgba);
    let png_bytes = fs::read(&norm_png).unwrap();

    let mut bin = Vec::new();
    let p_bv = push_f32(
        &mut bin,
        &[-0.8, 0.1, 0.0, 0.8, 0.1, 0.0, 0.8, 1.7, 0.0, -0.8, 1.7, 0.0],
    );
    let n_bv = push_f32(
        &mut bin,
        &[0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0],
    );
    let u_bv = push_f32(&mut bin, &[0.0, 1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0]);
    let i_bv = push_u16(&mut bin, &[0, 1, 2, 0, 2, 3]);
    let img_off = push_pad4(&mut bin);
    bin.extend_from_slice(&png_bytes);
    let img_len = png_bytes.len();
    push_pad4(&mut bin);

    let doc = format!(
        r#"{{
            "asset":{{"version":"2.0"}},
            "scene":0,
            "scenes":[{{"nodes":[0]}}],
            "nodes":[{{"name":"NormalPanel","mesh":0}}],
            "buffers":[{{"byteLength":{}}}],
            "bufferViews":[
                {{"buffer":0,"byteOffset":{},"byteLength":{}}},
                {{"buffer":0,"byteOffset":{},"byteLength":{}}},
                {{"buffer":0,"byteOffset":{},"byteLength":{}}},
                {{"buffer":0,"byteOffset":{},"byteLength":{}}},
                {{"buffer":0,"byteOffset":{},"byteLength":{}}}
            ],
            "accessors":[
                {{"bufferView":0,"componentType":5126,"count":4,"type":"VEC3","min":[-0.8,0.1,0.0],"max":[0.8,1.7,0.0]}},
                {{"bufferView":1,"componentType":5126,"count":4,"type":"VEC3"}},
                {{"bufferView":2,"componentType":5126,"count":4,"type":"VEC2"}},
                {{"bufferView":3,"componentType":5123,"count":6,"type":"SCALAR"}}
            ],
            "images":[{{"bufferView":4,"mimeType":"image/png"}}],
            "textures":[{{"source":0}}],
            "materials":[{{
                "name":"BumpyWall",
                "normalTexture":{{"index":0,"scale":1.0}},
                "pbrMetallicRoughness":{{"baseColorFactor":[0.74,0.76,0.80,1.0],"metallicFactor":0.1,"roughnessFactor":0.42}}
            }}],
            "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0,"NORMAL":1,"TEXCOORD_0":2}},"indices":3,"material":0}}]}}]
        }}"#,
        bin.len(),
        p_bv.0,
        p_bv.1,
        n_bv.0,
        n_bv.1,
        u_bv.0,
        u_bv.1,
        i_bv.0,
        i_bv.1,
        img_off,
        img_len,
    );

    let glb = dir.join("normal_panel.glb");
    fs::write(&glb, build_glb(&doc, &bin)).unwrap();
    glb
}

#[test]
fn normal_mapped_grazing_surface_faces_view_in_normal_pass() {
    let _guard = GPU_BENCH_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = TempDir::new("grazing_normal");
    let model = build_normal_mapped_panel_glb(tmp.path());
    for renderer in ["cpu", "auto"] {
        let output = tmp.path().join(format!("{renderer}.png"));
        let receipt = run_json_no_autotune(&format!(
            r#"{{"op":"shot","model":"{}","renderer":"{renderer}","frame":0,"width":160,"height":160,"floor":false,"shadows":false,"camera":{{"pos":[2.5,0.9,0.3],"target":[0.0,0.9,0.0],"fov_deg":55}},"passes":["rgb","normal"],"output":"{}"}}"#,
            esc_path(&model),
            esc_path(&output)
        ));
        eprintln!(
            "grazing normal renderer: {:?}",
            extract_str(&receipt, "renderer")
        );
        let normals = decode_png_rgb24(&tmp.path().join(format!("{renderer}_normal.png")));
        let focal = 80.0 / (55.0_f64.to_radians() * 0.5).tan();
        let mut visible = 0;
        let mut backwards = 0;
        for (i, p) in normals.as_chunks::<3>().0.iter().enumerate() {
            if *p == [0, 0, 0] {
                continue;
            }
            visible += 1;
            let x = (80.0 - (i % 160) as f64 - 0.5) / focal;
            let y = ((i / 160) as f64 + 0.5 - 80.0) / focal;
            let n = [p[0], p[1], p[2]].map(|c| c as f64 / 127.5 - 1.0);
            let dot = (n[0] * x + n[1] * y + n[2]) / (x * x + y * y + 1.0).sqrt();
            if dot < -0.02 {
                backwards += 1;
            }
        }
        assert!(
            visible > 100,
            "surface did not cover enough pixels: {visible}"
        );
        assert_eq!(
            backwards, 0,
            "{renderer}: {backwards} normals face away from the viewer"
        );
    }
}

#[test]
fn gpu_issue_15_exposure_normal_shadow_and_ortho_ghost_parity() {
    let _guard = GPU_BENCH_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = TempDir::new("gpu_issue_15");
    let model = build_test_scene(tmp.path());
    let model_s = esc_path(&model);

    let probe_png = tmp.path().join("probe.png");
    let probe_out = run_json_no_autotune(&format!(
        r#"{{"op":"shot","model":"{model_s}","renderer":"auto","frame":0,"width":64,"height":64,"output":"{}"}}"#,
        esc_path(&probe_png)
    ));
    if extract_str(&probe_out, "renderer") != Some("gpu") {
        common::gpu_skip("Skipping GPU Issue #15 parity test (no hardware OpenGL GPU active)");
        return;
    }

    // 15a. Bloom + halation + anamorphic streaks/ghosts exposure scaling parity
    let render_exp = |renderer: &str, exp: f64, tag: &str| -> Vec<u8> {
        let out_p = tmp.path().join(format!("{renderer}_{tag}.png"));
        run_json_no_autotune(&format!(
            r#"{{
                "op":"shot",
                "model":"{model_s}",
                "renderer":"{renderer}",
                "frame":0,
                "width":160,
                "height":120,
                "quality":"high",
                "lighting":"dramatic",
                "tonemap_mode":"agx",
                "exposure":{exp},
                "floor":true,
                "background":[8,10,14],
                "point_lights":[
                    {{"id":"hot","pos":[0.5,1.2,1.1],"color":[1.0,0.88,0.65],"intensity":6.5,"range":5.0}}
                ],
                "bloom":{{"threshold":0.85,"intensity":0.45,"radius":8}},
                "lens":{{"halation":0.55,"anamorphic_streaks":0.5,"anamorphic_ghosts":0.18}},
                "output":"{}"
            }}"#,
            esc_path(&out_p)
        ));
        decode_png_rgb24(&out_p)
    };
    let cpu_exp_lo = render_exp("cpu", 0.45, "exp_lo");
    let gpu_exp_lo = render_exp("gpu", 0.45, "exp_lo");
    let cpu_exp_hi = render_exp("cpu", 2.20, "exp_hi");
    let gpu_exp_hi = render_exp("gpu", 2.20, "exp_hi");

    let mean_luma =
        |buf: &[u8]| -> f64 { buf.iter().map(|&v| v as f64).sum::<f64>() / buf.len() as f64 };
    let gpu_lo_mean = mean_luma(&gpu_exp_lo);
    let gpu_hi_mean = mean_luma(&gpu_exp_hi);
    let mae_exp_lo = mae_rgb(&cpu_exp_lo, &gpu_exp_lo);
    let mae_exp_hi = mae_rgb(&cpu_exp_hi, &gpu_exp_hi);
    eprintln!(
        "15a exposure scaling -> GPU mean(0.45)={gpu_lo_mean:.2}, mean(2.20)={gpu_hi_mean:.2}, MAE lo={mae_exp_lo:.2}, hi={mae_exp_hi:.2}"
    );
    assert!(
        gpu_hi_mean > gpu_lo_mean * 1.25,
        "GPU bloom/halation/streaks skipped exposure scaling: lo={gpu_lo_mean:.2}, hi={gpu_hi_mean:.2}"
    );
    assert!(
        mae_exp_lo < 14.0 && mae_exp_hi < 14.0,
        "15a CPU vs GPU exposure parity diverged: lo={mae_exp_lo:.2}, hi={mae_exp_hi:.2}"
    );

    // 15b. Normal-mapped surface shading + normal AOV parity
    let nm_glb = build_normal_mapped_panel_glb(tmp.path());
    let nm_s = esc_path(&nm_glb);
    for renderer in ["cpu", "gpu"] {
        let out_p = tmp.path().join(format!("{renderer}_nm.png"));
        run_json_no_autotune(&format!(
            r#"{{
                "op":"shot",
                "model":"{nm_s}",
                "renderer":"{renderer}",
                "frame":0,
                "width":160,
                "height":160,
                "quality":"high",
                "lighting":"dramatic",
                "tonemap_mode":"agx",
                "floor":false,
                "background":[10,12,16],
                "camera":{{"pos":[0.0,0.9,2.5],"target":[0.0,0.9,0.0],"fov_deg":45}},
                "point_lights":[
                    {{"id":"side","pos":[1.4,1.7,1.3],"color":[1.0,0.95,0.88],"intensity":5.0,"range":6.0}}
                ],
                "passes":["rgb","normal"],
                "output":"{}"
            }}"#,
            esc_path(&out_p)
        ));
    }
    let cpu_nm_rgb = decode_png_rgb24(&tmp.path().join("cpu_nm.png"));
    let gpu_nm_rgb = decode_png_rgb24(&tmp.path().join("gpu_nm.png"));
    let cpu_nm_norm = decode_png_rgb24(&tmp.path().join("cpu_nm_normal.png"));
    let gpu_nm_norm = decode_png_rgb24(&tmp.path().join("gpu_nm_normal.png"));
    let mae_nm_rgb = mae_rgb(&cpu_nm_rgb, &gpu_nm_rgb);
    let mae_nm_norm = mae_rgb(&cpu_nm_norm, &gpu_nm_norm);
    eprintln!("15b normal-map parity -> RGB MAE={mae_nm_rgb:.2}, Normal AOV MAE={mae_nm_norm:.2}");
    assert!(
        mae_nm_norm < 8.0,
        "15b normal-mapped normal AOV diverged: MAE={mae_nm_norm:.2}"
    );
    assert!(
        mae_nm_rgb < 12.0,
        "15b normal-mapped RGB shading diverged: MAE={mae_nm_rgb:.2}"
    );

    // 15c. Shadow-casting local light receiver parity
    let sh_glb = tmp.path().join("shadow_recv.glb");
    {
        let mut sb = SceneGlbBuilder::new();
        sb.add_box(
            [0.0, -0.05, 0.0],
            [3.4, 0.10, 3.4],
            &PbrMat::new("recv_floor", [0.76, 0.77, 0.80], 0.0, 0.72),
        );
        sb.add_box(
            [0.0, 0.85, -1.1],
            [3.4, 1.8, 0.12],
            &PbrMat::new("recv_wall", [0.76, 0.77, 0.80], 0.0, 0.72),
        );
        sb.add_box(
            [0.32, 0.55, 0.22],
            [0.34, 1.1, 0.34],
            &PbrMat::new("pillar", [0.52, 0.56, 0.64], 0.1, 0.55),
        );
        fs::write(&sh_glb, sb.build()).unwrap();
    }
    let sh_s = esc_path(&sh_glb);
    for renderer in ["cpu", "gpu"] {
        let out_p = tmp.path().join(format!("{renderer}_sh.png"));
        run_json_no_autotune(&format!(
            r#"{{
                "op":"shot",
                "model":"{sh_s}",
                "renderer":"{renderer}",
                "frame":0,
                "width":192,
                "height":192,
                "quality":"high",
                "lighting":"dramatic",
                "tonemap_mode":"agx",
                "exposure":0.9,
                "floor":false,
                "background":[8,10,14],
                "camera":{{"pos":[-0.9,1.5,2.4],"target":[0.0,0.45,-0.2],"fov_deg":46}},
                "point_lights":[
                    {{"id":"local_caster","pos":[1.25,1.1,1.05],"color":[1.0,0.92,0.80],"intensity":6.5,"range":6.5,"cast_shadows":true,"shadow_size":256}}
                ],
                "output":"{}"
            }}"#,
            esc_path(&out_p)
        ));
    }
    let cpu_sh = decode_png_rgb24(&tmp.path().join("cpu_sh.png"));
    let gpu_sh = decode_png_rgb24(&tmp.path().join("gpu_sh.png"));
    let mae_sh = mae_rgb(&cpu_sh, &gpu_sh);
    eprintln!("15c local shadow receiver parity -> RGB MAE={mae_sh:.2}");
    assert!(
        mae_sh < 14.0,
        "15c local shadow receiver parity diverged: MAE={mae_sh:.2}"
    );

    // 15d. Orthographic camera ghost_trail parity in front of opaque geometry
    build_action_gltf(tmp.path(), "ortho_hero", [0.75, 0.45, 0.35, 1.0], 1.0);
    let hero_s = esc_path(&tmp.path().join("ortho_hero.gltf"));
    let wall_glb = tmp.path().join("ortho_backdrop.glb");
    {
        let mut wb = SceneGlbBuilder::new();
        wb.add_box(
            [0.0, 0.9, -1.1],
            [3.6, 2.4, 0.16],
            &PbrMat::new("wall", [0.22, 0.24, 0.28], 0.0, 0.85),
        );
        fs::write(&wall_glb, wb.build()).unwrap();
    }
    let wall_s = esc_path(&wall_glb);
    let render_ortho_ghost = |renderer: &str, with_ghost: bool, stem: &str| -> Vec<u8> {
        let out_p = tmp.path().join(format!("{stem}.png"));
        let ghost_json = if with_ghost {
            r#""ghost_trail":[{"actor":0,"t0":0.35,"t1":0.90,"step_frames":2,"count":3,"tint":[0.15,0.80,1.0],"opacity":0.75,"rim_boost":0.8}],"#
        } else {
            ""
        };
        run_json_no_autotune(&format!(
            r#"{{
                "op":"shot",
                "renderer":"{renderer}",
                "fps":30,
                "frame":18,
                "width":160,
                "height":120,
                "quality":"high",
                "floor":false,
                "background":[18,22,28],
                "camera":{{"pos":[0.0,0.9,3.5],"target":[0.0,0.9,0.0],"projection":"ortho","ortho_scale":2.4}},
                "actors":[
                    {{"model":"{hero_s}","clip":"Action"}},
                    {{"model":"{wall_s}"}}
                ],
                {ghost_json}
                "output":"{}"
            }}"#,
            esc_path(&out_p)
        ));
        decode_png_rgb24(&out_p)
    };
    let cpu_ortho_ghost = render_ortho_ghost("cpu", true, "cpu_ortho_ghost");
    let gpu_ortho_ghost = render_ortho_ghost("gpu", true, "gpu_ortho_ghost");
    let gpu_ortho_noghost = render_ortho_ghost("gpu", false, "gpu_ortho_noghost");
    let ghost_delta_gpu = mae_rgb(&gpu_ortho_ghost, &gpu_ortho_noghost);
    let mae_ortho_ghost = mae_rgb(&cpu_ortho_ghost, &gpu_ortho_ghost);
    eprintln!(
        "15d ortho ghost_trail -> GPU ghost delta={ghost_delta_gpu:.2}, CPU vs GPU MAE={mae_ortho_ghost:.2}"
    );
    assert!(
        ghost_delta_gpu > 1.5,
        "15d GPU culled ortho ghost_trail against opaque background geometry: delta={ghost_delta_gpu:.2}"
    );
    assert!(
        mae_ortho_ghost < 12.0,
        "15d ortho ghost_trail CPU vs GPU parity diverged: MAE={mae_ortho_ghost:.2}"
    );
}

/// True when `renderer: auto` picks the GPU; otherwise prints why `test` skips.
fn gpu_active(dir: &Path, test: &str) -> bool {
    let glb = dir.join("probe.glb");
    let mut b = SceneGlbBuilder::new();
    b.add_box(
        [0.0; 3],
        [1.0; 3],
        &PbrMat::new("probe", [0.5; 3], 0.0, 0.8),
    );
    fs::write(&glb, b.build()).unwrap();
    let out = run_json_no_autotune(&format!(
        r#"{{"op":"shot","model":"{}","renderer":"auto","frame":0,"width":32,"height":32,"output":"{}"}}"#,
        esc_path(&glb),
        esc_path(&dir.join("probe.png"))
    ));
    let gpu = extract_str(&out, "renderer") == Some("gpu");
    if !gpu {
        common::gpu_skip(format!("Skipping {test} (no hardware OpenGL GPU active)"));
    }
    gpu
}

/// Covered (non-background) pixels of a mask AOV, row-major, with the image width.
fn mask_cover(path: &Path) -> (usize, Vec<bool>) {
    let (w, _, px) = decode_stored_png_rgb(path);
    (w, px.iter().map(|p| *p != [0, 0, 0]).collect())
}

/// Pixel area of a sphere of radius `r` whose centre is `d` from the eye: π (f r / √(d² − r²))².
fn sphere_px(focal: f64, r: f64, d: f64) -> f64 {
    std::f64::consts::PI * (focal * r / (d * d - r * r).sqrt()).powi(2)
}

/// V1 scene, 256x256 at fov 10°: a 1 m hero 40 m out below the frame (it alone sets the subject
/// far, about 41 m) and three bodies far behind it, flown by `flight_6dof` so they stay out of the
/// subject bounds. Returns the job and, per screen column band, the expected sphere area.
fn far_spheres_job(dir: &Path, renderer: &str) -> (String, [f64; 3]) {
    let hero = dir.join("hero.glb");
    let mut b = SceneGlbBuilder::new();
    b.add_box(
        [0.0; 3],
        [1.0; 3],
        &PbrMat::new("hero", [0.8, 0.7, 0.6], 0.0, 0.8),
    );
    fs::write(&hero, b.build()).unwrap();
    let sphere = |name: &str, r: f32| {
        let p = dir.join(name);
        let mut b = SceneGlbBuilder::new();
        b.add_sphere(
            [0.0; 3],
            r,
            32,
            64,
            &PbrMat::new(name, [0.7, 0.75, 0.8], 0.0, 0.8),
        );
        fs::write(&p, b.build()).unwrap();
        p
    };
    let (small, giant) = (sphere("s1e5.glb", 1e5), sphere("s6e6.glb", 6e6));
    // 0.05 rad left, on axis, 0.05 rad right: one body per column band of `FAR_SPHERE_BANDS`
    let bodies: [(&PathBuf, [f64; 3], f64); 3] = [
        (&small, [-250_000.0, 0.0, -5e6], 1e5),
        (&small, [0.0, 0.0, -1e7], 1e5),
        (&giant, [1.5e7, 0.0, -3e8], 6e6),
    ];
    let focal = 128.0 / 5f64.to_radians().tan();
    let expect = bodies.map(|(_, p, r)| sphere_px(focal, r, (p[0] * p[0] + p[2] * p[2]).sqrt()));
    let actors: Vec<String> = bodies
        .iter()
        .map(|(m, p, _)| {
            format!(
                r#"{{"model":"{}","flight_6dof":{{"duration_s":1,"dry_mass_kg":1000,"position":[{},{},{}]}}}}"#,
                esc_path(m),
                p[0],
                p[1],
                p[2]
            )
        })
        .collect();
    let job = format!(
        r#"{{"op":"shot","renderer":"{renderer}","frame":0,"width":256,"height":256,"floor":false,
        "background":[0,0,0],"camera":{{"pos":[0,0,0],"target":[0,0,-1],"fov_deg":10}},
        "passes":["rgb","mask"],"output":"{}",
        "actors":[{{"model":"{}","offset":[0,-6,-40]}},{}]}}"#,
        esc_path(&dir.join(format!("{renderer}.png"))),
        esc_path(&hero),
        actors.join(",")
    );
    (job, expect)
}

const FAR_SPHERE_BANDS: [std::ops::Range<usize>; 3] = [0..92, 92..165, 165..256];

fn band_counts((w, cover): &(usize, Vec<bool>)) -> [usize; 3] {
    FAR_SPHERE_BANDS.map(|band| {
        cover
            .iter()
            .enumerate()
            .filter(|&(i, &c)| c && band.contains(&(i % w)))
            .count()
    })
}

fn assert_sphere_areas(renderer: &str, counts: [usize; 3], expect: [f64; 3]) {
    for (i, (n, e)) in counts.into_iter().zip(expect).enumerate() {
        eprintln!("{renderer} far sphere {i}: {n} px, expected {e:.0}");
        assert!(
            (n as f64 / e - 1.0).abs() <= 0.03,
            "{renderer} far sphere {i}: {n} px, expected {e:.0} ±3%"
        );
    }
}

#[test]
fn cpu_far_spheres_keep_their_projected_size() {
    let tmp = TempDir::new("cpu_far_spheres");
    let (job, expect) = far_spheres_job(tmp.path(), "cpu");
    let out = run_json_no_autotune(&job);
    assert!(
        extract_str(&out, "depth_mode").is_none(),
        "CPU renders report no depth_mode"
    );
    let counts = band_counts(&mask_cover(&tmp.path().join("cpu_mask.png")));
    assert_sphere_areas("cpu", counts, expect);
}

#[test]
fn gpu_far_spheres_are_not_clipped_and_keep_their_projected_size() {
    let _guard = GPU_BENCH_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = TempDir::new("gpu_far_spheres");
    if !gpu_active(tmp.path(), "GPU far sphere test") {
        return;
    }
    let (cpu_job, _) = far_spheres_job(tmp.path(), "cpu");
    let (gpu_job, expect) = far_spheres_job(tmp.path(), "gpu");
    run_json_no_autotune(&cpu_job);
    let gpu_out = run_json_no_autotune(&gpu_job);
    let mode = extract_str(&gpu_out, "depth_mode");
    assert!(
        matches!(mode, Some("reversed_z" | "standard_infinite")),
        "GPU result must report depth_mode: {gpu_out}"
    );
    let cpu = mask_cover(&tmp.path().join("cpu_mask.png"));
    let gpu = mask_cover(&tmp.path().join("gpu_mask.png"));
    assert_sphere_areas("gpu", band_counts(&gpu), expect);
    let both = cpu.1.iter().zip(&gpu.1).filter(|(a, b)| **a && **b).count();
    let either = cpu.1.iter().zip(&gpu.1).filter(|(a, b)| **a || **b).count();
    let iou = both as f64 / either.max(1) as f64;
    eprintln!("far spheres CPU/GPU mask IoU {iou:.4} ({mode:?})");
    assert!(iou >= 0.97, "far spheres CPU/GPU mask IoU {iou:.4} < 0.97");
}

#[test]
fn gpu_plates_ten_metres_apart_at_1e7_m_keep_their_order() {
    let _guard = GPU_BENCH_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = TempDir::new("gpu_far_plates");
    if !gpu_active(tmp.path(), "GPU far plate order test") {
        return;
    }
    let plate = |name: &str, color: [f32; 3], side: f32| {
        let p = tmp.path().join(format!("{name}.glb"));
        let mut b = SceneGlbBuilder::new();
        b.add_box(
            [0.0; 3],
            [side, side, 1.0],
            &PbrMat::new(name, color, 0.0, 0.8),
        );
        fs::write(&p, b.build()).unwrap();
        esc_path(&p)
    };
    let red = plate("red", [0.9, 0.05, 0.05], 4e6);
    let blue = plate("blue", [0.05, 0.05, 0.9], 8e6);
    let out_p = tmp.path().join("plates.png");
    let out = run_json_no_autotune(&format!(
        r#"{{"op":"shot","renderer":"gpu","frame":0,"width":128,"height":128,"floor":false,
        "background":[0,0,0],"camera":{{"pos":[0,0,0],"target":[0,0,-1],"fov_deg":40}},
        "passes":["rgb"],"output":"{}",
        "actors":[{{"model":"{red}","offset":[0,0,-10000000]}},{{"model":"{blue}","offset":[0,0,-10000010]}}]}}"#,
        esc_path(&out_p)
    ));
    if extract_str(&out, "depth_mode") == Some("standard_infinite") {
        eprintln!(
            "Skipping plate order check: standard_infinite depth cannot separate 10 m at 1e7 m"
        );
        return;
    }
    // the red plate spans about pixels 29..99 on both axes; sample well inside it
    let (w, _, px) = decode_stored_png_rgb(&out_p);
    let inside: Vec<[u8; 3]> = (40..88)
        .flat_map(|y| (40..88).map(move |x| y * w + x))
        .map(|i| px[i])
        .collect();
    let red_px = inside.iter().filter(|p| p[0] > p[2]).count();
    let frac = red_px as f64 / inside.len() as f64;
    eprintln!(
        "red plate in front at 1e7 m: {:.2}% of its pixels",
        frac * 100.0
    );
    assert!(
        frac >= 0.999,
        "the plate 10 m nearer must cover its pixels: {frac:.4}"
    );
}

/// V7: a 1e7 m sphere whose near surface recedes from 1e3 m to 1e9 m over 120 frames (24 fps,
/// `flight_6dof` at constant velocity), 96x96 at fov 10°, mask AOV as a png_seq.
fn receding_sphere_job(dir: &Path, renderer: &str) -> String {
    let glb = dir.join("moon.glb");
    let mut b = SceneGlbBuilder::new();
    b.add_sphere(
        [0.0; 3],
        1e7,
        32,
        64,
        &PbrMat::new("moon", [0.75; 3], 0.0, 0.8),
    );
    fs::write(&glb, b.build()).unwrap();
    format!(
        r#"{{"op":"shot","renderer":"{renderer}","width":96,"height":96,"fps":24,"start_frame":0,
        "end_frame":119,"format":"png_seq","floor":false,"background":[0,0,0],
        "camera":{{"pos":[0,0,0],"target":[0,0,-1],"fov_deg":10}},"passes":["mask"],"output":"{}",
        "actors":[{{"model":"{}","flight_6dof":{{"duration_s":5,"dry_mass_kg":1000,
        "position":[0,0,-10001000],"velocity":[0,0,-{}]}}}}]}}"#,
        esc_path(&dir.join(renderer)),
        esc_path(&glb),
        RECEDE_SPEED
    )
}

/// 1e9 m in 119 frames at 24 fps.
const RECEDE_SPEED: f64 = 1e9 * 24.0 / 119.0;

fn assert_receding_sphere_visible(dir: &Path, renderer: &str) {
    let focal = 48.0 / 5f64.to_radians().tan();
    for f in 0..120 {
        let (w, cover) = mask_cover(&dir.join(renderer).join(format!("mask_{f:04}.png")));
        let n = cover.iter().filter(|&&c| c).count();
        let d = 1e7 + 1e3 + RECEDE_SPEED * f as f64 / 24.0;
        let e = sphere_px(focal, 1e7, d).min((w * w) as f64);
        assert!(
            (n as f64 / e - 1.0).abs() <= 0.2,
            "{renderer} frame {f}: sphere {n} px, expected {e:.0} ±20% (surface {:.3e} m away)",
            d - 1e7
        );
    }
}

#[test]
fn cpu_receding_sphere_keeps_its_size_from_1e3_to_1e9_m() {
    let tmp = TempDir::new("cpu_receding_sphere");
    run_json_no_autotune(&receding_sphere_job(tmp.path(), "cpu"));
    assert_receding_sphere_visible(tmp.path(), "cpu");
}

#[test]
fn gpu_receding_sphere_stays_visible_from_1e3_to_1e9_m() {
    let _guard = GPU_BENCH_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = TempDir::new("gpu_receding_sphere");
    if !gpu_active(tmp.path(), "GPU receding sphere test") {
        return;
    }
    run_json_no_autotune(&receding_sphere_job(tmp.path(), "gpu"));
    assert_receding_sphere_visible(tmp.path(), "gpu");
}

#[test]
fn cinematic_transparent_silhouette_preserves_straight_rgb() {
    let _guard = GPU_BENCH_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = TempDir::new("cine_alpha");
    let model = tmp.path().join("panel.glb");
    let mut b = SceneGlbBuilder::new();
    b.add_box(
        [0., -0.05, 0.],
        [4., 0.1, 4.],
        &PbrMat::new("paper", [0.8; 3], 0., 1.),
    );
    fs::write(&model, b.build()).unwrap();
    let render = |name: &str, extra: &str| {
        let file = tmp.path().join(name);
        let receipt = run_json_no_autotune(&format!(
            r#"{{"op":"shot","model":"{}","renderer":"auto","frame":0,"width":320,"height":180,
            "quality":"high","ssaa":1,"pbr":true,"clarity":false,"background":"transparent",
            "ssao":false,"shadows":false,"floor":false,"camera":{{"pos":[0,2,3],"target":[0,0,0],"fov_deg":63}},
            "output":"{}"{extra}}}"#,
            esc_path(&model),
            esc_path(&file)
        ));
        (receipt, file)
    };
    let (receipt, regular) = render("regular.png", "");
    if extract_str(&receipt, "renderer") != Some("gpu") {
        common::gpu_skip("GPU render fell back to the CPU");
        return;
    }
    let (receipt, cine) = render("cine.png", r#","render_profile":"cinematic""#);
    assert_eq!(extract_str(&receipt, "renderer"), Some("gpu"));
    let reference = decode_png_rgb24(&regular);
    let actual = decode_png_rgb24(&cine);
    assert!(reference.iter().any(|&v| v > 64));
    assert_eq!(reference.len(), actual.len());
    assert!(
        reference
            .iter()
            .zip(actual)
            .all(|(a, b)| a.abs_diff(b) <= 1)
    );
}

#[test]
fn cinematic_cloud_wind_preserves_initial_shape_and_moves_at_fixed_eye() {
    let _guard = GPU_BENCH_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = TempDir::new("cine_clouds");
    let model = tmp.path().join("ground.glb");
    let mut b = SceneGlbBuilder::new();
    b.add_box(
        [0., -2., 0.],
        [1.; 3],
        &PbrMat::new("ground", [0.5; 3], 0., 1.),
    );
    fs::write(&model, b.build()).unwrap();
    let render = |speed: i32, frame: usize| {
        let file = tmp.path().join(format!("sky_{speed}_{frame}.png"));
        let receipt = run_json_no_autotune(&format!(
            r#"{{"op":"shot","model":"{}","renderer":"auto","frame":{frame},"fps":24,
            "width":320,"height":180,"render_profile":"cinematic","quality":"high","ssaa":1,
            "shadows":false,"floor":false,"camera":{{"pos":[0,2,0],"target":[0,7,-10],"fov_deg":55}},
            "atmosphere":{{"sun_elevation_deg":6,"sun_azimuth_deg":173,
            "clouds":{{"coverage":0.73,"erosion":0.56,"alto":0,"cirrus":0,"speed":{speed}}}}},
            "output":"{}"}}"#,
            esc_path(&model),
            esc_path(&file)
        ));
        (
            extract_str(&receipt, "renderer") == Some("gpu"),
            decode_png_rgb24(&file),
        )
    };
    let (gpu, base) = render(0, 0);
    if !gpu {
        common::gpu_skip("GPU render fell back to the CPU");
        return;
    }
    let (gpu, initial) = render(2, 0);
    assert!(
        gpu && base == initial,
        "wind changed the initial cloud field"
    );
    let (gpu, later) = render(2, 96);
    assert!(gpu && base.iter().zip(later).any(|(a, b)| a.abs_diff(b) > 8));
}

#[test]
fn gpu_contact_shadows_point_lights_convex_sphere_has_no_staircase_bands() {
    let _guard = GPU_BENCH_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = TempDir::new("contact_shadows_sphere");
    let model = tmp.path().join("plain.glb");
    let mut b = SceneGlbBuilder::new();
    b.add_sphere(
        [0.0, 0.0, 0.0],
        0.7,
        48,
        64,
        &PbrMat::new("leather", [0.42, 0.30, 0.24], 0.0, 0.55),
    );
    b.add_box(
        [0.0, 0.0, -0.84],
        [5.0, 4.0, 0.04],
        &PbrMat::new("steel", [0.55, 0.57, 0.60], 0.2, 0.45),
    );
    fs::write(&model, b.build()).unwrap();

    let render = |renderer: &str, contact_shadows: bool| -> (bool, Vec<u8>) {
        let out = tmp.path().join(format!("{renderer}_{contact_shadows}.png"));
        let receipt = run_json_no_autotune(&format!(
            r#"{{"op":"shot","model":"{}","renderer":"{renderer}","frame":0,"width":768,"height":432,
            "quality":"high","pbr":true,"shadows":true,"default_lights":false,"floor":false,
            "point_lights":[{{"pos":[0.85,0.45,1.5],"intensity":2.4,"color":[1,0.73,0.44]}},{{"pos":[-1.4,-0.2,0.4],"intensity":0.8,"color":[0.4,0.67,1.0]}}],
            "camera":{{"pos":[0.35,0.15,2.3],"target":[0,0,0],"fov_deg":47}},
            "contact_shadows":{contact_shadows},"output":"{}"}}"#,
            esc_path(&model),
            esc_path(&out)
        ));
        (
            extract_str(&receipt, "renderer") == Some("gpu"),
            decode_png_rgb24(&out),
        )
    };

    for renderer in ["cpu", "auto"] {
        let (is_gpu, on) = render(renderer, true);
        if renderer == "auto" && !is_gpu {
            continue;
        }
        let (off_gpu, off) = render(renderer, false);
        if renderer == "auto" {
            assert!(off_gpu);
        }
        let mut max_diff = 0u8;
        let mut band_diffs = 0usize;
        // Exact reported lower-right sphere surface box (x 350..526, y 160..335) on 768x432
        for y in 160..335usize {
            for x in 350..526usize {
                let p = (y * 768 + x) * 3;
                let d = (0..3)
                    .map(|c| on[p + c].abs_diff(off[p + c]))
                    .max()
                    .unwrap_or(0);
                max_diff = max_diff.max(d);
                if d > 8 {
                    band_diffs += 1;
                }
            }
        }
        assert!(
            band_diffs == 0 && max_diff <= 8,
            "{renderer}: convex sphere under point lights had staircase contact shadow bands (max_diff={max_diff}, pixels>8={band_diffs})"
        );
    }

    // Genuine occluder near a surface must still produce a contact shadow under point lighting.
    let crease_glb = tmp.path().join("crease.glb");
    let mut cb = SceneGlbBuilder::new();
    cb.add_box(
        [0.0, -0.05, 0.0],
        [4.0, 0.1, 4.0],
        &PbrMat::new("floor", [0.6, 0.6, 0.6], 0.0, 0.8),
    );
    cb.add_sphere(
        [0.0, 0.35, 0.0],
        0.35,
        32,
        48,
        &PbrMat::new("ball", [0.65, 0.65, 0.65], 0.0, 0.6),
    );
    fs::write(&crease_glb, cb.build()).unwrap();
    let render_crease = |contact_shadows: bool| -> (bool, Vec<u8>) {
        let out = tmp.path().join(format!("crease_{contact_shadows}.png"));
        let receipt = run_json_no_autotune(&format!(
            r#"{{"op":"shot","model":"{}","renderer":"auto","frame":0,"width":256,"height":256,
            "quality":"high","pbr":true,"shadows":false,"default_lights":false,"floor":false,
            "point_lights":[{{"pos":[0.9,1.2,1.5],"intensity":3.0}}],
            "camera":{{"pos":[0.0,0.6,2.0],"target":[0,0.15,0],"fov_deg":42}},
            "contact_shadows":{contact_shadows},"output":"{}"}}"#,
            esc_path(&crease_glb),
            esc_path(&out)
        ));
        (
            extract_str(&receipt, "renderer") == Some("gpu"),
            decode_png_rgb24(&out),
        )
    };
    let (is_gpu, c_on) = render_crease(true);
    if !is_gpu {
        common::gpu_skip("Skipping hardware GPU contact_shadows crease check (no GPU active)");
        return;
    }
    let (off_gpu, c_off) = render_crease(false);
    assert!(off_gpu);
    let max_crease = c_on
        .iter()
        .zip(c_off.iter())
        .map(|(a, b)| b.saturating_sub(*a))
        .max()
        .unwrap_or(0);
    eprintln!("GPU contact_shadows crease darkening: max_crease={max_crease}");
    assert!(
        max_crease >= 10,
        "expected genuine sphere-floor contact shadow darkening under point light (max={max_crease})"
    );
}
