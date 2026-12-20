"""Validate a FormFrame .fft scene. Exit code: 0 valid (warnings allowed), 1 invalid."""
import argparse
import sys

import numpy as np

MAGIC = 0x31544646  # "FFT1"
INSTANCED = 0x32544646  # "FFT2"
MAX_TEXTURE_DIM = 32768  # CUDA 2D array limit
U4 = np.dtype("<u4")
# Packed on-disk layouts; sizes must match the static_assert in common.h.
VERTEX = np.dtype([("p", "<f4", 3), ("n", "<f4", 3), ("uv", "<f4", 2), ("color", "<f4", 3)])
MAT = np.dtype([
    ("base", "<f4", 3), ("metallic", "<f4"), ("roughness", "<f4"), ("normalScale", "<f4"),
    ("baseMap", "<i4"), ("mrMap", "<i4"), ("normalMap", "<i4"), ("emission", "<f4", 3),
])
assert VERTEX.itemsize == 44 and MAT.itemsize == 48


def flag(out, mask, message):
    """Append message with the count and first row where mask (1D or 2D) is true."""
    rows = mask.any(axis=1) if mask.ndim == 2 else mask
    count = np.count_nonzero(rows)
    if count:
        out.append(f"{message}: {count} (first at {int(np.argmax(rows))})")


def outside01(a):
    return (a < 0) | (a > 1)


def check_floats(label, rows, errors, stats):
    for name in rows.dtype.names:
        values = rows[name]
        if values.dtype.kind == "f":
            flag(errors, ~np.isfinite(values), f"{label}.{name} non-finite")
        if len(values):
            stats.append(f"{label}.{name}: min {values.min(axis=0)} max {values.max(axis=0)}")


