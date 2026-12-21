//! Shot-level `script` (w3g 2.1, PLAN I3/I5/I6): one ordered list of who says or does what, when.
//! `Script::resolve` times every item from rest geometry and defines its marks; `animate` builds each
//! actor's performance (verb layer, arm IK goals, gaze track) and `result.acting`. Times are
//! actor-clock seconds (the `t` of `Timeline::at`); reply rows give output seconds.

pub(crate) mod approach;
pub(crate) mod contact;
pub mod gaze;
pub mod handling;
pub mod speech;
pub mod timing;
pub mod verbs;

pub use gaze::GazeTrack;
pub use verbs::Layer;

use crate::{
    R,
    bind::{Marks, TimeClock},
    body::Body,
    fail,
    gate::round1,
    json::*,
    math::*,
    model::{Model, World},
    motion_diff::round2,
    shot_beats::{IkGoal, Timeline},
};
use std::collections::{BTreeMap, BTreeSet};
use timing::{Phases, k as effort_k, phases};
use verbs::Drive;

/// Approach speed when `speed_mps` is absent (m/s).
const WALK_MPS: f64 = 1.3;
/// Default `gap_s`: conversational turn gap (Stivers et al. 2009).
const GAP_S: f64 = 0.25;
const SOUND_MPS: f64 = 343.;
/// ± start jitter (s) of each actor of a multi-actor item, seeded by its label.
const JITTER_S: f64 = 0.04;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Verb {
    Say,
    Look,
    TurnTo,
    Point,
    Beckon,
    WaveOff,
    Shout,
    Startle,
    Recoil,
    Nod,
    Shake,
    Reach,
    Take,
    Give,
    Throw,
    Hold,
    Approach,
}

/// Values of a script item's `do`.
const DO: [Verb; 16] = [
    Verb::Look,
    Verb::TurnTo,
    Verb::Point,
    Verb::Beckon,
    Verb::WaveOff,
    Verb::Shout,
    Verb::Startle,
    Verb::Recoil,
    Verb::Nod,
    Verb::Shake,
    Verb::Reach,
    Verb::Take,
    Verb::Give,
    Verb::Throw,
    Verb::Hold,
    Verb::Approach,
];

impl Verb {
    pub fn name(self) -> &'static str {
        match self {
            Verb::Say => "say",
            Verb::Look => "look",
            Verb::TurnTo => "turn_to",
            Verb::Point => "point",
            Verb::Beckon => "beckon",
            Verb::WaveOff => "wave_off",
            Verb::Shout => "shout",
            Verb::Startle => "startle",
            Verb::Recoil => "recoil",
            Verb::Nod => "nod",
            Verb::Shake => "shake",
            Verb::Reach => "reach",
            Verb::Take => "take",
            Verb::Give => "give",
            Verb::Throw => "throw",
            Verb::Hold => "hold",
            Verb::Approach => "approach",
        }
    }
    fn uses_arm(self) -> bool {
        matches!(
            self,
            Verb::Point
                | Verb::Beckon
                | Verb::WaveOff
                | Verb::Shout
                | Verb::Reach
                | Verb::Take
                | Verb::Give
                | Verb::Throw
                | Verb::Hold
        )
    }
}

pub struct Item {
    /// `<id>`, or `<id>:<label>` for each actor of a multi-actor item.
    pub id: String,
    pub who: usize,
    pub verb: Verb,
    pub start: f64,
    /// Line end (say), predicted arrival (approach), release (throw), action end (other verbs).
    pub main_end: f64,
    pub prop: Option<usize>,
    /// The request item with every default filled in: `effort`, `side` ("L"/"R", arm verbs with an
    /// arm), `to`, `timing` {antic_s, act_s, hold_s (∞ = held until the next key), settle_s},
    /// `limb_m`, `count` (nod/shake/beckon; `act_s` covers every cycle), `speed_mps` (approach),
    /// `latency_s` (with `on`: reaction latency + sound travel).
    pub spec: J,
    /// Index of the request item `script[k]`.
    pub k: usize,
    /// Throw: launch velocity (world m/s) planned from the release point; the swing leaves the
    /// hand along it at its speed.
    pub launch: Option<V>,
}

impl Item {
    /// The timing `resolve` used for a `say` line.
    pub fn line(&self) -> Option<speech::Line> {
        (self.verb == Verb::Say).then(|| {
            let s = &self.spec;
            speech::Line::new(
                s["say"].s().unwrap_or(""),
                s["effort"].f().unwrap_or(0.5),
                s["rate_sps"].f().ok(),
                s["pause_s"].f().unwrap_or(1.),
                s["dur_s"].f().ok(),
            )
        })
    }
}

/// One `approach` for locomotion (PLAN I5).
#[derive(Clone, Debug)]
pub struct Walk {
    pub actor: usize,
    /// Actor-clock s.
    pub t0: f64,
    /// World xz of the stop point.
    pub goal: [f64; 2],
    pub end_yaw_deg: f64,
    pub speed_mps: f64,
}

/// A script target: an actor (its head, chest, pelvis or grasp point by verb), a bone, a point.
#[derive(Clone, Copy)]
enum To {
    Actor(usize),
    Bone(usize, usize),
    At(V),
}

#[derive(Clone, Copy)]
enum Aim {
    Head,
    Chest,
    Pelvis,
    Grasp,
}

pub struct Script {
    pub items: Vec<Item>,
    /// Script marks (actor-clock s); `handling::install_props` adds the measured `<prop>:floor`.
    pub marks: BTreeMap<String, f64>,
    pub pair: Option<[usize; 2]>,
    /// Per actor: its request `gaze` object (Null when absent).
    pub gaze: Vec<J>,
    /// The shot's `script_tuning` object (Null when absent); `verbs::Tuning::parse` reads it.
    pub tuning: J,
    clock: crate::vfx::Clock,
    walks: Vec<Walk>,
    /// Parsed `to` of each item.
    targets: Vec<Option<To>>,
    /// `script[k].at|on` that held a name, with that time in output s.
    named: Vec<(usize, &'static str, f64)>,
}

/// An actor posed for target points: `w` from `Model::world`, placed by `place`.
struct Pose<'a> {
    m: &'a Model,
    body: &'a Body,
    w: World,
    place: M,
}

fn flat(v: V) -> V {
    V(v.0, 0., v.2)
}

fn angle_deg(a: V, b: V) -> f64 {
    a.unit().dot(b.unit()).clamp(-1., 1.).acos().to_degrees()
}

/// Engine yaw of a horizontal direction (+ turns +Z toward +X).
fn yaw_deg(d: V) -> f64 {
    d.0.atan2(d.2).to_degrees()
}

