mod common;
use formframe::{
    J,
    discovery::{describe_op, describe_op_brief, search},
};

#[test]
fn deep_and_named_input_paths_round_trip_from_search_to_both_descriptions() {
    for (op, path) in [
        ("shot", "ui.camera.aperture.keys.curve.spring.freq_hz"),
        ("sound", "reverbs.*.rt60_s"),
    ] {
        let paths = [path.to_owned()];
        let hits = search(&paths, Some(op), 1).unwrap();
        assert_eq!(hits["partial"], J::Null, "{}", hits.dump());
        let row = &hits["fields"].items().unwrap()[0];
        assert_eq!(row["path"].s().unwrap(), path);
        assert_eq!(row["ops"].items().unwrap()[0].s().unwrap(), op);
        let brief = describe_op_brief(op, Some(&paths), false).unwrap();
        let full = describe_op(op, Some(&paths), false).unwrap();
        let desc = &full["schema"]["properties"][path]["description"];
        assert_ne!(*desc, J::Null);
        assert_eq!(brief["fields"][path]["description"], *desc);
    }
    let map = describe_op_brief("sound", Some(&["reverbs".into()]), false).unwrap();
    assert!(map["fields"]["reverbs"]["fields"]["*"].s().is_ok());
    assert!(describe_op_brief("shot", Some(&["camera.*.fov_deg".into()]), false).is_err());
}

#[test]
fn matching_a_long_description_does_not_label_another_op_with_the_same_title() {
    let hits = search(&["pyramid".into(), "raster".into()], None, 10).unwrap();
    let row = hits["fields"]
        .items()
        .unwrap()
        .iter()
        .find(|row| row["path"].s().unwrap() == "pyramid")
        .unwrap();
    assert!(row["line"].s().unwrap().contains("raster"));
    assert_eq!(
        row["ops"].items().unwrap(),
        &[J::Str("calibrate-camera".into())]
    );
}

#[test]
fn a_selected_enum_keeps_all_values_without_repeating_them_in_the_type() {
    let path = "keyposes.curve.preset";
    let paths = [path.to_owned()];
    let brief = describe_op_brief("clip-edit", Some(&paths), false).unwrap();
    let full = describe_op("clip-edit", Some(&paths), false).unwrap();
    let field = &brief["fields"][path];
    assert_eq!(field["enum"], full["schema"]["properties"][path]["enum"]);
    assert!(field["enum"].items().unwrap().len() > 1);
    assert_eq!(field["type"].s().unwrap(), "enum");
}

fn cli(args: &[&str]) -> J {
    let out = common::run_cli(args, None, None);
    assert!(out.status.success(), "{args:?}: {out:?}");
    formframe::parse(&out.stdout).unwrap()
}

#[test]
fn compact_groups_keep_paths_units_bounds_defaults_and_required_keys() {
    let mut args = vec![
        "tool",
        "describe",
        "--op=shot",
        "--fields=camera,actors.beats,ui,fps",
        "--json",
    ];
    let normal = cli(&args);
    args.push("--compact");
    let short = cli(&args);
    assert!(short.dump().len() * 5 < normal.dump().len() * 4);
    assert_eq!(short["required"], normal["required"]);
    assert_eq!(short["fields"]["fps"], normal["fields"]["fps"]);
    assert!(short["more"].s().unwrap().contains("--full"));
    for path in ["camera", "actors.beats", "ui"] {
        let group = &short["fields"][path];
        let original = &normal["fields"][path];
        assert_eq!(group["required"], original["required"]);
        assert!(
            group["fields"]
                .obj()
                .unwrap()
                .keys()
                .eq(original["fields"].obj().unwrap().keys())
        );
    }
    let camera = &short["fields"]["camera"]["fields"];
    assert!(camera["pos"].s().unwrap().contains("world m"));
    assert!(camera["fov_deg"].s().unwrap().contains("1.. <179"));
    let beats = &short["fields"]["actors.beats"]["fields"];
    assert!(beats["t0"].s().unwrap().contains("actor-clock seconds"));
    assert!(
        beats["transition_mode"]
            .s()
            .unwrap()
            .contains("{crossfade|inertialize} =\"crossfade\"")
    );
    assert!(beats["speed"].s().unwrap().contains("(default 1)"));
    args.push("--full");
    assert!(!common::run_cli(&args, None, None).status.success());
}

#[test]
fn names_index_matches_each_registered_operation_and_result() {
    let schema = formframe::discovery::schema();
    let catalog = cli(&["tool", "index", "--json"]);
    assert_eq!(catalog["version"], schema["version"]);
    let mut seen = std::collections::BTreeSet::new();
    for domain in catalog["domains"].items().unwrap() {
        for op in domain["ops"].items().unwrap() {
            let name = op.s().unwrap();
            assert!(seen.insert(name));
            let index = cli(&["tool", "index", "--op", name, "--with-result", "--json"]);
            let request = &schema["$defs"][&*format!("op_{name}")];
            let result = &schema["$defs"][&*format!("result_{name}")];
            assert_eq!(&index["op"], op);
            assert_eq!(index["required"], request["required"]);
            for (key, node) in [("fields", request), ("result", result)] {
                let names = index[key].items().unwrap();
                for k in node["properties"].obj().into_iter().flat_map(|m| m.keys()) {
                    assert!(names.iter().any(|n| n.s().unwrap() == k), "{name}.{k}");
                }
                assert!(
                    names
                        .windows(2)
                        .all(|w| w[0].s().unwrap() < w[1].s().unwrap())
                );
            }
        }
    }
    let expected: std::collections::BTreeSet<_> = schema["$defs"]
        .obj()
        .unwrap()
        .keys()
        .filter_map(|k| k.strip_prefix("op_"))
        .collect();
    assert_eq!(seen, expected);
}

#[test]
fn selectors_accumulate_and_empty_paths_never_expand_to_the_whole_schema() {
    for verb in ["index", "describe"] {
        let r = cli(&[
            "tool",
            verb,
            "--op=shot",
            "--fields",
            "camera",
            "--fields=actors",
            "--json",
        ]);
        assert!(r["fields"]["camera"] != J::Null && r["fields"]["actors"] != J::Null);
        assert_eq!(r["fields"].obj().unwrap().len(), 2);
        for invalid in [
            "--fields=",
            "--fields=,",
            "--fields=camera,",
            "--op=inspect",
        ] {
            let out = common::run_cli(
                &["tool", verb, "--op", "shot", invalid, "--json"],
                None,
                None,
            );
            assert!(!out.status.success(), "{invalid}");
            let error = formframe::parse(&out.stdout).unwrap();
            assert!(error["error"].s().is_ok());
            assert_eq!(error["schema"], J::Null);
        }
    }
    let r = cli(&[
        "tool",
        "index",
        "--op",
        "sound",
        "--fields",
        "reverbs,reverbs.*",
        "--json",
    ]);
    assert!(
        r["fields"]["reverbs"]
            .items()
            .unwrap()
            .iter()
            .any(|x| x.s().unwrap() == "*")
    );
    assert!(
        r["fields"]["reverbs.*"]
            .items()
            .unwrap()
            .iter()
            .any(|x| x.s().unwrap() == "rt60_s")
    );
}
