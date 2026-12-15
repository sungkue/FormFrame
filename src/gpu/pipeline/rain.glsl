uniform int u_has_rain;
uniform sampler2D u_rain_tex;
uniform vec3 u_rain_lo;     // lower bound (x, z, y), minus u_render_origin
uniform vec2 u_rain_scale;  // texels per metre along x and z
uniform float u_rain_span;  // metres of height in the map

// 1 = open to the sky, 0 = something opaque overhead. world_p is v_world_pos (minus u_render_origin);
// push it ~2 texels (2.0 / u_rain_scale) along the normal so a wall is not sheltered by its own top.
float ff_exposure(vec3 world_p) {
    if (u_has_rain == 0) return 1.0;
    vec2 t = 2.0 + (world_p.xz - u_rain_lo.xy) * u_rain_scale;
    float size = float(textureSize(u_rain_tex, 0).x);
    if (any(lessThan(t, vec2(1.0))) || any(greaterThanEqual(t, vec2(size - 1.0)))) return 1.0;
    ivec2 c = ivec2(t);
    vec2 f = fract(t);
    vec3 wx = vec3(1.0 - f.x, 1.0, f.x);
    vec3 wy = vec3(1.0 - f.y, 1.0, f.y);
    float y = world_p.y + max(2.0 / min(u_rain_scale.x, u_rain_scale.y), 0.02);
    float open = 0.0;
    for (int j = 0; j < 3; j++) {
        for (int i = 0; i < 3; i++) {
            float d = texelFetch(u_rain_tex, c + ivec2(i - 1, j - 1), 0).r;
            // an empty texel is open even below the lowest caster
            if (d >= 1.0 || y >= u_rain_lo.z + (1.0 - d) * u_rain_span) open += wx[i] * wy[j];
        }
    }
    return open * 0.25;
}
