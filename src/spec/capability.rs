//! Capability map, `@facet` drilldown groups, reactive affordance packing,
//! and self-healing alias table derived from the `src/spec/` SSOT.

use crate::spec::{DOMAINS, OPS, PRESET_SPECS};
use crate::{J, arr, st};
use std::collections::{BTreeMap, BTreeSet};

pub const MAX_AFFORDANCES: usize = 4;
pub const MAX_AFFORDANCES_BYTES: usize = 120;

/// A named capability group on an operation for `@facet` schema drilldown.
pub struct CapabilityFacetSpec {
    pub tag: &'static str,
    pub op: &'static str,
    pub summary: &'static str,
    pub fields: &'static [&'static str],
    pub cli_note: Option<&'static str>,
}

/// All 12 core capability facets mapped onto their owning ops and field paths.
pub const CAPABILITY_FACETS: &[CapabilityFacetSpec] = &[
    CapabilityFacetSpec {
        tag: "@camera_rig",
        op: "shot",
        summary: "Camera framing, keyframes, follow tracking, drift/shake, DOF, lens, and coverage.",
        fields: &[
            "camera",
            "camera_keys",
            "follow_actor",
            "handheld_drift",
            "shake",
            "dof",
            "lens",
            "coverage",
        ],
        cli_note: None,
    },
    CapabilityFacetSpec {
        tag: "@camera_rig",
        op: "framing-qa",
        summary: "Zero-render framing, cut, weapon-tip, and 180-degree line-of-action checks.",
        fields: &[
            "camera",
            "camera_keys",
            "cuts",
            "follow_actor",
            "weapon_tips",
            "line_of_action",
        ],
        cli_note: None,
    },
    CapabilityFacetSpec {
        tag: "@camera_rig",
        op: "score",
        summary: "Camera motion, framing QA, weapon-tip visibility, and line-of-action scoring.",
        fields: &[
            "camera",
            "camera_keys",
            "framing_qa",
            "weapon_tips",
            "line_of_action",
        ],
        cli_note: None,
    },
    CapabilityFacetSpec {
        tag: "@npr_ink",
        op: "shot",
        summary: "Stylized look presets, ink outlines, cel ramps, wash, rim lighting, and SSS wrap.",
        fields: &[
            "look_preset",
            "outline",
            "cel_ramp",
            "ink_wash",
            "rim_light",
            "sss_wrap",
        ],
        cli_note: None,
    },
    CapabilityFacetSpec {
        tag: "@world_atmo_terrain",
        op: "shot",
        summary: "Atmosphere, fog, god rays, procedural terrain, GPU instancing, wind, HDRI, and background.",
        fields: &[
            "atmosphere",
            "aerial_fog",
            "fog",
            "god_rays",
            "terrain",
            "instances",
            "wind",
            "hdri",
            "background",
        ],
        cli_note: None,
    },
    CapabilityFacetSpec {
        tag: "@procedural_mat",
        op: "shot",
        summary: "Material overrides, unified physical material, keyframes, rain wetness, planar reflections, and screen shaders.",
        fields: &[
            "material_overrides",
            "physical_material",
            "material_keys",
            "surface_rain",
            "planar_reflection",
            "screen_shaders",
        ],
        cli_note: None,
    },
    CapabilityFacetSpec {
        tag: "@action_vfx_fluid",
        op: "shot",
        summary: "Layered VFX effects, weapon/bone trails, particles, combustion, 2.5D fluids, ghost trails, and impact frames.",
        fields: &[
            "vfx_effects",
            "vfx_trails",
            "ribbon_trails",
            "vfx_particles",
            "vfx_combustion",
            "vfx_fluid_2d",
            "ghost_trail",
            "impact_frames",
        ],
        cli_note: None,
    },
    CapabilityFacetSpec {
        tag: "@event_triggers",
        op: "shot",
        summary: "Named marks, proximity and particle/impact triggers, exported events, and physics linking.",
        fields: &[
            "marks",
            "proximity_triggers",
            "vfx_particles.trigger",
            "impact_frames.trigger",
            "events_out",
            "physics_link",
        ],
        cli_note: None,
    },
    CapabilityFacetSpec {
        tag: "@time_warp_hitstop",
        op: "shot",
        summary: "Speed ramps, hitstops, motion blur, and frame-range controls.",
        fields: &[
            "time_scale_keys",
            "hitstops",
            "lens.motion_blur",
            "start_frame",
            "end_frame",
        ],
        cli_note: None,
    },
    CapabilityFacetSpec {
        tag: "@secondary_physics_shell_cloth",
        op: "shot",
        summary: "Spring chains, cloth sway, shell fur/moss dynamics, direct rigid physics, and wind.",
        fields: &[
            "spring_chains",
            "cloth_sway",
            "actors.cloth_sway",
            "shell_dynamics",
            "direct.physics",
            "wind",
        ],
        cli_note: None,
    },
    CapabilityFacetSpec {
        tag: "@secondary_physics_shell_cloth",
        op: "clip-edit",
        summary: "Baked secondary physics, 6DOF solving, and locomotion synthesis.",
        fields: &["bake_physics", "solve_6dof", "locomotion"],
        cli_note: None,
    },
    CapabilityFacetSpec {
        tag: "@state_continuity",
        op: "shot",
        summary: "Cross-shot state handoff, inherited actors, and exported events/camera/light/trajectory tracks.",
        fields: &[
            "initial_state",
            "state_out",
            "actors.inherit_state",
            "events_out",
            "camera_out",
            "light_track_out",
            "trajectory_out",
        ],
        cli_note: None,
    },
    CapabilityFacetSpec {
        tag: "@photoreal_static",
        op: "shot",
        summary: "Static or clip-animated GLB path-traced render inputs for `--photoreal on`.",
        fields: &[
            "model",
            "lighting",
            "camera",
            "camera_keys",
            "exposure",
            "hdri",
            "allow_extension_fallback",
        ],
        cli_note: Some(
            "formframe shot JOB.json --photoreal on (static or clip-animated GLB + camera motion)",
        ),
    },
    CapabilityFacetSpec {
        tag: "@keyposes_ik",
        op: "clip-edit",
        summary: "Keypose synthesis, IK/reach targets, hand poses, clip appending, layers, smoothing, breathing, and gaze.",
        fields: &[
            "keyposes",
            "ik_targets",
            "reach_ik",
            "hand_poses",
            "append_clips",
            "additive_layers",
            "smooth_spans",
            "breathing",
            "idle_sway",
            "look_at",
        ],
        cli_note: None,
    },
    CapabilityFacetSpec {
        tag: "@keyposes_ik",
        op: "shot",
        summary: "Per-actor beats, IK targets, look-at, acting script, and gaze.",
        fields: &[
            "actors.beats",
            "actors.ik_targets",
            "actors.look_at",
            "ik_targets",
            "look_at",
            "script",
            "gaze",
        ],
        cli_note: None,
    },
    CapabilityFacetSpec {
        tag: "@qa_gate_dynamics",
        op: "score",
        summary: "Gate mode, thresholds, contacts, markers, mass preset, hitstops, impacts, grips, penetration, and framing QA.",
        fields: &[
            "output_mode",
            "thresholds",
            "contacts",
            "markers",
            "mass_preset",
            "hitstops",
            "impact_frames",
            "grip_checks",
            "mesh_penetration",
            "framing_qa",
        ],
        cli_note: None,
    },
];

