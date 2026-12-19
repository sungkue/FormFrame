//! `sample`: the original array reply for requests that only name model, clip, bones, frames and
//! fps; role names for bones; a dense columns reply with channels, an actor placement and a
//! per-bone summary with contact spans.
//!
//! Fixture (common::fixtures::build_action_gltf, clip `Action`, 1 s): `hips` rests at
//! [-0.8, 0.9, 0] and moves +X to 0.9 between 0.4 s and 0.8 s (1.7 m in 0.4 s = 4.25 m/s);
//! `ankle.L` (child of hips, local y -0.55) stomps to local y -0.88 (world y 0.02) and holds
//! 0.20-0.34 s; `hand.R` holds until 0.42 s.
mod common;
use common::{TempDir, fixtures::build_action_gltf, json::Val, json::parse_json, run_cli};
use std::path::Path;

fn submit(dir: &Path, job: &str) -> (bool, Val) {
    let out = run_cli(
        &["submit", "--standalone", "--threads", "1", "--json", "-"],
        Some(job),
        Some(dir),
    );
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    (out.status.success(), parse_json(&stdout))
}

fn ok(dir: &Path, job: &str) -> Val {
    let (success, v) = submit(dir, job);
    assert!(success, "formframe failed: {v:?}");
    v
}

fn err(dir: &Path, job: &str) -> String {
    let (success, v) = submit(dir, job);
    assert!(!success, "expected an error: {v:?}");
    v.get("error").as_str().to_owned()
}

fn v3(v: &Val) -> [f64; 3] {
    let a = v.as_arr();
    [a[0].as_f64(), a[1].as_f64(), a[2].as_f64()]
}

fn near(a: [f64; 3], b: [f64; 3], tol: f64) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() <= tol)
}

fn hero() -> TempDir {
    let dir = TempDir::new("thin_w3k_sample");
    build_action_gltf(dir.path(), "hero", [0.7, 0.5, 0.4, 1.0], 1.0);
    dir
}

fn adjusted<'a>(reply: &'a Val, field: &str) -> Option<&'a Val> {
    reply
        .get("adjusted")
        .as_arr_or_empty()
        .iter()
        .find(|r| r.get("field").as_str() == field)
}

#[test]
fn old_request_keeps_the_array_of_bone_positions() {
    let dir = hero();
    let reply = ok(
        dir.path(),
        r##"{"op":"sample","model":"hero.gltf","clip":"Action","bones":["hips","#2"],"frames":[0,6,15],"fps":30}"##,
    );
    let rows = reply.get("result").as_arr();
    assert_eq!(rows.len(), 3, "{reply:?}");
    for row in rows {
        let keys: Vec<&str> = row.as_obj().keys().map(String::as_str).collect();
        assert_eq!(keys, ["#2", "hips"], "{row:?}");
    }
    // full model-space positions, as the original reply
    assert!(
        near(v3(rows[0].get("hips")), [-0.8, 0.9, 0.0], 1e-6),
        "{rows:?}"
    );
    // node #2 is ankle.L: at 0.2 s it is down at world y 0.02 under the hips
    assert!(
        near(v3(rows[1].get("#2")), [-0.8, 0.02, 0.0], 1e-5),
        "{rows:?}"
    );
    // 0.5 s: a quarter of the 0.4-0.8 s move, -0.8 + 1.7 / 4
    assert!(
        near(v3(rows[2].get("hips")), [-0.375, 0.9, 0.0], 1e-5),
        "{rows:?}"
    );
}

#[test]
fn a_role_name_samples_its_bone_under_the_requested_key() {
    let dir = hero();
    let job = |bone: &str| {
        format!(
            r#"{{"op":"sample","model":"hero.gltf","clip":"Action","bones":["{bone}"],"frames":[0,8,20]}}"#
        )
    };
    let by_role = ok(dir.path(), &job("foot.L"));
    let by_node = ok(dir.path(), &job("ankle.L"));
    let (roles, nodes) = (
        by_role.get("result").as_arr(),
        by_node.get("result").as_arr(),
    );
    for (r, n) in roles.iter().zip(nodes) {
        assert_eq!(r.get("foot.L"), n.get("ankle.L"), "{by_role:?} {by_node:?}");
    }
    let msg = err(dir.path(), &job("no_such_role"));
    assert!(
        msg.contains("sample.bones[0]") && msg.contains("no_such_role"),
        "{msg}"
    );
}

