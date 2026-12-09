# FormFrame Architecture, Cross-Platform Matrix & Refactoring Roadmap

> Pure Rust (0 external Cargo crates, default auto: OpenGL GPU first, CPU fallback) — Windows x64, macOS (Apple Silicon & Intel), Linux.

---

## 1. Documentation Map

| Document | Audience | Scope |
|---|---|---|
| [README.md](../README.md) | Humans (English) | Overview, 41-op map, cross-platform quickstart, feature highlights |
| [README.ko.md](../README.ko.md) | Humans (한국어) | 전체 기능 설명, 렌더링·VFX·모션·배치 상세 가이드 |
| [AGENTS.md](../AGENTS.md) | AI Agents | 3-tier discovery protocol (`tool index` → `domain` → `describe`), 6-domain op routing, intent → template table, run conventions, `shot` autotune gate and fork-join lookdev |
| [docs/ARCHITECTURE.md](ARCHITECTURE.md) | Maintainers & Contributors | Module boundaries, cross-platform matrix, structure audit, staged refactoring and expansion design |
| [CONTRIBUTING.md](../CONTRIBUTING.md) | Contributors | Zero-crate & clean-room code purity rules, verification workflow, CLA requirement |
| [THIRD_PARTY_NOTICES.md](../THIRD_PARTY_NOTICES.md) | Licensing / Packaging | AGPL-3.0-or-later / Commercial dual-license core, bundled Forma GPL-3.0 subprocess boundary (excluded in commercial builds) & FFmpeg |
| [LICENSE](../LICENSE) | All Users | GNU Affero General Public License v3.0 or later (`AGPL-3.0-or-later`) full text |
| [LICENSE-COMMERCIAL.md](../LICENSE-COMMERCIAL.md) | Commercial / Studio / SaaS | Commercial dual-license terms, SaaS/OEM exemption, generated-output freedom & Forma-free commercial packaging |
| [CLA.md](../CLA.md) | External Contributors | Contributor License Agreement (`AGPL-3.0-or-later` + Commercial dual-licensing rights) |
| [job.schema.json](../job.schema.json) | CLI / JSON Contract | Machine-readable schema (`formframe tool describe --json`) |
| [CHANGELOG.md](../CHANGELOG.md) | All Users | Release history |
| `docs/ai/{modeling,rigging,motion,lookdev,cinematic,pipeline}.md` | AI Agents | One deep-dive per discovery domain; `tool domain <id>` returns the matching path. Open one at a time |
| [docs/ai/gpu.md](ai/gpu.md), [docs/ai/external-cloth.md](ai/external-cloth.md) | AI Agents | Renderer selection and fallback; optional external cloth tools |
| `docs/ai/vfx/{GUIDE,recipes,diagnosis}.md` | AI Agents (opt-in) | VFX craft guide, recipes and symptom diagnosis |
| [docs/ai/craft/INDEX.md](ai/craft/INDEX.md) + 22 cards in 7 folders | AI Agents (opt-in) | Craft playbook; open the one or two cards the index points to |
| `examples/*.json`, `profiles/*.json` | Users / CI | Runnable batch examples (CI dry-runs two and runs the quickstart); humanoid rig and QA profiles, default thresholds embedded by `src/quality.rs` |

---

## 2. Module Map & Responsibility Boundaries

