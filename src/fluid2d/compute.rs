//! GPU grid integration for height-aware shot layers. A single worker call owns
//! the live state. Only one four-channel gas field crosses back per output frame.
use super::*;
use crate::gpu::gl::{GL_DYNAMIC_DRAW, GL_NO_ERROR, GL_SHADER_STORAGE_BUFFER as SSBO, Gl};

const KERNELS: [&str; 6] = [
    include_str!("advect.glsl"),
    include_str!("div.glsl"),
    include_str!("coarse.glsl"),
    include_str!("pressure.glsl"),
    include_str!("lift.glsl"),
    include_str!("flux.glsl"),
];
struct State<'a> {
    gl: &'a Gl,
    buffers: [u32; 9],
    programs: [u32; 6],
}
impl Drop for State<'_> {
    fn drop(&mut self) {
        self.gl.use_program(0);
        self.gl.bind_buffer(SSBO, 0);
        for b in self.buffers {
            if b != 0 {
                self.gl.delete_buffer(b)
            }
        }
        for p in self.programs {
            if p != 0 {
                self.gl.delete_program(p)
            }
        }
    }
}
impl State<'_> {
    fn check(&self) -> Result<(), String> {
        match self.gl.get_error() {
            GL_NO_ERROR => Ok(()),
            code => Err(format!("fluid compute GL error {code:x}")),
        }
    }
    fn run(&self, pass: usize, groups: usize, slots: [usize; 6]) -> Result<(), String> {
        let [a, b, c, d, e, f] = slots.map(|i| self.buffers[i]);
        self.gl.use_program(self.programs[pass]);
        self.gl.dispatch(
            [groups as u32, groups as u32, 1],
            &[a, b, c, d, e, f, self.buffers[7], self.buffers[8]],
        )
    }
}

pub(super) fn bake(
    cfg: &Fluid2dConfig,
    key: Arc<FluidKey>,
    budget: usize,
) -> Result<FluidBake, String> {
    let ctx = crate::system::context();
    let cfg = cfg.clone();
    let _lease = crate::gpu::try_lease_gpu().ok_or("GPU busy")?;
    // a machine without a GPU ends here, and the bake then runs on the CPU
    let baked = crate::gpu::with_compute(move |gl| {
        crate::system::with_context(ctx, || integrate(gl, cfg, key, budget))
    })?;
    crate::system::mark_gpu_active();
    baked
}

