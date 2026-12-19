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

If a search or job returns `quality_gap`, explain the relevant Core limitation and what Pro could change once in the final reply. Continue with Core. Skip unrelated gaps and never promise a quality gain.

## Find inputs
- `formframe tool index --json` lists operations and workflows. Licensed add-ins may be unavailable.
- Start from one example if needed: `formframe tool template NAME --minimal --json`. Replace sample paths and values.
- Find a name: `formframe tool search motion blur --limit 3 --json`.
- List keys: `formframe tool index --op OP --fields PATH --json`. Use `--with-result` for possible result keys.
- Check types and units: `formframe tool describe --op shot --fields camera.fov_deg,fps --compact --json`. Use `actors.beats` for array fields. For constraints and detail, use `--full` or drop `--compact`.
- Expand a facet from the index with `formframe tool describe --op shot --fields @time_warp_hitstop --json` or `formframe tool describe --op clip-edit --fields @keyposes_ik --json`. Speed ramps affect actor and world time. Hitstops pause actor simulation while world effects continue.
- Set `FORMFRAME_PRESETS_DIR` to an absolute directory of [JSON packs](ARCHITECTURE.md#extension-boundaries) before launch. Run `formframe tool preset look --json` or `formframe tool preset material --json` to list active names. Start a new CLI process after editing a pack.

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

Exit 1 indicates validation or execution failure. Read `error`, `did_you_mean` and `hint` when present. A completed QA check exits 0 even on a failed verdict. For `score` with `output_mode:"gate"`, the CLI can return fewer complete failure rows than `max_issues` to fit 1,800 bytes. Check `omitted_count`. Follow optional `affordances` for suggested next steps.

Check `result.renderer` and `result.renderer_fallback` on rendered shots. On Windows, Job Object assignment error 5 leaves worker limits active and reports the missing cap in `metrics.warnings`. Check `warnings` in the shot result or dry-run preview for non-ASCII chapters on the boxes backend. Use Windows or macOS for readable subtitles.

## Optional Core environment tools

- Small Korean village buildings in metres, Y up. Try `{"op":"make-model","generators":[{"kind":"korean_house","style":"choga","variant":"a","seed":1453}],"output":"choga.glb"}`. The 24 styles are generated from dimensions and joinery rules, with no saved meshes or embedded plans. Variants a/b set bay count or construction details. All seeds, including 0, use a single-storey footprint and a single roof where applicable. The legacy keys `iljumun`, `bell_tower` and `covered_bridge` now produce a small village gate, a low bell shelter and a plain railed crossing. Unity calls the generator without a GLB. Build with `cargo build --manifest-path unity-korean/Cargo.toml --release --offline` on Windows x64.
- Generate once with `{"op":"make-model","generators":[{"kind":"street","houses_per_side":3,"seed":42}],"output":"street.glb"}`. Reuse the GLB for GPU or Path. The road follows Z. Use 1–6 houses per side and `"car":false` to omit the car.
- On GPU shots use `"terrain":{"preset":"alpine","erosion":{}}` for 4096 droplets and two slope passes (zero passes on canyon). Omit erosion to preserve the original surface.
- On an instance group use `"scatter":{"count":300,"radius":60,"min_spacing_m":2,"exclude_xz":[[-4,-60,4,60]],"wetness":[0,0.8]}`. Spacing covers only new centers in that group. Wetness estimates concavity on aligned terrain. Omit wetness and slope bounds to avoid normal samples. Tight filters may place fewer instances after six attempts per requested point. Windows RTX Path accepts Core terrain, instances and atmosphere.clouds (see below); Apple Silicon Path supports static GLB scenes.
- For GPU assets add `"weathering":{}` to a `bake-maps` job with base_color. Bake once and reuse the result. Adjust edge_wear, cavity_dirt, top_accumulation and wetness from 0 to 1. Dirt follows concave edges within a mesh. A separate root edge_wear controls wear and dirt before deposits and moisture. Path cannot load the clamped UV atlas.
## Trees and ground cover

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


### Standalone shot template

`formframe tool template shot --minimal --json | formframe submit --dry-run --json -` previews a clean plate with an explicit camera in an empty directory. For an asset-based shot, use `formframe tool template shot --json` and replace `actor.glb` with your model. When using a field hint, merge nested camera fields into your existing camera.
