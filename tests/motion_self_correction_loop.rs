mod common;
use common::json::{Val, parse_json};
use common::png::decode_stored_png_rgb;

use std::{
    fs,
    path::{Path, PathBuf},
};

fn run_cli(dir: &Path, job_json: &str) -> Val {
    let out = common::run_cli(
        &["submit", "--standalone", "--threads", "2", "--json", "-"],
        Some(job_json),
        Some(dir),
    );
    let stdout = String::from_utf8(out.stdout).unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "formframe failed:\nstdout={stdout}\nstderr={stderr}"
    );
    let parsed = parse_json(&stdout);
    assert_eq!(
        parsed.get("error"),
        &Val::Null,
        "error in response: {stdout}"
    );
    parsed
}

fn append_box_bone(
    verts: &mut Vec<[f32; 3]>,
    tris: &mut Vec<[u16; 3]>,
    joints: &mut Vec<[u16; 4]>,
    weights: &mut Vec<[f32; 4]>,
    lo: [f32; 3],
    hi: [f32; 3],
    joint: u16,
) {
    let corners = [
        [lo[0], lo[1], lo[2]],
        [hi[0], lo[1], lo[2]],
        [hi[0], hi[1], lo[2]],
        [lo[0], hi[1], lo[2]],
        [lo[0], lo[1], hi[2]],
        [hi[0], lo[1], hi[2]],
        [hi[0], hi[1], hi[2]],
        [lo[0], hi[1], hi[2]],
    ];
    let base = verts.len() as u16;
    verts.extend_from_slice(&corners);
    for _ in 0..8 {
        joints.push([joint, 0, 0, 0]);
        weights.push([1.0, 0.0, 0.0, 0.0]);
    }
    let box_tris = [
        [0, 3, 2],
        [0, 2, 1],
        [4, 5, 6],
        [4, 6, 7],
        [0, 1, 5],
        [0, 5, 4],
        [3, 7, 6],
        [3, 6, 2],
        [0, 4, 7],
        [0, 7, 3],
        [1, 2, 6],
        [1, 6, 5],
    ];
    for t in box_tris {
        tris.push([base + t[0], base + t[1], base + t[2]]);
    }
}