impl Pose<'_> {
    fn bone(&self, b: usize) -> V {
        self.place.pt(self.w[b].1)
    }
    fn pelvis(&self) -> V {
        self.body
            .pelvis
            .or(self.body.root)
            .map_or(self.place.1, |b| self.bone(b))
    }
    fn chest(&self) -> V {
        let b = self
            .body
            .chest
            .or(self.body.spine.last().copied())
            .or(self.body.head);
        b.map_or_else(|| self.pelvis(), |b| self.bone(b))
    }
    /// Eye midpoint, else the head, else the chest.
    fn head(&self) -> V {
        let eyes: Vec<V> = self
            .body
            .eyes
            .iter()
            .flatten()
            .map(|&b| self.bone(b))
            .collect();
        if !eyes.is_empty() {
            return eyes.iter().fold(V::default(), |a, &e| a + e) * (1. / eyes.len() as f64);
        }
        self.body
            .head
            .map_or_else(|| self.chest(), |b| self.bone(b))
    }
    /// [front, right] flattened onto the floor plane.
    fn facing(&self) -> [V; 2] {
        let [f, r, _] = self.body.heading(self.m, &self.w);
        [
            flat(self.place.dir(f)).unit(),
            flat(self.place.dir(r)).unit(),
        ]
    }
    fn arm(&self, side: usize) -> Option<[usize; 3]> {
        self.body.arms[side].as_ref().and_then(|l| l.chain())
    }
    fn shoulder(&self, side: usize) -> V {
        self.arm(side)
            .map_or_else(|| self.chest(), |[u, ..]| self.bone(u))
    }
    /// Shoulder-to-wrist length.
    fn reach(&self, side: usize) -> f64 {
        self.arm(side).map_or(Drive::Arm.ref_m(), |[u, l, e]| {
            (self.bone(l) - self.bone(u)).len() + (self.bone(e) - self.bone(l)).len()
        })
    }
    /// Arm L: upper + fore + hand segments (hand = end to its first non-helper child, if any).
    fn arm_len(&self, side: usize) -> f64 {
        let Some([_, _, e]) = self.arm(side) else {
            return Drive::Arm.ref_m();
        };
        let child = (0..self.m.parent.len())
            .find(|&i| self.m.parent[i] == Some(e) && !self.body.helpers.contains(&i));
        self.reach(side) + child.map_or(0., |c| (self.bone(c) - self.bone(e)).len())
    }
    /// Driving-chain length L (w3g 2.2): arm on `side`; head 2·|neck→head| (no neck: 0.13·joint
    /// span); body = pelvis height above the lowest joint.
    fn limb(&self, drive: Drive, side: Option<usize>) -> f64 {
        let ys = self.w.iter().map(|n| self.place.pt(n.1).1);
        let (lo, hi) = ys.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), y| {
            (lo.min(y), hi.max(y))
        });
        let l = match drive {
            Drive::Arm => side.map_or(0., |s| self.arm_len(s)),
            Drive::Head => match (self.body.neck.first(), self.body.head) {
                (Some(&n), Some(h)) => 2. * (self.bone(h) - self.bone(n)).len(),
                (None, Some(_)) => 0.13 * (hi - lo),
                _ => 0.,
            },
            Drive::Body => self.pelvis().1 - lo,
        };
        if l > 1e-3 { l } else { drive.ref_m() }
    }
    /// A node named /grip|socket/i, else the centre of the mesh bounds, else the origin.
    fn grasp(&self) -> V {
        let named = self.m.names.iter().position(|n| {
            let n = n.to_lowercase();
            n.contains("grip") || n.contains("socket")
        });
        if let Some(b) = named {
            return self.bone(b);
        }
        let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for mesh in &self.m.meshes {
            for v in mesh.verts.iter().step_by((mesh.verts.len() / 4096).max(1)) {
                let p = self.place.pt(self.w[mesh.node].pt(*v)).a();
                for i in 0..3 {
                    lo[i] = lo[i].min(p[i]);
                    hi[i] = hi[i].max(p[i]);
                }
            }
        }
        if lo[0] <= hi[0] {
            (V::from(lo) + V::from(hi)) * 0.5
        } else {
            self.place.1
        }
    }
    fn aim(&self, a: Aim) -> V {
        match a {
            Aim::Head => self.head(),
            Aim::Chest => self.chest(),
            Aim::Pelvis => self.pelvis(),
            Aim::Grasp => self.grasp(),
        }
    }
}

fn aim_of(verb: Verb, to: To, prop: Option<usize>) -> Aim {
    match (verb, to) {
        (_, To::Actor(a)) if Some(a) == prop => Aim::Grasp,
        (Verb::Say | Verb::Look | Verb::TurnTo, _) => Aim::Head,
        (Verb::Approach, _) => Aim::Pelvis,
        _ => Aim::Chest,
    }
}

fn target_point<'a>(to: To, aim: Aim, pose_of: &dyn Fn(usize) -> Pose<'a>) -> V {
    match to {
        To::Actor(a) => pose_of(a).aim(aim),
        To::Bone(a, b) => pose_of(a).bone(b),
        To::At(v) => v,
    }
}

fn side_name(side: usize) -> &'static str {
    ["L", "R"][side]
}

fn label_list(labels: &[String]) -> String {
    labels.join(", ")
}

/// One request item, parsed.
struct Entry<'a> {
    k: usize,
    j: &'a J,
    id: String,
    who: Vec<usize>,
    /// `who` was a list: per-actor marks and start jitter.
    list: bool,
    verb: Verb,
    prop: Option<usize>,
}

/// One actor of one entry, timed relative to its start.
struct Timed {
    who: usize,
    spec: J,
    /// main_end − start
    main: f64,
    /// (suffix after `<id>`, offset from start)
    marks: Vec<(String, f64)>,
    /// `on` items: latency + sound travel added to the mark time.
    delay: f64,
    walk: Option<Walk>,
    /// Throw: (`<prop>:contact`, offset from start).
    contact: Option<(String, f64)>,
    /// Throw: the planned launch velocity.
    launch: Option<V>,
    target: Option<To>,
}

/// Rest geometry of the cast while the script is staged: approaches move `places`.
struct Stage<'a> {
    labels: &'a [String],
    models: Vec<&'a Model>,
    bodies: Vec<Body>,
    rest: Vec<World>,
    places: Vec<M>,
    /// Shot fps: throws aim their planned launch at it (`handling::plan_throw`).
    fps: f64,
    /// A dry run also flies the planned throws.
    dry: bool,
    /// `script_tuning.throw_l`: the swing points the plan and the arm share.
    throw_l: [f64; 3],
    /// `script_tuning.give_l`: where the giving hand stops.
    give_l: [f64; 2],
}

