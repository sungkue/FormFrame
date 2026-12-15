# Modeling natural surfaces

Regenerate the GLBs with make-model to pick up geometry changes. Existing shots retain their camera keys, light rig, material overrides, surface_rain and rendering options. No new runtime assets or dependencies are required.

* Choose the tree generator with broadleaf, pine or shrub style. The seed controls branch distribution, trunk relief and blade shape. The sprig budget thins foliage as woody geometry grows. Leaf detail reads TEXCOORD_0 on generated foliage even when its material has no base color image.
* Use a seeded grain_uv(seed) directly after a local box and before rotating or merging it. A sharp board gains narrow edge facets. Existing single-step micro bevels use their own vertex rings with varying corner radii. The original stock bounds are preserved. Unseeded grain_uv() keeps its original projection behavior.
* Use bark_uv(seed) on an open local tube. The tree generator does this automatically. Fine details below the geometry resolution come from material maps.
* Use rock(seed, "river"), rock(seed, "fractured") or rock(seed, "layered") for three erosion profiles. Assign the rock material role for photo textures.

The GPU shader adds pores and optical grain around knots at close range, and varies leaf veins and transmission. These shader details are not baked into exported meshes. Other viewers can use the geometry, UVs and embedded PBR maps. Redisplay generated assets with the matching renderer for the full effect.

For a reproducible comparison, use identical job JSON except for output names. A 24 fps video has 41.67 ms per frame. Check frame_pacing on the encoder input, separately from the time stamps of the finished video.
