// A set of inclined orbits cut the camera ray at different depths.
// Keep the luminous tracery separate from the integrated shaft.
const float tau=6.28318531;
float bell(float x) { return exp(-x*x); }
mat2 turn(float a) {
    return mat2(cos(a),sin(a),-sin(a),cos(a));
}
float glow(float d, float w) {
    return .78*bell(d/w)+.24*bell(d/(3.*w))+.054*bell(d/(9.*w));
}
float pulse(float d, float sharp) {
    return pow(max(0.,.5+.5*cos(d)),sharp);
}
vec3 orbit(vec3 o, vec3 v, float end, float ring, float t, float k, float charge) {
    float phase = t*(.71+.2*k)+k*2.094;
    vec3 n = normalize(vec3(sin(phase),.32+.31*k+.26*sin(phase+t),cos(phase)));
    float slope=dot(n,v);
    if(abs(slope)<.002) return vec3(0);
    float s=-dot(n,o)/slope;
    if(s<ff_near || s>=end) return vec3(0);
    vec3 X=normalize(cross(n,vec3(0,1,0)));
    vec3 Y=cross(n,X);
    vec3 p=o+s*v;
    vec2 q=vec2(dot(p,X),dot(p,Y));
    float r=length(q), a=atan(q.y,q.x) - t*(1.84-.38*k) - k*1.29;
    float lead = pulse(a,.94);
    float path=ring+.041*sin(a*3.+t*2.);
    float d=(r-path)*max(.14,abs(slope));
    float ink = (.12+1.4*lead)*glow(d,.006+.007*lead);
    ink += .56*glow(d+.043*abs(slope),.0033)*(.33+.67*lead);
    ink += .59*glow(d-.064*abs(slope),.0036)*pulse(56.*a,3.);
    ink += glow(d,.048)*pulse(7.*a,36.)*.58;
    vec2 P=q-path*vec2(cos(t*(1.84-.38*k)+k*1.29),sin(t*(1.84-.38*k)+k*1.29));
    ink+=3.*bell(length(P)/.054);
    vec3 tint=mix(vec3(.08,.34,1.),vec3(.08,1.,.88),lead);
    if(k>1.5) tint=mix(vec3(1.,.32,.05),vec3(1.,.85,.35),lead);
    return tint*ink*charge;
}
vec4 transition(vec2 uv) {
    vec3 base=getFromColor(uv).rgb;
    float t=u_time;
    float charge=smoothstep(0.,.35,t)*(1.-smoothstep(2.12,2.89,t));
    if(charge<=0.) return vec4(base,1.);
    vec3 eye=ff_ray_origin(uv);
    vec3 ray=ff_ray_vector(uv);
    float edge=ff_depth(uv);
    float end=edge>0.?edge:1e4;
    vec3 V=normalize(ray);
    float rise=smoothstep(0.,.86,t)*(1.-smoothstep(2.12,2.9,t));
    vec3 center=vec3(0,.58+.94*rise+.07*sin(t*4.),0);
    vec3 o=eye-center;
    float flash=bell((t-1.34)*6.);
    float radius=.24+.8*rise+.22*flash;
    vec3 L=vec3(0);
    for(int i=0;i<3;++i) {
        float k=float(i);
        L+=orbit(o,ray,end,radius*(.78+.18*k),t,k,charge*smoothstep(.15+k*.15,.56+k*.15,t));
    }
    float mid=-dot(o,V);
    vec3 P=o+V*mid;
    float span=sqrt(max(0.,2.4*2.4-dot(P,P)));
    float low=max(ff_near*length(ray),mid-span);
    float high=min(end*length(ray),mid+span);
    if(low<high) {
        float stepLen=(high-low)/96.;
        float shaft=0., veil=0.;
        for(int i=0;i<96;++i) {
            vec3 p=o+V*(low+(float(i)+.5)*stepLen);
            float y=p.y+center.y;
            float r=length(p.xz);
            float a=atan(p.z,p.x);
            float taper=smoothstep(.36,.57,y)*(1.-smoothstep(2.02,3.09,y));
            float rays=pulse(10.*a+1.4*y-3.*t,5.)+.4*pulse(23.*a+.52*y+2.4*t,3.);
            shaft+=taper*(.46+1.74*rays)*exp(-r*r/(.048+.26*rise));
            veil+=taper*bell((r-.68+.16*sin(2.4*y+2.*a-t))/.085)*rays;
        }
        L+=charge*stepLen*(vec3(.058,.46,.99)*shaft+vec3(.025,.42,.48)*veil*rise);
    }
    // Small four-point glints follow world-space centres, with the main one at the focus.
    for(int i=0;i<19;++i){
        float id=float(i), age=fract(.42*t+id*.618);
        float a=id*2.4+t*(.8+fract(id*.56));
        float r=(.62+.67*fract(id*.722))*rise;
        vec3 p=i==0?o:o-vec3(r*cos(a),.4+2.44*age-center.y,r*sin(a));
        float s=-dot(p,V);
        if(s<ff_near*length(ray)||s>=end*length(ray))continue;
        vec3 q=p+V*s;
        vec2 b=vec2(dot(q,normalize(ff_dx)),dot(q,normalize(ff_dy)));
        float g=length(b);
        if(i==0){
            vec2 u=turn(.33*sin(t*2.))*b;
            float diamond=abs(u.x)*1.55+abs(u.y)*.73;
            float line=glow(diamond-.319*radius,.011);
            L+=vec3(.55,.88,1.)*(1.5*line+.88*glow(diamond-.279*radius,.005))*rise;
            L+=vec3(.38,.93,1.)*(bell(g/.32)+4.*bell(g/.125)+.2*bell(g/.68))*(1.+flash);
            L+=vec3(.56,.94,1.)*(3.*bell(u.x/.013)*bell(u.y/.61)+2.4*bell(u.x/.55)*bell(u.y/.009))*(.6+2.6*flash);
            L+=vec3(.29,.76,1.)*flash*glow(g-.77*radius,.007);
        }else{
            vec2 u=turn(a*.44)*b;
            float star=bell(g/.014)+bell(u.x/.005)*bell(u.y/.069)+bell(u.y/.004)*bell(u.x/.042);
            L+=vec3(1.,.86,.42)*(star+.09*bell(g/.086))*sin(age*3.14159)*rise*(.66+.6*sin(6.*t+id));
        }
    }
    return vec4(1.-(1.-base)*exp(-charge*L),1.);
}
