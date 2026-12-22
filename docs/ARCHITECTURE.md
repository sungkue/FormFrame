# FormFrame Architecture, Cross-Platform Matrix & Refactoring Roadmap

> Pure Rust (0 external `crates.io` crates; in-tree zero-dep `mjcore`, default auto: OpenGL GPU first, CPU fallback) — Windows x64, macOS (Apple Silicon & Intel), Linux.

---

## 1. Documentation Map

| Document | Audience | Scope |
|---|---|---|
| [README.md](../README.md) | Humans (English) | Landing overview, free Core vs paid Pro comparison, install, `formframe init` setup, quick try-it |
| [README.ko.md](../README.ko.md) | Humans (한국어) | 개요, 무료 Core / 유료 Pro 비교, 설치, `formframe init` 연동, 바로 써보기 |
| [docs/REFERENCE.md](REFERENCE.md) | Humans & AI (English) | Full 42-op / 6-domain technical reference (grouped 6+12+11+13), feature highlights, build & test, licensing |
| [docs/REFERENCE.ko.md](REFERENCE.ko.md) | Humans & AI (한국어) | 전체 42개 op / 6개 도메인 기술 참조(분류표 6+12+11+13), 기능 상세, 빌드·테스트, 라이선스 |
| [docs/GUIDE.md](GUIDE.md) | CLI Users & AI Agents | Embedded CLI guide (`formframe guide [TOPIC]`), first job, photoreal setup, `make-model` environment/tree/grass guides, native `layout: "rules"` |
| [docs/CLI.md](CLI.md) | CLI Users & AI Agents | CLI flags, `--prefer`/`--override`, cache usage, NeDO cloth setup, environment variables |
| [docs/GENERATORS.md](GENERATORS.md) | Job authors | `make-model` generators for trees, grass, rocks, cars, houses and streets |
| [docs/SURFACE_MATERIALS.md](SURFACE_MATERIALS.md) | Job authors | Surface modifiers and photo materials for `.mm` scripts |
| [docs/SURFACE_RAIN.md](SURFACE_RAIN.md) | Job authors | `shot.surface_rain` |
| [docs/FLUID_25D.md](FLUID_25D.md) | Job authors | Height-resolved fog and smoke with `shot.vfx_fluid_2d` |
| [pathtrace/README.md](../pathtrace/README.md) | Job authors & Maintainers | Optional photoreal Path runtime: workflow, builds, movie output, limits |
| [AGENTS.md](../AGENTS.md) | AI Agents | First-task router (photoreal setup order, goal-to-op table, dry-run/recommendation rules, pointers to `CLI.md`/`GUIDE.md`; `CLAUDE.md` delegates via `@AGENTS.md`) |
| [docs/ARCHITECTURE.md](ARCHITECTURE.md) | Maintainers & Contributors | Module boundaries, cross-platform matrix, structure audit, staged refactoring and expansion design |
| [측정 사전](measurements.md) | AI operators (한국어) | 결과 경로, 측정 조건과 단위, 누락 사유, 보존된 결과 조회 및 대조 사례 |
| [CONTRIBUTING.md](../CONTRIBUTING.md) | Contributors | Zero external `crates.io` crates & clean-room code purity rules, verification workflow, CLA requirement |
| [THIRD_PARTY_NOTICES.md](../THIRD_PARTY_NOTICES.md) | Licensing / Packaging | `AGPL-3.0-or-later` / Commercial dual-license core, zero external `crates.io` deps, in-tree `mjcore` MIT & CC0/CC-BY-4.0 asset credits, and subprocess isolation (FFmpeg, optional Instant Meshes, NeDO, `pathtrace`) |
| [LICENSE](../LICENSE) | All Users | GNU Affero General Public License v3.0 or later (`AGPL-3.0-or-later`) full text |
| [LICENSE-COMMERCIAL.md](../LICENSE-COMMERCIAL.md) | Commercial / Studio / SaaS | Commercial dual-license terms, SaaS/OEM exemption, generated-output freedom & GPL-free packaging (no bundled third-party binaries) |
| [CLA.md](../CLA.md) | External Contributors | Contributor License Agreement (`AGPL-3.0-or-later` + Commercial dual-licensing rights) |
| [job.schema.json](../job.schema.json) | CLI / JSON Contract | Machine-readable schema (`formframe tool describe --json`) |
| [CHANGELOG.md](../CHANGELOG.md) | All Users | Release history |
| `formframe tool domain <id> --json` | Job authors | Operations, inputs and workflows by domain |
| `formframe tool template shot --minimal --script`, `formframe make-model spec` | Job authors | Job examples and procedural geometry syntax |
| `formframe tool index --op shot --with-result --json` | Job authors | Input names and possible result keys |
| `formframe tool describe --op shot --fields renderer --json` | Job authors | Renderer selection and fallback |
| `formframe tool describe --op shot --fields readability_report,frames_report --json` | Job authors | Visibility and frame measurements |
| `examples/*.json`, `profiles/*.json` | Users / CI | Runnable batch examples (CI dry-runs two and runs the quickstart); humanoid rig and QA profiles, default thresholds embedded by `src/quality.rs` |

