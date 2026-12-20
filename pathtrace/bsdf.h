#pragma once
// glTF metallic-roughness: Lambert + GGX (height-correlated Smith), one-sample mixture.
// n, wo, wi are unit and point away from the surface. D is a macro: never use it as a name here.



D float2 bsdfMix(float2 a,float2 b,float w){
 return make_float2(a.x+w*(b.x-a.x),a.y+w*(b.y-a.y));
}
D float2 bsdfEnergy(int row,float f,float mu){
 float u=E_RES*sqrtf(fminf(mu,1.f));
 int col=min(E_RES-1,int(u));
 return bsdfMix(bsdfMix(params.energy[row][col],params.energy[row][col+1],u-col),
                bsdfMix(params.energy[row+1][col],params.energy[row+1][col+1],u-col),f);
}
// Kulla-Conty repeated microfacet reflections, Schlick cosine-weighted average.
D float bsdfMS(float f0,float avg){
 float f=f0+(1.f-f0)/21.f;
 return f*f*avg/(1.f-f*(1.f-avg));
}
D float bsdfAlpha(float rough){
 return fmaxf(rough*rough,1e-3f); // shortcut: roughness 0 is a very sharp lobe, add a delta lobe if true mirrors are needed
}
D float3 bsdfF0(float3 base,float metal,float3 spec){
 float3 dielectric=mul(make_float3(.04f,.04f,.04f),spec);
 return add(mul(dielectric,1.f-metal),mul(base,metal));
}
D float3 bsdfFresnel(float3 f0,float c){
 float x=fmaxf(0.f,1.f-c),x2=x*x,w=x2*x2*x;
 return add(mul(f0,1.f-w),make_float3(w,w,w));
}
D float3 bsdfFresnel90(float3 f0,float f90,float c){
 float x=fmaxf(0.f,1.f-c),x2=x*x,w=x2*x2*x;
 return add(mul(f0,1.f-w),make_float3(w*f90,w*f90,w*f90));
}
// Single source of the lobe probability, so sampleDir and evaluate cannot disagree.
D float bsdfSpecProb(float NV,float3 base,float metal,float3 spec){
 float sMax=fminf(1.f,fmaxf(spec.x,fmaxf(spec.y,spec.z)));
 float f90=metal+(1.f-metal)*sMax;
 float3 F=bsdfFresnel90(bsdfF0(base,metal,spec),f90,NV);
 float s=F.x+F.y+F.z;
 float d=(1.f-metal)*(base.x*(1.f-F.x)+base.y*(1.f-F.y)+base.z*(1.f-F.z));
 if(s<=0.f&&d>0.f)return 0.f;
 return fminf(.95f,fmaxf(.25f,s/fmaxf(s+d,1e-6f))); // both lobes need support, including rough metals
}
D float3 bsdfToWorld(float3 n,float3 l){
 float s=copysignf(1.f,n.z),a=-1.f/(s+n.z),b=n.x*n.y*a;
 float3 t=make_float3(1.f+s*n.x*n.x*a,s*b,-s*n.x);
 float3 u=make_float3(b,s+n.y*n.y*a,-n.y);
 return add(add(mul(t,l.x),mul(u,l.y)),mul(n,l.z));
}
D float3 bsdfToLocal(float3 n,float3 w){
 float s=copysignf(1.f,n.z),a=-1.f/(s+n.z),b=n.x*n.y*a;
 float3 t=make_float3(1.f+s*n.x*n.x*a,s*b,-s*n.x);
 float3 u=make_float3(b,s+n.y*n.y*a,-n.y);
 return make_float3(dot(w,t),dot(w,u),dot(w,n));
}

