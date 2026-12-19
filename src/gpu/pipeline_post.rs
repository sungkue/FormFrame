//! Passes 10-11: supersample resolve and the screen-space post-processing chain.
use super::*;

/// The HDR image the next post effect reads, and which ping-pong target it writes next.
pub(super) struct HdrChain {
    cur: GLuint,
    ping: usize,
}

impl HdrChain {
    fn next(&mut self, gl: &Gl, targets: &Targets) -> (GLuint, GLuint) {
        let f = targets.hdr_ping_fbo[self.ping];
        let t = targets.hdr_ping_tex[self.ping];
        self.ping = 1 - self.ping;
        gl.bind_framebuffer(f);
        gl.draw_buffers(&[GL_COLOR_ATTACHMENT0]);
        (f, t)
    }
}

/// What the bloom chain leaves for the tonemap pass.
struct BloomOut {
    halation: f32,
    active: bool,
    gain: f32,
    level_scale: f32,
}

/// 10. Supersample Resolve (ss == 2 -> w x h); returns the render targets post processing reads.
pub(super) fn resolve_pass(f: &FrameCtx, progs: &Programs) -> [GLuint; 6] {
    let gl = f.gl;
    let targets = f.targets;
    let (w, h, ss) = (f.shot.setup.w, f.shot.setup.h, f.shot.setup.ss);
    gl.disable(GL_DEPTH_TEST);
    gl.disable(GL_CULL_FACE);
    gl.disable(GL_BLEND);
    if ss > 1 {
        const RT_NAMES: [&str; 6] = ["u_rt0", "u_rt1", "u_rt2", "u_rt3", "u_rt4", "u_rt5"];
        gl.bind_framebuffer(targets.res_fbo);
        gl.draw_buffers(&[
            GL_COLOR_ATTACHMENT0,
            GL_COLOR_ATTACHMENT1,
            GL_COLOR_ATTACHMENT2,
            GL_COLOR_ATTACHMENT3,
            GL_COLOR_ATTACHMENT4,
            GL_COLOR_ATTACHMENT5,
        ]);
        gl.viewport(0, 0, w as i32, h as i32);
        gl.use_program(progs.resolve);
        for (i, &rt) in targets.scene_rts.iter().enumerate() {
            gl.active_texture(i as u32);
            gl.bind_texture(GL_TEXTURE_2D, rt);
            gl.u1i(progs.resolve, RT_NAMES[i], i as i32);
        }
        gl.bind_vao(f.empty_vao);
        gl.draw_arrays(GL_TRIANGLES, 0, 3);
        targets.res_rts
    } else {
        targets.scene_rts
    }
}

/// 11. Screen-Space Post Processing Pipeline (only enabled passes run)
pub(super) fn post_pass(
    f: &FrameCtx,
    progs: &mut Programs,
    rts: &[GLuint; 6],
    depth_src: &DepthSource,
) -> R<GLuint> {
    let gl = f.gl;
    let film = &f.shot.setup.film;
    let input = f.input;
    let (w, h, ss) = (f.shot.setup.w, f.shot.setup.h, f.shot.setup.ss);
    gl.viewport(0, 0, w as i32, h as i32);
    gl.bind_vao(f.empty_vao);
    let mut hdr = HdrChain {
        cur: rts[0],
        ping: 0,
    };
    let focal_res = (input.view.focal / ss as f64) as f32;

    if f.shot.setup.has_rgb && film.pbr {
        post_ssgi(f, progs, rts, focal_res, &mut hdr)?;
        post_ssr(f, progs, rts, focal_res, &mut hdr)?;
        post_local_scatter(f, progs, rts, focal_res, depth_src, &mut hdr)?;
        post_atmosphere(f, progs, rts, focal_res, &mut hdr)?;
        post_god_rays(f, progs, rts, focal_res, &mut hdr)?;
        if let (Some(volume), Some(c)) = (&f.shot.plume, f.shot.setup.combustion)
            && input.combustion_tick.is_some()
        {
            let (_, dst) = hdr.next(gl, f.targets);
            volume.composite(f, c, hdr.cur, rts);
            hdr.cur = dst;
        }
    }

    if f.shot.setup.has_rgb {
        post_ao_fog(f, progs, rts, focal_res, &mut hdr)?;
        post_outline(f, progs, rts, &mut hdr)?;
        post_dof(f, progs, rts, &mut hdr)?;
        post_motion_blur(f, progs, rts, focal_res, &mut hdr)?;
        post_radial_blur(f, progs, &mut hdr)?;
        post_streaks(f, progs, rts, &mut hdr)?;
        let bloom = post_bloom(f, progs, rts, hdr.cur);
        post_tonemap_final(f, progs, rts, hdr.cur, &bloom)?;
    }
    Ok(hdr.cur)
}

fn gen_mips(gl: &Gl, tex: GLuint) {
    gl.bind_texture(GL_TEXTURE_2D, tex);
    gl.tex_param_i(
        GL_TEXTURE_2D,
        GL_TEXTURE_MIN_FILTER,
        GL_LINEAR_MIPMAP_LINEAR,
    );
    gl.generate_mipmap(GL_TEXTURE_2D);
}

fn post_ssgi(
    f: &FrameCtx,
    progs: &mut Programs,
    rts: &[GLuint; 6],
    focal_res: f32,
    hdr: &mut HdrChain,
) -> R<()> {
    let gl = f.gl;
    let film = &f.shot.setup.film;
    let targets = f.targets;
    let input = f.input;
    let (w, h) = (f.shot.setup.w, f.shot.setup.h);
    if let Some(ssgi_str) = film.ssgi
        && ssgi_str > 0.0
        && !input.view.ortho
    {
        let ssgi_prog = progs.ssgi(gl)?;
        gen_mips(gl, hdr.cur);
        let (_, dst_t) = hdr.next(gl, targets);
        gl.use_program(ssgi_prog);
        gl.active_texture(0);
        gl.bind_texture(GL_TEXTURE_2D, hdr.cur);
        gl.active_texture(1);
        gl.bind_texture(GL_TEXTURE_2D, rts[1]);
        gl.active_texture(2);
        gl.bind_texture(GL_TEXTURE_2D, rts[3]);
        gl.u1i(ssgi_prog, "u_hdr", 0);
        gl.u1i(ssgi_prog, "u_rt1", 1);
        gl.u1i(ssgi_prog, "u_rt3", 2);
        gl.u1f(ssgi_prog, "u_strength", ssgi_str);
        gl.u1f(ssgi_prog, "u_focal", focal_res);
        gl.u2f(ssgi_prog, "u_size", [w as f32, h as f32]);
        gl.u1i(ssgi_prog, "u_cine_gi", film.cinematic as i32);
        gl.u1i(ssgi_prog, "u_gi_valid", 0);
        if let Some(pair) = f.shot.gi_cache {
            let dst = input.frame & 1;
            gl.fbo_tex_2d(GL_COLOR_ATTACHMENT1, pair[dst]);
            gl.draw_buffers(&[GL_COLOR_ATTACHMENT0, GL_COLOR_ATTACHMENT1]);
            gl.active_texture(3);
            gl.bind_texture(GL_TEXTURE_2D, pair[1 - dst]);
            gl.u1i(ssgi_prog, "u_gi_last", 3);
            if let Some(prev) = input.prev_view
                && !prev.ortho
                && f.shot.gi_frame.get().and_then(|n| n.checked_add(1)) == Some(input.frame)
            {
                let cur = input.view;
                let delta = cur.eye - prev.eye;
                for (key, axis) in [
                    ("u_gi_x", prev.right),
                    ("u_gi_y", prev.up),
                    ("u_gi_z", prev.back),
                ] {
                    gl.u4f(
                        ssgi_prog,
                        key,
                        [
                            axis.dot(cur.right),
                            axis.dot(cur.up),
                            -axis.dot(cur.back),
                            axis.dot(delta),
                        ]
                        .map(|v| v as f32),
                    );
                }
                gl.u1f(
                    ssgi_prog,
                    "u_gi_focal",
                    (prev.focal / f.shot.setup.ss as f64) as f32,
                );
                gl.u1i(ssgi_prog, "u_gi_valid", 1);
            }
        }
        gl.draw_arrays(GL_TRIANGLES, 0, 3);
        if f.shot.gi_cache.is_some() {
            gl.draw_buffers(&[GL_COLOR_ATTACHMENT0]);
            gl.fbo_tex_2d(GL_COLOR_ATTACHMENT1, 0);
            f.shot.gi_frame.set(Some(input.frame));
        }
        hdr.cur = dst_t;
    }
    Ok(())
}

