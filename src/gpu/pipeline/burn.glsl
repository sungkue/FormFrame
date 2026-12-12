uniform sampler2D u_flow;
uniform float u_t, u_feed, u_smoke, u_turbulence;
uniform vec3 u_wind;
layout(location=0) out vec4 chemicals;
layout(location=1) out vec4 flow;

// A curl field folds the hot jet into filaments without injecting net volume.
vec3 curl(vec3 p) {
    vec3 q = p*vec3(22.,13.,22.) - u_t*vec3(2.1,13.,-2.7);
    return vec3(sin(q.y+cos(q.z))-cos(q.z*1.7),
                sin(q.z+cos(q.x))-cos(q.x*1.7),
                sin(q.x+cos(q.y))-cos(q.y*1.7));
}
void main() {
    ivec2 px=ivec2(gl_FragCoord.xy);
    int z = px.x/u_n + u_cols*(px.y/(2*u_n));
    chemicals = flow = vec4(0.);
    if(z>=u_n) return;
    float dx=1./float(u_n);
    vec3 p=(vec3(px.x%u_n,px.y%(2*u_n),z)+.5)*dx;
    const float dt=1./60.;
    vec3 v=texelFetch(u_flow,px,0).xyz;
    vec3 q=p-dt*sampleGrid(u_flow,p-.5*dt*v).xyz;
    vec4 c=sampleGrid(u_field,q);
    vec3 adv=sampleGrid(u_flow,q).xyz;
    if(any(lessThan(q,vec3(0.))) || any(greaterThan(q,vec3(1,2,1)))) c=vec4(0.);
    vec3 d=p-vec3(.5,.046,.5);
    float height=p.y;
    float r=length(d.xz);
    float nozzle=(1.-smoothstep(.125,.22,r))*(1.-smoothstep(.013,.056,abs(d.y)));
    float feed=nozzle*u_feed*(1.+.27*sin(37.*d.x+8.*u_t)*cos(31.*d.z-6.*u_t));
    // Fuel, heat and soot are transported separately. A hot cell can burn advected fuel.
    float fuel=c.x*exp(-.35*dt)+feed*dt*6.;
    float heat=c.y+feed*dt*7.;
    float burned=fuel*(1.-exp(-dt*5.4*smoothstep(.03,.35,heat)));
    fuel-=burned;
    heat=(heat+burned*2.85)*exp(-dt*2.93);
    float soot=(c.z+burned*u_smoke*.83)*exp(-dt*.94);
    vec3 vel=mix(adv,u_wind,dt*2.2);
    vel.y+=dt*(6.6*min(1.25,heat)+.65*soot);
    vel+=dt*u_turbulence*(1.25*curl(p)+.72*curl(2.1*p)+.33*curl(4.3*p));
    vel.xz-=dt*2.8*d.xz*min(1.,heat);
    vel.y=max(vel.y,0.);
    // Open boundaries. No fuel re-enters through a clamped texture edge.
    float side=min(min(p.x,p.z),min(1.-p.x,1.-p.z));
    float keep=smoothstep(0.,.048,side)*smoothstep(0.,.091,2.-height);
    chemicals=keep*vec4(fuel,heat,soot,60.*burned);
    flow=vec4(clamp(vel,vec3(-4.),vec3(4.)),0.);
}
