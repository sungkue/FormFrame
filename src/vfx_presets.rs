//! `vfx_effects`: one line (`kind` + `at`) becomes plain, layered entries of `vfx_particles`,
//! `shake` and (dissolve) the material fields, sized by Froude similarity from a length H:
//! lengths x H, speeds x v, times x T = sqrt(H / g), counts x `amount` only. `expand` runs once
//! before `Scene::load`; the reply carries one row per effect (`result.vfx_effects`).
use crate::{
    R, fail,
    json::*,
    math::V,
    model::{Model, bounds},
    vfx::Clock,
};
use std::{path::Path, sync::Arc};

/// m/s², the g of the Froude scale.
const G: f64 = 9.81;
/// Metres: H when the effect names no actor and no `size_m` (a standing adult).
const DEFAULT_H: f64 = 1.7;
/// K: the air temperature buoyancy is measured against (`ambient_k` default).
const AMBIENT_K: f64 = 293.;
/// Seconds a dissolve's erosion takes from 0 to 1.
const DISSOLVE_S: f64 = 1.5;
/// Sustained kinds emit for this many T when the shot end is unknown or the effect is triggered.
const SUSTAIN_T: f64 = 12.;
const DUST: [f64; 3] = [0.42, 0.37, 0.31];
const ROCK: [f64; 3] = [0.33, 0.30, 0.27];
const SMOKE: [f64; 3] = [0.30, 0.30, 0.32];

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Impact,
    Slam,
    Slash,
    Beam,
    Fire,
    Smoke,
    Explosion,
    Aura,
    DustKick,
    Mist,
    Dissolve,
    Thrown,
}

/// Name, kind and its layers in the order they are written (the `tool preset` description).
const KINDS: [(&str, Kind, &str); 12] = [
    (
        "impact",
        Kind::Impact,
        "hot sparks (flash light), smoke puff, camera kick",
    ),
    (
        "slam",
        Kind::Slam,
        "dust ring (flash light), dust column, grit, rock debris, ground cracks, shock ring, camera kick",
    ),
    (
        "slash",
        Kind::Slash,
        "embers on a 140 deg arc about dir centred on +Z, with trails (flash light), glints, camera kick",
    ),
    (
        "beam",
        Kind::Beam,
        "converging charge, beam bolt (segment light), impact at target, cracks at target",
    ),
    ("fire", Kind::Fire, "flame (emission light), embers, smoke"),
    ("smoke", Kind::Smoke, "lit buoyant smoke"),
    (
        "explosion",
        Kind::Explosion,
        "fireball (flash light), smoke, hot sparks, rock debris, shock ring, camera kick",
    ),
    (
        "aura",
        Kind::Aura,
        "motes from the body surface (emission light), glow wisps",
    ),
    (
        "dust_kick",
        Kind::DustKick,
        "slam dust ring and grit at 0.4 H",
    ),
    ("mist", Kind::Mist, "lit drifting ground mist, prewarmed"),
    (
        "dissolve",
        Kind::Dissolve,
        "erosion 0 -> 1 over erosion_noise with a glowing edge per mesh name, motes from the erosion band (emission light)",
    ),
    (
        "thrown",
        Kind::Thrown,
        "aero sheet flown to target with a trail",
    ),
];

impl Kind {
    fn parse(name: &str, field: &str) -> R<Self> {
        match KINDS.iter().find(|k| k.0 == name) {
            Some(k) => Ok(k.1),
            None => fail(&format!(
                "{field}: unknown kind '{name}'; accepted: {}",
                KINDS.map(|k| k.0).join(", ")
            )),
        }
    }
    /// Kinds that lie on or spray from a surface read `dir` as its normal.
    fn reads_dir(self) -> bool {
        matches!(
            self,
            Kind::Impact | Kind::Slam | Kind::Slash | Kind::Explosion | Kind::DustKick
        )
    }
    fn needs_target(self) -> bool {
        matches!(self, Kind::Beam | Kind::Thrown)
    }
}

/// Request-boundary checks of `vfx_effects` (no model needed; `at.t` may still be a mark name).
pub(crate) fn check(j: &J) -> R<()> {
    for (i, e) in j["vfx_effects"].list()?.iter().enumerate() {
        let path = format!("vfx_effects[{i}]");
        let name = e["kind"].s()?;
        let kind = Kind::parse(name, &format!("{path}.kind"))?;
        let at = &e["at"];
        let has = |k: &str| at[k] != J::Null;
        let placed: Vec<&str> = ["pos", "attach", "trigger"]
            .into_iter()
            .filter(|k| has(k))
            .collect();
        if kind == Kind::Dissolve && !placed.is_empty() {
            return fail(&format!(
                "{path}.at: dissolve takes t and actor only (its material keys are frame-keyed); got {}",
                placed.join(", ")
            ));
        }
        if has("pos") && has("attach") {
            return fail(&format!("{path}.at: give pos or attach, not both"));
        }
        if has("t") && has("trigger") {
            return fail(&format!("{path}.at: give t or trigger, not both"));
        }
        if has("actor") && (has("attach") || has("trigger") || at["pos"].obj().is_ok()) {
            return fail(&format!(
                "{path}.at.actor: attach, trigger and a bound pos name their own actor; actor goes with t alone or a world pos"
            ));
        }
        match (kind.needs_target(), e["target"] != J::Null) {
            (true, false) => {
                return fail(&format!(
                    "{path}.target: kind {name} needs target, [x,y,z] world metres"
                ));
            }
            (false, true) => {
                return fail(&format!(
                    "{path}.target: kind {name} does not read target; read by beam, thrown"
                ));
            }
            _ => {}
        }
        if e["dir"] != J::Null {
            if !kind.reads_dir() {
                return fail(&format!(
                    "{path}.dir: kind {name} does not read dir; read by impact, slam, slash, explosion, dust_kick"
                ));
            }
            if V::from(e["dir"].numbers::<3>()?).len() < 1e-9 {
                return fail(&format!(
                    "{path}.dir: zero vector; expected a nonzero direction"
                ));
            }
        }
    }
    Ok(())
}

