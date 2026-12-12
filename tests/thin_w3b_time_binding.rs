//! Time expressions, marks and binds (w3b): resolved at the request boundary to the numbers a
//! plain request would carry, reported in `result.marks`, refused with one line naming the field.
mod common;
use common::{
    TempDir,
    fixtures::build_action_gltf,
    json::{Val, parse_json},
};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

/// `job` in `dir`: (exit ok, parsed stdout).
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

fn run(dir: &Path, job: &str, dry: bool) -> Val {
    let (ok, reply) = submit(dir, job, dry);
    assert!(ok, "{reply:?}");
    reply
}

fn error(dir: &Path, job: &str) -> String {
    let (ok, reply) = submit(dir, job, false);
    assert!(!ok, "expected an error: {reply:?}");
    reply.get("error").as_str().to_owned()
}

/// `marks.rows` as (name, frame); frame None = pending.
fn rows(table: &Val) -> Vec<(String, Option<f64>)> {
    table
        .get("rows")
        .as_arr()
        .iter()
        .map(|r| {
            let r = r.as_arr();
            let frame = match &r[1] {
                Val::Null => None,
                v => Some(v.as_f64()),
            };
            (r[0].as_str().to_owned(), frame)
        })
        .collect()
}

fn has(table: &Val, name: &str, frame: f64) -> bool {
    rows(table)
        .iter()
        .any(|(n, f)| n == name && f.is_some_and(|f| (f - frame).abs() < 1e-6))
}

/// The fixture hero, its Action clip (1 s) carrying a clip-edit event `hit` at clip frame 12 of 30 fps.
fn hero(dir: &Path) {
    build_action_gltf(dir, "hero", [0.75, 0.45, 0.35, 1.0], 1.0);
    let p = dir.join("hero.gltf");
    let gltf = fs::read_to_string(&p).unwrap().replacen(
        "\"name\": \"Action\",",
        "\"name\": \"Action\", \"extras\": {\"formframe_events\": {\"hit_frame\": 12, \"fps\": 30}},",
        1,
    );
    fs::write(p, gltf).unwrap();
}

const VIEW: &str = r#""width":64,"height":64,"renderer":"cpu","camera":{"pos":[0,1.2,3.5],"target":[0,1,0],"fov_deg":40}"#;

fn still(out: &str, times: &str) -> String {
    format!(
        r#"{{"op":"shot","model":"hero.gltf","clip":"Action","frame":31,{VIEW},"output":"{out}","point_lights":[{{"id":"lamp","color":[0,2,0],"range":4,"pos":[0,1.5,1]}}],{times}}}"#
    )
}

const NAMED: &str = r#""marks":{"hit":"30f"},"hitstops":[{"t":"hit","duration_s":"3f","mark":"stop"}],"light_keys":[{"frame":"hit","point_lights":[{"id":"lamp","intensity":5}]}]"#;
const NUMBERS: &str = r#""hitstops":[{"t":1,"duration_s":0.1}],"light_keys":[{"frame":30,"point_lights":[{"id":"lamp","intensity":5}]}]"#;

/// Named times render the pixels of their numeric twin (30f = 1 s = frame 30, 3f = 0.1 s) and the
/// reply lists the marks at their output frames.
#[test]
fn named_times_render_like_their_numbers() {
    let dir = TempDir::new("w3b_twins");
    hero(dir.path());
    let named = run(dir.path(), &still("named.png", NAMED), false);
    run(dir.path(), &still("plain.png", NUMBERS), false);
    let a = fs::read(dir.path().join("named.png")).unwrap();
    let b = fs::read(dir.path().join("plain.png")).unwrap();
    assert!(a == b, "named and numeric twins differ");
    assert_eq!(named.get("adjusted"), &Val::Null, "{named:?}");
    let marks = named.get("result").get("marks");
    assert_eq!(marks.get("fps").as_f64(), 30.);
    assert_eq!(marks.get("window"), &parse_json("[31,31]"));
    assert!(
        has(marks, "hit", 30.) && has(marks, "stop", 30.) && has(marks, "stop:end", 33.),
        "{marks:?}"
    );
    // a leaf dry run resolves the same table
    let plan = run(dir.path(), &still("dry.png", NAMED), true);
    assert_eq!(plan.get("result").get("status").as_str(), "planned");
    assert!(has(plan.get("result").get("marks"), "hit", 30.), "{plan:?}");
}

