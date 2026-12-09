use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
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

fn jstr(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "\\\\")
}

fn run_json_res(job: &str) -> (bool, String, String) {
    let mut child = Command::new(bin())
        .args(["submit", "--standalone", "--cpu-pct", "100", "--json", "-"])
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
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn run_json(job: &str) -> String {
    let (ok, stdout, stderr) = run_json_res(job);
    assert!(ok, "formframe failed:\nstdout: {stdout}\nstderr: {stderr}");
    stdout
}

fn has_gpu(dir: &Path) -> bool {
    let model = dir.join("probe.glb");
    if !model.exists() {
        write_quad_glb(
            &model,
            0.0,
            0.5,
            0.0,
            0.25,
            [1.0, 1.0, 1.0, 1.0],
            "ProbeMat",
        );
    }
    let out = dir.join("probe.png");
    let res = run_json(&format!(
        r#"{{"op":"shot","model":"{}","renderer":"auto","frame":0,"width":64,"height":64,"output":"{}"}}"#,
        jstr(&model),
        jstr(&out)
    ));
    res.contains(r#""renderer":"gpu""#)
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

fn mae_rgb(a: &[u8], b: &[u8]) -> f64 {
    assert_eq!(a.len(), b.len());
    a.iter()
        .zip(b)
        .map(|(&x, &y)| (x as f64 - y as f64).abs())
        .sum::<f64>()
        / a.len() as f64
}

fn write_png_rgba(path: &Path, w: u32, h: u32, rgba: &[u8]) {
    assert_eq!(rgba.len(), (w * h * 4) as usize);
    let mut raw = Vec::with_capacity((w as usize * 4 + 1) * h as usize);
    for y in 0..h as usize {
        raw.push(0);
        let row = y * w as usize * 4;
        raw.extend_from_slice(&rgba[row..row + w as usize * 4]);
    }
    let mut zlib = Vec::with_capacity(raw.len() + 16);
    zlib.extend_from_slice(&[0x78, 0x01]);
    let mut pos = 0;
    while pos < raw.len() {
        let len = (raw.len() - pos).min(65535);
        let final_blk = u8::from(pos + len == raw.len());
        zlib.push(final_blk);
        zlib.extend_from_slice(&(len as u16).to_le_bytes());
        zlib.extend_from_slice(&(!(len as u16)).to_le_bytes());
        zlib.extend_from_slice(&raw[pos..pos + len]);
        pos += len;
    }
    let (mut s1, mut s2) = (1u32, 0u32);
    for &b in &raw {
        s1 = (s1 + u32::from(b)) % 65521;
        s2 = (s2 + s1) % 65521;
    }
    zlib.extend_from_slice(&((s2 << 16) | s1).to_be_bytes());

    fn crc32(data: &[u8]) -> u32 {
        let mut c = 0xffff_ffffu32;
        for &b in data {
            c ^= u32::from(b);
            for _ in 0..8 {
                c = if c & 1 != 0 {
                    (c >> 1) ^ 0xedb8_8320
                } else {
                    c >> 1
                };
            }
        }
        !c
    }
    fn push_chunk(out: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]) {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend_from_slice(tag);
        out.extend_from_slice(data);
        let crc = crc32(&out[start..]);
        out.extend_from_slice(&crc.to_be_bytes());
    }

    let mut png = Vec::new();
    png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    push_chunk(&mut png, b"IHDR", &ihdr);
    push_chunk(&mut png, b"IDAT", &zlib);
    push_chunk(&mut png, b"IEND", &[]);
    fs::write(path, png).unwrap();
}

fn write_quad_glb(
    path: &Path,
    cx: f32,
    cy: f32,
    z: f32,
    half: f32,
    base_factor: [f32; 4],
    mat_name: &str,
) {
    let positions: [[f32; 3]; 4] = [
        [cx - half, cy - half, z],
        [cx + half, cy - half, z],
        [cx + half, cy + half, z],
        [cx - half, cy + half, z],
    ];
    let normals: [[f32; 3]; 4] = [[0.0, 0.0, 1.0]; 4];
    let uvs: [[f32; 2]; 4] = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    let indices: [u16; 6] = [0, 1, 2, 0, 2, 3];

    let mut bin = Vec::new();
    let pos_off = bin.len();
    for p in positions {
        for f in p {
            bin.extend_from_slice(&f.to_le_bytes());
        }
    }
    let norm_off = bin.len();
    for n in normals {
        for f in n {
            bin.extend_from_slice(&f.to_le_bytes());
        }
    }
    let uv_off = bin.len();
    for u in uvs {
        for f in u {
            bin.extend_from_slice(&f.to_le_bytes());
        }
    }
    let idx_off = bin.len();
    for idx in indices {
        bin.extend_from_slice(&idx.to_le_bytes());
    }
    while bin.len() % 4 != 0 {
        bin.push(0);
    }

    let mut min_p = [f32::INFINITY; 3];
    let mut max_p = [f32::NEG_INFINITY; 3];
    for p in positions {
        for k in 0..3 {
            min_p[k] = min_p[k].min(p[k]);
            max_p[k] = max_p[k].max(p[k]);
        }
    }

    let json = format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],"nodes":[{{"mesh":0,"name":"Quad"}}],"meshes":[{{"primitives":[{{"attributes":{{"POSITION":0,"NORMAL":1,"TEXCOORD_0":2}},"indices":3,"material":0}}]}}],"materials":[{{"name":"{mat_name}","doubleSided":true,"pbrMetallicRoughness":{{"baseColorFactor":[{},{},{},{}],"metallicFactor":0.0,"roughnessFactor":0.9}}}}],"buffers":[{{"byteLength":{}}}],"bufferViews":[{{"buffer":0,"byteOffset":{pos_off},"byteLength":48}},{{"buffer":0,"byteOffset":{norm_off},"byteLength":48}},{{"buffer":0,"byteOffset":{uv_off},"byteLength":32}},{{"buffer":0,"byteOffset":{idx_off},"byteLength":12}}],"accessors":[{{"bufferView":0,"componentType":5126,"count":4,"type":"VEC3","min":[{},{},{}],"max":[{},{},{}]}},{{"bufferView":1,"componentType":5126,"count":4,"type":"VEC3"}},{{"bufferView":2,"componentType":5126,"count":4,"type":"VEC2"}},{{"bufferView":3,"componentType":5123,"count":6,"type":"SCALAR"}}]}}"#,
        base_factor[0],
        base_factor[1],
        base_factor[2],
        base_factor[3],
        bin.len(),
        min_p[0],
        min_p[1],
        min_p[2],
        max_p[0],
        max_p[1],
        max_p[2],
    );
    let mut jb = json.into_bytes();
    while jb.len() % 4 != 0 {
        jb.push(b' ');
    }

    let total_len = 12 + 8 + jb.len() + 8 + bin.len();
    let mut glb = Vec::with_capacity(total_len);
    glb.extend_from_slice(b"glTF");
    glb.extend_from_slice(&2u32.to_le_bytes());
    glb.extend_from_slice(&(total_len as u32).to_le_bytes());
    glb.extend_from_slice(&(jb.len() as u32).to_le_bytes());
    glb.extend_from_slice(b"JSON");
    glb.extend_from_slice(&jb);
    glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    glb.extend_from_slice(b"BIN\0");
    glb.extend_from_slice(&bin);
    fs::write(path, glb).unwrap();
}