/// None when the job has no effect lines (the request stays as it is). Else the job with
/// `vfx_effects` removed and the layers appended (an object `shake` becomes element 0 of an
/// array when kicks are added; `vfx_sort` is set to depth when absent), and the
/// `result.vfx_effects` table.
pub(crate) fn expand(j: &J, load: &dyn Fn(&Path) -> R<Arc<Model>>) -> R<Option<(J, J)>> {
    let effects = j["vfx_effects"].list()?;
    if effects.is_empty() {
        return Ok(None);
    }
    let clock = Clock::from_job(j)?;
    let fps = j["fps"].opt_f(30.)?;
    let end_s = match j["end_frame"] {
        J::Num(f) => Some(clock.world_at(f / fps)),
        _ => None,
    };
    let mut job = j.clone();
    if let J::Obj(m) = &mut job {
        m.remove("vfx_effects");
    }
    let sort = job["vfx_sort"] == J::Null;
    if sort {
        job["vfx_sort"] = st("depth");
    }
    let mut rows = Vec::new();
    let mut printed = Vec::new();
    for (i, e) in effects.iter().enumerate() {
        let path = format!("vfx_effects[{i}]");
        let kind = Kind::parse(e["kind"].s()?, &format!("{path}.kind"))?;
        let (place, who) = Place::parse(&e["at"])?;
        // the actor's model sizes H and names a dissolve's meshes
        let actor = match who {
            Some(a) if e["size_m"] == J::Null || kind == Kind::Dissolve => {
                Some(Actor::of(j, a, load, &format!("{path}.at"))?)
            }
            _ => None,
        };
        let model = actor.as_ref().and_then(|a| a.model.as_ref());
        let (h, size_from) = match (&e["size_m"], who.zip(model)) {
            (&J::Num(h), _) => (h, "size_m".to_owned()),
            (_, Some((a, (m, scale_y)))) => (rest_height(m)? * scale_y, format!("actor{a}")),
            _ => (DEFAULT_H, "default".to_owned()),
        };
        let v = e["speed_mps"].opt_f((G * h).sqrt())?;
        let tt = (h / G).sqrt();
        let window = match (&place.when, end_s) {
            (When::At(t), Some(end)) if end > *t => end - t,
            _ => SUSTAIN_T * tt,
        };
        let mut fx = Fx {
            h,
            v,
            tt,
            place: &place,
            seed: (e["seed"].opt_u(0)? as u32).wrapping_add((i as u32).wrapping_mul(0x85EB_CA6B)),
            amount: e["amount"].opt_f(1.)?,
            color: match &e["color"] {
                J::Null => None,
                c => Some(c.numbers::<3>()?),
            },
            up: match &e["dir"] {
                J::Null => [0., 1., 0.],
                d => V::from(d.numbers::<3>()?).unit().a().map(r),
            },
            target: match &e["target"] {
                J::Null => None,
                t => Some(t.numbers::<3>()?),
            },
            actor: who,
            window,
            out: Frag::default(),
        };
        fx.build(kind);
        let slot = actor.as_ref().map_or(Slot::Shot, |a| a.slot);
        if kind == Kind::Dissolve {
            let names = model.map_or_else(|| vec!["*".to_owned()], |(m, _)| mesh_names(m));
            let t = e["at"]["t"].opt_f(0.)?;
            let f0 = (clock.world_to_actor(t) * fps).round() as usize;
            let f1 = ((clock.world_to_actor(t + DISSOLVE_S) * fps).round() as usize).max(f0 + 1);
            fx.erosion(&names, [f0, f1]);
        }
        let frag = fx.out;
        let first = job["vfx_particles"].list()?.len();
        frag.append(&mut job, slot)?;
        let n = frag.particles.len();
        let kicks = match frag.kicks.len() {
            0 => arr([]),
            k => {
                let end = job["shake"].list()?.len();
                nums((end - k..end).map(|i| i as f64))
            }
        };
        rows.push(arr([
            st(&path),
            e["kind"].clone(),
            J::Num(r4abs(h)),
            st(&size_from),
            J::Num(r4abs(v)),
            if n == 0 {
                arr([])
            } else {
                nums([first as f64, (first + n - 1) as f64])
            },
            kicks,
        ]));
        if e["print"] == J::Bool(true) {
            printed.push((path, frag.fields(slot, sort)));
        }
    }
    let mut table = obj([
        (
            "cols",
            arr([
                "path",
                "kind",
                "size_m",
                "size_from",
                "speed_mps",
                "particles",
                "kicks",
            ]
            .map(st)),
        ),
        ("rows", arr(rows)),
    ]);
    if !printed.is_empty() {
        table["fragment"] = J::Obj(printed.into_iter().collect());
    }
    Ok(Some((job, table)))
}

/// `tool preset vfx_effect <kind>`: the layers at H 1 m, v sqrt(g), at the world origin at t 0
/// (beam and thrown aim at [3,0,0]; dissolve erodes every mesh name, `*`, of actor 0).
pub(crate) fn fragment(kind: &str) -> R<J> {
    let k = Kind::parse(kind, "kind")?;
    let place = Place {
        anchor: nums([0., 0., 0.]),
        when: When::At(0.),
    };
    let tt = (1. / G).sqrt();
    let mut fx = Fx {
        h: 1.,
        v: G.sqrt(),
        tt,
        place: &place,
        seed: 0,
        amount: 1.,
        color: None,
        up: [0., 1., 0.],
        target: k.needs_target().then_some([3., 0., 0.]),
        actor: (k == Kind::Dissolve).then_some(0),
        window: SUSTAIN_T * tt,
        out: Frag::default(),
    };
    fx.build(k);
    if k == Kind::Dissolve {
        fx.erosion(&["*".to_owned()], [0, (DISSOLVE_S * 30.).round() as usize]);
    }
    let description = KINDS.iter().find(|e| e.1 == k).map_or("", |e| e.2);
    Ok(obj([
        ("description", st(description)),
        ("fields", fx.out.fields(Slot::Shot, true)),
    ]))
}

/// Where and when an effect fires, after the request boundary resolved marks and binds.
struct Place {
    /// `[x,y,z]` world, an attach object (actor, bone, offset, space), or Null: the trigger's
    /// event point.
    anchor: J,
    when: When,
}
enum When {
    /// World seconds.
    At(f64),
    Trigger(J),
}
impl Place {
    /// The place `at` gives and the actor it names (None: a world point without `actor`).
    fn parse(at: &J) -> R<(Self, Option<usize>)> {
        let bound = |v: &J| -> R<Option<usize>> {
            match v {
                J::Obj(_) => Ok(Some(v["actor"].opt_u(0)?)),
                _ => Ok(None),
            }
        };
        let named = match &at["actor"] {
            J::Null => None,
            a => Some(a.u()?),
        };
        let anchor = if at["pos"] != J::Null {
            at["pos"].clone()
        } else {
            at["attach"].clone()
        };
        if at["trigger"] != J::Null {
            let who = match bound(&anchor)? {
                Some(a) => a,
                None => at["trigger"]["actor"].opt_u(0)?,
            };
            let when = When::Trigger(at["trigger"].clone());
            return Ok((Self { anchor, when }, Some(who)));
        }
        // t alone: the actor's placement origin
        let anchor = match anchor {
            J::Null => obj([("actor", num(named.unwrap_or(0)))]),
            a => a,
        };
        let who = bound(&anchor)?.or(named);
        let when = When::At(at["t"].opt_f(0.)?);
        Ok((Self { anchor, when }, who))
    }
}

/// Where an actor's own material keys go: the shot's model is actor 0 when present (its keys
/// are the shot's `material_keys`), then `actors[k]`.
#[derive(Clone, Copy)]
enum Slot {
    Shot,
    Actor(usize),
}
impl Slot {
    fn keys_path(self) -> String {
        match self {
            Slot::Shot => "material_keys".to_owned(),
            Slot::Actor(k) => format!("actors[{k}].material_keys"),
        }
    }
}

/// The actor an effect names: its key slot, and its model with the y scale (None for an actor
/// without a model path, such as a mesh_sequence).
struct Actor {
    slot: Slot,
    model: Option<(Arc<Model>, f64)>,
}
impl Actor {
    fn of(j: &J, a: usize, load: &dyn Fn(&Path) -> R<Arc<Model>>, field: &str) -> R<Self> {
        let shot = j["model"] != J::Null || j["mesh_sequence"] != J::Null;
        let actors = j["actors"].list()?;
        let (slot, spec) = if shot && a == 0 {
            (Slot::Shot, j)
        } else {
            let k = a - usize::from(shot);
            match actors.get(k) {
                Some(s) => (Slot::Actor(k), s),
                None => {
                    return fail(&format!(
                        "{field}: actor {a} is not an actor; the shot has {}",
                        actors.len() + usize::from(shot)
                    ));
                }
            }
        };
        let model = match spec["model"].s() {
            Ok(p) => {
                let scale_y = match &spec["scale"] {
                    J::Null => 1.,
                    s => s.numbers::<3>()?[1],
                };
                Some((load(Path::new(p))?, scale_y))
            }
            Err(_) => None,
        };
        Ok(Self { slot, model })
    }
}

