# FormFrame Architecture, Cross-Platform Matrix & Refactoring Roadmap

> Pure Rust (0 external Cargo crates, default auto: OpenGL GPU first, CPU fallback) — Windows x64, macOS (Apple Silicon & Intel), Linux.

---

## 1. Documentation Map

| Document | Audience | Scope |
|---|---|---|
| [README.md](../README.md) | Humans (English) | Overview, 41-op map, cross-platform quickstart, feature highlights |
| [README.ko.md](../README.ko.md) | Humans (한국어) | 전체 기능 설명, 렌더링·VFX·모션·배치 상세 가이드 |
| [AGENTS.md](../AGENTS.md) | AI Agents | 30-second onboarding, resource controls, 13 copy-paste JSON recipes, error recovery |
| [docs/ARCHITECTURE.md](ARCHITECTURE.md) | Maintainers & Contributors | Module boundaries, cross-platform matrix, refactoring audit, v0.2+ expansion design |
| [CONTRIBUTING.md](../CONTRIBUTING.md) | Contributors | Zero-crate & clean-room code purity rules, verification workflow, CLA requirement |
| [THIRD_PARTY_NOTICES.md](../THIRD_PARTY_NOTICES.md) | Licensing / Packaging | AGPL-3.0-or-later / Commercial dual-license core, bundled Forma GPL-3.0 subprocess boundary (excluded in commercial builds) & FFmpeg |
| [LICENSE](../LICENSE) | All Users | GNU Affero General Public License v3.0 or later (`AGPL-3.0-or-later`) full text |
| [LICENSE-COMMERCIAL.md](../LICENSE-COMMERCIAL.md) | Commercial / Studio / SaaS | Commercial dual-license terms, SaaS/OEM exemption, generated-output freedom & Forma-free commercial packaging |
| [CLA.md](../CLA.md) | External Contributors | Contributor License Agreement (`AGPL-3.0-or-later` + Commercial dual-licensing rights) |
| [job.schema.json](../job.schema.json) | CLI / JSON Contract | Machine-readable schema (`formframe tool describe --json`) |

---

## 2. Module Map & Responsibility Boundaries

### A. Entry, Validation & Orchestration
- `src/main.rs` — Public binary entrypoint calling `run_cli_with_extensions(None)`.
- `src/lib.rs` — Library and CLI entrypoint, orchestration, and `run_cli_with_extensions` / `run_cli_with_registry`.
- `src/ext.rs` — Static extension registry and operation, scene, physics, rendering, gate and CLI hook traits.
- `src/gate.rs` — Compact bounded gate reports and issue formatting.
- `src/ops.rs` — 41-operation metadata table (`uses_render_slot`, `needs_forma_hash`, `needs_ffmpeg_hash`, `batch_product`, `writes_metrics_sidecar`) and manifest relative-path resolution.
- `src/validate.rs` — Schema-driven request validation (`additionalProperties: false` via `OUT_DIR/job.schema.json`) and preflight input checks.
- `src/server.rs` — Persistent local IPC daemon (Windows Named Pipe `\\.\pipe\formframe-v1` / Unix domain socket `/tmp/formframe-v1.sock` under macOS 104-byte `sun_path`), LRU glTF model cache + `FORMFRAME_CACHE_TTL_S` idle reaper, slot limiting.
- `src/autostart.rs` — Detached daemon spawning + readiness synchronization (`CreateProcessW` + Win32 Event on Windows; `setsid` + marker file on Unix/macOS).
- `src/jobs.rs` — Non-blocking async job queue, `job-wait` (`any: true`), cancellation cleanup, bounded history (`1,024..=4,096`).
- `src/batch.rs` + `src/batch/sha256.rs` — DAG-parallel batch execution, `@step_id` substitution, `only_if_pass`, atomic receipts, and zero-dep pure-Rust NIST SHA-256 content hashing.

