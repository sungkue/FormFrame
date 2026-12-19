"""Optional ABI regression check. python compare.py path/to/ff_korean.dll path/to/Architecture"""
import ctypes as c
import gzip
from pathlib import Path
import statistics
import struct
import sys
import time


def same_geometry(expected, actual):
    if len(expected) != len(actual) or actual[:4] != b"INK1":
        return False
    offset = 4
    while offset < len(expected):
        n, m = struct.unpack_from("<II", expected, offset)
        xyz = offset + 8
        colors = xyz + 12 * n
        end = colors + 4 * n + 2 * m
        if expected[offset:xyz] != actual[offset:xyz] or expected[colors:end] != actual[colors:end]:
            return False
        # Equal signed zeros are interchangeable when welding coincident vertices.
        if struct.unpack_from(f"<{n*3}f", expected, xyz) != struct.unpack_from(f"<{n*3}f", actual, xyz):
            return False
        offset = end
    return offset == len(expected)


def compare(lib_path, reference):
    lib = c.CDLL(str(lib_path.resolve()))
    lib.ff_house.argtypes = [c.c_uint32] * 3 + [c.POINTER(c.c_size_t)]
    lib.ff_house.restype = c.c_void_p
    lib.ff_house_free.argtypes = [c.c_void_p, c.c_size_t]
    lib.ff_house_free.restype = None
    failures, times = [], []
    identical = 0
    for number in range(1, 25):
        for variant, suffix in enumerate("ab"):
            path = reference / f"{number:02}{suffix}.ffhouse"
            expected = gzip.decompress(path.read_bytes())
            length = c.c_size_t()
            before = time.perf_counter()
            ptr = lib.ff_house(number, variant, 0, c.byref(length))
            times.append((time.perf_counter() - before) * 1000)
            if not ptr:
                failures.append(f"{path.name}: null")
                continue
            try:
                actual = c.string_at(ptr, length.value)
            finally:
                lib.ff_house_free(ptr, length)
            if expected == actual:
                identical += 1
            elif not same_geometry(expected, actual):
                first = next((i for i, (x, y) in enumerate(zip(expected, actual)) if x != y),
                             min(len(expected), len(actual)))
                failures.append(f"{path.name}: {len(expected)} vs {len(actual)} bytes, first diff at {first}")
    print(f"{len(times)-len(failures)}/{len(times)} exact geometry and colors ({identical} byte-identical), "
          f"median {statistics.median(times):.2f} ms, max {max(times):.2f} ms (generation + packing)")
    if failures:
        raise SystemExit("\n".join(failures))


if __name__ == "__main__":
    compare(Path(sys.argv[1]), Path(sys.argv[2]))
