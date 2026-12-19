use crate::{R, fail, json::*};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, OnceLock},
};

struct DomainSpec {
    id: &'static str,
    title: &'static str,
    summary: &'static str,
    doc: &'static str,
    invariants: &'static [&'static str],
    workflows: &'static [&'static str],
}

const DIALOGUE_TEMPLATE: &str = "formframe tool template dialogue_scene --json";
const VFX_TEMPLATE: &str = "formframe tool template vfx_action_shot --json";

const DOMAINS: &[DomainSpec] = &[
    DomainSpec {
        id: "modeling",
        title: "Procedural Modeling, Polish, Retopo & Bake",
        summary: "make-model modeling, edge_bevel/sdf_fillet polish, skin-aware retopo, PBR/edge-wear map baking, prop assembly, plus mesh-qa / shape-diff inspection ops.",
        doc: "formframe make-model spec",
        invariants: &[
            "make-model is +Y up, +Z front, meters, the same axes as glTF and shot; no axis conversion. Script syntax: formframe make-model spec.",
            "mesh-qa / shape-diff report metrics and spans without mutating geometry; mesh-qa adds passed, gate, failed_checks and suggested_patches only with stage, a thresholds limit or output_mode gate; shape-diff adds passed only when thresholds names a limit or output_mode is gate (built-in limits silhouette_iou 0.90, contour_chamfer_px 4, aspect_ratio_err_pct 5, slice_width_err_pct 8 for the ones thresholds does not name).",
            "mesh-polish: simplify_target_ratio or simplify_max_tris, max_geometric_error, lock_borders, preserve_uv_seams, optimize_vertex_cache.",
        ],
        workflows: &["master_modeling", "retopo_bake"],
    },
    DomainSpec {
        id: "rigging",
        title: "Auto-Rigging, Geodesic Skinning & Model Inspection",
        summary: "Automatic humanoid/quadruped skeleton generation, voxel geodesic LBS skinning, declarative weight editing, and compact GLB inspection.",
        doc: "formframe tool template auto_rig_and_inspect --json",
        invariants: &[
            "inspect with compact: true returns a concise GLB summary (bones, clips, materials).",
            "rig mode=auto builds skeleton + geodesic skinning + twist_bones; mode=qa_only checks skin deformations without re-binding; rig_qa:true adds the check to mode=auto.",
        ],
        workflows: &["auto_rig_and_inspect"],
    },
    DomainSpec {
        id: "motion",
        title: "Multiview Triangulation, Mocap, Retargeting & Clip Editing",
        summary: "2D multiview sync check, triangulation, contact detection, retargeting, keypose synthesis, 120Hz secondary physics bake, camera calibration, silhouette fitting (from_video), and transactional undo.",
        doc: "formframe tool template gait_shot --json",
        invariants: &[
            "Bone and root names come from the model skeleton; inspect(compact:true) lists them.",
            "clip-edit append_clips supports inertialization; additive_layers run before ik_targets and reach_ik.",
            "undo restores bone rest and clip channel delta snapshots without copying heavy mesh buffers.",
        ],
        workflows: &["multiview_mocap", "silhouette_mocap", "gait_shot"],
    },
    DomainSpec {
        id: "lookdev",
        title: "CPU/GPU Rendering, Cinematic Atmosphere, Terrain & VFX",
        summary: "Deterministic CPU and OpenGL GPU rendering, cine_* look presets, Hable/AgX film lens chain, volumetric clouds, procedural terrain, GPU instancing, custom shaders, 6 AOV passes, VFX ribbons/particles, 2.5D ground mist and motion trails.",
        doc: "formframe tool template cinematic_shot --json",
        invariants: &[
            "look_preset names and the fields each sets: formframe tool preset look; job fields merge over the preset key by key inside objects, arrays and scalars replace, and false turns a preset block (fog, atmosphere, aerial_fog, god_rays, bloom) off.",
            "vfx_trails sweep a weapon strip between base and tip bone points (workflow vfx_slash); ribbon_trails sample bones at sample_fps and interpolate subdivisions; width_curve and alpha_curve fade by age.",
            "Compare settings in one sheet: formframe explore a=v1:v2[,b] JOB.json (= shot --explore) renders one cell per combination of the axis values (dotted shot field paths).",
            "renderer defaults to auto (GPU first, CPU fallback with result.renderer_fallback); renderer:'cpu' output is bit-deterministic and uses no VRAM.",
            "zebra and curvature AOV passes are written when passes lists them, under any look_preset.",
        ],
        workflows: &[
            "cinematic_shot",
            "vfx_action_shot",
            "vfx_slash",
            "vfx_water_wave",
            "ground_mist",
            "vfx_explosion",
            "vfx_beam",
            "vfx_aura",
            "vfx_slam",
            "physics_throw",
            "space_flyby",
        ],
    },
    DomainSpec {
        id: "cinematic",
        title: "Cutscene Editing, Audio Beats & Video Reference",
        summary: "Multi-shot MP4 transitions and audio mixing, zero-render framing-qa, BPM/downbeat extraction, source video frame/overlay sheets, and the sound op: procedural sound (synthesis, modal impacts, voices, spatial binding to shot tracks, loudness meter; tool preset sound).",
        doc: DIALOGUE_TEMPLATE,
        invariants: &[
            "framing-qa is a zero-render op that reports out-of-frame weapon tips, near-plane clipping, and 180-deg line-of-action flips.",
            "shot camera_out writes the per-frame camera track; track_space unity mirrors Z.",
        ],
        workflows: &[
            "beat_sync_cutscene",
            "dialogue_scene",
            "end_cutscene",
            "mograph",
            "mograph_compare",
        ],
    },
    DomainSpec {
        id: "pipeline",
        title: "Batch DAG Orchestration & Async Job Control",
        summary: "Multi-step SHA-256 cached DAG batch execution with @step_id refs, optional only_if_pass conditions, score/diff ops, and daemon async job control.",
        doc: "formframe tool template async_batch --json",
        invariants: &[
            "batch steps name earlier steps' outputs with @step_id, @step_id.cameras and @step_id.result.<field> refs.",
            "only_if_pass '@id' runs the step when step id's result passed (status pass/ok, else passed true), skips it on warn/fail (passed false) or when step id was skipped, and runs it with an adjusted row (why dependency_has_no_verdict) when the result has no verdict; only_if ['@id.<record path>', '<'|'<='|'>'|'>='|'=='|'!=', number] (or a list of them) runs it when every comparison holds, and a missing or non-number value is an error; a dry run evaluates neither.",
            "Batch outputs are isolated by action/version and refuse silent overwrites; --dry-run --json previews a batch without running it.",
            "score result.status is 'pass'|'warn'|'fail' and score exits 0 even when status=='fail'.",
        ],
        workflows: &["async_batch"],
    },
];

/// The core schema only; what this build accepts is [`crate::ext::job_schema`].
pub fn schema() -> &'static J {
    core_schema()
}

const WIRE: &str = include_str!(concat!(env!("OUT_DIR"), "/job.schema.json"));
static SCHEMA: OnceLock<Arc<J>> = OnceLock::new();

pub(crate) fn core_schema() -> &'static Arc<J> {
    SCHEMA.get_or_init(|| {
        Arc::new(parse(WIRE.as_bytes()).expect("embedded job.schema.json must parse"))
    })
}

#[cfg(test)]
const DEFINITION_INDEX: &[(&str, usize, usize)] =
    include!(concat!(env!("OUT_DIR"), "/schema_index.rs"));

#[cfg(test)]
fn indexed_definition(name: &str) -> Option<J> {
    let i = DEFINITION_INDEX
        .binary_search_by_key(&name, |&(k, _, _)| k)
        .ok()?;
    let (_, start, end) = DEFINITION_INDEX[i];
    parse(WIRE.as_bytes().get(start..end)?).ok()
}

#[cfg(test)]
fn input_subset(key: &str) -> Option<J> {
    let mut defs = BTreeMap::new();
    let mut pending = BTreeSet::from([key.to_owned()]);
    while let Some(name) = pending.pop_first() {
        if let std::collections::btree_map::Entry::Vacant(entry) = defs.entry(name) {
            let def = indexed_definition(entry.key())?;
            collect_refs(&def, &mut pending);
            entry.insert(def);
        }
    }
    Some(J::Obj(defs))
}

/// `tool describe --json`: the embedded file as is, or the merged schema when extensions are registered.
pub fn full_schema_json() -> String {
    match crate::ext::current() {
        None => WIRE.to_owned(),
        Some(_) => crate::ext::job_schema().dump(),
    }
}

fn domain_ops(id: &str) -> impl Iterator<Item = &'static str> + '_ {
    crate::ops::OPS
        .iter()
        .filter(move |op| op.domain == id)
        .map(|op| op.name)
}

/// Keep built-in order and let the first registered handler own its name, as in ops::lookup.
fn domain_op_names() -> BTreeMap<&'static str, Vec<&'static str>> {
    let mut groups: BTreeMap<_, Vec<_>> = DOMAINS
        .iter()
        .map(|d| (d.id, domain_ops(d.id).collect()))
        .collect();
    if let Some(reg) = crate::ext::current() {
        for spec in reg.op_specs() {
            for (&id, names) in &mut groups {
                if id != spec.domain {
                    names.retain(|&op| op != spec.op);
                } else if !names.contains(&spec.op) {
                    names.push(spec.op);
                }
            }
        }
    }
    groups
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

/// Edit distance where swapping two neighbours (`rwa`/`raw`) counts as one edit.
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

/// Name parts with one meaning, the first spelling canonical; their edit distance is too large to
/// be caught as a typo (`event_sfx` for `event_audio`). The schema itself mixes the short and long
/// forms (pos/position, rot/rotation, vel/velocity, sfx/audio field-name parts); color/colour,
/// dir/direction and len/length are the same kind of spelling split.
const SYNONYMS: &[&[&str]] = &[
    &["audio", "sfx", "sound"],
    &["color", "colour"],
    &["pos", "position"],
    &["dir", "direction"],
    &["rot", "rotation"],
    &["len", "length"],
    &["vel", "velocity"],
];

/// The name's `_`/`-`/`.` parts, lower case, synonyms canonical, in sorted order.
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

/// How close `cand` is to `query`, lower is closer: (class, distance). Classes: 0 equal ignoring
/// case and `._-`; 1 the same name parts up to order and [`SYNONYMS`]; 2 a substring or
/// a subset of name parts; 3 edit distance capped at a third of the query length.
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

/// Up to three names close to `query`, best first (see [`closeness`]).
pub fn suggest<'a>(query: &str, candidates: impl IntoIterator<Item = &'a str>) -> Vec<&'a str> {
    let mut ranked: Vec<((usize, usize), usize, &'a str)> = candidates
        .into_iter()
        .filter_map(|cand| closeness(query, cand).map(|r| (r, cand.len(), cand)))
        .collect();
    ranked.sort();
    ranked.dedup_by_key(|r| r.2);
    ranked.into_iter().take(3).map(|r| r.2).collect()
}

/// Names to offer for an unknown field `query` of the object schema `node`, as dotted paths below
/// it (up to 5 levels, through `$ref`, items and oneOf), ranked by [`closeness`] then depth: an
/// exact or same-parts name deeper down beats a near name at the top (`radial_blur` on shot:
/// `lens.radial_blur`); a flattened path counts as its last name (`bloom_threshold`:
/// `bloom.threshold`). Below the top a substring or subset does not count: `length` inside
/// `focal_length` names another thing.
pub fn field_hints(query: &str, node: &J, defs: &J) -> Vec<String> {
    let mut found: Vec<(usize, usize, usize, String)> = vec![];
    let mut level: Vec<(String, &J)> = vec![(String::new(), node)];
    for depth in 0..5 {
        let mut next = vec![];
        for (path, v) in &level {
            for (k, child) in props_of(v, defs, 0) {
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
        return vec![];
    };
    found
        .into_iter()
        .filter(|f| f.1 == depth && (depth == 0 || f.0 == class))
        .take(3)
        .map(|f| f.3)
        .collect()
}

/// `; did you mean 'a', 'b'?` for [`field_hints`] (or the lighting fields for a lighting guess),
/// `prefix` put before each name; empty if none.
pub(crate) fn field_hint_text(query: &str, node: &J, defs: &J, prefix: &str) -> String {
    // a lighting guess spells close to nothing useful (`sun` -> `ssr`): list the lighting fields `node` has
    if LIGHT_GUESSES.contains(&query.to_ascii_lowercase().as_str()) {
        let props = props_of(node, defs, 0);
        let lights: Vec<String> = LIGHT_FIELDS
            .into_iter()
            .filter(|f| props.contains_key(f))
            .map(|f| format!("{prefix}{f}"))
            .collect();
        if !lights.is_empty() {
            return format!("; lighting fields: {}", lights.join(", "));
        }
    }
    let hints = field_hints(query, node, defs);
    if hints.is_empty() {
        return String::new();
    }
    let quoted: Vec<String> = hints.iter().map(|h| format!("'{prefix}{h}'")).collect();
    format!("; did you mean {}?", quoted.join(", "))
}

pub fn suggest_closest<'a>(
    query: &str,
    candidates: impl IntoIterator<Item = &'a str>,
) -> Option<&'a str> {
    suggest(query, candidates).first().copied()
}

