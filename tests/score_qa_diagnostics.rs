mod common;
use common::{
    TempDir, esc_path,
    glb::{Gltf, PbrMat, SceneGlbBuilder, build_glb, closed_box_data, mat4_trans, qz},
    json::{Val, parse_result, result_slice},
    run_cli, run_json,
};
use std::fs;

fn build_two_clip_arm_glb(path: &std::path::Path) {
    let mut g = Gltf {
        bin: Vec::new(),
        bvs: Vec::new(),
        accs: Vec::new(),
    };
    let (hp, hn, hi, h_min, h_max) = closed_box_data([-0.15, 0.85, -0.10], [0.15, 1.35, 0.10]);
    let (fp, fnrm, fi, f_min, f_max) = closed_box_data([-0.04, -0.04, -0.04], [0.04, 0.04, 0.04]);
    let mut pos = hp;
    pos.extend_from_slice(&fp);
    let mut nrm = hn;
    nrm.extend_from_slice(&fnrm);
    let mut idx = hi;
    idx.extend(fi.into_iter().map(|i| i + 8));

    let mut jnts = Vec::new();
    let mut wts = Vec::new();
    for v in 0..16 {
        let j = if v < 8 { 0u16 } else { 2u16 };
        jnts.extend_from_slice(&[j, 0, 0, 0]);
        wts.extend_from_slice(&[1.0f32, 0.0, 0.0, 0.0]);
    }
    let mn = [
        h_min[0].min(f_min[0]),
        h_min[1].min(f_min[1]),
        h_min[2].min(f_min[2]),
    ];
    let mx = [
        h_max[0].max(f_max[0]),
        h_max[1].max(f_max[1]),
        h_max[2].max(f_max[2]),
    ];
    let pa = g.f32s(&pos, "VEC3", 16, Some((mn, mx)));
    let na = g.f32s(&nrm, "VEC3", 16, None);
    let ia = g.u16s(&idx, "SCALAR", 72);
    let ja = g.u16s(&jnts, "VEC4", 16);
    let wa = g.f32s(&wts, "VEC4", 16, None);

    let mut ibms = Vec::new();
    ibms.extend_from_slice(&mat4_trans([0.0, -1.0, 0.0]));
    ibms.extend_from_slice(&mat4_trans([-0.2, -1.2, 0.0]));
    ibms.extend_from_slice(&mat4_trans([-0.4, -1.2, 0.0]));
    let ibma = g.f32s(&ibms, "MAT4", 3, None);

    // 11 frames at 10fps (t = 0.0 .. 1.0)
    let times: Vec<f32> = (0..=10).map(|f| f as f32 * 0.1).collect();
    let ta = g.f32s(&times, "SCALAR", 11, None);

    let mut bad_t = Vec::new();
    let mut bad_r = Vec::new();
    let mut ok_t = Vec::new();
    let mut ok_r = Vec::new();
    for f in 0..=10 {
        let jump_dx = if f >= 5 { 0.25 } else { 0.0 };
        let jump_ang = if f >= 5 { 60.0f32.to_radians() } else { 0.0 };
        bad_t.extend_from_slice(&[0.2 + jump_dx, 0.0, 0.0]);
        bad_r.extend_from_slice(&qz(jump_ang));

        let s_frac = f as f32 / 10.0;
        ok_t.extend_from_slice(&[0.15 * s_frac, 1.0, 0.0]);
        ok_r.extend_from_slice(&qz(20.0f32.to_radians() * s_frac));
    }
    let bad_ta = g.f32s(&bad_t, "VEC3", 11, None);
    let bad_ra = g.f32s(&bad_r, "VEC4", 11, None);
    let ok_ta = g.f32s(&ok_t, "VEC3", 11, None);
    let ok_ra = g.f32s(&ok_r, "VEC4", 11, None);

    let doc = format!(
        r#"{{
  "asset":{{"version":"2.0"}},
  "scene":0,
  "scenes":[{{"nodes":[0,3]}}],
  "nodes":[
    {{"name":"mixamorig:Hips","translation":[0,1.0,0],"children":[1]}},
    {{"name":"mixamorig:LeftForeArm","translation":[0.2,0.2,0],"children":[2]}},
    {{"name":"mixamorig:LeftHand","translation":[0.2,0.0,0]}},
    {{"name":"BodyMesh","mesh":0,"skin":0}}
  ],
  "skins":[{{"joints":[0,1,2],"inverseBindMatrices":{ibma}}}],
  "buffers":[{{"byteLength":{}}}],
  "bufferViews":[{}],
  "accessors":[{}],
  "meshes":[{{"primitives":[{{"attributes":{{"POSITION":{pa},"NORMAL":{na},"JOINTS_0":{ja},"WEIGHTS_0":{wa}}},"indices":{ia}}}]}}],
  "animations":[
    {{
      "name":"BadJump",
      "samplers":[
        {{"input":{ta},"interpolation":"STEP","output":{bad_ta}}},
        {{"input":{ta},"interpolation":"STEP","output":{bad_ra}}}
      ],
      "channels":[
        {{"sampler":0,"target":{{"node":2,"path":"translation"}}}},
        {{"sampler":1,"target":{{"node":1,"path":"rotation"}}}}
      ]
    }},
    {{
      "name":"Smooth",
      "samplers":[
        {{"input":{ta},"interpolation":"LINEAR","output":{ok_ta}}},
        {{"input":{ta},"interpolation":"LINEAR","output":{ok_ra}}}
      ],
      "channels":[
        {{"sampler":0,"target":{{"node":0,"path":"translation"}}}},
        {{"sampler":1,"target":{{"node":1,"path":"rotation"}}}}
      ]
    }}
  ]
}}"#,
        g.bin.len(),
        g.bvs.join(","),
        g.accs.join(",")
    );
    fs::write(path, build_glb(&doc, &g.bin)).unwrap();
}

