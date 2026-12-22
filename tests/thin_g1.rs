//! The shot layer measures and does not intervene: the probe reports numbers, codes only against thresholds the
//! request gives, `--autotune` renders what was asked, explore sweeps the values the caller lists, and CLI errors
//! say what is wrong and nothing more.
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

/// A run with its explore root inside `dir`, the CPU renderer and no daemon name from the environment.
fn ff(dir: &Path, args: &[&str], job: &str) -> (bool, Val, String) {
    fs::write(dir.join("scene.json"), job).unwrap();
    let out = Command::new(common::bin())
        .env_remove("FORMFRAME_PIPE")
        .env_remove("FORMFRAME_AUTOTUNE")
        .env("FORMFRAME_AUTOTUNE_DIR", dir.join("tune"))
        .env("FORMFRAME_RENDERER", "cpu")
        .env("FORMFRAME_THREADS", "1")
        .current_dir(dir)
        .args(args)
        .arg("scene.json")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    (
        out.status.success(),
        parse_json(&stdout),
        format!("{stdout}{stderr}"),
    )
}

fn shot(extra: &str, output: &str) -> String {
    format!(
        r#"{{"op":"shot","model":"hero.gltf","clip":"Action","camera":{{"pos":[0,1,3],"target":[0,0.5,0],"fov_deg":40}},"bloom":{{"intensity":0.4}},"frame":0,"width":32,"height":32,"renderer":"cpu",{extra}"output":"{output}"}}"#
    )
}

fn scene(tag: &str) -> TempDir {
    let dir = TempDir::new(tag);
    build_action_gltf(dir.path(), "hero", [0.75, 0.45, 0.35, 1.0], 1.0);
    dir
}

#[test]
fn a_shot_reports_probe_numbers_and_no_codes_unless_asked() {
    let dir = scene("thin_g1_probe");
    let (ok, res, text) = ff(
        dir.path(),
        &["submit", "--standalone", "--json"],
        &shot("", "out.png"),
    );
    assert!(ok, "{text}");
    let probe = res.get("result").get("probe");
    for name in ["clipped", "black"] {
        let v = probe.get(name).as_f64();
        assert!((0.0..=1.0).contains(&v), "{name} is a share: {text}");
    }
    assert_eq!(
        probe.get("codes"),
        &Val::Null,
        "no thresholds, no codes: {text}"
    );
    assert_eq!(probe.get("ok"), &Val::Null, "no verdict: {text}");
}

#[test]
fn request_thresholds_make_codes_and_cli_allow_drops_them() {
    // depends on report.rs passing `probe_thresholds` to `probe::judge` and on the schema field
    let dir = scene("thin_g1_allow");
    let job = shot(r#""probe_thresholds":{"clipped":{"max":-1}},"#, "out.png");
    let (ok, res, text) = ff(dir.path(), &["submit", "--standalone", "--json"], &job);
    assert!(ok, "{text}");
    let codes = res.get("result").get("probe").get("codes");
    assert_eq!(codes.as_arr(), &[Val::Str("clipped".into())], "{text}");
    fs::remove_file(dir.path().join("out.png")).unwrap();
    let (ok, res, text) = ff(
        dir.path(),
        &["submit", "--standalone", "--allow", "clipped", "--json"],
        &job,
    );
    assert!(ok, "{text}");
    assert_eq!(
        res.get("result").get("probe").get("codes"),
        &Val::Null,
        "{text}"
    );
}

#[test]
fn autotune_is_accepted_and_renders_exactly_the_requested_output() {
    let dir = scene("thin_g1_autotune");
    for (i, intensity) in [0.4, 0.41, 0.42].into_iter().enumerate() {
        let out = format!("out{i}.png");
        let job = shot("", &out).replace("0.4}", &format!("{intensity}}}"));
        let (ok, res, text) = ff(
            dir.path(),
            &["shot", "--autotune", "--standalone", "--json"],
            &job,
        );
        assert!(ok, "{text}");
        assert!(dir.path().join(&out).is_file(), "{out} missing: {text}");
        let result = res.get("result");
        assert_eq!(result.get("auto_explore"), &Val::Null, "no sweep: {text}");
        assert_eq!(result.get("locked"), &Val::Null, "no lock: {text}");
    }
    assert!(
        !dir.path().join("tune").join("ledger").exists(),
        "no ledger"
    );
}

#[test]
fn explore_renders_one_cell_per_listed_value() {
    let dir = scene("thin_g1_explore");
    let (ok, res, text) = ff(
        dir.path(),
        &[
            "explore",
            "bloom.intensity=0.2:0.5:0.8:1.1",
            "--standalone",
            "--json",
        ],
        &shot("", "out.png"),
    );
    assert!(ok, "{text}");
    let sweep = res.get("result").get("auto_explore");
    let cells = sweep.get("cells").as_arr();
    assert_eq!(cells.len(), 4, "{text}");
    for (cell, want) in cells.iter().zip([0.2, 0.5, 0.8, 1.1]) {
        assert_eq!(cell.get("values").as_arr(), &[Val::Num(want)], "{text}");
        assert!(cell.get("probe").get("clipped").as_f64() >= 0.0, "{text}");
    }
    assert!(Path::new(sweep.get("sheet").as_str()).is_file(), "{text}");
}

#[test]
fn an_entry_error_carries_no_generic_hint() {
    let dir = TempDir::new("thin_g1_entry");
    let out = Command::new(common::bin())
        .current_dir(dir.path())
        .args(["shot", "--standalone", "--json", "missing.json"])
        .output()
        .unwrap();
    let reply = parse_json(&String::from_utf8_lossy(&out.stdout));
    assert!(!out.status.success());
    assert!(
        reply.get("error").as_str().contains("missing.json"),
        "{reply:?}"
    );
    assert_eq!(reply.get("hint"), &Val::Null, "{reply:?}");
}

/// Every flag that sets a limit of the process, with a value no mode accepts where it takes one.
const LIMITS: [(&str, Option<&str>); 6] = [
    ("--cpu-pct", Some("1")),
    ("--mem-mb", Some("1")),
    ("--threads", Some("0")),
    ("--renders", Some("0")),
    ("--pin", None),
    ("--no-pin", None),
];

/// `formframe` without a daemon setting from the environment: (succeeded, stdout).
fn bare(dir: &Path, args: &[&str], input: &str) -> (bool, String) {
    let mut child = Command::new(common::bin())
        .env_remove("FORMFRAME_PIPE")
        .env_remove("FORMFRAME_NO_DAEMON")
        .current_dir(dir)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    // a refusal may close the pipe before the input is read
    let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
    let out = child.wait_with_output().unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
    )
}

