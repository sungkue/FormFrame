use crate::{
    R,
    color::{self, Space},
    fail,
    json::*,
    material::{Materials, Texture, fbm},
    math::{M, Q, Tr, V},
    vfx_physics::{
        EmissionCurve, SpawnShape, blackbody_gain, blackbody_rgb, cracks_coverage, hg4pi,
        lit_normal_ts, spawn_local, streak_tail,
    },
};
use std::{mem::size_of, sync::Arc};

mod kicks;
mod lights;
mod sort;
mod trail;
pub use kicks::Kick;
pub use lights::EmitterLight;
pub(crate) use sort::Quad;

/// Every VFX colour: linear, 1 = white, any finite value >= 0.
const HDR: Space = Space::LinearHdr(f64::INFINITY);
/// XOR on a particle seed that starts the second random stream: draws for fields added after the
/// first stream's order was fixed (`random` on the seed itself stays as it was).
const SEED2: u32 = 0x68E3_1DA4;
/// Baseline life samples for nonlinear emission. Keep every authored key too.
const TRACK: usize = 17;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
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

#[derive(Clone, Copy, Debug)]
struct ScaleKey {
    t: f64,
    scale: f64,
    curve: ScaleCurve,
}

#[derive(Debug)]
pub struct Clock {
    stops: Vec<(f64, f64)>,
    scales: Vec<ScaleKey>,
}

