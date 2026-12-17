// 1-3 fused Jacobi iterations. Each 16x16 group loads one cell per thread and
// writes the central 10x10 tile, so dispatch (N+9)/10 groups per axis.
uniform int parity; // read half of P; the other half is written
uniform int count; // sweeps remaining, including this dispatch
const int AIR=0,SOLID=1,OUTSIDE=2;
shared float tileP[2][256];
shared float tileRhs[256];
shared int tileKind[256];

float neighbour(int src,int k,float here){return tileKind[k]==SOLID?here:tileP[src][k];}

void main(){
 ivec2 l=ivec2(gl_LocalInvocationID.xy);
 ivec2 g=ivec2(gl_WorkGroupID.xy)*10-3+l;
 int k=int(gl_LocalInvocationIndex),n=N,cell=g.y*n+g.x;
 float h=sizeM/float(n);
 bool inside=all(greaterThanEqual(g,ivec2(0)))&&all(lessThan(g,ivec2(n)));

 int kind=OUTSIDE;
 float value=0.,rhs=0.;
 if(inside){
  vec4 d=A[cell];
  kind=d.y>.5?SOLID:AIR;
  rhs=d.x*h*h;
  if(kind==AIR)value=P[parity*n*n+cell];
 }
 tileKind[k]=kind;
 tileRhs[k]=rhs;
 // Both copies start at the fixed value, so solid and outside cells stay 0.
 tileP[0][k]=value;
 tileP[1][k]=value;

 int rounds=clamp(count,1,3);
 for(int r=1;r<=rounds;r++){
  memoryBarrierShared();barrier();
  // The valid region shrinks by one cell per iteration and always covers 3..12.
  if(kind==AIR&&all(greaterThanEqual(l,ivec2(r)))&&all(lessThan(l,ivec2(16-r)))){
   int src=(r-1)&1;
   float here=tileP[src][k];
   value=.25*(neighbour(src,k-1,here)+neighbour(src,k+1,here)
    +neighbour(src,k-16,here)+neighbour(src,k+16,here)-tileRhs[k]);
   if(count==jacobi&&r==1)value=.5*(here+value);
   if(isnan(value)||isinf(value))value=0.;
   tileP[r&1][k]=value;
  }
 }

 if(inside&&all(greaterThanEqual(l,ivec2(3)))&&all(lessThan(l,ivec2(13))))
  P[(1-parity)*n*n+cell]=value;
}
