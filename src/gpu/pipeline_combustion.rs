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

/// Keep one completed field on its owning GL context. The two levels contain
/// all state read by burn.glsl. Lighting, view, draw steps and position are draw inputs.
pub(super) struct Checkpoint {
    pub config: Combustion,
    pub volume: Volume,
    pub stored: std::time::Instant,
}
impl Checkpoint {
    pub fn bytes(&self) -> usize {
        let [w, h] = self.volume.size;
        // Two RGBA16F levels of flow and two fields with their full mip chains.
        4 * (w * h * 4 + rgba8_mip_bytes(w, h))
    }

    pub fn reusable(&self, c: Combustion, target: usize) -> bool {
        let prev = self.config;
        let tick = self.volume.tick;
        if tick == 0
            || tick > target
            || prev.resolution != c.resolution
            || prev.wind.map(f32::to_bits) != c.wind.map(f32::to_bits)
            || prev.smoke.to_bits() != c.smoke.to_bits()
            || prev.turbulence.to_bits() != c.turbulence.to_bits()
            || prev.fuel.to_bits() != c.fuel.to_bits()
            || prev.dir.map(f32::to_bits) != c.dir.map(f32::to_bits)
            || prev.jet_speed.to_bits() != c.jet_speed.to_bits()
            || prev.nozzle.map(f32::to_bits) != c.nozzle.map(f32::to_bits)
            || prev.ground_deflect.to_bits() != c.ground_deflect.to_bits()
        {
            return false;
        }
        // An edit after the checkpoint is safe only if every previous feed is identical.
        prev.duration == c.duration
            || (0..tick).all(|i| feed(prev, i).to_bits() == feed(c, i).to_bits())
    }
}

fn feed(c: Combustion, tick: usize) -> f32 {
    let time = tick as f32 / 60.;
    c.fuel * ((c.duration - time) * 60.).clamp(0., 1.)
}

/// Where the spill light sits: 0.154 widths past the nozzle, farther along a fast jet.
fn fire_center(c: Combustion) -> [f32; 3] {
    let reach = 0.154 + (0.03 * c.jet_speed).min(0.3);
    let [x, y, z] = std::array::from_fn(|i| c.nozzle[i] + c.dir[i] * reach);
    [x, y.max(0.05), z]
}

