//! Passes 0 and 5-7: material keys, sky/backdrop/floor, opaque and blended geometry.
use super::*;

/// 0. Per-frame material keys / trigger-driven emission
pub(super) fn apply_paint_overrides(shot: &mut ActiveShot, input: &GpuFrameInput) {
    for mf in &input.meshes {
        if let Some(p) = mf.paint_override {
            shot.meshes[mf.static_id].paint = Some(p);
        }
    }
}

fn sky_regions(
    view: &crate::render_types::View,
    width: usize,
    height: usize,
    altitude: f32,
    [sw, sh]: [i32; 2],
) -> Vec<[i32; 4]> {
    let pi = std::f64::consts::PI;
    let min_el = f64::from(crate::film::atmosphere::sky_min_el(altitude));
    let radius = ((width as f64 * 0.5).hypot(height as f64 * 0.5) / view.focal.max(1e-9)).atan();
    let elevation = (-view.back.1).clamp(-1.0, 1.0).asin();
    let row =
        |el: f64| ((el.clamp(min_el, pi / 2.0) - min_el) / (pi / 2.0 - min_el)) * f64::from(sh);
    let y0 = ((row(elevation - radius).floor() as i32) - 2).clamp(0, sh - 1);
    let y1 = ((row(elevation + radius).ceil() as i32) + 2).clamp(1, sh);
    if elevation.abs() + radius >= pi / 2.0 {
        return vec![[0, y0, sw, y1 - y0]];
    }
    let azimuth = (-view.back.0).atan2(-view.back.2) / (2.0 * pi) + 0.5;
    let half = (radius.sin() / elevation.cos()).clamp(0.0, 1.0).asin() / (2.0 * pi);
    let mut regions = Vec::with_capacity(2);
    for shift in [-1.0, 0.0, 1.0] {
        let low = (azimuth - half + shift) * f64::from(sw);
        let high = (azimuth + half + shift) * f64::from(sw);
        let x0 = (low.floor() as i32 - 2).clamp(0, sw);
        let x1 = (high.ceil() as i32 + 2).clamp(0, sw);
        if x1 > x0 {
            regions.push([x0, y0, x1 - x0, y1 - y0]);
        }
    }
    regions
}

/// Cloud heights (m) of the bake shader: cumulus slab bottom/top, altocumulus deck, cirrus deck.
const CLOUD_LAYERS_M: [[f32; 2]; 3] = [[1200.0, 2600.0], [5800.0, 5800.0], [9500.0, 9500.0]];
/// A reused sky bake may sit this many render pixels off a fresh one (a sky texel spans several).
const SKY_REUSE_PX: f64 = 0.5;
/// Altitude drift (m) a reused bake tolerates: its fastest colour term, Mie density, moves 0.04%.
const SKY_REUSE_ALTITUDE_M: f32 = 0.5;

/// Upper bound, in render pixels, on the screen drift of any cloud when a sky baked at `anchor` is
/// shown from `origin` (both x, altitude, z in metres). `None`: no bound holds, bake again.
/// Animated clouds are the caller's to exclude.
fn sky_reuse_error_px(
    cl: &crate::film::atmosphere::CloudConfig,
    anchor: [f32; 3],
    origin: [f32; 3],
    back_y: f64,
    focal: f64,
    half_diag: f64,
) -> Option<f64> {
    use crate::film::atmosphere::sky_min_el;
    let (low, high) = (anchor[1].min(origin[1]), anchor[1].max(origin[1]));
    if high - low > SKY_REUSE_ALTITUDE_M || sky_min_el(low) != sky_min_el(high) {
        return None;
    }
    // The shader skips a layer at or under 0.01.
    let clearance = [cl.coverage, cl.alto, cl.cirrus]
        .into_iter()
        .zip(CLOUD_LAYERS_M)
        .filter(|(amount, _)| *amount > 0.01)
        // Not positive when the move crosses the layer or either end is inside it.
        .map(|(_, [bottom, top])| (bottom - high).max(low - top))
        .fold(f32::INFINITY, f32::min);
    if clearance <= 0.0 || clearance.is_infinite() {
        return None;
    }
    let moved = (0..3)
        .map(|i| f64::from(origin[i] - anchor[i]).powi(2))
        .sum::<f64>()
        .sqrt();
    // The nearest cloud a ray of this view can reach is `clearance / sin(steepest elevation)` away.
    let steepest = (back_y.clamp(-1.0, 1.0).asin().abs() + (half_diag / focal).atan())
        .min(std::f64::consts::FRAC_PI_2);
    let sine = moved * steepest.sin() / f64::from(clearance);
    // Radial pixels per radian peak at the frame corner: focal / cos^2 = focal + half_diag^2 / focal.
    (sine < 1.0).then(|| sine.asin() * (focal + half_diag * half_diag / focal))
}

#[test]
fn sky_reuse_error_bounds_real_cloud_drift_and_refuses_layer_crossings() {
    let cl = crate::film::atmosphere::CloudConfig::default();
    let (focal, half_w, half_h) = (1662.8, 960.0, 540.0); // 1080p, 60 degree horizontal field
    let half_diag = f64::hypot(half_w, half_h);
    let bound = |anchor, origin| sky_reuse_error_px(&cl, anchor, origin, 0.0, focal, half_diag);
    // Level camera looking down +z, baked at ground level; the cumulus base is 1200 m up.
    for step in [
        [0.4_f32, 0.0, 0.0],
        [0.0, 0.3, 0.0],
        [0.0, 0.0, 0.4],
        [0.25, 0.2, -0.25],
    ] {
        let limit = bound([0.0; 3], step).unwrap();
        let eye = step.map(f64::from);
        for (sx, sy) in [
            (half_w, half_h),
            (-half_w, half_h),
            (0.0, half_h),
            (300.0, 40.0),
        ] {
            // The cloud this pixel really shows from the moved eye...
            let t = (1200.0 - eye[1]) / sy;
            let p = [eye[0] + sx * t, eye[1] + sy * t, eye[2] + focal * t];
            // ...sits at this pixel of the anchor's bake.
            let drift = f64::hypot(p[0] / p[2] * focal - sx, p[1] / p[2] * focal - sy);
            assert!(drift <= limit, "{step:?} at {sx},{sy}: {drift} > {limit}");
        }
    }
    // One 24 fps frame of a 1.4 m/s walk stays far inside the tolerance; a 5 m move does not.
    assert!(bound([0.0; 3], [0.058, 0.0, 0.0]).unwrap() < SKY_REUSE_PX / 4.0);
    assert!(bound([0.0; 3], [5.0, 0.0, 0.0]).unwrap() > SKY_REUSE_PX);
    // Entering, crossing or sitting inside a layer, or leaving the altitude tolerance: no reuse.
    assert_eq!(bound([0.0, 1199.9, 0.0], [0.0, 1200.1, 0.0]), None);
    assert_eq!(bound([0.0, 2000.0, 0.0], [0.1, 2000.0, 0.0]), None);
    assert_eq!(bound([0.0, 5799.9, 0.0], [0.0, 5800.1, 0.0]), None);
    assert_eq!(bound([0.0; 3], [0.0, 2.0, 0.0]), None);
    assert!(bound([0.0, 3000.0, 0.0], [0.05, 3000.0, 0.0]).is_some());
    // No cloud layer drawn: nothing to bound, keep the exact comparison.
    let clear = crate::film::atmosphere::CloudConfig {
        coverage: 0.0,
        alto: 0.0,
        cirrus: 0.0,
        ..cl
    };
    assert_eq!(
        sky_reuse_error_px(&clear, [0.0; 3], [0.1, 0.0, 0.0], 0.0, focal, half_diag),
        None
    );
}

