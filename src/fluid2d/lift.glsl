// PASS 5: pressure projection, collider slip, vertical momentum and band curls.
// A=(vx,vz,w,-) advected+forced, B=(-,psi1..3) advected, C=(div,solid,strain^2,spin).
// E=(vx,vz,w,0), F=(0,psi1..3). Ports project_hat_to_vel pass 5 and uplift.rs.
uniform int parity; // which N*N half of P holds the final pressure

// Open window edge holds zero pressure; a solid neighbour mirrors this cell.
float pressureAt(ivec2 j,float here){
 if(any(lessThan(j,ivec2(0)))||any(greaterThanEqual(j,ivec2(N))))return 0.;
 int k=j.y*N+j.x;
 return C[k].y>.5?here:P[parity*N*N+k];
}

bool broken(vec4 v){return any(isnan(v))||any(isinf(v));}

void main(){
 ivec2 i=ivec2(gl_GlobalInvocationID.xy);
 if(any(greaterThanEqual(i,ivec2(N))))return;
 const ivec2 ex=ivec2(1,0),ez=ivec2(0,1);
 int id=i.y*N+i.x;
 float h=sizeM/float(N);
 vec4 air=A[id],cell=C[id];

 // Subtract the gradient of the velocity potential (no dt factor).
 float here=P[parity*N*N+id];
 vec2 grad=vec2(pressureAt(i+ex,here)-pressureAt(i-ex,here),
                pressureAt(i+ez,here)-pressureAt(i-ez,here))*(.5/h);
 vec2 v=air.xy-grad;

 // Solid cells move with their collider; the adjacent shell loses only relative normal flow.
 vec2 local=(vec2(i)+.5)*h;
 for(int k=0;k<nc;k++){
  int at=8+4*nv+2*k;
  vec4 body=p[at];
  vec2 bodyVel=p[at+1].xy,q=local+(win-body.xy);
  float r=length(q);
  if(r<body.z)v=bodyVel;
  else if(r<body.z+1.5*h&&r>1e-6){
   vec2 n=q/r;
   v-=n*dot(v-bodyVel,n);
  }
 }
 if(broken(v.xyxy))v=vec2(0);

 // Damped Jacobi step of -lap(psi)=c*shear; the air above is at rest, so shear=-spin.
 vec3 near=.25*(B[index2(i-ex,N)].yzw+B[index2(i+ex,N)].yzw
               +B[index2(i-ez,N)].yzw+B[index2(i+ez,N)].yzw);
 vec3 goal=near-.25*h*h*cell.w*vec3(-.5,.1,.5);
 vec3 psi=mix(B[id].yzw,goal,min(1.,.8*dt/(h*h)));
 vec2 rim=min(local,sizeM-local);
 vec2 pad=smoothstep(vec2(0),vec2(min(.1*sizeM,.9)),rim);
 psi*=exp(-dt*(.7+30.*(1.-pad.x*pad.y)));

 // Convergence lifts, divergence sinks, and only true strain mixes upward. Rigid spin adds nothing.
 // Capped velocity jumps and implicit quadratic drag bound the vertical response.
 float cap=max(wind.w,0.),strain=sqrt(max(cell.z,0.));
 float force=-cell.x*min(h*abs(cell.x),cap)+.12*min(h*strain,cap)*strain;
 float freeW=air.z+dt*force;
 vec4 next=vec4(freeW/(1.+dt*(1.5+abs(freeW))),psi);
 if(broken(next))next=vec4(0);

 E[id]=vec4(v,next.x,0);
 F[id]=vec4(0,next.yzw);
}
