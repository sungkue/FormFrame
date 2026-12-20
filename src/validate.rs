use crate::spec::{AddlProps, ConstVal, SchemaSpec, TypeSpec};
use crate::{R, fail, json::*};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};
pub(crate) fn accepts_switch(node: &J, defs: &J) -> bool {
    [false, true].into_iter().all(|b| {
        let mut errs = Vec::new();
        fields_dyn(&J::Bool(b), node, defs, "", false, &mut false, &mut errs).is_ok()
            && errs.is_empty()
    })
}
fn is_type(v: &J, t: &str) -> bool {
    match t {
        "string" => matches!(v, J::Str(_)),
        "integer" => {
            matches!(v, J::Num(n) if n.fract() == 0. && (i32::MIN as f64..=u32::MAX as f64).contains(n))
        }
        "number" => matches!(v, J::Num(_)),
        "boolean" => matches!(v, J::Bool(_)),
        "array" => matches!(v, J::Arr(_)),
        "object" => matches!(v, J::Obj(_)),
        _ => true,
    }
}

// Layer and shape alternatives often only name required keys. In that case no
// branch can contain a binding, and a match needs no discarded error strings.
fn matches_required_choice(v: &J, options: &[J]) -> bool {
    let J::Obj(_) = v else { return false };
    let mut matched = false;
    for option in options {
        let J::Obj(fields) = option else { return false };
        let Some(J::Arr(keys)) = fields.get("required") else {
            return false;
        };
        if fields.len() != 1 {
            return false;
        }
        let mut complete = true;
        for key in keys {
            let J::Str(key) = key else { return false };
            complete &= v[key.as_str()] != J::Null;
        }
        matched |= complete;
    }
    matched
}

/// Pushes every error of `v` against `s` onto `errs` (one `path: what` line each) and walks on, so a
/// request is refused once with all of them. `bound` is set when `v` holds a time expression (a
/// string at an `x-time` node) or a position bind (an object at an `x-pos` node): values that are
/// plain only after `bind::resolve`. `Err` only for a malformed schema.
fn fields_dyn(
    v: &J,
    s: &J,
    defs: &J,
    name: &str,
    allow_refs: bool,
    bound: &mut bool,
    errs: &mut Vec<String>,
) -> R<()> {
    fields_dyn_inner(v, s, defs, name, allow_refs, false, bound, errs)
}

#[allow(clippy::too_many_arguments)]
fn fields_dyn_inner(
    v: &J,
    s: &J,
    defs: &J,
    name: &str,
    allow_refs: bool,
    allow_root_dry_run: bool,
    bound: &mut bool,
    errs: &mut Vec<String>,
) -> R<()> {
    if allow_refs && matches!(v, J::Str(s) if s.starts_with('@') && s != "@rest") {
        return Ok(());
    }
    if let (J::Str(kind), J::Str(expr)) = (&s["x-time"], v) {
        *bound = true;
        if let Err(e) = crate::bind::check_syntax(expr, kind) {
            errs.push(format!("{name}: {e}"));
        }
        return Ok(());
    }
    if s["x-pos"] != J::Null && matches!(v, J::Obj(_)) {
        *bound = true;
    }
    if let J::Str(key) = &s["$ref"] {
        return fields_dyn(
            v,
            &defs[key.rsplit('/').next().unwrap_or("")],
            defs,
            name,
            allow_refs,
            bound,
            errs,
        );
    }
    for part in s["allOf"].list()? {
        fields_dyn(v, part, defs, name, allow_refs, bound, errs)?;
    }
    if let J::Arr(options) = &s["oneOf"]
        && !matches_required_choice(v, options)
    {
        let mut tried = Vec::with_capacity(options.len());
        // walked onto `errs` and split off, so `SHOWN` counts the errors before this value too
        let mark = errs.len();
        for a in options {
            fields_dyn(v, a, defs, name, allow_refs, bound, errs)?;
            tried.push((a, errs.split_off(mark)));
        }
        if tried.iter().all(|(_, e)| !e.is_empty()) {
            one_of_error(v, tried, defs, name, errs);
            return Ok(());
        }
    }
    if s["const"] != J::Null && *v != s["const"] {
        errs.push(format!(
            "{name}: expected {}, got {}",
            s["const"].dump(),
            v.got()
        ));
        return Ok(());
    }
    if let J::Str(kind) = &s["type"]
        && !is_type(v, kind)
    {
        errs.push(format!(
            "{name}: expected {kind}, got {}; check tool describe",
            v.got()
        ));
        return Ok(());
    }
    if let J::Num(n) = *v
        && (matches!(s["minimum"], J::Num(m) if n < m)
            || matches!(s["exclusiveMinimum"], J::Num(m) if n <= m)
            || matches!(s["maximum"], J::Num(m) if n > m)
            || matches!(s["exclusiveMaximum"], J::Num(m) if n >= m))
    {
        let low = match (s["exclusiveMinimum"].f(), s["minimum"].f()) {
            (Ok(m), _) => format!("> {m}"),
            (_, Ok(m)) => format!(">= {m}"),
            _ => String::new(),
        };
        let high = match (s["exclusiveMaximum"].f(), s["maximum"].f()) {
            (Ok(m), _) => format!("< {m}"),
            (_, Ok(m)) => format!("<= {m}"),
            _ => String::new(),
        };
        let sep = if low.is_empty() || high.is_empty() {
            ""
        } else {
            " and "
        };
        errs.push(format!(
            "{name}: value outside documented range: got {n}, expected {low}{sep}{high}"
        ));
        return Ok(());
    }
    if let J::Str(value) = v
        && s["minLength"] != J::Null
        && let Ok(min) = s["minLength"].u()
        && value.chars().count() < min
    {
        errs.push(format!(
            "{name}: string too short: got {} characters, need at least {min}",
            value.chars().count()
        ));
        return Ok(());
    }
    if let J::Arr(opts) = &s["enum"]
        && !opts.contains(v)
    {
        let names = opts.iter().filter_map(|o| o.s().ok());
        let close = v
            .s()
            .ok()
            .and_then(|got| crate::discovery::suggest_closest(got, names))
            .map_or(String::new(), |c| format!("did you mean '{c}'? "));
        let why = s["description"]
            .s()
            .map(|d| format!(" ({d})"))
            .unwrap_or_default();
        errs.push(format!(
            "{name}: {close}choose one of {}{why}",
            s["enum"].dump()
        ));
        return Ok(());
    }
    if let J::Arr(a) = v {
        let (min, max) = (
            s["minItems"].opt_u(0)?,
            s["maxItems"].opt_u(u32::MAX as usize)?,
        );
        if a.len() < min || a.len() > max {
            let expected = if min == max {
                format!("exactly {min}")
            } else if max == u32::MAX as usize {
                format!("at least {min}")
            } else {
                format!("{min}..={max}")
            };
            errs.push(format!(
                "{name}: unexpected array length: got {} items, expected {expected}",
                a.len()
            ));
            return Ok(());
        }
        if s["uniqueItems"] == J::Bool(true)
            && a.iter().enumerate().any(|(i, v)| a[..i].contains(v))
        {
            errs.push(format!("{name}: duplicate items"));
            return Ok(());
        }
        if s["items"] != J::Null {
            for (i, v) in a.iter().enumerate() {
                fields_dyn(
                    v,
                    &s["items"],
                    defs,
                    &format!("{name}[{i}]"),
                    allow_refs,
                    bound,
                    errs,
                )?
            }
        }
    }
    if let J::Obj(obj) = v {
        for k in s["required"].list()? {
            if v[k.s()?] == J::Null {
                errs.push(format!("{name}: supply required field {}", k.s()?));
            }
        }
        for (k, v) in obj {
            if allow_root_dry_run && k == "dry_run" {
                if !matches!(v, J::Bool(_)) {
                    errs.push(format!(
                        "{name}.dry_run: expected boolean, got {}; check tool describe",
                        v.got()
                    ));
                }
                continue;
            }
            let field = &s["properties"][k.as_str()];
            if *field == J::Null && s["additionalProperties"] == J::Bool(false) {
                // past the shown lines only the count is read: skip the schema-wide hint search
                if errs.len() >= SHOWN {
                    errs.push(format!("{name}: unknown field '{k}'"));
                    continue;
                }
                let valid_keys: Vec<&str> = s["properties"]
                    .obj()
                    .map(|m| m.keys().map(String::as_str).collect())
                    .unwrap_or_default();
                let mut msg = format!("{name}: unknown field '{k}'");
                if let Some(alias) = crate::spec::capability::lookup_alias(Some(name), k) {
                    msg.push_str(&format!("; did you mean '{}'?", alias.target));
                } else {
                    msg.push_str(&crate::discovery::field_hint_text(k, s, defs, ""));
                }
                if !valid_keys.is_empty() {
                    let preview: Vec<&str> = valid_keys.iter().copied().take(8).collect();
                    msg.push_str(&format!(
                        "; valid: [{}]{}",
                        preview.join(", "),
                        if valid_keys.len() > 8 { ", ..." } else { "" }
                    ));
                }
                errs.push(format!(
                    "{msg}; {}",
                    if name.contains('.') {
                        "check tool describe".to_owned()
                    } else {
                        format!("run: formframe tool describe --op {name}")
                    }
                ));
                continue;
            }
            if *v != J::Null {
                if *field != J::Null {
                    fields_dyn(
                        v,
                        field,
                        defs,
                        &format!("{name}.{k}"),
                        allow_refs,
                        bound,
                        errs,
                    )?;
                } else if matches!(s["additionalProperties"], J::Obj(_)) {
                    fields_dyn(
                        v,
                        &s["additionalProperties"],
                        defs,
                        &format!("{name}.{k}"),
                        allow_refs,
                        bound,
                        errs,
                    )?;
                }
            }
        }
    }
    Ok(())
}
#[derive(Debug, Clone)]
struct HealInfo {
    did_you_mean: Option<String>,
    hint: String,
}

fn refuse_heal(errs: Vec<String>, heal: Option<HealInfo>) -> R<()> {
    let msg = match errs.len() {
        0 => return Ok(()),
        1 => errs[0].clone(),
        n => {
            let mut msg = format!("{n} errors:");
            for e in errs.iter().take(SHOWN) {
                msg.push_str("\n- ");
                msg.push_str(e);
            }
            if n > SHOWN {
                msg.push_str(&format!("\n- ... and {} more", n - SHOWN));
            }
            msg
        }
    };
    if let Some(h) = heal {
        crate::fail_heal(msg, h.did_you_mean, h.hint)
    } else {
        fail(&msg)
    }
}

/// Error lines a refusal shows; the rest are counted.
const SHOWN: usize = 20;
/// The request's errors as one refusal: one line each, the first `SHOWN` and a count of the rest.
pub(crate) fn refuse(errs: Vec<String>) -> R<()> {
    refuse_heal(errs, None)
}
fn resolved<'a>(s: &'a J, defs: &'a J) -> &'a J {
    s["$ref"]
        .s()
        .map_or(s, |k| &defs[k.rsplit('/').next().unwrap_or("")])
}
/// `s` documents the value's JSON type (through `$ref`, nested `oneOf`, `enum` and `const`); an
/// option with none of these only adds rules such as `required` to the same value.
fn takes_type(v: &J, s: &J, defs: &J) -> bool {
    let s = resolved(s, defs);
    let same = |e: &J| std::mem::discriminant(e) == std::mem::discriminant(v);
    if let Ok(t) = s["type"].s() {
        is_type(v, t)
    } else if let Ok(options) = s["oneOf"].items() {
        options.iter().any(|a| takes_type(v, a, defs))
    } else if let Ok(values) = s["enum"].items() {
        values.iter().any(same)
    } else {
        s["const"] == J::Null || same(&s["const"])
    }
}
fn shape(s: &J, defs: &J) -> String {
    let s = resolved(s, defs);
    let join = |parts: Vec<String>| parts.join(" or ");
    if let Ok(t) = s["type"].s() {
        t.to_owned()
    } else if let Ok(options) = s["oneOf"].items() {
        join(options.iter().map(|a| shape(a, defs)).collect())
    } else if let Ok(values) = s["enum"].items() {
        join(values.iter().map(J::dump).collect())
    } else {
        s["const"].dump()
    }
}
/// No `oneOf` option took the value. The options of the value's own type are the shapes it was
/// written for; an object picks the one declaring most of its keys. One such shape: its own errors
/// (path, unknown key, range). Several: each of their errors. None: the documented shapes.
fn one_of_error(
    v: &J,
    tried: Vec<(&J, Vec<String>)>,
    defs: &J,
    name: &str,
    errs: &mut Vec<String>,
) {
    let typed: Vec<_> = tried
        .iter()
        .filter(|(a, _)| takes_type(v, a, defs))
        .collect();
    if typed.is_empty() {
        let shapes: Vec<String> = tried.iter().map(|(a, _)| shape(a, defs)).collect();
        errs.push(format!(
            "{name}: expected {}, got {}",
            shapes.join(" or "),
            v.got()
        ));
        return;
    }
    let declared = |a: &J| {
        v.obj().map_or(0, |o| {
            o.keys()
                .filter(|k| resolved(a, defs)["properties"][k.as_str()] != J::Null)
                .count()
        })
    };
    let best = typed.iter().map(|(a, _)| declared(a)).max().unwrap_or(0);
    let mut why: Vec<&Vec<String>> = typed
        .iter()
        .filter(|(a, _)| declared(a) == best)
        .map(|(_, e)| e)
        .collect();
    why.dedup();
    match why.as_slice() {
        [one] => errs.extend(one.iter().cloned()),
        many => {
            let each: Vec<String> = many.iter().map(|e| e.join("; ")).collect();
            errs.push(format!(
                "{name}: matches none of its documented shapes: {}",
                each.join("; or ")
            ));
        }
    }
}

