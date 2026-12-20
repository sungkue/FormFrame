#pragma once

struct Surface {float3 p,ng,n,base,emission,spec; float metal,rough,thin,eps;};

// A hit names a global triangle and, on RTX, the instance that placed it.
#ifdef __METAL_VERSION__
typedef unsigned HitId; // The Mac host rejects instanced scenes.
D float3 toWorld(HitId,float3 p){return p;}
#else
struct HitId {
 unsigned primitive,instance;
 D operator unsigned() const{return primitive;}
};
D float3 linear(const Transform &m,float3 v){
 return add(mul(m.x,v.x),add(mul(m.y,v.y),mul(m.z,v.z)));
}
D float3 toWorld(HitId id,float3 p){
 if(!params.transforms)return p;
 const Transform &m=params.transforms[id.instance];
 return add(linear(m,p),m.t);
}
#endif

D bool validSide(const Surface &s,float3 wi){
 float ng=dot(s.ng,wi),ns=dot(s.n,wi);
 return (ng>0.f&&ns>0.f)||(s.thin>0.f&&ng<0.f&&ns<0.f);
}

D float3 surf_lerp(float3 a,float3 b,float3 c,float u,float v) {
 return add(mul(a,1.f-u-v),add(mul(b,u),mul(c,v)));
}

D float3 sampleEmissive(const Mat &m, float tu, float tv) {
 float3 e = m.emission;
 if (m.mrMap < -1) {
  int emissiveMap = (-(m.mrMap + 2)) >> 15;
  float4 t = tex2D<float4>(params.textures[emissiveMap],tu,tv);
  e = mul(e, make_float3(t.x, t.y, t.z));
 }
 return e;
}

// wo points from the hit toward the viewer. Returned ng and n both face wo.
D Surface surface(HitId id,float u,float v,float3 wo) {
 const uint4 tri=params.triangles[id]; // xyz = vertex indices, w = material
 const Vertex &a=params.vertices[tri.x], &b=params.vertices[tri.y], &c=params.vertices[tri.z];
 const Mat &m=params.materials[tri.w];
 const float w=1.f-u-v;
 const float tu=w*a.uv.x+u*b.uv.x+v*c.uv.x;
 const float tv=w*a.uv.y+u*b.uv.y+v*c.uv.y;
 float3 e1=sub(b.p,a.p), e2=sub(c.p,a.p);
 float3 ni=surf_lerp(a.n,b.n,c.n,u,v);

 Surface s;
 s.p=toWorld(id,surf_lerp(a.p,b.p,c.p,u,v));
 s.eps=0.f;
#ifndef __METAL_VERSION__
 if(params.transforms){
  const Transform &world=params.transforms[id.instance];
  e1=linear(world,e1);e2=linear(world,e2);
  // Inverse transpose. Dividing by the signed determinant keeps mirrored normals outward.
  const Transform cofactor={cross(world.y,world.z),cross(world.z,world.x),cross(world.x,world.y)};
  ni=mul(linear(cofactor,ni),1.f/dot(world.x,cofactor.x));
  // Traversal maps rays back to object space, so rounding follows the largest
  // coordinate and translation even on an axis where the hit itself is near zero.
  s.eps=(sqrtf(dot(s.p,s.p))+sqrtf(dot(world.t,world.t)))*(1.f/524288.f);
 }
#endif
 s.emission=sampleEmissive(m,tu,tv);
 s.metal=m.metallic;
 s.rough=m.roughness;
 s.base=mul(m.base,surf_lerp(a.color,b.color,c.color,u,v));
 int baseMap=m.baseMap;
 s.spec=make_float3(1.f,1.f,1.f);
 if(baseMap<-1){
  int packed=-(baseMap+2);
  baseMap=(packed&0x3ff)-1;
  s.spec=make_float3(((packed>>10)&127)*(1.f/64.f),
                     ((packed>>17)&127)*(1.f/64.f),
                     ((packed>>24)&127)*(1.f/64.f));
 }
 if(baseMap>=0) {
  const float4 t=tex2D<float4>(params.textures[baseMap],tu,tv);
  s.base=mul(s.base,make_float3(t.x,t.y,t.z));
 }
 int rawMr=m.mrMap, mrMap=rawMr<-1?((-(rawMr+2))&0x7fff)-1:rawMr;
 if(mrMap>=0) {
  const float4 t=tex2D<float4>(params.textures[mrMap],tu,tv);
  s.rough*=t.y;
  s.metal*=t.z;
 }

 s.ng=norm(cross(e1,e2));
 const float3 ns=dot(ni,ni)>1e-12f ? norm(ni) : s.ng;
 s.n=ns;

 // Photoreal export packs the thin-sheet fraction in negative normal map slots.
 int normalMap=m.normalMap;
 s.thin=0.f;
 if(normalMap<-1){
  int packed=-(normalMap+2);
  normalMap=packed/256-1;
  if(s.metal<1.f)s.thin=(packed&255)/255.f;
 }
 if(normalMap>=0) {
  const float du1=b.uv.x-a.uv.x, dv1=b.uv.y-a.uv.y;
  const float du2=c.uv.x-a.uv.x, dv2=c.uv.y-a.uv.y;
  const float det=du1*dv2-du2*dv1;
  if(fabsf(det)>1e-20f) {
   // Dividing by the signed det keeps dP/du and dP/dv correct on mirrored UVs.
   const float3 dpdu=mul(sub(mul(e1,dv2),mul(e2,dv1)),1.f/det);
   const float3 dpdv=mul(sub(mul(e2,du1),mul(e1,du2)),1.f/det);
   const float3 tp=sub(dpdu,mul(ns,dot(ns,dpdu)));
   if(dot(tp,tp)>1e-20f) {
    const float3 tg=norm(tp);
    float3 bt=cross(ns,tg);
    // glTF: V runs down the image while green points up, so the bitangent is -dP/dv.
    if(dot(bt,dpdv)>0.f) bt=mul(bt,-1.f);
    const float4 t=tex2D<float4>(params.textures[normalMap],tu,tv);
    const float x=(2.f*t.x-1.f)*m.normalScale, y=(2.f*t.y-1.f)*m.normalScale, z=2.f*t.z-1.f;
    const float3 np=add(add(mul(tg,x),mul(bt,y)),mul(ns,z));
    if(dot(np,np)>1e-12f) s.n=norm(np);
   }
  }
 }

 // Flip after perturbing, so back faces see the same relief inverted.
 if(dot(s.ng,wo)<0.f) s.ng=mul(s.ng,-1.f);
 if(dot(ns,s.ng)<0.f) s.n=mul(s.n,-1.f);
 // Interpolated or mapped normals can still face away at grazing angles; lift them just above the horizon.
 const float nv=dot(s.n,wo);
 if(nv<1e-3f) s.n=norm(add(s.n,mul(wo,1e-3f-nv)));
 return s;
}
