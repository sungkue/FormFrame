use crate::{
    R, fail,
    json::*,
    math::*,
    model::{Model, World},
};
use std::{
    collections::BTreeMap,
    f64::consts::TAU,
    sync::{Mutex, PoisonError},
};
pub const DT: f64 = 1. / 120.;
fn invertible(m: M) -> bool {
    let [x, y, z] = m.0;
    let det = x.dot(y.cross(z));
    det.is_finite() && det.abs() > 1e-15
}
fn cap(v: V, max: f64) -> V {
    v * (max / v.len().max(max))
}
fn soft(v: V, max: f64) -> V {
    let k = v.len() / max;
    if k < 1e-10 { v } else { v * (k.tanh() / k) }
}
// No upper bounds: Spring::drive is implicit, so no stiffness, damping or gain diverges it.
fn opt(j: &J, k: &str, default: f64, min: f64) -> R<f64> {
    let value = j[k].opt_f(default)?;
    if value < min {
        return fail(&format!(
            "invalid physics parameter {k}: got {value}, allowed >= {min}"
        ));
    }
    Ok(value)
}
/// `WindMode` of a spring chain or cloth: false = "gain" (wind and anchor velocity scaled by their
/// own coefficients), true = "relative_air" (the wind coefficient scales wind - anchor velocity, so
/// the body-motion coefficient `drag` is not read and is rejected when given).
fn relative_air(c: &J, drag: &str) -> R<bool> {
    let relative = if c["WindMode"] == J::Null {
        false
    } else {
        match c["WindMode"].s()? {
            "gain" => false,
            "relative_air" => true,
            other => {
                return fail(&format!(
                    "WindMode must be gain or relative_air, got '{other}'"
                ));
            }
        }
    };
    if relative && c[drag] != J::Null {
        return fail(&format!(
            "WindMode relative_air does not read {drag}: its WindDrag coefficient scales wind minus the anchor velocity"
        ));
    }
    Ok(relative)
}
/// `spring_chains` item keys: PascalCase and the snake_case spelling.
const SPRING_KEYS: [(&str, &str); 12] = [
    ("Bones", "bones"),
    ("Hz", "hz"),
    ("Zeta", "zeta"),
    ("Inertia", "inertia"),
    ("Drag", "drag"),
    ("WindDrag", "wind_drag"),
    ("WindMode", "wind_mode"),
    ("MaxBendDeg", "max_bend_deg"),
    ("LeafLen", "leaf_len"),
    ("SwayAmp", "sway_amp"),
    ("SwayRate", "sway_rate"),
    ("Seed", "seed"),
];
/// One `spring_chains` item with its snake_case keys read under their PascalCase names.
fn spring_chain(c: &J, path: &str) -> R<J> {
    let mut out = c.clone();
    for (pascal, snake) in SPRING_KEYS {
        if c[snake] != J::Null {
            if c[pascal] != J::Null {
                return fail(&format!("{path}: give {pascal} or {snake}, not both"));
            }
            out[pascal] = c[snake].clone();
        }
    }
    Ok(out)
}
#[derive(Clone, Copy, Default)]
pub struct Spring {
    pub u: V,
    pub du: V,
}
impl Spring {
    pub fn drive(&mut self, target: V, dv: V, hz: f64, zeta: f64, inertia: f64) {
        let w = TAU * hz;
        self.du = (self.du - dv * inertia + (target - self.u) * (w * w * DT))
            * (1. / (1. + 2. * zeta * w * DT + (w * DT).powi(2)));
        self.u = self.u + self.du * DT;
    }
}
fn noise(t: f64, seed: u32) -> f64 {
    let x = t.floor() as u32;
    let f = t.fract();
    let value = |x: u32| {
        let mut v = x
            .wrapping_mul(1664525)
            .wrapping_add(seed.wrapping_mul(1013904223));
        v ^= v >> 16;
        v = v.wrapping_mul(2246822519);
        v ^= v >> 13;
        v as f64 / u32::MAX as f64 * 2. - 1.
    };
    value(x) + (value(x.wrapping_add(1)) - value(x)) * f * f * (3. - 2. * f)
}
struct Link {
    id: usize,
    subtree: Vec<usize>,
    spring: Spring,
}
struct Chain {
    links: Vec<Link>,
    anchor: usize,
    probe: V,
    prev: Option<V>,
    v: V,
    hz: f64,
    zeta: f64,
    inertia: f64,
    drag: f64,
    wind_drag: f64,
    angle: f64,
    leaf: f64,
    amp: f64,
    rate: f64,
    seed: u32,
}
struct Cloth {
    ids: [usize; 5],
    masks: Vec<Vec<[f32; 3]>>,
    prev: Option<[V; 3]>,
    vel: [V; 3],
    spring: [Spring; 3],
    yaw: f64,
    rate: f64,
    twist: Spring,
    up: V,
    forward: V,
    belt: V,
    hz: [f64; 3],
    zeta: [f64; 3],
    inertia: [f64; 3],
    max: [f64; 3],
    /// anchor-velocity coefficient of the skirt and sleeves (sleeves 0 in gain mode)
    drag: [f64; 2],
    wind: [f64; 2],
    sag: f64,
    yaw_max: f64,
}
#[derive(Default, Clone)]
pub struct State {
    u: Vec<V>,
    skirt: V,
    sleeves: [V; 2],
    twist: f64,
    /// the `advance` call this state is the result of (0: none yet)
    step: usize,
}
pub struct Physics {
    pub(crate) coupled_air: Option<crate::ext::AirFlowFn>,
    chains: Vec<Chain>,
    cloth: Option<Cloth>,
    wind: V,
    state: State,
    // `advance` calls and the seconds spent in them, for the cost report
    steps: usize,
    sim_s: f64,
    guards: Guards,
    /// chain links held at MaxBendDeg, by the step of the posed state: a state posed again (for
    /// another view, from another thread) sets the same entry, so the count follows the simulated
    /// frames, not the views (a lock: `pose` takes `&self` and the shot poses from several threads)
    bend_capped: Mutex<BTreeMap<usize, usize>>,
}
/// What the guards overrode on one step.
#[derive(Default)]
struct Held {
    capped: bool,
    speed: bool,
    reset: bool,
    yaw: bool,
    cloth_nonfinite: bool,
}
/// 120 Hz steps on which a guard overrode the spring math.
#[derive(Clone, Copy, Default)]
struct Guards {
    /// a spring sat at its displacement cap (chain link leaf x (1.8 + 0.4 per link), cloth 2x max)
    capped_steps: usize,
    /// an anchor moved faster than the 18 m/s (chain) or 25 m/s (cloth) the springs are driven by
    speed_capped_steps: usize,
    /// an anchor jumped more than 3 m in one step (a cut or teleport), so its springs restarted at rest
    reset_steps: usize,
    /// the cloth hips turned faster than YawRateMax, so the twist was driven at YawRateMax
    yaw_rate_capped_steps: usize,
    /// a cloth spring state became non-finite, so that spring restarted at rest
    cloth_nonfinite_steps: usize,
}
fn ramp(a: f64, b: f64, v: f64) -> f64 {
    crate::timeline::smoothstep(((v - a) / (b - a).max(1e-10)).clamp(0., 1.))
}
impl Cloth {
    fn new(c: &J, m: &Model, rest: &World) -> R<Self> {
        let name = c["material"].s()?;
        let materials = m.doc["materials"].list()?;
        let chosen = materials
            .iter()
            .position(|v| v["name"].s().ok() == Some(name))
            .ok_or_else(|| format!("cloth_sway material '{name}' missing"))?;
        let id = |key: &str, default: &str| m.id(c[key].s().unwrap_or(default));
        let ids = [
            id("hips", "hips")?,
            id("forearm_l", "forearm.L")?,
            id("hand_l", "hand.L")?,
            id("forearm_r", "forearm.R")?,
            id("hand_r", "hand.R")?,
        ];
        let [hip, el, hl, er, hr] = ids;
        if !invertible(rest[hip]) {
            return fail("cloth hips have singular rest transform");
        }
        let height = rest[hip].1.1 + opt(c, "BeltAboveHips", 0.025, 0.)?;
        let mut masks = vec![];
        let mut hem = height;
        let mut supported = false;
        for mesh in &m.meshes {
            let mut weights = vec![];
            if mesh.material == Some(chosen) {
                supported = true;
                for (p, ws) in mesh.skin(rest).into_iter().zip(&mesh.weights) {
                    let mut groups = [0.; 3];
                    for &(j, w) in ws {
                        let bone = mesh.binds[j].0;
                        let name = m.names[bone].as_str();
                        if bone == hip
                            || m.parent[bone] == Some(hip) && !matches!(name, "spine" | "chest")
                        {
                            groups[0] += w;
                        }
                        for (k, fore, hand, suffix) in [(1, el, hl, ".L"), (2, er, hr, ".R")] {
                            if bone == fore
                                || bone == hand
                                || name.ends_with(suffix)
                                    && ["upper_arm", "elbow_support", "sleeve_support"]
                                        .iter()
                                        .any(|s| name.starts_with(s))
                            {
                                groups[k] += w;
                            }
                        }
                    }
                    let sleeve = |weight: f64, e: usize, h: usize| {
                        let axis = rest[h].1 - rest[e].1;
                        let d = p - rest[e].1;
                        let along = d.dot(axis.unit());
                        ramp(0.4, 0.7, weight)
                            * ramp(0.035, 0.08, (d - axis.unit() * along).len())
                            * ramp(-0.02, axis.len(), along)
                    };
                    if groups[0] > 0.5 {
                        hem = hem.min(p.1);
                    }
                    weights.push([
                        ramp(0.4, 0.7, groups[0]) as f32,
                        sleeve(groups[1], el, hl) as f32,
                        sleeve(groups[2], er, hr) as f32,
                    ]);
                }
            }
            masks.push(weights);
        }
        if !supported && !m.meshes.is_empty() {
            return fail("cloth_sway material has no primitive");
        }
        for (mesh, mask) in m.meshes.iter().zip(&mut masks) {
            if !mask.is_empty() {
                for (w, p) in mask.iter_mut().zip(mesh.skin(rest)) {
                    w[0] *= ((height - p.1) / (height - hem).max(1e-8))
                        .clamp(0., 1.)
                        .powf(1.5) as f32;
                }
            }
        }
        let triple = |suffix: &str, values: [f64; 3], min| -> R<[f64; 3]> {
            Ok([
                opt(c, &format!("Skirt{suffix}"), values[0], min)?,
                opt(c, &format!("Sleeve{suffix}"), values[1], min)?,
                opt(c, &format!("Twist{suffix}"), values[2], min)?,
            ])
        };
        let wind = [
            opt(c, "SkirtWindDrag", 0.09, 0.)?,
            opt(c, "SleeveWindDrag", 0.04, 0.)?,
        ];
        let max = triple("Max", [0.38, 0.24, 0.7], 0.0001)?;
        let sag = opt(c, "SleeveSag", 0.07, 0.)?;
        // Physics::cloth squares the belt hang and adds up to 1.5 SkirtMax + SleeveMax + SleeveSag
        // to a vertex: past these the vertex math overflows f64.
        let offsets = 1.5 * max[0] + max[1] + sag;
        if height.abs() >= 1e153 || offsets >= 1e300 {
            return fail(&format!(
                "cloth_sway needs belt height (hips + BeltAboveHips) below 1e153 m and 1.5 SkirtMax + SleeveMax + SleeveSag below 1e300 m (past them the cloth vertex math overflows f64), got {height} and {offsets}"
            ));
        }
        Ok(Self {
            ids,
            masks,
            prev: None,
            vel: [V::default(); 3],
            spring: [Spring::default(); 3],
            twist: Spring::default(),
            yaw: 0.,
            rate: 0.,
            up: rest[hip].inv_dir(V::Y).unit(),
            forward: rest[hip].inv_dir(V(0., 0., 1.)).unit(),
            belt: rest[hip].inv_dir(V(0., height - rest[hip].1.1, 0.)),
            hz: triple("Hz", [1.6, 2.6, 1.8], 0.01)?,
            zeta: triple("Zeta", [0.22, 0.25, 0.3], 0.)?,
            inertia: triple("Inertia", [1., 1., 1.1], 0.)?,
            max,
            drag: if relative_air(c, "SkirtDrag")? {
                wind
            } else {
                [opt(c, "SkirtDrag", 0.04, 0.)?, 0.]
            },
            wind,
            sag,
            yaw_max: opt(c, "YawRateMax", 30., 0.)?,
        })
    }
    fn advance(&mut self, w: &World, p: M, wind: V, s: &mut State, held: &mut Held) {
        let [h, el, hl, er, hr] = self.ids;
        let wp = |i: usize| p.pt(w[i].1);
        let pts = [wp(h), wp(el).lerp(wp(hl), 0.65), wp(er).lerp(wp(hr), 0.65)];
        let m = p.mul(w[h]);
        let forward = m.dir(self.forward);
        let yaw = forward.0.atan2(forward.2);
        let upright = ((m.dir(self.up).unit().1 - 0.3) / 0.4).clamp(0., 1.);
        if let Some(prev) = self.prev
            && (pts[0] - prev[0]).len() <= 3.
        {
            for i in 0..3 {
                let k = i.min(1);
                let raw = (pts[i] - prev[i]) * (1. / DT);
                held.speed |= raw.len() > 25.;
                let mut v = cap(raw, 25.);
                if i == 0 {
                    v.1 *= 0.5;
                }
                let target = wind * self.wind[k] - v * self.drag[k];
                self.spring[i].drive(
                    target,
                    v - self.vel[i],
                    self.hz[k],
                    self.zeta[k],
                    self.inertia[k],
                );
                self.vel[i] = v;
                let len = self.spring[i].u.len();
                if !len.is_finite() {
                    // a target or gain past f64 range: restart at rest instead of writing NaN vertices
                    held.cloth_nonfinite = true;
                    self.spring[i] = Spring::default();
                } else if len > 2. * self.max[k] {
                    held.capped = true;
                    self.spring[i].u = cap(self.spring[i].u, 2. * self.max[k]);
                    self.spring[i].du = V::default();
                }
            }
            let spin = ((yaw - self.yaw + TAU / 2.).rem_euclid(TAU) - TAU / 2.) / DT;
            held.yaw |= spin.abs() > self.yaw_max;
            let rate = spin.clamp(-self.yaw_max, self.yaw_max) * upright;
            self.twist.drive(
                V::default(),
                V(rate - self.rate, 0., 0.),
                self.hz[2],
                self.zeta[2],
                self.inertia[2],
            );
            if !self.twist.u.0.is_finite() {
                held.cloth_nonfinite = true;
                self.twist = Spring::default();
            }
            self.rate = rate;
        } else {
            held.reset |= self.prev.is_some();
            self.vel = [V::default(); 3];
            self.spring = [Spring::default(); 3];
            self.twist = Spring::default();
            self.rate = 0.;
        }
        self.prev = Some(pts);
        self.yaw = yaw;
        s.skirt = soft(self.spring[0].u, self.max[0]) * upright;
        s.twist = upright * self.max[2] * (self.twist.u.0 / self.max[2]).tanh();
        for (k, (fore, hand)) in [(el, hl), (er, hr)].into_iter().enumerate() {
            let dir = (wp(hand) - wp(fore)).unit();
            s.sleeves[k] =
                soft(self.spring[k + 1].u, self.max[1]) + (-V::Y + dir * dir.1) * self.sag;
        }
    }
}
impl Physics {
    pub fn new(j: &J, m: &Model) -> R<Self> {
        let rest = m.world(&m.rest);
        let mut chains = vec![];
        let mut used = std::collections::BTreeSet::new();
        for (i, c) in j["spring_chains"].list()?.iter().enumerate() {
            let c = &spring_chain(c, &format!("spring_chains[{i}]"))?;
            let mut links: Vec<Link> = vec![];
            for b in c["Bones"].items()? {
                let id = m.id(b.s()?)?;
                if !used.insert(id) || links.last().is_some_and(|l| m.parent[id] != Some(l.id)) {
                    return fail("spring chains need unique bones in parent-child order");
                }
                links.push(Link {
                    id,
                    subtree: m
                        .order
                        .iter()
                        .copied()
                        .filter(|&i| {
                            std::iter::successors(Some(i), |&i| m.parent[i]).any(|v| v == id)
                        })
                        .collect(),
                    spring: Spring::default(),
                });
            }
            let root = links.first().ok_or("empty spring chain")?.id;
            let anchor = m.parent[root].ok_or("spring root needs a parent")?;
            if !invertible(rest[anchor]) {
                return fail("spring anchor has singular rest transform");
            }
            let leaf = opt(c, "LeafLen", 0.15, 0.001)?;
            let wind_drag = opt(c, "WindDrag", 0.05, 0.)?;
            let point = if links.len() > 1 {
                rest[links[links.len() / 2].id].1
            } else {
                rest[root].1 + rest[root].dir(V::Y).unit() * (0.5 * leaf)
            };
            chains.push(Chain {
                links,
                anchor,
                probe: rest[anchor].inv_dir(point - rest[anchor].1),
                prev: None,
                v: V::default(),
                hz: opt(c, "Hz", 2.6, 0.01)?,
                zeta: opt(c, "Zeta", 0.22, 0.)?,
                inertia: opt(c, "Inertia", 1., 0.)?,
                drag: if relative_air(c, "Drag")? {
                    wind_drag
                } else {
                    opt(c, "Drag", 0.04, 0.)?
                },
                wind_drag,
                angle: opt(c, "MaxBendDeg", 25., 0.)?.to_radians(),
                leaf,
                amp: opt(c, "SwayAmp", 0., 0.)?,
                rate: opt(c, "SwayRate", 0.75, 0.)?,
                seed: u32::try_from(c["Seed"].opt_u(0)?)?,
            });
        }
        chains.sort_by_key(|c| std::iter::successors(Some(c.anchor), |&i| m.parent[i]).count());
        let wind: V = if j["wind"] == J::Null {
            V::default()
        } else {
            j["wind"].numbers::<3>()?.into()
        };
        if !wind.len().is_finite() {
            return fail("wind exceeds numeric range");
        }
        Ok(Self {
            chains,
            coupled_air: None,
            cloth: if j["cloth_sway"] == J::Null {
                None
            } else {
                Some(Cloth::new(&j["cloth_sway"], m, &rest)?)
            },
            wind,
            state: State::default(),
            steps: 0,
            sim_s: 0.0,
            guards: Guards::default(),
            bend_capped: Mutex::default(),
        })
    }
    /// Guard counts so far, with the key names of the bake_physics `guards` report: 120 Hz steps on
    /// which each step guard replaced the spring result, and `bend_capped_bone_frames`, chain links
    /// held at MaxBendDeg, once per link per simulated step that was posed (however many views or
    /// threads posed it).
    pub fn guards(&self) -> J {
        let g = &self.guards;
        obj([
            ("capped_steps", num(g.capped_steps)),
            ("speed_capped_steps", num(g.speed_capped_steps)),
            ("reset_steps", num(g.reset_steps)),
            ("yaw_rate_capped_steps", num(g.yaw_rate_capped_steps)),
            ("cloth_nonfinite_steps", num(g.cloth_nonfinite_steps)),
            (
                "bend_capped_bone_frames",
                num(self
                    .bend_capped
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .values()
                    .sum::<usize>()),
            ),
        ])
    }
    pub fn active(&self) -> bool {
        !self.chains.is_empty() || self.cloth.is_some()
    }
    /// Measured cost over the actors that simulate (None when none does). Work counts each
    /// chain link and each cloth rig once per 120 Hz step; steps follow the shot duration.
    /// `sim_s` is the solver alone; sampling the animated skeleton per step is not in it.
    pub fn cost<'a>(all: impl Iterator<Item = &'a Physics>) -> Option<J> {
        let (mut chains, mut links, mut cloth, mut steps, mut work, mut sim_s) =
            (0, 0, 0, 0, 0, 0.0);
        for p in all.filter(|p| p.active()) {
            let chain_links: usize = p.chains.iter().map(|c| c.links.len()).sum();
            let rigs = usize::from(p.cloth.is_some());
            chains += p.chains.len();
            links += chain_links;
            cloth += rigs;
            steps += p.steps;
            work += p.steps * (chain_links + rigs);
            sim_s += p.sim_s;
        }
        (steps > 0).then(|| {
            crate::cost::entry(
                &[
                    ("chains", num(chains)),
                    ("links", num(links)),
                    ("cloth", num(cloth)),
                    ("steps", num(steps)),
                ],
                work as f64,
                "link_steps",
                &[("frames", 0.5)],
                Some(sim_s),
            )
        })
    }
    pub fn snapshot_bytes(&self) -> usize {
        std::mem::size_of::<State>()
            + self
                .chains
                .iter()
                .map(|c| c.links.len() * std::mem::size_of::<V>())
                .sum::<usize>()
    }
    pub fn advance(&mut self, t: f64, w: &World, p: M) {
        let started = std::time::Instant::now();
        let wind = self
            .coupled_air
            .as_ref()
            .map_or(self.wind, |sample| sample(t, p.1));
        self.state.u.clear();
        let mut held = Held::default();
        for c in &mut self.chains {
            let probe = p.pt(w[c.anchor].pt(c.probe));
            let delta = c.prev.map(|v| probe - v);
            held.speed |= delta.is_some_and(|d| d.len() > 18. * DT);
            held.reset |= delta.is_some_and(|d| d.len() > 3.);
            let v = delta.map_or(V::default(), |d| cap(d * (1. / DT), 18.));
            for (i, link) in c.links.iter_mut().enumerate() {
                let s = &mut link.spring;
                let i = i as f64;
                if delta.is_some_and(|d| d.len() <= 3.) {
                    let phase = t * c.rate + i * 0.27;
                    let breeze = V(
                        noise(phase, c.seed),
                        0.,
                        noise(phase + 3.7, c.seed.wrapping_add(997)),
                    ) * c.amp;
                    s.drive(
                        (wind * c.wind_drag - v * c.drag) * (1. + i * 0.25) + breeze,
                        v - c.v,
                        c.hz,
                        c.zeta,
                        c.inertia * (1. + i * 0.28),
                    );
                    let max = c.leaf * (1.8 + i * 0.4);
                    if s.u.len() > max {
                        held.capped = true;
                        s.u = cap(s.u, max);
                        s.du = s.du * 0.5;
                    }
                } else {
                    *s = Spring::default();
                }
                self.state.u.push(s.u);
            }
            c.prev = Some(probe);
            c.v = if delta.is_some_and(|d| d.len() <= 3.) {
                v
            } else {
                V::default()
            };
        }
        if let Some(c) = &mut self.cloth {
            c.advance(w, p, wind, &mut self.state, &mut held);
        }
        let g = &mut self.guards;
        g.capped_steps += usize::from(held.capped);
        g.speed_capped_steps += usize::from(held.speed);
        g.reset_steps += usize::from(held.reset);
        g.yaw_rate_capped_steps += usize::from(held.yaw);
        g.cloth_nonfinite_steps += usize::from(held.cloth_nonfinite);
        self.steps += 1;
        self.state.step = self.steps;
        self.sim_s += started.elapsed().as_secs_f64();
    }
    pub fn snapshot(&self) -> State {
        self.state.clone()
    }
    pub fn pose(&self, s: &State, w: &mut World, p: M) {
        if !invertible(p) {
            return;
        }
        let mut shifts = s.u.iter();
        let mut bent = 0;
        for c in &self.chains {
            for (i, l) in c.links.iter().enumerate() {
                let origin = w[l.id].1;
                let axis = if let Some(next) = c.links.get(i + 1) {
                    p.dir(w[next.id].1 - origin)
                } else {
                    p.dir(w[l.id].dir(V::Y)).unit() * c.leaf
                };
                let u = *shifts.next().unwrap();
                if axis.len() < 1e-8 || u.len() < 1e-12 {
                    continue;
                }
                let tip = axis + u;
                if !tip.len().is_finite() || tip.len() < 1e-10 || !axis.len().is_finite() {
                    continue;
                }
                let q = Q::arc(axis, tip);
                let angle = 2. * q.1.clamp(-1., 1.).acos();
                bent += usize::from(angle > c.angle);
                let q = Q::default().slerp(q, (c.angle / angle.max(1e-10)).min(1.));
                let turn = |v| p.inv_dir(q.rot(p.dir(v)));
                for &n in &l.subtree {
                    w[n] = M(w[n].0.map(turn), origin + turn(w[n].1 - origin));
                }
            }
        }
        self.count_bent(s, bent);
    }
    fn count_bent(&self, s: &State, bent: usize) {
        if bent > 0 {
            let mut held = self
                .bend_capped
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let n = held.entry(s.step).or_default();
            *n = (*n).max(bent);
        }
    }
    /// Turns the chain bones of `pose` by the spring state: (bones turned, links skipped for a
    /// non-finite state, which keep their animated pose). Links held at MaxBendDeg count in `guards`.
    pub fn apply_to_local_pose(&self, s: &State, m: &Model, pose: &mut [Tr]) -> (usize, usize) {
        let mut w = m.world(pose);
        let mut shifts = s.u.iter();
        let mut modified = std::collections::BTreeSet::new();
        let (mut nonfinite, mut bent) = (0, 0);
        for c in &self.chains {
            for (i, l) in c.links.iter().enumerate() {
                let origin = w[l.id].1;
                let axis = if let Some(next) = c.links.get(i + 1) {
                    w[next.id].1 - origin
                } else {
                    w[l.id].dir(V::Y).unit() * c.leaf
                };
                let u = *shifts.next().unwrap();
                if axis.len() < 1e-8 || u.len() < 1e-12 {
                    continue;
                }
                let tip = axis + u;
                if !tip.len().is_finite() || !axis.len().is_finite() {
                    nonfinite += 1;
                    continue;
                }
                if tip.len() < 1e-10 {
                    continue;
                }
                let q = Q::arc(axis, tip);
                let angle = 2. * q.1.clamp(-1., 1.).acos();
                bent += usize::from(angle > c.angle);
                let q = Q::default().slerp(q, (c.angle / angle.max(1e-10)).min(1.));
                let parent_q = m.parent[l.id].map_or(Q::default(), |pi| w[pi].decomp().q);
                pose[l.id].q = (parent_q.inv() * q * parent_q * pose[l.id].q).unit();
                modified.insert(l.id);
                let turn_w = |v| q.rot(v);
                for &n in &l.subtree {
                    w[n] = M(w[n].0.map(turn_w), origin + turn_w(w[n].1 - origin));
                }
            }
        }
        self.count_bent(s, bent);
        (modified.len(), nonfinite)
    }
    pub fn cloth(&self, s: &State, mid: usize, w: &World, p: M, verts: &mut [V]) -> bool {
        let Some(c) = &self.cloth else { return false };
        let mask = &c.masks[mid];
        if mask.is_empty() {
            return false;
        }
        let hips = p.mul(w[c.ids[0]]);
        let belt = hips.pt(c.belt).1;
        for (v, k) in verts.iter_mut().zip(mask) {
            let [k, l, r] = k.map(f64::from);
            let mut rel = *v - hips.1;
            let (sa, ca) = (s.twist * k).sin_cos();
            rel = V(rel.0 * ca + rel.2 * sa, rel.1, -rel.0 * sa + rel.2 * ca);
            let mut lag = s.skirt * k;
            let side = 1.
                + 0.5
                    * V(rel.0, 0., rel.2)
                        .unit()
                        .dot(V(s.skirt.0, 0., s.skirt.2).unit());
            lag.0 *= side;
            lag.2 *= side;
            let hang = (belt - v.1).max(0.05);
            lag.1 += hang - (hang * hang - lag.0 * lag.0 - lag.2 * lag.2).max(0.).sqrt();
            *v = hips.1 + rel + lag + s.sleeves[0] * l + s.sleeves[1] * r;
        }
        true
    }
    fn discover_cloth_bones(&self, m: &Model, spec: &J) -> R<(Vec<usize>, Vec<usize>, Vec<usize>)> {
        let Some(c) = &self.cloth else {
            return Ok((vec![], vec![], vec![]));
        };
        let explicit = |k: &str| -> R<Option<Vec<usize>>> {
            if spec[k] == J::Null {
                return Ok(None);
            }
            let mut ids = Vec::new();
            for item in spec[k].items()? {
                ids.push(m.id(item.s()?)?);
            }
            Ok(Some(ids))
        };
        let mut spring_used = std::collections::BTreeSet::new();
        for ch in &self.chains {
            for l in &ch.links {
                spring_used.insert(l.id);
            }
        }
        let mut skirt = explicit("skirt_bones")?;
        let mut sl = explicit("sleeve_l_bones")?;
        let mut sr = explicit("sleeve_r_bones")?;
        if skirt.is_none() || sl.is_none() || sr.is_none() {
            let mut auto_skirt = Vec::new();
            let mut auto_sl = Vec::new();
            let mut auto_sr = Vec::new();
            let core_names = [
                "hips",
                "pelvis",
                "spine",
                "chest",
                "neck",
                "head",
                "thigh",
                "shin",
                "calf",
                "foot",
                "toe",
                "upper_arm",
                "forearm",
                "hand",
            ];
            let mut weighted = std::collections::BTreeSet::new();
            for (mesh, mask) in m.meshes.iter().zip(&c.masks) {
                if mask.is_empty() {
                    continue;
                }
                for &(b, _) in &mesh.binds {
                    weighted.insert(b);
                }
            }
            for &b in &weighted {
                if spring_used.contains(&b) {
                    continue;
                }
                let low = m.names[b].to_ascii_lowercase();
                if core_names.iter().any(|k| low.contains(k)) && !low.contains("support") {
                    continue;
                }
                let is_cloth_name = ["skirt", "cape", "coat", "dress", "cloth", "hem", "sleeve"]
                    .iter()
                    .any(|k| low.contains(k));
                if !is_cloth_name {
                    continue;
                }
                if low.contains("sleeve") {
                    match crate::model::side(&m.names[b]) {
                        Some(true) => auto_sl.push(b),
                        Some(false) => auto_sr.push(b),
                        None => auto_skirt.push(b),
                    }
                } else {
                    auto_skirt.push(b);
                }
            }
            if skirt.is_none() {
                skirt = Some(auto_skirt);
            }
            if sl.is_none() {
                sl = Some(auto_sl);
            }
            if sr.is_none() {
                sr = Some(auto_sr);
            }
        }
        Ok((
            skirt.unwrap_or_default(),
            sl.unwrap_or_default(),
            sr.unwrap_or_default(),
        ))
    }
    fn bake_cloth_to_local_pose(
        &self,
        s: &State,
        m: &Model,
        pose: &mut [Tr],
        skirt_bones: &[usize],
        sleeve_l: &[usize],
        sleeve_r: &[usize],
    ) -> (usize, usize) {
        if self.cloth.is_none() {
            return (0, 0);
        }
        // (bones turned, turns held at 45 deg)
        let mut clamped = 0;
        let mut clamp_turn = |m: &Model, pose: &mut [Tr], bone: usize, q: Q| {
            let mut q = q.unit();
            let ang = 2.0 * q.1.clamp(-1.0, 1.0).acos();
            let max_rad = 45.0_f64.to_radians();
            if ang > max_rad && ang > 1e-8 {
                clamped += 1;
                q = Q::default().slerp(q, max_rad / ang);
            }
            let w = m.world(pose);
            crate::kinematics::turn(m, pose, &w, bone, q);
        };
        let mut modified = std::collections::BTreeSet::new();
        if !skirt_bones.is_empty() && (s.skirt.len() > 1e-6 || s.twist.abs() > 1e-6) {
            let down = V(0.0, -0.5, 0.0);
            let q_sway = Q::arc(down, down + s.skirt);
            let q_tw = crate::kinematics::axis(V::Y, s.twist.to_degrees());
            let q_sk = (q_tw * q_sway).unit();
            for &b in skirt_bones {
                clamp_turn(m, pose, b, q_sk);
                modified.insert(b);
            }
        }
        for (bones, vec) in [(sleeve_l, s.sleeves[0]), (sleeve_r, s.sleeves[1])] {
            if !bones.is_empty() && vec.len() > 1e-6 {
                let w = m.world(pose);
                for &b in bones {
                    let dir = w[b].dir(V::Y).unit() * 0.25;
                    let q_sl = Q::arc(dir, dir + vec);
                    clamp_turn(m, pose, b, q_sl);
                    modified.insert(b);
                }
            }
        }
        (modified.len(), clamped)
    }
}

