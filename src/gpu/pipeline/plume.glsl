in vec2 v_uv;
layout(location=0) out vec4 out_hdr;
uniform sampler2D u_scene, u_depth, u_base;
uniform vec3 u_source, u_fire, u_view_eye, u_view_right, u_view_up, u_view_back;
uniform vec2 u_view_size;
uniform float u_view_focal, u_view_near, u_width, u_light, u_fade;
uniform int u_steps, u_view_ortho, u_tonemap_sky, u_expose_sky;
uniform float u_exposure;
uniform vec3 u_lights_ambient, u_lights_color[3], u_lights_dir[3];
uniform float u_lights_intensity[3];
uniform int u_num_local;
uniform vec4 u_ll_pos_range[32], u_ll_color_int[32], u_ll_dir_inner[32], u_ll_shadow_outer[32];

const vec3 amber=vec3(1.,.218,.031);
const vec3 offset=vec3(.5,0.,.5);

vec3 smokeLight(vec3 p) {
    vec3 light=u_lights_ambient;
    for(int i=0;i<3;i++) {
        float shadow=sampleGrid(u_field,p+.12*u_lights_dir[i]).z;
        light+=u_lights_color[i]*u_lights_intensity[i]*exp(-6.*shadow);
    }
    vec3 world=(p-offset)*u_width+u_source;
    for(int i=0;i<u_num_local;i++) {
        vec3 d=world-u_ll_pos_range[i].xyz;
        float r=length(d);
        float a=max(0.,1.-r/u_ll_pos_range[i].w);
        float outer=u_ll_shadow_outer[i].x;
        if(outer> -1.5) {
            float cone=dot(d/max(r,.001),u_ll_dir_inner[i].xyz);
            a*=clamp((cone-outer)/max(.0001,u_ll_dir_inner[i].w-outer),0.,1.);
        }
        light+=u_ll_color_int[i].rgb*(u_ll_color_int[i].w*a*a/(.1+r*r));
    }
    return .115*light;
}

void main() {
    ivec2 px=ivec2(gl_FragCoord.xy);
    vec4 scene=texelFetch(u_scene,px,0);
    vec4 g=texelFetch(u_depth,px,0);
    vec2 s=(v_uv-.5)*u_view_size/u_view_focal;
    vec3 axis=u_view_right*s.x+u_view_up*s.y;
    vec3 eye=u_view_eye+(u_view_ortho!=0?axis:vec3(0.));
    vec3 ray=u_view_ortho!=0?-u_view_back:axis-u_view_back;
    float scale=length(ray)/u_width;
    vec3 dir=normalize(ray);
    vec3 origin=(eye-u_source)/u_width+offset;
    float surface=abs(g.w)>0.?scale/abs(g.w):1.e20;

    // The last mip measures the mean reaction rate, including cells hidden by the camera.
    if(u_light>0. && abs(g.w)>0.) {
        float rate=textureLod(u_field,vec2(.5),16.).w;
        rate*=u_atlas.x*u_atlas.y/(2.*pow(float(u_n),3.));
        vec3 toFire=u_fire-(origin+dir*surface);
        float r=length(toFire);
        vec3 n=u_view_right*g.x+u_view_up*g.y+u_view_back*g.z;
        float incidence=max(0.,dot(n,toFire)/max(r,.001));
        float spill=u_fade*u_light*rate*22.*incidence*(1.-smoothstep(.65,1.6,r))/(.085+r*r);
        scene.rgb+=texelFetch(u_base,px,0).rgb*amber*spill;
    }
    out_hdr=scene;

    vec3 inv=1./mix(dir,vec3(1.e-7),lessThan(abs(dir),vec3(1.e-7)));
    vec3 a=-origin*inv, b=(vec3(1,2,1)-origin)*inv;
    vec3 lo=min(a,b), hi=max(a,b);
    float enter=max(max(lo.x,lo.y),max(lo.z,u_view_near*scale));
    float stop=min(min(hi.x,hi.y),min(hi.z,surface));
    if(enter>=stop) return;
    float ds=(stop-enter)/float(u_steps);
    float jitter=fract(52.9829189*fract(dot(gl_FragCoord.xy,vec2(.06711056,.00583715))));
    float trans=1.;
    vec3 sum=vec3(0.);
    for(int i=0;i<u_steps && trans>.003;i++) {
        vec3 p=origin+dir*(enter+(float(i)+jitter)*ds);
        vec4 c=sampleGrid(u_field,p);
        float h=c.y+.32*c.w;
        float glow=smoothstep(.13,.61,h);
        float density=9.*c.z+8.*glow;
        if(density<.0005) continue;
        float alpha=1.-exp(-u_fade*density*ds);
        vec3 fire=mix(vec3(1.,.018,.001),vec3(1.,.15,.007),smoothstep(.25,.87,h));
        fire=mix(fire,vec3(1.,.58,.089),smoothstep(.84,1.9,h));
        vec3 lit=glow<.999?smokeLight(p):vec3(0.);
        sum+=trans*alpha*mix(lit,fire*min(10.,h*h*4.9),glow);
        trans*=1.-alpha;
    }
    // At z=0 the final grade exposes only the physical sky / HDRI and skips the tone curve for a display background.
    if(g.w==0.) {
        if(u_expose_sky==0) sum*=u_exposure;
        if(u_tonemap_sky==0) sum=tone_color(sum);
    }
    out_hdr=vec4(sum+trans*scene.rgb,1.-trans*(1.-scene.a));
}
