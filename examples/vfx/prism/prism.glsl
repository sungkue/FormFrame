float sat(float x){return clamp(x,0.,1.);}
float rise(float a,float b,float x){return smoothstep(a,b,x);}
float fall(float a,float b,float x){return 1.-smoothstep(a,b,x);}
float bell(float x){return exp(-x*x);}
float seed(float x){return fract(sin(7.69+x*38.71)*32141.215);}
mat2 turn(float a){return mat2(cos(a),sin(a),-sin(a),cos(a));}
vec3 ice=vec3(.32,.77,1.);
vec3 gold=vec3(1.,.68,.3);
vec3 pearl=vec3(1.,.94,.78);
vec3 lilac=vec3(.58,.37,1.);

vec3 prismBand(float x){
    vec3 c=mix(vec3(1.,.1,.21), vec3(1.,.55,.08),rise(.02,.22,x));
    c=mix(c,vec3(1.,.92,.33),rise(.22,.36,x));
    c=mix(c,vec3(.08,1.,.86),rise(.36,.53,x));
    c=mix(c,vec3(.06,.57,1.),rise(.54,.71,x));
    c=mix(c,vec3(.42,.15,1.),rise(.71,.89,x));
    return mix(c,vec3(.94,.23,1.),rise(.88,1.,x));
}
float flare(vec2 p,float s){
    p/=s;
    vec2 w=abs(p);
    float r=length(p);
    float aa=.83/(s*u_resolution.y);
    return 2.4*bell(r/.15)+.41*bell(r/.52)+
        1.45*bell(w.x/(aa+.053/(1.+w.y*8.)))*bell(w.y*1.17)+
        1.4*bell(w.y/(aa+.043/(1.+w.x*7.)))*bell(.86*w.x);
}

float shard(vec2 p,float lengthY,float width){
    float d=abs(p.x)/width+abs(p.y)/lengthY;
    float aa=.72/(width*u_resolution.y);
    return fall(1.-aa,1.+aa,d)*(.58+.8*step(p.x,0.)+.37*step(0.,p.y));
}


// Intersect a parallel camera ray with the supporting planes of each cut.
vec3 crystal(vec2 uv,float angle,float charge,float f){
    vec2 p=turn(.32+.052*sin(f*.043))*uv;
    float nx=8.,bx=-8.,nx2=8.;
    vec3 normal=vec3(0.),back=vec3(0.);
    for(int i=0;i<24;i++){
        float t=float(i);
        float a=angle+t*.785398+(i>=8?.392699:0.);
        float y=i<8?0.:i<16?.523:-.502;
        vec3 n=vec3(cos(a),y,sin(a));
        n.yz=turn(.18)*n.yz;
        float cut=i<8?.113:i<16?.17:.16;
        float z=(cut-dot(p,n.xy))/(n.z+1.e-6);
        if(n.z>0.){
            if(z<nx){nx2=nx; nx=z;normal=n;}
            else nx2=min(nx2,z);
        }else if(z>bx){bx=z;back=n;}
    }
    float span=nx-bx;
    float stroke=.75/u_resolution.y;
    float edge=span/max(1.,length(normal.xy/max(.001,normal.z)-back.xy/min(-.001,back.z)));
    if(edge < -stroke*2.||nx<-.26||bx>.26||span<-.012)return vec3(0.);
    float ridge=(nx2-nx)*abs(normal.z);
    float l=dot(normal,vec3(-.53,.72,.43));
    float k=dot(back,vec3(.7,.4,-.5));
    float h=p.y+.03;
    float dark=bell((l-.2)/.42);
    float caustic=bell((h+.7*p.x+.13*back.x-.15*normal.y+.1*sin(.083*f))/.053);
    float fringe=bell((h-.47*normal.x*p.x+.24*sin(.054*f-1.6)+.03*back.z)/.009);
    vec3 c=mix(ice,lilac,sat(.32-.49*l+.35*back.x))*(.019+.59*l*l+.041*k);
    vec2 st=vec2(dot(p,normal.xy),dot(p,back.xy));
    float s=st.x-.63*st.y+.22*bx+.24*normal.y+.35*back.y;
    c+=mix(ice,pearl,sat(l+.2))*.56*bell((s+.12+.056*sin(f*.085))/.049);
    c+=.5*vec3(.14,.49,1.)*bell((p.y-.6*st.y+.3*bx+.32*k-.21)/.016);
    c+=.66*prismBand(sat(.63+2.*(s+normal.y)))*bell((s-.04)/.016);
    c+=.23*vec3(.04,.12,.43)*dark;
    c+=(ice*.71+vec3(.23,.54,.7)*k)*caustic;
    c+=prismBand(sat(.34+l*.7-.55*k))*(fringe+.35*bell((p.y-.18*normal.x)/.028));
    c+=gold*pow(sat(k),8.)*.8;
    c+=ice*(.58*bell(ridge/.0015)+.2*bell(edge/.014));
    c+=mix(ice,pearl, sat(.17+normal.y*2.))*(1.45*bell(edge/.0023));
    c+=mix(ice,gold,sat(.5+4.*p.y))*.76*bell((edge-.007)/.0011);
    c*=mix(vec3(.33,.57,1.),vec3(1.14,1.09,1.),rise(-.31,.42,k-.3*l));
    c+=.57*ice*bell((p.y+.31*normal.y-.51*st.y+.26*sin(f*.076))/.006);
    c+=charge*(prismBand(sat(.33-h*4.))*.86*bell((uv.y+.014*back.x)/.021)+pearl*1.4*bell((uv.y+.007*back.x)/.0031));
    c+=charge*.33*ice*bell(length(p)/.112);
    return c*rise(-stroke,stroke,edge);
}

