#pragma once
// Include after D, rnd and the float3 helpers are defined.

// Samples a smooth dielectric boundary. n and wo are unit length; wo points away from the surface.
// etaI is the index on wo's side, etaT the index on the other side; n may face either way.
// Returns the unit direction to trace next. weight = f*|cos|/pdf for radiance (camera paths).
D float3 glassDir(float3 n,float3 wo,float etaI,float etaT,Rng &rng,float &weight){
 float cosI=dot(n,wo);
 if(cosI<0.f){n=mul(n,-1.f);cosI=-cosI;}
 cosI=fminf(cosI,1.f);
 const float eta=etaI/etaT;
 const float sin2T=eta*eta*(1.f-cosI)*(1.f+cosI);
 float F=1.f,cosT=0.f; // defaults are total internal reflection
 if(sin2T<1.f){
  cosT=sqrtf(1.f-sin2T);
  const float rs=(etaI*cosI-etaT*cosT)/(etaI*cosI+etaT*cosT);
  const float rp=(etaT*cosI-etaI*cosT)/(etaT*cosI+etaI*cosT);
  F=.5f*(rs*rs+rp*rp);
 }
 // Picking a lobe with probability F cancels the Fresnel term in both weights.
 if(rnd(rng)<F){
  weight=1.f;
  return norm(sub(mul(n,2.f*cosI),wo));
 }
 weight=eta*eta; // radiance scales by (etaI/etaT)^2 across the boundary
 return norm(sub(mul(n,eta*cosI-cosT),mul(wo,eta)));
}
