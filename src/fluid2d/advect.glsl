// PASS 1. A = previous (vx,vz,w,-), B = previous (0,psi1,psi2,psi3). E = forced velocity, F = moved psi.
const vec3 LAYER=vec3(.55,1.,1.35); // band speed relative to the solved layer
const float ENTRAIN=4.; // 1/s, reach.rs RATE
const int T=20; // 16x16 tile plus the 2-cell halo that confinement reads
shared vec4 moved[T*T];
shared float spin[T*T];

float hash(vec2 q){
 vec3 a=fract(q.xyx*vec3(.1031,.1030,.0973));
 a+=dot(a,a.yzx+33.33);
 return fract((a.x+a.y)*a.z);
}
float noise(vec2 q){
 vec2 i=floor(q),f=fract(q);f=f*f*(3.-2.*f);
 return mix(mix(hash(i),hash(i+vec2(1,0)),f.x),mix(hash(i+vec2(0,1)),hash(i+1.),f.x),f.y);
}
vec2 eddy(vec2 q){
 const vec2 e=vec2(.2,0);
 return vec2(noise(q+e.yx)-noise(q-e.yx),noise(q-e.xy)-noise(q+e.xy))*2.5;
}
vec2 limited(vec2 v){return v*min(1.,wind.w/max(1.e-6,length(v)));}
vec4 cubicWeights(float t){
 float a=-.5*t*(1.-t)*(1.-t),b=-.5*t*t*(1.-t);
 return vec4(a,1.-t-2.*a+b,t+a-2.*b,b);
}
// Catmull-Rom bounded by the four nearest texels. Still air outside the previous window.
vec4 trace(bool usePsi,vec2 t){
 if(!(all(greaterThanEqual(t,vec2(-.5)))&&all(lessThanEqual(t,vec2(float(N)-.5)))))return vec4(0);
 t=clamp(t,vec2(0),vec2(float(N-1)));
 ivec2 o=ivec2(floor(t));
 vec2 f=t-vec2(o);
 vec4 wx=cubicWeights(f.x),wy=cubicWeights(f.y),sum=vec4(0),lo=vec4(1.e30),hi=vec4(-1.e30);
 for(int y=0;y<4;y++)for(int x=0;x<4;x++){
  int k=index2(o+ivec2(x-1,y-1),N);
  vec4 c=usePsi?B[k]:A[k];
  sum+=c*wx[x]*wy[y];
  if((x==1||x==2)&&(y==1||y==2)){lo=min(lo,c);hi=max(hi,c);}
 }
 return clamp(sum,lo,hi);
}
// Previous-window cell under current cell q. The origin is snapped, so the shift is whole cells.
ivec2 previous(ivec2 q){return q+ivec2(round(shiftM*float(N)/sizeM));}
vec2 carrier(ivec2 s){
 bool inside=all(greaterThanEqual(s,ivec2(0)))&&all(lessThan(s,ivec2(N)));
 return inside?A[index2(s,N)].xy:vec2(0);
}
int tile(ivec2 q){
 ivec2 j=clamp(clamp(q,ivec2(0),ivec2(N-1))-ivec2(gl_WorkGroupID.xy)*16+2,ivec2(0),ivec2(T-1));
 return j.y*T+j.x;
}
bool solidAt(vec2 x,out vec2 v){
 for(int k=0;k<nc;k++){
  vec4 c=p[8+4*nv+2*k];
  vec2 d=x-c.xy;
  if(dot(d,d)<c.z*c.z){v=p[9+4*nv+2*k].xy;return true;}
 }
 v=vec2(0);
 return false;
}
// Every vent acts on the same incoming velocity. Weights in [0,1] blend, others are impulses.
vec2 ventForce(vec2 v,vec2 x){
 if(nv==0)return v;
 float gust=.6+.8*noise(x*8.),weight=0.,blend=0.;
 vec2 dv=vec2(0),extra=vec2(0);
 for(int k=0;k<nv;k++){
  vec4 ends=p[8+4*k],drive=p[9+4*k];
  float r=p[10+4*k].x;
  vec2 ab=ends.zw-ends.xy,d=x-ends.xy;
  d-=ab*clamp(dot(d,ab)/max(1.e-6,dot(ab,ab)),0.,1.);
  float w=drive.z*exp(-dot(d,d)/max(1.e-6,r*r));
  if(w>0.&&w<1.&&drive.w!=1.)w=1.-pow(1.-w,drive.w);
  vec2 dw=(drive.xy*gust-v)*w;
  if(w>=0.&&w<=1.){dv+=dw;weight+=w;blend+=(1.-blend)*w;}
  else extra+=dw;
 }
 if(weight>0.)v+=dv*(blend/weight);
 return v+extra;
}
// reach.rs: moving limbs push air out ahead and draw it in behind, along the swept path.
vec2 entrain(vec2 v,vec2 x,float h){
 if(dt<=0.)return v;
 for(int k=0;k<nc;k++){
  vec4 c=p[8+4*nv+2*k];
  vec2 u=p[9+4*nv+2*k].xy;
  float speed2=dot(u,u);
  if(speed2<=1.e-6)continue;
  vec2 d=x-(c.xy-u*dt);
  d-=u*dt*clamp(dot(d,u)/(speed2*dt),0.,1.);
  float q=1.-max(0.,length(d)-c.z)/max(c.z,2.*h);
  if(q<=0.)continue;
  vec2 n=x-c.xy;
  n/=max(1.e-6,length(n));
  float want=dot(u,n),lack=want-dot(v,n);
  // Fill only what the flow lacks.
  if(lack*want>0.)v=limited(v+n*lack*(1.-exp(-ENTRAIN*dt*q*q)));
 }
 return v;
}
void main(){
 ivec2 i=ivec2(gl_GlobalInvocationID.xy),base=ivec2(gl_WorkGroupID.xy)*16-2;
 int id=int(gl_LocalInvocationIndex);
 float h=sizeM/float(N);
 for(int k=id;k<T*T;k+=256){
  ivec2 s=previous(clamp(base+ivec2(k%T,k/T),ivec2(0),ivec2(N-1)));
  moved[k]=trace(false,vec2(s)-carrier(s)*dt/h);
 }
 memoryBarrierShared();barrier();
 const ivec2 dx=ivec2(1,0),dz=ivec2(0,1);
 for(int k=id;k<324;k+=256){
  ivec2 j=ivec2(k%18,k/18)+1,q=base+j;
  spin[j.y*T+j.x]=(moved[tile(q+dx)].y-moved[tile(q-dx)].y-moved[tile(q+dz)].x+moved[tile(q-dz)].x)*.5/h;
 }
 memoryBarrierShared();barrier();
 if(any(greaterThanEqual(i,ivec2(N))))return;
 vec2 x=win+(vec2(i)+.5)*h;
 vec4 state=moved[tile(i)];
 vec2 v=state.xy;
 vec2 g=vec2(abs(spin[tile(i+dx)])-abs(spin[tile(i-dx)]),abs(spin[tile(i+dz)])-abs(spin[tile(i-dz)]));
 g/=length(g)+1.e-5;
 v+=wind.x*h*dt*spin[tile(i)]*vec2(g.y,-g.x);
 if(wind.y!=0.)
  v+=wind.y*dt*(eddy(x*2.2+now*vec2(.7,-.5))+.7*eddy(x*5.1-now*vec2(.9,1.1)+17.));
 v=limited(ventForce(v*exp(-wind.z*dt),x));
 vec2 body;
 bool solid=solidAt(x,body);
 v=solid?body:entrain(v,x,h);
 if(any(isnan(v))||any(isinf(v)))v=vec2(0);
 E[index2(i,N)]=vec4(v,state.z,float(solid));
 // A band's own curl never moves its psi, so only the scaled carrier appears here.
 ivec2 s=previous(i);
 vec2 travel=carrier(s)*dt/h;
 vec4 psi=vec4(0);
 for(int k=0;k<3;k++)psi[k+1]=trace(true,vec2(s)-travel*LAYER[k])[k+1];
 F[index2(i,N)]=psi;
}