vec4 transition(vec2 uv){
    vec3 bg=getFromColor(uv).rgb;
    float f=108.*progress;
    vec2 p=(uv-origin)*vec2(ratio,1.);
    float up=rise(1.,25.,f);
    float down=fall(72.,104.,f);
    float spark=rise(24.,28.,f)*fall(37.,49.,f)*bell((f-32.)/6.);
    float fire=rise(22.,29.,f)*fall(51.,70.,f);
    float size=.35+.65*sqrt(up*down)+.052*spark;
    float a=.014*f-.1+.64*(1.-up)+.68*(1.-down);
    vec3 c=vec3(0.);
    if(up*down>0.){
        vec2 w=turn(.32+.052*sin(f*.043))*p;
        c+=up*down*vec3(.052,.11,.245)*bell(length(w*vec2(1.56,1.))/.31);
        if(length(p)<size*.41){
            vec2 stepPx=vec2(.28,-.28)/u_resolution.y;
            c+=.25*up*down*(crystal((p+stepPx)/size,a,fire,f)+crystal((p-stepPx)/size,a,fire,f)
                           +crystal((p+stepPx.xx)/size,a,fire,f)+crystal((p-stepPx.xx)/size,a,fire,f));
        }
        for(int i=0;i<2;i++){
            float j=2.*float(i)-1.;
            vec2 cap=w-size*vec2(.0,j*(.322-.003*j)*cos(.18));
            float pulse=bell((f-(36.-8.*j))/7.)+.29;
            c+=ice*up*down*pulse*flare(turn(-.15)*cap,.067);
        }
        for(int i=0;i<6;i++){
            float j=float(i);
            float signY=i<3?1.:-1.;
            float b=j*2.0944+.033*f;
            vec2 center=vec2(.205*cos(b),signY*(.236+.056*sin(b)-.065*(1.-up)+.10*(1.-down)));
            vec2 v=w-center*size;
            float r=.77+.28*sin(b);
            float powr=up*down*(.46+.35*cos(b+.7))*(1.+spark);
            c+=powr*(ice*.71*shard(v,.043*r,.011*r)+gold*.89*shard(v,.033*r,.006*r)+ice*.49*bell(length(v)/.018));
            c+=powr*ice*shard(v-vec2(0.,signY*.055*r),.01,.0029);
            c+=powr*pearl*.41*flare(v,.028);
        }
    }
    vec2 incoming=turn(.194)*(p+vec2(.113,-.001));
    float u=-incoming.x;
    float front=.62*(1.-rise(6.,24.,f));
    float tail=.64*fall(43.,66.,f);
    float beam=rise(6.,16.,f)*fall(63.,71.,f)*rise(front-.05,front+.008,u)*fall(tail*.59,tail+.001,u);
    float y=incoming.y;
    float fil=.6+.4*cos(24.*u+f*.4);
    c+=beam*(pearl*(2.27*bell(y/.0026)+.91*bell(y/.0064))+gold*(.53*bell(y/.016)+.17*bell(y/.048)));
    float tw=u*10.+f*.108;
    c+=beam*gold*.69*bell((abs(y)-.009-u*.017)/.0011)*fil;
    c+=beam*gold*.77*bell((y-(.005+u*.092)*cos(tw))/.0014);
    c+=beam*pearl*.39*bell((y+(.005+u*.082)*cos(tw))/.0011);
    c+=rise(9.,16.,f)*fall(24.,26.,f)*pearl*flare(incoming+vec2(front,0.),.048);
    c+=fire*pearl*flare(turn(-.21)*(p+vec2(.109,0.)),.075);
    vec2 q=p-vec2(.1,.001);
    float bloom=rise(24.,37.,f)*fall(60.,84.,f);
    for(int i=0;i<7;i++){
        float j=float(i)/6.;
        float rot=(.487-.87*j)*(.82+.18*rise(28.,47.,f)+.12*rise(53.,77.,f))+.027*cos(.1*f+2.5*j);
        vec2 ray=turn(-rot)*q;
        float x=ray.x;
        float len=.507+.218*seed(float(i)+7.)+.09*bell((j-.5)*4.)-.044*mod(float(i),2.);
        float tip=len*rise(24.+j*3.,39.+j*5.,f);
        float cut=len*rise(57.+4.*j,80.+j*5.,f);
        float v=sat(x/len);
        float amp=rise(25.,32.,f)*fall(65.,84.,f)*rise(cut-.03,cut+.035,x)*fall(.72*tip,tip+.002,x);
        float r=abs(ray.y);
        float w=.0013+.061*v*sqrt(max(0.,1.-v))*fall(.9*tip,tip+.003,x);
        vec3 hue=prismBand(j);
        float wave=sat(.5+.5*cos(22.*v-f*.32+8.*j));
        c+=amp*(hue*(1.11*bell(r/w)+.33*bell(r/(.012+.029*v))+1.28*bell(r/.0025))+.51*pearl*bell(r/.0018));
        c+=amp*hue*.58*bell((r-w)/.0012);
        c+=amp*hue*.34*bell((r-w*1.7)/.0011)*wave;
        float gleam=rise(33.+j*8.,52.+j*8.,f);
        vec2 point=ray-vec2(len*gleam,0.);
        c+=.73*(hue+.13)*flare(point,.028)*rise(.24,.65,gleam)*fall(.81,1.,gleam);
    }
    c+=(fire+.82*spark)*pearl*flare(turn(-.05)*q,.12+.045*spark);
    c+=fire*ice*.5*bell(length(q)/.119);
    c+=bloom*pearl*.04*bell(length(q)/.23);
    for(int i=0;i<106;i++){
        float n=float(i);
        float h=seed(n+266.);
        float age=(f-(i<24?11.:i<53?9.:26.)-seed(n)*29.)/(20.+29.*h);
        if(age<0.||age>1.)continue;
        float t=seed(n+75.);
        float angle=.61-1.13*t;
        float len=(.31+.44*seed(n+79.))*(1.-(1.-age)*(1.-age));
        vec2 z=turn(-angle)*q-vec2(len,0.);
        if(i<24)z=incoming+vec2(.605*(1.-age),(.50-t)*.13);
        if(i>=24&&i<53)z=turn(.35)*p-vec2((t-.5)*.55,sign(h-.5)*(.12+.25*age));
        if(abs(z.y)>.09||abs(z.x)>.09)continue;
        float scint=rise(.02,.33,age)*fall(.62,1.,age)*(.59+.40*cos(11.*age+n));
        float r=.0013+.0021*h;
        vec3 tint=i<24?gold:i<53?ice:prismBand(t);
        c+=scint*(tint+.25)*(1.6*bell(length(z)/r)+.34*bell(length(z)/(.012*h+.002)));
        if(i%8==0)c+=scint*(tint+.39)*flare(turn(angle+.21)*z,.015+.012*h);
    }
    return vec4(bg+(1.-bg)*(1.-exp(-gain*c)),1.);
}
