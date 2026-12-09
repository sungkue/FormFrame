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
    ops: &'static [&'static str],
    invariants: &'static [&'static str],
    pipelines: &'static [&'static str],
    workflows: &'static [&'static str],
}

const DOMAINS: &[DomainSpec] = &[
    DomainSpec {
        id: "modeling",
        title: "Procedural Modeling, Polish, Retopo, Bake & Sculptural QA",
        summary: "Forma CSG/loft modeling, edge_bevel/sdf_fillet polish, skin-aware retopo, PBR/edge-wear map baking, prop assembly, and quantitative mesh/silhouette QA gates.",
        doc: "docs/ai/modeling.md",
        ops: &[
            "forma",
            "mesh-polish",
            "retopo",
            "bake-maps",
            "assemble",
            "mesh-qa",
            "shape-diff",
        ],
        invariants: &[
            "Forma is Z-up; GLB export converts to Y-up (x_gltf, y_gltf, z_gltf) = (x_forma, z_forma, -y_forma).",
            "Use compact: true (--compact) on forma and mesh-qa to keep clean results concise.",
            "mesh-qa / shape-diff never mutate geometry silently (report metrics, spans, and suggested_patches only).",
            "Follow 5-stage master gate: forma -> mesh-qa(1..2) -> mesh-polish -> mesh-qa(3) -> retopo(only_if_pass) -> bake-maps -> mesh-qa(4).",
            "mesh-polish: simplify_target_ratio or simplify_max_tris, max_geometric_error, lock_borders, preserve_uv_seams, optimize_vertex_cache.",
        ],
        pipelines: &[
            "forma -> mesh-qa(stage:3) -> mesh-polish -> mesh-qa(stage:3) -> retopo(unwrap_uv:true) -> bake-maps(curvature,cavity,edge_wear) -> mesh-qa(stage:4)",
            "forma -> shape-diff(reference) -> assemble(attach)",
        ],
        workflows: &["master_modeling", "retopo_bake"],
    },
    DomainSpec {
        id: "rigging",
        title: "Auto-Rigging, Geodesic Skinning & Model Inspection",
        summary: "Automatic humanoid/quadruped skeleton generation, voxel geodesic LBS skinning, declarative weight editing, extreme-angle rig QA, and compact GLB inspection.",
        doc: "docs/ai/rigging.md",
        ops: &["rig", "inspect"],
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
        ops: &[
            "sync-check",
            "triangulate",
            "contact-detect",
            "mirror-fix",
            "game-timing",
            "retarget",
            "align",
            "root-motion",
            "clip-edit",
            "calibrate-camera",
            "silhouette-fit",
            "sample",
            "undo",
        ],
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
        ops: &[
            "shot",
            "start",
            "sheet",
            "motion-sheet",
            "compare",
            "trails",
            "shell",
        ],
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
        ops: &["edit", "framing-qa", "beat-detect", "reference", "overlay"],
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
        ops: &[
            "batch",
            "score",
            "diff",
            "job-status",
            "job-wait",
            "job-cancel",
            "job-list",
        ],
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
                if !one_of.iter().any(|item| item["$ref"].s().ok() == Some(ref_str.as_str())) {
                    one_of.push(obj([("$ref", st(&ref_str))]));
                }
            }
        }
    }
    merged.dump()
}

fn find_domain(id: &str) -> Option<&'static DomainSpec> {
    DOMAINS.iter().find(|d| d.id == id)
}

fn domain_of_op(op: &str) -> Option<&'static DomainSpec> {
    if let Some(d) = DOMAINS.iter().find(|d| d.ops.contains(&op)) {
        return Some(d);
    }
    if let Some(reg) = crate::ext::current()
        && let Some(h) = reg.find_op(op)
    {
        return find_domain(h.spec().domain);
    }
    None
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