fn integrate(
    gl: &Gl,
    cfg: Fluid2dConfig,
    key: Arc<FluidKey>,
    budget: usize,
) -> Result<FluidBake, String> {
    if !gl.supports_compute() {
        return Err("no compute support".into());
    }
    let n = cfg.vel_n;
    let g = cfg.gas_n;
    let max = gl.get_integer(0x90DE).max(0) as usize; // MAX_SHADER_STORAGE_BLOCK_SIZE
    if (g * g).max(n * n) > max / 16 || gl.get_integer(0x90DB) < 8 {
        return Err("compute storage limit".into());
    }
    let mut state = State {
        gl,
        buffers: [0; 9],
        programs: [0; 6],
    };
    for (i, source) in KERNELS.iter().enumerate() {
        state.programs[i] = gl
            .compile_compute(&[include_str!("head.glsl"), "\n", source].concat())
            .map_err(|err| format!("kernel {i}: {err}"))?;
    }
    // 0..4 velocity, psi, advected velocity, advected psi, divergence;
    // 5,6 band ping-pong; 7 forcing; 8 pressure ping-pong.
    let zero = vec![[0f32; 4]; (g * g).max(n * n)];
    for i in 0..9 {
        let b = gl.gen_buffer();
        state.buffers[i] = b;
        gl.bind_buffer(SSBO, b);
        let len = if i == 5 || i == 6 { g * g } else { n * n };
        if matches!(i, 0 | 1 | 5) {
            gl.buffer_data_slice(SSBO, &zero[..len], GL_DYNAMIC_DRAW);
        } else if i != 7 {
            gl.buffer_data_empty(SSBO, len * if i == 8 { 8 } else { 16 }, GL_DYNAMIC_DRAW);
        }
        state.check()?;
    }
    drop(zero);
    let mut frames = Vec::with_capacity(key.frames.len() - key.start);
    let mut gas_bytes = 0usize;
    let mut args = Vec::<[f32; 4]>::new();
    let mut clock = 0.;
    let mut prev = None;
    let heights = volume_centres(&cfg);
    let h = cfg.size_m / n as f64;
    let groups = n.div_ceil(16);
    let iterations = cfg.jacobi + cfg.jacobi % 2;
    for (f, steps) in key.frames.iter().enumerate() {
        crate::system::check_canceled().map_err(|e| e.to_string())?;
        for (index, s) in steps.iter().enumerate() {
            let win = s.center.map(|x| ((x - cfg.size_m * 0.5) / h).floor() * h);
            let old = prev.unwrap_or(win);
            prev = Some(win);
            clock += s.dt;
            if s.dt <= 0. {
                continue;
            }
            let v4 = |q: [f64; 4]| q.map(|x| x as f32);
            args.clear();
            args.extend([
                [n as f32, g as f32, cfg.size_m as f32, s.dt as f32],
                v4([win[0], win[1], win[0] - old[0], win[1] - old[1]]),
                [
                    clock as f32,
                    s.vents.len() as f32,
                    s.cols.len() as f32,
                    cfg.settle_y as f32,
                ],
                heights,
                v4([cfg.vorticity, cfg.swirl, cfg.damp, cfg.max_speed]),
                v4([cfg.thin, cfg.erode, cfg.fray, cfg.sink_rate]),
                [index as f32, steps.len() as f32, iterations as f32, 0.],
                v4([cfg.fibre_freq[0], cfg.fibre_freq[1], 0., 0.]),
            ]);
            for v in &s.vents {
                args.extend([
                    v4([v.ax, v.az, v.bx, v.bz]),
                    v4([v.vx, v.vz, v.push, v.push_steps]),
                    v4([v.radius, v.dose, v.ha, v.hb]),
                    v4([v.along, 0., 0., 0.]),
                ]);
            }
            for c in &s.cols {
                args.extend([
                    v4([c.x, c.z, c.r, c.rest_push]),
                    v4([c.vx, c.vz, c.travel[0], c.travel[1]]),
                ]);
            }
            if args.len() > max / 16 || args.iter().flatten().any(|x| !x.is_finite()) {
                return Err("forcing out of range".into());
            }
            gl.bind_buffer(SSBO, state.buffers[7]);
            gl.buffer_data_slice(SSBO, &args, GL_DYNAMIC_DRAW);
            state.check()?;
            state.run(0, groups, [0, 1, 0, 0, 2, 3])?;
            state.run(1, groups, [2, 2, 2, 2, 4, 0])?;
            if (16..=256).contains(&n) && iterations > 0 {
                state.run(2, 1, [4, 4, 4, 4, 0, 1])?;
            }
            let mut parity = 0;
            for k in (0..iterations).step_by(3) {
                let prog = state.programs[3];
                gl.use_program(prog);
                gl.u1i(prog, "parity", parity);
                gl.u1i(prog, "count", (iterations - k) as i32);
                state.run(3, n.div_ceil(10), [4, 4, 4, 4, 0, 1])?;
                parity ^= 1;
            }
            gl.use_program(state.programs[4]);
            gl.u1i(state.programs[4], "parity", parity);
            state.run(4, groups, [2, 3, 4, 4, 0, 1])?;
            for axis in 0..2 {
                gl.use_program(state.programs[5]);
                gl.u1i(state.programs[5], "axis", axis as i32);
                state.run(5, g.div_ceil(16), [5 + axis, 0, 1, 4, 6 - axis, 2])?;
            }
        }
        if f < key.start {
            continue;
        }
        let mut bands = vec![[0f32; 4]; g * g];
        gl.bind_buffer(SSBO, state.buffers[5]);
        // SAFETY: bands is exclusively borrowed, each [f32; 4] occupies 16 initialized
        // bytes without padding, and all f32 bit patterns are valid.
        let bytes = unsafe {
            std::slice::from_raw_parts_mut(bands.as_mut_ptr().cast::<u8>(), bands.len() * 16)
        };
        gl.get_buffer_sub_data(SSBO, 0, bytes);
        state.check()?;
        let mut live = false;
        let mut spans = Vec::with_capacity(g);
        let mut total = 0;
        for row in bands.chunks_exact(g) {
            let mut first = g;
            let mut end = 0;
            for (x, b) in row.iter().enumerate() {
                if *b == [0.; 4] {
                    continue;
                }
                let [mass, moment] = moments(*b, heights);
                if !mass.is_finite() || !moment.is_finite() || b.iter().any(|x| *x < 0.) {
                    return Err("invalid band mass".into());
                }
                live |= mass >= 1e-4;
                first = first.min(x);
                end = x + 1;
            }
            let count = end.saturating_sub(first);
            total += count;
            spans.push([first as u32, count as u32]);
        }
        if !live {
            frames.push(None);
            continue;
        }
        let mut compact = Vec::with_capacity(total);
        for (row, &[x, count]) in bands.chunks_exact(g).zip(&spans) {
            compact.extend_from_slice(&row[x as usize..(x + count) as usize]);
        }
        let snapshot = FluidFrameSnapshot {
            window_xz: prev.ok_or("missing origin")?.map(|x| x as f32),
            size_m: cfg.size_m as f32,
            floor_y: cfg.floor_y as f32,
            gas_n: g,
            gas: Vec::new(),
            row_spans: spans,
            bands: Some(Arc::new(compact)),
        };
        gas_bytes = gas_bytes.saturating_add(snapshot.buffer_bytes());
        if gas_bytes > budget {
            return Err("snapshot budget".into());
        }
        frames.push(Some(snapshot));
    }
    Ok(FluidBake {
        key,
        frames: frames.into(),
        gas_bytes,
        checkpoints: Vec::new(),
    })
}

