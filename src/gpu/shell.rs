use super::backend;
use super::gl::{
    GL_ARRAY_BUFFER, GL_BACK, GL_CLAMP_TO_EDGE, GL_COLOR_ATTACHMENT0, GL_COLOR_BUFFER_BIT,
    GL_CULL_FACE, GL_DEPTH_ATTACHMENT, GL_DEPTH_BUFFER_BIT, GL_DEPTH_COMPONENT,
    GL_DEPTH_COMPONENT24, GL_DEPTH_TEST, GL_ELEMENT_ARRAY_BUFFER, GL_FLOAT, GL_LEQUAL, GL_LINEAR,
    GL_NEAREST, GL_RGBA, GL_RGBA8, GL_STATIC_DRAW, GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER,
    GL_TEXTURE_MIN_FILTER, GL_TEXTURE_WRAP_S, GL_TEXTURE_WRAP_T, GL_TRIANGLES, GL_UNSIGNED_BYTE,
    GLuint, Gl,
};
use crate::image::Image;
use std::ffi::c_void;
use std::mem::{offset_of, size_of};
use std::ptr::null;

/// Packed 48-byte per-vertex shell input uploaded once per diagnostic call.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ShellVertex {
    pub pos: [f32; 3],
    pub norm: [f32; 3],
    pub uv: [f32; 2],
    pub tan: [f32; 3],
    pub mask: f32,
}

/// Camera specification for a single quadrant in the 2x2 shell diagnostic grid.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ShellCameraView {
    pub mvp: [f32; 16],
    pub render_mode: i32,
}

/// Parametric shell texturing uniforms shared across GPU instanced and CPU fallback paths.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ShellUniforms {
    pub layers: usize,
    pub length: f32,
    pub density: f32,
    pub clump: f32,
    pub taper: f32,
    pub curl: f32,
    pub flow: [f32; 3],
    pub gravity: [f32; 3],
    pub ao: f32,
    pub base_color: [f32; 3],
    pub tip_color: [f32; 3],
    pub coord_scale: f32,
    pub seed: u32,
    pub has_uv: bool,
}

pub(crate) struct GpuShellOutputs {
    pub views: Vec<Image>,
    pub base_silhouette_px: usize,
    pub shell_silhouette_px: usize,
}

const SHELL_VS: &str = r#"#version 330 core
layout(location = 0) in vec3 a_pos;
layout(location = 1) in vec3 a_norm;
layout(location = 2) in vec2 a_uv;
layout(location = 3) in vec3 a_tan;
layout(location = 4) in float a_mask;

uniform mat4 u_mvp;
uniform int u_layers;
uniform float u_length;
uniform float u_curl;
uniform vec3 u_flow;
uniform vec3 u_gravity;

out vec3 v_world_pos;
out vec3 v_base_pos;
out vec3 v_world_norm;
out vec3 v_world_tan;
out vec2 v_uv;
out float v_mask;
out float v_layer_h;

void main() {
    float h = (u_layers <= 1) ? 0.0 : float(gl_InstanceID) / float(u_layers - 1);
    vec3 N = normalize(length(a_norm) > 1e-6 ? a_norm : vec3(0.0, 1.0, 0.0));
    vec3 T = a_tan - N * dot(a_tan, N);
    if (length(T) < 1e-5) {
        vec3 ref_v = abs(N.y) < 0.8 ? vec3(0.0, 1.0, 0.0) : vec3(1.0, 0.0, 0.0);
        T = cross(ref_v, N);
    }
    T = normalize(T);
    vec3 B = normalize(cross(N, T));

    float eff_len = u_length * a_mask;
    vec3 flow_tangent = u_flow - N * dot(u_flow, N);
    float ang = u_curl * h * 6.2831853;
    vec3 curl_dir = (T * cos(ang) + B * sin(ang)) * (abs(u_curl) * 0.22 * h * eff_len);

    vec3 disp = N * (h * eff_len)
        + flow_tangent * (h * eff_len)
        + u_gravity * (h * h * eff_len)
        + curl_dir;

    vec3 displaced = a_pos + disp;
    v_world_pos = displaced;
    v_base_pos = a_pos;
    v_world_norm = N;
    v_world_tan = T;
    v_uv = a_uv;
    v_mask = a_mask;
    v_layer_h = h;
    gl_Position = u_mvp * vec4(displaced, 1.0);
}
"#;