#[derive(Clone, Copy)]
enum PathSeg<'a> {
    Root(&'a str),
    Key(&'a str),
    MapKey(&'a str),
    Index(usize),
}

fn format_path(path: &[PathSeg<'_>]) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    for seg in path {
        match *seg {
            PathSeg::Root(s) => out.push_str(s),
            PathSeg::Key(k) | PathSeg::MapKey(k) => {
                out.push('.');
                out.push_str(k);
            }
            PathSeg::Index(i) => {
                let _ = write!(out, "[{i}]");
            }
        }
    }
    out
}

fn path_has_dot(path: &[PathSeg<'_>]) -> bool {
    path.iter().any(|seg| match *seg {
        PathSeg::Root(s) => s.contains('.'),
        PathSeg::Key(_) | PathSeg::MapKey(_) => true,
        PathSeg::Index(_) => false,
    })
}

fn resolve_ref(key: &str) -> Option<&'static SchemaSpec> {
    if let Some(op) = key.strip_prefix("op_") {
        crate::spec::find_op(op).map(|o| &o.schema)
    } else {
        crate::spec::find_facet(key)
    }
}

fn resolved_spec(s: &SchemaSpec) -> &SchemaSpec {
    match s.ref_name.and_then(resolve_ref) {
        Some(target) => target,
        None if s.ref_name.is_some() => &SchemaSpec::EMPTY,
        None => s,
    }
}

fn const_same_discriminant(c: &ConstVal, v: &J) -> bool {
    matches!(
        (c, v),
        (ConstVal::Null, J::Null)
            | (ConstVal::Bool(_), J::Bool(_))
            | (ConstVal::Num(_), J::Num(_))
            | (ConstVal::Str(_), J::Str(_))
            | (ConstVal::Arr(_), J::Arr(_))
            | (ConstVal::Obj(_), J::Obj(_))
    )
}

fn matches_required_choice_spec(v: &J, options: &[SchemaSpec]) -> bool {
    let J::Obj(_) = v else { return false };
    let mut matched = false;
    for option in options {
        if !option.is_only_required() {
            return false;
        }
        let complete = option.required.iter().all(|&key| v[key] != J::Null);
        matched |= complete;
    }
    matched
}

fn takes_type_spec(v: &J, s: &SchemaSpec) -> bool {
    let s = resolved_spec(s);
    if let TypeSpec::One(t) = s.ty {
        is_type(v, t)
    } else if !s.one_of.is_empty() {
        s.one_of.iter().any(|a| takes_type_spec(v, a))
    } else if let Some(values) = s.enum_vals {
        values.iter().any(|e| const_same_discriminant(e, v))
    } else {
        match &s.const_val {
            None | Some(ConstVal::Null) => true,
            Some(c) => const_same_discriminant(c, v),
        }
    }
}

fn shape_spec(s: &SchemaSpec) -> String {
    let s = resolved_spec(s);
    if let TypeSpec::One(t) = s.ty {
        t.to_owned()
    } else if !s.one_of.is_empty() {
        s.one_of
            .iter()
            .map(shape_spec)
            .collect::<Vec<_>>()
            .join(" or ")
    } else if let Some(values) = s.enum_vals {
        values
            .iter()
            .map(|c| c.to_j().dump())
            .collect::<Vec<_>>()
            .join(" or ")
    } else {
        s.const_val
            .as_ref()
            .map_or_else(|| "null".to_owned(), |c| c.to_j().dump())
    }
}

fn one_of_error_spec(
    v: &J,
    tried: Vec<(&SchemaSpec, Vec<String>, Option<HealInfo>)>,
    path: &[PathSeg<'_>],
    errs: &mut Vec<String>,
    heal: &mut Option<HealInfo>,
) {
    let typed: Vec<_> = tried
        .iter()
        .filter(|(a, _, _)| takes_type_spec(v, a))
        .collect();
    if typed.is_empty() {
        let shapes: Vec<String> = tried.iter().map(|(a, _, _)| shape_spec(a)).collect();
        errs.push(format!(
            "{}: expected {}, got {}",
            format_path(path),
            shapes.join(" or "),
            v.got()
        ));
        return;
    }
    let declared = |a: &SchemaSpec| {
        let a = resolved_spec(a);
        v.obj().map_or(0, |o| {
            o.keys()
                .filter(|k| a.property(k.as_str()).is_some())
                .count()
        })
    };
    let best = typed.iter().map(|(a, _, _)| declared(a)).max().unwrap_or(0);
    let mut why: Vec<(&Vec<String>, &Option<HealInfo>)> = typed
        .iter()
        .filter(|(a, _, _)| declared(a) == best)
        .map(|(_, e, h)| (e, h))
        .collect();
    why.dedup_by(|a, b| a.0 == b.0);
    match why.as_slice() {
        [(one, h)] => {
            if heal.is_none()
                && let Some(h) = h
            {
                *heal = Some(h.clone());
            }
            errs.extend(one.iter().cloned());
        }
        many => {
            if heal.is_none()
                && let Some((_, Some(h))) = many.iter().find(|(_, h)| h.is_some())
            {
                *heal = Some(h.clone());
            }
            let each: Vec<String> = many.iter().map(|(e, _)| e.join("; ")).collect();
            errs.push(format!(
                "{}: matches none of its documented shapes: {}",
                format_path(path),
                each.join("; or ")
            ));
        }
    }
}

const SYNONYMS: &[&[&str]] = &[
    &["audio", "sfx", "sound"],
    &["color", "colour"],
    &["pos", "position"],
    &["dir", "direction"],
    &["rot", "rotation"],
    &["len", "length"],
    &["vel", "velocity"],
];

const LIGHT_GUESSES: [&str; 8] = [
    "sun",
    "sunlight",
    "key_light",
    "light",
    "lights",
    "sky_light",
    "ambient",
    "time_of_day",
];

const LIGHT_FIELDS: [&str; 9] = [
    "look_preset",
    "lighting",
    "light_keys",
    "default_lights",
    "rim_light",
    "point_lights",
    "spot_lights",
    "background",
    "aerial_fog",
];

fn edit_distance(a: &str, b: &str) -> usize {
    let ab: Vec<char> = a.chars().collect();
    let bb: Vec<char> = b.chars().collect();
    let mut before = vec![0usize; bb.len() + 1];
    let mut prev: Vec<usize> = (0..=bb.len()).collect();
    let mut cur = vec![0usize; bb.len() + 1];
    for (i, &ca) in ab.iter().enumerate() {
        cur[0] = i + 1;
        for (j, &cb) in bb.iter().enumerate() {
            let cost = usize::from(ca != cb);
            cur[j + 1] = (prev[j + 1] + 1).min(cur[j] + 1).min(prev[j] + cost);
            if i > 0 && j > 0 && ca == bb[j - 1] && ab[i - 1] == cb {
                cur[j + 1] = cur[j + 1].min(before[j - 1] + 1);
            }
        }
        std::mem::swap(&mut before, &mut prev);
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[bb.len()]
}

fn name_parts(s: &str) -> Vec<String> {
    let mut parts: Vec<String> = s
        .split(['_', '-', '.'])
        .filter(|p| !p.is_empty())
        .map(|p| {
            let p = p.to_ascii_lowercase();
            SYNONYMS
                .iter()
                .find(|row| row.contains(&p.as_str()))
                .map_or(p, |row| row[0].to_owned())
        })
        .collect();
    parts.sort();
    parts
}

fn closeness(query: &str, cand: &str) -> Option<(usize, usize)> {
    let norm = |s: &str| -> String {
        s.chars()
            .filter(|c| !matches!(c, '.' | '_' | '-'))
            .map(|c| c.to_ascii_lowercase())
            .collect()
    };
    let (q, c) = (norm(query), norm(cand));
    let q_len = q.chars().count();
    let shorter = q_len.min(c.chars().count());
    if c == q {
        return Some((0, 0));
    }
    let (parts, candidate) = (name_parts(query), name_parts(cand));
    if parts == candidate {
        Some((1, 0))
    } else if (shorter >= 3 && (c.contains(&q) || q.contains(&c)))
        || (parts.len() >= 2 && parts.iter().all(|p| candidate.contains(p)))
    {
        Some((2, 0))
    } else {
        let d = edit_distance(&q, &c);
        (d <= (q_len / 3).max(1)).then_some((3, d))
    }
}

fn props_of_spec(node: &SchemaSpec, depth: usize) -> BTreeMap<&str, &SchemaSpec> {
    let mut out = BTreeMap::new();
    if depth > 4 {
        return out;
    }
    let mut n = resolved_spec(node);
    if matches!(n.ty, TypeSpec::One("array"))
        && let Some(it) = n.items
    {
        n = resolved_spec(it);
    }
    for f in n.properties {
        out.insert(f.name, &f.schema);
    }
    for branch in n.one_of.iter().chain(n.any_of).chain(n.all_of) {
        for (k, p) in props_of_spec(branch, depth + 1) {
            out.entry(k).or_insert(p);
        }
    }
    out
}

/// Pure-Rust BFS hint finder over `&SchemaSpec` (zero `WIRE` parse even on cold error paths).
fn field_hints_spec(query: &str, node: &SchemaSpec) -> Vec<String> {
    let mut found: Vec<(usize, usize, usize, String)> = Vec::new();
    let mut level: Vec<(String, &SchemaSpec)> = vec![(String::new(), node)];
    for depth in 0..5 {
        let mut next = Vec::new();
        for (path, v) in &level {
            for (k, child) in props_of_spec(v, 0) {
                let p = if path.is_empty() {
                    k.to_owned()
                } else {
                    format!("{path}.{k}")
                };
                let whole = closeness(query, &p).filter(|r| r.0 <= 1);
                if let Some((class, d)) = closeness(query, k)
                    .into_iter()
                    .chain(whole)
                    .min()
                    .filter(|r| depth == 0 || r.0 != 2)
                {
                    found.push((class, depth, d, p.clone()));
                }
                next.push((p, child));
            }
        }
        level = next;
    }
    found.sort_by(|a, b| (a.0, a.1, a.2, a.3.len(), &a.3).cmp(&(b.0, b.1, b.2, b.3.len(), &b.3)));
    let Some(&(class, depth, ..)) = found.first() else {
        return Vec::new();
    };
    found
        .into_iter()
        .filter(|f| f.1 == depth && (depth == 0 || f.0 == class))
        .take(3)
        .map(|f| f.3)
        .collect()
}

fn format_alias_heal(a: &crate::spec::capability::SelfHealAlias, root_op: &str) -> HealInfo {
    let mut hint = format!("{} Example: {}", a.note, a.snippet);
    if !a.target.starts_with("--") {
        let command = match a.op {
            Some(_) => format!("tool describe --op {root_op} --fields {} --json", a.target),
            None => format!("{} spec", a.target),
        };
        hint.push_str(&format!("; run: formframe {command}"));
    }
    HealInfo {
        did_you_mean: Some(a.target.to_owned()),
        hint,
    }
}

fn cold_field_hint(
    k: &str,
    s: &SchemaSpec,
    root_op: &str,
    path: &[PathSeg<'_>],
) -> (String, Option<HealInfo>) {
    if let Some(alias) = crate::spec::capability::lookup_alias(Some(root_op), k) {
        return (
            format!("; did you mean '{}'?", alias.target),
            Some(format_alias_heal(alias, root_op)),
        );
    }
    if LIGHT_GUESSES.contains(&k.to_ascii_lowercase().as_str()) {
        let props = props_of_spec(s, 0);
        let lights: Vec<&str> = LIGHT_FIELDS
            .into_iter()
            .filter(|f| props.contains_key(f))
            .collect();
        if !lights.is_empty() {
            return (format!("; lighting fields: {}", lights.join(", ")), None);
        }
    }
    let hints = field_hints_spec(k, s);
    if hints.is_empty() {
        return (String::new(), None);
    }
    let quoted: Vec<String> = hints.iter().map(|h| format!("'{h}'")).collect();
    let text = format!("; did you mean {}?", quoted.join(", "));
    let heal = {
        let first = &hints[0];
        // --fields descends through arrays by property and through named maps by '*'.
        let mut field = String::new();
        for seg in path {
            match seg {
                PathSeg::Key(key) => field.push_str(key),
                PathSeg::MapKey(_) => field.push('*'),
                PathSeg::Root(_) | PathSeg::Index(_) => continue,
            }
            field.push('.');
        }
        field.push_str(first);
        Some(HealInfo {
            did_you_mean: Some(first.clone()),
            hint: format!(
                "use '{first}' (run: formframe tool describe --op {root_op} --fields {field} --json)"
            ),
        })
    };
    (text, heal)
}

/// Zero-allocation pass over `s` mirroring `fields_spec`'s exact control flow and `bound` mutations.
fn check_spec(v: &J, s: &SchemaSpec, allow_refs: bool, bound: &mut bool) -> bool {
    if allow_refs && matches!(v, J::Str(s) if s.starts_with('@') && s != "@rest") {
        return true;
    }
    if let (Some(kind), J::Str(expr)) = (s.x_time, v) {
        *bound = true;
        return crate::bind::check_syntax(expr, kind).is_ok();
    }
    if s.x_pos && matches!(v, J::Obj(_)) {
        *bound = true;
    }
    if let Some(key) = s.ref_name {
        return resolve_ref(key).is_none_or(|target| check_spec(v, target, allow_refs, bound));
    }
    let mut ok = true;
    for part in s.all_of {
        ok &= check_spec(v, part, allow_refs, bound);
    }
    if !s.one_of.is_empty() && !matches_required_choice_spec(v, s.one_of) {
        let mut any_ok = false;
        for a in s.one_of {
            if check_spec(v, a, allow_refs, bound) {
                any_ok = true;
            }
        }
        if !any_ok {
            return false;
        }
    }
    if let Some(c) = &s.const_val
        && !matches!(c, ConstVal::Null)
        && !c.eq_j(v)
    {
        return false;
    }
    if let TypeSpec::One(kind) = s.ty
        && !is_type(v, kind)
    {
        return false;
    }
    if let J::Num(n) = *v
        && (s.minimum.is_some_and(|m| n < m)
            || s.exclusive_minimum.is_some_and(|m| n <= m)
            || s.maximum.is_some_and(|m| n > m)
            || s.exclusive_maximum.is_some_and(|m| n >= m))
    {
        return false;
    }
    if let J::Str(value) = v
        && let Some(min) = s.min_length
        && value.chars().count() < min
    {
        return false;
    }
    if let Some(opts) = s.enum_vals
        && !opts.iter().any(|o| o.eq_j(v))
    {
        return false;
    }
    if let J::Arr(a) = v {
        let min = s.min_items.unwrap_or(0);
        let max = s.max_items.unwrap_or(u32::MAX as usize);
        if a.len() < min || a.len() > max {
            return false;
        }
        if s.unique_items && a.iter().enumerate().any(|(i, x)| a[..i].contains(x)) {
            return false;
        }
        if let Some(it) = s.items {
            for x in a {
                ok &= check_spec(x, it, allow_refs, bound);
                if !ok && *bound {
                    return false;
                }
            }
        }
    }
    if let J::Obj(obj) = v {
        for &k in s.required {
            if v[k] == J::Null {
                ok = false;
            }
        }
        if !ok && *bound {
            return false;
        }
        for (k, val) in obj {
            let field = s.property(k.as_str());
            if field.is_none() && matches!(s.additional_properties, AddlProps::Closed) {
                ok = false;
                if *bound {
                    return false;
                }
                continue;
            }
            if *val != J::Null {
                if let Some(f) = field {
                    ok &= check_spec(val, f, allow_refs, bound);
                } else if let AddlProps::Schema(extra) = s.additional_properties {
                    ok &= check_spec(val, extra, allow_refs, bound);
                }
                if !ok && *bound {
                    return false;
                }
            }
        }
    }
    ok
}

/// Precompiled zero-parse validator over `&'static SchemaSpec`. Validates the exact same keywords
/// as [`fields_dyn`] while avoiding path `String` allocations on valid values.
fn fields_spec<'a>(
    v: &'a J,
    s: &'a SchemaSpec,
    path: &mut Vec<PathSeg<'a>>,
    allow_refs: bool,
    bound: &mut bool,
    errs: &mut Vec<String>,
) {
    let mut heal = None;
    let root_op = match path.first().copied() {
        Some(PathSeg::Root(r)) => r,
        _ => "",
    };
    fields_spec_inner(
        v, s, path, root_op, allow_refs, false, bound, errs, &mut heal,
    );
}

#[allow(clippy::too_many_arguments)]
fn fields_spec_inner<'a>(
    v: &'a J,
    s: &'a SchemaSpec,
    path: &mut Vec<PathSeg<'a>>,
    root_op: &str,
    allow_refs: bool,
    allow_root_dry_run: bool,
    bound: &mut bool,
    errs: &mut Vec<String>,
    heal: &mut Option<HealInfo>,
) {
    if allow_refs && matches!(v, J::Str(s) if s.starts_with('@') && s != "@rest") {
        return;
    }
    if let (Some(kind), J::Str(expr)) = (s.x_time, v) {
        *bound = true;
        if let Err(e) = crate::bind::check_syntax(expr, kind) {
            errs.push(format!("{}: {e}", format_path(path)));
        }
        return;
    }
    if s.x_pos && matches!(v, J::Obj(_)) {
        *bound = true;
    }
    if let Some(key) = s.ref_name {
        if let Some(target) = resolve_ref(key) {
            fields_spec_inner(
                v,
                target,
                path,
                root_op,
                allow_refs,
                allow_root_dry_run,
                bound,
                errs,
                heal,
            );
        }
        return;
    }
    for part in s.all_of {
        fields_spec_inner(
            v,
            part,
            path,
            root_op,
            allow_refs,
            allow_root_dry_run,
            bound,
            errs,
            heal,
        );
    }
    if !s.one_of.is_empty() && !matches_required_choice_spec(v, s.one_of) {
        let mut any_ok = false;
        for a in s.one_of {
            if check_spec(v, a, allow_refs, bound) {
                any_ok = true;
            }
        }
        if !any_ok {
            let mut tried = Vec::with_capacity(s.one_of.len());
            // walked onto `errs` and split off, so `SHOWN` counts the errors before this value too
            let mark = errs.len();
            let mut sink_bound = *bound;
            for a in s.one_of {
                let mut branch_heal = None;
                fields_spec_inner(
                    v,
                    a,
                    path,
                    root_op,
                    allow_refs,
                    false,
                    &mut sink_bound,
                    errs,
                    &mut branch_heal,
                );
                tried.push((a, errs.split_off(mark), branch_heal));
            }
            one_of_error_spec(v, tried, path, errs, heal);
            return;
        }
    }
    if let Some(c) = &s.const_val
        && !matches!(c, ConstVal::Null)
        && !c.eq_j(v)
    {
        errs.push(format!(
            "{}: expected {}, got {}",
            format_path(path),
            c.to_j().dump(),
            v.got()
        ));
        return;
    }
    if let TypeSpec::One(kind) = s.ty
        && !is_type(v, kind)
    {
        errs.push(format!(
            "{}: expected {kind}, got {}; check tool describe",
            format_path(path),
            v.got()
        ));
        return;
    }
    if let J::Num(n) = *v
        && (s.minimum.is_some_and(|m| n < m)
            || s.exclusive_minimum.is_some_and(|m| n <= m)
            || s.maximum.is_some_and(|m| n > m)
            || s.exclusive_maximum.is_some_and(|m| n >= m))
    {
        let low = match (s.exclusive_minimum, s.minimum) {
            (Some(m), _) => format!("> {m}"),
            (_, Some(m)) => format!(">= {m}"),
            _ => String::new(),
        };
        let high = match (s.exclusive_maximum, s.maximum) {
            (Some(m), _) => format!("< {m}"),
            (_, Some(m)) => format!("<= {m}"),
            _ => String::new(),
        };
        let sep = if low.is_empty() || high.is_empty() {
            ""
        } else {
            " and "
        };
        errs.push(format!(
            "{}: value outside documented range: got {n}, expected {low}{sep}{high}",
            format_path(path)
        ));
        return;
    }
    if let J::Str(value) = v
        && let Some(min) = s.min_length
        && value.chars().count() < min
    {
        errs.push(format!(
            "{}: string too short: got {} characters, need at least {min}",
            format_path(path),
            value.chars().count()
        ));
        return;
    }
    if let Some(opts) = s.enum_vals
        && !opts.iter().any(|o| o.eq_j(v))
    {
        let names = opts.iter().filter_map(|o| match o {
            ConstVal::Str(st) => Some(*st),
            _ => None,
        });
        let best = v
            .s()
            .ok()
            .and_then(|got| crate::discovery::suggest_closest(got, names));
        let close = best.map_or(String::new(), |c| format!("did you mean '{c}'? "));
        if let Some(c) = best
            && heal.is_none()
        {
            *heal = Some(HealInfo {
                did_you_mean: Some(c.to_owned()),
                hint: format!("set {} to '{c}'", format_path(path)),
            });
        }
        let why = s.description.map(|d| format!(" ({d})")).unwrap_or_default();
        let dumped = arr(opts.iter().map(ConstVal::to_j)).dump();
        errs.push(format!(
            "{}: {close}choose one of {dumped}{why}",
            format_path(path)
        ));
        return;
    }
    if let J::Arr(a) = v {
        let min = s.min_items.unwrap_or(0);
        let max = s.max_items.unwrap_or(u32::MAX as usize);
        if a.len() < min || a.len() > max {
            let expected = if min == max {
                format!("exactly {min}")
            } else if max == u32::MAX as usize {
                format!("at least {min}")
            } else {
                format!("{min}..={max}")
            };
            errs.push(format!(
                "{}: unexpected array length: got {} items, expected {expected}",
                format_path(path),
                a.len()
            ));
            return;
        }
        if s.unique_items && a.iter().enumerate().any(|(i, x)| a[..i].contains(x)) {
            errs.push(format!("{}: duplicate items", format_path(path)));
            return;
        }
        if let Some(it) = s.items {
            for (i, x) in a.iter().enumerate() {
                path.push(PathSeg::Index(i));
                fields_spec_inner(x, it, path, root_op, allow_refs, false, bound, errs, heal);
                path.pop();
            }
        }
    }
    if let J::Obj(obj) = v {
        for &k in s.required {
            if v[k] == J::Null {
                errs.push(format!("{}: supply required field {k}", format_path(path)));
            }
        }
        for (k, val) in obj {
            if allow_root_dry_run && k == "dry_run" {
                if !matches!(val, J::Bool(_)) {
                    errs.push(format!(
                        "{}.dry_run: expected boolean, got {}; check tool describe",
                        format_path(path),
                        val.got()
                    ));
                }
                continue;
            }
            let field = s.property(k.as_str());
            if field.is_none() && matches!(s.additional_properties, AddlProps::Closed) {
                // past the shown lines only the count is read: skip the schema-wide hint search
                if errs.len() >= SHOWN {
                    errs.push(format!("{}: unknown field '{k}'", format_path(path)));
                    continue;
                }
                let name = format_path(path);
                let mut msg = format!("{name}: unknown field '{k}'");
                let (hint_txt, field_heal) = cold_field_hint(k, s, root_op, path);
                msg.push_str(&hint_txt);
                if heal.is_none() && field_heal.is_some() {
                    *heal = field_heal;
                }
                if !s.properties.is_empty() {
                    let preview: Vec<&str> = s.properties.iter().map(|f| f.name).take(8).collect();
                    msg.push_str(&format!(
                        "; valid: [{}]{}",
                        preview.join(", "),
                        if s.properties.len() > 8 { ", ..." } else { "" }
                    ));
                }
                errs.push(format!(
                    "{msg}; {}",
                    if path_has_dot(path) {
                        "check tool describe".to_owned()
                    } else {
                        format!("run: formframe tool describe --op {name}")
                    }
                ));
                continue;
            }
            if *val != J::Null {
                if let Some(f) = field {
                    path.push(PathSeg::Key(k.as_str()));
                    fields_spec_inner(val, f, path, root_op, allow_refs, false, bound, errs, heal);
                    path.pop();
                } else if let AddlProps::Schema(extra) = s.additional_properties {
                    path.push(PathSeg::MapKey(k.as_str()));
                    fields_spec_inner(
                        val, extra, path, root_op, allow_refs, false, bound, errs, heal,
                    );
                    path.pop();
                }
            }
        }
    }
}

fn op_has_ext_hooks(op_spec: &crate::spec::OpSpec, reg: &crate::ext::ExtensionRegistry) -> bool {
    if reg.find_op(op_spec.name).is_some() {
        return true;
    }
    use crate::ops::HookFields;
    let has_physics = || reg.physics_hooks().iter().any(|h| h.shot_field().is_some());
    match op_spec.hook_fields {
        HookFields::None => false,
        HookFields::Physics => has_physics(),
        HookFields::PhysicsScene => has_physics() || !reg.scene_hooks().is_empty(),
        HookFields::All => {
            has_physics() || !reg.scene_hooks().is_empty() || !reg.render_hooks().is_empty()
        }
    }
}

/// Top-level input files `(field, path)`; skips `cameras` the op writes and `audio` of a track-only shot.
fn top_level_inputs(j: &J) -> R<Vec<(&'static str, &str)>> {
    let op = j["op"].s()?;
    let cameras_written = crate::ops::writes_cameras(op);
    Ok(crate::ops::INPUT_FIELDS
        .into_iter()
        .filter(|&k| {
            !((k == "cameras" && cameras_written)
                || (k == "audio" && op == "shot" && crate::shot::tracks_only(j)))
        })
        .filter_map(|k| Some((k, j[k].s().ok()?)))
        .collect())
}

fn missing(p: &str, planned: &BTreeSet<String>) -> bool {
    !p.starts_with('@')
        && !p.starts_with("builtin:")
        && !planned.contains(p)
        && !Path::new(p).is_file()
}

/// Request boundary: a missing top-level input fails with its resolved path instead of a bare OS error.
pub fn top_level_files(j: &J) -> R<()> {
    let op = j["op"].s()?;
    for (k, p) in top_level_inputs(j)? {
        if missing(p, &BTreeSet::new()) {
            return fail(&format!(
                "{op}.{k}: file not found: {p} (relative paths in a job file resolve from the job file's folder; stdin '-' resolves from the current folder)"
            ));
        }
    }
    Ok(())
}

pub(crate) fn collect_input_paths(j: &J) -> R<Vec<(String, String)>> {
    let mut paths: Vec<(String, String)> = top_level_inputs(j)?
        .into_iter()
        .map(|(k, p)| {
            (
                format!("{k}: missing input {p}; provide an existing file"),
                p.to_owned(),
            )
        })
        .collect();
    if j["op"].s()? == "make-model"
        && (j["script"] != J::Null || j["script_file"] != J::Null || j["generators"] != J::Null)
    {
        if let J::Obj(parts) = &j["surface_maps"] {
            for (part, spec) in parts {
                for key in ["base_color", "normal", "metallic_roughness"] {
                    if let Ok(p) = spec[key].s() {
                        paths.push((
                            format!("surface_maps.{part}.{key}: missing input {p}"),
                            p.to_owned(),
                        ));
                    }
                }
            }
        }
        for key in ["ref_depth", "ref_normal"] {
            if let Ok(p) = j[key].s() {
                paths.push((format!("{key}: missing input {p}"), p.to_owned()));
            }
        }
    }
    for light in j["spot_lights"].list()? {
        if let Ok(p) = light["ies"].s() {
            paths.push((format!("spot_lights.ies: missing input {p}"), p.to_owned()));
        }
    }
    if let Ok(p) = j["direct"]["lips"]["audio"].s() {
        paths.push((
            format!("direct.lips.audio: missing input {p}"),
            p.to_owned(),
        ));
    } else if let Ok(items) = j["direct"]["lips"].list() {
        for (i, item) in items.iter().enumerate() {
            if let Ok(p) = item["audio"].s() {
                paths.push((
                    format!("direct.lips.{i}.audio: missing input {p}"),
                    p.to_owned(),
                ));
            }
        }
    }
    if let Ok(p) = j["direct"]["lut"].s() {
        paths.push((format!("direct.lut: missing input {p}"), p.to_owned()));
    }
    if let Ok(ui) = j["ui"].obj() {
        if let Ok(p) = j["ui"]["subtitles"]["file"].s() {
            paths.push((
                format!("ui.subtitles.file: missing input {p}"),
                p.to_owned(),
            ));
        }
        fn graphics_inputs(container: &J, paths: &mut Vec<(String, String)>) -> R<()> {
            for layer in container["layers"].list()? {
                for (key, file) in [
                    ("svg", &layer["svg"]),
                    ("image.file", &layer["image"]["file"]),
                ] {
                    if let Ok(p) = file.s() {
                        paths.push((format!("ui.layers.{key}: missing input {p}"), p.to_owned()));
                    }
                }
                for group in crate::ops::UI_GROUPS {
                    graphics_inputs(&layer[group], paths)?;
                }
            }
            Ok(())
        }
        graphics_inputs(&j["ui"], &mut paths)?;
        if let Some(J::Obj(defs)) = ui.get("defs") {
            for def in defs.values() {
                graphics_inputs(def, &mut paths)?;
            }
        }
        for key in crate::ops::SPEECH_INPUT_FIELDS {
            if let Ok(p) = j["ui"]["speech"][key].s() {
                paths.push((format!("ui.speech.{key}: missing input {p}"), p.to_owned()));
            }
        }
    }
    if !crate::shot::tracks_only(j)
        && let Ok(p) = j["hdri"]["path"].s()
    {
        paths.push((format!("hdri.path: missing input {p}"), p.to_owned()));
    }
    if !crate::shot::tracks_only(j)
        && let Ok(p) = j["background"]["image"].s()
    {
        paths.push((format!("missing background image {p}"), p.to_owned()));
    }
    match &j["reference"] {
        J::Str(p) => {
            paths.push((format!("reference: missing input {p}"), p.to_owned()));
        }
        J::Arr(items) => {
            for item in items {
                if let Ok(p) = item["image"].s() {
                    paths.push((format!("reference.image: missing input {p}"), p.to_owned()));
                }
            }
        }
        _ => {}
    }
    for beat in j["beats"].list()?.iter().chain(
        j["actors"]
            .list()?
            .iter()
            .flat_map(|a| a["beats"].list().unwrap_or(&[])),
    ) {
        if let Ok(p) = beat["model"].s() {
            paths.push((format!("beats.model: missing input {p}"), p.to_owned()));
        }
    }
    for ext in j["mesh_penetration"]["external"].list().unwrap_or(&[]) {
        if let Ok(p) = ext["model"].s() {
            paths.push((
                format!("mesh_penetration.external.model: missing input {p}"),
                p.to_owned(),
            ));
        }
    }
    for (i, item) in j["support_checks"].list().unwrap_or(&[]).iter().enumerate() {
        if let Ok(p) = item["target"]["external"]["model"].s() {
            paths.push((
                format!("support_checks.{i}.target.external.model: missing input {p}"),
                p.to_owned(),
            ));
        }
    }
    for k in ["views", "views2d"] {
        if let J::Obj(views) = &j[k] {
            for value in views.values() {
                if let Ok(p) = value.s() {
                    paths.push((format!("{k}: missing input {p}"), p.to_owned()));
                }
            }
        }
    }
    fn textures(tex: &J, label: &str, paths: &mut Vec<(String, String)>) {
        let add = |v: &J| {
            if let Ok(p) = v.s() {
                paths.push((format!("{label} missing: {p}"), p.to_owned()));
            }
        };
        match tex {
            J::Arr(a) => a.iter().for_each(add),
            J::Obj(m) => m.values().for_each(add),
            _ => {}
        }
    }
    let mut collect_item = |c: &J| {
        let overlay = &c["overlay"];
        for (src, key) in crate::ops::ITEM_INPUT_FIELDS
            .map(|k| (c, k))
            .into_iter()
            .chain(crate::ops::OVERLAY_INPUT_FIELDS.map(|k| (overlay, k)))
        {
            if let Ok(p) = src[key].s() {
                paths.push((format!("comparison {key} missing: {p}"), p.to_owned()));
            }
        }
        if c["custom_shader"] != J::Null {
            let cs = &c["custom_shader"];
            if let Ok(p) = cs["glsl"].s() {
                paths.push((format!("custom_shader.glsl missing: {p}"), p.to_owned()));
            }
            textures(&cs["textures"], "custom_shader texture", &mut paths);
        }
    };
    for k in crate::ops::PATH_ITEM_ARRAYS {
        for item in j[k].list()? {
            collect_item(item);
            if k == "instances" {
                for entry in item["material_overrides"].list()? {
                    collect_item(entry);
                }
            }
        }
    }
    collect_item(&j["layer"]);
    collect_item(&j["look_at"]["target_actor"]);
    for p in j["screen_shaders"].list()? {
        // `to` as an array is a colour, as a string a picture path
        for what in crate::ops::SCREEN_INPUT_FIELDS {
            if let Ok(s) = p[what].s() {
                paths.push((format!("screen_shaders.{what} missing: {s}"), s.to_owned()));
            }
        }
        textures(&p["textures"], "screen_shaders.textures", &mut paths);
    }
    if let J::Obj(ea) = &j["event_audio"] {
        if let Some(ev) = ea.get("events")
            && let Ok(p) = ev.s()
        {
            paths.push((format!("event_audio.events missing: {p}"), p.to_owned()));
        }
        let mut push_sound = |label: &str, val: &J| {
            if let Ok(p) = val.s() {
                paths.push((format!("event_audio {label} missing: {p}"), p.to_owned()));
            } else if let Ok(p) = val["audio"].s() {
                paths.push((format!("event_audio {label} missing: {p}"), p.to_owned()));
            }
        };
        if let Some(J::Obj(sounds)) = ea.get("sounds") {
            for (k, val) in sounds {
                push_sound(k, val);
            }
        }
        for (k, val) in ea {
            if !matches!(k.as_str(), "events" | "only_kind" | "sounds") {
                push_sound(k, val);
            }
        }
    }
    for actor in std::iter::once(j).chain(j["actors"].list()?) {
        if actor["mesh_sequence"] != J::Null
            && crate::batch::dependencies(&actor["mesh_sequence"]).is_empty()
        {
            for p in crate::shot::expand_mesh_sequence(&actor["mesh_sequence"])? {
                let s = p.to_string_lossy().into_owned();
                paths.push((format!("mesh_sequence missing: {s}"), s));
            }
        }
    }
    for (_, p) in &paths {
        check_input_path(p)?;
    }
    Ok(paths)
}

/// Every input path field names a file: text pasted in its place (multi-line, JSON, markup, GLSL) is refused
/// here, once per job, instead of surfacing later as a missing file. Runs after `ops::resolve` may have
/// prefixed the job folder, so markers are searched anywhere in the value.
fn check_input_path(p: &str) -> R<()> {
    const INLINE: [&str; 6] = ["\n", "\r", "{\"", "\":", "</", "/>"];
    // "void " alone is also the end of ordinary path components such as "avoid collision".
    let glsl = p.contains(['{', ';'])
        && ["void ", "vec4 ", "shade_custom("]
            .iter()
            .any(|t| p.contains(t));
    if p.starts_with(['{', '[', '<']) || INLINE.iter().any(|t| p.contains(t)) || glsl {
        let head: String = p.chars().take(48).collect();
        return fail(&format!(
            "expects a file path, got inline source ({head:?}...); write it to a file (.glsl for custom_shader.glsl) and pass that path"
        ));
    }
    Ok(())
}

pub fn inputs(j: &J, planned: &BTreeSet<String>) -> R<()> {
    let paths = collect_input_paths(j)?;
    let mut checked = BTreeSet::new();
    for (err_msg, p) in &paths {
        if checked.insert(p) && missing(p, planned) {
            return fail(err_msg);
        }
    }
    Ok(())
}

pub fn async_inputs(j: &J, planned: &BTreeSet<String>) -> R<()> {
    inputs(j, planned)?;
    pre_run(j)
}

/// The request's own planned output (`jobs::planned`) must not exist yet, dry run included, so
/// every path refuses before work starts. Leaf requests only: a batch owns its step outputs
/// (receipts, cached versions). Not checked where the op may leave `output` alone
/// (`OpDef::may_skip_output`; a shot dry run with `trajectory_out` writes only that file) or
/// replaces it: a png_seq shot writes into an existing directory, an in-place undo replaces its
/// model, and make-model with `overwrite` replaces its output.
pub fn fresh_output(j: &J) -> R<()> {
    let op = j["op"].s()?;
    if op == "make-model" {
        crate::modeler::check_outputs(j)?;
    }
    let shot = op == "shot";
    if (shot && j["format"].s().ok() == Some("png_seq"))
        || (shot && j["dry_run"] == J::Bool(true) && j["trajectory_out"] != J::Null)
        || (op == "undo" && j["in_place"] == J::Bool(true))
        || (op == "make-model" && j["overwrite"] == J::Bool(true))
        || crate::ops::lookup(op)
            .and_then(|o| o.def())
            .is_some_and(|d| d.may_skip_output(&j["mode"]))
    {
        return Ok(());
    }
    match crate::jobs::planned(j)?.s() {
        // A tracks-only shot can name the preview trajectory as its primary
        // output. World::write_trajectory verifies every byte before reuse.
        Ok(p) if shot && crate::shot::tracks_only(j) && j["trajectory_out"].s().ok() == Some(p) => {
            Ok(())
        }
        Ok(p) => new_output(j, Path::new(p)),
        Err(_) => Ok(()),
    }
}

/// Refuses an existing `p` that `j` would write. `--final` (CLI, synchronous shot) moves a shot's
/// files aside before the run.
pub(crate) fn new_output(j: &J, p: &Path) -> R<()> {
    if !p.exists() {
        return Ok(());
    }
    let fix = if j["op"].s().ok() == Some("shot") && j["async"] != J::Bool(true) {
        let field = crate::shot::TRACK_OUTPUTS
            .into_iter()
            .find(|&k| j[k].s().is_ok_and(|s| Path::new(s) == p))
            .unwrap_or("output");
        format!(
            "use --override {field}=<new_path> or replace it with --final during a real render (without --dry-run)"
        )
    } else {
        "choose a new output path".to_owned()
    };
    fail(&format!("output already exists: {}; {fix}", p.display()))
}

/// Checks every run makes before work starts (sync, async, batch step, dry run), so a dry run
/// refuses what the render would.
pub fn pre_run(j: &J) -> R<()> {
    if let Ok(limit) = j["texture_max"].u() {
        texture_limit(limit)?;
    }
    if let Some(check) = crate::ops::lookup(j["op"].s()?)
        .and_then(|o| o.def())
        .and_then(|d| d.pre_run_check)
    {
        check(j)?;
    }
    Ok(())
}

pub fn request(j: &J) -> R<()> {
    request_inner(j, false)
}

pub fn request_template(j: &J) -> R<()> {
    request_inner(j, true)
}

/// The content of a file named by `op`'s `field` meets the shape documented for the inline form,
/// with errors named as inline (`retarget.timing.tell_s`). A path-only field has no shape to check.
pub(crate) fn file_content(op: &str, field: &str, v: &J) -> R<()> {
    let Some(op_spec) = crate::spec::find_op(op) else {
        return Ok(());
    };
    let Some(spec) = op_spec.schema.property(field) else {
        return Ok(());
    };
    match spec.one_of.iter().find(|s| s.ty != TypeSpec::One("string")) {
        Some(inline) => {
            let mut errs = Vec::new();
            let target = if field == "views2d" && matches!(v, J::Obj(_)) {
                spec
            } else {
                inline
            };
            let mut path = vec![PathSeg::Root(op), PathSeg::Key(field)];
            fields_spec(v, target, &mut path, false, &mut false, &mut errs);
            refuse(errs)
        }
        None => Ok(()),
    }
}

/// The op's own value checks (`OpDef::check`).
pub(crate) fn op_check(j: &J) -> R<()> {
    let Some(op) = crate::ops::lookup(j["op"].s()?).and_then(|o| o.def()) else {
        return Ok(());
    };
    // Model::clip always resolves @rest to the bind pose, even after a named export.
    if let crate::ops::Exec::Model(model) = &op.exec
        && model.motion != crate::ops::MotionEdit::None
        && !model.is_analysis(&j["mode"])
        && j["clip"].s().ok() == Some("@rest")
    {
        return fail(&format!(
            "{}.clip: @rest is the rest pose; choose a different output clip name",
            op.name
        ));
    }
    match op.check {
        Some(check) => check(j),
        None => Ok(()),
    }
}

/// Validate a bundle before publishing it. The fast path avoids walking unrelated
/// preset references for typo suggestions while the pack is still being loaded.
pub(crate) fn preset_field(family: &str, key: &str, value: &J) -> R<()> {
    let owner = match family {
        "look_preset" => "op_shot",
        "material_preset" => "material_override",
        _ => return fail("unknown preset family"),
    };
    let field = resolve_ref(owner)
        .and_then(|schema| schema.property(key))
        .ok_or_else(|| format!("{family}: unknown field '{key}'"))?;
    if !check_spec(value, field, false, &mut false) {
        return fail(&format!(
            "{family}.{key}: invalid value, got {}",
            value.got()
        ));
    }
    Ok(())
}

fn request_inner(j: &J, allow_refs: bool) -> R<()> {
    crate::preset_pack::check()?;
    crate::ext::check_community_pro_request(j)?;
    let op = j["op"].s()?;
    let reg = crate::ext::current();
    let mut errs = Vec::new();
    if let Some(v) = j.obj()?.get("async")
        && !matches!(v, J::Bool(_))
    {
        errs.push("async: must be boolean".to_owned());
    }
    let found = crate::ops::lookup(op);
    let def = found.as_ref().and_then(|o| o.def());
    let coordinator = def.is_some_and(|d| matches!(d.exec, crate::ops::Exec::Batch));
    let job_control = def.is_some_and(|d| matches!(d.exec, crate::ops::Exec::JobControl));
    let use_dyn = match &found {
        Some(crate::ops::Op::Ext(_)) => true,
        Some(crate::ops::Op::Builtin(d)) => reg.as_deref().is_some_and(|r| op_has_ext_hooks(d, r)),
        None => {
            if let Some(a) = crate::spec::capability::lookup_alias(None, op) {
                let msg = format!(
                    "unknown operation '{op}'; run: formframe tool index; did you mean '{}'?",
                    a.target
                );
                let h = format_alias_heal(a, op);
                return crate::fail_heal(msg, h.did_you_mean, h.hint);
            }
            let mut all_ops: Vec<&str> = crate::spec::OPS.iter().map(|o| o.name).collect();
            if let Some(r) = reg.as_deref() {
                all_ops.extend(r.op_specs().map(|o| o.op));
            }
            let mut msg = format!("unknown operation '{op}'; run: formframe tool index");
            if let Some(sugg) = crate::discovery::suggest_closest(op, all_ops) {
                msg.push_str(&format!("; did you mean '{sugg}'?"));
                return crate::fail_heal(
                    msg,
                    Some(sugg.to_owned()),
                    format!("use op '{sugg}' (run: formframe tool describe --op {sugg} --json)"),
                );
            }
            return fail(&msg);
        }
    };
    let mut bound = false;
    let mut heal = None;
    if use_dyn {
        let merged = crate::ext::job_schema();
        let defs = &merged["$defs"];
        let spec = &defs[format!("op_{op}").as_str()];
        fields_dyn_inner(
            j,
            spec,
            defs,
            op,
            allow_refs || coordinator,
            job_control,
            &mut bound,
            &mut errs,
        )?;
        // an op schema closed by `additionalProperties: false` had its unknown fields named by `fields_dyn`
        let open = spec["additionalProperties"] != J::Bool(false);
        for (k, v) in j.obj()? {
            if job_control && k == "dry_run" {
                continue;
            }
            if !open && spec["properties"][k.as_str()] == J::Null {
                // Closed extension schemas already emitted the error in fields_dyn_inner.
                // Carry the same structured correction as the compiled validator.
                if let Some(alias) = crate::spec::capability::lookup_alias(Some(op), k) {
                    heal.get_or_insert_with(|| format_alias_heal(alias, op));
                }
            } else if open && *v != J::Null && spec["properties"][k.as_str()] == J::Null {
                let valid_keys: Vec<&str> = spec["properties"]
                    .obj()
                    .map(|m| {
                        m.keys()
                            .map(String::as_str)
                            .filter(|p| *p != "op")
                            .collect()
                    })
                    .unwrap_or_default();
                let mut msg = format!("{op}: unknown field '{k}'");
                if let Some(alias) = crate::spec::capability::lookup_alias(Some(op), k) {
                    msg.push_str(&format!("; did you mean '{}'?", alias.target));
                    heal.get_or_insert_with(|| format_alias_heal(alias, op));
                } else {
                    msg.push_str(&crate::discovery::field_hint_text(k, spec, defs, ""));
                }
                let preview: Vec<&str> = valid_keys.iter().copied().take(10).collect();
                if !preview.is_empty() {
                    msg.push_str(&format!(
                        "; valid fields: [{}]{}",
                        preview.join(", "),
                        if valid_keys.len() > 10 { ", ..." } else { "" }
                    ));
                }
                msg.push_str(&format!("; run: formframe tool describe --op {op}"));
                errs.push(msg);
            }
        }
    } else {
        let op_spec = def.expect("builtin op has def");
        let spec = &op_spec.schema;
        let mut path = vec![PathSeg::Root(op)];
        fields_spec_inner(
            j,
            spec,
            &mut path,
            op,
            allow_refs || coordinator,
            job_control,
            &mut bound,
            &mut errs,
            &mut heal,
        );
        // an op schema closed by `additionalProperties: false` had its unknown fields named by `fields_spec`
        let open = !matches!(spec.additional_properties, AddlProps::Closed);
        for (k, v) in j.obj()? {
            if job_control && k == "dry_run" {
                continue;
            }
            if open && *v != J::Null && spec.property(k.as_str()).is_none() {
                let valid_keys: Vec<&str> = spec
                    .properties
                    .iter()
                    .map(|f| f.name)
                    .filter(|&p| p != "op")
                    .collect();
                let mut msg = format!("{op}: unknown field '{k}'");
                let (hint_txt, field_heal) = cold_field_hint(k, spec, op, &path);
                msg.push_str(&hint_txt);
                if heal.is_none() && field_heal.is_some() {
                    heal = field_heal;
                }
                let preview: Vec<&str> = valid_keys.iter().copied().take(10).collect();
                if !preview.is_empty() {
                    msg.push_str(&format!(
                        "; valid fields: [{}]{}",
                        preview.join(", "),
                        if valid_keys.len() > 10 { ", ..." } else { "" }
                    ));
                }
                msg.push_str(&format!("; run: formframe tool describe --op {op}"));
                errs.push(msg);
            }
        }
    }
    refuse_heal(errs, heal)?;
    output_extension(
        op,
        found
            .as_ref()
            .and_then(|o| o.batch_product(&j["mode"]))
            .map(|p| p.1),
        j,
    )?;
    collect_input_paths(j)?;
    // the op checks read plain values; the server runs them on the values `bind::resolve` made
    if !bound {
        op_check(j)?;
    }
    Ok(())
}
/// The output path must name what the op writes; a shot never guesses a frame or a format.
fn output_extension(op: &str, product_ext: Option<&str>, j: &J) -> R<()> {
    let Ok(out) = j["output"].s() else {
        return Ok(());
    };
    if out.starts_with('@') || (op == "shot" && crate::shot::tracks_only(j)) {
        return Ok(());
    }
    let ext = Path::new(out)
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase());
    if op != "shot" {
        return match product_ext {
            Some(want) if ext.as_deref() != Some(want) => fail(&format!(
                "{op}: output '{out}' must end in .{want}; {op} writes a .{want} file"
            )),
            _ => Ok(()),
        };
    }
    if j["frame"] != J::Null && j["format"] != J::Null {
        return fail(&format!(
            "shot: \"frame\" renders one still but \"format\":{} renders video; remove \"format\" for one .png still, or remove \"frame\"",
            j["format"].dump()
        ));
    }
    match (crate::shot::output_ext(j), ext.as_deref()) {
        (Some(want), Some(got)) if want == got => Ok(()),
        (None, None) => Ok(()),
        (Some("png"), _) => fail(&format!(
            "output '{out}' must end in .png: \"frame\" renders one still; remove \"frame\" for video (.mp4, or \"format\":\"png_seq\" with a directory)"
        )),
        (Some(_), Some("png")) => fail(&format!(
            "output '{out}' is a still image but no frame was given: add \"frame\": N for one still, or use .mp4 / \"format\":\"png_seq\" for video"
        )),
        (Some(_), _) => fail(&format!(
            "output '{out}' must end in .mp4 for video: use .mp4, add \"frame\": N with a .png path for one still, or \"format\":\"png_seq\" with a directory"
        )),
        (None, Some(_)) => fail(&format!(
            "output '{out}' has a file extension but \"format\":\"png_seq\" writes a directory of rgb_NNNN.png frames: drop the extension, or use \"frame\": N with .png for one still"
        )),
    }
}
/// Particle fields that only one kind reads (src/vfx.rs); other kinds would silently ignore them.
fn particle_kind_fields(e: &J) -> R<()> {
    const ONLY: [(&[&str], &[&str]); 7] = [
        (&["smoke", "ink_puff"], &["alpha_erosion"]),
        (&["ink_puff"], &["ink_edge"]),
        (&["decal"], &["rotation_deg"]),
        (
            &["decal", "smoke", "ink_puff", "dust", "embers"],
            &["spin_deg_s"],
        ),
        (&["bolt"], &["target"]),
        (
            &["bolt"],
            &[
                "length",
                "branches",
                "sub_branches",
                "jitter",
                "flicker_hz",
                "min_px_width",
                "taper_over_life",
                "sway_amp",
                "sway_hz",
            ],
        ),
        (
            &["mesh"],
            &[
                "model",
                "scale_range",
                "spin_deg",
                "splat_scale",
                "align_velocity",
                "unlit",
            ],
        ),
    ];
    let kind = e["kind"].s().unwrap_or("");
    for (kinds, keys) in ONLY {
        if let Some(k) = keys.iter().find(|&&k| e[k] != J::Null)
            && !kinds.contains(&kind)
        {
            return fail(&format!(
                "vfx particle kind '{kind}' ignores '{k}' (read only by kind {}); remove it",
                kinds.join(" or ")
            ));
        }
    }
    Ok(())
}
pub(crate) fn shot_rules(j: &J) -> R<()> {
    crate::shot::direct::check(j)?;
    if j["encoding_profile"] != J::Null
        && (crate::shot::tracks_only(j) || crate::shot::output_ext(j) != Some("mp4"))
    {
        return fail("encoding_profile requires MP4 output");
    }
    if j["facts_out"] != J::Null
        && (crate::shot::tracks_only(j)
            || j["passes"].items().is_ok_and(|p| !p.contains(&st("rgb"))))
    {
        return fail("facts_out requires a rendered RGB pass");
    }
    let reg = crate::ext::current();
    if let Some(r) = reg.as_ref() {
        for s in r.scene_hooks() {
            if j[s.shot_field()] != J::Null {
                s.validate(j)?;
            }
        }
        for p in r.physics_hooks() {
            if p.shot_field().is_none_or(|f| j[f] != J::Null) {
                p.validate(j)?;
            }
        }
        for p in r.render_hooks() {
            if j[p.shot_field()] != J::Null {
                p.validate(j)?;
            }
        }
    }
    if crate::batch::dependencies(&j["hitstops"]).is_empty() {
        crate::vfx::Clock::new(&j["hitstops"])?;
    }
    for tr in j["vfx_trails"].list()? {
        if tr["bone"] == J::Null && (tr["from_bone"] == J::Null || tr["to_bone"] == J::Null) {
            return fail("trail needs bone or both from_bone and to_bone");
        }
    }
    for e in j["vfx_particles"].list()? {
        particle_kind_fields(e)?;
        for sub in e["sub_emitters"].list()? {
            let child = &sub["emitter"];
            if [
                "pos",
                "attach",
                "trigger",
                "t0",
                "t1",
                "sub_emitters",
                "collide_aabb",
            ]
            .iter()
            .any(|&k| child[k] != J::Null)
            {
                return fail(
                    "sub_emitter emitter spawns at the event: pos, attach, trigger, t0, t1, collide_aabb and nested sub_emitters are not allowed",
                );
            }
            if [
                "texture",
                "model",
                "erosion_map",
                "back_texture",
                "custom_shader",
            ]
            .iter()
            .any(|&k| child[k] != J::Null)
                || child["kind"].s().ok() == Some("mesh")
            {
                return fail(
                    "sub_emitter emitter cannot use texture, model, mesh, erosion_map, back_texture or custom_shader",
                );
            }
            particle_kind_fields(child)?;
        }
        let aabb = &e["collide_aabb"];
        if aabb != &J::Null {
            let (lo, hi) = (aabb["min"].numbers::<3>()?, aabb["max"].numbers::<3>()?);
            if lo.iter().zip(&hi).any(|(l, h)| l > h) {
                return fail("collide_aabb min must not exceed max");
            }
        }
    }
    if ["vfx_particles", "impact_frames"]
        .iter()
        .all(|&k| crate::batch::dependencies(&j[k]).is_empty())
    {
        crate::vfx::check(j)?;
    }
    crate::vfx_presets::check(j)?;
    // coverage's request errors fail before work and in dry runs (the shot parses it again)
    if j["coverage"] != J::Null {
        let labels: Vec<String> = std::iter::once(j)
            .filter(|j| j["model"] != J::Null || j["mesh_sequence"] != J::Null)
            .chain(j["actors"].list()?)
            .enumerate()
            .map(|(i, a)| a["label"].s().map_or_else(|_| i.to_string(), str::to_owned))
            .collect();
        crate::coverage::Coverage::parse(j, &labels, crate::tracks::rate(&j["fps"], 30.)?)?;
    }
    for item in j["vfx_trails"]
        .list()?
        .iter()
        .chain(j["ribbon_trails"].list()?)
        .chain(j["vfx_particles"].list()?)
        .chain(j["ghost_trail"].list()?)
        .chain(j["impact_frames"].list()?)
    {
        if item["trigger"] != J::Null && crate::batch::dependencies(&item["trigger"]).is_empty() {
            let trig = &item["trigger"];
            match trig["kind"].s()? {
                "on_contact" | "on_hitstop" => {}
                "on_impact" => {
                    if matches!(j["direct"]["physics"], J::Null | J::Bool(false)) {
                        return fail("on_impact requires direct.physics");
                    }
                }
                "at_frames" if trig["frames"] == J::Null => {
                    return fail(
                        "trigger kind at_frames needs frames, the output frames it fires on",
                    );
                }
                "at_frames" => {}
                "bone_speed_above" => {
                    let th = trig["threshold"].f()?;
                    if !th.is_finite() || th <= 0.0 {
                        return fail("bone_speed_above threshold must be positive");
                    }
                }
                other => return fail(&format!("unknown VFX trigger kind '{other}'")),
            }
        }
    }
    if ["point_lights", "spot_lights", "light_keys"]
        .iter()
        .any(|&k| j[k] != J::Null)
        && ["point_lights", "spot_lights", "light_keys"]
            .iter()
            .all(|&k| crate::batch::dependencies(&j[k]).is_empty())
    {
        crate::render_types::LocalLights::parse(j)?;
    }
    if j["material_overrides"] != J::Null
        && crate::batch::dependencies(&j["material_overrides"]).is_empty()
    {
        crate::material::Materials::validate_overrides(j)?;
    }
    if j["vfx_combustion"] != J::Null && crate::batch::dependencies(&j["vfx_combustion"]).is_empty()
    {
        crate::film::combustion::Combustion::parse(&j["vfx_combustion"])?;
    }
    // A scene hook may add actors. The shot resolves attachments again after synthesis.
    let scene_synthesizes = reg
        .as_ref()
        .is_some_and(|r| r.scene_hooks().iter().any(|s| j[s.shot_field()] != J::Null));
    if j["vfx_fluid_2d"] != J::Null && crate::batch::dependencies(&j["vfx_fluid_2d"]).is_empty() {
        let count = usize::from(j["model"] != J::Null || j["mesh_sequence"] != J::Null)
            + j["actors"].list()?.len();
        crate::fluid2d::FluidSystem::parse(j, &|actor, _| {
            if !scene_synthesizes && actor >= count {
                return fail(&format!(
                    "attachment actor {actor} out of range ({count} actors)"
                ));
            }
            Ok(None)
        })?;
    }
    if [
        "material_keys",
        "proximity_triggers",
        "actors",
        "ik_targets",
        "look_at",
    ]
    .iter()
    .all(|&k| crate::batch::dependencies(&j[k]).is_empty())
    {
        crate::shot_world::validate(j)?;
    }
    if crate::shot::tracks_only(j) {
        if crate::shot::track_output(j).is_none() && j["framing_qa"] != J::Bool(true) {
            return fail(&format!(
                "empty passes render nothing: set one of {} or framing_qa: true",
                crate::shot::TRACK_OUTPUTS.join(", ")
            ));
        }
    } else if j["output"] == J::Null {
        return fail("shot requires output");
    }
    model_or_actors(j, scene_synthesizes)
}
pub(crate) fn model_or_actors(j: &J, scene_synthesizes: bool) -> R<()> {
    // An explicit camera frames a standalone effect and its matching clean plate.
    let shot = j["op"].s().ok() == Some("shot");
    let plate = shot
        && j["camera"]["pos"] != J::Null
        && j["camera"]["target"] != J::Null
        && !crate::shot::tracks_only(j)
        && j["framing_qa"] != J::Bool(true);
    if j["model"] == J::Null
        && (!shot || j["mesh_sequence"] == J::Null)
        && j["actors"].list()?.is_empty()
        && j["ui"] == J::Null
        && !scene_synthesizes
        && !plate
    {
        return fail(
            "shot/framing-qa needs a model or actors (standalone shot: set mesh_sequence, camera.pos and camera.target, or ui)",
        );
    }
    Ok(())
}
pub(crate) fn pyramid_rules(j: &J) -> R<()> {
    if j["pyramid"].items().is_ok() {
        crate::silhouette::pyramid(j)?;
    }
    Ok(())
}
pub(crate) fn job_wait_rules(j: &J) -> R<()> {
    if j["job_id"] != J::Null && j["job_ids"] != J::Null {
        return fail("supply job_id or job_ids");
    }
    Ok(())
}
pub(crate) fn undo_rules(j: &J) -> R<()> {
    if j["output"] == J::Null && matches!(j["in_place"], J::Null | J::Bool(false)) {
        return fail("undo: specify 'output' or 'in_place': true");
    }
    // In-place rollback replaces the destination and consumes the model's checkpoint.
    if j["in_place"] == J::Bool(true)
        && let Ok(out) = j["output"].s()
        && crate::pal::paths::canonical_key(Path::new(out))?
            != crate::pal::paths::canonical_key(Path::new(j["model"].s()?))?
    {
        return fail("undo: remove in_place when writing to a different output");
    }
    Ok(())
}
pub(crate) fn clip_edit_rules(j: &J) -> R<()> {
    if !matches_required_choice_spec(j, crate::spec::motion::OP_CLIP_EDIT_SCHEMA.any_of) {
        return fail("clip-edit requires source_clip, keyposes, solve_6dof, or locomotion");
    }
    if crate::batch::dependencies(&j["ik_targets"]).is_empty() {
        for g in j["ik_targets"].list()? {
            crate::shot_world::validate_ik(g, false)?;
        }
    }
    Ok(())
}
pub(crate) fn shot_async_rules(j: &J) -> R<()> {
    if j["probe_json"] != J::Null
        && j["passes"]
            .items()
            .is_ok_and(|p| !p.iter().any(|n| n.s().ok() == Some("rgb")))
    {
        return fail("probe_json requires the rgb pass");
    }
    let mut paths = BTreeSet::new();
    for path in crate::shot::TRACK_OUTPUTS
        .into_iter()
        .chain((!crate::shot::tracks_only(j)).then_some("output"))
        .filter_map(|k| j[k].s().ok())
        .chain(crate::shot::sidecars(j))
        .filter(|p| !p.starts_with('@'))
    {
        let key = crate::pal::paths::text_key(path);
        if !paths.insert(key) {
            return fail(&format!("shot: duplicate output path: {path}"));
        }
    }
    let video = crate::shot::output_ext(j) == Some("mp4");
    if !crate::shot::tracks_only(j) {
        if video && j["background"].s().ok() == Some("transparent") {
            return fail("transparent background requires PNG output");
        }
        if !video && j["audio"] != J::Null {
            return fail("audio requires MP4");
        }
        // Dry runs skip Renderer::select. Only reject features known before loading the scene.
        if j["dry_run"] == J::Bool(true)
            && j["renderer"]
                .s()
                .unwrap_or(crate::system::default_renderer())
                == "cpu"
        {
            use crate::backend_caps::{GpuRequirement, validate_cpu_features};
            use crate::film::PlanarReflection;
            let req = GpuRequirement {
                has_glow: GpuRequirement::point_glow(j)?,
                has_planar_reflection: PlanarReflection::parse(&j["planar_reflection"])?.is_some(),
                has_hdri: crate::film::configured(&j["hdri"]).is_some(),
                has_combustion: j["vfx_combustion"] != J::Null,
                has_screen_shaders: !j["screen_shaders"].list()?.is_empty(),
                ..GpuRequirement::default()
            };
            validate_cpu_features(false, req, &mut None)?;
        }
    }
    if ["size", "width", "height"]
        .iter()
        .all(|k| j[*k].s().is_err())
    {
        let (w, h) = crate::shot::dimensions(j)?;
        if video && !crate::shot::tracks_only(j) {
            mp4_even(w, h)?;
        }
    }
    // here, not in `shot_rules`, so the estimate meets the budget of the process that runs it; a
    // batch `@step` value is checked when the step runs
    if j["frame"] == J::Null
        && let Ok(end) = j["end_frame"].u()
        && let Ok(start) = j["start_frame"].opt_u(0)
    {
        frame_span("shot", start, end)?;
    }
    Ok(())
}
/// 10 min at 60 fps: a cost cap some clip, retime, reference and video readers still apply to
/// their own frame counts. `frame_span` accepts every span up to it, as before, and estimates
/// memory for a longer one.
pub const MAX_FRAMES: usize = 36_000;
/// `what` renders frames `start..=end` (a single `frame` N is N..=N). Over `MAX_FRAMES` frames,
/// the state a shot or framing-qa pass holds per frame must fit the working-memory budget: the
/// camera view, the first-person view and the framing sample of every frame in the span
/// (shot/views.rs `Views`), and one simulation time per frame from 0 (shot/world.rs `sim_times`).
pub(crate) fn frame_span(what: &str, start: usize, end: usize) -> R<()> {
    if end < start {
        return fail(&format!(
            "{what}: end_frame {end} is before start_frame {start}"
        ));
    }
    if end - start > MAX_FRAMES {
        use crate::{framing::FrameCameraSample, render_types::View};
        use std::mem::size_of;
        let per_frame =
            size_of::<View>() + size_of::<Option<View>>() + size_of::<FrameCameraSample>();
        let need = (end - start + 1) as f64 * per_frame as f64 + (end as f64 + 2.) * 8.;
        let held = format!("frames {start}..={end} at {per_frame} B each");
        fits_memory(
            &format!("{what}.end_frame"),
            &held,
            need,
            "split the span and join the parts with op edit",
        )?;
    }
    Ok(())
}
/// H.264 needs even frame sizes; names the odd side and the two nearest even values.
pub(crate) fn mp4_even(w: usize, h: usize) -> R<()> {
    for (side, v) in [("width", w), ("height", h)] {
        if v % 2 != 0 {
            let fix = if v > 1 {
                format!("{} or {}", v - 1, v + 1)
            } else {
                "2".into()
            };
            return fail(&format!(
                "MP4 needs even dimensions: {side} {v} is odd; use {fix}"
            ));
        }
    }
    Ok(())
}
pub(crate) fn size_async_rules(j: &J) -> R<()> {
    if j["size"].s().is_err() {
        render_size(j)?;
    }
    Ok(())
}
/// `need` bytes held at once fit the working-memory budget (`--mem-mb`); a refusal prints both.
pub(crate) fn fits_memory(field: &str, held: &str, need: f64, fix: &str) -> R<()> {
    let budget = crate::system::mem_budget_bytes() as f64;
    if need > budget {
        let mb = |b: f64| b / (1 << 20) as f64;
        return fail(&format!(
            "{field}: {held} keeps {:.0} MB, over the {:.0} MB working-memory budget; {fix} or raise --mem-mb",
            mb(need),
            mb(budget)
        ));
    }
    Ok(())
}
/// Decode side of a texture (the loader divides by it, so 0 is refused). One decoded RGBA texture
/// at that side is 4 B/px.
pub fn texture_limit(limit: usize) -> R<()> {
    if limit == 0 {
        return fail("texture_max: got 0, expected >= 1 px");
    }
    let held = format!("one {limit} x {limit} RGBA texture at 4 B/px");
    fits_memory(
        "texture_max",
        &held,
        (limit as f64).powi(2) * 4.,
        "lower texture_max",
    )
}
/// Tile side of start/sheet/compare/trails (default 512; the schema holds the 32 px floor). One
/// size x size tile keeps 12 B/px of render buffers (render.rs `workspace`, without the model's
/// share).
pub fn render_size(j: &J) -> R<usize> {
    let s = j["size"].opt_u(512)?;
    let held = format!("a {s} x {s} tile at 12 B/px");
    fits_memory(
        &format!("{}.size", j["op"].s()?),
        &held,
        (s as f64).powi(2) * 12.,
        "lower size",
    )?;
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_fields_use_the_render_contract() {
        assert!(preset_field("look_preset", "exposure", &J::Num(1.25)).is_ok());
        assert!(preset_field("look_preset", "tonemap_mode", &st("typo")).is_err());
        assert!(preset_field("material_preset", "roughness", &J::Num(0.4)).is_ok());
        assert!(preset_field("material_preset", "roughness", &J::Num(-1.0)).is_err());
        assert!(preset_field("material_preset", "unknown", &J::Bool(true)).is_err());
    }

    #[test]
    fn resolved_inputs_keep_camera_roles_and_nested_file_order() -> R<()> {
        let dir = std::env::current_dir()?;
        let check = |src: &[u8], names: &[&str]| -> R<()> {
            let mut job = parse(src)?;
            crate::ops::resolve(&mut job, &dir)?;
            let paths = collect_input_paths(&job)?;
            assert_eq!(paths.len(), names.len(), "{paths:?}");
            for ((_, path), name) in paths.iter().zip(names) {
                assert_eq!(Path::new(path), dir.join(name));
            }
            Ok(())
        };
        check(
            br#"{"op":"start","model":"a.glb","cameras":"c.json","output":"o.png"}"#,
            &["a.glb"],
        )?;
        check(
            br#"{"op":"calibrate-camera","model":"a.glb","video":"v.mp4","cameras":"c.json","output":"o.json"}"#,
            &["a.glb", "c.json", "v.mp4"],
        )?;
        check(
            br#"{"op":"compare","model":"a.glb","output":"o.mp4","clips":[
                {"clip":"Walk","overlay":{"video":"v.mp4","panel":"front","cameras":"c.json"}}]}"#,
            &["a.glb", "v.mp4", "c.json"],
        )?;
        check(
            br#"{"op":"shot","frame":0,"output":"o.png",
                "actors":[{"model":"a.glb","beats":[{"model":"b.glb","clip":"Walk","t0":0,"t1":1}]}],
                "ui":{"speech":{"words_file":"w.json"},"subtitles":{"file":"s.srt","srt_out":"out.srt"},
                    "defs":{"d":{"layers":[{"svg":"d.svg"}]}},
                    "layers":[{"use":"d"},{"group":{"layers":[{"mockup":{"layers":[{"image":{"file":"i.png"}}]}}]}}]},
                "material_overrides":[{"match":"*","custom_shader":{"glsl":"m.glsl","textures":{"u_tex1":"z.png","u_tex0":"a.png"}}}],
                "screen_shaders":[{"preset":"fold","t0":0,"t1":1,"to":[0,0,0]},{"glsl":"s.glsl","t0":1,"textures":["t.png"]}]}"#,
            &[
                "s.srt", "i.png", "d.svg", "w.json", "b.glb", "a.glb", "m.glsl", "a.png", "z.png",
                "s.glsl", "t.png",
            ],
        )
    }

    #[test]
    fn input_path_fields_refuse_inline_source() {
        let shot = |extra: &str| {
            parse(
                format!(
                    r#"{{"op":"shot","model":"actor.glb","output":"frame.png","frame":0{extra}}}"#
                )
                .as_bytes(),
            )
            .unwrap()
        };
        request(&shot("")).unwrap();
        for path in ["avoid collision.glb", "D:/avoid collision/vec4 test.glb"] {
            let mut job = shot("");
            job["model"] = st(path);
            request(&job).unwrap();
        }
        request(&shot(r#","background":{"image":"D:/maps/sky.png"}"#)).unwrap();
        for extra in [
            r#","material_overrides":[{"match":"*","custom_shader":{"glsl":"vec4 shade_custom() { return vec4(1.0); }"}}]"#,
            r#","material_overrides":[{"match":"*","custom_shader":{"glsl":"D:/job/uniform float k;\nvoid main(){}"}}]"#,
            r#","background":{"image":"<svg width='4'></svg>"}"#,
            r#","audio":"D:/job/{\"frames\":[1,2]}""#,
        ] {
            let e = request(&shot(extra)).unwrap_err().to_string();
            assert!(
                e.contains("expects a file path, got inline source"),
                "{extra}: {e}"
            );
        }
    }

    #[test]
    fn texture_limit_needs_one_px_and_fits_the_memory_budget() {
        assert!(texture_limit(1).is_ok());
        // 256 MiB, under the smallest budget (280 000 000 B)
        assert!(texture_limit(8192).is_ok());
        assert!(texture_limit(0).is_err());
        let e = texture_limit(1 << 20).unwrap_err().to_string();
        assert!(e.contains("texture_max") && e.contains("4194304 MB"), "{e}");
    }

    #[test]
    fn shot_rejects_invalid_nested_render_settings() {
        let base =
            parse(br#"{"op":"shot","model":"actor.glb","output":"frame.png","frame":0}"#).unwrap();
        for (name, value) in [
            ("tonemap_mode", r#""unknown""#),
            ("color_balance", r#"{"gamma":[1,0,1]}"#),
            ("vignette", r#"{"strength":0.5,"raduis":1}"#),
            ("grain", r#"{"size":0}"#),
            ("contact_shadows", "1"),
            ("point_lights", r#"[{"dir":[1,0,0]}]"#),
            ("point_lights", r#"[{"id":"led"},{"id":"led"}]"#),
            ("spot_lights", r#"[{"dir":[0,0,0]}]"#),
            ("spot_lights", r#"[{"outer_deg":15,"inner_deg":20}]"#),
            (
                "material_overrides",
                r#"[{"match":"","shader":"wood_plank"}]"#,
            ),
            (
                "material_overrides",
                r#"[{"match":"wall","roughness":1.1}]"#,
            ),
            (
                "light_keys",
                r#"[{"frame":0,"spot_lights":[{"id":"unknown"}]}]"#,
            ),
        ] {
            let mut job = base.clone();
            job[name] = parse(value.as_bytes()).unwrap();
            assert!(request(&job).is_err(), "{name} accepted {value}");
        }
    }

    #[test]
    fn non_batch_rejects_at_refs_and_validates_additional_properties() {
        let bad_frame =
            parse(br#"{"op":"shot","model":"actor.glb","output":"f.png","frame":"@invalid"}"#)
                .unwrap();
        assert!(request(&bad_frame).is_err());
        let bad_tone = parse(
            br#"{"op":"shot","model":"actor.glb","output":"f.png","frame":0,"tonemap_mode":"@bogus"}"#,
        )
        .unwrap();
        assert!(request(&bad_tone).is_err());

        let tmpl = parse(
            br#"{"op":"shot","model":"@prev.product","output":"@planned","frame":"@prev.frame"}"#,
        )
        .unwrap();
        assert!(request_template(&tmpl).is_ok());

        let rest_clip = parse(
            br#"{"op":"shot","model":"actor.glb","clip":"@rest","frame":0,"output":"f.png"}"#,
        )
        .unwrap();
        assert!(request(&rest_clip).is_ok());

        let bad_bw = parse(
            br#"{"op":"score","model":"actor.glb","video":"v.mp4","bone_weights":{"hips":"nan"}}"#,
        )
        .unwrap();
        assert!(request(&bad_bw).is_err());
    }

    fn shot(extra: &str) -> J {
        parse(format!(r#"{{"op":"shot","model":"actor.glb"{extra}}}"#).as_bytes()).unwrap()
    }

    #[test]
    fn signed_trigger_offsets_still_require_whole_frames() {
        let with_offset = |frames: f64| {
            shot(&format!(
                r#","output":"s.mp4","impact_frames":[{{"kind":"impact_flash","mode":"invert","trigger":{{"kind":"on_hitstop","offset_frames":{frames}}},"duration_frames":1}}]"#,
            ))
        };
        request(&with_offset(-1.)).unwrap();
        let error = request(&with_offset(-0.5)).unwrap_err().to_string();
        assert!(error.contains("offset_frames"), "{error}");
        assert!(request(&shot(r#","output":"f.png","frame":-1"#)).is_err());
    }

    #[test]
    fn shot_output_extension_must_match_frame_and_format() {
        for (extra, needle) in [
            (r#","output":"s1.png""#, r#"add "frame": N"#),
            (r#","output":"s1.mp4","frame":3"#, "must end in .png"),
            (r#","output":"s1.glb""#, "must end in .mp4"),
            (
                r#","output":"seq.png","format":"png_seq""#,
                "drop the extension",
            ),
            (
                r#","output":"s1.png","frame":0,"format":"png_seq""#,
                "remove \"format\"",
            ),
            (
                r#","output":"s1.mp4","frame":0,"format":"mp4""#,
                "remove \"format\"",
            ),
        ] {
            let err = request(&shot(extra)).unwrap_err().to_string();
            assert!(err.contains(needle), "{extra}: {err}");
        }
        for extra in [
            r#","output":"s1.png","frame":0"#,
            r#","output":"S1.PNG","frame":0"#,
            r#","output":"clip.mp4""#,
            r#","output":"clip.mp4","format":"mp4""#,
            r#","output":"seq","format":"png_seq""#,
            r#","passes":[],"camera_out":"cam.json","output":"ignored.png""#,
        ] {
            assert!(request(&shot(extra)).is_ok(), "{extra}");
        }
    }

    #[test]
    fn empty_passes_run_with_any_report_file() {
        for field in [
            "state_out",
            "events_out",
            "trajectory_out",
            "camera_out",
            "light_track_out",
        ] {
            let extra = format!(r#","passes":[],"{field}":"report.json""#);
            assert!(request(&shot(&extra)).is_ok(), "{field}");
        }
        let err = request(&shot(r#","passes":[]"#)).unwrap_err().to_string();
        assert!(
            err.contains("state_out") && err.contains("framing_qa"),
            "{err}"
        );
    }

    #[test]
    fn op_output_extension_must_match_the_file_it_writes() {
        for (op, want) in [
            ("edit", ".mp4"),
            ("reference", ".png"),
            ("overlay", ".png"),
            ("sheet", ".png"),
            ("motion-sheet", ".png"),
            ("compare", ".mp4"),
            ("trails", ".png"),
            ("clip-edit", ".glb"),
            ("calibrate-camera", ".json"),
        ] {
            let mut job = crate::discovery::template(Some(op), true).unwrap();
            assert!(job["output"].s().unwrap().ends_with(want), "{op} template");
            job["output"] = st("out.gif");
            let err = request_template(&job).unwrap_err().to_string();
            assert!(err.contains(&format!("must end in {want}")), "{op}: {err}");
        }
    }

    #[test]
    fn nested_objects_reject_unknown_fields() {
        let clip_edit = |extra: &str| {
            let mut j = crate::discovery::template(Some("clip-edit"), true).unwrap();
            for (k, v) in parse(extra.as_bytes()).unwrap().obj().unwrap() {
                j[k.as_str()] = v.clone();
            }
            request_template(&j)
        };
        for (extra, needle) in [
            (
                r#"{"bake_physics":{"cloth_sway":{"material":"m","SkirtWindDrg":3}}}"#,
                "'SkirtWindDrag'",
            ),
            (
                r#"{"layer":{"clip":"Idle","bones":["chest"],"weigth":0.3}}"#,
                "'weight'",
            ),
            (
                r#"{"deltas":[{"bone":"a","from_frame":0,"to_frame":3,"ease_in":5}]}"#,
                "'ease_in_f'",
            ),
        ] {
            let err = clip_edit(extra).unwrap_err().to_string();
            assert!(err.contains(needle), "{extra}: {err}");
        }
        // the physics reader takes both spellings of every spring_chains key, in shot and clip-edit
        assert!(
            clip_edit(r#"{"bake_physics":{"spring_chains":[{"bones":["a"],"Hz":3}]}}"#).is_ok()
        );
        assert!(
            clip_edit(r#"{"bake_physics":{"spring_chains":[{"Bones":["a"],"hz":9}]}}"#).is_ok()
        );
        let spring = r#","output":"s.png","frame":0,"spring_chains":[{"bones":["a"]}]"#;
        assert!(request(&shot(spring)).is_ok());
    }

    #[test]
    fn layer_choices_still_check_nested_values_and_collect_sibling_errors() {
        let layers =
            r#"{"shape":{"rect":{"w":0.2,"h":0.1}}},{"shape":{"ellipse":{"w":0.3,"h":0.1}}}"#;
        let job = |items: &str| {
            shot(&format!(
                r#","output":"a.png","frame":0,"ui":{{"layers":[{items}]}}"#
            ))
        };
        request(&job(layers)).unwrap();
        let bad = r#"{"shape":{"rect":{"w":false,"h":0.1}}},{"shape":{}},{"shape":null}"#;
        let error = request(&job(bad)).unwrap_err().to_string();
        for path in ["layers[0].shape.rect.w", "layers[1].shape", "layers[2]"] {
            assert!(error.contains(path), "{error}");
        }
    }

    #[test]
    fn one_of_object_shape_names_the_unknown_key() {
        let score = |config: &str| {
            let job = format!(r#"{{"op":"score","model":"a.glb","clip":"c","config":{config}}}"#);
            request(&parse(job.as_bytes()).unwrap())
        };
        let err = score(r#"{"allow_fal":true}"#).unwrap_err().to_string();
        assert!(
            err.contains("unknown field 'allow_fal'") && err.contains("'allow_fall'"),
            "{err}"
        );
        // keys the score and retarget readers take from config
        assert!(score(r#"{"humanoid_rig":{"pelvis":"Hips"},"chains":[{"bones":["a"]}]}"#).is_ok());
        assert!(score(r#""qa.json""#).is_ok());
    }

    #[test]
    fn one_of_errors_name_the_path_and_the_allowed_shape() {
        let err = |extra: &str| {
            request(&shot(&format!(r#","output":"a.png","frame":0,{extra}"#)))
                .unwrap_err()
                .to_string()
        };
        // boolean | $ref to a number-or-object oneOf: the object's own range error
        for flag in [false, true] {
            request(&shot(&format!(
                r#","output":"a.png","frame":0,"vignette":{flag}"#
            )))
            .unwrap();
        }
        let e = err(r#""vignette":{"strength":9}"#);
        assert!(
            e.contains("shot.vignette.strength") && e.contains("<= 1"),
            "{e}"
        );
        let e = err(r#""vignette":"x""#);
        assert!(
            e.contains("shot.vignette: expected boolean or number or object, got string \"x\""),
            "{e}"
        );
        // two object shapes: the one declaring the keys given
        let e = err(r#""background":{"top":[1,2,3],"bottom":[1,2,3],"bogus":1}"#);
        assert!(e.contains("shot.background: unknown field 'bogus'"), "{e}");
        let e = err(r#""volumetric_scale":"fast""#);
        assert!(
            e.contains("shot.volumetric_scale") && e.contains(r#""auto""#),
            "{e}"
        );
        let e = err(r#""follow_actor":{"actor":0,"fov_deg":179}"#);
        assert!(
            e.contains("shot.follow_actor.fov_deg") && e.contains("< 179"),
            "{e}"
        );
    }

    #[test]
    fn frame_span_estimates_memory_past_the_old_cap_and_names_a_reversed_range() {
        let span = |start: usize, end: usize| {
            pre_run(&shot(&format!(
                r#","output":"a.mp4","start_frame":{start},"end_frame":{end}"#
            )))
        };
        assert!(span(0, MAX_FRAMES).is_ok());
        assert!(span(0, MAX_FRAMES + 1).is_ok());
        let e = span(0, 1 << 30).unwrap_err().to_string();
        assert!(
            e.contains("shot.end_frame")
                && e.contains("MB working-memory budget")
                && e.contains("--mem-mb"),
            "{e}"
        );
        let e = span(5, 4).unwrap_err().to_string();
        assert!(e.contains("end_frame 4 is before start_frame 5"), "{e}");
    }

    #[test]
    fn frame_span_waits_for_a_referenced_start_frame() {
        let j = shot(r#","output":"a.mp4","start_frame":"@clip.result.frame","end_frame":40000"#);
        request_inner(&j, true).unwrap();
        pre_run(&j).unwrap();
    }

    #[test]
    fn unknown_fields_point_at_the_field_meant() {
        let e = request(&shot(
            r#","output":"a.png","frame":0,"radial_blur":{"strength":0.2}"#,
        ))
        .unwrap_err()
        .to_string();
        assert!(e.contains("did you mean 'lens.radial_blur'?"), "{e}");
        let edit = r#"{"op":"edit","clips":[{"video":"a.mp4"}],"output":"o.mp4","event_sfx":[]}"#;
        let e = request(&parse(edit.as_bytes()).unwrap())
            .unwrap_err()
            .to_string();
        assert!(e.contains("did you mean 'event_audio'?"), "{e}");
    }

    #[test]
    fn nested_hints_point_to_resolvable_schema_paths() {
        for (extra, field) in [
            (r#""lens":{"motion_blru":true}"#, "lens.motion_blur"),
            (
                r#""actors":[{"model":"a.glb","cloth_sway":{"material":"m","SkirtWindDrga":1}}]"#,
                "actors.cloth_sway.SkirtWindDrag",
            ),
            (
                r#""actors":[{"model":"a.glb","cloth_sway":{"material":"m","SkirtHz":1}}]"#,
                "actors.cloth_sway",
            ),
            (
                r#""ui":{"subtitles":{"speakers":{"a.b":{"lable":"T"}}}}"#,
                "ui.subtitles.speakers.*.label",
            ),
        ] {
            let err =
                request(&shot(&format!(r#","output":"a.png","frame":0,{extra}"#))).unwrap_err();
            let hint = &err.downcast_ref::<crate::HintError>().unwrap().hint;
            assert!(hint.contains(&format!("--fields {field} --json")), "{hint}");
            crate::discovery::describe_op_brief("shot", Some(&[field.into()]), false).unwrap();
        }
    }

    #[test]
    fn dry_run_checks_job_ids_undo_destination_and_clip_source() {
        for (job, expected) in [
            (
                r#"{"op":"job-wait","job_id":"a","job_ids":["b"]}"#,
                "job_id or job_ids",
            ),
            (r#"{"op":"undo","model":"a.glb"}"#, "in_place"),
            (
                r#"{"op":"undo","model":"a.glb","in_place":false}"#,
                "in_place",
            ),
            (
                r#"{"op":"undo","model":"a.glb","in_place":true,"output":"b.glb"}"#,
                "different output",
            ),
            (
                r#"{"op":"clip-edit","model":"a.glb","clip":"Walk","output":"b.glb"}"#,
                "source_clip",
            ),
        ] {
            let mut job = parse(job.as_bytes()).unwrap();
            for dry in [true, false] {
                job["dry_run"] = J::Bool(dry);
                let err = request(&job).unwrap_err().to_string();
                assert!(err.contains(expected), "{err}");
            }
        }
        for job in [
            r#"{"op":"job-wait","job_ids":["a","b"]}"#,
            r#"{"op":"undo","model":"a.glb","in_place":true}"#,
            r#"{"op":"undo","model":"a.glb","in_place":true,"output":"./a.glb"}"#,
            r#"{"op":"clip-edit","model":"a.glb","clip":"Walk","source_clip":"@rest","output":"b.glb"}"#,
        ] {
            request(&parse(job.as_bytes()).unwrap()).unwrap();
        }
    }

    #[test]
    fn rest_pose_is_an_input_not_an_exported_clip_name() {
        for op in ["clip-edit", "retarget", "align", "silhouette-fit"] {
            let mut job = crate::discovery::template(Some(op), true).unwrap();
            job["clip"] = st("@rest");
            let err = request(&job).unwrap_err().to_string();
            assert!(
                err.contains("@rest") && err.contains("output clip"),
                "{op}: {err}"
            );
        }
        let mut root = crate::discovery::template(Some("root-motion"), true).unwrap();
        root["clip"] = st("@rest");
        root["mode"] = st("extract");
        request(&root).unwrap();
        root["mode"] = st("keep");
        root["output"] = st("out.glb");
        assert!(request(&root).unwrap_err().to_string().contains("@rest"));
        request(&shot(r#","clip":"@rest","frame":0,"output":"a.png""#)).unwrap();
    }

    #[test]
    fn particle_fields_of_other_kinds_are_rejected() {
        let particle = |p: &str| {
            request(&shot(&format!(
                r#","output":"s.png","frame":0,"vfx_particles":[{{"pos":[0,1,0],{p}}}]"#
            )))
        };
        for p in [
            r#""kind":"sparks","spin_deg":10"#,
            r#""kind":"sparks","alpha_erosion":0.4"#,
            r#""kind":"dust","sub_emitters":[{"on":"expire","emitter":{"kind":"embers","ink_edge":0.5}}]"#,
        ] {
            let err = particle(p).unwrap_err().to_string();
            assert!(err.contains("ignores"), "{p}: {err}");
        }
        assert!(particle(r#""kind":"smoke","alpha_erosion":0.4"#).is_ok());
        assert!(particle(r#""kind":"ring","normal":[0,1,0],"texture":"t.png""#).is_ok());
        // the baseline renders both; the engine reports what it ignores
        assert!(particle(r#""kind":"sparks","normal":[0,1,0]"#).is_ok());
        assert!(particle(r#""kind":"mesh","model":"rock.glb","texture":"t.png""#).is_ok());
        assert!(particle(r#""kind":"mesh","model":"rock.glb","floor_mode":"bounce""#).is_ok());
    }

    #[test]
    fn validation_suggests_typos_and_op_commands() {
        let bad_field =
            parse(br#"{"op":"mesh-polish","model":"a.glb","output":"b.glb","bevel_raduis":0.01}"#)
                .unwrap();
        let err = request(&bad_field).unwrap_err().to_string();
        assert!(err.contains("bevel_radius"), "got: {err}");
        assert!(err.contains("tool describe --op mesh-polish"), "got: {err}");

        let bad_op = parse(br#"{"op":"mesh-polsh","model":"a.glb"}"#).unwrap();
        let err2 = request(&bad_op).unwrap_err().to_string();
        assert!(err2.contains("mesh-polish"), "got: {err2}");
        assert!(err2.contains("tool index"), "got: {err2}");
    }

    fn assert_spec_matches_dyn(v: &J, op: &str, allow_refs: bool, ctx: &str) {
        let raw_schema = crate::discovery::schema();
        let defs = &raw_schema["$defs"];
        let dyn_spec = &defs[format!("op_{op}").as_str()];
        let spec = &crate::spec::find_op(op).unwrap().schema;

        let mut dyn_errs = Vec::new();
        let mut dyn_bound = false;
        fields_dyn(
            v,
            dyn_spec,
            defs,
            op,
            allow_refs,
            &mut dyn_bound,
            &mut dyn_errs,
        )
        .unwrap();

        let mut spec_errs = Vec::new();
        let mut spec_bound = false;
        let mut path = vec![PathSeg::Root(op)];
        fields_spec(
            v,
            spec,
            &mut path,
            allow_refs,
            &mut spec_bound,
            &mut spec_errs,
        );

        assert_eq!(
            spec_bound, dyn_bound,
            "{ctx}: bound mismatch (spec={spec_bound}, dyn={dyn_bound})"
        );
        assert_eq!(spec_errs, dyn_errs, "{ctx}: errs mismatch");
    }

    #[test]
    fn fields_spec_matches_fields_dyn_on_templates_and_adversarial_cases() {
        for op_spec in crate::spec::OPS {
            for minimal in [true, false] {
                if let Ok(tmpl) = crate::discovery::template(Some(op_spec.name), minimal) {
                    let coordinator = matches!(op_spec.exec, crate::ops::Exec::Batch);
                    assert_spec_matches_dyn(
                        &tmpl,
                        op_spec.name,
                        true,
                        &format!("template {} minimal={minimal}", op_spec.name),
                    );
                    assert_spec_matches_dyn(
                        &tmpl,
                        op_spec.name,
                        coordinator,
                        &format!("template {} minimal={minimal} strict", op_spec.name),
                    );
                }
            }
        }

        let cases: &[(&str, bool, &str)] = &[
            // @step_id vs @rest
            (
                "shot",
                true,
                r#"{"op":"shot","model":"@prev.model","output":"@out","frame":"@f"}"#,
            ),
            (
                "shot",
                false,
                r#"{"op":"shot","model":"a.glb","output":"f.png","frame":"@bad"}"#,
            ),
            (
                "shot",
                false,
                r#"{"op":"shot","model":"a.glb","clip":"@rest","output":"f.png","frame":0}"#,
            ),
            (
                "shot",
                true,
                r#"{"op":"shot","model":"a.glb","clip":"@rest","output":"f.png","frame":0}"#,
            ),
            // oneOf type mismatch, best-matching object shape, tie
            (
                "shot",
                false,
                r#"{"op":"shot","model":"a.glb","output":"f.png","frame":0,"vignette":"bad"}"#,
            ),
            (
                "shot",
                false,
                r#"{"op":"shot","model":"a.glb","output":"f.png","frame":0,"vignette":{"strength":9}}"#,
            ),
            (
                "shot",
                false,
                r#"{"op":"shot","model":"a.glb","output":"f.png","frame":0,"background":{"top":[1,2,3],"bottom":[1,2,3],"bogus":1}}"#,
            ),
            (
                "shot",
                false,
                r#"{"op":"shot","model":"a.glb","output":"f.png","frame":0,"volumetric_scale":"fast"}"#,
            ),
            (
                "shot",
                false,
                r#"{"op":"shot","model":"a.glb","output":"f.png","frame":0,"follow_actor":{"actor":0,"fov_deg":179}}"#,
            ),
            // unknown fields with typo & nested-field hints
            (
                "shot",
                false,
                r#"{"op":"shot","model":"a.glb","output":"f.png","frame":0,"radial_blur":{"strength":0.2}}"#,
            ),
            (
                "mesh-polish",
                false,
                r#"{"op":"mesh-polish","model":"a.glb","output":"b.glb","bevel_raduis":0.01}"#,
            ),
            (
                "clip-edit",
                false,
                r#"{"op":"clip-edit","model":"a.glb","output":"b.glb","bake_physics":{"cloth_sway":{"material":"m","SkirtWindDrg":3}}}"#,
            ),
            // enum typo + description
            (
                "shot",
                false,
                r#"{"op":"shot","model":"a.glb","output":"f.png","frame":0,"tonemap_mode":"agxx"}"#,
            ),
            // const mismatch
            (
                "shot",
                false,
                r#"{"op":"not-shot","model":"a.glb","output":"f.png","frame":0}"#,
            ),
            // numeric bounds (min, exclusiveMin, max, exclusiveMax)
            (
                "shot",
                false,
                r#"{"op":"shot","model":"a.glb","output":"f.png","frame":-1}"#,
            ),
            (
                "shot",
                false,
                r#"{"op":"shot","model":"a.glb","output":"f.png","frame":0,"grain":{"size":0}}"#,
            ),
            (
                "shot",
                false,
                r#"{"op":"shot","model":"a.glb","output":"f.png","frame":0,"material_overrides":[{"match":"wall","roughness":1.1}]}"#,
            ),
            // minLength including multi-byte UTF-8
            (
                "shot",
                false,
                r#"{"op":"shot","model":"a.glb","output":"f.png","frame":0,"material_overrides":[{"match":"","shader":"wood_plank"}]}"#,
            ),
            (
                "shot",
                false,
                r#"{"op":"shot","model":"a.glb","output":"f.png","frame":0,"material_overrides":[{"match":"한","shader":"wood_plank"}]}"#,
            ),
            // minItems / maxItems / uniqueItems
            (
                "shot",
                false,
                r#"{"op":"shot","model":"a.glb","output":"f.png","frame":0,"color_balance":{"gamma":[1,0]}}"#,
            ),
            (
                "shot",
                false,
                r#"{"op":"shot","model":"a.glb","output":"f.png","frame":0,"color_balance":{"gamma":[1,0,1,1]}}"#,
            ),
            (
                "shot",
                false,
                r#"{"op":"shot","model":"a.glb","output":"f.png","frame":0,"passes":["rgb","rgb"]}"#,
            ),
            // required
            ("score", false, r#"{"op":"score"}"#),
            // x-time valid/invalid
            (
                "shot",
                false,
                r#"{"op":"shot","model":"a.glb","output":"f.mp4","hitstops":[{"t":"0.5s","duration_s":0.1}]}"#,
            ),
            (
                "shot",
                false,
                r#"{"op":"shot","model":"a.glb","output":"f.mp4","hitstops":[{"t":"@@bad!!","duration_s":0.1}]}"#,
            ),
            // x-pos object bind
            (
                "shot",
                false,
                r#"{"op":"shot","model":"a.glb","output":"f.png","frame":0,"point_lights":[{"pos":{"actor":0,"bone":"head"}}]}"#,
            ),
            // oneOf with x-time in a failing sibling or nested object
            (
                "shot",
                false,
                r#"{"op":"shot","model":"a.glb","output":"f.mp4","ui":{"layers":[{"t0":"0.5s","shape":{"rect":{"w":0.2,"h":0.1}}}]}}"#,
            ),
            // SHOWN overflow (> 20 unknown fields on a closed nested object)
            (
                "shot",
                false,
                r#"{"op":"shot","model":"a.glb","output":"f.png","frame":0,"vignette":{"a0":1,"a1":1,"a2":1,"a3":1,"a4":1,"a5":1,"a6":1,"a7":1,"a8":1,"a9":1,"b0":1,"b1":1,"b2":1,"b3":1,"b4":1,"b5":1,"b6":1,"b7":1,"b8":1,"b9":1,"c0":1,"c1":1,"c2":1}}"#,
            ),
            // additionalProperties schema validation
            (
                "score",
                false,
                r#"{"op":"score","model":"a.glb","video":"v.mp4","bone_weights":{"hips":"nan"}}"#,
            ),
        ];

        for &(op, allow_refs, raw) in cases {
            let v = parse(raw.as_bytes()).unwrap();
            assert_spec_matches_dyn(&v, op, allow_refs, raw);
        }

        // Direct differential parity on every examples/*.json file.
        let ex_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
        let mut ex_entries: Vec<_> = std::fs::read_dir(&ex_dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|e| e == "json"))
            .collect();
        ex_entries.sort();
        for path in ex_entries {
            let bytes = std::fs::read(&path).unwrap();
            let v = parse(&bytes).unwrap();
            let op = v["op"].s().unwrap();
            let allow_refs = matches!(
                crate::spec::find_op(op).unwrap().exec,
                crate::ops::Exec::Batch
            );
            assert_spec_matches_dyn(&v, op, allow_refs, &path.display().to_string());
        }

        // Direct file_content parity against raw schema for views2d and inline objects.
        let bad_cfg = parse(br#"{"allow_fal":true}"#).unwrap();
        let e = file_content("score", "config", &bad_cfg)
            .unwrap_err()
            .to_string();
        assert!(e.contains("score.config") && e.contains("allow_fal"), "{e}");
    }
}
