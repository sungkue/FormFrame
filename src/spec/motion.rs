// OpSpec source. After editing, sync the derived JSON schema and documentation via
// cargo test --test p1_doc_drift_gate sync_repo_docs_and_schema -- --ignored
#![allow(
    clippy::approx_constant,
    clippy::excessive_precision,
    clippy::needless_update
)]

use super::{AddlProps, ConstVal, FieldSpec, RefGroup, SchemaSpec, TypeSpec};

pub const OP_SYNC_CHECK_REF_GROUP: RefGroup = RefGroup::B;
pub const OP_SYNC_CHECK_REF_DESC: &str =
    "Multi-view 2D joint event synchronization check (humanoid & quadruped)";
pub const OP_SYNC_CHECK_REF_KEYS: &str = "`views`, `events`, `tolerance_f`";
pub const OP_SYNC_CHECK_AGENTS_GOAL: &str = "영상 복원";
pub const OP_SYNC_CHECK_SCHEMA: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some("Check synchronization of joint events across 2D views."),
    required: &["op", "views", "events"],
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
            name: "detection_pass",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some("NPZ detection pass to read, by index; default 0."),
                default: Some(ConstVal::Num(0.0)),
                minimum: Some(0.0),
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
            name: "events",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Events found per view; pass if frames agree within tolerance_f.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    required: &["joint", "kind"],
                    properties: &[
                        FieldSpec {
                            name: "height_px",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some(
                                    "Max px above the ground line that counts as planted. Default 3; auto contact: max of 3 and 1.2% of subject px height.",
                                ),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "joint",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                description: Some("2D landmark name tracked for this event."),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "kind",
                            schema: SchemaSpec {
                                description: Some(
                                    "apex = joint's highest image frame; contact = it settles on ground.",
                                ),
                                enum_vals: Some(&[ConstVal::Str("apex"), ConstVal::Str("contact")]),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "range",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                title: Some("Detection rows searched; disables auto contact"),
                                description: Some(
                                    "[first, last] 2D detection rows (frame indices) of that view, inclusive, searched for the event; default all rows. Setting it turns off the automatic contact heuristic of kind contact.",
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
                            name: "speed_px_frame",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some(
                                    "Max joint movement, px per frame, to count as planted. Default 3.",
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
            name: "joint_names",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some("Names of NPZ landmarks, in array order. Default: MediaPipe 33."),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("string"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "min_confidence",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("NPZ landmarks with visibility below this are dropped."),
                default: Some(ConstVal::Num(0.3)),
                minimum: Some(0.0),
                maximum: Some(1.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "op",
            schema: SchemaSpec {
                const_val: Some(ConstVal::Str("sync-check")),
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
            name: "tolerance_f",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some("Max frame spread of an event across views to pass. Default 2."),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "views",
            schema: SchemaSpec {
                description: Some(
                    "Two or more view names mapped to their 2D tracks at the same fps.",
                ),
                one_of: &[
                    SchemaSpec {
                        ty: TypeSpec::One("string"),
                        ..SchemaSpec::EMPTY
                    },
                    SchemaSpec {
                        ref_name: Some("views_2d"),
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

pub const OP_TRIANGULATE_REF_GROUP: RefGroup = RefGroup::B;
pub const OP_TRIANGULATE_REF_DESC: &str = "Multi-view 2D → 3D reconstruction with Leave-One-Out outlier rejection & quadruped torso axis alignment";
pub const OP_TRIANGULATE_REF_KEYS: &str =
    "`cameras`, `views`, `error_px`, `meters_per_unit`, `subject_height_m`, `smooth`";
pub const OP_TRIANGULATE_AGENTS_GOAL: &str = "영상 복원";
pub const OP_TRIANGULATE_SCHEMA: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some("Reconstruct 3D joint tracks from calibrated multi-view 2D tracks."),
    required: &["op", "cameras", "views"],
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
            name: "calib_count",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some(
                    "Most frames auto-picked (most upright) for result.calib. Default 8.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "calib_frames",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some("[first, last] frames averaged into each joint's result.calib."),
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
            name: "cameras",
            schema: SchemaSpec {
                description: Some("Camera calibration giving each view's projection."),
                one_of: &[
                    SchemaSpec {
                        ty: TypeSpec::One("string"),
                        ..SchemaSpec::EMPTY
                    },
                    SchemaSpec {
                        ref_name: Some("cameras_doc"),
                        ..SchemaSpec::EMPTY
                    },
                ],
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "detection_pass",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some(
                    "NPZ pass index. Omit to evaluate all passes subject to combination costs.",
                ),
                minimum: Some(0.0),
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
            name: "error_px",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Reprojection error (px) above which a view is dropped as outlier. Default 4; also the rms target.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "fps",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Output track frame rate. Default: the views' fps, else 30."),
                minimum: Some(1.0),
                maximum: Some(240.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "joint_names",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some("Names of NPZ landmarks, in array order. Default: MediaPipe 33."),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("string"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "left_axis",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                title: Some("Character left direction for L/R labels"),
                description: Some(
                    "Character's left direction in the cameras' world frame, used to label left and right. Default: the front camera's image +x axis made horizontal, else (0,0,-1).",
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
            name: "meters_per_unit",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Metres per camera world unit for physical tracks. Default: cameras' value, else from subject_height_m.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "min_confidence",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("NPZ landmarks with visibility below this are dropped."),
                default: Some(ConstVal::Num(0.0)),
                minimum: Some(0.0),
                maximum: Some(1.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "op",
            schema: SchemaSpec {
                const_val: Some(ConstVal::Str("triangulate")),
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
            name: "panel_gate_m",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Max body-height mismatch (m) before a panel's frame is dropped. Default 0.05 physical, else 0.03 x camera height.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "smooth",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "true: drop 3D step spikes and refill the gaps. Default on only with the full body joint set and level orthographic cameras.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "subject_height_m",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Subject height in m; sets meters_per_unit vs camera height. Used when no meters_per_unit is given.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "views",
            schema: SchemaSpec {
                description: Some("2 to 8 camera panel names mapped to their 2D tracks."),
                one_of: &[
                    SchemaSpec {
                        ty: TypeSpec::One("string"),
                        ..SchemaSpec::EMPTY
                    },
                    SchemaSpec {
                        ref_name: Some("views_2d"),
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

pub const OP_CONTACT_DETECT_REF_GROUP: RefGroup = RefGroup::B;
pub const OP_CONTACT_DETECT_REF_DESC: &str =
    "Foot/hand ground contact span detection (`detect` / `plant_all`)";
pub const OP_CONTACT_DETECT_REF_KEYS: &str =
    "`tracks`, `mode`, `points`, `ground`, `height`, `speed`";
pub const OP_CONTACT_DETECT_AGENTS_GOAL: &str = "동작";
pub const OP_CONTACT_DETECT_SCHEMA: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some("Detect ground contact spans in joint tracks."),
    required: &["op", "tracks"],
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
            name: "ground",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Floor height in track units on up_axis. Omitted = each point's 5th-percentile height.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "height",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Max height above ground for contact, m"),
                description: Some(
                    "Maximum contact height in metres above ground (up-axis offset x meters_per_unit); ground is given or the point's 5th-percentile height. Default 0.035.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "meters_per_unit",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Metres per track unit for height and speed tests. Default: the tracks' value, else 1.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "mode",
            schema: SchemaSpec {
                description: Some(
                    "detect applies height+speed rule; plant_all marks every frame contact.",
                ),
                enum_vals: Some(&[ConstVal::Str("detect"), ConstVal::Str("plant_all")]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "op",
            schema: SchemaSpec {
                const_val: Some(ConstVal::Str("contact-detect")),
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
            name: "points",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "Map of contact name to the joint track name that is tested against the ground.",
                ),
                additional_properties: AddlProps::Schema(&SchemaSpec {
                    ty: TypeSpec::One("string"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "speed",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Max point speed for contact, m/s"),
                description: Some(
                    "Maximum contact speed in m/s (frame displacement x fps x meters_per_unit), default 0.6.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "tracks",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("3D tracks file; returned with contacts and spans added."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "up_axis",
            schema: SchemaSpec {
                title: Some("Track axis measured as height"),
                description: Some(
                    "Index of the up axis in the tracks' coordinates (0 x, 1 y, 2 z); default 1 for gltf_y_up data, else 2.",
                ),
                enum_vals: Some(&[ConstVal::Num(0.0), ConstVal::Num(1.0), ConstVal::Num(2.0)]),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const OP_MIRROR_FIX_REF_GROUP: RefGroup = RefGroup::B;
pub const OP_MIRROR_FIX_REF_DESC: &str = "Standalone left/right joint swap repair";
pub const OP_MIRROR_FIX_REF_KEYS: &str = "`tracks`, `groups`";
pub const OP_MIRROR_FIX_AGENTS_GOAL: &str = "동작";
pub const OP_MIRROR_FIX_SCHEMA: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "Repair left-right joint swaps in 3D joint tracks; to flip a whole GLB clip use clip-edit mirror.",
    ),
    required: &["op", "tracks"],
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
            name: "groups",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Joint pairs swapped together when motion says L/R flipped. Default: each .L/.R or left/right pair alone.",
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
        FieldSpec {
            name: "op",
            schema: SchemaSpec {
                const_val: Some(ConstVal::Str("mirror-fix")),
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
            name: "tracks",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("3D tracks file; returned with L/R swaps fixed."),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const OP_GAME_TIMING_REF_GROUP: RefGroup = RefGroup::B;
pub const OP_GAME_TIMING_REF_DESC: &str =
    "Game feel timing (`tell_s`, `hit_s`, `recovery_s`) → `retime` keyframe table";
pub const OP_GAME_TIMING_REF_KEYS: &str =
    "`timing`, `source_start`, `source_tell`, `source_hit`, `source_end`, `fps`";
pub const OP_GAME_TIMING_AGENTS_GOAL: &str = "동작";
pub const OP_GAME_TIMING_SCHEMA: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some("Convert game action timing into a retiming keyframe table."),
    required: &["op", "timing", "source_tell", "source_hit", "source_end"],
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
                description: Some("Output frame rate that turns the seconds into frames."),
                minimum: Some(1.0),
                maximum: Some(240.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "op",
            schema: SchemaSpec {
                const_val: Some(ConstVal::Str("game-timing")),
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
            name: "source_end",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some("Source frame of the end; mapped to hit_s + recovery_s."),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "source_hit",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some("Source frame of the hit; mapped to hit_s."),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "source_start",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some(
                    "Source frame placed at output frame 0. Default 0; unused when tell_s rounds to frame 0.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "source_tell",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some("Source frame where the tell ends; mapped to tell_s."),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "timing",
            schema: SchemaSpec {
                description: Some(
                    "Target tell, hit and recovery seconds; turned into retime anchors.",
                ),
                one_of: &[
                    SchemaSpec {
                        ty: TypeSpec::One("string"),
                        ..SchemaSpec::EMPTY
                    },
                    SchemaSpec {
                        ty: TypeSpec::One("object"),
                        required: &["tell_s", "hit_s", "recovery_s"],
                        properties: &[
                            FieldSpec {
                                name: "hit_s",
                                schema: SchemaSpec {
                                    ty: TypeSpec::One("number"),
                                    description: Some(
                                        "Seconds from start to the hit; at least tell_s.",
                                    ),
                                    ..SchemaSpec::EMPTY
                                },
                            },
                            FieldSpec {
                                name: "recovery_s",
                                schema: SchemaSpec {
                                    ty: TypeSpec::One("number"),
                                    description: Some("Seconds from the hit to the clip end."),
                                    ..SchemaSpec::EMPTY
                                },
                            },
                            FieldSpec {
                                name: "tell_s",
                                schema: SchemaSpec {
                                    ty: TypeSpec::One("number"),
                                    description: Some(
                                        "Seconds from start to tell end (wind-up). 0 = no lead-in anchor.",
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
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const OP_RETARGET_REF_GROUP: RefGroup = RefGroup::B;
pub const OP_RETARGET_REF_DESC: &str = "3D joint tracks → glTF/GLB retargeting (auto humanoid/quadruped, IK targets, apparel resolve, twist bones)";
pub const OP_RETARGET_REF_KEYS: &str = "`mapping`, `timing`/`retime`, `bone_weights`, `clamp_limits`, `ik_targets`, `resolve_apparel`, `twist_bones`, `keep_static_bones`";
pub const OP_RETARGET_AGENTS_GOAL: &str = "동작";
pub const OP_RETARGET_SCHEMA: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "Retarget 3D joint tracks (.json/.npy, e.g. from triangulate) onto a glTF or GLB skeleton; a GLB clip is not an input.",
    ),
    required: &["op", "model", "tracks", "clip", "output"],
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
            name: "bone_weights",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                title: Some("Per-bone follow strength over the mapping"),
                description: Some(
                    "Model bone name or #index -> follow strength 0..1 applied on top of the auto or file mapping (0.15 keeps a sword arm almost still).",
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
            name: "calib_count",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some(
                    "Max auto-picked calibration frames. Default 8; used when calib_frames is omitted.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "calib_frames",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "[first, last] source frames whose median is the calibration pose. Omitted = up to calib_count upright frames (model_idle: first kept frame).",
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
            name: "calibration",
            schema: SchemaSpec {
                description: Some(
                    "track needs tracks.calib; model_idle uses the idle pose. auto: tracks.calib if present and no calib_frames, else calib frames.",
                ),
                enum_vals: Some(&[
                    ConstVal::Str("auto"),
                    ConstVal::Str("track"),
                    ConstVal::Str("model_idle"),
                ]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "clamp_limits",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some("true: clamp bones to config.limits each frame."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "clip",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("Name of the animation written; replaces a same-named one."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "config",
            schema: SchemaSpec {
                description: Some(
                    "Quality config: floor_y, joint limits, apparel. Also scored into the quality sidecar; a string is a JSON file path.",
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
            name: "curves",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some("Easing per retime segment; one per anchor gap."),
                items: Some(&SchemaSpec {
                    ref_name: Some("curve"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "cut",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some("[first, last] source frame spans removed, inclusive."),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("array"),
                    items: Some(&SchemaSpec {
                        ty: TypeSpec::One("integer"),
                        minimum: Some(0.0),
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
            name: "event_joint",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Track joint whose speed peak marks the hit. Omitted = most prominent wrist/ankle/paw peak.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "floor_y",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Floor height for penetration/slide/balance, m"),
                description: Some(
                    "motion_diff floor: world height (m along up_axis) that ground_penetration and the foot contact of foot_sliding and balance_instability are measured against. Default: the output clip's formframe_qa floor_y, else 0. motion_diff.floor_height_m and floor_source (request, clip_qa, assumed) report the one used.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "fps",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Output clip frame rate. Omitted = the source frame rate."),
                minimum: Some(1.0),
                maximum: Some(240.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "hit_frame",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some(
                    "Output frame kept unsmoothed and marked as the hit. Replaced by the computed hit when timing is given.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "hit_protect",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some(
                    "Frames each side of hit_frame kept unsmoothed. Default 1 with a mapping, 0 for auto mapping.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "hold_tell_pose",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                title: Some("Freeze tell frames on the strike-ready pose"),
                description: Some(
                    "With timing and tell_s > 0: output frames 0..tell_frames-1 hold the pose of frame tell_frames (result.tell_held_frames). false keeps the retimed motion there.",
                ),
                default: Some(ConstVal::Bool(true)),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "idle_clip",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Clip whose frame 0 is the base and idle-blend pose. Overrides mapping.base_clip.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "idle_from_s",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Output seconds where the blend back to idle starts. Omitted = clip end (no blend out).",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "idle_in_s",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Seconds of blend from the idle pose at clip start. Default 0 = none.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "ik_targets",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some("Extra IK goals solved after retargeting."),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    required: &["bones"],
                    properties: &[
                        FieldSpec {
                            name: "bones",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                description: Some("Parent-child chain of 3 bones the IK solves."),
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
                            name: "from_frame",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("integer"),
                                description: Some(
                                    "First output frame the goal applies. Default 0.",
                                ),
                                minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "pole",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                description: Some(
                                    "Bend direction (model space) forcing the joint plane. Omitted = keep the current bend.",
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
                                    "local: pole in the chain parent's frame; world: model space.",
                                ),
                                enum_vals: Some(&[ConstVal::Str("world"), ConstVal::Str("local")]),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "target_bone",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                description: Some("Bone the goal follows, plus target_offset."),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "target_offset",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                title: Some("Goal point in target_bone's local frame"),
                                description: Some(
                                    "Point in target_bone's local frame, in the retargeted pose's model space (no actor placement).",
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
                                description: Some("Model-space point."),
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
                                description: Some(
                                    "Last output frame the goal applies. Default last.",
                                ),
                                minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "weight",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some("Blend of the IK result over the pose; 0 = off."),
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
            name: "interpolation",
            schema: SchemaSpec {
                description: Some("Exported key interpolation: linear or cubic bezier."),
                enum_vals: Some(&[ConstVal::Str("linear"), ConstVal::Str("bezier")]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "joint_names",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some("Joint name per column of an unlabelled .npy, auto mapping."),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("string"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "keep_static_bones",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some("true: also export unmoved skin joints' channels."),
                default: Some(ConstVal::Bool(false)),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "mapping",
            schema: SchemaSpec {
                description: Some(
                    "Track-to-bone mapping, or a JSON file path. Omitted = mapping inferred from the rig and the track names.",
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
            name: "mass_preset",
            schema: SchemaSpec {
                title: Some("Segment mass rules for motion_diff CoM balance"),
                ref_name: Some("mass_preset"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "model",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("Path of the rigged glTF/GLB to animate."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "motion_diff_bones",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                title: Some("Bones motion_diff reports; default top 6 movers"),
                description: Some(
                    "motion_diff.bones: exactly these bones (name or #index), in this order; a name the model lacks is listed in adjusted (unknown_bone). Default, up to 6 bones: the pelvis (else the topmost measured node), then the bones that moved (5 mm of delta or path), largest motion first within each group: prop tips and the last bone of each tail chain, then the topmost hand / wrist, foot / ankle / paw / hoof and head of each chain, then the rest; skipping a bone whose delta stays within max(1 cm, 10% of the larger peak delta) of a reported bone's, or of its nearest measured ancestor's, at every sampled frame. Measured nodes: skin joints and unskinned mesh nodes, minus every node above the lowest common ancestor of the weighted joints.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("string"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "op",
            schema: SchemaSpec {
                const_val: Some(ConstVal::Str("retarget")),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "output",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("GLB path the model plus the retargeted clip is written to."),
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
            name: "resolve_apparel",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "true: push apparel out of the body per frame. Uses config.apparel and mapping chains.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "retime",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "[source frame, output frame] anchors mapping time. Piecewise between anchors; not allowed with timing.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("array"),
                    items: Some(&SchemaSpec {
                        ty: TypeSpec::One("integer"),
                        minimum: Some(0.0),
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
            name: "rotation_sigma",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Gaussian rotation smoothing sigma in output frames, >= 0; 0 turns it off. Default: without a mapping (auto rig mapping) (fps/30) x clamp(sqrt(kept source frames / output frames), 1, 2.5), with a mapping 0. result.rotation_sigma is the value used.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "source_fps",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Tracks frame rate when the tracks file has no fps. Default 30; the file's fps wins.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "source_range",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                title: Some("Source frames kept before cut and retime"),
                description: Some(
                    "[first, last] source track rows (frames at source fps from 0), inclusive, kept before cut and retime. Default: the tracks' reliable_range or the auto reliable span (first..last retime anchor when only retime is given).",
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
            name: "source_space",
            schema: SchemaSpec {
                description: Some(
                    "Track axes: gltf_y_up as-is; blender_z_up applies axes. Omitted = tracks' space.",
                ),
                enum_vals: Some(&[ConstVal::Str("gltf_y_up"), ConstVal::Str("blender_z_up")]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "thresholds",
            schema: SchemaSpec {
                description: Some(
                    "Pass/fail bounds for the quality sidecar and motion_diff. A string is a JSON file path.",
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
            name: "timing",
            schema: SchemaSpec {
                description: Some(
                    "Game timing (s) that retimes tell, hit and recovery. The hit is found from the source; a string is a JSON file path.",
                ),
                one_of: &[
                    SchemaSpec {
                        ty: TypeSpec::One("string"),
                        ..SchemaSpec::EMPTY
                    },
                    SchemaSpec {
                        ty: TypeSpec::One("object"),
                        required: &["tell_s", "hit_s", "recovery_s"],
                        properties: &[
                            FieldSpec {
                                name: "hit_s",
                                schema: SchemaSpec {
                                    ty: TypeSpec::One("number"),
                                    description: Some("Output seconds where the hit lands."),
                                    ..SchemaSpec::EMPTY
                                },
                            },
                            FieldSpec {
                                name: "recovery_s",
                                schema: SchemaSpec {
                                    ty: TypeSpec::One("number"),
                                    description: Some("Seconds from the hit to the clip end."),
                                    ..SchemaSpec::EMPTY
                                },
                            },
                            FieldSpec {
                                name: "tell_s",
                                schema: SchemaSpec {
                                    ty: TypeSpec::One("number"),
                                    description: Some(
                                        "Output seconds where the tell (wind-up) ends.",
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
            name: "tracks",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("3D joint tracks file (.json or .npy), up to 24 MB."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "twist_bones",
            schema: SchemaSpec {
                description: Some(
                    "Split bone roll onto twist bones; true = auto. true pairs bones named roll/twist with a sibling or parent at ratio 0.5.",
                ),
                one_of: &[
                    SchemaSpec {
                        ty: TypeSpec::One("boolean"),
                        ..SchemaSpec::EMPTY
                    },
                    SchemaSpec {
                        ty: TypeSpec::One("array"),
                        items: Some(&SchemaSpec {
                            ty: TypeSpec::One("object"),
                            required: &["source", "twist"],
                            properties: &[
                                FieldSpec {
                                    name: "ratio",
                                    schema: SchemaSpec {
                                        ty: TypeSpec::One("number"),
                                        description: Some(
                                            "Fraction of the roll moved to the twist bone. Default 0.5.",
                                        ),
                                        minimum: Some(0.0),
                                        maximum: Some(1.0),
                                        ..SchemaSpec::EMPTY
                                    },
                                },
                                FieldSpec {
                                    name: "source",
                                    schema: SchemaSpec {
                                        ty: TypeSpec::One("string"),
                                        description: Some("Bone whose roll is shared out."),
                                        ..SchemaSpec::EMPTY
                                    },
                                },
                                FieldSpec {
                                    name: "twist",
                                    schema: SchemaSpec {
                                        ty: TypeSpec::One("string"),
                                        description: Some(
                                            "Child or sibling twist bone that receives the roll.",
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
                ],
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "up_axis",
            schema: SchemaSpec {
                title: Some("World up axis for motion_diff heights and slide"),
                description: Some(
                    "motion_diff up axis as a world axis index (0 x, 1 y, 2 z): heights and character height are measured along it, foot slide and the support polygon in the plane across it. motion_diff.basis.up reports it.",
                ),
                default: Some(ConstVal::Num(1.0)),
                enum_vals: Some(&[ConstVal::Num(0.0), ConstVal::Num(1.0), ConstVal::Num(2.0)]),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const OP_ALIGN_REF_GROUP: RefGroup = RefGroup::B;
pub const OP_ALIGN_REF_DESC: &str = "Video-PTS-accurate clip retiming";
pub const OP_ALIGN_REF_KEYS: &str = "`source_clip`, `video`, `keys`, `keep_static_bones`";
pub const OP_ALIGN_AGENTS_GOAL: &str = "동작";
pub const OP_ALIGN_SCHEMA: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some("Retime an animation clip to match video presentation timestamps."),
    required: &[
        "op",
        "model",
        "source_clip",
        "video",
        "keys",
        "clip",
        "output",
    ],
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
            name: "clip",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("Name of the retimed clip written to output."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "config",
            schema: SchemaSpec {
                description: Some(
                    "QA scene config (floor, feet, limits) for scoring output. Result goes to <output>.metrics.json.",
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
            name: "floor_y",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Floor height for penetration/slide/balance, m"),
                description: Some(
                    "motion_diff floor: world height (m along up_axis) that ground_penetration and the foot contact of foot_sliding and balance_instability are measured against. Default: the output clip's formframe_qa floor_y, else 0. motion_diff.floor_height_m and floor_source (request, clip_qa, assumed) report the one used.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "fps",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Output clip frame rate; video PTS round to these frames."),
                minimum: Some(1.0),
                maximum: Some(240.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "keep_static_bones",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "true: skin joints that never move still get rest keys. false drops those channels.",
                ),
                default: Some(ConstVal::Bool(false)),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "keys",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                title: Some("Video-frame to clip-frame anchors, two or more"),
                description: Some(
                    "One anchor per video PTS; curve (default linear) eases the interval after this key. First anchor starts output at zero.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    required: &["video_frame", "clip_frame"],
                    properties: &[
                        FieldSpec {
                            name: "clip_frame",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some(
                                    "Source clip frame (at source_fps) shown at that video frame. Must not decrease across keys.",
                                ),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "curve",
                            schema: SchemaSpec {
                                description: Some(
                                    "Easing of source time from this key to the next; omitted = linear.",
                                ),
                                ref_name: Some("curve"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "video_frame",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("integer"),
                                description: Some(
                                    "Decoded video frame index whose PTS times this key.",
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
        FieldSpec {
            name: "mass_preset",
            schema: SchemaSpec {
                title: Some("Segment mass rules for motion_diff CoM balance"),
                ref_name: Some("mass_preset"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "model",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("Rigged .glb holding source_clip."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "motion_diff_bones",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                title: Some("Bones motion_diff reports; default top 6 movers"),
                description: Some(
                    "motion_diff.bones: exactly these bones (name or #index), in this order; a name the model lacks is listed in adjusted (unknown_bone). Default, up to 6 bones: the pelvis (else the topmost measured node), then the bones that moved (5 mm of delta or path), largest motion first within each group: prop tips and the last bone of each tail chain, then the topmost hand / wrist, foot / ankle / paw / hoof and head of each chain, then the rest; skipping a bone whose delta stays within max(1 cm, 10% of the larger peak delta) of a reported bone's, or of its nearest measured ancestor's, at every sampled frame. Measured nodes: skin joints and unskinned mesh nodes, minus every node above the lowest common ancestor of the weighted joints.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("string"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "op",
            schema: SchemaSpec {
                const_val: Some(ConstVal::Str("align")),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "output",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("Path of the written .glb with the retimed clip."),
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
            name: "source_clip",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("Clip retimed to follow the reference video."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "source_fps",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Frame rate of clip_frame numbers in source_clip."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "thresholds",
            schema: SchemaSpec {
                description: Some(
                    "QA bounds overriding built-in ones in the output score. Also motion_diff balance bounds.",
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
            name: "up_axis",
            schema: SchemaSpec {
                title: Some("World up axis for motion_diff heights and slide"),
                description: Some(
                    "motion_diff up axis as a world axis index (0 x, 1 y, 2 z): heights and character height are measured along it, foot slide and the support polygon in the plane across it. motion_diff.basis.up reports it.",
                ),
                default: Some(ConstVal::Num(1.0)),
                enum_vals: Some(&[ConstVal::Num(0.0), ConstVal::Num(1.0), ConstVal::Num(2.0)]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "video",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("Reference video; its frame PTS give each key's time."),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const OP_ROOT_MOTION_REF_GROUP: RefGroup = RefGroup::B;
pub const OP_ROOT_MOTION_REF_DESC: &str =
    "Root translation extraction (`extract`), in-place (`in_place`), or preserve (`keep`)";
pub const OP_ROOT_MOTION_REF_KEYS: &str =
    "`source_clip`, `bone`, `mode`, `axes`, `keep_static_bones`";
pub const OP_ROOT_MOTION_AGENTS_GOAL: &str = "동작";
pub const OP_ROOT_MOTION_SCHEMA: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some("Extract, remove, or preserve root translation in an animation clip."),
    required: &["op", "model", "source_clip", "bone", "mode"],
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
            name: "axes",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "World x,y,z multipliers on displacement. Default [1,0,1] = horizontal travel only.",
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
            name: "bone",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("Bone whose world displacement from frame 0 is root motion."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "clip",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Output name for in_place and keep. Defaults to the source name, or root_motion for a clip index or @rest.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "config",
            schema: SchemaSpec {
                description: Some(
                    "QA scene config (floor, feet, limits) for scoring output. Result goes to <output>.metrics.json.",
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
            name: "floor_y",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Floor height for penetration/slide/balance, m"),
                description: Some(
                    "motion_diff floor: world height (m along up_axis) that ground_penetration and the foot contact of foot_sliding and balance_instability are measured against. Default: the output clip's formframe_qa floor_y, else 0. motion_diff.floor_height_m and floor_source (request, clip_qa, assumed) report the one used.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "fps",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Sampling and output frame rate of the clip. Default 30."),
                minimum: Some(1.0),
                maximum: Some(240.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "keep_static_bones",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "true: skin joints that never move still get rest keys. false drops those channels.",
                ),
                default: Some(ConstVal::Bool(false)),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "mass_preset",
            schema: SchemaSpec {
                title: Some("Segment mass rules for motion_diff CoM balance"),
                ref_name: Some("mass_preset"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "mode",
            schema: SchemaSpec {
                description: Some(
                    "extract reports travel. in_place removes it at the highest moving translation channel above the bone, or at the bone itself. keep re-exports the original motion.",
                ),
                enum_vals: Some(&[
                    ConstVal::Str("extract"),
                    ConstVal::Str("in_place"),
                    ConstVal::Str("keep"),
                ]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "model",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("Rigged .glb holding source_clip."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "motion_diff_bones",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                title: Some("Bones motion_diff reports; default top 6 movers"),
                description: Some(
                    "motion_diff.bones: exactly these bones (name or #index), in this order; a name the model lacks is listed in adjusted (unknown_bone). Default, up to 6 bones: the pelvis (else the topmost measured node), then the bones that moved (5 mm of delta or path), largest motion first within each group: prop tips and the last bone of each tail chain, then the topmost hand / wrist, foot / ankle / paw / hoof and head of each chain, then the rest; skipping a bone whose delta stays within max(1 cm, 10% of the larger peak delta) of a reported bone's, or of its nearest measured ancestor's, at every sampled frame. Measured nodes: skin joints and unskinned mesh nodes, minus every node above the lowest common ancestor of the weighted joints.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("string"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "op",
            schema: SchemaSpec {
                const_val: Some(ConstVal::Str("root-motion")),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "output",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("Path of the written .glb; extract writes no clip."),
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
            name: "source_clip",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("Clip whose root travel is measured."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "thresholds",
            schema: SchemaSpec {
                description: Some(
                    "QA bounds overriding built-in ones in the output score. Also motion_diff balance bounds.",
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
            name: "up_axis",
            schema: SchemaSpec {
                title: Some("World up axis for motion_diff heights and slide"),
                description: Some(
                    "motion_diff up axis as a world axis index (0 x, 1 y, 2 z): heights and character height are measured along it, foot slide and the support polygon in the plane across it. motion_diff.basis.up reports it.",
                ),
                default: Some(ConstVal::Num(1.0)),
                enum_vals: Some(&[ConstVal::Num(0.0), ConstVal::Num(1.0), ConstVal::Num(2.0)]),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const OP_CLIP_EDIT_REF_GROUP: RefGroup = RefGroup::B;
pub const OP_CLIP_EDIT_REF_DESC: &str = "Videoless **`keyposes` synthesis** (`anticipation`/`overshoot`/`settle` + weapon-tip IK), additive **`breathing`/`idle_sway`/`look_at`**, **120 Hz `bake_physics`** GLB export, **`smooth_spans`** (impact-protected Gaussian smoothing), **`retime`**, deltas, hand presets, layers, mirror, loop, morphs, key compression";
pub const OP_CLIP_EDIT_REF_KEYS: &str = "`source_clip` or `keyposes`, `frames`, `retime`, `smooth_spans` (`bone`, `from_frame`, `to_frame`, `sigma`, `hit_protect_frames`), `breathing`, `idle_sway`, `look_at`, `bake_physics`, `deltas`, `hand_poses`, `layer`, `mirror`, `loop_blend_frames`, `compress_tol_deg`, `morph_keys`, `keep_static_bones`";
pub const OP_CLIP_EDIT_AGENTS_GOAL: &str = "동작";
pub const OP_CLIP_EDIT_SCHEMA: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "Edit or synthesize an animation clip and export it as GLB: retime (trim, speed), mirror, keyposes, layers, IK, loops, locomotion.",
    ),
    required: &["op", "model", "clip", "output"],
    properties: &[
        FieldSpec {
            name: "additive_layers",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Apply local additive pose before ik_targets, then reach_ik (grip). Frame ranges use clip-edit fps or shot fps.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    required: &["clip"],
                    properties: &[
                        FieldSpec {
                            name: "bones",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                description: Some(
                                    "Bones that get the delta; omitted = every bone.",
                                ),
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
                                    "Output frame where the layer starts (layer clip time 0); default 0.",
                                ),
                                minimum: Some(0.0),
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
                                enum_vals: Some(&[
                                    ConstVal::Str("@rest"),
                                    ConstVal::Str("first_frame"),
                                ]),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "to_frame",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("integer"),
                                description: Some(
                                    "Last output frame the layer applies; default to the end.",
                                ),
                                minimum: Some(0.0),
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
            },
        },
        FieldSpec {
            name: "append_clips",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                title: Some("Clips appended after the base, with transition"),
                description: Some(
                    "Append local poses without root repositioning before other layers; inertialize reuses the last source frame as t=0 and appends target frames starting at B[1], while snap appends all target frames.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    required: &["clip"],
                    properties: &[
                        FieldSpec {
                            name: "clip",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                description: Some(
                                    "Clip of this model appended after the current frames.",
                                ),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "transition_frames",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("integer"),
                                description: Some(
                                    "Frames the inertialize transition takes to settle; default 8.",
                                ),
                                default: Some(ConstVal::Num(8.0)),
                                minimum: Some(1.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "transition_mode",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                description: Some(
                                    "inertialize decays the pose jump at the seam; snap cuts straight in.",
                                ),
                                default: Some(ConstVal::Str("inertialize")),
                                enum_vals: Some(&[
                                    ConstVal::Str("snap"),
                                    ConstVal::Str("inertialize"),
                                ]),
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
            name: "auto_apply_safe",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "Retired. Only false is accepted. Set verify_with_gate:true to measure the requested clip and read gate and suggested_patches. Changes require a new request.",
                ),
                default: Some(ConstVal::Bool(false)),
                const_val: Some(ConstVal::Bool(false)),
                deprecated: true,
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "bake_physics",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "Bake spring chains and NeDO cloth motion to bone keyframes. Cloth requires skirt or sleeve bones for the bake.",
                ),
                properties: &[
                    FieldSpec {
                        name: "cloth_sway",
                        schema: SchemaSpec {
                            title: Some("NeDO cloth simulation by material"),
                            ref_name: Some("cloth_sway"),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "skirt_bones",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("array"),
                            description: Some(
                                "Skirt bones cloth_sway drives; default auto-detected.",
                            ),
                            items: Some(&SchemaSpec {
                                ty: TypeSpec::One("string"),
                                ..SchemaSpec::EMPTY
                            }),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "sleeve_l_bones",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("array"),
                            description: Some(
                                "Left sleeve bones cloth_sway drives; default auto-detected.",
                            ),
                            items: Some(&SchemaSpec {
                                ty: TypeSpec::One("string"),
                                ..SchemaSpec::EMPTY
                            }),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "sleeve_r_bones",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("array"),
                            description: Some(
                                "Right sleeve bones cloth_sway drives; default auto-detected.",
                            ),
                            items: Some(&SchemaSpec {
                                ty: TypeSpec::One("string"),
                                ..SchemaSpec::EMPTY
                            }),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "spring_chains",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("array"),
                            description: Some(
                                "Bone chains simulated as springs and baked as follow-through.",
                            ),
                            items: Some(&SchemaSpec {
                                ref_name: Some("spring_chain"),
                                ..SchemaSpec::EMPTY
                            }),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "warmup_s",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Seconds of 120 Hz steps run on the first frame's pose before frame 0.",
                            ),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "wind",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("array"),
                            title: Some("Wind vector, model space, in WindMode units"),
                            description: Some(
                                "Wind vector, model space (clip-edit bakes without actor placement), read by spring_chains and cloth_sway with the unit and formula of their WindMode (gain, the default: a vector scaled by WindDrag / SkirtWindDrag / SleeveWindDrag, not the air velocity relative to the body; relative_air: the air velocity in m/s).",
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
                ],
                additional_properties: AddlProps::Closed,
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "bake_to_clip",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                title: Some("Also write <stem>.reach_keys.json of reach poses"),
                description: Some(
                    "Also write <output stem>.reach_keys.json: per-frame local TRS of every node reach_ik wrote (chain, fingers, carried prop) + per-entry weights, for 1-frame post-edits. result.baked_keys.",
                ),
                default: Some(ConstVal::Bool(false)),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "breathing",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "Breathing on top of the clip: belly and chest rise and fall along the body's own front, upright or lying. Head and legs stay; shoulders ride the chest; hands stay unless they rest on the torso or hang from a straight arm.",
                ),
                properties: &[
                    FieldSpec {
                        name: "chest_deg",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Chest rise. Trough to peak is about 1.1% of the pelvis-to-neck length per deg: default 2.2 = 11 mm on a 1.6 m body; double it for double the travel.",
                            ),
                            minimum: Some(0.0),
                            maximum: Some(90.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "ease_in_f",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("integer"),
                            description: Some(
                                "Frames the effect fades in after from_frame (smoothstep).",
                            ),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "ease_out_f",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("integer"),
                            description: Some(
                                "Frames the effect fades out before to_frame (smoothstep).",
                            ),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "from_frame",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("integer"),
                            description: Some("First output frame breathing; default 0."),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "loop_safe",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("boolean"),
                            description: Some(
                                "Round to whole cycles over from..to so the clip loops cleanly.",
                            ),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "phase_rad",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some("Start phase of the breath wave, radians."),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "rate_hz",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some("Breaths per second; default 0.28."),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "shoulder_deg",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Shoulder rise: girdle swing on the breath wave, deg; default 1.8. A straight arm that does not hang down stops it, so its hand stays.",
                            ),
                            minimum: Some(0.0),
                            maximum: Some(90.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "spine_deg",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Belly rise, on the lower spine bones. Trough to peak is about 2.3% of the pelvis-to-neck length per deg; default 1 = 10 mm on a 1.6 m body.",
                            ),
                            minimum: Some(0.0),
                            maximum: Some(90.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "to_frame",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("integer"),
                            description: Some(
                                "Last output frame breathing; default the last frame.",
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
            name: "clip",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Name of the animation written; replaces a same-name clip in output.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "compress_tol_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Keyframe reduction: max rotation error, deg; omitted = keep every frame.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "compress_tol_m",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Max translation error for keyframe reduction, m; default 1 mm. Read only with compress_tol_deg.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "config",
            schema: SchemaSpec {
                description: Some(
                    "QA config, inline or JSON path: meters_per_unit, floor_y, hit_frame... Given, it also writes <output stem>.metrics.json.",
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
            name: "deltas",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some("Per-bone rotation/translation offsets over frame ranges."),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    required: &["bone"],
                    properties: &[
                        FieldSpec {
                            name: "bone",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                description: Some("Bone the offset is applied to."),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "ease_in_f",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("integer"),
                                description: Some(
                                    "Frames the offset ramps in after from_frame (smoothstep).",
                                ),
                                minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "ease_out_f",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("integer"),
                                description: Some(
                                    "Frames the offset ramps out before to_frame (smoothstep).",
                                ),
                                minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "from_frame",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("integer"),
                                description: Some("First output frame offset; default 0."),
                                minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "rot_deg",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                title: Some("Local Euler offset [x,y,z], deg, Rz*Ry*Rx"),
                                description: Some(
                                    "Euler degrees [x,y,z], R = Rz*Ry*Rx: rotate about X first, then Y, then Z, about fixed axes (same as intrinsic Z, Y', X''); every rot_deg field uses this order. Applied after the bone's current pose rotation, so about the bone's own local axes.",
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
                                description: Some(
                                    "Last output frame offset; default the last frame.",
                                ),
                                minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "trans",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                title: Some("Offset added to local translation, parent units"),
                                description: Some(
                                    "Added to the bone's local translation: in the parent bone's axes and units (a parent whose world transform scales by s moves the bone s times as far in model space; on a rig under a rotated or 0.01-scaled armature node a model-space offset must be converted first).",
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
                    ],
                    additional_properties: AddlProps::Closed,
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
            name: "floor_y",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("motion_diff floor height along up_axis, m"),
                description: Some(
                    "motion_diff floor: world height (m along up_axis) that ground_penetration and the foot contact of foot_sliding and balance_instability are measured against. Default: the output clip's formframe_qa floor_y, else 0. motion_diff.floor_height_m and floor_source (request, clip_qa, assumed) report the one used.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "fps",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Sample rate of the output clip; every frame field counts at it. Default 30.",
                ),
                minimum: Some(1.0),
                maximum: Some(240.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "frames",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some(
                    "Output frames for keyposes. Past 36000 frames the poses must fit the memory budget (--mem-mb); the error names the size.",
                ),
                minimum: Some(2.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "hand_poses",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some("Finger presets posed on one hand over a frame range."),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    required: &["side", "preset"],
                    properties: &[
                        FieldSpec {
                            name: "curl_strength",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some(
                                    "Curl scale for cylinder_grip only; other presets ignore it.",
                                ),
                                default: Some(ConstVal::Num(0.8)),
                                minimum: Some(0.0),
                                maximum: Some(1.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "from_frame",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("integer"),
                                description: Some("First output frame posed; default 0."),
                                minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "preset",
                            schema: SchemaSpec {
                                description: Some(
                                    "Finger curl set: open/flat_palm flat, fist/grip curled, point extends index. tool preset hand_pose <name> prints the angles.",
                                ),
                                enum_vals: Some(&[
                                    ConstVal::Str("fist"),
                                    ConstVal::Str("grip"),
                                    ConstVal::Str("open"),
                                    ConstVal::Str("point"),
                                    ConstVal::Str("relax"),
                                    ConstVal::Str("cylinder_grip"),
                                    ConstVal::Str("box_support"),
                                    ConstVal::Str("flat_palm"),
                                    ConstVal::Str("pinch"),
                                ]),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "side",
                            schema: SchemaSpec {
                                description: Some(
                                    "Hand whose finger bones are posed, by name side.",
                                ),
                                enum_vals: Some(&[ConstVal::Str("L"), ConstVal::Str("R")]),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "strength",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some(
                                    "Blend from the current pose toward the preset; default 1.",
                                ),
                                minimum: Some(0.0),
                                maximum: Some(1.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "to_frame",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("integer"),
                                description: Some(
                                    "Last output frame posed; default the last frame.",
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
        FieldSpec {
            name: "idle_sway",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some("Procedural idle sway: pelvis shift with spine counter-roll."),
                properties: &[
                    FieldSpec {
                        name: "ease_in_f",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("integer"),
                            description: Some(
                                "Frames the effect fades in after from_frame (smoothstep).",
                            ),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "ease_out_f",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("integer"),
                            description: Some(
                                "Frames the effect fades out before to_frame (smoothstep).",
                            ),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "fore_aft_m",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Front-back pelvis shift amplitude, model units; default 0.006. Runs at twice the rate.",
                            ),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "from_frame",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("integer"),
                            description: Some("First output frame swayed; default 0."),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "loop_safe",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("boolean"),
                            description: Some(
                                "Round to whole cycles over from..to so the clip loops cleanly.",
                            ),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "pelvis_shift_m",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Side-to-side pelvis shift amplitude, model units; default 0.018.",
                            ),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "phase_rad",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some("Start phase of the sway wave, radians."),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "rate_hz",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some("Sway cycles per second; default 0.22."),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "spine_counter_deg",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Spine+chest roll against the shift, deg, split; default 2.",
                            ),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "to_frame",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("integer"),
                            description: Some("Last output frame swayed; default the last frame."),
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
            name: "ik_targets",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Two-bone IK goals, applied after additive_layers and before loop blend.",
                ),
                items: Some(&SchemaSpec {
                    ref_name: Some("ik_target"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "interpolation",
            schema: SchemaSpec {
                description: Some(
                    "bezier writes CUBICSPLINE keys; linear (default) writes LINEAR keys.",
                ),
                enum_vals: Some(&[ConstVal::Str("linear"), ConstVal::Str("bezier")]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "keep_static_bones",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "Keep rest-valued channels of skin joints instead of dropping them.",
                ),
                default: Some(ConstVal::Bool(false)),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "keyposes",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Pose-to-pose keys, frames strictly increasing. Each key is a complete pose: the base pose (rest, or source_clip at that frame) plus this key's root_offset, root_rot_deg, torso_tilt_deg, bone_rot_deg, move_m, turn_deg and ik, applied in that order. A field or bone a key omits is at its base value at that key, not held from the previous key (unlike material_keys); repeat a value to hold it. Between keys the pose blends by the earlier key's curve (linear by default; ease and smoothstep = 3u^2-2u^3, as in material_keys). Before the first key and after the last key the pose holds that key.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    required: &["frame"],
                    properties: &[
                        FieldSpec {
                            name: "bone_rot_deg",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("object"),
                                title: Some("Per-bone local Euler turns, deg, by name/role"),
                                description: Some(
                                    "Bone name, or a role name when no bone has that name (pelvis, chest, head, neck, spine, upper_arm.L, hand.R, thigh.L, foot.R, ...) -> Euler degrees [x,y,z], R = Rz*Ry*Rx (X first, then Y, then Z, about fixed axes), the rot_deg order. Each is applied after that bone's base rotation, so about the bone's own local axes (bone-local; turn_deg is the character-frame form). Positive angles turn counter-clockwise looking down the positive local axis toward the origin (right-hand rule).",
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
                            name: "curve",
                            schema: SchemaSpec {
                                description: Some(
                                    "Easing from this key to the next; default linear.",
                                ),
                                one_of: &[
                                    SchemaSpec {
                                        enum_vals: Some(&[
                                            ConstVal::Str("linear"),
                                            ConstVal::Str("hold"),
                                            ConstVal::Str("step"),
                                            ConstVal::Str("ease"),
                                            ConstVal::Str("smoothstep"),
                                            ConstVal::Str("ease_in"),
                                            ConstVal::Str("ease_out"),
                                            ConstVal::Str("ease_in_out"),
                                            ConstVal::Str("anticipation"),
                                            ConstVal::Str("overshoot"),
                                            ConstVal::Str("settle"),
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
                                    SchemaSpec {
                                        ty: TypeSpec::One("object"),
                                        required: &["preset"],
                                        properties: &[
                                            FieldSpec {
                                                name: "amount",
                                                schema: SchemaSpec {
                                                    ty: TypeSpec::One("number"),
                                                    title: Some(
                                                        "Strength of anticipation/overshoot/settle",
                                                    ),
                                                    description: Some(
                                                        "Strength of anticipation / overshoot / settle (defaults 0.18, 0.18, 0.25); any number, negative inverts the shape.",
                                                    ),
                                                    ..SchemaSpec::EMPTY
                                                },
                                            },
                                            FieldSpec {
                                                name: "preset",
                                                schema: SchemaSpec {
                                                    description: Some(
                                                        "Easing shape; anticipation dips back, overshoot passes, settle wobbles in.",
                                                    ),
                                                    enum_vals: Some(&[
                                                        ConstVal::Str("linear"),
                                                        ConstVal::Str("hold"),
                                                        ConstVal::Str("step"),
                                                        ConstVal::Str("ease"),
                                                        ConstVal::Str("smoothstep"),
                                                        ConstVal::Str("ease_in"),
                                                        ConstVal::Str("ease_out"),
                                                        ConstVal::Str("ease_in_out"),
                                                        ConstVal::Str("anticipation"),
                                                        ConstVal::Str("overshoot"),
                                                        ConstVal::Str("settle"),
                                                    ]),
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
                            name: "frame",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("integer"),
                                description: Some("Output frame where this key's pose is exact."),
                                minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "ik",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                description: Some(
                                    "Two-bone IK goals solved on this key's pose. Re-solved between keys for chains keyed at both.",
                                ),
                                items: Some(&SchemaSpec {
                                    ty: TypeSpec::One("object"),
                                    properties: &[
                                        FieldSpec {
                                            name: "bones",
                                            schema: SchemaSpec {
                                                ty: TypeSpec::One("array"),
                                                description: Some(
                                                    "Explicit [upper, lower, end] parent-child chain.",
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
                                            name: "chain",
                                            schema: SchemaSpec {
                                                description: Some(
                                                    "Limb chain from the rig map, instead of bones.",
                                                ),
                                                enum_vals: Some(&[
                                                    ConstVal::Str("arm.L"),
                                                    ConstVal::Str("arm.R"),
                                                    ConstVal::Str("leg.L"),
                                                    ConstVal::Str("leg.R"),
                                                    ConstVal::Str("arm_l"),
                                                    ConstVal::Str("arm_r"),
                                                    ConstVal::Str("leg_l"),
                                                    ConstVal::Str("leg_r"),
                                                    ConstVal::Str("front_leg.L"),
                                                    ConstVal::Str("front_leg.R"),
                                                    ConstVal::Str("hind_leg.L"),
                                                    ConstVal::Str("hind_leg.R"),
                                                ]),
                                                ..SchemaSpec::EMPTY
                                            },
                                        },
                                        FieldSpec {
                                            name: "move_m",
                                            schema: SchemaSpec {
                                                ty: TypeSpec::One("object"),
                                                title: Some(
                                                    "Tip goal move in the heading frame, meters",
                                                ),
                                                description: Some(
                                                    "Meters in the key's heading frame added to the end's tip point as this key poses it (after tip_offset). Exactly one of target, offset or move_m.",
                                                ),
                                                properties: &[
                                                    FieldSpec {
                                                        name: "fwd",
                                                        schema: SchemaSpec {
                                                            ty: TypeSpec::One("number"),
                                                            description: Some(
                                                                "Meters the tip goal moves toward the body front.",
                                                            ),
                                                            ..SchemaSpec::EMPTY
                                                        },
                                                    },
                                                    FieldSpec {
                                                        name: "right",
                                                        schema: SchemaSpec {
                                                            ty: TypeSpec::One("number"),
                                                            description: Some(
                                                                "Meters the tip goal moves toward the body right.",
                                                            ),
                                                            ..SchemaSpec::EMPTY
                                                        },
                                                    },
                                                    FieldSpec {
                                                        name: "up",
                                                        schema: SchemaSpec {
                                                            ty: TypeSpec::One("number"),
                                                            description: Some(
                                                                "Meters the tip goal moves up.",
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
                                            name: "offset",
                                            schema: SchemaSpec {
                                                ty: TypeSpec::One("array"),
                                                description: Some(
                                                    "Model-space displacement added to the rest-pose tip point (after tip_offset).",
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
                                            name: "pole",
                                            schema: SchemaSpec {
                                                ty: TypeSpec::One("array"),
                                                description: Some(
                                                    "Direction the middle joint bends toward, model space. Default: knees forward, elbows back.",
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
                                                    "world: pole fixed in model space; local: it turns with the chain's parent bone.",
                                                ),
                                                enum_vals: Some(&[
                                                    ConstVal::Str("world"),
                                                    ConstVal::Str("local"),
                                                ]),
                                                ..SchemaSpec::EMPTY
                                            },
                                        },
                                        FieldSpec {
                                            name: "target",
                                            schema: SchemaSpec {
                                                ty: TypeSpec::One("array"),
                                                description: Some("Model-space point."),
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
                                            name: "tip_offset",
                                            schema: SchemaSpec {
                                                ty: TypeSpec::One("array"),
                                                description: Some(
                                                    "Point in the tip bone's local frame (rest pose).",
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
                                                description: Some(
                                                    "Blend of the IK result into this key's pose; interpolated between keys.",
                                                ),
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
                            name: "move_m",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("object"),
                                title: Some("Root move in the key's heading frame, meters"),
                                description: Some(
                                    "Meters (config.meters_per_unit converts) that move the root bone in the key's heading frame: the body front, right and up carried by the key's base pose. Default 0 each.",
                                ),
                                properties: &[
                                    FieldSpec {
                                        name: "fwd",
                                        schema: SchemaSpec {
                                            ty: TypeSpec::One("number"),
                                            description: Some(
                                                "Meters the root moves toward the body front.",
                                            ),
                                            ..SchemaSpec::EMPTY
                                        },
                                    },
                                    FieldSpec {
                                        name: "right",
                                        schema: SchemaSpec {
                                            ty: TypeSpec::One("number"),
                                            description: Some(
                                                "Meters the root moves toward the body right.",
                                            ),
                                            ..SchemaSpec::EMPTY
                                        },
                                    },
                                    FieldSpec {
                                        name: "up",
                                        schema: SchemaSpec {
                                            ty: TypeSpec::One("number"),
                                            description: Some("Meters the root moves up."),
                                            ..SchemaSpec::EMPTY
                                        },
                                    },
                                ],
                                additional_properties: AddlProps::Closed,
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "root_offset",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                description: Some(
                                    "Model-space displacement of the root bone (converted into its parent's frame).",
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
                            name: "root_rot_deg",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                title: Some("Root bone local Euler turn [x,y,z], deg"),
                                description: Some(
                                    "Euler degrees [x,y,z], R = Rz*Ry*Rx (X first, then Y, then Z, about fixed axes), the rot_deg order. Applied after the root bone's base rotation, so about the root's own local axes. Positive angles turn counter-clockwise looking down the positive axis toward the origin (right-hand rule); on a root whose local axes match the model's (X = character left, Y = up, Z = forward) +x bows forward, +y turns left, +z tips the right side down. The root bone is the rig's root role, else the pelvis, else node 0; it turns about its own origin (bone-local; turn_deg is the character-frame form).",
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
                            name: "torso_tilt_deg",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                title: Some("Pitch/yaw/roll of spine+chest, deg, rig axes"),
                                description: Some(
                                    "Degrees [pitch about the rig's lateral axis, yaw about +Y, roll about the rig's forward axis], turned about those model-space axes and split equally over the spine bones and the chest (the root when neither exists). Order like rot_deg: lateral first, then up, then forward. lateral = the rig's left (left minus right upper-arm joint, else upper-leg joint, at rest, flattened to the ground plane; +X when not found), forward = lateral x up. Right-hand rule: +pitch bows the chest forward, +yaw turns it left, +roll tips the right side down (rig axes at rest; turn_deg is the character-frame form).",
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
                            name: "turn_deg",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("object"),
                                title: Some("Character-frame yaw/pitch/roll per body part, deg"),
                                description: Some(
                                    "Character frame: yaw+ toward character left, pitch+ nose up, roll+ right side down; root pivots at pelvis. R = R_up(yaw) R_right(pitch) R_front(roll). Keys: root (heading frame of the key's base pose; the root bone turns, then moves back so the pelvis keeps its place), torso (split equally over the spine bones and chest, root-most first, each about its parent's carried frame), neck (the same over the neck bones and head), or any bone or role name (that bone, about its parent's carried frame). Applied root, torso, neck, then the other keys in hierarchy order; a missing role is an error.",
                                ),
                                additional_properties: AddlProps::Schema(&SchemaSpec {
                                    ty: TypeSpec::One("object"),
                                    properties: &[
                                        FieldSpec {
                                            name: "pitch",
                                            schema: SchemaSpec {
                                                ty: TypeSpec::One("number"),
                                                ..SchemaSpec::EMPTY
                                            },
                                        },
                                        FieldSpec {
                                            name: "roll",
                                            schema: SchemaSpec {
                                                ty: TypeSpec::One("number"),
                                                ..SchemaSpec::EMPTY
                                            },
                                        },
                                        FieldSpec {
                                            name: "yaw",
                                            schema: SchemaSpec {
                                                ty: TypeSpec::One("number"),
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
                }),
                min_items: Some(1),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "layer",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "Override chosen bones with another clip's pose, blended by weight.",
                ),
                required: &["clip", "bones"],
                properties: &[
                    FieldSpec {
                        name: "bones",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("array"),
                            description: Some("Bones taken from the layer clip."),
                            items: Some(&SchemaSpec {
                                ty: TypeSpec::One("string"),
                                ..SchemaSpec::EMPTY
                            }),
                            min_items: Some(1),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "clip",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("string"),
                            description: Some(
                                "Clip whose pose drives the layer bones, sampled at output time.",
                            ),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "include_children",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("boolean"),
                            description: Some("Also take every descendant of the listed bones."),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "model",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("string"),
                            description: Some(
                                "GLB the layer clip comes from; default this model. Bones match by name.",
                            ),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "weight",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Blend toward the layer pose; 1 = replace (default).",
                            ),
                            minimum: Some(0.0),
                            maximum: Some(1.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                ],
                additional_properties: AddlProps::Closed,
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
                ty: TypeSpec::One("object"),
                description: Some("Turn neck and head toward a target over a frame range."),
                properties: &[
                    FieldSpec {
                        name: "ease_in_f",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("integer"),
                            description: Some(
                                "Frames the effect fades in after from_frame (smoothstep).",
                            ),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "ease_out_f",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("integer"),
                            description: Some(
                                "Frames the effect fades out before to_frame (smoothstep).",
                            ),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "forward",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("array"),
                            title: Some("Model front at rest; basis of gaze yaw/pitch"),
                            description: Some(
                                "The model's front at rest, model space; yaw and pitch toward the target are measured and limited in the chest frame built from it. The head's rest rotation maps it to the head-local axis along which the achieved aim is measured (result.look_at.head_local_forward); mode aim turns that axis onto the target. Default: the body front (rig_roles.front, else from the left/right labels, else the geometry; result.look_at.forward_source names which).",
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
                        name: "from_frame",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("integer"),
                            description: Some("First output frame gazing; default 0."),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "lag_s",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Seconds the head lags the target (neck 0.65x); default 0.12.",
                            ),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "max_pitch_deg",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Limit of the head pitch toward the target. Frames past it are reported in adjusted (field look_at.max_pitch_deg, got max_requested_deg and frames).",
                            ),
                            default: Some(ConstVal::Num(35.0)),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "max_yaw_deg",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Limit of the head yaw toward the target. Frames past it are reported in adjusted (field look_at.max_yaw_deg, got max_requested_deg and frames).",
                            ),
                            default: Some(ConstVal::Num(55.0)),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "mode",
                        schema: SchemaSpec {
                            title: Some("additive adds to clip head turn; aim re-aims it"),
                            description: Some(
                                "additive: the eased yaw/pitch toward the target, split neck_share / rest over neck and head, is added on top of the clip's own neck and head rotation (a clip that already turns the head stays turned by that much). aim: the head's rest-facing axis (head_local_forward) is turned onto the target from wherever the clip's head faces, and between target_keys the direction turns along the shortest arc.",
                            ),
                            default: Some(ConstVal::Str("additive")),
                            enum_vals: Some(&[ConstVal::Str("additive"), ConstVal::Str("aim")]),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "neck_share",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Share of the turn on the neck, rest on the head; default 0.4.",
                            ),
                            minimum: Some(0.0),
                            maximum: Some(1.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "target",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("array"),
                            description: Some("Model-space point."),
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
                            ty: TypeSpec::One("object"),
                            description: Some(
                                "Look at a bone of another GLB playing its own clip.",
                            ),
                            required: &["model", "clip"],
                            properties: &[
                                FieldSpec {
                                    name: "bone",
                                    schema: SchemaSpec {
                                        ty: TypeSpec::One("string"),
                                        description: Some(
                                            "Bone of that actor looked at; default its first node.",
                                        ),
                                        ..SchemaSpec::EMPTY
                                    },
                                },
                                FieldSpec {
                                    name: "clip",
                                    schema: SchemaSpec {
                                        ty: TypeSpec::One("string"),
                                        description: Some(
                                            "Clip that actor plays, sampled at this clip's time.",
                                        ),
                                        ..SchemaSpec::EMPTY
                                    },
                                },
                                FieldSpec {
                                    name: "model",
                                    schema: SchemaSpec {
                                        ty: TypeSpec::One("string"),
                                        description: Some("GLB of the looked-at actor."),
                                        ..SchemaSpec::EMPTY
                                    },
                                },
                                FieldSpec {
                                    name: "offset",
                                    schema: SchemaSpec {
                                        ty: TypeSpec::One("array"),
                                        title: Some("Look point in the target bone's local frame"),
                                        description: Some(
                                            "Point in target_actor.bone's local frame (first node without bone), in that model's own space without placement.",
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
                            ],
                            additional_properties: AddlProps::Closed,
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "target_bone",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("string"),
                            title: Some("Own-rig bone the head looks at each frame"),
                            description: Some(
                                "A bone or role name (head, hand.L, ...) of this clip's own rig; the head looks at where each frame poses it. Exactly one of target, target_keys, target_actor or target_bone.",
                            ),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "target_keys",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("array"),
                            title: Some("Animated look target: [frame, x, y, z] keys"),
                            description: Some(
                                "[frame, x, y, z] model-space look targets, frames strictly increasing from >= 0; linear between keys (mode aim: the aim direction from the head turns along the shortest arc from one key's direction to the next), the first and last key held outside them.",
                            ),
                            items: Some(&SchemaSpec {
                                ty: TypeSpec::One("array"),
                                items: Some(&SchemaSpec {
                                    ty: TypeSpec::One("number"),
                                    ..SchemaSpec::EMPTY
                                }),
                                min_items: Some(4),
                                max_items: Some(4),
                                ..SchemaSpec::EMPTY
                            }),
                            min_items: Some(1),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "to_frame",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("integer"),
                            description: Some("Last output frame gazing; default the last frame."),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "weight",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some("Gaze strength multiplier; default 1."),
                            minimum: Some(0.0),
                            maximum: Some(1.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                ],
                additional_properties: AddlProps::Closed,
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "loop_blend_frames",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some("Last N frames ease into frame 0's pose for a seamless loop."),
                minimum: Some(1.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "mass_preset",
            schema: SchemaSpec {
                title: Some("Per-segment mass rules for motion_diff balance"),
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
            name: "mirror",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "Mirror the clip left-right: swap L/R bones, negate X. Foot contacts and QA foot bones swap too.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "model",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("Input GLB whose rig and clips are edited."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "morph_keys",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Morph target weight tracks, one per node and target index. Weights ease between keys by the entry's curve (default linear); the first key's weight holds before it and the last key's after it.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    required: &["node", "target", "keys"],
                    properties: &[
                        FieldSpec {
                            name: "curve",
                            schema: SchemaSpec {
                                description: Some(
                                    "Easing between consecutive [frame, weight] keys; default linear.",
                                ),
                                ref_name: Some("curve"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "keys",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                title: Some("[frame, weight] keys of the morph target"),
                                description: Some(
                                    "[frame, weight] pairs, clip frames at fps, strictly increasing; the weight eases between pairs by the entry's curve (default linear).",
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
                                min_items: Some(1),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "node",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                description: Some("Mesh node whose morph target weight is keyed."),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "target",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("integer"),
                                description: Some("Morph target index on that node's mesh."),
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
            name: "motion_diff_bones",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                title: Some("Bones motion_diff reports; default auto, up to 6"),
                description: Some(
                    "motion_diff.bones: exactly these bones (name or #index), in this order; a name the model lacks is listed in adjusted (unknown_bone). Default, up to 6 bones: the pelvis (else the topmost measured node), then the bones that moved (5 mm of delta or path), largest motion first within each group: prop tips and the last bone of each tail chain, then the topmost hand / wrist, foot / ankle / paw / hoof and head of each chain, then the rest; skipping a bone whose delta stays within max(1 cm, 10% of the larger peak delta) of a reported bone's, or of its nearest measured ancestor's, at every sampled frame. Measured nodes: skin joints and unskinned mesh nodes, minus every node above the lowest common ancestor of the weighted joints.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("string"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "op",
            schema: SchemaSpec {
                const_val: Some(ConstVal::Str("clip-edit")),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "output",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "GLB written: the input model with the edited clip. Must be a new file.",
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
            name: "reach_ik",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                title: Some("Arm reach / prop carry IK layered over the clip"),
                description: Some(
                    "Stage 3 arm reach / prop lock layered over the clip (applied after loop_blend_frames). See $defs/reach_ik; result.reach_report.",
                ),
                items: Some(&SchemaSpec {
                    ref_name: Some("reach_ik"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "retime",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                title: Some("Time warp: [source_frame, output_frame] pairs"),
                description: Some(
                    "[source_frame, output_frame] pairs (frames at fps), both strictly increasing; output frames before the first pair hold its source frame, after the last pair the last. Source clip events (hit_frame, tell_end_frame, foot_contacts) and qa frames are mapped through the same map.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("array"),
                    items: Some(&SchemaSpec {
                        ty: TypeSpec::One("number"),
                        minimum: Some(0.0),
                        ..SchemaSpec::EMPTY
                    }),
                    min_items: Some(2),
                    max_items: Some(2),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(2),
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
            name: "smooth_spans",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Gaussian rotation smoothing over frame spans, sparing hit frames.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    required: &["from_frame", "to_frame"],
                    properties: &[
                        FieldSpec {
                            name: "bone",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                description: Some("Bone smoothed; omitted = every bone."),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "from_frame",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("integer"),
                                description: Some("First output frame smoothed; default 0."),
                                minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "hit_protect_frames",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                description: Some(
                                    "Frames kept unsmoothed; neighbours blend back to match them.",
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
                            name: "hit_protect_margin",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("integer"),
                                description: Some(
                                    "Frames on each side of a hit frame also kept unsmoothed.",
                                ),
                                default: Some(ConstVal::Num(1.0)),
                                minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "sigma",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some(
                                    "Gaussian width in frames; larger = smoother. Kernel spans 3 sigma.",
                                ),
                                default: Some(ConstVal::Num(1.4)),
                                exclusive_minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "to_frame",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("integer"),
                                description: Some(
                                    "Last output frame smoothed; default the last frame.",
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
            name: "solve_6dof",
            schema: SchemaSpec {
                title: Some("RK4 6-DOF physics solve driving one bone"),
                ref_name: Some("solver_6dof"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "source_clip",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Clip of model used as base poses; @rest = rest pose. Its events and QA data carry over.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "thresholds",
            schema: SchemaSpec {
                description: Some(
                    "QA thresholds, inline or path, for verify_with_gate and the metrics file.",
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
            name: "up_axis",
            schema: SchemaSpec {
                title: Some("World up axis for motion_diff heights and floor"),
                description: Some(
                    "motion_diff up axis as a world axis index (0 x, 1 y, 2 z): heights and character height are measured along it, foot slide and the support polygon in the plane across it. motion_diff.basis.up reports it.",
                ),
                default: Some(ConstVal::Num(1.0)),
                enum_vals: Some(&[ConstVal::Num(0.0), ConstVal::Num(1.0), ConstVal::Num(2.0)]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "verify_with_gate",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                title: Some("Score-gate the written clip into result.gate"),
                description: Some(
                    "After writing output, run the score gate (bone_length_change_pct, mesh_penetration_cm, auto grip_checks for each reach_ik hold window) and return result.gate.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    any_of: &[
        SchemaSpec {
            required: &["source_clip"],
            ..SchemaSpec::EMPTY
        },
        SchemaSpec {
            required: &["keyposes"],
            ..SchemaSpec::EMPTY
        },
        SchemaSpec {
            required: &["solve_6dof"],
            ..SchemaSpec::EMPTY
        },
        SchemaSpec {
            required: &["locomotion"],
            ..SchemaSpec::EMPTY
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const OP_CALIBRATE_CAMERA_REF_GROUP: RefGroup = RefGroup::B;
pub const OP_CALIBRATE_CAMERA_REF_DESC: &str = "Auto-calibrate per-panel orthographic cameras (`scale`, center, `yaw`/`pitch`) from 3D rest silhouette";
pub const OP_CALIBRATE_CAMERA_REF_KEYS: &str = "`video`, `cameras`, `clip`, `frame`, `video_frame`, `pyramid`, `bg_mode` (`bilinear`), `shadow_suppress`, `mask_video`";
pub const OP_CALIBRATE_CAMERA_AGENTS_GOAL: &str = "영상 복원";
pub const OP_CALIBRATE_CAMERA_SCHEMA: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some("Estimate orthographic cameras from video and a 3D rest silhouette."),
    required: &["op", "model", "video", "output"],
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
                description: Some("flat: one median border colour; bilinear: corner blend."),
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
                    "RGB distance from background above which = subject. Higher = fewer pixels count as foreground.",
                ),
                default: Some(ConstVal::Num(24.0)),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "cameras",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Starting camera calibration JSON to refine. Omitted: ortho panels side, q45, front, each a third of the video width.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "clip",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("Clip posing the model. Default: the rig's idle clip."),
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
                description: Some("Rate turning frame into clip time, frames/s. Default 30."),
                minimum: Some(1.0),
                maximum: Some(240.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "frame",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some("Clip frame whose pose is rendered. At fps; default 0."),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "front",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Facing direction of the model in model space; must be horizontal (y = 0). Default: detected from the rig (toes, then head minus hips, else +Z).",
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
            name: "mask_video",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Binary mask video used instead of background keying. Red >= 128 is foreground; size and timestamps must match video.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "max_pitch_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Largest camera tilt about its right axis. Default 12."),
                minimum: Some(0.0),
                maximum: Some(90.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "max_scale_pct",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Largest zoom change, percent of camera scale. Default 35."),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "max_yaw_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Largest camera turn about world up. Default 18."),
                minimum: Some(0.0),
                maximum: Some(180.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "meters_per_unit",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Metres per model unit, stored in output cameras. Must be > 0; omitted keeps the cameras value, or 1 for generated panels.",
                ),
                exclusive_minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "model",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("Rigged GLB rendered to match the video."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "op",
            schema: SchemaSpec {
                const_val: Some(ConstVal::Str("calibrate-camera")),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "output",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("Path the calibrated cameras JSON is written to."),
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
            name: "panels",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Panels to calibrate, by name. Default: every panel inside the video width; others are copied unchanged.",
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
            name: "pyramid",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                title: Some("Mask sides per coarse-to-fine level, px"),
                description: Some(
                    "Strictly increasing mask sides in px, 32..32767 (u16 pixel distance map); raster memory at the finest side is checked against the working-memory budget (--mem-mb).",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("integer"),
                    minimum: Some(32.0),
                    maximum: Some(32767.0),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(1),
                unique_items: true,
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "shadow_chroma",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Max chromaticity difference for a shadow pixel. Used with shadow_suppress; higher removes more shadow.",
                ),
                default: Some(ConstVal::Num(0.065)),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "shadow_suppress",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "Treat darker same-hue pixels as background. 38-96% of background luma, chroma within shadow_chroma. Default off.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "video",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("Reference video holding the frame to match."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "video_frame",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some("Video frame the pose is matched against. Default 0."),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const OP_SILHOUETTE_FIT_REF_GROUP: RefGroup = RefGroup::B;
pub const OP_SILHOUETTE_FIT_REF_DESC: &str = "**Skeleton-free video-to-3D motion capture** (`from_video`) + confidence-weighted `views2d` occlusion soft anchor + 3D Visual Hull IK seeding + 8-part ROI";
pub const OP_SILHOUETTE_FIT_REF_KEYS: &str = "`from_video`, `source_clip`, `init_clip`, `video_range`, `views2d`, `keypoint_weight`, `keypoint_confidence_min`, `use_hull`, `hull_res`, `auto_limits`, `bg_mode`, `shadow_suppress`, `pyramid`, `part_weights`, `fit_ik`, `fit_tail`, `auto_foot_lock`, `smooth_sigma`, `keep_static_bones`";
pub const OP_SILHOUETTE_FIT_AGENTS_GOAL: &str = "영상 복원";
pub const OP_SILHOUETTE_FIT_SCHEMA: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "Fit 3D character motion to the silhouettes in a video's camera panels (cameras from calibrate-camera) and optional 2D keypoints.",
    ),
    required: &["op", "model", "video", "cameras", "clip", "output"],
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
            name: "auto_align_frames",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "Match video frames to keyframes by silhouette IoU. Monotone time alignment; refine mode only, ignored with source_frames or retime.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "auto_foot_lock",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "Lock detected foot contacts to the floor (result.floor_y, result.floor_rule). Default: true in from_video mode. result.auto_foot_lock is the value used.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "auto_limit_table",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Rules for auto_limits, replacing the default table. A fitted bone other than the root takes the first rule that lists it in bones, has one of its keywords inside its lower-case name, or lists its anatomy part; it is held to min_deg..max_deg, about one bend axis when hinge. Default: [{keywords: elbow forearm knee calf shin lowerarm lowerleg, max_deg 145, hinge}, {keywords: wrist ankle foot paw hand, max_deg 70}, {keywords: shoulder, parts: arm_left arm_right leg_left leg_right front_left front_right back_left back_right, max_deg 155}, {parts: lower_torso upper_torso head, max_deg 75}].",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    required: &["max_deg"],
                    properties: &[
                        FieldSpec {
                            name: "bones",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                description: Some("Model bone names."),
                                items: Some(&SchemaSpec {
                                    ty: TypeSpec::One("string"),
                                    ..SchemaSpec::EMPTY
                                }),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "hinge",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("boolean"),
                                description: Some(
                                    "Bend about one axis (the rest-pose bend plane) instead of a swing limit.",
                                ),
                                default: Some(ConstVal::Bool(false)),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "keywords",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                description: Some(
                                    "Substrings tested against the lower-case bone name.",
                                ),
                                items: Some(&SchemaSpec {
                                    ty: TypeSpec::One("string"),
                                    ..SchemaSpec::EMPTY
                                }),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "max_deg",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some(
                                    "Largest rotation from rest the rule allows. Hinge rules: largest bend about the hinge axis.",
                                ),
                                minimum: Some(0.0),
                                maximum: Some(180.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "min_deg",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some(
                                    "Least rotation from rest the rule allows. Hinge rules: least bend about the hinge axis.",
                                ),
                                default: Some(ConstVal::Num(0.0)),
                                minimum: Some(0.0),
                                maximum: Some(180.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "parts",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                description: Some(
                                    "Silhouette anatomy parts (as part_bones names them).",
                                ),
                                items: Some(&SchemaSpec {
                                    enum_vals: Some(&[
                                        ConstVal::Str("lower_torso"),
                                        ConstVal::Str("upper_torso"),
                                        ConstVal::Str("head"),
                                        ConstVal::Str("arm_left"),
                                        ConstVal::Str("arm_right"),
                                        ConstVal::Str("leg_left"),
                                        ConstVal::Str("leg_right"),
                                        ConstVal::Str("front_left"),
                                        ConstVal::Str("front_right"),
                                        ConstVal::Str("back_left"),
                                        ConstVal::Str("back_right"),
                                        ConstVal::Str("tail"),
                                        ConstVal::Str("other"),
                                    ]),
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
            name: "auto_limits",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                title: Some("Use auto joint limits when none are given"),
                description: Some(
                    "Limit fitted joints by auto_limit_table when neither config.limits nor the source clip's qa limits exist. Default: true in from_video mode or when auto_limit_table is given. result.joint_limits names the source used and the bones each rule limited.",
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
                description: Some("flat: one median border colour; bilinear: corner blend."),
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
                    "RGB distance from background above which = subject. Higher = fewer pixels count as foreground.",
                ),
                default: Some(ConstVal::Num(24.0)),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "bones",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Bones the fit may rotate, by name. Default: all skinning joints; the root is added when fit_root.",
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
            name: "cameras",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Camera calibration JSON path for the video panels. Projects the model into each panel; video height must equal its H.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "clip",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("Name of the fitted clip written to output."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "config",
            schema: SchemaSpec {
                description: Some(
                    "Quality config: joint limits and floor_y. config.limits overrides auto limits; floor_y sets the foot floor. String = JSON path.",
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
            name: "fit_ik",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "Also try 3-bone limb IK moves toward goals. Goals: triangulated keypoints, visual hull, axis nudges; false = per-bone rotations only.",
                ),
                default: Some(ConstVal::Bool(true)),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "fit_root",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "Fit the root's rotation and position too. false drops the root from the default bones and skips root translation.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "fit_tail",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "Fit tail bones in a final tail stage. false leaves tail bones at the source pose.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "floor_y",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Floor height for penetration/slide/balance, m"),
                description: Some(
                    "motion_diff floor: world height (m along up_axis) that ground_penetration and the foot contact of foot_sliding and balance_instability are measured against. Default: the output clip's formframe_qa floor_y, else 0. motion_diff.floor_height_m and floor_source (request, clip_qa, assumed) report the one used.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "fps",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Frame rate of the fitted clip, frames/s. Default: the video's rate in from_video mode, else 30.",
                ),
                minimum: Some(1.0),
                maximum: Some(240.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "from_video",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "Fit every video frame from a held start pose. false refines source_clip motion; default true when source_clip is omitted.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "hull_res",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                title: Some("Visual-hull voxel resolution per side"),
                description: Some(
                    "Voxels per side of the visual hull (use_hull); memory grows as hull_res^3 and is checked against the working-memory budget (--mem-mb).",
                ),
                default: Some(ConstVal::Num(48.0)),
                minimum: Some(12.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "init_clip",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Clip holding the from_video start pose. Default: source_clip, else the rig's idle clip.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "init_frame",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some(
                    "Frame of init_clip held as the start pose. At fps; must lie inside the clip.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "iterations",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some(
                    "Search sweeps per pyramid level. Default 2; root stage runs at least 3 on the first level, tail stage at least 2.",
                ),
                minimum: Some(1.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "keep_static_bones",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "Write channels for every skin joint, moving or not. false drops unchanged bones from the clip.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "keyframe_step",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some(
                    "Solve every Nth frame, interpolate between. Default 1 in from_video mode or clips <=32 frames, else 3; the last frame is always solved.",
                ),
                minimum: Some(1.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "keyframes",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Clip frames solved directly; others interpolate. Smoothstep blend of neighbouring keyframe corrections; overrides keyframe_step.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("integer"),
                    minimum: Some(0.0),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(1),
                unique_items: true,
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "keypoint_confidence_min",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "2D keypoints below this confidence are ignored. Applies to views2d reprojection and IK goals.",
                ),
                default: Some(ConstVal::Num(0.15)),
                minimum: Some(0.0),
                maximum: Some(1.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "keypoint_weight",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Weight of the keypoint guidance term in the score. views2d reprojection plus tracks bone directions; 0 turns guidance off. Default 0.15.",
                ),
                minimum: Some(0.0),
                maximum: Some(2.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "mapping",
            schema: SchemaSpec {
                description: Some(
                    "Track joint -> model bone links for guidance. Default: inferred from the rig and tracks. String = JSON path.",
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
            name: "mask_video",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Binary mask video used instead of background keying. Red >= 128 is foreground; size and timestamps must match video.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "mass_preset",
            schema: SchemaSpec {
                title: Some("Segment mass rules for motion_diff CoM balance"),
                ref_name: Some("mass_preset"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "max_angle_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Largest rotation a bone may turn from the source pose. Default 150 in from_video mode, else 28.",
                ),
                minimum: Some(0.0),
                maximum: Some(180.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "max_root_tilt_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Largest root rotation from source pose, root stage. Default max_angle_deg, else 150 in from_video mode or 25.",
                ),
                minimum: Some(0.0),
                maximum: Some(180.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "model",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("Rigged GLB whose silhouette is fitted."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "motion_diff_bones",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                title: Some("Bones motion_diff reports; default top 6 movers"),
                description: Some(
                    "motion_diff.bones: exactly these bones (name or #index), in this order; a name the model lacks is listed in adjusted (unknown_bone). Default, up to 6 bones: the pelvis (else the topmost measured node), then the bones that moved (5 mm of delta or path), largest motion first within each group: prop tips and the last bone of each tail chain, then the topmost hand / wrist, foot / ankle / paw / hoof and head of each chain, then the rest; skipping a bone whose delta stays within max(1 cm, 10% of the larger peak delta) of a reported bone's, or of its nearest measured ancestor's, at every sampled frame. Measured nodes: skin joints and unskinned mesh nodes, minus every node above the lowest common ancestor of the weighted joints.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("string"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "op",
            schema: SchemaSpec {
                const_val: Some(ConstVal::Str("silhouette-fit")),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "output",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("GLB path: the model plus the fitted clip."),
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
            name: "panels",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Camera panels whose masks are fitted, by name. Default: every cameras panel inside the video width.",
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
            name: "part_bones",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "Part -> bones assigned to that silhouette part. Overrides name-based part classification; each bone may be listed once.",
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
            name: "part_weights",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "Part -> weight of its mask overlap in the fit score. Default 1.3; lower/upper torso and other 1.0; 0 ignores the part.",
                ),
                additional_properties: AddlProps::Schema(&SchemaSpec {
                    ty: TypeSpec::One("number"),
                    minimum: Some(0.0),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "preserve_feet",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "Keep the source clip's foot contacts planted. IK holds contact feet in place and lifts the root above the floor; false skips it.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "proxy_faces",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some(
                    "Triangle budget of the decimated proxy mesh. Only for models over 4000 triangles; levels >=256 px use 4x. Default 2500.",
                ),
                minimum: Some(1.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "pyramid",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                title: Some("Mask sides per coarse-to-fine level, px"),
                description: Some(
                    "Strictly increasing mask sides in px, 32..32767 (u16 pixel distance map); memory is checked against the working-memory budget (--mem-mb).",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("integer"),
                    minimum: Some(32.0),
                    maximum: Some(32767.0),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(1),
                unique_items: true,
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "regularize",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Penalty on drift from source pose and neighbour keys. Higher = closer to source clip and adjacent keyframes. Default 0.015 from_video, else 0.08.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "retime",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "[video_frame, clip_frame] anchors mapping clip to video. Video frame interpolates between anchors; first clip_frame must be 0.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("array"),
                    items: Some(&SchemaSpec {
                        ty: TypeSpec::One("integer"),
                        minimum: Some(0.0),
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
            name: "robust_panels",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "Down-weight panels whose IoU lags the median. Needs 3+ panels; false weighs every panel equally.",
                ),
                default: Some(ConstVal::Bool(true)),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "root_first",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "Run a root-only stage before the limbs. Per pyramid level, needs fit_root; false fits root and limbs together.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "shadow_chroma",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Max chromaticity difference for a shadow pixel. Used with shadow_suppress; higher removes more shadow.",
                ),
                default: Some(ConstVal::Num(0.065)),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "shadow_suppress",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "Treat darker same-hue pixels as background. 38-96% of background luma, chroma within shadow_chroma. Default on in from_video mode, else off.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "smooth_sigma",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Post-fit rotation smoothing sigma, frames"),
                description: Some(
                    "Gaussian rotation smoothing sigma in frames applied after the fit; 0 turns it off. Default: 0.8 in from_video mode, else 0. result.smooth_sigma is the value used.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "source_clip",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Clip whose motion is refined to match the video. Omitted = from_video mode; with from_video true it is the start pose.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "source_frames",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Video frame per clip frame, increasing. Rounded to decoded frames; replaced by video_range in from_video mode.",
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
            name: "symmetry_weight",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Penalty for crossed L/R limbs and torso roll > 60 deg. 0 (default) turns it off.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "tail_bones",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Bones fitted in the tail stage, by name. Default: tail-part bones that deform, are named tail or have children.",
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
            name: "tail_max_angle_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Largest tail-bone rotation from the source pose. Default 40."),
                minimum: Some(0.0),
                maximum: Some(180.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "tail_smooth",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Penalty on bend differences of adjacent tail bones. Higher = smoother tail curve. Default 0.12.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "thresholds",
            schema: SchemaSpec {
                description: Some(
                    "Score bounds; silhouette_iou_pct warn is the IoU target. Sets result iou_target_pct and target_reached. String = JSON path.",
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
                description: Some(
                    "3D joint tracks JSON; bone directions guide the fit. Weighted by keypoint_weight.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "up_axis",
            schema: SchemaSpec {
                title: Some("World up axis for motion_diff heights and slide"),
                description: Some(
                    "motion_diff up axis as a world axis index (0 x, 1 y, 2 z): heights and character height are measured along it, foot slide and the support polygon in the plane across it. motion_diff.basis.up reports it.",
                ),
                default: Some(ConstVal::Num(1.0)),
                enum_vals: Some(&[ConstVal::Num(0.0), ConstVal::Num(1.0), ConstVal::Num(2.0)]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "use_hull",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "Seed limbs from the visual hull of 2+ panels. Default: true in from_video mode. result.use_hull is the value used.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "use_video_pts",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "Keep variable frame rate (VFR) presentation times for from_video keys. The first selected frame is time zero. Default false uses frame index / fps. Fitting and smoothing still operate on frame indices.",
                ),
                default: Some(ConstVal::Bool(false)),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "video",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("Reference video whose silhouettes are fitted."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "video_range",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                title: Some("Video frames fitted in from_video mode"),
                description: Some(
                    "[first, last] decoded video frames (from 0), inclusive, fitted in direct mode, one pose per frame. Default all frames.",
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
            name: "views2d",
            schema: SchemaSpec {
                description: Some(
                    "2D keypoints per camera panel, guiding the fit. Map panel -> detections or path; needs cameras. One .npz path fits a one-panel cameras.",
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
            name: "warm_start",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "Seed each keyframe from its neighbour's fit. First sweep runs forward then backward; false solves keyframes independently.",
                ),
                default: Some(ConstVal::Bool(true)),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "work_size",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                title: Some("Finest mask side, px; sets pyramid levels"),
                description: Some(
                    "Side in px of the finest square mask level, default 96 (up to 160: one level; up to 320: 96 and work_size; larger: 96, 256 and work_size); ignored when pyramid is given. At most 32767 (u16 pixel distance map); mask and work-buffer memory is checked against the working-memory budget (--mem-mb).",
                ),
                default: Some(ConstVal::Num(96.0)),
                minimum: Some(32.0),
                maximum: Some(32767.0),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const OP_SAMPLE_REF_GROUP: RefGroup = RefGroup::D;
pub const OP_SAMPLE_REF_DESC: &str = "Extract 3D world-space bone positions at specified frames";
pub const OP_SAMPLE_REF_KEYS: &str = "`clip`, `bones`, `frames`, `fps`";
pub const OP_SAMPLE_AGENTS_GOAL: &str = "동작";
pub const OP_SAMPLE_SCHEMA: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "Sample bone positions and other channels from a clip or shot actor; summary adds per-bone range, peak speed and foot contacts.",
    ),
    required: &["op", "model"],
    properties: &[
        FieldSpec {
            name: "actor",
            schema: SchemaSpec {
                title: Some("Sample a shot actor's timeline, not the bare clip"),
                description: Some(
                    "Samples the clip, placement and timeline of a shot.actors[] item. Live IK, spring chains and wind are skipped and listed in adjusted. To sample the solved pose, bake it with clip-edit first.",
                ),
                ref_name: Some("shot_actor"),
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
            name: "bones",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                title: Some("Bones to sample, by node name or rig role"),
                description: Some(
                    "Node names (or #index) or rig role keys (pelvis, chest, head, jaw, eye.L, shoulder|upper_arm|forearm|hand|thigh|shin|foot|toe with .L/.R); an exact node name wins over a role. Default: the pelvis, chest, head, hand.L/R and foot.L/R (limb ends; on a quadruped hand = front leg) and the tail tip the rig has, labelled by role key (tail tip by node name).",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("string"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "channels",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                title: Some("Per-frame columns: pos, fwd, up, ypr, vel, speed"),
                description: Some(
                    "Per-frame columns, in this order, of the columns reply (rows [f, b, ...], b = index into result bones): pos x,y,z m (0.001); fwd fx,fy,fz and up ux,uy,uz = the bone's character front and up carried by its world rotation since rest, unit vectors (0.001); ypr yaw,pitch,roll deg (0.1) of that carried frame against the model's rest character frame, q = R_up(yaw)*R_right(pitch)*R_front(roll), yaw+ toward the character's left, pitch+ front up, roll+ right side down; vel vx,vy,vz m/s (0.01) = position difference over [t - 0.5/fps, t + 0.5/fps] clamped to [0, duration]; speed = |vel| m/s. Vectors are in result space (world includes the actor placement). Default [\"pos\"]; none when summary is true. Giving channels, summary true or actor selects the columns reply.",
                ),
                items: Some(&SchemaSpec {
                    enum_vals: Some(&[
                        ConstVal::Str("pos"),
                        ConstVal::Str("fwd"),
                        ConstVal::Str("up"),
                        ConstVal::Str("ypr"),
                        ConstVal::Str("vel"),
                        ConstVal::Str("speed"),
                    ]),
                    ..SchemaSpec::EMPTY
                }),
                unique_items: true,
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "clip",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Clip name or #index to sample; @rest = rest pose. With actor, fills the actor's clip or must match it.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "contact",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                title: Some("Ground, height and speed rule for summary contacts"),
                description: Some(
                    "Contact rule of summary.contacts (contact-detect's rule, one ground for all bones). Used only with summary true.",
                ),
                properties: &[
                    FieldSpec {
                        name: "ground_y",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Ground height in result space, m. Defaults to the lowest per-bone 5th-percentile y, which requires at least one sampled bone. See result.summary.ground_y.",
                            ),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "height_m",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Largest height above ground_y that counts as contact, m. Default 0.035 (contact-detect).",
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
                                "Largest step speed that counts as contact, m/s. Default 0.6 (contact-detect).",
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
                description: Some(
                    "Frame rate that maps frame numbers to clip seconds. Omitted frames sample every frame at this rate.",
                ),
                minimum: Some(1.0),
                maximum: Some(240.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "frames",
            schema: SchemaSpec {
                description: Some(
                    "Frame numbers; frame f is at time f / fps s. \"all\" (default) = 0..=round(duration x fps), duration = the clip's, or the actor timeline's with actor.",
                ),
                one_of: &[
                    SchemaSpec {
                        ty: TypeSpec::One("array"),
                        items: Some(&SchemaSpec {
                            ty: TypeSpec::One("integer"),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        }),
                        ..SchemaSpec::EMPTY
                    },
                    SchemaSpec {
                        const_val: Some(ConstVal::Str("all")),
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
                description: Some("Rigged .glb whose bones are sampled."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "op",
            schema: SchemaSpec {
                const_val: Some(ConstVal::Str("sample")),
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
        FieldSpec {
            name: "summary",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                title: Some("Per-bone range, path, peak speed and contacts"),
                description: Some(
                    "true: result.summary, one row per bone over the sampled frames (which must increase): [b, min [x,y,z] m, max [x,y,z] m, path_m = summed distance between samples, peak_mps = largest step speed (distance / (frame gap / fps)), peak_f = the frame that step ends on (null with one frame), low_y m, low_f = first frame at low_y, contacts = frame spans \"a-b,c\" where y - ground_y <= contact.height_m and step speed <= contact.speed_mps]. Default false.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    one_of: &[
        SchemaSpec {
            required: &["clip"],
            ..SchemaSpec::EMPTY
        },
        SchemaSpec {
            required: &["actor"],
            ..SchemaSpec::EMPTY
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const OP_UNDO_REF_GROUP: RefGroup = RefGroup::D;
pub const OP_UNDO_REF_DESC: &str = "**Zero-mesh-copy transactional rollback**: restore prior skeleton rest pose & animation channels via `steps` or `checkpoint_id` (`Arc`-shared static meshes + atomic `NaN`/quaternion/cycle guard)";
pub const OP_UNDO_REF_KEYS: &str = "`model`, `steps`, `checkpoint_id`, `output`, `in_place`";
pub const OP_UNDO_AGENTS_GOAL: &str = "동작";
pub const OP_UNDO_SCHEMA: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "Restore skeleton rest pose and animation channels to a prior lightweight zero-mesh-copy checkpoint.",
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
            name: "checkpoint_id",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Revert back through the edit that returned this id. Overrides steps.",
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
            name: "in_place",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some("true with no output: overwrite model with the reverted GLB."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "model",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("GLB whose last recorded edits are reverted."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "op",
            schema: SchemaSpec {
                const_val: Some(ConstVal::Str("undo")),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "output",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Path the reverted GLB is written to. Required unless in_place is true.",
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
            name: "steps",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some(
                    "Recorded edits to revert, newest first. Ignored when checkpoint_id is set.",
                ),
                minimum: Some(1.0),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    any_of: &[
        SchemaSpec {
            required: &["output"],
            ..SchemaSpec::EMPTY
        },
        SchemaSpec {
            required: &["in_place"],
            properties: &[FieldSpec {
                name: "in_place",
                schema: SchemaSpec {
                    const_val: Some(ConstVal::Bool(true)),
                    ..SchemaSpec::EMPTY
                },
            }],
            ..SchemaSpec::EMPTY
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_CAMERAS_DOC: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "Camera calibration document, as written by render and calibrate-camera; read inline or from a cameras.json path.",
    ),
    required: &["H", "panels"],
    properties: &[
        FieldSpec {
            name: "H",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Panel height px; must equal video height"),
                description: Some(
                    "Panel height in pixels; silhouette readers need an integer equal to the video height.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "basis_coordinates",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Free-text note on the right/up/centre basis (written by the renderer).",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "floor",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Floor level in world units (written by the renderer)."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "height",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Subject height in world units; used to derive meters_per_unit when none is given.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "matrix_coordinates",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Free-text note on the matrix conventions (written by the renderer).",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "meters_per_unit",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("World units to meters; used when the op does not set its own."),
                exclusive_minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "ortho_scale",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Orthographic scale (written by the renderer)."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "panels",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some("Camera panels, one per view."),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    description: Some(
                        "One camera panel; its projection is read from P_pixel, else K_ortho + world_to_camera, else right/up/centre/px_per_m/w.",
                    ),
                    properties: &[
                        FieldSpec {
                            name: "K_ortho",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                description: Some(
                                    "3x4 orthographic intrinsics; used with world_to_camera.",
                                ),
                                items: Some(&SchemaSpec {
                                    ty: TypeSpec::One("array"),
                                    items: Some(&SchemaSpec {
                                        ty: TypeSpec::One("number"),
                                        ..SchemaSpec::EMPTY
                                    }),
                                    min_items: Some(4),
                                    max_items: Some(4),
                                    ..SchemaSpec::EMPTY
                                }),
                                min_items: Some(3),
                                max_items: Some(3),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "P_pixel",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                description: Some(
                                    "3x4 world-to-pixel projection, row-major; wins over the other forms.",
                                ),
                                items: Some(&SchemaSpec {
                                    ty: TypeSpec::One("array"),
                                    items: Some(&SchemaSpec {
                                        ty: TypeSpec::One("number"),
                                        ..SchemaSpec::EMPTY
                                    }),
                                    min_items: Some(4),
                                    max_items: Some(4),
                                    ..SchemaSpec::EMPTY
                                }),
                                min_items: Some(3),
                                max_items: Some(3),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "centre",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                description: Some("Panel centre point, Blender Z-up coordinates."),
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
                                description: Some(
                                    "Panel name; views and overlays pick a panel by this name.",
                                ),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "px_per_m",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some("Orthographic scale in pixels per world unit."),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "right",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                description: Some("Camera right axis, Blender Z-up coordinates."),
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
                            name: "up",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                description: Some("Camera up axis, Blender Z-up coordinates."),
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
                            name: "w",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some(
                                    "Panel width in pixels; required by the right/up/centre form and by overlays.",
                                ),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "world_to_camera",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                description: Some(
                                    "4x4 row-major world-to-camera matrix; used with K_ortho.",
                                ),
                                items: Some(&SchemaSpec {
                                    ty: TypeSpec::One("array"),
                                    items: Some(&SchemaSpec {
                                        ty: TypeSpec::One("number"),
                                        ..SchemaSpec::EMPTY
                                    }),
                                    min_items: Some(4),
                                    max_items: Some(4),
                                    ..SchemaSpec::EMPTY
                                }),
                                min_items: Some(4),
                                max_items: Some(4),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "x0",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("integer"),
                                description: Some(
                                    "Left edge of this panel in the composite image, pixels (default 0).",
                                ),
                                minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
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

pub const FACET_MOTION_DIFF_REPORT: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "Token-efficient character-relative motion delta, kinematics, and physical/anatomical advisory warnings.",
    ),
    required: &["summary", "basis", "bones"],
    properties: &[
        FieldSpec {
            name: "balance",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "Present when a foot is grounded on some sampled frame. Support polygon: convex hull of the grounded foot joints, each a disc of support_pad_m. com: the mass-weighted CoM on the ground plane; capture_point: CoM + horizontal CoM velocity x sqrt(CoM height above the floor / 9.81).",
                ),
                required: &["frames_supported", "support_pad_m", "com", "capture_point"],
                properties: &[
                    FieldSpec {
                        name: "capture_point",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("object"),
                            required: &["max_offset_m", "frames_outside"],
                            properties: &[
                                FieldSpec {
                                    name: "frame",
                                    schema: SchemaSpec {
                                        ty: TypeSpec::One("integer"),
                                        description: Some(
                                            "Frame of max_offset_m; present when frames_outside > 0.",
                                        ),
                                        minimum: Some(0.0),
                                        ..SchemaSpec::EMPTY
                                    },
                                },
                                FieldSpec {
                                    name: "frames_outside",
                                    schema: SchemaSpec {
                                        ty: TypeSpec::One("integer"),
                                        minimum: Some(0.0),
                                        ..SchemaSpec::EMPTY
                                    },
                                },
                                FieldSpec {
                                    name: "max_offset_m",
                                    schema: SchemaSpec {
                                        ty: TypeSpec::One("number"),
                                        description: Some(
                                            "Largest distance outside the support polygon; 0 inside.",
                                        ),
                                        minimum: Some(0.0),
                                        ..SchemaSpec::EMPTY
                                    },
                                },
                            ],
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "com",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("object"),
                            required: &["max_offset_m", "frames_outside"],
                            properties: &[
                                FieldSpec {
                                    name: "frame",
                                    schema: SchemaSpec {
                                        ty: TypeSpec::One("integer"),
                                        description: Some(
                                            "Frame of max_offset_m; present when frames_outside > 0.",
                                        ),
                                        minimum: Some(0.0),
                                        ..SchemaSpec::EMPTY
                                    },
                                },
                                FieldSpec {
                                    name: "frames_outside",
                                    schema: SchemaSpec {
                                        ty: TypeSpec::One("integer"),
                                        minimum: Some(0.0),
                                        ..SchemaSpec::EMPTY
                                    },
                                },
                                FieldSpec {
                                    name: "max_offset_m",
                                    schema: SchemaSpec {
                                        ty: TypeSpec::One("number"),
                                        description: Some(
                                            "Largest distance outside the support polygon; 0 inside.",
                                        ),
                                        minimum: Some(0.0),
                                        ..SchemaSpec::EMPTY
                                    },
                                },
                            ],
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "frames_supported",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("integer"),
                            minimum: Some(1.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "support_pad_m",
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
            name: "basis",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                required: &["forward", "right", "up"],
                properties: &[
                    FieldSpec {
                        name: "forward",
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
                        name: "right",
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
                        name: "up",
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
                ],
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "bones",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "delta_m: output minus source (or rest) position along the character axes of basis, in metres; see the request's motion_diff_bones for which bones.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    required: &[
                        "bone",
                        "peak_f",
                        "delta_m",
                        "arc_m",
                        "peak_vel_mps",
                        "peak_vel_f",
                        "peak_acc_mps2",
                    ],
                    properties: &[
                        FieldSpec {
                            name: "arc_m",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some("Path length over the clip (m)."),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "bone",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "delta_m",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("object"),
                                required: &["fwd", "right", "up"],
                                properties: &[
                                    FieldSpec {
                                        name: "fwd",
                                        schema: SchemaSpec {
                                            ty: TypeSpec::One("number"),
                                            ..SchemaSpec::EMPTY
                                        },
                                    },
                                    FieldSpec {
                                        name: "right",
                                        schema: SchemaSpec {
                                            ty: TypeSpec::One("number"),
                                            ..SchemaSpec::EMPTY
                                        },
                                    },
                                    FieldSpec {
                                        name: "up",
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
                            name: "jerk_spike",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("object"),
                                description: Some("f: frame, mps3: jerk (m/s^3)."),
                                required: &["f", "mps3"],
                                properties: &[
                                    FieldSpec {
                                        name: "f",
                                        schema: SchemaSpec {
                                            ty: TypeSpec::One("integer"),
                                            minimum: Some(0.0),
                                            ..SchemaSpec::EMPTY
                                        },
                                    },
                                    FieldSpec {
                                        name: "mps3",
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
                            name: "peak_acc_mps2",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some("Peak acceleration (m/s^2)."),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "peak_f",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("integer"),
                                description: Some("Frame of the largest delta_m."),
                                minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "peak_vel_f",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("integer"),
                                description: Some("Frame of peak_vel_mps."),
                                minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "peak_vel_mps",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some("Peak speed (m/s)."),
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
            name: "floor_height_m",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Floor height along up_axis that ground_penetration and foot contact use.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "floor_source",
            schema: SchemaSpec {
                description: Some("request floor_y, the clip's formframe_qa floor_y, or 0."),
                enum_vals: Some(&[
                    ConstVal::Str("request"),
                    ConstVal::Str("clip_qa"),
                    ConstVal::Str("assumed"),
                ]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "sample_stride_frames",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some(
                    "Present when the clip has more than 300 frames: every Nth frame was sampled.",
                ),
                minimum: Some(2.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "suggested_patches",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    required: &["op", "issue", "patch", "reason"],
                    properties: &[
                        FieldSpec {
                            name: "frame",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("integer"),
                                minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "issue",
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
                            name: "patch",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("object"),
                                description: Some("Free-form: a request fragment for op."),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "reason",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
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
            name: "summary",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "warnings",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "ground_penetration {bone, max_depth_m, frames [first, last]}, foot_sliding {bone, slide_m, frames}, balance_instability {offset_m, frame, lean_m {fwd, right}, phase_hint} (with thresholds.balance_offset_m), capture_point_outside {offset_m, frame} (with thresholds.capture_point_offset_m), self_collision_or_hyperextension {kind, bone, jump_deg, frame | bones, penetration_m, frame} (snap: a local turn above 115 deg, or above 60 deg across a quaternion sign flip, between sampled frames; its clip-edit non_hit_angular_pop patch only when thresholds names popping, popping_min_deg or popping_accel_deg_s2). Measured nodes only (see motion_diff_bones).",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_REACH_IK: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "Analytical two-bone arm IK (rotation only, bone lengths fixed). hand_to_prop: hand_offset lands on target_pos | prop+prop_anchor | prop_socket; weight eases 0->ik_weight over reach_start..contact_start, holds to contact_end, eases out to release_end (or durations: contact_start = reach_start+blend_in_frames, contact_end = +hold_frames, release_end = +blend_out_frames; do not mix the two forms). Per-bone local slerp(original, IK, ik_weight). prop_to_hand: prop follows hand+hand_offset (+rel_rotation, default locked at grab_frame) on grab_frame..release_frame, blended in over attach_blend_frames before grab. Soft reach above soft_reach*arm length; out-of-reach targets clamp and report unreachable_deficit_cm. finger_overrides always win over grip_pose. Mode-only fields (an entry of the other mode ignores them, as the baseline did, and the response adjusted lists each: field reach_ik.<i>.<field>, why ignored_by_mode; prop_anchor beside prop_socket: why socket_is_anchor): hand_to_prop reads target_pos, target_rotation, palm_clearance_cm, surface_normal, pole_target, soft_reach, clavicle_assist, max_clavicle_deg, elbow_swivel_deg, reach_start, contact_start, contact_end, release_end, blend_in_frames, hold_frames, blend_out_frames; prop_to_hand reads grab_frame, release_frame, attach_blend_frames, after_release, grip_tolerance_deg, and prop_anchor only with prop. result.reach_report[]: max_error_cm / mean_error_cm = solver error before the ik_weight blend, final_max_error_cm / final_mean_error_cm = on the pose after this entry's blend (later entries and bake_physics can still move it), target_reached, and when clamped unreachable_deficit_cm, unreachable_deficit_m (model units), unreachable_frames.",
    ),
    properties: &[
        FieldSpec {
            name: "after_release",
            schema: SchemaSpec {
                description: Some(
                    "hold leaves the prop where released; return blends it back to its clip pose.",
                ),
                default: Some(ConstVal::Str("hold")),
                enum_vals: Some(&[ConstVal::Str("hold"), ConstVal::Str("return")]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "arm",
            schema: SchemaSpec {
                title: Some("Arm whose IK chain is auto-picked"),
                description: Some(
                    "Auto chain from the humanoid map: clavicle (optional) -> upper arm -> forearm -> hand.",
                ),
                enum_vals: Some(&[ConstVal::Str("left_arm"), ConstVal::Str("right_arm")]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "attach_blend_frames",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                title: Some("Frames the prop blends in/out around grab"),
                description: Some(
                    "Frames before grab_frame (and after release_frame with after_release return) the prop blends over; cut at the clip ends.",
                ),
                default: Some(ConstVal::Num(2.0)),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "blend_in_frames",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some("Frame steps reach_start->contact_start (default 0)."),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "blend_out_frames",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some("Frame steps contact_end->release_end (default 0)."),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "bones",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some("Explicit [clavicle?, upper, fore, hand] instead of arm."),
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
            name: "clavicle_assist",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "Let the clavicle turn toward goals near full reach, up to max_clavicle_deg.",
                ),
                default: Some(ConstVal::Bool(false)),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "contact_end",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some("Last full-weight frame; default the last frame."),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "contact_start",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some("Frame the IK reaches full weight; default 0."),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "elbow_swivel_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Elbow swivel about shoulder-wrist axis, deg"),
                description: Some(
                    "Rotate the elbow about the shoulder->wrist goal axis (right-hand rule), on top of pole_target or the torso auto-pole. Grip point unchanged.",
                ),
                default: Some(ConstVal::Num(0.0)),
                minimum: Some(-180.0),
                maximum: Some(180.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "finger_overrides",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                title: Some("Absolute local rotations for finger bones"),
                description: Some(
                    "Absolute local rotation [x,y,z,w] per hand-descendant bone; replaces the grip_pose target for that bone (exact at full weight).",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    required: &["bone", "rotation"],
                    properties: &[
                        FieldSpec {
                            name: "bone",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                description: Some(
                                    "Finger bone under the hand whose rotation is set.",
                                ),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "rotation",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                title: Some("Finger local rotation quaternion [x,y,z,w]"),
                                description: Some(
                                    "Quaternion [x,y,z,w]: the finger bone's local rotation (relative to its parent), replacing the pose value.",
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
                    ],
                    additional_properties: AddlProps::Closed,
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "grab_frame",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some("prop_to_hand: frame the prop attaches to the hand."),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "grip_pose",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some("Finger preset posed with the reach weight."),
                required: &["preset"],
                properties: &[
                    FieldSpec {
                        name: "curl_strength",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some("Curl scale for cylinder_grip only; default 0.8."),
                            default: Some(ConstVal::Num(0.8)),
                            minimum: Some(0.0),
                            maximum: Some(1.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "preset",
                        schema: SchemaSpec {
                            description: Some(
                                "Finger curl: cylinder_grip wraps, pinch, relax; flat_palm/box_support flat.",
                            ),
                            enum_vals: Some(&[
                                ConstVal::Str("relax"),
                                ConstVal::Str("cylinder_grip"),
                                ConstVal::Str("box_support"),
                                ConstVal::Str("flat_palm"),
                                ConstVal::Str("pinch"),
                            ]),
                            ..SchemaSpec::EMPTY
                        },
                    },
                ],
                additional_properties: AddlProps::Closed,
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "grip_tolerance_cm",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Grip check distance tolerance, cm"),
                description: Some(
                    "cm tolerance of the grip check this entry adds to verify_with_gate: max_distance_cm (prop_anchor, prop_socket, prop_to_hand) or max_penetration_cm (surface_contact).",
                ),
                default: Some(ConstVal::Num(0.05)),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "grip_tolerance_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("prop_to_hand grip angle tolerance, deg"),
                description: Some(
                    "prop_to_hand: max_angle_deg of its grip check (hand-to-prop rotation locked at grab_frame).",
                ),
                default: Some(ConstVal::Num(0.5)),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "hand_offset",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some("Grip point in the hand bone's local frame."),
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
            name: "hold_frames",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                title: Some("Full-weight frames after contact_start"),
                description: Some(
                    "Frame steps contact_start->contact_end (default: to last frame - blend_out_frames).",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "id",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Entry name in reach_report, grip checks and warnings; default reach_<i>.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "ik_weight",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Blend of IK over the original pose"),
                description: Some(
                    "hand_to_prop: hold-window blend, 0.5 = exact per-bone slerp midpoint of original and IK pose; below 1 the auto grip check is skipped. prop_to_hand: blends only grip_pose / finger_overrides; the prop attachment and its grip check stay full.",
                ),
                default: Some(ConstVal::Num(1.0)),
                minimum: Some(0.0),
                maximum: Some(1.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "max_clavicle_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Max clavicle turn toward far goals, deg"),
                description: Some(
                    "With clavicle_assist: the most the clavicle turns toward the goal (the turn never passes the full arc to it), ramped in from 0.9 x arm reach.",
                ),
                default: Some(ConstVal::Num(12.0)),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "mode",
            schema: SchemaSpec {
                description: Some(
                    "hand_to_prop moves the arm to the goal; prop_to_hand moves the prop to the hand.",
                ),
                default: Some(ConstVal::Str("hand_to_prop")),
                enum_vals: Some(&[ConstVal::Str("hand_to_prop"), ConstVal::Str("prop_to_hand")]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "palm_clearance_cm",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Gap kept between palm and prop surface, cm"),
                description: Some(
                    "cm: pushes the goal out along surface_normal, else the outward normal of the prop or socket node's nearest rigid-mesh triangle (rest pose, node-local). > 0 on a prop turns the auto grip check into surface_contact (max_gap_cm = palm_clearance_cm + 1).",
                ),
                default: Some(ConstVal::Num(0.0)),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "pole_target",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Model-space point the elbow bends toward; default torso auto-pole.",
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
            name: "prop",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                title: Some("Prop node the hand reaches or carries"),
                description: Some(
                    "Prop node; goal = prop.pt(prop_anchor) every frame (hand_to_prop), or the node rewritten to follow the hand (prop_to_hand).",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "prop_anchor",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some("Grip point in the prop node's local frame; default its origin."),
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
            name: "prop_socket",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Node whose origin is the goal. prop_to_hand: its parent is the carried prop.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "reach_start",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some(
                    "Frame the IK weight starts ramping in. Default contact_start (0 with durations).",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "rel_rotation",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Hand rotation relative to the prop node, quaternion [x,y,z,w]. prop_to_hand: prop rotation in the hand frame; default as at grab_frame.",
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
            name: "release_end",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some("Frame the IK weight is back to 0; default contact_end."),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "release_frame",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some(
                    "prop_to_hand: last frame the prop follows the hand; default last.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "soft_reach",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Reach fraction where wrist easing starts"),
                description: Some(
                    "Fraction of the arm reach above which the wrist distance eases exponentially toward full extension; >= 1 disables the easing.",
                ),
                default: Some(ConstVal::Num(0.98)),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "surface_normal",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                title: Some("Push direction for palm_clearance_cm"),
                description: Some(
                    "Surface normal for palm_clearance_cm: model space with target_pos; in the prop or socket node's local frame with prop_anchor.",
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
                description: Some("Model-space point."),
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
            name: "target_rotation",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Hand rotation at the goal, model-space quaternion [x,y,z,w]. Omitted keeps the animated one.",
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
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const FACET_RESULT_ALIGN: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    required: &["frames", "fps", "anchors"],
    properties: &[
        FieldSpec {
            name: "anchors",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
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
            name: "fps",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "frames",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "motion_diff",
            schema: SchemaSpec {
                ref_name: Some("motion_diff_report"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "physics_baked",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "quality_file",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_RESULT_CALIBRATE_CAMERA: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    properties: &[
        FieldSpec {
            name: "iou_target_pct",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "The silhouette_iou_pct warn bound of profiles/thresholds.json (75).",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "mean_iou_after_pct",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "mean_iou_before_pct",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "output",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "panels",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                additional_properties: AddlProps::Schema(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    properties: &[
                        FieldSpec {
                            name: "iou_after_pct",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "iou_before_pct",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "pitch_delta_deg",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "scale_ratio",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "shift_after_px",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "shift_before_px",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "target_reached",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("boolean"),
                                description: Some(
                                    "shift_after_px <= shift_target_px and iou_after_pct >= iou_target_pct.",
                                ),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "yaw_delta_deg",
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
            name: "shift_target_px",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "The silhouette_shift_px warn bound of profiles/thresholds.json (10), so a reached panel is one score does not flag.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "target_reached",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "Every panel reached; each one that did not adds a calibrate-camera line to warnings.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "video_frame",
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
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_RESULT_CLIP_EDIT: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    required: &[
        "frames",
        "fps",
        "keyframes_before",
        "keyframes_after",
        "applied_edits",
        "warnings",
    ],
    properties: &[
        FieldSpec {
            name: "applied_edits",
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
            name: "auto_rejected_patches",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Proposed reach_ik values rejected by validation. Each row has op, issue, path, value and error. No edits are applied.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "baked_keys",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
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
            name: "fps",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "frames",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "gate",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "With verify_with_gate. Measures the requested poses without changing them. frames_checked gives the inclusive range.",
                ),
                properties: &[
                    FieldSpec {
                        name: "failures",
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
                        name: "frames_checked",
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
                        name: "omitted_count",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("integer"),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "status",
                        schema: SchemaSpec {
                            enum_vals: Some(&[
                                ConstVal::Str("PASS"),
                                ConstVal::Str("WARN"),
                                ConstVal::Str("FAIL"),
                            ]),
                            ..SchemaSpec::EMPTY
                        },
                    },
                ],
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "ik_report",
            schema: SchemaSpec {
                ref_name: Some("ik_report"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "keyframes_after",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "keyframes_before",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "keypose_facing",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "Present when a keypose sets root_rot_deg, torso_tilt_deg or bone_rot_deg: per such keypose (cols keypose, frame, root_yaw_deg, head_yaw_deg) the model-space yaw of the rig's rest-pose forward carried by the root bone keyposes turn and by the head, in degrees about +Y: 0 = +Z, positive toward +X; head_yaw_deg null without a detected head. Measured on the synthesized key pose (before retime and later edits).",
                ),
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
        FieldSpec {
            name: "keypose_ik_report",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "keyposes[].ik goals, each judged on its key and on every frame eased toward the next key's goal on the same chain. reached = goals in reach on every judged frame; rows = one per goal clamped out of reach (full extension or the fold limit |upper - lower|, 1e-9 slack; no bone stretch), columns as cols: keypose, frame, bones, unreachable_deficit_m (worst overshoot, model units), unreachable_frames (ranges, e.g. \"5-12,20\").",
                ),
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
                        name: "reached",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("integer"),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "rows",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("array"),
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
        FieldSpec {
            name: "locomotion",
            schema: SchemaSpec {
                ref_name: Some("locomotion_report"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "look_at",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "With look_at (both modes): head_bone, forward (model front used, model space), forward_source (caller, else the body frame source: override | names | hierarchy | geometry | default), head_local_forward (the head-local axis the achieved aim is measured along; mode aim turns it onto the target), and off_spans when some full-weight frame (weight x ease envelope = 1) has an achieved aim more than 0.5 deg off the wanted one (mode additive keeps the clip's own head turn, so a clip that turns the head shows spans): columns from, to, frame (the span's worst frame), wanted_yaw_deg, wanted_pitch_deg, achieved_yaw_deg, achieved_pitch_deg (chest frame, at that frame; pitch positive downward), yaw_limited_frames, pitch_limited_frames.",
                ),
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
            name: "motion_diff",
            schema: SchemaSpec {
                ref_name: Some("motion_diff_report"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "physics_baked",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "bake_physics report. guards counts spring-chain limits, anchor resets, non-finite states and cloth bone rotation limits. Non-finite states and anchor resets also add a line to warnings.",
                ),
                properties: &[
                    FieldSpec {
                        name: "cloth_backend",
                        schema: SchemaSpec {
                            description: Some(
                                "NeDO simulation when cloth_sway is active, otherwise null.",
                            ),
                            enum_vals: Some(&[ConstVal::Str("nedo"), ConstVal::Null]),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "cloth_bones",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("integer"),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "guards",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("object"),
                            properties: &[
                                FieldSpec {
                                    name: "bend_capped_bone_frames",
                                    schema: SchemaSpec {
                                        ty: TypeSpec::One("integer"),
                                        description: Some(
                                            "Chain bone frames whose spring turn was held at the chain's MaxBendDeg.",
                                        ),
                                        minimum: Some(0.0),
                                        ..SchemaSpec::EMPTY
                                    },
                                },
                                FieldSpec {
                                    name: "capped_steps",
                                    schema: SchemaSpec {
                                        ty: TypeSpec::One("integer"),
                                        description: Some(
                                            "120 Hz steps on which a chain spring reached its displacement cap (LeafLen x (1.8 + 0.4 per link)).",
                                        ),
                                        minimum: Some(0.0),
                                        ..SchemaSpec::EMPTY
                                    },
                                },
                                FieldSpec {
                                    name: "cloth_clamped_bone_frames",
                                    schema: SchemaSpec {
                                        ty: TypeSpec::One("integer"),
                                        description: Some(
                                            "Cloth bone frames whose turn was held at 45 deg.",
                                        ),
                                        minimum: Some(0.0),
                                        ..SchemaSpec::EMPTY
                                    },
                                },
                                FieldSpec {
                                    name: "nonfinite_bone_frames",
                                    schema: SchemaSpec {
                                        ty: TypeSpec::One("integer"),
                                        description: Some(
                                            "Chain bone frames skipped for a non-finite spring state; they keep their animated pose.",
                                        ),
                                        minimum: Some(0.0),
                                        ..SchemaSpec::EMPTY
                                    },
                                },
                                FieldSpec {
                                    name: "reset_steps",
                                    schema: SchemaSpec {
                                        ty: TypeSpec::One("integer"),
                                        description: Some(
                                            "Steps on which an anchor jumped more than 3 m (a cut or teleport), so its springs restarted at rest; warnings names the frames.",
                                        ),
                                        minimum: Some(0.0),
                                        ..SchemaSpec::EMPTY
                                    },
                                },
                                FieldSpec {
                                    name: "speed_capped_steps",
                                    schema: SchemaSpec {
                                        ty: TypeSpec::One("integer"),
                                        description: Some(
                                            "Steps on which a chain anchor moved faster than the 18 m/s spring speed limit.",
                                        ),
                                        minimum: Some(0.0),
                                        ..SchemaSpec::EMPTY
                                    },
                                },
                            ],
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "posed_bone_frames",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("integer"),
                            description: Some(
                                "Bone x frame poses the springs and cloth actually turned.",
                            ),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "spring_bones",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("integer"),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "stable",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("boolean"),
                            description: Some(
                                "No chain link hit a non-finite spring state (false adds a bake_physics line to warnings).",
                            ),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "ticks_120hz",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("integer"),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "warmup_s",
                        schema: SchemaSpec {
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
            name: "quality_file",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "reach_report",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Per reach_ik goal. frames lists ramp start, contact start, contact end and release end. Errors and unreachable deficits are in cm.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    properties: &[
                        FieldSpec {
                            name: "chain",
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
                            name: "final_max_error_cm",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "final_mean_error_cm",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "fingers_overridden",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("integer"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "fingers_posed",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("integer"),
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
                            name: "hold_frames_checked",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("integer"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "id",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "ik_weight",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "max_clavicle_deg",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "max_error_cm",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "mean_error_cm",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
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
                            name: "unreachable_deficit_cm",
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
            name: "reach_solve_ms",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Time spent solving reach_ik in milliseconds."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "solve_6dof_report",
            schema: SchemaSpec {
                ref_name: Some("solve_6dof_report"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "stage_ms",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "Elapsed milliseconds for each executed stage including export and optional gate verification.",
                ),
                additional_properties: AddlProps::Schema(&SchemaSpec {
                    ty: TypeSpec::One("number"),
                    minimum: Some(0.0),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "suggested_patches",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Candidate palm clearance in cm with op, issue, path and value. Never applied to the output.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "total_ms",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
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
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_RESULT_CONTACT_DETECT: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    required: &["joints", "contacts", "contact_spans"],
    properties: &[
        FieldSpec {
            name: "contact_ground",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "Ground height per tracked point, along the up axis, in the track units.",
                ),
                additional_properties: AddlProps::Schema(&SchemaSpec {
                    ty: TypeSpec::One("number"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "contact_ground_rule",
            schema: SchemaSpec {
                description: Some(
                    "request.ground: the given ground; point_height_p5: the 5th percentile of each point's up coordinate.",
                ),
                enum_vals: Some(&[
                    ConstVal::Str("request.ground"),
                    ConstVal::Str("point_height_p5"),
                ]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "contact_spans",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "contacts",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "joints",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_RESULT_GAME_TIMING: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    required: &[
        "retime",
        "hit_frame",
        "tell_end_frame",
        "frames",
        "game_duration_s",
    ],
    properties: &[
        FieldSpec {
            name: "frames",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "game_duration_s",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "hit_frame",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "retime",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "tell_end_frame",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_RESULT_MIRROR_FIX: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    required: &["joints", "corrected_frames"],
    properties: &[
        FieldSpec {
            name: "corrected_frames",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "joints",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_RESULT_RETARGET: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    required: &[
        "frames",
        "fps",
        "contact_samples",
        "repaired_points",
        "swapped_groups",
        "max_contact_error_model_units",
    ],
    properties: &[
        FieldSpec {
            name: "calib_frames",
            schema: SchemaSpec {
                ty: TypeSpec::Many(&["array", "null"]),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("number"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "calibration",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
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
            name: "contact_samples",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "contacts_reached",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "Every foot contact lay within its leg's reach after the root shift (two-bone reach: full extension and the fold limit |upper - lower|, 1e-9 slack). False adds a line to warnings; the leg is clamped, never stretched.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "events",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                explicit_empty_required: true,
                properties: &[
                    FieldSpec {
                        name: "duration_s",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "foot_contacts",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("object"),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "fps",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "hit_frame",
                        schema: SchemaSpec {
                            ty: TypeSpec::Many(&["number", "null"]),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "hit_s",
                        schema: SchemaSpec {
                            ty: TypeSpec::Many(&["number", "null"]),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "tell_end_frame",
                        schema: SchemaSpec {
                            ty: TypeSpec::Many(&["integer", "null"]),
                            ..SchemaSpec::EMPTY
                        },
                    },
                ],
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "floor_rule",
            schema: SchemaSpec {
                description: Some(
                    "config.floor_y: given; calibration_pose_mesh_min_y: the lowest skinned vertex of the calibrated pose.",
                ),
                enum_vals: Some(&[
                    ConstVal::Str("config.floor_y"),
                    ConstVal::Str("calibration_pose_mesh_min_y"),
                ]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "floor_y",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Floor height used for foot contacts and the clip's qa, model units.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "fps",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "frames",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "hit_frame",
            schema: SchemaSpec {
                ty: TypeSpec::Many(&["number", "null"]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "idle_anchor_foot",
            schema: SchemaSpec {
                ty: TypeSpec::Many(&["string", "null"]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "ik_report",
            schema: SchemaSpec {
                description: Some(
                    "One row per ik_targets entry: bones, frames [from, to], and the reach deficit when its goal was out of reach.",
                ),
                ref_name: Some("ik_report"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "max_contact_deficit_model_units",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Present when contacts_reached is false: how far out of reach the worst foot contact was.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "max_contact_error_model_units",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "motion_diff",
            schema: SchemaSpec {
                ref_name: Some("motion_diff_report"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "physics_baked",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "quality_file",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "repaired_points",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "rig",
            schema: SchemaSpec {
                ty: TypeSpec::Many(&["object", "null"]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "root_scale",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "rotation_sigma",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Gaussian rotation smoothing sigma used, in output frames (0 = none).",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "source_contact_frames",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "source_event",
            schema: SchemaSpec {
                ty: TypeSpec::Many(&["object", "null"]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "source_frames",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("number"),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(1),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "source_range",
            schema: SchemaSpec {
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
            name: "swapped_groups",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "tell_held_frames",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "[first, last] output frames that hold the tell pose (hold_tell_pose).",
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
            name: "unreachable_contact_frames",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Frames with an out-of-reach foot contact, as ranges (e.g. \"5-12,20\"). Present with max_contact_deficit_model_units.",
                ),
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
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_RESULT_ROOT_MOTION: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    required: &["frames", "fps", "world_displacement"],
    properties: &[
        FieldSpec {
            name: "checkpoint_id",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "clip",
            schema: SchemaSpec {
                ty: TypeSpec::Many(&["string", "null"]),
                description: Some("Name of the exported clip, or null for extract."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "correction_node",
            schema: SchemaSpec {
                ty: TypeSpec::Many(&["string", "null"]),
                description: Some("Node adjusted by in_place, or null in other modes."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "fps",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "frames",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "motion_diff",
            schema: SchemaSpec {
                ref_name: Some("motion_diff_report"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "physics_baked",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "quality_file",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "world_displacement",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_RESULT_SAMPLE: SchemaSpec = SchemaSpec {
    one_of: &[
        SchemaSpec {
            ty: TypeSpec::One("array"),
            description: Some(
                "Reply when the request gives none of channels, summary true, actor: per frame {<bone as requested>: [x,y,z]}, model space, m, full precision.",
            ),
            items: Some(&SchemaSpec {
                ty: TypeSpec::One("object"),
                ..SchemaSpec::EMPTY
            }),
            ..SchemaSpec::EMPTY
        },
        SchemaSpec {
            ty: TypeSpec::One("object"),
            description: Some("Columns reply."),
            properties: &[
                FieldSpec {
                    name: "bones",
                    schema: SchemaSpec {
                        ty: TypeSpec::One("array"),
                        description: Some(
                            "Bone labels as requested (role keys for the default set); b in rows indexes this list.",
                        ),
                        items: Some(&SchemaSpec {
                            ty: TypeSpec::One("string"),
                            ..SchemaSpec::EMPTY
                        }),
                        ..SchemaSpec::EMPTY
                    },
                },
                FieldSpec {
                    name: "cols",
                    schema: SchemaSpec {
                        ty: TypeSpec::One("array"),
                        description: Some("f, b, then the channel columns."),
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
                    name: "resolved",
                    schema: SchemaSpec {
                        ty: TypeSpec::One("array"),
                        description: Some("Node name per bone."),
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
                        description: Some("One row per sampled frame and bone."),
                        items: Some(&SchemaSpec {
                            ty: TypeSpec::One("array"),
                            ..SchemaSpec::EMPTY
                        }),
                        ..SchemaSpec::EMPTY
                    },
                },
                FieldSpec {
                    name: "space",
                    schema: SchemaSpec {
                        description: Some(
                            "model: clip in model space; world: actor placement applied.",
                        ),
                        enum_vals: Some(&[ConstVal::Str("model"), ConstVal::Str("world")]),
                        ..SchemaSpec::EMPTY
                    },
                },
                FieldSpec {
                    name: "summary",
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
                                name: "ground_y",
                                schema: SchemaSpec {
                                    ty: TypeSpec::One("number"),
                                    description: Some("Ground height used for contacts, m."),
                                    ..SchemaSpec::EMPTY
                                },
                            },
                            FieldSpec {
                                name: "rows",
                                schema: SchemaSpec {
                                    ty: TypeSpec::One("array"),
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
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_RESULT_SILHOUETTE_FIT: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    properties: &[
        FieldSpec {
            name: "auto_foot_lock",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "auto_locked_foot_frames",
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
            name: "fitted_keyframes",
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
            name: "floor_rule",
            schema: SchemaSpec {
                enum_vals: Some(&[
                    ConstVal::Str("config.floor_y"),
                    ConstVal::Str("source_clip_qa"),
                    ConstVal::Str("rest_mesh_min_y"),
                ]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "floor_y",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Floor height used by the foot lock, model units."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "fps",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "frames",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "hull_seeded_limbs",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "improved_frames",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "iou_target_pct",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "The silhouette_iou_pct warn bound of the request's thresholds over profiles/thresholds.json (75), so a reached fit is one score does not flag. Absent, with target_reached, when thresholds sets silhouette_iou_pct to null.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "joint_limits",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                properties: &[
                    FieldSpec {
                        name: "by_rule",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("array"),
                            description: Some(
                                "One row per rule that limited a bone: rule (index in the source list), max_deg, min_deg when not 0, hinge when true, bones.",
                            ),
                            items: Some(&SchemaSpec {
                                ty: TypeSpec::One("object"),
                                ..SchemaSpec::EMPTY
                            }),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "source",
                        schema: SchemaSpec {
                            enum_vals: Some(&[
                                ConstVal::Str("config.limits"),
                                ConstVal::Str("source_clip_qa"),
                                ConstVal::Str("auto_limit_table"),
                                ConstVal::Str("auto_default"),
                                ConstVal::Str("none"),
                            ]),
                            ..SchemaSpec::EMPTY
                        },
                    },
                ],
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "keypoint_anchor_report",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "matched_source_frames",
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
            name: "mean_iou_after_pct",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "mean_iou_before_pct",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "mean_shift_after_px",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "mean_shift_before_px",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "min_iou_after_pct",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "min_iou_before_pct",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "motion_diff",
            schema: SchemaSpec {
                ref_name: Some("motion_diff_report"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "panel_reliability",
            schema: SchemaSpec {
                ref_name: Some("panel_reliability"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "panels_used",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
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
            name: "parts_after",
            schema: SchemaSpec {
                ref_name: Some("silhouette_part_summary"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "parts_before",
            schema: SchemaSpec {
                ref_name: Some("silhouette_part_summary"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "per_frame_iou",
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
            name: "per_frame_shift",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    properties: &[
                        FieldSpec {
                            name: "frame",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("integer"),
                                minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "panels",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("object"),
                                additional_properties: AddlProps::Schema(&SchemaSpec {
                                    ty: TypeSpec::One("object"),
                                    properties: &[
                                        FieldSpec {
                                            name: "shift_after_px",
                                            schema: SchemaSpec {
                                                ty: TypeSpec::One("number"),
                                                minimum: Some(0.0),
                                                ..SchemaSpec::EMPTY
                                            },
                                        },
                                        FieldSpec {
                                            name: "shift_before_px",
                                            schema: SchemaSpec {
                                                ty: TypeSpec::One("number"),
                                                minimum: Some(0.0),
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
                            name: "source_frame",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("integer"),
                                minimum: Some(0.0),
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
            name: "smooth_sigma",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Rotation smoothing sigma used, in frames."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "symmetry_report",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                properties: &[
                    FieldSpec {
                        name: "checked_pairs",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("integer"),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "crossovers",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("array"),
                            items: Some(&SchemaSpec {
                                ty: TypeSpec::One("object"),
                                properties: &[
                                    FieldSpec {
                                        name: "frame",
                                        schema: SchemaSpec {
                                            ty: TypeSpec::One("integer"),
                                            minimum: Some(0.0),
                                            ..SchemaSpec::EMPTY
                                        },
                                    },
                                    FieldSpec {
                                        name: "lateral_margin",
                                        schema: SchemaSpec {
                                            ty: TypeSpec::One("number"),
                                            ..SchemaSpec::EMPTY
                                        },
                                    },
                                    FieldSpec {
                                        name: "pair",
                                        schema: SchemaSpec {
                                            ty: TypeSpec::One("array"),
                                            items: Some(&SchemaSpec {
                                                ty: TypeSpec::One("string"),
                                                ..SchemaSpec::EMPTY
                                            }),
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
                        name: "max_torso_twist_deg",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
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
                ],
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "symmetry_warnings",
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
            name: "tail_bones_fitted",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "target_reached",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "mean_iou_after_pct >= iou_target_pct. False adds a silhouette-fit line to warnings.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "timing",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "Direct video only. Relative key times and presentation timestamp (PTS) differences in seconds, measured at the first and last selected samples and the worst frame.",
                ),
                properties: &[
                    FieldSpec {
                        name: "basis",
                        schema: SchemaSpec {
                            enum_vals: Some(&[ConstVal::Str("video_pts"), ConstVal::Str("fps")]),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "key_span_s",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "max_abs_delta_s",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "source_span_s",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "source_start_s",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "worst_source_frame",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("integer"),
                            ..SchemaSpec::EMPTY
                        },
                    },
                ],
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "use_hull",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "warnings",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some("symmetry_warnings plus the fit verdict line."),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("string"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_RESULT_SYNC_CHECK: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    required: &["status", "events"],
    properties: &[
        FieldSpec {
            name: "events",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "status",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_RESULT_TRIANGULATE: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    required: &[
        "space",
        "fps",
        "frames",
        "joints",
        "reprojection",
        "flagged",
    ],
    properties: &[
        FieldSpec {
            name: "calib",
            schema: SchemaSpec {
                ty: TypeSpec::Many(&["object", "null"]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "calib_frame",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "chain_flips",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "flagged",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "fps",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "frames",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "joints",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "meters_per_unit",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "outlier_views_dropped",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "panel_selection",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "panel_swaps",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "reliable_range",
            schema: SchemaSpec {
                ty: TypeSpec::Many(&["array", "null"]),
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
            name: "repaired_points",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "reprojection",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "reprojection_rms_px",
            schema: SchemaSpec {
                ty: TypeSpec::Many(&["number", "null"]),
                description: Some(
                    "RMS reprojection error over every triangulated point and its kept views (null when no point had two rays).",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "space",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "target_reached",
            schema: SchemaSpec {
                ty: TypeSpec::Many(&["boolean", "null"]),
                description: Some(
                    "reprojection_rms_px <= error_px (default 4 px, the bound score warns reproj_error_px at, and the gate outlier views are dropped by). False adds a line to warnings: the kept rays still disagree, so the cameras or the 2D joints' image size are off.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "tracking_status",
            schema: SchemaSpec {
                enum_vals: Some(&[ConstVal::Str("observed"), ConstVal::Str("insufficient")]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "unit_basis",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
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
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_RESULT_UNDO: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    required: &[
        "restored",
        "checkpoint_id",
        "steps_reverted",
        "reverted_ops",
        "output",
        "clips",
        "remaining_checkpoints",
        "snapshot_bytes",
        "elapsed_ms",
        "summary",
    ],
    properties: &[
        FieldSpec {
            name: "checkpoint_id",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "clips",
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
            name: "elapsed_ms",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "output",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "remaining_checkpoints",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "restored",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "reverted_ops",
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
            name: "snapshot_bytes",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "steps_reverted",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(1.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "summary",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_SILHOUETTE_PART_SUMMARY: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    additional_properties: AddlProps::Schema(&SchemaSpec {
        ty: TypeSpec::One("object"),
        properties: &[
            FieldSpec {
                name: "mean_coverage_pct",
                schema: SchemaSpec {
                    ty: TypeSpec::One("number"),
                    ..SchemaSpec::EMPTY
                },
            },
            FieldSpec {
                name: "mean_local_iou_pct",
                schema: SchemaSpec {
                    ty: TypeSpec::One("number"),
                    ..SchemaSpec::EMPTY
                },
            },
            FieldSpec {
                name: "mean_shift_px",
                schema: SchemaSpec {
                    ty: TypeSpec::One("number"),
                    ..SchemaSpec::EMPTY
                },
            },
        ],
        ..SchemaSpec::EMPTY
    }),
    ..SchemaSpec::EMPTY
};