/// 5a. Bake the physical volumetric sky buffer if enabled; returns (use_vol_sky, sky_tonemapped).
pub(super) fn bake_vol_sky(
    gl: &Gl,
    progs: &mut Programs,
    shot: &mut ActiveShot,
    input: &GpuFrameInput,
    empty_vao: GLuint,
) -> R<(bool, bool)> {
    let film = &shot.setup.film;
    let use_vol_sky = shot.vol_sky_tex != 0;
    let sky_tonemapped = film.background_source.scene_referred();
    if let Some(atmo) = film.atmosphere
        && use_vol_sky
    {
        let animated_clouds = atmo.clouds.is_some_and(|c| c.speed != 0.0);
        let altitude = atmo.observer_altitude(input.view.eye.1);
        let origin = if atmo.clouds.is_some() {
            [input.view.eye.0 as f32, altitude, input.view.eye.2 as f32]
        } else {
            [0.0, altitude, 0.0]
        };
        let view_key = (input.view.back.a(), input.view.focal);
        // Cinematic only: a cloud bake stands in for nearby eyes while its on-screen drift from the last
        // baked origin stays under SKY_REUSE_PX. The planar pass samples this same full sky
        // at the same absolute elevation and at most the main render resolution.
        let reusable = film.cinematic && !input.view.ortho;
        let half_diag = (shot.setup.sw as f64 * 0.5).hypot(shot.setup.sh as f64 * 0.5);
        let holds = |anchor: [f32; 3]| {
            anchor == origin
                || reusable
                    && atmo.clouds.is_some_and(|cl| {
                        let (back_y, focal) = (input.view.back.1, input.view.focal);
                        sky_reuse_error_px(&cl, anchor, origin, back_y, focal, half_diag)
                            .is_some_and(|px| px <= SKY_REUSE_PX)
                    })
        };
        let stale = match shot.vol_sky {
            super::VolSky::Unbaked => true,
            super::VolSky::Full { origin: o } => !holds(o),
            super::VolSky::Region { origin: o, view } => !holds(o) || view != view_key,
        };
        if stale || animated_clouds {
            let first = shot.vol_sky == super::VolSky::Unbaked;
            let bake_prog = progs.vol_sky_bake(gl)?;
            gl.bind_framebuffer(shot.vol_sky_fbo);
            gl.draw_buffers(&[GL_COLOR_ATTACHMENT0]);
            gl.disable(GL_DEPTH_TEST);
            gl.disable(GL_CULL_FACE);
            gl.disable(GL_BLEND);
            gl.use_program(bake_prog);
            gl.active_texture(0);
            gl.bind_texture(GL_TEXTURE_3D, shot.cloud_noise_tex);
            gl.u1i(bake_prog, "u_cloud_noise_3d", 0);
            gl.u3f(bake_prog, "u_sun_dir", atmo.sun_dir);
            gl.u3f(bake_prog, "u_sun_color", atmo.sun_color_at(altitude));
            gl.u3f(bake_prog, "u_atmo_origin", origin);
            gl.u1f(
                bake_prog,
                "u_sky_min_el",
                crate::film::atmosphere::sky_min_el(altitude),
            );
            let rows = atmo.clouds.as_ref().and_then(|c| c.rule_rows.as_ref());
            gl.u1i(bake_prog, "u_weather_rules", rows.is_some() as i32);
            if let Some(data) = rows {
                gl.u1iv(bake_prog, "u_weather_rows[0]", data);
            }
            if let Some(cl) = atmo.clouds {
                gl.u1i(bake_prog, "u_has_clouds", 1);
                gl.u4f(
                    bake_prog,
                    "u_cloud_p0",
                    [cl.coverage, cl.erosion, cl.alto, cl.cirrus],
                );
                gl.u4f(
                    bake_prog,
                    "u_cloud_p1",
                    [cl.storm, cl.shadow_strength, cl.seed, input.time * cl.speed],
                );
            } else {
                gl.u1i(bake_prog, "u_has_clouds", 0);
                gl.u4f(bake_prog, "u_cloud_p0", [0.0; 4]);
                gl.u4f(bake_prog, "u_cloud_p1", [0.0; 4]);
            }
            gl.bind_vao(empty_vao);
            // The mirrored frustum can see sky outside the main view.
            let [sw, sh] = shot.sky_size;
            gl.u1i(bake_prog, "u_cloud_detail", i32::from(film.cinematic));
            gl.u2f(bake_prog, "u_sky_size", [sw as f32, sh as f32]);
            // Clip per ray only for sky maps that cannot be reused by a later camera.
            let view = &input.view;
            let mut frustum = [0.0; 4];
            if animated_clouds && film.cinematic && !view.ortho && view.focal > 0.0 {
                gl.u3f(bake_prog, "u_sky_right", view.right.a().map(|v| v as f32));
                gl.u3f(bake_prog, "u_sky_up", view.up.a().map(|v| v as f32));
                gl.u3f(bake_prog, "u_sky_back", view.back.a().map(|v| v as f32));
                let mut width = shot.setup.sw as f64;
                let height = shot.setup.sh as f64;
                if let Some(m) = film.planar_reflection.filter(|m| view.eye.1 > m.y) {
                    let extent = |v: usize| (v as f64 * m.scale).round().max(1.);
                    width = width.max(height * extent(shot.setup.w) / extent(shot.setup.h));
                    frustum[3] = 1.;
                }
                frustum[0] = (width / (2. * view.focal)) as f32;
                frustum[1] = (height / (2. * view.focal)) as f32;
                // Retain all four bilinear taps, including the azimuth seam.
                frustum[2] = std::f32::consts::TAU / sw as f32 + std::f32::consts::PI / sh as f32;
            }
            gl.u4f(bake_prog, "u_sky_frustum", frustum);
            let regions = if first || shot.setup.film.planar_reflection.is_some() {
                vec![[0, 0, sw, sh]]
            } else {
                sky_regions(
                    &input.view,
                    shot.setup.sw,
                    shot.setup.sh,
                    altitude,
                    shot.sky_size,
                )
            };
            for [x, y, w, h] in regions {
                gl.viewport(x, y, w, h);
                gl.draw_arrays(GL_TRIANGLES, 0, 3);
            }
            shot.vol_sky = if !animated_clouds
                && (first || (film.cinematic && film.planar_reflection.is_some()))
            {
                super::VolSky::Full { origin }
            } else {
                super::VolSky::Region {
                    origin,
                    view: view_key,
                }
            };
        }
    }
    Ok((use_vol_sky, sky_tonemapped))
}

/// Shot-local linear reflection buffer. No second G-buffer or CPU readback.
pub(super) struct MirrorTarget {
    fbo: GLuint,
    color: GLuint,
    depth: GLuint,
    w: usize,
    h: usize,
}

impl MirrorTarget {
    pub(super) fn create(gl: &Gl, setup: &GpuShotSetup, scale: f64) -> R<Self> {
        let extent = |v: usize| (v as f64 * scale).round().max(1.) as usize;
        let (w, h) = (extent(setup.w), extent(setup.h));
        let color = Targets::new_tex_2d(gl, GL_RGBA16F, w, h, GL_RGBA, GL_FLOAT, GL_LINEAR);
        gl.tex_param_i(
            GL_TEXTURE_2D,
            GL_TEXTURE_MIN_FILTER,
            GL_LINEAR_MIPMAP_LINEAR,
        );
        let depth = Targets::new_tex_2d(
            gl,
            GL_DEPTH_COMPONENT32F,
            w,
            h,
            GL_DEPTH_COMPONENT,
            GL_FLOAT,
            GL_NEAREST,
        );
        let fbo = gl.gen_framebuffer();
        gl.bind_framebuffer(fbo);
        gl.fbo_tex_2d(GL_COLOR_ATTACHMENT0, color);
        gl.fbo_tex_2d(GL_DEPTH_ATTACHMENT, depth);
        gl.draw_buffers(&[GL_COLOR_ATTACHMENT0]);
        let result = gl.check_framebuffer();
        gl.bind_framebuffer(0);
        let target = Self {
            fbo,
            color,
            depth,
            w,
            h,
        };
        if let Err(e) = result {
            target.destroy(gl);
            return Err(e.into());
        }
        Ok(target)
    }

    pub(super) fn destroy(self, gl: &Gl) {
        gl.delete_framebuffer(self.fbo);
        gl.delete_texture(self.color);
        gl.delete_texture(self.depth);
    }
}

impl FrameCtx<'_> {
    fn bind_planar(&self, prog: GLuint) {
        let gl = self.gl;
        let config = self
            .shot
            .setup
            .film
            .planar_reflection
            .filter(|m| self.shot.mirror.is_some() && self.input.view.eye.1 > m.y);
        let Some(m) = config else {
            // The mesh program persists across shots.
            gl.u1i(prog, "u_planar_pass", 0);
            gl.u1i(prog, "u_planar_aa", 0);
            gl.u1i(prog, "u_wet_film", 0);
            gl.u1f(prog, "u_planar_stretch", 0.);
            return;
        };
        gl.u1i(
            prog,
            "u_planar_pass",
            if self.reflected.is_some() { 1 } else { 2 },
        );
        gl.u4f(
            prog,
            "u_planar",
            [
                (m.y - self.input.origin.1) as f32,
                m.strength as f32,
                m.roughness_cutoff as f32,
                m.tolerance as f32,
            ],
        );
        gl.u1i(prog, "u_planar_tex", 10);
        gl.u1i(prog, "u_wet_film", i32::from(m.wet_film));
        gl.u1f(prog, "u_planar_stretch", m.stretch as f32);
        let aa = if m.antialias {
            self.shot.setup.ss as i32
        } else {
            0
        };
        gl.u1i(prog, "u_planar_aa", aa);
    }
}

// Negating reflected up restores a right-handed camera without changing front-face
// winding. Sampling flips screen Y back. This also preserves off-axis camera roll.
fn reflect_axes(right: V, up: V, back: V) -> (V, V, V) {
    let flip = |v: V| V(v.0, -v.1, v.2);
    (flip(right), -flip(up), flip(back))
}