/// L1 discovery: compact overview of all 6 domains, 40 ops, and 3-tier commands.
pub fn index() -> R<J> {
    let s = schema();
    let reg = crate::ext::current();
    let ext_ops: Vec<crate::ext::CustomOpSpec> = reg
        .as_ref()
        .map(|r| r.ops().iter().map(|h| h.spec()).collect())
        .unwrap_or_default();
    let total_ops = DOMAINS.iter().map(|d| d.ops.len()).sum::<usize>() + ext_ops.len();
    let domains = DOMAINS.iter().map(|d| {
        let mut ops: Vec<J> = d.ops.iter().map(|op| st(op)).collect();
        for eo in &ext_ops {
            if eo.domain == d.id && !d.ops.contains(&eo.op) {
                ops.push(st(eo.op));
            }
        }
        let op_count = ops.len();
        obj([
            ("id", st(d.id)),
            ("title", st(d.title)),
            ("summary", st(d.summary)),
            ("op_count", num(op_count)),
            ("ops", arr(ops)),
            ("doc", st(d.doc)),
            ("workflows", arr(d.workflows.iter().map(|w| st(w)))),
            (
                "next",
                st(&format!("formframe tool domain {} --json", d.id)),
            ),
        ])
    });
    let quick_routing = [
        (
            "Procedural sword/prop + 5-stage polish/bake QA",
            "modeling",
            "master_modeling",
        ),
        (
            "High-poly to UV low-poly + PBR texture bake",
            "modeling",
            "retopo_bake",
        ),
        (
            "Static GLB auto-skeleton + geodesic skinning",
            "rigging",
            "auto_rig_and_inspect",
        ),
        (
            "2D multiview tracks -> 3D clip retarget + score",
            "motion",
            "multiview_mocap",
        ),
        (
            "Markerless video -> 3D silhouette capture",
            "motion",
            "silhouette_mocap",
        ),
        (
            "PBR/cine_*/terrain/clouds CPU or GPU render",
            "lookdev",
            "cinematic_shot",
        ),
        (
            "Weapon trails, particles, hitstop & ink VFX",
            "lookdev",
            "vfx_action_shot",
        ),
        (
            "Beat detection -> framing QA -> multi-shot edit",
            "cinematic",
            "beat_sync_cutscene",
        ),
        (
            "Conditional async batch DAG with job-wait",
            "pipeline",
            "async_qa_gated_batch",
        ),
    ]
    .into_iter()
    .map(|(intent, dom, tpl)| {
        obj([
            ("intent", st(intent)),
            ("domain", st(dom)),
            ("template", st(tpl)),
        ])
    });
    Ok(obj([
        ("version", s["version"].clone()),
        ("total_ops", num(total_ops)),
        (
            "protocol",
            arr([
                st("L1: formframe tool index --json"),
                st("L2: formframe tool domain <domain> --json (or read docs/ai/<domain>.md)"),
                st("L3: formframe tool describe --op <op> [--fields a,b] [--with-result] --json"),
                st("Template: formframe tool template <op|workflow> [--minimal] --json"),
                st(
                    "Full legacy dump (only if external tooling requires): formframe tool describe --json",
                ),
            ]),
        ),
        ("domains", arr(domains)),
        ("quick_routing", arr(quick_routing)),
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
    let mut ops_arr: Vec<J> = spec.ops.iter().map(|&op| {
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
    }).collect();
    if let Some(reg) = crate::ext::current() {
        for h in reg.ops() {
            let cs = h.spec();
            if cs.domain != id || spec.ops.contains(&cs.op) {
                continue;
            }
            let op_def = &cs.schema;
            let desc = op_def["description"].s().unwrap_or(cs.summary);
            let required = op_def["required"].list().unwrap_or(&[]);
            let key_fields: Vec<J> = op_def["properties"]
                .obj()
                .map(|m| m.keys().filter(|k| k.as_str() != "op").map(|k| st(k)).collect())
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
                    st(&format!("formframe tool template {} --minimal --json", cs.op)),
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
    for f in fields {
        if !props.contains_key(f.as_str()) {
            let mut msg = format!("{op}: unknown field '{f}' in --fields");
            if let Some(sugg) = suggest_closest(f, valid_keys.iter().map(String::as_str)) {
                msg.push_str(&format!("; did you mean '{sugg}'?"));
            }
            return fail(&msg);
        }
    }
    let wanted: BTreeSet<&str> = fields.iter().map(String::as_str).collect();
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
    let reg = crate::ext::current();
    let custom_spec = reg.as_ref().and_then(|r| r.find_op(op)).map(|h| h.spec());
    let op_key = format!("op_{op}");
    let raw_op = match (all_defs.get(&op_key), custom_spec.as_ref()) {
        (Some(v), _) => v.clone(),
        (None, Some(cs)) => cs.schema.clone(),
        (None, None) => {
            let mut all_ops: Vec<String> = all_defs
                .keys()
                .filter_map(|k| k.strip_prefix("op_").map(str::to_owned))
                .collect();
            if let Some(r) = reg.as_ref() {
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
        all_defs
            .get(&res_key)
            .cloned()
            .or_else(|| custom_spec.and_then(|cs| cs.result_schema))
    } else {
        None
    };
    let mut roots: Vec<&J> = vec![&op_spec];
    if let Some(ref rs) = res_spec {
        roots.push(rs);
    }
    let minimal_defs = shake_defs(&roots, all_defs);
    let dom = domain_of_op(op);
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

/// Tree-shaken JSON Schema slice covering all ops in a domain.
pub fn describe_domain(id: &str, with_result: bool) -> R<J> {
    let Some(spec) = find_domain(id) else {
        return domain(id); // reuse exact error formatting
    };
    let s = schema();
    let all_defs = s["$defs"].obj()?;
    let mut root_keys = Vec::new();
    let mut op_refs = Vec::new();
    for &op in spec.ops {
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
            if cs.domain == spec.id && !spec.ops.contains(&cs.op) {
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
        "forma" => {
            map.insert(
                "args".into(),
                arr([st("eval"), st("--strict"), st("--scene"), st("-")]),
            );
            map.insert(
                "stdin".into(),
                st("prop = box(0.2, 0.2, 0.2) | align_z0(0.0)"),
            );
            if !minimal {
                map.insert("compact".into(), J::Bool(true));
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

fn workflow_names() -> &'static [&'static str] {
    &[
        "master_modeling",
        "retopo_bake",
        "auto_rig_and_inspect",
        "multiview_mocap",
        "silhouette_mocap",
        "cinematic_shot",
        "vfx_action_shot",
        "vfx_slash",
        "vfx_water_wave",
        "vfx_explosion",
        "vfx_beam",
        "vfx_aura",
        "beat_sync_cutscene",
        "async_qa_gated_batch",
    ]
}

fn workflow_template(name: &str, minimal: bool) -> R<Option<J>> {
    let s = schema();
    let tpl = match name {
        "master_modeling" => {
            let step_inspect = obj([
                ("id", st("raw_forma")),
                ("op", st("forma")),
                (
                    "args",
                    arr([st("eval"), st("--strict"), st("--scene"), st("-")]),
                ),
                ("compact", J::Bool(true)),
                (
                    "stdin",
                    st(
                        "hilt = cyl(0.022, 0.16, segs=16) | align_z0(0.0)\nblade = box(0.056, 0.016, 0.72) | align_z0(0.16)",
                    ),
                ),
            ]);
            let step_polish = obj([
                ("id", st("polished")),
                ("op", st("mesh-polish")),
                ("model", st("@raw_forma")),
                ("mode", st("edge_bevel")),
                ("angle_deg", J::Num(45.0)),
                ("bevel_radius", J::Num(0.003)),
                ("segments", num(2)),
            ]);
            let step_qa3 = obj([
                ("id", st("qa_stage3")),
                ("op", st("mesh-qa")),
                ("model", st("@polished")),
                ("stage", num(3)),
                ("style", st("hard_surface")),
                ("compact", J::Bool(true)),
            ]);
            let step_retopo = obj([
                ("id", st("lowpoly")),
                ("op", st("retopo")),
                ("model", st("@polished")),
                ("mode", st("skin_aware")),
                ("ratio", J::Num(0.85)),
                ("crease_angle_deg", J::Num(20.0)),
                ("smooth_iters", num(0)),
                ("unwrap_uv", J::Bool(true)),
                ("only_if_pass", st("@qa_stage3")),
            ]);
            let step_bake = obj([
                ("id", st("baked")),
                ("op", st("bake-maps")),
                ("high", st("@polished")),
                ("low", st("@lowpoly")),
                (
                    "maps",
                    arr([
                        st("base_color"),
                        st("normal"),
                        st("ao"),
                        st("curvature"),
                        st("cavity"),
                    ]),
                ),
                ("size", num(512)),
                ("export_pngs", J::Bool(true)),
            ]);
            let step_qa4 = obj([
                ("id", st("qa_stage4")),
                ("op", st("mesh-qa")),
                ("model", st("@baked")),
                ("stage", num(4)),
                ("style", st("hard_surface")),
            ]);
            let steps = if minimal {
                arr([
                    step_inspect,
                    step_polish,
                    step_qa3,
                    step_retopo,
                    step_bake,
                    step_qa4,
                ])
            } else {
                let step_diag = obj([
                    ("id", st("diag_catchlight")),
                    ("op", st("shot")),
                    ("model", st("@polished")),
                    ("frame", num(0)),
                    ("look_preset", st("modeling_catchlight")),
                    ("passes", arr([st("rgb"), st("zebra"), st("curvature")])),
                    ("width", num(960)),
                    ("height", num(540)),
                ]);
                let step_beauty = obj([
                    ("id", st("beauty")),
                    ("op", st("shot")),
                    ("model", st("@baked")),
                    ("frame", num(0)),
                    ("look_preset", st("cinematic_agx")),
                    ("width", num(960)),
                    ("height", num(540)),
                ]);
                arr([
                    step_inspect,
                    step_polish,
                    step_qa3,
                    step_retopo,
                    step_bake,
                    step_qa4,
                    step_diag,
                    step_beauty,
                ])
            };
            obj([
                ("op", st("batch")),
                ("root_dir", st("results/master_modeling")),
                (
                    "actions",
                    arr([obj([
                        ("name", st("hero_prop")),
                        ("version", st("v1")),
                        ("steps", steps),
                    ])]),
                ),
            ])
        }
        "retopo_bake" => {
            if minimal && s["x-cli"]["examples"]["retopo_bake"] != J::Null {
                s["x-cli"]["examples"]["retopo_bake"].clone()
            } else {
                obj([
                    ("op", st("batch")),
                    ("root_dir", st("results/retopo_bake")),
                    (
                        "actions",
                        arr([obj([
                            ("name", st("asset")),
                            ("version", st("v1")),
                            (
                                "steps",
                                arr([
                                    obj([
                                        ("id", st("low")),
                                        ("op", st("retopo")),
                                        ("model", st("high.glb")),
                                        ("mode", st("skin_aware")),
                                        ("ratio", J::Num(0.75)),
                                        ("unwrap_uv", J::Bool(true)),
                                    ]),
                                    obj([
                                        ("id", st("baked")),
                                        ("op", st("bake-maps")),
                                        ("high", st("high.glb")),
                                        ("low", st("@low")),
                                        (
                                            "maps",
                                            arr([
                                                st("base_color"),
                                                st("normal"),
                                                st("ao"),
                                                st("curvature"),
                                                st("cavity"),
                                            ]),
                                        ),
                                        ("size", num(512)),
                                        ("export_pngs", J::Bool(true)),
                                    ]),
                                ]),
                            ),
                        ])]),
                    ),
                ])
            }
        }
        "auto_rig_and_inspect" => obj([
            ("op", st("batch")),
            ("root_dir", st("results/rigging")),
            (
                "actions",
                arr([obj([
                    ("name", st("character")),
                    ("version", st("v1")),
                    (
                        "steps",
                        arr([
                            obj([
                                ("id", st("check_in")),
                                ("op", st("inspect")),
                                ("model", st("character.glb")),
                                ("compact", J::Bool(true)),
                            ]),
                            obj([
                                ("id", st("rigged")),
                                ("op", st("rig")),
                                ("model", st("character.glb")),
                                ("mode", st("auto")),
                                ("skeleton", st("humanoid")),
                                ("binding", st("geodesic")),
                                ("rig_qa", J::Bool(true)),
                            ]),
                            obj([
                                ("id", st("check_out")),
                                ("op", st("inspect")),
                                ("model", st("@rigged")),
                                ("compact", J::Bool(true)),
                            ]),
                        ]),
                    ),
                ])]),
            ),
        ]),
        "multiview_mocap" => obj([
            ("op", st("batch")),
            ("root_dir", st("results/mocap")),
            (
                "actions",
                arr([obj([
                    ("name", st("action")),
                    ("version", st("v1")),
                    (
                        "steps",
                        arr([
                            obj([
                                ("id", st("tri")),
                                ("op", st("triangulate")),
                                ("cameras", st("cameras.json")),
                                (
                                    "views",
                                    obj([
                                        ("front", st("front_2d.npz")),
                                        ("side", st("side_2d.npz")),
                                    ]),
                                ),
                                ("fps", num(30)),
                            ]),
                            obj([
                                ("id", st("contacts")),
                                ("op", st("contact-detect")),
                                ("tracks", st("@tri")),
                            ]),
                            obj([
                                ("id", st("clip")),
                                ("op", st("retarget")),
                                ("model", st("character.glb")),
                                ("tracks", st("@contacts")),
                            ]),
                            obj([
                                ("id", st("qa")),
                                ("op", st("score")),
                                ("model", st("@clip")),
                                ("config", st("qa_config.json")),
                                ("thresholds", st("thresholds.json")),
                            ]),
                        ]),
                    ),
                ])]),
            ),
        ]),
        "silhouette_mocap" => obj([
            ("op", st("batch")),
            ("root_dir", st("results/silhouette_mocap")),
            (
                "actions",
                arr([obj([
                    ("name", st("capture")),
                    ("version", st("v1")),
                    (
                        "steps",
                        arr([
                            obj([
                                ("id", st("cam")),
                                ("op", st("calibrate-camera")),
                                ("model", st("character.glb")),
                                ("video", st("multiview.mp4")),
                                ("cameras", st("cameras.json")),
                            ]),
                            obj([
                                ("id", st("clip")),
                                ("op", st("silhouette-fit")),
                                ("model", st("character.glb")),
                                ("video", st("multiview.mp4")),
                                ("cameras", st("@cam.cameras")),
                                ("from_video", J::Bool(true)),
                                ("use_hull", J::Bool(true)),
                            ]),
                            obj([
                                ("id", st("phys")),
                                ("op", st("clip-edit")),
                                ("model", st("@clip")),
                                ("bake_physics", J::Bool(true)),
                            ]),
                        ]),
                    ),
                ])]),
            ),
        ]),
        "cinematic_shot" => obj([
            ("op", st("shot")),
            ("model", st("character.glb")),
            ("clip", st("@rest")),
            ("frame", num(0)),
            ("renderer", st("auto")),
            ("look_preset", st("cine_golden_hour")),
            ("width", num(960)),
            ("height", num(540)),
            ("quality", st("high")),
            ("output", st("cine_shot.png")),
        ]),
        "vfx_action_shot" => obj([
            ("op", st("shot")),
            ("model", st("warrior.glb")),
            ("clip", st("slash")),
            ("renderer", st("auto")),
            ("look_preset", st("ink_wash_drama")),
            ("width", num(960)),
            ("height", num(540)),
            ("fps", num(30)),
            ("start_frame", num(0)),
            ("end_frame", num(48)),
            (
                "vfx_trails",
                arr([obj([
                    ("from_bone", st("WeaponBase")),
                    ("to_bone", st("WeaponTip")),
                    ("color", nums([0.95, 0.25, 0.15])),
                    ("intensity", J::Num(3.5)),
                    ("trail_s", J::Num(0.18)),
                ])]),
            ),
            (
                "ribbon_trails",
                arr([obj([
                    ("bone", st("WeaponBase")),
                    ("to_bone", st("WeaponTip")),
                    ("subdivisions", num(4)),
                ])]),
            ),
            ("output", st("action_vfx.mp4")),
        ]),
        "vfx_slash" => obj([
            ("op", st("shot")),
            ("model", st("warrior.glb")),
            ("clip", st("slash")),
            ("renderer", st("auto")),
            ("look_preset", st("ink_wash_drama")),
            ("tonemap_mode", st("agx")),
            (
                "bloom",
                obj([
                    ("threshold", J::Num(1.05)),
                    ("intensity", J::Num(0.45)),
                    ("radius", num(12)),
                ]),
            ),
            ("width", num(960)),
            ("height", num(540)),
            ("fps", num(30)),
            ("start_frame", num(0)),
            ("end_frame", num(48)),
            (
                "material_keys",
                arr([
                    obj([
                        ("frame", num(0)),
                        ("match", st("*Blade*")),
                        ("emissive", nums([0.0, 0.0, 0.0])),
                    ]),
                    obj([
                        ("frame", num(4)),
                        ("match", st("*Blade*")),
                        ("emissive", nums([0.35, 0.7, 1.0])),
                    ]),
                    obj([
                        ("frame", num(14)),
                        ("match", st("*Blade*")),
                        ("emissive", nums([0.0, 0.0, 0.0])),
                    ]),
                ]),
            ),
            (
                "point_lights",
                arr([obj([
                    ("id", st("hit_flash")),
                    ("pos", nums([0.6, 1.2, 0.4])),
                    ("color", nums([0.5, 0.85, 1.0])),
                    ("intensity", J::Num(0.0)),
                    ("range", J::Num(4.5)),
                ])]),
            ),
            (
                "light_keys",
                arr([
                    obj([
                        ("frame", num(5)),
                        (
                            "point_lights",
                            arr([obj([("id", st("hit_flash")), ("intensity", J::Num(0.0))])]),
                        ),
                    ]),
                    obj([
                        ("frame", num(7)),
                        (
                            "point_lights",
                            arr([obj([("id", st("hit_flash")), ("intensity", J::Num(3.0))])]),
                        ),
                    ]),
                    obj([
                        ("frame", num(12)),
                        (
                            "point_lights",
                            arr([obj([("id", st("hit_flash")), ("intensity", J::Num(0.0))])]),
                        ),
                    ]),
                ]),
            ),
            (
                "vfx_trails",
                arr([obj([
                    ("from_bone", st("WeaponBase")),
                    ("to_bone", st("WeaponTip")),
                    ("t0", J::Num(0.14)),
                    ("t1", J::Num(0.32)),
                    ("trail_s", J::Num(0.18)),
                    ("color", nums([0.35, 0.8, 1.0])),
                    ("tip_color", nums([0.95, 0.98, 1.0])),
                    ("edge_color", nums([0.05, 0.25, 0.65])),
                    ("noise", J::Num(0.25)),
                    ("intensity", J::Num(3.2)),
                    ("blend", st("alpha")),
                ])]),
            ),
            (
                "ghost_trail",
                arr([obj([
                    ("actor", num(0)),
                    ("t0", J::Num(0.14)),
                    ("t1", J::Num(0.34)),
                    ("step_frames", num(3)),
                    ("count", num(4)),
                    ("tint", nums([0.25, 0.65, 1.0])),
                    ("opacity", J::Num(0.4)),
                    ("blend", st("alpha")),
                ])]),
            ),
            (
                "vfx_particles",
                arr([
                    obj([
                        ("kind", st("sparks")),
                        (
                            "attach",
                            obj([("actor", num(0)), ("bone", st("WeaponTip"))]),
                        ),
                        ("trigger", obj([("kind", st("on_hitstop"))])),
                        ("count", num(28)),
                        ("life_s", J::Num(0.45)),
                        ("size", nums([0.02, 0.05])),
                        ("gravity", J::Num(9.0)),
                        (
                            "color",
                            arr([nums([1.0, 0.95, 0.8]), nums([0.2, 0.65, 1.0])]),
                        ),
                        ("intensity", J::Num(3.0)),
                        ("alpha_erosion", J::Num(0.35)),
                        ("blend", st("alpha")),
                    ]),
                    obj([
                        ("kind", st("decal")),
                        ("pos", nums([0.7, 0.02, 0.3])),
                        ("t0", J::Num(0.24)),
                        ("life_s", J::Num(1.4)),
                        ("size", nums([0.9, 1.1])),
                        ("soft_depth", J::Num(0.4)),
                        ("opacity", J::Num(0.55)),
                        ("blend", st("alpha")),
                    ]),
                ]),
            ),
            (
                "hitstops",
                arr([obj([("t", J::Num(0.22)), ("duration_s", J::Num(0.08))])]),
            ),
            (
                "impact_frames",
                arr([obj([
                    ("kind", st("impact_flash")),
                    ("t0", J::Num(0.22)),
                    ("duration_frames", num(2)),
                    ("mode", st("bw_silhouette")),
                    ("strength", J::Num(0.75)),
                ])]),
            ),
            (
                "shake",
                obj([
                    ("frame", num(7)),
                    ("duration_f", num(5)),
                    ("amplitude", J::Num(0.03)),
                ]),
            ),
            ("output", st("vfx_slash.mp4")),
        ]),
        "vfx_water_wave" => obj([
            ("op", st("shot")),
            ("model", st("warrior.glb")),
            ("clip", st("slash")),
            ("renderer", st("auto")),
            ("look_preset", st("stylized_cel")),
            ("tonemap_mode", st("agx")),
            (
                "bloom",
                obj([
                    ("threshold", J::Num(1.1)),
                    ("intensity", J::Num(0.4)),
                    ("radius", num(10)),
                ]),
            ),
            ("lens", obj([("motion_blur", J::Num(0.0))])),
            ("width", num(960)),
            ("height", num(540)),
            ("fps", num(30)),
            ("start_frame", num(0)),
            ("end_frame", num(54)),
            (
                "material_overrides",
                arr([obj([
                    ("match", st("*Floor*")),
                    ("shader", st("wet_concrete")),
                    ("roughness", J::Num(0.75)),
                ])]),
            ),
            (
                "material_keys",
                arr([
                    obj([
                        ("frame", num(0)),
                        ("match", st("*Blade*")),
                        ("emissive", nums([0.0, 0.0, 0.0])),
                    ]),
                    obj([
                        ("frame", num(5)),
                        ("match", st("*Blade*")),
                        ("emissive", nums([0.15, 0.65, 1.0])),
                    ]),
                    obj([
                        ("frame", num(15)),
                        ("match", st("*Blade*")),
                        ("emissive", nums([0.0, 0.0, 0.0])),
                    ]),
                    obj([
                        ("frame", num(7)),
                        ("match", st("*Floor*")),
                        ("roughness", J::Num(0.75)),
                    ]),
                    obj([
                        ("frame", num(11)),
                        ("match", st("*Floor*")),
                        ("roughness", J::Num(0.16)),
                    ]),
                ]),
            ),
            (
                "point_lights",
                arr([obj([
                    ("id", st("wave_glow")),
                    ("pos", nums([0.5, 0.9, 0.5])),
                    ("color", nums([0.2, 0.75, 1.0])),
                    ("intensity", J::Num(0.0)),
                    ("range", J::Num(5.0)),
                ])]),
            ),
            (
                "light_keys",
                arr([
                    obj([
                        ("frame", num(4)),
                        (
                            "point_lights",
                            arr([obj([("id", st("wave_glow")), ("intensity", J::Num(0.0))])]),
                        ),
                    ]),
                    obj([
                        ("frame", num(8)),
                        (
                            "point_lights",
                            arr([obj([("id", st("wave_glow")), ("intensity", J::Num(2.2))])]),
                        ),
                    ]),
                    obj([
                        ("frame", num(18)),
                        (
                            "point_lights",
                            arr([obj([("id", st("wave_glow")), ("intensity", J::Num(0.0))])]),
                        ),
                    ]),
                ]),
            ),
            (
                "vfx_trails",
                arr([obj([
                    ("from_bone", st("WeaponBase")),
                    ("to_bone", st("WeaponTip")),
                    ("t0", J::Num(0.16)),
                    ("t1", J::Num(0.38)),
                    ("trail_s", J::Num(0.24)),
                    ("color", nums([0.12, 0.65, 0.98])),
                    ("tip_color", nums([0.92, 0.98, 1.0])),
                    ("edge_color", nums([0.04, 0.22, 0.55])),
                    ("noise", J::Num(0.45)),
                    ("intensity", J::Num(2.8)),
                    ("opacity", J::Num(0.9)),
                    ("blend", st("alpha")),
                ])]),
            ),
            (
                "vfx_particles",
                arr([
                    obj([
                        ("kind", st("ink_puff")),
                        ("pos", nums([0.8, 0.85, 0.4])),
                        ("t0", J::Num(0.22)),
                        ("count", num(26)),
                        ("life_s", J::Num(0.55)),
                        ("size", nums([0.06, 0.16])),
                        ("gravity", J::Num(6.5)),
                        (
                            "color",
                            arr([nums([0.85, 0.96, 1.0]), nums([0.1, 0.45, 0.85])]),
                        ),
                        ("edge_color", nums([0.95, 0.99, 1.0])),
                        ("alpha_erosion", J::Num(0.55)),
                        ("soft_depth", J::Num(0.4)),
                        ("blend", st("alpha")),
                    ]),
                    obj([
                        ("kind", st("decal")),
                        ("pos", nums([0.8, 0.02, 0.4])),
                        ("t0", J::Num(0.28)),
                        ("life_s", J::Num(1.8)),
                        ("size", nums([1.1, 1.4])),
                        (
                            "color",
                            arr([nums([0.15, 0.5, 0.75]), nums([0.08, 0.28, 0.45])]),
                        ),
                        ("soft_depth", J::Num(0.5)),
                        ("opacity", J::Num(0.55)),
                        ("blend", st("alpha")),
                    ]),
                ]),
            ),
            (
                "hitstops",
                arr([obj([("t", J::Num(0.24)), ("duration_s", J::Num(0.06))])]),
            ),
            ("output", st("vfx_water_wave.mp4")),
        ]),
        "vfx_explosion" => obj([
            ("op", st("shot")),
            ("model", st("warrior.glb")),
            ("clip", st("rest")),
            ("renderer", st("auto")),
            ("look_preset", st("cine_golden_hour")),
            ("tonemap_mode", st("agx")),
            (
                "bloom",
                obj([
                    ("threshold", J::Num(1.0)),
                    ("intensity", J::Num(0.55)),
                    ("radius", num(14)),
                ]),
            ),
            ("width", num(960)),
            ("height", num(540)),
            ("fps", num(30)),
            ("start_frame", num(0)),
            ("end_frame", num(60)),
            (
                "point_lights",
                arr([obj([
                    ("id", st("blast_flash")),
                    ("pos", nums([0.0, 1.0, 0.5])),
                    ("color", nums([1.0, 0.65, 0.25])),
                    ("intensity", J::Num(0.0)),
                    ("range", J::Num(6.5)),
                ])]),
            ),
            (
                "light_keys",
                arr([
                    obj([
                        ("frame", num(2)),
                        (
                            "point_lights",
                            arr([obj([("id", st("blast_flash")), ("intensity", J::Num(0.0))])]),
                        ),
                    ]),
                    obj([
                        ("frame", num(3)),
                        (
                            "point_lights",
                            arr([obj([("id", st("blast_flash")), ("intensity", J::Num(4.2))])]),
                        ),
                    ]),
                    obj([
                        ("frame", num(12)),
                        (
                            "point_lights",
                            arr([obj([("id", st("blast_flash")), ("intensity", J::Num(0.0))])]),
                        ),
                    ]),
                ]),
            ),
            (
                "vfx_fluid_2d",
                arr([obj([
                    ("vel_n", num(48)),
                    ("gas_n", num(96)),
                    ("size_m", J::Num(6.0)),
                    ("center", nums([0.0, 0.5])),
                    ("floor_y", J::Num(0.0)),
                    ("rows", num(24)),
                    ("vorticity", J::Num(1.8)),
                    ("erode", J::Num(0.35)),
                    ("color", nums([0.18, 0.14, 0.14])),
                    ("opacity", J::Num(0.85)),
                    (
                        "vents",
                        arr([obj([
                            ("from", nums([0.0, 0.35, 0.5])),
                            ("to", nums([0.0, 1.35, 0.5])),
                            ("t0", J::Num(0.08)),
                            ("t1", J::Num(0.32)),
                            ("vel", nums([0.0, 2.2])),
                            ("dose", J::Num(1.5)),
                            ("radius", J::Num(0.55)),
                        ])]),
                    ),
                ])]),
            ),
            (
                "vfx_particles",
                arr([
                    obj([
                        ("kind", st("ring")),
                        ("pos", nums([0.0, 0.8, 0.5])),
                        ("t0", J::Num(0.1)),
                        ("life_s", J::Num(0.28)),
                        ("size", nums([0.25, 2.2])),
                        (
                            "color",
                            arr([nums([1.0, 0.95, 0.8]), nums([1.0, 0.45, 0.1])]),
                        ),
                        ("intensity", J::Num(3.4)),
                        ("blend", st("add")),
                    ]),
                    obj([
                        ("kind", st("sparks")),
                        ("pos", nums([0.0, 0.85, 0.5])),
                        ("t0", J::Num(0.1)),
                        ("count", num(42)),
                        ("life_s", J::Num(0.65)),
                        ("size", nums([0.02, 0.05])),
                        ("gravity", J::Num(11.0)),
                        (
                            "color",
                            arr([nums([1.0, 0.9, 0.6]), nums([1.0, 0.3, 0.05])]),
                        ),
                        ("intensity", J::Num(3.2)),
                        ("floor_mode", st("bounce")),
                    ]),
                    obj([
                        ("kind", st("decal")),
                        ("pos", nums([0.0, 0.02, 0.5])),
                        ("t0", J::Num(0.14)),
                        ("life_s", J::Num(2.0)),
                        ("size", nums([1.4, 1.6])),
                        (
                            "color",
                            arr([nums([0.18, 0.12, 0.1]), nums([0.06, 0.06, 0.06])]),
                        ),
                        ("soft_depth", J::Num(0.5)),
                        ("opacity", J::Num(0.65)),
                        ("blend", st("alpha")),
                    ]),
                ]),
            ),
            (
                "impact_frames",
                arr([obj([
                    ("kind", st("shockwave_warp")),
                    ("t0", J::Num(0.1)),
                    ("duration_frames", num(3)),
                    ("radius_start", J::Num(0.05)),
                    ("radius_end", J::Num(0.8)),
                    ("ring_width", J::Num(0.12)),
                    ("strength", J::Num(0.7)),
                ])]),
            ),
            (
                "shake",
                obj([
                    ("frame", num(3)),
                    ("duration_f", num(7)),
                    ("amplitude", J::Num(0.05)),
                ]),
            ),
            ("output", st("vfx_explosion.mp4")),
        ]),
        "vfx_beam" => obj([
            ("op", st("shot")),
            ("model", st("warrior.glb")),
            ("clip", st("cast")),
            ("renderer", st("auto")),
            ("look_preset", st("cine_anamorphic")),
            ("tonemap_mode", st("agx")),
            (
                "bloom",
                obj([
                    ("threshold", J::Num(1.1)),
                    ("intensity", J::Num(0.5)),
                    ("radius", num(12)),
                ]),
            ),
            ("width", num(960)),
            ("height", num(540)),
            ("fps", num(30)),
            ("start_frame", num(0)),
            ("end_frame", num(54)),
            (
                "point_lights",
                arr([obj([
                    ("id", st("beam_flash")),
                    ("pos", nums([0.4, 1.2, 0.8])),
                    ("color", nums([0.3, 0.85, 1.0])),
                    ("intensity", J::Num(0.0)),
                    ("range", J::Num(5.5)),
                ])]),
            ),
            (
                "light_keys",
                arr([
                    obj([
                        ("frame", num(1)),
                        (
                            "point_lights",
                            arr([obj([("id", st("beam_flash")), ("intensity", J::Num(0.0))])]),
                        ),
                    ]),
                    obj([
                        ("frame", num(6)),
                        (
                            "point_lights",
                            arr([obj([("id", st("beam_flash")), ("intensity", J::Num(1.2))])]),
                        ),
                    ]),
                    obj([
                        ("frame", num(8)),
                        (
                            "point_lights",
                            arr([obj([("id", st("beam_flash")), ("intensity", J::Num(3.2))])]),
                        ),
                    ]),
                    obj([
                        ("frame", num(22)),
                        (
                            "point_lights",
                            arr([obj([("id", st("beam_flash")), ("intensity", J::Num(0.0))])]),
                        ),
                    ]),
                ]),
            ),
            (
                "vfx_particles",
                arr([
                    obj([
                        ("kind", st("ring")),
                        ("pos", nums([0.3, 1.2, 0.4])),
                        ("t0", J::Num(0.05)),
                        ("life_s", J::Num(0.18)),
                        ("size", nums([0.9, 0.12])),
                        (
                            "color",
                            arr([nums([0.4, 0.9, 1.0]), nums([0.95, 0.98, 1.0])]),
                        ),
                        ("intensity", J::Num(2.6)),
                    ]),
                    obj([
                        ("kind", st("bolt")),
                        ("pos", nums([0.3, 1.2, 0.4])),
                        ("target", nums([2.8, 0.9, 0.4])),
                        ("t0", J::Num(0.22)),
                        ("life_s", J::Num(0.55)),
                        ("branches", num(3)),
                        ("jitter", J::Num(0.24)),
                        ("flicker_hz", num(24)),
                        ("taper_over_life", J::Num(0.45)),
                        (
                            "color",
                            arr([nums([0.95, 0.98, 1.0]), nums([0.2, 0.75, 1.0])]),
                        ),
                        ("intensity", J::Num(3.4)),
                    ]),
                    obj([
                        ("kind", st("sparks")),
                        ("pos", nums([2.8, 0.9, 0.4])),
                        ("t0", J::Num(0.24)),
                        ("count", num(28)),
                        ("life_s", J::Num(0.45)),
                        ("size", nums([0.02, 0.05])),
                        ("gravity", J::Num(9.0)),
                        (
                            "color",
                            arr([nums([0.9, 0.98, 1.0]), nums([0.25, 0.7, 1.0])]),
                        ),
                        ("intensity", J::Num(3.0)),
                    ]),
                ]),
            ),
            (
                "hitstops",
                arr([obj([("t", J::Num(0.22)), ("duration_s", J::Num(0.06))])]),
            ),
            (
                "shake",
                obj([
                    ("frame", num(7)),
                    ("duration_f", num(8)),
                    ("amplitude", J::Num(0.025)),
                ]),
            ),
            ("output", st("vfx_beam.mp4")),
        ]),
        "vfx_aura" => obj([
            ("op", st("shot")),
            ("model", st("warrior.glb")),
            ("clip", st("idle")),
            ("renderer", st("auto")),
            ("look_preset", st("cinematic_agx")),
            ("tonemap_mode", st("agx")),
            (
                "bloom",
                obj([
                    ("threshold", J::Num(1.1)),
                    ("intensity", J::Num(0.35)),
                    ("radius", num(10)),
                ]),
            ),
            ("width", num(960)),
            ("height", num(540)),
            ("fps", num(30)),
            ("start_frame", num(0)),
            ("end_frame", num(60)),
            (
                "material_keys",
                arr([
                    obj([
                        ("frame", num(0)),
                        ("match", st("*Body*")),
                        ("emissive", nums([0.05, 0.15, 0.25])),
                    ]),
                    obj([
                        ("frame", num(30)),
                        ("match", st("*Body*")),
                        ("emissive", nums([0.2, 0.45, 0.65])),
                    ]),
                    obj([
                        ("frame", num(60)),
                        ("match", st("*Body*")),
                        ("emissive", nums([0.05, 0.15, 0.25])),
                    ]),
                ]),
            ),
            (
                "point_lights",
                arr([obj([
                    ("id", st("aura_glow")),
                    ("pos", nums([0.0, 0.6, 0.0])),
                    ("color", nums([0.45, 0.85, 0.95])),
                    ("intensity", J::Num(0.9)),
                    ("range", J::Num(3.5)),
                ])]),
            ),
            (
                "light_keys",
                arr([
                    obj([
                        ("frame", num(0)),
                        (
                            "point_lights",
                            arr([obj([("id", st("aura_glow")), ("intensity", J::Num(0.9))])]),
                        ),
                    ]),
                    obj([
                        ("frame", num(30)),
                        (
                            "point_lights",
                            arr([obj([("id", st("aura_glow")), ("intensity", J::Num(1.6))])]),
                        ),
                    ]),
                    obj([
                        ("frame", num(60)),
                        (
                            "point_lights",
                            arr([obj([("id", st("aura_glow")), ("intensity", J::Num(0.9))])]),
                        ),
                    ]),
                ]),
            ),
            (
                "vfx_particles",
                arr([
                    obj([
                        ("kind", st("ring")),
                        ("pos", nums([0.0, 0.03, 0.0])),
                        ("t0", J::Num(0.0)),
                        ("life_s", J::Num(1.8)),
                        ("size", nums([0.8, 1.15])),
                        (
                            "color",
                            arr([nums([0.4, 0.85, 1.0]), nums([0.2, 0.5, 0.85])]),
                        ),
                        ("intensity", J::Num(1.6)),
                        ("soft_depth", J::Num(0.4)),
                        ("opacity", J::Num(0.65)),
                        ("blend", st("alpha")),
                    ]),
                    obj([
                        ("kind", st("embers")),
                        ("pos", nums([0.0, 0.15, 0.0])),
                        ("t0", J::Num(0.0)),
                        ("t1", J::Num(1.8)),
                        ("count", num(20)),
                        ("life_s", J::Num(1.2)),
                        ("size", nums([0.015, 0.04])),
                        ("gravity", J::Num(-1.1)),
                        (
                            "color",
                            arr([nums([0.7, 0.95, 1.0]), nums([0.25, 0.65, 1.0])]),
                        ),
                        ("intensity", J::Num(1.8)),
                        ("blend", st("alpha")),
                    ]),
                    obj([
                        ("kind", st("decal")),
                        ("pos", nums([0.0, 0.02, 0.0])),
                        ("t0", J::Num(0.05)),
                        ("life_s", J::Num(1.9)),
                        ("size", nums([1.0, 1.25])),
                        (
                            "color",
                            arr([nums([0.2, 0.55, 0.75]), nums([0.08, 0.25, 0.45])]),
                        ),
                        ("soft_depth", J::Num(0.5)),
                        ("opacity", J::Num(0.35)),
                        ("blend", st("alpha")),
                    ]),
                ]),
            ),
            ("output", st("vfx_aura.mp4")),
        ]),
        "beat_sync_cutscene" => obj([
            ("op", st("batch")),
            ("root_dir", st("results/cutscene")),
            (
                "actions",
                arr([obj([
                    ("name", st("trailer")),
                    ("version", st("v1")),
                    (
                        "steps",
                        arr([
                            obj([
                                ("id", st("beats")),
                                ("op", st("beat-detect")),
                                ("audio", st("bgm.wav")),
                                ("fps", num(30)),
                            ]),
                            obj([
                                ("id", st("qa_cam")),
                                ("op", st("framing-qa")),
                                ("model", st("character.glb")),
                                (
                                    "camera",
                                    obj([
                                        ("pos", nums([0.9, 1.3, 2.6])),
                                        ("target", nums([0.0, 0.9, 0.0])),
                                        ("fov_deg", J::Num(35.0)),
                                    ]),
                                ),
                            ]),
                            obj([
                                ("id", st("shot_a")),
                                ("op", st("shot")),
                                ("model", st("character.glb")),
                                ("look_preset", st("cine_anamorphic")),
                                ("only_if_pass", st("@qa_cam")),
                                ("start_frame", num(0)),
                                ("end_frame", num(30)),
                            ]),
                            obj([
                                ("id", st("final")),
                                ("op", st("edit")),
                                ("clips", arr([obj([("video", st("@shot_a"))])])),
                                (
                                    "audio_tracks",
                                    arr([obj([("audio", st("bgm.wav")), ("volume", J::Num(0.9))])]),
                                ),
                            ]),
                        ]),
                    ),
                ])]),
            ),
        ]),
        "async_qa_gated_batch" => obj([
            ("op", st("batch")),
            ("root_dir", st("results/async_job")),
            (
                "actions",
                arr([obj([
                    ("name", st("hero")),
                    ("version", st("v1")),
                    (
                        "steps",
                        arr([
                            obj([
                                ("id", st("qa")),
                                ("op", st("mesh-qa")),
                                ("model", st("actor.glb")),
                                ("stage", num(3)),
                                ("compact", J::Bool(true)),
                            ]),
                            obj([
                                ("id", st("render")),
                                ("op", st("shot")),
                                ("model", st("actor.glb")),
                                ("look_preset", st("cinematic_agx")),
                                ("only_if_pass", st("@qa")),
                                ("async", J::Bool(true)),
                                ("start_frame", num(0)),
                                ("end_frame", num(60)),
                            ]),
                        ]),
                    ),
                ])]),
            ),
        ]),
        _ => return Ok(None),
    };
    Ok(Some(tpl))
}

/// Generates ready-to-edit JSON templates for curated workflows or any of the 40 ops.
pub fn template(name: Option<&str>, minimal: bool) -> R<J> {
    let target = name.unwrap_or("list");
    if target == "list" {
        let mut by_dom = BTreeMap::new();
        for d in DOMAINS {
            by_dom.insert(d.id.to_owned(), arr(d.ops.iter().map(|o| st(o))));
        }
        return Ok(obj([
            ("workflows", arr(workflow_names().iter().map(|w| st(w)))),
            ("ops_by_domain", J::Obj(by_dom)),
            (
                "hint",
                st("Run: formframe tool template <op|workflow> [--minimal] --json"),
            ),
        ]));
    }
    if let Some(wf) = workflow_template(target, minimal)? {
        return Ok(wf);
    }
    if domain_of_op(target).is_some() {
        return op_template(target, minimal);
    }
    let all_cands: Vec<&str> = workflow_names()
        .iter()
        .copied()
        .chain(DOMAINS.iter().flat_map(|d| d.ops.iter().copied()))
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
        assert_eq!(schema_ops.len(), 41);

        let mut domain_ops = BTreeSet::new();
        for d in DOMAINS {
            for &op in d.ops {
                assert!(
                    domain_ops.insert(op),
                    "op '{op}' assigned to multiple domains"
                );
            }
        }
        assert_eq!(
            domain_ops, schema_ops,
            "DOMAINS must partition the exact 41 schema operations"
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
            for &op in d.ops {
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
        for &wf in workflow_names() {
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
}
