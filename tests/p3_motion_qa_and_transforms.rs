mod common;
use common::{
    TempDir,
    glb::{build_glb, closed_box_data, mat4_trans, push_f32, push_u16},
    json::{Val, parse_json},
    run_cli,
};
use std::{fs, path::Path};

const ONLY_PEN: &str = r#""thresholds":{"jitter_m_s2":null,"foot_slide_cm":null,"bone_length_change_pct":null,"joint_limit_excess_deg":null,"floor_penetration_cm":null,"apparel_penetration_cm":null,"grip_failed_frames":null,"fall":null,"popping":null,"floating":null,"com_drift":null}"#;

fn run_submit(dir: &Path, job_json: &str) -> (bool, String, Val) {
    let out = run_cli(
        &["submit", "--standalone", "--threads", "2", "--json", "-"],
        Some(job_json),
        Some(dir),
    );
    let stdout = String::from_utf8(out.stdout).unwrap();
    let parsed = parse_json(&stdout);
    (out.status.success(), stdout, parsed)
}

fn failure<'a>(g: &'a Val, metric: &str) -> Option<&'a Val> {
    match g.get("failures") {
        Val::Arr(items) => items.iter().find(|f| f.get("metric").as_str() == metric),
        _ => None,
    }
}

fn write_duplicate_bone_glb(path: &Path) {
    let mut bin = Vec::new();
    let (pos, nrm, idx, mn, mx) = closed_box_data([-0.1, -0.1, -0.1], [0.1, 0.1, 0.1]);
    let mut joints = Vec::new();
    let mut weights = Vec::new();
    for _ in 0..8 {
        joints.extend_from_slice(&[1u16, 0, 0, 0]);
        weights.extend_from_slice(&[1.0f32, 0.0, 0.0, 0.0]);
    }
    let mut ibms = Vec::new();
    ibms.extend_from_slice(&mat4_trans([0.0, -1.0, 0.0]));
    ibms.extend_from_slice(&mat4_trans([-0.2, -1.2, 0.0]));
    ibms.extend_from_slice(&mat4_trans([0.2, -1.2, 0.0]));

    let mut morph_pos = Vec::new();
    for _ in 0..8 {
        morph_pos.extend_from_slice(&[0.0f32, 0.05, 0.0]);
    }
    let times: Vec<f32> = vec![0.0, 0.1, 0.2];
    let arm_t: Vec<f32> = vec![0.2, 0.2, 0.0, 0.2, 0.2, 0.0, 0.2, 0.2, 0.0];

    let bvs = [
        push_f32(&mut bin, &pos),
        push_f32(&mut bin, &nrm),
        push_u16(&mut bin, &idx),
        push_u16(&mut bin, &joints),
        push_f32(&mut bin, &weights),
        push_f32(&mut bin, &ibms),
        push_f32(&mut bin, &morph_pos),
        push_f32(&mut bin, &times),
        push_f32(&mut bin, &arm_t),
    ];
    let bv_json: Vec<String> = bvs
        .iter()
        .map(|&(o, l)| format!(r#"{{"buffer":0,"byteOffset":{o},"byteLength":{l}}}"#))
        .collect();
    let doc = format!(
        r#"{{
  "asset":{{"version":"2.0"}},
  "scene":0,
  "scenes":[{{"nodes":[0,3,4]}}],
  "nodes":[
    {{"name":"Hips","translation":[0,1,0],"children":[1,2]}},
    {{"name":"Arm","translation":[0.2,0.2,0]}},
    {{"name":"Arm","translation":[-0.2,0.2,0]}},
    {{"name":"Face","mesh":0,"skin":0}},
    {{"name":"Face","mesh":1,"translation":[0,1.5,0]}}
  ],
  "skins":[{{"joints":[0,1,2],"inverseBindMatrices":5}}],
  "buffers":[{{"byteLength":{}}}],
  "bufferViews":[{}],
  "accessors":[
    {{"bufferView":0,"componentType":5126,"count":8,"type":"VEC3","min":[{},{},{}],"max":[{},{},{}]}},
    {{"bufferView":1,"componentType":5126,"count":8,"type":"VEC3"}},
    {{"bufferView":2,"componentType":5123,"count":36,"type":"SCALAR"}},
    {{"bufferView":3,"componentType":5123,"count":8,"type":"VEC4"}},
    {{"bufferView":4,"componentType":5126,"count":8,"type":"VEC4"}},
    {{"bufferView":5,"componentType":5126,"count":3,"type":"MAT4"}},
    {{"bufferView":6,"componentType":5126,"count":8,"type":"VEC3","min":[0,0.05,0],"max":[0,0.05,0]}},
    {{"bufferView":7,"componentType":5126,"count":3,"type":"SCALAR","min":[0],"max":[0.2]}},
    {{"bufferView":8,"componentType":5126,"count":3,"type":"VEC3"}}
  ],
  "meshes":[
    {{"primitives":[{{"attributes":{{"POSITION":0,"NORMAL":1,"JOINTS_0":3,"WEIGHTS_0":4}},"indices":2,"targets":[{{"POSITION":6}}]}}]}},
    {{"primitives":[{{"attributes":{{"POSITION":0,"NORMAL":1}},"indices":2,"targets":[{{"POSITION":6}}]}}]}}
  ],
  "animations":[{{"name":"idle","samplers":[{{"input":7,"output":8,"interpolation":"LINEAR"}}],"channels":[{{"sampler":0,"target":{{"node":1,"path":"translation"}}}}]}}]
}}"#,
        bin.len(),
        bv_json.join(","),
        mn[0],
        mn[1],
        mn[2],
        mx[0],
        mx[1],
        mx[2],
    );
    fs::write(path, build_glb(&doc, &bin)).unwrap();
}