#[test]
fn reflected_camera_preserves_winding_and_flips_screen_y() {
    let back = V(0.3, 0.5, 0.9).unit();
    let right = V(-0.5, 0.7, 0.1).cross(back).unit();
    let up = back.cross(right);
    let (r, u, b) = reflect_axes(right, up, back);
    let d = V(0.4, -1.2, -3.0);
    let reflected = V(d.0, -d.1, d.2);
    assert!((r.cross(u) - b).len() < 1e-12);
    assert_eq!(r.dot(reflected), right.dot(d));
    assert_eq!(u.dot(reflected), -up.dot(d));
    assert_eq!(b.dot(reflected), back.dot(d));
}

/// Planes of the mirrored view that `p` lies outside of, as bits: left, right, bottom, top and
/// behind the eye in `MESH_VS` clip space, then under `cut`, where the fragment shaders discard.
/// `view.eye`, `p` and `cut` are relative to the render origin. The slack is far above the f32
/// rounding of the shader's own transform, so a bit set here also holds on the GPU.
fn mirror_outcode(view: &crate::render_types::View, cut: f64, p: V) -> u8 {
    let (c, e) = (view.space(p), view.eye);
    let (x, y) = (c.0 * view.focal, c.1 * view.focal);
    let (hw, hh) = (view.w as f64 * 0.5, view.h as f64 * 0.5);
    let reach = p.0.abs() + p.1.abs() + p.2.abs() + e.0.abs() + e.1.abs() + e.2.abs();
    let slack = 1e-5 * (1. + reach);
    let (lx, ly) = if view.ortho {
        (hw, hh)
    } else {
        (c.2 * hw, c.2 * hh)
    };
    let (sx, sy) = (slack * (view.focal + hw), slack * (view.focal + hh));
    u8::from(x < -lx - sx)
        | (u8::from(x > lx + sx) << 1)
        | (u8::from(y < -ly - sy) << 2)
        | (u8::from(y > ly + sy) << 3)
        | (u8::from(!view.ortho && c.2 < -slack) << 4)
        | (u8::from(p.1 < cut - slack) << 5)
}

/// True when every vertex lies outside one such plane: no triangle of them can reach the mirror
/// target, however they are indexed. Stops at the first vertex that rules every plane out.
fn mirror_culls(view: &crate::render_types::View, cut: f64, pos_norms: &[[f32; 6]]) -> bool {
    let mut out = 0x3f;
    for pn in pos_norms {
        out &= mirror_outcode(view, cut, V(pn[0] as f64, pn[1] as f64, pn[2] as f64));
        if out == 0 {
            return false;
        }
    }
    !pos_norms.is_empty()
}

// Mirrored eye 2 m under the plane y = 0, looking down -z: at view depth z the frame spans
// x within +-z and y within -2 +- 0.5625 z.
#[cfg(test)]
fn mirror_test_view() -> crate::render_types::View {
    let o = V(0., 0., 0.);
    crate::render_types::View {
        target: o,
        shake: o,
        fov: 90.,
        lights: None,
        eye: V(0., -2., 0.),
        right: V(1., 0., 0.),
        up: V(0., 1., 0.),
        back: V(0., 0., 1.),
        focal: 960.,
        w: 1920,
        h: 1080,
        range: [0.1, 100.],
        actor_range: [0.1, 100.],
        near: 0.1,
        focus: 1.,
        aperture: 0.,
        ortho: false,
    }
}

#[test]
fn mirror_cull_drops_only_meshes_that_cannot_reach_the_target() {
    let view = mirror_test_view();
    let culls = |view: &crate::render_types::View, tri: [[f32; 3]; 3]| {
        mirror_culls(view, 0.01, &tri.map(|p| [p[0], p[1], p[2], 0., 0., 0.]))
    };
    // in frame, above the plane
    assert!(!culls(
        &view,
        [[0., 1., -10.], [1., 1., -10.], [0., 2., -10.]]
    ));
    // right of the frame; straddling its right edge; a vertex exactly on that edge
    assert!(culls(
        &view,
        [[11., 1., -10.], [13., 1., -10.], [12., 2., -10.]]
    ));
    assert!(!culls(
        &view,
        [[9., 1., -10.], [13., 1., -10.], [12., 2., -10.]]
    ));
    assert!(!culls(
        &view,
        [[10., 1., -10.], [13., 1., -10.], [12., 2., -10.]]
    ));
    // above the frame
    assert!(culls(
        &view,
        [[0., 5., -10.], [1., 5., -10.], [0., 6., -10.]]
    ));
    // behind the eye; crossing the eye plane into the frame
    assert!(culls(&view, [[0., 1., 5.], [1., 1., 5.], [0., 2., 5.]]));
    assert!(!culls(
        &view,
        [[0., 1., 5.], [0., 1., -10.], [1., 2., -10.]]
    ));
    // covers the frame with every vertex off screen
    assert!(!culls(
        &view,
        [[-100., -50., -10.], [100., -50., -10.], [0., 100., -10.]]
    ));
    // in frame but under the discard height; one vertex above it
    assert!(culls(
        &view,
        [[0., -0.5, -10.], [1., -0.5, -10.], [0., 0.005, -10.]]
    ));
    assert!(!culls(
        &view,
        [[0., -0.5, -10.], [1., -0.5, -10.], [0., 0.02, -10.]]
    ));
    assert!(!mirror_culls(&view, 0.01, &[]));
    // orthographic, 100 px per metre: x within +-9.6 at any depth, also behind the eye
    let ortho = crate::render_types::View {
        ortho: true,
        focal: 100.,
        ..view
    };
    assert!(culls(
        &ortho,
        [[10., 1., -10.], [12., 1., -10.], [11., 2., -10.]]
    ));
    assert!(!culls(
        &ortho,
        [[9., 1., -10.], [12., 1., -10.], [11., 2., -10.]]
    ));
    assert!(!culls(&ortho, [[0., 1., 5.], [1., 1., 5.], [0., 2., 5.]]));
}

#[test]
fn mirror_culled_triangles_have_no_visible_point() {
    let (view, cut) = (mirror_test_view(), 0.01);
    let mut seed = 1u32;
    let mut coord = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) as f32 / 16777216. * 40. - 20.
    };
    let mut culled = 0;
    for _ in 0..4000 {
        let tri: [[f32; 6]; 3] = std::array::from_fn(|_| [coord(), coord(), coord(), 0., 0., 0.]);
        if !mirror_culls(&view, cut, &tri) {
            continue;
        }
        culled += 1;
        for a in 0..=8 {
            for b in 0..=8 - a {
                let (a, b) = (a as f64 / 8., b as f64 / 8.);
                let at = |i: usize| {
                    tri[0][i] as f64 * a + tri[1][i] as f64 * b + tri[2][i] as f64 * (1. - a - b)
                };
                let p = V(at(0), at(1), at(2));
                let c = view.space(p);
                let on_screen = c.2 > 0.
                    && (c.0 * view.focal).abs() <= c.2 * 960.
                    && (c.1 * view.focal).abs() <= c.2 * 540.;
                assert!(
                    !on_screen || p.1 <= cut,
                    "culled a visible point {:?}",
                    p.a()
                );
            }
        }
    }
    assert!(culled > 100 && culled < 3900);
}

/// Reuse the current frame's geometry, lights, shadow maps, sky and origin.
/// Only draw opaque meshes here; no nested reflection, overlays, shell or post passes.
pub(super) fn mirror_pass(
    f: &mut FrameCtx,
    progs: &mut Programs,
    slots: &mut StreamSlots,
) -> R<()> {
    let (Some(target), Some(config)) = (&f.shot.mirror, f.shot.setup.film.planar_reflection) else {
        return Ok(());
    };
    let mut view = f.input.view;
    if view.eye.1 <= config.y {
        return Ok(());
    }
    view.eye.1 = 2. * config.y - view.eye.1;
    (view.right, view.up, view.back) = reflect_axes(view.right, view.up, view.back);
    view.focal *= target.h as f64 / f.shot.setup.sh as f64;
    (view.w, view.h) = (target.w, target.h);
    f.reflected = Some(view);

    let gl = f.gl;
    backdrop_floor_pass(f, progs);
    gl.scene_clip(true);
    let result = opaque_pass(f, progs, slots);
    gl.scene_clip(false);
    // A halo belongs to the reflected view too. Sample its own depth before mip generation.
    if result.is_ok() && f.input.local_lights.iter().any(|l| l.glow[1] > 0.) {
        let prog = progs.volumetric(gl)?;
        gl.bind_framebuffer(target.fbo);
        gl.fbo_tex_2d(GL_DEPTH_ATTACHMENT, 0);
        gl.disable(GL_DEPTH_TEST);
        gl.disable(GL_CULL_FACE);
        gl.enable(GL_BLEND);
        gl.blend_func_separate(GL_ONE, GL_ONE, GL_ZERO, GL_ONE);
        gl.use_program(prog);
        f.bind_lighting(prog);
        gl.active_texture(1);
        gl.bind_texture(GL_TEXTURE_2D, target.depth);
        gl.u1i(prog, "u_hdr", 1);
        gl.u1i(prog, "u_rt1", 1);
        gl.u1i(prog, "u_local_shadow_tex", 7);
        gl.u3fv(prog, "u_ll_scatter_glow", &f.ll.scatter_glow);
        gl.u1i(prog, "u_mode", 3);
        gl.u2f(prog, "u_px_scale", [1., 1.]);
        gl.bind_vao(f.empty_vao);
        gl.draw_arrays(GL_TRIANGLES, 0, 3);
        gl.disable(GL_BLEND);
        gl.bind_texture(GL_TEXTURE_2D, 0);
        gl.fbo_tex_2d(GL_DEPTH_ATTACHMENT, target.depth);
    }
    gl.bind_framebuffer(0);
    f.reflected = None;
    result?;
    gl.active_texture(10);
    gl.bind_texture(GL_TEXTURE_2D, target.color);
    gl.generate_mipmap(GL_TEXTURE_2D);
    Ok(())
}

