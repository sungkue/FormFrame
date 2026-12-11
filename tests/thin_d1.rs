//! Discovery is contract only: `tool describe` shows each field's bounds and default, a QA op's
//! threshold defaults and verdict rule; domain cards and the index state facts, not instructions;
//! every template is a valid request.
mod common;

use formframe::{
    J, R, discovery,
    ext::{CustomOpHandler, CustomOpSpec, ExtensionRegistry, with_test_registry},
    parse, validate,
};

fn cli_json(args: &[&str]) -> J {
    let out = common::run_cli(args, None, None);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{args:?}: {text}");
    parse(&out.stdout).unwrap()
}

/// The summary's bound words for a number node: `lo..hi`, `lo..`, `..hi` inclusive, `>lo` and
/// `<hi` exclusive.
fn bound_words(f: &J) -> Vec<String> {
    let v = |k: &str| f[k].f().ok();
    let mut w = vec![];
    if let Some(a) = v("exclusiveMinimum") {
        w.push(format!(">{a}"));
    }
    match (v("minimum"), v("maximum")) {
        (Some(a), Some(b)) => w.push(format!("{a}..{b}")),
        (Some(a), None) => w.push(format!("{a}..")),
        (None, Some(b)) => w.push(format!("..{b}")),
        (None, None) => {}
    }
    if let Some(b) = v("exclusiveMaximum") {
        w.push(format!("<{b}"));
    }
    w
}

#[test]
fn describe_summary_prints_numeric_bounds_and_defaults() {
    let defs = &discovery::schema()["$defs"];
    let summary = cli_json(&["tool", "describe", "--op", "shot", "--json"]);
    let lines = &summary["schema"]["fields"];
    let mut bounded = 0;
    for (k, field) in defs["op_shot"]["properties"].obj().unwrap() {
        let f = match field["$ref"].s() {
            Ok(r) => &defs[r.trim_start_matches("#/$defs/")],
            Err(_) => field,
        };
        let ty = match f["type"].s() {
            Ok("number") => "number",
            Ok("integer") => "int",
            _ => continue,
        };
        let line = lines[k.as_str()].s().unwrap();
        let words: Vec<&str> = line.split(' ').collect();
        assert_eq!(words[0], ty, "{k}: {line}");
        let want = bound_words(f);
        for w in &want {
            assert!(words.contains(&w.as_str()), "{k}: {line:?} lacks {w}");
        }
        bounded += usize::from(!want.is_empty());
        let default = [field, f]
            .into_iter()
            .map(|n| &n["default"])
            .find(|d| **d != J::Null);
        if let Some(d) = default {
            assert!(
                words.contains(&format!("={}", d.dump()).as_str()),
                "{k}: {line:?}"
            );
        }
    }
    assert!(bounded > 0, "no bounded number field on shot");
}

/// A QA op with a `thresholds` object, the shape rule V5 gives built-in thresholds.
struct MockQa;
impl CustomOpHandler for MockQa {
    fn spec(&self) -> CustomOpSpec {
        CustomOpSpec {
            op: "mock-qa",
            domain: "pipeline",
            summary: "Mock QA op.",
            schema: parse(
                br#"{"type":"object","required":["op"],"properties":{
                    "op":{"const":"mock-qa"},
                    "thresholds":{"type":"object","description":"passed is false when a measurement is above its threshold.","properties":{
                        "max_gap_cm":{"type":"number","minimum":0,"default":0.5,"description":"Widest seam gap. Measured on the rest pose."},
                        "spike":{"type":"object","properties":{
                            "warn":{"type":"number","default":1},"fail":{"type":"number","default":4},
                            "direction":{"enum":["max","min"],"default":"max"}}},
                        "label":{"type":"string"}}}}}"#,
            )
            .unwrap(),
            result_schema: None,
            uses_render_slot: false,
            batch_product: None,
        }
    }
    fn execute(&self, _job: &J) -> R<J> {
        Ok(J::Null)
    }
}