#[test]
fn a_process_limit_for_a_running_daemon_is_refused_in_one_line() {
    let dir = TempDir::new("thin_g1_limit");
    for (flag, value) in LIMITS {
        let given: Vec<&str> = std::iter::once(flag).chain(value).collect();
        let mut args = vec!["submit"];
        args.extend(&given);
        args.extend(["--json", "-"]);
        let (ok, out) = bare(dir.path(), &args, "");
        assert!(!ok);
        assert_eq!(
            parse_json(&out).get("error").as_str(),
            format!(
                "{}: a process-wide limit, read only with --no-daemon, --standalone, --auto-start, stream or formframe serve; a running daemon keeps the limits it started with",
                given.join(" ")
            )
        );
    }
}

/// The refusal names every way to give the flag. A bad value shows that a mode reads it, without a daemon.
#[test]
fn the_modes_a_limit_refusal_names_are_the_ones_that_read_it() {
    let dir = TempDir::new("thin_g1_limit_modes");
    let (_, refused) = bare(dir.path(), &["submit", "--threads", "0", "--json", "-"], "");
    let refused = parse_json(&refused).get("error").as_str().to_owned();
    for (name, mode) in [
        ("--standalone", &["submit", "--standalone"][..]),
        ("--auto-start", &["submit", "--auto-start"]),
        ("--no-daemon", &["submit", "--no-daemon"]),
        ("stream", &["stream"]),
        ("formframe serve", &["serve"]),
    ] {
        for (flag, value) in LIMITS {
            let Some(value) = value else { continue };
            let (ok, out) = bare(dir.path(), &[mode, &[flag, value, "--json"]].concat(), "");
            let error = parse_json(&out).get("error").as_str().to_owned();
            assert!(!ok && error.contains("must be"), "{name} {flag}: {error}");
        }
        assert!(refused.contains(name), "{name} missing in: {refused}");
    }
    let (ok, out) = bare(
        dir.path(),
        &["submit", "--no-daemon", "--threads", "2", "--json", "-"],
        r#"{"op":"job-list"}"#,
    );
    assert!(ok, "{out}");
}

/// Both usage lines tie the limits to the modes that read them: plain submit refuses each one.
#[test]
fn usage_ties_the_process_limits_to_the_modes_that_read_them() {
    let dir = TempDir::new("thin_g1_limit_usage");
    let (_, help) = bare(dir.path(), &["--help"], "");
    let (_, json) = bare(dir.path(), &["--help", "--json"], "");
    let submit = help
        .lines()
        .find(|l| l.contains("|submit ["))
        .unwrap()
        .to_owned();
    let call = parse_json(&json).get("call").as_str().to_owned();
    for usage in [submit, call] {
        let group = "[--standalone|--auto-start|--no-daemon [";
        let start = usage.find(group).unwrap_or_else(|| panic!("{usage}"));
        let mut depth = 0;
        let len = usage[start..].find(|c| {
            depth += i32::from(c == '[') - i32::from(c == ']');
            depth == 0
        });
        let (outside, inside) = (
            [&usage[..start], &usage[start + len.unwrap()..]].concat(),
            &usage[start..start + len.unwrap()],
        );
        for (flag, _) in LIMITS {
            assert!(inside.contains(flag), "{flag}: {usage}");
            assert!(!outside.contains(flag), "{flag}: {usage}");
        }
    }
}