---

## 2. Module Map & Responsibility Boundaries

### A. Entry, Validation & Orchestration
- `src/main.rs` — Public binary entrypoint calling `run_cli_with_extensions(None)`.
- `src/bin/ff-path.rs` + `src/pt_export.rs`, `src/pt_export/{foliage,terrain}.rs` — Optional `pathtrace` exporter binary (`ff-path job.json scene.fft [--time S | --times-file TIMES.json]`, `--inspect`, `--sky`, `--dof`) feeding the isolated photoreal runtime. `pt_export.rs` also locates that runtime and runs `formframe path`.
- `src/lib.rs` — Crate root: module list, public re-exports and the shared `R` / `fail` / `read_json` helpers.
- `src/cli.rs` — CLI argument parsing and subcommands, `run_cli_with_extensions` / `run_cli_with_registry`.
  - `src/cli/{beat_review,camera_motion,frame_cache,reel,region,screening,stream,vfx_review}.rs` — `stream`, `--frame-cache` and the review reports.
- `src/guide.rs` — `formframe guide`: splits the embedded documents into topics.
- `src/job_script.rs` — Python-like job script evaluated to the same request as JSON.
- `src/preset_pack.rs` — Look and material packs from `FORMFRAME_PRESETS_DIR`.
- `src/recommend.rs`, `src/recommend/{media,model,physics,pro}.rs`, `src/cost.rs` — `--prefer` choices, the `quality_gap` note and cost estimates.
- `src/output.rs` — Atomic output writer `Output` (temporary file, then rename).
- `src/ext.rs` — Static extension registry and operation, scene, physics, rendering, gate and CLI hook traits.
- `src/gate.rs` — Compact bounded gate reports and issue formatting.
- `src/discovery.rs` — Discovery, search and templates. The effective catalog combines built-ins with registered extensions. `tool template list --json` lists the embedded [workflows](../src/templates/workflows.json).
- `src/autotune.rs`, `src/probe.rs`, `src/explore.rs`, `src/override_merge.rs`, `src/shader_contract.rs`, `src/contract_types.rs` — `shot` CLI layer: `--override` fragments over a read-only scene, `--scope` outputs, `--final`, `--out-patch`, `--allow`, the `explore` sweep sheet with `--pick-cell`; first-frame probe numbers (codes only for limits the request gives in `probe_thresholds`), GLSL uniform reflection and shader check, and the contract types they share.
- `src/tx.rs` — Motion-edit checkpoints (`DeltaSnapshot`, `TxStore`) and `undo`.
- `src/json.rs`, `src/math.rs`, `src/image.rs`, `src/tracks.rs`, `src/timeline.rs`, `src/color.rs`, `src/keys.rs` — Core value types: JSON `J`, vectors/quaternions/matrices, RGB image and PNG writer, 2D/3D track tables (`.npy`), time maps and easing, RGB field parsing, keyframe rules.
- `src/spec/` (`mod.rs`, `modeling.rs`, `rigging.rs`, `motion.rs`, `lookdev.rs`, `cinematic.rs`, `pipeline.rs`, `shared.rs`, `capability.rs`, `docs.rs`) — Forward single source of truth (SSOT) for all 42 built-in operations, 6 domains, presets, and `SchemaSpec` definitions. Emits `job.schema.json` losslessly (`emit_job_schema` / `emit_job_schema_pretty`) and verifies/syncs `AGENTS.md`, `docs/REFERENCE.md`, `docs/ARCHITECTURE.md`, and `job.schema.json` via `docs::check_docs_sync` and `docs::sync_docs_and_schema` (enforced by `tests/p1_doc_drift_gate.rs`).
- `src/ops.rs` — Thin dispatch/lookup shim over `crate::spec::OPS` (`ops::lookup` resolves a name to a built-in `OpSpec` row or a registered extension op for dispatch, validation, discovery, and batch planning), plus top-level path fields and manifest relative-path resolution.
- `src/validate.rs` + `src/bind.rs` — Precompiled zero-parse schema-driven request validation (`additionalProperties: false` directly from `src/spec/` without parsing `job.schema.json` at runtime) and preflight input checks / typed binding helpers.
- [Server](../src/server.rs) handles shared IPC, concurrent jobs, per-path model loading and LRU eviction. Idle expiry is opt-in. The startup lock only covers cold starts.
- `src/pal/autostart.rs` — Detached daemon spawning + readiness synchronization (`CreateProcessW` + Win32 Event on Windows; `setsid` + marker file on Unix/macOS).
- `src/jobs.rs` — Non-blocking async job queue, `job-wait` (`any: true`), cancellation cleanup, bounded history (`1,024..=4,096`).
- `src/batch.rs` + `src/batch/{sha256,revision,mograph}.rs` — DAG-parallel batch execution, `@step_id` substitution, `only_if_pass`, atomic receipts, zero-dep pure-Rust NIST SHA-256 content hashing, reuse of batch-owned products and shot report folding.

