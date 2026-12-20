//! Reduced-resolution volumetric targets + depth-aware joint bilateral upsample.
//!
//! `begin` nearest/farthest-checkerboard downsamples the full-res depth into the low-res depth attachment,
//! volumetric passes draw into the low-res RGBA16F target, and `composite` upsamples it over the
//! full-res image with depth-weighted taps so silhouettes get no bright halo.
use super::gl::*;

/// Low-res target size for `scale` in `0.25..=1.0` (each side at least 1 px).
pub fn reduced_size(w: usize, h: usize, scale: f32) -> (usize, usize) {
    let s = scale.clamp(0.25, 1.0);
    (
        ((w as f32 * s).round() as usize).max(1),
        ((h as f32 * s).round() as usize).max(1),
    )
}

/// Depth source description for the downsample / upsample shaders (hardware depth texture in
/// the scene convention `Gl::depth_mode`).
#[derive(Clone, Copy, Debug)]
pub struct DepthSource {
    pub tex: GLuint,
    pub w: usize,
    pub h: usize,
    /// Projection near (`u_view_near`).
    pub near: f32,
    pub ortho: bool,
}

#[cfg(test)]
/// View depth the upsample gives empty (sky) texels, farther than any geometry (UP_FS literal).
const SKY_Z: f32 = 1e20;

#[cfg(test)]
/// CPU mirror of the downsample shader: nearest depth on even (x+y) texels, farthest on odd ones.
pub(crate) fn checkerboard_pick(x: usize, y: usize, quad: [f32; 4], mode: DepthMode) -> f32 {
    let lo = quad.iter().copied().fold(f32::INFINITY, f32::min);
    let hi = quad.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let (nearest, farthest) = match mode {
        DepthMode::ReversedZ => (hi, lo),
        DepthMode::StandardInfinite => (lo, hi),
    };
    if (x + y) & 1 == 0 { nearest } else { farthest }
}

#[cfg(test)]
/// CPU mirror of the shader `linearize`: window depth to view-space distance (ortho: 0..1 span).
pub(crate) fn linearize_depth(d: f32, near: f32, ortho: bool, mode: DepthMode) -> f32 {
    match (ortho, mode) {
        (true, DepthMode::ReversedZ) => 1.0 - d,
        (true, DepthMode::StandardInfinite) => d,
        _ if f64::from(d) == mode.clear() => SKY_Z,
        _ => mode.view_z(d, near),
    }
}

#[cfg(test)]
/// CPU mirror of the shader tap weighting; result sums to 1 (nearest-depth tap on total rejection).
pub(crate) fn bilateral_weights(
    z_full: f32,
    z_low: [f32; 4],
    bilinear: [f32; 4],
    sigma_rel: f32,
) -> [f32; 4] {
    let mut w = [0.0f32; 4];
    let mut sum = 0.0;
    for i in 0..4 {
        w[i] = bilinear[i] * (-(z_full - z_low[i]).abs() / (sigma_rel * z_full.max(1e-4))).exp();
        sum += w[i];
    }
    if sum < 1e-3 {
        let mut best = 0;
        for i in 1..4 {
            if (z_full - z_low[i]).abs() < (z_full - z_low[best]).abs() {
                best = i;
            }
        }
        return std::array::from_fn(|i| if i == best { 1.0 } else { 0.0 });
    }
    w.map(|v| v / sum)
}

const VS: &str = "#version 330 core
void main() {
    vec2 p = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
    gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}
";

const DOWN_FS: &str = "#version 330 core
uniform sampler2D u_depth;
uniform vec2 u_depth_size_f;
#define u_depth_size ivec2(u_depth_size_f)
uniform vec2 u_low_size_f;
#define u_low_size ivec2(u_low_size_f)
void main() {
    ivec2 lp = ivec2(gl_FragCoord.xy);
    ivec2 o = ivec2(floor(vec2(lp) * vec2(u_depth_size) / vec2(u_low_size)));
    o = clamp(o, ivec2(0), max(u_depth_size - 2, ivec2(0)));
    ivec2 hi = u_depth_size - 1;
    float a = texelFetch(u_depth, o, 0).r;
    float b = texelFetch(u_depth, min(o + ivec2(1, 0), hi), 0).r;
    float c = texelFetch(u_depth, min(o + ivec2(0, 1), hi), 0).r;
    float d = texelFetch(u_depth, min(o + ivec2(1, 1), hi), 0).r;
    float lo = min(min(a, b), min(c, d));
    float mx = max(max(a, b), max(c, d));
    // nearest on even texels in both conventions (reversed Z: larger is nearer)
    bool nearest = (((lp.x + lp.y) & 1) == 0) == (FF_DEPTH_EMPTY > 0.5);
    gl_FragDepth = nearest ? lo : mx;
}
";

