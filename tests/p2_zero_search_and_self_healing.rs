//! Phase 2 integration tests: compact capability map, `@facet` drilldown,
//! structured self-healing validation hints, `JobControl --dry-run`, and 42/42
//! minimal template pipe validation.
mod common;

use common::{TempDir, run_cli};
use formframe::{
    J, parse,
    spec::{OPS, capability::all_facet_tags},
};
use std::fs;

fn submit_stdin(stdin: &str) -> (Option<i32>, J) {
    let out = run_cli(
        &["submit", "--standalone", "--dry-run", "--json", "-"],
        Some(stdin),
        None,
    );
    let code = out.status.code();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let parsed = parse(stdout.as_bytes()).unwrap_or_else(|e| {
        panic!("expected valid JSON from submit --dry-run (code={code:?}): {e}\nstdout: {stdout}\nstderr: {}", String::from_utf8_lossy(&out.stderr))
    });
    (code, parsed)
}

#[test]
fn capability_map_init_index_and_agents_block_stay_under_budget() {
    let ops: Vec<&str> = OPS.iter().map(|o| o.name).collect();
    assert_eq!(ops.len(), 42);
    let facets = all_facet_tags();
    assert_eq!(facets.len(), 12);

    // 1. formframe init
    let init = run_cli(&["init"], None, None);
    assert!(
        init.status.success(),
        "init failed: {}",
        String::from_utf8_lossy(&init.stderr)
    );
    let init_txt = String::from_utf8_lossy(&init.stdout);
    let init_trimmed = init_txt.trim();
    assert!(
        init_trimmed.len() <= 2_560,
        "formframe init exceeds 2560 B ({} B)",
        init_trimmed.len()
    );
    for op in &ops {
        assert!(
            init_trimmed.contains(op),
            "formframe init missing op '{op}'"
        );
    }
    for tag in &facets {
        assert!(
            init_trimmed.contains(tag),
            "formframe init missing facet '{tag}'"
        );
    }

    // 2. formframe tool index --json
    let idx = run_cli(&["tool", "index", "--json"], None, None);
    assert!(
        idx.status.success(),
        "tool index failed: {}",
        String::from_utf8_lossy(&idx.stderr)
    );
    let idx_txt = String::from_utf8_lossy(&idx.stdout);
    let idx_trimmed = idx_txt.trim();
    assert!(
        idx_trimmed.len() <= 2_560,
        "tool index --json exceeds 2560 B ({} B)",
        idx_trimmed.len()
    );
    let lower = idx_trimmed.to_ascii_lowercase();
    for banned in ["must", "always", "never", "should"] {
        assert!(
            !lower.contains(banned),
            "tool index --json contains prescriptive word '{banned}': {idx_trimmed}"
        );
    }
    let idx_j = parse(idx_trimmed.as_bytes()).expect("tool index JSON");
    assert_ne!(idx_j["facets"], J::Null, "tool index missing facets");
    assert_ne!(idx_j["presets"], J::Null, "tool index missing presets");
    for op in &ops {
        assert!(idx_trimmed.contains(op), "tool index missing op '{op}'");
    }
    for tag in &facets {
        assert!(
            idx_trimmed.contains(tag),
            "tool index missing facet '{tag}'"
        );
    }

    // 3. AGENTS.md <!-- BEGIN OPSPEC CAPABILITY MAP --> block
    let agents_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("AGENTS.md");
    let agents = fs::read_to_string(&agents_path).expect("read AGENTS.md");
    let begin = "<!-- BEGIN OPSPEC CAPABILITY MAP -->";
    let end = "<!-- END OPSPEC CAPABILITY MAP -->";
    let start = agents.find(begin).expect("AGENTS.md missing BEGIN marker");
    let stop = agents.find(end).expect("AGENTS.md missing END marker");
    let block = &agents[start..stop + end.len()];
    assert!(
        block.len() <= 2_560,
        "AGENTS.md capability map block exceeds 2560 B ({} B)",
        block.len()
    );
    for op in &ops {
        assert!(block.contains(op), "AGENTS.md block missing op '{op}'");
    }
    for tag in &facets {
        assert!(block.contains(tag), "AGENTS.md block missing facet '{tag}'");
    }
}

