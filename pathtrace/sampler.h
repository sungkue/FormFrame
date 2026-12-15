#include "directions.h"
struct Rng {unsigned key,sample,dimension;};
// Triangular scramble in reversed bit order. Odd multiply and low-to-high
// xor preserve the prefix stratification of each Sobol dimension.
D float rnd(Rng &g){
 unsigned dim=g.dimension++;
 unsigned bits=hash32(g.key+0x9e3779b9u*dim);
 if(dim<64){
  unsigned n=g.sample;
  unsigned point=params.sobol[n&63][dim]^params.sobol[64+((n>>6)&63)][dim];
  n&=~4095u;
  while(n){
   int i=__ffs(n)-1;point^=directions[dim][i];n&=n-1;
  }
  unsigned x=__brev(point);
  x^=x*0x3d20adeau;
  x+=bits;
  x*=(hash32(bits^0x3e8911adu)|1u);
  x^=x*0x05526c56u;
  x^=x*0x53a22864u;
  bits=__brev(x);
 }else bits=hash32(bits^g.sample);
 return float(bits>>8)*5.9604644775390625e-8f;
}
