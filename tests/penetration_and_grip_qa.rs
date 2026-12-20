mod common;
use common::json::parse_result;
use common::json::result_slice;
use common::{
    TempDir, bin, esc_path,
    glb::{build_glb, closed_box_data, mat4_trans, push_f32, push_u16},
    json::Val,
    run_json,
};

use std::{fs, path::Path, process::Command, time::Instant};

/// Gate failure entry for `metric`, if any (`failures` is absent on PASS).
fn failure<'a>(g: &'a Val, metric: &str) -> Option<&'a Val> {
    match g.get("failures") {
        Val::Arr(items) => items.iter().find(|f| f.get("metric").as_str() == metric),
        _ => None,
    }
}

fn vec3(v: &Val) -> [f64; 3] {
    let a = v.as_arr();
    [a[0].as_f64(), a[1].as_f64(), a[2].as_f64()]
}

/// Score requests here judge mesh penetration only: the thresholds table merges into the built-in
/// one key by key, and null leaves a metric unrated.
const ONLY_PEN: &str = r#""thresholds":{"jitter_m_s2":null,"foot_slide_cm":null,"bone_length_change_pct":null,"joint_limit_excess_deg":null,"floor_penetration_cm":null,"apparel_penetration_cm":null,"grip_failed_frames":null,"fall":null,"popping":null,"floating":null,"com_drift":null}"#;

#[test]
fn scenario_a_hand_box_partial_dip_then_complete_containment() {
    let tmp = TempDir::new("scen_a");
    let glb = tmp.path().join("hand_box.glb");

    let mut bin = Vec::new();
    // Skinned RightHand box [x:-0.05..0.05, y:1.05..1.13, z:-0.05..0.05] (bottom at y=1.05 at rest!)
    let (hp, hn, hi, h_min, h_max) = closed_box_data([-0.05, 1.05, -0.05], [0.05, 1.13, 0.05]);
    let mut hj = Vec::new();
    let mut hw = Vec::new();
    for _ in 0..8 {
        hj.extend_from_slice(&[0u16, 0, 0, 0]);
        hw.extend_from_slice(&[1.0f32, 0.0, 0.0, 0.0]);
    }
    let hp_bv = push_f32(&mut bin, &hp);
    let hn_bv = push_f32(&mut bin, &hn);
    let hi_bv = push_u16(&mut bin, &hi);
    let hj_bv = push_u16(&mut bin, &hj);
    let hw_bv = push_f32(&mut bin, &hw);
    let ibm_bv = push_f32(&mut bin, &mat4_trans([0.0, -1.09, 0.0]));

    // Rigid PropBox [x:-0.25..0.25, y:0.0..1.00, z:-0.25..0.25] (top face at y=1.00)
    let (bp, bn, bi, b_min, b_max) = closed_box_data([-0.25, 0.0, -0.25], [0.25, 1.00, 0.25]);
    let bp_bv = push_f32(&mut bin, &bp);
    let bn_bv = push_f32(&mut bin, &bn);
    let bi_bv = push_u16(&mut bin, &bi);

    // 31 frames (0..=30 @ 32fps; exact IEEE-754 floats): frames 15..=20 hand dips -0.08m (3.0cm below y=1.00,
    // surfaces cross); frames 21..=25 it sinks -0.20m so the whole hand [y 0.85..0.93] is buried inside the
    // crate with ZERO triangle crossings (centred on x=z=0, i.e. on the crate's face diagonals).
    let times: Vec<f32> = (0..=30).map(|f| f as f32 / 32.0).collect();
    let mut hand_t = Vec::with_capacity(31 * 3);
    for f in 0..=30 {
        let dip = match f {
            15..=20 => -0.08,
            21..=25 => -0.20,
            _ => 0.0,
        };
        hand_t.extend_from_slice(&[0.0, 1.09 + dip, 0.0]);
    }
    let t_bv = push_f32(&mut bin, &times);
    let ht_bv = push_f32(&mut bin, &hand_t);

    let bvs = [
        hp_bv, hn_bv, hi_bv, hj_bv, hw_bv, ibm_bv, bp_bv, bn_bv, bi_bv, t_bv, ht_bv,
    ];
    let bv_json: Vec<String> = bvs
        .iter()
        .map(|&(o, l)| format!(r#"{{"buffer":0,"byteOffset":{o},"byteLength":{l}}}"#))
        .collect();

    let doc = format!(
        r#"{{
  "asset":{{"version":"2.0"}},
  "scene":0,
  "scenes":[{{"nodes":[0,1,2]}}],
  "nodes":[
    {{"name":"mixamorig:RightHand","translation":[0,1.09,0]}},
    {{"name":"RightHandMesh","mesh":0,"skin":0}},
    {{"name":"PropBox","mesh":1}}
  ],
  "skins":[{{"joints":[0],"inverseBindMatrices":5}}],
  "buffers":[{{"byteLength":{}}}],
  "bufferViews":[{}],
  "accessors":[
    {{"bufferView":0,"componentType":5126,"count":8,"type":"VEC3","min":[{},{},{}],"max":[{},{},{}]}},
    {{"bufferView":1,"componentType":5126,"count":8,"type":"VEC3"}},
    {{"bufferView":2,"componentType":5123,"count":36,"type":"SCALAR"}},
    {{"bufferView":3,"componentType":5123,"count":8,"type":"VEC4"}},
    {{"bufferView":4,"componentType":5126,"count":8,"type":"VEC4"}},
    {{"bufferView":5,"componentType":5126,"count":1,"type":"MAT4"}},
    {{"bufferView":6,"componentType":5126,"count":8,"type":"VEC3","min":[{},{},{}],"max":[{},{},{}]}},
    {{"bufferView":7,"componentType":5126,"count":8,"type":"VEC3"}},
    {{"bufferView":8,"componentType":5123,"count":36,"type":"SCALAR"}},
    {{"bufferView":9,"componentType":5126,"count":31,"type":"SCALAR","min":[0],"max":[0.9375]}},
    {{"bufferView":10,"componentType":5126,"count":31,"type":"VEC3"}}
  ],
  "meshes":[
    {{"primitives":[{{"attributes":{{"POSITION":0,"NORMAL":1,"JOINTS_0":3,"WEIGHTS_0":4}},"indices":2}}]}},
    {{"primitives":[{{"attributes":{{"POSITION":6,"NORMAL":7}},"indices":8}}]}}
  ],
  "animations":[{{"name":"dip","samplers":[{{"input":9,"output":10,"interpolation":"STEP"}}],"channels":[{{"sampler":0,"target":{{"node":0,"path":"translation"}}}}]}}]
}}"#,
        bin.len(),
        bv_json.join(","),
        h_min[0],
        h_min[1],
        h_min[2],
        h_max[0],
        h_max[1],
        h_max[2],
        b_min[0],
        b_min[1],
        b_min[2],
        b_max[0],
        b_max[1],
        b_max[2],
    );
    fs::write(&glb, build_glb(&doc, &bin)).unwrap();

    let gate_str = run_json(&format!(
        r#"{{"op":"score","model":"{}","clip":"dip","fps":32,"output_mode":"gate",{ONLY_PEN}}}"#,
        esc_path(&glb)
    ));
    let gate_slice = result_slice(&gate_str);
    assert!(
        gate_slice.len() <= 1800,
        "gate exceeded budget: {gate_slice}"
    );
    let g = parse_result(&gate_str);
    assert_eq!(
        g.get("status").as_str(),
        "FAIL",
        "scenario A gate: {gate_str}"
    );
    let pen = g
        .get("failures")
        .as_arr()
        .iter()
        .find(|f| f.get("metric").as_str() == "mesh_penetration_cm")
        .expect("missing mesh_penetration_cm in gate failures");
    let pair = pen.get("pair").as_str();
    assert!(
        pair.contains("RightHandMesh") && pair.contains("PropBox"),
        "unexpected pair {pair}"
    );
    // No gap at 21-25: containment frames are caught by the 3-axis parity point-in-mesh vote.
    assert_eq!(pen.get("frames").as_str(), "15-25");
    // Buried peak: hand bottom (y 0.85) is 15 cm from the nearest exterior wall (crate top y 1.00).
    let depth = pen.get("max_val").as_f64();
    assert!(
        (depth - 15.0).abs() <= 0.25,
        "expected ~15.0 cm escape depth, got {depth} cm"
    );
    assert!((21..=25).contains(&(pen.get("peak_frame").as_f64() as usize)));
    let fix = pen.get("fix");
    assert_eq!(fix.get("move").as_str(), "RightHandMesh", "{gate_str}");
    let esc = vec3(fix.get("escape_vector_cm"));
    assert!(
        (esc[1] - 15.0).abs() <= 0.25 && esc[0].abs() < 0.2 && esc[2].abs() < 0.2,
        "escape {esc:?}"
    );

    // Partial-dip-only window still reports the 3.0 cm surface-crossing depth.
    let adv_str = run_json(&format!(
        r#"{{"op":"score","model":"{}","clip":"dip","fps":32,"mesh_penetration":{{"exclude_pairs":[{{"pair":["RightHandMesh","PropBox"],"frames":[21,25]}}]}},{ONLY_PEN}}}"#,
        esc_path(&glb)
    ));
    let adv = parse_result(&adv_str);
    let p = &adv.get("mesh_penetrations").as_arr()[0];
    assert_eq!(p.get("frame_ranges").as_str(), "15-20");
    assert!(
        (p.get("max_depth_cm").as_f64() - 3.0).abs() <= 0.25,
        "{adv_str}"
    );
}