fn post_ssr(
    f: &FrameCtx,
    progs: &mut Programs,
    rts: &[GLuint; 6],
    focal_res: f32,
    hdr: &mut HdrChain,
) -> R<()> {
    let gl = f.gl;
    let film = &f.shot.setup.film;
    let targets = f.targets;
    let input = f.input;
    let (w, h) = (f.shot.setup.w, f.shot.setup.h);
    if let Some(ssr_str) = film.ssr
        && ssr_str > 0.0
        && !input.view.ortho
    {
        let ssr_prog = progs.ssr(gl)?;
        gen_mips(gl, hdr.cur);
        let (_, dst_t) = hdr.next(gl, targets);
        gl.use_program(ssr_prog);
        gl.active_texture(0);
        gl.bind_texture(GL_TEXTURE_2D, hdr.cur);
        gl.active_texture(1);
        gl.bind_texture(GL_TEXTURE_2D, rts[1]);
        gl.active_texture(2);
        gl.bind_texture(GL_TEXTURE_2D, rts[2]);
        gl.u1i(ssr_prog, "u_hdr", 0);
        gl.u1i(ssr_prog, "u_rt1", 1);
        gl.u1i(ssr_prog, "u_rt2", 2);
        gl.u1f(ssr_prog, "u_strength", ssr_str);
        gl.u1f(ssr_prog, "u_focal", focal_res);
        gl.u2f(ssr_prog, "u_size", [w as f32, h as f32]);
        gl.draw_arrays(GL_TRIANGLES, 0, 3);
        hdr.cur = dst_t;
    }
    Ok(())
}

fn post_local_scatter(
    f: &FrameCtx,
    progs: &mut Programs,
    rts: &[GLuint; 6],
    focal_res: f32,
    depth_src: &DepthSource,
    hdr: &mut HdrChain,
) -> R<()> {
    let gl = f.gl;
    let targets = f.targets;
    let input = f.input;
    let (w, h) = (f.shot.setup.w, f.shot.setup.h);
    if input
        .local_lights
        .iter()
        .any(|l| l.glow[1] > 0.0 || (l.scatter > 0.0 && l.intensity > 0.0))
    {
        let vol_prog = progs.volumetric(gl)?;
        let cur_hdr = hdr.cur;
        let draw_vol = |mode: i32, px_scale: [f32; 2]| {
            gl.use_program(vol_prog);
            f.bind_lighting(vol_prog);
            gl.u1f(vol_prog, "u_view_focal", focal_res);
            gl.u2f(vol_prog, "u_view_size", [w as f32, h as f32]);
            gl.active_texture(0);
            gl.bind_texture(GL_TEXTURE_2D, cur_hdr);
            gl.active_texture(1);
            gl.bind_texture(GL_TEXTURE_2D, rts[1]);
            gl.active_texture(7);
            gl.bind_texture(GL_TEXTURE_2D_ARRAY, targets.local_shadow_tex);
            gl.u1i(vol_prog, "u_hdr", 0);
            gl.u1i(vol_prog, "u_rt1", 1);
            gl.u1i(vol_prog, "u_local_shadow_tex", 7);
            gl.u3fv(vol_prog, "u_ll_scatter_glow", &f.ll.scatter_glow);
            gl.u1i(vol_prog, "u_mode", mode);
            gl.u2f(vol_prog, "u_px_scale", px_scale);
            gl.bind_vao(f.empty_vao);
            gl.draw_arrays(GL_TRIANGLES, 0, 3);
        };
        if let Some(vt) = f.shot.vol_post.as_ref() {
            // scatter at reduced res, copy hdr at full res, then bilateral-add the scatter
            vt.begin(gl, depth_src, f.empty_vao);
            draw_vol(1, [w as f32 / vt.low_w as f32, h as f32 / vt.low_h as f32]);
            let (dst_f, dst_t) = hdr.next(gl, targets);
            gl.viewport(0, 0, w as i32, h as i32);
            draw_vol(2, [1.0, 1.0]);
            vt.composite(gl, dst_f, depth_src, f.empty_vao);
            hdr.cur = dst_t;
        } else {
            let (_, dst_t) = hdr.next(gl, targets);
            draw_vol(0, [1.0, 1.0]);
            hdr.cur = dst_t;
        }
    }
    Ok(())
}

fn post_atmosphere(
    f: &FrameCtx,
    progs: &mut Programs,
    rts: &[GLuint; 6],
    focal_res: f32,
    hdr: &mut HdrChain,
) -> R<()> {
    let gl = f.gl;
    let film = &f.shot.setup.film;
    let targets = f.targets;
    let input = f.input;
    let (w, h) = (f.shot.setup.w, f.shot.setup.h);
    if let Some(atmo) = film.atmosphere {
        let atmo_prog = progs.atmosphere(gl)?;
        let (_, dst_t) = hdr.next(gl, targets);
        gl.use_program(atmo_prog);
        f.bind_lighting(atmo_prog);
        gl.u1f(atmo_prog, "u_view_focal", focal_res);
        gl.u2f(atmo_prog, "u_view_size", [w as f32, h as f32]);
        gl.u2f(atmo_prog, "u_size", [w as f32, h as f32]);
        gl.active_texture(0);
        gl.bind_texture(GL_TEXTURE_2D, hdr.cur);
        gl.active_texture(1);
        gl.bind_texture(GL_TEXTURE_2D, rts[1]);
        gl.active_texture(2);
        gl.bind_texture(GL_TEXTURE_2D, rts[5]);
        gl.active_texture(3);
        gl.bind_texture(GL_TEXTURE_2D, targets.dir_shadow_tex);
        gl.u1i(atmo_prog, "u_hdr", 0);
        gl.u1i(atmo_prog, "u_rt1", 1);
        gl.u1i(atmo_prog, "u_rt5", 2);
        gl.u1i(atmo_prog, "u_dir_shadow_tex", 3);
        gl.u3f(atmo_prog, "u_sun_dir", atmo.sun_dir);
        let altitude = atmo.observer_altitude(input.view.eye.1);
        gl.u3f(atmo_prog, "u_sun_color", atmo.sun_color_at(altitude));
        gl.u1f(atmo_prog, "u_atmo_altitude", altitude);
        gl.u1f(atmo_prog, "u_atmo_offset", atmo.altitude_m);
        gl.u3f(
            atmo_prog,
            "u_atmo_density_terms",
            crate::film::atmosphere::density_terms(altitude),
        );
        gl.u4f(
            atmo_prog,
            "u_atmo_p0",
            [
                atmo.haze_density,
                atmo.height_fog_density,
                atmo.height_fog_falloff,
                atmo.height_fog_base_y,
            ],
        );
        let (ccov, csh, cseed, ctime) = atmo.clouds.map_or((0.0, 0.0, 0.0, 0.0), |c| {
            (c.coverage, c.shadow_strength, c.seed, input.time * c.speed)
        });
        gl.u4f(
            atmo_prog,
            "u_atmo_p1",
            [atmo.volumetric_scatter, ccov, csh, cseed],
        );
        let rows = atmo.clouds.as_ref().and_then(|c| c.rule_rows.as_ref());
        gl.u1i(atmo_prog, "u_weather_rules", rows.is_some() as i32);
        if let Some(data) = rows {
            gl.u1iv(atmo_prog, "u_weather_rows[0]", data);
        }
        gl.u1f(atmo_prog, "u_cloud_time", ctime);
        gl.u4f(
            atmo_prog,
            "u_atmo_af",
            film.aerial_fog.map_or([0.0; 4], |af| {
                [af.near_start, af.far_end, af.density, af.height_falloff]
            }),
        );
        gl.draw_arrays(GL_TRIANGLES, 0, 3);
        hdr.cur = dst_t;
    }
    Ok(())
}