### B. Procedural Modeling, Mesh Processing & Assembly
- `src/modeler/` — Built-in `make-model` procedural modeler: `.mm` script interpreter, CSG booleans, built-in generators (`tree`, `grass`, `rock`, `car`, `house`, `korean_house`, `street`), automatic UV atlas packing, embedded surface/foliage credits (`src/modeler/surfaces/SOURCES.md`), and 4-view preview PNG (`formframe make-model spec`).
- `src/mjcore/` — In-tree interpreter shared with the standalone harness in `mjcore/` (`AGPL-3.0-or-later`, MIT MarkovJunior attribution in `src/mjcore/LICENSE-MarkovJunior`) powering native `layout: "rules"` spatial rules.
- `unity-korean/` — Separate `cdylib` crate exposing the Korean building generator (`src/modeler/korean*.rs`) to Unity.
- `src/model.rs`, `src/model/motion_cache.rs`, `src/buffers.rs`, `src/surface.rs`, `src/assemble.rs` — glTF 2.0 / GLB loader & packer, decoded animation channel cache, BVH/surface helpers, rigid bone attachment, and weight-transfer apparel skinning.
- `src/inspect.rs` — `inspect` reporting on a `Model` (full, lightweight, compact and header-only fast path), including the rig map and mesh health summaries.
- `src/img_decode.rs` — Image decoding for glTF textures, including JPEG.
- `src/mesh_bvh.rs` — BVH geometry and deformed-mesh collision queries.
- `src/mesh_simplify.rs` — QEM mesh simplification and cache optimization.
- `src/retopo.rs`, `src/bake.rs` — Skin-aware QEM decimation, optional external `instant_meshes` remesh (OBJ round trip, shared UV atlas), multithreaded normal/AO/albedo baking.
- `src/mesh_polish.rs`, `src/mesh_qa.rs`, `src/mesh_health.rs`, `src/shape_diff.rs` — Bevel and groove polish, 5-stage modeling QA, sliver/volume health metrics, silhouette shape diff.
- `src/body.rs` — Shared body resolver: body plan, roles, limb chains and mirror pairs of a rig.
- `src/rig.rs`, `src/autorig/*` — Humanoid rig-map inference (Mixamo/Unity/Unreal bone names) and auto-rigging: skeleton generation, voxel-geodesic skin binding, weight edits, rig QA.

### C. Rendering, Lighting, Materials, VFX & Post-Processing
- `src/shot.rs` — The `shot::execute` entrypoint coordinates scene, simulation and rendering stages. This module also contains the CPU rasterizer and prepares GPU inputs.
  - `src/shot/{scene,world,output_plan,renderer,simulate,views,frames,report}.rs` — `Scene::load` prepares the actors, terrain, film and memory budget. `World::animate` evaluates timing, IK and triggers. `OutputPlan::check` checks paths and limits for stills, sequences and video. A render then selects the device and codec and prepares extension passes. Both renders and dry runs parse the camera rig, simulate VFX and evaluate tracks, subject and lighting before `Views::shoot`. A dry run can return trajectory and sensor data here. A render continues to `frames::render` for CPU or GPU rendering, encoding and publication, then `report::report` for result JSON.
  - `src/shot/camera.rs` — Camera evaluation (`perspective` / `ortho`), `camera` / `camera_keys` / `shake` / `follow_actor`, `tracks_only`, and glTF/Unity camera + light track export.
  - `src/shot/{camera_moves,sensors,facts,meter}.rs` — Auto framing and `camera.move`, `frames_report` measurements, `facts_out` and auto exposure.
  - `src/shot/{clock,frame_ir,mat_eval,skin}.rs` — Actor and world clocks, the per-frame `FrameIR` both renderers read, material precedence and placed vertices.
  - `src/shot/{direct,direct_dynamics,direct_support,direct_lut,coupled,physics_link}.rs` — `shot.direct` controls and physics, extension physics coupling and `physics_link` events.
  - `src/shot/screen_fx.rs` — HDR mip chain, screen-space GI (`ssgi`), screen-space reflections (`ssr`), and volumetric local light scattering (`add_volumetric_scatter`).