// Decimal endpoints can differ by a few ulps after subtracting earlier pauses.
pub(crate) fn time_before(a: f64, b: f64) -> bool {
    b - a > 8. * f64::EPSILON * a.abs().max(b.abs()).max(1.)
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
            || stops
                .windows(2)
                .any(|w| time_before(w[1].0, w[0].0 + w[0].1))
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
                if time_before(t, s) {
                    break;
                }
                if !time_before(s + d, t) {
                    return s - held;
                }
                held += d
            }
            return t - held;
        }
        let mut paused = 0.0;
        for &(s, d) in &self.stops {
            if time_before(t, s) {
                break;
            }
            let start = self.raw_integral(s);
            // Reusing the boundary time avoids a tiny positive dt on a held physics frame.
            if !time_before(s + d, t) {
                return (start - paused).max(0.);
            }
            paused += self.raw_integral(s + d) - start;
        }
        (self.raw_integral(t) - paused).max(0.0)
    }

    /// Output seconds to world (VFX) seconds: time_scale_keys applied, hitstops not; identity
    /// without time_scale_keys.
    pub fn world_at(&self, t: f64) -> f64 {
        if self.scales.is_empty() {
            t
        } else {
            self.raw_integral(t)
        }
    }

    /// Output frame `f` in frames of world time (`world_at`), at which camera_keys and light_keys
    /// are read. Without a ramp it is `f` exactly; `f / fps * fps` can miss the integer.
    pub fn world_frame(&self, f: usize, fps: f64) -> f64 {
        if self.has_speed_ramp() {
            crate::keys::frame(self.world_at(f as f64 / fps), fps)
        } else {
            f as f64
        }
    }

    /// World seconds (`world_at`) to actor seconds (`at`): removes the hitstop pauses, so
    /// `world_to_actor(world_at(t)) == at(t)`.
    pub fn world_to_actor(&self, w: f64) -> f64 {
        if self.scales.is_empty() {
            return self.at(w);
        }
        let mut paused = 0.0;
        for &(s, d) in &self.stops {
            let (a, b) = (self.raw_integral(s), self.raw_integral(s + d));
            if time_before(w, a) {
                break;
            }
            if !time_before(b, w) {
                return (a - paused).max(0.);
            }
            paused += b - a;
        }
        (w - paused).max(0.0)
    }

    pub fn duration_checked(&self, sim_dur: f64) -> R<f64> {
        if self.scales.is_empty() {
            let mut t = sim_dur;
            for &(s, d) in &self.stops {
                if time_before(t, s) {
                    break;
                }
                t += d
            }
            return Ok(t);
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

    /// True when output second `out_s` falls inside a hitstop pause interval,
    /// using the exact same `time_before` rule as [`Clock::at`].
    pub fn is_hitstop_at(&self, out_s: f64) -> bool {
        for &(s, d) in &self.stops {
            if time_before(out_s, s) {
                break;
            }
            if !time_before(s + d, out_s) {
                return true;
            }
        }
        false
    }

    /// First and last frame in `start..=end` whose world time lies in `t0..=t1`.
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
            let st = self.world_at(f as f64 / fps);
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
/// `<path>.attach.space` of a particle, impact or fluid vent: world, actor or bone (default, today's
/// attach); camera is for lights only.
pub(crate) fn attach_space(at: &J, path: &str) -> R<crate::bind::Space> {
    let field = format!("{path}.attach.space");
    match crate::bind::Space::parse(&at["space"], crate::bind::Space::Bone, &field)? {
        crate::bind::Space::Camera => fail(&format!(
            "{field}: camera is accepted on point_lights and spot_lights only"
        )),
        space => Ok(space),
    }
}
/// The attach point `bind::place_point` gives, from `sample_world` at actor seconds `t`: A = the bone
/// origin; world A + offset, actor A + unit(actor axes · offset)·|offset|, bone the offset in bone axes.
pub(crate) fn attach_point(
    sample_world: &impl Fn(usize, Option<usize>, V, f64) -> V,
    actor: usize,
    bone: Option<usize>,
    offset: V,
    space: crate::bind::Space,
    t: f64,
) -> V {
    use crate::bind::Space as S;
    match space {
        // camera: refused by `attach_space`
        S::Bone | S::Camera => sample_world(actor, bone, offset, t),
        S::World => sample_world(actor, bone, V::default(), t) + offset,
        S::Actor => {
            let axes =
                sample_world(actor, None, offset, t) - sample_world(actor, None, V::default(), t);
            sample_world(actor, bone, V::default(), t) + axes.unit() * offset.len()
        }
    }
}
/// Contact bones of `on_contact` without bones: feet (ankle, foot, paw, toe, heel), else hands.
pub(crate) fn contact_bones(m: &crate::model::Model) -> Vec<usize> {
    let named = |keys: &[&str]| -> Vec<usize> {
        m.names
            .iter()
            .enumerate()
            .filter(|(_, n)| {
                let l = n.to_ascii_lowercase();
                keys.iter().any(|k| l.contains(k))
            })
            .map(|(i, _)| i)
            .collect()
    };
    let feet = named(&["ankle", "foot", "paw", "toe", "heel"]);
    if feet.is_empty() {
        named(&["hand", "wrist"])
    } else {
        feet
    }
}
struct Anchor {
    actor: usize,
    bone: Option<usize>,
    offset: V,
    space: crate::bind::Space,
}
pub struct Request {
    pub t: f64,
    pub actor: usize,
    pub bone: Option<usize>,
    pub offset: V,
    /// Axes of `offset` (`attach.space`; bone for trails).
    pub space: crate::bind::Space,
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
    /// `blend: "premul"`: keep = 1 − (1 − keep)·occlusion; None for add and alpha.
    occlusion: Option<f64>,
}
impl Paint {
    fn new(j: &J, colors: [V; 2], intensity: f64, add: bool, texture: Option<usize>) -> R<Self> {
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
                .then(|| color::parse(&j["edge_color"], HDR, "edge_color").map(V::from))
                .transpose()?,
            texture,
            opacity: j["opacity"].opt_f(0.9)?,
            add: j["blend"].s().map_or(add, |s| s == "add"),
            occlusion: None,
        })
    }
}
struct Trail {
    /// Request path, for `emitter_summary`.
    path: String,
    first: usize,
    count: usize,
    history: f64,
    soft_depth: f64,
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
/// `floor_mode` at height `y` (emitter `floor_y`, else the shot's, else 0).
#[derive(Clone, Copy, Debug)]
enum Floor {
    None,
    /// Normal velocity × −restitution; `keep`: fraction of the horizontal velocity and of the spin.
    Bounce {
        y: f64,
        restitution: f64,
        keep: [f64; 2],
    },
    /// Frozen at the floor for the rest of its life.
    Splat {
        y: f64,
    },
    /// On the floor: no vertical velocity, horizontal × exp(−friction·dt) per step.
    Slide {
        y: f64,
        friction: f64,
    },
    /// Gone at the hit (collision sub-emitters still fire; no expire event).
    Kill {
        y: f64,
    },
}
/// `spawn`, parsed at the request boundary; used only while births are made.
enum Spawn {
    /// A local shape whose +Y turns onto `axis` (`spawn.normal`, default the emitter `dir`).
    Shape { shape: SpawnShape, axis: V },
    /// Uniform by length along the joints of `bones` (in order) at birth, plus a ball of `radius`.
    Bones {
        actor: usize,
        bones: Vec<usize>,
        radius: f64,
    },
    /// Area-weighted on the actor's meshes matching `pattern`, skinned at birth; with `band`, only
    /// where the erosion height h is within [th − band, th].
    Mesh {
        actor: usize,
        pattern: Option<String>,
        band: Option<f64>,
    },
}
/// `velocity`: the direction a birth's speed cone is centred on.
#[derive(Clone, Copy)]
enum Aim {
    Dir,
    /// Away from the spawn centre (the spawn normal at the centre itself).
    Radial,
    Tangent,
    Normal,
}
#[derive(Clone, Copy, PartialEq)]
struct MeshParticle {
    model_idx: usize,
    /// Diagonal of the model's rest bounds, model units.
    diag: f64,
    scale_range: [f64; 2],
    spin_deg: f64,
    splat_scale: [f64; 3],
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
    Smoke {
        alpha_erosion: f64,
    },
    InkPuff {
        alpha_erosion: f64,
        ink_edge: f64,
    },
    Bolt(Bolt),
    Decal {
        rotation: f64,
        spin: f64,
        cracks: Option<Cracks>,
    },
    Mesh(MeshParticle),
}
/// `pattern: "cracks"` of a decal (`vfx_physics::cracks_coverage`).
#[derive(Clone, Copy, PartialEq)]
struct Cracks {
    /// `cell_m`; None: 0.18 × the decal radius.
    cell_m: Option<f64>,
    width: f64,
    radial: f64,
}
/// `shading: "lit"` parameters (`lit`), w3v §2.5.
#[derive(Clone, Copy)]
struct Lit {
    wrap: f64,
    curvature: f64,
    bump: f64,
    scatter: f64,
    scatter_g: f64,
}
/// `vortex`: a = strength·(axis × r̂)·min(|r|/radius, radius/|r|) − pull·r̂, r the offset from the
/// axis through the birth's emitter centre.
#[derive(Clone, Copy, Debug)]
struct Vortex {
    axis: V,
    strength: f64,
    radius: f64,
    pull: f64,
}
impl Vortex {
    fn accel(self, p: V, centre: V) -> V {
        let d = p - centre;
        let r = d - self.axis * d.dot(self.axis);
        let len = r.len();
        if len <= 0. {
            return V::default();
        }
        let out = r * (1. / len);
        self.axis.cross(out) * (self.strength * (len / self.radius).min(self.radius / len))
            - out * self.pull
    }
}
impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Sparks => "sparks",
            Kind::Dust => "dust",
            Kind::Embers => "embers",
            Kind::Rain => "rain",
            Kind::Ring => "ring",
            Kind::Smoke { .. } => "smoke",
            Kind::InkPuff { .. } => "ink_puff",
            Kind::Bolt(_) => "bolt",
            Kind::Decal { .. } => "decal",
            Kind::Mesh(_) => "mesh",
        }
    }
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
    /// Trunk segments, a power of two (`segments`); branches half, sub-branches a quarter.
    segments: usize,
    /// `beam_core` (0: none), `core_color` and `scroll_hz`.
    core: f64,
    core_color: [f64; 3],
    scroll_hz: f64,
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
    /// Keys over normalized life (`life_keys`); empty: the 2-key `size`, `color` and opacity·(1−u).
    life_size: Vec<(f64, f64)>,
    /// Multiplied by intensity.
    life_color: Vec<(f64, V)>,
    life_alpha: Vec<(f64, f64)>,
    /// `profile: "none"`: no shape mask on the sprite.
    unmasked: bool,
    forces: Forces,
    /// attach.inherit_velocity: multiplier of the attach point's velocity added at birth.
    inherit: f64,
    /// Sparks and rain: streak half-width as a fraction of the radius, and seconds of
    /// screen-plane velocity added to the half-length.
    streak: [f64; 2],
    /// `tail_fade` (sparks, rain): alpha × (1 − tail_fade·(1 − t)) along the streak, head at the particle.
    tail_fade: f64,
    /// `size_jitter`, `color_jitter`: radius and colour × (1 + j(2r − 1)) per particle.
    jitter: [f64; 2],
    /// `roll`: Some(`spin_deg_s` in rad/s); the sprite turns by 2π·r + spin·(±1)·age.
    roll: Option<f64>,
    /// `stretch_s`: seconds of screen velocity added to the half-length along it.
    stretch: f64,
    /// `opacity_keys` (world seconds, factor), linear between keys, held outside.
    opacity_keys: Vec<(f64, f64)>,
    /// Temperature emission rgb over life (`emission` gain applied): replaces the colour of
    /// additive emitters, adds to the others.
    emission: Option<Vec<(f64, V)>>,
    floor: Floor,
    /// `light` (lights.rs).
    light: Option<lights::LightSpec>,
    /// `trail` (trail.rs).
    trail: Option<trail::TrailSpec>,
    /// `shading: "lit"`.
    lit: Option<Lit>,
    /// Request path, for `emitter_summary`.
    path: String,
}
/// The four draw-time draws of a particle's second stream: size, colour, roll angle, spin sign.
fn looks(seed: u32) -> [f64; 4] {
    let mut s = seed ^ SEED2;
    [(); 4].map(|_| random(&mut s))
}
impl Emitter {
    /// `opacity_keys` factor at world second `t`.
    fn fade(&self, t: f64) -> f64 {
        if self.opacity_keys.is_empty() {
            1.
        } else {
            at_life(&self.opacity_keys, t, lerp)
        }
    }
    /// Points particle `p` covers (its centre twice, or a bolt's start and end) and the drawn radius
    /// around them, metres; a mesh particle's radius is half its model diagonal at its scale.
    fn span(&self, p: &Particle) -> ([V; 2], f64) {
        match self.kind {
            Kind::Mesh(mp) => {
                let s = mp.scale_range[0] + (mp.scale_range[1] - mp.scale_range[0]) * p.scale_u;
                ([p.pos; 2], 0.5 * mp.diag * s)
            }
            Kind::Bolt(bolt) => {
                let end = bolt
                    .target
                    .map_or_else(|| p.pos + V::from(bolt.direction), V::from);
                ([p.pos, end], self.sample(p).0)
            }
            _ => ([p.pos; 2], self.sample(p).0),
        }
    }
    /// Radius, colour and alpha factor of particle `p` as drawn: `life_sample` with its jitter.
    fn sample(&self, p: &Particle) -> (f64, V, f64) {
        let (r, c, a) = self.life_sample(p.u);
        if self.jitter == [0.; 2] {
            return (r, c, a);
        }
        let [size, color, ..] = looks(p.seed);
        (
            r * (1. + self.jitter[0] * (2. * size - 1.)),
            c * (1. + self.jitter[1] * (2. * color - 1.)),
            a,
        )
    }
    /// The temperature emission inside `sample`'s colour (jitter applied), which lit sprites add
    /// after lighting instead.
    fn glow(&self, p: &Particle) -> V {
        let Some(track) = &self.emission else {
            return V::default();
        };
        at_life(track, p.u, V::lerp) * (1. + self.jitter[1] * (2. * looks(p.seed)[1] - 1.))
    }
    /// Sprite radius, colour (intensity and emission applied) and alpha factor at normalized life `u`.
    fn life_sample(&self, u: f64) -> (f64, V, f64) {
        let r = if self.life_size.is_empty() {
            self.size[0] + (self.size[1] - self.size[0]) * u
        } else {
            at_life(&self.life_size, u, lerp)
        };
        let c = if self.life_color.is_empty() {
            self.paint.colors[0].lerp(self.paint.colors[1], u)
        } else {
            at_life(&self.life_color, u, V::lerp)
        };
        let c = match &self.emission {
            Some(track) if self.paint.add => at_life(track, u, V::lerp),
            Some(track) => c + at_life(track, u, V::lerp),
            None => c,
        };
        let a = if self.life_alpha.is_empty() {
            1. - u
        } else {
            at_life(&self.life_alpha, u, lerp)
        };
        (r, c, a)
    }
}
/// Accelerations on a particle, world frame.
#[derive(Debug)]
struct Forces {
    /// m/s².
    gravity: V,
    drag: f64,
    /// Air velocity in m/s that drag pulls the particle velocity toward.
    wind: Option<V>,
    field: Option<Arc<dyn crate::ext::ParticleWind>>,
    turbulence: Option<Turbulence>,
    buoyancy: Option<Buoyancy>,
    vortex: Option<Vortex>,
}
/// Boussinesq lift of a hot particle: a_y += k·max(T − ambient, 0)/T, T at its life fraction.
#[derive(Debug)]
struct Buoyancy {
    /// `buoyancy`·9.81 m/s².
    k: f64,
    /// `ambient_k`.
    ambient: f64,
    /// Kelvin at normalized life keys.
    temps: Vec<(f64, f64)>,
}
/// Curl-noise acceleration field.
#[derive(Clone, Copy, Debug)]
struct Turbulence {
    /// m/s² per unit curl.
    strength: f64,
    /// Metres per noise lattice unit.
    scale: f64,
    /// Lattice units per second the field drifts along its Z.
    speed: f64,
    seed: u32,
}
impl Turbulence {
    fn accel(self, p: V, t: f64) -> V {
        let q = [
            p.0 / self.scale,
            p.1 / self.scale,
            p.2 / self.scale + self.speed * t,
        ];
        V::from(crate::noise::Node::Perlin.curl3(self.seed, q, 1e-3)) * self.strength
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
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
#[derive(Clone, Copy, Debug)]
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
    jitter: [f64; 2],
    life: f64,
    /// The child's `life_jitter`.
    life_jitter: f64,
}
/// Floor plane plus optional box a parent particle can hit once.
#[derive(Clone, Copy, Debug)]
struct Collision {
    floor_y: f64,
    aabb: Option<[V; 2]>,
}
#[derive(Clone, Copy)]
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
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fate {
    Moving,
    Splatted,
    Killed,
}
/// Fixed-step (120 Hz) particle integrator state.
#[derive(Clone, Copy)]
struct Motion {
    p: V,
    v: V,
    rot: [f64; 3],
    rot_vel: [f64; 3],
    fate: Fate,
    collided: bool,
    tick: usize,
    /// A point on the `vortex` axis: the emitter centre at birth.
    centre: V,
}
impl Motion {
    fn advance(
        &mut self,
        b: &Birth,
        forces: &Forces,
        clock: &Clock,
        target: usize,
        collision: Option<&Collision>,
        floor: Floor,
    ) -> Option<Hit> {
        let dt = DT;
        let damping = (-forces.drag * dt).exp();
        let mut hit = None;
        while self.tick < target {
            if self.fate == Fate::Moving {
                let before = self.p;
                let mut accel = forces.gravity;
                if let Some(turbulence) = forces.turbulence {
                    accel = accel + turbulence.accel(self.p, b.time + self.tick as f64 * dt);
                }
                if let Some(lift) = &forces.buoyancy {
                    let t = at_life(&lift.temps, self.tick as f64 * dt / b.life, lerp);
                    accel.1 += lift.k * (t - lift.ambient).max(0.) / t;
                }
                if let Some(vortex) = forces.vortex {
                    accel = accel + vortex.accel(self.p, self.centre);
                }
                let wind = forces.wind.or_else(|| {
                    let field = forces.field.as_ref()?;
                    let t = clock.world_to_actor(b.time + self.tick as f64 * dt);
                    Some(field.velocity(t, self.p))
                });
                self.v = match wind {
                    None => (self.v + accel * dt) * damping,
                    Some(wind) => wind + (self.v - wind + accel * dt) * damping,
                };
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
                match floor {
                    Floor::Bounce {
                        y,
                        restitution,
                        keep,
                    } if self.p.1 <= y && self.v.1 < 0.0 => {
                        self.p.1 = y;
                        self.v.1 = -self.v.1 * restitution;
                        self.v.0 *= keep[0];
                        self.v.2 *= keep[0];
                        for rv in &mut self.rot_vel {
                            *rv *= keep[1];
                        }
                    }
                    Floor::Splat { y } if self.p.1 <= y => {
                        self.p.1 = y + 0.002;
                        self.v = V::default();
                        self.rot[0] = 0.0;
                        self.rot[2] = 0.0;
                        self.rot_vel = [0.0; 3];
                        self.fate = Fate::Splatted;
                    }
                    Floor::Slide { y, friction } if self.p.1 <= y => {
                        let keep = (-friction * dt).exp();
                        self.p.1 = y;
                        self.v = V(self.v.0 * keep, 0., self.v.2 * keep);
                    }
                    Floor::Kill { y } if self.p.1 <= y => self.fate = Fate::Killed,
                    _ => {}
                }
            }
            self.tick += 1;
        }
        hit
    }
    /// Position at `age` seconds, extrapolated from the last whole tick.
    fn position(&self, age: f64) -> V {
        if self.fate == Fate::Moving {
            self.p + self.v * (age - self.tick as f64 * DT)
        } else {
            self.p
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
    /// `_start` is unused: a trigger mask is indexed by frame from 0.
    pub fn active_at(&self, frame: usize, _start: usize, vfx_t: f64) -> bool {
        if let Some(mask) = &self.active_frames {
            mask.get(frame).copied().unwrap_or(false)
        } else {
            vfx_t >= self.t0 - 1e-12 && vfx_t <= self.t1 + 1e-12
        }
    }
}
pub(crate) struct TriggerEvent {
    pub(crate) frame: usize,
    /// World seconds.
    pub(crate) vfx_t: f64,
    pub(crate) pos: Option<V>,
    pub(crate) bone: Option<usize>,
}
/// A trigger evaluated over frames `0..=end`, so a partial render sees the events of the full one.
pub(crate) struct ResolvedTrigger {
    pub(crate) kind: &'static str,
    /// Indexed by frame.
    pub(crate) active_frames: Vec<bool>,
    pub(crate) events: Vec<TriggerEvent>,
    /// Kind-specific measurements for the result row (on_contact ground and approach speeds,
    /// bone_speed_above peak).
    pub(crate) measured: Vec<(&'static str, J)>,
}
struct TriggerRecord {
    source: &'static str,
    kind: &'static str,
    frames: Vec<usize>,
    measured: Vec<(&'static str, J)>,
}
#[derive(Clone, Copy, Debug)]
struct Particle {
    pos: V,
    vel: V,
    rot: [f64; 3],
    splatted: bool,
    scale_u: f64,
    u: f64,
    emitter: usize,
    seed: u32,
    /// Birth order, children after every parent: strictly increasing along each frame's list.
    id: u32,
}
struct Birth {
    time: f64,
    origin: Option<usize>,
    /// Unattached: world position. Attached: offset from the attach point (spawn shape), turned
    /// with the attach frame under `dir_space` attach.
    pos: V,
    velocity: V,
    rot: [f64; 3],
    rot_vel: [f64; 3],
    scale_u: f64,
    life: f64,
    emitter: usize,
    seed: u32,
    /// The `vortex` axis point when unattached (attached: the attach point); zero without vortex.
    centre: V,
}
// Keep the state *before* finding terminal events. Appending frames may bring
// more parents and change the draw IDs of every child.
type ParentState = (Motion, Option<Hit>);
struct ParticleBake {
    parents: Vec<Option<ParentState>>,
    frames: Arc<Vec<Vec<Particle>>>,
    born: usize,
}

impl ParticleBake {
    fn bytes(&self, k: &ParticleKey) -> usize {
        k.bytes()
            + self.parents.capacity() * size_of::<Option<ParentState>>()
            + self.frames.capacity() * size_of::<Vec<Particle>>()
            + self
                .frames
                .iter()
                .map(|v| v.capacity() * size_of::<Particle>())
                .sum::<usize>()
    }
}

#[derive(PartialEq, Eq, Hash)]
struct ParticleKey {
    end: usize,
    solver: String,
    initial: Vec<u64>,
    samples: Vec<u64>,
}

impl ParticleKey {
    fn new(
        fx: &Effects,
        births: &[Birth],
        start: usize,
        end: usize,
        fps: f64,
        clock: &Clock,
        limit: usize,
    ) -> Option<Self> {
        // The actor bake has already resolved every attachment. Include point
        // indices, inherited motion samples, local direction axes and the entire
        // bolt path; actor name or spawn position alone is insufficient.
        let points = if births.iter().any(|b| b.origin.is_some()) {
            fx.points.as_slice()
        } else {
            &[]
        };
        let words = births
            .len()
            .saturating_mul(21)
            .saturating_add(points.len().saturating_mul(13));
        if births.is_empty() || words.saturating_mul(size_of::<u64>()) > limit {
            return None;
        }
        use std::fmt::Write;
        let mut solver = format!("{start}:{fps:?}:{clock:?}");
        for e in &fx.emitters {
            write!(
                solver,
                "|{:?}",
                (
                    &e.forces,
                    e.floor,
                    e.collision,
                    &e.subs,
                    e.inherit,
                    e.dir_space == DirSpace::Attach,
                    matches!(e.kind, Kind::Bolt(_))
                )
            )
            .unwrap();
        }
        if solver.capacity().saturating_add(words * size_of::<u64>()) > limit {
            return None;
        }
        let mut samples = Vec::with_capacity(13 * points.len());
        for p in points {
            samples.push(p.t.to_bits());
            samples.extend(p.pos.a().map(f64::to_bits));
            for axis in p.frame.0 {
                samples.extend(axis.a().map(f64::to_bits));
            }
        }
        let mut initial = Vec::with_capacity(21 * births.len());
        for b in births {
            initial.extend([
                b.time.to_bits(),
                b.life.to_bits(),
                b.scale_u.to_bits(),
                b.emitter as u64,
                b.seed as u64,
                b.origin.unwrap_or(usize::MAX) as u64,
            ]);
            for v in [b.pos.a(), b.velocity.a(), b.rot, b.rot_vel, b.centre.a()] {
                initial.extend(v.map(f64::to_bits));
            }
        }
        Some(Self {
            end,
            solver,
            initial,
            samples,
        })
    }

    fn bytes(&self) -> usize {
        size_of::<Self>()
            + self.solver.capacity()
            + (self.initial.capacity() + self.samples.capacity()) * size_of::<u64>()
            + 5 * size_of::<usize>()
    }

    fn extends(&self, old: &Self) -> bool {
        old.end < self.end
            && self.solver == old.solver
            && self.initial.starts_with(&old.initial)
            && self.samples.starts_with(&old.samples)
    }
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
    frames: Arc<Vec<Vec<Particle>>>,
    /// World seconds of each simulated frame (index like `frames`), set by `simulate`.
    times: Vec<f64>,
    trigger_records: Vec<TriggerRecord>,
    lights: lights::Lights,
    sort: sort::Order,
    /// Fired `shake` kicks; `Views::shoot` applies them.
    pub kicks: Vec<Kick>,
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
            let (_, color, alpha) = e.sample(p);
            let color = color.a();
            let opacity = (e.paint.opacity * alpha * e.fade(self.times[i])).clamp(0.0, 1.0);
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
    /// Rows of `result.vfx_emitters`: emitters, then trail spans.
    pub fn emitter_count(&self) -> usize {
        self.emitters.len() + self.trails.len()
    }
    /// What frame index `i` (as in `draw`) holds once `simulate` ran: (`vfx_emitters` row, centre,
    /// radius), world metres, per particle (a bolt spans start to end) and per trail span with
    /// samples on the frame.
    pub fn sources_at(&self, i: usize) -> Vec<(u32, V, f64)> {
        let mut out: Vec<(u32, V, f64)> = self
            .frames
            .get(i)
            .into_iter()
            .flatten()
            .map(|p| {
                let ([a, b], r) = self.emitters[p.emitter].span(p);
                (p.emitter as u32, (a + b) * 0.5, (b - a).len() * 0.5 + r)
            })
            .collect();
        let Some(&t) = self.times.get(i) else {
            return out;
        };
        for (k, tr) in self.trails.iter().enumerate() {
            let far = V(f64::INFINITY, f64::INFINITY, f64::INFINITY);
            let (mut lo, mut hi) = (far, -far);
            for pair in self.points[tr.first..tr.first + 2 * tr.count].chunks(2) {
                if (t - tr.history..=t + 1e-10).contains(&pair[0].t) {
                    for q in pair {
                        lo = V(lo.0.min(q.pos.0), lo.1.min(q.pos.1), lo.2.min(q.pos.2));
                        hi = V(hi.0.max(q.pos.0), hi.1.max(q.pos.1), hi.2.max(q.pos.2));
                    }
                }
            }
            if lo.0 <= hi.0 {
                let row = (self.emitters.len() + k) as u32;
                out.push((row, (lo + hi) * 0.5, (hi - lo).len() * 0.5));
            }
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
            let velocity = aim(
                dir,
                sub.spread,
                sub.speed,
                sub.jitter,
                velocity_draws(&mut seed),
            ) + hit.velocity * sub.inherit_velocity;
            out.push(Birth {
                time: hit.time,
                origin: None,
                pos: hit.pos,
                velocity,
                rot: [0.; 3],
                rot_vel: [0.; 3],
                scale_u: 0.,
                life: jittered(sub.life, sub.life_jitter, &mut birth_stream(seed)),
                emitter: sub.emitter,
                seed,
                centre: hit.pos,
            });
        }
    }
}
/// Every particle emitter in document order with its request path; a sub-emitter's child follows
/// its parent together with the sub-emitter entry that spawns it.
fn particle_entries(j: &J) -> R<Vec<(String, &J, Option<&J>)>> {
    let mut out = Vec::new();
    for (i, e) in j["vfx_particles"].list()?.iter().enumerate() {
        out.push((format!("vfx_particles[{i}]"), e, None));
        for (k, sub) in e["sub_emitters"].list()?.iter().enumerate() {
            out.push((
                format!("vfx_particles[{i}].sub_emitters[{k}].emitter"),
                &sub["emitter"],
                Some(sub),
            ));
        }
    }
    Ok(out)
}
/// `j[key]` as `[[u, value], ...]` over normalized life u (0..=1, strictly increasing); empty
/// when absent.
fn life_keys<T>(j: &J, path: &str, key: &str, value: impl Fn(&J) -> R<T>) -> R<Vec<(f64, T)>> {
    let mut out: Vec<(f64, T)> = Vec::new();
    for (i, k) in j[key].list()?.iter().enumerate() {
        let at = format!("{path}.{key}[{i}]");
        let [u, v] = k.items()? else {
            return fail(&format!("{at}: expected [u, value]"));
        };
        let u = u.f()?;
        if !(0.0..=1.0).contains(&u) || out.last().is_some_and(|p| p.0 >= u) {
            return fail(&format!(
                "{at}: u {u} must be in 0..=1 and above the previous key's u"
            ));
        }
        out.push((u, value(v).map_err(|e| format!("{at}: {e}"))?));
    }
    Ok(out)
}
/// Value at life `u` of keys from `life_keys`, held at the first and last key outside them.
fn at_life<T: Copy>(keys: &[(f64, T)], u: f64, lerp: impl Fn(T, T, f64) -> T) -> T {
    let i = keys.partition_point(|k| k.0 <= u);
    if i == 0 {
        return keys[0].1;
    }
    let (u0, a) = keys[i - 1];
    match keys.get(i) {
        Some(&(u1, b)) => lerp(a, b, (u - u0) / (u1 - u0)),
        None => a,
    }
}
fn lerp(a: f64, b: f64, x: f64) -> f64 {
    a + (b - a) * x
}
fn reserve(budget: &mut usize, bytes: usize) -> R<()> {
    *budget = budget
        .checked_sub(bytes)
        .ok_or("VFX snapshots exceed working memory estimate")?;
    Ok(())
}
pub(crate) fn random(seed: &mut u32) -> f64 {
    *seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
    f64::from(*seed) / 4294967296.
}
/// A particle's three first-stream velocity draws in their fixed order: cone angle, cone cosine,
/// speed factor.
fn velocity_draws(seed: &mut u32) -> [f64; 3] {
    [random(seed), random(seed), random(seed)]
}
/// Velocity in the cone of half-angle `spread` about `dir` from `velocity_draws`; `jitter`: (low,
/// span) of the speed factor.
fn aim(dir: V, spread: f64, speed: f64, jitter: [f64; 2], [angle, cone, factor]: [f64; 3]) -> V {
    let theta = angle * std::f64::consts::TAU;
    let cos = 1. - cone * (1. - spread.cos());
    let axis = dir.perp();
    (dir * cos + (axis * theta.cos() + dir.cross(axis) * theta.sin()) * (1. - cos * cos).sqrt())
        * (speed * (jitter[0] + jitter[1] * factor))
}
/// The second stream at birth: after the four draws `looks` takes at draw time.
fn birth_stream(seed: u32) -> u32 {
    let mut s = seed ^ SEED2;
    for _ in 0..4 {
        random(&mut s);
    }
    s
}
/// `value` × (1 + j(2r − 1)), r drawn from `stream`.
fn jittered(value: f64, j: f64, stream: &mut u32) -> f64 {
    value * (1. + j * (2. * random(stream) - 1.))
}
/// The point a fraction `r` of the way along polyline `pts` by length (its only point when it has one).
fn along(pts: &[V], r: f64) -> V {
    let total: f64 = pts.windows(2).map(|w| (w[1] - w[0]).len()).sum();
    let mut left = r * total;
    for w in pts.windows(2) {
        let l = (w[1] - w[0]).len();
        if left <= l && l > 0. {
            return w[0].lerp(w[1], left / l);
        }
        left -= l;
    }
    pts.last().copied().unwrap_or_default()
}
#[allow(clippy::too_many_arguments)]
pub(crate) fn evaluate_trigger(
    trig: &J,
    path: &str,
    default_actor: usize,
    default_bone: Option<usize>,
    default_offset: V,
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
    let n_frames = end + 1;
    let mut active_frames = vec![false; n_frames];
    let mut events = Vec::new();
    let vfx_time = |f: usize| clock.world_at(f as f64 / fps);
    let sim_time = |f: usize| -> f64 { clock.at(f as f64 / fps) };
    let bone_at = |field: &str, name: &J| -> R<Option<usize>> {
        Ok(resolve(actor, Some(name.s()?))
            .map_err(|e| format!("{path}.trigger.{field} (actor {actor}): {e}"))?)
    };
    let named_bone = || -> R<Option<usize>> {
        if trig["bone"] != J::Null {
            bone_at("bone", &trig["bone"])
        } else {
            Ok(default_bone)
        }
    };

    match kind_s {
        "on_contact" => {
            let mut bones: Vec<usize> = Vec::new();
            if trig["bones"] != J::Null {
                for (i, item) in trig["bones"].items()?.iter().enumerate() {
                    if let Some(b) = bone_at(&format!("bones[{i}]"), item)? {
                        bones.push(b);
                    }
                }
            } else if trig["bone"] != J::Null {
                if let Some(b) = bone_at("bone", &trig["bone"])? {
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
            // frames before a contact whose bone speed counts as its approach speed (0.25 s)
            let approach_frames = (0.25 * fps).round() as usize;
            let mut grounds = Vec::with_capacity(bones.len());
            // (frame, bone, approach speed) per event, sorted like `events`
            let mut approach = Vec::new();
            for b in bones {
                let mut pts = Vec::with_capacity(n_frames);
                let mut ts = Vec::with_capacity(n_frames);
                for f in 0..=end {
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
                grounds.push(obj([("node", num(b)), ("y", J::Num(ground))]));
                let speeds: Vec<f64> = (0..n_frames)
                    .map(|f| {
                        let dt = if f > 0 {
                            (ts[f] - ts[f - 1]).max(0.0)
                        } else {
                            0.0
                        };
                        if f > 0 && dt > 1e-6 {
                            (pts[f] - pts[f - 1]).len() / dt
                        } else {
                            0.0
                        }
                    })
                    .collect();
                let mut prev_on = false;
                let mut last_fire_t = -1e9_f64;
                for (f, &spd) in speeds.iter().enumerate() {
                    let on = (pts[f].1 - ground) <= height && spd <= max_speed;
                    if on {
                        active_frames[f] = true;
                        let fire_edge = if edge == "stay" { on } else { !prev_on };
                        let cur_t = f as f64 / fps;
                        if fire_edge && (cur_t - last_fire_t) >= cooldown_s - 1e-9 {
                            last_fire_t = cur_t;
                            events.push(TriggerEvent {
                                frame: f,
                                vfx_t: vfx_time(f),
                                pos: Some(pts[f]),
                                bone: Some(b),
                            });
                            let window = &speeds[f.saturating_sub(approach_frames)..=f];
                            approach.push((f, b, window.iter().fold(0., |m: f64, &s| m.max(s))));
                        }
                    }
                    prev_on = on;
                }
            }
            events.sort_by_key(|e| (e.frame, e.bone.unwrap_or(usize::MAX)));
            approach.sort_by_key(|a| (a.0, a.1));
            Ok(ResolvedTrigger {
                kind: "on_contact",
                active_frames,
                events,
                measured: vec![
                    ("ground", arr(grounds)),
                    (
                        "approach_mps",
                        arr(approach.iter().map(|a| J::Num((a.2 * 100.).round() / 100.))),
                    ),
                ],
            })
        }
        "on_hitstop" => {
            let offset_frames = trig["offset_frames"].opt_f(0.)?.round() as isize;
            let filter_idx = (trig["index"] != J::Null)
                .then(|| trig["index"].u())
                .transpose()?;
            let bone = named_bone()?;
            for (idx, &(s, d)) in clock.stops().iter().enumerate() {
                if filter_idx.is_some_and(|want| want != idx) {
                    continue;
                }
                let f_entry = ((s * fps).round() as isize + offset_frames).max(0) as usize;
                let f_exit = (((s + d) * fps).floor() as isize + offset_frames)
                    .max(f_entry as isize) as usize;
                for flag in active_frames.iter_mut().take(f_exit + 1).skip(f_entry) {
                    *flag = true;
                }
                if f_entry <= end {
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
                measured: Vec::new(),
            })
        }
        "at_frames" => {
            let bone = named_bone()?;
            let mut frames = trig["frames"]
                .items()?
                .iter()
                .map(J::u)
                .collect::<R<Vec<_>>>()?;
            frames.sort_unstable();
            for f in frames.into_iter().filter(|&f| f <= end) {
                active_frames[f] = true;
                events.push(TriggerEvent {
                    frame: f,
                    vfx_t: vfx_time(f),
                    pos: bone.map(|b| sample_world(actor, Some(b), offset, sim_time(f))),
                    bone,
                });
            }
            Ok(ResolvedTrigger {
                kind: "at_frames",
                active_frames,
                events,
                measured: Vec::new(),
            })
        }
        "bone_speed_above" => {
            let threshold = trig["threshold"].f()?;
            if !threshold.is_finite() || threshold <= 0.0 {
                return fail("bone_speed_above threshold must be positive");
            }
            let hyst = trig["hysteresis"].opt_f(0.85)?;
            let min_frames = trig["min_frames"].opt_u(1)?;
            let Some(b) = named_bone()? else {
                return fail("bone_speed_above trigger requires a bone");
            };
            let mut pts = Vec::with_capacity(n_frames);
            let mut ts = Vec::with_capacity(n_frames);
            for f in 0..=end {
                let st = sim_time(f);
                ts.push(st);
                pts.push(sample_world(actor, Some(b), offset, st));
            }
            let mut active = false;
            let exit_thresh = threshold * hyst;
            let mut peak = (0.0_f64, 0usize);
            for i in 1..n_frames {
                let dt = (ts[i] - ts[i - 1]).max(0.0);
                if dt > 1e-6 {
                    let spd = (pts[i] - pts[i - 1]).len() / dt;
                    if spd > peak.0 {
                        peak = (spd, i);
                    }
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
                        events.push(TriggerEvent {
                            frame: j0,
                            vfx_t: vfx_time(j0),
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
                measured: vec![("peak_speed", J::Num(peak.0)), ("peak_frame", num(peak.1))],
            })
        }
        other => fail(&format!("unknown VFX trigger kind '{other}'")),
    }
}

fn key_radius(v: &J) -> R<f64> {
    let r = v.f()?;
    if r < 0. {
        return fail(&format!("radius {r} is negative; expected >= 0"));
    }
    Ok(r)
}
fn key_alpha(v: &J) -> R<f64> {
    let a = v.f()?;
    if !(0.0..=1.0).contains(&a) {
        return fail(&format!("alpha {a} is outside 0..=1"));
    }
    Ok(a)
}
/// Retain narrow temperature peaks between the uniform samples.
fn temperatures(e: &J, path: &str) -> R<Option<Vec<(f64, f64)>>> {
    let kelvin = |t: f64| -> R<f64> {
        if t > 0. {
            Ok(t)
        } else {
            fail(&format!("{t} K; expected > 0 kelvin"))
        }
    };
    let u = |k: usize| k as f64 / (TRACK - 1) as f64;
    if e["temperature"] != J::Null {
        let at = format!("{path}.temperature");
        let [a, b] = e["temperature"]
            .numbers::<2>()
            .and_then(|t| Ok([kelvin(t[0])?, kelvin(t[1])?]))
            .map_err(|err| format!("{at}: {err}"))?;
        return Ok(Some((0..TRACK).map(|k| (u(k), lerp(a, b, u(k)))).collect()));
    }
    let keys = life_keys(e, path, "temperature_keys", |v| kelvin(v.f()?))?;
    if keys.is_empty() {
        return Ok(None);
    }
    let mut samples = Vec::with_capacity(keys.len() + TRACK);
    let mut next = 0;
    for k in 0..TRACK {
        let t = u(k);
        while next < keys.len() && keys[next].0 <= t {
            samples.push(keys[next]);
            next += 1;
        }
        if next == 0 || keys[next - 1].0 != t {
            samples.push((t, at_life(&keys, t, lerp)));
        }
    }
    Ok(Some(samples))
}
/// `j[key]` as `[[t, factor], ...]`: world seconds strictly increasing, factor >= 0; empty when absent.
fn time_keys(j: &J, path: &str, key: &str) -> R<Vec<(f64, f64)>> {
    let mut out: Vec<(f64, f64)> = Vec::new();
    for (i, k) in j[key].list()?.iter().enumerate() {
        let at = format!("{path}.{key}[{i}]");
        let [t, f] = k.numbers::<2>().map_err(|e| format!("{at}: {e}"))?;
        if out.last().is_some_and(|p| p.0 >= t) || f < 0. {
            return fail(&format!(
                "{at}: [{t}, {f}]; expected seconds above the previous key's and a factor >= 0"
            ));
        }
        out.push((t, f));
    }
    Ok(out)
}
/// Request checks of `<path>.spawn`: local shapes through `SpawnShape::parse`, bones and mesh here.
fn check_spawn(s: &J, path: &str) -> R<()> {
    let at = format!("{path}.spawn");
    let shape = s["shape"].s().map_err(|e| format!("{at}.shape: {e}"))?;
    let local = ["surface", "inner", "angle_deg", "half", "height"];
    let unused: Vec<&str> = match shape {
        "bones" => {
            let bones = s["bones"].items().map_err(|e| format!("{at}.bones: {e}"))?;
            if bones.is_empty() {
                return fail(&format!(
                    "{at}.bones: empty; expected one or more bone names"
                ));
            }
            for (i, b) in bones.iter().enumerate() {
                b.s().map_err(|e| format!("{at}.bones[{i}]: {e}"))?;
            }
            let radius = s["radius"].opt_f(0.)?;
            if radius < 0. {
                return fail(&format!("{at}.radius: {radius} is negative; expected >= 0"));
            }
            local
                .iter()
                .chain(&["match", "erosion_band"])
                .copied()
                .collect()
        }
        "mesh" => {
            let band = s["erosion_band"].opt_f(1.)?;
            if band <= 0. {
                return fail(&format!(
                    "{at}.erosion_band: {band}; expected > 0, a width in erosion height (0..1)"
                ));
            }
            local.iter().chain(&["bones", "radius"]).copied().collect()
        }
        _ => {
            SpawnShape::parse(s, &at)?;
            vec!["bones", "actor", "match", "erosion_band"]
        }
    };
    if let Some(k) = unused.into_iter().find(|k| s[*k] != J::Null) {
        return fail(&format!("{at}.{k}: shape {shape} does not use {k}"));
    }
    if vector(&s["normal"], V::Y)?.unit().len() < 0.99 {
        return fail(&format!(
            "{at}.normal: zero vector; expected a nonzero direction"
        ));
    }
    Ok(())
}
/// The request-only VFX checks (no model or clip data): `Effects::new` runs them first, and a
/// pre-run check can call them so a dry run refuses what a render refuses.
pub(crate) fn check(j: &J) -> R<()> {
    for (path, e, link) in particle_entries(j)? {
        let name = e["kind"].s()?;
        let has = |k: &str| e[k] != J::Null;
        if name == "bolt" && has("target") && (has("dir") || has("length")) {
            return fail(&format!(
                "{path}: kind bolt takes target or dir/length, not both"
            ));
        }
        if name == "mesh" && e["model"].s().is_err() {
            return fail(&format!(
                "{path}.model: kind mesh needs model, a .gltf or .glb file path; each particle draws it at a scale_range factor of its own units"
            ));
        }
        if link.is_none() && has("pos") && has("attach") {
            return fail(&format!("{path}: give pos or attach, not both"));
        }
        let world_spawn = matches!(e["spawn"]["shape"].s(), Ok("bones" | "mesh"));
        if link.is_none()
            && !has("pos")
            && !has("attach")
            && !has("trigger")
            && !world_spawn
            && !matches!(e["physics_event"].s(), Ok(s) if s != "off")
        {
            return fail(&format!(
                "{path}: needs pos, attach, trigger or a bones or mesh spawn"
            ));
        }
        if has("attach") {
            attach_space(&e["attach"], &path)?;
        }
        if has("spawn") {
            check_spawn(&e["spawn"], &path)?;
        }
        let number = |k: &str| e[k].f().map_err(|err| format!("{path}.{k}: {err}"));
        for (k, lo, hi, accepted) in [
            ("size_jitter", 0., 1., "0..=1"),
            ("life_jitter", 0., 1., "0..=1"),
            ("color_jitter", 0., 1., "0..=1"),
            ("tail_fade", 0., 1., "0..=1"),
            ("prewarm_s", 0., f64::INFINITY, ">= 0 seconds"),
            ("stretch_s", 0., f64::INFINITY, ">= 0 seconds"),
            ("friction", 0., f64::INFINITY, ">= 0 per second"),
            ("bounce", 0., 1., "0..=1"),
            ("emission", 0., f64::INFINITY, ">= 0"),
            ("buoyancy", 0., f64::INFINITY, ">= 0"),
            ("t_ref_k", f64::MIN_POSITIVE, f64::INFINITY, "> 0 kelvin"),
            ("ambient_k", f64::MIN_POSITIVE, f64::INFINITY, "> 0 kelvin"),
        ] {
            if has(k) && !(lo..=hi).contains(&number(k)?) {
                return fail(&format!("{path}.{k}: {}; expected {accepted}", number(k)?));
            }
        }
        for (k, accepted) in [
            (
                "floor_mode",
                &["none", "bounce", "splat", "slide", "kill"][..],
            ),
            ("velocity", &["dir", "radial", "tangent", "normal"][..]),
            ("emission_curve", &["t4", "wien"][..]),
            ("shading", &["flat", "lit"][..]),
            ("pattern", &["cracks"][..]),
        ] {
            if has(k) && !accepted.contains(&e[k].s()?) {
                return fail(&format!(
                    "{path}.{k}: unknown '{}'; expected {}",
                    e[k].s()?,
                    accepted.join(", ")
                ));
            }
        }
        if has("temperature") && has("temperature_keys") {
            return fail(&format!(
                "{path}: give temperature or temperature_keys, not both"
            ));
        }
        if !has("temperature") && !has("temperature_keys") {
            for k in [
                "emission",
                "t_ref_k",
                "emission_curve",
                "buoyancy",
                "ambient_k",
            ] {
                if has(k) {
                    return fail(&format!(
                        "{path}.{k}: needs temperature or temperature_keys (kelvin over life)"
                    ));
                }
            }
        }
        temperatures(e, &path)?;
        time_keys(e, &path, "opacity_keys")?;
        // preconditions of the vfx_physics shading, flipbook and cracks math
        let lit = &e["lit"];
        let g = lit["scatter_g"].opt_f(0.6)?;
        if g.abs() >= 1. {
            return fail(&format!("{path}.lit.scatter_g: {g}; expected -1 < g < 1"));
        }
        let wrap = lit["wrap"].opt_f(0.5)?;
        if wrap <= -1. {
            return fail(&format!("{path}.lit.wrap: {wrap}; expected > -1"));
        }
        // shortcut: flipbook and plate flight are not built yet; implement them, then accept here
        for k in ["flipbook", "aero", "target_attach", "flight_s", "guide"] {
            if has(k) {
                return fail(&format!(
                    "{path}.{k}: not available in this build; remove it"
                ));
            }
        }
        if name == "mesh" && has("target") {
            return fail(&format!(
                "{path}.target: kind mesh does not fly to a target in this build; accepted on kind bolt"
            ));
        }
        if e["pattern"].s().ok() == Some("cracks") {
            let (cell, width, radial) = (
                e["cell_m"].opt_f(1.)?,
                e["crack_width"].opt_f(0.)?,
                e["radial"].opt_f(0.)?,
            );
            if cell <= 0. || width < 0. || radial <= -0.5 {
                return fail(&format!(
                    "{path}: cell_m {cell}, crack_width {width}, radial {radial}; expected cell_m > 0 m, crack_width >= 0, radial > -0.5"
                ));
            }
            if has("size") && e["size"].numbers::<2>()?.iter().any(|&r| r <= 0.) {
                return fail(&format!(
                    "{path}.size: pattern cracks needs a decal radius > 0 m"
                ));
            }
        }
        if e["vortex"]["radius_m"].opt_f(1.)? <= 0. {
            return fail(&format!(
                "{path}.vortex.radius_m: {}; expected > 0 metres",
                e["vortex"]["radius_m"].f()?
            ));
        }
        if vector(&e["vortex"]["axis"], V::Y)?.unit().len() < 0.99 {
            return fail(&format!(
                "{path}.vortex.axis: zero vector; expected a nonzero direction"
            ));
        }
        match &e["dir_space"] {
            J::Null => {}
            s => match s.s()? {
                "world" => {}
                "attach" if has("attach") => {}
                "attach" => {
                    return fail(&format!(
                        "{path}.dir_space: attach needs attach; without attach dir is world, so give world or omit dir_space"
                    ));
                }
                other => {
                    return fail(&format!(
                        "{path}.dir_space: unknown '{other}'; expected attach or world"
                    ));
                }
            },
        }
        for field in ["dir", "normal"] {
            if vector(&e[field], V::Y)?.unit().len() < 0.99 {
                return fail(&format!(
                    "{path}.{field}: zero vector; expected a nonzero direction"
                ));
            }
        }
        for (fixed, keyed) in [("size", "size_keys"), ("color", "color_keys")] {
            if has(fixed) && has(keyed) {
                return fail(&format!("{path}: give {fixed} or {keyed}, not both"));
            }
        }
        life_keys(e, &path, "size_keys", key_radius)?;
        life_keys(e, &path, "color_keys", |v| color::parse(v, HDR, "color"))?;
        life_keys(e, &path, "alpha_keys", key_alpha)?;
        match &e["profile"] {
            J::Null => {}
            _ if matches!(name, "decal" | "mesh") => {
                return fail(&format!("{path}: kind {name} ignores profile; remove it"));
            }
            p => match p.s()? {
                "none" => {}
                other => {
                    return fail(&format!("{path}.profile: unknown '{other}'; expected none"));
                }
            },
        }
        if name == "bolt" && e["attach"]["inherit_velocity"].opt_f(0.)? != 0. {
            return fail(&format!(
                "{path}: kind bolt ignores attach.inherit_velocity; remove it"
            ));
        }
    }
    for (i, imp) in j["impact_frames"].list()?.iter().enumerate() {
        if imp["attach"] != J::Null {
            attach_space(&imp["attach"], &format!("impact_frames[{i}]"))?;
        }
        let strength = imp["strength"].opt_f(0.9)?;
        if imp["kind"].s()? == "impact_flash" && !(0.0..=1.0).contains(&strength) {
            return fail(&format!(
                "impact_frames[{i}].strength: {strength} with kind impact_flash; expected 0..=1, the fraction blended toward the flash"
            ));
        }
    }
    Ok(())
}
impl Effects {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        j: &J,
        (labels, impacts): (&[String], &[J]),
        start: usize,
        end: usize,
        fps: f64,
        clock: &Clock,
        budget: &mut usize,
        resolve: impl Fn(usize, Option<&str>) -> R<Option<usize>>,
        sample_world: impl Fn(usize, Option<usize>, V, f64) -> V,
        auto_bones: impl Fn(usize) -> Vec<usize>,
        // (actor, mesh `match`, world s, seed) -> a surface point: (pos, unit normal, erosion height
        // h, the material's keyed erosion cut-off th); None when no mesh of the actor matches.
        surface: impl Fn(usize, Option<&str>, f64, u32) -> Option<(V, V, f64, f64)>,
        load: crate::ops::Load<'_>,
    ) -> R<Self> {
        check(j)?;
        let mut fx = Self {
            points: vec![],
            ghost_trails: vec![],
            impacts: vec![],
            textures: vec![],
            particle_models: vec![],
            trails: vec![],
            emitters: vec![],
            births: vec![],
            frames: Arc::default(),
            times: vec![],
            trigger_records: vec![],
            lights: Default::default(),
            sort: sort::Order::parse(j)?,
            kicks: Vec::new(),
            born: 0,
            sim_s: 0.0,
        };
        // model path -> (index in `particle_models`, rest bounds size)
        let mut particle_model_map: std::collections::BTreeMap<String, (usize, V)> =
            std::collections::BTreeMap::new();
        let mut textures = std::collections::BTreeMap::new();
        let limit = crate::material::texture_cap(j)?;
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
        // `field`: request path of the bone name, for the unknown-bone error.
        let anchor = |field: &str,
                      actor: usize,
                      bone: Option<&str>,
                      offset: V,
                      space: crate::bind::Space|
         -> R<Anchor> {
            Ok(Anchor {
                actor,
                bone: resolve(actor, bone).map_err(|e| format!("{field} (actor {actor}): {e}"))?,
                offset,
                space,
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
                    space: a.space,
                    pos: V::default(),
                    frame: Tr::default().mat(),
                });
                Ok(points.len() - 1)
            };
        for (path, tr, is_ribbon) in j["vfx_trails"]
            .list()?
            .iter()
            .enumerate()
            .map(|(i, t)| (format!("vfx_trails[{i}]"), t, false))
            .chain(
                j["ribbon_trails"]
                    .list()?
                    .iter()
                    .enumerate()
                    .map(|(i, t)| (format!("ribbon_trails[{i}]"), t, true)),
            )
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
                &format!(
                    "{path}.{}",
                    if tr["from_bone"] != J::Null {
                        "from_bone"
                    } else {
                        "bone"
                    }
                ),
                actor,
                Some(base_name),
                vector(&tr["base_offset"], V::default())?,
                crate::bind::Space::Bone,
            )?;
            let tip = anchor(
                &format!(
                    "{path}.{}",
                    if tr["to_bone"] != J::Null {
                        "to_bone"
                    } else {
                        "bone"
                    }
                ),
                actor,
                Some(tip_name),
                vector(&tr["tip_offset"], default_tip_offset)?,
                crate::bind::Space::Bone,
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
            let base_rgb =
                color::parse_or(&tr["color"], HDR, &format!("{path}.color"), [0.4, 0.85, 1.])?;
            let tip_rgb = color::parse_or(
                &tr["tip_color"],
                HDR,
                &format!("{path}.tip_color"),
                base_rgb,
            )?;
            let mut paint = Paint::new(
                tr,
                [V::from(base_rgb), V::from(tip_rgb)],
                tr["intensity"].opt_f(2.5)?,
                true,
                texture(tr),
            )?;
            paint.opacity = tr["opacity"].opt_f(0.85)?;

            let vfx_time = |f: usize| clock.world_at(f as f64 / fps);
            // Samples older than this are never drawn in start..=end.
            let window_from = vfx_time(start) - history;
            let spans: Vec<(f64, f64)> = if tr["trigger"] != J::Null {
                let res = evaluate_trigger(
                    &tr["trigger"],
                    &path,
                    actor,
                    tip.bone,
                    tip.offset,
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
                        let fa = i;
                        while i < res.active_frames.len() && res.active_frames[i] {
                            i += 1;
                        }
                        let fb = i - 1;
                        fired.push(fa);
                        let from = vfx_time(fa).max(t0).max(window_from);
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
                    measured: res.measured,
                });
                runs
            } else {
                vec![(window_from.max(t0), vfx_time(end).min(t1))]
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
                    path: path.clone(),
                    first,
                    count: (fx.points.len() - first) / 2,
                    history,
                    soft_depth: tr["soft_depth"].opt_f(0.)?,
                    paint,
                    ribbon,
                });
            }
        }
        let mut shared_wind = None;
        let mut parent = 0;
        for (path, e, link) in particle_entries(j)? {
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
                    cracks: match e["pattern"] {
                        J::Null => None,
                        _ => Some(Cracks {
                            cell_m: (e["cell_m"] != J::Null)
                                .then(|| e["cell_m"].f())
                                .transpose()?,
                            width: e["crack_width"].opt_f(0.06)?,
                            radial: e["radial"].opt_f(0.6)?,
                        }),
                    },
                },
                "bolt" => Kind::Bolt(Bolt {
                    target: (e["target"] != J::Null)
                        .then(|| e["target"].numbers::<3>())
                        .transpose()?,
                    direction: (dir * e["length"].opt_f(3.)?).a(),
                    jitter: e["jitter"].opt_f(0.22)?,
                    branches: e["branches"].opt_u(3)?,
                    sub_branches: e["sub_branches"].opt_u(0)?,
                    flicker: e["flicker_hz"].opt_f(24.)?,
                    min_px_width: e["min_px_width"].opt_f(0.0)?,
                    taper_over_life: e["taper_over_life"].opt_f(0.0)?,
                    sway_amp: e["sway_amp"].opt_f(0.0)?,
                    sway_hz: e["sway_hz"].opt_f(2.5)?,
                    segments: e["segments"].opt_u(16)?.next_power_of_two(),
                    core: e["beam_core"].opt_f(0.)?,
                    core_color: color::parse_or(
                        &e["core_color"],
                        HDR,
                        &format!("{path}.core_color"),
                        [e["intensity"].opt_f(3.)?; 3],
                    )?,
                    scroll_hz: e["scroll_hz"].opt_f(0.)?,
                }),
                "mesh" => {
                    let mpath = e["model"].s()?;
                    let (model_idx, extent) = if let Some(&found) = particle_model_map.get(mpath) {
                        found
                    } else {
                        let model = match mpath.strip_prefix("builtin:") {
                            Some(n) => Arc::new(
                                crate::vfx_physics::builtin_model(n)
                                    .map_err(|err| format!("{path}.model: {err}"))?,
                            ),
                            None => load(std::path::Path::new(mpath))?,
                        };
                        reserve(budget, model.footprint())?;
                        let rest = model.world(&model.rest);
                        let skinned: Vec<Vec<V>> =
                            model.meshes.iter().map(|m| m.skin(&rest)).collect();
                        let extent =
                            crate::model::bounds(&skinned).map_or(V::default(), |(lo, hi)| hi - lo);
                        drop(skinned);
                        drop(rest);
                        let paint = if j["appearance"].s().unwrap_or("material") == "material" {
                            let m = Materials::load_budget(&model, j, *budget)?;
                            reserve(budget, m.footprint())?;
                            Some(m)
                        } else {
                            None
                        };
                        let found = (fx.particle_models.len(), extent);
                        fx.particle_models.push((model, paint));
                        particle_model_map.insert(mpath.to_owned(), found);
                        found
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
                    let splat_scale = if e["splat_scale"] != J::Null {
                        e["splat_scale"].numbers::<3>()?
                    } else {
                        [1.8, 0.12, 1.8]
                    };
                    if splat_scale.iter().any(|&v| !v.is_finite() || v <= 0.0) {
                        return fail("mesh particle splat_scale must be positive");
                    }
                    let align_velocity = e["align_velocity"] != J::Bool(false);
                    let unlit = e["unlit"] != J::Bool(false);
                    Kind::Mesh(MeshParticle {
                        model_idx,
                        diag: extent.len(),
                        scale_range,
                        spin_deg,
                        splat_scale,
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
            let streaks = rain || kind == Kind::Sparks;
            let rolls = smoke || ink_puff || dust || kind == Kind::Embers;
            let report = |field: &str, why: &str| {
                if e[field] != J::Null {
                    crate::system::adjusted(
                        &format!("{path}.{field}"),
                        e[field].clone(),
                        J::Null,
                        why,
                    );
                }
            };
            // Parsed for every kind as before; only these kinds draw with them.
            for (field, read) in [
                ("normal", decal || ring),
                ("texture", !is_mesh),
                ("size_jitter", !is_mesh),
                ("roll", rolls),
                ("stretch_s", rolls),
                ("tail_fade", streaks),
                ("temperature", !is_mesh),
                ("temperature_keys", !is_mesh),
                ("emission", !is_mesh),
                ("t_ref_k", !is_mesh),
                ("emission_curve", !is_mesh),
                ("ambient_k", !is_mesh),
                ("buoyancy", !is_mesh && !stationary),
                ("floor_mode", !stationary),
                ("friction", !stationary),
                ("bounce", !stationary),
                ("bounce_tangent", !stationary),
                ("bounce_spin", !stationary),
                ("spawn", !bolt),
                ("velocity", !bolt),
                ("shading", !bolt && !is_mesh),
                ("lit", !bolt && !is_mesh),
                ("beam_core", bolt),
                ("core_color", bolt),
                ("scroll_hz", bolt),
                ("segments", bolt),
                ("pattern", decal),
                ("cell_m", decal),
                ("crack_width", decal),
                ("radial", decal),
                ("vortex", !stationary),
                ("trail", !stationary),
            ] {
                if !read {
                    report(field, "ignored_by_kind");
                }
            }
            let shaded = !bolt && !is_mesh && e["shading"].s().ok() == Some("lit");
            if !bolt && !is_mesh && !shaded {
                report("lit", "ignored_by_shading");
            }
            if bolt && e["beam_core"].opt_f(0.)? <= 0. {
                report("core_color", "ignored_by_beam_core");
            }
            if decal && e["pattern"] == J::Null {
                for field in ["cell_m", "crack_width", "radial"] {
                    report(field, "ignored_by_pattern");
                }
            }
            let premul = e["blend"].s().ok() == Some("premul");
            if !premul {
                report("occlusion", "ignored_by_blend");
            }
            if link.is_some() {
                for field in [
                    "spawn",
                    "velocity",
                    "prewarm_s",
                    "floor_mode",
                    "friction",
                    "bounce",
                ] {
                    report(field, "ignored_by_sub_emitter");
                }
            }
            let stretch = if rolls { e["stretch_s"].opt_f(0.)? } else { 0. };
            if rolls && stretch > 0. && e["roll"] == J::Bool(true) {
                report("roll", "aligned_by_stretch");
            }
            let add = !rain && !dust && !decal && !smoke && !ink_puff && !is_mesh;
            let at = &e["attach"];
            let spawn_at = format!("{path}.spawn");
            let spawn = match e["spawn"]["shape"].s() {
                _ if link.is_some() || bolt => None,
                Err(_) => None,
                Ok("bones") => {
                    let s = &e["spawn"];
                    let actor = s["actor"].opt_u(0)?;
                    let mut bones = Vec::new();
                    for (i, b) in s["bones"].items()?.iter().enumerate() {
                        let field = format!("{spawn_at}.bones[{i}] (actor {actor})");
                        if let Some(b) =
                            resolve(actor, Some(b.s()?)).map_err(|err| format!("{field}: {err}"))?
                        {
                            bones.push(b);
                        }
                    }
                    Some(Spawn::Bones {
                        actor,
                        bones,
                        radius: s["radius"].opt_f(0.)?,
                    })
                }
                Ok("mesh") => {
                    let s = &e["spawn"];
                    let actor = s["actor"].opt_u(0)?;
                    let pattern = s["match"].s().ok().map(str::to_owned);
                    if surface(actor, pattern.as_deref(), 0., 0).is_none() {
                        return fail(&format!(
                            "{spawn_at}: actor {actor} has no mesh matching '{}'",
                            pattern.as_deref().unwrap_or("*")
                        ));
                    }
                    let band = (s["erosion_band"] != J::Null)
                        .then(|| s["erosion_band"].f())
                        .transpose()?;
                    Some(Spawn::Mesh {
                        actor,
                        pattern,
                        band,
                    })
                }
                Ok(_) => Some(Spawn::Shape {
                    shape: SpawnShape::parse(&e["spawn"], &spawn_at)?,
                    axis: vector(&e["spawn"]["normal"], dir)?.unit(),
                }),
            };
            let world_spawn = matches!(spawn, Some(Spawn::Bones { .. } | Spawn::Mesh { .. }));
            if world_spawn {
                report("pos", "ignored_by_spawn");
                report("attach", "ignored_by_spawn");
            }
            let aim_mode = match e["velocity"].s() {
                _ if link.is_some() || bolt => Aim::Dir,
                Ok("radial") => Aim::Radial,
                Ok("tangent") => Aim::Tangent,
                Ok("normal") => Aim::Normal,
                _ => Aim::Dir,
            };
            let has_pos = e["pos"] != J::Null && !world_spawn;
            let has_attach = e["attach"] != J::Null && !world_spawn;
            let has_trig = e["trigger"] != J::Null;
            let pos = vector(&e["pos"], V::default())?;
            let attached = if has_attach {
                Some(anchor(
                    &format!("{path}.attach.bone"),
                    at["actor"].opt_u(0)?,
                    at["bone"].s().ok(),
                    vector(&at["offset"], V::default())?,
                    attach_space(at, &path)?,
                )?)
            } else {
                None
            };
            let dir_space = if e["dir_space"].s().ok() == Some("world") {
                DirSpace::World
            } else {
                DirSpace::Attach
            };
            let colors = if e["color"] != J::Null {
                let v = e["color"].items()?;
                let pick = |i: usize| color::parse(&v[i], HDR, &format!("{path}.color[{i}]"));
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
            let intensity = e["intensity"].opt_f(if add {
                3.
            } else if decal || ink_puff || is_mesh {
                1.
            } else {
                0.6
            })?;
            let life_size = life_keys(e, &path, "size_keys", key_radius)?;
            let life_color = life_keys(e, &path, "color_keys", |v| {
                Ok(V::from(color::parse(v, HDR, "color")?) * intensity)
            })?;
            let life_alpha = life_keys(e, &path, "alpha_keys", key_alpha)?;
            // `check` allows only "none".
            let unmasked = e["profile"] != J::Null;
            let mut paint = Paint::new(e, colors, intensity, add, texture(e))?;
            paint.occlusion = premul.then(|| e["occlusion"].opt_f(1.)).transpose()?;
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
            let floor_y = e["floor_y"].opt_f(j["floor_y"].opt_f(0.0)?)?;
            // `check` allows only these modes; children have no floor, as before
            let floor = match e["floor_mode"].s() {
                _ if stationary || link.is_some() => Floor::None,
                Ok("bounce") => Floor::Bounce {
                    y: floor_y,
                    restitution: e["bounce"].opt_f(0.35)?,
                    keep: [
                        e["bounce_tangent"].opt_f(0.72)?,
                        e["bounce_spin"].opt_f(0.7)?,
                    ],
                },
                Ok("splat") => Floor::Splat { y: floor_y },
                Ok("slide") => Floor::Slide {
                    y: floor_y,
                    friction: e["friction"].opt_f(4.)?,
                },
                Ok("kill") => Floor::Kill { y: floor_y },
                _ => Floor::None,
            };
            let temps = if is_mesh {
                None
            } else {
                temperatures(e, &path)?
            };
            let emission = match &temps {
                Some(temps) => {
                    let gain = e["emission"].opt_f(1.)?;
                    let t_ref = e["t_ref_k"].opt_f(1500.)?;
                    let curve = if e["emission_curve"].s().ok() == Some("wien") {
                        EmissionCurve::Wien
                    } else {
                        EmissionCurve::T4
                    };
                    reserve(
                        budget,
                        temps.capacity() * size_of::<(f64, f64)>()
                            + temps.len() * size_of::<(f64, V)>(),
                    )?;
                    Some(
                        temps
                            .iter()
                            .map(|&(u, t)| {
                                (
                                    u,
                                    V::from(blackbody_rgb(t))
                                        * (gain * blackbody_gain(t, t_ref, curve)),
                                )
                            })
                            .collect(),
                    )
                }
                None => None,
            };
            let lift = e["buoyancy"].opt_f(0.)?;
            let buoyancy = match temps {
                Some(temps) if lift > 0. && !stationary => Some(Buoyancy {
                    k: lift * 9.81,
                    ambient: e["ambient_k"].opt_f(293.)?,
                    temps,
                }),
                _ => None,
            };
            let base_seed = e["seed"].opt_u(0)? as u32;
            let gravity_y = if kind == Kind::Sparks {
                -5.
            } else if is_mesh {
                -9.8
            } else if smoke {
                0.25
            } else if ink_puff {
                0.05
            } else {
                0.
            };
            let mut wind = (e["wind"] != J::Null)
                .then(|| e["wind"].numbers::<3>().map(V::from))
                .transpose()?;
            let mut field = None;
            let drag = e["drag"].opt_f(if smoke {
                1.4
            } else if ink_puff {
                2.2
            } else {
                0.6
            })?;
            // Zero drag decouples air entirely, without sampling gusts or subtracting large velocities.
            if drag > 0.
                && wind.is_none()
                && j["physics_link"] != J::Bool(false)
                && matches!(name, "dust" | "smoke" | "embers" | "sparks" | "rain")
            {
                if shared_wind.is_none() {
                    let mut source = None;
                    if let Some(reg) = crate::ext::current() {
                        for hook in reg.physics_hooks() {
                            if let Some(w) = hook.particle_wind(j)? {
                                source = Some(w);
                                break;
                            }
                        }
                    }
                    shared_wind = Some(source);
                }
                field = shared_wind.clone().flatten();
                if field.is_none() && j["wind"] != J::Null {
                    wind = Some(V::from(j["wind"].numbers::<3>()?));
                }
            }
            let forces = Forces {
                gravity: match &e["gravity"] {
                    &J::Num(g) => V::Y * g,
                    _ => vector(&e["gravity"], V::Y * gravity_y)?,
                },
                drag,
                wind,
                field,
                turbulence: (e["turbulence"] != J::Null)
                    .then(|| -> R<Turbulence> {
                        let t = &e["turbulence"];
                        Ok(Turbulence {
                            strength: t["strength"].f()?,
                            scale: t["scale"].opt_f(1.)?,
                            speed: t["speed"].opt_f(0.)?,
                            seed: base_seed,
                        })
                    })
                    .transpose()?,
                buoyancy,
                vortex: match &e["vortex"] {
                    _ if stationary => None,
                    J::Null => None,
                    v => Some(Vortex {
                        axis: vector(&v["axis"], V::Y)?.unit(),
                        strength: v["strength"]
                            .f()
                            .map_err(|err| format!("{path}.vortex.strength: {err}"))?,
                        radius: v["radius_m"].opt_f(1.)?,
                        pull: v["pull"].opt_f(0.)?,
                    }),
                },
            };
            let inherit = at["inherit_velocity"].opt_f(0.)?;
            let roll = (rolls && stretch == 0. && e["roll"] == J::Bool(true))
                .then(|| e["spin_deg_s"].opt_f(0.))
                .transpose()?
                .map(f64::to_radians);
            let light = lights::LightSpec::parse(e, &path, kind, life, floor_y)?;
            if link.is_some() && light.is_some_and(|l| l.flashes()) {
                return fail(&format!(
                    "{path}.light.follow: flash fires at bursts and a sub-emitter child has none; accepted: emission"
                ));
            }
            let lit = if shaded {
                let l = &e["lit"];
                Some(Lit {
                    wrap: l["wrap"].opt_f(0.5)?,
                    curvature: l["curvature"].opt_f(1.)?,
                    bump: l["bump"].opt_f(0.35)?,
                    scatter: l["scatter"].opt_f(0.)?,
                    scatter_g: l["scatter_g"].opt_f(0.6)?,
                })
            } else {
                None
            };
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
                life_size,
                life_color,
                life_alpha,
                unmasked,
                forces,
                inherit,
                streak: [
                    e["streak_width"].opt_f(0.45)?,
                    e["streak_length"].opt_f(0.035)?,
                ],
                tail_fade: if streaks {
                    e["tail_fade"].opt_f(0.)?
                } else {
                    0.
                },
                jitter: [
                    if is_mesh {
                        0.
                    } else {
                        e["size_jitter"].opt_f(0.)?
                    },
                    e["color_jitter"].opt_f(0.)?,
                ],
                roll,
                stretch,
                opacity_keys: time_keys(e, &path, "opacity_keys")?,
                emission,
                floor,
                light,
                trail: match stationary {
                    true => None,
                    false => trail::TrailSpec::parse(e, &path, fps)?,
                },
                lit,
                path: path.clone(),
            });
            let t0 = e["t0"].opt_f(0.)?;
            let t1 = e["t1"].opt_f(t0)?;
            if t1 < t0 {
                crate::system::adjusted(&format!("{path}.t1"), J::Num(t1), J::Num(t0), "before_t0");
            }
            let burst_span = (t1 - t0).max(0.);
            let count = e["count"].opt_u(if stationary { 1 } else { 24 })?;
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
            // (low, span) of the per-particle speed factor; the default is exactly 0.65 + 0.7·r.
            let jitter = match &e["speed_jitter"] {
                J::Null => [0.65, 0.7],
                range => {
                    let [lo, hi] = range.numbers::<2>()?;
                    [lo, hi - lo]
                }
            };

            let child_life =
                e["sub_emitters"]
                    .list()?
                    .iter()
                    .try_fold(0.0_f64, |max, sub| -> R<f64> {
                        let child = &sub["emitter"];
                        let longest =
                            child["life_s"].opt_f(0.85)? * (1. + child["life_jitter"].opt_f(0.)?);
                        Ok(max.max(longest))
                    })?;
            let life_jitter = e["life_jitter"].opt_f(0.)?;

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
                    jitter,
                    life,
                    life_jitter,
                });
                continue;
            }
            let bursts: Vec<(f64, Option<V>, u32)> = if has_trig {
                let res = if e["trigger"]["kind"].s()? == "on_impact" {
                    let filter = &e["trigger"]["actor"];
                    let mut events = Vec::new();
                    let actor = if *filter == J::Null {
                        None
                    } else {
                        Some(
                            labels
                                .get(filter.u()?)
                                .ok_or_else(|| format!("{path}.trigger.actor out of range"))?,
                        )
                    };
                    for impact in impacts {
                        if let Some(label) = actor
                            && impact["actor"].s()? != label
                            && impact["other"].s()? != label
                        {
                            continue;
                        }
                        events.push(TriggerEvent {
                            frame: impact["frame"].u()?,
                            vfx_t: impact["time_s"].f()?,
                            pos: Some(V::from(impact["pos"].numbers()?)),
                            bone: None,
                        });
                    }
                    ResolvedTrigger {
                        kind: "on_impact",
                        active_frames: vec![],
                        events,
                        measured: vec![],
                    }
                } else {
                    evaluate_trigger(
                        &e["trigger"],
                        &path,
                        attached.as_ref().map_or(0, |a| a.actor),
                        attached.as_ref().and_then(|a| a.bone),
                        // the trigger samples bones with offsets in bone axes
                        attached
                            .as_ref()
                            .filter(|a| matches!(a.space, crate::bind::Space::Bone))
                            .map_or(V::default(), |a| a.offset),
                        end,
                        fps,
                        clock,
                        &resolve,
                        &sample_world,
                        &auto_bones,
                    )?
                };
                let fired_frames: Vec<usize> = res.events.iter().map(|ev| ev.frame).collect();
                fx.trigger_records.push(TriggerRecord {
                    source: "vfx_particle",
                    kind: res.kind,
                    frames: fired_frames,
                    measured: res.measured,
                });
                let mut out = Vec::new();
                for (ev_i, ev) in res.events.into_iter().enumerate() {
                    let ev_pos = if has_pos {
                        Some(pos)
                    } else if has_attach || world_spawn {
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

            let prewarm = e["prewarm_s"].opt_f(0.)?;
            for (bt0, bpos_opt, seed_init) in bursts {
                let flash = light
                    .is_some_and(|l| l.flashes())
                    .then_some(fx.lights.bursts.len());
                if flash.is_some() {
                    let origin = match &attached {
                        Some(a) => Some(point(&mut fx.points, a, bt0, budget)?),
                        None => None,
                    };
                    fx.lights.bursts.push(lights::Burst {
                        emitter,
                        time: bt0,
                        pos: bpos_opt.unwrap_or_default(),
                        origin,
                    });
                }
                let first_birth = fx.births.len();
                let mut seed = seed_init;
                // `prewarm_s` opens the window earlier: births at negative times run into the shot
                let (from, to) = (bt0 - prewarm, bt0 + burst_span);
                for k in 0..count {
                    let time =
                        from + (to - from) * (k as f64 / (count.saturating_sub(1).max(1) as f64));
                    let draws = velocity_draws(&mut seed);
                    let mut stream = birth_stream(seed);
                    let life = jittered(life, life_jitter, &mut stream);
                    // world point (bones, mesh), offset from the emitter centre, normal, tangent
                    let (world_at, offset, outward, tangent) = match &spawn {
                        None => (None, V::default(), dir, dir.perp()),
                        Some(Spawn::Shape { shape, axis }) => {
                            let (o, n, t) = spawn_local(shape, &mut || random(&mut stream));
                            let turn = Q::arc(V::Y, *axis);
                            let [o, n, t] = [o, n, t].map(|x| turn.rot(V::from(x)));
                            (None, o, n, t)
                        }
                        Some(Spawn::Bones {
                            actor,
                            bones,
                            radius,
                        }) => {
                            let actor_t = clock.world_to_actor(time);
                            let joints: Vec<V> = bones
                                .iter()
                                .map(|&b| sample_world(*actor, Some(b), V::default(), actor_t))
                                .collect();
                            let on = along(&joints, random(&mut stream));
                            let ball = SpawnShape::Sphere {
                                r: *radius,
                                surface: false,
                            };
                            let (o, n, t) = spawn_local(&ball, &mut || random(&mut stream));
                            let o = V::from(o);
                            (Some(on + o), o, V::from(n), V::from(t))
                        }
                        Some(Spawn::Mesh {
                            actor,
                            pattern,
                            band,
                        }) => {
                            // shortcut: 16 tries for a point inside the erosion band, else no birth;
                            // upgrade to a band-restricted area table if thin bands starve
                            let mut found = None;
                            for _ in 0..16 {
                                let s = (random(&mut stream) * 4294967296.) as u32;
                                let Some((p, n, h, th)) =
                                    surface(*actor, pattern.as_deref(), time, s)
                                else {
                                    break;
                                };
                                if band.is_none_or(|b| (th - b..=th).contains(&h)) {
                                    found = Some((p, n));
                                    break;
                                }
                            }
                            let Some((p, n)) = found else {
                                continue;
                            };
                            (Some(p), V::default(), n, n.perp())
                        }
                    };
                    let centre = match aim_mode {
                        Aim::Dir => dir,
                        Aim::Radial if offset.len() > 0. => offset.unit(),
                        Aim::Radial | Aim::Normal => outward,
                        Aim::Tangent => tangent,
                    };
                    let velocity = aim(centre, spread, speed, jitter, draws);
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
                                let sample_t = clock.world_at(frame as f64 / fps);
                                point(&mut fx.points, a, sample_t, budget)?;
                            }
                            Some(index)
                        } else {
                            let index = point(&mut fx.points, a, time, budget)?;
                            if inherit != 0. {
                                // index + 1: the attach point one step away for its velocity,
                                // earlier, or later when there is no earlier time
                                let other = if time < DT { time + DT } else { time - DT };
                                point(&mut fx.points, a, other, budget)?;
                            }
                            Some(index)
                        }
                    } else {
                        None
                    };
                    let (rot, rot_vel, scale_u) = if let Kind::Mesh(mp) = kind {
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
                        (r, rv, random(&mut seed))
                    } else {
                        ([0.0; 3], [0.0; 3], 0.0)
                    };
                    let pos = match world_at {
                        Some(p) => p,
                        None if attached.is_some() => offset,
                        None if spawn.is_some() => bpos_opt.unwrap_or_default() + offset,
                        None => bpos_opt.unwrap_or_default(),
                    };
                    let centre = match &spawn {
                        _ if fx.emitters[emitter].forces.vortex.is_none() => V::default(),
                        // a bones or mesh spawn turns about its actor's placement origin
                        Some(Spawn::Bones { actor, .. } | Spawn::Mesh { actor, .. }) => {
                            sample_world(*actor, None, V::default(), clock.world_to_actor(time))
                        }
                        _ => bpos_opt.unwrap_or_default(),
                    };
                    fx.births.push(Birth {
                        time,
                        origin,
                        seed,
                        pos,
                        velocity,
                        rot,
                        rot_vel,
                        scale_u,
                        life,
                        emitter,
                        centre,
                    });
                }
                // a bones or mesh spawn has no origin: its flash sits at the mean of the burst's births
                if let Some(b) = flash
                    && world_spawn
                {
                    let born = &fx.births[first_birth..];
                    if !born.is_empty() {
                        fx.lights.bursts[b].pos = born.iter().fold(V::default(), |s, x| s + x.pos)
                            * (1. / born.len() as f64);
                    }
                }
            }
        }
        for (gi, gt) in j["ghost_trail"].list()?.iter().enumerate() {
            let actor = gt["actor"].opt_u(0)?;
            let t0 = gt["t0"].opt_f(0.)?;
            let t1 = gt["t1"].opt_f(f64::INFINITY)?;
            if t1 < t0 {
                return fail("ghost_trail t1 precedes t0");
            }
            let step_frames = gt["step_frames"].opt_u(2)?;
            let count = gt["count"].opt_u(4)?;
            let tint = V::from(color::parse_or(
                &gt["tint"],
                HDR,
                "ghost_trail.tint",
                [0.25, 0.65, 1.0],
            )?);
            let end_tint = V::from(color::parse_or(
                &gt["end_tint"],
                HDR,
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
                    &format!("ghost_trail[{gi}]"),
                    actor,
                    None,
                    V::default(),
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
                    measured: res.measured,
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
        for (ii, imp) in j["impact_frames"].list()?.iter().enumerate() {
            let kind_s = imp["kind"].s()?;
            let duration_frames = imp["duration_frames"].opt_u(2)?;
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
                                color::parse(&imp["tint"], HDR, "impact_frames.tint").map(V::from)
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
                            let bone = resolve(actor, at["bone"].s().ok()).map_err(|e| {
                                format!("impact_frames[{ii}].attach.bone (actor {actor}): {e}")
                            })?;
                            let offset = vector(&at["offset"], V::default())?;
                            Some(attach_point(
                                &sample_world,
                                actor,
                                bone,
                                offset,
                                attach_space(at, &format!("impact_frames[{ii}]"))?,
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
                    &format!("impact_frames[{ii}]"),
                    def_actor,
                    None,
                    V::default(),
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
                    measured: res.measured,
                });
            } else {
                // Output seconds: the effect starts on output frame round(t0 * fps).
                let sf = (imp["t0"].opt_f(0.0)? * fps).round() as usize;
                fx.impacts.push(ImpactInstance {
                    start_frame: sf,
                    duration_frames,
                    kind: make_kind(None, sf)?,
                });
            }
        }
        if !fx.births.is_empty() {
            reserve(budget, (end - start + 1) * size_of::<Vec<Particle>>())?;
            Arc::make_mut(&mut fx.frames).resize_with(end - start + 1, Vec::new);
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
                    let longest = sub.life * (1. + sub.life_jitter);
                    let frames = ((longest * fps).ceil() as usize + 1).min(end - start + 1);
                    reserve(
                        budget,
                        sub.count * (2 * size_of::<Birth>() + frames * size_of::<Particle>() * 4),
                    )?;
                }
            }
        }
        if let J::Arr(entries) = &j["shake"] {
            for (k, s) in entries.iter().enumerate().filter(|(_, s)| Kick::routes(s)) {
                let path = format!("shake[{k}]");
                let curve = kicks::Curve::parse(s, &path)?;
                if s["trigger"] != J::Null {
                    let res = evaluate_trigger(
                        &s["trigger"],
                        &path,
                        0,
                        None,
                        V::default(),
                        end,
                        fps,
                        clock,
                        &resolve,
                        &sample_world,
                        &auto_bones,
                    )?;
                    fx.kicks.extend(res.events.iter().map(|ev| Kick {
                        t_world: ev.vfx_t,
                        curve,
                    }));
                    fx.trigger_records.push(TriggerRecord {
                        source: "shake",
                        kind: res.kind,
                        frames: res.events.iter().map(|ev| ev.frame).collect(),
                        measured: res.measured,
                    });
                } else {
                    // `frame` counts world frames, as evaluate_camera reads it
                    let t_world = match &s["t"] {
                        J::Null => {
                            s["frame"]
                                .u()
                                .map_err(|e| format!("{path}: give t, frame or trigger ({e})"))?
                                as f64
                                / fps
                        }
                        t => t.f().map_err(|e| format!("{path}.t: {e}"))?,
                    };
                    fx.kicks.push(Kick { t_world, curve });
                }
            }
        }
        Ok(fx)
    }
    pub fn simulate(&mut self, start: usize, end: usize, fps: f64, clock: &Clock) -> R<()> {
        self.simulate_with_limit(start, end, fps, clock, crate::system::cache_budget().shared)
    }

    fn simulate_with_limit(
        &mut self,
        start: usize,
        end: usize,
        fps: f64,
        clock: &Clock,
        limit: usize,
    ) -> R<()> {
        let started = std::time::Instant::now();
        self.times = (start..=end)
            .map(|f| clock.world_at(f as f64 / fps))
            .collect();
        let births = std::mem::take(&mut self.births);
        static CACHE: crate::bake_cache::BakeCache<Arc<ParticleKey>, ParticleBake> =
            crate::bake_cache::BakeCache::new();
        let key = ParticleKey::new(self, &births, start, end, fps, clock, limit).map(Arc::new);
        let parent_bytes = births
            .len()
            .saturating_mul(size_of::<Option<ParentState>>());
        let keep_parents = key
            .as_ref()
            .is_some_and(|k| k.bytes().saturating_add(parent_bytes) <= limit);
        let mut frames = std::mem::take(&mut self.frames);
        let compute = || -> R<ParticleBake> {
            let prior = key.as_ref().and_then(|k| {
                CACHE.get_matching(|old, bake| {
                    if !bake.parents.is_empty() && k.extends(old) {
                        old.end + 1
                    } else {
                        0
                    }
                })
            });
            let out = Arc::make_mut(&mut frames);
            let mut parents = Vec::with_capacity(if keep_parents { births.len() } else { 0 });
            if let Some(old) = &prior {
                // Older rows are in increasing ID order. Child IDs depend on
                // the final number of parents, so regenerate them in birth order.
                for (row, previous) in out.iter_mut().zip(old.frames.iter()) {
                    crate::tick()?;
                    let count = previous.partition_point(|p| (p.id as usize) < old.parents.len());
                    row.extend_from_slice(&previous[..count]);
                }
                crate::system::cache_event("particles_resume");
            }
            let mut children = Vec::new();
            self.born = births.len();
            for (id, b) in births.iter().enumerate() {
                crate::tick()?;
                let resume = prior.as_ref().and_then(|old| {
                    old.parents
                        .get(id)
                        .copied()
                        .flatten()
                        .map(|state| (start + old.frames.len(), state))
                });
                let state = self.run_birth(
                    out,
                    b,
                    id as u32,
                    start,
                    end,
                    fps,
                    clock,
                    Some(&mut children),
                    resume,
                );
                if keep_parents {
                    parents.push(state);
                }
            }
            // Children never spawn further sub-emitters, so one extra bounded pass suffices.
            for (k, b) in children.iter().enumerate() {
                crate::tick()?;
                self.run_birth(
                    out,
                    b,
                    (self.born + k) as u32,
                    start,
                    end,
                    fps,
                    clock,
                    None,
                    None,
                );
            }
            self.born += children.len();

            let mut bake = ParticleBake {
                parents,
                frames,
                born: self.born,
            };
            // Prefer a full result hit over retaining optional continuation state.
            if keep_parents
                && let Some(k) = &key
                && bake.bytes(k)
                    + size_of::<Arc<ParticleKey>>()
                    + size_of::<ParticleBake>()
                    + 12 * size_of::<usize>()
                    > limit
            {
                bake.parents = Vec::new();
            }
            Ok(bake)
        };
        let bake = if let Some(key) = key.as_ref() {
            let (bake, hit) = CACHE.get_or_bake(key.clone(), limit, compute, |k, b| b.bytes(k))?;
            crate::system::cache_event(if hit {
                "particles_hit"
            } else {
                "particles_miss"
            });
            bake
        } else {
            Arc::new(compute()?)
        };
        self.frames = bake.frames.clone();
        self.born = bake.born;
        // Lights and paint are view/job dependent, even on a trajectory hit.
        self.bake_lights(start, fps, clock);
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
    #[allow(clippy::too_many_arguments)]
    fn run_birth(
        &self,
        out: &mut [Vec<Particle>],
        b: &Birth,
        id: u32,
        start: usize,
        end: usize,
        fps: f64,
        clock: &Clock,
        spawn: Option<&mut Vec<Birth>>,
        resume: Option<(usize, ParentState)>,
    ) -> Option<ParentState> {
        let history_start = if spawn.is_some() && !self.emitters[b.emitter].subs.is_empty() {
            0
        } else {
            start
        };
        let (first, last) = (if clock.has_speed_ramp() {
            clock.active_frames(history_start, end, fps, b.time, b.time + b.life)
        } else {
            let first = history_start.max((b.time * fps).ceil() as usize);
            let last = end.min(((b.time + b.life) * fps).floor() as usize);
            (first <= last).then_some((first, last))
        })?;
        let (subs, collision) = match spawn {
            Some(_) => {
                let e = &self.emitters[b.emitter];
                (e.subs.clone(), e.collision)
            }
            None => (Vec::new(), None),
        };
        let (forces, inherit, floor, dir_space) = {
            let e = &self.emitters[b.emitter];
            (&e.forces, e.inherit, e.floor, e.dir_space)
        };
        // Lengths stay as given; only directions follow the attach frame.
        let turn = |i: usize, x: V| match dir_space {
            DirSpace::Attach => self.points[i].frame.dir(x).unit() * x.len(),
            DirSpace::World => x,
        };
        let mut v = b.origin.map_or(b.velocity, |i| turn(i, b.velocity));
        if inherit != 0.
            && let Some(i) = b.origin
        {
            let (now, other) = (&self.points[i], &self.points[i + 1]);
            // negative for the later point: the quotient is then the forward difference
            let dt = now.t - other.t;
            if dt != 0. {
                v = v + (now.pos - other.pos) * (inherit / dt);
            }
        }
        let initial = Motion {
            // an attached birth's `pos` is its spawn offset from the attach point
            p: b.origin.map_or(b.pos, |i| {
                if b.pos.len() > 0. {
                    self.points[i].pos + turn(i, b.pos)
                } else {
                    self.points[i].pos
                }
            }),
            v,
            rot: b.rot,
            rot_vel: b.rot_vel,
            fate: Fate::Moving,
            collided: false,
            tick: 0,
            centre: b.origin.map_or(b.centre, |i| self.points[i].pos),
        };
        let (next, (mut m, mut hit)) = resume.unwrap_or((first, (initial, None)));
        let sample = |f: usize| clock.world_at(f as f64 / fps);
        for f in first.max(next)..=last {
            let age = (sample(f) - b.time).max(0.);
            hit = hit.or(m.advance(
                b,
                forces,
                clock,
                (age * 120.).floor() as usize,
                collision.as_ref(),
                floor,
            ));
            if m.fate == Fate::Killed {
                break;
            }
            if f < start {
                continue;
            }
            out[f - start].push(Particle {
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
                splatted: m.fate == Fate::Splatted,
                scale_u: b.scale_u,
                u: (age / b.life).min(1.),
                emitter: b.emitter,
                id,
            });
        }
        let children = spawn?;
        let checkpoint = Some((m, hit));
        if subs.is_empty() {
            return checkpoint;
        }
        // Run the particle on to the end of its life to find a late collision and the death point.
        if b.time + b.life <= sample(end) + 1e-9 {
            hit = hit.or(m.advance(
                b,
                forces,
                clock,
                (b.life * 120.).floor() as usize,
                collision.as_ref(),
                floor,
            ));
            // a killed particle never expires
            if m.fate != Fate::Killed {
                let expire = Hit {
                    time: b.time + b.life,
                    pos: m.position(b.life),
                    normal: V::Y,
                    velocity: m.v,
                };
                spawn_children(&subs, SubOn::Expire, &expire, b, children);
            }
        }
        if let Some(hit) = hit {
            spawn_children(&subs, SubOn::Collision, &hit, b, children);
        }
        checkpoint
    }
    pub fn trigger_summary(&self) -> Option<J> {
        if self.trigger_records.is_empty() {
            return None;
        }
        Some(arr(self.trigger_records.iter().map(|r| {
            let mut record = obj([
                ("source", st(r.source)),
                ("kind", st(r.kind)),
                ("fired_frames", arr(r.frames.iter().map(|&f| num(f)))),
            ]);
            for (key, value) in &r.measured {
                record[*key] = value.clone();
            }
            record
        })))
    }
    /// One row per particle emitter (request order, each top-level emitter followed by its
    /// sub-emitter children) and per drawn trail span, measured over `start..=end` once
    /// `simulate` ran. Numbers only; None without particles or trails.
    pub fn emitter_summary(&self, start: usize, end: usize, fps: f64, clock: &Clock) -> Option<J> {
        let n = self.emitters.len();
        // per emitter: alive peak, its frame, frames with particles, the x, y, z sides of the largest
        // (by diagonal) box around particle centres grown by each drawn radius
        let mut stats = vec![(0usize, start, 0usize, V::default()); n];
        // lowest and highest particle centre per emitter
        let mut heights = vec![(f64::INFINITY, f64::NEG_INFINITY); n];
        for (i, frame) in self.frames.iter().enumerate() {
            let mut alive = vec![0usize; n];
            let far = V(f64::INFINITY, f64::INFINITY, f64::INFINITY);
            let mut boxes = vec![(far, -far); n];
            for p in frame {
                let (ends, r) = self.emitters[p.emitter].span(p);
                let (lo, hi) = &mut boxes[p.emitter];
                for q in ends {
                    *lo = V(lo.0.min(q.0 - r), lo.1.min(q.1 - r), lo.2.min(q.2 - r));
                    *hi = V(hi.0.max(q.0 + r), hi.1.max(q.1 + r), hi.2.max(q.2 + r));
                }
                let h = &mut heights[p.emitter];
                *h = (h.0.min(p.pos.1), h.1.max(p.pos.1));
                alive[p.emitter] += 1;
            }
            for (k, s) in stats.iter_mut().enumerate().filter(|(k, _)| alive[*k] > 0) {
                if alive[k] > s.0 {
                    (s.0, s.1) = (alive[k], start + i);
                }
                s.2 += 1;
                let sides = boxes[k].1 - boxes[k].0;
                if sides.len() > s.3.len() {
                    s.3 = sides;
                }
            }
        }
        // millimetres; null when nothing was there
        let height = |y: f64| {
            if y.is_finite() {
                J::Num((y * 1000.).round() / 1000.)
            } else {
                J::Null
            }
        };
        let mut rows: Vec<J> = self
            .emitters
            .iter()
            .zip(stats)
            .zip(heights)
            .enumerate()
            .map(
                |(k, ((e, (alive, frame, frames, extent)), (y_min, y_max)))| {
                    let mut row = obj([
                        ("path", st(&e.path)),
                        ("kind", st(e.kind.name())),
                        ("alive_peak", num(alive)),
                        (
                            "alive_peak_frame",
                            if alive > 0 { num(frame) } else { J::Null },
                        ),
                        ("alive_frames", num(frames)),
                        (
                            "box_m",
                            nums(extent.a().map(|x| (x * 1000.).round() / 1000.)),
                        ),
                        ("y_min", height(y_min)),
                        ("y_max", height(y_max)),
                    ]);
                    if let Kind::Mesh(mp) = e.kind {
                        row["model_m"] = J::Num(mp.diag * mp.scale_range[1]);
                    }
                    if let Some((f, i)) = self.light_peak(k) {
                        row["light_peak_f"] = num(start + f);
                        row["light_peak_intensity"] = J::Num(i);
                    }
                    row
                },
            )
            .collect();
        for tr in &self.trails {
            let sample = |k: usize| &self.points[tr.first + 2 * k];
            let width = (0..tr.count)
                .map(|k| (self.points[tr.first + 2 * k + 1].pos - sample(k).pos).len())
                .fold(0.0, f64::max);
            let ys = self.points[tr.first..tr.first + 2 * tr.count]
                .iter()
                .map(|q| q.pos.1);
            let (y_min, y_max) = ys.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), y| {
                (lo.min(y), hi.max(y))
            });
            let frames = (start..=end)
                .filter(|&f| {
                    let t = clock.world_at(f as f64 / fps);
                    (0..tr.count)
                        .filter(|&k| (t - tr.history..=t + 1e-10).contains(&sample(k).t))
                        .count()
                        >= 2
                })
                .count();
            rows.push(obj([
                ("path", st(&tr.path)),
                (
                    "kind",
                    st(if tr.ribbon.is_some() {
                        "ribbon"
                    } else {
                        "trail"
                    }),
                ),
                ("samples", num(tr.count)),
                ("frames_with_segments", num(frames)),
                ("width_max_m", J::Num(width)),
                ("y_min", height(y_min)),
                ("y_max", height(y_max)),
            ]));
        }
        (!rows.is_empty()).then(|| arr(rows))
    }
    pub fn draw(
        &self,
        i: usize,
        t: f64,
        right: V,
        up: V,
        px_world: impl Fn(V) -> f64,
        quad: impl FnMut(Quad, Sprite),
    ) {
        let mut sink = sort::Sink::new(self.sort, right, up, quad);
        for (row, tr) in self.trails.iter().enumerate() {
            let sample = |k: usize| &self.points[tr.first + k * 2];
            let emitter = (self.emitters.len() + row) as u32;
            if let Some(params) = tr.ribbon {
                for seg in build_ribbon_strip(
                    &self.points[tr.first..tr.first + tr.count * 2],
                    t,
                    tr.history,
                    params,
                ) {
                    sink.quad(
                        seg.0,
                        Sprite {
                            paint: tr.paint,
                            alpha: seg.2.map(|a| a * tr.paint.opacity),
                            profile: Profile::Ribbon,
                            texture: tr.paint.texture.map(|id| &self.textures[id]),
                            longitudinal: seg.1,
                            age: 0.,
                            seed: 0,
                            soft_depth: tr.soft_depth,
                            tail_fade: 0.,
                            emitter,
                            extra: Extra::NONE,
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
                sink.quad(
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
                        soft_depth: tr.soft_depth,
                        tail_fade: 0.,
                        emitter,
                        extra: Extra::NONE,
                    },
                );
            }
        }
        for p in self.frames.get(i).into_iter().flatten() {
            let e = &self.emitters[p.emitter];
            if let Some(tr) = e.trail {
                let (_, c, a) = e.life_sample(p.u);
                for (corners, longitudinal, fade) in
                    tr.quads(&self.frames, i, p.id, up.cross(right))
                {
                    sink.quad(
                        corners,
                        Sprite {
                            paint: Paint {
                                colors: [c; 2],
                                texture: None,
                                ..e.paint
                            },
                            alpha: fade.map(|f| f * e.paint.opacity * a),
                            profile: Profile::Ribbon,
                            longitudinal,
                            age: p.u,
                            seed: p.seed,
                            texture: None,
                            soft_depth: e.soft_depth,
                            tail_fade: 0.,
                            emitter: p.emitter as u32,
                            extra: Extra::NONE,
                        },
                    );
                }
            }
            if matches!(e.kind, Kind::Mesh(_)) {
                continue;
            }
            let (r, c, a) = e.sample(p);
            let paint = Paint {
                add: e.paint.add,
                colors: [c; 2],
                ..e.paint
            };
            let shaped = |profile| if e.unmasked { Profile::Ribbon } else { profile };
            let mut sprite = Sprite {
                paint,
                alpha: [paint.opacity * a * e.fade(t); 2],
                longitudinal: [0., 1.],
                age: p.u,
                seed: p.seed,
                texture: paint.texture.map(|id| &self.textures[id]),
                profile: Profile::Disc,
                soft_depth: e.soft_depth,
                tail_fade: 0.,
                emitter: p.emitter as u32,
                extra: Extra::NONE,
            };
            if e.lit.is_some() {
                let glow = e.glow(p);
                sprite.paint.colors = [c - glow; 2];
                sprite.extra.emission = glow;
            }
            let mut centre = p.pos;
            // in-plane half axes of smoke, ink_puff, dust and embers: stretched along the screen
            // velocity (`stretch_s`), else turned by `roll`
            let plane = || -> (V, V) {
                let v = right * p.vel.dot(right) + up * p.vel.dot(up);
                if e.stretch > 0. && v.len() > 1e-9 {
                    let axis = v.unit();
                    return (
                        right.cross(up).cross(axis) * r,
                        axis * (r + v.len() * e.stretch),
                    );
                }
                let Some(spin) = e.roll else {
                    return (right * r, up * r);
                };
                let [_, _, angle, sign] = looks(p.seed);
                let turn = if sign < 0.5 { -spin } else { spin };
                let (s, c) = (angle * std::f64::consts::TAU + turn * p.u * e.life).sin_cos();
                ((right * c + up * s) * r, (up * c - right * s) * r)
            };
            let (x, y, profile) = match e.kind {
                Kind::Bolt(bolt) => {
                    let end = bolt
                        .target
                        .map_or_else(|| p.pos + V::from(bolt.direction), V::from);
                    let r_taper = r * (1.0 - bolt.taper_over_life * p.u).max(0.0);
                    if bolt.core > 0. {
                        sprite.extra.emission = V::from(bolt.core_color);
                    }
                    sprite.extra.beam = [bolt.core, p.u * e.life * bolt.scroll_hz];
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
                            sink.quad(
                                [
                                    path[k - 1] - prev,
                                    path[k] - next,
                                    path[k] + next,
                                    path[k - 1] + prev,
                                ],
                                Sprite {
                                    profile: shaped(Profile::Beam),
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
                    let (x, y) = plane();
                    (x, y, Profile::Smoke { alpha_erosion })
                }
                Kind::InkPuff {
                    alpha_erosion,
                    ink_edge,
                } => {
                    let (x, y) = plane();
                    (
                        x,
                        y,
                        Profile::InkPuff {
                            alpha_erosion,
                            ink_edge,
                        },
                    )
                }
                Kind::Decal {
                    rotation,
                    spin,
                    cracks,
                } => {
                    if let Some(k) = cracks {
                        // cracks mix the two request colours by crack distance
                        sprite.paint.colors = e.paint.colors;
                        sprite.extra.cracks =
                            Some([r, k.cell_m.unwrap_or(0.18 * r), k.width, k.radial]);
                    }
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
                    let width = r * e.streak[0];
                    let length = width + v.len() * e.streak[1];
                    if e.tail_fade > 0. {
                        // the head end sits on the particle so the fading tail trails behind it
                        centre = p.pos - axis * (length - width);
                        sprite.tail_fade = e.tail_fade;
                    }
                    (
                        right.cross(up).cross(axis) * width,
                        axis * length,
                        Profile::Streak(width / length.max(1e-9)),
                    )
                }
                _ => {
                    let (x, y) = plane();
                    (x, y, Profile::Disc)
                }
            };
            sprite.extra.lit = e.lit.map(|l| (l, [x.unit(), y.unit()]));
            sink.quad(
                [
                    centre - x - y,
                    centre + x - y,
                    centre + x + y,
                    centre - x + y,
                ],
                Sprite {
                    profile: shaped(profile),
                    ..sprite
                },
            );
        }
        sink.finish();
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
        let segments = [1, 2, 4].map(|d| (self.segments / d).max(1));
        let mut trunk = displace(start, end, segments[0], self.jitter, &mut rng);
        self.apply_sway(&mut trunk, axis, side, t, (seed & 0xff) as f64 * 0.13);
        draw(&trunk, 1.);
        let span = (end - start).len();
        // fork points 1 ..= segments − 2 (14 and 6 with the default 16 segments)
        let room = [segments[0] as f64 - 2., segments[1] as f64 - 2.];
        for i in 0..self.branches {
            let k = 1 + ((i as f64 + random(&mut rng)) * room[0] / self.branches as f64) as usize;
            let angle = random(&mut rng) * std::f64::consts::TAU;
            let length = span * (0.12 + 0.18 * random(&mut rng));
            let tip = trunk[k]
                + (axis * 0.6 + side * angle.cos() + axis.cross(side) * angle.sin()) * length;
            let mut branch = displace(trunk[k], tip, segments[1], self.jitter * 0.45, &mut rng);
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
                let sk = 1
                    + ((j as f64 + random(&mut rng)) * room[1] / self.sub_branches as f64) as usize;
                let s_ang = random(&mut rng) * std::f64::consts::TAU;
                let s_len = span * (0.06 + 0.10 * random(&mut rng));
                let sb_dir = if b_axis.len() > 0.5 { b_axis } else { axis };
                let sb_side = sb_dir.perp();
                let s_tip = branch[sk]
                    + (sb_dir * 0.55 + sb_side * s_ang.cos() + sb_dir.cross(sb_side) * s_ang.sin())
                        * s_len;
                let sub = displace(branch[sk], s_tip, segments[2], self.jitter * 0.22, &mut rng);
                draw(&sub, 0.22);
            }
        }
    }
}
// `segments` is a power of two, so every midpoint has two existing neighbours.
fn displace(start: V, end: V, segments: usize, mut amplitude: f64, rng: &mut u32) -> Vec<V> {
    let mut points = vec![start; segments + 1];
    points[segments] = end;
    let mut stride = segments;
    while stride > 1 {
        for i in (0..segments).step_by(stride) {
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
    /// Streak alpha × `streak_tail(v, tail_fade)`, v along the quad (0 tail, 1 head); 0 elsewhere.
    tail_fade: f64,
    /// Row of `result.vfx_emitters` that drew it (emitters, then trail spans).
    emitter: u32,
    extra: Extra,
}
/// Lit, emission, beam and crack values of a sprite (w3v §2.5, §2.8); `NONE` draws as before.
#[derive(Clone, Copy)]
struct Extra {
    /// Parameters and the unit (right, up) axes of the sprite plane; normal frame (R, U, R × U).
    lit: Option<(Lit, [V; 2])>,
    /// Added after lighting; × exp(−(y/beam[0])²) when beam[0] > 0.
    emission: V,
    /// Beam core width (0: none) and noise u offset (age·life·scroll_hz).
    beam: [f64; 2],
    /// [decal radius m, cell m, crack width, radial]; cellular seed = the sprite seed.
    cracks: Option<[f64; 4]>,
}
impl Extra {
    const NONE: Self = Self {
        lit: None,
        emission: V(0., 0., 0.),
        beam: [0.; 2],
        cracks: None,
    };
}
/// What a lit sprite pixel sees, built per pixel by the renderer (GPU: `vfx_light` in `vfx_fs`).
pub struct PixelLight<'a> {
    /// (normal, wrap) → ambient + Σ key/fill/rim colour·intensity·wrap_lambert(n·dir, wrap) (key ×
    /// its shadow visibility) + Σ local lights colour·intensity·attenuation·wrap_lambert(n·l, wrap)
    /// (× their shadows), at the pixel's world point.
    pub irradiance: &'a dyn Fn(V, f64) -> V,
    /// Unit direction toward the key light (`Lights` dir 0).
    pub key_dir: V,
    /// Key colour × intensity × key shadow visibility at the pixel.
    pub key_radiance: V,
    /// Unit vector from the pixel to the eye (view back when ortho).
    pub to_eye: V,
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
    /// Alpha × 1 − tail_fade·(1 − v) (`vfx_physics::streak_tail`).
    pub tail_fade: f64,
    pub emitter: usize,
    /// [wrap, curvature, bump, scatter, scatter_g] of a lit sprite.
    pub lit: Option<[f64; 5]>,
    /// Unit right and up of the sprite plane (zero unless lit).
    pub axes: [V; 2],
    pub emission: V,
    /// Premul blend: keep = 1 − (1 − keep)·occlusion.
    pub occlusion: Option<f64>,
    /// [core width (0 none), noise u offset].
    pub beam: [f64; 2],
    /// [radius m, cell m, crack width, radial].
    pub cracks: Option<[f64; 4]>,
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
            tail_fade: self.tail_fade,
            emitter: self.emitter(),
            lit: self
                .extra
                .lit
                .map(|(l, _)| [l.wrap, l.curvature, l.bump, l.scatter, l.scatter_g]),
            axes: self.extra.lit.map_or([V::default(); 2], |(_, axes)| axes),
            emission: self.extra.emission,
            occlusion: self.paint.occlusion,
            beam: self.extra.beam,
            cracks: self.extra.cracks,
        }
    }
    pub fn emitter(self) -> usize {
        self.emitter as usize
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
    /// Source color, source weight and destination transmission (including the alpha rim);
    /// `light` is read only for lit sprites. Order as in `vfx_fs`: tail fade, texture, crack colour,
    /// lighting, emission, kind field, noise, crack coverage, rim, premul.
    pub fn shade(self, local_u: f64, v: f64, light: &PixelLight) -> (V, f64, f64) {
        let opacity = (self.alpha[0] + (self.alpha[1] - self.alpha[0]) * local_u)
            * streak_tail(v, self.tail_fade);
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
        let crack = |x: f64, y: f64| {
            self.extra
                .cracks
                .map(|[r, cell, w, radial]| cracks_coverage(x, y, r, cell, w, radial, self.seed))
        };
        let cracked = crack(x, y);
        if let Some((_, t)) = cracked {
            core = self.paint.colors[0].lerp(self.paint.colors[1], t);
        }
        if let Some((lit, [ax_r, ax_u])) = self.extra.lit {
            let ink = matches!(self.profile, Profile::InkPuff { .. });
            let s = (self.seed % 65521) as f64 + if ink { 0.71 } else { 0.37 };
            // the height the bump differentiates: the profile's own fbm (cracks: −coverage)
            let height = |x: f64, y: f64| match (crack(x, y), self.profile) {
                (Some((c, _)), _) => -c,
                (None, Profile::Smoke { .. }) => fbm(V(x * 2.4 + self.age * 0.45, y * 2.4, s)),
                (None, Profile::InkPuff { .. }) => {
                    0.65 * fbm(V(x * 3.1, y * 3.1 + self.age * 0.35, s))
                        + 0.35 * fbm(V(x * 7.5 + 1.3, y * 7.5, s + 11.0))
                }
                (None, _) => fbm(V((x + 1.) * 3.5, (y + 1.) * 3.5, s)),
            };
            let [nx, ny, nz] = lit_normal_ts(x, y, lit.curvature, lit.bump, &height);
            let n = ax_r * nx + ax_u * ny + ax_r.cross(ax_u) * nz;
            let e = (light.irradiance)(n, lit.wrap)
                + light.key_radiance
                    * (lit.scatter * hg4pi((-light.key_dir).dot(light.to_eye), lit.scatter_g));
            core = V(core.0 * e.0, core.1 * e.1, core.2 * e.2) + self.extra.emission;
        }
        let [beam_core, scroll] = self.extra.beam;
        if beam_core > 0. {
            let q = y / beam_core;
            core = core + self.extra.emission * (-q * q).exp();
        }
        let premul = |keep: f64| self.paint.occlusion.map_or(keep, |o| 1. - (1. - keep) * o);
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
            let keep = if self.paint.add {
                1.
            } else {
                premul(1. - alpha)
            };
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
            let keep = if self.paint.add {
                1.
            } else {
                premul(1. - alpha)
            };
            return (ink_pool, alpha, keep);
        }
        let mut field = match self.profile {
            Profile::Beam if beam_core > 0. => (-4. * y * y).exp(),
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
            let n = fbm(V((u + scroll) * 7., v * 7., seed));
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
        if let Some((c, _)) = cracked {
            field = c;
            coverage = c;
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
        let keep = if self.paint.add {
            1.
        } else {
            premul(1. - alpha)
        };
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
                    space: crate::bind::Space::Bone,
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
                space: crate::bind::Space::Bone,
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
    fn world_time_applies_the_ramp_but_not_hitstops() -> R<()> {
        let hitstop = r#""hitstops":[{"t":1,"duration_s":0.5}]"#;
        let plain = Clock::from_job(&parse(format!("{{{hitstop}}}").as_bytes())?)?;
        for t in [0., 0.5, 1.25, 2.] {
            assert_eq!(plain.world_at(t), t);
            assert_eq!(plain.world_to_actor(t), plain.at(t));
        }
        // A no-op key must not freeze VFX during the hitstop.
        let noop = Clock::from_job(&parse(
            format!(r#"{{{hitstop},"time_scale_keys":[{{"t":0,"scale":1}}]}}"#).as_bytes(),
        )?)?;
        assert_eq!(noop.world_at(1.25), 1.25);
        assert_eq!(noop.at(1.25), 1.);
        let half = Clock::from_job(&parse(
            format!(r#"{{{hitstop},"time_scale_keys":[{{"t":0,"scale":0.5}}]}}"#).as_bytes(),
        )?)?;
        for t in [0.5, 1.25, 2.] {
            assert!((half.world_at(t) - 0.5 * t).abs() < 1e-12);
            assert!((half.world_to_actor(half.world_at(t)) - half.at(t)).abs() < 1e-12);
        }
        let ramp = Clock::from_job(&parse(
            br#"{"hitstops":[{"t":0.1,"duration_s":0.4}],"time_scale_keys":[{"t":0,"scale":0.7}]}"#,
        )?)?;
        for f in 3..=15 {
            let t = f as f64 / 30.;
            assert_eq!(ramp.at(t), ramp.at(0.1));
            assert_eq!(ramp.world_to_actor(ramp.world_at(t)), ramp.at(0.1));
        }
        let mut decimal = parse(br#"{"hitstops":[{"t":0.3,"duration_s":0.6}]}"#)?;
        for keys in [J::Null, parse(br#"[{"t":0,"scale":0.7}]"#)?] {
            decimal["time_scale_keys"] = keys;
            let clock = Clock::from_job(&decimal)?;
            assert_eq!(clock.at(0.3), clock.at(27. / 30.));
            assert_eq!(clock.at(0.3), clock.world_to_actor(clock.world_at(0.9)));
            assert!(clock.at(0.9 + 1e-10) > clock.at(0.3));
        }
        Ok(())
    }
    #[test]
    fn preserves_temperature_spike_between_uniform_samples() -> R<()> {
        let j = parse(br#"{"temperature_keys":[[0,300],[0.01,3100],[0.02,300],[1,300]]}"#)?;
        let t = temperatures(&j, "test")?.unwrap();
        assert_eq!(at_life(&t, 0.01, lerp), 3100.);
        assert_eq!(at_life(&t, 0.02, lerp), 300.);
        assert!(t.windows(2).all(|pair| pair[0].0 < pair[1].0));
        Ok(())
    }

    #[test]
    fn seeded_sparks() {
        let run = |mut s| aim(V::Y, 0.8, 2., [0.65, 0.7], velocity_draws(&mut s)).a();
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
            tail_fade: 0.,
            emitter: 0,
            extra: Extra::NONE,
        };
        let unlit = PixelLight {
            irradiance: &|_, _| V(1., 1., 1.),
            key_dir: V::Y,
            key_radiance: V::default(),
            to_eye: V(0., 0., 1.),
        };
        let line = |u| {
            (0..128)
                .map(|i| sprite.shade(u, (i as f64 + 0.5) / 128., &unlit).1)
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
            segments: 16,
            core: 0.,
            core_color: [1.; 3],
            scroll_hz: 0.,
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
            space: crate::bind::Space::Bone,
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
                tail_fade: 0.,
                emitter: 0,
                extra: Extra::NONE,
            };
            let light = PixelLight {
                irradiance: &|_, _| V(1., 1., 1.),
                key_dir: V::Y,
                key_radiance: V::default(),
                to_eye: V(0., 0., 1.),
            };
            let mut sum = 0.0;
            for iy in 0..16 {
                for ix in 0..16 {
                    sum += s
                        .shade((ix as f64 + 0.5) / 16.0, (iy as f64 + 0.5) / 16.0, &light)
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
                (&[], &[]),
                0,
                10,
                30.,
                &clock,
                &mut budget,
                resolve,
                sample,
                auto_bones,
                |_, _, _, _| None,
                &|_| unreachable!(),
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
            (&[], &[]),
            0,
            30,
            30.,
            &clock,
            &mut budget,
            |_, _| Ok(None),
            |_, _, offset, _| offset,
            |_| vec![],
            |_, _, _, _| None,
            &|_| unreachable!(),
        )?;
        fx.simulate(0, 30, 30., &clock)?;
        Ok(fx)
    }
    #[test]
    fn particle_shared_wind_respects_overrides_and_bake_keys() -> R<()> {
        #[derive(Debug)]
        struct Gust(f64);
        impl crate::ext::ParticleWind for Gust {
            fn velocity(&self, t: f64, p: V) -> V {
                V(self.0 * t * p.1, 0., 0.)
            }
        }
        struct Provider;
        impl crate::ext::PhysicsStepHook for Provider {
            fn name(&self) -> &str {
                "test"
            }
            fn particle_wind(&self, j: &J) -> R<Option<Arc<dyn crate::ext::ParticleWind>>> {
                Ok(match j["gust"] {
                    J::Num(v) => Some(Arc::new(Gust(v))),
                    _ => None,
                })
            }
        }
        let mut reg = crate::ext::ExtensionRegistry::new();
        reg.register_physics(Provider);
        crate::ext::with_test_registry(reg, || {
            let drift = |scene: &str, local: &str| -> R<f64> {
                let fx = simulated(&format!(
                    r#"{{{scene}"vfx_particles":[{{{local}"kind":"dust","count":1,"pos":[0,1,0],"speed":0,"life_s":2,"t0":0,"t1":0}}]}}"#
                ))?;
                Ok(emitter_particles(&fx, 0).last().unwrap().1[0])
            };
            assert!(drift(r#""wind":[2,0,0],"#, "")? > 0.);
            assert!(drift(r#""gust":2,"#, "")? > 0.);
            assert!(drift(r#""gust":-2,"#, "")? < 0.);
            assert_eq!(drift(r#""gust":2,"#, r#""drag":0,"#)?, 0.);
            assert_eq!(drift(r#""gust":2,"#, r#""wind":[0,0,0],"#)?, 0.);
            assert_eq!(drift(r#""gust":2,"physics_link":false,"#, "")?, 0.);
            Ok(())
        })
    }
    #[test]
    fn single_ribbon_segment_crosses_smoke_without_restarting_its_uv() -> R<()> {
        let mut fx = simulated(
            r#"{"vfx_sort":"depth","ribbon_trails":[{"bone":"root","t1":0.5,"sample_fps":2,"lifetime_frames":30,"subdivisions":1,"soft_depth":0.4}],
            "vfx_particles":[{"kind":"smoke","pos":[0,0.45,0],"count":1,"t0":0.5,"size":[1,1]}]}"#,
        )?;
        for p in &mut fx.points {
            let x = 4. * p.t - 1.;
            p.pos = V(x, p.offset.1, x + 0.5 * (p.offset.1 - 0.45));
        }
        let right = V(1., 0., 0.);
        let mut smoke_seen = false;
        let mut halves = [false; 2];
        fx.draw(
            15,
            0.5,
            right,
            V::Y,
            |_| 0.01,
            |q, s| {
                if s.emitter() == 0 {
                    assert!(!smoke_seen);
                    smoke_seen = true;
                    return;
                }
                halves[usize::from(smoke_seen)] = true;
                assert_eq!(s.soft_depth(), 0.4);
                assert_eq!(s.gpu_desc().soft_depth, 0.4);
                for (p, uv) in q.points.into_iter().zip(q.uv) {
                    assert!(if smoke_seen {
                        p.2 >= -1e-12
                    } else {
                        p.2 <= 1e-12
                    });
                    assert!((uv.0 - (p.0 + 1.) * 0.5).abs() < 1e-12);
                }
            },
        );
        assert_eq!(halves, [true, true]);

        fx.sort = sort::Order::Emission;
        let mut ids = Vec::new();
        fx.draw(15, 0.5, right, V::Y, |_| 0.01, |_, s| ids.push(s.emitter()));
        assert_eq!(ids, [1, 0]);
        Ok(())
    }
    #[test]
    fn bone_and_particle_trails_forward_soft_depth() -> R<()> {
        let mut fx = simulated(
            r#"{"vfx_trails":[{"bone":"root","soft_depth":0.2}],
            "vfx_particles":[{"kind":"dust","pos":[0,1,0],"count":1,"speed":1,"soft_depth":0.3,"trail":{"length_s":0.1,"width_m":0.2}}]}"#,
        )?;
        for p in &mut fx.points {
            p.pos = p.offset + V(p.t, 0., 0.);
        }
        let mut depths = [None; 2];
        fx.draw(
            3,
            0.1,
            V(1., 0., 0.),
            V::Y,
            |_| 0.01,
            |_, s| {
                if s.profile == Profile::Ribbon {
                    depths[s.emitter()] = Some(s.soft_depth());
                }
            },
        );
        assert_eq!(depths, [Some(0.3), Some(0.2)]);
        Ok(())
    }
    #[test]
    fn expired_parent_children_survive_single_frame_render() -> R<()> {
        let json = r#"{"vfx_particles":[{"kind":"sparks","pos":[0,1,0],"count":1,"speed":1,"life_s":0.5,"sub_emitters":[{"on":"expire","emitter":{"kind":"dust","count":2,"life_s":1,"speed":0.5}}]}]}"#;
        let clock = Clock::new(&J::Null)?;
        let make = |start, end| -> R<Effects> {
            let mut budget = 64 << 20;
            let mut fx = Effects::new(
                &parse(json.as_bytes())?,
                (&[], &[]),
                start,
                end,
                30.,
                &clock,
                &mut budget,
                |_, _| Ok(None),
                |_, _, offset, _| offset,
                |_| vec![],
                |_, _, _, _| None,
                &|_| unreachable!(),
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
                (&[], &[]),
                0,
                30,
                30.,
                &clock,
                &mut budget,
                |_, _| Ok(None),
                |_, _, offset, _| offset,
                |_| vec![],
                |_, _, _, _| None,
                &|_| unreachable!(),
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
            !vs.is_empty()
                && vs
                    .iter()
                    .all(|v| (v.unit() - want).len() < 1e-9 && v.len() > 1.)
        };
        // Local +Y under Rx(90) is world +Z.
        assert!(close(&run("")?, V(0., 0., 1.)));
        assert!(close(&run(r#","dir_space":"attach""#)?, V(0., 0., 1.)));
        assert!(close(&run(r#","dir_space":"world""#)?, V::Y));
        let unattached = |space: &str| {
            simulated(&format!(
                r#"{{"vfx_particles":[{{"kind":"sparks","pos":[0,0,0],"dir_space":"{space}"}}]}}"#
            ))
        };
        // without attach dir is world already, so only attach is refused
        assert!(unattached("world").is_ok());
        let err = unattached("attach").err().map(|e| e.to_string());
        assert!(err.is_some_and(|e| e.contains("dir_space: attach needs attach")));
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
    fn attached_particle_resume_preserves_collisions_children_and_bolt_paths() -> R<()> {
        let clock = Clock::new(&J::Null)?;
        let job = parse(
            br#"{"vfx_particles":[
            {"kind":"sparks","attach":{"actor":0,"inherit_velocity":0.5},
             "dir":[0,-1,0],"spread_deg":0,"speed":2,"count":2,"life_s":0.8,"floor_y":0.2,
             "sub_emitters":[
                 {"on":"collision","emitter":{"kind":"dust","count":3,"life_s":0.7,"speed":0.5}},
                 {"on":"expire","emitter":{"kind":"dust","count":2,"life_s":0.3,"speed":0.1}}
             ]},
            {"kind":"bolt","attach":{"actor":0},"count":1,"life_s":1.2}
        ]}"#,
        )?;
        let run = |end, delta: f64, limit| -> R<Effects> {
            let mut budget = 64 << 20;
            let mut fx = Effects::new(
                &job,
                (&[], &[]),
                0,
                end,
                30.,
                &clock,
                &mut budget,
                |_, _| Ok(None),
                |_, _, offset, _| offset,
                |_| vec![],
                |_, _, _, _| None,
                &|_| unreachable!(),
            )?;
            for p in &mut fx.points {
                p.pos = V(p.t + if p.t > 0.2 { delta } else { 0. }, 1., 0.);
            }
            fx.simulate_with_limit(0, end, 30., &clock, limit)?;
            Ok(fx)
        };
        let limit = 16 << 20;
        let short = run(15, 0., limit)?;
        assert!(!emitter_particles(&short, 1).is_empty());
        let (resumed, metrics) = crate::system::stage(|| run(30, 0., limit));
        let full = resumed?;
        assert_eq!(metrics["cache_events"]["particles_resume"].u()?, 1);
        assert!(!emitter_particles(&full, 2).is_empty());
        let clean = run(30, 0., 0)?;
        assert_eq!(format!("{:?}", full.frames), format!("{:?}", clean.frames));
        assert_eq!(full.born, clean.born);
        assert!(Arc::ptr_eq(&full.frames, &run(30, 0., limit)?.frames));
        let changed = run(30, 1., limit)?;
        assert!(!Arc::ptr_eq(&full.frames, &changed.frames));
        assert_ne!(emitter_particles(&full, 3), emitter_particles(&changed, 3));
        assert_eq!(
            format!("{:?}", changed.frames),
            format!("{:?}", run(30, 1., 0)?.frames)
        );
        Ok(())
    }

    #[test]
    fn particle_bake_reuses_display_edits_but_checks_emission_and_collision() -> R<()> {
        let source = falling_with(DUST_ON_COLLISION);
        let first = simulated(&source)?;
        let restyled =
            simulated(&source.replace(r#""kind":"sparks""#, r#""kind":"sparks","opacity":0.8"#))?;
        if crate::system::cache_budget().shared > 1 << 20 {
            assert!(Arc::ptr_eq(&first.frames, &restyled.frames));
        }
        assert_eq!(first.born, restyled.born);
        let raised = simulated(&source.replace("0.2", "0.7"))?;
        let faster = simulated(&source.replace(r#""speed":2"#, r#""speed":4"#))?;
        assert!(!Arc::ptr_eq(&first.frames, &raised.frames));
        assert!(!Arc::ptr_eq(&first.frames, &faster.frames));
        Ok(())
    }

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
