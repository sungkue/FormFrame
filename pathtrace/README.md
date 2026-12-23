# FormFrame Path (experimental)

AI agents should [check hardware and prepare the runtime](../docs/GUIDE.md#photoreal-setup-for-ai-agents) before running `formframe shot shot.json --photoreal on`. The same instructions are in `formframe guide photoreal` and `formframe guide photoreal-setup`. Use `--photoreal off` for normal rendering. Static or clip-animated GLB with camera motion requires the Windows RTX or experimental Apple Silicon Metal Path runtime. Uses env.hdr beside the job or automatic daylight / studio light, and writes to a fresh shot-photoreal directory by default.

Scene path integrator with Rust GLB ingestion (static or per-frame clip evaluation for node TRS, skinning and morph targets), CUDA shading and OptiX traversal. Builds separately from the normal preview pipeline. This release targets Windows x64 and RTX 4070 (Ada). It needs a compatible NVIDIA driver, Python 3, numpy and opencv-python. It does not call Blender. The comparison harness separately uses bpy 4.5.3.

## Core landscapes on Windows RTX

Run the same shot through `formframe shot scene.json --photoreal on --dry-run` and then omit `--dry-run`. Choose a fresh output or omit it. Add `--spp`, `--depth`, `--seed`, `--denoise`, `--glass` or `--ior` to the same command. `--inspect` lists materials and unsupported fields. Use the dry run for the full shot.

```json
{
  "model":"house.glb",
  "terrain":{"preset":"alpine","layout":"rules","seed":22,"erosion":{}},
  "instances":[
    {"model":"pine.glb","scatter":{"seed":43,"radius":120,"count":100,"layout":"rules"}},
    {"model":"blade.glb","transforms":[{"pos":[0,0,2],"rot_deg":[0,31,0],"scale":[1,1.2,1]}]}
  ],
  "atmosphere":{"sun_elevation_deg":32,"clouds":{"layout":"rules","seed":7,"coverage":0.58}},
  "camera":{"pos":[0,2,10],"target":[0,3,0],"fov_deg":55}
}
```

Paths are relative to the job. Use actual opaque meshes for branches, leaves and blades. Each group stores the original model once and shares it across placements. Supply multiple models for different shapes. Explicit transforms use world coordinates, scatter can follow the ground. Group tint is averaged. Animated wind, alpha cards, emissive instances and Metal instancing are unsupported. `wind_sway`, `cast_shadows: false` and `crown_shadow` have no effect and are listed in `warnings`.

The exporter bakes terrain color and roughness. The worker traces the terrain and plant shadows. Explicit atmosphere takes precedence over an adjacent env.hdr and supplies the environment for illumination and reflections. A sun below the horizon darkens the sky into night by -18 degrees. The sky stays fixed at the first camera and frame. Cloud shadows use one average sun attenuation across the scene. Path uses its own exposure. Its air follows the size of the set. Set `atmosphere.haze_density` (extinction per metre, 0 for none) to choose it. The GPU look preset is skipped. Deploy ff-path, worker and device.ptx together for FFT2. Use FFT1 for legacy static scenes.

### Repeated trees on OptiX

Put copies of each tree in one instance group. A shot shares the model, decoded embedded maps and identical texture uploads. Generated pine and broadleaf scatter varies width, depth and lean from the seed. Use `scatter.shape_variation: 0` for the original proportions. Explicit transforms remain unchanged. Rotation and scale apply to the whole tree. Use distinct generated seeds for different branch structures.

An explicit camera permits simplification of subpixel folds on generated broadleaf blades. All copies in a group retain the detail needed by the closest copy throughout the entire camera path. Keep the same full camera keys when splitting a move into frame ranges. Automatic framing and pine needles retain full detail. Primary visibility uses all cameras together. Offscreen instances still participate in shadows and reflections.

## One-shot workflow

Save `{"model":"scene.glb"}` in shot.json. For night use
`{"model":"scene.glb","lighting":"night"}`. Use metre units and +Y up.

    formframe path --runtime
    formframe shot shot.json --photoreal on --dry-run
    formframe shot shot.json --photoreal on

The first command reports the CLI and checks the package files. It does not test
the GPU. An explicit FORMFRAME_PATH_DIR must be valid. Otherwise the CLI checks
its adjacent package, then the build checkout for local Core and Pro binaries.
The last command reports the image or movie path. Read settings in timelog.json.

- **Framing.** Without camera instructions, the renderer scores views around
  groups of detailed, textured or luminous surfaces. It tests lines of sight
  against scene triangles and checks foreground coverage. See `auto_camera`.
  Thin obstructions and the intended subject can still be missed. Specify
  `camera` or `camera_keys` for exact composition.
- **Lighting.** The default is daylight outdoors or studio lighting. An adjacent
  env.hdr supplies the environment. At night, name emitting surfaces e.g.
  `warm_light`, `fluor_light`, `streetlight`, `lit_window`, `signal_red`,
  `backlight`, `headlamp`, `tail_lamp` or `LED`. Turn signals named
  `indicator_amber` stay off. Use separate housing materials. An explicit glTF
  emissive factor including zero is respected.
- **Materials.** Names such as `oak`, `wet_concrete`, `brushed_steel`,
  `ceramic` and `rubber` fill missing PBR values. Textures, authored factors
  and `path_materials` overrides take precedence. Names alone do not supply
  texture detail or geometry.
- **Exposure.** The first frame's linear luminance sets one exposure for the
  shot. See `exposure_meter`. Set `"ev":1.25` for a fixed value, or
  `"auto_exposure":false` for the original default. Linear EXRs stay ungraded.
- **Storage.** Windows prefers a writable SSD with free space. Other systems
  use the user cache. FORMFRAME_PT_SCRATCH selects a local directory.
  Final files still go to the requested volume. Embedded GLBs reuse the
  exported scene across dry runs, views and resolutions. Changes to inputs,
  material rules, night mode or exporter invalidate it. External references
  bypass caching. Set FORMFRAME_PT_CACHE_MB to change the default 4096 MiB
  limit or 0 to disable reuse. Check `scratch`, `scene_cache` and `export_s`.

## Apple Silicon preview

For a release archive containing pathtrace/worker-metal, unpack the whole archive on Apple Silicon with macOS 14+ and Homebrew. Run setup once from the extracted folder. It installs FFmpeg and Python via Homebrew, downloads Python wheels, hash-checked Open Image Denoise (OIDN) and AgX data, then checks the GPU. Keep the folder together.

    bash pathtrace/setup-mac.sh
    ./formframe shot shot.json --photoreal on

For developers building from the source root on an arm64 Mac with macOS 14+, Metal ray tracing, Xcode Command Line Tools 15+ and Homebrew:

    bash pathtrace/build-mac.sh
    target/release/formframe shot shot.json --photoreal on

The installer builds the worker and Rust CLI, installs Homebrew dependencies (including Rust if needed), creates a private Python environment, downloads hash-checked AgX data and runs GPU checks. Keep target/release/pathtrace next to formframe. No Blender installation is needed. OIDN denoising defaults to CPU so it can overlap Metal tracing. The path integrator runs on Metal. Only use trusted worker directories and generated shaders.

For optional GPU denoising, run setup with FORMFRAME_PT_DENOISE=metal to test the Metal device. Use the same variable with automatic shots or pass --denoise metal with path --video. If unavailable, the requested device fails explicitly. Compare total time including encoding before choosing a default for your machine.

    FORMFRAME_PT_DENOISE=metal ./formframe shot shot.json --photoreal on

Two batches can be queued in order on a single Metal command queue. The worker checks every result before handing a shared buffer to the writer. Sequences alternate two buffers, while stills allocate one. Base-color textures use a 256-entry sRGB decoding table before bilinear interpolation. Small floating-point differences are possible. In gpu.log, batches is the number of submissions and gpu_s sums GPU durations per frame. render_readback_s includes host submission, synchronization and any wait for the previous writer.

The worker builds a triangle acceleration structure once per scene. The shader is generated from device.cu and its headers to reuse the integrator, materials, Sobol sequence and light sampling. The generated source is specialized at runtime. Run the build again after modifying shared code. Metal has its own texture filtering, intersection and scheduling costs. Compare linear EXRs using check.py and inspect gpu.log and timelog.json before drawing performance conclusions. Results may differ across GPUs.

This preview requires a physical Mac test before release. To repeat the GPU check run target/release/pathtrace/.venv/bin/python3 target/release/pathtrace/smoke.py. The separate --compile-only build option requires the Xcode Metal toolchain and does not exercise a GPU.

## Photoreal scattering

Outdoor detection estimates horizontal extent and height from the central 98% of sampled scene vertices in glTF metres. Wide sets (at least 12 m across and twice their height) receive height-varying air with directional scattering. This heuristic can misclassify large interiors or small courtyards. Supplied HDR lighting wins. Otherwise outdoor shots use a clear Rayleigh/Mie sky with a fixed sun and other shots use studio lights.

Leaf and petal material names enable two-sided diffuse transmission. Skin and wax names enable an approximate bounded random walk for closed meshes (1 mm mean free path, blended with the surface response). This is not a measured skin profile. A path_materials entry with diffuse_transmission in [0,1] explicitly sets the thin-sheet fraction instead, including 0 for opaque. Rebuild ff-path, worker and PTX together. Test the fallback sky with python atmosphere.py.

## Movie output

    formframe path alley/shot.json alley/env.hdr render01 --count 96 --spp 128 --video

The experimental Windows path renderer writes linear float EXRs to a new directory. Add --video to also create film.mp4. The worker announces closed files in order, so raw EXR output, optional OIDN denoising, AgX conversion and x264 encoding can overlap with tracing. Only a successful, complete encode publishes film.mp4. A failed run can leave completed EXRs and logs. Use a fresh directory for a retry.

The movie defaults to --fps 24 --ev 1.25 --denoise cuda. Select cpu or off explicitly if needed. A different backend can change the displayed pixels. Width and height must be even for the MP4. --first and --step select source frames, and --fps plays the selected sequence at that rate. No frame interpolation. Each selected frame gets a linear EXR.

The default remains 128 spp. Identical consecutive camera poses reuse one trace and one display result.

For a denoised movie of a static scene viewed from a fixed point, a bounded pan can share one supersampled view. The worker traces the full field of view once, at the requested spp. Each output camera projects its own rays into this view. No neighboring frames are blended. Each linear EXR integrates four subpixel samples from the shared radiance image. The movie uses one denoise pass and an antialiasing filter before AgX. The shared view uses the first selected frame seed, so the EXRs differ from independent traces. Check rotation_view in timelog.json for the actual trace size.

Sharing requires at least 16 distinct poses, fixed FOV and camera position, no `dof`, near clipping or pilot guide, and a projected footprint within the memory and sampling budget (up to 4,194,304 source pixels). The oversized view can use more peak memory. For other shots the worker traces the selected views independently, except for holds. For static scenes without `dof` the denoised movie aligns adjacent views after AgX, with depth checks for camera translation. Reflections, thin geometry and noisy highlights can still shimmer.

Denoised movies of static scenes with camera translation and no `dof` automatically use travel.dll on Windows or travel.dylib on Apple Silicon. The OptiX and Metal builds produce the matching library beside the worker. Source installs rebuild a missing or older library on first use. Mac archives ship it prebuilt. From the runtime directory run `python test_temporal.py --native` (Mac `.venv/bin/python3 test_temporal.py --native`) and verify settings.travel_filter in timelog.json. A missing depth stream requires a matching worker and shader rebuild.

The CPU pass aligns up to five distinct views on each side after adjacent-view stabilization, stopping at depth or colour discontinuities. It adds five views of lookahead and stores up to 11 RGB8 and depth pairs (about 609 MiB at 4K), in addition to processing buffers. Reflections and fine textures can soften. Linear EXRs are unchanged.

Use --independent-frames to request independent traces with the original frame seeds and disable temporal filtering. Use --denoise off for separate moving views without display filtering, or omit --video for linear EXRs alone. Update all Python files together. Rebuild the worker and shader as a pair for depth support and constant-environment acceleration. An older worker can only stabilize views sharing a camera origin. For a single-colour environment, continuation rays sample the sky directly, avoiding the extra sky shadow ray and 64 MiB inverse map. This can change individual EXR samples. Use python pathtrace/test_temporal.py for CPU reprojection checks and python pathtrace/smoke.py for GPU checks.

On a fresh Windows x64 machine, use Python 3.11, a compatible NVIDIA driver, and FFmpeg with libx264 on PATH. The EXR-only path needs numpy and opencv-python. For the tested video dependencies, run the following from the package directory in a dedicated Python environment. The bpy wheel supplies OIDN 2.3.3 and the AgX configuration only. No Blender application, bpy import or Cycles render is used.

    python -m pip install numpy opencv-python opencolorio==2.6.0 bpy==4.5.3
    python pathtrace/setup_video.py

Alternatively provide an unpacked bpy directory and PyOpenColorIO package directory with --bpy and --ocio to setup_video.py. Its copied runtime is local and Python ABI-specific. For separately installed libraries set FORMFRAME_OIDN_DIR to the DLL directory and FORMFRAME_OCIO_CONFIG to an AgX config, with PyOpenColorIO importable. FORMFRAME_FFMPEG accepts an absolute path to an FFmpeg executable.

## Environment sampling

The default uses an exact 24-bit inverse CDF table per HDR environment (64 MiB additional VRAM and a temporary host table). Allocation failure falls back to binary search. --sky-search requests that path explicitly. Other allocations, including OIDN scratch memory, can still fail. The sky CDF must be finite, sorted, nonnegative and end at one. The worker binds the absence of emissive triangles only after loading the light distribution. gpu.log records sky_lookup and emitters.

## Run

Keep the complete pathtrace package beside formframe.exe or set FORMFRAME_PATH_DIR to that directory. Include the Python modules (including workspace.py and publish.py), ff-path.exe, worker.exe, device.ptx, travel.dll and the runtime dependencies. Verify the selected paths with `formframe path --runtime`. Use a fresh output directory.

    formframe path --inspect job.json
    formframe path job.json environment.hdr frames --width 960 --height 540 --count 1 --spp 128 --depth 12
    python pathtrace/smoke.py
    python pathtrace/check.py first_dir second_dir

The job is a restricted shot. Use local files that you trust. Example

    {"op":"shot","model":"house.glb","actors":[{"model":"tree.glb","offset":[2,0,0]}],"camera":{"pos":[0,1.6,4],"target":[0,1,0],"fov_deg":50}}

Optional camera_keys is a dense array of camera objects with integer frame. Provide each sampled frame explicitly. Use --first and --step for subsets. Units follow GLB, Y up, vertical field of view and roll in degrees. Supply a linear RGB float lat-long HDR environment (top is +Y). The output is scene-linear RGB float EXR. Existing scene-specific preview lighting, raster effects, screen overlays and unsupported shot fields must be resolved explicitly before export. Do not drop them without telling the requester.

Use --inspect to check the asset subset, animated clip assignments and enumerate material indices. This does not test GPU availability or camera key completeness. When actors specify a `clip` other than `@rest`, FormFrame Path evaluates node TRS, skinning and morph targets at `frame / fps` per frame, bypasses the static scene cache and renders independent frames without camera hold or temporal reprojection. Use path_materials on the root with entries such as {"name":"bulb","emission":[12,6,2]}. Optional base, metallic and roughness replace factors; maps still modulate them. Only opaque geometry, two-sided shading, glTF base color, vertex color, tangent normal, metallic-roughness and emissive maps with repeat sampling. No alpha foliage, baked AO, view-dependent shaders, true displacement or heterogeneous media, and no SSS beyond the skin and wax approximation above. Roughness is regularized at GGX alpha 0.001. Normal mapping derives a per-triangle tangent basis. Differs from Principled BSDF; do not claim numerical equivalence.

--glass INDEX --ior 1.5 selects one ideal closed dielectric region; camera must start outside. No nesting, associated absorption, or delta-light caustic solver. --medium SIGMA R G B XMIN YMIN ZMIN XMAX YMAX ZMAX adds a homogeneous box with isotropic scattering and grey extinction. --guide-cell SIZE enables separate pilot paths and coarse directional histograms. It reuses probabilities only, is disabled by default, and may cost more than it saves. Do not change samples, resolution or features on error. Runtime records GPU frame times separately from input preparation and EXR writing.

## Build

From repository root run cargo build --release --bin formframe --bin ff-path. In pathtrace run build-optix.cmd device.cu host.cu device.ptx worker.exe with OPTIX_INCLUDE pointing to OptiX 9 SDK headers and Visual Studio C++ tools and CUDA 12.4 available. Copy the two Rust binaries to the locations above. The checked-in lookup table can be rebuilt with gen_energy.py. The command ff-path.exe JOB.json scene.fft is a private binary interchange step. Only feed worker.exe assets produced by this toolchain.

## Quality comparison preset

    formframe path alley/shot.json alley/env.hdr frames --count 96 --spp 256 --depth 12

The comparison uses scrambled Sobol sampling in 64 dimensions with hashed fallback. gen_sobol.py requires NumPy and SciPy only to rebuild directions.h. The sample count is explicit and independent of the video playback rate. The first frame includes GPU initialization in the overall job time. The GPU tracing worker returns raw radiance. The optional movie stage applies display processing. Compare linear EXRs first and use the same display transform for both engines. Camera keys move a pinhole camera, or a thin lens when `dof` is set, with no shutter integration.

## GPU table access and pipeline specialization

The worker uploads the GGX energy table and precomputed low Sobol bits once per scene. The direction numbers for samples above 4095 stay available. OptiX specializes the pipeline for disabled guide, glass and medium parameters. An active feature stays dynamic. Camera, material, light, depth and sampling settings are unchanged. This applies to all supported jobs and does not inspect scene names. Always build and deploy worker.exe and device.ptx together because the launch parameter layout changed.

Run python pathtrace/smoke.py to exercise ordinary rendering, guided rendering, glass, absorption and emission. The optional guide learns via floating point atomics, so a general guided render is not guaranteed bitwise reproducible.