#[test]
fn score_frame_jumps_and_provenance_match_shot() {
    let tmp = TempDir::new("score_jumps_prov");
    let glb = tmp.path().join("actor.glb");
    build_two_clip_arm_glb(&glb);
    let mpath = esc_path(&glb);

    let bad_advisory = run_json(&format!(
        r#"{{
            "op":"score","model":"{mpath}","clip":"BadJump","fps":10,
            "jump_checks":{{"max_pos_cm":10.0,"max_rot_deg":25.0}},
            "camera_keys":[
                {{"frame":0,"pos":[0,1,4],"target":[0,1,0],"curve":"step"}},
                {{"frame":5,"pos":[35,12,-40],"target":[0,1,0],"curve":"step"}}
            ]
        }}"#
    ));
    let bad_res = parse_result(&bad_advisory);
    assert_eq!(bad_res.get("status").as_str(), "fail");
    let fj = bad_res.get("detail").get("frame_jumps");
    assert!(fj.get("max_pos_step_cm").get("value").as_f64() >= 24.0);
    assert_eq!(fj.get("max_pos_step_cm").get("frame").as_f64() as usize, 5);
    assert!(fj.get("max_rot_step_deg").get("value").as_f64() >= 59.0);
    assert!(fj.get("hands").get("left").get("value").as_f64() >= 24.0);

    let bad_gate = parse_result(&run_json(&format!(
        r#"{{
            "op":"score","model":"{mpath}","clip":"BadJump","fps":10,"output_mode":"gate",
            "jump_checks":{{"max_pos_cm":10.0,"max_rot_deg":25.0}}
        }}"#
    )));
    assert_eq!(bad_gate.get("status").as_str(), "FAIL");
    let fails = bad_gate.get("failures").as_arr();
    assert!(
        fails
            .iter()
            .any(|f| f.get("metric").as_str() == "frame_jump_pos_cm"),
        "{bad_gate:?}"
    );
    assert!(
        fails
            .iter()
            .any(|f| f.get("metric").as_str() == "frame_jump_rot_deg"),
        "{bad_gate:?}"
    );

    let smooth_gate = parse_result(&run_json(&format!(
        r#"{{
            "op":"score","model":"{mpath}","clip":"Smooth","fps":10,"output_mode":"gate",
            "jump_checks":{{"max_pos_cm":10.0,"max_rot_deg":25.0}},
            "thresholds":{{"foot_slide_cm":null,"floor_penetration_cm":null,"fall":null,"floating":null,"com_drift":null,"popping":null}}
        }}"#
    )));
    assert_eq!(
        smooth_gate.get("status").as_str(),
        "PASS",
        "{smooth_gate:?}"
    );

    let smooth_adv = parse_result(&run_json(&format!(
        r#"{{
            "op":"score","model":"{mpath}","clip":"Smooth","fps":10,
            "jump_checks":{{"max_pos_cm":10.0,"max_rot_deg":25.0}}
        }}"#
    )));
    let score_sha = smooth_adv
        .get("provenance")
        .get("model_sha256")
        .as_str()
        .to_owned();
    assert_eq!(score_sha.len(), 64);
    assert_eq!(
        smooth_gate.get("provenance").get("model_sha256").as_str(),
        score_sha
    );

    let plain_gate_raw = run_json(&format!(
        r#"{{
            "op":"score","model":"{mpath}","clip":"Smooth","fps":10,"output_mode":"gate",
            "thresholds":{{"foot_slide_cm":null,"floor_penetration_cm":null,"fall":null,"floating":null,"com_drift":null,"popping":null}}
        }}"#
    ));
    let plain_gate = parse_result(&plain_gate_raw);
    assert_eq!(plain_gate.get("status").as_str(), "PASS");
    assert_eq!(*plain_gate.get("provenance"), Val::Null);
    assert!(
        result_slice(&plain_gate_raw).len() <= 200,
        "plain gate PASS exceeded 200 bytes: {plain_gate_raw}"
    );

    let shot_png = tmp.path().join("shot.png");
    let shot_res = parse_result(&run_json(&format!(
        r#"{{
            "op":"shot","model":"{mpath}","clip":"Smooth","renderer":"cpu",
            "frame":0,"fps":10,"width":64,"height":64,"output":"{}"
        }}"#,
        esc_path(&shot_png)
    )));
    let shot_actor = &shot_res.get("provenance").get("actors").as_arr()[0];
    assert_eq!(shot_actor.get("model_sha256").as_str(), score_sha);
    assert_eq!(shot_actor.get("clip").as_str(), "Smooth");

    // Fail-before-render gate in `batch`: BadJump aborts before rendering blocked_out.png
    let blocked_png = tmp.path().join("blocked_out.png");
    let batch_out = run_cli(
        &["batch", "--standalone", "--cpu-pct", "100", "--json", "-"],
        Some(&format!(
            r#"{{
                "op":"batch",
                "steps":[
                    {{"id":"qa","job":{{"op":"score","model":"{mpath}","clip":"BadJump","fps":10,"output_mode":"gate","jump_checks":{{"max_pos_cm":10,"max_rot_deg":25}}}}}},
                    {{"id":"render","only_if_pass":"qa","job":{{"op":"shot","model":"{mpath}","clip":"BadJump","renderer":"cpu","frame":0,"width":64,"height":64,"output":"{}"}}}}
                ]
            }}"#,
            esc_path(&blocked_png)
        )),
        None,
    );
    let _batch_stdout = String::from_utf8_lossy(&batch_out.stdout);
    assert!(
        !blocked_png.exists(),
        "render must not run when QA gate fails"
    );
}