/// Cold flow clears the jet for a quarter second after the fuel ends.
fn thrust(c: Combustion, tick: usize) -> f32 {
    (1. - (tick as f32 / 60. - c.duration) * 4.).clamp(0., 1.)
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
                &format!("{}\n{body}", include_str!("pipeline/volume.glsl")),
            )
        };
        self.step = program(include_str!("pipeline/burn.glsl"))?;
        self.draw = program(concat!(
            "uniform int u_tone, u_tone_mode;\n",
            include_str!("tone.glsl"),
            include_str!("pipeline/plume.glsl")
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
        gl.u3f(p, "u_dir", c.dir);
        gl.u3f(p, "u_nozzle_uv", c.nozzle);
        // shortcut: past 16 widths/s one step crosses a quarter of the box, substep to go faster.
        gl.u1f(p, "u_jet_speed", c.jet_speed.min(16.));
        gl.u1f(p, "u_ground_deflect", c.ground_deflect);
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
            gl.u1f(p, "u_feed", feed(c, self.tick));
            gl.u1f(p, "u_thrust", thrust(c, self.tick));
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
        let film = &f.shot.setup.film;
        gl.u1i(
            p,
            "u_expose_sky",
            i32::from(film.pbr && film.background_source.takes_exposure()),
        );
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
        gl.u3f(p, "u_fire", fire_center(c));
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn combustion_restores_only_unchanged_physical_history() {
        let c = Combustion::parse(&crate::parse(br#"{"pos":[0,0,0],"t1":2}"#).unwrap())
            .unwrap()
            .unwrap();
        let checkpoint = Checkpoint {
            config: c,
            stored: std::time::Instant::now(),
            volume: Volume {
                tick: 30,
                ..Default::default()
            },
        };
        assert!(checkpoint.reusable(
            Combustion {
                light: 0.,
                duration: 1.,
                ..c
            },
            60
        ));
        assert!(checkpoint.reusable(c, 30));
        assert!(!checkpoint.reusable(c, 29));
        assert!(!checkpoint.reusable(Combustion { duration: 0.3, ..c }, 60));
        assert!(!checkpoint.reusable(Combustion { wind: [1.; 3], ..c }, 60));
        assert!(!checkpoint.reusable(Combustion { fuel: 0.8, ..c }, 60));
        for jet in [
            Combustion {
                dir: [0., -1., 0.],
                ..c
            },
            Combustion { jet_speed: 3., ..c },
            Combustion {
                nozzle: [0.5, 0.85, 0.5],
                ..c
            },
            Combustion {
                ground_deflect: 1.,
                ..c
            },
        ] {
            assert!(!checkpoint.reusable(jet, 60), "{jet:?}");
        }
    }

    #[test]
    fn combustion_spill_light_stays_put_for_a_campfire() {
        let c = Combustion::parse(&crate::parse(br#"{"pos":[0,0,0]}"#).unwrap());
        assert_eq!(fire_center(c.unwrap().unwrap()), [0.5, 0.2, 0.5]);
    }

    fn fire(extra: &str) -> Combustion {
        let j = format!(r#"{{"pos":[0,0,0],"width":1,"resolution":32,"t1":5{extra}}}"#);
        Combustion::parse(&crate::parse(j.as_bytes()).unwrap())
            .unwrap()
            .unwrap()
    }

    /// Chemicals then flow of every voxel after `ticks`, as (position in box widths, RGBA).
    fn simulate(
        gl: &Gl,
        v: &mut Volume,
        c: Combustion,
        ticks: usize,
    ) -> [Vec<([f32; 3], [f32; 4])>; 2] {
        let vao = gl.gen_vao();
        v.advance(gl, vao, c, ticks);
        let ([w, h], n) = (v.size, c.resolution);
        gl.bind_framebuffer(v.levels[ticks % 2].fbo);
        [GL_COLOR_ATTACHMENT0, GL_COLOR_ATTACHMENT1].map(|attachment| {
            let mut raw = vec![0; w * h * 16];
            gl.read_buffer(attachment);
            gl.read_pixels_slice(w, h, GL_RGBA, GL_FLOAT, &mut raw);
            let rgba = |x: usize, y: usize| {
                std::array::from_fn(|k| {
                    let at = ((y * w + x) * 4 + k) * 4;
                    f32::from_ne_bytes(raw[at..at + 4].try_into().unwrap())
                })
            };
            let mut cells = vec![];
            for z in 0..n {
                for y in 0..2 * n {
                    for x in 0..n {
                        let pos = [x, y, z].map(|i| (i as f32 + 0.5) / n as f32);
                        cells.push((pos, rgba(z % v.cols * n + x, z / v.cols * 2 * n + y)));
                    }
                }
            }
            cells
        })
    }

    #[test]
    fn combustion_jet_follows_dir_and_spreads_over_the_ground() {
        let run = crate::gpu::with_scratch_gl(|gl, _| {
            let heat = |extra: &str, inside: fn([f32; 3]) -> bool| {
                let c = fire(extra);
                let mut v = Volume::new(gl, c.resolution, 16384).unwrap();
                let [chemicals, flow] = simulate(gl, &mut v, c, 60);
                v.destroy(gl);
                for (p, x) in chemicals.iter().chain(&flow) {
                    assert!(x.iter().all(|x| x.is_finite()), "{extra} {p:?} {x:?}");
                }
                if c.jet_speed == 0. && c.dir[1] >= 0. {
                    assert!(flow.iter().all(|(_, v)| v[1] >= 0.), "{extra}");
                }
                chemicals
                    .iter()
                    .filter(|(p, _)| inside(*p))
                    .map(|(_, x)| x[1])
                    .sum::<f32>()
            };
            let ring = |p: [f32; 3]| p[1] < 0.12 && (p[0] - 0.5).hypot(p[2] - 0.5) > 0.3;
            let right = |p: [f32; 3]| p[0] > 0.75;
            let left = |p: [f32; 3]| p[0] < 0.25;

            let down = r#","dir":[0,-1,0],"jet_speed":6"#;
            let spread = heat(down, ring);
            let through = heat(&format!(r#"{down},"ground_deflect":0"#), ring);
            assert!(spread > 20. && spread > 5. * through, "{spread} {through}");
            let fast = heat(r#","dir":[0,-1,0],"jet_speed":50"#, ring);
            assert!(fast > 20., "{fast}");

            let side = r#","dir":[1,0,0],"jet_speed":6,"nozzle_uv":[0.3,0.5,0.5]"#;
            let (ahead, behind) = (heat(side, right), heat(side, left));
            assert!(ahead > 20. && ahead > 5. * behind, "{ahead} {behind}");

            let above = heat("", |p| p[1] > 0.3);
            assert!(above > 20., "{above}");
        });
        if let Err(e) = run {
            eprintln!("skipped, no GL context: {e}");
        }
    }
}
