uniform sampler2D u_flow;
uniform float u_t, u_feed, u_smoke, u_turbulence;
uniform vec3 u_wind, u_dir, u_nozzle_uv;
uniform float u_jet_speed, u_thrust, u_ground_deflect;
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
    bool jet=u_jet_speed>0.;
    float ground=u_ground_deflect>0.?1.-smoothstep(0.,.12,p.y):0.;
    vec3 outward=vec3(p.x-u_nozzle_uv.x,0.,p.z-u_nozzle_uv.z);
    outward/=max(length(outward),dx);
    vec3 mid=sampleGrid(u_flow,p-.5*dt*v).xyz;
    if(jet&&ground>0.) {
        // Still air ahead of the wall jet traces back to itself, so let the front push into it.
        vec3 inner=sampleGrid(u_flow,p-2.*dx*outward).xyz;
        if(dot(inner,outward)>dot(mid,outward)) mid=inner;
    }
    vec3 q=p-dt*mid;
    vec4 c=sampleGrid(u_field,q);
    vec3 adv=sampleGrid(u_flow,q).xyz;
    if(any(lessThan(q,vec3(0.))) || any(greaterThan(q,vec3(1,2,1)))) c=vec4(0.);
    vec3 d=p-u_nozzle_uv;
    float height=p.y;
    float axial=dot(d,u_dir);
    vec3 radial=d-axial*u_dir;
    float r=length(radial);
    // A jet fills exactly the length it travels in one step. Shorter leaves gaps, longer feeds twice.
    float disc=jet&&axial>0.?step(u_jet_speed*dt,axial):abs(axial);
    float nozzle=(1.-smoothstep(.125,.22,r))*(1.-smoothstep(.013,.056,disc));
    float feed=nozzle*u_feed*(1.+.27*sin(37.*d.x+8.*u_t)*cos(31.*d.z-6.*u_t));
    // Fuel, heat and soot are transported separately. A hot cell can burn advected fuel.
    float fuel=c.x*exp(-.35*dt)+feed*dt*6.;
    float heat=c.y+feed*dt*7.;
    float age=dt, cool=exp(-dt*2.93);
    // Legacy terms stay spelled out on their own: folding jet factors into them changes rounding.
    if(jet) {
        // Gas that left the nozzle within this step has only burned since then.
        age=dt*mix(1.,clamp(axial/(u_jet_speed*dt),.001,1.),u_feed>0.?nozzle:0.);
        cool=exp(-age*2.93);
        // It leaves hot and rich however briefly it stays there.
        fuel=max(c.x*exp(-.35*dt),feed*.3);
        heat=max(c.y,feed*.7);
    }
    float burned=fuel*(1.-exp(-dt*5.4*smoothstep(.03,.35,heat)));
    if(jet) burned=fuel*(1.-exp(-age*5.4*smoothstep(.03,.35,heat)));
    fuel-=burned;
    heat=(heat+burned*2.85)*cool;
    float soot=(c.z+burned*u_smoke*.83)*exp(-dt*.94);
    vec3 vel=mix(adv,u_wind,dt*2.2);
    vel.y+=dt*(6.6*min(1.25,heat)+.65*soot);
    vec3 swirl=1.25*curl(p)+.72*curl(2.1*p)+.33*curl(4.3*p);
    vel+=dt*u_turbulence*swirl;
    // Shear along a fast jet tears its edge harder than buoyancy alone.
    if(jet) vel+=dt*u_turbulence*u_jet_speed*min(1.,heat)*swirl;
    bool downward=u_ground_deflect>0.&&u_dir.y<0.;
    vel-=dt*2.8*radial*(min(1.,heat)*(downward?1.-ground:1.));
    if(jet) {
        // The potential core holds its speed for about one box width, widening as it entrains.
        float cone=(1.-smoothstep(.125,.22,r/(1.+.6*max(0.,axial))))
            *smoothstep(-.1,-.056,axial+.5*dt*u_jet_speed)*(1.-smoothstep(.6,1.1,axial))*u_thrust;
        if(downward) cone*=1.-ground;
        vel+=u_dir*max(0.,u_jet_speed-dot(vel,u_dir))*cone;
    }
    if(ground>0.&&vel.y<0.) {
        float turned=-vel.y*ground;
        vel.y+=turned;
        vel+=outward*turned*u_ground_deflect;
    }
    if(!jet&&u_dir.y>=0.) vel.y=max(vel.y,0.);
    // Open boundaries. No fuel re-enters through a clamped texture edge.
    float side=min(min(p.x,p.z),min(1.-p.x,1.-p.z));
    float keep=smoothstep(0.,.048,side)*smoothstep(0.,.091,2.-height);
    // Round off the sheet before it meets the square walls.
    if(ground>0.) keep*=1.-ground*smoothstep(.36,.49,length(p.xz-.5));
    chemicals=keep*vec4(fuel,heat,soot,jet?burned/age:60.*burned);
    float limit=max(4.,u_jet_speed);
    flow=vec4(clamp(vel,vec3(-limit),vec3(limit)),0.);
}
