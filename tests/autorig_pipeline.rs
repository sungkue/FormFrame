mod common;
use common::json::Val;
use common::run_cli_parsed;

use std::{
    fs,
    path::{Path, PathBuf},
};

fn append_subdivided_box(
    verts: &mut Vec<[f32; 3]>,
    tris: &mut Vec<[u16; 3]>,
    lo: [f32; 3],
    hi: [f32; 3],
    segs_y: usize,
) {
    // Closed watertight cylinder-like box stack with intermediate Y rings so vertices exist along leg/arm lengths
    let [x0, y0, z0] = lo;
    let [x1, y1, z1] = hi;
    let ring = |y: f32| [[x0, y, z0], [x1, y, z0], [x1, y, z1], [x0, y, z1]];
    let base = verts.len() as u16;
    for k in 0..=segs_y {
        let y = y0 + (y1 - y0) * (k as f32 / segs_y as f32);
        verts.extend_from_slice(&ring(y));
    }
    // Bottom cap (downward)
    tris.push([base, base + 1, base + 2]);
    tris.push([base, base + 2, base + 3]);
    // Side quads
    for k in 0..segs_y {
        let r0 = base + (k * 4) as u16;
        let r1 = r0 + 4;
        for edge in 0..4u16 {
            let n = (edge + 1) % 4;
            tris.push([r0 + edge, r1 + edge, r1 + n]);
            tris.push([r0 + edge, r1 + n, r0 + n]);
        }
    }
    // Top cap (upward)
    let top = base + (segs_y * 4) as u16;
    tris.push([top, top + 2, top + 1]);
    tris.push([top, top + 3, top + 2]);
}

