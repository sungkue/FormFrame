float filament(float x,float s){return exp(-abs(x)/max(.004,s));}
vec4 shade_custom(){
 float f=float(u_frame);
 float al=smoothstep(3.,18.,f)*(1.-smoothstep(47.,71.,f));
 float u=v_uv0.x, v=v_uv0.y;
 float speed=u*36.-f*.54;
 float w=sin(3.14159*u);
 float fg=ff_fbm(vec3(u*14.-.23*f,v*1.8,v_color.r));
 float y=v-.42-.09*sin(13.*u+f*.09)-.21*(fg-.5);
 float core=filament(y,.045)*(.8+.45*sin(speed*.4));
 float small=filament(y-.25+.095*sin(u*15.-.1*f),.018)+.75*filament(y+.18+.09*sin(9.*u),.021);
 float fine=filament(y-.086,.018)*(.45+.55*fg);
 float noise=.55+.44*sin(8.*u+f*.1);
 float smoke=filament(y,.26)*(.07+fg*.48);
 vec3 c=vec3(.05,.43,.88)*smoke+vec3(.45,1.4,1.6)*(core+.63*small+.56*fine);
 c*=smoothstep(.0,.18,min(v,1.-v));
 return vec4(c,al*pow(max(.0,w),.57)*(.65+.44*noise));
}
