#[test]
fn minimal_templates_validate_for_every_builtin_op() {
    let failures: Vec<_> = formframe::ops::OPS
        .iter()
        .filter_map(|op| {
            let result = formframe::discovery::template(Some(op.name), true)
                .and_then(|job| formframe::validate::request_template(&job));
            result.err().map(|error| format!("{}: {error}", op.name))
        })
        .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
mod common;

fn required_only(op: &str, job: &mut formframe::J) {
    let schema = formframe::discovery::schema();
    let spec = &schema["$defs"][format!("op_{op}").as_str()];
    let mut required: Vec<String> = spec["required"]
        .items()
        .unwrap()
        .iter()
        .filter_map(|key| key.s().ok().map(str::to_owned))
        .collect();
    for alternatives in ["oneOf", "anyOf"] {
        if let Some(first) = spec[alternatives].list().unwrap().first() {
            required.extend(
                first["required"]
                    .list()
                    .unwrap()
                    .iter()
                    .filter_map(|key| key.s().ok().map(str::to_owned)),
            );
        }
    }
    if let formframe::J::Obj(fields) = job {
        fields.retain(|name, _| required.contains(name));
    }
}

#[test]
fn lightweight_minimal_templates_execute() {
    use formframe::json::{J, arr, num, parse, st};
    let mut job_list = formframe::discovery::template(Some("job-list"), true).unwrap();
    required_only("job-list", &mut job_list);
    common::run_json(&job_list.dump());
    let mut timing = formframe::discovery::template(Some("game-timing"), true).unwrap();
    required_only("game-timing", &mut timing);
    timing["timing"] = formframe::json::obj([
        ("tell_s", formframe::json::J::Num(0.2)),
        ("hit_s", formframe::json::J::Num(0.5)),
        ("recovery_s", formframe::json::J::Num(0.3)),
    ]);
    timing["source_tell"] = formframe::json::num(4);
    timing["source_hit"] = formframe::json::num(10);
    timing["source_end"] = formframe::json::num(20);
    let response = common::run_json(&timing.dump());
    let response = common::json::parse_json(&response);
    assert_eq!(response.get("result").get("hit_frame").as_f64(), 15.0);

    let root = std::env::var_os("FORMFRAME_TEST_ARTIFACT_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("minimal_execute_{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let model = root.join("input.gltf");
    std::fs::write(&model, include_str!("fixtures/root_motion_skinned.gltf")).unwrap();
    for op in [
        "inspect",
        "sample",
        "root-motion",
        "mesh-qa",
        "rig",
        "score",
        "diff",
        "clip-edit",
    ] {
        let mut job = formframe::discovery::template(Some(op), true).unwrap();
        required_only(op, &mut job);
        job["model"] = st(&model.to_string_lossy());
        match op {
            "sample" => {
                job["clip"] = st("Walk");
                job["bones"] = arr([st("Hips")]);
                job["frames"] = arr([num(0), num(24)]);
            }
            "root-motion" => {
                job["source_clip"] = st("Walk");
                job["bone"] = st("Hips");
                job["mode"] = st("extract");
            }
            "score" => job["clip"] = st("Walk"),
            "diff" => job["clips"] = arr([st("Walk"), st("Walk")]),
            "clip-edit" => {
                job["output"] = st(&root.join("edited.glb").to_string_lossy());
            }
            _ => {}
        }
        common::run_json(&job.dump());
    }
    let tracks = root.join("tracks.json");
    std::fs::write(&tracks, r#"{"fps":24,"joints":{"ankle.L":[[0,0,0],[0,0,0],[0,0,0]],"ankle.R":[[1,0,0],[1,0,0],[1,0,0]]}}"#).unwrap();
    for op in ["contact-detect", "mirror-fix"] {
        let mut job = formframe::discovery::template(Some(op), true).unwrap();
        required_only(op, &mut job);
        job["tracks"] = st(&tracks.to_string_lossy());
        common::run_json(&job.dump());
    }
    let batch_dir = root.join("batch");
    std::fs::create_dir_all(&batch_dir).unwrap();
    let mut batch = formframe::discovery::template(Some("batch"), true).unwrap();
    required_only("batch", &mut batch);
    batch["root_dir"] = st(&batch_dir.to_string_lossy());
    if let J::Arr(actions) = &mut batch["actions"] {
        if let J::Arr(steps) = &mut actions[0]["steps"] {
            steps[0]["model"] = st(&model.to_string_lossy());
            if let J::Obj(fields) = &mut steps[0] {
                fields.remove("compact");
            }
        }
    }
    common::run_json(&batch.dump());
    let mut sync = formframe::discovery::template(Some("sync-check"), true).unwrap();
    required_only("sync-check", &mut sync);
    sync["views"] = parse(br#"{"a":{"joints":{"head":[[0,2],[0,0],[0,2]]}},"b":{"joints":{"head":[[0,2],[0,0],[0,2]]}}}"#).unwrap();
    sync["events"] = parse(br#"[{"joint":"head","kind":"apex"}]"#).unwrap();
    let response = common::run_json(&sync.dump());
    let response = common::json::parse_json(&response);
    assert_ne!(response.get("result"), &common::json::Val::Null);
}

#[test]
fn speed_trigger_reports_its_missing_threshold_path() {
    let job = formframe::json::parse(
        br#"{"op":"shot","vfx_particles":[{"kind":"sparks","trigger":{"kind":"bone_speed_above"}}]}"#,
    ).unwrap();
    let error = formframe::validate::request(&job).unwrap_err().to_string();
    assert!(
        error.contains("shot.vfx_particles[0].trigger.threshold"),
        "{error}"
    );
}

#[test]
fn reach_ik_reports_missing_conditional_fields() {
    for (entry, expected) in [
        (r#"{"target_pos":[0,1,0]}"#, "clip-edit.reach_ik[0].arm"),
        (
            r#"{"arm":"left_arm","mode":"prop_to_hand","prop":"cup"}"#,
            "clip-edit.reach_ik[0].grab_frame",
        ),
        (r#"{"arm":"left_arm"}"#, "target_pos, prop, prop_socket"),
    ] {
        let job = format!(
            r#"{{"op":"clip-edit","model":"model.glb","source_clip":"Walk","clip":"Reach","output":"out.glb","reach_ik":[{entry}]}}"#
        );
        let job = formframe::json::parse(job.as_bytes()).unwrap();
        let error = formframe::validate::request(&job).unwrap_err().to_string();
        assert!(error.contains(expected), "{error}");
    }
}

#[test]
fn clip_edit_requires_one_source_in_the_request() {
    let job = formframe::json::parse(
        br#"{"op":"clip-edit","model":"model.glb","clip":"Edited","output":"out.glb"}"#,
    )
    .unwrap();
    let error = formframe::validate::request(&job).unwrap_err().to_string();
    assert!(
        error.contains("source_clip, keyposes, solve_6dof, or locomotion"),
        "{error}"
    );
    let template = formframe::discovery::template(Some("clip-edit"), true).unwrap();
    assert_eq!(template["source_clip"].s().unwrap(), "@rest");
    assert_eq!(template["clip"].s().unwrap(), "Edited");
}

#[test]
fn grip_check_reports_the_missing_prop_path() {
    for grip in [
        r#"{"hand_bone":"Hips"}"#,
        r#"{"hand_bone":"Hips","mode":"surface_contact","prop_socket":"socket"}"#,
    ] {
        let job =
            format!(r#"{{"op":"score","model":"model.glb","clip":"Walk","grip_checks":[{grip}]}}"#);
        let job = formframe::json::parse(job.as_bytes()).unwrap();
        let error = formframe::validate::request(&job).unwrap_err().to_string();
        assert!(error.contains("score.grip_checks[0].prop"), "{error}");
    }
}
