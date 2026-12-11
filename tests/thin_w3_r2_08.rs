//! The request boundary (wave 3, R2-08): a job without time expressions runs as before, batch step
//! rows carry what a step is judged by, a leaf dry run evaluates when frames_report is asked, a
//! shot with ui needs no model, and reference times come from packets.
mod common;
use common::{
    TempDir, esc_path,
    fixtures::build_action_gltf,
    json::{Val, parse_json},
};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

/// `job` through `exe` in `dir`: (exit ok, parsed stdout).
fn submit(exe: &str, dir: &Path, job: &str, dry: bool) -> (bool, Val) {
    let mut args = vec!["submit", "--standalone"];
    if dry {
        args.push("--dry-run");
    }
    args.extend(["--json", "-"]);
    let mut child = Command::new(exe)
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
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    (out.status.success(), parse_json(&stdout))
}

fn run(dir: &Path, job: &str, dry: bool) -> Val {
    let (ok, reply) = submit(common::bin(), dir, job, dry);
    assert!(ok, "{reply:?}");
    reply
}

fn hero(dir: &Path) {
    build_action_gltf(dir, "hero", [0.75, 0.45, 0.35, 1.0], 1.0);
}

const STILL: &str = r#"{"op":"shot","model":"hero.gltf","clip":"Action","frame":3,"width":64,"height":64,"renderer":"cpu","camera":{"pos":[0,1.2,3.5],"target":[0,1,0],"fov_deg":40},"output":"still.png"}"#;

/// Release build of the untouched baseline tree; `FORMFRAME_BASELINE_EXE` overrides.
const BASELINE: &str = r"D:\utill\fixwork\target_thin_base\release\formframe.exe";

/// Old request unchanged: a job with no time expression, mark or bind gets no `marks`, no
/// `adjusted`, and the same pixels and at least the same result keys as the pre-wave build.
#[test]
fn a_job_without_expressions_runs_as_before() {
    let dir = TempDir::new("r2_08_plain");
    hero(dir.path());
    let reply = run(dir.path(), STILL, false);
    assert_eq!(reply.get("adjusted"), &Val::Null, "{reply:?}");
    assert_eq!(reply.get("result").get("marks"), &Val::Null, "{reply:?}");
    let plan = run(dir.path(), &STILL.replace("still.png", "plan.png"), true);
    assert_eq!(plan.get("result").get("status").as_str(), "planned");
    assert_eq!(plan.get("result").get("marks"), &Val::Null, "{plan:?}");
    // a plain dry run stays plan-only
    assert_eq!(plan.get("result").get("preview"), &Val::Null, "{plan:?}");

    let base = std::env::var("FORMFRAME_BASELINE_EXE").unwrap_or_else(|_| BASELINE.to_owned());
    if !Path::new(&base).is_file() {
        eprintln!("skipped: no baseline executable (set FORMFRAME_BASELINE_EXE)");
        return;
    }
    let base_dir = TempDir::new("r2_08_plain_base");
    hero(base_dir.path());
    let (ok, old) = submit(&base, base_dir.path(), STILL, false);
    assert!(ok, "{old:?}");
    assert_eq!(
        fs::read(dir.path().join("still.png")).unwrap(),
        fs::read(base_dir.path().join("still.png")).unwrap()
    );
    for key in old.get("result").as_obj().keys() {
        assert_ne!(
            reply.get("result").get(key),
            &Val::Null,
            "result.{key} is gone"
        );
    }
}

/// One action `a/v1` under `<dir>/out` with `steps` (a JSON array).
fn batch(dir: &Path, steps: &str, dry: bool) -> Vec<Val> {
    let job = format!(
        r#"{{"op":"batch","root_dir":"{}","actions":[{{"name":"a","version":"v1","steps":{steps}}}]}}"#,
        esc_path(&dir.join("out"))
    );
    run(dir, &job, dry).get("result").get("actions").as_arr()[0]
        .get("steps")
        .as_arr()
        .to_vec()
}

