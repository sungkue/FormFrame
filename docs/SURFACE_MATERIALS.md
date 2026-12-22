# Surface modifiers and photo materials in make-model

For `.mm` scripts. Syntax: `formframe make-model spec`. Built-in trees already apply bark.

## Modifiers

```text
post  = box(.2,2,.2) | grain_uv(42) | move(0,1,0) | mat("post",color="#805637",role="timber")
stem  = tube([(0,0,0),(.1,2,0)],r=.19,r_end=.10,segs=12,cap=False) | bark_uv(47) | mat("stem",color="#604339",role="bark")
ledge = rock(32,"layered") | scale(1.8,1.2,1.7) | rot_y(25) | move(2,0,1) | mat("ledge",color="#787267",role="rock")
```

- Apply `grain_uv` to a local box, and `bark_uv` to an open circular tube, before rotating, moving or merging. Use a stable integer seed per board or branch.
- With a seed, `grain_uv(seed)` also adds narrow edge facets to a sharp board and `bark_uv(seed)` adds relief. The original stock bounds of the board are preserved. Without a seed only the UVs change.
- The bark flare approximates a branch collar without welding separate branches. Joined tree limbs blend junction geometry and normals without a solid boolean union.
- Box projection works per triangle in the part frame with split UV seams. For nonuniform scale, scale before rotating. Operations that change topology reset that frame.
- Trunk subdivision is fixed at generation from local dimensions. Finer bark detail comes from the material maps.

## Photo materials

`photo_materials` takes `auto`, `compact`, `full` or `off`. `photo_budget_mb` is a per-model budget for decoded maps in MiB, not process memory. Check `result.preview.photo_materials` on a dry run and `result.photo_materials` on export. The textures are embedded and work offline.

Assign a role on new materials: `timber`, `bark`, `rock`, `plaster`, `concrete`, `tile` or `metal`. Existing external assets need explicit authoring or regeneration for these sets. The red channel of the packed metallic-roughness image also supplies ambient occlusion.

At close range the GPU shader adds pores and optical grain around knots, a directional timber highlight, and varies leaf veins and transmission. These details are not baked into the GLB. Other viewers see the geometry, UVs and embedded PBR maps.

Texture sources are in [SOURCES.md](../src/modeler/surfaces/SOURCES.md).
