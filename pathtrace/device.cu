#include "common.h"
#include <optix_device.h>
extern "C" { __constant__ Params params; }
#define D __device__ __forceinline__
static constexpr float PI=3.14159265358979323846f;
D float3 add(float3 a,float3 b){return make_float3(a.x+b.x,a.y+b.y,a.z+b.z);}
D float3 sub(float3 a,float3 b){return make_float3(a.x-b.x,a.y-b.y,a.z-b.z);}
D float3 mul(float3 a,float b){return make_float3(a.x*b,a.y*b,a.z*b);}
D float3 mul(float3 a,float3 b){return make_float3(a.x*b.x,a.y*b.y,a.z*b.z);}
D float dot(float3 a,float3 b){return a.x*b.x+a.y*b.y+a.z*b.z;}
D float3 norm(float3 a){return mul(a,rsqrtf(fmaxf(1.e-30f,dot(a,a))));}
D float3 cross(float3 a,float3 b){return make_float3(a.y*b.z-a.z*b.y,a.z*b.x-a.x*b.z,a.x*b.y-a.y*b.x);}
D unsigned hash32(unsigned n){n^=n>>16;n*=0x7feb352du;n^=n>>15;n*=0x846ca68bu;return n^(n>>16);}
#include "sampler.h"
#include "ray.h"
#include "bsdf.h"
#include "surface.h"
#include "sky.h"
#include "glass.h"
#include "medium.h"
#include "lights.h"
#include "guide.h"
extern "C" __global__ void __miss__main(){optixSetPayload_0(~0u);}
extern "C" __global__ void __closesthit__main(){
 float2 uv=optixGetTriangleBarycentrics();
 optixSetPayload_0(optixGetPrimitiveIndex());
 optixSetPayload_1(__float_as_uint(uv.x));optixSetPayload_2(__float_as_uint(uv.y));
}
D unsigned trace(float3 o,float3 d,bool shadow,unsigned &u,unsigned &v,float farT=1.e30f){
 unsigned id=0;
 optixTrace(params.gas,o,d,0.f,farT,0.f,255,OPTIX_RAY_FLAG_DISABLE_ANYHIT |
 (shadow?(OPTIX_RAY_FLAG_TERMINATE_ON_FIRST_HIT|OPTIX_RAY_FLAG_DISABLE_CLOSESTHIT):0),
 0,1,0,id,u,v);
 return id;
}
D float mis(float a,float b){
 if(b<=0.f)return 1.f;
 float r=b/a;return 1.f/(1.f+r*r);
}
// Distance travelled in the homogeneous box, clipped to the next hit.
D float mediumLength(float3 o,float3 d,float end,float &start){
 start=0.f;
 if(params.density<=0.f)return 0.f;
 for(int i=0;i<3;++i){
  float v=(&d.x)[i],pos=(&o.x)[i];
  float a=(&params.lower.x)[i]-pos,b=(&params.upper.x)[i]-pos;
  if(v==0.f){if(a>0.f||b<0.f)return 0.f;continue;}
  start=fmaxf(start,fminf(a/v,b/v));end=fminf(end,fmaxf(a/v,b/v));
 }
 return fmaxf(0.f,end-start);
}
D float3 direct(float3 o,const Surface &s,float3 wo,bool scatter,Rng &rng){
 float3 L=make_float3(0,0,0);
 for(int li=0;li<(params.lightCdf?2:1);li++){
  float p,dist=1.e30f;
  float3 wi,light;
  if(li)light=sampleEmitter(o,wi,dist,p,rng);
  else {wi=sampleSky(rng);light=sky(wi,p);}
  if(!(p>0.f)||(!scatter&&(dot(wi,s.ng)<=0.f||dot(wi,s.n)<=0.f)))continue;
  unsigned u=0,v=0;
  if(trace(o,wi,true,u,v,dist*(1.f-2.e-6f))!=~0u)continue;
  float q,start;
  float3 f;
  if(scatter){q=med_phase();f=make_float3(q,q,q);}
  else f=evaluate(s.n,wo,wi,s.base,s.metal,s.rough,q);
  if(!scatter)q=Guide(o).pdf(wi,q);
  float Tr=expf(-params.density*mediumLength(o,wi,dist,start));
  L=add(L,mul(mul(f,light),Tr*mis(p,q)/p));
 }
 return L;
}
D float3 path(float3 o,float3 d,Rng &rng){
 float3 L=make_float3(0,0,0),T=make_float3(1,1,1);
 bool inside=false;
 float last=0;
 for(int i=0;i<=params.depth;i++){
  unsigned u=0,v=0;
  unsigned id=trace(o,d,false,u,v);
  float3 wo=mul(d,-1.f);
  Surface s={};
  if(id!=~0u)s=surface(id,__uint_as_float(u),__uint_as_float(v),wo);
  if(params.density>0.f){
   float start;
   float length=mediumLength(o,d,id==~0u?1.e30f:dot(sub(s.p,o),d),start);
   if(length>0.f){
    MedSample m=med_sample({params.density,params.albedo},length,rng);
    if(m.scattered){
     if(i==params.depth)break;
     T=mul(T,m.weight);o=add(o,mul(d,start+m.t));
     L=add(L,mul(T,direct(o,s,wo,true,rng)));
     last=med_phase();d=med_phase_sample(rng);
     continue;
    }
   }
  }
  if(id==~0u){
    float p;float3 light=sky(d,p);
    return add(L,mul(mul(T,light),last>0.f?mis(last,p):1.f));
  }
  if(params.lightCdf){
   float weight=last>0.f?mis(last,emitterPdf(o,s.p,id)):1.f;
   L=add(L,mul(mul(T,s.emission),weight));
  }
  if(i==params.depth)break;
  if(params.glassMaterial>=0 && params.triangles[id].w==unsigned(params.glassMaterial)){
   float factor;
   d=glassDir(s.ng,wo,inside?params.ior:1.f,inside?1.f:params.ior,rng,factor);
   bool transmitted=dot(s.ng,d)<0.f;
   inside^=transmitted;
   o=offsetRay(s.p,transmitted?mul(s.ng,-1.f):s.ng);
   T=mul(T,factor);last=0.f;continue;
  }
  float3 prev=o;
  o=offsetRay(s.p,s.ng);
  float3 incident=direct(o,s,wo,false,rng);
  if(params.pilot&&last>0.f)learn(prev,d,add(incident,s.emission));
  L=add(L,mul(T,incident));
  Guide guide(o);
  d=sampleDir(s.n,wo,s.base,s.metal,s.rough,rng);
  d=guide.sample(d,rng);
  if(dot(s.ng,d)<=0.f||dot(s.n,d)<=0.f)break;
  float3 f=evaluate(s.n,wo,d,s.base,s.metal,s.rough,last);
  last=guide.pdf(d,last);
  if(!(last>0.f))break;
  T=mul(T,mul(f,1.f/last));
  if(i>=2){
   float keep=fminf(.98f,fmaxf(T.x,fmaxf(T.y,T.z)));
   if(rnd(rng)>=keep)break;
   T=mul(T,1.f/keep);
  }
 }
 return L;
}
extern "C" __global__ void __raygen__main(){
 uint3 k=optixGetLaunchIndex();
 unsigned i=k.y*params.width+k.x;
 float3 total=params.sampleStart?params.pixels[i]:make_float3(0,0,0);
 unsigned base=hash32(i^hash32(params.seed));
 for(unsigned j=params.sampleStart;j<unsigned(params.sampleStart+params.batch);j++){
  Rng rng={base,j,0};
  float3 o,d;primary(k.x,k.y,rng,o,d);
  total=add(total,path(o,d,rng));
 }
 params.pixels[i]=params.sampleStart+params.batch==params.spp?mul(total,1.f/params.spp):total;
}