fn sample_pose_slice(poses: &[Vec<Tr>], t: f64, fps: f64) -> Vec<Tr> {
    let n = poses.len();
    if n == 0 {
        return vec![];
    }
    let u = (t * fps).clamp(0.0, (n - 1) as f64);
    let lo = u.floor() as usize;
    let hi = (lo + 1).min(n - 1);
    let f = u - lo as f64;
    if f <= 1e-12 || lo == hi {
        return poses[lo].clone();
    }
    poses[lo]
        .iter()
        .zip(&poses[hi])
        .map(|(a, b)| Tr {
            t: a.t.lerp(b.t, f),
            q: a.q.slerp(b.q, f),
            s: a.s.lerp(b.s, f),
        })
        .collect()
}

pub fn bake_clip(m: &Model, poses: &mut [Vec<Tr>], fps: f64, spec: &J) -> R<(J, Vec<String>)> {
    let mut physics = Physics::new(spec, m)?;
    let (skirt_bones, sleeve_l, sleeve_r) = physics.discover_cloth_bones(m, spec)?;
    let mut warnings = Vec::new();
    if physics.cloth.is_some()
        && skirt_bones.is_empty()
        && sleeve_l.is_empty()
        && sleeve_r.is_empty()
    {
        warnings.push(
            "bake_physics: cloth_sway active but no skirt/sleeve secondary bones found; pass skirt_bones or sleeve_l_bones/sleeve_r_bones to bake cloth".to_string(),
        );
    }
    if !physics.active() {
        return fail("bake_physics requires spring_chains or cloth_sway");
    }

    let warmup_s = opt(spec, "warmup_s", 0.0, 0.0)?;
    if warmup_s > 0.0 && !poses.is_empty() {
        let w0 = m.world(&poses[0]);
        let warm_ticks = (warmup_s * 120.0).round() as usize;
        for k in 0..warm_ticks {
            physics.advance(
                -(warm_ticks.saturating_sub(k) as f64) * DT,
                &w0,
                M([V(1.0, 0.0, 0.0), V::Y, V(0.0, 0.0, 1.0)], V::default()),
            );
        }
    }

    let ident = M([V(1.0, 0.0, 0.0), V::Y, V(0.0, 0.0, 1.0)], V::default());
    let input_poses = poses.to_vec();
    let mut tick = 0usize;
    let mut spring_bones_set = std::collections::BTreeSet::new();
    let mut cloth_bones_set = std::collections::BTreeSet::new();
    for ch in &physics.chains {
        for l in &ch.links {
            spring_bones_set.insert(l.id);
        }
    }
    for &b in skirt_bones.iter().chain(&sleeve_l).chain(&sleeve_r) {
        cloth_bones_set.insert(b);
    }

    let (mut posed, mut nonfinite, mut clamped, mut reset_frames) = (0, 0, 0, vec![]);
    for (f, pose) in poses.iter_mut().enumerate() {
        let t = f as f64 / fps;
        let last = (t * 120.0 + 1e-10).floor() as usize;
        let resets = physics.guards.reset_steps;
        while tick <= last {
            let time = tick as f64 * DT;
            let driven = sample_pose_slice(&input_poses, time, fps);
            let world = m.world(&driven);
            physics.advance(time, &world, ident);
            tick += 1;
        }
        if physics.guards.reset_steps > resets {
            reset_frames.push(f);
        }
        let state = physics.snapshot();
        let (turned, skipped) = physics.apply_to_local_pose(&state, m, pose);
        let (cloth_turned, held) =
            physics.bake_cloth_to_local_pose(&state, m, pose, &skirt_bones, &sleeve_l, &sleeve_r);
        posed += turned + cloth_turned;
        nonfinite += skipped;
        clamped += held;
    }
    if nonfinite > 0 {
        warnings.push(format!(
            "bake_physics: {nonfinite} chain bone frames had a non-finite spring state and kept their animated pose"
        ));
    }
    if !reset_frames.is_empty() {
        warnings.push(format!(
            "bake_physics: an anchor jumped more than 3 m within one 120 Hz step on frames {}, so its springs restarted at rest there (a cut or teleport in the clip); bake each side of the cut separately",
            crate::gate::merge_frames(&reset_frames)
        ));
    }
    let mut guards = physics.guards();
    guards["nonfinite_bone_frames"] = num(nonfinite);
    guards["cloth_clamped_bone_frames"] = num(clamped);
    Ok((
        obj([
            ("spring_bones", num(spring_bones_set.len())),
            ("cloth_bones", num(cloth_bones_set.len())),
            ("ticks_120hz", num(tick)),
            ("warmup_s", J::Num(warmup_s)),
            ("stable", J::Bool(nonfinite == 0)),
            ("posed_bone_frames", num(posed)),
            ("guards", guards),
        ]),
        warnings,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn impulse_lags_and_oscillates() {
        let mut s = Spring::default();
        s.drive(V::default(), V::Y, 2., 0.12, 1.);
        assert!(s.u.1 < 0.);
        let mut overshot = false;
        for _ in 0..600 {
            s.drive(V::default(), V::default(), 2., 0.12, 1.);
            overshot |= s.u.1 > 0.;
        }
        assert!(overshot && s.u.len() < 0.001);
    }
}
