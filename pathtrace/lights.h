#pragma once

// Two-sided constant triangle emission. The CDF stores selection mass, not solid-angle density.
D float emitterPdf(float3 p,float3 hit,unsigned id){
 if(!params.lightCdf || id>=params.nTriangles)return 0.f;
 const float mass=params.lightCdf[id]-(id?params.lightCdf[id-1]:0.f);
 if(!(mass>0.f))return 0.f;
 const uint4 t=params.triangles[id];
 const float3 a=params.vertices[t.x].p;
 const float3 area2=cross(sub(params.vertices[t.y].p,a),sub(params.vertices[t.z].p,a));
 const float3 d=sub(hit,p);
 const float d2=dot(d,d);
 const float projected=fabsf(dot(area2,d));
 if(!(projected>0.f && d2>0.f))return 0.f;
 const float pdf=(2.f*mass*d2/projected)*sqrtf(d2);
 return isfinite(pdf)?pdf:0.f;
}

D float3 sampleEmitter(float3 p,float3 &wi,float &dist,float &pdf,Rng &rng){
 const float3 black=make_float3(0,0,0);
 wi=black;dist=pdf=0.f;
 if(!params.lightCdf || !params.nTriangles)return black;
 const float r=rnd(rng);
 unsigned lo=0,hi=params.nTriangles;
 while(lo<hi){
  unsigned m=lo+(hi-lo)/2;
  if(params.lightCdf[m]>r)hi=m;else lo=m+1;
 }
 if(lo==params.nTriangles)return black;
 const uint4 t=params.triangles[lo];
 const float3 a=params.vertices[t.x].p;
 const float s=sqrtf(rnd(rng)),v=s*rnd(rng);
 const float3 hit=add(a,add(mul(sub(params.vertices[t.y].p,a),s-v),mul(sub(params.vertices[t.z].p,a),v)));
 pdf=emitterPdf(p,hit,lo);
 if(!(pdf>0.f))return black;
 const float3 d=sub(hit,p);
 dist=sqrtf(dot(d,d));
 wi=mul(d,1.f/dist);
 return params.materials[t.w].emission;
}