impl Stage<'_> {
    fn pose(&self, i: usize) -> Pose<'_> {
        Pose {
            m: self.models[i],
            body: &self.bodies[i],
            w: self.rest[i].clone(),
            place: self.places[i],
        }
    }
    fn actor(&self, s: &str, field: &str) -> R<usize> {
        self.labels.iter().position(|l| l == s).map_or_else(
            || {
                fail(&format!(
                    "{field}: '{s}' is not an actor; actors: {}",
                    label_list(self.labels)
                ))
            },
            Ok,
        )
    }
    /// `to`: an actor label, "label:bone" (node name or body role) or [x,y,z].
    fn parse_to(&self, v: &J, field: &str) -> R<To> {
        if let Ok(s) = v.s() {
            if let Some(a) = self.labels.iter().position(|l| l == s) {
                return Ok(To::Actor(a));
            }
            if let Some((l, b)) = s.split_once(':') {
                let a = self.actor(l, field)?;
                return Ok(To::Bone(a, self.bodies[a].bone(self.models[a], b, field)?));
            }
            return self.actor(s, field).map(To::Actor);
        }
        Ok(To::At(
            v.numbers::<3>()
                .map_err(|e| format!("{field}: {e}"))?
                .into(),
        ))
    }
    fn has_arm(&self, a: usize, side: usize) -> bool {
        self.bodies[a].arms[side]
            .as_ref()
            .and_then(|l| l.chain())
            .is_some()
    }
    /// The arm a verb uses: the request's `side` (the other arm when it has no chain, reported),
    /// else `default`, else the other arm; None without arm chains.
    fn side(&self, a: usize, e: &Entry, default: usize) -> R<Option<usize>> {
        let want = match &e.j["side"] {
            J::Null => None,
            J::Str(s) if s == "L" => Some(0),
            J::Str(s) if s == "R" => Some(1),
            v => {
                return fail(&format!(
                    "script[{}].side: expected L or R, got {}",
                    e.k,
                    v.got()
                ));
            }
        };
        let pick = want.unwrap_or(default);
        if self.has_arm(a, pick) {
            return Ok(Some(pick));
        }
        let other = 1 - pick;
        if !self.has_arm(a, other) {
            return Ok(None);
        }
        if let Some(w) = want {
            crate::system::adjusted(
                &format!("script.{}.side", e.k),
                st(side_name(w)),
                st(side_name(other)),
                "no_arm_chain",
            );
        }
        Ok(Some(other))
    }
}

fn opt_num(v: &J) -> R<Option<f64>> {
    match v {
        J::Null => Ok(None),
        v => v.f().map(Some),
    }
}

fn fixed(act_s: f64) -> Phases {
    Phases {
        antic_s: 0.,
        act_s,
        settle_s: 0.,
        antic_amp: 0.,
        overshoot: 0.,
        omega: 0.,
        zeta: 0.,
    }
}

/// How an item's main-phase end and marks follow from its phases.
enum Shape {
    /// say: line end; `:peak`, `:w<i>`
    Line(speech::Line),
    /// look/turn_to: head arrival
    Gaze,
    /// gestures: action end; `:peak` (cycles: middle of the first cycle)
    Gesture { cycles: Option<u32> },
    /// reach/take/give: hand arrival `:contact`
    Contact,
    /// throw: release at mid-swing; `<prop>:contact` after the flight
    Throw { flight_s: f64, launch: V },
    /// approach: predicted arrival `:arrive`
    Walk,
    /// hold: instant
    Instant,
}

impl Script {
    /// Parses and times `j["script"]` (None when absent). `j` = the shot request with numeric
    /// `hitstops`/`time_scale_keys`; `labels`/`rest` = the cast in scene order (shot model first),
    /// `rest[i]` = (model, staged placement). With `Some(marks)` (request boundary) names in
    /// `at`/`on` resolve against the table and every script mark is defined into it; with None (shot)
    /// `at`/`on` are numbers (output s). Same inputs, same numbers.
    pub fn resolve(
        j: &J,
        labels: &[String],
        rest: &[(&Model, M)],
        marks: Option<&mut Marks>,
    ) -> R<Option<Script>> {
        if j["script"] == J::Null {
            return Ok(None);
        }
        let list = j["script"].list()?;
        let fps = crate::tracks::rate(&j["fps"], 30.)?;
        let clock = crate::vfx::Clock::from_job(j)?;
        let root_actor = j["model"] != J::Null || j["mesh_sequence"] != J::Null;
        let specs: Vec<&J> = std::iter::once(j)
            .filter(|_| root_actor)
            .chain(j["actors"].list()?)
            .collect();
        let prefix = |i: usize| match (root_actor, i) {
            (true, 0) => String::new(),
            (true, i) => format!("actors[{}].", i - 1),
            (false, i) => format!("actors[{i}]."),
        };
        let bodies = rest
            .iter()
            .zip(&specs)
            .enumerate()
            .map(|(i, ((m, _), s))| {
                Body::resolve(m, &s["rig_roles"], &format!("{}rig_roles", prefix(i)))
            })
            .collect::<R<Vec<_>>>()?;
        let mut stage = Stage {
            labels,
            models: rest.iter().map(|r| r.0).collect(),
            bodies,
            rest: rest.iter().map(|(m, _)| m.world(&m.rest)).collect(),
            places: rest.iter().map(|r| r.1).collect(),
            fps,
            dry: j["dry_run"] == J::Bool(true),
            throw_l: verbs::Tuning::parse(&j["script_tuning"])?.throw_l,
            give_l: verbs::Tuning::parse(&j["script_tuning"])?.give_l,
        };

        let entries = parse_entries(list, &stage, &specs)?;
        let pair = find_pair(j, &stage, &entries)?;
        let mut timed: Vec<Vec<Timed>> = Vec::with_capacity(entries.len());
        let mut holding: BTreeMap<(usize, usize), usize> = BTreeMap::new();
        let mut receives: Vec<Option<Timed>> = Vec::with_capacity(entries.len());
        for e in &entries {
            let mut per = Vec::with_capacity(e.who.len());
            for &a in &e.who {
                per.push(time_one(&mut stage, &entries, e, a, pair, &mut holding)?);
            }
            receives.push(match (e.verb, per.as_slice()) {
                (Verb::Give, [give]) => receive(&stage, &entries, e, give, &mut holding)?,
                _ => None,
            });
            timed.push(per);
        }
        // An actor the script gives a gaze track cannot also carry `look_at`.
        let props: BTreeSet<usize> = entries.iter().filter_map(|e| e.prop).collect();
        let mut gazers: BTreeSet<usize> =
            entries.iter().flat_map(|e| e.who.iter().copied()).collect();
        gazers.extend(timed.iter().flatten().filter_map(|t| match t.target {
            Some(To::Actor(a)) if !props.contains(&a) => Some(a),
            _ => None,
        }));
        gazers.extend((0..specs.len()).filter(|&i| specs[i]["gaze"] != J::Null));
        if let Some(&i) = gazers.iter().find(|&&i| specs[i]["look_at"] != J::Null) {
            return fail(&format!(
                "{}look_at: give gaze once: look_at or script/gaze",
                prefix(i)
            ));
        }

        let mut own = None;
        let table: &mut Marks = match marks {
            Some(m) => m,
            None => own.insert(Marks::default()),
        };
        let n = entries.len();
        let mut ends: Vec<Option<f64>> = vec![None; n];
        let mut items: Vec<Vec<Item>> = (0..n).map(|_| Vec::new()).collect();
        let mut targets: Vec<Vec<Option<To>>> = (0..n).map(|_| Vec::new()).collect();
        let (mut defined, mut walks, mut named) = (BTreeMap::new(), Vec::new(), Vec::new());
        let mut pending: Vec<usize> = (0..n).collect();
        while !pending.is_empty() {
            let mut still = Vec::new();
            for &k in &pending {
                let e = &entries[k];
                let prev = k.checked_sub(1).and_then(|p| ends[p]);
                let gap = e.j["gap_s"].opt_f(GAP_S)?;
                let key = ["at", "on"].into_iter().find(|key| e.j[*key] != J::Null);
                let base = match key {
                    Some(key) => {
                        let v = &e.j[key];
                        let bare_after = v.s().is_ok_and(|s| {
                            s == "after" || s.starts_with("after+") || s.starts_with("after-")
                        });
                        let field = format!("script[{k}].{key}");
                        let t = if bare_after && prev.is_none() && k > 0 {
                            None
                        } else {
                            crate::bind::try_time(v, table, prev, fps, &clock, &field)?
                        };
                        if let (Some(t), J::Str(_)) = (t, v) {
                            named.push((k, key, crate::bind::output_of(&clock, t, true)?));
                        }
                        t
                    }
                    None if k == 0 => Some(0.),
                    None => prev.map(|p| p + gap),
                };
                let Some(base) = base else {
                    still.push(k);
                    continue;
                };
                for (i, mut t) in std::mem::take(&mut timed[k]).into_iter().enumerate() {
                    let label = &labels[t.who];
                    let jitter = if e.list {
                        let u = crate::contract_types::fnv1a64(label.as_bytes()) % 2001;
                        (u as f64 / 1000. - 1.) * JITTER_S
                    } else {
                        0.
                    };
                    let start = (base + t.delay + jitter).max(0.);
                    if e.verb == Verb::Throw && e.j["timing"]["antic_s"] == J::Null {
                        // arm goals are per-frame samples: a release midway between two frames moves
                        // the hand over that frame along the swing tangent (the launch); the
                        // engine-timed wind-up takes up the difference (< 1 frame)
                        let rel = start + t.main;
                        let d = (((rel * fps - 0.5).ceil() + 0.5) / fps - rel).max(0.);
                        let antic = t.spec["timing"]["antic_s"].f()?;
                        t.spec["timing"]["antic_s"] = J::Num(antic + d);
                        t.main += d;
                        for m in &mut t.marks {
                            m.1 += d;
                        }
                        if let Some(c) = &mut t.contact {
                            c.1 += d;
                        }
                    }
                    let main_end = start + t.main;
                    let mut names = Vec::new();
                    if i == 0 {
                        names.push((e.id.clone(), start));
                        names.push((format!("{}:end", e.id), main_end));
                        for (suffix, off) in &t.marks {
                            names.push((format!("{}{suffix}", e.id), start + off));
                        }
                        ends[k] = Some(main_end);
                    }
                    if e.list {
                        names.push((format!("{}:{label}", e.id), start));
                        names.push((format!("{}:{label}:end", e.id), main_end));
                    }
                    // a prop thrown twice: `<prop>:contact` names the first throw
                    if let Some((name, off)) = t.contact.filter(|c| !defined.contains_key(&c.0)) {
                        names.push((name, start + off));
                    }
                    for (name, at) in names {
                        table.define(name.clone(), at, TimeClock::Actor)?;
                        defined.insert(name, at);
                    }
                    if let Some(w) = t.walk {
                        walks.push(Walk { t0: start, ..w });
                    }
                    targets[k].push(t.target);
                    items[k].push(Item {
                        id: if e.list {
                            format!("{}:{label}", e.id)
                        } else {
                            e.id.clone()
                        },
                        who: t.who,
                        verb: e.verb,
                        start,
                        main_end,
                        prop: e.prop,
                        spec: t.spec,
                        k,
                        launch: t.launch,
                    });
                    // the receiver's hand arrives with the giver's
                    if let Some(r) = receives[k].take() {
                        let r_start = (main_end - r.main).max(0.);
                        targets[k].push(r.target);
                        items[k].push(Item {
                            id: format!("{}:receive", e.id),
                            who: r.who,
                            verb: Verb::Reach,
                            start: r_start,
                            main_end: r_start + r.main,
                            prop: None,
                            spec: r.spec,
                            k,
                            launch: None,
                        });
                    }
                }
            }
            if still.len() == pending.len() {
                return unresolved(&entries, &still, &defined);
            }
            pending = still;
        }
        Ok(Some(Script {
            items: items.into_iter().flatten().collect(),
            marks: defined,
            pair,
            gaze: specs.iter().map(|s| s["gaze"].clone()).collect(),
            tuning: j["script_tuning"].clone(),
            clock,
            walks,
            targets: targets.into_iter().flatten().collect(),
            named,
        }))
    }

