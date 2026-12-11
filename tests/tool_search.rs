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
