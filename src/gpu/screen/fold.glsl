// fold: the picture folds like a sheet from its right edge toward the left and uncovers `to`.
// Crease at x = c = 1 - progress (picture uv); x >= c shows `to`; the folded flap covers [2c - 1, c] and shows the
// page back u_back, darkened toward its free edge by u_shade; left of the flap `from` shows with the flap's shadow
// (strength u_shade, fading in over progress 0..0.1).
uniform vec3 u_back; // = vec3(1.0, 1.0, 1.0)
uniform float u_shade; // = 0.25

vec4 transition(vec2 uv) {
    float c = 1.0 - progress;
    if (uv.x >= c) return getToColor(uv);
    float edge = 2.0 * c - 1.0;
    if (uv.x >= edge) return vec4(u_back * (1.0 - u_shade * (c - uv.x) / (1.0 - c + 1e-4)), 1.0);
    float lift = min(progress * 10.0, 1.0);
    return vec4(getFromColor(uv).rgb * (1.0 - 0.5 * u_shade * lift * exp(-40.0 * (edge - uv.x))), 1.0);
}