/// Rest-pose height in model units: skinned meshes, else the joints (as `inspect` reports it).
fn rest_height(m: &Model) -> R<f64> {
    let world = m.world(&m.rest);
    let points: Vec<Vec<V>> = m.meshes.iter().map(|x| x.skin(&world)).collect();
    let (lo, hi) = if points.is_empty() {
        bounds(&[world.iter().map(|w| w.1).collect()])?
    } else {
        bounds(&points)?
    };
    Ok(hi.1 - lo.1)
}

/// Distinct non-empty mesh node names: the `match` patterns that keep a dissolve on one actor.
fn mesh_names(m: &Model) -> Vec<String> {
    let mut names: Vec<String> = m
        .meshes
        .iter()
        .map(|x| m.names[x.node].clone())
        .filter(|n| !n.is_empty())
        .collect();
    names.sort();
    names.dedup();
    if names.is_empty() {
        names.push("*".to_owned());
    }
    names
}

/// The entries one effect writes, in order.
#[derive(Default)]
struct Frag {
    particles: Vec<J>,
    kicks: Vec<J>,
    overrides: Vec<J>,
    keys: Vec<J>,
}
impl Frag {
    /// The entries keyed by the request path they are appended to (the `print` fragment).
    fn fields(&self, slot: Slot, sort: bool) -> J {
        let mut out = obj([]);
        for (k, v) in [
            ("vfx_particles".to_owned(), &self.particles),
            ("shake".to_owned(), &self.kicks),
            ("material_overrides".to_owned(), &self.overrides),
            (slot.keys_path(), &self.keys),
        ] {
            if !v.is_empty() {
                out[k.as_str()] = arr(v.iter().cloned());
            }
        }
        if sort {
            out["vfx_sort"] = st("depth");
        }
        out
    }
    fn append(&self, job: &mut J, slot: Slot) -> R<()> {
        // an object shake stays an object unless kicks join it (then it is element 0)
        if !self.kicks.is_empty() && job["shake"].obj().is_ok() {
            let old = job["shake"].clone();
            job["shake"] = arr([old]);
        }
        for (field, items) in [
            ("vfx_particles", &self.particles),
            ("shake", &self.kicks),
            ("material_overrides", &self.overrides),
        ] {
            for e in items {
                job[field].push(e.clone())?;
            }
        }
        if self.keys.is_empty() {
            return Ok(());
        }
        let dst = match slot {
            Slot::Shot => &mut job["material_keys"],
            Slot::Actor(k) => match &mut job["actors"] {
                J::Arr(a) => &mut a[k]["material_keys"],
                _ => return fail("actors: expected array"),
            },
        };
        for e in &self.keys {
            dst.push(e.clone())?;
        }
        Ok(())
    }
}

/// One effect being laid out: the Froude scale, where it is, the request knobs and the output.
struct Fx<'a> {
    /// H in m, v in m/s, T in s.
    h: f64,
    v: f64,
    tt: f64,
    place: &'a Place,
    seed: u32,
    amount: f64,
    color: Option<[f64; 3]>,
    /// Unit up axis of surface kinds (`dir`).
    up: [f64; 3],
    target: Option<[f64; 3]>,
    /// The actor `at` names: body-surface spawns.
    actor: Option<usize>,
    /// Seconds sustained kinds emit.
    window: f64,
    out: Frag,
}

/// Four significant digits: shape numbers (sizes, speeds, rates) read short in the fragment.
fn r(x: f64) -> f64 {
    if x == 0. || !x.is_finite() {
        return x;
    }
    let e = 3 - x.abs().log10().floor() as i32;
    if e >= 0 {
        let p = 10f64.powi(e);
        (x * p).round() / p
    } else {
        let p = 10f64.powi(-e);
        (x / p).round() * p
    }
}
fn n(x: f64) -> J {
    J::Num(r(x))
}
/// 0.1 mm / 0.1 ms: report numbers and shifted instants.
fn r4abs(x: f64) -> f64 {
    (x * 1e4).round() / 1e4
}
fn pair(a: [f64; 3], b: [f64; 3]) -> J {
    arr([nums(a.map(r)), nums(b.map(r))])
}
fn sphere(radius: J) -> J {
    obj([("shape", st("sphere")), ("radius", radius)])
}
fn disc(radius: J) -> J {
    obj([("shape", st("disc")), ("radius", radius)])
}