#[test]
fn describe_prints_threshold_defaults_and_the_verdict_rule() {
    let mut reg = ExtensionRegistry::new();
    reg.register_op(MockQa);
    with_test_registry(reg, || {
        let d = discovery::describe_op_brief("mock-qa", None, false).unwrap();
        assert_eq!(
            d["thresholds"]["defaults"],
            parse(br#"{"max_gap_cm":0.5,"spike":{"warn":1,"fail":4}}"#).unwrap()
        );
        assert_eq!(
            d["thresholds"]["rule"].s().unwrap(),
            "passed is false when a measurement is above its threshold."
        );
        let picked =
            discovery::describe_op_brief("mock-qa", Some(&["thresholds".to_owned()]), false)
                .unwrap();
        let gap = &picked["fields"]["thresholds"]["fields"]["max_gap_cm"];
        // bounds, default, then the description's first sentence when it is short
        assert_eq!(gap.s().unwrap(), "number 0.. =0.5 | Widest seam gap");
    });
    // an op whose thresholds name a profile file prints no defaults it does not have
    let score = cli_json(&["tool", "describe", "--op", "score", "--json"]);
    assert_eq!(score["thresholds"], J::Null, "{}", score.dump());
}

/// Directive words that state a fact where they appear.
const FACTS: &[&str] = &[
    // op_forma: Forma rejects an off-axis revolve section that does not repeat its first point
    "must be a closed loop",
];

fn strings(v: &J, out: &mut String) {
    match v {
        J::Str(s) => {
            out.push_str(s);
            out.push('\n');
        }
        J::Arr(a) => a.iter().for_each(|x| strings(x, out)),
        J::Obj(m) => m.values().for_each(|x| strings(x, out)),
        _ => {}
    }
}

#[test]
fn domain_cards_and_index_state_facts_not_instructions() {
    let index = cli_json(&["tool", "index", "--json"]);
    let mut pages = vec![("index".to_owned(), index.clone())];
    for d in index["domains"].items().unwrap() {
        let id = d["id"].s().unwrap();
        pages.push((id.to_owned(), cli_json(&["tool", "domain", id, "--json"])));
    }
    assert_eq!(pages.len(), 7);
    for (id, page) in &pages {
        assert_eq!(page["pipelines"], J::Null, "{id}: recommended op orders");
        let mut text = String::new();
        strings(page, &mut text);
        let mut text = text.to_lowercase();
        for &f in FACTS {
            text = text.replace(f, "");
        }
        let found: Vec<&str> = text
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| matches!(*w, "must" | "always" | "never" | "should"))
            .collect();
        assert!(found.is_empty(), "{id}: {found:?}");
    }
}

/// Each op's request fields appear once on its domain card: under the op, or in a shared group
/// that names the op. Command patterns sit once on the card; no op row has an empty description.
#[test]
fn a_domain_card_lists_each_op_field_once() {
    let defs = &discovery::schema()["$defs"];
    let names = |v: &J| -> Vec<String> {
        v.list()
            .unwrap()
            .iter()
            .map(|s| s.s().unwrap().to_owned())
            .collect()
    };
    for d in discovery::index().unwrap()["domains"].items().unwrap() {
        let card = discovery::domain(d["id"].s().unwrap()).unwrap();
        assert!(card["describe_cmd"].s().unwrap().contains("<op>"));
        assert!(card["template_cmd"].s().unwrap().contains("<op>"));
        let groups = card["shared_fields"].list().unwrap();
        for row in card["ops"].items().unwrap() {
            let op = row["op"].s().unwrap();
            assert_ne!(row["description"].s().ok(), Some(""), "{op}");
            let mut listed = names(&row["key_fields"]);
            for g in groups
                .iter()
                .filter(|g| names(&g["ops"]).iter().any(|o| o == op))
            {
                listed.extend(names(&g["fields"]));
            }
            listed.sort();
            let want: Vec<String> = defs[format!("op_{op}").as_str()]["properties"]
                .obj()
                .unwrap()
                .keys()
                .filter(|k| *k != "op")
                .cloned()
                .collect();
            assert_eq!(listed, want, "{op}");
        }
    }
    let lookdev = discovery::domain("lookdev").unwrap();
    assert!(!lookdev["shared_fields"].list().unwrap().is_empty());
    assert_eq!(lookdev["addins"], J::Null);
}