/// 5. Scene FBO (sw x sh): Backdrop + Analytical Floor
pub(super) fn backdrop_floor_pass(f: &FrameCtx, progs: &Programs) {
    let gl = f.gl;
    let film = &f.shot.setup.film;
    let targets = f.targets;
    let use_vol_sky = f.use_vol_sky;
    if let Some(view) = f.reflected {
        gl.bind_framebuffer(f.shot.mirror.as_ref().unwrap().fbo);
        gl.draw_buffers(&[GL_COLOR_ATTACHMENT0]);
        gl.viewport(0, 0, view.w as i32, view.h as i32);
    } else {
        gl.bind_framebuffer(targets.scene_fbo);
        gl.draw_buffers(&[
            GL_COLOR_ATTACHMENT0,
            GL_COLOR_ATTACHMENT1,
            GL_COLOR_ATTACHMENT2,
            GL_COLOR_ATTACHMENT3,
            GL_COLOR_ATTACHMENT4,
            GL_COLOR_ATTACHMENT5,
        ]);
        gl.viewport(0, 0, f.shot.setup.sw as i32, f.shot.setup.sh as i32);
    }
    gl.depth_mask(true);
    gl.clear_depth(gl.depth_mode().clear());
    gl.clear(GL_DEPTH_BUFFER_BIT);
    gl.disable(GL_DEPTH_TEST);
    gl.disable(GL_CULL_FACE);
    gl.disable(GL_BLEND);

    gl.use_program(progs.backdrop_floor);
    f.bind_lighting(progs.backdrop_floor);
    rain::bind(f, progs.backdrop_floor);
    gl.u1f(
        progs.backdrop_floor,
        "u_hdri_sky_gain",
        film.hdri
            .as_ref()
            .filter(|h| h.background)
            .map_or(-1., |h| h.background_intensity as f32),
    );
    gl.u1i(progs.backdrop_floor, "u_backdrop_tex", 0);
    gl.u1i(progs.backdrop_floor, "u_dir_shadow_tex", 1);
    gl.u1i(progs.backdrop_floor, "u_env_tex", 2);
    gl.u1i(progs.backdrop_floor, "u_local_shadow_tex", 3);
    gl.u1i(progs.backdrop_floor, "u_vol_sky_tex", 4);
    gl.active_texture(0);
    gl.bind_texture(GL_TEXTURE_2D, f.shot.backdrop_tex);
    gl.active_texture(1);
    gl.bind_texture(GL_TEXTURE_2D, targets.dir_shadow_tex);
    gl.active_texture(2);
    gl.bind_texture(GL_TEXTURE_2D, f.shot.env_tex);
    gl.active_texture(3);
    gl.bind_texture(GL_TEXTURE_2D_ARRAY, targets.local_shadow_tex);
    gl.active_texture(4);
    gl.bind_texture(GL_TEXTURE_2D, f.shot.vol_sky_tex);

    gl.u1i(
        progs.backdrop_floor,
        "u_has_backdrop",
        i32::from(film.backdrop_rgba.is_some()),
    );
    gl.u1i(
        progs.backdrop_floor,
        "u_has_vol_sky",
        i32::from(use_vol_sky),
    );
    gl.u1f(
        progs.backdrop_floor,
        "u_sky_min_el",
        crate::film::atmosphere::sky_min_el(
            film.atmosphere
                .map_or(0.0, |a| a.observer_altitude(f.input.view.eye.1)),
        ),
    );
    gl.u1i(
        progs.backdrop_floor,
        "u_transparent",
        i32::from(film.transparent),
    );
    gl.u1i(
        progs.backdrop_floor,
        "u_has_floor",
        i32::from(film.floor && f.reflected.is_none()),
    );
    gl.u1f(
        progs.backdrop_floor,
        "u_floor_y",
        (film.floor_y.unwrap_or(f.shot.setup.default_floor_y) - f.input.origin.1) as f32,
    );
    let fl_lin = film.floor_color.unwrap_or([0.11, 0.12, 0.13]);
    let fl_srgb = film
        .floor_color
        .map_or([106.0 / 255.0, 109.0 / 255.0, 114.0 / 255.0], |c| {
            c.map(|v| crate::material::encode(v as f64) as f32)
        });
    gl.u3f(progs.backdrop_floor, "u_floor_color", fl_lin);
    gl.u3f(progs.backdrop_floor, "u_floor_legacy_srgb", fl_srgb);
    gl.u3f(
        progs.backdrop_floor,
        "u_scene_center",
        (f.shot.setup.center - f.input.origin).a().map(|v| v as f32),
    );
    gl.u1f(progs.backdrop_floor, "u_scene_radius", f.shot.setup.radius);

    gl.bind_vao(f.empty_vao);
    gl.draw_arrays(GL_TRIANGLES, 0, 3);
}

/// 6. Main Opaque Geometry Pass
pub(super) fn opaque_pass(f: &FrameCtx, progs: &mut Programs, slots: &mut StreamSlots) -> R<()> {
    let gl = f.gl;
    let film = &f.shot.setup.film;
    let targets = f.targets;
    let input = f.input;
    gl.enable(GL_DEPTH_TEST);
    gl.depth_func(gl.depth_mode().nearer());
    gl.depth_mask(true);
    gl.use_program(progs.mesh);
    f.bind_lighting(progs.mesh);
    f.bind_planar(progs.mesh);
    rain::bind(f, progs.mesh);
    // A PreOpaque extension may have rebound this unit after the mirror pass.
    if let Some(target) = &f.shot.mirror {
        gl.active_texture(10);
        gl.bind_texture(
            GL_TEXTURE_2D,
            if f.reflected.is_some() {
                0
            } else {
                target.color
            },
        );
    }
    gl.vertex_attrib_4f(4, [1.0, 1.0, 1.0, 1.0]);
    gl.u1iv(progs.mesh, "u_tex", &[0, 1, 2, 3, 4]);
    gl.u1i(progs.mesh, "u_dir_shadow_tex", 5);
    gl.u1i(progs.mesh, "u_env_tex", 6);
    gl.u1i(progs.mesh, "u_local_shadow_tex", 7);
    gl.u1i(progs.mesh, "u_erosion_tex", 8);
    gl.u1i(progs.mesh, "u_back_tex", 9);
    gl.active_texture(5);
    gl.bind_texture(GL_TEXTURE_2D, targets.dir_shadow_tex);
    gl.active_texture(6);
    gl.bind_texture(GL_TEXTURE_2D, f.shot.env_tex);
    gl.active_texture(7);
    gl.bind_texture(GL_TEXTURE_2D_ARRAY, targets.local_shadow_tex);
    gl.u1i(progs.mesh, "u_flat_shading", i32::from(film.shading_flat));
    gl.u1i(progs.mesh, "u_cine_specular", i32::from(film.cinematic));
    let mesh_prog = progs.mesh;
    // Cinematic mirror pass: skip meshes that the mirrored view clips or discards whole.
    let mirror_cull = f
        .reflected
        .zip(film.planar_reflection)
        .filter(|_| film.cinematic)
        .map(|(view, m)| {
            let (plane, tol) = (m.y - input.origin.1, m.tolerance);
            (
                crate::render_types::View {
                    eye: view.eye - input.origin,
                    ..view
                },
                // u_planar.x + u_planar.w, lowered past the f32 rounding of that sum
                plane + tol - 1e-5 * (1. + plane.abs() + tol.abs()),
            )
        });
    for (mf_idx, mf) in input.meshes.iter().enumerate() {
        if mf.blended_indices.is_some()
            || mirror_cull
                .as_ref()
                .is_some_and(|(view, cut)| mirror_culls(view, *cut, &mf.pos_norms))
        {
            continue;
        }
        draw_mesh(f, mesh_prog, slots, mf_idx, mf, false);
    }
    if f.reflected.is_none() {
        draw_dynamic_shells(f, progs)?;
    }
    draw_terrain(f, mesh_prog);
    draw_instance_groups(f, progs)
}