### A. Entry, Validation & Orchestration
- `src/main.rs` — Public binary entrypoint calling `run_cli_with_extensions(None)`.
- `src/lib.rs` — Library and CLI entrypoint, orchestration, and `run_cli_with_extensions` / `run_cli_with_registry`.
- `src/ext.rs` — Static extension registry and operation, scene, physics, rendering, gate and CLI hook traits.
- `src/gate.rs` — Compact bounded gate reports and issue formatting.
- `src/discovery.rs` — 3-tier tool discovery (`tool index` / `domain` / `describe` / `template`): domain cards (op lists come from `ops::OPS`), schema tree-shaking, op and workflow templates.
- `src/autotune.rs`, `src/ledger.rs`, `src/probe.rs`, `src/explore.rs`, `src/override_merge.rs`, `src/shader_contract.rs`, `src/contract_types.rs` — Zero-config `shot` gate at the CLI layer: session ledger, frame probe, 3×3 explore sweep, fork-join patch overlay, GLSL uniform reflection and shader check, and the contract types they share.
- `src/tx.rs` — Motion-edit checkpoints (`DeltaSnapshot`, `TxStore`) and `undo`.
- `src/json.rs`, `src/math.rs`, `src/image.rs`, `src/tracks.rs`, `src/timeline.rs` — Core value types: JSON `J`, vectors/quaternions/matrices, RGB image and PNG writer, 2D/3D track tables (`.npy`), time maps and easing.
- `src/ops.rs` — Built-in op table `OPS`: one `OpDef` row per op (domain, `OpMeta`, executor, scheduling and dry-run flags), read by dispatch, discovery and batch planning; manifest relative-path resolution.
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
- `src/mesh_polish.rs`, `src/mesh_qa.rs`, `src/mesh_health.rs`, `src/shape_diff.rs` — Bevel and groove polish, 5-stage modeling QA, sliver/volume health metrics, silhouette shape diff.
- `src/rig.rs`, `src/autorig/*` — Humanoid rig-map inference (Mixamo/Unity/Unreal bone names) and auto-rigging: skeleton generation, voxel-geodesic skin binding, weight edits, rig QA.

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
- `src/gpu/resident_cache.rs`, `src/gpu/shader_cache.rs`, `src/gpu/volumetric_upscale.rs` — `serve`-resident GPU asset store and H.264 encoder chooser, two-tier GLSL program cache, reduced-resolution volumetrics with depth-aware bilateral upsample.
- `src/shot_beats.rs`, `src/shot_world.rs`, `src/shot/frame_probe.rs` — Actor beat timelines (IK and look goals), world continuity (material keys, proximity triggers, state in/out), `probe_json` per-frame JSONL diagnostics.
- `src/framing.rs`, `src/readability.rs`, `src/motion_sheet.rs` — Render-free framing QA, per-frame VFX readability, motion contact sheets.
- `src/fluid2d.rs`, `src/video.rs` — 2D fluid sheet simulation for VFX; FFmpeg video decode for references and silhouette masks.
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
- `src/dynamics/{mod,mass,kinetics,arc,flight_trajectory}.rs` — Mass model, kinetic-chain/jerk/COM analysis, trajectory arcs, in-memory 6-DOF flight integrator.
- `src/pose_synth.rs`, `src/micro_motion.rs`, `src/motion_diff.rs`, `src/take.rs` — Video-free key-pose synthesis, breathing/sway/look-at layers, before/after motion diff, clip and comparison-rig sampling.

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
| **Core 41 Ops (`shot`, `rig`, `edit`, `bake-maps`, `retopo` `skin_aware`, `silhouette-fit`, `framing-qa`, `motion-sheet`, `undo`, `retarget`, `batch`, etc.)** | Full + Optional OpenGL 4.3/3.3+ GPU (`WGL`) | Full on CPU, no GPU backend (CI: unit tests + 11 `pipeline` suites) | Full + Optional OpenGL (`EGL`) (CI: unit tests only) | Pure Rust CPU deterministic across platforms |
| **Procedural Modeling (`op: "forma"` & `retopo` `mode: "voxel"`)** | Full (`tools/forma/forma.exe` bundled) | External (`FORMFRAME_FORMA_BIN` or `forma` on `PATH`) | External (`FORMFRAME_FORMA_BIN` or `forma` on `PATH`) | Built cleanly from upstream Forma v0.4.4 (`GPL-3.0-or-later`); omitted in commercial distributions |
| **Daemon IPC Transport** | Named Pipe (`\\.\pipe\formframe-v1`) | Unix Domain Socket (`<tmp>/formframe-v1.sock`, `--pipe NAME` → `ff-NAME.sock`, `<104B` `sun_path`) | Unix Domain Socket (same naming) | Identical 4-byte LE length-prefixed UTF-8 JSON framing |
| **H.264 Encoding Priority** | One chain on every OS, first listed encoder that works: `h264_nvenc` → `h264_videotoolbox` → `h264_qsv` → `h264_amf` → `libx264` → `h264_mf` → `mpeg4` (`src/gpu/resident_cache.rs`) | same | same | Requires `ffmpeg`/`ffprobe` on `PATH`; hardware encoders are probed before use |
| **Subtitles (`shot.chapters`)** | Win32 `Gdi32` (`GetGlyphOutlineW`) | macOS `CoreText` + `CoreGraphics` (full CJK/Korean anti-aliased) | Minimal ASCII bitmap fallback | Zero external font crates |
| **CPU Cap (`--cpu-pct`) & Memory Trim** | Windows Job Object hard cap (default 80%) + `K32EmptyWorkingSet` | Soft thread count + idle cache TTL eviction | Soft thread count + idle cache TTL eviction | `FORMFRAME_CACHE_TTL_S` runs on all platforms |
| **Replay Spool Compression** | Win32 `cabinet.dll` MSZIP/LZMS | Raw unlinked temp file | Raw unlinked temp file | Transparent to callers |