- `src/film.rs` — Post-processing & grading (`ssaa`, SSAO, contact shadows, AgX/ACES/Hable tonemapping, `lens` anamorphic chain & depth-aware `motion_blur`, bloom, DoF, `color_balance`, `vignette`, `grain`, `chromatic_aberration`, `sharpen`, exponential `fog`):
  - `src/film/presets.rs` and [look presets](../src/film/look_presets.json) — Fill omitted fields, with `shot_defaults` limited to `shot`. List the active names with `tool preset look --json`.
  - `src/film/sky.rs` & `src/film/atmosphere.rs` — Procedural sky, Kasten-Young physical sun transmittance, GPU `64³` Perlin-Worley 3D cloud texture + baked volumetric cloud buffer (`1024×512`, sized from the output with `render_profile: "cinematic"`), cloud ground shadows, and CPU fallback.
  - `src/film/auto.rs`, `src/film/hdri.rs`, `src/film/combustion.rs`, `src/film/atmosphere_pt_sky.rs` — `shot.auto` look choices, Radiance HDRI panoramas, `vfx_combustion` settings and the physical sky baked for the path tracer.
- `src/screen_shader.rs` — `screen_shaders` parsing and built-in passes from `src/gpu/screen/`.
- `src/environment.rs`, `src/environment/{erosion,forest,landscape}.rs` — Log-polar procedural `terrain` heightfield builder with baked long-range sun shadows, and seeded `instances` scatter/transform loader.
- `src/shell.rs` — Shell texture diagnostics, exports and renderer selection.
- `src/gpu/mod.rs` — GPU backend selection and capabilities.
- `src/pal/wgl.rs` — Windows OpenGL context and capability probing.
- `src/pal/egl.rs` — Linux EGL context and capability probing.
- `src/pal/stub.rs` — Unsupported-platform GPU backend.
- `src/gpu/pipeline.rs` — OpenGL rendering pipeline and resources; `render_frame_inner` builds one `FrameCtx` per frame and calls the passes in order.
- `src/gpu/pipeline_{lighting,geometry,overlay,post,readback}.rs` — One function per render pass: shadow and local-light setup, backdrop / opaque / blend geometry, extension, fluid, ghost and VFX overlays, resolve and post chain, PBO readback.
- `src/gpu/pipeline_{bounce,combustion,rain,timers}.rs` — Offscreen bounce light, the combustion solver, the rain shelter map and GPU pass timings.
- `src/gpu/shaders.rs` — OpenGL shader sources.
- `src/pal/gl.rs` — OpenGL types, constants and dynamically loaded functions.
- `src/gpu/shell.rs` — GPU shell rendering.
- `src/gpu/resident_cache.rs`, `src/gpu/shader_cache.rs`, `src/gpu/volumetric_upscale.rs` — GPU asset residency, GLSL program caching and depth-aware volumetric upsampling.
- `src/shot_beats.rs`, `src/shot_world.rs`, `src/shot/frame_probe.rs` — Actor beat timelines (IK and look goals), world continuity (material keys, proximity triggers, state in/out), `probe_json` per-frame JSONL diagnostics and the first-frame `result.probe` verdict (`intent_allow` exempts codes).
- `src/framing.rs`, `src/readability.rs`, `src/motion_sheet.rs` — Render-free framing QA, per-frame VFX readability, motion contact sheets.
- `src/fluid2d.rs`, `src/fluid2d/*`, `src/video.rs` — 2D fluid sheets and [height-resolved fog](FLUID_25D.md) for VFX, with optional OpenGL 4.3 compute; FFmpeg video decode for references and silhouette masks.
- `src/noise/mod.rs` — Composable deterministic noise API and GLSL export.
- `src/noise/primitives.rs` — Noise primitives and cellular functions.
- `src/noise/noise.glsl` — GLSL noise functions matching CPU hashing.
- `src/noise/tests.rs` — Noise property checks.
- `src/material.rs` and `src/material/{procedural,optics}.rs` — glTF PBR sampling, procedural shaders, optical materials and [material presets](../src/material/material_presets.json).
- `src/render_types.rs` and `src/render_types/{lighting,view}.rs` — Camera projection and calibration, shared view types, directional and local lights, environment and style.
- `src/shadow.rs`, `src/render.rs`, `src/edit.rs`, `src/vfx.rs`, `src/text.rs`, `src/audio.rs` — Perspective & cubemap shadow maps, review sheets (`start`/`compare`/`sheet`), `xfade` cutscene `edit`, ribbon trails/particles/hitstops, OS glyph rasterizer, WAV/BGM beat detector.
- `src/vfx/{kicks,lights,sort,trail}.rs`, `src/vfx_presets.rs`, `src/vfx_physics.rs` — Camera kicks, emitter lights, draw order and particle trails; `vfx_effects` expansion; shared VFX math for both renderers.
- `src/ui/` — `shot.ui` text, subtitles, cards and motion graphics (`mograph*.rs`).

