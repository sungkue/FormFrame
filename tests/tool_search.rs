mod common;
use common::json::{Val, parse_json};

use std::process::{Command, Stdio};

fn run_cli(args: &[&str]) -> (i32, String) {
    let out = Command::new(common::bin())
        .args(args)
        .env("FORMFRAME_CPU_PCT", "100")
        .stdin(Stdio::null())
        .output()
        .expect("spawn formframe");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
    )
}

fn search(words: &[&str]) -> (String, Val) {
    let mut args = vec!["tool", "search"];
    args.extend_from_slice(words);
    args.push("--json");
    let (code, out) = run_cli(&args);
    assert_eq!(code, 0, "tool search {words:?} failed: {out}");
    let v = parse_json(&out);
    (out, v)
}

#[test]
fn exact_trigger_identifier_beats_substrings_of_its_parts() {
    let (out, v) = search(&["on_impact", "--op", "shot", "--limit", "1"]);
    let fields = v.get("fields").as_arr();
    assert_eq!(fields.len(), 1, "{out}");
    assert_eq!(
        fields[0].get("path").as_str(),
        "vfx_particles.trigger.kind",
        "{out}"
    );
}

#[test]
fn measurements_are_discoverable_separately_from_job_ops() {
    let (code, index) = run_cli(&["tool", "index", "--json"]);
    assert_eq!(code, 0);
    let index = parse_json(&index);
    for name in ["camera-motion", "reel", "region", "screening"] {
        assert!(
            index
                .get("next")
                .as_arr()
                .iter()
                .any(|v| v.as_str().contains(name))
        );
        let (_, found) = search(&[name]);
        let tool = found
            .get("tools")
            .as_arr()
            .iter()
            .find(|m| m.get("tool").as_str() == name)
            .unwrap();
        let (code, report) = run_cli(&["tool", name, "--help", "--json"]);
        assert_eq!(code, 0);
        let help = parse_json(&report);
        assert_eq!(help.get("tool").as_str(), name);
        assert_eq!(help.get("usage"), tool.get("usage"));
        assert!(help.get("usage").as_str().contains("--frames first,last"));
        assert!(help.get("frames").as_str().to_lowercase().contains("null"));
        let (code, err) = run_cli(&["tool", "describe", "--op", name, "--json"]);
        assert_ne!(code, 0);
        assert!(err.contains(&format!("tool {name} --help --json")));
    }
    let (_, found) = search(&["edge_shimmer"]);
    assert_eq!(
        found.get("tools").as_arr()[0].get("tool").as_str(),
        "screening"
    );
    assert!(found.get("more").as_str().contains("--help --json"));
    let (_, scoped) = search(&["screening", "--op", "shot"]);
    assert_eq!(scoped.get("tools"), &Val::Null);
    let (out, short) = search(&["edge_shimmer", "--compact"]);
    let rows = short.get("edge_shimmer").as_arr();
    assert_eq!(rows.len(), 1, "{out}");
    assert_eq!(rows[0].as_str(), "tool screening", "{out}");
}

#[test]
fn a_routed_word_still_finds_the_op_it_names() {
    let names_op = |v: &Val| {
        v.get("ops")
            .as_arr()
            .iter()
            .any(|o| o.get("op").as_str() == "contact-detect")
    };
    let (out, v) = search(&["contact", "--op", "contact-detect"]);
    assert!(names_op(&v), "{out}");
    assert!(
        v.get("fields")
            .as_arr()
            .iter()
            .any(|f| f.get("path").as_str() == "height"),
        "{out}"
    );
    let (out, v) = search(&["contact"]);
    assert!(names_op(&v), "{out}");
    assert_eq!(v.get("matched_path").as_str(), "direct.physics", "{out}");
    let (out, v) = search(&["contact", "--op", "contact-detect", "--compact"]);
    let rows = v.get("contact").as_arr();
    assert!(!rows.is_empty(), "{out}");
    assert!(rows[0].as_str().starts_with("contact-detect"), "{out}");
}

#[test]
fn motion_blur_finds_the_lens_field_in_a_small_answer() {
    let (out, v) = search(&["motion", "blur"]);
    assert!(out.len() < 3_000, "{} bytes: {out}", out.len());
    let hit = v
        .get("fields")
        .as_arr()
        .iter()
        .find(|f| f.get("path").as_str() == "lens.motion_blur")
        .unwrap_or_else(|| panic!("no lens.motion_blur: {out}"));
    assert!(
        hit.get("ops").as_arr().iter().any(|o| o.as_str() == "shot"),
        "{out}"
    );
}