/// Suffix for a failed name lookup: close names, then a short list of what exists.
pub(crate) fn name_help<'a>(query: &str, names: impl IntoIterator<Item = &'a str>) -> String {
    let names: Vec<&str> = names.into_iter().collect();
    let close = suggest(query, names.iter().copied());
    let mut msg = String::new();
    if !close.is_empty() {
        let quoted: Vec<String> = close.iter().map(|c| format!("'{c}'")).collect();
        msg.push_str(&format!("; did you mean {}?", quoted.join(", ")));
    }
    let shown = names.len().min(8);
    msg.push_str(&match names.len() {
        0 => "; none are defined".to_owned(),
        n if n > shown => format!("; available: {} … ({n} total)", names[..shown].join(", ")),
        _ => format!("; available: {}", names.join(", ")),
    });
    msg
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

// Other results can still reference the built-in definition after an op is replaced.
fn result_def<'a>(defs: &'a BTreeMap<String, J>, op: &str) -> Option<&'a J> {
    let result = defs.get(&format!("result_{op}"))?;
    if crate::ext::extension_has_result(op) == Some(false) {
        return None;
    }
    Some(result)
}

/// Names only, including the same nested paths and map keys as describe.
pub(crate) fn field_index(op: &str, paths: Option<&[String]>, with_result: bool) -> R<J> {
    let schema = crate::ext::job_schema();
    let defs = &schema["$defs"];
    let (request, _) = request_schema(op, defs.obj()?)?;
    let names = |node: &J| arr(selectable(node, defs).into_keys().map(st));
    let fields = if let Some(paths) = paths {
        let nodes = resolve_fields(request, defs, op, paths)?;
        J::Obj(
            paths
                .iter()
                .cloned()
                .zip(nodes.into_iter().map(names))
                .collect(),
        )
    } else {
        names(request)
    };
    let mut index = obj([
        ("op", st(op)),
        ("required", request["required"].clone()),
        ("fields", fields),
    ]);
    if with_result && let Some(result) = result_def(defs.obj()?, op) {
        index["result"] = names(result);
    }
    Ok(index)
}

pub(crate) struct Measurement {
    pub name: &'static str,
    args: &'static str,
    summary: &'static str,
    frames: &'static str,
    basis: &'static str,
}

pub(crate) const MEASUREMENTS: &[Measurement] = &[
    Measurement {
        name: "beat-review",
        args: "JOB.json",
        summary: "Read-only GLB motion and VFX timing. Peak bone speed/acceleration, projected path, planted foot slide, ballistic error and RGB peak offset from hit. See docs/ai/beat-review.md.",
        frames: "JSON {model,fps,meters_per_unit,view_deg:[yaw,pitch],pin_xz:bone,beats:[{clip,hit_f,range:[first,last],track:[bone],plants:[[bone,first,last]],flight:[bone,first,last,gravity_m_s2],vfx:[base_dir,effect_dir]}]}. Optional fps (60), pin_xz (subtract pivot XZ), plants, flight, vfx. Null if no visible effect or no acceleration sample.",
        basis: "Y-up model space, orthographic view from +Z at yaw 0. Absolute clip frames. Matched rgb_NNNN.png pairs on the same clock. Paths relative to JOB.",
    },
    Measurement {
        name: "camera-motion",
        args: "TRACK.json [--cuts 12,48] [--frames first,last]",
        summary: "Perspective camera_out track. Per shot distance_m, entry/exit m/s and peak speed, acceleration, rotation and FOV rates.",
        frames: "fps and frames[] with frame, time_s, is_cut, speed_m_s, accel_m_s2, rotation_deg_s and fov_deg_s. Rates end at frame, acceleration is centered. Null for missing neighbors within a shot.",
        basis: "Absolute track frame, time_s = frame / fps. The first frame can be nonzero.",
    },
    Measurement {
        name: "reel",
        args: "VIDEO [--cuts 24,72] [--frames first,last]",
        summary: "64x36 gray. Cut pairs, up to five largest positive uncut changes, darkest and brightest mean luma, longest identical run within a shot.",
        frames: "total_frames and frames[] with frame, is_cut, luma and mad (mean absolute pixel difference to preceding frame, including cuts, null at frame 0). Grayscale units 0..255.",
        basis: "First video stream, zero-based decoded frame.",
    },
    Measurement {
        name: "screening",
        args: "VIDEO [--cuts 24,72] [--frames first,last]",
        summary: "Video interval extrema (ms), per-shot peak pumping and edge_shimmer (null without positive excursion). Whole first audio stream: integrated LUFS, true peak dBTP, channel RMS dBFS, stereo balance dB and audio minus video offsets (ms). Null audio means no stream, null level means unavailable.",
        frames: "Whole video/audio metadata and frames[] with frame, time_s (PTS), is_cut, pumping (mean gray excursion beyond neighbors), edge_shimmer (mean adjacent-pixel difference of signed excursions). Centered triplets within a shot, null without both neighbors, zero for no change.",
        basis: "First video stream, zero-based decoded frame. Gray levels 0..255.",
    },
    Measurement {
        name: "region",
        args: "VIDEO --rect x,y,w,h --frames first,last",
        summary: "Fixed pixel rectangle from top left. First video stream, 8-bit Y luma.",
        frames: "rect and frames[] with frame, luma (mean Y), mad (mean absolute pixel difference to previous frame in range, null on first row).",
        basis: "Zero-based decoded frame. No tracking or cut reset.",
    },
];

impl Measurement {
    pub fn usage(&self) -> String {
        format!("formframe tool {} {} --json", self.name, self.args)
    }

    pub fn help(&self) -> J {
        let mut card = obj([
            ("tool", st(self.name)),
            ("usage", st(&self.usage())),
            ("basis", st(self.basis)),
            ("summary", st(self.summary)),
            ("frames", st(self.frames)),
            (
                "range",
                st(if self.name == "beat-review" {
                    "Inclusive first,last (2..36000 frames). Original clip frame numbers."
                } else {
                    "Inclusive first,last within report memory. Original frame numbers."
                }),
            ),
        ]);
        if self.args.contains("--cuts") {
            card["cuts"] = st(
                "Increasing first frames of subsequent shots in the full input. A range limits returned rows, not neighbor measurements.",
            );
        }
        card
    }
}

/// L1 discovery: compact (<= 2 KB) overview of the 6 domains, their ops and workflows, and the next commands.
pub fn index() -> R<J> {
    let groups = domain_op_names();
    let total_ops = groups.values().map(Vec::len).sum::<usize>();
    let domains = DOMAINS.iter().map(|d| {
        obj([
            ("id", st(d.id)),
            ("ops", arr(groups[d.id].iter().copied().map(st))),
            ("workflows", arr(d.workflows.iter().map(|w| st(w)))),
        ])
    });
    let routes: BTreeMap<String, J> = [
        ("master_modeling", "Model"),
        ("retopo_bake", "Retopo + bake"),
        ("auto_rig_and_inspect", "Rig"),
        ("multiview_mocap", "2D to 3D"),
        ("silhouette_mocap", "Video to 3D"),
        ("cinematic_shot", "PBR + sky"),
        ("vfx_action_shot", "Trails + VFX"),
        ("ground_mist", "2.5D fog + smoke"),
        ("beat_sync_cutscene", "Beat cut"),
        ("async_batch", "Async batch"),
    ]
    .into_iter()
    .map(|(tpl, intent)| (tpl.to_owned(), st(intent)))
    .collect();
    let mut out = obj([
        ("version", num(env!("FORMFRAME_SCHEMA_VERSION").parse()?)),
        ("total_ops", num(total_ops)),
        (
            "next",
            arr([
                st("formframe tool domain <id>"),
                st("formframe tool index --op <op>"),
                st("formframe tool describe --op <op> --fields a,b.c"),
                st("formframe tool search <words>"),
                st("formframe tool controls"),
                st("formframe tool template <name> --minimal"),
                st("formframe tool preset"),
                st(&format!(
                    "formframe tool [{}] --help --json",
                    MEASUREMENTS
                        .iter()
                        .map(|m| m.name)
                        .collect::<Vec<_>>()
                        .join("|")
                )),
                st("formframe stream --help"),
                st("formframe submit --dry-run --json -"),
            ]),
        ),
        (
            "shot",
            st("camera, lights, materials, physics, particles, VFX, UI, text, vector, audio"),
        ),
        ("domains", arr(domains)),
        ("routes", J::Obj(routes)),
    ]);
    // Pro registers the ops before checking a key, so list paid modules in both builds.
    let jobs = crate::ext::ADDINS
        .iter()
        .map(|a| format!("{}={}", a.id, a.title))
        .collect::<Vec<_>>()
        .join("; ");
    let cli = &crate::ext::SHORTFORM;
    out["addins"] = st(&format!(
        "license required: {jobs} (formframe tool describe --op <id>). {}={} (Pro CLI: formframe playbook list)",
        cli.id, cli.title
    ));
    Ok(out)
}

/// A family of names that stand for values. `names` is the one list of valid names; `expand` says what
/// a name stands for.
struct PresetFamily {
    id: &'static str,
    field: &'static str,
    names: Names,
    summary: &'static str,
    expand: Expand,
}

