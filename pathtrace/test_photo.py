"""Run with python pathtrace/test_photo.py [directory containing ff-path]."""
import json, os, struct, subprocess, sys, tempfile
from pathlib import Path
import numpy as np
from prepare import auto_camera, scene_bounds

def check(bin_dir):
    exe = bin_dir / ('ff-path.exe' if os.name == 'nt' else 'ff-path')
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder)
        (root/'p.bin').write_bytes(struct.pack('<9f',0,0,0, 1,0,0, 0,1,0))
        materials = [dict(name='oak'), dict(name='streetlight.001'),
                     dict(name='steel',pbrMetallicRoughness=dict(roughnessFactor=.7)),
                     dict(name='bulb',emissiveFactor=[0,0,0]),
                     dict(name='Cafe.WarmLight_02'),dict(name='Warehouse_형광등'),
                     dict(name='Desk_LED_Housing'),dict(name='off-street-lamp'),
                     dict(name='MachineSignalRed'),dict(name='CarPaintedSteel.001'),
                     dict(name='Wall-コンクリート',pbrMetallicRoughness=dict(baseColorFactor=[.3,.2,.1,1])),
                     dict(name='Brass.Handle'),dict(name='Exit_Backlight'),
                     dict(name='소파_직물'),dict(name='KitchenCeramic'),
                     dict(name='Window_LED',emissiveFactor=[.4,.3,.2])]
        model = dict(asset=dict(version='2.0'),scene=0,scenes=[dict(nodes=[0])],nodes=[dict(mesh=0)],
                     buffers=[dict(uri='p.bin',byteLength=36)],bufferViews=[dict(buffer=0,byteLength=36)],
                     accessors=[dict(bufferView=0,componentType=5126,count=3,type='VEC3',min=[0,0,0],max=[1,1,0])],
                     materials=materials,meshes=[dict(primitives=[dict(attributes=dict(POSITION=0),material=i) for i in range(len(materials))])])
        (root/'model.gltf').write_text(json.dumps(model))
        for night in ('0','1'):
            job = dict(model=str(root/'model.gltf'),path_materials=[dict(name='steel',metallic=.5),
                                                                    dict(name='Exit_Backlight',emission=[0,0,0])])
            (root/'job.json').write_text(json.dumps(job))
            scene = root/(night+'.fft')
            subprocess.run([exe,root/'job.json',scene],check=True,
                           env=dict(os.environ,FORMFRAME_PT_PHOTO='1',FORMFRAME_PT_NIGHT=night))
            data = scene.read_bytes()
            _,nv,nf,nm,_ = struct.unpack_from('<5I',data)
            m = np.frombuffer(data,'<f4',nm*12,20+44*nv+16*nf).reshape(-1,12)
            assert np.allclose(m[0,3:5],[0,.46]) and np.allclose(m[2,3:5],[.5,.7])
            assert m[1,9] == int(night)*42 and not m[3,9:].any()
            assert np.allclose(m[0,:3],[.42,.27,.16])
            assert np.allclose(m[4:6,9:],int(night)*np.array([[14,7.9,3.9],[14,18,21]]))
            assert not m[6:8,9:].any() and not m[12,9:].any()
            assert m[8,9] == int(night)*42
            assert np.allclose(m[9,3:5],[.35,.46])
            assert np.allclose(m[10,:5],[.3,.2,.1,0,.84])
            assert np.allclose(m[11,3:5],[1,.35]) and m[11,0]>m[11,2]
            assert np.allclose(m[13:15,4],[.9,.18])
            assert np.allclose(m[15,9:],[.4,.3,.2])
            assert auto_camera(scene,scene_bounds(scene),960,540,night=='1')
            assert auto_camera(scene,(-np.ones(3)*40,np.ones(3)*40),960,540,night=='1')

        model['meshes'][0]['primitives'] = model['meshes'][0]['primitives'][:1]
        (root/'blade.gltf').write_text(json.dumps(model))
        blade = dict(model='blade.gltf', transforms=[dict(pos=[1,2,3], scale=[1,2,1])],
                     scatter=dict(seed=42,count=8,radius=10))
        shot = dict(model='blade.gltf',renderer='gpu',frame=0,instances=[blade],
                    terrain=dict(preset='alpine',layout='rules',seed=22),
                    atmosphere=dict(clouds=dict(seed=7,layout='rules',coverage=.58)),
                    camera=dict(pos=[0,4,8],target=[0,1,0],fov_deg=60))
        if sys.platform != 'darwin':
            (root/'shot.json').write_text(json.dumps(shot))
            run = subprocess.run([sys.executable,Path(__file__).with_name('render.py'),root/'shot.json',
                                  '--bin',bin_dir,'--photoreal','--dry-run'],
                                 check=True,capture_output=True,text=True)
            assert json.loads(run.stdout)['settings']['lighting']=='Core atmosphere'
        for field in ('atmosphere','renderer','frame'):
            del shot[field]
        (root/'geometry.json').write_text(json.dumps(shot))
        subprocess.run([exe,root/'geometry.json',root/'grass.fft'],check=True,
                       env=dict(os.environ,FORMFRAME_PT_PHOTO='1'))
        data = (root/'grass.fft').read_bytes()
        assert data[:4]==b'FFT2'
        groups,start,count,copies=struct.unpack_from('<4I',data,len(data)-16-9*64)
        assert (groups,count,copies)==(1,1,9) and start>1
        mat=np.frombuffer(data,'<f4',16,len(data)-9*64).reshape(4,4).T
        assert np.allclose(mat,[[1,0,0,1],[0,2,0,2],[0,0,1,3],[0,0,0,1]])

if __name__=='__main__':
    check(Path(sys.argv[1]).resolve() if len(sys.argv)>1 else Path(__file__).resolve().parent)
