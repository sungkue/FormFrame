import subprocess as sp,sys,os,json
from pathlib import Path as P
import numpy as np
from PIL import Image
ff=os.environ.get('FORMFRAME_EXE','formframe')
def read(p):return json.loads(P(p).read_text(encoding='utf8'))
sp.run(['node','prepare.cjs'],check=True)
a=np.fromfile('linear.bin','<f4').reshape(read('size.json'))[:,:,:3]
assert np.isfinite(a).all() and a.max()>1
print('HDR peak',a.max(),flush=True)
Image.fromarray(np.clip(np.log2(1+a)*255/8+.5,0,255).astype('uint8')).save('sky.png')
for k in ['rough','road']:Image.open(k+'.jpg').convert('RGB').save(k+'.png')
town=P('Town.glsl').read_text()
assert 'vec4 shade_custom(){' in town
P('clip.glsl').write_text(town.replace('vec4 shade_custom(){','vec4 shade_custom(){\n if(v_world_pos.y<.001)discard;'))
def run(j,key):
 j['output']=key+'.png'
 P(key+'.json').write_text(json.dumps(j))
 for opt in ['--dry-run','--final']:
  r=sp.run([ff,'submit','--standalone','--mem-mb','4096','--json',key+'.json',opt],capture_output=True)
  P(key+opt+'.log').write_bytes(r.stdout+r.stderr)
  if r.returncode:raise ValueError((r.stdout+r.stderr).decode(errors='replace')[:1400])
 print(key, json.loads(r.stdout.splitlines()[-1]).get('adjusted'),flush=True)
for frame in map(int,sys.argv[1:] or [60]):
 j=read('walk.json')
 for k in ['format','codec','start_frame','end_frame','screen_shaders']:j.pop(k,None)
 j.update(frame=frame,ssr=0)
 town,road,sky=[r['custom_shader'] for r in j['material_overrides']]
 town['glsl']='clip.glsl'
 sky.update(glsl='hdri.glsl',textures=['sky.png'])
 road.update(glsl='hide.glsl',textures=[],blend='opaque')
 m=dict(j,camera_keys=read('virtual.json'),ssaa=1,width=1024,height=576)
 for k in ['lens','grain','vignette','bloom']:m.pop(k,None)
 name='mirror'+str(frame)
 run(m,name)
 road.update(glsl='surface.glsl',textures=['road.png','rough.png',name+'.png'],uniforms={'mirror_gain':1.0})
 run(j,'wet'+str(frame))
 if frame==60:
  road['uniforms']['mirror_gain']=0.
  run(j,'off60')
