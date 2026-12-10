mod common;
use common::glb::{Gltf, append_box_bone, build_glb, mat4_trans};
use common::json::Val;
use common::{TempDir, run_cli_parsed};
use std::{fs, path::Path};

/// `rig.glb` standing still: pelvis, chest and two feet on y = 0, one closed skinned box per
/// joint, plus a 30-frame clip `Still` (made by clip-edit) that holds the rest pose. No apparel,
/// joint limits or timing config.
fn still_rig(dir: &Path) {
    let joints_world = [
        [0.0f32, 0.9, 0.0],
        [0.0, 1.3, 0.0],
        [0.12, 0.0, 0.0],
        [-0.12, 0.0, 0.0],
    ];
    let boxes = [
        ([-0.18f32, 0.75, -0.12], [0.18, 1.1, 0.12]),
        ([-0.2, 1.1, -0.12], [0.2, 1.5, 0.12]),
        ([0.06, 0.0, -0.06], [0.18, 0.1, 0.14]),
        ([-0.18, 0.0, -0.06], [-0.06, 0.1, 0.14]),
    ];
    let (mut verts, mut joints, mut weights, mut tris) = (vec![], vec![], vec![], vec![]);
    for (k, (lo, hi)) in boxes.into_iter().enumerate() {
        append_box_bone(&mut verts, &mut joints, &mut weights, &mut tris, lo, hi, k as u8);
    }
    let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
    for p in &verts {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    let mut g = Gltf {
        bin: vec![],
        bvs: vec![],
        accs: vec![],
    };
    let flat_pos: Vec<f32> = verts.iter().flatten().copied().collect();
    let pos = g.f32s(&flat_pos, "VEC3", verts.len(), Some((lo, hi)));
    let flat_jnt: Vec<u16> = joints.iter().flatten().map(|&j| j as u16).collect();
    let jnt = g.u16s(&flat_jnt, "VEC4", joints.len());
    let flat_wgt: Vec<f32> = weights.iter().flatten().copied().collect();
    let wgt = g.f32s(&flat_wgt, "VEC4", weights.len(), None);
    let flat_idx: Vec<u16> = tris.iter().flatten().copied().collect();
    let idx = g.u16s(&flat_idx, "SCALAR", flat_idx.len());
    let flat_ibm: Vec<f32> = joints_world
        .iter()
        .flat_map(|t| mat4_trans([-t[0], -t[1], -t[2]]))
        .collect();
    let ibm = g.f32s(&flat_ibm, "MAT4", joints_world.len(), None);
    let doc = format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0,4]}}],
"nodes":[
 {{"name":"pelvis","translation":[0,0.9,0],"children":[1,2,3]}},
 {{"name":"chest","translation":[0,0.4,0]}},
 {{"name":"foot.L","translation":[0.12,-0.9,0]}},
 {{"name":"foot.R","translation":[-0.12,-0.9,0]}},
 {{"name":"Body","mesh":0,"skin":0}}],
"meshes":[{{"primitives":[{{"attributes":{{"POSITION":{pos},"JOINTS_0":{jnt},"WEIGHTS_0":{wgt}}},"indices":{idx}}}]}}],
"skins":[{{"joints":[0,1,2,3],"inverseBindMatrices":{ibm}}}],
"buffers":[{{"byteLength":{}}}],"bufferViews":[{}],"accessors":[{}]}}"#,
        g.bin.len(),
        g.bvs.join(","),
        g.accs.join(",")
    );
    fs::write(dir.join("rig.glb"), build_glb(&doc, &g.bin)).unwrap();
    run_cli_parsed(
        dir,
        Some(1),
        r#"{"op":"clip-edit","model":"rig.glb","clip":"Still","output":"still.glb","frames":30,"fps":30,
        "keyposes":[{"frame":0,"root_offset":[0,0,0]},{"frame":29,"root_offset":[0,0,0]}]}"#,
    );
}

