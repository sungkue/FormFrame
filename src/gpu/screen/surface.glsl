uniform vec3 ff_roots[64];
uniform int ff_actor_count;
float ff_particles(vec3 p,float radius,float blend) {
    float d=1e15;
    for(int i=0;i<ff_actor_count;++i) {
        float b=distance(p,ff_roots[i])-radius;
        float h=clamp(0.5+0.5*(b-d)/max(blend,1e-8),0.0,1.0);
        d=mix(b,d,h)-max(blend,0.0)*h*(1.0-h);
    }
    return d;
}
vec3 ff_lit_at(vec3 worldPoint, vec3 albedo, float rough, float metal, vec3 n) {
    return ff_surface_at(worldPoint - u_render_origin, albedo, clamp(rough,0.001,1.0), clamp(metal,0.0,1.0), n);
}
vec3 ff_lit(vec3 albedo, float rough, float metal, vec3 n) {
    vec2 uv = vec2(v_uv.x, 1.0 - v_uv.y);
    float d = ff_depth(uv);
    return ff_lit_at(ff_world_at(uv, d > 0.0 ? d : 1.0), albedo, rough, metal, n);
}
vec3 ff_display(vec3 c) {
    c = max(c, vec3(0.0));
    return mix(12.92*c, 1.055*pow(c,vec3(1.0/2.4))-0.055, step(vec3(0.0031308),c));
}
vec3 ff_glass(vec3 incident, vec3 normal, vec3 ior, float rough) {
    vec3 i = normalize(incident), n = normalize(normal);
    bool entering = dot(i,n) <= 0.0;
    if (!entering) n = -n;
    ior = max(ior,vec3(1.0));
    vec3 reflected = ff_env(reflect(i,n),rough);
    vec3 eta = entering ? 1.0/ior : ior;
    vec3 f = (ior-1.0)/(ior+1.0);
    f = f*f;
    f += (1.0-f)*pow(clamp(1.0+dot(i,n),0.0,1.0),5.0);
    vec3 color = reflected;
    for (int k=0;k<3;++k) {
        vec3 t = refract(i,n,eta[k]);
        if (dot(t,t)>0.0) color[k] = mix(ff_env(t,rough)[k],reflected[k],f[k]);
    }
    return color;
}