/// Where a family's names live.
#[derive(Clone, Copy)]
enum Names {
    /// JSON pointer (without `#/`) to the schema enum the request validates against.
    Schema(&'static str),
    /// The owning module's table, for names no request field takes verbatim.
    Table(fn() -> Vec<&'static str>),
}

/// What `tool preset <family> <name>` shows. Exposing a family's values is one line: its `expand`.
#[derive(Clone, Copy)]
enum Expand {
    /// Static field values: an object with `fields` or `defaults` (and an optional `description`).
    Bundle(fn(&str) -> R<J>),
    /// A rule computed from the scene (framing from the subject, mass from bone names). `Some`
    /// returns the built-in values it applies for a name (a table row, constants), shown as
    /// `values`; `None` while the owning module exposes none.
    Rule(Option<fn(&str) -> R<J>>),
}

const PRESET_FAMILIES: &[PresetFamily] = &[
    PresetFamily {
        id: "look",
        field: "look_preset",
        names: Names::Schema("$defs/look_preset"),
        summary: "Film, lighting and lens fields for shot/sheet/start; job fields merge over them (objects per key, false turns a block off).",
        expand: Expand::Bundle(|n| Ok(crate::film::look_presets()[n].clone())),
    },
    PresetFamily {
        id: "material",
        field: "material_overrides[].preset",
        names: Names::Schema("$defs/material_preset"),
        summary: "Override fields applied before the rule's own fields.",
        expand: Expand::Bundle(|n| Ok(crate::material::material_presets()[n].clone())),
    },
    PresetFamily {
        id: "shader",
        field: "material_overrides[].shader",
        names: Names::Schema("$defs/material_override/properties/shader"),
        summary: "Values a procedural shader uses for each rule field it reads (null: the mesh's own glTF value); the rule's fields override them.",
        expand: Expand::Bundle(|n| match crate::material::shader_defaults(n) {
            Some(d) => Ok(obj([("defaults", d)])),
            None => fail("shader has no static defaults"),
        }),
    },
    PresetFamily {
        id: "terrain",
        field: "terrain.preset",
        names: Names::Schema("$defs/shot_terrain/oneOf/1/properties/preset"),
        summary: "Terrain fields; the other terrain fields override them (dunes ripples come only from preset dunes).",
        expand: Expand::Bundle(crate::environment::TerrainConfig::preset_fields),
    },
    PresetFamily {
        id: "shell",
        field: "shell preset",
        names: Names::Schema("$defs/op_shell/properties/preset"),
        summary: "Fur/rug/moss shell fields; length defaults to length_of_diagonal x the model diagonal.",
        expand: Expand::Bundle(crate::shell::preset_fields),
    },
    PresetFamily {
        id: "shot_size",
        field: "camera.shot_size",
        names: Names::Schema("$defs/shot_size"),
        summary: "Camera aimed between two subject landmarks (target from, to, t) with the table's fov_deg, yaw and pitch, at the distance that frames frame_height_x_subject_height x the subject's measured height; over_shoulder and first_person place the camera by their rule.",
        expand: Expand::Rule(Some(crate::shot::shot_size_fields)),
    },
    PresetFamily {
        id: "lighting",
        field: "lighting",
        names: Names::Schema("$defs/op_shot/properties/lighting"),
        summary: "The built-in key/fill/rim rig light_keys start from, per shading path (legacy, pbr); directions are view axes (x right, y up, z toward the camera), so the rig turns with the camera; an atmosphere sun replaces the key.",
        expand: Expand::Rule(Some(crate::render_types::lighting_fields)),
    },
    PresetFamily {
        id: "quality",
        field: "quality",
        names: Names::Schema("$defs/op_shot/properties/quality"),
        summary: "Film defaults a quality name sets; job fields override them; conditional lists defaults that also depend on other fields.",
        expand: Expand::Rule(Some(crate::film::quality_fields)),
    },
    PresetFamily {
        id: "mass",
        field: "mass_preset",
        names: Names::Schema("$defs/mass_preset"),
        summary: "Segment density = base_density_kg_m3 x the multiplier of this preset's first rule whose when matches (prop: a rigid prop mesh or a prop_names word in the node name; bare_hand: a hand_names word on a rig with no prop; name_contains: one of names in the lowercase node name), else default_multiplier; segment mass = volume x density clamped to mass_range_kg. density_overrides replaces the multiplier per node, mass_overrides_kg the mass (unclamped).",
        expand: Expand::Rule(Some(|n| {
            let mut table = crate::dynamics::mass::density_table();
            table["rules"] = table["rules"][n].clone();
            Ok(table)
        })),
    },
    PresetFamily {
        id: "hand_pose",
        field: "clip-edit hand_poses[].preset",
        names: Names::Schema("$defs/op_clip-edit/properties/hand_poses/items/properties/preset"),
        summary: "Rule: finger curl angles applied to bones whose names match finger patterns.",
        expand: Expand::Rule(Some(crate::reach::finger_pose_table)),
    },
    PresetFamily {
        id: "grip_pose",
        field: "reach_ik.grip_pose.preset",
        names: Names::Schema("$defs/reach_ik/properties/grip_pose/properties/preset"),
        summary: "Rule: finger curl angles for a held prop.",
        expand: Expand::Rule(Some(crate::reach::finger_pose_table)),
    },
    PresetFamily {
        id: "curve",
        field: "time_scale_keys[].curve, keyposes[].curve.preset",
        names: Names::Schema("$defs/op_shot/properties/time_scale_keys/items/properties/curve"),
        summary: "Rule: easing function between two keys.",
        expand: Expand::Rule(None),
    },
    PresetFamily {
        id: "vfx_particle",
        field: "vfx_particles[].kind",
        names: Names::Schema("$defs/vfx_particle/properties/kind"),
        summary: "Rule: emitter behaviour with per-kind defaults (see tool describe --op shot --fields vfx_particles; tool template vfx_*).",
        // PENDING(lead): per-kind emitter defaults live in src/vfx.rs (no worker assigned).
        expand: Expand::Rule(None),
    },
    PresetFamily {
        id: "vfx_effect",
        field: "vfx_effects[].kind",
        names: Names::Schema("$defs/vfx_effect/properties/kind"),
        summary: "One line (kind + at) expands into layered emitters, camera kicks and lights sized by Froude scaling: lengths x H (size_m, default the at actor's rest height x scale y, else 1.7 m), speeds x v (speed_mps, default sqrt(9.81 H)), times x sqrt(H/9.81); fields shows the entries at H 1 m.",
        expand: Expand::Bundle(crate::vfx_presets::fragment),
    },
    PresetFamily {
        id: "flight",
        field: "actors[].motion_6dof.kind, clip-edit solve_6dof.kind",
        names: Names::Schema("$defs/solver_6dof/properties/kind"),
        summary: "Rule: motion_6dof / solve_6dof preset kind (flight_6dof has no kind).",
        expand: Expand::Rule(None),
    },
    PresetFamily {
        id: "sound",
        field: "sound layers[].preset",
        names: Names::Schema("$defs/sound_preset"),
        summary: "One sound layer per physical phenomenon; the layer's own fields merge over it (objects per key, arrays and scalars replace); basis gives the physics behind the numbers.",
        expand: Expand::Bundle(crate::sound::preset_fields),
    },
    PresetFamily {
        id: "acting_verb",
        field: "shot script[].do",
        names: Names::Table(crate::acting::verbs::preset_names),
        summary: "Rule: the verb's table row (drive, timing, per-role peak angles in deg at scale 1, shifts in actor heights); the item's effort and scale multiply it.",
        expand: Expand::Rule(Some(|n| match crate::acting::verbs::preset(n) {
            Some(row) => Ok(row),
            None => fail("acting verb has no table row"),
        })),
    },
    PresetFamily {
        id: "acting_tuning",
        field: "shot script_tuning",
        names: Names::Table(|| vec!["default"]),
        summary: "The acting constants script_tuning overrides key by key (gaze, blinks, saccades, timing, IK).",
        expand: Expand::Bundle(|_| Ok(obj([("defaults", crate::acting::verbs::tuning_preset())]))),
    },
    PresetFamily {
        id: "coverage_shot",
        field: "coverage.cuts[].shot (+ size for single)",
        names: Names::Table(|| crate::coverage::LENSES.iter().map(|l| l.0).collect()),
        summary: "Rule: a cut's default lens (35 mm full-frame equivalent focal length, f-number, vertical fov); the cut's own lens fields override it.",
        expand: Expand::Rule(Some(|n| match crate::coverage::shot_preset(n) {
            Some(lens) => Ok(lens),
            None => fail("coverage shot has no lens row"),
        })),
    },
    PresetFamily {
        id: "camera_move",
        field: "camera.move.kind",
        names: Names::Schema("$defs/camera_move/oneOf/0/properties/kind"),
        summary: "Rule: a move applied over the camera's frames; amount when omitted: push_in/pull_out a fraction of the eye-target distance, orbit and crane degrees, truck subject heights, handheld a scale, follow a smoothing rate in Hz.",
        expand: Expand::Rule(Some(|n| {
            match crate::shot::camera_moves::MoveKind::ALL
                .into_iter()
                .find(|k| k.name() == n)
            {
                Some(k) => Ok(obj([("amount", J::Num(k.default_amount()))])),
                None => fail("camera move kind has no row"),
            }
        })),
    },
];

fn preset_names(f: &PresetFamily) -> R<Vec<&'static str>> {
    let names: Vec<&'static str> = match f.names {
        Names::Schema(at) => {
            let mut node = schema();
            for seg in at.split('/') {
                node = match seg.parse::<usize>() {
                    Ok(i) => node.items()?.get(i).ok_or("preset family schema path")?,
                    Err(_) => &node[seg],
                };
            }
            node["enum"]
                .items()?
                .iter()
                .map(|n| n.s())
                .collect::<R<_>>()?
        }
        Names::Table(names) => names(),
    };
    // A bundle name with no static values (shader terrain) is not a preset.
    Ok(names
        .into_iter()
        .filter(|&n| !matches!(f.expand, Expand::Bundle(e) if e(n).is_err()))
        .collect())
}

/// A `tool preset` family: built in (names from the schema enum) or registered by an extension.
enum Family {
    Core(&'static PresetFamily),
    Ext(crate::ext::PresetFamilySpec),
}

impl Family {
    fn id(&self) -> &str {
        match self {
            Family::Core(f) => f.id,
            Family::Ext(f) => f.id,
        }
    }
    fn names(&self) -> R<Vec<&str>> {
        match self {
            Family::Core(f) => preset_names(f),
            Family::Ext(f) => Ok(f.presets.iter().map(|p| p.name.as_str()).collect()),
        }
    }
    fn card(&self) -> R<J> {
        let (id, field, summary, bundle, names) = match self {
            Family::Core(f) => {
                let names = preset_names(f)?.into_iter().map(|n| match f.expand {
                    Expand::Bundle(e) => {
                        let d = e(n).map(|v| v["description"].clone()).unwrap_or(J::Null);
                        if d == J::Null {
                            st(n)
                        } else {
                            obj([("name", st(n)), ("description", d)])
                        }
                    }
                    Expand::Rule(_) => st(n),
                });
                let bundle = matches!(f.expand, Expand::Bundle(_));
                (f.id, f.field, f.summary, bundle, arr(names))
            }
            Family::Ext(f) => {
                let names = f
                    .presets
                    .iter()
                    .map(|p| obj([("name", st(&p.name)), ("description", st(&p.description))]));
                (f.id, f.field, f.summary, true, arr(names))
            }
        };
        Ok(obj([
            ("family", st(id)),
            ("field", st(field)),
            ("kind", st(if bundle { "bundle" } else { "rule" })),
            ("summary", st(summary)),
            ("names", names),
        ]))
    }
    /// What `name` stands for; the caller has checked that the family has it.
    fn show(&self, name: &str) -> R<J> {
        let (mut out, id, field) = match self {
            Family::Core(f) => (
                match f.expand {
                    Expand::Bundle(e) => e(name)?,
                    Expand::Rule(Some(e)) => obj([("rule", st(f.summary)), ("values", e(name)?)]),
                    Expand::Rule(None) => obj([("rule", st(f.summary))]),
                },
                f.id,
                f.field,
            ),
            Family::Ext(f) => {
                let p = f
                    .presets
                    .iter()
                    .find(|p| p.name == name)
                    .ok_or("preset not in family")?;
                (
                    obj([
                        ("description", st(&p.description)),
                        ("fields", p.fields.clone()),
                    ]),
                    f.id,
                    f.field,
                )
            }
        };
        out["family"] = st(id);
        out["field"] = st(field);
        out["name"] = st(name);
        Ok(out)
    }
}

/// Built-in families, then the ones registered extension ops add (a clashing id keeps the built-in).
fn families() -> Vec<Family> {
    let mut all: Vec<Family> = PRESET_FAMILIES.iter().map(Family::Core).collect();
    if let Some(reg) = crate::ext::current() {
        for h in reg.ops() {
            all.extend(h.presets().into_iter().map(Family::Ext));
        }
    }
    all
}

/// `tool preset [<family>] [<name>]`: every preset family with its names; one family; or what one name
/// stands for. A name alone answers from the first family that has it; `also_in` names the others.
pub fn preset(args: &[&str]) -> R<J> {
    let all = families();
    let family = |id: &str| -> R<&Family> {
        all.iter().find(|f| f.id() == id).ok_or_else(|| {
            let ids: Vec<&str> = all.iter().map(Family::id).collect();
            format!("unknown preset family '{id}'; families: {}", ids.join(", ")).into()
        })
    };
    match args {
        [] => Ok(obj([
            (
                "families",
                arr(all.iter().map(Family::card).collect::<R<Vec<_>>>()?),
            ),
            (
                "hint",
                st(
                    "formframe tool preset <family> <name> --json shows the fields a name stands for",
                ),
            ),
        ])),
        [fam, name] => {
            let f = family(fam)?;
            let names = f.names()?;
            if !names.contains(name) {
                let mut msg = format!("unknown {fam} preset '{name}'; names: {}", names.join(", "));
                if let Some(sugg) = suggest_closest(name, names) {
                    msg.push_str(&format!("; did you mean '{sugg}'?"));
                }
                return fail(&msg);
            }
            f.show(name)
        }
        [one] => {
            if let Ok(f) = family(one) {
                return f.card();
            }
            let mut owners = Vec::new();
            for f in &all {
                if f.names()?.contains(one) {
                    owners.push(f);
                }
            }
            match owners[..] {
                // the first family in table order answers, as before the shader family existed
                [f, ref rest @ ..] => {
                    let mut out = f.show(one)?;
                    if !rest.is_empty() {
                        out["also_in"] = arr(rest.iter().map(|g| st(g.id())));
                    }
                    Ok(out)
                }
                [] => {
                    let mut names = Vec::new();
                    for f in &all {
                        names.extend(f.names()?);
                    }
                    let mut msg = format!(
                        "unknown preset or family '{one}'; run: formframe tool preset --json"
                    );
                    if let Some(sugg) = suggest_closest(one, names) {
                        msg.push_str(&format!("; did you mean '{sugg}'?"));
                    }
                    fail(&msg)
                }
            }
        }
        _ => fail("usage: formframe tool preset [<family>] [<name>]"),
    }
}

#[cfg(test)]
mod preset_tests {
    use super::*;

    fn keys(j: &J) -> BTreeSet<&str> {
        j.obj().unwrap().keys().map(String::as_str).collect()
    }

    #[test]
    fn tool_preset_lists_every_family_from_its_source() {
        let list = parse(preset(&[]).unwrap().dump().as_bytes()).unwrap();
        let cards = list["families"].items().unwrap();
        assert_eq!(cards.len(), PRESET_FAMILIES.len());
        let names = |id: &str| -> BTreeSet<String> {
            let card = cards
                .iter()
                .find(|c| c["family"].s().unwrap() == id)
                .unwrap();
            card["names"]
                .items()
                .unwrap()
                .iter()
                .map(|n| n.s().or_else(|_| n["name"].s()).unwrap().to_owned())
                .collect()
        };
        let own = |j: &J| {
            keys(j)
                .into_iter()
                .map(str::to_owned)
                .collect::<BTreeSet<_>>()
        };
        assert_eq!(names("look"), own(crate::film::look_presets()));
        assert_eq!(names("material"), own(crate::material::material_presets()));
        for f in PRESET_FAMILIES {
            assert!(!preset_names(f).unwrap().is_empty(), "{}", f.id);
            for n in preset_names(f).unwrap() {
                let shown = parse(preset(&[f.id, n]).unwrap().dump().as_bytes()).unwrap();
                assert_eq!(shown["name"].s().unwrap(), n);
                let has_values = match f.expand {
                    Expand::Bundle(_) => shown["fields"] != J::Null || shown["defaults"] != J::Null,
                    Expand::Rule(Some(_)) => shown["values"] != J::Null,
                    Expand::Rule(None) => shown["rule"] != J::Null,
                };
                assert!(has_values, "{} {n}", f.id);
            }
        }
        let golden = preset(&["cine_golden_hour"]).unwrap();
        assert_eq!(
            golden["defaults"],
            crate::film::look_presets()["cine_golden_hour"]["defaults"]
        );
        assert_eq!(golden["family"].s().unwrap(), "look");
        let e = preset(&["cine_goldenhour"]).unwrap_err().to_string();
        assert!(e.contains("did you mean 'cine_golden_hour'"), "{e}");
        assert!(
            preset(&["terrain", "alps"])
                .unwrap_err()
                .to_string()
                .contains("alpine")
        );
        assert_eq!(preset(&["shot_size"]).unwrap()["kind"].s().unwrap(), "rule");
        assert!(index().unwrap().dump().contains("tool preset"));
    }

