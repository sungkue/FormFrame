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

        # #67: KHR_materials_emissive_strength, KHR_materials_specular, inspect & allow_extension_fallback
        ext_mats = [
            dict(name='em_strong', emissiveFactor=[1, 0.5, 0.25],
                 extensions=dict(KHR_materials_emissive_strength=dict(emissiveStrength=4.0))),
            dict(name='spec_zero',
                 extensions=dict(KHR_materials_specular=dict(specularFactor=0.0))),
            dict(name='spec_half',
                 extensions=dict(KHR_materials_specular=dict(specularFactor=0.5))),
            dict(name='spec_one',
                 extensions=dict(KHR_materials_specular=dict(specularFactor=1.0))),
        ]
        ext_model = dict(
            asset=dict(version='2.0'), scene=0, scenes=[dict(nodes=[0])], nodes=[dict(mesh=0)],
            extensionsUsed=['KHR_materials_emissive_strength', 'KHR_materials_specular'],
            buffers=[dict(uri='p.bin', byteLength=36)],
            bufferViews=[dict(buffer=0, byteLength=36)],
            accessors=[dict(bufferView=0, componentType=5126, count=3, type='VEC3', min=[0,0,0], max=[1,1,0])],
            materials=ext_mats,
            meshes=[dict(primitives=[dict(attributes=dict(POSITION=0), material=i) for i in range(len(ext_mats))])],
        )
        (root/'ext.gltf').write_text(json.dumps(ext_model))
        (root/'ext_job.json').write_text(json.dumps(dict(model='ext.gltf')))
        ext_ins = json.loads(subprocess.check_output([exe, '--inspect', root/'ext_job.json'], text=True))
        assert ext_ins['supported'] is True, ext_ins
        assert ext_ins['unsupported_extensions'] == [], ext_ins
        ext_fft = root/'ext.fft'
        subprocess.run([exe, root/'ext_job.json', ext_fft], check=True)
        edata = ext_fft.read_bytes()
        _, env_nv, env_nf, env_nm, _ = struct.unpack_from('<5I', edata)
        em = np.frombuffer(edata, '<f4', env_nm*12, 20+44*env_nv+16*env_nf).reshape(-1, 12)
        ei = np.frombuffer(edata, '<i4', env_nm*12, 20+44*env_nv+16*env_nf).reshape(-1, 12)
        assert np.allclose(em[0, 9:], [4.0, 2.0, 1.0]), em[0]
        assert ei[1, 6] < -1 and ((-(ei[1, 6] + 2) >> 10) & 127) == 0, ei[1, 6]
        assert ei[2, 6] < -1 and ((-(ei[2, 6] + 2) >> 10) & 127) == 32, ei[2, 6]
        assert ei[3, 6] == -1, ei[3, 6]

        # Unsupported optional extension: blocked by default, warns when allow_extension_fallback=true
        ext_model['extensionsUsed'] = ['KHR_materials_clearcoat']
        (root/'cc.gltf').write_text(json.dumps(ext_model))
        (root/'cc_job.json').write_text(json.dumps(dict(model='cc.gltf')))
        cc_ins = json.loads(subprocess.check_output([exe, '--inspect', root/'cc_job.json'], text=True))
        assert cc_ins['supported'] is False and 'KHR_materials_clearcoat' in cc_ins['unsupported_extensions'], cc_ins
        (root/'cc_fb.json').write_text(json.dumps(dict(model='cc.gltf', allow_extension_fallback=True)))
        cc_fb_ins = json.loads(subprocess.check_output([exe, '--inspect', root/'cc_fb.json'], text=True))
        assert cc_fb_ins['supported'] is True and cc_fb_ins['warnings'], cc_fb_ins

        # #69: emissiveTexture (half white, half black PNG embedded via data URI / buffer)
        import zlib
        def make_png(w, h, rgba):
            def chunk(t, d):
                return struct.pack('>I', len(d)) + t + d + struct.pack('>I', zlib.crc32(t + d) & 0xffffffff)
            raw = b''.join(b'\x00' + rgba[y*w*4:(y+1)*w*4] for y in range(h))
            return b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', struct.pack('>IIBBBBB', w, h, 8, 6, 0, 0, 0)) + chunk(b'IDAT', zlib.compress(raw)) + chunk(b'IEND', b'')
        png_bytes = make_png(2, 1, bytes([255,255,255,255, 0,0,0,255]))
        quad_pos = struct.pack('<12f', -1,0,0, 1,0,0, 1,1,0, -1,1,0)
        quad_uv = struct.pack('<8f', 0,0, 1,0, 1,1, 0,1)
        quad_idx = struct.pack('<6H', 0,1,2, 0,2,3)
        em_bin = quad_pos + quad_uv + quad_idx + png_bytes
        (root/'em.bin').write_bytes(em_bin)
        em_gltf = dict(
            asset=dict(version='2.0'), scene=0, scenes=[dict(nodes=[0])], nodes=[dict(mesh=0)],
            buffers=[dict(uri='em.bin', byteLength=len(em_bin))],
            bufferViews=[
                dict(buffer=0, byteOffset=0, byteLength=len(quad_pos)),
                dict(buffer=0, byteOffset=len(quad_pos), byteLength=len(quad_uv)),
                dict(buffer=0, byteOffset=len(quad_pos)+len(quad_uv), byteLength=len(quad_idx)),
                dict(buffer=0, byteOffset=len(quad_pos)+len(quad_uv)+len(quad_idx), byteLength=len(png_bytes)),
            ],
            accessors=[
                dict(bufferView=0, componentType=5126, count=4, type='VEC3', min=[-1,0,0], max=[1,1,0]),
                dict(bufferView=1, componentType=5126, count=4, type='VEC2'),
                dict(bufferView=2, componentType=5123, count=6, type='SCALAR'),
            ],
            images=[dict(bufferView=3, mimeType='image/png')],
            samplers=[dict(wrapS=10497, wrapT=10497)],
            textures=[dict(source=0, sampler=0)],
            materials=[dict(name='half_em', emissiveFactor=[2.0, 2.0, 2.0], emissiveTexture=dict(index=0))],
            meshes=[dict(primitives=[dict(attributes=dict(POSITION=0, TEXCOORD_0=1), indices=2, material=0)])],
        )
        (root/'em.gltf').write_text(json.dumps(em_gltf))
        (root/'em_job.json').write_text(json.dumps(dict(model='em.gltf')))
        em_fft = root/'em.fft'
        subprocess.run([exe, root/'em_job.json', em_fft], check=True)
        em_data = em_fft.read_bytes()
        _, e_nv, e_nf, e_nm, e_nx = struct.unpack_from('<5I', em_data)
        assert e_nx == 1, e_nx
        e_mat = np.frombuffer(em_data, '<i4', e_nm*12, 20+44*e_nv+16*e_nf).reshape(-1, 12)
        assert e_mat[0, 7] < -1, e_mat[0]
        packed_mr = -(int(e_mat[0, 7]) + 2)
        assert (packed_mr & 0x7fff) - 1 == -1 and (packed_mr >> 15) == 0, e_mat[0, 7]

        # #72: DOF --dof appends (focus_m, lens_radius_m) pairs, aperture=0 leaves exact pinhole layout
        cam_bin = root/'cams.bin'
        base_cams = struct.pack('<I', 2) + struct.pack('<8f', 0,0,5, 0,0,0, 45,0) * 2
        cam_bin.write_bytes(base_cams)
        dof_job = root/'dof.json'
        dof_job.write_text(json.dumps(dict(model='em.gltf', dof=dict(aperture=0.0, focus_distance=3.0))))
        subprocess.run([exe, '--dof', dof_job, cam_bin, '0', '2', '1'], check=True)
        assert len(cam_bin.read_bytes()) == 4 + 2 * 32
        dof_job.write_text(json.dumps(dict(model='em.gltf', dof=dict(aperture=2.0, focus_keys=[dict(frame=0, m=2.0, ease='linear'), dict(frame=2, m=6.0)]))))
        subprocess.run([exe, '--dof', dof_job, cam_bin, '0', '2', '2'], check=True)
        raw_dof = cam_bin.read_bytes()
        assert len(raw_dof) == 4 + 2 * 40
        f0, r0, f1, r1 = struct.unpack_from('<4f', raw_dof, 4 + 2 * 32)
        assert np.isclose(f0, 2.0) and np.isclose(f1, 6.0) and r0 > 0 and np.isclose(r1 / r0, 3.0), (f0, r0, f1, r1)

if __name__=='__main__':
    check(Path(sys.argv[1]).resolve() if len(sys.argv)>1 else Path(__file__).resolve().parent)