#[test]
fn landing_flare_finds_the_flare_height() {
    let (out, v) = search(&["landing", "flare"]);
    assert!(
        v.get("fields")
            .as_arr()
            .iter()
            .any(|f| f.get("path").as_str().ends_with("flare_height_m")),
        "{out}"
    );
}

#[test]
fn a_default_only_in_a_later_sentence_shows_on_the_line() {
    let (out, v) = search(&["grain", "strength"]);
    assert!(
        v.get("fields")
            .as_arr()
            .iter()
            .any(|f| f.get("path").as_str().ends_with("grain.strength")
                && f.get("line").as_str().contains("default 0.02")),
        "{out}"
    );
}

#[test]
fn no_match_is_an_empty_list_not_an_error() {
    let (out, v) = search(&["zzqxv", "nonexistentword"]);
    assert!(v.get("fields").as_arr().is_empty(), "{out}");
    assert!(out.contains("tool index"), "{out}");
}

#[test]
fn words_no_row_holds_together_fall_back_to_the_rows_holding_most() {
    // "speed" and "trim" are in clip-edit's purpose, "zzqxv" nowhere: not an empty answer
    let (out, v) = search(&["trim", "speed", "zzqxv"]);
    assert!(out.contains("2 of 3"), "{out}");
    assert!(
        v.get("ops")
            .as_arr()
            .iter()
            .any(|o| o.get("op").as_str() == "clip-edit"),
        "{out}"
    );
}

#[test]
fn a_list_default_keeps_its_commas() {
    // "...; default [90, 120]." must not be cut at the comma inside the list
    let (out, v) = search(&["qa", "angles", "deg"]);
    assert!(
        v.get("fields")
            .as_arr()
            .iter()
            .any(|f| f.get("line").as_str().contains("(default [90, 120])")),
        "{out}"
    );
}

#[test]
fn one_word_of_three_is_no_answer() {
    let (out, v) = search(&["zzqxv", "nonexistentword", "tile"]);
    assert!(v.get("fields").as_arr().is_empty(), "{out}");
}

#[test]
fn a_default_inside_parentheses_or_before_a_formula_shows_only_the_value() {
    // "(0.1..=0.98, default 0.70);" and "Default none: v = (v + a dt) exp(-drag dt)."
    let (out, v) = search(&["height", "fraction", "--op", "start"]);
    assert!(
        out.contains("(default 0.70)") && !out.contains("0.70))"),
        "{out}"
    );
    let (out, _) = search(&["particle", "wind", "drag"]);
    assert!(!out.contains("(default none: v ="), "{out}");
    let _ = v;
}

#[test]
fn camera_cuts_template_and_continuity_search_discover_multi_camera_workflow() {
    let (code, tpl_out) = run_cli(&["tool", "template", "camera_cuts", "--json"]);
    assert_eq!(code, 0, "camera_cuts template failed: {tpl_out}");
    let tpl = parse_json(&tpl_out);
    assert_eq!(tpl.get("op").as_str(), "shot");
    let keys = tpl.get("camera_keys").as_arr();
    assert!(keys.len() >= 3);
    assert!(keys.iter().any(|k| k.get("curve").as_str() == "step"));

    for query in [
        &["multi-camera"][..],
        &["camera", "cut"][..],
        &["continuity"][..],
        &["연속", "촬영"][..],
        &["카메라", "전환"][..],
    ] {
        let (out, res) = search(query);
        assert!(
            res.get("fields")
                .as_arr()
                .iter()
                .any(|f| f.get("path").as_str() == "camera_keys"),
            "query {query:?} did not surface camera_keys: {out}"
        );
    }

    let (out_pen, res_pen) = search(&["관통", "검사"]);
    assert!(
        res_pen
            .get("fields")
            .as_arr()
            .iter()
            .any(|f| f.get("path").as_str().contains("mesh_penetration")),
        "penetration search missing mesh_penetration: {out_pen}"
    );

    let (out_hand, res_hand) = search(&["preserve_hands"]);
    assert!(
        res_hand
            .get("fields")
            .as_arr()
            .iter()
            .any(|f| f.get("path").as_str().contains("preserve_hands")),
        "preserve_hands missing: {out_hand}"
    );
}
