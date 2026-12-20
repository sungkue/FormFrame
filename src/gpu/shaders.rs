pub(crate) const FULLSCREEN_VS: &str = r#"#version 330 core
out vec2 v_uv;
void main() {
    vec2 pos = vec2((gl_VertexID & 1) * 4.0 - 1.0, (gl_VertexID & 2) * 2.0 - 1.0);
    v_uv = pos * 0.5 + 0.5;
    gl_Position = vec4(pos, 0.0, 1.0);
}
"#;

pub(crate) const SHADOW_VS: &str = r#"#version 330 core
layout(location = 0) in vec3 a_pos;
layout(location = 2) in vec2 a_uv0;
layout(location = 3) in vec2 a_uv1;

uniform int u_mode; // 0 = directional ortho, 1 = perspective local
uniform vec3 u_axis_r;
uniform vec3 u_axis_u;
uniform vec3 u_axis_k;
uniform vec3 u_origin_lo;
uniform vec2 u_scale;
uniform vec2 u_size_span; // (shadow_size, z_span) or (tan_half, range)
uniform float u_near;

out vec2 v_uv0;
out vec2 v_uv1;
out float v_local_z;

void main() {
    v_uv0 = a_uv0;
    v_uv1 = a_uv1;
    vec3 q = a_pos - (u_mode == 0 ? vec3(0.0) : u_origin_lo);
    if (u_mode == 0) {
        float px = 2.0 + (dot(a_pos, u_axis_r) - u_origin_lo.x) * u_scale.x;
        float py = 2.0 + (dot(a_pos, u_axis_u) - u_origin_lo.y) * u_scale.y;
        float pz = dot(a_pos, u_axis_k) - u_origin_lo.z;
        float ndc_x = (px / u_size_span.x) * 2.0 - 1.0;
        float ndc_y = (py / u_size_span.x) * 2.0 - 1.0;
        float nz = clamp(1.0 - (pz / max(u_size_span.y, 1e-4)), 0.0, 1.0);
        v_local_z = pz;
        gl_Position = vec4(ndc_x, ndc_y, nz * 2.0 - 1.0, 1.0);
    } else {
        float lx = dot(q, u_axis_r);
        float ly = dot(q, u_axis_u);
        float lz = dot(q, u_axis_k);
        v_local_z = lz;
        float tan_h = max(u_size_span.x, 0.05);
        float f = u_size_span.y;
        float n = u_near;
        float clip_z = (lz * (f + n) - 2.0 * f * n) / max(f - n, 1e-4);
        gl_Position = vec4(lx / tan_h, ly / tan_h, clip_z, lz);
    }
}
"#;

pub(crate) const SHADOW_INSTANCED_VS: &str = r#"#version 330 core
layout(location = 0) in vec3 a_pos;
layout(location = 2) in vec2 a_uv0;
layout(location = 3) in vec2 a_uv1;
layout(location = 5) in vec4 a_inst_c0;
layout(location = 6) in vec4 a_inst_c1;
layout(location = 7) in vec4 a_inst_c2;
layout(location = 8) in vec4 a_inst_c3;
layout(location = 9) in vec4 a_inst_tint;

uniform int u_mode; // 0 = directional ortho, 1 = perspective local
uniform vec3 u_axis_r;
uniform vec3 u_axis_u;
uniform vec3 u_axis_k;
uniform vec3 u_origin_lo;
uniform vec2 u_scale;
uniform vec2 u_size_span;
uniform float u_near;
uniform vec4 u_wind_params; // strength, time, gust_speed, height_scale
uniform vec4 u_crown_ext;   // cx, cy, cz, radius
uniform vec3 u_render_origin; // instances are world space; everything else is relative to this

out vec2 v_uv0;
out vec2 v_uv1;
out float v_local_z;

void main() {
    v_uv0 = a_uv0;
    v_uv1 = a_uv1;
    vec3 lp = a_pos;
    if (u_wind_params.x > 0.0) {
        float wf = smoothstep(0.05, 0.85, max(lp.y, 0.0) / max(u_wind_params.w, 0.4));
        float gust = sin(dot(a_inst_c3.xz, vec2(0.11, 0.07)) - u_wind_params.y * u_wind_params.z + a_inst_tint.a * 6.2831853);
        lp.x += (gust * 0.14 + 0.05 * sin(u_wind_params.y * 4.3 + lp.y * 3.1 + a_inst_tint.a * 17.0)) * u_wind_params.x * wf;
        lp.z += (gust * 0.07) * u_wind_params.x * wf;
    }
    mat4 inst_m = mat4(a_inst_c0, a_inst_c1, a_inst_c2, a_inst_c3);
    vec3 wp = (inst_m * vec4(lp, 1.0)).xyz - u_render_origin;
    vec3 q = wp - (u_mode == 0 ? vec3(0.0) : u_origin_lo);
    if (u_mode == 0) {
        float px = 2.0 + (dot(wp, u_axis_r) - u_origin_lo.x) * u_scale.x;
        float py = 2.0 + (dot(wp, u_axis_u) - u_origin_lo.y) * u_scale.y;
        float pz = dot(wp, u_axis_k) - u_origin_lo.z;
        float ndc_x = (px / u_size_span.x) * 2.0 - 1.0;
        float ndc_y = (py / u_size_span.x) * 2.0 - 1.0;
        float nz = clamp(1.0 - (pz / max(u_size_span.y, 1e-4)), 0.0, 1.0);
        v_local_z = pz;
        gl_Position = vec4(ndc_x, ndc_y, nz * 2.0 - 1.0, 1.0);
    } else {
        float lx = dot(q, u_axis_r);
        float ly = dot(q, u_axis_u);
        float lz = dot(q, u_axis_k);
        v_local_z = lz;
        float tan_h = max(u_size_span.x, 0.05);
        float f = u_size_span.y;
        float n = u_near;
        float clip_z = (lz * (f + n) - 2.0 * f * n) / max(f - n, 1e-4);
        gl_Position = vec4(lx / tan_h, ly / tan_h, clip_z, lz);
    }
}
"#;

pub(crate) const SHADOW_FS: &str = r#"#version 330 core
in vec2 v_uv0;
in vec2 v_uv1;
in float v_local_z;

uniform int u_mode;
uniform int u_has_base_tex;
uniform int u_base_uv_idx;
uniform float u_alpha_cut;
uniform vec2 u_uv_offset;
uniform vec2 u_uv_scale;
uniform vec4 u_base_factor;
uniform sampler2D u_base_tex;

void main() {
    if (u_mode == 1 && v_local_z <= 0.0) {
        discard;
    }
    if (u_alpha_cut > 0.0) {
        float a = u_base_factor.a;
        if (u_has_base_tex != 0) {
            vec2 uv = (u_base_uv_idx == 1 ? v_uv1 : v_uv0) * u_uv_scale + u_uv_offset;
            a *= texture(u_base_tex, uv).a;
        }
        if (a < u_alpha_cut) {
            discard;
        }
    }
}
"#;

const GLSL_COMMON_NOISE: &str = r#"
float smoothstep_deriv_ff(float e0, float e1, float x) {
    if (x <= e0 || x >= e1) return 0.0;
    float span = e1 - e0;
    float t = (x - e0) / span;
    return 6.0 * t * (1.0 - t) / span;
}

float ff_hash_u(uint x, uint y, uint z) {
    uint h = x * 0x8da6b343u ^ y * 0xd8163841u ^ z * 0xcb1ab31fu;
    h = (h ^ (h >> 16u)) * 0x7feb352du;
    return float(h ^ (h >> 15u)) / 4294967295.0;
}

float ff_cell_hash(int bx, int by, int bz) {
    uint x = uint(bx), y = uint(by), z = uint(bz);
    uint h = x * 0x9e3779b9u ^ y * 0xc2b2ae3du ^ z * 0x165667b1u;
    h ^= h >> 15u;
    h *= 0xbf58476du;
    h ^= h >> 13u;
    return float(h & 0x00ffffffu) / 16777215.0;
}

float ff_noise(vec3 p) {
    vec3 fl = floor(p);
    ivec3 ip = ivec3(fl);
    vec3 f = p - fl;
    vec3 u = f * f * (3.0 - 2.0 * f);
    uint x = uint(ip.x), y = uint(ip.y), z = uint(ip.z);
    float c000 = ff_hash_u(x, y, z);
    float c100 = ff_hash_u(x + 1u, y, z);
    float c010 = ff_hash_u(x, y + 1u, z);
    float c110 = ff_hash_u(x + 1u, y + 1u, z);
    float c001 = ff_hash_u(x, y, z + 1u);
    float c101 = ff_hash_u(x + 1u, y, z + 1u);
    float c011 = ff_hash_u(x, y + 1u, z + 1u);
    float c111 = ff_hash_u(x + 1u, y + 1u, z + 1u);
    float p0 = mix(mix(c000, c100, u.x), mix(c010, c110, u.x), u.y);
    float p1 = mix(mix(c001, c101, u.x), mix(c011, c111, u.x), u.y);
    return mix(p0, p1, u.z);
}

vec4 ff_noise_grad(vec3 p) {
    vec3 fl = floor(p);
    ivec3 ip = ivec3(fl);
    vec3 f = p - fl;
    vec3 u = f * f * (3.0 - 2.0 * f);
    vec3 d = 6.0 * f * (1.0 - f);
    uint x = uint(ip.x), y = uint(ip.y), z = uint(ip.z);
    float c000 = ff_hash_u(x, y, z);
    float c100 = ff_hash_u(x + 1u, y, z);
    float c010 = ff_hash_u(x, y + 1u, z);
    float c110 = ff_hash_u(x + 1u, y + 1u, z);
    float c001 = ff_hash_u(x, y, z + 1u);
    float c101 = ff_hash_u(x + 1u, y, z + 1u);
    float c011 = ff_hash_u(x, y + 1u, z + 1u);
    float c111 = ff_hash_u(x + 1u, y + 1u, z + 1u);
    float x0 = mix(c000, c100, u.x);
    float x1 = mix(c010, c110, u.x);
    float x2 = mix(c001, c101, u.x);
    float x3 = mix(c011, c111, u.x);
    float y0 = mix(x0, x1, u.y);
    float y1 = mix(x2, x3, u.y);
    float val = mix(y0, y1, u.z);
    float gx = d.x * mix(mix(c100 - c000, c110 - c010, u.y), mix(c101 - c001, c111 - c011, u.y), u.z);
    float gy = d.y * mix(x1 - x0, x3 - x2, u.z);
    float gz = d.z * (y1 - y0);
    return vec4(val, gx, gy, gz);
}

float ff_fbm(vec3 p) {
    return (ff_noise(p) + 0.5 * ff_noise(p * 2.03) + 0.25 * ff_noise(p * 4.11)) / 1.75;
}

vec4 ff_fbm_grad(vec3 p) {
    vec4 g0 = ff_noise_grad(p);
    vec4 g1 = ff_noise_grad(p * 2.03);
    vec4 g2 = ff_noise_grad(p * 4.11);
    float val = (g0.x + 0.5 * g1.x + 0.25 * g2.x) / 1.75;
    vec3 grad = (g0.yzw + g1.yzw * (0.5 * 2.03) + g2.yzw * (0.25 * 4.11)) / 1.75;
    return vec4(val, grad);
}

float ff_fbm5(vec3 p) {
    return (ff_noise(p) + 0.5 * ff_noise(p * 2.03) + 0.25 * ff_noise(p * 4.11)
        + 0.125 * ff_noise(p * 8.17) + 0.0625 * ff_noise(p * 16.31)) / 1.9375;
}

vec4 ff_fbm5_grad(vec3 p) {
    vec4 g0 = ff_noise_grad(p);
    vec4 g1 = ff_noise_grad(p * 2.03);
    vec4 g2 = ff_noise_grad(p * 4.11);
    vec4 g3 = ff_noise_grad(p * 8.17);
    vec4 g4 = ff_noise_grad(p * 16.31);
    float val = (g0.x + 0.5 * g1.x + 0.25 * g2.x + 0.125 * g3.x + 0.0625 * g4.x) / 1.9375;
    vec3 grad = (g0.yzw + g1.yzw * (0.5 * 2.03) + g2.yzw * (0.25 * 4.11)
        + g3.yzw * (0.125 * 8.17) + g4.yzw * (0.0625 * 16.31)) / 1.9375;
    return vec4(val, grad);
}

float ff_ridged(vec3 p) {
    float t = 1.0 - abs(2.0 * ff_noise(p) - 1.0);
    return t * t;
}

vec4 ff_ridged_grad(vec3 p) {
    vec4 ng = ff_noise_grad(p);
    float r = 2.0 * ng.x - 1.0;
    float t = 1.0 - abs(r);
    float s = r == 0.0 ? 0.0 : sign(r);
    return vec4(t * t, ng.yzw * (-4.0 * t * s));
}

float ff_ridged_fbm(vec3 p) {
    return (ff_ridged(p) + 0.5 * ff_ridged(p * 2.13 + vec3(3.7, -1.9, 2.3))
        + 0.25 * ff_ridged(p * 4.31 - vec3(1.2, 4.1, -0.8))) / 1.75;
}

vec4 ff_ridged_fbm_grad(vec3 p) {
    vec4 g0 = ff_ridged_grad(p);
    vec4 g1 = ff_ridged_grad(p * 2.13 + vec3(3.7, -1.9, 2.3));
    vec4 g2 = ff_ridged_grad(p * 4.31 - vec3(1.2, 4.1, -0.8));
    float val = (g0.x + 0.5 * g1.x + 0.25 * g2.x) / 1.75;
    vec3 grad = (g0.yzw + g1.yzw * (0.5 * 2.13) + g2.yzw * (0.25 * 4.31)) / 1.75;
    return vec4(val, grad);
}

vec3 ff_warp(vec3 p) {
    return vec3(
        ff_fbm(p + vec3(1.7, 9.2, 3.1)) - 0.5,
        ff_fbm(p + vec3(8.3, 2.8, -4.5)) - 0.5,
        ff_fbm(p + vec3(-3.4, 5.1, 7.2)) - 0.5
    );
}

float ff_vnoise2(float x, float y, uint seed) {
    float flx = floor(x), fly = floor(y);
    int ix = int(flx), iy = int(fly);
    float fx = x - flx, fy = y - fly;
    float ux = fx * fx * (3.0 - 2.0 * fx);
    float uy = fy * fy * (3.0 - 2.0 * fy);
    uint sx = uint(ix), sy = uint(iy);
    uint s = seed * 0xc2b2ae35u;
    uint h00 = (sx * 0x9e3779b1u) ^ (sy * 0x85ebca6bu) ^ s;
    uint h10 = ((sx + 1u) * 0x9e3779b1u) ^ (sy * 0x85ebca6bu) ^ s;
    uint h01 = (sx * 0x9e3779b1u) ^ ((sy + 1u) * 0x85ebca6bu) ^ s;
    uint h11 = ((sx + 1u) * 0x9e3779b1u) ^ ((sy + 1u) * 0x85ebca6bu) ^ s;
    h00 = ((h00 ^ (h00 >> 16u)) * 0x7feb352du); h00 ^= h00 >> 15u;
    h10 = ((h10 ^ (h10 >> 16u)) * 0x7feb352du); h10 ^= h10 >> 15u;
    h01 = ((h01 ^ (h01 >> 16u)) * 0x7feb352du); h01 ^= h01 >> 15u;
    h11 = ((h11 ^ (h11 >> 16u)) * 0x7feb352du); h11 ^= h11 >> 15u;
    float a = mix(float(h00) / 4294967295.0, float(h10) / 4294967295.0, ux);
    float b = mix(float(h01) / 4294967295.0, float(h11) / 4294967295.0, ux);
    return mix(a, b, uy);
}
"#;

/// `GLSL_LIGHTING` uniform array sizes (`#define MAX_LOCAL_LIGHTS`, `#define MAX_SHADOW_LAYERS`).
pub(crate) const MAX_LOCAL_LIGHTS: usize = 32;
pub(crate) const MAX_SHADOW_LAYERS: usize = 32;

const GLSL_LIGHTING: &str = r#"
#define MAX_LOCAL_LIGHTS 32
#define MAX_SHADOW_LAYERS 32

uniform vec3 u_view_eye;
uniform vec3 u_view_right;
uniform vec3 u_view_up;
uniform vec3 u_view_back;
uniform float u_view_focal;
uniform vec2 u_view_size;
uniform int u_view_ortho;
uniform vec2 u_view_range;
// GPU positions (v_world_pos, u_view_eye, lights, shadow frames) are world - u_render_origin
uniform vec3 u_render_origin;

uniform int u_pbr;
uniform int u_shading_toon;
uniform int u_lighting_dramatic;
uniform float u_exposure;
uniform float u_pbr_ambient_base;
uniform vec3 u_lights_dir[3];
uniform vec3 u_lights_color[3];
uniform float u_lights_intensity[3];
uniform vec3 u_lights_ambient;
uniform int u_ff_bounce_count;
uniform vec4 u_ff_bounce[12];

uniform int u_has_dir_shadow;
uniform sampler2D u_dir_shadow_tex;
uniform vec3 u_ds_axis_r;
uniform vec3 u_ds_axis_u;
uniform vec3 u_ds_axis_k;
uniform vec3 u_ds_lo;
uniform vec2 u_ds_scale;
uniform vec2 u_ds_size_span; // (size, z_span)
uniform float u_ds_texel;

uniform int u_has_env;
uniform sampler2D u_env_tex;
uniform float u_env_max_lod;
uniform float u_hdri_gain; // Negative for the original studio/gradient environment.
uniform vec3 u_hdri_sh[9];

uniform int u_num_local;
uniform vec4 u_ll_pos_range[MAX_LOCAL_LIGHTS];
uniform vec4 u_ll_color_int[MAX_LOCAL_LIGHTS];
uniform vec4 u_ll_dir_inner[MAX_LOCAL_LIGHTS];
uniform vec4 u_ll_axis_len[MAX_LOCAL_LIGHTS];
uniform int u_ies_count;
uniform vec4 u_ies[4*MAX_LOCAL_LIGHTS];
uniform vec4 u_ll_shadow_outer[MAX_LOCAL_LIGHTS]; // x: outer_cos, y: shadow_start_layer (-1 none), z: is_point (1/0), w: layer_uv_scale

uniform sampler2DArray u_local_shadow_tex;
uniform vec4 u_ls_right_tan[MAX_SHADOW_LAYERS];
uniform vec4 u_ls_up_focal[MAX_SHADOW_LAYERS];
uniform vec4 u_ls_fwd_near[MAX_SHADOW_LAYERS];
uniform vec4 u_ls_origin_range[MAX_SHADOW_LAYERS];

float dir_shadow_vis(vec3 p, vec3 n) {
    if (u_has_dir_shadow == 0) return 1.0;
    float cosine = dot(n, u_ds_axis_k);
    vec3 nn = cosine < 0.0 ? -n : n;
    float slope = sqrt(max(0.0, 1.0 - cosine * cosine));
    vec3 p_off = p + nn * (u_ds_texel * 0.65 * slope);
    float ax = 2.0 + (dot(p_off, u_ds_axis_r) - u_ds_lo.x) * u_ds_scale.x;
    float ay = 2.0 + (dot(p_off, u_ds_axis_u) - u_ds_lo.y) * u_ds_scale.y;
    float az = dot(p_off, u_ds_axis_k) - u_ds_lo.z;
    if (ax < 2.0 || ay < 2.0 || ax >= u_ds_size_span.x - 2.0 || ay >= u_ds_size_span.x - 2.0) {
        return 1.0;
    }
    float bias = u_ds_texel * 0.18;
    float dz0 = -dot(nn, u_ds_axis_r) / (u_ds_scale.x * max(abs(cosine), 0.12));
    float dz1 = -dot(nn, u_ds_axis_u) / (u_ds_scale.y * max(abs(cosine), 0.12));
    vec2 taps[9] = vec2[](
        vec2(0.0, 0.0), vec2(-0.64, -0.43), vec2(0.45, -0.89),
        vec2(-0.31, 0.56), vec2(0.91, 0.22), vec2(-1.33, 0.42),
        vec2(0.22, 1.42), vec2(1.25, -0.8), vec2(-0.53, -1.41)
    );
    float lit = 0.0;
    for (int t = 0; t < 9; t++) {
        float sx = floor(ax + taps[t].x) + 0.5;
        float sy = floor(ay + taps[t].y) + 0.5;
        float plane = (sx - ax) * dz0 + (sy - ay) * dz1;
        float norm_z = 1.0 - texelFetch(u_dir_shadow_tex, ivec2(int(sx), int(sy)), 0).r;
        float map_z = norm_z * u_ds_size_span.y;
        if (norm_z <= 0.0001 && texelFetch(u_dir_shadow_tex, ivec2(int(sx), int(sy)), 0).r >= 0.99999) {
            lit += 1.0;
        } else if (az + plane + bias >= map_z) {
            lit += 1.0;
        }
    }
    return lit / 9.0;
}

float persp_shadow_vis(int layer, vec3 p, vec3 n, float uv_scale) {
    vec3 org = u_ls_origin_range[layer].xyz;
    float range = u_ls_origin_range[layer].w;
    vec3 r_ax = u_ls_right_tan[layer].xyz;
    float tan_h = u_ls_right_tan[layer].w;
    vec3 u_ax = u_ls_up_focal[layer].xyz;
    float sz = u_ls_up_focal[layer].w;
    vec3 f_ax = u_ls_fwd_near[layer].xyz;
    float near_d = u_ls_fwd_near[layer].w;
    vec3 to_light = org - p;
    float tl2 = dot(to_light, to_light);
    if (tl2 <= 1e-12) return 1.0;
    vec3 light_dir = to_light * inversesqrt(tl2);
    vec3 n_use = dot(n, light_dir) < 0.0 ? -n : n;
    float cosine = clamp(dot(n_use, light_dir), 0.0, 1.0);
    float lz0 = dot(p - org, f_ax);
    if (lz0 <= near_d || lz0 > range) return 1.0;
    float half_sz = sz * 0.5;
    float focal = half_sz / max(tan_h, 0.05);
    float texel_unit = 1.0 / focal;
    float slope = sqrt(max(1.0 - cosine * cosine, 0.0));
    float world_texel = lz0 * texel_unit;
    vec3 p_bias = p + n_use * (world_texel * 0.75 * slope);
    vec3 q = p_bias - org;
    float lz = dot(q, f_ax);
    if (lz <= near_d || lz > range) return 1.0;
    float sx = half_sz + dot(q, r_ax) * (focal / lz);
    float sy = half_sz + dot(q, u_ax) * (focal / lz);
    int sz_i = int(sz);
    int ix = int(floor(sx));
    int iy = int(floor(sy));
    if (ix < 2 || iy < 2 || ix >= sz_i - 2 || iy >= sz_i - 2) return 1.0;
    float ndp = dot(n_use, q);
    float bias = max(world_texel * 0.9, 0.012);
    ivec2 arr_sz = textureSize(u_local_shadow_tex, 0).xy;
    vec2 taps[9] = vec2[](
        vec2(0.0, 0.0), vec2(-0.64, -0.43), vec2(0.45, -0.89),
        vec2(-0.31, 0.56), vec2(0.91, 0.22), vec2(-1.33, 0.42),
        vec2(0.22, 1.42), vec2(1.25, -0.8), vec2(-0.53, -1.41)
    );
    float lit = 0.0;
    for (int t = 0; t < 9; t++) {
        int tx = int(floor(sx + taps[t].x));
        int ty = int(floor(sy + taps[t].y));
        float d_raw = texelFetch(u_local_shadow_tex, ivec3(clamp(ivec2(tx, ty), ivec2(0), arr_sz - 1), layer), 0).r;
        if (d_raw >= 0.99999) {
            lit += 1.0;
            continue;
        }
        float ndc = d_raw * 2.0 - 1.0;
        float map_z = (2.0 * near_d * range) / max(range + near_d - ndc * (range - near_d), 1e-5);
        float ru = (float(tx) + 0.5 - half_sz) * texel_unit;
        float rv = (float(ty) + 0.5 - half_sz) * texel_unit;
        vec3 ray = f_ax + r_ax * ru + u_ax * rv;
        float denom = dot(n_use, ray);
        float expected_z = abs(denom) > 0.15 ? clamp(ndp / denom, lz * 0.7, lz * 1.35) : lz;
        if (expected_z <= map_z + bias) {
            lit += 1.0;
        }
    }
    return lit / 9.0;
}

float local_shadow_vis(int li, vec3 p, vec3 n) {
    int start_layer = int(u_ll_shadow_outer[li].y);
    if (start_layer < 0) return 1.0;
    float uv_scale = u_ll_shadow_outer[li].w;
    if (u_ll_shadow_outer[li].z < 0.5) {
        return persp_shadow_vis(start_layer, p, n, uv_scale);
    }
    vec3 d = p - u_ll_pos_range[li].xyz;
    vec3 ad = abs(d);
    int face = 0;
    if (ad.x >= ad.y && ad.x >= ad.z) face = d.x < 0.0 ? 1 : 0;
    else if (ad.y >= ad.z) face = 2 + (d.y < 0.0 ? 1 : 0);
    else face = 4 + (d.z < 0.0 ? 1 : 0);
    return persp_shadow_vis(start_layer + face, p, n, uv_scale);
}

vec3 ff_env_raw(vec3 dir, float rough) {
    float eu = 0.5 + atan(dir.z, dir.x) / 6.28318530718;
    float ev = 0.5 - asin(clamp(dir.y, -1.0, 1.0)) / 3.14159265359;
    return textureLod(u_env_tex, vec2(eu, ev), clamp(rough, 0.0, 1.0) * u_env_max_lod).rgb;
}

vec3 ff_env(vec3 dir, float rough) {
    if (u_has_env == 0) return vec3(0.0);
    vec3 radiance = ff_env_raw(dir, rough);
    return u_hdri_gain < 0.0 ? radiance : radiance * u_hdri_gain;
}

// Cosine-convolved SH coefficients store irradiance divided by pi.
vec3 ff_hdri_diffuse(vec3 n) {
    vec3 e = u_hdri_sh[0] + u_hdri_sh[1]*n.x + u_hdri_sh[2]*n.y + u_hdri_sh[3]*n.z
        + u_hdri_sh[4]*(n.x*n.y) + u_hdri_sh[5]*(n.y*n.z) + u_hdri_sh[6]*(n.z*n.x)
        + u_hdri_sh[7]*(n.x*n.x - n.y*n.y) + u_hdri_sh[8]*(3.0*n.z*n.z - 1.0);
    return max(e, vec3(0.0)) * u_hdri_gain;
}

vec3 shade_surface(
    vec3 p, vec3 n, vec3 eye,
    vec3 surf_base, float surf_rough, float surf_metal, float surf_ao,
    vec3 surf_emit, float surf_diel, float surf_sheen,
    int npr_ramp_mode, float npr_bands, float npr_param1, vec3 npr_tint,
    float npr_rim_str, float npr_rim_pow, vec3 npr_rim_col, float npr_rim_back,
    float npr_sss_wrap, vec3 npr_sss_col,
    float visibility, float glint_cap
) {
    float nv = clamp(dot(n, eye), 0.001, 1.0);
    vec3 key = u_lights_dir[0];
    float nl = max(dot(n, key), 0.0);
    if (u_shading_toon != 0) {
        nl = round(nl * 4.0) / 4.0;
    }
    vec3 fill = vec3(0.0);
    for (int i = 1; i < 3; i++) {
        float dt = max(dot(n, u_lights_dir[i]), 0.0);
        if (u_shading_toon != 0) dt = round(dt * 4.0) / 4.0;
        fill += u_lights_color[i] * (dt * u_lights_intensity[i]);
    }
    vec3 refl = n * (2.0 * nv) - eye;
    vec3 h0 = eye + key;
    vec3 h = h0 * inversesqrt(max(dot(h0, h0), 1e-12));
    float nh = max(dot(n, h), 0.0);
    float r_clamp = max(surf_rough, 0.08);
    float a2 = r_clamp * r_clamp * r_clamp * r_clamp;
    float denom_d = max(1.0 + nh * nh * (a2 - 1.0), 0.00001);
    float d_ggx = a2 / (denom_d * denom_d);

    // Rough HDR lobes see the hemisphere above the surface, not just the
    // horizon along the ideal mirror ray. Keep the studio lookup unchanged.
    vec3 env_dir = u_hdri_gain < 0.0 ? refl : normalize(mix(refl, n, surf_rough * surf_rough));
    vec3 env_col = ff_env(env_dir, surf_rough);
#ifdef FF_PLANAR_RECEIVER
    vec3 film_radiance = vec3(0.0);
    if (ff_planar_weight > 0.0) {
        // The mirror camera keeps the reflected right axis and negates the reflected up axis.
        vec2 uv = gl_FragCoord.xy / u_view_size;
        uv.y = 1.0 - uv.y;
        // The mirror focal length scales with height. Rounded target widths
        // can change the aspect ratio, especially on downscaled previews.
        vec2 mirror_size = vec2(textureSize(u_planar_tex, 0));
        float aspect_scale = (u_view_size.x * mirror_size.y) / (u_view_size.y * mirror_size.x);
        uv.x = 0.5 + (uv.x - 0.5) * aspect_scale;
        // A level water film covers the substrate. Its colour and grit must
        // never steer the reflected camera ray as the eye moves.
        if (u_wet_film == 0) {
            vec2 tilt = vec2(dot(n.xz, u_view_right.xz), -dot(n.xz, u_view_up.xz));
            uv += tilt * (0.08 * surf_rough);
        }
        float radius = 0.035 * surf_rough * surf_rough;
        float height = mirror_size.y;
        float lod = log2(1.0 + radius * height);
        vec3 mirror;
        if (u_planar_stretch > 0.0) {
            // Nine equal taps, centred on the projection. A wider mip bridges
            // the sample gaps when the streak spans many mirror texels.
            vec2 delta = vec2(0.001, 0.012) * (surf_rough * u_planar_stretch);
            lod = max(lod, log2(max(delta.y * height, 1.0)));
            mirror = vec3(0.0);
            for (int i = -4; i <= 4; ++i)
                mirror += textureLod(u_planar_tex, uv + float(i) * delta, lod).rgb;
            mirror *= 1.0 / 9.0;
        } else {
            mirror = textureLod(u_planar_tex, uv, lod).rgb;
        }
        mirror *= max(1.0, u_planar.y);
        env_col = mix(env_col, mirror, ff_planar_weight);
        film_radiance = mirror * ff_planar_weight;
    }
#endif

    vec3 f0 = vec3(surf_diel) + (surf_base - vec3(surf_diel)) * surf_metal;
    float g1 = 1.0 - nv;
    float grazing = g1 * g1 * g1 * g1 * g1;
    float rough_a = r_clamp * r_clamp;

    vec3 local_rgb = vec3(0.0);
#ifdef FF_PLANAR_RECEIVER
    vec3 local_diff = vec3(0.0); // substrate share of local_rgb, for the wet film
#endif
    for (int li = 0; li < u_num_local; li++) {
        vec3 lpos = u_ll_pos_range[li].xyz;
        float lrange = u_ll_pos_range[li].w;
        vec3 lcol = u_ll_color_int[li].xyz;
        float lint = u_ll_color_int[li].w;
        vec3 ldir = u_ll_dir_inner[li].xyz;
        float inner_c = u_ll_dir_inner[li].w;
        vec3 laxis = u_ll_axis_len[li].xyz;
        float llen = u_ll_axis_len[li].w;
        float outer_c = u_ll_shadow_outer[li].x;
        if (lint == 0.0) continue;

        vec3 l_diff, l_spec, radiance;
        float spec_norm = 1.0;
        if (llen <= 0.0) {
            vec3 delta = lpos - p;
            float d2 = dot(delta, delta);
            float t = d2 / (lrange * lrange);
            if (t >= 1.0 || d2 < 1e-16) continue;
            l_diff = delta / sqrt(d2);
            float att = (1.0 - t * t);
            att = (att * att) / max(d2, 1e-4);
            if (outer_c > -1.5) {
                float cs = dot(ldir, -l_diff);
                if (cs < outer_c) continue;
                if (cs < inner_c) {
                    float u = (cs - outer_c) / max(inner_c - outer_c, 1e-6);
                    att *= u * u * (3.0 - 2.0 * u);
                }
            }
            l_spec = l_diff;
            radiance = lcol * (lint * att);
        } else {
            vec3 half_seg = laxis * (0.5 * llen);
            vec3 la = lpos - half_seg;
            vec3 lb = lpos + half_seg;
            vec3 ab = lb - la;
            float ab2 = max(dot(ab, ab), 1e-8);
            float td = clamp(dot(p - la, ab) / ab2, 0.0, 1.0);
            vec3 delta = (la + ab * td) - p;
            float d2 = dot(delta, delta);
            float t = d2 / (lrange * lrange);
            if (t >= 1.0 || d2 < 1e-16) continue;
            l_diff = delta / sqrt(d2);
            float att = (1.0 - t * t);
            att = (att * att) / max(d2, 1e-4);
            if (outer_c > -1.5) {
                float cs = dot(ldir, -l_diff);
                if (cs < outer_c) continue;
                if (cs < inner_c) {
                    float u = (cs - outer_c) / max(inner_c - outer_c, 1e-6);
                    att *= u * u * (3.0 - 2.0 * u);
                }
            }
            vec3 l0 = la - p;
            float r_ab = dot(refl, ab);
            float den = max(ab2 - r_ab * r_ab, 1e-6);
            float ts = clamp((r_ab * dot(refl, l0) - dot(l0, ab)) / den, 0.0, 1.0);
            vec3 sv = (la + ab * ts) - p;
            float sd = max(length(sv), 1e-4);
            l_spec = sv / sd;
            float a_prime = min(rough_a + min(0.045 / (2.0 * sd), 0.35), 1.0);
            float rn = rough_a / a_prime;
            spec_norm = clamp(rn * rn, 0.18, 1.0);
            radiance = lcol * (lint * att);
        }

        float nll = dot(n, l_diff);
        if (nll <= 0.0) continue;
        if (li < u_ies_count && u_ies[li*4].x >= 0.0) {
            float x = degrees(acos(clamp(dot(ldir,-l_diff),0.0,1.0)))/6.0;
            int a = min(int(x),14);
            int b = a+1;
            radiance *= mix(u_ies[li*4+a/4][a%4],u_ies[li*4+b/4][b%4],x-float(a));
        }
        float lvis = local_shadow_vis(li, p, n);
        if (lvis <= 0.0) continue;

        vec3 lh0 = eye + l_spec;
        vec3 lh = lh0 * inversesqrt(max(dot(lh0, lh0), 1e-12));
        float lnh = max(dot(n, lh), 0.0);
        float nl_spec = max(dot(n, l_spec), 0.01);
        float d_loc = 1.0 - lnh * lnh + lnh * lnh * a2;
        float spec = spec_norm * a2 / (max(d_loc * d_loc, 1e-8) * 4.0 * max(nv + nl_spec - nv * nl_spec, 0.03));
        float eh = 1.0 - clamp(dot(eye, lh), 0.0, 1.0);
        float fh = eh * eh * eh * eh * eh;
        vec3 f_loc = f0 + (1.0 - f0) * fh;
        local_rgb += lvis * radiance * (nll * (surf_base * (1.0 - surf_metal) * (1.0 - f_loc) + surf_sheen * grazing) + nl_spec * f_loc * spec);
#ifdef FF_PLANAR_RECEIVER
        local_diff += lvis * radiance * (nll * surf_base * (1.0 - surf_metal) * (1.0 - f_loc));
#endif
    }

    bool npr_active = npr_ramp_mode != 0 || npr_rim_str > 0.0 || npr_sss_wrap > 0.0;
    vec3 ambient_gain = u_lights_ambient / max(u_pbr_ambient_base, 1e-5);
    float ambient = (0.17 + 0.16 * (1.0 + n.y)) * surf_ao * (u_lighting_dramatic != 0 ? 0.45 : 1.0);

    vec3 ambient_light = ambient * ambient_gain;
    if (u_hdri_gain > 0.0) ambient_light += ff_hdri_diffuse(n) * surf_ao;

    if (!npr_active) {
        // Projected solid angle of finite diffuse discs. Back faces and
        // coplanar receivers see no bounce; AO limits untracked occlusion.
        vec3 bounce_rgb = vec3(0.0);
        float bounce_weight = 0.0;
        for (int j = 0; j < u_ff_bounce_count; ++j) {
            vec4 disc = u_ff_bounce[2*j];
            vec4 flux = u_ff_bounce[2*j+1];
            vec3 delta = disc.xyz - p;
            float d2 = max(dot(delta, delta), 1e-12);
            float h = -sign(flux.w) * delta[int(abs(flux.w))-1];
            float weight = max(0.0, dot(n,delta)) * max(0.0,h) / d2
                         * (disc.w / (disc.w + d2));
            bounce_rgb += weight * flux.rgb;
            bounce_weight += weight;
        }
        ambient_light += surf_ao * bounce_rgb / max(1.0, bounce_weight);
        vec3 fres = f0 + (1.0 - f0) * grazing;
        vec3 direct = visibility * nl * (u_lights_intensity[0] / 1.6) * u_lights_color[0];
        // The key reflects off the half-vector facet, so its Fresnel angle is V.H, not N.V.
        float kh = 1.0 - clamp(dot(eye, h), 0.0, 1.0);
        vec3 key_fres = f0 + (1.0 - f0) * (kh * kh * kh * kh * kh);
        vec3 dir_spec = key_fres * (direct * d_ggx / (4.0 * max(nv + nl - nv * nl, 0.03)));
        vec3 env_fres = fres;
        float split_w = 1.0;
        if (u_hdri_gain < 0.0) {
            // Studio env: only rough dielectrics take the fit. It starts where the glass
            // neutralisation in the mesh shader ends (0.35), since that assumes Schlick.
            split_w = smoothstep(0.35, 0.6, surf_rough) * (1.0 - surf_metal);
#ifdef FF_PLANAR_RECEIVER
            split_w *= 1.0 - ff_planar_weight;
#endif
        }
        if (split_w > 0.0) {
            // Karis' analytic split-sum GGX fit. Schlick alone makes even
            // rough dielectrics reflect the full panorama at grazing angles.
            float smoothness = 1.0 - surf_rough;
            float a = smoothness * min(smoothness * smoothness, exp2(-9.28 * nv));
            float bias = 1.04 * (a + 0.0425 - 0.0275 * surf_rough);
            vec3 split_fres = max(vec3(0.0), f0 * (1.04 - 0.572 * surf_rough - bias)
                + (bias + 0.022 * surf_rough - 0.04));
            env_fres = split_w < 1.0 ? mix(fres, split_fres, split_w) : split_fres;
        }
        vec3 ind_spec = env_fres * (env_col * surf_ao);
#ifdef FF_PLANAR_RECEIVER
        float film_refl = 0.0; // share the water film reflects; the substrate only receives the rest
        if (ff_planar_weight > 0.0 && u_planar_stretch > 0.0) {
            // Replace only the mirror's Fresnel term with a thin wet film's.
            // Use the horizontal plane normal so grain cannot flicker in the highlight.
            // Water F0 with roughness-limited Schlick (Lagarde): a film over rough grit
            // loses most of its grazing mirror, smooth pools keep the full rise.
            float g = 1.0 - clamp(eye.y, 0.0, 1.0);
            float g2 = g * g;
            float film_fres = 0.02 + (max(1.0 - surf_rough, 0.02) - 0.02) * (g2 * g2 * g);
            float film = min(u_planar_stretch, 1.0) * (1.0 - surf_metal);
            ind_spec += (film_fres - env_fres) * film_radiance * (surf_ao * film);
            film_refl = film_fres;
        }
        // Below stretch 1 the mirror keeps part of the plain Fresnel term, which also blocks the substrate.
        film_refl = mix(env_fres.g, film_refl, min(u_planar_stretch, 1.0)) * (1.0 - surf_metal) * ff_planar_weight;
#endif
        if (glint_cap > 0.0) {
            float hs = max(dir_spec.r, max(dir_spec.g, dir_spec.b));
            float knee = 1.0 / (1.0 + hs / glint_cap);
            float nv_s = smoothstep(0.04, 0.30, nv);
            dir_spec *= knee * mix(0.30, 1.0, nv_s);
            ind_spec *= mix(0.45, 1.0, nv_s);
        }
        vec3 diffuse = surf_base * (1.0 - surf_metal) * (ambient_light + direct * 1.6 + fill);
        vec3 lit = diffuse
            + dir_spec + ind_spec
            + surf_sheen * grazing * (ambient_light + direct)
            + local_rgb
            + surf_emit;
#ifdef FF_PLANAR_RECEIVER
        if (u_wet_film != 0 && ff_planar_weight > 0.0) {
            float wet = (1.0 - smoothstep(0.1125 * u_planar.z, u_planar.z, surf_rough)) * (1.0 - surf_metal);
            // The film absorbs light scattered by the substrate, not specular, sheen or emission.
            // Energy conservation: light the film reflects never reaches the substrate.
            float transmit = (1.0 - 0.58 * wet * min(u_planar.y, 1.0)) * (1.0 - film_refl);
            lit -= (diffuse + local_diff) * (1.0 - transmit);
        }
#endif
        return lit;
    }

    float raw_nl = dot(n, key);
    float eff_nl = max(raw_nl, 0.0);
    float sss_band = 0.0;
    if (npr_sss_wrap > 0.0) {
        eff_nl = clamp((raw_nl + npr_sss_wrap) / (1.0 + npr_sss_wrap), 0.0, 1.0);
        float sb = 1.0 - clamp(abs(raw_nl) / (npr_sss_wrap + 0.15), 0.0, 1.0);
        sss_band = sb * sb * npr_sss_wrap * 0.55;
    }
    float key_lit = clamp(visibility * eff_nl, 0.0, 1.0);
    float rim = 0.0;
    if (npr_rim_str > 0.0) {
        float rfres = pow(clamp(1.0 - nv, 0.0, 1.0), npr_rim_pow);
        float rmask = (1.0 - npr_rim_back) + npr_rim_back * clamp(0.5 - 0.5 * raw_nl, 0.0, 1.0);
        rim = rfres * rmask * npr_rim_str * (0.35 + 0.65 * visibility);
    }
    vec3 key_rgb = u_lights_color[0] * (u_lights_intensity[0] / 1.6);
    vec3 light_gain = clamp(max(max(max(max(ambient_gain, key_rgb), fill), env_col), local_rgb), 0.0, 1.0);

    vec3 shaded_base = vec3(0.0);
    vec3 stylized_spec = vec3(0.0);
    if (npr_ramp_mode == 0) {
        vec3 fres = f0 + (1.0 - f0) * grazing;
        vec3 direct = visibility * eff_nl * key_rgb;
        shaded_base = surf_base * (1.0 - surf_metal) * (ambient_light + direct * 1.6 + fill);
        stylized_spec = fres * (env_col * surf_ao + direct * d_ggx / (4.0 * max(nv + eff_nl - nv * eff_nl, 0.03)));
    } else if (npr_ramp_mode == 1) {
        float nb = max(npr_bands, 2.0);
        float scaled = key_lit * nb;
        float base_band = floor(scaled);
        float frac = scaled - base_band;
        float w = max(npr_param1, 1e-4);
        float t = clamp((frac - (0.5 - 0.5 * w)) / w, 0.0, 1.0);
        float q = (base_band + t * t * (3.0 - 2.0 * t)) / nb;
        vec3 lit_col = surf_base * key_rgb * (0.35 + 1.15 * q);
        vec3 shad_col = surf_base * npr_tint * (0.45 * light_gain + ambient_light);
        shaded_base = shad_col * (1.0 - q) + lit_col * q + surf_base * fill * 0.4;
        float st = clamp((d_ggx * (1.0 - surf_rough * 0.7) - 0.5) * 2.5, 0.0, 1.0);
        stylized_spec = st * st * (3.0 - 2.0 * st) * visibility * key_rgb * (0.15 + 0.45 * f0);
    } else {
        float nb = max(npr_bands, 2.0);
        float nval = npr_param1 > 0.0 ? ff_fbm(p * 3.5) * npr_param1 * 0.35 : 0.0;
        float val = clamp(key_lit + nval, 0.0, 1.0);
        float scaled = val * nb;
        float base_band = floor(scaled);
        float t = clamp((scaled - base_band - 0.25) / 0.5, 0.0, 1.0);
        float q_step = (base_band + t * t * (3.0 - 2.0 * t)) / nb;
        float q = 0.55 * q_step + 0.45 * val;
        float luma = 0.2126 * surf_base.r + 0.7152 * surf_base.g + 0.0722 * surf_base.b;
        vec3 ink_col = surf_base * 0.4 + vec3(luma) * 0.6;
        vec3 warm = vec3(1.02, 0.99, 0.92);
        vec3 wash_col = surf_base * (1.0 + npr_tint.x * (warm - 1.0));
        shaded_base = ink_col * (1.0 - q) * (0.28 * light_gain + ambient_light)
            + wash_col * (0.32 + 1.05 * q) * key_rgb
            + surf_base * fill * 0.25;
    }

    vec3 sss_term = surf_base * npr_sss_col * sss_band * key_rgb;
    vec3 rim_term = rim * npr_rim_col * light_gain;
    return shaded_base + stylized_spec + sss_term + rim_term
        + surf_sheen * grazing * (ambient_light + key_lit * key_rgb)
        + local_rgb + surf_emit;
}
"#;

pub(crate) fn backdrop_floor_fs() -> String {
    format!(
        r#"#version 330 core
in vec2 v_uv;
layout(location = 0) out vec4 out_rt0; // hdr rgb + scene alpha
layout(location = 1) out vec4 out_rt1; // view normal + inv_z
layout(location = 2) out vec4 out_rt2; // rough, f0, hero_mask, planar reflection weight
layout(location = 3) out vec4 out_rt3; // albedo, vfx_cover
layout(location = 4) out vec4 out_rt4; // mask rgb + mask_id
layout(location = 5) out vec4 out_rt5; // emission

{GLSL_COMMON_NOISE}
{GLSL_LIGHTING}

uniform int u_has_backdrop;
uniform sampler2D u_backdrop_tex;
uniform float u_hdri_sky_gain;
uniform int u_has_vol_sky;
uniform sampler2D u_vol_sky_tex;
uniform float u_sky_min_el;
uniform int u_transparent;
uniform int u_has_floor;
uniform float u_floor_y;
uniform vec3 u_floor_color;
uniform vec3 u_floor_legacy_srgb;
uniform vec3 u_scene_center;
uniform float u_scene_radius;

void main() {{
    float ff_x = gl_FragCoord.x;
    float ff_y = u_view_size.y - gl_FragCoord.y;
    float sx = (ff_x - u_view_size.x * 0.5) / u_view_focal;
    float sy = (u_view_size.y * 0.5 - ff_y) / u_view_focal;
    vec3 axis = u_view_right * sx + u_view_up * sy;
    vec3 origin = u_view_ortho != 0 ? (u_view_eye + axis) : u_view_eye;
    vec3 ray = u_view_ortho != 0 ? (-u_view_back) : (axis - u_view_back);

    vec4 bg = vec4(0.0, 0.0, 0.0, 0.0);
    if (u_transparent == 0) {{
        if (u_hdri_sky_gain >= 0.0) {{
            bg = vec4(ff_env_raw(normalize(ray), 0.0) * u_hdri_sky_gain, 0.0);
        }} else if (u_has_vol_sky != 0) {{
            vec3 rd = normalize(ray);
            float az = atan(rd.x, rd.z);
            float el = asin(clamp(rd.y, -1.0, 1.0));
            float su = az / 6.28318530718 + 0.5;
            float sv = clamp((el - u_sky_min_el) / (1.57079632679 - u_sky_min_el), 0.0, 1.0);
            ivec2 size = textureSize(u_vol_sky_tex, 0);
            vec2 texel = vec2(su, sv) * vec2(size) - 0.5;
            ivec2 p = ivec2(floor(texel));
            vec2 f = fract(texel);
            int x0 = (p.x + size.x) % size.x;
            int x1 = (x0 + 1) % size.x;
            int y0 = clamp(p.y, 0, size.y - 1);
            int y1 = clamp(p.y + 1, 0, size.y - 1);
            vec3 a = mix(texelFetch(u_vol_sky_tex, ivec2(x0, y0), 0).rgb, texelFetch(u_vol_sky_tex, ivec2(x1, y0), 0).rgb, f.x);
            vec3 b = mix(texelFetch(u_vol_sky_tex, ivec2(x0, y1), 0).rgb, texelFetch(u_vol_sky_tex, ivec2(x1, y1), 0).rgb, f.x);
            bg = vec4(mix(a, b, f.y), 0.0);
        }} else if (u_has_backdrop != 0) {{
            bg = vec4(texture(u_backdrop_tex, vec2(v_uv.x, 1.0 - v_uv.y)).rgb, 0.0);
        }}
    }}
    out_rt0 = bg;
    out_rt1 = vec4(0.0);
    out_rt2 = vec4(1.0, 0.0, 0.0, 0.0);
    out_rt3 = vec4(0.0);
    out_rt4 = vec4(0.0);
    out_rt5 = vec4(0.0);

    if (u_has_floor == 0) return;

    if (ray.y >= -1e-8) return;

    float d = (u_floor_y - origin.y) / ray.y;
    if (d < 0.001) return;

    vec3 p = origin + ray * d;
    vec2 dp = vec2(p.x - u_scene_center.x, p.z - u_scene_center.z);
    float r2 = dot(dp, dp) / max(u_scene_radius * u_scene_radius, 1e-6);
    float f_cl = clamp(1.0 - r2 / 16.0, 0.0, 1.0);
    float fade = f_cl * f_cl;
    if (fade <= 0.0) return;

    float lit = dir_shadow_vis(p, vec3(0.0, 1.0, 0.0));
    vec3 wn = vec3(0.0, 1.0, 0.0);
    vec3 n_view = vec3(dot(wn, u_view_right), dot(wn, u_view_up), dot(wn, u_view_back));
    if (n_view.z < 0.0) n_view = -n_view;

    vec3 shaded = bg.rgb;
    if (u_pbr != 0) {{
        vec3 base_fl = u_floor_color;
        vec3 c = shade_surface(
            p, wn, normalize(-ray),
            base_fl, 0.75, 0.0, 1.0, vec3(0.0), 0.04, 0.0,
            0, 0.0, 0.0, vec3(0.0), 0.0, 3.0, vec3(1.0), 0.35, 0.0, vec3(0.0),
            lit, 0.0
        );
        shaded = mix(bg.rgb, c, fade);
    }} else {{
        vec3 irrad = u_lights_ambient;
        for (int i = 0; i < 3; i++) {{
            float nl = max(dot(wn, u_lights_dir[i]), 0.0);
            irrad += u_lights_color[i] * (u_lights_intensity[i] * nl * (i == 0 ? lit : 1.0));
        }}
        vec3 fl_srgb = u_floor_legacy_srgb * irrad * u_exposure;
        shaded = mix(bg.rgb, fl_srgb, fade);
    }}

    out_rt0 = vec4(shaded, fade);
    out_rt1 = vec4(n_view, 1.0 / d);
    out_rt2 = vec4(0.75, 0.04, 0.0, 0.0);
    out_rt3 = vec4(u_floor_color, 0.0);
}}
"#
    )
}

pub(crate) const MESH_VS: &str = r#"#version 330 core
layout(location = 0) in vec3 a_pos;
layout(location = 1) in vec3 a_norm;
layout(location = 2) in vec2 a_uv0;
layout(location = 3) in vec2 a_uv1;
layout(location = 4) in vec4 a_color;

uniform vec3 u_view_eye;
uniform vec3 u_view_right;
uniform vec3 u_view_up;
uniform vec3 u_view_back;
uniform float u_view_focal;
uniform vec2 u_view_size;
uniform int u_view_ortho;
uniform vec2 u_view_range;
uniform float u_view_near;
uniform float u_depth_bias_m;
// shortcut: static buffers (terrain, instances) are f32 world, so far from the world origin they keep
// f32 world precision; upload them relative to a shot origin when large-coordinate terrain is needed
uniform vec3 u_static_offset; // -render origin for world-space static buffers (terrain), else 0

out vec3 v_world_pos;
out vec3 v_world_norm;
out vec3 v_view_norm;
out vec2 v_uv0;
out vec2 v_uv1;
out vec4 v_color;
out float v_cam_z;
out vec4 v_crown_info;

void main() {
    vec3 p = a_pos + u_static_offset;
    v_world_pos = p;
    v_world_norm = a_norm;
    v_view_norm = vec3(dot(a_norm, u_view_right), dot(a_norm, u_view_up), dot(a_norm, u_view_back));
    v_uv0 = a_uv0;
    v_uv1 = a_uv1;
    v_color = a_color;
    v_crown_info = vec4(0.0);

    vec3 d = p - u_view_eye;
    float cx = dot(d, u_view_right);
    float cy = dot(d, u_view_up);
    float cz = -dot(d, u_view_back);
    v_cam_z = cz - u_depth_bias_m;

    if (u_view_ortho != 0) {
        float nx = (cx * u_view_focal) / (u_view_size.x * 0.5);
        float ny = (cy * u_view_focal) / (u_view_size.y * 0.5);
        float span = max(u_view_range.y * 2.0, 100.0);
        float nz = (cz - u_depth_bias_m - 0.001) / span;
        gl_Position = vec4(nx, ny, ff_ortho_clip_z(nz), 1.0);
    } else {
        float nx = (cx * u_view_focal) / (u_view_size.x * 0.5);
        float ny = (cy * u_view_focal) / (u_view_size.y * 0.5);
        float clip_z;
        if (abs(u_depth_bias_m) > 1e-7 && cz > u_view_near + u_depth_bias_m) {
            // depth of the biased point, kept at this vertex's w so rasterization stays put
            float cz_d = cz - u_depth_bias_m;
            clip_z = ff_clip_z(cz_d, u_view_near) * (cz / cz_d);
        } else {
            clip_z = ff_clip_z(cz, u_view_near);
        }
        gl_Position = vec4(nx, ny, clip_z, cz);
    }
}
"#;

pub(crate) const MESH_INSTANCED_VS: &str = r#"#version 330 core
layout(location = 0) in vec3 a_pos;
layout(location = 1) in vec3 a_norm;
layout(location = 2) in vec2 a_uv0;
layout(location = 3) in vec2 a_uv1;
layout(location = 4) in vec4 a_color;
layout(location = 5) in vec4 a_inst_c0;
layout(location = 6) in vec4 a_inst_c1;
layout(location = 7) in vec4 a_inst_c2;
layout(location = 8) in vec4 a_inst_c3;
layout(location = 9) in vec4 a_inst_tint;

uniform vec3 u_view_eye;
uniform vec3 u_view_right;
uniform vec3 u_view_up;
uniform vec3 u_view_back;
uniform float u_view_focal;
uniform vec2 u_view_size;
uniform int u_view_ortho;
uniform vec2 u_view_range;
uniform float u_view_near;
uniform float u_depth_bias_m;
uniform vec4 u_wind_params; // strength, time, gust_speed, height_scale
uniform vec4 u_crown_ext;   // cx, cy, cz, radius (>0 enables crown self-shadowing)
uniform vec3 u_render_origin; // instances are world space; the view is relative to this

out vec3 v_world_pos;
out vec3 v_world_norm;
out vec3 v_view_norm;
out vec2 v_uv0;
out vec2 v_uv1;
out vec4 v_color;
out float v_cam_z;
out vec4 v_crown_info;

void main() {
    vec3 lp = a_pos;
    if (u_wind_params.x > 0.0) {
        float wf = smoothstep(0.05, 0.85, max(lp.y, 0.0) / max(u_wind_params.w, 0.4));
        float gust = sin(dot(a_inst_c3.xz, vec2(0.11, 0.07)) - u_wind_params.y * u_wind_params.z + a_inst_tint.a * 6.2831853);
        float cam_d = length(a_inst_c3.xyz - u_render_origin - u_view_eye);
        float flutter = 0.05 * sin(u_wind_params.y * 4.3 + lp.y * 3.1 + a_inst_tint.a * 17.0) * (1.0 - smoothstep(25.0, 120.0, cam_d));
        lp.x += (gust * 0.14 + flutter) * u_wind_params.x * wf;
        lp.z += (gust * 0.07) * u_wind_params.x * wf;
    }
    mat4 inst_m = mat4(a_inst_c0, a_inst_c1, a_inst_c2, a_inst_c3);
    vec3 wp = (inst_m * vec4(lp, 1.0)).xyz;
    mat3 m3 = mat3(inst_m);
    float det = determinant(m3);
    mat3 nmat = abs(det) > 1e-12 ? transpose(inverse(m3)) : m3;
    vec3 wn = normalize(nmat * a_norm);

    v_world_norm = wn;
    v_view_norm = vec3(dot(wn, u_view_right), dot(wn, u_view_up), dot(wn, u_view_back));
    v_uv0 = a_uv0;
    v_uv1 = a_uv1;
    v_color = a_color * vec4(a_inst_tint.rgb, 1.0);
    if (u_crown_ext.w > 0.0) {
        vec3 crown_c = (inst_m * vec4(u_crown_ext.xyz, 1.0)).xyz;
        float s_max = max(length(a_inst_c0.xyz), max(length(a_inst_c1.xyz), length(a_inst_c2.xyz)));
        float crown_r = max(u_crown_ext.w * s_max, 0.05);
        v_crown_info = vec4(clamp((wp - crown_c) / crown_r, vec3(-1.0), vec3(1.0)), 1.0 + a_inst_tint.a);
    } else {
        v_crown_info = vec4(0.0);
    }
    wp -= u_render_origin;
    v_world_pos = wp;

    vec3 d = wp - u_view_eye;
    float cx = dot(d, u_view_right);
    float cy = dot(d, u_view_up);
    float cz = -dot(d, u_view_back);
    v_cam_z = cz - u_depth_bias_m;

    if (u_view_ortho != 0) {
        float nx = (cx * u_view_focal) / (u_view_size.x * 0.5);
        float ny = (cy * u_view_focal) / (u_view_size.y * 0.5);
        float span = max(u_view_range.y * 2.0, 100.0);
        float nz = (cz - u_depth_bias_m - 0.001) / span;
        gl_Position = vec4(nx, ny, ff_ortho_clip_z(nz), 1.0);
    } else {
        float nx = (cx * u_view_focal) / (u_view_size.x * 0.5);
        float ny = (cy * u_view_focal) / (u_view_size.y * 0.5);
        float clip_z;
        if (abs(u_depth_bias_m) > 1e-7 && cz > u_view_near + u_depth_bias_m) {
            // depth of the biased point, kept at this vertex's w so rasterization stays put
            float cz_d = cz - u_depth_bias_m;
            clip_z = ff_clip_z(cz_d, u_view_near) * (cz / cz_d);
        } else {
            clip_z = ff_clip_z(cz, u_view_near);
        }
        gl_Position = vec4(nx, ny, clip_z, cz);
    }
}
"#;

pub(crate) fn mesh_fs() -> String {
    let rain_source = include_str!("pipeline/rain.glsl");
    format!(
        r#"#version 330 core
#define FF_PLANAR_RECEIVER
uniform int u_planar_pass; // 0 off, 1 mirrored view, 2 main view
uniform int u_planar_aa; // 0 off, otherwise samples per output axis
uniform vec4 u_planar; // relative plane height, strength, roughness cutoff, tolerance
uniform float u_planar_stretch;
uniform int u_wet_film;
uniform sampler2D u_planar_tex;
float ff_planar_weight = 0.0;
in vec3 v_world_pos;
in vec3 v_world_norm;
in vec3 v_view_norm;
in vec2 v_uv0;
in vec2 v_uv1;
in vec4 v_color;
in float v_cam_z;
in vec4 v_crown_info;

layout(location = 0) out vec4 out_rt0;
layout(location = 1) out vec4 out_rt1;
layout(location = 2) out vec4 out_rt2;
layout(location = 3) out vec4 out_rt3;
layout(location = 4) out vec4 out_rt4;
layout(location = 5) out vec4 out_rt5;

{GLSL_COMMON_NOISE}
{GLSL_LIGHTING}

uniform int u_flat_shading;
uniform int u_cine_specular;
uniform bool u_is_timber; // wood grain runs along the normal map's U axis
uniform int u_is_emitter;
uniform int u_is_blend;
uniform float u_alpha_cut;
uniform vec4 u_base_factor;
uniform vec4 u_legacy_factor;
uniform float u_metallic;
uniform float u_rough;
uniform vec3 u_emission;
uniform float u_norm_scale;
uniform float u_ao_tex_strength;
uniform vec3 u_mask_rgb;
uniform float u_mask_id;
uniform float u_hero_mask;
uniform float u_glint_cap;

uniform int u_has_tex[5];
uniform int u_tex_uv[5];
uniform sampler2D u_tex[5];

// Ink & keyframed material uniforms
uniform int u_unlit;
uniform float u_mat_opacity;
uniform vec2 u_uv_offset;
uniform vec2 u_uv_scale;
uniform vec4 u_mat_color;
uniform vec4 u_mat_emit;
uniform int u_has_erosion;
uniform sampler2D u_erosion_tex;
uniform vec4 u_erosion_params; // (erosion, softness, edge_width, has_edge_color)
uniform vec3 u_edge_color;
uniform int u_has_back_tex;
uniform sampler2D u_back_tex;
uniform vec4 u_alpha_bands; // (b0, b1, b2, enabled > 0.5)

// Procedural override uniforms
uniform int u_proc_shader; // -1 = none, 0..=16 = procedural
uniform int u_crown_leaf; // 1 = leaf mesh of a crown_shadow instance group, 0 = everything else
uniform vec4 u_proc_color; // rgb + has_color(w > 0.5)
uniform vec4 u_proc_sec_color; // rgb + has_sec(w > 0.5)
uniform vec4 u_proc_emit; // rgb + has_emit(w > 0.5)
uniform vec4 u_proc_params0; // (rough, metal, strength, scale); rough/metal < 0 = keep the material's
uniform vec4 u_proc_params1; // (sheen, wear, wetness, dado_height)

// Combined NPR uniforms (scene + override)
uniform int u_npr_ramp; // 0=none, 1=cel, 2=ink
uniform float u_npr_bands;
uniform float u_npr_param1;
uniform vec3 u_npr_tint;
uniform vec4 u_npr_rim; // strength, power, backlit, unused
uniform vec3 u_npr_rim_col;
uniform float u_npr_sss_wrap;
uniform vec3 u_npr_sss_col;

vec2 sel_uv(int idx) {{
    return (idx == 1 ? v_uv1 : v_uv0) * u_uv_scale + u_uv_offset;
}}

float srgb_dec1(float x) {{
    return x <= 0.04045 ? x / 12.92 : pow((x + 0.055) / 1.055, 2.4);
}}

vec3 srgb_dec(vec3 c) {{
    return vec3(srgb_dec1(c.r), srgb_dec1(c.g), srgb_dec1(c.b));
}}

uniform float u_rain_time;
{rain_source}
vec4 eval_proc(
    int sh, vec3 q_in, vec3 world_p, vec3 wn, vec3 base_color,
    float base_rough, float base_metal, float strength, float scale, float wear, float wetness,
    float dado_height, bool has_sec, vec3 sec_color, vec3 eye_dir, out float out_rough, out float out_metal,
    out int has_new_metal, out vec3 out_emit, out int has_new_emit, out vec3 out_wn
) {{
    out_rough = base_rough;
    out_metal = base_metal;
    has_new_metal = 0;
    out_emit = vec3(0.0);
    has_new_emit = 0;
    out_wn = wn;
    if (sh == 17) {{
        float h = q_in.y;
        float cloud = ff_noise(vec3(q_in.x*2.3,h*0.6,q_in.z*2.3));
        float streak = ff_noise(vec3(q_in.x*9.0,h*1.5,q_in.z*9.0));
        // wear carries the substrate porosity: pores drink the water first, only the excess stands as a film.
        vec3 gn = v_world_norm*inversesqrt(max(dot(v_world_norm,v_world_norm),1e-12));
        vec3 offset = gn * min(0.18, 1.5/max(min(u_rain_scale.x,u_rain_scale.y),0.001));
        float expo = ff_exposure(v_world_pos + offset);
        float water = clamp(expo*wetness*((0.28+0.72*smoothstep(-0.35,0.85,wn.y))*(0.60+0.40*cloud)),0.0,1.0);
        float soak = wear*smoothstep(0.0,0.6,water);
        float edge = 0.05+0.65*wear;
        float film = smoothstep(edge,edge+0.5,water*(0.70+0.60*streak));
        // Paths follow the interpolated normal: normal-map detail would shred them.
        vec3 px = fwidth(world_p);
        // The planar mirror needs its authored smooth film; everything else stays satin to matte.
        bool receiver = u_planar_pass == 2 && gn.y > 0.98 && abs(v_world_pos.y-u_planar.x) <= u_planar.w;
        float film_rough = receiver ? 0.12 : mix(0.16,0.62,wear);
        if (!receiver) film *= mix(0.35,1.0,smoothstep(0.35,0.70,streak));
        // shortcut: one projection axis, so rivulets fade where a face turns 45 degrees; blend both axes if the gap shows.
        float flow = (1.0 - 0.85 * smoothstep(0.75,1.0,wear)) * expo*smoothstep(0.0,0.3,wetness)*smoothstep(0.2,0.6,sqrt(max(1.0-gn.y*gn.y,0.0)))
            *smoothstep(-0.5,-0.1,gn.y)*smoothstep(0.0,0.15,abs(abs(gn.x)-abs(gn.z)));
        float wick = 0.0;
        if (flow > 0.001) {{
            bool fx = abs(gn.x) > abs(gn.z);
            float cell = (fx ? world_p.z : world_p.x)/0.09;
            float lane = floor(cell);
            // Falls downhill on slopes as well as walls.
            float s = world_p.y-(fx ? world_p.x*sign(gn.x) : world_p.z*sign(gn.z));
            float id = ff_hash_u(uint(int(lane)),fx ? 1u : 0u,23u);
            // The path never moves; only the surges fed into it do, at one speed per path.
            float bend = ff_noise(vec3(s*3.0,lane,fx ? 5.0 : 9.0));
            float surge = smoothstep(0.42,0.72,ff_noise(vec3((s+u_rain_time*mix(0.14,0.32,id))*3.6,lane,fx ? 13.0 : 17.0)));
            float w = mix(0.0015,0.004,surge);
            // Widen to the pixel and dim by the same ratio, so distant rivulets fade instead of shimmering.
            float we = max(w,0.75*(fx ? px.z : px.x));
            float lateral = (cell-lane-0.5-(bend-0.5)*0.48)*0.09;
            float r = lateral/we;
            // Water wicks sideways into the pores. The stain is wider than the reflecting core.
            float band = mix(0.006,0.021,wetness);
            float footprint = max(band,we);
            wick = flow*smoothstep(0.18,0.45,id)*surge*(band/footprint)
                * (1.0-smoothstep(0.0,footprint,abs(lateral)));
            flow *= smoothstep(0.3,0.5,id)*(w/we)*max(1.0-r*r,0.0)*mix(0.3,1.0,surge);
            out_wn = normalize(wn+(fx ? vec3(0.0,0.0,1.0) : vec3(1.0,0.0,0.0))*(0.5*r*flow));
        }}
        float damp_rough = base_rough*(1.0-0.15*soak);
        out_rough = mix(damp_rough,min(damp_rough,film_rough-0.1*flow),max(film,0.85*flow));
        return vec4(base_color*(1.0-(0.40*soak+wear*(0.14*flow+0.32*wick))*(1.0-base_metal)),1.0);
    }}
    if (sh <= 0 || sh == 4 || sh == 5) {{
        return vec4(base_color, 1.0);
    }}
    vec3 q = q_in * scale;
    vec3 orig_n = wn;
    bool is_horiz = abs(orig_n.y) > 0.72;
    vec3 an = abs(wn);
    vec3 axis = (an.x > an.y && an.x > an.z) ? vec3(0.0, 0.0, 1.0) : vec3(1.0, 0.0, 0.0);
    vec3 t_ax = normalize(axis - wn * dot(wn, axis));
    vec3 b_ax = cross(wn, t_ax);
    vec3 ax0 = (an.y >= an.x && an.y >= an.z) ? vec3(1.0, 0.0, 0.0) : (an.x > an.z ? vec3(0.0, 0.0, 1.0) : vec3(1.0, 0.0, 0.0));
    vec3 ax1 = (an.y >= an.x && an.y >= an.z) ? vec3(0.0, 0.0, 1.0) : vec3(0.0, 1.0, 0.0);
    if (sh == 16 && an.y < 0.999) {{
        ax1 = normalize(vec3(0,1,0) - orig_n * orig_n.y);
        ax0 = cross(ax1, orig_n);
    }}
    float u = dot(q, ax0);
    float v = dot(q, ax1);
    bool need_bump = strength > 0.0;
    float eps = 0.001;
    vec3 rgb = base_color;
    vec3 dh_dq = vec3(0.0);

    if (sh == 1) {{
        // Wood
        float row = floor(v / 0.18);
        float up = u / 1.3 + 0.5 * mod(row, 2.0);
        float joint = clamp(min(abs(up - round(up)) * 1.3, abs(v / 0.18 - round(v / 0.18)) * 0.18) / 0.004, 0.0, 1.0);
        vec4 gg = ff_fbm_grad(vec3(up * 2.2, v * 45.0 + row * 13.0, q.y * 2.0));
        float plank = ff_noise(vec3(floor(up) * 1.618 + 0.37, row * 2.414 + 0.61, 0.5));
        vec3 pore_arg = vec3(up * 9.0, v * 60.0, q.y * 9.0);
        vec4 pg = need_bump ? ff_noise_grad(pore_arg) : vec4(ff_noise(pore_arg), 0.0, 0.0, 0.0);
        // Pores open in the dark grain and its fine octaves fray their edges; cel and ink ramps keep the plain pores.
        float fray = u_npr_ramp == 0 ? 0.5 : 0.0;
        float pore_sig = pg.x + (0.5 - gg.x) * fray;
        float pore_k = smoothstep(0.58, 0.86, pore_sig);
        float tone = (0.78 + gg.x * 0.42) * (0.58 + 0.42 * joint) * (0.90 + 0.20 * plank) * (1.0 - (0.12 + 0.16 * fray) * pore_k);
        rgb = base_color * tone;
        out_rough = clamp(base_rough + (1.0 - tone) * 0.28 + (plank - 0.5) * 0.10 + (0.10 + 0.08 * fray) * pore_k, 0.02, 1.0);
        if (need_bump) {{
            vec3 grain_g = ax0 * (gg.y * 2.2 / 1.3) + ax1 * (gg.z * 45.0) + vec3(0.0, gg.w * 2.0, 0.0);
            vec3 pore_g = ax0 * (pg.y * 9.0 / 1.3) + ax1 * (pg.z * 60.0) + vec3(0.0, pg.w * 9.0, 0.0) - grain_g * fray;
            vec3 dh_g = grain_g - pore_g * (smoothstep_deriv_ff(0.58, 0.86, pore_sig) * (0.2 + 0.4 * fray));
            vec3 qt = q + t_ax * eps;
            float rt = floor(dot(qt, ax1) / 0.18);
            float upt = dot(qt, ax0) / 1.3 + 0.5 * mod(rt, 2.0);
            float jt = clamp(min(abs(upt - round(upt)) * 1.3, abs(dot(qt, ax1) / 0.18 - round(dot(qt, ax1) / 0.18)) * 0.18) / 0.004, 0.0, 1.0);
            vec3 qb = q + b_ax * eps;
            float rb = floor(dot(qb, ax1) / 0.18);
            float upb = dot(qb, ax0) / 1.3 + 0.5 * mod(rb, 2.0);
            float jb = clamp(min(abs(upb - round(upb)) * 1.3, abs(dot(qb, ax1) / 0.18 - round(dot(qb, ax1) / 0.18)) * 0.18) / 0.004, 0.0, 1.0);
            dh_dq = dh_g * 0.0025 + (t_ax * ((jt - joint) / eps) + b_ax * ((jb - joint) / eps)) * 0.003;
        }}
    }} else if (sh == 2) {{
        // Plaster
        vec4 fg = need_bump ? ff_noise_grad(q * 95.0) : vec4(0.0);
        float tone = 0.94 + 0.12 * ff_fbm(q * 1.7);
        rgb = base_color * tone;
        out_rough = clamp(base_rough + (1.0 - tone) * 0.28, 0.02, 1.0);
        dh_dq = fg.yzw * (95.0 * 0.0014);
    }} else if (sh == 3) {{
        // Fabric
        float k = 6.28318530718 * 85.0;
        float wv = sin(u * k), wfv = sin(v * k);
        float tone = 0.95 + 0.05 * wv * wfv;
        rgb = base_color * tone;
        out_rough = clamp(base_rough + (1.0 - tone) * 0.28, 0.02, 1.0);
        if (need_bump) {{
            dh_dq = (ax0 * (k * cos(u * k) * (1.0 + wfv)) + ax1 * (k * cos(v * k) * (1.0 + wv))) * 0.0009;
        }}
    }} else if (sh == 6 || sh == 7 || sh == 15) {{
        // Concrete / WetConcrete / WetAsphalt (no slab joints)
        bool joints = sh != 15;
        vec3 cw = q + ff_warp(q * 0.75) * 0.38;
        float blotch = ff_fbm5(cw * 0.85 + vec3(1.3, 0.7, -2.1));
        vec4 mg = need_bump ? ff_fbm_grad(q * 3.4 + vec3(-2.3, 1.1, 0.9)) : vec4(ff_fbm(q * 3.4 + vec3(-2.3, 1.1, 0.9)), 0.0, 0.0, 0.0);
        vec4 sg = need_bump ? ff_noise_grad(q * 28.0) : vec4(ff_noise(q * 28.0), 0.0, 0.0, 0.0);
        vec4 grg = need_bump ? ff_noise_grad(q * 64.0) : vec4(ff_noise(q * 64.0), 0.0, 0.0, 0.0);
        vec4 crg = need_bump ? ff_ridged_fbm_grad(q * 1.75 + vec3(-0.9, 1.4, 2.2)) : vec4(ff_ridged_fbm(q * 1.75 + vec3(-0.9, 1.4, 2.2)), 0.0, 0.0, 0.0);
        float crack = smoothstep(0.75, 0.94, crg.x);
        float ju = abs(u / 1.8 - round(u / 1.8)) * 1.8;
        float jv = abs(v / 2.2 - round(v / 2.2)) * 2.2;
        float seam = joints ? clamp(min(ju, jv) / 0.006, 0.0, 1.0) : 1.0;
        // Asphalt (mirrors CPU): fine stones in a dark binder, oxidised and resealed patches.
        bool asphalt = !joints;
        float micro = asphalt ? clamp(2.0 / scale, 0.35, 1.0) : 1.0;
        float stones = 0.0;
        vec3 stones_g = vec3(0.0);
        float reseal = 0.0;
        if (asphalt) {{
            vec3 agg_arg = q * 44.0 + vec3(3.7, -0.4, 1.6);
            vec4 ag = need_bump ? ff_noise_grad(agg_arg) : vec4(ff_noise(agg_arg), 0.0, 0.0, 0.0);
            float sf = ag.x * 0.7 + sg.x * 0.3;
            stones = smoothstep(0.56, 0.78, sf);
            stones_g = (ag.yzw * (44.0 * 0.7) + sg.yzw * (28.0 * 0.3)) * smoothstep_deriv_ff(0.56, 0.78, sf);
            reseal = smoothstep(0.64, 0.70, ff_noise(q * 0.45 + vec3(-4.2, 0.8, 2.9)));
        }}
        float oxid = smoothstep(0.40, 0.80, blotch);
        float mold_mask = asphalt ? 0.0 : smoothstep(0.42, 0.76, blotch);
        float dry_tone = asphalt
            ? (0.74 + 0.12 * mg.x + 0.05 * grg.x + 0.22 * stones) * (1.0 + wear * 0.16 * oxid)
                * (1.0 - 0.16 * reseal) * (1.0 - wear * 0.30 * crack)
            : (0.78 + 0.22 * blotch + 0.14 * mg.x + 0.08 * sg.x + 0.04 * grg.x)
                * (1.0 - wear * 0.44 * mold_mask) * (1.0 - wear * 0.42 * crack) * (0.64 + 0.36 * seam);
        float y_w = q.y / scale;
        if (sh == 6) {{
            if (is_horiz) {{
                float leak = smoothstep(0.50, 0.78, ff_fbm5(vec3(q.x * 1.1 + 1.9, q.y, q.z * 0.9 - 1.4)));
                float pit = smoothstep(0.76, 0.90, ff_noise(q * 18.0) * 0.6 + ff_fbm(q * 4.5) * 0.4);
                dry_tone *= (1.0 - wear * 0.34 * leak) * (1.0 - wear * 0.18 * pit);
            }} else {{
                vec3 sw = ff_warp(q * 0.8);
                float runoff = ff_noise(vec3(u * 6.5 + sw.x * 1.5, q.y * 0.22, v * 0.35));
                float bg = 1.0 - smoothstep(0.0, 0.45, max(y_w, 0.0));
                dry_tone *= 1.0 - wear * (0.30 * smoothstep(0.46, 0.85, runoff) + 0.24 * bg);
            }}
        }}
        rgb = vec3(
            base_color.r * dry_tone * (1.0 - wear * 0.08 * mold_mask),
            base_color.g * dry_tone * (1.0 - wear * 0.04 * mold_mask),
            base_color.b * dry_tone * (1.0 - wear * 0.12 * mold_mask)
        );
        out_rough = clamp(asphalt
            ? base_rough + wear * 0.08 * oxid - 0.06 * reseal - 0.06 * micro * stones + 0.06 * crack
            : base_rough + (0.60 - blotch) * 0.14 + 0.08 * crack, 0.10, 0.98);
        float base_h = 0.0018 * sg.x + 0.0007 * micro * grg.x + 0.0014 * mg.x - 0.0042 * crack + 0.0020 * seam
            + 0.0016 * micro * stones;
        if (need_bump) {{
            vec3 qt = q + t_ax * eps;
            float jut = abs(dot(qt, ax0) / 1.8 - round(dot(qt, ax0) / 1.8)) * 1.8;
            float jvt = abs(dot(qt, ax1) / 2.2 - round(dot(qt, ax1) / 2.2)) * 2.2;
            float st = joints ? clamp(min(jut, jvt) / 0.006, 0.0, 1.0) : 1.0;
            vec3 qb = q + b_ax * eps;
            float jub = abs(dot(qb, ax0) / 1.8 - round(dot(qb, ax0) / 1.8)) * 1.8;
            float jvb = abs(dot(qb, ax1) / 2.2 - round(dot(qb, ax1) / 2.2)) * 2.2;
            float sb = joints ? clamp(min(jub, jvb) / 0.006, 0.0, 1.0) : 1.0;
            vec3 cg = crg.yzw * (smoothstep_deriv_ff(0.75, 0.94, crg.x) * 1.75);
            dh_dq = sg.yzw * (0.0018 * 28.0) + grg.yzw * (0.0007 * 64.0 * micro) + mg.yzw * (0.0014 * 3.4)
                - cg * 0.0042 + (t_ax * ((st - seam) / eps) + b_ax * ((sb - seam) / eps)) * 0.0020
                + stones_g * (0.0016 * micro);
        }}
        if (sh != 6) {{
            vec3 pw = q + ff_warp(q * 0.62) * 0.42;
            vec3 pf_arg = vec3(pw.x * 0.50 + 2.4, pw.y * 0.28, pw.z * 0.58 - 1.3);
            vec4 pfg = need_bump ? ff_fbm5_grad(pf_arg) : vec4(ff_fbm5(pf_arg), 0.0, 0.0, 0.0);
            vec3 edge_arg = q * 11.0 + vec3(0.7, -1.9, 3.3);
            vec3 region_arg = q * 0.17 + vec3(5.1, -2.7, 1.9);
            vec4 eg = need_bump ? ff_noise_grad(edge_arg) : vec4(ff_noise(edge_arg), 0.0, 0.0, 0.0);
            vec4 rgn = need_bump ? ff_noise_grad(region_arg) : vec4(ff_noise(region_arg), 0.0, 0.0, 0.0);
            // Asphalt: pools gather in the mottle lows, sparser, only on flat ground.
            float sink = asphalt ? 0.14 : 0.0;
            pfg.x += (eg.x - 0.5) * 0.10 - (rgn.x - 0.5) * 0.16 + (0.5 - mg.x) * sink;
            float th = asphalt ? 0.70 - wetness * 0.32 : 0.61 - wetness * 0.35;
            float pool_k = (asphalt && !is_horiz) ? 0.0 : 1.0;
            float wet_core = pool_k * smoothstep(th, th + 0.22, pfg.x);
            float damp_film = smoothstep(th - 0.22, th + 0.12, pfg.x);
            float wet_rim = damp_film * (1.0 - wet_core);
            // Wet asphalt darkens deeply but its shoulder stays diffuse (no glossy bands).
            vec4 wk = asphalt ? vec4(0.26, 0.34, 0.46, 0.05 + 0.05 * eg.x) : vec4(0.30, 0.16, 0.34, 0.045);
            rgb *= 1.0 - wk.x * wet_core - wk.y * damp_film - 0.10 * wet_rim;
            float dr = clamp(out_rough + (wk.z - out_rough) * damp_film + (0.5 - mg.x) * 0.10 + (sg.x - 0.5) * 0.12, 0.18, 0.94);
            out_rough = dr + (wk.w - dr) * wet_core;
            if (need_bump) {{
                vec3 pfg_s = vec3(pfg.y * 0.50, pfg.z * 0.28, pfg.w * 0.58) + eg.yzw * (11.0 * 0.10) - rgn.yzw * (0.17 * 0.16)
                    - mg.yzw * (3.4 * sink);
                vec3 wcg = pfg_s * (pool_k * smoothstep_deriv_ff(th, th + 0.22, pfg.x));
                vec3 dfg = pfg_s * smoothstep_deriv_ff(th - 0.22, th + 0.12, pfg.x);
                vec3 wrg = dfg * (1.0 - wet_core) - wcg * damp_film;
                float a = 1.0 - 0.84 * wet_core;
                float bm = 1.0 - 0.32 * damp_film;
                dh_dq = dh_dq * (a * bm) - wcg * (0.84 * base_h * bm) - dfg * (0.32 * base_h * a) - wrg * 0.0005;
            }}
        }}
        out_rough = clamp(out_rough, 0.03, 1.0);
    }} else if (sh == 8) {{
        // WeatheredWall
        float y_w = q.y / scale;
        vec3 sw = ff_warp(q * 0.85);
        vec3 st_arg = vec3(q.x * 1.15 + sw.x * 0.42, q.y * 0.34, q.z * 1.15 + sw.z * 0.42);
        vec4 stg = need_bump ? ff_fbm5_grad(st_arg) : vec4(ff_fbm5(st_arg), 0.0, 0.0, 0.0);
        float sb = ff_noise(vec3(u * 4.8 + sw.x * 1.2, q.y * 0.24, v * 0.25));
        float sf = ff_noise(vec3(u * 14.0 + sw.x * 1.8, q.y * 0.40, v * 0.4));
        vec4 fng = need_bump ? ff_noise_grad(q * 38.0) : vec4(ff_noise(q * 38.0), 0.0, 0.0, 0.0);
        vec4 grg = need_bump ? ff_noise_grad(q * 92.0) : vec4(ff_noise(q * 92.0), 0.0, 0.0, 0.0);
        float pore = smoothstep(0.60, 0.82, grg.x);
        float rgate = smoothstep(0.35, 0.70, ff_noise(vec3(u * 1.9 + 5.3, q.y * 0.12, v * 0.2)));
        vec4 crg = need_bump ? ff_ridged_fbm_grad(q * 2.2 + vec3(2.1, -0.7, 1.3)) : vec4(ff_ridged_fbm(q * 2.2 + vec3(2.1, -0.7, 1.3)), 0.0, 0.0, 0.0);
        float crack = smoothstep(0.77, 0.95, crg.x);
        vec3 pw = q + ff_warp(q * 0.95) * 0.28;
        vec3 mp_arg = vec3(pw.x * 1.45 + 3.7, pw.y * 1.65, pw.z * 1.45 - 2.4);
        vec4 mpg = need_bump ? ff_fbm5_grad(mp_arg) : vec4(ff_fbm5(mp_arg), 0.0, 0.0, 0.0);
        vec4 frg = need_bump ? ff_ridged_fbm_grad(q * 3.6 + vec3(-1.2, 0.9, 2.1)) : vec4(ff_ridged_fbm(q * 3.6 + vec3(-1.2, 0.9, 2.1)), 0.0, 0.0, 0.0);
        vec4 ctg = need_bump ? ff_noise_grad(q * 36.0) : vec4(ff_noise(q * 36.0), 0.0, 0.0, 0.0);
        float flake = mpg.x + (frg.x - 0.5) * 0.30 + (ctg.x - 0.5) * 0.14 + (fng.x - 0.5) * 0.06;
        bool is_dado = has_sec && y_w < dado_height + (mpg.x - 0.5) * 0.035;
        float damp_z = (1.0 - smoothstep(0.0, 0.42, max(y_w, 0.0))) * 0.16
            + (1.0 - smoothstep(0.0, 0.13, abs(y_w - dado_height))) * 0.13
            + smoothstep(2.35, 2.75, y_w) * 0.12;
        // Damp only accelerates existing wear; broad stain noise breaks the damp bands horizontally.
        float damp_v = 0.5 + stg.x;
        float cut = clamp(1.20 - wear * (0.50 + damp_z * damp_v), 0.55, 1.20);
        float peel = smoothstep(cut, cut + 0.030, flake);
        float lip_lo = smoothstep(cut - 0.024, cut, flake);
        float lip = lip_lo * (1.0 - peel);
        float undercut = smoothstep(cut, cut + 0.032, flake) * (1.0 - smoothstep(cut + 0.032, cut + 0.068, flake));
        vec3 paint_rgb = is_dado ? sec_color : base_color;
        // Capillary rise stops at an uneven evaporation front with a faint salt tide line.
        float damp_h = 0.20 + 0.22 * mpg.x + 0.06 * fng.x;
        float r_damp = 1.0 - wear * (0.26 * (1.0 - smoothstep(damp_h * 0.55, damp_h, max(y_w, 0.0)))
            + 0.05 * (1.0 - smoothstep(0.0, 0.05, abs(y_w - damp_h))));
        float c_soot = 1.0 - wear * 0.22 * smoothstep(2.38, 2.76, y_w + (stg.x - 0.5) * 0.30);
        // Blend broad, mid and fine scales so grime breaks up instead of forming large blotches.
        float dirt_sig = stg.x * 0.58 + mpg.x * 0.27 + fng.x * 0.15;
        float stain_k = wear * smoothstep(0.47, 0.72, dirt_sig) * (0.78 + 0.22 * grg.x) * 0.75;
        float drip = (1.0 - wear * (0.20 * smoothstep(0.46, 0.84, sb) + 0.14 * smoothstep(0.48, 0.86, sf))
            * (0.35 + 0.65 * rgate) * (0.65 + 0.35 * (1.0 - smoothstep(0.0, 1.4, max(y_w - 0.5, 0.0))))) * r_damp * c_soot;
        float cr_dark = 1.0 - wear * 0.30 * crack;
        vec3 exposed = is_dado ? vec3(0.18, 0.19, 0.17) : vec3(0.24, 0.23, 0.20);
        float m_grit = 0.72 + 0.26 * ff_fbm(q * 8.5) + 0.14 * ff_noise(q * 52.0);
        vec3 coated = paint_rgb * (0.86 + 0.16 * stg.x) * (0.96 + 0.08 * fng.x) * (1.0 - stain_k * (1.0 - vec3(0.82, 0.80, 0.64)) * 0.75) * drip * cr_dark * (1.0 - 0.07 * pore)
            + 0.02 * lip * max(paint_rgb, vec3(0.15));
        vec3 under = mix(exposed, paint_rgb * 0.75, 0.35) * m_grit * cr_dark * r_damp * (1.0 - 0.34 * undercut) * (1.0 - 0.10 * pore);
        rgb = clamp(mix(coated, under, peel), 0.0, 1.0);
        if (u_proc_color.w > 0.5) rgb = mix(rgb, base_color, 0.15);
        float coat_r = is_dado ? clamp(base_rough * 0.66, 0.28, 0.88) : base_rough;
        out_rough = clamp(coat_r + (0.94 - coat_r) * peel + 0.12 * (1.0 - drip) + 0.08 * crack + (fng.x - 0.5) * 0.10
            + (stg.x - 0.5) * 0.10 + (mpg.x - 0.5) * 0.06 + 0.05 * pore + 0.06 * stain_k, 0.05, 1.0);
        if (need_bump) {{
            vec3 stg_v = vec3(stg.y * 1.15, stg.z * 0.34, stg.w * 1.15);
            vec3 mpg_v = vec3(mpg.y * 1.45, mpg.z * 1.65, mpg.w * 1.45);
            vec3 cg = crg.yzw * (smoothstep_deriv_ff(0.77, 0.95, crg.x) * 2.2);
            vec3 flk_g = mpg_v + frg.yzw * (0.30 * 3.6) + ctg.yzw * (0.14 * 36.0) + fng.yzw * (0.06 * 38.0);
            float cut_unc = 1.20 - wear * (0.50 + damp_z * damp_v);
            vec3 cut_g = vec3(0.0);
            if (cut_unc >= 0.55 && cut_unc <= 1.20) {{
                float dy = (y_w > 0.0 ? -smoothstep_deriv_ff(0.0, 0.42, y_w) * 0.16 : 0.0)
                    + (abs(y_w - dado_height) > 1e-9 ? -smoothstep_deriv_ff(0.0, 0.13, abs(y_w - dado_height)) * 0.13 * sign(y_w - dado_height) : 0.0)
                    + smoothstep_deriv_ff(2.35, 2.75, y_w) * 0.12;
                cut_g = -wear * (vec3(0.0, damp_v * dy / scale, 0.0) + damp_z * stg_v);
            }}
            vec3 dpa = flk_g - cut_g;
            vec3 pg = dpa * smoothstep_deriv_ff(cut, cut + 0.030, flake);
            vec3 llg = dpa * smoothstep_deriv_ff(cut - 0.024, cut, flake);
            vec3 lip_g = llg * (1.0 - peel) - pg * lip_lo;
            vec3 pore_g = grg.yzw * (92.0 * smoothstep_deriv_ff(0.60, 0.82, grg.x));
            dh_dq = fng.yzw * (0.0011 * 38.0) + grg.yzw * (0.0005 * 92.0) - pg * 0.0024 + lip_g * 0.0018 - cg * 0.0022 + stg_v * 0.0007
                + mpg_v * 0.0009 + frg.yzw * (0.0004 * 3.6) - pore_g * 0.0006;
        }}
    }} else if (sh == 9) {{
        // BrushedMetal
        bool vg = ax1.y > 0.5;
        float bu = vg ? v : u, bv = vg ? u : v;
        vec3 au = vg ? ax1 : ax0, av = vg ? ax0 : ax1;
        vec4 bg = need_bump ? ff_noise_grad(vec3(bu * 145.0 + 0.137, bv * 5.5, q.z * 14.0)) : vec4(ff_noise(vec3(bu * 145.0 + 0.137, bv * 5.5, q.z * 14.0)), 0.0, 0.0, 0.0);
        vec4 gg = need_bump ? ff_noise_grad(vec3(bu * 230.0 + 0.271, bv * 11.0, q.x * 6.0)) : vec4(ff_noise(vec3(bu * 230.0 + 0.271, bv * 11.0, q.x * 6.0)), 0.0, 0.0, 0.0);
        vec4 scg = need_bump ? ff_ridged_grad(vec3((u + v * 0.65) * 18.0, (v - u * 0.65) * 2.5, q.z * 8.0)) : vec4(ff_ridged(vec3((u + v * 0.65) * 18.0, (v - u * 0.65) * 2.5, q.z * 8.0)), 0.0, 0.0, 0.0);
        float sc = smoothstep(0.84, 0.97, scg.x);
        float sm = ff_fbm5(q * 2.4 + vec3(-1.4, 0.8, 2.5));
        float pat = 1.0 - wear * 0.38 * smoothstep(0.42, 0.78, sm);
        float tone = (0.84 + 0.20 * bg.x + 0.06 * gg.x) * pat * (1.0 + 0.14 * sc);
        float rust = wear * 0.30 * smoothstep(0.56, 0.86, sm);
        rgb = base_color * tone;
        rgb.r = min(rgb.r + rust * 0.08, 1.0);
        rgb.g = max(rgb.g * (1.0 - rust * 0.24), 0.0);
        rgb.b = max(rgb.b * (1.0 - rust * 0.38), 0.0);
        out_rough = clamp(base_rough + (0.5 - bg.x) * 0.14 + wear * 0.24 * smoothstep(0.46, 0.82, sm) - 0.10 * sc, 0.14, 0.68);
        if (need_bump) {{
            vec3 bq = au * (bg.y * 145.0) + av * (bg.z * 5.5) + vec3(0.0, 0.0, bg.w * 14.0);
            vec3 gq = au * (gg.y * 230.0) + av * (gg.z * 11.0) + vec3(gg.w * 6.0, 0.0, 0.0);
            float sd = smoothstep_deriv_ff(0.84, 0.97, scg.x);
            vec3 scq = ((ax0 + ax1 * 0.65) * (scg.y * 18.0) + (ax1 - ax0 * 0.65) * (scg.z * 2.5) + vec3(0.0, 0.0, scg.w * 8.0)) * sd;
            dh_dq = bq * 0.0005 + gq * 0.00025 - scq * 0.0009;
        }}
    }} else if (sh == 10) {{
        // PaintedMetal
        float y_w = q.y / scale;
        float dust = ff_fbm5(q * 2.3 + vec3(0.7, -1.5, 2.9));
        vec4 eng = need_bump ? ff_noise_grad(q * 58.0) : vec4(ff_noise(q * 58.0), 0.0, 0.0, 0.0);
        vec3 sw = ff_warp(q * 1.1);
        float rain = ff_noise(vec3(u * 8.0 + sw.x * 1.4, q.y * 0.35, v * 0.3));
        float hsm = (1.0 - smoothstep(0.0, 0.38, abs(y_w - 1.05))) * smoothstep(0.44, 0.78, ff_fbm(q * 4.2));
        vec4 scg = need_bump ? ff_ridged_grad(vec3((u + v * 0.7) * 38.0, (v - u * 0.7) * 16.0, q.z * 12.0)) : vec4(ff_ridged(vec3((u + v * 0.7) * 38.0, (v - u * 0.7) * 16.0, q.z * 12.0)), 0.0, 0.0, 0.0);
        float scuff = smoothstep(0.90, 0.985, scg.x);
        vec4 cs0 = need_bump ? ff_fbm5_grad(q * 3.2 + vec3(-2.1, 1.4, 0.8)) : vec4(ff_fbm5(q * 3.2 + vec3(-2.1, 1.4, 0.8)), 0.0, 0.0, 0.0);
        vec4 cs1 = need_bump ? ff_ridged_fbm_grad(q * 5.2 + vec3(1.3, -0.8, 2.2)) : vec4(ff_ridged_fbm(q * 5.2 + vec3(1.3, -0.8, 2.2)), 0.0, 0.0, 0.0);
        float chip_sig = cs0.x * 0.74 + cs1.x * 0.26;
        float edge_b = (1.0 - smoothstep(0.0, 0.22, max(y_w, 0.0))) * 0.08 + (1.0 - smoothstep(0.0, 0.30, abs(y_w - 1.0))) * 0.05;
        float c_cut = clamp(0.83 - wear * 0.10 - edge_b, 0.62, 0.90);
        float chip = smoothstep(c_cut, c_cut + 0.025, chip_sig);
        float dk = wear * smoothstep(0.45, 0.78, dust);
        float rk = wear * smoothstep(0.56, 0.85, rain) * 0.45;
        float pt = (0.88 + 0.12 * eng.x) * (1.0 - dk * 0.26) * (1.0 - wear * 0.28 * hsm) * (1.0 - rk * 0.45) * (1.0 + 0.04 * scuff);
        vec3 coated = clamp(base_color * pt + vec3(rk * 0.06, 0.0, 0.0), 0.0, 1.0);
        vec3 under = vec3(0.09, 0.075, 0.068) * (0.8 + 0.35 * eng.x);
        rgb = mix(coated, under, chip);
        out_rough = clamp(base_rough + dk * 0.22 + wear * 0.18 * hsm + chip * 0.26 - scuff * 0.05, 0.14, 0.92);
        out_metal = clamp(base_metal * (1.0 - dk * 0.45) + chip * 0.38, 0.0, 1.0);
        has_new_metal = 1;
        if (need_bump) {{
            vec3 scq = ((ax0 + ax1 * 0.7) * (scg.y * 38.0) + (ax1 - ax0 * 0.7) * (scg.z * 16.0) + vec3(0.0, 0.0, scg.w * 12.0)) * smoothstep_deriv_ff(0.90, 0.985, scg.x);
            float dy = (y_w > 0.0 ? -smoothstep_deriv_ff(0.0, 0.22, y_w) * 0.08 : 0.0)
                + (abs(y_w - 1.0) > 1e-9 ? -smoothstep_deriv_ff(0.0, 0.30, abs(y_w - 1.0)) * 0.05 * sign(y_w - 1.0) : 0.0);
            float cu = 0.83 - wear * 0.10 - edge_b;
            vec3 cg = (cu >= 0.62 && cu <= 0.90) ? vec3(0.0, -dy / scale, 0.0) : vec3(0.0);
            vec3 sig_g = cs0.yzw * (0.74 * 3.2) + cs1.yzw * (0.26 * 5.2);
            vec3 chip_g = (sig_g - cg) * smoothstep_deriv_ff(c_cut, c_cut + 0.025, chip_sig);
            dh_dq = eng.yzw * (0.0005 * 58.0) - chip_g * 0.0014 - scq * 0.00035;
        }}
    }} else if (sh == 11) {{
        // BuildingFacade
        if (is_horiz) {{
            vec4 rt = need_bump ? ff_fbm_grad(q * 0.45 + vec3(1.1, 0.0, -2.3)) : vec4(ff_fbm(q * 0.45 + vec3(1.1, 0.0, -2.3)), 0.0, 0.0, 0.0);
            rgb = base_color * (0.72 + 0.38 * rt.x);
            out_rough = 0.92;
            out_metal = 0.02;
            has_new_metal = 1;
            dh_dq = rt.yzw * (0.45 * 0.38 * 0.0015);
        }} else {{
            float uc = u / 3.2, vc = v / 2.85;
            float lu = fract(uc), lv = fract(vc);
            bool on_wall = lu < 0.16 || lu > 0.84 || lv < 0.24 || lv > 0.84;
            float wu = (lu - 0.16) / 0.68, wv = (lv - 0.24) / 0.60;
            bool is_frame = !on_wall && (wu < 0.05 || wu > 0.95 || wv < 0.06 || wv > 0.94 || abs(wu - 0.50) < 0.025 || abs(wv - 0.34) < 0.022);
            if (on_wall) {{
                vec4 w0 = need_bump ? ff_fbm_grad(q * 0.55 + vec3(2.3, 1.1, -1.7)) : vec4(ff_fbm(q * 0.55 + vec3(2.3, 1.1, -1.7)), 0.0, 0.0, 0.0);
                vec4 w1 = need_bump ? ff_noise_grad(q * 4.5) : vec4(ff_noise(q * 4.5), 0.0, 0.0, 0.0);
                float uc_dark = (lv > 0.76 && lv <= 0.84 && lu > 0.16 && lu < 0.84) ? 0.62 : 1.0;
                rgb = base_color * ((0.78 + 0.28 * w0.x + 0.08 * w1.x) * uc_dark);
                out_rough = 0.90;
                out_metal = 0.04;
                has_new_metal = 1;
                dh_dq = (w0.yzw * (0.28 * 0.55) + w1.yzw * (0.08 * 4.5)) * 0.0012;
            }} else if (is_frame) {{
                rgb = vec3(0.012, 0.014, 0.018);
                out_rough = 0.55;
                out_metal = 0.35;
                has_new_metal = 1;
            }} else {{
                int bx = int(floor(uc)), fy = int(floor(vc));
                int face_id = abs(orig_n.x) > abs(orig_n.z) ? (orig_n.x > 0.0 ? 1 : 2) : (orig_n.z > 0.0 ? 3 : 4);
                float h0 = ff_cell_hash(bx, fy, face_id);
                float h1 = ff_cell_hash(bx + 17, fy * 3 - 5, face_id + 11);
                float h2 = ff_cell_hash(bx - 29, fy * 7 + 13, face_id + 23);
                if (h0 < clamp(wear, 0.02, 0.65)) {{
                    vec3 tint = h1 < 0.52 ? vec3(1.00, 0.68, 0.30) : (h1 < 0.80 ? vec3(0.95, 0.86, 0.64) : vec3(0.42, 0.64, 0.98));
                    float curt = 0.70 + 0.30 * (sin(wu * 9.0 + h2 * 6.28318530718) * 0.5 + 0.5);
                    float pow_w = (0.55 + 0.85 * h2) * curt * (0.58 + 0.52 * wv);
                    rgb = tint * (0.24 * curt);
                    out_rough = 0.18;
                    out_metal = 0.0;
                    has_new_metal = 1;
                    out_emit = tint * pow_w;
                    has_new_emit = 1;
                }} else {{
                    rgb = vec3(0.015, 0.026, 0.045);
                    out_rough = 0.14;
                    out_metal = 0.10;
                    has_new_metal = 1;
                }}
            }}
        }}
    }} else if (sh == 12) {{
        // WeatheredMetal: panel seams, rain/soot drips, rust runs/bleeds, settled dust
        float ju = abs(u / 1.4 - round(u / 1.4)) * 1.4;
        float jv = abs(v / 1.8 - round(v / 1.8)) * 1.8;
        float seam = clamp(min(ju, jv) / 0.012, 0.0, 1.0);
        float row_id = floor(v / 1.8);
        float below = clamp(v / 1.8 - row_id, 0.0, 1.0);
        float drip = smoothstep(0.54, 0.80, ff_noise(vec3(u * 4.2, row_id * 2.7, q.z * 0.5))) * (1.0 - smoothstep(0.0, 0.65, below));
        float rust_run = smoothstep(0.58, 0.78, ff_noise(vec3(u * 1.1, row_id, 0.4))) * (1.0 - smoothstep(0.0, 0.75, below));
        float rust_bleed = smoothstep(0.62, 0.80, ff_noise(vec3(u * 6.5, v * 2.1, 1.7))) * (1.0 - smoothstep(0.0, 0.45, below));
        float grime = clamp(wear * (0.45 * drip + 0.25 * (1.0 - seam)), 0.0, 0.85);
        float rust = clamp(wear * (0.72 * rust_run + 0.55 * rust_bleed), 0.0, 0.90);
        float dust = orig_n.y > 0.45 ? wear * smoothstep(0.45, 0.75, orig_n.y) * 0.32 : 0.0;
        vec4 gr = need_bump ? ff_fbm_grad(q * 6.0) : vec4(ff_fbm(q * 6.0), 0.0, 0.0, 0.0);
        float tone = (0.90 + 0.16 * gr.x) * (0.58 + 0.42 * seam) * (1.0 - grime * 0.50);
        vec3 rust_col = vec3(base_color.r * 0.68 + 0.22 * rust_bleed, base_color.g * 0.39 + 0.08 * rust_bleed, base_color.b * 0.22);
        vec3 c0 = base_color * tone;
        vec3 c1 = mix(c0, rust_col, rust);
        rgb = clamp(mix(c1, vec3(0.44, 0.40, 0.34), dust), 0.0, 1.0);
        out_rough = clamp(base_rough + rust * 0.52 + grime * 0.25 + dust * 0.40, 0.14, 0.95);
        out_metal = clamp(base_metal * (1.0 - rust * 0.90) * (1.0 - dust * 0.65), 0.0, 1.0);
        has_new_metal = 1;
        if (need_bump) {{
            float eps = 0.004;
            vec3 qp = q + t_ax * eps;
            float up = dot(qp, ax0), vp = dot(qp, ax1);
            float sp = clamp(min(abs(up / 1.4 - round(up / 1.4)) * 1.4, abs(vp / 1.8 - round(vp / 1.8)) * 1.8) / 0.012, 0.0, 1.0);
            vec3 qb = q + b_ax * eps;
            float ub = dot(qb, ax0), vb = dot(qb, ax1);
            float sb = clamp(min(abs(ub / 1.4 - round(ub / 1.4)) * 1.4, abs(vb / 1.8 - round(vb / 1.8)) * 1.8) / 0.012, 0.0, 1.0);
            dh_dq = gr.yzw * (0.0012 * 6.0) + (t_ax * ((sp - seam) / eps) + b_ax * ((sb - seam) / eps)) * 0.0024;
        }}
    }} else if (sh == 13) {{
        // Terrain: bedded strata, sine ledges, desert varnish, ragged snow line
        float steep = smoothstep(0.32, 0.72, 1.0 - orig_n.y);
        float bed_warp = ff_noise(world_p * 0.015) * 6.0;
        float z_bed = world_p.y + 16.0 * sin(world_p.x * 0.0019) + 10.0 * sin(world_p.z * 0.0016) + bed_warp;
        float form = ff_noise(vec3(z_bed * 0.0085, world_p.x * 0.0004, world_p.z * 0.0004));
        float led = 0.5 + 0.5 * sin(6.28318530718 * (z_bed / 28.0 + 0.25 * ff_noise(vec3(world_p.x * 0.003, 0.0, world_p.z * 0.003))));
        float band_mod = (0.88 + 0.18 * form + (0.08 * led - 0.04)) * wear + (1.0 - wear);
        float soil_det = 0.84 + 0.30 * ff_fbm(world_p * 0.16);
        vec3 soil_rgb = base_color * soil_det;
        vec3 rock_src = sec_color;
        float varnish = 1.0 - 0.24 * smoothstep(0.60, 0.90, steep) * smoothstep(0.45, 0.80, ff_noise(vec3(world_p.x * 0.08, world_p.y * 0.01, world_p.z * 0.08)));
        vec3 rock_rgb = rock_src * band_mod * varnish;
        rgb = mix(soil_rgb, rock_rgb, 0.15 + steep * 0.70);
        out_rough = base_rough + steep * 0.05;
        if (dado_height > 1.0) {{
            float ragged = (ff_fbm(vec3(world_p.x * 0.006, 0.0, world_p.z * 0.006)) - 0.5) * 45.0;
            float snow_h = dado_height + ragged;
            float snow = smoothstep(snow_h - 14.0, snow_h + 18.0, world_p.y) * smoothstep(0.42, 0.72, orig_n.y) * 0.5;
            rgb = mix(rgb, vec3(0.70, 0.72, 0.76), snow);
            out_rough = mix(out_rough, 0.62, snow);
        }}
        out_rough = clamp(out_rough, 0.1, 0.98);
        if (need_bump) {{
            vec4 tg = ff_fbm_grad(world_p * 0.24);
            dh_dq = tg.yzw * 0.0018;
        }}
        out_metal = 0.0;
        has_new_metal = 1;
    }} else if (sh == 14) {{
        // Foliage: per-cluster hue/brightness shift + micro bump
        float h0 = ff_noise(world_p * 4.5 + vec3(1.3, 0.7, -2.1));
        float br = 0.82 + 0.36 * h0;
        float warm = wear * smoothstep(0.55, 0.90, h0) * 0.45;
        rgb = clamp(vec3(
            base_color.r * br * (1.0 + warm * 0.35),
            base_color.g * br * (1.0 - warm * 0.12),
            base_color.b * br * (1.0 - warm * 0.35)
        ), 0.0, 1.0);
        out_rough = clamp(base_rough + (h0 - 0.5) * 0.18, 0.35, 0.92);
        out_metal = 0.0;
        has_new_metal = 1;
        if (need_bump) {{
            dh_dq = ff_fbm_grad(q * 7.5).yzw * 0.0012;
        }}
    }} else if (sh == 16) {{
        // Interior window: 1-cell-deep lit room behind glass along the view ray (interior_window_light)
        vec3 d = vec3(-dot(eye_dir, ax0), -dot(eye_dir, ax1), max(abs(dot(eye_dir, orig_n)), 0.05));
        vec2 f = vec2(u - floor(u), v - floor(v));
        float tx = d.x > 0.0 ? (1.0 - f.x) / d.x : (d.x < 0.0 ? -f.x / d.x : 1e9);
        float ty = d.y > 0.0 ? (1.0 - f.y) / d.y : (d.y < 0.0 ? -f.y / d.y : 1e9);
        float tz = 1.0 / d.z;
        float tt = min(min(tx, ty), tz);
        vec3 h = vec3(f, 0.0) + d * tt;
        float wall = 0.22;
        if (tt == tz) wall = 0.55 * (0.55 + 0.45 * h.y);
        else if (tt == tx) wall = 0.4 * (0.6 + 0.4 * h.y);
        else if (d.y > 0.0) wall = 0.7 + 0.6 * max(1.0 - ((h.x - 0.5) * (h.x - 0.5) + (h.z - 0.5) * (h.z - 0.5)) * 4.0, 0.0);
        float room = ff_cell_hash(int(floor(u)), int(floor(v)), 7);
        vec3 ev = vec3(min(h.x, 1.0 - h.x), min(h.y, 1.0 - h.y), 1.0 - h.z);
        float occ_e = ev.x + ev.y + ev.z - min(min(ev.x, ev.y), ev.z) - max(max(ev.x, ev.y), ev.z);
        float lit = wall * (0.55 + 0.45 * smoothstep(0.0, 0.35, occ_e)) * (1.0 - 0.45 * h.z) * (0.7 + 0.5 * room);
        float tp = 0.45 / d.z;
        if (tp < tt) {{
            vec2 pp = f + d.xy * tp;
            float m = (1.0 - smoothstep(0.30, 0.32, pp.y)) * (1.0 - smoothstep(0.18, 0.20, abs(pp.x - 0.2 - 0.6 * room)));
            lit = mix(lit, 0.06 + 0.3 * pp.y, m);
        }}
        float cx = clamp(f.x + d.x * (0.08 / d.z), 0.0, 1.0);
        float half_c = 0.54 * clamp(wear, 0.0, 1.0);
        float mask = max(1.0 - smoothstep(half_c - 0.04, half_c, cx), smoothstep(1.0 - half_c, 1.0 - half_c + 0.04, cx));
        float fold = 0.8 + 0.2 * sin(cx * 31.0 + 2.0 * sin(cx * 7.0));
        lit = lit * (1.0 - 0.55 * mask) + 0.22 * fold * mask;
        vec2 rv = f + d.xy * (0.06 / d.z);
        float inset = min(min(min(f.x, 1.0 - f.x), min(f.y, 1.0 - f.y)), min(min(rv.x, 1.0 - rv.x), min(rv.y, 1.0 - rv.y)));
        out_emit = sec_color * lit * (1.0 - 0.9 * (1.0 - smoothstep(0.02, 0.04, inset)));
        has_new_emit = 1;
        rgb = base_color * 0.08;
        out_metal = 0.0;
        has_new_metal = 1;
    }}

    if (need_bump) {{
        float dt = clamp(dot(dh_dq, t_ax) * strength, -0.85, 0.85);
        float db = clamp(dot(dh_dq, b_ax) * strength, -0.85, 0.85);
        out_wn = normalize(wn - (t_ax * dt + b_ax * db));
    }}
    return vec4(rgb, 1.0);
}}

// F2 - F1 over jittered cells: zero on the cell borders, which join in three-way forks like minor leaf veins.
float ff_leaf_net(vec2 p) {{
    vec2 cell = floor(p);
    vec2 f = p - cell;
    vec2 near = vec2(8.0);
    for (int y = -1; y <= 1; y++) {{
        for (int x = -1; x <= 1; x++) {{
            float h = ff_hash_u(uint(int(cell.x) + x), uint(int(cell.y) + y), 71u);
            vec2 r = vec2(float(x), float(y)) + 0.15 + 0.7 * vec2(h, fract(h * 4096.0)) - f;
            float d2 = dot(r, r);
            near = d2 < near.x ? vec2(d2, near.x) : vec2(near.x, min(near.y, d2));
        }}
    }}
    return sqrt(near.y) - sqrt(near.x);
}}

void main() {{
    // Screen-space variance of the interpolated normal for specular antialiasing.
    // Taken before any discard or branch so the derivatives stay defined.
    vec3 aa_n = v_world_norm * inversesqrt(max(dot(v_world_norm, v_world_norm), 1e-12));
    vec3 aa_dx = dFdx(aa_n);
    vec3 aa_dy = dFdy(aa_n);
    float aa_nvar = dot(aa_dx, aa_dx) + dot(aa_dy, aa_dy);
    if (u_planar_pass == 1 && v_world_pos.y <= u_planar.x + u_planar.w) discard;
    vec3 wn = v_world_norm;
    if (u_flat_shading != 0) {{
        wn = normalize(cross(dFdx(v_world_pos), dFdy(v_world_pos)));
    }} else {{
        wn = normalize(wn);
    }}
    vec3 vn = vec3(dot(wn, u_view_right), dot(wn, u_view_up), dot(wn, u_view_back));
    if (vn.z < 0.0) vn = -vn;
    wn = u_view_right * vn.x + u_view_up * vn.y + u_view_back * vn.z;
    vec3 eye = u_view_ortho != 0 ? u_view_back : normalize(u_view_eye - v_world_pos);
    if (dot(wn, eye) < 0.0) wn = -wn;
    vec3 geometric = wn;
    bool ff_planar_surface = u_planar_pass == 2 && u_is_blend == 0 && geometric.y > 0.98
        && abs(v_world_pos.y - u_planar.x) <= u_planar.w;
    // A procedural finish can change roughness after texture sampling.
    // Keep its native texture footprint and filter the reflection using final roughness.
    bool filter_spec = ff_planar_surface && u_proc_shader <= 0 && u_planar_aa > 0 && u_planar.y > 0.0 && u_pbr != 0 && u_unlit == 0;
    // Expand texture derivatives to one output pixel before nonlinear shading.
    // Specular maps get a wider footprint near grazing angles.
    float footprint = float(max(u_planar_aa, 1));
    float spec_scale = footprint * mix(1.25, 2.25, 1.0 - abs(eye.y));
    // Derivatives are taken here, before the alpha discards and per-pixel branches below.
    vec2 buv = sel_uv(u_tex_uv[0]);
    vec2 buv_dx = dFdx(buv);
    vec2 buv_dy = dFdy(buv);
    vec2 ruv = sel_uv(u_tex_uv[2]);
    vec2 ruv_dx = dFdx(ruv);
    vec2 ruv_dy = dFdy(ruv);
    vec2 nuv = sel_uv(u_tex_uv[1]);
    vec2 duv1 = dFdx(nuv);
    vec2 duv2 = dFdy(nuv);
    vec2 leaf_fw = fwidth(v_uv0);
    vec2 leaf_uv_dx = dFdx(v_uv0);
    vec2 leaf_uv_dy = dFdy(v_uv0);
    vec3 leaf_p_dx = dFdx(v_world_pos);
    vec3 leaf_p_dy = dFdy(v_world_pos);

    // Timber close-up: sparse knots that bend the photo grain around them, and pores along U.
    // Sizes are fractions of the photo tile; each feature fades out before it drops under ~2 pixels.
    vec2 wood_off = vec2(0.0);
    vec3 wood_tint = vec3(1.0);
    float wood_rough = 0.0;
    float wood_core = 0.0;
    if (u_has_tex[0] != 0 && u_is_timber) {{
        vec2 wood_fw = abs(duv1) + abs(duv2);
        float knot_fade = 1.0 - smoothstep(0.0015, 0.004, max(wood_fw.x, wood_fw.y));
        float pore_fade = 1.0 - smoothstep(0.25, 0.6, max(wood_fw.x * 90.0, wood_fw.y * 1200.0));
        float end_fade = 1.0 - smoothstep(0.25, 0.6, max(wood_fw.x, wood_fw.y) * 1200.0);
        if (knot_fade > 0.0) {{
            vec2 cells = vec2(4.0, 6.0);
            vec2 cell = floor(nuv * cells);
            uint cx = uint(int(cell.x)), cy = uint(int(cell.y));
            if (ff_hash_u(cx, cy, 41u) < 0.4) {{
                // Centre jitter plus the 4-radius reach stays inside the cell, so no neighbour search.
                vec2 jitter = vec2(ff_hash_u(cx, cy, 43u), ff_hash_u(cx, cy, 47u));
                float id = ff_hash_u(cx, cy, 53u);
                vec2 d = nuv - (cell + 0.25 + 0.5 * jitter) / cells;
                vec2 q = d * vec2(0.7, 1.0) / mix(0.004, 0.009, id);
                float rad = max(length(q) + 0.35 * (ff_noise(vec3(q * 1.7, id * 64.0)) - 0.5), 0.05);
                wood_core = knot_fade * (1.0 - smoothstep(0.75, 1.0, rad));
                float rim = knot_fade * smoothstep(0.7, 1.0, rad) * (1.0 - smoothstep(1.0, 1.35, rad));
                // Grain lines part around the knot like flow around a cylinder.
                wood_off.y = -d.y * knot_fade * min(rad * rad, 1.0 / (rad * rad)) * (1.0 - smoothstep(2.0, 4.0, rad));
                // Growth bands come from noise over the warped radius, so their widths never repeat.
                float band = end_fade * (ff_noise(vec3(rad * 5.0, id * 97.0, 3.0)) - 0.5);
                wood_tint = mix(vec3(1.0), vec3(0.70, 0.62, 0.55) * (1.0 + 0.3 * band), wood_core)
                    * (1.0 - 0.35 * rim);
                wood_rough = 0.08 * rim - 0.05 * wood_core;
            }}
        }}
        if (pore_fade > 0.0) {{
            vec2 g = nuv + wood_off;
            float pore = pore_fade * (1.0 - wood_core) * smoothstep(0.60, 0.85, ff_noise(vec3(g.x * 90.0, g.y * 1200.0, 7.0)));
            // Cut across the fibers, the same vessels show as dots.
            if (wood_core * end_fade > 0.0)
                pore += end_fade * wood_core * smoothstep(0.60, 0.85, ff_noise(vec3(g * 1200.0, 19.0)));
            wood_tint *= 1.0 - 0.25 * pore;
            wood_rough += 0.12 * pore;
        }}
        buv += wood_off;
        ruv += wood_off;
        nuv += wood_off;
    }}

    // Roughness comes first: it decides how far the wide footprint applies.
    vec4 mr = vec4(1.0);
    vec4 mr_wide = vec4(1.0);
    if (u_has_tex[2] != 0) {{
        mr = texture(u_tex[2], ruv);
        mr_wide = filter_spec ? textureGrad(u_tex[2], ruv, ruv_dx * spec_scale, ruv_dy * spec_scale) : mr;
    }}
    float film_rough = 1.0;
    float spec_filter = 0.0; // 0 = native footprint, 1 = full wide footprint
    if (filter_spec) {{
        bool rough_override = u_proc_shader >= 0 && u_proc_params0.x >= 0.0;
        film_rough = rough_override ? u_proc_params0.x : u_rough * mr.g;
        // A wet neighbour in the wider footprint must not turn a dry texel into a receiver.
        spec_filter = 1.0 - smoothstep(0.35 * u_planar.z, u_planar.z, film_rough);
    }}
    mr = mix(mr, mr_wide, spec_filter);

    vec4 base = u_base_factor;
    if (!gl_FrontFacing && u_has_back_tex != 0) {{
        vec4 s = texture(u_back_tex, sel_uv(0));
        base *= vec4(srgb_dec(s.rgb), s.a);
    }} else if (u_has_tex[0] != 0) {{
        vec4 s = texture(u_tex[0], buv);
        if (spec_filter > 0.0) {{
            float k = mix(1.0, footprint * 1.25, spec_filter);
            s = textureGrad(u_tex[0], buv, buv_dx * k, buv_dy * k);
        }}
        base *= vec4(srgb_dec(s.rgb), s.a);
    }}
    float alpha = base.a * v_color.a * u_mat_opacity;
    float eb = 0.0;
    if (u_has_erosion != 0) {{
        float h = texture(u_erosion_tex, sel_uv(0)).r;
        float eff_er = u_erosion_params.x;
        float soft = max(u_erosion_params.y, 1e-4);
        float th = eff_er * (1.0 + 2.0 * soft) - soft;
        float cut = smoothstep(th - soft, th + soft, h);
        if (cut < 0.004) discard;
        alpha *= cut;
        if (u_erosion_params.w > 0.5 && u_erosion_params.z > 0.0) {{
            float t = clamp((h - th) / u_erosion_params.z, 0.0, 1.0);
            eb = 1.0 - t * t * (3.0 - 2.0 * t);
        }}
    }}
    if (u_alpha_bands.w > 0.5) {{
        float a_in = clamp(alpha, 0.0, 1.0);
        float s0 = smoothstep(0.01, 0.11, a_in);
        float s1 = smoothstep(0.31, 0.41, a_in);
        float s2 = smoothstep(0.63, 0.73, a_in);
        alpha = clamp(u_alpha_bands.x * s0 + (u_alpha_bands.y - u_alpha_bands.x) * s1 + (u_alpha_bands.z - u_alpha_bands.y) * s2, 0.0, 1.0);
    }}
    if (u_alpha_cut > 0.0) {{
        float test_a = alpha;
        if (u_proc_shader == 14 && u_has_tex[0] != 0) {{
            vec2 duv = fwidth(sel_uv(u_tex_uv[0])) * 256.0;
            float mip = max(0.0, log2(max(length(duv), 1.0)));
            test_a *= 1.0 + mip * 0.28;
        }}
        if (test_a < u_alpha_cut) discard;
    }}
    float blend_a = clamp(alpha, 0.0, 1.0);
    if (u_is_blend != 0 && blend_a <= 0.0) discard;

    float rough = u_rough * mr.g;
    if (u_is_timber) rough = clamp(rough + wood_rough, 0.0, 1.0);
    float metal = u_metallic * mr.b;
    float ao = 1.0;
    if (u_has_tex[3] != 0) {{
        ao = 1.0 + u_ao_tex_strength * (texture(u_tex[3], sel_uv(u_tex_uv[3]) + wood_off).r - 1.0);
    }}
    vec3 emit = u_emission;
    if (u_has_tex[4] != 0) {{
        vec3 es = srgb_dec(texture(u_tex[4], sel_uv(u_tex_uv[4])).rgb);
        emit *= es;
    }}
    vec3 fiber_t = vec3(0.0);
    if (u_has_tex[1] != 0) {{
        vec3 mapn = texture(u_tex[1], nuv).xyz;
        if (spec_filter > 0.0) {{
            float k = mix(1.0, spec_scale, spec_filter);
            mapn = textureGrad(u_tex[1], nuv, duv1 * k, duv2 * k).xyz;
        }}
        mapn = mapn * 2.0 - 1.0;
        mapn.xy *= u_norm_scale;
        // A thin pool hides the aggregate below it; retain relief on dry patches.
        mapn.xy *= mix(1.0, smoothstep(0.045, 0.32, film_rough), spec_filter);
        vec3 dp1 = dFdx(v_world_pos);
        vec3 dp2 = dFdy(v_world_pos);
        vec3 dp2p = cross(dp2, wn);
        vec3 dp1p = cross(wn, dp1);
        vec3 T = dp2p * duv1.x + dp1p * duv2.x;
        vec3 B = dp2p * duv1.y + dp1p * duv2.y;
        if (dot(T, T) + dot(B, B) > 1e-12) {{
            float invm = inversesqrt(max(dot(T, T), dot(B, B)));
            fiber_t = T * invm;
            vec3 mapped = T * (invm * mapn.x) + B * (invm * mapn.y) + wn * mapn.z;
            float mapped_len2 = dot(mapped, mapped);
            if (mapped_len2 > 1e-12) wn = mapped * inversesqrt(mapped_len2);
        }}
    }}

    vec3 surf_base = base.rgb * wood_tint;
    float diel = 0.04;
    float sheen = 0.0;
    if (u_proc_shader >= 0) {{
        if (u_proc_color.w > 0.5) surf_base = u_proc_color.rgb;
        if (u_proc_emit.w > 0.5) emit = u_proc_emit.rgb;
        if (u_proc_shader == 4) diel = 0.08;
        if (u_proc_params0.x >= 0.0) rough = u_proc_params0.x;
        if (u_proc_params0.y >= 0.0) metal = u_proc_params0.y;
        sheen = u_proc_params1.x;
        float strength = u_proc_params0.z;
        float scale = u_proc_params0.w;
        float wear = u_proc_params1.y;
        float wetness = u_proc_params1.z;
        float dado = u_proc_params1.w;
        float out_r, out_m; int hm, he; vec3 out_em, out_wn;
        vec3 proc_p = v_world_pos + u_render_origin;
        surf_base = eval_proc(
            u_proc_shader, proc_p, proc_p, wn, surf_base, rough, metal,
            strength, scale, wear, wetness, dado, u_proc_sec_color.w > 0.5, u_proc_sec_color.rgb, eye,
            out_r, out_m, hm, out_em, he, out_wn
        ).rgb;
        rough = out_r;
        if (hm != 0) metal = out_m;
        if (u_proc_emit.w < 0.5 && he != 0) emit = out_em;
        wn = out_wn;
    }}
    float nv = dot(wn, eye);
    if (nv < 0.0) {{
        vec3 corrected = wn + geometric * (-nv / max(dot(geometric, eye), 1e-6));
        float len2 = dot(corrected, corrected);
        wn = len2 > 1e-12 ? corrected * inversesqrt(len2) : geometric;
    }}
    // Normal maps and procedural bump vary faster than the interpolated normal.
    // shortcut: draws that can discard keep the interpolated variance, because derivatives
    // are undefined after a discard; sample the normal map before the discards to lift this.
    if (u_cine_specular != 0 && u_flat_shading == 0 && (u_has_tex[1] != 0 || u_proc_shader >= 0)
        && u_planar_pass != 1 && u_is_blend == 0 && u_has_erosion == 0 && u_alpha_cut <= 0.0) {{
        // Undo the per-pixel flip toward the eye so silhouettes do not read as variance.
        vec3 aa_wn = dot(geometric, v_world_norm) < 0.0 ? -wn : wn;
        vec3 aa_wx = dFdx(aa_wn);
        vec3 aa_wy = dFdy(aa_wn);
        aa_nvar = max(aa_nvar, dot(aa_wx, aa_wx) + dot(aa_wy, aa_wy));
    }}
    if (u_mat_color.w > 0.5) surf_base = u_mat_color.rgb;
    if (u_mat_emit.w > 0.5) emit = u_mat_emit.rgb;
    surf_base *= v_color.rgb;
    if (u_erosion_params.w > 0.5 && eb > 0.0) surf_base = mix(surf_base, u_edge_color, eb);
    bool foliage = u_crown_leaf != 0 || u_proc_shader == 14;
    if (u_crown_leaf != 0 && u_proc_shader != 14) {{
        // Leaf clumps inside one crown: yellow-green to blue-green and +-10% value, scale-free (crown space).
        vec3 phase = vec3(37.0, 17.0, 29.0) * (v_crown_info.w - 1.0);
        float clump = ff_noise(v_crown_info.xyz * 2.6 + phase + vec3(3.1, -1.7, 5.3));
        float hue = clump - 0.5;
        surf_base *= vec3(1.0 + 0.24 * hue, 1.0 + 0.04 * hue, 1.0 - 0.30 * hue) * (0.9 + 0.2 * ff_noise(v_crown_info.xyz * 5.3 + phase - 2.9));
    }}
    // Leaf veins from the blade UV (u across, midrib at 0.5; v base to tip). Untextured foliage only;
    // meshes without UV read (0,0) and keep leaf_s = 0.5, which leaves transmission unchanged.
    float leaf_vein = 0.0;
    float leaf_net = 0.0; // minor veins, close range only
    float leaf_s = 0.5;
    float leaf_mottle = 0.0; // -1 dense chlorophyll .. 1 thin, pale lamina
    if (foliage && u_has_tex[0] == 0
        && v_uv0 == clamp(v_uv0, 0.0, 1.0) && v_uv0 != vec2(0.0)) {{
        leaf_s = abs(v_uv0.x - 0.5) * 2.0;
        float ds = 2.0 * leaf_fw.x;
        // Midrib tapers toward the tip; the smoothstep width is the pixel footprint, so it blurs out with distance.
        float mid_w = mix(0.034, 0.006, v_uv0.y);
        float mid = 1.0 - smoothstep(mid_w - ds, mid_w + ds, leaf_s);
        // Pinnate secondaries sweep tipward away from the midrib, thin toward the margin,
        // and fade out before their spacing drops under ~3 pixels.
        // Curved secondary veins fan toward the tip. Break the evenly spaced chevron pattern.
        float arc = leaf_s * (0.14 + 0.09 * leaf_s) * (1.0 - 0.52 * v_uv0.y);
        float sp = (v_uv0.y - arc) * 7.0;
        if (leaf_fw.y + ds < 0.06) {{
            sp += 0.48 * (ff_noise(vec3(leaf_s * 2.0, sp, v_uv0.x < 0.5 ? 5.0 : 13.0)) - 0.5);
        }}
        float sfp = 8.0 * (leaf_fw.y + 0.55 * ds);
        float shw = 0.035 * (1.0 - 0.6 * leaf_s);
        float sec = (1.0 - smoothstep(shw - sfp, shw + sfp, abs(fract(sp + 0.5) - 0.5)))
            * (1.0 - smoothstep(0.15, 0.35, sfp))
            * smoothstep(mid_w, 2.0 * mid_w, leaf_s) * (1.0 - smoothstep(0.75, 1.0, leaf_s));
        leaf_vein = max(mid, 0.55 * sec);
        // Minor veins: a net hung between the secondaries, then areoles 3x finer.
        // Each level fades out before its cells drop under ~2.5 pixels, so distant leaves never run it.
        float net_fp = max(14.0 * leaf_fw.x, 21.0 * (leaf_fw.y + 0.32 * ds));
        for (float k = 1.0; k < 4.0 && k * net_fp < 0.4; k *= 3.0) {{
            float net_aa = 1.5 * k * net_fp + 0.02;
            float net = 1.0 - smoothstep(0.08 - net_aa, 0.08 + net_aa, ff_leaf_net(k * vec2(14.0 * v_uv0.x, 3.0 * sp)));
            leaf_net = max(leaf_net, net * (1.25 - 0.25 * k) * (1.0 - smoothstep(0.15, 0.4, k * net_fp)));
        }}
        leaf_net *= 1.0 - leaf_vein;
        // Chlorophyll mottling in blade space. The normal decorrelates leaves that share UVs and, unlike
        // position, does not move with wind. Skipped once its cells shrink under ~1.3 pixels.
        const vec3 seed_k = vec3(3.1, 4.3, 2.7);
        float mot_fp = max(max(26.0 * leaf_fw.x, 52.0 * leaf_fw.y), abs(dot(aa_dx, seed_k)) + abs(dot(aa_dy, seed_k)));
        if (mot_fp < 0.75) {{
            float seed = dot(aa_n, seed_k) + 17.0 * v_crown_info.w;
            leaf_mottle = (2.0 * ff_noise(vec3(v_uv0 * vec2(26.0, 52.0), seed)) - 1.0)
                * (1.0 - smoothstep(0.3, 0.75, mot_fp));
        }}
        // Less chlorophyll mostly raises red, then green. Zero mean, so the crown keeps its brightness.
        surf_base *= 1.0 + leaf_mottle * vec3(0.16, 0.10, 0.05);
        // Thin margin yellows unevenly, so it does not read as a drawn outline.
        float margin = smoothstep(0.80 - ds, 1.0 + ds, leaf_s) * (0.5 + 0.5 * leaf_mottle);
        surf_base *= mix(vec3(1.0), vec3(1.12, 1.02, 0.90), margin);
        // The underside has no waxy palisade layer: paler, greyer and more matte.
        float under = 1.0 - smoothstep(-0.15, 0.15, dot(aa_n, eye));
        surf_base = mix(surf_base, vec3(1.1 * dot(surf_base, vec3(0.2126, 0.7152, 0.0722))), 0.3 * under);
        // Veins break the smooth cuticle, so the gloss sits on the lamina between them.
        rough = min(rough * (1.0 + 0.25 * under - 0.08 * leaf_mottle + 0.20 * leaf_vein + 0.15 * leaf_net), 1.0);
        // Veins carry less chlorophyll: paler than the lamina, not more saturated.
        surf_base *= 1.0 + vec3(0.16, 0.12, 0.14) * (leaf_vein + 0.5 * leaf_net);
        // The lamina puckers down into each secondary: tilt the normal along the world gradient of sp.
        // Scaling by N.V keeps it facing the eye; the fade matches the veins so it cannot shimmer.
        vec2 sp_uv = vec2((v_uv0.x < 0.5 ? 2.0 : -2.0) * (0.14 + 0.18 * leaf_s) * (1.0 - 0.52 * v_uv0.y), 1.0);
        vec3 sp_g = cross(leaf_p_dy, geometric) * dot(leaf_uv_dx, sp_uv)
            + cross(geometric, leaf_p_dx) * dot(leaf_uv_dy, sp_uv);
        sp_g *= sign(dot(leaf_p_dx, cross(leaf_p_dy, geometric)));
        float sp_g2 = dot(sp_g, sp_g);
        if (sp_g2 > 1e-20) {{
            // Confined to the vein's flanks; a full-period wave shades the blade in even stripes.
            float flank = (fract(sp + 0.5) - 0.5) / 0.12;
            float tilt = 0.10 * flank * exp(-flank * flank) * (1.0 - smoothstep(0.08, 0.24, sfp))
                * (1.0 - smoothstep(0.75, 1.0, leaf_s))
                * max(dot(wn, eye), 0.0) * (dot(geometric, v_world_norm) < 0.0 ? -1.0 : 1.0);
            wn = normalize(wn - sp_g * (inversesqrt(sp_g2) * tilt));
        }}
        // Blades crowd together at the petiole, so their bases see less sky than their tips.
        ao *= mix(0.7, 1.0, smoothstep(0.0, 0.5, v_uv0.y));
    }}
    vec3 final_vn = vec3(dot(wn, u_view_right), dot(wn, u_view_up), dot(wn, u_view_back));
    if (u_pbr == 0 && final_vn.z < 0.0) final_vn = -final_vn;

    float vis = dir_shadow_vis(v_world_pos, wn);
    if (v_crown_info.w > 0.5) {{
        vec3 sd_c = normalize(u_lights_dir[0]);
        vec3 p_c = v_crown_info.xyz;
        float b_c = dot(p_c, sd_c);
        float c_c = dot(p_c, p_c) - 1.0;
        float tl = max(0.0, -b_c + sqrt(max(b_c * b_c - c_c, 0.0)));
        float crown_vis = mix(0.24, 1.0, exp(-2.0 * tl));
        vis *= crown_vis;
        ao *= mix(0.62, 1.0, crown_vis);
    }}
    vec3 rgb = vec3(0.0);
    float spec_rough = rough;
    if (u_pbr != 0) {{
        if (u_unlit != 0) {{
            rgb = surf_base + emit;
        }} else {{
            if (ff_planar_surface && rough < u_planar.z) {{
                ff_planar_weight = min(u_planar.y, 1.0)
                    * (1.0 - smoothstep((u_wet_film != 0 ? 0.1125 : 0.35) * u_planar.z, u_planar.z, rough));
            }}
            // Flat facets have no normal variance; the planar mirror lobe keeps
            // the authored roughness so wet reflections stay sharp.
            if (u_cine_specular != 0 && u_flat_shading == 0 && ff_planar_weight <= 0.0) {{
                // Fade in past the mirror cutoff so wet and dry patches meet without a seam.
                if (ff_planar_surface) aa_nvar *= smoothstep(u_planar.z, u_planar.z + 0.15, rough);
                // Tokuyoshi-Kaplanyan kernel: alpha^2 += min(2 * 0.25 * |dN|^2, 0.18), alpha = rough^2.
                float a = rough * rough;
                spec_rough = sqrt(sqrt(clamp(a * a + min(0.5 * aa_nvar, 0.18), 0.0, 1.0)));
            }}
            // sss_wrap alone would move leaves to the stylized branch, whose terminator glow ignores
            // shadows. Cinematic leaves stay PBR and spend the wrap on the transmission below.
            bool leaf_pbr = foliage && u_cine_specular != 0 && u_shading_toon == 0
                && u_npr_ramp == 0 && u_npr_rim.x <= 0.0;
            // Double-sided blades seen edge-on: lift N.V to >= ~0.29 so Schlick, the split-sum env
            // term and sheen cannot flash white at grazing. Thin leaves have no real grazing horizon.
            vec3 shade_n = foliage ? normalize(wn + eye * max(0.3 - dot(wn, eye), 0.0)) : wn;
            rgb = shade_surface(
                v_world_pos, shade_n, eye, surf_base, spec_rough, metal, ao, emit, diel, sheen,
                u_npr_ramp, u_npr_bands, u_npr_param1, u_npr_tint,
                u_npr_rim.x, u_npr_rim.y, u_npr_rim_col, u_npr_rim.z,
                leaf_pbr ? 0.0 : u_npr_sss_wrap, u_npr_sss_col, vis, u_glint_cap
            );
            // Timber: swap the isotropic key lobe for an equal-energy GGX lobe stretched across the grain.
            fiber_t -= wn * dot(wn, fiber_t);
            float fib_nl = dot(wn, u_lights_dir[0]);
            if (u_is_timber && fib_nl > 0.0 && vis > 0.0 && dot(fiber_t, fiber_t) > 1e-6 && u_shading_toon == 0
                && u_npr_ramp == 0 && u_npr_rim.x <= 0.0 && u_npr_sss_wrap <= 0.0) {{
                vec3 fib_t = normalize(fiber_t);
                vec3 fib_h = normalize(eye + u_lights_dir[0]);
                float fib_nv = clamp(dot(wn, eye), 0.001, 1.0);
                float fib_nh = max(dot(wn, fib_h), 0.0);
                float fib_a = max(spec_rough, 0.08);
                fib_a *= fib_a;
                // at * ab stays alpha^2, so the lobe keeps its energy; ab never exceeds 1.
                // A knot shows end grain, which has no fiber direction.
                float fib_s = max(mix(0.75, 1.0, wood_core), fib_a);
                float ht = dot(fib_h, fib_t) / (fib_a * fib_s);
                float hb = dot(fib_h, cross(wn, fib_t)) * fib_s / fib_a;
                float a2 = fib_a * fib_a;
                float den_fib = ht * ht + hb * hb + fib_nh * fib_nh;
                float den_iso = max(1.0 + fib_nh * fib_nh * (a2 - 1.0), 0.00001);
                // Same key, shadow, Fresnel, visibility and glint terms as shade_surface.
                vec3 fib_f0 = mix(vec3(diel), surf_base, metal);
                vec3 fib_k = (fib_f0 + (1.0 - fib_f0) * pow(1.0 - clamp(dot(eye,fib_h),0.0,1.0), 5.0)) * u_lights_color[0]
                    * (vis * fib_nl * (u_lights_intensity[0] / 1.6) / (4.0 * max(fib_nv + fib_nl - fib_nv * fib_nl, 0.03)));
                vec3 spec_fib = fib_k / (a2 * den_fib * den_fib);
                vec3 spec_iso = fib_k * (a2 / (den_iso * den_iso));
                if (u_glint_cap > 0.0) {{
                    float nv_k = mix(0.30, 1.0, smoothstep(0.04, 0.30, fib_nv));
                    spec_fib *= nv_k / (1.0 + max(spec_fib.r, max(spec_fib.g, spec_fib.b)) / u_glint_cap);
                    spec_iso *= nv_k / (1.0 + max(spec_iso.r, max(spec_iso.g, spec_iso.b)) / u_glint_cap);
                }}
                // A water film over the board hides the fibers.
                rgb += (spec_fib - spec_iso) * (1.0 - ff_planar_weight);
            }}
            // Smooth near-vertical glass without an HDRI: swap the tinted studio env for its neutral
            // luminance so the reflected sky reads grey. The volumetric sky cache is not used: its
            // bake discards texels outside the camera frustum, so mirror directions would read stale data.
            // Without any env map shade_surface reflects nothing, so glass (any orientation, e.g. car
            // windscreens) reflects an ambient-scaled sky/ground gradient instead of reading flat black.
            if (u_cine_specular != 0 && u_proc_shader == 4 && (u_has_env == 0 || u_hdri_gain < 0.0)
                && ff_planar_weight <= 0.0 && u_npr_ramp == 0 && u_npr_rim.x <= 0.0 && u_npr_sss_wrap <= 0.0) {{
                float glass_w = (u_has_env == 0 ? 1.0 : 1.0 - smoothstep(0.25, 0.5, abs(wn.y)))
                    * (1.0 - smoothstep(0.15, 0.35, spec_rough)) * (1.0 - metal);
                if (glass_w > 0.0) {{
                    float g_nv = clamp(dot(wn, eye), 0.001, 1.0);
                    vec3 g_r = wn * (2.0 * g_nv) - eye;
                    float g1 = 1.0 - g_nv;
                    // Same Schlick term and glint damping shade_surface applied to its env sample.
                    float g_k = (diel + (1.0 - diel) * g1 * g1 * g1 * g1 * g1) * ao * glass_w
                        * (u_glint_cap > 0.0 ? mix(0.45, 1.0, smoothstep(0.04, 0.30, g_nv)) : 1.0);
                    if (u_has_env != 0) {{
                        vec3 g_env = ff_env(g_r, spec_rough);
                        rgb += (vec3(dot(g_env, vec3(0.2126, 0.7152, 0.0722))) - g_env) * g_k;
                    }} else {{
                        // Same ambient scale shade_surface uses; bright zenith, dim ground below the horizon.
                        vec3 g_amb = u_lights_ambient / max(u_pbr_ambient_base, 1e-5);
                        float g_up = smoothstep(-0.2, 0.35, g_r.y);
                        rgb += g_amb * (mix(0.25, 1.0, g_up) * (1.0 + 0.5 * g_r.y * g_up)) * g_k;
                    }}
                }}
            }}
            // Thin-leaf transmission: key light through the back face (wn faces the eye),
            // tinted deeper by chlorophyll and peaked forward. Foliage instances or proc foliage only.
            // The wrap starts it before the terminator, filling the dark trough between both lobes.
            float leaf_wrap = leaf_pbr ? u_npr_sss_wrap : 0.0;
            float leaf_back = (leaf_wrap - dot(wn, u_lights_dir[0])) / (1.0 + leaf_wrap);
            if (u_cine_specular != 0 && foliage && leaf_back > 0.0) {{
                float fwd = max(-dot(eye, u_lights_dir[0]), 0.0);
                float fwd2 = fwd * fwd;
                float pk = max(surf_base.r, max(surf_base.g, surf_base.b));
                // Half an extra pass through the pigment; squaring the albedo turned backlit blades neon.
                vec3 leaf_t = surf_base * sqrt(surf_base / max(pk, 1e-3));
                float sss_pk = max(u_npr_sss_col.r, max(u_npr_sss_col.g, u_npr_sss_col.b));
                leaf_t *= mix(vec3(1.0), u_npr_sss_col / max(sss_pk, 1e-3), leaf_wrap);
                // Lamina thins toward the margin; thick veins pass less light, pigment-free minor veins more.
                float sc = leaf_back * (0.45 + 0.55 * fwd2 * fwd2)
                    * (0.8 + 0.4 * leaf_s) * (1.0 - 0.35 * leaf_vein) * (1.0 + 0.12 * leaf_mottle + 0.15 * leaf_net);
                rgb += leaf_t * (0.45 * sc * vis * (1.0 - metal) * u_lights_intensity[0]) * u_lights_color[0];
            }}
        }}
    }} else {{
        vec3 irrad = u_lights_ambient;
        for (int i = 0; i < 3; i++) {{
            float nl = max(dot(wn, u_lights_dir[i]), 0.0);
            if (u_shading_toon != 0) nl = round(nl * 4.0) / 4.0;
            irrad += u_lights_color[i] * (u_lights_intensity[i] * nl * (i == 0 ? vis : 1.0));
        }}
        vec3 leg = u_legacy_factor.rgb;
        if (!gl_FrontFacing && u_has_back_tex != 0) leg *= texture(u_back_tex, sel_uv(0)).rgb;
        else if (u_has_tex[0] != 0) leg *= texture(u_tex[0], sel_uv(u_tex_uv[0])).rgb;
        // exact sRGB encode, as the CPU legacy path (material::encode)
        vec3 mc = max(u_mat_color.rgb, vec3(0.0));
        if (u_mat_color.w > 0.5) leg = mix(mc * 12.92, 1.055 * pow(mc, vec3(1.0 / 2.4)) - 0.055, step(vec3(0.0031308), mc));
        leg *= v_color.rgb;
        vec3 ec = max(u_edge_color, vec3(0.0));
        if (u_erosion_params.w > 0.5 && eb > 0.0) leg = mix(leg, mix(ec * 12.92, 1.055 * pow(ec, vec3(1.0 / 2.4)) - 0.055, step(vec3(0.0031308), ec)), eb);
        vec3 lit_rgb = (u_proc_shader >= 0)
            ? (u_unlit != 0 ? surf_base : surf_base * irrad * u_exposure) + emit
            : (u_unlit != 0 ? leg + emit : leg * irrad * u_exposure + emit);
        rgb = clamp(lit_rgb, 0.0, 1.0);
    }}

    if (u_is_blend != 0) {{
        out_rt0 = vec4(rgb, blend_a);
        return;
    }}

    float inv_z = 1.0 / max(v_cam_z, 0.001);
    float avg_b = (surf_base.r + surf_base.g + surf_base.b) / 3.0;
    float f0_avg = diel + (avg_b - diel) * metal;

    out_rt0 = vec4(rgb, 1.0);
    out_rt1 = vec4(final_vn, u_is_emitter != 0 ? -inv_z : inv_z);
    // SSR must trace the same lobe that was shaded.
    out_rt2 = vec4(clamp(spec_rough, 0.0, 1.0), clamp(f0_avg, 0.0, 1.0), u_hero_mask, ff_planar_weight);
    out_rt3 = vec4(clamp(surf_base, 0.0, 1.0), 0.0);
    out_rt4 = vec4(u_mask_rgb, u_mask_id);
    out_rt5 = vec4(u_is_emitter != 0 ? emit : vec3(0.0), 1.0);
}}
"#
    )
}

pub(crate) const GHOST_VS: &str = r#"#version 330 core
layout(location = 0) in vec3 a_pos;
layout(location = 1) in vec3 a_norm;

uniform vec3 u_view_eye;
uniform vec3 u_view_right;
uniform vec3 u_view_up;
uniform vec3 u_view_back;
uniform float u_view_focal;
uniform vec2 u_view_size;
uniform int u_view_ortho;

out vec3 v_view_norm;
out float v_cam_z;

void main() {
    v_view_norm = vec3(dot(a_norm, u_view_right), dot(a_norm, u_view_up), dot(a_norm, u_view_back));
    vec3 d = a_pos - u_view_eye;
    float cx = dot(d, u_view_right);
    float cy = dot(d, u_view_up);
    float cz = -dot(d, u_view_back);
    v_cam_z = cz;
    float w = u_view_ortho != 0 ? 1.0 : cz;
    gl_Position = vec4((cx * u_view_focal) / (u_view_size.x * 0.5), (cy * u_view_focal) / (u_view_size.y * 0.5), 0.0, w);
}
"#;

pub(crate) const GHOST_FS: &str = r#"#version 330 core
in vec3 v_view_norm;
in float v_cam_z;

layout(location = 0) out vec4 out_rt0;

uniform sampler2D u_scene_rt1;
uniform sampler2D u_scene_rt2;
uniform int u_cover_pass;
uniform vec3 u_tint;
uniform float u_alpha;
uniform float u_rim_boost;
uniform int u_add;

void main() {
    if (v_cam_z < 0.001) discard;
    float inv_z = 1.0 / v_cam_z;
    ivec2 px = ivec2(gl_FragCoord.xy);
    float scene_z = abs(texelFetch(u_scene_rt1, px, 0).w);
    if (inv_z <= scene_z) discard;
    float r_dot = 1.0 - clamp(abs(normalize(v_view_norm).z), 0.0, 1.0);
    float rim = r_dot * r_dot;
    float a = clamp(u_alpha * (0.65 + u_rim_boost * rim), 0.0, 1.0);
    if (u_cover_pass != 0) {
        out_rt0 = vec4(0.0, 0.0, 0.0, a * 0.35);
        return;
    }
    float keep = u_add != 0 ? 1.0 : (1.0 - a);
    out_rt0 = vec4(u_tint * a, 1.0 - keep);
}
"#;

/// Per-quad values come as per-vertex attributes (`overlay::VfxVertex`, one location per field) and
/// leave as `flat` varyings, so one draw carries many quads with the bits a uniform gave each.
pub(crate) const VFX_VS: &str = r#"#version 330 core
layout(location = 0) in vec3 a_pos;
layout(location = 1) in vec2 a_uv;
layout(location = 2) in uvec4 a_ints;
layout(location = 3) in vec4 a_shape;
layout(location = 4) in vec4 a_color0;
layout(location = 5) in vec4 a_color1;
layout(location = 6) in vec4 a_ramp;
layout(location = 7) in vec4 a_edge;
layout(location = 8) in vec4 a_fx;
layout(location = 9) in vec4 a_cell;
layout(location = 10) in vec4 a_cell_next;
layout(location = 11) in vec4 a_lit;
layout(location = 12) in vec4 a_axis_r;
layout(location = 13) in vec4 a_axis_u;
layout(location = 14) in vec4 a_emission;

uniform vec3 u_view_eye;
uniform vec3 u_view_right;
uniform vec3 u_view_up;
uniform vec3 u_view_back;
uniform float u_view_focal;
uniform vec2 u_view_size;
uniform int u_view_ortho;

out vec2 v_uv;
out float v_cam_z;
out vec3 v_world_pos;
flat out uvec4 v_ints;
flat out vec4 v_shape;
flat out vec4 v_color0;
flat out vec4 v_color1;
flat out vec4 v_ramp;
flat out vec4 v_edge;
flat out vec4 v_fx;
flat out vec4 v_cell;
flat out vec4 v_cell_next;
flat out vec4 v_lit;
flat out vec4 v_axis_r;
flat out vec4 v_axis_u;
flat out vec4 v_emission;

void main() {
    v_uv = a_uv;
    v_world_pos = a_pos;
    v_ints = a_ints;
    v_shape = a_shape;
    v_color0 = a_color0;
    v_color1 = a_color1;
    v_ramp = a_ramp;
    v_edge = a_edge;
    v_fx = a_fx;
    v_cell = a_cell;
    v_cell_next = a_cell_next;
    v_lit = a_lit;
    v_axis_r = a_axis_r;
    v_axis_u = a_axis_u;
    v_emission = a_emission;
    vec3 d = a_pos - u_view_eye;
    float cx = dot(d, u_view_right);
    float cy = dot(d, u_view_up);
    float cz = -dot(d, u_view_back);
    v_cam_z = cz;
    float w = u_view_ortho != 0 ? 1.0 : cz;
    gl_Position = vec4((cx * u_view_focal) / (u_view_size.x * 0.5), (cy * u_view_focal) / (u_view_size.y * 0.5), 0.0, w);
}
"#;

/// The VFX fragment program a frame draws with.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum VfxProgram {
    /// Today's pixel functions: the program of every frame whose quads use none of `Full`'s.
    Base,
    /// `Base` plus lit sprites, cracks, flipbook, tail fade, beam core and scroll, emission and
    /// premul blending (`VFX_FULL_FNS`); compiled the first time a frame has such a quad.
    Full,
}

/// `#ifdef VFX_FULL` parts of `vfx_fs`: the per-pixel functions of `crate::vfx_physics`, line by line.
const VFX_FULL_FNS: &str = r#"
#define VFX_FULL
#define VFX_LIT 1u
#define VFX_CRACKS 2u
#define VFX_CELL 4u
#define VFX_PREMUL 8u

in vec3 v_world_pos;
flat in vec4 v_fx;
flat in vec4 v_cell;
flat in vec4 v_cell_next;
flat in vec4 v_lit;
flat in vec4 v_axis_r;
flat in vec4 v_axis_u;
flat in vec4 v_emission;

// flipbook_cell: cells c and c + 1 share the size v_cell.zw; uv in image coords (v = 0 top)
vec4 vfx_tex(vec2 uv) {
    if ((v_ints.w & VFX_CELL) == 0u) return texture(u_tex, uv);
    vec4 c0 = texture(u_tex, v_cell.xy + uv * v_cell.zw);
    vec4 c1 = texture(u_tex, v_cell_next.xy + uv * v_cell.zw);
    return mix(c0, c1, v_cell_next.z);
}

// cracks_coverage at sprite coords: (coverage, d / w); v_cell_next.w = decal radius / cell_m
vec2 vfx_cracks(float x, float y) {
    float rho = length(vec2(x, y));
    if (rho >= 1.0) return vec2(0.0, 1.0);
    float k = v_cell_next.w * pow(max(rho, 1e-6), 1.0 / (1.0 + 2.0 * v_emission.w) - 1.0);
    vec2 f = ff_cellular(u_seed, vec2(x * k, y * k), 1.0);
    float d = f.y - f.x;
    float w = v_axis_u.w * pow(1.0 - rho, 0.7) + 0.004;
    float crater = 0.8 * (1.0 - smoothstep(0.1, 0.25, rho));
    return vec2(max(1.0 - smoothstep(0.5 * w, w, d), crater), clamp(d / w, 0.0, 1.0));
}

// the height the lit bump differentiates: the profile's own fbm (cracks: -coverage)
float vfx_bump(float x, float y) {
    if ((v_ints.w & VFX_CRACKS) != 0u) return -vfx_cracks(x, y).x;
    float seed = float(u_seed % 65521u) + (u_kind == 4 ? 0.71 : 0.37);
    if (u_kind == 3) return ff_fbm(vec3(x * 2.4 + u_age * 0.45, y * 2.4, seed));
    if (u_kind == 4) {
        return 0.65 * ff_fbm(vec3(x * 3.1, y * 3.1 + u_age * 0.35, seed))
            + 0.35 * ff_fbm(vec3(x * 7.5 + 1.3, y * 7.5, seed + 11.0));
    }
    return ff_fbm(vec3((x + 1.0) * 3.5, (y + 1.0) * 3.5, seed));
}

// lit_normal_ts in (right, up, toward camera); v_lit = (wrap, curvature, bump, scatter)
vec3 vfx_lit_normal(float x, float y) {
    vec3 n = normalize(vec3(v_lit.y * x, v_lit.y * y, sqrt(max(1.0 - x * x - y * y, 0.0)) + 1e-3));
    if (v_lit.z == 0.0) return n;
    float gx = (vfx_bump(x + 0.05, y) - vfx_bump(x - 0.05, y)) / 0.1;
    float gy = (vfx_bump(x, y + 0.05) - vfx_bump(x, y - 0.05)) / 0.1;
    return normalize(vec3(n.x - v_lit.z * gx, n.y - v_lit.z * gy, n.z));
}

// E + S: ambient, wrap_lambert key/fill/rim (key shadowed) and local lights, hg4pi key scatter
vec3 vfx_light(vec3 p, vec3 n) {
    float wrap = v_lit.x;
    float key_vis = dir_shadow_vis(p, n);
    vec3 e = u_lights_ambient;
    for (int i = 0; i < 3; i++) {
        float w = max((dot(n, u_lights_dir[i]) + wrap) / (1.0 + wrap), 0.0);
        e += u_lights_color[i] * (u_lights_intensity[i] * w * (i == 0 ? key_vis : 1.0));
    }
    for (int li = 0; li < u_num_local; li++) {
        float lint = u_ll_color_int[li].w;
        if (lint == 0.0) continue;
        vec3 lp = u_ll_pos_range[li].xyz;
        float llen = u_ll_axis_len[li].w;
        if (llen > 0.0) {
            vec3 ab = u_ll_axis_len[li].xyz * llen;
            vec3 la = lp - 0.5 * ab;
            lp = la + ab * clamp(dot(p - la, ab) / max(dot(ab, ab), 1e-8), 0.0, 1.0);
        }
        vec3 delta = lp - p;
        float d2 = dot(delta, delta);
        float t = d2 / (u_ll_pos_range[li].w * u_ll_pos_range[li].w);
        if (t >= 1.0 || d2 < 1e-16) continue;
        vec3 l = delta / sqrt(d2);
        float att = (1.0 - t * t) * (1.0 - t * t) / max(d2, 1e-4);
        float outer_c = u_ll_shadow_outer[li].x;
        if (outer_c > -1.5) {
            float cs = dot(u_ll_dir_inner[li].xyz, -l);
            if (cs < outer_c) continue;
            float inner_c = u_ll_dir_inner[li].w;
            if (cs < inner_c) {
                float s = (cs - outer_c) / max(inner_c - outer_c, 1e-6);
                att *= s * s * (3.0 - 2.0 * s);
            }
        }
        float w = max((dot(n, l) + wrap) / (1.0 + wrap), 0.0);
        if (w > 0.0) e += u_ll_color_int[li].xyz * (lint * att * w) * local_shadow_vis(li, p, n);
    }
    vec3 to_eye = u_view_ortho != 0 ? u_view_back : normalize(u_view_eye - p);
    float g = v_axis_r.w;
    float hg = (1.0 - g * g) / pow(1.0 + g * g - 2.0 * g * dot(-u_lights_dir[0], to_eye), 1.5);
    return e + u_lights_color[0] * (v_lit.w * u_lights_intensity[0] * key_vis * hg);
}
"#;

pub(crate) fn vfx_fs(program: VfxProgram) -> String {
    let (libs, fns) = match program {
        VfxProgram::Base => (String::new(), "#define vfx_tex(uv) texture(u_tex, uv)\n"),
        VfxProgram::Full => (
            format!("{GLSL_LIGHTING}\n{}", crate::noise::GLSL),
            VFX_FULL_FNS,
        ),
    };
    format!(
        r#"#version 330 core
in vec2 v_uv;
in float v_cam_z;
flat in uvec4 v_ints;
flat in vec4 v_shape;
flat in vec4 v_color0;
flat in vec4 v_color1;
flat in vec4 v_ramp;
flat in vec4 v_edge;

layout(location = 0) out vec4 out_rt0;

{GLSL_COMMON_NOISE}
{libs}
uniform sampler2D u_scene_rt1;
uniform sampler2D u_scene_rt2;
uniform int u_cover_pass;
uniform int u_has_tex;
uniform sampler2D u_tex;

// per-quad values under the names they had as uniforms; kind 0=Ribbon,1=Ring,2=Disc,3=Smoke,4=InkPuff,5=Streak,6=Beam,7=Decal
#define u_kind int(v_ints.x)
#define u_add int(v_ints.y)
#define u_seed v_ints.z
#define u_streak_r v_shape.x
#define u_erosion v_shape.y
#define u_ink_edge v_shape.z
#define u_noise v_shape.w
#define u_color0 v_color0.rgb
#define u_age v_color0.w
#define u_color1 v_color1.rgb
#define u_soft_depth v_color1.w
#define u_alpha v_ramp.xy
#define u_longitudinal v_ramp.zw
#define u_edge_color v_edge
{fns}
void main() {{
    if (v_cam_z < 0.001) discard;
    float iz = 1.0 / v_cam_z;
    ivec2 px = ivec2(gl_FragCoord.xy);
    float opaque = abs(texelFetch(u_scene_rt1, px, 0).w);
    if (iz < opaque || (abs(iz - opaque) < 1e-6 && u_kind != 7)) discard;

    float local_u = v_uv.x;
    float v = v_uv.y;
    float opacity = mix(u_alpha.x, u_alpha.y, local_u);
#ifdef VFX_FULL
    opacity *= 1.0 - v_fx.w * (1.0 - v);
#endif
    float u = mix(u_longitudinal.x, u_longitudinal.y, local_u);
    float x = 2.0 * u - 1.0;
    float y = 2.0 * v - 1.0;
    float radius = length(vec2(x, y));
    vec3 core = mix(u_color0, u_color1, v);
    float mask = 1.0;
    if (u_has_tex != 0) {{
        vec4 s = vfx_tex(vec2(u, 1.0 - v));
        core *= pow(s.rgb, vec3(2.2));
        mask = s.a;
    }}
#ifdef VFX_FULL
    vec2 crack = vec2(0.0);
    if ((v_ints.w & VFX_CRACKS) != 0u) {{
        crack = vfx_cracks(x, y);
        core = mix(u_color0, u_color1, crack.y);
    }}
    if ((v_ints.w & VFX_LIT) != 0u) {{
        vec3 nt = vfx_lit_normal(x, y);
        vec3 n = v_axis_r.xyz * nt.x + v_axis_u.xyz * nt.y + cross(v_axis_r.xyz, v_axis_u.xyz) * nt.z;
        core *= vfx_light(v_world_pos, n);
    }}
    core += v_emission.rgb * (v_fx.x > 0.0 ? exp(-(y / v_fx.x) * (y / v_fx.x)) : 1.0);
#endif
    float seed = float(u_seed % 65521u) + (u_kind == 4 ? 0.71 : 0.37);

    vec3 out_col = vec3(0.0);
    float out_alpha = 0.0;
    float out_keep = 1.0;

    if (u_kind == 3) {{
        float radial = pow(clamp(1.0 - radius, 0.0, 1.0), 1.35);
        float n = ff_fbm(vec3(x * 2.4 + u_age * 0.45, y * 2.4, seed));
        float erode = u_age * (0.25 + 0.75 * u_erosion);
        float d = radial * (0.55 + 0.75 * u_noise * n) - erode * (1.15 - 0.55 * n);
        float s = clamp(d / 0.28, 0.0, 1.0);
        float cov = s * s * (3.0 - 2.0 * s);
        out_alpha = cov * mask * opacity;
        out_col = core * (0.82 + 0.28 * clamp(1.0 - radius, 0.0, 1.0));
        out_keep = u_add != 0 ? 1.0 : 1.0 - out_alpha;
    }} else if (u_kind == 4) {{
        float radial = pow(clamp(1.0 - radius, 0.0, 1.0), 0.95);
        float n1 = ff_fbm(vec3(x * 3.1, y * 3.1 + u_age * 0.35, seed));
        float n2 = ff_fbm(vec3(x * 7.5 + 1.3, y * 7.5, seed + 11.0));
        float wisp = 0.65 * n1 + 0.35 * n2;
        float droplets = clamp((n2 - 0.68) * 3.0, 0.0, 1.0) * max(1.0 - radius * 0.92, 0.0);
        float erode = u_age * (0.28 + 0.72 * u_erosion);
        float d = max(radial * (0.48 + 0.90 * u_noise * wisp) - erode * (1.08 - 0.48 * wisp), droplets * 0.32);
        float s = clamp(d / 0.14, 0.0, 1.0);
        float cov = s * s * (3.0 - 2.0 * s);
        float edge_b = (1.0 - clamp(abs(d - 0.04) / 0.14, 0.0, 1.0)) * u_ink_edge;
        out_col = core * (1.0 - 0.55 * edge_b);
        out_alpha = cov * mask * opacity;
        out_keep = u_add != 0 ? 1.0 : 1.0 - out_alpha;
    }} else {{
        float field = 0.0;
        if (u_kind == 0 || u_kind == 6) field = 1.0 - abs(y);
        else if (u_kind == 2) field = 1.0 - radius;
        else if (u_kind == 1) field = 1.0 - abs(radius - 0.87) / 0.13;
        else if (u_kind == 5) field = 1.0 - length(vec2(x, max((abs(y) - 1.0 + u_streak_r) / max(u_streak_r, 1e-9), 0.0)));
        else if (u_kind == 7) field = u_has_tex != 0 ? 1.0 - max(abs(x), abs(y)) : 1.0 - radius;
#ifdef VFX_FULL
        if (u_kind == 6 && v_fx.x > 0.0) field = exp(-4.0 * y * y);
#endif

        float cov = (u_kind == 0 || (u_kind == 7 && u_has_tex != 0)) ? 1.0 : (u_kind == 7 ? clamp(field * 16.0, 0.0, 1.0) : max(field, 0.0));
        if (u_noise > 0.0) {{
#ifdef VFX_FULL
            float n = ff_fbm(vec3((u + v_fx.y) * 7.0, v * 7.0, seed));
#else
            float n = ff_fbm(vec3(u * 7.0, v * 7.0, seed));
#endif
            if (u_kind == 0) {{
                float fib = ff_fbm(vec3(u * 1.8, v * 25.0 + 0.8 * n, seed));
                field = min(field + u_noise * (n - 0.6) * 0.38, 1.0 - u_noise * (1.75 - 1.8 * fib + (1.0 - u) * 0.45));
            }} else {{
                field += u_noise * ((n - 0.55) * 0.85 - u_age * 0.38);
                if (u_kind == 7 && u_has_tex == 0) {{
                    vec3 dir = vec3(x, y, 0.0) / max(radius, 0.001);
                    field = 1.0 - radius - u_noise * (0.42 - 0.65 * (ff_fbm(dir * 3.0 + vec3(0.0, 0.0, seed)) - 0.5) + u_age * 0.18);
                    float drops = (ff_fbm(vec3(x * 13.0, y * 13.0, seed)) - 0.67) * 2.0;
                    field = max(field, min(drops, min(1.0 - radius, radius - (1.0 - u_noise * 0.46))));
                }}
            }}
            cov = (u_kind == 0 || u_kind == 7) ? clamp(field * 18.0, 0.0, 1.0) : clamp(field, 0.0, 1.0);
        }}
#ifdef VFX_FULL
        if ((v_ints.w & VFX_CRACKS) != 0u) {{
            field = crack.x;
            cov = crack.x;
        }}
#endif
        float rim = 0.0;
        if (u_edge_color.w > 0.5) {{
            float boundary = min(field, mask);
            if (u_has_tex != 0 && mask > 0.0) {{
                boundary = min(boundary, 0.06 + vfx_tex(vec2(u - 0.025, 1.0 - v)).a);
                boundary = min(boundary, 0.06 + vfx_tex(vec2(u + 0.025, 1.0 - v)).a);
                boundary = min(boundary, 0.06 + vfx_tex(vec2(u, 1.0 - v - 0.025)).a);
                boundary = min(boundary, 0.06 + vfx_tex(vec2(u, 1.0 - v + 0.025)).a);
            }}
            float width = u_kind == 6 ? 0.48 : 0.15;
            rim = clamp(boundary * 24.0, 0.0, 1.0) * clamp((width - boundary) * 20.0 + 1.0, 0.0, 1.0) * opacity;
            cov *= clamp((boundary - width) * 20.0, 0.0, 1.0);
        }}
        float a0 = cov * mask * opacity;
        float k0 = u_add != 0 ? 1.0 : 1.0 - a0;
        if (rim > 0.0) {{
            out_col = core * a0 + u_edge_color.rgb * (rim * k0);
            out_alpha = 1.0;
            out_keep = (1.0 - rim) * k0;
        }} else {{
            out_col = core * a0;
            out_alpha = 1.0;
            out_keep = k0;
        }}
    }}
#ifdef VFX_FULL
    if ((v_ints.w & VFX_PREMUL) != 0u) out_keep = 1.0 - (1.0 - out_keep) * v_fx.z;
#endif

    float fade = 1.0;
    if (u_soft_depth > 0.0 && opaque > 0.0) {{
        float scene_d = 1.0 / opaque;
        float frag_d = v_cam_z;
        float t = clamp(max(scene_d - frag_d, 0.0) / u_soft_depth, 0.0, 1.0);
        fade = t * t * (3.0 - 2.0 * t);
        if (u_add == 0) out_keep = 1.0 - (1.0 - out_keep) * fade;
        if (u_kind == 3 || u_kind == 4) {{
            out_alpha *= fade;
            if (out_alpha <= 1e-6) discard;
        }} else {{
            out_col *= fade;
#ifdef VFX_FULL
            if (((u_add != 0 || (v_ints.w & VFX_PREMUL) != 0u) ? fade : 1.0 - out_keep) <= 1e-6) discard;
#else
            if ((u_add != 0 ? fade : 1.0 - out_keep) <= 1e-6) discard;
#endif
        }}
    }}

    if (u_cover_pass != 0) {{
        float a_eff = (u_kind == 3 || u_kind == 4) ? out_alpha : fade;
        vec3 c_eff = (u_kind == 3 || u_kind == 4) ? out_col : (out_col / max(a_eff, 1e-4));
        float lum_cov = u_add != 0 ? clamp(dot(c_eff, vec3(0.2126, 0.7152, 0.0722)) * a_eff, 0.0, 1.0) : clamp(1.0 - out_keep, 0.0, 1.0);
#ifdef VFX_FULL
        if ((v_ints.w & VFX_PREMUL) != 0u) lum_cov = max(lum_cov, clamp(dot(c_eff, vec3(0.2126, 0.7152, 0.0722)) * a_eff, 0.0, 1.0));
#endif
        out_rt0 = vec4(0.0, 0.0, 0.0, lum_cov);
        return;
    }}

    vec3 premul = (u_kind == 3 || u_kind == 4) ? (out_col * out_alpha) : out_col;
    out_rt0 = vec4(premul, 1.0 - out_keep);
}}
"#
    )
}

pub(crate) const RESOLVE_FS: &str = r#"#version 330 core
in vec2 v_uv;
layout(location = 0) out vec4 out_rt0;
layout(location = 1) out vec4 out_rt1;
layout(location = 2) out vec4 out_rt2;
layout(location = 3) out vec4 out_rt3;
layout(location = 4) out vec4 out_rt4;
layout(location = 5) out vec4 out_rt5;

uniform sampler2D u_rt0;
uniform sampler2D u_rt1;
uniform sampler2D u_rt2;
uniform sampler2D u_rt3;
uniform sampler2D u_rt4;
uniform sampler2D u_rt5;

void main() {
    ivec2 dst = ivec2(gl_FragCoord.xy);
    ivec2 b = dst * 2;
    vec4 s00 = texelFetch(u_rt1, b + ivec2(0, 0), 0);
    vec4 s10 = texelFetch(u_rt1, b + ivec2(1, 0), 0);
    vec4 s01 = texelFetch(u_rt1, b + ivec2(0, 1), 0);
    vec4 s11 = texelFetch(u_rt1, b + ivec2(1, 1), 0);
    ivec2 near_p = b;
    float best = abs(s00.w);
    if (abs(s10.w) > best) { best = abs(s10.w); near_p = b + ivec2(1, 0); }
    if (abs(s01.w) > best) { best = abs(s01.w); near_p = b + ivec2(0, 1); }
    if (abs(s11.w) > best) { near_p = b + ivec2(1, 1); }

    out_rt0 = 0.25 * (texelFetch(u_rt0, b, 0) + texelFetch(u_rt0, b + ivec2(1, 0), 0)
        + texelFetch(u_rt0, b + ivec2(0, 1), 0) + texelFetch(u_rt0, b + ivec2(1, 1), 0));
    out_rt1 = texelFetch(u_rt1, near_p, 0);
    out_rt2 = texelFetch(u_rt2, near_p, 0);
    vec4 r3_near = texelFetch(u_rt3, near_p, 0);
    float cov = 0.25 * (texelFetch(u_rt3, b, 0).a + texelFetch(u_rt3, b + ivec2(1, 0), 0).a
        + texelFetch(u_rt3, b + ivec2(0, 1), 0).a + texelFetch(u_rt3, b + ivec2(1, 1), 0).a);
    out_rt3 = vec4(r3_near.rgb, cov);
    out_rt4 = texelFetch(u_rt4, near_p, 0);
    out_rt5 = texelFetch(u_rt5, near_p, 0);
}
"#;

pub(crate) const SSGI_FS: &str = r#"#version 330 core
in vec2 v_uv;
layout(location = 0) out vec4 out_hdr;

uniform sampler2D u_hdr;
uniform sampler2D u_rt1;
uniform sampler2D u_rt3;
uniform float u_strength;
uniform float u_focal;
uniform vec2 u_size;
uniform int u_cine_gi;
layout(location = 1) out vec4 out_gi;
uniform sampler2D u_gi_last;
uniform int u_gi_valid;
uniform vec4 u_gi_x, u_gi_y, u_gi_z;
uniform float u_gi_focal;

void main() {
    out_gi = vec4(0.0);
    ivec2 px = ivec2(gl_FragCoord.xy);
    vec4 c0 = texelFetch(u_hdr, px, 0);
    out_hdr = c0;
    float iz = abs(texelFetch(u_rt1, px, 0).w);
    if (iz <= 0.0 || u_strength <= 0.0) return;

    bool cine = u_cine_gi != 0;
    float depth = 1.0 / iz;
    float ff_x = gl_FragCoord.x;
    float ff_y = u_size.y - gl_FragCoord.y;
    vec2 cen = u_size * 0.5;
    vec3 p_cam = vec3((ff_x - cen.x) * depth / u_focal, (cen.y - ff_y) * depth / u_focal, depth);
    vec3 nr = texelFetch(u_rt1, px, 0).xyz;
    vec3 n_cam = vec3(nr.x, nr.y, -nr.z);
    if (length(n_cam) < 0.5) return;
    n_cam = normalize(n_cam);

    uint hs = (uint(px.x) * 0x9e3779b1u) ^ (uint(px.y) * 0x85ebca77u);
    hs ^= hs >> 16u; hs *= 0x7feb352du; hs ^= hs >> 15u;
    float rot = (float(hs) / 4294967295.0) * 6.28318530718;

    float md = min(u_size.x, u_size.y);
    float r0 = clamp(md * 0.020, 2.0, 16.0);
    float r1 = clamp(md * 0.065, 4.0, 48.0);
    float r2 = clamp(md * 0.180, 6.0, 130.0);
    float radii[12] = float[](r0,r0,r0,r0, r1,r1,r1,r1, r2,r2,r2,r2);
    float mips[12] = float[](2.0,2.0,2.0,2.0, 3.0,3.0,3.0,3.0, 3.0,3.0,3.0,3.0);
    float angs[12] = float[](0.0,1.5707963,3.1415926,4.7123889, 0.392699,1.963495,3.534291,5.105088, 0.785398,2.356194,3.92699,5.497787);

    vec3 sum = vec3(0.0);
    vec3 rho_sum = vec3(0.0);
    float w_sum = 0.0;
    int hits = 0;
    int seen = 0;
    for (int t = 0; t < 12; t++) {
        float ang = rot + angs[t];
        vec2 off = vec2(radii[t] * cos(ang), -radii[t] * sin(ang));
        // FragCoord is already the pixel centre: floor picks the texel the CPU's round(index + off) does.
        ivec2 qx = ivec2(floor(gl_FragCoord.xy + off));
        if (qx.x < 0 || qx.y < 0 || qx.x >= int(u_size.x) || qx.y >= int(u_size.y)) continue;
        seen++;
        float jz = abs(texelFetch(u_rt1, qx, 0).w);
        if (jz <= 0.0) continue;
        float dj = 1.0 / jz;
        float qff_y = u_size.y - (float(qx.y) + 0.5);
        vec3 pj = vec3(((float(qx.x) + 0.5) - cen.x) * dj / u_focal, (cen.y - qff_y) * dj / u_focal, dj);
        vec3 diff = pj - p_cam;
        float d2 = dot(diff, diff);
        if (cine ? d2 <= 0.0 : (d2 < 0.01 || d2 > 30.0)) continue;
        float dl = sqrt(d2);
        vec3 dir = diff / dl;
        float facing = max(dot(n_cam, dir), 0.0);
        if (facing <= 0.0) continue;
        vec3 njr = texelFetch(u_rt1, qx, 0).xyz;
        vec3 nj = vec3(njr.x, njr.y, -njr.z);
        float back = length(nj) > 0.5 ? 0.35 + 0.65 * max(dot(normalize(nj), -dir), 0.0) : 0.5;
        float w = facing * back / (1.0 + d2 * 0.35);
        float lod = mips[t];
        if (cine) {
            // Solid-angle falloff: the ring's world footprint at the sample over squared distance, so no scene units.
            float rj = radii[t] * dj / u_focal;
            w = facing * back * min(rj * rj / d2, 1.0);
            // Visibility: 1/z is linear along the screen segment, so a nearer surface at a tap blocks the bounce.
            // An occluder more than one segment length in front is taken as not reaching the ray.
            vec2 qd = vec2(qx) + 0.5 - gl_FragCoord.xy;
            float vis = 1.0;
            for (int k = 1; k <= 2; k++) {
                ivec2 mx = ivec2(gl_FragCoord.xy + qd * (float(k) / 3.0));
                float mz = abs(texelFetch(u_rt1, mx, 0).w);
                if (mz <= 0.0) continue;
                float s = dot(vec2(mx) + 0.5 - gl_FragCoord.xy, qd) / dot(qd, qd);
                float rz = 1.0 / mix(iz, jz, s);
                float gap = rz - 1.0 / mz;
                float bias = rz / u_focal + 0.02 * dl;
                vis = min(vis, 1.0 - smoothstep(bias, 3.0 * bias, gap) * (1.0 - smoothstep(0.5 * dl, dl, gap)));
            }
            if (vis <= 0.0) continue;
            w *= vis;
            // A planar mip footprint has zero second difference of 1/z; anything else straddles a silhouette, so sample finer.
            ivec2 e = ivec2(1, (t & 1) == 0 ? 1 : -1) * int(lod) * 2;
            ivec2 hi = ivec2(u_size) - 1;
            float az = abs(texelFetch(u_rt1, clamp(qx + e, ivec2(0), hi), 0).w);
            float bz = abs(texelFetch(u_rt1, clamp(qx - e, ivec2(0), hi), 0).w);
            if (abs(az + bz - 2.0 * jz) > 0.01 * jz) lod = 1.0;
        }
        vec2 tuv = (vec2(qx) + 0.5) / u_size;
        // A bad HDR mip sample must never subtract light or contaminate GI history.
        vec3 lt = textureLod(u_hdr, tuv, lod).rgb;
        if (any(isnan(lt)) || any(isinf(lt))) continue;
        lt = max(lt, vec3(0.0));
        if (cine) {
            // Scale, not per-channel min: a clipped saturated emitter keeps its hue so the bleed keeps its colour.
            lt *= 2.2 / max(max(lt.r, max(lt.g, lt.b)), 2.2);
            rho_sum += clamp(texelFetch(u_rt3, qx, 0).rgb, 0.0, 1.0) * w;
            w_sum += w;
        } else {
            lt = min(lt, vec3(2.2));
        }
        sum += lt * w;
        hits++;
    }
    if (hits > 0) {
        vec3 alb = clamp(texelFetch(u_rt3, px, 0).rgb, 0.0, 1.0);
        // Cinematic divides by on-screen taps, not hits: coplanar taps flip in and out of hits and flicker the gain.
        float sc = cine ? u_strength * 0.6 / float(max(seen, 4)) : u_strength * 0.42 / float(max(hits, 3));
        vec3 gi = sum * sc;
        if (cine) {
            // Secondary bounce: light reflected by this surface returns via the same visible neighbours,
            // a geometric series 1/(1 - rho_r * rho_n * coverage). Per-tap w <= 1, so coverage is in [0,1].
            vec3 rho_n = rho_sum / max(w_sum, 1e-6);
            float cover = clamp(w_sum / float(max(seen, 4)), 0.0, 1.0);
            gi /= max(vec3(1.0) - clamp(alb, 0.0, 1.0) * rho_n * cover, vec3(0.5));
            if (u_gi_valid != 0) {
                vec4 p = vec4(p_cam, 1.0);
                float z = -dot(u_gi_z, p);
                vec2 uv = cen + vec2(dot(u_gi_x,p), dot(u_gi_y,p)) * u_gi_focal / max(z, 1e-7);
                if (z > 0.0 && all(greaterThanEqual(uv, vec2(0))) && all(lessThan(uv, u_size))) {
                    vec4 last = texelFetch(u_gi_last, ivec2(uv), 0);
                    // Reject disocclusion and bound changes when lights or actors move.
                    float dz = abs(last.a * z - 1.0);
                    vec3 tol = gi * 0.45 + vec3(0.002);
                    float reuse = 0.65 * (1.0 - smoothstep(0.001, 0.008, dz));
                    gi += clamp(last.rgb - gi, -tol, tol) * reuse;
                }
            }
            // History holds light before albedo: camera reprojection cannot follow a moving texture, so its old colour would ghost.
            if (any(isnan(gi)) || any(isinf(gi))) return;
            gi = max(gi, vec3(0.0));
            out_gi = vec4(min(gi, vec3(65504.0)), min(iz, 65504.0));
            gi *= alb;
            out_hdr.rgb += gi * (2.5 / max(max(gi.r, max(gi.g, gi.b)), 2.5));
        } else {
            out_hdr.rgb += min(gi * alb, vec3(2.5));
        }
    }
}
"#;

pub(crate) const SSR_FS: &str = r#"#version 330 core
in vec2 v_uv;
layout(location = 0) out vec4 out_hdr;

uniform sampler2D u_hdr;
uniform sampler2D u_rt1;
uniform sampler2D u_rt2;
uniform float u_strength;
uniform float u_focal;
uniform vec2 u_size;

void main() {
    ivec2 px = ivec2(gl_FragCoord.xy);
    vec4 c0 = texelFetch(u_hdr, px, 0);
    out_hdr = c0;
    float iz = abs(texelFetch(u_rt1, px, 0).w);
    if (iz <= 0.0 || u_strength <= 0.0) return;

    vec4 surf = texelFetch(u_rt2, px, 0);
    float rough = surf.x;
    if (rough >= 0.55 || surf.a >= 1.0) return;
    float f0 = surf.y;

    float depth = 1.0 / iz;
    vec2 cen = u_size * 0.5;
    float ff_x = gl_FragCoord.x;
    float ff_y = u_size.y - gl_FragCoord.y;
    vec3 p_cam = vec3((ff_x - cen.x) * depth / u_focal, (cen.y - ff_y) * depth / u_focal, depth);
    vec3 nr = texelFetch(u_rt1, px, 0).xyz;
    vec3 n_cam = vec3(nr.x, nr.y, -nr.z);
    if (length(n_cam) < 0.5) return;
    n_cam = normalize(n_cam);
    vec3 v_in = normalize(p_cam);
    float ndotv = clamp(-dot(v_in, n_cam), 0.01, 1.0);
    vec3 r_cam = normalize(reflect(v_in, n_cam));
    if (r_cam.z <= 0.04) return;

    float ign = fract(52.9829189 * fract(0.06711056 * float(px.x) + 0.00583715 * ff_y));
    vec3 ray_o = p_cam + n_cam * clamp(depth * 0.015, 0.02, 0.08);
    float step_t = clamp(depth * 0.025, 0.04, 0.18);
    float prev_t = step_t * (0.4 + 0.4 * ign);
    float t = prev_t + step_t * (0.6 + 0.4 * ign);

    bool hit = false;
    vec3 best = vec3(0.0);
    for (int s = 0; s < 48; s++) {
        vec3 q = ray_o + r_cam * t;
        if (q.z <= 0.001 || t > 16.0) break;
        float gx = cen.x + q.x * u_focal / q.z;
        float gy = u_size.y - (cen.y - q.y * u_focal / q.z);
        if (gx < 0.0 || gy < 0.0 || gx >= u_size.x || gy >= u_size.y) break;
        ivec2 hx = ivec2(int(gx), int(gy));
        if (hx != px) {
            float hiz = abs(texelFetch(u_rt1, hx, 0).w);
            if (hiz > 0.0) {
                float sd = 1.0 / hiz;
                float thick = max(step_t * 2.4, 0.18);
                if (q.z > sd && q.z - sd < thick) {
                    float lo = prev_t, hi = t;
                    best = vec3(gx, gy, hi);
                    for (int b = 0; b < 4; b++) {
                        float mid = 0.5 * (lo + hi);
                        vec3 mq = ray_o + r_cam * mid;
                        if (mq.z <= 0.001) break;
                        float mgx = cen.x + mq.x * u_focal / mq.z;
                        float mgy = u_size.y - (cen.y - mq.y * u_focal / mq.z);
                        if (mgx < 0.0 || mgy < 0.0 || mgx >= u_size.x || mgy >= u_size.y) break;
                        float miz = abs(texelFetch(u_rt1, ivec2(int(mgx), int(mgy)), 0).w);
                        if (miz > 0.0 && mq.z > 1.0 / miz) {
                            hi = mid; best = vec3(mgx, mgy, mid);
                        } else {
                            lo = mid;
                        }
                    }
                    hit = true;
                    break;
                }
            }
        }
        prev_t = t;
        t += step_t;
        step_t *= 1.06;
    }
    if (!hit) return;

    float mip_lvl = clamp(rough * 6.5, 0.0, 3.0);
    vec3 hit_rgb = textureLod(u_hdr, (best.xy + 0.5) / u_size, mip_lvl).rgb;
    float fres = f0 + (1.0 - f0) * pow(1.0 - ndotv, 5.0);
    float rf = max(1.0 - rough / 0.55, 0.0); rf *= rf;
    float ex = clamp(min(best.x, u_size.x - best.x) / (u_size.x * 0.08), 0.0, 1.0);
    float ey = clamp(min(best.y, u_size.y - best.y) / (u_size.y * 0.08), 0.0, 1.0);
    float df = clamp(1.0 - best.z / 16.0, 0.2, 1.0);
    float w = fres * rf * ex * ey * df * u_strength * 1.35 * (1.0 - surf.a);
    out_hdr.rgb += min(hit_rgb * w, vec3(5.5));
}
"#;

pub(crate) fn volumetric_fs() -> String {
    format!(
        r#"#version 330 core
in vec2 v_uv;
layout(location = 0) out vec4 out_hdr;

{GLSL_COMMON_NOISE}
{GLSL_LIGHTING}

uniform sampler2D u_hdr;
uniform sampler2D u_rt1;
uniform vec3 u_ll_scatter_glow[MAX_LOCAL_LIGHTS]; // scatter, halo radius in metres, gain
uniform float u_view_near;

float glowVisibility(float iz, float z, float radius) {{
    if (iz <= 0.0) return 1.0;
    // A bulb may sit inside its own luminous housing.
    float bias = min(0.35, radius * 0.3);
    return smoothstep(z - bias, z - bias * 0.45, 1.0 / iz);
}}
// volumetric_scale: 0 = hdr + scatter, 1 = scatter only (reduced-res target), 2 = copy hdr
uniform int u_mode;
uniform vec2 u_px_scale; // full-res px per target px (1 at full res)

float glowInverseDepth(ivec2 px) {{
    vec4 sampleZ = texelFetch(u_rt1, px, 0);
    if (u_mode != 3) return abs(sampleZ.w);
    if (sampleZ.r == FF_DEPTH_EMPTY) return 0.0;
    float z = u_view_ortho != 0
        ? ff_ortho_nz(sampleZ.r) * max(u_view_range.y * 2.0, 100.0) + 0.001
        : ff_view_z(sampleZ.r, u_view_near);
    return 1.0 / max(z, 0.00001);
}}

void main() {{
    vec2 fc = gl_FragCoord.xy * u_px_scale;
    ivec2 px = ivec2(fc);
    vec4 c0 = texelFetch(u_hdr, px, 0);
    out_hdr = (u_mode == 1 || u_mode == 3) ? vec4(0.0) : c0;
    if (u_mode == 2) return;

    float ff_x = fc.x;
    float ff_y = u_view_size.y - fc.y;
    float sx = (ff_x - u_view_size.x * 0.5) / u_view_focal;
    float sy = (u_view_size.y * 0.5 - ff_y) / u_view_focal;
    vec3 axis = u_view_right * sx + u_view_up * sy;
    vec3 origin = u_view_ortho != 0 ? (u_view_eye + axis) : u_view_eye;
    vec3 ray = u_view_ortho != 0 ? (-u_view_back) : (axis - u_view_back);
    float rlen = length(ray);
    vec3 rdir = ray / max(rlen, 1e-6);

    float iz = glowInverseDepth(px);
    float d_surf = iz > 0.0 ? (1.0 / iz) * rlen : 40.0;
    float ign = fract(52.9829189 * fract(0.06711056 * float(px.x) + 0.00583715 * ff_y));
    float G = 0.55;
    float one_m_g2 = 1.0 - G * G;
    float inv4pi = 1.0 / (4.0 * 3.14159265359);

    for (int li = 0; li < u_num_local; li++) {{
        vec3 params = u_ll_scatter_glow[li];
        vec3 lpos = u_ll_pos_range[li].xyz;
        if (params.z > 0.0) {{
            vec3 q = lpos - u_view_eye;
            float z = dot(q, -u_view_back);
            float d = length(lpos - origin - ray * z);
            if (z > u_view_near && d < params.y) {{
                vec2 center = u_view_size * 0.5 + vec2(dot(q, u_view_right), dot(q, u_view_up))
                    * (u_view_focal / (u_view_ortho != 0 ? 1.0 : z));
                if (all(greaterThanEqual(center, vec2(0.0))) && all(lessThan(center, u_view_size))) {{
                    float front = glowInverseDepth(ivec2(center));
                    float visibility = glowVisibility(front, z, params.y) * glowVisibility(iz, z, params.y);
                    float falloff = 1.0 - d / params.y;
                    falloff *= falloff;
                    out_hdr.rgb += u_ll_color_int[li].rgb * (params.z * visibility * falloff * falloff);
                }}
            }}
        }}
        if (u_mode == 3) continue;
        float scat = params.x;
        float lint = u_ll_color_int[li].w;
        if (scat <= 0.0 || lint <= 0.0) continue;
        float range = u_ll_pos_range[li].w;
        vec3 oc = origin - lpos;
        float b = dot(oc, rdir);
        float disc = b * b - (dot(oc, oc) - range * range);
        if (disc <= 0.0) continue;
        float root = sqrt(disc);
        float s0 = max(-b - root, 0.05);
        float s1 = min(-b + root, d_surf);
        if (s1 <= s0) continue;
        float ds = (s1 - s0) / 12.0;
        vec3 lcol = u_ll_color_int[li].xyz;
        vec3 ldir = u_ll_dir_inner[li].xyz;
        float inner_c = u_ll_dir_inner[li].w;
        float outer_c = u_ll_shadow_outer[li].x;
        vec3 sum = vec3(0.0);
        for (int st = 0; st < 12; st++) {{
            float s = s0 + (float(st) + ign) * ds;
            vec3 sp = origin + rdir * s;
            vec3 delta = lpos - sp;
            float d2 = dot(delta, delta);
            float t = d2 / (range * range);
            if (t >= 1.0 || d2 < 1e-16) continue;
            vec3 l = delta / sqrt(d2);
            float att = (1.0 - t * t); att = (att * att) / max(d2, 1e-4);
            if (outer_c > -1.5) {{
                float cs = dot(ldir, -l);
                if (cs < outer_c) continue;
                if (cs < inner_c) {{
                    float u = (cs - outer_c) / max(inner_c - outer_c, 1e-6);
                    att *= u * u * (3.0 - 2.0 * u);
                }}
            }}
            if (local_shadow_vis(li, sp, -l) <= 0.0) continue;
            float ct = dot(rdir, l);
            float den = max(1.0 + G * G - 2.0 * G * ct, 1e-4);
            float phase = one_m_g2 * inv4pi / (den * sqrt(den));
            float core_sm = d2 / (d2 + 0.04);
            sum += lcol * (lint * att * scat * 1.15 * phase * core_sm * ds);
        }}
        out_hdr.rgb += sum;
    }}
}}
"#
    )
}

pub(crate) const GOD_RAYS_FS: &str = r#"#version 330 core
in vec2 v_uv;
layout(location = 0) out vec4 out_hdr;

uniform sampler2D u_hdr;
uniform sampler2D u_rt1;
uniform vec2 u_size;
uniform vec2 u_light_pos_px; // top-down FormFrame coords
uniform float u_facing_gain;
uniform float u_intensity;
uniform float u_decay;
uniform float u_density;
uniform int u_samples;
uniform float u_threshold;
uniform vec3 u_color;

float sample_occ_ff(vec2 ff_coord) {
    vec2 target_coord = vec2(ff_coord.x, u_size.y - ff_coord.y);
    vec2 uv = clamp(target_coord / u_size, vec2(0.0), vec2(1.0));
    vec3 c = textureLod(u_hdr, uv, 1.0).rgb;
    float zv = texture(u_rt1, uv).w;
    float luma = dot(c, vec3(0.2126, 0.7152, 0.0722));
    if (zv == 0.0) {
        float sky_boost = 0.65 + 0.55 * (1.0 - clamp(ff_coord.y / max(u_size.y, 1.0), 0.0, 1.0));
        return min(max(luma - u_threshold * 0.35, 0.18) * sky_boost, 4.0);
    } else if (zv < 0.0) {
        return min(max(luma - u_threshold, 0.25), 4.0);
    } else if (luma > u_threshold * 1.5) {
        return min(luma - u_threshold * 1.5, 4.0);
    }
    return 0.0;
}

void main() {
    ivec2 px = ivec2(gl_FragCoord.xy);
    vec4 c0 = texelFetch(u_hdr, px, 0);
    out_hdr = c0;
    if (u_intensity <= 0.0) return;

    float fx = gl_FragCoord.x;
    float fy = u_size.y - gl_FragCoord.y;
    vec2 step_v = (vec2(fx, fy) - u_light_pos_px) * (u_density / float(u_samples));
    float ign = fract(52.9829189 * fract(0.06711056 * float(px.x) + 0.00583715 * fy));
    vec2 s = vec2(fx, fy) - step_v * ign;
    float ill = 1.0, acc = 0.0;
    for (int i = 0; i < 64; i++) {
        if (i >= u_samples) break;
        s -= step_v;
        if (s.x < 0.0 || s.y < 0.0 || s.x >= u_size.x || s.y >= u_size.y) break;
        acc += sample_occ_ff(s) * ill;
        ill *= u_decay;
    }
    float rv = acc * ((u_intensity * u_facing_gain) / float(u_samples));
    if (rv > 0.0) out_hdr.rgb += rv * u_color;
}
"#;

pub(crate) const AO_FOG_FS: &str = r#"#version 330 core
in vec2 v_uv;
layout(location = 0) out vec4 out_hdr;

uniform sampler2D u_hdr;
uniform sampler2D u_rt1;
uniform sampler2D u_rt5;
uniform vec2 u_size;
uniform int u_ao;
uniform float u_ao_strength;
uniform int u_contact;
uniform int u_contact_local;
uniform float u_focal;
uniform int u_ortho;
uniform vec3 u_view_key;
uniform int u_has_fog; // 0 off, 1 ramp, 2 exp2
uniform vec4 u_fog_rgb_density;
uniform vec2 u_fog_range;
uniform int u_fog_display; // legacy frame: u_hdr holds display sRGB, so fog mixes in linear like the CPU
uniform int u_has_af;
uniform vec4 u_af_near;
uniform vec4 u_af_mid;
uniform vec4 u_af_far;
uniform vec4 u_af_params; // (near_start, mid_dist, far_end, density)
uniform vec3 u_af_mods; // (desat_mid, desat_far, height_falloff)

void main() {
    ivec2 px = ivec2(gl_FragCoord.xy);
    vec4 col = texelFetch(u_hdr, px, 0);
    out_hdr = col;
    float iz = abs(texelFetch(u_rt1, px, 0).w);
    if (iz <= 0.0) return;

    float d = 1.0 / iz;
    float vis = 1.0;
    float w_f = u_size.x, h_f = u_size.y;
    float ff_y = h_f - gl_FragCoord.y;

    if (u_ao != 0 && u_ao_strength > 0.0) {
        vec3 n = texelFetch(u_rt1, px, 0).xyz;
        float unit = u_ortho != 0 ? (1.0 / u_focal) : (d / u_focal);
        if (abs(u_ao_strength - 1.0) < 1e-6) {
            float rad = clamp(min(w_f, h_f) * 0.013, 2.0, 16.0);
            vec2 dt[8] = vec2[](
                vec2(1.0, 0.0), vec2(-0.75, 0.65), vec2(0.1, -0.92), vec2(0.46, 0.61),
                vec2(-0.56, -0.32), vec2(0.4, -0.24), vec2(-0.15, 0.32), vec2(-0.17, -0.12)
            );
            for (int t = 0; t < 8; t++) {
                ivec2 off = ivec2(round(rad * dt[t].x), -round(rad * dt[t].y));
                ivec2 sx = px + off;
                if (sx.x < 0 || sx.y < 0 || sx.x >= int(w_f) || sx.y >= int(h_f)) continue;
                float siz = abs(texelFetch(u_rt1, sx, 0).w);
                if (siz <= 0.0) continue;
                float dy_ff = round(rad * dt[t].y);
                float dx_ff = round(rad * dt[t].x);
                float dz = (d - 1.0 / siz) / unit;
                float len = max(sqrt(dx_ff * dx_ff + dy_ff * dy_ff + dz * dz), 0.01);
                float facing = (n.x * dx_ff - n.y * dy_ff + n.z * dz) / len;
                vis -= 0.085 * max(facing - 0.12, 0.0) * max(1.0 - len / (rad * 4.0), 0.0);
            }
        } else {
            float ign = fract(52.9829189 * fract(0.06711056 * float(px.x) + 0.00583715 * ff_y));
            float ang = ign * 6.28318530718;
            float sa = sin(ang), ca = cos(ang);
            float rn = clamp(min(w_f, h_f) * 0.008, 2.0, 10.0);
            float rf = clamp(min(w_f, h_f) * 0.026, 5.0, 34.0);
            vec3 taps[12] = vec3[](
                vec3(rn, 1.0, 0.0), vec3(rn, -0.5, 0.866), vec3(rn, -0.5, -0.866),
                vec3(rn, 0.35, 0.62), vec3(rn, -0.68, -0.18), vec3(rn, 0.22, -0.71),
                vec3(rf, 0.92, 0.38), vec3(rf, -0.78, 0.62), vec3(rf, 0.14, -0.98),
                vec3(rf, -0.45, -0.89), vec3(rf, 0.64, -0.55), vec3(rf, -0.95, -0.12)
            );
            for (int t = 0; t < 12; t++) {
                float rx = taps[t].y * ca - taps[t].z * sa;
                float ry = taps[t].y * sa + taps[t].z * ca;
                float dx_ff = round(taps[t].x * rx), dy_ff = round(taps[t].x * ry);
                if (dx_ff == 0.0 && dy_ff == 0.0) continue;
                ivec2 sx = px + ivec2(int(dx_ff), -int(dy_ff));
                if (sx.x < 0 || sx.y < 0 || sx.x >= int(w_f) || sx.y >= int(h_f)) continue;
                float siz = abs(texelFetch(u_rt1, sx, 0).w);
                if (siz <= 0.0) continue;
                float dz = (d - 1.0 / siz) / unit;
                float len = max(sqrt(dx_ff * dx_ff + dy_ff * dy_ff + dz * dz), 0.01);
                float facing = (n.x * dx_ff - n.y * dy_ff + n.z * dz) / len;
                vis -= 0.055 * u_ao_strength * max(facing - 0.10, 0.0) * max(1.0 - len / (taps[t].x * 4.0), 0.0);
            }
            vis = clamp(vis, 0.14, 1.0);
        }
    }

    // Faces turned from the light are unlit; normal-biased origin + slope bias keep convex shapes band-free.
    if (u_contact != 0) {
        vec3 n_raw = texelFetch(u_rt1, px, 0).xyz;
        vec3 n_v = length(n_raw) > 1e-4 ? normalize(n_raw) : vec3(0.0, 0.0, 1.0);
        float sc = u_ortho != 0 ? 1.0 : d;
        float cx = w_f * 0.5, cy = h_f * 0.5;
        float cpx = (gl_FragCoord.x - cx) * sc / u_focal;
        float cpy = (cy - ff_y) * sc / u_focal;
        vec3 p_v = vec3(cpx, cpy, -d);
        vec3 ray_dir = u_view_key;
        float max_dist = 1e9;
        if (u_contact_local != 0) {
            vec3 to_l = u_view_key - p_v;
            max_dist = length(to_l);
            ray_dir = max_dist > 1e-4 ? to_l / max_dist : vec3(0.0, 0.0, 1.0);
        }
        float ndl_c = smoothstep(0.08, 0.32, dot(n_v, ray_dir));
        if (ndl_c > 0.0) {
            float px_w = sc / u_focal;
            // Ray length in screen pixels scales with resolution so small contacts reach their occluder at FHD.
            float len_c = u_contact == 1
                ? clamp(8.0 * px_w, 0.025, 0.22)
                : clamp(clamp(min(w_f, h_f) * 0.012, 6.0, 24.0) * px_w, 0.025, 0.3);
            len_c = min(len_c, max_dist * 0.9);
            if (len_c > 1e-4) {
                float step_c = len_c / 8.0;
                vec3 o_v = p_v + n_v * max(step_c * 0.65, px_w * 1.5);
                float slope_bias = px_w * (1.0 - abs(n_v.z)) / max(abs(n_v.z), 0.25);
                float min_gap = max(step_c * 0.4, px_w * 1.2 + slope_bias * 0.75);
                float max_gap = u_contact == 1 ? max(step_c * 4.0, len_c * 0.6) : len_c;
                float strength = u_contact == 1 ? 0.28 : 0.42;
                for (int i = 1; i <= 8; i++) {
                    float tc = step_c * float(i);
                    vec3 q_v = o_v + ray_dir * tc;
                    float rd = -q_v.z;
                    if (rd <= 0.001) break;
                    float f = u_ortho != 0 ? u_focal : (u_focal / rd);
                    int sx = int(floor(cx + q_v.x * f));
                    int sy = int(floor(cy - q_v.y * f));
                    if (sx < 0 || sy < 0 || sx >= int(w_f) || sy >= int(h_f)) break;
                    int sample_sy = int(h_f) - 1 - sy;
                    if (sx == px.x && sample_sy == px.y) continue;
                    float siz = abs(texelFetch(u_rt1, ivec2(sx, sample_sy), 0).w);
                    if (siz > 0.0) {
                        float gap = rd - 1.0 / siz;
                        // Thickness up to the ray length catches whole small occluders; gaps beyond it are
                        // separate depth layers (silhouettes), so no halo. Nearer hits are darker, far ones fade out.
                        if (gap > min_gap && gap < max_gap) {
                            vis *= 1.0 - strength * ndl_c * (1.0 - tc / (len_c * 1.15));
                            break;
                        }
                    }
                }
            }
        }
    }

    vec3 e = texelFetch(u_rt5, px, 0).rgb;
    vec3 res = max(col.rgb - e, vec3(0.0)) * vis + e;

    if (u_has_fog != 0) {
        float u = clamp((d - u_fog_range.x) / max(u_fog_range.y - u_fog_range.x, 1e-5), 0.0, 1.0);
        float dens = u_fog_rgb_density.w;
#ifdef FF_LAYERED_FOG
        float ft = ff_fog_layer(u, d, dens);
#else
        float ft = dens > 0.0 ? (1.0 - exp(-u * dens)) / (1.0 - exp(-dens)) : u;
        if (u_has_fog == 2) {
            float tau = dens * clamp(d - u_fog_range.x, 0.0, u_fog_range.y - u_fog_range.x);
            ft = 1.0 - exp(-tau * tau);
        }
#endif
        vec3 lin = u_fog_display != 0
            ? mix(res / 12.92, pow((res + 0.055) / 1.055, vec3(2.4)), step(vec3(0.04045), res))
            : res;
        lin = mix(lin, u_fog_rgb_density.rgb, ft);
        res = u_fog_display != 0
            ? mix(lin * 12.92, 1.055 * pow(lin, vec3(1.0 / 2.4)) - 0.055, step(vec3(0.0031308), lin))
            : lin;
    }

    if (u_has_af != 0) {
        float u = clamp((d - u_af_params.x) / max(u_af_params.z - u_af_params.x, 1e-5), 0.0, 1.0);
        if (u > 0.0) {
            float dens = u_af_params.w;
            float opt = dens > 0.0 ? (1.0 - exp(-u * dens)) / (1.0 - exp(-dens)) : u;
            float mu = clamp((u_af_params.y - u_af_params.x) / max(u_af_params.z - u_af_params.x, 1e-5), 0.01, 0.99);
            vec3 af_c; float desat;
            if (u <= mu) {
                float k = clamp(u / mu, 0.0, 1.0);
                af_c = mix(u_af_near.rgb, u_af_mid.rgb, k);
                desat = u_af_mods.x * k;
            } else {
                float k = clamp((u - mu) / (1.0 - mu), 0.0, 1.0);
                af_c = mix(u_af_mid.rgb, u_af_far.rgb, k);
                desat = mix(u_af_mods.x, u_af_mods.y, k);
            }
            float hm = u_af_mods.z > 0.0 ? exp(-clamp((h_f - 1.0 - ff_y) / max(h_f, 1.0), 0.0, 1.0) * u_af_mods.z) : 1.0;
            float a = clamp(opt * hm, 0.0, 1.0);
            float lum = dot(res, vec3(0.2126, 0.7152, 0.0722));
            res = mix(res, vec3(lum), clamp(desat * opt, 0.0, 1.0));
            // film.rs post: emission keeps half its light through full haze
            res = max(res - e, vec3(0.0)) * (1.0 - a) + e * (1.0 - 0.5 * a) + af_c * a;
        }
    }
    out_hdr.rgb = res;
}
"#;

/// `fog_share` of film.rs for `fog.height` / `fog.noise`: o -> p is the pixel's view ray, world
/// values minus the render origin; the noise term scales the optical depth.
const FOG_LAYER_GLSL: &str = r#"
#define FF_LAYERED_FOG
uniform vec4 u_fog_layer; // base_y - origin.y, falloff_m, noise scale_m, noise amount
uniform vec4 u_fog_has_wind; // has height, has noise, (origin.x - wind.x t) / scale_m, (origin.z - wind.z t) / scale_m
uniform vec3 u_fog_eye;
uniform vec3 u_fog_right;
uniform vec3 u_fog_up;
uniform vec3 u_fog_back;

float ff_fog_layer(float u, float d, float dens) {
    vec2 s = (gl_FragCoord.xy - 0.5 * u_size) / u_focal;
    vec3 lat = u_fog_right * s.x + u_fog_up * s.y;
    vec3 o = u_ortho != 0 ? u_fog_eye + lat : u_fog_eye;
    vec3 p = u_ortho != 0 ? o - u_fog_back * d : u_fog_eye + (lat - u_fog_back) * d;
    float n = 1.0;
    if (u_fog_has_wind.y > 0.5) {
        vec3 q = vec3(p.x / u_fog_layer.z + u_fog_has_wind.z, 0.0, p.z / u_fog_layer.z + u_fog_has_wind.w);
        n = 1.0 + u_fog_layer.w * (2.0 * ff_fbm(q) - 1.0);
    }
    float layer = 1.0;
    if (u_fog_has_wind.x > 0.5) {
        float ho = max((o.y - u_fog_layer.x) / u_fog_layer.y, -40.0);
        float hp = max((p.y - u_fog_layer.x) / u_fog_layer.y, -40.0);
        float x = hp - ho;
        float shape = abs(x) < 1e-4 ? exp(-(ho + hp) * 0.5) : (exp(-ho) - exp(-hp)) / x;
        if (u_has_fog != 2) return u * (1.0 - exp(-dens * d * shape * n));
        layer = shape;
    }
    if (u_has_fog == 2) {
        float tau = dens * clamp(d - u_fog_range.x, 0.0, u_fog_range.y - u_fog_range.x) * layer * n;
        return 1.0 - exp(-tau * tau);
    }
    float f = dens > 0.0 ? (1.0 - exp(-u * dens)) / (1.0 - exp(-dens)) : u;
    return 1.0 - pow(max(1.0 - f, 0.0), n);
}

"#;

/// `AO_FOG_FS` with the fog layer of `FOG_LAYER_GLSL`; compiled only for shots with `fog.height` or
/// `fog.noise`, so `AO_FOG_FS` stays the program of every other shot.
pub(crate) fn ao_fog_layered_fs() -> String {
    AO_FOG_FS.replacen(
        "void main() {",
        &format!("{GLSL_COMMON_NOISE}{FOG_LAYER_GLSL}void main() {{"),
        1,
    )
}

pub(crate) fn outline_fs() -> String {
    format!(
        r#"#version 330 core
in vec2 v_uv;
layout(location = 0) out vec4 out_hdr;

{GLSL_COMMON_NOISE}

uniform sampler2D u_hdr;
uniform sampler2D u_rt1;
uniform sampler2D u_rt4;
uniform vec2 u_size;
uniform int u_ink;
uniform int u_color_auto; // 1: stroke = owning surface colour * AUTO_OUTLINE_SHADE
uniform vec3 u_color;
uniform vec4 u_params0; // width_px, depth_thresh, normal_thresh, curv_str
uniform vec4 u_params1; // dist_falloff, light_taper, dry_brush, ink_noise
uniform float u_opacity;
uniform float u_center_depth;
uniform vec3 u_key;

void main() {{
    ivec2 px = ivec2(gl_FragCoord.xy);
    vec4 col = texelFetch(u_hdr, px, 0);
    out_hdr = col;
    if (u_opacity <= 0.0) return;

    float zc = abs(texelFetch(u_rt1, px, 0).w);
    float mc = texelFetch(u_rt4, px, 0).w;
    float edge_light = zc > 0.0 ? max(col.r, max(col.g, col.b)) : 0.0;
    vec3 nr = texelFetch(u_rt1, px, 0).xyz;
    vec3 nc = zc > 0.0 ? normalize(length(nr) > 1e-6 ? nr : vec3(0.0, 0.0, 1.0)) : vec3(0.0, 0.0, 1.0);
    float ff_y = u_size.y - gl_FragCoord.y;

    float eff_w = u_params0.x;
    if (zc > 0.0) {{
        eff_w *= clamp(pow(u_center_depth * zc, u_params1.x), 0.45, 1.55);
        if (u_params1.y > 0.0) {{
            float nl = dot(nc, u_key);
            eff_w *= clamp(1.0 + u_params1.y * (-nl), 0.4, 1.8);
        }}
    }}
    if (u_params1.w > 0.0) {{
        float n = ff_vnoise2(float(px.x) * 0.22, ff_y * 0.22, 17u) - 0.5;
        eff_w = max(eff_w * (1.0 + n * u_params1.w * 1.1), 0.4);
    }}

    float step_v = clamp(eff_w, 0.5, 10.0);
    float max_e = 0.0;
    vec2 stroke_dir = vec2(0.0, 1.0);
    ivec2 own = px; // pixel whose surface owns the strongest edge; curvature stays on the centre

    if (zc > 0.0 && u_params0.w > 0.0) {{
        ivec2 cdir[4] = ivec2[](ivec2(1,0), ivec2(-1,0), ivec2(0,1), ivec2(0,-1));
        float curv = 0.0; int cnt = 0;
        for (int i = 0; i < 4; i++) {{
            ivec2 q = px + cdir[i];
            if (q.x < 0 || q.y < 0 || q.x >= int(u_size.x) || q.y >= int(u_size.y)) continue;
            if (abs(texelFetch(u_rt1, q, 0).w) > 0.0 && abs(texelFetch(u_rt4, q, 0).w - mc) < 0.5) {{
                vec3 qnr = texelFetch(u_rt1, q, 0).xyz;
                vec3 nn = normalize(length(qnr) > 1e-6 ? qnr : vec3(0.0, 0.0, 1.0));
                curv += 1.0 - clamp(dot(nc, nn), -1.0, 1.0);
                cnt++;
            }}
        }}
        if (cnt > 0) {{
            max_e = max(max_e, clamp((curv / float(cnt) - 0.12) * u_params0.w * 3.0, 0.0, 1.0));
        }}
    }}

    const float d4 = 0.70710678;
    vec2 dirs[8] = vec2[](
        vec2(1.0,0.0), vec2(-1.0,0.0), vec2(0.0,1.0), vec2(0.0,-1.0),
        vec2(d4,d4), vec2(-d4,d4), vec2(d4,-d4), vec2(-d4,-d4)
    );
    for (int i = 0; i < 8; i++) {{
        ivec2 sx = ivec2(round(float(px.x) + dirs[i].x * step_v), round(float(px.y) - dirs[i].y * step_v));
        if (sx.x < 0 || sx.y < 0 || sx.x >= int(u_size.x) || sx.y >= int(u_size.y)) continue;
        float zn = abs(texelFetch(u_rt1, sx, 0).w);
        if (zn > 0.0) {{
            vec3 neighbor = texelFetch(u_hdr, sx, 0).rgb;
            edge_light = max(edge_light, max(neighbor.r, max(neighbor.g, neighbor.b)));
        }}
        float e = 0.0;
        if (zc > 0.0) {{
            if (zn <= 0.0 || abs(texelFetch(u_rt4, sx, 0).w - mc) >= 0.5) {{
                e = 1.0;
            }} else {{
                float dc = 1.0 / zc, dn = 1.0 / zn;
                float graz = 1.0 + 3.0 * (1.0 - abs(nc.z));
                float dz = abs(dc - dn) / (min(dc, dn) * u_params0.y * graz);
                if (dz > 1.0) e = clamp(dz - 1.0, 0.0, 1.0);
                vec3 qnr = texelFetch(u_rt1, sx, 0).xyz;
                vec3 nn = normalize(length(qnr) > 1e-6 ? qnr : vec3(0.0, 0.0, 1.0));
                float nd = 1.0 - dot(nc, nn);
                if (nd > u_params0.z) {{
                    e = max(e, clamp((nd - u_params0.z) / max(1.0 - u_params0.z, 0.05) * 2.2, 0.0, 1.0));
                }}
            }}
        }} else if (zn > 0.0 && eff_w >= 1.2) {{
            e = clamp((eff_w - 0.8) * 0.45, 0.0, 0.85);
        }}
        if (e > max_e) {{
            max_e = e;
            stroke_dir = vec2(-dirs[i].y, dirs[i].x);
            own = zn > zc ? sx : px; // inverse depth: larger is nearer
        }}
    }}
    if (max_e <= 1e-4) return;
    float alpha = max_e * u_opacity;
    if (u_params1.z > 0.0) {{
        float tc = float(px.x) * stroke_dir.x + ff_y * stroke_dir.y;
        float np = float(px.x) * (-stroke_dir.y) + ff_y * stroke_dir.x;
        float br = ff_vnoise2(tc * 0.14, np * 1.15, 73u);
        float cut = u_params1.z * 0.72;
        float brush = clamp((br - cut * 0.5) / max(1.0 - cut * 0.5, 0.1), 0.0, 1.0);
        alpha *= (1.0 - u_params1.z) + u_params1.z * brush;
    }}
    if (u_ink != 0 && zc > 0.0) {{
        alpha *= clamp(u_center_depth * zc * 1.2, 0.45, 1.0);
    }}
    vec3 line_col = u_color_auto != 0 ? texelFetch(u_hdr, own, 0).rgb * {shade:?} : u_color;
    out_hdr.rgb = mix(col.rgb, line_col * min(edge_light * 16.0, 1.0), clamp(alpha, 0.0, 1.0));
}}
"#,
        shade = crate::film::AUTO_OUTLINE_SHADE
    )
}

pub(crate) const DOF_FS: &str = r#"#version 330 core
in vec2 v_uv;
layout(location = 0) out vec4 out_hdr;

uniform sampler2D u_hdr;
uniform sampler2D u_rt1;
uniform float u_focus;
uniform float u_aperture;
uniform float u_max_rad;
uniform int u_dir; // 0 = horiz, 1 = vert (2-pass separable approximation matching CPU radius)
uniform vec2 u_size;

void main() {
    ivec2 px = ivec2(gl_FragCoord.xy);
    vec4 c0 = texelFetch(u_hdr, px, 0);
    float iz = abs(texelFetch(u_rt1, px, 0).w);
    if (iz <= 0.0 || u_aperture <= 0.0) {
        out_hdr = c0;
        return;
    }
    float d = 1.0 / iz;
    float r = clamp(abs(d - u_focus) * u_aperture * 8.0 / max(d, 0.1), 0.0, u_max_rad);
    int ir = int(round(r));
    if (ir <= 0) {
        out_hdr = c0;
        return;
    }
    vec3 sum = vec3(0.0);
    float wt = 0.0;
    ivec2 dir = u_dir == 0 ? ivec2(1, 0) : ivec2(0, 1);
    for (int i = -16; i <= 16; i++) {
        if (abs(i) > ir) continue;
        ivec2 sx = px + dir * i;
        if (sx.x < 0 || sx.y < 0 || sx.x >= int(u_size.x) || sx.y >= int(u_size.y)) continue;
        float siz = abs(texelFetch(u_rt1, sx, 0).w);
        if (siz <= 0.0) continue;
        float sd = 1.0 / siz;
        if (sd < d - 0.1) continue;
        sum += texelFetch(u_hdr, sx, 0).rgb;
        wt += 1.0;
    }
    out_hdr = vec4(wt > 0.0 ? sum / wt : c0.rgb, c0.a);
}
"#;

pub(crate) const DOF_ANAMORPHIC_FS: &str = r#"#version 330 core
in vec2 v_uv;
layout(location = 0) out vec4 out_hdr;

uniform sampler2D u_hdr;
uniform sampler2D u_rt1;
uniform float u_focus;
uniform float u_aperture;
uniform float u_max_rad;
uniform float u_oval_x;
uniform float u_edge_blur;
uniform vec2 u_size;

void main() {
    ivec2 px = ivec2(gl_FragCoord.xy);
    vec4 c0 = texelFetch(u_hdr, px, 0);
    vec2 p = (gl_FragCoord.xy / u_size) * 2.0 - 1.0;
    float r2_e = p.x * p.x + p.y * p.y * 0.26;
    float iz = abs(texelFetch(u_rt1, px, 0).w);
    // Match apply_anamorphic_dof: no extra softness in front of the focus plane.
    float far_weight = smoothstep(0.0, 1.0, 1.0 - u_focus * iz);
    float edge_coc = u_edge_blur * smoothstep(0.28, 1.22, r2_e) * far_weight;
    float d0 = iz > 0.0 ? 1.0 / iz : 1e6;
    float dof_coc = (iz > 0.0 && u_aperture > 0.0)
        ? abs(d0 - u_focus) * u_aperture * 8.0 / max(d0, 0.1)
        : 0.0;
    float coc = min(dof_coc + edge_coc, u_max_rad);
    if (coc < 0.35) {
        out_hdr = c0;
        return;
    }
    vec3 sum = c0.rgb;
    float wt = 1.0;
    const float GOLDEN_ANGLE = 2.39996323;
    for (int k = 0; k < 32; k++) {
        float frac = sqrt((float(k) + 0.5) / 32.0);
        float ang = float(k) * GOLDEN_ANGLE;
        ivec2 sx = px + ivec2(round(cos(ang) * u_oval_x * coc * frac), round(sin(ang) * coc * frac));
        if (sx.x < 0 || sx.y < 0 || sx.x >= int(u_size.x) || sx.y >= int(u_size.y)) continue;
        float siz = abs(texelFetch(u_rt1, sx, 0).w);
        float ds = siz > 0.0 ? 1.0 / siz : 1e6;
        if (ds < d0 - 0.1) continue;
        sum += texelFetch(u_hdr, sx, 0).rgb;
        wt += 1.0;
    }
    out_hdr = vec4(sum / wt, c0.a);
}
"#;

pub(crate) const MOTION_BLUR_FS: &str = r#"#version 330 core
in vec2 v_uv;
layout(location = 0) out vec4 out_hdr;

uniform sampler2D u_hdr;
uniform sampler2D u_rt1;
uniform sampler2D u_rt4;
uniform vec2 u_size;
uniform vec3 u_cur_eye;
uniform vec3 u_cur_right;
uniform vec3 u_cur_up;
uniform vec3 u_cur_back;
uniform float u_cur_focal;
uniform int u_cur_ortho;
uniform vec3 u_prev_eye;
uniform vec3 u_prev_right;
uniform vec3 u_prev_up;
uniform vec3 u_prev_back;
uniform float u_prev_focal;
uniform int u_prev_ortho;
uniform float u_shutter;
uniform int u_samples;
uniform float u_max_px;
uniform float u_actor_scale;
uniform int u_actor_count;
uniform int u_actor_id_lo[32];
uniform int u_actor_id_hi[32];
uniform vec3 u_actor_deltas[32];

void main() {
    ivec2 px = ivec2(gl_FragCoord.xy);
    vec4 c0 = texelFetch(u_hdr, px, 0);
    float iz = abs(texelFetch(u_rt1, px, 0).w);
    vec2 half_sz = u_size * 0.5;
    float sx = gl_FragCoord.x - half_sz.x;
    float sy = gl_FragCoord.y - half_sz.y;
    float d0 = iz > 0.0 ? 1.0 / iz : 1.0;
    vec3 ray = u_cur_ortho != 0
        ? u_cur_right * (sx / u_cur_focal) + u_cur_up * (sy / u_cur_focal) - u_cur_back * d0
        : (u_cur_right * (sx / u_cur_focal) + u_cur_up * (sy / u_cur_focal) - u_cur_back) * d0;
    vec3 dp = ray + (iz > 0.0 ? u_cur_eye - u_prev_eye : vec3(0.0));
    if (u_actor_scale > 0.0 && iz > 0.0 && u_actor_count > 0) {
        int mid = int(round(texelFetch(u_rt4, px, 0).w));
        if (mid > 0) {
            int n_act = clamp(u_actor_count, 0, 32);
            for (int k = 0; k < 32; k++) {
                if (k >= n_act) break;
                if (mid >= u_actor_id_lo[k] && mid <= u_actor_id_hi[k]) {
                    dp -= u_actor_deltas[k] * u_actor_scale;
                    break;
                }
            }
        }
    }
    float px_c = dot(dp, u_prev_right);
    float py_c = dot(dp, u_prev_up);
    float pz_c = -dot(dp, u_prev_back);
    vec2 prev_px;
    if (u_prev_ortho != 0) {
        prev_px = half_sz + vec2(px_c, py_c) * u_prev_focal;
    } else {
        if (pz_c <= (iz > 0.0 ? 0.01 : 0.0)) {
            out_hdr = c0;
            return;
        }
        prev_px = half_sz + vec2(px_c, py_c) * (u_prev_focal / pz_c);
    }
    vec2 vel = (gl_FragCoord.xy - prev_px) * u_shutter;
    float vlen = length(vel);
    if (vlen < 0.35) {
        out_hdr = c0;
        return;
    }
    if (vlen > u_max_px) {
        vel *= u_max_px / vlen;
    }
    float ign = fract(52.9829189 * fract(0.06711056 * float(px.x) + 0.00583715 * (u_size.y - 1.0 - float(px.y))));
    vec3 acc = vec3(0.0);
    float ws = 0.0;
    int samp = clamp(u_samples, 4, 32);
    for (int i = 0; i < 32; i++) {
        if (i >= samp) break;
        float t = (float(i) + ign) / float(samp) - 0.5;
        ivec2 sp = ivec2(floor(gl_FragCoord.xy + vel * t));
        if (sp.x < 0 || sp.y < 0 || sp.x >= int(u_size.x) || sp.y >= int(u_size.y)) continue;
        float siz = abs(texelFetch(u_rt1, sp, 0).w);
        if (siz > iz / 0.93) continue;
        acc += texelFetch(u_hdr, sp, 0).rgb;
        ws += 1.0;
    }
    out_hdr = vec4(ws > 0.5 ? acc / ws : c0.rgb, c0.a);
}
"#;

pub(crate) const RADIAL_BLUR_FS: &str = r#"#version 330 core
in vec2 v_uv;
layout(location = 0) out vec4 out_hdr;

uniform sampler2D u_hdr;
uniform vec2 u_size;
uniform float u_strength;
uniform vec2 u_center;
uniform float u_inner_radius;
uniform int u_samples;

void main() {
    ivec2 px = ivec2(gl_FragCoord.xy);
    vec4 c0 = texelFetch(u_hdr, px, 0);
    float u = gl_FragCoord.x / u_size.x;
    float v = 1.0 - (gl_FragCoord.y / u_size.y);
    float du = u_center.x - u;
    float dv = u_center.y - v;
    float aspect = u_size.x / max(u_size.y, 1.0);
    float dua = du * aspect;
    float dist = sqrt(dua * dua + dv * dv);
    float denom = max(1.0 - min(u_inner_radius, 0.95), 0.05);
    float eff = dist <= u_inner_radius ? 0.0 : min((dist - u_inner_radius) / denom, 1.5);
    float span = u_strength * eff;
    if (span * max(u_size.x, u_size.y) < 0.35) {
        out_hdr = c0;
        return;
    }
    float y_top_f = u_size.y - 1.0 - float(px.y);
    float ign = fract(52.9829189 * fract(0.06711056 * float(px.x) + 0.00583715 * y_top_f));
    int samp = clamp(u_samples, 4, 32);
    float inv_samp = 1.0 / float(samp);
    int max_x = int(u_size.x) - 1;
    int max_y = int(u_size.y) - 1;
    vec3 acc = vec3(0.0);
    for (int s = 0; s < 32; s++) {
        if (s >= samp) break;
        float t = (float(s) + ign) * inv_samp;
        float su = clamp(u + du * span * t, 0.0, 1.0 - 1e-6);
        float sv = clamp(v + dv * span * t, 0.0, 1.0 - 1.0e-6);
        int sx = clamp(int(floor(su * u_size.x)), 0, max_x);
        int sy = clamp(int(floor((1.0 - sv) * u_size.y)), 0, max_y);
        acc += texelFetch(u_hdr, ivec2(sx, sy), 0).rgb;
    }
    out_hdr = vec4(acc * inv_samp, c0.a);
}
"#;

pub(crate) const STREAKS_FS: &str = r#"#version 330 core
in vec2 v_uv;
layout(location = 0) out vec4 out_hdr;

uniform sampler2D u_hdr;
uniform sampler2D u_rt1;
uniform vec2 u_size;
uniform float u_streaks;
uniform float u_ghosts;
uniform int u_pbr;
uniform float u_exposure;
uniform int u_tone;
uniform int u_tone_mode;
uniform int u_tonemap_sky;
uniform int u_expose_sky;

vec3 agx_tm_s(vec3 rgb) {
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

float hable_s(float x) {
    return ((x * (0.15 * x + 0.05) + 0.004) / (x * (0.15 * x + 0.50) + 0.06)) - 0.02 / 0.30;
}

vec3 tone_sky(vec3 rgb) {
    if (u_tone == 0) return rgb;
    if (u_tone_mode == 1) return agx_tm_s(rgb);
    if (u_tone_mode == 2) {
        vec3 x = clamp(rgb * 1.9, vec3(0.0), vec3(1e15));
        float w = hable_s(11.2);
        return clamp(vec3(hable_s(x.r), hable_s(x.g), hable_s(x.b)) / w, 0.0, 1.0);
    }
    vec3 v = clamp(rgb, vec3(0.0), vec3(1e15));
    return clamp((v * (2.51 * v + 0.03)) / (v * (2.43 * v + 0.59) + 0.14), 0.0, 1.0);
}

vec3 hi_sample(vec2 uv, float lod) {
    vec2 cuv = clamp(uv, 0.0, 1.0);
    vec3 raw = textureLod(u_hdr, cuv, lod).rgb;
    if (u_pbr != 0 && (u_expose_sky != 0 || abs(texture(u_rt1, cuv).w) > 0.0)) {
        raw *= u_exposure;
    }
    vec3 c = min(raw, vec3(14.0));
    float peak = max(c.r, max(c.g, c.b));
    float gain = max(1.0 - 1.6 / max(peak, 1e-12), 0.0);
    return c * gain;
}

void main() {
    ivec2 px = ivec2(gl_FragCoord.xy);
    vec4 c0 = texelFetch(u_hdr, px, 0);
    float iz = abs(texelFetch(u_rt1, px, 0).w);
    vec2 uv = gl_FragCoord.xy / u_size;
    vec3 add = vec3(0.0);
    if (u_streaks > 0.0) {
        vec3 s = vec3(0.0);
        float ws = 0.0;
        for (int i = -8; i <= 8; i++) {
            float fi = float(i);
            float w = exp(-0.045 * fi * fi);
            float ox = fi * (4.0 / max(u_size.x, 1.0)) * (1.0 + 0.35 * abs(fi));
            s += hi_sample(vec2(uv.x + ox, uv.y), 2.0) * w;
            ws += w;
        }
        add += (s / max(ws, 1e-4)) * vec3(0.86, 0.94, 1.12) * u_streaks;
    }
    if (u_ghosts > 0.0) {
        vec2 n = uv - vec2(0.5);
        float vig = clamp(1.0 - dot(n, n) * 2.2, 0.0, 1.0);
        vec3 g1 = hi_sample(vec2(0.5) - n * 0.65, 3.0) * vec3(0.68, 0.92, 1.18);
        vec3 g2 = hi_sample(vec2(0.5) - n * 1.25, 3.0) * vec3(1.15, 0.84, 0.66) * 0.7;
        add += (g1 + g2) * vig * u_ghosts;
    }
    vec3 delta = (u_pbr != 0 && (u_expose_sky != 0 || iz > 0.0))
        ? (u_exposure > 1e-8 ? add / u_exposure : vec3(0.0))
        : ((iz > 0.0 || u_tonemap_sky != 0) ? add : tone_sky(add));
    out_hdr = vec4(c0.rgb + delta, c0.a);
}
"#;

pub(crate) const BLOOM_EXTRACT_FS: &str = r#"#version 330 core
in vec2 v_uv;
layout(location = 0) out vec4 out_hdr;

uniform sampler2D u_hdr;
uniform sampler2D u_rt1;
uniform float u_threshold;
uniform float u_exposure;
uniform int u_apply_exposure;
uniform int u_expose_sky;

void main() {
    vec3 c = texture(u_hdr, v_uv).rgb;
    if (u_apply_exposure != 0) {
        float iz = abs(texture(u_rt1, v_uv).w);
        if (u_expose_sky != 0 || iz > 0.0) c *= u_exposure;
    }
    float peak = max(c.r, max(c.g, c.b));
    float gain = max(1.0 - u_threshold / max(peak, 1e-12), 0.0);
    out_hdr = vec4(c * gain, 1.0);
}
"#;

pub(crate) const BLOOM_BLUR_FS: &str = r#"#version 330 core
in vec2 v_uv;
layout(location = 0) out vec4 out_hdr;

uniform sampler2D u_tex;
uniform vec2 u_step;
uniform int u_add_up;
uniform sampler2D u_up_tex;

void main() {
    vec3 sum = texture(u_tex, clamp(v_uv - u_step, 0.0, 1.0)).rgb * 0.25
        + texture(u_tex, clamp(v_uv, 0.0, 1.0)).rgb * 0.50
        + texture(u_tex, clamp(v_uv + u_step, 0.0, 1.0)).rgb * 0.25;
    if (u_add_up != 0) {
        sum += texture(u_up_tex, v_uv).rgb;
    }
    out_hdr = vec4(sum, 1.0);
}
"#;

pub(crate) const TONEMAP_GRADE_FS: &str = concat!(
    r#"#version 330 core
in vec2 v_uv;
layout(location = 0) out vec4 out_rgba;

uniform sampler2D u_hdr;
uniform sampler2D u_rt1;
uniform sampler2D u_rt2;
uniform sampler2D u_rt3;
uniform int u_pack_readability;
uniform int u_has_bloom;
uniform sampler2D u_bloom_tex;
uniform float u_bloom_intensity;
uniform float u_bloom_level_scale;
uniform float u_halation;

uniform int u_pbr;
uniform float u_exposure;
uniform int u_tone;
uniform int u_tone_mode;
uniform int u_tonemap_sky;
uniform int u_expose_sky;
uniform int u_has_balance;
uniform vec3 u_lift;
uniform vec3 u_gamma;
uniform vec3 u_gain;
uniform int u_has_cine_grade;
uniform int u_split_tone;
uniform vec3 u_warm_hi;
uniform vec3 u_cool_sh;
uniform float u_shadow_str;
uniform float u_black_lift;
uniform float u_contrast;
uniform float u_saturation;
uniform int u_has_vignette;
uniform vec3 u_vignette;
uniform int u_has_grain;
uniform vec2 u_grain;
uniform uint u_frame;
uniform vec2 u_size;
uniform int u_flip_y;

"#,
    include_str!("tone.glsl"),
    r#"

float srgb_enc(float x) {
    return x <= 0.0031308 ? 12.92 * x : 1.055 * pow(x, 1.0 / 2.4) - 0.055;
}

void main() {
    vec2 uv = u_flip_y != 0 ? vec2(v_uv.x, 1.0 - v_uv.y) : v_uv;
    vec4 h = texture(u_hdr, uv);
    float z = abs(texture(u_rt1, uv).w);
    vec3 c = h.rgb;

    if (u_pbr != 0 && (u_expose_sky != 0 || z > 0.0)) {
        c *= u_exposure;
    }
    if (u_has_bloom != 0 || u_halation > 0.0) {
        vec3 raw_halo = texture(u_bloom_tex, uv).rgb * u_bloom_level_scale;
        vec3 halo = vec3(0.0);
        if (u_has_bloom != 0) {
            halo += raw_halo * u_bloom_intensity;
        }
        if (u_halation > 0.0) {
            halo += vec3(1.0, 0.33, 0.12) * max(raw_halo - vec3(0.35), vec3(0.0)) * u_halation;
        }
        c += (z > 0.0 || u_tonemap_sky != 0) ? halo : tone_color(halo);
    }
    if (u_pbr != 0) {
        if (z > 0.0 || u_tonemap_sky != 0) c = tone_color(c);
        if (u_has_balance != 0) {
            c = pow(max(c + (u_lift - 1.0) * (1.0 - c), vec3(0.0)), 1.0 / u_gamma) * u_gain;
        }
        if (u_has_cine_grade != 0) {
            float l = clamp(dot(c, vec3(0.2126, 0.7152, 0.0722)), 0.0, 1.0);
            if (u_split_tone != 0) {
                float hi_t = smoothstep(0.12, 0.70, l);
                float sh_t = (1.0 - smoothstep(0.0, 0.38, l)) * u_shadow_str;
                c *= mix(vec3(1.0), u_warm_hi, hi_t);
                c = mix(c, c * u_cool_sh, sh_t);
            }
            if (u_black_lift > 0.0) {
                c = c * (1.0 - u_black_lift) + u_black_lift * vec3(0.9, 1.0, 1.2);
            }
            if (u_contrast > 0.0) {
                vec3 cl = clamp(c, 0.0, 1.0);
                c = mix(c, cl * cl * (3.0 - 2.0 * cl), u_contrast);
            }
            if (abs(u_saturation - 1.0) > 1e-5) {
                float l2 = dot(c, vec3(0.2126, 0.7152, 0.0722));
                c = mix(vec3(l2), c, u_saturation);
            }
        }
        if (u_has_vignette != 0) {
            float ff_y = u_size.y - (uv.y * u_size.y);
            float dx = (2.0 * (uv.x * u_size.x) / u_size.x) - 1.0;
            float dy = (2.0 * ff_y / u_size.y) - 1.0;
            float t = clamp((sqrt(0.5 * (dx * dx + dy * dy)) - u_vignette.y) / u_vignette.z, 0.0, 1.0);
            c *= 1.0 - u_vignette.x * t * t * (3.0 - 2.0 * t);
        }
        if (u_has_grain != 0) {
            float x_i = floor(uv.x * u_size.x);
            float y_i = floor(u_size.y - uv.y * u_size.y);
            uint gh = uint(int(x_i / u_grain.y))
                ^ (uint(int(y_i / u_grain.y)) * 0x85ebca6bu)
                ^ (u_frame * 0xc2b2ae35u);
            gh ^= gh >> 16u; gh *= 0x7feb352du; gh ^= gh >> 15u; gh *= 0x846ca68bu; gh ^= gh >> 16u;
            float n = (float(gh) / 4294967295.0 - 0.5) * u_grain.x;
            c += n * sqrt(max(c, vec3(0.0)));
        }
        c = clamp(c, 0.0, 1.0);
        c = vec3(srgb_enc(c.r), srgb_enc(c.g), srgb_enc(c.b));
    } else if (u_tone != 0 || (u_tonemap_sky != 0 && z <= 0.0)) {
        if (z > 0.0) c = tone_color(c);
        c = clamp(c, 0.0, 1.0);
        c = vec3(srgb_enc(c.r), srgb_enc(c.g), srgb_enc(c.b));
    }
    float out_a = h.a;
    if (u_pack_readability != 0) {
        float hero = texture(u_rt2, uv).b > 0.5 ? 1.0 : 0.0;
        float znz = abs(z) > 0.0 ? 1.0 : 0.0;
        float cov = clamp(texture(u_rt3, uv).a * 255.0 / 63.0, 0.0, 1.0);
        int bits = (hero > 0.5 ? 128 : 0) | (znz > 0.5 ? 64 : 0) | (cov >= 0.09 ? 32 : 0);
        out_a = float(bits) / 255.0;
    }
    out_rgba = vec4(clamp(c, 0.0, 1.0), out_a);
}
"#
);

pub(crate) const FINAL_FX_FS: &str = concat!(
    "#version 330 core\n",
    include_str!("reconstruct.glsl"),
    r#"
in vec2 v_uv;
layout(location = 0) out vec4 out_rgba;

uniform sampler2D u_tex;
uniform sampler2D u_rt2; // b = hero_mask
uniform vec2 u_size;
uniform float u_ca;
uniform float u_sharpen;
uniform int u_cine_edges; // cinematic 1x: selective edge AA
uniform float u_distortion;

// Up to 4 active impacts: flash or shockwave
uniform int u_has_flash;
uniform int u_flash_mode; // 0=invert, 1=flash, 2=bw_silhouette
uniform float u_flash_strength;
uniform float u_flash_thresh;
uniform float u_flash_contrast;
uniform vec4 u_flash_tint; // rgb + has(w)
uniform int u_flash_hero_invert;

uniform int u_has_shock;
uniform vec2 u_shock_center_ff; // 0..1 top-down
uniform float u_shock_r;
uniform float u_shock_w;
uniform float u_shock_amp_px;
uniform float u_shock_ca;

void main() {
    vec2 uv = vec2(v_uv.x, 1.0 - v_uv.y); // flip Y so glReadPixels is top-down
    vec2 texel = 1.0 / u_size;
    vec2 base_uv = uv;
    if (abs(u_distortion) > 1e-5) {
        vec2 d = (uv - vec2(0.5)) * 2.0;
        float r2d = d.x * d.x + d.y * d.y * 0.26;
        // same corner fit as CPU `apply_barrel_distortion`: k > 0 never samples past the frame
        float fit = 1.0 + max(u_distortion, 0.0) * 1.26;
        base_uv = clamp(vec2(0.5) + (uv - vec2(0.5)) * ((1.0 + u_distortion * r2d) / fit), 0.0, 1.0);
    }
    vec3 col = abs(u_distortion) > 1e-5 ? ff_cubic_rgb(u_tex, base_uv) : texture(u_tex, base_uv).rgb;

    if (u_ca > 0.0) {
        vec2 ff_uv = vec2(v_uv.x, 1.0 - v_uv.y);
        float ff_x = ff_uv.x * u_size.x;
        float ff_y = (1.0 - ff_uv.y) * u_size.y;
        float dx = (ff_x - u_size.x * 0.5) / (u_size.x * 0.5);
        float dy = (ff_y - u_size.y * 0.5) / (u_size.y * 0.5);
        float r2 = dx * dx + dy * dy;
        vec2 shift = vec2(dx, -dy) * (r2 * u_ca * 1.4) * texel;
        col.r = texture(u_tex, clamp(base_uv - shift, 0.0, 1.0)).r;
        col.b = texture(u_tex, clamp(base_uv + shift, 0.0, 1.0)).b;
    }

    if (u_sharpen > 0.0 || u_cine_edges != 0) {
        const vec3 LUMA = vec3(0.2126, 0.7152, 0.0722);
        vec3 t0 = texture(u_tex, clamp(base_uv - vec2(texel.x, 0.0), 0.0, 1.0)).rgb;
        vec3 t1 = texture(u_tex, clamp(base_uv + vec2(texel.x, 0.0), 0.0, 1.0)).rgb;
        vec3 t2 = texture(u_tex, clamp(base_uv - vec2(0.0, texel.y), 0.0, 1.0)).rgb;
        vec3 t3 = texture(u_tex, clamp(base_uv + vec2(0.0, texel.y), 0.0, 1.0)).rgb;
        float l0 = dot(t0, LUMA);
        float l1 = dot(t1, LUMA);
        float l2 = dot(t2, LUMA);
        float l3 = dot(t3, LUMA);
        float lo = min(min(l0,l1), min(l2,l3));
        float hi = max(max(l0,l1), max(l2,l3));
        float aa = 0.0; // blend toward the neighbour across the edge, 0..0.5
        if (u_cine_edges != 0) {
            float lm = dot(col, LUMA);
            float top = max(hi, lm);
            float range = top - min(lo, lm);
            if (range > max(0.05, top * 0.15)) {
                // shortcut: edge axis from the 4 sharpen taps only, add corner taps if diagonals misclassify
                bool horz = abs(l2 + l3 - 2.0 * lm) >= abs(l0 + l1 - 2.0 * lm);
                float la = horz ? l2 : l0;
                float lb = horz ? l3 : l1;
                float ga = abs(la - lm);
                float gb = abs(lb - lm);
                bool neg = ga >= gb;
                vec3 tn = horz ? (neg ? t2 : t3) : (neg ? t0 : t1);
                vec2 along = horz ? vec2(texel.x, 0.0) : vec2(0.0, texel.y);
                vec2 across = (horz ? vec2(0.0, texel.y) : vec2(texel.x, 0.0)) * (neg ? -1.0 : 1.0);
                vec2 e = base_uv + across * 0.5; // bilinear tap on the pixel boundary = pair average
                float mid = 0.5 * ((neg ? la : lb) + lm);
                float gth = 0.25 * max(ga, gb);
                float dn = 0.0, dp = 0.0, en = 0.0, ep = 0.0;
                bool hit_n = false, hit_p = false;
                // walk the edge both ways (1,2,3,4,6..16 px) to find where the stair step ends
                for (int i = 0; i < 10 && !(hit_n && hit_p); i++) {
                    float s = i < 4 ? float(i + 1) : float(2 * i - 2);
                    if (!hit_n) {
                        dn = s;
                        en = dot(textureLod(u_tex, clamp(e - along * s, 0.0, 1.0), 0.0).rgb, LUMA) - mid;
                        hit_n = abs(en) >= gth;
                    }
                    if (!hit_p) {
                        dp = s;
                        ep = dot(textureLod(u_tex, clamp(e + along * s, 0.0, 1.0), 0.0).rgb, LUMA) - mid;
                        hit_p = abs(ep) >= gth;
                    }
                }
                float span = ((dn < dp ? en : ep) < 0.0) != (lm - mid < 0.0) ? 0.5 - min(dn, dp) / (dn + dp) : 0.0;
                float sub = smoothstep(0.0, 1.0, abs(0.25 * (l0 + l1 + l2 + l3) - lm) / range);
                // centre is an extremum across the edge = 1px wire or speck: leave it alone
                float ridge = (la - lm) * (lb - lm) > 0.0 ? smoothstep(0.3, 0.7, min(ga, gb) / max(ga, gb)) : 0.0;
                aa = min(max(span, sub * sub * 0.6), 0.5) * (1.0 - ridge);
                col = mix(col, tn, aa);
            }
        }
        if (u_sharpen > 0.0) {
            float gain = u_sharpen * 0.85 * (1.0 - 2.0 * aa); // don't re-harden a smoothed edge
            float lc = dot(col, LUMA);
            float delta = clamp((lc - 0.25 * (l0 + l1 + l2 + l3)) * gain, -28.0 / 255.0, 28.0 / 255.0);
            col = clamp(col + clamp(delta, min(lo-lc,0.), max(hi-lc,0.)), 0.0, 1.0);
        }
    }

    if (u_has_shock != 0) {
        float ff_x = v_uv.x * u_size.x;
        float ff_y = v_uv.y * u_size.y; // since output is top-down at readPixels (v_uv.y = 0 -> row 0)
        float dx = ff_x - u_shock_center_ff.x * u_size.x;
        float dy = ff_y - u_shock_center_ff.y * u_size.y;
        float dp = length(vec2(dx, dy));
        if (dp >= 1e-6) {
            float dn = dp / u_size.y;
            float b = exp(-pow((dn - u_shock_r) / max(u_shock_w, 1e-3), 2.0));
            if (b > 1e-4) {
                vec2 nd = vec2(dx, -dy) / dp;
                vec2 disp = nd * (u_shock_amp_px * b) * texel;
                col.r = texture(u_tex, clamp(uv - disp * (1.0 + u_shock_ca), 0.0, 1.0)).r;
                col.g = texture(u_tex, clamp(uv - disp, 0.0, 1.0)).g;
                col.b = texture(u_tex, clamp(uv - disp * (1.0 - u_shock_ca), 0.0, 1.0)).b;
            }
        }
    }

    if (u_has_flash != 0) {
        float lum = dot(col, vec3(0.2126, 0.7152, 0.0722));
        float mono = 0.0;
        if (u_flash_mode == 0) {
            mono = 1.0 - clamp((lum - 0.5) * u_flash_contrast + 0.5, 0.0, 1.0);
        } else if (u_flash_mode == 1) {
            mono = lum >= u_flash_thresh
                ? clamp((lum - u_flash_thresh) * u_flash_contrast + 0.75, 0.0, 1.0)
                : clamp(lum * 0.25 / max(u_flash_contrast, 0.5), 0.0, 1.0);
        } else {
            bool is_hero = texture(u_rt2, uv).b > 0.5;
            bool hi = u_flash_hero_invert != 0 ? is_hero : !is_hero;
            mono = hi ? 1.0 : 0.02;
        }
        vec3 target = u_flash_tint.w > 0.5 ? vec3(mono) * u_flash_tint.rgb : vec3(mono);
        col = mix(col, clamp(target, 0.0, 1.0), clamp(u_flash_strength, 0.0, 1.0));
    }

    out_rgba = vec4(col, texture(u_tex, base_uv).a);
}
"#
);

/// Cloud coverage shared by the sky march and the ground cloud shadow. Needs `GLSL_COMMON_NOISE`.
const GLSL_WEATHER_COV: &str = r#"
uniform int u_weather_rules;
uniform int u_weather_rows[8];
float weather_row(int x, int y, float t) {
    int bits = u_weather_rows[y >> 1] >> ((y & 1) * 16);
    return mix(float((bits >> x) & 1), float((bits >> ((x+1) & 15)) & 1), t);
}
float weather_cov(vec2 xz, float cov_param, float seed, float time_off) {
    vec2 p = xz + vec2(time_off * 18.0 + seed * 131.0, seed * 97.0);
    vec2 wq = p * 0.00018;
    float merged = ff_fbm(vec3(wq.x, 0.0, wq.y));
    float thresh = 0.68 - cov_param * 0.42;
    if (u_weather_rules != 0) {
        vec2 q = wq * 2.4;
        ivec2 ij = ivec2(floor(q)) & ivec2(15);
        vec2 t = smoothstep(vec2(0.0), vec2(1.0), fract(q));
        float front = mix(weather_row(ij.x, ij.y, t.x),
                          weather_row(ij.x, (ij.y+1) & 15, t.x), t.y);
        thresh += 0.13 - 0.26 * front;
    }
    // The broad field tops out at 0.55: it cannot change the result once either term reaches that.
    if (max(merged, thresh) < 0.55) {
        float wl = ff_fbm(vec3(wq.x * 0.37 + 0.71, 0.5, wq.y * 0.37 + 0.23));
        merged = max(merged, smoothstep(0.42, 0.80, wl) * 0.55);
    }
    return clamp((merged - thresh) / 0.28, 0.0, 1.0);
}
"#;

pub(crate) fn vol_sky_bake_fs() -> String {
    format!(
        r#"#version 330 core
in vec2 v_uv;
layout(location = 0) out vec4 out_sky;

{GLSL_COMMON_NOISE}

uniform sampler3D u_cloud_noise_3d;
uniform vec2 u_sky_size;
uniform int u_cloud_detail;
uniform vec3 u_sky_right, u_sky_up, u_sky_back;
uniform vec4 u_sky_frustum; // horizontal/vertical tangent, angular guard, mirrored view
bool sky_visible(vec3 ray) {{
    vec2 slope = u_sky_frustum.xy;
    float z = -dot(ray, u_sky_back);
    vec2 xy = abs(vec2(dot(ray, u_sky_right), dot(ray, u_sky_up)));
    return all(lessThanEqual(xy, slope * z + u_sky_frustum.z * (1.0 + slope)));
}}
uniform vec3 u_sun_dir;
uniform vec3 u_sun_color;
uniform vec3 u_atmo_origin;
uniform float u_sky_min_el;
uniform int u_has_clouds;
uniform vec4 u_cloud_p0; // coverage, erosion, alto, cirrus
uniform vec4 u_cloud_p1; // storm, shadow_strength, seed, time_offset

float hg_phase(float cos_t, float g) {{
    float g2 = g * g;
    float d = max((1.0-g)*(1.0-g) + 2.0*g*(1.0-cos_t), 1e-5);
    return (1.0 - g2) / (12.566370614 * d * sqrt(d));
}}

vec3 dir_haze(vec3 rd, vec3 sd, vec3 sc) {{
    vec2 h = sd.xz / max(length(sd.xz), 1e-5);
    vec2 r = rd.xz / max(length(rd.xz), 1e-5);
    float sa = clamp(dot(h, r), 0.0, 1.0);
    return mix(vec3(0.60, 0.67, 0.75), vec3(1.04, 0.935, 0.78) * sc, sa * sa * 0.92);
}}

{GLSL_WEATHER_COV}
float cloud_h_prof(float y) {{
    float h_frac = clamp((y - 1200.0) / 1400.0, 0.0, 1.0);
    return smoothstep(0.0, 0.14, h_frac) * (1.0 - smoothstep(0.35, 1.0, h_frac));
}}

// `cov` is weather_cov at p.xz; callers sharing an xz column pass it once.
float cloud_density_cov(vec3 p, float cov, float erosion, float seed, float time_off) {{
    float h_frac = clamp((p.y - 1200.0) / 1400.0, 0.0, 1.0);
    float h_prof = cloud_h_prof(p.y);
    if (h_prof <= 0.001 || cov <= 0.001) return 0.0;
    vec3 uvw = (p + vec3(time_off * 18.0 + seed * 41.0, 0.0, seed * 29.0)) * vec3(1.0 / 3200.0, 1.0 / 1800.0, 1.0 / 3200.0);
    // Height shear and vertical growth in the advected weather field.
    if (u_cloud_detail != 0) {{
        uvw += time_off * vec3((h_frac - 0.32) * 0.0015, -0.0006, h_frac * 0.0005);
    }}
    // Vary the shape of the large lobes without applying a second wind translation.
    vec3 warped = uvw;
    if (u_cloud_detail != 0) {{
        warped += (textureLod(u_cloud_noise_3d, uvw * 1.83, 0.0).gba - 0.46) * 0.063;
    }}
    vec4 n3 = textureLod(u_cloud_noise_3d, warped, 0.0);
    float base_n = n3.r;
    float det_n = n3.g * 0.625 + n3.b * 0.25 + n3.a * 0.125;
    float shape = cov * h_prof * (0.25 + base_n) + (det_n - 0.50) * 0.92;
    float dome = (base_n - 0.5) * 0.42 - (n3.g - 0.46) * 0.26;
    // RGBA8 noise lies in [0,1], so `edge` below lies in [-0.6808, 0.7992]. If even the most
    // favourable edge keeps `mass` negative the smoothstep is exactly 0: skip the three fetches.
    if (u_cloud_detail != 0
        && shape + dome - 0.27 - erosion * 0.47 + 0.84 * max(erosion * 0.80, erosion * -0.69) < 0.0) return 0.0;
    // Shape separate billows within the broad weather field, then erode their edges.
    vec3 flow = u_cloud_detail != 0 ? time_off * vec3(0.0007, -0.0012, 0.0009) : vec3(0.0);
    vec4 fine = textureLod(u_cloud_noise_3d, uvw * 4.71 + flow, 0.0);
    float detail = dot(fine.gba,vec3(0.51,0.32,0.17));
    if (u_cloud_detail != 0) {{
        // Distort smaller lobes by the larger flow. Preserve opaque cores at high coverage.
        vec3 q = uvw * 13.1 + (fine.gba - 0.5) * 0.21 + flow * 2.3;
        vec4 wisps = textureLod(u_cloud_noise_3d, q, 0.0);
        float billow = dot(wisps.gba - 0.46, vec3(0.57,0.29,0.14));
        // Break up the silhouette at a finer scale, with the same field in the light march.
        vec3 curl = (wisps.gba - 0.46) * 0.18;
        vec4 fine3 = textureLod(u_cloud_noise_3d, q * 2.73 + curl, 0.0);
        float edge = (detail - 0.46) * 0.74 + billow * 0.52 + (fine3.g - 0.46) * 0.22;
        // Coherent domes with a broad base and smaller turbulent edges.
        float mass = shape + dome + erosion * edge * 0.84 - 0.27 - erosion * 0.47;
        return smoothstep(0.0, 0.22, mass) * min(1.0, cov * h_prof * 3.0);
    }}
    float d = (shape - 0.24 - erosion * (1.0 - detail) * 0.83) * 4.0;
    return clamp(d, 0.0, 1.0);
}}

float sample_cloud_density(vec3 p, float cov_param, float erosion, float seed, float time_off) {{
    if (cloud_h_prof(p.y) <= 0.001) return 0.0;
    return cloud_density_cov(p, weather_cov(p.xz, cov_param, seed, time_off), erosion, seed, time_off);
}}

void main() {{
    float az = (gl_FragCoord.x / u_sky_size.x - 0.5) * 6.28318530718;
    float el = mix(u_sky_min_el, 1.57079632679, gl_FragCoord.y / u_sky_size.y);
    float ce = cos(el);
    vec3 rd = normalize(vec3(sin(az) * ce, sin(el), cos(az) * ce));
    // Row 0 always bakes: the backdrop clamps every ray below u_sky_min_el onto it.
    if (gl_FragCoord.y >= 1.0 && u_sky_frustum.z > 0.0 && !sky_visible(rd)
        && (u_sky_frustum.w == 0.0 || !sky_visible(rd * vec3(1,-1,1)))) discard;
    vec3 sd = normalize(u_sun_dir);
    vec3 sc = u_sun_color;
    float cloud_storm = u_cloud_p1.x;
    float storm = cloud_storm * clamp((2600.0 - u_atmo_origin.y) / 1400.0, 0.0, 1.0);
    float rayleigh = exp(-u_atmo_origin.y / 8000.0);
    float mie_density = exp(-u_atmo_origin.y / 1200.0);

    float zenith_t = pow(clamp(rd.y, 0.0, 1.0), 0.45);
    vec3 haze_col = dir_haze(rd, sd, sc);
    vec3 zenith_col = vec3(0.14 * (1.0 - storm * 0.45), 0.26 * (1.0 - storm * 0.42), 0.52 * (1.0 - storm * 0.30));
    vec3 sky = mix(haze_col * 0.85 * (0.35 * rayleigh + 0.65 * mie_density), zenith_col * rayleigh, zenith_t);
    float cos_t = clamp(dot(rd, sd), -1.0, 1.0);
    // Low sun: short wavelengths scatter out of direct light, but fill cloud shadows.
    float dusk = (1.0 - smoothstep(0.02, 0.36, sd.y)) * smoothstep(-0.18, 0.0, sd.y) * rayleigh;
    float facing = pow(max(cos_t, 0.0), 2.0);
    float band = exp(-abs(rd.y - sd.y) * 4.5);
    sky *= mix(vec3(1.0), vec3(0.29,0.46,0.72), dusk * smoothstep(0.0, 0.68, rd.y));
    sky += dusk * facing * band * sc * vec3(0.92,0.16,0.09);
    float mie = hg_phase(cos_t, 0.72) * 0.65 + hg_phase(cos_t, 0.96) * 0.35;
    sky += sc * mie * 0.75 * (1.0 - storm * 0.55) * mie_density;
    if (cos_t > 0.9992) {{
        float disc = clamp((cos_t - 0.9992) / 0.0007, 0.0, 1.0);
        sky += sc * disc * 9.0 * (1.0 - storm * 0.8);
    }}

    if (u_has_clouds != 0 && abs(rd.y) > 0.006) {{
        float cov_p = u_cloud_p0.x;
        float ero_p = u_cloud_p0.y;
        float alto_p = u_cloud_p0.z;
        float cir_p = u_cloud_p0.w;
        float seed = u_cloud_p1.z;
        float t_off = u_cloud_p1.w;

        // High cirrus wisps (9.5 km)
        if (cir_p > 0.01 && (9500.0 - u_atmo_origin.y) * rd.y > 0.0) {{
            float tc = (9500.0 - u_atmo_origin.y) / rd.y;
            vec2 cp = (u_atmo_origin.xz + rd.xz * tc) * 0.00011 + vec2(seed * 7.3 + t_off * 0.002, seed * 3.1);
            float cn = ff_fbm(vec3(cp.x * 2.4, 0.2, cp.y * 0.7));
            float ca = smoothstep(0.56 - cir_p * 0.22, 0.84, cn) * smoothstep(0.01, 0.14, abs(rd.y)) * 0.42;
            vec3 ccol = mix(haze_col, sc * 1.1, 0.55);
            sky = mix(sky, ccol, ca * (1.0 - cloud_storm * 0.5));
        }}

        // Second altocumulus deck (5.8 km)
        if (alto_p > 0.01 && (5800.0 - u_atmo_origin.y) * rd.y > 0.0) {{
            float ta = (5800.0 - u_atmo_origin.y) / rd.y;
            vec2 ap = (u_atmo_origin.xz + rd.xz * ta) * 0.00064 + vec2(seed * 19.1 + t_off * 0.004, seed * 11.7);
            float an = ff_fbm5(vec3(ap.x, 0.8, ap.y));
            float relief = 0.0;
            if (u_cloud_detail != 0) {{
                // Wind-sheared high deck. Integrate multiple heights and compare sunward density.
                vec3 base = vec3(ap.x*1.1, 0.0, ap.y*2.2);
                float depth = 0.0;
                float occlusion = 0.0;
                for (int k = 0; k < 6; k++) {{
                    float h = (float(k) + 0.5) / 6.0 - 0.5;
                    vec3 q = base + rd * (h * 0.18 / max(abs(rd.y), 0.08));
                    q.y += t_off * 0.001;
                    vec3 warp = (textureLod(u_cloud_noise_3d, q * 0.39, 0.0).gba - 0.46) * 0.09;
                    q += warp;
                    vec3 turbulence = textureLod(u_cloud_noise_3d, q * 3.3, 0.0).gba - 0.46;
                    q += turbulence * 0.12;
                    float body = an - abs(h) * 0.22 + dot(turbulence,vec3(0.24,0.14,0.07));
                    float d = smoothstep(0.48,0.72,body + (textureLod(u_cloud_noise_3d,q,0.0).r-0.5)*0.49);
                    float shade = textureLod(u_cloud_noise_3d,q+sd*0.055,0.0).r;
                    depth += d;
                    occlusion += d * shade;
                }}
                an = mix(an,0.36 + depth * 0.068,0.75);
                relief = clamp((0.54 - occlusion / max(depth,0.01))*1.3, -0.26, 0.26);
            }}
            float aa = smoothstep(0.57 - alto_p * 0.28, 0.78, an) * smoothstep(0.01, 0.16, abs(rd.y)) * 0.58;
            vec3 acol = mix(vec3(0.24, 0.28, 0.36) * (1.0 - cloud_storm * 0.4), sc * 0.95, 0.45 + 0.4 * hg_phase(cos_t, 0.65));
            sky = mix(sky, acol * (1.0 + relief) * mix(vec3(1.0),vec3(1.8,0.92,0.65),dusk), aa);
        }}

        // Main raymarched volumetric cumulus (1.2 km .. 2.6 km)
        if (cov_p > 0.01) {{
            float a0 = (1200.0 - u_atmo_origin.y) / rd.y;
            float a1 = (2600.0 - u_atmo_origin.y) / rd.y;
            float t0 = max(min(a0, a1), 0.0);
            float t1 = max(t0, min(max(a0, a1), 28000.0));
            int STEPS = u_cloud_detail != 0 ? 64 : 28;
            float dt = (t1 - t0) / float(STEPS);
            float ign = fract(52.9829189 * fract(0.06711056 * gl_FragCoord.x + 0.00583715 * gl_FragCoord.y));
            vec3 acc = vec3(0.0);
            float trans = 1.0;
            // t1 == t0: the ray never enters the slab, every sample sits at the eye outside it.
            for (int i = 0; i < STEPS && t1 > t0; i++) {{
                if (trans < 0.02) break;
                float t = t0 + (float(i) + mix(0.5,ign,u_cloud_detail != 0 ? 0.055 : 0.24)) * dt;
                vec3 p = u_atmo_origin + rd * t;
                // Coverage depends on xz only; the openSky probe straight above p reuses it.
                float cov_here = cloud_h_prof(p.y) > 0.001 ? weather_cov(p.xz, cov_p, seed, t_off) : 0.0;
                float d = cloud_density_cov(p, cov_here, ero_p, seed, t_off);
                if (d > 0.002) {{
                    float tau = 0.0;
                    for (int ls = 1; ls <= 4; ls++) {{
                        // Cubic spacing resolves close folds and reaches deeper into the cloud.
                        float lt = u_cloud_detail != 0 ? float(ls*ls*ls)*25.0 : float(ls*ls)*65.0;
                        float segment = u_cloud_detail != 0 ? float(3*ls*ls - 3*ls + 1)*25.0 : float(2*ls-1)*65.0;
                        tau += sample_cloud_density(p + sd * lt, cov_p, ero_p, seed, t_off) * segment * 0.006;
                    }}
                    float h_in = clamp((p.y - 1200.0) / 1400.0, 0.0, 1.0);
                    vec3 amb = mix(vec3(0.30, 0.34, 0.42), vec3(0.84, 0.88, 0.95), h_in) * (1.0 - cloud_storm * 0.45);
                    amb *= mix(vec3(1.0), vec3(0.38,0.43,0.76), dusk);
                    vec3 light;
                    if (u_cloud_detail != 0) {{
                        // The optically thick underside sees mostly skylight. Sunlit folds retain warm highlights.
                        float wrap = pow(max(cos_t, 0.0), 6.0);
                        // Multi-order scattering from the same optical depth: each order is dimmer,
                        // penetrates deeper and loses phase anisotropy, so shadows grade softly.
                        float lobe = 0.62 + 0.95 * wrap;
                        float iso = 0.80 + 0.30 * h_in;
                        float ms = 0.0, oa = 1.0, ob = 1.32, oc = 1.0;
                        for (int k = 0; k < 3; k++) {{
                            ms += oa * exp(-tau * ob) * mix(iso, lobe, oc);
                            oa *= 0.45; ob *= 0.36; oc *= 0.4;
                        }}
                        // Powder: thin sunlit edges lack in-scattered light when seen away from the sun.
                        float powder = 1.0 - 0.25 * exp(-tau * 2.0) * (1.0 - wrap);
                        float openSky = 1.0 - cloud_density_cov(p + vec3(0, 95, 0), cov_here, ero_p, seed, t_off);
                        float openness = mix(0.17, 0.76, smoothstep(0.0, 0.85, h_in)) + openSky * 0.32;
                        vec3 fill = amb * (0.22 + 0.8 * openness) + haze_col * (0.045 * (1.0 - h_in));
                        vec3 beam = sc * mix(vec3(1.0),vec3(1.56,1.00,0.56),dusk);
                        float scatter = ms * powder;
                        light = fill + beam * scatter * (1.0 - cloud_storm * 0.48);
                        // Aerial perspective along the actual eye-to-sample path, excluding the sun disk.
                        float air = 1.0 - exp(-t * (0.000026 * rayleigh + 0.000035 * mie_density));
                        light = mix(light, mix(zenith_col, haze_col, 1.0 - zenith_t), air);
                    }} else {{
                        float ms = 0.0, a = 1.0, b = 1.0, c = 1.0;
                        for (int k = 0; k < 4; k++) {{
                            float ph = mix(hg_phase(cos_t, 0.62 * c), hg_phase(cos_t, -0.22 * c), 0.42) + 0.025 * hg_phase(cos_t, 0.86 * c);
                            ms += a * exp(-tau * b) * (0.55 + 0.45 * ph);
                            a *= 0.52; b *= 0.38; c *= 0.55;
                        }}
                        ms /= 2.05;
                        float powder = 0.48 + 0.52 * (1.0 - exp(-d * 4.5));
                        vec3 direct = sc * mix(vec3(1.0), vec3(1.74,0.98,0.46), dusk);
                        float rim = facing * exp(-tau * 1.8);
                        light = direct * (1.8 * ms * powder + rim * dusk) * (1.0 - cloud_storm * 0.42) + amb * 0.36;
                    }}
                    float step_ext = exp(-d * dt * (u_cloud_detail != 0 ? 0.0065 : 0.005));
                    acc += trans * light * (1.0 - step_ext);
                    trans *= step_ext;
                }}
            }}
            float hor_fade = smoothstep(0.006, 0.11, abs(rd.y));
            vec3 cloud_sky = mix(sky, acc + sky * trans, hor_fade);
            sky = mix(sky, cloud_sky, u_cloud_detail != 0 ? 1.0 : 0.96);
        }}
    }}

    float peak = max(sky.r, max(sky.g, sky.b));
    if (peak > 14.0) sky *= 14.0 / peak;
    out_sky = vec4(sky, 1.0);
}}
"#
    )
}

pub(crate) fn atmosphere_fs() -> String {
    format!(
        r#"#version 330 core
in vec2 v_uv;
layout(location = 0) out vec4 out_hdr;

{GLSL_COMMON_NOISE}
{GLSL_LIGHTING}

uniform sampler2D u_hdr;
uniform sampler2D u_rt1;
uniform sampler2D u_rt5;
uniform vec2 u_size;
uniform vec3 u_sun_dir;
uniform vec3 u_sun_color;
uniform vec4 u_atmo_p0; // haze_density, height_fog_density, height_fog_falloff, height_fog_base_y
uniform vec4 u_atmo_p1; // volumetric_scatter, cloud_cov, shadow_strength, seed
uniform float u_cloud_time;
uniform float u_atmo_altitude;
uniform float u_atmo_offset;
uniform vec3 u_atmo_density_terms;
uniform vec4 u_atmo_af; // aerial fog near_start, far_end, density, height_falloff; all 0 = off

float hg_a(float cos_t, float g) {{
    float g2 = g * g;
    float d = max(1.0 + g2 - 2.0 * g * cos_t, 0.01);
    return (1.0 - g2) / (12.566370614 * d * sqrt(d));
}}

float mean_density_a(float a, float b, float scale) {{
    float delta = abs(b - a) / scale;
    if (delta < 0.01) return exp(-(a + b) * 0.5 / scale);
    return exp(-min(a, b) / scale) * (1.0 - exp(-delta)) / delta;
}}

// Mean height-fog density between two heights above the fog base; constant below the base.
float mean_height_fog_a(float a, float b, float falloff) {{
    float lo = min(a, b), hi = max(a, b);
    float below = clamp(-lo / max(hi - lo, 1e-5), 0.0, 1.0);
    return below + (1.0 - below) * mean_density_a(max(lo, 0.0), max(hi, 0.0), 1.0 / max(falloff, 1e-6));
}}

vec3 dir_haze_a(vec3 rd, vec3 sd, vec3 sc) {{
    vec2 h = sd.xz / max(length(sd.xz), 1e-5);
    vec2 r = rd.xz / max(length(rd.xz), 1e-5);
    float sa = clamp(dot(h, r), 0.0, 1.0);
    return mix(vec3(0.60, 0.67, 0.75), vec3(1.04, 0.935, 0.78) * sc, sa * sa * 0.92);
}}

{GLSL_WEATHER_COV}
float cloud_shadow_2d(vec2 xz, vec3 sd, float cov_param, float sh_str, float seed, float t_off) {{
    if (sh_str <= 0.0 || cov_param <= 0.01) return 1.0;
    float sy = max(sd.y, 0.08);
    float cov = weather_cov(xz + sd.xz * (1400.0 / sy), cov_param, seed, t_off);
    return clamp(1.0 - cov * sh_str, 0.15, 1.0);
}}

void main() {{
    ivec2 px = ivec2(gl_FragCoord.xy);
    vec4 c0 = texelFetch(u_hdr, px, 0);
    float iz = abs(texelFetch(u_rt1, px, 0).w);
    if (iz <= 0.0) {{
        out_hdr = c0;
        return;
    }}
    float d = 1.0 / iz;
    vec2 half_sz = u_size * 0.5;
    float sx = gl_FragCoord.x - half_sz.x;
    float sy = gl_FragCoord.y - half_sz.y;
    vec3 wp, rd;
    if (u_view_ortho != 0) {{
        wp = u_view_eye + u_view_right * (sx / u_view_focal) + u_view_up * (sy / u_view_focal) - u_view_back * d;
        rd = normalize(-u_view_back);
    }} else {{
        vec3 ray = u_view_right * (sx / u_view_focal) + u_view_up * (sy / u_view_focal) - u_view_back;
        wp = u_view_eye + ray * d;
        rd = normalize(ray);
    }}
    vec3 sd = normalize(u_sun_dir);
    vec3 sc = u_sun_color;
    vec3 wp_abs = wp + u_render_origin;
    float c_shad = wp_abs.y + u_atmo_offset >= 2600.0 ? 1.0 : cloud_shadow_2d(wp_abs.xz, sd, u_atmo_p1.y, u_atmo_p1.z, u_atmo_p1.w, u_cloud_time);
    vec3 em = texelFetch(u_rt5, px, 0).rgb;
    vec3 col = max(c0.rgb - em, vec3(0.0)) * c_shad + em;

    float end_altitude = max(wp_abs.y + u_atmo_offset, 0.0);
    float dh = end_altitude - u_atmo_altitude;
    float density = abs(dh) < 12.0 ? u_atmo_density_terms.x + dh * (-u_atmo_density_terms.y + dh * u_atmo_density_terms.z) : 0.35 * mean_density_a(u_atmo_altitude, end_altitude, 8000.0) + 0.65 * mean_density_a(u_atmo_altitude, end_altitude, 1200.0);
    vec3 ro = u_view_ortho != 0 ? wp + u_view_back * d : u_view_eye;
    float fog_y = u_atmo_offset - u_atmo_p0.w;
    float h_den = u_atmo_p0.y * mean_height_fog_a(ro.y + u_render_origin.y + fog_y, wp_abs.y + fog_y, u_atmo_p0.z);
    // Rayleigh extinction follows wavelength^-4 relative to green, so haze_density stays the green value.
    float rayleigh = 0.35 * mean_density_a(u_atmo_altitude, end_altitude, 8000.0);
    vec3 optical = clamp((u_atmo_p0.x * (density + rayleigh * vec3(-0.57, 0.0, 1.44)) + h_den) * d, 0.0, 8.0);
    // Aerial fog hides its own share; only the haze beyond it is added, so the denser of the two wins.
    float af_t = 1.0;
    if (u_atmo_af.y > u_atmo_af.x) {{
        float u = clamp((d - u_atmo_af.x) / (u_atmo_af.y - u_atmo_af.x), 0.0, 1.0);
        float share = u_atmo_af.z > 0.0 ? (1.0 - exp(-u * u_atmo_af.z)) / (1.0 - exp(-u_atmo_af.z)) : u;
        float v = clamp((gl_FragCoord.y - 1.0) / u_size.y, 0.0, 1.0);
        af_t = 1.0 - clamp(share * exp(-v * max(u_atmo_af.w, 0.0)), 0.0, 1.0);
    }}
    vec3 fog_t = 1.0 - min(exp(-optical) / max(af_t, 1e-4), vec3(1.0));
    vec3 haze_col = dir_haze_a(rd, sd, sc);
    float cos_t = clamp(dot(rd, sd), -1.0, 1.0);

    float vol = u_atmo_p1.x * fog_t.g;
    vec3 in_scat = vec3(0.0);
    if (vol > 0.0) {{
        float ign = fract(52.9829189 * fract(0.06711056 * float(px.x) + 0.00583715 * (u_size.y - 1.0 - float(px.y))));
        float opacity = 1.0 - exp(-optical.g);
        float vis_acc = 0.0;
        const int VSTEPS = 12;
        for (int s = 0; s < VSTEPS; s++) {{
            // Equal steps of scattered light over the whole path.
            float xi = (float(s) + ign) / float(VSTEPS);
            vec3 sp = mix(ro, wp, min(-log(1.0 - xi * opacity) / optical.g, 1.0));
            vis_acc += dir_shadow_vis(sp, vec3(0.0, 1.0, 0.0));
        }}
        float avg_vis = vis_acc / float(VSTEPS);
        float ph = 0.25 + 0.75 * hg_a(cos_t, 0.65);
        in_scat = sc * (vol * avg_vis * ph * 0.25);
    }}

    col = mix(col, haze_col, fog_t) + in_scat;
    float pk = max(col.r, max(col.g, col.b));
    if (pk > 14.0) col *= 14.0 / pk;
    out_hdr = vec4(col, c0.a);
}}
"#
    )
}

pub(crate) const AOV_PACK_FS: &str = r#"#version 330 core
in vec2 v_uv;
layout(location = 0) out vec4 out_rgba;

uniform sampler2D u_rt0;
uniform sampler2D u_rt1;
uniform sampler2D u_rt4;
uniform int u_mode; // 0 = alpha (RT0.a), 1 = depth, 2 = normal, 3 = mask
uniform vec2 u_range;

void main() {
    vec2 uv = vec2(v_uv.x, 1.0 - v_uv.y);
    if (u_mode == 0) {
        float a = clamp(texture(u_rt0, uv).a, 0.0, 1.0);
        out_rgba = vec4(a, a, a, 1.0);
    } else if (u_mode == 1) {
        float iz = abs(texture(u_rt1, uv).w);
        float d_val = 0.0;
        if (iz > 0.0) {
            float d = 1.0 / iz;
            d_val = clamp((u_range.y - d) / max(u_range.y - u_range.x, 1e-6), 0.0, 1.0);
        }
        out_rgba = vec4(d_val, d_val, d_val, 1.0);
    } else if (u_mode == 2) {
        vec4 r1 = texture(u_rt1, uv);
        if (abs(r1.w) <= 0.0) {
            out_rgba = vec4(0.0, 0.0, 0.0, 1.0);
        } else {
            out_rgba = vec4(clamp(r1.xyz * 0.5 + 0.5, 0.0, 1.0), 1.0);
        }
    } else {
        vec3 m = texture(u_rt4, uv).rgb;
        out_rgba = vec4(m, 1.0);
    }
}
"#;

pub(crate) const FLUID_VS: &str = r#"#version 330 core
layout(location = 0) in vec3 a_pos;
layout(location = 1) in vec2 a_uv;

uniform vec3 u_view_eye;
uniform vec3 u_view_right;
uniform vec3 u_view_up;
uniform vec3 u_view_back;
uniform float u_view_focal;
uniform vec2 u_view_size;
uniform int u_view_ortho;

uniform int u_volume;
out vec3 v_world_pos;
out vec2 v_uv;
out float v_cam_z;

void main() {
    if (u_volume != 0) {
        vec2 corner = vec2((gl_VertexID << 1) & 2, gl_VertexID & 2);
        gl_Position = vec4(2.0 * corner - 1.0, 0.0, 1.0);
        v_world_pos = vec3(0.0);
        v_cam_z = 1.0;
        v_uv = corner;
        return;
    }
    v_world_pos = a_pos;
    v_uv = a_uv;
    vec3 d = a_pos - u_view_eye;
    float cx = dot(d, u_view_right);
    float cy = dot(d, u_view_up);
    float cz = -dot(d, u_view_back);
    v_cam_z = cz;
    float w = u_view_ortho != 0 ? 1.0 : cz;
    gl_Position = vec4((cx * u_view_focal) / (u_view_size.x * 0.5), (cy * u_view_focal) / (u_view_size.y * 0.5), 0.0, w);
}
"#;

pub(crate) fn fluid_fs() -> String {
    r#"#version 330 core
in vec3 v_world_pos;
in vec2 v_uv;
in float v_cam_z;

layout(location = 0) out vec4 out_rt0;

uniform sampler2D u_scene_rt1;
uniform sampler2D u_scene_rt2;
uniform sampler2D u_gas_tex;

uniform vec3 u_view_eye;
uniform vec3 u_view_right;
uniform vec3 u_view_up;
uniform vec3 u_view_back;
uniform float u_view_focal;
uniform vec2 u_view_size;
uniform int u_view_ortho;

uniform vec3 u_ink_color;
uniform vec3 u_wash_steps;
uniform float u_opacity;
uniform vec2 u_standing_clear;
uniform float u_floor_y; // relative to u_render_origin, like v_world_pos
uniform int u_cover_pass;
uniform vec3 u_render_origin;

float fl_hash2(vec2 p) {
    return fract(sin(dot(p, vec2(12.9898, 78.233))) * 43758.5453);
}

float fl_noise2(vec2 p) {
    vec2 k = floor(p);
    vec2 f = p - k;
    vec2 u = f * f * (3.0 - 2.0 * f);
    float a = fl_hash2(k);
    float b = fl_hash2(k + vec2(1.0, 0.0));
    float c = fl_hash2(k + vec2(0.0, 1.0));
    float d = fl_hash2(k + vec2(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

float fl_smoothstep(float e0, float e1, float x) {
    float span = max(e1 - e0, 1e-9);
    float t = clamp((x - e0) / span, 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

uniform int u_volume;
uniform vec3 u_gas_min, u_gas_max, u_gas_dir, u_gas_ambient, u_gas_key;
uniform vec2 u_window, u_column;
uniform vec4 u_band_centres;

// RG stores column mass and its first vertical moment. Interpolate both
// before dividing to keep the plume centred along sparse boundaries.
float column_density(vec3 p) {
    vec4 bands = textureLod(u_gas_tex, p.xz / u_column.x, 0.0);
    if (u_band_centres.w > 0.0) {
        vec4 centres = u_band_centres;
        // Resolve the closely spaced floor bands more finely. Normalize each
        // Gaussian separately so sharpening the vertical profile adds no mass.
        vec4 invWidth = vec4(2.05, 1.62, 1.08, 1.0) / u_column.y;
        vec4 z = (p.y - centres) * invWidth;
        vec4 profile = exp(-0.5*z*z);
        vec2 mirror = (p.y + centres.xy) * invWidth.xy;
        profile.xy += exp(-0.5*mirror*mirror);
        return dot(bands, profile * invWidth)*0.39894228;
    }
    vec2 q = bands.rg;
    float h = q.y / max(q.x, 1e-12);
    float z = (p.y - h) / u_column.y;
    // Fold the Gaussian below the floor back into the domain.
    float reflected = (p.y + h) / u_column.y;
    return q.x * (exp(-0.5*z*z) + exp(-0.5*reflected*reflected))
         * (0.39894228 / u_column.y);
}

vec4 gas_volume() {
    vec2 xy = (gl_FragCoord.xy - 0.5*u_view_size) / u_view_focal;
    vec3 offset = xy.x*u_view_right + xy.y*u_view_up;
    vec3 ro = u_view_eye - vec3(u_window.x, u_floor_y, u_window.y);
    vec3 d = -u_view_back;
    if (u_view_ortho != 0) ro += offset;
    else d += offset;
    float depth = abs(texelFetch(u_scene_rt1, ivec2(gl_FragCoord.xy), 0).w);
    float stop = length(d) / max(depth, 1e-12);
    d = normalize(d);
    vec3 inv = mix(vec3(-1.0), vec3(1.0), greaterThanEqual(d,vec3(0.0)))
             / max(abs(d), vec3(1e-9));
    vec3 a = (u_gas_min - ro)*inv, b = (u_gas_max - ro)*inv;
    vec3 lo = min(a,b), hi = max(a,b);
    float start = max(0.0, max(lo.x,max(lo.y,lo.z)));
    float end = min(stop, min(hi.x,min(hi.y,hi.z)));
    if (end <= start) discard;
    float sigma = u_column.y;
    float dt = max(0.55*sigma, (min(hi.x,min(hi.y,hi.z))-start)/40.0);
    vec3 L = u_gas_dir / max(length(u_gas_dir),1e-6);
    float phase = 0.84 / pow(max(0.36, 1.16 - 0.8*dot(d,L)),1.5);
    float T = 1.0;
    vec3 light = vec3(0.0);
    for (int i=0; i<40; ++i) {
        float t = start + float(i)*dt;
        if (t >= end || T < 0.004) break;
        float ds = min(dt,end-t);
        vec3 p = ro + (t + 0.5*ds)*d;
        float rho = column_density(p);
        if (rho <= 0.0) continue;
        float alpha = 1.0-exp(-rho*ds*u_opacity);
        if (u_cover_pass == 0) {
            // Short light ray follows actual advected density, without screen noise.
            float shadow = column_density(p + sigma*L);
            float optical = sigma*u_opacity*(0.5*rho + shadow);
            float beam = exp(-optical);
            // Short-range diffuse return follows the actual shadow field.
            vec3 bounce = (1.0-beam)*0.15*u_gas_key;
            light += T*alpha*(u_gas_ambient + bounce + u_gas_key*phase*beam);
        }
        T *= 1.0-alpha;
    }
    if (T >= 1.0) discard;
    return vec4(u_ink_color*light, 1.0-T);
}

void main() {
    if (u_volume != 0) {
        out_rt0 = gas_volume();
        return;
    }
    if (v_cam_z < 0.001) discard;
    float iz = 1.0 / v_cam_z;
    ivec2 px = ivec2(gl_FragCoord.xy);
    float opaque = abs(texelFetch(u_scene_rt1, px, 0).w);
    if (iz <= opaque) discard;

    float gas_r = max(texture(u_gas_tex, v_uv).r, 0.0);
    float tooth = 0.8 + 0.4 * fl_noise2((v_world_pos.xz + u_render_origin.xz) * 24.0);
    float d = gas_r * tooth;
    float d0 = fl_smoothstep(0.03, 0.30, d);
    float d1 = fl_smoothstep(0.22, 0.38, d);
    float d2 = fl_smoothstep(0.46, 0.60, d);
    float wash = clamp(u_wash_steps.x * d0 + u_wash_steps.y * d1 + u_wash_steps.z * d2, 0.0, 1.0);

    float clear = 1.0;
    if (opaque > 0.0) {
        float sd = 1.0 / opaque;
        float sx = (gl_FragCoord.x - u_view_size.x * 0.5) / u_view_focal;
        float sy = (gl_FragCoord.y - u_view_size.y * 0.5) / u_view_focal;
        vec3 axis = u_view_right * sx + u_view_up * sy;
        vec3 wp = u_view_ortho != 0
            ? (u_view_eye + axis - u_view_back * sd)
            : (u_view_eye + (axis - u_view_back) * sd);
        float lo = u_floor_y + u_standing_clear.x;
        float hi = u_floor_y + u_standing_clear.y;
        if (hi > lo) {
            clear = 1.0 - fl_smoothstep(lo, hi, wp.y);
        }
    }

    float a = clamp(wash * u_opacity * clear, 0.0, 1.0);
    if (a <= 1e-6) discard;

    if (u_cover_pass != 0) {
        out_rt0 = vec4(0.0, 0.0, 0.0, a);
        return;
    }

    out_rt0 = vec4(u_ink_color * a, a);
}
"#
    .to_string()
}

/// Declarations placed before a custom_shader file; `tool shader-prelude` prints this text.
pub(crate) const CUSTOM_FS_PRELUDE: &str = r#"#version 330 core
// custom_shader prelude: the engine appends the opt-in groups (below) your file uses, then one uniform line per custom_shader.uniforms key your file does not declare, then your file, then main().
// Your file must not redeclare a name declared here or define main(); it may declare a custom_shader.uniforms key itself only as a uniform of the key's type (number float, 2-4 numbers vec2-vec4).
// Define vec4 shade_custom(): rgb = final linear colour (no engine lighting is applied; the colour target is float, not clamped), a = coverage.
// main() multiplies a by u_mat_opacity and clamps it to 0..1; it writes out_rt0..out_rt5, so do not write them yourself.
// Pass choice is per mesh: the blend pass if blend is alpha or add, the glTF alphaMode is BLEND, an erosion map is set, or material_keys opacity is below 1; otherwise the opaque pass.
// Opaque pass: depth test keeps the nearer fragment (GREATER with result.depth_mode reversed_z, LESS with standard_infinite), depth write = depth_write (default true for opaque); all six targets are written with alpha 1 and a is ignored, so call discard yourself for cutouts.
// Blend pass: drawn after all opaque geometry, meshes sorted far to near (per mesh, not per triangle); depth test nearer-or-equal (GEQUAL with reversed_z, LEQUAL with standard_infinite) against the opaque depth; depth write = depth_write (default false for alpha and add).
// The blend pass writes out_rt0 only (no normal, mask, outline or emitter data) and discards fragments with a <= 1e-4.
// Alpha is straight, not premultiplied: return unpremultiplied rgb. alpha: dst.rgb = rgb*a + dst.rgb*(1-a), dst.a = a + dst.a*(1-a). add: dst.rgb += rgb*a, dst.a unchanged.
// A blend opaque mesh that lands in the blend pass uses the alpha equation. Back faces are culled unless double_sided is true, or double_sided is absent and the glTF material is doubleSided. depth_test false (default true) passes every fragment in either pass; depth_write still applies. Meshes of instances[] never run custom_shader: adjusted gets field instances.<i>, why custom_shader_not_drawn_on_instances.
// Opaque pass out_rt2: r = roughness 0.85, g = F0 0.04 (read by SSR and SSGI) unless your file uses the opt-in rt2 group.
// Opt-in groups: a group is compiled in when your file uses one of its names without declaring that name (custom_shader.uniforms keys count as declared); then your file must not redeclare a group name, except as a function overload with other parameter types. A file that uses no group name compiles to the same program as without groups.
// Opt-in rt1: assign vec3 ff_out_normal in shade_custom() the same world-space normal passed to ff_lit. Opaque only. The engine normalizes it, faces it toward the eye and converts it to view space for the normal pass, SSR, SSAO and SSGI. Zero or unset keeps the mesh normal.
// Opt-in rt2: float ff_out_rough = 0.85; float ff_out_f0 = 0.04; globals shade_custom() may assign; in the opaque pass main() writes clamp(ff_out_rough, 0, 1) to out_rt2.r and clamp(ff_out_f0, 0, 1) to out_rt2.g (built-in materials write their roughness and metal-weighted scalar F0 there).
// Opt-in lighting: the lighting source the built-in meshes compile, bound per draw in both passes; positions are in v_world_pos space (world minus u_render_origin), directions in world space, unit length.
// vec3 ff_lit(vec3 albedo, float rough, float metal, vec3 n): built-in surface shading at v_world_pos (shade_surface, NPR off): key light times dir_shadow_vis, 2 fill lights, ambient, ff_env reflection, each local light times local_shadow_vis; n is normalized and turned to face the camera; ao 1, emission 0, dielectric F0 0.04, sheen 0; linear rgb in the units of shade_custom() rgb.
// float dir_shadow_vis(vec3 p, vec3 n): key light shadow visibility 0..1 at p (9 taps, offset along n); 1 outside the shadow map and when film shadows are off.
// float local_shadow_vis(int li, vec3 p, vec3 n): shadow visibility 0..1 of local light li at p; 1 when li has no shadow layers (cast_shadows false, intensity 0, film pbr off, or MAX_SHADOW_LAYERS full: a spot light with cos outer angle >= 0.35 takes 1 layer, other lights 6, given in light order).
// vec3 ff_env(vec3 dir, float rough): environment radiance along world direction dir (equirect map, mip level clamp(rough, 0, 1) * u_env_max_lod); 0 when u_has_env == 0 (film pbr off).
// vec3 shade_surface(vec3 p, vec3 n, vec3 eye, vec3 base, float rough, float metal, float ao, vec3 emit, float diel, float sheen, int npr_ramp, float npr_bands, float npr_param1, vec3 npr_tint, float rim_str, float rim_pow, vec3 rim_col, float rim_back, float sss_wrap, vec3 sss_col, float visibility, float glint_cap): the whole built-in surface model; eye = unit vector toward the camera, n unit and facing eye, diel = dielectric F0, npr_ramp 0 none, 1 cel, 2 ink wash; visibility = key light shadow; glint_cap 0 = off.
// Key and fill lights: vec3 u_lights_dir[3] (unit, toward the light; [0] is the key), vec3 u_lights_color[3] (linear), float u_lights_intensity[3], vec3 u_lights_ambient (linear), float u_pbr_ambient_base, float u_exposure, int u_shading_toon, int u_lighting_dramatic.
// Local lights (#define MAX_LOCAL_LIGHTS 32; lights past the first 32 are not passed): int u_num_local; for li < u_num_local: vec4 u_ll_pos_range[li] = (position, range), vec4 u_ll_color_int[li] = (linear colour, intensity), vec4 u_ll_dir_inner[li] = (spot direction, cos inner angle), vec4 u_ll_axis_len[li] = (tube axis, tube length; 0 = point), vec4 u_ll_shadow_outer[li] = (cos outer angle, -2 without a cone; first shadow layer, -1 none; 1 = 6 cube layers, 0 = 1 layer; layer size / array size).
// Shadow maps and environment: sampler2D u_dir_shadow_tex, int u_has_dir_shadow, vec3 u_ds_axis_r, u_ds_axis_u, u_ds_axis_k, u_ds_lo, vec2 u_ds_scale, u_ds_size_span, float u_ds_texel; sampler2DArray u_local_shadow_tex, vec4 u_ls_right_tan[32], u_ls_up_focal[32], u_ls_fwd_near[32], u_ls_origin_range[32] (#define MAX_SHADOW_LAYERS 32); sampler2D u_env_tex, int u_has_env, float u_env_max_lod.
// Also in the lighting group: float persp_shadow_vis(int layer, vec3 p, vec3 n, float uv_scale), float ff_noise(vec3 p) (value noise 0..1), vec4 ff_noise_grad(vec3 p) (value, gradient), float ff_fbm(vec3 p) and float ff_fbm5(vec3 p) (3 and 5 octaves, 0..1), vec4 ff_fbm_grad(vec3 p), vec4 ff_fbm5_grad(vec3 p), float ff_ridged(vec3 p), vec4 ff_ridged_grad(vec3 p), float ff_ridged_fbm(vec3 p), vec4 ff_ridged_fbm_grad(vec3 p), vec3 ff_warp(vec3 p) (-0.5..0.5 per axis), float ff_vnoise2(float x, float y, uint seed), float ff_hash_u(uint x, uint y, uint z), float ff_cell_hash(int x, int y, int z), float smoothstep_deriv_ff(float e0, float e1, float x).
// The scene depth is not readable in the opaque pass (it is the target being drawn); the post passes (fog, AO, SSR, SSGI and the rest) run after both passes on the targets main() wrote.
in vec3 v_world_pos; // world space position minus u_render_origin, in world units (the units of job positions), interpolated
in vec3 v_world_norm; // world space normal, unit per vertex but interpolated: normalize before use; not flipped on back faces (check gl_FrontFacing)
in vec3 v_view_norm; // the same normal in camera axes (x = u_view_right, y = u_view_up, z = u_view_back, +z faces the camera): normalize before use
in vec2 v_uv0; // mesh TEXCOORD_0 as stored, (0,0) if absent, not clamped; u_uv_scale and u_uv_offset are not applied
in vec2 v_uv1; // mesh TEXCOORD_1, same rules as v_uv0
in vec4 v_color; // vertex COLOR_0 RGBA as stored, (1,1,1,1) if the mesh has none
in float v_cam_z; // depth in front of the camera along -u_view_back, world units, minus u_depth_bias_m
in vec4 v_crown_info; // always vec4(0) for custom_shader (foliage instancing only)

layout(location = 0) out vec4 out_rt0;
layout(location = 1) out vec4 out_rt1;
layout(location = 2) out vec4 out_rt2;
layout(location = 3) out vec4 out_rt3;
layout(location = 4) out vec4 out_rt4;
layout(location = 5) out vec4 out_rt5;

uniform float u_time; // seconds: u_frame / fps (output time); with time_scale_keys, the speed-ramped clock that VFX use; hitstops alone do not pause it
uniform int u_frame; // absolute output frame number (not reset to 0 at the first rendered frame)
uniform vec3 u_view_eye; // camera position minus u_render_origin, world units
uniform vec3 u_render_origin; // world space, world units: (0,0,0) while the camera is within 2048 of the world origin on every axis, else the camera position rounded to a 4096 grid per axis; add it to v_world_pos for world-anchored patterns
uniform vec3 u_view_right; // camera x axis, world space, unit length
uniform vec3 u_view_up; // camera y axis, world space, unit length
uniform vec3 u_view_back; // camera z axis, world space, unit length, pointing toward the camera (view direction = -u_view_back)
uniform float u_view_focal; // in u_view_size pixels: perspective, pixels per unit of x over depth; ortho, pixels per world unit
uniform vec2 u_view_size; // render target size in pixels including supersampling (not the output resolution); gl_FragCoord.xy / u_view_size is 0..1
uniform int u_view_ortho; // 1 = orthographic, 0 = perspective
uniform vec2 u_view_range; // (near, far) depth span of the shot along the view axis, world units
uniform float u_view_near; // near clip distance of the projection, world units (there is no far clip plane)
uniform float u_depth_bias_m; // this material's depth_bias_m, world units, already subtracted from v_cam_z
uniform float u_glint_cap; // not set for custom_shader: always 0

uniform float u_mat_opacity; // material_keys opacity 0..1 (1 unless keyed); main() multiplies your alpha by it
uniform vec2 u_uv_offset; // material_keys UV offset, default (0,0); built-in materials sample at uv * u_uv_scale + u_uv_offset
uniform vec2 u_uv_scale; // material_keys UV scale, default (1,1)
uniform vec4 u_mat_color; // rgb = base colour factor (linear) this frame while material_keys or proximity_triggers drive this mesh, or a VFX mesh instance tint; w = 1 then, else all 0
uniform vec4 u_mat_emit; // rgb = emission (linear) this frame while material_keys or proximity_triggers drive this mesh; w = 1 then, else all 0
uniform sampler2D u_base_tex; // glTF baseColorTexture, RGBA8 as stored: sRGB-encoded, not decoded (decode colour yourself); REPEAT wrap
uniform int u_has_base_tex; // 1 when u_base_tex is bound
uniform sampler2D u_tex0; // custom_shader.textures slot 0, RGBA8 as stored (no sRGB decode), REPEAT wrap
uniform sampler2D u_tex1; // textures slot 1, same rules as u_tex0
uniform sampler2D u_tex2; // textures slot 2, same rules as u_tex0
uniform sampler2D u_tex3; // textures slot 3, same rules as u_tex0
uniform int u_has_custom_tex[4]; // 1 for each bound u_texN slot
uniform sampler2D u_scene_rt1; // valid only when u_is_blend == 1 (another texture is bound in the opaque pass): opaque scene, xyz = view-space normal, w = 1/depth in world units (negative for emitters); read texelFetch(u_scene_rt1, ivec2(gl_FragCoord.xy), 0)
uniform int u_pbr; // 1 when film pbr is on
uniform int u_is_blend; // 1 in the blend pass, 0 in the opaque pass (pass rules above)
uniform vec3 u_mask_rgb; // engine-owned: node id colour that main() writes to the mask target
uniform float u_mask_id; // engine-owned: node id 1..65534
uniform float u_hero_mask; // 1 for the hero actor's meshes, else 0
uniform int u_is_emitter; // 1 when ao or contact shadows are on and the material emits; main() then writes your rgb as emission
"#;

/// Appended after the custom_shader file: calls the user's `vec4 shade_custom()`.
pub(crate) const CUSTOM_FS_MAIN: &str = r#"
uniform int u_planar_pass;
uniform vec4 u_planar;

void main() {
    if (u_planar_pass == 1 && v_world_pos.y <= u_planar.x + u_planar.w) discard;
    vec4 res = shade_custom();
    float a = clamp(res.a * u_mat_opacity, 0.0, 1.0);
    if (u_is_blend != 0) {
        if (a <= 1e-4) discard;
        out_rt0 = vec4(res.rgb, a);
        return;
    }
    vec3 vn = normalize(v_view_norm);
    if (dot(vn, vec3(0.0, 0.0, 1.0)) < 0.0) vn = -vn;
    float inv_z = 1.0 / max(v_cam_z, 0.001);
    out_rt0 = vec4(res.rgb, 1.0);
    out_rt1 = vec4(vn, u_is_emitter != 0 ? -inv_z : inv_z);
    out_rt2 = vec4(0.85, 0.04, u_hero_mask, 0.0);
    out_rt3 = vec4(clamp(res.rgb, 0.0, 1.0), 0.0);
    out_rt4 = vec4(u_mask_rgb, u_mask_id);
    out_rt5 = vec4(u_is_emitter != 0 ? res.rgb : vec3(0.0), 1.0);
}
"#;

/// Opaque only. Keep the original view normal when a shader assigns only on some branches.
const CUSTOM_FS_RT1_OPTIN: &str = r#"if (dot(ff_out_normal, ff_out_normal) > 1e-12) {
        vec3 n = normalize(ff_out_normal);
        vec3 eye = u_view_ortho != 0 ? u_view_back : u_view_eye - v_world_pos;
        if (dot(n, eye) < 0.0) n = -n;
        vn = vec3(dot(n, u_view_right), dot(n, u_view_up), dot(n, u_view_back));
    }
    "#;

/// Prelude "Opt-in rt2" group: its globals, and the out_rt2 line of main() it replaces.
const CUSTOM_FS_RT2: &str = "float ff_out_rough = 0.85;\nfloat ff_out_f0 = 0.04;\n";
const CUSTOM_FS_RT2_NAMES: [&str; 2] = ["ff_out_rough", "ff_out_f0"];
const CUSTOM_FS_RT2_DEFAULT: &str = "out_rt2 = vec4(0.85, 0.04, u_hero_mask, 0.0);";
const CUSTOM_FS_RT2_OPTIN: &str =
    "out_rt2 = vec4(clamp(ff_out_rough, 0.0, 1.0), clamp(ff_out_f0, 0.0, 1.0), u_hero_mask, 0.0);";

/// Prelude "Opt-in lighting" group after the engine lighting source: the built-in mesh shading of
/// mesh_fs main() for a caller-given surface.
const CUSTOM_FS_LIT: &str = r#"
vec3 ff_surface_at(vec3 p, vec3 albedo, float rough, float metal, vec3 n) {
    vec3 eye = u_view_ortho != 0 ? u_view_back : normalize(u_view_eye - p);
    vec3 nn = normalize(n);
    if (dot(nn, eye) < 0.0) nn = -nn;
    return shade_surface(
        p, nn, eye, albedo, rough, metal, 1.0, vec3(0.0), 0.04, 0.0,
        0, 0.0, 0.0, vec3(0.0), 0.0, 0.0, vec3(0.0), 0.0, 0.0, vec3(0.0),
        dir_shadow_vis(p, nn), 0.0
    );
}
"#;

pub(crate) fn screen_lighting() -> &'static str {
    static SRC: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    SRC.get_or_init(|| {
        format!(
            "{GLSL_COMMON_NOISE}{GLSL_LIGHTING}{CUSTOM_FS_LIT}{}",
            include_str!("screen/surface.glsl")
        )
    })
}

/// Source and global names of the prelude "Opt-in lighting" group: `GLSL_COMMON_NOISE` and
/// `GLSL_LIGHTING` (minus the uniforms the prelude already declares), then `CUSTOM_FS_LIT`.
fn custom_fs_lighting() -> &'static (String, Vec<String>) {
    static LIT: std::sync::OnceLock<(String, Vec<String>)> = std::sync::OnceLock::new();
    LIT.get_or_init(|| {
        let prelude = crate::shader_contract::glsl_globals(CUSTOM_FS_PRELUDE);
        let lighting: String = GLSL_LIGHTING
            .lines()
            .filter(|l| {
                !(l.starts_with("uniform ")
                    && crate::shader_contract::glsl_globals(l)
                        .iter()
                        .any(|g| prelude.iter().any(|p| p.name == g.name)))
            })
            .map(|l| format!("{l}\n"))
            .collect();
        let src = format!(
            "{GLSL_COMMON_NOISE}{lighting}{CUSTOM_FS_LIT}
vec3 ff_lit(vec3 albedo, float rough, float metal, vec3 n) {{
    return ff_surface_at(v_world_pos, albedo, rough, metal, n);
}}
"
        );
        let names = crate::shader_contract::glsl_globals(&src)
            .into_iter()
            .map(|g| g.name)
            .collect();
        (src, names)
    })
}

/// The custom_shader fragment source, the expanded line of the file's first line, and whether the
/// opt-in lighting group is in (its uniforms are bound per draw only then).
pub(crate) fn build_custom_mesh_fs(
    spec: &crate::material::CustomShaderSpec,
) -> (String, usize, bool) {
    let mut src = String::from(CUSTOM_FS_PRELUDE);
    // a key the file declares itself (same type: checked when the job was parsed) is not declared twice
    let own = crate::shader_contract::glsl_globals(&spec.source);
    let used = crate::shader_contract::glsl_identifiers(&spec.source);
    let wants = |name: &str| {
        used.contains(name)
            && !own.iter().any(|g| g.name == name)
            && !spec.uniforms.contains_key(name)
    };
    let (lit_src, lit_names) = custom_fs_lighting();
    let lit = lit_names.iter().any(|n| wants(n.as_str()));
    if lit {
        src.push_str(lit_src);
    }
    let rt1 = wants("ff_out_normal");
    if rt1 {
        src.push_str("vec3 ff_out_normal = vec3(0.0);\n");
    }
    let rt2 = CUSTOM_FS_RT2_NAMES.iter().any(|&n| wants(n));
    if rt2 {
        src.push_str(CUSTOM_FS_RT2);
    }
    for (uname, uval) in &spec.uniforms {
        if !own.iter().any(|g| g.name == *uname) {
            src.push_str(&format!("uniform {} {};\n", uval.glsl_type(), uname));
        }
    }
    src.push('\n');
    let user_start_line = src.lines().count() + 1;
    src.push_str(&spec.source);
    let main_start = src.len();
    if rt2 {
        src.push_str(&CUSTOM_FS_MAIN.replacen(CUSTOM_FS_RT2_DEFAULT, CUSTOM_FS_RT2_OPTIN, 1));
    } else {
        src.push_str(CUSTOM_FS_MAIN);
    }
    if rt1 {
        let offset = src[main_start..].find("out_rt1 =").unwrap();
        src.insert_str(main_start + offset, CUSTOM_FS_RT1_OPTIN);
    }
    (src, user_start_line, lit)
}

/// Rewrites the driver's expanded-source line refs (NVIDIA `0(57)`, Mesa/AMD `0:57(`, `0:57:`) in a
/// custom_shader compile log to lines of the user's file; refs outside it name the engine part. A log
/// with no recognized ref keeps the expanded-line anchor so the reader can still subtract.
pub(crate) fn user_glsl_lines(log: &str, user_start: usize, user_lines: usize) -> String {
    let label = |n: usize| match n.checked_sub(user_start) {
        Some(i) if i < user_lines => format!("line {}", i + 1),
        Some(_) => format!("engine main() (expanded line {n})"),
        None => format!("engine prelude (expanded line {n})"),
    };
    let mut out = String::with_capacity(log.len());
    let mut rest = log;
    while let Some(at) = rest.find("0(").into_iter().chain(rest.find("0:")).min() {
        let before_ok = at == 0 || !rest.as_bytes()[at - 1].is_ascii_alphanumeric();
        let tail = &rest[at + 2..];
        let digits = tail.bytes().take_while(u8::is_ascii_digit).count();
        let close = tail.as_bytes().get(digits).copied();
        let paren = rest.as_bytes()[at + 1] == b'(';
        let ok = before_ok
            && digits > 0
            && if paren {
                close == Some(b')')
            } else {
                matches!(close, Some(b'(' | b':'))
            };
        if !ok {
            out.push_str(&rest[..at + 2]);
            rest = &rest[at + 2..];
            continue;
        }
        out.push_str(&rest[..at]);
        out.push_str(&label(tail[..digits].parse().unwrap_or(0)));
        rest = &tail[digits + usize::from(paren)..];
    }
    out.push_str(rest);
    if out == log {
        out.push_str(&format!(
            " (your file starts at expanded line {user_start})"
        ));
    }
    out
}

pub(crate) const SHELL_SCENE_VS: &str = r#"#version 330 core
layout(location = 0) in vec3 a_pos;
layout(location = 1) in vec3 a_norm;
layout(location = 2) in vec2 a_uv0;
layout(location = 10) in vec4 a_shell_mask;
layout(location = 11) in vec3 a_rest_pos;

uniform vec3 u_view_eye;
uniform vec3 u_view_right;
uniform vec3 u_view_up;
uniform vec3 u_view_back;
uniform float u_view_focal;
uniform vec2 u_view_size;
uniform int u_view_ortho;
uniform vec2 u_view_range;
uniform float u_view_near;
uniform vec3 u_render_origin;

uniform int u_layers;
uniform float u_length;
uniform float u_curl;
uniform vec3 u_flow;
uniform vec3 u_gravity;

uniform vec3 u_pivot;
uniform vec3 u_rot_x;
uniform vec3 u_rot_y;
uniform vec3 u_rot_z;
uniform vec3 u_inertia_lin;
uniform vec3 u_inertia_ang;
uniform vec3 u_wind;
uniform float u_wind_gust;
uniform float u_wind_freq;
uniform float u_time;

out vec3 v_world_pos;
out vec3 v_world_norm;
out vec3 v_view_norm;
out vec3 v_rest_pos;
out vec2 v_uv0;
out float v_h;
out float v_mask;
out float v_cam_z;

void main() {
    float mask = clamp(a_shell_mask.x, 0.0, 1.0);
    float active_mask = mask <= 0.005 ? 0.0 : mask;

    float h = float(gl_InstanceID + 1) / float(max(u_layers, 1));
    vec3 N = normalize(length(a_norm) > 1e-6 ? a_norm : vec3(0.0, 1.0, 0.0));
    mat3 rot_m = mat3(u_rot_x, u_rot_y, u_rot_z);

    vec3 raw_t = rot_m * a_shell_mask.yzw;
    vec3 T = raw_t - N * dot(raw_t, N);
    if (length(T) < 1e-5) {
        vec3 ref_v = abs(N.y) < 0.8 ? vec3(0.0, 1.0, 0.0) : vec3(1.0, 0.0, 0.0);
        T = cross(ref_v, N);
    }
    T = normalize(T);
    vec3 B = normalize(cross(N, T));

    float eff_len = u_length * active_mask;
    vec3 flow_w = rot_m * u_flow;
    vec3 flow_t = flow_w - N * dot(flow_w, N);

    float ang = u_curl * h * 6.2831853;
    vec3 curl_dir = (T * cos(ang) + B * sin(ang)) * (abs(u_curl) * 0.22 * h * eff_len);

    vec3 whip = cross(u_inertia_ang, a_pos - u_pivot);
    vec3 wind_f = vec3(0.0);
    float wmag = length(u_wind);
    if (wmag > 1e-4) {
        vec3 wdir = u_wind / wmag;
        float spatial_phase = dot(a_pos + u_render_origin, wdir) * 5.2 + a_rest_pos.y * 3.1;
        float omega_t = u_time * u_wind_freq * 6.2831853;
        float gust = 1.0 + u_wind_gust * sin(omega_t * 0.45 - spatial_phase);
        float flutter = 0.24 * u_wind_gust * sin(omega_t * 1.35 + dot(a_rest_pos, vec3(19.3, 27.1, 13.7)));
        vec3 side_d = normalize(cross(wdir, vec3(0.0, 1.0, 0.0)) + vec3(0.001, 0.35, 0.0));
        wind_f = u_wind * max(gust, 0.15) + side_d * (wmag * flutter);
    }

    vec3 bend = u_gravity + u_inertia_lin + whip + wind_f;
    float bl = length(bend);
    if (bl > 1.65) bend *= 1.65 / bl;

    vec3 wp = a_pos
        + N * (h * eff_len)
        + flow_t * (h * eff_len)
        + bend * (h * h * eff_len)
        + curl_dir;

    vec3 wn = normalize(N + bend * (0.28 * h));
    v_world_pos = wp;
    v_world_norm = wn;
    v_view_norm = vec3(dot(wn, u_view_right), dot(wn, u_view_up), dot(wn, u_view_back));
    v_rest_pos = a_rest_pos;
    v_uv0 = a_uv0;
    v_h = h;
    v_mask = active_mask;

    vec3 d = wp - u_view_eye;
    float cx = dot(d, u_view_right);
    float cy = dot(d, u_view_up);
    float cz = -dot(d, u_view_back);
    v_cam_z = cz;

    if (u_view_ortho != 0) {
        float nx = (cx * u_view_focal) / (u_view_size.x * 0.5);
        float ny = (cy * u_view_focal) / (u_view_size.y * 0.5);
        float span = max(u_view_range.y * 2.0, 100.0);
        float nz = (cz - 0.001) / span;
        gl_Position = vec4(nx, ny, ff_ortho_clip_z(nz), 1.0);
    } else {
        float nx = (cx * u_view_focal) / (u_view_size.x * 0.5);
        float ny = (cy * u_view_focal) / (u_view_size.y * 0.5);
        gl_Position = vec4(nx, ny, ff_clip_z(cz, u_view_near), cz);
    }
}
"#;

pub(crate) fn shell_scene_fs() -> String {
    r#"#version 330 core
#define MAX_LOCAL_LIGHTS __MAX_LOCAL_LIGHTS__
in vec3 v_world_pos;
in vec3 v_world_norm;
in vec3 v_view_norm;
in vec3 v_rest_pos;
in vec2 v_uv0;
in float v_h;
in float v_mask;
in float v_cam_z;

layout(location = 0) out vec4 out_rt0;
layout(location = 1) out vec4 out_rt1;
layout(location = 2) out vec4 out_rt2;
layout(location = 3) out vec4 out_rt3;
layout(location = 4) out vec4 out_rt4;
layout(location = 5) out vec4 out_rt5;

uniform vec3 u_view_eye;
uniform float u_density;
uniform float u_clump;
uniform float u_taper;
uniform float u_curl;
uniform float u_ao;
uniform vec3 u_base_color;
uniform vec3 u_tip_color;
uniform vec3 u_mat_base_rgb;
uniform float u_material_tint;
uniform float u_coord_scale;
uniform float u_seed;
uniform int u_has_uv;

uniform int u_pbr;
uniform float u_exposure;
uniform vec3 u_lights_dir[3];
uniform vec3 u_lights_color[3];
uniform float u_lights_intensity[3];
uniform vec3 u_lights_ambient;
uniform int u_num_local;
uniform vec4 u_ll_pos_range[MAX_LOCAL_LIGHTS];
uniform vec4 u_ll_color_int[MAX_LOCAL_LIGHTS];
uniform vec4 u_ll_dir_inner[MAX_LOCAL_LIGHTS];
uniform vec4 u_ll_axis_len[MAX_LOCAL_LIGHTS];
uniform vec4 u_ll_shadow_outer[MAX_LOCAL_LIGHTS];
uniform int u_ies_count;
uniform vec4 u_ies[4 * MAX_LOCAL_LIGHTS];
uniform vec3 u_mask_rgb;
uniform float u_mask_id;
uniform float u_hero_mask;

vec2 hash22(vec2 p) {
    vec3 p3 = fract(vec3(p.xyx + u_seed * 0.137) * vec3(0.1031, 0.1030, 0.0973));
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.xx + p3.yz) * p3.zy);
}

float hash12(vec2 p) {
    vec3 p3 = fract(vec3(p.xyx + u_seed * 0.071) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

vec2 surface_coord() {
    if (u_has_uv != 0) {
        return v_uv0;
    }
    vec3 rp = v_rest_pos * u_coord_scale;
    vec3 gn = cross(dFdx(v_rest_pos), dFdy(v_rest_pos));
    vec3 an = length(gn) > 1e-12 ? abs(normalize(gn)) : abs(v_world_norm);
    if (an.y >= an.x && an.y >= an.z) {
        return rp.xz;
    } else if (an.x >= an.z) {
        return rp.yz;
    }
    return rp.xy;
}

void main() {
    if (v_cam_z < 0.001 || v_mask <= 0.005) discard;

    vec2 p = surface_coord() * max(u_density, 2.0);
    float rot = u_curl * v_h * 2.4;
    mat2 rm = mat2(cos(rot), -sin(rot), sin(rot), cos(rot));
    p += rm * vec2(0.35 * v_h, -0.25 * v_h) * abs(u_curl);

    vec2 ip = floor(p);
    vec2 fp = fract(p);
    vec2 jitter = hash22(ip);

    float clump = clamp(u_clump, 0.0, 1.0);
    float clump_scale = mix(0.65, 0.18, clump);
    vec2 cp = p * clump_scale;
    vec2 cip = floor(cp);
    vec2 clump_center = (cip + 0.2 + 0.6 * hash22(cip)) / clump_scale;
    vec2 fiber_pos = mix(ip + 0.18 + 0.64 * jitter, clump_center, clump * 0.72);

    float dist = length((ip + fp) - fiber_pos);
    float rand_h = hash12(ip + vec2(3.1, 7.7));
    float max_h = (0.28 + 0.72 * rand_h) * (0.25 + 0.75 * v_mask);
    if (v_h > max_h) discard;

    float base_r = 0.46 * mix(1.0, 1.32, clump);
    float radius = max(base_r * (1.0 - u_taper * pow(v_h, 0.75)), 0.035);
    if (dist > radius) discard;

    float tone = 0.80 + 0.20 * hash12(ip + vec2(9.2, 4.7));
    float ao = mix(1.0 - u_ao, 1.0, pow(v_h, 0.62));
    vec3 shell_base = pow(max(u_base_color, vec3(0.0)), vec3(2.2));
    vec3 shell_tip = pow(max(u_tip_color, vec3(0.0)), vec3(2.2));
    vec3 grad = mix(shell_base, shell_tip, pow(v_h, 0.85));
    vec3 mat_grad = u_mat_base_rgb * mix(0.45, 1.15, v_h);
    vec3 surf_base = mix(grad, mat_grad, clamp(u_material_tint, 0.0, 1.0)) * tone;

    vec3 wn = normalize(v_world_norm);
    vec3 view_dir = normalize(u_view_eye - v_world_pos);
    if (dot(wn, view_dir) < 0.0) wn = -wn;

    vec3 irrad = u_lights_ambient * 0.45;
    for (int i = 0; i < 3; i++) {
        float w_ndl = clamp((dot(wn, u_lights_dir[i]) + 0.55) / 1.55, 0.0, 1.0);
        irrad += u_lights_color[i] * (w_ndl * u_lights_intensity[i] * 0.72);
    }
    for (int li = 0; li < u_num_local; li++) {
        vec3 lpos = u_ll_pos_range[li].xyz;
        float lrange = u_ll_pos_range[li].w;
        vec3 lcol = u_ll_color_int[li].xyz;
        float lint = u_ll_color_int[li].w;
        vec3 ldir = u_ll_dir_inner[li].xyz;
        float inner_c = u_ll_dir_inner[li].w;
        vec3 laxis = u_ll_axis_len[li].xyz;
        float llen = u_ll_axis_len[li].w;
        float outer_c = u_ll_shadow_outer[li].x;
        if (lint <= 0.0) continue;

        vec3 delta;
        if (llen <= 0.0) {
            delta = lpos - v_world_pos;
        } else {
            vec3 half_seg = laxis * (0.5 * llen);
            vec3 la = lpos - half_seg;
            vec3 lb = lpos + half_seg;
            vec3 ab = lb - la;
            float ab2 = max(dot(ab, ab), 1e-8);
            float td = clamp(dot(v_world_pos - la, ab) / ab2, 0.0, 1.0);
            delta = (la + ab * td) - v_world_pos;
        }
        float d2 = dot(delta, delta);
        float t = d2 / max(lrange * lrange, 1e-8);
        if (t >= 1.0 || d2 < 1e-16) continue;
        vec3 l_diff = delta / sqrt(d2);
        float att = 1.0 - t * t;
        att = (att * att) / max(d2, 1e-4);
        if (outer_c > -1.5) {
            float cs = dot(ldir, -l_diff);
            if (cs < outer_c) continue;
            if (cs < inner_c) {
                float u = (cs - outer_c) / max(inner_c - outer_c, 1e-6);
                att *= u * u * (3.0 - 2.0 * u);
            }
        }
        vec3 radiance = lcol * (lint * att);
        if (li < u_ies_count && u_ies[li * 4].x >= 0.0) {
            float x = degrees(acos(clamp(dot(ldir, -l_diff), 0.0, 1.0))) / 6.0;
            int a = min(int(x), 14);
            int b = a + 1;
            radiance *= mix(u_ies[li * 4 + a / 4][a % 4], u_ies[li * 4 + b / 4][b % 4], x - float(a));
        }
        float w_ndl = clamp((dot(wn, l_diff) + 0.55) / 1.55, 0.0, 1.0);
        irrad += radiance * w_ndl;
    }
    float rim = pow(1.0 - max(dot(wn, view_dir), 0.0), 2.5) * v_h * 0.28;
    vec3 lit = surf_base * ao * irrad * u_exposure + surf_base * (rim * u_exposure);
    vec3 rgb = u_pbr != 0 ? max(lit, vec3(0.0)) : pow(clamp(lit, 0.0, 1.0), vec3(1.0 / 2.2));

    vec3 final_vn = normalize(v_view_norm);
    if (final_vn.z < 0.0) final_vn = -final_vn;
    float inv_z = 1.0 / max(v_cam_z, 0.001);

    out_rt0 = vec4(rgb, 1.0);
    out_rt1 = vec4(final_vn, inv_z);
    out_rt2 = vec4(0.85, 0.04, u_hero_mask, 0.0);
    out_rt3 = vec4(clamp(surf_base * ao, 0.0, 1.0), 0.0);
    out_rt4 = vec4(u_mask_rgb, u_mask_id);
    out_rt5 = vec4(0.0, 0.0, 0.0, 1.0);
}
"#
    .replace("__MAX_LOCAL_LIGHTS__", &MAX_LOCAL_LIGHTS.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_shader_compile_log_names_user_file_lines() {
        // Audit log: user code started at expanded line 53, NVIDIA reported 0(56) -> line 4 of the file.
        assert_eq!(
            user_glsl_lines(
                "GLSL FS compile failed: 0(56) : error C1503: undefined variable \"rim_exp\"",
                53,
                5
            ),
            "GLSL FS compile failed: line 4 : error C1503: undefined variable \"rim_exp\""
        );
        assert_eq!(
            user_glsl_lines(
                "0:53(12): error: `x' undeclared\nERROR: 0:54: 'y' : undeclared",
                53,
                5
            ),
            "line 1(12): error: `x' undeclared\nERROR: line 2: 'y' : undeclared"
        );
        let edges = user_glsl_lines("0(3) : error; 0(60) : error; vec4(0.0) C0000: x", 53, 5);
        assert!(
            edges.starts_with(
                "engine prelude (expanded line 3) : error; engine main() (expanded line 60) : error"
            ),
            "{edges}"
        );
        assert!(edges.ends_with("vec4(0.0) C0000: x"), "{edges}");
        assert_eq!(
            user_glsl_lines("ERROR: 56: unknown format", 53, 5),
            "ERROR: 56: unknown format (your file starts at expanded line 53)"
        );
    }

    #[test]
    fn sky_bake_frustum_cut_keeps_the_row_below_horizon_rays_clamp_to() {
        let fs = vol_sky_bake_fs();
        assert_eq!(fs.matches("discard;").count(), 1);
        let cut = fs
            .split_once("discard;")
            .unwrap()
            .0
            .rsplit_once("if (")
            .unwrap()
            .1;
        assert!(
            cut.starts_with("gl_FragCoord.y >= 1.0 && u_sky_frustum.z > 0.0 &&"),
            "{cut}"
        );
    }

    #[test]
    fn sky_and_ground_shadow_share_one_gated_cloud_coverage() {
        for fs in [vol_sky_bake_fs(), atmosphere_fs()] {
            assert_eq!(fs.matches("float weather_cov(").count(), 1);
            assert_eq!(fs.matches("if (max(merged, thresh) < 0.55) {").count(), 1);
        }
    }

    #[test]
    fn timber_fiber_lobe_is_gated_and_stays_out_of_shared_lighting() {
        let fs = mesh_fs();
        assert_eq!(fs.matches("uniform bool u_is_timber;").count(), 1);
        assert_eq!(fs.matches("if (u_is_timber && ").count(), 1);
        assert!(!screen_lighting().contains("u_is_timber"));
    }

    #[test]
    fn timber_knots_are_gated_and_move_every_photo_map_together() {
        let fs = mesh_fs();
        assert_eq!(
            fs.matches("if (u_has_tex[0] != 0 && u_is_timber) {")
                .count(),
            1
        );
        for uv in [
            "buv += wood_off;",
            "ruv += wood_off;",
            "nuv += wood_off;",
            "sel_uv(u_tex_uv[3]) + wood_off",
        ] {
            assert_eq!(fs.matches(uv).count(), 1, "{uv}");
        }
        assert!(!screen_lighting().contains("wood_"));
    }

    #[test]
    fn cinematic_leaves_spend_sss_wrap_on_transmission_not_the_stylized_branch() {
        let fs = mesh_fs();
        assert_eq!(fs.matches("leaf_pbr ? 0.0 : u_npr_sss_wrap,").count(), 1);
        assert_eq!(fs.matches("leaf_pbr ? u_npr_sss_wrap : 0.0;").count(), 1);
        assert!(!screen_lighting().contains("leaf_pbr"));
    }

    #[test]
    fn leaf_mottle_is_footprint_gated_and_drives_transmission() {
        let fs = mesh_fs();
        let gate = fs.find("if (mot_fp < 0.75) {").unwrap();
        assert!(gate < fs.find("leaf_mottle = (2.0 * ff_noise(").unwrap());
        let transmission = fs
            .split_once("float sc = leaf_back")
            .unwrap()
            .1
            .split(';')
            .next()
            .unwrap();
        assert!(transmission.contains("leaf_mottle") && transmission.contains("leaf_vein"));
        assert!(!screen_lighting().contains("leaf_mottle"));
    }

    #[test]
    fn leaf_minor_veins_run_only_inside_their_footprint_gate() {
        let fs = mesh_fs();
        let gated = fs.split_once("k * net_fp < 0.4; k *= 3.0) {").unwrap().1;
        assert!(gated.split('}').next().unwrap().contains("ff_leaf_net("));
        // Definition plus the one gated call.
        assert_eq!(fs.matches("ff_leaf_net(").count(), 2);
        assert!(!screen_lighting().contains("leaf_net"));
    }

    /// `build_custom_mesh_fs` of `source` with one `u_xtra` vec4 uniforms key.
    fn custom_fs(source: &str) -> (String, usize, bool) {
        use crate::material::{CustomBlend, CustomShaderSpec, CustomUniformVal};
        build_custom_mesh_fs(&CustomShaderSpec {
            source_path: "x.glsl".into(),
            source: source.into(),
            blend: CustomBlend::Alpha,
            blend_given: true,
            depth_write: false,
            double_sided: None,
            depth_test: true,
            uniforms: [("u_xtra".to_string(), CustomUniformVal::F4([1.0; 4]))].into(),
            textures: [None, None, None, None],
        })
    }

    #[test]
    fn custom_shader_without_opt_in_names_compiles_the_plain_source() {
        // ff_lit only in a comment, ff_out_rough declared by the file itself: no group comes in
        let source = "// ff_lit(...)\nfloat ff_out_rough = 0.2;\nvec4 shade_custom() { return u_xtra * ff_out_rough; }\n";
        let (full, user_line, lit) = custom_fs(source);
        assert!(!lit);
        assert_eq!(
            full,
            format!("{CUSTOM_FS_PRELUDE}uniform vec4 u_xtra;\n\n{source}{CUSTOM_FS_MAIN}")
        );
        assert_eq!(full.lines().nth(user_line - 1), source.lines().next());
    }

    #[test]
    fn custom_shader_normal_is_opt_in_independent_of_lighting_and_rt2() {
        let (plain, _, _) = custom_fs("vec3 ff_out_normal; vec4 shade_custom(){ return u_xtra; }");
        assert!(plain.ends_with(CUSTOM_FS_MAIN));
        for extra in ["", "ff_out_rough = 0.2;"] {
            let source = format!(
                "vec4 shade_custom(){{ ff_out_normal = v_world_norm; {extra} return u_xtra; }}"
            );
            let (full, line, lit) = custom_fs(&source);
            assert!(!lit);
            assert_eq!(full.lines().nth(line - 1), Some(source.as_str()));
            assert_eq!(full.matches("vec3 ff_out_normal =").count(), 1);
            assert!(full.contains(CUSTOM_FS_RT1_OPTIN));
            assert_eq!(full.contains(CUSTOM_FS_RT2_OPTIN), !extra.is_empty());
        }
    }

    #[test]
    fn custom_shader_opt_in_groups_come_in_by_use_and_declare_each_name_once() {
        let source = "vec4 shade_custom() {\n    ff_out_f0 = 0.9;\n    vec3 n = normalize(v_world_norm);\n    return vec4(ff_lit(vec3(0.8), 0.4, 0.0, n) * local_shadow_vis(0, v_world_pos, n), 1.0);\n}\n";
        let (full, user_line, lit) = custom_fs(source);
        assert!(lit);
        assert_eq!(full.lines().nth(user_line - 1), source.lines().next());
        assert_eq!(CUSTOM_FS_MAIN.matches(CUSTOM_FS_RT2_DEFAULT).count(), 1);
        assert!(
            full.ends_with(&CUSTOM_FS_MAIN.replace(CUSTOM_FS_RT2_DEFAULT, CUSTOM_FS_RT2_OPTIN))
        );
        let globals = crate::shader_contract::glsl_globals(&full);
        for g in &globals {
            assert_eq!(
                globals.iter().filter(|o| o.name == g.name).count(),
                1,
                "{g} declared twice"
            );
        }
        for name in [
            "ff_lit",
            "ff_env",
            "shade_surface",
            "dir_shadow_vis",
            "u_num_local",
            "ff_out_rough",
        ] {
            assert!(globals.iter().any(|g| g.name == name), "{name} missing");
        }
        // the lighting uniforms left out are the prelude's, with the same type
        let prelude = crate::shader_contract::glsl_globals(CUSTOM_FS_PRELUDE);
        for g in crate::shader_contract::glsl_globals(GLSL_LIGHTING) {
            if let Some(p) = prelude.iter().find(|p| p.name == g.name) {
                assert_eq!(p.ty, g.ty, "{}", g.name);
            }
        }
        assert!(GLSL_LIGHTING.contains(&format!("#define MAX_LOCAL_LIGHTS {MAX_LOCAL_LIGHTS}\n")));
        assert!(
            GLSL_LIGHTING.contains(&format!("#define MAX_SHADOW_LAYERS {MAX_SHADOW_LAYERS}\n"))
        );
    }

    #[test]
    fn custom_shader_uniform_the_file_declares_is_declared_once() {
        let shade = "vec4 shade_custom() { return u_xtra; }\n";
        for source in [
            format!("uniform vec4 u_xtra;\n{shade}"),
            format!("// uniform vec4 u_xtra;\n{shade}"),
        ] {
            let (full, user_line, _) = custom_fs(&source);
            let decls: Vec<_> = crate::shader_contract::glsl_globals(&full)
                .into_iter()
                .filter(|g| g.name == "u_xtra")
                .collect();
            assert_eq!(decls.len(), 1, "{source}");
            assert_eq!(decls[0].ty, "vec4");
            // the line the compile log maps to line 1 of the file is the file's first line
            assert_eq!(full.lines().nth(user_line - 1), source.lines().next());
        }
    }

    #[test]
    fn custom_shader_schema_mirrors_every_prelude_contract() {
        let schema = crate::discovery::schema();
        let props = &schema["$defs"]["custom_shader"]["properties"];
        let glsl = props["glsl"]["description"].s().unwrap();
        let blend = props["blend"]["description"].s().unwrap();
        for line in CUSTOM_FS_PRELUDE.lines() {
            if let Some(rule) = line.strip_prefix("// ") {
                assert!(
                    glsl.contains(rule) || blend.contains(rule),
                    "custom_shader schema misses prelude rule: {rule}"
                );
            }
            let Some(decl) = line
                .strip_prefix("in ")
                .or_else(|| line.strip_prefix("uniform "))
            else {
                continue;
            };
            let (decl, contract) = decl.split_once(';').unwrap();
            let name = decl.split_whitespace().nth(1).unwrap();
            let contract = contract.trim().strip_prefix("// ").unwrap_or("");
            assert!(
                !contract.is_empty(),
                "prelude {name} needs a // space, unit or range contract"
            );
            assert!(
                glsl.contains(&format!("{name}: {contract}")),
                "custom_shader.glsl description misses the contract of {name}"
            );
        }
        assert!(glsl.contains("vec4 shade_custom()"));
        assert!(
            blend.contains("not premultiplied") && blend.contains("depth test nearer-or-equal")
        );
    }
}
