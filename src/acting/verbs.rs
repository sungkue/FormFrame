//! Verbs (w3g 2.2): each `do` item expands into channels of one additive layer (rotations of roles in the
//! character frame, root/chest offsets), arm IK goals, and the speech beats, breath and jaw of `say` lines.
//! Character frame = `Body::heading` of the pose: pitch + bows forward, yaw + turns toward the character's left
//! (a table yaw + means "toward the target", see `Yaw`), roll + lowers the right side.
use super::{CastRef, Item, Script, Verb, speech, timing};
use crate::{
    R,
    body::Body,
    fail,
    json::*,
    kinematics::{axis, turn},
    math::*,
    model::{Model, World},
    motion_diff::round2,
    shot_beats::{IkGoal, Track},
};
use std::collections::BTreeMap;

/// Driving chain of a verb; its rest length L against `ref_m` scales the timing (`timing::phases`).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Drive {
    Arm,
    Head,
    Body,
}
impl Drive {
    /// Adult reference lengths (m): arm = upper + fore + hand, head = 2 x neck-to-head, body = pelvis height.
    pub fn ref_m(self) -> f64 {
        match self {
            Drive::Arm => 0.60,
            Drive::Head => 0.25,
            Drive::Body => 0.95,
        }
    }
    fn name(self) -> &'static str {
        match self {
            Drive::Arm => "arm",
            Drive::Head => "head",
            Drive::Body => "body",
        }
    }
}

/// Body part a table channel moves (`script[].pose` keys: chest, head, clavicle).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Role {
    Chest,
    /// Neck bones 0.4 (split evenly), head 0.6; the head alone without a neck.
    Head,
    /// Roll + raises that shoulder, yaw + carries it forward (mirrored on the right side).
    Clavicle,
    /// Pelvis translation (offsets only).
    Root,
}

/// Sign rule of a table yaw.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Yaw {
    /// As written (+ = character left).
    Raw,
    /// + = toward the target, at most the target bearing; - = away from it.
    Target,
    /// + = carries the working arm's shoulder forward.
    Arm,
}

/// Hand path of an arm verb, solved as an IK goal on the arm chain [upper, lower, hand]; distances are the
/// `Tuning` *_l keys in chain lengths L.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Hand {
    None,
    /// shoulder + d * point_l
    Point,
    /// chest-front beckon_l far <-> near per cycle
    Beckon,
    /// chest-front (anticipation) -> lateral-out (wave_off_l)
    WaveOff,
    /// d (horizontal) at chest height (shout_l)
    Shout,
    /// both hands chest-front (guard_l)
    Guard,
    /// the target point
    Reach,
    /// toward the receiver's chest (give_l)
    Give,
    /// wind-up -> release at mid-swing toward the target -> opposite hip (throw_l)
    Throw,
}

/// One row of the verb table (`tool preset acting_verb <name>`). Peaks are [pitch, yaw, roll] deg at
/// amp 1, e 0.5; every channel and offset scales with amp * (0.5 + e).
pub struct VerbRow {
    pub verb: Verb,
    pub e0: f64,
    /// s at L = L_ref and e = e0; 0 = timed elsewhere (gaze model, walk, reach geometry, handling).
    pub t_base: f64,
    pub drive: Drive,
    pub antic: bool,
    /// Cycles of `t_base` each (0 = one phased action).
    pub count: u32,
    pub hold_s: f64,
    /// Both arms / clavicles (else the item's `side`).
    pub both_arms: bool,
    alternate: bool,
    yaw: Yaw,
    hand: Hand,
    peak: &'static [(Role, [f64; 3])],
    /// Empty = -antic_amp x peak.
    antic_pose: &'static [(Role, [f64; 3])],
    /// The anticipation pose scales with e instead of 0.5 + e (throw wind-up "-25e").
    antic_by_e: bool,
    /// [toward the target (front without one), up] in actor heights H.
    shift: &'static [(Role, [f64; 2])],
    antic_shift: &'static [(Role, [f64; 2])],
}

const BASE: VerbRow = VerbRow {
    verb: Verb::Look,
    e0: 0.5,
    t_base: 0.,
    drive: Drive::Arm,
    antic: true,
    count: 0,
    hold_s: 0.,
    both_arms: false,
    alternate: false,
    yaw: Yaw::Target,
    hand: Hand::None,
    peak: &[],
    antic_pose: &[],
    antic_by_e: false,
    shift: &[],
    antic_shift: &[],
};
const STARTLE: &[(Role, [f64; 3])] = &[
    (Role::Clavicle, [0., 0., 10.]),
    (Role::Chest, [-10., 0., 0.]),
    (Role::Head, [-8., 0., 0.]),
];
/// w3g 2.2 verb table.
static ROWS: [VerbRow; 16] = [
    VerbRow {
        drive: Drive::Head,
        antic: false,
        hold_s: f64::INFINITY,
        ..BASE
    },
    VerbRow {
        verb: Verb::TurnTo,
        drive: Drive::Head,
        antic: false,
        hold_s: 1.2,
        ..BASE
    },
    VerbRow {
        verb: Verb::Point,
        t_base: 0.35,
        hold_s: 0.8,
        peak: &[(Role::Chest, [0., 20., 0.]), (Role::Clavicle, [0., 0., 6.])],
        hand: Hand::Point,
        ..BASE
    },
    VerbRow {
        verb: Verb::Beckon,
        e0: 0.4,
        t_base: 0.30,
        count: 2,
        peak: &[(Role::Head, [5., 0., 0.])],
        hand: Hand::Beckon,
        ..BASE
    },
    VerbRow {
        verb: Verb::WaveOff,
        t_base: 0.30,
        hold_s: 0.3,
        peak: &[(Role::Head, [0., -15., 0.]), (Role::Chest, [0., -8., 0.])],
        hand: Hand::WaveOff,
        ..BASE
    },
    VerbRow {
        verb: Verb::Shout,
        e0: 0.8,
        t_base: 0.25,
        drive: Drive::Body,
        peak: &[(Role::Chest, [12., 0., 0.]), (Role::Head, [6., 0., 0.])],
        antic_pose: &[(Role::Chest, [-6., 0., 0.])],
        antic_shift: &[(Role::Chest, [0., 0.01])],
        hand: Hand::Shout,
        ..BASE
    },
    VerbRow {
        verb: Verb::Startle,
        e0: 0.6,
        t_base: 0.12,
        drive: Drive::Body,
        antic: false,
        hold_s: 0.3,
        both_arms: true,
        peak: STARTLE,
        shift: &[(Role::Root, [0., -0.035])],
        hand: Hand::Guard,
        ..BASE
    },
    VerbRow {
        verb: Verb::Recoil,
        e0: 0.7,
        t_base: 0.15,
        drive: Drive::Body,
        antic: false,
        hold_s: 0.3,
        both_arms: true,
        peak: STARTLE,
        shift: &[(Role::Root, [-0.05, 0.])],
        ..BASE
    },
    VerbRow {
        verb: Verb::Nod,
        e0: 0.4,
        t_base: 0.20,
        drive: Drive::Head,
        count: 2,
        peak: &[(Role::Head, [12., 0., 0.])],
        ..BASE
    },
    VerbRow {
        verb: Verb::Shake,
        e0: 0.4,
        t_base: 0.17,
        drive: Drive::Head,
        count: 3,
        alternate: true,
        yaw: Yaw::Raw,
        peak: &[(Role::Head, [0., 15., 0.])],
        ..BASE
    },
    VerbRow {
        verb: Verb::Reach,
        e0: 0.4,
        hold_s: 0.2,
        hand: Hand::Reach,
        ..BASE
    },
    VerbRow {
        verb: Verb::Take,
        e0: 0.4,
        hold_s: 0.2,
        hand: Hand::Reach,
        ..BASE
    },
    VerbRow {
        verb: Verb::Give,
        e0: 0.4,
        hold_s: 0.2,
        hand: Hand::Give,
        ..BASE
    },
    VerbRow {
        verb: Verb::Throw,
        e0: 0.6,
        t_base: 0.35,
        hold_s: 0.2,
        yaw: Yaw::Arm,
        peak: &[(Role::Chest, [0., 20., 0.])],
        antic_pose: &[(Role::Chest, [0., -25., 0.])],
        antic_by_e: true,
        antic_shift: &[(Role::Root, [-0.03, 0.])],
        hand: Hand::Throw,
        ..BASE
    },
    VerbRow {
        verb: Verb::Hold,
        antic: false,
        ..BASE
    },
    VerbRow {
        verb: Verb::Approach,
        drive: Drive::Body,
        antic: false,
        ..BASE
    },
];

