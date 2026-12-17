// PASS2. A = forced velocity (colliders already stamped) -> E = (divergence, solid, strain^2, spin); P = 0.
void main(){
 ivec2 i=ivec2(gl_GlobalInvocationID.xy);
 if(any(greaterThanEqual(i,ivec2(N))))return;
 float h=sizeM/float(N);
 int id=i.y*N+i.x;
 vec4 a=A[id],r=A[index2(i+ivec2(1,0),N)],u=A[index2(i+ivec2(0,1),N)];
 vec2 l=A[index2(i-ivec2(1,0),N)].xy,d=A[index2(i-ivec2(0,1),N)].xy;
 vec2 ddx=(r.xy-l)*(.5/h),ddz=(u.xy-d)*(.5/h);
 float shear=ddx.y+ddz.x,stretch=ddx.x-ddz.y;
 // Backward divergence of positive faces. Solid faces carry body motion.
 float vx=r.w>.5?r.x:a.x,vz=u.w>.5?u.y:a.y;
 float div=((i.x==0?0.:vx-l.x)+(i.y==0?0.:vz-d.y))/h;
 // uplift.rs needs the full strain^2 (shear and stretch): zero under rigid rotation.
 E[id]=vec4(a.w>.5?0.:div,a.w,shear*shear+stretch*stretch,ddx.y-ddz.x);
 P[id]=0.;
}
