uniform int u_cine_shoulder;
vec3 agx_tm(vec3 rgb) {
    mat3 inset = mat3(
        0.84248, 0.04233, 0.04238,
        0.07843, 0.87847, 0.07843,
        0.07922, 0.07917, 0.87914
    );
    mat3 outset = mat3(
        1.19688, -0.05290, -0.05297,
        -0.09802, 1.15190, -0.09804,
        -0.09903, -0.09896, 1.15107
    );
    vec3 v = clamp((log2(max(inset * rgb, vec3(1e-10))) + 12.47393) / 16.5, 0.0, 1.0);
    vec3 v2 = v * v;
    vec3 v4 = v2 * v2;
    vec3 sig = 15.5 * v4 * v2 - 40.14 * v4 * v + 31.96 * v4 - 6.868 * v2 * v + 0.4298 * v2 + 0.1191 * v - 0.00232;
    return pow(max(outset * sig, vec3(0.0)), vec3(2.2));
}

float hable_tm(float x) {
    return ((x * (0.15 * x + 0.05) + 0.004) / (x * (0.15 * x + 0.50) + 0.06)) - 0.02 / 0.30;
}

vec3 tone_color(vec3 rgb) {
    if (u_tone == 0) return rgb;
    if (u_tone_mode == 1) return agx_tm(rgb);
    if (u_tone_mode == 2) {
        vec3 x = clamp(rgb * 1.9, vec3(0.0), vec3(1e15));
        float w = hable_tm(11.2);
        return clamp(vec3(hable_tm(x.r), hable_tm(x.g), hable_tm(x.b)) / w, 0.0, 1.0);
    }
    vec3 v = clamp(rgb, vec3(0.0), vec3(1e15));
    vec3 pc = clamp((v * (2.51 * v + 0.03)) / (v * (2.43 * v + 0.59) + 0.14), 0.0, 1.0);
    if (u_cine_shoulder == 0) return pc;
    // Shoulder: per-channel ACES skews bright saturated hues (orange -> yellow) and hard-clips each
    // channel. Map the max channel once and scale the ratios instead, then hand back to per-channel
    // near the clip so extreme highlights still roll to white. Neutrals (r=g=b) map identically, and
    // below the shoulder the result is plain ACES.
    float m = max(v.r, max(v.g, v.b));
    float tm = clamp((m * (2.51 * m + 0.03)) / (m * (2.43 * m + 0.59) + 0.14), 0.0, 1.0);
    vec3 hp = v * (tm / max(m, 1e-6));
    float w = smoothstep(0.5, 0.85, tm) * (1.0 - smoothstep(0.93, 1.0, tm));
    return clamp(mix(pc, hp, 0.45 * w), 0.0, 1.0);
}