/// Iterate capability facets defined for `op`.
pub fn facets_for_op(op: &str) -> impl Iterator<Item = &'static CapabilityFacetSpec> {
    CAPABILITY_FACETS.iter().filter(move |f| f.op == op)
}

/// Find a specific `@facet` tag defined on `op`.
pub fn find_facet_for_op(op: &str, tag: &str) -> Option<&'static CapabilityFacetSpec> {
    CAPABILITY_FACETS
        .iter()
        .find(|f| f.op == op && f.tag == tag)
}

/// Return all ops that define `tag` in table order.
pub fn find_facet_owners(tag: &str) -> Vec<&'static str> {
    CAPABILITY_FACETS
        .iter()
        .filter(|f| f.tag == tag)
        .map(|f| f.op)
        .collect()
}

/// Return deduplicated list of all `@facet` tags in table order.
pub fn all_facet_tags() -> Vec<&'static str> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for f in CAPABILITY_FACETS {
        if seen.insert(f.tag) {
            out.push(f.tag);
        }
    }
    out
}

/// Render a compact, deterministic capability map from `DOMAINS`, `OPS`,
/// `CAPABILITY_FACETS`, and `PRESET_SPECS` (fits within 2,560 bytes with headroom
/// for `formframe init`'s header).
pub fn render_capability_map() -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "Capability Map ({} domains, {} ops)\n",
        DOMAINS.len(),
        OPS.len()
    ));
    for d in DOMAINS {
        let ops: Vec<&str> = OPS
            .iter()
            .filter(|op| op.domain_id.as_str() == d.id)
            .map(|op| op.name)
            .collect();
        out.push_str(&format!("- {}: {}\n", d.id, ops.join(", ")));
    }
    out.push_str("Facets (tool describe --op <op> --fields @<facet> --json):\n");
    let mut by_op: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for f in CAPABILITY_FACETS {
        by_op.entry(f.op).or_default().push(f.tag);
    }
    for (op, tags) in by_op {
        out.push_str(&format!("- {op}: {}\n", tags.join(", ")));
    }
    let presets: Vec<&str> = PRESET_SPECS.iter().map(|p| p.id).collect();
    out.push_str(&format!(
        "Presets (tool preset <family> <name> --json): {}\n",
        presets.join(", ")
    ));
    out.push_str(
        "Photoreal: formframe shot JOB.json --photoreal on (static or clip-animated GLB + camera motion)\n",
    );
    out
}