### B. Procedural Modeling, Mesh Processing & Assembly
- `src/forma.rs` — Subprocess bridge to Forma CLI (`FORMFRAME_FORMA_BIN` → `tools/forma/forma[.exe]` → `PATH`), shared `takes_value` CLI flag parser, `#include` / `#include_once` preprocessor, and clean `--compact` / `"compact": true` 1-line summary (preserving full diagnostics on any non-watertight part or error).
- `src/model.rs`, `src/buffers.rs`, `src/surface.rs`, `src/assemble.rs` — glTF 2.0 / GLB loader & packer, BVH/surface helpers, rigid bone attachment, and weight-transfer apparel skinning.
- `src/img_decode.rs` — Image decoding for glTF textures, including JPEG.
- `src/mesh_bvh.rs` — BVH geometry and deformed-mesh collision queries.
- `src/mesh_simplify.rs` — QEM mesh simplification and cache optimization.
- `src/retopo.rs`, `src/bake.rs` — Skin-aware QEM decimation, Forma voxel remesh + LSCM unwrap, optional `instant_meshes`, multithreaded normal/AO/albedo baking.

### C. Rendering, Lighting, Materials, VFX & Post-Processing
- `src/shot.rs` — Multi-actor animation evaluation, 16-row horizontal strip Visibility-Buffer opaque rasterizer, transparent back-to-front blending, range-culled parallel shadow maps, `png_seq` / H.264 MP4 output:
  - `src/shot/camera.rs` — `View` projection (`perspective` / `ortho`), `camera` / `camera_keys` / `shake` / `follow_actor`, `tracks_only`, and glTF/Unity camera + light track export.
  - `src/shot/screen_fx.rs` — HDR mip chain, screen-space GI (`ssgi`), screen-space reflections (`ssr`), and volumetric local light scattering (`add_volumetric_scatter`).
- `src/film.rs` — Post-processing & grading (`ssaa`, SSAO, contact shadows, AgX/ACES/Hable tonemapping, `lens` anamorphic chain & depth-aware `motion_blur`, bloom, DoF, `color_balance`, `vignette`, `grain`, `chromatic_aberration`, `sharpen`, exponential `fog`):
  - `src/film/presets.rs` — Zero-runtime-cost `apply_look_preset` expansion (`studio_pbr`, `cinematic_agx`, `night_interior`, `daylight_exterior`, `clay_turntable`, `preview_fast`, `cine_golden_hour`, `cine_anamorphic`, `cine_storm`, `cine_epic_exterior`).
  - `src/film/sky.rs` & `src/film/atmosphere.rs` — Procedural sky, Kasten-Young physical sun transmittance, GPU `64³` Perlin-Worley 3D cloud texture + baked `1024×512` volumetric cloud buffer, cloud ground shadows, and CPU fallback.
- `src/environment.rs` — Log-polar procedural `terrain` heightfield builder with baked long-range sun shadows, and seeded `instances` scatter/transform loader.
- `src/shell.rs` — Shell texture diagnostics, exports and renderer selection.
- `src/gpu/mod.rs` — GPU backend selection and capabilities.
- `src/gpu/wgl.rs` — Windows OpenGL context and capability probing.
- `src/gpu/egl.rs` — Linux EGL context and capability probing.
- `src/gpu/stub.rs` — Unsupported-platform GPU backend.
- `src/gpu/pipeline.rs` — OpenGL rendering pipeline and resources.
- `src/gpu/shaders.rs` — OpenGL shader sources.
- `src/gpu/gl.rs` — OpenGL types, constants and dynamically loaded functions.
- `src/gpu/shell.rs` — GPU shell rendering.
- `src/noise/mod.rs` — Composable deterministic noise API and GLSL export.
- `src/noise/primitives.rs` — Noise primitives and cellular functions.
- `src/noise/noise.glsl` — GLSL noise functions matching CPU hashing.
- `src/noise/tests.rs` — Noise property checks.
- `src/material.rs` + `src/material/procedural.rs` — glTF PBR texture sampling + 14 UV-free world-space procedural shaders (`weathered_metal`, `terrain`, `foliage`, etc.) and 14 `material_overrides[].preset` shorthands.
- `src/render_types.rs` + `src/render_types/lighting.rs` — Orthographic calibration, `Style`, `Environment`, directional `Lights`, `LocalLight` / `LocalLights` (spot/point shadows, scatter, tube lights), and cross-platform H.264 encoder priority (`libx264` > `h264_mf` > `h264_videotoolbox` > `mpeg4`).
- `src/shadow.rs`, `src/render.rs`, `src/edit.rs`, `src/vfx.rs`, `src/text.rs`, `src/audio.rs` — Perspective & cubemap shadow maps, review sheets (`start`/`compare`/`sheet`), `xfade` cutscene `edit`, ribbon trails/particles/hitstops, OS glyph rasterizer, WAV/BGM beat detector.

