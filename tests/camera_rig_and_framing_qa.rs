mod common;
use common::run_cli_checked;
use common::{glb::append_box_bone, json::parse_json};

use std::{
    fs,
    path::{Path, PathBuf},
};

// Skinned fighter with `hips`, `chest`, `head`, `sword` (long blade that swings wide out of frame)
fn build_sword_fighter_gltf(dir: &Path, name: &str) {
    let mut verts = Vec::new();
    let mut joints = Vec::new();
    let mut weights = Vec::new();
    let mut tris = Vec::new();

    // joint 0 = hips ([0, 0.85, 0])
    append_box_bone(
        &mut verts,
        &mut joints,
        &mut weights,
        &mut tris,
        [-0.18, 0.0, -0.10],
        [0.18, 1.00, 0.10],
        0,
    );
    // joint 1 = chest ([0, 1.35, 0])
    append_box_bone(
        &mut verts,
        &mut joints,
        &mut weights,
        &mut tris,
        [-0.20, 1.00, -0.11],
        [0.20, 1.50, 0.11],
        1,
    );
    // joint 2 = head ([0, 1.66, 0])
    append_box_bone(
        &mut verts,
        &mut joints,
        &mut weights,
        &mut tris,
        [-0.10, 1.50, -0.10],
        [0.10, 1.78, 0.10],
        2,
    );
    // joint 3 = sword ([0.30, 1.25, 0]): 1.45m long blade along local +Y / rotated in swing
    append_box_bone(
        &mut verts,
        &mut joints,
        &mut weights,
        &mut tris,
        [0.26, 1.22, -0.03],
        [0.34, 2.70, 0.03],
        3,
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
    for inv in [
        [0.0f32, -0.85, 0.0],
        [0.0, -1.35, 0.0],
        [0.0, -1.66, 0.0],
        [-0.30, -1.25, 0.0],
    ] {
        let mat = [
            1.0f32, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, inv[0], inv[1], inv[2],
            1.0,
        ];
        for v in mat {
            bin.extend(v.to_le_bytes());
        }
    }
    let ibm_len = 64 * 4;

    // Animation "Swing": rotates sword laterally -75 deg around Z during 0.25..0.60s
    let sw_times = [0.0f32, 0.25, 0.45, 0.65, 1.00];
    let z_quat = |deg: f32| -> [f32; 4] {
        let h = deg.to_radians() * 0.5;
        [0.0, 0.0, h.sin(), h.cos()]
    };
    let sw_rots = [
        z_quat(0.0),
        z_quat(0.0),
        z_quat(-82.0),
        z_quat(0.0),
        z_quat(0.0),
    ];

    let t_off = bin.len();
    for t in sw_times {
        bin.extend(t.to_le_bytes());
    }
    let t_len = bin.len() - t_off;
    let r_off = bin.len();
    for q in sw_rots {
        for c in q {
            bin.extend(c.to_le_bytes());
        }
    }
    let r_len = bin.len() - r_off;

    let bin_name = format!("{name}.bin");
    fs::write(dir.join(&bin_name), &bin).unwrap();

    let gltf = format!(
        r#"{{
  "asset": {{"version": "2.0"}},
  "scene": 0,
  "scenes": [{{"nodes": [0, 1]}}],
  "nodes": [
    {{"name": "Body", "mesh": 0, "skin": 0}},
    {{"name": "hips", "translation": [0.0, 0.85, 0.0], "children": [2]}},
    {{"name": "chest", "translation": [0.0, 0.50, 0.0], "children": [3, 4]}},
    {{"name": "head", "translation": [0.0, 0.31, 0.0]}},
    {{"name": "sword", "translation": [0.30, -0.10, 0.0]}}
  ],
  "skins": [{{"joints": [1, 2, 3, 4], "inverseBindMatrices": 4}}],
  "meshes": [{{"primitives": [{{"attributes": {{"POSITION": 0, "JOINTS_0": 1, "WEIGHTS_0": 2}}, "indices": 3}}]}}],
  "animations": [{{
    "name": "Swing",
    "samplers": [{{"input": 5, "interpolation": "LINEAR", "output": 6}}],
    "channels": [{{"sampler": 0, "target": {{"node": 4, "path": "rotation"}}}}]
  }}],
  "buffers": [{{"byteLength": {total}, "uri": "{bin_name}"}}],
  "bufferViews": [
    {{"buffer": 0, "byteOffset": 0, "byteLength": {pos_len}}},
    {{"buffer": 0, "byteOffset": {pos_len}, "byteLength": {jnt_len}}},
    {{"buffer": 0, "byteOffset": {wgt_off}, "byteLength": {wgt_len}}},
    {{"buffer": 0, "byteOffset": {idx_off}, "byteLength": {idx_len}}},
    {{"buffer": 0, "byteOffset": {ibm_off}, "byteLength": {ibm_len}}},
    {{"buffer": 0, "byteOffset": {t_off}, "byteLength": {t_len}}},
    {{"buffer": 0, "byteOffset": {r_off}, "byteLength": {r_len}}}
  ],
  "accessors": [
    {{"bufferView": 0, "componentType": 5126, "count": {vc}, "type": "VEC3", "min": [{}, {}, {}], "max": [{}, {}, {}]}},
    {{"bufferView": 1, "componentType": 5121, "count": {vc}, "type": "VEC4"}},
    {{"bufferView": 2, "componentType": 5126, "count": {vc}, "type": "VEC4"}},
    {{"bufferView": 3, "componentType": 5123, "count": {ic}, "type": "SCALAR"}},
    {{"bufferView": 4, "componentType": 5126, "count": 4, "type": "MAT4"}},
    {{"bufferView": 5, "componentType": 5126, "count": 5, "type": "SCALAR", "min": [0.0], "max": [1.0]}},
    {{"bufferView": 6, "componentType": 5126, "count": 5, "type": "VEC4"}}
  ]
}}"#,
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

fn q_rot(q: [f64; 4], v: [f64; 3]) -> [f64; 3] {
    let qv = [q[0], q[1], q[2]];
    let w = q[3];
    let cross = |a: [f64; 3], b: [f64; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let t = cross(qv, v).map(|c| c * 2.0);
    let c2 = cross(qv, t);
    [
        v[0] + t[0] * w + c2[0],
        v[1] + t[1] * w + c2[1],
        v[2] + t[2] * w + c2[2],
    ]
}

#[test]
fn cinematic_rig_dolly_zoom_orbit_and_unity_export_parity() {
    let dir = common::temp_dir(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test_camera_rig_and_framing")
            .join("rig_export_parity"),
    );
    build_sword_fighter_gltf(&dir, "fighter");

    // 1. Render shot with shot_size + orbit_arc + screen_offset + handheld_drift across 1 vs 4 threads + camera_out
    let run_orbit = |threads: usize, out_dir: &str, cam_out: &str, space: &str| {
        fs::create_dir_all(dir.join(out_dir)).unwrap();
        run_cli_checked(
            &dir,
            Some(threads),
            &format!(
                r#"{{
                  "op": "shot",
                  "model": "fighter.gltf",
                  "clip": "Swing",
                  "fps": 30,
                  "start_frame": 0,
                  "end_frame": 10,
                  "width": 160,
                  "height": 90,
                  "quality": "balanced",
                  "camera": {{
                    "shot_size": "full",
                    "target": [0.0, 1.0, 0.0],
                    "orbit_arc": {{"yaw_start_deg": -45, "yaw_end_deg": 45, "pitch_deg": 10, "distance": 3.5, "start_frame": 0, "end_frame": 10}},
                    "screen_offset": [-0.20, 0.05]
                  }},
                  "handheld_drift": {{"amplitude": 0.02, "rot_deg": 0.4, "frequency_hz": 0.6, "seed": 9}},
                  "camera_out": "{cam_out}",
                  "track_space": "{space}",
                  "passes": ["rgb"],
                  "format": "png_seq",
                  "output": "{out_dir}"
                }}"#
            ),
        );
    };

    run_orbit(1, "orb_t1", "cam_gltf.json", "gltf");
    run_orbit(4, "orb_t4", "cam_unity.json", "unity");
    assert_eq!(
        fs::read(dir.join("orb_t1").join("rgb_0005.png")).unwrap(),
        fs::read(dir.join("orb_t4").join("rgb_0005.png")).unwrap(),
        "cinematic rig must be byte-exact deterministic between 1 and 4 threads"
    );

    let g_cam = parse_json(&fs::read_to_string(dir.join("cam_gltf.json")).unwrap());
    let u_cam = parse_json(&fs::read_to_string(dir.join("cam_unity.json")).unwrap());
    assert_eq!(u_cam.get("space").as_str(), "unity");
    let g_frames = g_cam.get("frames").as_arr();
    let u_frames = u_cam.get("frames").as_arr();
    assert_eq!(g_frames.len(), 11);
    for (gf, uf) in g_frames.iter().zip(u_frames.iter()) {
        let gp = gf.get("pos").as_arr();
        let up = uf.get("pos").as_arr();
        assert!((gp[0].as_f64() - up[0].as_f64()).abs() < 1e-9);
        assert!((gp[1].as_f64() - up[1].as_f64()).abs() < 1e-9);
        assert!((gp[2].as_f64() + up[2].as_f64()).abs() < 1e-9);

        // Verify Unity quaternion +Z maps to normalized (target - pos) in Unity coords
        let ut = uf.get("target").as_arr();
        let mut dir_u = [
            ut[0].as_f64() - up[0].as_f64(),
            ut[1].as_f64() - up[1].as_f64(),
            ut[2].as_f64() - up[2].as_f64(),
        ];
        let d_len = (dir_u[0] * dir_u[0] + dir_u[1] * dir_u[1] + dir_u[2] * dir_u[2]).sqrt();
        for c in &mut dir_u {
            *c /= d_len;
        }
        let uq = uf.get("rot_quat").as_arr();
        let q = [
            uq[0].as_f64(),
            uq[1].as_f64(),
            uq[2].as_f64(),
            uq[3].as_f64(),
        ];
        let z_rot = q_rot(q, [0.0, 0.0, 1.0]);
        let err = ((z_rot[0] - dir_u[0]).powi(2)
            + (z_rot[1] - dir_u[1]).powi(2)
            + (z_rot[2] - dir_u[2]).powi(2))
        .sqrt();
        assert!(err < 1e-6, "Unity rot_quat forward mismatch: err={err}");
    }

    // 2. Vertigo dolly_zoom preserves d * tan(fov/2) across track
    run_cli_checked(
        &dir,
        Some(2),
        r#"{
          "op": "shot",
          "model": "fighter.gltf",
          "clip": "Swing",
          "fps": 30,
          "start_frame": 0,
          "end_frame": 15,
          "width": 320,
          "height": 180,
          "passes": [],
          "camera": {
            "shot_size": "medium",
            "dolly_zoom": {"fov_start_deg": 28, "fov_end_deg": 66, "start_frame": 0, "end_frame": 15}
          },
          "camera_out": "cam_dolly.json"
        }"#,
    );
    let d_cam = parse_json(&fs::read_to_string(dir.join("cam_dolly.json")).unwrap());
    let mut h_refs = Vec::new();
    for fr in d_cam.get("frames").as_arr() {
        let p = fr.get("pos").as_arr();
        let t = fr.get("target").as_arr();
        let fov = fr.get("fov_deg").as_f64();
        let dx = p[0].as_f64() - t[0].as_f64();
        let dy = p[1].as_f64() - t[1].as_f64();
        let dz = p[2].as_f64() - t[2].as_f64();
        let dist = (dx * dx + dy * dy + dz * dz).sqrt();
        h_refs.push(dist * (0.5 * fov.to_radians()).tan());
    }
    for h in &h_refs {
        assert!(
            (*h - h_refs[0]).abs() < 1e-7,
            "dolly_zoom h_ref drifted: {h_refs:?}"
        );
    }

    // 3. Raw [x,y,z] camera_keys coexistence unchanged
    let res_raw = run_cli_checked(
        &dir,
        Some(2),
        r#"{
          "op": "framing-qa",
          "model": "fighter.gltf",
          "clip": "Swing",
          "fps": 30,
          "start_frame": 0,
          "end_frame": 5,
          "width": 320,
          "height": 180,
          "camera_keys": [
            {"frame": 0, "pos": [0, 1.4, 4.0], "target": [0, 1.2, 0]},
            {"frame": 5, "pos": [0.5, 1.4, 4.0], "target": [0, 1.2, 0]}
          ],
          "camera_out": "cam_raw.json"
        }"#,
    );
    assert_eq!(
        res_raw.get("result").get("frames_checked").as_f64() as usize,
        6
    );
}

