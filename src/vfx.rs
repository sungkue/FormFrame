use crate::{
    R,
    color::{self, Space},
    fail,
    json::*,
    material::{Materials, Texture, fbm},
    math::{M, Q, Tr, V},
};
use std::{mem::size_of, sync::Arc};

#[derive(Clone, Copy, PartialEq, Eq)]
enum ScaleCurve {
    Linear,
    Step,
    EaseIn,
    EaseOut,
    EaseInOut,
}

impl ScaleCurve {
    fn parse(j: &J) -> R<Self> {
        if *j == J::Null {
            return Ok(Self::Linear);
        }
        match j.s()? {
            "linear" => Ok(Self::Linear),
            "hold" | "step" => Ok(Self::Step),
            "ease_in" => Ok(Self::EaseIn),
            "ease_out" => Ok(Self::EaseOut),
            "ease" | "ease_in_out" | "smoothstep" => Ok(Self::EaseInOut),
            other => fail(&format!("unknown time_scale_keys curve '{other}'")),
        }
    }

    fn integral(self, x: f64) -> f64 {
        let x = x.clamp(0.0, 1.0);
        match self {
            Self::Linear => 0.5 * x * x,
            Self::Step => 0.0,
            Self::EaseIn => (x * x * x) / 3.0,
            Self::EaseOut => x * x - (x * x * x) / 3.0,
            Self::EaseInOut => x * x * x - 0.5 * x * x * x * x,
        }
    }
}

#[derive(Clone, Copy)]
struct ScaleKey {
    t: f64,
    scale: f64,
    curve: ScaleCurve,
}

pub struct Clock {
    stops: Vec<(f64, f64)>,
    scales: Vec<ScaleKey>,
}

impl Clock {
    pub fn new(j: &J) -> R<Self> {
        Self::from_parts(j, &J::Null)
    }

    pub fn from_job(j: &J) -> R<Self> {
        Self::from_parts(&j["hitstops"], &j["time_scale_keys"])
    }

    fn from_parts(hitstops_j: &J, scales_j: &J) -> R<Self> {
        let mut stops = hitstops_j
            .list()?
            .iter()
            .map(|s| Ok((s["t"].f()?, s["duration_s"].f()?)))
            .collect::<R<Vec<_>>>()?;
        stops.sort_by(|a, b| a.0.total_cmp(&b.0));
        if stops.iter().any(|&(s, d)| s < 0. || d <= 0.)
            || stops.windows(2).any(|w| w[0].0 + w[0].1 > w[1].0)
        {
            return fail("hitstops must be positive and non-overlapping");
        }
        let mut scales = Vec::new();
        for entry in scales_j.list()? {
            let t = entry["t"].f()?;
            let scale = entry["scale"].f()?;
            if !t.is_finite() || t < 0.0 {
                return fail("time_scale_keys t must be >= 0");
            }
            // No upper cap: physics, cloth and particles step at 120 Hz of simulated time at any scale.
            if !scale.is_finite() || scale < 0.0 {
                return fail("time_scale_keys scale must be a finite number >= 0");
            }
            if scales.last().is_some_and(|p: &ScaleKey| p.t >= t) {
                return fail("time_scale_keys t values must strictly increase");
            }
            scales.push(ScaleKey {
                t,
                scale,
                curve: ScaleCurve::parse(&entry["curve"])?,
            });
        }
        Ok(Self { stops, scales })
    }

    pub fn has_speed_ramp(&self) -> bool {
        !self.scales.is_empty()
    }

    pub fn scale_bounds(&self) -> (f64, f64) {
        if self.scales.is_empty() {
            return (1.0, 1.0);
        }
        let lo = self
            .scales
            .iter()
            .map(|k| k.scale)
            .fold(f64::INFINITY, f64::min);
        let hi = self.scales.iter().map(|k| k.scale).fold(0.0f64, f64::max);
        (lo, hi)
    }

    fn raw_integral(&self, t: f64) -> f64 {
        if t <= 0.0 {
            return 0.0;
        }
        if self.scales.is_empty() {
            return t;
        }
        let first = self.scales[0];
        if t <= first.t {
            return t * first.scale;
        }
        let mut acc = first.t * first.scale;
        for w in self.scales.windows(2) {
            let a = w[0];
            let b = w[1];
            let dt = b.t - a.t;
            if t <= b.t {
                let x = ((t - a.t) / dt).clamp(0.0, 1.0);
                return acc + dt * (a.scale * x + (b.scale - a.scale) * a.curve.integral(x));
            }
            acc += dt * (a.scale + (b.scale - a.scale) * a.curve.integral(1.0));
        }
        let last = *self.scales.last().unwrap();
        acc + (t - last.t) * last.scale
    }

    pub fn at(&self, t: f64) -> f64 {
        if self.scales.is_empty() {
            let mut held = 0.;
            for &(s, d) in &self.stops {
                if t < s {
                    break;
                }
                if t < s + d {
                    return s - held;
                }
                held += d
            }
            return t - held;
        }
        let mut paused = 0.0;
        for &(s, d) in &self.stops {
            if t <= s {
                break;
            }
            paused += self.raw_integral(t.min(s + d)) - self.raw_integral(s);
        }
        (self.raw_integral(t) - paused).max(0.0)
    }

    pub fn duration(&self, mut t: f64) -> f64 {
        if self.scales.is_empty() {
            for &(s, d) in &self.stops {
                if s > t {
                    break;
                }
                t += d
            }
            return t;
        }
        self.duration_checked(t).unwrap_or(t)
    }

