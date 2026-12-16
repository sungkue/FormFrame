"""Static-scene display filters. Neither pass feeds its own output back into history."""
import cv2
import numpy as np


def projection(pose, w, h):
    # World direction to pixel centre, matching primary() in ray.h.
    pos, target = pose[:3], pose[3:6]
    forward = target - pos
    forward /= np.linalg.norm(forward)
    right = np.array([-forward[2], 0., forward[0]])
    if right @ right <= 1.e-12:
        right[:] = (1, 0, 0)
    else:
        right /= np.linalg.norm(right)
    up = np.cross(right, forward)
    roll = np.deg2rad(pose[7])
    c, s = np.cos(roll), np.sin(roll)
    focal = .5*h / np.tan(np.deg2rad(pose[6])*.5)
    return np.array([[focal*c, -focal*s, (w-1)*.5],
                     [-focal*s, -focal*c, (h-1)*.5],
                     [0., 0., 1.]]) @ np.array([right, up, forward])


def reproject(current, other):
    rgb, pos, matrix, depth = current
    source, origin, view, z = other
    h, w = rgb.shape[:2]
    transform = view @ np.linalg.inv(matrix)
    # Avoid behind-camera projections on cuts.
    if transform[2] @ [(w-1)*.5, (h-1)*.5, 1.] <= 0:
        return None
    if np.array_equal(pos, origin):
        # All rays share an origin. Rotation, zoom and roll need no depth.
        # OpenCV 5 blends the transparent destination into cubic border
        # samples. Explicitly exclude footprints that reach outside the view.
        if cv2.getVersionMajor() >= 5:
            inside = np.zeros((h, w), np.uint8)
            inside[2:-2, 2:-2] = 1
            valid = cv2.warpPerspective(inside, transform, (w, h),
                                        flags=cv2.INTER_NEAREST | cv2.WARP_INVERSE_MAP)
            warped = cv2.warpPerspective(source, transform, (w, h),
                                         flags=cv2.INTER_CUBIC | cv2.WARP_INVERSE_MAP)
            warped[valid == 0] = -2.
            return warped
        return cv2.warpPerspective(source, transform, (w, h),
                                   flags=cv2.INTER_CUBIC | cv2.WARP_INVERSE_MAP,
                                   dst=np.full_like(source, -2.), borderMode=cv2.BORDER_TRANSPARENT)
    if depth is None or z is None:
        return None
    # Map each current surface point into the source camera. A source
    # silhouette or a nearer occluder invalidates the sampling footprint.
    offset = view @ (pos-origin)
    y, x = np.ogrid[:h, :w]
    y, x = y.astype("f"), x.astype("f")
    transform = transform.astype("f")
    def project(i):
        a, b, c = transform[i]
        return (a*x+b*y+c)*depth + np.float32(offset[i])
    expected = project(2)
    inv = 1 / np.maximum(expected, 1.e-8)
    u, v = project(0)*inv, project(1)*inv
    def sample(data):
        return cv2.remap(data, u, v, cv2.INTER_LINEAR)
    valid = (depth > 0) & (expected > 0)
    valid &= sample(cv2.erode(z, None)) > expected*.98
    valid &= sample(cv2.dilate(z, None)) < expected*1.02
    warped = sample(source)
    warped[~valid] = -2
    return warped


def stabilize(current, prev, following):
    rgb = current[0]
    correction = np.zeros_like(rgb)
    for other in (prev, following):
        if other is None:
            continue
        warped = reproject(current, other)
        if warped is None:
            continue
        # Derive a robust noise scale from the aligned pair. Reject large
        # changes instead of smearing highlights or a newly exposed surface.
        cv2.subtract(warped, rgb, dst=warped)
        subset = np.abs(warped[::8, ::8]).max(axis=2)
        overlap = subset[subset < 1.]
        if overlap.size < subset.size*.5:
            continue
        # Reject, rather than clip, outliers. Bound the threshold in RGB8 units.
        limit = float(np.clip(np.median(overlap)*5, 3/255, 24/255))
        valid = cv2.inRange(warped, (-limit,)*3, (limit,)*3)
        cv2.accumulate(warped, correction, mask=valid)
    return cv2.addWeighted(rgb, 1., correction, 1/3, 0.)