fn draw_dynamic_shells(f: &FrameCtx, progs: &mut Programs) -> R<()> {
    let gl = f.gl;
    let input = f.input;
    let mesh_prog = progs.mesh;
    let has_dynamic_shells = input.meshes.iter().any(|mf| {
        mf.blended_indices.is_none()
            && mf.shell_state.is_some()
            && f.shot
                .meshes
                .get(mf.static_id)
                .is_some_and(|um| um.shell_vbo != 0 && um.shell_meta.is_some())
    });
    if has_dynamic_shells {
        let shell_prog = progs.shell_scene(gl)?;
        gl.use_program(shell_prog);
        f.bind_lighting(shell_prog);
        gl.disable(GL_CULL_FACE);
        gl.enable(GL_DEPTH_TEST);
        gl.depth_func(gl.depth_mode().nearer());
        gl.depth_mask(true);
        gl.disable(GL_BLEND);

        for mf in &input.meshes {
            if mf.blended_indices.is_some() {
                continue;
            }
            let Some(st) = mf.shell_state else {
                continue;
            };
            let um = &f.shot.meshes[mf.static_id];
            let Some(meta) = um.shell_meta else {
                continue;
            };
            if um.shell_vbo == 0 || um.index_count == 0 {
                continue;
            }
            let active_paint = mf.paint_override.as_ref().or(um.paint.as_ref());
            let mat_rgb = if let Some(c) = mf.mat_mod.color {
                c
            } else if let Some(p) = active_paint {
                [p.factor[0] as f32, p.factor[1] as f32, p.factor[2] as f32]
            } else {
                [0.74, 0.65, 0.49]
            };
            let mask_id_raw = (1 + mf.node_offset + um.node).wrapping_mul(0x9e3779);
            let mask_rgb = [
                ((mask_id_raw) & 0xFF) as f32 / 255.0,
                ((mask_id_raw >> 8) & 0xFF) as f32 / 255.0,
                ((mask_id_raw >> 16) & 0xFF) as f32 / 255.0,
            ];
            let mid_u16 = (((mf.node_offset + um.node) % 65534) + 1) as f32;

            gl.u1i(shell_prog, "u_layers", st.layers as i32);
            gl.u1f(shell_prog, "u_length", meta.length);
            gl.u1f(shell_prog, "u_density", meta.density);
            gl.u1f(shell_prog, "u_clump", meta.clump);
            gl.u1f(shell_prog, "u_taper", meta.taper);
            gl.u1f(shell_prog, "u_curl", meta.curl);
            gl.u3f(shell_prog, "u_flow", meta.flow);
            gl.u3f(shell_prog, "u_gravity", meta.gravity);
            gl.u1f(shell_prog, "u_ao", meta.ao);
            gl.u3f(shell_prog, "u_base_color", meta.base_color);
            gl.u3f(shell_prog, "u_tip_color", meta.tip_color);
            gl.u3f(shell_prog, "u_mat_base_rgb", mat_rgb);
            gl.u1f(shell_prog, "u_material_tint", st.material_tint);
            gl.u1f(shell_prog, "u_coord_scale", meta.coord_scale);
            gl.u1f(shell_prog, "u_seed", (meta.seed % 10_000) as f32);
            gl.u1i(shell_prog, "u_has_uv", i32::from(meta.has_uv));

            gl.u3f(shell_prog, "u_pivot", st.pivot);
            gl.u3f(shell_prog, "u_rot_x", st.rot_cols[0]);
            gl.u3f(shell_prog, "u_rot_y", st.rot_cols[1]);
            gl.u3f(shell_prog, "u_rot_z", st.rot_cols[2]);
            gl.u3f(shell_prog, "u_inertia_lin", st.inertia_lin);
            gl.u3f(shell_prog, "u_inertia_ang", st.inertia_ang);
            gl.u3f(shell_prog, "u_wind", st.wind);
            gl.u1f(shell_prog, "u_wind_gust", st.wind_gust);
            gl.u1f(shell_prog, "u_wind_freq", st.wind_freq);
            gl.u1f(shell_prog, "u_time", st.time);
            gl.u3f(shell_prog, "u_mask_rgb", mask_rgb);
            gl.u1f(shell_prog, "u_mask_id", mid_u16);
            gl.u1f(
                shell_prog,
                "u_hero_mask",
                if mf.node_offset == f.shot.setup.hero_node_offset {
                    1.0
                } else {
                    0.0
                },
            );

            gl.bind_vao(um.vao);
            gl.bind_buffer(GL_ELEMENT_ARRAY_BUFFER, um.ebo);
            gl.draw_elements_instanced_u32(GL_TRIANGLES, um.index_count as i32, st.layers as i32);
        }
        gl.use_program(mesh_prog);
    }
    Ok(())
}

fn draw_terrain(f: &FrameCtx, mesh_prog: GLuint) {
    let gl = f.gl;
    if !f.shot.setup.terrain_mesh_ids.is_empty() {
        let default_mod = GpuFrameMatMod {
            opacity: 1.0,
            uv_offset: [0.0, 0.0],
            uv_scale: [1.0, 1.0],
            alpha_cutoff: None,
            color: None,
            emissive: None,
            erosion: None,
            unlit: None,
            custom_uniforms: Vec::new(),
        };
        gl.enable(GL_CULL_FACE);
        gl.cull_face(GL_BACK);
        gl.front_face(GL_CCW);
        // terrain buffers are static world positions; everything else in mesh_prog is relative
        gl.u3f(
            mesh_prog,
            "u_static_offset",
            (-f.input.origin).a().map(|v| v as f32),
        );
        for &sid in &f.shot.setup.terrain_mesh_ids {
            let um = &f.shot.meshes[sid];
            bind_mesh_material(f, mesh_prog, um, &default_mod, false, [0.0; 3], 0.0, 0.0);
            gl.bind_vao(um.vao);
            gl.bind_buffer(GL_ELEMENT_ARRAY_BUFFER, um.ebo);
            gl.draw_elements_u32(GL_TRIANGLES, um.index_count as i32);
        }
        gl.u3f(mesh_prog, "u_static_offset", [0.0; 3]);
    }
}

fn draw_instance_groups(f: &FrameCtx, progs: &mut Programs) -> R<()> {
    let gl = f.gl;
    let film = &f.shot.setup.film;
    let targets = f.targets;
    let input = f.input;
    let mesh_prog = progs.mesh;
    let has_inst = !f.shot.inst_groups.is_empty();
    let inst_prog = if has_inst {
        Some(progs.mesh_instanced(gl)?)
    } else {
        None
    };
    if let Some(inst_prog) = inst_prog {
        let default_mod = GpuFrameMatMod {
            opacity: 1.0,
            uv_offset: [0.0, 0.0],
            uv_scale: [1.0, 1.0],
            alpha_cutoff: None,
            color: None,
            emissive: None,
            erosion: None,
            unlit: None,
            custom_uniforms: Vec::new(),
        };
        gl.use_program(inst_prog);
        f.bind_lighting(inst_prog);
        f.bind_planar(inst_prog);
        rain::bind(f, inst_prog);
        gl.vertex_attrib_4f(4, [1.0, 1.0, 1.0, 1.0]);
        gl.u1iv(inst_prog, "u_tex", &[0, 1, 2, 3, 4]);
        gl.u1i(inst_prog, "u_dir_shadow_tex", 5);
        gl.u1i(inst_prog, "u_env_tex", 6);
        gl.u1i(inst_prog, "u_local_shadow_tex", 7);
        gl.u1i(inst_prog, "u_erosion_tex", 8);
        gl.u1i(inst_prog, "u_back_tex", 9);
        gl.active_texture(5);
        gl.bind_texture(GL_TEXTURE_2D, targets.dir_shadow_tex);
        gl.active_texture(6);
        gl.bind_texture(GL_TEXTURE_2D, f.shot.env_tex);
        gl.active_texture(7);
        gl.bind_texture(GL_TEXTURE_2D_ARRAY, targets.local_shadow_tex);
        gl.u1i(inst_prog, "u_flat_shading", i32::from(film.shading_flat));
        gl.u1i(inst_prog, "u_cine_specular", i32::from(film.cinematic));
        for (gi, ig) in f.shot.inst_groups.iter().enumerate() {
            if ig.instance_count == 0 {
                continue;
            }
            gl.u4f(
                inst_prog,
                "u_wind_params",
                [
                    ig.wind_sway,
                    input.time,
                    1.8,
                    (ig.crown_center_ext[3] * 2.0).max(0.5),
                ],
            );
            let mut crown = ig.crown_center_ext;
            if !ig.crown_shadow {
                crown[3] = 0.0;
            }
            gl.u4f(inst_prog, "u_crown_ext", crown);
            for um in &ig.meshes {
                if um.double_sided {
                    gl.disable(GL_CULL_FACE);
                } else {
                    gl.enable(GL_CULL_FACE);
                    gl.cull_face(GL_BACK);
                    gl.front_face(GL_CCW);
                }
                let mask_id_raw = (5000 + gi * 32 + um.node).wrapping_mul(0x9e3779);
                let mask_rgb = [
                    ((mask_id_raw) & 0xFF) as f32 / 255.0,
                    ((mask_id_raw >> 8) & 0xFF) as f32 / 255.0,
                    ((mask_id_raw >> 16) & 0xFF) as f32 / 255.0,
                ];
                bind_mesh_material(f, inst_prog, um, &default_mod, false, mask_rgb, 0.0, 0.0);
                // shortcut: leaves without the foliage shader count only when double-sided or alpha-cut;
                // tag closed opaque blobs, because nothing tells them apart from a trunk.
                let leaf = um
                    .paint
                    .as_ref()
                    .is_some_and(|p| !p.timber && (um.double_sided || p.cut > 0.0));
                gl.u1i(
                    inst_prog,
                    "u_crown_leaf",
                    i32::from(ig.crown_shadow && leaf),
                );
                gl.bind_vao(um.vao);
                gl.bind_buffer(GL_ELEMENT_ARRAY_BUFFER, um.ebo);
                gl.draw_elements_instanced_u32(
                    GL_TRIANGLES,
                    um.index_count as i32,
                    ig.instance_count as i32,
                );
            }
        }
        gl.use_program(mesh_prog);
    }
    Ok(())
}

