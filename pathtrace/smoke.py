"""GPU integration checks. Run after building the worker, no Blender needed."""
import os,sys,tempfile,struct,json,subprocess as sp
import numpy as np
from pathlib import Path as P
here=P(__file__).resolve().parent
bin_dir=P(sys.argv[1]).resolve() if len(sys.argv)>1 else here
worker=['worker-metal','path.metal'] if sys.platform=='darwin' else ['worker.exe','device.ptx']
import contextlib
with tempfile.TemporaryDirectory() as name, contextlib.chdir(name):

 sp.run([sys.executable,here/'furnace.py'],check=True)
 def frame(extra=(),guide=False,search=False,emitter=False,seed=42,count=1,spp=256,holds=(),depth=False):
  env=dict(os.environ)
  for key in ('FORMFRAME_PT_GUIDE_CELL','FORMFRAME_PT_FIRST','FORMFRAME_PT_STEP','FORMFRAME_PT_NEAR','FORMFRAME_PT_HAZE'):env.pop(key,None)
  env.pop('FORMFRAME_PT_SKY_SEARCH',None)
  env.pop('FORMFRAME_PT_HOLD',None)
  env.pop('FORMFRAME_PT_DEPTH',None)
  if depth:env['FORMFRAME_PT_DEPTH']='1'
  if holds:env['FORMFRAME_PT_HOLD']='1'
  if search:env['FORMFRAME_PT_SKY_SEARCH']='1'
  if guide:env['FORMFRAME_PT_GUIDE_CELL']='1.0'
  proc=sp.run([*(bin_dir/f for f in worker),'scene.fft','sky.bin','cameras.bin','output','96','64',str(spp),'12',str(seed),*map(str,extra)],stdout=sp.PIPE,text=True,env=env,check=True)
  assert ('sky_lookup=binary' if search else 'sky_lookup=inverse24') in proc.stdout
  assert ('emitters=active' if emitter else 'emitters=none') in proc.stdout
  events=[line for line in proc.stdout.splitlines() if line.startswith(('ready=','hold='))]
  assert events==[f'hold={i}' if i in holds else f'ready={i}' for i in range(count)],events
  rgb=np.fromfile('output/0000.raw','<f4').reshape(64,96,3)
  assert np.isfinite(rgb).all() and (rgb>=0).all()
  return rgb
 # Render three frames through two slots, including a partial final batch.
 cams=P('cameras.bin')
 single=cams.read_bytes()
 cams.write_bytes(struct.pack('<I',3)+single[4:]*3)
 frame(count=3,spp=49)
 sequence=[P(f'output/{i:04}.raw').read_bytes() for i in range(3)]
 cams.write_bytes(single)
 for i,raw in enumerate(sequence):
  assert raw==frame(seed=42+i,spp=49).tobytes(),f'frame {i} changed during streaming'
 # A hold must not shift later seeds, reuse a returning pose or leave a pending writer.
 a0=single[4:]
 b0=a0[:-4]+struct.pack('<f',.01)
 cams.write_bytes(struct.pack('<I',6)+a0*2+b0*2+a0*2)
 frame(count=6,spp=49)
 reference=[P(f'output/{i:04}.raw').read_bytes() for i in range(6)]
 for path in P('output').glob('*.raw'):path.unlink()
 frame(count=6,spp=49,holds=(1,3,5))
 for i,raw in enumerate(reference):
  path=P(f'output/{i:04}.raw')
  assert not path.exists() if i%2 else path.read_bytes()==raw
 cams.write_bytes(single)
 # A center ray sees the whole furnace plane. Misses or stale writers leave holes.
 frame(count=1,spp=49,depth=True)
 z=np.fromfile('output/0000.depth','<f4').reshape(64,96)
 assert np.all((z>.8)&(z<1.2))
 # Compare both sRGB branches with the equivalent linear material.
 scene=P('scene.fft')
 original=scene.read_bytes()
 data=bytearray(original)
 struct.pack_into('<I',data,16,1)
 struct.pack_into('<i',data,len(data)-24,0)
 scene.write_bytes(data+struct.pack('<II4B',1,1,5,128,255,255))
 mapped=frame(spp=49)
 data=bytearray(original)
 struct.pack_into('<3f',data,len(data)-48,5/255/12.92,((128/255+.055)/1.055)**2.4,1.)
 scene.write_bytes(data)
 reference=frame(spp=49)
 if sys.platform!='darwin':
  # Each copy covers half the view. Both must use the very same material and normals.
  data[:4]=b'FFT2'
  count=struct.unpack_from('<I',data,8)[0]
  identity=struct.pack('<16f',1,0,0,0,0,1,0,0,0,0,1,0,0,0,0,1)
  scene.write_bytes(data+struct.pack('<4I',1,0,count,1)+identity)
  same=frame(spp=49,depth=True)
  assert np.array_equal(z,np.fromfile('output/0000.depth','<f4').reshape(z.shape))
  assert np.all(same[:,:,2]>same[:,:,0])
  placements=b''.join(struct.pack('<16f',1,0,0,0,0,1,0,0,0,0,1,0,x,0,0,1) for x in (-100,100))
  scene.write_bytes(data+struct.pack('<4I',1,0,count,2)+placements)
  placed=frame(spp=49,depth=True)
  moved_z=np.fromfile('output/0000.depth','<f4').reshape(z.shape)
  assert np.all((moved_z>.8)&(moved_z<1.2))
  print('translated plane max depth delta',float(np.abs(z-moved_z).max()),file=sys.stderr)
  assert np.all(placed[:,:,2]>placed[:,:,0]),'both translated copies must cover the frame'
 assert np.abs(mapped-reference).mean()<.002,'sRGB texture decode mismatch'
 scene.write_bytes(original)
 a=frame()
 sky=P('sky.bin')
 original_sky=sky.read_bytes()
 sky.write_bytes(struct.pack('<II4f',1,1,.5,.5,.5,1.))
 flat=frame(search=True)
 assert .4<flat.mean()<.6, 'constant sky must still contribute on continuation rays'
 sky.write_bytes(original_sky)
 b=frame(guide=True)
 assert np.array_equal(a,frame()),'non-reproducible replay'
 # Gross sanity checks only. Report physical residuals independently.
 assert .4<a.mean()<.6 and np.array_equal(a,b)
 g=frame([0,1.5,0,1,1,1,-1,-1,-1,1,1,1])
 m=frame([-1,1.5,2,0,0,0,-5,-5,.2,5,5,.8])
 assert 0<g.mean()<.5 and 0<m.mean()<a.mean()
 data=bytearray(P('scene.fft').read_bytes())
 data[-12:]=struct.pack('<3f',1.,2.,3.)
 P('scene.fft').write_bytes(data)
 em=frame(emitter=True)
 assert np.array_equal(em,frame(search=True,emitter=True))
 assert np.all(np.abs(em.mean((0,1))-a.mean((0,1))-[1,2,3])<.01)
 # Zero-width bins, ties on the 24-bit grid and a bright single texel.
 sky=P('sky.bin')
 payload=bytearray(sky.read_bytes())
 w,h=struct.unpack_from('<II',payload)
 count=w*h
 cdf=np.frombuffer(payload,dtype='<f4',offset=8+12*count)
 cdf[:]=0
 cdf[count//4:]=0.5
 cdf[count//2:]=1
 tex=np.frombuffer(payload,dtype='<f4',count=count*3,offset=8).reshape(count,3)
 tex[:]=0
 tex[count//4]=100
 sky.write_bytes(payload)
 assert np.array_equal(frame(emitter=True),frame(search=True,emitter=True))
 print(json.dumps(dict(furnace_mean=float(a.mean()),furnace_error=float(a.mean()-.5),glass_boundary_mean=float(g.mean()),absorption_mean=float(m.mean()),emitting_mean=em.mean((0,1)).tolist(),replay_identical=True)))
