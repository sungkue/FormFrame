"""Optional MP4 sink for FormFrame Path. No Blender process or bpy import."""
import contextlib
import ctypes as C
import importlib.util
import os
from pathlib import Path
import subprocess
import sys

import numpy as np

P, S, I, Z = C.c_void_p, C.c_char_p, C.c_int, C.c_size_t
MAC = sys.platform == 'darwin'


@contextlib.contextmanager
def filter_rgb(directory, mode, w, h):
    if mode == 'off':
        yield lambda rgb: rgb
        return
    if MAC and mode == 'cuda':
        raise ValueError('On macOS select --denoise metal, cpu or off')
    with contextlib.nullcontext() if MAC else os.add_dll_directory(str(directory)):
        dll = C.CDLL(str(directory / ('libOpenImageDenoise.dylib' if MAC else 'OpenImageDenoise.dll')))
        def fn(name, ret, *args):
            f = getattr(dll, 'oidn' + name)
            f.argtypes, f.restype = args, ret
            return f
        device = filt = None
        buffers = []
        def check():
            text = S()
            err = fn('GetDeviceError', I, P, C.POINTER(S))(device, C.byref(text))
            if err:
                raise RuntimeError(f'OIDN {err}: {(text.value or b"").decode(errors="replace")}')
        kind = {'cuda': 3, 'cpu': 1, 'metal': 5}[mode]
        size = w*h*3*4
        try:
            device = fn('NewDevice', P, I)(kind)
            check()
            if not device:
                raise RuntimeError(f'OIDN {mode} unavailable')
            fn('CommitDevice', None, P)(device)
            check()
            if fn('GetDeviceInt', I, P, S)(device, b'type') != kind:
                raise RuntimeError('Unexpected OIDN backend')
            filt = fn('NewFilter', P, P, S)(device, b'RT')
            check()
            for name in (b'color', b'output'):
                buffers.append(fn('NewBuffer', P, P, Z)(device, size))
                check()
                fn('SetFilterImage', None, P, S, P, I, Z, Z, Z, Z, Z)(
                    filt, name, buffers[-1], 3, w, h, 0, 0, 0)
            fn('SetFilterBool', None, P, S, C.c_bool)(filt, b'hdr', True)
            fn('SetFilterInt', None, P, S, I)(filt, b'quality', 6)
            fn('CommitFilter', None, P)(filt)
            check()
            dst = np.empty((h, w, 3), np.float32)
            upload = fn('WriteBuffer', None, P, Z, Z, P)
            execute = fn('ExecuteFilter', None, P)
            read = fn('ReadBuffer', None, P, Z, Z, P)
            def apply(rgb):
                if rgb.shape != dst.shape or rgb.dtype != dst.dtype or not rgb.flags.c_contiguous:
                    raise ValueError('Expected a contiguous H x W x 3 float32 frame')
                upload(buffers[0], 0, size, rgb.ctypes.data)
                execute(filt)
                read(buffers[1], 0, size, dst.ctypes.data)
                check()
                if not np.isfinite(dst).all():
                    raise ValueError('Non-finite denoised frame')
                return dst
            yield apply
        finally:
            if filt:
                fn('ReleaseFilter', None, P)(filt)
            for buf in buffers:
                if buf:
                    fn('ReleaseBuffer', None, P)(buf)
            if device:
                fn('ReleaseDevice', None, P)(device)