fn post_god_rays(
    f: &FrameCtx,
    progs: &mut Programs,
    rts: &[GLuint; 6],
    focal_res: f32,
    hdr: &mut HdrChain,
) -> R<()> {
    let gl = f.gl;
    let film = &f.shot.setup.film;
    let targets = f.targets;
    let input = f.input;
    let (w, h) = (f.shot.setup.w, f.shot.setup.h);
    if let Some(gr) = film.god_rays
        && gr.intensity > 0.0
        && w >= 2
        && h >= 2
    {
        let gr_prog = progs.god_rays(gl)?;
        gen_mips(gl, hdr.cur);
        let (lx, ly, facing_gain) = if let Some([nx, ny]) = gr.light_pos {
            (nx * w as f32, ny * h as f32, 1.0f32)
        } else {
            let kc = input.view.normal(input.view.key()).unit();
            let fwd = -kc.2;
            let denom = fwd.max(0.25);
            let sx = (w as f64 * 0.5 + (kc.0 / denom) * focal_res as f64)
                .clamp(-(w as f64) * 1.5, w as f64 * 2.5) as f32;
            let sy = (h as f64 * 0.5 - (kc.1 / denom) * focal_res as f64)
                .clamp(-(h as f64) * 1.5, h as f64 * 2.5) as f32;
            (sx, sy, (0.4 + 0.6 * fwd.clamp(0.0, 1.0)) as f32)
        };
        let (_, dst_t) = hdr.next(gl, targets);
        gl.use_program(gr_prog);
        gl.active_texture(0);
        gl.bind_texture(GL_TEXTURE_2D, hdr.cur);
        gl.active_texture(1);
        gl.bind_texture(GL_TEXTURE_2D, rts[1]);
        gl.u1i(gr_prog, "u_hdr", 0);
        gl.u1i(gr_prog, "u_rt1", 1);
        gl.u2f(gr_prog, "u_size", [w as f32, h as f32]);
        gl.u2f(gr_prog, "u_light_pos_px", [lx, ly]);
        gl.u1f(gr_prog, "u_facing_gain", facing_gain);
        gl.u1f(gr_prog, "u_intensity", gr.intensity);
        gl.u1f(gr_prog, "u_decay", gr.decay);
        gl.u1f(gr_prog, "u_density", gr.density);
        gl.u1i(gr_prog, "u_samples", gr.samples);
        gl.u1f(gr_prog, "u_threshold", gr.threshold);
        gl.u3f(gr_prog, "u_color", gr.color);
        gl.draw_arrays(GL_TRIANGLES, 0, 3);
        hdr.cur = dst_t;
    }
    Ok(())
}

fn post_ao_fog(
    f: &FrameCtx,
    progs: &mut Programs,
    rts: &[GLuint; 6],
    focal_res: f32,
    hdr: &mut HdrChain,
) -> R<()> {
    let gl = f.gl;
    let film = &f.shot.setup.film;
    let targets = f.targets;
    let input = f.input;
    let (w, h) = (f.shot.setup.w, f.shot.setup.h);
    let need_hdr_fx = film.pbr
        || film.ao
        || film.fog.is_some()
        || film.aerial_fog.is_some()
        || film.outline.is_some()
        || film.bloom.is_some()
        || film.dof.is_some()
        || film.lens.is_some();

    if need_hdr_fx && (film.ao || film.contact || film.fog.is_some() || film.aerial_fog.is_some()) {
        let layered = film.fog_height.is_some() || film.fog_noise.is_some();
        let prog = if layered {
            progs.ao_fog_layered(gl)?
        } else {
            progs.ao_fog
        };
        let (_, dst_t) = hdr.next(gl, targets);
        gl.use_program(prog);
        gl.active_texture(0);
        gl.bind_texture(GL_TEXTURE_2D, hdr.cur);
        gl.active_texture(1);
        gl.bind_texture(GL_TEXTURE_2D, rts[1]);
        gl.active_texture(2);
        gl.bind_texture(GL_TEXTURE_2D, rts[5]);
        gl.u1i(prog, "u_hdr", 0);
        gl.u1i(prog, "u_rt1", 1);
        gl.u1i(prog, "u_rt5", 2);
        gl.u2f(prog, "u_size", [w as f32, h as f32]);
        gl.u1i(prog, "u_ao", i32::from(film.ao));
        gl.u1f(prog, "u_ao_strength", film.ao_strength);
        let (contact_mode, contact_local, contact_vec) = if !film.contact {
            (0, 0, [0.0f32; 3])
        } else {
            let dir_idx = (input.lights.intensity[0] > 1e-4).then_some(0).or_else(|| {
                (1..3)
                    .filter(|&i| input.lights.intensity[i] > 1e-4)
                    .max_by(|&a, &b| {
                        input.lights.intensity[a].total_cmp(&input.lights.intensity[b])
                    })
            });
            if let Some(di) = dir_idx {
                let ld = V::from(input.lights.dir[di].map(f64::from));
                (
                    1 + i32::from(film.cinematic),
                    0,
                    input.view.normal(ld).a().map(|v| v as f32),
                )
            } else if let Some(l) = input
                .local_lights
                .iter()
                .filter(|l| l.intensity > 1e-4)
                .max_by(|a, b| a.intensity.total_cmp(&b.intensity))
            {
                let rel_eye = input.view.eye - input.origin;
                let to_light = V::from(l.pos.map(f64::from)) - rel_eye;
                (
                    1 + i32::from(film.cinematic),
                    1,
                    input.view.normal(to_light).a().map(|v| v as f32),
                )
            } else {
                (0, 0, [0.0f32; 3])
            }
        };
        gl.u1i(prog, "u_contact", contact_mode);
        gl.u1i(prog, "u_contact_local", contact_local);
        gl.u1f(prog, "u_focal", focal_res);
        gl.u1i(prog, "u_ortho", i32::from(input.view.ortho));
        gl.u3f(prog, "u_view_key", contact_vec);
        if let Some((fc, fa, fb, fd)) = film.fog {
            // a light key's fog values replace the film's ramp for this frame (film.rs post)
            let [fa, fb, fd] = input.fog_key.unwrap_or([fa, fb, fd]);
            gl.u1i(prog, "u_has_fog", if film.fog_exp2 { 2 } else { 1 });
            gl.u1i(prog, "u_fog_display", i32::from(!film.pbr));
            gl.u4f(prog, "u_fog_rgb_density", [fc[0], fc[1], fc[2], fd]);
            gl.u2f(prog, "u_fog_range", [fa, fb]);
        } else {
            gl.u1i(prog, "u_has_fog", 0);
        }
        if layered {
            // world values minus the render origin in f64, so the f32 uniforms keep their precision
            let (o, view) = (input.origin, &input.view);
            let (base, falloff) = film.fog_height.unwrap_or((0.0, 1.0));
            let (scale, amount, wind) = film.fog_noise.unwrap_or((1.0, 0.0, [0.0; 2]));
            let t = f64::from(input.time);
            gl.u4f(
                prog,
                "u_fog_layer",
                [
                    (base - o.1) as f32,
                    falloff as f32,
                    scale as f32,
                    amount as f32,
                ],
            );
            gl.u4f(
                prog,
                "u_fog_has_wind",
                [
                    if film.fog_height.is_some() { 1.0 } else { 0.0 },
                    if film.fog_noise.is_some() { 1.0 } else { 0.0 },
                    ((o.0 - wind[0] * t) / scale) as f32,
                    ((o.2 - wind[1] * t) / scale) as f32,
                ],
            );
            gl.u3f(prog, "u_fog_eye", (view.eye - o).a().map(|v| v as f32));
            gl.u3f(prog, "u_fog_right", view.right.a().map(|v| v as f32));
            gl.u3f(prog, "u_fog_up", view.up.a().map(|v| v as f32));
            gl.u3f(prog, "u_fog_back", view.back.a().map(|v| v as f32));
        }
        if let Some(af) = film.aerial_fog {
            gl.u1i(prog, "u_has_af", 1);
            gl.u4f(
                prog,
                "u_af_near",
                [af.near_color[0], af.near_color[1], af.near_color[2], 0.0],
            );
            gl.u4f(
                prog,
                "u_af_mid",
                [af.mid_color[0], af.mid_color[1], af.mid_color[2], 0.0],
            );
            gl.u4f(
                prog,
                "u_af_far",
                [af.far_color[0], af.far_color[1], af.far_color[2], 0.0],
            );
            gl.u4f(
                prog,
                "u_af_params",
                [af.near_start, af.mid_dist, af.far_end, af.density],
            );
            gl.u3f(
                prog,
                "u_af_mods",
                [af.desaturate_mid, af.desaturate_far, af.height_falloff],
            );
        } else {
            gl.u1i(prog, "u_has_af", 0);
        }
        gl.draw_arrays(GL_TRIANGLES, 0, 3);
        hdr.cur = dst_t;
    }
    Ok(())
}

