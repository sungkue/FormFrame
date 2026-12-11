use formframe::json::{J, st};
use formframe::override_merge::load_overrides;

/// `--override events_out=p1.events.json`: a value naming a `.json` output is a key=value pair,
/// not a patch file to read.
#[test]
fn a_key_value_override_whose_value_ends_in_json_is_a_pair() {
    let fs = load_overrides(
        "events_out=p1.events.json,trajectory_out = t.traj.json",
        "inline",
    )
    .unwrap();
    assert_eq!(fs.len(), 1);
    assert_eq!(fs[0].scope, "inline");
    assert_eq!(
        fs[0].params,
        vec![
            ("events_out".to_string(), st("p1.events.json")),
            ("trajectory_out".to_string(), st("t.traj.json")),
        ]
    );
}

#[test]
fn a_bare_json_path_is_still_a_patch_file() {
    let dir = std::env::temp_dir().join(format!("ff_w4_events_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("patch.json");
    std::fs::write(&file, r#"{"exposure":1.5}"#).unwrap();
    let fs = load_overrides(&file.display().to_string(), "inline").unwrap();
    assert_eq!(fs.len(), 1);
    assert_eq!(fs[0].params, vec![("exposure".to_string(), J::Num(1.5))]);
    let missing = dir.join("missing.json").display().to_string();
    assert!(load_overrides(&missing, "inline").is_err());
    let _ = std::fs::remove_dir_all(&dir);
}