#[test]
fn score_support_checks_handoff_and_head_aabb_vs_surface_clearance() {
    let tmp = TempDir::new("score_support_handoff");
    let actor_glb = tmp.path().join("climber.glb");

    let mut g = Gltf {
        bin: Vec::new(),
        bvs: Vec::new(),
        accs: Vec::new(),
    };
    // Joint 0: Hips, Joint 1: LeftFoot [-0.25..0.05 x, 0..0.04 y], Joint 2: RightFoot [0.05..0.25 x, 0.28..0.32 y], Joint 3: Head [-0.1..0.1 x, 1.4..1.6 y, -0.1..0.1 z]
    let (lp, ln, li, _, _) = closed_box_data([-0.25, 0.0, -0.08], [-0.05, 0.04, 0.08]);
    let (rp, rn, ri, _, _) = closed_box_data([0.05, 0.28, -0.08], [0.25, 0.32, 0.08]);
    let (hp, hn, hi, _, _) = closed_box_data([-0.10, 1.40, -0.10], [0.10, 1.60, 0.10]);

    let mut pos = lp;
    pos.extend_from_slice(&rp);
    pos.extend_from_slice(&hp);
    let mut nrm = ln;
    nrm.extend_from_slice(&rn);
    nrm.extend_from_slice(&hn);
    let mut idx = li;
    idx.extend(ri.into_iter().map(|i| i + 8));
    idx.extend(hi.into_iter().map(|i| i + 16));

    let mut jnts = Vec::new();
    let mut wts = Vec::new();
    for v in 0..24 {
        let j = match v {
            0..=7 => 1u16,
            8..=15 => 2u16,
            _ => 3u16,
        };
        jnts.extend_from_slice(&[j, 0, 0, 0]);
        wts.extend_from_slice(&[1.0f32, 0.0, 0.0, 0.0]);
    }
    let pa = g.f32s(
        &pos,
        "VEC3",
        24,
        Some(([-0.25, 0.0, -0.10], [0.25, 1.60, 0.10])),
    );
    let na = g.f32s(&nrm, "VEC3", 24, None);
    let ia = g.u16s(&idx, "SCALAR", 108);
    let ja = g.u16s(&jnts, "VEC4", 24);
    let wa = g.f32s(&wts, "VEC4", 24, None);

    let mut ibms = Vec::new();
    ibms.extend_from_slice(&mat4_trans([0.0, -1.0, 0.0]));
    ibms.extend_from_slice(&mat4_trans([0.15, -0.02, 0.0]));
    ibms.extend_from_slice(&mat4_trans([-0.15, -0.30, 0.0]));
    ibms.extend_from_slice(&mat4_trans([0.0, -1.50, 0.0]));
    let ibma = g.f32s(&ibms, "MAT4", 4, None);

    // 10 frames (0..=9 @ 10fps):
    // LeftFoot sits at dy=0.0 for frames 0..=6, lifts +0.25m at frame 7..=9 -> liftoff = 7
    // RightFoot starts high (+0.25m) for frames 0..=3, touches rung 1 at frame 4..=9 -> first_contact = 4
    // Expected handoff: next_contact=4, prev_liftoff=7, overlap=3, double_airborne=0
    let times: Vec<f32> = (0..=9).map(|f| f as f32 * 0.1).collect();
    let ta = g.f32s(&times, "SCALAR", 10, None);
    let mut lt = Vec::new();
    let mut rt = Vec::new();
    for f in 0..=9 {
        let l_dy = if f >= 7 { 0.25 } else { 0.0 };
        let r_dy = if f < 4 { 0.25 } else { 0.0 };
        lt.extend_from_slice(&[-0.15, -0.98 + l_dy, 0.0]);
        rt.extend_from_slice(&[0.15, -0.70 + r_dy, 0.0]);
    }
    let lta = g.f32s(&lt, "VEC3", 10, None);
    let rta = g.f32s(&rt, "VEC3", 10, None);

    let doc = format!(
        r#"{{
  "asset":{{"version":"2.0"}},
  "scene":0,
  "scenes":[{{"nodes":[0,4]}}],
  "nodes":[
    {{"name":"mixamorig:Hips","translation":[0,1.0,0],"children":[1,2,3]}},
    {{"name":"mixamorig:LeftFoot","translation":[-0.15,-0.98,0]}},
    {{"name":"mixamorig:RightFoot","translation":[0.15,-0.70,0]}},
    {{"name":"mixamorig:Head","translation":[0,0.50,0]}},
    {{"name":"BodyMesh","mesh":0,"skin":0}}
  ],
  "skins":[{{"joints":[0,1,2,3],"inverseBindMatrices":{ibma}}}],
  "buffers":[{{"byteLength":{}}}],
  "bufferViews":[{}],
  "accessors":[{}],
  "meshes":[{{"primitives":[{{"attributes":{{"POSITION":{pa},"NORMAL":{na},"JOINTS_0":{ja},"WEIGHTS_0":{wa}}},"indices":{ia}}}]}}],
  "animations":[{{
    "name":"Climb",
    "samplers":[
      {{"input":{ta},"interpolation":"STEP","output":{lta}}},
      {{"input":{ta},"interpolation":"STEP","output":{rta}}}
    ],
    "channels":[
      {{"sampler":0,"target":{{"node":1,"path":"translation"}}}},
      {{"sampler":1,"target":{{"node":2,"path":"translation"}}}}
    ]
  }}]
}}"#,
        g.bin.len(),
        g.bvs.join(","),
        g.accs.join(",")
    );
    fs::write(&actor_glb, build_glb(&doc, &g.bin)).unwrap();

    // External L-shaped partition wall whose combined AABB overlaps the head [-0.1..0.1, 1.4..1.6, -0.1..0.1]
    // while actual geometry stays >= 150mm away!
    let set_glb = tmp.path().join("partition.glb");
    let mut sb = SceneGlbBuilder::new();
    let wall_mat = PbrMat::new("wall", [0.6, 0.6, 0.6], 0.0, 0.8);
    sb.add_box([0.0, 1.5, -0.275], [1.0, 1.0, 0.05], &wall_mat);
    sb.add_box([0.0, 1.9, 0.0], [1.0, 0.2, 0.50], &wall_mat);
    fs::write(&set_glb, sb.build()).unwrap();

    let out = parse_result(&run_json(&format!(
        r#"{{
            "op":"score","model":"{}","clip":"Climb","fps":10,
            "support_checks":[
                {{"label":"foot_l_rung0","part":"left_foot","mode":"contact","tolerance_mm":5.0,"target":{{"box":{{"min":[-0.30,-0.05,-0.20],"max":[-0.02,0.005,0.20]}}}}}},
                {{"label":"foot_r_rung1","part":"right_foot","mode":"contact","tolerance_mm":5.0,"target":{{"box":{{"min":[0.02,0.24,-0.20],"max":[0.30,0.285,0.20]}}}}}},
                {{"label":"head_partition","part":"head","mode":"clearance","tolerance_mm":5.0,"target":{{"external":{{"model":"{}"}}}}}}
            ]
        }}"#,
        esc_path(&actor_glb),
        esc_path(&set_glb)
    )));

    let handoffs = out.get("support_handoffs").as_arr();
    assert_eq!(handoffs.len(), 1, "{out:?}");
    assert_eq!(handoffs[0].get("next_contact_frame").as_f64() as usize, 4);
    assert_eq!(handoffs[0].get("prev_liftoff_frame").as_f64() as usize, 7);
    assert_eq!(handoffs[0].get("overlap_frames").as_f64() as usize, 3);
    assert_eq!(
        handoffs[0].get("double_airborne_frames").as_f64() as usize,
        0
    );

    let head = &out.get("support_checks").as_arr()[2];
    assert_eq!(head.get("status").as_str(), "PASS");
    assert!(head.get("max_aabb_overlap_mm").as_f64() > 50.0, "{head:?}");
    assert!(head.get("min_surface_gap_mm").as_f64() > 100.0, "{head:?}");
    assert_eq!(head.get("aabb_only_false_positive_frames").as_str(), "0-9");
    assert_eq!(head.get("clearance_failed_frames").as_str(), "");
}

