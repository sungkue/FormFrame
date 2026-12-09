use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

#[derive(Clone, Debug, PartialEq)]
enum Val {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Val>),
    Obj(BTreeMap<String, Val>),
}

impl Val {
    fn get(&self, k: &str) -> &Val {
        match self {
            Val::Obj(m) => m.get(k).unwrap_or(&Val::Null),
            _ => &Val::Null,
        }
    }
    fn as_f64(&self) -> f64 {
        match self {
            Val::Num(n) => *n,
            _ => panic!("expected number, got {self:?}"),
        }
    }
    fn as_str(&self) -> &str {
        match self {
            Val::Str(s) => s,
            _ => panic!("expected string, got {self:?}"),
        }
    }
    fn as_arr(&self) -> &[Val] {
        match self {
            Val::Arr(a) => a,
            _ => panic!("expected array, got {self:?}"),
        }
    }
}

struct Parser<'a> {
    b: &'a [u8],
    i: usize,
}
impl<'a> Parser<'a> {
    fn ws(&mut self) {
        while self.i < self.b.len() && self.b[self.i].is_ascii_whitespace() {
            self.i += 1;
        }
    }
    fn str(&mut self) -> String {
        self.i += 1;
        let mut s = Vec::new();
        while self.i < self.b.len() {
            let c = self.b[self.i];
            self.i += 1;
            if c == b'"' {
                break;
            }
            if c == b'\\' {
                let esc = self.b[self.i];
                self.i += 1;
                match esc {
                    b'"' => s.push(b'"'),
                    b'\\' => s.push(b'\\'),
                    b'/' => s.push(b'/'),
                    b'n' => s.push(b'\n'),
                    b'r' => s.push(b'\r'),
                    b't' => s.push(b'\t'),
                    _ => s.push(esc),
                }
            } else {
                s.push(c);
            }
        }
        String::from_utf8(s).unwrap()
    }
    fn val(&mut self) -> Val {
        self.ws();
        match self.b[self.i] {
            b'{' => {
                self.i += 1;
                let mut m = BTreeMap::new();
                loop {
                    self.ws();
                    if self.b[self.i] == b'}' {
                        self.i += 1;
                        return Val::Obj(m);
                    }
                    let k = self.str();
                    self.ws();
                    assert_eq!(self.b[self.i], b':');
                    self.i += 1;
                    let v = self.val();
                    m.insert(k, v);
                    self.ws();
                    if self.b[self.i] == b',' {
                        self.i += 1;
                    }
                }
            }
            b'[' => {
                self.i += 1;
                let mut a = Vec::new();
                loop {
                    self.ws();
                    if self.b[self.i] == b']' {
                        self.i += 1;
                        return Val::Arr(a);
                    }
                    a.push(self.val());
                    self.ws();
                    if self.b[self.i] == b',' {
                        self.i += 1;
                    }
                }
            }
            b'"' => Val::Str(self.str()),
            b't' => {
                self.i += 4;
                Val::Bool(true)
            }
            b'f' => {
                self.i += 5;
                Val::Bool(false)
            }
            b'n' => {
                self.i += 4;
                Val::Null
            }
            _ => {
                let s = self.i;
                while self.i < self.b.len()
                    && (self.b[self.i].is_ascii_digit()
                        || matches!(self.b[self.i], b'-' | b'+' | b'.' | b'e' | b'E'))
                {
                    self.i += 1;
                }
                let n: f64 = std::str::from_utf8(&self.b[s..self.i])
                    .unwrap()
                    .parse()
                    .unwrap();
                Val::Num(n)
            }
        }
    }
}

fn parse_json(s: &str) -> Val {
    let mut p = Parser {
        b: s.as_bytes(),
        i: 0,
    };
    p.val()
}

fn binary_path() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let dir = exe.parent().unwrap();
    let name = format!("formframe{}", std::env::consts::EXE_SUFFIX);
    for cand in [dir.join(&name), dir.parent().unwrap().join(&name)] {
        if cand.is_file() {
            return cand;
        }
    }
    PathBuf::from(env!("CARGO_BIN_EXE_formframe"))
}

