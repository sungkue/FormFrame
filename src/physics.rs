use crate::{
    R, fail,
    json::*,
    math::*,
    model::{Model, World},
};
use std::{
    collections::BTreeMap,
    f64::consts::TAU,
    sync::{
        Arc, Mutex, OnceLock, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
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
    // Warm-up runs before t=0. Wrap signed lattice indices and keep the
    // interpolation fraction in [0, 1) on both sides of every cell boundary.
    let cell = t.floor();
    let x = cell as i64 as u32;
    let f = t - cell;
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
pub(crate) mod drape;
mod nedo;
use nedo::Cloth;
#[derive(Default, Clone, Debug)]
pub struct State {
    u: Vec<V>,
    cloth: Option<Arc<[V]>>,
    sheet: Option<Arc<drape::Posed>>,
    /// the `advance` call this state is the result of (0: none yet)
    step: usize,
}
pub struct Physics {
    cache_bytes: usize,
    playback: Option<Playback>,
    driver: Vec<u64>,
    pub(crate) coupled_air: Option<crate::ext::AirFlowFn>,
    chains: Vec<Chain>,
    cloth: Option<Cloth>,
    sheet: Option<drape::Sheet>,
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
}
/// 120 Hz steps on which a guard overrode the spring math.
#[derive(Clone, Copy, Default)]
struct Guards {
    /// a spring sat at its displacement cap (chain link leaf x (1.8 + 0.4 per link))
    capped_steps: usize,
    /// an anchor moved faster than the 18 m/s the springs are driven by
    speed_capped_steps: usize,
    /// an anchor jumped more than 3 m in one step (a cut or teleport), so its springs restarted at rest
    reset_steps: usize,
}
// Each immutable slot contains a complete solver checkpoint after its tick.
// A revision shares the exact prefix, then starts a new segment at the first
// changed input. Per-tick OnceLock lets simultaneous cameras share the solve.
struct Checkpoint {
    driver: Box<[u64]>,
    anchors: Box<[(Option<V>, V)]>,
    springs: Box<[Spring]>,
    u: Box<[V]>,
    step: usize,
    guards: Guards,
}
struct Segment {
    id: u64,
    slots: Box<[OnceLock<Checkpoint>]>,
}
struct Playback {
    segment: Arc<Segment>,
    index: usize,
}
static SEGMENTS: crate::bake_cache::BakeCache<Vec<u64>, Segment> =
    crate::bake_cache::BakeCache::new();

impl Physics {
    fn checkpoint(&self) -> Checkpoint {
        Checkpoint {
            driver: self.driver.as_slice().into(),
            anchors: self.chains.iter().map(|c| (c.prev, c.v)).collect(),
            springs: self
                .chains
                .iter()
                .flat_map(|c| c.links.iter().map(|l| l.spring))
                .collect(),
            u: self.state.u.as_slice().into(),
            step: self.state.step,
            guards: self.guards,
        }
    }
    fn restore(&mut self, step: &Checkpoint) {
        let mut springs = step.springs.iter();
        for (chain, &(prev, v)) in self.chains.iter_mut().zip(step.anchors.iter()) {
            chain.prev = prev;
            chain.v = v;
            for link in &mut chain.links {
                link.spring = *springs.next().unwrap();
            }
        }
        self.state.u.clear();
        self.state.u.extend_from_slice(&step.u);
        self.state.step = step.step;
        self.steps = step.step;
        self.guards = step.guards;
    }

    fn segment(&self, previous: Option<&Playback>) -> R<Option<Playback>> {
        // A parent ID and slot identify the complete input history, even when
        // the parent was evicted. Do not keep a parent alive via its children.
        let mut key = Vec::new();
        if let Some(prev) = previous {
            key.extend([prev.segment.id, prev.index as u64]);
        } else {
            key.extend([0, self.chains.len() as u64]);
            for c in &self.chains {
                key.extend([c.links.len() as u64, c.seed as u64]);
                key.extend(
                    [
                        c.hz,
                        c.zeta,
                        c.inertia,
                        c.drag,
                        c.wind_drag,
                        c.leaf,
                        c.amp,
                        c.rate,
                    ]
                    .map(f64::to_bits),
                );
            }
        }
        key.extend_from_slice(&self.driver);
        let links: usize = self.chains.iter().map(|c| c.links.len()).sum();
        let slot_bytes = size_of::<OnceLock<Checkpoint>>()
            + self.driver.len() * 8
            + self.chains.len() * size_of::<(Option<V>, V)>()
            + links * (size_of::<Spring>() + size_of::<V>());
        // Reserve all slots up front. Bound by a share of the total and 2 s.
        let count =
            (self.cache_bytes.saturating_sub(key.capacity() * 8 + 256) / slot_bytes / 8).min(240);
        if count == 0 {
            return Ok(None);
        }
        let (segment, _) = SEGMENTS.get_or_bake(
            key,
            self.cache_bytes,
            || {
                static NEXT: AtomicU64 = AtomicU64::new(1);
                let id = NEXT
                    .try_update(Ordering::Relaxed, Ordering::Relaxed, |x| x.checked_add(1))
                    .map_err(|_| "secondary cache ID exhausted")?;
                Ok(Segment {
                    id,
                    slots: (0..count).map(|_| OnceLock::new()).collect(),
                })
            },
            |key, _| key.capacity() * 8 + count * slot_bytes,
        )?;
        Ok(Some(Playback { segment, index: 0 }))
    }

    fn advance_cached(&mut self, t: f64, w: &World, p: M, wind: V) -> R<()> {
        // Compare actual solver inputs, including the sampled coupled air and
        // post-IK transforms. Pose masks and bend guards are applied per view.
        self.driver.clear();
        self.driver.push(t.to_bits());
        self.driver.extend(wind.a().map(f64::to_bits));
        // Equal world probes can have different model-space displacement limits.
        self.driver
            .extend(p.0.into_iter().flat_map(V::a).map(f64::to_bits));
        for c in &self.chains {
            self.driver
                .extend(p.pt(w[c.anchor].pt(c.probe)).a().map(f64::to_bits));
        }
        let mut path = self.playback.take();
        loop {
            if let Some(cursor) = &mut path
                && let Some(slot) = cursor.segment.slots.get(cursor.index)
            {
                let mut solved = false;
                let step = slot.get_or_init(|| {
                    self.integrate(t, w, p, wind);
                    solved = true;
                    self.checkpoint()
                });
                if step.driver.as_ref() == self.driver.as_slice() {
                    if !solved {
                        self.restore(step);
                    }
                    crate::system::cache_event(if solved {
                        "secondary_miss"
                    } else {
                        "secondary_hit"
                    });
                    cursor.index += 1;
                    self.playback = path;
                    return Ok(());
                }
                crate::system::cache_event("secondary_branch");
            }
            path = self.segment(path.as_ref())?;
            if path.is_none() {
                self.cache_bytes = 0;
                self.integrate(t, w, p, wind);
                return Ok(());
            }
        }
    }
}

impl Physics {
    pub fn new(j: &J, m: &Model) -> R<Self> {
        if j["drape"] != J::Null && j["cloth_sway"] != J::Null {
            return fail(
                "drape and cloth_sway cannot both move one actor: drape is for a loose sheet, cloth_sway for worn clothes",
            );
        }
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
            cache_bytes: crate::system::cache_budget().shared,
            playback: None,
            driver: Vec::new(),
            cloth: if j["cloth_sway"] == J::Null {
                None
            } else {
                Some(Cloth::new(
                    &j["cloth_sway"],
                    m,
                    &rest,
                    crate::assemble::transform(j)?.s,
                )?)
            },
            sheet: if j["drape"] == J::Null {
                None
            } else {
                Some(drape::Sheet::new(&j["drape"], m, &rest)?)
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
        !self.chains.is_empty() || self.cloth.is_some() || self.sheet.is_some()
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
                    (
                        "cloth_backend",
                        if cloth > 0 { st("nedo") } else { J::Null },
                    ),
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
            + self.cloth.as_ref().map_or(0, |c| {
                c.vertices() * size_of::<V>() + 2 * size_of::<usize>()
            })
            + self.sheet.as_ref().map_or(0, drape::Sheet::bytes)
            + self
                .chains
                .iter()
                .map(|c| c.links.len() * std::mem::size_of::<V>())
                .sum::<usize>()
    }
    pub fn advance(&mut self, t: f64, w: &World, p: M, m: &Model) -> R<()> {
        crate::system::check_canceled()?;
        let started = std::time::Instant::now();
        let wind = self
            .coupled_air
            .as_ref()
            .map_or(self.wind, |sample| sample(t, p.1));
        if !self.chains.is_empty() && self.cache_bytes > 0 {
            self.advance_cached(t, w, p, wind)?;
        } else {
            self.integrate(t, w, p, wind);
        }
        // The spring cache has no garment state. Always feed NeDO the complete
        // current skin (including restored chain rotations) and collision body.
        if self.cloth.is_some() {
            let mut posed;
            let world = if self.chains.is_empty() {
                w
            } else {
                posed = w.clone();
                self.pose(&self.state, &mut posed, p);
                &posed
            };
            if let Some(cloth) = &mut self.cloth {
                cloth.advance(m, world, p, wind)?;
            }
        }
        self.sim_s += started.elapsed().as_secs_f64();
        Ok(())
    }
    fn integrate(&mut self, t: f64, w: &World, p: M, wind: V) {
        self.state.u.clear();
        let mut held = Held::default();
        let can_unplace = invertible(p);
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
                    let offset = if can_unplace { p.inv_dir(s.u) } else { s.u };
                    let length = offset.len();
                    if length > max {
                        held.capped = true;
                        s.u = s.u * (max / length);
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
        let g = &mut self.guards;
        g.capped_steps += usize::from(held.capped);
        g.speed_capped_steps += usize::from(held.speed);
        g.reset_steps += usize::from(held.reset);
        self.steps += 1;
        self.state.step = self.steps;
    }
    pub(crate) fn has_springs(&self) -> bool {
        !self.chains.is_empty()
    }
    /// The spring bones alone, without a garment.
    pub(crate) fn springs(&self) -> State {
        self.state.clone()
    }
    pub fn snapshot(&self) -> State {
        State {
            cloth: self.cloth.as_ref().map(Cloth::snapshot),
            ..self.state.clone()
        }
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
                    p.dir(w[l.id].dir(V::Y).unit() * c.leaf)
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
    /// Whether `cloth` can move vertices of mesh `mid`.
    pub fn cloth_moves(&self, mid: usize) -> bool {
        self.sheet.is_some()
            || (self.cloth.as_ref()).is_some_and(|c| c.ranges.get(mid).is_some_and(Option::is_some))
    }
    /// The unit normals of a draped sheet, which its rest pose cannot give.
    pub(crate) fn sheet_normals<'a>(
        &'a self,
        s: &'a State,
        mid: usize,
    ) -> Option<impl Iterator<Item = V> + 'a> {
        Some(self.sheet.as_ref()?.normals(mid, s.sheet.as_deref()?))
    }
    pub fn cloth(&self, s: &State, mid: usize, _w: &World, _p: M, verts: &mut [V]) -> bool {
        if let (Some(sheet), Some(posed)) = (&self.sheet, &s.sheet) {
            sheet.apply(mid, posed, verts);
            return true;
        }
        let Some(c) = &self.cloth else { return false };
        s.cloth
            .as_deref()
            .is_some_and(|offsets| c.apply(mid, offsets, verts))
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
            for (mesh, range) in m.meshes.iter().zip(&c.ranges) {
                if range.is_none() {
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
        let (Some(c), Some(offsets)) = (&self.cloth, &s.cloth) else {
            return (0, 0);
        };
        // A skeletal clip can approximate the mesh motion only on secondary bones.
        let [skirt, left, right] = c.bone_offsets(offsets);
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
        if !skirt_bones.is_empty() && skirt.len() > 1e-6 {
            let down = V(0.0, -0.5, 0.0);
            let q_sk = Q::arc(down, down + skirt);
            for &b in skirt_bones {
                clamp_turn(m, pose, b, q_sk);
                modified.insert(b);
            }
        }
        for (bones, vec) in [(sleeve_l, left), (sleeve_r, right)] {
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
                m,
            )?;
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
            physics.advance(time, &world, ident, m)?;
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
            (
                "cloth_backend",
                if physics.cloth.is_some() {
                    st("nedo")
                } else {
                    J::Null
                },
            ),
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
    fn warmup_sway_is_bounded_and_continuous_at_negative_ticks() {
        for i in -8..=0 {
            let t = i as f64;
            for u in [t - 1e-6, t + 1e-6] {
                let v = noise(u, 0);
                assert!(v.abs() <= 1.);
                assert!((v - noise(t, 0)).abs() < 1e-9);
            }
        }
    }

    fn chain_fixture() -> R<Model> {
        Ok(Model {
            deps: vec![],
            doc: parse(br#"{"materials":[{"name":"silk"}]}"#)?,
            bin: vec![],
            meshes: vec![],
            names: ["hips", "forearm.L", "hand.L", "forearm.R", "hand.R"]
                .map(str::to_string)
                .to_vec(),
            order: (0..5).collect(),
            parent: vec![None, Some(0), Some(1), Some(0), Some(3)],
            rest: vec![
                Tr {
                    t: V(0., 0.4, 0.),
                    ..Tr::default()
                };
                5
            ],
        })
    }

    #[test]
    fn spring_leaf_and_displacement_cap_use_model_units() -> R<()> {
        let m = chain_fixture()?;
        let spec = parse(
            br#"{"spring_chains":[{"bones":["forearm.L"],"leaf_len":0.02,"inertia":2,"max_bend_deg":180}]}"#,
        )?;
        // The first two placements have identical probe paths but different offset limits.
        for s in [V(0.5, 0.5, 0.5), V(2., 0.5, 0.5), V(2., 2., 2.)] {
            let mut solver = Physics::new(&spec, &m)?;
            let mut w = m.world(&m.rest);
            let mut p = Tr {
                s,
                q: Q::from([0., 1., 0., 0.]),
                ..Tr::default()
            }
            .mat();
            solver.advance(0., &w, p, &m)?;
            p.1.0 = 0.09;
            solver.advance(DT, &w, p, &m)?;
            let u = solver.state.u[0];
            assert!((p.inv_dir(u).len() - 0.02 * 1.8).abs() < 1e-12);
            solver.pose(&solver.state, &mut w, p);
            let forearm = p.dir(w[2].1 - w[1].1);
            assert!((forearm.unit() - (p.dir(V::Y * 0.02) + u).unit()).len() < 1e-12);
        }
        Ok(())
    }

    #[test]
    fn secondary_checkpoints_follow_pose_and_air_edits_bit_exactly() -> R<()> {
        let m = chain_fixture()?;
        let spec = parse(
            br#"{"spring_chains":[{"Bones":["forearm.L","hand.L"],"SwayAmp":0.4,"Seed":76123}]}"#,
        )?;
        let run = |kind: usize, cache: bool| -> R<(Vec<String>, Vec<u64>)> {
            let mut solver = Physics::new(&spec, &m)?;
            if !cache {
                solver.cache_bytes = 0;
            }
            solver.coupled_air = Some(Arc::new(move |t, _| {
                V(if kind == 2 && t >= 32. * DT { 3. } else { 0. }, 0., 1.)
            }));
            let mut ids = vec![];
            let mut frames = vec![];
            for f in 0..264 {
                let mut pose = m.rest.clone();
                pose[0].t.0 = if f == 8 { 5. } else { (f as f64 * 0.05).sin() };
                if kind == 1 && f >= 32 {
                    pose[0].t.2 = 0.2;
                }
                let mut world = m.world(&pose);
                let p = Tr::default().mat();
                solver.advance(f as f64 * DT, &world, p, &m)?;
                solver.pose(&solver.state, &mut world, p);
                frames.push(format!(
                    "{:?} {:?} {}",
                    world.nodes,
                    solver.state,
                    solver.guards().dump()
                ));
                ids.push(solver.playback.as_ref().map_or(0, |p| p.segment.id));
            }
            Ok((frames, ids))
        };
        let (base, ids) = run(0, true)?;
        assert_eq!(run(0, false)?.0, base);
        assert_eq!(run(0, true)?.0, base);
        for kind in [1, 2] {
            let (changed, branch) = run(kind, true)?;
            assert_eq!(&changed[..32], &base[..32]);
            assert_ne!(&changed[32..], &base[32..]);
            assert_eq!(changed, run(kind, false)?.0);
            if crate::system::cache_budget().shared >= 4 << 20 {
                assert_ne!(ids[0], 0);
                assert_eq!(ids[31], branch[31]);
                assert_ne!(ids[32], branch[32]);
            }
        }
        Ok(())
    }

    fn panel_fixture() -> R<Model> {
        let panel = |material, z| crate::model::Mesh {
            node: 0,
            material: Some(material),
            double_sided: true,
            verts: vec![
                V(0., 0., z),
                V(0.1, 0., z),
                V(0., 0.1, z),
                V(0.1, 0.1, z),
                V(2., 2., z),
            ],
            triangles: vec![[0, 1, 2], [1, 3, 2], [0, 0, 1]],
            weights: vec![],
            binds: vec![],
            uv: vec![],
            normals: vec![],
            targets: vec![],
            colors: vec![],
            shell_mask: vec![],
            defaults: vec![],
        };
        Ok(Model {
            deps: vec![],
            doc: parse(br#"{"materials":[{"name":"silk"},{"name":"body"}]}"#)?,
            bin: vec![],
            names: vec!["root".to_owned()],
            parent: vec![None],
            order: vec![0],
            rest: vec![Tr::default()],
            meshes: vec![panel(1, -0.5), panel(0, 0.)],
        })
    }

    #[test]
    fn garment_snapshots_skip_body_and_unused_vertices() -> R<()> {
        let m = panel_fixture()?;
        let spec = parse(br#"{"cloth_sway":{"material":"silk"}}"#)?;
        let physics = Physics::new(&spec, &m)?;
        let w = m.world(&m.rest);
        let p = Tr::default().mat();
        let state = State {
            cloth: Some(Arc::from([V::Y; 4])),
            ..State::default()
        };
        let mut verts = m.meshes[1].skin(&w);
        assert!(!physics.cloth(&state, 0, &w, p, &mut verts));
        assert!(physics.cloth(&state, 1, &w, p, &mut verts));
        assert_eq!(
            [0, 1, 2].map(|mid| physics.cloth_moves(mid)),
            [false, true, false]
        );
        assert!(!Physics::new(&J::Null, &m)?.cloth_moves(1));
        assert_eq!(verts[0].1, 1.);
        assert_eq!(verts[4].1, 2.);
        assert!(physics.snapshot_bytes() >= size_of::<State>() + 4 * size_of::<V>());
        Ok(())
    }

    #[test]
    #[ignore = "requires the official NeDO checkpoint and CUDA runtime"]
    fn nedo_moves_free_vertices_and_shares_frozen_frames() -> R<()> {
        let m = panel_fixture()?;
        let spec =
            parse(br#"{"cloth_sway":{"material":"silk","SkirtWindDrag":1},"wind":[0,0,10]}"#)?;
        let mut physics = Physics::new(&spec, &m)?;
        let w = m.world(&m.rest);
        let p = Tr::default().mat();
        physics.advance(0., &w, p, &m)?;
        let first = physics.snapshot().cloth.unwrap();
        assert!(Arc::ptr_eq(&first, &physics.snapshot().cloth.unwrap()));
        let initial = first[0];
        for i in 1..6 {
            physics.advance(i as f64 * DT, &w, p, &m)?;
        }
        let last = physics.snapshot().cloth.unwrap();
        assert!(!Arc::ptr_eq(&first, &last));
        assert_eq!(initial.a(), first[0].a());
        assert!(last[2].len() < 1e-6 && last[3].len() < 1e-6);
        assert!(last[0].len() > 1e-6);
        Ok(())
    }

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
