// page_turn: a straight curl line travels from the bottom-right corner to the top-left corner along
// d = normalize(-ratio, 1) (aspect space: x scaled by ratio). Behind the line `to` shows under the curl's shadow
// (fading out over progress 0.9..1); a band u_radius wide (picture heights) ahead of it shows the page back u_back,
// shaded like a cylinder; the rest shows `from`.
uniform float u_radius; // = 0.08
uniform vec3 u_back; // = vec3(0.95, 0.94, 0.9)

vec4 transition(vec2 uv) {
    vec2 d = normalize(vec2(-ratio, 1.0));
    float s = dot(vec2((uv.x - 1.0) * ratio, uv.y), d);
    float r = max(u_radius, 1e-4);
    float q = progress * (length(vec2(ratio, 1.0)) + r) - r;
    if (s < q) {
        float fade = clamp((1.0 - progress) * 10.0, 0.0, 1.0);
        return vec4(getToColor(uv).rgb * (1.0 - 0.45 * fade * exp(-(q - s) / (0.4 * r))), 1.0);
    }
    if (s < q + r) return vec4(u_back * (0.7 + 0.3 * sin(3.14159265 * (s - q) / r)), 1.0);
    return getFromColor(uv);
}