fn temp_dir(name: &str) -> PathBuf {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join("test_vfx_triggers_and_readability")
        .join(name);
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

fn run_cli(cwd: &Path, threads: Option<usize>, json: &str) -> Val {
    let mut cmd = Command::new(binary_path());
    cmd.current_dir(cwd)
        .args(["submit", "--standalone", "--json", "-"]);
    if let Some(t) = threads {
        cmd.args(["--threads", &t.to_string()]);
    }
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().unwrap();
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(json.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let stdout = String::from_utf8(out.stdout).unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    let code = out.status.code().unwrap_or(1);
    assert_eq!(
        code, 0,
        "formframe failed:\nstdout={stdout}\nstderr={stderr}"
    );
    let v = parse_json(&stdout);
    assert_eq!(v.get("error"), &Val::Null, "unexpected error: {v:?}");
    v
}

fn decode_stored_png_rgb(path: &Path) -> (usize, usize, Vec<[u8; 3]>) {
    let data = fs::read(path).unwrap();
    assert_eq!(&data[..8], b"\x89PNG\r\n\x1a\n");
    let mut chunks = &data[8..];
    let mut w = 0usize;
    let mut h = 0usize;
    let mut channels = 3usize;
    let mut stream = Vec::new();
    while !chunks.is_empty() {
        let n = u32::from_be_bytes(chunks[..4].try_into().unwrap()) as usize;
        let kind = &chunks[4..8];
        let payload = &chunks[8..8 + n];
        match kind {
            b"IHDR" => {
                w = u32::from_be_bytes(payload[..4].try_into().unwrap()) as usize;
                h = u32::from_be_bytes(payload[4..8].try_into().unwrap()) as usize;
                channels = if payload[9] == 6 { 4 } else { 3 };
            }
            b"IDAT" => stream.extend_from_slice(payload),
            b"IEND" => break,
            _ => {}
        }
        chunks = &chunks[12 + n..];
    }
    assert_eq!(stream[..2], [0x78, 1]);
    let mut blocks = &stream[2..];
    let mut raw = Vec::new();
    loop {
        let flag = blocks[0];
        let n = u16::from_le_bytes(blocks[1..3].try_into().unwrap()) as usize;
        raw.extend_from_slice(&blocks[5..5 + n]);
        blocks = &blocks[5 + n..];
        if flag == 1 {
            break;
        }
    }
    let stride = 1 + w * channels;
    assert_eq!(raw.len(), h * stride);
    let mut pixels = Vec::with_capacity(w * h);
    for y in 0..h {
        let row = &raw[y * stride + 1..(y + 1) * stride];
        for px in row.chunks_exact(channels) {
            pixels.push([px[0], px[1], px[2]]);
        }
    }
    (w, h, pixels)
}

fn append_box_bone(
    verts: &mut Vec<[f32; 3]>,
    joints: &mut Vec<[u8; 4]>,
    weights: &mut Vec<[f32; 4]>,
    tris: &mut Vec<[u16; 3]>,
    lo: [f32; 3],
    hi: [f32; 3],
    joint_idx: u8,
) {
    let base = verts.len() as u16;
    let [x0, y0, z0] = lo;
    let [x1, y1, z1] = hi;
    let pts = [
        [x0, y0, z0],
        [x1, y0, z0],
        [x1, y0, z1],
        [x0, y0, z1],
        [x0, y1, z0],
        [x1, y1, z0],
        [x1, y1, z1],
        [x0, y1, z1],
    ];
    for p in pts {
        verts.push(p);
        joints.push([joint_idx, 0, 0, 0]);
        weights.push([1.0, 0.0, 0.0, 0.0]);
    }
    for [a, b, c] in [
        [0, 2, 1],
        [0, 3, 2],
        [4, 5, 6],
        [4, 6, 7],
        [0, 1, 5],
        [0, 5, 4],
        [1, 2, 6],
        [1, 6, 5],
        [2, 3, 7],
        [2, 7, 6],
        [3, 0, 4],
        [3, 4, 7],
    ] {
        tris.push([base + a, base + b, base + c]);
    }
}

// Builds a skinned dash + stomp + slash glTF character ("hips", "ankle.L", "hand.R")
// Sequence over [0.0 .. 1.0]s:
// - `hips`: pauses at x=-0.8 until t=0.40s, dashes rapidly to x=0.9 by t=0.80s
// - `ankle.L`: starts raised at world y=0.35, stomps & plants at world y=0.02 during t=0.20..0.34s, then lifts
// - `hand.R`: holds until t=0.42s, whips fast across [-0.5..+0.9] during t=0.42..0.65s
fn build_action_gltf(dir: &Path, name: &str, base_color: [f32; 4], time_scale: f32) {
    let mut verts = Vec::new();
    let mut joints = Vec::new();
    let mut weights = Vec::new();
    let mut tris = Vec::new();

    // Joint 0 = hips (node 1 at [0, 0.9, 0]): torso box
    append_box_bone(
        &mut verts,
        &mut joints,
        &mut weights,
        &mut tris,
        [-0.22, 0.70, -0.14],
        [0.22, 1.55, 0.14],
        0,
    );
    // Joint 1 = ankle.L (node 2, child of hips, rest local [0, -0.55, 0] -> world y=0.35): foot box
    append_box_bone(
        &mut verts,
        &mut joints,
        &mut weights,
        &mut tris,
        [-0.18, 0.27, -0.12],
        [-0.02, 0.43, 0.16],
        1,
    );
    // Joint 2 = hand.R (node 3, child of hips, rest local [0.35, 0.15, 0] -> world [0.35, 1.05, 0]): blade/hand
    append_box_bone(
        &mut verts,
        &mut joints,
        &mut weights,
        &mut tris,
        [0.25, 0.97, -0.08],
        [0.45, 1.15, 0.55],
        2,
    );

    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    let mut bin = Vec::new();
    for p in &verts {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
            bin.extend(p[k].to_le_bytes());
        }
    }
    let pos_len = bin.len();
    for j in &joints {
        bin.extend(j);
    }
    let jnt_len = bin.len() - pos_len;
    for w in &weights {
        for &val in w {
            bin.extend(val.to_le_bytes());
        }
    }
    let wgt_len = bin.len() - pos_len - jnt_len;
    for t in &tris {
        for &idx in t {
            bin.extend(idx.to_le_bytes());
        }
    }
    let idx_len = bin.len() - pos_len - jnt_len - wgt_len;
    while bin.len() % 4 != 0 {
        bin.push(0);
    }

    let ibm_off = bin.len();
    // Rest world positions: hips=[0,0.9,0], ankle.L=[0,0.35,0], hand.R=[0.35,1.05,0]
    for inv in [[0.0f32, -0.9, 0.0], [0.0, -0.35, 0.0], [-0.35, -1.05, 0.0]] {
        let mat = [
            1.0f32, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, inv[0], inv[1], inv[2],
            1.0,
        ];
        for v in mat {
            bin.extend(v.to_le_bytes());
        }
    }
    let ibm_len = 64 * 3;

    // Animation Track 0: hips translation
    let hips_times = [
        0.0f32,
        0.40 * time_scale,
        0.80 * time_scale,
        1.00 * time_scale,
    ];
    let hips_vals = [
        [-0.80f32, 0.90, 0.0],
        [-0.80, 0.90, 0.0],
        [0.90, 0.90, 0.0],
        [0.90, 0.90, 0.0],
    ];
    // Animation Track 1: ankle.L local translation (world y = 0.90 + local.y)
    // Stomps down to local y=-0.88 (world y=0.02) and holds 0.20..0.34, then lifts back up
    let ankle_times = [
        0.0f32,
        0.14 * time_scale,
        0.20 * time_scale,
        0.34 * time_scale,
        0.45 * time_scale,
        1.00 * time_scale,
    ];
    let ankle_vals = [
        [0.0f32, -0.55, 0.0],
        [0.0, -0.55, 0.0],
        [0.0, -0.88, 0.0],
        [0.0, -0.88, 0.0],
        [0.0, -0.50, 0.0],
        [0.0, -0.50, 0.0],
    ];
    // Animation Track 2: hand.R local translation (whips fast 0.42..0.65)
    let hand_times = [
        0.0f32,
        0.42 * time_scale,
        0.65 * time_scale,
        1.00 * time_scale,
    ];
    let hand_vals = [
        [0.35f32, 0.15, 0.0],
        [0.35, 0.15, 0.0],
        [-0.65, 0.35, 1.25],
        [-0.65, 0.35, 1.25],
    ];

    let push_f32s = |bin: &mut Vec<u8>, s: &[f32]| -> (usize, usize) {
        let off = bin.len();
        for &v in s {
            bin.extend(v.to_le_bytes());
        }
        (off, bin.len() - off)
    };
    let push_v3s = |bin: &mut Vec<u8>, s: &[[f32; 3]]| -> (usize, usize) {
        let off = bin.len();
        for v in s {
            for &c in v {
                bin.extend(c.to_le_bytes());
            }
        }
        (off, bin.len() - off)
    };

    let (ht_off, ht_len) = push_f32s(&mut bin, &hips_times);
    let (hv_off, hv_len) = push_v3s(&mut bin, &hips_vals);
    let (at_off, at_len) = push_f32s(&mut bin, &ankle_times);
    let (av_off, av_len) = push_v3s(&mut bin, &ankle_vals);
    let (rt_off, rt_len) = push_f32s(&mut bin, &hand_times);
    let (rv_off, rv_len) = push_v3s(&mut bin, &hand_vals);

    let bin_name = format!("{name}.bin");
    fs::write(dir.join(&bin_name), &bin).unwrap();
    let gltf = format!(
        r#"{{
  "asset": {{"version": "2.0"}},
  "scene": 0,
  "scenes": [{{"nodes": [0, 1]}}],
  "nodes": [
    {{"name": "Body", "mesh": 0, "skin": 0}},
    {{"name": "hips", "translation": [-0.8, 0.9, 0.0], "children": [2, 3]}},
    {{"name": "ankle.L", "translation": [0.0, -0.55, 0.0]}},
    {{"name": "hand.R", "translation": [0.35, 0.15, 0.0]}}
  ],
  "skins": [{{"joints": [1, 2, 3], "inverseBindMatrices": 4}}],
  "materials": [{{
    "name": "HeroMat",
    "pbrMetallicRoughness": {{
      "baseColorFactor": [{}, {}, {}, {}],
      "metallicFactor": 0.0,
      "roughnessFactor": 0.85
    }}
  }}],
  "meshes": [{{"primitives": [{{"attributes": {{"POSITION": 0, "JOINTS_0": 1, "WEIGHTS_0": 2}}, "indices": 3, "material": 0}}]}}],
  "animations": [{{
    "name": "Action",
    "samplers": [
      {{"input": 5, "interpolation": "LINEAR", "output": 6}},
      {{"input": 7, "interpolation": "LINEAR", "output": 8}},
      {{"input": 9, "interpolation": "LINEAR", "output": 10}}
    ],
    "channels": [
      {{"sampler": 0, "target": {{"node": 1, "path": "translation"}}}},
      {{"sampler": 1, "target": {{"node": 2, "path": "translation"}}}},
      {{"sampler": 2, "target": {{"node": 3, "path": "translation"}}}}
    ]
  }}],
  "buffers": [{{"byteLength": {total}, "uri": "{bin_name}"}}],
  "bufferViews": [
    {{"buffer": 0, "byteOffset": 0, "byteLength": {pos_len}}},
    {{"buffer": 0, "byteOffset": {pos_len}, "byteLength": {jnt_len}}},
    {{"buffer": 0, "byteOffset": {wgt_off}, "byteLength": {wgt_len}}},
    {{"buffer": 0, "byteOffset": {idx_off}, "byteLength": {idx_len}}},
    {{"buffer": 0, "byteOffset": {ibm_off}, "byteLength": {ibm_len}}},
    {{"buffer": 0, "byteOffset": {ht_off}, "byteLength": {ht_len}}},
    {{"buffer": 0, "byteOffset": {hv_off}, "byteLength": {hv_len}}},
    {{"buffer": 0, "byteOffset": {at_off}, "byteLength": {at_len}}},
    {{"buffer": 0, "byteOffset": {av_off}, "byteLength": {av_len}}},
    {{"buffer": 0, "byteOffset": {rt_off}, "byteLength": {rt_len}}},
    {{"buffer": 0, "byteOffset": {rv_off}, "byteLength": {rv_len}}}
  ],
  "accessors": [
    {{"bufferView": 0, "componentType": 5126, "count": {vc}, "type": "VEC3", "min": [{}, {}, {}], "max": [{}, {}, {}]}},
    {{"bufferView": 1, "componentType": 5121, "count": {vc}, "type": "VEC4"}},
    {{"bufferView": 2, "componentType": 5126, "count": {vc}, "type": "VEC4"}},
    {{"bufferView": 3, "componentType": 5123, "count": {ic}, "type": "SCALAR"}},
    {{"bufferView": 4, "componentType": 5126, "count": 3, "type": "MAT4"}},
    {{"bufferView": 5, "componentType": 5126, "count": 4, "type": "SCALAR", "min": [0.0], "max": [{time_scale}]}},
    {{"bufferView": 6, "componentType": 5126, "count": 4, "type": "VEC3"}},
    {{"bufferView": 7, "componentType": 5126, "count": 6, "type": "SCALAR", "min": [0.0], "max": [{time_scale}]}},
    {{"bufferView": 8, "componentType": 5126, "count": 6, "type": "VEC3"}},
    {{"bufferView": 9, "componentType": 5126, "count": 4, "type": "SCALAR", "min": [0.0], "max": [{time_scale}]}},
    {{"bufferView": 10, "componentType": 5126, "count": 4, "type": "VEC3"}}
  ]
}}"#,
        base_color[0],
        base_color[1],
        base_color[2],
        base_color[3],
        lo[0],
        lo[1],
        lo[2],
        hi[0],
        hi[1],
        hi[2],
        total = bin.len(),
        wgt_off = pos_len + jnt_len,
        idx_off = pos_len + jnt_len + wgt_len,
        vc = verts.len(),
        ic = tris.len() * 3,
    );
    fs::write(dir.join(format!("{name}.gltf")), gltf).unwrap();
}

