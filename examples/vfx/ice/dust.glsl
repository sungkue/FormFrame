vec4 shade_custom(){
 vec3 c=mix(vec3(.29,1.57,2.28),vec3(5.4,1.87,.34),v_color.r);
 float sparkle=pow(.5+.5*sin(v_color.g*25.+u_time*11.),3.);
 float cut=abs(dot(normalize(v_world_norm),normalize(u_view_eye-v_world_pos)));
 return vec4(c*(.48+.41*cut+sparkle*.94),1.-smoothstep(.1,1.34,v_uv0.y));
}