#[test]
fn summary_reports_path_peak_low_point_and_foot_contacts() {
    let dir = hero();
    let reply = ok(
        dir.path(),
        r#"{"op":"sample","model":"hero.gltf","clip":"Action","bones":["ankle.L","hips"],"summary":true}"#,
    );
    let res = reply.get("result");
    assert_eq!(res.get("space").as_str(), "model", "{res:?}");
    // summary without channels has no per-frame rows
    assert_eq!(res.get("rows"), &Val::Null, "{res:?}");
    let s = res.get("summary");
    let cols: Vec<&str> = s.get("cols").as_arr().iter().map(Val::as_str).collect();
    let col = |name: &str| cols.iter().position(|c| *c == name).unwrap();
    let rows = s.get("rows").as_arr();
    assert_eq!(rows.len(), 2, "{s:?}");
    let (foot, hips) = (rows[0].as_arr(), rows[1].as_arr());

    // the foot rests on the ground (y 0.02) and is still from 0.20 s to 0.34 s: frames 7-10 at
    // 30 fps (frame 6 arrives with a 5.5 m/s step, past the 0.6 m/s contact speed)
    assert!((s.get("ground_y").as_f64() - 0.02).abs() < 1e-3, "{s:?}");
    assert_eq!(foot[col("contacts")].as_str(), "7-10", "{s:?}");
    assert!((foot[col("low_y")].as_f64() - 0.02).abs() < 1e-3, "{s:?}");
    let low_f = foot[col("low_f")].as_f64();
    assert!((6.0..=10.0).contains(&low_f), "{s:?}");
    // the hips never come near that ground
    assert_eq!(hips[col("contacts")].as_str(), "", "{s:?}");

    // hips: 1.7 m along +X at 4.25 m/s between frames 12 and 24
    assert!((hips[col("path_m")].as_f64() - 1.7).abs() < 2e-3, "{s:?}");
    assert!(
        (hips[col("peak_mps")].as_f64() - 4.25).abs() < 0.011,
        "{s:?}"
    );
    let peak_f = hips[col("peak_f")].as_f64();
    assert!((13.0..=24.0).contains(&peak_f), "{s:?}");
    assert!(near(v3(&hips[col("min")]), [-0.8, 0.9, 0.0], 1e-3), "{s:?}");
    assert!(near(v3(&hips[col("max")]), [0.9, 0.9, 0.0], 1e-3), "{s:?}");

    // an explicit ground far below: no contact anywhere
    let low = ok(
        dir.path(),
        r#"{"op":"sample","model":"hero.gltf","clip":"Action","bones":["ankle.L"],"summary":true,"contact":{"ground_y":-1}}"#,
    );
    let row = low.get("result").get("summary").get("rows").as_arr()[0].as_arr();
    assert_eq!(row[col("contacts")].as_str(), "", "{low:?}");
}

#[test]
fn channels_give_columns_and_speed_in_metres_per_second() {
    let dir = hero();
    let reply = ok(
        dir.path(),
        r#"{"op":"sample","model":"hero.gltf","clip":"Action","bones":["hips"],"frames":[0,18],"channels":["pos","speed"]}"#,
    );
    let res = reply.get("result");
    let cols: Vec<&str> = res.get("cols").as_arr().iter().map(Val::as_str).collect();
    assert_eq!(cols, ["f", "b", "x", "y", "z", "speed"], "{res:?}");
    assert_eq!(res.get("bones").as_arr()[0].as_str(), "hips", "{res:?}");
    assert_eq!(res.get("resolved").as_arr()[0].as_str(), "hips", "{res:?}");
    let rows = res.get("rows").as_arr();
    let row = |i: usize| rows[i].as_arr().iter().map(Val::as_f64).collect::<Vec<_>>();
    assert_eq!(row(0), [0.0, 0.0, -0.8, 0.9, 0.0, 0.0], "{res:?}");
    // 0.6 s is mid-move: x = -0.8 + 1.7 / 2, speed 4.25 m/s
    let mid = row(1);
    assert_eq!(mid[0], 18.0, "{res:?}");
    assert!((mid[2] - 0.05).abs() <= 1e-3, "{res:?}");
    assert!((mid[5] - 4.25).abs() <= 0.011, "{res:?}");

    // all frames when frames is absent: 0..=round(1 s x 30 fps)
    let all = ok(
        dir.path(),
        r#"{"op":"sample","model":"hero.gltf","clip":"Action","bones":["hips"],"channels":["pos"]}"#,
    );
    assert_eq!(all.get("result").get("rows").as_arr().len(), 31, "{all:?}");
}

#[test]
fn velocity_uses_only_the_part_of_the_frame_inside_the_clip() {
    let dir = TempDir::new("sample_short_clip");
    build_action_gltf(dir.path(), "hero", [0.7, 0.5, 0.4, 1.0], 0.75);
    let reply = ok(
        dir.path(),
        r#"{"op":"sample","model":"hero.gltf","clip":"Action","bones":["hips"],"fps":1,"frames":[1,2],"channels":["vel","speed"]}"#,
    );
    let rows = reply.get("result").get("rows").as_arr();
    // The hips move 1.7 m over 0.30..0.60 s. Frame 1 covers 0.50..0.75 s,
    // so the last third of the move takes 0.25 s of sampled time.
    assert_eq!(rows.len(), 2);
    for (row, speed) in rows.iter().zip([2.27, 0.]) {
        assert_eq!(row.as_arr()[2].as_f64(), speed);
        assert_eq!(row.as_arr()[5].as_f64(), speed);
    }
}