### D. Motion Capture, Calibration & Quantitative QA
- `src/silhouette/*`, `src/multiview.rs`, `src/kinematics.rs`, `src/motion.rs`, `src/clip_edit.rs`, `src/physics.rs`, `src/constraints.rs`, `src/stages.rs`, `src/quality.rs`, `src/reference.rs`, `src/trails.rs`, `src/observation.rs`, `src/landmarks.rs` — Multi-view triangulation, silhouette fitting (`from_video` + 3D Visual Hull), secondary spring/cloth physics, motion editing, and quantitative QA scoring.

- `src/grip_qa.rs` — Grip contact and penetration QA.
- `src/reach.rs` — Analytical arm reach, prop locking and grip poses.
- `src/anim_layers.rs` — Animation additive layers and transitions.
- `src/dynamics/solver6dof.rs` — Six-degree-of-freedom motion solver.

### Open-Core and renderer selection

A separate binary depends on the public `formframe` library, fills `ExtensionRegistry`, and calls `run_cli_with_extensions(Some(registry))`. Hooks participate in the same CLI and pipe protocol; an empty registry behaves like the public `None` entrypoint. `run_cli_with_registry` is a compatibility alias.

The default `auto` probes OpenGL 3.3+ and routes unavailable or unsupported GPU paths to CPU. A process-wide GPU lease (`src/gpu/mod.rs`) keeps one `shot` on the single GL worker at a time: concurrent `auto` shots fall back to CPU ("GPU busy with another shot") unless they need GPU-only features, and explicit `gpu` waits; `shot` records the reason in `renderer_fallback`. Explicit `gpu` fails when unavailable, and `custom_shader` requires GPU even under `auto`. Explicit `cpu` selects the bit-deterministic CPU path. `shell` reports the selected renderer without a fallback reason. See the [GPU guide](ai/gpu.md).

### E. System & Scheduling Layer
- `src/parallel.rs` — Elastic work-stealing pool (`enter_job`, fair-share permits, mid-pass `should_yield_worker`) + ordered parallel map.
- `src/system.rs` — Cross-platform memory budgets, child tracking/termination, CPU% measurement, Windows Job Object CPU cap (`DEFAULT_CPU_PCT=80`) & `trim_working_set`, Unix `getrusage`/`kill`.
- `src/replay.rs` — Frame replay spooler (Win32 Cabinet LZMS compression on Windows; unlinked temp spool file on Unix/macOS).

---

## 3. Cross-Platform Compatibility Matrix

| Capability | Windows x64 | macOS (Apple Silicon / Intel) | Linux (x64 / ARM64) | Notes |
|---|---|---|---|---|
| **Core 41 Ops (`shot`, `rig`, `edit`, `bake-maps`, `retopo` `skin_aware`, `silhouette-fit`, `framing-qa`, `motion-sheet`, `undo`, `retarget`, `batch`, etc.)** | Full + Optional OpenGL 4.3/3.3+ GPU (`WGL`) | Full (CI verified: 11/11 suites) | Full + Optional OpenGL (`EGL`) & unit tests | Pure Rust CPU deterministic across platforms |
| **Procedural Modeling (`op: "forma"` & `retopo` `mode: "voxel"`)** | Full (`tools/forma/forma.exe` bundled) | External (`FORMFRAME_FORMA_BIN` or `forma` on `PATH`) | External (`FORMFRAME_FORMA_BIN` or `forma` on `PATH`) | Built cleanly from upstream Forma v0.4.4 (`GPL-3.0-or-later`); omitted in commercial distributions |
| **Daemon IPC Transport** | Named Pipe (`\\.\pipe\formframe-v1`) | Unix Domain Socket (`/tmp/ff-*.sock`, `<104B` `sun_path`) | Unix Domain Socket (`/tmp/ff-*.sock`) | Identical 4-byte LE length-prefixed UTF-8 JSON framing |
| **H.264 Encoding Priority** | `libx264` → `h264_mf` → `mpeg4` | `libx264` → `h264_videotoolbox` → `mpeg4` | `libx264` → `mpeg4` | Requires `ffmpeg`/`ffprobe` on `PATH` |
| **Subtitles (`shot.chapters`)** | Win32 `Gdi32` (`GetGlyphOutlineW`) | macOS `CoreText` + `CoreGraphics` (full CJK/Korean anti-aliased) | Minimal ASCII bitmap fallback | Zero external font crates |
| **CPU Cap (`--cpu-pct`) & Memory Trim** | Windows Job Object hard cap (default 80%) + `K32EmptyWorkingSet` | Soft thread count + idle cache TTL eviction | Soft thread count + idle cache TTL eviction | `FORMFRAME_CACHE_TTL_S` runs on all platforms |
| **Replay Spool Compression** | Win32 `cabinet.dll` MSZIP/LZMS | Raw unlinked temp file | Raw unlinked temp file | Transparent to callers |

