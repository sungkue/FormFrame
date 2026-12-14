// March only the author's field. Scene depth limits the primary ray, not reflections.
vec4 ff_trace(vec2 uv, float farM, vec3 albedo, float rough, float metal, int bounces) {
    vec3 org=ff_ray_origin(uv), ray=ff_ray_vector(uv);
    float scale=length(ray);
    ray/=scale;
    vec3 sum=vec3(0.0), gain=vec3(1.0);
    float depth=ff_depth(uv);
    float limit=depth>0.0?min(depth*scale,farM):farM;
    float start=ff_near*scale;
    bounces=clamp(bounces,0,4);
    rough=clamp(rough,0.001,1.0);
    metal=clamp(metal,0.0,1.0);
    for(int k=0;k<=bounces;++k) {
        float s=start, eps=0.00001;
        bool hit=false;
        for(int stepId=0;stepId<128 && s<limit;++stepId) {
            float delta=ff_sdf(org+ray*s);
            eps=max(0.00001,s*0.00005);
            if(abs(delta)<eps) {hit=true;break;}
            s+=abs(delta)*0.9;
        }
        if(!hit) {
            if(k==0)return getFromColor(uv);
            sum+=gain*ff_env(ray,rough);
            break;
        }
        vec3 p=org+ray*s;
        if(k==0) ff_tag(1,0,s/scale);
        vec2 e=vec2(eps,0.0);
        vec3 n=normalize(vec3(ff_sdf(p+e.xyy)-ff_sdf(p-e.xyy),
                              ff_sdf(p+e.yxy)-ff_sdf(p-e.yxy),
                              ff_sdf(p+e.yyx)-ff_sdf(p-e.yyx)));
#ifdef FF_SOLID_GLASS
        if (glass > 0.5) return vec4(ff_display(ff_glass(ray,n,ior_rgb,rough)*u_exposure),1.0);
#endif
        if(dot(n,ray)>0.0)n=-n;
        vec3 dir=reflect(ray,n);
        vec3 f0=mix(vec3(0.04),albedo,metal);
        vec3 fres=f0+(1.0-f0)*pow(clamp(1.0+dot(n,ray),0.0,1.0),5.0);
        vec3 lit=shade_surface(p-u_render_origin,n,-ray,albedo,rough,metal,1.0,vec3(0.0),0.04,0.0,
            0,0.0,0.0,vec3(0.0),0.0,0.0,vec3(0.0),0.0,0.0,vec3(0.0),dir_shadow_vis(p-u_render_origin,n),0.0);
        vec3 w=k==bounces ? vec3(0.0) : fres*(1.0-rough);
        sum+=gain*max(lit-w*ff_env(dir,rough),vec3(0.0));
        gain*=w;
        if(max(gain.x,max(gain.y,gain.z))<0.0001)break;
        org=p+n*(4.0*eps);ray=dir;start=0.0;limit=farM;
    }
    return vec4(ff_display(sum*u_exposure),1.0);
}
