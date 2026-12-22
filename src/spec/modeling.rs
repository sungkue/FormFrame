// OpSpec source. After editing, sync the derived JSON schema and documentation via
// cargo test --test p1_doc_drift_gate sync_repo_docs_and_schema -- --ignored
#![allow(
    clippy::approx_constant,
    clippy::excessive_precision,
    clippy::needless_update
)]

use super::{AddlProps, ConstVal, FieldSpec, RefGroup, SchemaSpec, TypeSpec};

pub const OP_MAKE_MODEL_REF_GROUP: RefGroup = RefGroup::A;
pub const OP_MAKE_MODEL_REF_DESC: &str = "Built-in pure-Rust procedural modeler: `.mm` scripts with CSG (`cut`/`intersect`/`add`), loft/revolve/sweep, automatic UV atlas and a 4-view preview PNG (`formframe make-model spec`)";
pub const OP_MAKE_MODEL_REF_KEYS: &str =
    "`script_file`, `script`, `output`, `preview`, `compact`, `overwrite`";
pub const OP_MAKE_MODEL_AGENTS_GOAL: &str = "형상";
pub const OP_MAKE_MODEL_SCHEMA: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "Pure-Rust 3D modeler: supports fast Python-like procedural CSG scripts (script_file / script) with ~0.1s 4-view shaded PNG preview, as well as declarative JSON parts.",
    ),
    required: &["op"],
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
                title: Some("Anchor lists cut to center/top/bottom and related ones; default true"),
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
            name: "edge_wear",
            schema: SchemaSpec {
                title: Some(
                    "Edge wear baked into the output GLB: strength 0..1 or an edge_wear object",
                ),
                description: Some(
                    "Optional one-shot edge wear bake applied directly to the output GLB: a strength 0..1 (0 = none), or a bake-maps edge_wear object.",
                ),
                one_of: &[
                    SchemaSpec {
                        ty: TypeSpec::One("number"),
                        minimum: Some(0.0),
                        maximum: Some(1.0),
                        ..SchemaSpec::EMPTY
                    },
                    SchemaSpec {
                        ty: TypeSpec::One("object"),
                        description: Some(
                            "bake-maps edge_wear object; strength defaults to 0.6 here.",
                        ),
                        properties: &[
                            FieldSpec {
                                name: "cavity_occlusion",
                                schema: SchemaSpec {
                                    ty: TypeSpec::One("number"),
                                    description: Some(
                                        "Crevice darkening of the base color and crevice roughness scale; default 0.45.",
                                    ),
                                    ..SchemaSpec::EMPTY
                                },
                            },
                            FieldSpec {
                                name: "highlight_tint",
                                schema: SchemaSpec {
                                    ty: TypeSpec::One("array"),
                                    title: Some(
                                        "Linear albedo worn edges move toward; default [0.92, 0.94, 0.98]",
                                    ),
                                    description: Some(
                                        "Linear albedo the worn base color moves toward, 0..1 scale (not 0..255); default [0.92, 0.94, 0.98].",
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
                                name: "metallic_delta",
                                schema: SchemaSpec {
                                    ty: TypeSpec::One("number"),
                                    description: Some("Metallic added at full wear; default 0.15."),
                                    ..SchemaSpec::EMPTY
                                },
                            },
                            FieldSpec {
                                name: "roughness_delta",
                                schema: SchemaSpec {
                                    ty: TypeSpec::One("number"),
                                    description: Some(
                                        "Roughness added at full wear; default -0.18.",
                                    ),
                                    ..SchemaSpec::EMPTY
                                },
                            },
                            FieldSpec {
                                name: "strength",
                                schema: SchemaSpec {
                                    ty: TypeSpec::One("number"),
                                    description: Some("Wear mask scale; default 0.65."),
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
            name: "generators",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Native seeded assets in meters, ground origin, +Y up, +Z front. tree: broadleaf/pine/shrub with layered foliage clusters and pine needle fans, grass: meadow/wild (one rooted tuft), car: sedan/hatch/wagon, house: timber/stucco/modern, rock: fractured/river/layered, street: residential. Seed defaults to index. Style defaults to seed modulo the style count except street, which runs along local Z with its origin at the road center.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    required: &["kind"],
                    properties: &[
                        FieldSpec {
                            name: "at",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                description: Some(
                                    "Bottom contact point [x, y, z] in metres; the asset rests on it.",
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
                            name: "branch_bend",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some(
                                    "Pine or broadleaf branch sag and lateral curvature. 0 straight scaffold, 1 strongest. Omit for seeded variation.",
                                ),
                                minimum: Some(0.0),
                                maximum: Some(1.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "car",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("boolean"),
                                description: Some("Street only. Include a parked car."),
                                default: Some(ConstVal::Bool(true)),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "houses_per_side",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("integer"),
                                description: Some(
                                    "Street only. Number of houses along each side of the road.",
                                ),
                                default: Some(ConstVal::Num(3.0)),
                                minimum: Some(1.0),
                                maximum: Some(6.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "kind",
                            schema: SchemaSpec {
                                title: Some("Asset category"),
                                enum_vals: Some(&[
                                    ConstVal::Str("tree"),
                                    ConstVal::Str("grass"),
                                    ConstVal::Str("house"),
                                    ConstVal::Str("korean_house"),
                                    ConstVal::Str("car"),
                                    ConstVal::Str("rock"),
                                    ConstVal::Str("street"),
                                ]),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "layout",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                description: Some("Street only. Seeded frontage."),
                                enum_vals: Some(&[ConstVal::Str("rules")]),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "scale",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some(
                                    "Uniform size multiplier. rock: 1 is about one metre wide.",
                                ),
                                exclusive_minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "seed",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("integer"),
                                title: Some("Random seed, defaults to the asset index"),
                                minimum: Some(0.0),
                                maximum: Some(4294967295.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "style",
                            schema: SchemaSpec {
                                title: Some("Variation within the category"),
                                enum_vals: Some(&[
                                    ConstVal::Str("broadleaf"),
                                    ConstVal::Str("pine"),
                                    ConstVal::Str("shrub"),
                                    ConstVal::Str("meadow"),
                                    ConstVal::Str("wild"),
                                    ConstVal::Str("sedan"),
                                    ConstVal::Str("hatch"),
                                    ConstVal::Str("wagon"),
                                    ConstVal::Str("timber"),
                                    ConstVal::Str("stucco"),
                                    ConstVal::Str("modern"),
                                    ConstVal::Str("fractured"),
                                    ConstVal::Str("river"),
                                    ConstVal::Str("layered"),
                                    ConstVal::Str("choga"),
                                    ConstVal::Str("neowa"),
                                    ConstVal::Str("gulpi"),
                                    ConstVal::Str("granary"),
                                    ConstVal::Str("farm_shelter"),
                                    ConstVal::Str("jumak"),
                                    ConstVal::Str("ink_workshop"),
                                    ConstVal::Str("charcoal_kiln"),
                                    ConstVal::Str("watermill"),
                                    ConstVal::Str("water_pestle"),
                                    ConstVal::Str("jeongja"),
                                    ConstVal::Str("pond_pavilion"),
                                    ConstVal::Str("lookout"),
                                    ConstVal::Str("cloister"),
                                    ConstVal::Str("hermitage"),
                                    ConstVal::Str("sansingak"),
                                    ConstVal::Str("seonangdang"),
                                    ConstVal::Str("iljumun"),
                                    ConstVal::Str("temple"),
                                    ConstVal::Str("bell_tower"),
                                    ConstVal::Str("temple_ruins"),
                                    ConstVal::Str("footbridge"),
                                    ConstVal::Str("covered_bridge"),
                                    ConstVal::Str("stair_bridge"),
                                    ConstVal::Str("residential"),
                                ]),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "trunk_bend",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some(
                                    "Pine or broadleaf trunk bend strength. 0 upright, 1 strongest. Omit for automatic variation. The seed varies lean, straight runs and gradual or angular changes of direction as the trunk grows upward.",
                                ),
                                minimum: Some(0.0),
                                maximum: Some(1.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "variant",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                description: Some(
                                    "Compact single-storey Korean plan. Defaults to seed parity. All seeds use the procedural village generator.",
                                ),
                                enum_vals: Some(&[ConstVal::Str("a"), ConstVal::Str("b")]),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "yaw_deg",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                title: Some("Rotation around the vertical axis in degrees"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                    ],
                    additional_properties: AddlProps::Closed,
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(1),
                max_items: Some(128),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "kits",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                title: Some("Macro kits expanded into parts (sword_hilt, joseon_helm, ...)"),
                description: Some(
                    "JSON macro kits expanded into parts (all generated parts can be overridden in parts). Available kits: sword_hilt, joseon_helm, pedestal_two_tier, human_face.",
                ),
                additional_properties: AddlProps::Schema(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    description: Some(
                        "Free-form: one kit instance {kit, attach?, ...overrides}; make-model validates it.",
                    ),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "materials",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "Named material overrides. Keys map to {look?, color/srgb?, metallic?, roughness?, double_sided?}. Built-in looks: brass, gold, steel, iron, iron_dark, bronze, copper, lacquer, lacquer_red, lacquer_cloth, leather, leather_dark, cloth, navy_cloth, silk, skin, hair, wood, dark_wood, stone, jade, gem, bone, ivory. Parts can also set inline color/mat directly.",
                ),
                additional_properties: AddlProps::Schema(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    description: Some(
                        "Free-form: one material override {look?, color/srgb?, metallic?, roughness?, double_sided?}; make-model validates the keys.",
                    ),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "measure_contacts",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some("Part pairs whose contact gap is measured and reported."),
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
            name: "op",
            schema: SchemaSpec {
                const_val: Some(ConstVal::Str("make-model")),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "output",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                title: Some("Output GLB path; parts become scene nodes on one UV atlas"),
                description: Some(
                    "Output GLB path (multi-part scene nodes with automatic non-overlapping UV atlas tiles).",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "overwrite",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                title: Some("Replace existing outputs only on explicit request"),
                description: Some(
                    "Default false for GLB, preview, render, ref_diff and shot. Enable with overwrite:true or make-model eval --overwrite.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "parts",
            schema: SchemaSpec {
                title: Some("Declarative parts by name (optional with script_file or script)"),
                description: Some(
                    "Declarative JSON parts mode (optional when script_file or script is used): an object keyed by part name, or an array of parts named by name/id. extrude2d: {layer,depth,canvas_h?,resolution?:>=16,time_s?} turns a square UI alpha mask into a solid. tube: {path,r,avoid?:[[minXYZ,maxXYZ],...],clearance?} routes around obstacle boxes within the routing work budget inflated by radius and clearance.",
                ),
                one_of: &[
                    SchemaSpec {
                        ty: TypeSpec::One("object"),
                        additional_properties: AddlProps::Schema(&SchemaSpec {
                            ref_name: Some("modeler_part"),
                            ..SchemaSpec::EMPTY
                        }),
                        ..SchemaSpec::EMPTY
                    },
                    SchemaSpec {
                        ty: TypeSpec::One("array"),
                        items: Some(&SchemaSpec {
                            ref_name: Some("modeler_part"),
                            ..SchemaSpec::EMPTY
                        }),
                        ..SchemaSpec::EMPTY
                    },
                ],
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "photo_budget_mb",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some(
                    "Per-model decoded material map budget in MiB, including mipmaps. Auto reduces resolution before falling back.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "photo_materials",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                title: Some("PBR texture resolution mode"),
                description: Some(
                    "Embed shared, physically scaled PBR sets for explicit generator or mat(role=...) roles (e.g. mat(role='rock')). Auto respects photo_budget_mb. See result.photo_materials.",
                ),
                enum_vals: Some(&[
                    ConstVal::Str("auto"),
                    ConstVal::Str("off"),
                    ConstVal::Str("compact"),
                    ConstVal::Str("full"),
                ]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "pivot",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                title: Some("Anchor moved to the scene origin: <part>.<anchor> or <part>@<0..1>"),
                description: Some(
                    "Anchor reference (<part>.<anchor> or <part>@<0..1>) moved to the scene origin, e.g. \"handle.center\".",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "preview",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                title: Some("PNG path for a 2x2 shaded preview (front, iso, side, closeup)"),
                description: Some(
                    "Optional PNG path: renders a 2x2 shaded quad preview (FRONT, ISO 3D, SIDE, auto CLOSEUP). Existing files require overwrite:true.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "preview_size",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Even preview canvas size in pixels, minimum 384, default 768. Subject to working memory.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "ref_depth",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                title: Some("Front-view reference depth map for shape comparison"),
                description: Some(
                    "Script mode only. Front-view reference depth PNG/JPEG for shape measurements.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "ref_diff",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Script mode only. PNG for silhouette and normal error. Requires ref_depth or ref_normal.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "ref_normal",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                title: Some("Front-view reference normal map for surface and crease comparison"),
                description: Some(
                    "Script mode only. Front-view normal PNG/JPEG for surface and crease measurements.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "render",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("Alias for preview PNG path."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "script",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("Inline procedural modeling script string."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "script_file",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                title: Some("Path to a .mm procedural modeling script"),
                description: Some(
                    "Path to a .mm procedural modeling script (recommended fast workflow: variables, functions, loops, loft/revolve/sweep/capsule/tube, CSG cut/intersect/add, project_rows, sRGB mat, mat(role='rock'|'bark'|...)). bark_uv(mesh) strictly validates an open circular tube (e.g. tube(cap=False)) and errors otherwise; bark_uv(mesh, seed) also adds asymmetric fluting and branch collars after UV.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "shot",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Optional hero PBR verification render PNG path generated in the same call.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "shot_camera",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                title: Some("Hero-shot camera object passed to shot as its camera"),
                description: Some(
                    "Free-form: the hero shot's camera object (pos, target, fov_deg, ...), passed to shot as its camera; shot validates it.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "shot_height",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Height of the one-shot render in pixels (default 1024)."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "shot_preset",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("Look preset for one-shot render (default studio_pbr)."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "shot_width",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Width of the one-shot render in pixels (default 896)."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "skeleton",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                title: Some("Humanoid skeleton preset and pose; emits rig landmarks and anchors"),
                description: Some(
                    "Free-form: optional humanoid skeleton: {preset:'humanoid', pose:'a_pose'|'t_pose'|'stand', ground_y?, adjust?:{chest:{width},pelvis:{width}}, joints?:{<bone>:[x,y,z]}} — emits rig.landmarks and anatomical anchors including head.eye.L/R, head.brow.L/R, head.nose, head.mouth, head.chin, head.ear.L/R, hand.L/R.grip.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "surface_maps",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "Per script part, embed PNG/JPEG PBR maps. Planar world coordinates, tile_m in metres. glTF factors multiply textures; roughness G and metal B.",
                ),
                additional_properties: AddlProps::Schema(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    required: &["tile_m", "plane"],
                    properties: &[
                        FieldSpec {
                            name: "base_color",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "metallic_roughness",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "normal",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "plane",
                            schema: SchemaSpec {
                                enum_vals: Some(&[
                                    ConstVal::Str("xy"),
                                    ConstVal::Str("xz"),
                                    ConstVal::Str("yz"),
                                ]),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "tile_m",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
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
            name: "units",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some("Character scale and proportions."),
                properties: &[
                    FieldSpec {
                        name: "H",
                        schema: SchemaSpec {
                            ty: TypeSpec::Many(&["number", "string"]),
                            description: Some(
                                "Character height: metres, or a length string such as \"1.78m\".",
                            ),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "hd",
                        schema: SchemaSpec {
                            ty: TypeSpec::Many(&["number", "string"]),
                            description: Some(
                                "Head unit length: metres, or a length string such as \"23.7cm\".",
                            ),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "heads",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some("Number of heads in character height."),
                            exclusive_minimum: Some(1.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "proportion",
                        schema: SchemaSpec {
                            description: Some("Proportion preset; default real_7_5."),
                            enum_vals: Some(&[
                                ConstVal::Str("real_7_5"),
                                ConstVal::Str("hero_8"),
                                ConstVal::Str("stylized_6"),
                                ConstVal::Str("chibi_3"),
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
            name: "wear",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some("Alias for edge_wear strength (0..1)."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "wear_size",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some(
                    "Edge wear bake texture side, px (minimum 128 subject to bake memory checks, default 512)",
                ),
                description: Some(
                    "Texture resolution in pixels for one-shot edge_wear bake (minimum 128 subject to bake memory checks, default 512).",
                ),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const OP_MESH_POLISH_REF_GROUP: RefGroup = RefGroup::A;
pub const OP_MESH_POLISH_REF_DESC: &str = "**Pure-Rust high-poly edge polishing & micro-grooves**: planar-preserving `edge_bevel`, narrow-band BVH/morphological `sdf_fillet`, wildcard `part_rules` differential bevel hierarchy (`preserve_sharp`), procedural `grooves` (`plane_ring`/`collar_groove`/`line_groove`), area/angle-weighted normals";
pub const OP_MESH_POLISH_REF_KEYS: &str = "`mode` (`auto`/`edge_bevel`/`sdf_fillet`), `angle_deg`, `bevel_radius`, `segments` (`1..`, default `2`), `sdf_resolution`, `taubin_iters`, `part_rules`, `grooves`, `compact` (`--compact`)";
pub const OP_MESH_POLISH_AGENTS_GOAL: &str = "형상";
pub const OP_MESH_POLISH_SCHEMA: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some("Polish mesh edges and add optional surface grooves."),
    required: &["op", "model", "output"],
    properties: &[
        FieldSpec {
            name: "angle_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Dihedral angle at which edges get beveled"),
                description: Some(
                    "Dihedral angle (deg) at or above which an edge is beveled; also the razor angle of the before/after measurement.",
                ),
                default: Some(ConstVal::Num(45.0)),
                minimum: Some(0.0),
                maximum: Some(180.0),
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
            name: "bevel_radius",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Bevel radius, model-space metres"),
                description: Some(
                    "Bevel radius in metres in model (glTF scene) space, > 0; default 0.8% of each mesh's scaled bounds diagonal. edge_bevel caps each edge at bevel_span_fraction x its shortest adjacent edge.",
                ),
                exclusive_minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "bevel_span_fraction",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("edge_bevel cap vs shortest adjacent edge"),
                description: Some(
                    "edge_bevel: each sharp edge's offset is min(bevel radius, this x the shortest mesh edge at either endpoint).",
                ),
                default: Some(ConstVal::Num(0.36)),
                exclusive_minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "compact",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "Short response: summary, mode, applied bevel radius and output only.",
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
            name: "grooves",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some("Grooves engraved into the surface after beveling."),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    required: &["kind", "width", "depth"],
                    properties: &[
                        FieldSpec {
                            name: "axis",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                description: Some(
                                    "Model (glTF scene) space; converted to each node's mesh-local frame.",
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
                            name: "center",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                description: Some(
                                    "collar_groove: point on the axis; the ring lies in the plane through it.",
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
                            name: "depth",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some("Groove depth at its centre line, model metres."),
                                exclusive_minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "end",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                description: Some(
                                    "line_groove: end point of the groove segment, model metres.",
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
                                    "plane_ring: plane cut; collar_groove: ring around axis; line_groove: segment.",
                                ),
                                enum_vals: Some(&[
                                    ConstVal::Str("plane_ring"),
                                    ConstVal::Str("collar_groove"),
                                    ConstVal::Str("line_groove"),
                                ]),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "normal",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                description: Some(
                                    "Model (glTF scene) space; converted to each node's mesh-local frame.",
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
                            name: "part",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                description: Some(
                                    "Name pattern limiting the groove to matching parts; omitted = all parts.",
                                ),
                                min_length: Some(1),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "point",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                description: Some(
                                    "plane_ring: a point on the cutting plane, model metres.",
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
                            name: "profile",
                            schema: SchemaSpec {
                                description: Some(
                                    "Cross-section: v taper, u round, square flat-bottomed, bevel chamfered walls.",
                                ),
                                default: Some(ConstVal::Str("v")),
                                enum_vals: Some(&[
                                    ConstVal::Str("v"),
                                    ConstVal::Str("u"),
                                    ConstVal::Str("square"),
                                    ConstVal::Str("bevel"),
                                ]),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "radius",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                title: Some("collar_groove ring radius from the axis, m"),
                                description: Some(
                                    "collar_groove: distance in metres (model space) from the axis the groove cuts at; omitted: every radius.",
                                ),
                                minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "radius_tol",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                title: Some("Accepted radial band around radius, m"),
                                description: Some(
                                    "collar_groove: accepted radial distance from radius in metres (model space), default 2.5 x width (at least width).",
                                ),
                                exclusive_minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "start",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                description: Some(
                                    "line_groove: start point of the groove segment, model metres.",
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
                            name: "width",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some(
                                    "Groove width, model metres; surface within width/2 of the line is cut.",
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
            name: "lock_borders",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "Simplify: open-edge vertices never collapse, keeping mesh outlines. Only with simplify_target_ratio or simplify_max_tris.",
                ),
                default: Some(ConstVal::Bool(true)),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "max_geometric_error",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Conservative upper bound on original vertex displacement in mesh local units. Omitted means unlimited; target may not be reached.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "mode",
            schema: SchemaSpec {
                description: Some(
                    "auto: edge_bevel for a watertight single-shell part, else sdf_fillet. edge_bevel falls back to sdf_fillet (listed in adjusted) when the part has an open boundary, a non-manifold edge or a pinched vertex, or when a watertight part's bevel is not watertight.",
                ),
                default: Some(ConstVal::Str("auto")),
                enum_vals: Some(&[
                    ConstVal::Str("auto"),
                    ConstVal::Str("edge_bevel"),
                    ConstVal::Str("sdf_fillet"),
                ]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "model",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Input glTF/GLB whose meshes get beveled, grooved or simplified.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "op",
            schema: SchemaSpec {
                const_val: Some(ConstVal::Str("mesh-polish")),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "optimize_vertex_cache",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some("Simplify: reorder triangles for a 32-slot GPU vertex cache."),
                default: Some(ConstVal::Bool(true)),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "output",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("GLB path the polished or simplified model is written to."),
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
            name: "part_rules",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Per-part overrides matched by name; the last matching rule wins.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    required: &["match"],
                    properties: &[
                        FieldSpec {
                            name: "angle_deg",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                description: Some(
                                    "Bevel dihedral angle, deg, for matched parts; overrides angle_deg.",
                                ),
                                minimum: Some(0.0),
                                maximum: Some(180.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "bevel_radius",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                title: Some("Bevel radius (model m) for matched parts"),
                                description: Some(
                                    "Bevel radius in metres (model space) for meshes this rule matches; overrides bevel_radius.",
                                ),
                                exclusive_minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "match",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                title: Some("Name pattern (glob or substring) picking parts"),
                                description: Some(
                                    "Case-insensitive pattern tested against each primitive's node name, mesh name and glTF material name: a whole-name glob (* and ?) or a substring. Only the last matching rule applies.",
                                ),
                                min_length: Some(1),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "mode",
                            schema: SchemaSpec {
                                description: Some(
                                    "edge_bevel = bevel edges in place; sdf_fillet = rounded voxel remesh. auto: edge_bevel on watertight single-shell parts, else sdf_fillet.",
                                ),
                                enum_vals: Some(&[
                                    ConstVal::Str("auto"),
                                    ConstVal::Str("edge_bevel"),
                                    ConstVal::Str("sdf_fillet"),
                                ]),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "preserve_sharp",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("boolean"),
                                description: Some(
                                    "Skip beveling matched parts: creases kept, only grooves are cut.",
                                ),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "segments",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("integer"),
                                description: Some(
                                    "edge_bevel face rows for matched parts; overrides segments.",
                                ),
                                minimum: Some(1.0),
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
            name: "preserve_uv_seams",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "Simplify: vertices on UV seams never collapse, so textures do not tear.",
                ),
                default: Some(ConstVal::Bool(true)),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "sdf_resolution",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some(
                    "sdf_fillet voxels along a part's longest axis. The full padded grid (32 bytes per voxel) must fit the working-memory budget (--mem-mb).",
                ),
                default: Some(ConstVal::Num(56.0)),
                minimum: Some(1.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "segments",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some("Face rows across each edge_bevel; more = rounder bevel."),
                default: Some(ConstVal::Num(2.0)),
                minimum: Some(1.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "simplify_max_tris",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some(
                    "Total target triangles; takes precedence over simplify_target_ratio.",
                ),
                minimum: Some(1.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "simplify_target_ratio",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Target fraction of input triangles; simplify_max_tris takes precedence. Split-normal vertices and preserved UV seam vertices are fixed, so flat-shaded meshes may simplify very little.",
                ),
                exclusive_minimum: Some(0.0),
                maximum: Some(1.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "taubin_iters",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some(
                    "Taubin smoothing passes on sdf_fillet output; 0 = raw voxel surface.",
                ),
                default: Some(ConstVal::Num(4.0)),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const OP_RETOPO_REF_GROUP: RefGroup = RefGroup::A;
pub const OP_RETOPO_REF_DESC: &str = "Game-ready retopology (`skin_aware` QEM with **joint loop alignment**, **crease preservation**, and **Delaunay Edge-Flip + volume-preserving Taubin sliver purification**, optional external `instant_meshes`)";
pub const OP_RETOPO_REF_KEYS: &str = "`mode`, `target_faces`, `ratio`, `joint_protect`, `align_joint_loops`, `crease_angle_deg`, `purify_slivers`, `edge_flip_iters`, `smooth_iters`, `unwrap_uv`, `preserve_skin`";
pub const OP_RETOPO_AGENTS_GOAL: &str = "형상";
pub const OP_RETOPO_SCHEMA: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some("Retopologize a mesh for use as a lower-complexity model."),
    required: &["op", "model", "output"],
    properties: &[
        FieldSpec {
            name: "align_joint_loops",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Cost weight keeping edge loops around bones"),
                description: Some(
                    "mode skin_aware, skinned input: edge collapse-cost multiplier 1 + value x (1 - |cos(edge, bone axis)|)^2, half that term on single-influence vertices; 0 (default) off.",
                ),
                minimum: Some(0.0),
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
            name: "crease_angle_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Face-normal angle (deg) above which an edge is a crease. Given: creases resist collapse (x8) and keep split normals; skin_aware only.",
                ),
                minimum: Some(0.0),
                maximum: Some(180.0),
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
            name: "edge_flip_iters",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                title: Some("Max edge-flip passes after the collapse"),
                description: Some(
                    "mode skin_aware with purify_slivers: at most this many edge-flip passes after the collapse; default 4.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "joint_protect",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Collapse-cost multiplier on UV seams and multi-bone-weighted vertices. Higher keeps joint detail; skin_aware only.",
                ),
                minimum: Some(1.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "mode",
            schema: SchemaSpec {
                description: Some(
                    "skin_aware is built in; instant_meshes runs Instant Meshes (tool_path). there is no voxel mode and no built-in watertight remesh: use skin_aware on the existing mesh, or rebuild the shape with make-model",
                ),
                enum_vals: Some(&[ConstVal::Str("skin_aware"), ConstVal::Str("instant_meshes")]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "model",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("Input glTF/GLB model to retopologize."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "op",
            schema: SchemaSpec {
                const_val: Some(ConstVal::Str("retopo")),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "output",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("Path of the written retopologized GLB."),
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
            name: "post_smooth_flip_iters",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                title: Some("Max edge-flip passes after smoothing"),
                description: Some(
                    "mode skin_aware with purify_slivers and smooth_iters > 0: at most this many edge-flip passes after smoothing; default min(edge_flip_iters, 2).",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "preserve_skin",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some("false drops skin weights and node skins from the output."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "purify_slivers",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "false skips edge flips that remove sliver triangles after collapse. skin_aware only.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "ratio",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Target faces as a fraction of input faces"),
                description: Some(
                    "Target faces as a fraction of the input faces, any value > 0 (target_faces wins when given); default 0.5. The target is split over primitives by their share of the input faces, at least 1 face each.",
                ),
                exclusive_minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "smooth_iters",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                title: Some("skin_aware: Taubin smoothing passes after the collapse; default 1"),
                description: Some(
                    "mode skin_aware: Taubin smoothing iterations after the collapse; instant_meshes does not smooth (a value given there is listed in adjusted). Default 1.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "target_faces",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some(
                    "Triangle count to reach over the whole model; wins over ratio. Split over primitives by face share.",
                ),
                minimum: Some(1.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "tool_args",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                title: Some("Instant Meshes argv placed before -f/-o"),
                description: Some(
                    "mode instant_meshes: arguments for Instant Meshes, one argv entry each (no shell), placed before the engine's -f <target faces> -o <output> <input>; default [\"-r\", \"6\", \"-p\", \"3\"] (orientation symmetry 6, position symmetry 3).",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("string"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "tool_path",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Instant Meshes executable. Resolution order: tool_path, FORMFRAME_INSTANT_MESHES, tools/instant_meshes/ under the FormFrame install root.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "unwrap_uv",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some("Generates new UVs for the retopologized mesh. Default off."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "voxel_size",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Legacy voxel edge length in meters. Omit it in new jobs. Neither mode uses it. A supplied value is reported in adjusted as not_used_by_mode.",
                ),
                minimum: Some(0.0),
                deprecated: true,
                ..SchemaSpec::EMPTY
            },
        },
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const OP_BAKE_MAPS_REF_GROUP: RefGroup = RefGroup::A;
pub const OP_BAKE_MAPS_REF_DESC: &str = "High-poly → low-poly multithreaded UV texture baking embedded into GLB (`base_color`, `normal`, `ao`, **`curvature`**, **`cavity`** + deterministic **`edge_wear`** `metallic_roughness`/albedo synthesis)";
pub const OP_BAKE_MAPS_REF_KEYS: &str = "`high`, `low`, `maps`, `size`, `cage_distance`, `ao_samples`, `pad_px`, `edge_wear` (`strength`, `roughness_delta`, `metallic_delta`, `highlight_tint`, `cavity_occlusion`), `export_pngs`";
pub const OP_BAKE_MAPS_AGENTS_GOAL: &str = "형상";
pub const OP_BAKE_MAPS_SCHEMA: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some("Bake high-poly surface maps onto a low-poly model's UVs."),
    required: &["op", "high", "low", "output"],
    properties: &[
        FieldSpec {
            name: "ao_samples",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some("Hemisphere rays per texel of the ao map; default 12."),
                minimum: Some(1.0),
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
            name: "cage_distance",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                title: Some("Max ray distance along low normal, model units"),
                description: Some(
                    "Maximum ray distance along +/- the interpolated low-poly normal, in low-poly model units; default 5% of the low-poly bounds diagonal (a miss falls back to the nearest surface).",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "composite",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                title: Some("Cavity map and edge_wear blend constants"),
                description: Some(
                    "Constants of the cavity map and of the edge_wear compositing (formulas under edge_wear); every key optional, defaults as listed.",
                ),
                properties: &[
                    FieldSpec {
                        name: "cavity_concave",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            title: Some("Concavity darkening weight in the cavity map"),
                            description: Some(
                                "Cavity map: clamp(short-range AO x (1 - cavity_concave x concavity), 0, 1), concavity from the signed curvature; default 0.65.",
                            ),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "convex_span",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Curvature map span from convex_start to full wear; default 0.48.",
                            ),
                            exclusive_minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "convex_start",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Curvature map value (0..1, 0.5 flat) where wear starts; default 0.52.",
                            ),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "crevice_roughness",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Roughness added per unit cavity_occlusion x crevice; default 0.15.",
                            ),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "highlight_mix",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            title: Some("How strongly wear mixes in highlight_tint"),
                            description: Some(
                                "Share of the wear mask that mixes highlight_tint into the base color; default 0.55.",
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
            name: "edge_wear",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                title: Some("Worn-edge colour, roughness, metal from curvature"),
                description: Some(
                    "Per covered texel, from the curvature map value c (0..1, 0.5 flat) and the cavity map value v (0..1): convex = clamp((c - composite.convex_start) / composite.convex_span, 0, 1), crevice = 1 - v, wear = convex x strength. Linear base color b: d = b x (1 - cavity_occlusion x crevice), out = d + (highlight_tint - d) x wear x composite.highlight_mix. Roughness = base + roughness_delta x wear + composite.crevice_roughness x cavity_occlusion x crevice, metallic = base + metallic_delta x wear. Stored texel values are clamped to the texture range: color and metallic 0..1, roughness 0.04..1.",
                ),
                properties: &[
                    FieldSpec {
                        name: "cavity_occlusion",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Crevice darkening of the base color and crevice roughness scale; default 0.45.",
                            ),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "highlight_tint",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("array"),
                            title: Some("Linear albedo worn edges move toward"),
                            description: Some(
                                "Linear albedo the worn base color moves toward, 0..1 scale (not 0..255); default [0.92, 0.94, 0.98].",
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
                        name: "metallic_delta",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some("Metallic added at full wear; default 0.15."),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "roughness_delta",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some("Roughness added at full wear; default -0.18."),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "strength",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some("Wear mask scale; default 0.65."),
                            ..SchemaSpec::EMPTY
                        },
                    },
                ],
                additional_properties: AddlProps::Closed,
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "export_pngs",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some("Also write each map as <output stem>_<map>.png next to output."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "high",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("High-poly GLB whose detail is projected onto low's UVs."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "low",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("Low-poly GLB with UVs; receives the baked textures."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "maps",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Textures baked from high onto low; default base_color, normal and ao. curvature and cavity go into material extras.",
                ),
                items: Some(&SchemaSpec {
                    enum_vals: Some(&[
                        ConstVal::Str("base_color"),
                        ConstVal::Str("normal"),
                        ConstVal::Str("ao"),
                        ConstVal::Str("curvature"),
                        ConstVal::Str("cavity"),
                    ]),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(1),
                unique_items: true,
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "op",
            schema: SchemaSpec {
                const_val: Some(ConstVal::Str("bake-maps")),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "output",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "GLB path: low mesh with the baked textures bound to its materials.",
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
            name: "pad_px",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                title: Some("Texel dilation passes past UV islands"),
                description: Some(
                    "Dilation passes past the UV islands; each pass fills every empty texel that has a covered or earlier-filled neighbour, copying the first of left, right, up, down; default 4.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "size",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some(
                    "Baked texture side in px, default 512. Refused before any work when the rasters, size^2 x (1 + 3 x computed maps) bytes, exceed the working-memory budget (--mem-mb); the error prints both. Computed maps: the requested ones, plus base_color, metallic_roughness, curvature and cavity with edge_wear.",
                ),
                minimum: Some(1.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "weathering",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                title: Some("Procedural wear, dirt, deposits and wetness"),
                description: Some(
                    "Bake wear, dirt, deposits and wetness into base_color and metallic_roughness without extra rays. Omit to disable, use {} for defaults. All zeros disable. Explicit edge_wear at the job root takes precedence over weathering.edge_wear and cavity_dirt.",
                ),
                properties: &[
                    FieldSpec {
                        name: "cavity_dirt",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some("Dirt on concave edges within one mesh."),
                            default: Some(ConstVal::Num(0.4)),
                            minimum: Some(0.0),
                            maximum: Some(1.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "edge_wear",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some("Wear on convex edges."),
                            default: Some(ConstVal::Num(0.35)),
                            minimum: Some(0.0),
                            maximum: Some(1.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "layout",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("string"),
                            description: Some("Spatial deposits and moisture."),
                            enum_vals: Some(&[ConstVal::Str("rules")]),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "seed",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("integer"),
                            description: Some("Rules layout only."),
                            default: Some(ConstVal::Num(42.0)),
                            minimum: Some(0.0),
                            maximum: Some(2147483647.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "top_accumulation",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some("Deposits on upward-facing surfaces."),
                            default: Some(ConstVal::Num(0.25)),
                            minimum: Some(0.0),
                            maximum: Some(1.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "wetness",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some("Darkening and reduced roughness from moisture."),
                            default: Some(ConstVal::Num(0.15)),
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
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const OP_ASSEMBLE_REF_GROUP: RefGroup = RefGroup::A;
pub const OP_ASSEMBLE_REF_DESC: &str =
    "Rigid bone-socket weapon/prop attachment, skinned apparel `weight_transfer`, mesh hiding";
pub const OP_ASSEMBLE_REF_KEYS: &str = "`attach` (`model`, `parent_bone`, `offset`, `rot_deg`, `scale`, `mode`, `source_mesh`), `hide_meshes`";
pub const OP_ASSEMBLE_AGENTS_GOAL: &str = "형상";
pub const OP_ASSEMBLE_SCHEMA: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some("Attach props or apparel to a character and export the assembled model."),
    required: &["op", "output", "model"],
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
            name: "attach",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Parts to add, each a prop model placed under a base bone or the root.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    required: &["model"],
                    properties: &[
                        FieldSpec {
                            name: "max_distance",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("number"),
                                title: Some("Fail if a prop vertex is farther from donors"),
                                description: Some(
                                    "mode weight_transfer: largest allowed distance from a placed prop vertex to its nearest donor vertex, in base model world units (rest pose); a farther vertex fails the request with that distance. Default unlimited.",
                                ),
                                minimum: Some(0.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "mode",
                            schema: SchemaSpec {
                                description: Some(
                                    "rigid follows parent_bone; weight_transfer takes nearest base skin weights. Omitted = rigid.",
                                ),
                                enum_vals: Some(&[
                                    ConstVal::Str("rigid"),
                                    ConstVal::Str("weight_transfer"),
                                ]),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "model",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                description: Some(
                                    "Prop GLB merged in as this part, with its nodes and clips.",
                                ),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "name",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                description: Some(
                                    "Part group node name, also prefixing its node and clip names. Omitted = \"part\".",
                                ),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "neighbors",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("integer"),
                                description: Some(
                                    "mode weight_transfer: donor vertices per prop vertex. 1 (default): the nearest donor vertex's weights. Above 1: that many nearest donors within max_distance, each one's weights scaled by 1 / its distance (a donor at distance 0 is used alone). Either way the 4 largest joint weights are kept and renormalized.",
                                ),
                                minimum: Some(1.0),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "offset",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                title: Some("Part translation in parent_bone frame"),
                                description: Some(
                                    "Local translation [x,y,z] of the attached part in parent_bone's frame (scene root without parent_bone), in that frame's units (its world scale applies). The part's local transform is translation x rotation x scale: scale first, then rot_deg, then offset.",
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
                            name: "parent_bone",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                description: Some(
                                    "Base node the part is parented to; omitted = scene root.",
                                ),
                                ..SchemaSpec::EMPTY
                            },
                        },
                        FieldSpec {
                            name: "rot_deg",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                title: Some("Part rotation (deg) in parent_bone frame"),
                                description: Some(
                                    "Euler degrees [x,y,z], R = Rz*Ry*Rx: rotate about X first, then Y, then Z, about fixed axes (same as intrinsic Z, Y', X''); every rot_deg field uses this order. Local rotation in parent_bone's frame (scene root without parent_bone).",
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
                            name: "scale",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("array"),
                                title: Some("Part per-axis scale, applied first"),
                                description: Some(
                                    "Local per-axis scale factors [x,y,z] of the attached part (1 = unchanged), applied before rot_deg and offset.",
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
                            name: "source_mesh",
                            schema: SchemaSpec {
                                ty: TypeSpec::One("string"),
                                description: Some(
                                    "weight_transfer: base mesh node that donates skin weights. Omitted = every weighted mesh; needed when those use different skins.",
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
            name: "hide_meshes",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some("Base node names whose mesh is removed from the output."),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("string"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "model",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("Base GLB that parts attach to and hide_meshes edits."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "op",
            schema: SchemaSpec {
                const_val: Some(ConstVal::Str("assemble")),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "output",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("Path the assembled GLB (base plus parts) is written to."),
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
    ],
    additional_properties: AddlProps::Closed,
    ..SchemaSpec::EMPTY
};

pub const OP_MESH_QA_REF_GROUP: RefGroup = RefGroup::D;
pub const OP_MESH_QA_REF_DESC: &str = "**Renderless modeling & bevel-finish QA (`stage: 1..4`)**: topology/floating islands, un-beveled `razor_edge_ratio` + local AABB spans, boolean `shading_pinch_count`, slivers, cross-section `curvature_spikes`, `detail_hierarchy` shares, UV overlap/density CV (verdict keys and patches only with `stage`, a limit in `thresholds`, or `output_mode: \"gate\"`)";
pub const OP_MESH_QA_REF_KEYS: &str = "`model`, `stage` (`1..=4`), `style` (`hard_surface`/`organic`/`stylized`), `razor_angle_deg`, `compact` (`--compact`)";
pub const OP_MESH_QA_AGENTS_GOAL: &str = "형상";
pub const OP_MESH_QA_SCHEMA: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "Measure mesh topology (holes, non-manifold, degenerate or sliver faces, islands), surface finish, and UV quality.",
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
            name: "compact",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some("Only summary metrics, verdict and top 3 patches."),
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
            name: "max_components",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                title: Some("Rows listed in the component tables"),
                description: Some(
                    "Rows listed in topology.components (largest area first) and topology.floating_islands.rows. Default 16; topology.disconnected_parts and floating_islands.count are the totals.",
                ),
                minimum: Some(1.0),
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
            name: "model",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("glTF model file to check."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "op",
            schema: SchemaSpec {
                const_val: Some(ConstVal::Str("mesh-qa")),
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
                    "gate: PASS/FAIL/WARN issue list; advisory: metrics. Gate without stage judges a fixed check set and reports WARN on failure.",
                ),
                enum_vals: Some(&[ConstVal::Str("advisory"), ConstVal::Str("gate")]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "razor_angle_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Edge dihedral (deg) at or above which an edge is razor. Default 45 for organic, else 35.",
                ),
                minimum: Some(0.0),
                maximum: Some(180.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "stage",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                title: Some("Stage 1 topology; 2 +sliver/spike; 3 +razor/pinch; 4 +watertight/UV"),
                description: Some(
                    "Asks for a verdict against the stage table: 1 NON_MANIFOLD, DEGENERATE_FACES, FLOATING_ISLANDS; 2 adds SLIVER_FACES, CURVATURE_SPIKE; 3 adds RAZOR_EDGES, SHADING_PINCH; 4 adds NOT_WATERTIGHT, UV_OVERLAP, TEXEL_DENSITY_CV. Without stage, without a limit in thresholds and without output_mode gate the result has measurements only (no passed, gate or suggested_patches). Gate output without stage judges NON_MANIFOLD, DEGENERATE_FACES, FLOATING_ISLANDS, SLIVER_FACES, RAZOR_EDGES, SHADING_PINCH and reports WARN on failure.",
                ),
                minimum: Some(1.0),
                maximum: Some(4.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "style",
            schema: SchemaSpec {
                description: Some(
                    "Mesh kind that sets razor/pinch/spike defaults. Default hard_surface; also sets razor_angle_deg default.",
                ),
                enum_vals: Some(&[
                    ConstVal::Str("hard_surface"),
                    ConstVal::Str("organic"),
                    ConstVal::Str("stylized"),
                ]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "thresholds",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "Classification settings and verdict limits. Classification keys (rest_dihedral_deg, secondary_dihedral_deg, secondary_face_size_diag, bevel_max_deg, bevel_strip_width_diag, pinch_cell_diag) change the measured numbers; defaults as listed. Limit keys ask for a verdict: a named limit judges its check with or without stage; with stage, the unnamed limits of the checks that stage includes use their defaults. rest_pct_min and rest_pct_max have no default and judge only when given.",
                ),
                properties: &[
                    FieldSpec {
                        name: "bevel_max_deg",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            title: Some("Max fold angle a bevel exempts from razor, deg"),
                            description: Some(
                                "Razor exemption: an edge at or above razor_angle_deg and below this, on a narrow bevel-strip face whose other edge (or the edge across its coplanar diagonal) is a same-sign fold of 10 deg up to this, counts as a bevel fold, not razor. Default 55.",
                            ),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "bevel_strip_width_diag",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            title: Some("Max bevel-strip width / bbox diag to exempt"),
                            description: Some(
                                "Razor exemption: a bevel-strip face's altitude over the edge is below this fraction of the model bounding-box diagonal and below 0.45 of the edge length. Default 0.14.",
                            ),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "curvature_spike_count",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "CURVATURE_SPIKE fails when surface_flow.curvature_spike_count is above this. Stage 2+ default 1 (organic) or 2.",
                            ),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "floating_area_ratio",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "FLOATING_ISLANDS area bound, fraction of the total surface area. Default 0.015.",
                            ),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "floating_diag_ratio",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            title: Some("Island / largest AABB diag ratio for floating"),
                            description: Some(
                                "FLOATING_ISLANDS: a component other than the largest-area one is floating when its AABB diagonal is below this fraction of the largest component's AABB diagonal, its area is below floating_area_ratio of the total area and its AABB gap to the largest component is above floating_gap_diag. Default 0.08. Naming any floating_* key judges the check.",
                            ),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "floating_gap_diag",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "FLOATING_ISLANDS AABB-gap bound, fraction of the model bounding-box diagonal. Default 0.005.",
                            ),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "pinch_cell_diag",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            title: Some("Grid cell / bbox diag grouping pinch regions"),
                            description: Some(
                                "Grid cell edge, fraction of the model bounding-box diagonal, that groups pinched vertices into surface_flow.worst_pinch_regions. Default 0.08.",
                            ),
                            exclusive_minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "razor_edge_ratio",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "RAZOR_EDGES fails when edge_finish.razor_edge_ratio is above this. Stage 3+ default 0.05 (hard_surface), 0.12 (stylized), 0.15 (organic).",
                            ),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "rest_dihedral_deg",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            title: Some("Dihedral below which a face is rest, deg"),
                            description: Some(
                                "A face whose largest edge dihedral is below this is rest surface (detail_hierarchy.rest_pct). Default 8.",
                            ),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "rest_pct_max",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "TOO_FLAT fails when detail_hierarchy.rest_pct (%) is above this. No default.",
                            ),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "rest_pct_min",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "NOISY_OVERDETAIL fails when detail_hierarchy.rest_pct (%) is below this. No default.",
                            ),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "secondary_dihedral_deg",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "A non-rest face whose largest edge dihedral is below this is secondary. Default 28.",
                            ),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "secondary_face_size_diag",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            title: Some("Face size / bbox diag: secondary vs micro"),
                            description: Some(
                                "A non-rest face whose sqrt(area) is at least this fraction of the model bounding-box diagonal is secondary; the remaining faces are micro. Default 0.04.",
                            ),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "shading_pinch_count",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "SHADING_PINCH fails when surface_flow.shading_pinch_count is above this. Stage 3+ default 2 (stylized) or 0.",
                            ),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "sliver_face_ratio",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "SLIVER_FACES fails when surface_flow.sliver_face_ratio is above this. Stage 2+ default 0.03.",
                            ),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "texel_density_cv",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "TEXEL_DENSITY_CV fails when uv_qa.texel_density_cv is above this. Stage 4 default 0.35. Listed in not_applicable when the model has no UVs.",
                            ),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "uv_overlap_ratio",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "UV_OVERLAP fails when uv_qa.uv_overlap_ratio is above this. Stage 4 default 0.02. Listed in not_applicable when the model has no UVs.",
                            ),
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

pub const OP_SHAPE_DIFF_REF_GROUP: RefGroup = RefGroup::D;
pub const OP_SHAPE_DIFF_REF_DESC: &str = "**Reference image reverse-projection shape & curve diff**: strictly isotropic `auto_align`, `silhouette_iou`, `contour_chamfer_px`, `aspect_ratio_err_pct`, `internal_edge_match`, per-slice `slice_errors` (`width_err_pct`, scale/offset hints) & 4-color `output_overlay` PNG";
pub const OP_SHAPE_DIFF_REF_KEYS: &str = "`model`, `reference` (path or `[{view, image, camera}]`), `auto_align`, `bg_mode`, `axis`, `slices`, `output_overlay`, `compact` (`--compact`)";
pub const OP_SHAPE_DIFF_AGENTS_GOAL: &str = "형상";
pub const OP_SHAPE_DIFF_SCHEMA: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some("Compare a model's projected shape with reference images."),
    required: &["op", "model", "reference"],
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
            name: "auto_align",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "Scale and centre the model silhouette onto the reference bbox. Default true; false compares raw pixels.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "axis",
            schema: SchemaSpec {
                description: Some("Model axis the width slices run along. Default y."),
                enum_vals: Some(&[ConstVal::Str("x"), ConstVal::Str("y"), ConstVal::Str("z")]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "bg_color",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some("Background, sRGB 0..255 (display value; not 0..1)."),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("number"),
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
                description: Some(
                    "Reference mask source: alpha, border colour, chroma (drops shadows), bilinear. auto = alpha when the image has transparency, else border.",
                ),
                enum_vals: Some(&[
                    ConstVal::Str("auto"),
                    ConstVal::Str("alpha"),
                    ConstVal::Str("border"),
                    ConstVal::Str("chroma"),
                    ConstVal::Str("bilinear"),
                ]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "bg_threshold",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "RGB distance from background that marks a reference pixel as subject. Default 24.",
                ),
                exclusive_minimum: Some(0.0),
                maximum: Some(255.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "camera",
            schema: SchemaSpec {
                description: Some(
                    "Camera matching the reference shot. Omitted: ortho view picked by view name.",
                ),
                ref_name: Some("camera_rig"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "compact",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some("Short response: summary, metrics, verdict and top 3 patches."),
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
            name: "max_issues",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some("Most issue rows the reply lists."),
                minimum: Some(1.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "model",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some("GLB whose rest-pose silhouette is compared to the reference."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "op",
            schema: SchemaSpec {
                const_val: Some(ConstVal::Str("shape-diff")),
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
                    "gate: PASS/FAIL verdict, unset thresholds use built-in limits. advisory: verdict only from given thresholds.",
                ),
                enum_vals: Some(&[ConstVal::Str("advisory"), ConstVal::Str("gate")]),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "output_overlay",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "PNG of the per-view diff: red extra model, blue missing, green matched edge.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "reference",
            schema: SchemaSpec {
                description: Some(
                    "Reference image path, or a list of per-view {view, image, camera}.",
                ),
                one_of: &[
                    SchemaSpec {
                        ty: TypeSpec::One("string"),
                        ..SchemaSpec::EMPTY
                    },
                    SchemaSpec {
                        ty: TypeSpec::One("array"),
                        items: Some(&SchemaSpec {
                            ty: TypeSpec::One("object"),
                            required: &["view", "image"],
                            properties: &[
                                FieldSpec {
                                    name: "camera",
                                    schema: SchemaSpec {
                                        description: Some(
                                            "Camera for this view; overrides the top-level camera.",
                                        ),
                                        ref_name: Some("camera_rig"),
                                        ..SchemaSpec::EMPTY
                                    },
                                },
                                FieldSpec {
                                    name: "image",
                                    schema: SchemaSpec {
                                        ty: TypeSpec::One("string"),
                                        description: Some(
                                            "Reference image for this view; its alpha or backdrop gives the mask.",
                                        ),
                                        ..SchemaSpec::EMPTY
                                    },
                                },
                                FieldSpec {
                                    name: "view",
                                    schema: SchemaSpec {
                                        description: Some(
                                            "View name; picks the default ortho angle when no camera is given.",
                                        ),
                                        enum_vals: Some(&[
                                            ConstVal::Str("front"),
                                            ConstVal::Str("back"),
                                            ConstVal::Str("left"),
                                            ConstVal::Str("right"),
                                            ConstVal::Str("side"),
                                            ConstVal::Str("top"),
                                            ConstVal::Str("three_quarter"),
                                            ConstVal::Str("q45"),
                                            ConstVal::Str("game"),
                                        ]),
                                        ..SchemaSpec::EMPTY
                                    },
                                },
                            ],
                            additional_properties: AddlProps::Closed,
                            ..SchemaSpec::EMPTY
                        }),
                        min_items: Some(1),
                        max_items: Some(8),
                        ..SchemaSpec::EMPTY
                    },
                ],
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "slices",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some("Bands along axis whose widths are compared. Default 24."),
                minimum: Some(4.0),
                maximum: Some(128.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "thresholds",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "Verdict limits. Naming any limit adds passed, judged on the named limits only. With output_mode gate the unnamed limits use silhouette_iou 0.90, contour_chamfer_px 4, aspect_ratio_err_pct 5, slice_width_err_pct 8.",
                ),
                properties: &[
                    FieldSpec {
                        name: "aspect_ratio_err_pct",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Fails when |aspect_ratio_err_pct| (worst view, %) is above this.",
                            ),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "contour_chamfer_diag_pct",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            title: Some("Fail limit: contour distance, % of diagonal"),
                            description: Some(
                                "Fails when contour_chamfer_diag_pct (mean over views of the contour distance as % of that view's image diagonal) is above this.",
                            ),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "contour_chamfer_px",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            title: Some("Fail limit: mean contour distance, px"),
                            description: Some(
                                "Fails when contour_chamfer_px (mean symmetric contour distance over views, pixels) is above this.",
                            ),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "silhouette_iou",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            description: Some(
                                "Fails when silhouette_iou (mean over views, 0..1 ratio) is below this.",
                            ),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "slice_width_err_pct",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("number"),
                            title: Some("Fail limit: worst slice width error, %"),
                            description: Some(
                                "Fails when any slice's |width_err_pct| (% of the reference slice width) is above this; those slices, worst first, are the suggested_patches.",
                            ),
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

pub const FACET_MODELER_PART: SchemaSpec = SchemaSpec {
    description: Some(
        "Free-form: one part definition or kit shorthand (box, cyl, ... with mat, attach); make-model validates it and names the bad key.",
    ),
    ..SchemaSpec::EMPTY
};

pub const FACET_RESULT_ASSEMBLE: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    required: &[
        "nodes_added",
        "primitives_added",
        "primitives_hidden",
        "materials_added",
        "mode_summary",
    ],
    properties: &[
        FieldSpec {
            name: "materials_added",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "mode_summary",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "nodes_added",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "primitives_added",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "primitives_hidden",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "transfer_distance_max",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "With weight_transfer attachments: largest distance from a placed prop vertex to its nearest donor vertex, in base model world units (rest pose).",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "transfer_distance_mean",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "With weight_transfer attachments: mean of those distances over every transferred vertex, in base model world units.",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_RESULT_BAKE_MAPS: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    required: &[
        "size",
        "maps_baked",
        "coverage_pct",
        "bytes_embedded",
        "png_outputs",
    ],
    properties: &[
        FieldSpec {
            name: "bytes_embedded",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "cost",
            schema: SchemaSpec {
                ref_name: Some("cost_report"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "coverage_pct",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "edge_wear_applied",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "maps_baked",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                items: Some(&SchemaSpec {
                    enum_vals: Some(&[
                        ConstVal::Str("base_color"),
                        ConstVal::Str("normal"),
                        ConstVal::Str("ao"),
                        ConstVal::Str("curvature"),
                        ConstVal::Str("cavity"),
                        ConstVal::Str("metallic_roughness"),
                    ]),
                    ..SchemaSpec::EMPTY
                }),
                min_items: Some(1),
                unique_items: true,
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "png_outputs",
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
            name: "size",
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
            name: "weathering_applied",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some("Whether the requested weathering was applied."),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_RESULT_MAKE_MODEL: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    description: Some(
        "Model output, compact geometry summary, optional 4-view preview path, anomaly alerts, and optional rig landmarks.",
    ),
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
            name: "alerts",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "Present only when non-empty: completely_buried, open_edge_parts, non_manifold_parts.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "bbox",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "contacts",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "coords",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "diagnostics",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some("Measurements for inspection, not a pass/fail gate."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "edge_wear_baked",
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
            name: "parts",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "preview",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "proportions",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "ref_comparison",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "relations",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "rig",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "shot",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "totals",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "units",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_RESULT_MESH_POLISH: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    required: &["ok", "op", "summary", "output"],
    properties: &[
        FieldSpec {
            name: "achieved_ratio",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "acmr_after",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "acmr_before",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "bevel_radius_applied_mean",
            schema: SchemaSpec {
                ty: TypeSpec::Many(&["number", "null"]),
                description: Some(
                    "Mean of the same samples (one per beveled edge, one per SDF-filleted part).",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "bevel_radius_applied_min",
            schema: SchemaSpec {
                ty: TypeSpec::Many(&["number", "null"]),
                description: Some(
                    "Smallest bevel radius applied (m, model space) over beveled edges and SDF-filleted parts; null when nothing was beveled.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "borders_locked",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "cache_size",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "cost",
            schema: SchemaSpec {
                ref_name: Some("cost_report"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "faces_after",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "faces_before",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "grooves_applied",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "max_error_used",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "mode",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                description: Some(
                    "Algorithms that ran, in part order, joined by +: edge_bevel, sdf_fillet, preserve_sharp, unchanged (input geometry kept).",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "ok",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "op",
            schema: SchemaSpec {
                const_val: Some(ConstVal::Str("mesh-polish")),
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
            name: "parts",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Per part: algorithm (what ran), bevel_radius (resolved request, m), bevel_radius_applied_min/mean (m, null when nothing beveled), preserve_sharp, sharp_edges_input, grooves_matched, faces_after.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("object"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "razor_edge_ratio_after",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "razor_edge_ratio_before",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "shading_pinch_count",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "sliver_face_ratio",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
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
            name: "target_faces",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some("simplify_max_tris, or faces_before x simplify_target_ratio."),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "target_reached",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "Every part got down to its share of target_faces (parts[].tris_target). false also adds a line to warnings: max_geometric_error, lock_borders or preserve_uv_seams left no further collapse.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "uv_seams_preserved",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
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
        FieldSpec {
            name: "weights_normalized",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_RESULT_MESH_QA: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    required: &["ok", "op", "summary"],
    properties: &[
        FieldSpec {
            name: "detail_hierarchy",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "edge_finish",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "failed_checks",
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
            name: "gate",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "not_applicable",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
                description: Some(
                    "Requested checks that cannot be measured on this model (UV checks without UVs); they never fail the verdict.",
                ),
                items: Some(&SchemaSpec {
                    ty: TypeSpec::One("string"),
                    ..SchemaSpec::EMPTY
                }),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "ok",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "op",
            schema: SchemaSpec {
                const_val: Some(ConstVal::Str("mesh-qa")),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "passed",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "Present only when the request asks for a verdict (stage, a limit in thresholds).",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "razor_angle_deg",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "style",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "suggested_patches",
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
            name: "summary",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "surface_flow",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "topology",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                description: Some(
                    "watertight, non_manifold_edges, boundary_edges, degenerate_faces, disconnected_parts, components {cols, rows}: per component, largest area first, triangles, area_ratio (of total area), diag_ratio (AABB diagonal / largest component's), aabb_gap_main_diag and aabb_gap_nearest_diag (AABB gap as a fraction of the model bounding-box diagonal; 0 when the AABBs overlap, null with no other component). floating_islands only when FLOATING_ISLANDS is judged: count, rows (the flagged components, same cols, up to max_components) and, in full output, aabbs (up to 8).",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "uv_qa",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                ..SchemaSpec::EMPTY
            },
        },
    ],
    ..SchemaSpec::EMPTY
};

pub const FACET_RESULT_RETOPO: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    required: &[
        "faces_before",
        "faces_after",
        "verts_before",
        "verts_after",
        "reduction_pct",
        "mode",
        "skin_preserved",
        "uv_generated",
    ],
    properties: &[
        FieldSpec {
            name: "cost",
            schema: SchemaSpec {
                ref_name: Some("cost_report"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "faces_after",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "faces_before",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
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
            name: "mesh_health_before",
            schema: SchemaSpec {
                ref_name: Some("mesh_health_report"),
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
            name: "purify_stats",
            schema: SchemaSpec {
                ty: TypeSpec::One("object"),
                required: &["edge_flips", "taubin_iters", "volume_drift_pct"],
                properties: &[
                    FieldSpec {
                        name: "edge_flips",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("integer"),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "taubin_iters",
                        schema: SchemaSpec {
                            ty: TypeSpec::One("integer"),
                            minimum: Some(0.0),
                            ..SchemaSpec::EMPTY
                        },
                    },
                    FieldSpec {
                        name: "volume_drift_pct",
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
            name: "reduction_pct",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "skin_preserved",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "target_faces",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                description: Some(
                    "The face count the collapse aimed at (target_faces, or faces_before x ratio).",
                ),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "target_reached",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some(
                    "skin_aware only: faces_after <= target_faces (tolerance 0 triangles; the collapse stops only when no edge is left that keeps the mesh valid). False adds a line to warnings. External remeshers aim at the count rather than hit it, so they get no verdict.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "uv_generated",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "verts_after",
            schema: SchemaSpec {
                ty: TypeSpec::One("integer"),
                minimum: Some(0.0),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "verts_before",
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

pub const FACET_RESULT_SHAPE_DIFF: SchemaSpec = SchemaSpec {
    ty: TypeSpec::One("object"),
    required: &["ok", "op", "summary", "silhouette_iou"],
    properties: &[
        FieldSpec {
            name: "aspect_ratio_err_pct",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "axis",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "contour_chamfer_diag_pct",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Mean over views of contour_chamfer_px as % of that view's image diagonal.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "contour_chamfer_px",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "internal_edge_match",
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
            name: "ok",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "op",
            schema: SchemaSpec {
                const_val: Some(ConstVal::Str("shape-diff")),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "output_overlay",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "passed",
            schema: SchemaSpec {
                ty: TypeSpec::One("boolean"),
                description: Some("Present only when the request names a limit in thresholds."),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "silhouette_iou",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "slice_errors",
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
            name: "slice_width_err_pct",
            schema: SchemaSpec {
                ty: TypeSpec::One("number"),
                description: Some(
                    "Signed width_err_pct of the slice with the largest |width_err_pct|.",
                ),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "suggested_patches",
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
            name: "summary",
            schema: SchemaSpec {
                ty: TypeSpec::One("string"),
                ..SchemaSpec::EMPTY
            },
        },
        FieldSpec {
            name: "views",
            schema: SchemaSpec {
                ty: TypeSpec::One("array"),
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
