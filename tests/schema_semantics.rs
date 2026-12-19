#![allow(clippy::cloned_ref_to_slice_refs)]
//! Schema meaning lint. QA agents twice had to measure renders to learn what a field meant (the
//! camera fov axis, particle size and speed units, what material `match` compares, how keys
//! interpolate). Rule: a numeric input field whose name names a length, angle, size, speed or
//! time but carries no unit suffix (`_m`, `_deg`, `_s`, `_px`, ...) says its unit or coordinate
//! frame in its description.
//! A suffix is self-describing by the docs convention, and counts, seeds and plain factors with
//! no such name word are left out: requiring prose on all of them would bury the ones that matter.
use formframe::{J, discovery::schema};

/// Name parts that mean a physical quantity whose unit or frame the name alone does not give.
const QUANTITY: &[&str] = &[
    "angle",
    "fov",
    "rot",
    "yaw",
    "pitch",
    "roll",
    "tilt",
    "heading",
    "bank",
    "offset",
    "pos",
    "position",
    "dir",
    "direction",
    "radius",
    "dist",
    "distance",
    "speed",
    "vel",
    "velocity",
    "height",
    "length",
    "len",
    "size",
    "time",
    "duration",
    "delay",
    "range",
    "fade",
    "life",
];
const UNIT_SUFFIX: &[&str] = &[
    "deg", "rad", "m", "cm", "mm", "km", "s", "ms", "px", "hz", "pct", "fps", "frames", "frame",
    "kmh", "mps", "au", "ly", "norm",
];
/// Words that state a unit or a coordinate frame.
const UNIT_WORDS: &[&str] = &[
    "m",
    "metre",
    "metres",
    "meter",
    "meters",
    "cm",
    "km",
    "m/s",
    "deg",
    "degree",
    "degrees",
    "radian",
    "radians",
    "s",
    "second",
    "seconds",
    "px",
    "pixel",
    "pixels",
    "texel",
    "texels",
    "frame",
    "frames",
    "fraction",
    "multiplier",
    "exponent",
    "ratio",
    "units",
    "world",
    "local",
    "model",
    "space",
    "axes",
    "screen",
    "ndc",
    "tile",
    "tiles",
    "per",
    "index",
    "cells",
    "rate",
];
/// Fields of the 6-DOF solver defs, owned by the sixdof work; shrink-only (each entry must still
/// lack a unit, so a documented one has to leave the list).
const PENDING: &[&str] = &["solver_6dof.mu_roll"];

fn resolved(v: &J) -> &J {
    v["$ref"]
        .s()
        .map_or(v, |r| &schema()["$defs"][r.rsplit('/').next().unwrap()])
}

/// A number, a number array (vectors are `$ref` shot_vector) or a oneOf with such an option.
fn numeric(v: &J) -> bool {
    let v = resolved(v);
    match v["type"].s() {
        Ok("number" | "integer") => true,
        Ok("array") => matches!(resolved(&v["items"])["type"].s(), Ok("number" | "integer")),
        _ => v["oneOf"].items().is_ok_and(|o| o.iter().any(numeric)),
    }
}

fn ambiguous(name: &str) -> bool {
    let parts: Vec<&str> = name.split('_').collect();
    parts
        .iter()
        .any(|p| QUANTITY.contains(&p.to_lowercase().as_str()))
        && !UNIT_SUFFIX.contains(&parts[parts.len() - 1])
}

fn states_unit(description: &str) -> bool {
    description.contains('%')
        || description
            .split(|c: char| !(c.is_alphanumeric() || c == '/'))
            .any(|w| UNIT_WORDS.contains(&w.to_lowercase().as_str()))
}

/// Every property of the input defs, as (`def.parent.field`, schema), through items and oneOf.
fn properties(path: &str, node: &J, out: &mut Vec<(String, J)>) {
    if let Ok(props) = node["properties"].obj() {
        for (k, v) in props {
            let p = format!("{path}.{k}");
            out.push((p.clone(), v.clone()));
            properties(&p, v, out);
        }
    }
    if node["items"].obj().is_ok() {
        properties(path, &node["items"], out);
    }
    for o in node["oneOf"].list().unwrap() {
        properties(path, o, out);
    }
}

fn input_fields() -> Vec<(String, J)> {
    let mut out = vec![];
    for (name, def) in schema()["$defs"].obj().unwrap() {
        if !name.starts_with("result_") && !name.ends_with("_report") {
            properties(name, def, &mut out);
        }
    }
    out
}

fn description(v: &J) -> &str {
    v["description"].s().unwrap_or("")
}

fn result_defs() -> impl Iterator<Item = (&'static String, &'static J)> {
    schema()["$defs"]
        .obj()
        .unwrap()
        .iter()
        .filter(|(name, _)| name.starts_with("result_") || name.ends_with("_report"))
}

/// Result definitions stay open (ops add result keys), so each key they do list says its type;
/// a value open on purpose says free-form, as in the input gap rule.
#[test]
fn listed_result_keys_have_a_type() {
    const TYPED: &[&str] = &["type", "$ref", "oneOf", "anyOf", "allOf", "enum", "const"];
    let mut fields = vec![];
    for (name, def) in result_defs() {
        properties(name, def, &mut fields);
    }
    let untyped: Vec<&str> = fields
        .iter()
        .filter(|(_, v)| {
            TYPED.iter().all(|k| v[*k] == J::Null)
                && !description(v).to_lowercase().contains("free-form")
        })
        .map(|(p, _)| p.as_str())
        .collect();
    assert!(
        untyped.is_empty(),
        "give these result keys a type: {untyped:?}"
    );
}

