// iris: a circle centred at u_center (picture uv) in aspect space (x scaled by ratio). u_mode 0 closes: `from`
// inside, radius from the farthest corner to 0; u_mode 1 opens: `to` inside, radius from 0 to the farthest corner.
// u_soft = half-width of the smoothstep edge in picture heights; the radius runs past both ends by u_soft, so
// progress 0 is exactly `from` and progress 1 exactly `to`.
uniform vec2 u_center; // = vec2(0.5, 0.5)
uniform float u_soft; // = 0.02
uniform float u_mode; // = 0.0

vec4 transition(vec2 uv) {
    vec2 a = vec2(ratio, 1.0);
    vec2 c = u_center * a;
    float r0 = max(max(length(c), length(c - vec2(a.x, 0.0))), max(length(c - vec2(0.0, 1.0)), length(c - a)));
    float e = max(u_soft, 1e-5);
    bool opening = u_mode > 0.5;
    float r = mix(r0 + e, -e, opening ? 1.0 - progress : progress);
    float inside = 1.0 - smoothstep(r - e, r + e, length(uv * a - c));
    return opening ? mix(getFromColor(uv), getToColor(uv), inside) : mix(getToColor(uv), getFromColor(uv), inside);
}
