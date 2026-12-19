vec4 shade_custom(){
 vec2 q=v_uv0;
 float f=float(u_frame);
 float a=smoothstep(8.,25.,f)*(1.-smoothstep(48.,75.,f));
 float ng=ff_fbm5(vec3(q.x*7.-.14*f,q.y*1.72,f*.016+v_color.r*5.));
 float fade=pow(max(.0,sin(3.14159*q.x)*sin(3.14159*q.y)),1.44);
 float halo=exp(-5.*abs(q.y-.42+.16*(ng-.5)));
 float haze=smoothstep(.36,.75,ng)*fade*.49;
 return vec4(vec3(.053,.29,.49),a*haze*(.31+halo));
}
