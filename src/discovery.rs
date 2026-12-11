use crate::{R, fail, json::*};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::OnceLock,
};

struct DomainSpec {
    id: &'static str,
    title: &'static str,
    summary: &'static str,
    doc: &'static str,
    invariants: &'static [&'static str],
    pipelines: &'static [&'static str],
    workflows: &'static [&'static str],
}

const DOMAINS: &[DomainSpec] = &[
    DomainSpec {
        id: "modeling",
        title: "Procedural Modeling, Polish, Retopo, Bake & Sculptural QA",
        summary: "make-model modeling, polish, retopo, PBR baking, assembly and mesh QA.",
        doc: "docs/ai/modeling.md",
        invariants: &[
            "make-model is +Y up, +Z front, meters, the same axes as glTF and shot; no axis conversion. Script syntax: formframe make-model spec or docs/ai/make-model.md.",
            "Use compact: true (--compact) on make-model and mesh-qa to keep clean results concise.",
            "mesh-qa / shape-diff never mutate geometry silently (report metrics, spans, and suggested_patches only).",
            "Follow 5-stage master gate: make-model -> mesh-qa(1..2) -> mesh-polish -> mesh-qa(3) -> retopo(only_if_pass) -> bake-maps -> mesh-qa(4).",
            "mesh-polish: simplify_target_ratio or simplify_max_tris, max_geometric_error, lock_borders, preserve_uv_seams, optimize_vertex_cache.",
        ],
        pipelines: &[
            "make-model -> mesh-qa(stage:3) -> mesh-polish -> mesh-qa(stage:3) -> retopo(unwrap_uv:true) -> bake-maps(curvature,cavity,edge_wear) -> mesh-qa(stage:4)",
            "make-model -> shape-diff(reference) -> assemble(attach)",
        ],
        workflows: &["master_modeling", "retopo_bake"],
    },
    DomainSpec {
        id: "rigging",
        title: "Auto-Rigging, Geodesic Skinning & Model Inspection",
        summary: "Automatic humanoid/quadruped skeleton generation, voxel geodesic LBS skinning, declarative weight editing, extreme-angle rig QA, and compact GLB inspection.",
        doc: "docs/ai/rigging.md",
        invariants: &[
            "Always inspect GLB models with compact: true first before editing rigs, clips, or materials.",
            "rig mode=auto builds skeleton + geodesic skinning + twist_bones; mode=qa_only verifies skin deformations without re-binding.",
        ],
        pipelines: &[
            "inspect(compact:true) -> rig(mode:auto, binding:geodesic, rig_qa:true) -> inspect(compact:true)",
        ],
        workflows: &["auto_rig_and_inspect"],
    },
    DomainSpec {
        id: "motion",
        title: "Multiview Triangulation, Mocap, Retargeting & Clip Editing",
        summary: "2D multiview sync check, triangulation, contact detection, retargeting, keypose synthesis, 120Hz secondary physics bake, camera calibration, silhouette fitting (from_video), and transactional undo.",
        doc: "docs/ai/motion.md",
        invariants: &[
            "Always resolve bone/root names via inspect(compact:true) rather than guessing skeleton naming.",
            "Preserve combat hit clarity in retarget/clip-edit with hit_frame +/- hit_protect locking.",
            "clip-edit append_clips supports inertialization; additive_layers run before ik_targets and reach_ik.",
            "undo restores bone rest and clip channel delta snapshots without copying heavy mesh buffers.",
        ],
        pipelines: &[
            "sync-check -> triangulate -> contact-detect -> retarget(timing) -> score",
            "calibrate-camera -> silhouette-fit(from_video:true, use_hull:true) -> clip-edit(bake_physics)",
        ],
        workflows: &["multiview_mocap", "silhouette_mocap"],
    },
    DomainSpec {
        id: "lookdev",
        title: "CPU/GPU Rendering, Cinematic Atmosphere, Terrain, VFX & Visual Comparison",
        summary: "Deterministic CPU and OpenGL GPU rendering, cine_* look presets, Hable/AgX film lens chain, volumetric clouds, procedural terrain, GPU instancing, custom shaders, 6 AOV passes, VFX ribbons/particles, and motion trails.",
        doc: "docs/ai/lookdev.md",
        invariants: &[
            "Start with look_preset (studio_pbr, cinematic_agx, cine_golden_hour, ink_wash_drama, modeling_catchlight) and override only needed fields.",
            "ribbon_trails sample bones at sample_fps and interpolate subdivisions; width_curve and alpha_curve fade by age.",
            "Use quality='fast' or look_preset='preview_fast' during iteration; switch to quality='high' for final renders. renderer defaults to auto (GPU first, CPU fallback with result.renderer_fallback); force renderer:'cpu' for bit-deterministic 0-VRAM output.",
            "Check zebra and curvature AOV passes with modeling_catchlight before final beauty renders on hard-surface models.",
        ],
        pipelines: &[
            "shot(look_preset:modeling_catchlight, passes:[rgb,zebra,curvature]) -> shot(look_preset:cinematic_agx, quality:high)",
            "shot(look_preset:cine_golden_hour, renderer:gpu) -> compare(diff_silhouette)",
        ],
        workflows: &[
            "cinematic_shot",
            "vfx_action_shot",
            "vfx_slash",
            "vfx_water_wave",
            "vfx_explosion",
            "vfx_beam",
            "vfx_aura",
        ],
    },
    DomainSpec {
        id: "cinematic",
        title: "Cutscene Editing, Framing QA, Audio Beats & Video Reference",
        summary: "Multi-shot MP4 transitions and audio mixing, zero-render <5ms framing/180-deg LoA QA, BPM/downbeat extraction, and source video frame/overlay sheets.",
        doc: "docs/ai/cinematic.md",
        invariants: &[
            "Run framing-qa before heavy video renders to catch out-of-frame weapon tips, near-plane clipping, and 180-deg line-of-action flips.",
            "Export Unity camera/light tracks with shot(passes:[], track_space:'unity', camera_out:...) or run beat-detect -> shot -> edit.",
        ],
        pipelines: &[
            "beat-detect -> shot(beats, track_space:unity) -> framing-qa -> edit(clips, audio_tracks)",
        ],
        workflows: &["beat_sync_cutscene"],
    },
    DomainSpec {
        id: "pipeline",
        title: "Batch DAG Orchestration, Motion Scoring & Async Job Control",
        summary: "Multi-step SHA-256 cached DAG batch execution with @step_id refs and only_if_pass gates, quantitative motion scoring/diffing, and daemon async job control.",
        doc: "docs/ai/pipeline.md",
        invariants: &[
            "Chain >=2 operations in op:'batch' with @step_id, @step_id.cameras, and @step_id.result.<field> refs so intermediate artifacts stay off context.",
            "Always run --dry-run --json before heavy batches; outputs are isolated by action/version and refuse silent overwrites.",
            "Check score result.status ('pass'|'warn'|'fail') since score exits 0 even when status=='fail'.",
        ],
        pipelines: &["batch(only_if_pass:'@qa', async:true) -> job-wait(any:true) -> job-status"],
        workflows: &["async_qa_gated_batch"],
    },
];

