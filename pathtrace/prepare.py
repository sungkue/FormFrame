import numpy as np,cv2,struct

def _instance_sample(f,xyz,faces,nm,nt):
 # Keep static surfaces and each scatter group represented independently.
 # ponytail: camera probes can miss thin occluders in dense forests. Only
 # camera heuristics use this sample; the worker traces every instance.
 def read(fmt):
  b=f.read(struct.calcsize(fmt))
  if len(b)!=struct.calcsize(fmt):raise ValueError('truncated scene')
  return struct.unpack(fmt,b)
 end=f.seek(0,2)
 f.seek(20+44*len(xyz)+16*len(faces)+48*nm)
 for _ in range(nt):
  w,h=read('<II')
  if not w or not h or w*h*4>end-f.tell():raise ValueError('invalid scene texture')
  f.seek(w*h*4,1)
 groups,=read('<I')
 if not groups or groups>len(faces) or groups*76>end-f.tell():raise ValueError('invalid instance count')
 for j in range(0,len(faces),65536):
  chunk=faces[j:j+65536]
  if chunk[:,:3].max()>=len(xyz) or chunk[:,3].max()>=nm:raise ValueError('invalid scene index')
 budget=120000
 points=np.empty((budget,3,3),'<f4')
 sampled=np.empty((budget,4),'<u4')
 used=0
 def sample(group,start,count,matrices=None):
  nonlocal used
  total=count*(len(matrices) if matrices is not None else 1)
  n=min(total,budget*(group+1)//(groups+1)-budget*group//(groups+1))
  if not n:return
  copies,indices=divmod(np.linspace(0,total-1,n,dtype=np.int64),count)
  selected=faces[start+indices]
  p=xyz[selected[:,:3],:3]
  if matrices is not None:
   m=matrices[copies]
   p=p@m[:,:3,:3]+m[:,3:4,:3]
  points[used:used+n]=p
  sampled[used:used+n,3]=selected[:,3]
  used+=n
 for i in range(groups):
  start,count,copies=read('<III')
  if not count or not copies or start+count>len(faces) or copies*64>end-f.tell() or (i and start!=stop):
   raise ValueError('invalid instance range')
  if i==0:sample(0,0,start)
  stop=start+count
  offset=f.tell()
  # The file stores columns, so points multiply these rows on the right.
  matrices=np.memmap(f,mode='r',dtype='<f4',offset=offset,shape=(copies,4,4))
  for j in range(0,copies,65536):
   chunk=matrices[j:j+65536]
   if not np.isfinite(chunk).all() or not (chunk[:,:,3]==[0,0,0,1]).all():raise ValueError('invalid instance matrix')
  sample(i+1,start,count,matrices)
  f.seek(offset+64*copies)
 if stop!=len(faces) or f.tell()!=end or not np.isfinite(points[:used]).all():raise ValueError('invalid instance scene')
 sampled[:used,:3]=np.arange(3*used).reshape(-1,3)
 return points[:used].reshape(-1,3),sampled[:used]

def _geometry(scene):
 with open(scene,'rb') as f:
  header=f.read(20)
  if len(header)!=20:raise ValueError('truncated scene')
  magic,nv,nf,nm,nt=struct.unpack('<5I',header)
  if magic not in (0x31544646,0x32544646) or not nv:raise ValueError('invalid scene')
  xyz=np.memmap(f,mode='r',dtype='<f4',offset=20,shape=(nv,11))
  faces=np.memmap(f,mode='r',dtype='<u4',offset=20+44*nv,shape=(nf,4))
  mats=np.memmap(f,mode='r',dtype='<f4',offset=20+44*nv+16*nf,shape=(nm,12))
  if magic==0x32544646:
   xyz,faces=_instance_sample(f,xyz,faces,nm,nt)
  return xyz,faces,mats

def _points(xyz):
 # FFT2 triangles are already sampled. Keep all three corners.
 return xyz if xyz.shape[1]==3 else xyz[::max(1,len(xyz)//100000),:3]

def scene_bounds(scene):
 xyz,_,_=_geometry(scene)
 # Bounded sampling avoids a full copy for dense scans.
 points=_points(xyz)
 lo,hi=np.percentile(points,[1,99],axis=0)
 if not np.any(hi>lo):lo,hi=points.min(0).astype(float),points.max(0).astype(float)
 return lo,hi

def outdoor_air(bounds,keys,haze=None):
 # haze: atmosphere.haze_density, extinction per metre as in the normal renderer. It also applies to
 # small sets, and 0 turns the air off.
 lo,hi=bounds
 width,height,depth=hi-lo
 span=max(width,depth)
 # glTF metres. Broad, landscape-scale sets only. Keep studio assets clear.
 if haze==0 or (haze is None and (span<12 or span<2*height)):return None
 eyes=np.asarray([k['pos'] for k in keys])
 pad=np.array([span,span*.02,span])
 bottom=np.minimum(lo,eyes.min(0))-pad
 top=np.maximum(hi,eyes.max(0))+pad
 top[1]=max(top[1],bottom[1]+span*.35)
 # Clear air: scale meteorological visibility with scene size, cap near extinction.
 extinction=-np.log(.02)/max(1000.,40*span) if haze is None else haze
 return [float(extinction),.91,.94,.98,*bottom.tolist(),*top.tolist()]

def _visibility(xyz,faces):
 # Test rays against blocks first. Only gather triangles in blocks intersecting
 # the segment, so tiny foreground occluders survive even on dense scans.
 block=128
 boxes=[]
 for i in range(0,len(faces),block*512):
  tri=xyz[faces[i:i+block*512,:3],:3]
  start=np.arange(0,len(tri),block)
  boxes.append((np.minimum.reduceat(tri.min(1),start),np.maximum.reduceat(tri.max(1),start)))
 lower,upper=map(np.concatenate,zip(*boxes))
 def first(eye,target):
  ray=target-eye
  inv=1/np.where(ray==0,1.e-20,ray)
  a,b=(lower-eye)*inv,(upper-eye)*inv
  near=np.maximum(0,np.minimum(a,b).max(1))
  far=np.minimum(1,np.maximum(a,b).min(1))
  groups=np.flatnonzero(near<=far)
  hit=1.
  for i in range(0,len(groups),512):
   ids=groups[i:i+512]
   ids=ids[near[ids]<hit]
   if not len(ids):continue
   idx=(ids[:,None]*block+np.arange(block)).ravel()
   v,u,w=xyz[faces[idx[idx<len(faces)],:3],:3].astype(float).transpose(1,0,2)
   u-=v;w-=v
   p=np.cross(ray,w)
   q=np.cross(eye-v,u)
   dot=lambda x,y:np.einsum('ij,ij->i',x,y)
   with np.errstate(divide='ignore',invalid='ignore'):
    det=dot(u,p)
    s=dot(eye-v,p)/det
    t=(q@ray)/det
    d=dot(w,q)/det
    ok=(s>=0)&(t>=0)&(s+t<=1)&(d>0)
   hit=min(hit,d[ok].min(initial=1.))
  return hit
 return first


def auto_camera(scene,bounds,width,height,night):
 lo,hi=bounds
 span=max(hi-lo)
 if not span:return {}
 xyz,faces,mats=_geometry(scene)
 nf=len(faces)
 if not nf:return {}
 # One vote per material region rather than per triangle: foliage and
 # tessellated ground should not displace the subject.
 # Each exported mesh is one contiguous run of faces sharing its material.
 first=np.r_[0,np.flatnonzero(faces[1:,3]!=faces[:-1,3])+1]
 ids=faces[first,3]
 count=np.diff(np.r_[first,nf])
 sample=faces[first+(count-1)//2,:3]
 anchors=xyz[sample,:3].mean(1,dtype=float)
 luminous=np.any(mats[ids,9:]>0,axis=1)
 textured=mats[ids,6].view('<i4')>=0
 weight=1+textured.astype(float)+luminous*(6 if night else 2)
 # Find the strongest neighbourhood of surfaces in metre-scaled scenes.
 radius=min(6.,span*.20)
 cells=np.floor(anchors/radius).astype(np.int64)
 cells,idx=np.unique(cells,axis=0,return_inverse=True)
 scores=np.bincount(idx.ravel(),weight)
 center=(cells[scores.argmax()]+.5)*radius
 near=np.linalg.norm(anchors-center,axis=1)<1.6*radius
 subject=anchors[near]
 aim=np.median(subject,axis=0)
 broad=span>=12
 room=3<=span<12 and len(ids)>2 and min(hi-lo)>1.8
 if broad:
  # Include the base and crown of a tall subject even when its centre
  # of detail is high up. Ignore distant terrain in both dimensions.
  points=_points(xyz)
  vertical=points[np.linalg.norm((points-aim)[:,[0,2]],axis=1)<radius*.5,1]
  bottom,top=subject[:,1].min(),subject[:,1].max()
  if len(vertical):
   bottom,top=np.percentile(vertical,[1,99])
  aim[1]=(bottom+top)/2
  radius=max(radius,1.18*(top-bottom))
 if room:
  aim=(lo+hi)*.5
  radius=span*.44
 if not (broad or room):
  lo,hi=xyz[:,:3].min(0).astype(float),xyz[:,:3].max(0).astype(float)
  aim=(lo+hi)*.5
  radius=np.linalg.norm((hi-lo)*.5)
 first_hit=_visibility(xyz,faces)
 fov=40 if broad else 52 if room else 42
 angle=np.arctan(np.tan(np.radians(fov/2))*min(1.,width/height))
 distance=radius*(.62 if broad else .80 if room else 1.06)/np.sin(angle)
 views=[]
 for degrees in (30,-30,60,-60,120,-120,150,-150,0,180,90,-90):
  a=np.radians(degrees)
  direction=np.array([np.sin(a),.045 if broad or room else .26,np.cos(a)])
  direction/=np.linalg.norm(direction)
  side=np.array([np.cos(a),0.,-np.sin(a)])
  for scale in (1.,.60,.32):
   eye=aim+direction*(distance*scale)
   # In an enclosed room a camera outside sees the shell. Try progressively
   # closer positions until the interior is visible.
   clearance=first_hit(eye,aim)
   if clearance<.4 and scale>.32:continue
   offsets=radius*scale*np.array([-.48,-.24,.24,.48])
   depth=np.array([first_hit(eye,aim+off*side) for off in offsets])
   score=clearance+np.minimum(depth,.95).mean()+.45*scale
   if broad or room:
    for pt in anchors[near & (luminous|textured)][:12]:
     score+=.08*(first_hit(eye,pt)>.97)
   if not broad:
    # Favour detail-facing sides over unadorned backs of products.
    for pt in anchors[:20]:
     score+=.07*(first_hit(eye,pt)>.99)
    score+=.04*direction[2]
   views.append((score,eye,side,direction))
   if clearance>=.65 and min(depth)>.42:break
 # Check the projected image, including above and below the central ray.
 # ponytail: sparse probes can miss thin obstructions; use a depth prepass
 # for full-frame visibility if dense foreground detail requires it.
 best=-np.inf
 for score,eye,side,direction in sorted(views,key=lambda v:-v[0]):
  if score<=best:break
  if broad or room:
   h=np.linalg.norm(aim-eye)*np.tan(np.radians(fov/2))
   up=np.cross(direction,side)
   for x in (0.,-.25,.25,-.50,.50,-.75,.75):
    for y in (-.6,-.4,-.2,0.,.2,.4,.6):
     hit=first_hit(eye,aim+h*(x*width/height*side+y*up))
     score-=.30*max(0.,1.-hit/.55)
    if score<=best:break
  if score>best:
   best=score
   view=dict(pos=eye.tolist(),target=aim.tolist(),fov_deg=fov)
 return view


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

def setup(img,sky,job,cams,first,count,step,outdoor=False,night=False):
 if night and img is None:
  from atmosphere import night_sky
  a=night_sky()
 elif outdoor and img is None:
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
 write_cameras(job,cams,first,count,step)

def write_cameras(job,cams,first,count,step):
 keys={k['frame']:k for k in job['camera_keys']}
 with open(cams,'wb') as f:
  f.write(struct.pack('<I',count))
  for i in range(first,first+count*step,step):
   k=keys[i];f.write(struct.pack('<8f',*k['pos'],*k['target'],k.get('fov_deg',job.get('camera',{}).get('fov_deg',0)),k.get('roll_deg',0)))
