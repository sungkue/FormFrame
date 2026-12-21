# Changelog

All notable changes to **FormFrame** are documented in this file.

## [Unreleased] - 2026-12-21

### Fixed — scene01 review: hand-off, look-behind, skirt rig, walk track and footfalls
- **Fixed:** a `give` whose receiver has no `take` of its own now brings the receiver's hand to the giver's: an added reach `<id>:receive` (in `result.acting.items`) arrives with the giving hand, palm to palm, so the prop changes hands where both hands are instead of snapping onto a hanging hand (scene01: 0.71 m in one frame).
- **Fixed:** a look at a target that crosses straight behind the actor (walking away while looking back) stays over one shoulder until it is `script_tuning.behind_switch_deg` (default 45) past 180°, then switches shoulders eased like a new gaze shift. The wrapped yaw flipped the head and chest every step (scene01: the held teapot jumped 0.5-0.6 m five times).
- **Fixed:** the humanoid auto-rig no longer takes a skirt hem for the crotch: a slice more than 1.8 times deeper than the legs below it is a garment, and the crotch it hides stays at 0.46 h (scene01's yi: thigh 0.20 m to 0.41 m, shin 0.47 m).
- **Fixed:** the trunk leans with the body path's acceleration (start, stop, turn, a lunge's push), not with the COM's step-to-step sway: a steady walk pitched it about ±10° a step and the COM match pulled the hips back behind the landing foot.
- **Added:** `trajectory_out` frames carry each actor's `root {pos, yaw_deg}` (the world root, as `state_out`), so a walk moves the track; the placement `pos` is unchanged. `events_out` lists one `footfall` row per planted step of a locomotion track (`actor`, `node`, `frame`, `time_s`, `video_s`, `pos`). Sound `follow` uses the root.

