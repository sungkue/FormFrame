# `make-model` — Fast Built-In Procedural + CSG Modeler

`make-model` builds multi-part PBR `.glb` assets in **~0.05–0.2s** using a concise Python-like script (`.mm`), with **automatic non-overlapping UV atlas packing**, **sRGB → linear color conversion**, **pure-Rust CSG mesh booleans (`cut`, `intersect`, `add`)**, **BVH surface projection (`project_rows`)**, and an **instant 4-view shaded preview PNG (`--preview`)** in the same call.

---

## 1. Fastest Workflow (2-Step Loop)

1. Write a clean `.mm` script file (e.g. `work/model.mm`).
2. Build the `.glb` **and** a 2×2 shaded quad preview (`FRONT (+Z)`, `3/4 ISO`, `SIDE (+X)`, `DETAIL` closeup) in one command:
   ```bash
   formframe make-model eval work/model.mm -o out/model.glb --preview out/preview.png
   ```
   *(Or via `submit` / `batch` JSON: `{"op":"make-model","script_file":"work/model.mm","output":"out/model.glb","preview":"out/preview.png","overwrite":true}`)*
3. Open `out/preview.png` once (`Read`), refine `work/model.mm` with `Edit` if needed, and optionally run `bake-maps` (`edge_wear` works out-of-the-box because `make-model` automatically packs each part into its own non-overlapping UV tile!) and a final hero `shot`.

> **Final `shot` (still image)**: give the job absolute `model`/`output` paths, or pipe it via stdin (`formframe submit -`); relative paths inside a job file resolve from that file's folder. Add `"frame":0` for a still. Light it with `look_preset` (`daylight_exterior`, `studio_pbr`, `cine_golden_hour`, `ink_wash_drama`, ...) and optionally `lighting` (`studio|dramatic|toon`), `rim_light`, `point_lights`, `background`, `aerial_fog`; there is no `sun` field. Camera: `"camera":{"pos":[x,y,z],"target":[x,y,z],"fov_deg":40}`.

> **No extra doc queries needed**: Everything `make-model` supports is listed below (`formframe make-model spec` prints the same cheat sheet).

---

## 2. Coordinate System & Export Rules

