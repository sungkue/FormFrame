mod common;
use common::glb::{Gltf, append_box_bone, build_glb};
use common::json::Val;
use common::{TempDir, run_cli_parsed};
use std::{fs, path::Path};

/// Writes `file`: one root joint chain from `joints` (name, parent index, world position)
/// skinned by one closed box per joint, no animation. `turned`: the chain hangs under an
/// `Armature` node turned -90 deg about X (a Z-up armature in a Y-up file), so every joint's
/// local axes differ from the world's; the world positions stay the same.
fn write_skinned(
    dir: &Path,
    file: &str,
    joints: &[(&str, Option<usize>, [f32; 3])],
    boxes: &[([f32; 3], [f32; 3])],
    turned: bool,
) {
    // world -> armature axes: the inverse of the Armature turn (x, y, z) -> (x, z, -y)
    let local = |v: [f32; 3]| if turned { [v[0], -v[2], v[1]] } else { v };
    let (mut verts, mut jnts, mut weights, mut tris) = (vec![], vec![], vec![], vec![]);
    for (k, &(lo, hi)) in boxes.iter().enumerate() {
        append_box_bone(
            &mut verts,
            &mut jnts,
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
    let flat_jnt: Vec<u16> = jnts.iter().flatten().map(|&j| j as u16).collect();
    let jnt = g.u16s(&flat_jnt, "VEC4", jnts.len());
    let flat_wgt: Vec<f32> = weights.iter().flatten().copied().collect();
    let wgt = g.f32s(&flat_wgt, "VEC4", weights.len(), None);
    let flat_idx: Vec<u16> = tris.iter().flatten().copied().collect();
    let idx = g.u16s(&flat_idx, "SCALAR", flat_idx.len());
    // inverse bind matrix: the joint's world turn undone, then its position
    let flat_ibm: Vec<f32> = joints
        .iter()
        .flat_map(|&(_, _, t)| {
            let (x, y, z, p) = (
                local([1., 0., 0.]),
                local([0., 1., 0.]),
                local([0., 0., 1.]),
                local(t),
            );
            [
                x[0], x[1], x[2], 0., y[0], y[1], y[2], 0., z[0], z[1], z[2], 0., -p[0], -p[1],
                -p[2], 1.,
            ]
        })
        .collect();
    let ibm = g.f32s(&flat_ibm, "MAT4", joints.len(), None);
    let nodes: Vec<String> = joints
        .iter()
        .enumerate()
        .map(|(i, &(name, parent, t))| {
            let p = parent.map_or([0.0; 3], |p| joints[p].2);
            let children: Vec<String> = (0..joints.len())
                .filter(|&c| joints[c].1 == Some(i))
                .map(|c| c.to_string())
                .collect();
            let d = local([t[0] - p[0], t[1] - p[1], t[2] - p[2]]);
            format!(
                r#"{{"name":"{name}","translation":[{},{},{}],"children":[{}]}}"#,
                d[0],
                d[1],
                d[2],
                children.join(",")
            )
        })
        .collect();
    let all: Vec<String> = (0..joints.len()).map(|i| i.to_string()).collect();
    let (body, armature) = (joints.len(), joints.len() + 1);
    let (roots, extra) = if turned {
        (
            armature,
            r#",{"name":"Armature","rotation":[-0.70710678,0,0,0.70710678],"children":[0]}"#,
        )
    } else {
        (0, "")
    };
    let doc = format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[{roots},{body}]}}],
"nodes":[{},{{"name":"Body","mesh":0,"skin":0}}{extra}],
"meshes":[{{"primitives":[{{"attributes":{{"POSITION":{pos},"JOINTS_0":{jnt},"WEIGHTS_0":{wgt}}},"indices":{idx}}}]}}],
"skins":[{{"joints":[{}],"inverseBindMatrices":{ibm}}}],
"buffers":[{{"byteLength":{}}}],"bufferViews":[{}],"accessors":[{}]}}"#,
        nodes.join(","),
        all.join(","),
        g.bin.len(),
        g.bvs.join(","),
        g.accs.join(",")
    );
    fs::write(dir.join(file), build_glb(&doc, &g.bin)).unwrap();
}