#[test]
fn scenario_b_bottle_neck_through_open_shell_mask_4cm() {
    let tmp = TempDir::new("scen_b");
    let glb = tmp.path().join("bottle_mask.glb");

    let mut bin = Vec::new();
    // OPEN single-layer skinned Mask shell (no back face, not watertight): front face at z = +0.12
    let (mp, mn, mi, m_min, m_max) = closed_box_data([-0.11, 1.53, -0.11], [0.11, 1.77, 0.12]);
    let mi = mi[6..].to_vec(); // drop the -Z (back) face -> 10 tris, open shell
    let mut mj = Vec::new();
    let mut mw = Vec::new();
    for _ in 0..8 {
        mj.extend_from_slice(&[0u16, 0, 0, 0]);
        mw.extend_from_slice(&[1.0f32, 0.0, 0.0, 0.0]);
    }
    let mp_bv = push_f32(&mut bin, &mp);
    let mn_bv = push_f32(&mut bin, &mn);
    let mi_bv = push_u16(&mut bin, &mi);
    let mj_bv = push_u16(&mut bin, &mj);
    let mw_bv = push_f32(&mut bin, &mw);
    let ibm_bv = push_f32(&mut bin, &mat4_trans([0.0, -1.65, 0.0]));

    // Narrow BottleNeck prop mesh (3x3x18cm stick) hovering in front of face at z = +0.16..0.34,
    // then in frames 8..=14 translates -0.08m in Z so front tip goes to z = +0.08 (4.0 cm inside Mask front z=+0.12!)
    let (np, nn, ni, n_min, n_max) = closed_box_data([-0.02, -0.02, 0.0], [0.02, 0.02, 0.18]);
    let np_bv = push_f32(&mut bin, &np);
    let nn_bv = push_f32(&mut bin, &nn);
    let ni_bv = push_u16(&mut bin, &ni);

    let times: Vec<f32> = (0..=20).map(|f| f as f32 / 32.0).collect();
    let mut bottle_t = Vec::with_capacity(21 * 3);
    for f in 0..=20 {
        let z = if (8..=14).contains(&f) { 0.08 } else { 0.16 };
        bottle_t.extend_from_slice(&[0.0, 1.65, z]);
    }
    let t_bv = push_f32(&mut bin, &times);
    let bt_bv = push_f32(&mut bin, &bottle_t);

    let bvs = [
        mp_bv, mn_bv, mi_bv, mj_bv, mw_bv, ibm_bv, np_bv, nn_bv, ni_bv, t_bv, bt_bv,
    ];
    let bv_json: Vec<String> = bvs
        .iter()
        .map(|&(o, l)| format!(r#"{{"buffer":0,"byteOffset":{o},"byteLength":{l}}}"#))
        .collect();
    let doc = format!(
        r#"{{
  "asset":{{"version":"2.0"}},
  "scene":0,
  "scenes":[{{"nodes":[0,1,2]}}],
  "nodes":[
    {{"name":"mixamorig:Head","translation":[0,1.65,0]}},
    {{"name":"MaskMesh","mesh":0,"skin":0}},
    {{"name":"BottleNeckProp","mesh":1,"translation":[0,1.65,0.16]}}
  ],
  "skins":[{{"joints":[0],"inverseBindMatrices":5}}],
  "buffers":[{{"byteLength":{}}}],
  "bufferViews":[{}],
  "accessors":[
    {{"bufferView":0,"componentType":5126,"count":8,"type":"VEC3","min":[{},{},{}],"max":[{},{},{}]}},
    {{"bufferView":1,"componentType":5126,"count":8,"type":"VEC3"}},
    {{"bufferView":2,"componentType":5123,"count":30,"type":"SCALAR"}},
    {{"bufferView":3,"componentType":5123,"count":8,"type":"VEC4"}},
    {{"bufferView":4,"componentType":5126,"count":8,"type":"VEC4"}},
    {{"bufferView":5,"componentType":5126,"count":1,"type":"MAT4"}},
    {{"bufferView":6,"componentType":5126,"count":8,"type":"VEC3","min":[{},{},{}],"max":[{},{},{}]}},
    {{"bufferView":7,"componentType":5126,"count":8,"type":"VEC3"}},
    {{"bufferView":8,"componentType":5123,"count":36,"type":"SCALAR"}},
    {{"bufferView":9,"componentType":5126,"count":21,"type":"SCALAR","min":[0],"max":[0.625]}},
    {{"bufferView":10,"componentType":5126,"count":21,"type":"VEC3"}}
  ],
  "meshes":[
    {{"primitives":[{{"attributes":{{"POSITION":0,"NORMAL":1,"JOINTS_0":3,"WEIGHTS_0":4}},"indices":2}}]}},
    {{"primitives":[{{"attributes":{{"POSITION":6,"NORMAL":7}},"indices":8}}]}}
  ],
  "animations":[{{"name":"drink","samplers":[{{"input":9,"output":10,"interpolation":"STEP"}}],"channels":[{{"sampler":0,"target":{{"node":2,"path":"translation"}}}}]}}]
}}"#,
        bin.len(),
        bv_json.join(","),
        m_min[0],
        m_min[1],
        m_min[2],
        m_max[0],
        m_max[1],
        m_max[2],
        n_min[0],
        n_min[1],
        n_min[2],
        n_max[0],
        n_max[1],
        n_max[2],
    );
    fs::write(&glb, build_glb(&doc, &bin)).unwrap();

    let adv_str = run_json(&format!(
        r#"{{"op":"score","model":"{}","clip":"drink","fps":32,"mesh_penetration":true,"config":{{"floor_y":0.0}}}}"#,
        esc_path(&glb)
    ));
    let adv = parse_result(&adv_str);
    assert_eq!(adv.get("status").as_str(), "fail");
    let pens = adv.get("mesh_penetrations").as_arr();
    assert!(
        !pens.is_empty(),
        "expected bottle neck penetration: {adv_str}"
    );
    let p = &pens[0];
    assert_eq!(p.get("frame_ranges").as_str(), "8-14");
    assert!(
        p.get("pair").as_str().contains("MaskMesh")
            && p.get("pair").as_str().contains("BottleNeckProp")
    );
    assert!(
        (p.get("max_depth_cm").as_f64() - 4.0).abs() <= 0.3,
        "expected ~4.0 cm depth, got {:?}",
        p
    );
    // Non-destructive hint on the pair row: push the bottle back out along the mask's front normal (+Z).
    assert_eq!(p.get("move").as_str(), "BottleNeckProp");
    let esc = vec3(p.get("escape_vector_cm"));
    assert!(
        (esc[2] - 4.0).abs() <= 0.3 && esc[0].abs() < 0.2 && esc[1].abs() < 0.2,
        "escape {esc:?}"
    );

    let gate_str = run_json(&format!(
        r#"{{"op":"score","model":"{}","clip":"drink","fps":32,"output_mode":"gate","config":{{"floor_y":0.0}}}}"#,
        esc_path(&glb)
    ));
    assert_eq!(parse_result(&gate_str).get("status").as_str(), "FAIL");
}

/// Skinned closed `ArmorSkin` torso box + rigid `SwordProp` blade that stabs 5.0 cm into its front
/// face (z = +0.10) during frames 8..=14 of a 21-frame @32fps STEP clip named "stab".
fn armor_sword_glb(path: &Path) {
    let mut bin = Vec::new();
    let (ap, an, ai, a_min, a_max) = closed_box_data([-0.16, 1.00, -0.10], [0.16, 1.50, 0.10]);
    let mut aj = Vec::new();
    let mut aw = Vec::new();
    for _ in 0..8 {
        aj.extend_from_slice(&[0u16, 0, 0, 0]);
        aw.extend_from_slice(&[1.0f32, 0.0, 0.0, 0.0]);
    }
    let ap_bv = push_f32(&mut bin, &ap);
    let an_bv = push_f32(&mut bin, &an);
    let ai_bv = push_u16(&mut bin, &ai);
    let aj_bv = push_u16(&mut bin, &aj);
    let aw_bv = push_f32(&mut bin, &aw);
    let ibm_bv = push_f32(&mut bin, &mat4_trans([0.0, -1.25, 0.0]));
    // 2x2x60 cm blade along +Z from its node origin; tip sits at z = 0.15 (5 cm in front of the armor).
    let (sp, sn, si, s_min, s_max) = closed_box_data([-0.01, -0.01, 0.0], [0.01, 0.01, 0.60]);
    let sp_bv = push_f32(&mut bin, &sp);
    let sn_bv = push_f32(&mut bin, &sn);
    let si_bv = push_u16(&mut bin, &si);
    let times: Vec<f32> = (0..=20).map(|f| f as f32 / 32.0).collect();
    let mut sword_t = Vec::with_capacity(21 * 3);
    for f in 0..=20 {
        let z = if (8..=14).contains(&f) { 0.05 } else { 0.15 };
        sword_t.extend_from_slice(&[0.0, 1.25, z]);
    }
    let t_bv = push_f32(&mut bin, &times);
    let st_bv = push_f32(&mut bin, &sword_t);
    let bvs = [
        ap_bv, an_bv, ai_bv, aj_bv, aw_bv, ibm_bv, sp_bv, sn_bv, si_bv, t_bv, st_bv,
    ];
    let bv_json: Vec<String> = bvs
        .iter()
        .map(|&(o, l)| format!(r#"{{"buffer":0,"byteOffset":{o},"byteLength":{l}}}"#))
        .collect();
    let doc = format!(
        r#"{{
  "asset":{{"version":"2.0"}},
  "scene":0,
  "scenes":[{{"nodes":[0,1,2]}}],
  "nodes":[
    {{"name":"mixamorig:Hips","translation":[0,1.25,0]}},
    {{"name":"ArmorSkin","mesh":0,"skin":0}},
    {{"name":"SwordProp","mesh":1,"translation":[0,1.25,0.15]}}
  ],
  "skins":[{{"joints":[0],"inverseBindMatrices":5}}],
  "buffers":[{{"byteLength":{}}}],
  "bufferViews":[{}],
  "accessors":[
    {{"bufferView":0,"componentType":5126,"count":8,"type":"VEC3","min":[{},{},{}],"max":[{},{},{}]}},
    {{"bufferView":1,"componentType":5126,"count":8,"type":"VEC3"}},
    {{"bufferView":2,"componentType":5123,"count":36,"type":"SCALAR"}},
    {{"bufferView":3,"componentType":5123,"count":8,"type":"VEC4"}},
    {{"bufferView":4,"componentType":5126,"count":8,"type":"VEC4"}},
    {{"bufferView":5,"componentType":5126,"count":1,"type":"MAT4"}},
    {{"bufferView":6,"componentType":5126,"count":8,"type":"VEC3","min":[{},{},{}],"max":[{},{},{}]}},
    {{"bufferView":7,"componentType":5126,"count":8,"type":"VEC3"}},
    {{"bufferView":8,"componentType":5123,"count":36,"type":"SCALAR"}},
    {{"bufferView":9,"componentType":5126,"count":21,"type":"SCALAR","min":[0],"max":[0.625]}},
    {{"bufferView":10,"componentType":5126,"count":21,"type":"VEC3"}}
  ],
  "meshes":[
    {{"primitives":[{{"attributes":{{"POSITION":0,"NORMAL":1,"JOINTS_0":3,"WEIGHTS_0":4}},"indices":2}}]}},
    {{"primitives":[{{"attributes":{{"POSITION":6,"NORMAL":7}},"indices":8}}]}}
  ],
  "animations":[{{"name":"stab","samplers":[{{"input":9,"output":10,"interpolation":"STEP"}}],"channels":[{{"sampler":0,"target":{{"node":2,"path":"translation"}}}}]}}]
}}"#,
        bin.len(),
        bv_json.join(","),
        a_min[0],
        a_min[1],
        a_min[2],
        a_max[0],
        a_max[1],
        a_max[2],
        s_min[0],
        s_min[1],
        s_min[2],
        s_max[0],
        s_max[1],
        s_max[2],
    );
    fs::write(path, build_glb(&doc, &bin)).unwrap();
}

