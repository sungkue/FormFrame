# Natural surfaces in outdoor shots

Use photo materials on generated models. Regenerate old models to embed the new normal, occlusion and roughness data and updated tree joints. The red channel of the packed metallic-roughness image also supplies ambient occlusion. See src/modeler/surfaces/SOURCES.md for attribution.

For a shot, surface_rain ranges from 0 (dry) to 1. Compare the same seed, camera and light at 0 and 0.62. Absorbed moisture darkens porous surfaces. A separate film mask responds to surface orientation and spatial variation, so only patches develop smooth highlights. Surface rain uses vertical precipitation. Opaque geometry blocks the rain, independently of the sunlight. Projected height comparisons soften the edge of the shelter. GPU shots reuse an overhead depth map across static frames. Large scenes share the finite texel resolution. Wind-deformed instanced foliage is approximated by its shadow geometry, and the CPU path skips cutout foliage. A camera moving behind a wall does not reset the flow.

Gravity-driven streaks run along fixed world-space paths. Time controls the advancing wet fronts, and porosity limits the gloss, especially on bark. The GPU uses the pixel footprint to suppress distant shimmer. The CPU version uses the shaded normal and lacks this footprint filter. This is a surface approximation, without droplet trajectories, mass transfer across seams, or persistent pools. Explicit puddle and asphalt shaders retain their authored wetness.

Run cargo test --test runoff on a GPU machine to compare an open ramp against a covered ramp at two times. Run cargo test --lib for shadow, material and model checks. The same render jobs work without any scene-specific geometry names. Regenerate tree models to pick up the updated branches and wood albedos.

Atmosphere lighting uses a cached, filtered sky environment. It approximates the lower hemisphere and does not include local geometry. Explicit environment maps keep priority. A directional timber highlight is available on the GPU path. Joined tree limbs blend the junction geometry and normals without a solid boolean union.

Use a fresh FORMFRAME_TEST_NAMESPACE when comparing builds. Inspect frame_pacing separately from encoded timestamps. A constant frame rate file does not establish a real-time display deadline.