### D. Motion Capture, Calibration & Quantitative QA
- `src/acting/`, `src/staging.rs`, `src/coverage.rs` — Shot-level `script` acting (verbs, speech, gaze, contacts, props in hand), relative actor placement and coverage cameras.
- `src/locomotion/` — Planted walk, trot, run and gallop with planned footholds.
- `src/nedo.rs`, `src/physics/nedo.rs` — Bridge to the optional NeDO cloth worker (`tools/nedo_*.py`).
- `src/sample.rs` — `sample` joint measurements.
- `src/silhouette/*`, `src/multiview.rs`, `src/kinematics.rs`, `src/motion.rs`, `src/clip_edit.rs`, `src/clip_edit/*`, `src/physics.rs`, `src/constraints.rs`, `src/stages.rs`, `src/quality.rs`, `src/reference.rs`, `src/trails.rs`, `src/observation.rs`, `src/landmarks.rs` — Multi-view triangulation, silhouette fitting (`from_video` + 3D Visual Hull), secondary spring/cloth physics, motion editing, and quantitative QA scoring.

- `src/quality/score_{input,scan,report}.rs` — The stages of `score`: request and threshold setup, the pose and geometry scans, and detail, issue and report assembly. `score_with_loader` in `quality.rs` wires them and rates the metrics. `src/quality/{analyzers,diagnostics,exemptions}.rs` hold the analyzers, issue diagnostics and QA exemptions.
- `src/grip_qa.rs` — Grip contact and penetration QA.
- `src/reach.rs` — Analytical arm reach, prop locking and grip poses.
- `src/anim_layers.rs` — Animation additive layers and transitions.
- `src/dynamics/solver6dof.rs` — Six-degree-of-freedom motion solver.
- `src/dynamics/{mod,mass,kinetics,arc,flight_trajectory}.rs` — Mass model, kinetic-chain/jerk/COM analysis, trajectory arcs, in-memory 6-DOF flight integrator.
- `src/pose_synth.rs`, `src/micro_motion.rs`, `src/motion_diff.rs`, `src/take.rs` — Video-free key-pose synthesis, breathing/sway/look-at layers, before/after motion diff, clip and comparison-rig sampling.

### Open-Core and renderer selection

A separate binary depends on the public `formframe` library, fills `ExtensionRegistry`, and calls `run_cli_with_extensions(Some(registry))`. Hooks participate in the same CLI and pipe protocol; an empty registry behaves like the public `None` entrypoint. `run_cli_with_registry` is a compatibility alias.

[BackendCaps and RenderExecutionMeta](../src/backend_caps.rs) describe device capabilities and write the backend fields for `shot` and `shell`. These are internal types. The default `auto` probes OpenGL. A [GPU lease](../src/gpu/mod.rs) serializes GPU shots. The [renderer selector](../src/shot/renderer.rs) controls how long a job waits and when it falls back to CPU. Explicit `gpu`, `custom_shader`, `screen_shaders`, `hdri`, `vfx_combustion`, `planar_reflection` and `point_lights.glow` require a usable GPU. A `shot` records `renderer_fallback` when applicable. Inspect `formframe tool describe --op shot --fields renderer --json`.

#### Extension boundaries

**Zone A** exposes Rust hooks through `formframe::ext`. Compare `formframe::EXT_API_VERSION` (1) at build time. This version describes the source API. Rust dynamic-library ABI compatibility is outside its scope. Registered operators appear in `tool index --json`, including operators in extension-defined domains.

**Zone B** runs optional tools in separate processes. Set paths in the environment that starts the daemon. A running daemon retains its launch environment. Check the JSON error and hint for setup or compatibility failures.

| Worker | Configuration |
| --- | --- |
| FFmpeg / FFprobe | `FORMFRAME_FFMPEG` and `FORMFRAME_FFPROBE` select executables. Otherwise `PATH` is searched. The probe override takes priority over the sibling lookup. Check both with `-version`. |
| Path tracing | `FORMFRAME_PATH_DIR` selects the worker directory, by default `pathtrace` beside the executable. Check `formframe path --runtime`. |
| NeDO | `FORMFRAME_NEDO_HOME` selects the NeDO installation with its Python environment, then the path saved in `~/.formframe/nedo-home.txt`. |
| Instant Meshes | Job `tool_path` takes priority over `FORMFRAME_INSTANT_MESHES`, then `<root>/tools/instant_meshes/Instant Meshes[.exe]`. |