#[test]
fn phase3a_fluid_2d_cpu_gpu_parity_and_standing_clear() {
    let dir = TempDir::new("phase3a_fluid");
    let pillar = dir.path().join("pillar.glb");
    // Standing panel at x=0, y in [0.0..1.4], z=0 so top sits above standing_clear [0.10, 0.35]
    write_quad_glb(
        &pillar,
        0.0,
        0.7,
        0.0,
        0.35,
        [0.95, 0.90, 0.85, 1.0],
        "Pillar",
    );

    let base_out = dir.path().join("base.png");
    let cpu_out = dir.path().join("cpu_fluid.png");
    let gpu_out = dir.path().join("gpu_fluid.png");

    let common = r#""floor":true,"floor_y":0.0,"background":[230,222,208],"camera":{"pos":[0.0,3.2,4.5],"target":[0.0,0.4,0.0],"fov_deg":45},"width":128,"height":128,"fps":30,"frame":6"#;
    let fluid_cfg = r#","vfx_fluid_2d":[{"vel_n":48,"gas_n":96,"size_m":6.0,"center":[0.0,0.0],"floor_y":0.0,"rows":24,"color":[0.02,0.02,0.02],"opacity":0.95,"wash_steps":[0.35,0.28,0.25],"standing_clear":[0.10,0.35],"vents":[{"from":[-0.8,0.05,0.5],"to":[0.8,0.05,-0.5],"t0":0.0,"t1":0.3,"vel":[1.2,0.0],"dose":1.5,"radius":0.45}],"colliders":[{"actor":0,"radius":0.35}]}]"#;

    run_json(&format!(
        r#"{{"op":"shot","model":"{}","renderer":"cpu",{common},"output":"{}"}}"#,
        jstr(&pillar),
        jstr(&base_out)
    ));
    run_json(&format!(
        r#"{{"op":"shot","model":"{}","renderer":"cpu",{common}{fluid_cfg},"output":"{}"}}"#,
        jstr(&pillar),
        jstr(&cpu_out)
    ));

    let base_rgb = decode_png_rgb24(&base_out);
    let cpu_rgb = decode_png_rgb24(&cpu_out);
    let mut darkened = 0usize;
    for (a, b) in base_rgb.chunks_exact(3).zip(cpu_rgb.chunks_exact(3)) {
        if a[0].saturating_sub(b[0]) > 8 {
            darkened += 1;
        }
    }
    assert!(
        darkened > 40,
        "expected fluid ink to darken surrounding floor pixels, got darkened={darkened}"
    );
    // Standing body center pixel above standing_clear ceiling (y > 0.5m) must stay clean
    let chest_px = (52 * 128 + 64) * 3;
    let chest_diff = mae_rgb(
        &base_rgb[chest_px..chest_px + 3],
        &cpu_rgb[chest_px..chest_px + 3],
    );
    assert!(
        chest_diff <= 1.0,
        "standing_clear should keep upper body clear, got chest_diff={chest_diff:.2}"
    );

    if has_gpu(dir.path()) {
        let gpu_base_out = dir.path().join("gpu_base.png");
        run_json(&format!(
            r#"{{"op":"shot","model":"{}","renderer":"gpu",{common},"output":"{}"}}"#,
            jstr(&pillar),
            jstr(&gpu_base_out)
        ));
        run_json(&format!(
            r#"{{"op":"shot","model":"{}","renderer":"gpu",{common}{fluid_cfg},"output":"{}"}}"#,
            jstr(&pillar),
            jstr(&gpu_out)
        ));
        let gpu_base_rgb = decode_png_rgb24(&gpu_base_out);
        let gpu_rgb = decode_png_rgb24(&gpu_out);
        let base_mae = mae_rgb(&base_rgb, &gpu_base_rgb);
        let mae = mae_rgb(&cpu_rgb, &gpu_rgb);
        let delta_mae = base_rgb
            .iter()
            .zip(&cpu_rgb)
            .zip(gpu_base_rgb.iter().zip(&gpu_rgb))
            .map(|((&cb, &cf), (&gb, &gf))| {
                ((cb as f64 - cf as f64) - (gb as f64 - gf as f64)).abs()
            })
            .sum::<f64>()
            / base_rgb.len() as f64;
        eprintln!(
            "phase3a base_mae={base_mae:.3}, total_mae={mae:.3}, fluid_delta_mae={delta_mae:.3}"
        );
        assert!(
            delta_mae < 2.0,
            "CPU vs GPU vfx_fluid_2d delta MAE too high: {delta_mae:.3} (total={mae:.3}, base={base_mae:.3})"
        );
    }
}