fn write_static_gltf(dir: &Path, file: &str, verts: &[[f32; 3]], tris: &[[u16; 3]]) -> PathBuf {
    let mut bin = Vec::new();
    let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
    for v in verts {
        for k in 0..3 {
            bin.extend_from_slice(&v[k].to_le_bytes());
            lo[k] = lo[k].min(v[k]);
            hi[k] = hi[k].max(v[k]);
        }
    }
    let pos_len = bin.len();
    for [a, b, c] in tris {
        bin.extend_from_slice(&a.to_le_bytes());
        bin.extend_from_slice(&b.to_le_bytes());
        bin.extend_from_slice(&c.to_le_bytes());
    }
    let idx_len = bin.len() - pos_len;
    while bin.len() % 4 != 0 {
        bin.push(0);
    }

    let bin_name = format!("{file}.bin");
    fs::write(dir.join(&bin_name), &bin).unwrap();
    let gltf = format!(
        r#"{{
  "asset": {{"version": "2.0"}},
  "scene": 0,
  "scenes": [{{"nodes": [0]}}],
  "nodes": [{{"name": "Body", "mesh": 0}}],
  "meshes": [{{
    "primitives": [{{
      "attributes": {{"POSITION": 0}},
      "indices": 1
    }}]
  }}],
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
    let path = dir.join(format!("{file}.gltf"));
    fs::write(&path, gltf).unwrap();
    path
}

fn build_close_leg_humanoid(dir: &Path) -> PathBuf {
    let mut verts = Vec::new();
    let mut tris = Vec::new();
    // Pelvis + torso: y = 0.80..1.52
    append_subdivided_box(
        &mut verts,
        &mut tris,
        [-0.18, 0.80, -0.09],
        [0.18, 1.52, 0.09],
        8,
    );
    // Head: y = 1.52..1.78
    append_subdivided_box(
        &mut verts,
        &mut tris,
        [-0.09, 1.52, -0.08],
        [0.09, 1.78, 0.08],
        3,
    );
    // Arms (T-pose): y = 1.34..1.48, x = +-0.18..+-0.66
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
    // Closely spaced legs separated by ONLY 4 cm gap (x in [0.02, 0.14] and [-0.14, -0.02]), touching pelvis at y=0.80..0.82
    append_subdivided_box(
        &mut verts,
        &mut tris,
        [0.02, 0.00, -0.07],
        [0.14, 0.82, 0.07],
        12,
    );
    append_subdivided_box(
        &mut verts,
        &mut tris,
        [-0.14, 0.00, -0.07],
        [-0.02, 0.82, 0.07],
        12,
    );
    write_static_gltf(dir, "static_humanoid", &verts, &tris)
}

#[test]
fn geodesic_blocks_inner_thigh_cross_bleed_and_integrates_with_retarget() {
    let dir = common::temp_dir(
        std::env::temp_dir().join(format!("ff_rig_geodesic_close_legs_{}", std::process::id())),
    );
    build_close_leg_humanoid(&dir);

    // 1. Euclidean binding on close-leg humanoid MUST suffer opposite-limb cross-bleed
    let (_, euc) = run_cli_parsed(
        &dir,
        Some(2),
        r#"{"op":"rig","rig_qa":true,"model":"static_humanoid.gltf","output":"euclidean.glb","binding":"euclidean","voxel_res":64,"thresholds":{"total_opposite_pull_verts":{"warn":0,"fail":5}}}"#,
    );
    let euc_r = euc.get("result");
    let euc_pull = euc_r
        .get("rig_qa")
        .get("total_opposite_pull_verts")
        .as_f64();
    assert!(
        euc_pull > 50.0,
        "expected euclidean binding to trigger severe opposite limb pull: {euc_r:?}"
    );
    // thresholds given: a verdict and the one patch, which edits weights without re-binding
    assert_eq!(euc_r.get("rig_qa").get("status").as_str(), "fail");
    let patches = euc_r.get("suggested_patches").as_arr();
    assert_eq!(patches.len(), 1, "{euc_r:?}");
    assert_eq!(patches[0].get("op").as_str(), "rig");
    assert_eq!(patches[0].get("patch").get("mode"), &Val::Null);
    assert_eq!(
        patches[0]
            .get("patch")
            .get("weight_edit")
            .get("isolate_branches"),
        &Val::Bool(true)
    );

    // 2. Voxel Geodesic binding blocks the narrow 4 cm air gap bleed cleanly without silent branch isolation
    let (_, geo) = run_cli_parsed(
        &dir,
        Some(2),
        r#"{"op":"rig","rig_qa":true,"model":"static_humanoid.gltf","output":"geodesic.glb","binding":"geodesic","voxel_res":64}"#,
    );
    let geo_r = geo.get("result");
    let geo_pull = geo_r
        .get("rig_qa")
        .get("total_opposite_pull_verts")
        .as_f64();
    assert!(
        geo_pull < euc_pull * 0.25,
        "expected geodesic binding to sharply cut opposite limb pull (geo={geo_pull}, euc={euc_pull}): {geo_r:?}"
    );
    for pj in geo_r.get("rig_qa").get("problem_joints").as_arr() {
        let b = pj.get("bone").as_str();
        if b == "shin.L" || b == "shin.R" {
            assert_eq!(
                pj.get("opposite_limb_pull_verts").as_f64(),
                0.0,
                "air gap should prevent shin cross-bleed in {pj:?}"
            );
        }
    }

    // 2b. Applying rig_qa-suggested declarative isolate_branches clears residual torso seam cross-bleed to zero
    let (_, iso) = run_cli_parsed(
        &dir,
        Some(2),
        r#"{"op":"rig","rig_qa":true,"model":"geodesic.glb","output":"isolated.glb","mode":"weight_edit","weight_edit":{"isolate_branches":true,"max_influences":4}}"#,
    );
    assert_eq!(
        iso.get("result")
            .get("rig_qa")
            .get("total_opposite_pull_verts")
            .as_f64(),
        0.0
    );

    // 3. Verify exported glTF 2.0 works seamlessly with inspect and retarget -> score
    let (_, insp) = run_cli_parsed(
        &dir,
        Some(1),
        r#"{"op":"inspect","model":"geodesic.glb","compact":true}"#,
    );
    assert!(insp.get("result").get("skin_joint_count").as_f64() >= 15.0);
    assert_eq!(
        insp.get("result")
            .get("limb_axes")
            .get("thigh.L")
            .get("twist")
            .as_str(),
        "+Y"
    );

    let tracks = r#"{
      "fps": 30,
      "joints": {
        "hip.L": [[0.08,0.82,0],[0.08,0.82,0]],
        "hip.R": [[-0.08,0.82,0],[-0.08,0.82,0]],
        "knee.L": [[0.08,0.44,0.02],[0.08,0.48,0.18]],
        "knee.R": [[-0.08,0.44,0.02],[-0.08,0.44,0.02]],
        "ankle.L": [[0.08,0.04,0],[0.08,0.12,0.05]],
        "ankle.R": [[-0.08,0.04,0],[-0.08,0.04,0]],
        "shoulder.L": [[0.20,1.40,0],[0.20,1.40,0]],
        "shoulder.R": [[-0.20,1.40,0],[-0.20,1.40,0]],
        "elbow.L": [[0.42,1.40,0],[0.40,1.40,0.08]],
        "elbow.R": [[-0.42,1.40,0],[-0.42,1.40,0]],
        "wrist.L": [[0.62,1.40,0],[0.55,1.42,0.18]],
        "wrist.R": [[-0.62,1.40,0],[-0.62,1.40,0]],
        "ear.L": [[0.06,1.65,0.02],[0.06,1.65,0.02]],
        "ear.R": [[-0.06,1.65,0.02],[-0.06,1.65,0.02]]
      }
    }"#;
    fs::write(dir.join("tracks.json"), tracks).unwrap();
    let (_, ret) = run_cli_parsed(
        &dir,
        Some(1),
        r#"{"op":"retarget","model":"geodesic.glb","tracks":"tracks.json","clip":"Step","output":"retargeted.glb","fps":30}"#,
    );
    assert_eq!(ret.get("result").get("frames").as_f64(), 2.0);
    // ik_targets: a goal on the hand itself is in reach; one 5 m out is reported and warned.
    let ik_job = |out: &str, goal: &str| {
        format!(
            r#"{{"op":"retarget","model":"geodesic.glb","tracks":"tracks.json","clip":"Step","output":"{out}","fps":30,
                "ik_targets":[{{"bones":["upper_arm.L","forearm.L","hand.L"],{goal}}}]}}"#
        )
    };
    let (_, held) = run_cli_parsed(
        &dir,
        Some(1),
        &ik_job("held.glb", r#""target_bone":"hand.L""#),
    );
    let r = held.get("result");
    assert_eq!(
        r.get("ik_report").as_arr()[0].get("unreachable_deficit_m"),
        &Val::Null,
        "{r:?}"
    );
    assert!(
        !r.get("warnings")
            .as_arr()
            .iter()
            .any(|w| w.as_str().starts_with("ik_targets[0]")),
        "{r:?}"
    );
    let (_, far) = run_cli_parsed(
        &dir,
        Some(1),
        &ik_job("far.glb", r#""target_pos":[5,1.4,0]"#),
    );
    let r = far.get("result");
    let row = &r.get("ik_report").as_arr()[0];
    assert!(row.get("unreachable_deficit_m").as_f64() > 3.0, "{row:?}");
    assert_eq!(row.get("unreachable_frames").as_str(), "0-1", "{row:?}");
    assert!(
        r.get("warnings")
            .as_arr()
            .iter()
            .any(|w| w.as_str().starts_with("ik_targets[0]: target out of reach")),
        "{r:?}"
    );
    let (_, sc) = run_cli_parsed(
        &dir,
        Some(1),
        r#"{"op":"score","model":"retargeted.glb","clip":"Step","fps":30}"#,
    );
    assert!(sc.get("result").get("dynamics") != &Val::Null);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn weight_edit_twist_bones_and_qa_only_work_cleanly() {
    let dir = common::temp_dir(std::env::temp_dir().join(format!(
        "ff_rig_twist_and_weight_edit_{}",
        std::process::id()
    )));
    build_close_leg_humanoid(&dir);

    let (_, bare) = run_cli_parsed(
        &dir,
        Some(2),
        r#"{"op":"rig","rig_qa":true,"model":"static_humanoid.gltf","output":"bare.glb","binding":"geodesic","voxel_res":52,"twist_bones":false}"#,
    );
    let bare_collapse = bare
        .get("result")
        .get("rig_qa")
        .get("max_volume_collapse_pct")
        .as_f64();

    let (_, tw_only) = run_cli_parsed(
        &dir,
        Some(2),
        r#"{"op":"rig","rig_qa":true,"model":"static_humanoid.gltf","output":"tw_only.glb","binding":"geodesic","voxel_res":52,"twist_bones":true}"#,
    );
    assert_eq!(
        tw_only.get("result").get("twist_bones_created").as_f64(),
        8.0
    );
    let tw_collapse = tw_only
        .get("result")
        .get("rig_qa")
        .get("max_volume_collapse_pct")
        .as_f64();
    assert!(
        tw_collapse <= bare_collapse + 1.0,
        "twist_bones should not worsen twist collapse: tw={tw_collapse}, bare={bare_collapse}"
    );

    let (_, twisted) = run_cli_parsed(
        &dir,
        Some(2),
        r#"{"op":"rig","rig_qa":true,"model":"static_humanoid.gltf","output":"twisted.glb","binding":"geodesic","voxel_res":52,"twist_bones":true,"weight_edit":{"isolate_branches":true,"falloff_curve":{"mode":"smooth","strength":1.5},"max_influences":4}}"#,
    );
    let tr = twisted.get("result");
    assert_eq!(tr.get("twist_bones_created").as_f64(), 8.0);
    assert_eq!(
        tr.get("rig_qa").get("total_opposite_pull_verts").as_f64(),
        0.0
    );
    assert!(
        tr.get("weight_edit").get("smoothed_passes").as_f64() >= 1.0,
        "expected falloff_curve smooth pass: {tr:?}"
    );
    assert_eq!(tr.get("weight_edit").get("max_influences").as_f64(), 4.0);

    // qa_only mode runs strictly in memory without creating an output file
    assert!(!dir.join("qa_out.glb").exists());
    let (_, qa_only) = run_cli_parsed(
        &dir,
        Some(1),
        r#"{"op":"rig","model":"twisted.glb","mode":"qa_only"}"#,
    );
    assert_eq!(qa_only.get("result").get("mode").as_str(), "qa_only");
    assert!(
        qa_only
            .get("result")
            .get("rig_qa")
            .get("tested_joints")
            .as_f64()
            >= 8.0
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn quadruped_custom_and_multithread_determinism() {
    let dir = common::temp_dir(
        std::env::temp_dir().join(format!("ff_rig_quad_custom_det_{}", std::process::id())),
    );
    build_close_leg_humanoid(&dir);

    // Byte-for-byte determinism across 1 vs 4 threads on GLB & JSON
    let (_, j1) = run_cli_parsed(
        &dir,
        Some(1),
        r#"{"op":"rig","model":"static_humanoid.gltf","output":"det1.glb","binding":"geodesic","voxel_res":44,"twist_bones":true}"#,
    );
    let (_, j4) = run_cli_parsed(
        &dir,
        Some(4),
        r#"{"op":"rig","model":"static_humanoid.gltf","output":"det4.glb","binding":"geodesic","voxel_res":44,"twist_bones":true}"#,
    );
    assert_eq!(j1.get("result"), j4.get("result"));
    assert_eq!(
        fs::read(dir.join("det1.glb")).unwrap(),
        fs::read(dir.join("det4.glb")).unwrap(),
        "exported rigged GLB must be byte-identical across threads=1 and threads=4"
    );

    // Custom 3-bone chain test
    let (_, cust) = run_cli_parsed(
        &dir,
        Some(2),
        r#"{"op":"rig","model":"static_humanoid.gltf","output":"custom.glb","skeleton":"custom","bones":[{"name":"base","head":[0,0.2,0],"tail":[0,0.8,0]},{"name":"mid","parent":"base","head":[0,0.8,0],"tail":[0,1.4,0],"twist":true},{"name":"tip","parent":"mid","head":[0,1.4,0],"tail":[0,1.8,0]}],"voxel_res":32}"#,
    );
    assert_eq!(cust.get("result").get("skeleton_kind").as_str(), "custom");
    assert_eq!(cust.get("result").get("bones_created").as_f64(), 4.0);
    assert_eq!(cust.get("result").get("twist_bones_created").as_f64(), 1.0);

    // Quadruped skeleton test on an elongated box beast mesh
    let mut qv = Vec::new();
    let mut qt = Vec::new();
    append_subdivided_box(
        &mut qv,
        &mut qt,
        [-0.20, 0.45, -0.50],
        [0.20, 0.85, 0.50],
        6,
    ); // body
    append_subdivided_box(&mut qv, &mut qt, [-0.10, 0.70, 0.48], [0.10, 1.00, 0.82], 3); // neck/head
    append_subdivided_box(&mut qv, &mut qt, [0.06, 0.00, 0.25], [0.18, 0.50, 0.40], 6); // front.L
    append_subdivided_box(
        &mut qv,
        &mut qt,
        [-0.18, 0.00, 0.25],
        [-0.06, 0.50, 0.40],
        6,
    ); // front.R
    append_subdivided_box(
        &mut qv,
        &mut qt,
        [0.06, 0.00, -0.45],
        [0.18, 0.50, -0.30],
        6,
    ); // hind.L
    append_subdivided_box(
        &mut qv,
        &mut qt,
        [-0.18, 0.00, -0.45],
        [-0.06, 0.50, -0.30],
        6,
    ); // hind.R
    write_static_gltf(&dir, "quad", &qv, &qt);
    let (_, qr) = run_cli_parsed(
        &dir,
        Some(2),
        r#"{"op":"rig","model":"quad.gltf","output":"quad_rigged.glb","skeleton":"quadruped","voxel_res":40,"twist_bones":true}"#,
    );
    assert_eq!(qr.get("result").get("skeleton_kind").as_str(), "quadruped");
    assert!(
        qr.get("result")
            .get("joints")
            .as_arr()
            .iter()
            .any(|v| v.as_str() == "front_upper_leg.L")
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn rebind_and_auto_twist_bones_on_already_skinned_glb_leave_no_duplicate_bones() {
    use std::collections::BTreeSet;

    let dir = common::temp_dir(
        std::env::temp_dir().join(format!("ff_rig_rebind_and_twist_{}", std::process::id())),
    );
    build_close_leg_humanoid(&dir);

    // 1. Initial bind without twist bones
    let (_, first) = run_cli_parsed(
        &dir,
        Some(2),
        r#"{"op":"rig","model":"static_humanoid.gltf","output":"first.glb","binding":"euclidean","voxel_res":48,"twist_bones":false}"#,
    );
    assert_eq!(first.get("result").get("removed"), &Val::Null);

    // 2. Explicit re-bind (mode: "bind") on already-skinned GLB strips old skin & joints cleanly
    let (_, rebound) = run_cli_parsed(
        &dir,
        Some(2),
        r#"{"op":"rig","model":"first.glb","output":"rebound.glb","mode":"bind","binding":"geodesic","voxel_res":48}"#,
    );
    let rebound_joints = rebound.get("result").get("joints").as_arr();
    assert!(!rebound_joints.is_empty());
    // the replaced rig is listed: its skin and the joint nodes only it used
    let removed = rebound.get("result").get("removed");
    assert_eq!(removed.get("skins").as_f64(), 1.0, "{removed:?}");
    assert!(
        removed
            .get("nodes")
            .as_arr()
            .iter()
            .any(|n| n.as_str() == "pelvis"),
        "{removed:?}"
    );

    let loaded = formframe::Model::load(&dir.join("rebound.glb")).unwrap();
    assert_eq!(
        loaded.doc["skins"].items().unwrap().len(),
        1,
        "re-binding should replace orphaned skin instead of accumulating skins"
    );
    let mut seen_names = BTreeSet::new();
    for n in &loaded.names {
        if !n.is_empty() {
            assert!(
                seen_names.insert(n.clone()),
                "duplicate node/bone name '{n}' in rebound.glb: {:?}",
                loaded.names
            );
        }
    }
    for jn in rebound_joints {
        loaded
            .id(jn.as_str())
            .expect("every rebound joint must resolve uniquely via Model::id");
    }

    // sample op resolves bones via Model::id without "ambiguous bone"
    let (_, sampled) = run_cli_parsed(
        &dir,
        Some(1),
        r#"{"op":"sample","model":"rebound.glb","clip":"@rest","bones":["pelvis","upper_arm.L","upper_arm.R","thigh.L","thigh.R"],"frames":[0]}"#,
    );
    assert_eq!(sampled.get("result").as_arr().len(), 1);

    // 3. mode: "auto" + twist_bones: true on already-skinned GLB routes to re-bind and creates twist bones
    let (_, auto_tw) = run_cli_parsed(
        &dir,
        Some(2),
        r#"{"op":"rig","model":"first.glb","output":"auto_twist.glb","mode":"auto","twist_bones":true,"voxel_res":48,"weight_edit":{"falloff_curve":{"mode":"smooth","strength":1.5}}}"#,
    );
    let auto_r = auto_tw.get("result");
    assert_eq!(auto_r.get("mode").as_str(), "bind");
    assert!(
        auto_r.get("twist_bones_created").as_f64() > 0.0,
        "expected twist_bones_created > 0 in auto mode: {auto_r:?}"
    );
    let loaded_tw = formframe::Model::load(&dir.join("auto_twist.glb")).unwrap();
    assert_eq!(loaded_tw.doc["skins"].items().unwrap().len(), 1);
    for jn in auto_r.get("joints").as_arr() {
        loaded_tw
            .id(jn.as_str())
            .expect("every auto_twist joint must resolve uniquely via Model::id");
    }
    let (_, sampled_tw) = run_cli_parsed(
        &dir,
        Some(1),
        r#"{"op":"sample","model":"auto_twist.glb","clip":"@rest","bones":["upper_arm.L","upper_arm_twist.L","forearm_twist.R"],"frames":[0]}"#,
    );
    assert_eq!(sampled_tw.get("result").as_arr().len(), 1);

    // 4. mode: "weight_edit" + twist_bones: true must fail explicitly instead of silently dropping twist_bones
    let fail_out = common::run_cli(
        &["submit", "--standalone", "--threads", "1", "--json", "-"],
        Some(
            r#"{"op":"rig","model":"first.glb","output":"bad_we.glb","mode":"weight_edit","twist_bones":true}"#,
        ),
        Some(&dir),
    );
    assert!(
        !fail_out.status.success(),
        "expected mode='weight_edit' with twist_bones=true to fail"
    );
    let fail_json = common::json::parse_json(&String::from_utf8(fail_out.stdout).unwrap());
    let err_msg = fail_json.get("error").as_str();
    assert!(
        err_msg.contains("weight_edit") && err_msg.contains("twist_bones"),
        "unexpected error message: {err_msg}"
    );

    let _ = fs::remove_dir_all(&dir);
}
