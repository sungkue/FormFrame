## Leaf outlines and cedar relief

Image courtesy of Eli Willard / Iowa Forestry Media Library (CC-BY 4.0).
https://creativecommons.org/licenses/by/4.0/
- Quercus robur, Scan01_Back, https://zenodo.org/records/21462995
- Celtis occidentalis, front_01, https://zenodo.org/records/21728889

The blade profiles are derived from transparent flatbed scan silhouettes.
We selected a base-to-tip axis on each blade, sampled the left and right
margins separately, normalized widths, closed the ends and added procedural
curl, camber and droop. Retain these credits when redistributing the profiles
or generated foliage.

cedar_height.raw is a 512 x 512 grayscale area resample of the displacement
map for Japanese Cedar Bark, Poly Haven, CC0.
https://polyhaven.com/a/japanese_cedar_bark

## Using the generator

Existing broadleaf and shrub trees use the oak and hackberry profiles.
Pines keep needles. These are shape references, not species identification.
The bark modifier filters the measured height field over each vertex footprint.
The native GPU path recognizes isolated blade grids on opaque foliage meshes.
It reuses the vertex stream and switches the index buffer for the whole mesh
when the omitted edge samples deviate by no more than a pixel in world units
at the current depth. The full topology remains in the exported GLB. Blended
and instanced paths keep the original indices. Trunk subdivision is determined
at generation from local dimensions, not re-tessellated every frame.
