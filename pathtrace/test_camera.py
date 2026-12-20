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


def check_instances(path):
    # Local trunk offset +X, quarter turn about Y with scale and translation.
    v = np.zeros((6, 11), '<f4')
    v[:, :3] = [(98,0,-2),(102,0,-2),(100,0,2),(0,0,0),(1,0,0),(0,1,0)]
    faces = np.array([[0,1,2,0],[3,4,5,1]], '<u4')
    m = np.array([[0,0,2,100],[0,3,0,0],[-2,0,0,0],[0,0,0,1]], '<f4')
    header = struct.pack('<5I', 0x32544646, 6, 2, 2, 1)
    data = header + v.tobytes() + faces.tobytes() + bytes(96) + struct.pack('<III',1,1,0)
    data += struct.pack('<4I',1,1,1,2) + m.T.tobytes()
    m[0,3] = 102
    data += m.T.tobytes()
    path.write_bytes(data)
    bounds = scene_bounds(path)
    assert np.allclose(bounds, [[98.16,0,-2],[102,3,1.84]]), bounds
    cam = auto_camera(path, bounds, 960, 540, False)
    assert np.allclose(cam['target'], [100,1.5,0]), cam
    for bad in (data[:-1], data+bytes(1), data[:-4]+struct.pack('<f',float('nan'))):
        path.write_bytes(bad)
        with np.testing.assert_raises(ValueError):
            scene_bounds(path)

def check_dof_wire(path):
    """Verify optional trailing (focus_m, lens_radius_m) camera DOF pairs."""
    cam = struct.pack('<8f', 0., 1., 5., 0., 1., 0., 45., 0.)
    pinhole = struct.pack('<I', 1) + cam
    assert len(pinhole) == 4 + 32
    dof_data = struct.pack('<I', 2) + cam * 2 + struct.pack('<4f', 5., 0.05, 10., 0.1)
    assert len(dof_data) == 4 + 2 * 40
    path.write_bytes(dof_data)
    poses = np.fromfile(path, dtype='V32', offset=4, count=2)
    assert len(poses) == 2
    pairs = np.fromfile(path, dtype='<2f4', offset=4 + 2 * 32, count=2)
    assert np.allclose(pairs, [[5., 0.05], [10., 0.1]])

if __name__ == '__main__':
    with TemporaryDirectory() as tmp:
        check(Path(tmp) / 'scene')
        check_instances(Path(tmp) / 'scene')
        check_dof_wire(Path(tmp) / 'cams')