/// Compact op -> `["@facet", ...]` JSON map for `tool index --json`.
pub fn facets_index_json() -> J {
    let mut by_op: BTreeMap<String, Vec<J>> = BTreeMap::new();
    for f in CAPABILITY_FACETS {
        by_op.entry(f.op.to_owned()).or_default().push(st(f.tag));
    }
    J::Obj(by_op.into_iter().map(|(k, v)| (k, J::Arr(v))).collect())
}

/// Compact preset family id list for `tool index --json`.
pub fn presets_index_json() -> J {
    arr(PRESET_SPECS.iter().map(|p| st(p.id)))
}

/// Deduplicate preserving order, cap to [`MAX_AFFORDANCES`] items, and drop trailing
/// items until `,"affordances":[...]` fits within [`MAX_AFFORDANCES_BYTES`].
/// Returns `None` when empty.
pub fn pack_affordances(candidates: &[&str]) -> Option<J> {
    let mut seen = BTreeSet::new();
    let mut items = Vec::with_capacity(MAX_AFFORDANCES);
    for &c in candidates {
        // a system without a photoreal worker only gets an error from this command
        let fails = c == "shot --photoreal on" && !crate::pal::sidecar::PHOTOREAL;
        if c.is_empty() || fails || !seen.insert(c) {
            continue;
        }
        items.push(st(c));
        if items.len() == MAX_AFFORDANCES {
            break;
        }
    }
    let mut bytes = r#","affordances":[]"#.len();
    for (i, item) in items.iter().enumerate() {
        bytes += usize::from(i != 0) + item.dump().len();
        if bytes > MAX_AFFORDANCES_BYTES {
            items.truncate(i);
            break;
        }
    }
    if !items.is_empty() {
        return Some(J::Arr(items));
    }
    None
}

/// Mapping from an intuitive guess or legacy removed op/parameter to the live API.
pub struct SelfHealAlias {
    pub alias: &'static str,
    pub op: Option<&'static str>,
    pub target: &'static str,
    pub snippet: &'static str,
    pub note: &'static str,
}

const SPEED_HINT: &str = "For direct.physics, retime the rendered frames. For other shots use time_scale_keys for slow motion or speed ramps (@time_warp_hitstop).";

