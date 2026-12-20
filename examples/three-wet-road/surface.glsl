// three.js r180 MIT - THREE-LICENSE.txt
vec2 vBumpMapUv;
// Bump Mapping Unparametrized Surfaces on the GPU by Morten S. Mikkelsen
	// https://mmikk.github.io/papers3d/mm_sfgrad_bump.pdf

	// Evaluate the derivative of the height w.r.t. screen-space using forward differencing (listing 2)

	vec2 dHdxy_fwd() {

		vec2 dSTdx = dFdx( vBumpMapUv );
		vec2 dSTdy = dFdy( vBumpMapUv );

		float Hll = 0.004 * texture( u_tex0, vBumpMapUv ).x;
		float dBx = 0.004 * texture( u_tex0, vBumpMapUv + dSTdx ).x - Hll;
		float dBy = 0.004 * texture( u_tex0, vBumpMapUv + dSTdy ).x - Hll;

		return vec2( dBx, dBy );

	}

	vec3 perturbNormalArb( vec3 surf_pos, vec3 surf_norm, vec2 dHdxy, float faceDirection ) {

		// normalize is done to ensure that the bump map looks the same regardless of the texture's scale
		vec3 vSigmaX = normalize( dFdx( surf_pos.xyz ) );
		vec3 vSigmaY = normalize( dFdy( surf_pos.xyz ) );
		vec3 vN = surf_norm; // normalized

		vec3 R1 = cross( vSigmaY, vN );
		vec3 R2 = cross( vN, vSigmaX );

		float fDet = dot( vSigmaX, R1 ) * faceDirection;

		vec3 vGrad = sign( fDet ) * ( dHdxy.x * R1 + dHdxy.y * R2 );
		return normalize( abs( fDet ) * surf_norm - vGrad );

	}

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
