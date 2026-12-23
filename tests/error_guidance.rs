// Errors must carry their own fix: field, path, close names, got vs allowed.
mod common;
use common::{TempDir, fixtures::build_action_gltf, run_cli};
use std::fs;

fn submit(job: &str) -> String {
    let out = run_cli(&["submit", "--standalone", "--json", "-"], Some(job), None);
    assert!(!out.status.success(), "expected failure for {job}");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn esc(p: &std::path::Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

#[test]
fn malformed_options_and_overrides_never_turn_a_plan_into_a_write() {
    let dir = TempDir::new("plan_options");
    let wd = dir.path();
    fs::write(
        wd.join("shot.json"),
        r#"{"op":"shot","renderer":"cpu","frame":0,"width":64,"height":64,"ui":{"layers":[{"shape":{"rect":{"w":0.35,"h":0.6}}}]},"output":"frame.png"}"#,
    )
    .unwrap();
    let check = |flags: &[&str], expected: &str| {
        let mut args = vec!["shot", "--standalone", "--json"];
        args.extend_from_slice(flags);
        args.push("shot.json");
        let out = run_cli(&args, None, Some(wd));
        let message = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(out.status.success(), expected == "planned", "{message}");
        assert!(message.contains(expected), "{args:?}: {message}");
        assert_eq!(fs::read_dir(wd).unwrap().count(), 1, "{args:?}");
    };
    check(&["--dry-run"], "planned");
    for option in ["--scope", "--pipe", "--allow", "--out-patch", "--override"] {
        check(&[option, "--dry-run"], &format!("missing {option} value"));
    }
    check(
        &["--dry-run", "--override", "dry_run=false"],
        "cannot disable dry_run",
    );
    check(
        &["--override", "op=make-model"],
        "cannot change the operation",
    );
    check(
        &["--dry-run", "--pick-cell", "1", "--out-patch", "pick.json"],
        "cannot be combined with dry_run",
    );
    fs::write(wd.join("frame.png"), b"original").unwrap();
    let out = run_cli(
        &[
            "shot",
            "--standalone",
            "--json",
            "--dry-run",
            "--final",
            "shot.json",
        ],
        None,
        Some(wd),
    );
    assert!(!out.status.success());
    let reply = formframe::parse(&out.stdout).unwrap();
    let error = reply["error"].s().unwrap();
    assert!(
        error.contains("--override output=") && error.contains("real render"),
        "{error}"
    );
    assert_eq!(fs::read(wd.join("frame.png")).unwrap(), b"original");
    assert_eq!(fs::read_dir(wd).unwrap().count(), 2);
}

#[test]
fn help_and_standalone_schema_match_supported_options() {
    for op in ["job-list", "job-wait", "job-cancel", "job-status", "shot"] {
        let help = run_cli(&[op, "--help"], None, None);
        assert!(help.status.success());
        assert_eq!(
            String::from_utf8_lossy(&help.stdout).contains("--dry-run"),
            op == "shot",
            "{op}"
        );
    }
    let out = run_cli(&["shot", "--schema"], None, None);
    assert!(out.status.success());
    let schema = formframe::parse(&out.stdout).unwrap();
    let defs = schema["$defs"].obj().unwrap();
    assert!(!defs.is_empty());
    for tail in std::str::from_utf8(&out.stdout)
        .unwrap()
        .split("#/$defs/")
        .skip(1)
    {
        let name = tail.split('"').next().unwrap();
        assert!(defs.contains_key(name), "missing definition {name}");
    }
}

#[test]
fn shot_plans_reject_incompatible_output_formats() {
    for (fields, expected) in [
        (
            r#""output":"movie.mp4","background":"transparent""#,
            "transparent background requires PNG",
        ),
        (
            r#""output":"still.png","frame":0,"audio":"a.wav""#,
            "audio requires MP4",
        ),
    ] {
        let job = formframe::parse(
            format!(r#"{{"op":"shot","dry_run":true,"model":"hero.glb",{fields}}}"#).as_bytes(),
        )
        .unwrap();
        let error = formframe::validate::pre_run(&job).unwrap_err().to_string();
        assert!(error.contains(expected), "{error}");
    }
}

#[test]
fn real_run_names_missing_input_field_and_path_without_fixed_hint() {
    let dir = TempDir::new("err_inputs");
    let high = dir.path().join("high.glb");
    fs::write(&high, b"").unwrap();
    let low = dir.path().join("low_missing.glb");
    let out = submit(&format!(
        r#"{{"op":"bake-maps","high":"{}","low":"{}","size":256,"maps":["base_color","normal","ao"],"output":"{}"}}"#,
        esc(&high),
        esc(&low),
        esc(&dir.path().join("out.glb"))
    ));
    assert!(out.contains("low: missing input"), "{out}");
    assert!(out.contains("low_missing.glb"), "{out}");
    assert!(!out.contains("\"hint\""), "{out}");
}

#[test]
fn bone_and_clip_typos_suggest_existing_names() {
    let dir = TempDir::new("err_names");
    build_action_gltf(dir.path(), "hero", [0.75, 0.45, 0.35, 1.0], 1.0);
    let model = esc(&dir.path().join("hero.gltf"));
    let bone = submit(&format!(
        r#"{{"op":"sample","model":"{model}","clip":"Action","bones":["hand_r"],"frames":[0]}}"#
    ));
    assert!(
        bone.contains("no bone or role 'hand_r'") && bone.contains("near: hand.R"),
        "{bone}"
    );
    let clip = submit(&format!(
        r#"{{"op":"sample","model":"{model}","clip":"action","bones":["hips"],"frames":[0]}}"#
    ));
    assert!(
        clip.contains("missing clip action") && clip.contains("'Action'"),
        "{clip}"
    );
}

#[test]
fn suggestions_prefer_case_and_substring_matches_over_loose_edits() {
    use formframe::discovery::suggest_closest;
    assert_eq!(suggest_closest("fov", ["pos", "fov_deg"]), Some("fov_deg"));
    assert_eq!(suggest_closest("fov", ["pos"]), None);
    assert_eq!(suggest_closest("walk", ["talk_loop", "Walk"]), Some("Walk"));
    assert_eq!(
        suggest_closest("hand_L", ["hand.R", "hand.L"]),
        Some("hand.L")
    );
}

#[test]
fn range_errors_report_got_and_allowed_bounds() {
    let job = formframe::parse(br#"{"op":"mesh-qa","model":"a.glb","stage":7}"#).unwrap();
    let err = formframe::validate::request(&job).unwrap_err().to_string();
    assert!(
        err.contains("stage") && err.contains("got 7") && err.contains("<= 4"),
        "{err}"
    );
}

#[test]
fn empty_stdin_and_bad_json_say_what_and_where() {
    let empty = run_cli(&["submit", "--standalone", "--json", "-"], Some(""), None);
    let out = String::from_utf8_lossy(&empty.stdout);
    assert!(
        out.contains("empty input") && !out.contains("float"),
        "{out}"
    );
    let bad = run_cli(
        &["submit", "--standalone", "--json", "-"],
        Some("{\n  \"op\": \"sample\",\n  \"model\" \"a.glb\"\n}"),
        None,
    );
    let out = String::from_utf8_lossy(&bad.stdout);
    assert!(
        out.contains("line 3") && out.contains("missing colon"),
        "{out}"
    );
}

#[test]
fn odd_mp4_size_names_side_and_even_alternatives() {
    let dir = TempDir::new("err_mp4");
    build_action_gltf(dir.path(), "hero", [0.75, 0.45, 0.35, 1.0], 1.0);
    let out = submit(&format!(
        r#"{{"op":"shot","model":"{}","clip":"Action","width":340,"height":341,"end_frame":2,"output":"{}","async":true}}"#,
        esc(&dir.path().join("hero.gltf")),
        esc(&dir.path().join("odd.mp4"))
    ));
    assert!(
        out.contains("height 341 is odd") && out.contains("340 or 342"),
        "{out}"
    );
}

#[test]
fn input_file_content_errors_name_field_file_and_path_inside() {
    let dir = TempDir::new("err_input_files");
    build_action_gltf(dir.path(), "hero", [0.75, 0.45, 0.35, 1.0], 1.0);
    let model = esc(&dir.path().join("hero.gltf"));
    for (name, body, want) in [
        ("empty.json", "", "empty input"),
        ("no_joints.json", "{}", "joints: expected an object"),
        (
            "line.json",
            r#"{"joints":{"hip":"x"}}"#,
            "joints.hip: expected an array",
        ),
        (
            "coord.json",
            r#"{"joints":{"hip":[[0,"a",0]]}}"#,
            "joints.hip[0]: expected [x, y, z]",
        ),
        (
            "short.json",
            r#"{"joints":{"hip":[[0,1,0],[0,1]]}}"#,
            "joints.hip[1]: expected [x, y, z]",
        ),
        (
            "fps.json",
            r#"{"fps":"30","joints":{"hip":[[0,1,0]]}}"#,
            "fps: expected finite number",
        ),
    ] {
        let path = esc(&dir.path().join(name));
        fs::write(dir.path().join(name), body).unwrap();
        for job in [
            format!(r#"{{"op":"contact-detect","tracks":"{path}"}}"#),
            format!(
                r#"{{"op":"retarget","model":"{model}","clip":"Action","tracks":"{path}","output":"{}"}}"#,
                esc(&dir.path().join("out.glb"))
            ),
        ] {
            let out = submit(&job);
            assert!(
                out.contains("tracks: ") && out.contains(name) && out.contains(want),
                "{out}"
            );
        }
    }
    let timing = dir.path().join("timing.json");
    fs::write(&timing, r#"{"tell_s":"0.1","hit_s":0.1,"recovery_s":0.5}"#).unwrap();
    let out = submit(&format!(
        r#"{{"op":"game-timing","timing":"{}","source_tell":60,"source_hit":70,"source_end":154,"dry_run":true}}"#,
        esc(&timing)
    ));
    assert!(
        out.contains("timing: ")
            && out.contains("timing.json")
            && out.contains("timing.tell_s: expected number"),
        "{out}"
    );
}

#[test]
fn non_json_job_argument_shows_the_job_to_write() {
    let dir = TempDir::new("err_job_arg");
    let glb = dir.path().join("x.glb");
    fs::write(&glb, b"glTF\x02\x00\x00\x00\xff\xfe\x00\x01").unwrap();
    let out = run_cli(
        &["inspect", "--standalone", "--json", &glb.to_string_lossy()],
        None,
        None,
    );
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(!out.status.success(), "{text}");
    let err = formframe::parse(text.lines().last().unwrap_or("").as_bytes()).unwrap()["error"]
        .s()
        .unwrap()
        .to_owned();
    assert!(
        err.contains("is not a job JSON file") && !err.contains("utf-8"),
        "{err}"
    );
    let job = err
        .split("Write ")
        .nth(1)
        .and_then(|s| s.split(" to job.json").next())
        .unwrap();
    let job = formframe::parse(job.as_bytes()).unwrap();
    assert_eq!(job["op"].s().unwrap(), "inspect", "{err}");
    assert_eq!(job["model"].s().unwrap(), glb.to_string_lossy(), "{err}");
    // A real job with a JSON mistake still gets the parser's line and column.
    let bad = dir.path().join("bad.json");
    fs::write(&bad, "{\"op\": \"sample\" \"model\": \"a.glb\"}").unwrap();
    let out = run_cli(
        &["submit", "--standalone", "--json", &bad.to_string_lossy()],
        None,
        None,
    );
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        text.contains("bad.json") && text.contains("line 1") && text.contains("missing comma"),
        "{text}"
    );
}

#[test]
fn op_help_is_short_usage_and_schema_flag_gives_the_full_schema() {
    let out = run_cli(&["retarget", "--help"], None, None);
    let help = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && help.len() < 2048,
        "{} bytes: {help}",
        help.len()
    );
    for want in [
        "model",
        "tracks",
        "clip",
        "output",
        "formframe tool describe --op retarget",
        "formframe tool template retarget",
        "formframe retarget --schema",
    ] {
        assert!(help.contains(want), "missing {want}: {help}");
    }
    let out = run_cli(&["shot", "--schema"], None, None);
    let schema = formframe::parse(&out.stdout).unwrap();
    assert!(
        schema["properties"]["camera"] != formframe::J::Null,
        "{schema:?}"
    );
}

#[test]
fn accessor_errors_say_what_they_got() {
    let j = formframe::parse(br#"{"p":[0,1],"s":"x"}"#).unwrap();
    let dim = j["p"].numbers::<3>().unwrap_err().to_string();
    assert!(
        dim.contains("expected 3 numbers") && dim.contains("got 2"),
        "{dim}"
    );
    let num = j["s"].f().unwrap_err().to_string();
    assert!(num.contains("got string \"x\""), "{num}");
    let bin = formframe::parse(&[0x67, 0x6c, 0xff, 0xfe])
        .unwrap_err()
        .to_string();
    assert!(
        bin.contains("not JSON text") && bin.contains("byte 2"),
        "{bin}"
    );
}

#[test]
fn a_dry_run_refuses_what_the_run_refuses() {
    let dir = TempDir::new("err_dry_parity");
    build_action_gltf(dir.path(), "hero", [0.75, 0.45, 0.35, 1.0], 1.0);
    let model = esc(&dir.path().join("hero.gltf"));
    let out = esc(&dir.path().join("o.mp4"));
    // fps outside 1..240 and an odd mp4 size were refused only on async submit before.
    // The fps text holds once the lead applies v1's schema patch (shot.fps minimum 1, maximum 240).
    for (extra, want) in [
        (r#""fps":0.5"#, "shot.fps: value outside documented range"),
        (r#""width":641,"height":360"#, "even"),
    ] {
        let job = format!(
            r#"{{"op":"shot","model":"{model}","output":"{out}","start_frame":0,"end_frame":4,{extra}}}"#
        );
        let r = run_cli(
            &["submit", "--standalone", "--dry-run", "--json", "-"],
            Some(&job),
            None,
        );
        let text = String::from_utf8_lossy(&r.stdout);
        assert!(
            !r.status.success() && text.contains(want),
            "{extra}: {text}"
        );
    }
}

#[test]
fn photoreal_only_input_is_named_and_described() {
    let run = |args: &[&str]| {
        let out = run_cli(args, None, None);
        format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    };
    let text = run(&["shot", "a.json", "--photoreal", "on", "--gloss", "1"]);
    assert!(text.contains("--gloss") && text.contains("--spp"), "{text}");

    let fields = "camera,path_materials,path_materials.emission";
    for mode in ["--compact", "--full"] {
        let text = run(&[
            "tool", "describe", "--op", "shot", "--fields", fields, mode, "--json",
        ]);
        assert!(
            text.contains("--photoreal on") && !text.contains("\"error\""),
            "{text}"
        );
    }
    let text = run(&["tool", "search", "path_materials", "--json"]);
    assert!(text.contains("\"path\":\"path_materials\""), "{text}");
    let text =
        submit(r#"{"op":"shot","model":"a.glb","path_materials":[],"output":"a.png","frame":0}"#);
    assert!(text.contains("--photoreal on"), "{text}");
}

#[test]
fn a_reader_that_closes_the_pipe_does_not_fail_the_command() {
    use std::process::{Command, Stdio};
    let mut child = Command::new(env!("CARGO_BIN_EXE_formframe"))
        .args(["schema"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stdout.take());
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");
}
