# Rain on surfaces in shot

`shot.surface_rain` runs from 0 (dry) to 1. It affects materials with the `timber`, `bark`, `concrete`, `rock`, `tile` and `metal` roles. Other materials, such as thatch and leaves, stay dry. `result.photo_materials.roles` of the make-model job lists the roles in a model. Compare the same seed, camera and light at 0 and 0.62.

- Porous surfaces absorb water and darken. A separate film follows surface orientation and noise, so only patches turn glossy. Streaks run downhill along fixed world-space paths while time moves the wet fronts.
- Rain falls vertically. Opaque geometry overhead keeps surfaces below it dry, independently of the sun. Terrain does not shelter anything. The GPU reuses the overhead map until a caster moves.
- Large scenes share one map, so its texel size limits the shelter edge. Wind-deformed instanced foliage is approximated by its shadow geometry, and the CPU path skips cutout foliage.
- The CPU path uses the shaded normal and lacks the GPU filter that suppresses distant shimmer.
- This is a surface approximation, without droplet trajectories, flow across seams or persistent pools. Explicit puddle and asphalt shaders keep their authored wetness.

Atmosphere lighting uses a cached, filtered sky environment. It approximates the lower hemisphere and does not include local geometry. Explicit environment maps keep priority.

## Checks

- `cargo test --test runoff` on a GPU machine compares an open ramp with a covered ramp at two times. `cargo test --lib` covers shadows, materials and models.
- For comparisons use identical job JSON except for output names, and a fresh `FORMFRAME_TEST_NAMESPACE` when comparing builds.
- `result.frame_pacing` measures when RGB frames enter the encoder queue. `late_since_first` counts frames past the playback time set by the first frame. `over_budget_fraction` is the share of frame intervals over budget, for example 41.67 ms at 24 fps. Neither the file's fixed frame rate nor these numbers prove real-time display.
- `low_latency_encode: true` requests low-latency settings when the encoder is `h264_nvenc`.