**Zone C** loads data without recompiling. Set `FORMFRAME_PRESETS_DIR` to a directory containing regular JSON files (up to 4 MiB each). A relative path resolves from the caller's working directory. Files are read in filename order, once per process, without descending into subdirectories or following symlinks. For example, save this as `studio.json`.

```json
{
  "look_preset": {
    "warm_studio": {"description": "Bright studio", "defaults": {"exposure": 1.25, "lighting": "studio"}}
  },
  "material_preset": {
    "brushed_metal": {"fields": {"metallic": 0.9, "roughness": 0.35}}
  }
}
```

Inspect with `formframe tool preset look warm_studio --json` and `formframe tool preset material brushed_metal --json`. Use `"look_preset":"warm_studio"` and `"material_overrides":[{"match":"*","preset":"brushed_metal"}]` in a shot. Explicit job values win. Either family may be omitted. Names must be unique within their family, including built-ins, with 1 to 96 ASCII letters, digits, underscores or hyphens. The optional description is text. The [field allowlist](../src/preset_pack.rs) limits packs to declarative film and material parameters, including built-in shader names. The compiled shot and material schemas validate the values. Scripts, shader source, job inputs and recursive preset references are excluded. An invalid file rejects the whole pack.

Start a new CLI process after editing files. The merged pack content participates in daemon identity. Batch and frame reuse hash referenced definitions in sorted order with SHA-256. Whitespace, JSON object key order and unrelated presets do not change the job signature.

### E. System & Scheduling Layer
- `src/pal/` owns native IPC, launch, resource limits, spool files, glyph rasterization, digest acceleration, path comparisons, sidecar platform selection and GL context bindings. Unix socket paths must fit in 103 bytes plus NUL. Windows job assignment error 5 leaves worker limits active and reports the missing job cap in `metrics.warnings`. The fallback text renderer warns when non-ASCII chapters require unavailable glyphs.
- `src/media.rs` — FFmpeg and FFprobe selection, encoder discovery, H.264 policy and the filter file flag.
- `src/sound/` — Native audio synthesis and mixing. Inspect `formframe tool index --op sound --with-result --json` for the job interface.
- `src/parallel.rs` — Elastic work-stealing pool (`enter_job`, fair-share permits, mid-pass `should_yield_worker`) + ordered parallel map.
- `src/system.rs` — Job context, memory and cache budgets, per-request metrics and the CPU cap default (`DEFAULT_CPU_PCT=80`). The OS side is in `src/pal/resource.rs`: child tracking/termination, CPU% measurement, Windows Job Object CPU cap & `trim_working_set`, Unix `getrusage`/`kill`.
- `src/retention.rs`, `src/bake_cache.rs` — Process-wide retention pool and simulation result cache.
- `src/replay.rs` — Frame replay spooler (Win32 Cabinet compression via `src/pal/spool.rs` on Windows; unlinked temp spool file on Unix/macOS).

### OpSpec Domain & Operation Inventory

<!-- BEGIN OPSPEC DOMAIN TABLE -->
| Domain | Ops | Operations |
|---|---|---|
| `modeling` | 7 | `make-model`, `mesh-polish`, `retopo`, `bake-maps`, `assemble`, `mesh-qa`, `shape-diff` |
| `rigging` | 2 | `rig`, `inspect` |
| `motion` | 13 | `sync-check`, `triangulate`, `contact-detect`, `mirror-fix`, `game-timing`, `retarget`, `align`, `root-motion`, `clip-edit`, `calibrate-camera`, `silhouette-fit`, `sample`, `undo` |
| `lookdev` | 7 | `shot`, `start`, `sheet`, `motion-sheet`, `compare`, `trails`, `shell` |
| `cinematic` | 6 | `edit`, `framing-qa`, `beat-detect`, `sound`, `reference`, `overlay` |
| `pipeline` | 7 | `batch`, `score`, `diff`, `job-status`, `job-wait`, `job-cancel`, `job-list` |
<!-- END OPSPEC DOMAIN TABLE -->

---

## 3. Cross-Platform Compatibility Matrix