    fn fam(id: &str) -> &'static PresetFamily {
        PRESET_FAMILIES.iter().find(|f| f.id == id).unwrap()
    }

    #[test]
    fn bundle_presets_expand_to_fields_that_reproduce_them() {
        for n in preset_names(fam("terrain")).unwrap() {
            let fields = &preset(&["terrain", n]).unwrap()["fields"];
            let from_fields = crate::environment::TerrainConfig::parse(fields)
                .unwrap()
                .unwrap();
            let named = crate::environment::TerrainConfig::preset(n).unwrap();
            assert_eq!(
                format!("{from_fields:?}"),
                format!("{named:?}"),
                "terrain {n}"
            );
        }
        for n in preset_names(fam("shell")).unwrap() {
            let shown = preset(&["shell", n]).unwrap();
            let mut fields = shown["fields"].clone();
            fields["length"] = J::Num(shown["length_of_diagonal"].f().unwrap() * 1.5);
            let from_fields = crate::shell::parse_config(&fields, 1.5).unwrap();
            let mut named = crate::shell::parse_config(&obj([("preset", st(n))]), 1.5).unwrap();
            named.preset = None;
            assert_eq!(
                format!("{from_fields:?}"),
                format!("{named:?}"),
                "shell {n}"
            );
        }
        for n in preset_names(fam("material")).unwrap() {
            let mut rule = preset(&["material", n]).unwrap()["fields"].clone();
            rule["match"] = st("*");
            let job = obj([
                ("op", st("shot")),
                ("model", st("a.glb")),
                ("output", st("a.png")),
                ("frame", num(0)),
                ("material_overrides", arr([rule])),
            ]);
            crate::validate::request(&job).unwrap_or_else(|e| panic!("material {n}: {e}"));
        }
        // a shader's defaults are rule fields: written into a rule, the request stays valid
        let shaders = preset_names(fam("shader")).unwrap();
        assert!(
            !shaders.contains(&"terrain"),
            "terrain has no static defaults"
        );
        for n in shaders {
            let shown = preset(&["shader", n]).unwrap();
            let mut rule = obj([("match", st("*")), ("shader", st(n))]);
            for (k, v) in shown["defaults"].obj().unwrap() {
                if *v != J::Null {
                    rule[k.as_str()] = v.clone();
                }
            }
            let job = obj([
                ("op", st("shot")),
                ("model", st("a.glb")),
                ("output", st("a.png")),
                ("frame", num(0)),
                ("material_overrides", arr([rule])),
            ]);
            crate::validate::request(&job).unwrap_or_else(|e| panic!("shader {n}: {e}"));
        }
    }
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
    let s = crate::ext::job_schema();
    let defs = &s["$defs"];
    let groups = domain_op_names();
    let ops = &groups[spec.id];
    // A set of fields several ops take (the look fields of the lookdev ops) prints once, with the
    // ops that take it, when that is shorter than repeating it under each op.
    let mut owners: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for &op in ops {
        for f in op_fields(defs, op) {
            owners.entry(f).or_default().push(op);
        }
    }
    let mut groups: BTreeMap<Vec<&str>, Vec<&str>> = BTreeMap::new();
    for (f, by) in owners {
        if by.len() > 1 {
            groups.entry(by).or_default().push(f);
        }
    }
    let bytes = |names: &[&str]| names.iter().map(|n| n.len() + 3).sum::<usize>();
    groups
        .retain(|by, fields| (by.len() - 1) * bytes(fields.as_slice()) > bytes(by.as_slice()) + 32);
    let shared: BTreeSet<&str> = groups.values().flatten().copied().collect();
    let definitions = defs.obj()?;
    let ops_arr: Vec<J> = ops
        .iter()
        .map(|&op| {
            let op_def = &defs[format!("op_{op}").as_str()];
            let res_def = result_def(definitions, op);
            let desc = op_def["description"]
                .s()
                .unwrap_or_else(|_| match crate::ops::lookup(op) {
                    Some(crate::ops::Op::Ext(h)) => h.spec().summary,
                    _ => "",
                });
            let required = op_def["required"].list().unwrap_or(&[]);
            let key_fields = op_fields(defs, op)
                .into_iter()
                .filter(|f| !shared.contains(f));
            let mut row = obj([
                ("op", st(op)),
                ("required", arr(required.iter().cloned())),
                ("key_fields", arr(key_fields.map(st))),
                ("has_result_schema", J::Bool(res_def.is_some())),
            ]);
            if !desc.is_empty() {
                row["description"] = st(desc);
            }
            row
        })
        .collect();
    let mut card = obj([
        ("id", st(spec.id)),
        ("title", st(spec.title)),
        ("summary", st(spec.summary)),
        ("doc", st(spec.doc)),
        ("invariants", arr(spec.invariants.iter().map(|i| st(i)))),
        ("workflows", arr(spec.workflows.iter().map(|w| st(w)))),
        ("ops", arr(ops_arr)),
        (
            "describe_cmd",
            st("formframe tool describe --op <op> --json"),
        ),
        (
            "template_cmd",
            st("formframe tool template <op> --minimal --json"),
        ),
    ]);
    if spec.id == "modeling" {
        card["workflow_cmd"] = st(crate::modeler::WORKFLOW_CMD);
    }
    if !groups.is_empty() {
        let mut groups: Vec<(Vec<&str>, Vec<&str>)> = groups.into_iter().collect();
        groups.sort_by_key(|(by, _)| std::cmp::Reverse(by.len()));
        card["shared_fields"] = arr(groups.into_iter().map(|(by, fields)| {
            obj([
                ("ops", arr(by.into_iter().map(st))),
                ("fields", arr(fields.into_iter().map(st))),
            ])
        }));
    }
    Ok(card)
}

/// The fields of `op`'s request, `op` itself left out.
fn op_fields<'a>(defs: &'a J, op: &str) -> Vec<&'a str> {
    defs[format!("op_{op}").as_str()]["properties"]
        .obj()
        .map(|m| {
            m.keys()
                .map(String::as_str)
                .filter(|k| *k != "op")
                .collect()
        })
        .unwrap_or_default()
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

pub(crate) fn shake_defs(roots: &[&J], all_defs: &BTreeMap<String, J>) -> J {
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

/// Schema nodes that leave a value's shape unstated, as `<JSON pointer>: <what is missing>`: a node
/// with no constraint at all (`{}`, or a description only), an array without `items`, an object with
/// neither `properties` nor an `additionalProperties` schema. A description that says `free-form`
/// marks a value that is open on purpose; it does not excuse a `$ref` to a def the schema lacks
/// (an extension def left behind by a merge). Checks the defs whose key passes `root` and every def they
/// reference: `|k| k.starts_with("op_")` covers all job inputs, `|_| true` the results as well. Works
/// on any schema, e.g. `crate::ext::job_schema()` with an extension registry installed.
pub fn schema_gaps(schema: &J, root: impl Fn(&str) -> bool) -> Vec<String> {
    let Ok(defs) = schema["$defs"].obj() else {
        return Vec::new();
    };
    let roots: Vec<&J> = defs
        .iter()
        .filter(|(k, _)| root(k.as_str()))
        .map(|(_, d)| d)
        .collect();
    let mut keys: BTreeSet<String> = defs.keys().filter(|k| root(k.as_str())).cloned().collect();
    if let J::Obj(reached) = shake_defs(&roots, defs) {
        keys.extend(reached.into_keys());
    }
    let mut gaps = Vec::new();
    for k in &keys {
        gap_walk(&defs[k], &format!("#/$defs/{k}"), defs, &mut gaps);
    }
    gaps
}

fn gap_walk(n: &J, at: &str, defs: &BTreeMap<String, J>, gaps: &mut Vec<String>) {
    const ANNOTATIONS: [&str; 6] = [
        "description",
        "default",
        "examples",
        "title",
        "$comment",
        "deprecated",
    ];
    let Ok(m) = n.obj() else {
        return;
    };
    let has = |k: &str| m.contains_key(k);
    if let Ok(r) = n["$ref"].s()
        && !r
            .strip_prefix("#/$defs/")
            .is_some_and(|k| defs.contains_key(k))
    {
        gaps.push(format!("{at}: $ref {r} names no def of this schema"));
    }
    let types: Vec<&str> = match &n["type"] {
        J::Arr(ts) => ts.iter().filter_map(|t| t.s().ok()).collect(),
        t => t.s().into_iter().collect(),
    };
    let shaped_object = n["properties"].obj().is_ok()
        || n["additionalProperties"].obj().is_ok()
        || n["additionalProperties"] == J::Bool(false)
        || ["patternProperties", "oneOf", "anyOf", "allOf"]
            .into_iter()
            .any(has);
    let gap = if m
        .keys()
        .all(|k| ANNOTATIONS.contains(&k.as_str()) || k.starts_with("x-"))
    {
        Some("no type, $ref, enum or other constraint")
    } else if types.contains(&"array") && !has("items") && !has("prefixItems") {
        Some("array without items")
    } else if types.contains(&"object") && !shaped_object {
        Some("object without properties or an additionalProperties schema")
    } else {
        None
    };
    let free = n["description"]
        .s()
        .is_ok_and(|d| d.to_ascii_lowercase().contains("free-form"));
    if let Some(g) = gap
        && !free
    {
        gaps.push(format!("{at}: {g}"));
    }
    for (k, v) in m {
        match (k.as_str(), v) {
            ("properties" | "patternProperties" | "$defs", J::Obj(children)) => {
                for (ck, c) in children {
                    gap_walk(c, &format!("{at}/{k}/{ck}"), defs, gaps);
                }
            }
            ("oneOf" | "anyOf" | "allOf" | "prefixItems" | "items", J::Arr(list)) => {
                for (i, c) in list.iter().enumerate() {
                    gap_walk(c, &format!("{at}/{k}/{i}"), defs, gaps);
                }
            }
            (
                "items" | "additionalProperties" | "not" | "if" | "then" | "else" | "contains",
                J::Obj(_),
            ) => {
                gap_walk(v, &format!("{at}/{k}"), defs, gaps);
            }
            _ => {}
        }
    }
}

fn request_schema<'a>(
    op: &str,
    all_defs: &'a BTreeMap<String, J>,
) -> R<(&'a J, Option<&'static DomainSpec>)> {
    crate::ext::check_addin(op, None)?;
    let found = crate::ops::lookup(op);
    let Some(raw_op) = found.as_ref().and(all_defs.get(&format!("op_{op}"))) else {
        if MEASUREMENTS.iter().any(|m| m.name == op) {
            return fail(&format!(
                "'{op}' is a CLI tool. See formframe tool {op} --help --json"
            ));
        }
        let all_ops = all_defs.keys().filter_map(|k| k.strip_prefix("op_"));
        let mut msg = format!("unknown op '{op}'; run: formframe tool index");
        if let Some(sugg) = suggest_closest(op, all_ops) {
            msg.push_str(&format!("; did you mean '{sugg}'?"));
        }
        return fail(&msg);
    };
    Ok((raw_op, found.as_ref().and_then(domain_of)))
}

/// L3 discovery: tree-shaken minimal schema for a single op (optionally pruned to --fields).
pub fn describe_op(op: &str, fields: Option<&[String]>, with_result: bool) -> R<J> {
    let s = crate::ext::job_schema();
    let all_defs = s["$defs"].obj()?;
    let (raw_op, dom) = request_schema(op, all_defs)?;
    let op_spec = match fields {
        Some(list) if !list.is_empty() => {
            // Only each path's own subtree, keyed by the path: `actors.beats` is the beats schema.
            let nodes = resolve_fields(raw_op, &s["$defs"], op, list)?;
            let props = list
                .iter()
                .cloned()
                .zip(nodes.into_iter().cloned())
                .collect();
            obj([("type", st("object")), ("properties", J::Obj(props))])
        }
        _ => raw_op.clone(),
    };
    let res_spec = if with_result {
        result_def(all_defs, op).cloned()
    } else {
        None
    };
    let mut roots: Vec<&J> = vec![&op_spec];
    if let Some(ref rs) = res_spec {
        roots.push(rs);
    }
    let minimal_defs = shake_defs(&roots, all_defs);
    let mut out = BTreeMap::new();
    out.insert("$schema".into(), s["$schema"].clone());
    out.insert("title".into(), st(&format!("FormFrame op schema: {op}")));
    out.insert("version".into(), s["version"].clone());
    out.insert("op".into(), st(op));
    if let Some(d) = dom {
        out.insert("domain".into(), st(d.id));
        out.insert("doc".into(), doc_of(op, d.doc, fields));
    }
    if let Some(list) = fields {
        out.insert("filtered_fields".into(), arr(list.iter().map(|f| st(f))));
        // the pruned schema holds the asked paths only; a request still needs the op's required fields
        out.insert("required".into(), raw_op["required"].clone());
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
        let J::Str(r) = &node["$ref"] else { break };
        let Some(k) = r.strip_prefix("#/$defs/") else {
            break;
        };
        node = &defs[k];
    }
    node
}

