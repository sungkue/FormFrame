# FormFrame Path (experimental)

Static scene path integrator with Rust GLB ingestion, CUDA shading and OptiX traversal. Builds separately from the normal preview pipeline. This release targets Windows x64 and RTX 4070 (Ada). It needs a compatible NVIDIA driver, Python 3, numpy and opencv-python. It does not call Blender. The comparison harness separately uses bpy 4.5.3.

## Movie output

    formframe path alley/shot.json alley/env.hdr render01 --count 96 --spp 128 --video

The experimental Windows path renderer writes linear float EXRs to a new directory. Add --video to also create film.mp4. The worker announces closed files in order, so raw EXR output, optional OIDN denoising, AgX conversion and x264 encoding can overlap with tracing. Only a successful, complete encode publishes film.mp4. A failed run can leave completed EXRs and logs. Use a fresh directory for a retry.

The movie defaults to --fps 24 --ev 1.25 --denoise cuda. Select cpu or off explicitly if needed. A different backend can change the displayed pixels. Width and height must be even for the MP4. --first and --step select source frames, and --fps plays the selected sequence at that rate. No frame interpolation. The raw EXRs are always preserved.

On a fresh Windows x64 machine, use Python 3.11, a compatible NVIDIA driver, and FFmpeg with libx264 on PATH. The EXR-only path needs numpy and opencv-python. For the tested video dependencies, run the following from the package directory in a dedicated Python environment. The bpy wheel supplies OIDN 2.3.3 and the AgX configuration only. No Blender application, bpy import or Cycles render is used.

    python -m pip install numpy opencv-python opencolorio==2.6.0 bpy==4.5.3
    python pathtrace/setup_video.py

Alternatively provide an unpacked bpy directory and PyOpenColorIO package directory with --bpy and --ocio to setup_video.py. Its copied runtime is local and Python ABI-specific. For separately installed libraries set FORMFRAME_OIDN_DIR to the DLL directory and FORMFRAME_OCIO_CONFIG to an AgX config, with PyOpenColorIO importable. FORMFRAME_FFMPEG accepts an absolute path to an FFmpeg executable.

## Environment sampling

The default uses an exact 24-bit inverse CDF table per HDR environment (64 MiB additional VRAM and a temporary host table). Allocation failure falls back to binary search. --sky-search requests that path explicitly. Other allocations, including OIDN scratch memory, can still fail. The sky CDF must be finite, sorted, nonnegative and end at one. The worker binds the absence of emissive triangles only after loading the light distribution. gpu.log records sky_lookup and emitters.

## Run

Place the pathtrace directory, with render.py, prepare.py, exr.py, ff-path.exe, worker.exe and device.ptx, beside formframe.exe or set FORMFRAME_PATH_DIR to that directory. Use a fresh output directory.

    formframe path --inspect job.json
    formframe path job.json environment.hdr frames --width 960 --height 540 --count 1 --spp 128 --depth 12
    python pathtrace/smoke.py
    python pathtrace/check.py first_dir second_dir

The job is a restricted shot. Use local files that you trust. Example

    {"op":"shot","model":"house.glb","actors":[{"model":"tree.glb","offset":[2,0,0]}],"camera":{"pos":[0,1.6,4],"target":[0,1,0],"fov_deg":50}}

Optional camera_keys is a dense array of camera objects with integer frame. Provide each sampled frame explicitly. Use --first and --step for subsets. Units follow GLB, Y up, vertical field of view and roll in degrees. Supply a linear RGB float lat-long HDR environment (top is +Y). The output is scene-linear RGB float EXR. Existing scene-specific preview lighting, raster effects, screen overlays and unsupported shot fields must be resolved explicitly before export. Do not drop them without telling the requester.

Use --inspect to check the static asset subset and enumerate material indices. This does not test GPU availability or camera key completeness. Use path_materials on the root with entries such as {"name":"bulb","emission":[12,6,2]}. Optional base, metallic and roughness replace factors; maps still modulate them. Only opaque geometry, two-sided shading, glTF base color, vertex color, tangent normal and metallic-roughness maps with repeat sampling. No alpha foliage, baked AO, view-dependent shaders, SSS, animated geometry, true displacement or heterogeneous media. Roughness is regularized at GGX alpha 0.001. Normal mapping derives a per-triangle tangent basis. Differs from Principled BSDF; do not claim numerical equivalence.

--glass INDEX --ior 1.5 selects one ideal closed dielectric region; camera must start outside. No nesting, associated absorption, or delta-light caustic solver. --medium SIGMA R G B XMIN YMIN ZMIN XMAX YMAX ZMAX adds a homogeneous box with isotropic scattering and grey extinction. --guide-cell SIZE enables separate pilot paths and coarse directional histograms. It reuses probabilities only, is disabled by default, and may cost more than it saves. Do not change samples, resolution or features on error. Runtime records GPU frame times separately from input preparation and EXR writing.

## Build

From repository root run cargo build --release --bin formframe --bin ff-path. In pathtrace run build-optix.cmd device.cu host.cu device.ptx worker.exe with OPTIX_INCLUDE pointing to OptiX 9 SDK headers and Visual Studio C++ tools and CUDA 12.4 available. Copy the two Rust binaries to the locations above. The checked-in lookup table can be rebuilt with gen_energy.py. The command ff-path.exe JOB.json scene.fft is a private binary interchange step. Only feed worker.exe assets produced by this toolchain.

## Quality comparison preset

    formframe path alley/shot.json alley/env.hdr frames --count 96 --spp 256 --depth 12

The comparison uses scrambled Sobol sampling in 64 dimensions with hashed fallback. gen_sobol.py requires NumPy and SciPy only to rebuild directions.h. The sample count is explicit and independent of the video playback rate. The first frame includes GPU initialization in the overall job time. The GPU tracing worker returns raw radiance. The optional movie stage applies display processing. Compare linear EXRs first and use the same display transform for both engines. Camera keys move a pinhole camera, with no shutter integration.

## GPU table access and pipeline specialization

The worker uploads the GGX energy table and precomputed low Sobol bits once per scene. The direction numbers for samples above 4095 stay available. OptiX specializes the pipeline for disabled guide, glass and medium parameters. An active feature stays dynamic. Camera, material, light, depth and sampling settings are unchanged. This applies to all supported jobs and does not inspect scene names. Always build and deploy worker.exe and device.ptx together because the launch parameter layout changed.

Run python pathtrace/smoke.py to exercise ordinary rendering, guided rendering, glass, absorption and emission. The optional guide learns via floating point atomics, so a general guided render is not guaranteed bitwise reproducible.
