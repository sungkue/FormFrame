# Appended to nedo_solver.py by the daemon. stdout is reserved for binary replies.
import gc
import struct
import traceback

stream = sys.stdin.buffer
solver = None
while header := stream.read(8):
    try:
        mesh_size, data_size = struct.unpack("<II", header)
        mesh = stream.read(mesh_size)
        data = stream.read(data_size)
        if mesh:
            if solver is not None:
                solver = None
                gc.collect()  # Release cycles between NeDO and its CUDA graphs.
            n, f, b, density = struct.unpack_from("<IIId", mesh)
            rest = np.frombuffer(mesh, "<f4", 3*n, 20).reshape(n, 3)
            triangles = np.frombuffer(mesh, "<i4", 3*(f+b), 20+12*n).reshape(-1, 3)
            pins = np.frombuffer(mesh, np.bool_, n, 20+12*(n+f+b))
            solver = Solver(Path(sys.argv[2]), rest, triangles[:f], pins, triangles[f:],
                            {"sheet_density": density} if density else {})
        nb, dt, gravity = struct.unpack_from("<Idd", data)
        values = np.frombuffer(data, "<f4", offset=20).reshape(3*n+2*nb, 3)
        p, v = solver.step(values[:n], values[n:2*n], values[2*n:3*n],
                           values[3*n:3*n+nb], values[3*n+nb:], dt, gravity)
        if p.shape != (n, 3) or v.shape != (n, 3):
            raise ValueError("invalid NeDO output dimensions")
        output.write(struct.pack("<I", 0))
        for array in (p, v):
            output.write(array.astype("<f4", copy=False).tobytes())
        output.flush()
    except Exception:
        error = traceback.format_exc().encode("utf8")[-8000:]
        output.write(struct.pack("<I", len(error)) + error)
        output.flush()
        break