#[test]
fn vfx_smoke_ink_ghost_and_impact_determinism() {
    let dir = temp_dir("primitives_determinism");
    build_action_gltf(&dir, "hero", [0.75, 0.45, 0.35, 1.0], 1.0);

    // 1. Soft-particle depth fade (`soft_depth: 0.5` vs `0.0`) on smoke intersecting floor/feet
    let render_smoke = |out_name: &str, soft: f64, threads: usize| -> Vec<u8> {
        let out = format!("{out_name}.png");
        run_cli(
            &dir,
            Some(threads),
            &format!(
                r#"{{
                  "op": "shot",
                  "model": "hero.gltf",
                  "clip": "Action",
                  "frame": 8,
                  "width": 160,
                  "height": 120,
                  "quality": "high",
                  "floor": true,
                  "floor_y": 0.0,
                  "background": {{"top": [140, 160, 185], "bottom": [95, 110, 130]}},
                  "camera_keys": [{{"frame": 0, "pos": [-0.6, 1.0, 3.0], "target": [0.0, 0.7, 0.0]}}],
                  "vfx_particles": [{{
                    "kind": "smoke",
                    "pos": [-0.8, 0.12, 0.25],
                    "t0": 0.0,
                    "t1": 0.1,
                    "count": 12,
                    "life_s": 0.8,
                    "size": [0.22, 0.55],
                    "alpha_erosion": 0.75,
                    "soft_depth": {soft},
                    "opacity": 0.85,
                    "seed": 11
                  }}],
                  "passes": ["rgb"],
                  "output": "{out}"
                }}"#
            ),
        );
        fs::read(dir.join(out)).unwrap()
    };
    let s_soft_t1 = render_smoke("smoke_soft_t1", 0.5, 1);
    let s_soft_t4 = render_smoke("smoke_soft_t4", 0.5, 4);
    let s_hard_t1 = render_smoke("smoke_hard_t1", 0.0, 1);
    assert_eq!(s_soft_t1, s_soft_t4, "smoke 1 vs 4 threads must match");
    assert_ne!(
        s_soft_t1, s_hard_t1,
        "soft_depth must soften floor/geometry intersection vs hard clip"
    );

    // 2. Ink puff + ghost_trail + impact_frames (`impact_flash` & `shockwave_warp`) parity across 1 vs 4 threads
    let render_combo = |dir_name: &str, threads: usize| -> (Vec<u8>, Vec<u8>) {
        fs::create_dir_all(dir.join(dir_name)).unwrap();
        run_cli(
            &dir,
            Some(threads),
            &format!(
                r#"{{
                  "op": "shot",
                  "model": "hero.gltf",
                  "clip": "Action",
                  "fps": 30,
                  "start_frame": 16,
                  "end_frame": 20,
                  "width": 160,
                  "height": 120,
                  "quality": "high",
                  "floor": false,
                  "background": {{"top": [165, 175, 195], "bottom": [110, 120, 140]}},
                  "camera_keys": [{{"frame": 0, "pos": [0.0, 1.0, 3.2], "target": [0.1, 0.9, 0.0]}}],
                  "vfx_particles": [{{
                    "kind": "ink_puff",
                    "attach": {{"actor": 0, "bone": "hand.R"}},
                    "t0": 0.45,
                    "t1": 0.60,
                    "count": 10,
                    "life_s": 0.65,
                    "alpha_erosion": 0.85,
                    "ink_edge": 0.65,
                    "soft_depth": 0.3,
                    "seed": 5
                  }}],
                  "ghost_trail": [{{
                    "actor": 0,
                    "t0": 0.40,
                    "t1": 0.85,
                    "step_frames": 2,
                    "count": 3,
                    "tint": [0.2, 0.7, 1.0],
                    "opacity": 0.65,
                    "rim_boost": 0.8
                  }}],
                  "impact_frames": [
                    {{"kind": "impact_flash", "mode": "invert", "t0": 0.60, "duration_frames": 1, "strength": 0.9}},
                    {{"kind": "shockwave_warp", "t0": 0.633, "duration_frames": 2, "center": [0.55, 0.45], "strength": 0.05, "radius_start": 0.05, "radius_end": 0.45, "ca": 0.5}}
                  ],
                  "passes": ["rgb"],
                  "format": "png_seq",
                  "output": "{dir_name}"
                }}"#
            ),
        );
        (
            fs::read(dir.join(dir_name).join("rgb_0018.png")).unwrap(),
            fs::read(dir.join(dir_name).join("rgb_0019.png")).unwrap(),
        )
    };
    let (flash_t1, wave_t1) = render_combo("combo_t1", 1);
    let (flash_t4, wave_t4) = render_combo("combo_t4", 4);
    assert_eq!(flash_t1, flash_t4, "impact_flash + ghost_trail parity");
    assert_eq!(wave_t1, wave_t4, "shockwave_warp + ink_puff parity");
    assert_ne!(flash_t1, wave_t1);
}

