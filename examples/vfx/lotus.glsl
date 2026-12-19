mat2 turn(float a) {
    float c = cos(a), s = sin(a);
    return mat2(c, s, -s, c);
}
float bell(float x) { return exp(-x*x); }
float hash(float i) { return fract(sin(i*94.17+2.6)*12752.31); }
float glint(vec2 p) {
    vec2 q = abs(p);
    float crosshair = exp(-q.x*2.8 - q.y*65.) + exp(-q.y*4.1 - q.x*70.);
    return crosshair + .68*exp(-length(q)*7.);
}

const float TAU = 6.2831853;
const vec3 gold = vec3(1.,.63,.16);

vec3 petals(vec2 p, float count, float curl, float spread, float open, float burn) {
    float r = length(p);
    float a = atan(p.y,p.x);
    float x = r/max(open,.001);
    float da = TAU/count;
    // Fold the angle into one sector, then bend the petal along the radius.
    float phase = a+curl*(1.-x);
    float id = floor(phase/da+.5);
    float k = mod(id, count);
    float s = phase-id*da;
    float h = x*(1.+.058*sin(k*TAU/count*3.));
    float w = pow(max(0.,sin(3.141593*clamp(h,0.,1.))),.76);
    float fold = s*count/TAU;
    float width = spread*w;
    float offset = abs(fold)-width;
    float inside = 1.-smoothstep(-.01,.01,offset);
    float life = smoothstep(.055,.40,h)*(1.-smoothstep(.975,1.,h));
    float flicker = .65+.35*cos(10.*h+5.*k-13.*progress);
    float ridge = bell((fold+.06*w)*56.);
    float lines = .5+.5*sin(37.*fold+11.*h+sin(h*8.)*2.);
    float edge = bell(offset/.014);
    float edgeGlow = bell(offset/.068);
    float wash = smoothstep(.1,.93,h);
    vec3 body = mix(vec3(.49,.012,.21),hue,wash);
    vec3 thin = mix(hue, gold, .25+.74*wash);
    vec3 c = inside*body*(.24+.49*wash+.18*lines+.38*fold);
    c += thin*(1.48*edge+.46*edgeGlow+.38*ridge)*(.54+.46*flicker);
    c += gold*.43*bell((offset+.082)/.009)*lines;
    c *= 1.-smoothstep(.85*burn,1.4*burn+.01,1.-h);
    return life*c;
}

vec4 transition(vec2 uv) {
    vec3 bg=getFromColor(uv).rgb;
    vec2 p=(uv-origin)*vec2(ratio,1.)/scale;
    float t=progress;
    float r=length(p), a=atan(p.y,p.x);
    float windup=smoothstep(.0,.04,t)*bell((t-.098)/.037);
    float hit=bell((t-.20)/.052);
    float live=smoothstep(.105,.225,t)*(1.-smoothstep(.32,.77,t));
    float open=1.-pow(1.-smoothstep(.108,.425,t),2.);
    float burn=1.-smoothstep(.37,.74,t);
    vec3 c=gold*windup*(1.9*glint(p/.112)+.39*bell(r/.068));
    float ripple=r-(.18-.15*smoothstep(.02,.14,t));
    c+=hue*windup*(bell(ripple/.002)+.2*bell(ripple/.016));
    c+=live*(hue*.26*bell(r/.265)+vec3(.8,.04,.27)*.21*bell(r/.154));
    c+=live*petals(turn(-.39+.40*t)*p, 8., .60, .316, .329*open, burn);
    c+=live*petals(turn(.15-.46*t)*p, 8., -.66, .272, .262*open, burn)*.82;
    c+=live*petals(turn(.085+.98*t)*p, 8., .49, .23, .194*open, burn);
    float shock=r-(.055+.367*(1.-exp(-max(t-.13,0.)*9.)));
    float dash=smoothstep(.14,.71,.5+.48*cos(a*8.+r*15.-5.*t));
    c+=live*gold*(.56*bell(shock/.0018)+.13*bell(shock/.017))*dash;
    c+=live*hue*(.55*bell((shock+.012)/.0018)+.19*bell(shock/.026));
    float lens=exp(-abs(p.x)*5.-abs(p.y)*298.);
    c+=(hit+.36*live)*vec3(1.,.71,.27)*(3.6*glint(p/.174)+1.6*bell(r/.055)+.56*lens);
    for(int j=0;j<77;++j) {
        float i=float(j), rand=hash(i+78.);
        float b=TAU*hash(i+19.);
        float age=t-.14-.061*hash(i+42.);
        float f=max(0.,age);
        float dist=.05+(.14+.235*rand)*(1.-exp(-9.*f))+.07*f;
        vec2 q=turn(-b-.11*t)*(p+vec2(0.,f*f*.076))-vec2(dist,0.);
        float l=.009+.069*hash(i+2.)*exp(-8.*f);
        float fade=smoothstep(0.,.06,age)*(1.-smoothstep(.15,.59,age));
        float z=abs(q.x/l)+abs(q.y/(.001+.0026*hash(i+61.)));
        c+=mix(hue,gold,rand)*fade*(1.91*bell(z)+.34*bell(length(q)/.015));
    }
    for(int j=0;j<8;++j) {
        float b=TAU*(float(j)/8.)+.39-.40*t;
        vec2 v=p-vec2(cos(b),sin(b))*.329*open;
        c+=live*gold*glint(turn(.32)*(v/.059))*(.9+.64*cos(21.*t+b*3.));
    }
    float ray = smoothstep(.2,.9,.5+.5*cos(8.*a+1.6-2.*t));
    float filament = r-(.346+.053*sin(8.*a+1.6-2.*t))*open;
    float etched = .55+.45*cos(80.*a+8.*t);
    c += gold*live*ray*etched*(.95*bell(filament/.0016)+.21*bell(filament/.007));
    return vec4(bg+(1.-bg)*(1.-exp(-c)),1.);
}
