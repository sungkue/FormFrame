//! Batch conditions: `only_if_pass` reads pass/ok verdicts and runs, saying so in `adjusted`, when
//! the dependency carries no verdict; `only_if` compares numbers the caller picks.
mod common;
use common::{
    TempDir, esc_path,
    fixtures::build_action_gltf,
    json::{Val, parse_json},
    run_cli,
};
use std::{fs, path::Path};

/// One action `a/v1` of `steps` (a JSON array) under `<dir>/out`: (exit ok, stdout).
fn batch(dir: &Path, steps: &str, dry: bool) -> (bool, String) {
    let job = format!(
        r#"{{"op":"batch","root_dir":"{}","actions":[{{"name":"a","version":"v1","steps":{steps}}}]}}"#,
        esc_path(&dir.join("out"))
    );
    let mut args = vec!["submit", "--standalone"];
    if dry {
        args.push("--dry-run");
    }
    args.extend(["--json", "-"]);
    let out = run_cli(&args, Some(job.as_str()), Some(dir));
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
    )
}

fn step_records(stdout: &str) -> Vec<Val> {
    parse_json(stdout).get("result").get("actions").as_arr()[0]
        .get("steps")
        .as_arr()
        .to_vec()
}

fn hero(dir: &TempDir) -> String {
    build_action_gltf(dir.path(), "hero", [0.75, 0.45, 0.35, 1.0], 1.0);
    esc_path(&dir.path().join("hero.gltf"))
}

