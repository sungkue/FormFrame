"""Run the experimental FormFrame Path integrator (static or GLB clip animation). No Blender dependency."""
import sys,time
metal=sys.platform=="darwin"
start=time.perf_counter()
import contextlib,argparse,json,os,re,subprocess,tempfile
from pathlib import Path
# OpenBLAS reserves about 40 MB for each thread on import. Nothing here needs large matrix products.
os.environ.setdefault('OPENBLAS_NUM_THREADS','4')
import numpy as np
from prepare import setup,auto_keys,scene_bounds,outdoor_air
from exr import write
from publish import publish

def run():
 a=argparse.ArgumentParser(description=__doc__)
 a.add_argument('job',type=Path)
 a.add_argument('--photoreal',action='store_true')
 a.add_argument('--dry-run',action='store_true')
 a.add_argument('environment',type=Path,nargs='?')
 a.add_argument('output',type=Path,nargs='?')
 a.add_argument('--bin',type=Path,default=Path(__file__).resolve().parent)
 for name,value in dict(width=960,height=540,spp=128,depth=12,seed=42,first=0,count=1,step=1,glass=-1).items():
  a.add_argument('--'+name,type=int,default=value)
 a.add_argument('--ior',type=float,default=1.5)
 a.add_argument('--medium',nargs=10,type=float,metavar=('density','R','G','B','xmin','ymin','zmin','xmax','ymax','zmax'))
 a.add_argument('--guide-cell',type=float,help='opt-in world-space pilot grid width')
 a.add_argument('--sky-search',action='store_true',help='use exact binary search and save 64 MiB VRAM')
 a.add_argument('--independent-frames',action='store_true',help='disable shared views, camera hold reuse and temporal filtering')
 a.add_argument('--video',action='store_true',help='also stream film.mp4 with AgX, OIDN and FFmpeg')
 modes=['metal' if metal else 'cuda','cpu','off']
 a.add_argument('--denoise',choices=modes,help='PNG/MP4 only')
 a.add_argument('--fps',type=float,default=24,help='playback rate of selected frames')
 a.add_argument('--ev',type=float,help='fixed exposure in stops (photoreal default: auto)')
 a.add_argument('--inspect',action='store_true')
 args=a.parse_args()
 args.auto_exposure=False
 if args.denoise is None:
  args.denoise='cpu' if metal else 'cuda'
  if args.photoreal:args.denoise=os.getenv('FORMFRAME_PT_DENOISE',args.denoise)
  if args.denoise not in modes:a.error(f'FORMFRAME_PT_DENOISE must be one of {modes}')
 exe=args.bin.resolve()
 exporter=exe/('ff-path' if metal else 'ff-path.exe')
 worker=[exe/'worker-metal',exe/'path.metal'] if metal else [exe/'worker.exe',exe/'device.ptx']
 if args.inspect:
  return subprocess.call([exporter,'--inspect',args.job])
 job=json.loads(args.job.read_bytes())
 keys=job.get('camera_keys')
 dest=None
 if args.photoreal:
  if args.environment or args.output:a.error('photoreal expects only a shot file')
  lighting=job.pop('lighting','auto')
  if lighting not in ('auto','night'):a.error('photoreal lighting expects auto or night')
  args.night=lighting=='night'
  if 'ev' in job:
   ev=job.pop('ev')
   if type(ev) not in (float,int) or not np.isfinite(ev):a.error('ev must be a finite number')
   if args.ev is None:args.ev=ev
  auto_ev=job.pop('auto_exposure',True)
  if type(auto_ev) is not bool:a.error('auto_exposure must be true or false')
  args.auto_exposure=auto_ev and args.ev is None
  if job.get('auto') is True:del job['auto']
  near=job.get('camera',{}).pop('near_clip',0)
  if not np.isfinite(near) or near<0:a.error('invalid camera near_clip')
  base=args.job.parent
  hdr=base/'env.hdr'
  core_sky='atmosphere' in job
  haze=None
  args.environment=hdr if hdr.exists() and not core_sky else None
  if core_sky:
   atmosphere=job.pop('atmosphere')
   if not isinstance(atmosphere,dict):a.error('atmosphere must be an object')
   haze=atmosphere.get('haze_density')
   if haze is not None and (type(haze) not in (float,int) or not np.isfinite(haze) or haze<0):a.error('atmosphere.haze_density must be a finite number of at least 0')
  if job.get('renderer')=='gpu':del job['renderer']
  if 'look_preset' in job:
   args.gpu_look_skipped=job.pop('look_preset')
  if metal and job.get('instances'):a.error('shared geometry instances require the OptiX worker')
  args.video=True
  size=job.pop('size',None)
  args.width=job.pop('width',size or args.width)
  args.height=job.pop('height',size or args.height)
  args.fps=job.pop('fps',args.fps)
  first=job.pop('start_frame',0)
  last=job.pop('end_frame',keys[-1]['frame'] if keys else first)
  if 'frame' in job:first=last=job.pop('frame')
  if any(type(v)!=int or v<0 for v in (first,last,args.width,args.height)) or last<first or last>2147483647:
   a.error('invalid dimensions or frame range')
  args.first=first
  args.count=last-first+1
  if 'output' in job:
   dest=base/job.pop('output')
   if dest.exists():a.error(f'output exists: {dest}')
   if dest.suffix.lower() not in ('.png','.mp4'):a.error('expected .png or .mp4')
  args.still=dest.suffix.lower()=='.png' if dest else args.count==1
  if args.count>1000000:a.error('too many frames for automatic camera interpolation')
  if args.still and args.count!=1:a.error('PNG needs one frame')
  stem=args.job.stem+'-photoreal'
  args.output=base/stem
  n=1
  while args.output.exists():
   n+=1
   args.output=base/f'{stem}-{n}'
  for actor in [*([job] if 'model' in job else []),*job.get('actors',[]),*job.get('instances',[])]:
   actor['model']=str((base/actor['model']).resolve())
 elif not args.environment or not args.output or args.dry_run:
  a.error('expected job environment output')
 if args.ev is None:args.ev=1.25
 args.animated=any(actor.get('clip') not in (None,'@rest') for actor in [job,*(job.get('actors') or [])])
 if args.animated:
  args.independent_frames=True
  if not np.isfinite(args.fps) or args.fps<=0:a.error('animated clips require positive finite fps')
 if min(args.width,args.height,args.spp,args.depth,args.count,args.step)<1 or args.first<0:
  a.error('invalid size or frame range')
 if args.video and ((not getattr(args,'still',False) and (args.width%2 or args.height%2)) or not np.isfinite(args.fps) or args.fps<=0 or (args.photoreal and not 1<=args.fps<=240) or not np.isfinite(args.ev)):
  a.error('video requires even dimensions, fps 1..240 and finite EV')
 out=args.output
 if not args.dry_run:out.mkdir(parents=True,exist_ok=False)
 scratch=out
 if args.photoreal:
  from workspace import scratch_dir, export_scene
  scratch=args.scratch=scratch_dir()
 with tempfile.TemporaryDirectory(dir=scratch) as tmp:
  tmp=Path(tmp)
  env=os.environ.copy()
  for name in ('FORMFRAME_PT_HAZE','FORMFRAME_PT_PHOTO','FORMFRAME_PT_NEAR','FORMFRAME_PT_NIGHT','FORMFRAME_PT_VERT_DELTAS'):env.pop(name,None)
  source=args.job
  seq_stats=None
  if args.photoreal:
   env.update(FORMFRAME_PT_PHOTO='1',FORMFRAME_PT_NEAR=str(near),
              FORMFRAME_PT_HEIGHT=str(args.height),FORMFRAME_PT_WIDTH=str(args.width))
   if lighting=='night':env['FORMFRAME_PT_NIGHT']='1'
   source=tmp/'shot.json'
   source.write_text(json.dumps(job),encoding='utf8')
   before=time.perf_counter()
   if args.animated and not args.dry_run:
    times=[(args.first+i*args.step)/args.fps for i in range(args.count)]
    (tmp/'times.json').write_text(json.dumps(times),encoding='utf8')
    res=subprocess.run([exporter,source,tmp/'scene','--times-file',tmp/'times.json'],check=True,capture_output=True,text=True,env=env)
    seq_stats=json.loads(res.stdout)
    args.scene_cache='bypass'
   elif args.animated:
    subprocess.run([exporter,source,tmp/'scene','--time',repr(args.first/args.fps)],check=True,env=env)
    args.scene_cache='bypass'
   else:
    args.scene_cache=export_scene(exporter,source,tmp/'scene',job,env)
   args.export_s=time.perf_counter()-before
  else:
   if args.animated:
    times=[(args.first+i*args.step)/args.fps for i in range(args.count)]
    (tmp/'times.json').write_text(json.dumps(times),encoding='utf8')
    res=subprocess.run([exporter,source,tmp/'scene','--times-file',tmp/'times.json'],check=True,capture_output=True,text=True,env=env)
    seq_stats=json.loads(res.stdout)
   else:
    subprocess.run([exporter,source,tmp/'scene'],check=True,env=env)
  if args.photoreal:
   bounds=scene_bounds(tmp/'scene')
   frame_automatically=not keys and not job.get('camera')
   if frame_automatically:
    from prepare import auto_camera
    job['camera']=auto_camera(tmp/'scene',bounds,args.width,args.height,args.night)
   keys=job['camera_keys']=auto_keys(dict(job,width=args.width,height=args.height),tmp/'scene',args.first,args.count,bounds)
   if frame_automatically:args.auto_camera=keys[0]
   # A medium on the command line wins, then the job's haze_density, then clear air for the set's size.
   args.medium=args.medium or outdoor_air(bounds,keys,haze)
   if args.medium:env['FORMFRAME_PT_HAZE']='1'
   if core_sky:
    sky_job=dict(atmosphere=atmosphere,camera=keys[0],lighting=lighting,frame=args.first,fps=args.fps,width=args.width)
    (tmp/'sky.json').write_text(json.dumps(sky_job),encoding='utf8')
    subprocess.run([exporter,'--sky',tmp/'sky.json',tmp/'sky'],env=env,check=True)
   args.lighting='Core atmosphere' if core_sky else 'HDR' if args.environment else 'night' if lighting=='night' else 'daylight' if args.medium else 'studio'
  if not keys:
   keys=[dict(job['camera'],frame=i) for i in range(args.first,args.first+args.count*args.step,args.step)]
   job['camera_keys']=keys
  if len(set(k['frame'] for k in keys))!=len(keys):a.error('duplicate camera key')
  for k in keys:
   if set(k)-{'pos','target','frame','fov_deg','roll_deg'}:a.error('unsupported camera modifiers')
   pos=np.array(k['pos'],float);target=np.array(k['target'],float)
   if pos.shape!=(3,) or target.shape!=(3,) or not np.isfinite([pos,target]).all() or np.linalg.norm(pos-target)==0 or not 0<k.get('fov_deg',job.get('camera',{}).get('fov_deg',0))<180 or not np.isfinite(k.get('roll_deg',0)):a.error('invalid camera')
  if args.dry_run:
   print(json.dumps(dict(photoreal=True,frames=args.count,settings=vars(args)),default=str))
   return 0
  if args.photoreal and core_sky:
   from prepare import write_cameras
   write_cameras(job,tmp/'cams',args.first,args.count,args.step)
  else:
   setup(args.environment,tmp/'sky',job,tmp/'cams',args.first,args.count,args.step,outdoor=args.photoreal and bool(args.medium),night=args.photoreal and lighting=='night')
  if job.get('dof') not in (None,False):
   subprocess.run([exporter,'--dof',source,tmp/'cams',str(args.first),str(args.count),str(args.step)],check=True,env=env)
  # Match the exact eight float32 camera fields even with an older worker.
  poses=np.fromfile(tmp/'cams',dtype='V32',offset=4,count=args.count)
  dof_active=(tmp/'cams').stat().st_size>4+args.count*32
  dof_pairs=np.fromfile(tmp/'cams',dtype='V8',offset=4+args.count*32,count=args.count) if dof_active else None
  env.pop('FORMFRAME_PT_HOLD',None)
  if not args.independent_frames:env['FORMFRAME_PT_HOLD']='1'
  if args.animated and args.count>1:env['FORMFRAME_PT_VERT_DELTAS']=str(tmp/'scene')
  prep=time.perf_counter()-start
  controls=[args.width,args.height,args.spp,args.depth,args.seed,args.glass,args.ior,*(args.medium or [0,1,1,1,-1,-1,-1,1,1,1])]
  env.update(FORMFRAME_PT_FIRST=str(args.first),FORMFRAME_PT_STEP=str(args.step))
  env.pop('FORMFRAME_PT_GUIDE_CELL',None)
  if args.guide_cell is not None:env['FORMFRAME_PT_GUIDE_CELL']=str(args.guide_cell)
  if args.sky_search:env['FORMFRAME_PT_SKY_SEARCH']='1'
  env.pop('FORMFRAME_PT_DEPTH',None)
  sink=contextlib.nullcontext()
  rotation=None
  width,height=args.width,args.height
  if args.video:
   from movie import movie
   cameras=None
   if not args.independent_frames and not dof_active and args.denoise!='off' and np.any(poses!=poses[0]):
    cameras=poses.view('<f4').reshape(-1,8).astype(float)
    if np.any(cameras[:,:3]!=cameras[0,:3]):env['FORMFRAME_PT_DEPTH']='1'
    elif args.guide_cell is None and not float(env.get('FORMFRAME_PT_NEAR',0)):
     from temporal import rotation_view
     rotation=rotation_view(cameras,width,height)
     if rotation:
      center,width,height=rotation
      (tmp/'cams').write_bytes((1).to_bytes(4,'little')+center.tobytes())
      controls[:2]=[width,height]
   sink=movie(args,tmp,cameras,rotation)
  cmd=[*worker,tmp/'scene',tmp/'sky',tmp/'cams',tmp,*map(str,controls)]
  worker_launches=1
  with contextlib.ExitStack() as stack, open(out/'gpu.log','w') as log:
   def save(rgb,index):
    frame=args.first+index*args.step
    write(tmp/'frame.exr',args.width,args.height,rgb)
    publish(tmp/'frame.exr',out/f'{frame:04}.exr')
   done=0
   # Open the sink once, overlapping setup with the first worker.
   def start_sink():
    before=time.perf_counter()
    return stack.enter_context(sink),time.perf_counter()-before
   with subprocess.Popen(cmd,stdout=subprocess.PIPE,text=True,env=env) as proc:
    try:
     emit,init=start_sink()
     for line in proc.stdout:
      log.write(line)
      log.flush()
      match=re.fullmatch(r'(ready|hold)=(\d+)',line.strip())
      if not match:continue
      if int(match[2])!=done or done>=args.count:raise RuntimeError('out-of-order frame')
      raw=tmp/f'{done:04}.raw'
      held=(not args.independent_frames and done>0 and poses[done]==poses[done-1]
            and (not dof_active or dof_pairs[done]==dof_pairs[done-1]))
      if match[1]=='hold':
       if not held:raise RuntimeError('Unexpected camera hold')
      else:
       if not held:
        rgb=np.fromfile(raw,dtype='<f4').reshape(height,width,3)
        if not np.isfinite(rgb).all() or np.any(rgb<0):raise ValueError(f'Invalid radiance in {done}')
       raw.unlink()
      if rotation:
       for j in range(args.count):
        if j and poses[j]==poses[j-1]:
         emit(None,j)
        else:
         frame_rgb=emit(rgb,j)
        save(frame_rgb,j)
       done=args.count
       continue
      save(rgb,done)
      if emit:emit(None if held else rgb,done)
      done+=1
    except BaseException:
     proc.kill()
     raise
   if proc.returncode:raise subprocess.CalledProcessError(proc.returncode,cmd)
   if done!=args.count:raise RuntimeError('Missing frame events. Rebuild worker and PTX together.')
   gpu=time.perf_counter()-start-prep
 report=dict(engine='FormFrame Path',backend='Metal' if metal else 'OptiX',settings=vars(args),prepare_s=prep,movie_init_s=init,worker_s=gpu,worker_launches=worker_launches,total_s=time.perf_counter()-start)
 if seq_stats:
  for key in ('frame_export_s','static_fft_bytes','delta_bytes_total','static_reused_bytes'):
   report[key]=seq_stats[key]
 if rotation:report['rotation_view']=[width,height]
 (out/'timelog.json').write_text(json.dumps(report,default=str,indent=2))
 if args.photoreal:
  film=out/('film.png' if args.still else 'film.mp4')
  if dest:
   dest.parent.mkdir(parents=True,exist_ok=True)
   publish(film,dest)
  report['output']=str(dest or film)
 print(json.dumps(report,default=str))
 return 0
if __name__=='__main__':
 try:raise SystemExit(run())
 except subprocess.CalledProcessError as e:
  if e.stderr:print(e.stderr.rstrip(),file=sys.stderr)
  # Status 2 is a rejected input, as in argparse. The caller must not blame the installation.
  exporter=isinstance(e.cmd,(list,tuple)) and Path(e.cmd[0]).stem=='ff-path'
  raise SystemExit(2 if exporter and e.returncode==1 else e.returncode)
 except (ValueError,KeyError,TypeError,OSError,RuntimeError) as e:raise SystemExit(f'path: {e}')