/// Self-healing alias table for common guesses and removed legacy names.
pub const SELF_HEALING_ALIASES: &[SelfHealAlias] = &[
    // Speed / time warp
    SelfHealAlias {
        alias: "slow_motion",
        op: Some("shot"),
        target: "time_scale_keys",
        snippet: r#""time_scale_keys":[{"t":0,"scale":0.25}]"#,
        note: SPEED_HINT,
    },
    SelfHealAlias {
        alias: "slowmo",
        op: Some("shot"),
        target: "time_scale_keys",
        snippet: r#""time_scale_keys":[{"t":0,"scale":0.25}]"#,
        note: SPEED_HINT,
    },
    SelfHealAlias {
        alias: "time_warp",
        op: Some("shot"),
        target: "time_scale_keys",
        snippet: r#""time_scale_keys":[{"t":0,"scale":0.25}]"#,
        note: SPEED_HINT,
    },
    SelfHealAlias {
        alias: "speed_ramp",
        op: Some("shot"),
        target: "time_scale_keys",
        snippet: r#""time_scale_keys":[{"t":0,"scale":1.0},{"t":0.5,"scale":0.25}]"#,
        note: SPEED_HINT,
    },
    // Fur / hair / moss shells
    SelfHealAlias {
        alias: "fur",
        op: Some("shot"),
        target: "shell_dynamics",
        snippet: r#""shell_dynamics":{}"#,
        note: "Use shot.shell_dynamics for dynamic shells or standalone op 'shell' with preset 'fur'.",
    },
    SelfHealAlias {
        alias: "hair",
        op: Some("shot"),
        target: "shell_dynamics",
        snippet: r#""shell_dynamics":{}"#,
        note: "Use shot.shell_dynamics or standalone op 'shell' with preset 'fur'.",
    },
    SelfHealAlias {
        alias: "moss",
        op: Some("shot"),
        target: "shell_dynamics",
        snippet: r#""shell_dynamics":{}"#,
        note: "Use shot.shell_dynamics or standalone op 'shell' with preset 'moss'.",
    },
    SelfHealAlias {
        alias: "grass_shell",
        op: Some("shot"),
        target: "shell_dynamics",
        snippet: r#""shell_dynamics":{}"#,
        note: "Use shot.shell_dynamics or standalone op 'shell' preset for shell grass.",
    },
    // 2.5D fog / ground mist / smoke
    SelfHealAlias {
        alias: "fog_2d",
        op: Some("shot"),
        target: "vfx_fluid_2d",
        snippet: r#""vfx_fluid_2d":[{"volumetric":true}]"#,
        note: "Use shot.vfx_fluid_2d with volumetric:true for ground mist or moving smoke.",
    },
    SelfHealAlias {
        alias: "ground_fog",
        op: Some("shot"),
        target: "vfx_fluid_2d",
        snippet: r#""vfx_fluid_2d":[{"volumetric":true}]"#,
        note: "Use shot.vfx_fluid_2d with volumetric:true for ground fog (distant haze is shot.fog).",
    },
    SelfHealAlias {
        alias: "ground_mist",
        op: Some("shot"),
        target: "vfx_fluid_2d",
        snippet: r#""vfx_fluid_2d":[{"volumetric":true}]"#,
        note: "Use shot.vfx_fluid_2d with volumetric:true (template: ground_mist).",
    },
    SelfHealAlias {
        alias: "dry_ice",
        op: Some("shot"),
        target: "vfx_fluid_2d",
        snippet: r#""vfx_fluid_2d":[{"volumetric":true}]"#,
        note: "Use shot.vfx_fluid_2d with volumetric:true for dry ice vapor.",
    },
    SelfHealAlias {
        alias: "fluid_2d",
        op: Some("shot"),
        target: "vfx_fluid_2d",
        snippet: r#""vfx_fluid_2d":[{"volumetric":true}]"#,
        note: "Use shot.vfx_fluid_2d for 2.5D fluid smoke/mist (@action_vfx_fluid).",
    },
    SelfHealAlias {
        alias: "smoke_2d",
        op: Some("shot"),
        target: "vfx_fluid_2d",
        snippet: r#""vfx_fluid_2d":[{"volumetric":true}]"#,
        note: "Use shot.vfx_fluid_2d for 2.5D moving smoke (@action_vfx_fluid).",
    },
    // Lens & camera
    SelfHealAlias {
        alias: "motion_blur",
        op: Some("shot"),
        target: "lens.motion_blur",
        snippet: r#""lens":{"motion_blur":true}"#,
        note: "Motion blur is configured under shot.lens.motion_blur (@time_warp_hitstop).",
    },
    SelfHealAlias {
        alias: "radial_blur",
        op: Some("shot"),
        target: "lens.radial_blur",
        snippet: r#""lens":{"radial_blur":{}}"#,
        note: "Radial blur is configured under shot.lens.radial_blur (@camera_rig).",
    },
    SelfHealAlias {
        alias: "fov",
        op: Some("shot"),
        target: "camera.fov_deg",
        snippet: r#""camera":{"fov_deg":40}"#,
        note: "Vertical FOV in degrees lives at shot.camera.fov_deg.",
    },
    SelfHealAlias {
        alias: "focal_length",
        op: Some("shot"),
        target: "camera.fov_deg",
        snippet: r#""camera":{"fov_deg":40}"#,
        note: "Use shot.camera.fov_deg (or shot.direct.camera.focal_mm for physical lens).",
    },
    // Subtitles & sky
    SelfHealAlias {
        alias: "subtitles",
        op: Some("shot"),
        target: "ui.subtitles",
        snippet: r#""ui":{"subtitles":{"lines":[{"text":"Hello","t0":0,"t1":1}]}}"#,
        note: "Subtitles live under shot.ui.subtitles.",
    },
    SelfHealAlias {
        alias: "captions",
        op: Some("shot"),
        target: "ui.subtitles",
        snippet: r#""ui":{"subtitles":{"lines":[{"text":"Hello","t0":0,"t1":1}]}}"#,
        note: "Captions live under shot.ui.subtitles.",
    },
    SelfHealAlias {
        alias: "sky",
        op: Some("shot"),
        target: "atmosphere",
        snippet: r#""atmosphere":{}"#,
        note: "Sky and clouds are configured under shot.atmosphere (@world_atmo_terrain).",
    },
    SelfHealAlias {
        alias: "clouds",
        op: Some("shot"),
        target: "atmosphere",
        snippet: r#""atmosphere":{}"#,
        note: "Volumetric clouds live under shot.atmosphere (@world_atmo_terrain).",
    },
    SelfHealAlias {
        alias: "sun_dir",
        op: Some("shot"),
        target: "atmosphere",
        snippet: r#""atmosphere":{}"#,
        note: "Sun direction is configured under shot.atmosphere (@world_atmo_terrain).",
    },
    // Photoreal CLI flags (non-JSON target)
    SelfHealAlias {
        alias: "photoreal",
        op: Some("shot"),
        target: "--photoreal on",
        snippet: "formframe shot JOB.json --photoreal on",
        note: "Photoreal path tracing is a CLI flag, not a JSON field (@photoreal_static).",
    },
    SelfHealAlias {
        alias: "pathtrace",
        op: Some("shot"),
        target: "--photoreal on",
        snippet: "formframe shot JOB.json --photoreal on",
        note: "Path tracing uses CLI flag --photoreal on (static or clip-animated GLB).",
    },
    SelfHealAlias {
        alias: "raytrace",
        op: Some("shot"),
        target: "--photoreal on",
        snippet: "formframe shot JOB.json --photoreal on",
        note: "Ray tracing uses CLI flag --photoreal on (static or clip-animated GLB).",
    },
    SelfHealAlias {
        alias: "cycles",
        op: Some("shot"),
        target: "--photoreal on",
        snippet: "formframe shot JOB.json --photoreal on",
        note: "FormFrame path tracing uses CLI flag --photoreal on.",
    },
    // Cloth
    SelfHealAlias {
        alias: "cloth",
        op: Some("shot"),
        target: "cloth_sway",
        snippet: r#""cloth_sway":{"material":"silk"}"#,
        note: "Use shot.cloth_sway or shot.actors[].cloth_sway (for offline bake, clip-edit.bake_physics).",
    },
    SelfHealAlias {
        alias: "cape",
        op: Some("shot"),
        target: "cloth_sway",
        snippet: r#""cloth_sway":{"material":"silk"}"#,
        note: "Use shot.cloth_sway or shot.actors[].cloth_sway (for offline bake, clip-edit.bake_physics).",
    },
    // Legacy removed ops / params
    SelfHealAlias {
        alias: "forma",
        op: None,
        target: "make-model",
        snippet: r#"{"op":"make-model","parts":{"box":{"box":{"size":[1,1,1]}}},"output":"model.glb"}"#,
        note: "Legacy 'forma' op was replaced by 'make-model'.",
    },
    SelfHealAlias {
        alias: "csg",
        op: None,
        target: "make-model",
        snippet: r#"{"op":"make-model","parts":{"box":{"box":{"size":[1,1,1]}}},"output":"model.glb"}"#,
        note: "Use op 'make-model' for procedural CSG/modeling.",
    },
    SelfHealAlias {
        alias: "SkirtHz",
        op: Some("shot"),
        target: "actors.cloth_sway",
        snippet: r#""cloth_sway":{"material":"silk","gravity":9.81,"SkirtWindDrag":1.0,"WindMode":"gain"}"#,
        note: "Removed legacy key; active keys in actors.cloth_sway are material, gravity, SkirtWindDrag, WindMode.",
    },
    SelfHealAlias {
        alias: "SleeveSag",
        op: Some("shot"),
        target: "actors.cloth_sway",
        snippet: r#""cloth_sway":{"material":"silk","gravity":9.81,"SkirtWindDrag":1.0,"WindMode":"gain"}"#,
        note: "Removed legacy key; active keys in actors.cloth_sway are material, gravity, SkirtWindDrag, WindMode.",
    },
    SelfHealAlias {
        alias: "YawRateMax",
        op: Some("shot"),
        target: "actors.cloth_sway",
        snippet: r#""cloth_sway":{"material":"silk","gravity":9.81,"SkirtWindDrag":1.0,"WindMode":"gain"}"#,
        note: "Removed legacy key; active keys in actors.cloth_sway are material, gravity, SkirtWindDrag, WindMode.",
    },
    SelfHealAlias {
        alias: "SkirtDamping",
        op: Some("shot"),
        target: "actors.cloth_sway",
        snippet: r#""cloth_sway":{"material":"silk","gravity":9.81,"SkirtWindDrag":1.0,"WindMode":"gain"}"#,
        note: "Removed legacy key; active keys in actors.cloth_sway are material, gravity, SkirtWindDrag, WindMode.",
    },
    SelfHealAlias {
        alias: "event_sfx",
        op: Some("edit"),
        target: "event_audio",
        snippet: r#""event_audio":{"sounds":{"hit":{"audio":"hit.wav"}}}"#,
        note: "Use edit.event_audio for event-triggered audio cues.",
    },
];