| Capability | Windows x64 | macOS (Apple Silicon / Intel) | Linux (x64 / ARM64) | Notes |
|---|---|---|---|---|
| **Core operations** | CPU and optional OpenGL via WGL | CPU | CPU and optional OpenGL via EGL | Backend availability also depends on drivers and the requested features. Inspect `formframe tool describe --op shot --fields renderer --json`. |
| **Photoreal (`shot --photoreal on`)** | NVIDIA RTX (OptiX worker) | Apple Silicon only (experimental Metal worker) | Not available | Needs Windows with NVIDIA RTX or a Mac with Apple Silicon. On Linux the command exits 1 and names these systems. It never falls back to a normal render. |
| **Procedural Modeling (`op: "make-model"`)** | Full | Full | Full | Built-in pure Rust (`src/modeler/`), no external tool |
| **Daemon IPC Transport** | Named pipe (`\\.\pipe\formframe-v1.shared-<id>`) | Unix socket (`/tmp/ff-<UID>/shared-<id>.sock`) | Same as macOS | Requests include an 8-byte compatibility tag before the 4-byte length-prefixed JSON frame |
| **H.264 automatic selection** | Hardware probe then software fallback | Same | Same | [Media policy](../src/media.rs) selects software when hardware is disabled or width is below 160 or height below 64. Explicit codec requests follow their own availability checks. |
| **Subtitles (`shot.chapters`)** | Win32 `Gdi32` (`GetGlyphOutlineW`) | macOS `CoreText` + `CoreGraphics` (full CJK/Korean anti-aliased) | Installed TrueType (`glyf`) fonts from the font directories, Korean families first (`src/pal/ttf.rs`); placeholder boxes when none is found | Non-ASCII chapter text triggers a warning on the boxes backend. `FORMFRAME_FONT_DIRS` adds font folders |
| **CPU Cap (`--cpu-pct`) & Memory Trim** | Windows Job Object hard cap (default 80%) + `K32EmptyWorkingSet` | Soft thread count + idle cache TTL eviction | Soft thread count + idle cache TTL eviction | `FORMFRAME_CACHE_TTL_S` defaults to `0` (idle expiry off; positive seconds enable idle eviction on all platforms); `FORMFRAME_CACHE_MB` defaults to 25% of physical RAM (`0` disables RAM cache) |
| **Replay Spool Compression** | Win32 `cabinet.dll` (algorithm 3) | Raw unlinked temp file | Raw unlinked temp file | Transparent to callers |

---

## 4. Where to make a change

| Change | Owner | Check before merging |
|---|---|---|
| Add a built-in operation | Define the operation, `SchemaSpec`, and doc metadata once in `src/spec/` (`modeling`/`rigging`/`motion`/`lookdev`/`cinematic`/`pipeline.rs`) and register its row in `crate::spec::OPS` (`src/spec/mod.rs`). Run `formframe::spec::docs::sync_docs_and_schema` to update `job.schema.json`, `AGENTS.md`, `docs/REFERENCE.md`, and `docs/ARCHITECTURE.md` deterministically. | [Doc drift gate](../tests/p1_doc_drift_gate.rs) checks `src/spec/` parity against `job.schema.json` and the synced docs (not `docs/REFERENCE.ko.md`). [Discovery](../tests/modular_discovery.rs) compares the actual operation sets. [Schema semantics](../tests/schema_semantics.rs) checks units, field summaries and result types. |
| Register an extension | [ExtensionRegistry](../src/ext.rs) owns registration. The first handler for a name takes precedence over later registrations and the built-in handler. Use a built-in domain or supply a custom domain ID. Check both the global index and the domain card. | [Extension tests](../tests/open_core_extensions.rs) exercise overrides, template generation, validation, scene hooks and dispatch. |
| Change a render rule | [Frame preparation](../src/shot/frames.rs) combines keyed lights at the absolute frame with emitter lights at the shot-relative index. [Views](../src/shot/views.rs) also resolves keyed lights for exported tracks. | Compare a nonzero start frame, a cut and an attached emitter across CPU and GPU. Preserve the light track's separate semantics. See [temporal continuity](../tests/temporal_continuity.rs) and [GPU coverage](../tests/gpu_renderer.rs). |
| Change encoding or tool selection | [Media](../src/media.rs) selects the executables, caches tool identities and probes encoders. [Batch receipts](../src/batch.rs) use those same paths and identities. Each consumer owns its stream format and child lifetime. | Check the CPU and small-frame fallback, automatic hardware probing, explicit codec arguments and cache invalidation. Test a complete [cutscene](../examples/cutscene-vfx-batch.json) with FFmpeg. |
| Change the job language | [Job script evaluation](../src/job_script.rs) produces the same request as JSON. The modeling language has its own [parser](../src/modeler/script.rs) and [built-in signatures](../src/modeler/mod.rs). | Check the request with `--dry-run` and compare the resulting outputs. Verify `formframe make-model spec` against the parser. |