impl Fx<'_> {
    fn l(&self, x: f64) -> J {
        n(x * self.h)
    }
    fn sp(&self, x: f64) -> J {
        n(x * self.v)
    }
    fn tm(&self, x: f64) -> J {
        n(x * self.tt)
    }
    /// 1/s: a rate of `x` per T.
    fn per_t(&self, x: f64) -> J {
        n(x / self.tt)
    }
    fn count(&self, c: f64) -> J {
        num((c * self.amount).round().max(1.) as usize)
    }
    /// Count of a sustained layer: `per_t` particles per T over the window.
    fn rate(&self, per_t: f64) -> J {
        self.count(per_t * self.window / self.tt)
    }
    fn dir(&self) -> J {
        nums(self.up)
    }
    fn turbulence(&self, strength: f64, scale_h: f64, drift_per_t: f64) -> J {
        obj([
            ("strength", J::Num(strength)),
            ("scale", self.l(scale_h)),
            ("speed", self.per_t(drift_per_t)),
        ])
    }
    /// Energy colours (sparks, embers, beams): the request colour fading to a third, else `a` -> `b`.
    fn tint(&self, a: [f64; 3], b: [f64; 3]) -> J {
        match self.color {
            Some(c) => pair(c, c.map(|x| x * 0.35)),
            None => pair(a, b),
        }
    }
    /// Light colour: the request colour scaled to max channel 1, else `c`.
    fn glow(&self, c: [f64; 3]) -> J {
        let c = self.color.unwrap_or(c);
        let m = c[0].max(c[1]).max(c[2]).max(1e-6);
        nums(c.map(|x| r(x / m)))
    }
    fn flash(&self, intensity: f64, range_h: f64, decay_s: f64, c: [f64; 3]) -> J {
        obj([
            ("follow", st("flash")),
            ("intensity", J::Num(intensity)),
            ("range", self.l(range_h)),
            ("decay_s", n(decay_s)),
            ("color", self.glow(c)),
        ])
    }
    /// Light at the alive particles' emission centroid; colour from them unless the request has one.
    fn emission_light(&self, intensity: f64, range_h: f64) -> J {
        let mut l = obj([
            ("follow", st("emission")),
            ("intensity", J::Num(intensity)),
            ("range", self.l(range_h)),
        ]);
        if self.color.is_some() {
            l["color"] = self.glow([1.; 3]);
        }
        l
    }
    /// Hot layer: blackbody `temp` K over life with Boussinesq `buoyancy`. A request colour
    /// replaces the blackbody: it glows additively and the buoyant acceleration at the mean
    /// temperature becomes gravity.
    fn hot(&self, e: &mut J, temp: [f64; 2], buoyancy: f64) {
        match self.color {
            None => {
                e["temperature"] = nums(temp);
                if buoyancy > 0. {
                    e["buoyancy"] = J::Num(buoyancy);
                }
            }
            Some(c) => {
                e["color"] = pair(c, c.map(|x| x * 0.3));
                e["blend"] = st("add");
                if let J::Obj(m) = e {
                    m.remove("occlusion");
                }
                if buoyancy > 0. {
                    let mean = 0.5 * (temp[0] + temp[1]);
                    e["gravity"] = n(buoyancy * G * (1. - AMBIENT_K / mean));
                }
            }
        }
    }
    fn next_seed(&self) -> usize {
        let k = (self.out.particles.len() + self.out.kicks.len()) as u32;
        self.seed.wrapping_add(k.wrapping_mul(0x9E37_79B9)) as usize
    }
    fn add(&mut self, e: J, delay: f64, span: f64) {
        let anchor = self.place.anchor.clone();
        self.add_at(e, delay, span, anchor);
    }
    /// Appends emitter `e` at `anchor`, starting `delay` s after the effect's time (lost under a
    /// trigger: bursts start at the event) and emitting for `span` s.
    fn add_at(&mut self, mut e: J, delay: f64, span: f64, anchor: J) {
        match anchor {
            a @ J::Arr(_) => e["pos"] = a,
            a @ J::Obj(_) => {
                e["attach"] = a;
                // the layers' up is world up whatever the bone's axes
                e["dir_space"] = st("world");
            }
            _ => {}
        }
        match &self.place.when {
            When::At(t) => {
                let start = if delay == 0. { *t } else { r4abs(t + delay) };
                let t0 = start.max(0.);
                e["t0"] = J::Num(t0);
                if span > 0. {
                    e["t1"] = J::Num(r4abs(start + span).max(t0));
                }
            }
            When::Trigger(trig) => {
                e["trigger"] = trig.clone();
                if span > 0. {
                    e["t1"] = J::Num(r4abs(span));
                }
            }
        }
        e["seed"] = num(self.next_seed());
        self.out.particles.push(e);
    }
    /// Spring camera kick: `rot_deg` peak rotation, `amp_h` x H peak eye offset.
    fn kick(&mut self, rot_deg: f64, amp_h: f64, freq_hz: f64, decay_s: f64) {
        let mut k = obj([
            ("curve", st("spring")),
            ("rot_deg", n(rot_deg)),
            ("amplitude", self.l(amp_h)),
            ("freq_hz", J::Num(freq_hz)),
            ("decay_s", n(decay_s)),
        ]);
        match &self.place.when {
            When::At(t) => k["t"] = J::Num(*t),
            When::Trigger(trig) => k["trigger"] = trig.clone(),
        }
        k["seed"] = num(self.next_seed());
        self.out.kicks.push(k);
    }

    fn build(&mut self, kind: Kind) {
        let here = self.place.anchor.clone();
        match kind {
            Kind::Impact => self.impact(here),
            Kind::Slam => {
                self.dust_ring(true);
                let column = obj([
                    ("kind", st("smoke")),
                    ("shading", st("lit")),
                    ("intensity", J::Num(1.)),
                    ("color", pair(DUST, [0.4, 0.36, 0.31])),
                    ("opacity", J::Num(0.45)),
                    ("spawn", disc(self.l(0.2))),
                    ("dir", self.dir()),
                    ("spread_deg", J::Num(25.)),
                    ("speed", self.sp(0.6)),
                    ("drag", self.per_t(1.)),
                    ("size", arr([self.l(0.1), self.l(0.4)])),
                    ("size_jitter", J::Num(0.4)),
                    ("life_s", self.tm(5.)),
                    ("life_jitter", J::Num(0.3)),
                    ("roll", J::Bool(true)),
                    ("count", self.count(16.)),
                ]);
                self.add(column, 0., 0.);
                self.grit();
                self.debris(0.8, 40., 14.);
                self.cracks(0.6, here);
                let ring = pair([0.6, 0.55, 0.48], [0.6, 0.55, 0.48]);
                self.shock_ring(2.2, 2., ring, 0.3, false);
                self.kick(0.6 * (self.h / DEFAULT_H).sqrt(), 0.01, 12., 0.15);
            }
            Kind::Slash => {
                let arc = obj([
                    ("shape", st("arc")),
                    ("radius", self.l(0.55)),
                    // 140 deg about the axis, centred on local +Z (glTF front with dir +Y)
                    ("angle_deg", nums([-160., -20.])),
                    ("normal", self.dir()),
                ]);
                let mut embers = obj([
                    ("kind", st("embers")),
                    ("spawn", arc.clone()),
                    ("dir", self.dir()),
                    ("velocity", st("tangent")),
                    ("spread_deg", J::Num(6.)),
                    ("speed", self.sp(1.2)),
                    ("drag", self.per_t(2.)),
                    ("color", self.tint([1., 0.92, 0.7], [1., 0.45, 0.12])),
                    ("size", arr([self.l(0.012), self.l(0.004)])),
                    ("life_s", self.tm(0.6)),
                    ("life_jitter", J::Num(0.3)),
                    (
                        "trail",
                        obj([("length_s", self.tm(0.25)), ("width_m", self.l(0.02))]),
                    ),
                    ("count", self.count(40.)),
                ]);
                embers["light"] = self.flash(1.5, 1.5, 0.1 * self.tt, [1., 0.9, 0.7]);
                self.add(embers, 0., 0.12 * self.tt);
                let glints = obj([
                    ("kind", st("sparks")),
                    ("spawn", arc),
                    ("dir", self.dir()),
                    ("velocity", st("radial")),
                    ("spread_deg", J::Num(30.)),
                    ("speed", J::Num(6.)),
                    ("speed_jitter", nums([0.5, 1.])),
                    ("gravity", J::Num(-G)),
                    ("tail_fade", J::Num(0.8)),
                    ("color", self.tint([1., 0.95, 0.85], [1., 0.6, 0.25])),
                    ("life_s", J::Num(0.3)),
                    ("life_jitter", J::Num(0.3)),
                    ("count", self.count(16.)),
                ]);
                self.add(glints, 0., 0.12 * self.tt);
                self.kick(0.15, 0.002, 14., 0.12);
            }
            Kind::Beam => {
                let target = nums(self.target.unwrap_or_default());
                let charge = obj([
                    ("kind", st("embers")),
                    (
                        "spawn",
                        obj([
                            ("shape", st("sphere")),
                            ("radius", self.l(0.3)),
                            ("surface", J::Bool(true)),
                        ]),
                    ),
                    ("velocity", st("radial")),
                    ("speed", self.sp(-0.86)),
                    ("color", self.tint([0.7, 0.92, 1.], [0.25, 0.6, 1.])),
                    ("size", arr([self.l(0.015), self.l(0.005)])),
                    ("life_s", self.tm(0.35)),
                    ("count", self.count(40.)),
                ]);
                self.add(charge, -0.35 * self.tt, 0.35 * self.tt);
                let mut beam = obj([
                    ("kind", st("bolt")),
                    ("target", target.clone()),
                    ("beam_core", J::Num(0.25)),
                    ("scroll_hz", J::Num(6.)),
                    ("segments", J::Num(64.)),
                    ("jitter", J::Num(0.02)),
                    ("branches", J::Num(0.)),
                    ("taper_over_life", J::Num(0.3)),
                    ("intensity", J::Num(3.)),
                    ("color", self.tint([0.92, 0.97, 1.], [0.3, 0.7, 1.])),
                    ("size", arr([self.l(0.04), self.l(0.03)])),
                    ("life_s", self.tm(1.5)),
                ]);
                beam["light"] = obj([
                    ("follow", st("segment")),
                    ("intensity", J::Num(3.)),
                    ("range", self.l(2.)),
                    ("color", self.glow([0.6, 0.85, 1.])),
                ]);
                self.add(beam, 0., 0.);
                self.impact(target.clone());
                self.cracks(0.4, target);
            }
            Kind::Fire => {
                let mut flame = obj([
                    ("kind", st("smoke")),
                    ("blend", st("premul")),
                    ("occlusion", J::Num(0.3)),
                    ("spawn", disc(self.l(0.15))),
                    ("spread_deg", J::Num(15.)),
                    ("speed", self.sp(0.3)),
                    ("drag", self.per_t(0.83)),
                    ("turbulence", self.turbulence(4., 0.3, 1.)),
                    ("size", arr([self.l(0.12), self.l(0.04)])),
                    ("size_jitter", J::Num(0.3)),
                    ("life_s", self.tm(0.9)),
                    ("life_jitter", J::Num(0.3)),
                    ("roll", J::Bool(true)),
                    ("count", self.rate(40.)),
                ]);
                self.hot(&mut flame, [1400., 600.], 1.);
                flame["light"] = self.emission_light(2., 3.);
                let window = self.window;
                self.add(flame, 0., window);
                let mut embers = obj([
                    ("kind", st("embers")),
                    ("spawn", disc(self.l(0.12))),
                    ("spread_deg", J::Num(25.)),
                    ("speed", self.sp(0.6)),
                    ("drag", self.per_t(1.)),
                    ("turbulence", self.turbulence(4., 0.3, 1.)),
                    ("size", arr([self.l(0.008), self.l(0.003)])),
                    ("life_s", self.tm(2.)),
                    ("life_jitter", J::Num(0.4)),
                    ("count", self.rate(6.)),
                ]);
                self.hot(&mut embers, [1800., 900.], 0.6);
                self.add(embers, 0., window);
                let smoke = obj([
                    ("kind", st("smoke")),
                    ("shading", st("lit")),
                    ("intensity", J::Num(1.)),
                    ("color", pair([0.18, 0.17, 0.17], [0.3, 0.3, 0.31])),
                    ("opacity", J::Num(0.35)),
                    ("spawn", disc(self.l(0.15))),
                    ("spread_deg", J::Num(20.)),
                    ("speed", self.sp(0.3)),
                    ("drag", self.per_t(0.6)),
                    ("turbulence", self.turbulence(2., 0.5, 0.5)),
                    ("temperature", nums([600., 350.])),
                    ("buoyancy", J::Num(1.)),
                    ("size", arr([self.l(0.2), self.l(0.8)])),
                    ("size_jitter", J::Num(0.4)),
                    ("life_s", self.tm(4.)),
                    ("life_jitter", J::Num(0.3)),
                    ("roll", J::Bool(true)),
                    ("count", self.rate(10.)),
                ]);
                self.add(smoke, 0.3 * self.tt, window);
            }
            Kind::Smoke => {
                let color = self.color.map_or_else(
                    || pair(SMOKE, [0.4, 0.4, 0.42]),
                    |c| pair(c, c.map(|x| x * 0.85)),
                );
                let smoke = obj([
                    ("kind", st("smoke")),
                    ("shading", st("lit")),
                    ("intensity", J::Num(1.)),
                    ("color", color),
                    ("opacity", J::Num(0.5)),
                    ("spawn", disc(self.l(0.1))),
                    ("spread_deg", J::Num(20.)),
                    ("speed", self.sp(0.3)),
                    ("drag", self.per_t(0.6)),
                    ("turbulence", self.turbulence(2., 0.5, 0.5)),
                    ("temperature", nums([500., 300.])),
                    ("buoyancy", J::Num(1.)),
                    ("size", arr([self.l(0.15), self.l(0.7)])),
                    ("size_jitter", J::Num(0.4)),
                    ("life_s", self.tm(5.)),
                    ("life_jitter", J::Num(0.3)),
                    ("roll", J::Bool(true)),
                    ("count", self.rate(10.)),
                ]);
                let window = self.window;
                self.add(smoke, 0., window);
            }
            Kind::Explosion => {
                let mut ball = obj([
                    ("kind", st("smoke")),
                    ("blend", st("premul")),
                    ("occlusion", J::Num(0.3)),
                    ("spawn", sphere(self.l(0.25))),
                    ("dir", self.dir()),
                    ("velocity", st("radial")),
                    ("speed", self.sp(1.4)),
                    ("drag", self.per_t(1.5)),
                    ("size", arr([self.l(0.25), self.l(0.7)])),
                    ("size_jitter", J::Num(0.4)),
                    ("life_s", self.tm(2.5)),
                    ("life_jitter", J::Num(0.3)),
                    ("roll", J::Bool(true)),
                    ("count", self.count(36.)),
                ]);
                self.hot(&mut ball, [2500., 700.], 1.);
                ball["light"] = self.flash(8., 5., 0.3 * self.tt, [1., 0.6, 0.3]);
                self.add(ball, 0., 0.);
                let smoke = obj([
                    ("kind", st("smoke")),
                    ("shading", st("lit")),
                    ("intensity", J::Num(1.)),
                    ("color", pair([0.12, 0.11, 0.1], [0.25, 0.24, 0.24])),
                    ("opacity", J::Num(0.7)),
                    ("spawn", sphere(self.l(0.3))),
                    ("velocity", st("radial")),
                    ("speed", self.sp(0.7)),
                    ("drag", self.per_t(1.)),
                    ("temperature", nums([900., 350.])),
                    ("buoyancy", J::Num(1.)),
                    ("size", arr([self.l(0.35), self.l(1.2)])),
                    ("size_jitter", J::Num(0.4)),
                    ("life_s", self.tm(8.)),
                    ("life_jitter", J::Num(0.3)),
                    ("roll", J::Bool(true)),
                    ("count", self.count(30.)),
                ]);
                self.add(smoke, 0.15 * self.tt, 0.);
                self.sparks(60., 2. * self.v, 2. * self.tt, None, here);
                self.debris(1.5, 60., 20.);
                let ring = self.tint([1., 0.85, 0.6], [1., 0.5, 0.2]);
                self.shock_ring(3., 1., ring, 0.35, true);
                self.kick(1.2 * (self.h / DEFAULT_H).sqrt(), 0.015, 10., 0.25);
            }
            Kind::Aura => {
                let spawn = match self.actor {
                    Some(a) => obj([("shape", st("mesh")), ("actor", num(a))]),
                    None => sphere(self.l(0.5)),
                };
                let mut motes = obj([
                    ("kind", st("embers")),
                    ("spawn", spawn.clone()),
                    ("spread_deg", J::Num(20.)),
                    ("speed", self.sp(0.25)),
                    ("drag", self.per_t(1.)),
                    ("gravity", n(0.15 * G)),
                    ("color", self.tint([0.55, 0.85, 1.], [0.2, 0.45, 1.])),
                    ("size", arr([self.l(0.01), self.l(0.003)])),
                    ("life_s", self.tm(1.5)),
                    ("life_jitter", J::Num(0.4)),
                    ("count", self.rate(30.)),
                ]);
                motes["light"] = self.emission_light(1.2, 1.5);
                let window = self.window;
                self.add(motes, 0., window);
                let wisps = obj([
                    ("kind", st("smoke")),
                    ("blend", st("add")),
                    ("intensity", J::Num(1.5)),
                    ("color", self.tint([0.3, 0.6, 1.], [0.1, 0.25, 0.8])),
                    ("opacity", J::Num(0.25)),
                    ("spawn", spawn),
                    ("spread_deg", J::Num(30.)),
                    ("speed", self.sp(0.1)),
                    ("drag", self.per_t(1.)),
                    ("size", arr([self.l(0.08), self.l(0.25)])),
                    ("size_jitter", J::Num(0.4)),
                    ("life_s", self.tm(1.2)),
                    ("life_jitter", J::Num(0.3)),
                    ("roll", J::Bool(true)),
                    ("count", self.rate(10.)),
                ]);
                self.add(wisps, 0., window);
            }
            Kind::DustKick => {
                // the slam ring at 0.4 H (Froude: speeds and times x sqrt 0.4), half the particles
                let k: f64 = 0.4;
                self.h *= k;
                self.v *= k.sqrt();
                self.tt *= k.sqrt();
                self.amount *= 0.5;
                self.dust_ring(false);
                self.grit();
            }
            Kind::Mist => {
                let life = 10. * self.tt;
                let prewarm = 8.;
                let color = self.color.map_or_else(
                    || pair([0.75, 0.77, 0.8], [0.75, 0.77, 0.8]),
                    |c| pair(c, c),
                );
                let mist = obj([
                    ("kind", st("smoke")),
                    ("shading", st("lit")),
                    ("intensity", J::Num(1.)),
                    ("color", color),
                    ("opacity", J::Num(0.2)),
                    (
                        "spawn",
                        obj([
                            ("shape", st("box")),
                            ("half", arr([self.l(2.), self.l(0.1), self.l(2.)])),
                        ]),
                    ),
                    ("spread_deg", J::Num(90.)),
                    ("speed", self.sp(0.03)),
                    ("gravity", J::Num(0.)),
                    ("drag", self.per_t(0.5)),
                    ("turbulence", self.turbulence(0.5, 1., 0.2)),
                    ("size", arr([self.l(0.5), self.l(0.9)])),
                    ("size_jitter", J::Num(0.5)),
                    ("life_s", n(life)),
                    ("life_jitter", J::Num(0.3)),
                    ("roll", J::Bool(true)),
                    ("prewarm_s", J::Num(prewarm)),
                    ("count", self.count(40. * (self.window + prewarm) / life)),
                ]);
                let window = self.window;
                self.add(mist, 0., window);
            }
            Kind::Dissolve => {
                let mut motes = obj([
                    ("kind", st("embers")),
                    (
                        "spawn",
                        obj([
                            ("shape", st("mesh")),
                            ("actor", num(self.actor.unwrap_or(0))),
                            ("erosion_band", J::Num(0.04)),
                        ]),
                    ),
                    ("velocity", st("normal")),
                    ("spread_deg", J::Num(40.)),
                    ("speed", self.sp(0.15)),
                    ("gravity", n(0.25 * G)),
                    ("drag", self.per_t(0.5)),
                    (
                        "vortex",
                        obj([
                            ("axis", nums([0., 1., 0.])),
                            ("strength", n(0.5 * G)),
                            ("radius_m", self.l(0.5)),
                            ("pull", J::Num(0.)),
                        ]),
                    ),
                    ("color", self.tint([1., 0.8, 0.45], [1., 0.4, 0.12])),
                    ("size", arr([self.l(0.012), self.l(0.004)])),
                    ("life_s", self.tm(2.)),
                    ("life_jitter", J::Num(0.4)),
                    ("count", self.count(300.)),
                ]);
                motes["light"] = self.emission_light(1.5, 2.);
                self.add(motes, 0., DISSOLVE_S);
            }
            Kind::Thrown => {
                let flight = 2.5 * self.tt;
                let sheet = obj([
                    ("kind", st("mesh")),
                    ("model", st("builtin:sheet")),
                    ("unlit", J::Bool(false)),
                    ("color", pair([0.92, 0.88, 0.75], [0.92, 0.88, 0.75])),
                    ("scale_range", arr([self.l(0.2), self.l(0.2)])),
                    ("aero", obj([])),
                    ("target", nums(self.target.unwrap_or_default())),
                    ("flight_s", n(flight)),
                    ("guide", J::Num(1.)),
                    ("floor_mode", st("slide")),
                    ("life_s", n(flight + 3. * self.tt)),
                    (
                        "trail",
                        obj([("length_s", self.tm(0.5)), ("width_m", self.l(0.05))]),
                    ),
                    ("count", num(1)),
                ]);
                self.add(sheet, 0., 0.);
            }
        }
    }

    /// Hot ejecta: blackbody sparks that bounce on the floor, streaked and trailed.
    fn sparks(&mut self, count: f64, speed_mps: f64, life_s: f64, light: Option<J>, anchor: J) {
        let mut e = obj([
            ("kind", st("sparks")),
            ("dir", self.dir()),
            ("spread_deg", J::Num(70.)),
            ("speed", n(speed_mps)),
            ("speed_jitter", nums([0.5, 1.])),
            ("drag", J::Num(1.5)),
            ("gravity", J::Num(-G)),
            ("floor_mode", st("bounce")),
            ("bounce", J::Num(0.3)),
            ("tail_fade", J::Num(0.8)),
            ("life_s", n(life_s)),
            ("life_jitter", J::Num(0.26)),
            (
                "trail",
                obj([("length_s", J::Num(0.04)), ("width_m", J::Num(0.01))]),
            ),
            ("count", self.count(count)),
        ]);
        self.hot(&mut e, [2000., 900.], 0.);
        if let Some(l) = light {
            e["light"] = l;
        }
        self.add_at(e, 0., 0., anchor);
    }
    /// Scale-free hot sparks (6-12 m/s, 0.35-0.6 s), a smoke puff and a small kick.
    fn impact(&mut self, anchor: J) {
        let light = self.flash(3., 2., 0.05, [1., 0.7, 0.4]);
        self.sparks(36., 12., 0.475, Some(light), anchor.clone());
        let puff = obj([
            ("kind", st("smoke")),
            ("shading", st("lit")),
            ("intensity", J::Num(1.)),
            ("color", pair([0.5, 0.48, 0.45], [0.5, 0.48, 0.45])),
            ("opacity", J::Num(0.4)),
            ("dir", self.dir()),
            ("spread_deg", J::Num(60.)),
            ("speed", self.sp(0.25)),
            ("drag", self.per_t(2.)),
            ("size", arr([self.l(0.04), self.l(0.1)])),
            ("size_jitter", J::Num(0.4)),
            ("life_s", self.tm(2.)),
            ("roll", J::Bool(true)),
            ("count", self.count(6.)),
        ]);
        self.add_at(puff, 0., 0., anchor);
        self.kick(0.3, 0.003, 14., 0.12);
    }
    /// Ground dust ring: radial at v, drag v / 1.2 H, so it stops 1.2 H out.
    fn dust_ring(&mut self, light: bool) {
        let mut e = obj([
            ("kind", st("smoke")),
            ("shading", st("lit")),
            ("intensity", J::Num(1.)),
            ("color", pair(DUST, [0.36, 0.33, 0.29])),
            ("opacity", J::Num(0.55)),
            (
                "spawn",
                obj([
                    ("shape", st("disc")),
                    ("radius", self.l(0.15)),
                    ("inner", J::Num(1.)),
                ]),
            ),
            ("dir", self.dir()),
            ("velocity", st("radial")),
            ("spread_deg", J::Num(8.)),
            ("speed", self.sp(1.)),
            ("drag", n(self.v / (1.2 * self.h))),
            ("size", arr([self.l(0.12), self.l(0.5)])),
            ("size_jitter", J::Num(0.4)),
            ("life_s", self.tm(6.)),
            ("life_jitter", J::Num(0.3)),
            ("roll", J::Bool(true)),
            ("count", self.count(48.)),
        ]);
        if light {
            e["light"] = self.flash(4., 3., 0.3 * self.tt, [1., 0.85, 0.6]);
            // the slam's ground-level flash throws the actor's shadow across the ring
            e["light"]["cast_shadows"] = J::Bool(true);
        }
        self.add(e, 0., 0.);
    }
    /// Ballistic grit that bounces on the floor.
    fn grit(&mut self) {
        let e = obj([
            ("kind", st("dust")),
            ("shading", st("lit")),
            ("intensity", J::Num(1.)),
            ("color", pair([0.3, 0.27, 0.23], [0.3, 0.27, 0.23])),
            ("dir", self.dir()),
            ("spread_deg", J::Num(35.)),
            ("speed", self.sp(0.8)),
            ("gravity", J::Num(-G)),
            ("floor_mode", st("bounce")),
            ("size", arr([self.l(0.012), self.l(0.008)])),
            ("size_jitter", J::Num(0.5)),
            ("stretch_s", self.tm(0.03)),
            ("life_s", self.tm(3.)),
            ("life_jitter", J::Num(0.3)),
            ("count", self.count(40.)),
        ]);
        self.add(e, 0., 0.);
    }
    fn debris(&mut self, speed: f64, spread_deg: f64, count: f64) {
        let e = obj([
            ("kind", st("mesh")),
            ("model", st("builtin:rock")),
            ("unlit", J::Bool(false)),
            ("color", pair(ROCK, ROCK)),
            ("scale_range", arr([self.l(0.02), self.l(0.06)])),
            ("dir", self.dir()),
            ("spread_deg", J::Num(spread_deg)),
            ("speed", self.sp(speed)),
            ("floor_mode", st("bounce")),
            ("life_s", self.tm(8.)),
            ("count", self.count(count)),
        ]);
        self.add(e, 0., 0.);
    }
    /// Procedural crack decal of radius `radius_h` x H.
    fn cracks(&mut self, radius_h: f64, anchor: J) {
        let e = obj([
            ("kind", st("decal")),
            ("pattern", st("cracks")),
            ("shading", st("lit")),
            ("intensity", J::Num(1.)),
            ("normal", self.dir()),
            ("color", pair([0.05, 0.045, 0.04], [0.2, 0.18, 0.16])),
            ("opacity", J::Num(0.9)),
            ("size", arr([self.l(radius_h), self.l(radius_h)])),
            ("life_s", self.tm(12.)),
        ]);
        self.add_at(e, 0., 0., anchor);
    }
    /// Ring growing from 0 to `radius_h` x H over `life_t` x T; lit dust (alpha) or energy (add).
    fn shock_ring(&mut self, radius_h: f64, life_t: f64, color: J, opacity: f64, add: bool) {
        let mut e = obj([
            ("kind", st("ring")),
            ("normal", self.dir()),
            ("size", arr([J::Num(0.), self.l(radius_h)])),
            ("life_s", self.tm(life_t)),
            ("color", color),
            ("opacity", J::Num(opacity)),
        ]);
        if !add {
            e["blend"] = st("alpha");
            e["shading"] = st("lit");
            e["intensity"] = J::Num(1.);
        }
        self.add(e, 0., 0.);
    }
    /// Erodes the effect's actor over DISSOLVE_S between actor-clock `frames`: per mesh name a
    /// `material_overrides` rule (noise erosion image rising from the feet, glowing edge) and its
    /// erosion keys 0 -> 1, so other actors keep their look unless they share a mesh name.
    fn erosion(&mut self, names: &[String], frames: [usize; 2]) {
        let edge = self.color.unwrap_or([1., 0.7, 0.35]).map(|x| r(x * 3.));
        for name in names {
            // erosion_noise.scale_m is model-space metres: its default (0.15 x the rest bounds) stays
            let mut rule = obj([
                ("match", st(name)),
                (
                    "erosion_noise",
                    obj([
                        ("seed", num(self.seed as usize)),
                        ("dir", nums([0., 1., 0.])),
                        ("dir_weight", J::Num(0.35)),
                    ]),
                ),
                ("erosion_softness", J::Num(0.06)),
                ("edge_width", J::Num(0.05)),
                ("edge_color", nums(edge)),
            ]);
            if let Some(a) = self.actor {
                rule["actor"] = num(a);
            }
            self.out.overrides.push(rule);
            for (frame, erosion) in frames.into_iter().zip([0., 1.]) {
                self.out.keys.push(obj([
                    ("match", st(name)),
                    ("frame", num(frame)),
                    ("erosion", J::Num(erosion)),
                ]));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn no_model(_: &Path) -> R<Arc<Model>> {
        fail("no model in this test")
    }
    fn job(effects: &str) -> J {
        parse(format!(r#"{{"op":"shot","vfx_effects":{effects}}}"#).as_bytes()).unwrap()
    }
    fn run(effects: &str) -> (J, J) {
        expand(&job(effects), &no_model).unwrap().unwrap()
    }
    fn near(a: f64, b: f64, rel: f64) -> bool {
        (a - b).abs() <= rel * b.abs()
    }

    #[test]
    fn a_job_without_effect_lines_is_untouched() {
        let old =
            parse(br#"{"op":"shot","vfx_particles":[{"kind":"dust","pos":[0,0,0]}]}"#).unwrap();
        assert!(expand(&old, &no_model).unwrap().is_none());
        assert!(expand(&job("[]"), &no_model).unwrap().is_none());
    }

    #[test]
    fn slam_follows_froude_scaling_from_its_size() {
        let (out, table) = run(r#"[{"kind":"slam","at":{"pos":[1,0,2],"t":0.5},"size_m":1.7}]"#);
        let (h, v, t) = (1.7, (G * 1.7).sqrt(), (1.7 / G).sqrt());
        let parts = out["vfx_particles"].items().unwrap();
        let ring = &parts[0];
        // the ring stops 1.2 H out: speed / drag
        let reach = ring["speed"].f().unwrap() / ring["drag"].f().unwrap();
        assert!(near(reach, 1.2 * h, 2e-3), "{reach}");
        assert!(near(ring["life_s"].f().unwrap(), 6. * t, 1e-3));
        assert_eq!(ring["t0"], J::Num(0.5));
        assert_eq!(ring["pos"], nums([1., 0., 2.]));
        let kicks = out["shake"].items().unwrap();
        assert_eq!(kicks.len(), 1);
        assert!(near(kicks[0]["rot_deg"].f().unwrap(), 0.6, 1e-9));
        assert_eq!(kicks[0]["t"], J::Num(0.5));
        assert_eq!(out["vfx_sort"], st("depth"));
        assert_eq!(out["vfx_effects"], J::Null);
        let row = &table["rows"].items().unwrap()[0];
        assert_eq!(
            row.items().unwrap()[..4],
            [st("vfx_effects[0]"), st("slam"), J::Num(1.7), st("size_m")]
        );
        assert!(near(row.items().unwrap()[4].f().unwrap(), v, 1e-4));
        assert_eq!(
            row.items().unwrap()[5],
            nums([0., (parts.len() - 1) as f64])
        );
        assert_eq!(row.items().unwrap()[6], nums([0.]));
    }

    #[test]
    fn a_bigger_actor_gets_a_bigger_and_slower_effect() {
        let small = run(r#"[{"kind":"explosion","at":{"pos":[0,0,0]},"size_m":1}]"#).0;
        let big = run(r#"[{"kind":"explosion","at":{"pos":[0,0,0]},"size_m":4}]"#).0;
        let ball = |j: &J, k: &str| j["vfx_particles"].items().unwrap()[0][k].clone();
        assert!(near(
            ball(&big, "life_s").f().unwrap(),
            2. * ball(&small, "life_s").f().unwrap(),
            1e-3
        ));
        assert!(near(
            ball(&big, "speed").f().unwrap(),
            2. * ball(&small, "speed").f().unwrap(),
            1e-3
        ));
        assert_eq!(ball(&big, "count"), ball(&small, "count"));
    }

    #[test]
    fn the_preset_fragment_is_the_expansion_at_one_metre() {
        for (name, kind, _) in KINDS {
            if kind == Kind::Dissolve {
                continue; // needs an actor model
            }
            let target = if kind.needs_target() {
                r#","target":[3,0,0]"#
            } else {
                ""
            };
            let line = format!(
                r#"[{{"kind":"{name}","at":{{"pos":[0,0,0]}},"size_m":1,"print":true{target}}}]"#
            );
            let table = run(&line).1;
            let shown = fragment(name).unwrap();
            assert_eq!(
                table["fragment"]["vfx_effects[0]"], shown["fields"],
                "{name}"
            );
            assert!(!shown["fields"]["vfx_particles"].items().unwrap().is_empty());
        }
        let d = fragment("dissolve").unwrap();
        assert_eq!(d["fields"]["material_keys"].items().unwrap().len(), 2);
    }

    #[test]
    fn an_old_shake_object_stays_first_and_kicks_follow() {
        let j = parse(br#"{"op":"shot","shake":{"frame":3,"duration_f":7,"amplitude":0.05},"vfx_effects":[{"kind":"impact","at":{"pos":[0,1,0]}}]}"#).unwrap();
        let (out, table) = expand(&j, &no_model).unwrap().unwrap();
        let shake = out["shake"].items().unwrap();
        assert_eq!(shake[0], j["shake"]);
        assert_eq!(shake[1]["curve"], st("spring"));
        assert_eq!(
            table["rows"].items().unwrap()[0].items().unwrap()[6],
            nums([1.])
        );
        let j = parse(br#"{"op":"shot","shake":{"frame":3,"duration_f":7,"amplitude":0.05},"vfx_effects":[{"kind":"smoke","at":{"pos":[0,1,0]}}]}"#).unwrap();
        let (out, table) = expand(&j, &no_model).unwrap().unwrap();
        assert_eq!(out["shake"], j["shake"]);
        assert_eq!(
            table["rows"].items().unwrap()[0].items().unwrap()[6],
            arr([])
        );
    }

    #[test]
    fn a_trigger_is_copied_and_amount_scales_counts() {
        let (out, _) = run(
            r#"[{"kind":"impact","amount":2,"size_m":1,"at":{"trigger":{"kind":"at_frames","frames":[4]}}}]"#,
        );
        let sparks = &out["vfx_particles"].items().unwrap()[0];
        assert_eq!(sparks["trigger"]["frames"], nums([4.]));
        assert_eq!(sparks["t0"], J::Null);
        assert_eq!(sparks["count"], J::Num(72.));
        assert_eq!(
            out["shake"].items().unwrap()[0]["trigger"]["kind"],
            st("at_frames")
        );
    }

    #[test]
    fn two_lines_with_one_seed_do_not_clone() {
        let (out, _) = run(
            r#"[{"kind":"impact","at":{"pos":[0,0,0]}},{"kind":"impact","at":{"pos":[0,0,0]}}]"#,
        );
        let p = out["vfx_particles"].items().unwrap();
        let half = p.len() / 2;
        assert_ne!(p[0]["seed"], p[half]["seed"]);
        // printing line 0 in place of itself: line 1 keeps its look with its seed raised (schema)
        let moved = run(r#"[{"kind":"impact","at":{"pos":[0,0,0]},"seed":2246822507}]"#).0;
        assert_eq!(moved["vfx_particles"].items().unwrap(), &p[half..]);
    }

    #[test]
    fn check_names_the_field_and_what_is_accepted() {
        let err = |s: &str| check(&job(s)).unwrap_err().to_string();
        let e = err(r#"[{"kind":"dissolve","at":{"trigger":{"kind":"at_frames","frames":[2]}}}]"#);
        assert!(
            e.starts_with("vfx_effects[0].at: dissolve takes t and actor only"),
            "{e}"
        );
        let e = err(r#"[{"kind":"impact","at":{}},{"kind":"beam","at":{"pos":[0,1,0]}}]"#);
        assert!(
            e.starts_with("vfx_effects[1].target: kind beam needs target"),
            "{e}"
        );
        let e = err(r#"[{"kind":"fire","at":{},"dir":[1,0,0]}]"#);
        assert!(
            e.starts_with("vfx_effects[0].dir: kind fire does not read dir"),
            "{e}"
        );
        let e = err(r#"[{"kind":"quake","at":{}}]"#);
        assert!(
            e.starts_with("vfx_effects[0].kind: unknown kind 'quake'"),
            "{e}"
        );
        assert!(
            check(&job(
                r#"[{"kind":"dissolve","at":{"t":"hit:end","actor":1}}]"#
            ))
            .is_ok()
        );
    }

    #[test]
    fn t_alone_attaches_to_the_actor_origin_and_needs_its_model() {
        let e = expand(&job(r#"[{"kind":"smoke","at":{"t":1}}]"#), &no_model).unwrap_err();
        assert!(e.to_string().contains("actor 0 is not an actor"), "{e}");
        let j = parse(br#"{"op":"shot","actors":[{"model":"a.glb"}],"vfx_effects":[{"kind":"smoke","at":{"t":1}}]}"#).unwrap();
        let e = expand(&j, &no_model).unwrap_err();
        assert!(e.to_string().contains("no model in this test"), "{e}");
    }

    #[test]
    fn rounding_keeps_four_significant_digits() {
        assert_eq!(r(0.25499999999999995), 0.255);
        assert_eq!(r(12345.6), 12350.);
        assert_eq!(r(-0.000123456), -0.0001235);
        assert_eq!(r(0.), 0.);
    }
}