    pub fn duration_checked(&self, sim_dur: f64) -> R<f64> {
        if self.scales.is_empty() {
            return Ok(self.duration(sim_dur));
        }
        if sim_dur <= 0.0 {
            return Ok(0.0);
        }
        let mut hi = sim_dur
            .max(self.scales.last().map_or(0.0, |k| k.t))
            .max(self.stops.last().map_or(0.0, |s| s.0 + s.1))
            + 1.0;
        while self.at(hi) + 1e-12 < sim_dur {
            hi *= 2.0;
            if hi > 1e6 {
                return fail("time_scale_keys stall prevents reaching simulation duration");
            }
        }
        let mut lo = 0.0;
        for _ in 0..72 {
            let mid = 0.5 * (lo + hi);
            if self.at(mid) < sim_dur {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        Ok(0.5 * (lo + hi))
    }

    pub fn stops(&self) -> &[(f64, f64)] {
        &self.stops
    }

    pub fn active_frames(
        &self,
        start: usize,
        end: usize,
        fps: f64,
        t0: f64,
        t1: f64,
    ) -> Option<(usize, usize)> {
        let mut first = None;
        let mut last = None;
        for f in start..=end {
            let st = self.at(f as f64 / fps);
            if st >= t0 - 1e-12 && st <= t1 + 1e-12 {
                if first.is_none() {
                    first = Some(f);
                }
                last = Some(f);
            }
        }
        first.zip(last)
    }
}

fn vector(j: &J, default: V) -> R<V> {
    if *j == J::Null {
        Ok(default)
    } else {
        Ok(j.numbers::<3>()?.into())
    }
}
struct Anchor {
    actor: usize,
    bone: Option<usize>,
    offset: V,
}
pub struct Request {
    pub t: f64,
    pub actor: usize,
    pub bone: Option<usize>,
    pub offset: V,
    pub pos: V,
    /// Resolved attach frame (actor placement, times the bone's world matrix when set).
    pub frame: M,
}
#[derive(Clone, Copy)]
struct Paint {
    colors: [V; 2],
    opacity: f64,
    add: bool,
    noise: f64,
    edge: Option<V>,
    texture: Option<usize>,
}
impl Paint {
    fn new(j: &J, colors: [V; 2], bright: f64, add: bool, texture: Option<usize>) -> R<Self> {
        let intensity = j["intensity"].opt_f(bright)?;
        let default_noise = match j["kind"].s().ok() {
            Some("decal") => 0.5,
            Some("smoke") => 0.65,
            Some("ink_puff") => 0.80,
            _ => 0.,
        };
        Ok(Self {
            colors: colors.map(|c| c * intensity),
            noise: j["noise"].opt_f(default_noise)?,
            edge: (j["edge_color"] != J::Null)
                .then(|| color::parse(&j["edge_color"], Space::Unit01, "edge_color").map(V::from))
                .transpose()?,
            texture,
            opacity: j["opacity"].opt_f(0.9)?,
            add: j["blend"].s().map_or(add, |s| s == "add"),
        })
    }
}
struct Trail {
    first: usize,
    count: usize,
    history: f64,
    paint: Paint,
    ribbon: Option<RibbonParams>,
}
#[derive(Clone, Copy)]
enum RibbonCurve {
    Linear,
    EaseOut,
    Pow(f64),
}
impl RibbonCurve {
    fn parse(j: &J) -> R<Self> {
        match j["kind"].s().unwrap_or("linear") {
            "linear" => Ok(Self::Linear),
            "ease_out" => Ok(Self::EaseOut),
            "pow" => Ok(Self::Pow(j["power"].opt_f(2.)?)),
            _ => fail("unknown ribbon curve"),
        }
    }
    fn value(self, u: f64) -> f64 {
        match self {
            Self::Linear => 1. - u,
            Self::EaseOut => (1. - u) * (1. - u),
            Self::Pow(p) => (1. - u).powf(p),
        }
    }
}
#[derive(Clone, Copy)]
struct RibbonParams {
    subdivisions: usize,
    width: RibbonCurve,
    alpha: RibbonCurve,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum FloorMode {
    None,
    Bounce,
    Splat,
}
#[derive(Clone, Copy, PartialEq)]
struct MeshParticle {
    model_idx: usize,
    scale_range: [f64; 2],
    spin_deg: f64,
    floor_mode: FloorMode,
    floor_y: f64,
    splat_scale: [f64; 3],
    bounce: f64,
    align_velocity: bool,
    unlit: bool,
}
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Sparks,
    Dust,
    Embers,
    Rain,
    Ring,
    Smoke { alpha_erosion: f64 },
    InkPuff { alpha_erosion: f64, ink_edge: f64 },
    Bolt(Bolt),
    Decal { rotation: f64, spin: f64 },
    Mesh(MeshParticle),
}
#[derive(Clone, Copy, PartialEq)]
struct Bolt {
    target: Option<[f64; 3]>,
    direction: [f64; 3],
    jitter: f64,
    branches: usize,
    sub_branches: usize,
    flicker: f64,
    min_px_width: f64,
    taper_over_life: f64,
    sway_amp: f64,
    sway_hz: f64,
}
/// Frame of an attached emitter's `dir` (and so of its initial velocities).
#[derive(Clone, Copy, PartialEq, Eq)]
enum DirSpace {
    /// Rotates with the attach bone or actor, like an attached spot light's `dir`.
    Attach,
    World,
}
struct Emitter {
    kind: Kind,
    paint: Paint,
    size: [f64; 2],
    normal: Option<V>,
    dir_space: DirSpace,
    life: f64,
    soft_depth: f64,
    subs: Vec<SubEmitter>,
    collision: Option<Collision>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum SubOn {
    Collision,
    Expire,
}
impl SubOn {
    fn parse(j: &J) -> R<Self> {
        match j.s()? {
            "collision" => Ok(Self::Collision),
            "expire" => Ok(Self::Expire),
            other => fail(&format!("unknown sub_emitter trigger '{other}'")),
        }
    }
}
/// A child emitter spawned from a parent particle event; depth is one level only.
#[derive(Clone, Copy)]
struct SubEmitter {
    on: SubOn,
    emitter: usize,
    count: usize,
    inherit_velocity: f64,
    probability: f64,
    dir: V,
    follow_normal: bool,
    spread: f64,
    speed: f64,
    gravity: f64,
    drag: f64,
    life: f64,
}
/// Floor plane plus optional box a parent particle can hit once.
#[derive(Clone, Copy)]
struct Collision {
    floor_y: f64,
    aabb: Option<[V; 2]>,
}
struct Hit {
    time: f64,
    pos: V,
    normal: V,
    velocity: V,
}
impl Collision {
    fn detect(&self, before: V, p: V, v: V) -> Option<(V, V)> {
        if p.1 <= self.floor_y && v.1 < 0. {
            return Some((V(p.0, self.floor_y, p.2), V::Y));
        }
        let [lo, hi] = self.aabb?;
        let inside = |q: V| (0..3).all(|k| (lo.a()[k]..=hi.a()[k]).contains(&q.a()[k]));
        if !inside(p) || inside(before) {
            return None;
        }
        // The outward normal of the face nearest the entry point.
        let (pa, la, ha) = (p.a(), lo.a(), hi.a());
        let mut best = (f64::INFINITY, V::Y);
        for axis in 0..3 {
            for (depth, sign) in [(pa[axis] - la[axis], -1.), (ha[axis] - pa[axis], 1.)] {
                if depth < best.0 {
                    let mut n = [0.; 3];
                    n[axis] = sign;
                    best = (depth, V::from(n));
                }
            }
        }
        Some((p, best.1))
    }
}
const DT: f64 = 1. / 120.;
/// Fixed-step (120 Hz) particle integrator state.
struct Motion {
    p: V,
    v: V,
    rot: [f64; 3],
    rot_vel: [f64; 3],
    splatted: bool,
    collided: bool,
    tick: usize,
}
impl Motion {
    fn advance(&mut self, b: &Birth, target: usize, collision: Option<&Collision>) -> Option<Hit> {
        let dt = DT;
        let damping = (-b.drag * dt).exp();
        let mut hit = None;
        while self.tick < target {
            if !self.splatted {
                let before = self.p;
                self.v = (self.v + V::Y * (b.gravity * dt)) * damping;
                self.p = self.p + self.v * dt;
                for (r, rv) in self.rot.iter_mut().zip(&self.rot_vel) {
                    *r += rv * dt;
                }
                if !self.collided
                    && let Some((pos, normal)) =
                        collision.and_then(|c| c.detect(before, self.p, self.v))
                {
                    self.collided = true;
                    hit = Some(Hit {
                        time: b.time + (self.tick + 1) as f64 * dt,
                        pos,
                        normal,
                        velocity: self.v,
                    });
                }
                match b.floor_mode {
                    FloorMode::Bounce if self.p.1 <= b.floor_y && self.v.1 < 0.0 => {
                        self.p.1 = b.floor_y;
                        self.v.1 = -self.v.1 * b.bounce;
                        self.v.0 *= 0.72;
                        self.v.2 *= 0.72;
                        for rv in &mut self.rot_vel {
                            *rv *= 0.7;
                        }
                    }
                    FloorMode::Splat if self.p.1 <= b.floor_y => {
                        self.p.1 = b.floor_y + 0.002;
                        self.v = V::default();
                        self.rot[0] = 0.0;
                        self.rot[2] = 0.0;
                        self.rot_vel = [0.0; 3];
                        self.splatted = true;
                    }
                    _ => {}
                }
            }
            self.tick += 1;
        }
        hit
    }
    /// Position at `age` seconds, extrapolated from the last whole tick.
    fn position(&self, age: f64) -> V {
        if self.splatted {
            self.p
        } else {
            self.p + self.v * (age - self.tick as f64 * DT)
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FlashMode {
    Invert,
    BwSilhouette,
    Flash,
}
#[derive(Clone)]
pub enum ImpactKind {
    Flash {
        mode: FlashMode,
        strength: f64,
        threshold: f64,
        contrast: f64,
        tint: Option<V>,
        hero_invert: bool,
    },
    Shockwave {
        center: Option<[f64; 2]>,
        resolved_pos: Option<V>,
        strength: f64,
        radius_start: f64,
        radius_end: f64,
        ring_width: f64,
        ca: f64,
    },
}
#[derive(Clone)]
pub struct ImpactInstance {
    pub start_frame: usize,
    pub duration_frames: usize,
    pub kind: ImpactKind,
}
pub struct GhostTrail {
    pub actor: usize,
    pub t0: f64,
    pub t1: f64,
    pub active_frames: Option<Vec<bool>>,
    pub step_frames: usize,
    pub count: usize,
    pub tint: V,
    pub end_tint: V,
    pub intensity: f64,
    pub opacity: f64,
    pub fade_power: f64,
    pub rim_boost: f64,
    pub add: bool,
    pub match_meshes: Vec<String>,
}
impl GhostTrail {
    pub fn active_at(&self, frame: usize, start: usize, vfx_t: f64) -> bool {
        if let Some(mask) = &self.active_frames {
            frame >= start && mask.get(frame - start).copied().unwrap_or(false)
        } else {
            vfx_t >= self.t0 - 1e-12 && vfx_t <= self.t1 + 1e-12
        }
    }
}
struct TriggerEvent {
    frame: usize,
    vfx_t: f64,
    pos: Option<V>,
    bone: Option<usize>,
}
struct ResolvedTrigger {
    kind: &'static str,
    active_frames: Vec<bool>,
    events: Vec<TriggerEvent>,
}
struct TriggerRecord {
    source: &'static str,
    kind: &'static str,
    frames: Vec<usize>,
}
#[derive(Clone, Copy)]
struct Particle {
    pos: V,
    vel: V,
    rot: [f64; 3],
    splatted: bool,
    scale_u: f64,
    u: f64,
    emitter: usize,
    seed: u32,
}
struct Birth {
    time: f64,
    origin: Option<usize>,
    pos: V,
    velocity: V,
    rot: [f64; 3],
    rot_vel: [f64; 3],
    scale_u: f64,
    floor_mode: FloorMode,
    floor_y: f64,
    bounce: f64,
    life: f64,
    drag: f64,
    gravity: f64,
    emitter: usize,
    seed: u32,
}
pub struct Effects {
    pub points: Vec<Request>,
    pub ghost_trails: Vec<GhostTrail>,
    pub impacts: Vec<ImpactInstance>,
    textures: Vec<Texture>,
    particle_models: Vec<(Arc<crate::model::Model>, Option<Materials>)>,
    trails: Vec<Trail>,
    emitters: Vec<Emitter>,
    births: Vec<Birth>,
    frames: Vec<Vec<Particle>>,
    trigger_records: Vec<TriggerRecord>,
    // particles born (sub-emitter children included) and seconds spent in `simulate`
    born: usize,
    sim_s: f64,
}
pub(crate) struct MeshParticleInstance {
    pub model_idx: usize,
    pub transform: M,
    pub color: [f64; 3],
    pub opacity: f64,
    pub unlit: bool,
}
impl Effects {
    pub(crate) fn textures(&self) -> &[Texture] {
        &self.textures
    }
    pub(crate) fn particle_models(&self) -> &[(Arc<crate::model::Model>, Option<Materials>)] {
        &self.particle_models
    }
    pub(crate) fn mesh_instances(&self, i: usize) -> Vec<MeshParticleInstance> {
        let mut out = Vec::new();
        for p in self.frames.get(i).into_iter().flatten() {
            let e = &self.emitters[p.emitter];
            let Kind::Mesh(mp) = e.kind else {
                continue;
            };
            let s = mp.scale_range[0] + (mp.scale_range[1] - mp.scale_range[0]) * p.scale_u;
            let q_axis = |axis: V, ang: f64| {
                let (sn, cs) = (0.5 * ang).sin_cos();
                Q(axis * sn, cs)
            };
            let (rot, scale) = if p.splatted {
                (
                    q_axis(V::Y, p.rot[1]),
                    V(
                        s * mp.splat_scale[0],
                        s * mp.splat_scale[1],
                        s * mp.splat_scale[2],
                    ),
                )
            } else {
                let spin_q = q_axis(V::Y, p.rot[1])
                    * q_axis(V(1., 0., 0.), p.rot[0])
                    * q_axis(V(0., 0., 1.), p.rot[2]);
                let q = if mp.align_velocity && p.vel.len() > 1e-4 {
                    Q::arc(V::Y, p.vel.unit()) * spin_q
                } else {
                    spin_q
                };
                (q, V(s, s, s))
            };
            let color = e.paint.colors[0].lerp(e.paint.colors[1], p.u).a();
            let opacity = (e.paint.opacity * (1.0 - p.u)).clamp(0.0, 1.0);
            out.push(MeshParticleInstance {
                model_idx: mp.model_idx,
                transform: Tr {
                    t: p.pos,
                    q: rot,
                    s: scale,
                }
                .mat(),
                color,
                opacity,
                unlit: mp.unlit,
            });
        }
        out
    }
}
fn spawn_children(subs: &[SubEmitter], on: SubOn, hit: &Hit, parent: &Birth, out: &mut Vec<Birth>) {
    for (index, sub) in subs.iter().enumerate().filter(|(_, s)| s.on == on) {
        // Seed from the parent's seed and the (sub-emitter, event kind) pair: same input, same children.
        let mut seed = parent.seed
            ^ (index as u32 + 1).wrapping_mul(0x9e37_79b9)
            ^ (on as u32 + 1).wrapping_mul(0x85eb_ca6b);
        if random(&mut seed) >= sub.probability {
            continue;
        }
        let dir = if sub.follow_normal {
            hit.normal
        } else {
            sub.dir
        };
        for _ in 0..sub.count {
            let velocity = velocity(&mut seed, dir, sub.spread, sub.speed)
                + hit.velocity * sub.inherit_velocity;
            out.push(Birth {
                time: hit.time,
                origin: None,
                pos: hit.pos,
                velocity,
                rot: [0.; 3],
                rot_vel: [0.; 3],
                scale_u: 0.,
                floor_mode: FloorMode::None,
                floor_y: 0.,
                bounce: 0.,
                life: sub.life,
                drag: sub.drag,
                gravity: sub.gravity,
                emitter: sub.emitter,
                seed,
            });
        }
    }
}
/// Every particle emitter in document order; a sub-emitter's child follows its parent together
/// with the sub-emitter entry that spawns it.
fn particle_entries(j: &J) -> R<Vec<(&J, Option<&J>)>> {
    let mut out = Vec::new();
    for e in j["vfx_particles"].list()? {
        out.push((e, None));
        for sub in e["sub_emitters"].list()? {
            out.push((&sub["emitter"], Some(sub)));
        }
    }
    Ok(out)
}
fn reserve(budget: &mut usize, bytes: usize) -> R<()> {
    *budget = budget
        .checked_sub(bytes)
        .ok_or("VFX snapshots exceed working memory estimate")?;
    Ok(())
}
fn random(seed: &mut u32) -> f64 {
    *seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
    f64::from(*seed) / 4294967296.
}
fn velocity(seed: &mut u32, dir: V, spread: f64, speed: f64) -> V {
    let theta = random(seed) * std::f64::consts::TAU;
    let cos = 1. - random(seed) * (1. - spread.cos());
    let axis = dir.perp();
    (dir * cos + (axis * theta.cos() + dir.cross(axis) * theta.sin()) * (1. - cos * cos).sqrt())
        * (speed * (0.65 + 0.7 * random(seed)))
}
#[allow(clippy::too_many_arguments)]
fn evaluate_trigger(
    trig: &J,
    default_actor: usize,
    default_bone: Option<usize>,
    default_offset: V,
    start: usize,
    end: usize,
    fps: f64,
    clock: &Clock,
    resolve: &impl Fn(usize, Option<&str>) -> R<Option<usize>>,
    sample_world: &impl Fn(usize, Option<usize>, V, f64) -> V,
    auto_bones: &impl Fn(usize) -> Vec<usize>,
) -> R<ResolvedTrigger> {
    let kind_s = trig["kind"].s()?;
    let actor = trig["actor"].opt_u(default_actor)?;
    let offset = vector(&trig["offset"], default_offset)?;
    let n_frames = end - start + 1;
    let mut active_frames = vec![false; n_frames];
    let mut events = Vec::new();
    let vfx_time = |f: usize| -> f64 {
        if clock.has_speed_ramp() {
            clock.at(f as f64 / fps)
        } else {
            f as f64 / fps
        }
    };
    let sim_time = |f: usize| -> f64 { clock.at(f as f64 / fps) };

    match kind_s {
        "on_contact" => {
            let mut bones: Vec<usize> = Vec::new();
            if trig["bones"] != J::Null {
                for item in trig["bones"].items()? {
                    if let Some(b) = resolve(actor, Some(item.s()?))? {
                        bones.push(b);
                    }
                }
            } else if trig["bone"] != J::Null {
                if let Some(b) = resolve(actor, Some(trig["bone"].s()?))? {
                    bones.push(b);
                }
            } else if let Some(b) = default_bone {
                bones.push(b);
            } else {
                bones = auto_bones(actor);
            }
            if bones.is_empty() {
                return fail("on_contact trigger could not resolve any contact bones");
            }
            let height = trig["height"].opt_f(0.045)?;
            let max_speed = trig["speed"].opt_f(1.2)?;
            let edge = trig["edge"].s().unwrap_or("enter");
            if !matches!(edge, "enter" | "stay") {
                return fail("on_contact trigger edge must be enter or stay");
            }
            let cooldown_s = trig["cooldown_s"].opt_f(0.12)?;
            for b in bones {
                let mut pts = Vec::with_capacity(n_frames);
                let mut ts = Vec::with_capacity(n_frames);
                for f in start..=end {
                    let st = sim_time(f);
                    ts.push(st);
                    pts.push(sample_world(actor, Some(b), offset, st));
                }
                let ground = if trig["ground"] != J::Null {
                    trig["ground"].f()?
                } else {
                    let mut ys: Vec<f64> = pts.iter().map(|p| p.1).collect();
                    ys.sort_by(f64::total_cmp);
                    ys[(ys.len() - 1) / 20]
                };
                let mut prev_on = false;
                let mut last_fire_t = -1e9_f64;
                for i in 0..n_frames {
                    let f = start + i;
                    let dt = if i > 0 {
                        (ts[i] - ts[i - 1]).max(0.0)
                    } else {
                        0.0
                    };
                    let spd = if i > 0 && dt > 1e-6 {
                        (pts[i] - pts[i - 1]).len() / dt
                    } else {
                        0.0
                    };
                    let on = (pts[i].1 - ground) <= height && spd <= max_speed;
                    if on {
                        active_frames[i] = true;
                        let fire_edge = if edge == "stay" { on } else { !prev_on };
                        let cur_t = f as f64 / fps;
                        if fire_edge && (cur_t - last_fire_t) >= cooldown_s - 1e-9 {
                            last_fire_t = cur_t;
                            events.push(TriggerEvent {
                                frame: f,
                                vfx_t: vfx_time(f),
                                pos: Some(pts[i]),
                                bone: Some(b),
                            });
                        }
                    }
                    prev_on = on;
                }
            }
            events.sort_by_key(|e| (e.frame, e.bone.unwrap_or(usize::MAX)));
            Ok(ResolvedTrigger {
                kind: "on_contact",
                active_frames,
                events,
            })
        }
        "on_hitstop" => {
            let offset_frames = trig["offset_frames"].opt_f(0.)?.round() as isize;
            let filter_idx = (trig["index"] != J::Null)
                .then(|| trig["index"].u())
                .transpose()?;
            let bone = if trig["bone"] != J::Null {
                resolve(actor, Some(trig["bone"].s()?))?
            } else {
                default_bone
            };
            for (idx, &(s, d)) in clock.stops().iter().enumerate() {
                if filter_idx.is_some_and(|want| want != idx) {
                    continue;
                }
                let f_entry = ((s * fps).round() as isize + offset_frames).max(0) as usize;
                let f_exit = (((s + d) * fps).floor() as isize + offset_frames)
                    .max(f_entry as isize) as usize;
                for f in f_entry.max(start)..=f_exit.min(end) {
                    active_frames[f - start] = true;
                }
                if f_entry >= start && f_entry <= end {
                    let pos = bone.map(|b| sample_world(actor, Some(b), offset, sim_time(f_entry)));
                    events.push(TriggerEvent {
                        frame: f_entry,
                        vfx_t: vfx_time(f_entry),
                        pos,
                        bone,
                    });
                }
            }
            Ok(ResolvedTrigger {
                kind: "on_hitstop",
                active_frames,
                events,
            })
        }
        "bone_speed_above" => {
            let threshold = trig["threshold"].f()?;
            if !threshold.is_finite() || threshold <= 0.0 {
                return fail("bone_speed_above threshold must be positive");
            }
            let hyst = trig["hysteresis"].opt_f(0.85)?;
            let min_frames = trig["min_frames"].opt_u(1)?.max(1);
            let bone = if trig["bone"] != J::Null {
                resolve(actor, Some(trig["bone"].s()?))?
            } else {
                default_bone
            };
            let Some(b) = bone else {
                return fail("bone_speed_above trigger requires a bone");
            };
            let mut pts = Vec::with_capacity(n_frames);
            let mut ts = Vec::with_capacity(n_frames);
            for f in start..=end {
                let st = sim_time(f);
                ts.push(st);
                pts.push(sample_world(actor, Some(b), offset, st));
            }
            let mut active = false;
            let exit_thresh = threshold * hyst;
            for i in 1..n_frames {
                let dt = (ts[i] - ts[i - 1]).max(0.0);
                if dt > 1e-6 {
                    let spd = (pts[i] - pts[i - 1]).len() / dt;
                    if !active && spd >= threshold {
                        active = true;
                    } else if active && spd < exit_thresh {
                        active = false;
                    }
                }
                active_frames[i] = active;
            }
            // Enforce min_frames contiguous run duration
            let mut i = 0usize;
            while i < n_frames {
                if active_frames[i] {
                    let j0 = i;
                    while i < n_frames && active_frames[i] {
                        i += 1;
                    }
                    if i - j0 < min_frames {
                        for flag in &mut active_frames[j0..i] {
                            *flag = false;
                        }
                    } else {
                        let f = start + j0;
                        events.push(TriggerEvent {
                            frame: f,
                            vfx_t: vfx_time(f),
                            pos: Some(pts[j0]),
                            bone: Some(b),
                        });
                    }
                } else {
                    i += 1;
                }
            }
            Ok(ResolvedTrigger {
                kind: "bone_speed_above",
                active_frames,
                events,
            })
        }
        other => fail(&format!("unknown VFX trigger kind '{other}'")),
    }
}

impl Effects {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        j: &J,
        start: usize,
        end: usize,
        fps: f64,
        clock: &Clock,
        budget: &mut usize,
        resolve: impl Fn(usize, Option<&str>) -> R<Option<usize>>,
        sample_world: impl Fn(usize, Option<usize>, V, f64) -> V,
        auto_bones: impl Fn(usize) -> Vec<usize>,
    ) -> R<Self> {
        let mut fx = Self {
            points: vec![],
            ghost_trails: vec![],
            impacts: vec![],
            textures: vec![],
            particle_models: vec![],
            trails: vec![],
            emitters: vec![],
            births: vec![],
            frames: vec![],
            trigger_records: vec![],
            born: 0,
            sim_s: 0.0,
        };
        let mut particle_model_map: std::collections::BTreeMap<String, usize> =
            std::collections::BTreeMap::new();
        let mut textures = std::collections::BTreeMap::new();
        let limit = j["texture_max"].opt_u(512)?;
        for c in j["vfx_trails"]
            .list()?
            .iter()
            .chain(j["ribbon_trails"].list()?)
            .chain(j["vfx_particles"].list()?)
        {
            // Sub-emitter children may not set texture (rejected in validate), so they need no entry.
            if let Ok(path) = c["texture"].s()
                && !textures.contains_key(path)
            {
                textures.insert(path, fx.textures.len());
                fx.textures
                    .push(Texture::sprite(std::path::Path::new(path), limit, budget)?);
            }
        }
        let texture = |j: &J| j["texture"].s().ok().and_then(|p| textures.get(p).copied());
        let anchor = |actor: usize, bone: Option<&str>, offset: V| -> R<Anchor> {
            Ok(Anchor {
                actor,
                bone: resolve(actor, bone)?,
                offset,
            })
        };
        let point =
            |points: &mut Vec<Request>, a: &Anchor, t: f64, budget: &mut usize| -> R<usize> {
                reserve(budget, 2 * size_of::<Request>() + size_of::<usize>())?;
                points.push(Request {
                    actor: a.actor,
                    bone: a.bone,
                    t,
                    offset: a.offset,
                    pos: V::default(),
                    frame: Tr::default().mat(),
                });
                Ok(points.len() - 1)
            };
        for (tr, is_ribbon) in j["vfx_trails"]
            .list()?
            .iter()
            .map(|t| (t, false))
            .chain(j["ribbon_trails"].list()?.iter().map(|t| (t, true)))
        {
            let actor = tr["actor"].opt_u(0)?;
            let bone = tr["bone"].s().ok();
            let base_name = tr["from_bone"]
                .s()
                .ok()
                .or(bone)
                .ok_or("trail needs bone or both endpoints")?;
            let tip_name = tr["to_bone"]
                .s()
                .ok()
                .or(bone)
                .ok_or("trail needs bone or both endpoints")?;
            let default_tip_offset = if tr["to_bone"] != J::Null && tip_name != base_name {
                V::default()
            } else {
                V(0., 0.9, 0.)
            };
            let base = anchor(
                actor,
                Some(base_name),
                vector(&tr["base_offset"], V::default())?,
            )?;
            let tip = anchor(
                actor,
                Some(tip_name),
                vector(&tr["tip_offset"], default_tip_offset)?,
            )?;
            let t0 = tr["t0"].opt_f(0.)?;
            let t1 = tr["t1"].opt_f(f64::INFINITY)?;
            if t1 < t0 {
                return fail("trail t1 precedes t0");
            }
            let history = if is_ribbon {
                tr["lifetime_frames"].opt_u(8)? as f64 / fps
            } else {
                tr["trail_s"].opt_f(0.16)?
            };
            let hz = if is_ribbon {
                tr["sample_fps"].opt_f(fps)?
            } else {
                (fps * tr["samples"].opt_u(4)? as f64).max(120.)
            };
            let ribbon = if is_ribbon {
                Some(RibbonParams {
                    subdivisions: tr["subdivisions"].opt_u(4)?,
                    width: RibbonCurve::parse(&tr["width_curve"])?,
                    alpha: RibbonCurve::parse(&tr["alpha_curve"])?,
                })
            } else {
                None
            };
            // shared by vfx_trails (0..1 in the schema) and ribbon_trails (HDR)
            let (space, field) = if is_ribbon {
                (Space::LinearHdr(f64::INFINITY), "ribbon_trails")
            } else {
                (Space::Unit01, "vfx_trails")
            };
            let base_rgb = color::parse_or(
                &tr["color"],
                space,
                &format!("{field}.color"),
                [0.4, 0.85, 1.],
            )?;
            let tip_rgb = color::parse_or(
                &tr["tip_color"],
                space,
                &format!("{field}.tip_color"),
                base_rgb,
            )?;
            let mut paint = Paint::new(
                tr,
                [V::from(base_rgb), V::from(tip_rgb)],
                2.5,
                true,
                texture(tr),
            )?;
            paint.opacity = tr["opacity"].opt_f(0.85)?;

            let vfx_time = |f: usize| -> f64 {
                if clock.has_speed_ramp() {
                    clock.at(f as f64 / fps)
                } else {
                    f as f64 / fps
                }
            };
            let spans: Vec<(f64, f64)> = if tr["trigger"] != J::Null {
                let res = evaluate_trigger(
                    &tr["trigger"],
                    actor,
                    tip.bone,
                    tip.offset,
                    start,
                    end,
                    fps,
                    clock,
                    &resolve,
                    &sample_world,
                    &auto_bones,
                )?;
                let mut runs = Vec::new();
                let mut fired = Vec::new();
                let mut i = 0;
                while i < res.active_frames.len() {
                    if res.active_frames[i] {
                        let a = i;
                        while i < res.active_frames.len() && res.active_frames[i] {
                            i += 1;
                        }
                        let fa = start + a;
                        let fb = start + i - 1;
                        fired.push(fa);
                        let from = vfx_time(fa).max(t0);
                        let to = vfx_time(fb).min(t1);
                        if from <= to {
                            runs.push((from, to));
                        }
                    } else {
                        i += 1;
                    }
                }
                fx.trigger_records.push(TriggerRecord {
                    source: "vfx_trail",
                    kind: res.kind,
                    frames: fired,
                });
                runs
            } else {
                let from_t = vfx_time(start);
                let to_t = vfx_time(end);
                vec![((from_t - history).max(t0), to_t.min(t1))]
            };

            for (from, to) in spans {
                let first = fx.points.len();
                if from <= to {
                    let a = (from * hz).ceil() as usize;
                    let b = (to * hz).floor() as usize;
                    for k in a..=b {
                        let t = k as f64 / hz;
                        point(&mut fx.points, &base, t, budget)?;
                        point(&mut fx.points, &tip, t, budget)?;
                    }
                }
                fx.trails.push(Trail {
                    first,
                    count: (fx.points.len() - first) / 2,
                    history,
                    paint,
                    ribbon,
                });
            }
        }
        let mut parent = 0;
        for (e, link) in particle_entries(j)? {
            let name = e["kind"].s()?;
            let down = matches!(name, "bolt" | "rain");
            let dir = vector(&e["dir"], if down { -V::Y } else { V::Y })?.unit();
            let kind = match name {
                "sparks" => Kind::Sparks,
                "dust" => Kind::Dust,
                "embers" => Kind::Embers,
                "rain" => Kind::Rain,
                "ring" => Kind::Ring,
                "smoke" => Kind::Smoke {
                    alpha_erosion: e["alpha_erosion"].opt_f(0.72)?,
                },
                "ink_puff" => Kind::InkPuff {
                    alpha_erosion: e["alpha_erosion"].opt_f(0.85)?,
                    ink_edge: e["ink_edge"].opt_f(0.55)?,
                },
                "decal" => Kind::Decal {
                    rotation: e["rotation_deg"].opt_f(0.)?.to_radians(),
                    spin: e["spin_deg_s"].opt_f(0.)?.to_radians(),
                },
                "bolt" => {
                    if e["target"] != J::Null && (e["dir"] != J::Null || e["length"] != J::Null) {
                        return fail("bolt needs target or dir/length");
                    }
                    let sub_branches = e["sub_branches"].opt_u(0)?;
                    let min_px_width = e["min_px_width"].opt_f(0.0)?;
                    let taper_over_life = e["taper_over_life"].opt_f(0.0)?;
                    let sway_amp = e["sway_amp"].opt_f(0.0)?;
                    let sway_hz = e["sway_hz"].opt_f(2.5)?;
                    if sub_branches > 4
                        || !(0.0..=4.0).contains(&min_px_width)
                        || !(0.0..=0.95).contains(&taper_over_life)
                        || !(0.0..=2.0).contains(&sway_amp)
                        || !(0.0..=30.0).contains(&sway_hz)
                    {
                        return fail("invalid bolt parameters");
                    }
                    Kind::Bolt(Bolt {
                        target: (e["target"] != J::Null)
                            .then(|| e["target"].numbers::<3>())
                            .transpose()?,
                        direction: (dir * e["length"].opt_f(3.)?).a(),
                        jitter: e["jitter"].opt_f(0.22)?,
                        branches: e["branches"].opt_u(3)?,
                        sub_branches,
                        flicker: e["flicker_hz"].opt_f(24.)?,
                        min_px_width,
                        taper_over_life,
                        sway_amp,
                        sway_hz,
                    })
                }
                "mesh" => {
                    let mpath = e["model"]
                        .s()
                        .map_err(|_| "mesh particle requires model path")?;
                    let model_idx = if let Some(&idx) = particle_model_map.get(mpath) {
                        idx
                    } else {
                        let model =
                            Arc::new(crate::model::Model::load(std::path::Path::new(mpath))?);
                        reserve(budget, model.footprint())?;
                        let paint = if j["appearance"].s().unwrap_or("material") == "material" {
                            let m = Materials::load_budget(&model, j, (*budget / 2).min(64 << 20))?;
                            reserve(budget, m.footprint())?;
                            Some(m)
                        } else {
                            None
                        };
                        let idx = fx.particle_models.len();
                        fx.particle_models.push((model, paint));
                        particle_model_map.insert(mpath.to_owned(), idx);
                        idx
                    };
                    let scale_range = if e["scale_range"] != J::Null {
                        e["scale_range"].numbers::<2>()?
                    } else {
                        [0.04, 0.12]
                    };
                    if scale_range.iter().any(|&v| !v.is_finite() || v <= 0.0) {
                        return fail("mesh particle scale_range must be positive");
                    }
                    let spin_deg = e["spin_deg"].opt_f(180.0)?;
                    let floor_mode = match e["floor_mode"].s().unwrap_or("none") {
                        "none" => FloorMode::None,
                        "bounce" => FloorMode::Bounce,
                        "splat" => FloorMode::Splat,
                        other => {
                            return fail(&format!("unknown mesh particle floor_mode '{other}'"));
                        }
                    };
                    let floor_y = e["floor_y"].opt_f(j["floor_y"].opt_f(0.0)?)?;
                    let splat_scale = if e["splat_scale"] != J::Null {
                        e["splat_scale"].numbers::<3>()?
                    } else {
                        [1.8, 0.12, 1.8]
                    };
                    if splat_scale.iter().any(|&v| !v.is_finite() || v <= 0.0) {
                        return fail("mesh particle splat_scale must be positive");
                    }
                    let bounce = e["bounce"].opt_f(0.35)?;
                    if !bounce.is_finite() || !(0.0..=1.0).contains(&bounce) {
                        return fail("mesh particle bounce must be in 0..=1");
                    }
                    let align_velocity = e["align_velocity"] != J::Bool(false);
                    let unlit = e["unlit"] != J::Bool(false);
                    Kind::Mesh(MeshParticle {
                        model_idx,
                        scale_range,
                        spin_deg,
                        floor_mode,
                        floor_y,
                        splat_scale,
                        bounce,
                        align_velocity,
                        unlit,
                    })
                }
                _ => return fail("unknown particle kind"),
            };
            let rain = kind == Kind::Rain;
            let ring = kind == Kind::Ring;
            let dust = kind == Kind::Dust;
            let smoke = matches!(kind, Kind::Smoke { .. });
            let ink_puff = matches!(kind, Kind::InkPuff { .. });
            let bolt = matches!(kind, Kind::Bolt(_));
            let decal = matches!(kind, Kind::Decal { .. });
            let is_mesh = matches!(kind, Kind::Mesh(_));
            let stationary = ring || bolt || decal;
            let add = !rain && !dust && !decal && !smoke && !ink_puff && !is_mesh;
            let has_pos = e["pos"] != J::Null;
            let has_attach = e["attach"] != J::Null;
            let has_trig = e["trigger"] != J::Null;
            if link.is_none() && has_pos && has_attach {
                return fail("particle cannot specify both pos and attach");
            }
            if link.is_none() && !has_pos && !has_attach && !has_trig {
                return fail("particle needs pos, attach, or trigger");
            }
            let pos = vector(&e["pos"], V::default())?;
            let at = &e["attach"];
            let attached = if has_attach {
                Some(anchor(
                    at["actor"].opt_u(0)?,
                    at["bone"].s().ok(),
                    vector(&at["offset"], V::default())?,
                )?)
            } else {
                None
            };
            let dir_space = match (&e["dir_space"], has_attach) {
                (J::Null, _) => DirSpace::Attach,
                (_, false) => return fail("particle dir_space needs attach"),
                (s, true) => match s.s()? {
                    "attach" => DirSpace::Attach,
                    "world" => DirSpace::World,
                    other => return fail(&format!("unknown particle dir_space '{other}'")),
                },
            };
            let colors = if e["color"] != J::Null {
                let v = e["color"].items()?;
                let pick = |i: usize| color::parse(&v[i], Space::Unit01, "vfx_particles.color");
                [V::from(pick(0)?), V::from(pick(1)?)]
            } else if decal || bolt {
                [V(1., 1., 1.); 2]
            } else if is_mesh {
                [V(0.04, 0.04, 0.045); 2]
            } else if rain {
                [V(0.7, 0.8, 1.); 2]
            } else if dust {
                [V(0.7, 0.55, 0.4); 2]
            } else if smoke {
                [V(0.78, 0.78, 0.80), V(0.42, 0.44, 0.48)]
            } else if ink_puff {
                [V(0.05, 0.05, 0.07), V(0.16, 0.17, 0.20)]
            } else {
                [V(1., 0.9, 0.45), V(1., 0.25, 0.04)]
            };
            let normal = if e["normal"] != J::Null {
                Some(vector(&e["normal"], V::Y)?.unit())
            } else {
                None
            };
            if dir.len() < 0.99 || normal.is_some_and(|v| v.len() < 0.99) {
                return fail("particle direction and normal must be nonzero");
            }
            let size = if e["size"] != J::Null {
                e["size"].numbers()?
            } else if ring || decal {
                [0.04, 0.8]
            } else if smoke {
                [0.12, 0.48]
            } else if ink_puff {
                [0.08, 0.42]
            } else if dust {
                [0.04, 0.16]
            } else {
                [0.025, 0.009]
            };
            let soft_depth = e["soft_depth"].opt_f(if smoke {
                0.35
            } else if ink_puff {
                0.28
            } else {
                0.0
            })?;
            let emitter = fx.emitters.len();
            let life = e["life_s"].opt_f(if smoke {
                0.85
            } else if ink_puff {
                0.65
            } else {
                0.45
            })?;
            let default_bright = if add {
                3.
            } else if decal || ink_puff || is_mesh {
                1.
            } else {
                0.6
            };
            let mut paint = Paint::new(e, colors, default_bright, add, texture(e))?;
            if e["opacity"] == J::Null {
                if smoke {
                    paint.opacity = 0.72;
                } else if ink_puff {
                    paint.opacity = 0.88;
                }
            }
            let collision = if link.is_none()
                && e["sub_emitters"]
                    .list()?
                    .iter()
                    .map(|s| SubOn::parse(&s["on"]))
                    .collect::<R<Vec<_>>>()?
                    .contains(&SubOn::Collision)
            {
                let aabb = &e["collide_aabb"];
                Some(Collision {
                    floor_y: e["floor_y"].opt_f(j["floor_y"].opt_f(0.0)?)?,
                    aabb: (*aabb != J::Null)
                        .then(|| -> R<[V; 2]> {
                            Ok([
                                aabb["min"].numbers::<3>()?.into(),
                                aabb["max"].numbers::<3>()?.into(),
                            ])
                        })
                        .transpose()?,
                })
            } else {
                None
            };
            if link.is_none() {
                parent = emitter;
            }
            fx.emitters.push(Emitter {
                life,
                kind,
                size,
                normal,
                dir_space,
                soft_depth,
                paint,
                subs: Vec::new(),
                collision,
            });
            let t0 = e["t0"].opt_f(0.)?;
            let t1 = e["t1"].opt_f(t0)?.max(t0);
            let burst_span = t1 - t0;
            let count = e["count"].opt_u(if stationary { 1 } else { 24 })?;
            let base_seed = e["seed"].opt_u(0)? as u32;
            let spread = e["spread_deg"]
                .opt_f(if rain { 4. } else { 55. })?
                .to_radians();
            let speed = e["speed"].opt_f(if stationary {
                0.
            } else if smoke {
                0.55
            } else if ink_puff {
                0.95
            } else if dust {
                0.45
            } else {
                2.5
            })?;
            let gravity = e["gravity"].opt_f(if kind == Kind::Sparks {
                -5.
            } else if is_mesh {
                -9.8
            } else if smoke {
                0.25
            } else if ink_puff {
                0.05
            } else {
                0.
            })?;
            let drag = e["drag"].opt_f(if smoke {
                1.4
            } else if ink_puff {
                2.2
            } else {
                0.6
            })?;

            let child_life = e["sub_emitters"]
                .list()?
                .iter()
                .try_fold(0.0_f64, |max, sub| -> R<f64> {
                    Ok(max.max(sub["emitter"]["life_s"].opt_f(0.85)?))
                })?;

            if let Some(spec) = link {
                let on = SubOn::parse(&spec["on"])?;
                fx.emitters[parent].subs.push(SubEmitter {
                    on,
                    emitter,
                    count: spec["count"].opt_u(count)?,
                    inherit_velocity: spec["inherit_velocity"].opt_f(0.)?,
                    probability: spec["probability"].opt_f(1.)?,
                    dir,
                    follow_normal: on == SubOn::Collision && e["dir"] == J::Null,
                    spread,
                    speed,
                    gravity,
                    drag,
                    life,
                });
                continue;
            }
            let bursts: Vec<(f64, Option<V>, u32)> = if has_trig {
                let res = evaluate_trigger(
                    &e["trigger"],
                    attached.as_ref().map_or(0, |a| a.actor),
                    attached.as_ref().and_then(|a| a.bone),
                    attached.as_ref().map_or(V::default(), |a| a.offset),
                    if child_life > 0. { 0 } else { start },
                    end,
                    fps,
                    clock,
                    &resolve,
                    &sample_world,
                    &auto_bones,
                )?;
                let fired_frames: Vec<usize> = res.events.iter().map(|ev| ev.frame).collect();
                fx.trigger_records.push(TriggerRecord {
                    source: "vfx_particle",
                    kind: res.kind,
                    frames: fired_frames,
                });
                let mut out = Vec::new();
                for (ev_i, ev) in res.events.into_iter().enumerate() {
                    let ev_pos = if has_pos {
                        Some(pos)
                    } else if has_attach {
                        None
                    } else if let Some(ep) = ev.pos {
                        Some(ep)
                    } else {
                        return fail(
                            "triggered particle needs pos, attach, or a trigger with contact/bone position",
                        );
                    };
                    let ev_seed =
                        base_seed ^ ((ev_i as u32).wrapping_add(1).wrapping_mul(0x9e3779b9));
                    out.push((ev.vfx_t, ev_pos, ev_seed));
                }
                out
            } else {
                vec![(t0, Some(pos), base_seed)]
            };

            for (bt0, bpos_opt, seed_init) in bursts {
                let mut seed = seed_init;
                let bt1 = bt0 + burst_span;
                for k in 0..count {
                    let time =
                        bt0 + (bt1 - bt0) * (k as f64 / (count.saturating_sub(1).max(1) as f64));
                    let velocity = velocity(&mut seed, dir, spread, speed);
                    let out_bounds = if clock.has_speed_ramp() {
                        clock
                            .active_frames(start, end, fps, time, time + life + child_life)
                            .is_none()
                    } else {
                        time > end as f64 / fps || time + life + child_life < start as f64 / fps
                    };
                    if out_bounds {
                        continue;
                    }
                    reserve(budget, 2 * size_of::<Birth>())?;
                    let origin = if let Some(a) = &attached {
                        if bolt {
                            let Some((first, last)) = (if clock.has_speed_ramp() {
                                clock.active_frames(
                                    if child_life > 0. { 0 } else { start },
                                    end,
                                    fps,
                                    time,
                                    time + life,
                                )
                            } else {
                                let first = (if child_life > 0. { 0 } else { start })
                                    .max((time * fps).ceil() as usize);
                                let last = end.min(((time + life) * fps).floor() as usize);
                                (first <= last).then_some((first, last))
                            }) else {
                                continue;
                            };
                            let index = fx.points.len();
                            for frame in first..=last {
                                let sample_t = if clock.has_speed_ramp() {
                                    clock.at(frame as f64 / fps)
                                } else {
                                    frame as f64 / fps
                                };
                                point(&mut fx.points, a, sample_t, budget)?;
                            }
                            Some(index)
                        } else {
                            Some(point(&mut fx.points, a, time, budget)?)
                        }
                    } else {
                        None
                    };
                    let (rot, rot_vel, scale_u, floor_mode, floor_y, bounce) =
                        if let Kind::Mesh(mp) = kind {
                            let sr = mp.spin_deg.to_radians();
                            let r = [
                                random(&mut seed) * std::f64::consts::TAU,
                                random(&mut seed) * std::f64::consts::TAU,
                                random(&mut seed) * std::f64::consts::TAU,
                            ];
                            let rv = [
                                (random(&mut seed) * 2.0 - 1.0) * sr,
                                (random(&mut seed) * 2.0 - 1.0) * sr,
                                (random(&mut seed) * 2.0 - 1.0) * sr,
                            ];
                            (
                                r,
                                rv,
                                random(&mut seed),
                                mp.floor_mode,
                                mp.floor_y,
                                mp.bounce,
                            )
                        } else {
                            ([0.0; 3], [0.0; 3], 0.0, FloorMode::None, 0.0, 0.0)
                        };
                    fx.births.push(Birth {
                        time,
                        origin,
                        seed,
                        pos: bpos_opt.unwrap_or_default(),
                        velocity,
                        rot,
                        rot_vel,
                        scale_u,
                        floor_mode,
                        floor_y,
                        bounce,
                        life,
                        gravity,
                        drag,
                        emitter,
                    });
                }
            }
        }
        for gt in j["ghost_trail"].list()? {
            let actor = gt["actor"].opt_u(0)?;
            let t0 = gt["t0"].opt_f(0.)?;
            let t1 = gt["t1"].opt_f(f64::INFINITY)?;
            if t1 < t0 {
                return fail("ghost_trail t1 precedes t0");
            }
            let step_frames = gt["step_frames"].opt_u(2)?.max(1);
            let count = gt["count"].opt_u(4)?.clamp(1, 16);
            let hdr = Space::LinearHdr(5.);
            let tint = V::from(color::parse_or(
                &gt["tint"],
                hdr,
                "ghost_trail.tint",
                [0.25, 0.65, 1.0],
            )?);
            let end_tint = V::from(color::parse_or(
                &gt["end_tint"],
                hdr,
                "ghost_trail.end_tint",
                (tint * 0.5).a(),
            )?);
            let intensity = gt["intensity"].opt_f(1.2)?;
            let opacity = gt["opacity"].opt_f(0.55)?;
            let fade_power = gt["fade_power"].opt_f(1.4)?;
            let rim_boost = gt["rim_boost"].opt_f(0.6)?;
            let add = gt["blend"].s().is_ok_and(|s| s == "add");
            let mut match_meshes = Vec::new();
            for m in gt["match_meshes"].list()? {
                match_meshes.push(m.s()?.to_string());
            }
            let active_frames = if gt["trigger"] != J::Null {
                let res = evaluate_trigger(
                    &gt["trigger"],
                    actor,
                    None,
                    V::default(),
                    start,
                    end,
                    fps,
                    clock,
                    &resolve,
                    &sample_world,
                    &auto_bones,
                )?;
                let fired: Vec<usize> = res.events.iter().map(|ev| ev.frame).collect();
                fx.trigger_records.push(TriggerRecord {
                    source: "ghost_trail",
                    kind: res.kind,
                    frames: fired,
                });
                Some(res.active_frames)
            } else {
                None
            };
            fx.ghost_trails.push(GhostTrail {
                actor,
                t0,
                t1,
                active_frames,
                step_frames,
                count,
                tint,
                end_tint,
                intensity,
                opacity,
                fade_power,
                rim_boost,
                add,
                match_meshes,
            });
        }
        for imp in j["impact_frames"].list()? {
            let kind_s = imp["kind"].s()?;
            let duration_frames = imp["duration_frames"].opt_u(2)?.clamp(1, 12);
            let make_kind = |ev_pos: Option<V>, sample_f: usize| -> R<ImpactKind> {
                match kind_s {
                    "impact_flash" => {
                        let mode = match imp["mode"].s().unwrap_or("invert") {
                            "invert" => FlashMode::Invert,
                            "bw_silhouette" => FlashMode::BwSilhouette,
                            "flash" => FlashMode::Flash,
                            other => {
                                return fail(&format!("unknown impact_flash mode '{other}'"));
                            }
                        };
                        let strength = imp["strength"].opt_f(0.9)?;
                        let threshold = imp["threshold"].opt_f(0.48)?;
                        let contrast = imp["contrast"].opt_f(2.4)?;
                        let tint = (imp["tint"] != J::Null)
                            .then(|| {
                                color::parse(
                                    &imp["tint"],
                                    Space::LinearHdr(2.),
                                    "impact_frames.tint",
                                )
                                .map(V::from)
                            })
                            .transpose()?;
                        let hero_invert = imp["hero_invert"].flag().unwrap_or(true);
                        Ok(ImpactKind::Flash {
                            mode,
                            strength,
                            threshold,
                            contrast,
                            tint,
                            hero_invert,
                        })
                    }
                    "shockwave_warp" => {
                        if imp["pos"] != J::Null && imp["attach"] != J::Null {
                            return fail("shockwave_warp cannot specify both pos and attach");
                        }
                        let center = if imp["center"] != J::Null {
                            Some(imp["center"].numbers::<2>()?)
                        } else {
                            None
                        };
                        let resolved_pos = if imp["pos"] != J::Null {
                            Some(vector(&imp["pos"], V::default())?)
                        } else if imp["attach"] != J::Null {
                            let at = &imp["attach"];
                            let actor = at["actor"].opt_u(0)?;
                            let bone = resolve(actor, at["bone"].s().ok())?;
                            let offset = vector(&at["offset"], V::default())?;
                            Some(sample_world(
                                actor,
                                bone,
                                offset,
                                clock.at(sample_f as f64 / fps),
                            ))
                        } else {
                            ev_pos
                        };
                        let strength = imp["strength"].opt_f(0.035)?;
                        let radius_start = imp["radius_start"].opt_f(0.05)?;
                        let radius_end = imp["radius_end"].opt_f(0.65)?;
                        let ring_width = imp["ring_width"].opt_f(0.10)?;
                        let ca = imp["ca"].opt_f(0.35)?;
                        Ok(ImpactKind::Shockwave {
                            center,
                            resolved_pos,
                            strength,
                            radius_start,
                            radius_end,
                            ring_width,
                            ca,
                        })
                    }
                    other => fail(&format!("unknown impact_frames kind '{other}'")),
                }
            };

            if imp["trigger"] != J::Null {
                let def_actor = if imp["attach"] != J::Null {
                    imp["attach"]["actor"].opt_u(0)?
                } else {
                    0
                };
                let res = evaluate_trigger(
                    &imp["trigger"],
                    def_actor,
                    None,
                    V::default(),
                    start,
                    end,
                    fps,
                    clock,
                    &resolve,
                    &sample_world,
                    &auto_bones,
                )?;
                let mut fired = Vec::new();
                for ev in res.events {
                    fired.push(ev.frame);
                    fx.impacts.push(ImpactInstance {
                        start_frame: ev.frame,
                        duration_frames,
                        kind: make_kind(ev.pos, ev.frame)?,
                    });
                }
                fx.trigger_records.push(TriggerRecord {
                    source: "impact_frames",
                    kind: res.kind,
                    frames: fired,
                });
            } else {
                let t0 = imp["t0"].opt_f(0.0)?;
                let sf = (t0 * fps).round() as usize;
                fx.impacts.push(ImpactInstance {
                    start_frame: sf,
                    duration_frames,
                    kind: make_kind(None, sf)?,
                });
            }
        }
        if !fx.births.is_empty() {
            reserve(budget, (end - start + 1) * size_of::<Vec<Particle>>())?;
            fx.frames.resize_with(end - start + 1, Vec::new);
            for b in &fx.births {
                if let Some((first, last)) = if clock.has_speed_ramp() {
                    clock.active_frames(start, end, fps, b.time, b.time + b.life)
                } else {
                    let first = start.max((b.time * fps).ceil() as usize);
                    let last = end.min(((b.time + b.life) * fps).floor() as usize);
                    (first <= last).then_some((first, last))
                } {
                    reserve(budget, (last - first + 1) * size_of::<Particle>() * 4)?;
                }
                // Worst case: every sub-emitter fires once per parent (collision and expire).
                for sub in &fx.emitters[b.emitter].subs {
                    let frames = ((sub.life * fps).ceil() as usize + 1).min(end - start + 1);
                    reserve(
                        budget,
                        sub.count * (2 * size_of::<Birth>() + frames * size_of::<Particle>() * 4),
                    )?;
                }
            }
        }
        Ok(fx)
    }
    pub fn simulate(&mut self, start: usize, end: usize, fps: f64, clock: &Clock) -> R<()> {
        let started = std::time::Instant::now();
        let births = std::mem::take(&mut self.births);
        let mut children = Vec::new();
        self.born = births.len();
        for b in births {
            crate::tick()?;
            self.run_birth(&b, start, end, fps, clock, Some(&mut children));
        }
        self.born += children.len();
        // Children never spawn further sub-emitters, so one extra bounded pass suffices.
        for b in children {
            crate::tick()?;
            self.run_birth(&b, start, end, fps, clock, None);
        }
        self.sim_s = started.elapsed().as_secs_f64();
        Ok(())
    }
    /// Measured particle cost once `simulate` ran (None without particles). Halving every
    /// `vfx_particles[].count` halves the births (sub-emitter children follow their parents).
    pub(crate) fn cost(&self) -> Option<J> {
        if self.born == 0 {
            return None;
        }
        let particle_frames: usize = self.frames.iter().map(Vec::len).sum();
        Some(crate::cost::entry(
            &[
                ("emitters", num(self.emitters.len())),
                ("particles", num(self.born)),
                ("frames", num(self.frames.len())),
            ],
            particle_frames as f64,
            "particle_frames",
            &[("count", 0.5), ("frames", 0.5)],
            Some(self.sim_s),
        ))
    }
    /// Integrates one particle into the per-frame snapshots. With `spawn`, collision and expire
    /// events of its emitter's sub-emitters append child births. An expire event is only seen
    /// when the particle's life ends at or before the last simulated frame.
    fn run_birth(
        &mut self,
        b: &Birth,
        start: usize,
        end: usize,
        fps: f64,
        clock: &Clock,
        spawn: Option<&mut Vec<Birth>>,
    ) {
        let history_start = if spawn.is_some() && !self.emitters[b.emitter].subs.is_empty() {
            0
        } else {
            start
        };
        let Some((first, last)) = (if clock.has_speed_ramp() {
            clock.active_frames(history_start, end, fps, b.time, b.time + b.life)
        } else {
            let first = history_start.max((b.time * fps).ceil() as usize);
            let last = end.min(((b.time + b.life) * fps).floor() as usize);
            (first <= last).then_some((first, last))
        }) else {
            return;
        };
        let (subs, collision) = match spawn {
            Some(_) => {
                let e = &self.emitters[b.emitter];
                (e.subs.clone(), e.collision)
            }
            None => (Vec::new(), None),
        };
        let v = match (b.origin, self.emitters[b.emitter].dir_space) {
            // Speed stays as given; only the direction follows the attach frame.
            (Some(i), DirSpace::Attach) => {
                self.points[i].frame.dir(b.velocity).unit() * b.velocity.len()
            }
            _ => b.velocity,
        };
        let mut m = Motion {
            p: b.origin.map_or(b.pos, |i| self.points[i].pos),
            v,
            rot: b.rot,
            rot_vel: b.rot_vel,
            splatted: false,
            collided: false,
            tick: 0,
        };
        let mut hit = None;
        let sample = |f: usize| {
            if clock.has_speed_ramp() {
                clock.at(f as f64 / fps)
            } else {
                f as f64 / fps
            }
        };
        for f in first..=last {
            let age = (sample(f) - b.time).max(0.);
            hit = hit.or(m.advance(b, (age * 120.).floor() as usize, collision.as_ref()));
            if f < start {
                continue;
            }
            self.frames[f - start].push(Particle {
                pos: if let Some(index) = b.origin
                    && matches!(self.emitters[b.emitter].kind, Kind::Bolt(_))
                {
                    self.points[index + f - first].pos
                } else {
                    m.position(age)
                },
                seed: b.seed,
                vel: m.v,
                rot: m.rot,
                splatted: m.splatted,
                scale_u: b.scale_u,
                u: (age / b.life).min(1.),
                emitter: b.emitter,
            });
        }
        let Some(children) = spawn else {
            return;
        };
        if subs.is_empty() {
            return;
        }
        // Run the particle on to the end of its life to find a late collision and the death point.
        if b.time + b.life <= sample(end) + 1e-9 {
            hit = hit.or(m.advance(b, (b.life * 120.).floor() as usize, collision.as_ref()));
            let expire = Hit {
                time: b.time + b.life,
                pos: m.position(b.life),
                normal: V::Y,
                velocity: m.v,
            };
            spawn_children(&subs, SubOn::Expire, &expire, b, children);
        }
        if let Some(hit) = hit {
            spawn_children(&subs, SubOn::Collision, &hit, b, children);
        }
    }
    pub fn trigger_summary(&self) -> Option<J> {
        if self.trigger_records.is_empty() {
            return None;
        }
        Some(arr(self.trigger_records.iter().map(|r| {
            obj([
                ("source", st(r.source)),
                ("kind", st(r.kind)),
                ("fired_frames", arr(r.frames.iter().map(|&f| num(f)))),
            ])
        })))
    }
    pub fn draw(
        &self,
        i: usize,
        t: f64,
        right: V,
        up: V,
        px_world: impl Fn(V) -> f64,
        mut quad: impl FnMut([V; 4], Sprite),
    ) {
        for tr in &self.trails {
            let sample = |k: usize| &self.points[tr.first + k * 2];
            if let Some(params) = tr.ribbon {
                for seg in build_ribbon_strip(
                    &self.points[tr.first..tr.first + tr.count * 2],
                    t,
                    tr.history,
                    params,
                ) {
                    quad(
                        seg.0,
                        Sprite {
                            paint: tr.paint,
                            alpha: seg.2.map(|a| a * tr.paint.opacity),
                            profile: Profile::Ribbon,
                            texture: tr.paint.texture.map(|id| &self.textures[id]),
                            longitudinal: seg.1,
                            age: 0.,
                            seed: 0,
                            soft_depth: 0.,
                        },
                    );
                }
                continue;
            }
            // Binary-search the shared history instead of copying it into each snapshot.
            let mut lo = 0;
            let mut hi = tr.count;
            while lo < hi {
                let m = (lo + hi) / 2;
                if sample(m).t < t - tr.history {
                    lo = m + 1
                } else {
                    hi = m
                }
            }
            for k in lo + 1..tr.count {
                let b = tr.first + 2 * k;
                if self.points[b].t > t + 1e-10 {
                    break;
                }
                let opacity = |s: f64| tr.paint.opacity * (1. - (t - s) / tr.history).clamp(0., 1.);
                quad(
                    ribbon(&self.points, b),
                    Sprite {
                        paint: tr.paint,
                        alpha: [opacity(sample(k - 1).t), opacity(sample(k).t)],
                        profile: Profile::Ribbon,
                        texture: tr.paint.texture.map(|id| &self.textures[id]),
                        longitudinal: [sample(k - 1).t, sample(k).t]
                            .map(|s| (1. - (t - s) / tr.history).clamp(0., 1.)),
                        age: 0.,
                        seed: 0,
                        soft_depth: 0.,
                    },
                );
            }
        }
        for p in self.frames.get(i).into_iter().flatten() {
            let e = &self.emitters[p.emitter];
            if matches!(e.kind, Kind::Mesh(_)) {
                continue;
            }
            let r = e.size[0] + (e.size[1] - e.size[0]) * p.u;
            let c = e.paint.colors[0].lerp(e.paint.colors[1], p.u);
            let paint = Paint {
                add: e.paint.add,
                colors: [c; 2],
                ..e.paint
            };
            let sprite = Sprite {
                paint,
                alpha: [paint.opacity * (1. - p.u); 2],
                longitudinal: [0., 1.],
                age: p.u,
                seed: p.seed,
                texture: paint.texture.map(|id| &self.textures[id]),
                profile: Profile::Disc,
                soft_depth: e.soft_depth,
            };
            let (x, y, profile) = match e.kind {
                Kind::Bolt(bolt) => {
                    let end = bolt
                        .target
                        .map_or_else(|| p.pos + V::from(bolt.direction), V::from);
                    let r_taper = r * (1.0 - bolt.taper_over_life * p.u).max(0.0);
                    bolt.paths(p.pos, end, t, p.seed, |path, weight| {
                        let front = right.cross(up);
                        let edge_scale = if paint.edge.is_some() { 1.8 } else { 1.0 };
                        let n_pts = (path.len() - 1).max(1) as f64;
                        let side_at = |k: usize| {
                            let tangent = (path[(k + 1).min(path.len() - 1)]
                                - path[k.saturating_sub(1)])
                            .unit();
                            let s = front.cross(tangent).unit();
                            let dir_s = if s.len() > 0.5 { s } else { right };
                            let raw_hw =
                                r_taper * weight * (1. - 0.65 * k as f64 / n_pts) * edge_scale;
                            let (hw, fade) = if bolt.min_px_width > 0.0 {
                                let min_hw = 0.5 * bolt.min_px_width * px_world(path[k]);
                                if min_hw > 1e-9 && raw_hw < min_hw {
                                    (min_hw, (raw_hw / min_hw).clamp(0.0, 1.0))
                                } else {
                                    (raw_hw, 1.0)
                                }
                            } else {
                                (raw_hw, 1.0)
                            };
                            (dir_s * hw, fade)
                        };
                        let (mut prev, mut prev_fade) = side_at(0);
                        for k in 1..path.len() {
                            let (next, next_fade) = side_at(k);
                            let seg_fade = 0.5 * (prev_fade + next_fade);
                            quad(
                                [
                                    path[k - 1] - prev,
                                    path[k] - next,
                                    path[k] + next,
                                    path[k - 1] + prev,
                                ],
                                Sprite {
                                    profile: Profile::Beam,
                                    alpha: [sprite.alpha[0] * seg_fade, sprite.alpha[1] * seg_fade],
                                    longitudinal: [(k - 1) as f64 / n_pts, k as f64 / n_pts],
                                    ..sprite
                                },
                            );
                            prev = next;
                            prev_fade = next_fade;
                        }
                    });
                    continue;
                }
                Kind::Smoke { alpha_erosion } => {
                    (right * r, up * r, Profile::Smoke { alpha_erosion })
                }
                Kind::InkPuff {
                    alpha_erosion,
                    ink_edge,
                } => (
                    right * r,
                    up * r,
                    Profile::InkPuff {
                        alpha_erosion,
                        ink_edge,
                    },
                ),
                Kind::Decal { rotation, spin } => {
                    let (x, y) =
                        decal_axes(e.normal.unwrap_or(V::Y), rotation + spin * p.u * e.life);
                    (x * r, y * r, Profile::Decal)
                }
                Kind::Ring => {
                    let (x, y) = e.normal.map_or((right, up), |n| {
                        let x = n.perp();
                        (x, n.cross(x))
                    });
                    (x * r, y * r, Profile::Ring)
                }
                Kind::Rain | Kind::Sparks => {
                    let v = right * p.vel.dot(right) + up * p.vel.dot(up);
                    let axis = if v.len() > 1e-9 { v.unit() } else { up };
                    let width = r * 0.45;
                    let length = width + v.len() * 0.035;
                    (
                        right.cross(up).cross(axis) * width,
                        axis * length,
                        Profile::Streak(width / length.max(1e-9)),
                    )
                }
                _ => (right * r, up * r, Profile::Disc),
            };
            quad(
                [p.pos - x - y, p.pos + x - y, p.pos + x + y, p.pos - x + y],
                Sprite { profile, ..sprite },
            );
        }
    }
}
impl Bolt {
    fn apply_sway(&self, pts: &mut [V], axis: V, side: V, t: f64, phase: f64) {
        if self.sway_amp <= 0.0 || pts.len() < 3 {
            return;
        }
        let perp = axis.cross(side);
        let n = (pts.len() - 1) as f64;
        let base_p = t * self.sway_hz * std::f64::consts::TAU + phase;
        let n_inner = pts.len().saturating_sub(2);
        for (k, pt) in pts.iter_mut().enumerate().skip(1).take(n_inner) {
            let u = k as f64 / n;
            let env = (std::f64::consts::PI * u).sin();
            let s1 = (base_p + u * 3.1).sin();
            let s2 = (base_p * 1.43 - u * 4.7 + 1.1).cos();
            *pt = *pt + (side * s1 + perp * (0.5 * s2)) * (self.sway_amp * env);
        }
    }

    fn paths(self, start: V, end: V, t: f64, seed: u32, mut draw: impl FnMut(&[V], f64)) {
        let axis = (end - start).unit();
        if axis.len() < 0.5 {
            return;
        }
        let step = (t * self.flicker).floor() as u32;
        let mut rng = seed ^ step.wrapping_mul(0x9e3779b9);
        if self.jitter == 0. && self.branches == 0 && self.sway_amp == 0. {
            draw(&[start, end], 1.);
            return;
        }
        let side = axis.perp();
        let mut trunk = displace::<17>(start, end, self.jitter, &mut rng);
        self.apply_sway(&mut trunk, axis, side, t, (seed & 0xff) as f64 * 0.13);
        draw(&trunk, 1.);
        let span = (end - start).len();
        for i in 0..self.branches {
            let k = 1 + ((i as f64 + random(&mut rng)) * 14. / self.branches as f64) as usize;
            let angle = random(&mut rng) * std::f64::consts::TAU;
            let length = span * (0.12 + 0.18 * random(&mut rng));
            let tip = trunk[k]
                + (axis * 0.6 + side * angle.cos() + axis.cross(side) * angle.sin()) * length;
            let mut branch = displace::<9>(trunk[k], tip, self.jitter * 0.45, &mut rng);
            let b_axis = (tip - trunk[k]).unit();
            if b_axis.len() > 0.5 {
                self.apply_sway(
                    &mut branch,
                    b_axis,
                    b_axis.perp(),
                    t,
                    (i as f64 + 1.0) * 1.7,
                );
            }
            draw(&branch, 0.45);
            for j in 0..self.sub_branches {
                let sk =
                    1 + ((j as f64 + random(&mut rng)) * 6.0 / self.sub_branches as f64) as usize;
                let s_ang = random(&mut rng) * std::f64::consts::TAU;
                let s_len = span * (0.06 + 0.10 * random(&mut rng));
                let sb_dir = if b_axis.len() > 0.5 { b_axis } else { axis };
                let sb_side = sb_dir.perp();
                let s_tip = branch[sk]
                    + (sb_dir * 0.55 + sb_side * s_ang.cos() + sb_dir.cross(sb_side) * s_ang.sin())
                        * s_len;
                let sub = displace::<5>(branch[sk], s_tip, self.jitter * 0.22, &mut rng);
                draw(&sub, 0.22);
            }
        }
    }
}
// N is 2^n + 1 so every midpoint has two existing neighbours.
fn displace<const N: usize>(start: V, end: V, mut amplitude: f64, rng: &mut u32) -> [V; N] {
    let mut points = [start; N];
    points[N - 1] = end;
    let mut stride = N - 1;
    while stride > 1 {
        for i in (0..N - 1).step_by(stride) {
            let (a, b) = (points[i], points[i + stride]);
            let axis = (b - a).unit();
            let side = axis.perp();
            points[i + stride / 2] = a.lerp(b, 0.5)
                + (side * (2. * random(rng) - 1.) + axis.cross(side) * (2. * random(rng) - 1.))
                    * amplitude;
        }
        stride /= 2;
        amplitude *= 0.56;
    }
    points
}

fn decal_axes(n: V, angle: f64) -> (V, V) {
    let guide = if n.0.abs() < 0.9 { V(1., 0., 0.) } else { V::Y };
    let x = (guide - n * guide.dot(n)).unit();
    let y = n.cross(x);
    let (sin, cos) = angle.sin_cos();
    (x * cos + y * sin, y * cos - x * sin)
}
fn build_ribbon_strip(
    points: &[Request],
    now: f64,
    history: f64,
    params: RibbonParams,
) -> Vec<([V; 4], [f64; 2], [f64; 2])> {
    let count = points.len() / 2;
    let mut sections: Vec<([V; 2], f64, f64)> = Vec::new();
    for k in 0..count.saturating_sub(1) {
        let a = points[2 * k].t;
        let b = points[2 * (k + 1)].t;
        for step in 0..=params.subdivisions {
            if k > 0 && step == 0 {
                continue;
            }
            let x = step as f64 / params.subdivisions as f64;
            let time = a + (b - a) * x;
            let age = (now - time) / history;
            if !(0.0..1.0).contains(&age) {
                continue;
            }
            let interp = |side: usize| {
                let p1 = points[2 * k + side].pos;
                let p2 = points[2 * (k + 1) + side].pos;
                let p0 = if k == 0 {
                    p1 * 2. - p2
                } else {
                    points[2 * (k - 1) + side].pos
                };
                let p3 = if k + 2 >= count {
                    p2 * 2. - p1
                } else {
                    points[2 * (k + 2) + side].pos
                };
                let x2 = x * x;
                let x3 = x2 * x;
                (p1 * 2.
                    + (p2 - p0) * x
                    + (p0 * 2. - p1 * 5. + p2 * 4. - p3) * x2
                    + (-p0 + p1 * 3. - p2 * 3. + p3) * x3)
                    * 0.5
            };
            let base = interp(0);
            let tip = interp(1);
            let center = (base + tip) * 0.5;
            let width = params.width.value(age);
            sections.push((
                [
                    center + (base - center) * width,
                    center + (tip - center) * width,
                ],
                age,
                params.alpha.value(age),
            ));
        }
    }
    // Coincident sections (stationary samples) are dropped before pairing so the strip stays
    // gap-free: every emitted quad shares its trailing edge with the next quad's leading edge.
    sections.dedup_by(|next, prev| {
        (next.0[0] - prev.0[0]).len() <= 1e-12 && (next.0[1] - prev.0[1]).len() <= 1e-12
    });
    sections
        .windows(2)
        .map(|w| {
            (
                [w[0].0[0], w[1].0[0], w[1].0[1], w[0].0[1]],
                [w[0].1, w[1].1],
                [w[0].2, w[1].2],
            )
        })
        .collect()
}
fn ribbon(points: &[Request], b: usize) -> [V; 4] {
    [
        points[b - 2].pos,
        points[b].pos,
        points[b + 1].pos,
        points[b - 1].pos,
    ]
}
#[derive(Clone, Copy, PartialEq)]
enum Profile {
    Ribbon,
    Ring,
    Disc,
    Smoke { alpha_erosion: f64 },
    InkPuff { alpha_erosion: f64, ink_edge: f64 },
    Streak(f64),
    Beam,
    Decal,
}
#[derive(Clone, Copy)]
pub struct Sprite<'a> {
    paint: Paint,
    alpha: [f64; 2],
    profile: Profile,
    longitudinal: [f64; 2],
    age: f64,
    seed: u32,
    texture: Option<&'a Texture>,
    soft_depth: f64,
}
#[derive(Clone, Copy)]
pub(crate) enum GpuSpriteKind {
    Ribbon,
    Ring,
    Disc,
    Smoke { alpha_erosion: f64 },
    InkPuff { alpha_erosion: f64, ink_edge: f64 },
    Streak(f64),
    Beam,
    Decal,
}
#[derive(Clone, Copy)]
pub(crate) struct GpuSpriteDesc<'a> {
    pub colors: [V; 2],
    pub add: bool,
    pub noise: f64,
    pub edge_color: Option<V>,
    pub alpha: [f64; 2],
    pub longitudinal: [f64; 2],
    pub age: f64,
    pub seed: u32,
    pub soft_depth: f64,
    pub kind: GpuSpriteKind,
    pub texture: Option<&'a Texture>,
}
impl<'a> Sprite<'a> {
    pub(crate) fn gpu_desc(self) -> GpuSpriteDesc<'a> {
        let kind = match self.profile {
            Profile::Ribbon => GpuSpriteKind::Ribbon,
            Profile::Ring => GpuSpriteKind::Ring,
            Profile::Disc => GpuSpriteKind::Disc,
            Profile::Smoke { alpha_erosion } => GpuSpriteKind::Smoke { alpha_erosion },
            Profile::InkPuff {
                alpha_erosion,
                ink_edge,
            } => GpuSpriteKind::InkPuff {
                alpha_erosion,
                ink_edge,
            },
            Profile::Streak(r) => GpuSpriteKind::Streak(r),
            Profile::Beam => GpuSpriteKind::Beam,
            Profile::Decal => GpuSpriteKind::Decal,
        };
        GpuSpriteDesc {
            colors: self.paint.colors,
            add: self.paint.add,
            noise: self.paint.noise,
            edge_color: self.paint.edge,
            alpha: self.alpha,
            longitudinal: self.longitudinal,
            age: self.age,
            seed: self.seed,
            soft_depth: self.soft_depth,
            kind,
            texture: self.texture,
        }
    }
    pub fn coplanar(self) -> bool {
        self.profile == Profile::Decal
    }
    pub fn soft_depth(self) -> f64 {
        self.soft_depth
    }
    pub fn is_add(self) -> bool {
        self.paint.add
    }
    // Source color, source weight and destination transmission (including the alpha rim).
    pub fn shade(self, local_u: f64, v: f64) -> (V, f64, f64) {
        let opacity = self.alpha[0] + (self.alpha[1] - self.alpha[0]) * local_u;
        let u = self.longitudinal[0] + (self.longitudinal[1] - self.longitudinal[0]) * local_u;
        let x = 2. * u - 1.;
        let y = 2. * v - 1.;
        let radius = x.hypot(y);
        let noise = self.paint.noise;
        let mut core = self.paint.colors[0].lerp(self.paint.colors[1], v);
        let mut mask = 1.;
        if let Some(texture) = self.texture {
            let [r, g, b, a] = texture.sprite_sample(u, 1. - v);
            core = V(core.0 * r, core.1 * g, core.2 * b);
            mask = a;
        }
        if let Profile::Smoke { alpha_erosion } = self.profile {
            let seed = (self.seed % 65521) as f64 + 0.37;
            let radial = (1. - radius).clamp(0., 1.).powf(1.35);
            let n = fbm(V(x * 2.4 + self.age * 0.45, y * 2.4, seed));
            let erode = self.age * (0.25 + 0.75 * alpha_erosion);
            let d = radial * (0.55 + 0.75 * noise * n) - erode * (1.15 - 0.55 * n);
            let s = (d / 0.28).clamp(0., 1.);
            let coverage = s * s * (3. - 2. * s);
            let alpha = coverage * mask * opacity;
            let lit = core * (0.82 + 0.28 * (1. - radius).clamp(0., 1.));
            let keep = if self.paint.add { 1. } else { 1. - alpha };
            return (lit, alpha, keep);
        }
        if let Profile::InkPuff {
            alpha_erosion,
            ink_edge,
        } = self.profile
        {
            let seed = (self.seed % 65521) as f64 + 0.71;
            let radial = (1. - radius).clamp(0., 1.).powf(0.95);
            let n1 = fbm(V(x * 3.1, y * 3.1 + self.age * 0.35, seed));
            let n2 = fbm(V(x * 7.5 + 1.3, y * 7.5, seed + 11.0));
            let wisp = 0.65 * n1 + 0.35 * n2;
            let droplets = ((n2 - 0.68) * 3.0).clamp(0.0, 1.0) * (1.0 - radius * 0.92).max(0.0);
            let erode = self.age * (0.28 + 0.72 * alpha_erosion);
            let d = (radial * (0.48 + 0.90 * noise * wisp) - erode * (1.08 - 0.48 * wisp))
                .max(droplets * 0.32);
            let s = (d / 0.14).clamp(0., 1.);
            let coverage = s * s * (3. - 2. * s);
            let edge_band = (1.0 - ((d - 0.04).abs() / 0.14).clamp(0.0, 1.0)) * ink_edge;
            let ink_pool = core * (1.0 - 0.55 * edge_band);
            let alpha = coverage * mask * opacity;
            let keep = if self.paint.add { 1. } else { 1. - alpha };
            return (ink_pool, alpha, keep);
        }
        let mut field = match self.profile {
            Profile::Ribbon | Profile::Beam => 1. - y.abs(),
            Profile::Disc => 1. - radius,
            Profile::Ring => 1. - (radius - 0.87).abs() / 0.13,
            Profile::Streak(r) => 1. - x.hypot(((y.abs() - 1. + r) / r.max(1e-9)).max(0.)),
            Profile::Decal if self.texture.is_some() => 1. - x.abs().max(y.abs()),
            Profile::Decal => 1. - radius,
            Profile::Smoke { .. } | Profile::InkPuff { .. } => 0.,
        };
        let mut coverage = match self.profile {
            Profile::Ribbon => 1.,
            Profile::Decal if self.texture.is_some() => 1.,
            Profile::Decal => (field * 16.).clamp(0., 1.),
            _ => field.max(0.),
        };
        if noise > 0. {
            let seed = (self.seed % 65521) as f64 + 0.37;
            let n = fbm(V(u * 7., v * 7., seed));
            if self.profile == Profile::Ribbon {
                // Continuous history coordinates keep bristles aligned across adjacent ribbon quads.
                let fibers = fbm(V(u * 1.8, v * 25. + 0.8 * n, seed));
                field = (field + noise * (n - 0.6) * 0.38)
                    .min(1. - noise * (1.75 - 1.8 * fibers + (1. - u) * 0.45));
            } else {
                field += noise * ((n - 0.55) * 0.85 - self.age * 0.38);
                if self.profile == Profile::Decal && self.texture.is_none() {
                    let direction = V(x, y, 0.) * (1. / radius.max(0.001));
                    field = 1.
                        - radius
                        - noise
                            * (0.42 - 0.65 * (fbm(direction * 3. + V(0., 0., seed)) - 0.5)
                                + self.age * 0.18);
                    // Isolated noise peaks form droplets only in the narrow band outside the stain.
                    let droplets = (fbm(V(x * 13., y * 13., seed)) - 0.67) * 2.;
                    field = field.max(droplets.min(1. - radius).min(radius - (1. - noise * 0.46)));
                }
            }
            coverage = if matches!(self.profile, Profile::Ribbon | Profile::Decal) {
                (field * 18.).clamp(0., 1.)
            } else {
                field.clamp(0., 1.)
            };
        }
        let mut rim = 0.;
        if self.paint.edge.is_some() {
            // The rim follows both the procedural boundary and the texture's bilinear mask.
            let mut boundary = field.min(mask);
            if let Some(texture) = self.texture
                && mask > 0.
            {
                // Catch sharp internal PNG cutouts even when the central texel is fully opaque.
                for (du, dv) in [(-0.025, 0.), (0.025, 0.), (0., -0.025), (0., 0.025)] {
                    boundary = boundary.min(0.06 + texture.sprite_sample(u + du, 1. - v + dv)[3]);
                }
            }
            let width = if self.profile == Profile::Beam {
                0.48
            } else {
                0.15
            };
            rim = (boundary * 24.).clamp(0., 1.)
                * ((width - boundary) * 20. + 1.).clamp(0., 1.)
                * opacity;
            coverage *= ((boundary - width) * 20.).clamp(0., 1.);
        }
        let alpha = coverage * mask * opacity;
        let keep = if self.paint.add { 1. } else { 1. - alpha };
        if rim > 0. {
            (
                core * alpha + self.paint.edge.unwrap_or_default() * (rim * keep),
                1.,
                (1. - rim) * keep,
            )
        } else {
            (core, alpha, keep)
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ribbon_strip_tracks_rotation_and_age() {
        let mut points = Vec::new();
        for i in 0..5 {
            let angle = i as f64 * std::f64::consts::FRAC_PI_2;
            let direction = V(angle.cos(), 0., angle.sin());
            for radius in [1., 2.] {
                points.push(Request {
                    t: i as f64,
                    actor: 0,
                    bone: None,
                    offset: V::default(),
                    pos: direction * radius,
                    frame: Tr::default().mat(),
                });
            }
        }
        let params = RibbonParams {
            subdivisions: 4,
            width: RibbonCurve::Linear,
            alpha: RibbonCurve::Linear,
        };
        let strip = build_ribbon_strip(&points, 4., 4.5, params);
        assert!(!strip.is_empty());
        for (index, (quad, uv, alpha)) in strip.iter().enumerate() {
            assert!((0. ..=1.).contains(&uv[0]) && (0. ..=1.).contains(&uv[1]) && uv[0] >= uv[1]);
            assert!(
                (0. ..=1.).contains(&alpha[0])
                    && (0. ..=1.).contains(&alpha[1])
                    && alpha[0] <= alpha[1]
            );
            assert!((quad[1] - quad[0]).cross(quad[2] - quad[0]).len() > 1e-10);
            assert!((quad[2] - quad[0]).cross(quad[3] - quad[0]).len() > 1e-10);
            if index > 0 {
                assert!((strip[index - 1].0[1] - quad[0]).len() < 1e-12);
                assert!((strip[index - 1].0[2] - quad[3]).len() < 1e-12);
            }
        }
        let midpoint = (strip[1].0[0] + strip[1].0[3]) * 0.5;
        assert!(midpoint.len() > 1.5 / 2.0_f64.sqrt());
        let max_turn = |segments: &[([V; 4], [f64; 2], [f64; 2])]| {
            let directions: Vec<V> = segments
                .iter()
                .map(|(q, _, _)| ((q[1] + q[2]) - (q[0] + q[3])).unit())
                .collect();
            directions
                .windows(2)
                .map(|w| w[0].dot(w[1]).clamp(-1., 1.).acos())
                .fold(0., f64::max)
        };
        let linear = build_ribbon_strip(
            &points,
            4.,
            4.5,
            RibbonParams {
                subdivisions: 1,
                ..params
            },
        );
        assert!(max_turn(&strip) < max_turn(&linear));
    }
    #[test]
    fn ribbon_strip_stays_continuous_over_stationary_samples() {
        // Samples 1 and 2 coincide (a hitstop); the repeated section must not leave a gap.
        let at = |t: f64, x: f64| {
            [1., 2.].map(|radius| Request {
                t,
                actor: 0,
                bone: None,
                offset: V::default(),
                pos: V(x, 0., radius),
                frame: Tr::default().mat(),
            })
        };
        let points: Vec<Request> = [(0., 0.), (1., 1.), (2., 1.), (3., 2.), (4., 3.)]
            .into_iter()
            .flat_map(|(t, x)| at(t, x))
            .collect();
        let params = RibbonParams {
            subdivisions: 3,
            width: RibbonCurve::Linear,
            alpha: RibbonCurve::Linear,
        };
        let strip = build_ribbon_strip(&points, 4., 4.5, params);
        assert!(strip.len() > 3);
        for pair in strip.windows(2) {
            assert!((pair[0].0[1] - pair[1].0[0]).len() < 1e-12);
            assert!((pair[0].0[2] - pair[1].0[3]).len() < 1e-12);
        }
    }
    #[test]
    fn hitstop_and_speed_ramp_integral() -> R<()> {
        let c = Clock::new(&parse(br#"[{"t":1,"duration_s":0.5}]"#)?)?;
        assert_eq!(
            [c.at(1.), c.at(1.25), c.at(1.5), c.at(2.)],
            [1., 1., 1., 1.5]
        );
        // Piecewise linear ramp: 0..1 at 1.0 -> 0.2, 1..2 at 0.2 -> 1.0
        let j = parse(
            br#"{"time_scale_keys":[{"t":0,"scale":1.0,"curve":"linear"},{"t":1,"scale":0.2,"curve":"linear"},{"t":2,"scale":1.0,"curve":"linear"}]}"#,
        )?;
        let r = Clock::from_job(&j)?;
        assert!((r.at(0.0) - 0.0).abs() < 1e-12);
        assert!((r.at(1.0) - 0.6).abs() < 1e-12);
        assert!((r.at(2.0) - 1.2).abs() < 1e-12);
        let dur_out = r.duration_checked(1.2)?;
        assert!((dur_out - 2.0).abs() < 1e-9);
        assert_eq!(ScaleCurve::EaseInOut.integral(1.0), 0.5);
        Ok(())
    }
    #[test]
    fn seeded_sparks() {
        let run = |mut s| velocity(&mut s, V::Y, 0.8, 2.).a();
        assert_eq!(run(0), run(0));
        assert_ne!(run(0), run(1));
    }
    #[test]
    fn ribbon_noise_varies_across_width_and_age() -> R<()> {
        let paint = Paint::new(&parse(br#"{"noise":0.9}"#)?, [V::Y; 2], 1., false, None)?;
        let sprite = Sprite {
            paint,
            alpha: [1.; 2],
            profile: Profile::Ribbon,
            longitudinal: [0., 1.],
            age: 0.,
            seed: 0,
            texture: None,
            soft_depth: 0.,
        };
        let line = |u| {
            (0..128)
                .map(|i| sprite.shade(u, (i as f64 + 0.5) / 128.).1)
                .collect::<Vec<_>>()
        };
        let older = line(0.2);
        let newer = line(0.8);
        assert!(older.iter().any(|&v| v < 0.05) && older.iter().any(|&v| v > 0.95));
        assert_eq!(older, line(0.2));
        assert!(older.iter().sum::<f64>() < newer.iter().sum());
        Ok(())
    }
    #[test]
    fn bolt_anchors_forks_and_flicker() {
        let beam = Bolt {
            target: None,
            direction: [0., -3., 0.],
            branches: 0,
            sub_branches: 0,
            jitter: 0.,
            flicker: 24.,
            min_px_width: 0.0,
            taper_over_life: 0.0,
            sway_amp: 0.0,
            sway_hz: 2.5,
        };
        let points = |bolt: Bolt, t| {
            let mut paths = vec![];
            bolt.paths(V::default(), V::Y, t, 17, |p, _| {
                paths.push(p.iter().map(|v| v.a()).collect::<Vec<_>>())
            });
            paths
        };
        assert_eq!(points(beam, 1.), vec![vec![[0.; 3], V::Y.a()]]);
        let bolt = Bolt {
            jitter: 0.2,
            branches: 3,
            ..beam
        };
        let paths = points(bolt, 0.);
        assert_eq!(paths.len(), 4);
        assert!(paths[0].iter().any(|p| p[0].abs() > 0.01));
        for branch in &paths[1..] {
            assert!(paths[0].contains(&branch[0]));
        }
        assert_eq!(paths, points(bolt, 0.04));
        assert_ne!(paths, points(bolt, 1. / 24.));
        assert_eq!(
            paths,
            points(
                Bolt {
                    flicker: 0.,
                    ..bolt
                },
                4.
            )
        );
    }
    #[test]
    fn decal_rotates_in_its_plane() {
        let normal = V(1., 2., 3.).unit();
        let (x, y) = decal_axes(normal, 0.);
        let (turned, other) = decal_axes(normal, std::f64::consts::FRAC_PI_2);
        for corner in [x + y, x - y, -x - y, y - x] {
            assert!(corner.dot(normal).abs() < 1e-12)
        }
        assert!((turned - y).len() < 1e-12 && (other + x).len() < 1e-12);
        assert!((turned.cross(other) - normal).len() < 1e-12);
    }
    #[test]
    fn ribbon_winding() {
        let points = [(0., 0.), (0., 1.), (1., 0.), (1., 1.)].map(|(x, y)| Request {
            pos: V(x, y, 0.),
            offset: V::default(),
            bone: None,
            actor: 0,
            t: x,
            frame: Tr::default().mat(),
        });
        let [a, b, c, d] = ribbon(&points, 2);
        assert_eq!((b - a).cross(c - a).2, 1.);
        assert_eq!((c - a).cross(d - a).2, 1.);
    }
    #[test]
    fn smoke_and_ink_puff_alpha_erodes_with_age() -> R<()> {
        let paint = Paint::new(
            &parse(br#"{"kind":"smoke","noise":0.7}"#)?,
            [V(0.8, 0.8, 0.8), V(0.5, 0.5, 0.5)],
            1.,
            false,
            None,
        )?;
        let sample_alpha = |profile: Profile, age: f64| -> f64 {
            let s = Sprite {
                paint,
                alpha: [1.; 2],
                profile,
                longitudinal: [0., 1.],
                age,
                seed: 9,
                texture: None,
                soft_depth: 0.35,
            };
            let mut sum = 0.0;
            for iy in 0..16 {
                for ix in 0..16 {
                    sum += s
                        .shade((ix as f64 + 0.5) / 16.0, (iy as f64 + 0.5) / 16.0)
                        .1;
                }
            }
            sum / 256.0
        };
        let young_smoke = sample_alpha(
            Profile::Smoke {
                alpha_erosion: 0.85,
            },
            0.05,
        );
        let old_smoke = sample_alpha(
            Profile::Smoke {
                alpha_erosion: 0.85,
            },
            0.85,
        );
        assert!(young_smoke > 0.15 && old_smoke < young_smoke * 0.5);
        let young_ink = sample_alpha(
            Profile::InkPuff {
                alpha_erosion: 0.9,
                ink_edge: 0.6,
            },
            0.05,
        );
        let old_ink = sample_alpha(
            Profile::InkPuff {
                alpha_erosion: 0.9,
                ink_edge: 0.6,
            },
            0.85,
        );
        assert!(young_ink > 0.15 && old_ink < young_ink * 0.5);
        Ok(())
    }
    #[test]
    fn trail_distinct_endpoints_default_zero_tip_offset() -> R<()> {
        let clock = Clock::new(&J::Null)?;
        let resolve = |_actor: usize, name: Option<&str>| -> R<Option<usize>> {
            match name {
                Some("Blade_Base") => Ok(Some(0)),
                Some("Blade_Tip") => Ok(Some(1)),
                _ => Ok(None),
            }
        };
        let sample = |_actor: usize, bone: Option<usize>, offset: V, _t: f64| -> V {
            let base = if bone == Some(1) {
                V(0., 1., 0.)
            } else {
                V::default()
            };
            base + offset
        };
        let auto_bones = |_actor: usize| vec![0, 1];

        let parse_case = |json_str: &str| -> R<Effects> {
            let mut budget = 16 << 20;
            Effects::new(
                &parse(json_str.as_bytes())?,
                0,
                10,
                30.,
                &clock,
                &mut budget,
                resolve,
                sample,
                auto_bones,
            )
        };

        // 1. Distinct from_bone + to_bone with omitted tip_offset -> defaults to zero
        let fx =
            parse_case(r#"{"vfx_trails":[{"from_bone":"Blade_Base","to_bone":"Blade_Tip"}]}"#)?;
        assert_eq!(fx.trails.len(), 1);
        assert!(fx.trails[0].count > 0);
        for k in 0..fx.trails[0].count {
            let b = fx.trails[0].first + k * 2;
            assert_eq!(fx.points[b].bone, Some(0));
            assert_eq!(fx.points[b].offset.a(), [0., 0., 0.]);
            assert_eq!(fx.points[b + 1].bone, Some(1));
            assert_eq!(fx.points[b + 1].offset.a(), [0., 0., 0.]);
        }

        // 2. Single bone with omitted tip_offset -> preserves V(0, 0.9, 0)
        let fx_single = parse_case(r#"{"vfx_trails":[{"bone":"Blade_Base"}]}"#)?;
        assert_eq!(
            fx_single.points[fx_single.trails[0].first + 1].offset.a(),
            [0., 0.9, 0.]
        );

        // 3. Same bone on from_bone and to_bone -> preserves V(0, 0.9, 0)
        let fx_same =
            parse_case(r#"{"vfx_trails":[{"from_bone":"Blade_Base","to_bone":"Blade_Base"}]}"#)?;
        assert_eq!(
            fx_same.points[fx_same.trails[0].first + 1].offset.a(),
            [0., 0.9, 0.]
        );

        // 4. Distinct endpoints with explicit tip_offset -> respects explicit offset
        let fx_explicit = parse_case(
            r#"{"vfx_trails":[{"from_bone":"Blade_Base","to_bone":"Blade_Tip","tip_offset":[0,0,0.15]}]}"#,
        )?;
        assert_eq!(
            fx_explicit.points[fx_explicit.trails[0].first + 1]
                .offset
                .a(),
            [0., 0., 0.15]
        );
        Ok(())
    }
    fn simulated(json: &str) -> R<Effects> {
        let clock = Clock::new(&J::Null)?;
        let mut budget = 64 << 20;
        let mut fx = Effects::new(
            &parse(json.as_bytes())?,
            0,
            30,
            30.,
            &clock,
            &mut budget,
            |_, _| Ok(None),
            |_, _, offset, _| offset,
            |_| vec![],
        )?;
        fx.simulate(0, 30, 30., &clock)?;
        Ok(fx)
    }
    #[test]
    fn expired_parent_children_survive_single_frame_render() -> R<()> {
        let json = r#"{"vfx_particles":[{"kind":"sparks","pos":[0,1,0],"count":1,"speed":1,"life_s":0.5,"sub_emitters":[{"on":"expire","emitter":{"kind":"dust","count":2,"life_s":1,"speed":0.5}}]}]}"#;
        let clock = Clock::new(&J::Null)?;
        let make = |start, end| -> R<Effects> {
            let mut budget = 64 << 20;
            let mut fx = Effects::new(
                &parse(json.as_bytes())?,
                start,
                end,
                30.,
                &clock,
                &mut budget,
                |_, _| Ok(None),
                |_, _, offset, _| offset,
                |_| vec![],
            )?;
            fx.simulate(start, end, 30., &clock)?;
            Ok(fx)
        };
        let full = make(0, 30)?;
        let single = make(30, 30)?;
        let expected: Vec<_> = emitter_particles(&full, 1)
            .into_iter()
            .filter(|p| p.0 == 30)
            .map(|p| (p.1, p.2, p.3))
            .collect();
        let actual: Vec<_> = emitter_particles(&single, 1)
            .into_iter()
            .map(|p| (p.1, p.2, p.3))
            .collect();
        assert!(!expected.is_empty());
        assert_eq!(actual, expected);
        Ok(())
    }
    #[test]
    fn attached_dir_turns_with_the_attach_frame_unless_world() -> R<()> {
        let clock = Clock::new(&J::Null)?;
        let run = |extra: &str| -> R<Vec<V>> {
            let json = format!(
                r#"{{"vfx_particles":[{{"kind":"sparks","attach":{{"actor":0}},"dir":[0,1,0],"spread_deg":0,"speed":2,"gravity":0,"drag":0,"count":4,"life_s":0.5{extra}}}]}}"#
            );
            let mut budget = 64 << 20;
            let mut fx = Effects::new(
                &parse(json.as_bytes())?,
                0,
                30,
                30.,
                &clock,
                &mut budget,
                |_, _| Ok(None),
                |_, _, offset, _| offset,
                |_| vec![],
            )?;
            // The frame bake_physics resolves for an actor turned 90 degrees about X.
            let turned = Tr {
                q: Q::from_euler_zyx_deg(V(90., 0., 0.)),
                ..Tr::default()
            }
            .mat();
            for p in &mut fx.points {
                p.frame = turned;
            }
            fx.simulate(0, 30, 30., &clock)?;
            Ok(emitter_particles(&fx, 0)
                .into_iter()
                .map(|p| V::from(p.2))
                .collect())
        };
        let close = |vs: &[V], want: V| {
            !vs.is_empty() && vs.iter().all(|v| (v.unit() - want).len() < 1e-9 && v.len() > 1.)
        };
        // Local +Y under Rx(90) is world +Z.
        assert!(close(&run("")?, V(0., 0., 1.)));
        assert!(close(&run(r#","dir_space":"attach""#)?, V(0., 0., 1.)));
        assert!(close(&run(r#","dir_space":"world""#)?, V::Y));
        let unattached = r#"{"vfx_particles":[{"kind":"sparks","pos":[0,0,0],"dir_space":"world"}]}"#;
        let err = simulated(unattached).err().map(|e| e.to_string());
        assert!(err.is_some_and(|e| e.contains("dir_space needs attach")));
        Ok(())
    }
    /// Every particle of one emitter as (frame, position, velocity, seed), in draw order.
    fn emitter_particles(fx: &Effects, emitter: usize) -> Vec<(usize, [f64; 3], [f64; 3], u32)> {
        fx.frames
            .iter()
            .enumerate()
            .flat_map(|(f, ps)| {
                ps.iter()
                    .filter(move |p| p.emitter == emitter)
                    .map(move |p| (f, p.pos.a(), p.vel.a(), p.seed))
            })
            .collect()
    }
    const FALLING_SPARK: &str = r#"{"kind":"sparks","pos":[0,1,0],"dir":[0,-1,0],"spread_deg":10,"speed":2,"count":3,"life_s":1,"floor_y":0.2"#;
    fn falling_with(subs: &str) -> String {
        format!(r#"{{"vfx_particles":[{FALLING_SPARK}{subs}}}]}}"#)
    }
    const DUST_ON_COLLISION: &str = r#","sub_emitters":[{"on":"collision","emitter":{"kind":"dust","count":5,"life_s":0.3,"speed":0.5}}]"#;
    #[test]
    fn collision_sub_emitter_spawns_children_at_the_floor() -> R<()> {
        let fx = simulated(&falling_with(DUST_ON_COLLISION))?;
        let children = emitter_particles(&fx, 1);
        assert!(!children.is_empty());
        let first = children[0].0;
        for (f, pos, ..) in children.iter().filter(|c| c.0 == first) {
            // Spawned on the floor plane, then moved at most one frame at child speed.
            assert!((pos[1] - 0.2).abs() < 0.05, "frame {f}: y={}", pos[1]);
        }
        // No child exists before any parent has reached the floor.
        assert!(first > 0);
        assert!(
            emitter_particles(&fx, 0)
                .iter()
                .filter(|p| p.0 < first)
                .all(|p| p.1[1] > 0.2)
        );
        Ok(())
    }
    #[test]
    fn sub_emitter_children_are_deterministic_and_leave_parents_untouched() -> R<()> {
        let with_subs = simulated(&falling_with(DUST_ON_COLLISION))?;
        let again = simulated(&falling_with(DUST_ON_COLLISION))?;
        assert_eq!(
            emitter_particles(&with_subs, 1),
            emitter_particles(&again, 1)
        );
        let without = simulated(&falling_with(""))?;
        assert!(emitter_particles(&without, 1).is_empty());
        assert_eq!(
            emitter_particles(&with_subs, 0),
            emitter_particles(&without, 0)
        );
        Ok(())
    }
    #[test]
    fn zero_probability_spawns_nothing() -> R<()> {
        let subs =
            r#","sub_emitters":[{"on":"collision","probability":0,"emitter":{"kind":"dust"}}]"#;
        assert!(emitter_particles(&simulated(&falling_with(subs))?, 1).is_empty());
        Ok(())
    }
    #[test]
    fn expire_sub_emitter_spawns_at_end_of_life() -> R<()> {
        let json = r#"{"vfx_particles":[{"kind":"sparks","pos":[0,1,0],"count":1,"speed":1,"spread_deg":0,"gravity":0,"drag":0,"life_s":0.5,"sub_emitters":[{"on":"expire","emitter":{"kind":"dust","count":2,"speed":0,"gravity":0}}]}]}"#;
        let fx = simulated(json)?;
        // Frame 15 is the last frame of the parent (t = 0.5 s).
        let parent = emitter_particles(&fx, 0);
        let (_, _, vel, _) = parent.last().copied().unwrap();
        let expected = V(0., 1., 0.) + V::from(vel) * 0.5;
        let children = emitter_particles(&fx, 1);
        assert!(!children.is_empty());
        for (_, pos, ..) in &children {
            assert!((V::from(*pos) - expected).len() < 1e-9);
        }
        Ok(())
    }
    #[test]
    fn sub_emitters_are_one_level_deep() -> R<()> {
        let nested = r#","sub_emitters":[{"on":"collision","emitter":{"kind":"dust","sub_emitters":[{"on":"expire","emitter":{"kind":"embers"}}]}}]"#;
        let fx = simulated(&falling_with(nested))?;
        assert_eq!(fx.emitters.len(), 2);
        assert!(fx.frames.iter().flatten().all(|p| p.emitter < 2));
        Ok(())
    }
}