#[test]
fn result_defs_are_open() {
    fn closed(n: &J) -> bool {
        match n {
            J::Obj(m) => {
                m.get("additionalProperties") == Some(&J::Bool(false)) || m.values().any(closed)
            }
            J::Arr(a) => a.iter().any(closed),
            _ => false,
        }
    }
    let shut: Vec<&str> = result_defs()
        .filter(|(_, d)| closed(d))
        .map(|(n, _)| n.as_str())
        .collect();
    assert!(
        shut.is_empty(),
        "result defs with additionalProperties false: {shut:?}"
    );
}

#[test]
fn quantity_fields_state_their_unit_or_frame() {
    let fields = input_fields();
    let missing: Vec<&str> = fields
        .iter()
        .filter(|(p, v)| {
            numeric(v) && ambiguous(p.rsplit('.').next().unwrap()) && !states_unit(description(v))
        })
        .map(|(p, _)| p.as_str())
        .collect();
    let new: Vec<_> = missing.iter().filter(|p| !PENDING.contains(p)).collect();
    assert!(
        new.is_empty(),
        "say the unit or frame in the description: {new:?}"
    );
    let done: Vec<_> = PENDING.iter().filter(|p| !missing.contains(p)).collect();
    assert!(
        done.is_empty(),
        "documented now, drop from PENDING: {done:?}"
    );
}

#[test]
fn fov_fields_name_their_axis() {
    for (p, v) in input_fields() {
        if p.ends_with(".fov_deg") {
            let d = description(&v);
            assert!(
                d.contains("ertical") || d.contains("orizontal"),
                "{p}: {d:?}"
            );
        }
    }
}

#[test]
fn reference_fields_say_what_they_name() {
    for (p, v) in input_fields() {
        let d = description(&v);
        if p.ends_with(".match") && v["type"].s().is_ok_and(|t| t == "string") {
            assert!(
                d.contains("name"),
                "{p}: say which names it is tested against: {d:?}"
            );
        }
        // the top-level model, when set, is actor 0, so an index is not simply actors[i]
        if p.ends_with(".actor") && v["type"].s().is_ok_and(|t| t == "integer") {
            assert!(
                d.contains("index"),
                "{p}: say what the actor index counts: {d:?}"
            );
        }
    }
}

/// Words that say how a keyed value moves between keys.
const BETWEEN_KEYS: &[&str] = &[
    "linear",
    "ease",
    "eases",
    "smoothstep",
    "step",
    "hold",
    "holds",
    "held",
    "switch",
    "lerp",
    "slerp",
    "interpolate",
];

#[test]
fn key_lists_say_how_values_move_between_keys() {
    for (p, v) in input_fields() {
        let name = p.rsplit('.').next().unwrap();
        let keyed = name.ends_with("_keys") || matches!(name, "keys" | "keyposes" | "commands");
        let list = resolved(&v);
        if !keyed || list["type"].s().is_err() && list["oneOf"] == J::Null {
            continue;
        }
        let text = [&v, list, resolved(&list["items"])]
            .iter()
            .map(|n| description(n).to_lowercase())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(
            text.split(|c: char| !c.is_alphanumeric())
                .any(|w| BETWEEN_KEYS.contains(&w)),
            "{p}: say how values move between keys (linear, ease, hold, ...)"
        );
    }
}

/// Every op and every input field shows a summary line where an LLM scans for features: the
/// domain card gives each op's purpose, and each `tool describe` level (the op, then each field
/// with sub-fields by `--fields`) gives each field `type | gist`. The `op` constant is exempt.
#[test]
fn every_op_and_input_field_has_a_gist() {
    use formframe::discovery::{describe_op_brief, domain, index};
    fn walk(op: &str, prefix: &str, fields: &J, missing: &mut Vec<String>) {
        for (k, line) in fields.obj().unwrap() {
            let path = if prefix.is_empty() {
                k.clone()
            } else {
                format!("{prefix}.{k}")
            };
            let line = line.s().unwrap_or("");
            if !line.contains(" | ") && path != "op" {
                missing.push(format!("{op}.{path}"));
            }
            // a recursive def (ui nodes in nodes) repeats its fields below this depth
            if line.contains(" fields)") && path.matches('.').count() < 6 {
                let sub = describe_op_brief(op, Some(&[path.clone()]), false).unwrap();
                walk(op, &path, &sub["fields"][path.as_str()]["fields"], missing);
            }
        }
    }
    let mut missing = vec![];
    for d in index().unwrap()["domains"].list().unwrap() {
        let card = domain(d["id"].s().unwrap()).unwrap();
        for row in card["ops"].list().unwrap() {
            let op = row["op"].s().unwrap();
            if row["description"].s().is_err() {
                missing.push(format!("{op} (op purpose)"));
            }
            let brief = describe_op_brief(op, None, false).unwrap();
            walk(op, "", &brief["schema"]["fields"], &mut missing);
        }
    }
    assert!(
        missing.is_empty(),
        "{} fields show no gist; give each a description whose first sentence fits 80 bytes, or a title:\n{}",
        missing.len(),
        missing.join("\n")
    );
}