def rotation_view(cameras, width, height):
    """Fit one supersampled pinhole image to a bounded fixed-eye pan."""
    if len(cameras) < 16 or np.any(cameras[:, :3] != cameras[0, :3]):
        return None
    # Use the original path for zooms, very large frames and short/held shots.
    if not 1 <= cameras[0, 6] <= 120 or np.any(cameras[:, 6] != cameras[0, 6]):
        return None
    if width*height > 1048576 or max(width, height) >= 16384:
        return None
    views = np.unique(cameras, axis=0)
    if len(views) < 16:
        return None
    center = cameras[len(cameras)//2].copy()
    focal = height / np.tan(np.deg2rad(center[6])*.5)
    # Project image boundaries, not pixel centers. A positive denominator
    # at all four corners guarantees a finite mapping over the entire view.
    basis = projection(center, 2*width, 2*height)
    basis[:2] -= np.array([[width-.5], [height-.5]]) * basis[2]
    corners = np.array([[0, width, width, 0], [0, 0, height, height], [1, 1, 1, 1]], float)
    corners[:2] -= .5
    extent = np.zeros(2)
    for view in views:
        rays = basis @ np.linalg.inv(projection(view, width, height)) @ corners
        if rays[2].min() < .5 or rays[2].max() > 2:
            return None
        extent = np.maximum(extent, np.max(np.abs(rays[:2]/rays[2]), axis=1))
    w, h = (int(np.ceil(v+3))*2 for v in extent)
    # Limit worker and OIDN allocations and never trace more than half
    # the independent pixel budget. Keep the ordinary path for wide sweeps.
    if max(w, h) >= 32767 or w*h > min(4194304, len(views)*width*height//2):
        return None
    center[6] = np.degrees(2*np.arctan(h/(2*focal)))
    center = center.astype('<f4')
    return center, w, h


def sample_view(image, transform, width, height):
    # Each group of four subpixel samples integrates one linear EXR pixel.
    transform = transform @ np.array([[.5, 0., -.25], [0., .5, -.25], [0., 0., 1.]])
    hi = cv2.warpPerspective(image, transform, (2*width, 2*height),
                             flags=cv2.INTER_LINEAR | cv2.WARP_INVERSE_MAP)
    return cv2.resize(hi, (width, height), interpolation=cv2.INTER_AREA)


def travel_library(directory):
    """Build a missing or stale source-tree filter once. Archives ship it."""
    import os
    import subprocess
    import sys
    import tempfile
    from pathlib import Path

    mac = sys.platform == 'darwin'
    library = directory / ('travel.dylib' if mac else 'travel.dll')
    source = Path(__file__).resolve().with_name('travel.cpp')
    if library.is_file() and (not source.is_file() or source.stat().st_mtime_ns <= library.stat().st_mtime_ns):
        return library
    if not source.is_file():
        raise RuntimeError(f'Missing {library}. Install the complete matching Path runtime.')
    with tempfile.TemporaryDirectory(dir=directory) as tmp:
        cmd = (['xcrun', 'clang++', '-std=c++17', '-O3', '-fblocks', '-dynamiclib',
                '-mmacosx-version-min=14.0', str(source), '-o', library.name] if mac else
               [str(source.with_name('build-travel.cmd'))])
        subprocess.run(cmd, cwd=tmp, check=True, stdout=sys.stderr)
        os.replace(Path(tmp) / library.name, library)
    return library


def travel_writer(write, library):
    """Stream each distinct pose once. Hold repeats belong to the output only."""
    import ctypes as C
    from collections import deque

    class View(C.Structure):
        _fields_ = [('rgb', C.c_void_p), ('depth', C.c_void_p), ('matrix', C.c_float * 12)]

    kernel = C.CDLL(str(library)).travel_v1
    kernel.argtypes = [C.POINTER(View), C.c_int, C.c_int, C.c_int, C.c_int, C.c_void_p]
    kernel.restype = None
    window = deque()
    center = 0

    def emit():
        nonlocal center
        pixels, pos, matrix, _, copies = window[center]
        h, w = pixels.shape[:2]
        inverse = np.linalg.inv(matrix)
        views = (View * len(window))()
        for i, (rgb, origin, view, depth, _) in enumerate(window):
            transform = view @ inverse
            if transform[2] @ [(w-1)*.5, (h-1)*.5, 1.] <= 0:
                continue  # zero matrix stops traversal on this side
            views[i].rgb = rgb.ctypes.data
            views[i].depth = depth.ctypes.data
            views[i].matrix[:] = np.column_stack((transform, view @ (pos-origin))).ravel()
        result = np.empty_like(pixels)
        kernel(views, len(window), center, w, h, result.ctypes.data)
        write(result, copies)
        if center == 5:
            window.popleft()
        else:
            center += 1

    def push(pixels=None, pose=None, copies=0):
        nonlocal center
        if pose is None or pose[3] is None:
            while center < len(window):
                emit()
            window.clear()
            center = 0
            if pixels is not None:
                write(pixels, copies)
            return
        depth = pose[3]
        if (pixels.dtype != np.uint8 or pixels.shape != (*depth.shape, 3)
                or depth.ndim != 2 or depth.dtype != np.float32
                or not pixels.flags.c_contiguous or not depth.flags.c_contiguous
                or (window and pixels.shape != window[0][0].shape)):
            raise ValueError('Expected matching contiguous RGB8 and float32 depth planes')
        window.append((pixels, *pose[1:], copies))
        if len(window) - center == 6:
            emit()

    return push