#[test]
fn scenario_c_bind_pose_cloth_exemption_and_single_mesh_self_penetration() {
    let tmp = TempDir::new("scen_c");

    // Part C1: Bind-pose tightly fitted shirt (same actor skinned shirt intersecting body 0.5cm already at bind pose) -> 0 false alarms
    let cloth_glb = tmp.path().join("cloth_fit.glb");
    {
        let mut bin = Vec::new();
        let (bp, bn, bi, b_min, b_max) = closed_box_data([-0.15, 0.80, -0.10], [0.15, 1.40, 0.10]);
        // Shirt overlaps body walls by 0.5cm at rest pose ([-0.145..0.155])
        let (sp, sn, si, s_min, s_max) =
            closed_box_data([-0.145, 0.82, -0.105], [0.155, 1.38, 0.105]);
        let mut j8 = Vec::new();
        let mut w8 = Vec::new();
        for _ in 0..8 {
            j8.extend_from_slice(&[0u16, 0, 0, 0]);
            w8.extend_from_slice(&[1.0f32, 0.0, 0.0, 0.0]);
        }
        let bp_bv = push_f32(&mut bin, &bp);
        let bn_bv = push_f32(&mut bin, &bn);
        let bi_bv = push_u16(&mut bin, &bi);
        let sp_bv = push_f32(&mut bin, &sp);
        let sn_bv = push_f32(&mut bin, &sn);
        let si_bv = push_u16(&mut bin, &si);
        let j_bv = push_u16(&mut bin, &j8);
        let w_bv = push_f32(&mut bin, &w8);
        let ibm_bv = push_f32(&mut bin, &mat4_trans([0.0, -0.95, 0.0]));
        let times: Vec<f32> = (0..=15).map(|f| f as f32 / 30.0).collect();
        let mut hips_t = Vec::with_capacity(16 * 3);
        for f in 0..=15 {
            let s = (std::f32::consts::PI * (f as f32 / 15.0)).sin();
            hips_t.extend_from_slice(&[0.0, 0.95 + 0.03 * s * s, 0.0]);
        }
        let t_bv = push_f32(&mut bin, &times);
        let ht_bv = push_f32(&mut bin, &hips_t);
        let bvs = [
            bp_bv, bn_bv, bi_bv, sp_bv, sn_bv, si_bv, j_bv, w_bv, ibm_bv, t_bv, ht_bv,
        ];
        let bv_json: Vec<String> = bvs
            .iter()
            .map(|&(o, l)| format!(r#"{{"buffer":0,"byteOffset":{o},"byteLength":{l}}}"#))
            .collect();
        let doc = format!(
            r#"{{
  "asset":{{"version":"2.0"}},
  "scene":0,
  "scenes":[{{"nodes":[0,1,2]}}],
  "nodes":[
    {{"name":"mixamorig:Hips","translation":[0,0.95,0]}},
    {{"name":"BodySkin","mesh":0,"skin":0}},
    {{"name":"ShirtSkin","mesh":1,"skin":0}}
  ],
  "skins":[{{"joints":[0],"inverseBindMatrices":8}}],
  "buffers":[{{"byteLength":{}}}],
  "bufferViews":[{}],
  "accessors":[
    {{"bufferView":0,"componentType":5126,"count":8,"type":"VEC3","min":[{},{},{}],"max":[{},{},{}]}},
    {{"bufferView":1,"componentType":5126,"count":8,"type":"VEC3"}},
    {{"bufferView":2,"componentType":5123,"count":36,"type":"SCALAR"}},
    {{"bufferView":3,"componentType":5126,"count":8,"type":"VEC3","min":[{},{},{}],"max":[{},{},{}]}},
    {{"bufferView":4,"componentType":5126,"count":8,"type":"VEC3"}},
    {{"bufferView":5,"componentType":5123,"count":36,"type":"SCALAR"}},
    {{"bufferView":6,"componentType":5123,"count":8,"type":"VEC4"}},
    {{"bufferView":7,"componentType":5126,"count":8,"type":"VEC4"}},
    {{"bufferView":8,"componentType":5126,"count":1,"type":"MAT4"}},
    {{"bufferView":9,"componentType":5126,"count":16,"type":"SCALAR","min":[0],"max":[0.5]}},
    {{"bufferView":10,"componentType":5126,"count":16,"type":"VEC3"}}
  ],
  "meshes":[
    {{"primitives":[{{"attributes":{{"POSITION":0,"NORMAL":1,"JOINTS_0":6,"WEIGHTS_0":7}},"indices":2}}]}},
    {{"primitives":[{{"attributes":{{"POSITION":3,"NORMAL":4,"JOINTS_0":6,"WEIGHTS_0":7}},"indices":5}}]}}
  ],
  "animations":[{{"name":"idle","samplers":[{{"input":9,"output":10}}],"channels":[{{"sampler":0,"target":{{"node":0,"path":"translation"}}}}]}}]
}}"#,
            bin.len(),
            bv_json.join(","),
            b_min[0],
            b_min[1],
            b_min[2],
            b_max[0],
            b_max[1],
            b_max[2],
            s_min[0],
            s_min[1],
            s_min[2],
            s_max[0],
            s_max[1],
            s_max[2],
        );
        fs::write(&cloth_glb, build_glb(&doc, &bin)).unwrap();
    }

    let cloth_gate = run_json(&format!(
        r#"{{"op":"score","model":"{}","clip":"idle","fps":30,"config":{{"floor_y":0.0}},"output_mode":"gate"}}"#,
        esc_path(&cloth_glb)
    ));
    assert_eq!(
        parse_result(&cloth_gate).get("status").as_str(),
        "PASS",
        "tight shirt false alarm: {cloth_gate}"
    );

    // Part C2: Single unified mesh character whose RightHand part swings through Torso during frames 10..=18
    let self_glb = tmp.path().join("unified_self.glb");
    {
        let mut bin = Vec::new();
        // Single mesh containing Torso box (weighted to joint 0=Spine2) + RightHand box (weighted to joint 3=RightHand)
        let (tp, tn, ti, t_min, t_max) = closed_box_data([-0.16, 1.00, -0.10], [0.16, 1.55, 0.10]);
        let (hp, hn, hi, h_min, h_max) = closed_box_data([-0.30, 1.24, 0.14], [-0.18, 1.36, 0.24]);

        let mut all_p = tp;
        all_p.extend_from_slice(&hp);
        let mut all_n = tn;
        all_n.extend_from_slice(&hn);
        let mut all_i = ti;
        all_i.extend(hi.iter().map(|&idx| idx + 8));
        let mut all_j = Vec::with_capacity(16 * 4);
        let mut all_w = Vec::with_capacity(16 * 4);
        for v in 0..16 {
            let ji = if v < 8 { 0u16 } else { 3u16 };
            all_j.extend_from_slice(&[ji, 0, 0, 0]);
            all_w.extend_from_slice(&[1.0f32, 0.0, 0.0, 0.0]);
        }

        let p_bv = push_f32(&mut bin, &all_p);
        let n_bv = push_f32(&mut bin, &all_n);
        let i_bv = push_u16(&mut bin, &all_i);
        let j_bv = push_u16(&mut bin, &all_j);
        let w_bv = push_f32(&mut bin, &all_w);
        let mut ibms = Vec::new();
        ibms.extend_from_slice(&mat4_trans([0.0, -1.25, 0.0])); // 0 Spine2
        ibms.extend_from_slice(&mat4_trans([0.20, -1.30, 0.0])); // 1 RightArm
        ibms.extend_from_slice(&mat4_trans([0.24, -1.30, -0.10])); // 2 RightForeArm
        ibms.extend_from_slice(&mat4_trans([0.24, -1.30, -0.19])); // 3 RightHand
        let ibm_bv = push_f32(&mut bin, &ibms);

        let times: Vec<f32> = (0..=25).map(|f| f as f32 / 32.0).collect();
        // Rotate RightForeArm around Y by -75 deg so RightHand (at local +0.09Z -> swings inward into -X, -Z) plunges inside Torso!
        let mut arm_r = Vec::with_capacity(26 * 4);
        for f in 0..=25 {
            let half = if (10..=18).contains(&f) {
                32.0f32.to_radians() // +64 deg inward around Y swings Z-forward hand into [-0.16..0.16, -0.10..0.10] Torso
            } else {
                0.0
            };
            arm_r.extend_from_slice(&[0.0, half.sin(), 0.0, half.cos()]);
        }
        let t_bv = push_f32(&mut bin, &times);
        let hr_bv = push_f32(&mut bin, &arm_r);

        let bvs = [p_bv, n_bv, i_bv, j_bv, w_bv, ibm_bv, t_bv, hr_bv];
        let bv_json: Vec<String> = bvs
            .iter()
            .map(|&(o, l)| format!(r#"{{"buffer":0,"byteOffset":{o},"byteLength":{l}}}"#))
            .collect();
        let doc = format!(
            r#"{{
  "asset":{{"version":"2.0"}},
  "scene":0,
  "scenes":[{{"nodes":[0,4]}}],
  "nodes":[
    {{"name":"mixamorig:Spine2","translation":[0,1.25,0],"children":[1]}},
    {{"name":"mixamorig:RightArm","translation":[-0.20,0.05,0],"children":[2]}},
    {{"name":"mixamorig:RightForeArm","translation":[-0.04,0.0,0.10],"children":[3]}},
    {{"name":"mixamorig:RightHand","translation":[0.0,0.0,0.09]}},
    {{"name":"UnifiedBody","mesh":0,"skin":0}}
  ],
  "skins":[{{"joints":[0,1,2,3],"inverseBindMatrices":5}}],
  "buffers":[{{"byteLength":{}}}],
  "bufferViews":[{}],
  "accessors":[
    {{"bufferView":0,"componentType":5126,"count":16,"type":"VEC3","min":[{},{},{}],"max":[{},{},{}]}},
    {{"bufferView":1,"componentType":5126,"count":16,"type":"VEC3"}},
    {{"bufferView":2,"componentType":5123,"count":72,"type":"SCALAR"}},
    {{"bufferView":3,"componentType":5123,"count":16,"type":"VEC4"}},
    {{"bufferView":4,"componentType":5126,"count":16,"type":"VEC4"}},
    {{"bufferView":5,"componentType":5126,"count":4,"type":"MAT4"}},
    {{"bufferView":6,"componentType":5126,"count":26,"type":"SCALAR","min":[0],"max":[0.78125]}},
    {{"bufferView":7,"componentType":5126,"count":26,"type":"VEC4"}}
  ],
  "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0,"NORMAL":1,"JOINTS_0":3,"WEIGHTS_0":4}},"indices":2}}]}}],
  "animations":[{{"name":"punch_chest","samplers":[{{"input":6,"output":7,"interpolation":"STEP"}}],"channels":[{{"sampler":0,"target":{{"node":1,"path":"rotation"}}}}]}}]
}}"#,
            bin.len(),
            bv_json.join(","),
            t_min[0].min(h_min[0]),
            t_min[1].min(h_min[1]),
            t_min[2].min(h_min[2]),
            t_max[0].max(h_max[0]),
            t_max[1].max(h_max[1]),
            t_max[2].max(h_max[2]),
        );
        fs::write(&self_glb, build_glb(&doc, &bin)).unwrap();
    }

    let self_gate = run_json(&format!(
        r#"{{"op":"score","model":"{}","clip":"punch_chest","fps":32,"config":{{"floor_y":0.0}},"output_mode":"gate",{ONLY_PEN}}}"#,
        esc_path(&self_glb)
    ));
    let sg = parse_result(&self_gate);
    assert_eq!(
        sg.get("status").as_str(),
        "FAIL",
        "unified self-penetration missed: {self_gate}"
    );
    let sp = sg
        .get("failures")
        .as_arr()
        .iter()
        .find(|f| f.get("metric").as_str() == "mesh_penetration_cm")
        .expect("missing self mesh_penetration_cm");
    assert_eq!(sp.get("frames").as_str(), "10-18");
    assert!(
        sp.get("pair").as_str().contains("RightHand") && sp.get("pair").as_str().contains("Torso")
    );
    assert!(
        sp.get("max_val").as_f64() >= 2.0,
        "expected >= 2cm self penetration: {self_gate}"
    );

    // Part C3: allow_self_penetration whitelists the intended RightHand<->Torso contact.
    let allowed_self = run_json(&format!(
        r#"{{"op":"score","model":"{}","clip":"punch_chest","fps":32,"config":{{"floor_y":0.0}},"output_mode":"gate","mesh_penetration":{{"allow_self_penetration":[["RightHand","Torso"]]}},{ONLY_PEN}}}"#,
        esc_path(&self_glb)
    ));
    assert!(
        failure(&parse_result(&allowed_self), "mesh_penetration_cm").is_none(),
        "allow_self_penetration ignored: {allowed_self}"
    );

    // Part C4: sword stabbing armor 5 cm. FAIL without override; exclude_pairs / allow_penetration -> PASS;
    // a frame-conditional exclude only hides the listed frames.
    let stab_glb = tmp.path().join("armor_sword.glb");
    armor_sword_glb(&stab_glb);
    let stab = |extra: &str| {
        run_json(&format!(
            r#"{{"op":"score","model":"{}","clip":"stab","fps":32,"config":{{"floor_y":0.0}},"output_mode":"gate"{extra},{ONLY_PEN}}}"#,
            esc_path(&stab_glb)
        ))
    };
    let raw = stab("");
    let rg = parse_result(&raw);
    assert_eq!(
        rg.get("status").as_str(),
        "FAIL",
        "sword stab missed: {raw}"
    );
    let rp = failure(&rg, "mesh_penetration_cm").expect("missing sword/armor penetration");
    assert!(
        rp.get("pair").as_str().contains("ArmorSkin")
            && rp.get("pair").as_str().contains("SwordProp")
    );
    assert_eq!(rp.get("frames").as_str(), "8-14");
    assert!((rp.get("max_val").as_f64() - 5.0).abs() <= 0.3, "{raw}");

    for extra in [
        r#","mesh_penetration":{"exclude_pairs":[["SwordProp","ArmorSkin"]]}"#,
        r#","allow_penetration":true"#,
    ] {
        let out = stab(extra);
        assert_eq!(
            parse_result(&out).get("status").as_str(),
            "PASS",
            "{extra}: {out}"
        );
    }
    let partial = stab(
        r#","mesh_penetration":{"exclude_pairs":[{"pair":["SwordProp","ArmorSkin"],"frames":[8,11]}]}"#,
    );
    let partial_g = parse_result(&partial);
    let pf =
        failure(&partial_g, "mesh_penetration_cm").expect("frame-conditional exclude hid too much");
    assert_eq!(pf.get("frames").as_str(), "12-14", "{partial}");
}

