"""Minimal uncompressed RGB float32 scanline OpenEXR writer."""
import struct

import numpy as np


def write(path, w, h, data):
    """data: HxWx3 RGB float32, row 0 is the top of the image."""
    if data.shape != (h, w, 3):
        raise ValueError(f"expected shape {(h, w, 3)}, got {data.shape}")

    def attr(name, kind, value):
        return name + b"\0" + kind + b"\0" + struct.pack("<i", len(value)) + value

    # EXR requires channels in alphabetical order; pixel type 2 = FLOAT.
    channels = b"".join(c + b"\0" + struct.pack("<4i", 2, 0, 1, 1) for c in (b"B", b"G", b"R")) + b"\0"
    window = struct.pack("<4i", 0, 0, w - 1, h - 1)
    header = (
        struct.pack("<2i", 20000630, 2)
        + attr(b"channels", b"chlist", channels)
        + attr(b"compression", b"compression", b"\0")
        + attr(b"dataWindow", b"box2i", window)
        + attr(b"displayWindow", b"box2i", window)
        + attr(b"lineOrder", b"lineOrder", b"\0")
        + attr(b"pixelAspectRatio", b"float", struct.pack("<f", 1))
        + attr(b"screenWindowCenter", b"v2f", struct.pack("<2f", 0, 0))
        + attr(b"screenWindowWidth", b"float", struct.pack("<f", 1))
        + b"\0"
    )

    # One chunk per scanline: y, byte count, then all B, all G, all R.
    rows = np.empty(h, dtype=[("y", "<i4"), ("size", "<i4"), ("bgr", "<f4", (3, w))])
    rows["y"] = np.arange(h)
    rows["size"] = 12 * w
    rows["bgr"] = data[:, :, ::-1].transpose(0, 2, 1)
    offsets = np.arange(h, dtype="<u8") * rows.itemsize + len(header) + 8 * h

    with open(path, "wb") as f:
        f.write(header)
        f.write(offsets.tobytes())
        f.write(rows.tobytes())


if __name__ == "__main__":
    import os
    import tempfile

    W, H = 3, 2
    img = np.arange(W * H * 3, dtype=np.float32).reshape(H, W, 3) - 0.5
    with tempfile.TemporaryDirectory() as tmp:
        out = os.path.join(tmp, "t.exr")
        write(out, W, H, img)
        with open(out, "rb") as f:
            raw = f.read()

    assert raw[:8] == bytes.fromhex("762f310102000000")
    pos, attrs = 8, {}
    while raw[pos]:
        name, _, rest = raw[pos:].split(b"\0", 2)
        pos = len(raw) - len(rest)
        size = struct.unpack_from("<i", raw, pos)[0]
        attrs[name] = raw[pos + 4:pos + 4 + size]
        pos += 4 + size
    assert len(attrs) == 8 and len(attrs[b"channels"]) == 55
    assert struct.unpack("<4i", attrs[b"dataWindow"]) == (0, 0, W - 1, H - 1)
    for y, off in enumerate(struct.unpack_from(f"<{H}Q", raw, pos + 1)):
        assert struct.unpack_from("<2i", raw, off) == (y, 12 * W)
        planes = np.frombuffer(raw, "<f4", 3 * W, off + 8).reshape(3, W)
        assert np.array_equal(planes[::-1].T, img[y])
    assert off + 8 + 12 * W == len(raw)
    print("exr ok")