fn write_humanoid_rig_gltf(dir: &Path, name: &str) -> PathBuf {
    // Nodes:
    // 0: Body (mesh, skin 0)
    // 1: Hips (root bone at [0, 1.0, 0]) -> parent None
    // 2: Spine ([0, 1.35, 0]) -> parent 1
    // 3: Head ([0, 1.75, 0]) -> parent 2
    // 4: LeftUpperArm ([0.22, 1.45, 0]) -> parent 2
    // 5: LeftHand ([0.55, 1.45, 0]) -> parent 4
    // 6: RightUpperArm ([-0.22, 1.45, 0]) -> parent 2
    // 7: RightHand ([-0.55, 1.45, 0]) -> parent 6
    // 8: LeftThigh ([0.15, 0.90, 0]) -> parent 1
    // 9: LeftFoot ([0.15, 0.05, 0]) -> parent 8
    // 10: RightThigh ([-0.15, 0.90, 0]) -> parent 1
    // 11: RightFoot ([-0.15, 0.05, 0]) -> parent 10
    let joint_world: [[f32; 3]; 11] = [
        [0.0, 1.0, 0.0],    // j0 Hips
        [0.0, 1.35, 0.0],   // j1 Spine
        [0.0, 1.75, 0.0],   // j2 Head
        [0.22, 1.45, 0.0],  // j3 LeftUpperArm
        [0.55, 1.45, 0.0],  // j4 LeftHand
        [-0.22, 1.45, 0.0], // j5 RightUpperArm
        [-0.55, 1.45, 0.0], // j6 RightHand
        [0.15, 0.90, 0.0],  // j7 LeftThigh
        [0.15, 0.05, 0.0],  // j8 LeftFoot
        [-0.15, 0.90, 0.0], // j9 RightThigh
        [-0.15, 0.05, 0.0], // j10 RightFoot
    ];
    let mut verts = Vec::new();
    let mut tris = Vec::new();
    let mut joints = Vec::new();
    let mut weights = Vec::new();
    append_box_bone(
        &mut verts,
        &mut tris,
        &mut joints,
        &mut weights,
        [-0.18, 0.95, -0.10],
        [0.18, 1.55, 0.10],
        1,
    );
    append_box_bone(
        &mut verts,
        &mut tris,
        &mut joints,
        &mut weights,
        [0.10, 0.00, -0.08],
        [0.20, 0.10, 0.12],
        8,
    );
    append_box_bone(
        &mut verts,
        &mut tris,
        &mut joints,
        &mut weights,
        [-0.20, 0.00, -0.08],
        [-0.10, 0.10, 0.12],
        10,
    );

    let mut bin = Vec::new();
    let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
    for v in &verts {
        for k in 0..3 {
            bin.extend_from_slice(&v[k].to_le_bytes());
            lo[k] = lo[k].min(v[k]);
            hi[k] = hi[k].max(v[k]);
        }
    }
    let pos_len = bin.len();

    let j_off = bin.len();
    for j in &joints {
        for &k in j {
            bin.extend_from_slice(&k.to_le_bytes());
        }
    }
    let j_len = bin.len() - j_off;

    let w_off = bin.len();
    for w in &weights {
        for &k in w {
            bin.extend_from_slice(&k.to_le_bytes());
        }
    }
    let w_len = bin.len() - w_off;

    let ibm_off = bin.len();
    for p in &joint_world {
        let m: [f32; 16] = [
            1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, -p[0], -p[1], -p[2], 1.0,
        ];
        for v in m {
            bin.extend_from_slice(&v.to_le_bytes());
        }
    }
    let ibm_len = bin.len() - ibm_off;

    // Idle animation: Hips slight vertical breath from t=0..0.3333s (11 frames @ 30fps)
    let anim_t_off = bin.len();
    for t in [0.0f32, 0.1666667, 1.0 / 3.0] {
        bin.extend_from_slice(&t.to_le_bytes());
    }
    let anim_t_len = bin.len() - anim_t_off;

    let anim_v_off = bin.len();
    for tr in [[0.0f32, 1.0, 0.0], [0.0, 1.02, 0.0], [0.0, 1.0, 0.0]] {
        for v in tr {
            bin.extend_from_slice(&v.to_le_bytes());
        }
    }
    let anim_v_len = bin.len() - anim_v_off;

    let idx_off = bin.len();
    for [a, b, c] in &tris {
        bin.extend_from_slice(&a.to_le_bytes());
        bin.extend_from_slice(&b.to_le_bytes());
        bin.extend_from_slice(&c.to_le_bytes());
    }
    let idx_len = bin.len() - idx_off;
    while bin.len() % 4 != 0 {
        bin.push(0);
    }

    let bin_name = format!("{name}.bin");
    fs::write(dir.join(&bin_name), &bin).unwrap();

    let gltf = format!(
        r#"{{
  "asset": {{"version": "2.0"}},
  "scene": 0,
  "scenes": [{{"nodes": [0, 1]}}],
  "nodes": [
    {{"name": "Body", "mesh": 0, "skin": 0}},
    {{"name": "Hips", "translation": [0, 1.0, 0], "children": [2, 8, 10]}},
    {{"name": "Spine", "translation": [0, 0.35, 0], "children": [3, 4, 6]}},
    {{"name": "Head", "translation": [0, 0.40, 0]}},
    {{"name": "LeftUpperArm", "translation": [0.22, 0.10, 0], "children": [5]}},
    {{"name": "LeftHand", "translation": [0.33, 0, 0]}},
    {{"name": "RightUpperArm", "translation": [-0.22, 0.10, 0], "children": [7]}},
    {{"name": "RightHand", "translation": [-0.33, 0, 0]}},
    {{"name": "LeftThigh", "translation": [0.15, -0.10, 0], "children": [9]}},
    {{"name": "LeftFoot", "translation": [0, -0.85, 0]}},
    {{"name": "RightThigh", "translation": [-0.15, -0.10, 0], "children": [11]}},
    {{"name": "RightFoot", "translation": [0, -0.85, 0]}}
  ],
  "meshes": [{{
    "primitives": [{{
      "attributes": {{"POSITION": 0, "JOINTS_0": 1, "WEIGHTS_0": 2}},
      "indices": 6
    }}]
  }}],
  "skins": [{{
    "joints": [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
    "inverseBindMatrices": 3
  }}],
  "animations": [{{
    "name": "Idle",
    "samplers": [{{"input": 4, "output": 5, "interpolation": "LINEAR"}}],
    "channels": [{{"sampler": 0, "target": {{"node": 1, "path": "translation"}}}}]
  }}],
  "buffers": [{{"uri": "{bin_name}", "byteLength": {bin_len}}}],
  "bufferViews": [
    {{"buffer": 0, "byteOffset": 0, "byteLength": {pos_len}}},
    {{"buffer": 0, "byteOffset": {j_off}, "byteLength": {j_len}}},
    {{"buffer": 0, "byteOffset": {w_off}, "byteLength": {w_len}}},
    {{"buffer": 0, "byteOffset": {ibm_off}, "byteLength": {ibm_len}}},
    {{"buffer": 0, "byteOffset": {anim_t_off}, "byteLength": {anim_t_len}}},
    {{"buffer": 0, "byteOffset": {anim_v_off}, "byteLength": {anim_v_len}}},
    {{"buffer": 0, "byteOffset": {idx_off}, "byteLength": {idx_len}}}
  ],
  "accessors": [
    {{"bufferView": 0, "componentType": 5126, "count": {v_cnt}, "type": "VEC3", "min": [{lx},{ly},{lz}], "max": [{hx},{hy},{hz}]}},
    {{"bufferView": 1, "componentType": 5123, "count": {v_cnt}, "type": "VEC4"}},
    {{"bufferView": 2, "componentType": 5126, "count": {v_cnt}, "type": "VEC4"}},
    {{"bufferView": 3, "componentType": 5126, "count": 11, "type": "MAT4"}},
    {{"bufferView": 4, "componentType": 5126, "count": 3, "type": "SCALAR", "min": [0], "max": [0.33333334]}},
    {{"bufferView": 5, "componentType": 5126, "count": 3, "type": "VEC3"}},
    {{"bufferView": 6, "componentType": 5123, "count": {i_cnt}, "type": "SCALAR"}}
  ]
}}"#,
        bin_len = bin.len(),
        v_cnt = verts.len(),
        i_cnt = tris.len() * 3,
        lx = lo[0],
        ly = lo[1],
        lz = lo[2],
        hx = hi[0],
        hy = hi[1],
        hz = hi[2],
    );

    let out = dir.join(name);
    fs::write(&out, gltf).unwrap();
    out
}