#[test]
fn scenario_d_grip_drift_surface_contact_vlm_crops_and_51f_perf() {
    let tmp = TempDir::new("scen_d");
    let glb = tmp.path().join("grip_51f.glb");

    let mut bin = Vec::new();
    // Skinned RightHand box around local origin [-0.04..0.04], world hand bone starts at [0.3, 1.0, 0.2]
    let (hp, hn, hi, h_min, h_max) = closed_box_data([-0.04, -0.04, -0.04], [0.04, 0.04, 0.04]);
    let mut hj = Vec::new();
    let mut hw = Vec::new();
    for _ in 0..8 {
        hj.extend_from_slice(&[0u16, 0, 0, 0]);
        hw.extend_from_slice(&[1.0f32, 0.0, 0.0, 0.0]);
    }
    let hp_bv = push_f32(&mut bin, &hp);
    let hn_bv = push_f32(&mut bin, &hn);
    let hi_bv = push_u16(&mut bin, &hi);
    let hj_bv = push_u16(&mut bin, &hj);
    let hw_bv = push_f32(&mut bin, &hw);
    let ibm_bv = push_f32(&mut bin, &mat4_trans([0.0, 0.0, 0.0]));

    // Rigid PropCrate [x:-0.12..-0.04] at local origin -> touches RightHand right at x=-0.04 when prop sits at same pos!
    let (pp, pn, pi, p_min, p_max) = closed_box_data([-0.14, -0.06, -0.06], [-0.042, 0.06, 0.06]);
    let pp_bv = push_f32(&mut bin, &pp);
    let pn_bv = push_f32(&mut bin, &pn);
    let pi_bv = push_u16(&mut bin, &pi);

    // 51 frames (0..=50 @ 32fps for exact IEEE-754 STEP timestamps)
    let times: Vec<f32> = (0..=50).map(|f| f as f32 / 32.0).collect();
    let mut hand_t = Vec::with_capacity(51 * 3);
    let mut prop_t = Vec::with_capacity(51 * 3);
    let mut prop_r = Vec::with_capacity(51 * 4);
    for f in 0..=50 {
        let u = f as f32 / 50.0;
        let hx = 0.2 + 0.4 * u;
        let hy = 1.0 + 0.1 * (std::f32::consts::PI * u).sin();
        let hz = 0.1;
        hand_t.extend_from_slice(&[hx, hy, hz]);

        // During frames 20..=26 prop slips -0.035m along X (3.5 cm away from RightHand!) and twists 22 deg
        let slip = if (20..=26).contains(&f) { -0.035 } else { 0.0 };
        prop_t.extend_from_slice(&[hx + slip, hy, hz]);
        let half = if (20..=26).contains(&f) {
            11.0f32.to_radians() // 22 deg total twist
        } else {
            0.0
        };
        prop_r.extend_from_slice(&[0.0, half.sin(), 0.0, half.cos()]);
    }
    let t_bv = push_f32(&mut bin, &times);
    let ht_bv = push_f32(&mut bin, &hand_t);
    let pt_bv = push_f32(&mut bin, &prop_t);
    let pr_bv = push_f32(&mut bin, &prop_r);

    let bvs = [
        hp_bv, hn_bv, hi_bv, hj_bv, hw_bv, ibm_bv, pp_bv, pn_bv, pi_bv, t_bv, ht_bv, pt_bv, pr_bv,
    ];
    let bv_json: Vec<String> = bvs
        .iter()
        .map(|&(o, l)| format!(r#"{{"buffer":0,"byteOffset":{o},"byteLength":{l}}}"#))
        .collect();

    let doc = format!(
        r#"{{
  "asset":{{"version":"2.0"}},
  "scene":0,
  "scenes":[{{"nodes":[0,1,2]}}],
  "nodes":[
    {{"name":"mixamorig:RightHand","translation":[0.2,1.0,0.1]}},
    {{"name":"RightHandGeo","mesh":0,"skin":0}},
    {{"name":"PropCrate","mesh":1,"translation":[0.2,1.0,0.1],"children":[3]}},
    {{"name":"Crate_Grip_Socket","translation":[0,0,0]}}
  ],
  "skins":[{{"joints":[0],"inverseBindMatrices":5}}],
  "buffers":[{{"byteLength":{}}}],
  "bufferViews":[{}],
  "accessors":[
    {{"bufferView":0,"componentType":5126,"count":8,"type":"VEC3","min":[{},{},{}],"max":[{},{},{}]}},
    {{"bufferView":1,"componentType":5126,"count":8,"type":"VEC3"}},
    {{"bufferView":2,"componentType":5123,"count":36,"type":"SCALAR"}},
    {{"bufferView":3,"componentType":5123,"count":8,"type":"VEC4"}},
    {{"bufferView":4,"componentType":5126,"count":8,"type":"VEC4"}},
    {{"bufferView":5,"componentType":5126,"count":1,"type":"MAT4"}},
    {{"bufferView":6,"componentType":5126,"count":8,"type":"VEC3","min":[{},{},{}],"max":[{},{},{}]}},
    {{"bufferView":7,"componentType":5126,"count":8,"type":"VEC3"}},
    {{"bufferView":8,"componentType":5123,"count":36,"type":"SCALAR"}},
    {{"bufferView":9,"componentType":5126,"count":51,"type":"SCALAR","min":[0],"max":[1.5625]}},
    {{"bufferView":10,"componentType":5126,"count":51,"type":"VEC3"}},
    {{"bufferView":11,"componentType":5126,"count":51,"type":"VEC3"}},
    {{"bufferView":12,"componentType":5126,"count":51,"type":"VEC4"}}
  ],
  "meshes":[
    {{"primitives":[{{"attributes":{{"POSITION":0,"NORMAL":1,"JOINTS_0":3,"WEIGHTS_0":4}},"indices":2}}]}},
    {{"primitives":[{{"attributes":{{"POSITION":6,"NORMAL":7}},"indices":8}}]}}
  ],
  "animations":[{{
    "name":"carry",
    "samplers":[
      {{"input":9,"output":10,"interpolation":"STEP"}},
      {{"input":9,"output":11,"interpolation":"STEP"}},
      {{"input":9,"output":12,"interpolation":"STEP"}}
    ],
    "channels":[
      {{"sampler":0,"target":{{"node":0,"path":"translation"}}}},
      {{"sampler":1,"target":{{"node":2,"path":"translation"}}}},
      {{"sampler":2,"target":{{"node":2,"path":"rotation"}}}}
    ]
  }}]
}}"#,
        bin.len(),
        bv_json.join(","),
        h_min[0],
        h_min[1],
        h_min[2],
        h_max[0],
        h_max[1],
        h_max[2],
        p_min[0],
        p_min[1],
        p_min[2],
        p_max[0],
        p_max[1],
        p_max[2],
    );
    fs::write(&glb, build_glb(&doc, &bin)).unwrap();
    let glb_before = fs::read(&glb).unwrap();

    // Advisory test with all 3 grip modes + 51f timing
    let t0 = Instant::now();
    let adv_str = run_json(&format!(
        r#"{{
          "op":"score","model":"{}","clip":"carry","fps":32,"config":{{"floor_y":0.0}},
          "grip_checks":[
            {{"id":"anchor_grip","hand_bone":"right_hand","prop":"PropCrate","prop_anchor":[0,0,0],"active_frames":[10,40],"max_distance_cm":1.5,"lock_initial_grip_rotation":true,"max_angle_deg":15.0}},
            {{"id":"socket_grip","hand_bone":"RightHand","prop_socket":"Crate_Grip_Socket","active_frames":[10,40],"max_distance_cm":1.5}},
            {{"id":"surf_grip","mode":"surface_contact","hand_bone":"right_hand","prop":"PropCrate","active_frames":[10,40],"max_gap_cm":1.5,"max_penetration_cm":0.5}}
          ]
        }}"#,
        esc_path(&glb)
    ));
    let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
    eprintln!("51-frame single-pass score (BVH + 3 grip checks) elapsed: {elapsed_ms:.1} ms");
    let adv = parse_result(&adv_str);
    assert_eq!(adv.get("status").as_str(), "fail");
    let checks = adv.get("grip_checks").as_arr();
    assert_eq!(checks.len(), 3);
    assert_eq!(checks[0].get("frame_ranges").as_str(), "20-26");
    assert!((checks[0].get("max_drift_cm").as_f64() - 3.5).abs() <= 0.2);
    assert!((checks[0].get("max_angle_deg").as_f64() - 22.0).abs() <= 0.5);
    assert_eq!(checks[1].get("frame_ranges").as_str(), "20-26");
    assert!((checks[1].get("max_drift_cm").as_f64() - 3.5).abs() <= 0.2);
    assert_eq!(checks[2].get("frame_ranges").as_str(), "20-26");
    // Rotated 12cm-wide face brings the nearest corner closer than the 3.5 cm centre drift, still > 1.5 cm gap
    assert!(checks[2].get("max_drift_cm").as_f64() > 1.5);

    // Non-destructive hints as fix on the failed grip_checks rows: snap vector back onto the anchor and
    // palm clearance delta.
    let patch_for = |id: &str| {
        checks
            .iter()
            .find(|c| c.get("id") == &Val::Str(id.into()))
            .map(|c| c.get("fix"))
            .unwrap_or_else(|| panic!("missing grip check {id}: {adv_str}"))
    };
    let snap = vec3(patch_for("anchor_grip").get("snap_vector_cm"));
    assert!(
        (snap[0] + 3.5).abs() <= 0.2 && snap[1].abs() < 0.2 && snap[2].abs() < 0.2,
        "snap {snap:?}"
    );
    let palm = patch_for("surf_grip")
        .get("palm_clearance_cm_delta")
        .as_f64();
    assert!(
        palm < -1.5,
        "surface gap should ask to close palm clearance: {palm}"
    );

    // Unified Gate + VLM Auto-Crop test
    let crop_dir = tmp.path().join("crops");
    let gate_crop_str = run_json(&format!(
        r#"{{
          "op":"score","model":"{}","clip":"carry","fps":32,"config":{{"floor_y":0.0}},
          "output_mode":"gate","max_issues":4,
          "render_anomaly_crops":true,"anomaly_crop_dir":"{}","anomaly_crop_limit":2,"anomaly_crop_size":160,
          "grip_checks":[
            {{"id":"anchor_grip","hand_bone":"right_hand","prop":"PropCrate","prop_anchor":[0,0,0],"active_frames":[10,40],"max_distance_cm":1.5,"lock_initial_grip_rotation":true,"max_angle_deg":15.0}}
          ]
        }}"#,
        esc_path(&glb),
        esc_path(&crop_dir)
    ));
    let gate_slice = result_slice(&gate_crop_str);
    assert!(
        gate_slice.len() <= 1800,
        "gate+crop output exceeded 1800 bytes ({}): {gate_slice}",
        gate_slice.len()
    );
    let gc = parse_result(&gate_crop_str);
    assert_eq!(gc.get("status").as_str(), "FAIL");
    let grip_fail = gc
        .get("failures")
        .as_arr()
        .iter()
        .find(|f| f.get("metric").as_str() == "grip_drift_cm")
        .expect("missing grip_drift_cm");
    assert_eq!(grip_fail.get("frames").as_str(), "20-26");
    assert!((grip_fail.get("max_val").as_f64() - 3.5).abs() <= 0.2);
    assert!(
        grip_fail.get("fix").get("snap_vector_cm") != &Val::Null,
        "gate hint missing: {gate_slice}"
    );
    let crop_path = grip_fail.get("crop").as_str();
    assert!(
        Path::new(crop_path).is_file(),
        "VLM anomaly crop not written to disk: {crop_path}"
    );
    assert!(fs::metadata(crop_path).unwrap().len() > 200);
    assert_eq!(
        fs::read(&glb).unwrap(),
        glb_before,
        "QA must never mutate the scene"
    );

    // tool describe --json schema coverage for Stage 2 options
    let desc_out = Command::new(self::bin())
        .args(["tool", "describe", "--json"])
        .output()
        .unwrap();
    assert!(desc_out.status.success());
    let desc_s = String::from_utf8_lossy(&desc_out.stdout);
    for kw in [
        "\"unit_scale_to_cm\"",
        "\"mesh_penetration\"",
        "\"grip_checks\"",
        "\"surface_contact\"",
        "\"prop_socket\"",
        "\"lock_initial_grip_rotation\"",
        "\"render_anomaly_crops\"",
        "\"allow_penetration\"",
        "\"allow_self_penetration\"",
        "\"exclude_pairs\"",
        "\"escape_vector_cm\"",
        "\"palm_clearance_cm_delta\"",
    ] {
        assert!(
            desc_s.contains(kw),
            "tool describe --json missing Stage 2 schema option {kw}"
        );
    }
}

