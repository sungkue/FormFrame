#![allow(
    clippy::approx_constant,
    clippy::excessive_precision,
    clippy::needless_update
)]

pub mod capability;
pub mod cinematic;
pub mod docs;
pub mod lookdev;
pub mod modeling;
pub mod motion;
pub mod pipeline;
pub mod rigging;
pub mod shared;

pub use shared::FACETS;

use crate::ops::{CamerasOut, Exec, HookFields, ModelExec, MotionEdit, OpMeta, Sidecar};
use crate::{J, R, arr, fail, json::obj, st};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DomainId {
    Modeling,
    Rigging,
    Motion,
    Lookdev,
    Cinematic,
    Pipeline,
}

impl DomainId {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Modeling => "modeling",
            Self::Rigging => "rigging",
            Self::Motion => "motion",
            Self::Lookdev => "lookdev",
            Self::Cinematic => "cinematic",
            Self::Pipeline => "pipeline",
        }
    }
}

#[derive(Clone, Copy)]
pub struct DomainSpec {
    pub id: &'static str,
    pub title: &'static str,
    pub summary: &'static str,
    pub doc: &'static str,
    pub invariants: &'static [&'static str],
    pub workflows: &'static [&'static str],
}

pub const DOMAINS: &[DomainSpec] = &[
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
        doc: "formframe tool template dialogue_scene --json",
        invariants: &[
            "framing-qa is a zero-render op that reports out-of-frame weapon tips, near-plane clipping, and 180-deg line-of-action flips.",
            "shot camera_out writes the per-frame camera track; track_space unity mirrors Z.",
            "Continuous multi-camera acting: keep actors and props in one shot and switch angles with camera_keys (curve \"step\" = instant hard cut, smooth curve = move; tool template camera_cuts --json) or two-actor coverage.cuts (incompatible with camera_keys). framing-qa cuts only mark QA boundaries without changing cameras. Across separate shots, state_out/initial_state/actors[].inherit_state transfer clock, root pos/yaw, triggers, and lights/materials—not full skeletal poses or 6-DOF/cloth solvers.",
        ],
        workflows: &[
            "camera_cuts",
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefGroup {
    A,
    B,
    C,
    D,
}

#[derive(Clone, Copy, Debug)]
pub enum ConstVal {
    Null,
    Bool(bool),
    Num(f64),
    Str(&'static str),
    Arr(&'static [ConstVal]),
    Obj(&'static [(&'static str, ConstVal)]),
}

impl ConstVal {
    pub fn eq_j(&self, v: &J) -> bool {
        match (self, v) {
            (Self::Null, J::Null) => true,
            (Self::Bool(a), J::Bool(b)) => a == b,
            (Self::Num(a), J::Num(b)) => a == b,
            (Self::Str(a), J::Str(b)) => *a == b.as_str(),
            (Self::Arr(a), J::Arr(b)) => {
                a.len() == b.len() && a.iter().zip(b.iter()).all(|(x, y)| x.eq_j(y))
            }
            (Self::Obj(a), J::Obj(b)) => {
                a.len() == b.len() && a.iter().all(|(k, x)| b.get(*k).is_some_and(|y| x.eq_j(y)))
            }
            _ => false,
        }
    }

    pub fn to_j(&self) -> J {
        match self {
            Self::Null => J::Null,
            Self::Bool(b) => J::Bool(*b),
            Self::Num(n) => J::Num(*n),
            Self::Str(s) => J::Str((*s).to_owned()),
            Self::Arr(items) => J::Arr(items.iter().map(Self::to_j).collect()),
            Self::Obj(entries) => J::Obj(
                entries
                    .iter()
                    .map(|(k, v)| ((*k).to_owned(), v.to_j()))
                    .collect(),
            ),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TypeSpec {
    None,
    One(&'static str),
    Many(&'static [&'static str]),
}

#[derive(Clone, Copy, Debug)]
pub enum AddlProps {
    Open,
    Closed,
    Schema(&'static SchemaSpec),
}

#[derive(Clone, Copy, Debug)]
pub struct FieldSpec {
    pub name: &'static str,
    pub schema: SchemaSpec,
}

#[derive(Clone, Copy, Debug)]
pub struct SchemaSpec {
    pub ty: TypeSpec,
    pub title: Option<&'static str>,
    pub description: Option<&'static str>,
    pub ref_name: Option<&'static str>,
    pub default: Option<ConstVal>,
    pub const_val: Option<ConstVal>,
    pub enum_vals: Option<&'static [ConstVal]>,
    pub minimum: Option<f64>,
    pub exclusive_minimum: Option<f64>,
    pub maximum: Option<f64>,
    pub exclusive_maximum: Option<f64>,
    pub min_length: Option<usize>,
    pub pattern: Option<&'static str>,
    pub items: Option<&'static SchemaSpec>,
    pub min_items: Option<usize>,
    pub max_items: Option<usize>,
    pub unique_items: bool,
    pub required: &'static [&'static str],
    /// Preserves explicit `"required": []` in emitted JSON Schema for 0-diff parity.
    pub explicit_empty_required: bool,
    pub properties: &'static [FieldSpec],
    pub additional_properties: AddlProps,
    pub one_of: &'static [SchemaSpec],
    pub any_of: &'static [SchemaSpec],
    pub all_of: &'static [SchemaSpec],
    pub not: Option<&'static SchemaSpec>,
    pub if_schema: Option<&'static SchemaSpec>,
    pub then_schema: Option<&'static SchemaSpec>,
    pub else_schema: Option<&'static SchemaSpec>,
    pub deprecated: bool,
    pub x_time: Option<&'static str>,
    pub x_pos: bool,
    pub x_span: &'static [&'static str],
}

impl SchemaSpec {
    pub const EMPTY: Self = Self {
        ty: TypeSpec::None,
        title: None,
        description: None,
        ref_name: None,
        default: None,
        const_val: None,
        enum_vals: None,
        minimum: None,
        exclusive_minimum: None,
        maximum: None,
        exclusive_maximum: None,
        min_length: None,
        pattern: None,
        items: None,
        min_items: None,
        max_items: None,
        unique_items: false,
        required: &[],
        explicit_empty_required: false,
        properties: &[],
        additional_properties: AddlProps::Open,
        one_of: &[],
        any_of: &[],
        all_of: &[],
        not: None,
        if_schema: None,
        then_schema: None,
        else_schema: None,
        deprecated: false,
        x_time: None,
        x_pos: false,
        x_span: &[],
    };

    /// Binary search over sorted `properties` slice.
    pub fn property<'a>(&'a self, name: &str) -> Option<&'a SchemaSpec> {
        let i = self
            .properties
            .binary_search_by_key(&name, |f| f.name)
            .ok()?;
        Some(&self.properties[i].schema)
    }

    /// True iff `required` is non-empty and every other keyword (including `title`/`description`) is absent.
    pub fn is_only_required(&self) -> bool {
        !self.required.is_empty()
            && !self.explicit_empty_required
            && matches!(self.ty, TypeSpec::None)
            && self.title.is_none()
            && self.description.is_none()
            && self.ref_name.is_none()
            && self.default.is_none()
            && self.const_val.is_none()
            && self.enum_vals.is_none()
            && self.minimum.is_none()
            && self.exclusive_minimum.is_none()
            && self.maximum.is_none()
            && self.exclusive_maximum.is_none()
            && self.min_length.is_none()
            && self.pattern.is_none()
            && self.items.is_none()
            && self.min_items.is_none()
            && self.max_items.is_none()
            && !self.unique_items
            && self.properties.is_empty()
            && matches!(self.additional_properties, AddlProps::Open)
            && self.one_of.is_empty()
            && self.any_of.is_empty()
            && self.all_of.is_empty()
            && self.not.is_none()
            && self.if_schema.is_none()
            && self.then_schema.is_none()
            && self.else_schema.is_none()
            && !self.deprecated
            && self.x_time.is_none()
            && !self.x_pos
            && self.x_span.is_empty()
    }

    pub fn to_j(&self) -> J {
        let mut m = BTreeMap::new();
        match self.ty {
            TypeSpec::None => {}
            TypeSpec::One(t) => {
                m.insert("type".to_owned(), st(t));
            }
            TypeSpec::Many(ts) => {
                m.insert("type".to_owned(), arr(ts.iter().copied().map(st)));
            }
        }
        if let Some(t) = self.title {
            m.insert("title".to_owned(), st(t));
        }
        if let Some(d) = self.description {
            m.insert("description".to_owned(), st(d));
        }
        if let Some(r) = self.ref_name {
            m.insert("$ref".to_owned(), st(&format!("#/$defs/{r}")));
        }
        if let Some(v) = &self.default {
            m.insert("default".to_owned(), v.to_j());
        }
        if let Some(v) = &self.const_val {
            m.insert("const".to_owned(), v.to_j());
        }
        if let Some(vals) = self.enum_vals {
            m.insert("enum".to_owned(), arr(vals.iter().map(ConstVal::to_j)));
        }
        if let Some(n) = self.minimum {
            m.insert("minimum".to_owned(), J::Num(n));
        }
        if let Some(n) = self.exclusive_minimum {
            m.insert("exclusiveMinimum".to_owned(), J::Num(n));
        }
        if let Some(n) = self.maximum {
            m.insert("maximum".to_owned(), J::Num(n));
        }
        if let Some(n) = self.exclusive_maximum {
            m.insert("exclusiveMaximum".to_owned(), J::Num(n));
        }
        if let Some(n) = self.min_length {
            m.insert("minLength".to_owned(), J::Num(n as f64));
        }
        if let Some(p) = self.pattern {
            m.insert("pattern".to_owned(), st(p));
        }
        if let Some(it) = self.items {
            m.insert("items".to_owned(), it.to_j());
        }
        if let Some(n) = self.min_items {
            m.insert("minItems".to_owned(), J::Num(n as f64));
        }
        if let Some(n) = self.max_items {
            m.insert("maxItems".to_owned(), J::Num(n as f64));
        }
        if self.unique_items {
            m.insert("uniqueItems".to_owned(), J::Bool(true));
        }
        if !self.required.is_empty() || self.explicit_empty_required {
            m.insert(
                "required".to_owned(),
                arr(self.required.iter().copied().map(st)),
            );
        }
        if !self.properties.is_empty() {
            let props = self
                .properties
                .iter()
                .map(|f| (f.name.to_owned(), f.schema.to_j()))
                .collect();
            m.insert("properties".to_owned(), J::Obj(props));
        }
        match self.additional_properties {
            AddlProps::Open => {}
            AddlProps::Closed => {
                m.insert("additionalProperties".to_owned(), J::Bool(false));
            }
            AddlProps::Schema(s) => {
                m.insert("additionalProperties".to_owned(), s.to_j());
            }
        }
        if !self.one_of.is_empty() {
            m.insert("oneOf".to_owned(), arr(self.one_of.iter().map(Self::to_j)));
        }
        if !self.any_of.is_empty() {
            m.insert("anyOf".to_owned(), arr(self.any_of.iter().map(Self::to_j)));
        }
        if !self.all_of.is_empty() {
            m.insert("allOf".to_owned(), arr(self.all_of.iter().map(Self::to_j)));
        }
        if let Some(s) = self.not {
            m.insert("not".to_owned(), s.to_j());
        }
        if let Some(s) = self.if_schema {
            m.insert("if".to_owned(), s.to_j());
        }
        if let Some(s) = self.then_schema {
            m.insert("then".to_owned(), s.to_j());
        }
        if let Some(s) = self.else_schema {
            m.insert("else".to_owned(), s.to_j());
        }
        if self.deprecated {
            m.insert("deprecated".to_owned(), J::Bool(true));
        }
        if let Some(t) = self.x_time {
            m.insert("x-time".to_owned(), st(t));
        }
        if self.x_pos {
            m.insert("x-pos".to_owned(), J::Bool(true));
        }
        if !self.x_span.is_empty() {
            m.insert(
                "x-span".to_owned(),
                arr(self.x_span.iter().copied().map(st)),
            );
        }
        J::Obj(m)
    }
}

pub struct FacetSpec {
    pub name: &'static str,
    pub domain: Option<DomainId>,
    pub schema: SchemaSpec,
}

/// A family of names that stand for values. `names` is the one list of valid names; `expand` says what
/// a name stands for.
pub struct PresetSpec {
    pub id: &'static str,
    pub field: &'static str,
    pub names: PresetNames,
    pub summary: &'static str,
    pub expand: PresetExpand,
}

/// Where a family's names live.
#[derive(Clone, Copy)]
pub enum PresetNames {
    /// JSON pointer (without `#/`) to the schema enum the request validates against.
    Schema(&'static str),
    /// The owning module's table, for names no request field takes verbatim.
    Table(fn() -> Vec<&'static str>),
}

/// What `tool preset <family> <name>` shows. Exposing a family's values is one line: its `expand`.
#[derive(Clone, Copy)]
pub enum PresetExpand {
    /// Static field values: an object with `fields` or `defaults` (and an optional `description`).
    Bundle(fn(&str) -> R<J>),
    /// A rule computed from the scene (framing from the subject, mass from bone names). `Some`
    /// returns the built-in values it applies for a name (a table row, constants), shown as
    /// `values`; `None` while the owning module exposes none.
    Rule(Option<fn(&str) -> R<J>>),
}

pub static PRESET_SPECS: &[PresetSpec] = &[
    PresetSpec {
        id: "look",
        field: "look_preset",
        names: PresetNames::Schema("$defs/look_preset"),
        summary: "Film, lighting and lens fields for shot/sheet/start; job fields merge over them (objects per key, false turns a block off).",
        expand: PresetExpand::Bundle(|n| Ok(crate::film::look_presets()[n].clone())),
    },
    PresetSpec {
        id: "material",
        field: "material_overrides[].preset",
        names: PresetNames::Schema("$defs/material_preset"),
        summary: "Override fields applied before the rule's own fields.",
        expand: PresetExpand::Bundle(|n| Ok(crate::material::material_presets()[n].clone())),
    },
    PresetSpec {
        id: "shader",
        field: "material_overrides[].shader",
        names: PresetNames::Schema("$defs/material_override/properties/shader"),
        summary: "Values a procedural shader uses for each rule field it reads (null: the mesh's own glTF value); the rule's fields override them.",
        expand: PresetExpand::Bundle(|n| match crate::material::shader_defaults(n) {
            Some(d) => Ok(obj([("defaults", d)])),
            None => fail("shader has no static defaults"),
        }),
    },
    PresetSpec {
        id: "terrain",
        field: "terrain.preset",
        names: PresetNames::Schema("$defs/shot_terrain/oneOf/1/properties/preset"),
        summary: "Terrain fields; the other terrain fields override them (dunes ripples come only from preset dunes).",
        expand: PresetExpand::Bundle(crate::environment::TerrainConfig::preset_fields),
    },
    PresetSpec {
        id: "shell",
        field: "shell preset",
        names: PresetNames::Schema("$defs/op_shell/properties/preset"),
        summary: "Fur/rug/moss shell fields; length defaults to length_of_diagonal x the model diagonal.",
        expand: PresetExpand::Bundle(crate::shell::preset_fields),
    },
    PresetSpec {
        id: "shot_size",
        field: "camera.shot_size",
        names: PresetNames::Schema("$defs/shot_size"),
        summary: "Camera aimed between two subject landmarks (target from, to, t) with the table's fov_deg, yaw and pitch, at the distance that frames frame_height_x_subject_height x the subject's measured height; over_shoulder and first_person place the camera by their rule.",
        expand: PresetExpand::Rule(Some(crate::shot::shot_size_fields)),
    },
    PresetSpec {
        id: "lighting",
        field: "lighting",
        names: PresetNames::Schema("$defs/op_shot/properties/lighting"),
        summary: "The built-in key/fill/rim rig light_keys start from, per shading path (legacy, pbr); directions are view axes (x right, y up, z toward the camera), so the rig turns with the camera; an atmosphere sun replaces the key.",
        expand: PresetExpand::Rule(Some(crate::render_types::lighting_fields)),
    },
    PresetSpec {
        id: "quality",
        field: "quality",
        names: PresetNames::Schema("$defs/op_shot/properties/quality"),
        summary: "Film defaults a quality name sets; job fields override them; conditional lists defaults that also depend on other fields.",
        expand: PresetExpand::Rule(Some(crate::film::quality_fields)),
    },
    PresetSpec {
        id: "mass",
        field: "mass_preset",
        names: PresetNames::Schema("$defs/mass_preset"),
        summary: "Segment density = base_density_kg_m3 x the multiplier of this preset's first rule whose when matches (prop: a rigid prop mesh or a prop_names word in the node name; bare_hand: a hand_names word on a rig with no prop; name_contains: one of names in the lowercase node name), else default_multiplier; segment mass = volume x density clamped to mass_range_kg. density_overrides replaces the multiplier per node, mass_overrides_kg the mass (unclamped).",
        expand: PresetExpand::Rule(Some(|n| {
            let mut table = crate::dynamics::mass::density_table();
            table["rules"] = table["rules"][n].clone();
            Ok(table)
        })),
    },
    PresetSpec {
        id: "hand_pose",
        field: "clip-edit hand_poses[].preset",
        names: PresetNames::Schema(
            "$defs/op_clip-edit/properties/hand_poses/items/properties/preset",
        ),
        summary: "Rule: finger curl angles applied to bones whose names match finger patterns.",
        expand: PresetExpand::Rule(Some(crate::reach::finger_pose_table)),
    },
    PresetSpec {
        id: "grip_pose",
        field: "reach_ik.grip_pose.preset",
        names: PresetNames::Schema("$defs/reach_ik/properties/grip_pose/properties/preset"),
        summary: "Rule: finger curl angles for a held prop.",
        expand: PresetExpand::Rule(Some(crate::reach::finger_pose_table)),
    },
    PresetSpec {
        id: "curve",
        field: "time_scale_keys[].curve, keyposes[].curve.preset",
        names: PresetNames::Schema(
            "$defs/op_shot/properties/time_scale_keys/items/properties/curve",
        ),
        summary: "Rule: easing function between two keys.",
        expand: PresetExpand::Rule(None),
    },
    PresetSpec {
        id: "vfx_particle",
        field: "vfx_particles[].kind",
        names: PresetNames::Schema("$defs/vfx_particle/properties/kind"),
        summary: "Rule: emitter behaviour with per-kind defaults (see tool describe --op shot --fields vfx_particles; tool template vfx_*).",
        // PENDING(lead): per-kind emitter defaults live in src/vfx.rs (no worker assigned).
        expand: PresetExpand::Rule(None),
    },
    PresetSpec {
        id: "vfx_effect",
        field: "vfx_effects[].kind",
        names: PresetNames::Schema("$defs/vfx_effect/properties/kind"),
        summary: "One line (kind + at) expands into layered emitters, camera kicks and lights sized by Froude scaling: lengths x H (size_m, default the at actor's rest height x scale y, else 1.7 m), speeds x v (speed_mps, default sqrt(9.81 H)), times x sqrt(H/9.81); fields shows the entries at H 1 m.",
        expand: PresetExpand::Bundle(crate::vfx_presets::fragment),
    },
    PresetSpec {
        id: "flight",
        field: "actors[].motion_6dof.kind, clip-edit solve_6dof.kind",
        names: PresetNames::Schema("$defs/solver_6dof/properties/kind"),
        summary: "Rule: motion_6dof / solve_6dof preset kind (flight_6dof has no kind).",
        expand: PresetExpand::Rule(None),
    },
    PresetSpec {
        id: "sound",
        field: "sound layers[].preset",
        names: PresetNames::Schema("$defs/sound_preset"),
        summary: "One sound layer per physical phenomenon; the layer's own fields merge over it (objects per key, arrays and scalars replace); basis gives the physics behind the numbers.",
        expand: PresetExpand::Bundle(crate::sound::preset_fields),
    },
    PresetSpec {
        id: "acting_verb",
        field: "shot script[].do",
        names: PresetNames::Table(crate::acting::verbs::preset_names),
        summary: "Rule: the verb's table row (drive, timing, per-role peak angles in deg at scale 1, shifts in actor heights); the item's effort and scale multiply it.",
        expand: PresetExpand::Rule(Some(|n| match crate::acting::verbs::preset(n) {
            Some(row) => Ok(row),
            None => fail("acting verb has no table row"),
        })),
    },
    PresetSpec {
        id: "acting_tuning",
        field: "shot script_tuning",
        names: PresetNames::Table(|| vec!["default"]),
        summary: "The acting constants script_tuning overrides key by key (gaze, blinks, saccades, timing, IK).",
        expand: PresetExpand::Bundle(|_| {
            Ok(obj([("defaults", crate::acting::verbs::tuning_preset())]))
        }),
    },
    PresetSpec {
        id: "coverage_shot",
        field: "coverage.cuts[].shot (+ size for single)",
        names: PresetNames::Table(|| crate::coverage::LENSES.iter().map(|l| l.0).collect()),
        summary: "Rule: a cut's default lens (35 mm full-frame equivalent focal length, f-number, vertical fov); the cut's own lens fields override it.",
        expand: PresetExpand::Rule(Some(|n| match crate::coverage::shot_preset(n) {
            Some(lens) => Ok(lens),
            None => fail("coverage shot has no lens row"),
        })),
    },
    PresetSpec {
        id: "camera_move",
        field: "camera.move.kind",
        names: PresetNames::Schema("$defs/camera_move/oneOf/0/properties/kind"),
        summary: "Rule: a move applied over the camera's frames; amount when omitted: push_in/pull_out a fraction of the eye-target distance, orbit and crane degrees, truck subject heights, handheld a scale, follow a smoothing rate in Hz.",
        expand: PresetExpand::Rule(Some(|n| {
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

pub struct OpSpec {
    pub name: &'static str,
    pub domain: &'static str,
    pub meta: OpMeta,
    pub exec: Exec,
    pub fast: bool,
    pub compact_flag: bool,
    pub batch_defaults: &'static [&'static str],
    pub check: Option<fn(&J) -> R<()>>,
    pub pre_run_check: Option<fn(&J) -> R<()>>,
    pub hook_fields: HookFields,
    pub cameras: CamerasOut,
    pub domain_id: DomainId,
    pub schema: SchemaSpec,
    pub result_schema: Option<&'static SchemaSpec>,
    pub ref_group: RefGroup,
    pub ref_description: &'static str,
    pub ref_key_options: &'static str,
    pub agents_goal: &'static str,
}

impl OpSpec {
    pub fn is_analysis(&self, mode: &J) -> bool {
        matches!(&self.exec, Exec::Model(m) if m.is_analysis(mode))
    }
    /// Whether a run may leave `output` unwritten: in the analysis mode, or in the mode the model
    /// decides.
    pub fn may_skip_output(&self, mode: &J) -> bool {
        matches!(&self.exec, Exec::Model(m)
            if m.is_analysis(mode) || m.model_decides_mode.is_some_and(|v| mode.s().unwrap_or(v) == v))
    }
    pub fn metrics_sidecar(&self, job: &J, inherited_config: &J) -> bool {
        !self.is_analysis(&job["mode"])
            && match self.meta.metrics_sidecar {
                Sidecar::None => false,
                Sidecar::Always => true,
                Sidecar::WithConfig => job["config"] != J::Null || *inherited_config != J::Null,
            }
    }
    pub fn has_field(&self, name: &str) -> bool {
        self.schema.property(name).is_some()
    }
}

const fn model(run: fn(&crate::model::Model, &J) -> R<J>) -> ModelExec {
    ModelExec {
        run,
        preview: false,
        analysis_mode: None,
        model_decides_mode: None,
        motion: MotionEdit::None,
    }
}

#[allow(clippy::too_many_arguments)]
const fn row(
    name: &'static str,
    domain_id: DomainId,
    exec: Exec,
    schema: SchemaSpec,
    result_schema: Option<&'static SchemaSpec>,
    ref_group: RefGroup,
    ref_description: &'static str,
    ref_key_options: &'static str,
    agents_goal: &'static str,
) -> OpSpec {
    OpSpec {
        name,
        domain: domain_id.as_str(),
        meta: OpMeta::NONE,
        exec,
        fast: false,
        compact_flag: false,
        batch_defaults: &[],
        check: None,
        pre_run_check: None,
        hook_fields: HookFields::None,
        cameras: CamerasOut::None,
        domain_id,
        schema,
        result_schema,
        ref_group,
        ref_description,
        ref_key_options,
        agents_goal,
    }
}

pub static OPS: &[OpSpec] = &[
    OpSpec {
        meta: OpMeta {
            batch_product: Some(("assets", "glb")),
            ..OpMeta::NONE
        },
        compact_flag: true,
        check: Some(crate::modeler::check_shot_camera),
        ..row(
            "make-model",
            DomainId::Modeling,
            Exec::Job {
                run: crate::modeler::execute,
                preview: true,
            },
            modeling::OP_MAKE_MODEL_SCHEMA,
            Some(&modeling::FACET_RESULT_MAKE_MODEL),
            modeling::OP_MAKE_MODEL_REF_GROUP,
            modeling::OP_MAKE_MODEL_REF_DESC,
            modeling::OP_MAKE_MODEL_REF_KEYS,
            modeling::OP_MAKE_MODEL_AGENTS_GOAL,
        )
    },
    OpSpec {
        meta: OpMeta {
            uses_render_slot: true,
            batch_product: Some(("assets", "glb")),
            ..OpMeta::NONE
        },
        compact_flag: true,
        ..row(
            "mesh-polish",
            DomainId::Modeling,
            Exec::Model(model(crate::mesh_polish::execute)),
            modeling::OP_MESH_POLISH_SCHEMA,
            Some(&modeling::FACET_RESULT_MESH_POLISH),
            modeling::OP_MESH_POLISH_REF_GROUP,
            modeling::OP_MESH_POLISH_REF_DESC,
            modeling::OP_MESH_POLISH_REF_KEYS,
            modeling::OP_MESH_POLISH_AGENTS_GOAL,
        )
    },
    OpSpec {
        meta: OpMeta {
            uses_render_slot: true,
            needs_tool_hash: true,
            batch_product: Some(("assets", "glb")),
            ..OpMeta::NONE
        },
        ..row(
            "retopo",
            DomainId::Modeling,
            Exec::Model(model(crate::retopo::execute)),
            modeling::OP_RETOPO_SCHEMA,
            Some(&modeling::FACET_RESULT_RETOPO),
            modeling::OP_RETOPO_REF_GROUP,
            modeling::OP_RETOPO_REF_DESC,
            modeling::OP_RETOPO_REF_KEYS,
            modeling::OP_RETOPO_AGENTS_GOAL,
        )
    },
    OpSpec {
        meta: OpMeta {
            uses_render_slot: true,
            needs_ffmpeg_hash: true,
            batch_product: Some(("assets", "glb")),
            ..OpMeta::NONE
        },
        // a batch `@step` value is checked when the step runs
        pre_run_check: Some(|j| {
            if crate::batch::dependencies(j).is_empty() {
                crate::bake::pre_run(j)
            } else {
                Ok(())
            }
        }),
        ..row(
            "bake-maps",
            DomainId::Modeling,
            Exec::Loader(|j, load| crate::bake::execute(j, load)),
            modeling::OP_BAKE_MAPS_SCHEMA,
            Some(&modeling::FACET_RESULT_BAKE_MAPS),
            modeling::OP_BAKE_MAPS_REF_GROUP,
            modeling::OP_BAKE_MAPS_REF_DESC,
            modeling::OP_BAKE_MAPS_REF_KEYS,
            modeling::OP_BAKE_MAPS_AGENTS_GOAL,
        )
    },
    OpSpec {
        meta: OpMeta {
            uses_render_slot: true,
            batch_product: Some(("clip", "glb")),
            ..OpMeta::NONE
        },
        ..row(
            "assemble",
            DomainId::Modeling,
            Exec::Loader(|j, load| crate::assemble::execute(j, load)),
            modeling::OP_ASSEMBLE_SCHEMA,
            Some(&modeling::FACET_RESULT_ASSEMBLE),
            modeling::OP_ASSEMBLE_REF_GROUP,
            modeling::OP_ASSEMBLE_REF_DESC,
            modeling::OP_ASSEMBLE_REF_KEYS,
            modeling::OP_ASSEMBLE_AGENTS_GOAL,
        )
    },
    OpSpec {
        fast: true,
        compact_flag: true,
        batch_defaults: &["output_mode", "max_issues"],
        ..row(
            "mesh-qa",
            DomainId::Modeling,
            Exec::Model(ModelExec {
                preview: true,
                ..model(crate::mesh_qa::execute)
            }),
            modeling::OP_MESH_QA_SCHEMA,
            Some(&modeling::FACET_RESULT_MESH_QA),
            modeling::OP_MESH_QA_REF_GROUP,
            modeling::OP_MESH_QA_REF_DESC,
            modeling::OP_MESH_QA_REF_KEYS,
            modeling::OP_MESH_QA_AGENTS_GOAL,
        )
    },
    OpSpec {
        meta: OpMeta {
            uses_render_slot: true,
            needs_ffmpeg_hash: true,
            ..OpMeta::NONE
        },
        compact_flag: true,
        batch_defaults: &["output_mode", "max_issues"],
        ..row(
            "shape-diff",
            DomainId::Modeling,
            Exec::Model(model(crate::shape_diff::execute)),
            modeling::OP_SHAPE_DIFF_SCHEMA,
            Some(&modeling::FACET_RESULT_SHAPE_DIFF),
            modeling::OP_SHAPE_DIFF_REF_GROUP,
            modeling::OP_SHAPE_DIFF_REF_DESC,
            modeling::OP_SHAPE_DIFF_REF_KEYS,
            modeling::OP_SHAPE_DIFF_AGENTS_GOAL,
        )
    },
    OpSpec {
        meta: OpMeta {
            batch_product: Some(("assets", "glb")),
            ..OpMeta::NONE
        },
        batch_defaults: &["output_mode", "max_issues"],
        ..row(
            "rig",
            DomainId::Rigging,
            Exec::Model(ModelExec {
                preview: true,
                analysis_mode: Some("qa_only"),
                // a skinned model keeps its rig (qa_only); an unskinned one is bound
                model_decides_mode: Some("auto"),
                ..model(crate::autorig::execute)
            }),
            rigging::OP_RIG_SCHEMA,
            Some(&rigging::FACET_RESULT_RIG),
            rigging::OP_RIG_REF_GROUP,
            rigging::OP_RIG_REF_DESC,
            rigging::OP_RIG_REF_KEYS,
            rigging::OP_RIG_AGENTS_GOAL,
        )
    },
    OpSpec {
        fast: true,
        compact_flag: true,
        ..row(
            "inspect",
            DomainId::Rigging,
            Exec::Runtime {
                run: crate::server::Runtime::inspect,
                preview: true,
            },
            rigging::OP_INSPECT_SCHEMA,
            Some(&rigging::FACET_RESULT_INSPECT),
            rigging::OP_INSPECT_REF_GROUP,
            rigging::OP_INSPECT_REF_DESC,
            rigging::OP_INSPECT_REF_KEYS,
            rigging::OP_INSPECT_AGENTS_GOAL,
        )
    },
    OpSpec {
        fast: true,
        ..row(
            "sync-check",
            DomainId::Motion,
            Exec::Job {
                run: crate::stages::sync,
                preview: true,
            },
            motion::OP_SYNC_CHECK_SCHEMA,
            Some(&motion::FACET_RESULT_SYNC_CHECK),
            motion::OP_SYNC_CHECK_REF_GROUP,
            motion::OP_SYNC_CHECK_REF_DESC,
            motion::OP_SYNC_CHECK_REF_KEYS,
            motion::OP_SYNC_CHECK_AGENTS_GOAL,
        )
    },
    row(
        "triangulate",
        DomainId::Motion,
        Exec::Job {
            run: crate::multiview::triangulate,
            preview: true,
        },
        motion::OP_TRIANGULATE_SCHEMA,
        Some(&motion::FACET_RESULT_TRIANGULATE),
        motion::OP_TRIANGULATE_REF_GROUP,
        motion::OP_TRIANGULATE_REF_DESC,
        motion::OP_TRIANGULATE_REF_KEYS,
        motion::OP_TRIANGULATE_AGENTS_GOAL,
    ),
    row(
        "contact-detect",
        DomainId::Motion,
        Exec::Job {
            run: crate::stages::clean,
            preview: true,
        },
        motion::OP_CONTACT_DETECT_SCHEMA,
        Some(&motion::FACET_RESULT_CONTACT_DETECT),
        motion::OP_CONTACT_DETECT_REF_GROUP,
        motion::OP_CONTACT_DETECT_REF_DESC,
        motion::OP_CONTACT_DETECT_REF_KEYS,
        motion::OP_CONTACT_DETECT_AGENTS_GOAL,
    ),
    row(
        "mirror-fix",
        DomainId::Motion,
        Exec::Job {
            run: crate::stages::clean,
            preview: true,
        },
        motion::OP_MIRROR_FIX_SCHEMA,
        Some(&motion::FACET_RESULT_MIRROR_FIX),
        motion::OP_MIRROR_FIX_REF_GROUP,
        motion::OP_MIRROR_FIX_REF_DESC,
        motion::OP_MIRROR_FIX_REF_KEYS,
        motion::OP_MIRROR_FIX_AGENTS_GOAL,
    ),
    OpSpec {
        fast: true,
        ..row(
            "game-timing",
            DomainId::Motion,
            Exec::Job {
                run: crate::stages::timing,
                preview: true,
            },
            motion::OP_GAME_TIMING_SCHEMA,
            Some(&motion::FACET_RESULT_GAME_TIMING),
            motion::OP_GAME_TIMING_REF_GROUP,
            motion::OP_GAME_TIMING_REF_DESC,
            motion::OP_GAME_TIMING_REF_KEYS,
            motion::OP_GAME_TIMING_AGENTS_GOAL,
        )
    },
    OpSpec {
        meta: OpMeta {
            batch_product: Some(("clip", "glb")),
            metrics_sidecar: Sidecar::Always,
            ..OpMeta::NONE
        },
        batch_defaults: &["config", "thresholds"],
        ..row(
            "retarget",
            DomainId::Motion,
            Exec::Model(ModelExec {
                motion: MotionEdit::Edit,
                ..model(crate::motion::retarget)
            }),
            motion::OP_RETARGET_SCHEMA,
            Some(&motion::FACET_RESULT_RETARGET),
            motion::OP_RETARGET_REF_GROUP,
            motion::OP_RETARGET_REF_DESC,
            motion::OP_RETARGET_REF_KEYS,
            motion::OP_RETARGET_AGENTS_GOAL,
        )
    },
    OpSpec {
        meta: OpMeta {
            needs_ffmpeg_hash: true,
            batch_product: Some(("clip", "glb")),
            metrics_sidecar: Sidecar::Always,
            ..OpMeta::NONE
        },
        ..row(
            "align",
            DomainId::Motion,
            Exec::Model(ModelExec {
                motion: MotionEdit::FromSourceClip,
                ..model(crate::reference::align)
            }),
            motion::OP_ALIGN_SCHEMA,
            Some(&motion::FACET_RESULT_ALIGN),
            motion::OP_ALIGN_REF_GROUP,
            motion::OP_ALIGN_REF_DESC,
            motion::OP_ALIGN_REF_KEYS,
            motion::OP_ALIGN_AGENTS_GOAL,
        )
    },
    OpSpec {
        meta: OpMeta {
            batch_product: Some(("clip", "glb")),
            metrics_sidecar: Sidecar::Always,
            ..OpMeta::NONE
        },
        ..row(
            "root-motion",
            DomainId::Motion,
            Exec::Model(ModelExec {
                preview: true,
                analysis_mode: Some("extract"),
                motion: MotionEdit::FromSourceClip,
                ..model(crate::stages::root)
            }),
            motion::OP_ROOT_MOTION_SCHEMA,
            Some(&motion::FACET_RESULT_ROOT_MOTION),
            motion::OP_ROOT_MOTION_REF_GROUP,
            motion::OP_ROOT_MOTION_REF_DESC,
            motion::OP_ROOT_MOTION_REF_KEYS,
            motion::OP_ROOT_MOTION_AGENTS_GOAL,
        )
    },
    OpSpec {
        meta: OpMeta {
            batch_product: Some(("clip", "glb")),
            metrics_sidecar: Sidecar::WithConfig,
            ..OpMeta::NONE
        },
        batch_defaults: &["config", "thresholds"],
        check: Some(crate::validate::clip_edit_rules),
        ..row(
            "clip-edit",
            DomainId::Motion,
            Exec::Model(ModelExec {
                motion: MotionEdit::FromSourceClip,
                ..model(crate::clip_edit::edit)
            }),
            motion::OP_CLIP_EDIT_SCHEMA,
            Some(&motion::FACET_RESULT_CLIP_EDIT),
            motion::OP_CLIP_EDIT_REF_GROUP,
            motion::OP_CLIP_EDIT_REF_DESC,
            motion::OP_CLIP_EDIT_REF_KEYS,
            motion::OP_CLIP_EDIT_AGENTS_GOAL,
        )
    },
    OpSpec {
        meta: OpMeta {
            uses_render_slot: true,
            needs_ffmpeg_hash: true,
            batch_product: Some(("assets", "json")),
            ..OpMeta::NONE
        },
        check: Some(crate::validate::pyramid_rules),
        cameras: CamerasOut::Product,
        ..row(
            "calibrate-camera",
            DomainId::Motion,
            Exec::Model(model(crate::silhouette::calibrate)),
            motion::OP_CALIBRATE_CAMERA_SCHEMA,
            Some(&motion::FACET_RESULT_CALIBRATE_CAMERA),
            motion::OP_CALIBRATE_CAMERA_REF_GROUP,
            motion::OP_CALIBRATE_CAMERA_REF_DESC,
            motion::OP_CALIBRATE_CAMERA_REF_KEYS,
            motion::OP_CALIBRATE_CAMERA_AGENTS_GOAL,
        )
    },
    OpSpec {
        meta: OpMeta {
            uses_render_slot: true,
            needs_ffmpeg_hash: true,
            batch_product: Some(("clip", "glb")),
            ..OpMeta::NONE
        },
        batch_defaults: &["config", "thresholds"],
        check: Some(crate::validate::pyramid_rules),
        ..row(
            "silhouette-fit",
            DomainId::Motion,
            Exec::Model(ModelExec {
                motion: MotionEdit::Edit,
                ..model(crate::silhouette::fit)
            }),
            motion::OP_SILHOUETTE_FIT_SCHEMA,
            Some(&motion::FACET_RESULT_SILHOUETTE_FIT),
            motion::OP_SILHOUETTE_FIT_REF_GROUP,
            motion::OP_SILHOUETTE_FIT_REF_DESC,
            motion::OP_SILHOUETTE_FIT_REF_KEYS,
            motion::OP_SILHOUETTE_FIT_AGENTS_GOAL,
        )
    },
    OpSpec {
        fast: true,
        ..row(
            "sample",
            DomainId::Motion,
            Exec::Model(ModelExec {
                preview: true,
                ..model(crate::sample::run)
            }),
            motion::OP_SAMPLE_SCHEMA,
            Some(&motion::FACET_RESULT_SAMPLE),
            motion::OP_SAMPLE_REF_GROUP,
            motion::OP_SAMPLE_REF_DESC,
            motion::OP_SAMPLE_REF_KEYS,
            motion::OP_SAMPLE_AGENTS_GOAL,
        )
    },
    OpSpec {
        fast: true,
        check: Some(crate::validate::undo_rules),
        ..row(
            "undo",
            DomainId::Motion,
            Exec::Runtime {
                run: crate::server::Runtime::undo,
                preview: false,
            },
            motion::OP_UNDO_SCHEMA,
            Some(&motion::FACET_RESULT_UNDO),
            motion::OP_UNDO_REF_GROUP,
            motion::OP_UNDO_REF_DESC,
            motion::OP_UNDO_REF_KEYS,
            motion::OP_UNDO_AGENTS_GOAL,
        )
    },
    OpSpec {
        meta: OpMeta {
            uses_render_slot: true,
            needs_ffmpeg_hash: true,
            ..OpMeta::NONE
        },
        check: Some(crate::validate::shot_rules),
        compact_flag: true,
        pre_run_check: Some(crate::validate::shot_async_rules),
        hook_fields: HookFields::All,
        ..row(
            "shot",
            DomainId::Lookdev,
            Exec::Loader(|j, load| crate::shot::execute(j, load)),
            lookdev::OP_SHOT_SCHEMA,
            Some(&lookdev::FACET_RESULT_SHOT),
            lookdev::OP_SHOT_REF_GROUP,
            lookdev::OP_SHOT_REF_DESC,
            lookdev::OP_SHOT_REF_KEYS,
            lookdev::OP_SHOT_AGENTS_GOAL,
        )
    },
    OpSpec {
        meta: OpMeta {
            uses_render_slot: true,
            needs_ffmpeg_hash: true,
            batch_product: Some(("sheets", "png")),
            ..OpMeta::NONE
        },
        pre_run_check: Some(crate::validate::size_async_rules),
        cameras: CamerasOut::Field,
        ..row(
            "start",
            DomainId::Lookdev,
            Exec::Model(model(crate::render::render)),
            lookdev::OP_START_SCHEMA,
            Some(&lookdev::FACET_RESULT_START),
            lookdev::OP_START_REF_GROUP,
            lookdev::OP_START_REF_DESC,
            lookdev::OP_START_REF_KEYS,
            lookdev::OP_START_AGENTS_GOAL,
        )
    },
    OpSpec {
        meta: OpMeta {
            uses_render_slot: true,
            batch_product: Some(("sheets", "png")),
            ..OpMeta::NONE
        },
        pre_run_check: Some(crate::validate::size_async_rules),
        ..row(
            "sheet",
            DomainId::Lookdev,
            Exec::Model(model(crate::render::render)),
            lookdev::OP_SHEET_SCHEMA,
            Some(&lookdev::FACET_RESULT_SHEET),
            lookdev::OP_SHEET_REF_GROUP,
            lookdev::OP_SHEET_REF_DESC,
            lookdev::OP_SHEET_REF_KEYS,
            lookdev::OP_SHEET_AGENTS_GOAL,
        )
    },
    OpSpec {
        meta: OpMeta {
            uses_render_slot: true,
            batch_product: Some(("sheets", "png")),
            ..OpMeta::NONE
        },
        ..row(
            "motion-sheet",
            DomainId::Lookdev,
            Exec::Model(model(crate::motion_sheet::execute)),
            lookdev::OP_MOTION_SHEET_SCHEMA,
            Some(&lookdev::FACET_RESULT_MOTION_SHEET),
            lookdev::OP_MOTION_SHEET_REF_GROUP,
            lookdev::OP_MOTION_SHEET_REF_DESC,
            lookdev::OP_MOTION_SHEET_REF_KEYS,
            lookdev::OP_MOTION_SHEET_AGENTS_GOAL,
        )
    },
    OpSpec {
        meta: OpMeta {
            uses_render_slot: true,
            needs_ffmpeg_hash: true,
            batch_product: Some(("video", "mp4")),
            ..OpMeta::NONE
        },
        pre_run_check: Some(crate::validate::size_async_rules),
        ..row(
            "compare",
            DomainId::Lookdev,
            Exec::Model(model(crate::render::render)),
            lookdev::OP_COMPARE_SCHEMA,
            Some(&lookdev::FACET_RESULT_COMPARE),
            lookdev::OP_COMPARE_REF_GROUP,
            lookdev::OP_COMPARE_REF_DESC,
            lookdev::OP_COMPARE_REF_KEYS,
            lookdev::OP_COMPARE_AGENTS_GOAL,
        )
    },
    OpSpec {
        meta: OpMeta {
            uses_render_slot: true,
            needs_ffmpeg_hash: true,
            batch_product: Some(("sheets", "png")),
            ..OpMeta::NONE
        },
        batch_defaults: &["output_mode", "max_issues"],
        pre_run_check: Some(crate::validate::size_async_rules),
        ..row(
            "trails",
            DomainId::Lookdev,
            Exec::Model(model(crate::render::render)),
            lookdev::OP_TRAILS_SCHEMA,
            Some(&lookdev::FACET_RESULT_TRAILS),
            lookdev::OP_TRAILS_REF_GROUP,
            lookdev::OP_TRAILS_REF_DESC,
            lookdev::OP_TRAILS_REF_KEYS,
            lookdev::OP_TRAILS_AGENTS_GOAL,
        )
    },
    OpSpec {
        meta: OpMeta {
            uses_render_slot: true,
            batch_product: Some(("sheets", "png")),
            ..OpMeta::NONE
        },
        ..row(
            "shell",
            DomainId::Lookdev,
            Exec::Model(model(crate::shell::execute)),
            lookdev::OP_SHELL_SCHEMA,
            Some(&lookdev::FACET_RESULT_SHELL),
            lookdev::OP_SHELL_REF_GROUP,
            lookdev::OP_SHELL_REF_DESC,
            lookdev::OP_SHELL_REF_KEYS,
            lookdev::OP_SHELL_AGENTS_GOAL,
        )
    },
    OpSpec {
        meta: OpMeta {
            uses_render_slot: true,
            needs_ffmpeg_hash: true,
            batch_product: Some(("video", "mp4")),
            ..OpMeta::NONE
        },
        ..row(
            "edit",
            DomainId::Cinematic,
            Exec::Job {
                run: crate::edit::execute,
                preview: true,
            },
            cinematic::OP_EDIT_SCHEMA,
            Some(&cinematic::FACET_RESULT_EDIT),
            cinematic::OP_EDIT_REF_GROUP,
            cinematic::OP_EDIT_REF_DESC,
            cinematic::OP_EDIT_REF_KEYS,
            cinematic::OP_EDIT_AGENTS_GOAL,
        )
    },
    OpSpec {
        batch_defaults: &["output_mode", "max_issues"],
        check: Some(|j| {
            crate::validate::model_or_actors(j, false)?;
            crate::framing::check(j)
        }),
        hook_fields: HookFields::Physics,
        ..row(
            "framing-qa",
            DomainId::Cinematic,
            Exec::Loader(|j, load| crate::framing::execute(j, load)),
            cinematic::OP_FRAMING_QA_SCHEMA,
            Some(&shared::FACET_RESULT_FRAMING_QA),
            cinematic::OP_FRAMING_QA_REF_GROUP,
            cinematic::OP_FRAMING_QA_REF_DESC,
            cinematic::OP_FRAMING_QA_REF_KEYS,
            cinematic::OP_FRAMING_QA_AGENTS_GOAL,
        )
    },
    OpSpec {
        meta: OpMeta {
            needs_ffmpeg_hash: true,
            ..OpMeta::NONE
        },
        ..row(
            "beat-detect",
            DomainId::Cinematic,
            Exec::Job {
                run: crate::audio::execute,
                preview: false,
            },
            cinematic::OP_BEAT_DETECT_SCHEMA,
            Some(&cinematic::FACET_RESULT_BEAT_DETECT),
            cinematic::OP_BEAT_DETECT_REF_GROUP,
            cinematic::OP_BEAT_DETECT_REF_DESC,
            cinematic::OP_BEAT_DETECT_REF_KEYS,
            cinematic::OP_BEAT_DETECT_AGENTS_GOAL,
        )
    },
    OpSpec {
        meta: OpMeta {
            batch_product: Some(("audio", "wav")),
            ..OpMeta::NONE
        },
        // every reject before the job runs; a batch `@step` value waits for its step
        pre_run_check: Some(crate::sound::check),
        ..row(
            "sound",
            DomainId::Cinematic,
            Exec::Job {
                run: crate::sound::execute,
                preview: true,
            },
            cinematic::OP_SOUND_SCHEMA,
            Some(&cinematic::FACET_RESULT_SOUND),
            cinematic::OP_SOUND_REF_GROUP,
            cinematic::OP_SOUND_REF_DESC,
            cinematic::OP_SOUND_REF_KEYS,
            cinematic::OP_SOUND_AGENTS_GOAL,
        )
    },
    OpSpec {
        meta: OpMeta {
            uses_render_slot: true,
            needs_ffmpeg_hash: true,
            batch_product: Some(("sheets", "png")),
            ..OpMeta::NONE
        },
        ..row(
            "reference",
            DomainId::Cinematic,
            Exec::Job {
                run: crate::reference::review,
                preview: false,
            },
            cinematic::OP_REFERENCE_SCHEMA,
            Some(&cinematic::FACET_RESULT_REFERENCE),
            cinematic::OP_REFERENCE_REF_GROUP,
            cinematic::OP_REFERENCE_REF_DESC,
            cinematic::OP_REFERENCE_REF_KEYS,
            cinematic::OP_REFERENCE_AGENTS_GOAL,
        )
    },
    OpSpec {
        meta: OpMeta {
            uses_render_slot: true,
            needs_ffmpeg_hash: true,
            batch_product: Some(("sheets", "png")),
            ..OpMeta::NONE
        },
        ..row(
            "overlay",
            DomainId::Cinematic,
            Exec::Job {
                run: crate::reference::review,
                preview: true,
            },
            cinematic::OP_OVERLAY_SCHEMA,
            Some(&cinematic::FACET_RESULT_OVERLAY),
            cinematic::OP_OVERLAY_REF_GROUP,
            cinematic::OP_OVERLAY_REF_DESC,
            cinematic::OP_OVERLAY_REF_KEYS,
            cinematic::OP_OVERLAY_AGENTS_GOAL,
        )
    },
    row(
        "batch",
        DomainId::Pipeline,
        Exec::Batch,
        pipeline::OP_BATCH_SCHEMA,
        Some(&pipeline::FACET_RESULT_BATCH),
        pipeline::OP_BATCH_REF_GROUP,
        pipeline::OP_BATCH_REF_DESC,
        pipeline::OP_BATCH_REF_KEYS,
        pipeline::OP_BATCH_AGENTS_GOAL,
    ),
    OpSpec {
        batch_defaults: &["config", "thresholds", "output_mode", "max_issues"],
        hook_fields: HookFields::PhysicsScene,
        ..row(
            "score",
            DomainId::Pipeline,
            Exec::Runtime {
                run: crate::server::Runtime::score,
                preview: true,
            },
            pipeline::OP_SCORE_SCHEMA,
            Some(&pipeline::FACET_RESULT_SCORE),
            pipeline::OP_SCORE_REF_GROUP,
            pipeline::OP_SCORE_REF_DESC,
            pipeline::OP_SCORE_REF_KEYS,
            pipeline::OP_SCORE_AGENTS_GOAL,
        )
    },
    OpSpec {
        batch_defaults: &["output_mode", "max_issues"],
        ..row(
            "diff",
            DomainId::Pipeline,
            Exec::Model(ModelExec {
                preview: true,
                ..model(crate::quality::diff)
            }),
            pipeline::OP_DIFF_SCHEMA,
            Some(&pipeline::FACET_RESULT_DIFF),
            pipeline::OP_DIFF_REF_GROUP,
            pipeline::OP_DIFF_REF_DESC,
            pipeline::OP_DIFF_REF_KEYS,
            pipeline::OP_DIFF_AGENTS_GOAL,
        )
    },
    row(
        "job-status",
        DomainId::Pipeline,
        Exec::JobControl,
        pipeline::OP_JOB_STATUS_SCHEMA,
        Some(&pipeline::FACET_RESULT_JOB_STATUS),
        pipeline::OP_JOB_STATUS_REF_GROUP,
        pipeline::OP_JOB_STATUS_REF_DESC,
        pipeline::OP_JOB_STATUS_REF_KEYS,
        pipeline::OP_JOB_STATUS_AGENTS_GOAL,
    ),
    OpSpec {
        check: Some(crate::validate::job_wait_rules),
        ..row(
            "job-wait",
            DomainId::Pipeline,
            Exec::JobControl,
            pipeline::OP_JOB_WAIT_SCHEMA,
            Some(&pipeline::FACET_RESULT_JOB_WAIT),
            pipeline::OP_JOB_WAIT_REF_GROUP,
            pipeline::OP_JOB_WAIT_REF_DESC,
            pipeline::OP_JOB_WAIT_REF_KEYS,
            pipeline::OP_JOB_WAIT_AGENTS_GOAL,
        )
    },
    row(
        "job-cancel",
        DomainId::Pipeline,
        Exec::JobControl,
        pipeline::OP_JOB_CANCEL_SCHEMA,
        Some(&pipeline::FACET_RESULT_JOB_CANCEL),
        pipeline::OP_JOB_CANCEL_REF_GROUP,
        pipeline::OP_JOB_CANCEL_REF_DESC,
        pipeline::OP_JOB_CANCEL_REF_KEYS,
        pipeline::OP_JOB_CANCEL_AGENTS_GOAL,
    ),
    row(
        "job-list",
        DomainId::Pipeline,
        Exec::JobControl,
        pipeline::OP_JOB_LIST_SCHEMA,
        Some(&pipeline::FACET_RESULT_JOB_LIST),
        pipeline::OP_JOB_LIST_REF_GROUP,
        pipeline::OP_JOB_LIST_REF_DESC,
        pipeline::OP_JOB_LIST_REF_KEYS,
        pipeline::OP_JOB_LIST_AGENTS_GOAL,
    ),
];

pub fn find_op(name: &str) -> Option<&'static OpSpec> {
    OPS.iter().find(|op| op.name == name)
}

pub fn find_facet(name: &str) -> Option<&'static SchemaSpec> {
    let i = FACETS.binary_search_by_key(&name, |f| f.name).ok()?;
    let schema = &FACETS[i].schema;
    // Keep the compiled contract and its borrowed enum slices valid for the process
    // lifetime, including for callers that hold onto an earlier facet reference.
    use std::sync::OnceLock;
    static LOOK: OnceLock<SchemaSpec> = OnceLock::new();
    static MATERIAL: OnceLock<SchemaSpec> = OnceLock::new();
    static LOOK_NAMES: OnceLock<Vec<ConstVal>> = OnceLock::new();
    static MATERIAL_NAMES: OnceLock<Vec<ConstVal>> = OnceLock::new();
    let (facet, values) = match name {
        "look_preset" => (&LOOK, &LOOK_NAMES),
        "material_preset" => (&MATERIAL, &MATERIAL_NAMES),
        _ => return Some(schema),
    };
    Some(facet.get_or_init(|| {
        let extra = crate::preset_pack::names(name);
        if extra.is_empty() {
            return *schema;
        }
        let combined = values.get_or_init(|| {
            let mut all = schema.enum_vals.expect("preset enum").to_vec();
            all.extend(extra.into_iter().map(ConstVal::Str));
            all
        });
        SchemaSpec {
            enum_vals: Some(combined),
            ..*schema
        }
    }))
}

pub fn find_domain(id: &str) -> Option<&'static DomainSpec> {
    DOMAINS.iter().find(|d| d.id == id)
}

pub fn emit_job_schema() -> J {
    let one_of = arr(shared::ROOT_ONEOF_ORDER
        .iter()
        .map(|op| obj([("$ref", st(&format!("#/$defs/op_{op}")))])));
    let mut defs = BTreeMap::new();
    for op in OPS {
        defs.insert(format!("op_{}", op.name), op.schema.to_j());
    }
    for facet in FACETS {
        defs.insert(facet.name.to_owned(), facet.schema.to_j());
    }
    obj([
        ("$schema", st(shared::SCHEMA_URI)),
        ("title", st(shared::SCHEMA_TITLE)),
        ("version", J::Num(shared::SCHEMA_VERSION as f64)),
        ("oneOf", one_of),
        ("$defs", J::Obj(defs)),
        ("x-workflows", shared::WORKFLOWS_SPEC.to_j()),
        ("x-cli", shared::CLI_SPEC.to_j()),
    ])
}

fn push_json_str(out: &mut String, s: &str) {
    use std::fmt::Write;
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c < ' ' => write!(out, "\\u{:04x}", c as u32).unwrap(),
            c => out.push(c),
        }
    }
    out.push('"');
}

fn push_indent(out: &mut String, level: usize) {
    for _ in 0..level {
        out.push_str("  ");
    }
}

fn write_json_pretty(out: &mut String, val: &J, indent: usize) {
    use std::fmt::Write;
    match val {
        J::Null => out.push_str("null"),
        J::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        J::Num(n) => write!(out, "{}", n + 0.0).unwrap(),
        J::Str(s) => push_json_str(out, s),
        J::Arr(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push_str("[\n");
            for (i, item) in items.iter().enumerate() {
                push_indent(out, indent + 1);
                write_json_pretty(out, item, indent + 1);
                if i + 1 < items.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            push_indent(out, indent);
            out.push(']');
        }
        J::Obj(map) => {
            if map.is_empty() {
                out.push_str("{}");
                return;
            }
            out.push_str("{\n");
            for (i, (k, v)) in map.iter().enumerate() {
                push_indent(out, indent + 1);
                push_json_str(out, k);
                out.push_str(": ");
                write_json_pretty(out, v, indent + 1);
                if i + 1 < map.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            push_indent(out, indent);
            out.push('}');
        }
    }
}

/// 2-space indented JSON preserving `build.rs` wire-indexer line prefixes:
/// `  "version":`, `  "$defs": {`, `    "<def>": {`, `  "x-cli": {`.
pub fn emit_job_schema_pretty() -> String {
    let schema = emit_job_schema();
    let mut out = String::with_capacity(1_500_000);
    out.push_str("{\n");
    let top_order = [
        "$schema",
        "title",
        "version",
        "oneOf",
        "$defs",
        "x-workflows",
        "x-cli",
    ];
    for (i, key) in top_order.iter().enumerate() {
        push_indent(&mut out, 1);
        push_json_str(&mut out, key);
        out.push_str(": ");
        write_json_pretty(&mut out, &schema[*key], 1);
        if i + 1 < top_order.len() {
            out.push(',');
        }
        out.push('\n');
    }
    out.push_str("}\n");
    out
}

pub fn write_job_schema(path: &Path) -> R<()> {
    let content = emit_job_schema_pretty();
    std::fs::write(path, content.as_bytes()).map_err(|e| format!("{}: {e}", path.display()).into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn check_schema_tree(node: &SchemaSpec, ctx: &str) {
        if let Some(r) = node.ref_name {
            let exists = r
                .strip_prefix("op_")
                .is_some_and(|op| find_op(op).is_some())
                || find_facet(r).is_some();
            assert!(exists, "{ctx}: unresolved ref_name '{r}'");
        }
        for w in node.properties.windows(2) {
            assert!(
                w[0].name < w[1].name,
                "{ctx}: properties not strictly sorted: '{}' >= '{}'",
                w[0].name,
                w[1].name
            );
        }
        for f in node.properties {
            check_schema_tree(&f.schema, &format!("{ctx}.properties.{}", f.name));
        }
        if let Some(it) = node.items {
            check_schema_tree(it, &format!("{ctx}.items"));
        }
        if let AddlProps::Schema(s) = node.additional_properties {
            check_schema_tree(s, &format!("{ctx}.additionalProperties"));
        }
        for (i, s) in node.one_of.iter().enumerate() {
            check_schema_tree(s, &format!("{ctx}.oneOf[{i}]"));
        }
        for (i, s) in node.any_of.iter().enumerate() {
            check_schema_tree(s, &format!("{ctx}.anyOf[{i}]"));
        }
        for (i, s) in node.all_of.iter().enumerate() {
            check_schema_tree(s, &format!("{ctx}.allOf[{i}]"));
        }
        if let Some(s) = node.not {
            check_schema_tree(s, &format!("{ctx}.not"));
        }
        if let Some(s) = node.if_schema {
            check_schema_tree(s, &format!("{ctx}.if"));
        }
        if let Some(s) = node.then_schema {
            check_schema_tree(s, &format!("{ctx}.then"));
        }
        if let Some(s) = node.else_schema {
            check_schema_tree(s, &format!("{ctx}.else"));
        }
    }

    #[test]
    fn emitted_schema_matches_job_schema_json_losslessly() {
        let expected = crate::parse(include_bytes!("../../job.schema.json")).unwrap();
        let actual = emit_job_schema();
        assert_eq!(actual, expected);
    }

    #[test]
    fn emitted_pretty_schema_roundtrips_and_keeps_build_rs_prefixes() {
        let pretty = emit_job_schema_pretty();
        let reparsed = crate::parse(pretty.as_bytes()).unwrap();
        assert_eq!(reparsed, emit_job_schema());
        assert!(pretty.lines().any(|l| l.starts_with("  \"version\":")));
        assert!(pretty.lines().any(|l| l.starts_with("  \"$defs\": {")));
        assert!(pretty.lines().any(|l| l.starts_with("    \"op_")));
        assert!(pretty.lines().any(|l| l.starts_with("    \"result_")));
        assert!(pretty.lines().any(|l| l.starts_with("  \"x-cli\": {")));
    }

    #[test]
    fn ops_facets_and_refs_are_valid_and_sorted() {
        assert_eq!(OPS.len(), 42);
        let mut seen = BTreeSet::new();
        for op in OPS {
            assert!(seen.insert(op.name), "duplicate op '{}'", op.name);
            assert_eq!(op.domain, op.domain_id.as_str());
            assert!(find_domain(op.domain).is_some());
            assert!(!op.ref_description.is_empty());
            assert!(!op.agents_goal.is_empty());
            check_schema_tree(&op.schema, &format!("op_{}", op.name));
        }

        assert_eq!(FACETS.len(), 229);
        for w in FACETS.windows(2) {
            assert!(
                w[0].name < w[1].name,
                "FACETS not strictly sorted: '{}' >= '{}'",
                w[0].name,
                w[1].name
            );
        }
        for facet in FACETS {
            check_schema_tree(&facet.schema, facet.name);
        }
    }

    /// A range written in the reference table, as `size` (`400..`), is the one the schema checks.
    #[test]
    fn reference_ranges_are_the_schema_limits() {
        let mut seen = Vec::new();
        for op in OPS {
            for f in op.schema.properties {
                let Some((_, rest)) = op.ref_key_options.split_once(&format!("`{}` (", f.name))
                else {
                    continue;
                };
                let note = rest.split(')').next().unwrap();
                let Some((lo, hi)) = note.split('`').find_map(|t| t.split_once("..")) else {
                    continue;
                };
                let at = format!("{}.{}: `{note}`", op.name, f.name);
                let hi = hi.strip_prefix('=').map(|x| x.parse::<f64>().unwrap());
                assert_eq!(lo.parse().ok(), f.schema.minimum, "{at}");
                assert_eq!(hi, f.schema.maximum, "{at}");
                seen.push(format!("{}.{}", op.name, f.name));
            }
        }
        for at in ["mesh-polish.segments", "motion-sheet.size", "mesh-qa.stage"] {
            assert!(seen.iter().any(|s| s == at), "{at} not in {seen:?}");
        }
        // diff compares any number of clips
        let diff = find_op("diff").unwrap();
        let clips = diff.schema.properties.iter().find(|f| f.name == "clips");
        assert_eq!(clips.unwrap().schema.max_items, None);
        assert!(!diff.ref_description.contains("up to"));
    }

    #[test]
    fn is_only_required_and_const_eq_semantics() {
        let only_req = SchemaSpec {
            required: &["a"],
            ..SchemaSpec::EMPTY
        };
        assert!(only_req.is_only_required());

        let with_title = SchemaSpec {
            title: Some("t"),
            required: &["a"],
            ..SchemaSpec::EMPTY
        };
        assert!(!with_title.is_only_required());

        let with_desc = SchemaSpec {
            description: Some("d"),
            required: &["a"],
            ..SchemaSpec::EMPTY
        };
        assert!(!with_desc.is_only_required());

        let empty_req = SchemaSpec {
            explicit_empty_required: true,
            ..SchemaSpec::EMPTY
        };
        assert!(!empty_req.is_only_required());

        let cv = ConstVal::Obj(&[
            ("a", ConstVal::Num(1.0)),
            (
                "b",
                ConstVal::Arr(&[ConstVal::Bool(true), ConstVal::Str("x")]),
            ),
        ]);
        assert!(cv.eq_j(&cv.to_j()));
        assert!(!cv.eq_j(&obj([("a", J::Num(2.0))])));
    }
}