const UP_FS: &str = "#version 330 core
uniform sampler2D u_color;
uniform sampler2D u_low_depth;
uniform sampler2D u_full_depth;
uniform vec2 u_full_size_f;
#define u_full_size ivec2(u_full_size_f)
uniform vec2 u_low_size_f;
#define u_low_size ivec2(u_low_size_f)
uniform vec2 u_depth_size_f;
#define u_depth_size ivec2(u_depth_size_f)
uniform float u_near;
uniform int u_ortho;
uniform float u_sigma_rel;
out vec4 frag;
float linearize(float d) {
    if (u_ortho != 0) return ff_ortho_nz(d);
    if (d == FF_DEPTH_EMPTY) return 1e20; // SKY_Z
    return ff_view_z(d, u_near);
}
void main() {
    vec2 pos = gl_FragCoord.xy * vec2(u_low_size) / vec2(u_full_size) - 0.5;
    vec2 base = floor(pos);
    vec2 f = pos - base;
    ivec2 b = ivec2(base);
    ivec2 lmax = u_low_size - 1;
    ivec2 p[4];
    p[0] = clamp(b, ivec2(0), lmax);
    p[1] = clamp(b + ivec2(1, 0), ivec2(0), lmax);
    p[2] = clamp(b + ivec2(0, 1), ivec2(0), lmax);
    p[3] = clamp(b + ivec2(1, 1), ivec2(0), lmax);
    float bil[4] = float[4]((1.0 - f.x) * (1.0 - f.y), f.x * (1.0 - f.y), (1.0 - f.x) * f.y, f.x * f.y);
    ivec2 fp = clamp(ivec2(gl_FragCoord.xy * vec2(u_depth_size) / vec2(u_full_size)), ivec2(0), u_depth_size - 1);
    float zf = linearize(texelFetch(u_full_depth, fp, 0).r);
    float w[4];
    float zl[4];
    float sum = 0.0;
    int best = 0;
    float bestd = 1e30;
    for (int i = 0; i < 4; i++) {
        zl[i] = linearize(texelFetch(u_low_depth, p[i], 0).r);
        float dz = abs(zf - zl[i]);
        w[i] = bil[i] * exp(-dz / (u_sigma_rel * max(zf, 1e-4)));
        sum += w[i];
        if (dz < bestd) { bestd = dz; best = i; }
    }
    vec4 acc = vec4(0.0);
    if (sum < 1e-3) {
        acc = texelFetch(u_color, p[best], 0);
    } else {
        for (int i = 0; i < 4; i++) acc += w[i] * texelFetch(u_color, p[i], 0);
        acc /= sum;
    }
    frag = acc;
}
";

pub struct VolumetricTargets {
    pub full_w: usize,
    pub full_h: usize,
    pub low_w: usize,
    pub low_h: usize,
    pub fbo: GLuint,
    pub color_tex: GLuint,
    pub depth_tex: GLuint,
    down_prog: GLuint,
    up_prog: GLuint,
    /// Relative depth tolerance of the bilateral upsample.
    pub sigma_rel: f32,
}

fn new_tex(
    gl: &Gl,
    internal: GLenum,
    w: usize,
    h: usize,
    format: GLenum,
    filter: GLenum,
) -> GLuint {
    let t = gl.gen_texture();
    gl.bind_texture(GL_TEXTURE_2D, t);
    // SAFETY: Null requests texture storage only. No pixel unpack buffer is bound.
    unsafe {
        gl.tex_image_2d(
            GL_TEXTURE_2D,
            0,
            internal,
            w,
            h,
            format,
            GL_FLOAT,
            std::ptr::null(),
        )
    };
    gl.tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, filter);
    gl.tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, filter);
    gl.tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE);
    gl.tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);
    t
}