/// An operation alias cannot be used as a field correction (or vice versa).
pub fn lookup_alias(op: Option<&str>, term: &str) -> Option<&'static SelfHealAlias> {
    SELF_HEALING_ALIASES
        .iter()
        .find(|a| a.op == op && a.alias.eq_ignore_ascii_case(term))
}

#[cfg(test)]
use crate::spec::{AddlProps, SchemaSpec, TypeSpec, find_facet, find_op};

#[cfg(test)]
fn deref_spec(mut node: &'static SchemaSpec) -> &'static SchemaSpec {
    for _ in 0..8 {
        let Some(r) = node.ref_name else { break };
        let Some(next) = find_facet(r) else { break };
        node = next;
    }
    node
}

#[cfg(test)]
fn find_spec_prop(
    node: &'static SchemaSpec,
    name: &str,
    depth: usize,
) -> Option<&'static SchemaSpec> {
    if depth > 4 {
        return None;
    }
    let mut n = deref_spec(node);
    if matches!(n.ty, TypeSpec::One("array"))
        && let Some(items) = n.items
    {
        n = deref_spec(items);
    }
    if let Some(p) = n.property(name) {
        return Some(p);
    }
    for branch in n.one_of.iter().chain(n.any_of).chain(n.all_of) {
        if let Some(p) = find_spec_prop(branch, name, depth + 1) {
            return Some(p);
        }
    }
    if let AddlProps::Schema(s) = n.additional_properties
        && name == "*"
    {
        return Some(s);
    }
    None
}