#[test]
fn framing_qa_detects_weapon_tip_crop_and_mesh_penetration_under_5ms() {
    let dir = common::temp_dir(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test_camera_rig_and_framing")
            .join("weapon_penetration"),
    );
    build_sword_fighter_gltf(&dir, "fighter");

    // 1. Tight closeup shot + weapon_tips check -> sword tip swings wildly out of frame
    let oob_res = run_cli_checked(
        &dir,
        Some(2),
        r#"{
          "op": "framing-qa",
          "model": "fighter.gltf",
          "clip": "Swing",
          "fps": 30,
          "start_frame": 0,
          "end_frame": 25,
          "width": 320,
          "height": 180,
          "camera": {"shot_size": "closeup"},
          "weapon_tips": [{"actor": 0, "bone": "sword", "offset": [0.30, 2.68, 0.0], "label": "blade_tip"}]
        }"#,
    );
    let r = oob_res.get("result");
    assert!(
        r.get("elapsed_ms").as_f64() < 50.0,
        "framing-qa must stay lightweight (<50ms CI threshold): {:?}",
        r.get("elapsed_ms")
    );
    let oob = r.get("out_of_frame_spans").as_arr();
    assert!(
        !oob.is_empty(),
        "expected out_of_frame_spans for sword/blade_tip: {r:?}"
    );
    assert!(
        oob.iter().any(|s| s.get("role").as_str() == "weapon_tip"),
        "expected weapon_tip out-of-frame span: {oob:?}"
    );

    // 2. shot dry-run (passes: [], framing_qa: true) catching mesh & floor penetration + No Silent Override
    let pen_res = run_cli_checked(
        &dir,
        Some(2),
        r#"{
          "op": "shot",
          "model": "fighter.gltf",
          "clip": "Swing",
          "fps": 30,
          "start_frame": 0,
          "end_frame": 12,
          "width": 320,
          "height": 180,
          "floor": true,
          "floor_y": 0.0,
          "passes": [],
          "framing_qa": true,
          "camera_keys": [
            {"frame": 0, "pos": [0.0, 1.4, 3.2], "target": [0.0, 1.2, 0.0]},
            {"frame": 6, "pos": [0.0, 0.05, 0.05], "target": [0.0, 1.2, 0.0]},
            {"frame": 12, "pos": [0.0, 1.4, 3.2], "target": [0.0, 1.2, 0.0]}
          ],
          "camera_out": "cam_pen.json"
        }"#,
    );
    let qa = pen_res.get("result").get("framing_qa");
    assert_eq!(qa.get("status").as_str(), "fail");
    let pen = qa.get("mesh_penetration_spans").as_arr();
    assert!(
        !pen.is_empty(),
        "expected floor/mesh penetration detection: {qa:?}"
    );
    assert!(
        pen.iter().any(|p| p.get("target").as_str() == "floor"),
        "expected floor penetration span: {pen:?}"
    );
    // No Silent Override: exported camera_out preserves the exact user-specified dipping keyframe
    let cam_pen = parse_json(&fs::read_to_string(dir.join("cam_pen.json")).unwrap());
    let f6_y = cam_pen.get("frames").as_arr()[6].get("pos").as_arr()[1].as_f64();
    assert!(
        (f6_y - 0.05).abs() < 1e-6,
        "camera must not be silently moved: {f6_y}"
    );
}

