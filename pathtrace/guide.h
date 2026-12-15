// Independent pilot paths estimate directions that lead to illuminated surfaces.
// Hash collisions only affect sampling efficiency. No cached light is added.
constexpr unsigned cells=1u<<16;
D unsigned cellIndex(float3 x){
 float r=params.guideCell;
 unsigned a=hash32(__float_as_uint(floorf(x.x/r)));
 unsigned b=hash32(__float_as_uint(floorf(x.y/r)));
 unsigned c=hash32(__float_as_uint(floorf(x.z/r)));
 return (a ^ (b*31u) ^ (c*997u))&(cells-1u);
}
D int octant(float3 v){return (v.x<0.f)+2*(v.y<0.f)+4*(v.z<0.f);}
D float* histogram(float3 x){return params.guide+cellIndex(x)*8;}
D void learn(float3 x,float3 w,float3 Li){
 float y=dot(Li,make_float3(.2126f,.7152f,.0722f));
 if(isfinite(y)&&y>0.f)atomicAdd(histogram(x)+octant(w),sqrtf(y));
}
struct Guide {
 float *bins;
 float total;
 D Guide(float3 x):bins(nullptr),total(0.f){
  if(params.guide&&!params.pilot){
   bins=histogram(x);
   for(int j=0;j<8;j++)total+=bins[j];
  }
 }
 D float pdf(float3 wi,float orig) const{
  if(!(total>0.f))return orig;
  return .8f*orig+.2f*(2.f/PI)*bins[octant(wi)]/total;
 }
 D float3 sample(float3 w,Rng &rng) const{
  if(!(total>0.f)||rnd(rng)>=.2f)return w;
  float u=total*rnd(rng);
  int j=0;
  while(j<7 && u>=bins[j]){u-=bins[j];++j;}
  float3 v=med_phase_sample(rng);
  return make_float3((j&1)?-fabsf(v.x):fabsf(v.x),(j&2)?-fabsf(v.y):fabsf(v.y),(j&4)?-fabsf(v.z):fabsf(v.z));
 }
};