impl VolumetricTargets {
    /// `None` when `scale >= 1.0` (bypass: callers keep the full-res path untouched).
    pub fn create(
        gl: &Gl,
        full_w: usize,
        full_h: usize,
        scale: f32,
    ) -> Result<Option<Self>, String> {
        if scale >= 1.0 {
            return Ok(None);
        }
        let scale = scale.clamp(0.25, 1.0);
        let (low_w, low_h) = reduced_size(full_w, full_h, scale);
        let color_tex = new_tex(gl, GL_RGBA16F, low_w, low_h, GL_RGBA, GL_LINEAR);
        let depth_tex = new_tex(
            gl,
            GL_DEPTH_COMPONENT32F,
            low_w,
            low_h,
            GL_DEPTH_COMPONENT,
            GL_NEAREST,
        );
        let fbo = gl.gen_framebuffer();
        gl.bind_framebuffer(fbo);
        gl.fbo_tex_2d(GL_COLOR_ATTACHMENT0, color_tex);
        gl.fbo_tex_2d(GL_DEPTH_ATTACHMENT, depth_tex);
        gl.draw_buffers(&[GL_COLOR_ATTACHMENT0]);
        let cleanup = |gl: &Gl| {
            gl.delete_framebuffer(fbo);
            gl.delete_texture(color_tex);
            gl.delete_texture(depth_tex);
        };
        if let Err(e) = gl.check_framebuffer() {
            cleanup(gl);
            return Err(format!("volumetric low-res FBO incomplete: {e}"));
        }
        let mode = gl.depth_mode();
        let down_prog = match gl.compile_program(VS, &super::with_depth_glsl(DOWN_FS, mode)) {
            Ok(p) => p,
            Err(e) => {
                cleanup(gl);
                return Err(e);
            }
        };
        let up_prog = match gl.compile_program(VS, &super::with_depth_glsl(UP_FS, mode)) {
            Ok(p) => p,
            Err(e) => {
                cleanup(gl);
                gl.delete_program(down_prog);
                return Err(e);
            }
        };
        Ok(Some(Self {
            full_w,
            full_h,
            low_w,
            low_h,
            fbo,
            color_tex,
            depth_tex,
            down_prog,
            up_prog,
            sigma_rel: 0.05,
        }))
    }

    /// Downsamples `depth` (checkerboard min/max) into the low-res depth attachment, clears low-res
    /// color to 0, and leaves the low-res FBO bound with a `low_w x low_h` viewport.
    /// Exit state: DEPTH_TEST off, depth_mask on, color_mask on.
    pub fn begin(&self, gl: &Gl, depth: &DepthSource, empty_vao: GLuint) {
        gl.bind_framebuffer(self.fbo);
        gl.draw_buffers(&[GL_COLOR_ATTACHMENT0]);
        gl.viewport(0, 0, self.low_w as i32, self.low_h as i32);
        gl.disable(GL_CULL_FACE);
        gl.disable(GL_BLEND);
        gl.depth_mask(true);
        gl.color_mask(true, true, true, true);
        gl.clear_color(0.0, 0.0, 0.0, 0.0);
        gl.clear_depth(gl.depth_mode().clear());
        gl.clear(GL_COLOR_BUFFER_BIT | GL_DEPTH_BUFFER_BIT);

        gl.enable(GL_DEPTH_TEST);
        gl.depth_func(GL_ALWAYS);
        gl.color_mask(false, false, false, false);
        let p = self.down_prog;
        gl.use_program(p);
        gl.active_texture(0);
        gl.bind_texture(GL_TEXTURE_2D, depth.tex);
        gl.u1i(p, "u_depth", 0);
        gl.u2f(p, "u_depth_size_f", [depth.w as f32, depth.h as f32]);
        gl.u2f(p, "u_low_size_f", [self.low_w as f32, self.low_h as f32]);
        gl.bind_vao(empty_vao);
        gl.draw_arrays(GL_TRIANGLES, 0, 3);

        gl.color_mask(true, true, true, true);
        gl.disable(GL_DEPTH_TEST);
        gl.depth_mask(true);
    }

    /// Joint-bilateral upsamples the premultiplied low-res RGBA into `dst_fbo` (full res,
    /// `GL_COLOR_ATTACHMENT0` only, blend ONE / ONE_MINUS_SRC_ALPHA), then restores the full viewport.
    /// Exit state: blend off, depth_mask on, depth test and cull face off.
    pub fn composite(&self, gl: &Gl, dst_fbo: GLuint, depth: &DepthSource, empty_vao: GLuint) {
        gl.bind_framebuffer(dst_fbo);
        gl.draw_buffers(&[GL_COLOR_ATTACHMENT0]);
        gl.viewport(0, 0, self.full_w as i32, self.full_h as i32);
        gl.disable(GL_DEPTH_TEST);
        gl.disable(GL_CULL_FACE);
        gl.depth_mask(false);
        gl.enable(GL_BLEND);
        gl.blend_func_separate(GL_ONE, GL_ONE_MINUS_SRC_ALPHA, GL_ZERO, GL_ONE);
        let p = self.up_prog;
        gl.use_program(p);
        gl.active_texture(0);
        gl.bind_texture(GL_TEXTURE_2D, self.color_tex);
        gl.active_texture(1);
        gl.bind_texture(GL_TEXTURE_2D, self.depth_tex);
        gl.active_texture(2);
        gl.bind_texture(GL_TEXTURE_2D, depth.tex);
        gl.u1i(p, "u_color", 0);
        gl.u1i(p, "u_low_depth", 1);
        gl.u1i(p, "u_full_depth", 2);
        gl.u2f(p, "u_full_size_f", [self.full_w as f32, self.full_h as f32]);
        gl.u2f(p, "u_low_size_f", [self.low_w as f32, self.low_h as f32]);
        gl.u2f(p, "u_depth_size_f", [depth.w as f32, depth.h as f32]);
        gl.u1f(p, "u_near", depth.near);
        gl.u1i(p, "u_ortho", depth.ortho as i32);
        gl.u1f(p, "u_sigma_rel", self.sigma_rel);
        gl.bind_vao(empty_vao);
        gl.draw_arrays(GL_TRIANGLES, 0, 3);
        gl.disable(GL_BLEND);
        gl.depth_mask(true);
        gl.active_texture(0);
    }

