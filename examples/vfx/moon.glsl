const float PI=3.14159265;
const float T=2.*PI;
const vec3 amethyst=vec3(.29,.079,.82);
const vec3 opal=vec3(1.,.54,.91);

float band(float d,float w) {
    return 1.-smoothstep(w-.00085,w+.00085,abs(d));
}
float pulse(float s) {
    return pow(max(.5+.5*cos(T*s),0.),12.);
}
float haze(float d,float w) {
    return exp2(-d*d/(w*w));
}
float thread(float d,float w) {
    return band(d,w)+.27*haze(d,w*3.)+.074*haze(d,w*10.);
}

vec3 moonlight(vec2 m,float charge) {
    float outer=length(m)-.095;
    float inner=.094-length(m-vec2(0.,.037));
    float d=max(outer,inner);
    float fill=1.-smoothstep(-.001,.001,d);
    float face=smoothstep(.012,.032,-outer);
    float gleam=1.-smoothstep(.0,.112,abs(m.x));
    vec3 inlay=mix(iris,silver,face*.9+gleam*charge*.35);
    vec3 c=(.88+.55*charge)*fill*inlay;
    c+=silver*(1.2+charge*.55)*thread(d,.0018)*(1.-smoothstep(.018,.03,m.y));
    c+=opal*.51*thread(d+.006,.00084)*fill;
    c+=iris*(.18+.2*charge)*haze(d,.025)*(1.-smoothstep(.01,.039,m.y));
    return c;
}

float jewel(vec2 p,vec2 span) {
    vec2 a=abs(p)/span;
    float s=sqrt(a.x)+sqrt(a.y);
    float cut=1.-smoothstep(.91,1.08,s);
    float glow=haze(length(a),.28);
    return 1.42*cut+.55*glow+.1*haze(s,.79);
}

vec3 coronet(vec2 p,float charge) {
    vec2 f=p-vec2(0.,.379);
    float size=1.+.23*charge;
    float flare=jewel(f,vec2(.039,.058)*size);
    float cut=smoothstep(.04,.29,abs(f.x/.039)+abs(f.y/.056));
    vec3 c=silver*flare*(.88+charge)*(.49+.51*cut);
    vec2 bias=vec2(f.x+f.y,f.x-f.y);
    c+=opal*jewel(bias,vec2(.039)*size)*(.25+.44*charge);
    c+=iris*(.16+.29*charge)*haze(length(f),.042);
    c+=silver*charge*haze(f.y,.0015)*haze(f.x,.124);
    float mark=abs(f.x/.039)+abs(f.y/.056);
    c+=silver*(.38+.42*charge)*thread((mark-1.)*.032,.00083);
    c+=opal*.76*thread(length(vec2(abs(f.x)-.049,f.y))-.004,.00115);
    return c;
}

vec3 phases(vec2 p,float u,float t) {
    float idx=clamp(floor(6.*u+.5),1.,5.);
    float j=idx/6.;
    float lift=pulse(t-.75*j);
    float span=.393+.046*sin(PI*j)+.006*cos(T*(t-j));
    vec2 spot=span*vec2(sin(PI*j),-cos(PI*j))*vec2(1./.9,1.);
    vec2 v=vec2(abs(p.x),p.y)-spot;
    bool middle=idx==3.;
    float radius=middle?.024:.013;
    float d=length(v)-radius;
    float fraction=.8*cos(PI*j)+.15*sin(T*(t-.75*j));
    float terminator=v.x-fraction*sqrt(max(0.,radius*radius-v.y*v.y));
    float lit=smoothstep(-.001,.001,terminator);
    float disk=1.-smoothstep(-.001,.001,d);
    vec3 c=mix(amethyst*.24,mix(iris,silver,lit),lit)*disk;
    c+=silver*.67*thread(d,.00094)+iris*.18*haze(d,.012);
    float cage=abs(v.x)*.70+abs(v.y);
    if(middle) {
        c+=iris*.79*thread(cage-.043,.0011);
        c+=silver*.6*thread(cage-.036,.00085);
        c+=opal*jewel(vec2(v.x-.070,v.y),vec2(.028,.012));
    } else {
        c+=iris*.56*thread(length(v)-.019,.00083);
    }
    return c*(.72+lift*.66);
}

vec3 risingDust(float r,float u,float hand,float t) {
    vec3 sum=vec3(0.);
    for(int k=0;k<68;k++) {
        float n=float(k)+12.813*hand+73.;
        float a=fract(n*.68721);
        float b=fract(n*n*.156761);
        float f=fract(t+fract(n*n*.68917));
        float y=.016+.91*f;
        float s=(y-u)*1.09;
        if(abs(s)>.027) continue;
        float rise=sin(PI*y);
        float x=.291+.033*y+rise*(.11*a+.042*sin(T*f+6.38*b))+.08*(1.-f)*b;
        vec2 p=vec2(r-x,s);
        float depth=pow(a,3.);
        float px=.001+.003*depth;
        float flicker=sin(PI*f)*(.55+.45*sin(T*f*3.+17.*b));
        float flake=haze(p.x,px)*haze(p.y,px*(1.+1.87*b));
        vec3 tint=mix(opal,silver,b);
        sum+=tint*flicker*(1.85*flake+.27*haze(length(p),px*2.6));
        if(a>.91) sum+=silver*jewel(p,vec2(.009,.018))*flicker;
    }
    return sum;
}