fn score(dir: &Path, extra: &str) -> (String, Val) {
    let (raw, res) = run_cli_parsed(
        dir,
        Some(1),
        &format!(r#"{{"op":"score","model":"still.glb","clip":"Still","fps":30{extra}}}"#),
    );
    (raw, res.get("result").clone())
}

fn names(list: &Val) -> Vec<&str> {
    list.as_arr_or_empty().iter().map(Val::as_str).collect()
}

/// Every jitter frame value (0 on a still clip) is above warn -1 and below fail 1e6.
const JITTER_WARNS: &str = r#","thresholds":{"jitter_m_s2":{"warn":-1,"fail":1000000}}"#;

#[test]
fn a_clip_without_apparel_or_limits_passes_and_lists_what_was_not_measured() {
    let tmp = TempDir::new("thin_q1_unmeasured");
    still_rig(tmp.path());
    let (raw, r) = score(tmp.path(), "");
    assert_eq!(r.get("status").as_str(), "pass", "{raw}");
    let unmeasured = names(r.get("unmeasured"));
    for metric in ["apparel_penetration_cm", "joint_limit_excess_deg"] {
        assert!(unmeasured.contains(&metric), "{metric} not listed: {raw}");
        assert_eq!(
            r.get("metrics").get(metric).get("status").as_str(),
            "unmeasured",
            "{raw}"
        );
    }
    // the floor the clip was measured against: its lowest point at frame 0, along +Y
    assert!(r.get("floor_height").as_f64().abs() < 1e-3, "{raw}");
    let up: Vec<f64> = r.get("up_axis").as_arr().iter().map(Val::as_f64).collect();
    assert!((up[1] - 1.0).abs() < 1e-6, "{raw}");
}

#[test]
fn a_partial_thresholds_override_changes_only_its_metric() {
    let tmp = TempDir::new("thin_q1_override");
    still_rig(tmp.path());
    let (_, base) = score(tmp.path(), "");
    let (raw, r) = score(tmp.path(), JITTER_WARNS);
    assert_eq!(r.get("status").as_str(), "warn", "{raw}");
    let jitter = r.get("metrics").get("jitter_m_s2");
    assert_eq!(jitter.get("status").as_str(), "warn", "{raw}");
    assert_eq!(jitter.get("threshold").get("warn").as_f64(), -1.0);
    for metric in ["floor_penetration_cm", "bone_length_change_pct", "fall"] {
        let (a, b) = (base.get("metrics").get(metric), r.get("metrics").get(metric));
        assert_eq!(a.get("threshold"), b.get("threshold"), "{metric} built-in bound: {raw}");
        assert_eq!(b.get("status").as_str(), "pass", "{metric}: {raw}");
    }

    // a null entry turns the metric's rating off; it is listed, and never changes the verdict
    let (raw, off) = score(
        tmp.path(),
        r#","thresholds":{"jitter_m_s2":null,"bone_length_change_pct":{"warn":5,"fail":10}}"#,
    );
    assert_eq!(off.get("status").as_str(), "pass", "{raw}");
    assert_eq!(
        off.get("metrics").get("jitter_m_s2").get("status").as_str(),
        "unrated",
        "{raw}"
    );
    assert_eq!(names(off.get("unrated")), ["jitter_m_s2"], "{raw}");
}

#[test]
fn advisory_and_gate_give_the_same_verdict() {
    let tmp = TempDir::new("thin_q1_modes");
    still_rig(tmp.path());
    for (extra, advisory, gate) in [("", "pass", "PASS"), (JITTER_WARNS, "warn", "WARN")] {
        let (raw, a) = score(tmp.path(), extra);
        assert_eq!(a.get("status").as_str(), advisory, "{raw}");
        let (raw, g) = score(tmp.path(), &format!(r#","output_mode":"gate"{extra}"#));
        assert_eq!(g.get("status").as_str(), gate, "{raw}");
    }
}