#[test]
fn motion_diff_detects_world_direction_ground_penetration_foot_sliding_and_balance() {
    let dir = common::temp_dir(
        std::env::temp_dir().join(format!("ff_self_corr_motion_diff_{}", std::process::id())),
    );
    write_humanoid_rig_gltf(&dir, "rig.gltf");

    let edit1 = run_cli(
        &dir,
        r#"{
  "op": "clip-edit",
  "model": "rig.gltf",
  "source_clip": "Idle",
  "clip": "BadAction",
  "output": "bad_action.glb",
  "fps": 30,
  "deltas": [
    {"bone": "RightHand", "from_frame": 0, "to_frame": 10, "trans": [0.0, 0.25, 0.60], "ease_in_f": 4},
    {"bone": "LeftFoot", "from_frame": 0, "to_frame": 10, "trans": [0.0, -0.20, 0.0], "ease_in_f": 2},
    {"bone": "RightFoot", "from_frame": 0, "to_frame": 10, "trans": [0.40, 0.0, 0.0], "ease_in_f": 8}
  ]
}"#,
    );
    let res = edit1.get("result");
    assert!(
        res.get("checkpoint_id").as_str().starts_with("cp-"),
        "missing checkpoint_id: {res:?}"
    );
    let md = res.get("motion_diff");
    assert!(md != &Val::Null, "missing motion_diff");
    let bones = md.get("bones").as_arr();
    assert!(!bones.is_empty() && bones.len() <= 6);

    let r_hand = bones
        .iter()
        .find(|b| b.get("bone").as_str() == "RightHand")
        .expect("RightHand must appear in top 6 motion_diff bones");
    let dm = r_hand.get("delta_m");
    assert!(
        dm.get("fwd").as_f64() > 0.4 && dm.get("up").as_f64() > 0.15,
        "expected +Fwd and +Up delta on RightHand: {dm:?}"
    );
    assert!(r_hand.get("arc_m").as_f64() > 0.4);
    assert!(r_hand.get("peak_vel_mps").as_f64() > 0.5);

    let warns = md.get("warnings").as_arr();
    let gp = warns
        .iter()
        .find(|w| w.get("type").as_str() == "ground_penetration")
        .expect("expected ground_penetration warning");
    assert_eq!(gp.get("bone").as_str(), "LeftFoot");
    assert!(gp.get("max_depth_m").as_f64() > 0.05);

    let fs_w = warns
        .iter()
        .find(|w| w.get("type").as_str() == "foot_sliding")
        .expect("expected foot_sliding warning");
    assert_eq!(fs_w.get("bone").as_str(), "RightFoot");
    assert!(fs_w.get("slide_m").as_f64() > 0.10);

    // Edit 2: push Hips far forward while feet stay behind -> balance_instability
    let edit2 = run_cli(
        &dir,
        r#"{
  "op": "clip-edit",
  "model": "rig.gltf",
  "source_clip": "Idle",
  "clip": "Lean",
  "output": "lean.glb",
  "fps": 30,
  "thresholds": {"balance_offset_m": 0.12},
  "deltas": [
    {"bone": "Hips", "from_frame": 0, "to_frame": 10, "trans": [0.0, 0.0, 0.55], "ease_in_f": 2},
    {"bone": "LeftThigh", "from_frame": 0, "to_frame": 10, "trans": [0.0, 0.0, -0.55], "ease_in_f": 2},
    {"bone": "RightThigh", "from_frame": 0, "to_frame": 10, "trans": [0.0, 0.0, -0.55], "ease_in_f": 2}
  ]
}"#,
    );
    let warns2 = edit2
        .get("result")
        .get("motion_diff")
        .get("warnings")
        .as_arr();
    let bal = warns2
        .iter()
        .find(|w| w.get("type").as_str() == "balance_instability")
        .expect("expected balance_instability warning");
    assert!(bal.get("offset_m").as_f64() > 0.12);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn transactional_undo_restores_exact_state_and_bounds_snapshot_size() {
    let dir = common::temp_dir(
        std::env::temp_dir().join(format!("ff_self_corr_undo_loop_{}", std::process::id())),
    );
    write_humanoid_rig_gltf(&dir, "base.gltf");

    let step1 = run_cli(
        &dir,
        r#"{
  "op": "clip-edit",
  "model": "base.gltf",
  "source_clip": "Idle",
  "clip": "Action",
  "output": "step1.glb",
  "fps": 30,
  "deltas": [{"bone": "RightHand", "from_frame": 0, "to_frame": 10, "trans": [0.0, 0.30, 0.45], "ease_in_f": 4}]
}"#,
    );
    let cp1 = step1
        .get("result")
        .get("checkpoint_id")
        .as_str()
        .to_string();

    let step2 = run_cli(
        &dir,
        r#"{
  "op": "clip-edit",
  "model": "step1.glb",
  "source_clip": "Action",
  "clip": "Action",
  "output": "step2.glb",
  "fps": 30,
  "deltas": [{"bone": "LeftHand", "from_frame": 0, "to_frame": 10, "trans": [0.25, -0.40, 0.10]}]
}"#,
    );
    let _cp2 = step2.get("result").get("checkpoint_id").as_str();

    // 1. Undo 1 step from step2.glb -> should match step1.glb exactly!
    let u1 = run_cli(
        &dir,
        r#"{"op":"undo","model":"step2.glb","steps":1,"output":"undo1.glb"}"#,
    );
    let u1r = u1.get("result");
    assert!(u1r.get("restored").as_bool());
    assert_eq!(u1r.get("steps_reverted").as_f64() as usize, 1);
    assert!(
        u1r.get("snapshot_bytes").as_f64() < 65536.0,
        "snapshot should exclude heavy mesh buffers: {:?}",
        u1r.get("snapshot_bytes")
    );

    let s_ref1 = run_cli(
        &dir,
        r#"{"op":"sample","model":"step1.glb","clip":"Action","bones":["RightHand","LeftHand"],"frames":[0,5,10]}"#,
    );
    let s_undo1 = run_cli(
        &dir,
        r#"{"op":"sample","model":"undo1.glb","clip":"Action","bones":["RightHand","LeftHand"],"frames":[0,5,10]}"#,
    );
    assert_eq!(s_ref1.get("result"), s_undo1.get("result"));

    // 2. Undo directly back to cp1 (base.gltf state) and compare Idle against base.gltf
    let u2 = run_cli(
        &dir,
        &format!(
            r#"{{"op":"undo","model":"step2.glb","checkpoint_id":"{cp1}","output":"undo_base.glb"}}"#
        ),
    );
    assert!(u2.get("result").get("restored").as_bool());
    let s_base = run_cli(
        &dir,
        r#"{"op":"sample","model":"base.gltf","clip":"Idle","bones":["Hips","RightHand"],"frames":[0,5,10]}"#,
    );
    let s_undo_base = run_cli(
        &dir,
        r#"{"op":"sample","model":"undo_base.glb","clip":"Idle","bones":["Hips","RightHand"],"frames":[0,5,10]}"#,
    );
    assert_eq!(s_base.get("result"), s_undo_base.get("result"));

    // 3. In-place undo on step2.glb
    let u_ip = run_cli(&dir, r#"{"op":"undo","model":"step2.glb","in_place":true}"#);
    assert!(u_ip.get("result").get("restored").as_bool());
    let s_step2_restored = run_cli(
        &dir,
        r#"{"op":"sample","model":"step2.glb","clip":"Action","bones":["RightHand","LeftHand"],"frames":[0,5,10]}"#,
    );
    assert_eq!(s_ref1.get("result"), s_step2_restored.get("result"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_saved_edit_can_be_undone_after_motion_diff_fails() {
    let tmp = common::TempDir::new("motion_diff_failure");
    let dir = tmp.path();
    write_humanoid_rig_gltf(dir, "base.gltf");
    fs::write(dir.join("bad.json"), "[").unwrap();
    // Cache size is daemon-wide. Keep the entire edit and undo in one owned daemon.
    let daemon = common::TestDaemon::start(Some(2));
    let submit = |job: &str| {
        let out = daemon.submit(job, Some(dir));
        let text = String::from_utf8(out.stdout).unwrap();
        assert!(out.status.success(), "{text}");
        parse_json(&text)
    };
    let reject = |job: &str, expected: &str, models: f64| {
        let out = daemon.submit(job, Some(dir));
        let text = String::from_utf8(out.stdout).unwrap();
        assert!(!out.status.success(), "{text}");
        let reply = parse_json(&text);
        assert!(reply.get("error").as_str().contains(expected), "{text}");
        assert_eq!(
            reply
                .get("metrics")
                .get("cache")
                .get("model_entries")
                .as_f64(),
            models
        );
    };
    let sample = |model: &str| {
        let job = format!(
            r#"{{"op":"sample","model":"{model}","clip":"Idle","bones":["RightHand"],"frames":[0,5,10]}}"#
        );
        submit(&job).get("result").clone()
    };
    let original = sample("base.gltf");
    let edit = |bone: &str| {
        format!(
            r#"{{"op":"clip-edit","model":"base.gltf","source_clip":"Idle","clip":"Idle",
        "output":"edit.glb","thresholds":"bad.json",
        "deltas":[{{"bone":"{bone}","from_frame":0,"to_frame":10,"trans":[0,0.3,0.45]}}]}}"#
        )
    };
    reject(&edit("absent"), "missing bone absent", 1.0);
    assert!(!dir.join("edit.glb").exists());

    // Motion comparison reads thresholds after publishing the GLB and recording its checkpoint.
    reject(&edit("RightHand"), "thresholds:", 2.0);
    assert_ne!(sample("edit.glb"), original);
    let saved = fs::read(dir.join("edit.glb")).unwrap();
    reject(
        r#"{"op":"undo","model":"edit.glb","steps":2,"output":"too-many.glb"}"#,
        "history only has 1 step",
        2.0,
    );
    assert!(!dir.join("too-many.glb").exists());
    assert_eq!(fs::read(dir.join("edit.glb")).unwrap(), saved);

    let undo = submit(r#"{"op":"undo","model":"edit.glb","output":"restored.glb"}"#);
    assert!(undo.get("result").get("restored").as_bool());
    assert_eq!(sample("restored.glb"), original);
    assert_eq!(sample("base.gltf"), original);
}

#[test]
fn motion_sheet_renders_all_four_viewports_with_velocity_trails() {
    let dir = common::temp_dir(
        std::env::temp_dir().join(format!("ff_self_corr_motion_sheet_{}", std::process::id())),
    );
    write_humanoid_rig_gltf(&dir, "actor.gltf");

    run_cli(
        &dir,
        r#"{
  "op": "clip-edit",
  "model": "actor.gltf",
  "source_clip": "Idle",
  "clip": "Swing",
  "output": "swing.glb",
  "fps": 30,
  "deltas": [
    {"bone": "RightHand", "from_frame": 0, "to_frame": 10, "trans": [0.10, 0.35, 0.65], "ease_in_f": 4, "ease_out_f": 2},
    {"bone": "LeftFoot", "from_frame": 2, "to_frame": 10, "trans": [0.0, -0.18, 0.15]}
  ]
}"#,
    );

    let sheet = run_cli(
        &dir,
        r#"{"op":"motion-sheet","model":"swing.glb","clip":"Swing","output":"sheet.png","size":800}"#,
    );
    let sr = sheet.get("result");
    assert_eq!(sr.get("width").as_f64() as usize, 800);
    assert_eq!(sr.get("height").as_f64() as usize, 800);
    assert_eq!(sr.get("views").as_arr().len(), 4);
    assert!(sr.get("render_ms").as_f64().is_finite());

    let (w, h, pixels) = decode_stored_png_rgb(&dir.join("sheet.png"));
    assert_eq!((w, h), (800, 800));

    let bg = [22u8, 26, 33];
    let quadrants = [
        ("FRONT", 0usize..400, 0usize..400),
        ("RIGHT", 400usize..800, 0usize..400),
        ("TOP", 0usize..400, 400usize..800),
        ("ISO", 400usize..800, 400usize..800),
    ];
    for (name, xs, ys) in quadrants {
        let mut non_bg = 0usize;
        let mut high_chroma = 0usize;
        for y in ys.clone() {
            for x in xs.clone() {
                let p = pixels[y * w + x];
                if p != bg {
                    non_bg += 1;
                }
                let mx = p[0].max(p[1]).max(p[2]);
                let mn = p[0].min(p[1]).min(p[2]);
                if mx - mn > 70 {
                    high_chroma += 1;
                }
            }
        }
        assert!(
            non_bg > 500,
            "quadrant {name} appears empty (non_bg={non_bg})"
        );
        assert!(
            high_chroma > 60,
            "quadrant {name} missing colored motion trails/guides (high_chroma={high_chroma})"
        );
    }

    let _ = fs::remove_dir_all(&dir);
}

/// Values the reference table once ruled out: a request past each of them runs.
#[test]
fn sizes_and_counts_past_the_old_reference_ranges_run() {
    let dir = common::temp_dir(
        std::env::temp_dir().join(format!("ff_self_corr_ranges_{}", std::process::id())),
    );
    write_humanoid_rig_gltf(&dir, "actor.gltf");
    let sheet = run_cli(
        &dir,
        r#"{"op":"motion-sheet","model":"actor.gltf","clip":"Idle","output":"sheet.png","size":1100}"#,
    );
    assert_eq!(sheet.get("result").get("width").as_f64(), 1100.0);

    let clips = vec![r#""Idle""#; 17].join(",");
    let diff = run_cli(
        &dir,
        &format!(r#"{{"op":"diff","model":"actor.gltf","clips":[{clips}]}}"#),
    );
    let compared = diff.get("result").get("comparisons").as_arr().len();
    assert_eq!(compared, 16);

    let mut b = common::glb::SceneGlbBuilder::new();
    let mat = common::glb::PbrMat::new("body", [0.7; 3], 0.0, 0.5);
    b.add_box([0.0; 3], [1.0; 3], &mat);
    fs::write(dir.join("box.glb"), b.build()).unwrap();
    let faces = |segments: usize| {
        let r = run_cli(
            &dir,
            &format!(
                r#"{{"op":"mesh-polish","model":"box.glb","output":"b{segments}.glb","mode":"edge_bevel","bevel_radius":0.05,"segments":{segments}}}"#
            ),
        );
        r.get("result").get("faces_after").as_f64()
    };
    let (four, six) = (faces(4), faces(6));
    assert!(six > four, "segments 6 is not capped at 4: {four} {six}");
    let _ = fs::remove_dir_all(&dir);
}