/// `rig.glb`: pelvis at (0, 0.9, 0) with a chest above it and two feet on y = 0.
fn write_rig(dir: &Path, turned: bool) {
    write_skinned(
        dir,
        "rig.glb",
        &[
            ("pelvis", None, [0.0, 0.9, 0.0]),
            ("chest", Some(0), [0.0, 1.3, 0.0]),
            ("foot.L", Some(0), [0.12, 0.0, 0.0]),
            ("foot.R", Some(0), [-0.12, 0.0, 0.0]),
        ],
        &[
            ([-0.18, 0.75, -0.12], [0.18, 1.1, 0.12]),
            ([-0.2, 1.1, -0.12], [0.2, 1.5, 0.12]),
            ([0.06, 0.0, -0.06], [0.18, 0.1, 0.14]),
            ([-0.18, 0.0, -0.06], [-0.06, 0.1, 0.14]),
        ],
        turned,
    );
}

/// A clip-edit clip of rig.glb whose root holds `offset` (m, world) from frame `from` on.
fn offset_clip(dir: &Path, clip: &str, from: usize, offset: f64, extra: &str) -> Val {
    let (_, res) = run_cli_parsed(
        dir,
        Some(1),
        &format!(
            r#"{{"op":"clip-edit","model":"rig.glb","clip":"{clip}","output":"{clip}.glb","frames":41,"fps":30,
            "keyposes":[{{"frame":0,"root_offset":[0,0,0]}},{{"frame":{from},"root_offset":[0,{offset},0]}},{{"frame":40,"root_offset":[0,{offset},0]}}]{extra}}}"#
        ),
    );
    res.get("result").clone()
}