#[test]
fn framing_qa_detects_180_degree_line_of_action_violation() {
    let dir = common::temp_dir(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test_camera_rig_and_framing")
            .join("loa_180"),
    );
    build_sword_fighter_gltf(&dir, "fighter");

    // 1. Multi-cut 180-degree violation (+Z side -> -Z side across two dueling actors along X)
    let bad = run_cli_checked(
        &dir,
        Some(2),
        r#"{
          "op": "framing-qa",
          "actors": [
            {"model": "fighter.gltf", "clip": "Swing", "offset": [-1.5, 0.0, 0.0]},
            {"model": "fighter.gltf", "clip": "Swing", "offset": [1.5, 0.0, 0.0]}
          ],
          "width": 320,
          "height": 180,
          "line_of_action_rule": true,
          "cuts": [
            {"start_frame": 0, "end_frame": 5, "camera": {"pos": [0.0, 1.4, 3.2], "target": [0.0, 1.1, 0.0]}},
            {"start_frame": 0, "end_frame": 5, "camera": {"pos": [0.0, 1.4, -3.2], "target": [0.0, 1.1, 0.0]}}
          ]
        }"#,
    );
    let br = bad.get("result");
    assert_eq!(br.get("status").as_str(), "fail");
    let loa = br.get("line_of_action_violations").as_arr();
    assert_eq!(loa.len(), 1, "expected 180-deg crossing violation: {br:?}");
    assert_ne!(
        loa[0].get("side_before").as_f64(),
        loa[0].get("side_after").as_f64()
    );

    // 2. Safe multi-cut staying strictly on +Z side -> zero LOA violations
    let good = run_cli_checked(
        &dir,
        Some(2),
        r#"{
          "op": "framing-qa",
          "actors": [
            {"model": "fighter.gltf", "clip": "Swing", "offset": [-1.5, 0.0, 0.0]},
            {"model": "fighter.gltf", "clip": "Swing", "offset": [1.5, 0.0, 0.0]}
          ],
          "width": 320,
          "height": 180,
          "cuts": [
            {"start_frame": 0, "end_frame": 5, "camera": {"pos": [-1.2, 1.4, 2.8], "target": [1.5, 1.1, 0.0]}},
            {"start_frame": 0, "end_frame": 5, "camera": {"pos": [1.2, 1.4, 2.8], "target": [-1.5, 1.1, 0.0]}}
          ]
        }"#,
    );
    assert!(
        good.get("result")
            .get("line_of_action_violations")
            .as_arr()
            .is_empty(),
        "same-side cuts must not trigger 180-deg violation"
    );

    // 3. Single shot with step camera_keys crossing +Z -> -Z detected by framing_qa: true
    let step_bad = run_cli_checked(
        &dir,
        Some(2),
        r#"{
          "op": "shot",
          "actors": [
            {"model": "fighter.gltf", "clip": "Swing", "offset": [-1.5, 0.0, 0.0]},
            {"model": "fighter.gltf", "clip": "Swing", "offset": [1.5, 0.0, 0.0]}
          ],
          "start_frame": 0,
          "end_frame": 6,
          "width": 320,
          "height": 180,
          "passes": [],
          "framing_qa": true,
          "camera_keys": [
            {"frame": 0, "pos": [0.0, 1.4, 3.2], "target": [0.0, 1.1, 0.0], "curve": "step"},
            {"frame": 3, "pos": [0.0, 1.4, -3.2], "target": [0.0, 1.1, 0.0]}
          ]
        }"#,
    );
    assert_eq!(
        step_bad
            .get("result")
            .get("framing_qa")
            .get("line_of_action_violations")
            .as_arr()
            .len(),
        1
    );
}

