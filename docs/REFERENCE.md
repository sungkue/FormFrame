# FormFrame reference

[Installation and AI setup](../README.md)

[![CI](https://github.com/sungkue/FormFrame/actions/workflows/ci.yml/badge.svg)](https://github.com/sungkue/FormFrame/actions/workflows/ci.yml)
[![Platform](https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-0078D6?style=flat-square)](#requirements)
[![Rust](https://img.shields.io/badge/Rust-2024%20(0%20external%20crates)-DEA584?style=flat-square)](#build--test)
[![GPU](https://img.shields.io/badge/Renderer%20Default-auto%20GPU%20%7C%20CPU%20Fallback-2EA44F?style=flat-square)](#why-formframe)
[![License: AGPL-3.0-or-later | Commercial](https://img.shields.io/badge/license-AGPL--3.0--or--later%20%7C%20Commercial-blue?style=flat-square)](../LICENSE)

**Pure-Rust headless 3D CLI and library for AI agents, automated game pipelines, and video rendering — Windows, macOS (Apple Silicon & Intel), and Linux.**

FormFrame takes declarative JSON jobs (plus glTF/GLB assets, videos, or procedural `make-model` scripts) and outputs rigged, retopologized, texture-baked 3D models, rendered stills/MP4s, multi-shot cutscenes, and quantitative QA reports with SHA-256 receipts — all from a single native binary with zero external Cargo crates.

- **Modeling & Quantitative QA (`make-model`, `mesh-polish`, `retopo`, `bake-maps`, `mesh-qa`, `shape-diff`)**: Built-in procedural modeling, edge beveling & parting grooves, QEM simplification, PBR map baking, and closed-loop geometry diagnostics.
- **Auto-Rigging & Motion Pipelines (`rig`, `retarget`, `clip-edit`, `silhouette-fit`, `score`, `undo`)**: Geodesic voxel skinning, multi-view & skeleton-free video mocap, 120 Hz secondary physics, keypose synthesis, and transactional rollback.
- **Auto GPU / CPU Rendering & VFX (`shot`, `start`, `shell`, `trails`)**: For `shot` and `shell`, default `--renderer auto` probes zero-crate OpenGL 4.3/3.3+ (`WGL`/`EGL`) first and falls back cleanly to bit-deterministic CPU (`--renderer cpu`), with HDR PBR, AgX/ACES/Hable tonemapping, volumetric clouds, terrain, instancing, NPR ink shaders, 6 AOV passes, and 2 diagnostic passes.
- **Cutscene Editing & Batch DAG (`edit`, `framing-qa`, `beat-detect`, `batch`)**: Multi-shot `xfade` & multi-track audio editing, renderless composition QA, audio beat sync, and parallel DAG batch execution over a persistent local daemon.

> **Docs & Guides**: **English** | [한국어 (README.ko.md)](../README.ko.md) | [AI Router (AGENTS.md)](../AGENTS.md) | [Architecture & macOS Matrix (docs/ARCHITECTURE.md)](ARCHITECTURE.md) | [Contributing (CONTRIBUTING.md)](../CONTRIBUTING.md) | [License (LICENSE)](../LICENSE) | [Commercial License (LICENSE-COMMERCIAL.md)](../LICENSE-COMMERCIAL.md) | [CLA (CLA.md)](../CLA.md) | [Third-Party Notices (THIRD_PARTY_NOTICES.md)](../THIRD_PARTY_NOTICES.md)

| **PBR + AgX HDR + VFX Clash** | **Sumi-e NPR (`ink_wash_drama` + `ghost_trail`)** | **Silhouette ↔ 3D Rigged Motion Comparison** |
| :---: | :---: | :---: |
| ![FormFrame PBR AgX clash with blade ribbons, ghost trail, sparks, lightning, and shockwave](showcase-pbr.jpg) | ![FormFrame Sumi-e NPR ink wash drama with dry-brush outlines, ink slash ribbon, ghost trail, and ink puffs](showcase-npr-ink.jpg) | ![FormFrame synchronized silhouette mask and 3D rigged PBR motion comparison](showcase-mocap-compare.gif) |
| *Directional shadows, bloom, bone-attached ribbons & OpenGL GPU / CPU parity* | *`look_preset: "ink_wash_drama"`, `outline.dry_brush`, `ink_puff` & `ghost_trail`* | *Zero-crate silhouette extraction synced with 120 Hz spring scarf & blade trails* |

---

## Why FormFrame?

- **Pure Rust, zero external Cargo crates**: Offline builds (`cargo build --release --offline`), single native executable, no Python runtime or Blender installation required.
- **Auto GPU / CPU Rendering (`--renderer auto|gpu|cpu`)**: Default `auto` probes OpenGL 4.3/3.3+ (`WGL`/`EGL`) first and falls back cleanly to CPU; explicit `cpu` uses 0 bytes VRAM and guarantees 1-thread vs multi-thread bit-identical SHA-256. Hardware H.264 priority (`h264_nvenc` → `h264_videotoolbox` → `h264_qsv` → `h264_amf` → `libx264` → `h264_mf` → `mpeg4`, override via `FORMFRAME_FFMPEG`; explicit `--renderer cpu` or `< 160×64` frames use the software chain `libx264` → `h264_mf` → `mpeg4`) cut `540×960` 120-frame MP4 rendering on an RTX 4070 from `8.941s` to **`1.619s` (5.52×)** standalone or **`0.608s–0.619s` (3.26×–3.99×)** warm daemon with **4.8×–6.1× lower RAM** and **`0.17 / 255` RGB MAE** vs CPU.
- **Cinematic Lookdev & Procedural Worlds**: HDR PBR, directional/local shadow maps, Poisson PCF, SSAO/SSR/SSGI, AgX/ACES/Hable tonemapping, anamorphic lens post chain (`motion_blur`, `halation`, `distortion`, `anamorphic_streaks`), Kasten-Young `atmosphere` + 3D volumetric clouds, procedural `terrain`, GPU `instances` scatter, material presets (`hero_metal`, `foliage`) and look presets (`ink_wash_drama`), 6 AOV passes (`rgb`, `alpha`, `depth`, `normal`, `mask`, `pose2d`), and 2 diagnostic passes (`zebra`, `curvature`).
- **Built for AI agents & CI**: JSON discovery (`tool index` → `tool index --op shot --with-result --json` → `tool describe --op shot --fields camera.fov_deg --json`), compact geometry outputs (`compact: true`), atomic non-overwriting outputs, persistent per-build daemon (Windows Named Pipe / Unix Domain Socket), async job queue (`job-wait` `any: true`), and DAG-parallel `batch` pipelines with SHA-256 receipts.

---

## Quickstart

Run these examples from the repository root using the binary built from the same checkout. For a [release binary](https://github.com/sungkue/FormFrame/releases), use the README and examples from its matching tag. For example, [v0.2.0](https://github.com/sungkue/FormFrame/tree/v0.2.0) uses Forma and predates `tool index` and the built-in `make-model` command.

### Requirements
- Build on Windows x64, macOS (Apple Silicon or Intel) or Linux with a Rust toolchain supporting the 2024 edition. The build uses no external Cargo crates.
- For video and audio processing, including the MP4 cutscene demo, install `ffmpeg` and `ffprobe` 5.1+ on `PATH`. To select a specific pair, set `FORMFRAME_FFMPEG` to the `ffmpeg` executable with `ffprobe` alongside it. Set `FORMFRAME_FFPROBE` to select a different probe executable.
- The `retopo` mode `instant_meshes` requires a separate Instant Meshes executable (`tool_path` takes priority over `FORMFRAME_INSTANT_MESHES`). The default `skin_aware` mode is built in.
- The integration tests in `tests/pipeline.rs` also require Python 3.

### Run on macOS / Linux (Apple Silicon, Intel, Ubuntu)

```bash
cargo build --release --offline
./target/release/formframe tool index --json
./target/release/formframe batch --standalone --json ./examples/quickstart-make-model-shot.json
```

### Run the Self-Contained Demos (Windows)

```powershell
cargo build --release --offline

# 1. Optional example. For a still, use one starter and check only unfamiliar fields.
.\target\release\formframe.exe tool template shot --minimal --json
.\target\release\formframe.exe tool describe --op shot --fields camera.fov_deg,fps --json

# 2. Procedural sword (make-model) -> Inspect -> AgX/HDR + Lightning/Ring VFX still PNG
.\target\release\formframe.exe batch --auto-start --dry-run --json .\examples\quickstart-make-model-shot.json
.\target\release\formframe.exe batch --auto-start --json --human .\examples\quickstart-make-model-shot.json

# 3. 5-Stage Master Modeling Gate: make-model -> mesh-polish (differential bevel + grooves) -> retopo -> bake-maps (curvature/cavity/edge_wear) -> mesh-qa Stage 3/4 -> diagnostics & AgX/NPR shots
.\target\release\formframe.exe batch --auto-start --json .\examples\master-modeling-polish-batch.json

# 4. Procedural beacon -> 2 animated VFX shots (sparks, bolt, ring, rotating decal, step cut) -> multi-shot MP4 edit
.\target\release\formframe.exe batch --auto-start --json --human .\examples\cutscene-vfx-batch.json
```

Outputs are saved with SHA-256 receipts under `results/quickstart/`, `results/master_modeling_demo/`, and `results/cutscene_demo/`.

---

## Open-Core Library & Capabilities

A separate binary can depend on the public `formframe` library (`src/lib.rs`, `src/ext.rs`), register hooks and run the same CLI and pipe protocol. An empty registry behaves like the public binary.

```rust
fn main() {
    let registry = formframe::ext::ExtensionRegistry::new();
    // Register implementations with registry.register_op(...), etc.
    formframe::run_cli_with_extensions(Some(registry));
}
```

Check `formframe::EXT_API_VERSION` for Rust hook compatibility. Registered operators appear in `tool index --json` even in custom domains. To add look or material presets without rebuilding, point `FORMFRAME_PRESETS_DIR` at a directory of [JSON packs](ARCHITECTURE.md#extension-boundaries).

The registry supports `CustomOpHandler`, `SceneSynthesisHook`, `PhysicsStepHook`, `RenderPassHook`, `GateScoreHook`, and `CliHook`. Built-in capabilities include glTF JPEG/PBR textures, Mixamo/Unity/Unreal rig recognition, `score` fall/stretch controls, deformed-skin BVH penetration and grip QA, anomaly crops and compact gate output, `inspect.deep`, first-person `shot` cameras, `clip-edit.reach_ik` grip/prop locking, QEM `mesh-polish`, `clip-edit.append_clips`, inertial transitions and additive layers, `shot` ribbon trails and particle sub-emitters, and `formframe::noise` with GLSL 330.

Default `auto` probes OpenGL 3.3+ first and falls back to CPU without error when the GPU is unavailable (or the frame or a texture exceeds its max texture size, a frame needs more local lights or shadow layers than the GPU path supports, `material_overrides[].optics` is used, `zebra`/`curvature` passes are requested, or, for a small plain still, another concurrent shot already holds the single GPU worker; sequences, videos, `720p+`, `atmosphere`, `terrain`, `instances`, and `vfx_particles` stills wait up to `FORMFRAME_GPU_WAIT_S` seconds, default `60`, while scenes with a GPU-only feature or a dynamic `shell` wait without a timeout); `shot` reports the reason in `renderer_fallback` (`"GPU busy with another shot"` or `"GPU busy for {N} s"`). `gpu` fails when unavailable; the GPU-only features `custom_shader`, `screen_shaders`, `planar_reflection`, `hdri`, `vfx_combustion` and `point_lights[].glow` require a GPU even in `auto`. Explicit `cpu` provides bit-deterministic CPU rendering. On an automatic GPU fallback, `shell` reports `renderer_fallback` alongside `renderer` and `renderer_used`. A device chosen by `auto` does not count as a renderer adjustment. Inspect `formframe tool describe --op shot --fields renderer --json`.

---

## 42 Operations Map

### A. Procedural Modeling, High-Poly Polish, Auto-Rigging, Retopology & Assembly (6)
| `op` | Description | Key Options |
|---|---|---|
| `make-model` | Built-in pure-Rust procedural modeler: `.mm` scripts with CSG (`cut`/`intersect`/`add`), loft/revolve/sweep, automatic UV atlas and a 4-view preview PNG (`formframe make-model spec`) | `script_file`, `script`, `output`, `preview`, `compact`, `overwrite` |
| `mesh-polish` | **Pure-Rust high-poly edge polishing & micro-grooves**: planar-preserving `edge_bevel`, narrow-band BVH/morphological `sdf_fillet`, wildcard `part_rules` differential bevel hierarchy (`preserve_sharp`), procedural `grooves` (`plane_ring`/`collar_groove`/`line_groove`), area/angle-weighted normals | `mode` (`auto`/`edge_bevel`/`sdf_fillet`), `angle_deg`, `bevel_radius`, `segments` (`1..=4`), `sdf_resolution`, `taubin_iters`, `part_rules`, `grooves`, `compact` (`--compact`) |
| `rig` | **Auto-rig static meshes** (`humanoid`/`quadruped`/`custom` + `twist_bones`) with **voxel geodesic LBS weights**, declarative `weight_edit`, and extreme-angle `rig_qa` | `mode` (`auto`/`bind`/`weight_edit`/`qa_only`), `skeleton`, `front`, `landmarks`, `twist_bones`, `binding` (`geodesic`/`euclidean`), `voxel_res`, `weight_edit` (`isolate_branches`, `falloff_curve`, `max_influences`), `rig_qa`, `qa_angles_deg` |
| `retopo` | Game-ready retopology (`skin_aware` QEM with **joint loop alignment**, **crease preservation**, and **Delaunay Edge-Flip + volume-preserving Taubin sliver purification**, optional external `instant_meshes`) | `mode`, `target_faces`, `ratio`, `joint_protect`, `align_joint_loops`, `crease_angle_deg`, `purify_slivers`, `edge_flip_iters`, `smooth_iters`, `unwrap_uv`, `preserve_skin` |
| `bake-maps` | High-poly → low-poly multithreaded UV texture baking embedded into GLB (`base_color`, `normal`, `ao`, **`curvature`**, **`cavity`** + deterministic **`edge_wear`** `metallic_roughness`/albedo synthesis) | `high`, `low`, `maps`, `size`, `cage_distance`, `ao_samples`, `pad_px`, `edge_wear` (`strength`, `roughness_delta`, `metallic_delta`, `highlight_tint`, `cavity_occlusion`), `export_pngs` |
| `assemble` | Rigid bone-socket weapon/prop attachment, skinned apparel `weight_transfer`, mesh hiding | `attach` (`model`, `parent_bone`, `offset`, `rot_deg`, `scale`, `mode`, `source_mesh`), `hide_meshes` |

### B. Multi-View Mocap, Retargeting, Editing & Audio Sync (12)
| `op` | Description | Key Options |
|---|---|---|
| `sync-check` | Multi-view 2D joint event synchronization check (humanoid & quadruped) | `views`, `events`, `tolerance_f` |
| `triangulate` | Multi-view 2D → 3D reconstruction with Leave-One-Out outlier rejection & quadruped torso axis alignment | `cameras`, `views`, `error_px`, `meters_per_unit`, `subject_height_m`, `smooth` |
| `contact-detect` | Foot/hand ground contact span detection (`detect` / `plant_all`) | `tracks`, `mode`, `points`, `ground`, `height`, `speed` |
| `mirror-fix` | Standalone left/right joint swap repair | `tracks`, `groups` |
| `game-timing` | Game feel timing (`tell_s`, `hit_s`, `recovery_s`) → `retime` keyframe table | `timing`, `source_start`, `source_tell`, `source_hit`, `source_end`, `fps` |
| `beat-detect` | Audio (WAV/MP3/OGG/FLAC/MP4) BPM, beat grid, downbeats, onsets, and energy peaks | `audio`, `fps`, `min_bpm`, `max_bpm`, `sensitivity`, `beats_per_bar`, `max_duration_s` |
| `retarget` | 3D joint tracks → glTF/GLB retargeting (auto humanoid/quadruped, IK targets, apparel resolve, twist bones) | `mapping`, `timing`/`retime`, `bone_weights`, `clamp_limits`, `ik_targets`, `resolve_apparel`, `twist_bones`, `keep_static_bones` |
| `align` | Video-PTS-accurate clip retiming | `source_clip`, `video`, `keys`, `keep_static_bones` |
| `root-motion` | Root translation extraction (`extract`), in-place (`in_place`), or preserve (`keep`) | `source_clip`, `bone`, `mode`, `axes`, `keep_static_bones` |
| `clip-edit` | Videoless **`keyposes` synthesis** (`anticipation`/`overshoot`/`settle` + weapon-tip IK), additive **`breathing`/`idle_sway`/`look_at`**, **120 Hz `bake_physics`** GLB export, **`smooth_spans`** (impact-protected Gaussian smoothing), **`retime`**, deltas, hand presets, layers, mirror, loop, morphs, key compression | `source_clip` or `keyposes`, `frames`, `retime`, `smooth_spans` (`bone`, `from_frame`, `to_frame`, `sigma`, `hit_protect_frames`), `breathing`, `idle_sway`, `look_at`, `bake_physics`, `deltas`, `hand_poses`, `layer`, `mirror`, `loop_blend_frames`, `compress_tol_deg`, `morph_keys`, `keep_static_bones` |
| `calibrate-camera` | Auto-calibrate per-panel orthographic cameras (`scale`, center, `yaw`/`pitch`) from 3D rest silhouette | `video`, `cameras`, `clip`, `frame`, `video_frame`, `pyramid`, `bg_mode` (`bilinear`), `shadow_suppress`, `mask_video` |
| `silhouette-fit` | **Skeleton-free video-to-3D motion capture** (`from_video`) + confidence-weighted `views2d` occlusion soft anchor + 3D Visual Hull IK seeding + 8-part ROI | `from_video`, `source_clip`, `init_clip`, `video_range`, `views2d`, `keypoint_weight`, `keypoint_confidence_min`, `use_hull`, `hull_res`, `auto_limits`, `bg_mode`, `shadow_suppress`, `pyramid`, `part_weights`, `fit_ik`, `fit_tail`, `auto_foot_lock`, `smooth_sigma`, `keep_static_bones` |

### C. CPU/GPU Rendering, Universal VFX, Cutscene Editing, Sound & Visual Review (11)
| `op` | Description | Key Options |
|---|---|---|
| `start` | Orthographic 3-view (`side`/`q45`/`front`) reference sheets + `cameras.json` for I2V video generators | `cameras`, `width`, `size`, `appearance`, `look_preset`, `lighting`, `quality`, `ssr`, `ssgi`, `ao_strength`, `tonemap_mode`, `color_balance`, `vignette`, `grain`, `chromatic_aberration`, `sharpen`, `contact_shadows` |
| `shot` | Perspective & **ortho** cameras + **cinematic rig (`shot_size`, `screen_offset`, `orbit_arc`, `dolly_zoom`, `handheld_drift`)** + continuous multi-camera cuts (`camera_keys` with `curve: "step"`, template `camera_cuts`), `preserve_hands` & `contact_scope` + **`framing_qa`**, multi-actor **`beats`**, **120 Hz secondary physics** (`spring_chains`, optional NeDO `cloth_sway`, `wind`), **continuous Speed-Ramp (`time_scale_keys` + `hitstops`)**, **local HDR lights** (`point_lights`/`spot_lights`, shadows, scatter, tube lights), **procedural shaders & presets** (`material_overrides`; lists: `formframe tool preset shader`, `tool preset material`), **SSR·SSGI·procedural sky·exp fog·AgX/ACES**, **`look_preset`**, **OpenGL GPU acceleration (`renderer: "cpu"\|"gpu"\|"auto"`)**, **universal VFX**, **chapters**, **6 AOVs + 2 diagnostic passes (`zebra`, `curvature`)**, and **Unity track export** | `renderer` (`"cpu"`/`"gpu"`/`"auto"`), `look_preset`, `actors`, `beats`, `character_contacts`, `preserve_hands`, `spring_chains`, `cloth_sway`, `wind`, `time_scale_keys`, `hitstops`, `camera`/`camera_keys` (`shot_size`, `screen_offset`, `orbit_arc`, `dolly_zoom`, `handheld_drift`, `orbit`, `projection`, `ortho_scale`, `curve: "step"`), `framing_qa`, `weapon_tips`, `line_of_action`, `follow_actor`, `point_lights`, `spot_lights` (`cast_shadows`, `shadow_size`, `scatter`, `axis`, `length`), `light_keys`, `material_overrides` (`preset`, `shader`, `wear`, `wetness`, `dado_height`, `secondary_color`), `vfx_trails`, `vfx_particles`, `ghost_trail`, `impact_frames`, `chapters`, `passes`, `format` (`mp4`/`png_seq`), `quality`, `ssr`, `ssgi`, `ao_strength`, `chromatic_aberration`, `sharpen`, `tonemap_mode`, `color_balance`, `vignette`, `grain`, `background` (`horizon`, `clouds`, `stars`), `fog` (`density`), `bloom`, `dof` (`focus_actor`/`focus_bone`), `camera_out`, `light_track_out`, `track_space` (`gltf`/`unity`), `codec` (`h264`, `h264_nvenc`, `h264_mf`, `h264_videotoolbox`, `libx264`, `mpeg4`) |
| `edit` | **Multi-shot cutscene editor**: stitch MP4 clips with `xfade` transitions and mix multi-track BGM/SFX audio | `clips` (`video`, `trim`, `fade_in_s`, `fade_out_s`, `transition`), `audio_tracks` (`audio`, `start_s`, `trim`, `volume`, `fade_in_s`, `fade_out_s`, `loop`), `width`, `height`, `fps`, `codec` |
| `compare` | Multi-clip & source-video comparison MP4 with 3D direct reprojection overlay and silhouette diff heatmap | `clips` (`overlay: {video, cameras, panel, alpha, skeleton, diff_silhouette, bg_mode, shadow_suppress}`), `look_preset`, `quality`, `tonemap_mode`, `ssr`, `ssgi`, `chromatic_aberration`, `sharpen`, `codec` |
| `sheet` | 6 fps + phase key-pose contact sheet PNG | `view`, `phases`, `columns`, `appearance`, `look_preset`, `quality`, `tonemap_mode`, `ssr`, `ssgi` |
| `motion-sheet` | **On-demand 2×2 CPU multi-angle trajectory sheet (`[FRONT \| RIGHT / TOP \| ISO]`)** with velocity-colored trails, tick dots, onion-skinning, `Y=0` grid, CoM plumb line, and red warning markers | `model`, `clip`, `output`, `size` (`400..=1024`, default `800`), `fps`, `start_frame`, `end_frame`, `bones`, `onion_frames`, `tick_step`, `floor_y`, `front` |
| `trails` | Long-exposure motion trails + **differential geometry (`arc_metrics`), physics `dynamics`, `suggested_patches`**, per-part accuracy (`parts`), error heatmap & HUD | `markers`, `groups`, `mass_preset`, `density_overrides`, `hitstops`, `impact_frames`, `impact_margin_frames`, `tracks`, `views2d`, `cameras`, `source_frames`, `color_mode` (`time`/`error`), `time_ticks`, `hud`, `timeline` |
| `reference` | Extract key reference frames and PTS timestamps from source video | `video`, `frames`, `columns`, `size` |
| `overlay` | Render 2D keypoint detection overlay contact sheet | `video`, `views2d`, `edges`, `source_size`, `frames`, `min_confidence` |
| `shell` | Shell texturing, diagnostic views and optional GLB export | `model`, `preset`, `renderer`, `export` |
| `sound` | Procedural sound: synthesis, modal impacts, voices, spatial binding to shot tracks, loudness meter | `layers` (`preset`, `source`, `space`), `shots`, `reverbs`, `master` (presets: `formframe tool preset sound`) |

### D. Inspection, Quantitative QA, DAG Batch & Async Jobs (13)
| `op` | Description | Key Options |
|---|---|---|
| `inspect` | Inspect glTF/GLB nodes, bones, **local `twist`/`flexion` axis hints (`limb_axes`)**, **BVH-accelerated `mesh_health` topology/UV diagnostics**, clips, meshes (`compact: true` emits `mesh_health_warnings` only on anomalies) | `model`, `compact` |
| `mesh-qa` | **Renderless modeling & bevel-finish QA (`stage: 1..4`)**: topology/floating islands, un-beveled `razor_edge_ratio` + local AABB spans, boolean `shading_pinch_count`, slivers, cross-section `curvature_spikes`, `detail_hierarchy` shares, UV overlap/density CV (verdict keys and patches only with `stage`, a limit in `thresholds`, or `output_mode: "gate"`) | `model`, `stage` (`1..=4`), `style` (`hard_surface`/`organic`/`stylized`), `razor_angle_deg`, `compact` (`--compact`) |
| `shape-diff` | **Reference image reverse-projection shape & curve diff**: strictly isotropic `auto_align`, `silhouette_iou`, `contour_chamfer_px`, `aspect_ratio_err_pct`, `internal_edge_match`, per-slice `slice_errors` (`width_err_pct`, scale/offset hints) & 4-color `output_overlay` PNG | `model`, `reference` (path or `[{view, image, camera}]`), `auto_align`, `bg_mode`, `axis`, `slices`, `output_overlay`, `compact` (`--compact`) |
| `framing-qa` | Fast renderless (<5ms) cinematic framing & spatial QA: screen coverage, headroom, `out_of_frame_spans` (head/limbs/weapon tips), `mesh_penetration_spans`, **180° Line-of-Action violations**, and actionable `suggested_patches` | `camera`/`camera_keys`/`cuts`, `weapon_tips`, `line_of_action`, `near_clearance`, `camera_out`, `track_space` |
| `sample` | Extract 3D world-space bone positions at specified frames | `clip`, `bones`, `frames`, `fps` |
| `score` | Physics QA + **`arc_metrics` (curvature/kinks/PCA planarity/spacing) + `dynamics` (non-hit `popping_spans`, contact-vs-CoM `drift_spans`, jerk, kinetic chain Δt, momentum follow-through)** + silhouette IoU + `mesh_penetration.external` (no-merge static set/prop node QA) + **executable `clip-edit`/`game-timing` `suggested_patches`** | `config`, `thresholds`, `contacts`, `mesh_penetration`, `markers`, `mass_preset`, `density_overrides`, `hitstops`, `impact_frames`, `impact_margin_frames`, `tracks`, `views2d`, `cameras`, `video`, `silhouette_size`, `bg_mode`, `shadow_suppress` |
| `diff` | Compare up to 15 clips against a baseline (bone rotation, marker trails, timing) | `clips`, `markers`, `fps` |
| `undo` | **Zero-mesh-copy transactional rollback**: restore prior skeleton rest pose & animation channels via `steps` or `checkpoint_id` (`Arc`-shared static meshes + atomic `NaN`/quaternion/cycle guard) | `model`, `steps`, `checkpoint_id`, `output`, `in_place` |
| `batch` | DAG-parallel multi-step pipeline with `@step_id` references, `only_if_pass`, per-step `async`, and SHA-256 caching | `root_dir`, `max_parallel` (`1..=256`), `actions` |
| `job-status` | Query status, elapsed time, and rendered frame progress of an async job | `job_id` |
| `job-wait` | Poll-free wait on one or many async jobs (`any: true` wakes on first completion) | `job_id`, `job_ids`, `any`, `timeout_ms` |
| `job-cancel` | Cancel a running async job and clean up child `ffmpeg` processes & partial outputs | `job_id` |
| `job-list` | List async jobs held by the daemon (scales `1,024..=4,096` records) | `status` |

---

## Feature Highlights

### 1. Universal Game VFX & Multi-Shot Cutscene `edit`
- **`vfx_trails[]`**: Bone-attached ribbon trails (`tip_offset`, `trail_s`) with directional `noise`, alpha-composited `edge_color`, additive HDR core (`intensity` + `bloom`), custom PNG `texture`, and optional event `trigger`.
- **`vfx_particles[]`**: 10 built-in particle primitives — `sparks`, `dust`, `embers`, `rain`, `ring`, **`smoke`** & **`ink_puff`** (procedural FBM alpha-erosion + soft-particle depth fade), `bolt` (branched flickering lightning or straight laser when `jitter`/`branches`/`flicker_hz` = 0), `decal` (planar ground projections & rotating magic circles with optional PNG `texture`), and `mesh` (a 3D model per particle).
- **`ghost_trail[]` & `impact_frames[]`**: Skinned mesh afterimages (`step_frames`, `count`, Fresnel `rim_boost`, tint decay) for fast dashes/slashes, plus screen-space `impact_flash` (`invert` / `bw_silhouette` / `flash`) and radial `shockwave_warp` refractive rings.
- **Motion & Physics Event `trigger` Auto-Binding**: Bind particles, trails, `ghost_trail`, and `impact_frames` to `"on_contact"`, `"on_hitstop"`, `"bone_speed_above"`, or `"at_frames"` instead of manual `t0` timestamps so retiming / Speed-Ramps stay frame-locked automatically (`result.vfx_triggers`). Particles also accept `"on_impact"` for `direct.physics` collisions.
- **Visual Readability Sensor (`result.visual_readability`)**: Measures hero-silhouette boundary `figure_ground_contrast`, `vfx_occlusion_ratio`, and HDR `highlight_clipping_pct` without silently overriding lighting or VFX intensities (adds `status` and `warnings` only when the request gives `readability_thresholds`).
- **`hitstops[]`**: Freeze actor animation and secondary physics during impact frames while particles and camera keep moving.
- **Cutscene `edit`**: Stitch multiple rendered `shot` MP4s with `xfade` transitions (`fadeblack`, `dissolve`, etc.) and multi-track BGM/SFX mixing (`loop`, `volume`, `start_s`, fades).
- **MP4 encoding** on `shot` and `edit` defaults to `"encoding_profile": "quality"`. Use `"encoding_profile": "legacy"` to reproduce earlier video and AAC settings. Byte comparisons require the same encoder, FFmpeg build and inputs. Legacy `shot` uses FFmpeg’s `-shortest`, which can vary the AAC end time between runs even with identical inputs.

### 2. Local HDR Lighting, Procedural Materials, Reflections & AgX Film Grading
- **Parallel Strip Visibility-Buffer Rasterizer**: Zero-overdraw 16-row horizontal strip visibility buffer + range-culled parallel shadow map building across CPU cores (100% deterministic between 1 thread and multi-thread).
- **Zero-Crate OpenGL 4.3/3.3+ GPU Renderer (`--renderer cpu|gpu|auto`)**: Uses dynamic OS FFI (`WGL` via `opengl32.dll` on Windows, `EGL` via `libEGL.so.1`/`libGL.so.1` on Linux, automatic CPU fallback on macOS or headless hosts) with 3-PBO async `glGetBufferSubData` readback, uniform caching, and hardware H.264 (encoder order under [Why FormFrame?](#why-formframe)). Explicit `"cpu"` keeps `0` VRAM usage and CPU determinism; on an RTX 4070 (`540×960` × 120 frames), GPU mode renders standalone high+shadow+bloom+VFX in `1.619s` (`5.52×` vs `8.941s` CPU) and warm-daemon `high`/SSR+SSGI cuts in `0.608s–0.619s` (`3.26×–3.99×` faster, `4.8×–6.1×` less system RAM) at `0.17 / 255` RGB MAE (`0.0000` mask diff).
- `point_lights` & `spot_lights` with bone/actor attachment (`attach_actor`, `attach_bone`), keyframed `light_keys`, perspective/cubemap local shadow maps (`cast_shadows`, `shadow_size`), volumetric light scattering (`scatter`), and linear `tube` lights (`length`, `axis`).
- `material_overrides` matching material/node/mesh names (`*`/`?` wildcards) with UV-free world-space procedural shaders (such as `wood_plank`, `concrete`, `wet_asphalt` (no slab joints), `weathered_metal`, `building_facade` with `wear`/`wetness`/`dado_height`/`secondary_color`; full list: `formframe tool preset shader --json`), `material_overrides[].preset` shorthands (such as `concrete_wet`, `brushed_steel`, `hero_metal`, `rough_stone`; full list: `formframe tool preset material --json`), and HDR `emissive`.

For vertical panes use `{"match":"pane*","shader":"interior_window","bump_scale":0.5,"wear":0.3,"secondary_color":[3,1.4,0.5]}`. This maps a virtual room onto the pane with view-dependent parallax. Cell width is `1/bump_scale` metres. Wear closes the curtains. Explicit `emissive` replaces the pattern. Use `foliage` for leaves. A JSON modeler box accepts `"bevel":"micro"` to round edges by 2% of the shortest side, capped at 5 mm. Imported meshes are unchanged.

With SSGI enabled, cinematic GPU single RGB video reprojects indirect light across consecutive frames, rejecting depth discontinuities and camera cuts. This cache is screen-space only. Check `frame_pacing` for measured throughput.

- Declarative `look_preset` (such as `studio_pbr`, `cinematic_agx`, `cine_golden_hour`, plus NPR presets `ink_wash_drama`, `stylized_cel`, `dark_fantasy_rim`; full list: `formframe tool preset look --json`) expanding to full film/lighting defaults with explicit-field overrides and zero render-loop overhead when unused.
- **Stylized NPR & Atmosphere**: AOV-based variable-width `outline` (distance/light-angle tapering, curvature creases, `dry_brush` & `ink_noise` sumi-e bristles), stylized `cel_ramp` & `ink_wash` ramps, view-dependent `rim_light`, `sss_wrap` subsurface scatter wrap (scene-wide or per-`material_overrides`), color-separated near/mid/far `aerial_fog`, and half-res screen-space `god_rays` — keeping bit-identical pixels across 1-thread and strip-parallel renders.
- **AI Token-Efficiency Suite**: `make-model` / `mesh-qa` `"compact": true`, `inspect` `"compact": true`, `look_preset`, and `material_overrides[].preset`.

### 3. Skeleton-Free Silhouette Mocap & Hybrid 2D Soft Anchors (`silhouette-fit`)
- Extract 3D skeletal motion directly from calibrated multi-view video without any 2D pose detector: 3D Visual Hull IK seeding, 5× incremental subtree rasterization, bilinear background modeling (`bg_mode: "bilinear"`), chroma-aware shadow suppression (`shadow_suppress`), auto joint limits, rotation smoothing, and automatic foot locking (`auto_foot_lock`).
- When `views2d` is supplied, opt-in confidence-weighted 2D keypoint soft anchoring (`keypoint_weight`, `keypoint_confidence_min`) with torso-occlusion boosting + triangulated/ray-projected IK seeding prevents occluded limbs from slipping or flipping left/right without overriding pure silhouette workflows.

### 4. Motion Dynamics, Long-Exposure Differential Geometry & Advisory Patches (`score`, `trails`, `inspect`)
- **Mesh-Volume Mass/Inertia & Presets**: Automatically integrates skinned triangle volumes and rigid attached `assemble` props (with bounding-capsule fallback for open meshes), supporting `mass_preset` (`"unarmed"`, `"light_blade"`, `"heavy_weapon"`, `"quadruped_beast"`) and `density_overrides`.
- **Differential Geometry (`arc_metrics`) & Physical `dynamics`**: Quantifies discrete curvature/torsion kinks (`kink_frames`), PCA best-fit swing planarity (`planarity_rms_m`), spacing ratio (`peak_to_median_spacing`, `uniformity_index`, `robotic_linear`), **non-hit local angular-acceleration popping spans (`popping_spans`)**, **contact-vs-CoM support-polygon drift spans (`drift_spans` using explicit `contact-detect` spans or inferred foot contacts)**, dash lean (`tan θ` vs `a/g`), proximal-to-distal kinetic chain lag (`Δt` ms), and momentum follow-through (`follow_through_ms` vs `expected_follow_through_ms`, `follow_through_ratio`).
- **Reference-Free Creative QA & Actionable Patches (`clip-edit`, `game-timing`)**: Even with **no reference video** (pure `keyposes` or procedural choreography), `score` and `motion_diff` emit copy-ready `clip-edit` (`smooth_spans` with impact protection + `deltas` on the upper-trunk `balance_bone` so planted feet stay locked) and `game-timing` pacing patches instead of no-op placeholders. Intentionally snappy `hitstops` and `impact_frames` (±`impact_margin_frames`) remain automatically exempted from popping/jerk/kink penalties. Every clamp, substitution or ignored field is listed in the response's top-level `adjusted` array (`{field, got, used, why}`).
- **Bone Roll Clarity (`inspect`)**: Both `compact: true` (`key_bones`, `limb_axes`) and full `nodes[].axis_hints` expose local `twist` and `flexion` sign hints (`"+X"`..`"-Z"`).

### 5. Elastic Multi-Core CPU Scheduler, High-Scale Daemon & Resource Controls
- **Elastic CPU Sharing**: A single active job automatically bursts across all configured threads; when `K` concurrent jobs or frames run simultaneously, each job dynamically scales down to its fair share (`total / K`) and yields excess workers mid-pass without starvation or over-subscription.
- `--threads 1..=256|auto` (`FORMFRAME_THREADS`) & `--renders 1..=256|auto` (`FORMFRAME_RENDERS`)
- `--renderer auto|gpu|cpu` (`FORMFRAME_RENDERER`, default `"auto"`): explicitly supplied flags are forwarded by `--auto-start`; `shot.renderer` overrides selection. Results report actual `renderer`, `gpu_device` on GPU, and `renderer_fallback` when applicable.
- `--mem-mb N` (`FORMFRAME_MEM_MB`, at least 256) sets the working memory budget at daemon startup.
- `--cpu-pct 10..=100` (`FORMFRAME_CPU_PCT`, Windows default 80) limits the daemon and its child encoders together. Use 100 to disable the CPU cap. The cap is enforced only on Windows. On macOS and Linux it only sizes the default worker pool, and each job reports a warning; use `--threads` there.
- FORMFRAME_CACHE_TTL_S defaults to zero (no idle expiry). A positive value enables idle eviction of models and GPU assets in seconds. FORMFRAME_CACHE_MB overrides the default retention budget of 25% of physical RAM.
- Parsed models, model parts, motion, rigging, mesh skinning, physics, world generation, sound and media intermediates draw from one RAM budget. An eviction score combines build time, reuse frequency, size and age. GPU residency is trimmed separately under VRAM pressure. The async queue and job receipts have a separate working-memory budget. Check metrics.cache_events for per-request counters and job-list result.cache.shared_budget_bytes, shared_bytes, shared_hits, shared_evictions and shared_saved_us for estimated totals. Legacy per-domain budget fields refer to the same shared ceiling. Do not add them together.
- A batch action with "version":"v2","reuse_from":"v1" can reuse matching single-file shot, sound, edit and clip-edit steps from the same action. Input signatures and product digests are checked before publication under the new version. Multi-file products, extension shots, PNG sequences and UI with implicit assets are excluded.
- Concurrent requests automatically start and share one daemon. Legacy --pipe names and FORMFRAME_PIPE are aliases. Both --standalone and stream submit to this daemon. A standalone client waits for its own async job. Stream clients keep separate saved inputs and retained results, return rows in input order and wait only for their own async submissions on EOF. A client with a different package version, schema, edition or preset pack set uses its own daemon.

### 6. Auto-Rigging, Voxel Geodesic Skinning & Extreme-Angle QA (`rig`)
- **Automatic Skeleton & Consistent Bone Roll**: Extracts symmetry plane and medial axis from static glTF/GLB meshes (with optional 10–15 normalized/world `landmarks`) to construct `retarget`-ready `humanoid`, `quadruped`, or `custom` skeletons with aligned local axes and optional `twist_bones`, exported as standard glTF 2.0 LBS (`skins`, `inverseBindMatrices`, `JOINTS_0`/`WEIGHTS_0`) for Unity/Unreal parity.
- **Voxel Geodesic Binding & Declarative `weight_edit`**: Uses BVH-verified interior voxel 26-neighbor Dijkstra distances to block cross-bleed across narrow inner-thigh/armpit gaps, plus JSON-controlled `isolate_branches`, topology-respecting `falloff_curve` (`sharpen`/`smooth`), and `max_influences: 4` normalization.
- **In-Memory `rig_qa`**: Stress-tests articulated joints at extreme angles (±90°–120°) and 90° twist without modifying the output file, returning a 1-line summary plus `problem_joints` and `suggested_patches` for candy-wrapper collapse, contralateral limb pull, or weight spikes.

### 7. Videoless Keypose Synthesis, Micro-Motion, 120 Hz GLB Physics Baking & Continuous Speed-Ramp
- **Declarative `keyposes` (`clip-edit`)**: Synthesizes full-body clips directly from T-pose/static rigs using 3–5 JSON keyposes (`root_offset`, `root_rot_deg`, `torso_tilt_deg`, `bone_rot_deg`, and limb/weapon-tip `ik` with `tip_offset`) plus non-clamping action curves (`anticipation`, `overshoot`, `settle`, `ease`).
- **Additive Ambient Micro-Motion (`clip-edit`)**: Non-destructive `breathing` (`loop_safe`; chest and belly rise along the body's own front, standing or lying, with the head still), `idle_sway`, and damped `look_at` (`target`/`target_keys`/`target_actor` with neck-leads-head phase lag) layer organically onto any base clip.
- **NeDO cloth in `shot`** uses `"cloth_sway": {"material": "Cloak"}` on a model or actor. Give the garment its own material. Other triangles on the same model supply the moving contact surface. Each panel anchors from skin weights or its upper edge. Configure the [NeDO runtime](CLI.md#nedo-천-시뮬레이션) with `FORMFRAME_NEDO_HOME` or `~/.formframe/nedo-home.txt` before use. The CUDA solver is independent of the renderer. Omit `cloth_sway` to run without it.
- **Wind and gravity** use m/s and m/s² respectively. Cloth gravity defaults to 9.81. `"WindMode": "relative_air"` uses wind minus animated vertex velocity. Omit `SkirtDrag` in that mode. Remove the former skirt, sleeve and twist spring controls, including `SleeveSag` and `YawRateMax`. See `formframe tool describe --op shot --fields actors.cloth_sway --json` for all current fields.
- **120 Hz `bake_physics` in `clip-edit`** writes glTF bone keys from spring chains and NeDO cloth. Cloth keys approximate the simulated surface on secondary bones. If auto-detection finds none, set `skirt_bones`, `sleeve_l_bones` or `sleeve_r_bones` under `bake_physics`. Check `result.physics_baked.cloth_backend` for `"nedo"` and `cloth_bones` for the number of target bones. Use `shot` for full vertex deformation.
- **Continuous Speed-Ramp (`shot.time_scale_keys`)**: Closed-form analytic time-warping (`1.0x -> 0.15x -> 1.25x` alongside `hitstops`) keeps skeletal animation, 120 Hz physics, VFX trails/particles, and camera keyframes synchronized on a single deterministic simulation timeline.

### 8. Deformation-Loop Retopology, Sliver Purification & Mesh/UV Health QA (`retopo`, `inspect`)
- **Deformation Loop Alignment & Hard-Surface Creases (`retopo`)**: `align_joint_loops` biases `skin_aware` QEM to preserve circumferential bending rings around articulated joints under large flexion, while `crease_angle_deg` protects sharp dihedral edges and splits normals cleanly for distortion-free `bake-maps` tangent normals.
- **Deterministic Sliver Purification (`purify_slivers`, `edge_flip_iters`)**: Post-QEM Delaunay max-min-angle Edge-Flips paired with alternating Taubin ($\lambda / \mu$) smoothing + closed-mesh signed-volume restoration eliminate high-aspect needle triangles while strictly locking UV seams, creases, boundaries, non-manifold edges, and skinning weights.
- **BVH Mesh & UV Health Sensor (`inspect`, `retopo`)**: Quantifies non-manifold edges/vertices, open boundary loops, BVH-accelerated 3D triangle self-intersections, degenerate/bad-aspect triangles (`aspect > 10`), min-angle percentiles, Sander $L^2$/area UV stretch, and 2D-BVH UV island overlap (`mesh_health_before`, `mesh_health`, and warning-only `mesh_health_warnings` in `inspect` `compact: true`).

### 9. AI Motion Self-Correction Loop (`undo`, `motion_diff`, `motion-sheet`)
- **Zero-Mesh-Copy Transactions & `undo`**: Every mutating motion operation (`clip-edit`, `retarget`, `align`, `root-motion`, `silhouette-fit`) records a lightweight rest-pose + animation-channel delta snapshot (`checkpoint_id`) without duplicating static meshes/textures, guards exports (including `rig`) against `NaN`/non-unit quaternions/bone cycles, and restores cleanly via `op: "undo"`.
- **Character-Relative `motion_diff`**: Motion edits return a compact world-basis summary (`fwd`/`right`/`up` deltas, arc length, peak velocity/acc/jerk for up to 6 key bones) plus non-blocking advisory warnings (`ground_penetration`, `foot_sliding`, `balance_instability`, `self_collision_or_hyperextension`).
- **On-Demand 2×2 `motion-sheet`**: Renders `[FRONT | RIGHT / TOP | ISO]` in a single fast CPU PNG (`800×800` default) with velocity-graded motion trails, frame tick dots, past/hero/future onion-skinning, `Y=0` floor grid, CoM plumb marker, and red anomaly rings.

### 10. High-Poly Edge Polishing, Curvature/Cavity Baking & 5-Stage Master Modeling Gate (`mesh-polish`, `bake-maps`, `mesh-qa`, `shape-diff`)
- **Pure-Rust Edge Polish & Parting Grooves (`mesh-polish`)**: Eliminates raw 90° CSG programmer-art edges via planar-preserving `edge_bevel` (rational circular bevel arcs + dual-zipper sliver-free triangulation + weighted split normals) and narrow-band BVH/morphological `sdf_fillet` (Surface Nets + volume-preserving Taubin smoothing). Wildcard `part_rules` enforce primary/secondary/`preserve_sharp` hierarchies, while `grooves` (`plane_ring`, `collar_groove`, `line_groove`) conformally engrave 3D parting lines.
- **High-to-Low Curvature/Cavity & Deterministic `edge_wear` (`bake-maps`)**: Bakes signed high-poly `"curvature"` (`128` neutral, `> 128` convex bevel, `< 128` concave crevice) and short-range raycast `"cavity"` alongside `base_color`, `normal`, and `ao` (`1-thread` vs `N-thread` bit-identical SHA-256), and optionally composites convex highlights + crevice darkening + glTF `metallicRoughnessTexture` directly into the baked low-poly GLB.
- **Built-In 5-Stage Closed-Loop Workflow (`x-workflows.master_modeling`)**: Served in `formframe tool describe --json` and demonstrated end-to-end in [`examples/master-modeling-polish-batch.json`](../examples/master-modeling-polish-batch.json) (`make-model` → `mesh-polish` → `mesh-qa` Stage 3 → `retopo` → `bake-maps` → `mesh-qa` Stage 4 → `modeling_catchlight`/`zebra`/`curvature` + `cinematic_agx`/`ink_wash_drama` shots).

### 11. Single-Command Shell Texturing & Visual Diagnostics (`shell`)
Single CLI/JSON call computing vertex growth masks, rendering a 2×2 diagnostic grid (`shell_diagnostic_grid.png`) via one instanced OpenGL draw call per view (`0..layers`, deterministic CPU fallback), reporting Advisory Metrics (no Pass/Fail gate), and optionally exporting `.glb`:

```powershell
# Fast explore + exclude eye material + export engine-ready GLB (default, preserves rigging & animations)
.\target\release\formframe.exe shell creature.glb --preset fur --fast --exclude-materials eye --export creature_shell.glb --standalone --cpu-pct 100 --json

# Hero preview + static baked submesh GLB for standalone viewers
.\target\release\formframe.exe shell prop.glb --preset moss --hero --taper 0.5 --export prop_moss.glb --export-mode baked-submesh --max-baked-triangles 150000 --renderer gpu --standalone --cpu-pct 100 --json
```

- **Physical Parameters (`--preset fur|rug|moss|custom` sets soft defaults; all overridable)**: `layers` (shell slices; `fast=12`, `hero=48`), `length` (world extrusion), `density` (strands per unit), `clump` (`0..1` macro-tuft gathering), `taper` (`0..0.99` root-to-tip narrowing), `curl` (helical strand twist), `flow` / `gravity` (`[x,y,z]` directional comb & droop), `ao` (`0..0.98` root darkening). Masking: `up_min` (`-1..1`), `curvature_weight` (`0..1`, `crevice|edge|both`), `exclude_materials`, `exclude_groups`, `exclude_boxes`.
- **2×2 `shell_diagnostic_grid.png` Reading Guide**: **1) `3/4 OVERVIEW`** → check silhouette bloat & `silhouette_expansion_ratio` (tune `length` / `gravity`); **2) `TOP / DENSITY`** → check bald spots & tufts (tune `density` / `clump` / `taper`); **3) `GRAZING / LAYERS`** → check layer stepping/"시루떡" (`layer_step_px_est >= 1.5`, raise `layers` or reduce `length`); **4) `MASK & FLOW`** → verify excluded zones (`eye`, `claw`) stay dark slate and active heatmap follows flow stripes.
- **Export Modes (`--export`)**: `engine-ready` (default; keeps topology, skeleton, weights & animations intact, appends `VEC4 _SHELL_MASK` + `asset.extras.formframe_shell` + `<stem>.shell.json`), `baked-submesh` (extracts active triangles only, stacks shells with embedded procedural RGBA `MASK` material, enforces `--max-baked-triangles` cap/warning).
- **Dynamic Moving Fur in `shot` (`--renderer gpu`)**: Passing an `engine-ready` `.glb` directly into `shot` automatically runs GPU-instanced shells with a 120Hz 2nd-order spring-damper motion inertia solver + spatially coherent wind gusts (tunable via `shell_dynamics`: `wind`, `wind_gust`, `wind_freq`, `stiffness_hz`, `damping`, `inertia_scale`, `ang_inertia_scale`, `material_tint`).

---

### 12. Character Acting, Locomotion, Contacts & Flight (schema fields)

These shot and clip-edit fields have no section of their own above. `formframe tool describe --op <op> --fields <path> --json` prints each one in full.

- **`shot.script`** — lines (`say`) and verbs (`do`: look, turn_to, point, beckon, wave_off, shout, startle, recoil, nod, shake, reach, take, give, throw, hold, approach) animated on the actors as an additive layer. `result.acting` reports items, gaze, throws and contacts. Templates: `dialogue_scene`, `physics_throw`.
- **`shot.actors[].gaze`** — eyes, head and chest follow each script target change. On for every scripted actor; not with `look_at`.
- **`shot.actors[].locomotion`, `clip-edit.locomotion`** — `moves[].do`: walk, trot, run, gallop, move, turn, stop, hold, lunge, pounce, act. `result.locomotion_report` lists limits, foot slide and reach deficits. Template: `gait_shot`.
- **`shot.actors[].seat`** — sit at a named seat's top centre, or at `point` for a chair with a backrest.
- **`shot.character_contacts`** — contact, reach, grip, limit and self-hit solver. Automatic with script, staging, seat or locomotion; plain clips need `true`.
- **`clip-edit.reach_ik`** — `mode` `hand_to_prop` moves the arm to the goal, `prop_to_hand` moves the prop to the hand.
- **`score.grip_checks`** — hand-to-prop distance and angle checks per frame; failures add grip issues. Off unless listed.
- **`shot.physical_material`, `shot.actors[].physical_material`** — approximate friction and restitution presets for `direct.physics`.
- **`shot.actors[].flight_6dof`, `clip-edit.solve_6dof`** — 6-DOF flight and orbit integration for a whole actor or one bone (default root).

## Build & Test

```powershell
cargo fmt --all -- --check
cargo clippy --all-targets --offline -- -D warnings
cargo test --offline --release
cargo build --release --offline
```

After building from source, run `.\target\release\formframe.exe` on Windows or `./target/release/formframe` on macOS and Linux.

GPU tests return early on a host without a hardware OpenGL GPU and print `SKIPPED without GPU`, so a CPU-only run passes them. On a GPU machine, set `FORMFRAME_REQUIRE_GPU=1` before `cargo test` to turn those skips into failures.

For module boundaries, the cross-platform compatibility matrix, and design proposals, see [docs/ARCHITECTURE.md](ARCHITECTURE.md).

---

## License & Third-Party Notices

- **FormFrame** is dual-licensed under the [GNU Affero General Public License v3.0 or later (`AGPL-3.0-or-later`)](../LICENSE) (including Section 13 remote network/SaaS source-code disclosure) and a [Commercial License](../LICENSE-COMMERCIAL.md).
- **Generated Outputs (Indie Games & Commercial Media)**: Assets and media generated by FormFrame (3D meshes/GLB, baked textures, rendered images/videos, motion & camera tracks) are **not** subject to AGPL-3.0 and may be freely used in closed-source commercial games (Steam, mobile, console) and commercial videos.
- **Local CLI / Local IPC Boundary**: Invoking an unmodified `formframe` binary locally as a separate CLI subprocess or over local JSON IPC (without linking the crate, redistributing the binary, or exposing it over a network/SaaS) does not extend AGPL-3.0 to the calling script/tool, whereas linking/embedding, redistributing, or operating a network/SaaS backend falls under AGPL-3.0 (including Section 13) or the [Commercial License](../LICENSE-COMMERCIAL.md).
- For proprietary SaaS/cloud deployments, closed-source product embedding, or OEM redistribution without AGPL-3.0 obligations, see [LICENSE-COMMERCIAL.md](../LICENSE-COMMERCIAL.md) or contact `skue1004@gmail.com`.
- **Earlier versions**: commits up to the `v0.2.0` tag were published under MIT, and a short span after them under GPL-3.0-or-later; each keeps the license it was published with. See [Prior Versions](../LICENSE-COMMERCIAL.md#prior-versions).
- External pull requests require agreeing to the Contributor License Agreement in [CLA.md](../CLA.md).