    /// Request boundary: writes the output-s time of every `script[k].at`/`on` that held a name.
    pub fn rewrite(&self, script: &mut J) {
        if let J::Arr(entries) = script {
            for &(k, key, t) in &self.named {
                entries[k][key] = J::Num(t);
            }
        }
    }

    /// Every `approach`, in script order.
    pub fn walks(&self) -> Vec<Walk> {
        self.walks.clone()
    }

    /// Output s of an actor-clock time.
    pub fn out_s(&self, t: f64) -> R<f64> {
        crate::bind::output_of(&self.clock, t, true)
    }
}

fn parse_entries<'a>(list: &'a [J], stage: &Stage, specs: &[&J]) -> R<Vec<Entry<'a>>> {
    let mut ids: BTreeMap<String, usize> = BTreeMap::new();
    let mut out = Vec::with_capacity(list.len());
    for (k, j) in list.iter().enumerate() {
        let f = format!("script[{k}]");
        let (who, list) = match &j["who"] {
            J::Arr(a) if !a.is_empty() => (
                a.iter()
                    .enumerate()
                    .map(|(i, w)| stage.actor(w.s()?, &format!("{f}.who[{i}]")))
                    .collect::<R<Vec<_>>>()?,
                true,
            ),
            J::Str(s) => (vec![stage.actor(s, &format!("{f}.who"))?], false),
            v => {
                return fail(&format!(
                    "{f}.who: expected an actor label or a list of labels, got {}",
                    v.got()
                ));
            }
        };
        let verb = match (&j["say"], &j["do"]) {
            (J::Str(_), J::Null) => Verb::Say,
            (J::Null, J::Str(s)) => DO
                .into_iter()
                .find(|v| v.name() == s.as_str())
                .map_or_else(
                    || {
                        let names: Vec<&str> = DO.iter().map(|v| v.name()).collect();
                        fail(&format!(
                            "{f}.do: '{s}' is not a verb; accepted: {}",
                            names.join(", ")
                        ))
                    },
                    Ok,
                )?,
            _ => return fail(&format!("{f}: give exactly one of say (text) or do (verb)")),
        };
        if j["at"] != J::Null && j["on"] != J::Null {
            return fail(&format!("{f}: give at or on, not both"));
        }
        if j["src"] != J::Null && j["on"] == J::Null {
            return fail(&format!(
                "{f}.src: a sound source times a reaction; give on"
            ));
        }
        if j["timing"] != J::Null && matches!(verb, Verb::Say | Verb::Approach | Verb::Hold) {
            return fail(&format!(
                "{f}.timing: {} has no action phases; say takes dur_s, rate_sps, pause_s; approach takes speed_mps",
                verb.name()
            ));
        }
        if j["dur_s"] != J::Null && verb == Verb::Hold {
            return fail(&format!("{f}.dur_s: hold is instant"));
        }
        if j["dur_s"] != J::Null && j["timing"]["act_s"] != J::Null {
            return fail(&format!(
                "{f}: give the action length once: dur_s or timing.act_s"
            ));
        }
        if j["dur_s"] != J::Null && j["speed_mps"] != J::Null {
            return fail(&format!("{f}: give dur_s or speed_mps, not both"));
        }
        if j["timing"]["hold_s"] != J::Null && j["hold_s"] != J::Null {
            return fail(&format!("{f}: give hold_s once: hold_s or timing.hold_s"));
        }
        let id = match &j["id"] {
            J::Null => format!("s{k}"),
            v => v.s()?.to_owned(),
        };
        if stage.labels.contains(&id) {
            return fail(&format!(
                "{f}.id: '{id}' is also an actor label; marks share one name space"
            ));
        }
        if let Some(other) = ids.insert(id.clone(), k) {
            return fail(&format!("{f}.id: '{id}' is also script[{other}].id"));
        }
        let prop = match &j["prop"] {
            J::Null if matches!(verb, Verb::Take | Verb::Give | Verb::Throw | Verb::Hold) => {
                return fail(&format!(
                    "{f}.prop: {} needs a prop (an actor label)",
                    verb.name()
                ));
            }
            J::Null => None,
            v => Some(stage.actor(v.s()?, &format!("{f}.prop"))?),
        };
        if verb == Verb::Approach
            && let Some(&a) = who.iter().find(|&&a| specs[a]["locomotion"] != J::Null)
        {
            return fail(&format!(
                "{f}: actor {} has locomotion; approach would replace it",
                stage.labels[a]
            ));
        }
        out.push(Entry {
            k,
            j,
            id,
            who,
            list,
            verb,
            prop,
        });
    }
    Ok(out)
}

