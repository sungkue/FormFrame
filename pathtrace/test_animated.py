"""Run with python pathtrace/test_animated.py [directory containing ff-path]."""
import contextlib, io, json, os, struct, subprocess, sys, tempfile
from pathlib import Path
from unittest.mock import patch
import numpy as np
import render


def _make_animated_gltf(root: Path) -> Path:
    bin_data = b''.join([
        struct.pack('<9f', 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0),
        struct.pack('<2f', 0.0, 1.0),
        struct.pack('<6f', 0.0, 0.0, 0.0, 2.0, 0.0, 0.0),
    ])
    (root / 'anim.bin').write_bytes(bin_data)
    doc = {
        'asset': {'version': '2.0'},
        'scene': 0,
        'scenes': [{'nodes': [0]}],
        'nodes': [{'mesh': 0, 'translation': [0, 0, 0]}],
        'buffers': [{'uri': 'anim.bin', 'byteLength': len(bin_data)}],
        'bufferViews': [
            {'buffer': 0, 'byteOffset': 0, 'byteLength': 36},
            {'buffer': 0, 'byteOffset': 36, 'byteLength': 8},
            {'buffer': 0, 'byteOffset': 44, 'byteLength': 24},
        ],
        'accessors': [
            {'bufferView': 0, 'componentType': 5126, 'count': 3, 'type': 'VEC3', 'min': [0, 0, 0], 'max': [1, 0, 1]},
            {'bufferView': 1, 'componentType': 5126, 'count': 2, 'type': 'SCALAR', 'min': [0], 'max': [1]},
            {'bufferView': 2, 'componentType': 5126, 'count': 2, 'type': 'VEC3'},
        ],
        'meshes': [{'primitives': [{'attributes': {'POSITION': 0}}]}],
        'animations': [{
            'name': 'Block',
            'samplers': [{'input': 1, 'interpolation': 'LINEAR', 'output': 2}],
            'channels': [{'sampler': 0, 'target': {'node': 0, 'path': 'translation'}}],
        }],
    }
    path = root / 'panel.gltf'
    path.write_text(json.dumps(doc), encoding='utf8')
    return path


def _write_hdr(path: Path) -> Path:
    header = b'#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 2 +X 2\n'
    pixels = bytes([128, 128, 128, 129]) * 4
    path.write_bytes(header + pixels)
    return path