fn score(dir: &Path, clip: &str, extra: &str) -> Val {
    let (_, res) = run_cli_parsed(
        dir,
        Some(1),
        &format!(r#"{{"op":"score","model":"{clip}.glb","clip":"{clip}","fps":30{extra}}}"#),
    );
    res.get("result").clone()
}

#[test]
fn floating_threshold_comes_from_the_request() {
    let tmp = TempDir::new("thin_q2_float");
    let dir = tmp.path();
    write_rig(dir, false);
    // rises 0.3 m by frame 10 and hovers there: no foot within 0.08 x height of the floor
    offset_clip(dir, "Hover", 10, 0.3, "");

    let com = |r: &Val| r.get("dynamics").get("com_support").clone();
    let default = com(&score(dir, "Hover", ""));
    assert!(default.get("floating_count").as_f64() >= 1.0, "{default:?}");
    let clearance = default.get("max_slow_airborne_clearance_m").as_f64();
    let height = default.get("reference_height_m").as_f64();
    assert!((clearance - 0.3).abs() < 0.02, "{default:?}");
    assert!((height - 1.6).abs() < 0.02, "{default:?}");

    // the same clip judged against a bound above clearance / height
    let ratio = clearance / height + 0.05;
    let loose = com(&score(
        dir,
        "Hover",
        &format!(r#","thresholds":{{"floating_height_ratio":{ratio}}}"#),
    ));
    assert_eq!(loose.get("floating_count").as_f64(), 0.0, "{loose:?}");
    assert_eq!(
        loose.get("max_slow_airborne_clearance_m").as_f64(),
        clearance
    );
}

#[test]
fn exempt_frame_ranges_and_mass_detail_are_reported() {
    let tmp = TempDir::new("thin_q2_exempt");
    let dir = tmp.path();
    write_rig(dir, false);
    offset_clip(dir, "Hover", 10, 0.3, "");

    // a margin past the old 0..=10 cap
    let r = score(
        dir,
        "Hover",
        r#","impact_frames":[20],"impact_margin_frames":12,"mass_detail":true,"mass_overrides_kg":{"chest":30}"#,
    );
    let kin = r.get("dynamics").get("kinematics");
    assert_eq!(kin.get("exempt_frames").as_str(), "8-32", "{kin:?}");
    assert_eq!(kin.get("exempt_frames_count").as_f64(), 25.0);
    let checks: Vec<&str> = kin
        .get("exempt_checks")
        .as_arr()
        .iter()
        .map(Val::as_str)
        .collect();
    for c in [
        "jerk_spikes",
        "fall_frames",
        "floating_frames",
        "drift_spans",
        "dash_lean",
    ] {
        assert!(checks.contains(&c), "{c} missing from {checks:?}");
    }

    let mass = r.get("dynamics").get("mass_summary");
    let segments = mass.get("segments").as_arr();
    assert_eq!(segments.len() as f64, mass.get("bone_count").as_f64());
    let chest = segments
        .iter()
        .find(|s| s.get("bone").as_str() == "chest")
        .expect("chest segment");
    assert_eq!(chest.get("mass_kg").as_f64(), 30.0);
}

#[test]
fn motion_diff_uses_an_explicit_floor_and_reports_an_assumed_one() {
    let tmp = TempDir::new("thin_q2_floor");
    let dir = tmp.path();
    write_rig(dir, false);
    // the whole character stands 0.5 m lower, on a floor at y = -0.5
    let penetration = |md: &Val| {
        md.get("warnings")
            .as_arr_or_empty()
            .iter()
            .any(|w| w.get("type").as_str() == "ground_penetration")
    };

    let assumed = offset_clip(dir, "Sunk", 1, -0.5, "");
    let md = assumed.get("motion_diff");
    assert_eq!(md.get("floor_source").as_str(), "assumed", "{md:?}");
    assert_eq!(md.get("floor_height_m").as_f64(), 0.0);
    assert!(penetration(md), "{md:?}");

    let given = offset_clip(dir, "SunkOnFloor", 1, -0.5, r#","floor_y":-0.5"#);
    let md = given.get("motion_diff");
    assert_eq!(md.get("floor_source").as_str(), "request", "{md:?}");
    assert_eq!(md.get("floor_height_m").as_f64(), -0.5);
    assert!(!penetration(md), "{md:?}");
}

/// A clip-edit clip of rig.glb with the pelvis (and the chest above it) held 0.5 m forward while
/// both feet stay planted: the CoM stands about 0.4 m ahead of the support polygon on every frame.
fn lean_clip(dir: &Path, clip: &str, extra: &str) -> Val {
    let (_, res) = run_cli_parsed(
        dir,
        Some(1),
        &format!(
            r#"{{"op":"clip-edit","model":"rig.glb","clip":"{clip}","output":"{clip}.glb","frames":41,"fps":30,
            "keyposes":[{{"frame":0}},{{"frame":40}}],
            "deltas":[{{"bone":"pelvis","from_frame":0,"to_frame":40,"trans":[0,0,0.5]}},
              {{"bone":"foot.L","from_frame":0,"to_frame":40,"trans":[0,0,-0.5]}},
              {{"bone":"foot.R","from_frame":0,"to_frame":40,"trans":[0,0,-0.5]}}]{extra}}}"#
        ),
    );
    res.get("result").get("motion_diff").clone()
}

#[test]
fn motion_diff_balance_is_measured_and_judged_only_on_a_given_bound() {
    let tmp = TempDir::new("thin_q2_balance");
    let dir = tmp.path();
    write_rig(dir, false);
    let types = |md: &Val| -> Vec<String> {
        md.get("warnings")
            .as_arr_or_empty()
            .iter()
            .map(|w| w.get("type").as_str().to_owned())
            .collect()
    };

    let md = lean_clip(dir, "Lean", "");
    let bal = md.get("balance");
    let supported = bal.get("frames_supported").as_f64();
    assert!(supported >= 40.0, "{bal:?}");
    for kind in ["com", "capture_point"] {
        // held still, so the capture point is the CoM
        assert_eq!(
            bal.get(kind).get("frames_outside").as_f64(),
            supported,
            "{bal:?}"
        );
        assert!(bal.get(kind).get("max_offset_m").as_f64() > 0.3, "{bal:?}");
    }
    assert!(
        !types(&md).contains(&"balance_instability".to_owned()),
        "{md:?}"
    );
    assert!(
        md.get("suggested_patches")
            .as_arr_or_empty()
            .iter()
            .all(|p| p.get("issue").as_str() != "com_support_drift"),
        "{md:?}"
    );
    // the pelvis is always reported; the planted feet did not move and the chest moves with the
    // pelvis, so neither takes a row
    let bones: Vec<&str> = md
        .get("bones")
        .as_arr()
        .iter()
        .map(|b| b.get("bone").as_str())
        .collect();
    assert_eq!(bones, ["pelvis"]);

    let judged = lean_clip(
        dir,
        "LeanJudged",
        r#","thresholds":{"balance_offset_m":0.12}"#,
    );
    assert!(
        types(&judged).contains(&"balance_instability".to_owned()),
        "{judged:?}"
    );
}

#[test]
fn support_polygon_spans_every_grounded_chain_end() {
    let tmp = TempDir::new("thin_q2_four");
    let dir = tmp.path();
    // a body over four ends on the floor: hind feet at z = -0.4, front hands at z = +0.4
    write_skinned(
        dir,
        "four.glb",
        &[
            ("pelvis", None, [0.0, 0.5, -0.2]),
            ("body_front", Some(0), [0.0, 0.5, 0.2]),
            ("foot.L", Some(0), [0.2, 0.0, -0.4]),
            ("foot.R", Some(0), [-0.2, 0.0, -0.4]),
            ("hand.L", Some(1), [0.2, 0.0, 0.4]),
            ("hand.R", Some(1), [-0.2, 0.0, 0.4]),
        ],
        &[
            ([-0.15, 0.4, -0.45], [0.15, 0.6, 0.0]),
            ([-0.15, 0.4, 0.0], [0.15, 0.6, 0.45]),
            ([0.16, 0.0, -0.44], [0.24, 0.08, -0.36]),
            ([-0.24, 0.0, -0.44], [-0.16, 0.08, -0.36]),
            ([0.16, 0.0, 0.36], [0.24, 0.08, 0.44]),
            ([-0.24, 0.0, 0.36], [-0.16, 0.08, 0.44]),
        ],
        false,
    );
    let _ = run_cli_parsed(
        dir,
        Some(1),
        r#"{"op":"clip-edit","model":"four.glb","clip":"Stand","output":"Stand.glb","frames":21,"fps":30,
        "keyposes":[{"frame":0},{"frame":20}]}"#,
    );
    let r = score(dir, "Stand", "")
        .get("dynamics")
        .get("com_support")
        .clone();
    // the centre of mass stands over the middle of the four contacts
    assert_eq!(r.get("max_support_margin_m").as_f64(), 0.0, "{r:?}");
    assert_eq!(r.get("drift_span_count").as_f64(), 0.0, "{r:?}");
}

