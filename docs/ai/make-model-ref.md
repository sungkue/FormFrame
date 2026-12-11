# make-model reference

`formframe make-model help <name>` prints one section. `formframe make-model spec` prints this whole file.
Each section starts with `## name` and lists aliases after `|`.

## eval | cli | run
`formframe make-model eval FILE.mm -o OUT.glb [--preview P.png] [--shot S.png] [--wear 0..1] [--ref-depth D.png --ref-normal N.png --ref-diff X.png]`
- `--preview`: 2x2 shaded quad (FRONT, ISO, SIDE, auto CLOSEUP), about 50 ms. Use it every iteration.
- `--shot`: studio_pbr hero render in the same call. Use for the final check.
- `--wear`: edge-wear bake on sharp creases (metal edges, armor rims). Leave it off unless worn edges are wanted; it adds bake time and changes colors near creases.
- Output JSON: overall bbox, per-part bbox/material/tris, and alerts (open edges, non-manifold, buried or floating parts).
- JSON job form: `{"op":"make-model","script_file":"work/m.mm","output":"out/m.glb","preview":"out/q.png","shot":"out/s.png","edge_wear":0.6,"overwrite":true}`

## coords | units | export | part | del | hide | language
- `+Y` up (ground y=0), `+Z` front (where a face looks), `+X` character left (.L). Meters; strings like `"12cm"` work.
- Every top-level mesh variable becomes a GLB part. Names starting with `_` are private helpers. `del("n")`/`hide("n")` drops one; `export("n", mesh)` exports from loops (`part` alias).
- Language: Python-like. Variables, arithmetic, `def f(a, b=1): ... return`, `def f(a) = expr`, `for`, tuple unpacking, `if/elif/else`, ternary, list comprehensions, `*list`, `+=`/`-=`.
- Mesh attributes: `.xmin .xmax .ymin .ymax .zmin .zmax .center .size .top .bottom .front .back`.
- Math: `sin cos tan asin acos atan2 sqrt abs min max clamp lerp floor ceil round rad deg pi tau len range enumerate zip`.

## circ | circle
`circ(r, segs=24)` circle section `[(x, z), ...]` for `loft`/`sweep`/`extrude`.

## ellipse
`ellipse(rx, rz, segs=24)` elliptical section. The usual section for torsos, limbs and coats in `loft`.

## ngon
`ngon(r, sides=6)` regular polygon section (6 hex, 8 octagon). Faceted pommels, columns.

## rect2d | square
`rect2d(w, d, bevel=0.0)` rectangle section with optional corner chamfer.

## diamond2d
`diamond2d(w, d, fuller=0.0, fuller_w=...)` blade cross-section; `fuller > 0` carves a fuller groove on both faces. Use with `loft` along the blade.

## pleated2d | pleated_circ
`pleated2d(r, folds=12, depth=0.008, segs=64, rz=r)` circle with radial folds.
- Use for a skirt hem or plume that should read as pleated. Deep or many folds on a whole coat read as corrugated metal; keep `depth` small or use it only at the hem.

## poly2d
`poly2d([(x, z), ...])` passes a custom section through unchanged.

## box
`box(w, h, d, bevel=0.0, segs=3)` box centered at origin; `bevel > 0` rounds the edges.

## sphere
`sphere(r, scale=(1,1,1), segs=24, rings=16)` sphere or ellipsoid (`scale=(0.86,1.06,0.94)` for a cranium). For studs keep `segs=8, rings=5`.

## cyl
`cyl(r, h, r_top=r, segs=24, axis="y")` cylinder or frustum, centered at origin.

## cone
`cone(r_bottom, r_top, h, segs=24, axis="y")`; `cone(r, h)` makes a point.

## capsule
`capsule(a, b, ra, rb=ra, segs=20)` rounded capsule from point `a` to point `b`. One straight segment: a finger bone, a handle, a pin.

## capsule_chain
`capsule_chain([(x,y,z,r), ...], segs=20, smooth=5)` one smooth tube through 3+ joint points.
- Use for bare bent limbs, fingers, tails, ropes: things that are round and smooth.
- Avoid for clothing: it gives sausage-like sleeves and trousers with no hem or folds. A `loft` of `ellipse` sections, a `revolve`, or a `tube` with flare reads more like cloth.

## torus
`torus(r, tube, arc_deg=360, segs=32, tube_segs=12, facing="front")`. A partial arc (`arc_deg < 360`) is centered on `+Z`; `facing="back"` centers it on `-Z`. Rims, visors, crossguard curls.

## ring | pipe
`ring(r_outer, r_inner, h, segs=32, axis="y")` hollow collar, ferrule, cuff.

## tube
`tube(points, r=0.01, r_end=r, segs=14, smooth=4, cap=True)` Catmull-Rom tube through 3D points. Cords, straps, curved quillons, hair strands.

## tube_on
`tube_on(target_mesh, points, r=0.005, r_end=r, sink=0.35)` like `tube`, but each point is projected onto `target_mesh` first, so the tube hugs it. Brows, mustaches, trims on a curved surface.
- With `mirror_x()`, keep the curve off `x = 0`; two copies meeting at the center overlap and make non-manifold edges.

## revolve | lathe
`revolve([(r, y), ...], segs=36, angle_deg=360, facing="front")` lathe around `+Y`. Helmets, pommels, vases, bell-shaped skirts. Partial `angle_deg` with `facing="back"` gives neckguards; a partial revolve is open at its ends by design.

