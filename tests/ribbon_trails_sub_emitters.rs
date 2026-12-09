use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};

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

struct TempDir(std::path::PathBuf);

impl TempDir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "formframe_ribbon_{}_{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(dir.join("frames")).unwrap();
        build_action_gltf(&dir, "hero", [0.75, 0.45, 0.35, 1.0], 1.0);
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn submit(dir: &Path, extra_fields: &str) -> std::process::Output {
    let job = format!(
        r#"{{"op":"shot","model":"hero.gltf","clip":"Action","fps":30,"start_frame":16,"end_frame":18,"width":160,"height":90,"quality":"fast",{extra_fields},"format":"png_seq","output":"frames"}}"#
    );
    let mut child = Command::new(env!("CARGO_BIN_EXE_formframe"))
        .current_dir(dir)
        .args([
            "submit",
            "--standalone",
            "--cpu-pct",
            "100",
            "--renderer",
            "cpu",
            "--json",
            "-",
        ])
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
    child.wait_with_output().unwrap()
}

fn assert_frames_written(dir: &Path) {
    for frame in 16..=18 {
        assert!(
            dir.join("frames")
                .join(format!("rgb_{frame:04}.png"))
                .is_file()
        );
    }
}

#[test]
fn ribbon_cpu_shot_creates_three_frames() {
    let tmp = TempDir::new();
    let output = submit(
        &tmp.0,
        r#""ribbon_trails":[{"bone":"hand.R","base_offset":[0,0,0],"tip_offset":[0,0,1],"color":[2,1,0.5],"subdivisions":4}]"#,
    );
    assert!(
        output.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_frames_written(&tmp.0);
}

#[test]
fn sub_emitters_cpu_shot_creates_three_frames() {
    let tmp = TempDir::new();
    let output = submit(
        &tmp.0,
        r#""vfx_particles":[{"kind":"sparks","pos":[0,0.3,0],"t0":0.3,"count":8,"speed":2,"gravity":-9,"life_s":0.5,"sub_emitters":[{"on":"collision","emitter":{"kind":"dust","count":4,"life_s":0.3},"inherit_velocity":0.3},{"on":"expire","emitter":{"kind":"embers","count":3},"probability":0.5}]}]"#,
    );
    assert!(
        output.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_frames_written(&tmp.0);
}

#[test]
fn nested_sub_emitters_are_rejected() {
    let tmp = TempDir::new();
    let output = submit(
        &tmp.0,
        r#""vfx_particles":[{"kind":"sparks","pos":[0,0.3,0],"sub_emitters":[{"on":"expire","emitter":{"kind":"dust","pos":[0,0,0]}}]}]"#,
    );
    assert!(!output.status.success());
    assert!(!tmp.0.join("frames").join("rgb_0016.png").exists());
}
