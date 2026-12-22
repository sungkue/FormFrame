# make-model generators

Trees, grass, rocks, cars, houses and streets from one JSON line. More tree, grass, street and Korean building commands are in the [guide](GUIDE.md#trees-and-ground-cover). Fields: `formframe tool describe --op make-model --fields generators --json`. For boards, bark and textures in your own scripts see [surface materials](SURFACE_MATERIALS.md).

```json
{"op":"make-model","output":"yard.glb","generators":[
  {"kind":"house","style":"stucco","seed":35,"at":[0,0,-5]},
  {"kind":"tree","style":"pine","seed":14,"at":[-3,0,0],"scale":0.9},
  {"kind":"rock","style":"river","seed":42,"at":[-1,0,1],"scale":0.7},
  {"kind":"car","style":"hatch","seed":74,"at":[1,0,1],"yaw_deg":-30}
]}
```

| `kind` | `style` | Extra fields |
|---|---|---|
| `tree` | `broadleaf`, `pine`, `shrub` | `trunk_bend`, `branch_bend` (0 to 1, not for `shrub`) |
| `grass` | `meadow`, `wild` | |
| `rock` | `fractured`, `river`, `layered` | |
| `car` | `sedan`, `hatch`, `wagon` | |
| `house` | `timber`, `stucco`, `modern` | |
| `korean_house` | 24 styles, listed below | `variant` |
| `street` | `residential` | `houses_per_side`, `car`, `layout` |

- `korean_house` styles: `choga`, `neowa`, `gulpi`, `granary`, `farm_shelter`, `jumak`, `ink_workshop`, `charcoal_kiln`, `watermill`, `water_pestle`, `jeongja`, `pond_pavilion`, `lookout`, `cloister`, `hermitage`, `sansingak`, `seonangdang`, `iljumun`, `temple`, `bell_tower`, `temple_ruins`, `footbridge`, `covered_bridge`, `stair_bridge`.
- Units are metres, +Y up and +Z forward. `at` is the ground centre, `yaw_deg` turns around Y and `scale` is uniform.
- `seed` is an integer from 0 to 4294967295 and defaults to the item's position in the list. An omitted `style` is also picked from the seed. Set both explicitly to keep shapes when the list order changes.
- One job takes 1 to 128 generators and up to 3 million triangles. Split larger scenes into several models and place them with `shot.actors` or `instances`.
- `generators` cannot be combined with `parts`, `kits`, `script`, `script_file` or reference maps. The list index is appended to part and material names.
- There is no terrain collision detection or automatic burial. Set `at` from your terrain and check slopes and neighbours when placing.
- A rock rests its lowest vertex on the supplied point. Its larger horizontal extent before yaw is one metre times `scale`.
- Existing GLBs keep their geometry. Regenerate them to pick up generator changes. Updated shapes can differ from older versions.

Broadleaf trees and shrubs use leaf outlines derived from oak and hackberry scans. Pines keep needles. These are shape references, not species identification. On the GPU path, isolated blade grids on opaque foliage switch to a coarser index buffer for the whole mesh when the omitted samples deviate by no more than a pixel. The exported GLB keeps the full topology, and blended and instanced paths keep the original indices.

Attribution for the embedded scans and textures is in [SOURCES.md](../src/modeler/surfaces/SOURCES.md). Leaf outlines are CC-BY 4.0. Retain the credits when redistributing the profiles or generated foliage.
