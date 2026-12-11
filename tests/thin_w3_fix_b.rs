//! A batch dry run plans every step with that step's own dry run: its errors (all of them, in one
//! reply, each after `<action>/<version>/<step id>: `), its cost, and what it could not check yet.
mod common;
use common::{
    TempDir, esc_path,
    fixtures::build_action_gltf,
    json::{Val, parse_json},
};
use std::{
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

/// `job` on stdin in `dir`: (exit ok, parsed stdout).
fn submit(dir: &Path, job: &str, dry: bool) -> (bool, Val) {
    let mut args = vec!["submit", "--standalone"];
    if dry {
        args.push("--dry-run");
    }
    args.extend(["--json", "-"]);
    let mut child = Command::new(common::bin())
        .args(&args)
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(job.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    (
        out.status.success(),
        parse_json(&String::from_utf8_lossy(&out.stdout)),
    )
}

/// A folder with `hero.gltf` (clip `Action`).
fn hero(name: &str) -> TempDir {
    let dir = TempDir::new(name);
    build_action_gltf(dir.path(), "hero", [0.75, 0.45, 0.35, 1.0], 1.0);
    dir
}

/// The fields of a small still shot of the hero plus `extra` (`,"k":v..` or empty).
fn shot_fields(dir: &Path, extra: &str) -> String {
    format!(
        r#""op":"shot","model":"{}","clip":"Action","frame":3,"width":64,"height":64,"renderer":"cpu","camera":{{"pos":[0,1.2,3.5],"target":[0,1,0],"fov_deg":40}}{extra}"#,
        esc_path(&dir.join("hero.gltf"))
    )
}

fn step(dir: &Path, id: &str, extra: &str) -> String {
    format!(r#"{{"id":"{id}",{}}}"#, shot_fields(dir, extra))
}

/// The error a single `shot --dry-run` of the same fields reports.
fn single_error(dir: &Path, extra: &str) -> String {
    let job = format!(
        r#"{{{},"output":"{}"}}"#,
        shot_fields(dir, extra),
        esc_path(&dir.join("single.png"))
    );
    let (ok, reply) = submit(dir, &job, true);
    assert!(!ok, "{reply:?}");
    reply.get("error").as_str().to_owned()
}

/// One action `a/v1` under `<dir>/out` with `steps`.
fn batch(dir: &Path, steps: &[String], dry: bool) -> (bool, Val) {
    let job = format!(
        r#"{{"op":"batch","root_dir":"{}","actions":[{{"name":"a","version":"v1","steps":[{}]}}]}}"#,
        esc_path(&dir.join("out")),
        steps.join(",")
    );
    submit(dir, &job, dry)
}

fn rows(reply: &Val) -> Vec<Val> {
    assert_eq!(reply.get("error"), &Val::Null, "{reply:?}");
    reply.get("result").get("actions").as_arr()[0]
        .get("steps")
        .as_arr()
        .to_vec()
}

const BAD_MARK: &str = r#","hitstops":[{"t":"0:nope","duration_s":0.1}]"#;

fn missing_beat(dir: &Path) -> String {
    format!(
        r#","beats":[{{"model":"{}","clip":"Action","t0":0,"t1":1}}]"#,
        esc_path(&dir.join("nope.glb"))
    )
}

#[test]
fn a_bad_mark_in_step_two_reports_the_single_dry_run_error() {
    let d = hero("fixb_mark");
    let expected = single_error(d.path(), BAD_MARK);
    let (ok, reply) = batch(
        d.path(),
        &[step(d.path(), "good", ""), step(d.path(), "bad", BAD_MARK)],
        true,
    );
    assert!(!ok, "{reply:?}");
    let error = reply.get("error").as_str();
    assert!(
        error.lines().any(|l| l == format!("a/v1/bad: {expected}")),
        "{error}\nexpected: {expected}"
    );
    assert!(!error.contains("a/v1/good"), "{error}");
}

#[test]
fn two_bad_steps_are_reported_in_one_reply() {
    let d = hero("fixb_two");
    let beat = missing_beat(d.path());
    let mark_error = single_error(d.path(), BAD_MARK);
    let beat_error = single_error(d.path(), &beat);
    let (ok, reply) = batch(
        d.path(),
        &[
            step(d.path(), "one", BAD_MARK),
            step(d.path(), "fine", ""),
            step(d.path(), "two", &beat),
        ],
        true,
    );
    assert!(!ok, "{reply:?}");
    let lines: Vec<&str> = reply.get("error").as_str().lines().collect();
    assert_eq!(
        lines,
        [
            format!("a/v1/one: {mark_error}"),
            format!("a/v1/two: {beat_error}")
        ],
        "{reply:?}"
    );
}

#[test]
fn a_step_reading_an_earlier_output_lists_what_was_not_checked() {
    let d = hero("fixb_needs");
    let state = esc_path(&d.path().join("st").join("m.glb"));
    let steps = [
        format!(
            r#"{{"id":"s","op":"shot","model":"{}","clip":"Action","passes":[],"frame":0,"state_out":"{state}"}}"#,
            esc_path(&d.path().join("hero.gltf"))
        ),
        r#"{"id":"q","op":"inspect","model":"@s"}"#.to_owned(),
    ];
    let (_, reply) = batch(d.path(), &steps, true);
    let rows = rows(&reply);
    assert_eq!(rows[0].get("needs"), &Val::Null, "{rows:?}");
    assert_eq!(rows[1].get("status").as_str(), "planned", "{rows:?}");
    let needs = rows[1].get("needs").as_arr();
    assert_eq!(needs.len(), 1, "{rows:?}");
    assert!(needs[0].as_str().ends_with("m.glb"), "{rows:?}");
}

#[test]
fn a_good_batch_dry_run_is_planned_and_each_step_carries_its_cost() {
    let d = hero("fixb_good");
    let (ok, reply) = batch(
        d.path(),
        &[step(d.path(), "a", ""), step(d.path(), "b", "")],
        true,
    );
    assert!(ok, "{reply:?}");
    for row in rows(&reply) {
        assert_eq!(row.get("status").as_str(), "planned", "{row:?}");
        assert_ne!(row.get("cost"), &Val::Null, "{row:?}");
        assert_eq!(row.get("needs"), &Val::Null, "{row:?}");
    }
}

#[test]
fn an_existing_output_is_reported_by_the_dry_run_as_the_run_reports_it() {
    let d = hero("fixb_exists");
    let sheets = d.path().join("out").join("a").join("v1").join("sheets");
    std::fs::create_dir_all(&sheets).unwrap();
    std::fs::write(sheets.join("a.png"), "stale").unwrap();
    let steps = [step(d.path(), "a", "")];
    let (ok, run) = batch(d.path(), &steps, false);
    assert!(!ok, "{run:?}");
    let (ok, plan) = batch(d.path(), &steps, true);
    assert!(!ok, "{plan:?}");
    assert_eq!(
        plan.get("error").as_str(),
        format!("a/v1/a: {}", run.get("error").as_str()),
        "{plan:?}"
    );
}

#[test]
fn a_motion_check_of_the_single_dry_run_is_reported_by_the_batch_dry_run() {
    let d = hero("fixb_motion");
    // the camera sits on its target: only the motion and camera simulation sees it
    let flat = r#","camera":{"pos":[0,1,0],"target":[0,1,0]}"#;
    let fields = |extra: &str| {
        shot_fields(d.path(), extra).replace(
            r#","camera":{"pos":[0,1.2,3.5],"target":[0,1,0],"fov_deg":40}"#,
            flat,
        )
    };
    // a batch shot samples 3 report rows, so its single twin asks for the same
    let job = format!(
        r#"{{{},"frames_report":{{"rows":3}},"output":"{}"}}"#,
        fields(""),
        esc_path(&d.path().join("single.png"))
    );
    let (ok, single) = submit(d.path(), &job, true);
    assert!(!ok, "{single:?}");
    let expected = single.get("error").as_str();
    assert!(expected.contains("no view basis"), "{expected}");
    let (ok, reply) = batch(
        d.path(),
        &[format!(r#"{{"id":"flat",{}}}"#, fields(""))],
        true,
    );
    assert!(!ok, "{reply:?}");
    assert_eq!(
        reply.get("error").as_str(),
        format!("a/v1/flat: {expected}")
    );
}

#[test]
fn a_mixed_batch_returns_the_good_rows_with_the_errors() {
    let d = hero("fixb_mixed");
    let state = esc_path(&d.path().join("st").join("m.glb"));
    let steps = [
        step(d.path(), "good", ""),
        step(d.path(), "bad", BAD_MARK),
        format!(
            r#"{{"id":"s","op":"shot","model":"{}","clip":"Action","passes":[],"frame":0,"state_out":"{state}"}}"#,
            esc_path(&d.path().join("hero.gltf"))
        ),
        r#"{"id":"q","op":"inspect","model":"@s"}"#.to_owned(),
    ];
    let (ok, reply) = batch(d.path(), &steps, true);
    assert!(!ok, "{reply:?}");
    let error = reply.get("error").as_str();
    assert_eq!(error.lines().count(), 1, "{error}");
    let rows = reply.get("result").get("actions").as_arr()[0]
        .get("steps")
        .as_arr();
    assert_eq!(rows[0].get("status").as_str(), "planned", "{rows:?}");
    assert_ne!(rows[0].get("cost"), &Val::Null, "{rows:?}");
    assert_eq!(rows[1].get("status").as_str(), "error", "{rows:?}");
    assert_eq!(
        format!("a/v1/bad: {}", rows[1].get("error").as_str()),
        error
    );
    assert_eq!(rows[3].get("status").as_str(), "planned", "{rows:?}");
    assert_eq!(rows[3].get("needs").as_arr().len(), 1, "{rows:?}");
    assert_eq!(
        rows[3].get("unchecked").as_arr()[0].as_str(),
        "op_dry_run",
        "{rows:?}"
    );
}

#[test]
fn a_real_run_of_a_small_good_batch_still_works() {
    let d = hero("fixb_real");
    let (ok, reply) = batch(d.path(), &[step(d.path(), "a", "")], false);
    assert!(ok, "{reply:?}");
    let rows = rows(&reply);
    assert_eq!(rows[0].get("status").as_str(), "executed", "{rows:?}");
    assert!(
        Path::new(rows[0].get("product").as_str()).is_file(),
        "{rows:?}"
    );
}