#[test]
fn an_unknown_template_lists_the_names_there_are() {
    let far = discovery::template(Some("temporal_continuity"), false)
        .unwrap_err()
        .to_string();
    for name in [
        "master_modeling",
        "vfx_aura",
        "async_batch",
        "tool template list",
    ] {
        assert!(far.contains(name), "{far}");
    }
    let near = discovery::template(Some("vfx_slsh"), false)
        .unwrap_err()
        .to_string();
    assert!(near.contains("did you mean 'vfx_slash'"), "{near}");
}

fn resolve<'a>(n: &'a J, defs: &'a J) -> &'a J {
    n["$ref"]
        .s()
        .map_or(n, |r| &defs[r.trim_start_matches("#/$defs/")])
}

#[test]
fn a_requested_field_lists_its_sub_fields_enum_values_in_full() {
    let defs = &discovery::schema()["$defs"];
    let keyposes = resolve(&defs["op_clip-edit"]["properties"]["keyposes"], defs);
    let curve = resolve(
        &resolve(&keyposes["items"], defs)["properties"]["curve"],
        defs,
    );
    let values = curve["oneOf"]
        .items()
        .unwrap()
        .iter()
        .find_map(|o| o["properties"]["preset"]["enum"].items().ok())
        .unwrap();
    let out = cli_json(&[
        "tool",
        "describe",
        "--op",
        "clip-edit",
        "--fields",
        "keyposes.curve",
        "--json",
    ]);
    let line = out["fields"]["keyposes.curve"]["fields"]["preset"]
        .s()
        .unwrap();
    for v in values.iter() {
        assert!(line.contains(v.s().unwrap()), "{line}");
    }
}

#[test]
fn full_describe_of_a_field_path_is_that_subtree_alone() {
    let defs = &discovery::schema()["$defs"];
    let keyposes = resolve(&defs["op_clip-edit"]["properties"]["keyposes"], defs);
    let curve = &resolve(&keyposes["items"], defs)["properties"]["curve"];
    let out = cli_json(&[
        "tool",
        "describe",
        "--op",
        "clip-edit",
        "--fields",
        "keyposes.curve",
        "--full",
        "--json",
    ]);
    let props = out["schema"]["properties"].obj().unwrap();
    assert_eq!(props.keys().collect::<Vec<_>>(), ["keyposes.curve"]);
    assert_eq!(&props["keyposes.curve"], curve);
}

/// Number fields and arrays of non-objects under `node` (through $ref, items and oneOf) with no
/// description on the field or its def, as dotted paths.
fn undocumented(path: &str, node: &J, defs: &J, depth: usize, out: &mut Vec<String>) {
    let n = resolve(node, defs);
    if depth > 8 {
        return;
    }
    for (k, field) in n["properties"].obj().into_iter().flatten() {
        let f = resolve(field, defs);
        let numeric = matches!(f["type"].s(), Ok("number" | "integer"))
            || matches!(f["type"].s(), Ok("array"))
                && resolve(&f["items"], defs)["properties"] == J::Null;
        let p = format!("{path}.{k}");
        if numeric && field["description"] == J::Null && f["description"] == J::Null {
            out.push(p.clone());
        }
        undocumented(&p, field, defs, depth + 1, out);
    }
    if n["items"].obj().is_ok() {
        undocumented(path, &n["items"], defs, depth + 1, out);
    }
    for o in n["oneOf"].list().unwrap_or(&[]) {
        undocumented(path, o, defs, depth + 1, out);
    }
}

/// A gap count the lead tracks, not a gate: run with --nocapture to read it.
#[test]
fn shot_numeric_fields_without_a_description_are_counted() {
    let defs = &discovery::schema()["$defs"];
    let mut out = vec![];
    undocumented("shot", &defs["op_shot"], defs, 0, &mut out);
    eprintln!(
        "op_shot numeric/array fields without a description: {}\n{}",
        out.len(),
        out.join("\n")
    );
}