### Dependencies and test boundaries

The Rust package has zero Cargo dependencies and builds 100% `--offline`. The `layout: "rules"` interpreter is a source module. [The build script](../build.rs) preserves the schema's historical wire layout. Removing it needs a byte-level compatibility decision. External runtime tools run strictly as isolated user-installed OS subprocesses, listed under [Extension boundaries](#extension-boundaries). The [pipeline tests](../tests/pipeline.rs) run [Python fixtures](../tests/verify.py). The executable does not need Python.

The schema defines the accepted job fields. Operation metadata describes what runs. The effective operation list supplies the index, domain cards, search, domain schemas and template list. Preserve the existing domain IDs and payload limits. When adding a domain, compare names and coverage against the schema. A count alone misses a duplicate paired with an omission.

[The index size check](../tests/modular_discovery.rs) allows 2,560 bytes after trimming the trailing newline. Keep route summaries brief and put detailed examples in domain cards and templates. Preserve the command hints, operation names, workflow IDs and license information. Measure the serialized output again with the relevant extensions registered.

[The independent PNG reader](../tests/common/png.rs) assumes stored DEFLATE blocks. It ties pixel tests to the encoder layout. Before introducing compressed output, keep the byte-level checks in [image tests](../src/image.rs) and cross-check decoded pixels with an independent decoder. Retain the time budgets in [framing QA](../tests/camera_rig_and_framing_qa.rs). Record machine load separately when investigating a timing failure.

[CI](../.github/workflows/ci.yml) runs the full Rust suite and standalone examples on Windows. Linux and macOS run library tests and selected Rust integration and Python pipeline tests. Linux also checks formatting and Clippy. macOS also compiles the Metal worker and tests the travel filter. [Release packaging](../.github/workflows/release.yml) is a separate workflow. A successful archive build alone does not establish that the binary can run the examples from a different revision.

## 5. Proposed design for larger scenes and additional backends

These are proposals. Keep the CLI, job schema, JSON error shapes, output ownership checks and public extension traits stable throughout the internal changes.

### First, share request and path interpretation

[Path resolution](../src/ops.rs) and [input collection](../src/validate.rs) share the lists of top-level and item path fields but still walk nested assets separately. Adding a field outside those lists can leave validation and batch replay looking at different files. Start with one private visitor for nested input references. Separate input files, generated outputs and unresolved batch references. Keep extension-owned paths with their handlers. Compare resolved paths, failure messages, dry runs and receipt changes for the same job before migrating another field family. This is a medium-risk change because cache hits and output safety depend on the distinction.

[Runtime evaluation](../src/server.rs) already keeps model execution in the private `evaluate_model`, with permit acquisition and release in the caller. Keep tests for read-only analysis, a failed edit and a successful undo. A failed model operation must leave the prior asset and transaction state intact.

### Keep frame evaluation shared across renderers

[Scene loading](../src/shot/scene.rs), [output planning](../src/shot/output_plan.rs) and [renderer selection](../src/shot/renderer.rs) already have distinct owners. Parse shared request values once after scene hooks have expanded the job. Reuse the existing frame-output variants to represent stills, sequences and video. Preserve validation order so a bad job fails before any output is published.

Both [render paths](../src/shot/frames.rs) already evaluate [FrameIR](../src/shot/frame_ir.rs) per frame, borrowing static scene data. [DualClock](../src/shot/clock.rs) applies speed ramps to both clocks and hitstops only to actor simulation. Keep backend-specific precision, resource lifetimes and post-processing local. Compare camera tracks, event timing, motion blur at cuts, CPU pixel hashes and the existing GPU tolerance tests before moving the next value. Keep one frame in flight per existing worker slot to avoid retaining a whole animation in memory.

### Defer backend API and package changes until there is a second consumer

[PreparedRenderShot](../src/ext.rs) exposes OpenGL types. A second GPU backend would need a backend-independent pass description and an adapter for existing hooks. Prototype one pass against a real second backend before proposing a versioned public API. This carries the highest compatibility risk. Keep the current hook path available until downstream callers can validate the adapter.

Consider a Cargo workspace only after profiling clean and incremental builds. Start with a dependency leaf such as math or image primitives. Preserve the public `formframe` import paths and offline build. Reject a split that creates a reverse dependency on the server or makes builds slower. The media boundary can remain a private module while it still calls process metrics and atomic output helpers.

The [earlier architecture audit and design notes](https://github.com/sungkue/FormFrame/blob/26ba5b23f9114a76b290d07bb68d1720525d1e6c/docs/ARCHITECTURE.md) record the previous module layout, measurements and migration history. Use [the changelog](../CHANGELOG.md) for user-visible changes.
