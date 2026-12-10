//! R3-09 discovery: the sound op is in the 2 KB index, the new feature families answer `tool preset`,
//! and the shot quick-start turns `auto` on.
mod common;

use common::json::{Val, parse_json};
use common::run_cli;

fn tool(args: &[&str]) -> (String, Val) {
    let out = run_cli(args, None, None);
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(out.status.success(), "{args:?}: {text}");
    let v = parse_json(&text);
    (text, v)
}

#[test]
fn new_features_are_one_hop_from_the_index() {
    let (text, index) = tool(&["tool", "index", "--json"]);
    assert!(
        text.trim_end().len() <= 2_048,
        "{} B",
        text.trim_end().len()
    );
    let cinematic = index
        .get("domains")
        .as_arr()
        .iter()
        .find(|d| d.get("id").as_str() == "cinematic")
        .expect("cinematic domain");
    assert!(
        cinematic
            .get("ops")
            .as_arr()
            .iter()
            .any(|o| o.as_str() == "sound")
    );
    tool(&["tool", "describe", "--op", "sound", "--json"]);

    for family in [
        "vfx_effect",
        "sound",
        "acting_verb",
        "acting_tuning",
        "coverage_shot",
        "camera_move",
    ] {
        let (_, card) = tool(&["tool", "preset", family, "--json"]);
        let first = &card.get("names").as_arr()[0];
        let name = match first {
            Val::Str(s) => s.as_str(),
            n => n.get("name").as_str(),
        };
        let (text, shown) = tool(&["tool", "preset", family, name, "--json"]);
        let has_values = [
            shown.get("fields"),
            shown.get("defaults"),
            shown.get("values"),
        ]
        .into_iter()
        .any(|v| *v != Val::Null);
        assert!(has_values, "{family} {name}: {text}");
    }

    for minimal in [true, false] {
        let args: &[&str] = if minimal {
            &["tool", "template", "shot", "--minimal", "--json"]
        } else {
            &["tool", "template", "shot", "--json"]
        };
        let (text, tpl) = tool(args);
        assert!(tpl.get("auto").as_bool(), "{text}");
    }
}
