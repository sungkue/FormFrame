// OpSpec source. After editing, sync the derived JSON schema and documentation via
// cargo test --test p1_doc_drift_gate sync_repo_docs_and_schema -- --ignored
#![allow(
    clippy::approx_constant,
    clippy::excessive_precision,
    clippy::needless_update
)]

use super::{AddlProps, ConstVal, FieldSpec, RefGroup, SchemaSpec, TypeSpec};

pub const OP_RIG_REF_GROUP: RefGroup = RefGroup::A;
pub const OP_RIG_REF_DESC: &str = "**Auto-rig static meshes** (`humanoid`/`quadruped`/`custom` + `twist_bones`) with **voxel geodesic LBS weights**, declarative `weight_edit`, and extreme-angle `rig_qa`";
pub const OP_RIG_REF_KEYS: &str = "`mode` (`auto`/`bind`/`weight_edit`/`qa_only`), `skeleton`, `front`, `landmarks`, `twist_bones`, `binding` (`geodesic`/`euclidean`), `voxel_res`, `weight_edit` (`isolate_branches`, `falloff_curve`, `max_influences`), `rig_qa`, `qa_angles_deg`";
pub const OP_RIG_AGENTS_GOAL: &str = "뼈대";
pub const OP_RIG_SCHEMA: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "Auto-rig and skin a static glTF/GLB mesh (humanoid, quadruped, or custom skeleton) with standard glTF 2.0 LBS + optional twist_bones, voxel geodesic binding, declarative weight_edit, and in-memory extreme-angle rig_qa stress diagnostics.",
    ),
    required: &["op", "model"],
    properties: &[
        FieldSpec {
            name: "async",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "Queue on the daemon and reply at once with job_id; poll job-status or job-wait.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "binding",
            schema: SchemaSpec {
                description: Some(
                    "geodesic = distance through a voxelized mesh; euclidean = straight line. Bone weight = 1 / (distance + eps)^falloff_power.",
                ),
                default: Some(ConstVal::Str("geodesic")),
                enum_vals: Some(&[ConstVal::Str("geodesic"), ConstVal::Str("euclidean")]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "bones",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some("Custom skeleton bones (skeleton custom), model space."),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    required: &["name", "head"],
                    properties: &[
                        FieldSpec {
                            name: "head",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                description: Some("Bone head point, model space (model units)."),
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
                            name: "name",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                description: Some("Bone name in the built skin; unique."),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "parent",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                description: Some("Parent bone name; absent = a root bone."),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "tail",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                description: Some(
                                    "Bone tail point, model space; default the first child's head. Leaf bones default to 12% of the mesh size along parent->head.",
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
                            name: "twist",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("boolean"),
                                description: Some(
                                    "true adds a <name>_twist child from the bone's midpoint.",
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
            name: "branches",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                title: Some("Bone -> branch label for pull test, isolation"),
                description: Some(
                    "Bone name -> branch label for the opposite-limb pull test and weight_edit.isolate_branches: true. Labels that differ are incompatible unless one is torso. Bones not listed get a label from name keywords (side + arm/leg words, head, tail, torso words), else torso; rig_qa.branch_source and weight_edit.branch_source list the bones labelled by this map (caller) and by the torso fallback (fallback).",
                ),
                additional_properties: AddlProps::Schema(&SchemaSpec {
                    ty: TypeSpec::One("string"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "dry_run",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "Validate and plan only (status planned, cost); nothing runs or is written.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "falloff_power",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Bind weight falloff exponent on bone distance"),
                description: Some(
                    "Bind weight of a bone = 1 / (distance + eps)^falloff_power, then normalized per vertex (eps: a quarter voxel, 0.02 for euclidean).",
                ),
                default: Some(ConstVal::Num(4.0)),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "front",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                title: Some("Mesh facing direction; default +Z"),
                description: Some(
                    "Facing direction of the mesh in model space, made horizontal; default +Z (result.front_source says which). Left and right sides follow Y x front. bind refuses a vertical front; rig_qa (qa_only, weight_edit) uses +Z for it and lists it in adjusted.",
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
            name: "landmark_space",
            schema: SchemaSpec {
                description: Some(
                    "normalized = fractions of the mesh bounding box; world = model coordinates.",
                ),
                default: Some(ConstVal::Str("normalized")),
                enum_vals: Some(&[ConstVal::Str("normalized"), ConstVal::Str("world")]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "landmarks",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                title: Some("Joint head points overriding mesh estimates"),
                description: Some(
                    "Joint name -> head point of the humanoid/quadruped bone of that name (hand_tip.L/R: hand tail). Joints without one are estimated from the mesh and listed in result.estimated_joints; result.mirrored_landmarks lists joints placed from the opposite side's landmark. Keys no joint reads appear in adjusted.",
                ),
                additional_properties: AddlProps::Schema(&SchemaSpec {
                    ty: TypeSpec::One("array"),
                    items: Some(&SchemaSpec {
                        ty: TypeSpec::One("number"),
                        ..SchemaSpec::EMPTY
                    }),
                    min_items: Some(3),
                    max_items: Some(3),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "max_issues",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some("Most issue rows the reply lists."),
                minimum: Some(1.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "mesh_nodes",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some("Nodes whose meshes are skinned or edited; absent = all meshes."),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("string"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(1),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "mirror_landmarks",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "Fill a missing .L/.R landmark by mirroring its pair across the body. false = estimate it from the mesh.",
                ),
                default: Some(ConstVal::Bool(true)),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "mode",
            schema: SchemaSpec {
                title: Some("bind, weight_edit or QA only; auto picks by skin"),
                description: Some(
                    "auto runs bind, except on an already skinned model with no skeleton, bones, landmarks, twist_bones or weights_from: then weight_edit when weight_edit and output are given, else qa_only. The resolution is listed in the response adjusted array. qa_only writes nothing: a given output (and weight_edit) is listed in adjusted. bind replaces the target meshes' skins; result.removed lists the skins, nodes and animation channels it dropped and the nodes it renamed.",
                ),
                default: Some(ConstVal::Str("auto")),
                enum_vals: Some(&[
                    ConstVal::Str("auto"),
                    ConstVal::Str("bind"),
                    ConstVal::Str("weight_edit"),
                    ConstVal::Str("qa_only"),
                ]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "model",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("Input GLB/glTF to rig, reweight or check."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "op",
            schema: SchemaSpec {
                const_val: Some(ConstVal::Str("rig")),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "output",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "GLB path the rigged or weight-edited model is written to. Required for bind; qa_only writes nothing.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "output_json",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("Also save the result JSON to this path (not inside a batch)."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "output_mode",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "gate returns a compact pass/warn/fail verdict instead of full rig_qa. Read in qa_only mode; gate fills unset thresholds with built-in bounds.",
                ),
                enum_vals: Some(&[ConstVal::Str("advisory"), ConstVal::Str("gate")]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "qa_angles_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                title: Some("Bend angles (deg) for the opposite-limb pull test"),
                description: Some(
                    "Bend angles (degrees, each swept + and - about the joint's flexion axis) for the opposite-limb pull test; default [90, 120].",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("number"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(1),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "qa_max_joints",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                title: Some("Most joints the rig QA tests"),
                description: Some(
                    "Omit to test all eligible joints. If none qualify, test skinned joints subject to the same option.",
                ),
                minimum: Some(1.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "qa_twist_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Twist (deg) for the volume-collapse test"),
                description: Some(
                    "Twist (degrees about the joint's twist axis, half on the joint and half on its children when it has twist children) for the volume-collapse test.",
                ),
                default: Some(ConstVal::Num(90.0)),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "rig_qa",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "true runs rig QA (limb pull, twist collapse, spikes) on the output. qa_only mode always runs it.",
                ),
                default: Some(ConstVal::Bool(false)),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "skeleton",
            schema: SchemaSpec {
                title: Some("Bone layout: humanoid (no fingers), quadruped, or custom bones list"),
                description: Some(
                    "Bone layout: humanoid (no finger bones) or quadruped fit to the mesh; custom = bones list.",
                ),
                default: Some(ConstVal::Str("humanoid")),
                enum_vals: Some(&[
                    ConstVal::Str("humanoid"),
                    ConstVal::Str("quadruped"),
                    ConstVal::Str("custom"),
                ]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "thresholds",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "Bounds for rig QA. Without it rig_qa returns numbers only (no status, no suggested_patches). With it: status = worst level over the bounded measurements; problem_joints keeps the joints whose per-joint value is past the matching warn bound (opposite_limb_pull_verts, volume_collapse_pct, weight_spike_verts), each with over = the metrics past; output_mode gate (qa_only) judges every bound not given here against the built-in table: total_opposite_pull_verts warn 0 fail 5, max_volume_collapse_pct warn 18 fail 35, weight_spike_pct warn 5 fail 5, total_weight_spike_verts warn max(8, vertices / 100) with no fail; each gate row carries the bound it crossed.",
                ),
                properties: &[
                    FieldSpec {
                        name: "max_volume_collapse_pct",
                        schema: SchemaSpec {
                            title: Some("Warn/fail bounds: twist volume collapse %"),
                            ref_name: Some("qa_threshold"),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "total_opposite_pull_verts",
                        schema: SchemaSpec {
                            title: Some("Warn/fail bounds: opposite-limb pull verts"),
                            ref_name: Some("qa_threshold"),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "total_weight_spike_verts",
                        schema: SchemaSpec {
                            title: Some("Warn/fail bounds: weight spike vertex count"),
                            ref_name: Some("qa_threshold"),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "weight_spike_pct",
                        schema: SchemaSpec {
                            title: Some("Warn/fail bounds: weight spike percent"),
                            ref_name: Some("qa_threshold"),
                            ..SchemaSpec::EMPTY
                        },
                    },
                ],
                additional_properties: AddlProps::Closed,
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "twist_bones",
            schema: SchemaSpec {
                description: Some(
                    "Add mid-bone twist children: true = standard limb set, or bone names. true: humanoid arms and legs, quadruped upper legs; refused in weight_edit mode.",
                ),
                one_of: &[
                    SchemaSpec {
                        ty: TypeSpec::One("boolean"),
                        ..SchemaSpec::EMPTY
                    },
                    SchemaSpec {
                        ty: TypeSpec::One("array"),
                        items: Some(&SchemaSpec {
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
            name: "voxel_res",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some(
                    "Voxel cells along the longest bounding-box axis (geodesic binding). Each non-twist bone keeps one 8-byte distance per cell. Above 96, a request whose bones x cells x 8 B exceeds the working-memory budget (--mem-mb) is rejected with both numbers; 1..96 is always admitted.",
                ),
                default: Some(ConstVal::Num(48.0)),
                minimum: Some(1.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "weight_edit",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "Weight cleanup after bind or on a skinned model: curves, isolation, caps.",
                ),
                properties: &[
                    FieldSpec {
                        name: "falloff_curve",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("object"),
                            description: Some(
                                "Reshape weights before isolation: sharpen or smooth, global and per bone.",
                            ),
                            properties: &[
                                FieldSpec {
                                    name: "mode",
                                    schema: SchemaSpec {
                                        description: Some(
                                            "sharpen = weight^(1+strength), crisper; smooth = neighbour averaging.",
                                        ),
                                        enum_vals: Some(&[
                                            ConstVal::Str("sharpen"),
                                            ConstVal::Str("smooth"),
                                        ]),
                                        ..SchemaSpec::EMPTY
                                    },
                                },
                                FieldSpec {
                                    name: "per_bone",
                                    schema: SchemaSpec {
                                        ty: TypeSpec::One("object"),
                                        description: Some(
                                            "Bone name -> {mode, strength}, applied to verts that bone influences.",
                                        ),
                                        additional_properties: AddlProps::Schema(&SchemaSpec {
                                            ty: TypeSpec::One("object"),
                                            required: &["mode"],
                                            properties: &[
                                                FieldSpec {
                                                    name: "mode",
                                                    schema: SchemaSpec {
                                                        enum_vals: Some(&[
                                                            ConstVal::Str("sharpen"),
                                                            ConstVal::Str("smooth"),
                                                        ]),
                                                        ..SchemaSpec::EMPTY
                                                    },
                                                },
                                                FieldSpec {
                                                    name: "strength",
                                                    schema: SchemaSpec {
                                                        ty: TypeSpec::One("number"),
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
                                    name: "strength",
                                    schema: SchemaSpec {
                                        ty: TypeSpec::One("number"),
                                        title: Some("Sharpen exponent add or smooth pass count"),
                                        description: Some(
                                            "sharpen: weight^(1+strength) before normalizing; smooth: round(strength) passes, at least 1",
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
                        name: "isolate_branches",
                        schema: SchemaSpec {
                            description: Some(
                                "true: drop weights on branches incompatible with the vertex's main one. Pairs [a, b]: per vertex drop the weaker bone subtree.",
                            ),
                            one_of: &[
                                SchemaSpec {
                                    ty: TypeSpec::One("boolean"),
                                    ..SchemaSpec::EMPTY
                                },
                                SchemaSpec {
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
                                },
                            ],
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "max_influences",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("integer"),
                            description: Some(
                                "Strongest bone weights kept per vertex before renormalizing.",
                            ),
                            default: Some(ConstVal::Num(4.0)),
                            minimum: Some(1.0),
                            maximum: Some(4.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "min_weight",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Weights below this are dropped before the cap; default 1e-4. A vertex left with none keeps its strongest bone.",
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
            name: "weights_from",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                title: Some("Copy skin weights from another GLB's primitives"),
                description: Some(
                    "GLB/glTF path whose JOINTS_0/WEIGHTS_0 replace the computed binding (binding, voxel_res and falloff_power are then unused). Primitive i of this file skins primitive i of model: same primitive count and per-primitive vertex count, every joint that carries weight named like a bone of the built skeleton; otherwise rejected. weight_edit (default: normalize, drop weights below min_weight 1e-4, keep 4) still applies.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const OP_INSPECT_REF_GROUP: RefGroup = RefGroup::D;
pub const OP_INSPECT_REF_DESC: &str = "Inspect glTF/GLB nodes, bones, **local `twist`/`flexion` axis hints (`limb_axes`)**, **BVH-accelerated `mesh_health` topology/UV diagnostics**, clips, meshes (`compact: true` emits `mesh_health_warnings` only on anomalies)";
pub const OP_INSPECT_REF_KEYS: &str = "`model`, `compact`";
pub const OP_INSPECT_AGENTS_GOAL: &str = "뼈대";
pub const OP_INSPECT_SCHEMA: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some("Inspect a glTF model's nodes, bones, meshes, clips, and mesh health."),
    required: &["op", "model"],
    properties: &[
        FieldSpec {
            name: "async",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "Queue on the daemon and reply at once with job_id; poll job-status or job-wait.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "compact",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some("Summary only: bounds, key bones, meshes, clips."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "deep",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "Force full vertex/mesh_health decode instead of lightweight fast-path inspect.",
                ),
                default: Some(ConstVal::Bool(false)),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "dry_run",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "Validate and plan only (status planned, cost); nothing runs or is written.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "model",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("glTF model file to inspect."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "op",
            schema: SchemaSpec {
                const_val: Some(ConstVal::Str("inspect")),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "output_json",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("Also save the result JSON to this path (not inside a batch)."),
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
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const FACET_BODY_REPORT: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "The resolved body every op uses (override with rig_roles). Names are node names; .L/.R are the rig's own labels.",
    ),
    properties: &[
        FieldSpec {
            name: "chains",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "spine, neck, tail root-most first; limbs (arm/leg, front_leg/hind_leg on a quadruped) as [girdle?, upper, lower, end], null where unresolved.",
                ),
                additional_properties: AddlProps::Schema(&SchemaSpec {
                    ty: TypeSpec::One("array"),
                    items: Some(&SchemaSpec {
                        one_of: &[
                            SchemaSpec {
                                ty: TypeSpec::One("string"),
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
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "conf",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Weighted mean of the votes along front, -1..1."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "front",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some("Character front, model space, unit, 3 decimals."),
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
            name: "front_src",
            schema: SchemaSpec {
                enum_vals: Some(&[
                    ConstVal::Str("override"),
                    ConstVal::Str("names"),
                    ConstVal::Str("geometry"),
                    ConstVal::Str("default"),
                ]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "helpers",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some("Control, IK, twist and prop nodes; they never take a role."),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("string"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "mirrored",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "true when front is opposite to the side labels' front (left x up).",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "naming",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "mixamo, unreal, unity_vrm, generic, none, or user (rig_roles or humanoid_rig given).",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "pairs",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some("L/R node pairs whose names differ only by the side."),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "plan",
            schema: SchemaSpec {
                enum_vals: Some(&[
                    ConstVal::Str("biped"),
                    ConstVal::Str("quadruped"),
                    ConstVal::Str("other"),
                ]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "right",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some("front x up (+Y), model space."),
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
            name: "roles",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some("root, pelvis, chest, head, jaw, eye.L/R, toe.L/R when found."),
                additional_properties: AddlProps::Schema(&SchemaSpec {
                    ty: TypeSpec::One("string"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "src",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some("Roles and chains not resolved from names."),
                additional_properties: AddlProps::Schema(&SchemaSpec {
                    enum_vals: Some(&[ConstVal::Str("override"), ConstVal::Str("hierarchy")]),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "votes",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                properties: &[
                    FieldSpec {
                        name: "cols",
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
                        name: "rows",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("array"),
                            description: Some(
                                "[kind, yaw_deg, w]: kind toes|feet_mesh|head_features|head_vs_pelvis|tail; yaw about +Y, 0 = +Z, + toward +X, deg.",
                            ),
                            items: Some(&SchemaSpec {
                                ty: TypeSpec::One("array"),
                                ..SchemaSpec::EMPTY
                            }),
                            ..SchemaSpec::EMPTY
                        },
                    },
                ],
                ..SchemaSpec::EMPTY
            },
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_RESULT_INSPECT: SchemaSpec = SchemaSpec {
    one_of: &[
        SchemaSpec {
            ty: TypeSpec::One("object"),
            required: &["nodes", "clips", "primitives"],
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
                    name: "body",
                    schema: SchemaSpec {
                        ref_name: Some("body_report"),
                        ..SchemaSpec::EMPTY
                    },
                },
                FieldSpec {
                    name: "clips",
                    schema: SchemaSpec {
                        ty: TypeSpec::One("array"),
                        ..SchemaSpec::EMPTY
                    },
                },
                FieldSpec {
                    name: "mesh_health",
                    schema: SchemaSpec {
                        ref_name: Some("mesh_health_report"),
                        ..SchemaSpec::EMPTY
                    },
                },
                FieldSpec {
                    name: "nodes",
                    schema: SchemaSpec {
                        ty: TypeSpec::One("array"),
                        ..SchemaSpec::EMPTY
                    },
                },
                FieldSpec {
                    name: "primitives",
                    schema: SchemaSpec {
                        ty: TypeSpec::One("integer"),
                        minimum: Some(0.0),
                        ..SchemaSpec::EMPTY
                    },
                },
            ],
            ..SchemaSpec::EMPTY
        },
        SchemaSpec {
            ty: TypeSpec::One("object"),
            required: &[
                "bounds_min",
                "bounds_max",
                "height",
                "estimated_front",
                "node_count",
                "skin_joint_count",
                "key_bones",
                "mesh_nodes",
                "clips",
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
                    name: "body",
                    schema: SchemaSpec {
                        ref_name: Some("body_report"),
                        ..SchemaSpec::EMPTY
                    },
                },
                FieldSpec {
                    name: "bounds_max",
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
                    name: "bounds_min",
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
                    name: "clips",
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
                    name: "estimated_front",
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
                    name: "height",
                    schema: SchemaSpec {
                        ty: TypeSpec::One("number"),
                        ..SchemaSpec::EMPTY
                    },
                },
                FieldSpec {
                    name: "key_bones",
                    schema: SchemaSpec {
                        ty: TypeSpec::One("object"),
                        ..SchemaSpec::EMPTY
                    },
                },
                FieldSpec {
                    name: "limb_axes",
                    schema: SchemaSpec {
                        ty: TypeSpec::One("object"),
                        ..SchemaSpec::EMPTY
                    },
                },
                FieldSpec {
                    name: "mesh_health_warnings",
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
                    name: "mesh_nodes",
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
                    name: "node_count",
                    schema: SchemaSpec {
                        ty: TypeSpec::One("integer"),
                        minimum: Some(0.0),
                        ..SchemaSpec::EMPTY
                    },
                },
                FieldSpec {
                    name: "skin_joint_count",
                    schema: SchemaSpec {
                        ty: TypeSpec::One("integer"),
                        minimum: Some(0.0),
                        ..SchemaSpec::EMPTY
                    },
                },
            ],
            ..SchemaSpec::EMPTY
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_RESULT_RIG: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    required: &["mode"],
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
            name: "binding",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "body",
            schema: SchemaSpec {
                ref_name: Some("body_report"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "bones_created",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "checkpoint_id",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "estimated_joints",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some("With landmarks: the joints placed by the mesh estimate."),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("string"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "front",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("number"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "front_source",
            schema: SchemaSpec {
                description: Some(
                    "Where front came from: the request's front (caller) or the +Z default (default); the mesh is not read for it.",
                ),
                enum_vals: Some(&[ConstVal::Str("caller"), ConstVal::Str("default")]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "joints",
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
            name: "mirrored_landmarks",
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
            name: "mode",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "removed",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "bind: skins (count), nodes, renamed_nodes ([old, new]), animation_channels (count), animations dropped from the input. Unnamed items are given by index.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "rig_qa",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "summary, tested_joints, max_volume_collapse_pct, total_opposite_pull_verts, total_weight_spike_verts, weight_spike_pct, problem_joints (every tested joint worst first; with thresholds only those past a warn bound), branch_source; with thresholds also status and over (the bounded measurements past warn). A pull vertex: its dominant bone is on an incompatible branch of the bent joint and it moves more than max(0.8% of model height, 4 mm). A spike vertex: an edge shorter than 8% of height whose two weight sets differ by more than 0.72 (half L1).",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "skeleton_kind",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "skins_created",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "solid_voxels",
            schema: SchemaSpec {
                ty: TypeSpec::Many(&["integer", "null"]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "suggested_patches",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "With thresholds only: fields to merge into the producing rig request.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "surface_voxels",
            schema: SchemaSpec {
                ty: TypeSpec::Many(&["integer", "null"]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "symmetry_x",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "twist_bones_created",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "voxel_res",
            schema: SchemaSpec {
                ty: TypeSpec::Many(&["integer", "null"]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "weight_edit",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    ..SchemaSpec::EMPTY
};