#[test]
fn phase3b_custom_shader_failfast_and_validation() {
    let dir = TempDir::new("phase3b_val");
    let quad = dir.path().join("quad.glb");
    write_quad_glb(&quad, 0.0, 0.5, 0.0, 0.4, [1.0, 1.0, 1.0, 1.0], "InkQuad");

    let valid_glsl = dir.path().join("ok.glsl");
    fs::write(
        &valid_glsl,
        "vec4 shade_custom() { return vec4(u_tint * u_age, 1.0); }\n",
    )
    .unwrap();

    // 1. CPU renderer must fail fast when custom_shader is used
    let out_cpu = dir.path().join("cpu_fail.png");
    let (ok, _, stderr) = run_json_res(&format!(
        r#"{{"op":"shot","model":"{}","renderer":"cpu","frame":0,"width":64,"height":64,"material_overrides":[{{"match":"InkQuad","custom_shader":{{"glsl":"{}","uniforms":{{"u_age":0.5,"u_tint":[1.0,0.2,0.1]}}}}}}],"output":"{}"}}"#,
        jstr(&quad),
        jstr(&valid_glsl),
        jstr(&out_cpu)
    ));
    assert!(!ok, "renderer: cpu must reject custom_shader");
    assert!(
        stderr.to_lowercase().contains("gpu"),
        "expected GPU fail-fast error, got: {stderr}"
    );

    // 2. Reject #version directive & missing shade_custom entry
    let bad_ver = dir.path().join("bad_ver.glsl");
    fs::write(
        &bad_ver,
        "#version 330 core\nvec4 shade_custom() { return vec4(1.0); }\n",
    )
    .unwrap();
    let (ok, _, stderr) = run_json_res(&format!(
        r#"{{"op":"shot","model":"{}","renderer":"cpu","frame":0,"width":64,"height":64,"material_overrides":[{{"match":"InkQuad","custom_shader":{{"glsl":"{}"}}}}],"output":"{}"}}"#,
        jstr(&quad),
        jstr(&bad_ver),
        jstr(&out_cpu)
    ));
    assert!(
        !ok && stderr.contains("#version"),
        "unexpected err: {stderr}"
    );

    let no_entry = dir.path().join("no_entry.glsl");
    fs::write(&no_entry, "vec4 helper() { return vec4(1.0); }\n").unwrap();
    let (ok, _, stderr) = run_json_res(&format!(
        r#"{{"op":"shot","model":"{}","renderer":"cpu","frame":0,"width":64,"height":64,"material_overrides":[{{"match":"InkQuad","custom_shader":{{"glsl":"{}"}}}}],"output":"{}"}}"#,
        jstr(&quad),
        jstr(&no_entry),
        jstr(&out_cpu)
    ));
    assert!(
        !ok && stderr.contains("shade_custom"),
        "unexpected err: {stderr}"
    );

    // 3. Reject reserved built-in / gl_ uniform names in both override & material_keys
    let (ok, _, stderr) = run_json_res(&format!(
        r#"{{"op":"shot","model":"{}","renderer":"cpu","frame":0,"width":64,"height":64,"material_overrides":[{{"match":"InkQuad","custom_shader":{{"glsl":"{}","uniforms":{{"u_time":1.0}}}}}}],"output":"{}"}}"#,
        jstr(&quad),
        jstr(&valid_glsl),
        jstr(&out_cpu)
    ));
    assert!(
        !ok && stderr.contains("reserved"),
        "unexpected err: {stderr}"
    );

    let (ok, _, stderr) = run_json_res(&format!(
        r#"{{"op":"shot","model":"{}","renderer":"cpu","frame":0,"width":64,"height":64,"material_keys":[{{"match":"InkQuad","keys":[{{"frame":0,"uniforms":{{"gl_Position":1.0}}}}]}}],"output":"{}"}}"#,
        jstr(&quad),
        jstr(&out_cpu)
    ));
    assert!(!ok && stderr.contains("gl_"), "unexpected err: {stderr}");
}

