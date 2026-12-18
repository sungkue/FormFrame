# FormFrame CLI guide

## Photoreal setup for AI agents

When the user asks for a photoreal render, handle setup yourself. Do not ask them to identify their hardware, choose a backend, run build commands or select presets. Static GLB scenes and camera motion are supported.

### Fast path

1. Run `formframe path --runtime` once. In a Windows checkout try `.\bin\formframe.exe` if the command is missing. Use the same executable for both calls below. Avoid scanning build trees or inspecting the same model twice.
2. Save `{"model":"scene.glb"}` as shot.json. For a night request use `{"model":"scene.glb","lighting":"night"}`. Omit camera, ev and path_materials initially. Use descriptive material names on the actual light surfaces. An adjacent env.hdr supplies the environment.
3. Run `formframe shot shot.json --photoreal on --dry-run`, then `formframe shot shot.json --photoreal on`. Inspect film.png or film.mp4 and timelog.json in the reported folder. Check backend, settings.scene_cache, settings.scratch, settings.auto_camera and settings.exposure_meter. Check the picture for obstructions and blown highlights. For a moving eye verify settings.travel_filter. Stop here on success.

### Missing or incompatible runtime

1. Detect OS, CPU architecture and GPU. Resolve the CLI actually in use (command -v formframe or Get-Command formframe), FORMFRAME_PATH_DIR and the pathtrace directory beside the CLI. Check the CLI help for --photoreal. A git pull updates source only. Prefer a matching, working runtime. If the checkout changed, check the CLI, exporter, worker and shader together. Use explicit executable paths and a process-local runtime override to avoid stale installations.
2. **Apple Silicon** (experimental). Check uname -m, sw_vers and system_profiler SPDisplaysDataType. Requires native arm64, macOS 14+ and Metal ray tracing. For a release with formframe, pathtrace/ff-path, worker-metal, travel.dylib and path.metal, run `bash pathtrace/setup-mac.sh` once if setup is missing, then use `./formframe`. From a source checkout without matching binaries, check Homebrew and Xcode Command Line Tools 15+, run `bash pathtrace/build-mac.sh` from the repository root and use `target/release/formframe`. Both scripts include the GPU smoke test. Keep the generated pathtrace directory beside the CLI.
3. **Windows RTX**. Check nvidia-smi and locate render.py, ff-path.exe, worker.exe, device.ptx and travel.dll in the same runtime. For missing or stale artifacts follow the Build and Movie output sections of pathtrace/README.md. Build the Rust binaries and the matching OptiX worker and PTX, prepare video dependencies, point FORMFRAME_PATH_DIR at the complete directory and run `python pathtrace/smoke.py` there. From the source root run `cargo build --release --bin formframe --bin ff-path`, copy target/release/ff-path.exe to pathtrace, run `build-optix.cmd device.cu host.cu device.ptx worker.exe` inside pathtrace and use target/release/formframe.exe with FORMFRAME_PATH_DIR pointing at the absolute pathtrace directory. The build includes travel.dll. A Windows CLI-only archive needs matching source for Path.
4. **Automatic optimizations**. In the selected runtime run `python test_temporal.py --native` (on Mac use `.venv/bin/python3`). The source runtime compiles a missing or stale filter automatically. If the test fails, repair the C++ toolchain or rebuild the complete matching runtime yourself and retry. Keep all optimizations on by default. Do not request independent frames or disable denoising as a setup workaround. For a translating camera verify settings.travel_filter is true in timelog.json. Stills, holds and fixed-eye pans use their own paths.
5. Use the selected CLI for `formframe shot shot.json --photoreal on --dry-run`. This validates inputs only. Run again without --dry-run and inspect the requested PNG or MP4, frame count and timelog.json backend (Metal or OptiX). Use env.hdr beside the job if present. Otherwise automatic daylight or studio lighting applies. Default output uses a fresh shot-photoreal directory.
6. Fix missing prerequisites within your permissions and retry. If blocked by hardware, missing source, credentials or permissions, report the specific blocker and any action only the user can take. Never silently substitute preview rendering. Use --photoreal off when the user requests normal rendering.

Use the binary that matches your checkout. For commands below, replace NAME, OP and PATH with real values.

## Find inputs
- `formframe tool index --json` lists operations and workflows. Licensed add-ins may be unavailable.
- Start from one example if needed: `formframe tool template NAME --minimal --json`. Replace sample paths and values.
- Find a name: `formframe tool search motion blur --limit 3 --json`.
- List keys: `formframe tool index --op OP --fields PATH --json`. Use `--with-result` for possible result keys.
- Check types and units: `formframe tool describe --op shot --fields camera.fov_deg,fps --compact --json`. Use `actors.beats` for array fields. For constraints and detail, use `--full` or drop `--compact`.

