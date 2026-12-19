float sq(float x){return x*x;}
float bell(float x){return exp(-x*x);}
float wave(vec2 p,float t){
    float r=length(p);
    float q=r-.085-1.365*t+.31*t*t;
    float w=.078+.057*t;
    float nudge=.006*sin(dot(p,vec2(8.,-3.)))*sin(dot(p,vec2(2.,13.)));
    float front=.038*exp(-1.38*t)*cos(2.55*(q+nudge)/w)*bell((q+.055)/(.145+.07*t));
    float echo=r-.075-1.22*(t-.67);
    float back=.014*exp(-1.25*(t-.67))*cos(16.*echo)*bell(echo/.14)*smoothstep(.61,.72,t);
    return (1.-smoothstep(1.23,1.437,r))*smoothstep(.0,.05,t)*(1.-smoothstep(.98,1.61,t))*
        ((front+back)*smoothstep(0.,.08,r)-.068*bell((t-.055)/.09)*bell(r/.142)
        +.065*bell((t-.365)/.096)*bell(r/.115)-.043*bell((t-.695)/.047)*bell(r/.095));
}
float hash(vec2 p){
    vec3 p3=fract(p.xyx*vec3(.1031,.11369,.13787));
    p3+=dot(p3,p3.yzx+19.19);
    return fract((p3.x+p3.y)*p3.z);
}
float haze(vec2 p){
    vec2 i=floor(p),f=fract(p); f=f*f*(3.-2.*f);
    return mix(mix(hash(i),hash(i+vec2(1,0)),f.x),mix(hash(i+vec2(0,1)),hash(i+1.),f.x),f.y);
}
vec3 sky(vec3 ray){
    vec2 st=ray.xy;
    float a=haze(st*vec2(8.,11.))+.44*haze(st*vec2(24.,29.));
    float b=bell((ray.y-.215)/.158);
    vec3 c=mix(vec3(.018,.075,.157),vec3(.042,.285,.347),b);
    c+=vec3(.27,.36,.328)*b*bell((ray.x+.15)/.236);
    c+=vec3(.29,.197,.142)*b*bell((ray.x+.204)/.082);
    c+=vec3(.057,.139,.143)*pow(max(dot(ray,normalize(vec3(.53,.26,-1))),0.),23.);
    c*=.6+.4*smoothstep(.21,1.1,a);
    c+=vec3(.32,.66,.69)*bell((ray.y-.025)/.068);
    c+=vec3(.21,.15,.105)*pow(max(dot(ray,normalize(vec3(-.26,.74,-1))),0.),46.);
    return mix(c,vec3(.43,.66,.73)+.56*c,day);
}
vec3 shine(vec3 n,vec3 d){
    vec3 v=reflect(d,n);
    float fres=pow(1.-clamp(abs(dot(n,d)),0.,1.),3.);
    float rim=bell((v.y-.53)/.22);
    vec3 c=vec3(.011,.08,.145)+vec3(.66,.78,.70)*fres+vec3(.31,.61,.59)*rim;
    c+=vec3(.94,.89,.735)*pow(max(dot(v,normalize(vec3(-.48,.6,-1))),0.),13.);
    c+=vec3(.17,.51,.62)*pow(max(dot(v,normalize(vec3(.72,-.34,.42))),0.),5.);
    c+=vec3(.39,.66,.66)*bell((v.y+.77)/.12);
    c+=vec3(.5,.38,.22)*bell((v.x+.2)/.07)*bell((v.y-.57)/.6);
    c+=vec3(.2,.21,.16)*bell((v.x+.41)/.15)*bell((v.y+.14)/.74);
    return c;
}
float smoothMin(float a,float b,float k){
    float h=clamp(.5+.5*(b-a)/k,0.,1.);
    return mix(b,a,h)-k*h*(1.-h);
}
float crown(vec3 p,float t){
    float r=length(p.xz);
    float a=atan(p.z,p.x);
    float u=clamp(t/.355,0.,1.);
    float v=sin(u*3.141593);
    float points=pow(.5+.5*cos(8.*a+.32*sin(3.*a)),2.);
    float h=(.143+.166*points+.046*sin(a*5.+1.6))*v;
    float radius=.094+.83*t+.13*p.y+.78*p.y*p.y+.012*sin(3.*a+u);
    float w=.013+.040*bell(p.y/.05)+.009*points*bell((p.y-h)/.018);
    float shell=-smoothMin(w-abs(r-radius),.36*(h-p.y),.020);
    float stem=length(vec2(r,p.y*.30))-.104*bell((t-.340)/.088);
    return smoothMin(shell,stem,.024);
}
void bead(vec3 o,vec3 d,vec3 pos,float size,float stretch,inout float stop,inout vec3 norm){
    vec3 m=vec3(1.,1./stretch,1.);
    vec3 ds=d*m,u=(o-pos)*m;
    float b=dot(u,ds),a=dot(ds,ds),q=b*b-a*(dot(u,u)-size*size);
    if(q<=0.)return;
    float dist=(-b-sqrt(q))/a;
    if(dist>ff_near&&dist<stop){
        norm=normalize((u+ds*dist)*m);
        stop=dist;
    }
}
vec4 sampleLake(vec2 uv,float t){
    vec3 o=ff_ray_origin(uv),v=ff_ray_vector(uv);
    float z=ff_depth(uv);
    vec3 d=normalize(v);
    if(v.y>=-.001)return getFromColor(uv);
    float g=-o.y/v.y;
    float limit=z>0.?z*length(v):10000.;
    vec3 p=ff_world_at(uv,g);
    vec2 e=vec2(.003,0.);
    vec2 land=p.xz;
    vec2 slope=vec2(wave(land-e.xy,t)-wave(land+e.xy,t),wave(land-e.yx,t)-wave(land+e.yx,t))/.006;
    float drift=.006*sin(26.*p.z+5.*p.x)+.004*sin(19.*p.z-14.*p.x);
    vec3 n=normalize(vec3(slope.x+.34*drift,1.,slope.y+drift));
    vec3 ray=reflect(d,n);
    vec3 c=sky(ray);
    c+=vec3(.273,.493,.492)*min(1.,length(slope)*1.45);
    c+=vec3(.25,.44,.42)*pow(max(0.,1.-abs(dot(d,n))),4.);
    c+=vec3(.18,.14,.11)*bell((ray.x+.153)/.015)*bell((ray.y-.195)/.065)*smoothstep(.5,.76,haze(vec2(p.x*.61,p.z*11.)));
    vec3 pos=t<.105?vec3(0,.118-4.25*t-4.8*t*t,0):vec3(.052*t,.51-10.45*sq(t-.464),0.);
    float rad=t<.105?.081:.065;
    float stretch=t<.105?1.49:1.07+.55*smoothstep(.08,.2,abs(t-.464));
    float alpha=smoothstep(-.3333,-.227,t);
    if(t<.75&&t>-.333&&pos.y>-.11){
        float stop=200.;
        vec3 rn=vec3(0);
        bead(p,ray,pos,rad,stretch,stop,rn);
        if(stop<5.&&ray.y>0.)c=mix(c,shine(rn,ray),.54*alpha*(1.-smoothstep(.3,1.04,length(p.xz))));
    }
    float finish=min(limit,g*length(v));
    if(limit<g*length(v))c=getFromColor(uv).rgb;
    if(t>=.75||t<=-.333)return vec4(c,1.);
    float stop=finish;
    vec3 m=vec3(0);
    bead(o,d,pos,rad,stretch,stop,m);
    if(t>.105&&t<.57){
        for(int i=0;i<8;i++){
            float angle=.785398*float(i);
            vec2 dir=vec2(cos(angle),sin(angle));
            float j=hash(vec2(float(i),3.51));
            float k=hash(vec2(float(i),1.2));
            float life=.42+.126*j;
            float height=(.31+.27*k)*(1.-sq((t-.068)*2./life-1.));
            float w=.016+.014*j;
            vec2 q=dir*(.14+(.97+.26*k)*t);
            vec3 loc=vec3(q.x,height,q.y);
            bead(o,d,loc,w*smoothstep(.105,.161,t),1.24,stop,m);
        }
    }
    if(stop<finish)c=mix(c,shine(m,d)+vec3(.05,.092,.113),alpha);
    if(t>0.&&t<.48){
        float b=dot(o.xz,d.xz),a=dot(d.xz,d.xz);
        float delta=b*b-a*(dot(o.xz,o.xz)-.2304);
        if(delta>0.){
            float u=max((-b-sqrt(delta))/a,ff_near*length(v));
            float end=min((-b+sqrt(delta))/a,stop);
            u=max(u,(.43-o.y)/d.y);
            for(int i=0;i<95&&u<end;i++){
                vec3 x=o+u*d;
                float s=crown(x,t);
                if(s<.0009){
                    vec2 h=vec2(.0017,0);
                    vec3 normal=normalize(vec3(crown(x+h.xyy,t)-crown(x-h.xyy,t),crown(x+h.yxy,t)-crown(x-h.yxy,t),crown(x+h.yyx,t)-crown(x-h.yyx,t)));
                    float cap=mix(1.-smoothstep(.375,.462,t),1.-smoothstep(.24,.345,t),smoothstep(.1,.16,length(x.xz)));
                    float fade=smoothstep(-.006,.046,x.y)*cap;
                    c=mix(c,shine(normal,d)+vec3(.14,.15,.128)*smoothstep(.02,.27,x.y),.89*fade);break;
                }
                u+=s*.64;
            }
        }
    }
    return vec4(c,1.);
}
vec4 transition(vec2 uv){
    float t=wet>.5?u_time-.333333:-1.;
    vec2 h=vec2(.25,-.25)/u_resolution;
    return .25*(sampleLake(uv+h.xx,t)+sampleLake(uv+h.xy,t)+sampleLake(uv+h.yx,t)+sampleLake(uv+h.yy,t));
}
