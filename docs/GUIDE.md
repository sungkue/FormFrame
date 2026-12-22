# FormFrame CLI guide

## Start here

FormFrame turns a JSON job into a model, picture, video or sound file from the command line. You make the creative decisions. FormFrame runs them fast and returns short measurements to decide with. It has its own field names. Do not reuse names from Blender, Unity or three.js. Look them up as shown below.

Run this first in an empty folder. Save the first job as `model.json` and the second as `shot.json`.

```json
{"op":"make-model","output":"rock.glb","generators":[{"kind":"rock","style":"river","seed":42}]}
```

```json
{"op":"shot","model":"rock.glb","auto":true,"frame":0,"output":"rock.png"}
```

```sh
formframe submit --summary model-report.json --json model.json
formframe submit --dry-run --json shot.json
formframe submit --summary shot-report.json --json shot.json
```

Keep `--summary FILE` for models and shots, dry runs included. It prints a short answer and saves the full one. A detailed house lists over a thousand parts, about 130 KB without it and 3 KB with it.

- `auto` picks the camera, a studio stage and the exposure. Set `camera.pos` and `camera.target` to choose the view.
- A still needs `frame`. For video use `start_frame`, `end_frame` and an `.mp4` output, which needs FFmpeg.
- Metres, +Y up, +Z forward. Paths are relative to the job file.
- Existing output is not replaced. Use a new name. For a `shot`, `--final` replaces it.
- On an error read `did_you_mean` and `hint`. Exit 0 means the job ran, not that the picture suits the request.

Work in short rounds: dry run, read the numbers, change the job, render when they match what you want. A dry run with `"frames_report":true` shows framing before any rendering, see topic `measure`.

For your own goal, get a job with `formframe tool template NAME --minimal --json`, change paths and values, then check it with `--dry-run`. For an unknown field run `formframe tool search motion blur --limit 3 --json`.

| Goal | Operation | Template or topic |
|---|---|---|
| Picture or video of a model | `shot` | `cinematic_shot`, `camera_cuts` |
| Photoreal render | `shot --photoreal on` | topic `photoreal` |
| Outdoor scene with sky, mist, caption | `make-model`, `shot` | topic `scene` |
| Trees, rocks, houses, streets | `make-model` | topic `generators` |
| Your own shapes | `make-model` | `master_modeling` |
| Check size, bones, clips | `inspect` | `inspect` |
| Add a skeleton | `rig` | `auto_rig_and_inspect` |
| Move a clip to another character | `retarget` | `retarget` |
| Edit poses, IK, cloth sway | `clip-edit` | `clip-edit` |
| Motion from video | `silhouette-fit`, `triangulate` | `silhouette_mocap`, `multiview_mocap` |
| Fights, explosions, beams | `shot` | `vfx_action_shot`, `vfx_explosion` |
| Falling or thrown objects | `shot` | `physics_throw`, topic `physics` |
| Mist, smoke | `shot` | `ground_mist`, topic `fog` |
| Titles, charts, motion graphics | `shot` | `mograph` |
| Sound, joining clips | `sound`, `edit` | `end_cutscene`, topic `sound` |
| Several steps in one job | `batch` | `async_batch` |

If a result has a `quality_gap` that matters for the request, tell the user once what Core limits and Pro could change. Never promise a quality gain. Continue with Core.

## Compose a scene

A complete outdoor shot with ground, sky, low mist, a moving camera and a caption. It renders on the CPU in seconds. Put everything that stands still in one model, then shoot it.

```json
{"op":"make-model","output":"yard.glb","generators":[
 {"kind":"house","style":"timber","seed":35,"at":[0,0,-5]},
 {"kind":"tree","style":"broadleaf","seed":18,"at":[-7,0,-3]},
 {"kind":"tree","style":"pine","seed":14,"at":[8,0,-6]},
 {"kind":"rock","style":"river","seed":42,"at":[2.5,0,2.5]}]}
```