#[test]
fn phase3b_custom_shader_gpu_render_and_uniform_keys() {
    let dir = TempDir::new("phase3b_gpu");
    if !has_gpu(dir.path()) {
        return;
    }

    let quad = dir.path().join("quad.glb");
    write_quad_glb(&quad, 0.0, 0.5, 0.0, 0.45, [1.0, 1.0, 1.0, 1.0], "InkQuad");

    // 4x4 bright white+red custom texture
    let tex_path = dir.path().join("custom.png");
    let mut rgba = Vec::with_capacity(4 * 4 * 4);
    for _ in 0..16 {
        rgba.extend_from_slice(&[255, 220, 200, 255]);
    }
    write_png_rgba(&tex_path, 4, 4, &rgba);

    // Alpha custom shader mixing u_col0 -> u_col1 by animated u_age, modulated by u_tex0
    let shader_alpha = dir.path().join("anim.glsl");
    fs::write(
        &shader_alpha,
        r#"
vec4 shade_custom() {
    vec3 t = u_has_custom_tex[0] != 0 ? texture(u_tex0, v_uv0).rgb : vec3(1.0);
    vec3 c = mix(u_col0, u_col1, clamp(u_age, 0.0, 1.0)) * t;
    return vec4(c, 0.92);
}
"#,
    )
    .unwrap();

    let seq_dir = dir.path().join("seq_alpha");
    run_json(&format!(
        r#"{{"op":"shot","model":"{}","renderer":"gpu","format":"png_seq","start_frame":0,"end_frame":4,"fps":30,"width":96,"height":96,"floor":false,"background":[10,10,10],"camera":{{"pos":[0.0,0.5,2.0],"target":[0.0,0.5,0.0],"fov_deg":45}},"material_overrides":[{{"match":"InkQuad","custom_shader":{{"glsl":"{}","blend":"alpha","textures":{{"u_tex0":"{}"}},"uniforms":{{"u_age":0.0,"u_col0":[1.0,0.1,0.1],"u_col1":[0.1,0.2,1.0]}}}}}}],"material_keys":[{{"match":"InkQuad","keys":[{{"frame":0,"uniforms":{{"u_age":0.0}}}},{{"frame":4,"uniforms":{{"u_age":1.0}}}}]}}],"output":"{}"}}"#,
        jstr(&quad),
        jstr(&shader_alpha),
        jstr(&tex_path),
        jstr(&seq_dir)
    ));

    let f0 = decode_png_rgb24(&seq_dir.join("rgb_0000.png"));
    let f4 = decode_png_rgb24(&seq_dir.join("rgb_0004.png"));
    let center = (48 * 96 + 48) * 3;
    assert!(
        f0[center] > f0[center + 2] + 30,
        "frame 0 should be red-dominant via u_col0: {:?}",
        &f0[center..center + 3]
    );
    assert!(
        f4[center + 2] > f4[center] + 30,
        "frame 4 should be blue-dominant via animated u_age=1.0 -> u_col1: {:?}",
        &f4[center..center + 3]
    );

    // Additive blend shader test + GLSL compile error test
    let shader_add = dir.path().join("add.glsl");
    fs::write(
        &shader_add,
        "vec4 shade_custom() { return vec4(0.4, 0.5, 0.2, 1.0); }\n",
    )
    .unwrap();
    let add_out = dir.path().join("add.png");
    run_json(&format!(
        r#"{{"op":"shot","model":"{}","renderer":"gpu","frame":0,"width":64,"height":64,"floor":false,"background":[40,40,40],"camera":{{"pos":[0.0,0.5,2.0],"target":[0.0,0.5,0.0],"fov_deg":45}},"material_overrides":[{{"match":"InkQuad","custom_shader":{{"glsl":"{}","blend":"add","depth_write":false}}}}],"output":"{}"}}"#,
        jstr(&quad),
        jstr(&shader_add),
        jstr(&add_out)
    ));
    let add_rgb = decode_png_rgb24(&add_out);
    let ac = (32 * 64 + 32) * 3;
    assert!(
        add_rgb[ac + 1] > 100,
        "additive shader should brighten center pixel: {:?}",
        &add_rgb[ac..ac + 3]
    );

    let bad_glsl = dir.path().join("compile_err.glsl");
    fs::write(
        &bad_glsl,
        "vec4 shade_custom() { return vec4(undefined_symbol, 1.0); }\n",
    )
    .unwrap();
    let err_out = dir.path().join("err.png");
    let (ok, _, stderr) = run_json_res(&format!(
        r#"{{"op":"shot","model":"{}","renderer":"gpu","frame":0,"width":64,"height":64,"material_overrides":[{{"match":"InkQuad","custom_shader":{{"glsl":"{}"}}}}],"output":"{}"}}"#,
        jstr(&quad),
        jstr(&bad_glsl),
        jstr(&err_out)
    ));
    assert!(!ok, "bad GLSL must fail compilation on GPU");
    assert!(
        stderr.contains("user code starts at expanded line"),
        "expected line diagnostic in compile error, got: {stderr}"
    );
}

#[test]
fn noise_glsl_compiles() {
    let dir = TempDir::new("noise_glsl");
    if !has_gpu(dir.path()) {
        eprintln!("Skipping noise GLSL compile: no GPU context");
        return;
    }
    let model = dir.path().join("quad.glb");
    write_quad_glb(&model, 0.0, 0.5, 0.0, 0.45, [1.0; 4], "InkQuad");
    let shader = dir.path().join("noise.glsl");
    fs::write(&shader, format!("{}\nvec4 shade_custom() {{ return vec4(vec3(ff_fbm(1u, vec3(0.2), 2, 2.0, 0.5)), 1.0); }}", formframe::noise::GLSL)).unwrap();
    let output = dir.path().join("noise.png");
    run_json(&format!(r#"{{"op":"shot","model":"{}","renderer":"gpu","frame":0,"width":64,"height":64,"material_overrides":[{{"match":"InkQuad","custom_shader":{{"glsl":"{}"}}}}],"output":"{}"}}"#, jstr(&model), jstr(&shader), jstr(&output)));
    assert!(output.exists());
}
