# Native photo materials
`make-model` accepts `photo_materials` (auto, compact, full, off) and `photo_budget_mb` (per model, estimated GPU MiB, not process memory). Inspect `result.preview.photo_materials` on dry run and `result.photo_materials` on export. The bundled textures work offline. See src/modeler/surfaces/SOURCES.md.

    post = box(.2,2,.2) | grain_uv(42) | move(0,1,0) | mat("post",color="#805637",role="timber")

Apply grain_uv before rotating or merging boards. Use a stable integer seed per board. Use bark_uv() on open branch tubes. Assign roles explicitly on new materials (timber, bark, plaster, concrete, tile, metal). Foliage uses procedural shading. Existing external assets need explicit authoring or regeneration for these texture sets.

In shot, surface_rain (0 to 1) approximates wetness using slope, surface position relative to y=0 and noise. It does not trace shelter or simulate drainage. low_latency_encode=true requests low latency H.264 NVENC settings. Check frame_pacing on the target GPU. Fixed video timestamps alone do not guarantee interactive throughput.
