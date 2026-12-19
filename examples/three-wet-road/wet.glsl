vec4 shade_custom(){
 vec3 p=v_world_pos;
 vec2 uv=vec2(p.x*.25-p.z*.0553,p.z*.25);
 vBumpMapUv=uv;
 float rough=texture(u_tex1,uv).g*.8;
 vec3 oldN=vec3(0,1,0);
 vec3 n=normalize(mix(oldN,perturbNormalArb(p,oldN,dHdxy_fwd(),1.),smoothstep(.045,.32,rough)));
 vec3 t=texture(u_tex0,uv).rgb;
 vec3 color=ff_lit(pow(t,vec3(2.2))*vec3(.296,.31,.332),rough,0.,n);
 float wet=1.-smoothstep(.09,.8,rough);
 float f=.085+.85*pow(1.-max(0.,dot(oldN,normalize(u_view_eye-p))),4.);
 vec2 r=gl_FragCoord.xy/u_view_size+vec2(.048,-.29)*(pow(t.r,2.2)-.16)*rough;
 vec3 reflection=vec3(0);
 for(int i=-4;i<=4;i++){
  vec2 coord=clamp(r+vec2(.001,-.012)*float(i)*rough,.001,.999);
  reflection+=pow(texture(u_tex2,coord).rgb,vec3(2.2))/9.;
 }
 ff_out_rough=rough;
 return vec4(color*(1.-wet*.58)+reflection*f*(.044+.94*wet)*mirror_gain,1.);
}