const SHELL_FS: &str = r#"#version 330 core
in vec3 v_world_pos;
in vec3 v_base_pos;
in vec3 v_world_norm;
in vec3 v_world_tan;
in vec2 v_uv;
in float v_mask;
in float v_layer_h;

uniform float u_density;
uniform float u_clump;
uniform float u_taper;
uniform float u_curl;
uniform float u_ao;
uniform vec3 u_base_color;
uniform vec3 u_tip_color;
uniform vec3 u_flow;
uniform float u_coord_scale;
uniform float u_seed;
uniform int u_has_uv;
uniform int u_render_mode; // 0 = shaded shell, 1 = base silhouette, 2 = mask & flow

layout(location = 0) out vec4 out_rgba;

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
        return v_uv;
    }
    vec3 an = abs(v_world_norm);
    vec3 p = v_base_pos * u_coord_scale;
    if (an.y >= an.x && an.y >= an.z) {
        return p.xz;
    } else if (an.x >= an.z) {
        return p.yz;
    }
    return p.xy;
}

void main() {
    if (u_render_mode == 1) {
        if (v_layer_h > 0.0005) discard;
        out_rgba = vec4(1.0);
        return;
    }

    vec3 N = normalize(v_world_norm);
    vec3 key_dir = normalize(vec3(0.55, 0.78, 0.45));
    float ndl = max(dot(N, key_dir), 0.0);
    float hemi = 0.32 + 0.18 * N.y;

    if (u_render_mode == 2) {
        if (v_layer_h > 0.0005) discard;
        vec3 base_col;
        if (v_mask < 0.02) {
            base_col = vec3(0.14, 0.16, 0.21);
        } else {
            vec3 c_lo = vec3(0.12, 0.62, 0.54);
            vec3 c_mid = vec3(0.32, 0.86, 0.42);
            vec3 c_hi = vec3(0.96, 0.72, 0.18);
            base_col = v_mask < 0.5
                ? mix(c_lo, c_mid, v_mask * 2.0)
                : mix(c_mid, c_hi, (v_mask - 0.5) * 2.0);
        }
        vec3 flow_d = u_flow;
        if (length(flow_d) < 1e-4) flow_d = v_world_tan;
        float stripe = 0.88 + 0.12 * sin(dot(v_base_pos * u_coord_scale, normalize(flow_d)) * 28.0);
        out_rgba = vec4(base_col * (0.55 + 0.45 * ndl + 0.2 * hemi) * stripe, 1.0);
        return;
    }

    if (v_layer_h <= 0.0005) {
        vec3 root_col = mix(u_base_color * 0.68, u_base_color, v_mask);
        vec3 shaded = root_col * (0.45 * ndl + 0.65 * hemi) * mix(1.0 - u_ao * 0.65, 1.0, 0.15);
        out_rgba = vec4(clamp(shaded, 0.0, 1.0), 1.0);
        return;
    }

    if (v_mask < 0.02) discard;

    vec2 p = surface_coord() * max(u_density, 2.0);
    float rot = u_curl * v_layer_h * 2.4;
    mat2 rm = mat2(cos(rot), -sin(rot), sin(rot), cos(rot));
    p += rm * vec2(0.35 * v_layer_h, -0.25 * v_layer_h) * abs(u_curl);

    vec2 ip = floor(p);
    vec2 fp = fract(p);
    vec2 jitter = hash22(ip);

    float clump_scale = mix(0.65, 0.18, clamp(u_clump, 0.0, 1.0));
    vec2 cp = p * clump_scale;
    vec2 cip = floor(cp);
    vec2 clump_center = (cip + 0.2 + 0.6 * hash22(cip)) / clump_scale;
    vec2 fiber_pos = mix(ip + 0.18 + 0.64 * jitter, clump_center, clamp(u_clump, 0.0, 1.0) * 0.72);

    float dist = length((ip + fp) - fiber_pos);
    float rand_h = hash12(ip + vec2(3.1, 7.7));
    float max_h = (0.28 + 0.72 * rand_h) * (0.25 + 0.75 * v_mask);
    if (v_layer_h > max_h) discard;

    float base_r = 0.46 * mix(1.0, 1.32, clamp(u_clump, 0.0, 1.0));
    float radius = max(base_r * (1.0 - u_taper * pow(v_layer_h, 0.75)), 0.035);
    if (dist > radius) discard;

    float ao = mix(1.0 - u_ao, 1.0, pow(v_layer_h, 0.62));
    vec3 albedo = mix(u_base_color, u_tip_color, pow(v_layer_h, 0.85));
    vec3 lit = albedo * (0.72 * ndl + 0.58 * hemi) * ao;
    out_rgba = vec4(clamp(lit, 0.0, 1.0), 1.0);
}
"#;

