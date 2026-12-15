# Nature in make-model

Use generators for deterministic instances. A rock sits with its lowest vertex at the supplied point. The larger horizontal extent before yaw is one metre times scale. Set at.y from your terrain. No terrain collision detection or automatic burial is performed.

    {"op":"make-model","output":"garden.glb","generators":[
      {"kind":"rock","style":"fractured","seed":41,"at":[-1,0,0]},
      {"kind":"rock","style":"river","seed":42,"at":[0,0,0],"scale":0.7},
      {"kind":"rock","style":"layered","seed":43,"at":[1,0,0]},
      {"kind":"tree","style":"pine","seed":44,"at":[0,0,-2]}]}

DSL examples

    ledge = rock(32,"layered") | scale(1.8,1.2,1.7) | rot_y(25) | move(2,0,1) | mat("ledge",color="#787267",role="rock")
    stem = tube([(0,0,0),(.1,2,0)],r=.19,r_end=.10,segs=12,cap=False) | bark_uv(47) | mat("stem",color="#604339",role="bark")

Use bark_uv() for UVs alone. A seed enables geometry changes. Apply to an open circular tube before transforming or merging it. The flare approximates a branch collar without welding separate branches. Rock shares the embedded 1.39 m Poly Haven Rock Boulder Cracked set per model, subject to photo_materials and photo_budget_mb. Source in src/modeler/surfaces/SOURCES.md.

Box projection is per triangle in the part frame with split UV seams. For nonuniform scale, scale before rotating. Topology-changing operations reset that frame. Set explicit seeds to keep layout independent of list ordering. Updated shapes can differ from older versions.