/// s6-009: the batch reply carries each step's warnings and a shot step's frames_report and
/// sheet, from a run and from its receipt; a batch shot samples 3 even rows unless it says.
#[test]
fn batch_step_rows_carry_report_sheet_and_warnings_inline() {
    let dir = TempDir::new("r2_08_batch");
    hero(dir.path());
    let model = esc_path(&dir.path().join("hero.gltf"));
    // fog.color is 0..255 sRGB: 0.9 reads as 0..1 and warns; 10 frames as png_seq get a sheet
    let steps = format!(
        r#"[{{"id":"seq","op":"shot","model":"{model}","clip":"Action","format":"png_seq","end_frame":9,
            "width":64,"height":64,"renderer":"cpu","camera":{{"pos":[0,1.2,3.5],"target":[0,1,0],"fov_deg":40}},
            "fog":{{"color":[0.9,0.9,0.9],"start":5,"end":50}}}},
           {{"id":"off","op":"shot","model":"{model}","clip":"Action","format":"png_seq","end_frame":9,
            "width":64,"height":64,"renderer":"cpu","frames_report":false}}]"#
    );
    for status in ["executed", "cached"] {
        let rows = batch(dir.path(), &steps, false);
        let seq = &rows[0];
        assert_eq!(seq.get("status").as_str(), status, "{seq:?}");
        let warned = seq.get("warnings").as_arr();
        assert!(
            warned.iter().any(|w| w.as_str().contains("fog.color")),
            "{seq:?}"
        );
        let f = seq.get("frames_report").get("f").as_arr();
        // 3 even rows (first and last included) plus at most the 2 extremes
        assert!((3..=5).contains(&f.len()), "{seq:?}");
        assert_eq!(f[0].as_f64(), 0.0);
        assert_eq!(f[f.len() - 1].as_f64(), 9.0);
        assert!(Path::new(seq.get("sheet").as_str()).is_file(), "{seq:?}");
        let off = &rows[1];
        assert_eq!(off.get("frames_report"), &Val::Null, "{off:?}");
        assert_eq!(off.get("sheet"), &Val::Null, "{off:?}");
        assert_eq!(off.get("warnings"), &Val::Null, "{off:?}");
    }
    // a dry run without marks plans as before: no marks on the rows
    let dry = TempDir::new("r2_08_batch_dry");
    hero(dry.path());
    for row in batch(
        dry.path(),
        &steps.replace(&model, &esc_path(&dry.path().join("hero.gltf"))),
        true,
    ) {
        assert_eq!(row.get("status").as_str(), "planned");
        assert_eq!(row.get("marks"), &Val::Null, "{row:?}");
    }
}

/// a§2.3: a leaf shot dry run evaluates (no render) when frames_report is asked for.
#[test]
fn a_leaf_dry_run_evaluates_when_frames_report_is_asked() {
    let dir = TempDir::new("r2_08_dry");
    hero(dir.path());
    let job = STILL.replace(r#""output""#, r#""frames_report":{},"output""#);
    let plan = run(dir.path(), &job, true);
    assert_eq!(plan.get("result").get("status").as_str(), "planned");
    assert_ne!(
        plan.get("result").get("preview").get("frames_report"),
        &Val::Null,
        "{plan:?}"
    );
    assert!(!dir.path().join("still.png").exists());
}

/// X17: a shot with ui and neither model nor actors is a valid request (an end card).
#[test]
fn a_shot_with_ui_needs_no_model() {
    let dir = TempDir::new("r2_08_card");
    let card = r#"{"op":"shot","ui":{},"frame":0,"width":64,"height":64,"output":"card.png"}"#;
    assert_eq!(
        run(dir.path(), card, true)
            .get("result")
            .get("status")
            .as_str(),
        "planned"
    );
    let (ok, reply) = submit(
        common::bin(),
        dir.path(),
        &card.replace(r#""ui":{},"#, ""),
        true,
    );
    assert!(!ok);
    assert!(
        reply
            .get("error")
            .as_str()
            .contains("needs a model or actors"),
        "{reply:?}"
    );
}

/// F4: reference reads presentation times from packets: every frame of a 12-frame 24 fps video at
/// i/24 s.
#[test]
fn reference_times_are_the_frames_presentation_times() {
    let dir = TempDir::new("r2_08_reference");
    hero(dir.path());
    run(
        dir.path(),
        r#"{"op":"shot","model":"hero.gltf","clip":"Action","end_frame":11,"fps":24,"width":64,"height":64,"renderer":"cpu","output":"v.mp4"}"#,
        false,
    );
    let r = run(
        dir.path(),
        r#"{"op":"reference","video":"v.mp4","frames":[0,5,11],"size":64,"output":"ref.png"}"#,
        false,
    );
    let r = r.get("result");
    assert_eq!(r.get("source_frames").as_f64(), 12.0, "{r:?}");
    for (row, i) in r.get("selected").as_arr().iter().zip([0.0, 5.0, 11.0]) {
        assert_eq!(row.get("frame").as_f64(), i);
        assert!(
            (row.get("pts_s").as_f64() - i / 24.0).abs() < 1e-5,
            "{row:?}"
        );
    }
}
