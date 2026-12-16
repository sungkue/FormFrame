import numpy as np,cv2,struct

def scene_bounds(scene):
 with open(scene,'rb') as f:
  magic,nv,*_=struct.unpack('<5I',f.read(20))
  if magic!=0x31544646 or not nv:raise ValueError('invalid scene')
  xyz=np.memmap(f,mode='r',dtype='<f4',offset=20,shape=(nv,11))
  # Bounded sampling avoids a full copy for dense scans.
  points=xyz[::max(1,nv//100000),:3]
  lo,hi=np.percentile(points,[1,99],axis=0)
  if not np.any(hi>lo):lo,hi=points.min(0).astype(float),points.max(0).astype(float)
  return lo,hi

def outdoor_air(bounds,keys):
 lo,hi=bounds
 width,height,depth=hi-lo
 span=max(width,depth)
 # glTF metres. Broad, landscape-scale sets only. Keep studio assets clear.
 if span<12 or span<2*height:return None
 eyes=np.asarray([k['pos'] for k in keys])
 pad=np.array([span,span*.02,span])
 bottom=np.minimum(lo,eyes.min(0))-pad
 top=np.maximum(hi,eyes.max(0))+pad
 top[1]=max(top[1],bottom[1]+span*.35)
 # Clear air: scale meteorological visibility with scene size, cap near extinction.
 extinction=-np.log(.02)/max(1000.,40*span)
 return [float(extinction),.91,.94,.98,*bottom.tolist(),*top.tolist()]

def auto_keys(job,scene,first,count,bounds=None):
 base=job.get('camera',{})
 keys=job.get('camera_keys',[])
 fields={'pos','target','fov_deg','roll_deg'}
 if set(base)-fields or any(set(k)-fields-{'frame'} for k in keys):raise ValueError('unsupported camera modifiers')
 if any(type(k.get('frame')) is not int or k['frame']<0 for k in keys):raise ValueError('invalid camera frame')
 keys=sorted(keys,key=lambda k:k['frame']) or [{'frame':0}]
 frames=[k['frame'] for k in keys]
 if len(set(frames))!=len(frames):raise ValueError('duplicate camera key')
 cam={'fov_deg':45,'roll_deg':0,**base,**keys[0]}
 if 'pos' not in cam or 'target' not in cam:
  lo,hi=bounds if bounds is not None else scene_bounds(scene)
  target=np.asarray(cam.setdefault('target',((lo+hi)/2).tolist()),float)
  radius=np.linalg.norm(np.maximum(abs(lo-target),abs(hi-target)))
  angle=np.radians(cam['fov_deg'])/2
  aspect=job.get('width',960)/job.get('height',540)
  distance=1.1*(radius or 1)/np.sin(min(angle,np.arctan(aspect*np.tan(angle))))
  direction=np.array([.55,.32,1])
  cam.setdefault('pos',(target+direction*distance/np.linalg.norm(direction)).tolist())
 rows=[]
 for k in keys:
  cam.update(k)
  p,t=np.asarray(cam['pos'],float),np.asarray(cam['target'],float)
  if p.shape!=(3,) or t.shape!=(3,) or not 0<cam['fov_deg']<180:raise ValueError('invalid camera')
  rows.append([*p,*t,cam['fov_deg'],cam['roll_deg']])
 if not np.isfinite(rows).all():raise ValueError('invalid camera')
 samples=range(first,first+count)
 values=np.column_stack([np.interp(samples,frames,col) for col in zip(*rows)])
 return [dict(frame=i,pos=v[:3],target=v[3:6],fov_deg=v[6],roll_deg=v[7]) for i,v in zip(samples,values.tolist())]

def setup(img,sky,job,cams,first,count,step,outdoor=False):
 if outdoor and img is None:
  from atmosphere import daylight
  a=daylight()
 elif img is None:
  y,x=np.ogrid[:256,:512]
  a=np.full((256,512,3),.12,np.float32)
  for u,v,w,h,bgr in [(430,73,28,38,[7,9,10]),(190,87,13,45,[6,5,4]),(300,40,45,10,[3,3,3])]:
   a+=np.exp(-((x-u)/w)**4-((y-v)/h)**4)[:,:,None]*bgr
 else:a=cv2.imread(str(img),-1)
 if a is None or a.ndim!=3 or a.shape[2]!=3 or a.dtype!=np.float32 or not np.isfinite(a).all() or a.min()<0:raise ValueError("positive linear HDR expected")
 # Keep constant illumination as a single texel; no importance map needed.
 if np.all(a==a[0,0]):a=a[:1,:1]
 h,w=a.shape[:2]
 a=a[:,:,::-1].copy()
 lum=a@np.array([.2126,.7152,.0722])
 lum=(lum+np.roll(lum,1,1)+np.roll(lum,-1,1))/3
 lum=(lum+np.roll(lum,1,0)+np.roll(lum,-1,0))/3
 c=np.cumsum(lum*np.sin((np.arange(h)+.5)*np.pi/h)[:,None])
 if c[-1]<=0:raise ValueError("environment has no light")
 with open(sky,'wb') as f:
  f.write(struct.pack('<II',w,h));a.tofile(f);(c/c[-1]).astype('<f4').tofile(f)
 keys={k['frame']:k for k in job['camera_keys']}
 with open(cams,'wb') as f:
  f.write(struct.pack('<I',count))
  for i in range(first,first+count*step,step):
   k=keys[i];f.write(struct.pack('<8f',*k['pos'],*k['target'],k.get('fov_deg',job.get('camera',{}).get('fov_deg',0)),k.get('roll_deg',0)))