vec3 pendant(vec2 p,float charge) {
    vec2 v=p+vec2(0.,.371);
    float d=abs(v.x)+.58*abs(v.y);
    vec3 c=silver*jewel(v,vec2(.026,.046))*(.7+.4*charge);
    c+=iris*thread(d-.030,.001);
    c+=silver*.45*thread(d-.024,.00084);
    c+=opal*.68*thread(length(v+vec2(0.,.064))-.005,.0012);
    return c;
}

vec4 transition(vec2 uv) {
    vec3 bg=getFromColor(uv).rgb;
    vec2 p=vec2(ratio,1.)*(uv-origin)/scale;
    vec2 q=vec2(abs(p.x)*.9,p.y);
    // Along either arc the filaments travel from the pendant (0) to the crescent (1).
    float u=atan(q.x,-q.y)/PI;
    float r=length(q);
    if(r<.21||r>.60) return vec4(bg,1.);
    float t=fract(progress);
    float hand=sign(p.x);
    float wake=t-.75*u;
    float arrival=pulse(t-.75);
    float power=pulse(wake);
    float arc=.286+.031*u+.060*exp(-26.*u);
    float swell=max(0.,sin(PI*u));
    float bend=.012*sin(T*(1.6*u-t)+.23*hand)*swell;
    float edge=arc+.026*swell+bend;
    float width=.058*swell*(.84+.16*cos(T*wake));
    float stop=1.-smoothstep(.912,.946,u);
    float outD=r-edge;
    float inD=outD+width;
    float loc=clamp(-outD/max(width,.001),.0,1.);
    float spread=band(outD+.5*width,.5*width);
    float spiral=T*(1.9*u-t)+.51*hand;
    float gliss=.55+.45*sin(9.*loc+spiral);
    vec3 silk=mix(iris,amethyst,loc);
    vec3 c=silk*(.12+gliss*.36+power*.28+.12*loc)*spread;
    c+=iris*(.064+.08*power)*haze(outD+.5*width,.056)*swell;
    c+=silver*(1.04+power*.77)*thread(outD,.0023);
    c+=mix(iris,silver,.56)*(.59+power*.7)*thread(inD,.00155);
    for(int k=0;k<5;k++) {
        float i=float(k);
        float g=spiral+.83*i+.32*sin(i+T*(4.*u-2.*t));
        float s=outD+width*(.15+.142*i+.18*cos(g)+.026*sin(29.*u+g));
        float a=(.8+.2*sin(T*u*9.+2.*i))*(.12+.54*pow(.5+.5*cos(g),2.));
        c+=mix(opal,silver,.23*i)*a*thread(s,.00094)*swell;
    }
    float doubleArc=arc+.065*swell-.021*sin(T*(2.*u+t)+.3*hand)*swell;
    c+=iris*.81*thread(r-doubleArc,.0012)*swell;
    c+=iris*.49*thread(r-doubleArc-.008*swell,.00086)*swell;
    c+=silver*(.58+.46*power)*thread(r-arc+.039*swell,.00095)*swell;
    c*=stop;
    float bow=sin(PI*6.*u);
    float frame=.393+.046*swell+.006*cos(T*(t-u));
    float arch=frame-.060*abs(bow);
    float gaps=smoothstep(.029,.044,abs(bow)*.205);
    gaps*=smoothstep(.019,.027,abs(u-.5));
    float gate=smoothstep(.156,.18,u)*(1.-smoothstep(.82,.844,u))*gaps;
    float lace=.4+.6*smoothstep(-.71,.44,sin(PI*156.*u-2.*T*t));
    c+=silver*(.46+.32*power)*thread(r-arch,.00089)*gate;
    c+=iris*(.48+.3*power)*thread(r-frame+.02*abs(bow),.001)*gate;
    c+=silver*lace*.61*thread(r-frame+.005*abs(bow),.00084)*gate;
    float sweep=1.38*sin(PI*wake);
    float path=outD+.86*width;
    float strength=smoothstep(.00,.09,u)*(1.-smoothstep(.83,.932,u));
    vec2 point=vec2(path,sweep*.34);
    c+=vec3(.68,.86,1.)*strength*(
        .75*haze(path,.0045)*haze(sweep,.23)+
        .42*haze(path,.024)*haze(sweep,.105)+
        1.6*jewel(point,vec2(.022,.052)));
    float rhythm=.5+.5*cos(49.*u-4.*T*t+.48*hand);
    float scroll=outD+width*(.52+.46*cos(4.*PI*u+T*t));
    c+=iris*swell*stop*rhythm*thread(scroll,.00085);
    c+=phases(p,u,t);
    c+=pendant(p,pulse(t));
    c+=risingDust(r,u,hand,t);
    c+=coronet(p,arrival);
    c+=moonlight(p-vec2(0.,.37),arrival);
    float traveling=pulse(wake)*pulse(wake)*swell;
    c+=silver*1.65*haze(outD,.0035)*traveling;
    c+=opal*.26*haze(outD,.021)*traveling;
    c*=.895+.31*arrival;
    c*=smoothstep(.21,.235,r)*(1.-smoothstep(.452,.477,abs(p.y)));
    vec3 under=mix(bg,vec3(.079,.044,.143),.56*smoothstep(.09,.66,c.b));
    return vec4(mix(under,vec3(1.),1.-exp(-c)),1.);
}


