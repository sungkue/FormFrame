import numpy as np,cv2,sys,json,struct
from pathlib import Path
def setup(img,sky,job,cams,first,count,step):
 a=cv2.imread(str(img),-1)
 if a is None or a.ndim!=3 or a.shape[2]!=3 or a.dtype!=np.float32 or not np.isfinite(a).all() or a.min()<0:raise ValueError("positive linear HDR expected")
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