/// The floating_root patch comes only when the request names a floating key, and its `trans` is
/// in the pelvis's parent frame, where clip-edit adds it: applied under an armature turned 90 deg,
/// it moves the pelvis down, not sideways.
#[test]
fn floating_patch_lowers_the_pelvis_under_a_turned_parent() {
    let tmp = TempDir::new("thin_q2_turned");
    let dir = tmp.path();
    write_rig(dir, true);
    offset_clip(dir, "Hover", 10, 0.3, "");
    let floating = |extra: &str| {
        score(dir, "Hover", extra)
            .get("suggested_patches")
            .as_arr_or_empty()
            .iter()
            .find(|p| p.get("issue").as_str() == "floating_root")
            .cloned()
    };
    assert!(floating("").is_none());
    let patch = floating(r#","thresholds":{"floating_height_ratio":0.08}"#).expect("floating_root");
    let delta = &patch.get("patch").get("deltas").as_arr()[0];
    let trans: Vec<f64> = delta
        .get("trans")
        .as_arr()
        .iter()
        .map(Val::as_f64)
        .collect();
    // world down (-Y) is armature -Z
    assert!(
        trans[0].abs() < 1e-3 && trans[1].abs() < 1e-3 && trans[2] < -0.1,
        "{patch:?}"
    );

    let (_, res) = run_cli_parsed(
        dir,
        Some(1),
        &format!(
            r#"{{"op":"clip-edit","model":"Hover.glb","source_clip":"Hover","clip":"Grounded","output":"Grounded.glb","fps":30,
            "deltas":[{{"bone":"{}","from_frame":{},"to_frame":{},"trans":[{},{},{}],"ease_in_f":2,"ease_out_f":2}}]}}"#,
            delta.get("bone").as_str(),
            delta.get("from_frame").as_f64(),
            delta.get("to_frame").as_f64(),
            trans[0],
            trans[1],
            trans[2]
        ),
    );
    let md = res.get("result").get("motion_diff");
    let pelvis = md
        .get("bones")
        .as_arr()
        .iter()
        .find(|b| b.get("bone").as_str() == "pelvis")
        .unwrap_or_else(|| panic!("pelvis not reported: {md:?}"));
    let d = pelvis.get("delta_m");
    assert!((d.get("up").as_f64() - trans[2]).abs() < 0.02, "{md:?}");
    assert!(
        d.get("fwd").as_f64().abs() < 0.02 && d.get("right").as_f64().abs() < 0.02,
        "{md:?}"
    );
}

