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
    assert!(bone.contains("missing bone hand_r") && bone.contains("'hand.R'"), "{bone}");
    let clip = submit(&format!(
        r#"{{"op":"sample","model":"{model}","clip":"action","bones":["hips"],"frames":[0]}}"#
    ));
    assert!(clip.contains("missing clip action") && clip.contains("'Action'"), "{clip}");
}

#[test]
fn suggestions_prefer_case_and_substring_matches_over_loose_edits() {
    use formframe::discovery::suggest_closest;
    assert_eq!(suggest_closest("fov", ["pos", "fov_deg"]), Some("fov_deg"));
    assert_eq!(suggest_closest("fov", ["pos"]), None);
    assert_eq!(suggest_closest("walk", ["talk_loop", "Walk"]), Some("Walk"));
    assert_eq!(suggest_closest("hand_L", ["hand.R", "hand.L"]), Some("hand.L"));
}

#[test]
fn range_errors_report_got_and_allowed_bounds() {
    let job = formframe::parse(br#"{"op":"mesh-qa","model":"a.glb","stage":7}"#).unwrap();
    let err = formframe::validate::request(&job).unwrap_err().to_string();
    assert!(err.contains("stage") && err.contains("got 7") && err.contains("<= 4"), "{err}");
}

#[test]
fn empty_stdin_and_bad_json_say_what_and_where() {
    let empty = run_cli(&["submit", "--standalone", "--json", "-"], Some(""), None);
    let out = String::from_utf8_lossy(&empty.stdout);
    assert!(out.contains("empty input") && !out.contains("float"), "{out}");
    let bad = run_cli(
        &["submit", "--standalone", "--json", "-"],
        Some("{\n  \"op\": \"sample\",\n  \"model\" \"a.glb\"\n}"),
        None,
    );
    let out = String::from_utf8_lossy(&bad.stdout);
    assert!(out.contains("line 3") && out.contains("missing colon"), "{out}");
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
    assert!(out.contains("height 341 is odd") && out.contains("340 or 342"), "{out}");
}