/// The table row of a verb (`Say` has none: speech is w3g 2.3).
pub fn row(v: Verb) -> Option<&'static VerbRow> {
    ROWS.iter().find(|r| r.verb == v)
}
/// Verb names listed by `tool preset acting_verb`.
pub fn preset_names() -> Vec<&'static str> {
    ROWS.iter().map(|r| r.verb.name()).collect()
}
/// `tool preset acting_verb <name>`: the verb's table row as data.
pub fn preset(name: &str) -> Option<J> {
    let r = ROWS.iter().find(|r| r.verb.name() == name)?;
    let poses = |p: &[(Role, [f64; 3])]| {
        J::Obj(
            p.iter()
                .map(|(role, x)| (role_name(*role).to_string(), nums(*x)))
                .collect(),
        )
    };
    let shifts = |p: &[(Role, [f64; 2])]| {
        J::Obj(
            p.iter()
                .map(|(role, x)| (role_name(*role).to_string(), nums(*x)))
                .collect(),
        )
    };
    let timed_by = match r.verb {
        Verb::Look | Verb::TurnTo => "gaze",
        Verb::Reach | Verb::Take | Verb::Give => "reach: T = 1.875 d / (0.8 + 1.6 e)",
        Verb::Throw => "wind-up t_base_s; swing T = 1.875 path_m / launch_mps",
        Verb::Approach => "walk",
        Verb::Hold => "instant",
        _ => "t_base_s",
    };
    Some(obj([
        ("verb", st(r.verb.name())),
        ("e0", J::Num(r.e0)),
        ("t_base_s", J::Num(r.t_base)),
        ("timed_by", st(timed_by)),
        ("drive", st(r.drive.name())),
        ("l_ref_m", J::Num(r.drive.ref_m())),
        ("antic", J::Bool(r.antic)),
        ("count", num(r.count as usize)),
        (
            "hold_s",
            if r.hold_s.is_finite() {
                J::Num(r.hold_s)
            } else {
                J::Null
            },
        ),
        ("both_arms", J::Bool(r.both_arms)),
        ("peak_deg", poses(r.peak)),
        ("antic_deg", poses(r.antic_pose)),
        (
            "antic_scale",
            st(if r.antic_by_e { "amp*e" } else { "amp*(0.5+e)" }),
        ),
        ("shift_h", shifts(r.shift)),
        ("antic_shift_h", shifts(r.antic_shift)),
        ("hand", st(&format!("{:?}", r.hand).to_lowercase())),
    ]))
}
fn role_name(r: Role) -> &'static str {
    match r {
        Role::Chest => "chest",
        Role::Head => "head",
        Role::Clavicle => "clavicle",
        Role::Root => "root",
    }
}

/// A tuning value: one number or a fixed-length list of numbers.
trait Val: Copy {
    fn read(v: &J) -> R<Self>;
    fn json(self) -> J;
}
impl Val for f64 {
    fn read(v: &J) -> R<f64> {
        v.f()
    }
    fn json(self) -> J {
        J::Num(self)
    }
}
impl<const N: usize> Val for [f64; N] {
    fn read(v: &J) -> R<Self> {
        v.numbers::<N>()
    }
    fn json(self) -> J {
        nums(self)
    }
}

