vec4 shade_custom(){
 vec3 d=normalize(v_world_pos-u_view_eye);
 vec2 uv=vec2(.5+atan(d.z,d.x)/6.2831853+1.96/6.2831853,.5-asin(clamp(d.y,-1.,1.))/3.14159265);
 return vec4(exp2(texture(u_tex0,uv).rgb*8.)-1.,1.);
}