---

## 4. Structure Audit (2026-12-09, `main` @ `16d0487`)

Size at audit time: 124 source files / 101,640 lines, 27 integration test files / 20,139 lines, `tests/verify.py` 2,442 lines.

### 4.1 Structure and responsibility

The public contract is narrow (CLI, `job.schema.json`, the `ext` traits) and the integration tests drive the built binary through JSON, so the interior can be reshaped without rewriting tests. The interior itself has no typed stage between "JSON request" and "pixels or metrics":

| Finding | Evidence |
|---|---|
| Three functions each hold parsing, evaluation and output for a whole subsystem | `gpu::pipeline::render_frame_inner` 2,441 lines (`src/gpu/pipeline.rs:1494`), `shot::execute` 1,977 lines (`src/shot.rs:3314`), `quality::score_with_loader` 1,548 lines (`src/quality.rs:595`) |
| Adding one op meant editing string matches in seven source files plus the schema. Dispatch, metadata and domain membership now come from one table (Stage 2); op-specific rules do not yet | One row in `ops::OPS` (`src/ops.rs:62`) replaced `lib::run`, the matches in `server::Runtime::evaluate`, `ops::meta`, the op lists in `discovery::DOMAINS` and two `--compact` lists. Still compared by name: about 24 places in `src/batch.rs` (two op lists at `:647` and `:657`), 15 in `src/validate.rs`, 4 in `src/jobs.rs`, and the runtime-owned ops (`inspect`, `score`, `undo`, `forma`) in `src/server.rs`. Extension ops register through their own descriptor (`ext::CustomOpHandler`) and are looked up separately |
| Requests stay untyped after validation; modules index the raw `J` by string | `j["…"]` reads: 62 in `dynamics/solver6dof.rs`, 56 in `quality.rs`, 54 in `shot.rs`, 52 in `film.rs`, 51 in `clip_edit.rs`. `shot::tracks_only(j)` is recomputed from the raw job in `validate.rs:150`, `jobs.rs:31`, `film.rs:215` and `server.rs` |
| 19 module pairs import each other | Data type calls up into features: `src/model.rs:413` → `rig`, `:427` → `mesh_health`, plus `tx`. Backend imports the orchestrator: `src/gpu/pipeline.rs:273` uses `shot::View`. The request validator imports the op it validates: `src/validate.rs:260`, `:289` |
| The extension API is tied to OpenGL | `src/ext.rs:12` imports `gpu::gl::{GLuint, Gl}` and `PreparedRenderShot::create_gpu_state` takes `&Gl` (`src/ext.rs:190`). macOS has no GPU backend (`src/gpu/stub.rs`) and a second backend could not honour this trait |
| `src/lib.rs` is crate root, CLI parser, atomic output writer and op dispatcher at once | `Output` `:127`, `run` `:207`, `entry` `:345`, `run_tool` `:598` |
| Data written as code | `discovery::workflow_template` 1,151 lines (`src/discovery.rs:952`), `film::presets::apply_look_preset` 749 lines |
| 80 modules sit flat in `src/` | The six discovery domains exist only as a `domain` string per op and a card table in `discovery.rs`; platform `cfg` code is spread over `system.rs`, `server.rs`, `text.rs`, `replay.rs`, `autostart.rs` and `gpu/` |
| `--standalone` aborts when a process with a different token holds the CPU-cap pool | The pool is a named job object shared by the session, `Local\FormFrameStandalonePool-{pct}` (`src/system.rs:306`). `CreateJobObjectW` returns access denied and the job fails instead of running uncapped. Seen when sandboxed and unsandboxed test runs overlapped; `--cpu-pct 100` skips the pool |