def check(bin_dir: Path):
    exe = bin_dir / ('ff-path.exe' if os.name == 'nt' else 'ff-path')
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder)
        _make_animated_gltf(root)
        _write_hdr(root / 'env.hdr')
        job_path = root / 'move.json'
        job_path.write_text(
            json.dumps({
                'model': 'panel.gltf',
                'clip': 'Block',
                'camera': {'pos': [0.5, 1.5, 4.0], 'target': [0.5, 0.0, 0.0], 'fov_deg': 45},
            }),
            encoding='utf8',
        )

        # 1. ff-path --inspect & --time
        inspected = json.loads(subprocess.check_output([exe, '--inspect', job_path], text=True))
        assert inspected['supported'] is True, inspected
        assert inspected['animated'] is True, inspected
        assert inspected['animated_actors'][0]['clip'] == 'Block', inspected

        fft0 = root / 't0.fft'
        fft05 = root / 't05.fft'
        subprocess.run([exe, job_path, fft0, '--time', '0'], check=True)
        subprocess.run([exe, job_path, fft05, '--time', '0.5'], check=True)
        x0 = struct.unpack_from('<f', fft0.read_bytes(), 20)[0]
        x05 = struct.unpack_from('<f', fft05.read_bytes(), 20)[0]
        assert np.isclose(x0, 0.0) and np.isclose(x05, 1.0), (x0, x05)

        # 2. render.run() with --photoreal --dry-run
        scratch = root / 'scratch'
        scratch.mkdir()
        buf = io.StringIO()
        with (
            patch.dict(os.environ, {'FORMFRAME_PT_SCRATCH': str(scratch)}),
            patch.object(sys, 'argv', ['render.py', '--photoreal', str(job_path), '--dry-run', '--bin', str(bin_dir)]),
            contextlib.redirect_stdout(buf),
        ):
            assert render.run() == 0
        dry = json.loads(buf.getvalue())
        assert dry['settings']['animated'] is True, dry
        assert dry['settings']['independent_frames'] is True, dry
        assert dry['settings']['scene_cache'] == 'bypass', dry

        # 3a. Multi-frame animated render loop with static camera (--first 0 --count 3 --step 2 --fps 24)
        out_dir = root / 'out_anim'
        seen_x = []
        seen_first = []
        seen_step = []
        seen_hold = []
        seen_cam_x = []
        worker_calls = []

        real_popen = subprocess.Popen

        class FakeWorker:
            def __init__(self, cmd, stdout=None, text=None, env=None):
                worker_calls.append(cmd)
                scene = Path(cmd[2])
                cams = Path(cmd[4])
                tmp_dir = Path(cmd[5])
                w, h = int(cmd[6]), int(cmd[7])
                cam_bytes = cams.read_bytes()
                n_cams = struct.unpack_from('<I', cam_bytes, 0)[0]
                for i in range(n_cams):
                    seen_cam_x.append(struct.unpack_from('<f', cam_bytes, 4 + i * 32)[0])
                seen_x.append(struct.unpack_from('<f', scene.read_bytes(), 20)[0])
                delta_prefix = env.get('FORMFRAME_PT_VERT_DELTAS')
                for i in range(1, n_cams):
                    assert delta_prefix, 'expected FORMFRAME_PT_VERT_DELTAS'
                    dbytes = Path(f'{delta_prefix}.{i:04}.verts').read_bytes()
                    magic, span_count, v_start, v_count = struct.unpack_from('<4I', dbytes, 0)
                    assert magic == 0x31565450 and span_count == 1 and v_start == 0 and v_count == 3
                    seen_x.append(struct.unpack_from('<f', dbytes, 16)[0])
                seen_first.append(env['FORMFRAME_PT_FIRST'])
                seen_step.append(env['FORMFRAME_PT_STEP'])
                seen_hold.append('FORMFRAME_PT_HOLD' in env)
                for i in range(n_cams):
                    np.zeros((h, w, 3), '<f4').tofile(tmp_dir / f'{i:04}.raw')
                self.stdout = iter([f'ready={i}\n' for i in range(n_cams)])
                self.returncode = 0

            def __enter__(self):
                return self

            def __exit__(self, *exc):
                return False

            def kill(self):
                pass

        def dispatch_popen(cmd, *args, **kwargs):
            if Path(cmd[0]).stem in ('worker', 'worker-metal'):
                return FakeWorker(cmd, stdout=kwargs.get('stdout'), text=kwargs.get('text'), env=kwargs.get('env'))
            return real_popen(cmd, *args, **kwargs)

        buf = io.StringIO()
        with (
            patch('render.subprocess.Popen', side_effect=dispatch_popen),
            patch.object(
                sys,
                'argv',
                [
                    'render.py',
                    str(job_path),
                    str(root / 'env.hdr'),
                    str(out_dir),
                    '--bin',
                    str(bin_dir),
                    '--width',
                    '16',
                    '--height',
                    '8',
                    '--first',
                    '0',
                    '--count',
                    '3',
                    '--step',
                    '2',
                    '--fps',
                    '24',
                ],
            ),
            contextlib.redirect_stdout(buf),
        ):
            assert render.run() == 0

        expected_x = [0.0, (2.0 / 24.0) * 2.0, (4.0 / 24.0) * 2.0]
        assert len(worker_calls) == 1, worker_calls
        assert np.allclose(seen_x, expected_x, atol=1e-5), (seen_x, expected_x)
        assert np.allclose(seen_cam_x, [0.5, 0.5, 0.5], atol=1e-5), seen_cam_x
        assert seen_first == ['0'] and seen_step == ['2'], (seen_first, seen_step)
        assert seen_hold == [False], seen_hold
        for f in (0, 2, 4):
            assert (out_dir / f'{f:04}.exr').is_file()
        timelog = json.loads((out_dir / 'timelog.json').read_text(encoding='utf8'))
        assert timelog['settings']['animated'] is True, timelog
        assert timelog['worker_launches'] == 1, timelog
        assert timelog['static_reused_bytes'] > 0, timelog
        assert timelog['delta_bytes_total'] > 0, timelog

        # 3b. Camera keys + animated GLB clip advance together on frame / fps timeline
        seen_x.clear()
        seen_first.clear()
        seen_step.clear()
        seen_hold.clear()
        seen_cam_x.clear()
        worker_calls.clear()
        cam_job = root / 'move_cam.json'
        cam_job.write_text(
            json.dumps({
                'model': 'panel.gltf',
                'clip': 'Block',
                'camera_keys': [
                    {'frame': 0, 'pos': [0.0, 1.5, 4.0], 'target': [0.0, 0.0, 0.0], 'fov_deg': 45},
                    {'frame': 1, 'pos': [3.0, 1.5, 4.0], 'target': [3.0, 0.0, 0.0], 'fov_deg': 45},
                ],
            }),
            encoding='utf8',
        )
        out_cam_dir = root / 'out_anim_cam'
        buf = io.StringIO()
        with (
            patch('render.subprocess.Popen', side_effect=dispatch_popen),
            patch.object(
                sys,
                'argv',
                [
                    'render.py',
                    str(cam_job),
                    str(root / 'env.hdr'),
                    str(out_cam_dir),
                    '--bin',
                    str(bin_dir),
                    '--width',
                    '16',
                    '--height',
                    '8',
                    '--first',
                    '0',
                    '--count',
                    '2',
                    '--step',
                    '1',
                    '--fps',
                    '2',
                ],
            ),
            contextlib.redirect_stdout(buf),
        ):
            assert render.run() == 0
        assert len(worker_calls) == 1, worker_calls
        assert np.allclose(seen_x, [0.0, 1.0], atol=1e-5), seen_x
        assert np.allclose(seen_cam_x, [0.0, 3.0], atol=1e-5), seen_cam_x
        assert seen_first == ['0'] and seen_step == ['1'], (seen_first, seen_step)


if __name__ == '__main__':
    check(Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else Path(__file__).resolve().parent)
