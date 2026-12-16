// PASS2. A = forced velocity (colliders already stamped) -> E = (divergence, solid, strain^2, spin); P = 0.
bool insideCollider(vec2 w){
 for(int k=0;k<nc;k++){
  vec4 c=p[8+4*nv+2*k];
  vec2 d=w-c.xy;
  if(dot(d,d)<c.z*c.z)return true;
 }
 return false;
}
void main(){
 ivec2 i=ivec2(gl_GlobalInvocationID.xy);
 if(any(greaterThanEqual(i,ivec2(N))))return;
 float h=sizeM/float(N);
 vec2 l=A[index2(i-ivec2(1,0),N)].xy,r=A[index2(i+ivec2(1,0),N)].xy;
 vec2 d=A[index2(i-ivec2(0,1),N)].xy,u=A[index2(i+ivec2(0,1),N)].xy;
 vec2 ddx=(r-l)*(.5/h),ddz=(u-d)*(.5/h);
 float shear=ddx.y+ddz.x,stretch=ddx.x-ddz.y;
 float solid=insideCollider(win+(vec2(i)+.5)*h)?1.:0.;
 int id=i.y*N+i.x;
 // uplift.rs needs the full strain^2 (shear and stretch): zero under rigid rotation.
 E[id]=vec4(ddx.x+ddz.y,solid,shear*shear+stretch*stretch,ddx.y-ddz.x);
 P[id]=0.;
}
