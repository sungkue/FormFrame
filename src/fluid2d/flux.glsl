// Gas transport. A=mass[4] (G), B=velocity+w (N), C=psi (N), D=div,solid,strain^2,spin (N), E=mass out.
// Axis 0 (X) reads the previous window, axis 1 (Z) then applies the column sources.
uniform int axis;
#define cellG (sizeM/float(G))
#define cellN (sizeM/float(N))
#define BILERP(T) (T[j.x]*w.x+T[j.y]*w.y+T[j.z]*w.z+T[j.w]*w.w)
const float REACH=32.; // most gas cells crossed per step
const vec3 RISE=vec3(1.85,1.5,1.24),FALL=vec3(1.9,1.65,1.5); // exchange per metre of lift

float hash(vec2 q){
 vec3 a=fract(q.xyx*vec3(.1031,.1030,.0973));
 a+=dot(a,a.yzx+33.33);
 return fract((a.x+a.y)*a.z);
}
float noise(vec2 q){
 vec2 i=floor(q),f=fract(q); f=f*f*(3.-2.*f);
 return mix(mix(hash(i),hash(i+vec2(1,0)),f.x),mix(hash(i+vec2(0,1)),hash(i+1.),f.x),f.y);
}
// Bilinear stencil on the N grid for a position in metres from the window corner.
void locate(vec2 q,out ivec4 j,out vec4 w){
 vec2 t=clamp(q/cellN-.5,vec2(0),vec2(N-1));
 ivec2 a=ivec2(t);
 vec2 f=t-vec2(a),g=1.-f;
 j=ivec4(index2(a,N),index2(a+ivec2(1,0),N),index2(a+ivec2(0,1),N),index2(a+1,N));
 w=vec4(g.x*g.y,f.x*g.y,g.x*f.y,f.x*f.y);
}
// During the X pass the rows still belong to the previous window.
vec2 centre(ivec2 i){
 vec2 q=(vec2(i)+.5)*cellG;
 if(axis==0)q.y-=shiftM.y;
 return q;
}
bool solidAt(vec2 q){
 for(int k=0;k<nc;k++){
  vec4 c=p[8+4*nv+2*k];
  vec2 d=win+q-c.xy, travel=p[9+4*nv+2*k].zw;
  float len2=dot(travel,travel);
  if(len2>0.)d+=travel*clamp(-dot(d,travel)/len2,0.,1.);
  if(dot(d,d)<c.z*c.z)return true;
 }
 return false;
}
// Old mass at cell s along the axis, empty outside the window.
vec4 old(ivec2 i,int s){
 i[axis]=s;
 return s<0||s>=G?vec4(0):A[i.x+G*i.y];
}
float slope(float a,float b,float c){
 float l=b-a,r=c-b;
 return l*r>0.?sign(l)*min(.5*abs(c-a),2.*min(abs(l),abs(r))):0.;
}
// Mass crossing the face between cells f-1 and f toward +axis. Both neighbours compute the same
// value. Whole upwind cells plus a limited fraction, so fast wind is not capped at one cell.
// shortcut: departure points cross if velocity jumps over one cell per step, add substeps then.
vec4 flux(ivec2 i,int f,float shift,bool open){
 vec2 q=centre(i),e=vec2(0);
 q[axis]=float(f)*cellG;
 e[1-axis]=cellN;
 ivec4 j; vec4 w;
 locate(q,j,w);
 float u=BILERP(B)[axis],strain=sqrt(max(0.,BILERP(D).z));
 locate(q+e,j,w); vec4 curl=BILERP(C);
 locate(q-e,j,w); curl-=BILERP(C);
 vec4 v=u+(axis==0?.5:-.5)/cellN*vec4(0,curl.yzw); // u=dpsi/dz, v=-dpsi/dx
 for(int k=0;k<nc;k++){
  vec4 c=p[8+4*nv+2*k];
  vec2 d=win+q-c.xy;
  float r=length(d),off=(r-c.z-.12)/.2;
  if(r>1e-4)v+=d[axis]/r*c.w*exp(-off*off);
 }
 int whole=int(round(shift));
 vec4 c=clamp(v*dt/cellG-(shift-float(whole)),-REACH,REACH),total;
 float rate=open?min(.12,min(.005,.0004+.0006*strain)*dt/(cellG*cellG)):0.;
 for(int k=0;k<4;k++){
  bool up=c[k]>=0.;
  int n=int(abs(c[k])),s=f+whole-(up?1:0);
  float part=abs(c[k])-float(n),sum=0.;
  for(int m=0;m<n;m++){sum+=old(i,s)[k];s+=up?-1:1;}
  float a=old(i,s-1)[k],b=old(i,s)[k],g=old(i,s+1)[k];
  sum+=part*(b+(up?.5:-.5)*(1.-part)*slope(a,b,g));
  // Diffuse along the gradient at the departure point, which moves with the gas.
  float grad=up?mix(g-b,b-a,part):mix(b-a,g-b,part);
  total[k]=(up?sum:-sum)-rate*grad;
 }
 return total;
}
// Emission, thinning, fraying, rim and height exchange of one column.
vec4 column(vec4 m,vec2 q){
 vec2 x=win+q;
 for(int k=0;k<nv;k++){
  vec4 s=p[8+4*k],g=p[10+4*k]; // g=radius,dose,ha,hb
  if(g.y<=0.)continue;
  vec2 ab=s.zw-s.xy;
  float l2=dot(ab,ab),t=l2>1e-6?clamp(dot(x-s.xy,ab)/l2,0.,1.):0.;
  vec2 d=x-s.xy-ab*t;
  float body=1.-dot(d,d)/max(g.x*g.x,1e-6),mask=1.;
  if(body<=0.)continue;
  if(l2+(g.w-g.z)*(g.w-g.z)>1e-6){
   float len=sqrt(l2),across=(ab.x*d.y-ab.y*d.x)/max(len,1e-4),on=p[11+4*k].x+t*len;
   mask=smoothstep(.42,.60,.6*noise(vec2(across*p[7].x,on*1.5))
    +.4*noise(vec2(across*p[7].y+7.,on*4.3+3.)));
  }
  float add=max(0.,1.-dot(m,vec4(1)))*g.y*min(1.,body*1.6)*mask;
  // Split between the two nearest heights, which keeps the mean height.
  float y=clamp(mix(g.z,g.w,t),centres.x,centres.w);
  int b=y>centres.z?2:y>centres.y?1:0;
  float r=clamp((y-centres[b])/max(centres[b+1]-centres[b],1e-4),0.,1.);
  m[b]+=add*(1.-r);
  m[b+1]+=add*r;
 }
 float mass=dot(m,vec4(1));
 if(mass<=1e-6)return vec4(0);
 float fray=decay.y*(.2+1.6*noise(x*decay.z+now*.6))*dt;
 vec2 rim=min(q,sizeM-q)/sizeM;
 m*=max(0.,mass*exp(-decay.x*dt)-fray)/mass;
 if(min(rim.x,rim.y)<.03 && dt>0.) m*=pow(smoothstep(0.,.03,min(rim.x,rim.y)),60.*dt);
 ivec4 j; vec4 w;
 locate(q,j,w);
 float lift=BILERP(B).z*dt*(1.35-min(centres.x,.45))/max(centres.w-centres.x,1e-4);
 float sink=1.-exp(-decay.w*dt);
 vec3 fall=max(-lift,0.)*FALL+sink*(centres.yzw-centres.x)/max(centres.yzw-centres.xyz,1e-4);
 vec3 swap=m.xyz*min(vec3(.45),max(lift,0.)*RISE)-m.yzw*min(vec3(.45),fall);
 return m+vec4(0,swap)-vec4(swap,0);
}
void main(){
 ivec2 i=ivec2(gl_GlobalInvocationID.xy),e=axis==0?ivec2(1,0):ivec2(0,1);
 if(any(greaterThanEqual(i,ivec2(G))))return;
 int f=i[axis];
 float shift=shiftM[axis]/cellG;
 bool solid=solidAt(centre(i));
 vec4 m=old(i,f+int(round(shift)))
  +flux(i,f,shift,!solid&&!solidAt(centre(i-e)))
  -flux(i,f+1,shift,!solid&&!solidAt(centre(i+e)));
 m=max(m,vec4(0));
 if(axis==1)m=solid?vec4(0):column(m,centre(i));
 if(any(isnan(m))||any(isinf(m)))m=vec4(0);
 E[index2(i,G)]=m;
}