pub fn schema() -> &'static J {
    static SCHEMA: OnceLock<J> = OnceLock::new();
    SCHEMA.get_or_init(|| {
        parse(include_bytes!(concat!(env!("OUT_DIR"), "/job.schema.json")))
            .expect("embedded job.schema.json must parse")
    })
}

pub fn full_schema_json() -> String {
    let base = include_str!(concat!(env!("OUT_DIR"), "/job.schema.json"));
    let Some(reg) = crate::ext::current() else {
        return base.to_owned();
    };
    if reg.ops().is_empty() {
        return base.to_owned();
    }
    let mut merged = schema().clone();
    if let J::Obj(root) = &mut merged {
        for h in reg.ops() {
            let spec = h.spec();
            let op_key = format!("op_{}", spec.op);
            if let Some(J::Obj(defs)) = root.get_mut("$defs") {
                defs.insert(op_key.clone(), spec.schema);
                if let Some(rs) = spec.result_schema {
                    defs.insert(format!("result_{}", spec.op), rs);
                }
            }
            if let Some(J::Arr(one_of)) = root.get_mut("oneOf") {
                let ref_str = format!("#/$defs/{op_key}");
                if !one_of
                    .iter()
                    .any(|item| item["$ref"].s().ok() == Some(ref_str.as_str()))
                {
                    one_of.push(obj([("$ref", st(&ref_str))]));
                }
            }
        }
    }
    merged.dump()
}

fn domain_ops(id: &str) -> impl Iterator<Item = &'static str> + '_ {
    crate::ops::OPS
        .iter()
        .filter(move |op| op.domain == id)
        .map(|op| op.name)
}

fn find_domain(id: &str) -> Option<&'static DomainSpec> {
    DOMAINS.iter().find(|d| d.id == id)
}

fn domain_of(op: &crate::ops::Op) -> Option<&'static DomainSpec> {
    match op {
        crate::ops::Op::Builtin(def) => find_domain(def.domain),
        crate::ops::Op::Ext(h) => find_domain(h.spec().domain),
    }
}

