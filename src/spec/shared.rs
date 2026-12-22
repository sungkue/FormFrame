// OpSpec source. After editing, sync the derived JSON schema and documentation via
// cargo test --test p1_doc_drift_gate sync_repo_docs_and_schema -- --ignored
#![allow(
    clippy::approx_constant,
    clippy::excessive_precision,
    clippy::needless_update
)]

use super::{AddlProps, ConstVal, DomainId, FacetSpec, FieldSpec, SchemaSpec, TypeSpec};

pub const SCHEMA_URI: &str = "https://json-schema.org/draft/2020-12/schema";
pub const SCHEMA_TITLE: &str = "FormFrame JSON inputs and results";
pub const SCHEMA_VERSION: u64 = 1;
pub const ROOT_ONEOF_ORDER: &[&str] = &[
    "make-model",
    "inspect",
    "sample",
    "start",
    "retarget",
    "clip-edit",
    "align",
    "reference",
    "overlay",
    "compare",
    "sheet",
    "trails",
    "score",
    "diff",
    "sync-check",
    "triangulate",
    "contact-detect",
    "mirror-fix",
    "root-motion",
    "game-timing",
    "batch",
    "assemble",
    "shot",
    "retopo",
    "bake-maps",
    "job-status",
    "job-cancel",
    "job-list",
    "job-wait",
    "beat-detect",
    "sound",
    "silhouette-fit",
    "calibrate-camera",
    "edit",
    "rig",
    "framing-qa",
    "undo",
    "motion-sheet",
    "mesh-qa",
    "shape-diff",
    "mesh-polish",
    "shell",
];
pub const CLI_STREAM_HELP: &str = "formframe stream --help (shared daemon, per-client JSONL, save/use, unset/splice/patch, pick/get)";

pub const WORKFLOWS_SPEC: ConstVal = ConstVal::Obj(&[(
    "master_modeling",
    ConstVal::Obj(&[
        (
            "anti_programmer_art_rules",
            ConstVal::Arr(&[
                ConstVal::Str("Bevel 90-degree CSG primitive edges with mesh-polish."),
                ConstVal::Str(
                    "Differential bevels via part_rules: primary silhouette > secondary housing > preserve_sharp cutting blades.",
                ),
                ConstVal::Str(
                    "Procedural parting/collar grooves (plane_ring, collar_groove, line_groove) break raw part clipping intersections.",
                ),
                ConstVal::Str(
                    "A 70:20:10 primary/secondary/micro detail balance reads well; zebra and curvature passes show surface continuity.",
                ),
            ]),
        ),
        (
            "description",
            ConstVal::Str(
                "make-model blockout to polished, retopologized, PBR-baked prop with look-dev renders. Inspection ops (mesh-qa, shape-diff, framing-qa) exist as standalone tools.",
            ),
        ),
        (
            "stages",
            ConstVal::Arr(&[
                ConstVal::Obj(&[
                    ("name", ConstVal::Str("Blockout")),
                    ("ops", ConstVal::Arr(&[ConstVal::Str("make-model")])),
                    ("stage", ConstVal::Num(1.0)),
                ]),
                ConstVal::Obj(&[
                    ("name", ConstVal::Str("Secondary Forms & Proportions")),
                    (
                        "ops",
                        ConstVal::Arr(&[ConstVal::Str("make-model"), ConstVal::Str("shot")]),
                    ),
                    (
                        "passes",
                        ConstVal::Arr(&[ConstVal::Str("rgb"), ConstVal::Str("zebra")]),
                    ),
                    ("stage", ConstVal::Num(2.0)),
                ]),
                ConstVal::Obj(&[
                    ("look_preset", ConstVal::Str("modeling_catchlight")),
                    ("name", ConstVal::Str("High-Poly Edge Polish & Grooves")),
                    (
                        "ops",
                        ConstVal::Arr(&[ConstVal::Str("mesh-polish"), ConstVal::Str("shot")]),
                    ),
                    (
                        "passes",
                        ConstVal::Arr(&[
                            ConstVal::Str("rgb"),
                            ConstVal::Str("zebra"),
                            ConstVal::Str("curvature"),
                        ]),
                    ),
                    ("stage", ConstVal::Num(3.0)),
                ]),
                ConstVal::Obj(&[
                    (
                        "bake_maps",
                        ConstVal::Arr(&[
                            ConstVal::Str("base_color"),
                            ConstVal::Str("normal"),
                            ConstVal::Str("ao"),
                            ConstVal::Str("curvature"),
                            ConstVal::Str("cavity"),
                        ]),
                    ),
                    ("name", ConstVal::Str("Retopo, UV Unwrap & PBR Baking")),
                    (
                        "ops",
                        ConstVal::Arr(&[ConstVal::Str("retopo"), ConstVal::Str("bake-maps")]),
                    ),
                    ("stage", ConstVal::Num(4.0)),
                ]),
                ConstVal::Obj(&[
                    (
                        "look_presets",
                        ConstVal::Arr(&[
                            ConstVal::Str("cinematic_agx"),
                            ConstVal::Str("ink_wash_drama"),
                        ]),
                    ),
                    ("name", ConstVal::Str("Final Look-Dev Showcase")),
                    ("ops", ConstVal::Arr(&[ConstVal::Str("shot")])),
                    ("stage", ConstVal::Num(5.0)),
                ]),
            ]),
        ),
        ("title", ConstVal::Str("Master Modeling Workflow")),
    ]),
)]);

pub const CLI_SPEC: ConstVal = ConstVal::Obj(&[
    (
        "auto",
        ConstVal::Str(
            "Omit mapping for joint-name or anatomy and hierarchy matching. Omit explicit source ranges and anchors to retain reliable motion. retarget.timing accepts game seconds and estimates source events from body-relative limb speed. Inspect result.rig, source_event, source_range, and QA before release. NPY has no names; provide joint_names.",
        ),
    ),
    (
        "batch",
        ConstVal::Str(
            "@id is the previous product; @id.cameras the cameras path; @id.result.field selects receipt JSON. Outputs isolated by action/version.",
        ),
    ),
    (
        "cache",
        ConstVal::Str(
            "SHA-256 of request, executable, referenced external preset definitions, relevant input and codec files. A single version is immutable. Timing/resource logs are measured separately from the deterministic products.",
        ),
    ),
    (
        "call",
        ConstVal::Str(
            "formframe <op>|submit [--auto-start] [--pipe NAME] [--cpu-pct N] [--mem-mb N] [--renderer auto|gpu|cpu (default auto)] [--standalone [--threads N|auto] [--renders N|auto] [--pin|--no-pin]] [--json] JOB.json|- ; formframe [<op>] --help",
        ),
    ),
    (
        "describe",
        ConstVal::Str(
            "formframe init | formframe tool index --json (built-in map <= 2560 bytes) | formframe tool domain <domain> --json | formframe tool describe --op <op> --json (--fields a.b expands a sub-field, --fields @facet expands a group, --full returns the full op schema) | formframe tool template <op> --minimal --json | formframe tool describe --json (full schema)",
        ),
    ),
    (
        "dry_run",
        ConstVal::Str("formframe batch --dry-run --json manifest.json"),
    ),
    (
        "environment",
        ConstVal::Str(
            "FORMFRAME_PRESETS_DIR selects declarative JSON packs. External processes use FORMFRAME_FFMPEG, FORMFRAME_FFPROBE and FORMFRAME_INSTANT_MESHES executable paths, FORMFRAME_PATH_DIR and FORMFRAME_NEDO_HOME runtime directories. Set overrides before starting the daemon.",
        ),
    ),
    (
        "human",
        ConstVal::Str(
            "--human prints a short Korean summary on stderr. --json keeps stdout machine-readable.",
        ),
    ),
    (
        "job_preferences",
        ConstVal::Str(
            "All jobs support --prefer quality or --prefer speed via submit, direct commands and stream. Dry-run shows recommendations per job and batch step. Empty patches preserve settings. --override wins.",
        ),
    ),
    (
        "multiview",
        ConstVal::Str(
            "NPZ automatically chooses per-frame detections, rejects inverted/outlying upright panels, resolves bilateral joints, and reports raw fit residuals before adaptive filtering. meters_per_unit converts the 0.05 m panel gate.",
        ),
    ),
    (
        "output",
        ConstVal::Str(
            "{result,metrics,adjusted?} or {error,metrics?,adjusted?,hint?,did_you_mean?}. QA verdicts exit 0, execution or validation errors exit 1. metrics.warnings includes Windows job assignment error 5 when worker limits remain active without the job cap. Synchronous result schemas are result_<op>. Async submission returns result_queued. Read completed results with job-status or job-wait. Relative paths resolve at the manifest. IDs use #index.",
        ),
    ),
    (
        "quality",
        ConstVal::Str(
            "A standalone clip export also produces <stem>.metrics.json; the batch layout puts the first score in metrics.json. Apparel accepts a closed animated body_mesh or a bone capsule.",
        ),
    ),
    (
        "recipes",
        ConstVal::Obj(&[
            (
                "grip",
                ConstVal::Obj(&[
                    ("clip", ConstVal::Str("Grip")),
                    (
                        "ik_targets",
                        ConstVal::Arr(&[ConstVal::Obj(&[
                            (
                                "bones",
                                ConstVal::Arr(&[
                                    ConstVal::Str("LeftArm"),
                                    ConstVal::Str("LeftForeArm"),
                                    ConstVal::Str("LeftHand"),
                                ]),
                            ),
                            ("target_bone", ConstVal::Str("RightHand")),
                            (
                                "target_offset",
                                ConstVal::Arr(&[
                                    ConstVal::Num(0.0),
                                    ConstVal::Num(0.15),
                                    ConstVal::Num(0.0),
                                ]),
                            ),
                        ])]),
                    ),
                    ("model", ConstVal::Str("actor.glb")),
                    ("op", ConstVal::Str("retarget")),
                    ("output", ConstVal::Str("grip.glb")),
                    ("tracks", ConstVal::Str("tracks.json")),
                ]),
            ),
            (
                "loop",
                ConstVal::Obj(&[
                    ("clip", ConstVal::Str("WalkLoop")),
                    ("compress_tol_deg", ConstVal::Num(0.15)),
                    ("loop_blend_frames", ConstVal::Num(4.0)),
                    ("model", ConstVal::Str("actor.glb")),
                    ("op", ConstVal::Str("clip-edit")),
                    ("output", ConstVal::Str("loop.glb")),
                    ("source_clip", ConstVal::Str("Walk")),
                ]),
            ),
            (
                "retopo_bake",
                ConstVal::Obj(&[
                    (
                        "actions",
                        ConstVal::Arr(&[ConstVal::Obj(&[
                            ("name", ConstVal::Str("lod")),
                            (
                                "steps",
                                ConstVal::Arr(&[
                                    ConstVal::Obj(&[
                                        ("id", ConstVal::Str("low")),
                                        ("mode", ConstVal::Str("skin_aware")),
                                        ("model", ConstVal::Str("high.glb")),
                                        ("op", ConstVal::Str("retopo")),
                                        ("unwrap_uv", ConstVal::Bool(true)),
                                    ]),
                                    ConstVal::Obj(&[
                                        ("high", ConstVal::Str("high.glb")),
                                        ("id", ConstVal::Str("baked")),
                                        ("low", ConstVal::Str("@low")),
                                        ("op", ConstVal::Str("bake-maps")),
                                    ]),
                                ]),
                            ),
                            ("version", ConstVal::Str("v1")),
                        ])]),
                    ),
                    ("op", ConstVal::Str("batch")),
                    ("root_dir", ConstVal::Str("build")),
                ]),
            ),
            (
                "temporal_continuity",
                ConstVal::Obj(&[
                    (
                        "actors",
                        ConstVal::Arr(&[
                            ConstVal::Obj(&[
                                (
                                    "beats",
                                    ConstVal::Arr(&[
                                        ConstVal::Obj(&[
                                            ("clip", ConstVal::Str("Walk")),
                                            ("t0", ConstVal::Num(0.0)),
                                            ("t1", ConstVal::Num(2.0)),
                                        ]),
                                        ConstVal::Obj(&[
                                            ("chain_root", ConstVal::Bool(true)),
                                            ("clip", ConstVal::Str("Reach")),
                                            ("crossfade_s", ConstVal::Num(0.2)),
                                            ("model", ConstVal::Str("anim_pack.glb")),
                                            ("t0", ConstVal::Num(2.0)),
                                            ("t1", ConstVal::Num(4.0)),
                                        ]),
                                    ]),
                                ),
                                (
                                    "ik_targets",
                                    ConstVal::Arr(&[ConstVal::Obj(&[
                                        (
                                            "bones",
                                            ConstVal::Arr(&[
                                                ConstVal::Str("RightArm"),
                                                ConstVal::Str("RightForeArm"),
                                                ConstVal::Str("RightHand"),
                                            ]),
                                        ),
                                        ("ease_in_f", ConstVal::Num(6.0)),
                                        ("ease_out_f", ConstVal::Num(6.0)),
                                        ("from_frame", ConstVal::Num(60.0)),
                                        (
                                            "target_pos",
                                            ConstVal::Arr(&[
                                                ConstVal::Num(1.22),
                                                ConstVal::Num(0.98),
                                                ConstVal::Num(-10.18),
                                            ]),
                                        ),
                                        ("to_frame", ConstVal::Num(90.0)),
                                    ])]),
                                ),
                                ("inherit_state", ConstVal::Bool(true)),
                                ("label", ConstVal::Str("hero")),
                                (
                                    "look_at",
                                    ConstVal::Obj(&[
                                        ("delay_s", ConstVal::Num(0.1)),
                                        ("duration_s", ConstVal::Num(0.35)),
                                        ("on_trigger", ConstVal::Str("lamp3_auto")),
                                    ]),
                                ),
                                ("model", ConstVal::Str("hero.glb")),
                            ]),
                            ConstVal::Obj(&[
                                ("clip", ConstVal::Str("Drift")),
                                ("label", ConstVal::Str("ghost")),
                                ("model", ConstVal::Str("ghost.glb")),
                                ("sample_fps", ConstVal::Num(6.0)),
                            ]),
                        ]),
                    ),
                    ("events_out", ConstVal::Str("cut02_events.json")),
                    ("fps", ConstVal::Num(24.0)),
                    ("initial_state", ConstVal::Str("cut01_state.json")),
                    (
                        "material_keys",
                        ConstVal::Arr(&[ConstVal::Obj(&[
                            ("curve", ConstVal::Str("step")),
                            (
                                "emissive",
                                ConstVal::Arr(&[
                                    ConstVal::Num(0.0),
                                    ConstVal::Num(0.0),
                                    ConstVal::Num(0.0),
                                ]),
                            ),
                            ("frame", ConstVal::Num(0.0)),
                            ("match", ConstVal::Str("lamp_diff_3")),
                        ])]),
                    ),
                    ("op", ConstVal::Str("shot")),
                    ("output", ConstVal::Str("cut02.mp4")),
                    (
                        "point_lights",
                        ConstVal::Arr(&[ConstVal::Obj(&[
                            ("id", ConstVal::Str("lamp3_pt")),
                            ("intensity", ConstVal::Num(0.0)),
                            (
                                "pos",
                                ConstVal::Arr(&[
                                    ConstVal::Num(0.05),
                                    ConstVal::Num(2.6),
                                    ConstVal::Num(-16.55),
                                ]),
                            ),
                        ])]),
                    ),
                    (
                        "proximity_triggers",
                        ConstVal::Arr(&[ConstVal::Obj(&[
                            (
                                "actions",
                                ConstVal::Arr(&[
                                    ConstVal::Obj(&[
                                        (
                                            "color",
                                            ConstVal::Arr(&[
                                                ConstVal::Num(0.6),
                                                ConstVal::Num(1.0),
                                                ConstVal::Num(0.96),
                                            ]),
                                        ),
                                        ("intensity", ConstVal::Num(16.0)),
                                        ("light_id", ConstVal::Str("lamp3_pt")),
                                    ]),
                                    ConstVal::Obj(&[
                                        (
                                            "emissive",
                                            ConstVal::Arr(&[
                                                ConstVal::Num(0.6),
                                                ConstVal::Num(1.0),
                                                ConstVal::Num(0.96),
                                            ]),
                                        ),
                                        ("emissive_scale", ConstVal::Num(12.0)),
                                        ("material_match", ConstVal::Str("lamp_diff_3")),
                                    ]),
                                ]),
                            ),
                            ("actor", ConstVal::Str("ghost")),
                            ("bone", ConstVal::Str("Hips")),
                            ("hold_s", ConstVal::Num(2.5)),
                            ("id", ConstVal::Str("lamp3_auto")),
                            ("overshoot", ConstVal::Num(1.35)),
                            (
                                "pos",
                                ConstVal::Arr(&[
                                    ConstVal::Num(0.05),
                                    ConstVal::Num(1.2),
                                    ConstVal::Num(-16.55),
                                ]),
                            ),
                            ("radius", ConstVal::Num(4.0)),
                        ])]),
                    ),
                    ("state_out", ConstVal::Str("cut02_state.json")),
                ]),
            ),
        ]),
    ),
    (
        "serve",
        ConstVal::Str(
            "formframe serve [--cpu-pct N] [--threads N|auto] [--renders N|auto] [--mem-mb N] [--renderer auto|gpu|cpu (default auto)] [--pin|--no-pin] [--pipe NAME]",
        ),
    ),
    (
        "shot_preferences",
        ConstVal::Str(
            "submit --dry-run returns result.recommendations. Use --prefer speed --scope preview for review, --prefer quality for delivery. Explicit --override wins. Omit --prefer to keep the original settings.",
        ),
    ),
    (
        "stream",
        ConstVal::Str(
            "formframe stream --help (shared daemon, per-client JSONL, save/use, unset/splice/patch, pick/get)",
        ),
    ),
    (
        "thresholds",
        ConstVal::Str(
            "Each metric has warn, optional fail and direction (max or min). A request table replaces the built-in one per key; null leaves a metric unrated. fall, popping, floating, com_drift and mesh_penetration_cm have no built-in entry outside output_mode gate. unmeasured, unrated and not_applicable metrics do not change status and are listed in the result arrays of those names. score_measured_100 weights measured pass/warn/fail as 1/.5/0.",
        ),
    ),
    (
        "time_edit",
        ConstVal::Str(
            "calib_frames and source_range are inclusive original frame bounds; cut is a list of inclusive deleted intervals. retime keeps original source indices. idle_in_s/idle_from_s use output seconds. rotation_sigma uses output frames; hit_frame ± hit_protect stays locked.",
        ),
    ),
    (
        "timing",
        ConstVal::Str(
            "tell_s and hit_s are measured from start; recovery_s is the duration after hit.",
        ),
    ),
    (
        "tracks",
        ConstVal::Str(
            "joints maps joint names to [x,y,z] arrays per frame; null means occluded. NPY is little-endian F x J x 3, named by mapping.joint_names.",
        ),
    ),
    (
        "trail_groups",
        ConstVal::Str(
            "groups selects names in bone_groups, or legs/tail/head inferred from bone names. rotation_axes draws local bone axes for selected markers at the hit or final pose.",
        ),
    ),
    (
        "transport",
        ConstVal::Str(
            "Local Windows named pipe, little-endian uint32 length + UTF-8 request and response. Multi-shot workers may open the pipe directly without starting a CLI client.",
        ),
    ),
    (
        "units",
        ConstVal::Str(
            "meters_per_unit from input/cameras or subject_height_m establishes physical scale. Legacy unitless cameras use stature-relative contact and panel thresholds.",
        ),
    ),
    (
        "video_compare",
        ConstVal::Str(
            "Video column: video, panel (side/q45/front/full), optional crop [x0,width], retime [[source_video_frame,output_frame],...] or keys [{video_frame,clip_frame,curve?}]. Clip-frame indices in video columns refer to output fps. source_frames accepts retarget.result.source_frames. Video exposure always averages every original frame; time mapping also locates the hit in that video.",
        ),
    ),
    (
        "views",
        ConstVal::Str(
            "Each named view accepts {joints:{name:[[u,v,confidence],null,...]}} or an existing pipeline numpy.savez NPZ (img_c,vis_c,fps).",
        ),
    ),
    (
        "world",
        ConstVal::Str(
            "shot state_out writes the end-frame world (actors/lights/materials/triggers); the next cut reads it with initial_state (+ actors[].inherit_state). material_keys and proximity_triggers drive lights/emission per frame on CPU and GPU; events_out/result.events give enter/exit frames for SFX/subtitle sync.",
        ),
    ),
]);

