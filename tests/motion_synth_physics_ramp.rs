mod common;
use common::json::{Val, parse_json};

use std::{
    fs,
    path::{Path, PathBuf},
};

fn run_cli(cwd: &Path, threads: Option<usize>, json: &str) -> (i32, Val) {
    let thread_count = threads.map(|t| t.to_string());
    let mut args = vec!["submit", "--standalone", "--json", "-"];
    if let Some(ref t) = thread_count {
        args.extend(["--threads", t.as_str()]);
    }
    let out = common::run_cli(&args, Some(json), Some(cwd));
    let stdout = String::from_utf8(out.stdout).unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    let code = out.status.code().unwrap_or(1);
    assert_eq!(
        code, 0,
        "formframe failed:\nstdout={stdout}\nstderr={stderr}"
    );
    let v = parse_json(&stdout);
    assert_eq!(v.get("error"), &Val::Null, "unexpected error: {v:?}");
    (code, v)
}

fn append_subdivided_box(
    verts: &mut Vec<[f32; 3]>,
    tris: &mut Vec<[u16; 3]>,
    lo: [f32; 3],
    hi: [f32; 3],
    segs_y: usize,
) {
    let base = verts.len() as u16;
    let [x0, y0, z0] = lo;
    let [x1, y1, z1] = hi;
    for k in 0..=segs_y {
        let y = y0 + (y1 - y0) * (k as f32 / segs_y as f32);
        verts.push([x0, y, z0]);
        verts.push([x1, y, z0]);
        verts.push([x1, y, z1]);
        verts.push([x0, y, z1]);
    }
    for k in 0..segs_y {
        let r0 = base + (k as u16) * 4;
        let r1 = r0 + 4;
        for side_i in 0..4u16 {
            let next = (side_i + 1) % 4;
            tris.push([r0 + side_i, r1 + next, r0 + next]);
            tris.push([r0 + side_i, r1 + side_i, r1 + next]);
        }
    }
    tris.push([base, base + 1, base + 2]);
    tris.push([base, base + 2, base + 3]);
    let top = base + (segs_y as u16) * 4;
    tris.push([top, top + 2, top + 1]);
    tris.push([top, top + 3, top + 2]);
}

fn build_static_humanoid_gltf(dir: &Path, name: &str) {
    let mut verts = Vec::new();
    let mut tris = Vec::new();
    append_subdivided_box(
        &mut verts,
        &mut tris,
        [-0.18, 0.80, -0.09],
        [0.18, 1.52, 0.09],
        4,
    );
    append_subdivided_box(
        &mut verts,
        &mut tris,
        [-0.09, 1.52, -0.08],
        [0.09, 1.78, 0.08],
        2,
    );
    append_subdivided_box(
        &mut verts,
        &mut tris,
        [0.18, 1.34, -0.05],
        [0.66, 1.48, 0.05],
        2,
    );
    append_subdivided_box(
        &mut verts,
        &mut tris,
        [-0.66, 1.34, -0.05],
        [-0.18, 1.48, 0.05],
        2,
    );
    append_subdivided_box(
        &mut verts,
        &mut tris,
        [0.05, 0.00, -0.07],
        [0.17, 0.82, 0.07],
        4,
    );
    append_subdivided_box(
        &mut verts,
        &mut tris,
        [-0.17, 0.00, -0.07],
        [-0.05, 0.82, 0.07],
        4,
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
    for t in &tris {
        for &idx in t {
            bin.extend(idx.to_le_bytes());
        }
    }
    let idx_len = bin.len() - pos_len;
    let bin_name = format!("{name}.bin");
    fs::write(dir.join(&bin_name), &bin).unwrap();
    let gltf = format!(
        r#"{{
  "asset": {{"version": "2.0"}},
  "scene": 0,
  "scenes": [{{"nodes": [0]}}],
  "nodes": [{{"name": "Body", "mesh": 0}}],
  "meshes": [{{"primitives": [{{"attributes": {{"POSITION": 0}}, "indices": 1}}]}}],
  "buffers": [{{"byteLength": {}, "uri": "{bin_name}"}}],
  "bufferViews": [
    {{"buffer": 0, "byteOffset": 0, "byteLength": {pos_len}}},
    {{"buffer": 0, "byteOffset": {pos_len}, "byteLength": {idx_len}}}
  ],
  "accessors": [
    {{"bufferView": 0, "componentType": 5126, "count": {}, "type": "VEC3", "min": [{},{},{}], "max": [{},{},{}]}},
    {{"bufferView": 1, "componentType": 5123, "count": {}, "type": "SCALAR"}}
  ]
}}"#,
        bin.len(),
        verts.len(),
        lo[0],
        lo[1],
        lo[2],
        hi[0],
        hi[1],
        hi[2],
        tris.len() * 3,
    );
    fs::write(dir.join(format!("{name}.gltf")), gltf).unwrap();
}

