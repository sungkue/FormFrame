"""Three-frame display filter for static scenes. Never reproject a filtered image."""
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
