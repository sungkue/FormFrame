#![allow(clippy::needless_range_loop)]
mod common;
use common::json::{Val, parse_json};
use common::run_cli_parsed;

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

struct BinBuilder {
    data: Vec<u8>,
    views: Vec<String>,
    accessors: Vec<String>,
}

impl BinBuilder {
    fn new() -> Self {
        Self {
            data: Vec::new(),
            views: Vec::new(),
            accessors: Vec::new(),
        }
    }
    fn push_bytes(&mut self, bytes: &[u8]) -> usize {
        while !self.data.len().is_multiple_of(4) {
            self.data.push(0);
        }
        let off = self.data.len();
        self.data.extend_from_slice(bytes);
        while !self.data.len().is_multiple_of(4) {
            self.data.push(0);
        }
        let id = self.views.len();
        self.views.push(format!(
            "{{\"buffer\":0,\"byteOffset\":{off},\"byteLength\":{}}}",
            bytes.len()
        ));
        id
    }
    fn acc_f32_vec3(&mut self, pts: &[[f32; 3]], with_bounds: bool) -> usize {
        let mut bytes = Vec::with_capacity(pts.len() * 12);
        let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
        for p in pts {
            for k in 0..3 {
                bytes.extend_from_slice(&p[k].to_le_bytes());
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        let bv = self.push_bytes(&bytes);
        let id = self.accessors.len();
        let bounds = if with_bounds {
            format!(
                ",\"min\":[{},{},{}],\"max\":[{},{},{}]",
                lo[0], lo[1], lo[2], hi[0], hi[1], hi[2]
            )
        } else {
            String::new()
        };
        self.accessors.push(format!(
            "{{\"bufferView\":{bv},\"componentType\":5126,\"count\":{},\"type\":\"VEC3\"{bounds}}}",
            pts.len()
        ));
        id
    }
    fn acc_f32_vec4(&mut self, vs: &[[f32; 4]]) -> usize {
        let mut bytes = Vec::with_capacity(vs.len() * 16);
        for v in vs {
            for &x in v {
                bytes.extend_from_slice(&x.to_le_bytes());
            }
        }
        let bv = self.push_bytes(&bytes);
        let id = self.accessors.len();
        self.accessors.push(format!(
            "{{\"bufferView\":{bv},\"componentType\":5126,\"count\":{},\"type\":\"VEC4\"}}",
            vs.len()
        ));
        id
    }
    fn acc_u8_vec4(&mut self, vs: &[[u8; 4]]) -> usize {
        let mut bytes = Vec::with_capacity(vs.len() * 4);
        for v in vs {
            bytes.extend_from_slice(v);
        }
        let bv = self.push_bytes(&bytes);
        let id = self.accessors.len();
        self.accessors.push(format!(
            "{{\"bufferView\":{bv},\"componentType\":5121,\"count\":{},\"type\":\"VEC4\"}}",
            vs.len()
        ));
        id
    }
    fn acc_f32_scalar(&mut self, vs: &[f32]) -> usize {
        let mut bytes = Vec::with_capacity(vs.len() * 4);
        let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
        for &v in vs {
            bytes.extend_from_slice(&v.to_le_bytes());
            lo = lo.min(v);
            hi = hi.max(v);
        }
        let bv = self.push_bytes(&bytes);
        let id = self.accessors.len();
        self.accessors.push(format!(
            "{{\"bufferView\":{bv},\"componentType\":5126,\"count\":{},\"type\":\"SCALAR\",\"min\":[{lo}],\"max\":[{hi}]}}",
            vs.len()
        ));
        id
    }
    fn acc_u16_scalar(&mut self, vs: &[u16]) -> usize {
        let mut bytes = Vec::with_capacity(vs.len() * 2);
        for &v in vs {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        let bv = self.push_bytes(&bytes);
        let id = self.accessors.len();
        self.accessors.push(format!(
            "{{\"bufferView\":{bv},\"componentType\":5123,\"count\":{},\"type\":\"SCALAR\"}}",
            vs.len()
        ));
        id
    }
}

fn box_verts_tris(lo: [f32; 3], hi: [f32; 3]) -> (Vec<[f32; 3]>, Vec<[u16; 3]>) {
    let [x0, y0, z0] = lo;
    let [x1, y1, z1] = hi;
    let verts = vec![
        [x0, y0, z0],
        [x1, y0, z0],
        [x1, y1, z0],
        [x0, y1, z0],
        [x0, y0, z1],
        [x1, y0, z1],
        [x1, y1, z1],
        [x0, y1, z1],
    ];
    let tris = vec![
        [0, 2, 1],
        [0, 3, 2],
        [4, 5, 6],
        [4, 6, 7],
        [0, 1, 5],
        [0, 5, 4],
        [2, 3, 7],
        [2, 7, 6],
        [0, 4, 7],
        [0, 7, 3],
        [1, 2, 6],
        [1, 6, 5],
    ];
    (verts, tris)
}

fn rot_y_q(deg: f64) -> [f32; 4] {
    let (s, c) = (deg.to_radians() * 0.5).sin_cos();
    [0.0, s as f32, 0.0, c as f32]
}

fn rot_x_q(deg: f64) -> [f32; 4] {
    let (s, c) = (deg.to_radians() * 0.5).sin_cos();
    [s as f32, 0.0, 0.0, c as f32]
}

fn write_sword_rig(dir: &Path) -> PathBuf {
    // Nodes:
    // 0: pelvis [0, 0.9, 0]
    // 1: chest [0, 0.4, 0]
    // 2: upper_arm.R [-0.2, 0.1, 0]
    // 3: forearm.R [-0.3, 0, 0]
    // 4: hand.R [-0.25, 0, 0]
    // 5: Greatsword (rigid attached to hand.R, [0, 0, 0.65])
    // 6: skinned mesh node
    // 7: upper_arm.L [0.2, 0.1, 0]
    // 8: forearm.L [0.3, 0, 0]
    // 9: hand.L [0.25, 0, 0]
    // 10: foot.L [0.12, -0.9, 0]
    // 11: foot.R [-0.12, -0.9, 0]
    let mut b = BinBuilder::new();
    let mut body_verts = Vec::new();
    let mut body_joints = Vec::new();
    let mut body_weights = Vec::new();
    let mut body_tris = Vec::new();
    let mut add_part = |lo: [f32; 3], hi: [f32; 3], joint_idx: u8| {
        let base = body_verts.len() as u16;
        let (vs, ts) = box_verts_tris(lo, hi);
        for v in vs {
            body_verts.push(v);
            body_joints.push([joint_idx, 0, 0, 0]);
            body_weights.push([1.0, 0.0, 0.0, 0.0]);
        }
        for [a, c, d] in ts {
            body_tris.push(base + a);
            body_tris.push(base + c);
            body_tris.push(base + d);
        }
    };
    add_part([-0.18, 0.8, -0.12], [0.18, 1.1, 0.12], 0); // pelvis
    add_part([-0.22, 1.1, -0.14], [0.22, 1.5, 0.14], 1); // chest
    add_part([-0.5, 1.32, -0.06], [-0.2, 1.48, 0.06], 2); // upper_arm.R
    add_part([-0.75, 1.33, -0.05], [-0.5, 1.47, 0.05], 3); // forearm.R
    add_part([0.2, 1.32, -0.06], [0.5, 1.48, 0.06], 5); // upper_arm.L
    add_part([-0.18, 0.0, -0.10], [-0.06, 0.8, 0.14], 9); // foot.R / leg

    let pos_acc = b.acc_f32_vec3(&body_verts, true);
    let jnt_acc = b.acc_u8_vec4(&body_joints);
    let wgt_acc = b.acc_f32_vec4(&body_weights);
    let idx_acc = b.acc_u16_scalar(&body_tris);

    let (sw_vs, sw_ts) = box_verts_tris([-0.05, -0.05, 0.0], [0.05, 0.05, 1.0]);
    let sw_pos = b.acc_f32_vec3(&sw_vs, true);
    let sw_flat: Vec<u16> = sw_ts.into_iter().flatten().collect();
    let sw_idx = b.acc_u16_scalar(&sw_flat);

    let fps = 30.0f32;
    let n = 30usize;
    let times: Vec<f32> = (0..n).map(|i| i as f32 / fps).collect();
    let t_acc = b.acc_f32_scalar(&times);

    // Clip 0: RoboticLinear (constant speed Y-rotation on upper_arm.R, zero lag)
    let robo_rots: Vec<[f32; 4]> = (0..n)
        .map(|i| rot_y_q(-45.0 + 135.0 * (i as f64 / (n - 1) as f64)))
        .collect();
    let robo_acc = b.acc_f32_vec4(&robo_rots);

    // Clip 1: SmoothSwing (5th-order smoothstep easing + proximal->distal kinetic lag)
    let gauss = |f: f64, center: f64| (-0.5 * ((f - center) / 2.2).powi(2)).exp();
    let integral_curve = |center: f64, total: f64| -> Vec<[f32; 4]> {
        let vals: Vec<f64> = (0..n)
            .map(|k| (0..=k).map(|i| gauss(i as f64, center)).sum::<f64>())
            .collect();
        let max_v = vals.last().copied().unwrap().max(1e-6);
        vals.into_iter()
            .map(|v| rot_y_q(-30.0 + total * (v / max_v)))
            .collect()
    };
    let smooth_chest = b.acc_f32_vec4(&integral_curve(10.0, 15.0));
    let smooth_uarm = b.acc_f32_vec4(&integral_curve(14.0, 50.0));
    let smooth_farm = b.acc_f32_vec4(&integral_curve(18.0, 130.0));

    // Clip 2: SuddenStop (wind up, rapid slash peaking at f=14..15, abrupt halt at f=16)
    let stop_uarm: Vec<[f32; 4]> = (0..n)
        .map(|f| {
            let deg = if f <= 9 {
                0.0
            } else if f <= 15 {
                let u = (f - 9) as f64 / 6.0;
                u * u * 120.0
            } else {
                120.0
            };
            rot_y_q(deg)
        })
        .collect();
    let stop_farm: Vec<[f32; 4]> = (0..n)
        .map(|f| {
            let deg = if f <= 10 {
                0.0
            } else if f <= 15 {
                let u = (f - 10) as f64 / 5.0;
                u * u * 90.0
            } else {
                90.0
            };
            rot_y_q(deg)
        })
        .collect();
    let stop_uarm_acc = b.acc_f32_vec4(&stop_uarm);
    let stop_farm_acc = b.acc_f32_vec4(&stop_farm);

    // Note: forearm.R has a +90 deg X roll in rest pose, while forearm.L has identity rest rotation!
    let rx90 = rot_x_q(90.0);

    let bin_path = dir.join("sword_rig.bin");
    fs::write(&bin_path, &b.data).unwrap();

    let gltf = format!(
        r#"{{
  "asset": {{"version": "2.0"}},
  "scene": 0,
  "scenes": [{{"nodes": [0, 6]}}],
  "nodes": [
    {{"name": "pelvis", "translation": [0, 0.9, 0], "children": [1, 10, 11]}},
    {{"name": "chest", "translation": [0, 0.4, 0], "children": [2, 7]}},
    {{"name": "upper_arm.R", "translation": [-0.2, 0.1, 0], "children": [3]}},
    {{"name": "forearm.R", "translation": [-0.3, 0, 0], "rotation": [{},{},{},{}], "children": [4]}},
    {{"name": "hand.R", "translation": [-0.25, 0, 0], "children": [5]}},
    {{"name": "Greatsword", "translation": [0, 0, 0], "mesh": 1}},
    {{"name": "BodyMesh", "mesh": 0, "skin": 0}},
    {{"name": "upper_arm.L", "translation": [0.2, 0.1, 0], "children": [8]}},
    {{"name": "forearm.L", "translation": [0.3, 0, 0], "children": [9]}},
    {{"name": "hand.L", "translation": [0.25, 0, 0]}},
    {{"name": "foot.L", "translation": [0.12, -0.9, 0]}},
    {{"name": "foot.R", "translation": [-0.12, -0.9, 0]}}
  ],
  "meshes": [
    {{"primitives": [{{"attributes": {{"POSITION": {pos_acc}, "JOINTS_0": {jnt_acc}, "WEIGHTS_0": {wgt_acc}}}, "indices": {idx_acc}}}]}},
    {{"primitives": [{{"attributes": {{"POSITION": {sw_pos}}}, "indices": {sw_idx}}}]}}
  ],
  "skins": [{{"joints": [0, 1, 2, 3, 4, 7, 8, 9, 10, 11]}}],
  "animations": [
    {{
      "name": "RoboticLinear",
      "samplers": [{{"input": {t_acc}, "output": {robo_acc}}}],
      "channels": [{{"sampler": 0, "target": {{"node": 2, "path": "rotation"}}}}]
    }},
    {{
      "name": "SmoothSwing",
      "samplers": [
        {{"input": {t_acc}, "output": {smooth_chest}}},
        {{"input": {t_acc}, "output": {smooth_uarm}}},
        {{"input": {t_acc}, "output": {smooth_farm}}}
      ],
      "channels": [
        {{"sampler": 0, "target": {{"node": 1, "path": "rotation"}}}},
        {{"sampler": 1, "target": {{"node": 2, "path": "rotation"}}}},
        {{"sampler": 2, "target": {{"node": 3, "path": "rotation"}}}}
      ]
    }},
    {{
      "name": "SuddenStop",
      "samplers": [
        {{"input": {t_acc}, "output": {stop_uarm_acc}}},
        {{"input": {t_acc}, "output": {stop_farm_acc}}}
      ],
      "channels": [
        {{"sampler": 0, "target": {{"node": 2, "path": "rotation"}}}},
        {{"sampler": 1, "target": {{"node": 3, "path": "rotation"}}}}
      ]
    }}
  ],
  "buffers": [{{"byteLength": {}, "uri": "sword_rig.bin"}}],
  "bufferViews": [{}],
  "accessors": [{}]
}}"#,
        rx90[0],
        rx90[1],
        rx90[2],
        rx90[3],
        b.data.len(),
        b.views.join(","),
        b.accessors.join(","),
    );
    let gltf_path = dir.join("sword_rig.gltf");
    fs::write(&gltf_path, gltf).unwrap();
    gltf_path
}

/// Every suggested game-timing patch is a request game-timing accepts (0 <= tell_s <= hit_s).
fn assert_valid_timing_patches(result: &Val) {
    for p in result.get("suggested_patches").as_arr_or_empty() {
        if p.get("op").as_str() == "game-timing" {
            let t = p.get("patch").get("timing");
            let (tell, hit) = (t.get("tell_s").as_f64(), t.get("hit_s").as_f64());
            assert!(
                (0.0..=hit).contains(&tell),
                "invalid game-timing patch: {p:?}"
            );
        }
    }
}

#[test]
fn score_and_trails_distinguish_robotic_linear_vs_smooth_swing() {
    let dir = common::temp_dir(
        std::env::temp_dir().join(format!("ff_dyn_robotic_vs_swing_{}", std::process::id())),
    );
    write_sword_rig(&dir);

    let (_, robo_score) = run_cli_parsed(
        &dir,
        Some(2),
        r#"{"op":"score","model":"sword_rig.gltf","clip":"RoboticLinear","fps":30,"markers":[{"bone":"hand.R","mesh_tip":"Greatsword"}]}"#,
    );
    let r = &robo_score.get("result");
    assert!(
        r.get("arc_metrics").get("robotic_linear").as_bool(),
        "expected robotic_linear=true: {:?}",
        r.get("arc_metrics")
    );
    assert!(r.get("arc_metrics").get("uniformity_index").as_f64() > 0.85);
    assert!(r.get("arc_metrics").get("peak_to_median_spacing").as_f64() < 1.25);
    assert_valid_timing_patches(r);

    let (_, smooth_score) = run_cli_parsed(
        &dir,
        Some(2),
        r#"{"op":"score","model":"sword_rig.gltf","clip":"SmoothSwing","fps":30,"markers":[{"bone":"hand.R","mesh_tip":"Greatsword"}]}"#,
    );
    let s = &smooth_score.get("result");
    assert!(!s.get("arc_metrics").get("robotic_linear").as_bool());
    assert!(s.get("arc_metrics").get("peak_to_median_spacing").as_f64() > 1.3);
    assert!(s.get("arc_metrics").get("planarity_rms_m").as_f64() < 0.05);
    let chains = s.get("dynamics").get("kinetic_chains").as_arr();
    let arm_r = chains
        .iter()
        .find(|c| c.get("name").as_str() == "arm.R")
        .expect("arm.R chain missing");
    assert_eq!(arm_r.get("pattern").as_str(), "sequential");
    assert!(arm_r.get("total_delay_ms").as_f64() > 50.0);

    // Also verify trails returns matching arc_metrics & dynamics
    let (_, tr) = run_cli_parsed(
        &dir,
        Some(2),
        r#"{"op":"trails","model":"sword_rig.gltf","clip":"RoboticLinear","fps":30,"output":"trails.png","markers":[{"bone":"hand.R","mesh_tip":"Greatsword"}]}"#,
    );
    assert!(
        tr.get("result")
            .get("arc_metrics")
            .get("robotic_linear")
            .as_bool()
    );
    assert!(dir.join("trails.png").exists());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn heavy_weapon_sudden_stop_and_hitstop_exemption() {
    let dir = common::temp_dir(
        std::env::temp_dir().join(format!("ff_dyn_heavy_stop_{}", std::process::id())),
    );
    write_sword_rig(&dir);

    let (_, res_raw) = run_cli_parsed(
        &dir,
        Some(2),
        r#"{"op":"score","model":"sword_rig.gltf","clip":"SuddenStop","fps":30,"mass_preset":"heavy_weapon","markers":[{"bone":"hand.R","mesh_tip":"Greatsword"}]}"#,
    );
    let r = res_raw.get("result");
    assert_eq!(
        r.get("dynamics").get("mass_summary").get("preset").as_str(),
        "heavy_weapon"
    );
    assert!(
        r.get("dynamics")
            .get("mass_summary")
            .get("prop_mass_kg")
            .as_f64()
            > 10.0
    );
    // the measurements stay; no taste verdict or patch is derived from them
    let momentum = r.get("dynamics").get("momentum");
    assert!(
        momentum.get("peak_speed_m_s").as_f64() > 1.5,
        "{momentum:?}"
    );
    assert!(
        momentum.get("follow_through_ratio").as_f64() < 0.65
            || momentum.get("follow_through_ms").as_f64() < 120.0,
        "{momentum:?}"
    );
    assert_eq!(momentum.get("style_hint"), &Val::Null);
    assert_valid_timing_patches(r);
    let spikes_before = r
        .get("dynamics")
        .get("kinematics")
        .get("jerk_spike_count")
        .as_f64();
    assert!(spikes_before >= 1.0, "expected abrupt stop jerk spike");

    // The mass preset changes masses, never the pose kinematics nor, with com_drift unrated
    // unless named, the verdict.
    let (_, res_advisory) = run_cli_parsed(
        &dir,
        Some(2),
        r#"{"op":"score","model":"sword_rig.gltf","clip":"SuddenStop","fps":30,"mass_preset":"heavy_weapon","thresholds":{"jitter_m_s2":{"warn":10000,"fail":20000,"direction":"max"}}}"#,
    );
    let (_, res_unarmed_same) = run_cli_parsed(
        &dir,
        Some(2),
        r#"{"op":"score","model":"sword_rig.gltf","clip":"SuddenStop","fps":30,"mass_preset":"unarmed","thresholds":{"jitter_m_s2":{"warn":10000,"fail":20000,"direction":"max"}}}"#,
    );
    let kin = |r: &Val, k: &str| {
        r.get("result")
            .get("dynamics")
            .get("kinematics")
            .get(k)
            .as_f64()
    };
    for k in [
        "max_local_angular_accel_deg_s2",
        "max_linear_jerk_m_s3",
        "jerk_spike_count",
    ] {
        assert_eq!(kin(&res_advisory, k), kin(&res_unarmed_same, k), "{k}");
    }
    assert_eq!(
        res_advisory.get("result").get("status").as_str(),
        res_unarmed_same.get("result").get("status").as_str()
    );
    assert!(
        res_advisory
            .get("result")
            .get("dynamics")
            .get("mass_summary")
            .get("total_mass_kg")
            .as_f64()
            > res_unarmed_same
                .get("result")
                .get("dynamics")
                .get("mass_summary")
                .get("total_mass_kg")
                .as_f64()
    );

    // Re-run with game-feel hitstops + impact_frames covering frames 14..=20
    let (_, res_exempt) = run_cli_parsed(
        &dir,
        Some(2),
        r#"{"op":"score","model":"sword_rig.gltf","clip":"SuddenStop","fps":30,"mass_preset":"heavy_weapon","impact_frames":[15],"impact_margin_frames":3,"hitstops":[{"t":0.46,"duration_s":0.16}],"markers":[{"bone":"hand.R","mesh_tip":"Greatsword"}]}"#,
    );
    let re = res_exempt.get("result");
    let spikes_after = re
        .get("dynamics")
        .get("kinematics")
        .get("jerk_spike_count")
        .as_f64();
    assert!(
        spikes_after < spikes_before,
        "expected hitstop/impact_frames exemption to reduce jerk spikes: before={spikes_before}, after={spikes_after}"
    );
    assert!(
        re.get("dynamics")
            .get("kinematics")
            .get("exempt_frames_count")
            .as_f64()
            >= 5.0
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn inspect_local_axis_hints_reflect_bone_roll_and_determinism() {
    let dir = common::temp_dir(
        std::env::temp_dir().join(format!("ff_dyn_inspect_roll_{}", std::process::id())),
    );
    write_sword_rig(&dir);

    let (_, compact) = run_cli_parsed(
        &dir,
        Some(1),
        r#"{"op":"inspect","model":"sword_rig.gltf","compact":true}"#,
    );
    let cr = compact.get("result");
    let axes = cr.get("limb_axes");
    // forearm.L (unrolled) points +X along limb, forward +Z => twist +X, flexion -Y
    assert_eq!(axes.get("forearm.L").get("twist").as_str(), "+X");
    assert_eq!(axes.get("forearm.L").get("flexion").as_str(), "-Y");
    // forearm.R points along -X with +90 deg X roll, rotating local -Z onto world +Y => twist -X, flexion -Z!
    assert_eq!(axes.get("forearm.R").get("twist").as_str(), "-X");
    assert_eq!(axes.get("forearm.R").get("flexion").as_str(), "-Z");

    let (_, full) = run_cli_parsed(
        &dir,
        Some(1),
        r#"{"op":"inspect","model":"sword_rig.gltf","compact":false}"#,
    );
    let nodes = full.get("result").get("nodes").as_arr();
    let fr = nodes
        .iter()
        .find(|n| n.get("name").as_str() == "forearm.R")
        .unwrap();
    assert_eq!(fr.get("axis_hints").get("flexion").as_str(), "-Z");

    // Multi-thread vs single-thread byte-for-byte determinism check on score
    let (_, one) = run_cli_parsed(
        &dir,
        Some(1),
        r#"{"op":"score","model":"sword_rig.gltf","clip":"SmoothSwing","fps":30,"mass_preset":"heavy_weapon"}"#,
    );
    let (_, four) = run_cli_parsed(
        &dir,
        Some(4),
        r#"{"op":"score","model":"sword_rig.gltf","clip":"SmoothSwing","fps":30,"mass_preset":"heavy_weapon"}"#,
    );
    assert_eq!(one.get("result"), four.get("result"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn silhouette_fit_2d_soft_anchor_prevents_occluded_limb_drift() {
    if Command::new("ffmpeg").arg("-version").output().is_err() {
        return;
    }
    let dir = common::temp_dir(
        std::env::temp_dir().join(format!("ff_dyn_occ_hybrid_{}", std::process::id())),
    );

    // Build a wide torso + upper_arm + forearm + hand rig.
    // Truth pose bends upper_arm in +X rotation / +Y rotation so forearm & hand cross IN FRONT of the torso!
    let mut b = BinBuilder::new();
    let mut verts = Vec::new();
    let mut joints = Vec::new();
    let mut weights = Vec::new();
    let mut tris = Vec::new();
    let mut add_part = |lo: [f32; 3], hi: [f32; 3], j: u8| {
        let base = verts.len() as u16;
        let (vs, ts) = box_verts_tris(lo, hi);
        for v in vs {
            verts.push(v);
            joints.push([j, 0, 0, 0]);
            weights.push([1.0, 0.0, 0.0, 0.0]);
        }
        for [a, c, d] in ts {
            tris.push(base + a);
            tris.push(base + c);
            tris.push(base + d);
        }
    };
    add_part([-0.45, 0.4, -0.18], [0.45, 1.5, 0.18], 0); // wide torso (pelvis)
    add_part([-0.85, 1.25, -0.07], [-0.45, 1.40, 0.07], 1); // upper_arm.R
    add_part([-1.25, 1.26, -0.06], [-0.85, 1.39, 0.06], 2); // forearm.R -> ends at wrist (-1.25, 1.325, 0)

    let pos_acc = b.acc_f32_vec3(&verts, true);
    let jnt_acc = b.acc_u8_vec4(&joints);
    let wgt_acc = b.acc_f32_vec4(&weights);
    let idx_acc = b.acc_u16_scalar(&tris);
    let t_acc = b.acc_f32_scalar(&[0.0, 0.1]);

    // Truth: upper_arm.R rotated +78 deg around Y (arm crosses across the front +Z of the wide torso)
    // and forearm.R bent +35 deg around Y!
    // Noisy: starts way off (-35 deg away, sticking out to side -X).
    let q_truth_u = rot_y_q(78.0);
    let q_truth_f = rot_y_q(35.0);
    let q_noisy_u = rot_y_q(-10.0);
    let q_noisy_f = rot_y_q(0.0);

    let tu_acc = b.acc_f32_vec4(&[q_truth_u, q_truth_u]);
    let tf_acc = b.acc_f32_vec4(&[q_truth_f, q_truth_f]);
    let nu_acc = b.acc_f32_vec4(&[q_noisy_u, q_noisy_u]);
    let nf_acc = b.acc_f32_vec4(&[q_noisy_f, q_noisy_f]);

    let bin_path = dir.join("occ.bin");
    fs::write(&bin_path, &b.data).unwrap();
    let gltf = format!(
        r#"{{
  "asset": {{"version": "2.0"}},
  "scene": 0,
  "scenes": [{{"nodes": [0, 4]}}],
  "nodes": [
    {{"name": "pelvis", "translation": [0, 1.325, 0], "children": [1]}},
    {{"name": "upper_arm.R", "translation": [-0.45, 0.0, 0.0], "children": [2]}},
    {{"name": "forearm.R", "translation": [-0.40, 0.0, 0.0], "children": [3]}},
    {{"name": "hand.R", "translation": [-0.40, 0.0, 0.0]}},
    {{"name": "MeshNode", "mesh": 0, "skin": 0}}
  ],
  "meshes": [{{"primitives": [{{"attributes": {{"POSITION": {pos_acc}, "JOINTS_0": {jnt_acc}, "WEIGHTS_0": {wgt_acc}}}, "indices": {idx_acc}}}]}}],
  "skins": [{{"joints": [0, 1, 2, 3]}}],
  "animations": [
    {{
      "name": "Truth",
      "samplers": [{{"input": {t_acc}, "output": {tu_acc}}}, {{"input": {t_acc}, "output": {tf_acc}}}],
      "channels": [{{"sampler": 0, "target": {{"node": 1, "path": "rotation"}}}}, {{"sampler": 1, "target": {{"node": 2, "path": "rotation"}}}}]
    }},
    {{
      "name": "Noisy",
      "samplers": [{{"input": {t_acc}, "output": {nu_acc}}}, {{"input": {t_acc}, "output": {nf_acc}}}],
      "channels": [{{"sampler": 0, "target": {{"node": 1, "path": "rotation"}}}}, {{"sampler": 1, "target": {{"node": 2, "path": "rotation"}}}}]
    }}
  ],
  "buffers": [{{"byteLength": {}, "uri": "occ.bin"}}],
  "bufferViews": [{}],
  "accessors": [{}]
}}"#,
        b.data.len(),
        b.views.join(","),
        b.accessors.join(","),
    );
    fs::write(dir.join("occ.gltf"), gltf).unwrap();

    // Generate reference video & cameras directly from FormFrame's own start/compare
    // wait: generate cameras with `start`, then sample Truth joint 3D positions & render Truth video with FormFrame `start`?
    // Even cleaner: render Truth with `compare`? No, `start` renders a single frame PNG triptych of `Truth` clip at size 96!
    // We can encode `triptych_truth.png` directly into a 2-frame MKV via ffmpeg, and get exact cameras from `start`!
    let size = 96usize;
    let (_, _) = run_cli_parsed(
        &dir,
        Some(1),
        &format!(
            r#"{{"op":"start","model":"occ.gltf","clip":"Truth","size":{size},"height_fraction":0.6,"output":"ref_triptych.png","cameras":"cams.json"}}"#
        ),
    );

    let ff = Command::new("ffmpeg")
        .current_dir(&dir)
        .args([
            "-nostdin",
            "-v",
            "error",
            "-y",
            "-loop",
            "1",
            "-i",
            "ref_triptych.png",
            "-t",
            "0.2",
            "-r",
            "10",
            "-c:v",
            "ffv1",
            "ref.mkv",
        ])
        .status()
        .unwrap();
    assert!(ff.success());

    // Sample exact Truth 3D positions of upper_arm.R, forearm.R, hand.R and project to each camera panel!
    let (_, samp) = run_cli_parsed(
        &dir,
        Some(1),
        r#"{"op":"sample","model":"occ.gltf","clip":"Truth","fps":10,"bones":["pelvis","upper_arm.R","forearm.R","hand.R"],"frames":[0,1]}"#,
    );
    let cams_str = fs::read_to_string(dir.join("cams.json")).unwrap();
    let cams = parse_json(&cams_str);
    let panels = cams.get("panels").as_arr();
    let truth_row = &samp.get("result").as_arr()[0];

    let mut views2d_entries = Vec::new();
    for p in panels {
        let pname = p.get("name").as_str();
        let pmat = p.get("P_pixel").as_arr();
        let proj = |pt: [f64; 3]| -> [f64; 2] {
            let dot = |row: usize| -> f64 {
                let r = pmat[row].as_arr();
                r[0].as_f64() * pt[0]
                    + r[1].as_f64() * pt[1]
                    + r[2].as_f64() * pt[2]
                    + r[3].as_f64()
            };
            let w = dot(2);
            [dot(0) / w, dot(1) / w]
        };
        let get3 = |k: &str| -> [f64; 3] {
            let a = truth_row.get(k).as_arr();
            [a[0].as_f64(), a[1].as_f64(), a[2].as_f64()]
        };
        let h_uv = proj(get3("hand.R"));
        let e_uv = proj(get3("forearm.R"));
        let s_uv = proj(get3("upper_arm.R"));
        let p_uv = proj(get3("pelvis"));
        views2d_entries.push(format!(
            r#""{pname}":{{"fps":10,"joints":{{"pelvis":[[{},{},0.95],[{},{},0.95]],"upper_arm.R":[[{},{},0.95],[{},{},0.95]],"forearm.R":[[{},{},0.95],[{},{},0.95]],"hand.R":[[{},{},0.95],[{},{},0.95]]}}}}"#,
            p_uv[0], p_uv[1], p_uv[0], p_uv[1],
            s_uv[0], s_uv[1], s_uv[0], s_uv[1],
            e_uv[0], e_uv[1], e_uv[0], e_uv[1],
            h_uv[0], h_uv[1], h_uv[0], h_uv[1],
        ));
    }
    let views2d_json = format!("{{{}}}", views2d_entries.join(","));
    let mapping_json = r#"{"bones":[{"bone":"pelvis","tip":"upper_arm.R","from":"pelvis","to":"upper_arm.R"},{"bone":"upper_arm.R","tip":"forearm.R","from":"upper_arm.R","to":"forearm.R"},{"bone":"forearm.R","tip":"hand.R","from":"forearm.R","to":"hand.R"}]}"#;

    // 1) Pure silhouette (keypoint_weight: 0.0) vs 2) Hybrid 2D soft anchor (keypoint_weight: 0.65)
    let (_, pure_fit) = run_cli_parsed(
        &dir,
        Some(1),
        &format!(
            r#"{{"op":"silhouette-fit","model":"occ.gltf","source_clip":"Noisy","video":"ref.mkv","cameras":"cams.json","fps":10,"work_size":96,"keyframes":[0],"bones":["upper_arm.R","forearm.R"],"fit_root":false,"max_angle_deg":140,"iterations":3,"views2d":{views2d_json},"mapping":{mapping_json},"keypoint_weight":0.0,"clip":"Pure","output":"pure.glb"}}"#
        ),
    );
    assert_eq!(
        pure_fit.get("result").get("keypoint_anchor_report"),
        &Val::Null
    );

    let (_, hyb_fit) = run_cli_parsed(
        &dir,
        Some(1),
        &format!(
            r#"{{"op":"silhouette-fit","model":"occ.gltf","source_clip":"Noisy","video":"ref.mkv","cameras":"cams.json","fps":10,"work_size":96,"keyframes":[0],"bones":["upper_arm.R","forearm.R"],"fit_root":false,"max_angle_deg":140,"iterations":3,"views2d":{views2d_json},"mapping":{mapping_json},"keypoint_weight":0.65,"keypoint_confidence_min":0.2,"clip":"Hybrid","output":"hybrid.glb"}}"#
        ),
    );
    let hr = hyb_fit.get("result");
    let report = hr.get("keypoint_anchor_report");
    assert_eq!(report.get("views_used").as_f64(), 3.0);
    assert!(report.get("active_joints").as_f64() >= 4.0);
    assert!(
        hr.get("symmetry_report")
            .get("crossovers")
            .as_arr()
            .is_empty(),
        "unexpected crossovers"
    );

    let err_dist = |glb: &str, clip: &str| -> f64 {
        let (_, sp) = run_cli_parsed(
            &dir,
            Some(1),
            &format!(
                r#"{{"op":"sample","model":"{glb}","clip":"{clip}","fps":10,"bones":["hand.R"],"frames":[0]}}"#
            ),
        );
        let got = sp.get("result").as_arr()[0].get("hand.R").as_arr();
        let want = truth_row.get("hand.R").as_arr();
        let dx = got[0].as_f64() - want[0].as_f64();
        let dy = got[1].as_f64() - want[1].as_f64();
        let dz = got[2].as_f64() - want[2].as_f64();
        (dx * dx + dy * dy + dz * dz).sqrt()
    };
    let err_pure = err_dist("pure.glb", "Pure");
    let err_hybrid = err_dist("hybrid.glb", "Hybrid");
    assert!(
        err_hybrid < 0.12 && err_hybrid <= err_pure + 1e-3,
        "expected hybrid soft anchor to keep occluded hand close to truth: pure={err_pure:.4}, hybrid={err_hybrid:.4}"
    );

    // Cameras shifted 14 px, and cameras shrunk to 0.6x about each panel's centre (P_pixel is in
    // panel pixels, so the centre is (w/2, H/2)).
    let half_h = cams.get("H").as_f64() / 2.0;
    let warp = |name: &str, scale: f64, shift: f64| {
        let mut out = cams.clone();
        if let Val::Obj(root) = &mut out
            && let Some(Val::Arr(panels)) = root.get_mut("panels")
        {
            for p in panels {
                let Val::Obj(p) = p else { continue };
                let cx = p["w"].as_f64() / 2.0;
                let Some(Val::Arr(rows)) = p.get_mut("P_pixel") else {
                    continue;
                };
                for (i, c) in [(0, cx), (1, half_h)] {
                    let Val::Arr(row) = &mut rows[i] else {
                        continue;
                    };
                    for k in 0..3 {
                        row[k] = Val::Num(row[k].as_f64() * scale);
                    }
                    let t = row[3].as_f64();
                    row[3] = Val::Num(c + scale * (t - c) + if i == 0 { shift } else { 0.0 });
                }
            }
        }
        fs::write(dir.join(name), val_to_json(&out)).unwrap();
    };
    warp("cams_shifted.json", 1.0, 14.0);
    warp("cams_small.json", 0.6, 0.0);
    let warned = |r: &Val, prefix: &str| {
        r.get("warnings")
            .as_arr()
            .iter()
            .any(|w| w.as_str().starts_with(prefix))
    };

    // silhouette-fit: the Truth pose against its own render clears the IoU bound score warns at;
    // with the cameras 14 px off, the arm alone cannot line up the torso, and the fit says so.
    let fit = |clip: &str, cams: &str, out: &str| {
        let (_, res) = run_cli_parsed(
            &dir,
            Some(1),
            &format!(
                r#"{{"op":"silhouette-fit","model":"occ.gltf","source_clip":"{clip}","video":"ref.mkv","cameras":"{cams}","fps":10,"work_size":96,"keyframes":[0],"bones":["upper_arm.R","forearm.R"],"fit_root":false,"iterations":1,"clip":"{out}","output":"{out}.glb"}}"#
            ),
        );
        res.get("result").clone()
    };
    let truth = fit("Truth", "cams.json", "TruthFit");
    assert!(truth.get("target_reached").as_bool(), "{truth:?}");
    assert!(!warned(&truth, "silhouette-fit:"), "{truth:?}");
    let off = fit("Noisy", "cams_shifted.json", "OffFit");
    assert!(!off.get("target_reached").as_bool(), "{off:?}");
    assert!(
        off.get("mean_iou_after_pct").as_f64() < off.get("iou_target_pct").as_f64(),
        "{off:?}"
    );
    assert!(
        warned(&off, "silhouette-fit: mean silhouette IoU after the fit is"),
        "{off:?}"
    );

    // calibrate-camera: a 14 px shift is found and removed; a 0.6x shrink with max_scale_pct 0
    // cannot be, and each panel left misaligned is named.
    let calibrate = |cams: &str, extra: &str, out: &str| {
        let (_, res) = run_cli_parsed(
            &dir,
            Some(1),
            &format!(
                r#"{{"op":"calibrate-camera","model":"occ.gltf","clip":"Truth","fps":10,"video":"ref.mkv","cameras":"{cams}","output":"{out}"{extra}}}"#
            ),
        );
        res.get("result").clone()
    };
    let fixed = calibrate("cams_shifted.json", "", "cams_fixed.json");
    assert!(fixed.get("target_reached").as_bool(), "{fixed:?}");
    assert!(fixed.get("warnings").as_arr().is_empty(), "{fixed:?}");
    let stuck = calibrate(
        "cams_small.json",
        r#","max_scale_pct":0"#,
        "cams_stuck.json",
    );
    assert!(!stuck.get("target_reached").as_bool(), "{stuck:?}");
    assert!(warned(&stuck, "calibrate-camera panel '"), "{stuck:?}");
    let _ = fs::remove_dir_all(&dir);
}

fn val_to_json(v: &Val) -> String {
    match v {
        Val::Null => "null".into(),
        Val::Bool(b) => b.to_string(),
        Val::Num(n) => format!("{n}"),
        Val::Str(s) => format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"")),
        Val::Arr(xs) => format!(
            "[{}]",
            xs.iter().map(val_to_json).collect::<Vec<_>>().join(",")
        ),
        Val::Obj(map) => format!(
            "{{{}}}",
            map.iter()
                .map(|(k, v)| format!("\"{k}\":{}", val_to_json(v)))
                .collect::<Vec<_>>()
                .join(",")
        ),
    }
}

#[test]
fn reference_free_popping_spans_and_clip_edit_smooth_loop() {
    let dir = common::temp_dir(
        std::env::temp_dir().join(format!("ff_dyn_pop_loop_{}", std::process::id())),
    );
    write_sword_rig(&dir);

    // Pure creative keypose clip (zero reference video):
    // - smooth motion overall
    // - sharp rotational pop at frame 7 on forearm.R (non-hit)
    // - intentional impact snap at frame 18 (exempted by impact_frames)
    let _ = run_cli_parsed(
        &dir,
        Some(1),
        r#"{
          "op": "clip-edit",
          "model": "sword_rig.gltf",
          "clip": "PopTest",
          "output": "pop.glb",
          "frames": 26,
          "fps": 30,
          "keyposes": [
            {"frame": 0, "curve": "ease", "bone_rot_deg": {"upper_arm.R": [0, 0, 0]}},
            {"frame": 14, "curve": "ease_in_out", "bone_rot_deg": {"upper_arm.R": [0, 40, 0]}},
            {"frame": 25, "curve": "settle", "bone_rot_deg": {"upper_arm.R": [0, 45, 0]}}
          ],
          "deltas": [
            {"bone": "forearm.R", "from_frame": 7, "to_frame": 7, "rot_deg": [0, 75, 0]},
            {"bone": "forearm.R", "from_frame": 18, "to_frame": 18, "rot_deg": [0, 85, 0]}
          ]
        }"#,
    );

    // naming a popping detection limit (here its built-in value) asks for the pop patch
    let (_, score1) = run_cli_parsed(
        &dir,
        Some(1),
        r#"{"op":"score","model":"pop.glb","clip":"PopTest","fps":30,"impact_frames":[18],"impact_margin_frames":2,"thresholds":{"popping_min_deg":10}}"#,
    );
    let kin1 = score1.get("result").get("dynamics").get("kinematics");
    let pop_count1 = kin1.get("popping_span_count").as_f64();
    assert!(
        pop_count1 >= 1.0,
        "expected popping_spans >= 1, got {kin1:?}"
    );

    let spans1 = kin1.get("popping_spans").as_arr();
    assert!(
        spans1.iter().any(|s| {
            let pk = s.get("peak_frame").as_f64();
            (6.0..=9.0).contains(&pk)
        }),
        "expected non-hit pop near frame 7, got {spans1:?}"
    );
    assert!(
        spans1.iter().all(|s| {
            let pk = s.get("peak_frame").as_f64();
            !(16.0..=20.0).contains(&pk)
        }),
        "impact frame 18 window should be exempted: {spans1:?}"
    );

    let patches = score1.get("result").get("suggested_patches").as_arr();
    let pop_patch = patches
        .iter()
        .find(|p| {
            matches!(p.get("op"), Val::Str(op) if op == "clip-edit")
                && matches!(p.get("issue"), Val::Str(iss) if iss == "non_hit_angular_pop")
        })
        .expect("expected clip-edit non_hit_angular_pop suggested_patch");
    let patch_obj = pop_patch.get("patch");
    assert!(
        !patch_obj.get("smooth_spans").as_arr().is_empty(),
        "expected smooth_spans in clip-edit patch: {pop_patch:?}"
    );

    // Apply the suggested clip-edit patch directly!
    let mut fix_job = match patch_obj {
        Val::Obj(m) => m.clone(),
        other => panic!("unexpected patch object: {other:?}"),
    };
    fix_job.insert("op".into(), Val::Str("clip-edit".into()));
    fix_job.insert("model".into(), Val::Str("pop.glb".into()));
    fix_job.insert("source_clip".into(), Val::Str("PopTest".into()));
    fix_job.insert("clip".into(), Val::Str("PopFixed".into()));
    fix_job.insert("output".into(), Val::Str("pop_fixed.glb".into()));
    fix_job.insert("fps".into(), Val::Num(30.0));
    let fix_json = val_to_json(&Val::Obj(fix_job));
    let _ = run_cli_parsed(&dir, Some(1), &fix_json);

    let (_, score2) = run_cli_parsed(
        &dir,
        Some(1),
        r#"{"op":"score","model":"pop_fixed.glb","clip":"PopFixed","fps":30,"impact_frames":[18],"impact_margin_frames":2}"#,
    );
    let kin2 = score2.get("result").get("dynamics").get("kinematics");
    let max_alpha1 = kin1.get("max_local_angular_accel_deg_s2").as_f64();
    let max_alpha2 = kin2.get("max_local_angular_accel_deg_s2").as_f64();
    assert!(
        max_alpha2 < max_alpha1 * 0.5,
        "expected smooth_spans patch to cut non-hit angular popping acceleration by >50%: before={max_alpha1:.1}, after={max_alpha2:.1}"
    );
    assert_eq!(
        kin2.get("popping_span_count").as_f64(),
        0.0,
        "expected popping_span_count == 0 after smooth_spans patch, got {kin2:?}"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn contact_detect_com_drift_spans_and_pelvis_shift_loop() {
    let dir = common::temp_dir(
        std::env::temp_dir().join(format!("ff_dyn_drift_loop_{}", std::process::id())),
    );
    write_sword_rig(&dir);

    // Grounded animation where chest/upper body shifts +0.85m in X outside planted feet
    let _ = run_cli_parsed(
        &dir,
        Some(1),
        r#"{
          "op": "clip-edit",
          "model": "sword_rig.gltf",
          "clip": "DriftTest",
          "output": "drift.glb",
          "frames": 25,
          "fps": 30,
          "keyposes": [
            {"frame": 0, "curve": "ease", "root_offset": [0, 0, 0]},
            {"frame": 24, "curve": "ease", "root_offset": [0, 0, 0]}
          ],
          "deltas": [
            {"bone": "chest", "from_frame": 6, "to_frame": 18, "trans": [0.85, 0, 0], "ease_in_f": 4, "ease_out_f": 4}
          ]
        }"#,
    );

    // naming the drift detection limit (here its built-in value) asks for the drift patch
    let (_, score1) = run_cli_parsed(
        &dir,
        Some(1),
        r#"{
          "op": "score",
          "model": "drift.glb",
          "clip": "DriftTest",
          "fps": 30,
          "contacts": {"foot.L": [[0, 24]], "foot.R": [[0, 24]]},
          "thresholds": {"drift_height_ratio": 0.1}
        }"#,
    );
    let com1 = score1.get("result").get("dynamics").get("com_support");
    assert_eq!(com1.get("contact_source").as_str(), "contact_detect");
    assert!(
        com1.get("drift_span_count").as_f64() >= 1.0,
        "expected drift_span_count >= 1, got {com1:?}"
    );
    let span0 = &com1.get("drift_spans").as_arr()[0];
    assert_eq!(span0.get("balance_bone").as_str(), "chest");
    let rec_trans = span0.get("recommended_trans").as_arr();
    assert!(
        rec_trans[0].as_f64() < -0.2,
        "expected negative X chest counter-shift recommendation, got {rec_trans:?}"
    );

    let patches = score1.get("result").get("suggested_patches").as_arr();
    let drift_patch = patches
        .iter()
        .find(|p| {
            matches!(p.get("op"), Val::Str(op) if op == "clip-edit")
                && matches!(p.get("issue"), Val::Str(iss) if iss == "com_support_drift")
        })
        .expect("expected clip-edit com_support_drift suggested_patch");

    let mut fix_job = match drift_patch.get("patch") {
        Val::Obj(m) => m.clone(),
        other => panic!("unexpected patch object: {other:?}"),
    };
    fix_job.insert("op".into(), Val::Str("clip-edit".into()));
    fix_job.insert("model".into(), Val::Str("drift.glb".into()));
    fix_job.insert("source_clip".into(), Val::Str("DriftTest".into()));
    fix_job.insert("clip".into(), Val::Str("DriftFixed".into()));
    fix_job.insert("output".into(), Val::Str("drift_fixed.glb".into()));
    fix_job.insert("fps".into(), Val::Num(30.0));
    let _ = run_cli_parsed(&dir, Some(1), &val_to_json(&Val::Obj(fix_job)));

    let (_, score2) = run_cli_parsed(
        &dir,
        Some(1),
        r#"{
          "op": "score",
          "model": "drift_fixed.glb",
          "clip": "DriftFixed",
          "fps": 30,
          "contacts": {"foot.L": [[0, 24]], "foot.R": [[0, 24]]}
        }"#,
    );
    let com2 = score2.get("result").get("dynamics").get("com_support");
    let max1 = span0.get("max_margin_m").as_f64();
    let max2 = if com2.get("drift_span_count").as_f64() == 0.0 {
        0.0
    } else {
        com2.get("drift_spans").as_arr()[0]
            .get("max_margin_m")
            .as_f64()
    };
    assert!(
        max2 < max1 * 0.5,
        "expected pelvis counter-shift patch to cut CoM support drift: before={max1:.3}m, after={max2:.3}m"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn triangulate_flags_rays_that_miss_each_other_past_error_px() {
    let dir = common::temp_dir(
        std::env::temp_dir().join(format!("ff_dyn_tri_rms_{}", std::process::id())),
    );
    // Front and side orthographic cameras, 40 px per unit, both seeing one point move.
    let cams = r#"{"H":96,"panels":[
        {"name":"front","x0":0,"w":96,"P_pixel":[[40,0,0,48],[0,-40,0,88],[0,0,0,1]]},
        {"name":"side","x0":96,"w":96,"P_pixel":[[0,0,40,48],[0,-40,0,88],[0,0,0,1]]}]}"#;
    let triangulate = |side_v_offset: f64| {
        let (mut front, mut side) = (vec![], vec![]);
        for f in 0..6 {
            let (x, y, z) = (0.1 * f as f64, 1.0 + 0.05 * f as f64, -0.2 * f as f64);
            front.push(format!("[{},{}]", 48.0 + 40.0 * x, 88.0 - 40.0 * y));
            side.push(format!(
                "[{},{}]",
                48.0 + 40.0 * z,
                88.0 - 40.0 * y + side_v_offset
            ));
        }
        let (_, res) = run_cli_parsed(
            &dir,
            Some(1),
            &format!(
                r#"{{"op":"triangulate","cameras":{cams},"smooth":false,"views":{{"front":{{"joints":{{"p":[{}]}},"fps":30}},"side":{{"joints":{{"p":[{}]}},"fps":30}}}}}}"#,
                front.join(","),
                side.join(",")
            ),
        );
        res.get("result").clone()
    };
    let prefix = "triangulate reprojection rms: missed its target by";
    let warned = |r: &Val| {
        r.get("warnings")
            .as_arr()
            .iter()
            .any(|w| w.as_str().starts_with(prefix))
    };
    // exact projections: the rays meet, so the rms is ~0 px
    let exact = triangulate(0.0);
    assert!(exact.get("target_reached").as_bool(), "{exact:?}");
    assert!(
        exact.get("reprojection_rms_px").as_f64() < 1e-6,
        "{exact:?}"
    );
    assert!(!warned(&exact), "{exact:?}");
    // the side view's joint 20 px low: two views cannot outvote each other, so the point sits
    // between them, 10 px off in each, past the default error_px of 4
    let off = triangulate(20.0);
    assert!(!off.get("target_reached").as_bool(), "{off:?}");
    assert!(
        (off.get("reprojection_rms_px").as_f64() - 10.0).abs() < 1e-6,
        "{off:?}"
    );
    assert!(warned(&off), "{off:?}");
    let _ = fs::remove_dir_all(&dir);
}
