//! w3v presets: one `vfx_effects` line expands into plain layered emitters sized from the actor,
//! reports the expansion once, and its printed fragment renders exactly like the line.
mod common;

use common::{
    TempDir, esc_path,
    fixtures::build_action_gltf,
    json::{Val, parse_json},
    run_cli,
};
use std::{fs, path::Path};

const RUN: [&str; 6] = ["submit", "--standalone", "--renderer", "cpu", "--json", "-"];

/// (exit ok, parsed stdout, raw stdout) of one request.
fn submit(job: &str) -> (bool, Val, String) {
    let out = run_cli(&RUN, Some(job), None);
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    (out.status.success(), parse_json(&text), text)
}

fn hero(dir: &Path) -> String {
    build_action_gltf(dir, "hero", [0.7, 0.6, 0.5, 1.0], 1.0);
    esc_path(&dir.join("hero.gltf"))
}

/// The balanced `{...}` that follows `"key":` in `text` (strings may hold braces).
fn object_after<'a>(text: &'a str, key: &str) -> &'a str {
    let start = text.find(&format!("\"{key}\":")).expect(key) + key.len() + 3;
    let (mut depth, mut in_str, mut esc) = (0, false, false);
    for (i, c) in text[start..].char_indices() {
        match (in_str, esc, c) {
            (true, true, _) => esc = false,
            (true, false, '\\') => esc = true,
            (true, false, '"') | (false, _, '"') => in_str = !in_str,
            (false, _, '{') => depth += 1,
            (false, _, '}') => {
                depth -= 1;
                if depth == 0 {
                    return &text[start..=start + i];
                }
            }
            _ => {}
        }
    }
    panic!("unbalanced object after {key}")
}

#[test]
fn a_shot_without_effect_lines_has_no_effect_table() {
    let tmp = TempDir::new("w3v_presets_plain");
    let model = hero(tmp.path());
    let out = esc_path(&tmp.path().join("plain.png"));
    let (ok, reply, text) = submit(&format!(
        r#"{{"op":"shot","model":"{model}","output":"{out}","frame":0,"width":32,"height":32}}"#
    ));
    assert!(ok, "{text}");
    assert_eq!(*reply.get("result").get("vfx_effects"), Val::Null, "{text}");
}

#[test]
fn a_bare_emitter_kind_still_names_the_emitter_preset() {
    // `smoke` is both an emitter kind and an effect kind: the emitter family stays first
    let out = run_cli(&["tool", "preset", "smoke", "--json"], None, None);
    let reply = parse_json(&String::from_utf8_lossy(&out.stdout));
    assert_eq!(reply.get("family").as_str(), "vfx_particle");
}

#[test]
#[ignore = "needs R3-09: the vfx_effect discovery family"]
fn the_effect_preset_shows_its_layers() {
    let out = run_cli(
        &["tool", "preset", "vfx_effect", "slam", "--json"],
        None,
        None,
    );
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(out.status.success(), "{text}");
    assert!(text.len() < 3_000, "{} B", text.len());
    let reply = parse_json(&text);
    assert!(
        reply.get("description").as_str().contains("dust ring"),
        "{text}"
    );
    let fields = reply.get("fields");
    assert!(fields.get("vfx_particles").as_arr().len() >= 5, "{text}");
    assert_eq!(fields.get("shake").as_arr().len(), 1, "{text}");
}

#[test]
#[ignore = "needs R2-05 emitter fields, R3-04 expand call and R3-06 report"]
fn a_slam_is_sized_from_the_actor_inspect_measures() {
    let tmp = TempDir::new("w3v_presets_size");
    let model = hero(tmp.path());
    let (ok, probe, text) = submit(&format!(
        r#"{{"op":"inspect","model":"{model}","compact":true}}"#
    ));
    assert!(ok, "{text}");
    let h = probe.get("result").get("height").as_f64();
    let out = esc_path(&tmp.path().join("slam.png"));
    let (ok, reply, text) = submit(&format!(
        r#"{{"op":"shot","model":"{model}","output":"{out}","frame":6,"width":32,"height":32,
            "vfx_effects":[{{"kind":"slam","at":{{"t":0.1}}}}]}}"#
    ));
    assert!(ok, "{text}");
    let table = reply.get("result").get("vfx_effects");
    let cols: Vec<&str> = table.get("cols").as_arr().iter().map(Val::as_str).collect();
    assert_eq!(
        cols,
        [
            "path",
            "kind",
            "size_m",
            "size_from",
            "speed_mps",
            "particles",
            "kicks"
        ]
    );
    let row = table.get("rows").as_arr()[0].as_arr();
    assert_eq!(row[0].as_str(), "vfx_effects[0]");
    assert_eq!(row[3].as_str(), "actor0");
    // the table rounds to 0.1 mm and 0.1 mm/s
    assert!(
        (row[2].as_f64() - h).abs() < 6e-5,
        "{} vs inspect {h}",
        row[2].as_f64()
    );
    assert!((row[4].as_f64() - (9.81 * h).sqrt()).abs() < 2e-4, "{text}");
    assert_eq!(row[5].as_arr().len(), 2);
    assert_eq!(row[6].as_arr().len(), 1);
    // filled defaults are reported in the table, not as adjustments
    let adjusted = format!("{:?}", reply.get("adjusted"));
    assert!(!adjusted.contains("vfx_effects"), "{adjusted}");
}

#[test]
#[ignore = "needs R2-05 emitter fields, R3-04 expand call and R3-06 report"]
fn the_printed_fragment_renders_exactly_like_the_line() {
    let tmp = TempDir::new("w3v_presets_print");
    let model = hero(tmp.path());
    let shot = |name: &str, extra: &str| {
        let out = tmp.path().join(name);
        let (ok, _, text) = submit(&format!(
            r#"{{"op":"shot","model":"{model}","output":"{}","frame":4,"width":64,"height":64,{extra}}}"#,
            esc_path(&out)
        ));
        assert!(ok, "{text}");
        (fs::read(out).unwrap(), text)
    };
    let line = r#""vfx_effects":[{"kind":"impact","at":{"pos":[0,1,0.3],"t":0.05},"print":true}]"#;
    let (by_line, text) = shot("line.png", line);
    let fragment = object_after(&text, "vfx_effects[0]");
    let (by_fragment, _) = shot("fragment.png", &fragment[1..fragment.len() - 1]);
    assert!(
        by_line == by_fragment,
        "the fragment {fragment} renders differently"
    );
}

#[test]
#[ignore = "needs R2-08: vfx_presets::check in validate"]
fn a_dissolve_with_a_trigger_is_refused_with_its_field() {
    let tmp = TempDir::new("w3v_presets_refuse");
    let model = hero(tmp.path());
    let out = esc_path(&tmp.path().join("x.png"));
    let (ok, reply, text) = submit(&format!(
        r#"{{"op":"shot","model":"{model}","output":"{out}","frame":0,
            "vfx_effects":[{{"kind":"dissolve","at":{{"trigger":{{"kind":"at_frames","frames":[2]}}}}}}]}}"#
    ));
    assert!(!ok, "{text}");
    assert!(
        reply
            .get("error")
            .as_str()
            .contains("vfx_effects[0].at: dissolve takes t and actor only"),
        "{text}"
    );
}