fn post_outline(
    f: &FrameCtx,
    progs: &mut Programs,
    rts: &[GLuint; 6],
    hdr: &mut HdrChain,
) -> R<()> {
    let gl = f.gl;
    let film = &f.shot.setup.film;
    let targets = f.targets;
    let input = f.input;
    let (w, h) = (f.shot.setup.w, f.shot.setup.h);
    if let Some(ol) = film.outline
        && ol.opacity > 0.0
        && w >= 2
        && h >= 2
    {
        let ol_prog = progs.outline(gl)?;
        let (_, dst_t) = hdr.next(gl, targets);
        gl.use_program(ol_prog);
        gl.active_texture(0);
        gl.bind_texture(GL_TEXTURE_2D, hdr.cur);
        gl.active_texture(1);
        gl.bind_texture(GL_TEXTURE_2D, rts[1]);
        gl.active_texture(2);
        gl.bind_texture(GL_TEXTURE_2D, rts[4]);
        gl.u1i(ol_prog, "u_hdr", 0);
        gl.u1i(ol_prog, "u_rt1", 1);
        gl.u1i(ol_prog, "u_rt4", 2);
        gl.u2f(ol_prog, "u_size", [w as f32, h as f32]);
        gl.u1i(ol_prog, "u_ink", i32::from(ol.ink));
        let (color_auto, color) = match ol.color {
            crate::film::OutlineColor::Fixed(c) => (0, c),
            crate::film::OutlineColor::Auto => (1, [0.0; 3]),
        };
        gl.u1i(ol_prog, "u_color_auto", color_auto);
        gl.u3f(ol_prog, "u_color", color);
        gl.u4f(
            ol_prog,
            "u_params0",
            [
                ol.width_px,
                ol.depth_threshold,
                ol.normal_threshold,
                ol.curvature_strength,
            ],
        );
        gl.u4f(
            ol_prog,
            "u_params1",
            [
                ol.distance_falloff,
                ol.light_taper,
                ol.dry_brush,
                ol.ink_noise,
            ],
        );
        gl.u1f(ol_prog, "u_opacity", ol.opacity);
        gl.u1f(ol_prog, "u_center_depth", input.view.center_depth() as f32);
        gl.u3f(
            ol_prog,
            "u_key",
            input.view.normal(input.view.key()).a().map(|v| v as f32),
        );
        gl.draw_arrays(GL_TRIANGLES, 0, 3);
        hdr.cur = dst_t;
    }
    Ok(())
}

fn post_dof(f: &FrameCtx, progs: &mut Programs, rts: &[GLuint; 6], hdr: &mut HdrChain) -> R<()> {
    let gl = f.gl;
    let film = &f.shot.setup.film;
    let targets = f.targets;
    let input = f.input;
    let (w, h) = (f.shot.setup.w, f.shot.setup.h);
    // a view with its own aperture (coverage cut) replaces the film's `dof.aperture`
    let dof = film.dof.map(|(focus, a)| {
        let view_a = input.view.aperture as f32;
        (focus, if view_a > 0.0 { view_a } else { a })
    });
    if let Some(lens) = film.lens
        && (lens.dof_anamorphic < 0.999 || lens.edge_blur > 0.0)
    {
        let dof_prog = progs.dof_anamorphic(gl)?;
        let (focus_d, aperture) = match dof {
            Some((focus_opt, ap)) => (focus_opt.unwrap_or(input.view.focus as f32), ap),
            None => (input.view.focus as f32, 0.0),
        };
        let max_rad = if lens.edge_blur > 0.0 { 24.0 } else { 16.0 };
        let (_, dst_t) = hdr.next(gl, targets);
        gl.use_program(dof_prog);
        gl.active_texture(0);
        gl.bind_texture(GL_TEXTURE_2D, hdr.cur);
        gl.active_texture(1);
        gl.bind_texture(GL_TEXTURE_2D, rts[1]);
        gl.u1i(dof_prog, "u_hdr", 0);
        gl.u1i(dof_prog, "u_rt1", 1);
        gl.u1f(dof_prog, "u_focus", focus_d);
        gl.u1f(dof_prog, "u_aperture", aperture);
        gl.u1f(dof_prog, "u_max_rad", max_rad);
        gl.u1f(dof_prog, "u_oval_x", lens.dof_anamorphic);
        gl.u1f(dof_prog, "u_edge_blur", lens.edge_blur);
        gl.u2f(dof_prog, "u_size", [w as f32, h as f32]);
        gl.draw_arrays(GL_TRIANGLES, 0, 3);
        hdr.cur = dst_t;
    } else if let Some((focus_opt, aperture)) = dof
        && aperture > 0.0
    {
        let dof_prog = progs.dof(gl)?;
        let focus_d = focus_opt.unwrap_or(input.view.focus as f32);
        for dir_i in 0..2 {
            let (_, dst_t) = hdr.next(gl, targets);
            gl.use_program(dof_prog);
            gl.active_texture(0);
            gl.bind_texture(GL_TEXTURE_2D, hdr.cur);
            gl.active_texture(1);
            gl.bind_texture(GL_TEXTURE_2D, rts[1]);
            gl.u1i(dof_prog, "u_hdr", 0);
            gl.u1i(dof_prog, "u_rt1", 1);
            gl.u1f(dof_prog, "u_focus", focus_d);
            gl.u1f(dof_prog, "u_aperture", aperture);
            gl.u1f(dof_prog, "u_max_rad", 16.0);
            gl.u1i(dof_prog, "u_dir", dir_i);
            gl.u2f(dof_prog, "u_size", [w as f32, h as f32]);
            gl.draw_arrays(GL_TRIANGLES, 0, 3);
            hdr.cur = dst_t;
        }
    }
    Ok(())
}

