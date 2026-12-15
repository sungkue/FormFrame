- timber [dark_wood](https://polyhaven.com/a/dark_wood) CC0, normalized albedo, OpenGL normal, packed roughness.
- concrete [concrete_wall_007](https://polyhaven.com/a/concrete_wall_007) CC0, normalized albedo, OpenGL normal, packed roughness.
- tile [grey_roof_tiles](https://polyhaven.com/a/grey_roof_tiles) CC0, normalized albedo, OpenGL normal, packed roughness.
- metal [metal_plate_02](https://polyhaven.com/a/metal_plate_02) CC0, normalized albedo, OpenGL normal, packed roughness.
- bark [japanese_cedar_bark](https://polyhaven.com/a/japanese_cedar_bark) CC0, normalized albedo, OpenGL normal, packed roughness.
- plaster [white_plaster_02](https://polyhaven.com/a/white_plaster_02) CC0, normalized albedo, OpenGL normal, packed roughness.
- rock [rock_boulder_cracked](https://polyhaven.com/a/rock_boulder_cracked) CC0, normalized albedo, OpenGL normal, packed roughness.

Timber, bark and rock also use the corresponding CC0 displacement maps for fine relief, roughness variation and occlusion in the packed red channel.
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