fn edit_distance(a: &str, b: &str) -> usize {
    let ab: Vec<char> = a.chars().collect();
    let bb: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=bb.len()).collect();
    let mut cur = vec![0usize; bb.len() + 1];
    for (i, &ca) in ab.iter().enumerate() {
        cur[0] = i + 1;
        for (j, &cb) in bb.iter().enumerate() {
            let cost = usize::from(ca != cb);
            cur[j + 1] = (prev[j + 1] + 1).min(cur[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[bb.len()]
}

pub fn suggest_closest<'a>(
    query: &str,
    candidates: impl IntoIterator<Item = &'a str>,
) -> Option<&'a str> {
    let q_lower = query.to_ascii_lowercase();
    let mut best: Option<(usize, &'a str)> = None;
    let mut substr_match: Option<&'a str> = None;
    for cand in candidates {
        let c_lower = cand.to_ascii_lowercase();
        if q_lower.len() >= 3
            && (c_lower.contains(&q_lower) || q_lower.contains(&c_lower))
            && substr_match.is_none_or(|prev| cand.len() < prev.len())
        {
            substr_match = Some(cand);
        }
        let d = edit_distance(&q_lower, &c_lower);
        if d <= 3 && best.is_none_or(|(bd, _)| d < bd) {
            best = Some((d, cand));
        }
    }
    best.map(|(_, c)| c).or(substr_match)
}

/// Lighting guesses whose spelling points nowhere useful (`sun` -> `ssr`).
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

/// Tail of an unknown `--fields` error: a lighting guess lists the lighting fields `valid` has, else the closest name.
fn unknown_field_hint(query: &str, valid: &[&str], prefix: &str) -> String {
    let lights: Vec<String> = LIGHT_FIELDS
        .into_iter()
        .filter(|f| valid.contains(f))
        .map(|f| format!("{prefix}{f}"))
        .collect();
    if LIGHT_GUESSES.contains(&query.to_ascii_lowercase().as_str()) && !lights.is_empty() {
        return format!("; lighting fields: {}", lights.join(", "));
    }
    suggest_closest(query, valid.iter().copied())
        .map_or_else(String::new, |s| format!("; did you mean '{prefix}{s}'?"))
}

/// L1 discovery: compact (<= 2 KB) overview of the 6 domains, their ops and workflows, and the next commands.
pub fn index() -> R<J> {
    let s = schema();
    let reg = crate::ext::current();
    let ext_ops: Vec<crate::ext::CustomOpSpec> = reg
        .as_ref()
        .map(|r| r.ops().iter().map(|h| h.spec()).collect())
        .unwrap_or_default();
    let total_ops = crate::ops::OPS.len() + ext_ops.len();
    let domains = DOMAINS.iter().map(|d| {
        let mut ops: Vec<J> = domain_ops(d.id).map(st).collect();
        for eo in &ext_ops {
            if eo.domain == d.id && !domain_ops(d.id).any(|op| op == eo.op) {
                ops.push(st(eo.op));
            }
        }
        obj([
            ("id", st(d.id)),
            ("ops", arr(ops)),
            ("workflows", arr(d.workflows.iter().map(|w| st(w)))),
        ])
    });
    let routes: BTreeMap<String, J> = [
        (
            "master_modeling",
            "Procedural sword/prop + 5-stage polish/bake QA",
        ),
        ("retopo_bake", "High-poly to UV low-poly + PBR texture bake"),
        (
            "auto_rig_and_inspect",
            "Static GLB auto-skeleton + geodesic skinning",
        ),
        (
            "multiview_mocap",
            "2D multiview tracks -> 3D clip retarget + score",
        ),
        (
            "silhouette_mocap",
            "Markerless video -> 3D silhouette capture",
        ),
        (
            "cinematic_shot",
            "PBR/cine_*/terrain/clouds CPU or GPU render",
        ),
        (
            "vfx_action_shot",
            "Weapon trails, particles, hitstop & ink VFX",
        ),
        (
            "beat_sync_cutscene",
            "Beat detection -> framing QA -> multi-shot edit",
        ),
        (
            "async_qa_gated_batch",
            "Conditional async batch DAG with job-wait",
        ),
    ]
    .into_iter()
    .map(|(tpl, intent)| (tpl.to_owned(), st(intent)))
    .collect();
    Ok(obj([
        ("version", s["version"].clone()),
        ("total_ops", num(total_ops)),
        (
            "next",
            arr([
                st("formframe tool domain <id> --json (or docs/ai/<id>.md)"),
                st(
                    "formframe tool describe --op <op> [--fields a,b.c] [--full] [--with-result] --json",
                ),
                st("formframe tool template <op|workflow> [--minimal] --json"),
            ]),
        ),
        ("domains", arr(domains)),
        ("routes", J::Obj(routes)),
    ]))
}

/// L2 discovery: medium-resolution domain card synchronized directly with schema metadata.
pub fn domain(id: &str) -> R<J> {
    let Some(spec) = find_domain(id) else {
        let valid: Vec<&str> = DOMAINS.iter().map(|d| d.id).collect();
        let mut msg = format!("unknown domain '{id}'; valid domains: {}", valid.join(", "));
        if let Some(sugg) = suggest_closest(id, valid) {
            msg.push_str(&format!("; did you mean '{sugg}'?"));
        }
        return fail(&msg);
    };
    let s = schema();
    let defs = &s["$defs"];
    let mut ops_arr: Vec<J> = domain_ops(spec.id)
        .map(|op| {
            let op_def = &defs[format!("op_{op}").as_str()];
            let res_def = &defs[format!("result_{op}").as_str()];
            let desc = op_def["description"].s().unwrap_or("");
            let required = op_def["required"].list().unwrap_or(&[]);
            let key_fields: Vec<J> = op_def["properties"]
                .obj()
                .map(|m| {
                    m.keys()
                        .filter(|k| k.as_str() != "op")
                        .map(|k| st(k))
                        .collect()
                })
                .unwrap_or_default();
            obj([
                ("op", st(op)),
                ("description", st(desc)),
                ("required", arr(required.iter().cloned())),
                ("key_fields", arr(key_fields)),
                ("has_result_schema", J::Bool(*res_def != J::Null)),
                (
                    "describe_cmd",
                    st(&format!("formframe tool describe --op {op} --json")),
                ),
                (
                    "template_cmd",
                    st(&format!("formframe tool template {op} --minimal --json")),
                ),
            ])
        })
        .collect();
    if let Some(reg) = crate::ext::current() {
        for h in reg.ops() {
            let cs = h.spec();
            if cs.domain != id || domain_ops(spec.id).any(|op| op == cs.op) {
                continue;
            }
            let op_def = &cs.schema;
            let desc = op_def["description"].s().unwrap_or(cs.summary);
            let required = op_def["required"].list().unwrap_or(&[]);
            let key_fields: Vec<J> = op_def["properties"]
                .obj()
                .map(|m| {
                    m.keys()
                        .filter(|k| k.as_str() != "op")
                        .map(|k| st(k))
                        .collect()
                })
                .unwrap_or_default();
            ops_arr.push(obj([
                ("op", st(cs.op)),
                ("description", st(desc)),
                ("required", arr(required.iter().cloned())),
                ("key_fields", arr(key_fields)),
                ("has_result_schema", J::Bool(cs.result_schema.is_some())),
                (
                    "describe_cmd",
                    st(&format!("formframe tool describe --op {} --json", cs.op)),
                ),
                (
                    "template_cmd",
                    st(&format!(
                        "formframe tool template {} --minimal --json",
                        cs.op
                    )),
                ),
            ]));
        }
    }
    Ok(obj([
        ("id", st(spec.id)),
        ("title", st(spec.title)),
        ("summary", st(spec.summary)),
        ("doc", st(spec.doc)),
        ("invariants", arr(spec.invariants.iter().map(|i| st(i)))),
        ("pipelines", arr(spec.pipelines.iter().map(|p| st(p)))),
        ("workflows", arr(spec.workflows.iter().map(|w| st(w)))),
        ("ops", arr(ops_arr)),
    ]))
}

fn collect_refs(val: &J, out: &mut BTreeSet<String>) {
    match val {
        J::Arr(items) => {
            for item in items {
                collect_refs(item, out);
            }
        }
        J::Obj(map) => {
            if let Some(J::Str(r)) = map.get("$ref")
                && let Some(key) = r.strip_prefix("#/$defs/")
            {
                out.insert(key.to_owned());
            }
            for v in map.values() {
                collect_refs(v, out);
            }
        }
        _ => {}
    }
}

fn shake_defs(roots: &[&J], all_defs: &BTreeMap<String, J>) -> J {
    let mut visited = BTreeSet::<String>::new();
    let mut frontier = BTreeSet::<String>::new();
    for root in roots {
        collect_refs(root, &mut frontier);
    }
    while let Some(key) = frontier.pop_first() {
        if !visited.insert(key.clone()) {
            continue;
        }
        if let Some(def) = all_defs.get(&key) {
            collect_refs(def, &mut frontier);
        }
    }
    let mut minimal = BTreeMap::new();
    for k in visited {
        if let Some(v) = all_defs.get(&k) {
            minimal.insert(k, v.clone());
        }
    }
    J::Obj(minimal)
}

fn prune_op_fields(op_def: &J, op: &str, fields: &[String]) -> R<J> {
    let mut cloned = op_def.clone();
    let req_set: BTreeSet<String> = cloned["required"]
        .list()
        .unwrap_or(&[])
        .iter()
        .filter_map(|v| v.s().ok().map(str::to_owned))
        .collect();
    let J::Obj(props) = &mut cloned["properties"] else {
        return fail(&format!("{op}: schema properties missing"));
    };
    let valid_keys: Vec<String> = props.keys().cloned().collect();
    // A dotted path (`actors.material`) keeps its whole top-level field.
    let tops: Vec<&str> = fields
        .iter()
        .map(|f| f.split('.').next().unwrap_or(f))
        .collect();
    for &f in &tops {
        if !props.contains_key(f) {
            let valid: Vec<&str> = valid_keys.iter().map(String::as_str).collect();
            return fail(&format!(
                "{op}: unknown field '{f}' in --fields{}",
                unknown_field_hint(f, &valid, "")
            ));
        }
    }
    let wanted: BTreeSet<&str> = tops.into_iter().collect();
    props.retain(|k, _| k == "op" || req_set.contains(k.as_str()) || wanted.contains(k.as_str()));
    Ok(cloned)
}

/// L3 discovery: tree-shaken minimal schema for a single op (optionally pruned to --fields).
pub fn describe_op(op: &str, fields: Option<&[String]>, with_result: bool) -> R<J> {
    if crate::ext::current().is_none() && crate::ext::is_reserved_pro_op(op) {
        return crate::ext::pro_required_error();
    }
    let s = schema();
    let all_defs = s["$defs"].obj()?;
    let found = crate::ops::lookup(op);
    let custom_spec = match &found {
        Some(crate::ops::Op::Ext(h)) => Some(h.spec()),
        _ => None,
    };
    let op_key = format!("op_{op}");
    let raw_op = match (&found, custom_spec.as_ref()) {
        (_, Some(cs)) => cs.schema.clone(),
        (Some(_), None) => all_defs[&op_key].clone(),
        (None, None) => {
            let mut all_ops: Vec<String> = all_defs
                .keys()
                .filter_map(|k| k.strip_prefix("op_").map(str::to_owned))
                .collect();
            if let Some(r) = crate::ext::current() {
                for h in r.ops() {
                    all_ops.push(h.spec().op.to_owned());
                }
            }
            let mut msg = format!("unknown op '{op}'; run: formframe tool index");
            if let Some(sugg) = suggest_closest(op, all_ops.iter().map(String::as_str)) {
                msg.push_str(&format!("; did you mean '{sugg}'?"));
            }
            return fail(&msg);
        }
    };
    let op_spec = match fields {
        Some(list) if !list.is_empty() => prune_op_fields(&raw_op, op, list)?,
        _ => raw_op,
    };
    let res_key = format!("result_{op}");
    let res_spec = if with_result {
        match custom_spec {
            Some(cs) => cs.result_schema,
            None => all_defs.get(&res_key).cloned(),
        }
    } else {
        None
    };
    let mut roots: Vec<&J> = vec![&op_spec];
    if let Some(ref rs) = res_spec {
        roots.push(rs);
    }
    let minimal_defs = shake_defs(&roots, all_defs);
    let dom = found.as_ref().and_then(domain_of);
    let mut out = BTreeMap::new();
    out.insert("$schema".into(), s["$schema"].clone());
    out.insert("title".into(), st(&format!("FormFrame op schema: {op}")));
    out.insert("version".into(), s["version"].clone());
    out.insert("op".into(), st(op));
    if let Some(d) = dom {
        out.insert("domain".into(), st(d.id));
        out.insert("doc".into(), st(d.doc));
    }
    if let Some(list) = fields {
        out.insert("filtered_fields".into(), arr(list.iter().map(|f| st(f))));
    }
    out.insert("schema".into(), op_spec);
    if let Some(rs) = res_spec {
        out.insert("result_schema".into(), rs);
    }
    out.insert("$defs".into(), minimal_defs);
    Ok(J::Obj(out))
}

/// Follows `#/$defs/` refs; a missing def yields `null`.
fn deref<'a>(mut node: &'a J, defs: &'a J) -> &'a J {
    for _ in 0..8 {
        match node["$ref"]
            .s()
            .ok()
            .and_then(|r| r.strip_prefix("#/$defs/"))
        {
            Some(k) => node = &defs[k],
            None => break,
        }
    }
    node
}

/// Properties of an object, of array items, or merged across oneOf/anyOf variants.
fn props_of<'a>(node: &'a J, defs: &'a J, depth: usize) -> BTreeMap<&'a str, &'a J> {
    let mut out = BTreeMap::new();
    let mut n = deref(node, defs);
    if depth > 4 {
        return out;
    }
    if n["type"].s().ok() == Some("array") {
        n = deref(&n["items"], defs);
    }
    if let Ok(m) = n["properties"].obj() {
        out.extend(m.iter().map(|(k, v)| (k.as_str(), v)));
    }
    for key in ["oneOf", "anyOf"] {
        for v in n[key].list().unwrap_or(&[]) {
            for (k, p) in props_of(v, defs, depth + 1) {
                out.entry(k).or_insert(p);
            }
        }
    }
    out
}

/// Short type name: `number`, `array<number>[3]`, `boolean|object`, `enum`, or an unresolved def name.
fn kind(node: &J, defs: &J, depth: usize) -> String {
    let n = deref(node, defs);
    if depth > 3 {
        return "..".into();
    }
    if *n == J::Null {
        return node["$ref"]
            .s()
            .map_or("any", |r| r.trim_start_matches("#/$defs/"))
            .to_owned();
    }
    if let Ok(ts) = n["type"].items() {
        return ts
            .iter()
            .filter_map(|t| t.s().ok())
            .collect::<Vec<_>>()
            .join("|");
    }
    match n["type"].s() {
        Ok("array") => {
            let len = match (n["minItems"].u(), n["maxItems"].u()) {
                (Ok(a), Ok(b)) if a == b => format!("[{a}]"),
                _ => String::new(),
            };
            format!("array<{}>{len}", kind(&n["items"], defs, depth + 1))
        }
        Ok(t) => t.to_owned(),
        Err(_) if n["enum"] != J::Null => "enum".into(),
        Err(_) if n["const"] != J::Null => format!("const {}", n["const"].dump()),
        Err(_) => {
            let alts: Vec<String> = ["oneOf", "anyOf"]
                .into_iter()
                .flat_map(|k| n[k].list().unwrap_or(&[]))
                .map(|v| kind(v, defs, depth + 1))
                .collect();
            if alts.is_empty() {
                "any".into()
            } else {
                alts.join("|")
            }
        }
    }
}

/// One-line field summary: type, nested field count (+ the `--fields` path that expands it), enum values, default.
fn brief(node: &J, defs: &J, see: Option<String>) -> String {
    let n = deref(node, defs);
    let mut s = kind(node, defs, 0);
    let count = props_of(n, defs, 0).len();
    if count > 0 {
        s.push_str(&match see {
            Some(p) => format!(" ({count} fields, see {p})"),
            None => format!(" ({count} fields)"),
        });
    }
    if let Ok(vals) = n["enum"].items() {
        let joined = vals
            .iter()
            .map(|v| v.s().map_or_else(|_| v.dump(), str::to_owned))
            .collect::<Vec<_>>()
            .join("|");
        s.push_str(&if joined.len() <= 60 {
            format!("{{{joined}}}")
        } else {
            format!("{{{} values}}", vals.len())
        });
    }
    let default = if node["default"] != J::Null {
        &node["default"]
    } else {
        &n["default"]
    };
    if *default != J::Null {
        s.push_str(" =");
        s.push_str(&default.dump());
    }
    s
}

/// One level of a field: its description/required/enum plus a [`brief`] line per sub-field.
fn expand(node: &J, defs: &J, prefix: Option<&str>) -> J {
    let n = deref(node, defs);
    let item = if n["type"].s().ok() == Some("array") {
        deref(&n["items"], defs)
    } else {
        n
    };
    let mut out = BTreeMap::new();
    for k in ["description", "required", "enum"] {
        let v = if n[k] != J::Null { &n[k] } else { &item[k] };
        if *v != J::Null {
            out.insert(k.to_owned(), v.clone());
        }
    }
    let props = props_of(n, defs, 0);
    if props.is_empty() {
        if out.is_empty() {
            return st(&brief(node, defs, None));
        }
        out.insert("type".to_owned(), st(&brief(node, defs, None)));
    } else {
        out.insert("type".to_owned(), st(&kind(n, defs, 0)));
        let fields: BTreeMap<String, J> = props
            .into_iter()
            .map(|(k, v)| {
                (
                    k.to_owned(),
                    st(&brief(v, defs, prefix.map(|p| format!("{p}{k}")))),
                )
            })
            .collect();
        out.insert("fields".to_owned(), J::Obj(fields));
    }
    J::Obj(out)
}

/// Resolves a dotted `--fields` path; a segment under an array field names an item property.
fn field_at<'a>(schema: &'a J, defs: &'a J, op: &str, path: &str) -> R<&'a J> {
    let mut node = schema;
    let mut walked = String::new();
    for seg in path.split('.') {
        let props = props_of(node, defs, 0);
        let Some(&next) = props.get(seg) else {
            let valid: Vec<&str> = props.keys().copied().collect();
            return fail(&format!(
                "{op}: unknown field '{walked}{seg}' in --fields{}",
                unknown_field_hint(seg, &valid, &walked)
            ));
        };
        node = next;
        walked.push_str(seg);
        walked.push('.');
    }
    Ok(node)
}

/// L3 default: one-level summary of an op's fields (or of each dotted `--fields` path); `--full` uses [`describe_op`].
pub fn describe_op_brief(op: &str, fields: Option<&[String]>, with_result: bool) -> R<J> {
    let full = describe_op(op, None, with_result)?;
    let (schema, defs) = (&full["schema"], &full["$defs"]);
    let mut out = BTreeMap::new();
    for k in ["op", "domain", "doc"] {
        if full[k] != J::Null {
            out.insert(k.to_owned(), full[k].clone());
        }
    }
    match fields {
        Some(list) if !list.is_empty() => {
            let mut picked = BTreeMap::new();
            for path in list {
                let node = field_at(schema, defs, op, path)?;
                picked.insert(
                    path.clone(),
                    expand(node, defs, Some(format!("{path}.").as_str())),
                );
            }
            if schema["required"] != J::Null {
                out.insert("required".to_owned(), schema["required"].clone());
            }
            out.insert("fields".to_owned(), J::Obj(picked));
        }
        _ => {
            out.insert("schema".to_owned(), expand(schema, defs, Some("")));
        }
    }
    if full["result_schema"] != J::Null {
        out.insert(
            "result".to_owned(),
            expand(&full["result_schema"], defs, None),
        );
    }
    out.insert(
        "more".to_owned(),
        st(&format!(
            "formframe tool describe --op {op} --fields <field>[.<sub>] | --full"
        )),
    );
    Ok(J::Obj(out))
}

/// Tree-shaken JSON Schema slice covering all ops in a domain.
pub fn describe_domain(id: &str, with_result: bool) -> R<J> {
    let Some(spec) = find_domain(id) else {
        return domain(id); // reuse exact error formatting
    };
    let s = schema();
    let all_defs = s["$defs"].obj()?;
    let mut root_keys = Vec::new();
    let mut op_refs = Vec::new();
    for op in domain_ops(spec.id) {
        let ok = format!("op_{op}");
        op_refs.push(obj([("$ref", st(&format!("#/$defs/{ok}")))]));
        if all_defs.contains_key(&ok) {
            root_keys.push(ok);
        }
        if with_result {
            let rk = format!("result_{op}");
            if all_defs.contains_key(&rk) {
                root_keys.push(rk);
            }
        }
    }
    let root_refs: Vec<&J> = root_keys.iter().filter_map(|k| all_defs.get(k)).collect();
    let shaken = shake_defs(&root_refs, all_defs);
    let mut merged = BTreeMap::new();
    for k in root_keys {
        if let Some(v) = all_defs.get(&k) {
            merged.insert(k, v.clone());
        }
    }
    if let J::Obj(sub) = shaken {
        for (k, v) in sub {
            merged.insert(k, v);
        }
    }
    if let Some(reg) = crate::ext::current() {
        for h in reg.ops() {
            let cs = h.spec();
            if cs.domain == spec.id && !domain_ops(spec.id).any(|op| op == cs.op) {
                let ok = format!("op_{}", cs.op);
                op_refs.push(obj([("$ref", st(&format!("#/$defs/{ok}")))]));
                merged.insert(ok, cs.schema);
                if with_result && let Some(rs) = cs.result_schema {
                    merged.insert(format!("result_{}", cs.op), rs);
                }
            }
        }
    }
    Ok(obj([
        ("$schema", s["$schema"].clone()),
        (
            "title",
            st(&format!("FormFrame domain schema: {}", spec.id)),
        ),
        ("version", s["version"].clone()),
        ("domain", st(spec.id)),
        ("doc", st(spec.doc)),
        ("oneOf", arr(op_refs)),
        ("$defs", J::Obj(merged)),
    ]))
}

fn synth_value(
    prop_name: &str,
    prop_schema: &J,
    all_defs: &BTreeMap<String, J>,
    depth: usize,
) -> J {
    if depth > 6 {
        return J::Null;
    }
    if let Ok(r) = prop_schema["$ref"].s()
        && let Some(key) = r.strip_prefix("#/$defs/")
        && let Some(target) = all_defs.get(key)
    {
        return synth_value(prop_name, target, all_defs, depth + 1);
    }
    if let Ok(items) = prop_schema["oneOf"].items()
        && let Some(first) = items.first()
    {
        return synth_value(prop_name, first, all_defs, depth + 1);
    }
    if let Ok(en) = prop_schema["enum"].items()
        && let Some(first) = en.first()
    {
        return first.clone();
    }
    match prop_schema["type"].s().unwrap_or("") {
        "boolean" => J::Bool(true),
        "integer" => {
            let min = prop_schema["minimum"].f().unwrap_or(0.0);
            let ex = prop_schema["exclusiveMinimum"]
                .f()
                .map(|m| m + 1.0)
                .unwrap_or(0.0);
            let mut val = min.max(ex);
            if prop_name == "size" {
                val = val.max(512.0);
            }
            J::Num(val.ceil())
        }
        "number" => {
            let min = prop_schema["minimum"].f().unwrap_or(0.0);
            let ex = prop_schema["exclusiveMinimum"]
                .f()
                .map(|m| m + 0.1)
                .unwrap_or(0.0);
            J::Num(
                min.max(ex)
                    .max(if min <= 0.0 && ex <= 0.0 { 1.0 } else { 0.0 }),
            )
        }
        "string" => st(match prop_name {
            "model" | "high" | "low" => "actor.glb",
            "output" => "out.glb",
            "output_overlay" => "diff.png",
            "output_json" => "report.json",
            "video" | "mask_video" => "input.mp4",
            "audio" => "bgm.wav",
            "cameras" => "cameras.json",
            "tracks" => "tracks.npz",
            "mapping" => "mapping.json",
            "config" => "qa_config.json",
            "thresholds" => "thresholds.json",
            "contacts" => "contacts.json",
            "timing" => "timing.json",
            "cwd" => ".",
            "root_dir" => "results",
            "reference" => "ref.png",
            "clip" | "source_clip" => "@rest",
            "stdin" => "prop = box(0.2, 0.2, 0.2) | align_z0(0.0)",
            "name" => "asset",
            "version" => "v1",
            "id" | "job_id" => "step_1",
            _ => "value",
        }),
        "array" => {
            let min_items = prop_schema["minItems"].opt_u(1).unwrap_or(1).max(1);
            if prop_name == "args" {
                return arr([st("eval"), st("--strict"), st("-")]);
            }
            if prop_name == "actions" {
                return arr([obj([
                    ("name", st("asset")),
                    ("version", st("v1")),
                    (
                        "steps",
                        arr([obj([
                            ("id", st("check")),
                            ("op", st("inspect")),
                            ("model", st("actor.glb")),
                            ("compact", J::Bool(true)),
                        ])]),
                    ),
                ])]);
            }
            let item_schema = &prop_schema["items"];
            let item = if *item_schema != J::Null {
                synth_value(prop_name, item_schema, all_defs, depth + 1)
            } else {
                st("item")
            };
            arr((0..min_items).map(|_| item.clone()))
        }
        "object" => {
            let mut m = BTreeMap::new();
            if let Ok(req) = prop_schema["required"].items() {
                for r in req {
                    if let Ok(rk) = r.s() {
                        let ps = &prop_schema["properties"][rk];
                        m.insert(rk.to_owned(), synth_value(rk, ps, all_defs, depth + 1));
                    }
                }
            }
            if m.is_empty() && prop_name == "views" {
                m.insert("front".into(), st("front_2d.npz"));
            }
            J::Obj(m)
        }
        _ => st("value"),
    }
}

fn op_template(op: &str, minimal: bool) -> R<J> {
    let s = schema();
    let all_defs = s["$defs"].obj()?;
    let Some(op_def) = all_defs.get(&format!("op_{op}")) else {
        let all_ops: Vec<&str> = all_defs
            .keys()
            .filter_map(|k| k.strip_prefix("op_"))
            .collect();
        let mut msg =
            format!("unknown op or workflow '{op}'; run: formframe tool template list --json");
        if let Some(sugg) = suggest_closest(op, all_ops) {
            msg.push_str(&format!("; did you mean '{sugg}'?"));
        }
        return fail(&msg);
    };
    let props = op_def["properties"].obj()?;
    let mut map = BTreeMap::new();
    map.insert("op".into(), st(op));

    for rk in op_def["required"].list().unwrap_or(&[]) {
        if let Ok(k) = rk.s()
            && k != "op"
        {
            let ps = props.get(k).unwrap_or(&J::Null);
            map.insert(k.to_owned(), synth_value(k, ps, all_defs, 0));
        }
    }
    if let Ok(alts) = op_def["oneOf"].items()
        && let Some(first_alt) = alts.first()
    {
        for rk in first_alt["required"].list().unwrap_or(&[]) {
            if let Ok(k) = rk.s()
                && k != "op"
                && !map.contains_key(k)
            {
                let ps = props
                    .get(k)
                    .or_else(|| first_alt["properties"].obj().ok().and_then(|m| m.get(k)))
                    .unwrap_or(&J::Null);
                map.insert(k.to_owned(), synth_value(k, ps, all_defs, 0));
            }
        }
    }

    // Satisfy cross-field validators cleanly so EVERY op template passes request_template.
    match op {
        "make-model" => {
            map.insert("output".into(), st("model.glb"));
            map.insert(
                "parts".into(),
                obj([
                    (
                        "handle",
                        obj([
                            ("cyl", obj([("r", st("1.5cm")), ("h", st("24cm"))])),
                            ("mat", st("leather")),
                        ]),
                    ),
                    (
                        "blade",
                        obj([
                            ("box", obj([("size", arr([st("5cm"), st("80cm"), st("1cm")])), ("bevel", st("2mm"))])),
                            ("attach", obj([("to", st("handle.top")), ("own", st("bottom"))])),
                            ("mat", st("steel")),
                        ]),
                    ),
                ]),
            );
            if !minimal {
                map.insert("compact".into(), J::Bool(true));
                map.insert("pivot".into(), st("handle.center"));
            }
        }
        "mesh-polish" => {
            map.entry("output".into())
                .or_insert_with(|| st("polished.glb"));
            if !minimal {
                map.insert("mode".into(), st("edge_bevel"));
                map.insert("angle_deg".into(), J::Num(45.0));
                map.insert("bevel_radius".into(), J::Num(0.004));
                map.insert("segments".into(), num(2));
            }
        }
        "mesh-qa" => {
            if !minimal {
                map.insert("stage".into(), num(3));
                map.insert("style".into(), st("hard_surface"));
                map.insert("compact".into(), J::Bool(true));
            }
        }
        "inspect" => {
            if !minimal {
                map.insert("compact".into(), J::Bool(true));
            }
        }
        "retopo" => {
            map.entry("output".into())
                .or_insert_with(|| st("lowpoly.glb"));
            if !minimal {
                map.insert("mode".into(), st("skin_aware"));
                map.insert("ratio".into(), J::Num(0.75));
                map.insert("unwrap_uv".into(), J::Bool(true));
            }
        }
        "bake-maps" => {
            map.entry("high".into()).or_insert_with(|| st("high.glb"));
            map.entry("low".into()).or_insert_with(|| st("low.glb"));
            map.entry("output".into())
                .or_insert_with(|| st("baked.glb"));
            if !minimal {
                map.insert(
                    "maps".into(),
                    arr([
                        st("base_color"),
                        st("normal"),
                        st("ao"),
                        st("curvature"),
                        st("cavity"),
                    ]),
                );
                map.insert("size".into(), num(512));
                map.insert("export_pngs".into(), J::Bool(true));
            }
        }
        "clip-edit" => {
            if !minimal {
                map.insert("source_clip".into(), st("Idle"));
                map.insert(
                    "append_clips".into(),
                    arr([obj([
                        ("clip", st("Walk")),
                        ("transition_mode", st("inertialize")),
                        ("transition_frames", num(8)),
                    ])]),
                );
                map.insert(
                    "additive_layers".into(),
                    arr([obj([("clip", st("Sway")), ("weight", J::Num(1.0))])]),
                );
            }
        }
        "shot" => {
            map.entry("model".into()).or_insert_with(|| st("actor.glb"));
            map.entry("output".into()).or_insert_with(|| st("shot.png"));
            map.entry("frame".into()).or_insert_with(|| num(0));
            if !minimal {
                map.insert("look_preset".into(), st("cinematic_agx"));
                map.insert("width".into(), num(960));
                map.insert("height".into(), num(540));
                map.insert("quality".into(), st("balanced"));
            }
        }
        "framing-qa" => {
            map.entry("model".into()).or_insert_with(|| st("actor.glb"));
            map.entry("camera".into()).or_insert_with(|| {
                obj([
                    ("pos", nums([0.8, 1.2, 2.4])),
                    ("target", nums([0.0, 0.9, 0.0])),
                    ("fov_deg", J::Num(35.0)),
                ])
            });
        }
        "start" => {
            map.entry("output".into())
                .or_insert_with(|| st("start_views.png"));
            if !minimal {
                map.insert("look_preset".into(), st("modeling_catchlight"));
                map.insert(
                    "passes".into(),
                    arr([st("rgb"), st("zebra"), st("curvature")]),
                );
            }
        }
        "compare" => {
            map.entry("output".into())
                .or_insert_with(|| st("compare.mp4"));
            if !minimal {
                map.insert("quality".into(), st("balanced"));
            }
        }
        "sheet" => {
            map.entry("output".into())
                .or_insert_with(|| st("sheet.png"));
            if !minimal {
                map.insert("columns".into(), num(4));
            }
        }
        "shell" => {
            map.entry("model".into()).or_insert_with(|| st("actor.glb"));
            if !minimal {
                map.insert("preset".into(), st("fur"));
                map.insert("fast".into(), J::Bool(true));
                map.insert("output".into(), st("shell_diagnostic_grid.png"));
            }
        }
        "motion-sheet" => {
            map.entry("output".into())
                .or_insert_with(|| st("motion_sheet.png"));
            if !minimal {
                map.insert("size".into(), num(800));
            }
        }
        "edit" => {
            map.entry("output".into())
                .or_insert_with(|| st("cutscene.mp4"));
        }
        "batch" => {
            map.insert("root_dir".into(), st("results"));
        }
        _ => {}
    }
    Ok(J::Obj(map))
}

fn workflow_names() -> impl Iterator<Item = &'static str> {
    DOMAINS.iter().flat_map(|d| d.workflows.iter().copied())
}