fn item_or_self<'a>(n: &'a J, defs: &'a J) -> &'a J {
    if matches!(&n["type"], J::Str(t) if t == "array") {
        deref(&n["items"], defs)
    } else {
        n
    }
}

/// Properties of an object, of array items, or merged across oneOf/anyOf variants and allOf parts.
fn props_of<'a>(node: &'a J, defs: &'a J, depth: usize) -> BTreeMap<&'a str, &'a J> {
    let mut out = BTreeMap::new();
    if depth > 4 {
        return out;
    }
    let n = item_or_self(deref(node, defs), defs);
    if let J::Obj(m) = &n["properties"] {
        out.extend(m.iter().map(|(k, v)| (k.as_str(), v)));
    }
    for key in ["oneOf", "anyOf", "allOf"] {
        for v in n[key].list().unwrap_or(&[]) {
            for (k, p) in props_of(v, defs, depth + 1) {
                out.entry(k).or_insert(p);
            }
        }
    }
    out
}

/// A named map has a value schema, not a literal field called '*'. Only discovery uses this path.
fn selectable<'a>(node: &'a J, defs: &'a J) -> BTreeMap<&'a str, &'a J> {
    let n = deref(node, defs);
    let mut props = props_of(n, defs, 0);
    if let item @ J::Obj(_) = &n["additionalProperties"] {
        props.entry("*").or_insert(item);
    }
    props
}

/// A number node's bounds, `lo..hi` inclusive and `>lo` / `<hi` exclusive: ` 1..179`, ` 0..`,
/// ` >0`, ` >1 <179`; empty when it has none.
fn bounds(n: &J) -> String {
    let v = |k: &str| n[k].f().ok().map(|x| J::Num(x).dump());
    let mut s = String::new();
    if let Some(a) = v("exclusiveMinimum") {
        s.push_str(&format!(" >{a}"));
    }
    match (v("minimum"), v("maximum")) {
        (Some(a), Some(b)) => s.push_str(&format!(" {a}..{b}")),
        (Some(a), None) => s.push_str(&format!(" {a}..")),
        (None, Some(b)) => s.push_str(&format!(" ..{b}")),
        (None, None) => {}
    }
    if let Some(b) = v("exclusiveMaximum") {
        s.push_str(&format!(" <{b}"));
    }
    s
}

/// Short type name with its numeric bounds: `number 0..1`, `int >0`, `array<number>[3]`,
/// `array<string>[1..]`, `boolean|object`, `enum`, or an unresolved def name.
fn kind(node: &J, defs: &J, depth: usize, overview: bool) -> String {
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
    // Keep full JSON type names on focused queries and in the actual schema.
    let short = |t: &str| {
        match t {
            "integer" => "int",
            "boolean" if overview => "bool",
            "object" if overview => "obj",
            "string" if overview => "str",
            _ => t,
        }
        .to_owned()
    };
    if let Ok(ts) = n["type"].items() {
        let joined: Vec<String> = ts.iter().filter_map(|t| t.s().ok()).map(short).collect();
        return joined.join("|") + &bounds(n);
    }
    match n["type"].s() {
        Ok("array") => {
            let min = n["minItems"].u().ok().filter(|&a| a > 0);
            let len = match (min, n["maxItems"].u().ok()) {
                (Some(a), Some(b)) if a == b => format!("[{a}]"),
                (Some(a), Some(b)) => format!("[{a}..{b}]"),
                (Some(a), None) => format!("[{a}..]"),
                (None, Some(b)) => format!("[..{b}]"),
                (None, None) => String::new(),
            };
            let item = kind(&n["items"], defs, depth + 1, overview);
            if overview && item == "obj" {
                if len.is_empty() {
                    "obj[]".to_owned()
                } else {
                    format!("obj{len}")
                }
            } else {
                format!("array<{item}>{len}")
            }
        }
        Ok(t) => short(t) + &bounds(n),
        Err(_) if n["enum"] != J::Null => "enum".into(),
        Err(_) if n["const"] != J::Null => format!("const {}", n["const"].dump()),
        Err(_) => {
            let alts: Vec<String> = ["oneOf", "anyOf"]
                .into_iter()
                .flat_map(|k| n[k].list().unwrap_or(&[]))
                .map(|v| kind(v, defs, depth + 1, overview))
                .collect();
            if alts.is_empty() {
                "any".into()
            } else {
                alts.join("|")
            }
        }
    }
}

/// One-line field summary: type, nested field count, enum values (a long list as its count unless
/// `all_values`), default.
fn brief(node: &J, defs: &J, all_values: bool) -> String {
    let n = deref(node, defs);
    let mut s = kind(node, defs, 0, !all_values);
    let count = props_of(n, defs, 0).len();
    if count > 0 {
        s.push_str(&format!(" ({count} fields)"));
    }
    if let Ok(vals) = n["enum"].items() {
        let joined = vals
            .iter()
            .map(|v| v.s().map_or_else(|_| v.dump(), str::to_owned))
            .collect::<Vec<_>>()
            .join("|");
        s.push_str(&if all_values || joined.len() <= 240 {
            format!("{{{joined}}}")
        } else {
            format!("{{{} values}}", vals.len())
        });
    }
    with_default(s, node, defs)
}

fn with_default(mut s: String, node: &J, defs: &J) -> String {
    let default = default_of(node, defs);
    if *default != J::Null {
        s.push_str(" =");
        s.push_str(&default.dump());
    }
    s
}

/// A field's `default`: its own (a `$ref` field may set one) or its def's; `null` if neither has one.
fn default_of<'a>(node: &'a J, defs: &'a J) -> &'a J {
    if node["default"] != J::Null {
        &node["default"]
    } else {
        &deref(node, defs)["default"]
    }
}

/// Default per name of an op's `thresholds` object: the field's own default, or the number defaults
/// of its sub-fields (`warn`, `fail`); names with neither are left out.
fn threshold_defaults(node: &J, defs: &J) -> BTreeMap<String, J> {
    props_of(node, defs, 0)
        .into_iter()
        .filter_map(|(k, v)| {
            let own = default_of(v, defs);
            if *own != J::Null {
                return Some((k.to_owned(), own.clone()));
            }
            let sub: BTreeMap<String, J> = props_of(v, defs, 0)
                .into_iter()
                .filter(|(_, sv)| matches!(default_of(sv, defs), J::Num(_)))
                .map(|(sk, sv)| (sk.to_owned(), default_of(sv, defs).clone()))
                .collect();
            (!sub.is_empty()).then(|| (k.to_owned(), J::Obj(sub)))
        })
        .collect()
}

/// One level of a field: its description/required/enum plus a [`brief`] line per sub-field; a
/// field the caller `asked` for lists its sub-fields' enum values in full.
fn expand(node: &J, defs: &J, asked: bool, compact: bool) -> J {
    let n = deref(node, defs);
    let item = item_or_self(n, defs);
    let mut out = BTreeMap::new();
    for k in ["description", "required", "enum"] {
        // A `$ref` field's own description (e.g. a shot_vector's frame) wins over the def's.
        let v = [node, n, item]
            .into_iter()
            .map(|s| &s[k])
            .find(|v| **v != J::Null);
        if let Some(v) = v {
            out.insert(k.to_owned(), v.clone());
        }
    }
    let props = selectable(n, defs);
    if props.is_empty() {
        // The enum is already present as a structured list on the selected field.
        let ty = st(&with_default(kind(node, defs, 0, false), node, defs));
        if out.is_empty() {
            return ty;
        }
        out.insert("type".to_owned(), ty);
    } else {
        let mut ty = kind(n, defs, 0, false);
        if compact {
            ty = with_default(ty, node, defs);
            // Keep selected leaf descriptions intact. For groups, retain short rules and units.
            if let Some(J::Str(d)) = out.get_mut("description")
                && d.len() > 240
            {
                *d = d
                    .split(". ")
                    .filter(|s| {
                        ["Units:", "Default ", "Omitted:", "Requires "]
                            .into_iter()
                            .any(|key| s.starts_with(key))
                            || s.contains(" must ")
                    })
                    .collect::<Vec<_>>()
                    .join(". ");
                if d.is_empty() {
                    out.remove("description");
                }
            }
        }
        out.insert("type".to_owned(), st(&ty));
        let fields: BTreeMap<String, J> = props
            .into_iter()
            .map(|(k, v)| {
                let mut line = field_line(v, defs, asked, compact);
                if k == "*" && !line.contains(" | ") {
                    line.push_str(" | value per map key");
                }
                (k.to_owned(), J::Str(line))
            })
            .collect();
        out.insert("fields".to_owned(), J::Obj(fields));
    }
    J::Obj(out)
}

/// A field's summary line: its `title`, else the first sentence of its description when that fits
/// (80 bytes).
fn gist<'a>(node: &'a J, defs: &'a J) -> Option<&'a str> {
    let nodes = [node, deref(node, defs)];
    if let Some(t) = nodes.into_iter().find_map(|n| n["title"].s().ok()) {
        return Some(t);
    }
    let d = description_of(node, defs)?;
    let end = d
        .match_indices(". ")
        .map(|(i, _)| i)
        .find(|&i| !d[..i].ends_with("e.g") && !d[..i].ends_with("i.e"))
        .unwrap_or(d.len());
    let s = d[..end].trim_end_matches('.');
    (!s.is_empty() && s.len() <= 80).then_some(s)
}

/// A field's description: its own (a `$ref` field may carry one), else its def's.
fn description_of<'a>(node: &'a J, defs: &'a J) -> Option<&'a str> {
    [node, deref(node, defs)]
        .into_iter()
        .find_map(|n| n["description"].s().ok())
}

/// The one-line field summary of describe and search: `<brief> | <gist>`, plus ` (default <v>)`
/// when the default is only in a later sentence of the description ([`hidden_default`]).
fn field_line(node: &J, defs: &J, all_values: bool, compact: bool) -> String {
    let mut line = brief(node, defs, all_values);
    let g = gist(node, defs).filter(|g| !compact || has_field_rule(g));
    if let Some(g) = g {
        line.push_str(" | ");
        line.push_str(g);
    }
    if let Some(v) = hidden_default(node, defs, g.unwrap_or("")) {
        line.push_str(&format!(" (default {v})"));
    }
    line
}

/// ponytail: prose cues are approximate until the schema has structured units. A selected
/// leaf still shows its full text.
fn has_field_rule(gist: &str) -> bool {
    gist.contains(['=', '<', '>', '%'])
        || gist.contains("..")
        || gist
            .to_ascii_lowercase()
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|w| {
                ["m", "metre", "metres", "meter", "meters", "cm", "mm", "km"].contains(&w)
                    || [
                        "s", "ms", "second", "seconds", "hz", "fps", "frame", "frames",
                    ]
                    .contains(&w)
                    || ["deg", "degree", "degrees", "rad", "radian", "radians"].contains(&w)
                    || ["px", "pixel", "pixels", "texel", "texels", "em", "ndc"].contains(&w)
                    || ["fraction", "ratio", "multiplier", "units", "world", "local"].contains(&w)
                    || ["srgb", "linear", "hdr", "default", "omitted", "absent"].contains(&w)
                    || ["must", "only", "requires", "unique", "required"].contains(&w)
            })
}

/// The value of the first description clause starting with `Default`/`Omitted` (`Default 0.02.`,
/// `; omitted = 8.5`, `, default 512`), up to 40 bytes; none when the line already shows a default (schema
/// `default`, or "default"/"omitted" in the visible `gist`).
fn hidden_default<'a>(node: &'a J, defs: &'a J, gist: &str) -> Option<&'a str> {
    let g = gist.to_ascii_lowercase();
    if *default_of(node, defs) != J::Null || g.contains("default") || g.contains("omitted") {
        return None;
    }
    description_of(node, defs)?
        .split("; ")
        .flat_map(|c| c.split(". "))
        // `, default 512` mid-clause, without cutting a list value such as `default [90, 120]`
        .flat_map(|c| {
            let mut parts = vec![c];
            for k in [", default ", ", Default ", ", omitted ", ", Omitted "] {
                parts.extend(c.match_indices(k).map(|(i, _)| &c[i + 2..]));
            }
            parts
        })
        .find_map(|c| {
            let rest = ["Default", "default", "Omitted", "omitted"]
                .into_iter()
                .find_map(|k| c.trim_start().strip_prefix(k))?;
            // a whole word only: not `Defaults to`, `Default, up to 6 bones`
            let rest = rest.strip_prefix([' ', ':', '='])?;
            let rest = rest.trim_start_matches([' ', ':', '=']);
            let rest = rest.strip_prefix("is ").unwrap_or(rest);
            // drop a trailing aside: `5% of the bounds diagonal (a miss falls back ..)`
            let v = rest.split(" (").next().unwrap_or(rest);
            // `default none: v = ..` -> `none`
            let v = v
                .split(": ")
                .next()
                .unwrap_or(v)
                .trim()
                .trim_end_matches('.');
            // `(.., default 0.70)`: the clause closes a parenthesis the value did not open
            Some(match v.strip_suffix(')') {
                Some(inner) if !inner.contains('(') => inner,
                _ => v,
            })
        })
        .filter(|v| !v.is_empty() && v.len() <= 40)
}