def validate(data):
    """Check a uint8 array holding a whole .fft file; return (errors, warnings, stats)."""
    errors, warnings, stats = [], [], []
    offset = 0

    def take(dtype, count, what):
        nonlocal offset
        size = dtype.itemsize * count
        if size > len(data) - offset:
            raise ValueError(f"truncated {what}: need {size} bytes at offset {offset}, "
                             f"have {len(data) - offset}")
        chunk = data[offset:offset + size].view(dtype)
        offset += size
        return chunk

    try:
        magic, nv, nt, nm, ntex = take(U4, 5, "header").tolist()
        if magic not in (MAGIC, INSTANCED):
            raise ValueError(f"bad magic 0x{magic:08x}, expected FFT1 or FFT2")
        stats.append(f"vertices {nv}, triangles {nt}, materials {nm}, textures {ntex}")
        vertices = take(VERTEX, nv, "vertices")
        triangles = take(U4, nt * 4, "triangles").reshape(-1, 4)
        materials = take(MAT, nm, "materials")
    except ValueError as e:
        return [str(e)], warnings, stats

    for name, count in (("vertices", nv), ("triangles", nt), ("materials", nm)):
        if not count:
            errors.append(f"no {name}")

    with np.errstate(all="ignore"):  # non-finite input is reported, not warned about
        check_floats("vertex", vertices, errors, stats)
        check_floats("material", materials, errors, stats)

        flag(warnings, np.abs(np.linalg.norm(vertices["n"], axis=1) - 1) > 1e-2,
             "vertex normals not unit length")
        flag(warnings, outside01(vertices["uv"]), "UV outside [0,1] (needs wrap addressing)")
        flag(warnings, vertices["color"] < 0, "negative vertex color")

        bad_index = triangles[:, :3] >= nv
        flag(errors, bad_index, f"triangle vertex index >= {nv}")
        flag(errors, triangles[:, 3] >= nm, f"triangle material id >= {nm}")
        corners = vertices["p"][triangles[~bad_index.any(axis=1), :3]].astype(np.float64)
        area = np.linalg.norm(np.cross(corners[:, 1] - corners[:, 0],
                                       corners[:, 2] - corners[:, 0]), axis=1) / 2
        degenerate = np.count_nonzero(area == 0)
        if degenerate:
            warnings.append(f"zero-area triangles: {degenerate}")
        stats.append(f"surface area {area.sum():.6g}")

        flag(errors, outside01(materials["metallic"]), "metallic outside [0,1]")
        flag(errors, outside01(materials["roughness"]), "roughness outside [0,1]")
        flag(errors, materials["emission"] < 0, "negative emission")
        flag(warnings, outside01(materials["base"]), "base color outside [0,1]")
        for name in ("baseMap", "mrMap", "normalMap"):
            ids = materials[name].astype(np.int64)  # ntex is u32 and may exceed i32
            packed = ids < -1
            if name == "normalMap":
                ids[packed] = -(ids[packed]+2)//256-1
            elif name == "baseMap":
                p = -(ids[packed] + 2)
                ids[packed] = (p & 0x3ff) - 1
                flag(errors, (p < 0) | (p > 0x7ffffffe), "baseMap packed value out of range")
            elif name == "mrMap":
                p = -(ids[packed] + 2)
                ids[packed] = (p & 0x7fff) - 1
                em = p >> 15
                flag(errors, (p < 0) | (em < 0) | (em >= ntex), f"emissiveMap outside [0,{ntex})")
            flag(errors, (ids < -1) | (ids >= ntex), f"{name} outside [-1,{ntex})")

    try:
        for i in range(ntex):
            w, h = take(U4, 2, f"texture {i} size").tolist()
            if not (0 < w <= MAX_TEXTURE_DIM and 0 < h <= MAX_TEXTURE_DIM):
                errors.append(f"texture {i}: bad size {w}x{h}")
            pixels = take(np.dtype("u1"), w * h * 4, f"texture {i} pixels").reshape(-1, 4)
            if len(pixels):
                stats.append(f"texture {i}: {w}x{h} mean rgba {pixels.mean(axis=0).round(1)}")
        if magic == INSTANCED:
            groups = int(take(U4, 1, "group count")[0])
            if not 0 < groups <= nt:
                raise ValueError("invalid instance group count")
            end = None
            for i in range(groups):
                first, count, copies = take(U4, 3, f"group {i}").tolist()
                if not count or first + count > nt or (end is not None and first != end):
                    raise ValueError(f"group {i}: invalid triangle range")
                end = first + count
                if not copies:
                    raise ValueError(f"group {i}: no instances")
                matrices = take(np.dtype("<f4"), 16 * copies, f"group {i} transforms").reshape(-1, 4, 4)
                # Column-major transforms. Reflections are valid but singular matrices are not.
                if not np.isfinite(matrices).all() or not (matrices[:, :, 3] == (0, 0, 0, 1)).all():
                    raise ValueError(f"group {i}: invalid affine transform")
                if (np.linalg.det(matrices[:, :3, :3].astype(float)) == 0).any():
                    raise ValueError(f"group {i}: singular transform")
                stats.append(f"group {i}: {count} triangles x {copies} instances")
            if end != nt:
                raise ValueError("ungrouped triangles after instances")
        if offset != len(data):
            errors.append(f"{len(data) - offset} trailing bytes after offset {offset}")
    except ValueError as e:
        errors.append(str(e))
    return errors, warnings, stats


def validate_vert_delta(data, nv):
    """Validate a PTV1 vertex delta file against a scene vertex count."""
    errors = []
    offset = 0
    if len(data) < 8:
        return ["truncated PTV1 header"]
    magic, span_count = data[:8].view(U4).tolist()
    offset = 8
    if magic != 0x31565450:
        return [f"bad PTV1 magic 0x{magic:08x}"]
    for i in range(span_count):
        if len(data) - offset < 8:
            errors.append(f"truncated span {i} header")
            break
        v_start, v_count = data[offset:offset + 8].view(U4).tolist()
        offset += 8
        if v_start > nv or v_count > nv - v_start:
            errors.append(f"span {i}: [{v_start}, {v_start + v_count}) exceeds {nv} vertices")
            break
        need = v_count * VERTEX.itemsize
        if need > len(data) - offset:
            errors.append(f"truncated span {i} vertices")
            break
        verts = data[offset:offset + need].view(VERTEX)
        offset += need
        with np.errstate(all="ignore"):
            check_floats(f"span[{i}]", verts, errors, [])
    if offset != len(data) and not errors:
        errors.append(f"{len(data) - offset} trailing bytes in PTV1")
    return errors


