"""Compare two renders of the same sequence: python check.py DIR_A DIR_B > report.json

Each directory holds 0000.exr, 0001.exr, ... in linear RGB. Differences only, no winner.
Self-check without files: python check.py --selftest
"""
import json
import os
import sys
from pathlib import Path

os.environ["OPENCV_IO_ENABLE_OPENEXR"] = "1"  # must be set before cv2 is imported
import cv2
import numpy as np

QUANTILES = (0.01, 0.05, 0.25, 0.5, 0.75, 0.95, 0.99, 0.999)
REC709 = np.array([0.2126, 0.7152, 0.0722])
LOG_EPS = 1e-4


class Mismatch(Exception):
    pass


def frame_names(directory):
    names = {p.name for p in Path(directory).glob("*.exr")}
    if not names:
        raise Mismatch(f"no .exr files in {directory}")
    if names != {f"{i:04d}.exr" for i in range(len(names))}:
        raise Mismatch(f"{directory}: frames must be contiguous from 0000.exr with no other .exr files")
    return sorted(names, key=lambda n: int(n[:-4]))


def load(path):
    img = cv2.imread(str(path), cv2.IMREAD_UNCHANGED)
    if img is None:
        raise Mismatch(f"cannot read {path}")
    if img.ndim != 3 or img.shape[2] != 3 or img.dtype != np.float32:
        raise Mismatch(f"{path}: expected 3-channel float, got {img.shape} {img.dtype}")
    return img[..., ::-1].astype(np.float64)  # OpenCV loads BGR


def load_pairs(dir_a, dir_b):
    names_a, names_b = frame_names(dir_a), frame_names(dir_b)
    if names_a != names_b:
        raise Mismatch(f"frame count differs: {len(names_a)} vs {len(names_b)}")
    for name in names_a:
        yield name, load(Path(dir_a) / name), load(Path(dir_b) / name)


def rmse(total, count):
    return float(np.sqrt(total / count)) if count else None


def describe(img, valid):
    rgb = img[valid]
    return {
        "nonfinite_pixels": int((~np.isfinite(img).all(axis=2)).sum()),
        "negative_pixels": int((rgb < 0).any(axis=1).sum()),
        "mean_rgb": rgb.mean(axis=0).tolist() if len(rgb) else None,
        "quantiles_rgb": {str(q): v.tolist() for q, v in zip(QUANTILES, np.quantile(rgb, QUANTILES, axis=0))}
        if len(rgb) else None,
    }


def compare(pairs):
    frames, shape, previous = [], None, None
    pixels = temporal_pixels = 0
    rgb_sum = {"a": np.zeros(3), "b": np.zeros(3)}
    square_sum, temporal_sum = np.zeros(2), np.zeros(2)  # linear, log2

    for name, a, b in pairs:
        shape = shape or a.shape
        if a.shape != shape or b.shape != shape:
            raise Mismatch(f"{name}: size {a.shape} vs {b.shape}, sequence is {shape}")

        # Both renders are measured over the same pixels, so one bad pixel drops out of both.
        valid = np.isfinite(a).all(axis=2) & np.isfinite(b).all(axis=2)
        lum_a, lum_b = (np.where(valid[..., None], x, 0) @ REC709 for x in (a, b))
        log_a, log_b = (np.log2(np.maximum(y, 0) + LOG_EPS) for y in (lum_a, lum_b))
        residual = np.stack([lum_a - lum_b, log_a - log_b])

        count = int(valid.sum())
        squares = (residual[:, valid] ** 2).sum(axis=1)
        frame = {
            "frame": name,
            "valid_pixels": count,
            "a": describe(a, valid),
            "b": describe(b, valid),
            "luminance_rmse": rmse(squares[0], count),
            "log2_luminance_rmse": rmse(squares[1], count),
        }
        pixels += count
        square_sum += squares
        rgb_sum["a"] += a[valid].sum(axis=0)
        rgb_sum["b"] += b[valid].sum(axis=0)

        # RMSE of (A_t - B_t) - (A_t-1 - B_t-1): scene motion cancels, flicker in either remains.
        if previous is not None:
            both = valid & previous[0]
            count = int(both.sum())
            squares = ((residual - previous[1])[:, both] ** 2).sum(axis=1)
            frame["temporal_residual_rmse"] = rmse(squares[0], count)
            frame["log2_temporal_residual_rmse"] = rmse(squares[1], count)
            temporal_pixels += count
            temporal_sum += squares
        previous = valid, residual
        frames.append(frame)

    return {
        "height": shape[0],
        "width": shape[1],
        "frame_count": len(frames),
        "luminance_weights": REC709.tolist(),
        "log_epsilon": LOG_EPS,
        "overall": {
            "valid_pixels": pixels,
            "nonfinite_pixels": {k: sum(f[k]["nonfinite_pixels"] for f in frames) for k in rgb_sum},
            "mean_rgb": {k: (v / pixels).tolist() if pixels else None for k, v in rgb_sum.items()},
            "luminance_rmse": rmse(square_sum[0], pixels),
            "log2_luminance_rmse": rmse(square_sum[1], pixels),
            "temporal_residual_rmse": rmse(temporal_sum[0], temporal_pixels),
            "log2_temporal_residual_rmse": rmse(temporal_sum[1], temporal_pixels),
        },
        "frames": frames,
    }


def selftest():
    base = np.ones((2, 2, 3))
    bad = base.copy()
    bad[0, 0, 0] = np.nan
    # A constant offset is a difference but not flicker; the NaN pixel must not leak into it.
    overall = compare([("0", bad, base * 3), ("1", base * 2, base * 4)])["overall"]
    assert np.isclose(overall["luminance_rmse"], 2)
    assert np.isclose(overall["temporal_residual_rmse"], 0)
    assert overall["nonfinite_pixels"] == {"a": 1, "b": 0} and overall["valid_pixels"] == 7
    flicker = compare([("0", base, base), ("1", base * 2, base)])["overall"]
    assert np.isclose(flicker["temporal_residual_rmse"], 1)
    assert np.isclose(flicker["log2_luminance_rmse"], np.sqrt(0.5), atol=1e-3)
    try:
        compare([("0", base, np.ones((2, 3, 3)))])
    except Mismatch:
        return
    raise AssertionError("size mismatch accepted")


if __name__ == "__main__":
    if sys.argv[1:] == ["--selftest"]:
        selftest()
        sys.exit()
    if len(sys.argv) != 3:
        sys.exit("usage: check.py DIR_A DIR_B")
    try:
        report = compare(load_pairs(*sys.argv[1:]))
    except Mismatch as error:
        sys.exit(f"rejected: {error}")
    print(json.dumps({"a": sys.argv[1], "b": sys.argv[2], **report}, indent=2, allow_nan=False))
