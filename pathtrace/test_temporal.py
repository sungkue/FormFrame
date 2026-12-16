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

# Optional native pass. Run after build-optix.cmd, no GPU needed.
from pathlib import Path
from temporal import travel_writer

import sys
from temporal import travel_library
root = Path(__file__).resolve().parent
library = root / ('travel.dylib' if sys.platform == 'darwin' else 'travel.dll')
if '--native' in sys.argv:
    library = travel_library(root)
    built = library.stat().st_mtime_ns
    assert travel_library(root).stat().st_mtime_ns == built
if library.exists():
    def render(values, depths=None, holds=None):
        result = []
        writer = travel_writer(lambda image, n: result.extend([image]*n), library)
        for i, value in enumerate(values):
            pixels = np.full((h, w, 3), value, np.uint8)
            writer(pixels, frame(color, depth=z if depths is None else depths[i]),
                   1 if holds is None else holds[i])
        writer()
        return np.stack(result)

    for length in (1, 6, 11, 12):
        values = np.arange(length) * 8
        result = render(values)
        assert np.array_equal(result[:, 0, 0, 0], values)
        assert len(result) == length
    assert np.array_equal(render([100, 115], holds=[2, 1])[:, 0, 0, 0], [100, 100, 115])
    assert render([100, 115])[0, 8, 8, 0] == 107
    assert render([100, 130, 110])[0, 8, 8, 0] == 100
    assert render([100, 100, 110], [z, z*.5, z])[0, 8, 8, 0] == 100
    assert render([100, 110, 115], [z, None, z])[0, 8, 8, 0] == 100
    assert render([100]*6+[115])[0, 8, 8, 0] == 100
    assert render([115]+[100]*6)[-1, 8, 8, 0] == 100

    # A one-pixel camera translation must line up the impulse exactly.
    images = []
    writer = travel_writer(lambda pixels, _: images.append(pixels), library)
    for shift in (0, 1):
        pixels = np.full((h, w, 3), 100, np.uint8)
        pixels[:, 30-shift] = 115
        writer(pixels, frame(color, x=2*shift/h, depth=z), 1)
    writer()
    assert images[0][8, 30, 0] == images[1][8, 29, 0] == 115
    print('Travel window, holds, stops, missing depth and translation passed')


    if '--benchmark' in sys.argv:
        # Native filter only. A translating camera over a noisy front-facing plane.
        import time
        h, w = 540, 960
        depth = np.full((h, w), 5., 'f')
        rng = np.random.default_rng(210)
        inputs = [rng.integers(118, 139, (h, w, 3), dtype=np.uint8) for _ in range(24)]
        poses = [frame(None, x=i*.01, depth=depth) for i in range(len(inputs))]
        writers = {'native': writer}
        if '--serial-reference' in sys.argv:
            reference = Path(sys.argv[sys.argv.index('--serial-reference')+1]).resolve()
            writers['serial'] = travel_writer(lambda pixels, _: images.append(pixels), reference)
        times = {name: [] for name in writers}
        for trial in range(4):
            expected = None
            for name in list(writers)[::1 if trial % 2 == 0 else -1]:
                emit = writers[name]
                images.clear()
                start = time.perf_counter()
                for pixels, pose in zip(inputs, poses):
                    emit(pixels, pose, 1)
                emit()
                times[name].append(1000*(time.perf_counter()-start)/len(inputs))
                assert len(images) == len(inputs)
                if expected is not None:
                    assert all(np.array_equal(a, b) for a, b in zip(expected, images))
                expected = images.copy()
        assert images[12].std() < inputs[12].std()
        for name, samples in times.items():
            print(f'Travel only {name}: {np.median(samples):.2f} ms/frame at {w}x{h}, '
                  f'noise std {inputs[12].std():.2f} -> {images[12].std():.2f}')
