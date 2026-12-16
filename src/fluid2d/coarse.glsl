// Pressure seed from projection.rs. A = div.glsl output E. Dispatch exactly (1,1,1), after div, before Jacobi.
// Partition every axis into sixteen nonempty intervals, including any remainder.
const int M=16;
const float OMEGA=2./(1.+sin(3.14159265/float(M+1)));
shared float gx[M*M],gz[M*M],diag[M*M],coarse[M*M];
void sync(){memoryBarrierShared();barrier();}
bool open(ivec2 i){return A[i.y*N+i.x].y<.5;}
void main(){
 ivec2 q=ivec2(gl_LocalInvocationID.xy);
 int id=q.y*M+q.x;
 ivec2 start=q*N/M,end=(q+1)*N/M,b=end-start;
 // Neighbour widths define the distance between coarse cell centres.
 ivec2 prev=start-max(q-1,ivec2(0))*N/M,next=min(q+2,ivec2(M))*N/M-end;
 if(q.x==0)prev.x=b.x; if(q.y==0)prev.y=b.y;
 if(q.x==M-1)next.x=b.x; if(q.y==M-1)next.y=b.y;
 vec2 invNext=2./vec2(b+next),invPrev=2./vec2(b+prev);
 bool regular=N%M==0;
 float h=sizeM/float(N),rhs=0.,kx=0.,kz=0.,own=0.;
 // Finite volumes: sum div*h^2 per block, conductance over open faces only.
 for(int y=0;y<b.y;y++)for(int x=0;x<b.x;x++){
  ivec2 i=start+ivec2(x,y);
  vec4 a=A[i.y*N+i.x];
  if(a.y>.5)continue;
  rhs+=a.x*h*h;
  // The fine solver holds p = 0 one cell outside the window.
  int ex=int(i.x==0 || i.x==N-1),ez=int(i.y==0 || i.y==N-1);
  own+=regular ? float(ex+ez)*2./float(b.x+1)
               : float(ex)*2./float(b.x+1)+float(ez)*2./float(b.y+1);
  if(x==b.x-1&&i.x<N-1&&open(i+ivec2(1,0)))kx+=invNext.x;
  if(y==b.y-1&&i.y<N-1&&open(i+ivec2(0,1)))kz+=invNext.y;
 }
 gx[id]=kx;gz[id]=kz;coarse[id]=0.;
 sync();
 float kl=q.x>0?gx[id-1]:0.,kd=q.y>0?gz[id-M]:0.;
 own+=kx+kz+kl+kd;
 diag[id]=own;
 // Red-black order keeps SOR free of races; each colour reads only the other one.
 for(int s=0;s<4*M;s++){
  sync();
  if(((q.x+q.y+s)&1)==0&&own>0.){
   float v=-rhs;
   if(q.x>0)v+=kl*coarse[id-1];
   if(q.x<M-1)v+=kx*coarse[id+1];
   if(q.y>0)v+=kd*coarse[id-M];
   if(q.y<M-1)v+=kz*coarse[id+M];
   coarse[id]+=OMEGA*(v/own-coarse[id]);
  }
 }
 sync();
 // Bilinear prolongation. Solid blocks are skipped; the ghost puts p = 0 at cell -1 and N.
 vec2 ghost=vec2(1-b)/vec2(1+b);
 for(int y=0;y<b.y;y++)for(int x=0;x<b.x;x++){
  ivec2 i=start+ivec2(x,y);
  vec2 delta=vec2(ivec2(x,y))+.5-.5*vec2(b);
  vec2 t=regular ? (vec2(i)+.5)/float(b.x)-.5
                 : vec2(q)+delta*mix(invPrev,invNext,greaterThanEqual(delta,vec2(0)));
  vec2 f=fract(t);
  ivec2 base=ivec2(floor(t));
  float sum=0.,weight=0.;
  for(int k=0;k<4;k++){
   ivec2 o=ivec2(k&1,k>>1),j=base+o,e=clamp(j,ivec2(0),ivec2(M-1));
   int n=e.y*M+e.x;
   if(diag[n]<=0.)continue;
   vec2 w=mix(1.-f,f,vec2(o));
   float sgn=(e.x==j.x?1.:ghost.x)*(e.y==j.y?1.:ghost.y);
   sum+=w.x*w.y*sgn*coarse[n];
   weight+=w.x*w.y;
  }
  P[i.y*N+i.x]=weight>0.?sum/weight:0.;
 }
}