/// Curated workflow templates keyed by name; `DOMAINS[].workflows` sets the listing order.
fn workflows() -> &'static J {
    static WORKFLOWS: OnceLock<J> = OnceLock::new();
    WORKFLOWS.get_or_init(|| {
        parse(include_bytes!("templates/workflows.json"))
            .expect("embedded templates/workflows.json must parse")
    })
}

/// Generates ready-to-edit JSON templates for curated workflows or any of the 41 ops.
pub fn template(name: Option<&str>, minimal: bool) -> R<J> {
    let target = name.unwrap_or("list");
    if target == "list" {
        let mut by_dom = BTreeMap::new();
        for d in DOMAINS {
            by_dom.insert(d.id.to_owned(), arr(domain_ops(d.id).map(st)));
        }
        return Ok(obj([
            ("workflows", arr(workflow_names().map(st))),
            ("ops_by_domain", J::Obj(by_dom)),
            (
                "hint",
                st("Run: formframe tool template <op|workflow> [--minimal] --json"),
            ),
        ]));
    }
    let example = &schema()["x-cli"]["examples"][target];
    if minimal && target == "retopo_bake" && *example != J::Null {
        return Ok(example.clone());
    }
    if let wf @ J::Obj(_) = &workflows()[target] {
        let mut wf = wf.clone();
        // --minimal drops master_modeling's two preview renders.
        if minimal
            && target == "master_modeling"
            && let J::Arr(actions) = &mut wf["actions"]
            && let J::Arr(steps) = &mut actions[0]["steps"]
        {
            steps.retain(|s| !matches!(s["id"].s(), Ok("diag_catchlight" | "beauty")));
        }
        return Ok(wf);
    }
    if crate::ops::lookup(target)
        .as_ref()
        .and_then(domain_of)
        .is_some()
    {
        return op_template(target, minimal);
    }
    let all_cands: Vec<&str> = workflow_names()
        .chain(crate::ops::OPS.iter().map(|d| d.name))
        .collect();
    let mut msg =
        format!("unknown op or workflow '{target}'; run: formframe tool template list --json");
    if let Some(sugg) = suggest_closest(target, all_cands) {
        msg.push_str(&format!("; did you mean '{sugg}'?"));
    }
    fail(&msg)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_no_dangling_refs(val: &J, defs: &BTreeMap<String, J>) {
        let mut refs = BTreeSet::new();
        collect_refs(val, &mut refs);
        for r in refs {
            assert!(
                defs.contains_key(&r),
                "dangling $ref '#/$defs/{r}' missing from shaken $defs"
            );
        }
    }

    #[test]
    fn every_schema_op_belongs_to_exactly_one_domain() {
        let s = schema();
        let schema_ops: BTreeSet<&str> = s["$defs"]
            .obj()
            .unwrap()
            .keys()
            .filter_map(|k| k.strip_prefix("op_"))
            .collect();

        let mut assigned_ops = BTreeSet::new();
        for d in DOMAINS {
            for op in domain_ops(d.id) {
                assert!(
                    assigned_ops.insert(op),
                    "op '{op}' assigned to multiple domains"
                );
            }
        }
        assert_eq!(
            assigned_ops, schema_ops,
            "DOMAINS must partition the exact schema operations"
        );
    }

    #[test]
    fn describe_op_tree_shakes_defs_with_zero_dangling_refs() {
        let full_len = schema().dump().len();
        assert!(
            full_len > 100_000,
            "expected minified schema > 100KB, got {full_len}"
        );

        for (op, fields, max_bytes) in [
            ("mesh-polish", None, 15_000usize),
            ("bake-maps", None, 15_000usize),
            (
                "shot",
                Some(vec![
                    "look_preset".into(),
                    "camera".into(),
                    "terrain".into(),
                ]),
                20_000usize,
            ),
            ("batch", None, 120_000usize),
        ] {
            let desc = describe_op(op, fields.as_deref(), true).unwrap();
            let dumped = desc.dump();
            assert!(
                dumped.len() < max_bytes,
                "describe_op({op}) too large: {} >= {max_bytes}",
                dumped.len()
            );
            let defs = desc["$defs"].obj().unwrap();
            assert_no_dangling_refs(&desc["schema"], defs);
            if desc["result_schema"] != J::Null {
                assert_no_dangling_refs(&desc["result_schema"], defs);
            }
            for v in defs.values() {
                assert_no_dangling_refs(v, defs);
            }
        }
    }

    #[test]
    fn every_op_and_workflow_template_passes_validation() {
        for d in DOMAINS {
            for op in domain_ops(d.id) {
                for minimal in [true, false] {
                    let tpl = template(Some(op), minimal).unwrap();
                    crate::validate::request_template(&tpl).unwrap_or_else(|e| {
                        panic!(
                            "op template '{op}' (minimal={minimal}) failed validation: {e}\n{}",
                            tpl.dump()
                        )
                    });
                }
            }
        }
        for wf in workflow_names() {
            for minimal in [true, false] {
                let tpl = template(Some(wf), minimal).unwrap();
                crate::validate::request_template(&tpl).unwrap_or_else(|e| {
                    panic!(
                        "workflow template '{wf}' (minimal={minimal}) failed validation: {e}\n{}",
                        tpl.dump()
                    )
                });
            }
        }
    }

    #[test]
    fn workflow_data_holds_exactly_the_domain_workflows() {
        let data: BTreeSet<&str> = workflows()
            .obj()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(data, workflow_names().collect::<BTreeSet<_>>());
    }
}