    pub fn destroy(&self, gl: &Gl) {
        gl.delete_framebuffer(self.fbo);
        gl.delete_texture(self.color_tex);
        gl.delete_texture(self.depth_tex);
        gl.delete_program(self.down_prog);
        gl.delete_program(self.up_prog);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reduced_size_cases() {
        assert_eq!(reduced_size(1920, 818, 0.5), (960, 409));
        assert_eq!(reduced_size(1920, 1080, 0.1), (480, 270));
        assert_eq!(reduced_size(1, 1, 0.5), (1, 1));
        assert_eq!(reduced_size(1, 1, 0.1), (1, 1));
    }

    #[test]
    fn checkerboard_keeps_nearest_on_even_texels_in_both_conventions() {
        for mode in [DepthMode::ReversedZ, DepthMode::StandardInfinite] {
            let n = 0.1;
            let q = [4.0, 1.0, 9.0, 5.0].map(|vz| mode.encode(vz, n));
            let pick = |x, y| linearize_depth(checkerboard_pick(x, y, q, mode), n, false, mode);
            assert!(
                (pick(0, 0) - 1.0).abs() < 1e-4 && (pick(1, 1) - 1.0).abs() < 1e-4,
                "{mode:?}"
            );
            assert!(
                (pick(1, 0) - 9.0).abs() < 1e-3 && (pick(0, 3) - 9.0).abs() < 1e-3,
                "{mode:?}"
            );
        }
    }

    #[test]
    fn linearize_endpoints() {
        for mode in [DepthMode::ReversedZ, DepthMode::StandardInfinite] {
            let n = 0.1;
            // standard Z keeps ~2^-24 absolute window precision, so its far view depths are coarse
            let far: &[f32] = match mode {
                DepthMode::ReversedZ => &[1e6, 1e9],
                DepthMode::StandardInfinite => &[],
            };
            for &vz in [0.1f32, 3.0, 1e3].iter().chain(far) {
                let z = linearize_depth(mode.encode(vz, n), n, false, mode);
                assert!((z - vz).abs() <= vz * 2e-3, "{mode:?} {vz} -> {z}");
            }
            assert_eq!(linearize_depth(mode.clear() as f32, n, false, mode), SKY_Z);
            // ortho: 0 at near .. 1 at the far span; empty reads as the far span
            assert!((linearize_depth(mode.clear() as f32, n, true, mode) - 1.0).abs() < 1e-6);
        }
        assert!((linearize_depth(0.3, 0.1, true, DepthMode::StandardInfinite) - 0.3).abs() < 1e-6);
        assert!((linearize_depth(0.3, 0.1, true, DepthMode::ReversedZ) - 0.7).abs() < 1e-6);
    }

    #[test]
    fn silhouette_rejects_background_taps() {
        let w = bilateral_weights(10.0, [10.0, 1000.0, 1000.0, 1000.0], [0.25; 4], 0.05);
        assert!((w[0] - 1.0).abs() < 1e-5);
        assert!(w[1] < 1e-6 && w[2] < 1e-6 && w[3] < 1e-6);
    }

    #[test]
    fn total_mismatch_falls_back_to_nearest_tap() {
        let w = bilateral_weights(10.0, [500.0, 1000.0, 800.0, 1000.0], [0.25; 4], 0.05);
        assert_eq!(w, [1.0, 0.0, 0.0, 0.0]);
    }

    #[test]
    fn equal_depths_are_pure_bilinear() {
        let b = [0.1, 0.2, 0.3, 0.4];
        let w = bilateral_weights(5.0, [5.0; 4], b, 0.05);
        for i in 0..4 {
            assert!((w[i] - b[i]).abs() < 1e-6);
        }
    }
}