#[test]
fn facet_drilldown_expands_groups_and_reports_errors() {
    let describe = |op: &str, fields: &str| {
        run_cli(
            &["tool", "describe", "--op", op, "--fields", fields, "--json"],
            None,
            None,
        )
    };

    // @time_warp_hitstop on shot
    let out = describe("shot", "@time_warp_hitstop");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    let j = parse(&out.stdout).unwrap();
    for f in [
        "time_scale_keys",
        "hitstops",
        "lens.motion_blur",
        "start_frame",
        "end_frame",
    ] {
        assert_ne!(
            j["fields"][f],
            J::Null,
            "missing field '{f}' in {}",
            j.dump()
        );
    }
    assert_ne!(
        j["facets"]["@time_warp_hitstop"],
        J::Null,
        "missing facets metadata"
    );

    // @photoreal_static on shot includes cli note `--photoreal on`
    let out = describe("shot", "@photoreal_static");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    let j = parse(&out.stdout).unwrap();
    let cli_note = j["facets"]["@photoreal_static"]["cli"]
        .s()
        .expect("cli note missing on @photoreal_static");
    assert!(cli_note.contains("--photoreal on"), "{cli_note}");

    // Mixing regular field + @facet
    let out = describe("shot", "fps,@npr_ink");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    let j = parse(&out.stdout).unwrap();
    assert_ne!(j["fields"]["fps"], J::Null);
    assert_ne!(j["fields"]["outline"], J::Null);
    assert_ne!(j["facets"]["@npr_ink"], J::Null);

    // Wrong owning op
    let out = describe("clip-edit", "@npr_ink");
    assert!(!out.status.success());
    let j = parse(&out.stdout).unwrap();
    let err = j["error"].s().unwrap();
    assert!(err.contains("shot"), "expected owning op 'shot': {err}");

    // Closest @facet typo suggestion
    let out = describe("shot", "@cam_rig");
    assert!(!out.status.success());
    let j = parse(&out.stdout).unwrap();
    let err = j["error"].s().unwrap();
    assert!(err.contains("@camera_rig"), "expected '@camera_rig': {err}");

    // Regular field query without @facet omits "facets"
    let out = describe("shot", "camera");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    let j = parse(&out.stdout).unwrap();
    assert_eq!(
        j["facets"],
        J::Null,
        "facets should be omitted without @facet"
    );
}