fn moments(b: [f32; 4], h: [f32; 4]) -> [f32; 2] {
    [
        b.iter().sum(),
        b[0] * h[0] + b[1] * h[1] + b[2] * h[2] + b[3] * h[3],
    ]
}
impl FluidFrameSnapshot {
    pub(crate) fn expand(&self, cfg: &Fluid2dConfig) -> Option<Self> {
        if self.row_spans.is_empty() {
            return None;
        }
        let packed = self.bands.as_ref()?;
        let mut out = vec![[0.; 4]; self.gas_n * self.gas_n];
        let mut gas = vec![[0.; 2]; out.len()];
        let h = volume_centres(cfg);
        let mut start = 0;
        for (z, &[x, count]) in self.row_spans.iter().enumerate() {
            let i = z * self.gas_n + x as usize;
            let count = count as usize;
            let values = &packed[start..start + count];
            out[i..i + count].copy_from_slice(values);
            for (dest, v) in gas[i..i + count].iter_mut().zip(values) {
                *dest = moments(*v, h);
            }
            start += count;
        }
        Some(Self {
            gas,
            bands: Some(Arc::new(out)),
            row_spans: Vec::new(),
            gas_n: self.gas_n,
            window_xz: self.window_xz,
            size_m: self.size_m,
            floor_y: self.floor_y,
        })
    }
}

#[cfg(test)]
#[test]
#[ignore = "requires an OpenGL 4.3 context"]
fn compute_bake_holds_frames_and_replays() {
    let cfg = Fluid2dConfig {
        volumetric: true,
        compute_allowed: true,
        vel_n: 47,
        gas_n: 97,
        size_m: 7.,
        thin: 0.,
        erode: 0.,
        swirl: 0.,
        vorticity: 0.,
        ..Default::default()
    };
    let make = |start, sweep: bool| {
        let mut key = FluidKey::new(&cfg, start, 4, [0.; 2]);
        for f in 0..5 {
            let mut steps = Vec::new();
            if f != 2 {
                let mut vents = Vec::new();
                if f == 0 {
                    vents.push(ActiveVent {
                        ax: 0.,
                        az: 0.,
                        bx: 0.,
                        bz: 0.,
                        vx: 0.,
                        vz: 0.,
                        push: 0.,
                        push_steps: 1.,
                        radius: 0.48,
                        dose: 0.6,
                        ha: 0.52,
                        hb: 0.52,
                        along: 0.,
                    });
                }
                steps.push(GridStep {
                    center: [if f >= 3 { 0.4 } else { 0. }, 0.],
                    dt: 1. / 48.,
                    vents,
                    cols: if sweep && f == 1 {
                        vec![ActiveCollider {
                            x: 0.5,
                            z: 0.,
                            r: 0.14,
                            travel: [1., 0.],
                            vx: 0.,
                            vz: 0.,
                            rest_push: 0.,
                        }]
                    } else {
                        Vec::new()
                    },
                });
            }
            key.frames.push(steps);
        }
        bake(&cfg, Arc::new(key), 64 << 20).unwrap()
    };
    let full = make(0, false);
    let tail = make(2, false);
    let swept = make(0, true);
    let mid = cfg.gas_n * cfg.gas_n / 2;
    let density = |frame: &FluidFrameSnapshot| frame.expand(&cfg).unwrap().gas[mid][0];
    assert!(density(full.frames[1].as_ref().unwrap()) > 0.);
    assert_eq!(density(swept.frames[1].as_ref().unwrap()), 0.);
    let frame = |i: usize| full.frames[i].as_ref().unwrap();
    assert_eq!(frame(1).bands, frame(2).bands);
    for f in 2..5 {
        let b = tail.frames[f - 2].as_ref().unwrap();
        assert_eq!(
            frame(f).expand(&cfg).unwrap().gas,
            b.expand(&cfg).unwrap().gas
        );
        assert_eq!(frame(f).bands, b.bands);
    }
    let centroid = |f| {
        let snap = frame(f).expand(&cfg).unwrap();
        let mut mx = 0.;
        let mut mass = 0.;
        for (i, &[r, _]) in snap.gas.iter().enumerate() {
            mass += r;
            mx += r
                * (snap.window_xz[0]
                    + ((i % snap.gas_n) as f32 + 0.5) * snap.size_m / snap.gas_n as f32);
        }
        assert!(mass > 0.);
        mx / mass
    };
    assert!((centroid(4) - centroid(0)).abs() < cfg.size_m as f32 / cfg.gas_n as f32);
}