fn probe(model: &str, id: &str, extra: &str) -> String {
    format!(r#"{{"id":"{id}","op":"inspect","model":"{model}","compact":true{extra}}}"#)
}

#[test]
fn only_if_pass_runs_after_a_clean_framing_qa() {
    let dir = TempDir::new("thin_p1_fqa");
    let model = hero(&dir);
    let fqa = format!(
        r#"{{"id":"fqa","op":"framing-qa","model":"{model}","clip":"Action","fps":30,"start_frame":0,"end_frame":2,"width":320,"height":180,"camera":{{"pos":[0,1,8],"target":[0,0.9,0]}}}}"#
    );
    let steps = format!(
        r#"[{fqa},{}]"#,
        probe(&model, "after", r#","only_if_pass":"@fqa""#)
    );
    let (ok, out) = batch(dir.path(), &steps, false);
    assert!(ok, "{out}");
    let rows = step_records(&out);
    let qa = parse_json(&fs::read_to_string(rows[0].get("product").as_str()).unwrap());
    assert_eq!(
        *qa.get("status"),
        Val::Str("ok".into()),
        "fixture must frame cleanly (or framing-qa dropped its default status): {qa:?}"
    );
    assert_eq!(rows[1].get("status").as_str(), "executed", "{out}");
    assert_eq!(*rows[1].get("adjusted"), Val::Null, "{out}");
}

#[test]
fn only_if_pass_on_a_step_without_verdict_runs_and_reports_it() {
    let dir = TempDir::new("thin_p1_noverdict");
    let model = hero(&dir);
    let steps = format!(
        "[{},{}]",
        probe(&model, "probe", ""),
        probe(&model, "after", r#","only_if_pass":"@probe""#)
    );
    for want in ["executed", "cached"] {
        let (ok, out) = batch(dir.path(), &steps, false);
        assert!(ok, "{out}");
        let records = step_records(&out);
        let after = &records[1];
        assert_eq!(after.get("status").as_str(), want, "{out}");
        let rows = after.get("adjusted").as_arr();
        assert_eq!(rows.len(), 1, "{out}");
        assert_eq!(
            rows[0].get("field").as_str(),
            "actions.0.steps.1.only_if_pass"
        );
        assert_eq!(rows[0].get("got").as_str(), "@probe");
        assert_eq!(*rows[0].get("used"), Val::Null);
        assert_eq!(rows[0].get("why").as_str(), "dependency_has_no_verdict");
    }
}

#[test]
fn only_if_runs_or_skips_on_the_numbers_it_reads() {
    let dir = TempDir::new("thin_p1_only_if");
    let model = hero(&dir);
    let steps = format!(
        "[{},{},{}]",
        probe(&model, "probe", ""),
        probe(
            &model,
            "met",
            r#","only_if":["@probe.result.node_count",">",0]"#
        ),
        probe(
            &model,
            "unmet",
            r#","only_if":[["@probe.result.node_count",">",1000],["@probe.result.node_count",">=",1]]"#
        )
    );
    let (ok, out) = batch(dir.path(), &steps, false);
    assert!(ok, "{out}");
    let rows = step_records(&out);
    let node_count = parse_json(&fs::read_to_string(rows[0].get("product").as_str()).unwrap())
        .get("node_count")
        .as_f64();
    assert_eq!(rows[1].get("status").as_str(), "executed", "{out}");
    let unmet = &rows[2];
    assert_eq!(unmet.get("status").as_str(), "skipped", "{out}");
    assert!(
        unmet.get("reason").as_str().starts_with("only_if:"),
        "{out}"
    );
    let checked = unmet.get("only_if").as_arr();
    assert_eq!(checked.len(), 2, "{out}");
    assert_eq!(checked[0].get("ref").as_str(), "@probe.result.node_count");
    assert_eq!(checked[0].get("op").as_str(), ">");
    assert_eq!(checked[0].get("value").as_f64(), 1000.0);
    assert_eq!(checked[0].get("got").as_f64(), node_count);
    assert!(!checked[0].get("holds").as_bool());
    assert!(checked[1].get("holds").as_bool());
    let step_dir = dir.path().join("out").join("a").join("v1").join("steps");
    assert!(step_dir.join("met.json").is_file(), "{out}");
    assert!(!step_dir.join("unmet.json").exists(), "{out}");
}

#[test]
fn only_if_on_a_missing_path_fails_before_the_step_runs() {
    let dir = TempDir::new("thin_p1_missing");
    let model = hero(&dir);
    let steps = format!(
        "[{},{}]",
        probe(&model, "probe", ""),
        probe(
            &model,
            "bad",
            r#","only_if":["@probe.result.no_such_field","<",1]"#
        )
    );
    let (ok, out) = batch(dir.path(), &steps, false);
    assert!(!ok, "{out}");
    assert!(out.contains("@probe.result.no_such_field"), "{out}");
    let step_dir = dir.path().join("out").join("a").join("v1").join("steps");
    assert!(step_dir.join("probe.json").is_file(), "{out}");
    assert!(!step_dir.join("bad.json").exists(), "{out}");
}

#[test]
fn dry_run_checks_only_if_shape_and_reference() {
    let dir = TempDir::new("thin_p1_dry");
    let model = hero(&dir);
    let job = |cond: &str| {
        format!(
            "[{},{}]",
            probe(&model, "probe", ""),
            probe(&model, "next", &format!(r#","only_if":{cond}"#))
        )
    };
    let (ok, out) = batch(
        dir.path(),
        &job(r#"["@probe.result.node_count",">",0]"#),
        true,
    );
    assert!(ok, "{out}");
    assert!(
        step_records(&out)
            .iter()
            .all(|s| s.get("status").as_str() == "planned"),
        "{out}"
    );
    let (ok, out) = batch(
        dir.path(),
        &job(r#"["@probe.result.node_count","~",0]"#),
        true,
    );
    assert!(!ok && out.contains("step next: only_if: expected"), "{out}");
    let (ok, out) = batch(
        dir.path(),
        &job(r#"["@nope.result.node_count",">",0]"#),
        true,
    );
    assert!(!ok && out.contains("unknown previous step @nope"), "{out}");
}

#[test]
fn score_step_thresholds_replace_the_whole_action_table() {
    let dir = TempDir::new("batch_thresholds");
    let model = hero(&dir);
    let job = format!(
        r#"{{"op":"batch","root_dir":"out","actions":[{{"name":"a","version":"v1",
            "thresholds":{{"jitter_m_s2":{{"warn":0.01,"fail":0.02}}}},
            "steps":[
                {{"id":"inherited","op":"score","model":"{model}","clip":"Action","config":{{}}}},
                {{"id":"own","op":"score","model":"{model}","clip":"Action","config":{{}},
                  "thresholds":{{"foot_slide_cm":{{"warn":1,"fail":2}}}}}}
            ]}}]}}"#
    );
    let (out, _) = common::run_cli_parsed(dir.path(), Some(1), &job);
    let rows = step_records(&out);
    let threshold = |row: &Val| {
        let score = parse_json(&fs::read_to_string(row.get("product").as_str()).unwrap());
        score
            .get("metrics")
            .get("jitter_m_s2")
            .get("threshold")
            .clone()
    };
    assert_eq!(threshold(&rows[0]).get("fail").as_f64(), 0.02);
    let defaults = parse_json(include_str!("../profiles/thresholds.json"));
    assert_eq!(&threshold(&rows[1]), defaults.get("jitter_m_s2"));
}

#[test]
fn cached_step_reports_only_the_current_condition() {
    let dir = TempDir::new("batch_condition_cache");
    let model = hero(&dir);
    let gate = r#","only_if_pass":"@probe""#;
    for (status, first, second) in [("executed", gate, ""), ("cached", "", gate)] {
        let steps = format!(
            "[{},{},{}]",
            probe(&model, "probe", ""),
            probe(&model, "first", first),
            probe(&model, "second", second)
        );
        let (ok, out) = batch(dir.path(), &steps, false);
        assert!(ok, "{out}");
        let rows = step_records(&out);
        for (i, condition) in [(1, first), (2, second)] {
            assert_eq!(rows[i].get("status").as_str(), status, "{out}");
            let notes = rows[i].get("adjusted").as_arr_or_empty();
            if condition.is_empty() {
                assert!(notes.is_empty(), "{out}");
            } else {
                assert_eq!(notes.len(), 1, "{out}");
                assert_eq!(notes[0].get("why").as_str(), "dependency_has_no_verdict");
                assert_eq!(
                    notes[0].get("field").as_str(),
                    format!("actions.0.steps.{i}.only_if_pass")
                );
            }
        }
    }
}

#[test]
fn shot_state_is_a_planned_input_and_cannot_be_written_twice() {
    let dir = TempDir::new("batch_state");
    let model = hero(&dir);
    let shot = format!(r#""op":"shot","model":"{model}","frame":0,"size":64,"renderer":"cpu""#);
    let steps = format!(
        r#"[{{"id":"a",{shot},"state_out":"cut.json"}},
            {{"id":"b",{shot},"initial_state":"cut.json"}}]"#
    );
    let (ok, out) = batch(dir.path(), &steps, true);
    assert!(ok, "{out}");
    let rows = step_records(&out);
    assert_eq!(rows[1].get("status").as_str(), "planned");
    let needs = rows[1].get("needs").as_arr();
    assert_eq!(needs.len(), 1);
    assert!(Path::new(needs[0].as_str()).ends_with("cut.json"));
    assert_eq!(rows[1].get("unchecked").as_arr()[0].as_str(), "op_dry_run");
    let conflict = steps.replace("initial_state", "state_out");
    for dry in [true, false] {
        let (ok, out) = batch(dir.path(), &conflict, dry);
        assert!(!ok && out.contains("duplicate output path"), "{out}");
        assert!(!dir.path().join("cut.json").exists());
    }
    for status in ["executed", "cached"] {
        let (ok, out) = batch(dir.path(), &steps, false);
        assert!(ok, "{out}");
        assert!(
            step_records(&out)
                .iter()
                .all(|r| r.get("status").as_str() == status)
        );
    }
}

#[test]
fn batch_preview_leaves_trajectory_paths_free_for_the_run() {
    let dir = TempDir::new("batch_trajectory");
    let model = hero(&dir);
    let steps = format!(
        r#"[{{"id":"a","op":"shot","model":"{model}","frame":0,"size":64,"renderer":"cpu","trajectory_out":"a.json"}},
            {{"id":"b","op":"shot","model":"{model}","frame":0,"passes":[],"renderer":"cpu","trajectory_out":"b.json"}}]"#
    );
    for (dry, status) in [(true, "planned"), (false, "executed"), (false, "cached")] {
        let (ok, out) = batch(dir.path(), &steps, dry);
        assert!(ok, "{out}");
        assert!(
            step_records(&out)
                .iter()
                .all(|r| r.get("status").as_str() == status)
        );
        for path in ["a.json", "b.json"] {
            assert_eq!(dir.path().join(path).is_file(), !dry, "{out}");
        }
    }
}

#[test]
fn changed_contact_sheet_invalidates_a_cached_shot() {
    let dir = TempDir::new("batch_sheet");
    let model = hero(&dir);
    let steps = format!(
        r#"[{{"id":"a","op":"shot","model":"{model}","format":"png_seq","end_frame":7,"size":64,"renderer":"cpu"}}]"#
    );
    let (ok, out) = batch(dir.path(), &steps, false);
    assert!(ok, "{out}");
    let rows = step_records(&out);
    let sheet = rows[0].get("sheet").as_str();
    assert!(Path::new(sheet).is_file());
    let receipt = parse_json(&fs::read_to_string(rows[0].get("receipt").as_str()).unwrap());
    assert_eq!(receipt.get("files").get(sheet).as_str().len(), 64);
    fs::write(sheet, "changed").unwrap();
    for dry in [true, false] {
        let (ok, out) = batch(dir.path(), &steps, dry);
        assert!(!ok && out.contains("cached output changed"), "{out}");
    }
}