fn post_motion_blur(
    f: &FrameCtx,
    progs: &mut Programs,
    rts: &[GLuint; 6],
    focal_res: f32,
    hdr: &mut HdrChain,
) -> R<()> {
    let gl = f.gl;
    let film = &f.shot.setup.film;
    let targets = f.targets;
    let input = f.input;
    let (w, h) = (f.shot.setup.w, f.shot.setup.h);
    let ss = f.shot.setup.ss;
    if let Some(mb) = film.lens.and_then(|l| l.motion_blur)
        && let Some(prev_v) = input.prev_view
        && ((!input.view.ortho && !prev_v.ortho) || mb.actor_scale > 0.0)
    {
        let mb_prog = progs.motion_blur(gl)?;
        let (_, dst_t) = hdr.next(gl, targets);
        gl.use_program(mb_prog);
        gl.active_texture(0);
        gl.bind_texture(GL_TEXTURE_2D, hdr.cur);
        gl.active_texture(1);
        gl.bind_texture(GL_TEXTURE_2D, rts[1]);
        gl.active_texture(2);
        gl.bind_texture(GL_TEXTURE_2D, rts[4]);
        gl.u1i(mb_prog, "u_hdr", 0);
        gl.u1i(mb_prog, "u_rt1", 1);
        gl.u1i(mb_prog, "u_rt4", 2);
        gl.u2f(mb_prog, "u_size", [w as f32, h as f32]);
        // both eyes relative to this frame's render origin: their difference keeps f64 precision
        let rel = |eye: V| (eye - input.origin).a().map(|v| v as f32);
        gl.u3f(mb_prog, "u_cur_eye", rel(input.view.eye));
        gl.u3f(
            mb_prog,
            "u_cur_right",
            input.view.right.a().map(|v| v as f32),
        );
        gl.u3f(mb_prog, "u_cur_up", input.view.up.a().map(|v| v as f32));
        gl.u3f(mb_prog, "u_cur_back", input.view.back.a().map(|v| v as f32));
        gl.u1f(mb_prog, "u_cur_focal", focal_res);
        gl.u1i(mb_prog, "u_cur_ortho", i32::from(input.view.ortho));
        gl.u3f(mb_prog, "u_prev_eye", rel(prev_v.eye));
        gl.u3f(mb_prog, "u_prev_right", prev_v.right.a().map(|v| v as f32));
        gl.u3f(mb_prog, "u_prev_up", prev_v.up.a().map(|v| v as f32));
        gl.u3f(mb_prog, "u_prev_back", prev_v.back.a().map(|v| v as f32));
        gl.u1f(mb_prog, "u_prev_focal", (prev_v.focal / ss as f64) as f32);
        gl.u1i(mb_prog, "u_prev_ortho", i32::from(prev_v.ortho));
        gl.u1f(mb_prog, "u_shutter", mb.shutter);
        gl.u1i(mb_prog, "u_samples", mb.samples as i32);
        gl.u1f(mb_prog, "u_max_px", mb.max_px);
        let act_n = if mb.actor_scale > 0.0 {
            input.actor_motions.len().min(32)
        } else {
            0
        };
        gl.u1f(mb_prog, "u_actor_scale", mb.actor_scale);
        gl.u1i(mb_prog, "u_actor_count", act_n as i32);
        if act_n > 0 {
            let mut id_lo = [0i32; 32];
            let mut id_hi = [0i32; 32];
            let mut deltas = [[0.0f32; 3]; 32];
            for (idx, span) in input.actor_motions.iter().take(act_n).enumerate() {
                id_lo[idx] = span.id_lo as i32;
                id_hi[idx] = span.id_hi as i32;
                deltas[idx] = span.world_delta;
            }
            gl.u1iv(mb_prog, "u_actor_id_lo", &id_lo[..act_n]);
            gl.u1iv(mb_prog, "u_actor_id_hi", &id_hi[..act_n]);
            gl.u3fv(mb_prog, "u_actor_deltas", &deltas[..act_n]);
        }
        gl.draw_arrays(GL_TRIANGLES, 0, 3);
        hdr.cur = dst_t;
    }
    Ok(())
}

fn post_radial_blur(f: &FrameCtx, progs: &mut Programs, hdr: &mut HdrChain) -> R<()> {
    let gl = f.gl;
    let film = &f.shot.setup.film;
    let targets = f.targets;
    let (w, h) = (f.shot.setup.w, f.shot.setup.h);
    if let Some(rb) = film.lens.and_then(|l| l.radial_blur)
        && w > 0
        && h > 0
    {
        let rb_prog = progs.radial_blur(gl)?;
        let (_, dst_t) = hdr.next(gl, targets);
        gl.use_program(rb_prog);
        gl.active_texture(0);
        gl.bind_texture(GL_TEXTURE_2D, hdr.cur);
        gl.u1i(rb_prog, "u_hdr", 0);
        gl.u2f(rb_prog, "u_size", [w as f32, h as f32]);
        gl.u1f(rb_prog, "u_strength", rb.strength);
        gl.u2f(rb_prog, "u_center", rb.center);
        gl.u1f(rb_prog, "u_inner_radius", rb.inner_radius);
        gl.u1i(rb_prog, "u_samples", rb.samples as i32);
        gl.draw_arrays(GL_TRIANGLES, 0, 3);
        hdr.cur = dst_t;
    }
    Ok(())
}

fn post_streaks(
    f: &FrameCtx,
    progs: &mut Programs,
    rts: &[GLuint; 6],
    hdr: &mut HdrChain,
) -> R<()> {
    let gl = f.gl;
    let film = &f.shot.setup.film;
    let targets = f.targets;
    let (w, h) = (f.shot.setup.w, f.shot.setup.h);
    let sky_tonemapped = f.sky_tonemapped;
    if let Some(lens) = film.lens
        && (lens.anamorphic_streaks > 0.0 || lens.anamorphic_ghosts > 0.0)
        && w >= 2
        && h >= 2
    {
        let st_prog = progs.streaks(gl)?;
        gl.bind_texture(GL_TEXTURE_2D, hdr.cur);
        gl.tex_param_i(
            GL_TEXTURE_2D,
            GL_TEXTURE_MIN_FILTER,
            GL_LINEAR_MIPMAP_LINEAR,
        );
        gl.generate_mipmap(GL_TEXTURE_2D);
        let (_, dst_t) = hdr.next(gl, targets);
        gl.use_program(st_prog);
        gl.active_texture(0);
        gl.bind_texture(GL_TEXTURE_2D, hdr.cur);
        gl.active_texture(1);
        gl.bind_texture(GL_TEXTURE_2D, rts[1]);
        gl.u1i(st_prog, "u_hdr", 0);
        gl.u1i(st_prog, "u_rt1", 1);
        gl.u2f(st_prog, "u_size", [w as f32, h as f32]);
        gl.u1f(st_prog, "u_streaks", lens.anamorphic_streaks);
        gl.u1f(st_prog, "u_ghosts", lens.anamorphic_ghosts);
        gl.u1i(st_prog, "u_pbr", i32::from(film.pbr));
        gl.u1f(st_prog, "u_exposure", f.input.lights.exposure);
        gl.u1i(st_prog, "u_tone", i32::from(film.tone));
        gl.u1i(st_prog, "u_tone_mode", film.tone_mode);
        gl.u1i(st_prog, "u_tonemap_sky", i32::from(sky_tonemapped));
        gl.u1i(
            st_prog,
            "u_expose_sky",
            i32::from(film.background_source.takes_exposure()),
        );
        gl.draw_arrays(GL_TRIANGLES, 0, 3);
        gl.bind_texture(GL_TEXTURE_2D, hdr.cur);
        gl.tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR);
        hdr.cur = dst_t;
    }
    Ok(())
}