#[test]
fn actor_samples_in_world_space_and_reports_fields_it_does_not_evaluate() {
    let dir = hero();
    let model = ok(
        dir.path(),
        r#"{"op":"sample","model":"hero.gltf","clip":"Action","bones":["hips","hand.R"],"frames":[0,20]}"#,
    );
    let reply = ok(
        dir.path(),
        r#"{"op":"sample","model":"hero.gltf","bones":["hips","hand.R"],"frames":[0,20],"channels":["pos","ypr"],
            "actor":{"model":"hero.gltf","clip":"Action","offset":[1,0,0],"rot_deg":[0,90,0],"look_at":{"target":[0,1.5,3]}}}"#,
    );
    let res = reply.get("result");
    assert_eq!(res.get("space").as_str(), "world", "{res:?}");
    let model_rows = model.get("result").as_arr();
    // world = offset + Ry(90) . model: (x, y, z) -> (z + 1, y, -x)
    for (i, row) in res.get("rows").as_arr().iter().enumerate() {
        let r: Vec<f64> = row.as_arr().iter().map(Val::as_f64).collect();
        let frame = usize::from(r[0] == 20.0);
        let bone = if r[1] == 0.0 { "hips" } else { "hand.R" };
        let p = v3(model_rows[frame].get(bone));
        assert!(
            near([r[2], r[3], r[4]], [p[2] + 1.0, p[1], -p[0]], 5e-4),
            "row {i}: {res:?}"
        );
        // a 90 deg turn about up reads as yaw 90 for every bone (no bone rotates in the clip)
        assert!(
            near([r[5], r[6], r[7]], [90.0, 0.0, 0.0], 0.05),
            "row {i}: {res:?}"
        );
    }
    let row = adjusted(&reply, "actor.look_at").unwrap_or_else(|| panic!("{reply:?}"));
    assert_eq!(
        row.get("why").as_str(),
        "not_evaluated_in_sample",
        "{row:?}"
    );
    assert_eq!(row.get("used"), &Val::Null, "{row:?}");
}

#[test]
fn requests_that_cannot_run_name_the_field() {
    let dir = hero();
    let d = dir.path();
    // clip or actor (schema oneOf)
    let msg = err(d, r#"{"op":"sample","model":"hero.gltf","bones":["hips"]}"#);
    assert!(msg.contains("clip") && msg.contains("actor"), "{msg}");
    // an existing second model, so only the mismatch can refuse it
    build_action_gltf(d, "other", [0.7, 0.5, 0.4, 1.0], 1.0);
    let msg = err(
        d,
        r#"{"op":"sample","model":"hero.gltf","actor":{"model":"other.gltf","clip":"Action"}}"#,
    );
    assert!(
        msg.contains("sample.actor.model: must equal model or be omitted"),
        "{msg}"
    );
    let msg = err(
        d,
        r#"{"op":"sample","model":"hero.gltf","clip":"Action","bones":["hips"],"frames":[5,3],"summary":true}"#,
    );
    assert!(msg.contains("sample.frames[1]"), "{msg}");
    let msg = err(
        d,
        r#"{"op":"sample","model":"hero.gltf","clip":"Action","bones":[],"summary":true}"#,
    );
    assert!(
        msg.contains("sample.bones") && msg.contains("contact.ground_y"),
        "{msg}"
    );
    let empty = ok(
        d,
        r#"{"op":"sample","model":"hero.gltf","clip":"Action","bones":[],"summary":true,"contact":{"ground_y":2}}"#,
    );
    let summary = empty.get("result").get("summary");
    assert_eq!(summary.get("ground_y").as_f64(), 2.);
    assert!(summary.get("rows").as_arr().is_empty());
}

#[test]
fn contact_without_summary_is_reported_as_unused() {
    let dir = hero();
    let reply = ok(
        dir.path(),
        r#"{"op":"sample","model":"hero.gltf","clip":"Action","bones":["hips"],"frames":[0],"contact":{"height_m":0.05}}"#,
    );
    let row = adjusted(&reply, "contact").unwrap_or_else(|| panic!("{reply:?}"));
    assert_eq!(row.get("why").as_str(), "summary_off", "{row:?}");
    // still the original array reply
    assert_eq!(reply.get("result").as_arr().len(), 1, "{reply:?}");
}
