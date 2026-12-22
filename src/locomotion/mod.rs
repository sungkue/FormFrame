//! `locomotion` (clip-edit base pose, shot actor): planted walk/trot/run/gallop, turns, stops,
//! holds, lunges, pounces and acts with the COM solved from the support. Pipeline: parse ->
//! body::resolve -> pose::measure_clips -> plan::plan -> pose::synthesize -> measure::report.
//! Positions are model space on the ground plane (x,z), Y up, model units; g =
//! 9.81/meters_per_unit; yaw is about +Y, 0 = +Z; body vectors are [right, forward]; times are
//! seconds.
use crate::json::{J, arr, nums, obj, st};
use crate::{Model, R, Tr, V, fail};
use std::collections::BTreeMap;

mod body;
mod measure;
pub(crate) use measure::collapse_warnings;
mod plan;
mod pose;

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum BodyKind {
    Biped,
    Quadruped,
    Custom,
}
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Girdle {
    Hind,
    Front,
}
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Foot {
    Plantigrade,
    Digitigrade,
}
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Gait {
    Walk,
    Trot,
    Run,
    Gallop,
}
pub(crate) enum Face {
    Path,
    Keep,
    Deg(f64),
    Point([f64; 2]),
}
pub(crate) enum Geometry {
    To { via: Vec<[f64; 2]>, to: [f64; 2] },
    By([f64; 2]),
    Arc { dist: Option<f64>, turn_deg: f64 },
    Straight(Option<f64>),
    InPlace,
}
pub(crate) enum ActSrc {
    Clip(String),
    Keys(J),
}
/// `Travel(None)` = "move": the gait is picked from the Froude number.
pub(crate) enum Kind {
    Travel(Option<Gait>),
    Turn,
    Stop,
    Hold,
    Lunge,
    Pounce,
    Act,
}
pub(crate) struct Move {
    pub kind: Kind,
    pub geo: Geometry,
    pub face: Face,
    pub speed: Option<f64>,
    pub s: Option<f64>,
    pub turn_deg: Option<f64>,
    pub act: Option<ActSrc>,
    pub hit_s: Option<f64>,
    pub blend_s: f64,
    pub windup_s: Option<f64>,
    pub settle_s: Option<f64>,
}
pub(crate) struct Request {
    pub moves: Vec<Move>,
    pub start_at: Option<[f64; 2]>,
    pub start_face: Option<f64>,
    pub cycle_clips: Option<BTreeMap<String, String>>, /*None off, empty = auto*/
    pub gaits: J,
    pub limits: J,
    pub body: J,
    pub style: J,
    pub follow: J,
    pub tuning: BTreeMap<String, J>, /*defaults filled*/
    pub g: f64,
    pub idle: Option<String>,
    pub compact: bool,
}
pub(crate) struct LocoLimb {
    pub key: String,
    pub bones: [usize; 3],
    pub contact_node: usize,
    pub contact: V,
    pub heel: V,
    pub girdle: Girdle,
    pub left: bool,
    pub hip_h: f64,
    pub len: f64,
    pub pole_body: V,
    pub foot: Foot,
    pub neutral: [f64; 2],
}
pub(crate) struct LocoBody {
    pub kind: BodyKind,
    pub limbs: Vec<LocoLimb>,
    pub forward: V,
    pub lateral: V,
    pub fwd_src: &'static str,
    pub root: usize,
    pub girdle_bones: [Option<usize>; 2],
    pub girdle_dist: f64,
    pub spine: Vec<usize>,
    pub neck: Vec<usize>,
    pub head: Option<usize>,
    pub tails: Vec<Vec<usize>>,
    pub arms: Vec<[usize; 3]>,
    pub ground_y: f64,
    pub hip_h: f64,
    pub com_rest: V,
    pub center: V,
    pub hind_share: f64,
    pub mass: crate::dynamics::mass::MassModel,
}
/// Room a biped's feet keep from each other, as a fraction of their rest spacing.
const FOOT_ROOM: f64 = 0.9;
impl LocoBody {
    /// The side of the other foot biped limb `i` belongs on (+1 = body right), how far to that side
    /// it stays, and how far fore and aft of the other foot the two can meet. The joints of a foot
    /// span about half of its shoe, so the last is twice their length plus half the rest spacing.
    fn foot_room(&self, i: usize) -> Option<(f64, f64, f64)> {
        if self.kind != BodyKind::Biped || self.limbs.len() != 2 {
            return None;
        }
        let (l, o) = (&self.limbs[i], &self.limbs[1 - i]);
        let own = l.neutral[0] - o.neutral[0];
        let joints = (l.contact - l.heel).dot(self.forward).abs();
        Some((
            own.signum(),
            FOOT_ROOM * own.abs(),
            2.2 * joints + 0.5 * own.abs(),
        ))
    }
}
pub(crate) struct Cycle {
    pub clip: String,
    pub period: f64,
    pub offsets: Vec<f64>,
    pub duty: Vec<f64>,
    pub speed: f64,
    pub root_bob: f64,
    pub phase0: f64,
}
pub(crate) struct ActClip {
    pub duration: f64,
    pub root: Vec<(f64, [f64; 2], f64)>, /*t, [right,fwd], yaw rad*/
    pub hit_s: Option<f64>,
    pub locked: Vec<Vec<bool>>, /*[60 Hz frame][limb]*/
    pub poses: Vec<Vec<Tr>>,    /*60 Hz, root horizontal removed*/
}
pub(crate) struct Clips {
    pub cycles: BTreeMap<String, Cycle>, /*gait name*/
    pub acts: BTreeMap<usize, ActClip>,  /*move index*/
}
/// One output frame. `center` = body-centre ground point (y = ground_y); `yaw` = heading of the
/// body forward in rad (continuous, not wrapped); `bank` rad, + = top toward body right; `pitch`
/// rad, + = top toward forward, includes -atan((dy_front-dy_hind)/girdle_dist); `girdle_dy` =
/// [hind, front] vertical offsets from rest; `spine_heading[k]` = heading for `spine[k]`; `phase` =
/// gait clock in cycles; `speed` model units/s; `act_t` = seconds into the act clip.
pub(crate) struct Sample {
    pub t: f64,
    pub com: V,
    pub center: V,
    pub yaw: f64,
    pub bank: f64,
    pub pitch: f64,
    pub girdle_dy: [f64; 2],
    pub spine_heading: Vec<f64>,
    pub phase: f64,
    pub speed: f64,
    pub mv: usize,
    pub act_t: Option<f64>,
    pub flight: bool,
}
pub(crate) struct Step {
    pub limb: usize,
    pub td: f64,
    pub lo: f64,
    pub at: V,
}
/// `moves` = {cols, rows} table; `limits` rows follow cols [what,field,t0,t1,want,used]; `jerk` per
/// sample, m/s^3.
pub(crate) struct Planned {
    pub samples: Vec<Sample>, /*per output frame*/
    pub steps: Vec<Step>,
    pub moves: J,
    pub limits: Vec<J>,
    pub derived: J,
    pub jerk: Vec<f64>,
    pub adjusted: Vec<(String, J, J, &'static str)>,
}
pub(crate) struct Built {
    pub poses: Vec<Vec<Tr>>,
    pub events: J,
    pub report: J,
    pub duration: f64,
    pub travel: [[f64; 3]; 2],
    pub adjusted: Vec<(String, J, J, &'static str)>,
}

/// `tuning` keys and the values used when the request leaves them out (w3p§2.3.8, two-element keys
/// are [quadruped, biped] / [yaw, pitch]).
const TUNING: [(&str, &[f64]); 38] = [
    ("support_frac", &[0.25]),
    ("plantigrade_frac", &[0.12]),
    ("stand_speed_frac", &[0.05]),
    ("turn_step_deg", &[30., 45.]),
    ("square_frac", &[0.15]),
    ("load_ramp", &[0.1]),
    ("bob_scale", &[0.6]),
    ("bob_smooth", &[0.15]),
    ("heel_strike_deg", &[12.]),
    ("flat_u", &[0.12]),
    ("heel_off_u", &[0.6]),
    ("toe_off_deg", &[35.]),
    ("digi_roll_u", &[0.7]),
    ("digi_roll_deg", &[30.]),
    ("lock_height_frac", &[0.04]),
    ("lock_speed_frac", &[0.1]),
    ("head_max_deg", &[60., 30.]),
    ("windup_t", &[1.5]),
    ("windup_back", &[0.15]),
    ("windup_down", &[0.15]),
    ("push_t", &[1.]),
    ("takeoff_deg", &[25.]),
    ("absorb_frac", &[0.2]),
    ("settle_t", &[3.]),
    ("settle_zeta", &[0.4]),
    ("settle_w", &[1.2]),
    ("lunge_depth", &[0.28]),
    ("lunge_max", &[0.6]),
    ("lunge_max_biped", &[1.2]),
    ("tail_tone", &[1.8]),
    ("tail_zeta", &[0.3]),
    ("com_iters", &[2.]),
    ("foot_pad", &[0.04]),
    ("contact_band", &[0.02]),
    ("move_walk_fr", &[0.5]),
    ("move_gallop_fr", &[2.5]),
    ("hind_land_frac", &[0.5]),
    ("extend_cycles", &[2.]),
];
/// `style` values used when the request leaves them out (`pitch_lean` depends on the body:
/// plan.rs).
const STYLE: [(&str, &[f64]); 6] = [
    ("bob", &[1.]),
    ("bank", &[1.]),
    ("spine_follow", &[1.]),
    ("head_lead_s", &[0.4]),
    ("counter_rotation_deg", &[5., 4.]),
    ("arm_swing_deg", &[15.]),
];
const DO: &str = "walk, trot, run, gallop, move, turn, stop, hold, lunge, pounce, act";

fn at<T>(path: &str, r: R<T>) -> R<T> {
    r.map_err(|e| format!("{path}: {e}").into())
}
fn value(d: &[f64]) -> J {
    match d {
        [x] => J::Num(*x),
        _ => nums(d.iter().copied()),
    }
}
fn xy(v: &J, path: &str) -> R<[f64; 2]> {
    at(path, v.numbers::<2>())
}

/// The `locomotion` object -> typed moves; every shape rejection of w3p§2.1 happens here. Errors
/// start "locomotion.".
pub(crate) fn parse(spec: &J, g: f64) -> R<Request> {
    let moves = at("locomotion.moves", spec["moves"].items())?
        .iter()
        .enumerate()
        .map(|(i, m)| parse_move(m, &format!("locomotion.moves.{i}")))
        .collect::<R<Vec<_>>>()?;
    let start = &spec["start"];
    let start_at = match &start["at"] {
        J::Null => None,
        v => Some(xy(v, "locomotion.start.at")?),
    };
    let start_face = match &start["face_deg"] {
        J::Null => None,
        v => Some(at("locomotion.start.face_deg", v.f())?),
    };
    let cycle_clips = match &spec["cycle_clips"] {
        J::Bool(false) => None,
        J::Null | J::Bool(true) => Some(BTreeMap::new()),
        v => {
            let mut m = BTreeMap::new();
            for (k, c) in at("locomotion.cycle_clips", v.obj())? {
                let name = at(&format!("locomotion.cycle_clips.{k}"), c.s())?;
                m.insert(k.clone(), name.to_string());
            }
            Some(m)
        }
    };
    if let J::Obj(gaits) = &spec["gaits"] {
        for (name, o) in gaits {
            if let (J::Num(v), J::Num(l), J::Num(f)) =
                (&o["speed_mps"], &o["stride_m"], &o["cadence_hz"])
            {
                // tolerance of the 0.001 rounding in the derived echo, so the echo copies back
                if (v - l * f).abs() > 5e-4 * (1. + l.abs() + f.abs()) {
                    return fail(&format!(
                        "locomotion.gaits.{name}: speed_mps {v} != stride_m {l} x cadence_hz {f}; give two of the three"
                    ));
                }
            }
        }
    }
    let mut tuning: BTreeMap<String, J> = TUNING
        .iter()
        .map(|(k, d)| (k.to_string(), value(d)))
        .collect();
    if let J::Obj(t) = &spec["tuning"] {
        for (k, v) in t {
            let path = format!("locomotion.tuning.{k}");
            let Some((_, d)) = TUNING.iter().find(|(n, _)| *n == k.as_str()) else {
                let names: Vec<&str> = TUNING.iter().map(|(n, _)| *n).collect();
                return fail(&format!(
                    "{path}: unknown key; accepted: {}",
                    names.join(", ")
                ));
            };
            if d.len() == 1 {
                at(&path, v.f())?;
            } else {
                at(&path, v.numbers::<2>())?;
            }
            tuning.insert(k.clone(), v.clone());
        }
    }
    let mut style = match &spec["style"] {
        J::Null => J::Obj(BTreeMap::new()),
        v @ J::Obj(_) => v.clone(),
        v => {
            return fail(&format!(
                "locomotion.style: expected object, got {}",
                v.got()
            ));
        }
    };
    for (k, d) in STYLE {
        if style[k] == J::Null {
            style[k] = value(d);
        }
    }
    if style["foot_roll"] == J::Null {
        style["foot_roll"] = J::Bool(true);
    }
    let idle = match &spec["idle"] {
        J::Null => None,
        v => Some(at("locomotion.idle", v.s())?.to_string()),
    };
    let compact = match &spec["report"] {
        J::Null => false,
        v => match at("locomotion.report", v.s())? {
            "full" => false,
            "compact" => true,
            x => {
                return fail(&format!(
                    "locomotion.report: '{x}'; accepted: full, compact"
                ));
            }
        },
    };
    Ok(Request {
        moves,
        start_at,
        start_face,
        cycle_clips,
        gaits: spec["gaits"].clone(),
        limits: spec["limits"].clone(),
        body: spec["body"].clone(),
        style,
        follow: spec["follow_through"].clone(),
        tuning,
        g,
        idle,
        compact,
    })
}

fn parse_move(m: &J, path: &str) -> R<Move> {
    let f = |k: &str| format!("{path}.{k}");
    let has = |k: &str| m[k] != J::Null;
    let num = |k: &str| -> R<Option<f64>> {
        match &m[k] {
            J::Null => Ok(None),
            v => at(&f(k), v.f()).map(Some),
        }
    };
    let d = at(&f("do"), m["do"].s())?;
    let kind = match d {
        "walk" => Kind::Travel(Some(Gait::Walk)),
        "trot" => Kind::Travel(Some(Gait::Trot)),
        "run" => Kind::Travel(Some(Gait::Run)),
        "gallop" => Kind::Travel(Some(Gait::Gallop)),
        "move" => Kind::Travel(None),
        "turn" => Kind::Turn,
        "stop" => Kind::Stop,
        "hold" => Kind::Hold,
        "lunge" => Kind::Lunge,
        "pounce" => Kind::Pounce,
        "act" => Kind::Act,
        x => return fail(&format!("{}: '{x}'; accepted: {DO}", f("do"))),
    };
    for (a, b) in [
        ("to", "by"),
        ("to", "dist_m"),
        ("by", "dist_m"),
        ("speed_mps", "s"),
        ("clip", "keyposes"),
    ] {
        if has(a) && has(b) {
            return fail(&format!("{path}: give {a} or {b}, not both"));
        }
    }
    if has("via") && !has("to") {
        return fail(&format!("{}: via needs to", f("via")));
    }
    let (speed, s, turn_deg) = (num("speed_mps")?, num("s")?, num("turn_deg")?);
    if let Some(x) = s.filter(|x| *x <= 0.) {
        return fail(&format!("{}: {x}; accepted: seconds > 0", f("s")));
    }
    for k in [
        "speed_mps",
        "dist_m",
        "hit_s",
        "blend_s",
        "windup_s",
        "settle_s",
    ] {
        if let Some(x) = num(k)?.filter(|x| *x < 0.) {
            return fail(&format!("{}: {x}; accepted: >= 0", f(k)));
        }
    }
    let act = if has("clip") {
        Some(ActSrc::Clip(at(&f("clip"), m["clip"].s())?.to_string()))
    } else if has("keyposes") {
        Some(ActSrc::Keys(m["keyposes"].clone()))
    } else {
        None
    };
    let travel = matches!(kind, Kind::Travel(_));
    let leap = matches!(kind, Kind::Lunge | Kind::Pounce);
    match &kind {
        Kind::Turn if turn_deg.is_none() && !has("face") => {
            return fail(&format!("{path}: turn needs turn_deg or face"));
        }
        Kind::Turn if turn_deg.is_some() && has("face") => {
            return fail(&format!("{path}: give turn_deg or face, not both"));
        }
        Kind::Lunge | Kind::Pounce if !has("to") && !has("by") => {
            return fail(&format!("{path}: {d} needs to or by"));
        }
        Kind::Act if act.is_none() => return fail(&format!("{path}: act needs clip or keyposes")),
        _ => {}
    }
    if act.is_some() && !leap && !matches!(kind, Kind::Act) {
        return fail(&format!(
            "{path}: clip/keyposes are read by act, lunge and pounce, not {d}"
        ));
    }
    let geo = if has("to") {
        let via = at(&f("via"), m["via"].list())?
            .iter()
            .enumerate()
            .map(|(k, p)| xy(p, &format!("{path}.via.{k}")))
            .collect::<R<Vec<_>>>()?;
        Geometry::To {
            via,
            to: xy(&m["to"], &f("to"))?,
        }
    } else if has("by") {
        Geometry::By(xy(&m["by"], &f("by"))?)
    } else {
        match (travel, turn_deg) {
            (true, Some(turn_deg)) => Geometry::Arc {
                dist: num("dist_m")?,
                turn_deg,
            },
            (true, None) => Geometry::Straight(num("dist_m")?),
            _ => Geometry::InPlace,
        }
    };
    let face = match &m["face"] {
        J::Null if travel || leap => Face::Path,
        J::Null => Face::Keep,
        J::Str(x) if x == "path" => Face::Path,
        J::Str(x) if x == "keep" => Face::Keep,
        J::Num(x) => Face::Deg(*x),
        v @ J::Arr(_) => Face::Point(xy(v, &f("face"))?),
        v => {
            return fail(&format!(
                "{}: expected \"path\", \"keep\", degrees or [x,z], got {}",
                f("face"),
                v.got()
            ));
        }
    };
    Ok(Move {
        kind,
        geo,
        face,
        speed,
        s,
        turn_deg,
        act,
        hit_s: num("hit_s")?,
        blend_s: num("blend_s")?.unwrap_or(0.2),
        windup_s: num("windup_s")?,
        settle_s: num("settle_s")?,
    })
}

/// The whole locomotion source: one pose per output frame (n = ceil(duration*fps)+1), GLB events,
/// the reply object (`result.locomotion`, already compact when asked) and the caller-given values
/// the plan did not reach. `adjusted` fields are relative to the op root
/// (`locomotion.moves.0.speed_mps`); the caller emits them. `base` is the Body the caller resolved
/// from its `rig_roles` (the only source of role picks).
pub(crate) fn build(
    m: &Model,
    spec: &J,
    base: &crate::body::Body,
    fps: f64,
    g: f64,
    skip_bones: &[usize],
) -> R<Built> {
    let req = parse(spec, g)?;
    let body = body::resolve(m, &req, base)?;
    let clips = pose::measure_clips(m, &body, &req, fps)?;
    let mut planned = plan::plan(&body, &req, &clips, fps)?;
    let follow = pose::follow_chains(m, &body, &req, skip_bones)?;
    planned.derived["follow_through"] = arr(follow.iter().map(|(b, hz, zeta)| {
        obj([
            ("bones", arr(b.iter().map(|&i| st(&m.names[i])))),
            ("hz", J::Num((hz * 1000.).round() / 1000.)),
            ("zeta", J::Num((zeta * 1000.).round() / 1000.)),
        ])
    }));
    let (poses, contact) = pose::synthesize(m, &body, &req, &clips, &planned, fps, skip_bones)?;
    let (report, events) = measure::report(m, &body, &req, &clips, &planned, &poses, &contact, fps);
    let mut travel = [[0f64; 3]; 2];
    for s in &planned.samples {
        let d = s.center - body.center;
        for (i, x) in [d.0, (s.girdle_dy[0] + s.girdle_dy[1]) / 2., d.2]
            .into_iter()
            .enumerate()
        {
            travel[0][i] = travel[0][i].min(x);
            travel[1][i] = travel[1][i].max(x);
        }
    }
    Ok(Built {
        poses,
        events,
        report,
        duration: planned.samples.last().map_or(0., |s| s.t),
        travel,
        adjusted: planned.adjusted,
    })
}