fn post_bloom(f: &FrameCtx, progs: &Programs, rts: &[GLuint; 6], cur_hdr: GLuint) -> BloomOut {
    let gl = f.gl;
    let film = &f.shot.setup.film;
    let targets = f.targets;
    let input = f.input;
    let (w, h) = (f.shot.setup.w, f.shot.setup.h);
    let halation = film.lens.map_or(0.0f32, |l| l.halation);
    // a light key's bloom values replace the film's for this frame (film.rs post)
    let bloom = film.bloom.map(|(threshold, intensity, radius)| {
        let [threshold, intensity] = input.bloom_key.unwrap_or([threshold, intensity]);
        (threshold, intensity, radius)
    });
    let bloom_cfg = match bloom {
        Some((threshold, intensity, radius)) if intensity > 0.0 || halation > 0.0 => {
            Some((threshold, intensity, radius))
        }
        _ if halation > 0.0 => Some((1.0f32, 0.0f32, 6usize)),
        _ => None,
    };
    let mut bloom_active = false;
    let mut bloom_gain = 0.0f32;
    let mut bloom_level_scale = 1.0f32;
    if let Some((threshold, intensity, radius)) = bloom_cfg {
        let max_levels = (1 + radius.max(1).ilog2() as usize).min(4);
        let stride = (radius >> max_levels).max(1) as f32;
        let (mut dw, mut dh) = (w.div_ceil(2).max(1), h.div_ceil(2).max(1));
        gl.bind_framebuffer(targets.bloom_fbo[0]);
        gl.viewport(0, 0, dw as i32, dh as i32);
        gl.use_program(progs.bloom_extract);
        gl.active_texture(0);
        gl.bind_texture(GL_TEXTURE_2D, cur_hdr);
        gl.active_texture(1);
        gl.bind_texture(GL_TEXTURE_2D, rts[1]);
        gl.u1i(progs.bloom_extract, "u_hdr", 0);
        gl.u1i(progs.bloom_extract, "u_rt1", 1);
        gl.u1f(progs.bloom_extract, "u_threshold", threshold);
        gl.u1f(progs.bloom_extract, "u_exposure", input.lights.exposure);
        gl.u1i(progs.bloom_extract, "u_apply_exposure", i32::from(film.pbr));
        gl.u1i(
            progs.bloom_extract,
            "u_expose_sky",
            i32::from(film.background_source.takes_exposure()),
        );
        gl.draw_arrays(GL_TRIANGLES, 0, 3);

        gl.use_program(progs.bloom_blur);
        gl.u1i(progs.bloom_blur, "u_tex", 0);
        gl.u1i(progs.bloom_blur, "u_add_up", 0);
        for l in 0..max_levels {
            if l > 0 {
                dw = dw.div_ceil(2).max(1);
                dh = dh.div_ceil(2).max(1);
                gl.viewport(0, 0, dw as i32, dh as i32);
                gl.bind_framebuffer(targets.bloom_tmp_fbo[l]);
                gl.active_texture(0);
                gl.bind_texture(GL_TEXTURE_2D, targets.bloom_tex[l - 1]);
                gl.u2f(progs.bloom_blur, "u_step", [stride / dw as f32, 0.0]);
                gl.draw_arrays(GL_TRIANGLES, 0, 3);
            } else {
                gl.viewport(0, 0, dw as i32, dh as i32);
                gl.bind_framebuffer(targets.bloom_tmp_fbo[0]);
                gl.active_texture(0);
                gl.bind_texture(GL_TEXTURE_2D, targets.bloom_tex[0]);
                gl.u2f(progs.bloom_blur, "u_step", [stride / dw as f32, 0.0]);
                gl.draw_arrays(GL_TRIANGLES, 0, 3);
            }
            gl.bind_framebuffer(targets.bloom_fbo[l]);
            gl.active_texture(0);
            gl.bind_texture(GL_TEXTURE_2D, targets.bloom_tmp_tex[l]);
            gl.u2f(progs.bloom_blur, "u_step", [0.0, stride / dh as f32]);
            gl.draw_arrays(GL_TRIANGLES, 0, 3);
        }

        if max_levels > 1 {
            let mut dims = [(w.div_ceil(2).max(1), h.div_ceil(2).max(1)); 4];
            for i in 1..max_levels {
                dims[i] = (
                    dims[i - 1].0.div_ceil(2).max(1),
                    dims[i - 1].1.div_ceil(2).max(1),
                );
            }
            for l in (0..max_levels - 1).rev() {
                gl.viewport(0, 0, dims[l].0 as i32, dims[l].1 as i32);
                gl.bind_framebuffer(targets.bloom_tmp_fbo[l]);
                gl.active_texture(0);
                gl.bind_texture(GL_TEXTURE_2D, targets.bloom_tex[l]);
                gl.active_texture(1);
                gl.bind_texture(GL_TEXTURE_2D, targets.bloom_tex[l + 1]);
                gl.u1i(progs.bloom_blur, "u_add_up", 1);
                gl.u1i(progs.bloom_blur, "u_up_tex", 1);
                gl.u2f(progs.bloom_blur, "u_step", [0.0, 0.0]);
                gl.draw_arrays(GL_TRIANGLES, 0, 3);
                // Copy tmp back to bloom_tex[l] for next level up
                gl.bind_framebuffer(targets.bloom_fbo[l]);
                gl.active_texture(0);
                gl.bind_texture(GL_TEXTURE_2D, targets.bloom_tmp_tex[l]);
                gl.u1i(progs.bloom_blur, "u_add_up", 0);
                gl.draw_arrays(GL_TRIANGLES, 0, 3);
            }
        }
        gl.viewport(0, 0, w as i32, h as i32);
        bloom_active = intensity > 0.0;
        bloom_gain = intensity;
        bloom_level_scale = 1.0 / max_levels as f32;
    }
    BloomOut {
        halation,
        active: bloom_active,
        gain: bloom_gain,
        level_scale: bloom_level_scale,
    }
}