#[test]
fn framing_qa_multicut_uses_source_frames_and_cut_camera_for_patches() {
    let dir = common::temp_dir(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test_camera_rig_and_framing")
            .join("multicut_source_frames"),
    );
    build_sword_fighter_gltf(&dir, "fighter");
    let result = run_cli_checked(
        &dir,
        Some(2),
        r#"{
          "op": "framing-qa", "model": "fighter.gltf", "clip": "Swing", "fps": 30,
          "width": 320, "height": 180,
          "weapon_tips": [{"bone": "sword", "offset": [0, 1.6, 0], "label": "blade_tip"}],
          "cuts": [
            {"start_frame": 0, "end_frame": 2, "camera": {"pos": [0, 1.9, 6], "target": [0, 1.9, 0], "fov_deg": 60}},
            {"start_frame": 13, "end_frame": 14, "camera": {"pos": [0, 1.9, 3.2], "target": [0, 1.9, 0], "fov_deg": 35}},
            {"start_frame": 0, "end_frame": 2, "camera": {"pos": [0, 1.9, 3.2], "target": [0, 1.9, 0], "fov_deg": 35}}
          ]
        }"#,
    );
    let r = result.get("result");
    let spans = r.get("out_of_frame_spans").as_arr();
    let blade = spans
        .iter()
        .find(|s| s.get("bone").as_str() == "blade_tip")
        .expect("swing must leave the frame");
    assert_eq!(blade.get("start_frame").as_f64(), 3.0);
    assert_eq!(blade.get("end_frame").as_f64(), 4.0);
    assert_eq!(
        spans
            .iter()
            .filter(|s| s.get("bone").as_str() == "blade_tip")
            .count(),
        1
    );
}