/// Resolves a dotted `--fields` path; a segment under an array field names an item property.
fn field_at<'a>(schema: &'a J, defs: &'a J, op: &str, path: &str) -> R<&'a J> {
    let mut node = schema;
    let mut walked = String::new();
    for seg in path.split('.') {
        let n = deref(node, defs);
        // Most paths use a direct lookup; arrays and alternatives share the search traversal.
        let next = match &n["properties"] {
            J::Obj(props) => props.get(seg),
            _ => None,
        }
        .or_else(|| selectable(n, defs).get(seg).copied());
        let Some(next) = next else {
            if walked.is_empty() {
                return not_a_field(op, seg, node, defs);
            }
            return fail(&format!(
                "{op}: unknown field '{walked}{seg}' in --fields{}",
                field_hint_text(seg, node, defs, &walked)
            ));
        };
        node = next;
        walked.push_str(seg);
        walked.push('.');
    }
    Ok(node)
}

/// Every `--fields` path of `op`; one error lists each bad path with its own hint, so a single retry
/// can fix them all (the call fails as a whole, like validation, instead of answering in part).
fn resolve_fields<'a>(schema: &'a J, defs: &'a J, op: &str, paths: &[String]) -> R<Vec<&'a J>> {
    let (found, bad): (Vec<_>, Vec<_>) = paths
        .iter()
        .map(|p| field_at(schema, defs, op, p))
        .partition(Result::is_ok);
    if bad.is_empty() {
        return Ok(found.into_iter().flatten().collect());
    }
    let bad: Vec<String> = bad
        .into_iter()
        .filter_map(|e| e.err())
        .map(|e| e.to_string())
        .collect();
    fail(&bad.join(" | "))
}

/// Why the first segment `seg` of a `--fields` path is not a field of `op`, and where it is instead:
/// a paid add-in field, an op of its own, a field one level down, a field of other ops, or a typo.
fn not_a_field<T>(op: &str, seg: &str, node: &J, defs: &J) -> R<T> {
    crate::ext::check_addin(seg, Some(op))?;
    let mut msg = format!("{op}: unknown field '{seg}' in --fields");
    // nested, synonym and near names first: the same hints as a rejected submit
    let hint = field_hint_text(seg, node, defs, "");
    if !hint.is_empty() {
        msg.push_str(&hint);
        return fail(&msg);
    }
    let s = crate::ext::job_schema();
    let owners: Vec<&str> = s["$defs"]
        .obj()?
        .iter()
        .filter_map(|(k, d)| Some((k.strip_prefix("op_")?, d)))
        .filter(|(o, d)| *o != op && d["properties"][seg] != J::Null)
        .map(|(o, _)| o)
        .collect();
    if crate::ops::lookup(seg).is_some() {
        msg.push_str(&format!(
            "; '{seg}' is an op: formframe tool describe --op {seg}"
        ));
    } else if let [first, ..] = owners[..] {
        let also: Vec<&str> = owners[1..].iter().take(3).copied().collect();
        let also = if also.is_empty() {
            String::new()
        } else {
            format!(" (also {})", also.join(", "))
        };
        msg.push_str(&format!(
            "; '{seg}' is a field of the {first} op{also}: formframe tool describe --op {first} --fields {seg}"
        ));
    }
    fail(&msg)
}

/// L3 default: one-level summary of an op's fields (or of each dotted `--fields` path); `--full` uses [`describe_op`].
pub fn describe_op_brief(op: &str, fields: Option<&[String]>, with_result: bool) -> R<J> {
    describe_op_summary(op, fields, with_result, false)
}

pub(crate) fn describe_op_summary(
    op: &str,
    fields: Option<&[String]>,
    with_result: bool,
    compact: bool,
) -> R<J> {
    // A summary borrows only the requested nodes. Only --full needs a copy of reachable defs.
    let s = crate::ext::job_schema();
    let defs = &s["$defs"];
    let (schema, domain) = request_schema(op, defs.obj()?)?;
    let mut out = BTreeMap::new();
    out.insert("op".to_owned(), st(op));
    if let Some(d) = domain {
        out.insert("domain".to_owned(), st(d.id));
        out.insert("doc".to_owned(), doc_of(op, d.doc, fields));
    }
    match fields {
        Some(list) if !list.is_empty() => {
            let mut picked = BTreeMap::new();
            for (path, node) in list.iter().zip(resolve_fields(schema, defs, op, list)?) {
                picked.insert(path.clone(), expand(node, defs, true, compact));
            }
            if schema["required"] != J::Null {
                out.insert("required".to_owned(), schema["required"].clone());
            }
            out.insert("fields".to_owned(), J::Obj(picked));
        }
        _ => {
            out.insert("schema".to_owned(), expand(schema, defs, false, compact));
            // A QA op's built-in thresholds and the rule that turns them into a verdict.
            let t = &schema["properties"]["thresholds"];
            let d = threshold_defaults(t, defs);
            if !d.is_empty() {
                let mut th = obj([("defaults", J::Obj(d))]);
                if let Some(rule) = [t, deref(t, defs)]
                    .into_iter()
                    .map(|n| &n["description"])
                    .find(|v| **v != J::Null)
                {
                    th["rule"] = rule.clone();
                }
                out.insert("thresholds".to_owned(), th);
            }
        }
    }
    if with_result && let Some(res) = result_def(defs.obj()?, op) {
        out.insert("result".to_owned(), expand(res, defs, false, compact));
    }
    out.insert(
        "more".to_owned(),
        st(&format!(
            "formframe tool describe --op {op} --fields <field>[.<sub>] [--full] (* = map key)"
        )),
    );
    Ok(J::Obj(out))
}

pub(crate) fn controls(op: &str, fields: Option<&[String]>) -> R<J> {
    let s = crate::ext::job_schema();
    let defs = &s["$defs"];
    let (schema, _) = request_schema(op, defs.obj()?)?;
    let mut out = obj([("op", st(op))]);
    let mut switches = obj([]);
    let core_shot = op == "shot" && crate::ext::extension_has_result(op).is_none();
    let paths = match fields {
        Some(paths) => paths.iter().map(String::as_str).collect::<Vec<_>>(),
        None if core_shot => vec![
            "",
            "direct",
            "direct.camera",
            "direct.physics",
            "lens",
            "material_overrides",
        ],
        None => vec![""],
    };
    for path in paths {
        let node = if path.is_empty() {
            schema
        } else {
            field_at(schema, defs, op, path)?
        };
        let mut values = BTreeMap::new();
        for (k, n) in selectable(node, defs) {
            let ty = kind(n, defs, 0, false);
            if ty.split('|').any(|s| s == "boolean") && crate::validate::accepts_switch(n, defs) {
                values.insert(k.to_string(), st(&ty));
            }
        }
        switches[if path.is_empty() { "$" } else { path }] = J::Obj(values);
    }
    out["switches"] = switches;
    if fields.is_none() && op == "shot" {
        let mut ext = obj([]);
        for addon in crate::ext::ADDINS {
            let mut info = obj([(
                "registered",
                J::Bool(crate::ext::missing_addin(addon.id).is_none()),
            )]);
            if info["registered"] == J::Bool(false) {
                info["error"] = st("PRO_LICENSE_REQUIRED");
            } else {
                info["fields"] = arr(addon
                    .fields
                    .iter()
                    .filter(|&&k| schema["properties"][k] != J::Null)
                    .map(|k| st(k)));
            }
            ext[addon.id] = info;
        }
        out["addins"] = ext;
        let evidence = if core_shot {
            "applied:true -> applied or preview.applied. "
        } else {
            ""
        };
        out["read"] = st(&format!(
            "{evidence}Types accept both booleans. Omit to inherit. Dependencies still apply. registered means at least one op or field. fields lists shot fields only. License and device unchecked. Use tool search <id> --json for paths."
        ));
    }
    Ok(out)
}

fn search_route(input: &str) -> Option<&'static str> {
    match input.trim() {
        "입체 도형" | "금속 상자" | "gpu 유리" | "gpu solid" | "둥근 상자" => {
            Some("screen_shaders.preset")
        }
        "ff_trace" | "ff_particles" | "다중 반사" | "ff_lit" | "ff_lit_at" | "ff_env"
        | "ff_glass" | "ff_film" | "박막" | "ff_display" | "ff_round_box" | "ff_capsule"
        | "ff_tag" | "ff_hologram" | "ff_crystal" | "홀로그램" | "결정 성장" | "화면 셰이더" => {
            Some("screen_shaders")
        }
        "자석" | "부착" | "충돌 회피" | "회전" | "이동" | "magnet" | "snap" => {
            Some("direct.motion")
        }
        "립싱크" | "입모양" | "lip sync" => Some("direct.lips"),
        "모션" | "부품 이동" => Some("direct.motion"),
        "광원" | "조명" => Some("lighting"),
        "점광원" => Some("point_lights"),
        "스포트라이트" => Some("spot_lights"),
        "모션그래픽" => Some("ui.layers"),
        "충돌음" | "impact sound" => Some("layers.impact_ref_ns"),
        "물리 엔진" | "물리엔진" | "강체" => Some("direct.physics"),
        "중력" | "gravity" => Some("direct.physics.gravity"),
        "충돌" | "접촉" | "collision" | "contact" => Some("direct.physics"),
        "고정 충돌체" | "충돌체" | "collider" => Some("direct.physics.colliders"),
        "마찰" | "friction" => Some("direct.physics.friction"),
        "반발" | "탄성" | "반발계수" | "restitution" => Some("direct.physics.restitution"),
        "점성" | "점도" | "viscosity" => Some("direct.physics.viscosity"),
        "응집력" => Some("direct.physics.cohesion"),
        "밀도" | "질량" => Some("direct.physics.density"),
        "유체"
        | "평면 유체"
        | "2.5d"
        | "2.5d 유체"
        | "2.5d fluid"
        | "2.5d fog"
        | "2.5d smoke"
        | "바닥 안개"
        | "바닥안개"
        | "낮은 안개"
        | "지면 안개"
        | "드라이아이스"
        | "움직이는 안개"
        | "바닥 연기"
        | "연기"
        | "안개 유체"
        | "ground mist"
        | "ground_mist"
        | "ground fog"
        | "low fog"
        | "moving fog"
        | "floor smoke"
        | "dry ice"
        | "地霧"
        | "地面の霧"
        | "低い霧" => Some("vfx_fluid_2d"),
        "초점" | "피사계심도" | "피사계 심도" | "심도" | "depth of field" => {
            Some("dof")
        }
        "초점거리" | "초점 거리" => Some("direct.camera.focal_mm"),
        "조리개" | "f-stop" => Some("direct.camera.f_number"),
        "셔터" | "셔터각" => Some("direct.camera.shutter_deg"),
        "모션 블러" | "모션블러" => Some("lens.motion_blur"),
        "렌즈 심도" | "물리 심도" | "thin lens" => Some("direct.camera.dof"),
        "색수차" => Some("chromatic_aberration"),
        "안개" => Some("fog"),
        "대기" => Some("atmosphere"),
        "바람" => Some("wind"),
        "접촉 그림자" => Some("contact_shadows"),
        "간접광" | "간접 조명" => Some("ssgi"),
        "굴절" | "광학" | "빛 굴절" | "유리 굴절" | "전반사" | "프레넬" | "refraction"
        | "fresnel" => Some("material_overrides.optics"),
        "굴절률" => Some("material_overrides.optics.ior"),
        "분산" | "색분산" => Some("material_overrides.optics.dispersion"),
        "박막 간섭" => Some("material_overrides.optics.film_nm"),
        "물리 재질" | "통합 재질" | "physical material" => Some("physical_material"),
        "적용값" | "적용 상태" | "적용 결과" | "실제 적용" => Some("applied"),
        "음향 차폐" | "소리 차폐" | "장애물 감쇠" | "audio occlusion" => {
            Some("layers.space.occluders")
        }
        "음속" => Some("layers.space.speed_of_sound_mps"),
        "거리 감쇠" => Some("layers.space.rolloff"),
        "공기 흡수" => Some("layers.space.air_k"),
        "상태 저장" => Some("state_out"),
        "상태 복원" => Some("initial_state"),
        "구 충돌" | "구체 충돌" | "solid sphere" => Some("direct.physics.sphere_radius_m"),
        "액체" | "액체 입자" => Some("direct.physics.liquid_radius_m"),
        "렌즈" | "물리 카메라" => Some("direct.camera"),
        "색보정" | "색 보정" | "3d lut" => Some("direct.lut"),
        "측정 파일" | "측정 비교" => Some("facts_out"),
        "지도" | "지리" | "geojson" => Some("ui.layers.path.geojson"),
        "배광" | "배광 파일" | "ies" => Some("spot_lights.ies"),
        "d flip flop" | "d flip-flop" | "dff" | "플립플롭" | "타이밍도" | "파형" => {
            Some("ui.layers.timing")
        }
        "진리표" => Some("ui.layers.truth_table"),
        "논리게이트" => Some("ui.layers.gate"),
        "조립" | "분해" | "explode" | "assembly" | "reassemble" => Some("direct.motion"),
        "초점 이동" | "rack focus" => Some("dof.focus_keys"),
        "시네마" | "카메라 이동" => Some("camera.move"),
        "반사" | "빛 반사" => Some("ssr"),
        "금속" | "유리" | "재질" => Some("material_overrides"),
        "음악 반응" | "오디오 반응" => Some("ui.layers.audio_react"),
        "계측" | "전수 측정" => Some("ui.measure"),
        _ => None,
    }
}