#[cfg(test)]
fn resolve_spec_path(op: &str, path: &str) -> bool {
    let Some(op_spec) = find_op(op) else {
        return false;
    };
    let mut node: &'static SchemaSpec = &op_spec.schema;
    for seg in path.split('.') {
        let Some(next) = find_spec_prop(node, seg, 0) else {
            return false;
        };
        node = next;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_capability_facet_resolves_in_opspec() {
        for f in CAPABILITY_FACETS {
            assert!(
                f.tag.starts_with('@'),
                "facet tag '{}' must start with '@'",
                f.tag
            );
            assert!(
                find_op(f.op).is_some(),
                "facet '{}' references unknown op '{}'",
                f.tag,
                f.op
            );
            assert!(!f.fields.is_empty(), "facet '{}' has empty fields", f.tag);
            for &path in f.fields {
                assert!(
                    resolve_spec_path(f.op, path),
                    "facet '{}' on op '{}' references missing field path '{path}'",
                    f.tag,
                    f.op
                );
            }
        }
        assert_eq!(all_facet_tags().len(), 12);
    }

    #[test]
    fn capability_map_is_compact_and_complete() {
        let map = render_capability_map();
        assert!(
            map.len() <= 2_560,
            "capability map exceeds 2560 bytes ({} B):\n{map}",
            map.len()
        );
        for d in DOMAINS {
            assert!(map.contains(d.id), "missing domain '{}' in map", d.id);
        }
        for op in OPS {
            assert!(map.contains(op.name), "missing op '{}' in map", op.name);
        }
        for tag in all_facet_tags() {
            assert!(map.contains(tag), "missing facet '{tag}' in map");
        }
    }

    #[test]
    fn alias_examples_validate_against_live_templates() {
        for alias in SELF_HEALING_ALIASES {
            if alias.target.starts_with("--") {
                continue;
            }
            let job = if let Some(op) = alias.op {
                let mut job = crate::discovery::template(Some(op), true).unwrap();
                let patch = crate::parse(format!("{{{}}}", alias.snippet).as_bytes()).unwrap();
                // Camera hints extend the standalone plate's position and target.
                if let J::Obj(map) = &mut job {
                    for (k, v) in patch.obj().unwrap() {
                        if let (Some(J::Obj(existing)), J::Obj(extra)) = (map.get_mut(k), v) {
                            existing.extend(extra.clone());
                        } else {
                            map.insert(k.clone(), v.clone());
                        }
                    }
                }
                job
            } else {
                crate::parse(alias.snippet.as_bytes()).unwrap()
            };
            crate::validate::request_template(&job)
                .unwrap_or_else(|e| panic!("{}: {e}", alias.alias));
        }
    }

    #[test]
    fn every_non_cli_alias_points_to_real_op_or_field() {
        for a in SELF_HEALING_ALIASES {
            if a.target.starts_with("--") {
                continue;
            }
            match a.op {
                None => {
                    assert!(
                        find_op(a.target).is_some(),
                        "alias '{}' targets unknown op '{}'",
                        a.alias,
                        a.target
                    );
                }
                Some(op) => {
                    assert!(
                        resolve_spec_path(op, a.target),
                        "alias '{}' on op '{op}' targets missing field '{}'",
                        a.alias,
                        a.target
                    );
                }
            }
        }
        assert_eq!(
            lookup_alias(Some("shot"), "slowmo").map(|a| a.target),
            Some("time_scale_keys")
        );
        assert_eq!(
            lookup_alias(Some("shot"), "skirthz").map(|a| a.target),
            Some("actors.cloth_sway")
        );
        assert_eq!(
            lookup_alias(None, "FORMA").map(|a| a.target),
            Some("make-model")
        );
    }

    #[test]
    fn pack_affordances_dedups_and_enforces_limits() {
        assert_eq!(pack_affordances(&[]), None);
        assert_eq!(pack_affordances(&["", ""]), None);
        // no photoreal worker exists for Linux, so its command is no next step there
        let photoreal = pack_affordances(&["shot --photoreal on"]);
        assert_eq!(
            photoreal.is_some(),
            cfg!(any(windows, target_os = "macos")),
            "{photoreal:?}"
        );

        let dedup =
            pack_affordances(&["@camera_rig", "@camera_rig", "@npr_ink", "a", "b", "c"]).unwrap();
        let arr = dedup.items().unwrap();
        assert_eq!(arr.len(), MAX_AFFORDANCES);
        assert_eq!(arr[0].s().unwrap(), "@camera_rig");
        assert_eq!(arr[1].s().unwrap(), "@npr_ink");

        let long = vec![
            "this_is_a_very_long_affordance_entry_number_one_xxxxxxxxxxxxxxxxxxxx",
            "this_is_a_very_long_affordance_entry_number_two_yyyyyyyyyyyyyyyyyyyy",
            "third_item",
        ];
        let packed = pack_affordances(&long).unwrap();
        let wire = format!(r#","affordances":{}"#, packed.dump());
        assert!(
            wire.len() <= MAX_AFFORDANCES_BYTES,
            "packed affordances exceeded {MAX_AFFORDANCES_BYTES} B ({}): {wire}",
            wire.len()
        );
        assert!(packed.items().unwrap().len() < 3);

        // Single item that exceeds the budget yields None
        let too_big = "x".repeat(MAX_AFFORDANCES_BYTES);
        assert_eq!(pack_affordances(&[too_big.as_str()]), None);
    }
}