fn post_tonemap_final(
    f: &FrameCtx,
    progs: &mut Programs,
    rts: &[GLuint; 6],
    cur_hdr: GLuint,
    bloom: &BloomOut,
) -> R<()> {
    let gl = f.gl;
    let film = &f.shot.setup.film;
    let targets = f.targets;
    let input = f.input;
    let (w, h) = (f.shot.setup.w, f.shot.setup.h);
    let sky_tonemapped = f.sky_tonemapped;
    let BloomOut {
        halation,
        active: bloom_active,
        gain: bloom_gain,
        level_scale: bloom_level_scale,
    } = *bloom;
    let distortion = film.lens.map_or(0.0f32, |l| l.distortion);
    // alpha is read from the scene target, which this blend never touches: on a transparent film it would
    // mix the black background into the silhouette rgb while the delivered coverage stays the same
    let cine_edges = film.cinematic && f.shot.setup.ss == 1 && !film.transparent;
    let need_final_fx = cine_edges
        || film.ca.is_some_and(|v| v > 0.0)
        || film.sharpen.is_some_and(|v| v > 0.0)
        || distortion.abs() > 1e-5
        || input.impact_flash.is_some()
        || input.impact_shock.is_some();
    // screen passes read the display picture from ldr (ldr2 after final fx); the last one writes out_fbo
    let ldr2 = if input.screen.is_empty() {
        None
    } else {
        Some(targets.ldr2.ok_or("screen pass target missing")?)
    };

    gl.bind_framebuffer(if need_final_fx || ldr2.is_some() {
        targets.ldr_fbo
    } else {
        targets.out_fbo
    });
    gl.draw_buffers(&[GL_COLOR_ATTACHMENT0]);
    gl.use_program(progs.tonemap_grade);
    gl.active_texture(0);
    gl.bind_texture(GL_TEXTURE_2D, cur_hdr);
    gl.tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR);
    gl.active_texture(1);
    gl.bind_texture(GL_TEXTURE_2D, rts[1]);
    gl.active_texture(2);
    gl.bind_texture(GL_TEXTURE_2D, rts[2]);
    gl.active_texture(3);
    gl.bind_texture(GL_TEXTURE_2D, rts[3]);
    gl.active_texture(4);
    gl.bind_texture(GL_TEXTURE_2D, targets.bloom_tex[0]);

    gl.u1i(progs.tonemap_grade, "u_hdr", 0);
    gl.u1i(progs.tonemap_grade, "u_rt1", 1);
    gl.u1i(progs.tonemap_grade, "u_rt2", 2);
    gl.u1i(progs.tonemap_grade, "u_rt3", 3);
    gl.u1i(progs.tonemap_grade, "u_bloom_tex", 4);
    gl.u1i(
        progs.tonemap_grade,
        "u_pack_readability",
        i32::from(f.shot.setup.has_rgb),
    );
    gl.u1i(progs.tonemap_grade, "u_has_bloom", i32::from(bloom_active));
    gl.u1f(progs.tonemap_grade, "u_bloom_intensity", bloom_gain);
    gl.u1f(
        progs.tonemap_grade,
        "u_bloom_level_scale",
        bloom_level_scale,
    );
    gl.u1f(progs.tonemap_grade, "u_halation", halation);
    gl.u1i(progs.tonemap_grade, "u_pbr", i32::from(film.pbr));
    gl.u1f(progs.tonemap_grade, "u_exposure", input.lights.exposure);
    gl.u1i(progs.tonemap_grade, "u_tone", i32::from(film.tone));
    gl.u1i(progs.tonemap_grade, "u_tone_mode", film.tone_mode);
    gl.u1i(
        progs.tonemap_grade,
        "u_cine_shoulder",
        i32::from(film.cinematic),
    );
    gl.u1i(
        progs.tonemap_grade,
        "u_tonemap_sky",
        i32::from(sky_tonemapped),
    );
    gl.u1i(
        progs.tonemap_grade,
        "u_expose_sky",
        i32::from(film.background_source.takes_exposure()),
    );
    if let Some([lift, gamma, gain]) = film.balance {
        gl.u1i(progs.tonemap_grade, "u_has_balance", 1);
        gl.u3f(progs.tonemap_grade, "u_lift", lift);
        gl.u3f(progs.tonemap_grade, "u_gamma", gamma);
        gl.u3f(progs.tonemap_grade, "u_gain", gain);
    } else {
        gl.u1i(progs.tonemap_grade, "u_has_balance", 0);
    }
    if let Some(g) = film.lens.and_then(|l| l.grade) {
        gl.u1i(progs.tonemap_grade, "u_has_cine_grade", 1);
        gl.u1i(progs.tonemap_grade, "u_split_tone", i32::from(g.split_tone));
        gl.u3f(progs.tonemap_grade, "u_warm_hi", g.warm_highlights);
        gl.u3f(progs.tonemap_grade, "u_cool_sh", g.cool_shadows);
        gl.u1f(progs.tonemap_grade, "u_shadow_str", g.shadow_strength);
        gl.u1f(progs.tonemap_grade, "u_black_lift", g.black_lift);
        gl.u1f(progs.tonemap_grade, "u_contrast", g.contrast);
        gl.u1f(progs.tonemap_grade, "u_saturation", g.saturation);
    } else {
        gl.u1i(progs.tonemap_grade, "u_has_cine_grade", 0);
    }
    if let Some(vg) = film.vignette {
        gl.u1i(progs.tonemap_grade, "u_has_vignette", 1);
        gl.u3f(progs.tonemap_grade, "u_vignette", vg);
    } else {
        gl.u1i(progs.tonemap_grade, "u_has_vignette", 0);
    }
    if let Some(gr) = film.grain {
        gl.u1i(progs.tonemap_grade, "u_has_grain", 1);
        gl.u2f(progs.tonemap_grade, "u_grain", gr);
    } else {
        gl.u1i(progs.tonemap_grade, "u_has_grain", 0);
    }
    gl.u1ui(progs.tonemap_grade, "u_frame", input.frame as u32);
    gl.u2f(progs.tonemap_grade, "u_size", [w as f32, h as f32]);
    gl.u1i(progs.tonemap_grade, "u_flip_y", i32::from(!need_final_fx));
    gl.draw_arrays(GL_TRIANGLES, 0, 3);

    if need_final_fx {
        let final_prog = progs.final_fx(gl)?;
        gl.bind_framebuffer(ldr2.map_or(targets.out_fbo, |(fbo, _)| fbo));
        gl.draw_buffers(&[GL_COLOR_ATTACHMENT0]);
        gl.use_program(final_prog);
        gl.active_texture(0);
        gl.bind_texture(GL_TEXTURE_2D, targets.ldr_tex);
        gl.active_texture(1);
        gl.bind_texture(GL_TEXTURE_2D, rts[2]);
        gl.u1i(final_prog, "u_tex", 0);
        gl.u1i(final_prog, "u_rt2", 1);
        gl.u2f(final_prog, "u_size", [w as f32, h as f32]);
        gl.u1f(final_prog, "u_ca", film.ca.unwrap_or(0.0));
        gl.u1f(final_prog, "u_sharpen", film.sharpen.unwrap_or(0.0));
        gl.u1i(final_prog, "u_cine_edges", i32::from(cine_edges));
        gl.u1f(final_prog, "u_distortion", distortion);
        if let Some(fl) = input.impact_flash {
            gl.u1i(final_prog, "u_has_flash", 1);
            gl.u1i(final_prog, "u_flash_mode", fl.mode);
            gl.u1f(final_prog, "u_flash_strength", fl.strength);
            gl.u1f(final_prog, "u_flash_thresh", fl.threshold);
            gl.u1f(final_prog, "u_flash_contrast", fl.contrast);
            let t = fl.tint.unwrap_or([0.0; 3]);
            gl.u4f(
                final_prog,
                "u_flash_tint",
                [t[0], t[1], t[2], if fl.tint.is_some() { 1.0 } else { 0.0 }],
            );
            gl.u1i(final_prog, "u_flash_hero_invert", i32::from(fl.hero_invert));
        } else {
            gl.u1i(final_prog, "u_has_flash", 0);
        }
        if let Some(swv) = input.impact_shock {
            gl.u1i(final_prog, "u_has_shock", 1);
            gl.u2f(final_prog, "u_shock_center_ff", swv.center_ff);
            gl.u1f(final_prog, "u_shock_r", swv.radius);
            gl.u1f(final_prog, "u_shock_w", swv.ring_width);
            gl.u1f(final_prog, "u_shock_amp_px", swv.amp_px);
            gl.u1f(final_prog, "u_shock_ca", swv.ca);
        } else {
            gl.u1i(final_prog, "u_has_shock", 0);
        }
        gl.draw_arrays(GL_TRIANGLES, 0, 3);
    }
    if let Some(ldr2) = ldr2 {
        let src = if need_final_fx {
            ldr2.1
        } else {
            targets.ldr_tex
        };
        post_screen(f, rts, src, ldr2)?;
    }
    Ok(())
}

