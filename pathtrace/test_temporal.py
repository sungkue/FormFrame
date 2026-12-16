"""Run with python pathtrace/test_temporal.py. No GPU or video runtime needed."""
import numpy as np
from temporal import projection, stabilize, rotation_view, sample_view

h, w = 64, 128
color = np.full((h, w, 3), .5, 'f')
z = np.ones((h, w), 'f')


def frame(rgb, x=0., yaw=0., depth=None):
    pose = np.array([x, 0., 0., x+yaw, 0., -1., 90., 0.])
    return rgb, pose[:3], projection(pose, w, h), depth


# A uniform pan must not sample border fill or treat an opposing view as history.
current = frame(color)
assert np.allclose(stabilize(current, None, frame(color, yaw=.04)), color)
cut = np.array([0., 0., 0., 0., 0., 1., 90., 0.])
assert np.array_equal(stabilize(current, None, (color+.01, cut[:3], projection(cut,w,h), None)), color)
# At unit distance a 1/8 unit translation shifts the image exactly four pixels.
pattern = color.copy()
pattern[:, 52:60] += .04
other = np.roll(pattern, -4, axis=1)
current = frame(pattern, depth=z)
assert np.array_equal(stabilize(current, frame(other, .125, depth=z), None), pattern)
# Only the visible surface should accept the adjacent frames, even for subtle changes.
blocked = z.copy()
blocked[:, 16:40] = .5
adjacent = frame(other+.01, .125, depth=blocked)
filtered = stabilize(current, adjacent, adjacent)
assert np.array_equal(filtered[:, 20:44], pattern[:, 20:44])
assert np.all(filtered[:, 70:100] > pattern[:, 70:100])
assert np.array_equal(stabilize(current, frame(other+.01, .125), None), pattern)
assert np.array_equal(stabilize(current, None, frame(other+.4, .125, depth=z)), pattern)

# A pinhole rotation changes ray directions but keeps their origin.
poses = np.tile([0., 0., 0., 0., 0., -1., 58., 0.], (40, 1))
poses[:, 3] = np.linspace(-.14, .14, len(poses))
center, width, height = rotation_view(poses, w, h)
view = projection(center.astype(float), width, height)
canvas = np.ones((height, width, 3), 'f')
for pose in poses:
    transform = view @ np.linalg.inv(projection(pose, w, h))
    assert np.allclose(sample_view(canvas, transform, w, h), 1.)
    # Project an off-axis world direction through both cameras.
    ray = np.array([.04, .08, -1.])
    pixel = projection(pose, w, h) @ ray
    mapped = transform @ pixel
    source = view @ ray
    assert np.allclose(mapped / mapped[2], source / source[2])
assert rotation_view(poses[:3], w, h) is None
assert rotation_view(poses, 3840, 2160) is None
assert rotation_view(np.repeat(poses[:1], 96, axis=0), w, h) is None
for field, value in [(0, .001), (5, 1.), (6, 45.)]:
    altered = poses.copy()
    altered[-1, field] = value
    assert rotation_view(altered, w, h) is None
print('Temporal alignment, visibility, shared rotation and fallback checks passed')