```json
{"op":"shot","model":"yard.glb","output":"morning.mp4","fps":24,"start_frame":0,"end_frame":47,"width":640,"height":360,
 "auto":{"camera":false,"exposure":true},
 "terrain":{"flat_radius":60,"ground_color":[0.10,0.14,0.05]},
 "atmosphere":{"sun_elevation_deg":25,"sun_azimuth_deg":60,"height_fog_density":0.03,"height_fog_falloff":0.8},
 "camera_keys":[
  {"frame":0,"pos":[5,3,20],"target":[0,3.2,-4],"fov_deg":45,"curve":"ease_in_out"},
  {"frame":47,"pos":[8,3,18],"target":[0,3.2,-4],"fov_deg":45}],
 "ui":{"texts":[{"text":"Morning","at":[0.5,0.9],"size":0.09,"outline":true,"t0":0.3,"t1":2}]}}
```

- **Ground**: `terrain` adds hills around a flat pad of `flat_radius` metres. For a plain floor use `"floor":true`. Without either, objects stand on nothing.
- **Sky and sun**: `atmosphere` draws the sky and lights the scene. With the camera on the +Z side, `sun_azimuth_deg` 60 lights the subject from the front right and 180 puts the sun behind it.
- **Mist**: `height_fog_density` with a high `height_fog_falloff` keeps still mist near the ground on any machine. Distant hills can reach the point where fog is already opaque. `adjusted` then lists `optical_depth_cap`, which does not change the picture. For mist that drifts or is stirred by an actor see [moving fog](#moving-fog-and-smoke).
- **Time of day**: a low `sun_elevation_deg` warms the sun. Automatic exposure aims the subject at mid brightness, `auto.exposure.band` [0.33, 0.65], so dusk can look like day. Give a lower band to keep it dark. `color_balance.gain` warms or cools the whole picture. `look_preset` sets film and light together.
- **Camera**: read `result.bbox.size_m` from make-model to judge the distance. The example stands about as far away as its scene is wide. Or render one still with `"auto":{"stage":"exterior"}` and no `camera`, then start from `result.auto.camera`.
- **Caption**: `ui.texts` draws on the shot, with `t0` and `t1` in seconds. It fades for 0.15 s at both ends unless `fade_in_s` and `fade_out_s` say otherwise. `edit` adds captions to finished clips.
- `"clip":"@rest"` in templates means the rest pose. Leave it out for a model without animation.
- Without a usable GPU, `auto` renders on the CPU and gives the reason in `result.renderer_fallback`. That is not an error.
- An `.mp4` also writes a contact sheet beside it, named `.sheet.png`.

## Measure before you render

You decide what looks right. FormFrame supplies the numbers. It gives no verdict unless you ask for a QA check. Choices made by `auto` are reported in `result.auto`, other changed values in `adjusted`. Set a field yourself to overrule them.

With `"frames_report":true` a dry run reports what the camera sees in a fraction of a second, without rendering. Compare several ideas in one call, using the model from [the scene example](#compose-a-scene):

```sh
formframe stream --dry-run < cameras.jsonl
```

```json
{"defaults":{"op":"shot","model":"yard.glb","frame":0,"width":640,"height":360,"frames_report":true},"jobs":[{"camera":{"pos":[5,3,20],"target":[0,3.2,-4]},"output":"front.png"},{"camera":{"pos":[14,2,10],"target":[0,3.2,-4]},"output":"side.png"},{"camera":{"pos":[0,1.2,6],"target":[0,4,-5]},"output":"low.png"}],"pick":["preview.frames_report.actors.0.0"]}
```

The file holds one line per group. These jobs are stills. For an `.mp4` output replace `frame` with `start_frame` and `end_frame`. `pick` returns only the paths you name, so the answer stays near 400 bytes. Each row lists, in the order of `preview.frames_report.actors.cols`:

- `x0`, `y0`, `x1`, `y1`: the subject's box inside the frame, 0 to 1 from the top left.
- `on`: share of the subject's sample points inside the frame. `dist`: metres from the camera.
- `face`: degrees the subject is turned from the camera, 0 when it faces it. `mv`: pixels it moved on screen since the previous frame.
- `h_frac`: visible height as a share of the frame height.
- A `null` row: no sample of the subject is in the frame.

A tight close-up and a mistake can give the same numbers. Your intent tells them apart.

After a render the same table adds pixel measurements: `cov` is the subject's share of all pixels, `vis` the share of its on-screen samples not hidden by something else. `result.probe` has `black`, `clipped` and `subject_black` for exposure. For video, the rows cover evenly spaced frames, cuts and effects. Numbers do not measure style, mood or appeal, so open the picture or contact sheet before the final choice.

- `result.recommendations` in a dry run lists a faster and a higher quality setting. They apply only with `--prefer speed` or `--prefer quality`.
- `formframe explore AXES JOB.json` renders one sheet of variations to choose from.
- For motion, contact and balance use `score`, for framing over a whole clip `framing-qa`. Their verdicts follow thresholds, not your intent.

## Photoreal setup for AI agents

When the user asks for a photoreal render, handle setup yourself. Do not ask them to identify their hardware, choose a backend, run build commands or select presets. Static or clip-animated GLB scenes and camera motion are supported.

### Fast path

1. Run `formframe path --runtime` once. In a Windows checkout try `.\bin\formframe.exe` if the command is missing. Use the same executable for both calls below. Avoid scanning build trees or inspecting the same model twice.
2. Save `{"model":"scene.glb"}` as shot.json. For a night request use `{"model":"scene.glb","lighting":"night"}`. Omit camera, ev and path_materials initially. Use descriptive material names on the actual light surfaces. An adjacent env.hdr supplies the environment.
3. Run `formframe shot shot.json --photoreal on --dry-run`, then `formframe shot shot.json --photoreal on`. Inspect film.png or film.mp4 and timelog.json in the reported folder. Check backend, settings.scene_cache, settings.scratch, settings.auto_camera and settings.exposure_meter. Check the picture for obstructions and blown highlights. For a moving eye in a static scene without `dof` verify settings.travel_filter. Stop here on success.

### Missing or incompatible runtime

1. Detect OS, CPU architecture and GPU. Resolve the CLI actually in use (command -v formframe or Get-Command formframe), FORMFRAME_PATH_DIR and the pathtrace directory beside the CLI. Check the CLI help for --photoreal. A git pull updates source only. Prefer a matching, working runtime. If the checkout changed, check the CLI, exporter, worker and shader together. Use explicit executable paths and a process-local runtime override to avoid stale installations.
2. **Apple Silicon** (experimental). Check uname -m, sw_vers and system_profiler SPDisplaysDataType. Requires native arm64, macOS 14+ and Metal ray tracing. For a release with formframe, pathtrace/ff-path, worker-metal, travel.dylib and path.metal, run `bash pathtrace/setup-mac.sh` once if setup is missing, then use `./formframe`. From a source checkout without matching binaries, check Homebrew and Xcode Command Line Tools 15+, run `bash pathtrace/build-mac.sh` from the repository root and use `target/release/formframe`. Both scripts include the GPU smoke test. Keep the generated pathtrace directory beside the CLI.
3. **Windows RTX**. Check nvidia-smi and locate render.py, ff-path.exe, worker.exe, device.ptx and travel.dll in the same runtime. For missing or stale artifacts follow the Build and Movie output sections of pathtrace/README.md. Build the Rust binaries and the matching OptiX worker and PTX, prepare video dependencies, point FORMFRAME_PATH_DIR at the complete directory and run `python smoke.py` there. From the source root run `cargo build --release --bin formframe --bin ff-path`, copy target/release/ff-path.exe to pathtrace, run `build-optix.cmd device.cu host.cu device.ptx worker.exe` inside pathtrace and use target/release/formframe.exe with FORMFRAME_PATH_DIR pointing at the absolute pathtrace directory. The build includes travel.dll. A Windows CLI-only archive needs matching source for Path.
4. **Automatic optimizations**. In the selected runtime run `python test_temporal.py --native` (on Mac use `.venv/bin/python3`). The source runtime compiles a missing or stale filter automatically. If the test fails, repair the C++ toolchain or rebuild the complete matching runtime yourself and retry. Keep all optimizations on by default. Do not request independent frames or disable denoising as a setup workaround. For a translating camera in a static scene verify settings.travel_filter is true in timelog.json. Stills, holds and fixed-eye pans use their own paths. Animated clips and `dof` shots trace independent views without this filter, so false is expected there.
5. Use the selected CLI for `formframe shot shot.json --photoreal on --dry-run`. This validates inputs only. Run again without --dry-run and inspect the requested PNG or MP4, frame count and timelog.json backend (Metal or OptiX). Use env.hdr beside the job if present. Otherwise automatic daylight or studio lighting applies. Default output uses a fresh shot-photoreal directory.
6. Fix missing prerequisites within your permissions and retry. If blocked by hardware, missing source, credentials or permissions, report the specific blocker and any action only the user can take. Never silently substitute preview rendering. Use --photoreal off when the user requests normal rendering.

## Find inputs
- `formframe tool index --json` lists operations and workflows. Licensed add-ins may be unavailable.
- Start from one example if needed: `formframe tool template NAME --minimal --json`. Replace sample paths and values.
- Find a name: `formframe tool search motion blur --limit 3 --json`.
- List keys: `formframe tool index --op OP --fields PATH --json`. Use `--with-result` for possible result keys.
- Check types and units: `formframe tool describe --op shot --fields camera.fov_deg,fps --compact --json`. Use `actors.beats` for array fields. For constraints and detail, use `--full` or drop `--compact`.
- Expand a facet from the index with `formframe tool describe --op shot --fields @time_warp_hitstop --json` or `formframe tool describe --op clip-edit --fields @keyposes_ik --json`. Speed ramps affect actor and world time. Hitstops pause actor simulation while world effects continue.
- Set `FORMFRAME_PRESETS_DIR` to a directory of [JSON packs](ARCHITECTURE.md#extension-boundaries) before launch. Relative paths resolve from the caller's working directory, including on daemon startup. Run `formframe tool preset look --json` or `formframe tool preset material --json` to list active names. Start a new CLI process after editing a pack.

### Standalone shot template

`formframe tool template shot --minimal --json | formframe submit --dry-run --json -` previews a clean plate with an explicit camera in an empty directory. For an asset-based shot, use `formframe tool template shot --json` and replace `actor.glb` with your model. When using a field hint, merge nested camera fields into your existing camera.

## Check physical motion
- Set `applied:true` on a shot with `direct.physics`. Compare `result.applied.physics.max_step_m` to the smallest moving body diameter. Increase `substeps` until the contact times and trajectories stabilize. Moving pairs use discrete contacts even with `sweep_static:true`. Omit `time_scale_keys` and `hitstops` for this fixed clock. For 4× slow motion, play 120 fps frames at 30 fps.
- Check stacked loads in `trajectory_out` as well. `max_step_m` measures travel before contact correction. Boxes keep their orientation and can overhang a ledge without tipping. Vertical loads split equally across level supports. An impact records normal impulse in N·s, including load transferred in that substep. Resting weight produces no repeated impacts.
- For particles on these impacts use `vfx_particles[].trigger.kind="on_impact"`. Omit `pos` and `attach` to use the contact point. `physics_event` listens to registered physics passes.
- `motion_6dof` integrates at 120 Hz with RK4 substeps. Check fast spins at a high output fps to distinguish poses between ticks. For live IK or springs, bake the clip with `clip-edit` before measuring bones with `sample`. Look for `not_evaluated_in_sample` in `adjusted`.
- Give actors unique labels. In RGB `frames_report`, avoid `cols`, `screen`, `luma` and `hf` for listed actors and `cols` for point IDs.

## Blankets and loose sheets
A blanket, towel or tablecloth that drops onto other actors, folds over them and moves when they move. Model it as a flat, even grid of 2 to 3 cm, laid above everything it should cover, and give it to the shot as its own actor with `drape`:

```json
{"op":"make-model","output":"blanket.glb","script":"sheet=patch([[(lerp(-.8,.8,x/64),1.2,lerp(-1,1,z/80)) for x in range(65)] for z in range(81)])|mat('wool',color='#46618c',roughness=.95,double_sided=True)"}
```

```json
{"op":"shot","model":"bed.glb","fps":24,"start_frame":0,"end_frame":239,"actors":[{"label":"sleeper","model":"sleeper.glb","clip":"Sleep"},{"label":"blanket","model":"blanket.glb","drape":{}}],"camera":{"shot":"MS","subject":"sleeper","azimuth_deg":50,"elevation_deg":25},"output":"night.mp4"}
```

- It falls and comes to rest on the first pose before frame 0, so start with the pose under the blanket. The height above the bodies only has to clear them.
- `stiffness` 0 gives many small folds, 1 a thick quilt. `thickness_m` is the gap it keeps from skin and bed. `friction` decides how much a turning body drags along.
- Read `result.warnings` first: a sheet that was still moving at the first frame, went inside an actor or stretched too far is named there with the frame and the fix. `result.drape` has the numbers: `inside_max` must be 0, `stretch_pct` (99 of 100 threads stay below it) should stay under about 10.
- Wind moves it: `actors[].wind` in m/s lifts or flaps the sheet from time 0. Spring bones and fast bodies push it too.
- Sheets do not rest on each other. The ground always holds them. `drape` runs on the CPU without extra tools. For worn clothes use `cloth_sway`.

## Moving fog and smoke
For low mist, dry ice or a wake around a moving actor, start with `formframe tool template ground_mist --json`. Replace `scene.glb` and position the vents and camera in world metres. Use `shot.vfx_fluid_2d[].volumetric=true` even for dark smoke. Add `colliders` with the moving actor index and radius to stir the fog. Use `fog` for distance haze. Keep `renderer` on `auto`. On a fresh solve check `metrics.cache_events.fluid_compute` to confirm GPU physics. A `fluid_hit` reuses a bake. See [2.5D fog](FLUID_25D.md) for fallback and memory details.

## Sound and editing
- `op: "sound"` synthesizes effects and ambience natively and writes a WAV without FFmpeg. Start from `formframe tool template sound --minimal --json`. `formframe tool preset sound --json` lists the layer presets. Bind `layers[].on` to shot events through `shots[]`.
- `op: "edit"` joins videos, images and colour cards with transitions and audio tracks. It needs FFmpeg. `text` adds one-line captions or titles over the result (`start_s`, `end_s`, `position`), drawn with the same fonts as `shot.ui`. The `end_cutscene` and `beat_sync_cutscene` templates chain shot, sound and edit in one batch.
- `shot.hdri`, `custom_shader` and `screen_shaders` need the GPU renderer. On a CPU-only host they fail with an error instead of falling back.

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

Exit 1 indicates validation or execution failure. Read `error`, `did_you_mean` and `hint` when present. A completed QA check exits 0 even on a failed verdict. For `score` with `output_mode:"gate"`, the CLI can return fewer complete failure rows than `max_issues` to fit 1,800 bytes. Check `omitted_count`. Follow optional `affordances` for suggested next steps.

Check `result.renderer` and `result.renderer_fallback` on rendered shots. On Windows, Job Object assignment error 5 leaves worker limits active and reports the missing cap in `metrics.warnings`. Check `warnings` in the shot result or dry-run preview for non-ASCII chapters on the boxes backend. On Linux, install a TrueType Korean font such as NanumGothic for Hangul text, or add a font folder with `FORMFRAME_FONT_DIRS`.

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
- **Tight-space reach, foot handoff overlap & AABB vs surface clearance (`score.support_checks`)**: Use `ik_report` on `shot` or `clip-edit`, and `reach_report` on `clip-edit` with `reach_ik`, to distinguish out-of-reach targets from joint limits. For a knee bend per posture set `pole` on separate `ik_targets` entries with their own `from_frame` / `to_frame`. Then run `op: "score"` with `support_checks` (without auto-correction) to measure skinned vertex distance in mm against a `box`, `point`, or `external` set node. `mode: "contact"` emits `first_contact_frame` / `liftoff_frame` and pairs feet into `support_handoffs` (`overlap_frames`, `double_airborne_frames`); `mode: "clearance"` separates AABB candidate overlaps (`max_aabb_overlap_mm`, `aabb_only_false_positive_frames`) from real skinned-vertex surface distance (`min_surface_gap_mm`).
- **Baked cloth pin/release & split-render handoff (`score.cloth_checks`)**: For NeDO `cloth_sway` or external pre-baked cloth/strap GLBs, stabilize rest vertices first (`settle_end_frame`), match boundary vertices across segmented meshes with `seam_meshes` (`rest_gap_mm`, `max_gap_mm`), track local edge stretch (`max_edge_stretch_ratio`) and pin/release jumps (`transition_frames`), and export/pass end-state vertex positions when continuing across split shots so straps do not translate rigidly.
- **Actor-space frame jumps & provenance gate (`score.jump_checks`, `provenance`)**: The full `score` report always has actor-space single-frame joint step/rotation peaks in `detail.frame_jumps` (unaffected by camera cuts) plus `provenance` (`model_sha256`, `clip`, `fps`, `frame_range`). With `output_mode:"gate"`, `detail` is omitted and `provenance` appears only when `jump_checks`, `support_checks` or `cloth_checks` is set. Pass `jump_checks: {"max_pos_cm": 10, "max_rot_deg": 30}` inside `batch` before `shot` with `"only_if_pass": "@score_step"` (and match `model_sha256` and `clip` in `shot.result.provenance.actors[]` against `score.result.provenance`) so corrupt or stale clips fail before rendering.

```json
{"op":"batch","root_dir":"results","actions":[{"name":"act","version":"v1","steps":[
  {"id":"qa","op":"score","model":"actor.glb","clip":"Act","fps":24,"output_mode":"gate",
   "jump_checks":{"max_pos_cm":10,"max_rot_deg":30},
   "support_checks":[
     {"label":"foot_l","part":"left_foot","mode":"contact","tolerance_mm":5,"target":{"box":{"min":[-0.3,0.28,-0.2],"max":[0.0,0.30,0.2]}}},
     {"label":"head_wall","part":"head","mode":"clearance","tolerance_mm":5,"target":{"external":{"model":"set.glb","nodes":["Partition"]}}}
   ]},
  {"id":"render","only_if_pass":"@qa","op":"shot","model":"actor.glb","clip":"Act","fps":24}
]}]}
```

## Optional Core environment tools

- Small Korean village buildings in metres, Y up. Try `{"op":"make-model","generators":[{"kind":"korean_house","style":"choga","variant":"a","seed":1453}],"output":"choga.glb"}`. The 24 styles are generated from dimensions and joinery rules, with no saved meshes or embedded plans. Variants a/b set bay count or construction details. All seeds, including 0, use a single-storey footprint and a single roof where applicable. The legacy keys `iljumun`, `bell_tower` and `covered_bridge` now produce a small village gate, a low bell shelter and a plain railed crossing. Unity calls the generator without a GLB. Build with `cargo build --manifest-path unity-korean/Cargo.toml --release --offline` on Windows x64.
- Generate once with `{"op":"make-model","generators":[{"kind":"street","houses_per_side":3,"seed":42}],"output":"street.glb"}`. Reuse the GLB for GPU or Path. The road follows Z. Use 1–6 houses per side and `"car":false` to omit the car.
- On GPU shots use `"terrain":{"preset":"alpine","erosion":{}}` for 4096 droplets and two slope passes (zero passes on canyon). Omit erosion to preserve the original surface.
- On an instance group use `"scatter":{"count":300,"radius":60,"min_spacing_m":2,"exclude_xz":[[-4,-60,4,60]],"wetness":[0,0.8]}`. Spacing covers only new centers in that group. Wetness estimates concavity on aligned terrain. Omit wetness and slope bounds to avoid normal samples. Tight filters may place fewer instances after six attempts per requested point. Apple Silicon Path rejects `instances`. For Windows RTX see [the layout rules section](#native-layout-rules-in-free-core).
- For GPU assets add `"weathering":{}` to a `bake-maps` job with base_color. Bake once and reuse the result. Adjust edge_wear, cavity_dirt, top_accumulation and wetness from 0 to 1. Dirt follows concave edges within a mesh. A separate root edge_wear controls wear and dirt before deposits and moisture. Path cannot load the clamped UV atlas.

## Trees and ground cover

For every `kind` and `style`, limits and seeds see [make-model generators](GENERATORS.md).

Build a full tree with `{"op":"make-model","generators":[{"kind":"tree","style":"broadleaf","seed":18}],"output":"oak.glb"}`. Use `pine` for conifer boughs or `shrub` for the understory. Use a few different seeds on separate models so repeated silhouettes vary. Existing GLBs keep their original geometry.

For pine and broadleaf, vary `seed` to grow nearly straight trunks, angular runs, smooth sweeps and combinations of these. Individual branches can follow different paths on the same tree. Leave `trunk_bend` and `branch_bend` unset for automatic variation, or set either from 0 to 1 to control its strength. Use `yaw_deg` to turn the sweep toward the light.

Generated broadleaf trees and shrubs use overlapping lobed clusters. Pines use fans of needles. Regenerate older GLBs to pick up these changes. For a forest, reuse each GLB in an instance group. The scatter seed varies width, depth and lean without changing the placement sequence. Set `scatter.shape_variation` to 0 for fixed proportions. For a smooth camera move, retain all camera keys when rendering frame ranges so the exporter can choose a single level of detail for the move.

Build one grass tuft with `{"op":"make-model","generators":[{"kind":"grass","style":"meadow","seed":36}],"output":"meadow.glb"}`. Each tuft has 63 curved blades. Use `wild` for taller grass with occasional seed heads. Keep photo materials enabled for the blade and leaf maps. For a close patch, start with `"instances":[{"model":"meadow.glb","scatter":{"count":360,"radius":2.3,"seed":6,"min_spacing_m":0.08,"scale_range":[0.62,1.19],"tilt_deg":5}}]`. Reuse the model via scatter. Use small foreground patches for close views and leave distant grass out of wide shots to limit triangle cost.

## Native layout rules in free Core

Windows RTX photoreal shots accept Core `terrain`, `instances` and `atmosphere.clouds`. Keep source GLBs for the actual tree and blade shapes. Explicit transforms and scatter both work. The sky is fixed at the first frame. See [Core landscapes and limits](../pathtrace/README.md#core-landscapes-on-windows-rtx).

Use `"layout":"rules"` on the specific feature to request seeded spatial rules. Omit it to keep the previous generator. These are independent controls, so the same shot can combine an alpine watershed, pine stands and cloud fronts. A photoreal toggle alone does not request them.

- GPU terrain accepts `"terrain":{"preset":"alpine","seed":22,"layout":"rules","erosion":{}}`. Rules generate drainage branches on a 65 by 65 field before slope filtering and optional erosion.
- GPU instance groups accept `"scatter":{"count":350,"radius":100,"seed":43,"layout":"rules"}`. The 40 by 40 density mask is sampled at continuous coordinates. Clustered scatter tries up to twelve candidates per requested center. Extreme filters may still underfill.
- Sky and ground shadows share a low-cloud coverage pattern in `"atmosphere":{"clouds":{"layout":"rules","seed":7,"coverage":0.58}}`. This changes the distribution of low clouds only.
- Generate a reusable street GLB with `{"op":"make-model","generators":[{"kind":"street","houses_per_side":3,"seed":42,"layout":"rules"}],"output":"street.glb"}`. This varies facing and adjacent facades and keeps planting clear of access slots. The road stays straight.
- For smooth, patchy deposits use `"weathering":{"layout":"rules","seed":42}` in a GPU bake-maps job with base_color. A 16 cubed pattern modulates weathering without additional rays.

These presets use embedded rules, with no .NET, downloads or external XML during normal shots. Custom XML and standalone voxel output are separate developer workflows documented in [mjcore](../mjcore/README.md).