- **Single coordinate system everywhere** (matches glTF & `shot` directly — no Z-up conversion!):
  - **`+Y` = Up** (ground is `y = 0`)
  - **`+Z` = Front** (direction a character's face looks; camera at `+Z` sees the front)
  - **`+X` = Character Left (`.L`)**, `-X` = Character Right (`.R`)
  - **Units**: Meters (`1.75` = 1.75 m; strings like `"12cm"`, `"4mm"` also work in numeric args).
- **Part export**:
  - Every top-level variable holding a mesh (`blade = ...`, `helmet = ...`) becomes a named GLB node/part.
  - Variables starting with `_` (`_slit = ...`, `_socket = ...`) are **private helpers/cutters** and are NOT exported.
  - `del("name")` / `hide("name")` removes a variable; `export("name", mesh)` exports dynamically inside loops.
- **Language features**: variables, arithmetic (`+ - * / // % **`), `def fn(a, b=1.0): ... return ...` (or `def fn(a) = expr`), `for x in ...:` (with tuple unpacking `for y, r in ...:`), `if / elif / else`, ternary `a if c else b`, list comprehensions `[expr for x in list if cond]`, `+=` / `-=` (`coat -= _slit`), mesh bounds attributes (`.ymin .ymax .xmin .xmax .zmin .zmax .center .size .top .bottom .front .back`).

---

## 3. Built-In 2D Sections & 3D Builders

### 2D Cross-Sections (`[(x, z), ...]`)
| Function | Description |
|---|---|
| `circ(r, segs=24)` | Circle of radius `r` |
| `ellipse(rx, rz, segs=24)` | Ellipse with X/Z radii `rx, rz` |
| `ngon(r, sides=6)` | Regular polygon (`sides=6` hex, `8` octagon) |
| `rect2d(w, d, bevel=0.0)` | Rectangle with optional corner chamfer `bevel` |
| `diamond2d(w, d, fuller=0.0, fuller_w=...)` | Sword blade diamond; `fuller > 0` carves concave fuller channels on both faces! |

### 3D Mesh Builders (centered at `(0,0,0)` unless noted)
| Function | Description |
|---|---|
| `box(w, h, d, bevel=0.0, segs=3)` | Box (`w` along X, `h` along Y, `d` along Z); `bevel > 0` rounds edges cleanly |
| `sphere(r, scale=(1,1,1), segs=24, rings=16)` | Sphere or ellipsoid (`scale=(0.82, 1.05, 0.92)` for cranium!) |
| `cyl(r, h, r_top=r, segs=24, axis="y")` | Cylinder or tapered frustum (`axis="x"\|"y"\|"z"`) |
| `cone(r_bottom, r_top, h, segs=24, axis="y")` | Truncated or pointed cone (`cone(r, h)` 2-arg shorthand sets `r_top=0`) |
| `capsule(a, b, ra, rb=ra, segs=20)` | Smooth tapered capsule from 3D point `a=(x0,y0,z0)` to `b=(x1,y1,z1)` — ideal for limbs, neck, fingers! |
| `torus(r, tube, arc_deg=360, segs=32, tube_segs=12, axis="y")` | Full ring or partial arc (`arc_deg < 360`) |
| `ring(r_outer, r_inner, h, segs=32, axis="y")` | Hollow tube/collar/ferrule (`pipe` alias) |
| `tube(points, r=0.01, r_end=r, segs=14, smooth=4, cap=True)` | Catmull-Rom smoothed 3D curve tube — great for brows, mustaches, cords, trim, crests! |
| `revolve(profile, segs=36, angle_deg=360, axis="y")` | Revolves `[(r0, y0), (r1, y1), ...]` around `+Y`. For thick open armor/neckguards, pass closed wall profile `[(r_in, y0), (r_out, y0), (r_out2, y1), (r_in2, y1)]` or `cut` a front opening! |
| `loft(sections, closed_caps=True, axis="y")` | Lofts `[(y0, poly0), (y1, poly1), ...]`. **Automatically resamples** if sections have different vertex counts! |
| `sweep(profile, path, scale_end=1.0, twist_deg=0.0, smooth=4)` | Sweeps a 2D section along a Catmull-Rom smoothed 3D curve `path` (curved blades, scabbards, quillons, sleeves, plumes!) |
| `extrude(poly2d, depth, axis="z")` | Extrudes 2D polygon (`extrude(poly, from_v, to_v, axis="z")` also supported) |

---

## 4. Transforms, CSG Booleans, Arrays & Materials (`mesh | op(...)`)

- **Placement**:
  - `| move(x, y, z)` (or `move((x,y,z))`)
  - `| rot(rx, ry, rz)` (degrees), `| rot_x(deg)`, `| rot_y(deg)`, `| rot_z(deg)`, `| aim(from_vec, to_vec)`
  - `| scale(sx, sy, sz)` (or uniform `scale(s)`)
  - `| align_ymin(y=0.0)`, `| align_ymax(y)`, `| on_top_of(other_mesh, gap=0.0)`, `| below(other_mesh, gap=0.0)`, `| center_xz()`
- **Symmetry & Arrays**:
  - `| mirror_x(keep=True)` (`keep=True` keeps both L+R; `| flip_x()` returns mirrored side only), `| mirror_z(keep=True)`
  - `| radial(n, r=0.0, arc_deg=360, start_deg=0)` (replicates `n` times around `+Y`)
  - `| linear_array(n, (dx, dy, dz))`, `| grid_array(nx, nz, dx, dz)`
  - `| project_rows(target_mesh, y_from, y_to, rows=6, spacing=0.045, count=None, sink=0.35, stagger=True)` — projects rivets/studs onto ANY curved/cut `target_mesh` along surface normals (`item` local `+Y` points outward; keep stud `segs=8, rings=5` so 200 studs stay `< 15k` tris!).
- **CSG Mesh Booleans & Finishing**:
  - `a - b` or `a | cut(b)` — crisp watertight boolean subtraction (front coat slits, helmet face openings, eye sockets, blade notches, fuller grooves!)
  - `a + b` or `a | add(b)` or `union_all([m1, m2, ...])` — fast mesh union
  - `a & b` or `a | intersect(b)` — boolean intersection
  - `| slice(normal=(0,1,0), point=(0,0,0), cap=True)`, `| groove_ring(y, width=0.003, depth=0.0012)`
- **Materials (sRGB hex or RGB tuple — auto-converted to linear PBR!)**:
  - `| mat(name, color="#7a1a14", metallic=None, roughness=None, double_sided=False)`
  - Built-in presets (`color` optional): `steel`, `iron_dark`, `brass`, `gold`, `leather`, `skin`, `hair`, `lacquer_cloth`, `navy_cloth`, `wood`, `stone`. Any custom `name` + `color="#rrggbb"` works freely!
- **Rigging metadata (optional)**:
  - `humanoid_landmarks(H=1.75)` + `set_landmark("wrist.R", (-0.22, 0.92, 0.18))`
  - `| tag(deform="cloth"|"rigid"|"skin", parent_bone="hand.R")`

---

## 5. Idiomatic Recipes

### Tapered Fuller Greatsword + Grip Rings (`~30 lines, <50ms`)
```python
# Blade along +Y from y=0.0 (guard top) to y=1.12 (tip), guard along X, flat faces toward ±Z
blade = loft([
    (0.00, rect2d(0.054, 0.015, bevel=0.002)),                 # ricasso base
    (0.12, diamond2d(0.054, 0.015, fuller=0.0030)),            # fuller starts
    (0.78, diamond2d(0.040, 0.012, fuller=0.0022)),            # fuller tapers
    (0.96, diamond2d(0.028, 0.009)),                           # diamond point transition
    (1.12, diamond2d(0.002, 0.0015)),                          # sharp point
]) | mat("steel", color="#cfd6df", metallic=0.92, roughness=0.24)

guard_arms = sweep(
    rect2d(0.022, 0.018, bevel=0.003),
    [(-0.17, -0.022, 0), (-0.07, -0.005, 0), (0, 0, 0), (0.07, -0.005, 0), (0.17, -0.022, 0)],
) | mat("iron_dark", color="#4a4f57", metallic=0.88, roughness=0.36)
guard_collar = (
    (box(0.068, 0.036, 0.030, bevel=0.004) | move(0, -0.004, 0))
    - (box(0.026, 0.024, 0.018) | move(0, 0.008, 0))
) | mat("iron_dark", color="#4a4f57", metallic=0.88, roughness=0.36)

grip = revolve([
    (0.0, -0.28), (0.017, -0.28),
    *[(0.0175 + 0.0018 * (i % 2), -0.27 + 0.022 * i) for i in range(12)],
    (0.019, -0.01), (0.0, -0.01),
], segs=28) | mat("leather", color="#3b2416", roughness=0.72)

pommel = revolve([(0, -0.35), (0.014, -0.35), (0.030, -0.315), (0.018, -0.28), (0, -0.28)], segs=28) | mat("iron_dark", color="#4a4f57", metallic=0.88, roughness=0.36)
```

### Clean Crisp Armor, Helmet & Face Sculpting Tips
- **Crisp garments & armor (`revolve` / `loft` + `cut`, NOT blobby cylinders)**:
  Build coats/skirts with a double-walled `revolve` profile `[(r_in, y0), (r_out, y0), ..., (r_out_top, y1), (r_in_top, y1)]` so gravity hang and waist flare look tailored, then subtract front/side slits with `- (box(0.06, 0.60, 0.40) | move(0, 0.55, 0.20))`!
- **Helmet neckguards (`revolve` + `cut`)**:
  Revolve a closed thick skirt profile around the back/sides (or full 360° `revolve` minus a `+Z` face cutout box `box(0.24, 0.26, 0.30) | move(0, 1.60, 0.16)`) so the face is 100% open toward `+Z` and walls have real solid thickness (never paper-thin single sheets!).
- **Natural face**:
  Sculpt cranial `sphere(0.105, scale=(0.86, 1.06, 0.94))` + jaw/cheek `loft`, carve subtle eye sockets with `- (sphere(0.022, scale=(1.2, 0.75, 0.7)) | move(0.036, y_eye, 0.088) | mirror_x())` before placing eyeballs/irises/brows/nose bridge/mustache `tube` curves so features sit *in* the face rather than floating like stickers!
- **Keep total triangles lean (`15k–45k` tris for characters, `3k–8k` for weapons)**:
  Use `segs=8, rings=5` on repeated rivets/studs (`project_rows` or `radial`) so GLB exports in `< 0.1s` at `< 2 MB`.

