mod common;
use common::glb::{Gltf, append_box_bone, build_glb, mat4_trans};
use common::json::Val;
use common::{TempDir, esc_path, run_cli_parsed};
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
        append_box_bone(
            &mut verts,
            &mut joints,
            &mut weights,
            &mut tris,
            lo,
            hi,
            k as u8,
        );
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

fn score_model(dir: &Path, model: &Path, clip: &str, extra: &str) -> (String, Val) {
    let (raw, res) = run_cli_parsed(
        dir,
        Some(1),
        &format!(
            r#"{{"op":"score","model":"{}","clip":"{clip}","fps":30{extra}}}"#,
            esc_path(model)
        ),
    );
    (raw, res.get("result").clone())
}

fn score(dir: &Path, extra: &str) -> (String, Val) {
    score_model(dir, Path::new("still.glb"), "Still", extra)
}

fn names(list: &Val) -> Vec<&str> {
    list.as_arr_or_empty().iter().map(Val::as_str).collect()
}

/// Every jitter frame value (0 on a still clip) is above warn -1 and below fail 1e6.
const JITTER_WARNS: &str = r#","thresholds":{"jitter_m_s2":{"warn":-1,"fail":1000000}}"#;

#[test]
fn score_tracks_the_sole_even_when_the_ankle_does_not_move() {
    let tmp = TempDir::new("sole_slide");
    still_rig(tmp.path());
    run_cli_parsed(
        tmp.path(),
        Some(1),
        r#"{"op":"clip-edit","model":"rig.glb","clip":"Pivot","output":"pivot.glb","fps":30,
        "keyposes":[{"frame":0},{"frame":1,"bone_rot_deg":{"foot.L":[0,90,0]}},
        {"frame":3,"bone_rot_deg":{"foot.L":[0,180,0]}}]}"#,
    );
    let (raw, result) = score_model(
        tmp.path(),
        Path::new("pivot.glb"),
        "Pivot",
        r#","config":{"feet":[{"bone":"foot.L","contacts":[true,true,false,true]},{"bone":"foot.R","contacts":[false,false,false,false]}]}"#,
    );
    let feet = result.get("detail").get("feet").as_arr();
    let sole = feet[0].get("sole");
    assert!(feet[0].get("slide").get("value").as_f64() < 1e-4, "{raw}");
    let expected = (2.0_f64 * (6.0 * 6.0 + 14.0 * 14.0)).sqrt();
    assert!(
        (sole.get("slide_cm").get("value").as_f64() - expected).abs() < 1e-3,
        "{raw}"
    );
    assert_eq!(sole.get("slide_cm").get("frame").as_f64(), 1.);
    assert_eq!(feet[1].get("sole"), &Val::Null);
}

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
    for metric in ["floor_penetration_cm", "bone_length_change_pct"] {
        let (a, b) = (
            base.get("metrics").get(metric),
            r.get("metrics").get(metric),
        );
        assert_eq!(
            a.get("threshold"),
            b.get("threshold"),
            "{metric} built-in bound: {raw}"
        );
        assert_eq!(b.get("status").as_str(), "pass", "{metric}: {raw}");
    }
    assert_eq!(
        r.get("metrics").get("fall").get("status").as_str(),
        "unrated",
        "{raw}"
    );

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
    let unrated = names(off.get("unrated"));
    assert!(unrated.contains(&"jitter_m_s2"), "{raw}");
    assert!(!unrated.contains(&"bone_length_change_pct"), "{raw}");
}

/// The detections a request does not name: measured and reported without a verdict in advisory
/// output, as when they were gate-only; named (or in the gate), they are rated.
#[test]
fn new_detections_are_rated_only_when_named_or_in_the_gate() {
    let tmp = TempDir::new("thin_q1_unnamed");
    still_rig(tmp.path());
    const NEW: [&str; 5] = [
        "mesh_penetration_cm",
        "fall",
        "popping",
        "floating",
        "com_drift",
    ];
    let (raw, r) = score(tmp.path(), "");
    assert_eq!(r.get("status").as_str(), "pass", "{raw}");
    for metric in NEW {
        let m = r.get("metrics").get(metric);
        assert_eq!(m.get("status").as_str(), "unrated", "{metric}: {raw}");
        assert_eq!(m.get("value").as_f64(), 0.0, "{metric}: {raw}");
    }
    assert!(
        NEW.iter().all(|k| names(r.get("unrated")).contains(k)),
        "{raw}"
    );
    // measured_metrics leaves out the detections without a thresholds entry, as before they were
    // measured (this clip has no not_applicable or null-entry metric)
    let rated = r
        .get("metrics")
        .as_obj()
        .values()
        .filter(|m| matches!(m.get("status").as_str(), "pass" | "warn" | "fail"));
    assert_eq!(
        r.get("measured_metrics").as_f64(),
        rated.count() as f64,
        "{raw}"
    );

    let (raw, named) = score(
        tmp.path(),
        r#","mesh_penetration":true,"thresholds":{"fall":{"warn":0,"fail":0}}"#,
    );
    for metric in ["mesh_penetration_cm", "fall"] {
        let m = named.get("metrics").get(metric);
        assert_eq!(m.get("status").as_str(), "pass", "{metric}: {raw}");
        assert_eq!(
            m.get("threshold").get("fail").as_f64(),
            0.0,
            "{metric}: {raw}"
        );
    }
    assert_eq!(
        named.get("metrics").get("popping").get("status").as_str(),
        "unrated",
        "{raw}"
    );

    let (raw, gate) = score(tmp.path(), r#","output_mode":"gate""#);
    assert_eq!(gate.get("status").as_str(), "PASS", "{raw}");
}

/// hero.glb (field test asset) idle: the baseline rated four metrics pass and listed five
/// unmeasured; its warn came only from unmeasured metrics, which no longer lower the status.
/// The 21 mesh penetrations it lists stay unrated without mesh_penetration or a threshold.
#[test]
fn hero_idle_keeps_the_baseline_verdicts() {
    let hero = Path::new("D:/utill/fieldtest/assets/hero.glb");
    if !hero.exists() {
        eprintln!("skipped: {} is not on this machine", hero.display());
        return;
    }
    let tmp = TempDir::new("thin_q1_hero");
    let (raw, r) = score_model(tmp.path(), hero, "idle", "");
    assert_eq!(r.get("status").as_str(), "pass", "{raw}");
    let status = |k: &str| r.get("metrics").get(k).get("status").as_str().to_owned();
    for k in [
        "bone_length_change_pct",
        "floor_penetration_cm",
        "foot_slide_cm",
        "jitter_m_s2",
    ] {
        assert_eq!(status(k), "pass", "{k}: {raw}");
    }
    for k in [
        "apparel_penetration_cm",
        "duration_error_pct",
        "hit_error_f",
        "joint_limit_excess_deg",
        "tell_hold_frames",
    ] {
        assert_eq!(status(k), "unmeasured", "{k}: {raw}");
    }
    for k in [
        "mesh_penetration_cm",
        "fall",
        "popping",
        "floating",
        "com_drift",
    ] {
        assert_eq!(status(k), "unrated", "{k}: {raw}");
    }
    assert_eq!(r.get("measured_metrics").as_f64(), 4.0, "{raw}");
    assert!(
        r.get("suggested_patches").as_arr_or_empty().is_empty(),
        "{raw}"
    );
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
