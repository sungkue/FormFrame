#pragma once
// Lat-long environment, importance sampled. Include after `params`, PI, D, rnd and the float3 helpers.
// Blender direction b = (wi.x, -wi.z, wi.y); u = .5 - atan2(b.y, b.x) / 2pi, v = acos(b.z) / pi from the top.

#define SKY_UNIFORM .05f // share of samples spread over the whole sphere, so zero-mass bins stay reachable

D float3 skyTexel(int x,int y){
 x=(x+params.ew)%params.ew;
 y=y<0?0:(y>=params.eh?params.eh-1:y);
 return params.env[y*params.ew+x];
}

D float3 sky(float3 wi,float &pdf){
 const int w=params.ew,h=params.eh;
 const float u=.5f-atan2f(-wi.z,wi.x)/(2.f*PI);
 const float v=acosf(fminf(1.f,fmaxf(-1.f,wi.y)))/PI;

 // Nearest bin: probability mass over the bin's solid angle.
 const int bx=min(max(int(u*w),0),w-1),by=min(int(v*h),h-1),i=by*w+bx;
 const float mass=params.cdf[i]-(i?params.cdf[i-1]:0.f);
 // cos(t0)-cos(t1) in product form: the plain difference loses precision at the poles.
 const float solid=(2.f*PI/w)*2.f*sinf((by+.5f)*PI/h)*sinf(.5f*PI/h);
 pdf=(1.f-SKY_UNIFORM)*mass/solid+SKY_UNIFORM/(4.f*PI);

 // Bilinear radiance: texel centers at +.5, u wraps, v clamps.
 const float fx=u*w-.5f,fy=v*h-.5f;
 const int x=int(floorf(fx)),y=int(floorf(fy));
 const float tx=fx-x,ty=fy-y;
 const float3 top=add(mul(skyTexel(x,y),1.f-tx),mul(skyTexel(x+1,y),tx));
 const float3 bottom=add(mul(skyTexel(x,y+1),1.f-tx),mul(skyTexel(x+1,y+1),tx));
 return add(mul(top,1.f-ty),mul(bottom,ty));
}

// Returns wi only; call sky(wi,pdf) for its radiance and pdf.
D float3 sampleSky(Rng &rng){
 float cosT,phi;
 if(rnd(rng)<SKY_UNIFORM){
  cosT=1.f-2.f*rnd(rng);
  phi=2.f*PI*rnd(rng);
 }else{
  // First bin whose inclusive CDF exceeds r.
  const float r=rnd(rng);
  int lo=0;
  if(params.inverse)lo=params.inverse[int(r*16777216.f)];
  else {
   int hi=params.ew*params.eh-1;
   while(lo<hi){
    const int mid=lo+(hi-lo)/2;
    if(params.cdf[mid]>r) hi=mid; else lo=mid+1;
   }
  }
  const int x=lo%params.ew,y=lo/params.ew;
  const float c0=cosf(y*PI/params.eh),c1=cosf((y+1)*PI/params.eh);
  cosT=c0+(c1-c0)*rnd(rng); // uniform in cos = uniform in solid angle
  phi=(.5f-(x+rnd(rng))/params.ew)*2.f*PI;
 }
 const float sinT=sqrtf(fmaxf(0.f,1.f-cosT*cosT));
 return make_float3(sinT*cosf(phi),cosT,-sinT*sinf(phi));
}
