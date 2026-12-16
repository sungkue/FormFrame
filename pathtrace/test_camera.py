"""Direct checks of the photoreal camera, including obstructed sightlines."""
from pathlib import Path
from tempfile import TemporaryDirectory
import struct
import numpy as np
from prepare import _visibility, auto_camera, auto_keys, scene_bounds


def check(path):
    # Small object surrounded on three sides, with a single open side at -Z.
    points = []
    for a, b in [((-3, -3), (-3, 3)), ((-3, 3), (3, 3)), ((3, 3), (3, -3))]:
        p, q = (a[0], 0, a[1]), (b[0], 0, b[1])
        r, s = (a[0], 3, a[1]), (b[0], 3, b[1])
        points.extend([p, q, r, q, s, r])
    vertices = np.zeros((len(points), 11), '<f4')
    vertices[:, :3] = points
    faces = np.zeros((6, 4), '<u4')
    faces[:, :3] = np.arange(len(points)).reshape(-1, 3)
    faces[:, 3] = np.repeat(np.arange(3), 2)
    mats = np.zeros((3, 12), '<f4')
    mats[:, 6:9] = np.array([-1], '<i4').view('<f4')[0]
    hit = _visibility(vertices, faces)
    aim = np.array([0., 1.5, 0.])
    assert np.isclose(hit(np.array([0., 1.5, 6.]), aim), .5)
    assert hit(np.array([0., 1.5, -6.]), aim) == 1.
    for scale in (1., .01):
        with path.open('wb') as f:
            f.write(struct.pack('<5I', 0x31544646, len(points), len(faces), len(mats), 0))
            (vertices * scale).astype('<f4').tofile(f)
            faces.tofile(f)
            mats.tofile(f)
        bounds = scene_bounds(path)
        cam = auto_camera(path, bounds, 960, 540, True)
        assert cam['pos'][2] < -3*scale, cam
        assert np.allclose(cam['target'], aim * scale)
        assert auto_keys({'camera': cam}, path, 0, 1)[0]['pos'] == cam['pos']
        if scale < 1:
            portrait = auto_camera(path, bounds, 540, 960, False)
            assert np.linalg.norm(portrait['pos']) > np.linalg.norm(cam['pos'])


if __name__ == '__main__':
    with TemporaryDirectory() as tmp:
        check(Path(tmp) / 'scene')
