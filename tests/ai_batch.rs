mod common;
use common::{TempDir, fixtures::build_action_gltf, json::parse_json, run_cli};
use std::{fs, path::Path};

fn batch(dir: &Path, actions: &str, dry: bool, success: bool) -> common::json::Val {
    let job = format!(r#"{{"op":"batch","root_dir":"out","dry_run":{dry},"actions":[{actions}]}}"#);
    let out = run_cli(
        &["submit", "--standalone", "--threads", "2", "--json", "-"],
        Some(&job),
        Some(dir),
    );
    let text = String::from_utf8(out.stdout).unwrap();
    assert_eq!(out.status.success(), success, "{text}");
    parse_json(&text)
}

#[test]
fn batch_reuses_builtin_meshes_and_checks_preview_and_probe_hashes() {
    let tmp = TempDir::new("batch_side_files");
    let dir = tmp.path();
    let action = r#"{"name":"a","version":"v1","steps":[
        {"id":"mesh","op":"make-model","script":"pillar = box(0.2,1,0.2)","preview":"view.png","preview_size":384},
        {"id":"still","op":"shot","model":"@mesh","frame":3,"size":64,"renderer":"cpu","probe_json":"probe.jsonl",
          "only_if":["@mesh.result.bbox.size_m.1",">",0],
          "vfx_particles":[{"kind":"mesh","model":"builtin:rock","pos":[0,1,0],"speed":0,"gravity":0,"count":2,"t0":0,"life_s":2}]}
    ]}"#;
    for (dry, want) in [(true, "planned"), (false, "executed"), (false, "cached")] {
        let res = batch(dir, action, dry, true);
        let steps = res.get("result").get("actions").as_arr()[0]
            .get("steps")
            .as_arr();
        assert_eq!(steps.len(), 2);
        for (row, file) in steps.iter().zip(["view.png", "probe.jsonl"]) {
            assert_eq!(row.get("status").as_str(), want);
            let path = dir.join(file);
            if dry {
                assert!(!path.exists());
            } else {
                let receipt = parse_json(&fs::read_to_string(row.get("receipt").as_str()).unwrap());
                assert_eq!(
                    receipt
                        .get("files")
                        .get(path.to_str().unwrap())
                        .as_str()
                        .len(),
                    64
                );
            }
        }
    }
    fs::write(dir.join("view.png"), b"changed").unwrap();
    for dry in [true, false] {
        let res = batch(dir, action, dry, false);
        assert!(res.get("error").as_str().contains("cached output changed"));
    }
}

#[test]
fn batch_rig_auto_returns_the_existing_skin_qa_as_json() {
    let tmp = TempDir::new("batch_rig_auto");
    let dir = tmp.path();
    build_action_gltf(dir, "hero", [0.7, 0.5, 0.3, 1.], 1.);
    let action =
        r#"{"name":"a","version":"v1","steps":[{"id":"qa","op":"rig","model":"hero.gltf"}]}"#;
    for (dry, want) in [(true, "planned"), (false, "executed"), (false, "cached")] {
        let res = batch(dir, action, dry, true);
        let row = &res.get("result").get("actions").as_arr()[0]
            .get("steps")
            .as_arr()[0];
        assert_eq!(row.get("status").as_str(), want);
        let product = Path::new(row.get("product").as_str());
        assert!(product.ends_with("steps/qa.json"));
        if dry {
            assert!(!product.exists());
        } else {
            let qa = parse_json(&fs::read_to_string(product).unwrap());
            assert_eq!(qa.get("mode").as_str(), "qa_only");
            assert!(qa.get("rig_qa").get("weight_spike_pct").as_f64() >= 0.);
        }
    }
    assert!(!dir.join("out/a/v1/assets/qa.glb").exists());
}

#[test]
fn deferred_rig_auto_resolves_the_product_before_dependents_read_it() {
    let tmp = TempDir::new("batch_queued_rig");
    let dir = tmp.path();
    let action = r#"{"name":"a","version":"v1","steps":[
        {"id":"mesh","op":"make-model","async":true,"script":"pillar = box(0.2,1,0.2) | move(0,0.5,0)"},
        {"id":"bind","op":"rig","async":true,"model":"@mesh","skeleton":"custom","binding":"euclidean",
         "bones":[{"name":"a","head":[0,0.1,0],"tail":[0,0.5,0]},{"name":"b","parent":"a","head":[0,0.5,0],"tail":[0,0.9,0]}]},
        {"id":"qa","op":"rig","async":true,"model":"@bind"}
    ]}"#;
    let reply = batch(dir, action, false, true);
    let steps = reply.get("result").get("actions").as_arr()[0]
        .get("steps")
        .as_arr();
    assert!(steps.iter().all(|s| s.get("status").as_str() == "queued"));
    assert_eq!(steps[2].get("product"), &common::json::Val::Null);
    // Shared standalone requests return as soon as the chain is queued.
    let wait = format!(
        r#"{{"op":"job-wait","job_id":{},"timeout_ms":30000}}"#,
        common::json_quote(steps[2].get("job_id").as_str())
    );
    let waited = common::run_cli_checked(dir, None, &wait);
    assert_eq!(
        waited.get("result").get("jobs").as_arr()[0]
            .get("status")
            .as_str(),
        "done",
        "{waited:?}"
    );
    let report = dir.join("out/a/v1/steps/qa.json");
    let qa = parse_json(&fs::read_to_string(&report).unwrap());
    assert_eq!(qa.get("mode").as_str(), "qa_only");
    let plan = batch(dir, action, true, true);
    let row = &plan.get("result").get("actions").as_arr()[0]
        .get("steps")
        .as_arr()[2];
    assert_eq!(Path::new(row.get("product").as_str()), report);
}

#[test]
fn batch_rejects_output_redirection_and_cross_action_collisions_before_writes() {
    let tmp = TempDir::new("batch_owned");
    let dir = tmp.path();
    let start = r#"{"name":"a","version":"v1","steps":[{"id":"view","op":"start","model":"hero.gltf","cameras":"mine.json"}]}"#;
    let duplicate = r#"{"name":"a","version":"v1","steps":[{"id":"one","op":"make-model","script":"a = box(1,1,1)","preview":"same.png"}]},
        {"name":"b","version":"v1","steps":[{"id":"two","op":"make-model","script":"b = box(2,2,2)","render":"same.png"}]}"#;
    for dry in [true, false] {
        assert!(
            batch(dir, start, dry, false)
                .get("error")
                .as_str()
                .contains("@view.cameras")
        );
        assert!(
            batch(dir, duplicate, dry, false)
                .get("error")
                .as_str()
                .contains("duplicate output path")
        );
        assert!(!dir.join("same.png").exists());
        assert!(!dir.join("out").exists());
    }
}