### 4.2 Dependencies

- External crates: 0. Nothing to remove.
- External programs: `ffmpeg` / `ffprobe` are spawned from 14 call sites in 10 files, each with its own argument list and error text. Forma (`tools/forma/forma.exe`, GPL subprocess) is spawned only from `src/forma.rs`, optional Instant Meshes only from `src/retopo.rs`. Python 3 is needed only by `tests/pipeline.rs`.
- `build.rs` exists to repack `job.schema.json` into a "historical byte layout". No test checks that layout (`tests/verify.py:1736` compares parsed JSON) and the layout already differs whenever extension ops are registered (`discovery::full_schema_json`). The schema is then embedded and parsed separately in `src/discovery.rs:123` and `src/validate.rs:326`.
- Duplicated helpers: CRC-32 (`src/image.rs:112`, `src/img_decode.rs:112`); four BVH implementations (`src/mesh_bvh.rs:119`, `src/bake.rs:117`, `src/mesh_health.rs:108` and `:264`); about 20 private hash / noise / fbm functions in nine files outside `src/noise/`.
- Committed build products: `bin/formframe.exe` has 15 versions in history (115 MiB uncompressed); each rebuild adds 12–15 MiB to every clone.
- Environment variables read by the code but documented nowhere: `FORMFRAME_GPU_SAMPLE`, `FORMFRAME_TEST_NAMESPACE`. `FORMFRAME_FSYNC` and `FORMFRAME_SYNC_WARN_S` appear only in `README.ko.md`.

### 4.3 Tests that constrain change

- Sound: 26 of 27 Rust integration files assert on JSON results, files and pixels produced by the binary, not on module layout. Library items used directly (`shot::execute`, `server::Runtime::new`, `validate::request`, `quality::score`, `discovery::*`, `Model::load`, `parse`, `noise::GLSL`) are the open-core surface and must stay stable.
- Fixed in this pass:
  - Op counts pinned to `41` and `7` in `tests/modular_discovery.rs`, `tests/mesh_polish_and_bake_maps.rs` and a unit test in `src/discovery.rs` now compare the index, the domain card, the op table and the schema against each other, so a new op needs no test edit.
  - `tests/common/` (`mod.rs`, `json.rs`, `png.rs`, `glb.rs`, `fixtures.rs`; 1,000 lines) holds the one binary path, CLI runners, temp dirs, JSON parser, PNG decoder and GLB builder. Before, 16 files carried their own JSON parser, 17 a binary-path helper, 9 a PNG decoder and 5 a GLB builder. Integration test code went from 20,139 to 15,936 lines with every test name and assertion unchanged (357 passed, 0 failed, 1 ignored before and after).
  - Eight files named after delivery history were renamed after what they cover: `production_upgrade_stage1` → `production_assets_and_gate`, `production_upgrade_stage2` → `penetration_and_grip_qa`, `production_upgrade_stage3` → `reach_ik_and_prop_grip`, `stage2_polish_and_bake` → `mesh_polish_and_bake_maps`, `cinematic_lens_phase1` → `cinematic_lens`, `atmosphere_clouds_phase2` → `atmosphere_clouds`, `terrain_instancing_phase3` → `terrain_instancing`, `vfx_ink_phase1_2` → `vfx_ink`.
- Open:
  - Helpers that still exist per file because their behaviour differs: five `run_cli` wrappers (own flags, environment or return shape), four GPU probes (`has_gpu`), two `build_humanoid` and two `append_subdivided_box` variants (different clips, different triangle order). 39% of the test code still precedes the first `#[test]`; most of it is per-test scene and mesh fixtures.
  - `verify.py` suites are still named `wave1` … `wave16`.
  - Two harnesses: `tests/pipeline.rs` shells out to `tests/verify.py`, which forces `FORMFRAME_RENDERER=cpu`.
  - CI runs the Rust integration files on Windows only. macOS runs unit tests and 11 Python suites, Linux unit tests only.
  - Wall-clock assertions: `tests/production_assets_and_gate.rs:846` (under 1 s), `tests/camera_rig_and_framing_qa.rs:394` (reported `elapsed_ms` under 50).
  - A full `cargo test` run leaves an auto-started `formframe serve` process on the default pipe (seen after both full runs of this pass; the test that starts it was not traced). On Windows it keeps `target/release/formframe.exe` locked for the next build, and clients on the default pipe are answered by that older build.

