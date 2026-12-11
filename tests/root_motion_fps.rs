mod common;

use common::json::parse_json;
use std::{fs, path::PathBuf};

#[test]
fn compare_uses_the_common_source_clip_rate() {
    let root = std::env::var_os("FORMFRAME_TEST_ARTIFACT_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("compare_rate_{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let model = root.join("input.gltf");
    let output = root.join("compare.mp4");
    fs::write(&model, include_str!("fixtures/root_motion_skinned.gltf")).unwrap();
    let job = format!(
        r#"{{"op":"compare","model":{},"clips":["Walk"],"output":{},"size":64}}"#,
        common::json_quote(&model.to_string_lossy()),
        common::json_quote(&output.to_string_lossy()),
    );
    let response = common::run_cli(
        &["submit", "--standalone", "--renderer", "cpu", "--json", "-"],
        Some(&job),
        None,
    );
    assert!(
        response.status.success(),
        "{}",
        String::from_utf8_lossy(&response.stdout)
    );
    let result = parse_json(&String::from_utf8(response.stdout).unwrap());
    assert_eq!(result.get("result").get("source_fps").as_f64(), 24.0);
    assert_eq!(result.get("result").get("output_fps").as_f64(), 24.0);
    assert_eq!(result.get("result").get("rendered_frames").as_f64(), 25.0);
}

#[test]
fn shot_and_framing_use_the_source_clip_rate() {
    let root = std::env::var_os("FORMFRAME_TEST_ARTIFACT_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("shot_rate_{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let model = root.join("input.gltf");
    fs::write(&model, include_str!("fixtures/root_motion_skinned.gltf")).unwrap();
    for (label, fps_field, expected) in [("default", "", 24.0), ("explicit", r#", "fps":48"#, 48.0)]
    {
        let trajectory = root.join(format!("{label}.json"));
        let image = root.join(format!("{label}.png"));
        let job = format!(
            r#"{{"op":"shot","model":{},"clip":"Walk","frame":12,"dry_run":true,"output":{},"trajectory_out":{},"camera":{{"pos":[0,1,4],"target":[0,1,0]}}{fps_field}}}"#,
            common::json_quote(&model.to_string_lossy()),
            common::json_quote(&image.to_string_lossy()),
            common::json_quote(&trajectory.to_string_lossy()),
        );
        let response = common::run_json(&job);
        let response = parse_json(&response);
        let preview = response.get("result").get("preview");
        assert_eq!(preview.get("source_fps").as_f64(), 24.0);
        assert_eq!(preview.get("output_fps").as_f64(), expected);
        let data = fs::read_to_string(trajectory).unwrap();
        assert_eq!(parse_json(&data).get("fps").as_f64(), expected);
    }
    let second_model = root.join("input_37.gltf");
    let mixed_track = root.join("mixed.json");
    let mixed_image = root.join("mixed.png");
    fs::write(
        &second_model,
        include_str!("fixtures/root_motion_37fps.gltf"),
    )
    .unwrap();
    let mixed = format!(
        r#"{{"op":"shot","model":{},"clip":"Walk","actors":[{{"model":{},"clip":"Walk"}}],"frame":12,"dry_run":true,"output":{},"trajectory_out":{},"camera":{{"pos":[0,1,4],"target":[0,1,0]}}}}"#,
        common::json_quote(&model.to_string_lossy()),
        common::json_quote(&second_model.to_string_lossy()),
        common::json_quote(&mixed_image.to_string_lossy()),
        common::json_quote(&mixed_track.to_string_lossy()),
    );
    let response = common::run_json(&mixed);
    let response = parse_json(&response);
    let preview = response.get("result").get("preview");
    assert_eq!(preview.get("source_fps"), &common::json::Val::Null);
    assert_eq!(preview.get("output_fps").as_f64(), 30.0);
    let cameras = root.join("cameras.json");
    let job = format!(
        r#"{{"op":"framing-qa","model":{},"clip":"Walk","frame":12,"camera_out":{},"camera":{{"pos":[0,1,4],"target":[0,1,0]}}}}"#,
        common::json_quote(&model.to_string_lossy()),
        common::json_quote(&cameras.to_string_lossy()),
    );
    common::run_json(&job);
    assert_eq!(
        parse_json(&fs::read_to_string(cameras).unwrap())
            .get("fps")
            .as_f64(),
        24.0
    );
}

#[test]
fn score_reports_the_missing_apparel_target() {
    let root = std::env::var_os("FORMFRAME_TEST_ARTIFACT_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("apparel_missing_{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let model = root.join("input.gltf");
    fs::write(&model, include_str!("fixtures/root_motion_skinned.gltf")).unwrap();
    let job = format!(
        r#"{{"op":"score","model":{},"clip":"Walk","config":{{"apparel":[{{"body_from":"Hips","body_to":"LeftFoot","radius":0.1}}]}}}}"#,
        common::json_quote(&model.to_string_lossy()),
    );
    let response = common::run_cli(&["submit", "--standalone", "--json", "-"], Some(&job), None);
    let output = String::from_utf8(response.stdout).unwrap();
    assert!(!response.status.success());
    assert!(output.contains("config.apparel[0].primitive"), "{output}");
}

#[test]
fn indexed_source_uses_a_playable_default_clip_name() {
    let root = std::env::var_os("FORMFRAME_TEST_ARTIFACT_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("indexed_source_{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let model = root.join("input.gltf");
    let output = root.join("output.glb");
    fs::write(&model, include_str!("fixtures/root_motion_skinned.gltf")).unwrap();
    let job = format!(
        r##"{{"op":"root-motion","model":{},"source_clip":"#0","bone":"Hips","mode":"in_place","output":{}}}"##,
        common::json_quote(&model.to_string_lossy()),
        common::json_quote(&output.to_string_lossy()),
    );
    let response = common::run_json(&job);
    assert_eq!(
        common::json::parse_json(&response)
            .get("result")
            .get("clip")
            .as_str(),
        "root_motion"
    );
    let sample = format!(
        r#"{{"op":"sample","model":{},"clip":"root_motion","bones":["Hips"],"frames":[0,24]}}"#,
        common::json_quote(&output.to_string_lossy()),
    );
    common::run_json(&sample);
}

#[test]
fn sheet_without_clip_renders_the_rest_pose() {
    let root = std::env::var_os("FORMFRAME_TEST_ARTIFACT_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("sheet_rest_{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let model = root.join("input.gltf");
    let output = root.join("sheet.png");
    fs::write(&model, include_str!("fixtures/root_motion_skinned.gltf")).unwrap();
    let job = format!(
        r#"{{"op":"sheet","model":{},"output":{},"size":128}}"#,
        common::json_quote(&model.to_string_lossy()),
        common::json_quote(&output.to_string_lossy()),
    );
    let response = common::run_cli(
        &["submit", "--standalone", "--renderer", "cpu", "--json", "-"],
        Some(&job),
        None,
    );
    assert!(
        response.status.success(),
        "{}",
        String::from_utf8_lossy(&response.stdout)
    );
    assert!(output.is_file());
}

#[test]
fn extract_defaults_to_uniform_source_keys() {
    let root = std::env::var_os("FORMFRAME_TEST_ARTIFACT_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("root_extract_{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let model = root.join("input.gltf");
    fs::write(&model, include_str!("fixtures/root_motion_24fps.gltf")).unwrap();
    let job = format!(
        r#"{{"op":"root-motion","model":{},"source_clip":"Walk","bone":"Hips","mode":"extract"}}"#,
        common::json_quote(&model.to_string_lossy()),
    );
    let response = common::run_json(&job);
    let parsed = parse_json(&response);
    assert_eq!(parsed.get("result").get("fps").as_f64(), 24.0);
    assert_eq!(parsed.get("result").get("frames").as_f64(), 25.0);
    let resampled = format!(
        r#"{{"op":"root-motion","model":{},"source_clip":"Walk","bone":"Hips","mode":"extract","fps":48}}"#,
        common::json_quote(&model.to_string_lossy()),
    );
    let response = common::run_json(&resampled);
    let parsed = parse_json(&response);
    assert_eq!(parsed.get("result").get("source_fps").as_f64(), 24.0);
    assert_eq!(parsed.get("result").get("output_fps").as_f64(), 48.0);
    assert_eq!(parsed.get("result").get("frames").as_f64(), 49.0);
}

#[test]
fn ancestor_motion_uses_source_rate_and_is_removed_in_world_space() {
    let root = std::env::var_os("FORMFRAME_TEST_ARTIFACT_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("root_motion_fps_{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    for (standard, carrier, hips, angle, scale) in [
        (
            "mixamo",
            "ResidentRealRig",
            "mixamorig:Hips",
            0.0_f64,
            1.0_f64,
        ),
        ("unity", "Armature", "Hips", 0.4, 1.25),
        ("unreal", "root", "pelvis", -0.7, 0.75),
    ] {
        let fixture = include_str!("fixtures/root_motion_skinned.gltf")
            .replace("ResidentRealRig", carrier)
            .replace("\"Hips\"", &format!("\"{hips}\""));
        let model = root.join(format!("{standard}.gltf"));
        let output = root.join(format!("{standard}.glb"));
        let mut doc = formframe::json::parse(fixture.as_bytes()).unwrap();
        if let formframe::json::J::Arr(nodes) = &mut doc["nodes"] {
            nodes.push(formframe::json::obj([
                ("name", formframe::json::st("RigParent")),
                ("children", formframe::json::arr([formframe::json::num(0)])),
                (
                    "rotation",
                    formframe::json::nums([0.0, (angle / 2.0).sin(), 0.0, (angle / 2.0).cos()]),
                ),
                ("scale", formframe::json::nums([scale, scale, scale])),
            ]));
        }
        if let formframe::json::J::Arr(scenes) = &mut doc["scenes"] {
            scenes[0]["nodes"] =
                formframe::json::arr([formframe::json::num(7), formframe::json::num(6)]);
        }
        fs::write(&model, doc.dump()).unwrap();
        let missing_output = format!(
            r#"{{"op":"root-motion","model":{},"source_clip":"Walk","bone":{},"mode":"in_place"}}"#,
            common::json_quote(&model.to_string_lossy()),
            common::json_quote(hips),
        );
        let failure = common::run_cli(
            &["submit", "--standalone", "--json", "-"],
            Some(&missing_output),
            None,
        );
        let failure = String::from_utf8(failure.stdout).unwrap();
        assert!(failure.contains("root-motion.output"), "{failure}");
        let before = format!(
            r#"{{"op":"sample","model":{},"clip":"Walk","bones":[{}],"frames":[12]}}"#,
            common::json_quote(&model.to_string_lossy()),
            common::json_quote(carrier),
        );
        let sampled_before = common::run_json(&before);
        let parsed_before = parse_json(&sampled_before);
        let x = parsed_before.get("result").as_arr()[0]
            .get(carrier)
            .as_arr()[0]
            .as_f64();
        assert!((x - angle.cos() * scale).abs() < 0.001);
        let job = format!(
            r#"{{"op":"root-motion","model":{},"source_clip":"Walk","bone":{},"mode":"in_place","output":{}}}"#,
            common::json_quote(&model.to_string_lossy()),
            common::json_quote(hips),
            common::json_quote(&output.to_string_lossy()),
        );
        let response = common::run_json(&job);
        let parsed = parse_json(&response);
        let result = parsed.get("result");
        assert_eq!(result.get("fps").as_f64(), 24.0);
        assert_eq!(result.get("frames").as_f64(), 25.0);
        assert_eq!(result.get("source_fps").as_f64(), 24.0);
        assert!(result.get("source_fps_inferred").as_bool());
        assert_eq!(result.get("correction_node").as_str(), carrier);
        assert!(
            (result.get("removed_m").as_arr()[0].as_f64() - 2.0 * angle.cos() * scale).abs()
                < 0.001
        );
        assert!(
            (result.get("removed_m").as_arr()[2].as_f64() + 2.0 * angle.sin() * scale).abs()
                < 0.001
        );
        assert!(result.get("remaining_m").as_arr()[0].as_f64().abs() < 0.001);
        let sample = format!(
            r#"{{"op":"sample","model":{},"clip":"Walk","bones":[{},{}],"frames":[0,24]}}"#,
            common::json_quote(&output.to_string_lossy()),
            common::json_quote(carrier),
            common::json_quote(hips),
        );
        let sampled = common::run_json(&sample);
        let parsed = parse_json(&sampled);
        let frames = parsed.get("result").as_arr();
        for bone in [carrier, hips] {
            let start = frames[0].get(bone).as_arr();
            let end = frames[1].get(bone).as_arr();
            for axis in [0, 2] {
                assert!((start[axis].as_f64() - end[axis].as_f64()).abs() < 0.001);
            }
        }
    }
}