## Moving fog and smoke
For low mist, dry ice or a wake around a moving actor, start with `formframe tool template ground_mist --json`. Replace `scene.glb` and position the vents and camera in world metres. Use `shot.vfx_fluid_2d[].volumetric=true` even for dark smoke. Add `colliders` with the moving actor index and radius to stir the fog. Use `fog` for distance haze. Keep `renderer` on `auto`. On a fresh solve check `metrics.cache_events.fluid_compute` to confirm GPU physics. A `fluid_hit` reuses a bake. See [2.5D fog](FLUID_25D.md) for fallback and memory details.

## Run a job
Use UTF-8 JSON with an `op` or a job script. Paths are relative to the job file, or the working directory for stdin (`-`). Default space is +Y up, +Z forward, meters. Field units take precedence.

```sh
formframe submit --dry-run --json job.json
formframe submit --summary shot-report.json --json job.json
formframe make-model eval model.mm -o model.glb --summary model-report.json
```

Dry runs check the plan. Use fresh output paths to preserve originals. Jobs share one automatically started daemon, including `--standalone` and `stream`. Saved inputs and retained rows belong to each stream. Resource flags only configure the daemon at startup. Use distinct output paths for concurrent jobs and reuse unchanged model paths for cache hits.

For shot and make-model jobs, prefer `--summary FILE`. It prints a short response and saves the full original JSON to FILE, a fresh path relative to the working directory. For `make-model eval`, `--overwrite` also replaces an existing report. Keep the report path separate from every input and output. Read needed fields from FILE instead of rerunning. With `--dry-run` it prints the short plan and does not write FILE.

## Read results
Check exit status and `error`, then inspect `result`, warnings and `adjusted`. `metrics` reports resource use. A successful command can report failed QA. The short response is not the full result: check warnings in the saved file. Check actual outputs and measurements. Missing or null values are unknown. Apply proposed changes separately.

## Continuous acting & multi-camera cuts
To shoot one continuous performance from multiple angles without re-creating actors, props, or clips per cut, keep the whole scene in one `shot` and drive camera moves and hard cuts with `camera_keys` (template: `formframe tool template camera_cuts --json`):
- Use `"curve": "ease_in_out"` (or `"linear"`) on a key to smoothly move to the next key, and `"curve": "step"` for an instant hard cut at the next key's `frame` while actor timelines continue uninterrupted (`A -> prop close-up -> A`):

```json
{"op":"shot","fps":24,"start_frame":0,"end_frame":120,"output":"cuts.mp4",
 "actors":[{"label":"hero","model":"character.glb","clip":"Act"},{"label":"prop","model":"prop.glb","offset":[0.4,0.8,0.1]}],
 "camera_keys":[
   {"frame":0,"pos":[0,1.45,3.6],"target":[0,0.95,0],"fov_deg":40,"curve":"ease_in_out"},
   {"frame":35,"pos":[0.5,1.45,3.2],"target":[0,0.95,0],"fov_deg":38,"curve":"step"},
   {"frame":36,"pos":[0.9,1.0,0.9],"target":[0.4,0.8,0.1],"fov_deg":65,"curve":"step"},
   {"frame":72,"pos":[0.5,1.45,3.2],"target":[0,0.95,0],"fov_deg":38}
 ]}
```

- `coverage.cuts` automates 2-actor dialogue framing (`master`/`two`/`ots`/`single`/`insert`) around the A–B line of action and cannot be combined with manual `camera`/`camera_keys`.
- `framing-qa` `cuts` only marks cut spans/boundaries for renderless framing and 180-deg checks; it does not cut or render cameras.
- When chaining separate `shot` jobs with `state_out` -> `initial_state` and `actors[].inherit_state: true`, FormFrame transfers clock, actor root `pos`/`yaw_deg`, proximity triggers, and unkeyed lights/materials—not full skeletal joint poses or 6-DOF/cloth simulation states.