### 4.4 Documentation

- Done in this pass: 44 source files (31,039 lines) missing from the module map were added; the socket path, H.264 chain, CI coverage and the `AGENTS.md` description were corrected; `CHANGELOG.md`, `docs/ai/**`, `examples/` and `profiles/` joined the documentation map. The summary of the first refactoring pass was removed (it is in git, `478b4e4`), as was the "v0.2+" proposal list: none of its four items was implemented, and §5 carries them forward.
- Open:
  - The op list is maintained by hand in four places besides `ops::OPS`: schema descriptions, `docs/ai/<domain>.md`, `AGENTS.md` §2 and both READMEs. The count "41" is written in `Cargo.toml`, `README.md`, `AGENTS.md` and this file.
  - `README.md` (42 KB) and `README.ko.md` (69 KB) are written separately and differ in sections; only the Korean one documents `profiles/` and two environment variables.
  - `AGENTS.md` lines 30–33 are release notes inside a routing document.
  - `Cargo.toml` still says `0.2.0` (tag `v0.2.0`) although the `release/v0.2.1-*` branch and three later feature branches are merged.

---

## 5. Staged Refactoring and Expansion Design

Each stage removes the obstacle the next one would hit. CLI, `job.schema.json`, the `ext` traits and the library items listed in §4.3 stay stable unless a stage says otherwise.

### Stage 1 — Shared test harness (no production code)

Done in this pass:

- `tests/common/`: one copy of the binary path, temp dir, CLI runner, GLB builder, JSON parser and PNG decoder. The parser and decoder stay test-side code, independent of the crate's own, so the binary's output is still checked by a second implementation.
- History-named files renamed after the behaviour they cover (§4.3).

Left:

- CI: run the GPU-independent integration files on Linux and macOS, so every later stage is checked on three platforms.
- Port a `verify.py` suite to Rust only when that suite is being changed anyway.
- Fold the remaining per-file CLI wrappers and GPU probes into `tests/common` when one of them next changes.

### Stage 2 — One descriptor per op

First half done in this pass (`src/ops.rs`):

```rust
pub enum Exec {
    Job(fn(&J) -> R<J>),              // needs only the request
    Loader(fn(&J, Load<'_>) -> R<J>), // opens models itself through the runtime cache
    Model(fn(&Model, &J) -> R<J>),    // runtime opens job.model and records undo snapshots
    Runtime,                          // owned by the server: batch, job-*, forma, inspect, score, undo
}
pub struct OpDef {
    pub name: &'static str,
    pub domain: &'static str,                // replaces the op lists in discovery::DOMAINS
    pub meta: OpMeta,                        // render slot, tool hashes, batch product, metrics sidecar
    pub exec: Exec,
    pub fast: bool,                          // runs without a compute or render permit
    pub dry_preview: bool,                   // dry-run returns a preview, not only a plan
    pub analysis_mode: Option<&'static str>, // `mode` value that makes the op read-only
    pub edits_motion: bool,                  // output is snapshotted for `undo`
    pub compact_flag: bool,                  // accepts `--compact`
}
pub static OPS: &[OpDef] = &[/* one row per built-in op */];
```

`lib::run`, the matches in `server::Runtime::evaluate`, `ops::meta`, `ops::batch_product`, the `--compact` lists and the domain op lists read this table. `--help` and every `tool index` / `domain` / `describe` / `template` output is byte-identical to the previous binary (232 commands compared).

Second half, not done:

- Op-specific rules in `batch.rs`, `validate.rs` and `jobs::planned` still compare op names. Move each to a field or a function on `OpDef` when it is next touched.
- Extension ops are still looked up in `ext::ExtensionRegistry` before the table. One lookup that returns either kind gives built-in and extension ops the same dispatch path.
- `inspect`, `score` and `undo` are dispatched by name inside `Exec::Runtime` because they need the model cache or the transaction log; an executor that receives the runtime context removes those names.

After that, adding an op is one row plus one schema definition.

Path fields follow the same idea: mark them in the schema (`"x-path": "in" | "out"`) and derive `ops::resolve` (27 hand-listed names at `src/ops.rs:513`), `validate::collect_input_paths` and batch dependency scanning from that mark.

