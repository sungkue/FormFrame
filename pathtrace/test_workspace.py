"""Run python pathtrace/test_workspace.py."""
from concurrent.futures import ThreadPoolExecutor
import json, os, struct, tempfile
from pathlib import Path
from unittest.mock import patch
from workspace import _digest, export_scene, scratch_dir


def check(root):
    exporter = root/'ff-path'
    exporter.write_bytes(b'v1')
    glb = root/'model.glb'
    def model(data):
        chunk = json.dumps(data).encode()
        chunk += b' ' * (-len(chunk)%4)
        glb.write_bytes(struct.pack('<4sIII4s', b'glTF',2,20+len(chunk),len(chunk),b'JSON')+chunk)
    model({'buffers':[{'byteLength':0}]})
    def render(night='0',budget='1',near='0',height='720',**kwargs):
        env = dict(FORMFRAME_PT_NIGHT=night, FORMFRAME_PT_CACHE_MB=budget, FORMFRAME_PT_NEAR=near)
        env.update(FORMFRAME_PT_PHOTO='1', FORMFRAME_PT_HEIGHT=height)
        job = dict(model=str(glb),**kwargs)
        with tempfile.TemporaryDirectory(dir=root) as folder:
            scene = Path(folder)/'scene'
            source = Path(folder)/'shot.json'
            source.write_text(json.dumps(job))
            status = export_scene(exporter,source,scene,job,env)
            assert scene.read_bytes() == bytes(400000)
            return status
    def generate(cmd,**kw):
        cmd[-1].write_bytes(bytes(400000))

    with patch('workspace.subprocess.run',side_effect=generate) as runner:
        assert render() == 'miss'
        assert render(camera={'fov_deg':30},near='2') == 'hit' and runner.call_count == 1
        next((root/'scenes').glob('*.fft')).write_bytes(b'bad')
        assert render() == 'miss'
        def modify_during_hit(path):
            digest = _digest(path)
            if path.name == 'scene':
                model({'buffers':[{'byteLength':210}]})
            return digest
        with patch('workspace._digest',side_effect=modify_during_hit):
            assert render() == 'bypass' and runner.call_count == 3
        assert render(path_materials=[dict(name='wood',metallic=1)]) == 'miss'
        assert render(night='1') == 'miss'
        assert render(offset=[0,1,0]) == 'miss'
        tree = root/'pine.glb'
        tree.write_bytes(glb.read_bytes())
        groups = [dict(model=str(tree))]
        assert render(instances=groups) == 'miss'
        assert render(instances=groups) == 'hit'
        travel = dict(instances=groups,camera_keys=[dict(frame=0,pos=[0,0,60])])
        assert render(**travel) == 'hit'
        model({'materials':[{'name':'leaf_broadleaf_sun_0'}],'buffers':[{'byteLength':210}]})
        tree.write_bytes(glb.read_bytes())
        assert render(**travel) == 'miss'
        assert render(**travel) == 'hit'
        assert render(**travel,height='1080') == 'miss'
        travel['camera_keys'][0]['pos'][2] = 5
        assert render(**travel) == 'miss'
        tree.write_bytes(glb.read_bytes().replace(b'Length',b'length'))
        assert render(instances=groups) == 'miss'
        assert render(budget='0') == 'disabled'
        model({'buffers':[{'byteLength':1}]})
        assert render() == 'miss'
        exporter.write_bytes(b'v2')
        assert render() == 'miss'
        with ThreadPoolExecutor(4) as pool:
            assert all(s in ('hit','miss') for s in pool.map(lambda _:render(night='1'),range(8)))
        assert sum(p.stat().st_size for p in (root/'scenes').glob('*.fft')) <= 1024**2
        model({'images':[{'uri':'out.png'}]})
        assert render() == 'bypass' and render() == 'bypass'


if __name__=='__main__':
    with tempfile.TemporaryDirectory() as d, patch.dict(os.environ,FORMFRAME_PT_SCRATCH=d):
        assert scratch_dir() == Path(d).resolve()
        check(scratch_dir())