fn write_hand_dip_glb(path: &Path) {
    let mut bin = Vec::new();
    let (hp, hn, hi, h_min, h_max) = closed_box_data([-0.05, 1.05, -0.05], [0.05, 1.13, 0.05]);
    let mut hj = Vec::new();
    let mut hw = Vec::new();
    for _ in 0..8 {
        hj.extend_from_slice(&[0u16, 0, 0, 0]);
        hw.extend_from_slice(&[1.0f32, 0.0, 0.0, 0.0]);
    }
    let (bp, bn, bi, b_min, b_max) = closed_box_data([-0.25, 0.0, -0.25], [0.25, 1.00, 0.25]);
    let times: Vec<f32> = (0..=10).map(|f| f as f32 / 30.0).collect();
    let mut hand_t = Vec::with_capacity(11 * 3);
    for f in 0..=10 {
        let dip = if (4..=7).contains(&f) { -0.08 } else { 0.0 };
        hand_t.extend_from_slice(&[0.0, 1.09 + dip, 0.0]);
    }
    let bvs = [
        push_f32(&mut bin, &hp),
        push_f32(&mut bin, &hn),
        push_u16(&mut bin, &hi),
        push_u16(&mut bin, &hj),
        push_f32(&mut bin, &hw),
        push_f32(&mut bin, &mat4_trans([0.0, -1.09, 0.0])),
        push_f32(&mut bin, &bp),
        push_f32(&mut bin, &bn),
        push_u16(&mut bin, &bi),
        push_f32(&mut bin, &times),
        push_f32(&mut bin, &hand_t),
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
    {{"bufferView":9,"componentType":5126,"count":11,"type":"SCALAR","min":[0],"max":[{}]}},
    {{"bufferView":10,"componentType":5126,"count":11,"type":"VEC3"}}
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
        10.0f32 / 30.0,
    );
    fs::write(path, build_glb(&doc, &bin)).unwrap();
}