@contextlib.contextmanager
def movie(args, tmp, cameras=None, rotation=None):
    runtime = Path(__file__).resolve().parent / 'runtime'
    if runtime.is_dir():
        sys.path.insert(0, str(runtime))
    override = os.environ.get('FORMFRAME_FFMPEG')
    still = getattr(args, 'still', False)
    encoder = b'png' if still else b'libx264'
    candidates = [Path(override)] if override else [
        Path(d)/('ffmpeg' if MAC else 'ffmpeg.exe') for d in os.get_exec_path() if Path(d).is_absolute()]
    for ff in candidates:
        if not ff.is_absolute() or not ff.is_file():
            continue
        probe = subprocess.run([str(ff), '-hide_banner', '-encoders'],
                               capture_output=True, timeout=15)
        if not probe.returncode and any(line.split()[1:2] == [encoder]
                                        for line in probe.stdout.splitlines()):
            break
    else:
        raise RuntimeError(f'Need FFmpeg with {encoder.decode()} on PATH or an absolute FORMFRAME_FFMPEG path')
    ff = str(ff)
    lib = Path(os.environ.get('FORMFRAME_OIDN_DIR', runtime / 'bpy')).resolve()
    if not lib.exists() and 'FORMFRAME_OIDN_DIR' not in os.environ:
        spec = importlib.util.find_spec('bpy')
        if spec and spec.origin:
            lib = Path(spec.origin).parent
    color_root = runtime/'bpy' if MAC else lib
    if MAC and 'FORMFRAME_OIDN_DIR' not in os.environ:
        lib = runtime/'oidn-2.5.1.arm64.macos/lib'
        if not lib.is_dir():
            lib = Path(os.environ.get('HOMEBREW_PREFIX', '/opt/homebrew'))/'opt/open-image-denoise/lib'
    config = Path(os.environ.get('FORMFRAME_OCIO_CONFIG', color_root/'4.5/datafiles/colormanagement/config.ocio'))
    if not config.is_file():
        raise RuntimeError('Missing AgX config. See pathtrace/README.md for video dependencies.')
    import PyOpenColorIO as ocio
    view = ocio.DisplayViewTransform(src='scene_linear', display='sRGB', view='AgX')
    processor = ocio.Config.CreateFromFile(str(config)).getProcessor(view).getDefaultCPUProcessor()
    gain = np.float32(2.0**args.ev)
    if not np.isfinite(gain) or gain <= 0:
        raise ValueError('Unrepresentable EV')
    target = tmp / ('film.png' if still else 'film.mp4')
    cmd = [ff, '-nostdin', '-loglevel','error','-f','rawvideo','-pix_fmt','rgb24',
           '-s',f'{args.width}x{args.height}','-r',str(args.fps),'-i','-',
           *(['-frames:v','1','-update','1'] if still else ['-c:v','libx264','-crf','16','-threads','5','-pix_fmt','yuv420p']),str(target)]
    size = rotation[1:] if rotation else (args.width, args.height)
    with filter_rgb(lib, args.denoise, *size) as denoise:
        with subprocess.Popen(cmd, stdin=subprocess.PIPE) as enc:
            if cameras is not None:
                from temporal import projection, stabilize
            previous = current = None
            copies = 0

            def write(pixels, count):
                for _ in range(count):
                    enc.stdin.write(pixels)

            travel = None
            library = args.bin.resolve() / 'travel.dll'
            if (sys.platform == 'win32' and cameras is not None and rotation is None
                    and np.any(cameras[:, :3] != cameras[0, :3]) and library.is_file()
                    and os.getenv('FORMFRAME_PT_TRAVEL', '1') != '0'):
                from temporal import travel_writer
                try:
                    travel = travel_writer(write, library)
                except (OSError, AttributeError) as exc:
                    print(f'Cannot load travel filter, keeping adjacent views only: {exc}', file=sys.stderr)
            args.travel_filter = travel is not None

            writing = None
            def output(image, count, pose=None):
                nonlocal writing
                pixels = np.rint(np.clip(image, 0., 1.)*255.).astype(np.uint8)
                if travel:
                    if writing is not None:
                        writing.result()
                    writing = writer.submit(travel, pixels, pose, count)
                else:
                    write(pixels, count)

            def process(frame, before, after, count):
                output(stabilize(frame, before, after), count, frame)

            pending = None
            def submit(frame, before, after, count):
                nonlocal pending
                if not travel:
                    process(frame, before, after, count)
                    return
                if pending is not None:
                    pending.result()
                pending = pool.submit(process, frame, before, after, count)

            def emit(rgb, index):
                nonlocal previous, current, copies
                if rgb is None:
                    copies += 1
                    return
                x = np.ascontiguousarray(denoise(rgb)*gain)
                processor.applyRGB(x)
                if not np.isfinite(x).all():
                    raise ValueError('Non-finite display frame')
                if cameras is None:
                    if current is not None:
                        output(current, copies)
                    current, copies = x, 1
                    return
                depth = None
                path = tmp / f'{index:04}.depth'
                if path.exists():
                    depth = np.fromfile(path, '<f4').reshape(args.height, args.width)
                    path.unlink()
                pose = cameras[index]
                following = (np.clip(x, 0., 1., out=x), pose[:3], projection(pose, args.width, args.height), depth)
                if current is not None:
                    submit(current, previous, following, copies)
                previous, current, copies = current, following, 1

            if rotation:
                import cv2
                from temporal import sample_view
                view_matrix = projection(rotation[0].astype(float), *size)
                filtered = last_image = None

                def emit_rotation(raw, index):
                    nonlocal filtered, last_image
                    if raw is None:
                        output(last_image, 1)
                        return
                    if filtered is None:
                        # Prefilter once in the 2x sensor plane, before AgX.
                        # A mild power curve keeps thin lights from blooming
                        # as in linear RGB or dimming as in display RGB.
                        x = cv2.pow(np.maximum(denoise(raw), 0.), .7)
                        cv2.GaussianBlur(x, (5, 5), .7, dst=x)
                        cv2.pow(x, 1/.7, dst=x)
                        x *= gain
                        processor.applyRGB(x)
                        if not np.isfinite(x).all():
                            raise ValueError('Non-finite display frame')
                        filtered = np.clip(x, 0., 1., out=x)
                    transform = view_matrix @ np.linalg.inv(projection(cameras[index], args.width, args.height))
                    image = cv2.warpPerspective(filtered, transform, (args.width, args.height),
                                                flags=cv2.INTER_CUBIC | cv2.WARP_INVERSE_MAP)
                    last_image = image
                    output(image, 1)
                    return sample_view(raw, transform, args.width, args.height)

                yield emit_rotation
            else:
                from concurrent.futures import ThreadPoolExecutor
                # One outstanding job per stage bounds memory and preserves order.
                with ThreadPoolExecutor(1) as writer, ThreadPoolExecutor(1) as pool:
                    yield emit
                    if current is not None:
                        if cameras is None:
                            output(current, copies)
                        else:
                            submit(current, previous, None, copies)
                    if pending is not None:
                        pending.result()
                        writing.result()
                        writer.submit(travel).result()
        if enc.returncode:
            raise RuntimeError(f'FFmpeg failed ({enc.returncode})')
    target.replace(args.output / target.name)