#[test]
fn motion_retiming_auto_syncs_event_triggers() {
    let dir = temp_dir("trigger_retiming");
    build_action_gltf(&dir, "hero", [0.80, 0.45, 0.35, 1.0], 1.0);
    // Retimed 0.5x-speed version of the exact same clip (stomp 0.20s -> 0.40s, slash 0.42s -> 0.84s)
    build_action_gltf(&dir, "hero_slow", [0.80, 0.45, 0.35, 1.0], 2.0);

    let run_triggered_shot = |model: &str,
                              out_dir: &str,
                              end_frame: usize,
                              threads: usize|
     -> Val {
        fs::create_dir_all(dir.join(out_dir)).unwrap();
        run_cli(
            &dir,
            Some(threads),
            &format!(
                r#"{{
                  "op": "shot",
                  "model": "{model}",
                  "clip": "Action",
                  "fps": 30,
                  "start_frame": 0,
                  "end_frame": {end_frame},
                  "width": 128,
                  "height": 96,
                  "quality": "balanced",
                  "hitstops": [{{"t": 0.50, "duration_s": 0.12}}],
                  "camera_keys": [{{"frame": 0, "pos": [0.0, 1.0, 3.2], "target": [0.0, 0.8, 0.0]}}],
                  "vfx_particles": [
                    {{
                      "kind": "ink_puff",
                      "count": 8,
                      "trigger": {{"kind": "on_contact", "bone": "ankle.L", "height": 0.05, "speed": 1.2}}
                    }},
                    {{
                      "kind": "sparks",
                      "attach": {{"actor": 0, "bone": "hand.R"}},
                      "count": 10,
                      "trigger": {{"kind": "on_hitstop"}}
                    }}
                  ],
                  "vfx_trails": [{{
                    "bone": "hand.R",
                    "tip_offset": [0, 0.2, 0.4],
                    "trigger": {{"kind": "bone_speed_above", "bone": "hand.R", "threshold": 2.0}}
                  }}],
                  "ghost_trail": [{{
                    "actor": 0,
                    "step_frames": 2,
                    "count": 3,
                    "trigger": {{"kind": "bone_speed_above", "bone": "hand.R", "threshold": 2.0}}
                  }}],
                  "impact_frames": [{{
                    "kind": "shockwave_warp",
                    "attach": {{"actor": 0, "bone": "hand.R"}},
                    "trigger": {{"kind": "on_hitstop"}}
                  }}],
                  "passes": ["rgb"],
                  "format": "png_seq",
                  "output": "{out_dir}"
                }}"#
            ),
        )
    };

    let res_fast = run_triggered_shot("hero.gltf", "fast_t1", 30, 1);
    let res_fast_t4 = run_triggered_shot("hero.gltf", "fast_t4", 30, 4);
    assert_eq!(
        fs::read(dir.join("fast_t1").join("rgb_0016.png")).unwrap(),
        fs::read(dir.join("fast_t4").join("rgb_0016.png")).unwrap()
    );
    assert_eq!(
        res_fast.get("result").get("vfx_triggers"),
        res_fast_t4.get("result").get("vfx_triggers")
    );

    // Exact same VFX trigger block applied to the 0.5x retimed model
    let res_slow = run_triggered_shot("hero_slow.gltf", "slow_t1", 60, 1);

    let first_fired = |reply: &Val, src: &str, kind: &str| -> usize {
        for tr in reply.get("result").get("vfx_triggers").as_arr() {
            if tr.get("source").as_str() == src && tr.get("kind").as_str() == kind {
                let fs = tr.get("fired_frames").as_arr();
                assert!(!fs.is_empty(), "{src} / {kind} did not fire: {tr:?}");
                return fs[0].as_f64() as usize;
            }
        }
        panic!("missing trigger record {src} / {kind}");
    };

    let contact_fast = first_fired(&res_fast, "vfx_particle", "on_contact");
    let contact_slow = first_fired(&res_slow, "vfx_particle", "on_contact");
    assert!(
        contact_slow >= contact_fast + 4,
        "retimed contact should fire ~2x later automatically: fast={contact_fast}, slow={contact_slow}"
    );

    let speed_fast = first_fired(&res_fast, "vfx_trail", "bone_speed_above");
    let speed_slow = first_fired(&res_slow, "vfx_trail", "bone_speed_above");
    assert!(
        speed_slow >= speed_fast + 8,
        "retimed bone_speed_above should shift automatically: fast={speed_fast}, slow={speed_slow}"
    );

    let hs_frame = first_fired(&res_fast, "vfx_particle", "on_hitstop");
    assert_eq!(hs_frame, 15, "0.50s hitstop @ 30fps fires at frame 15");
    let sw_frame = first_fired(&res_fast, "impact_frames", "on_hitstop");
    assert_eq!(sw_frame, 15);
}

