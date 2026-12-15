"""Run the experimental static FormFrame Path integrator. No Blender dependency."""
import time
start=time.perf_counter()
import contextlib,argparse,json,os,re,subprocess,tempfile
from pathlib import Path
import numpy as np
from prepare import setup
from exr import write

def run():
 a=argparse.ArgumentParser(description=__doc__)
 a.add_argument('job',type=Path)
 a.add_argument('environment',type=Path)
 a.add_argument('output',type=Path)
 a.add_argument('--bin',type=Path,default=Path(__file__).resolve().parent)
 for name,value in dict(width=960,height=540,spp=128,depth=12,seed=42,first=0,count=1,step=1,glass=-1).items():
  a.add_argument('--'+name,type=int,default=value)
 a.add_argument('--ior',type=float,default=1.5)
 a.add_argument('--medium',nargs=10,type=float,metavar=('density','R','G','B','xmin','ymin','zmin','xmax','ymax','zmax'))
 a.add_argument('--guide-cell',type=float,help='opt-in world-space pilot grid width')
 a.add_argument('--sky-search',action='store_true',help='use exact binary search and save 64 MiB VRAM')
 a.add_argument('--video',action='store_true',help='also stream film.mp4 with AgX, OIDN and FFmpeg')
 a.add_argument('--denoise',choices=['cuda','cpu','off'],default='cuda',help='video only')
 a.add_argument('--fps',type=float,default=24,help='playback rate of selected frames')
 a.add_argument('--ev',type=float,default=1.25,help='video exposure in stops')
 a.add_argument('--inspect',action='store_true')
 args=a.parse_args()
 exe=args.bin.resolve()
 if args.inspect:
  return subprocess.call([exe/'ff-path.exe','--inspect',args.job])
 if min(args.width,args.height,args.spp,args.depth,args.count,args.step)<1 or args.first<0:
  a.error('invalid size or frame range')
 if args.video and (args.width%2 or args.height%2 or not np.isfinite(args.fps) or args.fps<=0 or not np.isfinite(args.ev)):
  a.error('video requires even dimensions, positive finite fps and finite EV')
 out=args.output
 out.mkdir(parents=True,exist_ok=False)
 job=json.loads(args.job.read_bytes())
 keys=job.get('camera_keys')
 if not keys:
  keys=[dict(job['camera'],frame=0)]
  job['camera_keys']=keys
 if len(set(k['frame'] for k in keys))!=len(keys):a.error('duplicate camera key')
 for k in keys:
  if set(k)-{'pos','target','frame','fov_deg','roll_deg'}:a.error('unsupported camera modifiers')
  pos=np.array(k['pos'],float);target=np.array(k['target'],float)
  if pos.shape!=(3,) or target.shape!=(3,) or not np.isfinite([pos,target]).all() or np.linalg.norm(pos-target)==0 or not 0<k.get('fov_deg',job.get('camera',{}).get('fov_deg',0))<180 or not np.isfinite(k.get('roll_deg',0)):a.error('invalid camera')
 with tempfile.TemporaryDirectory(dir=out) as tmp:
  tmp=Path(tmp)
  setup(args.environment,tmp/'sky',job,tmp/'cams',args.first,args.count,args.step)
  subprocess.run([exe/'ff-path.exe',args.job,tmp/'scene'],check=True)
  prep=time.perf_counter()-start
  controls=[args.width,args.height,args.spp,args.depth,args.seed,args.glass,args.ior,*(args.medium or [0,1,1,1,-1,-1,-1,1,1,1])]
  cmd=[exe/'worker.exe',exe/'device.ptx',tmp/'scene',tmp/'sky',tmp/'cams',tmp,*map(str,controls)]
  env=os.environ.copy()
  env.update(FORMFRAME_PT_FIRST=str(args.first),FORMFRAME_PT_STEP=str(args.step))
  env.pop('FORMFRAME_PT_GUIDE_CELL',None)
  if args.guide_cell is not None:env['FORMFRAME_PT_GUIDE_CELL']=str(args.guide_cell)
  if args.sky_search:env['FORMFRAME_PT_SKY_SEARCH']='1'
  sink=contextlib.nullcontext()
  if args.video:
   from movie import movie
   sink=movie(args,tmp)
  with sink as emit, open(out/'gpu.log','w') as log:
   done=0
   with subprocess.Popen(cmd,stdout=subprocess.PIPE,text=True,env=env) as proc:
    try:
     for line in proc.stdout:
      log.write(line)
      log.flush()
      match=re.fullmatch(r'ready=(\d+)',line.strip())
      if not match:continue
      if int(match[1])!=done or done>=args.count:raise RuntimeError('out-of-order frame')
      raw=tmp/f'{done:04}.raw'
      rgb=np.fromfile(raw,dtype='<f4').reshape(args.height,args.width,3)
      if not np.isfinite(rgb).all() or np.any(rgb<0):raise ValueError(f'Invalid radiance in {done}')
      frame=args.first+done*args.step
      write(tmp/'frame.exr',args.width,args.height,rgb)
      (tmp/'frame.exr').replace(out/f'{frame:04}.exr')
      raw.unlink()
      if emit:emit(rgb)
      done+=1
    except BaseException:
     proc.kill()
     raise
   if proc.returncode:raise subprocess.CalledProcessError(proc.returncode,cmd)
   if done!=args.count:raise RuntimeError('Missing frame events. Rebuild worker and PTX together.')
   gpu=time.perf_counter()-start-prep
 report=dict(engine='FormFrame Path',settings=vars(args),prepare_s=prep,worker_s=gpu,total_s=time.perf_counter()-start)
 (out/'timelog.json').write_text(json.dumps(report,default=str,indent=2))
 print(report)
 return 0
if __name__=='__main__':raise SystemExit(run())