/// motion_diff on a Z-up rig (up_axis 2): forward comes from the toes in the ground plane, so a
/// hand moved 0.4 m ahead and 0.2 m up reads as fwd 0.4, up 0.2.
#[test]
fn motion_diff_axes_follow_a_z_up_rig() {
    let tmp = TempDir::new("thin_q2_zup");
    let dir = tmp.path();
    // standing along +Z, toes toward -Y
    write_skinned(
        dir,
        "zup.glb",
        &[
            ("pelvis", None, [0.0, 0.0, 0.9]),
            ("chest", Some(0), [0.0, 0.0, 1.3]),
            ("foot.L", Some(0), [0.12, 0.0, 0.0]),
            ("toe.L", Some(2), [0.12, -0.15, 0.0]),
            ("foot.R", Some(0), [-0.12, 0.0, 0.0]),
            ("toe.R", Some(4), [-0.12, -0.15, 0.0]),
            ("hand.R", Some(1), [-0.3, 0.0, 1.2]),
        ],
        &[
            ([-0.18, -0.12, 0.75], [0.18, 0.12, 1.1]),
            ([-0.2, -0.12, 1.1], [0.2, 0.12, 1.5]),
            ([0.06, -0.06, 0.0], [0.18, 0.06, 0.1]),
            ([0.06, -0.2, 0.0], [0.18, -0.06, 0.05]),
            ([-0.18, -0.06, 0.0], [-0.06, 0.06, 0.1]),
            ([-0.18, -0.2, 0.0], [-0.06, -0.06, 0.05]),
            ([-0.36, -0.05, 1.15], [-0.24, 0.05, 1.25]),
        ],
        false,
    );
    let (_, res) = run_cli_parsed(
        dir,
        Some(1),
        r#"{"op":"clip-edit","model":"zup.glb","clip":"Reach","output":"Reach.glb","frames":21,"fps":30,"up_axis":2,
        "keyposes":[{"frame":0},{"frame":20}],
        "deltas":[{"bone":"hand.R","from_frame":0,"to_frame":20,"trans":[0,-0.4,0.2]}]}"#,
    );
    let md = res.get("result").get("motion_diff");
    let axis = |k: &str| -> Vec<f64> {
        md.get("basis")
            .get(k)
            .as_arr()
            .iter()
            .map(Val::as_f64)
            .collect()
    };
    assert_eq!(axis("up"), [0.0, 0.0, 1.0], "{md:?}");
    assert_eq!(axis("forward"), [0.0, -1.0, 0.0], "{md:?}");
    let hand = md
        .get("bones")
        .as_arr()
        .iter()
        .find(|b| b.get("bone").as_str() == "hand.R")
        .unwrap_or_else(|| panic!("hand.R not reported: {md:?}"))
        .get("delta_m");
    assert!((hand.get("fwd").as_f64() - 0.4).abs() < 0.02, "{md:?}");
    assert!((hand.get("up").as_f64() - 0.2).abs() < 0.02, "{md:?}");
    assert!(hand.get("right").as_f64().abs() < 0.02, "{md:?}");
}

#[test]
fn the_motion_diff_schema_lists_no_stride_key_a_long_clip_never_returns() {
    let dir = TempDir::new("q2_long_diff");
    let dir = dir.path();
    write_rig(dir, false);
    let (_, res) = run_cli_parsed(
        dir,
        Some(1),
        r#"{"op":"clip-edit","model":"rig.glb","clip":"Long","output":"Long.glb","frames":401,"fps":30,
        "keyposes":[{"frame":0,"root_offset":[0,0,0]},{"frame":400,"root_offset":[0,0.2,0]}]}"#,
    );
    let md = res.get("result").get("motion_diff").as_obj();
    // every frame is read: the move still peaks on the last one
    assert_eq!(md["bones"].as_arr()[0].get("peak_f").as_f64(), 400.0);
    assert!(!md.keys().any(|k| k.contains("stride")), "{md:?}");
    let listed = formframe::discovery::schema()["$defs"]["motion_diff_report"]["properties"]
        .obj()
        .unwrap();
    for k in md.keys() {
        assert!(listed.contains_key(k), "{k} is not in the schema");
    }
    assert!(
        !listed.keys().any(|k| k.contains("stride")),
        "{:?}",
        listed.keys()
    );
}