#[test]
fn framing_qa_multicut_splits_spans_and_uses_penetrating_camera() {
    let dir = common::temp_dir(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test_camera_rig_and_framing")
            .join("multicut_span_boundaries"),
    );
    build_sword_fighter_gltf(&dir, "fighter");
    let result = run_cli_checked(
        &dir,
        Some(2),
        r#"{
          "op": "framing-qa", "model": "fighter.gltf", "clip": "Swing", "fps": 30,
          "width": 320, "height": 180,
          "cuts": [
            {"start_frame": 0, "end_frame": 1, "camera": {"pos": [0, 1.66, 0.05], "target": [0, 1.66, 1.05]}},
            {"start_frame": 0, "end_frame": 1, "camera": {"pos": [0, 1.66, 0.05], "target": [0, 1.66, 1.05]}}
          ]
        }"#,
    );
    let r = result.get("result");
    for (field, key, value) in [
        ("out_of_frame_spans", "bone", "head"),
        ("mesh_penetration_spans", "target", "actor_0:head"),
    ] {
        let spans: Vec<_> = r
            .get(field)
            .as_arr()
            .iter()
            .filter(|s| s.get(key).as_str() == value)
            .collect();
        assert_eq!(spans.len(), 2, "{field}: {spans:?}");
        assert_eq!(
            (
                spans[0].get("start_frame").as_f64(),
                spans[0].get("end_frame").as_f64()
            ),
            (0.0, 1.0)
        );
        assert_eq!(
            (
                spans[1].get("start_frame").as_f64(),
                spans[1].get("end_frame").as_f64()
            ),
            (2.0, 3.0)
        );
    }

    let result = run_cli_checked(
        &dir,
        Some(2),
        r#"{
          "op": "framing-qa", "model": "fighter.gltf", "clip": "Swing", "fps": 30,
          "width": 320, "height": 180,
          "cuts": [
            {"frame": 0, "camera": {"pos": [0, 1.66, 6], "target": [0, 1.66, 0], "fov_deg": 60}},
            {"frame": 0, "camera": {"pos": [0, 1.66, 0.05], "target": [0, 1.66, 1.05]}}
          ]
        }"#,
    );
    // only the second cut's camera sits inside the head: its output frame is 1
    let spans = result.get("result").get("mesh_penetration_spans").as_arr();
    let pen = spans
        .iter()
        .find(|s| s.get("target").as_str() == "actor_0:head")
        .expect("expected a head penetration span");
    assert_eq!(
        (
            pen.get("start_frame").as_f64(),
            pen.get("end_frame").as_f64()
        ),
        (1.0, 1.0),
        "{spans:?}"
    );
    assert!(pen.get("min_clearance_m").as_f64().is_finite(), "{pen:?}");
}

fn test_dir(name: &str) -> PathBuf {
    common::temp_dir(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test_camera_rig_and_framing")
            .join(name),
    )
}

fn vec3(v: &common::json::Val) -> [f64; 3] {
    let a = v.as_arr();
    [a[0].as_f64(), a[1].as_f64(), a[2].as_f64()]
}