#[test]
fn duplicate_bone_names_round_trip_in_clip_edit_and_score() {
    let tmp = TempDir::new("p3_dup_bones");
    let dir = tmp.path();
    write_duplicate_bone_glb(&dir.join("dup.glb"));

    // Bare duplicate name reports #index guidance.
    let (ok, raw, parsed) = run_submit(
        dir,
        r#"{"op":"clip-edit","model":"dup.glb","source_clip":"idle","clip":"bad","output":"bad.glb","deltas":[{"bone":"Arm","rot_deg":[0,0,45],"from_frame":0,"to_frame":6}]}"#,
    );
    assert!(!ok, "expected ambiguity failure, got: {raw}");
    assert_eq!(
        parsed.get("error").as_str(),
        "ambiguous bone Arm (use #1 or #2)"
    );

    // Indexed bone and morph target references disambiguate cleanly.
    let (ok, raw, parsed) = run_submit(
        dir,
        r##"{"op":"clip-edit","model":"dup.glb","source_clip":"idle","clip":"edited","output":"edited.glb","fps":30,
            "deltas":[{"bone":"#1","rot_deg":[0,0,45],"from_frame":0,"to_frame":6}],
            "morph_keys":[
                {"node":"#3","target":0,"keys":[[0,0.0],[6,1.0]]},
                {"node":"#4","target":0,"keys":[[0,1.0],[6,0.0]]}
            ]}"##,
    );
    assert!(ok, "clip-edit failed: {raw}");
    let res = parsed.get("result");
    let applied: Vec<&str> = res
        .get("applied_edits")
        .as_arr()
        .iter()
        .map(Val::as_str)
        .collect();
    assert!(applied.contains(&"delta"));
    assert!(applied.contains(&"morph_keys"));
    assert!(res.get("stage_ms").get("source").as_f64() >= 0.0);
    assert!(res.get("stage_ms").get("export").as_f64() >= 0.0);

    // Score with #1/#2 limits and markers.
    let (ok, raw, parsed) = run_submit(
        dir,
        r##"{"op":"score","model":"edited.glb","clip":"edited","fps":30,
            "config":{"limits":[{"bone":"#1","max_deg":10},{"bone":"#2","max_deg":10}]},
            "markers":[{"bone":"#1","offset":[0,0,0]},{"bone":"#2","offset":[0,0,0]}]}"##,
    );
    assert!(ok, "score advisory failed: {raw}");
    let res = parsed.get("result");
    let limit_metric = res.get("metrics").get("joint_limit_excess_deg");
    assert!(
        matches!(limit_metric.get("status").as_str(), "warn" | "fail"),
        "expected #1 limit violation: {raw}"
    );
    let last_by_node = res.get("detail").get("joint_limit_last_frame_by_node");
    assert_eq!(last_by_node.get("#1").as_f64(), 6.0);
    assert_eq!(last_by_node.get("#2"), &Val::Null);

    // Gate mode stays <= 1,800 bytes and exits 0.
    let (ok, raw, parsed) = run_submit(
        dir,
        r##"{"op":"score","model":"edited.glb","clip":"edited","fps":30,"output_mode":"gate",
            "config":{"limits":[{"bone":"#1","max_deg":10},{"bone":"#2","max_deg":10}]},
            "markers":[{"bone":"#1","offset":[0,0,0]},{"bone":"#2","offset":[0,0,0]}]}"##,
    );
    assert!(ok, "score gate failed: {raw}");
    let gate_slice = common::json::result_slice(&raw);
    assert!(
        gate_slice.len() <= 1_800,
        "gate report exceeded 1800 bytes ({}): {gate_slice}",
        gate_slice.len()
    );
    assert!(
        matches!(parsed.get("result").get("status").as_str(), "WARN" | "FAIL"),
        "expected gate warn/fail: {raw}"
    );
}