## Contact scope, hand preservation & external set penetration QA
- **Inspecting or locking wrist adjustments**: `character_contacts` (auto for `script`/`staging`/`seat`/`locomotion`, or explicit `true`) enforces joint limits, torso self-collision (`self_hit`), and elbow stabilization even on single-actor clips. Check `result.acting.contacts.wrist_adjustments` for `max_pos_m`, `max_rot_deg`, `peak_frame`, and exact `reasons` (`joint_limits`, `self_collision`, `elbow_stabilize`, `twist_distribute`, `pickup_ik`, `obstacle_clamp`, `body_shift`, `seat`, `balance_impulse`, `contact_reach`, `two_hand_support`). Set `"preserve_hands": true` or `["L"]`/`["R"]` (on `shot` or `actors[]`) to keep authored wrist/arm poses untouched while keeping body/other-limb contacts active.
- **Contact coverage report (`result.contact_scope`)**: Whenever `character_contacts`, `contact_role`, `preserve_hands`, or `seat` is configured, `shot` reports `result.contact_scope` (also in `--dry-run` `preview`) listing `status` (`active` | `partial` | `disabled`), `checked_characters`, `checked_obstacles`, `checked_pairs`, and `unchecked` actors/nodes with reasons (`character_contacts=false`, `contact_role=ignore`, etc.). Unchecked actors are reported as skipped, not as failures.
- **Multi-actor lip sync (`direct.lips`)**: Pass a single object for one actor or an array of `{actor, node, open, audio, t0, gain, visemes}` objects to drive multiple speaking actors simultaneously from independent WAVs:

```json
{"direct":{"lips":[
  {"actor":0,"node":"Mouth","open":1,"audio":"a.wav","t0":0.25,"gain":0.55},
  {"actor":1,"node":"Mouth","open":1,"audio":"b.wav","t0":1.5,"gain":0.55}
]}}
```

- **Check actor vs external set nodes without merging GLBs**: Use `op: "score"` with `mesh_penetration.external` to test an animated actor clip directly against selected static set/prop nodes (e.g. bedding or counter meshes) without merging files or altering the shot:

```json
{"op":"score","model":"hero.glb","clip":"Act","fps":24,
 "mesh_penetration":{"external":[{"model":"room_set.glb","nodes":["Bed_Sheet","Bed_Blanket"],"offset":[0,0,0]}]}}
```


## Narrow-space IK/support, baked cloth continuity & QA provenance
- **Tight-space reach, foot handoff overlap & AABB vs surface clearance (`score.support_checks`)**: Use `reach_report` / `ik_report` on `shot` (and per-posture knee hints `knee_hint` on beats) to distinguish out-of-reach targets from joint limits, and run `op: "score"` with `support_checks` (without auto-correction) to measure skinned vertex distance in mm against a `box`, `point`, or `external` set node. `mode: "contact"` emits `first_contact_frame` / `liftoff_frame` and pairs feet into `support_handoffs` (`overlap_frames`, `double_airborne_frames`); `mode: "clearance"` separates AABB candidate overlaps (`max_aabb_overlap_mm`, `aabb_only_false_positive_frames`) from real skinned-vertex surface distance (`min_surface_gap_mm`).
- **Baked cloth pin/release & split-render handoff (`score.cloth_checks`)**: For NeDO `cloth_sway` or external pre-baked cloth/strap GLBs, stabilize rest vertices first (`settle_end_frame`), match boundary vertices across segmented meshes with `seam_meshes` (`rest_gap_mm`, `max_gap_mm`), track local edge stretch (`max_edge_stretch_ratio`) and pin/release jumps (`transition_frames`), and export/pass end-state vertex positions when continuing across split shots so straps do not translate rigidly.
- **Actor-space frame jumps & provenance gate (`score.jump_checks`, `provenance`)**: `score` always reports actor-space single-frame joint step/rotation peaks in `detail.frame_jumps` (unaffected by camera cuts) plus `provenance` (`model_sha256`, `clip`, `fps`, `frame_range`). Pass `jump_checks: {"max_pos_cm": 10, "max_rot_deg": 30}` inside `batch` before `shot` with `"only_if_pass": "score_step"` (and match `shot.result.provenance` against `score.result.provenance`) so corrupt or stale clips fail before rendering.

```json
{"op":"batch","steps":[
  {"id":"qa","job":{"op":"score","model":"actor.glb","clip":"Act","fps":24,"output_mode":"gate",
   "jump_checks":{"max_pos_cm":10,"max_rot_deg":30},
   "support_checks":[
     {"label":"foot_l","part":"left_foot","mode":"contact","tolerance_mm":5,"target":{"box":{"min":[-0.3,0.28,-0.2],"max":[0.0,0.30,0.2]}}},
     {"label":"head_wall","part":"head","mode":"clearance","tolerance_mm":5,"target":{"external":{"model":"set.glb","nodes":["Partition"]}}}
   ]}},
  {"id":"render","only_if_pass":"qa","job":{"op":"shot","model":"actor.glb","clip":"Act","fps":24,"output":"out.mp4"}}
]}
```