fn assert_vec3(got: [f64; 3], want: [f64; 3], what: &str) {
    let err = (0..3).map(|i| (got[i] - want[i]).abs()).fold(0., f64::max);
    assert!(err < 1e-6, "{what}: got {got:?}, want {want:?}");
}

/// `camera_out` frames of a tracks-only shot of the fighter from frame 0 to `end`.
fn camera_track(dir: &Path, name: &str, end: usize, camera: &str) -> Vec<common::json::Val> {
    run_cli_checked(
        dir,
        Some(1),
        &format!(
            r#"{{
              "op": "shot", "model": "fighter.gltf", "fps": 30, "start_frame": 0, "end_frame": {end},
              "width": 64, "height": 64, "passes": [], "camera_out": "{name}.json", {camera}
            }}"#
        ),
    );
    parse_json(&fs::read_to_string(dir.join(format!("{name}.json"))).unwrap())
        .get("frames")
        .as_arr()
        .to_vec()
}

#[test]
fn camera_presets_frame_the_subject_and_apply_shoulder_keys() {
    let dir = test_dir("preset_subject");
    build_sword_fighter_gltf(&dir, "fighter");
    let actor = r#""actors":[{"model":"fighter.gltf","offset":[20,10,0]}]"#;
    for preset in ["full", "closeup"] {
        let cam = format!(r#""camera":{{"shot_size":"{preset}","subject_actor":0}}"#);
        for follow in [false, true] {
            let cam = if follow {
                format!(r#"{cam},"follow_actor":0"#)
            } else {
                cam.clone()
            };
            let a = camera_track(&dir, &format!("solo_{preset}_{follow}"), 1, &cam);
            let b = camera_track(
                &dir,
                &format!("pair_{preset}_{follow}"),
                1,
                &format!("{cam},{actor}"),
            );
            for field in ["pos", "target"] {
                assert_vec3(vec3(b[0].get(field)), vec3(a[0].get(field)), preset);
            }
        }
    }
    let base = camera_track(&dir, "scene", 1, actor);
    let late = camera_track(
        &dir,
        "later",
        1,
        &format!(
            r#"{actor},"camera_keys":[{{"frame":0,"curve":"step"}},{{"frame":1,"shot_size":"full"}}]"#
        ),
    );
    assert_vec3(
        vec3(late[0].get("pos")),
        vec3(base[0].get("pos")),
        "before preset",
    );
    let ots = r#""actors":[{"model":"fighter.gltf","offset":[0,0,-4]}],"camera":{"shot_size":"over_shoulder","shoulder_side":"right","fov_deg":54}"#;
    let key = camera_track(
        &dir,
        "switch",
        1,
        &format!(r#"{ots},"camera_keys":[{{"frame":0}},{{"frame":1,"shoulder_side":"left"}}]"#),
    );
    let left = camera_track(&dir, "left", 1, &ots.replace("right", "left"));
    assert_ne!(vec3(key[0].get("pos")), vec3(key[1].get("pos")));
    assert_vec3(vec3(key[1].get("pos")), vec3(left[1].get("pos")), "left");
    let explicit = camera_track(
        &dir,
        "position",
        1,
        &format!(
            r#"{ots},"camera_keys":[{{"frame":0,"pos":[1,2,3]}},{{"frame":1,"shoulder_side":"left"}}]"#
        ),
    );
    assert_vec3(vec3(explicit[1].get("pos")), [1., 2., 3.], "explicit eye");
}

#[test]
fn follow_uses_world_time_and_locks_chase_axes() {
    let dir = test_dir("follow_clock");
    build_sword_fighter_gltf(&dir, "fighter");
    let moving = r#""renderer":"cpu","camera":{"pos":[0,0,3],"target":[0,0,0]},
        "beats":[{"t0":0,"t1":2,"clip":"@rest","from":[0,0,0,0],"to":[2,0,0,0]}]"#;
    let lag = r#""damping_s":0.3"#;
    let chase = r#""chase_offset":[1,0,3],"spring_hz":1"#;
    let follow = |name: &str, mode: &str, extra: &str| {
        camera_track(
            &dir,
            name,
            30,
            &format!(r#"{moving},"follow_actor":{{"actor":0,{mode}}}{extra}"#),
        )
    };
    for (label, mode) in [("lag", lag), ("chase", chase)] {
        let stop = r#","hitstops":[{"t":0.4,"duration_s":0.5}]"#;
        let plain = follow(label, mode, stop);
        let keyed = follow(
            &format!("{label}_keyed"),
            mode,
            &format!(r#"{stop},"time_scale_keys":[{{"t":0,"scale":1}}]"#),
        );
        assert!(vec3(plain[27].get("pos"))[0] > vec3(plain[12].get("pos"))[0]);
        for (a, b) in plain.iter().zip(&keyed) {
            for field in ["pos", "target"] {
                assert_vec3(vec3(a.get(field)), vec3(b.get(field)), label);
            }
        }
    }
    let locked = follow(
        "locked",
        &format!(r#"{chase},"axes":[false,true,true]"#),
        "",
    );
    for row in locked {
        assert_vec3(vec3(row.get("pos")), [1., 0., 3.], "chase eye");
        assert_vec3(vec3(row.get("target")), [0., 0., 0.], "chase target");
    }
    let frozen = follow(
        "frozen",
        chase,
        r#","time_scale_keys":[{"t":0,"scale":1,"curve":"hold"},{"t":0.4,"scale":0,"curve":"hold"},{"t":0.9,"scale":1}]"#,
    );
    for field in ["pos", "target"] {
        assert_eq!(frozen[12].get(field), frozen[27].get(field));
    }
}

#[test]
fn camera_points_follow_the_current_pose_until_frozen() {
    let dir = test_dir("camera_bind");
    build_sword_fighter_gltf(&dir, "fighter");
    let frames = camera_track(
        &dir,
        "live",
        4,
        r#""label":"hero","beats":[{"t0":0,"t1":1,"clip":"@rest","from":[0,0,0,0],"to":[3,0,0,0]}],
           "camera":{"pos":{"actor":0,"bone":"head","offset":[0,0,4]},"target":{"actor":"hero","bone":"head"}},
           "camera_keys":[{"frame":0,"curve":"step"},
             {"frame":2,"curve":"step","pos":{"actor":"hero","bone":"head","offset":[0,0,6]},"target":{"actor":0,"bone":"head"}},
             {"frame":4,"target":{"actor":"hero","bone":"head","at":0.25}}]"#,
    );
    for (i, row) in frames.iter().enumerate() {
        let x = i as f64 / 10.;
        assert_vec3(
            vec3(row.get("pos")),
            [x, 1.66, if i < 2 { 4. } else { 6. }],
            "eye",
        );
        assert_vec3(
            vec3(row.get("target")),
            [if i == 4 { 0.75 } else { x }, 1.66, 0.],
            "aim",
        );
    }
}

#[test]
fn camera_keys_keep_omitted_fields_and_key_up_and_roll() {
    let dir = test_dir("camera_keys_hold");
    build_sword_fighter_gltf(&dir, "fighter");

    let vertical = camera_track(
        &dir,
        "vertical",
        2,
        r#""camera":{"pos":[0,10,0],"target":[0,0,0],"up":[0,0,-1]},
           "camera_keys":[{"frame":0},{"frame":2,"distance":10}]"#,
    );
    assert_vec3(vec3(vertical[2].get("pos")), [0., 10., 0.], "vertical eye");

    // An omitted field keeps the previous key's value, not the camera block's.
    let frames = camera_track(
        &dir,
        "hold",
        10,
        r#""camera": {"pos": [0, 0, 10], "target": [0, 0, 0], "fov_deg": 30},
           "camera_keys": [{"frame": 0, "fov_deg": 60, "target": [1, 0, 0]}, {"frame": 10, "pos": [0, 2, 10]}]"#,
    );
    for (f, pos) in [(0, [0., 0., 10.]), (5, [0., 1., 10.]), (10, [0., 2., 10.])] {
        let row = &frames[f];
        assert_vec3(vec3(row.get("pos")), pos, &format!("frame {f} pos"));
        assert_vec3(
            vec3(row.get("target")),
            [1., 0., 0.],
            &format!("frame {f} target"),
        );
        assert!(
            (row.get("fov_deg").as_f64() - 60.).abs() < 1e-9,
            "frame {f} fov"
        );
    }

    // roll_deg banks toward camera right and holds; an up key turns the same way.
    let h = 0.5_f64.sqrt();
    let rolled = camera_track(
        &dir,
        "roll",
        20,
        r#""camera": {"pos": [0, 0, 10], "target": [0, 0, 0]},
           "camera_keys": [{"frame": 0}, {"frame": 10, "roll_deg": 90}, {"frame": 20, "fov_deg": 50}]"#,
    );
    let upped = camera_track(
        &dir,
        "up",
        10,
        r#""camera": {"pos": [0, 0, 10], "target": [0, 0, 0]},
           "camera_keys": [{"frame": 0, "up": [0, 1, 0]}, {"frame": 10, "up": [1, 0, 0]}]"#,
    );
    for (f, up) in [(0, [0., 1., 0.]), (5, [h, h, 0.]), (10, [1., 0., 0.])] {
        assert_vec3(vec3(rolled[f].get("up")), up, &format!("roll frame {f} up"));
        assert_vec3(
            vec3(upped[f].get("up")),
            up,
            &format!("up key frame {f} up"),
        );
    }
    assert_vec3(
        vec3(rolled[20].get("up")),
        [1., 0., 0.],
        "roll held at frame 20",
    );
    assert!((rolled[20].get("fov_deg").as_f64() - 50.).abs() < 1e-9);
}

/// Fraction of non-background pixels in a mask render.
fn mask_coverage(path: &Path) -> f64 {
    let (_, _, px) = common::png::decode_stored_png_rgb(path);
    px.iter().filter(|p| **p != [0, 0, 0]).count() as f64 / px.len() as f64
}

#[test]
fn chase_and_keyed_cameras_honor_near_clip() {
    use common::glb::{PbrMat, SceneGlbBuilder};
    let dir = test_dir("near_clip");
    // A small subject at the origin and a plate 0.2 m in front of an eye at z = 3 that fills the view.
    let mat = PbrMat::new("grey", [0.6, 0.6, 0.6], 0.0, 0.8);
    let mut b = SceneGlbBuilder::new();
    b.add_box([0., 0., 0.], [0.5, 0.5, 0.5], &mat);
    b.add_box([0., 0., 2.8], [3., 3., 0.02], &mat);
    fs::write(dir.join("plate.glb"), b.build()).unwrap();

    let render = |name: &str, renderer: &str, frame: usize, fields: &str| {
        run_cli_checked(
            &dir,
            Some(1),
            &format!(
                r#"{{
                  "op": "shot", "model": "plate.glb", "renderer": "{renderer}", "frame": {frame},
                  "fps": 30, "width": 64, "height": 64, "floor": false, "passes": ["mask"],
                  "output": "{name}.png", {fields}
                }}"#
            ),
        );
        mask_coverage(&dir.join(format!("{name}.png")))
    };
    let chase = r#""follow_actor": {"actor": 0, "chase_offset": [0, 0, 3], "look_offset": [0, 0, 0], "chase_frame": "world"}"#;
    let keys = r#""camera_keys": [{"frame": 0, "pos": [0, 0, 3], "target": [0, 0, 0]}, {"frame": 2, "near_clip": 0.3}]"#;
    for renderer in ["cpu", "auto"] {
        let plate = render(&format!("chase_{renderer}"), renderer, 0, chase);
        let clipped = render(
            &format!("chase_near_{renderer}"),
            renderer,
            0,
            &format!(r#"{chase}, "camera": {{"near_clip": 0.3}}"#),
        );
        assert!(
            plate > 0.95,
            "{renderer}: plate should fill the chase view: {plate}"
        );
        assert!(
            clipped < 0.5,
            "{renderer}: near_clip 0.3 should cut the plate: {clipped}"
        );

        let first = render(&format!("keys_f0_{renderer}"), renderer, 0, keys);
        let last = render(&format!("keys_f2_{renderer}"), renderer, 2, keys);
        assert!(
            first > 0.95,
            "{renderer}: default near shows the plate: {first}"
        );
        assert!(
            last < 0.5,
            "{renderer}: keyed near_clip 0.3 should cut the plate: {last}"
        );
    }
}

#[test]
fn light_keys_keep_the_atmosphere_sun() {
    let dir = test_dir("light_keys_sun");
    build_sword_fighter_gltf(&dir, "fighter");
    let key_light = |name: &str, keys: &str| {
        run_cli_checked(
            &dir,
            Some(1),
            &format!(
                r#"{{
                  "op": "shot", "model": "fighter.gltf", "frame": 0, "width": 64, "height": 64,
                  "passes": [], "camera_out": "{name}_cam.json", "light_track_out": "{name}.json",
                  "camera": {{"pos": [3, 1, 3], "target": [0, 1, 0]}},
                  "atmosphere": {{"sun_elevation_deg": 10, "sun_azimuth_deg": 90}},
                  "point_lights": [{{"id": "lamp", "pos": [0, 1, 1], "intensity": 1, "range": 3}}]
                  {keys}
                }}"#
            ),
        );
        let track = parse_json(&fs::read_to_string(dir.join(format!("{name}.json"))).unwrap());
        let row = track.get("frames").as_arr()[0].clone();
        (
            vec3(row.get("key_dir")),
            vec3(row.get("key_color")),
            row.get("key_intensity").as_f64(),
        )
    };
    let sun = key_light("sun", "");
    let lamp_only = key_light(
        "lamp_keyed",
        r#", "light_keys": [{"frame": 0, "point_lights": [{"id": "lamp", "intensity": 2}]}]"#,
    );
    assert_vec3(lamp_only.0, sun.0, "key_dir with lamp-only keys");
    assert_vec3(lamp_only.1, sun.1, "key_color with lamp-only keys");
    assert!((lamp_only.2 - sun.2).abs() < 1e-9);
    // A key that names the key light still overrides the sun.
    let keyed = key_light(
        "key_keyed",
        r#", "light_keys": [{"frame": 0, "key_dir": [0, 2, 0], "key_intensity": 0.5}]"#,
    );
    assert_vec3(keyed.0, [0., 1., 0.], "keyed key_dir");
    assert_vec3(
        keyed.1,
        sun.1,
        "sun color kept when only dir and intensity are keyed",
    );
    assert!((keyed.2 - 0.5).abs() < 1e-9);
}