pub const FACET_BIND: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "A point on an actor: offset from bone in space axes. Without at it follows every frame; with at it is frozen there.",
    ),
    required: &["actor"],
    properties: &[
        FieldSpec {
            name: "actor",
            schema: SchemaSpec {
                description: Some("Actor index (top-level model first) or label."),
                one_of: &[
                    SchemaSpec {
                        ty: TypeSpec::One("integer"),
                        minimum: Some(0.0),
                        ..SchemaSpec::EMPTY
                    },
                    SchemaSpec {
                        ty: TypeSpec::One("string"),
                        min_length: Some(1),
                        ..SchemaSpec::EMPTY
                    },
                ],
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "at",
            schema: SchemaSpec {
                description: Some("Freeze time: the point at that instant."),
                one_of: &[
                    SchemaSpec {
                        ty: TypeSpec::One("number"),
                        description: Some("Seconds from frame 0 (output)."),
                        minimum: Some(0.0),
                        ..SchemaSpec::EMPTY
                    },
                    SchemaSpec {
                        ty: TypeSpec::One("string"),
                        min_length: Some(1),
                        ..SchemaSpec::EMPTY
                    },
                ],
                x_time: Some("s:output"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "bone",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Node name or \"#<node>\"; default the root bone (actor origin without one).",
                ),
                min_length: Some(1),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "offset",
            schema: SchemaSpec {
                description: Some("m, in `space` axes; default [0,0,0]."),
                ref_name: Some("shot_vector"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "space",
            schema: SchemaSpec {
                title: Some("Axes the offset is measured in"),
                description: Some(
                    "Axes of offset: world (default, Y up), actor placement, bone frame, camera (right, up, back; lights only).",
                ),
                enum_vals: Some(&[
                    ConstVal::Str("world"),
                    ConstVal::Str("actor"),
                    ConstVal::Str("bone"),
                    ConstVal::Str("camera"),
                ]),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const FACET_BOUNDS_CLAMP: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "Root XZ bounds clamp and soft wall collision guard applied before IK and look-at solving.",
    ),
    properties: &[
        FieldSpec {
            name: "margin",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Root keep-out distance (m) from bounds and walls. Walls without their own margin use it; min..max must span 2 x margin.",
                ),
                default: Some(ConstVal::Num(0.0)),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "max_x",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Highest world X (m) for the actor root. Omit = no bound; the root stays margin inside it.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "max_z",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Highest world Z (m) for the actor root. Omit = no bound; the root stays margin inside it.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "min_x",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Lowest world X (m) for the actor root. Omit = no bound; the root stays margin inside it.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "min_z",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Lowest world Z (m) for the actor root. Omit = no bound; the root stays margin inside it.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "soft_zone",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Width (m) of the easing band around margin. 0 = hard stop; walls without their own use it.",
                ),
                default: Some(ConstVal::Num(0.0)),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "walls",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some("Extra planes (point, normal) the actor root stays in front of."),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    required: &["point", "normal"],
                    properties: &[
                        FieldSpec {
                            name: "margin",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some(
                                    "Root keep-out distance (m) from this wall. Omit = bounds_clamp margin.",
                                ),
                                minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "normal",
                            schema: SchemaSpec {
                                title: Some("Wall normal; root kept on the side it points to"),
                                description: Some(
                                    "World plane normal (normalized); the actor's placement point is kept on the side it points to.",
                                ),
                                ref_name: Some("shot_vector"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "point",
                            schema: SchemaSpec {
                                description: Some("World point on the wall plane."),
                                ref_name: Some("shot_vector"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "soft_zone",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some(
                                    "Easing band width (m) for this wall. 0 = hard stop; omit = bounds_clamp soft_zone.",
                                ),
                                minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                    ],
                    additional_properties: AddlProps::Closed,
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const FACET_CAMERA_DOLLY_ZOOM: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    required: &["fov_start_deg", "fov_end_deg"],
    properties: &[
        FieldSpec {
            name: "curve",
            schema: SchemaSpec {
                description: Some("Easing of the FOV change from start_frame to end_frame."),
                ref_name: Some("curve"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "end_frame",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "World frame where the dolly zoom ends. Omitted or <= start_frame: FOV stays at fov_start_deg.",
                ),
                minimum: Some(0.0),
                x_time: Some("f:world"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "fov_end_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "FOV (deg) at end_frame; eye distance changes to keep subject size.",
                ),
                minimum: Some(1.0),
                maximum: Some(178.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "fov_start_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Vertical FOV (deg) at start_frame; fixes the framed height kept constant.",
                ),
                minimum: Some(1.0),
                maximum: Some(178.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "start_frame",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("World frame where the dolly zoom starts."),
                minimum: Some(0.0),
                x_time: Some("f:world"),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const FACET_CAMERA_HANDHELD_DRIFT: SchemaSpec = SchemaSpec {
    one_of: &[
        SchemaSpec {
            ty: TypeSpec::One("boolean"),
            ..SchemaSpec::EMPTY
        },
        SchemaSpec {
            ty: TypeSpec::One("object"),
            properties: &[
                FieldSpec {
                    name: "amplitude",
                    schema: SchemaSpec {
                        ty: TypeSpec::One("number"),
                        description: Some(
                            "Eye sway in metres. By default the aim point follows 35% of the shift.",
                        ),
                        minimum: Some(0.0),
                        maximum: Some(2.0),
                        ..SchemaSpec::EMPTY
                    },
                },
                FieldSpec {
                    name: "frequency_hz",
                    schema: SchemaSpec {
                        ty: TypeSpec::One("number"),
                        description: Some(
                            "Noise rate of the drift; higher = faster, busier wobble.",
                        ),
                        exclusive_minimum: Some(0.0),
                        maximum: Some(10.0),
                        ..SchemaSpec::EMPTY
                    },
                },
                FieldSpec {
                    name: "look",
                    schema: SchemaSpec {
                        ty: TypeSpec::One("number"),
                        title: Some("Aim-point drift, fraction of eye-target distance"),
                        description: Some(
                            "Independent aim drift relative to the eye-target distance, for example 0.0042. Zero fixes the aim point. Omit to follow 35% of eye movement.",
                        ),
                        minimum: Some(0.0),
                        maximum: Some(0.1),
                        ..SchemaSpec::EMPTY
                    },
                },
                FieldSpec {
                    name: "rot_deg",
                    schema: SchemaSpec {
                        ty: TypeSpec::One("number"),
                        description: Some("Peak camera roll wobble, deg."),
                        minimum: Some(0.0),
                        maximum: Some(20.0),
                        ..SchemaSpec::EMPTY
                    },
                },
                FieldSpec {
                    name: "seed",
                    schema: SchemaSpec {
                        ty: TypeSpec::One("integer"),
                        description: Some(
                            "Noise seed; another value gives a different repeatable drift.",
                        ),
                        minimum: Some(0.0),
                        maximum: Some(4294967295.0),
                        ..SchemaSpec::EMPTY
                    },
                },
                FieldSpec {
                    name: "tremor",
                    schema: SchemaSpec {
                        ty: TypeSpec::One("number"),
                        title: Some("Fast shake as a fraction of slow sway"),
                        description: Some(
                            "Adds shake at 5.7 times the drift frequency. Use 0.1 for a handheld camera.",
                        ),
                        default: Some(ConstVal::Num(0.0)),
                        minimum: Some(0.0),
                        maximum: Some(1.0),
                        ..SchemaSpec::EMPTY
                    },
                },
            ],
            additional_properties: AddlProps::Closed,
            ..SchemaSpec::EMPTY
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_CAMERA_KEYS_LIST: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("array"),
    description: Some(
        "Camera keys in increasing frame order for cuts or moves in one shot. Multi-camera cuts keep the same actors and props without re-creating them. A key changes only the fields it names; set curve \"step\" for an instant hard cut to the next key, or \"linear\"/\"ease_in_out\" to move the camera smoothly. shot_size first resets target, eye and fov to its framing. pos places the eye at a world point; yaw_deg/pitch_deg/distance place it around target. curve and orbit describe the span starting at their key. orbit_arc, dolly_zoom and handheld_drift run over the keys.",
    ),
    items: Some(&SchemaSpec {
        ty: TypeSpec::One("object"),
        required: &["frame"],
        properties: &[
            FieldSpec {
                name: "curve",
                schema: SchemaSpec {
                    description: Some("Easing from this key to the next key."),
                    ref_name: Some("curve"),
                    ..SchemaSpec::EMPTY
                },
            },
            FieldSpec {
                name: "distance",
                schema: SchemaSpec {
                    ty: TypeSpec::One("number"),
                    description: Some(
                        "Orbit radius from target to eye at this key in metres, > 0. Omitted: the previous key's value.",
                    ),
                    exclusive_minimum: Some(0.0),
                    ..SchemaSpec::EMPTY
                },
            },
            FieldSpec {
                name: "fov_deg",
                schema: SchemaSpec {
                    ty: TypeSpec::One("number"),
                    description: Some(
                        "Vertical field of view in degrees at this key (frame top to bottom), 1..179. Omitted: the previous key's value; eases to the next key by this key's curve (default linear).",
                    ),
                    minimum: Some(1.0),
                    exclusive_maximum: Some(179.0),
                    ..SchemaSpec::EMPTY
                },
            },
            FieldSpec {
                name: "frame",
                schema: SchemaSpec {
                    ty: TypeSpec::One("integer"),
                    description: Some("World frame where this key's camera state is reached."),
                    minimum: Some(0.0),
                    x_time: Some("f:world"),
                    ..SchemaSpec::EMPTY
                },
            },
            FieldSpec {
                name: "mark",
                schema: SchemaSpec {
                    ty: TypeSpec::One("string"),
                    title: Some("Name for referencing this key's time"),
                    description: Some(
                        "Names this item for time fields: <mark> = its start, <mark>:end = its end (letters, digits, _ and -).",
                    ),
                    min_length: Some(1),
                    ..SchemaSpec::EMPTY
                },
            },
            FieldSpec {
                name: "near_clip",
                schema: SchemaSpec {
                    ty: TypeSpec::One("number"),
                    description: Some("Near clip distance in meters, as camera.near_clip."),
                    minimum: Some(0.001),
                    ..SchemaSpec::EMPTY
                },
            },
            FieldSpec {
                name: "orbit",
                schema: SchemaSpec {
                    ty: TypeSpec::One("boolean"),
                    title: Some("Arc the eye around target to the next key"),
                    description: Some(
                        "true: from this key to the next, swing the eye through yaw, pitch and distance around the target instead of a straight line. Needs both keys placed by angles, not pos.",
                    ),
                    ..SchemaSpec::EMPTY
                },
            },
            FieldSpec {
                name: "ortho_scale",
                schema: SchemaSpec {
                    ty: TypeSpec::One("number"),
                    description: Some(
                        "projection ortho only: world height in metres the frame shows at this key.",
                    ),
                    exclusive_minimum: Some(0.0),
                    ..SchemaSpec::EMPTY
                },
            },
            FieldSpec {
                name: "pitch_deg",
                schema: SchemaSpec {
                    ty: TypeSpec::One("number"),
                    description: Some(
                        "Eye elevation over the target, deg; + = above, looking down. Omitted keeps the previous angle; pos overrides it.",
                    ),
                    ..SchemaSpec::EMPTY
                },
            },
            FieldSpec {
                name: "pos",
                schema: SchemaSpec {
                    description: Some(
                        "Eye position at this key, world metres. Omitted: the previous key's value. Or a bind {actor, bone, offset, space, at}: see $defs/bind.",
                    ),
                    one_of: &[
                        SchemaSpec {
                            ty: TypeSpec::One("array"),
                            items: Some(&SchemaSpec {
                                ty: TypeSpec::One("number"),
                                ..SchemaSpec::EMPTY
                            }),
                            min_items: Some(3),
                            max_items: Some(3),
                            ..SchemaSpec::EMPTY
                        },
                        SchemaSpec {
                            ref_name: Some("bind"),
                            ..SchemaSpec::EMPTY
                        },
                    ],
                    x_pos: true,
                    ..SchemaSpec::EMPTY
                },
            },
            FieldSpec {
                name: "projection",
                schema: SchemaSpec {
                    description: Some(
                        "ortho = parallel view sized by ortho_scale; perspective uses fov_deg. Holds until a later key changes it.",
                    ),
                    enum_vals: Some(&[ConstVal::Str("perspective"), ConstVal::Str("ortho")]),
                    ..SchemaSpec::EMPTY
                },
            },
            FieldSpec {
                name: "roll_deg",
                schema: SchemaSpec {
                    ty: TypeSpec::One("number"),
                    description: Some(
                        "Bank about the view axis in degrees, as camera.roll_deg. Interpolated linearly, so 0 to 720 turns twice.",
                    ),
                    ..SchemaSpec::EMPTY
                },
            },
            FieldSpec {
                name: "screen_offset",
                schema: SchemaSpec {
                    ty: TypeSpec::One("array"),
                    title: Some("Target's screen position at this key (NDC)"),
                    description: Some(
                        "Where the target lands on screen at this key, [x, y] in half-frame units (NDC -1..1, +x right, +y up). Omitted: the previous key's value.",
                    ),
                    items: Some(&SchemaSpec {
                        ty: TypeSpec::One("number"),
                        minimum: Some(-1.0),
                        maximum: Some(1.0),
                        ..SchemaSpec::EMPTY
                    }),
                    min_items: Some(2),
                    max_items: Some(2),
                    ..SchemaSpec::EMPTY
                },
            },
            FieldSpec {
                name: "shot_size",
                schema: SchemaSpec {
                    description: Some(
                        "Framing preset: resets target, distance, fov and angles to fit the subject. The key's other fields apply after it.",
                    ),
                    ref_name: Some("shot_size"),
                    ..SchemaSpec::EMPTY
                },
            },
            FieldSpec {
                name: "shoulder_side",
                schema: SchemaSpec {
                    description: Some(
                        "Subject shoulder that over_shoulder framing sits behind. Holds for later keys.",
                    ),
                    enum_vals: Some(&[ConstVal::Str("left"), ConstVal::Str("right")]),
                    ..SchemaSpec::EMPTY
                },
            },
            FieldSpec {
                name: "target",
                schema: SchemaSpec {
                    description: Some(
                        "World point, metres. Or a bind {actor, bone, offset, space, at}: see $defs/bind.",
                    ),
                    one_of: &[
                        SchemaSpec {
                            ty: TypeSpec::One("array"),
                            items: Some(&SchemaSpec {
                                ty: TypeSpec::One("number"),
                                ..SchemaSpec::EMPTY
                            }),
                            min_items: Some(3),
                            max_items: Some(3),
                            ..SchemaSpec::EMPTY
                        },
                        SchemaSpec {
                            ref_name: Some("bind"),
                            ..SchemaSpec::EMPTY
                        },
                    ],
                    x_pos: true,
                    ..SchemaSpec::EMPTY
                },
            },
            FieldSpec {
                name: "up",
                schema: SchemaSpec {
                    ty: TypeSpec::One("array"),
                    description: Some(
                        "World-space up hint, as camera.up. Interpolated by rotation between keys.",
                    ),
                    items: Some(&SchemaSpec {
                        ty: TypeSpec::One("number"),
                        ..SchemaSpec::EMPTY
                    }),
                    min_items: Some(3),
                    max_items: Some(3),
                    ..SchemaSpec::EMPTY
                },
            },
            FieldSpec {
                name: "yaw_deg",
                schema: SchemaSpec {
                    ty: TypeSpec::One("number"),
                    description: Some(
                        "Eye yaw around the target, deg; 0 = +Z side, 90 = +X side. Omitted keeps the previous angle; pos overrides it.",
                    ),
                    ..SchemaSpec::EMPTY
                },
            },
        ],
        additional_properties: AddlProps::Closed,
        x_span: &["frame"],
        ..SchemaSpec::EMPTY
    }),
    min_items: Some(1),
    ..SchemaSpec::EMPTY
};

pub const FACET_CAMERA_ORBIT_ARC: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    properties: &[
        FieldSpec {
            name: "curve",
            schema: SchemaSpec {
                description: Some(
                    "Easing of the swing from start_frame to end_frame. Default linear.",
                ),
                ref_name: Some("curve"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "distance",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Eye-to-target radius in metres held during the arc, default the current distance.",
                ),
                exclusive_minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "end_frame",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "World frame the swing ends; after it the end angles hold. Default start_frame.",
                ),
                minimum: Some(0.0),
                x_time: Some("f:world"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "pitch_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Elevation, deg, held for the arc when start/end pitch are omitted.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "pitch_end_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Elevation at end_frame, deg. Default pitch_deg, else pitch_start_deg.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "pitch_start_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Elevation at start_frame, deg; positive = above target. Default pitch_deg, else current.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "start_frame",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "World frame the swing starts; before it the start angles hold. Default 0.",
                ),
                minimum: Some(0.0),
                x_time: Some("f:world"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "yaw_end_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Orbit yaw at end_frame, deg. Default: yaw_start_deg."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "yaw_start_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Orbit yaw at start_frame, deg (0 = eye on +Z). Default: current camera yaw.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const FACET_CAMERA_RIG: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    explicit_empty_required: true,
    properties: &[
        FieldSpec {
            name: "attach_bone",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "first_person: bone the eye rides on. Default: eye, head or neck bone.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "cull_self_head",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "first_person: hide head, hair and helmet meshes that would block the eye. Default true in first_person.",
                ),
                default: Some(ConstVal::Bool(true)),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "distance",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Orbit radius target to eye, m"),
                description: Some(
                    "Orbit radius from target to eye in metres (with yaw_deg and pitch_deg), > 0; ignored when pos is set.",
                ),
                exclusive_minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "dolly_zoom",
            schema: SchemaSpec {
                description: Some(
                    "Vertigo move: fov changes while distance keeps the subject size.",
                ),
                ref_name: Some("camera_dolly_zoom"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "forward_axis",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "first_person: bone-local view direction. Default: the model's rest facing.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("number"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(3),
                max_items: Some(3),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "fov_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Vertical field of view, deg"),
                description: Some(
                    "Vertical field of view in degrees (frame top to bottom; horizontal = 2*atan(tan(v/2) * width/height)), 1..179; overrides the top-level fov_deg. Not used by projection ortho (ortho_scale sets the view).",
                ),
                minimum: Some(1.0),
                exclusive_maximum: Some(179.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "handheld_drift",
            schema: SchemaSpec {
                description: Some(
                    "Slow Perlin wobble of eye position and roll; true = default amounts.",
                ),
                ref_name: Some("camera_handheld_drift"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "hide_meshes",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Mesh, node or material name substrings to hide from the camera.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("string"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "local_offset",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                title: Some("First-person eye offset in bone-local frame"),
                description: Some(
                    "first_person: eye offset from the attach bone origin in that bone's local frame (scales with the bone and actor).",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("number"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(3),
                max_items: Some(3),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "mode",
            schema: SchemaSpec {
                description: Some(
                    "first_person = eye rides a head bone; third_person = orbit camera.",
                ),
                enum_vals: Some(&[ConstVal::Str("third_person"), ConstVal::Str("first_person")]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "near_clip",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Near clip distance, m"),
                description: Some(
                    "Near clip distance in meters (default 0.001, first_person 0.04); geometry closer to the eye is not drawn. Also used by follow_actor chase cameras. No upper limit: the far plane is unbounded and the near plane only culls, so large values (100 m or more at planetary scale) are fine and also keep depth precision on GPUs without reversed-Z. A value beyond the subject hides it.",
                ),
                minimum: Some(0.001),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "orbit_arc",
            schema: SchemaSpec {
                description: Some(
                    "Animated orbit: swings yaw/pitch around the target between two frames.",
                ),
                ref_name: Some("camera_orbit_arc"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "ortho_scale",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Ortho frame height in world metres"),
                description: Some(
                    "projection ortho only: world height in metres the frame shows (width follows the aspect).",
                ),
                exclusive_minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "pitch_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Orbit elevation, deg; positive puts the eye above the target."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "pos",
            schema: SchemaSpec {
                title: Some("Fixed eye position, world m (or bind)"),
                description: Some(
                    "Eye position, world metres; overrides the yaw/pitch/distance orbit (under follow_actor it then moves with the actor). Or a bind {actor, bone, offset, space, at}: see $defs/bind.",
                ),
                one_of: &[
                    SchemaSpec {
                        ty: TypeSpec::One("array"),
                        items: Some(&SchemaSpec {
                            ty: TypeSpec::One("number"),
                            ..SchemaSpec::EMPTY
                        }),
                        min_items: Some(3),
                        max_items: Some(3),
                        ..SchemaSpec::EMPTY
                    },
                    SchemaSpec {
                        ref_name: Some("bind"),
                        ..SchemaSpec::EMPTY
                    },
                ],
                x_pos: true,
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "projection",
            schema: SchemaSpec {
                description: Some(
                    "perspective = foreshortened; ortho = parallel view sized by ortho_scale.",
                ),
                enum_vals: Some(&[ConstVal::Str("perspective"), ConstVal::Str("ortho")]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "roll_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Bank about the view axis in degrees, applied after up. Positive tilts the camera's up toward its right, so the scene turns counter-clockwise in the image. Default 0.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "screen_offset",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                title: Some("Target's screen position, NDC -1..1"),
                description: Some(
                    "Where the target lands on screen, [x, y] in half-frame units (NDC -1..1, +x right, +y up), default [0, 0].",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("number"),
                    minimum: Some(-1.0),
                    maximum: Some(1.0),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(2),
                max_items: Some(2),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "shot_size",
            schema: SchemaSpec {
                description: Some(
                    "Framing preset: sets target, distance, fov and yaw from the subject's size. first_person switches to the eye-bone camera.",
                ),
                ref_name: Some("shot_size"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "shoulder_actor",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some(
                    "Actor whose shoulder over_shoulder looks past. Default: the other actor.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "shoulder_side",
            schema: SchemaSpec {
                description: Some("Side of the shoulder the over_shoulder eye sits on."),
                enum_vals: Some(&[ConstVal::Str("left"), ConstVal::Str("right")]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "show_fp_camera",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "Draw a frustum gizmo of the first-person eye in a third-person view.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "subject_actor",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some("Actor index that shot_size frames. Default 0."),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "target",
            schema: SchemaSpec {
                description: Some(
                    "World point, metres. Or a bind {actor, bone, offset, space, at}: see $defs/bind.",
                ),
                one_of: &[
                    SchemaSpec {
                        ty: TypeSpec::One("array"),
                        items: Some(&SchemaSpec {
                            ty: TypeSpec::One("number"),
                            ..SchemaSpec::EMPTY
                        }),
                        min_items: Some(3),
                        max_items: Some(3),
                        ..SchemaSpec::EMPTY
                    },
                    SchemaSpec {
                        ref_name: Some("bind"),
                        ..SchemaSpec::EMPTY
                    },
                ],
                x_pos: true,
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "up",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "World-space up hint; only its direction matters. The view up is this vector made perpendicular to the view direction. Default [0,1,0].",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("number"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(3),
                max_items: Some(3),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "yaw_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Orbit angle about world Y, deg: 0 puts the eye on +Z of target, 90 on +X.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const FACET_DRAPE: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "Makes this actor a loose sheet: it falls, lies on the other actors, folds, and moves when they move (a sleeper turning over or breathing under a blanket, a towel, a tablecloth). CPU, no extra runtime. Model: an open mesh with an even grid of about 2-3 cm (make-model patch), laid flat above everything it should cover; it drops during settle_s, before frame 0. {} uses the defaults. The solve starts at time 0 whatever start_frame is. actors[].wind (m/s) and Pro wind blow on it from time 0. Read result.drape and warnings.",
    ),
    properties: &[
        FieldSpec {
            name: "collide",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Actors it rests on, by label or index. Default: all others except other drapes. The ground (floor_y, else the lowest point of the scene) always holds it.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::Many(&["string", "integer"]),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "friction",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Grip on what it touches: 0 slides off, higher is dragged along more.",
                ),
                default: Some(ConstVal::Num(0.6)),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "settle_s",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Longest fall onto the first pose before the shot starts (s). Ends early once still.",
                ),
                default: Some(ConstVal::Num(3.0)),
                minimum: Some(0.0),
                maximum: Some(20.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "stiffness",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Resistance to folding. 0 thin silk, 0.3 blanket, 1 thick quilt with few broad folds.",
                ),
                default: Some(ConstVal::Num(0.3)),
                minimum: Some(0.0),
                maximum: Some(1.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "thickness_m",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Distance kept from every surface (m). Small parts under a coarse grid need more.",
                ),
                default: Some(ConstVal::Num(0.012)),
                minimum: Some(0.002),
                maximum: Some(0.2),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const FACET_CLOTH_SWAY: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "NeDO cloth on one glTF material. Requires the NeDO runtime and a CUDA GPU. Skin weights guide the attachment of each panel. Unweighted panels attach at the upper edge. Explicit bone names must exist. Omit cloth_sway to skip the solver.",
    ),
    required: &["material"],
    properties: &[
        FieldSpec {
            name: "BeltAboveHips",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Height of the skirt belt above the hips (m)."),
                default: Some(ConstVal::Num(0.025)),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "SkirtDrag",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Skirt drag from animated vertex velocity (1/s). Only valid with WindMode gain.",
                ),
                default: Some(ConstVal::Num(0.04)),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "SkirtWindDrag",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Skirt wind drag coefficient (1/s)."),
                default: Some(ConstVal::Num(0.09)),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "SleeveWindDrag",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Sleeve wind drag coefficient (1/s)."),
                default: Some(ConstVal::Num(0.04)),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "WindMode",
            schema: SchemaSpec {
                description: Some(
                    "Wind and animated vertex velocity v are in m/s. In gain mode, skirt acceleration is wind × SkirtWindDrag − v × SkirtDrag. Sleeves use wind × SleeveWindDrag. In relative_air mode each uses (wind − v) × its wind drag coefficient. Omit SkirtDrag in relative_air mode.",
                ),
                default: Some(ConstVal::Str("gain")),
                enum_vals: Some(&[ConstVal::Str("gain"), ConstVal::Str("relative_air")]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "forearm_l",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("Left sleeve forearm. Uses 'forearm.L' when present."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "forearm_r",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("Right sleeve forearm. Uses 'forearm.R' when present."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "gravity",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Downward acceleration (m/s²) for NeDO cloth."),
                default: Some(ConstVal::Num(9.81)),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "hand_l",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("Left sleeve hand. Uses 'hand.L' when present."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "hand_r",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("Right sleeve hand. Uses 'hand.R' when present."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "hips",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("Bone defining the skirt belt. Uses 'hips' when present."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "material",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Named glTF material with cloth triangles. Other materials on this model supply body triangles for contact.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    not: Some(&SchemaSpec {
        required: &["WindMode", "SkirtDrag"],
        properties: &[FieldSpec {
            name: "WindMode",
            schema: SchemaSpec {
                const_val: Some(ConstVal::Str("relative_air")),
                ..SchemaSpec::EMPTY
            },
        }],
        ..SchemaSpec::EMPTY
    }),
    ..SchemaSpec::EMPTY
};

pub const FACET_COLOR_LINEAR: SchemaSpec = SchemaSpec {
    description: Some(
        "Linear [r, g, b] >=0 (1 = white; not 0..255), or a color_tagged form; the field's own range applies.",
    ),
    one_of: &[
        SchemaSpec {
            ref_name: Some("film_linear_rgb"),
            ..SchemaSpec::EMPTY
        },
        SchemaSpec {
            ref_name: Some("color_tagged"),
            ..SchemaSpec::EMPTY
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_COLOR_TAGGED: SchemaSpec = SchemaSpec {
    description: Some(
        "A colour written in a named space, accepted wherever a field refs color_srgb255 or color_linear (or lists this as a oneOf option): \"#rrggbb\" (sRGB), {\"srgb\": [r, g, b]} (sRGB 0..255) or {\"linear\": [r, g, b]} (linear, 1 = white). Converted to the field's own space with the sRGB transfer function (exact for sRGB fields given \"#rrggbb\" or srgb), then checked against that field's range; no 0..1/0..255 guess warning.",
    ),
    one_of: &[
        SchemaSpec {
            ty: TypeSpec::One("string"),
            description: Some("\"#rrggbb\": \"#\" then 6 hex digits, sRGB."),
            ..SchemaSpec::EMPTY
        },
        SchemaSpec {
            ty: TypeSpec::One("object"),
            required: &["srgb"],
            properties: &[FieldSpec {
                name: "srgb",
                schema: SchemaSpec {
                    ref_name: Some("film_color"),
                    ..SchemaSpec::EMPTY
                },
            }],
            additional_properties: AddlProps::Closed,
            ..SchemaSpec::EMPTY
        },
        SchemaSpec {
            ty: TypeSpec::One("object"),
            required: &["linear"],
            properties: &[FieldSpec {
                name: "linear",
                schema: SchemaSpec {
                    description: Some("Linear >=0, 1 = white."),
                    ref_name: Some("film_linear_rgb"),
                    ..SchemaSpec::EMPTY
                },
            }],
            additional_properties: AddlProps::Closed,
            ..SchemaSpec::EMPTY
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_CONTACT_MASK: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("array"),
    description: Some(
        "One contact entry: per-frame booleans (length must equal the clip frame count, else ignored) or inclusive [first,last] frame spans; empty means no contact.",
    ),
    items: Some(&SchemaSpec {
        one_of: &[
            SchemaSpec {
                ty: TypeSpec::One("boolean"),
                ..SchemaSpec::EMPTY
            },
            SchemaSpec {
                ty: TypeSpec::One("array"),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("integer"),
                    minimum: Some(0.0),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(2),
                max_items: Some(2),
                ..SchemaSpec::EMPTY
            },
        ],
        ..SchemaSpec::EMPTY
    }),
    ..SchemaSpec::EMPTY
};

pub const FACET_CONTACTS_DOC: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "Contact document, as written by contact-detect; read inline or from a contacts.json path.",
    ),
    properties: &[
        FieldSpec {
            name: "contact_spans",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some("Map of foot bone or side name to a contact entry."),
                additional_properties: AddlProps::Schema(&SchemaSpec {
                    ref_name: Some("contact_mask"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "contacts",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some("Map of foot bone or side name to a contact entry."),
                additional_properties: AddlProps::Schema(&SchemaSpec {
                    ref_name: Some("contact_mask"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "joints",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                title: Some("Not read; contact_spans and contacts are"),
                description: Some(
                    "free-form: the tracked joints contact-detect writes next to its contacts; not read here.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_COST_REPORT: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "Work of each heavy feature, keyed by feature (render, atmosphere, god_rays, shell, fluid_2d, particles, physics, retopo, bake_maps, mesh_polish, mesh_simplify, or an extension's). A dry run returns the same shape beside status planned, counted from job fields alone without loading models: frames is null when only the clip length would tell, and work then counts one frame. A heavy entry also adds a line to warnings: measured sim_s >= 10, or unmeasured work >= 10x the same feature at schema defaults over 300 frames.",
    ),
    additional_properties: AddlProps::Schema(&SchemaSpec {
        ty: TypeSpec::One("object"),
        required: &["work", "unit", "halve"],
        properties: &[
            FieldSpec {
                name: "halve",
                schema: SchemaSpec {
                    ty: TypeSpec::One("object"),
                    description: Some(
                        "Job field -> work ratio when only that field is halved (0.25 = a quarter of the work).",
                    ),
                    additional_properties: AddlProps::Schema(&SchemaSpec {
                        ty: TypeSpec::One("number"),
                        ..SchemaSpec::EMPTY
                    }),
                    ..SchemaSpec::EMPTY
                },
            },
            FieldSpec {
                name: "sim_s",
                schema: SchemaSpec {
                    ty: TypeSpec::One("number"),
                    description: Some(
                        "Measured seconds; runs only. Render, god_rays and shell are not timed; atmosphere only on the CPU renderer, summed over frames rendered in parallel.",
                    ),
                    ..SchemaSpec::EMPTY
                },
            },
            FieldSpec {
                name: "unit",
                schema: SchemaSpec {
                    ty: TypeSpec::One("string"),
                    description: Some(
                        "What one unit of work is: pixel_frames, pixel_samples, triangle_frames, cell_updates, particle_frames, link_steps, faces, ray_casts, voxels, triangle_draws.",
                    ),
                    ..SchemaSpec::EMPTY
                },
            },
            FieldSpec {
                name: "work",
                schema: SchemaSpec {
                    ty: TypeSpec::One("number"),
                    description: Some(
                        "Amount of work, in unit; the feature's run time follows it.",
                    ),
                    ..SchemaSpec::EMPTY
                },
            },
        ],
        additional_properties: AddlProps::Schema(&SchemaSpec {
            ty: TypeSpec::Many(&["number", "boolean", "null"]),
            ..SchemaSpec::EMPTY
        }),
        ..SchemaSpec::EMPTY
    }),
    ..SchemaSpec::EMPTY
};

pub const FACET_CURVE: SchemaSpec = SchemaSpec {
    one_of: &[
        SchemaSpec {
            enum_vals: Some(&[
                ConstVal::Str("linear"),
                ConstVal::Str("hold"),
                ConstVal::Str("ease_in"),
                ConstVal::Str("ease_out"),
                ConstVal::Str("ease_in_out"),
                ConstVal::Str("step"),
            ]),
            ..SchemaSpec::EMPTY
        },
        SchemaSpec {
            ty: TypeSpec::One("array"),
            items: Some(&SchemaSpec {
                ty: TypeSpec::One("number"),
                ..SchemaSpec::EMPTY
            }),
            min_items: Some(4),
            max_items: Some(4),
            ..SchemaSpec::EMPTY
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_DENSITY_OVERRIDES: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "Bone name or #index -> density multiplier of the 1000 kg/m^3 base, in place of the preset rule. A bone without a mass segment is listed in adjusted (no_mass_segment).",
    ),
    additional_properties: AddlProps::Schema(&SchemaSpec {
        ty: TypeSpec::One("number"),
        exclusive_minimum: Some(0.0),
        ..SchemaSpec::EMPTY
    }),
    ..SchemaSpec::EMPTY
};

pub const FACET_FILM_COLOR: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("array"),
    description: Some("sRGB 0..255 (display value; not 0..1)."),
    items: Some(&SchemaSpec {
        ty: TypeSpec::One("number"),
        minimum: Some(0.0),
        maximum: Some(255.0),
        ..SchemaSpec::EMPTY
    }),
    min_items: Some(3),
    max_items: Some(3),
    ..SchemaSpec::EMPTY
};

pub const FACET_FILM_LINEAR_RGB: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("array"),
    items: Some(&SchemaSpec {
        ty: TypeSpec::One("number"),
        minimum: Some(0.0),
        ..SchemaSpec::EMPTY
    }),
    min_items: Some(3),
    max_items: Some(3),
    ..SchemaSpec::EMPTY
};

pub const FACET_FLIGHT_6DOF: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "In-memory f64 6-DOF flight/orbit solve (RK4, variable-mass burn, point-mass + uniform gravity, quadratic drag, quaternion attitude with RCS PD control, 2-stage target shooting). Drives the actor's world transform like motion_6dof: world = translate(actor offset) * solve(t) * scale(actor scale). The actor rot_deg is the initial attitude (same as rot_deg here; give it once), so thrust, launch_dir and every position and direction below stay world axes; the actor offset only translates the whole solve. Replaces external integrator scripts and keyframe JSON. Result: flight_solve_ms and one flight_6dof_report row per actor (shoot_converged, target_reached, target_miss_m, target_tolerance_m, shoot_iterations, coarse_miss_m, bodies[] with min_altitude_m and impact_t_s), also in a --dry-run preview. A missed target and a track that goes below a body's surface (nothing stops it there) each add a line to the result warnings (dry run: preview.warnings); entering the body the target lies on (periapsis_altitude_m <= 0, or a position on its surface) is the aim and does not warn.",
    ),
    required: &["duration_s", "dry_mass_kg"],
    properties: &[
        FieldSpec {
            name: "air_density",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Constant air density (kg/m^3) scaling drag_k; 0 = no drag."),
                default: Some(ConstVal::Num(0.0)),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "angular_damping",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Extra body-rate damping torque, N*m per rad/s. Only with rcs_torque_nm > 0; counts inside that torque cap.",
                ),
                default: Some(ConstVal::Num(0.0)),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "bodies",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Point-mass attractors, each pulling mu / r^2. Indexed by target.body and the result bodies[] pass rows.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    required: &["mu"],
                    properties: &[
                        FieldSpec {
                            name: "mu",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some("G*M in m^3/s^2."),
                                exclusive_minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "position",
                            schema: SchemaSpec {
                                description: Some("World position (m); the actor offset is added."),
                                ref_name: Some("shot_vector"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "radius_m",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                title: Some("Surface radius (m) for altitude and impact"),
                                description: Some(
                                    "Surface radius (m), the zero of periapsis_altitude_m and min_altitude_m; a track below it is reported as an impact (warning). 0 = a point mass. Gravity is mu / r^2 at every distance; radius_m does not enter it. motion_6dof.gravity_bodies[] name it radius (default 10 m, gravity distance floored at radius/2) and the position pos.",
                                ),
                                default: Some(ConstVal::Num(0.0)),
                                minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                    ],
                    additional_properties: AddlProps::Closed,
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "burns",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Throttle windows; omitted with thrust_n > 0 = one burn over the whole duration.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    required: &["start_s", "end_s"],
                    properties: &[
                        FieldSpec {
                            name: "end_s",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some(
                                    "Seconds after t0 this burn window closes; must be > start_s.",
                                ),
                                minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "start_s",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some("Seconds after t0 this burn window opens."),
                                minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "throttle",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some(
                                    "Fraction of thrust_n during this window. Overlapping windows add, capped at full thrust; the excess is reported as burn_excess_throttle_s.",
                                ),
                                default: Some(ConstVal::Num(1.0)),
                                minimum: Some(0.0),
                                maximum: Some(1.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                    ],
                    additional_properties: AddlProps::Closed,
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "drag_k",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Quadratic drag factor (m^2); 0 = no drag. Accel = -drag_k * air_density * |v| v / mass.",
                ),
                default: Some(ConstVal::Num(0.0)),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "dry_mass_kg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Empty vehicle mass (kg), without propellant. Start mass = dry_mass_kg + fuel_mass_kg; thrust stops when mass reaches it.",
                ),
                exclusive_minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "dt_s",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "RK4 step (s) of the 6-DOF pass; the last step is shortened to end at duration_s. The coarse target shot steps max(dt_s, duration_s / 2000). motion_6dof has no step field: it steps a fixed 1/120 s.",
                ),
                default: Some(ConstVal::Num(0.01)),
                exclusive_minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "duration_s",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Solve length (s). Every step is kept: duration_s/dt_s steps x 152 B must fit the working-memory budget (--mem-mb), the same rule as motion_6dof.",
                ),
                exclusive_minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "forward_axis",
            schema: SchemaSpec {
                description: Some(
                    "Body nose and thrust axis. Default +y (motion_6dof defaults to -z).",
                ),
                default: Some(ConstVal::Str("+y")),
                enum_vals: Some(&[
                    ConstVal::Str("-z"),
                    ConstVal::Str("+z"),
                    ConstVal::Str("z"),
                    ConstVal::Str("+x"),
                    ConstVal::Str("x"),
                    ConstVal::Str("-x"),
                    ConstVal::Str("+y"),
                    ConstVal::Str("y"),
                    ConstVal::Str("-y"),
                ]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "fuel_mass_kg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Propellant (kg); thrust stops when it runs out"),
                description: Some(
                    "Propellant (kg) burnt at thrust_n/(isp_s*9.80665) kg/s; thrust_n > 0 needs it > 0.",
                ),
                default: Some(ConstVal::Num(0.0)),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "gravity",
            schema: SchemaSpec {
                description: Some(
                    "Uniform world gravity (m/s^2); default [0,0,0]. motion_6dof defaults to [0,-9.80665,0] for runway_takeoff and glideslope_landing, [0,-3.5,0] for reentry without gravity_bodies, [0,0,0] otherwise.",
                ),
                ref_name: Some("shot_vector"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "inertia",
            schema: SchemaSpec {
                description: Some("Principal moments of inertia (kg*m^2) about the body axes."),
                ref_name: Some("shot_vector"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "isp_s",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Specific impulse (s); higher = slower fuel burn. Fuel flow = thrust * throttle / (isp_s * 9.80665) kg/s.",
                ),
                default: Some(ConstVal::Num(300.0)),
                exclusive_minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "kd",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "PD rate damping per unit inertia (1/s); higher = less overshoot. Only with rcs_torque_nm > 0.",
                ),
                default: Some(ConstVal::Num(3.0)),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "kp",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "PD stiffness per unit inertia (1/s^2); higher = faster aim. Only with rcs_torque_nm > 0.",
                ),
                default: Some(ConstVal::Num(4.0)),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "launch_dir",
            schema: SchemaSpec {
                title: Some("World nose/thrust aim at t=0, held all flight"),
                description: Some(
                    "World direction the nose (forward_axis) points at t=0 and the initial thrust axis; target shooting pitches it, and the attitude PD holds that aim for the whole flight (flight_6dof has no attitude_mode; motion_6dof has prograde, retrograde, radial, normal and hold). Default: rot_deg applied to forward_axis ([0,1,0] with defaults).",
                ),
                ref_name: Some("shot_vector"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "max_shoot_iters",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                title: Some("Max coarse-shot solves before the 6-DOF pass"),
                description: Some(
                    "Most coarse-shot evaluations (each one point-mass solve over duration_s); the shot also stops once its miss is under the stop tolerance, when its 17-point scan finds no sign change, or when its bracket is narrower than 1e-12.",
                ),
                default: Some(ConstVal::Num(64.0)),
                minimum: Some(1.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "position",
            schema: SchemaSpec {
                description: Some("Start position (m), world axes; the actor offset is added."),
                ref_name: Some("shot_vector"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "rcs_torque_nm",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Attitude torque cap per axis; 0 = instant aim"),
                description: Some(
                    "Per-body-axis torque limit (N*m) of the attitude PD; 0 = ideal attitude (snaps to the command).",
                ),
                default: Some(ConstVal::Num(0.0)),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "rot_deg",
            schema: SchemaSpec {
                title: Some("Initial attitude (Euler deg, Z*Y*X); fixes roll"),
                description: Some(
                    "Initial attitude, Euler degrees applied Z*Y*X like actor rot_deg (the actor rot_deg fills this). launch_dir, if given, then turns the nose onto it keeping this roll.",
                ),
                ref_name: Some("shot_vector"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "t0",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Actor time (s) the flight solve starts at"),
                description: Some(
                    "Actor time (s) the solve starts at, like beats[].t0; before it the actor holds the initial state, and burns times count from it. Same field as motion_6dof.t0.",
                ),
                default: Some(ConstVal::Num(0.0)),
                minimum: Some(0.0),
                x_time: Some("s:actor"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "target",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                title: Some("Point or periapsis goal; fits pitch and throttle"),
                description: Some(
                    "{position:[x,y,z]} or {periapsis_altitude_m, body}; solved by coarse 3-DOF damped secant/bisection shooting (<= max_shoot_iters) before the full 6-DOF pass. The solved 6-DOF track is then judged, not the coarse shot: its miss (closest approach to the position, or |osculating periapsis altitude at the end - periapsis_altitude_m|) is target_miss_m, and shoot_converged = target_miss_m <= target_tolerance_m = tolerance_m when given, else 1% of the length the target sets (start-to-position distance, or |periapsis_altitude_m|), the accuracy the shooter is tested to, never below its stop tolerance (1e-4 x distance or 1e-6 x (|position| + body radius), + 1 mm).",
                ),
                properties: &[
                    FieldSpec {
                        name: "body",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("integer"),
                            description: Some(
                                "Index into bodies the periapsis target is measured around.",
                            ),
                            default: Some(ConstVal::Num(0.0)),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "periapsis_altitude_m",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Wanted end-of-solve periapsis above the body surface (m). Osculating, around bodies[body]; <= 0 aims into the body, so its impact gives no warning.",
                            ),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "position",
                        schema: SchemaSpec {
                            description: Some(
                                "World point (m) the trajectory must pass through; the actor offset is added.",
                            ),
                            ref_name: Some("shot_vector"),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "tolerance_m",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            title: Some("Allowed target miss (m); default: 1% rule"),
                            description: Some(
                                "How far the solved track may miss the target (m), used as given; default: the 1% rule above.",
                            ),
                            exclusive_minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                ],
                additional_properties: AddlProps::Closed,
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "thrust_n",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Full-throttle thrust (N) along the nose; needs fuel_mass_kg > 0.",
                ),
                default: Some(ConstVal::Num(0.0)),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "velocity",
            schema: SchemaSpec {
                description: Some("Start velocity (m/s), world."),
                ref_name: Some("shot_vector"),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const FACET_HITSTOPS: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("array"),
    items: Some(&SchemaSpec {
        ty: TypeSpec::One("object"),
        required: &["t", "duration_s"],
        properties: &[
            FieldSpec {
                name: "duration_s",
                schema: SchemaSpec {
                    ty: TypeSpec::One("number"),
                    description: Some(
                        "Seconds the animation holds still. It then resumes, delayed by this much.",
                    ),
                    exclusive_minimum: Some(0.0),
                    x_time: Some("len:s"),
                    ..SchemaSpec::EMPTY
                },
            },
            FieldSpec {
                name: "mark",
                schema: SchemaSpec {
                    ty: TypeSpec::One("string"),
                    title: Some("Mark name for this hitstop's start and :end"),
                    description: Some(
                        "Names this item for time fields: <mark> = its start, <mark>:end = its end (letters, digits, _ and -).",
                    ),
                    min_length: Some(1),
                    ..SchemaSpec::EMPTY
                },
            },
            FieldSpec {
                name: "t",
                schema: SchemaSpec {
                    ty: TypeSpec::One("number"),
                    description: Some("Output seconds at which actor animation freezes."),
                    minimum: Some(0.0),
                    x_time: Some("s:output"),
                    ..SchemaSpec::EMPTY
                },
            },
        ],
        additional_properties: AddlProps::Closed,
        x_span: &["t", "+duration_s"],
        ..SchemaSpec::EMPTY
    }),
    ..SchemaSpec::EMPTY
};

pub const FACET_IK_REPORT: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("array"),
    items: Some(&SchemaSpec {
        ty: TypeSpec::One("object"),
        properties: &[
            FieldSpec {
                name: "actor",
                schema: SchemaSpec {
                    ty: TypeSpec::One("string"),
                    ..SchemaSpec::EMPTY
                },
            },
            FieldSpec {
                name: "bones",
                schema: SchemaSpec {
                    ty: TypeSpec::One("array"),
                    items: Some(&SchemaSpec {
                        ty: TypeSpec::One("string"),
                        ..SchemaSpec::EMPTY
                    }),
                    ..SchemaSpec::EMPTY
                },
            },
            FieldSpec {
                name: "final_max_error_m",
                schema: SchemaSpec {
                    ty: TypeSpec::One("number"),
                    description: Some(
                        "clip-edit ik_targets: chain-end error on the pose after the weight blend (max_error_m there is the solver's, before it).",
                    ),
                    minimum: Some(0.0),
                    ..SchemaSpec::EMPTY
                },
            },
            FieldSpec {
                name: "final_mean_error_m",
                schema: SchemaSpec {
                    ty: TypeSpec::One("number"),
                    minimum: Some(0.0),
                    ..SchemaSpec::EMPTY
                },
            },
            FieldSpec {
                name: "frames",
                schema: SchemaSpec {
                    ty: TypeSpec::One("array"),
                    items: Some(&SchemaSpec {
                        ty: TypeSpec::One("integer"),
                        ..SchemaSpec::EMPTY
                    }),
                    ..SchemaSpec::EMPTY
                },
            },
            FieldSpec {
                name: "frames_checked",
                schema: SchemaSpec {
                    ty: TypeSpec::One("integer"),
                    minimum: Some(0.0),
                    ..SchemaSpec::EMPTY
                },
            },
            FieldSpec {
                name: "max_error_m",
                schema: SchemaSpec {
                    ty: TypeSpec::One("number"),
                    minimum: Some(0.0),
                    ..SchemaSpec::EMPTY
                },
            },
            FieldSpec {
                name: "mean_error_m",
                schema: SchemaSpec {
                    ty: TypeSpec::One("number"),
                    minimum: Some(0.0),
                    ..SchemaSpec::EMPTY
                },
            },
            FieldSpec {
                name: "target_reached",
                schema: SchemaSpec {
                    ty: TypeSpec::One("boolean"),
                    description: Some(
                        "No weighted frame had the goal out of reach (nothing clamped).",
                    ),
                    ..SchemaSpec::EMPTY
                },
            },
            FieldSpec {
                name: "unreachable_deficit_m",
                schema: SchemaSpec {
                    ty: TypeSpec::One("number"),
                    description: Some(
                        "Only for unreachable weighted goals. Maximum excess beyond full stretch or inside |upper - lower| in model units (metres on a metre rig, 1e-9 slack). Bones clamp without stretching. shot and retarget also warn. clip-edit reports here. Later look_at or ease blends can raise max_error_m on reachable goals.",
                    ),
                    minimum: Some(0.0),
                    ..SchemaSpec::EMPTY
                },
            },
            FieldSpec {
                name: "unreachable_frames",
                schema: SchemaSpec {
                    ty: TypeSpec::One("string"),
                    description: Some(
                        "Frames with an out-of-reach goal, as ranges (e.g. \"5-12,20\"). Present with unreachable_deficit_m.",
                    ),
                    ..SchemaSpec::EMPTY
                },
            },
        ],
        ..SchemaSpec::EMPTY
    }),
    ..SchemaSpec::EMPTY
};

pub const FACET_IK_TARGET: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "World/clip-space two-bone IK: bones [upper, lower, end] reach target_pos, or target_actor (shot only) + target_bone (+ bone-local target_offset). Frames are timeline frames; ease_in_f/ease_out_f fade the weight. One entry holds the end bone's origin at its target on every frame from_frame..to_frame (a foot plant is one entry); clip-edit applies ik_targets after keyposes, retime, smooth_spans and mirror.",
    ),
    required: &["bones"],
    properties: &[
        FieldSpec {
            name: "bones",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Chain [upper, lower, end]; the end bone's origin goes to the target.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("string"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(3),
                max_items: Some(3),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "ease_in_f",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some("Frames the weight ramps in after from_frame (smoothstep)."),
                minimum: Some(0.0),
                x_time: Some("len:f"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "ease_out_f",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some("Frames the weight ramps out before to_frame (smoothstep)."),
                minimum: Some(0.0),
                x_time: Some("len:f"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "from_frame",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some("First frame the goal applies; default 0."),
                minimum: Some(0.0),
                x_time: Some("f:actor"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "pole",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Direction the middle joint bends toward, model space (world in shot). Omitted keeps the current bend.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("number"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(3),
                max_items: Some(3),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "target_actor",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Shot only: actor label whose bone is the target; clip-edit rejects it.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "target_bone",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Bone whose origin (+target_offset) is the target each frame. In shot, of target_actor or this actor.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "target_offset",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Added to target_pos; with target_bone, a point in that bone's local frame. In shot, a target_actor without target_bone takes it actor-local; the actor placement then applies.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("number"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(3),
                max_items: Some(3),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "target_pos",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Target point: model space in clip-edit, world in shot actors[].ik_targets.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("number"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(3),
                max_items: Some(3),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "to_frame",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some("Last frame the goal applies; default the end."),
                minimum: Some(0.0),
                x_time: Some("f:actor"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "weight",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Peak blend of the IK result; default 1."),
                minimum: Some(0.0),
                maximum: Some(1.0),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const FACET_LOCOMOTION: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "Planted locomotion as the base pose. Positions are model space on the ground plane [x, z] (Y up, model units); yaw is degrees about +Y (right-hand, 0 = +Z); body vectors are [right, forward]; times are seconds; g = 9.81 / config.meters_per_unit (shot: 9.81). Order: body plan from the rig topology, gait by Froude number Fr = v^2/(g h) (h = mean hip height), COM from the planted contacts (cart-table ZMP, solved over the whole plan), contacts planted by two-bone IK, tail springs, then measurements (result locomotion / locomotion_report), taken before any later clip-edit stage. Frames: ceil(total_s fps)+1; a larger clip-edit frames holds the last pose.",
    ),
    required: &["moves"],
    properties: &[
        FieldSpec {
            name: "body",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                title: Some("Body setup; plan and limbs from rig_roles"),
                description: Some(
                    "Plan, forward axis and limb chains come from the actor's rig_roles (plan, front, leg.L, hind_leg.L, front_leg.L, ...).",
                ),
                properties: &[FieldSpec {
                    name: "mass_preset",
                    schema: SchemaSpec {
                        title: Some("Segment mass model preset"),
                        ref_name: Some("mass_preset"),
                        ..SchemaSpec::EMPTY
                    },
                }],
                additional_properties: AddlProps::Closed,
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "cycle_clips",
            schema: SchemaSpec {
                title: Some("Cycle clip per gait; false = procedural"),
                description: Some(
                    "Cycle clip per gait, posed at the planned gait phase (horizontal root motion and yaw removed). Default: per gait the first model clip whose name has the whole-word token walk; trot; run or jog; gallop or run. false = procedural for every gait. result derived.cycle_clips lists the clips used; moves.src names them.",
                ),
                one_of: &[
                    SchemaSpec {
                        const_val: Some(ConstVal::Bool(false)),
                        ..SchemaSpec::EMPTY
                    },
                    SchemaSpec {
                        ty: TypeSpec::One("object"),
                        properties: &[
                            FieldSpec {
                                name: "gallop",
                                schema: SchemaSpec {
                                    ty: TypeSpec::One("string"),
                                    description: Some(
                                        "Clip posed as the gallop cycle; absent = clip named gallop or run.",
                                    ),
                                    ..SchemaSpec::EMPTY
                                },
                            },
                            FieldSpec {
                                name: "run",
                                schema: SchemaSpec {
                                    ty: TypeSpec::One("string"),
                                    description: Some(
                                        "Clip posed as the run cycle; absent = first clip named run or jog.",
                                    ),
                                    ..SchemaSpec::EMPTY
                                },
                            },
                            FieldSpec {
                                name: "trot",
                                schema: SchemaSpec {
                                    ty: TypeSpec::One("string"),
                                    description: Some(
                                        "Clip posed as the trot cycle; absent = first clip named trot.",
                                    ),
                                    ..SchemaSpec::EMPTY
                                },
                            },
                            FieldSpec {
                                name: "walk",
                                schema: SchemaSpec {
                                    ty: TypeSpec::One("string"),
                                    description: Some(
                                        "Clip posed as the walk cycle; absent = first clip named walk.",
                                    ),
                                    ..SchemaSpec::EMPTY
                                },
                            },
                        ],
                        additional_properties: AddlProps::Closed,
                        ..SchemaSpec::EMPTY
                    },
                ],
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "follow_through",
            schema: SchemaSpec {
                title: Some("Spring chains baked after planting (tails)"),
                description: Some(
                    "Spring chains baked after the plant pass (physics spring_chains, 120 Hz, 0.5 s warm-up). auto: every tail chain (>= 2 bones off the hind girdle pointing backward); false: none. The shot actor's own spring_chains bones are skipped.",
                ),
                default: Some(ConstVal::Str("auto")),
                one_of: &[
                    SchemaSpec {
                        enum_vals: Some(&[ConstVal::Str("auto")]),
                        ..SchemaSpec::EMPTY
                    },
                    SchemaSpec {
                        const_val: Some(ConstVal::Bool(false)),
                        ..SchemaSpec::EMPTY
                    },
                    SchemaSpec {
                        ty: TypeSpec::One("array"),
                        items: Some(&SchemaSpec {
                            ty: TypeSpec::One("object"),
                            required: &["bones"],
                            properties: &[
                                FieldSpec {
                                    name: "bones",
                                    schema: SchemaSpec {
                                        ty: TypeSpec::One("array"),
                                        description: Some(
                                            "Chain root to tip (names or #index); one bone hinges at its parent.",
                                        ),
                                        items: Some(&SchemaSpec {
                                            ty: TypeSpec::One("string"),
                                            ..SchemaSpec::EMPTY
                                        }),
                                        min_items: Some(1),
                                        ..SchemaSpec::EMPTY
                                    },
                                },
                                FieldSpec {
                                    name: "hz",
                                    schema: SchemaSpec {
                                        ty: TypeSpec::One("number"),
                                        description: Some(
                                            "Spring frequency (Hz). Default tail_tone (1/2pi) sqrt(3g/(2l)), l = chain length.",
                                        ),
                                        exclusive_minimum: Some(0.0),
                                        ..SchemaSpec::EMPTY
                                    },
                                },
                                FieldSpec {
                                    name: "zeta",
                                    schema: SchemaSpec {
                                        ty: TypeSpec::One("number"),
                                        description: Some(
                                            "Damping ratio. Default tuning tail_zeta.",
                                        ),
                                        minimum: Some(0.0),
                                        ..SchemaSpec::EMPTY
                                    },
                                },
                            ],
                            additional_properties: AddlProps::Closed,
                            ..SchemaSpec::EMPTY
                        }),
                        ..SchemaSpec::EMPTY
                    },
                ],
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "fps",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("shot: locomotion solve rate (fps)"),
                description: Some(
                    "shot only: internal rate (frames per second) of the locomotion solve, resampled linearly by the shot.",
                ),
                default: Some(ConstVal::Num(60.0)),
                exclusive_minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "gaits",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "Per-gait speed, stride, cadence, duty and phase overrides. Absent values derive from hip height and Froude number.",
                ),
                properties: &[
                    FieldSpec {
                        name: "gallop",
                        schema: SchemaSpec {
                            title: Some("Gallop gait values; absent ones derived"),
                            ref_name: Some("locomotion_gait"),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "run",
                        schema: SchemaSpec {
                            title: Some("Run gait values; absent ones derived"),
                            ref_name: Some("locomotion_gait"),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "trot",
                        schema: SchemaSpec {
                            title: Some("Trot gait values; absent ones derived"),
                            ref_name: Some("locomotion_gait"),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "walk",
                        schema: SchemaSpec {
                            title: Some("Walk gait values; absent ones derived"),
                            ref_name: Some("locomotion_gait"),
                            ..SchemaSpec::EMPTY
                        },
                    },
                ],
                additional_properties: AddlProps::Closed,
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "idle",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                title: Some("Clip looped as the standing base pose"),
                description: Some(
                    "Clip looped as the base pose while standing, holding or turning in place (0.3 s crossfade at gait start and stop). Absent: the rest pose.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "limits",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "Motion limits; each absent one is derived (result derived.limits echoes them). friction mu bounds every horizontal acceleration by mu g.",
                ),
                properties: &[
                    FieldSpec {
                        name: "accel_mps2",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Speed-up limit (m/s^2). Default v_gait / T_stride, <= mu g and <= g d / h_com (d = COM ground point to support edge).",
                            ),
                            exclusive_minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "decel_mps2",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some("Slow-down limit (m/s^2), default as accel_mps2."),
                            exclusive_minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "friction",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some("Friction coefficient mu. Default 0.8."),
                            exclusive_minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "jerk_mps3",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Jerk limit of the speed profile (m/s^3). Default accel / (0.5 T_stride).",
                            ),
                            exclusive_minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "lat_accel_mps2",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Sideways (centripetal) limit (m/s^2). Default 0.5 g sqrt(Fr), <= mu g.",
                            ),
                            exclusive_minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "yaw_accel_dps2",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Yaw acceleration limit in degrees per second squared. Default yaw_rate sqrt(g/h).",
                            ),
                            exclusive_minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "yaw_rate_dps",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Yaw rate limit in degrees per second. Default in place 0.6 sqrt(g/h) rad/s; moving lat_accel / v.",
                            ),
                            exclusive_minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                ],
                additional_properties: AddlProps::Closed,
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "moves",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                title: Some("Ordered moves; travel moves blend without stops"),
                description: Some(
                    "Moves in order; consecutive travel moves blend without stopping, other moves start and end at rest.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    required: &["do"],
                    properties: &[
                        FieldSpec {
                            name: "blend_s",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some(
                                    "Seconds of inertial blend into and out of the action.",
                                ),
                                default: Some(ConstVal::Num(0.2)),
                                minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "by",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                description: Some(
                                    "Goal relative to the body at the move start, [right, forward] (model units).",
                                ),
                                items: Some(&SchemaSpec {
                                    ty: TypeSpec::One("number"),
                                    ..SchemaSpec::EMPTY
                                }),
                                min_items: Some(2),
                                max_items: Some(2),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "clip",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                title: Some("Action clip for act, lunge, pounce"),
                                description: Some(
                                    "act, lunge, pounce: model clip played as the action; its formframe_events hit_frame sets the hit.",
                                ),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "dist_m",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some(
                                    "Path length (m) of a straight move, or of an arc with turn_deg.",
                                ),
                                minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "do",
                            schema: SchemaSpec {
                                title: Some("Move kind: gait travel, turn, stop, hold, action"),
                                description: Some(
                                    "walk/trot/run/gallop travel in that gait (run on a quadruped = gallop; trot and gallop need a quadruped); move picks the gait by Froude number (tuning move_walk_fr, move_gallop_fr); turn turns in place (turn_deg or face); stop brings the body to rest and squares the stance (a plan whose last move travels walks off: the feet keep stepping, a swing in the air at the end heads for its next footfall, a steps row past the end); hold keeps standing s seconds; lunge and pounce are actions toward to or by; act plays clip or keyposes over the planted stance.",
                                ),
                                enum_vals: Some(&[
                                    ConstVal::Str("walk"),
                                    ConstVal::Str("trot"),
                                    ConstVal::Str("run"),
                                    ConstVal::Str("gallop"),
                                    ConstVal::Str("move"),
                                    ConstVal::Str("turn"),
                                    ConstVal::Str("stop"),
                                    ConstVal::Str("hold"),
                                    ConstVal::Str("lunge"),
                                    ConstVal::Str("pounce"),
                                    ConstVal::Str("act"),
                                ]),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "face",
                            schema: SchemaSpec {
                                title: Some("Facing during the move: path, keep, yaw, point"),
                                description: Some(
                                    "Facing during the move: path (travel default, forward along the path), keep (hold the current yaw; with to/by a sidestep or back-off), a yaw in degrees about +Y (0 = +Z), or a point [x, z] (model space) to face. Yaw ramps under limits yaw_rate_dps and yaw_accel_dps2.",
                                ),
                                one_of: &[
                                    SchemaSpec {
                                        enum_vals: Some(&[
                                            ConstVal::Str("path"),
                                            ConstVal::Str("keep"),
                                        ]),
                                        ..SchemaSpec::EMPTY
                                    },
                                    SchemaSpec {
                                        ty: TypeSpec::One("number"),
                                        ..SchemaSpec::EMPTY
                                    },
                                    SchemaSpec {
                                        ty: TypeSpec::One("array"),
                                        items: Some(&SchemaSpec {
                                            ty: TypeSpec::One("number"),
                                            ..SchemaSpec::EMPTY
                                        }),
                                        min_items: Some(2),
                                        max_items: Some(2),
                                        ..SchemaSpec::EMPTY
                                    },
                                ],
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "hit_s",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some(
                                    "Seconds from the move start to the hit (act); default the clip's hit_frame.",
                                ),
                                minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "keyposes",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                title: Some("Action keyposes for act, lunge, pounce"),
                                description: Some(
                                    "act, lunge, pounce: keys with the item shape of clip-edit keyposes, frames counted from the move start; between keys the pose blends by the earlier key's curve (linear by default, ease, smoothstep), as in clip-edit keyposes.",
                                ),
                                items: Some(&SchemaSpec {
                                    ty: TypeSpec::One("object"),
                                    description: Some(
                                        "Free-form here: the item shape of clip-edit keyposes, checked by the keypose parser before the solve.",
                                    ),
                                    ..SchemaSpec::EMPTY
                                }),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "s",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                title: Some("Move duration in seconds"),
                                description: Some(
                                    "Duration in seconds (hold, act, turn, or a travel move's time); executed as given, default limits it exceeds become limits rows.",
                                ),
                                exclusive_minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "settle_s",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some(
                                    "Seconds of settle after the action. Default settle_t sqrt(h/g); 0 when the action has clip or keyposes.",
                                ),
                                minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "speed_mps",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some(
                                    "Cruise speed (m/s). Default the gait's speed_mps. Not reached (peak < 0.98 x this) is listed in adjusted.",
                                ),
                                minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "to",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                description: Some(
                                    "Goal of the body-centre ground point, model space [x, z] (model units).",
                                ),
                                items: Some(&SchemaSpec {
                                    ty: TypeSpec::One("number"),
                                    ..SchemaSpec::EMPTY
                                }),
                                min_items: Some(2),
                                max_items: Some(2),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "turn_deg",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some(
                                    "do turn: yaw change in degrees (+ = counter-clockwise seen from +Y). Travel moves with dist_m: arc turn in degrees.",
                                ),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "via",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                title: Some("Waypoints [x, z] before to, model units"),
                                description: Some(
                                    "Points [x, z] (model space, model units) passed in order before to; corners become tangent arcs of radius v^2 / lat_accel.",
                                ),
                                items: Some(&SchemaSpec {
                                    ty: TypeSpec::One("array"),
                                    items: Some(&SchemaSpec {
                                        ty: TypeSpec::One("number"),
                                        ..SchemaSpec::EMPTY
                                    }),
                                    min_items: Some(2),
                                    max_items: Some(2),
                                    ..SchemaSpec::EMPTY
                                }),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "windup_s",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some(
                                    "lunge/pounce wind-up seconds. Default windup_t sqrt(h/g); 0 when the action has clip or keyposes.",
                                ),
                                minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                    ],
                    additional_properties: AddlProps::Closed,
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(1),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "report",
            schema: SchemaSpec {
                description: Some("compact: result keeps moves, limits, slide, reach only."),
                default: Some(ConstVal::Str("full")),
                enum_vals: Some(&[ConstVal::Str("full"), ConstVal::Str("compact")]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "start",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "Starting ground point [x, z] and facing (face_deg) of the plan. Absent: rest body centre and rig forward.",
                ),
                properties: &[
                    FieldSpec {
                        name: "at",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("array"),
                            description: Some(
                                "Rest body-centre ground point, model space [x, z] (model units).",
                            ),
                            items: Some(&SchemaSpec {
                                ty: TypeSpec::One("number"),
                                ..SchemaSpec::EMPTY
                            }),
                            min_items: Some(2),
                            max_items: Some(2),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "face_deg",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Starting yaw of the rig forward in degrees about +Y.",
                            ),
                            ..SchemaSpec::EMPTY
                        },
                    },
                ],
                additional_properties: AddlProps::Closed,
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "style",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "Motion style: bob, bank, lean, spine follow, head lead, arm swing. Each absent key uses its default.",
                ),
                properties: &[
                    FieldSpec {
                        name: "arm_swing_deg",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            title: Some("Biped arm swing (deg) at 1.3 m/s"),
                            description: Some(
                                "Biped arm swing amplitude in degrees at 1.3 m/s, scaled by min(v/1.3, 2), opposite the same-side leg.",
                            ),
                            default: Some(ConstVal::Num(15.0)),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "bank",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some("Bank multiplier of atan(a_lat / g) about forward."),
                            default: Some(ConstVal::Num(1.0)),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "bob",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some("Vertical bob multiplier (0 = none)."),
                            default: Some(ConstVal::Num(1.0)),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "counter_rotation_deg",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("array"),
                            title: Some("Biped pelvis/chest yaw swing (deg) at 1.3 m/s"),
                            description: Some(
                                "Biped [pelvis, chest] yaw amplitude in degrees at 1.3 m/s, scaled by min(v/1.3, 1.5).",
                            ),
                            default: Some(ConstVal::Arr(&[ConstVal::Num(5.0), ConstVal::Num(4.0)])),
                            items: Some(&SchemaSpec {
                                ty: TypeSpec::One("number"),
                                ..SchemaSpec::EMPTY
                            }),
                            min_items: Some(2),
                            max_items: Some(2),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "foot_roll",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("boolean"),
                            description: Some(
                                "Heel-to-toe roll of planted feet (tuning heel_strike_deg .. digi_roll_deg).",
                            ),
                            default: Some(ConstVal::Bool(true)),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "head_lead_s",
                        schema: SchemaSpec {
                            description: Some(
                                "Head yaws toward the path point this many seconds ahead; false = no head lead.",
                            ),
                            default: Some(ConstVal::Num(0.4)),
                            one_of: &[
                                SchemaSpec {
                                    ty: TypeSpec::One("number"),
                                    minimum: Some(0.0),
                                    ..SchemaSpec::EMPTY
                                },
                                SchemaSpec {
                                    const_val: Some(ConstVal::Bool(false)),
                                    ..SchemaSpec::EMPTY
                                },
                            ],
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "pitch_lean",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Pitch multiplier of atan(a_long / g); default 1 biped, 0.5 quadruped.",
                            ),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "spine_follow",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Fraction of the path heading the spine joints follow (0 = straight spine).",
                            ),
                            default: Some(ConstVal::Num(1.0)),
                            ..SchemaSpec::EMPTY
                        },
                    },
                ],
                additional_properties: AddlProps::Closed,
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "tuning",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "Every remaining constant of the solve (schema default = value used).",
                ),
                properties: &[
                    FieldSpec {
                        name: "absorb_frac",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Landing absorption: girdle drop as a fraction of hip height.",
                            ),
                            default: Some(ConstVal::Num(0.2)),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "bob_scale",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Walk vertical bob: multiplier of the inverted-pendulum hip rise.",
                            ),
                            default: Some(ConstVal::Num(0.6)),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "bob_smooth",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Walk bob smoothing window as a fraction of the stride period.",
                            ),
                            default: Some(ConstVal::Num(0.15)),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "com_iters",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("integer"),
                            title: Some("COM correction passes (shift root, re-plant)"),
                            description: Some(
                                "COM correction passes: shift the root horizontally by planned - posed COM, then re-plant.",
                            ),
                            default: Some(ConstVal::Num(2.0)),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "contact_band",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            title: Some("Planted-contact height band, hip fraction"),
                            description: Some(
                                "A stance contact counts as planted (support polygon, slide, flight) while its node is within this fraction of hip height above ground; also the contact point band of the body plan.",
                            ),
                            default: Some(ConstVal::Num(0.02)),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "digi_roll_deg",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some("Digitigrade roll: foot pitch at liftoff (degrees)."),
                            default: Some(ConstVal::Num(30.0)),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "digi_roll_u",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Digitigrade roll: stance fraction after which the foot rises.",
                            ),
                            default: Some(ConstVal::Num(0.7)),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "extend_cycles",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            title: Some("Gait cycles planned past the end for COM"),
                            description: Some(
                                "A plan that ends moving keeps its gait this many cycles past the end, unseen, so the COM solve sees the next steps (count of gait periods).",
                            ),
                            default: Some(ConstVal::Num(2.0)),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "flat_u",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Plantigrade roll: stance fraction at which the foot is flat.",
                            ),
                            default: Some(ConstVal::Num(0.12)),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "foot_pad",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            title: Some("Support polygon padding, hip-height fraction"),
                            description: Some(
                                "Support polygon padding, fraction of hip height (each planted contact a disc of this radius).",
                            ),
                            default: Some(ConstVal::Num(0.04)),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "head_max_deg",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("array"),
                            description: Some(
                                "Head stabilisation limits [yaw, pitch] in degrees, split over neck and head.",
                            ),
                            default: Some(ConstVal::Arr(&[
                                ConstVal::Num(60.0),
                                ConstVal::Num(30.0),
                            ])),
                            items: Some(&SchemaSpec {
                                ty: TypeSpec::One("number"),
                                ..SchemaSpec::EMPTY
                            }),
                            min_items: Some(2),
                            max_items: Some(2),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "heel_off_u",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Plantigrade roll: stance fraction at which the heel lifts.",
                            ),
                            default: Some(ConstVal::Num(0.6)),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "heel_strike_deg",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Plantigrade roll: foot pitch at touchdown, pivoting on the heel (degrees).",
                            ),
                            default: Some(ConstVal::Num(12.0)),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "hind_land_frac",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            title: Some("Pounce: hind touchdown delay, absorb fraction"),
                            description: Some(
                                "Pounce landing: the hind pair touches down this fraction of the landing absorb time after the front pair.",
                            ),
                            default: Some(ConstVal::Num(0.5)),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "load_ramp",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            title: Some("ZMP contact weight ramp, stance fraction"),
                            description: Some(
                                "ZMP reference: each contact's weight smoothsteps in over the first and out over the last this fraction of its stance.",
                            ),
                            default: Some(ConstVal::Num(0.1)),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "lock_height_frac",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            title: Some("Action clips: limb lock height, hip fraction"),
                            description: Some(
                                "Action clips: a limb is locked (planted) while its contact is within this fraction of hip height above ground...",
                            ),
                            default: Some(ConstVal::Num(0.04)),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "lock_speed_frac",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "...and its contact speed is <= this fraction of sqrt(g h) (m/s).",
                            ),
                            default: Some(ConstVal::Num(0.1)),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "lunge_max",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            title: Some("Non-biped lunge limit, girdle distances"),
                            description: Some(
                                "Lunge distance per girdle distance (hip to shoulder girdle along the body front) before a limits row, for bodies that are not bipeds (bipeds: lunge_max_biped).",
                            ),
                            default: Some(ConstVal::Num(0.6)),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "lunge_max_biped",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Biped lunge distance per mean leg chain length before a limits row.",
                            ),
                            default: Some(ConstVal::Num(1.2)),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "move_gallop_fr",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "move on a quadruped: Froude number at which trot changes to gallop.",
                            ),
                            default: Some(ConstVal::Num(2.5)),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "move_walk_fr",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "move: Froude number at which walk changes to trot (quadruped) or run (biped).",
                            ),
                            default: Some(ConstVal::Num(0.5)),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "plantigrade_frac",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            title: Some("End-joint height fraction for plantigrade"),
                            description: Some(
                                "Plantigrade foot when the end joint is within this fraction of hip height above ground (and the contact lies > 0.1 len forward of it), else digitigrade.",
                            ),
                            default: Some(ConstVal::Num(0.12)),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "push_t",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Push-off duration in units of t* = sqrt(h/g) (multiplier).",
                            ),
                            default: Some(ConstVal::Num(1.0)),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "settle_t",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Settle duration after an action in units of t* = sqrt(h/g) (multiplier).",
                            ),
                            default: Some(ConstVal::Num(3.0)),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "settle_w",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Settle natural frequency in units of sqrt(g/h) (multiplier).",
                            ),
                            default: Some(ConstVal::Num(1.2)),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "settle_zeta",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some("Settle damping ratio."),
                            default: Some(ConstVal::Num(0.4)),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "square_frac",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            title: Some("stop: offset fraction that forces a step"),
                            description: Some(
                                "stop: a limb farther than this fraction of its length from its neutral point takes one squaring step.",
                            ),
                            default: Some(ConstVal::Num(0.15)),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "stand_speed_frac",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            title: Some("Speed fraction below which gait clock stops"),
                            description: Some(
                                "Below this fraction of sqrt(g h) (m/s) with no yaw demand the gait clock stops (standing).",
                            ),
                            default: Some(ConstVal::Num(0.05)),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "support_frac",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            title: Some("Contact height fraction marking a support limb"),
                            description: Some(
                                "A chain is a support limb when its contact height above ground <= this fraction of its upper joint height.",
                            ),
                            default: Some(ConstVal::Num(0.25)),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "tail_tone",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            title: Some("Tail spring frequency multiplier"),
                            description: Some(
                                "Tail spring frequency multiplier of the uniform-rod pendulum (1/2pi) sqrt(3g/(2l)), l = tail length.",
                            ),
                            default: Some(ConstVal::Num(1.8)),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "tail_zeta",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some("Tail spring damping ratio."),
                            default: Some(ConstVal::Num(0.3)),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "takeoff_deg",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Pounce takeoff angle above horizontal (degrees); v0 = sqrt(g D / sin(2 takeoff)).",
                            ),
                            default: Some(ConstVal::Num(25.0)),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "toe_off_deg",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Plantigrade roll: foot pitch at liftoff, pivoting on the toe (degrees).",
                            ),
                            default: Some(ConstVal::Num(35.0)),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "turn_step_deg",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("array"),
                            title: Some("Turn-in-place degrees per gait cycle"),
                            description: Some(
                                "Turn in place: degrees per gait cycle, [quadruped, biped]; cycles = ceil(|turn| / this).",
                            ),
                            default: Some(ConstVal::Arr(&[
                                ConstVal::Num(30.0),
                                ConstVal::Num(45.0),
                            ])),
                            items: Some(&SchemaSpec {
                                ty: TypeSpec::One("number"),
                                ..SchemaSpec::EMPTY
                            }),
                            min_items: Some(2),
                            max_items: Some(2),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "windup_back",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Wind-up: COM moves back by this fraction of hip height.",
                            ),
                            default: Some(ConstVal::Num(0.15)),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "windup_down",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Wind-up: COM moves down by this fraction of hip height.",
                            ),
                            default: Some(ConstVal::Num(0.15)),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "windup_t",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "lunge/pounce wind-up duration in units of t* = sqrt(h/g) (multiplier).",
                            ),
                            default: Some(ConstVal::Num(1.5)),
                            ..SchemaSpec::EMPTY
                        },
                    },
                ],
                additional_properties: AddlProps::Closed,
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const FACET_LOCOMOTION_GAIT: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "One gait's values; each absent value is derived from the mean hip height h (m) and the gait's Froude number Fr = v^2/(g h) (walk 0.2, trot 0.9, run 1.6, gallop 3.0). result derived.gaits echoes every value used under these keys.",
    ),
    properties: &[
        FieldSpec {
            name: "cadence_hz",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Strides per second. Default speed_mps / stride_m."),
                exclusive_minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "crouch_m",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Girdle lowering while moving (m). Default 0.03 h walk, 0.06 h trot and run, 0.10 h gallop.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "duty",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Stance fraction of the cycle per limb. Default walk 0.68-0.2 Fr in [0.52, 0.8]; trot 0.5-0.08 Fr in [0.3, 0.5]; run 0.42-0.04 Fr in [0.2, 0.45]; gallop 0.38-0.03 Fr in [0.15, 0.4].",
                ),
                exclusive_minimum: Some(0.0),
                maximum: Some(1.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "phase",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                title: Some("Touchdown offset per limb, cycle fraction"),
                description: Some(
                    "Touchdown offset per limb key (HL HR FL FR / L R / limb<i>, as result body.limbs key) as a fraction of the cycle. Default biped L 0, R 0.5; walk HL 0, FL 0.25, HR 0.5, FR 0.75; trot HL 0, FR 0, HR 0.5, FL 0.5; gallop (rotary) HL 0, HR 0.1, FR 0.5, FL 0.6.",
                ),
                additional_properties: AddlProps::Schema(&SchemaSpec {
                    ty: TypeSpec::One("number"),
                    minimum: Some(0.0),
                    maximum: Some(1.0),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "speed_mps",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Travel speed (m/s). Default sqrt(Fr g h)."),
                exclusive_minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "stride_m",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Stride length, two steps (m). Default 2.3 h Fr^0.3."),
                exclusive_minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "swing_h_m",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Swing foot clearance (m). Default 0.08 h walk, 0.12 h trot, 0.2 h run and gallop.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const FACET_LOCOMOTION_REPORT: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "locomotion measurements on the output poses at the output fps, before any later clip-edit stage. Tables are {cols, rows}; limits, slide and reach have rows only where something happens and are absent without rows. Precision: s 0.01, m 0.001, cm 0.1, deg 0.1; positions model units; accelerations m/s^2. report compact keeps moves, limits, slide, reach.",
    ),
    properties: &[
        FieldSpec {
            name: "actor",
            schema: SchemaSpec {
                description: Some(
                    "shot locomotion_report only: the actor label, else its index in actors.",
                ),
                one_of: &[
                    SchemaSpec {
                        ty: TypeSpec::One("string"),
                        ..SchemaSpec::EMPTY
                    },
                    SchemaSpec {
                        ty: TypeSpec::One("integer"),
                        ..SchemaSpec::EMPTY
                    },
                ],
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "balance",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "One row per move. ZMP p = c_h - (c_y - ground) c''_h / (c''_y + g) from central differences of the posed COM; capture point c_h + c'_h sqrt((c_y - ground)/g); support polygon = convex hull of the planted contact nodes padded by tuning foot_pad h; out = distance outside it; flight_s = time with no planted contact; margin_min_cm = smallest ZMP distance inside the edge (negative = outside), null when the move is all flight. Columns: i, zmp_out_cm, zmp_out_s, cp_out_cm, flight_s, margin_min_cm.",
                ),
                ref_name: Some("result_mg_table"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "body",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "Body plan used: plan, fwd [x, z] and fwd_src (where rig_roles found the forward axis), mass_kg, com_h_m (rest COM above ground), com_resid_cm (largest horizontal posed - planned COM gap), root, head (bone names), spine_n, neck_n, tails [bones per tail], limbs {cols: key, end, contact (contact node), girdle, hip_h_m, len_m, foot (plantigrade|digitigrade), rows}.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "collapse",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "Moves (not act) whose hips dropped more than 0.5 hip heights below rest: the planted IK pulled the body toward the ground. Each row is also listed in metrics.warnings. Columns: i, do, at_s, hip_drop (hip heights), tilt_max_deg.",
                ),
                ref_name: Some("result_mg_table"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "derived",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "Values the engine derived, under the request's own keys (copy one into the request to override it): gaits.<gait> {speed_mps, stride_m, cadence_hz, duty, phase, swing_h_m, crouch_m}, limits, cycle_clips, style (+ bob_src), follow_through [{bones [first, last], n, hz, zeta}], windup_s / settle_s per action.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "limits",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "Rows where a limit shaped the plan (corner, accel, yaw, reach ...), field = the request path that sets it. Columns: what, field, t0, t1, want, used.",
                ),
                ref_name: Some("result_mg_table"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "moves",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "One row per move (plan): times s, speeds m/s, src proc or clip:<name>. Columns: i, do, t0, t1, dist_m, v_mean, v_peak, Fr, gait, stride_m, cad_hz, duty, src.",
                ),
                ref_name: Some("result_mg_table"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "peaks",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "One row per move: peak |COM acceleration| horizontal and vertical (m/s^2, posed COM), planned jerk (m/s^3), body yaw rate and acceleration (deg/s, deg/s^2; rig forward carried by the root), vertical angular momentum about the COM sum m[(r - c) x (v - v_c)]_y + m k^2 w_y and its rate (kg m^2/s, kg m^2/s^2). Columns: i, a_h, a_v, jerk_plan, yaw_dps, yaw_acc_dps2, Lz, dLz.",
                ),
                ref_name: Some("result_mg_table"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "reach",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "Rows per stance where the limb's two-bone chain sat at full extension or its fold limit: first and last such s, deficit_cm = largest contact node height above ground on those frames. Columns: limb, t0, t1, deficit_cm.",
                ),
                ref_name: Some("result_mg_table"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "slide",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "Rows per stance whose contact node moved horizontally while planted: largest distance from its first planted position (cm), td = stance start s. Columns: limb, td, slide_cm.",
                ),
                ref_name: Some("result_mg_table"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "steps",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "One row per footfall of the plan: touchdown and liftoff s, foothold [x, z] model space. Columns: limb, td, lo, x, z.",
                ),
                ref_name: Some("result_mg_table"),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_MAPPING: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    required: &["bones"],
    properties: &[
        FieldSpec {
            name: "axes",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "3x3 rows mapping track points to model axes. Skipped when the source space is gltf_y_up; omitted = identity.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("array"),
                    items: Some(&SchemaSpec {
                        ty: TypeSpec::One("number"),
                        ..SchemaSpec::EMPTY
                    }),
                    min_items: Some(3),
                    max_items: Some(3),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(3),
                max_items: Some(3),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "base_clip",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Clip whose frame 0 is the retarget base pose. Omitted = @rest (Idle with calibration model_idle); op idle_clip overrides it.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "bones",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some("Bones aimed along track joint segments."),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    required: &["bone", "tip", "from", "to"],
                    properties: &[
                        FieldSpec {
                            name: "bone",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                description: Some(
                                    "Model bone rotated so bone->tip follows from->to.",
                                ),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "from",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                description: Some(
                                    "Track joint at segment start; a+b = joint average.",
                                ),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "lateral",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                description: Some(
                                    "[left, right] track joints that set the bone roll.",
                                ),
                                items: Some(&SchemaSpec {
                                    ty: TypeSpec::One("string"),
                                    ..SchemaSpec::EMPTY
                                }),
                                min_items: Some(2),
                                max_items: Some(2),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "optional",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("boolean"),
                                description: Some(
                                    "true: skip the link if a from/to joint is absent.",
                                ),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "tip",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                description: Some("Model node whose direction from bone is aimed."),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "to",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                description: Some(
                                    "Track joint at segment end; a+b = joint average.",
                                ),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "weight",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some(
                                    "Share of the aim rotation applied; 0 = no effect. Clamped to 0..1, default 1.",
                                ),
                                ..SchemaSpec::EMPTY
                            },
                        },
                    ],
                    additional_properties: AddlProps::Closed,
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "chains",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some("Bones that lag their previous-frame rotation."),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    required: &["bones", "strength"],
                    properties: &[
                        FieldSpec {
                            name: "bones",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                description: Some("Model bones damped by this chain's strength."),
                                items: Some(&SchemaSpec {
                                    ty: TypeSpec::One("string"),
                                    ..SchemaSpec::EMPTY
                                }),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "strength",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some(
                                    "Slerp share toward last frame; higher = more lag. Default 0.25, 0..1.",
                                ),
                                ..SchemaSpec::EMPTY
                            },
                        },
                    ],
                    additional_properties: AddlProps::Closed,
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "contact_height",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Max ankle height (m) for auto foot contact"),
                description: Some(
                    "Auto-contact maximum ankle height in metres above that ankle track's lowest Y (x meters_per_unit); used only when tracks carry no contacts mask for that foot. Default 0.035.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "fast_speed",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Fast-motion speed: light smoothing, contact cap"),
                description: Some(
                    "Speed threshold, two uses: source units/s in smoothing (faster blends 0.08, else 0.28) and m/s (x meters_per_unit) as the auto-contact ankle speed limit. Default 0.6 (auto: 0.5 x stature).",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "feet",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some("Legs pinned by IK to the floor during contacts."),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    required: &["bones", "contact", "joint"],
                    properties: &[
                        FieldSpec {
                            name: "bones",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                description: Some(
                                    "Hip, knee, ankle model nodes of the IK leg chain.",
                                ),
                                items: Some(&SchemaSpec {
                                    ty: TypeSpec::One("string"),
                                    ..SchemaSpec::EMPTY
                                }),
                                min_items: Some(3),
                                max_items: Some(3),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "contact",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                description: Some(
                                    "Key of this foot's mask in the tracks' contacts.",
                                ),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "joint",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                description: Some(
                                    "Ankle track used for auto contact (height, speed). Used only when the tracks carry no contacts mask for this foot.",
                                ),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "pole",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                description: Some(
                                    "Knee bend direction, world or hip-parent frame. Default (0,0,1); with pole_space world it is used only when the leg is straight.",
                                ),
                                items: Some(&SchemaSpec {
                                    ty: TypeSpec::One("number"),
                                    ..SchemaSpec::EMPTY
                                }),
                                min_items: Some(3),
                                max_items: Some(3),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "pole_space",
                            schema: SchemaSpec {
                                description: Some(
                                    "local: pole turns with the hip's parent and forces the bend. world: fixed, used only when the leg is straight.",
                                ),
                                enum_vals: Some(&[ConstVal::Str("world"), ConstVal::Str("local")]),
                                ..SchemaSpec::EMPTY
                            },
                        },
                    ],
                    additional_properties: AddlProps::Closed,
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "joint_names",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some("Track joint per column of an unlabelled .npy file."),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("string"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "root",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some("Root bone moved by a track joint's displacement."),
                required: &["bone", "joint"],
                properties: &[
                    FieldSpec {
                        name: "bone",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("string"),
                            description: Some("Model bone translated by the root joint's motion."),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "joint",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("string"),
                            description: Some(
                                "Track joint whose offset from frame 0 moves the root.",
                            ),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "scale",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Model units per track unit for root motion (multiplier). Default 1; ignored when scale_pairs or scale_bones is given.",
                            ),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "scale_bones",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("array"),
                            description: Some(
                                "Two model bones; their distance / scale_joints distance = root scale.",
                            ),
                            items: Some(&SchemaSpec {
                                ty: TypeSpec::One("string"),
                                ..SchemaSpec::EMPTY
                            }),
                            min_items: Some(2),
                            max_items: Some(2),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "scale_joints",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("array"),
                            description: Some("Two track joints measured against scale_bones."),
                            items: Some(&SchemaSpec {
                                ty: TypeSpec::One("string"),
                                ..SchemaSpec::EMPTY
                            }),
                            min_items: Some(2),
                            max_items: Some(2),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "scale_pairs",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("array"),
                            description: Some(
                                "Bone/joint pairs; root scale = median length ratio. Measured over the calibration frames; overrides scale and scale_bones.",
                            ),
                            items: Some(&SchemaSpec {
                                ty: TypeSpec::One("object"),
                                required: &["bones", "joints"],
                                properties: &[
                                    FieldSpec {
                                        name: "bones",
                                        schema: SchemaSpec {
                                            ty: TypeSpec::One("array"),
                                            description: Some(
                                                "Two model bones; their distance is the model length.",
                                            ),
                                            items: Some(&SchemaSpec {
                                                ty: TypeSpec::One("string"),
                                                ..SchemaSpec::EMPTY
                                            }),
                                            min_items: Some(2),
                                            max_items: Some(2),
                                            ..SchemaSpec::EMPTY
                                        },
                                    },
                                    FieldSpec {
                                        name: "joints",
                                        schema: SchemaSpec {
                                            ty: TypeSpec::One("array"),
                                            description: Some(
                                                "Two track joints; their distance is the track length.",
                                            ),
                                            items: Some(&SchemaSpec {
                                                ty: TypeSpec::One("string"),
                                                ..SchemaSpec::EMPTY
                                            }),
                                            min_items: Some(2),
                                            max_items: Some(2),
                                            ..SchemaSpec::EMPTY
                                        },
                                    },
                                ],
                                additional_properties: AddlProps::Closed,
                                ..SchemaSpec::EMPTY
                            }),
                            min_items: Some(1),
                            ..SchemaSpec::EMPTY
                        },
                    },
                ],
                additional_properties: AddlProps::Closed,
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "spike_distance",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Jump in source units that drops a spike frame"),
                description: Some(
                    "Spike cleanup distance in source track units (before meters_per_unit): a frame farther than this from both neighbours, whose neighbours are within it of each other, is dropped and refilled. Default 0.12 (auto: 0.10 x stature).",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "swap_groups",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "[left, right] track pairs swapped together on a frame. A group swaps when crossed motion is under 0.65x the uncrossed motion (fixes L/R flips).",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("array"),
                    items: Some(&SchemaSpec {
                        ty: TypeSpec::One("array"),
                        items: Some(&SchemaSpec {
                            ty: TypeSpec::One("string"),
                            ..SchemaSpec::EMPTY
                        }),
                        min_items: Some(2),
                        max_items: Some(2),
                        ..SchemaSpec::EMPTY
                    }),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const FACET_MARKER: SchemaSpec = SchemaSpec {
    one_of: &[
        SchemaSpec {
            ty: TypeSpec::One("string"),
            ..SchemaSpec::EMPTY
        },
        SchemaSpec {
            ty: TypeSpec::One("object"),
            required: &["bone", "offset"],
            properties: &[
                FieldSpec {
                    name: "bone",
                    schema: SchemaSpec {
                        ty: TypeSpec::One("string"),
                        description: Some(
                            "Bone the marker rides on; offset is in its local frame.",
                        ),
                        ..SchemaSpec::EMPTY
                    },
                },
                FieldSpec {
                    name: "offset",
                    schema: SchemaSpec {
                        ty: TypeSpec::One("array"),
                        description: Some("Point in the bone's local frame."),
                        items: Some(&SchemaSpec {
                            ty: TypeSpec::One("number"),
                            ..SchemaSpec::EMPTY
                        }),
                        min_items: Some(3),
                        max_items: Some(3),
                        ..SchemaSpec::EMPTY
                    },
                },
            ],
            additional_properties: AddlProps::Closed,
            ..SchemaSpec::EMPTY
        },
        SchemaSpec {
            ty: TypeSpec::One("object"),
            required: &["bone", "mesh_tip"],
            properties: &[
                FieldSpec {
                    name: "bone",
                    schema: SchemaSpec {
                        ty: TypeSpec::One("string"),
                        description: Some(
                            "Bone the mesh tip rides with; the tip is fixed in this bone's frame.",
                        ),
                        ..SchemaSpec::EMPTY
                    },
                },
                FieldSpec {
                    name: "mesh_tip",
                    schema: SchemaSpec {
                        ty: TypeSpec::One("string"),
                        description: Some(
                            "Mesh node whose vertex farthest from bone marks the tip, such as a blade end.",
                        ),
                        ..SchemaSpec::EMPTY
                    },
                },
            ],
            additional_properties: AddlProps::Closed,
            ..SchemaSpec::EMPTY
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_MARKS: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "Named times, name -> value. Number: seconds from frame 0 (output). String: a time expression <base><offset>*: base = \"<n>s\" | \"<n>f\" (from frame 0, f = 1/fps) | \"<mark>\" | \"after\" (end of the previous list item) | \"after:<mark>\" (its :end when a span); offsets \"+<n>s\", \"-<n>f\" in the clock of the field. Marks: request names (one segment), list items with mark, start, end, <actor>:<clip event>[#n], <actor>:beat<k>[:end], <actor>:touchdown/liftoff, proximity <id>/<id>:exit, script ids. {at, dur}: a span, also <name>:end. {trigger, n}: frame of the n-th event of a vfx trigger. The reply lists them in result.marks.",
    ),
    additional_properties: AddlProps::Schema(&SchemaSpec {
        one_of: &[
            SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Seconds from frame 0 (output)."),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
            SchemaSpec {
                ty: TypeSpec::One("string"),
                min_length: Some(1),
                x_time: Some("s:output"),
                ..SchemaSpec::EMPTY
            },
            SchemaSpec {
                ty: TypeSpec::One("object"),
                required: &["at"],
                properties: &[
                    FieldSpec {
                        name: "at",
                        schema: SchemaSpec {
                            description: Some("Start: seconds from frame 0 or a time expression."),
                            one_of: &[
                                SchemaSpec {
                                    ty: TypeSpec::One("number"),
                                    description: Some("Seconds from frame 0."),
                                    minimum: Some(0.0),
                                    ..SchemaSpec::EMPTY
                                },
                                SchemaSpec {
                                    ty: TypeSpec::One("string"),
                                    min_length: Some(1),
                                    ..SchemaSpec::EMPTY
                                },
                            ],
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "dur",
                        schema: SchemaSpec {
                            description: Some(
                                "Span length, s or f (\"0.5s\", \"12f\"); defines <name>:end.",
                            ),
                            one_of: &[
                                SchemaSpec {
                                    ty: TypeSpec::One("number"),
                                    minimum: Some(0.0),
                                    ..SchemaSpec::EMPTY
                                },
                                SchemaSpec {
                                    ty: TypeSpec::One("string"),
                                    min_length: Some(1),
                                    ..SchemaSpec::EMPTY
                                },
                            ],
                            ..SchemaSpec::EMPTY
                        },
                    },
                ],
                additional_properties: AddlProps::Closed,
                ..SchemaSpec::EMPTY
            },
            SchemaSpec {
                ty: TypeSpec::One("object"),
                required: &["trigger"],
                properties: &[
                    FieldSpec {
                        name: "n",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("integer"),
                            description: Some("1-based count of the event, default 1."),
                            minimum: Some(1.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "trigger",
                        schema: SchemaSpec {
                            ref_name: Some("vfx_trigger"),
                            ..SchemaSpec::EMPTY
                        },
                    },
                ],
                additional_properties: AddlProps::Closed,
                ..SchemaSpec::EMPTY
            },
        ],
        ..SchemaSpec::EMPTY
    }),
    ..SchemaSpec::EMPTY
};

pub const FACET_MARKS_REPORT: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "result.marks (plan.marks in a dry run): the marks the request declared, the engine marks it used and the actors' clip events inside the window, in time order. Present when the request has time expressions, binds, list items with mark, named script times or marks; a shot also lists its clip events without them. edit and sound have their own forms.",
    ),
    properties: &[
        FieldSpec {
            name: "cols",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some("[\"name\", \"frame\", \"video_s\"]."),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("string"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "fps",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Output frames per second."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "rows",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("array"),
                    description: Some(
                        "Free-form row in cols order: name; frame = output frame of the whole shot (2 decimals, null = pending in a plan); video_s = seconds after window[0] (3 decimals).",
                    ),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "window",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some("[start, end] output frames of the shot window; null = open."),
                items: Some(&SchemaSpec {
                    one_of: &[
                        SchemaSpec {
                            ty: TypeSpec::One("number"),
                            ..SchemaSpec::EMPTY
                        },
                        SchemaSpec {
                            ty: TypeSpec::One("null"),
                            ..SchemaSpec::EMPTY
                        },
                    ],
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_MASS_OVERRIDES_KG: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "Bone name or #index -> segment mass in kg, used as given (no volume clamp; density_kg_m3 then reads mass / volume). Wins over density_overrides for the same bone. A bone without a mass segment is listed in adjusted (no_mass_segment).",
    ),
    additional_properties: AddlProps::Schema(&SchemaSpec {
        ty: TypeSpec::One("number"),
        exclusive_minimum: Some(0.0),
        ..SchemaSpec::EMPTY
    }),
    ..SchemaSpec::EMPTY
};

pub const FACET_MASS_PRESET: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("string"),
    description: Some(
        "Mass model: segment volume from the closed skinned mesh (else a capsule fit, else the bones) x 1000 kg/m^3 x a per-segment multiplier picked by name rules of this preset; tool preset mass <name> prints the rule table.",
    ),
    default: Some(ConstVal::Str("unarmed")),
    enum_vals: Some(&[
        ConstVal::Str("unarmed"),
        ConstVal::Str("light_blade"),
        ConstVal::Str("heavy_weapon"),
        ConstVal::Str("quadruped_beast"),
    ]),
    ..SchemaSpec::EMPTY
};

pub const FACET_MATERIAL_KEY: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "One flat material key: per-frame material state for meshes whose material/node/mesh name matches `match` (material_overrides wildcard rules). Same fields and rules as a grouped key (see material_keys): an omitted field holds the previous key's value; curve eases the interval after this key. CPU and GPU renderers update every frame.",
    ),
    required: &["frame", "match"],
    properties: &[
        FieldSpec {
            name: "alpha_cutoff",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Alpha below this is cut. Replaces the glTF alpha cutoff."),
                minimum: Some(0.0),
                maximum: Some(1.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "color",
            schema: SchemaSpec {
                description: Some("Base color (albedo), linear >=0 (1 = white; not 0..255)."),
                one_of: &[
                    SchemaSpec {
                        ty: TypeSpec::One("array"),
                        items: Some(&SchemaSpec {
                            ty: TypeSpec::One("number"),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        }),
                        min_items: Some(3),
                        max_items: Some(3),
                        ..SchemaSpec::EMPTY
                    },
                    SchemaSpec {
                        ref_name: Some("color_tagged"),
                        ..SchemaSpec::EMPTY
                    },
                ],
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "curve",
            schema: SchemaSpec {
                description: Some(
                    "Easing into the next key; omitted = linear. ease/smoothstep = 3u^2-2u^3.",
                ),
                one_of: &[
                    SchemaSpec {
                        ref_name: Some("curve"),
                        ..SchemaSpec::EMPTY
                    },
                    SchemaSpec {
                        enum_vals: Some(&[ConstVal::Str("smoothstep"), ConstVal::Str("ease")]),
                        ..SchemaSpec::EMPTY
                    },
                ],
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "emissive",
            schema: SchemaSpec {
                description: Some(
                    "Emitted light, linear HDR >=0 (1 = white; brighter above 1; not 0..255).",
                ),
                one_of: &[
                    SchemaSpec {
                        ty: TypeSpec::One("array"),
                        items: Some(&SchemaSpec {
                            ty: TypeSpec::One("number"),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        }),
                        min_items: Some(3),
                        max_items: Some(3),
                        ..SchemaSpec::EMPTY
                    },
                    SchemaSpec {
                        ref_name: Some("color_tagged"),
                        ..SchemaSpec::EMPTY
                    },
                ],
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "erosion",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Keyed dissolve level; 1 = fully gone. Acts on the material's erosion image.",
                ),
                minimum: Some(0.0),
                maximum: Some(1.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "frame",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some(
                    "Key time, frame on the actor's timeline. Frames strictly increase per match.",
                ),
                minimum: Some(0.0),
                x_time: Some("f:actor"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "match",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                title: Some("Name pattern of meshes this key affects"),
                description: Some(
                    "Same rule as material_overrides[].match: case-insensitive, tested against material, node and mesh names; plain text is a substring, * or ? is a whole-name glob.",
                ),
                min_length: Some(1),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "opacity",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Alpha multiplier of matched meshes. Below 1 draws them blended; eases between keys.",
                ),
                minimum: Some(0.0),
                maximum: Some(1.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "roughness",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Keyed roughness factor of matched meshes. Eases from the material's own value.",
                ),
                minimum: Some(0.0),
                maximum: Some(1.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "uniforms",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "custom_shader uniform values by name. Number or vec2-4; eases between keys.",
                ),
                additional_properties: AddlProps::Schema(&SchemaSpec {
                    one_of: &[
                        SchemaSpec {
                            ty: TypeSpec::One("number"),
                            ..SchemaSpec::EMPTY
                        },
                        SchemaSpec {
                            ty: TypeSpec::One("array"),
                            items: Some(&SchemaSpec {
                                ty: TypeSpec::One("number"),
                                ..SchemaSpec::EMPTY
                            }),
                            min_items: Some(2),
                            max_items: Some(4),
                            ..SchemaSpec::EMPTY
                        },
                    ],
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "uv_offset",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                title: Some("Texture UV shift in tiles, eased between keys"),
                description: Some(
                    "Texture UV shift in tiles (1 = one texture repeat): uv' = uv x uv_scale + uv_offset; eases between keys. Default [0, 0].",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("number"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(2),
                max_items: Some(2),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "uv_scale",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Texture tiling; 2 = two repeats. uv' = uv x uv_scale + uv_offset; default [1, 1].",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("number"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(2),
                max_items: Some(2),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "visible",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some("false hides matched meshes. Switches at the key, no blend."),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const FACET_MATERIAL_KEY_GROUPED: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "One key of a grouped material_keys entry. Same fields and rules as a flat key (see material_keys): an omitted field holds, curve eases the interval after this key (default linear).",
    ),
    required: &["frame"],
    properties: &[
        FieldSpec {
            name: "alpha_cutoff",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Alpha below this is cut. Replaces the glTF alpha cutoff."),
                minimum: Some(0.0),
                maximum: Some(1.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "color",
            schema: SchemaSpec {
                description: Some("Base color (albedo), linear >=0 (1 = white; not 0..255)."),
                ref_name: Some("color_linear"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "curve",
            schema: SchemaSpec {
                description: Some(
                    "Easing into the next key; omitted = linear. ease/smoothstep = 3u^2-2u^3.",
                ),
                one_of: &[
                    SchemaSpec {
                        ref_name: Some("curve"),
                        ..SchemaSpec::EMPTY
                    },
                    SchemaSpec {
                        enum_vals: Some(&[ConstVal::Str("smoothstep"), ConstVal::Str("ease")]),
                        ..SchemaSpec::EMPTY
                    },
                ],
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "emissive",
            schema: SchemaSpec {
                description: Some(
                    "Emitted light, linear HDR >=0 (1 = white; brighter above 1; not 0..255).",
                ),
                ref_name: Some("color_linear"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "erosion",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Keyed dissolve level; 1 = fully gone. Acts on the material's erosion image.",
                ),
                minimum: Some(0.0),
                maximum: Some(1.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "frame",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some(
                    "Key time, frame on the actor's timeline. Frames strictly increase per match.",
                ),
                minimum: Some(0.0),
                x_time: Some("f:actor"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "opacity",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Alpha multiplier of matched meshes. Below 1 draws them blended; eases between keys.",
                ),
                minimum: Some(0.0),
                maximum: Some(1.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "roughness",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Keyed roughness factor of matched meshes. Eases from the material's own value.",
                ),
                minimum: Some(0.0),
                maximum: Some(1.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "uniforms",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "custom_shader uniform values by name. Number or vec2-4; eases between keys.",
                ),
                additional_properties: AddlProps::Schema(&SchemaSpec {
                    one_of: &[
                        SchemaSpec {
                            ty: TypeSpec::One("number"),
                            ..SchemaSpec::EMPTY
                        },
                        SchemaSpec {
                            ty: TypeSpec::One("array"),
                            items: Some(&SchemaSpec {
                                ty: TypeSpec::One("number"),
                                ..SchemaSpec::EMPTY
                            }),
                            min_items: Some(2),
                            max_items: Some(4),
                            ..SchemaSpec::EMPTY
                        },
                    ],
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "uv_offset",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                title: Some("Texture UV shift in tiles, eased between keys"),
                description: Some(
                    "Texture UV shift in tiles (1 = one texture repeat): uv' = uv x uv_scale + uv_offset; eases between keys. Default [0, 0].",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("number"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(2),
                max_items: Some(2),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "uv_scale",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Texture tiling; 2 = two repeats. uv' = uv x uv_scale + uv_offset; default [1, 1].",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("number"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(2),
                max_items: Some(2),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "visible",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some("false hides matched meshes. Switches at the key, no blend."),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const FACET_MATERIAL_KEYS: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("array"),
    description: Some(
        "Material keys in either form, mixed freely: flat {match, frame, ...} or grouped {match, keys: [{frame, ...}]}. Both forms take the same fields and rules, and entries with the same match merge into one track in array order (frames strictly increasing). Shot-level material_keys reach matching meshes of every actor; actors[].material_keys reach that actor only. An omitted field holds the previous key's value. A field no earlier key sets keeps the material's own value, and the interval into the first key that sets it blends from that value (alpha_cutoff and erosion blend from 0). Before the first key and after the last key the nearest key holds. curve eases the interval after its key: linear by default; ease and smoothstep = 3u^2-2u^3. visible switches at the key time. When several matches hit one mesh, the later entry wins for the fields it keys (an actor's own entries come after the shot's). color and emissive set the glTF base colour and emissive factors (a texture is tinted, not replaced), roughness the roughness factor; with appearance clay, color and emissive set the clay surface and roughness is ignored. Key frames count on the actor clock for every field: the clock clips and beats follow, so time_scale_keys and hitstops stretch material keys with the animation.",
    ),
    items: Some(&SchemaSpec {
        one_of: &[
            SchemaSpec {
                ref_name: Some("material_key"),
                ..SchemaSpec::EMPTY
            },
            SchemaSpec {
                ty: TypeSpec::One("object"),
                required: &["match", "keys"],
                properties: &[
                    FieldSpec {
                        name: "keys",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("array"),
                            description: Some(
                                "Timed keys (frame, curve and keyed fields) for this match; frames increase.",
                            ),
                            items: Some(&SchemaSpec {
                                ref_name: Some("material_key_grouped"),
                                ..SchemaSpec::EMPTY
                            }),
                            min_items: Some(1),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "match",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("string"),
                            title: Some("Name pattern picking meshes these keys drive"),
                            description: Some(
                                "Same rule as material_overrides[].match: case-insensitive, tested against material, node and mesh names; plain text is a substring, * or ? is a whole-name glob.",
                            ),
                            min_length: Some(1),
                            ..SchemaSpec::EMPTY
                        },
                    },
                ],
                additional_properties: AddlProps::Closed,
                ..SchemaSpec::EMPTY
            },
        ],
        ..SchemaSpec::EMPTY
    }),
    ..SchemaSpec::EMPTY
};

pub const FACET_MESH_HEALTH_REPORT: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "Quantitative mesh topology, triangle quality, BVH self-intersection, and UV health diagnostic report.",
    ),
    required: &[
        "triangle_count",
        "vertex_count",
        "non_manifold_edges",
        "non_manifold_vertices",
        "boundary_edges",
        "boundary_loops",
        "watertight",
        "signed_volume",
        "self_intersections",
        "degenerate_triangles",
        "min_angle_deg",
        "p05_angle_deg",
        "mean_min_angle_deg",
        "bad_aspect_triangles",
        "bad_aspect_pct",
        "angle_histogram",
        "has_uv",
        "uv_l2_stretch",
        "uv_area_stretch",
        "uv_flipped_triangles",
        "uv_degenerate_triangles",
        "uv_overlap_pct",
        "warnings",
    ],
    properties: &[
        FieldSpec {
            name: "angle_histogram",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                required: &["lt_5", "deg_5_15", "deg_15_30", "gte_30"],
                properties: &[
                    FieldSpec {
                        name: "deg_15_30",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("integer"),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "deg_5_15",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("integer"),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "gte_30",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("integer"),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "lt_5",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("integer"),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                ],
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "bad_aspect_pct",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "bad_aspect_triangles",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "boundary_edges",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "boundary_loops",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "degenerate_triangles",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "has_uv",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "mean_min_angle_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "min_angle_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "non_manifold_edges",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "non_manifold_vertices",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "p05_angle_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "self_intersections",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "signed_volume",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "triangle_count",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "uv_area_stretch",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "uv_degenerate_triangles",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "uv_flipped_triangles",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "uv_l2_stretch",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "uv_overlap_pct",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "vertex_count",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "warnings",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("string"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "watertight",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_MESH_SEQUENCE: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    required: &["pattern", "start", "end"],
    properties: &[
        FieldSpec {
            name: "end",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some(
                    "Last frame number put into pattern, inclusive. At most start + 2048.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "fps",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Sequence playback rate, meshes per second. Omit = shot fps."),
                minimum: Some(1.0),
                maximum: Some(240.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "mode",
            schema: SchemaSpec {
                description: Some(
                    "Outside the sequence: hide = not drawn, clamp = hold end mesh, loop = wrap.",
                ),
                default: Some(ConstVal::Str("hide")),
                enum_vals: Some(&[
                    ConstVal::Str("hide"),
                    ConstVal::Str("clamp"),
                    ConstVal::Str("loop"),
                ]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "offset_frame",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some(
                    "Shot frame at which the first mesh shows. Larger = sequence starts later.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "pattern",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("Mesh path; {frame} or {:0Nd} becomes each frame number."),
                min_length: Some(1),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "start",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some("First frame number put into pattern (sequence frame 0)."),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const FACET_PANEL_RELIABILITY: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    properties: &[
        FieldSpec {
            name: "low_reliability_panels",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some("Panels whose mean fit weight is below 0.85."),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("string"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "mean_weights",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "Panel -> mean fit weight over frames; 1 = trusted. Drops toward 0.25 when its IoU trails the median by over 0.12.",
                ),
                additional_properties: AddlProps::Schema(&SchemaSpec {
                    ty: TypeSpec::One("number"),
                    minimum: Some(0.25),
                    maximum: Some(1.0),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_PHYSICAL_MATERIAL: SchemaSpec = SchemaSpec {
    title: Some("Appearance, density, friction, bounce and impact defaults"),
    description: Some(
        "Shot default for all actors. Per-actor physical_material replaces it. Explicit material_overrides and physics fields take precedence. Coefficients are approximate.",
    ),
    enum_vals: Some(&[
        ConstVal::Str("steel"),
        ConstVal::Str("glass"),
        ConstVal::Str("wood"),
        ConstVal::Str("stone"),
        ConstVal::Str("concrete"),
    ]),
    ..SchemaSpec::EMPTY
};

pub const FACET_QA_THRESHOLD: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "Bounds of one QA metric: with direction max a value above warn warns and above fail fails; with direction min the same below. fail must not be on the passing side of warn.",
    ),
    required: &["warn", "fail"],
    properties: &[
        FieldSpec {
            name: "direction",
            schema: SchemaSpec {
                description: Some("max: high values are bad; min: low values are bad."),
                default: Some(ConstVal::Str("max")),
                enum_vals: Some(&[ConstVal::Str("max"), ConstVal::Str("min")]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "fail",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Metric value past which the status is fail. Omitted: the metric only warns.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "unit",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("label only, copied to the report"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "warn",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Metric value past which the status is warn."),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_QA_THRESHOLDS: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "QA thresholds in the shape of profiles/thresholds.json. Each key given replaces that key of the built-in table; keys not given keep their built-in value. A null entry leaves the metric unrated (status unrated, listed in the result's unrated array, does not change the overall status). The six kinetics detection limits are bare numbers (popping_accel_deg_s2 a [low, high] pair); their null keeps the built-in value. fall, popping, floating, com_drift and mesh_penetration_cm have no built-in entry: measured and reported, unrated unless named here; output_mode gate gives them the built-in bounds listed under each (mesh_penetration_cm also when the request sets mesh_penetration). A suggested patch for popping, floating or com_drift comes only when its metric or one of its detection limits is named here (with a value) and the metric neither passes nor is not_applicable.",
    ),
    properties: &[
        FieldSpec {
            name: "apparel_penetration_cm",
            schema: SchemaSpec {
                title: Some("Warn/fail bounds for apparel penetration, cm"),
                ref_name: Some("qa_threshold"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "balance_offset_m",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("CoM-outside-support distance that warns, m"),
                description: Some(
                    "motion_diff, no default: given, a balance_instability warning (and a clip-edit com_support_drift patch) on the frame where the CoM lies farthest outside the support polygon of the grounded feet, by more than this (m). Omitted: motion_diff.balance.com reports the numbers only.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "bone_dir_error_deg",
            schema: SchemaSpec {
                title: Some("Warn/fail bounds for bone direction error, deg"),
                ref_name: Some("qa_threshold"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "bone_length_change_pct",
            schema: SchemaSpec {
                title: Some("Warn/fail bounds for bone length change, %"),
                ref_name: Some("qa_threshold"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "capture_point_offset_m",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Capture-point-outside distance that warns, m"),
                description: Some(
                    "motion_diff, no default: given, a capture_point_outside warning on the frame where the capture point (CoM + horizontal CoM velocity x sqrt(CoM height / 9.81)) lies farthest outside the support polygon, by more than this (m). Omitted: motion_diff.balance.capture_point reports the numbers only.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "com_drift",
            schema: SchemaSpec {
                title: Some("Warn bound on CoM distance outside support, cm"),
                description: Some(
                    "Largest centre-of-mass distance in cm outside the support hull over drift spans, 0 when none. No built-in entry: unrated unless named; output_mode gate warn 0, no fail. allow_fall makes it not_applicable.",
                ),
                ref_name: Some("qa_warn_threshold"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "drift_height_ratio",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("CoM outside hull / body height counted as drift"),
                description: Some(
                    "Kinetics drift detection: centre of mass outside the padded support hull by more than this fraction of body height. Built-in 0.10.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "duration_error_pct",
            schema: SchemaSpec {
                title: Some("Warn/fail bounds for duration error, %"),
                ref_name: Some("qa_threshold"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "fall",
            schema: SchemaSpec {
                title: Some("Bounds on peak spine tilt while falling, deg"),
                description: Some(
                    "Peak spine tilt in degrees over fall frames (spine tilt > fall_tilt_deg and pelvis drop > fall_pelvis_drop_ratio), 0 when none. No built-in entry: unrated unless named; output_mode gate warn 0, fail 0. allow_fall makes it not_applicable.",
                ),
                ref_name: Some("qa_threshold"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "fall_pelvis_drop_ratio",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Pelvis drop fraction that counts as a fall"),
                description: Some(
                    "Kinetics fall detection: pelvis height drop as a fraction of standing pelvis height above this. Built-in 0.35.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "fall_tilt_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Kinetics fall detection: spine tilt from up axis above this, in degrees. Built-in 60.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "floating",
            schema: SchemaSpec {
                description: Some(
                    "Lowest clearance in cm over floating frames, 0 when none. No built-in entry: unrated unless named; output_mode gate warn 0, no fail.",
                ),
                ref_name: Some("qa_warn_threshold"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "floating_height_ratio",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Clearance / body height counted as floating"),
                description: Some(
                    "Kinetics floating detection: airborne clearance above this fraction of body height. Built-in 0.08.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "floor_penetration_cm",
            schema: SchemaSpec {
                title: Some("Warn/fail bounds for floor penetration, cm"),
                ref_name: Some("qa_threshold"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "foot_slide_cm",
            schema: SchemaSpec {
                title: Some("Warn/fail bounds for foot slide, cm"),
                ref_name: Some("qa_threshold"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "grip_failed_frames",
            schema: SchemaSpec {
                description: Some(
                    "Frames, summed over grip_checks, where a check is past its own tolerance. Built-in warn 0, fail 0.",
                ),
                ref_name: Some("qa_threshold"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "hit_error_f",
            schema: SchemaSpec {
                title: Some("Warn/fail bounds for hit timing error, frames"),
                ref_name: Some("qa_threshold"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "jitter_m_s2",
            schema: SchemaSpec {
                title: Some("Warn/fail bounds for jitter, m/s^2"),
                ref_name: Some("qa_threshold"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "joint_limit_excess_deg",
            schema: SchemaSpec {
                title: Some("Warn/fail bounds for joint-limit excess, deg"),
                ref_name: Some("qa_threshold"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "marker_diff_cm",
            schema: SchemaSpec {
                description: Some("diff gate: marker distance in cm. Built-in warn 5, fail 15."),
                ref_name: Some("qa_threshold"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "mesh_penetration_cm",
            schema: SchemaSpec {
                title: Some("Bounds on deepest mesh-pair penetration, cm"),
                description: Some(
                    "Deepest mesh pair penetration in cm past mesh_penetration.min_depth_cm and past the pair's own overlap in the baseline pose (mesh_penetrations[].rest_depth_cm), 0 when no pair. No built-in entry: unrated unless named, or in output_mode gate or with a mesh_penetration request field, where the bound is warn 0, fail 0.",
                ),
                ref_name: Some("qa_threshold"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "popping",
            schema: SchemaSpec {
                description: Some(
                    "Peak per-frame local rotation step in degrees over popping spans, 0 when none. No built-in entry: unrated unless named; output_mode gate warn 0, no fail.",
                ),
                ref_name: Some("qa_warn_threshold"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "popping_accel_deg_s2",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                title: Some("[low, high] clamp of popping accel bound"),
                description: Some(
                    "Kinetics popping detection: [low, high] clamp in deg/s2 of the adaptive local angular acceleration bound (3.5 x median). Built-in [4500, 24000].",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("number"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(2),
                max_items: Some(2),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "popping_min_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Min per-frame rotation step for popping, deg"),
                description: Some(
                    "Kinetics popping detection: per-frame local rotation step of at least this, in degrees. Built-in 10. Named in clip-edit thresholds (as are popping and popping_accel_deg_s2), it asks for the motion_diff snap patch.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "pose_diff_deg",
            schema: SchemaSpec {
                description: Some(
                    "diff gate: local rotation difference of a bone in degrees. Built-in warn 5, fail 25.",
                ),
                ref_name: Some("qa_threshold"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "reproj_error_px",
            schema: SchemaSpec {
                title: Some("Warn/fail bounds for reprojection error, px"),
                ref_name: Some("qa_threshold"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "silhouette_iou_pct",
            schema: SchemaSpec {
                title: Some("Warn/fail bounds for silhouette IoU, %"),
                ref_name: Some("qa_threshold"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "silhouette_shift_px",
            schema: SchemaSpec {
                title: Some("Warn/fail bounds for silhouette shift, px"),
                ref_name: Some("qa_threshold"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "tell_hold_frames",
            schema: SchemaSpec {
                title: Some("Warn/fail bounds for tell hold, frames"),
                ref_name: Some("qa_threshold"),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_QA_WARN_THRESHOLD: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some("qa_threshold whose fail is optional: without fail the metric only warns."),
    required: &["warn"],
    properties: &[
        FieldSpec {
            name: "direction",
            schema: SchemaSpec {
                description: Some("max: larger metric is worse; min: smaller metric is worse."),
                default: Some(ConstVal::Str("max")),
                enum_vals: Some(&[ConstVal::Str("max"), ConstVal::Str("min")]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "fail",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Metric value past which status is fail. Omit = the metric only warns.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "unit",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("label only, copied to the report"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "warn",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Metric value past which status is warn. Past = above for max, below for min.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_QUALITY: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    explicit_empty_required: true,
    properties: &[
        FieldSpec {
            name: "allow_bone_stretch",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Bones exempt from bone_length_change_pct, by name; \"*\" exempts all. A job-level value wins.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("string"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "allow_fall",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "true waives the fall and com_drift checks (not_applicable). A job-level value wins.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "allow_penetration",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "true waives the mesh_penetration_cm check (not_applicable). A job-level value wins.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "apparel",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Cloth surfaces checked for penetration into the body. The body is a bone capsule or a closed body mesh.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    explicit_empty_required: true,
                    properties: &[
                        FieldSpec {
                            name: "body_from",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                description: Some("Bone at one end of the body capsule axis."),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "body_mesh",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                description: Some(
                                    "Node of a closed body mesh tested instead of a capsule. Must differ from the apparel surface.",
                                ),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "body_to",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                description: Some(
                                    "Bone at the other end of the body capsule axis.",
                                ),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "mesh",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                description: Some(
                                    "Node name whose mesh primitives are the apparel. Without it, primitive gives the index.",
                                ),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "primitive",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("integer"),
                                description: Some(
                                    "Mesh primitive index of the apparel, used when mesh is absent.",
                                ),
                                minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "radius",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                title: Some("Body capsule radius, model units"),
                                description: Some(
                                    "Body capsule radius between body_from and body_to, in model units (penetration depth is reported in cm via unit_scale_to_cm).",
                                ),
                                ..SchemaSpec::EMPTY
                            },
                        },
                    ],
                    additional_properties: AddlProps::Closed,
                    one_of: &[
                        SchemaSpec {
                            required: &["body_from", "body_to", "radius"],
                            ..SchemaSpec::EMPTY
                        },
                        SchemaSpec {
                            required: &["body_mesh"],
                            ..SchemaSpec::EMPTY
                        },
                    ],
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "chains",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                title: Some("Bones resolve_apparel may turn to clear cloth"),
                description: Some(
                    "resolve_apparel: bones that turn to push cloth out of the body (with the retarget mapping chains).",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    required: &["bones"],
                    properties: &[FieldSpec {
                        name: "bones",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("array"),
                            description: Some(
                                "Bone names in the chain resolve_apparel may rotate.",
                            ),
                            items: Some(&SchemaSpec {
                                ty: TypeSpec::One("string"),
                                ..SchemaSpec::EMPTY
                            }),
                            ..SchemaSpec::EMPTY
                        },
                    }],
                    additional_properties: AddlProps::Closed,
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "contact_height_m",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Max foot rise above its frame-0 height for automatic contact. Used when no contacts mask is given.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "contact_vertical_speed_m_s",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Max foot vertical speed for automatic contact. Used when no contacts mask is given.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "event_marker",
            schema: SchemaSpec {
                description: Some(
                    "Point whose peak speed marks the observed hit frame. Needed for hit_error_f and tell_hold_frames.",
                ),
                ref_name: Some("marker"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "event_range",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                title: Some("Frame window searched for the event peak"),
                description: Some(
                    "[first, last] output clip frames at score fps (default 30), inclusive, searched for the event_marker peak speed. Default the whole clip.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("integer"),
                    minimum: Some(0.0),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(2),
                max_items: Some(2),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "feet",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Foot bones checked for sliding while in contact. Omitted: the rig's leg end bones.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    required: &["bone"],
                    properties: &[
                        FieldSpec {
                            name: "bone",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                description: Some(
                                    "Foot bone name whose contact frames are scored.",
                                ),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "contacts",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                description: Some(
                                    "Per-frame contact flags at score fps; true = planted. A wrong length falls back to automatic height/speed detection.",
                                ),
                                items: Some(&SchemaSpec {
                                    ty: TypeSpec::One("boolean"),
                                    ..SchemaSpec::EMPTY
                                }),
                                ..SchemaSpec::EMPTY
                            },
                        },
                    ],
                    additional_properties: AddlProps::Closed,
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "floor_color",
            schema: SchemaSpec {
                description: Some(
                    "Floor albedo, linear 0..1 (not 0..255); components above 1 are rejected.",
                ),
                ref_name: Some("color_linear"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "floor_y",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Floor height on the up axis, model units; below it is floor penetration. Omitted: lowest mesh point of the start/calibration pose.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "game_duration_s",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Target clip length in seconds; duration_error_pct compares the clip to it.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "hit_frame",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some(
                    "Expected hit frame at score fps; hit_error_f = its distance to the event peak. Also ends the tell_hold_frames search.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "hold_speed_m_s",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "event_marker speed at or below which a frame counts as held. Longest hold before hit_frame = tell_hold_frames.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "humanoid_rig",
            schema: SchemaSpec {
                description: Some(
                    "Role->bone map (inline or JSON path); the job-level humanoid_rig wins.",
                ),
                one_of: &[
                    SchemaSpec {
                        ty: TypeSpec::One("string"),
                        ..SchemaSpec::EMPTY
                    },
                    SchemaSpec {
                        ty: TypeSpec::One("object"),
                        additional_properties: AddlProps::Schema(&SchemaSpec {
                            ty: TypeSpec::One("string"),
                            ..SchemaSpec::EMPTY
                        }),
                        ..SchemaSpec::EMPTY
                    },
                ],
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "limits",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Rest-relative joint rotation ranges per bone, deg. score reports the excess; retarget clamp_limits clamps to them.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    required: &["bone", "max_deg"],
                    properties: &[
                        FieldSpec {
                            name: "bone",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                description: Some("Bone whose rotation from rest is limited."),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "max_deg",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some(
                                    "Greatest allowed rotation angle from rest, deg; beyond it counts as excess.",
                                ),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "min_deg",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some(
                                    "Least allowed rotation angle from rest, deg. Default 0.",
                                ),
                                ..SchemaSpec::EMPTY
                            },
                        },
                    ],
                    additional_properties: AddlProps::Closed,
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "meters_per_unit",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Metres per model unit, scaling speeds, heights and cm metrics. Default 1; also sets the unit_scale_to_cm default (100 x value).",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "tell_frames",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some(
                    "Authored anticipation frames before the hit. 0 makes tell_hold_frames not applicable; sizes retarget timing fixes.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const FACET_RESULT_FRAMING_QA: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    required: &[
        "status",
        "elapsed_ms",
        "frames_checked",
        "coverage_pct",
        "headroom_ratio",
        "out_of_frame_spans",
        "mesh_penetration_spans",
        "line_of_action_violations",
    ],
    properties: &[
        FieldSpec {
            name: "affordances",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Context-triggered next capabilities, @facets, or CLI flags (<= 120 B; present only when asset or diagnostic signals match).",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("string"),
                    ..SchemaSpec::EMPTY
                }),
                max_items: Some(4),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "coverage_pct",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                properties: &[
                    FieldSpec {
                        name: "max",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "mean",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "min",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            ..SchemaSpec::EMPTY
                        },
                    },
                ],
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "elapsed_ms",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "frames_checked",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "headroom_ratio",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                properties: &[
                    FieldSpec {
                        name: "max",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "mean",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "min",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            ..SchemaSpec::EMPTY
                        },
                    },
                ],
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "line_of_action_violations",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Every cut where the camera eye changes side of the line of action: from_frame, to_frame, side_before and side_after (+1/-1), axis_from and axis_to (the XZ axis points). Sets status only with line_of_action_rule.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "marks",
            schema: SchemaSpec {
                ref_name: Some("marks_report"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "mesh_penetration_spans",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "out_of_frame_spans",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "status",
            schema: SchemaSpec {
                description: Some(
                    "fail: a mesh_penetration_spans entry (camera eye within near_clearance of the floor or a bone box), or a line_of_action_violations entry with line_of_action_rule; warn: an out_of_frame_spans entry (landmark outside framing_margin); ok: none.",
                ),
                enum_vals: Some(&[
                    ConstVal::Str("ok"),
                    ConstVal::Str("warn"),
                    ConstVal::Str("fail"),
                ]),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_RESULT_MG_TABLE: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some("Ordered rows. Null means unmeasured."),
    properties: &[
        FieldSpec {
            name: "cols",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some("Column names."),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("string"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "groups",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some("Distinct active IDs or pairs in layout_runs."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "hits_truncated",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some("Some overlapping IDs were omitted from expanded."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "longest_frames",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some("Longest inclusive layout_runs span, or 0 if empty."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "n",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some("Total frames across layout_runs intervals."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "rows",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some("Values in column order."),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("array"),
                    items: Some(&SchemaSpec {
                        description: Some("Free-form cell by column."),
                        ..SchemaSpec::EMPTY
                    }),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "total_rows",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some("Layout source row count before truncation, if truncated."),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_RESULT_QUEUED: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    required: &["status", "job_id", "op", "planned_output"],
    properties: &[
        FieldSpec {
            name: "job_id",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "op",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "planned_output",
            schema: SchemaSpec {
                ty: TypeSpec::Many(&["string", "null"]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "status",
            schema: SchemaSpec {
                const_val: Some(ConstVal::Str("queued")),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_RIG_ROLES: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "Body role overrides, each a node name or #index. Keys: root, pelvis, chest, head, jaw, eye/shoulder/upper_arm/forearm/hand/thigh/shin/foot/toe with .L/.R; chains spine, neck, tail; limbs arm/leg.L/.R (front_leg/hind_leg name the same two chains on a quadruped). Roles not given resolve from names, the hierarchy and the mesh. A part override needs its limb's end (given or found).",
    ),
    properties: &[
        FieldSpec {
            name: "arm.L",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "[upper, lower, end] or [girdle, upper, lower, end] node names, root-most first.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("string"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(3),
                max_items: Some(4),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "arm.R",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "[upper, lower, end] or [girdle, upper, lower, end] node names, root-most first.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("string"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(3),
                max_items: Some(4),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "chest",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Node used as the chest role; absent = common parent of both arms.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "eye.L",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Node used as the left eye; absent = eye-named bone under the head on that side.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "eye.R",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Node used as the right eye; absent = eye-named bone under the head on that side.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "flip_conf",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some(
                    "Geometry-vote threshold for flipping the name-derived front; default 0.5",
                ),
                description: Some(
                    "The front turns from the name-derived one (side labels: left x up) to its opposite when the weighted mean of the geometry votes along it (-1..1) is at or below -flip_conf; above 1 never turns.",
                ),
                default: Some(ConstVal::Num(0.5)),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "foot.L",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Node used as the left foot; the left leg chain is walked up from it.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "foot.R",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Node used as the right foot; the right leg chain is walked up from it.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "forearm.L",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Node used as the left forearm bone. Replaces that part of the left arm chain; the chain needs an end bone.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "forearm.R",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Node used as the right forearm bone. Replaces that part of the right arm chain; the chain needs an end bone.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "front",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                title: Some("Character front override, model space"),
                description: Some(
                    "Character front in model space; its horizontal part (non-zero) is used, a non-zero y is dropped and reported in adjusted. Replaces the measured front.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("number"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(3),
                max_items: Some(3),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "front_leg.L",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "[upper, lower, end] or [girdle, upper, lower, end] node names, root-most first.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("string"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(3),
                max_items: Some(4),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "front_leg.R",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "[upper, lower, end] or [girdle, upper, lower, end] node names, root-most first.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("string"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(3),
                max_items: Some(4),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "ground_band",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Body-height fraction that counts as on ground"),
                description: Some(
                    "Fraction of the body height above the lowest point within which a limb end counts as on the ground (plan).",
                ),
                default: Some(ConstVal::Num(0.25)),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "hand.L",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Node used as the left hand; the left arm chain is walked up from it.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "hand.R",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Node used as the right hand; the right arm chain is walked up from it.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "head",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Node used as the head role; absent = head-named bone under the chest.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "hind_leg.L",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "[upper, lower, end] or [girdle, upper, lower, end] node names, root-most first.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("string"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(3),
                max_items: Some(4),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "hind_leg.R",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "[upper, lower, end] or [girdle, upper, lower, end] node names, root-most first.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("string"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(3),
                max_items: Some(4),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "jaw",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Node used as the jaw role; absent = jaw-named bone under the head.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "leg.L",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "[upper, lower, end] or [girdle, upper, lower, end] node names, root-most first.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("string"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(3),
                max_items: Some(4),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "leg.R",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "[upper, lower, end] or [girdle, upper, lower, end] node names, root-most first.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("string"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(3),
                max_items: Some(4),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "neck",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some("Node names, root-most first."),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("string"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(1),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "pelvis",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Node used as the pelvis role; absent = common parent of the thighs. Else a pelvis-named bone.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "plan",
            schema: SchemaSpec {
                title: Some("Body plan override; default from grounded limbs"),
                description: Some(
                    "Body plan; default: from how many limb ends lie within ground_band of the lowest point (4 quadruped, the 2 legs only biped).",
                ),
                enum_vals: Some(&[
                    ConstVal::Str("biped"),
                    ConstVal::Str("quadruped"),
                    ConstVal::Str("other"),
                ]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "root",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Node used as the root role; absent = top joint above the pelvis.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "shin.L",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Node used as the left shin bone. Replaces that part of the left leg chain; the chain needs an end bone.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "shin.R",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Node used as the right shin bone. Replaces that part of the right leg chain; the chain needs an end bone.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "shoulder.L",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Node used as the left arm girdle (clavicle) bone. Replaces that part of the left arm chain; the chain needs an end bone.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "shoulder.R",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Node used as the right arm girdle (clavicle) bone. Replaces that part of the right arm chain; the chain needs an end bone.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "spine",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some("Node names, root-most first."),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("string"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(1),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "tail",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some("Node names, root-most first."),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("string"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(1),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "thigh.L",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Node used as the left thigh bone. Replaces that part of the left leg chain; the chain needs an end bone.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "thigh.R",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Node used as the right thigh bone. Replaces that part of the right leg chain; the chain needs an end bone.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "toe.L",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Node used as the left toe bone. Replaces that part of the left leg chain; the chain needs an end bone.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "toe.R",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Node used as the right toe bone. Replaces that part of the right leg chain; the chain needs an end bone.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "upper_arm.L",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Node used as the left upper arm bone. Replaces that part of the left arm chain; the chain needs an end bone.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "upper_arm.R",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Node used as the right upper arm bone. Replaces that part of the right arm chain; the chain needs an end bone.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const FACET_SHELL_DYNAMICS: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "Dynamic GPU shell motion inertia (120Hz spring-damper) and wind response for engine-ready .glb shell assets in shot.",
    ),
    properties: &[
        FieldSpec {
            name: "ang_inertia_scale",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Gain of the whip bend from body spin; 0 = none. Default 0.75."),
                minimum: Some(0.0),
                maximum: Some(5.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "damping",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Inertia spring damping ratio; higher = less overshoot. Default 0.38.",
                ),
                minimum: Some(0.05),
                maximum: Some(2.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "enabled",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "false turns off this actor's shell fur pass. The actor value overrides the shot's.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "inertia_scale",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Gain of the lag bend from body velocity and acceleration; 0 = none. Default 1.",
                ),
                minimum: Some(0.0),
                maximum: Some(5.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "layers",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some(
                    "Shell layers drawn; absent = the asset's own count (default 28).",
                ),
                minimum: Some(1.0),
                maximum: Some(128.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "material_tint",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Blend of shell colour toward the mesh material; 0 = asset gradient. Default 0.45.",
                ),
                minimum: Some(0.0),
                maximum: Some(1.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "max_bend",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Cap on the lag bend, in strand lengths; spin cap is 1.5x. Default 1.15.",
                ),
                minimum: Some(0.0),
                maximum: Some(3.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "stiffness_hz",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Inertia spring frequency (Hz); higher = shells catch up faster. Default 6.5.",
                ),
                minimum: Some(0.5),
                maximum: Some(30.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "wind",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some("Wind in world axes (not turned by the actor)."),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("number"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(3),
                max_items: Some(3),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "wind_freq",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Base wind oscillation rate (Hz); gusts run at 0.45x, flutter at 1.35x. Default 2.",
                ),
                minimum: Some(0.1),
                maximum: Some(15.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "wind_gust",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Gust strength: wind scaled by 1 + wind_gust x sine, plus flutter. Default 0.35.",
                ),
                minimum: Some(0.0),
                maximum: Some(2.0),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const FACET_PRESERVE_HANDS: SchemaSpec = SchemaSpec {
    title: Some("Lock authored hand/arm poses"),
    description: Some(
        "Keep authored arm and wrist poses untouched on true, [\"L\"], or [\"R\"]. character_contacts still resolves body, seat, and non-preserved limbs.",
    ),
    one_of: &[
        SchemaSpec {
            ty: TypeSpec::One("boolean"),
            ..SchemaSpec::EMPTY
        },
        SchemaSpec {
            ty: TypeSpec::One("array"),
            items: Some(&SchemaSpec {
                enum_vals: Some(&[ConstVal::Str("L"), ConstVal::Str("R")]),
                ..SchemaSpec::EMPTY
            }),
            unique_items: true,
            max_items: Some(2),
            ..SchemaSpec::EMPTY
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_SHOT_ACTOR: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    properties: &[
        FieldSpec {
            name: "additive_layers",
            schema: SchemaSpec {
                ref_name: Some("shot_additive_layers"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "beats",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                title: Some("Root motion clip segments"),
                description: Some(
                    "Timed clip segments with root moves; each holds after its t1. Before the first beat the base clip plays; a later beat takes over.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    required: &["t0", "t1", "clip"],
                    properties: &[
                        FieldSpec {
                            name: "chain_root",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("boolean"),
                                title: Some("Continue from previous beat's end root and yaw"),
                                description: Some(
                                    "Continue from the previous beat's final root position and yaw; from/to become relative to that origin.",
                                ),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "clip",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                description: Some("Clip this beat plays, from clip_t0 at speed."),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "clip_t0",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some(
                                    "Optional clip playback start offset in seconds.",
                                ),
                                default: Some(ConstVal::Num(0.0)),
                                minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "clip_t1",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some("Optional clip playback end clamp in seconds."),
                                minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "crossfade_s",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some(
                                    "Seconds the previous beat blends into this one (smoothstep). At least the overlap with the previous beat; crossfade mode only.",
                                ),
                                minimum: Some(0.0),
                                x_time: Some("len:s"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "ease",
                            schema: SchemaSpec {
                                description: Some(
                                    "Curve shaping from->to progress over t0..t1; default linear.",
                                ),
                                ref_name: Some("curve"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "from",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                description: Some(
                                    "Root offset [x, y, z, yaw deg] at t0, relative to actor placement. Model units. Default: previous beat's to; [0,0,0,0] with chain_root.",
                                ),
                                items: Some(&SchemaSpec {
                                    ty: TypeSpec::One("number"),
                                    ..SchemaSpec::EMPTY
                                }),
                                min_items: Some(4),
                                max_items: Some(4),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "loop",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("boolean"),
                                description: Some(
                                    "true repeats clip_t0..clip_t1, or the whole clip without clip_t1. Default false: the clip holds its last frame.",
                                ),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "mark",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                title: Some("Names the beat for time marks <mark>, <mark>:end"),
                                description: Some(
                                    "Names this item for time fields: <mark> = its start, <mark>:end = its end (letters, digits, _ and -).",
                                ),
                                min_length: Some(1),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "model",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                description: Some(
                                    "Optional external GLB evaluated by bone-name matching onto the actor skeleton.",
                                ),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "speed",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                title: Some("Playback rate: clip seconds per shot second"),
                                description: Some(
                                    "Playback rate: clip seconds per shot second (clip time = clip_t0 + (t - t0) x speed), >= 0, default 1.",
                                ),
                                minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "t0",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some(
                                    "Beat start, actor-clock seconds; its clip starts here. Starts must increase beat to beat.",
                                ),
                                minimum: Some(0.0),
                                x_time: Some("s:actor"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "t1",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some(
                                    "Beat end, actor-clock seconds; the from->to move ends here. Clip and root then hold until the next beat.",
                                ),
                                exclusive_minimum: Some(0.0),
                                x_time: Some("s:actor"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "to",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                description: Some(
                                    "Root offset [x, y, z, yaw deg] reached at t1; absent = from (no move).",
                                ),
                                items: Some(&SchemaSpec {
                                    ty: TypeSpec::One("number"),
                                    ..SchemaSpec::EMPTY
                                }),
                                min_items: Some(4),
                                max_items: Some(4),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "transition_frames",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("integer"),
                                description: Some(
                                    "Frames the inertialized pose gap takes to decay to zero. Only with transition_mode inertialize.",
                                ),
                                default: Some(ConstVal::Num(8.0)),
                                minimum: Some(1.0),
                                x_time: Some("len:f"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "transition_mode",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                description: Some(
                                    "crossfade blends poses over crossfade_s; inertialize decays the pose gap. inertialize uses transition_frames and refuses crossfade_s.",
                                ),
                                default: Some(ConstVal::Str("crossfade")),
                                enum_vals: Some(&[
                                    ConstVal::Str("crossfade"),
                                    ConstVal::Str("inertialize"),
                                ]),
                                ..SchemaSpec::EMPTY
                            },
                        },
                    ],
                    additional_properties: AddlProps::Closed,
                    x_span: &["t0", "t1"],
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "bounds_clamp",
            schema: SchemaSpec {
                title: Some("Root XZ bounds clamp and soft wall guard"),
                ref_name: Some("bounds_clamp"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "clip",
            schema: SchemaSpec {
                title: Some("Base animation clip"),
                ty: TypeSpec::One("string"),
                description: Some(
                    "Base clip on the actor clock; absent = rest pose. Beats take over from their t0.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "cloth_sway",
            schema: SchemaSpec {
                title: Some("NeDO cloth simulation by material"),
                ref_name: Some("cloth_sway"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "contact_role",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Cinematic contact role. Ignore background or deliberately overlapping actors. Obstacle forces static bounds.",
                ),
                enum_vals: Some(&[
                    ConstVal::Str("auto"),
                    ConstVal::Str("ignore"),
                    ConstVal::Str("obstacle"),
                ]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "drape",
            schema: SchemaSpec {
                title: Some("Loose blanket, sheet or tablecloth"),
                ref_name: Some("drape"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "flight_6dof",
            schema: SchemaSpec {
                title: Some("Rocket burns and drag, aimed at a target point; no landing"),
                ref_name: Some("flight_6dof"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "gaze",
            schema: SchemaSpec {
                title: Some("Script gaze shared by eyes, head and chest"),
                ref_name: Some("shot_gaze"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "ik_targets",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                title: Some("Two-bone IK point or bone"),
                description: Some(
                    "Two-bone IK goals: [upper, lower, end] reach a point or a bone. Target: target_pos, or target_actor/target_bone, plus target_offset.",
                ),
                items: Some(&SchemaSpec {
                    ref_name: Some("ik_target"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "inherit_state",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                title: Some("Resume by label or index"),
                description: Some(
                    "Start where initial_state left this actor (matched by label, else index). Restores root pos/yaw and clip clock; skeletal joint poses, physics/6-DOF/cloth solvers are not restored—keep actors in one shot with camera_keys for seamless mid-action cuts.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "label",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                title: Some("Actor identifier"),
                description: Some(
                    "Unique actor identifier for references and output tables. Defaults to its index. Actors listed in frames_report cannot use cols, screen, hf or luma.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "locomotion",
            schema: SchemaSpec {
                ref_name: Some("locomotion"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "look_at",
            schema: SchemaSpec {
                ref_name: Some("shot_look_at"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "material_keys",
            schema: SchemaSpec {
                title: Some("Keyed material colour, emissive, roughness"),
                ref_name: Some("material_keys"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "mesh_sequence",
            schema: SchemaSpec {
                title: Some("Per-frame meshes"),
                description: Some(
                    "Per-frame model files (pattern, start..end) shown in turn as this actor's mesh. fps, offset_frame and mode set playback; without model, frame 0 is the rig.",
                ),
                ref_name: Some("mesh_sequence"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "model",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                title: Some("Actor GLB/glTF"),
                description: Some("GLB/glTF file drawn and animated as this actor."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "motion_6dof",
            schema: SchemaSpec {
                title: Some("6-DOF physics: free, orbit, takeoff, landing, reentry"),
                ref_name: Some("solver_6dof"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "offset",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                title: Some("Placement translation: p = offset + R(rot_deg) * (scale * p)"),
                description: Some(
                    "Translation of the actor placement T*R*S: p = offset + R(rot_deg) * (scale * p). Beats move the actor within it; for 6-DOF actors see flight_6dof and solver_6dof for how it composes with the solved motion.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("number"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(3),
                max_items: Some(3),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "physical_material",
            schema: SchemaSpec {
                title: Some("Material override"),
                ref_name: Some("physical_material"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "preserve_hands",
            schema: SchemaSpec {
                ref_name: Some("preserve_hands"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "rig_roles",
            schema: SchemaSpec {
                ref_name: Some("rig_roles"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "rot_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                title: Some("Actor placement rotation, Euler deg Rz*Ry*Rx"),
                description: Some(
                    "Euler degrees [x,y,z], R = Rz*Ry*Rx: rotate about X first, then Y, then Z, about fixed axes (same as intrinsic Z, Y', X''); every rot_deg field uses this order. Rotation of the actor placement (see offset).",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("number"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(3),
                max_items: Some(3),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "sample_fps",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Stop-motion: quantize actor animation time"),
                description: Some(
                    "Quantize this actor's animation time to floor(t*sample_fps)/sample_fps (stop-motion).",
                ),
                exclusive_minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "scale",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                title: Some("Per-axis actor scale, applied before rot_deg"),
                description: Some(
                    "Per-axis scale along the actor's own axes, applied before rot_deg in the actor placement (see offset).",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("number"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(3),
                max_items: Some(3),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "seat",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "Sit at the named seat's top centre. Use point for the world seat surface of a chair with a backrest. Times are actor seconds.",
                ),
                required: &["on"],
                properties: &[
                    FieldSpec {
                        name: "blend_s",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some("Time in seconds to blend into and out of the seat."),
                            exclusive_minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "from_s",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some("Actor time in seconds when sitting starts."),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "on",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("string"),
                            description: Some("Actor label of the seat."),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "point",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("array"),
                            description: Some("Seat surface position in world coordinates."),
                            items: Some(&SchemaSpec {
                                ty: TypeSpec::One("number"),
                                ..SchemaSpec::EMPTY
                            }),
                            min_items: Some(3),
                            max_items: Some(3),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "until_s",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some("Actor time in seconds when sitting ends."),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                ],
                additional_properties: AddlProps::Closed,
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "shell_dynamics",
            schema: SchemaSpec {
                title: Some("Shell inertia and wind"),
                one_of: &[
                    SchemaSpec {
                        ty: TypeSpec::One("boolean"),
                        ..SchemaSpec::EMPTY
                    },
                    SchemaSpec {
                        ref_name: Some("shell_dynamics"),
                        ..SchemaSpec::EMPTY
                    },
                ],
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "spring_chains",
            schema: SchemaSpec {
                title: Some("Spring-driven bone chains"),
                ty: TypeSpec::One("array"),
                description: Some(
                    "Bone chains swung by 120 Hz springs from anchor motion and wind.",
                ),
                items: Some(&SchemaSpec {
                    ref_name: Some("spring_chain"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "stage",
            schema: SchemaSpec {
                title: Some("Place actor relative to another actor"),
                ref_name: Some("shot_stage"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "wind",
            schema: SchemaSpec {
                title: Some("Wind, true = [1,0,0], false = still"),
                description: Some(
                    "Per-actor wind, world axes. This actor's spring_chains and cloth_sway read only this field (absent = [0,0,0]; the shot-level wind is not used for them), with the unit and formula of their WindMode; its shell_dynamics falls back to the shot-level wind.",
                ),
                one_of: &[
                    SchemaSpec {
                        ty: TypeSpec::One("boolean"),
                        ..SchemaSpec::EMPTY
                    },
                    SchemaSpec {
                        ty: TypeSpec::One("array"),
                        items: Some(&SchemaSpec {
                            ty: TypeSpec::One("number"),
                            ..SchemaSpec::EMPTY
                        }),
                        min_items: Some(3),
                        max_items: Some(3),
                        ..SchemaSpec::EMPTY
                    },
                ],
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    any_of: &[
        SchemaSpec {
            required: &["model"],
            ..SchemaSpec::EMPTY
        },
        SchemaSpec {
            required: &["mesh_sequence"],
            ..SchemaSpec::EMPTY
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_SHOT_ADDITIVE_LAYERS: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("array"),
    description: Some(
        "Apply local additive pose before ik_targets, then reach_ik (grip). Frame ranges use shot fps.",
    ),
    items: Some(&SchemaSpec {
        ty: TypeSpec::One("object"),
        required: &["clip"],
        properties: &[
            FieldSpec {
                name: "bones",
                schema: SchemaSpec {
                    ty: TypeSpec::One("array"),
                    description: Some("Bones that get the delta; omitted = every bone."),
                    items: Some(&SchemaSpec {
                        ty: TypeSpec::One("string"),
                        ..SchemaSpec::EMPTY
                    }),
                    ..SchemaSpec::EMPTY
                },
            },
            FieldSpec {
                name: "clip",
                schema: SchemaSpec {
                    ty: TypeSpec::One("string"),
                    description: Some(
                        "Clip of this model whose motion is added on top. Its delta from ref goes onto the masked bones.",
                    ),
                    ..SchemaSpec::EMPTY
                },
            },
            FieldSpec {
                name: "from_frame",
                schema: SchemaSpec {
                    ty: TypeSpec::One("integer"),
                    description: Some(
                        "Actor frame where the layer starts (layer clip time 0); default 0.",
                    ),
                    minimum: Some(0.0),
                    x_time: Some("f:actor"),
                    ..SchemaSpec::EMPTY
                },
            },
            FieldSpec {
                name: "include_children",
                schema: SchemaSpec {
                    ty: TypeSpec::One("boolean"),
                    description: Some(
                        "Also add the delta to every descendant of the listed bones.",
                    ),
                    default: Some(ConstVal::Bool(false)),
                    ..SchemaSpec::EMPTY
                },
            },
            FieldSpec {
                name: "loop",
                schema: SchemaSpec {
                    ty: TypeSpec::One("boolean"),
                    description: Some(
                        "Wrap the layer clip past its end; false holds its last frame.",
                    ),
                    default: Some(ConstVal::Bool(true)),
                    ..SchemaSpec::EMPTY
                },
            },
            FieldSpec {
                name: "ref",
                schema: SchemaSpec {
                    ty: TypeSpec::One("string"),
                    description: Some(
                        "Pose the delta is measured from: @rest = rest pose, first_frame = clip frame 0.",
                    ),
                    default: Some(ConstVal::Str("first_frame")),
                    enum_vals: Some(&[ConstVal::Str("@rest"), ConstVal::Str("first_frame")]),
                    ..SchemaSpec::EMPTY
                },
            },
            FieldSpec {
                name: "to_frame",
                schema: SchemaSpec {
                    ty: TypeSpec::One("integer"),
                    description: Some("Last actor frame the layer applies; default to the end."),
                    minimum: Some(0.0),
                    x_time: Some("f:actor"),
                    ..SchemaSpec::EMPTY
                },
            },
            FieldSpec {
                name: "weight",
                schema: SchemaSpec {
                    ty: TypeSpec::One("number"),
                    description: Some(
                        "Scale of the added delta; 0 = no effect, above 1 exaggerates.",
                    ),
                    default: Some(ConstVal::Num(1.0)),
                    minimum: Some(0.0),
                    ..SchemaSpec::EMPTY
                },
            },
        ],
        additional_properties: AddlProps::Closed,
        ..SchemaSpec::EMPTY
    }),
    ..SchemaSpec::EMPTY
};

pub const FACET_SHOT_AUTO: SchemaSpec = SchemaSpec {
    description: Some(
        "Opt-in: fill the look choices the job leaves open. true = camera, stage and exposure; an object names them; absent or false = off (the job renders exactly as without auto). camera: 3/4-front framing of the moving actors from their measured facing (pitch 8 deg, 25 deg off a lone actor's facing, square to two actors' line), plus a default camera.move on videos of 2 s or more (follow when the subject travels over half its height, else push_in 0.10); open when the job writes none of camera_keys, follow_actor, follow_bone, coverage, camera_mode first_person, and camera holds no key but move and handheld_drift. stage: fills job fields only (no light rig): studio (grey gradient background, floor_color at the background-bottom luma) or exterior (atmosphere sun_elevation_deg 35, sun_intensity 1.8, warm floor_color), both quality balanced, contact_shadows, floor; open when the job writes none of background, atmosphere, floor, floor_color, terrain, lighting, light_keys, default_lights, look_preset, fog, aerial_fog, pbr and no alpha pass. exposure: one gain per shot (2^-4..2^4) that brings the subject actors' median display luma into band, metered on one frame; open when neither exposure nor a light_keys entry sets exposure (a look_preset's exposure is the base it multiplies). A component the object asks for that is not open is listed in adjusted {field: auto.<component>, why: <component>_not_open}. result.auto.camera/stage/exposure list what was filled.",
    ),
    one_of: &[
        SchemaSpec {
            ty: TypeSpec::One("boolean"),
            ..SchemaSpec::EMPTY
        },
        SchemaSpec {
            ty: TypeSpec::One("object"),
            properties: &[
                FieldSpec {
                    name: "camera",
                    schema: SchemaSpec {
                        ty: TypeSpec::One("boolean"),
                        description: Some(
                            "Auto 3/4-front framing of the moving actors when the job places no camera.",
                        ),
                        default: Some(ConstVal::Bool(true)),
                        ..SchemaSpec::EMPTY
                    },
                },
                FieldSpec {
                    name: "exposure",
                    schema: SchemaSpec {
                        description: Some(
                            "Subject median metering skips explicit exposure. Temporal mode instead adapts over GPU RGB frames using prior whole-frame readbacks, treating explicit exposure as the starting value. The first frame is unchanged.",
                        ),
                        default: Some(ConstVal::Bool(true)),
                        one_of: &[
                            SchemaSpec {
                                const_val: Some(ConstVal::Str("temporal")),
                                ..SchemaSpec::EMPTY
                            },
                            SchemaSpec {
                                ty: TypeSpec::One("boolean"),
                                ..SchemaSpec::EMPTY
                            },
                            SchemaSpec {
                                ty: TypeSpec::One("object"),
                                properties: &[
                                    FieldSpec {
                                        name: "band",
                                        schema: SchemaSpec {
                                            ty: TypeSpec::One("array"),
                                            title: Some(
                                                "Display-luma range the subject median targets",
                                            ),
                                            description: Some(
                                                "[lo, hi] display luma (Rec.709 on sRGB, 0..1) the subject's median is brought into; lo <= hi.",
                                            ),
                                            default: Some(ConstVal::Arr(&[
                                                ConstVal::Num(0.33),
                                                ConstVal::Num(0.65),
                                            ])),
                                            items: Some(&SchemaSpec {
                                                ty: TypeSpec::One("number"),
                                                minimum: Some(0.0),
                                                maximum: Some(1.0),
                                                ..SchemaSpec::EMPTY
                                            }),
                                            min_items: Some(2),
                                            max_items: Some(2),
                                            ..SchemaSpec::EMPTY
                                        },
                                    },
                                    FieldSpec {
                                        name: "meter_frame",
                                        schema: SchemaSpec {
                                            ty: TypeSpec::One("integer"),
                                            description: Some(
                                                "Output frame metered (default: the shot's first frame).",
                                            ),
                                            minimum: Some(0.0),
                                            ..SchemaSpec::EMPTY
                                        },
                                    },
                                ],
                                additional_properties: AddlProps::Closed,
                                ..SchemaSpec::EMPTY
                            },
                        ],
                        ..SchemaSpec::EMPTY
                    },
                },
                FieldSpec {
                    name: "stage",
                    schema: SchemaSpec {
                        description: Some(
                            "Fill backdrop and floor: studio grey gradient or exterior sun; true = studio. Skipped when the job sets any stage field.",
                        ),
                        default: Some(ConstVal::Str("studio")),
                        one_of: &[
                            SchemaSpec {
                                ty: TypeSpec::One("boolean"),
                                ..SchemaSpec::EMPTY
                            },
                            SchemaSpec {
                                enum_vals: Some(&[
                                    ConstVal::Str("studio"),
                                    ConstVal::Str("exterior"),
                                ]),
                                ..SchemaSpec::EMPTY
                            },
                        ],
                        ..SchemaSpec::EMPTY
                    },
                },
            ],
            additional_properties: AddlProps::Closed,
            ..SchemaSpec::EMPTY
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_SHOT_GAZE: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "Gaze of an actor in shot.script (on for every such actor): eyes, head and chest share each target change. Not with look_at.",
    ),
    properties: &[
        FieldSpec {
            name: "aversion",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "Speakers of lines of 1.5 s or more look aside and down early in the line.",
                ),
                default: Some(ConstVal::Bool(true)),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "blink",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "Auto blinks via a blink/eye-close morph; false = none. Seeded intervals plus one per large gaze shift.",
                ),
                default: Some(ConstVal::Bool(true)),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "chest_max_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Largest chest yaw, degrees."),
                default: Some(ConstVal::Num(35.0)),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "eye_comfort_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Largest eye turn, degrees."),
                default: Some(ConstVal::Num(15.0)),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "eyes",
            schema: SchemaSpec {
                description: Some("auto: eyes lead when the rig has eye roles; none: head only."),
                default: Some(ConstVal::Str("auto")),
                enum_vals: Some(&[ConstVal::Str("auto"), ConstVal::Str("none")]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "head_align",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Fraction of the angle beyond eye_comfort_deg the head takes."),
                default: Some(ConstVal::Num(1.0)),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "head_comfort_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Head yaw before the chest joins, degrees."),
                default: Some(ConstVal::Num(40.0)),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "saccades",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some("Micro-saccades on a face target."),
                default: Some(ConstVal::Bool(true)),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "seed",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some("Seed of blinks and saccades; default a hash of the label."),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "torso_align",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Fraction of head yaw beyond head_comfort_deg the chest takes."),
                default: Some(ConstVal::Num(0.6)),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const FACET_SHOT_LOOK_AT: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "Gaze turn over chest/neck/head. With on_trigger the weight stays 0 until the trigger's first enter, then eases in over duration_s after delay_s (target defaults to the trigger pos).",
    ),
    properties: &[
        FieldSpec {
            name: "delay_s",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Seconds after on_trigger fires before the look starts turning. Only with on_trigger.",
                ),
                minimum: Some(0.0),
                x_time: Some("len:s"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "duration_s",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Seconds the look ramps to full weight (smoothstep). Only with on_trigger; default 0.35.",
                ),
                minimum: Some(0.0),
                x_time: Some("len:s"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "forward",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "The actor's front at rest, model space. Default: the body front (rig_roles.front, else the left/right labels, else the geometry).",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("number"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(3),
                max_items: Some(3),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "max_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Yaw limit (deg) of the look; also the default pitch limit, capped at 60. Default 75.",
                ),
                minimum: Some(0.0),
                maximum: Some(180.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "max_pitch_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Limit of the pitch toward the target; default min(max_deg, 60).",
                ),
                minimum: Some(0.0),
                maximum: Some(180.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "mode",
            schema: SchemaSpec {
                title: Some("additive adds the turn; aim points the head"),
                description: Some(
                    "additive: the turn toward the target is added on top of the clip's own chest, neck and head rotation. aim: the head's rest-facing axis is turned onto the target from wherever the clip's head faces (the clip-edit look_at solve).",
                ),
                default: Some(ConstVal::Str("additive")),
                enum_vals: Some(&[ConstVal::Str("additive"), ConstVal::Str("aim")]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "on_trigger",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Trigger id; the look starts when it fires, plus delay_s. Without target fields, looks at the trigger point.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "target",
            schema: SchemaSpec {
                description: Some(
                    "World point. Or a bind {actor, bone, offset, space, at}: see $defs/bind.",
                ),
                one_of: &[
                    SchemaSpec {
                        ty: TypeSpec::One("array"),
                        items: Some(&SchemaSpec {
                            ty: TypeSpec::One("number"),
                            ..SchemaSpec::EMPTY
                        }),
                        min_items: Some(3),
                        max_items: Some(3),
                        ..SchemaSpec::EMPTY
                    },
                    SchemaSpec {
                        ref_name: Some("bind"),
                        ..SchemaSpec::EMPTY
                    },
                ],
                x_pos: true,
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "target_actor",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Actor label to look at; its target_bone, else its placement origin.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "target_bone",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                title: Some("Bone of target_actor, else own bone or role"),
                description: Some(
                    "With target_actor, a bone of that actor; without it, a bone or role name of this actor's own rig.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "target_offset",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                title: Some("Offset added to the look target"),
                description: Some(
                    "Added to target; with target_actor, a point in target_bone's local frame (actor-local without bone) before the actor placement.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("number"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(3),
                max_items: Some(3),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "weight",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Blend of the look turn; 0 = none, 1 = full (default)."),
                minimum: Some(0.0),
                maximum: Some(1.0),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const FACET_SHOT_SIZE: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("string"),
    enum_vals: Some(&[
        ConstVal::Str("extreme_closeup"),
        ConstVal::Str("closeup"),
        ConstVal::Str("medium"),
        ConstVal::Str("full"),
        ConstVal::Str("wide"),
        ConstVal::Str("low_angle_hero"),
        ConstVal::Str("over_shoulder"),
        ConstVal::Str("first_person"),
    ]),
    ..SchemaSpec::EMPTY
};

pub const FACET_SHOT_STAGE: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "Place this actor relative to another (no world coordinates): sets its floor position and yaw. Not with offset or rot_deg.",
    ),
    required: &["from"],
    properties: &[
        FieldSpec {
            name: "bearing_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Direction from `from`'s facing, degrees; + turns +Z toward +X."),
                default: Some(ConstVal::Num(0.0)),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "behind",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                title: Some("Stand behind this actor, gap_m past its far side"),
                description: Some(
                    "Actor label to stand behind: on the ray from `from` through its rest-bounds centre, at least gap_m past its far face; bearing_deg is not used.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "dist",
            schema: SchemaSpec {
                title: Some("Floor distance from `from`: proxemic name or m"),
                description: Some(
                    "Pelvis-to-pelvis floor distance from `from`: a proxemic name (intimate 0.3, personal 0.8, social 2.4, public 5.6 metres) or metres.",
                ),
                default: Some(ConstVal::Str("social")),
                one_of: &[
                    SchemaSpec {
                        enum_vals: Some(&[
                            ConstVal::Str("intimate"),
                            ConstVal::Str("personal"),
                            ConstVal::Str("social"),
                            ConstVal::Str("public"),
                        ]),
                        ..SchemaSpec::EMPTY
                    },
                    SchemaSpec {
                        ty: TypeSpec::One("number"),
                        minimum: Some(0.0),
                        ..SchemaSpec::EMPTY
                    },
                ],
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "face",
            schema: SchemaSpec {
                title: Some("Face toward an actor, or yaw deg off from's facing"),
                description: Some(
                    "Facing: an actor label (default `from`), or degrees relative to `from`'s facing (0 = same, 180 = opposite).",
                ),
                one_of: &[
                    SchemaSpec {
                        ty: TypeSpec::One("string"),
                        ..SchemaSpec::EMPTY
                    },
                    SchemaSpec {
                        ty: TypeSpec::One("number"),
                        ..SchemaSpec::EMPTY
                    },
                ],
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "from",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("Actor label measured from."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "gap_m",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("behind: clearance past the far face, metres."),
                default: Some(ConstVal::Num(0.6)),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const FACET_SHOT_VECTOR: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("array"),
    items: Some(&SchemaSpec {
        ty: TypeSpec::One("number"),
        ..SchemaSpec::EMPTY
    }),
    min_items: Some(3),
    max_items: Some(3),
    ..SchemaSpec::EMPTY
};

pub const FACET_SOLVE_6DOF_REPORT: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some("motion_6dof / clip-edit solve_6dof outcome."),
    properties: &[
        FieldSpec {
            name: "actor",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("shot motion_6dof_report only."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "arc_qa",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some("Arc QA of the solved path at the report fps."),
                properties: &[
                    FieldSpec {
                        name: "active_frames",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("integer"),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "active_window_frames",
                        schema: SchemaSpec {
                            ty: TypeSpec::Many(&["array", "null"]),
                            items: Some(&SchemaSpec {
                                ty: TypeSpec::One("integer"),
                                ..SchemaSpec::EMPTY
                            }),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "anticipation_spacing_m",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "kink_count",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("integer"),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "kink_frames",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("array"),
                            items: Some(&SchemaSpec {
                                ty: TypeSpec::One("object"),
                                properties: &[
                                    FieldSpec {
                                        name: "curvature",
                                        schema: SchemaSpec {
                                            ty: TypeSpec::One("number"),
                                            ..SchemaSpec::EMPTY
                                        },
                                    },
                                    FieldSpec {
                                        name: "frame",
                                        schema: SchemaSpec {
                                            ty: TypeSpec::One("integer"),
                                            minimum: Some(0.0),
                                            ..SchemaSpec::EMPTY
                                        },
                                    },
                                    FieldSpec {
                                        name: "time_s",
                                        schema: SchemaSpec {
                                            ty: TypeSpec::One("number"),
                                            ..SchemaSpec::EMPTY
                                        },
                                    },
                                    FieldSpec {
                                        name: "torsion_deg",
                                        schema: SchemaSpec {
                                            ty: TypeSpec::One("number"),
                                            ..SchemaSpec::EMPTY
                                        },
                                    },
                                    FieldSpec {
                                        name: "turn_deg",
                                        schema: SchemaSpec {
                                            ty: TypeSpec::One("number"),
                                            ..SchemaSpec::EMPTY
                                        },
                                    },
                                ],
                                ..SchemaSpec::EMPTY
                            }),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "mean_torsion_deg",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "median_curvature",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "median_spacing_m",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "peak_curvature",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "peak_spacing_m",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "peak_to_median_spacing",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "planarity_ratio",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "planarity_rms_m",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "plane_normal",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("array"),
                            items: Some(&SchemaSpec {
                                ty: TypeSpec::One("number"),
                                ..SchemaSpec::EMPTY
                            }),
                            min_items: Some(3),
                            max_items: Some(3),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "recovery_spacing_m",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "robotic_linear",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("boolean"),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "total_arc_m",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "uniformity_index",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            ..SchemaSpec::EMPTY
                        },
                    },
                ],
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "bodies",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                items: Some(&SchemaSpec {
                    ref_name: Some("solver_body_pass"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "duration_s",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "final_pos",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some("Solve-frame position at the end (without the actor offset)."),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("number"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(3),
                max_items: Some(3),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "final_speed_m_s",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "initial_speed_m_s",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "kind",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "liftoff_frame",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "liftoff_s",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "max_speed_m_s",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "peak_g",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "peak_heat_flux",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Sutton-Graves heat flux peak (W/m^2)."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "substeps",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "touchdown_frame",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "touchdown_s",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_SOLVER_6DOF: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "Omnidirectional 6-DOF rigid-body, aerodynamic, orbital, and runway physics solver, integrated by RK4 at fixed 1/120 s ticks with internal substeps for stiff aerodynamics or fast rotation. The last tick ends at duration_s. Only flight_6dof accepts dt_s. A run whose state becomes non-finite (an orbit period below about 0.02 s, a force past f64 range) is refused with the time it diverged. As shot motion_6dof it drives the actor like flight_6dof: world = translate(actor offset) * solve(t) * scale(actor scale); the actor rot_deg is the initial attitude (same as rot_deg here; give it once), so world fields stay world axes and the actor offset only translates the whole solve. As clip-edit solve_6dof it drives one bone. A field the chosen kind does not read is an error. Its report (shot motion_6dof_report[], clip-edit solve_6dof_report) carries bodies[] (min_altitude_m, impact_t_s per gravity body); a track that goes below a gravity body's surface adds a line to the result warnings, since no surface stops it there.",
    ),
    properties: &[
        FieldSpec {
            name: "aero",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "Lift, drag, side force and aero torques. Default on for runway_takeoff, glideslope_landing, reentry; a given block is on unless enabled is false.",
                ),
                properties: &[
                    FieldSpec {
                        name: "cd0",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Zero-lift drag coefficient. Omitted = 0.42 for reentry, else 0.032.",
                            ),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "cl0",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Lift coefficient at zero angle of attack. Omitted = 0.18.",
                            ),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "cl_alpha",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Lift slope per rad of angle of attack. CL = cl0 + cl_alpha * alpha. Omitted = 4.6.",
                            ),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "cm_alpha",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Pitch moment per rad of angle of attack (x q*S). Omitted = 0 = none.",
                            ),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "cn_beta",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Yaw moment per rad of sideslip (x q*S), about body up. Omitted = 0 = none.",
                            ),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "cy_beta",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Side-force slope per rad of sideslip, opposing the slip. Omitted = 1.2.",
                            ),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "damp_rate",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("array"),
                            description: Some(
                                "Aero rate damping per body axis, N*m per rad/s. Scaled by rho/rho0 and speed/60 m/s (each <= 2). Omitted = 0.6 x inertia.",
                            ),
                            items: Some(&SchemaSpec {
                                ty: TypeSpec::One("number"),
                                ..SchemaSpec::EMPTY
                            }),
                            min_items: Some(3),
                            max_items: Some(3),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "enabled",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("boolean"),
                            description: Some(
                                "Aero on/off; off = zero air density, bodies' atmospheres too. Omitted in a given aero block = true.",
                            ),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "k_ind",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Induced-drag factor: CD = cd0 + k_ind * CL^2. Omitted = 0.055.",
                            ),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "rho0",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Air density (kg/m^3) at ground_y, or y = 0 without ground. Falls as exp(-height / scale_height); 0 with gravity_bodies and no ground_y. Omitted = 1.225.",
                            ),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "scale_height",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Air density e-folding height (m) above ground_y or y = 0. Omitted = 8500.",
                            ),
                            exclusive_minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "stall_deg",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Angle-of-attack clamp (deg) for lift; no post-stall drop. Omitted = 42.",
                            ),
                            minimum: Some(1.0),
                            maximum: Some(90.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "wind",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("array"),
                            description: Some("World wind velocity (m/s)."),
                            items: Some(&SchemaSpec {
                                ty: TypeSpec::One("number"),
                                ..SchemaSpec::EMPTY
                            }),
                            min_items: Some(3),
                            max_items: Some(3),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "wing_area",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Reference area (m^2) scaling all aero forces and torques. Omitted = 68.",
                            ),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                ],
                additional_properties: AddlProps::Closed,
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "alpha_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Nose angle (deg) above the velocity"),
                description: Some(
                    "Angle of attack (deg): velocity_alpha pitches the nose this far above the velocity, toward the body up (reentry with retrograde: above the reversed velocity). Read by free_6dof, orbital, reentry.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "approach_alpha_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "glideslope_landing: angle of attack on the approach. Omitted = 4.5.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "approach_speed_m_s",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "glideslope_landing: start speed on the glideslope. Sets start distance. Omitted = 48.",
                ),
                exclusive_minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "attitude_mode",
            schema: SchemaSpec {
                title: Some("What the attitude PD aims the nose at"),
                description: Some(
                    "free_6dof and orbital: attitude before the first command, which commands keep until they name another (orbital default prograde, free_6dof default free). The nose (forward_axis) aims along the velocity (prograde), against it (retrograde), alpha_deg above it (velocity_alpha), away from gravity_bodies[0] or the orbital central body, +Y without one (radial), along radial x velocity, the orbit normal (normal), at yaw_deg/pitch_deg (horizon; world-level: +Y up and yaw about world +Y even near a gravity body) or along target_dir (target_dir); hold damps the rotation and keeps the attitude it settles at; free applies no control torque. The body up leans away from gravity_bodies[0] (+Y without one) and bank_deg rolls about the nose; a nose along that up (radial) turns onto its aim by the shortest arc, keeping the roll. Under 0.01 m/s (the velocity modes), with the velocity along the radial (normal) or a zero target_dir the mode has no aim and holds. The PD (kp_att, kd_att) follows the aim's own turn rate, so a turning aim (orbit, curved path) is tracked without lag.",
                ),
                enum_vals: Some(&[
                    ConstVal::Str("free"),
                    ConstVal::Str("hold"),
                    ConstVal::Str("prograde"),
                    ConstVal::Str("retrograde"),
                    ConstVal::Str("velocity_alpha"),
                    ConstVal::Str("radial"),
                    ConstVal::Str("normal"),
                    ConstVal::Str("horizon"),
                    ConstVal::Str("target_dir"),
                ]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "bank_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Bank (deg) about the nose. Read by free_6dof, orbital, runway_takeoff, reentry.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "body_pos",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "orbital: central body position (m), world axes. Omitted = origin; not with gravity_bodies.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("number"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(3),
                max_items: Some(3),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "body_radius",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "orbital: central body surface radius (m). Impact check and gravity floor (radius/2). Omitted = 36.",
                ),
                exclusive_minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "bone",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("clip-edit solve_6dof only: bone to drive (default root)."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "burn_rate",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Propellant flow (kg/s) at |throttle| 1; thrust stops once mass reaches dry_mass. 0 = constant mass.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "c_gear",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Gear damping, N per m/s of vertical speed. Omitted = 28.8 x mass.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "climb_alpha_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "runway_takeoff: angle of attack held in the climb. Omitted = 14.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "commands",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "free_6dof and orbital only. Keys sorted by t (s from t0). A key changes only the fields it names; omitted fields keep the previous key's value (the first key starts from the top-level attitude_mode, target_dir, yaw_deg, bank_deg, alpha_deg). Numbers and vectors ease (smoothstep) between keys; attitude_mode and on_ground_align switch at the key's t. The first key's values also apply before its t.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    required: &["t"],
                    properties: &[
                        FieldSpec {
                            name: "alpha_deg",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some(
                                    "velocity_alpha: nose angle (deg) above the velocity, toward up.",
                                ),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "attitude_mode",
                            schema: SchemaSpec {
                                description: Some("The top-level attitude_mode modes."),
                                enum_vals: Some(&[
                                    ConstVal::Str("free"),
                                    ConstVal::Str("hold"),
                                    ConstVal::Str("prograde"),
                                    ConstVal::Str("retrograde"),
                                    ConstVal::Str("velocity_alpha"),
                                    ConstVal::Str("radial"),
                                    ConstVal::Str("normal"),
                                    ConstVal::Str("horizon"),
                                    ConstVal::Str("target_dir"),
                                ]),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "bank_deg",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some(
                                    "Roll (deg) about the nose from the up reference. Up = away from gravity_bodies[0], else +Y.",
                                ),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "brake",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                title: Some("Ground brake fraction: friction, drag, lift dump"),
                                description: Some(
                                    "Fraction of full braking, on the ground only: rolling friction mu_roll + brake x mu_brake, cd + 0.18 x brake, and above 0.1 lift x (1 - 0.85 x brake).",
                                ),
                                minimum: Some(0.0),
                                maximum: Some(1.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "force_local",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                description: Some("Force (N) in body axes."),
                                items: Some(&SchemaSpec {
                                    ty: TypeSpec::One("number"),
                                    ..SchemaSpec::EMPTY
                                }),
                                min_items: Some(3),
                                max_items: Some(3),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "force_world",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                description: Some("Force (N) in world axes."),
                                items: Some(&SchemaSpec {
                                    ty: TypeSpec::One("number"),
                                    ..SchemaSpec::EMPTY
                                }),
                                min_items: Some(3),
                                max_items: Some(3),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "on_ground_align",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("boolean"),
                                description: Some(
                                    "horizon mode on the ground: negative pitch_deg is raised to 0. Switches at the key's t.",
                                ),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "pitch_deg",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some(
                                    "horizon: nose angle (deg) above the horizontal.",
                                ),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "t",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some("Key time, s after t0; keys must not decrease."),
                                minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "target_dir",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                title: Some("World nose aim; slerps between keys"),
                                description: Some(
                                    "World direction the nose (forward_axis) aims in attitude_mode target_dir; between keys it turns along the great circle.",
                                ),
                                items: Some(&SchemaSpec {
                                    ty: TypeSpec::One("number"),
                                    ..SchemaSpec::EMPTY
                                }),
                                min_items: Some(3),
                                max_items: Some(3),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "throttle",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                title: Some("Thrust fraction of max_thrust_n; <0 = reverse"),
                                description: Some(
                                    "Multiplier of max_thrust_n along the nose; negative = reverse thrust, which with ground_y set is scaled by clamp(forward ground speed / 3 m/s, 0, 1). Propellant flow is burn_rate x |throttle|.",
                                ),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "torque_local",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                description: Some("Torque (N*m) in body axes."),
                                items: Some(&SchemaSpec {
                                    ty: TypeSpec::One("number"),
                                    ..SchemaSpec::EMPTY
                                }),
                                min_items: Some(3),
                                max_items: Some(3),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "yaw_deg",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some(
                                    "horizon: target heading (deg), as the top-level yaw_deg.",
                                ),
                                ..SchemaSpec::EMPTY
                            },
                        },
                    ],
                    additional_properties: AddlProps::Closed,
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "dry_mass",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Empty mass (kg); with burn_rate > 0 thrust stops at it. Omitted = 0.65 x mass.",
                ),
                exclusive_minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "duration_s",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Solve length (s). The working-memory budget (--mem-mb) covers 88 B per stored 120 Hz sample and 40 B per extra orientation for fast turns or rapid changes in angular velocity.",
                ),
                exclusive_minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "eccentricity",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "orbital: eccentricity of the start orbit. With pos and vel omitted the body starts at periapsis orbit_radius with speed sqrt(mu (1 + e) / orbit_radius). e >= 1 (an open orbit) needs mu or gravity_bodies; mu from orbit_period_s or duration_s (that period, semi-major axis orbit_radius / (1 - e)) needs e < 1.",
                ),
                default: Some(ConstVal::Num(0.0)),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "entry_angle_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "reentry: start flight-path angle below horizontal. Omitted = 14.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "entry_speed_m_s",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("reentry: start speed when vel is omitted. Omitted = 280."),
                exclusive_minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "flare_alpha_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "glideslope_landing: angle of attack in the flare. Omitted = 11.5.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "flare_height_m",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "glideslope_landing: height above touchdown to start the flare. Omitted = 8.5.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "forward_axis",
            schema: SchemaSpec {
                description: Some(
                    "Body nose and thrust axis. Default -z (flight_6dof defaults to +y).",
                ),
                enum_vals: Some(&[
                    ConstVal::Str("-z"),
                    ConstVal::Str("+z"),
                    ConstVal::Str("z"),
                    ConstVal::Str("+x"),
                    ConstVal::Str("x"),
                    ConstVal::Str("-x"),
                    ConstVal::Str("+y"),
                    ConstVal::Str("y"),
                    ConstVal::Str("-y"),
                ]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "gear_height",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Gear length (m): origin height above ground at contact. Omitted = 0.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "glideslope_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "glideslope_landing: descent angle below horizontal. Sets start height and velocity. Omitted = 6.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "gravity",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Uniform world gravity (m/s^2). Default: [0,-9.80665,0] for runway_takeoff and glideslope_landing, [0,-3.5,0] for reentry without gravity_bodies, [0,0,0] for free_6dof, orbital and reentry with gravity_bodies. flight_6dof defaults to [0,0,0].",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("number"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(3),
                max_items: Some(3),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "gravity_bodies",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Point-mass gravity sources, each with optional atmosphere. [0] is the orbital central body and sets the body-up / radial direction.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    properties: &[
                        FieldSpec {
                            name: "atmo_height",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some(
                                    "Atmosphere extent (m); air counts up to 4x this altitude. 0 = none. Needs rho0 > 0 and aero enabled.",
                                ),
                                minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "mu",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some(
                                    "G*M in m^3/s^2; 0 = no pull. Omitted = 0; orbital uses gravity_bodies[0].mu as its mu.",
                                ),
                                minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "pos",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                description: Some("World position (m)."),
                                items: Some(&SchemaSpec {
                                    ty: TypeSpec::One("number"),
                                    ..SchemaSpec::EMPTY
                                }),
                                min_items: Some(3),
                                max_items: Some(3),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "radius",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                title: Some("Surface radius (m): impact and gravity floor"),
                                description: Some(
                                    "Surface radius (m): the gravity distance is floored at radius/2, and a track below it is reported as an impact (warning). flight_6dof.bodies[] name it radius_m (default 0, not in gravity) and the position position.",
                                ),
                                default: Some(ConstVal::Num(10.0)),
                                exclusive_minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "rho0",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some(
                                    "Surface air density (kg/m^3) of this body; 0 = no atmosphere. Falls as exp(-altitude / scale_height); needs atmo_height > 0 and aero enabled.",
                                ),
                                minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "scale_height",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some(
                                    "Atmosphere e-folding height (m); larger = air reaches higher. Omitted = 500.",
                                ),
                                exclusive_minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                    ],
                    additional_properties: AddlProps::Closed,
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "ground_y",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "World Y (m) of the ground plane for gear contact. Omitted = 0 for runway_takeoff, glideslope_landing; else no ground.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "inclination_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "orbital: start orbit plane tilt (deg) about world X. 0 = XZ plane; used when pos and vel are omitted.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "inertia",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Principal inertia (kg*m^2) about body x, y, z. Omitted = mass x [18, 42, 32]; scales default kp_att, kd_att, max_torque, aero.damp_rate.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("number"),
                    exclusive_minimum: Some(0.0),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(3),
                max_items: Some(3),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "k_gear",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Gear spring stiffness, N per m of ground penetration. Omitted = 256 x mass.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "kd_att",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Attitude PD rate damping per body axis, N*m per rad/s. Omitted = inertia x [7, 6.5, 7]; damps rate relative to the aim's own turn.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("number"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(3),
                max_items: Some(3),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "kind",
            schema: SchemaSpec {
                description: Some(
                    "free_6dof: commands drive everything (default). orbital: orbit around body_pos or gravity_bodies[0], attitude from the top-level fields plus optional commands. runway_takeoff, glideslope_landing, reentry: built-in command programs; they take no commands (reentry with retrograde flies heat shield first).",
                ),
                enum_vals: Some(&[
                    ConstVal::Str("free_6dof"),
                    ConstVal::Str("orbital"),
                    ConstVal::Str("runway_takeoff"),
                    ConstVal::Str("glideslope_landing"),
                    ConstVal::Str("reentry"),
                ]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "kp_att",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Attitude PD stiffness per body axis, N*m per rad of error. Omitted = inertia x [14, 12, 14].",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("number"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(3),
                max_items: Some(3),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "mass",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Start mass (kg), propellant included. Omitted = 10000; scales default dry_mass, inertia, max_thrust_n, k_gear, c_gear.",
                ),
                exclusive_minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "max_thrust_n",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Thrust (N) along the nose at throttle 1. Omitted = twr * mass * 9.80665; give this or twr, not both.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "max_torque",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Per-axis cap (N*m) on attitude PD torque; lower = slower turns. Omitted = 18 x inertia.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("number"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(3),
                max_items: Some(3),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "mode",
            schema: SchemaSpec {
                description: Some("clip-edit solve_6dof only: replace or compose the bone's pose."),
                enum_vals: Some(&[ConstVal::Str("replace"), ConstVal::Str("compose")]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "mu",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "orbital: central body G*M (m^3/s^2); replaces orbit_period_s. Not with gravity_bodies.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "mu_brake",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Friction added at full brake: mu_roll + brake * mu_brake. Omitted = 0.95.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "mu_lat",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Sideways tyre friction coefficient vs lateral slide. Omitted = 1.8.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "mu_roll",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Rolling friction coefficient (x gear normal force). Omitted = 0.025.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "omega_deg_s",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some("Initial angular velocity (deg/s) about the body axes."),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("number"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(3),
                max_items: Some(3),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "orbit_period_s",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "orbital: orbit period (s) the derived mu gives. Omitted = duration_s; not with mu or gravity_bodies.",
                ),
                exclusive_minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "orbit_radius",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "orbital: start (periapsis) distance (m) from the body center. Places the body when pos and vel are omitted; sets mu from orbit_period_s. Omitted = 47.",
                ),
                exclusive_minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "pos",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Start position (m), world axes; as motion_6dof the actor offset is added.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("number"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(3),
                max_items: Some(3),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "retrograde",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                title: Some("Reverse orbit; reentry: heat shield first"),
                description: Some(
                    "orbital: orbit the other way (the start velocity is reversed); the attitude still follows attitude_mode. reentry: fly heat shield first, the program's nose alpha_deg above the reversed velocity (180 - alpha_deg off it) instead of above the velocity.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "rot_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                title: Some("Initial attitude (Euler deg, Z*Y*X)"),
                description: Some(
                    "Initial attitude, Euler degrees applied Z*Y*X like actor rot_deg (as motion_6dof the actor rot_deg fills this). Without it a preset kind starts at the attitude its first command aims at (orbital: prograde if that aims nowhere); free_6dof starts unrotated.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("number"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(3),
                max_items: Some(3),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "start_angle_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "orbital: start point angle on the orbit, from +X toward +Z. Used when pos and vel are omitted.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "t0",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Actor/clip time (s) the solve starts at"),
                description: Some(
                    "Actor (or clip) time in s the solve starts at, like beats[].t0; before it the actor holds the initial state, and commands[].t count from it. Same field as flight_6dof.t0.",
                ),
                default: Some(ConstVal::Num(0.0)),
                minimum: Some(0.0),
                x_time: Some("s:actor"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "target_dir",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                title: Some("World nose aim for target_dir mode"),
                description: Some(
                    "free_6dof and orbital: world direction the nose (forward_axis) aims in attitude_mode target_dir; default [0,0,-1].",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("number"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(3),
                max_items: Some(3),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "touchdown_pos",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "glideslope_landing: world point (m) the approach path ends at. Omitted = origin.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("number"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(3),
                max_items: Some(3),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "twr",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Thrust-to-weight: max_thrust_n = twr * mass * 9.80665. Omitted = 1.35; not with max_thrust_n.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "vel",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some("Start velocity (m/s), world."),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("number"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(3),
                max_items: Some(3),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "vr_m_s",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "runway_takeoff: rotate speed (m/s); higher = later pitch-up. Rotation time = vr_m_s / estimated accel, capped at 0.65 x duration_s. Omitted = 38.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "yaw_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Target heading (deg) about +Y; 0 = authored"),
                description: Some(
                    "Heading (deg): forward_axis flattened onto the horizontal (-Z for a +y/-y nose) turned about +Y like rot_deg's Y, so 0 keeps the authored heading (the default -z nose: 0 = -Z, 90 = -X). A target heading, not a turn rate: horizon mode turns the nose to it and holds it. The preset kinds' heading; free_6dof/orbital horizon-mode yaw.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const FACET_SOLVER_BODY_PASS: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "Closest pass of a 6-DOF track to one body, measured on every solver step segment. Times are on the solve's clock: t0 + solve time (the actor time in shot, clip time in clip-edit).",
    ),
    required: &[
        "body",
        "radius_m",
        "min_altitude_m",
        "min_altitude_t_s",
        "impact_t_s",
    ],
    properties: &[
        FieldSpec {
            name: "body",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                title: Some("Index of the body this pass row reports"),
                description: Some(
                    "Index into flight_6dof.bodies or motion_6dof.gravity_bodies (orbital without gravity_bodies: 0 = the body_pos / body_radius body).",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "impact_t_s",
            schema: SchemaSpec {
                ty: TypeSpec::Many(&["number", "null"]),
                description: Some("First time the track is below the surface (null: never)."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "min_altitude_m",
            schema: SchemaSpec {
                ty: TypeSpec::Many(&["number", "null"]),
                title: Some("Closest approach above the surface (m)"),
                description: Some(
                    "Least distance from the body's center minus radius_m; negative = the track went inside the body. null if the solve diverged.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "min_altitude_t_s",
            schema: SchemaSpec {
                ty: TypeSpec::Many(&["number", "null"]),
                description: Some("Actor time (s) of the closest approach: t0 + solve time."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "radius_m",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Body surface radius (m) the altitudes are measured from."),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const FACET_SPRING_CHAIN: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    properties: &[
        FieldSpec {
            name: "Bones",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Chain bones root to tip, parent-child order; each link swings. The first bone's parent is the anchor whose motion drives the springs.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("string"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(1),
                unique_items: true,
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "Drag",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Anchor velocity to tip offset gain (s)"),
                description: Some(
                    "Gain (s) from the anchor velocity (m/s) to the spring tip offset (m); WindMode gain only, see WindMode.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "Hz",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Link spring frequency, Hz (implicit 120 Hz step)"),
                description: Some(
                    "Spring frequency (Hz) of every link, stepped implicitly (backward Euler, 1/120 s steps), which no frequency, damping or gain makes diverge.",
                ),
                minimum: Some(0.01),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "Inertia",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Kick from anchor velocity change, per link"),
                description: Some(
                    "Multiplier (times 1 + 0.28 per link) on the anchor velocity change of each step, which the spring velocity takes in the opposite direction.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "LeafLen",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Tip lever of the last link along its bone Y, model units. Also caps link i offset at LeafLen x (1.8 + 0.4 i); default 0.15.",
                ),
                minimum: Some(0.001),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "MaxBendDeg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Largest turn per link bone (deg); 180+ = no cap"),
                description: Some(
                    "Largest turn (deg) the spring gives a link's bone; a larger turn is held at it (bake_physics counts it in guards.bend_capped_bone_frames). 180 and above never hold.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "Seed",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some("Seed of the SwayAmp noise; other seeds give a different sway."),
                minimum: Some(0.0),
                maximum: Some(4294967295.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "SwayAmp",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Amplitude (m) of seeded noise added to each link's tip target. 0 = no idle sway.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "SwayRate",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Noise steps per second of the SwayAmp sway; higher = faster flutter. Default 0.75.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "WindDrag",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Wind to spring tip offset gain (s)"),
                description: Some(
                    "Gain (s) from wind to the spring tip offset (m); with WindMode relative_air also from the anchor velocity. See WindMode.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "WindMode",
            schema: SchemaSpec {
                title: Some("How wind and anchor motion set tip offsets"),
                description: Some(
                    "How wind and anchor motion set each link's spring tip offset (m) every 120 Hz step, before the 1 + 0.25 per link factor and the SwayAmp noise; v is the anchor velocity (m/s, capped at 18). gain: wind x WindDrag - v x Drag; wind is a vector scaled by its own coefficient, so a wind w and an anchor moving at -w give the same offset only when WindDrag = Drag. relative_air: (wind - v) x WindDrag, wind is the air velocity (m/s); Drag is not read and giving it is an error.",
                ),
                default: Some(ConstVal::Str("gain")),
                enum_vals: Some(&[ConstVal::Str("gain"), ConstVal::Str("relative_air")]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "Zeta",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Damping ratio of each link spring; higher = less bounce. Default 0.22.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "bones",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some("Alias of Bones."),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("string"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(1),
                unique_items: true,
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "drag",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Alias of Drag; giving both is an error."),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "hz",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Alias of Hz; giving both is an error."),
                minimum: Some(0.01),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "inertia",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Alias of Inertia; giving both is an error."),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "leaf_len",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Alias of LeafLen (spring lever, model units)"),
                description: Some(
                    "Alias of LeafLen: spring lever length of each chain link along its bone Y axis, model units; default 0.15. Giving both is an error.",
                ),
                minimum: Some(0.001),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "max_bend_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Alias of MaxBendDeg; giving both is an error."),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "seed",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some("Alias of Seed; giving both is an error."),
                minimum: Some(0.0),
                maximum: Some(4294967295.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "sway_amp",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Alias of SwayAmp; giving both is an error."),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "sway_rate",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Alias of SwayRate; giving both is an error."),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "wind_drag",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Alias of WindDrag; giving both is an error."),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "wind_mode",
            schema: SchemaSpec {
                description: Some("Alias of WindMode; giving both is an error."),
                default: Some(ConstVal::Str("gain")),
                enum_vals: Some(&[ConstVal::Str("gain"), ConstVal::Str("relative_air")]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "zeta",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Alias of Zeta; giving both is an error."),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    one_of: &[
        SchemaSpec {
            required: &["Bones"],
            ..SchemaSpec::EMPTY
        },
        SchemaSpec {
            required: &["bones"],
            ..SchemaSpec::EMPTY
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_TRACK_2D_DOC: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "2D track document, the shape of a .json track file: joints maps each joint name to one [u, v] or [u, v, confidence] (pixels) per frame, null where the joint is not seen.",
    ),
    required: &["joints"],
    properties: &[
        FieldSpec {
            name: "fps",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("frame rate of the track; views of one job must agree"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "frames",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some("Not read; only type-checked."),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "joints",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "Per-joint pixel points per frame, [u, v] or [u, v, conf]; null = unseen.",
                ),
                additional_properties: AddlProps::Schema(&SchemaSpec {
                    ty: TypeSpec::One("array"),
                    items: Some(&SchemaSpec {
                        ty: TypeSpec::Many(&["array", "null"]),
                        items: Some(&SchemaSpec {
                            ty: TypeSpec::One("number"),
                            ..SchemaSpec::EMPTY
                        }),
                        min_items: Some(2),
                        max_items: Some(3),
                        ..SchemaSpec::EMPTY
                    }),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "meters_per_unit",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Not read; only type-checked."),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_VFX_TRIGGER: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    required: &["kind"],
    properties: &[
        FieldSpec {
            name: "actor",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                title: Some("Actor the trigger samples"),
                description: Some(
                    "Actor index (the top-level model, when set, is 0, then actors[] in order); default the actor of the effect it triggers.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "bone",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Bone the trigger samples (contact, speed, event point). Default: the effect's own bone (attach bone, trail tip), if any.",
                ),
                min_length: Some(1),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "bones",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "on_contact: contact bones; omitted: bone, else feet (else hands).",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("string"),
                    min_length: Some(1),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(1),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "cooldown_s",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "on_contact: minimum output seconds between two fires of one bone.",
                ),
                minimum: Some(0.0),
                x_time: Some("len:s"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "edge",
            schema: SchemaSpec {
                description: Some(
                    "on_contact: enter fires at touchdown; stay re-fires during contact. Fires of one bone stay cooldown_s apart.",
                ),
                enum_vals: Some(&[ConstVal::Str("enter"), ConstVal::Str("stay")]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "frames",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                title: Some("at_frames: output frames that fire"),
                description: Some(
                    "at_frames: shot-absolute output frames at which the trigger fires, each active for that frame only; an event at the bone and offset when bone is set.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("integer"),
                    minimum: Some(0.0),
                    x_time: Some("f:output"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(1),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "ground",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "on_contact: ground Y in metres, world; default per bone as in height.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "height",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("on_contact: max bone height above ground, m"),
                description: Some(
                    "on_contact: maximum bone height in metres above ground (the trigger's ground, else that bone's 5th-percentile world Y over output frames 0 through the last rendered frame, whatever the start frame), default 0.045. The ground used is in result vfx_triggers[].ground.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "hysteresis",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("bone_speed_above: off speed factor"),
                description: Some(
                    "bone_speed_above: the trigger turns off below threshold x hysteresis, default 0.85.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "index",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some(
                    "on_hitstop: fire only for the hitstop at this index; omitted = every hitstop.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "kind",
            schema: SchemaSpec {
                description: Some(
                    "Fire source: ground contact, hitstop, fast bone, or listed frames. on_contact needs low bone speed; bone_speed_above uses threshold.",
                ),
                enum_vals: Some(&[
                    ConstVal::Str("on_contact"),
                    ConstVal::Str("on_hitstop"),
                    ConstVal::Str("bone_speed_above"),
                    ConstVal::Str("at_frames"),
                ]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "min_frames",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some(
                    "bone_speed_above: shortest active run, output frames; shorter runs never fire.",
                ),
                minimum: Some(1.0),
                maximum: Some(120.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "offset",
            schema: SchemaSpec {
                description: Some(
                    "Point in the trigger bone's local frame (actor-local without bone).",
                ),
                ref_name: Some("shot_vector"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "offset_frames",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some(
                    "on_hitstop: output frames added to each hitstop start and end; < 0 = earlier.",
                ),
                x_time: Some("len:f"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "speed",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "on_contact: maximum bone speed in m/s that still counts as contact, default 1.2.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "threshold",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("bone_speed_above: on speed, m/s"),
                description: Some(
                    "bone_speed_above: speed in m/s (world metres per actor second, between consecutive output frames) at or above which the trigger turns on. The bone's peak is in result vfx_triggers[].peak_speed.",
                ),
                exclusive_minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const FACET_VIEWS_2D: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "Inline views manifest: camera panel (view) name -> its 2D track, a .npz or .json track file path or an inline track document. The same map a views .json file holds; paths in that file resolve against the file's folder.",
    ),
    additional_properties: AddlProps::Schema(&SchemaSpec {
        one_of: &[
            SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("path to a .npz or .json 2D track file"),
                ..SchemaSpec::EMPTY
            },
            SchemaSpec {
                ref_name: Some("track_2d_doc"),
                ..SchemaSpec::EMPTY
            },
        ],
        ..SchemaSpec::EMPTY
    }),
    ..SchemaSpec::EMPTY
};

pub const FACET_WEAPON_TIP_MARKER: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    required: &["bone"],
    properties: &[
        FieldSpec {
            name: "actor",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                title: Some("Actor index carrying the tip bone"),
                description: Some(
                    "Actor index: the top-level model (when set) is 0, then actors[] in order; default 0.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "bone",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Bone carrying the tip point that framing checks keep on screen.",
                ),
                min_length: Some(1),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "label",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("Name the tip is reported under. Default: the bone name."),
                min_length: Some(1),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "offset",
            schema: SchemaSpec {
                description: Some("Point in the bone's local frame (actor-local without bone)."),
                ref_name: Some("shot_vector"),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub static FACETS: &[FacetSpec] = &[
    FacetSpec {
        name: "auto_value",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_AUTO_VALUE,
    },
    FacetSpec {
        name: "bind",
        domain: None,
        schema: FACET_BIND,
    },
    FacetSpec {
        name: "body_report",
        domain: Some(DomainId::Rigging),
        schema: super::rigging::FACET_BODY_REPORT,
    },
    FacetSpec {
        name: "bounds_clamp",
        domain: None,
        schema: FACET_BOUNDS_CLAMP,
    },
    FacetSpec {
        name: "camera_dolly_zoom",
        domain: None,
        schema: FACET_CAMERA_DOLLY_ZOOM,
    },
    FacetSpec {
        name: "camera_handheld_drift",
        domain: None,
        schema: FACET_CAMERA_HANDHELD_DRIFT,
    },
    FacetSpec {
        name: "camera_keys_list",
        domain: None,
        schema: FACET_CAMERA_KEYS_LIST,
    },
    FacetSpec {
        name: "camera_move",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_CAMERA_MOVE,
    },
    FacetSpec {
        name: "camera_orbit_arc",
        domain: None,
        schema: FACET_CAMERA_ORBIT_ARC,
    },
    FacetSpec {
        name: "camera_rig",
        domain: None,
        schema: FACET_CAMERA_RIG,
    },
    FacetSpec {
        name: "cameras_doc",
        domain: Some(DomainId::Motion),
        schema: super::motion::FACET_CAMERAS_DOC,
    },
    FacetSpec {
        name: "cloth_check",
        domain: Some(DomainId::Pipeline),
        schema: super::pipeline::FACET_CLOTH_CHECK,
    },
    FacetSpec {
        name: "cloth_sway",
        domain: None,
        schema: FACET_CLOTH_SWAY,
    },
    FacetSpec {
        name: "color_linear",
        domain: None,
        schema: FACET_COLOR_LINEAR,
    },
    FacetSpec {
        name: "color_srgb255",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_COLOR_SRGB255,
    },
    FacetSpec {
        name: "color_tagged",
        domain: None,
        schema: FACET_COLOR_TAGGED,
    },
    FacetSpec {
        name: "contact_mask",
        domain: None,
        schema: FACET_CONTACT_MASK,
    },
    FacetSpec {
        name: "contacts_doc",
        domain: None,
        schema: FACET_CONTACTS_DOC,
    },
    FacetSpec {
        name: "cost_report",
        domain: None,
        schema: FACET_COST_REPORT,
    },
    FacetSpec {
        name: "curve",
        domain: None,
        schema: FACET_CURVE,
    },
    FacetSpec {
        name: "custom_shader",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_CUSTOM_SHADER,
    },
    FacetSpec {
        name: "density_overrides",
        domain: None,
        schema: FACET_DENSITY_OVERRIDES,
    },
    FacetSpec {
        name: "direct_lips_entry",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_DIRECT_LIPS_ENTRY,
    },
    FacetSpec {
        name: "drape",
        domain: None,
        schema: FACET_DRAPE,
    },
    FacetSpec {
        name: "edit_event_audio",
        domain: Some(DomainId::Cinematic),
        schema: super::cinematic::FACET_EDIT_EVENT_AUDIO,
    },
    FacetSpec {
        name: "edit_event_sound",
        domain: Some(DomainId::Cinematic),
        schema: super::cinematic::FACET_EDIT_EVENT_SOUND,
    },
    FacetSpec {
        name: "edit_events_source",
        domain: Some(DomainId::Cinematic),
        schema: super::cinematic::FACET_EDIT_EVENTS_SOURCE,
    },
    FacetSpec {
        name: "film_aerial_fog",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_FILM_AERIAL_FOG,
    },
    FacetSpec {
        name: "film_atmosphere",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_FILM_ATMOSPHERE,
    },
    FacetSpec {
        name: "film_background",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_FILM_BACKGROUND,
    },
    FacetSpec {
        name: "film_bloom",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_FILM_BLOOM,
    },
    FacetSpec {
        name: "film_color",
        domain: None,
        schema: FACET_FILM_COLOR,
    },
    FacetSpec {
        name: "film_color_balance",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_FILM_COLOR_BALANCE,
    },
    FacetSpec {
        name: "film_dof",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_FILM_DOF,
    },
    FacetSpec {
        name: "film_fog",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_FILM_FOG,
    },
    FacetSpec {
        name: "film_god_rays",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_FILM_GOD_RAYS,
    },
    FacetSpec {
        name: "film_grain",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_FILM_GRAIN,
    },
    FacetSpec {
        name: "film_lens",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_FILM_LENS,
    },
    FacetSpec {
        name: "film_linear_rgb",
        domain: None,
        schema: FACET_FILM_LINEAR_RGB,
    },
    FacetSpec {
        name: "film_outline",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_FILM_OUTLINE,
    },
    FacetSpec {
        name: "film_vignette",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_FILM_VIGNETTE,
    },
    FacetSpec {
        name: "flight_6dof",
        domain: None,
        schema: FACET_FLIGHT_6DOF,
    },
    FacetSpec {
        name: "flight_6dof_report",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_FLIGHT_6DOF_REPORT,
    },
    FacetSpec {
        name: "grip_check",
        domain: Some(DomainId::Pipeline),
        schema: super::pipeline::FACET_GRIP_CHECK,
    },
    FacetSpec {
        name: "hitstops",
        domain: None,
        schema: FACET_HITSTOPS,
    },
    FacetSpec {
        name: "ik_report",
        domain: None,
        schema: FACET_IK_REPORT,
    },
    FacetSpec {
        name: "ik_target",
        domain: None,
        schema: FACET_IK_TARGET,
    },
    FacetSpec {
        name: "locomotion",
        domain: None,
        schema: FACET_LOCOMOTION,
    },
    FacetSpec {
        name: "locomotion_gait",
        domain: None,
        schema: FACET_LOCOMOTION_GAIT,
    },
    FacetSpec {
        name: "locomotion_report",
        domain: None,
        schema: FACET_LOCOMOTION_REPORT,
    },
    FacetSpec {
        name: "look_preset",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_LOOK_PRESET,
    },
    FacetSpec {
        name: "mapping",
        domain: None,
        schema: FACET_MAPPING,
    },
    FacetSpec {
        name: "marker",
        domain: None,
        schema: FACET_MARKER,
    },
    FacetSpec {
        name: "marks",
        domain: None,
        schema: FACET_MARKS,
    },
    FacetSpec {
        name: "marks_report",
        domain: None,
        schema: FACET_MARKS_REPORT,
    },
    FacetSpec {
        name: "mass_overrides_kg",
        domain: None,
        schema: FACET_MASS_OVERRIDES_KG,
    },
    FacetSpec {
        name: "mass_preset",
        domain: None,
        schema: FACET_MASS_PRESET,
    },
    FacetSpec {
        name: "material_key",
        domain: None,
        schema: FACET_MATERIAL_KEY,
    },
    FacetSpec {
        name: "material_key_grouped",
        domain: None,
        schema: FACET_MATERIAL_KEY_GROUPED,
    },
    FacetSpec {
        name: "material_keys",
        domain: None,
        schema: FACET_MATERIAL_KEYS,
    },
    FacetSpec {
        name: "material_override",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_MATERIAL_OVERRIDE,
    },
    FacetSpec {
        name: "material_preset",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_MATERIAL_PRESET,
    },
    FacetSpec {
        name: "mesh_health_report",
        domain: None,
        schema: FACET_MESH_HEALTH_REPORT,
    },
    FacetSpec {
        name: "mesh_sequence",
        domain: None,
        schema: FACET_MESH_SEQUENCE,
    },
    FacetSpec {
        name: "mg_animator",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_MG_ANIMATOR,
    },
    FacetSpec {
        name: "mg_boolean",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_MG_BOOLEAN,
    },
    FacetSpec {
        name: "mg_chart",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_MG_CHART,
    },
    FacetSpec {
        name: "mg_color",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_MG_COLOR,
    },
    FacetSpec {
        name: "mg_color_track",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_MG_COLOR_TRACK,
    },
    FacetSpec {
        name: "mg_component",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_MG_COMPONENT,
    },
    FacetSpec {
        name: "mg_curve",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_MG_CURVE,
    },
    FacetSpec {
        name: "mg_emphasis",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_MG_EMPHASIS,
    },
    FacetSpec {
        name: "mg_expr",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_MG_EXPR,
    },
    FacetSpec {
        name: "mg_fill",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_MG_FILL,
    },
    FacetSpec {
        name: "mg_flow",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_MG_FLOW,
    },
    FacetSpec {
        name: "mg_fx",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_MG_FX,
    },
    FacetSpec {
        name: "mg_gate",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_MG_GATE,
    },
    FacetSpec {
        name: "mg_group_style",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_MG_GROUP_STYLE,
    },
    FacetSpec {
        name: "mg_icon",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_MG_ICON,
    },
    FacetSpec {
        name: "mg_integer",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_MG_INTEGER,
    },
    FacetSpec {
        name: "mg_layer",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_MG_LAYER,
    },
    FacetSpec {
        name: "mg_layout",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_MG_LAYOUT,
    },
    FacetSpec {
        name: "mg_mask",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_MG_MASK,
    },
    FacetSpec {
        name: "mg_mockup",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_MG_MOCKUP,
    },
    FacetSpec {
        name: "mg_number",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_MG_NUMBER,
    },
    FacetSpec {
        name: "mg_pair",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_MG_PAIR,
    },
    FacetSpec {
        name: "mg_pair_track",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_MG_PAIR_TRACK,
    },
    FacetSpec {
        name: "mg_path",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_MG_PATH,
    },
    FacetSpec {
        name: "mg_pose",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_MG_POSE,
    },
    FacetSpec {
        name: "mg_scalar_track",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_MG_SCALAR_TRACK,
    },
    FacetSpec {
        name: "mg_scale",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_MG_SCALE,
    },
    FacetSpec {
        name: "mg_scale_track",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_MG_SCALE_TRACK,
    },
    FacetSpec {
        name: "mg_shadow",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_MG_SHADOW,
    },
    FacetSpec {
        name: "mg_shape",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_MG_SHAPE,
    },
    FacetSpec {
        name: "mg_shutter",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_MG_SHUTTER,
    },
    FacetSpec {
        name: "mg_signal",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_MG_SIGNAL,
    },
    FacetSpec {
        name: "mg_stroke",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_MG_STROKE,
    },
    FacetSpec {
        name: "mg_time",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_MG_TIME,
    },
    FacetSpec {
        name: "mg_timing",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_MG_TIMING,
    },
    FacetSpec {
        name: "mg_token",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_MG_TOKEN,
    },
    FacetSpec {
        name: "mg_track",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_MG_TRACK,
    },
    FacetSpec {
        name: "mg_trim",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_MG_TRIM,
    },
    FacetSpec {
        name: "mg_truth_table",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_MG_TRUTH_TABLE,
    },
    FacetSpec {
        name: "modeler_part",
        domain: Some(DomainId::Modeling),
        schema: super::modeling::FACET_MODELER_PART,
    },
    FacetSpec {
        name: "motion_diff_report",
        domain: Some(DomainId::Motion),
        schema: super::motion::FACET_MOTION_DIFF_REPORT,
    },
    FacetSpec {
        name: "npr_cel_ramp",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_NPR_CEL_RAMP,
    },
    FacetSpec {
        name: "npr_ink_wash",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_NPR_INK_WASH,
    },
    FacetSpec {
        name: "npr_rim_light",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_NPR_RIM_LIGHT,
    },
    FacetSpec {
        name: "npr_sss_wrap",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_NPR_SSS_WRAP,
    },
    FacetSpec {
        name: "panel_background",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_PANEL_BACKGROUND,
    },
    FacetSpec {
        name: "panel_reliability",
        domain: None,
        schema: FACET_PANEL_RELIABILITY,
    },
    FacetSpec {
        name: "physical_material",
        domain: None,
        schema: FACET_PHYSICAL_MATERIAL,
    },
    FacetSpec {
        name: "point_light",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_POINT_LIGHT,
    },
    FacetSpec {
        name: "point_light_key",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_POINT_LIGHT_KEY,
    },
    FacetSpec {
        name: "preserve_hands",
        domain: None,
        schema: FACET_PRESERVE_HANDS,
    },
    FacetSpec {
        name: "probe_range",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_PROBE_RANGE,
    },
    FacetSpec {
        name: "proximity_action",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_PROXIMITY_ACTION,
    },
    FacetSpec {
        name: "proximity_trigger",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_PROXIMITY_TRIGGER,
    },
    FacetSpec {
        name: "qa_threshold",
        domain: None,
        schema: FACET_QA_THRESHOLD,
    },
    FacetSpec {
        name: "qa_thresholds",
        domain: None,
        schema: FACET_QA_THRESHOLDS,
    },
    FacetSpec {
        name: "qa_warn_threshold",
        domain: None,
        schema: FACET_QA_WARN_THRESHOLD,
    },
    FacetSpec {
        name: "quality",
        domain: None,
        schema: FACET_QUALITY,
    },
    FacetSpec {
        name: "reach_ik",
        domain: Some(DomainId::Motion),
        schema: super::motion::FACET_REACH_IK,
    },
    FacetSpec {
        name: "result_align",
        domain: Some(DomainId::Motion),
        schema: super::motion::FACET_RESULT_ALIGN,
    },
    FacetSpec {
        name: "result_assemble",
        domain: Some(DomainId::Modeling),
        schema: super::modeling::FACET_RESULT_ASSEMBLE,
    },
    FacetSpec {
        name: "result_bake-maps",
        domain: Some(DomainId::Modeling),
        schema: super::modeling::FACET_RESULT_BAKE_MAPS,
    },
    FacetSpec {
        name: "result_batch",
        domain: Some(DomainId::Pipeline),
        schema: super::pipeline::FACET_RESULT_BATCH,
    },
    FacetSpec {
        name: "result_beat-detect",
        domain: Some(DomainId::Cinematic),
        schema: super::cinematic::FACET_RESULT_BEAT_DETECT,
    },
    FacetSpec {
        name: "result_calibrate-camera",
        domain: Some(DomainId::Motion),
        schema: super::motion::FACET_RESULT_CALIBRATE_CAMERA,
    },
    FacetSpec {
        name: "result_clip-edit",
        domain: Some(DomainId::Motion),
        schema: super::motion::FACET_RESULT_CLIP_EDIT,
    },
    FacetSpec {
        name: "result_compare",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_RESULT_COMPARE,
    },
    FacetSpec {
        name: "result_contact-detect",
        domain: Some(DomainId::Motion),
        schema: super::motion::FACET_RESULT_CONTACT_DETECT,
    },
    FacetSpec {
        name: "result_diff",
        domain: Some(DomainId::Pipeline),
        schema: super::pipeline::FACET_RESULT_DIFF,
    },
    FacetSpec {
        name: "result_edit",
        domain: Some(DomainId::Cinematic),
        schema: super::cinematic::FACET_RESULT_EDIT,
    },
    FacetSpec {
        name: "result_framing-qa",
        domain: None,
        schema: FACET_RESULT_FRAMING_QA,
    },
    FacetSpec {
        name: "result_game-timing",
        domain: Some(DomainId::Motion),
        schema: super::motion::FACET_RESULT_GAME_TIMING,
    },
    FacetSpec {
        name: "result_inspect",
        domain: Some(DomainId::Rigging),
        schema: super::rigging::FACET_RESULT_INSPECT,
    },
    FacetSpec {
        name: "result_job-cancel",
        domain: Some(DomainId::Pipeline),
        schema: super::pipeline::FACET_RESULT_JOB_CANCEL,
    },
    FacetSpec {
        name: "result_job-list",
        domain: Some(DomainId::Pipeline),
        schema: super::pipeline::FACET_RESULT_JOB_LIST,
    },
    FacetSpec {
        name: "result_job-status",
        domain: Some(DomainId::Pipeline),
        schema: super::pipeline::FACET_RESULT_JOB_STATUS,
    },
    FacetSpec {
        name: "result_job-wait",
        domain: Some(DomainId::Pipeline),
        schema: super::pipeline::FACET_RESULT_JOB_WAIT,
    },
    FacetSpec {
        name: "result_make-model",
        domain: Some(DomainId::Modeling),
        schema: super::modeling::FACET_RESULT_MAKE_MODEL,
    },
    FacetSpec {
        name: "result_mesh-polish",
        domain: Some(DomainId::Modeling),
        schema: super::modeling::FACET_RESULT_MESH_POLISH,
    },
    FacetSpec {
        name: "result_mesh-qa",
        domain: Some(DomainId::Modeling),
        schema: super::modeling::FACET_RESULT_MESH_QA,
    },
    FacetSpec {
        name: "result_mg_table",
        domain: None,
        schema: FACET_RESULT_MG_TABLE,
    },
    FacetSpec {
        name: "result_mirror-fix",
        domain: Some(DomainId::Motion),
        schema: super::motion::FACET_RESULT_MIRROR_FIX,
    },
    FacetSpec {
        name: "result_motion-sheet",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_RESULT_MOTION_SHEET,
    },
    FacetSpec {
        name: "result_overlay",
        domain: Some(DomainId::Cinematic),
        schema: super::cinematic::FACET_RESULT_OVERLAY,
    },
    FacetSpec {
        name: "result_queued",
        domain: None,
        schema: FACET_RESULT_QUEUED,
    },
    FacetSpec {
        name: "result_reference",
        domain: Some(DomainId::Cinematic),
        schema: super::cinematic::FACET_RESULT_REFERENCE,
    },
    FacetSpec {
        name: "result_retarget",
        domain: Some(DomainId::Motion),
        schema: super::motion::FACET_RESULT_RETARGET,
    },
    FacetSpec {
        name: "result_retopo",
        domain: Some(DomainId::Modeling),
        schema: super::modeling::FACET_RESULT_RETOPO,
    },
    FacetSpec {
        name: "result_rig",
        domain: Some(DomainId::Rigging),
        schema: super::rigging::FACET_RESULT_RIG,
    },
    FacetSpec {
        name: "result_root-motion",
        domain: Some(DomainId::Motion),
        schema: super::motion::FACET_RESULT_ROOT_MOTION,
    },
    FacetSpec {
        name: "result_sample",
        domain: Some(DomainId::Motion),
        schema: super::motion::FACET_RESULT_SAMPLE,
    },
    FacetSpec {
        name: "result_score",
        domain: Some(DomainId::Pipeline),
        schema: super::pipeline::FACET_RESULT_SCORE,
    },
    FacetSpec {
        name: "result_shape-diff",
        domain: Some(DomainId::Modeling),
        schema: super::modeling::FACET_RESULT_SHAPE_DIFF,
    },
    FacetSpec {
        name: "result_sheet",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_RESULT_SHEET,
    },
    FacetSpec {
        name: "result_shell",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_RESULT_SHELL,
    },
    FacetSpec {
        name: "result_shot",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_RESULT_SHOT,
    },
    FacetSpec {
        name: "result_silhouette-fit",
        domain: Some(DomainId::Motion),
        schema: super::motion::FACET_RESULT_SILHOUETTE_FIT,
    },
    FacetSpec {
        name: "result_sound",
        domain: Some(DomainId::Cinematic),
        schema: super::cinematic::FACET_RESULT_SOUND,
    },
    FacetSpec {
        name: "result_start",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_RESULT_START,
    },
    FacetSpec {
        name: "result_sync-check",
        domain: Some(DomainId::Motion),
        schema: super::motion::FACET_RESULT_SYNC_CHECK,
    },
    FacetSpec {
        name: "result_trails",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_RESULT_TRAILS,
    },
    FacetSpec {
        name: "result_triangulate",
        domain: Some(DomainId::Motion),
        schema: super::motion::FACET_RESULT_TRIANGULATE,
    },
    FacetSpec {
        name: "result_ui",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_RESULT_UI,
    },
    FacetSpec {
        name: "result_undo",
        domain: Some(DomainId::Motion),
        schema: super::motion::FACET_RESULT_UNDO,
    },
    FacetSpec {
        name: "rig_roles",
        domain: None,
        schema: FACET_RIG_ROLES,
    },
    FacetSpec {
        name: "screen_shader",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_SCREEN_SHADER,
    },
    FacetSpec {
        name: "shake_entry",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_SHAKE_ENTRY,
    },
    FacetSpec {
        name: "shell_dynamics",
        domain: None,
        schema: FACET_SHELL_DYNAMICS,
    },
    FacetSpec {
        name: "shot_actor",
        domain: None,
        schema: FACET_SHOT_ACTOR,
    },
    FacetSpec {
        name: "shot_additive_layers",
        domain: None,
        schema: FACET_SHOT_ADDITIVE_LAYERS,
    },
    FacetSpec {
        name: "shot_auto",
        domain: None,
        schema: FACET_SHOT_AUTO,
    },
    FacetSpec {
        name: "shot_coverage",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_SHOT_COVERAGE,
    },
    FacetSpec {
        name: "shot_event",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_SHOT_EVENT,
    },
    FacetSpec {
        name: "shot_gaze",
        domain: None,
        schema: FACET_SHOT_GAZE,
    },
    FacetSpec {
        name: "shot_instance_group",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_SHOT_INSTANCE_GROUP,
    },
    FacetSpec {
        name: "shot_instance_transform",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_SHOT_INSTANCE_TRANSFORM,
    },
    FacetSpec {
        name: "shot_look_at",
        domain: None,
        schema: FACET_SHOT_LOOK_AT,
    },
    FacetSpec {
        name: "shot_script_item",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_SHOT_SCRIPT_ITEM,
    },
    FacetSpec {
        name: "shot_size",
        domain: None,
        schema: FACET_SHOT_SIZE,
    },
    FacetSpec {
        name: "shot_stage",
        domain: None,
        schema: FACET_SHOT_STAGE,
    },
    FacetSpec {
        name: "shot_terrain",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_SHOT_TERRAIN,
    },
    FacetSpec {
        name: "shot_vector",
        domain: None,
        schema: FACET_SHOT_VECTOR,
    },
    FacetSpec {
        name: "silhouette_part_summary",
        domain: Some(DomainId::Motion),
        schema: super::motion::FACET_SILHOUETTE_PART_SUMMARY,
    },
    FacetSpec {
        name: "solve_6dof_report",
        domain: None,
        schema: FACET_SOLVE_6DOF_REPORT,
    },
    FacetSpec {
        name: "solver_6dof",
        domain: None,
        schema: FACET_SOLVER_6DOF,
    },
    FacetSpec {
        name: "solver_body_pass",
        domain: None,
        schema: FACET_SOLVER_BODY_PASS,
    },
    FacetSpec {
        name: "sound_env",
        domain: Some(DomainId::Cinematic),
        schema: super::cinematic::FACET_SOUND_ENV,
    },
    FacetSpec {
        name: "sound_fx",
        domain: Some(DomainId::Cinematic),
        schema: super::cinematic::FACET_SOUND_FX,
    },
    FacetSpec {
        name: "sound_layer",
        domain: Some(DomainId::Cinematic),
        schema: super::cinematic::FACET_SOUND_LAYER,
    },
    FacetSpec {
        name: "sound_modal",
        domain: Some(DomainId::Cinematic),
        schema: super::cinematic::FACET_SOUND_MODAL,
    },
    FacetSpec {
        name: "sound_param",
        domain: Some(DomainId::Cinematic),
        schema: super::cinematic::FACET_SOUND_PARAM,
    },
    FacetSpec {
        name: "sound_part",
        domain: Some(DomainId::Cinematic),
        schema: super::cinematic::FACET_SOUND_PART,
    },
    FacetSpec {
        name: "sound_preset",
        domain: Some(DomainId::Cinematic),
        schema: super::cinematic::FACET_SOUND_PRESET,
    },
    FacetSpec {
        name: "sound_reverb",
        domain: Some(DomainId::Cinematic),
        schema: super::cinematic::FACET_SOUND_REVERB,
    },
    FacetSpec {
        name: "sound_seq",
        domain: Some(DomainId::Cinematic),
        schema: super::cinematic::FACET_SOUND_SEQ,
    },
    FacetSpec {
        name: "sound_shot",
        domain: Some(DomainId::Cinematic),
        schema: super::cinematic::FACET_SOUND_SHOT,
    },
    FacetSpec {
        name: "sound_source",
        domain: Some(DomainId::Cinematic),
        schema: super::cinematic::FACET_SOUND_SOURCE,
    },
    FacetSpec {
        name: "sound_space",
        domain: Some(DomainId::Cinematic),
        schema: super::cinematic::FACET_SOUND_SPACE,
    },
    FacetSpec {
        name: "spot_light",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_SPOT_LIGHT,
    },
    FacetSpec {
        name: "spot_light_key",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_SPOT_LIGHT_KEY,
    },
    FacetSpec {
        name: "spring_chain",
        domain: None,
        schema: FACET_SPRING_CHAIN,
    },
    FacetSpec {
        name: "support_check",
        domain: Some(DomainId::Pipeline),
        schema: super::pipeline::FACET_SUPPORT_CHECK,
    },
    FacetSpec {
        name: "take",
        domain: Some(DomainId::Pipeline),
        schema: super::pipeline::FACET_TAKE,
    },
    FacetSpec {
        name: "track_2d_doc",
        domain: None,
        schema: FACET_TRACK_2D_DOC,
    },
    FacetSpec {
        name: "ui",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_UI,
    },
    FacetSpec {
        name: "ui_box",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_UI_BOX,
    },
    FacetSpec {
        name: "ui_card",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_UI_CARD,
    },
    FacetSpec {
        name: "ui_node",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_UI_NODE,
    },
    FacetSpec {
        name: "ui_outline",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_UI_OUTLINE,
    },
    FacetSpec {
        name: "ui_reveal",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_UI_REVEAL,
    },
    FacetSpec {
        name: "ui_shadow",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_UI_SHADOW,
    },
    FacetSpec {
        name: "ui_subtitle_line",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_UI_SUBTITLE_LINE,
    },
    FacetSpec {
        name: "ui_subtitles",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_UI_SUBTITLES,
    },
    FacetSpec {
        name: "ui_text",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_UI_TEXT,
    },
    FacetSpec {
        name: "vfx_combustion",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_VFX_COMBUSTION,
    },
    FacetSpec {
        name: "vfx_effect",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_VFX_EFFECT,
    },
    FacetSpec {
        name: "vfx_fluid_2d",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_VFX_FLUID_2D,
    },
    FacetSpec {
        name: "vfx_ghost_trail",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_VFX_GHOST_TRAIL,
    },
    FacetSpec {
        name: "vfx_impact_frame",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_VFX_IMPACT_FRAME,
    },
    FacetSpec {
        name: "vfx_particle",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_VFX_PARTICLE,
    },
    FacetSpec {
        name: "vfx_sub_emitter",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_VFX_SUB_EMITTER,
    },
    FacetSpec {
        name: "vfx_trail",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_VFX_TRAIL,
    },
    FacetSpec {
        name: "vfx_trigger",
        domain: None,
        schema: FACET_VFX_TRIGGER,
    },
    FacetSpec {
        name: "views_2d",
        domain: None,
        schema: FACET_VIEWS_2D,
    },
    FacetSpec {
        name: "visual_readability_report",
        domain: Some(DomainId::Lookdev),
        schema: super::lookdev::FACET_VISUAL_READABILITY_REPORT,
    },
    FacetSpec {
        name: "weapon_tip_marker",
        domain: None,
        schema: FACET_WEAPON_TIP_MARKER,
    },
];