/// 7. Depth-sorted BLEND Geometry Pass
pub(super) fn blend_pass(f: &FrameCtx, mesh_prog: GLuint, slots: &mut StreamSlots) {
    let gl = f.gl;
    let input = f.input;
    let has_blends = input.meshes.iter().any(|mf| mf.blended_indices.is_some());
    if has_blends {
        gl.draw_buffers(&[GL_COLOR_ATTACHMENT0]);
        gl.depth_mask(false);
        gl.depth_func(gl.depth_mode().nearer_or_equal());
        gl.enable(GL_BLEND);
        gl.blend_equation(GL_FUNC_ADD);
        gl.blend_func_separate(
            GL_SRC_ALPHA,
            GL_ONE_MINUS_SRC_ALPHA,
            GL_ONE,
            GL_ONE_MINUS_SRC_ALPHA,
        );
        let mut blend_order: Vec<(usize, f32)> = input
            .meshes
            .iter()
            .enumerate()
            .filter(|(_, mf)| mf.blended_indices.is_some())
            .map(|(idx, mf)| (idx, mf.sort_depth))
            .collect();
        blend_order.sort_unstable_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        for (idx, _) in blend_order {
            draw_mesh(f, mesh_prog, slots, idx, &input.meshes[idx], true);
        }
        gl.disable(GL_BLEND);
        gl.depth_mask(true);
        gl.depth_func(gl.depth_mode().nearer());
    }
}

fn bind_npr(
    gl: &Gl,
    film: &GpuFilmConfig,
    prog: GLuint,
    finish_opt: Option<&crate::material::GpuFinishDesc>,
) {
    let mut npr = if film.npr.active() {
        film.npr
    } else {
        crate::material::NprStyle::default()
    };
    if let Some(fin) = finish_opt {
        fin.npr.apply_to(&mut npr);
    }
    let (rmode, rb, rp1, rtint) = match npr.ramp {
        RampMode::None => (0, 3.0f32, 0.08f32, [0.45f32, 0.48, 0.62]),
        RampMode::Cel {
            bands,
            softness,
            shadow_tint,
        } => (
            1,
            bands as f32,
            softness as f32,
            shadow_tint.map(|v| v as f32),
        ),
        RampMode::InkWash {
            bands,
            bleed,
            paper_warmth,
        } => (
            2,
            bands as f32,
            bleed as f32,
            [paper_warmth as f32, 0.0, 0.0],
        ),
    };
    gl.u1i(prog, "u_npr_ramp", rmode);
    gl.u1f(prog, "u_npr_bands", rb);
    gl.u1f(prog, "u_npr_param1", rp1);
    gl.u3f(prog, "u_npr_tint", rtint);
    gl.u4f(
        prog,
        "u_npr_rim",
        [
            npr.rim_strength as f32,
            npr.rim_power as f32,
            npr.rim_backlit as f32,
            0.0,
        ],
    );
    gl.u3f(prog, "u_npr_rim_col", npr.rim_color.map(|v| v as f32));
    gl.u1f(prog, "u_npr_sss_wrap", npr.sss_wrap as f32);
    gl.u3f(prog, "u_npr_sss_col", npr.sss_color.map(|v| v as f32));
}