/// Screen passes of the frame in request order. Every picture here is display sRGB stored top-down
/// (texel row 0 = picture top), so a pass samples and writes the same texel; `src` is the picture
/// under the first pass, passes ping-pong between ldr and `ldr2`, the last writes `out_fbo`.
fn post_screen(f: &FrameCtx, rts: &[GLuint; 6], mut src: GLuint, ldr2: (GLuint, GLuint)) -> R<()> {
    let gl = f.gl;
    let targets = f.targets;
    let input = f.input;
    let (w, h) = (f.shot.setup.w, f.shot.setup.h);
    let res = &f.shot.screen;
    for (k, &(i, progress, to)) in input.screen.iter().enumerate() {
        let (dst_fbo, dst_tex) = if k + 1 == input.screen.len() {
            (targets.out_fbo, targets.out_tex)
        } else if src == targets.ldr_tex {
            ldr2
        } else {
            (targets.ldr_fbo, targets.ldr_tex)
        };
        let prog = res.progs[i];
        let tex = res.tex[i];
        let (to_tex, solid, to_rgb) = match to {
            crate::screen_shader::ScreenTo::From => (src, 0, [0.0; 3]),
            crate::screen_shader::ScreenTo::Color(c) => (src, 1, c.map(|v| f32::from(v) / 255.0)),
            crate::screen_shader::ScreenTo::Image(p) => (res.pictures[p], 0, [0.0; 3]),
        };
        gl.bind_framebuffer(dst_fbo);
        let tags = f.shot.setup.screen_shaders[i].tags.as_ref();
        let attachment = if tags.is_some() {
            gl.active_texture(0);
            let t = Targets::new_tex_2d(gl, GL_RGBA32F, w, h, GL_RGBA, GL_FLOAT, GL_NEAREST);
            gl.fbo_tex_2d(GL_COLOR_ATTACHMENT1, t);
            if let Err(e) = gl.check_framebuffer() {
                gl.fbo_tex_2d(GL_COLOR_ATTACHMENT1, 0);
                gl.delete_texture(t);
                return Err(e.into());
            }
            gl.draw_buffers(&[GL_COLOR_ATTACHMENT1]);
            gl.clear_color(0., 0., 0., 0.);
            gl.clear(GL_COLOR_BUFFER_BIT);
            gl.draw_buffers(&[GL_COLOR_ATTACHMENT0, GL_COLOR_ATTACHMENT1]);
            t
        } else {
            gl.draw_buffers(&[GL_COLOR_ATTACHMENT0]);
            0
        };
        gl.use_program(prog);
        gl.active_texture(0);
        gl.bind_texture(GL_TEXTURE_2D, src);
        gl.active_texture(1);
        gl.bind_texture(GL_TEXTURE_2D, to_tex);
        gl.active_texture(2);
        gl.bind_texture(GL_TEXTURE_2D, rts[1]);
        for (slot, &t) in tex.iter().enumerate() {
            if t != 0 {
                gl.active_texture(3 + slot as u32);
                gl.bind_texture(GL_TEXTURE_2D, t);
            }
        }
        gl.u1i(prog, "u_from", 0);
        gl.u1i(prog, "u_to", 1);
        gl.u1i(prog, "u_scene_rt1", 2);
        if f.shot.setup.screen_shaders[i].lighting {
            f.bind_lighting(prog);
            gl.u1i(prog, "ff_actor_count", input.screen_roots.len() as i32);
            if !input.screen_roots.is_empty() {
                gl.u3fv(prog, "ff_roots", &input.screen_roots);
            }
            for (unit, name, kind, texture) in [
                (7, "u_dir_shadow_tex", GL_TEXTURE_2D, targets.dir_shadow_tex),
                (8, "u_env_tex", GL_TEXTURE_2D, f.shot.env_tex),
                (
                    9,
                    "u_local_shadow_tex",
                    GL_TEXTURE_2D_ARRAY,
                    targets.local_shadow_tex,
                ),
            ] {
                gl.active_texture(unit);
                gl.bind_texture(kind, texture);
                gl.u1i(prog, name, unit as i32);
            }
        }
        gl.u1i(prog, "u_tex0", 3);
        gl.u1i(prog, "u_tex1", 4);
        gl.u1i(prog, "u_tex2", 5);
        gl.u1i(prog, "u_tex3", 6);
        gl.u1iv(prog, "u_has_custom_tex", &tex.map(|t| i32::from(t != 0)));
        gl.u1i(prog, "ff_to_solid", solid);
        gl.u3f(prog, "ff_to_rgb", to_rgb);
        gl.u1f(prog, "progress", progress);
        gl.u1f(prog, "ratio", w as f32 / h as f32);
        // shortcut: the frame's world time; it equals output seconds only without time_scale_keys
        gl.u1f(prog, "u_time", input.time);
        gl.u2f(prog, "u_resolution", [w as f32, h as f32]);
        gl.u1i(prog, "ff_has_depth", 1);
        let v = &input.view;
        let pixel = f.shot.setup.ss as f64 / v.focal;
        gl.u3f(prog, "ff_eye", v.eye.a().map(|x| x as f32));
        gl.u3f(prog, "ff_dx", (v.right * pixel).a().map(|x| x as f32));
        gl.u3f(prog, "ff_dy", (v.up * pixel).a().map(|x| x as f32));
        gl.u3f(prog, "ff_forward", v.back.a().map(|x| -x as f32));
        gl.u1i(prog, "ff_ortho", i32::from(v.ortho));
        gl.u1f(prog, "ff_near", v.near as f32);
        // programs are shared across shots through the shader cache: set every key on every draw
        for (name, v) in &f.shot.setup.screen_shaders[i].uniforms {
            gl.set_custom_uniform(prog, name, v.as_slice());
        }
        gl.draw_arrays(GL_TRIANGLES, 0, 3);
        if let Some(tags) = tags {
            let mut raw = vec![0; w * h * 16];
            gl.bind_buffer(GL_PIXEL_PACK_BUFFER, 0);
            gl.read_buffer(GL_COLOR_ATTACHMENT1);
            gl.read_pixels_slice(w, h, GL_RGBA, GL_FLOAT, &mut raw);
            gl.read_buffer(GL_COLOR_ATTACHMENT0);
            gl.draw_buffers(&[GL_COLOR_ATTACHMENT0]);
            gl.fbo_tex_2d(GL_COLOR_ATTACHMENT1, 0);
            gl.delete_texture(attachment);
            tags.record(i, input.frame, w, &raw)?;
        }
        src = dst_tex;
    }
    Ok(())
}