#[test]
fn visual_readability_detects_low_contrast_occlusion_and_clipping_without_override() {
    let dir = temp_dir("readability");
    // Dark charcoal character ([0.06, 0.06, 0.07]) on dark background ([14, 14, 18])
    build_action_gltf(&dir, "dark_hero", [0.06, 0.06, 0.07, 1.0], 1.0);

    // Camera angled so side/grazing faces show Fresnel rim_light separation cleanly
    let low_reply = run_cli(
        &dir,
        Some(2),
        r#"{
          "op": "shot",
          "model": "dark_hero.gltf",
          "clip": "Action",
          "frame": 5,
          "width": 128,
          "height": 96,
          "quality": "high",
          "lighting": "dramatic",
          "exposure": 0.45,
          "floor": false,
          "background": {"top": [14, 14, 18], "bottom": [12, 12, 16]},
          "camera_keys": [{"frame": 0, "pos": [0.35, 1.25, 2.4], "target": [-0.8, 0.9, 0.0]}],
          "passes": ["rgb"],
          "output": "dark_low.png"
        }"#,
    );

    let vr_metric = low_reply.get("metrics").get("visual_readability");
    let vr_result = low_reply.get("result").get("visual_readability");
    assert_eq!(vr_metric, vr_result);
    assert_eq!(vr_metric.get("status").as_str(), "warn");
    assert!(vr_metric.get("figure_ground_contrast").as_f64() < 0.28);
    assert!(
        vr_metric
            .get("warnings")
            .as_arr()
            .iter()
            .any(|w| w.as_str() == "low_figure_ground_contrast"),
        "expected low_figure_ground_contrast warning: {vr_metric:?}"
    );
    assert!(
        !vr_metric.get("hints").as_arr().is_empty(),
        "expected remediation hint on low contrast"
    );

    // No Silent Override proof: rendered scene stays genuinely dark (mean RGB channel < 28)
    let (_, _, dark_px) = decode_stored_png_rgb(&dir.join("dark_low.png"));
    let mean_rgb: f64 = dark_px
        .iter()
        .map(|p| (p[0] as f64 + p[1] as f64 + p[2] as f64) / 3.0)
        .sum::<f64>()
        / dark_px.len().max(1) as f64;
    assert!(
        mean_rgb < 28.0,
        "sensor must never brighten/override dark render silently: mean_rgb={mean_rgb:.2}"
    );

    // Fixing dark-on-dark with rim_light separates hero silhouette cleanly
    let rim_reply = run_cli(
        &dir,
        Some(2),
        r#"{
          "op": "shot",
          "model": "dark_hero.gltf",
          "clip": "Action",
          "frame": 5,
          "width": 128,
          "height": 96,
          "quality": "high",
          "lighting": "dramatic",
          "exposure": 0.85,
          "floor": false,
          "rim_light": {"strength": 4.5, "power": 1.6, "color": [1.8, 2.2, 3.0], "backlit": 0.0},
          "background": {"top": [14, 14, 18], "bottom": [12, 12, 16]},
          "camera_keys": [{"frame": 0, "pos": [0.35, 1.25, 2.4], "target": [-0.8, 0.9, 0.0]}],
          "passes": ["rgb"],
          "output": "dark_rim.png"
        }"#,
    );
    let fg_low = vr_metric.get("figure_ground_contrast").as_f64();
    let fg_rim = rim_reply
        .get("metrics")
        .get("visual_readability")
        .get("figure_ground_contrast")
        .as_f64();
    assert!(
        fg_rim > fg_low + 0.15,
        "rim_light + bright outline should boost contrast score: low={fg_low:.3}, rim={fg_rim:.3}"
    );

    // Heavy opaque VFX occlusion + high exposure clipping trigger corresponding warnings
    let occ_clip_reply = run_cli(
        &dir,
        Some(2),
        r#"{
          "op": "shot",
          "renderer": "cpu",
          "model": "dark_hero.gltf",
          "clip": "Action",
          "frame": 5,
          "width": 128,
          "height": 96,
          "quality": "high",
          "exposure": 8.0,
          "floor": true,
          "background": {"top": [60, 70, 90], "bottom": [40, 50, 70]},
          "camera_keys": [{"frame": 0, "pos": [-0.8, 1.0, 2.6], "target": [-0.8, 0.9, 0.0]}],
          "vfx_particles": [{
            "kind": "smoke",
            "pos": [-0.8, 1.0, 0.6],
            "t0": 0.0,
            "t1": 0.05,
            "count": 20,
            "size": [1.6, 1.6],
            "color": [[1.0, 1.0, 1.0], [1.0, 1.0, 1.0]],
            "intensity": 6.0,
            "opacity": 1.0,
            "soft_depth": 0.0
          }],
          "passes": ["rgb"],
          "output": "occ_clip.png"
        }"#,
    );
    let vr_occ = occ_clip_reply.get("metrics").get("visual_readability");
    let warns: Vec<&str> = vr_occ
        .get("warnings")
        .as_arr()
        .iter()
        .map(|w| w.as_str())
        .collect();
    assert!(
        warns.contains(&"high_vfx_silhouette_occlusion"),
        "expected high_vfx_silhouette_occlusion warning: {vr_occ:?}"
    );
    assert!(
        warns.contains(&"hdr_highlight_clipping"),
        "expected hdr_highlight_clipping warning: {vr_occ:?}"
    );
}
