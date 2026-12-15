"""White furnace test: writes scene.fft, sky.bin and cameras.bin to the cwd.

White plane under constant 0.5 radiance. Linear output must not exceed 0.5 beyond noise;
a purely diffuse BRDF gives exactly 0.5, a single-scatter specular lobe may lose a little.
"""
import math
import struct
from itertools import accumulate

RADIANCE = 0.5
EW, EH = 64, 32
S = 100.0  # large enough that no camera ray misses the plane and sees the sky directly

VERTEX, MAT, CAMERA = "<3f3f2f3f", "<3f3f3i3f", "<3f3f2f"
assert [struct.calcsize(f) for f in (VERTEX, MAT, CAMERA)] == [44, 48, 32], "common.h mismatch"

# Plane z=0, counter-clockwise from +z so geometric and shading normals agree.
corners = [(0, 0), (1, 0), (1, 1), (0, 1)]
vertices = [((2 * u - 1) * S, (2 * v - 1) * S, 0, 0, 0, 1, u, v, 1, 1, 1) for u, v in corners]
triangles = [(0, 1, 2, 0), (0, 2, 3, 0)]
# base, metallic, roughness, normalScale, baseMap/mrMap/normalMap (-1 = none), emission
material = (1, 1, 1, 0, 0.6, 1, -1, -1, -1, 0, 0, 0)

# Constant radiance, so each texel's weight is its solid angle: sin(theta) at the row centre.
weights = [math.sin(math.pi * (y + 0.5) / EH) for y in range(EH) for _ in range(EW)]
total = list(accumulate(weights))
cdf = [c / total[-1] for c in total]
assert len(cdf) == EW * EH and cdf[-1] == 1.0 and all(a < b for a, b in zip(cdf, cdf[1:]))

# Slightly off-axis so the view direction is never parallel to a Y-up or Z-up vector.
camera = (0.1, 0.1, 1, 0, 0, 0, 45, 0)

with open("scene.fft", "wb") as f:
    f.write(struct.pack("<5I", 0x31544646, len(vertices), len(triangles), 1, 0))
    for v in vertices:
        f.write(struct.pack(VERTEX, *v))
    for t in triangles:
        f.write(struct.pack("<4I", *t))
    f.write(struct.pack(MAT, *material))

with open("sky.bin", "wb") as f:
    f.write(struct.pack("<2I", EW, EH))
    f.write(struct.pack(f"<{EW * EH * 3}f", *[RADIANCE] * (EW * EH * 3)))
    f.write(struct.pack(f"<{EW * EH}f", *cdf))

with open("cameras.bin", "wb") as f:
    f.write(struct.pack("<I", 1))
    f.write(struct.pack(CAMERA, *camera))