#[test]
fn score_cloth_checks_settle_stretch_transition_and_seam_gap() {
    let tmp = TempDir::new("score_cloth_check");
    let cloth_glb = tmp.path().join("strap.glb");

    let mut g = Gltf {
        bin: Vec::new(),
        bvs: Vec::new(),
        accs: Vec::new(),
    };
    // Joint 0: StrapAnchor (fixed at origin), Joint 1: StrapPull (moves right at frame 6), Joint 2: TipRoot (moves farther -> opens seam!)
    // Mesh 0 ("Strap_Body"): triangle with vert 0 on joint 0 and right-edge verts 1,2 on joint 1
    let body_pos = [0.0f32, 0.0, 0.0, 0.5, 0.0, 0.0, 0.5, 0.2, 0.0];
    let body_nrm = [0.0f32, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0];
    let body_idx = [0u16, 1, 2];
    let body_jnts = [0u16, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0];
    let body_wts = [1.0f32, 0., 0., 0., 1., 0., 0., 0., 1., 0., 0., 0.];
    let bp = g.f32s(
        &body_pos,
        "VEC3",
        3,
        Some(([0.0, 0.0, 0.0], [0.5, 0.2, 0.0])),
    );
    let bn = g.f32s(&body_nrm, "VEC3", 3, None);
    let bi = g.u16s(&body_idx, "SCALAR", 3);
    let bj = g.u16s(&body_jnts, "VEC4", 3);
    let bw = g.f32s(&body_wts, "VEC4", 3, None);

    // Mesh 1 ("Strap_Tip"): triangle whose vert 0 meets Strap_Body's vert 1 at (0.5, 0.0, 0.0) in rest
    let tip_pos = [0.5f32, 0.0, 0.0, 0.7, 0.0, 0.0, 0.5, 0.2, 0.0];
    let tip_jnts = [2u16, 0, 0, 0, 2, 0, 0, 0, 2, 0, 0, 0];
    let tip_wts = [1.0f32, 0., 0., 0., 1., 0., 0., 0., 1., 0., 0., 0.];
    let tp = g.f32s(
        &tip_pos,
        "VEC3",
        3,
        Some(([0.5, 0.0, 0.0], [0.7, 0.2, 0.0])),
    );
    let tn = g.f32s(&body_nrm, "VEC3", 3, None);
    let ti = g.u16s(&body_idx, "SCALAR", 3);
    let tj = g.u16s(&tip_jnts, "VEC4", 3);
    let tw = g.f32s(&tip_wts, "VEC4", 3, None);

    let mut ibms = Vec::new();
    ibms.extend_from_slice(&mat4_trans([0.0, 0.0, 0.0]));
    ibms.extend_from_slice(&mat4_trans([-0.5, 0.0, 0.0]));
    ibms.extend_from_slice(&mat4_trans([-0.5, 0.0, 0.0]));
    let ibma = g.f32s(&ibms, "MAT4", 3, None);

    // 10 frames (0..=9 @ 24fps): stationary through frame 4 (settle at frame 3 -> speed 0),
    // at frame 6 joint 1 jumps +0.20m (stretch ~1.4x) and joint 2 jumps +0.26m (seam opens 60mm!).
    let times: Vec<f32> = (0..=9).map(|f| f as f32 / 24.0).collect();
    let ta = g.f32s(&times, "SCALAR", 10, None);
    let mut t1 = Vec::new();
    let mut t2 = Vec::new();
    for f in 0..=9 {
        let p1 = if f >= 6 { 0.70 } else { 0.50 };
        let p2 = if f >= 6 { 0.76 } else { 0.50 };
        t1.extend_from_slice(&[p1, 0.0, 0.0]);
        t2.extend_from_slice(&[p2, 0.0, 0.0]);
    }
    let t1a = g.f32s(&t1, "VEC3", 10, None);
    let t2a = g.f32s(&t2, "VEC3", 10, None);

    let doc = format!(
        r#"{{
  "asset":{{"version":"2.0"}},
  "scene":0,
  "scenes":[{{"nodes":[0,1,2,3,4]}}],
  "nodes":[
    {{"name":"StrapAnchor","translation":[0,0,0]}},
    {{"name":"StrapPull","translation":[0.5,0,0]}},
    {{"name":"TipRoot","translation":[0.5,0,0]}},
    {{"name":"Strap_Body","mesh":0,"skin":0}},
    {{"name":"Strap_Tip","mesh":1,"skin":0}}
  ],
  "skins":[{{"joints":[0,1,2],"inverseBindMatrices":{ibma}}}],
  "buffers":[{{"byteLength":{}}}],
  "bufferViews":[{}],
  "accessors":[{}],
  "meshes":[
    {{"primitives":[{{"attributes":{{"POSITION":{bp},"NORMAL":{bn},"JOINTS_0":{bj},"WEIGHTS_0":{bw}}},"indices":{bi}}}]}},
    {{"primitives":[{{"attributes":{{"POSITION":{tp},"NORMAL":{tn},"JOINTS_0":{tj},"WEIGHTS_0":{tw}}},"indices":{ti}}}]}}
  ],
  "animations":[{{
    "name":"Pull",
    "samplers":[
      {{"input":{ta},"interpolation":"STEP","output":{t1a}}},
      {{"input":{ta},"interpolation":"STEP","output":{t2a}}}
    ],
    "channels":[
      {{"sampler":0,"target":{{"node":1,"path":"translation"}}}},
      {{"sampler":1,"target":{{"node":2,"path":"translation"}}}}
    ]
  }}]
}}"#,
        g.bin.len(),
        g.bvs.join(","),
        g.accs.join(",")
    );
    fs::write(&cloth_glb, build_glb(&doc, &g.bin)).unwrap();

    let gate = parse_result(&run_json(&format!(
        r#"{{
            "op":"score","model":"{}","clip":"Pull","fps":24,"output_mode":"gate",
            "cloth_checks":[{{
                "label":"bag_strap",
                "meshes":["Strap_Body","Strap_Tip"],
                "baseline_frame":0,
                "settle_end_frame":3,
                "transition_frames":[6],
                "seam_meshes":["Strap_Body","Strap_Tip"],
                "seam_rest_max_mm":5.0,
                "max_stretch_ratio":1.15,
                "max_seam_gap_mm":10.0
            }}]
        }}"#,
        esc_path(&cloth_glb)
    )));
    assert_eq!(gate.get("status").as_str(), "FAIL", "{gate:?}");
    let row = &gate.get("cloth_checks").as_arr()[0];
    assert_eq!(row.get("status").as_str(), "FAIL");
    assert_eq!(row.get("settle_rms_speed_m_s").as_f64(), 0.0);
    assert!(row.get("max_edge_stretch_ratio").as_f64() > 1.35, "{row:?}");
    assert_eq!(row.get("max_edge_stretch_frame").as_f64() as usize, 6);
    assert!(
        row.get("transitions").as_arr()[0]
            .get("before_max_disp_mm")
            .as_f64()
            >= 200.0
    );
    let seam = row.get("seam");
    assert!(seam.get("seam_pair_count").as_f64() >= 2.0);
    assert_eq!(seam.get("rest_gap_mm").as_f64(), 0.0);
    assert!(seam.get("max_gap_mm").as_f64() > 50.0, "{seam:?}");
    assert_eq!(seam.get("max_gap_frame").as_f64() as usize, 6);
}