/// `coverage.pair`, else the first two distinct speakers.
fn find_pair(j: &J, stage: &Stage, entries: &[Entry]) -> R<Option<[usize; 2]>> {
    if let J::Arr(p) = &j["coverage"]["pair"] {
        let pick = |i: usize| -> R<usize> {
            let v = p.get(i).ok_or("coverage.pair: expected two actor labels")?;
            stage.actor(v.s()?, &format!("coverage.pair[{i}]"))
        };
        return Ok(Some([pick(0)?, pick(1)?]));
    }
    let mut speakers = entries
        .iter()
        .filter(|e| e.verb == Verb::Say)
        .flat_map(|e| e.who.iter().copied());
    let Some(a) = speakers.next() else {
        return Ok(None);
    };
    Ok(speakers.find(|&b| b != a).map(|b| [a, b]))
}

/// Times one actor of one entry from the staged geometry; an approach moves the actor.
fn time_one(
    stage: &mut Stage,
    entries: &[Entry],
    e: &Entry,
    a: usize,
    pair: Option<[usize; 2]>,
    holding: &mut BTreeMap<(usize, usize), usize>,
) -> R<Timed> {
    let (j, k, verb) = (e.j, e.k, e.verb);
    let f = format!("script[{k}]");
    if (j["grasp"] != J::Null || j["free_fingers"] != J::Null)
        && !matches!(verb, Verb::Take | Verb::Hold)
    {
        return fail(&format!(
            "{f}: grasp and free_fingers apply to take and hold"
        ));
    }
    let mut spec = j.clone();
    let partner = pair.and_then(|[p, q]| {
        if p == a {
            Some(q)
        } else if q == a {
            Some(p)
        } else {
            None
        }
    });
    let to = match &j["to"] {
        J::Null => {
            let default = match verb {
                // the most recent other speaker; for the first line, the next one
                Verb::Say => {
                    let other = |x: &&Entry| x.verb == Verb::Say && x.who.iter().any(|&w| w != a);
                    let pick = |x: &Entry| x.who.iter().copied().find(|&w| w != a);
                    entries[..k]
                        .iter()
                        .rev()
                        .find(other)
                        .or_else(|| entries[k + 1..].iter().find(other))
                        .and_then(pick)
                        .or(partner)
                }
                Verb::Take => e.prop,
                Verb::Reach => e.prop.or(partner),
                Verb::Approach | Verb::Hold => None,
                _ => partner,
            };
            if let Some(d) = default {
                spec["to"] = st(&stage.labels[d]);
            }
            default.map(To::Actor)
        }
        v => Some(stage.parse_to(v, &format!("{f}.to"))?),
    };
    if to.is_none()
        && matches!(
            verb,
            Verb::Look
                | Verb::TurnTo
                | Verb::Point
                | Verb::Give
                | Verb::Throw
                | Verb::Approach
                | Verb::Reach
        )
    {
        return fail(&format!(
            "{f}.to: {} needs a target: an actor label, \"label:bone\" or [x,y,z]",
            verb.name()
        ));
    }
    let me = stage.pose(a);
    let tp = to.map(|t| target_point(t, aim_of(verb, t, e.prop), &|i| stage.pose(i)));

    // reaction to a mark: latency, sound travel, effort from the received level
    let mut delay = 0.;
    let mut level_effort = None;
    if j["on"] != J::Null {
        let latency = j["latency_s"].opt_f(match verb {
            Verb::Startle | Verb::Recoil => 0.10,
            Verb::Look | Verb::TurnTo => 0.25,
            _ => 0.20,
        })?;
        let src = &j["src"];
        let dist = match &src["pos"] {
            J::Null => None,
            v => {
                let p = match crate::bind::parse_pos(v, &format!("{f}.src.pos"))? {
                    crate::bind::Pos::At(p) => p,
                    crate::bind::Pos::Bound(b) => {
                        let o = stage.pose(b.actor);
                        crate::bind::point(&b, &o.w, o.place, None)
                    }
                };
                Some((p - me.head()).len())
            }
        };
        delay = latency + dist.map_or(0., |d| d / SOUND_MPS);
        spec["latency_s"] = J::Num(delay);
        if matches!(verb, Verb::Startle | Verb::Recoil) {
            level_effort = Some(match (src["level_db"].f(), dist) {
                (Ok(db), Some(d)) => ((db - 20. * d.max(1.).log10() - 50.) / 40.).clamp(0.15, 1.),
                _ => 0.6,
            });
        }
    }
    let row = verbs::row(verb);
    let e0 = row.map_or(0.5, |r| r.e0);
    let effort = match &j["effort"] {
        J::Null => match verb {
            Verb::Say => match j["delivery"].s().unwrap_or("talk") {
                "shout" => 0.8,
                "whisper" => 0.2,
                _ => 0.5,
            },
            _ => level_effort.unwrap_or(e0),
        },
        v => v.f()?,
    };
    spec["effort"] = J::Num(effort);
    let speed = j["speed"].opt_f(1.)?;

    let side = if verb.uses_arm() {
        let held = e.prop.and_then(|p| holding.get(&(a, p)).copied());
        let lateral = tp.map_or(1, |p| {
            let right = me.facing()[1];
            usize::from((p - me.chest()).dot(right) >= 0.)
        });
        let default = match verb {
            Verb::Throw | Verb::Give | Verb::Hold => held.unwrap_or(lateral),
            _ => lateral,
        };
        let side = stage.side(a, e, default)?;
        if let Some(s) = side {
            spec["side"] = st(side_name(s));
            if let Some(p) = e.prop {
                match verb {
                    Verb::Take | Verb::Hold => {
                        holding.insert((a, p), s);
                    }
                    Verb::Give | Verb::Throw => {
                        holding.remove(&(a, p));
                        if let (Verb::Give, Some(To::Bone(receiver, bone))) = (verb, to) {
                            let body = stage.pose(receiver).body;
                            for side in 0..2 {
                                if body.role(&format!("hand.{}", side_name(side))) == Some(bone) {
                                    holding.insert((receiver, p), side);
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        side
    } else {
        None
    };
    let limb = |drive| me.limb(drive, side);
    let arm_l = limb(Drive::Arm);

    let mut walk = None;
    let mut hold = opt_num(&j["hold_s"])?;
    let (mut p, limb_m, shape, default_hold) = match verb {
        Verb::Say => {
            let line = speech::Line::new(
                j["say"].s()?,
                effort,
                opt_num(&j["rate_sps"])?,
                j["pause_s"].opt_f(1.)?,
                opt_num(&j["dur_s"])?,
            );
            (fixed(line.dur), limb(Drive::Head), Shape::Line(line), 0.)
        }
        Verb::Look | Verb::TurnTo => {
            let (head, front) = (me.head(), me.facing()[0]);
            let turn = angle_deg(front, tp.map_or(front, |t| t - head));
            let act = 0.05 + (0.25 + 0.004 * turn) * effort_k(effort) / effort_k(0.5) / speed;
            // look holds until the next gaze key (w3g 2.2)
            let hold = match verb {
                Verb::Look => f64::INFINITY,
                _ => row.map_or(0., |r| r.hold_s),
            };
            (fixed(act), limb(Drive::Head), Shape::Gaze, hold)
        }
        Verb::Point
        | Verb::Beckon
        | Verb::WaveOff
        | Verb::Shout
        | Verb::Startle
        | Verb::Recoil
        | Verb::Nod
        | Verb::Shake => {
            let r = row.expect("every verb but say has a table row");
            let cycles = match r.count {
                0 => None,
                c => {
                    let n = j["count"].opt_u(c as usize)?;
                    spec["count"] = num(n);
                    Some(n as u32)
                }
            };
            let l = limb(r.drive);
            let mut p = phases(r.t_base, l, r.drive.ref_m(), effort, e0, speed, r.antic);
            p.act_s *= cycles.unwrap_or(1) as f64;
            (p, l, Shape::Gesture { cycles }, r.hold_s)
        }
        Verb::Reach | Verb::Take | Verb::Give => {
            // hand from hanging below the shoulder to the target, clamped to reach; T = 1.875·d/v
            let s = side.unwrap_or(1);
            let sh = me.shoulder(s);
            let reach = me.reach(s);
            let goal = tp.map_or(sh, |t| sh + (t - sh).unit() * (t - sh).len().min(reach));
            let d = (goal - (sh - V::Y * reach)).len();
            let t = 1.875 * d / (0.8 + 1.6 * effort);
            (
                phases(t, arm_l, arm_l, effort, effort, speed, true),
                arm_l,
                Shape::Contact,
                row.map_or(0., |r| r.hold_s),
            )
        }
        Verb::Throw => {
            // wind-up behind the shoulder, release at mid-swing, follow-through to the opposite hip;
            // swing time from the planned launch speed (w3g 2.2, 2.6)
            let s = side.unwrap_or(1);
            let sh = me.shoulder(s);
            let front = me.facing()[0];
            let target = tp.unwrap_or(sh + front);
            let hip = me.body.legs[1 - s]
                .as_ref()
                .and_then(|l| l.upper)
                .map_or_else(|| me.pelvis(), |b| me.bone(b));
            let [wind, release] =
                verbs::throw_points(sh, front, V::Y, (target - sh).unit(), arm_l, stage.throw_l);
            let path = (release - wind).len() + (hip - release).len();
            let flight_s = handling::flight_time(flat(target - release).len(), effort);
            let recv = match to {
                Some(To::Actor(k) | To::Bone(k, _)) => Some(k),
                _ => None,
            };
            let at = |i: usize| (stage.models[i], stage.places[i]);
            let launch = handling::plan_throw(
                &spec,
                k,
                &e.id,
                e.prop.map(at),
                recv.map(at),
                release,
                target,
                flight_s,
                stage.fps,
                stage.dry,
            )?;
            let swing = 1.875 * path / launch.len().max(1e-6);
            let wind_s = phases(
                row.map_or(0., |r| r.t_base),
                arm_l,
                Drive::Arm.ref_m(),
                effort,
                e0,
                speed,
                false,
            )
            .act_s;
            let mut p = phases(swing, arm_l, arm_l, effort, effort, 1., true);
            p.antic_s = wind_s;
            (
                p,
                arm_l,
                Shape::Throw { flight_s, launch },
                row.map_or(0., |r| r.hold_s),
            )
        }
        Verb::Hold => (fixed(0.), arm_l, Shape::Instant, 0.),
        Verb::Approach => {
            let from = me.pelvis();
            let target = tp.unwrap_or(from);
            let stop_name = st("social");
            let stop = crate::staging::distance(
                if j["stop"] == J::Null {
                    &stop_name
                } else {
                    &j["stop"]
                },
                &format!("{f}.stop"),
            )?;
            let span = flat(target - from);
            let dir = if span.len() > 1e-9 {
                span.unit()
            } else {
                me.facing()[0]
            };
            let goal = flat(target) - dir * stop;
            let dist = (goal - flat(from)).len();
            let (act, speed_mps) = match opt_num(&j["dur_s"])? {
                Some(d) => (d, dist / d),
                None => {
                    let v = j["speed_mps"].opt_f(WALK_MPS)?;
                    (dist / v, v)
                }
            };
            spec["speed_mps"] = J::Num(speed_mps);
            let end_yaw_deg = yaw_deg(dir);
            walk = Some(Walk {
                actor: a,
                t0: 0.,
                goal: [goal.0, goal.2],
                end_yaw_deg,
                speed_mps,
            });
            let l = limb(Drive::Body);
            // later items see the actor at the stop point, facing the target
            let turn = crate::shot_beats::yaw_q(end_yaw_deg - yaw_deg(me.facing()[0]));
            let place = stage.places[a];
            let pivot = V(from.0, 0., from.2);
            let moved = V(goal.0 - from.0, 0., goal.2 - from.2);
            stage.places[a] = M(
                place.0.map(|ax| turn.rot(ax)),
                turn.rot(place.1 - pivot) + pivot + moved,
            );
            (fixed(act), l, Shape::Walk, 0.)
        }
    };
    let timing = &j["timing"];
    p.antic_s = timing["antic_s"].opt_f(p.antic_s)?;
    p.act_s = match opt_num(&j["dur_s"])? {
        Some(d) => d,
        None => timing["act_s"].opt_f(p.act_s)?,
    };
    p.settle_s = timing["settle_s"].opt_f(p.settle_s)?;
    if let Some(h) = opt_num(&timing["hold_s"])? {
        hold = Some(h);
    }
    let hold = hold.unwrap_or(default_hold);
    spec["limb_m"] = J::Num(limb_m);
    spec["timing"] = obj([
        ("antic_s", J::Num(p.antic_s)),
        ("act_s", J::Num(p.act_s)),
        ("hold_s", J::Num(hold)),
        ("settle_s", J::Num(p.settle_s)),
    ]);

    let action_end = p.antic_s + p.act_s;
    let mut marks = Vec::new();
    let mut contact = None;
    let mut launch = None;
    let main = match shape {
        Shape::Line(line) => {
            if !line.words.is_empty() {
                marks.push((":peak".to_owned(), line.peak()));
            }
            for (i, w) in line.words.iter().enumerate() {
                marks.push((format!(":w{i}"), w.0));
            }
            line.dur
        }
        Shape::Gaze => p.act_s,
        Shape::Gesture { cycles } => {
            let peak = cycles.map_or(action_end, |n| p.antic_s + 0.5 * p.act_s / n.max(1) as f64);
            marks.push((":peak".to_owned(), peak));
            action_end
        }
        Shape::Contact => {
            marks.push((":contact".to_owned(), action_end));
            action_end
        }
        Shape::Throw {
            flight_s,
            launch: v,
        } => {
            launch = Some(v);
            let release = p.antic_s + 0.5 * p.act_s;
            marks.push((":release".to_owned(), release));
            if let Some(prop) = e.prop {
                contact = Some((
                    format!("{}:contact", stage.labels[prop]),
                    release + flight_s,
                ));
            }
            release
        }
        Shape::Walk => {
            marks.push((":arrive".to_owned(), p.act_s));
            p.act_s
        }
        Shape::Instant => 0.,
    };
    Ok(Timed {
        who: a,
        spec,
        main,
        marks,
        delay,
        walk,
        contact,
        launch,
        target: to,
    })
}

/// The receiver's half of a `give` (`<id>:receive`, a reach): without its own `take` of the prop,
/// the receiver reaches for the giver's hand (the character contacts put the palms together),
/// timed from the staged poses to arrive with it at the give's main-phase end, so the prop changes
/// hands where both hands are instead of jumping to a hand that never came.
/// The receiving side is the bone the give names, else the side facing the giver's hand; later
/// items of the receiver default to that hand. None when there is nobody to receive or no arm.
fn receive(
    stage: &Stage,
    entries: &[Entry],
    e: &Entry,
    give: &Timed,
    holding: &mut BTreeMap<(usize, usize), usize>,
) -> R<Option<Timed>> {
    let (r, bone) = match give.target {
        Some(To::Actor(r)) => (r, None),
        Some(To::Bone(r, b)) => (r, Some(b)),
        _ => return Ok(None),
    };
    let taken = |x: &Entry| x.verb == Verb::Take && x.prop == e.prop && x.who.contains(&r);
    if r == give.who || entries.iter().any(taken) {
        return Ok(None);
    }
    let gs = match give.spec["side"].s() {
        Ok("L") => 0,
        Ok("R") => 1,
        _ => return Ok(None),
    };
    let (g, me) = (stage.pose(give.who), stage.pose(r));
    let Some([.., g_hand]) = g.arm(gs) else {
        return Ok(None);
    };
    // where the giving hand stops (verbs Hand::Give, staged poses): toward the bone it names, else
    // the receiver's head (eye midpoint), as the give's aim reads its `to`
    let to = target_point(give.target.unwrap_or(To::Actor(r)), Aim::Head, &|i| {
        stage.pose(i)
    });
    let sh = g.shoulder(gs);
    let [share, most] = stage.give_l;
    let dir = (to - sh).unit();
    let wrist = sh + dir * ((to - sh).len() * share).min(most * g.reach(gs));
    let hand_len = |p: &Pose, s: usize| (p.arm_len(s) - p.reach(s)).max(0.);
    let side = bone
        .and_then(|b| (0..2).find(|&s| me.arm(s).is_some_and(|[.., h]| h == b)))
        .unwrap_or_else(|| usize::from((wrist - me.chest()).dot(me.facing()[1]) >= 0.));
    if me.arm(side).is_none() {
        return Ok(None);
    }
    // palm on palm (each palm about half a hand past its wrist): where the reach is timed to go
    let meet = wrist + dir * (0.5 * (hand_len(&g, gs) + hand_len(&me, side)));
    let effort = give.spec["effort"].f()?;
    let (rsh, reach) = (me.shoulder(side), me.reach(side));
    let goal = rsh + (meet - rsh).unit() * (meet - rsh).len().min(reach);
    let d = (goal - (rsh - V::Y * reach)).len();
    let arm_l = me.limb(Drive::Arm, Some(side));
    let p = phases(
        1.875 * d / (0.8 + 1.6 * effort),
        arm_l,
        arm_l,
        effort,
        effort,
        1.,
        true,
    );
    if let Some(prop) = e.prop {
        holding.insert((r, prop), side);
    }
    let mut spec = obj([
        ("who", st(&stage.labels[r])),
        ("do", st("reach")),
        (
            "to",
            st(&format!(
                "{}:hand.{}",
                stage.labels[give.who],
                side_name(gs)
            )),
        ),
        ("side", st(side_name(side))),
        ("effort", J::Num(effort)),
        ("receives", st(&e.id)),
    ]);
    spec["limb_m"] = J::Num(arm_l);
    spec["timing"] = obj([
        ("antic_s", J::Num(p.antic_s)),
        ("act_s", J::Num(p.act_s)),
        ("hold_s", J::Num(0.)),
        ("settle_s", J::Num(p.settle_s)),
    ]);
    Ok(Some(Timed {
        who: r,
        spec,
        main: p.antic_s + p.act_s,
        marks: Vec::new(),
        delay: 0.,
        walk: None,
        contact: None,
        launch: None,
        target: Some(To::Bone(give.who, g_hand)),
    }))
}

fn unresolved<T>(entries: &[Entry], still: &[usize], defined: &BTreeMap<String, f64>) -> R<T> {
    let (k, key) = still
        .iter()
        .find_map(|&k| {
            ["at", "on"]
                .into_iter()
                .find(|key| entries[k].j[*key].s().is_ok())
                .map(|key| (k, key))
        })
        .unwrap_or((still[0], "at"));
    let expr = entries[k].j[key].s().unwrap_or("");
    let note = if expr.contains(":floor") {
        " (<prop>:floor is measured while the shot runs, after the script is timed)"
    } else {
        ""
    };
    let names: Vec<&str> = defined.keys().map(String::as_str).take(40).collect();
    fail(&format!(
        "script[{k}].{key}: '{expr}' is not defined (unknown mark or a cycle){note}; script marks: {}",
        if names.is_empty() {
            "none".to_owned()
        } else {
            names.join(", ")
        }
    ))
}

/// The cast as `animate`, `handling`, `coverage` read it (PLAN I6).
pub(crate) struct CastRef<'a> {
    pub label: &'a str,
    pub model: &'a Model,
    pub timeline: &'a Timeline,
}

pub struct ActorPerf {
    pub layer: Option<Layer>,
    pub gaze: Option<GazeTrack>,
    pub ik: Vec<IkGoal>,
}

fn columns(cols: &[&str], rows: Vec<J>) -> J {
    obj([
        ("cols", arr(cols.iter().map(|c| st(c)))),
        ("rows", arr(rows)),
    ])
}

/// Per actor (index = cast index): its verb layer, arm IK goals and gaze track; and `result.acting`
/// {items, lines, gaze, roles}. `items.gaze_err_deg`/`hand_err_m` stay null until `measure`.
pub(crate) fn animate(
    script: &Script,
    cast: &[CastRef],
    fps: f64,
    end: usize,
) -> R<(Vec<ActorPerf>, J)> {
    let mut perfs = Vec::with_capacity(cast.len());
    let mut gaze_rows = Vec::new();
    for a in 0..cast.len() {
        let (layer, ik) = verbs::perform(script, a, cast, fps, end)?;
        let (gaze, rows) = gaze::track(script, a, cast, fps, end, &script.gaze[a], layer.as_ref())?;
        gaze_rows.extend(rows);
        perfs.push(ActorPerf { layer, gaze, ik });
    }
    let mut items = Vec::with_capacity(script.items.len());
    let mut lines = Vec::new();
    for it in &script.items {
        let s = &it.spec;
        let t = &s["timing"];
        let hold = t["hold_s"].f()?;
        items.push(arr([
            st(&it.id),
            st(cast[it.who].label),
            st(it.verb.name()),
            J::Num(round2(script.out_s(it.start)?)),
            J::Num(round2(t["antic_s"].f()?)),
            J::Num(round2(t["act_s"].f()?)),
            if hold.is_finite() {
                J::Num(round2(hold))
            } else {
                J::Null
            },
            J::Num(round2(t["settle_s"].f()?)),
            J::Num(round2(s["effort"].f()?)),
            s["to"].clone(),
            J::Null,
            J::Null,
        ]));
        if let Some(line) = it.line() {
            let c = &cast[it.who];
            lines.push(arr([
                st(&it.id),
                st(c.label),
                J::Num(round2(script.out_s(it.start)?)),
                J::Num(round2(script.out_s(it.main_end)?)),
                num(line.units.len()),
                J::Num(round1(line.rate())),
                num(line.words.len()),
                st(speech::jaw_source(c.model, &c.timeline.body).name()),
            ]));
        }
    }
    let actors: BTreeSet<usize> = script.items.iter().map(|it| it.who).collect();
    let roles: Vec<J> = actors
        .into_iter()
        .filter_map(|a| {
            let c = &cast[a];
            let missing = missing_roles(c.model, &c.timeline.body);
            (!missing.is_empty()).then(|| arr([st(c.label), st(&missing.join(","))]))
        })
        .collect();
    let mut acting = obj([(
        "items",
        columns(
            &[
                "id",
                "who",
                "verb",
                "t",
                "antic_s",
                "act_s",
                "hold_s",
                "settle_s",
                "e",
                "target",
                "gaze_err_deg",
                "hand_err_m",
            ],
            items,
        ),
    )]);
    if !lines.is_empty() {
        acting["lines"] = columns(
            &["id", "who", "start", "end", "units", "rate", "beats", "jaw"],
            lines,
        );
    }
    if !gaze_rows.is_empty() {
        acting["gaze"] = columns(
            &["who", "from_s", "to_s", "target", "mode", "body_turn_deg"],
            gaze_rows,
        );
    }
    if !roles.is_empty() {
        acting["roles"] = columns(&["who", "missing"], roles);
    }
    Ok((perfs, acting))
}

/// Roles the acting primitives use that the body lacks (each falls back as w3g 2.2-2.4 says).
fn missing_roles(m: &Model, body: &Body) -> Vec<&'static str> {
    let arms: Vec<&crate::body::Limb> = body.arms.iter().flatten().collect();
    let mut missing = Vec::new();
    if body.eyes.iter().all(Option::is_none) {
        missing.push("eye");
    }
    if matches!(speech::jaw_source(m, body), speech::Jaw::Missing) {
        missing.push("jaw");
    }
    if arms.iter().any(|l| l.girdle.is_none()) {
        missing.push("clavicle");
    }
    if body.fingers.is_empty() {
        missing.push("finger");
    }
    for (side, name) in [(0, "arm.L"), (1, "arm.R")] {
        if body.arms[side].as_ref().and_then(|l| l.chain()).is_none() {
            missing.push(name);
        }
    }
    missing
}

/// After the performances are installed: `items.gaze_err_deg` = angle between the head (eyes when
/// present) forward and the target at the main-phase end; `items.hand_err_m` = wrist to the verb's
/// hand goal (point: shoulder + 0.95·reach toward the target; reach/take: the target clamped to
/// reach; give: halfway, at most 0.9·reach) at main-phase end + settle_s.
pub(crate) fn measure(script: &Script, cast: &[CastRef], acting: &mut J) {
    let J::Arr(rows) = &mut acting["items"]["rows"] else {
        return;
    };
    for ((row, it), to) in rows.iter_mut().zip(&script.items).zip(&script.targets) {
        let (J::Arr(cells), Some(to)) = (row, to) else {
            continue;
        };
        let pose_at = |i: usize, t: f64| {
            let c = &cast[i];
            let (w, place) = c.timeline.at(c.model, t);
            Pose {
                m: c.model,
                body: &c.timeline.body,
                w,
                place,
            }
        };
        let aim = aim_of(it.verb, *to, it.prop);
        if !matches!(it.verb, Verb::Approach | Verb::Hold) {
            let me = pose_at(it.who, it.main_end);
            let tp = target_point(*to, aim, &|i| pose_at(i, it.main_end));
            if let Some(err) = gaze_err(&me, tp) {
                cells[10] = J::Num(round1(err));
            }
        }
        let side = match it.spec["side"].s() {
            Ok("L") => Some(0),
            Ok("R") => Some(1),
            _ => None,
        };
        if let (Some(s), Verb::Point | Verb::Reach | Verb::Take | Verb::Give) = (side, it.verb) {
            // the hand is measured where it lands: after the overshoot settles, before the hold ends
            let t = it.main_end + it.spec["timing"]["settle_s"].f().unwrap_or(0.);
            let me = pose_at(it.who, t);
            let tp = target_point(*to, aim, &|i| pose_at(i, t));
            if let Some([u, l, e]) = me.arm(s) {
                let sh = me.bone(u);
                // shoulder-to-wrist chain, as the verb goals use it
                let reach = (me.bone(l) - sh).len() + (me.bone(e) - me.bone(l)).len();
                let len = match it.verb {
                    Verb::Point => 0.95 * reach,
                    Verb::Give => (0.5 * (tp - sh).len()).min(0.9 * reach),
                    _ => (tp - sh).len().min(reach),
                };
                cells[11] = J::Num(round2((me.bone(e) - (sh + (tp - sh).unit() * len)).len()));
            }
        }
    }
}

fn gaze_err(p: &Pose, target: V) -> Option<f64> {
    let head = p.body.head?;
    let eyes: Vec<usize> = p.body.eyes.iter().flatten().copied().collect();
    let bones = if eyes.is_empty() { vec![head] } else { eyes };
    let (origin, fwd) = bones
        .iter()
        .fold((V::default(), V::default()), |(o, f), &b| {
            (
                o + p.bone(b),
                f + p.place.dir(p.body.carried(p.m, &p.w, b)[0]).unit(),
            )
        });
    Some(angle_deg(fwd, target - origin * (1. / bones.len() as f64)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verb_names_round_trip() {
        for v in DO {
            assert_eq!(DO.into_iter().find(|x| x.name() == v.name()), Some(v));
        }
        assert_eq!(Verb::Say.name(), "say");
    }

    #[test]
    fn yaw_follows_engine_convention() {
        assert!((yaw_deg(V(1., 0., 0.)) - 90.).abs() < 1e-12);
        assert!(yaw_deg(V(0., 0., 1.)).abs() < 1e-12);
    }
}