macro_rules! tuning {
    ($($(#[doc = $doc:literal])* $name:ident: $ty:ty = $def:expr,)*) => {
        /// Shot `script_tuning` (RULES 4): the acting constants that have no other request field.
        #[derive(Clone, Copy, Debug)]
        pub(crate) struct Tuning {
            $($(#[doc = $doc])* pub(crate) $name: $ty,)*
        }
        impl Default for Tuning {
            fn default() -> Tuning {
                Tuning { $($name: $def,)* }
            }
        }
        impl Tuning {
            /// `script_tuning` (Null = every default); an unknown key is an error naming the accepted keys.
            pub(crate) fn parse(j: &J) -> R<Tuning> {
                let mut t = Tuning::default();
                if *j == J::Null {
                    return Ok(t);
                }
                for (k, v) in j.obj().map_err(|e| format!("script_tuning: {e}"))? {
                    let path = format!("script_tuning.{k}");
                    match k.as_str() {
                        $(stringify!($name) => {
                            t.$name = <$ty as Val>::read(v).map_err(|e| format!("{path}: {e}"))?
                        })*
                        _ => {
                            let names = [$(stringify!($name)),*];
                            return fail(&format!("{path}: unknown key; accepted: {}", names.join(", ")));
                        }
                    }
                }
                Ok(t)
            }
        }
        /// `tool preset acting_tuning`: the `script_tuning` keys with their defaults.
        pub fn tuning_preset() -> J {
            let t = Tuning::default();
            J::Obj([$((stringify!($name).to_string(), t.$name.json())),*].into_iter().collect())
        }
    };
}
tuning! {
    /// Head yaw limit from the chest (deg); the rest is reported as body_turn_deg.
    head_max_deg: f64 = 75.,
    /// Head and chest start this long after the eyes (s).
    head_lag_s: f64 = 0.05,
    chest_lag_s: f64 = 0.1,
    /// Saccade duration a + b * angle (s, s/deg; main sequence).
    saccade_s: [f64; 2] = [0.021, 0.0022],
    /// Head duration a + b * angle at effort 0.5 (s, s/deg); the chest takes chest_per_head times as long.
    head_s: [f64; 2] = [0.25, 0.004],
    chest_per_head: f64 = 1.5,
    /// Share of a head turn or head channel carried by the neck bones (the head takes the rest).
    neck_share: f64 = 0.4,
    /// Blink close, open (s).
    blink_s: [f64; 2] = [0.1, 0.15],
    /// Mean blink interval while speaking, otherwise (s).
    blink_mean_s: [f64; 2] = [2.5, 4.],
    /// A target behind the actor stays over the same shoulder until it is this far past 180 (deg).
    behind_switch_deg: f64 = 45.,
    /// A gaze shift larger than this blinks (deg).
    blink_shift_deg: f64 = 30.,
    /// Micro-saccade interval range (s) and extent +- yaw, +- pitch (deg) on a face.
    micro_every_s: [f64; 2] = [0.6, 1.8],
    micro_deg: [f64; 2] = [1.5, 2.],
    /// Gaze aversion of a long line: aside, down (deg).
    aversion_deg: [f64; 2] = [15., 8.],
    /// Aversion start after the line start, longest aversion, back on the addressee before the line end (s).
    aversion_s: [f64; 3] = [0.1, 0.8, 0.6],
    /// Aversion length as a share of the line; shortest line that averts (s).
    aversion_share: f64 = 0.3,
    aversion_min_line_s: f64 = 1.5,
    /// Word beat on head, chest (deg at amp (0.5 + e)).
    beat_deg: [f64; 2] = [2.5, 1.2],
    /// Inhale before a line: chest pitch (deg), chest rise (actor heights), rise and release time (s).
    inhale_deg: f64 = -1.5,
    inhale_up_h: f64 = 0.004,
    breath_s: f64 = 0.3,
    /// Jaw opening a + b * e: bone (deg), morph weight.
    jaw_bone_deg: [f64; 2] = [6., 10.],
    jaw_morph: [f64; 2] = [0.4, 0.5],
    /// Hand paths in arm chain lengths L: point reach.
    point_l: f64 = 0.95,
    /// Shout: forward, below the shoulder.
    shout_l: [f64; 2] = [0.8, 0.15],
    /// Startle guard: in front of the chest, out from the midline.
    guard_l: [f64; 2] = [0.35, 0.12],
    /// Reach without a target: straight ahead.
    reach_l: f64 = 0.9,
    /// Give: share of the way to the receiver, at most.
    give_l: [f64; 2] = [0.5, 0.9],
    /// Beckon: far, near.
    beckon_l: [f64; 2] = [0.6, 0.3],
    /// Wave-off: in front, out to the side, forward of the side point.
    wave_off_l: [f64; 3] = [0.3, 0.7, 0.2],
    /// Chest-front base below the shoulders.
    chest_front_drop_l: f64 = 0.15,
    /// Throw: wind-up behind, wind-up above the shoulder, release.
    throw_l: [f64; 3] = [0.45, 0.25, 0.8],
    /// Reach lean: from this share of L to the target (beyond = chest lean), at most (deg).
    reach_lean: [f64; 2] = [0.9, 15.],
    /// Crossfade when a later arm goal takes a busy arm (s).
    arm_fade_s: f64 = 0.15,
    /// Arm IK pole direction: down, back, out.
    ik_pole: [f64; 3] = [0.5, 0.3, 0.3],
    /// Share of a clavicle raise a body without clavicles gives the chest as roll.
    clavicle_to_chest: f64 = 0.5,
    /// Neck-to-head joint and pelvis height as shares of body height (Drillis & Contini).
    head_joint_h: f64 = 0.87,
    pelvis_h: f64 = 0.53,
}

/// Lowest contact bone height at rest (model units), else the lowest joint.
fn ground(body: &Body, rest: &World) -> f64 {
    let low = body
        .contact_bones()
        .iter()
        .map(|&b| rest[b].1.1)
        .fold(f64::INFINITY, f64::min);
    if low.is_finite() {
        low
    } else {
        rest.iter().map(|x| x.1.1).fold(f64::INFINITY, f64::min)
    }
}
/// Actor height H (model units) at rest: head joint over the ground / head_joint_h, else the joint span.
fn height(body: &Body, rest: &World, tu: &Tuning) -> f64 {
    let low = ground(body, rest);
    match body.head {
        Some(h) => (rest[h].1.1 - low) / tu.head_joint_h,
        None => rest.iter().map(|x| x.1.1).fold(f64::NEG_INFINITY, f64::max) - low,
    }
    .max(1e-6)
}
/// Body drive length L (model units, w3g 2.2): pelvis height over the ground at rest.
fn pelvis_m(body: &Body, rest: &World, tu: &Tuning) -> f64 {
    body.pelvis
        .map_or(tu.pelvis_h * height(body, rest, tu), |p| {
            rest[p].1.1 - ground(body, rest)
        })
}

/// Model-space rotation of [pitch, yaw, roll] deg in the character frame `[front, right, up]`.
fn char_q(f: [V; 3], x: [f64; 3]) -> Q {
    let [front, right, up] = f;
    (axis(up, x[1]) * axis(-right, x[0]) * axis(front, x[2])).unit()
}

/// One cycle-lobe value at u cycles: nod-like lobes 0 -> 1 -> 0 each cycle, or (alternate) a sine whose sign
/// flips every cycle, ramped over the first and last half cycle so it starts and ends at rest.
fn lobe(u: f64, count: u32, alternate: bool) -> f64 {
    let n = count as f64;
    if !(0.0..=n).contains(&u) {
        return 0.;
    }
    if alternate {
        (std::f64::consts::PI * u).sin() * timing::min_jerk((u.min(n - u) / 0.5).min(1.))
    } else {
        0.5 - 0.5 * (std::f64::consts::TAU * u).cos()
    }
}

/// Inhale before a line: rises over the 0.3 s before its start, released over the 0.3 s after.
fn breath(tau: f64, rise: f64) -> f64 {
    if tau < -rise || tau > rise {
        0.
    } else if tau <= 0. {
        timing::min_jerk((tau + rise) / rise)
    } else {
        1. - timing::min_jerk(tau / rise)
    }
}

/// Time shape of one move.
enum Shape {
    /// `timing` phases; curve < 0 (anticipation) weights the anticipation pose.
    Phased {
        start: f64,
        ph: timing::Phases,
        hold_s: f64,
    },
    Cycles {
        start: f64,
        antic_s: f64,
        period: f64,
        count: u32,
        alternate: bool,
    },
    Beats {
        start: f64,
        line: speech::Line,
    },
    Jaw {
        start: f64,
        line: speech::Line,
    },
    Breath {
        start: f64,
        rise: f64,
    },
}
impl Shape {
    /// (anticipation weight 0..1, peak weight) at timeline second `t`.
    fn weights(&self, t: f64) -> (f64, f64) {
        match self {
            Shape::Phased { start, ph, hold_s } => {
                if t < *start {
                    return (0., 0.);
                }
                let c = ph.curve(t - start, *hold_s);
                // antic_amp < 0: the curve dips to antic_amp during the anticipation
                if c < 0. && ph.antic_amp < 0. {
                    (c / ph.antic_amp, 0.)
                } else {
                    (0., c.max(0.))
                }
            }
            Shape::Cycles {
                start,
                antic_s,
                period,
                count,
                alternate,
            } => {
                // anticipation rises over antic_s and is released over the first half cycle
                let (tau, half) = (t - start - antic_s, 0.5 * period);
                let a = if *antic_s <= 0. || t < *start {
                    0.
                } else if tau < 0. {
                    timing::min_jerk((t - start) / antic_s)
                } else {
                    1. - timing::min_jerk(tau / half)
                };
                (a, lobe(tau / period, *count, *alternate))
            }
            Shape::Beats { start, line } => {
                (0., if t < *start { 0. } else { line.beat(t - start) })
            }
            Shape::Jaw { start, line } => (
                0.,
                if t < *start || t > start + line.dur {
                    0.
                } else {
                    line.jaw(t - start)
                },
            ),
            Shape::Breath { start, rise } => (0., breath(t - start, *rise)),
        }
    }
}

/// Bone rotations [pitch, yaw, roll] deg and offsets [front, right, up] (model units), character frame.
#[derive(Default)]
struct Pose {
    turns: Vec<(usize, [f64; 3])>,
    shifts: Vec<(usize, [f64; 3])>,
}
struct Move {
    shape: Shape,
    peak: Pose,
    antic: Pose,
}

/// The acting layer of one actor: applied after `additive_layers` (before IK and gaze), so it composes over
/// clips and walks. Overlapping moves add per bone.
pub struct Layer {
    body: Body,
    tu: Tuning,
    moves: Vec<Move>,
    /// Same order as the script IK goals appended after explicit actor targets.
    arm_poles: Vec<Track>,
    /// (mesh node, morph target, weight at 1, shape): the jaw morph of lines.
    morphs: Vec<(usize, usize, f64, Shape)>,
}
impl Layer {
    pub(crate) fn arm_poles(&self) -> &[Track] {
        &self.arm_poles
    }

    pub fn apply(&self, m: &Model, pose: &mut [Tr], t: f64) {
        let mut turns: BTreeMap<usize, [f64; 3]> = BTreeMap::new();
        let mut shifts: BTreeMap<usize, [f64; 3]> = BTreeMap::new();
        for mv in &self.moves {
            let (a, p) = mv.shape.weights(t);
            for (part, k) in [(&mv.antic, a), (&mv.peak, p)] {
                if k == 0. {
                    continue;
                }
                for (bones, sum) in [(&part.turns, &mut turns), (&part.shifts, &mut shifts)] {
                    for (b, x) in bones {
                        let s = sum.entry(*b).or_default();
                        for i in 0..3 {
                            s[i] += x[i] * k;
                        }
                    }
                }
            }
        }
        if turns.is_empty() && shifts.is_empty() {
            return;
        }
        // one world for every bone: each turn is relative to the parent as posed, so the result is order-free
        let w = m.world(pose);
        let f = self.body.heading(m, &w);
        for (b, s) in shifts {
            let d = f[0] * s[0] + f[1] * s[1] + f[2] * s[2];
            pose[b].t = pose[b].t + m.parent[b].map_or(d, |p| w[p].inv_dir(d));
        }
        for (b, x) in turns {
            turn(m, pose, &w, b, char_q(f, x));
        }
    }
    /// Head-role [yaw, pitch] deg at `t` (neck bones and head summed), for the gaze track to add on top of its solve.
    pub(crate) fn head(&self, t: f64) -> [f64; 2] {
        let bones: Vec<usize> = self
            .body
            .neck
            .iter()
            .copied()
            .chain(self.body.head)
            .collect();
        let mut sum = [0.; 2];
        for mv in &self.moves {
            let (a, p) = mv.shape.weights(t);
            for (part, k) in [(&mv.antic, a), (&mv.peak, p)] {
                for (_, x) in part.turns.iter().filter(|(b, _)| bones.contains(b)) {
                    sum[0] += x[1] * k;
                    sum[1] += x[0] * k;
                }
            }
        }
        sum
    }
    /// Jaw morph weights of lines at `t`: max(existing, weight).
    pub fn morph(&self, t: f64, morph: &mut BTreeMap<usize, Vec<f64>>) {
        for (node, target, gain, shape) in &self.morphs {
            if let Some(w) = morph.get_mut(node).and_then(|w| w.get_mut(*target)) {
                *w = w.max(gain * shape.weights(t).1);
            }
        }
    }
}

/// Which part of an actor a label alone names.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Part {
    Chest,
    Eyes,
}
/// A resolved script target (`to`, `src.pos`).
#[derive(Clone)]
pub(crate) enum Aim {
    Point(V),
    /// Actor `actor`'s node `node` at local offset `off`.
    Node {
        actor: usize,
        node: usize,
        off: V,
    },
    /// Midpoint of an actor's two eye bones.
    Eyes {
        actor: usize,
        eyes: [usize; 2],
    },
    /// A live bind (`src.pos` after `bind::resolve`).
    Bound(crate::bind::Bind),
}
impl Aim {
    /// `"label"` (its `part`), `"label:bone"` (bone or role name), `[x,y,z]` or a bind object.
    pub(crate) fn parse(v: &J, cast: &[CastRef], part: Part, field: &str) -> R<Aim> {
        let Ok(text) = v.s() else {
            return Ok(match crate::bind::parse_pos(v, field)? {
                crate::bind::Pos::At(p) => Aim::Point(p),
                crate::bind::Pos::Bound(b) => Aim::Bound(b),
            });
        };
        let (label, bone) = text
            .split_once(':')
            .map_or((text, None), |(l, b)| (l, Some(b)));
        let Some(actor) = cast.iter().position(|c| c.label == label) else {
            let labels: Vec<&str> = cast.iter().map(|c| c.label).collect();
            return fail(&format!(
                "{field}: no actor '{label}'; actors: {}",
                labels.join(",")
            ));
        };
        let (m, body) = (cast[actor].model, &cast[actor].timeline.body);
        let node = |node| Aim::Node {
            actor,
            node,
            off: V::default(),
        };
        Ok(match (bone, part) {
            (Some(b), _) => node(body.bone(m, b, field)?),
            (None, Part::Eyes) => match body.eyes {
                [Some(a), Some(b)] => Aim::Eyes {
                    actor,
                    eyes: [a, b],
                },
                [Some(e), None] | [None, Some(e)] => node(e),
                [None, None] => body
                    .head
                    .map_or_else(|| centre(m, actor, field), |h| Ok(node(h)))?,
            },
            (None, Part::Chest) => match body
                .chest
                .or(body.spine.last().copied())
                .or(body.head)
                .or(body.pelvis)
            {
                Some(b) => node(b),
                None => centre(m, actor, field)?,
            },
        })
    }
    /// World position at timeline second `t` (the target actor's pose without post).
    pub(crate) fn at(&self, cast: &[CastRef], t: f64) -> V {
        let world = |actor: usize, f: &dyn Fn(&World) -> V| {
            let c = &cast[actor];
            let (w, place) = c.timeline.at_raw(c.model, t);
            place.pt(f(&w))
        };
        match self {
            Aim::Point(p) => *p,
            Aim::Node { actor, node, off } => world(*actor, &|w| w[*node].pt(*off)),
            Aim::Eyes { actor, eyes } => world(*actor, &|w| (w[eyes[0]].1 + w[eyes[1]].1) * 0.5),
            Aim::Bound(b) => {
                let c = &cast[b.actor];
                let (w, place) = c.timeline.at_raw(c.model, t);
                crate::bind::point(b, &w, place, None)
            }
        }
    }
}
/// A model without body roles (a prop): its node named /grip|socket/i, else its rest mesh-bounds centre held by
/// its first root node (the grasp point `script` timing uses).
fn centre(m: &Model, actor: usize, field: &str) -> R<Aim> {
    let grip = m.names.iter().position(|n| {
        let n = n.to_lowercase();
        n.contains("grip") || n.contains("socket")
    });
    if let Some(node) = grip {
        return Ok(Aim::Node {
            actor,
            node,
            off: V::default(),
        });
    }
    let Some(&node) = m.order.first() else {
        return fail(&format!("{field}: the actor has no nodes"));
    };
    let rest = m.world(&m.rest);
    let (mut lo, mut hi) = (
        V(f64::INFINITY, f64::INFINITY, f64::INFINITY),
        V(-1e300, -1e300, -1e300),
    );
    for mesh in &m.meshes {
        for &v in &mesh.verts {
            let p = rest[mesh.node].pt(v);
            lo = V(lo.0.min(p.0), lo.1.min(p.1), lo.2.min(p.2));
            hi = V(hi.0.max(p.0), hi.1.max(p.1), hi.2.max(p.2));
        }
    }
    let c = if lo.0 <= hi.0 {
        (lo + hi) * 0.5
    } else {
        rest[node].1
    };
    Ok(Aim::Node {
        actor,
        node,
        off: rest[node].inv_dir(c - rest[node].1),
    })
}

/// Local pose of a world (model space).
pub(crate) fn locals(m: &Model, w: &World) -> Vec<Tr> {
    (0..w.len())
        .map(|i| match m.parent[i] {
            None => w[i].decomp(),
            Some(p) => M(
                w[i].0.map(|v| w[p].inv_dir(v)),
                w[p].inv_dir(w[i].1 - w[p].1),
            )
            .decomp(),
        })
        .collect()
}
/// An actor's pose without post (IK, gaze) and its placement at timeline second `t`, with `layer` applied.
pub(crate) fn posed(c: &CastRef, layer: Option<&Layer>, t: f64) -> (World, M) {
    let (w, place) = c.timeline.at_raw(c.model, t);
    let Some(layer) = layer else {
        return (w, place);
    };
    let mut pose = locals(c.model, &w);
    layer.apply(c.model, &mut pose, t);
    (c.model.world(&pose), place)
}

fn spec_f(it: &Item, path: &[&str]) -> R<f64> {
    path.iter()
        .fold(&it.spec, |j, k| &j[*k])
        .f()
        .map_err(|e| format!("script[{}].{}: {e}", it.k, path.join(".")).into())
}

/// Target bearing at an item start: (deg, + = character left; horizontal unit [front, right] components).
fn bearing(c: &CastRef, aim: Option<&Aim>, cast: &[CastRef], t: f64) -> (f64, [f64; 2]) {
    let Some(aim) = aim else {
        return (0., [1., 0.]);
    };
    let (w, place) = c.timeline.at_raw(c.model, t);
    let body = &c.timeline.body;
    let [front, right, _] = body.heading(c.model, &w);
    let from = body
        .chest
        .or(body.head)
        .or(body.pelvis)
        .map_or(V::default(), |b| w[b].1);
    let p = aim.at(cast, t);
    let d = place.inv_dir(p - place.1) - from;
    let (x, y) = (d.dot(front), d.dot(right));
    let n = x.hypot(y);
    if n < 1e-9 {
        return (0., [1., 0.]);
    }
    ((-y).atan2(x).to_degrees(), [x / n, y / n])
}

/// Table yaw with its sign rule applied (`side` = working arm).
fn signed(x: [f64; 3], yaw: Yaw, bearing: f64, side: usize) -> [f64; 3] {
    let y = match yaw {
        Yaw::Raw => x[1],
        Yaw::Arm => {
            if side == 1 {
                x[1]
            } else {
                -x[1]
            }
        }
        Yaw::Target if x[1] >= 0. => bearing.clamp(-x[1], x[1]),
        Yaw::Target => {
            if bearing >= 0. {
                x[1]
            } else {
                -x[1]
            }
        }
    };
    [x[0], y, x[2]]
}

/// Adds a role channel `x` (already signed and scaled) to `out`.
fn add_role(body: &Body, tu: &Tuning, role: Role, x: [f64; 3], sides: &[usize], out: &mut Pose) {
    match role {
        Role::Chest => out.turns.extend(body.chest.map(|b| (b, x))),
        Role::Head => {
            let n = body.neck.len() as f64;
            let head = if n > 0. { 1. - tu.neck_share } else { 1. };
            for &b in &body.neck {
                out.turns.push((b, x.map(|v| v * tu.neck_share / n)));
            }
            out.turns
                .extend(body.head.map(|b| (b, x.map(|v| v * head))));
        }
        Role::Clavicle => {
            for &s in sides {
                let x = if s == 1 { [x[0], -x[1], -x[2]] } else { x };
                match body.arms[s].as_ref().and_then(|l| l.girdle) {
                    Some(g) => out.turns.push((g, x)),
                    None => out.turns.extend(
                        body.chest
                            .map(|c| (c, [0., 0., x[2] * tu.clavicle_to_chest])),
                    ),
                }
            }
        }
        Role::Root => {}
    }
}
/// Adds role offsets [toward, up] (actor heights) to `out` as [front, right, up] model units.
fn add_shifts(body: &Body, shifts: &[(Role, [f64; 2])], k: f64, dir: [f64; 2], out: &mut Pose) {
    for (role, [toward, up]) in shifts {
        let bone = match role {
            Role::Root => body.pelvis.or(body.root),
            Role::Chest => body.chest,
            Role::Head => body.head,
            Role::Clavicle => None,
        };
        out.shifts
            .extend(bone.map(|b| (b, [toward * dir[0] * k, toward * dir[1] * k, up * k])));
    }
}

/// One gesture after pass 1, waiting for its arm goal.
struct Gest {
    k: usize,
    hand: Hand,
    sides: Vec<usize>,
    aim: Option<Aim>,
    start: f64,
    ph: timing::Phases,
    hold_s: f64,
    /// (period s, count) for cycle verbs.
    cycles: Option<(f64, u32)>,
    /// Throw: the planned launch velocity the swing delivers (`Item::launch`).
    launch: V,
}

/// Channels, speech and arm IK goals of actor `who` for every script item it performs. `end` = last frame.
pub(crate) fn perform(
    script: &Script,
    who: usize,
    cast: &[CastRef],
    fps: f64,
    end: usize,
) -> R<(Option<Layer>, Vec<IkGoal>)> {
    let c = &cast[who];
    let (m, body) = (c.model, &c.timeline.body);
    let rest = m.world(&m.rest);
    let tu = Tuning::parse(&script.tuning)?;
    let h = height(body, &rest, &tu);
    let mut layer = Layer {
        body: body.clone(),
        tu,
        moves: Vec::new(),
        arm_poles: Vec::new(),
        morphs: Vec::new(),
    };
    let mut gests = Vec::new();
    for (k, it) in script.items.iter().enumerate() {
        if it.who != who {
            continue;
        }
        let e = spec_f(it, &["effort"])?;
        let amp = it.spec["amp"].opt_f(1.)?;
        let speed = it.spec["speed"].opt_f(1.)?;
        if it.verb == Verb::Say {
            speak(&mut layer, m, body, it, e, amp, h);
            if it.spec["delivery"].s().ok() == Some("shout") {
                // the shout verb over the line, held to the line end
                let r = row(Verb::Shout).expect("shout row");
                // L in metres: model units times the placement scale
                let scale = c.timeline.at_raw(m, it.start).1.0[1].len();
                let ph = timing::phases(
                    r.t_base,
                    pelvis_m(body, &rest, &tu) * scale,
                    r.drive.ref_m(),
                    e,
                    r.e0,
                    speed,
                    true,
                );
                let hold_s = (it.main_end - it.start - ph.antic_s - ph.act_s - ph.settle_s).max(0.);
                gests.extend(gesture(
                    &mut layer, cast, who, k, it, r, ph, hold_s, None, e, amp, h,
                )?);
            }
            continue;
        }
        let Some(r) = row(it.verb).filter(|r| !r.peak.is_empty() || r.hand != Hand::None) else {
            continue; // look, turn_to (gaze), hold (handling), approach (walk)
        };
        let mut ph = timing::phases(
            1.,
            spec_f(it, &["limb_m"])?,
            r.drive.ref_m(),
            e,
            r.e0,
            speed,
            r.antic,
        );
        ph.antic_s = spec_f(it, &["timing", "antic_s"])?;
        ph.act_s = spec_f(it, &["timing", "act_s"])?;
        ph.settle_s = spec_f(it, &["timing", "settle_s"])?;
        let hold_s = it.spec["timing"]["hold_s"].opt_f(r.hold_s)?;
        let cycles = if r.count > 0 {
            let n = it.spec["count"].opt_u(r.count as usize)?.max(1) as u32;
            Some((
                (it.main_end - it.start - ph.antic_s).max(1e-3) / n as f64,
                n,
            ))
        } else {
            None
        };
        gests.extend(gesture(
            &mut layer, cast, who, k, it, r, ph, hold_s, cycles, e, amp, h,
        )?);
    }
    let (ik, poles) = arm_goals(&layer, cast, who, &gests, script, fps, end)?;
    layer.arm_poles = poles;
    let layer = (!layer.moves.is_empty() || !layer.morphs.is_empty()).then_some(layer);
    Ok((layer, ik))
}

/// Speech of one `say` line (w3g 2.3): word beats on head and chest, the inhale, the jaw.
fn speak(layer: &mut Layer, m: &Model, body: &Body, it: &Item, e: f64, amp: f64, h: f64) {
    let Some(line) = it.line() else {
        return;
    };
    let (tu, g) = (layer.tu, amp * (0.5 + e));
    let mut beat = Pose::default();
    add_role(
        body,
        &tu,
        Role::Head,
        [tu.beat_deg[0] * g, 0., 0.],
        &[],
        &mut beat,
    );
    add_role(
        body,
        &tu,
        Role::Chest,
        [tu.beat_deg[1] * g, 0., 0.],
        &[],
        &mut beat,
    );
    layer.moves.push(Move {
        shape: Shape::Beats {
            start: it.start,
            line,
        },
        peak: beat,
        antic: Pose::default(),
    });
    let mut inhale = Pose::default();
    add_role(
        body,
        &tu,
        Role::Chest,
        [tu.inhale_deg * amp, 0., 0.],
        &[],
        &mut inhale,
    );
    add_shifts(
        body,
        &[(Role::Chest, [0., tu.inhale_up_h])],
        h * amp,
        [1., 0.],
        &mut inhale,
    );
    layer.moves.push(Move {
        shape: Shape::Breath {
            start: it.start,
            rise: tu.breath_s,
        },
        peak: inhale,
        antic: Pose::default(),
    });
    let Some(line) = it.line() else {
        return;
    };
    let shape = Shape::Jaw {
        start: it.start,
        line,
    };
    match speech::jaw_source(m, body) {
        speech::Jaw::Bone(b) => layer.moves.push(Move {
            shape,
            peak: Pose {
                turns: vec![(
                    b,
                    [(tu.jaw_bone_deg[0] + tu.jaw_bone_deg[1] * e) * amp, 0., 0.],
                )],
                shifts: Vec::new(),
            },
            antic: Pose::default(),
        }),
        speech::Jaw::Morph(node, target) => layer.morphs.push((
            node,
            target,
            (tu.jaw_morph[0] + tu.jaw_morph[1] * e) * amp,
            shape,
        )),
        speech::Jaw::Missing => {}
    }
}

// Scale authored angles first. Computed reach lean is already in degrees.
fn gesture_peak(r: &VerbRow, g: f64, lean: impl FnOnce() -> Option<f64>) -> Vec<(Role, [f64; 3])> {
    let mut peak: Vec<_> = r
        .peak
        .iter()
        .map(|&(role, x)| (role, x.map(|v| v * g)))
        .collect();
    if r.hand == Hand::Reach
        && g != 0.
        && let Some(angle) = lean()
    {
        peak.push((Role::Chest, [angle, 0., 0.]));
    }
    peak
}

/// Pass 1 of one verb item: its channels into `layer`; returns the gesture for the arm pass when it has a hand.
#[allow(clippy::too_many_arguments)]
fn gesture(
    layer: &mut Layer,
    cast: &[CastRef],
    who: usize,
    k: usize,
    it: &Item,
    r: &VerbRow,
    ph: timing::Phases,
    hold_s: f64,
    cycles: Option<(f64, u32)>,
    e: f64,
    amp: f64,
    h: f64,
) -> R<Option<Gest>> {
    let c = &cast[who];
    let body = &c.timeline.body;
    let to = &it.spec["to"];
    let aim = match to {
        J::Null => None,
        v => Some(Aim::parse(
            v,
            cast,
            Part::Chest,
            &format!("script[{}].to", it.k),
        )?),
    };
    let side = match it.spec["side"].s() {
        Ok("L") => 0,
        Ok("R") => 1,
        _ => 0,
    };
    let sides: Vec<usize> = if r.both_arms { vec![0, 1] } else { vec![side] };
    let (bear, dir) = bearing(c, aim.as_ref(), cast, it.start);
    let g = amp * (0.5 + e);
    let mut peak = gesture_peak(r, g, || {
        reach_lean(c, aim.as_ref(), cast, side, it.start, layer.tu.reach_lean)
    });
    if let J::Obj(over) = &it.spec["pose"] {
        for (key, v) in over {
            let role = match key.as_str() {
                "chest" => Role::Chest,
                "head" => Role::Head,
                "clavicle" => Role::Clavicle,
                _ => {
                    return fail(&format!(
                        "script[{}].pose.{key}: accepted chest, head, clavicle",
                        it.id
                    ));
                }
            };
            let x = v
                .numbers::<3>()
                .map_err(|e| format!("script[{}].pose.{key}: {e}", it.k))?;
            peak.retain(|(r0, _)| *r0 != role);
            peak.push((role, x.map(|v| v * g)));
        }
    }
    let mut p = Pose::default();
    for (role, x) in &peak {
        add_role(
            body,
            &layer.tu,
            *role,
            signed(*x, r.yaw, bear, side),
            &sides,
            &mut p,
        );
    }
    add_shifts(body, r.shift, h * g, dir, &mut p);
    let mut a = Pose::default();
    if r.antic_pose.is_empty() {
        for (b, x) in &p.turns {
            a.turns.push((*b, x.map(|v| v * ph.antic_amp)));
        }
    } else {
        let ga = if r.antic_by_e { amp * e } else { g };
        for (role, x) in r.antic_pose {
            add_role(
                body,
                &layer.tu,
                *role,
                signed(x.map(|v| v * ga), r.yaw, bear, side),
                &sides,
                &mut a,
            );
        }
    }
    add_shifts(body, r.antic_shift, h * g, dir, &mut a);
    let shape = match cycles {
        Some((period, count)) => Shape::Cycles {
            start: it.start,
            antic_s: ph.antic_s,
            period,
            count,
            alternate: r.alternate,
        },
        None => Shape::Phased {
            start: it.start,
            ph,
            hold_s,
        },
    };
    layer.moves.push(Move {
        shape,
        peak: p,
        antic: a,
    });
    Ok((r.hand != Hand::None).then(|| Gest {
        k,
        hand: r.hand,
        sides,
        aim,
        start: it.start,
        ph,
        hold_s,
        cycles,
        launch: it.launch.unwrap_or_default(),
    }))
}

/// Chest pitch (deg) a reach needs when the target lies beyond 0.9 of the arm chain from the shoulder: the
/// chest turns about its joint so the shoulder covers the excess, at most 15 deg.
fn reach_lean(
    c: &CastRef,
    aim: Option<&Aim>,
    cast: &[CastRef],
    side: usize,
    t: f64,
    [from, max_deg]: [f64; 2],
) -> Option<f64> {
    let body = &c.timeline.body;
    let [u, l, e] = body.arms[side].as_ref()?.chain()?;
    let (w, place) = c.timeline.at_raw(c.model, t);
    let p = |b: usize| place.pt(w[b].1);
    let reach = (p(l) - p(u)).len() + (p(e) - p(l)).len();
    let lever = (p(u) - p(body.chest?)).len();
    let over = (aim?.at(cast, t) - p(u)).len() - from * reach;
    (over > 0. && lever > 1e-6).then(|| (over / lever).min(1.).asin().to_degrees().min(max_deg))
}

/// Cubic Bezier point.
fn bezier(p: [V; 4], u: f64) -> V {
    let w = 1. - u;
    p[0] * (w * w * w) + p[1] * (3. * w * w * u) + p[2] * (3. * w * u * u) + p[3] * (u * u * u)
}

/// Throw [wind-up, release] for shoulder `sh`, character frame `fr`/`up`, direction to the target
/// `d`, arm chain length `l`, `k` = tuning throw_l. The release lies k[2] l from the shoulder at right
/// angles to `d` (overhand): a hand leaving toward the target swings round the shoulder, where a
/// release along `d` would run out of arm within a frame and cap the hand speed.
pub(super) fn throw_points(sh: V, fr: V, up: V, d: V, l: f64, k: [f64; 3]) -> [V; 2] {
    let side = up - d * up.dot(d);
    // a target straight above or below: release behind the shoulder
    let n = if side.len() > 1e-6 { side.unit() } else { -fr };
    [sh - fr * (k[0] * l) + up * (k[1] * l), sh + n * (k[2] * l)]
}

/// Throw swing control points [wind-up, c1, c2, follow-through] through `wind`, `release`, `hip`: the
/// curve passes the release point at its middle, where the release mark (antic + act / 2) falls,
/// moving along `launch` at dB/du = path length (wind-up -> release -> hip), so the min-jerk swing
/// timed T = 1.875 path / |launch| leaves the hand at the launch velocity.
fn swing(wind: V, release: V, hip: V, launch: V) -> [V; 4] {
    let v = launch.unit() * ((release - wind).len() + (hip - release).len());
    // B(1/2) = (P0 + 3(P1 + P2) + P3) / 8, B'(1/2) = 3/4 (P3 + P2 - P1 - P0)
    let sum = (release * 8. - wind - hip) * (1. / 3.);
    let diff = v * (4. / 3.) - (hip - wind);
    [wind, (sum - diff) * 0.5, (sum + diff) * 0.5, hip]
}

/// Pass 2: arm IK goals sampled per frame from the layered pose (no post), in world space.
fn arm_goals(
    layer: &Layer,
    cast: &[CastRef],
    who: usize,
    gests: &[Gest],
    script: &Script,
    fps: f64,
    end: usize,
) -> R<(Vec<IkGoal>, Vec<Track>)> {
    let c = &cast[who];
    let body = &c.timeline.body;
    // (side, goal, item index, pole track)
    let mut goals: Vec<(usize, IkGoal, usize, Track)> = Vec::new();
    for g in gests {
        let span = match g.cycles {
            Some((period, n)) => g.ph.antic_s + period * n as f64,
            None => g.ph.antic_s + 2. * g.ph.act_s + g.ph.settle_s + g.hold_s,
        };
        let (f0, f1) = (
            (g.start * fps).floor().max(0.) as usize,
            ((g.start + span) * fps).ceil() as usize,
        );
        if f0 > end {
            continue;
        }
        for &s in &g.sides {
            // one-arm verbs use the other arm when `side` has no chain; two-arm verbs keep their sides
            let tries = if g.sides.len() == 2 {
                vec![s]
            } else {
                vec![s, 1 - s]
            };
            let Some((s, chain)) = tries.into_iter().find_map(|x| {
                body.arms[x]
                    .as_ref()
                    .and_then(|l| l.chain())
                    .map(|ch| (x, ch))
            }) else {
                continue;
            };
            let (samples, poles): (Vec<_>, Vec<_>) = (f0..=f1.min(end))
                .map(|f| {
                    let t = f as f64 / fps;
                    let (target, pole) = hand_target(g, c, layer, cast, chain, s, t);
                    ((t, target), (t, pole))
                })
                .unzip();
            let ease_in = match g.cycles {
                Some((period, _)) => period,
                None => g.ph.antic_s.max(0.1),
            };
            let ease_out = g.cycles.map_or(g.ph.act_s, |(period, _)| period);
            goals.push((
                s,
                IkGoal {
                    ids: chain,
                    target: Track::Samples(samples),
                    pole: Some(poles[0].1),
                    weight: 1.,
                    from: g.start * fps,
                    to: (g.start + span) * fps,
                    ease_in: ease_in * fps,
                    ease_out: ease_out * fps,
                },
                g.k,
                Track::Samples(poles),
            ));
        }
    }
    goals.sort_by(|a, b| a.1.from.total_cmp(&b.1.from));
    // a later goal on a busy arm takes over with a 0.15 s crossfade
    let fade = layer.tu.arm_fade_s * fps;
    let mut last: [Option<usize>; 2] = [None, None];
    for i in 0..goals.len() {
        let s = goals[i].0;
        if let Some(p) = last[s]
            && goals[p].1.to > goals[i].1.from
        {
            let (planned, cut) = (goals[p].1.to, goals[i].1.from + fade);
            goals[p].1.to = cut;
            goals[p].1.ease_out = fade;
            goals[i].1.ease_in = goals[i].1.ease_in.max(fade);
            // an item placed by `at` on a busy arm shortens the earlier item's finite hold:
            // got = the hold it planned, used = the hold it kept (negative: its action was cut too)
            let held = &script.items[goals[p].2];
            if script.items[goals[i].2].spec["at"] != J::Null
                && planned.is_finite()
                && cut < planned
            {
                let hold = held.spec["timing"]["hold_s"].f().unwrap_or(0.);
                crate::system::adjusted(
                    &format!("script.{}.timing.hold_s", held.k),
                    J::Num(round2(hold)),
                    J::Num(round2(hold - (planned - cut) / fps)),
                    "arm_busy",
                );
            }
        }
        last[s] = Some(i);
    }
    Ok(goals.into_iter().map(|(_, g, _, pole)| (g, pole)).unzip())
}

fn arm_pole([down, back, outward]: [f64; 3], fr: V, out: V, up: V) -> V {
    up * -down - fr * back + out * outward
}

/// The hand is already at chest-front after anticipation. Start the sweep there
/// with zero velocity and preserve the authored overshoot at the end.
fn wave_sweep(ph: timing::Phases, tau: f64, curve: f64) -> f64 {
    if tau < ph.antic_s + ph.act_s {
        (1. + ph.overshoot) * timing::min_jerk((tau - ph.antic_s) / ph.act_s)
    } else {
        curve
    }
}

/// World target and elbow pole of the hand on arm `side` (chain [upper, lower, hand]) at timeline second `t`.
fn hand_target(
    g: &Gest,
    c: &CastRef,
    layer: &Layer,
    cast: &[CastRef],
    chain: [usize; 3],
    side: usize,
    t: f64,
) -> (V, V) {
    let (body, tu) = (&c.timeline.body, &layer.tu);
    let (w, place) = posed(c, Some(layer), t);
    let p = |b: usize| place.pt(w[b].1);
    let [fr, rt, up] = body.heading(c.model, &w).map(|v| place.dir(v).unit());
    let [u, l, e] = chain;
    let (sh, hand) = (p(u), p(e));
    let len = (p(l) - sh).len() + (hand - p(l)).len();
    let out = if side == 1 { rt } else { -rt };
    // chest-front base: between the shoulders, chest_front_drop_l below them
    let shoulders: Vec<V> = body
        .arms
        .iter()
        .flatten()
        .filter_map(|x| x.upper)
        .map(p)
        .collect();
    let mid = match (shoulders.len(), body.chest) {
        (2, _) => (shoulders[0] + shoulders[1]) * 0.5,
        (_, Some(ch)) => p(ch) + up * (sh - p(ch)).dot(up),
        _ => sh,
    };
    let base = mid - up * (tu.chest_front_drop_l * len);
    let target = g.aim.as_ref().map(|a| a.at(cast, t));
    let toward = |from: V| target.map_or(fr, |x| (x - from).unit());
    let tau = t - g.start;
    let curve = g.ph.curve(tau, g.hold_s);
    let antic_w = if g.ph.antic_amp < 0. {
        (curve / g.ph.antic_amp).max(0.)
    } else {
        0.
    };
    let held = tau < g.ph.antic_s + g.ph.act_s + g.ph.settle_s + g.hold_s;
    let wrist = match g.hand {
        Hand::None => hand,
        Hand::Point => hand.lerp(sh + toward(sh) * (tu.point_l * len), curve),
        Hand::Shout => {
            let d = toward(sh);
            let flat = (d - up * d.dot(up)).unit();
            let [fwd, drop] = tu.shout_l;
            hand.lerp(sh - up * (drop * len) + flat * (fwd * len), curve)
        }
        Hand::Guard => {
            let [front, spread] = tu.guard_l;
            hand.lerp(base + fr * (front * len) + out * (spread * len), curve)
        }
        Hand::Reach => hand.lerp(target.unwrap_or(sh + fr * (tu.reach_l * len)), curve),
        Hand::Give => {
            let to = target.unwrap_or(sh + fr * len);
            let [share, most] = tu.give_l;
            hand.lerp(
                sh + (to - sh).unit() * ((to - sh).len() * share).min(most * len),
                curve,
            )
        }
        Hand::Beckon => {
            let (period, n) = g.cycles.unwrap_or((1., 1));
            let [far, near] = tu.beckon_l;
            let u = lobe((tau - g.ph.antic_s) / period, n, false);
            base + fr * (len * (far - (far - near) * u))
        }
        Hand::WaveOff => {
            let [front, side_l, fwd] = tu.wave_off_l;
            let (front, lateral) = (
                base + fr * (front * len),
                sh + out * (side_l * len) + fr * (fwd * len),
            );
            if tau < g.ph.antic_s {
                hand.lerp(front, antic_w)
            } else if held {
                front.lerp(lateral, wave_sweep(g.ph, tau, curve))
            } else {
                hand.lerp(lateral, curve)
            }
        }
        Hand::Throw => {
            let hip = body.legs[1 - side]
                .as_ref()
                .and_then(|x| x.upper)
                .or(body.pelvis)
                .map_or(sh - up * len, p);
            // the launch acting::time_one planned (aimed through the prop's flight)
            let [wind, release] = throw_points(sh, fr, up, toward(sh), len, tu.throw_l);
            let path = swing(wind, release, hip, g.launch);
            if tau < g.ph.antic_s {
                hand.lerp(path[0], antic_w)
            } else if tau < g.ph.antic_s + g.ph.act_s {
                bezier(
                    path,
                    timing::min_jerk((tau - g.ph.antic_s) / g.ph.act_s.max(1e-6)),
                )
            } else if held {
                path[3]
            } else {
                hand.lerp(path[3], curve)
            }
        }
    };
    (wrist, arm_pole(tu.ik_pole, fr, out, up))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reach_lean_stays_finite_at_zero_and_tiny_gain() {
        let r = row(Verb::Reach).unwrap();
        assert!(gesture_peak(r, 0., || Some(15.)).is_empty());
        for g in [1e-310, 0.5, 1.] {
            assert_eq!(gesture_peak(r, g, || Some(15.))[0].1, [15., 0., 0.]);
        }
    }

    #[test]
    fn wave_sweep_starts_at_chest_front_and_keeps_overshoot() {
        let ph = timing::phases(0.35, 0.6, 0.6, 0.5, 0.5, 1., true);
        let sweep = |t| wave_sweep(ph, t, ph.curve(t, 1.));
        assert_eq!(sweep(ph.antic_s), 0.);
        assert!(sweep(ph.antic_s + 1e-6).abs() < 1e-9);
        assert!((sweep(ph.antic_s + ph.act_s) - 1. - ph.overshoot).abs() < 1e-9);
    }

    #[test]
    fn arm_pole_turns_with_the_actor() {
        let weights = [1., 0.5, 0.3];
        let a = arm_pole(weights, V(0., 0., 1.), V(1., 0., 0.), V::Y);
        let b = arm_pole(weights, -V(0., 0., 1.), -V(1., 0., 0.), V::Y);
        assert!((a + b + V::Y * 2.).len() < 1e-9);
        assert!((a - b).len() > 1.);
    }

    #[test]
    fn every_verb_but_say_has_one_row_with_sane_numbers() {
        for v in [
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
        ] {
            let r = row(v).unwrap_or_else(|| panic!("{v:?}"));
            assert!((0.0..=1.0).contains(&r.e0) && r.t_base >= 0. && r.hold_s >= 0.);
            assert_eq!(ROWS.iter().filter(|x| x.verb == v).count(), 1);
            assert!(preset(v.name()).is_some());
        }
        assert!(row(Verb::Say).is_none());
        // no-anticipation verbs of the table: startle, recoil
        assert!(!row(Verb::Startle).unwrap().antic && !row(Verb::Recoil).unwrap().antic);
        assert_eq!(preset("shake").unwrap()["count"], num(3));
    }

    #[test]
    fn character_frame_signs() {
        // front +Z, right -X (left +X), up +Y
        let f = [V(0., 0., 1.), V(-1., 0., 0.), V::Y];
        let fwd = |x: [f64; 3]| char_q(f, x).rot(V(0., 0., 1.));
        assert!(fwd([20., 0., 0.]).1 < -0.3, "pitch + bows forward");
        assert!(
            fwd([0., 20., 0.]).0 > 0.3,
            "yaw + turns toward the left (+X)"
        );
        let side = char_q(f, [0., 0., 20.]).rot(V(-1., 0., 0.));
        assert!(side.1 < -0.3, "roll + lowers the right side");
        // a target on the right (bearing < 0): toward-yaw is negative and stops at the bearing
        assert_eq!(signed([0., 20., 0.], Yaw::Target, -8., 1)[1], -8.);
        assert_eq!(signed([0., -15., 0.], Yaw::Target, -30., 1)[1], 15.);
        assert_eq!(signed([0., -25., 0.], Yaw::Arm, 0., 0)[1], 25.);
    }

    #[test]
    fn cycle_lobes_and_breath_start_and_end_at_rest() {
        for (n, alt) in [(2, false), (3, true)] {
            assert_eq!(lobe(0., n, alt), 0.);
            assert!(lobe(n as f64, n, alt).abs() < 1e-12);
            assert_eq!(lobe(-0.1, n, alt), 0.);
        }
        assert!((lobe(0.5, 2, false) - 1.).abs() < 1e-12);
        assert!(lobe(1.5, 3, true) < -0.99 && lobe(0.5, 3, true) > 0.99);
        assert_eq!(breath(-0.31, 0.3), 0.);
        assert!((breath(0., 0.3) - 1.).abs() < 1e-12);
        assert_eq!(breath(0.31, 0.3), 0.);
    }

    #[test]
    fn tuning_defaults_overrides_and_unknown_keys() {
        assert_eq!(Tuning::parse(&J::Null).unwrap().head_max_deg, 75.);
        let t =
            Tuning::parse(&parse(br#"{"head_max_deg": 60, "beat_deg": [3, 1]}"#).unwrap()).unwrap();
        assert_eq!(
            (t.head_max_deg, t.beat_deg, t.neck_share),
            (60., [3., 1.], 0.4)
        );
        let err = |s: &[u8]| Tuning::parse(&parse(s).unwrap()).unwrap_err().to_string();
        let e = err(br#"{"head_max": 60}"#);
        assert!(
            e.starts_with(
                "script_tuning.head_max: unknown key; accepted: head_max_deg, head_lag_s"
            ),
            "{e}"
        );
        assert!(err(br#"{"beat_deg": 2}"#).starts_with("script_tuning.beat_deg: "));
        assert!(err(b"5").starts_with("script_tuning: "));
        assert_eq!(tuning_preset()["ik_pole"], nums([0.5, 0.3, 0.3]));
    }

    #[test]
    fn anticipation_weight_peaks_before_the_action() {
        let ph = timing::phases(0.35, 0.6, 0.6, 0.5, 0.5, 1., true);
        let s = Shape::Phased {
            start: 1.,
            ph,
            hold_s: 0.5,
        };
        assert_eq!(s.weights(0.9), (0., 0.));
        let (a, p) = s.weights(1. + ph.antic_s);
        assert!((a - 1.).abs() < 1e-9 && p == 0.);
        let (a, p) = s.weights(1. + ph.antic_s + ph.act_s);
        assert!(a == 0. && (p - 1. - ph.overshoot).abs() < 1e-9);
        let c = Shape::Cycles {
            start: 1.,
            antic_s: 0.2,
            period: 0.4,
            count: 2,
            alternate: false,
        };
        assert!((c.weights(1.2).0 - 1.).abs() < 1e-9 && c.weights(1.2).1.abs() < 1e-9);
        assert!((c.weights(1.4).1 - 1.).abs() < 1e-9 && c.weights(1.4).0.abs() < 1e-9);
        assert_eq!(c.weights(2.1), (0., 0.));
    }

    #[test]
    fn throw_swing_passes_the_release_point_at_mid_path() {
        let (sh, fr, up) = (V(0.2, 1.4, 0.), V(0., 0., 1.), V::Y);
        let d = V(0., 0., 1.);
        let launch = V(0., 4., 8.);
        let hip = V(-0.1, 0.9, 0.);
        let [wind, release] = throw_points(sh, fr, up, d, 0.55, Tuning::default().throw_l);
        // overhand: 0.8 of the arm straight above a shoulder throwing level
        assert!((release - (sh + up * 0.44)).len() < 1e-12);
        let p = swing(wind, release, hip, launch);
        assert!((bezier(p, 0.5) - release).len() < 1e-12);
        // release mark: min_jerk(0.5) = 0.5
        assert!((bezier(p, timing::min_jerk(0.5)) - release).len() < 1e-12);
        assert!((bezier(p, 0.) - p[0]).len() < 1e-12 && (bezier(p, 1.) - hip).len() < 1e-12);
        // the hand leaves along the launch at dB/du = wind-up -> release -> hip path length
        let h = 1e-6;
        let tangent = (bezier(p, 0.5 + h) - bezier(p, 0.5 - h)) * (0.5 / h);
        let path = (release - p[0]).len() + (hip - release).len();
        assert!((tangent - launch.unit() * path).len() < 1e-6, "{tangent:?}");
    }
}
