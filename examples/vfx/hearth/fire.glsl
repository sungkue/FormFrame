// Advect a fixed 3D field upwards. Each ray ends at the first opaque surface.
float lattice(vec3 p) {
    p = fract(p * vec3(.1031,.1030,.0973));
    p += dot(p, p.yzx + 33.33);
    return fract((p.x + p.y)*p.z);
}
float noise3(vec3 p) {
    vec3 i=floor(p), f=fract(p);
    f=f*f*(3.-2.*f);
    vec3 o=vec3(0,1,0);
    vec4 lo=vec4(lattice(i),lattice(i+o.yxx),lattice(i+o.xyx),lattice(i+o.yyx));
    vec4 hi=vec4(lattice(i+o.xxy),lattice(i+o.yxy),lattice(i+o.xyy),lattice(i+1.));
    vec4 n=mix(lo,hi,f.z);
    return mix(mix(n.x,n.y,f.x),mix(n.z,n.w,f.x),f.y)-.5;
}
float tongues(vec3 p, float t) {
    float h = p.y;
    vec3 w = p*vec3(2.3,3.8,2.3)-vec3(.3*t,3.35*t,0);
    float a = noise3(w*.82);
    float b = noise3(w*.92+vec3(8.,0.,1.));
    p.xz += (.27+.52*h)*vec2(a,b);
    p.xz += h*vec2(.21*sin(h*8.-5.*t),.17*cos(h*9.-4.*t));
    float cone = .725-.86*h-.06*sin(5.*h);
    vec3 q = p*vec3(4.6,5.5,4.6) - vec3(0.,5.5*t,.32*t);
    float n = noise3(q+.9*a) + .58*noise3(2.06*q+1.6*b)+.32*noise3(4.15*q)+.11*noise3(8.31*q);
    float d = cone-length(p.xz);
    for(int j=0;j<5;++j) {
        float id=float(j);
        float phi = id*1.2566 + h*1.55 + .32*sin(3.*t+id);
        vec2 axis=vec2(cos(phi),sin(phi));
        float offset=.55+.16*sin(7.*h-4.7*t+3.*id)-.18*h;
        float w=.251-h*(.48+.087*cos(4.*t-id*1.8));
        d=max(d,w-length(p.xz-axis*offset)-.15*smoothstep(.38,.74,h));
    }
    return d + (.39*a+.388*n)*(1.-.45*smoothstep(.36,.89,length(p.xz)));
}
vec4 transition(vec2 uv) {
    vec3 scene = getFromColor(uv).rgb;
    float t = u_time;
    float power = smoothstep(0.,.35,t)*(1.-smoothstep(2.12,2.89,t));
    if (power < .001) return vec4(scene,1.);
    vec3 O=ff_ray_origin(uv)-sourcePos;
    vec3 V=ff_ray_vector(uv);
    float z=ff_depth(uv);
    float k = length(V);
    V /= k;
    vec3 extent = vec3(radius*(.34+.66*power), height*(.08+.92*power), radius*(.34+.66*power));
    vec3 ro=O/extent, rd=V/extent;
    vec3 lo=vec3(-1.44,-.04,-1.44), hi=vec3(1.44,1.25,1.44);
    vec3 invD=mix(vec3(-1.),vec3(1.),greaterThanEqual(rd,vec3(0.)))/max(abs(rd),vec3(1e-6));
    vec3 a=(lo-ro)*invD, b=(hi-ro)*invD;
    vec3 near3=min(a,b), far3=max(a,b);
    float start=max(ff_near*k,max(near3.x,max(near3.y,near3.z)));
    float end=min(far3.x,min(far3.y,far3.z));
    if(z>0.) end=min(end,z*k);
    if(end<=start) return vec4(scene,1.);
    const int N=188;
    float stepLen=(end-start)/float(N);
    float jitter=.5+.39*(lattice(vec3(gl_FragCoord.xy,1.))-.5);
    float top=-1., heat=0., rim=0., halo=0.;
    for(int i=0;i<N;++i) {
        vec3 p=ro+rd*(start+(float(i)+jitter)*stepLen);
        float h=max(p.y,0.);
        float r=length(p.xz);
        float fade=smoothstep(-.04,.035,p.y)*(1.-smoothstep(.87,1.22,h));
        halo += exp(-3.8*r*r-2.9*h)*fade*(1.-smoothstep(1.,1.43,r));
        if(r>1.32-.24*h) continue;
        float d=tongues(p,t);
        float density=smoothstep(-.014,.034,d);
        top=max(top, (d+.09)*fade-.09);
        heat += density*(.16+max(0.,d)*2.35)*fade;
        rim += exp(-41.*abs(d))*fade;
    }
    heat*=stepLen*power;
    rim*=stepLen*power;
    halo*=stepLen*power;
    float skin = smoothstep(-.014,.093,top)*power;
    float core = smoothstep(.135,.49,top)*power;
    float crest = exp(-abs(top-.048)*39.)*skin;
    vec3 energy=vec3(6.8,1.98,.29)*heat + vec3(2.5,.15,.03)*rim + vec3(1.1,.135,.027)*halo
                +vec3(.91,.052,.01)*skin+vec3(1.93,1.14,.49)*core+vec3(.76,.145,.014)*crest;
    vec3 flame=1.-exp(-energy);
    vec3 result = scene*(1.-flame)+flame;
    return vec4(result,1.);
}