def self_test():
    def scene(index=2, material=0, base_map=0, mr_map=-1, x=0.0, tail=b""):
        v = np.zeros(3, VERTEX)
        v["p"] = np.eye(3)
        v["p"][0, 1] = x
        v["n"] = (0, 0, 1)
        m = np.zeros(1, MAT)
        m["baseMap"], m["mrMap"], m["normalMap"] = base_map, mr_map, -1
        blob = (np.array([MAGIC, 3, 1, 1, 1], U4).tobytes() + v.tobytes()
                + np.array([0, 1, index, material], U4).tobytes() + m.tobytes()
                + np.array([1, 1], U4).tobytes() + b"\xff" * 4 + tail)
        return np.frombuffer(blob, np.uint8)

    good = scene()
    assert validate(good)[:2] == ([], []), validate(good)
    packed_spec_base = -2 - ((1 & 0x3ff) | (32 << 10) | (32 << 17) | (32 << 24))
    packed_spec_nobase = -2 - ((0 & 0x3ff) | (64 << 10) | (64 << 17) | (64 << 24))
    packed_mr_em = -2 - ((1 & 0x7fff) | (0 << 15))
    packed_nomr_em = -2 - ((0 & 0x7fff) | (0 << 15))
    for ok in (scene(base_map=packed_spec_base), scene(base_map=packed_spec_nobase),
               scene(mr_map=packed_mr_em), scene(mr_map=packed_nomr_em)):
        assert validate(ok)[:2] == ([], []), validate(ok)
    bad_spec_base = -2 - ((2 & 0x3ff) | (64 << 10) | (64 << 17) | (64 << 24))
    bad_mr_em = -2 - ((0 & 0x7fff) | (1 << 15))
    bad_magic = good.copy()
    bad_magic[0] = 0
    for bad in (scene(index=3), scene(material=1), scene(base_map=1),
                scene(base_map=bad_spec_base), scene(mr_map=bad_mr_em),
                scene(x=np.nan), scene(tail=b"\0"), good[:-1], good[:100], good[:3], bad_magic):
        assert len(validate(bad)[0]) == 1, validate(bad)
    v_delta = np.zeros(2, VERTEX)
    v_delta["n"] = (0, 0, 1)
    ptv = np.frombuffer(np.array([0x31565450, 1, 1, 2], U4).tobytes() + v_delta.tobytes(), np.uint8)
    assert validate_vert_delta(ptv, 3) == []
    assert validate_vert_delta(ptv, 2) != []
    def instanced(first=0, count=1, copies=1, matrix=np.eye(4)):
        tail = np.array([1, first, count, copies], U4).tobytes() + matrix.astype("<f4").tobytes()
        data = scene(tail=tail).copy()
        data[:4].view(U4)[0] = INSTANCED
        return data

    reflected = np.diag([-1., 2., 3., 1.])
    reflected[3, :3] = [5, 0, 7]
    assert validate(instanced(matrix=reflected))[:2] == ([], [])
    for bad in (instanced(first=1), instanced(count=0), instanced(copies=0), instanced(copies=2),
                instanced(matrix=reflected.T), instanced(matrix=np.diag([0., 1., 1., 1.])),
                instanced(matrix=np.diag([1., np.nan, 1., 1.])), instanced()[:-1]):
        assert len(validate(bad)[0]) == 1, validate(bad)
    print("self-test passed")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("scene", nargs="?", default="scene.fft")
    parser.add_argument("--self-test", action="store_true", help="run built-in checks and exit")
    args = parser.parse_args()
    if args.self_test:
        self_test()
        return 0
    try:
        data = np.asarray(np.memmap(args.scene, np.uint8, "r"))
    except (OSError, ValueError) as e:  # ValueError: empty file
        print(f"ERROR: cannot read {args.scene}: {e}", file=sys.stderr)
        return 1
    errors, warnings, stats = validate(data)
    for line in stats:
        print(line)
    for line in warnings:
        print(f"WARNING: {line}")
    for line in errors:
        print(f"ERROR: {line}")
    print(f"{'INVALID' if errors else 'OK'}: {len(errors)} errors, {len(warnings)} warnings")
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main())
