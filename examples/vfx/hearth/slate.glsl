// Fine engraved slate stays on the physical floor. Sky and bowl have no inlay.
float gapLine(float d,float w,float aa) {
    return 1.-smoothstep(w,w+aa,abs(d));
}
vec4 transition(vec2 uv){
    vec3 base=getFromColor(uv).rgb;
    float z = ff_depth(uv);
    vec3 p=ff_world_at(uv,z);
    float r=length(p.xz);
    float a=atan(p.z,p.x);
    float grain=.5+.5*sin(p.z*83.+3.3*sin(28.*p.x)+4.*sin(10.*p.z));
    vec3 blue=vec3(.048,.078,.157);
    if(z<=0. || r>22.) return vec4(mix(blue,vec3(.012,.017,.067),smoothstep(.73,1.12,uv.y))+base*smoothstep(.12,.45,base.r),1.);
    vec3 col=base;
    if(abs(p.y+.005)<max(.004,.58*z*length(ff_dy)) && r>1.12) {
        float aa=clamp(z*.0014,.004,.05);
        float spokes=abs(fract(16.*a/6.283185+.5)-.5);
        float sectors=abs(fract(a*8./6.283185+.5)-.5);
        float seam=(1.-smoothstep(2.32,3.,r))*max(gapLine(spokes*r,.004,aa*2.5),gapLine(fract((r-.31)/1.94)-.5,.003,aa));
        float lace=gapLine(r-1.82-.43*pow(1.-2.*spokes,3.),.0016,aa);
        float star=gapLine(r-1.82-.43*pow(2.*spokes,3.),.0016,aa);
        float edge=gapLine(r-2.28,.006,aa)+gapLine(r-2.31,.002,aa);
        float tip=gapLine(1.6*sectors+abs(r-2.32)*.26-.041,.002,aa*.36);
        col+=blue*(.76+.05*grain+.06*sin(r*4.));
        col*=1.-.6*seam;
        col+=vec3(.73,.39,.14)*(.31*(star+lace)+.52*tip+.23*edge);
        col=mix(col,blue+base*smoothstep(.12,.45,base.r),smoothstep(2.,8.,r));
        col*=.52+.48*smoothstep(1.14,1.4,r);
        col += vec3(.028,.056,.103)*exp(-.16*dot(p.xz+vec2(.2,2.),p.xz+vec2(.2,2.)));
    }
    if (p.y>.02 && p.y<.31) col+=vec3(.061,.036,.054);
    return vec4(col*(1.-.24*smoothstep(.25,.7,length(uv-.5))),1.);
}