#[test]
fn score_exemption_precedence_and_batch_allow_penetration() {
    let tmp = TempDir::new("p3_exemptions");
    let dir = tmp.path();
    write_hand_dip_glb(&dir.join("dip.glb"));

    // No exemption: gate fails mesh_penetration_cm with exit 0 and <= 1,800 B.
    let (ok, raw, parsed) = run_submit(
        dir,
        &format!(
            r#"{{"op":"score","model":"dip.glb","clip":"dip","fps":30,"output_mode":"gate",{ONLY_PEN}}}"#
        ),
    );
    assert!(ok, "score gate failed: {raw}");
    let gate = parsed.get("result");
    assert_eq!(gate.get("status").as_str(), "FAIL", "{raw}");
    assert!(failure(gate, "mesh_penetration_cm").is_some(), "{raw}");
    assert!(common::json::result_slice(&raw).len() <= 1_800);

    // config.allow_penetration = true waives mesh_penetration_cm.
    let (ok, raw, parsed) = run_submit(
        dir,
        &format!(
            r#"{{"op":"score","model":"dip.glb","clip":"dip","fps":30,"mesh_penetration":{{"enabled":true}},"config":{{"allow_penetration":true,"allow_fall":true}},{ONLY_PEN}}}"#
        ),
    );
    assert!(ok, "score advisory failed: {raw}");
    let metrics = parsed.get("result").get("metrics");
    assert_eq!(
        metrics.get("mesh_penetration_cm").get("status").as_str(),
        "not_applicable",
        "{raw}"
    );
    assert_eq!(
        metrics.get("mesh_penetration_cm").get("reason").as_str(),
        "allow_penetration"
    );
    assert_eq!(
        metrics.get("fall").get("status").as_str(),
        "not_applicable",
        "{raw}"
    );

    // Op-level allow_penetration = false and allow_fall = false override config = true.
    let (ok, raw, parsed) = run_submit(
        dir,
        &format!(
            r#"{{"op":"score","model":"dip.glb","clip":"dip","fps":30,"mesh_penetration":{{"enabled":true}},"allow_penetration":false,"allow_fall":false,"config":{{"allow_penetration":true,"allow_fall":true}},{ONLY_PEN}}}"#
        ),
    );
    assert!(ok, "score override failed: {raw}");
    let metrics = parsed.get("result").get("metrics");
    assert_eq!(
        metrics.get("mesh_penetration_cm").get("status").as_str(),
        "fail",
        "{raw}"
    );
    assert_ne!(
        metrics.get("fall").get("status").as_str(),
        "not_applicable",
        "{raw}"
    );

    // Batch action propagates config.allow_penetration onto synthesized score sidecar.
    let batch_job = format!(
        r#"{{"op":"batch","root_dir":"out","actions":[
            {{"name":"no_waive","version":"v1","output_mode":"gate","config":{{}},{ONLY_PEN},
              "steps":[{{"id":"edit","op":"clip-edit","model":"dip.glb","source_clip":"dip","clip":"dip","fps":30}}]}},
            {{"name":"waived","version":"v1","output_mode":"gate","config":{{"allow_penetration":true}},{ONLY_PEN},
              "steps":[{{"id":"edit","op":"clip-edit","model":"dip.glb","source_clip":"dip","clip":"dip","fps":30}}]}}
        ]}}"#
    );
    let (ok, raw, parsed) = run_submit(dir, &batch_job);
    assert!(ok, "batch failed: {raw}");
    let actions = parsed.get("result").get("actions").as_arr();
    for (action, expect_pen_fail) in [(&actions[0], true), (&actions[1], false)] {
        let score_row = action
            .get("steps")
            .as_arr()
            .iter()
            .find(|s| s.get("op").as_str() == "score")
            .expect("synthesized score step missing");
        let report_text = fs::read_to_string(score_row.get("product").as_str()).unwrap();
        assert!(
            report_text.len() <= 1_800,
            "batch gate report exceeded 1800 bytes: {report_text}"
        );
        let report = parse_json(&report_text);
        assert_eq!(
            failure(&report, "mesh_penetration_cm").is_some(),
            expect_pen_fail,
            "unexpected mesh_penetration_cm verdict in {report_text}"
        );
    }
}

#[test]
fn clip_edit_stage_ms_and_gate_parity() {
    let tmp = TempDir::new("p3_clip_edit_parity");
    let dir = tmp.path();
    write_hand_dip_glb(&dir.join("dip.glb"));

    let (ok, raw, parsed) = run_submit(
        dir,
        &format!(
            r##"{{"op":"clip-edit","model":"dip.glb","source_clip":"dip","clip":"dip_out","output":"dip_out.glb","fps":30,"verify_with_gate":true,"deltas":[{{"bone":"#0","rot_deg":[5,0,0],"from_frame":0,"to_frame":4}}],{ONLY_PEN}}}"##
        ),
    );
    assert!(ok, "clip-edit verify_with_gate failed: {raw}");
    let res = parsed.get("result");
    let stage_ms = res.get("stage_ms");
    assert!(stage_ms.get("source").as_f64() >= 0.0);
    assert!(stage_ms.get("export").as_f64() >= 0.0);
    assert!(stage_ms.get("gate").as_f64() >= 0.0);
    assert!(res.get("total_ms").as_f64() >= 0.0);
    assert!(
        res.get("applied_edits")
            .as_arr()
            .iter()
            .any(|v| v.as_str() == "delta")
    );
    assert!(matches!(res.get("warnings"), Val::Arr(_)));
    let gate = res.get("gate");
    assert_eq!(gate.get("status").as_str(), "FAIL", "{raw}");
    assert!(failure(gate, "mesh_penetration_cm").is_some(), "{raw}");
}
