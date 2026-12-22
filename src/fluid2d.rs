use crate::{
    R, fail,
    json::*,
    math::V,
    vfx::{Clock, time_before},
};
use std::sync::Arc;

/// Smallest vent / collider radius in metres the solver runs; smaller request values run at it.
const MIN_VENT_RADIUS: f64 = 0.02;
const MIN_COLLIDER_RADIUS: f64 = 0.05;
const FRAME_SLICE_S: f64 = 1.0 / 15.0;
const MAX_STEPS_PER_FRAME: usize = 4096;
const MAX_SHOT_WORK: usize = 2_000_000;

#[inline]
pub(crate) fn fract_glsl(x: f64) -> f64 {
    x - x.floor()
}

#[inline]
pub(crate) fn smoothstep(e0: f64, e1: f64, x: f64) -> f64 {
    let span = (e1 - e0).max(1e-9);
    let t = ((x - e0) / span).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
pub(crate) fn hash2(px: f64, py: f64) -> f64 {
    fract_glsl((px * 12.9898 + py * 78.233).sin() * 43758.5453)
}

#[inline]
pub(crate) fn noise2(px: f64, py: f64) -> f64 {
    let kx = px.floor();
    let ky = py.floor();
    let fx = px - kx;
    let fy = py - ky;
    let ux = fx * fx * (3.0 - 2.0 * fx);
    let uy = fy * fy * (3.0 - 2.0 * fy);
    let a = hash2(kx, ky);
    let b = hash2(kx + 1.0, ky);
    let c = hash2(kx, ky + 1.0);
    let d = hash2(kx + 1.0, ky + 1.0);
    let l0 = a + (b - a) * ux;
    let l1 = c + (d - c) * ux;
    l0 + (l1 - l0) * uy
}

#[inline]
fn eddy2(qx: f64, qy: f64) -> [f64; 2] {
    const E: f64 = 0.2;
    let inv = 1.0 / (2.0 * E);
    [
        (noise2(qx, qy + E) - noise2(qx, qy - E)) * inv,
        (noise2(qx - E, qy) - noise2(qx + E, qy)) * inv,
    ]
}

#[derive(Clone, Debug)]
pub struct FluidVentSpec {
    pub static_from: Option<V>,
    pub static_to: Option<V>,
    pub attach_actor: Option<usize>,
    pub attach_bone: Option<usize>,
    pub attach_offset: V,
    /// `attach.space`: axes of `attach_offset` (bone for static vents, which have no attach).
    pub attach_space: crate::bind::Space,
    pub t0: f64,
    pub t1: f64,
    pub vel: Option<[f64; 2]>,
    pub dose: f64,
    pub radius: f64,
    pub push: f64,
    pub height: Option<f64>,
    /// Per-axis cap (m/s) on the velocity an attached vent derives from its bone's motion.
    pub max_axis_speed: f64,
}

impl FluidVentSpec {
    fn velocity_push(&self, share: f64) -> (f64, f64) {
        if self.t1 == self.t0 {
            return (self.push, 1.);
        }
        // The original 0.45 blend was applied at 30 fps × 2 grid steps per frame.
        (self.push * 0.45, (self.t1 - self.t0) * share * 60.)
    }

    fn fraction(&self, last: f64, now: f64, initial_dt: f64) -> f64 {
        // One-shot pulses belong to exactly one interval (last, now], even between samples.
        if self.t1 == self.t0 {
            return f64::from(
                (time_before(last, self.t0) && !time_before(now, self.t0))
                    || (now == 0. && self.t0 == 0.),
            );
        }
        let span = self.t1 - self.t0;
        // Frame zero is primed with one step. Only the remaining dose is spread over the stroke.
        let initial = if self.t0 <= 0. && self.t1 >= 0. {
            (initial_dt / span).min(1.)
        } else {
            0.
        };
        if now == 0. {
            return initial;
        }
        let overlap = (now.min(self.t1) - last.max(self.t0)).max(0.);
        (1. - initial) * (overlap / span)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct FluidColliderSpec {
    pub actor: usize,
    pub bone: Option<usize>,
    pub radius: f64,
    pub rest_push: f64,
    pub max_speed: f64,
}

#[derive(Clone, Debug)]
pub struct Fluid2dConfig {
    /// Height-resolved motion on the same XZ grids. Resolved once at parse time.
    pub volumetric: bool,
    pub(crate) compute_allowed: bool,
    pub vel_n: usize,
    pub gas_n: usize,
    pub jacobi: usize,
    pub size_m: f64,
    pub center: [f64; 2],
    pub follow_actor: Option<usize>,
    pub floor_y: f64,
    pub rows: usize,
    pub vorticity: f64,
    pub swirl: f64,
    pub damp: f64,
    pub max_speed: f64,
    pub thin: f64,
    pub erode: f64,
    pub fray: f64,
    pub settle_y: f64,
    pub sink_rate: f64,
    pub color: [f64; 3],
    pub opacity: f64,
    pub wash_steps: [f64; 3],
    pub standing_clear: [f64; 2],
    pub substeps: usize,
    /// Explicit cap (s) on simulated time within one frame.
    pub max_frame_dt: Option<f64>,
    /// Across-the-stroke frequencies (1/m) of the two ink fibre noises.
    pub fibre_freq: [f64; 2],
    pub vents: Vec<FluidVentSpec>,
    pub colliders: Vec<FluidColliderSpec>,
    /// `colliders` was omitted and `follow_actor` generated `colliders[0]`.
    pub auto_collider: bool,
}

impl Default for Fluid2dConfig {
    fn default() -> Self {
        Self {
            volumetric: false,
            compute_allowed: false,
            vel_n: 64,
            gas_n: 128,
            jacobi: 12,
            size_m: 8.0,
            center: [0.0, 0.0],
            follow_actor: None,
            floor_y: 0.0,
            rows: 32,
            vorticity: 4.0,
            swirl: 5.0,
            damp: 2.2,
            max_speed: 6.0,
            thin: 2.0,
            erode: 0.36,
            fray: 11.0,
            settle_y: 0.35,
            sink_rate: 1.6,
            color: [0.015, 0.012, 0.010],
            opacity: 1.0,
            wash_steps: [0.20, 0.14, 0.16],
            standing_clear: [0.10, 0.35],
            substeps: 2,
            max_frame_dt: None,
            fibre_freq: [21.0, 48.0],
            vents: Vec::new(),
            colliders: Vec::new(),
            auto_collider: false,
        }
    }
}

#[derive(Clone)]
pub struct FluidFrameSnapshot {
    pub window_xz: [f32; 2],
    pub size_m: f32,
    pub floor_y: f32,
    pub gas_n: usize,
    pub gas: Vec<[f32; 2]>,
    // A GPU bake stores only the occupied span in each row. No quantization.
    row_spans: Vec<[u32; 2]>,
    pub bands: Option<Arc<Vec<[f32; 4]>>>,
}

impl FluidFrameSnapshot {
    fn band_bytes(cells: usize) -> usize {
        cells
            .saturating_mul(size_of::<[f32; 4]>())
            .saturating_add(size_of::<Vec<[f32; 4]>>() + 2 * size_of::<usize>())
    }

    fn buffer_bytes(&self) -> usize {
        let bands = self
            .bands
            .as_ref()
            .map_or(0, |b| Self::band_bytes(b.capacity()));
        (self.gas.capacity() * size_of::<[f32; 2]>())
            .saturating_add(bands)
            .saturating_add(self.row_spans.capacity() * size_of::<[u32; 2]>())
    }
}

pub struct FluidLayer {
    pub config: Fluid2dConfig,
    pub frames: Arc<[Option<FluidFrameSnapshot>]>,
}

// Resolve all attachment, dose and clock inputs before looking up grid work.
// A late edit can reuse earlier frames even if it changed the number of vents.
struct GridStep {
    dt: f64,
    center: [f64; 2],
    vents: Vec<ActiveVent>,
    cols: Vec<ActiveCollider>,
}

impl PartialEq for GridStep {
    fn eq(&self, other: &Self) -> bool {
        self.dt.to_bits() == other.dt.to_bits()
            && self.center.map(f64::to_bits) == other.center.map(f64::to_bits)
            && self
                .vents
                .iter()
                .map(ActiveVent::cache_bits)
                .eq(other.vents.iter().map(ActiveVent::cache_bits))
            && self
                .cols
                .iter()
                .map(ActiveCollider::cache_bits)
                .eq(other.cols.iter().map(ActiveCollider::cache_bits))
    }
}

impl Eq for GridStep {}

#[derive(PartialEq, Eq)]
struct FluidKey {
    solver: String,
    start: usize,
    frames: Vec<Vec<GridStep>>,
}

impl std::hash::Hash for FluidKey {
    fn hash<H: std::hash::Hasher>(&self, h: &mut H) {
        // Include animated source values as well as the common solver settings.
        (&self.solver, self.start, self.frames.len()).hash(h);
        for step in self.frames.iter().flatten() {
            step.dt.to_bits().hash(h);
            step.center.map(f64::to_bits).hash(h);
            for v in &step.vents {
                v.cache_bits().hash(h);
            }
            for c in &step.cols {
                c.cache_bits().hash(h);
            }
        }
    }
}

impl FluidKey {
    fn new(cfg: &Fluid2dConfig, start: usize, end: usize, center: [f64; 2]) -> Self {
        // All active forcing, including motion-derived velocities and cumulative
        // vent distance, is captured exactly in frames. Keep grid settings,
        // including the resolved volumetric flag, independent of render color.
        let normalized = Fluid2dConfig {
            center,
            rows: 0,
            color: [0.; 3],
            opacity: 0.,
            wash_steps: [0.; 3],
            standing_clear: [0.; 2],
            vents: Vec::new(),
            colliders: Vec::new(),
            auto_collider: false,
            ..cfg.clone()
        };
        Self {
            solver: format!(
                "{normalized:?} {:?}",
                cfg.volumetric.then(|| volume_centres(cfg))
            ),
            start,
            frames: Vec::with_capacity(end + 1),
        }
    }
}

// Pressure seeds the next Jacobi solve. The other scratch arrays and was_window
// are overwritten before use. Keep the two live height fields on volumetric
// layers only. Their ping-pong buffers do not need to be checkpointed.
struct Checkpoint {
    next: usize,
    clock: f64,
    window: [f64; 2],
    vel: Vec<[f64; 2]>,
    p: Vec<f64>,
    gas: Vec<[f64; 2]>,
    air4: Vec<[f32; 4]>,
    bands: Vec<[f32; 4]>,
}

struct FluidBake {
    key: Arc<FluidKey>,
    frames: Arc<[Option<FluidFrameSnapshot>]>,
    gas_bytes: usize,
    checkpoints: Vec<Checkpoint>,
}

// Space snapshots evenly. Balancing the number of retained grids against
// the number of frames replayed after an edit gives square-root spacing.
fn checkpoint_interval(frames: usize, available: usize, bytes: usize) -> Option<usize> {
    let slots = (available / bytes).min(frames.isqrt());
    (slots > 0).then(|| frames.div_ceil(slots))
}

impl FluidBake {
    fn prefix(&self, key: &FluidKey) -> usize {
        if key.solver != self.key.solver || key.start < self.key.start {
            return 0;
        }
        let same = key
            .frames
            .iter()
            .zip(&self.key.frames)
            .take_while(|(a, b)| a == b)
            .count();
        self.checkpoints
            .iter()
            .rev()
            .find(|c| c.next <= same)
            .map_or(0, |c| c.next)
    }
}

pub struct FluidSystem {
    pub layers: Vec<FluidLayer>,
    sim_s: f64,
    /// Number of stepped frames, including frame zero and warm-up, excluding holds.
    sim_frames: usize,
    sim_steps: Vec<usize>,
}

fn frame_step(
    cfg: &Fluid2dConfig,
    frame: usize,
    prev: f64,
    cur: f64,
    initial_dt: f64,
) -> R<(usize, f64)> {
    let dt = cur - prev;
    if !dt.is_finite() {
        return fail("actor clock has a non-finite fluid interval");
    }
    if frame == 0 {
        return Ok((1, initial_dt));
    }
    if dt <= 0.0 {
        return Ok((0, 0.0));
    }
    let (slices, integrated) = if let Some(cap) = cfg.max_frame_dt {
        (1.0, dt.min(cap))
    } else {
        let whole = (dt / FRAME_SLICE_S).floor();
        // Actor-clock subtraction can put an exact 1/15 s multiple a few ulps above a boundary.
        let slices = if time_before(prev + whole * FRAME_SLICE_S, cur) {
            whole + 1.0
        } else {
            whole.max(1.0)
        };
        (slices, dt)
    };
    let steps = (slices <= MAX_STEPS_PER_FRAME as f64)
        .then(|| (slices as usize).checked_mul(cfg.substeps))
        .flatten()
        .filter(|&n| (1..=MAX_STEPS_PER_FRAME).contains(&n))
        .ok_or_else(|| {
            format!(
                "fluid simulation requires more than {MAX_STEPS_PER_FRAME} grid steps in one frame"
            )
        })?;
    Ok((steps, integrated))
}

fn time_work(
    configs: &[Fluid2dConfig],
    end: usize,
    fps: f64,
    clock: &Clock,
) -> R<(usize, Vec<usize>)> {
    if configs.is_empty() {
        return Ok((0, Vec::new()));
    }
    for (li, cfg) in configs.iter().enumerate() {
        if cfg.vel_n.checked_mul(cfg.vel_n).is_none()
            || cfg.gas_n.checked_mul(cfg.gas_n).is_none()
            || cfg.jacobi.checked_add(cfg.jacobi % 2).is_none()
        {
            return fail(&format!(
                "vfx_fluid_2d.{li}: grid or pressure iteration count overflows"
            ));
        }
    }
    if end
        .checked_add(1)
        .and_then(|n| n.checked_mul(configs.len()))
        .is_none_or(|checks| checks > MAX_SHOT_WORK)
    {
        return fail(&format!(
            "fluid shot exceeds {MAX_SHOT_WORK} frame/layer timing checks, including warm-up"
        ));
    }
    let mut totals = vec![0; configs.len()];
    let mut total_steps = 0;
    let mut frames = 0;
    let mut prev = clock.at(0.0);
    let initial_dt = 1.0 / fps.max(30.0);
    for frame in 0..=end {
        let cur = clock.at(frame as f64 / fps);
        frames += usize::from(frame == 0 || cur > prev);
        for (li, (cfg, total)) in configs.iter().zip(&mut totals).enumerate() {
            let (steps, _) = frame_step(cfg, frame, prev, cur, initial_dt)
                .map_err(|e| format!("vfx_fluid_2d.{li} frame {frame}: {e}"))?;
            total_steps += steps;
            if total_steps > MAX_SHOT_WORK {
                return fail(&format!(
                    "vfx_fluid_2d.{li} frame {frame}: fluid shot exceeds {MAX_SHOT_WORK} total grid steps, including warm-up"
                ));
            }
            *total += steps;
        }
        prev = cur;
    }
    Ok((frames, totals))
}

#[derive(Clone, Copy)]
struct ActiveVent {
    ax: f64,
    az: f64,
    bx: f64,
    bz: f64,
    vx: f64,
    vz: f64,
    push: f64,
    push_steps: f64,
    radius: f64,
    dose: f64,
    ha: f64,
    hb: f64,
    along: f64,
}

impl ActiveVent {
    fn cache_bits(&self) -> [u64; 13] {
        [
            self.ax,
            self.az,
            self.bx,
            self.bz,
            self.vx,
            self.vz,
            self.push,
            self.push_steps,
            self.radius,
            self.dose,
            self.ha,
            self.hb,
            self.along,
        ]
        .map(f64::to_bits)
    }
}

fn push_weight(w: f64, steps: f64) -> f64 {
    // Compose fractional blends after radial falloff. Keep explicit overshoot as authored.
    if (steps - 1.).abs() < 1e-12 || !(0. < w && w < 1.) {
        w
    } else {
        -((-w).ln_1p() * steps).exp_m1()
    }
}

// Preserve the original edge fade at the 60 Hz reference step used by vents.
fn rim_retention(rim: f64, dt: f64) -> f64 {
    if dt > 0. {
        smoothstep(0., 0.03, rim).powf(60. * dt)
    } else {
        1.
    }
}

impl ActiveCollider {
    fn cache_bits(&self) -> [u64; 8] {
        [
            self.x,
            self.z,
            self.r,
            self.vx,
            self.vz,
            self.rest_push,
            self.travel[0],
            self.travel[1],
        ]
        .map(f64::to_bits)
    }

    // Only gas exclusion sweeps the path. Pressure and slip use the current pose.
    fn swept(&self, x: f64, z: f64) -> bool {
        let [dx, dz] = self.travel;
        let (mut u, mut v) = (x - self.x, z - self.z);
        let len2 = dx * dx + dz * dz;
        if len2 > 0. {
            let t = (-(u * dx + v * dz) / len2).clamp(0., 1.);
            u += t * dx;
            v += t * dz;
        }
        u * u + v * v < self.r * self.r
    }
}

#[derive(Clone, Copy)]
struct ActiveCollider {
    travel: [f64; 2],
    x: f64,
    z: f64,
    r: f64,
    vx: f64,
    vz: f64,
    rest_push: f64,
}

struct FluidGrid {
    vel_n: usize,
    gas_n: usize,
    size_m: f64,
    window: [f64; 2],
    was_window: [f64; 2],
    clock: f64,
    vel: Vec<[f64; 2]>,
    vel2: Vec<[f64; 2]>,
    vel_hat: Vec<[f64; 2]>,
    div: Vec<f64>,
    p: Vec<f64>,
    p2: Vec<f64>,
    gas: Vec<[f64; 2]>,
    gas2: Vec<[f64; 2]>,
    gas_hat: Vec<[f64; 2]>,
    solid: Vec<bool>,
    air4: Vec<[f32; 4]>,
    air4_tmp: Vec<[f32; 4]>,
    bands: Vec<[f32; 4]>,
    bands_tmp: Vec<[f32; 4]>,
}

mod compute;
mod projection;
include!("fluid2d/reach.rs");
include!("fluid2d/diffuse.rs");
include!("fluid2d/uplift.rs");
include!("fluid2d/bands.rs");

// The vertical basis is constant for a shot, even when a moving source stops.
pub(crate) fn volume_centres(cfg: &Fluid2dConfig) -> [f32; 4] {
    let ground = cfg.settle_y.max(0.) as f32;
    let mut top = LIFTED_Y[2].max(ground + 0.9);
    for vent in &cfg.vents {
        let h = vent.height.unwrap_or_else(|| {
            [vent.static_from, vent.static_to]
                .into_iter()
                .flatten()
                .map(|p| p.1 - cfg.floor_y)
                .fold(0., f64::max)
        });
        top = top.max(h as f32);
    }
    let scale = (top - ground) / (LIFTED_Y[2] - ground.min(0.45));
    let [a, b, _] = LIFTED_Y.map(|y| ground + (y - ground.min(0.45)) * scale);
    [ground, a, b, top]
}
#[cfg(test)]
include!("fluid2d/measurement.rs");

impl FluidGrid {
    fn new(vel_n: usize, gas_n: usize, size_m: f64, center: [f64; 2]) -> Self {
        let cell = size_m / vel_n as f64;
        let wx = ((center[0] - size_m * 0.5) / cell).floor() * cell;
        let wz = ((center[1] - size_m * 0.5) / cell).floor() * cell;
        let vn2 = vel_n * vel_n;
        let gn2 = gas_n * gas_n;
        Self {
            vel_n,
            gas_n,
            size_m,
            window: [wx, wz],
            was_window: [wx, wz],
            clock: 0.0,
            vel: vec![[0.0; 2]; vn2],
            vel2: vec![[0.0; 2]; vn2],
            vel_hat: vec![[0.0; 2]; vn2],
            div: vec![0.0; vn2],
            p: vec![0.0; vn2],
            p2: vec![[0.0; 2]; vn2].into_iter().map(|_| 0.0).collect(),
            gas: vec![[0.0; 2]; gn2],
            gas2: vec![[0.0; 2]; gn2],
            gas_hat: vec![[0.0; 2]; gn2],
            solid: Vec::new(),
            air4: Vec::new(),
            air4_tmp: Vec::new(),
            bands: Vec::new(),
            bands_tmp: Vec::new(),
        }
    }

    #[inline]
    fn world_of(&self, win: [f64; 2], u: f64, v: f64) -> (f64, f64) {
        (win[0] + u * self.size_m, win[1] + v * self.size_m)
    }

    #[inline]
    fn uv_of(&self, win: [f64; 2], wx: f64, wz: f64) -> (f64, f64) {
        ((wx - win[0]) / self.size_m, (wz - win[1]) / self.size_m)
    }

    #[inline]
    fn sample_bilinear_zero(buf: &[[f64; 2]], n: usize, u: f64, v: f64) -> [f64; 2] {
        if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) {
            return [0.0, 0.0];
        }
        let nf = n as f64;
        let tx = (u * nf - 0.5).clamp(0.0, nf - 1.0);
        let ty = (v * nf - 0.5).clamp(0.0, nf - 1.0);
        let x0 = tx.floor() as usize;
        let y0 = ty.floor() as usize;
        let x1 = (x0 + 1).min(n - 1);
        let y1 = (y0 + 1).min(n - 1);
        let fx = tx - x0 as f64;
        let fy = ty - y0 as f64;
        let c00 = buf[y0 * n + x0];
        let c10 = buf[y0 * n + x1];
        let c01 = buf[y1 * n + x0];
        let c11 = buf[y1 * n + x1];
        let r0 = c00[0] + (c10[0] - c00[0]) * fx;
        let r1 = c01[0] + (c11[0] - c01[0]) * fx;
        let g0 = c00[1] + (c10[1] - c00[1]) * fx;
        let g1 = c01[1] + (c11[1] - c01[1]) * fx;
        [r0 + (r1 - r0) * fy, g0 + (g1 - g0) * fy]
    }

    #[inline]
    fn texel_clamped(buf: &[[f64; 2]], n: usize, ix: isize, iy: isize) -> [f64; 2] {
        let cx = ix.clamp(0, n as isize - 1) as usize;
        let cy = iy.clamp(0, n as isize - 1) as usize;
        buf[cy * n + cx]
    }

    #[inline]
    fn collider_at(cols: &[ActiveCollider], wx: f64, wz: f64) -> Option<ActiveCollider> {
        for &c in cols {
            let dx = wx - c.x;
            let dz = wz - c.z;
            if dx * dx + dz * dz < c.r * c.r {
                return Some(c);
            }
        }
        None
    }

    fn gas_advect_vel(&self, cols: &[ActiveCollider], wx: f64, wz: f64) -> [f64; 2] {
        let (u, v) = self.uv_of(self.window, wx, wz);
        let mut out = Self::sample_bilinear_zero(&self.vel, self.vel_n, u, v);
        for &c in cols {
            let dx = wx - c.x;
            let dz = wz - c.z;
            let r = (dx * dx + dz * dz).sqrt();
            if r > 1e-4 && c.rest_push != 0.0 {
                let off = (r - c.r - 0.12) / 0.2;
                let mag = c.rest_push * (-off * off).exp();
                out[0] += (dx / r) * mag;
                out[1] += (dz / r) * mag;
            }
        }
        out
    }

    fn maccormack_advect_vel(&mut self, dt: f64) {
        let n = self.vel_n;
        // Pass 0: backward semi-Lagrangian -> vel_hat
        for y in 0..n {
            let v = (y as f64 + 0.5) / n as f64;
            for x in 0..n {
                let u = (x as f64 + 0.5) / n as f64;
                let (wx, wz) = self.world_of(self.window, u, v);
                let (bu, bv) = self.uv_of(self.was_window, wx, wz);
                let vel_here = Self::sample_bilinear_zero(&self.vel, n, bu, bv);
                let (pu, pv) = self.uv_of(
                    self.was_window,
                    wx - vel_here[0] * dt,
                    wz - vel_here[1] * dt,
                );
                self.vel_hat[y * n + x] = Self::sample_bilinear_zero(&self.vel, n, pu, pv);
            }
        }
        // Pass 1: forward correction with 4-texel min/max clamp -> vel2
        for y in 0..n {
            let v = (y as f64 + 0.5) / n as f64;
            for x in 0..n {
                let u = (x as f64 + 0.5) / n as f64;
                let (wx, wz) = self.world_of(self.window, u, v);
                let (bu, bv) = self.uv_of(self.was_window, wx, wz);
                let src_w = Self::sample_bilinear_zero(&self.vel, n, bu, bv);
                let hat = self.vel_hat[y * n + x];
                let (fu, fv) = self.uv_of(self.window, wx + src_w[0] * dt, wz + src_w[1] * dt);
                let there = Self::sample_bilinear_zero(&self.vel_hat, n, fu, fv);
                let raw = [
                    hat[0] + 0.5 * (src_w[0] - there[0]),
                    hat[1] + 0.5 * (src_w[1] - there[1]),
                ];
                let (su, sv) = self.uv_of(self.was_window, wx - src_w[0] * dt, wz - src_w[1] * dt);
                let fx = (su * n as f64 - 0.5).floor() as isize;
                let fy = (sv * n as f64 - 0.5).floor() as isize;
                let a = Self::texel_clamped(&self.vel, n, fx, fy);
                let b = Self::texel_clamped(&self.vel, n, fx + 1, fy);
                let c = Self::texel_clamped(&self.vel, n, fx, fy + 1);
                let d = Self::texel_clamped(&self.vel, n, fx + 1, fy + 1);
                let min0 = a[0].min(b[0]).min(c[0]).min(d[0]);
                let min1 = a[1].min(b[1]).min(c[1]).min(d[1]);
                let max0 = a[0].max(b[0]).max(c[0]).max(d[0]);
                let max1 = a[1].max(b[1]).max(c[1]).max(d[1]);
                let res = [raw[0].clamp(min0, max0), raw[1].clamp(min1, max1)];
                self.vel2[y * n + x] = if res[0].is_finite() && res[1].is_finite() {
                    res
                } else {
                    [0.0, 0.0]
                };
            }
        }
    }

    fn apply_forces_into_hat(
        &mut self,
        cfg: &Fluid2dConfig,
        dt: f64,
        vents: &[ActiveVent],
        cols: &[ActiveCollider],
        air: impl Fn(V) -> Option<V>,
    ) {
        let n = self.vel_n;
        let cell = self.size_m / n as f64;
        let inv2h = 1.0 / (2.0 * cell);
        // Compute curl into div temporarily
        for y in 0..n {
            for x in 0..n {
                let xm = x.saturating_sub(1);
                let xp = (x + 1).min(n - 1);
                let ym = y.saturating_sub(1);
                let yp = (y + 1).min(n - 1);
                let c = (self.vel2[y * n + xp][1]
                    - self.vel2[y * n + xm][1]
                    - self.vel2[yp * n + x][0]
                    + self.vel2[ym * n + x][0])
                    * inv2h;
                self.div[y * n + x] = c;
            }
        }
        let decay = (-cfg.damp * dt).exp();
        let air_y = cfg.floor_y + cfg.settle_y;
        for y in 0..n {
            let uv_y = (y as f64 + 0.5) / n as f64;
            for x in 0..n {
                let uv_x = (x as f64 + 0.5) / n as f64;
                let (wx, wz) = self.world_of(self.window, uv_x, uv_y);
                let idx = y * n + x;
                let mut vx = self.vel2[idx][0];
                let mut vz = self.vel2[idx][1];

                if cfg.vorticity != 0.0 {
                    let xm = x.saturating_sub(1);
                    let xp = (x + 1).min(n - 1);
                    let ym = y.saturating_sub(1);
                    let yp = (y + 1).min(n - 1);
                    let gx = self.div[y * n + xp].abs() - self.div[y * n + xm].abs();
                    let gy = self.div[yp * n + x].abs() - self.div[ym * n + x].abs();
                    let gl = (gx * gx + gy * gy).sqrt() + 1e-5;
                    let nx = gx / gl;
                    let ny = gy / gl;
                    let c = self.div[idx];
                    vx += cfg.vorticity * cell * ny * c * dt;
                    vz += cfg.vorticity * cell * (-nx) * c * dt;
                }
                if cfg.swirl != 0.0 {
                    let e1 = eddy2(wx * 2.2 + self.clock * 0.7, wz * 2.2 - self.clock * 0.5);
                    let e2 = eddy2(
                        wx * 5.1 - self.clock * 0.9 + 17.0,
                        wz * 5.1 - self.clock * 1.1 + 17.0,
                    );
                    vx += cfg.swirl * (e1[0] + 0.7 * e2[0]) * dt;
                    vz += cfg.swirl * (e1[1] + 0.7 * e2[1]) * dt;
                }
                vx *= decay;
                vz *= decay;
                // Apply drag relative to the local air, before vents, solids and projection.
                if let Some(u) = air(V(wx, air_y, wz)) {
                    vx += (1. - decay) * u.0;
                    vz += (1. - decay) * u.2;
                }

                // All vents act on the same incoming velocity and share the local gust.
                // Blend their weighted target once, retaining the product of (1 - w).
                let gust = if vents.is_empty() {
                    1.
                } else {
                    0.6 + 0.8 * noise2(wx * 8., wz * 8.)
                };
                let (mut weight, mut blend) = (0., 0.);
                let (mut dvx, mut dvz) = (0., 0.);
                let (mut extra_x, mut extra_z) = (0., 0.);
                for vent in vents {
                    let abx = vent.bx - vent.ax;
                    let abz = vent.bz - vent.az;
                    let ab2 = (abx * abx + abz * abz).max(1e-6);
                    let s = (((wx - vent.ax) * abx + (wz - vent.az) * abz) / ab2).clamp(0.0, 1.0);
                    let dx = wx - vent.ax - abx * s;
                    let dz = wz - vent.az - abz * s;
                    let r2 = (vent.radius * vent.radius).max(1e-6);
                    let w = vent.push * (-(dx * dx + dz * dz) / r2).exp();
                    let w = push_weight(w, vent.push_steps);
                    let dx = (vent.vx * gust - vx) * w;
                    let dz = (vent.vz * gust - vz) * w;
                    if (0.0..=1.0).contains(&w) {
                        dvx += dx;
                        dvz += dz;
                        weight += w;
                        blend += (1. - blend) * w;
                    } else {
                        // Explicit overshoot or reversal is an impulse, not a blend.
                        extra_x += dx;
                        extra_z += dz;
                    }
                }
                if weight > 0. {
                    vx += dvx * (blend / weight);
                    vz += dvz * (blend / weight);
                }
                vx += extra_x;
                vz += extra_z;

                let sp = (vx * vx + vz * vz).sqrt();
                if sp > cfg.max_speed && sp > 1e-6 {
                    let k = cfg.max_speed / sp;
                    vx *= k;
                    vz *= k;
                }

                if let Some(col) = Self::collider_at(cols, wx, wz) {
                    vx = col.vx;
                    vz = col.vz;
                }
                self.vel_hat[idx] = if vx.is_finite() && vz.is_finite() {
                    [vx, vz]
                } else {
                    [0.0, 0.0]
                };
            }
        }
    }

    fn project_hat_to_vel(&mut self, jacobi: usize, cols: &[ActiveCollider]) {
        let n = self.vel_n;
        let h = self.size_m / n as f64;
        let inv_h = h.recip();
        let mut inside_col = std::mem::take(&mut self.solid);
        inside_col.resize(n * n, false);
        if cols.is_empty() {
            inside_col.fill(false);
        } else {
            for y in 0..n {
                for x in 0..n {
                    let (wx, wz) = self.world_of(
                        self.window,
                        (x as f64 + 0.5) / n as f64,
                        (y as f64 + 0.5) / n as f64,
                    );
                    let idx = y * n + x;
                    let body = Self::collider_at(cols, wx, wz);
                    inside_col[idx] = body.is_some();
                    if let Some(c) = body {
                        self.vel_hat[idx] = [c.vx, c.vz];
                    }
                }
            }
        }

        // Positive faces belong to this cell. A face touching a solid moves
        // with it. Backward divergence times forward gradient gives exactly
        // the five-point Laplacian used below, including short wavelengths.
        for y in 0..n {
            for x in 0..n {
                let i = y * n + x;
                if inside_col[i] {
                    self.div[i] = 0.;
                    continue;
                }
                if x + 1 < n && inside_col[i + 1] {
                    self.vel_hat[i][0] = self.vel_hat[i + 1][0];
                }
                if y + 1 < n && inside_col[i + n] {
                    self.vel_hat[i][1] = self.vel_hat[i + n][1];
                }
                let [u, v] = self.vel_hat[i];
                let left = if x == 0 { u } else { self.vel_hat[i - 1][0] };
                let down = if y == 0 { v } else { self.vel_hat[i - n][1] };
                self.div[i] = (u - left + v - down) * inv_h;
            }
        }

        if !self.air4.is_empty() && jacobi > 0 {
            self.seed_pressure(&inside_col);
        }
        // Pass 4: Jacobi pressure solve (force even step count so result lands cleanly in self.p)
        let steps = jacobi + jacobi % 2;
        let h2 = h * h;
        for iter in 0..steps {
            let (src, dst) = if iter % 2 == 0 {
                (&self.p, &mut self.p2)
            } else {
                (&self.p2, &mut self.p)
            };
            for y in 0..n {
                for x in 0..n {
                    let idx = y * n + x;
                    let here = src[idx];
                    let sample_p = |nx: isize, ny: isize| -> f64 {
                        if nx < 0 || ny < 0 || nx >= n as isize || ny >= n as isize {
                            0.0
                        } else {
                            let ni = ny as usize * n + nx as usize;
                            if inside_col[ni] { here } else { src[ni] }
                        }
                    };
                    let pl = sample_p(x as isize - 1, y as isize);
                    let pr = sample_p(x as isize + 1, y as isize);
                    let pd = sample_p(x as isize, y as isize - 1);
                    let pu = sample_p(x as isize, y as isize + 1);
                    let val = (pl + pr + pd + pu - self.div[idx] * h2) * 0.25;
                    // One half-weight sweep annihilates the checkerboard mode
                    // (ordinary Jacobi would only flip its sign each pass).
                    let val = if iter == 0 { 0.5 * (here + val) } else { val };
                    dst[idx] = if val.is_finite() { val } else { 0.0 };
                }
            }
        }

        // Pass 5: solid faces have zero pressure gradient. Open faces use
        // zero exterior pressure, as in the fine and coarse pressure solves.
        for y in 0..n {
            for x in 0..n {
                let idx = y * n + x;
                if inside_col[idx] {
                    self.vel[idx] = self.vel_hat[idx];
                    continue;
                }
                let here = self.p[idx];
                let pressure = |i: usize| if inside_col[i] { here } else { self.p[i] };
                let pr = if x + 1 < n { pressure(idx + 1) } else { 0. };
                let pu = if y + 1 < n { pressure(idx + n) } else { 0. };
                let vx = self.vel_hat[idx][0] - (pr - here) * inv_h;
                let vz = self.vel_hat[idx][1] - (pu - here) * inv_h;
                self.vel[idx] = if vx.is_finite() && vz.is_finite() {
                    [vx, vz]
                } else {
                    [0.0, 0.0]
                };
            }
        }
        self.solid = inside_col;
    }

    fn maccormack_advect_and_inject_gas(
        &mut self,
        cfg: &Fluid2dConfig,
        dt: f64,
        vents: &[ActiveVent],
        cols: &[ActiveCollider],
    ) {
        let n = self.gas_n;
        // Pass 0: backward advection -> gas_hat
        for y in 0..n {
            let v = (y as f64 + 0.5) / n as f64;
            for x in 0..n {
                let u = (x as f64 + 0.5) / n as f64;
                let (wx, wz) = self.world_of(self.window, u, v);
                let vel = self.gas_advect_vel(cols, wx, wz);
                let (bu, bv) = self.uv_of(self.was_window, wx - vel[0] * dt, wz - vel[1] * dt);
                // Save the exact transport velocity for the corrector.
                self.gas2[y * n + x] = vel;
                self.gas_hat[y * n + x] = Self::sample_bilinear_zero(&self.gas, n, bu, bv);
            }
        }
        // Pass 1: forward correction + clamping -> gas2
        for y in 0..n {
            let v = (y as f64 + 0.5) / n as f64;
            for x in 0..n {
                let u = (x as f64 + 0.5) / n as f64;
                let (wx, wz) = self.world_of(self.window, u, v);
                let i = y * n + x;
                let vel = self.gas2[i];
                let hat = self.gas_hat[i];
                let src_w = if cfg.volumetric && self.was_window == self.window {
                    self.gas[i]
                } else {
                    let (su, sv) = self.uv_of(self.was_window, wx, wz);
                    Self::sample_bilinear_zero(&self.gas, n, su, sv)
                };
                // In an empty stencil the non-negative corrector clamps to zero.
                if cfg.volumetric && src_w == [0.; 2] && hat == [0.; 2] {
                    let (bu, bv) = self.uv_of(self.was_window, wx - vel[0] * dt, wz - vel[1] * dt);
                    if (0.0..=1.0).contains(&bu) && (0.0..=1.0).contains(&bv) {
                        self.gas2[i] = [0.; 2];
                        continue;
                    }
                }
                let (fu, fv) = self.uv_of(self.window, wx + vel[0] * dt, wz + vel[1] * dt);
                let there = Self::sample_bilinear_zero(&self.gas_hat, n, fu, fv);
                let raw = [
                    hat[0] + 0.5 * (src_w[0] - there[0]),
                    hat[1] + 0.5 * (src_w[1] - there[1]),
                ];
                let (bu, bv) = self.uv_of(self.was_window, wx - vel[0] * dt, wz - vel[1] * dt);
                let fx = (bu * n as f64 - 0.5).floor() as isize;
                let fy = (bv * n as f64 - 0.5).floor() as isize;
                let a = Self::texel_clamped(&self.gas, n, fx, fy);
                let b = Self::texel_clamped(&self.gas, n, fx + 1, fy);
                let c = Self::texel_clamped(&self.gas, n, fx, fy + 1);
                let d = Self::texel_clamped(&self.gas, n, fx + 1, fy + 1);
                let min0 = a[0].min(b[0]).min(c[0]).min(d[0]);
                let min1 = a[1].min(b[1]).min(c[1]).min(d[1]);
                let max0 = a[0].max(b[0]).max(c[0]).max(d[0]);
                let max1 = a[1].max(b[1]).max(c[1]).max(d[1]);
                self.gas2[y * n + x] = [
                    raw[0].clamp(min0, max0).max(0.0),
                    raw[1].clamp(min1, max1).max(0.0),
                ];
            }
        }
        // Pass 6: Inject fibrous ink along vents, thin, erode, clear collider, sink height -> gas
        let thin_k = (-cfg.thin * dt).exp();
        let sink_k = 1.0 - (-cfg.sink_rate * dt).exp();
        for y in 0..n {
            let uv_y = (y as f64 + 0.5) / n as f64;
            for x in 0..n {
                let uv_x = (x as f64 + 0.5) / n as f64;
                let (wx, wz) = self.world_of(self.window, uv_x, uv_y);
                let idx = y * n + x;
                let mut gr = self.gas2[idx][0];
                let mut gg = self.gas2[idx][1];
                for vent in vents {
                    if vent.dose <= 0.0 {
                        continue;
                    }
                    let abx = vent.bx - vent.ax;
                    let abz = vent.bz - vent.az;
                    let ab2 = abx * abx + abz * abz;
                    let s = if ab2 > 1e-6 {
                        (((wx - vent.ax) * abx + (wz - vent.az) * abz) / ab2).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let fx = wx - vent.ax - abx * s;
                    let fz = wz - vent.az - abz * s;
                    let r2 = (vent.radius * vent.radius).max(1e-6);
                    let body = 1.0 - (fx * fx + fz * fz) / r2;
                    if body <= 0.0 {
                        continue;
                    }
                    // A point needs a radial mask. Vertical strokes also project to
                    // one cell in XZ, but retain their height profile and fibre mask.
                    let mask = if ab2 + (vent.hb - vent.ha).powi(2) <= 1e-6 {
                        1.
                    } else {
                        let len = ab2.sqrt();
                        let across = (abx * fz - abz * fx) / len.max(1e-4);
                        let on = vent.along + s * len;
                        let fibre = 0.6 * noise2(across * cfg.fibre_freq[0], on * 1.5)
                            + 0.4 * noise2(across * cfg.fibre_freq[1] + 7.0, on * 4.3 + 3.0);
                        smoothstep(0.42, 0.60, fibre)
                    };
                    let add = (1.0 - gr).max(0.0) * vent.dose * (body * 1.6).clamp(0.0, 1.0) * mask;
                    let vh = vent.ha + (vent.hb - vent.ha) * s;
                    gr += add;
                    gg += add * vh;
                }
                if gr <= 0.0 {
                    self.gas[idx] = [0.; 2];
                    continue;
                }
                let high = if gr > 1e-4 { gg / gr } else { cfg.settle_y };
                let erode_term = if cfg.erode > 0.0 {
                    cfg.erode
                        * (0.2
                            + 1.6
                                * noise2(
                                    wx * cfg.fray + self.clock * 0.6,
                                    wz * cfg.fray + self.clock * 0.6,
                                ))
                        * dt
                } else {
                    0.0
                };
                let mut left = (gr * thin_k - erode_term).max(0.0);
                if cols.iter().any(|c| c.swept(wx, wz)) {
                    left = 0.0;
                }
                let rim = uv_x.min(1.0 - uv_x).min(uv_y).min(1.0 - uv_y);
                if rim < 0.03 {
                    left *= rim_retention(rim, dt);
                }
                let nh = (high + (cfg.settle_y - high) * sink_k).clamp(0.0, cfg.size_m);
                self.gas[idx] = if left.is_finite() && nh.is_finite() {
                    [left, left * nh]
                } else {
                    [0.0, 0.0]
                };
            }
        }
    }

    fn step(
        &mut self,
        cfg: &Fluid2dConfig,
        dt: f64,
        center: [f64; 2],
        vents: &[ActiveVent],
        cols: &[ActiveCollider],
        air: impl Fn(V) -> Option<V>,
    ) {
        let cell = self.size_m / self.vel_n as f64;
        self.was_window = self.window;
        self.window = [
            ((center[0] - self.size_m * 0.5) / cell).floor() * cell,
            ((center[1] - self.size_m * 0.5) / cell).floor() * cell,
        ];
        self.clock += dt;
        self.maccormack_advect_vel(dt);
        self.apply_forces_into_hat(cfg, dt, vents, cols, air);
        if cfg.volumetric {
            self.air4.resize(self.vel.len(), [0.; 4]);
            self.air4_tmp.resize(self.vel.len(), [0.; 4]);
            self.bands.resize(self.gas.len(), [0.; 4]);
            self.bands_tmp.resize(self.gas.len(), [0.; 4]);
            self.entrain(dt, cols, cfg);
        }
        self.project_hat_to_vel(cfg.jacobi, cols);
        self.maccormack_advect_and_inject_gas(cfg, dt, vents, cols);
        if cfg.volumetric {
            self.advance_air(dt, cfg);
            self.diffuse_gas(dt, cols);
            self.advance_bands(dt, cfg);
        }
    }

    fn snapshot(&self, floor_y: f64) -> Option<FluidFrameSnapshot> {
        let mut max_r = 0.0f64;
        for &[r, _] in &self.gas {
            if r > max_r {
                max_r = r;
            }
        }
        if max_r < 1e-4 {
            return None;
        }
        Some(FluidFrameSnapshot {
            window_xz: [self.window[0] as f32, self.window[1] as f32],
            size_m: self.size_m as f32,
            floor_y: floor_y as f32,
            gas_n: self.gas_n,
            row_spans: Vec::new(),
            bands: (!self.bands.is_empty()).then(|| Arc::new(self.bands.clone())),
            gas: self
                .gas
                .iter()
                .map(|&[r, g]| [r as f32, g as f32])
                .collect(),
        })
    }
}

pub fn build_sheet_mesh(
    snap: &FluidFrameSnapshot,
    rows: usize,
    settle_y: f32,
) -> (Vec<[f32; 5]>, Vec<u32>) {
    let n = snap.gas_n;
    let r = rows;
    let mut verts = Vec::with_capacity((r + 1) * (r + 1));
    let sample_lin = |u: f64, v: f64| -> [f64; 2] {
        let nf = n as f64;
        let tx = (u.clamp(0.0, 1.0) * nf - 0.5).clamp(0.0, nf - 1.0);
        let ty = (v.clamp(0.0, 1.0) * nf - 0.5).clamp(0.0, nf - 1.0);
        let x0 = tx.floor() as usize;
        let y0 = ty.floor() as usize;
        let x1 = (x0 + 1).min(n - 1);
        let y1 = (y0 + 1).min(n - 1);
        let fx = tx - x0 as f64;
        let fy = ty - y0 as f64;
        let c00 = snap.gas[y0 * n + x0];
        let c10 = snap.gas[y0 * n + x1];
        let c01 = snap.gas[y1 * n + x0];
        let c11 = snap.gas[y1 * n + x1];
        let r0 = f64::from(c00[0]) + (f64::from(c10[0]) - f64::from(c00[0])) * fx;
        let r1 = f64::from(c01[0]) + (f64::from(c11[0]) - f64::from(c01[0])) * fx;
        let g0 = f64::from(c00[1]) + (f64::from(c10[1]) - f64::from(c00[1])) * fx;
        let g1 = f64::from(c01[1]) + (f64::from(c11[1]) - f64::from(c01[1])) * fx;
        [r0 + (r1 - r0) * fy, g0 + (g1 - g0) * fy]
    };
    for y in 0..=r {
        let v = y as f64 / r as f64;
        for x in 0..=r {
            let u = x as f64 / r as f64;
            let mut sum_r = 0.0;
            let mut sum_g = 0.0;
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let s = sample_lin(u + dx as f64 * 0.008, v + dy as f64 * 0.008);
                    sum_r += s[0];
                    sum_g += s[1];
                }
            }
            let h = if sum_r > 0.01 {
                (sum_g / sum_r) as f32
            } else {
                settle_y
            };
            let wx = snap.window_xz[0] + (u as f32) * snap.size_m;
            let wz = snap.window_xz[1] + (v as f32) * snap.size_m;
            verts.push([wx, snap.floor_y + h, wz, u as f32, v as f32]);
        }
    }
    let mut indices = Vec::with_capacity(r * r * 6);
    for y in 0..r {
        for x in 0..r {
            let at = (y * (r + 1) + x) as u32;
            let stride = (r + 1) as u32;
            indices.extend_from_slice(&[
                at,
                at + stride,
                at + 1,
                at + 1,
                at + stride,
                at + stride + 1,
            ]);
        }
    }
    (verts, indices)
}

#[inline]
pub fn sample_gas_bilinear(gas: &[[f32; 2]], n: usize, uv: [f64; 2]) -> [f64; 2] {
    if gas.is_empty() || n == 0 {
        return [0.0, 0.0];
    }
    let nf = n as f64;
    let tx = (uv[0].clamp(0.0, 1.0) * nf - 0.5).clamp(0.0, nf - 1.0);
    let ty = (uv[1].clamp(0.0, 1.0) * nf - 0.5).clamp(0.0, nf - 1.0);
    let x0 = tx.floor() as usize;
    let y0 = ty.floor() as usize;
    let x1 = (x0 + 1).min(n - 1);
    let y1 = (y0 + 1).min(n - 1);
    let fx = tx - x0 as f64;
    let fy = ty - y0 as f64;
    let c00 = gas[y0 * n + x0];
    let c10 = gas[y0 * n + x1];
    let c01 = gas[y1 * n + x0];
    let c11 = gas[y1 * n + x1];
    let r0 = f64::from(c00[0]) + (f64::from(c10[0]) - f64::from(c00[0])) * fx;
    let r1 = f64::from(c01[0]) + (f64::from(c11[0]) - f64::from(c01[0])) * fx;
    let g0 = f64::from(c00[1]) + (f64::from(c10[1]) - f64::from(c00[1])) * fx;
    let g1 = f64::from(c01[1]) + (f64::from(c11[1]) - f64::from(c01[1])) * fx;
    [r0 + (r1 - r0) * fy, g0 + (g1 - g0) * fy]
}

#[inline]
pub fn eval_wash_alpha(
    gas_r: f64,
    [wx, wz]: [f64; 2],
    wash_steps: [f64; 3],
    opacity: f64,
    standing_clear: [f64; 2],
    scene_world_y: Option<f64>,
    floor_y: f64,
) -> f64 {
    let g = gas_r * (0.8 + 0.4 * noise2(wx * 24.0, wz * 24.0));
    let mut a = (smoothstep(0.03, 0.30, g) * wash_steps[0]
        + smoothstep(0.22, 0.38, g) * wash_steps[1]
        + smoothstep(0.46, 0.60, g) * wash_steps[2])
        * opacity;
    if let Some(sy) = scene_world_y {
        a *= 1.0 - smoothstep(standing_clear[0], standing_clear[1], sy - floor_y);
    }
    a.clamp(0.0, 1.0)
}

impl FluidSystem {
    pub fn empty() -> Self {
        Self {
            layers: Vec::new(),
            sim_s: 0.0,
            sim_frames: 0,
            sim_steps: Vec::new(),
        }
    }

    /// Measured cost of the simulated layers (None without layers); `frames` counts the stepped
    /// frames, warm-up before the first rendered frame included.
    pub(crate) fn cost(&self) -> Option<J> {
        let configs: Vec<&Fluid2dConfig> = self.layers.iter().map(|l| &l.config).collect();
        self::cost(
            &configs,
            Some(self.sim_frames),
            &self.sim_steps,
            Some(self.sim_s),
        )
    }

    pub fn parse(
        j: &J,
        resolve: &impl Fn(usize, Option<&str>) -> R<Option<usize>>,
    ) -> R<Vec<Fluid2dConfig>> {
        let items = j["vfx_fluid_2d"].list()?;
        if items.is_empty() {
            return Ok(Vec::new());
        }
        let default_floor_y = j["floor_y"].opt_f(0.0)?;
        let mut out = Vec::with_capacity(items.len());
        for (li, layer) in items.iter().enumerate() {
            let mut cfg = Fluid2dConfig {
                floor_y: layer["floor_y"].opt_f(default_floor_y)?,
                ..Fluid2dConfig::default()
            };
            cfg.vel_n = layer["vel_n"].opt_u(64)?;
            cfg.gas_n = layer["gas_n"].opt_u(128)?;
            cfg.jacobi = layer["jacobi"].opt_u(12)?;
            cfg.size_m = layer["size_m"].opt_f(8.0)?;
            cfg.rows = layer["rows"].opt_u(32)?;
            cfg.substeps = layer["substeps"].opt_u(2)?;
            if layer["max_frame_dt"] != J::Null {
                let cap = layer["max_frame_dt"].f()?;
                if !cap.is_finite() || cap <= 0.0 {
                    return fail(&format!(
                        "vfx_fluid_2d.{li}.max_frame_dt must be finite and positive"
                    ));
                }
                cfg.max_frame_dt = Some(cap);
            }
            if layer["fibre_freq"] != J::Null {
                cfg.fibre_freq = layer["fibre_freq"].numbers::<2>()?;
            }
            if layer["center"] != J::Null {
                cfg.center = layer["center"].numbers::<2>()?;
            }
            if layer["follow_actor"] != J::Null {
                let actor = layer["follow_actor"].u()?;
                resolve(actor, None).map_err(|e| format!("vfx_fluid_2d.{li}.follow_actor: {e}"))?;
                cfg.follow_actor = Some(actor);
            }
            cfg.vorticity = layer["vorticity"].opt_f(4.0)?;
            cfg.swirl = layer["swirl"].opt_f(5.0)?;
            cfg.damp = layer["damp"].opt_f(2.2)?;
            cfg.max_speed = layer["max_speed"].opt_f(6.0)?;
            cfg.thin = layer["thin"].opt_f(2.0)?;
            cfg.erode = layer["erode"].opt_f(0.36)?;
            cfg.fray = layer["fray"].opt_f(11.0)?;
            cfg.settle_y = layer["settle_y"].opt_f(0.35)?;
            cfg.sink_rate = layer["sink_rate"].opt_f(1.6)?;
            cfg.opacity = layer["opacity"].opt_f(1.0)?;
            if layer["color"] != J::Null {
                cfg.color = layer["color"].numbers::<3>()?;
            }
            if layer["wash_steps"] != J::Null {
                cfg.wash_steps = layer["wash_steps"].numbers::<3>()?;
            }
            // Leave ink and authored brush styles on the original solver.
            // Explicit selection also allows dark smoke and pale ink.
            cfg.volumetric = if layer["volumetric"] == J::Null {
                layer["wash_steps"] == J::Null
                    && layer["fibre_freq"] == J::Null
                    && cfg.color.iter().all(|&c| c >= 0.1)
            } else {
                layer["volumetric"]
                    .flag()
                    .map_err(|e| format!("vfx_fluid_2d.{li}.volumetric: {e}"))?
            };
            if layer["standing_clear"] != J::Null {
                cfg.standing_clear = layer["standing_clear"].numbers::<2>()?;
                if cfg.standing_clear[1] <= cfg.standing_clear[0] {
                    return fail("vfx_fluid_2d standing_clear[1] must exceed [0]");
                }
            }
            if layer["color"]
                .numbers::<3>()
                .is_ok_and(|c| c.iter().any(|&v| v < 0.0))
                || !(0.0..=1.0).contains(&cfg.opacity)
            {
                return fail("invalid vfx_fluid_2d color or opacity");
            }
            for (vi, vent) in layer["vents"].list()?.iter().enumerate() {
                let has_static = vent["from"] != J::Null || vent["to"] != J::Null;
                let has_attach = vent["attach"] != J::Null;
                if has_static && has_attach {
                    return fail("fluid vent cannot specify both static from/to and attach");
                }
                if !has_static && !has_attach {
                    return fail("fluid vent requires static from/to or attach");
                }
                let (
                    static_from,
                    static_to,
                    attach_actor,
                    attach_bone,
                    attach_offset,
                    attach_space,
                ) = if has_static {
                    if vent["from"] == J::Null || vent["to"] == J::Null {
                        return fail("static fluid vent requires both from and to");
                    }
                    (
                        Some(V::from(vent["from"].numbers::<3>()?)),
                        Some(V::from(vent["to"].numbers::<3>()?)),
                        None,
                        None,
                        V::default(),
                        crate::bind::Space::Bone,
                    )
                } else {
                    let at = &vent["attach"];
                    let actor = at["actor"].opt_u(0)?;
                    let bone = resolve(actor, at["bone"].s().ok())?;
                    let offset = if at["offset"] != J::Null {
                        V::from(at["offset"].numbers::<3>()?)
                    } else {
                        V::default()
                    };
                    let space =
                        crate::vfx::attach_space(at, &format!("vfx_fluid_2d[{li}].vents[{vi}]"))?;
                    (None, None, Some(actor), bone, offset, space)
                };
                let t0 = vent["t0"].opt_f(0.0)?;
                let t1 = vent["t1"].opt_f(t0 + 0.15)?;
                let vel = if vent["vel"] != J::Null {
                    Some(vent["vel"].numbers::<2>()?)
                } else {
                    None
                };
                let dose = vent["dose"].opt_f(0.85)?;
                let radius = vent["radius"].opt_f(0.28)?;
                let push = vent["push"].opt_f(0.85)?;
                let height = if vent["height"] != J::Null {
                    Some(vent["height"].f()?)
                } else {
                    None
                };
                cfg.vents.push(FluidVentSpec {
                    static_from,
                    static_to,
                    attach_actor,
                    attach_bone,
                    attach_offset,
                    attach_space,
                    t0,
                    t1,
                    vel,
                    dose,
                    radius,
                    push,
                    height,
                    max_axis_speed: vent["max_axis_speed"].opt_f(6.0)?,
                });
            }
            if layer["colliders"] == J::Null {
                if let Some(aid) = cfg.follow_actor {
                    cfg.colliders.push(FluidColliderSpec {
                        actor: aid,
                        bone: resolve(aid, Some("hips")).ok().flatten(),
                        radius: 0.36,
                        rest_push: 0.8,
                        max_speed: 4.0,
                    });
                    cfg.auto_collider = true;
                }
            } else {
                for (ci, col) in layer["colliders"].list()?.iter().enumerate() {
                    let actor = col["actor"].opt_u(0)?;
                    let bone = resolve(actor, col["bone"].s().ok())
                        .map_err(|e| format!("vfx_fluid_2d.{li}.colliders.{ci}: {e}"))?;
                    cfg.colliders.push(FluidColliderSpec {
                        actor,
                        bone,
                        radius: col["radius"].opt_f(0.36)?,
                        rest_push: col["rest_push"].opt_f(0.8)?,
                        max_speed: col["max_speed"].opt_f(4.0)?,
                    });
                }
            }
            out.push(cfg);
        }
        Ok(out)
    }

    /// Steps every layer from frame 0 to `end` on the actor clock and keeps the snapshots of
    /// `start..=end`, so a shot starting after frame 0 sees the fluid a render from 0 shows there.
    /// Frame 0 takes one step of 1/max(fps, 30) s. Later frames integrate actor-clock time
    /// with enough steps for the elapsed time unless an explicit frame cap was requested.
    #[allow(clippy::too_many_arguments)]
    pub fn simulate(
        configs: Vec<Fluid2dConfig>,
        start: usize,
        end: usize,
        fps: f64,
        clock: &Clock,
        budget: &mut usize,
        sample_world: impl Fn(usize, Option<usize>, V, f64) -> V,
        air: Option<&dyn Fn(f64, V) -> Option<V>>,
    ) -> R<Self> {
        Self::simulate_with_limit(
            configs,
            start,
            end,
            fps,
            clock,
            budget,
            sample_world,
            air,
            crate::system::cache_budget().shared,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn simulate_with_limit(
        configs: Vec<Fluid2dConfig>,
        start: usize,
        end: usize,
        fps: f64,
        clock: &Clock,
        budget: &mut usize,
        sample_world: impl Fn(usize, Option<usize>, V, f64) -> V,
        air: Option<&dyn Fn(f64, V) -> Option<V>>,
        limit: usize,
    ) -> R<Self> {
        let started = std::time::Instant::now();
        let mut layers = Vec::with_capacity(configs.len());
        let (sim_frames, sim_steps) = time_work(&configs, end, fps, clock)?;
        static CACHE: crate::bake_cache::BakeCache<Arc<FluidKey>, FluidBake> =
            crate::bake_cache::BakeCache::new();
        let initial_dt = 1. / fps.max(30.);
        let mb = |b: usize| b as f64 / (1u64 << 20) as f64;
        for (li, mut cfg) in configs.into_iter().enumerate() {
            if cfg.jacobi % 2 == 1 {
                // the pressure ping-pong ends in `p` only after an even number of iterations
                crate::system::adjusted(
                    &format!("vfx_fluid_2d.{li}.jacobi"),
                    num(cfg.jacobi),
                    num(cfg.jacobi + 1),
                    "rounded_to_even",
                );
            }
            for (vi, v) in cfg.vents.iter_mut().enumerate() {
                if v.radius < MIN_VENT_RADIUS {
                    crate::system::adjusted(
                        &format!("vfx_fluid_2d.{li}.vents.{vi}.radius"),
                        J::Num(v.radius),
                        J::Num(MIN_VENT_RADIUS),
                        "below_minimum",
                    );
                    v.radius = MIN_VENT_RADIUS;
                }
                if v.t1 < v.t0 {
                    crate::system::adjusted(
                        &format!("vfx_fluid_2d.{li}.vents.{vi}.t1"),
                        J::Num(v.t1),
                        J::Num(v.t0),
                        "before_t0",
                    );
                    v.t1 = v.t0;
                }
            }
            for (ci, c) in cfg.colliders.iter_mut().enumerate() {
                if c.radius < MIN_COLLIDER_RADIUS {
                    crate::system::adjusted(
                        &format!("vfx_fluid_2d.{li}.colliders.{ci}.radius"),
                        J::Num(c.radius),
                        J::Num(MIN_COLLIDER_RADIUS),
                        "below_minimum",
                    );
                    c.radius = MIN_COLLIDER_RADIUS;
                }
            }
            if cfg.auto_collider {
                let c = cfg.colliders[0];
                crate::system::adjusted(
                    &format!("vfx_fluid_2d.{li}.colliders"),
                    J::Null,
                    arr([obj([
                        ("actor", num(c.actor)),
                        // null: the actor has no hips bone and the collider follows its root
                        ("bone", c.bone.map_or(J::Null, |_| st("hips"))),
                        ("radius", J::Num(c.radius)),
                        ("rest_push", J::Num(c.rest_push)),
                        ("max_speed", J::Num(c.max_speed)),
                    ])]),
                    "follow_actor_collider",
                );
            }
            let vel_cells = cfg.vel_n.saturating_mul(cfg.vel_n);
            let gas_cells = cfg.gas_n.saturating_mul(cfg.gas_n);
            // Each optional field has a live and a scratch buffer. Checkpoints
            // retain just the live buffers, and rendered snapshots stay compact.
            let height_bytes = if cfg.volumetric {
                vel_cells
                    .saturating_add(gas_cells)
                    .saturating_mul(size_of::<[f32; 4]>())
            } else {
                0
            };
            let work_bytes = vel_cells
                .saturating_mul(6)
                .saturating_add(gas_cells.saturating_mul(3))
                .saturating_mul(16)
                .saturating_add(height_bytes.saturating_mul(2))
                .saturating_add(vel_cells);
            // the sheet mesh is rebuilt every rendered frame, not held: checked on its own and only
            // past the old bound rows 128, so every grid the baseline accepted still runs
            let sheet_bytes = (cfg.rows.saturating_add(1))
                .saturating_pow(2)
                .saturating_mul(20)
                .saturating_add(cfg.rows.saturating_pow(2).saturating_mul(24));
            if work_bytes > *budget || (cfg.rows > 128 && sheet_bytes > *budget) {
                return fail(&format!(
                    "vfx_fluid_2d.{li}: vel_n {} and gas_n {} need {:.1} MB, rows {} {:.1} MB; {:.1} MB of the working memory estimate is left (--mem-mb)",
                    cfg.vel_n,
                    cfg.gas_n,
                    mb(work_bytes),
                    cfg.rows,
                    mb(sheet_bytes),
                    mb(*budget)
                ));
            }
            *budget -= work_bytes;
            let mut init_center = cfg.center;
            if let Some(aid) = cfg.follow_actor {
                let p = sample_world(aid, None, V::default(), clock.at(0.0));
                init_center = [p.0, p.2];
            }
            // Bound the resolved input history before allocating. Very long or
            // highly subdivided shots retain the original streaming path.
            let step_bytes = size_of::<GridStep>()
                + cfg.vents.len() * size_of::<ActiveVent>()
                + cfg.colliders.len() * size_of::<ActiveCollider>();
            let input_bytes = sim_steps[li]
                .saturating_mul(step_bytes)
                .saturating_add((end + 1) * size_of::<Vec<GridStep>>());
            // The external air field is absent from FluidKey. Stream only layers that sample it.
            let air = air.filter(|_| cfg.damp > 0.);
            let mut key = (air.is_none() && input_bytes <= limit.min(*budget))
                .then(|| FluidKey::new(&cfg, start, end, init_center));
            let new_grid = || FluidGrid::new(cfg.vel_n, cfg.gas_n, cfg.size_m, init_center);
            let mut streaming = key.is_none().then(new_grid);
            let mut remaining = *budget;
            let mut frames = Vec::new();
            let record = |frames: &mut Vec<_>,
                          remaining: &mut usize,
                          f: usize,
                          snap: Option<FluidFrameSnapshot>|
             -> R<()> {
                if let Some(ref s) = snap {
                    let bytes = s.buffer_bytes();
                    let Some(left) = remaining.checked_sub(bytes) else {
                        return fail(&format!(
                            "vfx_fluid_2d.{li}: snapshot of frame {f} needs {:.1} MB; {:.1} MB of the working memory estimate is left (--mem-mb)",
                            mb(bytes),
                            mb(*remaining)
                        ));
                    };
                    *remaining = left;
                }
                frames.push(snap);
                Ok(())
            };
            let mut prev_t = clock.at(0.0);
            let mut alongs = vec![0.0f64; cfg.vents.len()];
            let mut prev_cols: Vec<Option<V>> = vec![None; cfg.colliders.len()];
            let mut prev_attach: Vec<Option<V>> = vec![None; cfg.vents.len()];
            let mut capped_frames = 0;
            let mut elapsed_capped_s = 0.0;
            let mut integrated_capped_s = 0.0;

            for f in 0..=end {
                crate::tick()?;
                let cur_t = clock.at(f as f64 / fps);
                let raw_dt = (cur_t - prev_t).max(0.0);
                let (sub, frame_dt) = frame_step(&cfg, f, prev_t, cur_t, initial_dt)?;

                if f > 0 && cfg.max_frame_dt.is_some() && frame_dt < raw_dt {
                    capped_frames += 1;
                    elapsed_capped_s += raw_dt;
                    integrated_capped_s += frame_dt;
                }
                if let Some(key) = &mut key {
                    key.frames.push(Vec::with_capacity(sub));
                }
                let mut last = prev_t;
                for s_idx in 0..sub {
                    let st = if s_idx + 1 == sub {
                        cur_t
                    } else {
                        prev_t + raw_dt * (s_idx as f64 + 1.0) / sub as f64
                    };
                    // max_frame_dt caps grid integration, not the actor's position or velocity.
                    let step_dt = frame_dt / sub as f64;
                    let elapsed = st - last;
                    let center = if let Some(aid) = cfg.follow_actor {
                        let p = sample_world(aid, None, V::default(), st);
                        [p.0, p.2]
                    } else {
                        cfg.center
                    };

                    let mut active_cols = Vec::with_capacity(cfg.colliders.len());
                    for (ci, col) in cfg.colliders.iter().enumerate() {
                        let pos = sample_world(col.actor, col.bone, V::default(), st);
                        let (mut vx, mut vz) = if let Some(prev) = prev_cols[ci]
                            && elapsed > 1e-6
                        {
                            ((pos.0 - prev.0) / elapsed, (pos.2 - prev.2) / elapsed)
                        } else {
                            (0.0, 0.0)
                        };
                        let sp = (vx * vx + vz * vz).sqrt();
                        if sp > col.max_speed && sp > 1e-6 {
                            vx *= col.max_speed / sp;
                            vz *= col.max_speed / sp;
                        }
                        let prev = prev_cols[ci].replace(pos).unwrap_or(pos);
                        active_cols.push(ActiveCollider {
                            travel: [pos.0 - prev.0, pos.2 - prev.2],
                            x: pos.0,
                            z: pos.2,
                            r: col.radius,
                            vx,
                            vz,
                            rest_push: col.rest_push,
                        });
                    }

                    let mut active_vents =
                        Vec::with_capacity(if key.is_some() { cfg.vents.len() } else { 0 });
                    for (vi, vent) in cfg.vents.iter().enumerate() {
                        let share = vent.fraction(last, st, initial_dt);
                        let (push, push_steps) = vent.velocity_push(share);
                        if let Some(actor) = vent.attach_actor {
                            let cur_p = crate::vfx::attach_point(
                                &sample_world,
                                actor,
                                vent.attach_bone,
                                vent.attach_offset,
                                vent.attach_space,
                                st,
                            );
                            let prev_p = prev_attach[vi].replace(cur_p).unwrap_or(cur_p);
                            if share == 0. {
                                continue;
                            }
                            let (vx, vz) = if let Some(v) = vent.vel {
                                (v[0], v[1])
                            } else if elapsed > 1e-6 {
                                (
                                    ((cur_p.0 - prev_p.0) / elapsed)
                                        .clamp(-vent.max_axis_speed, vent.max_axis_speed),
                                    ((cur_p.2 - prev_p.2) / elapsed)
                                        .clamp(-vent.max_axis_speed, vent.max_axis_speed),
                                )
                            } else {
                                (0.0, 0.0)
                            };
                            let (prev_p, cur_p) = if elapsed > 0. {
                                let position = |time: f64| {
                                    prev_p.lerp(cur_p, ((time - last) / elapsed).clamp(0., 1.))
                                };
                                (position(vent.t0), position(vent.t1))
                            } else {
                                (prev_p, cur_p)
                            };
                            let ha = vent.height.unwrap_or((prev_p.1 - cfg.floor_y).max(0.05));
                            let hb = vent.height.unwrap_or((cur_p.1 - cfg.floor_y).max(0.05));
                            let seg_len = ((cur_p.0 - prev_p.0).powi(2)
                                + (cur_p.2 - prev_p.2).powi(2))
                            .sqrt();
                            active_vents.push(ActiveVent {
                                ax: prev_p.0,
                                az: prev_p.2,
                                bx: cur_p.0,
                                bz: cur_p.2,
                                vx,
                                vz,
                                push,
                                push_steps,
                                radius: vent.radius,
                                dose: vent.dose * share,
                                ha,
                                hb,
                                along: alongs[vi],
                            });
                            alongs[vi] += seg_len;
                        } else if let (Some(fa), Some(fb)) = (vent.static_from, vent.static_to) {
                            if share == 0. {
                                continue;
                            }
                            let dx = fb.0 - fa.0;
                            let dz = fb.2 - fa.2;
                            let len = (dx * dx + dz * dz).sqrt().max(1e-5);
                            let (vx, vz) = vent
                                .vel
                                .map_or((dx / len * 4.0, dz / len * 4.0), |v| (v[0], v[1]));
                            let ha = vent.height.unwrap_or((fa.1 - cfg.floor_y).max(0.05));
                            let hb = vent.height.unwrap_or((fb.1 - cfg.floor_y).max(0.05));
                            active_vents.push(ActiveVent {
                                ax: fa.0,
                                az: fa.2,
                                bx: fb.0,
                                bz: fb.2,
                                vx,
                                vz,
                                push,
                                push_steps,
                                radius: vent.radius,
                                dose: vent.dose * share,
                                ha,
                                hb,
                                along: alongs[vi],
                            });
                            alongs[vi] += len * share;
                        }
                    }

                    if let Some(grid) = &mut streaming {
                        grid.step(&cfg, step_dt, center, &active_vents, &active_cols, |p| {
                            air.and_then(|sample| sample(st, p))
                        });
                    } else if let Some(key) = &mut key {
                        key.frames[f].push(GridStep {
                            dt: step_dt,
                            center,
                            vents: active_vents,
                            cols: active_cols,
                        });
                    }
                    last = st;
                }
                prev_t = cur_t;
                if f >= start
                    && let Some(grid) = &streaming
                {
                    record(&mut frames, &mut remaining, f, grid.snapshot(cfg.floor_y))?;
                }
            }
            let output = if let Some(key) = key {
                let key = Arc::new(key);
                let checkpoint_bytes = vel_cells * 24 + gas_cells * 16 + height_bytes;
                // Reserve the output first so optional resume state never
                // displaces an otherwise cacheable full bake.
                let band_bytes = if cfg.volumetric {
                    FluidFrameSnapshot::band_bytes(gas_cells)
                } else {
                    0
                };
                let output_bytes = (end - start + 1).saturating_mul(
                    size_of::<Option<FluidFrameSnapshot>>()
                        + gas_cells * size_of::<[f32; 2]>()
                        + band_bytes,
                );
                let available = limit
                    .saturating_sub(input_bytes)
                    .saturating_sub(output_bytes)
                    .saturating_sub(
                        key.solver.capacity()
                            + size_of::<FluidKey>()
                            + size_of::<FluidBake>()
                            + size_of::<Arc<FluidKey>>()
                            + 16 * size_of::<usize>(),
                    );
                let interval = checkpoint_interval(
                    end + 1,
                    available,
                    checkpoint_bytes + size_of::<Checkpoint>(),
                );
                let compute = || -> R<FluidBake> {
                    let mut grid = new_grid();
                    let mut first = 0;
                    if let Some(prior) = CACHE.get_matching(|_, old| old.prefix(&key)) {
                        first = prior.prefix(&key);
                        let saved = prior.checkpoints.iter().find(|c| c.next == first).unwrap();
                        grid.clock = saved.clock;
                        grid.window = saved.window;
                        grid.vel.copy_from_slice(&saved.vel);
                        grid.p.copy_from_slice(&saved.p);
                        grid.gas.copy_from_slice(&saved.gas);
                        grid.air4.clone_from(&saved.air4);
                        grid.bands.clone_from(&saved.bands);
                        for f in start..first {
                            crate::tick()?;
                            record(
                                &mut frames,
                                &mut remaining,
                                f,
                                prior.frames[f - prior.key.start].clone(),
                            )?;
                        }
                        crate::system::cache_event("fluid_resume");
                    }
                    let mut checkpoints =
                        Vec::with_capacity(interval.map_or(0, |stride| (end + 1).div_ceil(stride)));
                    #[allow(clippy::needless_range_loop)]
                    for f in first..=end {
                        crate::tick()?;
                        for s in &key.frames[f] {
                            grid.step(&cfg, s.dt, s.center, &s.vents, &s.cols, |_| None);
                        }
                        if f >= start {
                            record(&mut frames, &mut remaining, f, grid.snapshot(cfg.floor_y))?;
                        }
                        if interval.is_some_and(|stride| (f + 1).is_multiple_of(stride) || f == end)
                        {
                            checkpoints.push(Checkpoint {
                                next: f + 1,
                                clock: grid.clock,
                                window: grid.window,
                                vel: grid.vel.clone(),
                                p: grid.p.clone(),
                                gas: grid.gas.clone(),
                                air4: grid.air4.clone(),
                                bands: grid.bands.clone(),
                            });
                        }
                    }
                    Ok(FluidBake {
                        key: key.clone(),
                        frames: frames.into(),
                        gas_bytes: *budget - remaining,
                        checkpoints,
                    })
                };
                let weight = |k: &Arc<FluidKey>, v: &FluidBake| {
                    size_of::<FluidKey>()
                        + k.solver.capacity()
                        + input_bytes
                        + size_of_val(v.frames.as_ref())
                        + 4 * size_of::<usize>()
                        + v.frames
                            .iter()
                            .flatten()
                            .map(FluidFrameSnapshot::buffer_bytes)
                            .sum::<usize>()
                        + v.checkpoints.capacity() * size_of::<Checkpoint>()
                        + v.checkpoints.len() * checkpoint_bytes
                };
                // Never cross-resume between the SSBO flux integrator and CPU MacCormack.
                static GPU_BAKES: crate::bake_cache::BakeCache<Arc<FluidKey>, FluidBake> =
                    crate::bake_cache::BakeCache::new();
                let gpu =
                    if cfg.compute_allowed && cfg.volumetric && (16..=256).contains(&cfg.vel_n) {
                        let run = || -> R<FluidBake> {
                            let baked = compute::bake(&cfg, key.clone(), *budget)?;
                            crate::system::cache_event("fluid_compute");
                            Ok(baked)
                        };
                        match GPU_BAKES.get_or_bake(key.clone(), limit, run, weight) {
                            Ok(pair) => Some(pair),
                            Err(err) => {
                                crate::system::check_canceled()?;
                                crate::system::cache_event("fluid_compute_fallback");
                                if std::env::var_os("FORMFRAME_COMPUTE_LOG").is_some() {
                                    eprintln!("fluid compute fallback: {err}");
                                }
                                None
                            }
                        }
                    } else {
                        None
                    };
                let (bake, hit) = match gpu {
                    Some(pair) => pair,
                    None => CACHE.get_or_bake(key.clone(), limit, compute, weight)?,
                };
                crate::system::cache_event(if hit { "fluid_hit" } else { "fluid_miss" });
                let Some(left) = budget.checked_sub(bake.gas_bytes) else {
                    return fail(&format!(
                        "vfx_fluid_2d.{li}: snapshots need {:.1} MB; {:.1} MB of the working memory estimate is left (--mem-mb)",
                        mb(bake.gas_bytes),
                        mb(*budget)
                    ));
                };
                *budget = left;
                bake.frames.clone()
            } else {
                *budget = remaining;
                frames.into()
            };
            if capped_frames > 0 {
                crate::system::adjusted(
                    &format!("vfx_fluid_2d.{li}.max_frame_dt"),
                    obj([
                        ("frames", num(capped_frames)),
                        ("elapsed_s", J::Num(elapsed_capped_s)),
                    ]),
                    obj([
                        ("integrated_s", J::Num(integrated_capped_s)),
                        ("dropped_s", J::Num(elapsed_capped_s - integrated_capped_s)),
                    ]),
                    "frame_time_discarded",
                );
            }
            layers.push(FluidLayer {
                config: cfg,
                frames: output,
            });
        }
        Ok(Self {
            layers,
            sim_s: started.elapsed().as_secs_f64(),
            sim_frames,
            sim_steps,
        })
    }
}

pub(crate) fn estimate_cost(
    configs: &[Fluid2dConfig],
    end: Option<usize>,
    fps: f64,
    clock: &Clock,
) -> R<Option<J>> {
    let (frames, steps) = time_work(configs, end.unwrap_or(0), fps, clock)?;
    let layers: Vec<_> = configs.iter().collect();
    Ok(cost(&layers, end.map(|_| frames), &steps, None))
}

/// A grid step updates each velocity cell `jacobi + 2` times and each gas cell once.
fn cost(
    layers: &[&Fluid2dConfig],
    frames: Option<usize>,
    step_counts: &[usize],
    sim_s: Option<f64>,
) -> Option<J> {
    if layers.is_empty() {
        return None;
    }
    // factors scale vel cells, jacobi, gas cells, substeps and frames
    let work = |v: f64, jac: f64, g: f64, sub: f64, fr: f64| -> f64 {
        layers
            .iter()
            .zip(step_counts)
            .map(|(c, &n)| {
                let iterations = c.jacobi as f64 + (c.jacobi % 2) as f64;
                let mut vel = (c.vel_n as f64).powi(2) * v * (iterations * jac + 2.0);
                let mut gas = (c.gas_n as f64).powi(2) * g;
                if c.volumetric {
                    let coarse = (c.vel_n as f64 * v.sqrt() / 4.).ceil();
                    vel += 4. * (c.vel_n as f64).powi(2) * v + 2. * coarse.powi(3);
                    gas *= 3.;
                }
                let steps = 1.0 + (n - 1) as f64 * sub * fr;
                steps * (vel + gas)
            })
            .sum()
    };
    let total = work(1., 1., 1., 1., 1.);
    let mut halve = vec![
        ("vel_n", work(0.25, 1., 1., 1., 1.) / total),
        ("jacobi", work(1., 0.5, 1., 1., 1.) / total),
        ("gas_n", work(1., 1., 0.25, 1., 1.) / total),
        ("substeps", work(1., 1., 1., 0.5, 1.) / total),
    ];
    if frames.is_some() {
        halve.push(("frames", work(1., 1., 1., 1., 0.5) / total));
    }
    let vel_cells: f64 = layers.iter().map(|c| (c.vel_n as f64).powi(2)).sum();
    let gas_cells: f64 = layers.iter().map(|c| (c.gas_n as f64).powi(2)).sum();
    Some(crate::cost::entry(
        &[
            ("layers", num(layers.len())),
            ("vel_cells", J::Num(vel_cells)),
            ("gas_cells", J::Num(gas_cells)),
            ("steps", num(step_counts.iter().sum())),
            ("vents", num(layers.iter().map(|c| c.vents.len()).sum())),
            ("frames", frames.map_or(J::Null, num)),
        ],
        total,
        "cell_updates",
        &halve,
        sim_s,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volumetric_defaults_overrides_and_bake_identity() -> R<()> {
        let j = crate::json::parse(
            br#"{"vfx_fluid_2d":[
                {}, {"color":[0.5,0.6,0.7]},
                {"color":[1,1,1],"wash_steps":[0.2,0.14,0.16]},
                {"color":[1,1,1],"fibre_freq":[12,24]},
                {"volumetric":true}, {"color":[1,1,1],"volumetric":false}
            ]}"#,
        )?;
        let cfg = FluidSystem::parse(&j, &|_, _| Ok(None))?;
        let key = |i: usize| FluidKey::new(&cfg[i], 0, 1, [0.; 2]).solver;
        assert!(!cfg[0].volumetric && cfg[1].volumetric);
        assert!(!cfg[2].volumetric && !cfg[3].volumetric);
        assert!(cfg[4].volumetric && !cfg[5].volumetric);
        assert_ne!(key(0), key(4));
        assert_eq!(key(1), key(4));
        assert_eq!(key(0), key(5));
        Ok(())
    }

    #[test]
    fn checkpoints_follow_duration_and_available_bytes() {
        assert_eq!(checkpoint_interval(100, 1000, 100), Some(10));
        assert_eq!(checkpoint_interval(100, 499, 100), Some(25));
        assert_eq!(checkpoint_interval(100, 99, 100), None);
    }

    #[test]
    fn fluid_bake_reuses_styling_and_checks_solver_inputs_and_budget() {
        let j=crate::json::parse(br#"{"vfx_fluid_2d":[{"vel_n":32,"gas_n":64,"vents":[{"from":[-1,0.5,0],"to":[1,0.5,0.4],"t0":0,"t1":0.2,"dose":0.85}]}]}"#).unwrap();
        let mut cfg = FluidSystem::parse(&j, &|_, _| Ok(None)).unwrap().remove(0);
        let clock = Clock::new(&J::Null).unwrap();
        let run = |cfg: &Fluid2dConfig, b: &mut usize| {
            FluidSystem::simulate(
                vec![cfg.clone()],
                0,
                2,
                30.,
                &clock,
                b,
                |_, _, _, _| unreachable!(),
                None,
            )
        };
        let mut budget = 128 << 20;
        let first = run(&cfg, &mut budget).unwrap();
        cfg.color = [1., 0., 0.];
        cfg.rows = 45;
        let mut other = 128 << 20;
        let next = run(&cfg, &mut other).unwrap();
        assert_eq!(budget, other);
        assert_eq!(next.layers[0].config.color, cfg.color);
        if crate::system::cache_budget().shared > 1 << 20 {
            assert!(Arc::ptr_eq(&first.layers[0].frames, &next.layers[0].frames));
        }
        let mut low = (128 << 20) - budget - 1;
        assert!(run(&cfg, &mut low).is_err());
        cfg.vents[0].dose += 1.;
        let changed = run(&cfg, &mut (128 << 20)).unwrap();
        assert!(!Arc::ptr_eq(
            &first.layers[0].frames,
            &changed.layers[0].frames
        ));
    }

    /// `renderer: auto` tries the compute solver first. Without a GPU the bake runs on the CPU, so
    /// the job used none: 0, not the unknown of a GPU without a memory counter.
    #[cfg(unix)]
    #[test]
    fn volumetric_bake_without_a_gpu_reports_no_gpu_use() -> R<()> {
        let j = crate::json::parse(
            br#"{"vfx_fluid_2d":[{"vel_n":17,"gas_n":33,"volumetric":true,"vents":[{"from":[0,0.3,0],"to":[1,0.3,0],"t0":0,"t1":0.1}]}]}"#,
        )?;
        let mut cfg = FluidSystem::parse(&j, &|_, _| Ok(None))?.remove(0);
        cfg.compute_allowed = true;
        let clock = Clock::new(&J::Null)?;
        crate::system::begin(true);
        let result = FluidSystem::simulate(
            vec![cfg],
            0,
            1,
            30.,
            &clock,
            &mut (64 << 20),
            |_, _, _, _| V::default(),
            None,
        );
        let metrics = crate::system::end();
        result?;
        let peak = &metrics["gpu_dedicated_sample_peak_bytes"];
        if crate::gpu::probe().is_err() {
            assert_eq!(metrics["cache_events"]["fluid_compute_fallback"], num(1));
            assert_eq!(peak, &num(0), "{}", metrics.dump());
        } else if metrics["cache_events"]["fluid_compute"] != J::Null {
            assert_eq!(peak, &J::Null, "{}", metrics.dump());
        }
        Ok(())
    }

    #[test]
    fn fluid_resume_matches_full_grid_for_attached_motion_and_late_edits() -> R<()> {
        check_resume(false)?;
        check_resume(true)
    }

    fn check_resume(volumetric: bool) -> R<()> {
        let j = crate::json::parse(
            br#"{"vfx_fluid_2d":[{
            "vel_n":16,"gas_n":32,"size_m":4,"follow_actor":0,
            "colliders":[{"actor":1,"radius":0.28}],
            "vents":[{"attach":{"actor":2},"radius":0.39,"t0":0,"t1":1,"dose":1.2},
                     {"from":[0,0.3,0.4],"to":[1,0.2,0.1],"radius":0.5,"t0":0.55,"t1":0.7}]
        }]}"#,
        )?;
        let mut cfg = FluidSystem::parse(&j, &|_, _| Ok(None))?.remove(0);
        cfg.volumetric = volumetric;
        let clock = Clock::new(&J::Null)?;
        let run = |end, shifted: bool, dose, limit| -> R<_> {
            let mut c = cfg.clone();
            c.vents[1].dose = dose;
            let mut budget = 64 << 20;
            crate::system::begin(false);
            let result = FluidSystem::simulate_with_limit(
                vec![c],
                0,
                end,
                30.,
                &clock,
                &mut budget,
                |actor, _, _, t| {
                    let shift = if shifted && t > 0.49 { 0.65 } else { 0. };
                    match actor {
                        0 => V(t, 0., 0.),
                        1 => V(0.5 - t, 0., 0.2 + shift),
                        _ => V(1.8 * t - 0.7, 0.45, 0.2 + shift),
                    }
                },
                None,
                limit,
            );
            let metrics = crate::system::end();
            Ok((
                result?.layers.remove(0).frames,
                budget,
                metrics["cache_events"].clone(),
            ))
        };
        let limit = 8 << 20;
        let (short, _, _) = run(8, false, 0.6, limit)?;
        assert!(short.iter().any(Option::is_some));
        let (same, _, hits) = run(8, false, 0.6, limit)?;
        assert!(Arc::ptr_eq(&short, &same));
        assert_eq!(hits["fluid_hit"], num(1));
        let mut prior = Vec::new();
        for (shift, dose) in [(false, 0.6), (true, 0.6), (true, 0.1)] {
            let (resumed, used, events) = run(24, shift, dose, limit)?;
            assert_eq!(events["fluid_resume"], num(1), "{events:?}");
            let (cold, baseline, empty) = run(24, shift, dose, 0)?;
            assert_eq!(empty, J::Null);
            assert_eq!(used, baseline);
            let bits = |frames: &[Option<FluidFrameSnapshot>]| {
                frames
                    .iter()
                    .map(|frame| {
                        frame.as_ref().map(|s| {
                            (
                                s.window_xz.map(f32::to_bits),
                                s.gas
                                    .iter()
                                    .map(|g| g.map(f32::to_bits))
                                    .collect::<Vec<_>>(),
                            )
                        })
                    })
                    .collect::<Vec<_>>()
            };
            assert_eq!(bits(&resumed), bits(&cold));
            let last = bits(&resumed);
            assert!(prior != last);
            prior = last;
        }
        Ok(())
    }

    #[test]
    fn projection_removes_short_waves_and_checkerboards() {
        for checker in [false, true] {
            let mut grid = FluidGrid::new(64, 64, 64., [0.; 2]);
            for y in 0..64 {
                for x in 0..64 {
                    grid.vel_hat[y * 64 + x] = if checker {
                        [if (x + y) % 2 == 0 { 1. } else { -1. }; 2]
                    } else {
                        [[0., 1., 0., -1.][x % 4], 0.]
                    };
                }
            }
            grid.project_hat_to_vel(20, &[]);
            // More than 20 cells from the open window the modes are exact
            // eigenvectors. After damping, their residual factors are 0
            // and (3/4) * (1/2)^19 respectively.
            for y in 22..42 {
                for x in 22..42 {
                    let i = y * 64 + x;
                    let v = &grid.vel;
                    let div = v[i][0] - v[i - 1][0] + v[i][1] - v[i - 64][1];
                    assert!(div.abs() < 2e-6, "checker={checker} div={div}");
                }
            }
        }
    }

    #[test]
    fn projection_reduces_divergence() {
        let mut grid = FluidGrid::new(32, 64, 4.0, [0.0, 0.0]);
        for y in 0..32 {
            for x in 0..32 {
                let u = (x as f64 - 15.5) / 6.0;
                let v = (y as f64 - 15.5) / 6.0;
                let g = (-u * u - v * v).exp();
                grid.vel_hat[y * 32 + x] = [u * g * 4.0, v * g * 4.0];
            }
        }
        let h = grid.size_m / 32.0;
        let l2_div = |g: &[[f64; 2]]| -> f64 {
            let mut s = 0.0f64;
            for y in 1..31 {
                for x in 1..31 {
                    let d = ((g[y * 32 + x + 1][0] - g[y * 32 + x - 1][0])
                        + (g[(y + 1) * 32 + x][1] - g[(y - 1) * 32 + x][1]))
                        / (2.0 * h);
                    s += d * d;
                }
            }
            s.sqrt()
        };
        let before = l2_div(&grid.vel_hat);
        grid.project_hat_to_vel(200, &[]);
        let after = l2_div(&grid.vel);
        assert!(
            after < before * 0.1,
            "divergence must drop >10x: before={before:.4}, after={after:.4}"
        );
    }

    #[test]
    fn maccormack_advection_preserves_mass_and_bounds() {
        let cfg = Fluid2dConfig {
            vel_n: 32,
            gas_n: 64,
            jacobi: 8,
            size_m: 8.0,
            vorticity: 0.0,
            swirl: 0.0,
            damp: 0.0,
            thin: 0.0,
            erode: 0.0,
            ..Fluid2dConfig::default()
        };
        let mut grid = FluidGrid::new(32, 64, 8.0, [0.0, 0.0]);
        grid.vel.fill([1.5, 0.5]);
        let mut initial_mass = 0.0;
        let mut initial_max = 0.0f64;
        for y in 0..64 {
            for x in 0..64 {
                let dx = (x as f64 - 24.0) / 6.0;
                let dy = (y as f64 - 28.0) / 6.0;
                let val = (-dx * dx - dy * dy).exp();
                grid.gas[y * 64 + x] = [val, val * 0.4];
                initial_mass += val;
                initial_max = initial_max.max(val);
            }
        }
        for _ in 0..8 {
            grid.maccormack_advect_and_inject_gas(&cfg, 1.0 / 60.0, &[], &[]);
        }
        let mut final_mass = 0.0;
        let mut final_min = f64::INFINITY;
        let mut final_max = f64::NEG_INFINITY;
        for &[r, g] in &grid.gas {
            assert!(r.is_finite() && g.is_finite());
            final_mass += r;
            final_min = final_min.min(r);
            final_max = final_max.max(r);
        }
        let rel_err = (final_mass - initial_mass).abs() / initial_mass.max(1e-9);
        assert!(
            rel_err < 0.03,
            "mass drift too large: initial={initial_mass:.4}, final={final_mass:.4}, rel={rel_err:.4}"
        );
        assert!(final_min >= 0.0, "negative density: {final_min}");
        assert!(
            final_max <= initial_max + 1e-5,
            "overshoot above initial peak: {final_max} > {initial_max}"
        );
    }

    #[test]
    fn fast_disc_clears_between_samples_without_widening() {
        for volumetric in [false, true] {
            let cfg = Fluid2dConfig {
                vel_n: 32,
                gas_n: 64,
                size_m: 4.0,
                volumetric,
                thin: 0.,
                erode: 0.,
                ..Default::default()
            };
            let mut grid = FluidGrid::new(32, 64, 4., [0.; 2]);
            grid.gas.fill([0.8, 0.3]);
            let mut body = ActiveCollider {
                travel: [0.; 2],
                x: 0.,
                z: 0.,
                r: 0.05,
                vx: 12.,
                vz: 0.,
                rest_push: 0.,
            };
            grid.step(&cfg, 1. / 60., [0.; 2], &[], &[body], |_| None);
            body.x = 0.2;
            body.travel = [0.2, 0.];
            grid.step(&cfg, 1. / 60., [0.; 2], &[], &[body], |_| None);
            assert_eq!(grid.gas[32 * 64 + 33][0], 0.);
            assert!(grid.gas[34 * 64 + 33][0] > 0.);
        }
    }

    #[test]
    fn solid_velocity_wins_over_a_neighbouring_slip_shell() {
        let body = ActiveCollider {
            travel: [0.; 2],
            x: 0.0625,
            z: 0.0625,
            r: 0.25,
            vx: 1.0,
            vz: 0.5,
            rest_push: 0.0,
        };
        let neighbour = ActiveCollider {
            travel: [0.; 2],
            x: body.x + 0.55,
            vx: -1.0,
            ..body
        };
        for cols in [[body, neighbour], [neighbour, body]] {
            let mut grid = FluidGrid::new(32, 64, 4.0, [0.0; 2]);
            grid.project_hat_to_vel(4, &cols);
            // Cell 17 lies inside the body but also in the neighbour's slip shell.
            assert_eq!(grid.vel[16 * 32 + 17], [body.vx, body.vz]);
        }
    }

    #[test]
    fn collider_disc_excludes_gas_and_deflects_flow() {
        let cfg = Fluid2dConfig {
            vel_n: 32,
            gas_n: 64,
            size_m: 4.0,
            thin: 0.0,
            erode: 0.0,
            ..Fluid2dConfig::default()
        };
        let mut grid = FluidGrid::new(32, 64, 4.0, [0.0, 0.0]);
        grid.gas.fill([0.8, 0.3]);
        let cols = [ActiveCollider {
            travel: [0.; 2],
            x: 0.0,
            z: 0.0,
            r: 0.5,
            vx: 1.0,
            vz: 0.0,
            rest_push: 0.8,
        }];
        grid.step(&cfg, 1.0 / 60.0, [0.0, 0.0], &[], &cols, |_| None);
        for y in 0..64 {
            for x in 0..64 {
                let u = (x as f64 + 0.5) / 64.0;
                let v = (y as f64 + 0.5) / 64.0;
                let (wx, wz) = grid.world_of(grid.window, u, v);
                if wx * wx + wz * wz < 0.45 * 0.45 {
                    assert_eq!(grid.gas[y * 64 + x][0], 0.0);
                }
            }
        }
    }

    #[test]
    fn fluid_simulation_is_bit_exact_deterministic() {
        let make = || {
            let j = crate::json::parse(
                br#"{
                    "vfx_fluid_2d":[{
                        "vel_n":32,"gas_n":64,"size_m":6.0,
                        "vents":[{"from":[-1.0,0.5,0.0],"to":[1.0,0.5,0.4],"t0":0.0,"t1":0.2,"dose":0.9}]
                    }]
                }"#,
            )
            .unwrap();
            let cfgs = FluidSystem::parse(&j, &|_, _| Ok(None)).unwrap();
            let clock = Clock::new(&J::Null).unwrap();
            let mut b = 128 << 20;
            FluidSystem::simulate(
                cfgs,
                0,
                8,
                30.0,
                &clock,
                &mut b,
                |_, _, _, _| V::default(),
                None,
            )
            .unwrap()
        };
        let a = make();
        let b = make();
        let fa = a.layers[0].frames[4].as_ref().unwrap();
        let fb = b.layers[0].frames[4].as_ref().unwrap();
        assert_eq!(fa.gas, fb.gas);
    }

    #[test]
    fn baked_air_moves_ink_on_the_actor_clock_without_stale_reuse() -> R<()> {
        let j = crate::json::parse(
            br#"{"vfx_fluid_2d":[{"vel_n":16,"gas_n":32,"size_m":4,"center":[10,3],
              "floor_y":2,"settle_y":0.25,"swirl":0,"vorticity":0,"thin":0,"erode":0,
              "vents":[{"from":[10,2.25,3],"to":[10,2.25,3],"radius":0.4,"t1":0,"push":0}]}],
              "hitstops":[{"t":0,"duration_s":0.25}]}"#,
        )?;
        let cfg = FluidSystem::parse(&j, &|_, _| Ok(None))?;
        let clock = Clock::from_job(&j)?;
        let run = |air: Option<&dyn Fn(f64, V) -> Option<V>>| -> R<_> {
            let sim = FluidSystem::simulate_with_limit(
                cfg.clone(),
                0,
                14,
                24.,
                &clock,
                &mut (64 << 20),
                |_, _, _, _| unreachable!(),
                air,
                8 << 20,
            )?;
            let gas = |i: usize| &sim.layers[0].frames[i].as_ref().unwrap().gas;
            assert!(gas(0) == gas(6));
            Ok(gas(14).clone())
        };
        let still = run(None)?;
        assert!(still == run(Some(&|_, _| Some(V::Y)))?);
        for sign in [-1., 1.] {
            let last = std::cell::Cell::new(0.);
            let ink = run(Some(&|t, p| {
                assert!((8.0..12.0).contains(&p.0) && (1.0..5.0).contains(&p.2));
                assert_eq!(p.1, 2.25);
                last.set(t);
                Some(V(sign * 3., 0., -sign * 3.))
            }))?;
            assert!((last.get() - 8. / 24.).abs() < 1e-12);
            let mut shift = [0., 0.];
            for (i, g) in ink.iter().enumerate() {
                let delta = (g[0] - still[i][0]) as f64;
                shift[0] += delta * ((i % 32) as f64 - 15.5);
                shift[1] += delta * ((i / 32) as f64 - 15.5);
            }
            assert!(shift[0] * sign > 0. && shift[1] * sign < 0., "{shift:?}");
        }
        Ok(())
    }

    #[test]
    fn held_actor_clock_freezes_the_grid_and_resumes_without_replaying_a_vent() {
        let j = crate::json::parse(
            br#"{"vfx_fluid_2d":[{"vel_n":16,"gas_n":32,"size_m":4,
              "vents":[{"from":[-1,0.5,0],"to":[1,0.5,0.4],"t0":0,"t1":0,"dose":0.65,"radius":0.5}]}],
              "hitstops":[{"t":0,"duration_s":0.25}]}"#,
        )
        .unwrap();
        let run = |clock, end| {
            let cfgs = FluidSystem::parse(&j, &|_, _| Ok(None)).unwrap();
            let mut b = 128 << 20;
            FluidSystem::simulate(
                cfgs,
                0,
                end,
                24.,
                &clock,
                &mut b,
                |_, _, _, _| V::default(),
                None,
            )
            .unwrap()
        };
        let normal = run(Clock::new(&J::Null).unwrap(), 1);
        let held = run(Clock::from_job(&j).unwrap(), 7);
        for (f, snap) in held.layers[0].frames.iter().enumerate() {
            let reference = normal.layers[0].frames[f.saturating_sub(6)]
                .as_ref()
                .unwrap();
            assert!(snap.as_ref().unwrap().gas == reference.gas, "frame {f}");
        }
        assert_eq!(held.sim_frames, normal.sim_frames);
        assert_eq!(held.sim_steps, [3]);
        let cfg = FluidSystem::parse(&j, &|_, _| Ok(None)).unwrap();
        let estimate = estimate_cost(&cfg, Some(7), 24., &Clock::from_job(&j).unwrap())
            .unwrap()
            .unwrap();
        assert_eq!(estimate["steps"], held.cost().unwrap()["steps"]);
        assert_eq!(estimate["frames"], num(2));
    }

    #[test]
    fn opposing_vents_do_not_favor_the_last_source() {
        let cfg = Fluid2dConfig {
            swirl: 0.,
            ..Default::default()
        };
        let a = ActiveVent {
            ax: 0.,
            az: 0.,
            bx: 0.,
            bz: 0.,
            vx: 2.,
            vz: -1.,
            radius: 0.5,
            push: 0.6,
            push_steps: 1.,
            dose: 0.,
            ha: 0.,
            hb: 0.,
            along: 0.,
        };
        let b = ActiveVent {
            vx: -a.vx,
            vz: -a.vz,
            ..a
        };
        let mut grid = FluidGrid::new(16, 32, 4., [0., 0.]);
        grid.apply_forces_into_hat(&cfg, 1. / 60., &[a], &[], |_| None);
        assert!(grid.vel_hat.iter().any(|v| v[0] > 0.));
        for vents in [[a, b], [b, a]] {
            grid.apply_forces_into_hat(&cfg, 1. / 60., &vents, &[], |_| None);
            assert!(grid.vel_hat.iter().all(|v| *v == [0., 0.]));
        }
    }

    #[test]
    fn edge_fade_tracks_elapsed_time_not_grid_steps() {
        let base = rim_retention(0.015, 1. / 60.);
        assert!((base - 0.5).abs() < 1e-12);
        assert!((rim_retention(0.015, 1. / 240.).powi(4) - base).abs() < 1e-12);
    }

    #[test]
    fn continuous_vent_push_composes_across_grid_boundaries() {
        let j = crate::json::parse(
            br#"{"vfx_fluid_2d":[{"vents":[{"from":[0,0,0],"to":[1,0,0],"t0":0.016,"t1":0.017}]}]}"#,
        )
        .unwrap();
        let cfg = FluidSystem::parse(&j, &|_, _| Ok(None)).unwrap();
        let mut vent = cfg[0].vents[0].clone();
        let weight = |a, b| {
            let (push, steps) = vent.velocity_push(vent.fraction(a, b, 1. / 30.));
            push_weight(push * 0.7, steps)
        };
        let whole = weight(0., 1. / 30.);
        let first = weight(0., 1. / 60.);
        let second = weight(1. / 60., 1. / 30.);
        assert!(whole > 0. && whole < vent.push * 0.45 * 0.7);
        assert!((whole - (first + (1. - first) * second)).abs() < 1e-12);
        vent.t1 = vent.t0;
        assert_eq!(vent.velocity_push(1.), (vent.push, 1.));
    }

    #[test]
    fn low_fps_and_fast_actor_clock_preserve_elapsed_fluid_time() {
        let j = crate::json::parse(
            br#"{"vfx_fluid_2d":[{"vel_n":16,"gas_n":32,"size_m":4,
              "vents":[{"from":[-1,0.5,0],"to":[1,0.5,0.4],"t0":0,"t1":0,"dose":0.65,"radius":0.5}]}],
              "time_scale_keys":[{"t":0,"scale":3}]}"#,
        )
        .unwrap();
        let cfg = FluidSystem::parse(&j, &|_, _| Ok(None)).unwrap();
        let identity = Clock::new(&J::Null).unwrap();
        let fast = Clock::from_job(&j).unwrap();
        let run = |fps, end, clock| {
            let mut budget = 128 << 20;
            let actual = FluidSystem::simulate(
                cfg.clone(),
                0,
                end,
                fps,
                clock,
                &mut budget,
                |_, _, _, _| V::default(),
                None,
            )
            .unwrap();
            let estimate = estimate_cost(&cfg, Some(end), fps, clock).unwrap().unwrap();
            assert_eq!(estimate["steps"], num(7));
            assert_eq!(estimate["steps"], actual.cost().unwrap()["steps"]);
            assert_eq!(estimate["work"], actual.cost().unwrap()["work"]);
            actual.layers[0].frames[end].as_ref().unwrap().gas.clone()
        };
        let reference = run(15.0, 3, &identity);
        assert!(reference.iter().any(|&[r, _]| r > 0.0));
        for gas in [run(5.0, 1, &identity), run(15.0, 1, &fast)] {
            for (pixel, expected) in gas.iter().zip(&reference) {
                assert!((pixel[0] - expected[0]).abs() < 1e-5);
                assert!((pixel[1] - expected[1]).abs() < 1e-5);
            }
        }
    }

    #[test]
    fn explicit_fluid_frame_cap_reports_discarded_time() {
        let j = crate::json::parse(
            br#"{"vfx_fluid_2d":[{"vel_n":16,"gas_n":32,"max_frame_dt":0.05}]}"#,
        )
        .unwrap();
        let cfg = FluidSystem::parse(&j, &|_, _| Ok(None)).unwrap();
        let clock = Clock::new(&J::Null).unwrap();
        assert_eq!(
            frame_step(&cfg[0], 1, 0.0, 0.2, 1.0 / 30.0).unwrap(),
            (2, 0.05)
        );
        let work = estimate_cost(&cfg, Some(2), 5.0, &clock).unwrap().unwrap();
        assert_eq!(work["steps"], num(5));
        crate::system::begin(false);
        let result = FluidSystem::simulate(
            cfg,
            0,
            2,
            5.0,
            &clock,
            &mut (128 << 20),
            |_, _, _, _| V::default(),
            None,
        );
        let rows = crate::system::take_adjusted();
        crate::system::end();
        assert_eq!(result.unwrap().cost().unwrap()["steps"], work["steps"]);
        let row = rows
            .iter()
            .find(|row| row["why"] == st("frame_time_discarded"))
            .unwrap();
        assert_eq!(row["field"], st("vfx_fluid_2d.0.max_frame_dt"));
        assert_eq!(row["got"]["frames"], num(2));
        assert!((row["used"]["dropped_s"].f().unwrap() - 0.3).abs() < 1e-12);
    }

    #[test]
    fn fluid_work_checks_reject_unbounded_warmup_and_substeps() {
        let clock = Clock::new(&J::Null).unwrap();
        let mut cfg = Fluid2dConfig::default();
        let warmup = estimate_cost(&[cfg.clone()], Some(usize::MAX), 30.0, &clock).unwrap_err();
        assert!(warmup.to_string().contains("timing checks"));
        cfg.substeps = usize::MAX;
        let steps = estimate_cost(&[cfg.clone()], Some(1), 5.0, &clock).unwrap_err();
        assert!(steps.to_string().contains("grid steps in one frame"));
        cfg.vel_n = usize::MAX;
        let grid = estimate_cost(&[cfg], Some(0), 30.0, &clock).unwrap_err();
        assert!(grid.to_string().contains("count overflows"));
    }

    #[test]
    fn fluid_vent_between_substeps_is_not_lost() {
        let j = crate::json::parse(
            br#"{"vfx_fluid_2d":[{"vel_n":16,"gas_n":32,"size_m":4,
              "vents":[{"from":[-1,0.5,0],"to":[1,0.5,0.4],"t0":0.022,"t1":0.022,"radius":0.5}]}]}"#,
        )
        .unwrap();
        let cfgs = FluidSystem::parse(&j, &|_, _| Ok(None)).unwrap();
        let mut b = 128 << 20;
        let sim = FluidSystem::simulate(
            cfgs,
            0,
            1,
            30.,
            &Clock::new(&J::Null).unwrap(),
            &mut b,
            |_, _, _, _| V::default(),
            None,
        )
        .unwrap();
        assert!(sim.layers[0].frames[0].is_none());
        assert!(sim.layers[0].frames[1].is_some());
        let mut vent = sim.layers[0].config.vents[0].clone();
        for (start, end) in [(0., 0.), (0., 0.15), (0.022, 0.023), (0.022, 0.022)] {
            vent.t0 = start;
            vent.t1 = end;
            let dose = vent.fraction(0., 0., 1. / 30.)
                + (1..=12)
                    .map(|f| vent.fraction((f - 1) as f64 / 60., f as f64 / 60., 1. / 30.))
                    .sum::<f64>();
            assert!((dose - 1.).abs() < 1e-12);
        }
    }

    #[test]
    fn attached_pulse_uses_the_emission_position_and_the_actual_grid_work() {
        let j = crate::json::parse(
            br#"{"vfx_fluid_2d":[{"vel_n":16,"gas_n":64,"size_m":4,"jacobi":3,"substeps":1,
              "vents":[{"attach":{"actor":0},"radius":0.23,"push":0}]}]}"#,
        )
        .unwrap();
        let mut cfg = FluidSystem::parse(&j, &|_, _| Ok(None)).unwrap();
        let work = estimate_cost(&cfg, Some(0), 30.0, &Clock::new(&J::Null).unwrap())
            .unwrap()
            .unwrap();
        assert_eq!(work["work"].f().unwrap(), 16. * 16. * 6. + 64. * 64.);
        let vent = &mut cfg[0].vents[0];
        vent.t0 = 0.1;
        vent.t1 = 0.1;
        assert_eq!(vent.fraction(0.08, 0.3 - 0.2, 1. / 30.), 1.);
        assert_eq!(vent.fraction(0.3 - 0.2, 0.12, 1. / 30.), 0.);
        for t in [0., 0.001, 0.032] {
            cfg[0].vents[0].t0 = t;
            cfg[0].vents[0].t1 = t;
            let mut b = 128 << 20;
            let sim = FluidSystem::simulate(
                cfg.clone(),
                0,
                1,
                30.,
                &Clock::new(&J::Null).unwrap(),
                &mut b,
                |_, _, _, time| V(-1. + 60. * time, 0.5, 0.),
                None,
            )
            .unwrap();
            let snap = sim.layers[0].frames[usize::from(t > 0.)].as_ref().unwrap();
            let center = -1. + 60. * t;
            assert!(
                snap.gas
                    .iter()
                    .enumerate()
                    .filter(|(_, g)| g[0] > 0.)
                    .all(|(i, _)| {
                        let x = (i % 64) as f64 / 16. - 2. + 1. / 32.;
                        (x - center).abs() <= 0.23
                    })
            );
        }
    }

    #[test]
    fn fluid_never_places_an_unknown_actor_at_the_origin() {
        for binding in [r#""follow_actor":2"#, r#""colliders":[{"actor":2}]"#] {
            let j = crate::json::parse(format!(r#"{{"vfx_fluid_2d":[{{{binding}}}]}}"#).as_bytes())
                .unwrap();
            let parsed = FluidSystem::parse(&j, &|_, _| fail("attachment actor out of range"));
            assert!(parsed.is_err(), "{binding}");
        }
    }

    #[test]
    fn partial_range_matches_full_range() {
        let j = crate::json::parse(
            br#"{"vfx_fluid_2d":[{"vel_n":32,"gas_n":64,"size_m":6.0,
                "vents":[{"from":[-1.0,0.5,0.0],"to":[1.0,0.5,0.4],"t0":0.0,"t1":0.1,"dose":0.9}]}]}"#,
        )
        .unwrap();
        let run = |start: usize| {
            let cfgs = FluidSystem::parse(&j, &|_, _| Ok(None)).unwrap();
            let clock = Clock::new(&J::Null).unwrap();
            let mut b = 128 << 20;
            FluidSystem::simulate(
                cfgs,
                start,
                8,
                30.0,
                &clock,
                &mut b,
                |_, _, _, _| V::default(),
                None,
            )
            .unwrap()
        };
        let (full, part) = (run(0), run(5));
        assert_eq!(part.layers[0].frames.len(), 4);
        // the vent closed at frame 3: frame 8 shows ink only if frames 0..5 were stepped
        let fp = part.layers[0].frames[3].as_ref().unwrap();
        assert_eq!(full.layers[0].frames[8].as_ref().unwrap().gas, fp.gas);
    }
}