#[test]
fn impact_time_is_in_output_seconds_even_with_a_speed_ramp() {
    let dir = TempDir::new("w3b_impact_clock");
    hero(dir.path());
    let render = |name: &str, t0: &str| {
        let job = format!(
            r#"{{"op":"shot","model":"hero.gltf","clip":"Action","frame":10,"fps":10,{VIEW},"output":"{name}.png",
                "marks":{{"cue":1}},"time_scale_keys":[{{"t":0,"scale":0.5}}],
                "impact_frames":[{{"kind":"impact_flash","mode":"invert","t0":{t0},"duration_frames":1,"strength":1}}]}}"#
        );
        run(dir.path(), &job, false);
        fs::read(dir.path().join(format!("{name}.png"))).unwrap()
    };
    let numeric = render("numeric", "1");
    assert!(numeric != render("earlier", "0.5"));
    assert!(numeric == render("literal", r#""1s""#));
    assert!(numeric == render("named", r#""cue""#));
}

/// A clip event plays once per pass of its clip: the base clip at 0.4 s, the beat from 0.5 s at
/// 0.9 s (actor clock). A hitstop at 0.2 s for 0.1 s moves both 0.1 s later on the output clock; a
/// hitstop named at the second event starts there (1.0 s); an offset that lands between frames
/// rounds and says so.
#[test]
fn clip_events_are_marks() {
    let dir = TempDir::new("w3b_events");
    hero(dir.path());
    let job = format!(
        r#"{{"op":"shot","model":"hero.gltf","clip":"Action","beats":[{{"clip":"Action","t0":0.5,"t1":1.5}}],"start_frame":0,"end_frame":45,{VIEW},"output":"ev.mp4",
            "hitstops":[{{"t":0.2,"duration_s":0.1}},{{"t":"0:hit#2","duration_s":0.1,"mark":"stop"}}],
            "camera_keys":[{{"frame":0,"target":[0,1,0]}},{{"frame":"0:hit#2+0.25s","target":[0,1,0]}}]}}"#
    );
    let reply = run(dir.path(), &job, true);
    let marks = reply.get("result").get("marks");
    for (name, frame) in [
        ("0:hit", 15.),
        ("0:hit", 30.),
        ("stop", 30.),
        ("stop:end", 33.),
    ] {
        assert!(has(marks, name, frame), "{name} at {frame}: {marks:?}");
    }
    // 1.0 s + 0.25 s = frame 37.5 on the world clock (no time_scale_keys): rounds to 38
    let adjusted = reply.get("adjusted").as_arr();
    assert!(
        adjusted
            .iter()
            .any(|a| a.get("field").as_str() == "camera_keys.1.frame"
                && a.get("got").as_str() == "0:hit#2+0.25s"
                && a.get("used").as_f64() == 38.
                && a.get("why").as_str() == "rounded_to_frame"),
        "{reply:?}"
    );
}

/// Each refusal names the field, the value and what is accepted.
#[test]
fn bad_times_are_refused_in_one_line() {
    let dir = TempDir::new("w3b_errors");
    hero(dir.path());
    let with = |times: &str| still("e.png", times);
    let e = error(
        dir.path(),
        &with(r#""marks":{"hit":"30f"},"light_keys":[{"frame":"hit+2"}]"#),
    );
    assert!(
        e.contains("'hit+2' is not a time: offset '+2' needs a unit s or f; accepted: number"),
        "{e}"
    );
    let e = error(
        dir.path(),
        &with(r#""marks":{"hit":"30f"},"light_keys":[{"frame":"hitt"}]"#),
    );
    assert!(
        e.starts_with("light_keys[0].frame: 'hitt' is not a mark; marks: ") && e.contains("hit"),
        "{e}"
    );
    let e = error(
        dir.path(),
        &with(r#""marks":{"hit":"30f"},"hitstops":[{"t":1,"duration_s":"hit"}]"#),
    );
    assert!(
        e.contains(
            "'hit' names a mark but this field is a length; accepted: number, \"<n>s\", \"<n>f\""
        ),
        "{e}"
    );
    let e = error(dir.path(), &with(r#""marks":{"a":"b","b":"a"}"#));
    assert!(
        e.contains("depends on itself: ")
            && e.ends_with("replace one link with a number or a request mark"),
        "{e}"
    );
    let e = error(dir.path(), &with(r#""light_keys":[{"frame":"0f-1f"}]"#));
    assert_eq!(
        e,
        "light_keys[0].frame: '0f-1f' resolves to -0.033 s, before frame 0"
    );
    let e = error(
        dir.path(),
        &with(r#""time_scale_keys":[{"t":"0:hit","scale":0.5}]"#),
    );
    assert!(
        e.starts_with("time_scale_keys[0].t: '0:hit' needs the clock this field defines"),
        "{e}"
    );
}

/// Actor labels and mark names share one namespace; a bind names a real actor and bone.
#[test]
fn names_and_binds_are_checked() {
    let dir = TempDir::new("w3b_names");
    hero(dir.path());
    let actor = format!(
        r#"{{"op":"shot","actors":[{{"model":"hero.gltf","label":"hero","clip":"Action"}}],"frame":3,{VIEW},"output":"n.png","marks":{{"hero":"1s"}}}}"#
    );
    assert_eq!(
        error(dir.path(), &actor),
        "mark 'hero' is defined twice: actor label and marks.hero"
    );
    let cam = |target: &str| {
        format!(
            r#"{{"op":"shot","model":"hero.gltf","clip":"Action","frame":3,"width":64,"height":64,"renderer":"cpu","camera":{{"pos":[0,1.2,3.5],"target":{target},"fov_deg":40}},"output":"b.png"}}"#
        )
    };
    let e = error(dir.path(), &cam(r#"{"actor":"tiger","at":"0f"}"#));
    assert_eq!(
        e,
        "camera.target.actor: 'tiger' is not an actor; actors: 0 0"
    );
    let e = error(dir.path(), &cam(r#"{"actor":0,"bone":"nose","at":"0f"}"#));
    assert!(e.starts_with("camera.target.bone: "), "{e}");
    // frozen on the hips at frame 0: a plain point by the time the camera reads it
    run(
        dir.path(),
        &cam(r#"{"actor":0,"bone":"hips","at":"0f"}"#),
        false,
    );
    assert!(dir.path().join("b.png").is_file());
}