/// A lying body as boxes: hips, chest and head in a row along Z, the head's underside at y = 0.13
/// and the torso's at y = 0.3; one clip that keeps the pose.
fn write_sleeper(path: &std::path::Path) {
    let mut g = Gltf {
        bin: Vec::new(),
        bvs: Vec::new(),
        accs: Vec::new(),
    };
    let ibm: Vec<f32> = [[0.0, -0.4, 0.0], [0.0, -0.4, -0.3], [0.0, -0.4, -0.7]]
        .into_iter()
        .flat_map(mat4_trans)
        .collect();
    let ibm = g.f32s(&ibm, "MAT4", 3, None);
    let meshes = [
        g.mesh([-0.15, 0.3, -0.15], [0.15, 0.5, 0.15], Some(0)),
        g.mesh([-0.17, 0.3, 0.15], [0.17, 0.5, 0.6], Some(1)),
        g.mesh([-0.1, 0.13, 0.65], [0.1, 0.43, 0.85], Some(2)),
    ];
    let ta = g.f32s(&[0.0, 0.1, 0.2], "SCALAR", 3, None);
    let hips = g.f32s(
        &[0.0, 0.4, 0.0, 0.0, 0.4, 0.0, 0.0, 0.4, 0.0],
        "VEC3",
        3,
        None,
    );
    let doc = format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0,3,4,5]}}],