#[test]
fn every_template_is_a_valid_request_and_its_sparks_fall() {
    let list = discovery::template(None, false).unwrap();
    let mut names: Vec<String> = list["workflows"]
        .items()
        .unwrap()
        .iter()
        .map(|w| w.s().unwrap().to_owned())
        .collect();
    for ops in list["ops_by_domain"].obj().unwrap().values() {
        names.extend(
            ops.items()
                .unwrap()
                .iter()
                .map(|o| o.s().unwrap().to_owned()),
        );
    }
    for name in &names {
        for minimal in [true, false] {
            let tpl = discovery::template(Some(name.as_str()), minimal).unwrap();
            validate::request_template(&tpl).unwrap_or_else(|e| {
                panic!("template {name} (minimal={minimal}): {e}\n{}", tpl.dump())
            });
            // gravity is the acceleration along world +Y (src/vfx.rs); sparks default to -5
            for p in tpl["vfx_particles"].list().unwrap() {
                if p["kind"].s().ok() == Some("sparks") {
                    assert!(
                        p["gravity"].opt_f(-5.0).unwrap() < 0.0,
                        "{name}: {}",
                        p.dump()
                    );
                }
            }
        }
    }
}

/// A name two families hold answers as on the baseline, before the shader family existed: the
/// first family in table order (material), with the other named in `also_in`.
#[test]
fn a_preset_name_in_two_families_answers_from_the_first() {
    let mirror = cli_json(&["tool", "preset", "mirror", "--json"]);
    assert_eq!(mirror["family"].s().unwrap(), "material");
    assert_eq!(
        mirror["fields"],
        parse(br#"{"color":[0.95,0.96,0.97],"metallic":1,"roughness":0.025,"shader":"mirror"}"#)
            .unwrap()
    );
    assert_eq!(mirror["also_in"], parse(br#"["shader"]"#).unwrap());
    let foliage = cli_json(&["tool", "preset", "foliage", "--json"]);
    assert_eq!(foliage["family"].s().unwrap(), "material");
    assert_eq!(foliage["also_in"], parse(br#"["shader"]"#).unwrap());
    // a name one family holds carries no also_in
    let golden = cli_json(&["tool", "preset", "cine_golden_hour", "--json"]);
    assert_eq!(golden["also_in"], J::Null);
}

/// `tool preset mass <name>` prints the density rules that preset applies (src/dynamics/mass.rs).
#[test]
fn the_mass_preset_shows_its_density_rules() {
    let heavy = cli_json(&["tool", "preset", "mass", "heavy_weapon", "--json"]);
    let values = &heavy["values"];
    assert_eq!(values["base_density_kg_m3"], J::Num(1000.0));
    let rules = values["rules"].items().unwrap();
    assert_eq!(rules[0]["when"].s().unwrap(), "prop");
    assert_eq!(rules[0]["multiplier"], J::Num(7.8));
}

/// CONTRACT.md 6: a CLI-level failure prints `{error}` alone and exits 1.
#[test]
fn cli_level_failure_has_the_documented_keys() {
    let out = common::run_cli(&["tool", "nonsense", "--json"], None, None);
    assert_eq!(out.status.code(), Some(1));
    let j = parse(&out.stdout).unwrap();
    assert_eq!(j.obj().unwrap().keys().collect::<Vec<_>>(), ["error"]);
}

/// A summary line names a nested field's count; the reply's `more` line names the path syntax that
/// expands it, once, instead of each line repeating its own path.
#[test]
fn a_summary_names_the_expanding_path_once() {
    let summary = cli_json(&["tool", "describe", "--op", "shot", "--json"]);
    let actors = summary["schema"]["fields"]["actors"].s().unwrap();
    assert!(actors.contains(" fields)"), "{actors}");
    assert!(!actors.contains("see "), "{actors}");
    let more = summary["more"].s().unwrap();
    assert!(more.contains("--fields <field>[.<sub>]"), "{more}");
}
