//! The shot layer measures and does not intervene: the probe reports numbers, codes only against thresholds the
//! request gives, `--autotune` renders what was asked, explore sweeps the values the caller lists, and CLI errors
//! say what is wrong and nothing more.
mod common;
use common::{
    TempDir,
    fixtures::build_action_gltf,
    json::{Val, parse_json},
};
use std::{fs, path::Path, process::Command};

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

#[test]
fn a_process_limit_for_a_running_daemon_is_refused_in_one_line() {
    let dir = TempDir::new("thin_g1_limit");
    let out = Command::new(common::bin())
        .env_remove("FORMFRAME_PIPE")
        .current_dir(dir.path())
        .args(["submit", "--threads", "8", "--json", "-"])
        .output()
        .unwrap();
    let reply = parse_json(&String::from_utf8_lossy(&out.stdout));
    assert!(!out.status.success());
    assert_eq!(
        reply.get("error").as_str(),
        "--threads 8: a process-wide limit, read only by --standalone, --auto-start (when it starts the daemon) or formframe serve; a running daemon keeps the limits it started with"
    );
}
