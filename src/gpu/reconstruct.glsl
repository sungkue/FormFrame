// Catmull-Rom interpolation limited to the central samples at each axis.
// A bright wire must not create a dark fringe in the adjacent sky.
vec3 ff_cubic_axis(vec3 a, vec3 b, vec3 c, vec3 d, float t) {
    vec3 v = b + 0.5*t*((c-a) + t*((2.*a-5.*b+4.*c-d) + t*(3.*(b-c)+d-a)));
    return clamp(v, min(b,c), max(b,c));
}
vec3 ff_cubic_rgb(sampler2D img, vec2 uv) {
    ivec2 size = textureSize(img, 0);
    vec2 p = clamp(uv*vec2(size)-0.5, vec2(0.), vec2(size-1));
    ivec2 base = ivec2(p);
    vec2 t = fract(p);
    ivec4 xs = clamp(base.x+ivec4(-1,0,1,2), 0, size.x-1);
    vec3 rows[4];
    for (int i=0; i<4; ++i) {
        int y = clamp(base.y+i-1, 0, size.y-1);
        rows[i] = ff_cubic_axis(texelFetch(img,ivec2(xs.x,y),0).rgb,
            texelFetch(img,ivec2(xs.y,y),0).rgb,
            texelFetch(img,ivec2(xs.z,y),0).rgb,
            texelFetch(img,ivec2(xs.w,y),0).rgb, t.x);
    }
    return ff_cubic_axis(rows[0],rows[1],rows[2],rows[3],t.y);
}