#[test]
fn external_set_mesh_penetration_checks_selected_nodes_without_merging() {
    let tmp = TempDir::new("ext_set_pen");
    let actor_glb = tmp.path().join("actor.glb");
    let set_glb = tmp.path().join("bedding_set.glb");

    // Skinned actor hand descending into the bedding set on frames 4..=8.
    {
        let mut bin = Vec::new();
        let (hp, hn, hi, h_min, h_max) = closed_box_data([-0.05, 0.90, -0.05], [0.05, 0.98, 0.05]);
        let mut hj = Vec::new();
        let mut hw = Vec::new();
        for _ in 0..8 {
            hj.extend_from_slice(&[0u16, 0, 0, 0]);
            hw.extend_from_slice(&[1.0f32, 0.0, 0.0, 0.0]);
        }
        let hp_bv = push_f32(&mut bin, &hp);
        let hn_bv = push_f32(&mut bin, &hn);
        let hi_bv = push_u16(&mut bin, &hi);
        let hj_bv = push_u16(&mut bin, &hj);
        let hw_bv = push_f32(&mut bin, &hw);
        let ibm_bv = push_f32(&mut bin, &mat4_trans([0.0, -0.94, 0.0]));

        let times: Vec<f32> = (0..=10).map(|f| f as f32 / 24.0).collect();
        let mut hand_t = Vec::with_capacity(11 * 3);
        for f in 0..=10 {
            let y = if (4..=8).contains(&f) { 0.80 } else { 1.05 };
            hand_t.extend_from_slice(&[0.0, y, 0.0]);
        }
        let t_bv = push_f32(&mut bin, &times);
        let ht_bv = push_f32(&mut bin, &hand_t);
        let bvs = [hp_bv, hn_bv, hi_bv, hj_bv, hw_bv, ibm_bv, t_bv, ht_bv];
        let bv_json: Vec<String> = bvs
            .iter()
            .map(|&(o, l)| format!(r#"{{"buffer":0,"byteOffset":{o},"byteLength":{l}}}"#))
            .collect();
        let doc = format!(
            r#"{{
  "asset":{{"version":"2.0"}},
  "scene":0,
  "scenes":[{{"nodes":[0,1]}}],
  "nodes":[
    {{"name":"mixamorig:RightHand","translation":[0,0.94,0]}},
    {{"name":"RightHandMesh","mesh":0,"skin":0}}
  ],
  "skins":[{{"joints":[0],"inverseBindMatrices":5}}],
  "buffers":[{{"byteLength":{}}}],
  "bufferViews":[{}],
  "accessors":[
    {{"bufferView":0,"componentType":5126,"count":8,"type":"VEC3","min":[{},{},{}],"max":[{},{},{}]}},
    {{"bufferView":1,"componentType":5126,"count":8,"type":"VEC3"}},
    {{"bufferView":2,"componentType":5123,"count":36,"type":"SCALAR"}},
    {{"bufferView":3,"componentType":5123,"count":8,"type":"VEC4"}},
    {{"bufferView":4,"componentType":5126,"count":8,"type":"VEC4"}},
    {{"bufferView":5,"componentType":5126,"count":1,"type":"MAT4"}},
    {{"bufferView":6,"componentType":5126,"count":11,"type":"SCALAR","min":[0],"max":[{}]}},
    {{"bufferView":7,"componentType":5126,"count":11,"type":"VEC3"}}
  ],
  "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0,"NORMAL":1,"JOINTS_0":3,"WEIGHTS_0":4}},"indices":2}}]}}],
  "animations":[{{"name":"ReachBed","samplers":[{{"input":6,"output":7,"interpolation":"LINEAR"}}],"channels":[{{"sampler":0,"target":{{"node":0,"path":"translation"}}}}]}}]
}}"#,
            bin.len(),
            bv_json.join(","),
            h_min[0],
            h_min[1],
            h_min[2],
            h_max[0],
            h_max[1],
            h_max[2],
            10.0f32 / 24.0
        );
        fs::write(&actor_glb, build_glb(&doc, &bin)).unwrap();
    }

    // Separate multi-node static bedding set GLB (never merged into actor_glb).
    {
        let mut bin = Vec::new();
        let boxes = [
            ("Sheet_Bottom", [-0.5, 0.50, -0.5], [0.5, 0.80, 0.5]),
            ("Blanket_Top", [-0.5, 0.72, -0.5], [0.5, 0.86, 0.5]),
            ("Pillow_Decor", [-0.5, 0.70, -0.5], [0.5, 1.20, 0.5]),
        ];
        let mut bvs = Vec::new();
        let mut accs = Vec::new();
        let mut meshes = Vec::new();
        let mut nodes = Vec::new();
        for (idx, &(_name, lo, hi)) in boxes.iter().enumerate() {
            let (p, n, i, bmin, bmax) = closed_box_data(lo, hi);
            let pbv = push_f32(&mut bin, &p);
            let nbv = push_f32(&mut bin, &n);
            let ibv = push_u16(&mut bin, &i);
            let bv_base = bvs.len();
            bvs.push(pbv);
            bvs.push(nbv);
            bvs.push(ibv);
            accs.push(format!(
                r#"{{"bufferView":{bv_base},"componentType":5126,"count":8,"type":"VEC3","min":[{},{},{}],"max":[{},{},{}]}}"#,
                bmin[0], bmin[1], bmin[2], bmax[0], bmax[1], bmax[2]
            ));
            accs.push(format!(
                r#"{{"bufferView":{},"componentType":5126,"count":8,"type":"VEC3"}}"#,
                bv_base + 1
            ));
            accs.push(format!(
                r#"{{"bufferView":{},"componentType":5123,"count":36,"type":"SCALAR"}}"#,
                bv_base + 2
            ));
            meshes.push(format!(
                r#"{{"primitives":[{{"attributes":{{"POSITION":{},"NORMAL":{}}},"indices":{}}}]}}"#,
                bv_base,
                bv_base + 1,
                bv_base + 2
            ));
            nodes.push(format!(r#"{{"name":"{}","mesh":{idx}}}"#, boxes[idx].0));
        }
        let bv_json: Vec<String> = bvs
            .iter()
            .map(|&(o, l)| format!(r#"{{"buffer":0,"byteOffset":{o},"byteLength":{l}}}"#))
            .collect();
        let doc = format!(
            r#"{{
  "asset":{{"version":"2.0"}},
  "scene":0,
  "scenes":[{{"nodes":[0,1,2]}}],
  "nodes":[{}],
  "buffers":[{{"byteLength":{}}}],
  "bufferViews":[{}],
  "accessors":[{}],
  "meshes":[{}]
}}"#,
            nodes.join(","),
            bin.len(),
            bv_json.join(","),
            accs.join(","),
            meshes.join(",")
        );
        fs::write(&set_glb, build_glb(&doc, &bin)).unwrap();
    }

    let actor_before = fs::read(&actor_glb).unwrap();
    let job = format!(
        r#"{{"op":"score","model":"{}","clip":"ReachBed","fps":24,"mesh_penetration":{{"external":[{{"model":"{}","nodes":["Sheet_Bottom","Blanket_Top"]}}]}},{ONLY_PEN}}}"#,
        esc_path(&actor_glb),
        esc_path(&set_glb)
    );
    let out = run_json(&job);
    let res = parse_result(&out);
    let pens = res.get("mesh_penetrations").as_arr();
    assert!(
        pens.iter()
            .any(|p| p.get("pair").as_str() == "RightHandMesh<->Blanket_Top"),
        "expected Blanket_Top penetration: {out}"
    );
    assert!(
        pens.iter()
            .any(|p| p.get("pair").as_str() == "RightHandMesh<->Sheet_Bottom"),
        "expected Sheet_Bottom penetration: {out}"
    );
    assert!(
        !pens
            .iter()
            .any(|p| p.get("pair").as_str().contains("Pillow_Decor")),
        "unrequested Pillow_Decor node should not be checked: {out}"
    );
    assert_eq!(fs::read(&actor_glb).unwrap(), actor_before);

    // Unknown node name must error explicitly rather than silently skipping.
    let bad_job = format!(
        r#"{{"op":"score","model":"{}","clip":"ReachBed","fps":24,"mesh_penetration":{{"external":[{{"model":"{}","nodes":["Missing_Node"]}}]}},{ONLY_PEN}}}"#,
        esc_path(&actor_glb),
        esc_path(&set_glb)
    );
    let bad_out = Command::new(self::bin())
        .args(["score", "--standalone", "--json", "-"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .and_then(|mut c| {
            use std::io::Write;
            c.stdin.take().unwrap().write_all(bad_job.as_bytes())?;
            c.wait_with_output()
        })
        .unwrap();
    let bad_s = String::from_utf8_lossy(&bad_out.stdout);
    assert!(
        bad_s.contains("Missing_Node"),
        "expected error naming missing node: {bad_s}"
    );
}

const ONLY_GRIP: &str = r#""thresholds":{"jitter_m_s2":null,"foot_slide_cm":null,"bone_length_change_pct":null,"joint_limit_excess_deg":null,"floor_penetration_cm":null,"apparel_penetration_cm":null,"fall":null,"popping":null,"floating":null,"com_drift":null}"#;

#[test]
fn issue_71_grip_peak_frame_focus_and_fix_match_worst_failure() {
    let tmp = TempDir::new("issue_71_grip_peak");
    let glb = tmp.path().join("grip_peak.glb");

    let mut bin = Vec::new();
    let (p, n, i, min_b, max_b) = closed_box_data([-0.02, -0.02, -0.02], [0.02, 0.02, 0.02]);
    let p_bv = push_f32(&mut bin, &p);
    let n_bv = push_f32(&mut bin, &n);
    let i_bv = push_u16(&mut bin, &i);

    // 4 frames @ 32fps (exact IEEE-754 STEP timestamps):
    // f0: minor drift 1.0 cm (pass), large angle 90 deg (fail)
    // f1: drift 2.0 cm (fail), angle 80 deg (fail)
    // f2: peak drift 13.0 cm (fail), angle 0 deg (pass) -> must be peak_frame
    // f3: tied drift 13.0 cm (fail), angle 40 deg (fail) -> earlier frame 2 stays peak
    let times: Vec<f32> = (0..4).map(|f| f as f32 / 32.0).collect();
    let hand_t: Vec<f32> = [0.01f32, 0.02, 0.13, 0.13]
        .into_iter()
        .flat_map(|x| [x, 1.0, 0.0])
        .collect();
    let prop_r: Vec<f32> = [90.0f32, 80.0, 0.0, 40.0]
        .into_iter()
        .flat_map(|deg| {
            let half = (deg * 0.5).to_radians();
            [0.0, half.sin(), 0.0, half.cos()]
        })
        .collect();
    let t_bv = push_f32(&mut bin, &times);
    let ht_bv = push_f32(&mut bin, &hand_t);
    let pr_bv = push_f32(&mut bin, &prop_r);
    let j_bv = push_u16(&mut bin, &[0u16; 32]);
    let w_bv = push_f32(
        &mut bin,
        &[1.0f32, 0.0, 0.0, 0.0]
            .into_iter()
            .cycle()
            .take(32)
            .collect::<Vec<_>>(),
    );
    let ibm_bv = push_f32(&mut bin, &mat4_trans([0.0, 0.0, 0.0]));

    let bvs = [p_bv, n_bv, i_bv, t_bv, ht_bv, pr_bv, j_bv, w_bv, ibm_bv];
    let bv_json: Vec<String> = bvs
        .iter()
        .map(|&(o, l)| format!(r#"{{"buffer":0,"byteOffset":{o},"byteLength":{l}}}"#))
        .collect();
    let doc = format!(
        r#"{{
  "asset":{{"version":"2.0"}},
  "scene":0,
  "scenes":[{{"nodes":[0,1,3]}}],
  "nodes":[
    {{"name":"RightHand","translation":[0.01,1.0,0.0]}},
    {{"name":"Prop","mesh":0,"translation":[0.0,1.0,0.0],"children":[2]}},
    {{"name":"PropSocket","translation":[0.0,0.0,0.0]}},
    {{"name":"HandMesh","mesh":1,"skin":0}}
  ],
  "skins":[{{"joints":[0],"inverseBindMatrices":8}}],
  "buffers":[{{"byteLength":{}}}],
  "bufferViews":[{}],
  "accessors":[
    {{"bufferView":0,"componentType":5126,"count":8,"type":"VEC3","min":[{},{},{}],"max":[{},{},{}]}},
    {{"bufferView":1,"componentType":5126,"count":8,"type":"VEC3"}},
    {{"bufferView":2,"componentType":5123,"count":36,"type":"SCALAR"}},
    {{"bufferView":3,"componentType":5126,"count":4,"type":"SCALAR","min":[0],"max":[0.09375]}},
    {{"bufferView":4,"componentType":5126,"count":4,"type":"VEC3"}},
    {{"bufferView":5,"componentType":5126,"count":4,"type":"VEC4"}},
    {{"bufferView":6,"componentType":5123,"count":8,"type":"VEC4"}},
    {{"bufferView":7,"componentType":5126,"count":8,"type":"VEC4"}},
    {{"bufferView":8,"componentType":5126,"count":1,"type":"MAT4"}}
  ],
  "meshes":[
    {{"primitives":[{{"attributes":{{"POSITION":0,"NORMAL":1}},"indices":2}}]}},
    {{"primitives":[{{"attributes":{{"POSITION":0,"NORMAL":1,"JOINTS_0":6,"WEIGHTS_0":7}},"indices":2}}]}}
  ],
  "animations":[{{
    "name":"Slip",
    "samplers":[
      {{"input":3,"output":4,"interpolation":"STEP"}},
      {{"input":3,"output":5,"interpolation":"STEP"}}
    ],
    "channels":[
      {{"sampler":0,"target":{{"node":0,"path":"translation"}}}},
      {{"sampler":1,"target":{{"node":1,"path":"rotation"}}}}
    ]
  }}]
}}"#,
        bin.len(),
        bv_json.join(","),
        min_b[0],
        min_b[1],
        min_b[2],
        max_b[0],
        max_b[1],
        max_b[2],
    );
    fs::write(&glb, build_glb(&doc, &bin)).unwrap();

    let grip = r#"[{"id":"hold","hand_bone":"RightHand","prop_socket":"PropSocket","active_frames":[0,3],"max_distance_cm":1.5,"expected_rel_rot":[0,0,0,1],"max_angle_deg":15.0}]"#;
    let adv_str = run_json(&format!(
        r#"{{"op":"score","model":"{}","clip":"Slip","fps":32,"mesh_penetration":false,"grip_checks":{grip},{ONLY_GRIP}}}"#,
        esc_path(&glb)
    ));
    let adv = parse_result(&adv_str);
    let g0 = &adv.get("grip_checks").as_arr()[0];
    assert_eq!(g0.get("status").as_str(), "FAIL", "{adv_str}");
    assert_eq!(g0.get("peak_frame").as_f64() as usize, 2, "{adv_str}");
    assert!(
        (g0.get("max_drift_cm").as_f64() - 13.0).abs() <= 0.1,
        "{adv_str}"
    );
    let g_focus = vec3(g0.get("focus_pos"));
    let g_snap = vec3(g0.get("fix").get("snap_vector_cm"));
    assert!(
        (g_snap[0] + 13.0).abs() <= 0.1 && g_snap[1].abs() < 0.1 && g_snap[2].abs() < 0.1,
        "unexpected snap {g_snap:?}"
    );

    let gate_str = run_json(&format!(
        r#"{{"op":"score","model":"{}","clip":"Slip","fps":32,"output_mode":"gate","mesh_penetration":false,"grip_checks":{grip},{ONLY_GRIP}}}"#,
        esc_path(&glb)
    ));
    let gate = parse_result(&gate_str);
    assert_eq!(gate.get("status").as_str(), "FAIL", "{gate_str}");
    let i0 = &gate.get("failures").as_arr()[0];
    assert_eq!(i0.get("metric").as_str(), "grip_drift_cm", "{gate_str}");
    assert_eq!(i0.get("peak_frame").as_f64() as usize, 2, "{gate_str}");
    assert_eq!(vec3(i0.get("focus_pos")), g_focus, "{gate_str}");
    assert_eq!(
        vec3(i0.get("fix").get("snap_vector_cm")),
        g_snap,
        "{gate_str}"
    );
}

#[test]
fn issue_70_part_a_open_panel_boundary_vs_interior_and_peak_frame() {
    let tmp = TempDir::new("issue_70_a_panel");
    let glb = tmp.path().join("probe.glb");

    let mut bin = Vec::new();
    let probe: [f32; 9] = [-0.001, 0.0, 0.001, 0.001, 0.0, 0.001, 0.0, 0.0, -0.001];
    let joints: [u16; 12] = [0; 12];
    let weights: [f32; 12] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0];
    let ibm = mat4_trans([0.0, 0.0, 0.0]);
    let quad: [f32; 12] = [
        -0.05, 0.0, -0.05, -0.05, 0.0, 0.05, 0.05, 0.0, 0.05, 0.05, 0.0, -0.05,
    ];
    let faces: [u16; 6] = [0, 1, 2, 0, 2, 3];
    let times: Vec<f32> = (0..5).map(|i| i as f32 / 32.0).collect();
    // f0: front 0.2 cm; f1: behind interior 1.0 cm; f2: behind interior 4.0 cm;
    // f3: laterally outside edge x=0.04, y=+0.001; f4: laterally outside edge x=0.04, y=-0.001.
    let motion: [f32; 15] = [
        0.0, -0.002, 0.0, 0.0, 0.01, 0.0, 0.0, 0.04, 0.0, 0.09, 0.001, 0.0, 0.09, -0.001, 0.0,
    ];

    let bvs = [
        push_f32(&mut bin, &probe),
        push_u16(&mut bin, &joints),
        push_f32(&mut bin, &weights),
        push_f32(&mut bin, &ibm),
        push_f32(&mut bin, &quad),
        push_u16(&mut bin, &faces),
        push_f32(&mut bin, &times),
        push_f32(&mut bin, &motion),
    ];
    let bv_json: Vec<String> = bvs
        .iter()
        .map(|&(o, l)| format!(r#"{{"buffer":0,"byteOffset":{o},"byteLength":{l}}}"#))
        .collect();
    let doc = format!(
        r#"{{
  "asset":{{"version":"2.0"}},
  "scene":0,
  "scenes":[{{"nodes":[0,1,2]}}],
  "nodes":[
    {{"name":"Probe"}},
    {{"name":"Tip","mesh":0,"skin":0}},
    {{"name":"Panel","mesh":1}}
  ],
  "meshes":[
    {{"primitives":[{{"attributes":{{"POSITION":0,"JOINTS_0":1,"WEIGHTS_0":2}}}}]}},
    {{"primitives":[{{"attributes":{{"POSITION":4}},"indices":5}}]}}
  ],
  "skins":[{{"joints":[0],"inverseBindMatrices":3}}],
  "animations":[{{
    "name":"Test",
    "samplers":[{{"input":6,"output":7,"interpolation":"STEP"}}],
    "channels":[{{"sampler":0,"target":{{"node":2,"path":"translation"}}}}]
  }}],
  "buffers":[{{"byteLength":{}}}],
  "bufferViews":[{}],
  "accessors":[
    {{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[-0.001,0,-0.001],"max":[0.001,0,0.001]}},
    {{"bufferView":1,"componentType":5123,"count":3,"type":"VEC4"}},
    {{"bufferView":2,"componentType":5126,"count":3,"type":"VEC4"}},
    {{"bufferView":3,"componentType":5126,"count":1,"type":"MAT4"}},
    {{"bufferView":4,"componentType":5126,"count":4,"type":"VEC3","min":[-0.05,0,-0.05],"max":[0.05,0,0.05]}},
    {{"bufferView":5,"componentType":5123,"count":6,"type":"SCALAR"}},
    {{"bufferView":6,"componentType":5126,"count":5,"type":"SCALAR","min":[0],"max":[0.125]}},
    {{"bufferView":7,"componentType":5126,"count":5,"type":"VEC3"}}
  ]
}}"#,
        bin.len(),
        bv_json.join(",")
    );
    fs::write(&glb, build_glb(&doc, &bin)).unwrap();

    let adv_str = run_json(&format!(
        r#"{{
  "op":"score","model":"{}","clip":"Test","fps":32,"mesh_penetration":false,{ONLY_GRIP},
  "grip_checks":[
    {{"id":"0","mode":"surface_contact","hand_bone":"Probe","prop":"Panel","active_frames":[0,0],"max_gap_cm":0.5,"max_penetration_cm":0.5}},
    {{"id":"1","mode":"surface_contact","hand_bone":"Probe","prop":"Panel","active_frames":[1,1],"max_gap_cm":0.5,"max_penetration_cm":0.5}},
    {{"id":"2","mode":"surface_contact","hand_bone":"Probe","prop":"Panel","active_frames":[2,2],"max_gap_cm":0.5,"max_penetration_cm":0.5}},
    {{"id":"3","mode":"surface_contact","hand_bone":"Probe","prop":"Panel","active_frames":[3,3],"max_gap_cm":0.5,"max_penetration_cm":0.5}},
    {{"id":"4","mode":"surface_contact","hand_bone":"Probe","prop":"Panel","active_frames":[4,4],"max_gap_cm":0.5,"max_penetration_cm":0.5}},
    {{"id":"peak","mode":"surface_contact","hand_bone":"Probe","prop":"Panel","active_frames":[1,2],"max_gap_cm":0.5,"max_penetration_cm":0.5}}
  ]
}}"#,
        esc_path(&glb)
    ));
    let adv = parse_result(&adv_str);
    let checks = adv.get("grip_checks").as_arr();
    let by_id = |id: &str| {
        checks
            .iter()
            .find(|c| c.get("id").as_str() == id)
            .unwrap_or_else(|| panic!("missing check {id}: {adv_str}"))
    };

    let c0 = by_id("0");
    assert_eq!(c0.get("status").as_str(), "PASS", "{adv_str}");
    assert_eq!(c0.get("max_penetration_cm").as_f64(), 0.0, "{adv_str}");
    assert!((c0.get("max_drift_cm").as_f64() - 0.2).abs() <= 0.02);

    let c1 = by_id("1");
    assert_eq!(c1.get("status").as_str(), "FAIL", "{adv_str}");
    assert!((c1.get("max_penetration_cm").as_f64() - 1.0).abs() <= 0.02);
    assert_eq!(c1.get("peak_frame").as_f64() as usize, 1);

    let c2 = by_id("2");
    assert_eq!(c2.get("status").as_str(), "FAIL", "{adv_str}");
    assert!((c2.get("max_penetration_cm").as_f64() - 4.0).abs() <= 0.02);
    assert_eq!(c2.get("peak_frame").as_f64() as usize, 2);

    for id in ["3", "4"] {
        let c = by_id(id);
        assert_eq!(c.get("max_penetration_cm").as_f64(), 0.0, "{id}: {adv_str}");
        assert!(
            (c.get("max_drift_cm").as_f64() - 3.9013).abs() <= 0.02,
            "{id}: {adv_str}"
        );
        assert_eq!(c.get("status").as_str(), "FAIL", "{id}: {adv_str}");
        let palm = c.get("fix").get("palm_clearance_cm_delta").as_f64();
        assert!(
            (palm + 3.9).abs() <= 0.1,
            "{id} should suggest closing gap, got {palm}: {adv_str}"
        );
    }

    // Issue #71 exact peak_frame check on [1, 2]
    let cp = by_id("peak");
    assert!((cp.get("max_penetration_cm").as_f64() - 4.0).abs() <= 0.02);
    assert_eq!(cp.get("peak_frame").as_f64() as usize, 2, "{adv_str}");
}

#[test]
fn issue_70_part_b_double_sided_open_sheet_two_sided_and_crossing() {
    let tmp = TempDir::new("issue_70_b_sheet");
    let glb = tmp.path().join("sheet.glb");

    let mut bin = Vec::new();
    let h = 0.1f32 / std::f32::consts::SQRT_2;
    let probe: [f32; 12] = [
        -0.01, -0.01, 0.071, 0.01, -0.01, 0.071, -0.01, 0.01, 0.071, 0.01, 0.01, 0.071,
    ];
    let plane: [f32; 12] = [-0.1, h, -h, 0.1, h, -h, -0.1, -h, h, 0.1, -h, h];
    let tri: [u16; 6] = [0, 1, 2, 1, 3, 2];
    let joints: [u16; 16] = [0; 16];
    let weights: [f32; 16] = [
        1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0,
    ];
    let ibm = mat4_trans([0.0, 0.0, 0.0]);
    let times: Vec<f32> = (0..3).map(|i| i as f32 / 32.0).collect();
    // f0: sheet at z=0 -> probe on -N side at 4.3134..5.7276 cm (no crossing)
    // f1: sheet at z=0.071 -> cuts through probe at y=0 (straddles +/- 0.7071 cm)
    // f2: sheet at z=0.142 -> probe on +N side at 4.3134..5.7276 cm (no crossing)
    let sheet_t: [f32; 9] = [0.0, 0.0, 0.0, 0.0, 0.0, 0.071, 0.0, 0.0, 0.142];

    let bvs = [
        push_f32(&mut bin, &probe),
        push_u16(&mut bin, &joints),
        push_f32(&mut bin, &weights),
        push_f32(&mut bin, &plane),
        push_u16(&mut bin, &tri),
        push_f32(&mut bin, &ibm),
        push_f32(&mut bin, &times),
        push_f32(&mut bin, &sheet_t),
    ];
    let bv_json: Vec<String> = bvs
        .iter()
        .map(|&(o, l)| format!(r#"{{"buffer":0,"byteOffset":{o},"byteLength":{l}}}"#))
        .collect();
    let doc = format!(
        r#"{{
  "asset":{{"version":"2.0"}},
  "scene":0,
  "scenes":[{{"nodes":[0,1,2]}}],
  "nodes":[
    {{"name":"probe"}},
    {{"name":"sensor","mesh":0,"skin":0}},
    {{"name":"OpenSheet","mesh":1}}
  ],
  "meshes":[
    {{"name":"sensor","primitives":[{{"indices":4,"material":0,"attributes":{{"POSITION":0,"JOINTS_0":1,"WEIGHTS_0":2}}}}]}},
    {{"name":"OpenSheet","primitives":[{{"indices":4,"material":0,"attributes":{{"POSITION":3}}}}]}}
  ],
  "materials":[{{"doubleSided":true}}],
  "skins":[{{"joints":[0],"inverseBindMatrices":5}}],
  "animations":[{{
    "name":"Still",
    "samplers":[{{"input":6,"output":7,"interpolation":"STEP"}}],
    "channels":[{{"sampler":0,"target":{{"node":2,"path":"translation"}}}}]
  }}],
  "buffers":[{{"byteLength":{}}}],
  "bufferViews":[{}],
  "accessors":[
    {{"bufferView":0,"componentType":5126,"count":4,"type":"VEC3","min":[-0.01,-0.01,0.071],"max":[0.01,0.01,0.071]}},
    {{"bufferView":1,"componentType":5123,"count":4,"type":"VEC4"}},
    {{"bufferView":2,"componentType":5126,"count":4,"type":"VEC4"}},
    {{"bufferView":3,"componentType":5126,"count":4,"type":"VEC3","min":[-0.1,{},{}],"max":[0.1,{},{}]}},
    {{"bufferView":4,"componentType":5123,"count":6,"type":"SCALAR"}},
    {{"bufferView":5,"componentType":5126,"count":1,"type":"MAT4"}},
    {{"bufferView":6,"componentType":5126,"count":3,"type":"SCALAR","min":[0],"max":[0.0625]}},
    {{"bufferView":7,"componentType":5126,"count":3,"type":"VEC3"}}
  ]
}}"#,
        bin.len(),
        bv_json.join(","),
        -h,
        -h,
        h,
        h
    );
    fs::write(&glb, build_glb(&doc, &bin)).unwrap();

    let adv_str = run_json(&format!(
        r#"{{
  "op":"score","model":"{}","clip":"Still","fps":32,"mesh_penetration":false,{ONLY_GRIP},
  "grip_checks":[
    {{"id":"neg_side","mode":"surface_contact","prop":"OpenSheet","hand_bone":"probe","active_frames":[0,0],"max_gap_cm":0.5,"max_penetration_cm":0.2}},
    {{"id":"crossing","mode":"surface_contact","prop":"OpenSheet","hand_bone":"probe","active_frames":[1,1],"max_gap_cm":0.5,"max_penetration_cm":0.2}},
    {{"id":"pos_side","mode":"surface_contact","prop":"OpenSheet","hand_bone":"probe","active_frames":[2,2],"max_gap_cm":0.5,"max_penetration_cm":0.2}}
  ]
}}"#,
        esc_path(&glb)
    ));
    let adv = parse_result(&adv_str);
    let checks = adv.get("grip_checks").as_arr();
    let by_id = |id: &str| {
        checks
            .iter()
            .find(|c| c.get("id").as_str() == id)
            .unwrap_or_else(|| panic!("missing check {id}: {adv_str}"))
    };

    for id in ["neg_side", "pos_side"] {
        let c = by_id(id);
        assert_eq!(c.get("status").as_str(), "FAIL", "{id}: {adv_str}");
        assert_eq!(c.get("max_penetration_cm").as_f64(), 0.0, "{id}: {adv_str}");
        assert!(
            (c.get("max_drift_cm").as_f64() - 4.3134).abs() <= 0.02,
            "{id}: {adv_str}"
        );
        let palm = c.get("fix").get("palm_clearance_cm_delta").as_f64();
        assert!((palm + 4.3).abs() <= 0.1, "{id}: {palm} {adv_str}");
    }

    let cc = by_id("crossing");
    assert_eq!(cc.get("status").as_str(), "FAIL", "{adv_str}");
    assert_eq!(cc.get("max_drift_cm").as_f64(), 0.0, "{adv_str}");
    assert!(
        (cc.get("max_penetration_cm").as_f64() - std::f64::consts::FRAC_1_SQRT_2).abs() <= 0.02,
        "{adv_str}"
    );
    let palm = cc.get("fix").get("palm_clearance_cm_delta").as_f64();
    assert!((palm - 0.7).abs() <= 0.1, "{palm} {adv_str}");
}