// Resolve an exact synonym directly instead of walking the full schema per term.
pub(crate) fn compact_route(term: &str, only_op: Option<&str>) -> Option<J> {
    let input = term.to_lowercase();
    let (op, path) = match input.as_str() {
        "배선" | "우회배선" | "압출" | "글자압출" => ("make-model", "parts"),
        _ => match search_route(&input)? {
            p if p.starts_with("layers.") => ("sound", p),
            p => ("shot", p),
        },
    };
    if only_op.is_some_and(|s| s != op) {
        return None;
    }
    let schema = crate::ext::job_schema();
    let defs = &schema["$defs"];
    field_at(&defs[format!("op_{op}").as_str()], defs, op, path).ok()?;
    Some(arr([st(&format!("{op}.{path}"))]))
}

/// `tool search <word>.. [--op <op>] [--limit N]`: the ops and request fields whose
/// path, title, description or enum values hold every word, case and `_` `-` `.` ignored; when none
/// holds them all, those holding the most words (`partial`), if that is at least half of them. Fields rank by where the words are:
/// path, then the describe line, then only the rest of the description (the line then shows the
/// sentence that matched); a line several ops share prints once.
pub fn search(words: &[String], only_op: Option<&str>, limit: usize) -> R<J> {
    let norm = |t: &str| t.to_lowercase().replace(['_', '-', '.'], " ");
    let input = words.join(" ").to_lowercase();
    if only_op.is_none()
        && matches!(
            input.trim(),
            "shortform" | "playbook" | "playbook_shortform" | "숏폼" | "플레이북"
        )
    {
        return Ok(obj([
            ("query", arr(input.split_whitespace().map(st))),
            ("ops", arr([])),
            ("fields", arr([])),
            ("cli", st("formframe playbook list")),
            ("module", st(crate::ext::SHORTFORM.id)),
            ("more", st(&crate::ext::SHORTFORM.offer())),
            ("total", num(1)),
        ]));
    }
    if only_op.is_none_or(|op| op == "shot")
        && matches!(
            norm(&input)
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .as_str(),
            "실사화"
                | "실사"
                | "사진처럼"
                | "photoreal"
                | "photorealistic"
                | "realistic"
                | "photorealism"
                | "pathtrace"
                | "path tracing"
                | "cycles"
        )
    {
        let usage = "formframe shot shot.json --photoreal on";
        let shot = obj([
            ("op", st("shot")),
            ("command", st(usage)),
            (
                "description",
                st(&format!(
                    "{usage} (Free Core) requires a Path runtime. AI agents: follow formframe guide to detect hardware, prepare the runtime and verify output. Static GLB only, with camera animation only. Use --photoreal off for normal rendering."
                )),
            ),
        ]);
        return Ok(obj([
            ("query", arr(input.split_whitespace().map(st))),
            ("ops", arr(std::iter::once(shot).take(limit))),
            ("fields", arr([])),
            ("total", num(1)),
        ]));
    }
    let s = crate::ext::job_schema();
    let defs = &s["$defs"];
    // An op without the routed field is searched for the caller's own word. A Korean word keeps
    // its route: the schema is English, so only the routed words can match there.
    let route = search_route(&input).filter(|path| {
        only_op.is_none_or(|op| {
            !input.is_ascii()
                || field_at(&defs[format!("op_{op}").as_str()], defs, op, path).is_ok()
        })
    });
    let terms = input
        .split_whitespace()
        .map(|w| match w {
            "압출" | "글자압출" => "extrude2d",
            "배선" | "우회배선" => "tube avoid",
            "모따기" => "bevel",
            "카메라" => "camera",
            "물리" => "physics",
            "그림자" => "shadow",
            "조명" | "광원" => "light",
            "마스크" => "mask",
            "질감" => "texture",
            "아이콘" => "icon",
            "목업" => "mockup",
            "차트" => "chart",
            "효과음" => "sound",
            "자막" => "subtitles",
            "글자" => "text",
            "전환" => "transition",
            "파티클" | "입자" => "particles",
            "반사" => "reflection",
            "노출" => "exposure",
            "모션블러" => "motion blur",
            _ => w,
        })
        .collect::<Vec<_>>()
        .join(" ");
    let query: Vec<String> = norm(route.unwrap_or(&terms))
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    if query.is_empty() {
        return fail("usage: formframe tool search <word>... [--op <op>] [--limit N]");
    }
    let hits = |t: &str| {
        let t = norm(t);
        query.iter().filter(|w| t.contains(w.as_str())).count()
    };
    let groups = domain_op_names();
    let mut ops: Vec<&str> = DOMAINS
        .iter()
        .flat_map(|d| groups[d.id].iter().copied())
        .collect();
    if let Some(op) = only_op {
        if !ops.contains(&op) {
            let mut msg = format!("unknown op '{op}'; run: formframe tool index");
            if let Some(sugg) = suggest_closest(op, ops) {
                msg.push_str(&format!("; did you mean '{sugg}'?"));
            }
            return fail(&msg);
        }
        ops.retain(|o| *o == op);
    }
    // Multi-word add-in names are identifiers (terra_fsi must not match terrain).
    let addin = crate::ext::addin_for(&input);
    let exact_addin = addin.filter(|_| query.len() > 1);
    // (words held, row)
    let mut op_rows: Vec<(usize, J)> = Vec::new();
    // Only group equal matches: two ops can share a short line but differ in the full description.
    let mut found: BTreeMap<(String, String), (usize, u8, Vec<&str>)> = BTreeMap::new();
    let tools: Vec<_> = MEASUREMENTS
        .iter()
        .filter(|_| only_op.is_none() && exact_addin.is_none())
        .filter(|m| hits(&format!("{} {} {}", m.name, m.summary, m.frames)) == query.len())
        .collect();
    let mut most = if tools.is_empty() { 0 } else { query.len() };
    for &op in &ops {
        let op_def = &defs[format!("op_{op}").as_str()];
        let desc = op_def["description"].s().unwrap_or("");
        let k = if let Some(module) = exact_addin {
            if module.ops.contains(&op) {
                query.len()
            } else {
                0
            }
        } else if route.is_some() && norm(op).split_whitespace().any(|w| w == input) {
            // `contact` routes to direct.physics but also names the contact-detect op
            query.len()
        } else {
            hits(&format!("{op} {desc}"))
        };
        if k > 0 {
            op_rows.push((k, obj([("op", st(op)), ("description", st(desc))])));
        }
        most = most.max(k);
        let mut visit = |path: &str, v: &J| {
            let n = deref(v, defs);
            let enums: Vec<String> = [&n["enum"], &deref(&n["items"], defs)["enum"]]
                .into_iter()
                .flat_map(|e| e.list().unwrap_or(&[]))
                .map(|e| e.s().map_or_else(|_| e.dump(), str::to_owned))
                .collect();
            let title = [v, n].into_iter().find_map(|x| x["title"].s().ok());
            let desc = description_of(v, defs).unwrap_or("");
            let hay = format!("{path} {} {desc} {}", title.unwrap_or(""), enums.join(" "));
            let k = if exact_addin.is_some() {
                query.len()
            } else {
                hits(&hay)
            };
            if k < most || k * 2 < query.len() {
                return;
            }
            most = k;
            let mut line = field_line(v, defs, false, false);
            let rank = if exact_addin.is_some() || hits(path) == k {
                1
            } else if hits(&format!("{path} {line}")) == k {
                2
            } else {
                3
            };
            if rank == 3 {
                // the sentence (or hidden enum value) that holds the most words, shows why it matched
                let best = desc
                    .split(". ")
                    .chain(enums.iter().map(String::as_str))
                    .min_by_key(|c| std::cmp::Reverse(hits(c)));
                if let Some(b) = best {
                    let mut end = b.len().min(120);
                    while !b.is_char_boundary(end) {
                        end -= 1;
                    }
                    line.push_str(" | matched: ");
                    line.push_str(b[..end].trim_end_matches('.'));
                }
            }
            // A literal identifier should outrank incidental matches of its parts.
            let exact = path == input
                || path.rsplit('.').next() == Some(input.as_str())
                || enums.iter().any(|s| s.eq_ignore_ascii_case(&input));
            let e = found.entry((path.to_owned(), line)).or_default();
            if k > e.0 {
                *e = (k, if exact { 0 } else { rank }, Vec::new());
            }
            e.2.push(op);
        };
        if let Some(module) = exact_addin {
            for &path in module.fields {
                let v = &op_def["properties"][path];
                if *v != J::Null {
                    visit(path, v);
                }
            }
        } else {
            search_walk(op_def, defs, &mut String::new(), &mut vec![], &mut visit);
        }
    }
    // one word of three is noise (`tile grid montage` -> any tile field): no answer beats a wrong one
    let best = if most * 2 >= query.len() { most } else { 0 };
    op_rows.retain(|r| r.0 == best);
    if let Some(module) = addin {
        op_rows.sort_by_key(|(_, row)| !module.ops.contains(&row["op"].s().unwrap_or("")));
    }
    let mut rows: Vec<_> = found.into_iter().filter(|(_, e)| e.0 == best).collect();
    rows.sort_by(|((pa, _), a), ((pb, _), b)| (a.1, pa.len(), pa).cmp(&(b.1, pb.len(), pb)));
    let total = rows.len();
    let fields = rows
        .into_iter()
        .take(limit)
        .map(|((path, line), (_, _, by))| {
            obj([
                ("ops", arr(by.into_iter().map(st))),
                ("path", st(&path)),
                ("line", st(&line)),
            ])
        });
    let more = if !tools.is_empty() && total == 0 && op_rows.is_empty() {
        "formframe tool <tool> --help --json"
    } else if best == 0 {
        "no match; browse instead: formframe tool index --json"
    } else {
        "formframe tool describe --op <op> --fields <path>"
    };
    let mut out = obj([
        ("query", arr(query.iter().map(|w| st(w)))),
        ("ops", arr(op_rows.into_iter().take(limit).map(|r| r.1))),
        ("fields", arr(fields)),
        ("total", num(total)),
        ("more", st(more)),
    ]);
    if let Some(module) = addin {
        if crate::ext::missing_addin(&input).is_some() {
            out["more"] = st(&format!(
                "{} add-in not registered in this build (PRO_LICENSE_REQUIRED). Core alternative: {}",
                module.id, module.free_alternative
            ));
        } else if best == 0 {
            out["more"] = st("No registered path in this scope. Search without --op.");
        } else {
            out["more"] = st(
                "Registration does not verify license, device or assets. formframe tool describe --op <op> [--fields <path>] --with-result --json",
            );
        }
    }
    if !tools.is_empty() {
        out["tools"] = arr(tools
            .into_iter()
            .take(limit)
            .map(|m| obj([("tool", st(m.name)), ("usage", st(&m.usage()))])));
    }
    if best > 0 && best < query.len() {
        out["partial"] = st(&format!(
            "no row holds every word; these hold {best} of {}",
            query.len()
        ));
    }
    if let Some(path) = route
        && out["fields"]
            .items()?
            .iter()
            .any(|e| e["path"].s().ok() == Some(path))
    {
        out["matched_path"] = st(path);
        if path == "vfx_fluid_2d" {
            out["more"] = st("formframe tool template ground_mist --json");
        }
        if path == "screen_shaders" {
            out["screen"] = st(
                "ff_lit_at(worldPoint,albedo,rough,metal,normal), ff_lit(albedo,rough,metal,normal), ff_env(dir,rough), ff_glass(incident,normal,iorRGB,rough), ff_film(cosIncident,filmIOR,baseIOR,thicknessNm), ff_display(linearRGB), ff_round_box(p,halfSize,bevel), ff_capsule(p,a,b,r), ff_crystal(p,r,h,growth), ff_hologram(p,n,viewDir,pitch,speed), ff_tag(objectId,materialId,depthM) for facts_out, ff_particles(p,radius,blend) on first 64 actor roots. Define float ff_sdf(vec3 p) for ff_trace(uv,farM,albedo,rough,metal,bounces0to4). Reads shadows, no depth/ID/SSR writes.",
            );
            out["mesh"] = st(
                "material_overrides.custom_shader: ff_lit(albedo,rough,metal,normal), ff_env(dir,rough)",
            );
        }
    }
    if only_op.is_none_or(|op| op == "shot")
        && let Some(note) = crate::recommend::pro::search(&input)
    {
        out["quality_gap"] = note;
    }
    Ok(out)
}

/// Only stop at a cycle on this path. A shared definition can occur under several field names.
fn search_walk<'a>(
    node: &'a J,
    defs: &'a J,
    path: &mut String,
    ancestors: &mut Vec<&'a J>,
    visit: &mut dyn FnMut(&str, &'a J),
) {
    let n = deref(node, defs);
    // Distinct arrays can refer to the same recursive item (e.g. UI layers in groups).
    let item = item_or_self(n, defs);
    if ancestors.iter().any(|&a| std::ptr::eq(a, item)) {
        return;
    }
    ancestors.push(item);
    let start = path.len();
    for (k, v) in selectable(n, defs) {
        if start == 0 && k == "op" {
            continue;
        }
        if start > 0 {
            path.push('.');
        }
        path.push_str(k);
        visit(path, v);
        search_walk(v, defs, path, ancestors, visit);
        path.truncate(start);
    }
    ancestors.pop();
}

