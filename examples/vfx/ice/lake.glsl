float span(vec2 p,vec2 a,vec2 b){
 vec2 d=b-a;
 return length(p-a-d*clamp(dot(p-a,d)/dot(d,d),0.,1.));
}
vec4 shade_custom(){
 vec2 p=v_world_pos.xz;
 float r=length(p), f=float(u_frame);
 float a=exp(-.18*r*r);
 vec3 plain=mix(vec3(.005,.009,.023)+vec3(.006,.018,.032)*a,vec3(.39,.47,.56),sun);
 if (activeFx==0. || f<.5 || f>=81. || r>3.35) return vec4(plain,1.);
 float rise=smoothstep(.0,12.,f)*(1.-smoothstep(48.,80.,f));
 float reach=2.24*smoothstep(.0,23.,f)*(1.-smoothstep(57.,81.,f));
 float theta=atan(p.y,p.x)+.33;
 float th=abs(mod(theta+.523599,1.047198)-.523599);
 vec2 q=vec2(cos(th),sin(th))*r;
 float b=span(q,vec2(0,0),vec2(2.08,0));
 b=min(b,span(q,vec2(.64,0),vec2(1.3,.62)));
 b=min(b,span(q,vec2(1.2,0),vec2(1.72,.495)));
 b=min(b,span(q,vec2(1.39,0),vec2(1.85,.443)));
 b=min(b,span(q,vec2(1.7,0),vec2(1.91,.206)));
 b=min(b,span(q,vec2(1.62,.394),vec2(1.81,.394)));
 b=min(b,span(q,vec2(1.11,.44),vec2(1.41,.44)));
 b=min(b,abs(abs(q.x-.976)+q.y*1.27-.287)*.63);
 float ff=ff_fbm(vec3(p*6.,.2));
 float rf=ff_noise(vec3(p*27.,.2));
 float u=1.-smoothstep(reach-.11,reach+.03,r+.1*(ff-.5));
 float edge=exp(-b*87.)+.16*exp(-b*15.);
 float snow=u*(edge*(.28+rf)+.31*exp(-b*9.)*smoothstep(.28,.75,ff+rf*.25));
 float gap=abs(r-reach-.044*sin(6.*theta));
 float wave=exp(-55.*gap)*(.5+.5*cos(12.*theta))*(1.-smoothstep(13.,24.,f));
 float halo=exp(-r*r*1.45)*(.83+.36*ff)+.36*exp(-pow(2.*abs(r-.75),2.))*rf;
 float shade=exp(-r*r*1.4);
 vec3 color=plain*(1.-.56*shade*rise)+rise*(vec3(.012,.17,.36)*halo+vec3(.19,.68,.91)*(snow*.62+wave*.74));
 return vec4(color,1.);
}