fn bind_mesh_material(
    f: &FrameCtx,
    prog: GLuint,
    um: &UploadedMesh,
    mat_mod: &GpuFrameMatMod,
    is_blend: bool,
    mask_rgb: [f32; 3],
    mid_u16: f32,
    hero_mask: f32,
) {
    let gl = f.gl;
    let film = &f.shot.setup.film;
    let mc = mat_mod.color.unwrap_or([0.0; 3]);
    let me = mat_mod.emissive.unwrap_or([0.0; 3]);
    gl.u3f(prog, "u_mask_rgb", mask_rgb);
    gl.u1f(prog, "u_mask_id", mid_u16);
    gl.u1f(prog, "u_hero_mask", hero_mask);
    gl.u1i(prog, "u_is_blend", i32::from(is_blend));
    gl.u1f(prog, "u_mat_opacity", mat_mod.opacity);
    gl.u2f(prog, "u_uv_offset", mat_mod.uv_offset);
    gl.u2f(prog, "u_uv_scale", mat_mod.uv_scale);
    gl.u4f(
        prog,
        "u_mat_color",
        [
            mc[0],
            mc[1],
            mc[2],
            if mat_mod.color.is_some() { 1.0 } else { 0.0 },
        ],
    );
    gl.u4f(
        prog,
        "u_mat_emit",
        [
            me[0],
            me[1],
            me[2],
            if mat_mod.emissive.is_some() { 1.0 } else { 0.0 },
        ],
    );

    let mut has_tex = [0i32; 5];
    let mut tex_uv = [0i32; 5];
    if let Some(ref paint) = um.paint {
        let mut em = paint.emission;
        if let Some(fin) = paint.finish
            && let Some(fe) = fin.emission
        {
            em = fe;
        }
        let emits =
            (film.ao || film.contact) && (em.iter().any(|&c| c > 0.0) || paint.maps[4].is_some());
        gl.u1i(prog, "u_is_emitter", i32::from(emits));
        gl.u1f(
            prog,
            "u_alpha_cut",
            mat_mod.alpha_cutoff.unwrap_or(paint.cut as f32),
        );
        gl.u1f(prog, "u_depth_bias_m", paint.depth_bias_m as f32);
        gl.u1i(
            prog,
            "u_unlit",
            i32::from(mat_mod.unlit.unwrap_or(paint.unlit)),
        );
        if let Some(er_id) = paint.erosion_image
            && let Some(&(tid, _)) = f.shot.gltf_tex.get(&(um.actor_idx, er_id))
        {
            gl.active_texture(8);
            gl.bind_texture(GL_TEXTURE_2D, tid);
            gl.tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_REPEAT);
            gl.tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_REPEAT);
            gl.u1i(prog, "u_has_erosion", 1);
            gl.u4f(
                prog,
                "u_erosion_params",
                [
                    mat_mod.erosion.unwrap_or(paint.erosion as f32),
                    paint.erosion_softness.max(1e-4) as f32,
                    paint.edge_width as f32,
                    if paint.edge_color.is_some() { 1.0 } else { 0.0 },
                ],
            );
            gl.u3f(
                prog,
                "u_edge_color",
                paint.edge_color.unwrap_or([0.0; 3]).map(|v| v as f32),
            );
        } else {
            gl.u1i(prog, "u_has_erosion", 0);
            gl.u4f(prog, "u_erosion_params", [0.0; 4]);
            gl.u3f(prog, "u_edge_color", [0.0; 3]);
        }
        if let Some(bk_id) = paint.back_image
            && let Some(&(tid, _)) = f.shot.gltf_tex.get(&(um.actor_idx, bk_id))
        {
            gl.active_texture(9);
            gl.bind_texture(GL_TEXTURE_2D, tid);
            gl.tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE);
            gl.tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);
            gl.u1i(prog, "u_has_back_tex", 1);
        } else {
            gl.u1i(prog, "u_has_back_tex", 0);
        }
        if let Some(b) = paint.alpha_bands {
            gl.u4f(
                prog,
                "u_alpha_bands",
                [b[0] as f32, b[1] as f32, b[2] as f32, 1.0],
            );
        } else {
            gl.u4f(prog, "u_alpha_bands", [0.0; 4]);
        }
        gl.u4f(prog, "u_base_factor", paint.factor.map(|v| v as f32));
        gl.u4f(prog, "u_legacy_factor", paint.legacy.map(|v| v as f32));
        gl.u1f(prog, "u_metallic", paint.metallic as f32);
        gl.u1f(prog, "u_rough", paint.rough as f32);
        gl.u3f(prog, "u_emission", paint.emission.map(|v| v as f32));
        gl.u1i(prog, "u_is_timber", i32::from(paint.timber));
        gl.u1f(prog, "u_norm_scale", paint.scale as f32);
        gl.u1f(prog, "u_ao_tex_strength", paint.strength as f32);

        for (slot, m_opt) in paint.maps.iter().enumerate() {
            if let Some(m) = m_opt
                && let Some(&(tid, _)) = f.shot.gltf_tex.get(&(um.actor_idx, m.image))
            {
                has_tex[slot] = 1;
                tex_uv[slot] = m.uv as i32;
                gl.active_texture(slot as u32);
                gl.bind_texture(GL_TEXTURE_2D, tid);
                let wrap_mode = |w: usize| match w {
                    33071 => GL_CLAMP_TO_EDGE,
                    33648 => GL_MIRRORED_REPEAT,
                    _ => GL_REPEAT,
                };
                gl.tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, wrap_mode(m.wrap[0]));
                gl.tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, wrap_mode(m.wrap[1]));
            }
        }
        gl.u1iv(prog, "u_has_tex", &has_tex);
        gl.u1iv(prog, "u_tex_uv", &tex_uv);

        if let Some(fin) = paint.finish {
            gl.u1i(prog, "u_proc_shader", fin.shader_id as i32);
            let c = fin.color.unwrap_or([0.0; 3]);
            gl.u4f(
                prog,
                "u_proc_color",
                [
                    c[0] as f32,
                    c[1] as f32,
                    c[2] as f32,
                    if fin.color.is_some() { 1.0 } else { 0.0 },
                ],
            );
            let sc = fin.secondary_color.unwrap_or([0.0; 3]);
            gl.u4f(
                prog,
                "u_proc_sec_color",
                [
                    sc[0] as f32,
                    sc[1] as f32,
                    sc[2] as f32,
                    if fin.secondary_color.is_some() {
                        1.0
                    } else {
                        0.0
                    },
                ],
            );
            let fe = fin.emission.unwrap_or([0.0; 3]);
            gl.u4f(
                prog,
                "u_proc_emit",
                [
                    fe[0] as f32,
                    fe[1] as f32,
                    fe[2] as f32,
                    if fin.emission.is_some() { 1.0 } else { 0.0 },
                ],
            );
            gl.u4f(
                prog,
                "u_proc_params0",
                [
                    // -1 = the shader keeps the material's own value
                    fin.rough.map_or(-1.0, |r| r as f32),
                    fin.metal.map_or(-1.0, |m| m as f32),
                    fin.strength as f32,
                    fin.scale as f32,
                ],
            );
            gl.u4f(
                prog,
                "u_proc_params1",
                [
                    fin.sheen as f32,
                    fin.wear as f32,
                    fin.wetness as f32,
                    fin.dado_height as f32,
                ],
            );
            gl.u1f(prog, "u_glint_cap", fin.glint_cap.unwrap_or(0.0) as f32);
            bind_npr(gl, film, prog, Some(&fin));
        } else {
            gl.u1i(prog, "u_proc_shader", -1);
            gl.u1f(prog, "u_glint_cap", 0.0);
            bind_npr(gl, film, prog, None);
        }
    } else {
        gl.u1f(prog, "u_glint_cap", 0.0);
        gl.u1i(
            prog,
            "u_is_emitter",
            i32::from(
                (film.ao || film.contact)
                    && mat_mod.emissive.is_some_and(|e| e.iter().any(|&c| c > 0.0)),
            ),
        );
        gl.u1f(prog, "u_alpha_cut", mat_mod.alpha_cutoff.unwrap_or(0.0));
        gl.u1f(prog, "u_depth_bias_m", 0.0);
        gl.u1i(prog, "u_unlit", i32::from(mat_mod.unlit.unwrap_or(false)));
        gl.u1i(prog, "u_has_erosion", 0);
        gl.u4f(prog, "u_erosion_params", [0.0; 4]);
        gl.u3f(prog, "u_edge_color", [0.0; 3]);
        gl.u1i(prog, "u_has_back_tex", 0);
        gl.u4f(prog, "u_alpha_bands", [0.0; 4]);
        gl.u4f(prog, "u_base_factor", [0.74, 0.65, 0.49, 1.0]);
        gl.u4f(
            prog,
            "u_legacy_factor",
            [223.0 / 255.0, 211.0 / 255.0, 185.0 / 255.0, 1.0],
        );
        gl.u1f(prog, "u_metallic", 0.0);
        gl.u1f(prog, "u_rough", 0.75);
        gl.u3f(prog, "u_emission", [0.0, 0.0, 0.0]);
        gl.u1i(prog, "u_is_timber", 0);
        gl.u1f(prog, "u_norm_scale", 1.0);
        gl.u1f(prog, "u_ao_tex_strength", 1.0);
        gl.u1iv(prog, "u_has_tex", &has_tex);
        gl.u1iv(prog, "u_tex_uv", &tex_uv);
        gl.u1i(prog, "u_proc_shader", -1);
        bind_npr(gl, film, prog, None);
    }
}

