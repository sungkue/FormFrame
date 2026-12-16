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