### Fixed — Lunge collapse, collapse in framing_qa, Linux CPU cap, Linux text fallback
- **Fixed:** a biped `lunge` no longer lies the body on the floor (gait_shot: pelvis 0.09 m, tilt 84°, foot slide 104 cm on a 0.92 m-leg humanoid). The push now lasts long enough for its peak acceleration to stay within `limits.friction` g (a `lunge_push` limits row says when it was lengthened) on a quintic ease, the front foot lands on its spot once the hip can reach it, and the planted rear foot steps up behind the body when the hip would leave its reach (`lunge` limits row). **Behavior change:** `tuning.lunge_max_biped` is now that rear-foot reach in mean leg lengths, default 0.5 (was 1.2, which no leg can reach while planted).
- **Fixed:** a walking foot no longer drops the hips in its touchdown frame. Since only planted legs lower the hips, the first frame on the ground took the whole reach drop (about 10 cm, and a 17 m/s^2 spike in the measured horizontal acceleration of a walking arc). The lowering each frame needs is now eased over the frames around it, at most 0.6 hip heights per second.
- **Fixed:** a one-frame bank/pitch spike (about 44°) where a prescribed COM (lunge, act) meets a ZMP-solved one: the lean now takes the acceleration from the frame's own side of the junction.
- **Changed:** a `shot` whose `locomotion_report` has `collapse` rows (#98) now also fails a requested `framing_qa`.
- **Fixed:** `--cpu-pct` on Linux now caps CPU time when it can: the process joins its own cgroup (v2, else v1 `cpu`) with a CFS quota of that share of its CPUs, and encoders it starts inherit it (`cpu_cap_pct=Some(pct)`). Without a writable cgroup the run keeps worker limits and `metrics.warnings` says why; on macOS the not-enforced warning from #96 stays. The default 80% cap stays Windows-only.
- **Fixed:** the placeholder text boxes Linux draws when it finds no TrueType face (#101 renders installed fonts) inked their interior at 56/64 coverage, so white text came out as 223 and never counted in the probe's `clipped`; the interior is now fully covered.

## [Unreleased] - 2026-12-11

### Changed — Built-in modeler replaces Forma
- **Breaking:** removed `op: "forma"`, the `formframe forma` command, `FORMFRAME_FORMA_BIN`, and the bundled `tools/forma/forma.exe` (GPL-3.0). Procedural modeling is now the built-in `make-model` op (`.mm` scripts; see `formframe make-model help` and `formframe make-model spec`).
- **Breaking:** removed `retopo` `mode: "voxel"`; the schema rejects it and points to `skin_aware` or `make-model`. `instant_meshes` keeps the external Instant Meshes remesh; its post-processing is now built in (`smooth_iters` and the other `skin_aware` fields have no effect there and are listed in `adjusted`, `unwrap_uv` defaults to off).
- **Breaking (library):** `OpMeta.needs_forma_hash` is renamed `needs_tool_hash`.
- **Fixed:** batch cache now hashes the `make-model` `script_file` text, so editing a `.mm` file reruns the step instead of reusing the stale GLB.
- **Fixed:** missing top-level input files report the resolved absolute path and the relative-path rule; `shot` with no `frame` and a `.png` `output` is refused with the fix (`"frame": N`) instead of rendering a video; `tool describe --fields` lists the real lighting fields for guesses like `sun`.
- Updated AGENTS.md, READMEs, modeling guides, examples, `LICENSE-COMMERCIAL.md` and `THIRD_PARTY_NOTICES.md` for the Forma removal.

## [Unreleased] - 2026-12-08

### Changed — Renderer and documentation
- **Behavior change:** default `renderer` is now `auto`: probe the GPU first and fall back to CPU without error when unsupported; `shot` reports the reason in `renderer_fallback`. For bit determinism use `--renderer cpu` or `"renderer":"cpu"`. Explicit `gpu` and `custom_shader` still require a working GPU.
- **Fixed:** concurrent `shot` renders (batch `max_parallel`, daemon `--renders`) shared the single GL worker and failed with `GPU worker has no active shot` (or rendered with another shot's setup). A process-wide GPU lease now serializes GPU shots; concurrent `auto` shots fall back to CPU with `renderer_fallback: "GPU busy with another shot"`.
- Updated the schema `renderer` default and description, documented 41 operations including `shell`, and synchronized top-level guides. Added a GPU guide to the paid Playbook add-in (not in this repository); `formframe guide` covers renderer setup.

### Added — Core Engine Feature Upgrades
- **Reach IK, Prop Locking & Grip Poses (`clip-edit`)**:
  - Added `reach_ik[]`: analytical two-bone arm IK (rotation-only, zero bone stretch) with humanoid `arm` auto-chain, torso-frame auto elbow pole, soft-reach damping, optional clavicle assist, `hand_offset` + `target_rotation`/`rel_rotation` wrist alignment, `palm_clearance_cm` surface-normal offset, and `unreachable_deficit_cm` reporting.
  - Added `mode: "prop_to_hand"` per-frame prop re-attachment (`grab_frame`/`release_frame`, `attach_blend_frames`, `after_release`), smoothstep `reach_start..release_end` layering over existing clips, `grip_pose` finger presets (shared with `hand_poses`), and `verify_with_gate` (score gate on the written clip). Legacy `ik_targets` now run through the same solver.
- **Temporal Continuity & World Interaction (`shot`, `clip-edit`)**:
  - Added multi-GLB `beats[].model` (bone-name pose transfer) and `beats[].chain_root` (continue from the previous beat's final hips position/yaw with crossfaded root and full-body blending).
  - Added cut-to-cut world snapshots: `state_out` (actors, lights, materials, trigger states at `end_frame`) and `initial_state` + `actors[].inherit_state` (unspecified light intensity/color, unkeyed emission, trigger state and actor root continuity).
  - Added per-frame `material_keys` (`emissive`/`color`/`roughness`, wildcard `match`) and actor `proximity_triggers` (attack/overshoot/hold/decay envelope driving `light_id` and `material_match` actions) on both CPU and GPU renderers, with `result.events` / `events_out` enter-exit timelines.
  - Added world-target two-bone `ik_targets` for `shot` actors (`target_pos` or `target_actor`/`target_bone`) and `clip-edit` (shared `kinematics::ik`, `ik_report` reach errors), trigger-driven `actors[].look_at` (`on_trigger`, `delay_s`, `duration_s`, `look_at_report`), and per-actor stop-motion `actors[].sample_fps`.
- **Motion Dynamics, Long-Exposure Geometry & Hybrid Mocap (`score`, `trails`, `inspect`, `silhouette-fit`)**:
  - Added mesh-volume mass and inertia integration (with bounding-capsule fallback for open meshes), `mass_preset` (`unarmed`, `light_blade`, `heavy_weapon`, `quadruped_beast`), and per-bone `density_overrides`.
  - Added differential geometry `arc_metrics` (`kink_frames`, PCA `planarity_rms_m`, `peak_to_median_spacing`, `uniformity_index`, `robotic_linear`) and `dynamics` (non-exempt jerk spikes, CoM ground support polygon & dash lean, proximal-to-distal kinetic chain lag, and advisory `style_hint`).
  - Exempted intentional `hitstops` and `impact_frames` (±`impact_margin_frames`) from jerk/kink penalties while emitting actionable `suggested_patches` (`clip-edit`, `game-timing`, `retarget`) with zero silent motion overrides.
  - Added local `twist` / `flexion` axis hints (`axis_hints` / compact `limb_axes`) in `inspect`, plus opt-in confidence-weighted `views2d` soft anchoring (`keypoint_weight`, `keypoint_confidence_min`) with occlusion boosting in `silhouette-fit`.
- **Auto-Rigging, Voxel Geodesic Skinning & Extreme-Angle QA (`rig`)**:
  - Added static-mesh auto-rigging (`humanoid`, `quadruped`, `custom` + optional `twist_bones`) exporting standard glTF 2.0 LBS (`skins`, `inverseBindMatrices`, `JOINTS_0`/`WEIGHTS_0`) for Unity/Unreal parity.
  - Implemented BVH-verified 26-neighbor interior voxel geodesic skin binding (`binding: "geodesic"` / `"euclidean"`), declarative `weight_edit` (`isolate_branches`, `falloff_curve`, `max_influences`), and non-destructive `rig_qa` extreme-angle stress tests returning `problem_joints` and `suggested_patches`.
- **Videoless Keypose Synthesis, Micro-Motion, 120 Hz GLB Physics Baking & Speed-Ramp (`clip-edit`, `shot`)**:
  - Added declarative `keyposes` synthesis (`anticipation`, `overshoot`, `settle`, and weapon-tip IK) from static/T-pose rigs.
  - Added non-destructive additive `breathing` (`loop_safe`), `idle_sway`, and damped `look_at` micro-motion layers.
  - Added 120 Hz `bake_physics` (`spring_chains`, `cloth_sway`, `wind`, `warmup_s`, `compress_tol_deg`) glTF animation baking and continuous analytic `shot.time_scale_keys` Speed-Ramp synchronized with `hitstops`, VFX, and camera keyframes.
- **Stylized NPR & Atmospheric Passes (`shot`, `start`, `compare`, `sheet`)**:
  - Added AOV-based variable-width `outline` (`dry_brush`, `ink_noise`), stylized `cel_ramp` and `ink_wash`, view-dependent `rim_light`, `sss_wrap`, color-separated `aerial_fog`, half-res screen-space `god_rays`, and NPR `look_preset` options (`ink_wash_drama`, `stylized_cel`, `dark_fantasy_rim`) with zero overhead when unused and bit-identical 1-thread vs multi-thread pixels.
- **Universal VFX Primitives, Event Triggers & Visual Readability Sensor (`shot`)**:
  - Added `smoke` and `ink_puff` volumetric alpha-erosion billboards with soft-particle depth fade, `ghost_trail` skinned afterimages, and screen-space `impact_frames` (`impact_flash`, `shockwave_warp`).
  - Added event-driven `trigger` binding (`on_contact`, `on_hitstop`, `bone_speed_above`) outputting `result.vfx_triggers`.
  - Added non-overriding `metrics.visual_readability` (`figure_ground_contrast`, `vfx_occlusion_ratio`, `highlight_clipping_pct`).
- **Declarative Cinematic Camera Rig & Renderless `framing-qa` (`shot`, `framing-qa`)**:
  - Added semantic camera rig parameters (`shot_size`, `screen_offset`, `orbit_arc`, `dolly_zoom`, `handheld_drift`) coexisting with raw `camera_keys` and exporting cleanly via `camera_out` (`track_space: "gltf" | "unity"`).
  - Added sub-5ms renderless `framing-qa` detecting `out_of_frame_spans`, `mesh_penetration_spans`, and 180° Line-of-Action violations with actionable `suggested_patches`.
- **Deformation-Loop Retopology, Sliver Purification & Mesh/UV Health QA (`retopo`, `inspect`)**:
  - Added `align_joint_loops` and `crease_angle_deg` to `skin_aware` QEM plus deterministic Delaunay Edge-Flip + closed-volume-preserving Taubin sliver purification (`purify_slivers`, `edge_flip_iters`) with strict seam/crease/boundary/skin locks.
  - Added BVH-accelerated `mesh_health` / `inspect` `mesh_health_warnings` diagnostics (non-manifold topology, boundaries, 3D self-intersections, sliver aspect ratios, min angles, Sander UV stretch, 2D-BVH UV overlap).
- **AI Motion Self-Correction Loop (`undo`, `motion_diff`, `motion-sheet`)**:
  - Added lightweight rest-pose and animation-channel transaction snapshots (`checkpoint_id`) with `Arc`-shared static meshes, atomic `NaN`/quaternion/cycle export guards, and `op: "undo"` rollback.
  - Added character-relative `motion_diff` summaries and advisory biomechanical warnings, plus on-demand CPU 2×2 `motion-sheet` contact sheets (`[FRONT | RIGHT / TOP | ISO]`).
- **Zero-Crate Headless OpenGL 4.3/3.3+ GPU Renderer & Hardware H.264 Priority (`shot`, `--renderer`)**:
  - Added dynamic OS FFI OpenGL 4.3/3.3+ GPU pipeline (`src/gpu/{mod.rs,gl.rs,wgl.rs,egl.rs,stub.rs,shaders.rs,pipeline.rs}`) supporting directional & local cubemap/spot shadows, analytic floor, procedural sky, 12 procedural shaders, NPR outlines/ramps, SSR, SSGI, SSAO, bloom, DoF, volumetric scatter, god rays, AgX/ACES grading, VFX trails/particles/`ghost_trail`/`impact_frames`, readability mask packing, and 6 AOV passes.
  - Added `--renderer cpu|gpu|auto` CLI flag, `FORMFRAME_RENDERER` environment variable, `shot.renderer` field, and result metadata (`renderer`, `gpu_device`, `renderer_fallback`), with `"auto"` as the default (GPU first, clean CPU fallback on macOS/no-GPU hosts) and `"cpu"` selectable for zero-VRAM bit determinism.
  - Added 3-PBO async `glGetBufferSubData` readback, uniform location caching, lazy optional GLSL shader compilation, pipelined `GpuSession` overlap, and hardware H.264 encoder priority (`h264_nvenc` -> `h264_mf` -> `h264_videotoolbox` -> `libx264` -> `mpeg4`) via `codec_for`.
  - Verified on NVIDIA GeForce RTX 4070 (`540×960`, 120 frames, `h264_mf`): `0.17 / 255` RGB MAE (`0.0000` mask diff), `8.941s` -> `1.619s` (`5.52×`) standalone benchmark, and `1.981s` -> `0.608s` (`3.26×` on `high` + shadowed point light + bloom) / `2.469s` -> `0.619s` (`3.99×` on `high` + `ssr` + `ssgi`) warm daemon with 4.8×–6.1× lower system RAM.

### Fixed — Community Issues (#1 – #4 by @hobby-programmer-5000)
- **Runtime & Batch Pipeline (#1)**:
  - Fixed Windows `forma` non-zero `NTSTATUS` exit code sign-extension (`code as u32 as usize` in `src/forma.rs`).
  - Replaced heuristic `Path::new(p).is_absolute()` / slash-based digest walking in `batch::digest::walk` with schema-driven `collect_input_paths`, preventing non-path strings (e.g., `"a/b"`) from being treated as missing input paths (`src/batch.rs`).
  - Restricted `@`-prefix schema bypass during validation solely to unresolved `@step_id` templates via `request_template` and added recursive `additionalProperties` schema validation (`src/batch.rs`, `src/validate.rs`).
- **Geometry & Skinning Pipeline (#2)**:
  - Prevented UV/hard-edge seam tearing during `skin_aware` `retopo` via `1e4`-quantized `pos_key`, `spatial_boundary` pinning, `t=0/1` pinning, and atomic paired-twin seam collapse locking coincident `pos_groups` (`src/retopo.rs`).
  - Reversed winding (`[a, c, b]`) on mirrored negative-determinant `assemble` transforms so meshes and transferred normals stay outward-facing (`src/assemble.rs`).
- **Rendering & Procedural Materials (#3)**:
  - Moved HDR `exposure` scaling prior to bloom and AgX/ACES tonemapping to eliminate post-tonemap gray clamping (`src/film.rs`).
  - Mapped `"painted_steel"` preset to `Shader::PaintedMetal` and fixed `BuildingFacade` linear `scale` behavior (`src/material/procedural.rs`).
  - Executed `chromatic_aberration` and `sharpen` outside `need_hdr` so `fast`/`legacy` render modes apply them cleanly (`src/film.rs`).
  - Preserved prior-keyframe lighting channels across sparse `light_keys` keyframes (`src/render_types/lighting.rs`, `src/render_types.rs`).

### Performance (#4)
- Replaced O(T×V) per-frame full-clone animation transforms for `BLEND` draws with direct transformed vertex evaluation backed by cached per-`Geometry` camera transforms (`src/shot.rs`).
- Added `FileHashCache` for batch SHA-256 computation and skipped redundant `ffmpeg`/`ffprobe` startup on still/`png_seq` `shot` jobs (`src/batch/sha256.rs`, `src/batch.rs`).
- Switched Windows PDH GPU sampling to lazy opt-in (`FORMFRAME_GPU_SAMPLE=1`/`true` or active child processes), eliminating cold-start PDH query stalls (`src/system.rs`).
- Parallelized procedural sky dome FBM generation with `parallel::rows` and cached RGB/HDR sky domes per `Film` (`src/film/sky.rs`, `src/film.rs`).
- Replaced redundant finite-difference bump noise passes with analytical `noise_grad` / `fbm_grad` / `ridged_grad` evaluation and added phase variation on `BrushedMetal` (`src/material/procedural.rs`).
- Replaced per-pixel `f64::powf(2.4)` calls in `readability::analyze_frame` with an exact 256-entry `OnceLock` sRGB-to-linear LUT and hero-mask early skip (`src/readability.rs`), eliminating a ~33.5 ms/frame single-thread bottleneck at `540×960`.

### Changed / Maintenance
- License history: the initial release (v0.1.0, `0253cd0`, 2026-12-07) and the `v0.2.0` tag (`3f0443c`) were published under MIT; `c065f39` (2026-12-08) switched to `GPL-3.0-or-later`; `7a2d7ec` (2026-12-09) moved to the dual license below. Earlier commits keep the license they were published with; see [LICENSE-COMMERCIAL.md](LICENSE-COMMERCIAL.md#prior-versions).
- Upgraded FormFrame licensing from `GPL-3.0-or-later` to **`AGPL-3.0-or-later` + Commercial Dual License** (`LICENSE`, `Cargo.toml`, `LICENSE-COMMERCIAL.md`, `THIRD_PARTY_NOTICES.md`, `README.md`, `README.ko.md`, `AGENTS.md`, `docs/ARCHITECTURE.md`), clarifying that generated outputs (3D models/GLB, baked textures, rendered images/videos, motion & camera tracks) are free of AGPL for closed-source commercial games/videos and that commercial distributions omit bundled `tools/forma/forma.exe` (`GPL-3.0-or-later`).
- Added Contributor License Agreement (`CLA.md`), PR consent checklist (`.github/pull_request_template.md`), and clean-room code purity principle in `CONTRIBUTING.md`.
- Cleaned up all `cargo clippy --all-targets -- -D warnings` diagnostics across the codebase and scoped `std::sync::OnceLock` to `#[cfg(windows)]` in `src/system.rs` for clean cross-platform CI builds on macOS/Linux.
- Kept **0 external crates** (zero external dependencies in `Cargo.toml`) and **100% deterministic CPU** execution available via `--renderer cpu` (default is `auto`).