fn draw_mesh(
    f: &FrameCtx,
    mesh_prog: GLuint,
    slots: &mut StreamSlots,
    mf_idx: usize,
    mf: &GpuMeshFrame,
    is_blend: bool,
) {
    let gl = f.gl;
    let film = &f.shot.setup.film;
    let targets = f.targets;
    let input = f.input;
    slots.upload_pos(gl, &f.shot.meshes, mf_idx, mf);
    let um = &f.shot.meshes[mf.static_id];
    let custom = um
        .paint
        .as_ref()
        .and_then(|p| p.custom_shader_idx)
        .and_then(|sidx| f.shot.custom_progs.get(&(um.actor_idx, sidx)))
        .map(|cp| (cp, &f.shot.setup.custom_shaders[cp.spec].2));
    if custom
        .and_then(|(_, spec)| spec.double_sided)
        .unwrap_or(um.double_sided)
    {
        gl.disable(GL_CULL_FACE);
    } else {
        gl.enable(GL_CULL_FACE);
        gl.cull_face(GL_BACK);
        gl.front_face(if mf.winding >= 0.0 { GL_CCW } else { GL_CW });
    }
    let mask_id_raw = (1 + mf.node_offset + um.node).wrapping_mul(0x9e3779);
    let mask_rgb = [
        ((mask_id_raw) & 0xFF) as f32 / 255.0,
        ((mask_id_raw >> 8) & 0xFF) as f32 / 255.0,
        ((mask_id_raw >> 16) & 0xFF) as f32 / 255.0,
    ];
    let mid_u16 = (((mf.node_offset + um.node) % 65534) + 1) as f32;
    if let Some(ref paint) = um.paint
        && let Some((cp, spec)) = custom
    {
        let cprog = cp.prog;
        let mut em = paint.emission;
        if let Some(fin) = paint.finish
            && let Some(fe) = fin.emission
        {
            em = fe;
        }
        // material_keys / proximity_triggers reach custom shaders through the patched paint; a VFX mesh
        // instance tint (mat_mod.color) still wins.
        let driven = mf.paint_override.is_some();
        let (mc, mc_on) = match mf.mat_mod.color {
            Some(c) => (c, true),
            None => (std::array::from_fn(|i| paint.factor[i] as f32), driven),
        };
        let me = em.map(|c| c as f32);
        let emits =
            (film.ao || film.contact) && (em.iter().any(|&c| c > 0.0) || paint.maps[4].is_some());
        gl.use_program(cprog);
        if cp.lit {
            f.bind_lighting(cprog);
            // both geometry passes keep the environment on unit 6 and the local shadow array on 7
            gl.u1i(cprog, "u_env_tex", 6);
            gl.u1i(cprog, "u_local_shadow_tex", 7);
            gl.u1i(cprog, "u_dir_shadow_tex", 8);
            gl.active_texture(8);
            gl.bind_texture(GL_TEXTURE_2D, targets.dir_shadow_tex);
        } else {
            f.set_view_uniforms(cprog);
        }
        f.bind_planar(cprog);
        gl.u1f(cprog, "u_time", input.time);
        gl.u1i(cprog, "u_frame", input.frame as i32);
        gl.u1f(cprog, "u_depth_bias_m", paint.depth_bias_m as f32);
        gl.u1f(cprog, "u_mat_opacity", mf.mat_mod.opacity);
        gl.u2f(cprog, "u_uv_offset", mf.mat_mod.uv_offset);
        gl.u2f(cprog, "u_uv_scale", mf.mat_mod.uv_scale);
        gl.u4f(
            cprog,
            "u_mat_color",
            [mc[0], mc[1], mc[2], if mc_on { 1.0 } else { 0.0 }],
        );
        gl.u4f(
            cprog,
            "u_mat_emit",
            [me[0], me[1], me[2], if driven { 1.0 } else { 0.0 }],
        );
        gl.u1i(cprog, "u_pbr", i32::from(film.pbr));
        gl.u1i(cprog, "u_is_blend", i32::from(is_blend));
        gl.u3f(cprog, "u_mask_rgb", mask_rgb);
        gl.u1f(cprog, "u_mask_id", mid_u16);
        gl.u1f(
            cprog,
            "u_hero_mask",
            if mf.node_offset == f.shot.setup.hero_node_offset {
                1.0
            } else {
                0.0
            },
        );
        gl.u1i(cprog, "u_is_emitter", i32::from(emits));

        gl.u1i(cprog, "u_base_tex", 0);
        if let Some(m) = paint.maps[0]
            && let Some(&(tid, _)) = f.shot.gltf_tex.get(&(um.actor_idx, m.image))
        {
            gl.u1i(cprog, "u_has_base_tex", 1);
            gl.active_texture(0);
            gl.bind_texture(GL_TEXTURE_2D, tid);
        } else {
            gl.u1i(cprog, "u_has_base_tex", 0);
        }
        let mut has_custom = [0i32; 4];
        gl.u1i(cprog, "u_tex0", 1);
        gl.u1i(cprog, "u_tex1", 2);
        gl.u1i(cprog, "u_tex2", 3);
        gl.u1i(cprog, "u_tex3", 4);
        for (slot, img_opt) in paint.custom_tex_images.iter().enumerate() {
            if let Some(img_id) = img_opt
                && let Some(&(tid, _)) = f.shot.gltf_tex.get(&(um.actor_idx, *img_id))
            {
                has_custom[slot] = 1;
                gl.active_texture((slot + 1) as u32);
                gl.bind_texture(GL_TEXTURE_2D, tid);
                gl.tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_REPEAT);
                gl.tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_REPEAT);
            }
        }
        gl.u1iv(cprog, "u_has_custom_tex", &has_custom);
        gl.u1i(cprog, "u_scene_rt1", 5);
        if is_blend {
            gl.active_texture(5);
            gl.bind_texture(GL_TEXTURE_2D, targets.scene_rts[1]);
        }

        for (uname, uval) in &spec.uniforms {
            gl.set_custom_uniform(cprog, uname, uval.as_slice());
        }
        for (uname, uval) in &mf.mat_mod.custom_uniforms {
            gl.set_custom_uniform(cprog, uname, uval.as_slice());
        }

        gl.depth_mask(spec.depth_write);
        if !spec.depth_test {
            gl.depth_func(GL_ALWAYS);
        }
        if is_blend && spec.blend == CustomBlend::Add {
            gl.blend_func_separate(GL_SRC_ALPHA, GL_ONE, GL_ZERO, GL_ONE);
        }

        draw_mesh_indices(f, um, mf, mf_idx, is_blend, slots);

        if !spec.depth_test {
            let mode = gl.depth_mode();
            gl.depth_func(if is_blend {
                mode.nearer_or_equal()
            } else {
                mode.nearer()
            });
        }
        if is_blend && spec.blend == CustomBlend::Add {
            gl.blend_func_separate(
                GL_SRC_ALPHA,
                GL_ONE_MINUS_SRC_ALPHA,
                GL_ONE,
                GL_ONE_MINUS_SRC_ALPHA,
            );
        }
        gl.depth_mask(!is_blend);
        gl.use_program(mesh_prog);
        gl.active_texture(5);
        gl.bind_texture(GL_TEXTURE_2D, targets.dir_shadow_tex);
        return;
    }

    bind_mesh_material(
        f,
        mesh_prog,
        um,
        &mf.mat_mod,
        is_blend,
        mask_rgb,
        mid_u16,
        if mf.node_offset == f.shot.setup.hero_node_offset {
            1.0
        } else {
            0.0
        },
    );

    draw_mesh_indices(f, um, mf, mf_idx, is_blend, slots);
}

/// Keep full geometry until each omitted margin fits a one-pixel error budget of `view`.
/// Same bound as `View::px_world`, squared and relative to the render origin, which cancels in `err`.
fn leaf_lod_fits(
    view: &crate::render_types::View,
    origin: V,
    pos_norms: &[[f32; 6]],
    probes: &[[u32; 3]],
) -> bool {
    let eye = view.eye - origin;
    let focal2 = view.focal.max(1e-6).powi(2);
    probes.iter().all(|q| {
        let [a, b, c] = q.map(|i| {
            let p = pos_norms[i as usize];
            V(p[0] as f64, p[1] as f64, p[2] as f64)
        });
        let err = b - (a + c) * 0.5;
        let depth = if view.ortho {
            1.0
        } else {
            (eye - b).dot(view.back).max(0.01)
        };
        err.dot(err) * focal2 <= depth * depth
    })
}

#[test]
fn leaf_lod_budget_is_one_pixel_of_the_drawn_view() {
    let origin = V(100., 50., -30.);
    // Main eye 2 m above the plane y = 0, pitched up; the leaf hangs above the plane.
    let (right, back) = (V(1., 0., 0.), V(0., -0.6, 0.8));
    let main = crate::render_types::View {
        eye: V(0., 2., 0.) + origin,
        right,
        up: back.cross(right),
        back,
        ..mirror_test_view()
    };
    let (r, u, b) = reflect_axes(main.right, main.up, main.back);
    let mirror = crate::render_types::View {
        eye: V(0., -2., 0.) + origin,
        right: r,
        up: u,
        back: b,
        ..main
    };
    let ortho = crate::render_types::View {
        ortho: true,
        focal: 100.,
        ..main
    };
    let fits = |view: &crate::render_types::View, err: f64| {
        let leaf = [[0., 0.5], [err as f32, 1.], [0., 1.5]].map(|[x, y]| [x, y, -10., 0., 0., 0.]);
        leaf_lod_fits(view, origin, &leaf, &[[0, 1, 2]])
    };
    for view in [main, mirror, ortho] {
        let px = view.px_world(V(0., 1., -10.) + origin);
        assert!(fits(&view, 0.99 * px));
        assert!(!fits(&view, 1.01 * px));
    }
    // The mirrored eye is nearer (6.2 m against 7.4 m), so it needs full geometry sooner.
    assert!(fits(&main, 0.007));
    assert!(!fits(&mirror, 0.007));
}

fn draw_mesh_indices(
    f: &FrameCtx,
    um: &UploadedMesh,
    mf: &GpuMeshFrame,
    mf_idx: usize,
    is_blend: bool,
    slots: &mut StreamSlots,
) {
    let gl = f.gl;
    gl.bind_vao(um.vao);
    if is_blend {
        if let Some(ref bidx) = mf.blended_indices {
            gl.bind_buffer(GL_ELEMENT_ARRAY_BUFFER, um.blend_ebo);
            if slots.blend[mf.static_id] != mf_idx {
                gl.buffer_data_empty(GL_ELEMENT_ARRAY_BUFFER, bidx.len() * 4, GL_STREAM_DRAW);
                gl.buffer_sub_data_slice(GL_ELEMENT_ARRAY_BUFFER, 0, bidx);
                slots.blend[mf.static_id] = mf_idx;
            }
            gl.draw_elements_u32(GL_TRIANGLES, bidx.len() as i32);
        }
    } else {
        let view = f.reflected.as_ref().unwrap_or(&f.input.view);
        let foliage = mf
            .paint_override
            .as_ref()
            .or(um.paint.as_ref())
            .and_then(|p| p.finish)
            .is_some_and(|fin| fin.shader_id == 14);
        if let Some((coarse_ebo, lod)) = um.leaf_lod.as_ref().filter(|_| foliage) {
            let fits =
                |probes: &[[u32; 3]]| leaf_lod_fits(view, f.input.origin, &mf.pos_norms, probes);
            for (coarse, range) in lod.runs(fits) {
                gl.bind_buffer(
                    GL_ELEMENT_ARRAY_BUFFER,
                    if coarse { *coarse_ebo } else { um.ebo },
                );
                gl.draw_elements_range_u32(GL_TRIANGLES, range);
            }
        } else {
            gl.bind_buffer(GL_ELEMENT_ARRAY_BUFFER, um.ebo);
            gl.draw_elements_u32(GL_TRIANGLES, um.index_count as i32);
        }
    }
}
