"""Exercise the render/encoder startup order without a GPU or video codecs."""
import contextlib
import json
from pathlib import Path
import subprocess
import sys
import tempfile
from unittest.mock import patch
import render


def check(folder, fail_sink):
    job = folder / 'shot.json'
    job.write_text(json.dumps({'camera': {'pos': [0, 0, 3], 'target': [0, 0, 0], 'fov_deg': 45}}))
    argv = ['render.py', str(job), 'env.hdr', str(folder / 'out'), '--video']
    launch = subprocess.Popen
    workers = []

    def worker(cmd, **kwargs):
        code = 'import time; time.sleep(15)' if fail_sink else 'raise SystemExit(9)'
        workers.append(launch([sys.executable, '-c', code], **kwargs))
        return workers[-1]

    @contextlib.contextmanager
    def sink(*args):
        assert len(workers) == 1
        if fail_sink:
            raise RuntimeError('encoder failed')
        yield None
        raise AssertionError('failed worker must not finalize the film')

    def setup(env, sky, scene, cameras, *args, **kwargs):
        cameras.write_bytes(bytes(36))

    with patch.object(sys, 'argv', argv), patch('render.setup', setup), \
         patch('movie.movie', sink), patch('subprocess.run'), patch('subprocess.Popen', worker):
        try:
            render.run()
        except RuntimeError as error:
            assert fail_sink and str(error) == 'encoder failed'
        except subprocess.CalledProcessError as error:
            assert not fail_sink and error.returncode == 9
        else:
            raise AssertionError('failure was lost')
        assert workers[0].returncode not in (None, 0)


if __name__ == '__main__':
    for fail in (True, False):
        with tempfile.TemporaryDirectory() as tmp:
            check(Path(tmp), fail)