---

## 4. Five-Step Refactoring Summary

1. **Structure & Responsibility Separation**:
   - Split monolith hot paths without changing any public contract: `shot.rs` → `shot/{camera.rs, screen_fx.rs}`, `film.rs` → `film/{presets.rs, sky.rs}`, `batch.rs` → `batch/sha256.rs` (complementing existing `material/procedural.rs`, `render_types/lighting.rs`, `silhouette/*`).
2. **Dependencies & Redundancy Removal**:
   - Confirmed **0 external crates** in `Cargo.toml` and zero unused FFI links across Win32/macOS modules.
   - Consolidated Forma value-taking flag handling into a single `forma::takes_value` helper shared by `forma.rs` and `batch.rs`.
3. **Unblocking Brittle Expansion-Constraining Tests**:
   - Upgraded `ops::tests::every_schema_operation_has_metadata` from a hardcoded `count == 33` assert to bidirectional structural verification (`root oneOf` ↔ `$defs/op_*` ↔ `ops::meta`).
   - Added unit test coverage for `h264_videotoolbox` fallback priority and macOS `<104B` Unix socket path length guarantees; expanded macOS CI from 6 to 11 integration suites.
4. **Documentation Map & Legacy Cleanup**:
   - Standardized cross-platform language across `README.md`, `README.ko.md`, `AGENTS.md`, `CONTRIBUTING.md`, `main.rs --help`, and added unified links to `docs/ARCHITECTURE.md`.

---

## 5. Large-Scale Expansion Proposals (v0.2+)

1. **Scene IR & Pluggable Render Backend Trait (`shot` decoupling)**:
   - Extract `SceneSnapshot` (skinned meshes, transforms, evaluated `Lights` + `LocalLights`, `Materials`) out of `shot.rs` so both the current 16-row strip Visibility-Buffer CPU rasterizer and an optional tiled BVH CPU path-tracer (soft area shadows / multi-bounce GI) share identical animation/physics/VFX/camera evaluation.
2. **Single-Source Operation Registry**:
   - Define operation metadata (`name`, `batch_product`, `uses_render_slot`, hash dependencies, schema `$defs` key) in one central registry macro/table feeding `ops::meta`, `main.rs` help text, and validation tests, eliminating 4-file edits when adding future ops.
3. **Cross-Platform `forma` Binary Packaging & External Preset Packs**:
   - Ship release tarballs/zips bundling `aarch64-apple-darwin` and `x86_64-unknown-linux-gnu` `forma` binaries alongside `forma.exe`, and allow `FORMFRAME_PRESETS_DIR` user-defined JSON files for domain-specific `look_preset` and `material_preset` libraries without recompiling Rust.
4. **Persistent Static-Scene Geometry & Shadow Cache**:
   - Cache static background environment triangles and directional/local shadow maps inside the daemon `Cache` keyed by scene hash + light transform hash, avoiding redundant static shadow rasterization during rapid iterative camera/shader lookdev.