"nodes":[{{"name":"hips","translation":[0,0.4,0],"children":[1]}},
{{"name":"chest","translation":[0,0,0.3],"children":[2]}},
{{"name":"head","translation":[0,0,0.4]}},
{{"name":"s0","mesh":0,"skin":0}},{{"name":"s1","mesh":1,"skin":0}},{{"name":"s2","mesh":2,"skin":0}}],
"meshes":[{}],"skins":[{{"joints":[0,1,2],"inverseBindMatrices":{ibm}}}],
"animations":[{{"name":"Sleep","samplers":[{{"input":{ta},"output":{hips}}}],"channels":[{{"sampler":0,"target":{{"node":0,"path":"translation"}}}}]}}],
"accessors":[{}],"bufferViews":[{}],"buffers":[{{"byteLength":{}}}]}}"#,
        meshes.join(","),
        g.accs.join(","),
        g.bvs.join(","),
        g.bin.len()
    );
    fs::write(path, build_glb(&doc, &g.bin)).unwrap();
}

#[test]
fn support_checks_sign_a_closed_bed_and_leave_an_open_one_unmeasured() {
    let tmp = TempDir::new("score_support_signed");
    let body = tmp.path().join("sleeper.glb");
    write_sleeper(&body);
    // a bed whose top is at 0.4 m: the head hangs 270 mm into it, the torso 100 mm
    let mat = PbrMat::new("bed", [0.6, 0.6, 0.6], 0.0, 0.8);
    let bed = tmp.path().join("bed.glb");
    let mut sb = SceneGlbBuilder::new();
    sb.add_box([0.0, -0.1, 0.35], [2.0, 1.0, 3.0], &mat);
    fs::write(&bed, sb.build()).unwrap();
    // the same bed without its underside
    let open = tmp.path().join("open.glb");
    let quads = [
        [
            [-1.0, 0.4, -1.15],
            [-1.0, 0.4, 1.85],
            [1.0, 0.4, 1.85],
            [1.0, 0.4, -1.15],
        ],
        [
            [-1.0, -0.6, 1.85],
            [1.0, -0.6, 1.85],
            [1.0, 0.4, 1.85],
            [-1.0, 0.4, 1.85],
        ],
        [
            [1.0, -0.6, -1.15],
            [-1.0, -0.6, -1.15],
            [-1.0, 0.4, -1.15],
            [1.0, 0.4, -1.15],
        ],
        [
            [1.0, -0.6, 1.85],
            [1.0, -0.6, -1.15],
            [1.0, 0.4, -1.15],
            [1.0, 0.4, 1.85],
        ],
        [
            [-1.0, -0.6, -1.15],
            [-1.0, -0.6, 1.85],
            [-1.0, 0.4, 1.85],
            [-1.0, 0.4, -1.15],
        ],
    ];
    let mut g = Gltf {
        bin: Vec::new(),
        bvs: Vec::new(),
        accs: Vec::new(),
    };
    let pos: Vec<f32> = quads.iter().flatten().flatten().copied().collect();
    let idx: Vec<u16> = (0..5u16)
        .flat_map(|q| [0, 1, 2, 0, 2, 3].map(|i| q * 4 + i))
        .collect();
    let pa = g.f32s(
        &pos,
        "VEC3",
        20,
        Some(([-1.0, -0.6, -1.15], [1.0, 0.4, 1.85])),
    );
    let ia = g.u16s(&idx, "SCALAR", 30);
    let doc = format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],"nodes":[{{"name":"bed","mesh":0}}],"meshes":[{{"primitives":[{{"attributes":{{"POSITION":{pa}}},"indices":{ia}}}]}}],"accessors":[{}],"bufferViews":[{}],"buffers":[{{"byteLength":{}}}]}}"#,
        g.accs.join(","),
        g.bvs.join(","),
        g.bin.len()
    );
    fs::write(&open, build_glb(&doc, &g.bin)).unwrap();

    let score = |checks: &str| {
        parse_result(&run_json(&format!(
            r#"{{"op":"score","model":"{}","clip":"Sleep","fps":10,"support_checks":[{checks}]}}"#,
            esc_path(&body)
        )))
    };
    let check = |part: &str, mode: &str, model: &std::path::Path, extra: &str| {
        format!(
            r#"{{"part":"{part}","mode":"{mode}"{extra},"target":{{"external":{{"model":"{}"}}}}}}"#,
            esc_path(model)
        )
    };
    let req = r#","required":true"#;
    let out = score(
        &[
            check("head", "clearance", &bed, req),
            check("chest", "clearance", &bed, r#","max_gap_mm":120"#),
            check("chest", "contact", &bed, ""),
            check("head", "clearance", &open, ""),
            check("head", "contact", &open, ""),
        ]
        .join(","),
    );
    let rows = out.get("support_checks").as_arr();
    let mm = |r: &Val, k: &str| r.get(k).as_f64();
    // measured before the fix: PASS, min_surface_gap_mm 30 (the head's top edge), penetration 0
    let head = &rows[0];
    assert_eq!(head.get("status").as_str(), "FAIL", "{head:?}");
    assert!(
        (mm(head, "max_surface_penetration_mm") - 270.0).abs() < 0.5,
        "{head:?}"
    );
    assert_eq!(head.get("clearance_failed_frames").as_str(), "0-2");
    assert_eq!(head.get("aabb_only_false_positive_frames").as_str(), "");
    // the chest role is the chest alone: the head below it would make this 270
    let chest = &rows[1];
    assert_eq!(chest.get("part").as_str(), "chest");
    assert!(
        (mm(chest, "max_surface_penetration_mm") - 100.0).abs() < 0.5,
        "{chest:?}"
    );
    assert_eq!(chest.get("status").as_str(), "PASS", "{chest:?}");
    assert!(
        (mm(&rows[2], "min_gap_mm") + 100.0).abs() < 0.5,
        "{:?}",
        rows[2]
    );
    assert_eq!(rows[2].get("status").as_str(), "PASS");
    // no underside, no inside: a distance, but neither a depth nor a verdict
    for r in &rows[3..5] {
        assert_eq!(r.get("status").as_str(), "UNMEASURED", "{r:?}");
        assert_eq!(r.get("open_surface_frames").as_str(), "0-2");
        assert_eq!(r.get("unmeasured_frames").as_str(), "0-2");
    }
    assert_eq!(rows[3].get("max_surface_penetration_mm"), &Val::Null);
    assert_eq!(out.get("status").as_str(), "fail", "{out:?}");

    // a required check that cannot be measured is not a pass either
    let out = score(&check("head", "clearance", &open, req));
    assert_eq!(out.get("status").as_str(), "fail", "{out:?}");
}
