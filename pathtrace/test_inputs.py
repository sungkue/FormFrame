"""Run with python pathtrace/test_inputs.py [directory containing ff-path]. Needs no GPU."""
import contextlib, io, json, os, subprocess, sys, tempfile
from pathlib import Path
from unittest.mock import patch
import render
from prepare import outdoor_air
import numpy as np
from test_animated import _make_animated_gltf

def check(bin_dir):
    exe = bin_dir / ('ff-path.exe' if os.name == 'nt' else 'ff-path')
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder)
        _make_animated_gltf(root)
        scratch = root/'scratch'
        scratch.mkdir()
        env = dict(os.environ, FORMFRAME_PT_SCRATCH=str(scratch))
        camera = dict(pos=[.5,1.5,4], target=[.5,0,0], fov_deg=45)

        def dry(job, *flags):
            (root/'job.json').write_text(json.dumps(job))
            out = io.StringIO()
            argv = ['render.py','--photoreal',str(root/'job.json'),'--dry-run','--bin',str(bin_dir),*flags]
            with patch.dict(os.environ, env), patch.object(sys,'argv',argv), contextlib.redirect_stdout(out):
                assert render.run() == 0
            return json.loads(out.getvalue())['settings']

        def inspect(job):
            (root/'job.json').write_text(json.dumps(job))
            return json.loads(subprocess.check_output([exe,'--inspect',root/'job.json'], text=True))

        # A job that passes the dry run is also supported under --inspect.
        job = dict(op='shot', model='panel.gltf', camera=camera, width=320, height=180, fps=24, frame=0,
                   lighting='auto', ev=1, renderer='gpu', atmosphere={}, output='i.png')
        dry(job)
        seen = inspect(job)
        assert seen['supported'] and 'width' in seen['photoreal_fields'], seen
        seen = inspect(dict(job, bloom=True, renderer='cpu'))
        assert not seen['supported'] and seen['unsupported_fields'] == ['bloom','renderer'], seen

        # Options the exporter cannot honor are named.
        plant = dict(model='panel.gltf', transforms=[dict(pos=[0,0,0])])
        base = dict(model='panel.gltf', camera=camera)
        assert not inspect(dict(base, instances=[dict(plant, wind_sway=0, cast_shadows=True)]))['warnings']
        warned, = inspect(dict(base, instances=[dict(plant, wind_sway=2, cast_shadows=False)]))['warnings']
        assert 'instances[0]: wind_sway, cast_shadows' in warned, warned

        # Air: command line, then haze_density, then the size of the set.
        assert dry(base)['medium'] is None
        medium = ['.02','.9','.9','.9','-9','-9','-9','9','9','9']
        assert dry(base,'--medium',*medium)['medium'] == list(map(float,medium))
        assert dry(dict(base, atmosphere=dict(haze_density=.02)))['medium'][0] == .02
        bounds, keys = (np.array([-50.,0,-50]), np.array([50.,9,50])), [camera]
        assert outdoor_air(bounds,keys)[0] < .01 and outdoor_air(bounds,keys,0) is None

        # A rejected input keeps its message and status 2, with a clip or without.
        (root/'env.hdr').touch()
        for i, clip in enumerate([{}, dict(clip='Block')]):
            (root/'bad.json').write_text(json.dumps(dict(base, fps=24, **clip)))
            run = subprocess.run([sys.executable, Path(render.__file__), root/'bad.json', root/'env.hdr', root/f'out{i}',
                                  '--bin', bin_dir], capture_output=True, text=True, env=env)
            assert run.returncode == 2 and run.stderr.strip() == 'path: unsupported fields fps', run

        bad = subprocess.run([exe,root/'job.json',root/'x.fft'], capture_output=True, text=True,
                             env=dict(env, FORMFRAME_MEM_MB='lots'))
        assert bad.returncode == 1 and 'FORMFRAME_MEM_MB' in bad.stderr, bad

if __name__=='__main__':
    check(Path(sys.argv[1]).resolve() if len(sys.argv)>1 else Path(__file__).resolve().parent)
