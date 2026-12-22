// OpSpec source. After editing, sync the derived JSON schema and documentation via
// cargo test --test p1_doc_drift_gate sync_repo_docs_and_schema -- --ignored
#![allow(
    clippy::approx_constant,
    clippy::excessive_precision,
    clippy::needless_update
)]

use super::{AddlProps, ConstVal, FieldSpec, RefGroup, SchemaSpec, TypeSpec};

pub const OP_BATCH_REF_GROUP: RefGroup = RefGroup::D;
pub const OP_BATCH_REF_DESC: &str = "DAG-parallel multi-step pipeline with `@step_id` references, `only_if_pass`, per-step `async`, and SHA-256 caching";
pub const OP_BATCH_REF_KEYS: &str = "`root_dir`, `max_parallel` (`1..=256`), `actions`";
pub const OP_BATCH_AGENTS_GOAL: &str = "반복";
pub const OP_BATCH_SCHEMA: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some("Run a dependency-linked set of operations and return step results."),
    required: &["op", "root_dir", "actions"],
    properties: &[
        FieldSpec {
            name: "actions",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some("Independent step lists, run in parallel lanes."),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    required: &["name", "version", "steps"],
                    properties: &[
                        FieldSpec {
                            name: "config",
                            schema: SchemaSpec {
                                description: Some(
                                    "Default config for steps whose op takes one and for added score steps.",
                                ),
                                one_of: &[
                                    SchemaSpec {
                                        ty: TypeSpec::One("string"),
                                        ..SchemaSpec::EMPTY
                                    },
                                    SchemaSpec {
                                        ref_name: Some("quality"),
                                        ..SchemaSpec::EMPTY
                                    },
                                ],
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "max_issues",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("integer"),
                                description: Some("Most issues a gate report lists; default 8."),
                                minimum: Some(1.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "name",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                description: Some(
                                    "Action name; first folder level under root_dir.",
                                ),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "output_mode",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                description: Some(
                                    "Default for steps: gate = compact PASS/WARN/FAIL; advisory = full report.",
                                ),
                                enum_vals: Some(&[
                                    ConstVal::Str("advisory"),
                                    ConstVal::Str("gate"),
                                ]),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "reuse_from",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                description: Some(
                                    "Optional earlier version of this action. Copy verified, unchanged single-file shot, sound, edit and clip-edit steps by id into the new version. Changed inputs or missing products run normally.",
                                ),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "steps",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                description: Some(
                                    "Op jobs run in dependency order; later steps cite earlier as @id.",
                                ),
                                items: Some(&SchemaSpec {
                                    ty: TypeSpec::One("object"),
                                    description: Some(
                                        "Each step takes the fields of its operation. Batch assigns media output paths. @id selects the previous product.",
                                    ),
                                    required: &["id", "op"],
                                    properties: &[
                                        FieldSpec {
                                            name: "async",
                                            schema: SchemaSpec {
                                                ty: TypeSpec::One("boolean"),
                                                description: Some(
                                                    "Queue as a background job; sync steps cannot depend on it.",
                                                ),
                                                ..SchemaSpec::EMPTY
                                            },
                                        },
                                        FieldSpec {
                                            name: "id",
                                            schema: SchemaSpec {
                                                ty: TypeSpec::One("string"),
                                                description: Some(
                                                    "Step name later steps reference as @id; unique, any case.",
                                                ),
                                                ..SchemaSpec::EMPTY
                                            },
                                        },
                                        FieldSpec {
                                            name: "only_if",
                                            schema: SchemaSpec {
                                                title: Some(
                                                    "Run only if numeric @id conditions hold",
                                                ),
                                                description: Some(
                                                    "Run this step only when every condition holds: one [reference, comparison, number] triple or an array of them. reference is @id.<path> into an earlier step's record (e.g. @probe.result.node_count), resolved like other step references; comparison is one of < <= > >= == !=. A reference with no value, or whose value is not a number, fails the batch before the step runs, naming the reference. A skipped @id skips this step. The skip record carries only_if: one row per condition with ref, op, value, got (the number read) and holds.",
                                                ),
                                                one_of: &[
                                                    SchemaSpec {
                                                        ty: TypeSpec::One("array"),
                                                        items: Some(&SchemaSpec {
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
                                                        }),
                                                        min_items: Some(3),
                                                        max_items: Some(3),
                                                        ..SchemaSpec::EMPTY
                                                    },
                                                    SchemaSpec {
                                                        ty: TypeSpec::One("array"),
                                                        items: Some(&SchemaSpec {
                                                            ty: TypeSpec::One("array"),
                                                            items: Some(&SchemaSpec {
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
                                                            }),
                                                            min_items: Some(3),
                                                            max_items: Some(3),
                                                            ..SchemaSpec::EMPTY
                                                        }),
                                                        min_items: Some(1),
                                                        ..SchemaSpec::EMPTY
                                                    },
                                                ],
                                                ..SchemaSpec::EMPTY
                                            },
                                        },
                                        FieldSpec {
                                            name: "only_if_pass",
                                            schema: SchemaSpec {
                                                ty: TypeSpec::One("string"),
                                                title: Some("Run only if step @id passed"),
                                                description: Some(
                                                    "Run this step only when step @id's result carries a pass verdict: status pass or ok (any case), or passed true. status warn or fail (also warning, error), passed false, or a skipped @id skips it, with reason \"only_if_pass: @id status was <status>\". A result with no verdict (no such status and no passed, e.g. status inconclusive) runs the step; its record then carries an adjusted row: field steps.<index>.only_if_pass, got @id, used null, why dependency_has_no_verdict.",
                                                ),
                                                pattern: Some("^@[^.]+$"),
                                                ..SchemaSpec::EMPTY
                                            },
                                        },
                                        FieldSpec {
                                            name: "op",
                                            schema: SchemaSpec {
                                                ty: TypeSpec::One("string"),
                                                description: Some(
                                                    "Op this step runs; its other fields are that op's job.",
                                                ),
                                                enum_vals: Some(&[
                                                    ConstVal::Str("inspect"),
                                                    ConstVal::Str("sample"),
                                                    ConstVal::Str("start"),
                                                    ConstVal::Str("retarget"),
                                                    ConstVal::Str("align"),
                                                    ConstVal::Str("reference"),
                                                    ConstVal::Str("overlay"),
                                                    ConstVal::Str("compare"),
                                                    ConstVal::Str("sheet"),
                                                    ConstVal::Str("trails"),
                                                    ConstVal::Str("score"),
                                                    ConstVal::Str("diff"),
                                                    ConstVal::Str("sync-check"),
                                                    ConstVal::Str("triangulate"),
                                                    ConstVal::Str("contact-detect"),
                                                    ConstVal::Str("mirror-fix"),
                                                    ConstVal::Str("root-motion"),
                                                    ConstVal::Str("game-timing"),
                                                    ConstVal::Str("make-model"),
                                                    ConstVal::Str("assemble"),
                                                    ConstVal::Str("shot"),
                                                    ConstVal::Str("clip-edit"),
                                                    ConstVal::Str("retopo"),
                                                    ConstVal::Str("bake-maps"),
                                                    ConstVal::Str("beat-detect"),
                                                    ConstVal::Str("sound"),
                                                    ConstVal::Str("silhouette-fit"),
                                                    ConstVal::Str("calibrate-camera"),
                                                    ConstVal::Str("edit"),
                                                    ConstVal::Str("mesh-qa"),
                                                    ConstVal::Str("shape-diff"),
                                                    ConstVal::Str("mesh-polish"),
                                                    ConstVal::Str("rig"),
                                                    ConstVal::Str("framing-qa"),
                                                    ConstVal::Str("undo"),
                                                    ConstVal::Str("motion-sheet"),
                                                ]),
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
                            name: "thresholds",
                            schema: SchemaSpec {
                                title: Some("Default thresholds for the action's steps"),
                                description: Some(
                                    "Thresholds for the action's steps whose op takes thresholds, and for the score steps batch adds. A step with its own thresholds replaces the entire action table, including when both values are objects.",
                                ),
                                one_of: &[
                                    SchemaSpec {
                                        ty: TypeSpec::One("string"),
                                        ..SchemaSpec::EMPTY
                                    },
                                    SchemaSpec {
                                        ref_name: Some("qa_thresholds"),
                                        ..SchemaSpec::EMPTY
                                    },
                                ],
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "version",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                description: Some(
                                    "Action version; second folder level; name/version pair is unique.",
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
            name: "marks",
            schema: SchemaSpec {
                ref_name: Some("marks"),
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
            name: "max_parallel",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some(
                    "Maximum concurrent actions. Defaults to the configured thread count.",
                ),
                minimum: Some(1.0),
                maximum: Some(256.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "mograph_compare",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some("Compare motion graphics measurements across batch actions."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "op",
            schema: SchemaSpec {
                const_val: Some(ConstVal::Str("batch")),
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
                    "Default for actions: gate = compact PASS/WARN/FAIL; advisory = full report.",
                ),
                enum_vals: Some(&[ConstVal::Str("advisory"), ConstVal::Str("gate")]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "root_dir",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Folder holding each action's <name>/<version>/ outputs and step records.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const OP_SCORE_REF_GROUP: RefGroup = RefGroup::D;
pub const OP_SCORE_REF_DESC: &str = "Physics QA + **`arc_metrics` (curvature/kinks/PCA planarity/spacing) + `dynamics` (non-hit `popping_spans`, contact-vs-CoM `drift_spans`, jerk, kinetic chain Δt, momentum follow-through)** + silhouette IoU + `mesh_penetration.external` (no-merge static set/prop node QA) + **executable `clip-edit`/`game-timing` `suggested_patches`**";
pub const OP_SCORE_REF_KEYS: &str = "`config`, `thresholds`, `contacts`, `mesh_penetration`, `markers`, `mass_preset`, `density_overrides`, `hitstops`, `impact_frames`, `impact_margin_frames`, `tracks`, `views2d`, `cameras`, `video`, `silhouette_size`, `bg_mode`, `shadow_suppress`";
pub const OP_SCORE_AGENTS_GOAL: &str = "반복";
pub const OP_SCORE_SCHEMA: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some("Measure animation physics, motion dynamics, and optional reference fit."),
    required: &["op", "model", "clip"],
    properties: &[
        FieldSpec {
            name: "allow_bone_stretch",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                title: Some("Bones exempt from bone_length_change_pct"),
                description: Some(
                    "Bone names (or \"*\") exempt from bone_length_change_pct; a segment is skipped when either end is listed (cartoon smear).",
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
                title: Some("Waive fall and com_drift for intended falls"),
                description: Some(
                    "Intentional fall/collapse acting: the fall and com_drift metrics are not_applicable (also accepted inside config).",
                ),
                default: Some(ConstVal::Bool(false)),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "allow_penetration",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                title: Some("Waive mesh_penetration_cm for intended overlap"),
                description: Some(
                    "Intentional interpenetration (stab, buried face): mesh_penetration_cm is not_applicable; mesh_penetrations stay listed without issues or patches (also accepted inside config). Use mesh_penetration.exclude_pairs to whitelist specific pairs/frames.",
                ),
                default: Some(ConstVal::Bool(false)),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "anomaly_crop_dir",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Folder the anomaly crop PNGs are written to. Omitted: <model dir>/anomaly_crops.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "anomaly_crop_limit",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some("Max crops rendered, most severe issues first."),
                default: Some(ConstVal::Num(3.0)),
                minimum: Some(1.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "anomaly_crop_size",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                title: Some("Anomaly crop PNG side, px"),
                description: Some(
                    "Side in px of each anomaly crop PNG (render_anomaly_crops), default 384, minimum 128 subject to image and memory checks.",
                ),
                default: Some(ConstVal::Num(384.0)),
                minimum: Some(128.0),
                ..SchemaSpec::EMPTY
            },
        },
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
            name: "bg_color",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some("Background, sRGB 0..255 (display value; not 0..1)."),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("integer"),
                    minimum: Some(0.0),
                    maximum: Some(255.0),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(3),
                max_items: Some(3),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "bg_mode",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("flat: one bg colour; bilinear: corner colours blended."),
                default: Some(ConstVal::Str("flat")),
                enum_vals: Some(&[ConstVal::Str("flat"), ConstVal::Str("bilinear")]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "bg_threshold",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "RGB distance from bg that makes a pixel foreground. Channels 0..255; omitted: 24.",
                ),
                default: Some(ConstVal::Num(24.0)),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "bone_roles",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                title: Some("Bone -> framing role, replacing the name rule"),
                description: Some(
                    "Bone name -> framing role, used instead of the name rule for that bone in every actor that has it. Name rule without an entry: whole words of the name (split at non-letters, case changes, letter/digit changes) - sword/blade/weapon/spear/staff/axe/bow/wand/hammer/gun/tip/prop -> weapon_tip, head/skull/jaw -> head, hand/wrist/palm -> hand (weapon_tip when a vertex is over 0.40 from the bone origin), foot/ankle/toe/paw -> foot, else body. A name no actor has is listed in adjusted (no_such_bone).",
                ),
                additional_properties: AddlProps::Schema(&SchemaSpec {
                    enum_vals: Some(&[
                        ConstVal::Str("head"),
                        ConstVal::Str("hand"),
                        ConstVal::Str("foot"),
                        ConstVal::Str("weapon_tip"),
                        ConstVal::Str("body"),
                    ]),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "camera",
            schema: SchemaSpec {
                description: Some("Camera the framing QA checks; enables framing QA."),
                ref_name: Some("camera_rig"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "camera_keys",
            schema: SchemaSpec {
                ref_name: Some("camera_keys_list"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "cameras",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Camera calibration JSON (panels, H). Projects the mesh for views2d and video.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "clip",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Animation clip name in the model to score. Its embedded formframe_qa is the base config.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "cloth_checks",
            schema: SchemaSpec {
                title: Some("Baked cloth settle, stretch & seam gap checks"),
                description: Some(
                    "Check baked cloth settle speed, edge stretch, transition jumps, and seam gaps.",
                ),
                ty: TypeSpec::One("array"),
                items: Some(&SchemaSpec {
                    ref_name: Some("cloth_check"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "config",
            schema: SchemaSpec {
                description: Some(
                    "QA config (inline or path) over clip formframe_qa. Its keys replace the clip's embedded QA keys.",
                ),
                one_of: &[
                    SchemaSpec {
                        ty: TypeSpec::One("string"),
                        ..SchemaSpec::EMPTY
                    },
                    SchemaSpec {
                        ref_name: Some("quality"),
                        ..SchemaSpec::EMPTY
                    },
                ],
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "contacts",
            schema: SchemaSpec {
                description: Some(
                    "Foot contact masks for kinetics. contact-detect doc or path; omitted: config feet masks, else auto-detected.",
                ),
                one_of: &[
                    SchemaSpec {
                        ty: TypeSpec::One("string"),
                        ..SchemaSpec::EMPTY
                    },
                    SchemaSpec {
                        ref_name: Some("contacts_doc"),
                        ..SchemaSpec::EMPTY
                    },
                ],
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "density_overrides",
            schema: SchemaSpec {
                title: Some("Per-bone density multiplier over preset rule"),
                ref_name: Some("density_overrides"),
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
            name: "floor",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "true: flag the camera eye too near the floor. Floor Y defaults to the model's lowest rest point; limit is near_clearance.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "floor_y",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Floor plane world Y (m) for camera clearance. Giving it enables the framing floor check.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "fov_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Default vertical FOV, deg; camera.fov_deg wins"),
                description: Some(
                    "Default vertical field of view in degrees (frame top to bottom; horizontal = 2*atan(tan(v/2) * width/height)), default 38; camera.fov_deg overrides it.",
                ),
                minimum: Some(1.0),
                exclusive_maximum: Some(179.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "fps",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Clip sampling rate for every check, frames/s. Omitted: 30."),
                minimum: Some(1.0),
                maximum: Some(240.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "framing_margin",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Edge inset, fraction of frame size. Landmarks inside it count as out of frame.",
                ),
                minimum: Some(0.0),
                maximum: Some(0.45),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "framing_qa",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "true runs camera framing QA into the score status. camera or camera_keys also enable it; result in framing_qa.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "grip_checks",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Hand-to-prop grip checks. Each adds a grip_checks row; failures add grip issues.",
                ),
                items: Some(&SchemaSpec {
                    ref_name: Some("grip_check"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "handheld_drift",
            schema: SchemaSpec {
                description: Some(
                    "Perlin drift on the framing-QA camera. Overrides camera.handheld_drift; true = defaults.",
                ),
                ref_name: Some("camera_handheld_drift"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "height",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                title: Some("Framing-QA frame height, px"),
                description: Some(
                    "Framing-QA frame height in px (default size); read only with framing_qa, camera or camera_keys.",
                ),
                minimum: Some(1.0),
                maximum: Some(8192.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "hitstops",
            schema: SchemaSpec {
                description: Some(
                    "Hitstop spans (output s) exempt from kinematic checks. Their frames +-1.5 are exempt; the mid frame is protected in patches.",
                ),
                ref_name: Some("hitstops"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "humanoid_rig",
            schema: SchemaSpec {
                title: Some("Role->bone map overriding auto-rig resolver"),
                description: Some(
                    "Role->bone map (inline or JSON path), e.g. {\"pelvis\":\"Root_Hips\"}; overrides the Mixamo/Unity/VRM/Unreal auto-rig resolver.",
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
            name: "impact_frames",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Hit frames exempt from kinematic checks. Each widened by impact_margin_frames; also protected in smoothing patches.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("integer"),
                    minimum: Some(0.0),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "impact_margin_frames",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                title: Some("Frames around impacts exempt from checks"),
                description: Some(
                    "Frames added on each side of every impact_frames entry and of hit_frame (request, config or the clip's formframe_qa); those frames and hitstops (+-1.5 frames) are exempt from the checks dynamics.kinematics.exempt_checks lists, reported as exempt_frames (\"12-15,20\").",
                ),
                default: Some(ConstVal::Num(2.0)),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "jump_checks",
            schema: SchemaSpec {
                title: Some("Single-frame actor-space jump/rotation checks"),
                description: Some(
                    "Fail when adjacent-frame joint step (cm) or rotation (deg) exceeds limits.",
                ),
                ty: TypeSpec::One("object"),
                additional_properties: AddlProps::Closed,
                properties: &[
                    FieldSpec {
                        name: "bones",
                        schema: SchemaSpec {
                            description: Some(
                                "Bone name substrings to check; omitted checks all skin joints.",
                            ),
                            ty: TypeSpec::One("array"),
                            items: Some(&SchemaSpec {
                                ty: TypeSpec::One("string"),
                                ..SchemaSpec::EMPTY
                            }),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "max_pos_cm",
                        schema: SchemaSpec {
                            description: Some("Max single-frame joint step in cm; default 10."),
                            ty: TypeSpec::One("number"),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "max_rot_deg",
                        schema: SchemaSpec {
                            description: Some(
                                "Max adjacent-frame local rotation change in deg; default 30.",
                            ),
                            ty: TypeSpec::One("number"),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                ],
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "line_of_action",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Two world XZ points (m) of the 180-degree line. Omitted: hips of actors 0 and 1.",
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
                min_items: Some(2),
                max_items: Some(2),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "line_of_action_rule",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                title: Some("true: line-of-action crossing fails framing"),
                description: Some(
                    "true: a cut whose camera eye changes side of the line of action sets framing status fail (gate: a line_of_action_180 issue). Default false: crossings are listed in line_of_action_violations and do not change status.",
                ),
                default: Some(ConstVal::Bool(false)),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "mapping",
            schema: SchemaSpec {
                description: Some(
                    "Reference joint -> model bone map. Inline or JSON path; omitted: inferred from the reference tracks.",
                ),
                one_of: &[
                    SchemaSpec {
                        ty: TypeSpec::One("string"),
                        ..SchemaSpec::EMPTY
                    },
                    SchemaSpec {
                        ref_name: Some("mapping"),
                        ..SchemaSpec::EMPTY
                    },
                ],
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "markers",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Points whose motion arcs dynamics reports. Bone, offset or mesh tip; omitted: config event_marker, else auto.",
                ),
                items: Some(&SchemaSpec {
                    ref_name: Some("marker"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "marks",
            schema: SchemaSpec {
                ref_name: Some("marks"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "mask_video",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Binary foreground mask video, used instead of keying. Must match the video's size and timestamps.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "mass_detail",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                title: Some("true: list every mass segment in mass_summary"),
                description: Some(
                    "true: dynamics.mass_summary.segments lists every mass segment (bone, mass_kg, volume_m3, density_kg_m3, inertia_kg_m2, is_prop, fallback_used) in node order.",
                ),
                default: Some(ConstVal::Bool(false)),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "mass_overrides_kg",
            schema: SchemaSpec {
                title: Some("Per-bone segment mass, kg; beats density"),
                ref_name: Some("mass_overrides_kg"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "mass_preset",
            schema: SchemaSpec {
                title: Some("Per-segment density rules of the mass model"),
                ref_name: Some("mass_preset"),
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
            name: "mesh_penetration",
            schema: SchemaSpec {
                description: Some(
                    "Mesh penetration scan options; false = off. Giving it also rates mesh_penetration_cm at warn 0, fail 0.",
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
                                name: "allow_self_penetration",
                                schema: SchemaSpec {
                                    ty: TypeSpec::One("array"),
                                    title: Some("Same-mesh part pairs allowed to interpenetrate"),
                                    description: Some(
                                        "Single-mesh anatomical part pairs allowed to touch/interpenetrate, e.g. [[\"LeftHand\",\"Head\"]] (face buried in hands); same item forms as exclude_pairs.",
                                    ),
                                    items: Some(&SchemaSpec {
                                        one_of: &[
                                            SchemaSpec {
                                                ty: TypeSpec::One("array"),
                                                items: Some(&SchemaSpec {
                                                    ty: TypeSpec::One("string"),
                                                    ..SchemaSpec::EMPTY
                                                }),
                                                min_items: Some(2),
                                                max_items: Some(2),
                                                ..SchemaSpec::EMPTY
                                            },
                                            SchemaSpec {
                                                ty: TypeSpec::One("object"),
                                                required: &["pair"],
                                                properties: &[
                                                    FieldSpec {
                                                        name: "frames",
                                                        schema: SchemaSpec {
                                                            ty: TypeSpec::One("array"),
                                                            description: Some(
                                                                "Inclusive [start, end] clip frames of the allowance. Omitted: whole clip.",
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
                                                        name: "pair",
                                                        schema: SchemaSpec {
                                                            ty: TypeSpec::One("array"),
                                                            description: Some(
                                                                "Two part names of one mesh allowed to touch. Substring, \"*\" any.",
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
                                            },
                                        ],
                                        ..SchemaSpec::EMPTY
                                    }),
                                    ..SchemaSpec::EMPTY
                                },
                            },
                            FieldSpec {
                                name: "baseline_frame",
                                schema: SchemaSpec {
                                    ty: TypeSpec::One("integer"),
                                    title: Some("Frame whose pair overlap is subtracted as rest"),
                                    description: Some(
                                        "Clip frame whose overlap of each pair is subtracted from its depth (rest_depth_cm). Default: the bind pose, the pose the skinned meshes were authored in (on an auto-rigged model the rest pose can differ from it).",
                                    ),
                                    minimum: Some(0.0),
                                    ..SchemaSpec::EMPTY
                                },
                            },
                            FieldSpec {
                                name: "enabled",
                                schema: SchemaSpec {
                                    ty: TypeSpec::One("boolean"),
                                    description: Some(
                                        "false skips the mesh penetration scan. Omitted: on.",
                                    ),
                                    ..SchemaSpec::EMPTY
                                },
                            },
                            FieldSpec {
                                name: "exclude_pairs",
                                schema: SchemaSpec {
                                    ty: TypeSpec::One("array"),
                                    title: Some("Mesh pairs allowed to interpenetrate"),
                                    description: Some(
                                        "Directorial whitelist of mesh pairs (name substrings, \"*\" wildcard) allowed to interpenetrate: [\"Sword\",\"Armor\"] for the whole clip or {\"pair\":[\"Sword\",\"Armor\"],\"frames\":[s,e]} for an inclusive frame span.",
                                    ),
                                    items: Some(&SchemaSpec {
                                        one_of: &[
                                            SchemaSpec {
                                                ty: TypeSpec::One("array"),
                                                items: Some(&SchemaSpec {
                                                    ty: TypeSpec::One("string"),
                                                    ..SchemaSpec::EMPTY
                                                }),
                                                min_items: Some(2),
                                                max_items: Some(2),
                                                ..SchemaSpec::EMPTY
                                            },
                                            SchemaSpec {
                                                ty: TypeSpec::One("object"),
                                                required: &["pair"],
                                                properties: &[
                                                    FieldSpec {
                                                        name: "frames",
                                                        schema: SchemaSpec {
                                                            ty: TypeSpec::One("array"),
                                                            description: Some(
                                                                "Inclusive [start, end] clip frames of the allowance. Omitted: whole clip.",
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
                                                        name: "pair",
                                                        schema: SchemaSpec {
                                                            ty: TypeSpec::One("array"),
                                                            description: Some(
                                                                "Two mesh name substrings allowed to interpenetrate. \"*\" matches any.",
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
                                            },
                                        ],
                                        ..SchemaSpec::EMPTY
                                    }),
                                    ..SchemaSpec::EMPTY
                                },
                            },
                            FieldSpec {
                                name: "external",
                                schema: SchemaSpec {
                                    description: Some(
                                        "External static GLB/glTF set or prop models checked against this actor. Checked without merging GLB files.",
                                    ),
                                    ty: TypeSpec::One("array"),
                                    items: Some(&SchemaSpec {
                                        ty: TypeSpec::One("object"),
                                        additional_properties: AddlProps::Closed,
                                        required: &["model"],
                                        properties: &[
                                            FieldSpec {
                                                name: "model",
                                                schema: SchemaSpec {
                                                    ty: TypeSpec::One("string"),
                                                    description: Some(
                                                        "Static set or prop GLB/glTF path.",
                                                    ),
                                                    ..SchemaSpec::EMPTY
                                                },
                                            },
                                            FieldSpec {
                                                name: "nodes",
                                                schema: SchemaSpec {
                                                    ty: TypeSpec::One("array"),
                                                    items: Some(&SchemaSpec {
                                                        ty: TypeSpec::One("string"),
                                                        ..SchemaSpec::EMPTY
                                                    }),
                                                    description: Some(
                                                        "Node or mesh names to include; omitted checks all meshes in the file.",
                                                    ),
                                                    ..SchemaSpec::EMPTY
                                                },
                                            },
                                            FieldSpec {
                                                name: "offset",
                                                schema: SchemaSpec {
                                                    ty: TypeSpec::One("array"),
                                                    items: Some(&SchemaSpec {
                                                        ty: TypeSpec::One("number"),
                                                        ..SchemaSpec::EMPTY
                                                    }),
                                                    min_items: Some(3),
                                                    max_items: Some(3),
                                                    description: Some(
                                                        "World translation [x, y, z] in metres.",
                                                    ),
                                                    ..SchemaSpec::EMPTY
                                                },
                                            },
                                            FieldSpec {
                                                name: "rot_deg",
                                                schema: SchemaSpec {
                                                    ty: TypeSpec::One("array"),
                                                    items: Some(&SchemaSpec {
                                                        ty: TypeSpec::One("number"),
                                                        ..SchemaSpec::EMPTY
                                                    }),
                                                    min_items: Some(3),
                                                    max_items: Some(3),
                                                    description: Some(
                                                        "World Euler ZYX rotation [x, y, z] in degrees.",
                                                    ),
                                                    ..SchemaSpec::EMPTY
                                                },
                                            },
                                            FieldSpec {
                                                name: "scale",
                                                schema: SchemaSpec {
                                                    ty: TypeSpec::One("array"),
                                                    items: Some(&SchemaSpec {
                                                        ty: TypeSpec::One("number"),
                                                        ..SchemaSpec::EMPTY
                                                    }),
                                                    min_items: Some(3),
                                                    max_items: Some(3),
                                                    description: Some(
                                                        "World scale [x, y, z] multiplier.",
                                                    ),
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
                                name: "mesh_pairs",
                                schema: SchemaSpec {
                                    ty: TypeSpec::One("array"),
                                    description: Some(
                                        "Only these mesh name pairs are checked. Substring, \"*\" any; omitted: every pair with a skinned mesh.",
                                    ),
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
                            },
                            FieldSpec {
                                name: "min_depth_cm",
                                schema: SchemaSpec {
                                    ty: TypeSpec::One("number"),
                                    description: Some(
                                        "Penetrations shallower than this (cm) are ignored. Omitted: 0.3.",
                                    ),
                                    minimum: Some(0.01),
                                    ..SchemaSpec::EMPTY
                                },
                            },
                            FieldSpec {
                                name: "self_collision",
                                schema: SchemaSpec {
                                    ty: TypeSpec::One("boolean"),
                                    description: Some(
                                        "Check non-adjacent parts of one skinned mesh. Omitted: on.",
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
            name: "model",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "glTF/GLB file whose clip is scored. Its folder also holds default anomaly crops.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "near_clearance",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Min camera-eye gap (world m) to floor and bones. Closer counts as a camera penetration.",
                ),
                minimum: Some(0.0),
                maximum: Some(5.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "op",
            schema: SchemaSpec {
                const_val: Some(ConstVal::Str("score")),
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
                title: Some("gate: PASS/FAIL/WARN failure list"),
                description: Some(
                    "gate: {status PASS|FAIL|WARN, frames_checked, failures[{code, metric, target|pair, frames \"12-18,24\", peak_frame, max_val, focus_pos, fix?}], omitted_count}. fix is an advisory hint: mesh_penetration_cm {move, escape_vector_cm:[dx,dy,dz]}; grip {snap_vector_cm:[dx,dy,dz]} or {palm_clearance_cm_delta}. A synchronous score gate CLI reply fits 1800 bytes. Extra rows count toward omitted_count. A FAIL verdict exits 0.",
                ),
                enum_vals: Some(&[ConstVal::Str("advisory"), ConstVal::Str("gate")]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "part_bones",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "Part name -> bones, overriding name-based parts. A bone may sit under one part only; parts label silhouette IoU.",
                ),
                additional_properties: AddlProps::Schema(&SchemaSpec {
                    ty: TypeSpec::One("array"),
                    items: Some(&SchemaSpec {
                        ty: TypeSpec::One("string"),
                        ..SchemaSpec::EMPTY
                    }),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "render_anomaly_crops",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "true renders PNG close-ups of the worst issues. At each issue's peak frame; needs model.",
                ),
                default: Some(ConstVal::Bool(false)),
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
            name: "shadow_chroma",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Max chroma gap from background to count as shadow."),
                default: Some(ConstVal::Num(0.065)),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "shadow_suppress",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some("true: darker same-hue pixels count as background."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "silhouette_panels",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Camera panels used for silhouette QA. Omitted: every panel inside the video width.",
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
            name: "silhouette_parts",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some("false drops per-part IoU from silhouette frames."),
                default: Some(ConstVal::Bool(true)),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "silhouette_size",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                title: Some("Silhouette QA mask raster side, px"),
                description: Some(
                    "Side in px of the silhouette QA mask raster, default 96; copied to work_size in the suggested silhouette-fit patch.",
                ),
                default: Some(ConstVal::Num(96.0)),
                minimum: Some(32.0),
                maximum: Some(512.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "size",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                title: Some("Framing-QA frame width/height default, px"),
                description: Some(
                    "Framing-QA frame width and height default in px, positive, default 512 (read only with framing_qa, camera or camera_keys).",
                ),
                minimum: Some(1.0),
                maximum: Some(8192.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "source_frames",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Reference frame per clip frame, one entry each. Omitted: frame x source fps / fps.",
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
            name: "support_checks",
            schema: SchemaSpec {
                title: Some("Skinned-vertex contact, handoff & clearance checks"),
                description: Some(
                    "Check skinned body-part vertices vs box, point, or external set surfaces.",
                ),
                ty: TypeSpec::One("array"),
                items: Some(&SchemaSpec {
                    ref_name: Some("support_check"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "thresholds",
            schema: SchemaSpec {
                description: Some(
                    "Metric bounds replacing bundled entries per key. Inline or JSON path; a null entry leaves that metric unrated.",
                ),
                one_of: &[
                    SchemaSpec {
                        ty: TypeSpec::One("string"),
                        ..SchemaSpec::EMPTY
                    },
                    SchemaSpec {
                        ref_name: Some("qa_thresholds"),
                        ..SchemaSpec::EMPTY
                    },
                ],
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "tracks",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("3D reference joint tracks file. Enables bone_dir_error_deg."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "unit_scale_to_cm",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Centimetres per model unit. Defaults to 100 times config.meters_per_unit (100 for metre models). An explicit value adds camera_clearance_cm beside each camera_penetration_cm in the framing gate.",
                ),
                exclusive_minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "video",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("Reference video for silhouette IoU vs the mesh."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "views2d",
            schema: SchemaSpec {
                description: Some(
                    "2D landmark tracks per camera panel. Enables reproj_error_px; needs cameras.",
                ),
                one_of: &[
                    SchemaSpec {
                        ty: TypeSpec::One("string"),
                        description: Some(
                            "path to a views .json manifest, or to one .npz track when cameras has one panel",
                        ),
                        ..SchemaSpec::EMPTY
                    },
                    SchemaSpec {
                        ref_name: Some("views_2d"),
                        ..SchemaSpec::EMPTY
                    },
                    SchemaSpec {
                        description: Some("one panel's track when cameras has a single panel"),
                        ref_name: Some("track_2d_doc"),
                        ..SchemaSpec::EMPTY
                    },
                ],
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "weapon_tips",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Extra tip points framing QA keeps in frame. Each is a bone plus local offset.",
                ),
                items: Some(&SchemaSpec {
                    ref_name: Some("weapon_tip_marker"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "width",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some("Framing-QA frame width in px. Omitted: size."),
                minimum: Some(1.0),
                maximum: Some(8192.0),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const OP_DIFF_REF_GROUP: RefGroup = RefGroup::D;
pub const OP_DIFF_REF_DESC: &str =
    "Compare up to 15 clips against a baseline (bone rotation, marker trails, timing)";
pub const OP_DIFF_REF_KEYS: &str = "`clips`, `markers`, `fps`";
pub const OP_DIFF_AGENTS_GOAL: &str = "반복";
pub const OP_DIFF_SCHEMA: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some("Compare animation clips with a baseline for motion and timing differences."),
    required: &["op", "model", "clips"],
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
            name: "clips",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Reference take first, then one or more takes compared against it.",
                ),
                items: Some(&SchemaSpec {
                    ref_name: Some("take"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(2),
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
            name: "fps",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Sampling rate for the comparison; default 30."),
                minimum: Some(1.0),
                maximum: Some(240.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "markers",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some("Bone points whose world paths are compared, in cm."),
                items: Some(&SchemaSpec {
                    ref_name: Some("marker"),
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
            name: "meters_per_unit",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Model unit size in m for cm marker distances; default 1."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "model",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("Rigged glTF/GLB whose clips are compared."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "op",
            schema: SchemaSpec {
                const_val: Some(ConstVal::Str("diff")),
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
                    "gate = PASS/WARN/FAIL with frames past thresholds; advisory = summary stats.",
                ),
                enum_vals: Some(&[ConstVal::Str("advisory"), ConstVal::Str("gate")]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "thresholds",
            schema: SchemaSpec {
                title: Some("Gate warn/fail for pose and marker diffs"),
                description: Some(
                    "Gate bounds pose_diff_deg and marker_diff_cm (built-in warn 5 / fail 25 deg and warn 5 / fail 15 cm), merged per key with the built-in table.",
                ),
                one_of: &[
                    SchemaSpec {
                        ty: TypeSpec::One("string"),
                        ..SchemaSpec::EMPTY
                    },
                    SchemaSpec {
                        ref_name: Some("qa_thresholds"),
                        ..SchemaSpec::EMPTY
                    },
                ],
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const OP_JOB_STATUS_REF_GROUP: RefGroup = RefGroup::D;
pub const OP_JOB_STATUS_REF_DESC: &str =
    "Query status, elapsed time, and rendered frame progress of an async job";
pub const OP_JOB_STATUS_REF_KEYS: &str = "`job_id`";
pub const OP_JOB_STATUS_AGENTS_GOAL: &str = "반복";
pub const OP_JOB_STATUS_SCHEMA: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some("Report an asynchronous job's status and progress."),
    required: &["op", "job_id"],
    properties: &[
        FieldSpec {
            name: "job_id",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("Async job id returned when the job was queued."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "op",
            schema: SchemaSpec {
                const_val: Some(ConstVal::Str("job-status")),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const OP_JOB_WAIT_REF_GROUP: RefGroup = RefGroup::D;
pub const OP_JOB_WAIT_REF_DESC: &str =
    "Poll-free wait on one or many async jobs (`any: true` wakes on first completion)";
pub const OP_JOB_WAIT_REF_KEYS: &str = "`job_id`, `job_ids`, `any`, `timeout_ms`";
pub const OP_JOB_WAIT_AGENTS_GOAL: &str = "반복";
pub const OP_JOB_WAIT_SCHEMA: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some("Wait for one or more asynchronous jobs to finish."),
    required: &["op"],
    properties: &[
        FieldSpec {
            name: "any",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some("Wake on the first terminal job among the requested IDs."),
                default: Some(ConstVal::Bool(false)),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "job_id",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("Job to wait for; use job_ids for several."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "job_ids",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Several jobs to wait for; not with job_id. Waits for all unless any is true.",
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
            name: "op",
            schema: SchemaSpec {
                const_val: Some(ConstVal::Str("job-wait")),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "timeout_ms",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some(
                    "Max wait in ms; omitted = wait until done. On timeout the result has timed_out true.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    one_of: &[
        SchemaSpec {
            required: &["job_id"],
            ..SchemaSpec::EMPTY
        },
        SchemaSpec {
            required: &["job_ids"],
            ..SchemaSpec::EMPTY
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const OP_JOB_CANCEL_REF_GROUP: RefGroup = RefGroup::D;
pub const OP_JOB_CANCEL_REF_DESC: &str =
    "Cancel a running async job and clean up child `ffmpeg` processes & partial outputs";
pub const OP_JOB_CANCEL_REF_KEYS: &str = "`job_id`";
pub const OP_JOB_CANCEL_AGENTS_GOAL: &str = "반복";
pub const OP_JOB_CANCEL_SCHEMA: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some("Cancel an asynchronous job and clean up partial outputs."),
    required: &["op", "job_id"],
    properties: &[
        FieldSpec {
            name: "job_id",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "ID of the async job to cancel; jobs it spawned are canceled too. A finished job is left as is.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "op",
            schema: SchemaSpec {
                const_val: Some(ConstVal::Str("job-cancel")),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const OP_JOB_LIST_REF_GROUP: RefGroup = RefGroup::D;
pub const OP_JOB_LIST_REF_DESC: &str =
    "List async jobs held by the daemon (scales `1,024..=4,096` records)";
pub const OP_JOB_LIST_REF_KEYS: &str = "`status`";
pub const OP_JOB_LIST_AGENTS_GOAL: &str = "반복";
pub const OP_JOB_LIST_SCHEMA: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some("List asynchronous jobs held by the daemon."),
    required: &["op"],
    properties: &[
        FieldSpec {
            name: "op",
            schema: SchemaSpec {
                const_val: Some(ConstVal::Str("job-list")),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "status",
            schema: SchemaSpec {
                description: Some("Lists only jobs in this state; omitted = all jobs."),
                enum_vals: Some(&[
                    ConstVal::Str("queued"),
                    ConstVal::Str("running"),
                    ConstVal::Str("done"),
                    ConstVal::Str("failed"),
                    ConstVal::Str("canceled"),
                ]),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const FACET_CLOTH_CHECK: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    additional_properties: AddlProps::Closed,
    required: &["meshes"],
    properties: &[
        FieldSpec {
            name: "baseline_frame",
            schema: SchemaSpec {
                description: Some("Reference frame for edge lengths and seam pairs."),
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "frames",
            schema: SchemaSpec {
                description: Some("Inclusive [start, end] clip frames to evaluate."),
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
        },
        FieldSpec {
            name: "label",
            schema: SchemaSpec {
                description: Some("Row label in cloth_checks output."),
                ty: TypeSpec::One("string"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "max_seam_gap_mm",
            schema: SchemaSpec {
                description: Some(
                    "Fail if matched seam boundary separation exceeds this limit (mm).",
                ),
                ty: TypeSpec::One("number"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "max_settle_speed_m_s",
            schema: SchemaSpec {
                description: Some(
                    "Fail if settle_end_frame max vertex speed exceeds this limit (m/s).",
                ),
                ty: TypeSpec::One("number"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "max_step_mm",
            schema: SchemaSpec {
                description: Some(
                    "Fail if single-frame vertex displacement exceeds this limit (mm).",
                ),
                ty: TypeSpec::One("number"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "max_stretch_ratio",
            schema: SchemaSpec {
                description: Some(
                    "Fail if any triangle edge exceeds rest length times this ratio.",
                ),
                ty: TypeSpec::One("number"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "meshes",
            schema: SchemaSpec {
                description: Some(
                    "Node/mesh name substrings selecting baked cloth or strap meshes.",
                ),
                ty: TypeSpec::One("array"),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("string"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(1),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "seam_meshes",
            schema: SchemaSpec {
                description: Some(
                    "Two node substrings [a, b] checked for seam boundary gap in mm.",
                ),
                ty: TypeSpec::One("array"),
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
            name: "seam_rest_max_mm",
            schema: SchemaSpec {
                description: Some(
                    "Max baseline vertex distance (mm) forming a seam pair; default 10.",
                ),
                ty: TypeSpec::One("number"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "settle_end_frame",
            schema: SchemaSpec {
                description: Some("Frame index where initial settle RMS/max speed is measured."),
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "transition_frames",
            schema: SchemaSpec {
                description: Some(
                    "Pin/release frames where before/after vertex displacement is reported.",
                ),
                ty: TypeSpec::One("array"),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("integer"),
                    minimum: Some(0.0),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_GRIP_CHECK: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    required: &["hand_bone"],
    properties: &[
        FieldSpec {
            name: "active_frames",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some("[start, end] frames checked, inclusive; default every frame."),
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
            name: "expected_rel_rot",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                title: Some("Expected hand rotation relative to the prop"),
                description: Some(
                    "Quaternion [x,y,z,w] of the hand relative to rot_ref_node: inverse(q_ref) * q_hand, from world rotations.",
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
            name: "hand_bone",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Hand bone checked, by node name or hand role (hand.R, RightHand).",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "hand_offset",
            schema: SchemaSpec {
                description: Some("Grip point in the hand bone's local frame."),
                ref_name: Some("shot_vector"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "id",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("Row name of this check in the report; default grip_<index>."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "lock_initial_grip_rotation",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "true: the hand-to-prop rotation at the first active frame becomes expected. Ignored when expected_rel_rot is given.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "max_angle_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Fail when hand-to-prop rotation strays from expected by more (deg). Default 15; needs expected_rel_rot or lock_initial_grip_rotation.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "max_distance_cm",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Fail when the hand point is farther than this from the anchor or socket (cm). Default 1.5; also the default max_gap_cm.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "max_gap_cm",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "surface_contact: fail when the nearest hand vertex is farther off the prop (cm). Default max_distance_cm.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "max_penetration_cm",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "surface_contact: fail when hand vertices sink deeper into the prop (cm). Default 0.5.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "mode",
            schema: SchemaSpec {
                description: Some(
                    "surface_contact tests hand skin gap and sinking against the prop mesh. Other values: socket when prop_socket is set, else local_anchor point distance.",
                ),
                enum_vals: Some(&[
                    ConstVal::Str("local_anchor"),
                    ConstVal::Str("socket"),
                    ConstVal::Str("surface_contact"),
                ]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "prop",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Prop mesh or node name the hand holds (mesh names match by substring).",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "prop_anchor",
            schema: SchemaSpec {
                description: Some(
                    "Grip point in the prop node's local frame (local_anchor); default origin.",
                ),
                ref_name: Some("shot_vector"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "prop_socket",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Node the hand point must reach (socket mode). prop defaults to its parent.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const FACET_RESULT_BATCH: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    required: &["actions"],
    properties: &[FieldSpec {
        name: "actions",
        schema: SchemaSpec {
            ty: TypeSpec::One("array"),
            description: Some(
                "Per action {name, version, steps}. steps[]: {id, op, status (executed|cached|planned|skipped), product, receipt} (an async step: its job record with id, product, receipt) plus, when present: adjusted (the step's rows), frames_report and sheet (a shot step's result keys), warnings (from metrics.warnings and result.warnings), marks (dry run: the step's plan marks, pending rows frame null). A shot step without frames_report runs with frames_report {\"rows\": 3}.",
            ),
            ..SchemaSpec::EMPTY
        },
    }],
    ..SchemaSpec::EMPTY
};

pub const FACET_RESULT_DIFF: SchemaSpec = SchemaSpec {
    one_of: &[
        SchemaSpec {
            ty: TypeSpec::One("object"),
            required: &[
                "duration_delta_s",
                "peak_speed_frame_delta",
                "bones",
                "markers",
            ],
            properties: &[
                FieldSpec {
                    name: "bones",
                    schema: SchemaSpec {
                        ty: TypeSpec::One("array"),
                        ..SchemaSpec::EMPTY
                    },
                },
                FieldSpec {
                    name: "duration_delta_s",
                    schema: SchemaSpec {
                        ty: TypeSpec::One("number"),
                        ..SchemaSpec::EMPTY
                    },
                },
                FieldSpec {
                    name: "markers",
                    schema: SchemaSpec {
                        ty: TypeSpec::One("array"),
                        ..SchemaSpec::EMPTY
                    },
                },
                FieldSpec {
                    name: "peak_speed_frame_delta",
                    schema: SchemaSpec {
                        ty: TypeSpec::Many(&["number", "null"]),
                        ..SchemaSpec::EMPTY
                    },
                },
            ],
            ..SchemaSpec::EMPTY
        },
        SchemaSpec {
            ty: TypeSpec::One("object"),
            required: &["reference", "comparisons"],
            properties: &[
                FieldSpec {
                    name: "comparisons",
                    schema: SchemaSpec {
                        ty: TypeSpec::One("array"),
                        items: Some(&SchemaSpec {
                            ty: TypeSpec::One("object"),
                            required: &[
                                "duration_delta_s",
                                "peak_speed_frame_delta",
                                "bones",
                                "markers",
                            ],
                            properties: &[
                                FieldSpec {
                                    name: "bones",
                                    schema: SchemaSpec {
                                        ty: TypeSpec::One("array"),
                                        ..SchemaSpec::EMPTY
                                    },
                                },
                                FieldSpec {
                                    name: "duration_delta_s",
                                    schema: SchemaSpec {
                                        ty: TypeSpec::One("number"),
                                        ..SchemaSpec::EMPTY
                                    },
                                },
                                FieldSpec {
                                    name: "markers",
                                    schema: SchemaSpec {
                                        ty: TypeSpec::One("array"),
                                        ..SchemaSpec::EMPTY
                                    },
                                },
                                FieldSpec {
                                    name: "peak_speed_frame_delta",
                                    schema: SchemaSpec {
                                        ty: TypeSpec::Many(&["number", "null"]),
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
                    name: "reference",
                    schema: SchemaSpec {
                        description: Some("clips[0] as given."),
                        ref_name: Some("take"),
                        ..SchemaSpec::EMPTY
                    },
                },
            ],
            ..SchemaSpec::EMPTY
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_RESULT_JOB_CANCEL: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    required: &["job_id", "op", "status", "planned_output", "elapsed_s"],
    properties: &[
        FieldSpec {
            name: "elapsed_s",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "error",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "job_id",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "metrics",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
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
            name: "progress",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                properties: &[
                    FieldSpec {
                        name: "done",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("integer"),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "total",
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
            name: "result",
            schema: SchemaSpec {
                description: Some("Free-form: the finished job's op result."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "status",
            schema: SchemaSpec {
                enum_vals: Some(&[
                    ConstVal::Str("queued"),
                    ConstVal::Str("running"),
                    ConstVal::Str("done"),
                    ConstVal::Str("failed"),
                    ConstVal::Str("canceled"),
                ]),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_RESULT_JOB_LIST: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    required: &["jobs"],
    properties: &[FieldSpec {
        name: "jobs",
        schema: SchemaSpec {
            ty: TypeSpec::One("array"),
            items: Some(&SchemaSpec {
                ref_name: Some("result_job-status"),
                ..SchemaSpec::EMPTY
            }),
            ..SchemaSpec::EMPTY
        },
    }],
    ..SchemaSpec::EMPTY
};

pub const FACET_RESULT_JOB_STATUS: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    required: &["job_id", "op", "status", "planned_output", "elapsed_s"],
    properties: &[
        FieldSpec {
            name: "elapsed_s",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "error",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "job_id",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "metrics",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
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
            name: "progress",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                properties: &[
                    FieldSpec {
                        name: "done",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("integer"),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "total",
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
            name: "result",
            schema: SchemaSpec {
                description: Some("Free-form: the finished job's op result."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "status",
            schema: SchemaSpec {
                enum_vals: Some(&[
                    ConstVal::Str("queued"),
                    ConstVal::Str("running"),
                    ConstVal::Str("done"),
                    ConstVal::Str("failed"),
                    ConstVal::Str("canceled"),
                ]),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_RESULT_JOB_WAIT: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    required: &["jobs", "completed_ids", "all_done", "timed_out"],
    properties: &[
        FieldSpec {
            name: "all_done",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "completed_ids",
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
            name: "jobs",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                items: Some(&SchemaSpec {
                    ref_name: Some("result_job-status"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "timed_out",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_RESULT_SCORE: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some("Detail contains per-foot displacement, number of contact samples, observed event frame, longest hold, duration ratio and flagged angle frames."),
    required: &["status", "clip", "frames", "duration_s", "metrics", "detail", "apparel_method"],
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
        FieldSpec { name: "apparel_method", schema: SchemaSpec {
            ty: TypeSpec::One("string"),
            ..SchemaSpec::EMPTY
        } },
        FieldSpec { name: "arc_metrics", schema: SchemaSpec {
            ty: TypeSpec::One("object"),
            ..SchemaSpec::EMPTY
        } },
        FieldSpec { name: "clip", schema: SchemaSpec {
            ty: TypeSpec::One("string"),
            ..SchemaSpec::EMPTY
        } },
        FieldSpec { name: "detail", schema: SchemaSpec {
            ty: TypeSpec::One("object"),
            properties: &[
                FieldSpec { name: "bone_dir_error_deg", schema: SchemaSpec {
                    ty: TypeSpec::One("object"),
                    properties: &[
                        FieldSpec { name: "mean", schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            ..SchemaSpec::EMPTY
                        } },
                        FieldSpec { name: "peak", schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            ..SchemaSpec::EMPTY
                        } },
                        FieldSpec { name: "samples", schema: SchemaSpec {
                            ty: TypeSpec::One("integer"),
                            ..SchemaSpec::EMPTY
                        } },
                    ],
                    ..SchemaSpec::EMPTY
                } },
                FieldSpec { name: "reproj_error_px", schema: SchemaSpec {
                    ty: TypeSpec::One("object"),
                    properties: &[
                        FieldSpec { name: "mean", schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            ..SchemaSpec::EMPTY
                        } },
                        FieldSpec { name: "peak", schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            ..SchemaSpec::EMPTY
                        } },
                        FieldSpec { name: "samples", schema: SchemaSpec {
                            ty: TypeSpec::One("integer"),
                            ..SchemaSpec::EMPTY
                        } },
                    ],
                    ..SchemaSpec::EMPTY
                } },
                FieldSpec { name: "silhouette", schema: SchemaSpec {
                    ty: TypeSpec::One("object"),
                    properties: &[
                        FieldSpec { name: "f0_shift_px", schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            ..SchemaSpec::EMPTY
                        } },
                        FieldSpec { name: "max_shift_frame", schema: SchemaSpec {
                            ty: TypeSpec::One("integer"),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        } },
                        FieldSpec { name: "max_shift_px", schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            ..SchemaSpec::EMPTY
                        } },
                        FieldSpec { name: "mean_iou_pct", schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            minimum: Some(0.0),
                            maximum: Some(100.0),
                            ..SchemaSpec::EMPTY
                        } },
                        FieldSpec { name: "mean_shift_px", schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            ..SchemaSpec::EMPTY
                        } },
                        FieldSpec { name: "min_iou_frame", schema: SchemaSpec {
                            ty: TypeSpec::One("integer"),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        } },
                        FieldSpec { name: "min_iou_pct", schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            minimum: Some(0.0),
                            maximum: Some(100.0),
                            ..SchemaSpec::EMPTY
                        } },
                        FieldSpec { name: "panel_reliability", schema: SchemaSpec {
                            ref_name: Some("panel_reliability"),
                            ..SchemaSpec::EMPTY
                        } },
                        FieldSpec { name: "parts", schema: SchemaSpec {
                            ty: TypeSpec::One("object"),
                            additional_properties: AddlProps::Schema(&SchemaSpec {
                                ty: TypeSpec::One("object"),
                                properties: &[
                                    FieldSpec { name: "max_shift_frame", schema: SchemaSpec {
                                        ty: TypeSpec::One("integer"),
                                        ..SchemaSpec::EMPTY
                                    } },
                                    FieldSpec { name: "max_shift_px", schema: SchemaSpec {
                                        ty: TypeSpec::One("number"),
                                        ..SchemaSpec::EMPTY
                                    } },
                                    FieldSpec { name: "mean_boundary_err_px", schema: SchemaSpec {
                                        ty: TypeSpec::One("number"),
                                        ..SchemaSpec::EMPTY
                                    } },
                                    FieldSpec { name: "mean_coverage_pct", schema: SchemaSpec {
                                        ty: TypeSpec::One("number"),
                                        ..SchemaSpec::EMPTY
                                    } },
                                    FieldSpec { name: "mean_local_iou_pct", schema: SchemaSpec {
                                        ty: TypeSpec::One("number"),
                                        ..SchemaSpec::EMPTY
                                    } },
                                    FieldSpec { name: "mean_shift_px", schema: SchemaSpec {
                                        ty: TypeSpec::One("number"),
                                        ..SchemaSpec::EMPTY
                                    } },
                                    FieldSpec { name: "min_frame", schema: SchemaSpec {
                                        ty: TypeSpec::One("integer"),
                                        ..SchemaSpec::EMPTY
                                    } },
                                    FieldSpec { name: "min_local_iou_pct", schema: SchemaSpec {
                                        ty: TypeSpec::One("number"),
                                        ..SchemaSpec::EMPTY
                                    } },
                                    FieldSpec { name: "per_panel", schema: SchemaSpec {
                                        ty: TypeSpec::One("object"),
                                        additional_properties: AddlProps::Schema(&SchemaSpec {
                                            ty: TypeSpec::One("object"),
                                            properties: &[
                                                FieldSpec { name: "mean_coverage_pct", schema: SchemaSpec {
                                                    ty: TypeSpec::One("number"),
                                                    ..SchemaSpec::EMPTY
                                                } },
                                                FieldSpec { name: "mean_local_iou_pct", schema: SchemaSpec {
                                                    ty: TypeSpec::One("number"),
                                                    ..SchemaSpec::EMPTY
                                                } },
                                                FieldSpec { name: "mean_shift_px", schema: SchemaSpec {
                                                    ty: TypeSpec::One("number"),
                                                    ..SchemaSpec::EMPTY
                                                } },
                                            ],
                                            ..SchemaSpec::EMPTY
                                        }),
                                        ..SchemaSpec::EMPTY
                                    } },
                                ],
                                ..SchemaSpec::EMPTY
                            }),
                            ..SchemaSpec::EMPTY
                        } },
                        FieldSpec { name: "per_frame", schema: SchemaSpec {
                            ty: TypeSpec::One("array"),
                            items: Some(&SchemaSpec {
                                ty: TypeSpec::One("object"),
                                properties: &[
                                    FieldSpec { name: "frame", schema: SchemaSpec {
                                        ty: TypeSpec::One("integer"),
                                        minimum: Some(0.0),
                                        ..SchemaSpec::EMPTY
                                    } },
                                    FieldSpec { name: "mean_iou_pct", schema: SchemaSpec {
                                        ty: TypeSpec::One("number"),
                                        ..SchemaSpec::EMPTY
                                    } },
                                    FieldSpec { name: "mean_shift_px", schema: SchemaSpec {
                                        ty: TypeSpec::One("number"),
                                        ..SchemaSpec::EMPTY
                                    } },
                                    FieldSpec { name: "panels", schema: SchemaSpec {
                                        ty: TypeSpec::One("object"),
                                        additional_properties: AddlProps::Schema(&SchemaSpec {
                                            ty: TypeSpec::One("object"),
                                            properties: &[
                                                FieldSpec { name: "iou_pct", schema: SchemaSpec {
                                                    ty: TypeSpec::One("number"),
                                                    ..SchemaSpec::EMPTY
                                                } },
                                                FieldSpec { name: "shift_px", schema: SchemaSpec {
                                                    ty: TypeSpec::One("number"),
                                                    ..SchemaSpec::EMPTY
                                                } },
                                                FieldSpec { name: "shift_xy_px", schema: SchemaSpec {
                                                    ty: TypeSpec::One("array"),
                                                    items: Some(&SchemaSpec {
                                                        ty: TypeSpec::One("number"),
                                                        ..SchemaSpec::EMPTY
                                                    }),
                                                    ..SchemaSpec::EMPTY
                                                } },
                                            ],
                                            ..SchemaSpec::EMPTY
                                        }),
                                        ..SchemaSpec::EMPTY
                                    } },
                                    FieldSpec { name: "parts", schema: SchemaSpec {
                                        ty: TypeSpec::One("object"),
                                        additional_properties: AddlProps::Schema(&SchemaSpec {
                                            ty: TypeSpec::One("object"),
                                            properties: &[
                                                FieldSpec { name: "boundary_err_px", schema: SchemaSpec {
                                                    ty: TypeSpec::One("number"),
                                                    ..SchemaSpec::EMPTY
                                                } },
                                                FieldSpec { name: "coverage_pct", schema: SchemaSpec {
                                                    ty: TypeSpec::One("number"),
                                                    ..SchemaSpec::EMPTY
                                                } },
                                                FieldSpec { name: "local_iou_pct", schema: SchemaSpec {
                                                    ty: TypeSpec::One("number"),
                                                    ..SchemaSpec::EMPTY
                                                } },
                                                FieldSpec { name: "shift_px", schema: SchemaSpec {
                                                    ty: TypeSpec::One("number"),
                                                    ..SchemaSpec::EMPTY
                                                } },
                                                FieldSpec { name: "shift_xy_px", schema: SchemaSpec {
                                                    ty: TypeSpec::One("array"),
                                                    items: Some(&SchemaSpec {
                                                        ty: TypeSpec::One("number"),
                                                        ..SchemaSpec::EMPTY
                                                    }),
                                                    min_items: Some(2),
                                                    max_items: Some(2),
                                                    ..SchemaSpec::EMPTY
                                                } },
                                            ],
                                            ..SchemaSpec::EMPTY
                                        }),
                                        ..SchemaSpec::EMPTY
                                    } },
                                    FieldSpec { name: "source_frame", schema: SchemaSpec {
                                        ty: TypeSpec::One("integer"),
                                        minimum: Some(0.0),
                                        ..SchemaSpec::EMPTY
                                    } },
                                ],
                                ..SchemaSpec::EMPTY
                            }),
                            ..SchemaSpec::EMPTY
                        } },
                        FieldSpec { name: "per_panel", schema: SchemaSpec {
                            ty: TypeSpec::One("object"),
                            additional_properties: AddlProps::Schema(&SchemaSpec {
                                ty: TypeSpec::One("object"),
                                properties: &[
                                    FieldSpec { name: "f0_shift_px", schema: SchemaSpec {
                                        ty: TypeSpec::One("number"),
                                        ..SchemaSpec::EMPTY
                                    } },
                                    FieldSpec { name: "max_shift_px", schema: SchemaSpec {
                                        ty: TypeSpec::One("number"),
                                        ..SchemaSpec::EMPTY
                                    } },
                                    FieldSpec { name: "mean_iou_pct", schema: SchemaSpec {
                                        ty: TypeSpec::One("number"),
                                        ..SchemaSpec::EMPTY
                                    } },
                                    FieldSpec { name: "mean_shift_px", schema: SchemaSpec {
                                        ty: TypeSpec::One("number"),
                                        ..SchemaSpec::EMPTY
                                    } },
                                    FieldSpec { name: "min_iou_pct", schema: SchemaSpec {
                                        ty: TypeSpec::One("number"),
                                        ..SchemaSpec::EMPTY
                                    } },
                                ],
                                ..SchemaSpec::EMPTY
                            }),
                            ..SchemaSpec::EMPTY
                        } },
                        FieldSpec { name: "per_panel_mean_pct", schema: SchemaSpec {
                            ty: TypeSpec::One("object"),
                            additional_properties: AddlProps::Schema(&SchemaSpec {
                                ty: TypeSpec::One("number"),
                                minimum: Some(0.0),
                                maximum: Some(100.0),
                                ..SchemaSpec::EMPTY
                            }),
                            ..SchemaSpec::EMPTY
                        } },
                    ],
                    ..SchemaSpec::EMPTY
                } },
                FieldSpec { name: "worst_frames", schema: SchemaSpec {
                    ty: TypeSpec::One("array"),
                    items: Some(&SchemaSpec {
                        one_of: &[
                            SchemaSpec {
                                ty: TypeSpec::One("object"),
                                required: &["frame", "metric", "joint", "error"],
                                ..SchemaSpec::EMPTY
                            },
                            SchemaSpec {
                                ty: TypeSpec::One("object"),
                                required: &["frame", "metric", "value"],
                                properties: &[
                                    FieldSpec { name: "frame", schema: SchemaSpec {
                                        ty: TypeSpec::One("integer"),
                                        minimum: Some(0.0),
                                        ..SchemaSpec::EMPTY
                                    } },
                                    FieldSpec { name: "metric", schema: SchemaSpec {
                                        const_val: Some(ConstVal::Str("silhouette_iou_pct")),
                                        ..SchemaSpec::EMPTY
                                    } },
                                    FieldSpec { name: "value", schema: SchemaSpec {
                                        ty: TypeSpec::One("number"),
                                        minimum: Some(0.0),
                                        maximum: Some(100.0),
                                        ..SchemaSpec::EMPTY
                                    } },
                                ],
                                ..SchemaSpec::EMPTY
                            },
                        ],
                        ..SchemaSpec::EMPTY
                    }),
                    max_items: Some(13),
                    ..SchemaSpec::EMPTY
                } },
            ],
            ..SchemaSpec::EMPTY
        } },
        FieldSpec { name: "duration_s", schema: SchemaSpec {
            ty: TypeSpec::One("number"),
            ..SchemaSpec::EMPTY
        } },
        FieldSpec { name: "dynamics", schema: SchemaSpec {
            ty: TypeSpec::One("object"),
            ..SchemaSpec::EMPTY
        } },
        FieldSpec { name: "extension_issues", schema: SchemaSpec {
            ty: TypeSpec::One("array"),
            description: Some("Issues raised by extension gate hooks: metric, target, max_val, peak_frame, frames, focus_pos?, fix?."),
            ..SchemaSpec::EMPTY
        } },
        FieldSpec { name: "floor_height", schema: SchemaSpec {
            ty: TypeSpec::One("number"),
            description: Some("Floor plane along up_axis that floor_penetration_cm uses: config.floor_y, else the clip qa floor_y, else the lowest point of frame 0."),
            ..SchemaSpec::EMPTY
        } },
        FieldSpec { name: "frames", schema: SchemaSpec {
            ty: TypeSpec::One("integer"),
            minimum: Some(0.0),
            ..SchemaSpec::EMPTY
        } },
        FieldSpec { name: "marks", schema: SchemaSpec {
            ref_name: Some("marks_report"),
            ..SchemaSpec::EMPTY
        } },
        FieldSpec { name: "measured_metrics", schema: SchemaSpec {
            ty: TypeSpec::One("integer"),
            description: Some("Measured metrics that have a thresholds entry (built-in or request, null included). A measured detection with no entry (fall, popping, floating, com_drift, mesh_penetration_cm unless named) is not counted; it is listed in unrated."),
            ..SchemaSpec::EMPTY
        } },
        FieldSpec { name: "mesh_penetrations", schema: SchemaSpec {
            ty: TypeSpec::One("array"),
            items: Some(&SchemaSpec {
                ty: TypeSpec::One("object"),
                properties: &[
                    FieldSpec { name: "escape_vector_cm", schema: SchemaSpec {
                        ty: TypeSpec::One("array"),
                        items: Some(&SchemaSpec {
                            ty: TypeSpec::One("number"),
                            ..SchemaSpec::EMPTY
                        }),
                        ..SchemaSpec::EMPTY
                    } },
                    FieldSpec { name: "focus_pos", schema: SchemaSpec {
                        ty: TypeSpec::One("array"),
                        items: Some(&SchemaSpec {
                            ty: TypeSpec::One("number"),
                            ..SchemaSpec::EMPTY
                        }),
                        ..SchemaSpec::EMPTY
                    } },
                    FieldSpec { name: "frame_ranges", schema: SchemaSpec {
                        ty: TypeSpec::One("string"),
                        ..SchemaSpec::EMPTY
                    } },
                    FieldSpec { name: "max_depth_cm", schema: SchemaSpec {
                        ty: TypeSpec::One("number"),
                        description: Some("Surface-crossing depth (closed or open-shell partner) or, with zero surface crossings, full-containment escape distance to the nearest exterior wall."),
                        ..SchemaSpec::EMPTY
                    } },
                    FieldSpec { name: "move", schema: SchemaSpec {
                        ty: TypeSpec::One("string"),
                        ..SchemaSpec::EMPTY
                    } },
                    FieldSpec { name: "pair", schema: SchemaSpec {
                        ty: TypeSpec::One("string"),
                        ..SchemaSpec::EMPTY
                    } },
                    FieldSpec { name: "peak_frame", schema: SchemaSpec {
                        ty: TypeSpec::One("integer"),
                        ..SchemaSpec::EMPTY
                    } },
                    FieldSpec { name: "rest_depth_cm", schema: SchemaSpec {
                        ty: TypeSpec::One("number"),
                        description: Some("The pair's deepest overlap in the baseline pose (mesh_penetration.baseline_frame, else the bind pose), already subtracted per vertex from max_depth_cm. Absent when 0."),
                        ..SchemaSpec::EMPTY
                    } },
                ],
                ..SchemaSpec::EMPTY
            }),
            ..SchemaSpec::EMPTY
        } },
        FieldSpec { name: "metrics", schema: SchemaSpec {
            ty: TypeSpec::One("object"),
            ..SchemaSpec::EMPTY
        } },
        FieldSpec { name: "not_applicable", schema: SchemaSpec {
            ty: TypeSpec::One("array"),
            description: Some("Metric names waived by allow_fall, allow_penetration or zero tell_frames (absent when none)."),
            items: Some(&SchemaSpec {
                ty: TypeSpec::One("string"),
                ..SchemaSpec::EMPTY
            }),
            ..SchemaSpec::EMPTY
        } },
        FieldSpec { name: "score_measured_100", schema: SchemaSpec {
            ty: TypeSpec::Many(&["number", "null"]),
            ..SchemaSpec::EMPTY
        } },
        FieldSpec { name: "status", schema: SchemaSpec {
            ty: TypeSpec::One("string"),
            description: Some("Worst of the rated metrics, framing_qa and extension issues; output_mode gate reports the same verdict."),
            ..SchemaSpec::EMPTY
        } },
        FieldSpec { name: "suggested_patches", schema: SchemaSpec {
            ty: TypeSpec::One("array"),
            description: Some("Advisory only: QA never mutates the scene, keyframes or files. Kinetics patches (non_hit_angular_pop, abrupt_transition_timing for popping; com_support_drift, com_weight_shift_timing for com_drift; floating_root for floating) only when thresholds names that metric or one of its detection limits; clip-edit deltas[].trans is in the bone's parent frame."),
            items: Some(&SchemaSpec {
                ty: TypeSpec::One("object"),
                required: &["op", "reason"],
                properties: &[
                    FieldSpec { name: "escape_vector_cm", schema: SchemaSpec {
                        ty: TypeSpec::One("array"),
                        description: Some("Outward translation (cm) along the penetrated surface normal that clears the peak-frame mesh penetration or containment."),
                        items: Some(&SchemaSpec {
                            ty: TypeSpec::One("number"),
                            ..SchemaSpec::EMPTY
                        }),
                        min_items: Some(3),
                        max_items: Some(3),
                        ..SchemaSpec::EMPTY
                    } },
                    FieldSpec { name: "issue", schema: SchemaSpec {
                        ty: TypeSpec::One("string"),
                        ..SchemaSpec::EMPTY
                    } },
                    FieldSpec { name: "move", schema: SchemaSpec {
                        ty: TypeSpec::One("string"),
                        description: Some("Mesh or body part the escape vector translates."),
                        ..SchemaSpec::EMPTY
                    } },
                    FieldSpec { name: "op", schema: SchemaSpec {
                        ty: TypeSpec::One("string"),
                        ..SchemaSpec::EMPTY
                    } },
                    FieldSpec { name: "palm_clearance_cm_delta", schema: SchemaSpec {
                        ty: TypeSpec::One("number"),
                        description: Some("surface_contact grip: add to reach_ik palm_clearance_cm (+ lifts a buried palm, - closes an air gap)."),
                        ..SchemaSpec::EMPTY
                    } },
                    FieldSpec { name: "patch", schema: SchemaSpec {
                        ty: TypeSpec::One("object"),
                        ..SchemaSpec::EMPTY
                    } },
                    FieldSpec { name: "reason", schema: SchemaSpec {
                        ty: TypeSpec::One("string"),
                        ..SchemaSpec::EMPTY
                    } },
                    FieldSpec { name: "snap_vector_cm", schema: SchemaSpec {
                        ty: TypeSpec::One("array"),
                        description: Some("Hand point -> prop anchor/socket offset (cm) at the grip's peak frame."),
                        items: Some(&SchemaSpec {
                            ty: TypeSpec::One("number"),
                            ..SchemaSpec::EMPTY
                        }),
                        min_items: Some(3),
                        max_items: Some(3),
                        ..SchemaSpec::EMPTY
                    } },
                ],
                ..SchemaSpec::EMPTY
            }),
            ..SchemaSpec::EMPTY
        } },
        FieldSpec { name: "unmeasured", schema: SchemaSpec {
            ty: TypeSpec::One("array"),
            description: Some("Metric names that could not be measured for this clip (absent when none)."),
            items: Some(&SchemaSpec {
                ty: TypeSpec::One("string"),
                ..SchemaSpec::EMPTY
            }),
            ..SchemaSpec::EMPTY
        } },
        FieldSpec { name: "unrated", schema: SchemaSpec {
            ty: TypeSpec::One("array"),
            description: Some("Measured metric names with a null or no thresholds entry (fall, popping, floating, com_drift and mesh_penetration_cm have none outside gate mode unless named) (absent when none)."),
            items: Some(&SchemaSpec {
                ty: TypeSpec::One("string"),
                ..SchemaSpec::EMPTY
            }),
            ..SchemaSpec::EMPTY
        } },
        FieldSpec { name: "up_axis", schema: SchemaSpec {
            ty: TypeSpec::One("array"),
            items: Some(&SchemaSpec {
                ty: TypeSpec::One("number"),
                ..SchemaSpec::EMPTY
            }),
            min_items: Some(3),
            max_items: Some(3),
            ..SchemaSpec::EMPTY
        } },
        FieldSpec { name: "warnings", schema: SchemaSpec {
            ty: TypeSpec::One("array"),
            items: Some(&SchemaSpec {
                ty: TypeSpec::One("string"),
                ..SchemaSpec::EMPTY
            }),
            ..SchemaSpec::EMPTY
        } },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_SUPPORT_CHECK: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    additional_properties: AddlProps::Closed,
    required: &["part", "target"],
    properties: &[
        FieldSpec {
            name: "frames",
            schema: SchemaSpec {
                description: Some("Inclusive [start, end] clip frames to evaluate."),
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
        },
        FieldSpec {
            name: "label",
            schema: SchemaSpec {
                description: Some("Row label in support_checks output; omitted uses part."),
                ty: TypeSpec::One("string"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "max_gap_mm",
            schema: SchemaSpec {
                description: Some(
                    "Fail when contact gap or clearance penetration exceeds this value (mm).",
                ),
                ty: TypeSpec::One("number"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "mode",
            schema: SchemaSpec {
                description: Some(
                    "contact checks gap <= tolerance_mm; clearance checks surface gap and overlap.",
                ),
                ty: TypeSpec::One("string"),
                enum_vals: Some(&[ConstVal::Str("contact"), ConstVal::Str("clearance")]),
                default: Some(ConstVal::Str("contact")),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "part",
            schema: SchemaSpec {
                description: Some(
                    "Bone name (with its whole subtree) or role: left_foot, right_foot, left_hand, right_hand, head, and the body roles. chest, spine and pelvis are that part of the torso without head and limbs.",
                ),
                ty: TypeSpec::One("string"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "required",
            schema: SchemaSpec {
                description: Some(
                    "true fails score if any checked frame fails contact or clearance or could not be measured.",
                ),
                ty: TypeSpec::One("boolean"),
                default: Some(ConstVal::Bool(false)),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "target",
            schema: SchemaSpec {
                description: Some(
                    "Surface target: one of box, point, or external. Closed external meshes are solid: a part inside has a negative gap. An open mesh has no inside: frames where the part reaches into its bounds are listed in open_surface_frames with no penetration depth, and a check that depends on it is UNMEASURED.",
                ),
                ty: TypeSpec::One("object"),
                additional_properties: AddlProps::Closed,
                properties: &[
                    FieldSpec {
                        name: "box",
                        schema: SchemaSpec {
                            description: Some(
                                "Axis-aligned box with min and max [x, y, z] corners.",
                            ),
                            ty: TypeSpec::One("object"),
                            additional_properties: AddlProps::Closed,
                            required: &["min", "max"],
                            properties: &[
                                FieldSpec {
                                    name: "max",
                                    schema: SchemaSpec {
                                        description: Some("Box maximum [x, y, z] corner."),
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
                                    name: "min",
                                    schema: SchemaSpec {
                                        description: Some("Box minimum [x, y, z] corner."),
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
                            ],
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "external",
                        schema: SchemaSpec {
                            description: Some("External static GLB/glTF set or prop target."),
                            ty: TypeSpec::One("object"),
                            additional_properties: AddlProps::Closed,
                            required: &["model"],
                            properties: &[
                                FieldSpec {
                                    name: "model",
                                    schema: SchemaSpec {
                                        description: Some("Static set or prop GLB/glTF path."),
                                        ty: TypeSpec::One("string"),
                                        ..SchemaSpec::EMPTY
                                    },
                                },
                                FieldSpec {
                                    name: "nodes",
                                    schema: SchemaSpec {
                                        description: Some(
                                            "Node names to include; omitted checks all meshes.",
                                        ),
                                        ty: TypeSpec::One("array"),
                                        items: Some(&SchemaSpec {
                                            ty: TypeSpec::One("string"),
                                            ..SchemaSpec::EMPTY
                                        }),
                                        ..SchemaSpec::EMPTY
                                    },
                                },
                                FieldSpec {
                                    name: "offset",
                                    schema: SchemaSpec {
                                        description: Some("World translation [x, y, z] in metres."),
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
                                    name: "rot_deg",
                                    schema: SchemaSpec {
                                        description: Some(
                                            "World Euler ZYX rotation [x, y, z] in degrees.",
                                        ),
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
                                    name: "scale",
                                    schema: SchemaSpec {
                                        description: Some("World scale [x, y, z] multiplier."),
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
                            ],
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "point",
                        schema: SchemaSpec {
                            description: Some("World point [x, y, z] target."),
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
                ],
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "tolerance_mm",
            schema: SchemaSpec {
                description: Some("Contact gap limit or minimum clearance threshold in mm."),
                ty: TypeSpec::One("number"),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_TAKE: SchemaSpec = SchemaSpec {
    one_of: &[
        SchemaSpec {
            ty: TypeSpec::One("string"),
            ..SchemaSpec::EMPTY
        },
        SchemaSpec {
            ty: TypeSpec::One("object"),
            required: &["clip"],
            properties: &[
                FieldSpec {
                    name: "clip",
                    schema: SchemaSpec {
                        ty: TypeSpec::One("string"),
                        description: Some(
                            "Animation clip name, from model if given, else the job model.",
                        ),
                        ..SchemaSpec::EMPTY
                    },
                },
                FieldSpec {
                    name: "label",
                    schema: SchemaSpec {
                        ty: TypeSpec::One("string"),
                        description: Some(
                            "Tag only; echoed in result reference/candidate, not read.",
                        ),
                        ..SchemaSpec::EMPTY
                    },
                },
                FieldSpec {
                    name: "model",
                    schema: SchemaSpec {
                        ty: TypeSpec::One("string"),
                        description: Some(
                            "GLB the clip comes from, retargeted by bone name onto the job model.",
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