struct GlShellTargets {
    fbo: GLuint,
    color_tex: GLuint,
    depth_tex: GLuint,
    vao: GLuint,
    vbo: GLuint,
    ebo: GLuint,
    prog: GLuint,
}

impl GlShellTargets {
    fn cleanup(&self, gl: &Gl) {
        gl.bind_framebuffer(0);
        gl.delete_framebuffer(self.fbo);
        gl.delete_texture(self.color_tex);
        gl.delete_texture(self.depth_tex);
        gl.delete_buffer(self.vbo);
        gl.delete_buffer(self.ebo);
        gl.delete_vao(self.vao);
        gl.delete_program(self.prog);
    }
}

fn readback_flipped_rgba(gl: &Gl, size: usize) -> (Image, usize) {
    let mut raw = vec![0u8; size * size * 4];
    gl.read_buffer(GL_COLOR_ATTACHMENT0);
    gl.read_pixels_slice(size, size, GL_RGBA, GL_UNSIGNED_BYTE, &mut raw);
    let mut rgb = vec![0u8; size * size * 3];
    let mut non_bg_px = 0usize;
    for y in 0..size {
        let src_row = (size - 1 - y) * size * 4;
        let dst_row = y * size * 3;
        for x in 0..size {
            let s = src_row + x * 4;
            let d = dst_row + x * 3;
            rgb[d] = raw[s];
            rgb[d + 1] = raw[s + 1];
            rgb[d + 2] = raw[s + 2];
            if raw[s + 3] > 0 {
                non_bg_px += 1;
            }
        }
    }
    (
        Image {
            w: size,
            h: size,
            rgb,
        },
        non_bg_px,
    )
}