// Returns BSDF * NdotL; pdf is the solid-angle density of sampleDir.
D float3 evaluate(float3 n,float3 wo,float3 wi,float3 base,float metal,float rough,float thin,float3 specFactor,float &pdf){
 pdf=0.f;
 float NV=dot(n,wo),NL=dot(n,wi);
 bool back=NL<0.f&&thin>0.f;
 if(back)NL=-NL;
 if(!(NV>0.f&&NL>0.f)) return make_float3(0.f,0.f,0.f); // negated form also rejects NaN
 float rowF=rough*E_RES;
 int row=min(E_RES-1,int(rowF));
 float f=rowF-row;
 float2 v=bsdfEnergy(row,f,NV),l=bsdfEnergy(row,f,NL);
 float2 avg=bsdfMix(params.energy[row][E_RES+1],params.energy[row+1][E_RES+1],f);
 // A rough metal and a diffuse substrate under a dielectric coat are separate
 // materials. Interpolate the full responses, not the nonlinear MS coefficients.
 float sMax=fminf(1.f,fmaxf(specFactor.x,fmaxf(specFactor.y,specFactor.z)));
 float avgSpec=fminf(1.f,(specFactor.x+specFactor.y+specFactor.z)*(1.f/3.f));
 float gain=sMax>0.f?sMax*bsdfMS(.04f*avgSpec,avg.x):0.f;
 // The substrate receives the energy left after single and multiple reflection.
 // Normalizing escape by its hemispherical mean closes the white furnace.
 float tv=1.f-sMax*v.y-gain*(1.f-v.x),tl=1.f-sMax*l.y-gain*(1.f-l.x);
 float ta=1.f-sMax*avg.y-gain*(1.f-avg.x);
 float3 diff=mul(base,(1.f-metal)*tv*tl/ta*NL/PI);

 float p=bsdfSpecProb(NV,base,metal,specFactor);
 // Split substrate energy between hemispheres. GGX stays on the incident side.
 float share=back?thin:1.f-thin;
 diff=mul(diff,share);
 pdf=(1.f-p)*NL/PI*share;
 if(back)return diff;
 float3 h=norm(add(wo,wi)),nxh=cross(n,h);
 float NH=dot(n,h),a=bsdfAlpha(rough),a2=a*a;
 float q=a2*NH*NH+dot(nxh,nxh); // |n x h|^2 instead of 1-NH^2 keeps precision at low roughness
 float ndf=a2/(PI*q*q);
 float sV=sqrtf(a2+(1.f-a2)*NV*NV),sL=sqrtf(a2+(1.f-a2)*NL*NL);

 float3 f0=bsdfF0(base,metal,specFactor);
 float f90=metal+(1.f-metal)*sMax;
 float3 spec=mul(bsdfFresnel90(f0,f90,dot(wo,h)),ndf*.5f*NL/(NL*sV+NV*sL));
 float3 metalGain=make_float3(bsdfMS(base.x,avg.x),bsdfMS(base.y,avg.x),bsdfMS(base.z,avg.x));
 float3 msGain=add(mul(metalGain,metal),mul(make_float3(gain,gain,gain),1.f-metal));
 if(avg.x<1.f)
  spec=add(spec,mul(msGain,(1.f-v.x)*(1.f-l.x)/(1.f-avg.x)*NL/PI));
 pdf+=p*ndf*.5f/(NV+sV); // VNDF: G1(V)*ndf/(4 NV), simplified
 return add(spec,diff);
}

// Reuse the mixture sample to select the diffuse hemisphere.
D float3 sampleDir(float3 n,float3 wo,float3 base,float metal,float rough,float thin,float3 specFactor,Rng &rng){
 float pick=rnd(rng),u1=rnd(rng),u2=rnd(rng);
 float phi=2.f*PI*u1,c=cosf(phi),s=sinf(phi);
 float p=bsdfSpecProb(dot(n,wo),base,metal,specFactor);
 if(pick>=p){
  float side=pick-p<(1.f-p)*thin?-1.f:1.f;
  float r=sqrtf(u2);
  return norm(bsdfToWorld(n,make_float3(r*c,r*s,side*sqrtf(1.f-u2))));
 }
 // GGX VNDF by spherical caps (Dupuy & Benyoub 2023).
 float a=bsdfAlpha(rough);
 float3 v=bsdfToLocal(n,wo),vs=norm(make_float3(a*v.x,a*v.y,v.z));
 float z=(1.f-u2)*(1.f+vs.z)-vs.z,r=sqrtf(fmaxf(0.f,1.f-z*z));
 float3 m=add(make_float3(r*c,r*s,z),vs);
 float3 h=bsdfToWorld(n,norm(make_float3(a*m.x,a*m.y,m.z)));
 float3 wi=norm(sub(mul(h,2.f*dot(wo,h)),wo));
 // A rejected VNDF reflection must never be counted as diffuse transmission.
 return dot(n,wi)>0.f?wi:make_float3(0.f,0.f,0.f);
}