## loft
`loft([(y, section), ...], closed_caps=True, axis="y")` skins sections stacked along an axis; sections are resampled and aligned.
- The main tool for torsos, coats, sleeves, blades. `closed_caps=False` leaves both ends open (cloth tubes); give the material `double_sided=True` then.

## sweep
`sweep(section, path, scale_end=1.0, twist_deg=0.0, smooth=4, closed_caps=True)` moves a section along a smooth 3D path. Curved horns, bent blades, belts.

## extrude | extrude2d
`extrude(poly2d, depth, axis="z")` or `extrude(poly2d, from_v, to_v, axis="z")`. Flat plates, emblems, badges.

## move | translate | rot | rot_x | rot_y | rot_z | scale
`| move(x,y,z)`, `| rot(rx,ry,rz)` degrees about the origin, `| rot_x(d)`, `| scale(sx,sy,sz)`. Build at the origin, then rotate, then move.

## aim
`| aim(from_dir, to_dir)` rotation only, about the origin: local `from_dir` turns to `to_dir`. Both are directions, not points, and the part is not moved.
- To lay a part along A→B: `aim((0,1,0), (B-A as numbers)) | move(midpoint)`.

## snap_to | on_surface
`| snap_to(target_mesh, dir="front"|None, sink=0.002, align_normal=False)` slides the part only along `dir` until it first touches `target_mesh`, then sinks `sink` m.
- Other coordinates stay where you placed the part, so place x/y first. Eyes, buckles, emblems, a nose.
- `align_normal=True` turns the part's +Y to the surface normal first. `dir=None` slides outward from the target's center.
- It errors if the line through the part's center along `dir` misses the target, or the part never touches it.

## align_ymin | align_ymax | align_z0 | on_top_of | below | center_xz
`| align_ymin(y=0)` puts the bottom at y; `| on_top_of(other, gap=0)`, `| below(other, gap=0)` stack parts; `| center_xz()` centers horizontally.

## mirror_x | flip_x | mirror_z
`| mirror_x(keep=True)` adds the mirrored copy across x=0 (left/right pairs); `keep=False` keeps only the mirror. `| flip_x()` mirrors in place.

## radial | linear_array | grid_array
`| radial(n, r=0.0, arc_deg=360, start_deg=0)` copies around +Y; `| linear_array(n, (dx,dy,dz))`; `| grid_array(nx, nz, dx, dz)`.

## project_rows
`| project_rows(target_mesh, y_from, y_to, rows=6, spacing=0.045, count=None, sink=0.35, stagger=True)` places copies of an item in rows on the surface of `target_mesh` along its normals. Rivets and studs on armor or a coat.

## project_along
`| project_along(curve, on=None, count=None, spacing=None, sink=0.35)` places copies along a 3D curve, optionally pushed onto `on`. Buttons down a placket, studs along a trim.

## cut | add | intersect | union_all | merge
- `a - b` / `a | cut(b)` subtract, `a + b` / `a | add(b)` union, `a & b` / `a | intersect(b)` intersection, `union_all([m...])` (`merge`) unions many.
- Watertight winding-number CSG; overlapping cutters are fine. Grooves, slits, notches, holes.

## blend | smooth_union
`a | blend(b, r=0.025)` smooth filleted union. Organic joins (neck to head, branch to trunk).

## slice
`| slice(normal=(0,1,0), point=(0,0,0), cap=True)` cuts a part with a plane and keeps the side the normal points toward; `cap=True` closes the cut. Half-domes, flat-bottomed pommels.

## groove_ring
`| groove_ring(y, width=0.003, depth=0.0012)` engraved ring around the part at height y. Bands on a grip or a pommel.

## groove_line
`| groove_line(p0, p1, width=0.003, depth=0.0012, profile="v"|"u"|"square"|"bevel")` engraved line between two points on the surface. Panel lines, blade fuller lines.

## normals | smooth
`| normals(crease_deg=52)` recomputes shading normals with a crease angle; `| smooth()` makes it fully smooth.

## mat
`| mat(name, color="#rrggbb", metallic=None, roughness=None, double_sided=False, grain=None, grain_scale=None)`.
- Presets by name: `steel iron iron_dark cast_iron dark_iron chrome silver brass gold bronze copper leather skin flesh hair cloth fabric silk red_cloth blue_cloth navy wood oak timber stone`.
- `grain=` adds a tiny normal texture: `"cloth" "leather" "hammered" "brushed" "wood"`. Use it where the material should read up close; it is invisible at full-figure distance.

## tag
`| tag(deform="cloth"|"rigid"|"skin", parent_bone="hand.R")` metadata for later rigging.

## humanoid_landmarks | set_landmark | set_landmarks | set_pivot
`humanoid_landmarks(H=1.75)` returns named joint positions for a figure of height H; `set_landmark("wrist.R", (x,y,z))` overrides one; `| set_pivot(x,y,z)` sets a part pivot.

## guide | ref
`formframe make-model guide --ref-depth D.png --ref-normal N.png --height 1.75` turns a front reference depth/normal map into 20 width/depth slices and crease landmarks. Then pass the same maps to `eval` to get `ref_comparison` (silhouette IoU, normal similarity).
