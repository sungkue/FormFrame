use super::*;
use crate::film::combustion::Combustion;

// One pair of MRTs per time level. Tiling the Z slices keeps the solver on GL 3.3.
#[derive(Default)]
struct Level {
    fbo: GLuint,
    field: GLuint,
    flow: GLuint,
}

#[derive(Default)]
pub(super) struct Volume {
    levels: [Level; 2],
    step: GLuint,
    draw: GLuint,
    tick: usize,
    cols: usize,
    size: [usize; 2],
}

impl Volume {
    pub(super) fn new(gl: &Gl, n: usize, limit: usize) -> R<Self> {
        let cols = ((2 * n) as f64).sqrt().ceil() as usize;
        let size = [cols * n, n.div_ceil(cols) * 2 * n];
        if size.into_iter().max().unwrap() > limit {
            return fail("vfx_combustion.resolution exceeds the GPU texture size");
        }
        let mut s = Self {
            cols,
            size,
            ..Self::default()
        };
        if let Err(e) = s.allocate(gl) {
            s.destroy(gl);
            return fail(&format!("vfx_combustion: {e}"));
        }
        Ok(s)
    }

    fn allocate(&mut self, gl: &Gl) -> R<()> {
        let program = |body: &str| {
            gl.compile_program(
                shaders::FULLSCREEN_VS,
                &format!("{}\n{body}", include_str!("volume.glsl")),
            )
        };
        self.step = program(include_str!("burn.glsl"))?;
        self.draw = program(concat!(
            "uniform int u_tone, u_tone_mode;\n",
            include_str!("../tone.glsl"),
            include_str!("plume.glsl")
        ))?;
        let [w, h] = self.size;
        gl.active_texture(0);
        for level in &mut self.levels {
            level.fbo = gl.gen_framebuffer();
            gl.bind_framebuffer(level.fbo);
            let tex = || Targets::new_tex_2d(gl, GL_RGBA16F, w, h, GL_RGBA, GL_FLOAT, GL_LINEAR);
            level.field = tex();
            level.flow = tex();
            gl.fbo_tex_2d(GL_COLOR_ATTACHMENT0, level.field);
            gl.fbo_tex_2d(GL_COLOR_ATTACHMENT1, level.flow);
            gl.draw_buffers(&[GL_COLOR_ATTACHMENT0, GL_COLOR_ATTACHMENT1]);
            gl.check_framebuffer()?;
        }
        Ok(())
    }

    pub(super) fn destroy(&self, gl: &Gl) {
        for l in &self.levels {
            gl.delete_framebuffer(l.fbo);
            gl.delete_texture(l.field);
            gl.delete_texture(l.flow);
        }
        gl.delete_program(self.step);
        gl.delete_program(self.draw);
    }

    fn bind_grid(&self, gl: &Gl, prog: GLuint, c: Combustion) {
        gl.u1i(prog, "u_n", c.resolution as i32);
        gl.u1i(prog, "u_cols", self.cols as i32);
        gl.u2f(prog, "u_atlas", self.size.map(|x| x as f32));
        gl.u1i(prog, "u_field", 0);
    }

    pub(super) fn advance(&mut self, gl: &Gl, vao: GLuint, c: Combustion, target: usize) {
        if self.tick == target {
            return;
        }
        gl.disable(GL_DEPTH_TEST);
        gl.disable(GL_CULL_FACE);
        gl.disable(GL_BLEND);
        gl.color_mask(true, true, true, true);
        gl.bind_vao(vao);
        gl.viewport(0, 0, self.size[0] as i32, self.size[1] as i32);
        if self.tick == 0 || self.tick > target {
            self.tick = 0;
            gl.bind_framebuffer(self.levels[0].fbo);
            gl.clear_color(0., 0., 0., 0.);
            gl.clear(GL_COLOR_BUFFER_BIT);
        }
        let p = self.step;
        gl.use_program(p);
        self.bind_grid(gl, p, c);
        gl.u1i(p, "u_flow", 1);
        gl.u3f(p, "u_wind", c.wind);
        gl.u1f(p, "u_smoke", c.smoke);
        gl.u1f(p, "u_turbulence", c.turbulence);
        while self.tick < target {
            let src = &self.levels[self.tick % 2];
            let dst = &self.levels[1 - self.tick % 2];
            let time = self.tick as f32 / 60.;
            gl.bind_framebuffer(dst.fbo);
            gl.active_texture(0);
            gl.bind_texture(GL_TEXTURE_2D, src.field);
            gl.active_texture(1);
            gl.bind_texture(GL_TEXTURE_2D, src.flow);
            gl.u1f(p, "u_t", time);
            gl.u1f(
                p,
                "u_feed",
                c.fuel * ((c.duration - time) * 60.).clamp(0., 1.),
            );
            gl.draw_arrays(GL_TRIANGLES, 0, 3);
            self.tick += 1;
        }
        gl.bind_framebuffer(0);
    }

    pub(super) fn composite(&self, f: &FrameCtx, c: Combustion, src: GLuint, rts: &[GLuint; 6]) {
        let gl = f.gl;
        let p = self.draw;
        let tex = self.levels[self.tick % 2].field;
        gl.use_program(p);
        self.bind_grid(gl, p, c);
        f.bind_lighting(p);
        gl.u1i(p, "u_tone", i32::from(f.shot.setup.film.tone));
        gl.u1i(p, "u_tone_mode", f.shot.setup.film.tone_mode);
        gl.u1i(p, "u_tonemap_sky", i32::from(f.sky_tonemapped));
        gl.active_texture(0);
        gl.bind_texture(GL_TEXTURE_2D, tex);
        if c.light > 0. {
            gl.tex_param_i(
                GL_TEXTURE_2D,
                GL_TEXTURE_MIN_FILTER,
                GL_LINEAR_MIPMAP_LINEAR,
            );
            gl.generate_mipmap(GL_TEXTURE_2D);
        }
        for (slot, name, t) in [
            (1, "u_scene", src),
            (2, "u_depth", rts[1]),
            (3, "u_base", rts[3]),
        ] {
            gl.active_texture(slot);
            gl.bind_texture(GL_TEXTURE_2D, t);
            gl.u1i(p, name, slot as i32);
        }
        gl.u3f(
            p,
            "u_source",
            (c.origin - f.input.origin).a().map(|x| x as f32),
        );
        gl.u1f(p, "u_light", c.light);
        gl.u1f(p, "u_width", c.width);
        gl.u1i(p, "u_steps", c.steps as i32);
        gl.u1f(
            p,
            "u_fade",
            ((c.duration + 3. - self.tick as f32 / 60.) * 2.).clamp(0., 1.),
        );
        gl.draw_arrays(GL_TRIANGLES, 0, 3);
    }
}