### Stage 3 — Typed `shot` request and downward-only types

```rust
pub struct ShotRequest { /* actors, camera, lights, film, vfx, output, renderer … */ }
impl ShotRequest {
    pub fn parse(j: &J) -> R<Self>;          // once, after schema validation and scene hooks
    pub fn tracks_only(&self) -> bool;
    pub fn dimensions(&self) -> (usize, usize);
}
```

- `validate`, `jobs`, `film` and `server` take `&ShotRequest` instead of calling back into `shot`.
- `View` and `NEAR` move from `shot.rs` to `render_types`, so `gpu::pipeline` no longer imports `shot`.
- Inspect reporting (rig map, mesh health) moves out of `model.rs`, so the data type no longer imports `rig`, `mesh_health` and `tx`.
- `SceneSynthesisHook` keeps rewriting raw JSON before the parse; no extension change.
- The same pattern is then applied to `score`, `clip-edit` and `silhouette-fit`, in that order of field count.

### Stage 4 — Scene IR and render backends

```text
ShotRequest ─plan─▶ ShotPlan ─per frame─▶ SceneFrame ─▶ RenderBackend ─▶ FrameSink
                    models, timelines,     posed meshes,    CpuBackend      png_seq, ffmpeg,
                    camera track, vfx      lights, view,    GlBackend       replay, probe
                                           vfx draw list
```

```rust
pub trait RenderBackend {
    fn supports(&self, plan: &ShotPlan) -> Result<(), FallbackReason>;
    fn render(&mut self, frame: &SceneFrame) -> R<FrameBuffers>;
}
```

- `shot::execute` becomes the loop that wires these. `impl Frame` becomes `CpuBackend`; `build_gpu_shot_setup` and `prepare_gpu_frame` (about 900 lines of `shot.rs`) move behind `GlBackend`; `render_frame_inner` splits by pass.
- The CPU/GPU fallback decision, now inside `execute`, becomes `supports()` and still reports `renderer_fallback`.
- `render.rs` (`start`, `sheet`, `compare`, `trails`), `shell.rs`, `motion_sheet.rs` and `framing.rs` can build a `SceneFrame` instead of owning camera and raster setup.
- Extension API v2, the one deliberate public change: `RenderPassHook` describes a pass (shader source, uniforms, stage) without touching `Gl`; the raw-`Gl` trait stays for one release. This is what allows a Metal backend on macOS or a path-traced CPU backend.
- Carried over from the earlier list: a static-scene geometry and shadow cache in the daemon, keyed on the `ShotPlan` hash.

### Stage 5 — Layout the compiler can enforce

- Directories by discovery domain plus `core/` (json, math, image, img_decode, model, buffers, noise, parallel), `platform/` (everything behind `cfg(target_os)`), `runtime/` (server, jobs, batch, autostart, tx) and `cli/` (argument parsing now in `lib.rs`, the autotune gate).
- Only if build time or layering still hurts after that: a Cargo workspace of path crates (`formframe-core`, `-mesh`, `-motion`, `-render`, `-runtime`, facade `formframe`). It keeps zero external crates, makes upward imports a compile error, and rebuilds only the touched crate instead of one 100k-line crate at `codegen-units = 1`.

### Independent items (any time)

1. `media` module: one owner for ffmpeg / ffprobe lookup, safety flags, encoder choice and child tracking.
2. Remove `build.rs`: embed `job.schema.json` as written and parse it once in `discovery::schema()`.
3. Workflow templates and look presets as embedded JSON files; then `FORMFRAME_PRESETS_DIR` for user preset packs (carried over).
4. Publish per-platform binaries, including Forma for macOS and Linux (carried over), as CI release assets and stop committing `bin/formframe.exe`.
5. Generate the op tables in `AGENTS.md`, the READMEs and `docs/ai` from `tool index`, or drop the counts from prose.

### Deliberately not proposed

- Merging the per-file hash and noise helpers into `src/noise/` wholesale: renders are deterministic and every look would shift. Migrate a helper only when its look is being reworked.
- Generating the schema from Rust types: it needs a derive macro (an external crate or a second build step) and the schema is the public contract. It stays the source; Stage 3 parsers are checked against it.