// Skinned hero with torso/chest + 2-bone trailing cape chain (`cape_01` -> `cape_02`)
fn build_caped_character_gltf(dir: &Path, name: &str) {
    let mut verts: Vec<[f32; 3]> = Vec::new();
    let mut joints: Vec<[u8; 4]> = Vec::new();
    let mut weights: Vec<[f32; 4]> = Vec::new();
    let mut tris: Vec<[u16; 3]> = Vec::new();

    // Box 1: Torso mesh bound rigidly to node 2 (chest)
    let start_torso = verts.len();
    append_subdivided_box(
        &mut verts,
        &mut tris,
        [-0.18, 0.8, -0.1],
        [0.18, 1.5, 0.1],
        2,
    );
    for _ in start_torso..verts.len() {
        joints.push([1, 0, 0, 0]); // joint index 1 -> node 2 (chest)
        weights.push([1.0, 0.0, 0.0, 0.0]);
    }

    // Box 2: Upper cape bound to joint index 2 -> node 3 (`cape_01`)
    let start_c1 = verts.len();
    append_subdivided_box(
        &mut verts,
        &mut tris,
        [-0.15, 0.85, -0.18],
        [0.15, 1.35, -0.11],
        2,
    );
    for _ in start_c1..verts.len() {
        joints.push([2, 0, 0, 0]);
        weights.push([1.0, 0.0, 0.0, 0.0]);
    }

    // Box 3: Lower cape bound to joint index 3 -> node 4 (`cape_02`)
    let start_c2 = verts.len();
    append_subdivided_box(
        &mut verts,
        &mut tris,
        [-0.15, 0.35, -0.18],
        [0.15, 0.85, -0.11],
        2,
    );
    for _ in start_c2..verts.len() {
        joints.push([3, 0, 0, 0]);
        weights.push([1.0, 0.0, 0.0, 0.0]);
    }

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
    // 4 inverse bind matrices matching nodes [1: pelvis(0,0.8,0), 2: chest(0,1.35,0), 3: cape_01(0,1.35,-0.14), 4: cape_02(0,0.85,-0.14)]
    let translations = [
        [0.0f32, -0.8, 0.0],
        [0.0, -1.35, 0.0],
        [0.0, -1.35, 0.14],
        [0.0, -0.85, 0.14],
    ];
    for t in translations {
        let mut mat = [
            1.0f32, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, t[0], t[1], t[2], 1.0,
        ];
        for v in &mut mat {
            bin.extend(v.to_le_bytes());
        }
    }
    let ibm_len = 64 * 4;
    let bin_name = format!("{name}.bin");
    fs::write(dir.join(&bin_name), &bin).unwrap();
    let gltf = format!(
        r#"{{
  "asset": {{"version": "2.0"}},
  "scene": 0,
  "scenes": [{{"nodes": [0, 1]}}],
  "nodes": [
    {{"name": "Body", "mesh": 0, "skin": 0}},
    {{"name": "pelvis", "translation": [0, 0.8, 0], "children": [2]}},
    {{"name": "chest", "translation": [0, 0.55, 0], "children": [3]}},
    {{"name": "cape_01", "translation": [0, 0, -0.14], "children": [4]}},
    {{"name": "cape_02", "translation": [0, -0.5, 0]}}
  ],
  "skins": [{{"joints": [1, 2, 3, 4], "inverseBindMatrices": 4}}],
  "meshes": [{{"primitives": [{{"attributes": {{"POSITION": 0, "JOINTS_0": 1, "WEIGHTS_0": 2}}, "indices": 3}}]}}],
  "buffers": [{{"byteLength": {}, "uri": "{bin_name}"}}],
  "bufferViews": [
    {{"buffer": 0, "byteOffset": 0, "byteLength": {pos_len}}},
    {{"buffer": 0, "byteOffset": {pos_len}, "byteLength": {jnt_len}}},
    {{"buffer": 0, "byteOffset": {}, "byteLength": {wgt_len}}},
    {{"buffer": 0, "byteOffset": {}, "byteLength": {idx_len}}},
    {{"buffer": 0, "byteOffset": {ibm_off}, "byteLength": {ibm_len}}}
  ],
  "accessors": [
    {{"bufferView": 0, "componentType": 5126, "count": {}, "type": "VEC3", "min": [{},{},{}], "max": [{},{},{}]}},
    {{"bufferView": 1, "componentType": 5121, "count": {}, "type": "VEC4"}},
    {{"bufferView": 2, "componentType": 5126, "count": {}, "type": "VEC4"}},
    {{"bufferView": 3, "componentType": 5123, "count": {}, "type": "SCALAR"}},
    {{"bufferView": 4, "componentType": 5126, "count": 4, "type": "MAT4"}}
  ]
}}"#,
        bin.len(),
        pos_len + jnt_len,
        pos_len + jnt_len + wgt_len,
        verts.len(),
        lo[0],
        lo[1],
        lo[2],
        hi[0],
        hi[1],
        hi[2],
        verts.len(),
        verts.len(),
        tris.len() * 3,
    );
    fs::write(dir.join(format!("{name}.gltf")), gltf).unwrap();
}