/// Renders all diagnostic views in a headless OpenGL 3.3+ context using a single
/// `glDrawElementsInstanced` draw call per view (`0..layers`).
pub(crate) fn render_views(
    verts: &[ShellVertex],
    indices: &[u32],
    params: &ShellUniforms,
    views: &[ShellCameraView],
    cell_size: usize,
) -> Result<GpuShellOutputs, String> {
    if verts.is_empty() || indices.is_empty() || views.is_empty() {
        return Err("empty shell geometry or views".into());
    }
    let (gl, caps, _ctx) = backend::create_context()?;
    if cell_size > caps.max_tex_size {
        return Err(format!(
            "shell.size: got {cell_size} px, this GPU's texture limit is {} px",
            caps.max_tex_size
        ));
    }
    let prog = gl.compile_program(SHELL_VS, SHELL_FS)?;

    let fbo = gl.gen_framebuffer();
    gl.bind_framebuffer(fbo);
    let color_tex = gl.gen_texture();
    gl.bind_texture(GL_TEXTURE_2D, color_tex);
    // SAFETY: Null requests texture storage only. No pixel unpack buffer is bound.
    unsafe {
        gl.tex_image_2d(
            GL_TEXTURE_2D,
            0,
            GL_RGBA8 as i32 as u32,
            cell_size,
            cell_size,
            GL_RGBA,
            GL_UNSIGNED_BYTE,
            null(),
        );
    }
    gl.tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR);
    gl.tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_LINEAR);
    gl.tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE);
    gl.tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);
    gl.fbo_tex_2d(GL_COLOR_ATTACHMENT0, color_tex);

    let depth_tex = gl.gen_texture();
    gl.bind_texture(GL_TEXTURE_2D, depth_tex);
    // SAFETY: Null requests texture storage only. No pixel unpack buffer is bound.
    unsafe {
        gl.tex_image_2d(
            GL_TEXTURE_2D,
            0,
            GL_DEPTH_COMPONENT24,
            cell_size,
            cell_size,
            GL_DEPTH_COMPONENT,
            GL_FLOAT,
            null(),
        );
    }
    gl.tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_NEAREST);
    gl.tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_NEAREST);
    gl.fbo_tex_2d(GL_DEPTH_ATTACHMENT, depth_tex);

    gl.draw_buffers(&[GL_COLOR_ATTACHMENT0]);
    if let Err(e) = gl.check_framebuffer() {
        gl.delete_framebuffer(fbo);
        gl.delete_texture(color_tex);
        gl.delete_texture(depth_tex);
        gl.delete_program(prog);
        return Err(e);
    }

    let vao = gl.gen_vao();
    let vbo = gl.gen_buffer();
    let ebo = gl.gen_buffer();
    let res = GlShellTargets {
        fbo,
        color_tex,
        depth_tex,
        vao,
        vbo,
        ebo,
        prog,
    };

    gl.bind_vao(vao);
    gl.bind_buffer(GL_ARRAY_BUFFER, vbo);
    gl.buffer_data_slice(GL_ARRAY_BUFFER, verts, GL_STATIC_DRAW);
    gl.bind_buffer(GL_ELEMENT_ARRAY_BUFFER, ebo);
    gl.buffer_data_slice(GL_ELEMENT_ARRAY_BUFFER, indices, GL_STATIC_DRAW);

    let stride = size_of::<ShellVertex>() as i32;
    gl.vertex_attrib_f32(0, 3, stride, offset_of!(ShellVertex, pos));
    gl.vertex_attrib_f32(1, 3, stride, offset_of!(ShellVertex, norm));
    gl.vertex_attrib_f32(2, 2, stride, offset_of!(ShellVertex, uv));
    gl.vertex_attrib_f32(3, 3, stride, offset_of!(ShellVertex, tan));
    gl.vertex_attrib_f32(4, 1, stride, offset_of!(ShellVertex, mask));

    gl.viewport(0, 0, cell_size as i32, cell_size as i32);
    gl.enable(GL_DEPTH_TEST);
    gl.depth_func(GL_LEQUAL);
    gl.depth_mask(true);
    gl.disable(GL_CULL_FACE);

    gl.use_program(prog);
    gl.u1f(prog, "u_length", params.length);
    gl.u1f(prog, "u_density", params.density);
    gl.u1f(prog, "u_clump", params.clump);
    gl.u1f(prog, "u_taper", params.taper);
    gl.u1f(prog, "u_curl", params.curl);
    gl.u3f(prog, "u_flow", params.flow);
    gl.u3f(prog, "u_gravity", params.gravity);
    gl.u1f(prog, "u_ao", params.ao);
    gl.u3f(prog, "u_base_color", params.base_color);
    gl.u3f(prog, "u_tip_color", params.tip_color);
    gl.u1f(prog, "u_coord_scale", params.coord_scale);
    gl.u1f(prog, "u_seed", (params.seed % 10_000) as f32);
    gl.u1i(prog, "u_has_uv", i32::from(params.has_uv));

    // Base silhouette pass on view 0 (single base instance, render_mode = 1)
    gl.clear_color(0.0, 0.0, 0.0, 0.0);
    gl.clear_depth(1.0);
    gl.clear(GL_COLOR_BUFFER_BIT | GL_DEPTH_BUFFER_BIT);
    gl.umat4(prog, "u_mvp", &views[0].mvp);
    gl.u1i(prog, "u_layers", 1);
    gl.u1i(prog, "u_render_mode", 1);
    gl.draw_elements_instanced_u32(GL_TRIANGLES, indices.len() as i32, 1);
    gl.finish();
    let (_, base_silhouette_px) = readback_flipped_rgba(&gl, cell_size);

    let mut out_views = Vec::with_capacity(views.len());
    let mut shell_silhouette_px = base_silhouette_px;
    let count_i32 = indices.len() as i32;
    let layers_i32 = params.layers.max(1) as i32;

    for (idx, view) in views.iter().enumerate() {
        gl.clear_color(32.0 / 255.0, 36.0 / 255.0, 44.0 / 255.0, 0.0);
        gl.clear_depth(1.0);
        gl.clear(GL_COLOR_BUFFER_BIT | GL_DEPTH_BUFFER_BIT);
        gl.umat4(prog, "u_mvp", &view.mvp);
        gl.u1i(prog, "u_layers", layers_i32);
        gl.u1i(prog, "u_render_mode", view.render_mode);
        gl.draw_elements_instanced_u32(GL_TRIANGLES, count_i32, layers_i32);
        gl.finish();
        let (img, non_bg) = readback_flipped_rgba(&gl, cell_size);
        if idx == 0 {
            shell_silhouette_px = non_bg;
        }
        out_views.push(img);
    }

    let _unused: *const c_void = null();
    let _unused_enum = GL_BACK;
    res.cleanup(&gl);

    Ok(GpuShellOutputs {
        views: out_views,
        base_silhouette_px,
        shell_silhouette_px,
    })
}