#[test]
fn self_healing_validation_hints_and_missing_file_contract() {
    let cases: &[(&str, &str, Option<&str>)] = &[
        (
            r#"{"op":"shot","model":"a.glb","output":"f.png","frame":0,"forma":true}"#,
            "format",
            Some("describe"),
        ),
        (
            r#"{"op":"shot","model":"a.glb","output":"f.png","frame":0,"slow_motion":true}"#,
            "time_scale_keys",
            Some("describe"),
        ),
        (
            r#"{"op":"shot","model":"a.glb","output":"f.png","frame":0,"direct":{"physics":true},"slowmo":true}"#,
            "time_scale_keys",
            Some("direct.physics"),
        ),
        (
            r#"{"op":"shot","model":"a.glb","output":"f.png","frame":0,"fur":true}"#,
            "shell_dynamics",
            Some("describe"),
        ),
        (
            r#"{"op":"shot","model":"a.glb","output":"f.png","frame":0,"fog_2d":true}"#,
            "vfx_fluid_2d",
            Some("describe"),
        ),
        (
            r#"{"op":"shot","model":"a.glb","output":"f.png","frame":0,"motion_blur":true}"#,
            "lens.motion_blur",
            Some("describe"),
        ),
        (
            r#"{"op":"forma","script":"b = box(1,1,1)","output":"m.glb"}"#,
            "make-model",
            Some("make-model spec"),
        ),
        (
            r#"{"op":"shot","output":"f.png","frame":0,"actors":[{"model":"a.glb","cloth_sway":{"material":"m","SkirtHz":3}}]}"#,
            "actors.cloth_sway",
            Some("SkirtWindDrag"),
        ),
        (
            r#"{"op":"mesh-polish","model":"a.glb","output":"b.glb","bevel_raduis":0.01}"#,
            "bevel_radius",
            Some("describe"),
        ),
        (
            r#"{"op":"shot","model":"a.glb","output":"f.png","frame":0,"tonemap_mode":"acse"}"#,
            "aces",
            Some("tonemap_mode"),
        ),
    ];

    for &(job, want_dym, want_hint_needle) in cases {
        let (code, j) = submit_stdin(job);
        assert_eq!(code, Some(1), "expected exit 1 for {job}, got {j:?}");
        let dym = j["did_you_mean"]
            .s()
            .unwrap_or_else(|_| panic!("missing did_you_mean for {job}: {}", j.dump()));
        if let Some((_, suggestion)) = j["error"].s().unwrap().split_once("did you mean '") {
            assert_eq!(
                suggestion.split_once(char::from(39)).unwrap().0,
                dym,
                "{job}"
            );
        }
        assert_eq!(dym, want_dym, "job={job}, reply={}", j.dump());
        let hint = j["hint"]
            .s()
            .unwrap_or_else(|_| panic!("missing hint for {job}: {}", j.dump()));
        assert!(!hint.is_empty(), "empty hint for {job}");
        if let Some(needle) = want_hint_needle {
            assert!(
                hint.contains(needle),
                "hint for {job} missing '{needle}': {hint}"
            );
        }
    }

    let (code, clock) = submit_stdin(
        r#"{"op":"shot","model":"a.glb","output":"f.png","frame":0,"direct":{"physics":true},"time_scale_keys":[{"t":0,"scale":0.25}]}"#,
    );
    assert_eq!(code, Some(1));
    assert!(
        clock["hint"].s().is_ok_and(|s| s.contains("120 fps")),
        "{clock:?}"
    );

    // Check JobControl rejects non-boolean dry_run (without --dry-run CLI flag overwriting it)
    let out = run_cli(
        &["submit", "--standalone", "--json", "-"],
        Some(r#"{"op":"job-status","job_id":"j1","dry_run":"yes"}"#),
        None,
    );
    let j = parse(&out.stdout).unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", j.dump());
    assert!(
        j["error"].s().unwrap_or("").contains("expected boolean"),
        "{}",
        j.dump()
    );

    // Missing input file MUST NOT gain "hint" or "did_you_mean"
    let dir = TempDir::new("p2_missing_input");
    let missing = dir.path().join("nope.glb");
    let job = format!(
        r#"{{"op":"inspect","model":"{}"}}"#,
        missing.to_string_lossy().replace('\\', "\\\\")
    );
    let out = run_cli(&["submit", "--standalone", "--json", "-"], Some(&job), None);
    assert_eq!(out.status.code(), Some(1));
    let j = parse(&out.stdout).unwrap();
    assert_eq!(j["hint"], J::Null, "missing file gained hint: {}", j.dump());
    assert_eq!(
        j["did_you_mean"],
        J::Null,
        "missing file gained did_you_mean: {}",
        j.dump()
    );
}

#[test]
fn all_42_minimal_templates_pipe_into_submit_dry_run_cleanly() {
    assert_eq!(OPS.len(), 42);
    let dir = TempDir::new("p2_42_templates");
    let mut passed_zero = Vec::new();
    let mut missing_input_only = Vec::new();

    for op_spec in OPS {
        let op = op_spec.name;
        let tmpl_out = run_cli(
            &["tool", "template", op, "--minimal", "--json"],
            None,
            Some(dir.path()),
        );
        assert!(
            tmpl_out.status.success(),
            "template failed for {op}: {}",
            String::from_utf8_lossy(&tmpl_out.stdout)
        );
        let tmpl = String::from_utf8_lossy(&tmpl_out.stdout);
        let sub_out = run_cli(
            &["submit", "--standalone", "--dry-run", "--json", "-"],
            Some(&tmpl),
            Some(dir.path()),
        );
        let stdout = String::from_utf8_lossy(&sub_out.stdout);
        let j = parse(stdout.as_bytes())
            .unwrap_or_else(|e| panic!("invalid JSON for op '{op}': {e}\nstdout={stdout}"));
        let code = sub_out.status.code();
        if code == Some(0) {
            passed_zero.push(op);
        } else {
            let err = j["error"].s().unwrap_or("");
            assert!(
                !err.contains("unknown field")
                    && !err.contains("supply required field")
                    && !err.contains("expected ")
                    && !err.contains("choose one of"),
                "op '{op}' failed schema validation on unmodified minimal template!\nerror={err}\ntemplate={tmpl}"
            );
            assert!(
                err.contains("file not found")
                    || err.contains("missing input")
                    || err.contains("missing"),
                "op '{op}' failed with non-missing-input error on minimal template!\nerror={err}\ntemplate={tmpl}"
            );
            missing_input_only.push(op);
        }
    }

    assert_eq!(passed_zero.len() + missing_input_only.len(), 42);
    for op in [
        "make-model",
        "shot",
        "edit",
        "sound",
        "job-status",
        "job-wait",
        "job-cancel",
        "job-list",
    ] {
        assert!(
            passed_zero.contains(&op),
            "expected op '{op}' to exit 0 on dry-run; passed_zero={passed_zero:?}"
        );
    }
    assert_eq!(
        passed_zero.len(),
        8,
        "unexpected zero-exit set: {passed_zero:?}"
    );
    assert_eq!(
        missing_input_only.len(),
        34,
        "unexpected missing-input set: {missing_input_only:?}"
    );
}

#[test]
fn minimal_shot_needs_no_asset_or_edits() {
    let dir = TempDir::new("p5_empty");
    let template = run_cli(
        &["tool", "template", "shot", "--minimal", "--json"],
        None,
        Some(dir.path()),
    );
    assert!(template.status.success());
    let response = run_cli(
        &["submit", "--dry-run", "--json", "-"],
        Some(std::str::from_utf8(&template.stdout).unwrap()),
        Some(dir.path()),
    );
    assert!(
        response.status.success(),
        "{}",
        String::from_utf8_lossy(&response.stdout)
    );
    assert!(dir.path().read_dir().unwrap().next().is_none());
}
