use crate::{
    R, fail,
    json::*,
    ops::{CamerasOut, HookFields, Op},
};
use std::{collections::BTreeSet, path::Path};
fn is_type(v: &J, t: &str) -> bool {
    match t {
        "string" => v.s().is_ok(),
        "integer" => v.u().is_ok(),
        "number" => v.f().is_ok(),
        "boolean" => matches!(v, J::Bool(_)),
        "array" => v.items().is_ok(),
        "object" => v.obj().is_ok(),
        _ => true,
    }
}
fn fields(v: &J, s: &J, defs: &J, name: &str, allow_refs: bool) -> R<()> {
    if let Ok(key) = s["$ref"].s() {
        return fields(
            v,
            &defs[key.rsplit('/').next().unwrap_or("")],
            defs,
            name,
            allow_refs,
        );
    }
    if allow_refs && v.s().is_ok_and(|s| s.starts_with('@') && s != "@rest") {
        return Ok(());
    }
    if let Ok(options) = s["oneOf"].items() {
        let errors: Vec<_> = options
            .iter()
            .map(|a| (a, fields(v, a, defs, name, allow_refs)))
            .collect();
        if errors.iter().all(|(_, r)| r.is_err()) {
            return one_of_error(v, errors, defs, name);
        }
    }
    if s["const"] != J::Null && *v != s["const"] {
        return fail(&format!("{name}: expected {}, got {}", s["const"].dump(), v.got()));
    }
    if !is_type(v, s["type"].s().unwrap_or("")) {
        return fail(&format!(
            "{name}: expected {}, got {}; check tool describe",
            s["type"].s()?,
            v.got()
        ));
    }
    if let Ok(n) = v.f()
        && (s["minimum"].f().is_ok_and(|m| n < m)
            || s["exclusiveMinimum"].f().is_ok_and(|m| n <= m)
            || s["maximum"].f().is_ok_and(|m| n > m)
            || s["exclusiveMaximum"].f().is_ok_and(|m| n >= m))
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
        let sep = if low.is_empty() || high.is_empty() { "" } else { " and " };
        return fail(&format!(
            "{name}: value outside documented range: got {n}, expected {low}{sep}{high}"
        ));
    }
    if let Ok(value) = v.s()
        && let Ok(min) = s["minLength"].u()
        && value.chars().count() < min
    {
        return fail(&format!(
            "{name}: string too short: got {} characters, need at least {min}",
            value.chars().count()
        ));
    }
    if let Ok(opts) = s["enum"].items()
        && !opts.contains(v)
    {
        let names = opts.iter().filter_map(|o| o.s().ok());
        let close = v
            .s()
            .ok()
            .and_then(|got| crate::discovery::suggest_closest(got, names))
            .map_or(String::new(), |c| format!("did you mean '{c}'? "));
        return fail(&format!("{name}: {close}choose one of {}", s["enum"].dump()));
    }
    if let Ok(a) = v.items() {
        let (min, max) = (s["minItems"].opt_u(0)?, s["maxItems"].opt_u(u32::MAX as usize)?);
        if a.len() < min || a.len() > max {
            let expected = if min == max {
                format!("exactly {min}")
            } else if max == u32::MAX as usize {
                format!("at least {min}")
            } else {
                format!("{min}..={max}")
            };
            return fail(&format!(
                "{name}: unexpected array length: got {} items, expected {expected}",
                a.len()
            ));
        }
        if s["uniqueItems"] == J::Bool(true)
            && a.iter().enumerate().any(|(i, v)| a[..i].contains(v))
        {
            return fail(&format!("{name}: duplicate items"));
        }
        if s["items"] != J::Null {
            for (i, v) in a.iter().enumerate() {
                fields(v, &s["items"], defs, &format!("{name}[{i}]"), allow_refs)?
            }
        }
    }
    if let Ok(obj) = v.obj() {
        for k in s["required"].list()? {
            if v[k.s()?] == J::Null {
                return fail(&format!("{name}: supply required field {}", k.s()?));
            }
        }
        for (k, v) in obj {
            let field = &s["properties"][k.as_str()];
            if *field == J::Null && s["additionalProperties"] == J::Bool(false) {
                let valid_keys: Vec<&str> = s["properties"]
                    .obj()
                    .map(|m| m.keys().map(String::as_str).collect())
                    .unwrap_or_default();
                let mut msg = format!("{name}: unknown field '{k}'");
                msg.push_str(&crate::discovery::field_hint_text(k, s, defs, ""));
                if !valid_keys.is_empty() {
                    let preview: Vec<&str> = valid_keys.iter().copied().take(8).collect();
                    msg.push_str(&format!(
                        "; valid: [{}]{}",
                        preview.join(", "),
                        if valid_keys.len() > 8 { ", ..." } else { "" }
                    ));
                }
                return fail(&format!(
                    "{msg}; {}",
                    if name.contains('.') {
                        "check tool describe".to_owned()
                    } else {
                        format!("run: formframe tool describe --op {name}")
                    }
                ));
            }
            if *v != J::Null {
                if *field != J::Null {
                    fields(v, field, defs, &format!("{name}.{k}"), allow_refs)?;
                } else if s["additionalProperties"].obj().is_ok() {
                    fields(
                        v,
                        &s["additionalProperties"],
                        defs,
                        &format!("{name}.{k}"),
                        allow_refs,
                    )?;
                }
            }
        }
    }
    Ok(())
}
fn resolved<'a>(s: &'a J, defs: &'a J) -> &'a J {
    s["$ref"].s().map_or(s, |k| &defs[k.rsplit('/').next().unwrap_or("")])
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
/// written for; an object picks the one declaring most of its keys. One such shape: its own error
/// (path, unknown key, range). Several: each of their errors. None: the documented shapes.
fn one_of_error(v: &J, errors: Vec<(&J, R<()>)>, defs: &J, name: &str) -> R<()> {
    let typed: Vec<_> = errors.iter().filter(|(a, _)| takes_type(v, a, defs)).collect();
    if typed.is_empty() {
        let shapes: Vec<String> = errors.iter().map(|(a, _)| shape(a, defs)).collect();
        return fail(&format!("{name}: expected {}, got {}", shapes.join(" or "), v.got()));
    }
    let declared = |a: &J| {
        v.obj().map_or(0, |o| {
            o.keys()
                .filter(|k| resolved(a, defs)["properties"][k.as_str()] != J::Null)
                .count()
        })
    };
    let best = typed.iter().map(|(a, _)| declared(a)).max().unwrap_or(0);
    let mut why: Vec<String> = typed
        .iter()
        .filter(|(a, _)| declared(a) == best)
        .filter_map(|(_, e)| e.as_ref().err().map(|e| e.to_string()))
        .collect();
    why.dedup();
    if why.len() == 1 {
        return fail(&why[0]);
    }
    fail(&format!("{name}: matches none of its documented shapes: {}", why.join("; or ")))
}

pub(crate) fn collect_input_paths(j: &J) -> R<Vec<(String, String)>> {
    let op = j["op"].s()?;
    let cameras = crate::ops::lookup(op)
        .and_then(|o| o.def())
        .map(|d| d.cameras);
    let mut paths = Vec::new();
    for k in crate::ops::INPUT_FIELDS {
        if (k == "cameras" && cameras == Some(CamerasOut::Field))
            || (k == "audio" && op == "shot" && crate::shot::tracks_only(j))
        {
            continue;
        }
        if let Ok(p) = j[k].s() {
            paths.push((
                format!("{k}: missing input {p}; provide an existing file"),
                p.to_owned(),
            ));
        }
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
    for k in ["views", "views2d"] {
        if let J::Obj(views) = &j[k] {
            for value in views.values() {
                if let Ok(p) = value.s() {
                    paths.push((format!("{k}: missing input {p}"), p.to_owned()));
                }
            }
        }
    }
    for c in j["clips"]
        .list()?
        .iter()
        .chain(j["actors"].list()?)
        .chain(j["audio_tracks"].list()?)
        .chain(j["vfx_trails"].list()?)
        .chain(j["ribbon_trails"].list()?)
        .chain(j["vfx_particles"].list()?)
        .chain(j["material_overrides"].list()?)
        .chain(j["attach"].list()?)
        .chain(j["cuts"].list()?)
        .chain(std::iter::once(&j["layer"]))
        .chain(std::iter::once(&j["look_at"]["target_actor"]))
    {
        for (src, key) in [
            (c, "texture"),
            (c, "erosion_map"),
            (c, "back_texture"),
            (c, "video"),
            (c, "audio"),
            (c, "model"),
            (c, "events"),
            (&c["overlay"], "video"),
            (&c["overlay"], "cameras"),
        ] {
            if let Ok(p) = src[key].s() {
                paths.push((format!("comparison {key} missing: {p}"), p.to_owned()));
            }
        }
        if c["custom_shader"] != J::Null {
            let cs = &c["custom_shader"];
            if let Ok(p) = cs["glsl"].s() {
                paths.push((format!("custom_shader.glsl missing: {p}"), p.to_owned()));
            }
            match &cs["textures"] {
                J::Arr(arr) => {
                    for v in arr {
                        if let Ok(p) = v.s() {
                            paths.push((
                                format!("custom_shader texture missing: {p}"),
                                p.to_owned(),
                            ));
                        }
                    }
                }
                J::Obj(map) => {
                    for v in map.values() {
                        if let Ok(p) = v.s() {
                            paths.push((
                                format!("custom_shader texture missing: {p}"),
                                p.to_owned(),
                            ));
                        }
                    }
                }
                _ => {}
            }
        }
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
    const INLINE: [&str; 9] = [
        "\n",
        "\r",
        "{\"",
        "\":",
        "</",
        "/>",
        "void ",
        "vec4 ",
        "shade_custom(",
    ];
    if p.starts_with(['{', '[', '<']) || INLINE.iter().any(|t| p.contains(t)) {
        let head: String = p.chars().take(48).collect();
        return fail(&format!(
            "expects a file path, got inline source ({head:?}...); write it to a file (.glsl for custom_shader.glsl) and pass that path"
        ));
    }
    Ok(())
}

pub fn inputs(j: &J, planned: &BTreeSet<String>) -> R<()> {
    for (err_msg, p) in collect_input_paths(j)? {
        if !p.starts_with('@') && !planned.contains(&p) && !Path::new(&p).is_file() {
            return fail(&err_msg);
        }
    }
    Ok(())
}

pub fn async_inputs(j: &J, planned: &BTreeSet<String>) -> R<()> {
    inputs(j, planned)?;
    if j["fps"].f().is_ok() {
        crate::tracks::rate(&j["fps"], 30.)?;
    }
    if let Some(check) = crate::ops::lookup(j["op"].s()?)
        .and_then(|o| o.def())
        .and_then(|d| d.async_check)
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
    let defs = &crate::discovery::schema()["$defs"];
    let spec = &defs[format!("op_{op}").as_str()]["properties"][field];
    match spec["oneOf"].list()?.iter().find(|s| s["type"] != st("string")) {
        Some(inline) => fields(v, inline, defs, &format!("{op}.{field}"), false),
        None => Ok(()),
    }
}

fn request_inner(j: &J, allow_refs: bool) -> R<()> {
    static DESC: std::sync::OnceLock<J> = std::sync::OnceLock::new();
    let schema = DESC.get_or_init(|| {
        parse(include_bytes!(concat!(env!("OUT_DIR"), "/job.schema.json"))).unwrap()
    });
    crate::ext::check_community_pro_request(j)?;
    let op = j["op"].s()?;
    if let Some(v) = j.obj()?.get("async")
        && !matches!(v, J::Bool(_))
    {
        return fail("async must be boolean");
    }
    let reg = crate::ext::current();
    let found = crate::ops::lookup(op);
    let def = found.as_ref().and_then(|o| o.def());
    let null = J::Null;
    let custom_spec: J;
    let extended_spec: J;
    let spec = match &found {
        None => &null,
        Some(Op::Ext(h)) => {
            custom_spec = h.spec().schema;
            &custom_spec
        }
        Some(Op::Builtin(d)) => {
            let base = &schema["$defs"][&format!("op_{op}")[..]];
            let (merge, scene, render) = match d.hook_fields {
                HookFields::None => (false, false, false),
                HookFields::Physics => (true, false, false),
                HookFields::PhysicsScene => (true, true, false),
                HookFields::All => (true, true, true),
            };
            if let Some(r) = reg.as_ref()
                && merge
                && (!r.physics_hooks().is_empty()
                    || !r.render_hooks().is_empty()
                    || !r.scene_hooks().is_empty())
            {
                let mut merged = base.clone();
                if let J::Obj(props) = &mut merged["properties"] {
                    for p in r.physics_hooks() {
                        if let Some(f) = p.shot_field() {
                            props.entry(f.to_owned()).or_insert_with(|| obj([]));
                        }
                    }
                    // scene fields: synthesized by `shot`, read by gate hooks in `score`
                    if scene {
                        for s in r.scene_hooks() {
                            props
                                .entry(s.shot_field().to_owned())
                                .or_insert_with(|| obj([]));
                        }
                    }
                    if render {
                        for p in r.render_hooks() {
                            props
                                .entry(p.shot_field().to_owned())
                                .or_insert_with(|| obj([]));
                        }
                    }
                }
                extended_spec = merged;
                &extended_spec
            } else {
                base
            }
        }
    };
    if *spec == J::Null {
        let mut all_ops: Vec<String> = schema["$defs"]
            .obj()?
            .keys()
            .filter_map(|k| k.strip_prefix("op_").map(str::to_owned))
            .collect();
        if let Some(r) = reg.as_ref() {
            for h in r.ops() {
                let s = h.spec();
                if !all_ops.iter().any(|x| x == s.op) {
                    all_ops.push(s.op.to_owned());
                }
            }
        }
        let mut msg = format!("unknown operation '{op}'; run: formframe tool index");
        if let Some(sugg) =
            crate::discovery::suggest_closest(op, all_ops.iter().map(String::as_str))
        {
            msg.push_str(&format!("; did you mean '{sugg}'?"));
        }
        return fail(&msg);
    }
    for k in spec["required"].items()? {
        let name = k.s()?;
        if j[name] == J::Null {
            return fail(&format!(
                "{op}: missing required field '{name}'; run: formframe tool template {op}"
            ));
        }
    }
    let coordinator = def.is_some_and(|d| matches!(d.exec, crate::ops::Exec::Batch));
    fields(j, spec, &schema["$defs"], op, allow_refs || coordinator)?;
    output_extension(
        op,
        found.as_ref().and_then(|o| o.batch_product(&j["mode"])).map(|p| p.1),
        j,
    )?;
    collect_input_paths(j)?;
    if let Some(check) = def.and_then(|d| d.check) {
        check(j)?;
    }
    if let Ok(limit) = j["texture_max"].u() {
        texture_limit(limit)?;
    }
    for (k, v) in j.obj()? {
        let allowed_ext = reg.as_ref().is_some_and(|r| r.allows_extra_field(k));
        if *v != J::Null && spec["properties"][k.as_str()] == J::Null && !allowed_ext {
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
            msg.push_str(&crate::discovery::field_hint_text(k, spec, &schema["$defs"], ""));
            let preview: Vec<&str> = valid_keys.iter().copied().take(10).collect();
            if !preview.is_empty() {
                msg.push_str(&format!(
                    "; valid fields: [{}]{}",
                    preview.join(", "),
                    if valid_keys.len() > 10 { ", ..." } else { "" }
                ));
            }
            msg.push_str(&format!("; run: formframe tool describe --op {op}"));
            return fail(&msg);
        }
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
    const ONLY: [(&[&str], &[&str]); 5] = [
        (&["smoke", "ink_puff"], &["alpha_erosion"]),
        (&["ink_puff"], &["ink_edge"]),
        (&["decal"], &["rotation_deg", "spin_deg_s"]),
        (
            &["bolt"],
            &[
                "target",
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
                "floor_mode",
                "splat_scale",
                "bounce",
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
    let reg = crate::ext::current();
    if let Some(r) = reg.as_ref() {
        for s in r.scene_hooks() {
            if j[s.shot_field()] != J::Null {
                s.validate(j)?;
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
        if e["pos"] != J::Null && e["attach"] != J::Null {
            return fail("particle cannot specify both pos and attach");
        }
        if e["pos"] == J::Null && e["attach"] == J::Null && e["trigger"] == J::Null {
            return fail("particle needs pos, attach, or trigger");
        }
        if e["kind"].s().ok() == Some("mesh") && e["model"] == J::Null {
            return fail("mesh particle requires model");
        }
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
            if sub["count"].opt_u(child["count"].opt_u(24)?)? > 256 {
                return fail("sub_emitter count must be at most 256");
            }
        }
        let aabb = &e["collide_aabb"];
        if aabb != &J::Null {
            let (lo, hi) = (aabb["min"].numbers::<3>()?, aabb["max"].numbers::<3>()?);
            if lo.iter().zip(&hi).any(|(l, h)| l > h) {
                return fail("collide_aabb min must not exceed max");
            }
        }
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
    if j["vfx_fluid_2d"] != J::Null && crate::batch::dependencies(&j["vfx_fluid_2d"]).is_empty() {
        crate::fluid2d::FluidSystem::parse(j, &|_, _| Ok(None))?;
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
    // a batch `@step` value is checked when the step runs
    if j["frame"] == J::Null
        && let Ok(end) = j["end_frame"].u()
        && let Ok(start) = j["start_frame"].opt_u(0)
    {
        frame_span("shot", start, end)?;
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
    // a set scene field may synthesize the actors (checked again by shot::execute after synthesis)
    let scene_synthesizes = reg
        .as_ref()
        .is_some_and(|r| r.scene_hooks().iter().any(|s| j[s.shot_field()] != J::Null));
    model_or_actors(j, scene_synthesizes)
}
pub(crate) fn model_or_actors(j: &J, scene_synthesizes: bool) -> R<()> {
    if j["model"] == J::Null && j["actors"].list()?.is_empty() && !scene_synthesizes {
        return fail("shot/framing-qa needs a model or actors");
    }
    Ok(())
}
pub(crate) fn pyramid_rules(j: &J) -> R<()> {
    if j["pyramid"].items().is_ok() {
        crate::silhouette::pyramid(j)?;
    }
    Ok(())
}
pub(crate) fn ik_rules(j: &J) -> R<()> {
    if crate::batch::dependencies(&j["ik_targets"]).is_empty() {
        for g in j["ik_targets"].list()? {
            crate::shot_world::validate_ik(g, false)?;
        }
    }
    Ok(())
}
pub(crate) fn shot_async_rules(j: &J) -> R<()> {
    if ["size", "width", "height"]
        .iter()
        .all(|k| j[*k].s().is_err())
    {
        let (w, h) = crate::shot::dimensions(j)?;
        if j["frame"] == J::Null
            && !crate::shot::tracks_only(j)
            && j["format"].s().ok() != Some("png_seq")
        {
            mp4_even(w, h)?;
        }
    }
    Ok(())
}
/// Frames one shot or framing-qa pass may span, end_frame - start_frame: 10 min at 60 fps. The
/// clip, retime, reference and video tracks share it. Cost grows with end_frame itself: the
/// simulation clock, IK and look goals and trigger replay are built for every frame from 0.
pub const MAX_FRAMES: usize = 36_000;
/// `what` renders frames `start..=end` (a single `frame` N is N..=N).
pub(crate) fn frame_span(what: &str, start: usize, end: usize) -> R<()> {
    if end < start {
        return fail(&format!("{what}: end_frame {end} is before start_frame {start}"));
    }
    if end - start > MAX_FRAMES {
        return fail(&format!(
            "{what}: frames {start}..={end} span {} frames; end_frame - start_frame must be <= {MAX_FRAMES} (10 min at 60 fps); render several shots and join them with op edit",
            end - start
        ));
    }
    Ok(())
}
/// H.264 needs even frame sizes; names the odd side and the two nearest even values.
pub(crate) fn mp4_even(w: usize, h: usize) -> R<()> {
    for (side, v) in [("width", w), ("height", h)] {
        if v % 2 != 0 {
            let fix = if v > 1 { format!("{} or {}", v - 1, v + 1) } else { "2".into() };
            return fail(&format!("MP4 needs even dimensions: {side} {v} is odd; use {fix}"));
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
pub(crate) fn forma_async_rules(j: &J) -> R<()> {
    if !Path::new(j["cwd"].s()?).is_dir() {
        return fail("Forma cwd must be an existing directory");
    }
    Ok(())
}
pub fn texture_limit(limit: usize) -> R<()> {
    if !(1..=8192).contains(&limit) {
        return fail(&format!("texture_max: got {limit}, expected 1..=8192 px"));
    }
    Ok(())
}
pub fn render_size(j: &J) -> R<usize> {
    let s = j["size"].opt_u(512)?;
    if !(32..=2048).contains(&s) {
        return fail(&format!("{}.size: got {s}, expected 32..=2048 px", j["op"].s()?));
    }
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn texture_limit_accepts_up_to_8192() {
        assert!(texture_limit(1).is_ok());
        assert!(texture_limit(8192).is_ok());
        assert!(texture_limit(0).is_err());
        assert!(texture_limit(8193).is_err());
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
    fn shot_output_extension_must_match_frame_and_format() {
        for (extra, needle) in [
            (r#","output":"s1.png""#, r#"add "frame": N"#),
            (r#","output":"s1.mp4","frame":3"#, "must end in .png"),
            (r#","output":"s1.glb""#, "must end in .mp4"),
            (r#","output":"seq.png","format":"png_seq""#, "drop the extension"),
            (r#","output":"s1.png","frame":0,"format":"png_seq""#, "remove \"format\""),
            (r#","output":"s1.mp4","frame":0,"format":"mp4""#, "remove \"format\""),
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
        assert!(err.contains("state_out") && err.contains("framing_qa"), "{err}");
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
            (r#"{"bake_physics":{"spring_chains":[{"Bones":["a"],"hz":9}]}}"#, "'Hz'"),
            (r#"{"bake_physics":{"cloth_sway":{"material":"m","SkirtHZ":3}}}"#, "'SkirtHz'"),
            (r#"{"layer":{"clip":"Idle","bones":["chest"],"weigth":0.3}}"#, "'weight'"),
            (r#"{"deltas":[{"bone":"a","from_frame":0,"to_frame":3,"ease_in":5}]}"#, "'ease_in_f'"),
        ] {
            let err = clip_edit(extra).unwrap_err().to_string();
            assert!(err.contains(needle), "{extra}: {err}");
        }
        // the physics reader takes both spellings of the bone list, in shot and clip-edit
        assert!(clip_edit(r#"{"bake_physics":{"spring_chains":[{"bones":["a"],"Hz":3}]}}"#).is_ok());
        let spring = r#","output":"s.png","frame":0,"spring_chains":[{"bones":["a"]}]"#;
        assert!(request(&shot(spring)).is_ok());
    }

    #[test]
    fn one_of_object_shape_names_the_unknown_key() {
        let score = |config: &str| {
            let job = format!(r#"{{"op":"score","model":"a.glb","clip":"c","config":{config}}}"#);
            request(&parse(job.as_bytes()).unwrap())
        };
        let err = score(r#"{"allow_fal":true}"#).unwrap_err().to_string();
        assert!(err.contains("unknown field 'allow_fal'") && err.contains("'allow_fall'"), "{err}");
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
        // false | $ref to a number-or-object oneOf: the object's own range error
        let e = err(r#""vignette":{"strength":9}"#);
        assert!(e.contains("shot.vignette.strength") && e.contains("<= 1"), "{e}");
        let e = err(r#""vignette":"x""#);
        assert!(e.contains("shot.vignette: expected false or number or object, got string"), "{e}");
        // two object shapes: the one declaring the keys given
        let e = err(r#""background":{"top":[1,2,3],"bottom":[1,2,3],"bogus":1}"#);
        assert!(e.contains("shot.background: unknown field 'bogus'"), "{e}");
        let e = err(r#""volumetric_scale":"fast""#);
        assert!(e.contains("shot.volumetric_scale") && e.contains(r#""auto""#), "{e}");
        let e = err(r#""follow_actor":{"actor":0,"fov_deg":179}"#);
        assert!(e.contains("shot.follow_actor.fov_deg") && e.contains("< 179"), "{e}");
    }

    #[test]
    fn frame_span_names_the_frames_and_the_limit() {
        let span = |start: usize, end: usize| {
            request(&shot(&format!(
                r#","output":"a.mp4","start_frame":{start},"end_frame":{end}"#
            )))
        };
        assert!(span(10, 10 + MAX_FRAMES).is_ok());
        let e = span(0, MAX_FRAMES + 1).unwrap_err().to_string();
        assert!(
            e.contains(&format!("{} frames", MAX_FRAMES + 1)) && e.contains(&MAX_FRAMES.to_string()),
            "{e}"
        );
        let e = span(5, 4).unwrap_err().to_string();
        assert!(e.contains("end_frame 4 is before start_frame 5"), "{e}");
    }

    #[test]
    fn frame_span_waits_for_a_referenced_start_frame() {
        let j = shot(r#","output":"a.mp4","start_frame":"@clip.result.frame","end_frame":40000"#);
        request_inner(&j, true).unwrap();
    }

    #[test]
    fn unknown_fields_point_at_the_field_meant() {
        let e = request(&shot(r#","output":"a.png","frame":0,"radial_blur":{"strength":0.2}"#))
            .unwrap_err()
            .to_string();
        assert!(e.contains("did you mean 'lens.radial_blur'?"), "{e}");
        let edit = r#"{"op":"edit","clips":[{"video":"a.mp4"}],"output":"o.mp4","event_sfx":[]}"#;
        let e = request(&parse(edit.as_bytes()).unwrap()).unwrap_err().to_string();
        assert!(e.contains("did you mean 'event_audio'?"), "{e}");
    }

    #[test]
    fn particle_fields_of_other_kinds_are_rejected() {
        let particle = |p: &str| {
            request(&shot(&format!(
                r#","output":"s.png","frame":0,"vfx_particles":[{{"pos":[0,1,0],{p}}}]"#
            )))
        };
        for p in [
            r#""kind":"sparks","floor_mode":"bounce""#,
            r#""kind":"sparks","alpha_erosion":0.4"#,
            r#""kind":"dust","sub_emitters":[{"on":"expire","emitter":{"kind":"embers","ink_edge":0.5}}]"#,
        ] {
            let err = particle(p).unwrap_err().to_string();
            assert!(err.contains("ignores"), "{p}: {err}");
        }
        assert!(particle(r#""kind":"smoke","alpha_erosion":0.4"#).is_ok());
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
}
