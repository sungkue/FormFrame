mod common;
use common::json::parse_json;
use formframe::Model;
use std::fs;

#[test]
fn ancestor_motion_is_removed_in_world_space() {
    let dir = common::TempDir::new("ancestor_motion");
    let root = dir.path();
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
        let before = format!(
            r#"{{"op":"sample","model":{},"clip":"Walk","bones":[{}],"fps":24,"frames":[12]}}"#,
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
        let (source, explicit, expected) = match standard {
            "mixamo" => ("Walk", "", "Walk"),
            "unity" => ("#0", "", "root_motion"),
            _ => ("Walk", r#""clip":"Stationary","#, "Stationary"),
        };
        let job = format!(
            r#"{{"op":"root-motion","model":{},"source_clip":"{source}",{explicit}"bone":{},"mode":"in_place","fps":24,"output":{}}}"#,
            common::json_quote(&model.to_string_lossy()),
            common::json_quote(hips),
            common::json_quote(&output.to_string_lossy()),
        );
        let response = common::run_json(&job);
        let parsed = parse_json(&response);
        let result = parsed.get("result");
        assert_eq!(result.get("clip").as_str(), expected);
        assert_eq!(result.get("correction_node").as_str(), carrier);
        assert!(output.with_extension("metrics.json").is_file());
        assert_eq!(result.get("fps").as_f64(), 24.0);
        assert_eq!(result.get("frames").as_f64(), 25.0);
        let sample = format!(
            r#"{{"op":"sample","model":{},"clip":"{expected}","bones":[{},{}],"fps":24,"frames":[0,24]}}"#,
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

#[test]
fn inspect_compact_and_fast_use_the_same_shin_as_auto_rig() {
    let path = std::path::Path::new("tests/fixtures/root_motion_skinned.gltf");
    let model = Model::load(path).unwrap();
    for result in [
        model.compact(&formframe::J::Null).unwrap(),
        Model::inspect_fast(path, true, &formframe::J::Null).unwrap(),
    ] {
        let selected = result["auto_rig"]["bones"]["shin.L"]["name"].s().unwrap();
        assert!(matches!(selected, "LeftShin" | "LeftLeg"));
        assert_eq!(result["limb_axes"]["shin.L"]["bone"].s().unwrap(), selected);
        assert_eq!(
            result["limb_axes"]["shin.L"]["id"],
            result["auto_rig"]["bones"]["shin.L"]["id"]
        );
    }
}