#[test]
fn videoless_keyposes_and_additive_micro_motion() {
    let dir = common::temp_dir(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test_motion_synth_physics")
            .join("videoless_keypose_micro"),
    );
    build_static_humanoid_gltf(&dir, "static_hero");

    run_cli(
        &dir,
        Some(2),
        r#"{"op":"rig","model":"static_hero.gltf","output":"rigged.glb","voxel_res":44}"#,
    );

    // 1. Videoless keypose synthesis with anticipation + overshoot + settle + weapon-tip IK + planted feet
    let (_, syn) = run_cli(
        &dir,
        Some(2),
        r#"{
          "op": "clip-edit",
          "model": "rigged.glb",
          "clip": "Slash",
          "output": "slash.glb",
          "frames": 25,
          "fps": 30,
          "keyposes": [
            {
              "frame": 0,
              "curve": "anticipation",
              "torso_tilt_deg": [0, 0, 0],
              "ik": [
                {"chain": "arm.R", "target": [-0.35, 1.35, 0.30], "tip_offset": [0, 0.35, 0]},
                {"chain": "leg.L", "offset": [0, 0, 0]},
                {"chain": "leg.R", "offset": [0, 0, 0]}
              ]
            },
            {
              "frame": 8,
              "curve": "overshoot",
              "root_offset": [0, 0, 0.16],
              "torso_tilt_deg": [12, -20, 0],
              "ik": [
                {"chain": "arm.R", "target": [-0.10, 1.32, 0.68], "tip_offset": [0, 0.35, 0]},
                {"chain": "leg.L", "offset": [0, 0, 0]},
                {"chain": "leg.R", "offset": [0, 0, 0]}
              ]
            },
            {
              "frame": 16,
              "curve": "settle",
              "root_offset": [0, 0, 0.30],
              "torso_tilt_deg": [14, -18, 0],
              "ik": [
                {"chain": "arm.R", "target": [0.12, 1.25, 0.85], "tip_offset": [0, 0.35, 0]},
                {"chain": "leg.L", "offset": [0, 0, 0]},
                {"chain": "leg.R", "offset": [0, 0, 0]}
              ]
            },
            {
              "frame": 24,
              "root_offset": [0, 0, 0.05],
              "torso_tilt_deg": [2, -4, 0]
            }
          ]
        }"#,
    );
    let syn_r = syn.get("result");
    assert_eq!(syn_r.get("frames").as_f64(), 25.0);
    assert!(
        syn_r
            .get("applied_edits")
            .as_arr()
            .iter()
            .any(|v| v.as_str() == "keyposes")
    );

    // Keypose IK: a foot planted where it rests is in reach; a hand goal 3 m out is reported and warned.
    let (_, keyed) = run_cli(
        &dir,
        Some(2),
        r#"{"op":"clip-edit","model":"rigged.glb","clip":"Reach","output":"reach_keys.glb","frames":11,"fps":30,
            "keyposes":[{"frame":0,"ik":[{"chain":"leg.L","offset":[0,0,0]},{"chain":"arm.R","target":[3,1.35,0]}]},{"frame":10}]}"#,
    );
    let kr = keyed.get("result");
    let rows = kr.get("keypose_ik_report").as_arr();
    assert_eq!(rows[0].get("unreachable_deficit_m"), &Val::Null, "{kr:?}");
    assert!(
        rows[1].get("unreachable_deficit_m").as_f64() > 2.0,
        "{kr:?}"
    );
    assert_eq!(rows[1].get("unreachable_frames").as_str(), "0", "{kr:?}");
    let warnings = kr.get("warnings").as_arr();
    assert!(
        warnings.iter().any(|w| w
            .as_str()
            .starts_with("keyposes[0].ik[1]: target out of reach")),
        "{warnings:?}"
    );
    assert!(
        !warnings
            .iter()
            .any(|w| w.as_str().starts_with("keyposes[0].ik[0]")),
        "{warnings:?}"
    );

    // Verify anticipation pullback (< 0) at frame 2 and overshoot (> 0.30) at frame 14 on pelvis Z
    let (_, samp) = run_cli(
        &dir,
        Some(1),
        r#"{"op":"sample","model":"slash.glb","clip":"Slash","bones":["pelvis","hand.R","foot.L"],"frames":[0,2,8,14,16,24],"fps":30}"#,
    );
    let rows = samp.get("result").as_arr();
    let pelvis_z = |i: usize| rows[i].get("pelvis").as_arr()[2].as_f64();
    let z0 = pelvis_z(0);
    let z_ant = pelvis_z(1);
    let z_mid = pelvis_z(2);
    let z_ovr = pelvis_z(3);
    let z_end = pelvis_z(4);
    assert!(
        z_ant < z0 - 0.005,
        "expected anticipation pullback z_ant={z_ant} < z0={z0}"
    );
    assert!(
        (z_mid - z0 - 0.16).abs() < 0.015,
        "expected exact mid keypose root_offset"
    );
    assert!(
        z_ovr > z_end + 0.01,
        "expected overshoot past frame 16 z_ovr={z_ovr} > z_end={z_end}"
    );

    // Verify planted left foot stays near rest during keyposes 0..16
    let foot_y = |i: usize| rows[i].get("foot.L").as_arr()[1].as_f64();
    let fy0 = foot_y(0);
    let fy_end = foot_y(4);
    assert!(
        (fy0 - fy_end).abs() < 0.08,
        "foot drifted vertically: {fy0} vs {fy_end}"
    );

    // 2. Additive micro-motion layer: breathing + idle_sway + look_at with lag
    let (_, micro) = run_cli(
        &dir,
        Some(1),
        r#"{
          "op": "clip-edit",
          "model": "slash.glb",
          "source_clip": "Slash",
          "clip": "SlashAlive",
          "output": "slash_alive.glb",
          "breathing": {"chest_deg": 4.0, "spine_deg": 2.0, "loop_safe": true},
          "idle_sway": {"pelvis_shift_m": 0.02, "spine_counter_deg": 2.5, "loop_safe": true},
          "look_at": {"target_keys": [[0, 0.0, 1.65, 2.0], [8, 2.0, 1.65, 0.5]], "lag_s": 0.18, "neck_share": 0.45}
        }"#,
    );
    let applied: Vec<&str> = micro
        .get("result")
        .get("applied_edits")
        .as_arr()
        .iter()
        .map(Val::as_str)
        .collect();
    assert!(applied.contains(&"breathing"));
    assert!(applied.contains(&"idle_sway"));
    assert!(applied.contains(&"look_at"));

    let (_, sc) = run_cli(
        &dir,
        Some(1),
        r#"{"op":"score","model":"slash_alive.glb","clip":"SlashAlive","fps":30}"#,
    );
    assert!(sc.get("result").get("dynamics") != &Val::Null);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn physics_baking_matches_runtime_shot_export_parity() {
    let dir = common::temp_dir(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test_motion_synth_physics")
            .join("physics_bake_parity"),
    );
    build_caped_character_gltf(&dir, "caped");

    // Create base driving sway motion
    run_cli(
        &dir,
        Some(1),
        r#"{
          "op": "clip-edit",
          "model": "caped.gltf",
          "clip": "Sway",
          "output": "sway.glb",
          "frames": 21,
          "fps": 30,
          "keyposes": [
            {"frame": 0, "curve": "ease_in_out", "root_offset": [0, 0, 0], "bone_rot_deg": {"chest": [0, 0, 0]}},
            {"frame": 10, "curve": "ease_in_out", "root_offset": [0.4, 0, 0], "bone_rot_deg": {"chest": [12, 25, 0]}},
            {"frame": 20, "root_offset": [0, 0, 0], "bone_rot_deg": {"chest": [0, 0, 0]}}
          ]
        }"#,
    );

    // Bake 120Hz spring_chains + wind into standard glTF 2.0 tracks (uncompressed + compressed)
    let (_, baked) = run_cli(
        &dir,
        Some(1),
        r#"{
          "op": "clip-edit",
          "model": "sway.glb",
          "source_clip": "Sway",
          "clip": "Sway",
          "output": "baked.glb",
          "bake_physics": {
            "spring_chains": [{"Bones": ["cape_01", "cape_02"], "Hz": 2.4, "Zeta": 0.25, "LeafLen": 0.4}],
            "wind": [0, 0, -0.8]
          }
        }"#,
    );
    let br = baked.get("result");
    assert_eq!(br.get("physics_baked").get("spring_bones").as_f64(), 2.0);
    // A gentle sway drives the springs with no guard stepping in: stable, nothing to warn about.
    let pb = br.get("physics_baked");
    assert!(pb.get("stable").as_bool(), "{pb:?}");
    assert_eq!(pb.get("guards").get("reset_steps").as_f64(), 0.0, "{pb:?}");
    assert!(
        !br.get("warnings")
            .as_arr()
            .iter()
            .any(|w| w.as_str().starts_with("bake_physics:")),
        "{br:?}"
    );
    // The same bake with the body teleported 30 m at frame 10 (7.5 m per 120 Hz step): the springs
    // restart there, and the bake says so.
    let (_, cut) = run_cli(
        &dir,
        Some(1),
        r#"{"op":"clip-edit","model":"sway.glb","source_clip":"Sway","clip":"Cut","output":"baked_cut.glb",
            "deltas":[{"bone":"pelvis","trans":[0,0,30],"from_frame":10}],
            "bake_physics":{"spring_chains":[{"Bones":["cape_01","cape_02"],"Hz":2.4,"Zeta":0.25,"LeafLen":0.4}],"wind":[0,0,-0.8]}}"#,
    );
    let cr = cut.get("result");
    let resets = cr.get("physics_baked").get("guards").get("reset_steps");
    assert!(resets.as_f64() >= 1.0, "{cr:?}");
    let cut_warning =
        "bake_physics: an anchor jumped more than 3 m within one 120 Hz step on frames 10, so";
    assert!(
        cr.get("warnings")
            .as_arr()
            .iter()
            .any(|w| w.as_str().starts_with(cut_warning)),
        "{cr:?}"
    );
    assert!(
        br.get("applied_edits")
            .as_arr()
            .iter()
            .any(|v| v.as_str() == "bake_physics")
    );

    let (_, comp) = run_cli(
        &dir,
        Some(1),
        r#"{
          "op": "clip-edit",
          "model": "sway.glb",
          "source_clip": "Sway",
          "clip": "Sway",
          "output": "baked_comp.glb",
          "bake_physics": {
            "spring_chains": [{"Bones": ["cape_01", "cape_02"], "Hz": 2.4, "Zeta": 0.25, "LeafLen": 0.4}],
            "wind": [0, 0, -0.8]
          },
          "compress_tol_deg": 0.3
        }"#,
    );
    let kb = comp.get("result").get("keyframes_before").as_f64();
    let ka = comp.get("result").get("keyframes_after").as_f64();
    assert!(ka < kb, "expected compression ka={ka} < kb={kb}");

    // Export Parity Check:
    // (A) Runtime spring_chains + wind in `shot` vs (B) Baked GLB with ZERO runtime physics
    fs::create_dir_all(dir.join("shot_runtime")).unwrap();
    fs::create_dir_all(dir.join("shot_baked")).unwrap();
    run_cli(
        &dir,
        Some(2),
        r#"{
          "op": "shot",
          "model": "sway.glb",
          "clip": "Sway",
          "fps": 30,
          "start_frame": 0,
          "end_frame": 20,
          "width": 128,
          "height": 128,
          "camera": {"pos": [1.8, 1.2, 2.2], "target": [0.1, 0.9, -0.1]},
          "spring_chains": [{"Bones": ["cape_01", "cape_02"], "Hz": 2.4, "Zeta": 0.25, "LeafLen": 0.4}],
          "wind": [0, 0, -0.8],
          "passes": ["rgb"],
          "format": "png_seq",
          "output": "shot_runtime"
        }"#,
    );
    run_cli(
        &dir,
        Some(2),
        r#"{
          "op": "shot",
          "model": "baked.glb",
          "clip": "Sway",
          "fps": 30,
          "start_frame": 0,
          "end_frame": 20,
          "width": 128,
          "height": 128,
          "camera": {"pos": [1.8, 1.2, 2.2], "target": [0.1, 0.9, -0.1]},
          "passes": ["rgb"],
          "format": "png_seq",
          "output": "shot_baked"
        }"#,
    );

    // Rendered PNG frames across runtime physics vs baked GLB must match byte-for-byte!
    for f in [0, 5, 10, 15, 20] {
        let a = fs::read(dir.join("shot_runtime").join(format!("rgb_{f:04}.png"))).unwrap();
        let b = fs::read(dir.join("shot_baked").join(format!("rgb_{f:04}.png"))).unwrap();
        assert_eq!(a, b, "Export Parity PNG mismatch at frame {f}");
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn speed_ramp_synchronizes_all_subsystems_and_is_deterministic() {
    let dir = common::temp_dir(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test_motion_synth_physics")
            .join("speed_ramp_det"),
    );
    build_caped_character_gltf(&dir, "caped");
    run_cli(
        &dir,
        Some(1),
        r#"{
          "op": "clip-edit",
          "model": "caped.gltf",
          "clip": "Move",
          "output": "move.glb",
          "frames": 31,
          "fps": 30,
          "keyposes": [
            {"frame": 0, "curve": "linear", "root_offset": [0, 0, 0]},
            {"frame": 30, "root_offset": [1.0, 0, 0]}
          ]
        }"#,
    );

    // 1. Uniform baseline camera + motion
    run_cli(
        &dir,
        Some(2),
        r#"{
          "op": "shot",
          "model": "move.glb",
          "clip": "Move",
          "fps": 30,
          "width": 128,
          "height": 128,
          "passes": [],
          "camera_keys": [
            {"frame": 0, "pos": [0, 1.2, 3.0], "target": [0, 1.0, 0], "curve": "linear"},
            {"frame": 30, "pos": [3.0, 1.2, 3.0], "target": [1.0, 1.0, 0]}
          ],
          "camera_out": "cam_base.json"
        }"#,
    );

    // 2. Continuous Speed-Ramp: 1.0x -> 0.15x slow-mo valley -> 1.25x fast recovery + spring + VFX trails/particles
    let ramp_job = |threads: usize, out_dir: &str, cam_out: &str| {
        run_cli(
            &dir,
            Some(threads),
            &format!(
                r#"{{
                  "op": "shot",
                  "model": "move.glb",
                  "clip": "Move",
                  "fps": 30,
                  "width": 128,
                  "height": 128,
                  "time_scale_keys": [
                    {{"t": 0.0, "scale": 1.0, "curve": "linear"}},
                    {{"t": 0.4, "scale": 0.15, "curve": "hold"}},
                    {{"t": 0.8, "scale": 0.15, "curve": "linear"}},
                    {{"t": 1.0, "scale": 1.25, "curve": "linear"}}
                  ],
                  "spring_chains": [{{"Bones": ["cape_01", "cape_02"], "Hz": 2.4}}],
                  "vfx_trails": [{{"bone": "chest", "base_offset": [0, 0, 0], "tip_offset": [0, 0.5, 0], "trail_s": 0.25}}],
                  "vfx_particles": [{{"kind": "sparks", "attach": {{"bone": "chest"}}, "t0": 0.05, "t1": 0.35, "count": 10, "seed": 7}}],
                  "camera_keys": [
                    {{"frame": 0, "pos": [0, 1.2, 3.0], "target": [0, 1.0, 0], "curve": "linear"}},
                    {{"frame": 30, "pos": [3.0, 1.2, 3.0], "target": [1.0, 1.0, 0]}}
                  ],
                  "camera_out": "{cam_out}",
                  "passes": ["rgb"],
                  "format": "png_seq",
                  "output": "{out_dir}"
                }}"#
            ),
        )
    };

    fs::create_dir_all(dir.join("ramp_t1")).unwrap();
    fs::create_dir_all(dir.join("ramp_t4")).unwrap();
    let (_, r1) = ramp_job(1, "ramp_t1", "cam_ramp1.json");
    let (_, r4) = ramp_job(4, "ramp_t4", "cam_ramp4.json");
    assert_eq!(
        r1.get("result").get("time_warp"),
        r4.get("result").get("time_warp")
    );
    assert_eq!(
        r1.get("result").get("frames"),
        r4.get("result").get("frames")
    );
    assert_eq!(
        r1.get("result").get("time_warp").get("min_scale").as_f64(),
        0.15
    );
    assert_eq!(
        r1.get("result").get("time_warp").get("max_scale").as_f64(),
        1.25
    );

    // Byte-for-byte determinism across 1 vs 4 threads for both camera_out & rendered PNGs
    assert_eq!(
        fs::read(dir.join("cam_ramp1.json")).unwrap(),
        fs::read(dir.join("cam_ramp4.json")).unwrap()
    );
    let total_f = r1.get("result").get("frames").as_f64() as usize;
    assert!(
        total_f > 31,
        "slow-mo valley should lengthen total output frames: {total_f}"
    );
    for f in [0, 12, 18, total_f - 1] {
        let a = fs::read(dir.join("ramp_t1").join(format!("rgb_{f:04}.png"))).unwrap();
        let b = fs::read(dir.join("ramp_t4").join(format!("rgb_{f:04}.png"))).unwrap();
        assert_eq!(a, b, "1 vs 4 thread PNG mismatch at frame {f}");
    }

    // Verify camera X step during 0.15x slow-mo plateau (frames 13..18 -> t=0.43..0.60) is ~0.15x of baseline (0.1 m/frame)
    let cam_ramp = parse_json(&fs::read_to_string(dir.join("cam_ramp1.json")).unwrap());
    let frames = cam_ramp.get("frames").as_arr();
    let x14 = frames[14].get("pos").as_arr()[0].as_f64();
    let x15 = frames[15].get("pos").as_arr()[0].as_f64();
    let slow_step = x15 - x14;
    assert!(
        (slow_step - 0.015).abs() < 0.002,
        "expected slow-mo cam step ~0.015 (0.15 * 0.10), got {slow_step}"
    );
    let x_prev = frames[total_f - 2].get("pos").as_arr()[0].as_f64();
    let x_last = frames[total_f - 1].get("pos").as_arr()[0].as_f64();
    let fast_step = x_last - x_prev;
    assert!(
        fast_step > slow_step * 4.0,
        "expected recovery acceleration after slow-mo: fast={fast_step}, slow={slow_step}"
    );
    let _ = fs::remove_dir_all(&dir);
}