/// Built-in examples for shot fields outside the default lookdev workflow.
const SHOT_FIELD_DOCS: &[(&str, &str)] = &[
    ("script", DIALOGUE_TEMPLATE),
    ("actors.stage", DIALOGUE_TEMPLATE),
    ("coverage", DIALOGUE_TEMPLATE),
    ("ui", "formframe tool template mograph --json"),
    ("vfx_combustion", VFX_TEMPLATE),
    ("vfx_particles", VFX_TEMPLATE),
    ("vfx_sort", VFX_TEMPLATE),
    ("vfx_trails", VFX_TEMPLATE),
    ("ribbon_trails", VFX_TEMPLATE),
];

/// Link to the operation itself unless a more specific example is available.
fn doc_of<'a>(op: &str, domain_doc: &'a str, fields: Option<&[String]>) -> J {
    if !matches!(op, "shot" | "make-model" | "batch") {
        return st(&format!("formframe tool template {op} --minimal --json"));
    }
    let mut docs: Vec<&'a str> = Vec::new();
    for f in fields.unwrap_or_default() {
        let doc = SHOT_FIELD_DOCS
            .iter()
            .find(|(p, _)| {
                op == "shot"
                    && f.strip_prefix(p)
                        .is_some_and(|r| r.is_empty() || r.starts_with('.'))
            })
            .map_or(domain_doc, |(_, d)| d);
        if !docs.contains(&doc) {
            docs.push(doc);
        }
    }
    match docs[..] {
        [] => st(domain_doc),
        [one] => st(one),
        _ => arr(docs.into_iter().map(st)),
    }
}

/// Tree-shaken JSON Schema slice covering all ops in a domain.
pub fn describe_domain(id: &str, with_result: bool) -> R<J> {
    let Some(spec) = find_domain(id) else {
        return domain(id); // reuse exact error formatting
    };
    let s = crate::ext::job_schema();
    let all_defs = s["$defs"].obj()?;
    let mut root_keys = Vec::new();
    let mut op_refs = Vec::new();
    for &op in &domain_op_names()[spec.id] {
        let ok = format!("op_{op}");
        op_refs.push(obj([("$ref", st(&format!("#/$defs/{ok}")))]));
        root_keys.push(ok);
        if with_result && result_def(all_defs, op).is_some() {
            root_keys.push(format!("result_{op}"));
        }
    }
    root_keys.retain(|k| all_defs.contains_key(k));
    let root_refs: Vec<&J> = root_keys.iter().filter_map(|k| all_defs.get(k)).collect();
    let mut merged = shake_defs(&root_refs, all_defs);
    for k in root_keys {
        merged[k.as_str()] = all_defs[&k].clone();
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
        ("$defs", merged),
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
    let s = crate::ext::job_schema();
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

    // `synth_value` does not know the op; name the file type this op writes.
    if let Some(out) = map.get_mut("output")
        && let Some((_, ext)) = crate::ops::lookup(op).and_then(|o| o.batch_product(&J::Null))
    {
        *out = st(&format!("out.{ext}"));
    }

    if crate::ext::extension_has_result(op).is_some() {
        return Ok(J::Obj(map));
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
                            (
                                "box",
                                obj([
                                    ("size", arr([st("5cm"), st("80cm"), st("1cm")])),
                                    ("bevel", st("2mm")),
                                ]),
                            ),
                            (
                                "attach",
                                obj([("to", st("handle.top")), ("own", st("bottom"))]),
                            ),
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
            if !minimal {
                map.insert("mode".into(), st("skin_aware"));
                map.insert("ratio".into(), J::Num(0.75));
                map.insert("unwrap_uv".into(), J::Bool(true));
            }
        }
        "bake-maps" => {
            map.entry("high".into()).or_insert_with(|| st("high.glb"));
            map.entry("low".into()).or_insert_with(|| st("low.glb"));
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
            // auto fills stage, camera and exposure the job leaves open; a look_preset would close the stage
            map.insert("auto".into(), J::Bool(true));
            if !minimal {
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
            if !minimal {
                map.insert("look_preset".into(), st("modeling_catchlight"));
                map.insert(
                    "passes".into(),
                    arr([st("rgb"), st("zebra"), st("curvature")]),
                );
            }
        }
        "compare" => {
            if !minimal {
                map.insert("quality".into(), st("balanced"));
            }
        }
        "sheet" => {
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
            if !minimal {
                map.insert("size".into(), num(800));
            }
        }
        "trails" => {
            // trails needs markers, groups or the whole skeleton to draw anything
            map.insert("skeleton".into(), J::Bool(true));
        }
        "edit" => {
            map.insert("width".into(), num(640));
            map.insert("height".into(), num(360));
            map.insert(
                "clips".into(),
                arr([obj([
                    ("color", arr([num(24), num(36), num(56)])),
                    ("duration_s", num(1)),
                ])]),
            );
        }
        "sound" => {
            map.insert("output".into(), st("out.wav"));
            map.insert("duration_s".into(), num(1));
            map.insert(
                "layers".into(),
                arr([obj([("id", st("cue")), ("preset", st("impact"))])]),
            );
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

/// Generates ready-to-edit JSON templates for curated workflows or any op.
pub fn template(name: Option<&str>, minimal: bool) -> R<J> {
    let target = name.unwrap_or("list");
    if target == "list" {
        let mut by_dom = BTreeMap::new();
        for (id, names) in domain_op_names() {
            by_dom.insert(id.to_owned(), arr(names.into_iter().map(st)));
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
    crate::ext::check_addin(target, None)?;
    let close = suggest(
        target,
        workflow_names().chain(crate::ops::OPS.iter().map(|d| d.name)),
    );
    let mut msg = format!("unknown op or workflow '{target}'");
    if !close.is_empty() {
        msg.push_str(&format!("; did you mean '{}'?", close.join("', '")));
    }
    let all: Vec<&str> = workflow_names().collect();
    msg.push_str(&format!(
        "; workflows: {}; ops: formframe tool template list --json",
        all.join(", ")
    ));
    fail(&msg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ground_mist_is_discoverable_without_knowing_the_field() {
        for phrase in ["바닥 안개", "ground fog", "2.5D fluid", "地霧"] {
            let result = search(&[phrase.into()], Some("shot"), 1).unwrap();
            assert_eq!(result["matched_path"], st("vfx_fluid_2d"));
            assert!(result["more"].s().unwrap().contains("ground_mist"));
            assert_eq!(
                compact_route(phrase, None).unwrap(),
                arr([st("shot.vfx_fluid_2d")])
            );
        }
        let shot = template(Some("ground_mist"), true).unwrap();
        assert_eq!(
            shot["vfx_fluid_2d"].items().unwrap()[0]["volumetric"],
            J::Bool(true)
        );
        assert_eq!(compact_route("안개", None).unwrap(), arr([st("shot.fog")]));
    }

    #[test]
    fn photoreal_search_points_to_the_shot_switch() {
        for term in [
            "사진처럼",
            "실사화",
            "Cycles",
            "path tracing",
            "photorealistic",
        ] {
            let result = search(&[term.into()], Some("shot"), 1).unwrap();
            let hit = &result["ops"].items().unwrap()[0];
            assert_eq!(hit["op"], st("shot"));
            assert!(
                hit["description"]
                    .s()
                    .unwrap()
                    .starts_with("formframe shot shot.json --photoreal on")
            );
        }
    }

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
    fn input_subsets_match_every_operation_and_all_its_references() {
        let defs = schema()["$defs"].obj().unwrap();
        assert_eq!(DEFINITION_INDEX.len(), defs.len());
        for (key, def) in defs {
            assert_eq!(indexed_definition(key).as_ref(), Some(def), "{key}");
        }
        for (name, spec) in defs.iter().filter(|(k, _)| k.starts_with("op_")) {
            let subset = input_subset(name).unwrap();
            let J::Obj(mut expected) = shake_defs(&[spec], defs) else {
                unreachable!()
            };
            expected.insert(name.clone(), spec.clone());
            assert_eq!(subset, J::Obj(expected), "{name}");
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
                // shot's result schema carries the growing report set (locomotion, readability,
                // 6dof, cost, framing-qa); about 46 KB as of 2026-12-11, 51.7 KB once every
                // input field got a describe gist (2026-12-12)
                56_000usize,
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
    fn media_templates_run_without_external_assets() {
        for minimal in [true, false] {
            for op in ["edit", "sound"] {
                let mut job = template(Some(op), minimal).unwrap();
                job["dry_run"] = J::Bool(true);
                if op == "edit" {
                    crate::edit::execute(&job).unwrap();
                } else {
                    assert_eq!(job["output"], st("out.wav"));
                    crate::sound::execute(&job).unwrap();
                }
            }
        }
    }

    #[test]
    fn every_op_and_workflow_template_passes_validation() {
        for d in DOMAINS {
            for op in domain_ops(d.id) {
                if !matches!(op, "shot" | "make-model" | "batch") {
                    let doc = doc_of(op, d.doc, None);
                    let name = doc.s().unwrap().split_whitespace().nth(3).unwrap();
                    assert_eq!(template(Some(name), true).unwrap()["op"], st(op));
                }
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

    #[test]
    fn unknown_field_hints_reach_nested_and_synonym_names() {
        let defs = &schema()["$defs"];
        let hints = |op: &str, q: &str| field_hints(q, &defs[format!("op_{op}").as_str()], defs);
        assert_eq!(hints("shot", "radial_blur"), ["lens.radial_blur"]);
        assert_eq!(
            hints("shot", "bloom_threshold"),
            ["bloom.threshold", "light_keys.bloom_threshold"]
        );
        assert_eq!(hints("edit", "event_sfx"), ["event_audio"]);
        let thresholds = &defs["op_mesh-qa"]["properties"]["thresholds"];
        assert_eq!(
            field_hints("sliver_ratio", thresholds, defs)
                .first()
                .unwrap(),
            "sliver_face_ratio"
        );
        assert!(
            hints("shot", "focal_length")
                .iter()
                .all(|h| !h.ends_with(".length"))
        );
        for e in [
            describe_op_brief("shot", Some(&["radial_blur".to_owned()]), false),
            describe_op("shot", Some(&["radial_blur".to_owned()]), false),
        ] {
            let e = e.unwrap_err().to_string();
            assert!(e.contains("did you mean 'lens.radial_blur'?"), "{e}");
        }
        let e = describe_op_brief("edit", Some(&["event_sfx".to_owned()]), false).unwrap_err();
        assert!(e.to_string().contains("did you mean 'event_audio'?"), "{e}");
    }
}

#[test]
fn photoreal_search_normalizes_whitespace() {
    let usage = "formframe shot shot.json --photoreal on";
    let photoreal: [&[&str]; 7] = [
        &["Path", "Tracing"],
        &["PATH-TRACING"],
        &["Path_Tracing"],
        &["  Cycles  "],
        &["사진처럼"],
        &["PhotoRealistic"],
        &["  path ", " tracing "],
    ];
    for words in photoreal {
        let owned: Vec<String> = words.iter().map(|w| w.to_string()).collect();
        let joined = owned.join(" ").to_lowercase();
        for limit in [0usize, 1, 3] {
            let result = search(&owned, Some("shot"), limit).unwrap();
            let ops = result["ops"].items().unwrap();
            assert_eq!(
                ops.len(),
                limit.min(1),
                "{words:?} limit={limit}: photoreal shortcut missed or ignored limit: {}",
                result.dump()
            );
            assert_eq!(result["total"], num(1), "{words:?}: {}", result.dump());
            assert_eq!(result["fields"], arr([]), "{words:?}");
            assert_eq!(
                result["query"],
                arr(joined.split_whitespace().map(st)),
                "{words:?}: query must be whitespace-normalized words"
            );
            if limit > 0 {
                assert_eq!(ops[0]["op"], st("shot"), "{words:?}");
                assert_eq!(ops[0]["command"], st(usage), "{words:?}");
                assert!(
                    ops[0]["description"].s().unwrap().starts_with(usage),
                    "{words:?}: {}",
                    ops[0].dump()
                );
            }
        }
    }
    let fog: [&[&str]; 5] = [
        &["Ground Fog"],
        &["GROUND FOG"],
        &["ground", "fog"],
        &["2.5d FLUID"],
        &["바닥 안개"],
    ];
    for words in fog {
        let owned: Vec<String> = words.iter().map(|w| w.to_string()).collect();
        let result = search(&owned, Some("shot"), 1).unwrap();
        assert_eq!(
            result["matched_path"],
            st("vfx_fluid_2d"),
            "{words:?}: {}",
            result.dump()
        );
        assert!(
            result["more"].s().unwrap().contains("ground_mist"),
            "{words:?}: {}",
            result.dump()
        );
        assert_eq!(
            compact_route(&owned.join(" "), None).unwrap(),
            arr([st("shot.vfx_fluid_2d")]),
            "{words:?}"
        );
    }
}
