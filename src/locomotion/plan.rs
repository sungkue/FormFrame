//! Planner (w3p§2.3.2-2.3.4): path, speed and yaw, the gait clock and footholds, the vertical per
//! girdle and the COM from the support (cart-table ZMP). Pure math on the output-fps grid.
//! Positions and speeds are model units (g = 9.81/mpu); reply values are metres, seconds and
//! degrees.
use super::{
    ActClip, ActSrc, BodyKind, Clips, Face, Gait, Geometry, Girdle, Kind, LocoBody, Planned,
    Request, Sample, Step,
};
use crate::json::{J, arr, num, obj, st};
use crate::{R, V, fail};
use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::PI;

type P = [f64; 2];
const NAMES: [&str; 4] = ["walk", "trot", "run", "gallop"];
const GAITS: [Gait; 4] = [Gait::Walk, Gait::Trot, Gait::Run, Gait::Gallop];
const WALK: usize = 0;
/// Froude number v^2/(g h) of each gait's default speed (Alexander & Jayes 1983).
const FR0: [f64; 4] = [0.2, 0.9, 1.6, 3.0];
/// Duty factor a - b*Fr clamped to [lo, hi], per gait (fit of the Alexander & Jayes trend; human
/// walk .62, run .35).
const DUTY: [[f64; 4]; 4] = [
    [0.68, 0.2, 0.52, 0.8],
    [0.5, 0.08, 0.3, 0.5],
    [0.42, 0.04, 0.2, 0.45],
    [0.38, 0.03, 0.15, 0.4],
];
/// Swing clearance and crouch per gait, in hip heights.
const SWING: [f64; 4] = [0.08, 0.12, 0.2, 0.2];
const CROUCH: [f64; 4] = [0.03, 0.06, 0.06, 0.1];
/// Time step of the internal speed profile (s).
const DT: f64 = 1. / 480.;
/// Half the foot spread a biped lunge ends in, and the farthest a planted foot may trail its hip
/// while the hips are at rest height, in leg lengths (the hips then sink 0.13 leg lengths).
const LUNGE_SPLIT: f64 = 0.5;
/// Fraction of a lunge's push before which its front foot does not land.
const LUNGE_LAND: f64 = 0.6;
/// A sidestep's stepping rate at most, over the gait's own at its default speed.
const SIDE_CADENCE: f64 = 1.3;
/// Share of the lean a leap keeps while it brakes.
const BRAKE_LEAN: f64 = 0.35;
/// The most a girdle rises or sinks on the spring of a trot, run or gallop, in COM heights.
const MAX_SPRING: f64 = 0.1;
/// How far a gallop's feet may land from under the hips to speed up or brake, in leg lengths.
const GALLOP_REACH: f64 = 0.3;
/// A limb's scheduled swing: (limb, liftoff, touchdown, landing point), seconds from the segment
/// start; without a landing point it lands under the hip.
type Swing = (usize, f64, f64, Option<P>);

fn add(a: P, b: P) -> P {
    [a[0] + b[0], a[1] + b[1]]
}
fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1]]
}
fn mul(a: P, k: f64) -> P {
    [a[0] * k, a[1] * k]
}
fn dot(a: P, b: P) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}
fn norm(a: P) -> f64 {
    a[0].hypot(a[1])
}
fn dir(y: f64) -> P {
    [y.sin(), y.cos()]
}
/// Body [right, forward] -> world xz at heading `y` (right = (-cos y, sin y)).
fn rot(y: f64, b: P) -> P {
    let (s, c) = y.sin_cos();
    [-c * b[0] + s * b[1], s * b[0] + c * b[1]]
}
fn unrot(y: f64, w: P) -> P {
    let (s, c) = y.sin_cos();
    [-c * w[0] + s * w[1], s * w[0] + c * w[1]]
}
fn hdg(d: P) -> f64 {
    d[0].atan2(d[1])
}
fn wrap(a: f64) -> f64 {
    (a + PI).rem_euclid(2. * PI) - PI
}
fn smooth(x: f64) -> f64 {
    let x = x.clamp(0., 1.);
    x * x * (3. - 2. * x)
}
/// Quintic ease 0 -> 1 with zero speed and acceleration at both ends.
fn smoother(x: f64) -> f64 {
    let x = x.clamp(0., 1.);
    x * x * x * (x * (6. * x - 15.) + 10.)
}
/// Peak acceleration of `smoother` per unit distance and unit time squared: 10 / sqrt(3).
const SMOOTHER_PEAK_ACC: f64 = 5.773_502_691_896_258;
fn lerp(a: f64, b: f64, w: f64) -> f64 {
    a + (b - a) * w
}
/// From rest at `a`, covering `d` over unit time and leaving at speed `v` (per unit time): a + d
/// s^(v/d).
fn push(a: f64, d: f64, v: f64, s: f64) -> f64 {
    a + d * s.powf((v / d.max(1e-12)).max(1.))
}
fn rn(x: f64, k: f64) -> J {
    J::Num((x * k).round() / k)
}
fn xz(v: V) -> P {
    [v.0, v.2]
}
fn mean(a: &[f64]) -> f64 {
    a.iter().sum::<f64>() / a.len().max(1) as f64
}
fn integrate(a: &[f64], dt: f64) -> Vec<f64> {
    let mut acc = 0.;
    a.iter()
        .map(|x| {
            acc += x * dt;
            acc
        })
        .collect()
}
fn detrend(y: &mut [f64]) {
    let n = y.len() as f64;
    let (mx, my) = ((n - 1.) / 2., y.iter().sum::<f64>() / n);
    let (mut sxy, mut sxx) = (0., 0.);
    for (i, v) in y.iter().enumerate() {
        sxy += (i as f64 - mx) * (v - my);
        sxx += (i as f64 - mx).powi(2);
    }
    let k = if sxx > 0. { sxy / sxx } else { 0. };
    for (i, v) in y.iter_mut().enumerate() {
        *v -= my + k * (i as f64 - mx);
    }
}

#[derive(Clone, Copy)]
struct Lim {
    acc: f64,
    dec: f64,
    lat: f64,
    jerk: f64,
    yaw: f64,
    yaw_acc: f64,
    mu: f64,
}
struct Gp {
    v: f64,
    o: Vec<f64>,
    beta: Vec<f64>,
    swing: f64,
    crouch: f64,
    f_ref: f64,
    v_ref: f64,
    clip: Option<String>,
    lim: Lim,
}
impl Gp {
    /// Stride grows as v^0.6 (Alexander 1976: stride/h = 2.3 Fr^0.3), so cadence grows as v^0.4.
    fn cad(&self, v: f64) -> f64 {
        self.f_ref * (v.max(0.) / self.v_ref).powf(0.4)
    }
}

struct Ctx<'a> {
    b: &'a LocoBody,
    req: &'a Request,
    clips: &'a Clips,
    fps: f64,
    g: f64,
    u: f64,
    h: f64,
    hc: f64,
    gps: Vec<Gp>,
    /// Forward position of the hind / front contacts (body frame).
    off: [f64; 2],
    /// Rest COM in the body frame, and its offset from the rest support reference.
    com_body: P,
    delta: P,
    share: f64,
    n_g: [usize; 2],
    span: f64,
    stand_v: f64,
    turn_step: f64,
}

impl<'a> Ctx<'a> {
    fn new(b: &'a LocoBody, req: &'a Request, clips: &'a Clips, fps: f64) -> R<Ctx<'a>> {
        let (g, h) = (req.g, b.hip_h);
        let (mut sum, mut n_g) = ([[0.; 2]; 2], [0usize; 2]);
        for l in &b.limbs {
            let k = (l.girdle == Girdle::Front) as usize;
            sum[k] = add(sum[k], l.neutral);
            n_g[k] += 1;
        }
        let m = |k: usize| {
            if n_g[k] > 0 {
                mul(sum[k], 1. / n_g[k] as f64)
            } else {
                mul(sum[1 - k], 1. / n_g[1 - k].max(1) as f64)
            }
        };
        let share = if n_g[0] > 0 && n_g[1] > 0 {
            b.hind_share
        } else if n_g[0] > 0 {
            1.
        } else {
            0.
        };
        let com_body = unrot(hdg(xz(b.forward)), sub(xz(b.com_rest), xz(b.center)));
        let fwd = b.limbs.iter().map(|l| l.neutral[1]);
        let span = fwd.clone().fold(f64::MIN, f64::max) - fwd.fold(f64::MAX, f64::min);
        let ts = at_t(
            "turn_step_deg",
            req.tuning
                .get("turn_step_deg")
                .unwrap_or(&J::Null)
                .numbers::<2>(),
        )?;
        let mut c = Ctx {
            b,
            req,
            clips,
            fps,
            g,
            u: 9.81 / g,
            h,
            hc: (b.com_rest.1 - b.ground_y).max(1e-6 * h),
            gps: vec![],
            off: [m(0)[1], m(1)[1]],
            com_body,
            delta: sub(com_body, add(mul(m(0), share), mul(m(1), 1. - share))),
            share,
            n_g,
            span: span.max(0.),
            stand_v: 0.,
            turn_step: ts[(b.kind == BodyKind::Biped) as usize].to_radians(),
        };
        c.stand_v = c.tn("stand_speed_frac")? * (g * h).sqrt();
        c.gps = GAITS.iter().map(|&gt| c.gait(gt)).collect::<R<Vec<_>>>()?;
        Ok(c)
    }
    /// A gait posed from its cycle clip keeps the clip's vertical root motion when its range is at
    /// least 0.01 h.
    fn clip_bob(&self, g: usize) -> bool {
        self.gps[g].clip.is_some()
            && self
                .clips
                .cycles
                .get(NAMES[g])
                .is_some_and(|c| c.root_bob >= 0.01 * self.h)
    }
    fn tn(&self, k: &str) -> R<f64> {
        at_t(k, self.req.tuning.get(k).unwrap_or(&J::Null).f())
    }
    fn style(&self, k: &str) -> R<f64> {
        self.req.style[k]
            .f()
            .map_err(|e| format!("locomotion.style.{k}: {e}").into())
    }
    fn pitch_lean(&self) -> R<f64> {
        match self.req.style["pitch_lean"] {
            J::Null => Ok(if self.b.kind == BodyKind::Biped {
                1.
            } else {
                0.5
            }),
            _ => self.style("pitch_lean"),
        }
    }
    fn face_yaw(&self, f: &Face, p: P, y: f64) -> f64 {
        match f {
            Face::Path | Face::Keep => y,
            Face::Deg(d) => d.to_radians(),
            Face::Point(q) => hdg(sub(*q, p)),
        }
    }

    /// Hildebrand 1965/1977 footfall phases: biped L0 R.5; lateral-sequence walk; trot diagonals;
    /// rotary gallop.
    fn table_phase(&self, gt: Gait, i: usize) -> f64 {
        let l = &self.b.limbs[i];
        match self.b.kind {
            BodyKind::Biped => {
                if l.left {
                    0.
                } else {
                    0.5
                }
            }
            BodyKind::Quadruped => {
                // index into [HL, HR, FL, FR]
                let k = 2 * (l.girdle == Girdle::Front) as usize + (!l.left) as usize;
                match gt {
                    Gait::Walk => [0., 0.5, 0.25, 0.75][k],
                    Gait::Trot => [0., 0.5, 0.5, 0.][k],
                    _ => [0., 0.1, 0.6, 0.5][k],
                }
            }
            BodyKind::Custom => match gt {
                Gait::Walk => i as f64 / self.b.limbs.len() as f64,
                _ => (i % 2) as f64 * 0.5,
            },
        }
    }

    fn gait(&self, gt: Gait) -> R<Gp> {
        let (gi, name) = (gt as usize, NAMES[gt as usize]);
        let (g, h, u) = (self.g, self.h, self.u);
        let o = &self.req.gaits[name];
        let path = format!("locomotion.gaits.{name}");
        let num = |k: &str| -> R<Option<f64>> {
            match &o[k] {
                J::Null => Ok(None),
                v => v
                    .f()
                    .map(Some)
                    .map_err(|e| format!("{path}.{k}: {e}").into()),
            }
        };
        let (speed, stride, cad) = (
            num("speed_mps")?.map(|x| x / u),
            num("stride_m")?.map(|x| x / u),
            num("cadence_hz")?,
        );
        let v = speed
            .or(stride.zip(cad).map(|(l, f)| l * f))
            .unwrap_or((FR0[gi] * g * h).sqrt());
        let fr = v * v / (g * h);
        let lam = stride
            .or(cad.map(|f| v / f))
            .unwrap_or(2.3 * h * fr.powf(0.3));
        let cyc = self
            .clips
            .cycles
            .get(name)
            .filter(|c| stride.is_none() && cad.is_none() && c.period > 0. && c.speed > 0.);
        let (f_ref, v_ref) = cyc.map_or((v / lam, v), |c| (1. / c.period, c.speed));
        let n = self.b.limbs.len();
        let [a, k, lo, hi] = DUTY[gi];
        let beta = match (num("duty")?, cyc) {
            (Some(d), _) => vec![d; n],
            (None, Some(c)) => c.duty.clone(),
            (None, None) => vec![(a - k * fr).clamp(lo, hi); n],
        };
        let mut offs: Vec<f64> = match cyc {
            Some(c) => c.offsets.clone(),
            None => (0..n).map(|i| self.table_phase(gt, i)).collect(),
        };
        if let J::Obj(ph) = &o["phase"] {
            for (key, x) in ph {
                let Some(i) = self.b.limbs.iter().position(|l| l.key == *key) else {
                    let keys: Vec<&str> = self.b.limbs.iter().map(|l| l.key.as_str()).collect();
                    return fail(&format!(
                        "{path}.phase.{key}: no limb '{key}'; limbs: {}",
                        keys.join(",")
                    ));
                };
                offs[i] = x.f().map_err(|e| format!("{path}.phase.{key}: {e}"))?;
            }
        }
        let lim = self.limits(
            v,
            f_ref * (v / v_ref).powf(0.4),
            fr,
            matches!(gt, Gait::Gallop),
        )?;
        Ok(Gp {
            v,
            o: offs,
            beta,
            swing: num("swing_h_m")?.map_or(SWING[gi] * h, |x| x / u),
            crouch: num("crouch_m")?.map_or(CROUCH[gi] * h, |x| x / u),
            f_ref,
            v_ref,
            clip: cyc.map(|c| c.clip.clone()),
            lim,
        })
    }

    fn limits(&self, v: f64, f: f64, fr: f64, gallop: bool) -> R<Lim> {
        let (g, h, u) = (self.g, self.h, self.u);
        let l = &self.req.limits;
        let num = |k: &str| -> R<Option<f64>> {
            match &l[k] {
                J::Null => Ok(None),
                x => x
                    .f()
                    .map(Some)
                    .map_err(|e| format!("locomotion.limits.{k}: {e}").into()),
            }
        };
        let mu = num("friction")?.unwrap_or(0.8);
        // ZMP bound g*d/h_com, d = COM ground point to the support edge mid-step: half the contact
        // spread + stride/4.
        let d = self.span / 2. + v / f / 4.;
        let mut acc0 = (v * f).min(mu * g).min(g * d / self.hc);
        if gallop {
            // One girdle at a time carries a gallop, so to speed up or brake its feet land that
            // far behind or ahead of the hips; past this the leg no longer reaches.
            let leg = self.b.limbs.iter().map(|l| l.len).fold(f64::MAX, f64::min);
            acc0 = acc0.min(g * GALLOP_REACH * leg / self.hc);
        }
        let acc = num("accel_mps2")?.map_or(acc0, |x| x / u);
        let yaw = num("yaw_rate_dps")?.map_or(0.6 * (g / h).sqrt(), f64::to_radians);
        Ok(Lim {
            acc,
            dec: num("decel_mps2")?.map_or(acc0, |x| x / u),
            lat: num("lat_accel_mps2")?.map_or((0.5 * g * fr.sqrt()).min(mu * g), |x| x / u),
            jerk: num("jerk_mps3")?.map_or(2. * acc * f, |x| x / u),
            yaw,
            yaw_acc: num("yaw_accel_dps2")?.map_or(yaw * (g / h).sqrt(), f64::to_radians),
            mu,
        })
    }
}

fn at_t<T>(k: &str, r: R<T>) -> R<T> {
    r.map_err(|e| format!("locomotion.tuning.{k}: {e}").into())
}

#[derive(Clone, Copy, PartialEq)]
enum Ft {
    Down(usize),
    /// Swing driven by the gait clock.
    Clock,
    /// Swing with a scheduled landing, or a limb an act clip leaves free.
    Air,
}
#[derive(Clone)]
struct Pose {
    pos: P,
    yaw: f64,
    speed: f64,
    mv: usize,
    gait: usize,
    turning: bool,
    act_t: Option<f64>,
    dy: f64,
    crouch: f64,
    /// Share of the travel that goes sideways (0 along the facing, 1 square to it).
    side: f64,
    /// COM prescribed (act, lunge, pounce) instead of solved from the support.
    fixed: bool,
    spine: Option<Vec<f64>>,
}
impl Pose {
    fn still(pos: P, yaw: f64, mv: usize) -> Pose {
        Pose {
            pos,
            yaw,
            speed: 0.,
            mv,
            gait: WALK,
            turning: false,
            act_t: None,
            dy: 0.,
            crouch: 0.,
            side: 0.,
            fixed: false,
            spine: None,
        }
    }
}
enum Mode<'m> {
    Gait,
    Still,
    Events(Vec<Swing>),
    Act(&'m ActClip),
}
struct Frm {
    t: f64,
    q: Pose,
    phi: f64,
    f: f64,
    ws: f64,
}
struct Info {
    t0: f64,
    t1: f64,
    /// Seconds turning in place.
    turn: f64,
    dist: f64,
    gait: Option<usize>,
    src: String,
}

/// Frames, the gait clock and the contact schedule, advanced segment by segment.
struct Sim<'c, 'a> {
    c: &'c Ctx<'a>,
    t: f64,
    end: Option<f64>,
    last: Pose,
    fr: Vec<Frm>,
    steps: Vec<Step>,
    ft: Vec<Ft>,
    phi: f64,
    f_last: f64,
    mix: Option<(usize, usize, f64)>,
    info: Vec<Info>,
    limits: Vec<J>,
    adjusted: Vec<(String, J, J, &'static str)>,
    used: BTreeSet<usize>,
    /// How far a lunge left the hips lowered. Standing keeps it; the next other segment rises out
    /// of it over `rise` = (start, seconds).
    low: f64,
    rise: Option<(f64, f64)>,
}

impl<'c, 'a> Sim<'c, 'a> {
    fn new(c: &'c Ctx<'a>, p0: P, y0: f64) -> Self {
        let steps = c.b.limbs.iter().enumerate().map(|(i, l)| {
            let at = add(p0, rot(y0, l.neutral));
            Step {
                limb: i,
                td: 0.,
                lo: f64::INFINITY,
                at: V(at[0], c.b.ground_y, at[1]),
            }
        });
        let info = c.req.moves.iter().map(|_| Info {
            t0: f64::NAN,
            t1: f64::NAN,
            turn: 0.,
            dist: 0.,
            gait: None,
            src: "proc".into(),
        });
        Sim {
            c,
            t: 0.,
            end: None,
            last: Pose::still(p0, y0, 0),
            steps: steps.collect(),
            ft: (0..c.b.limbs.len()).map(Ft::Down).collect(),
            fr: vec![],
            phi: 0.,
            f_last: 0.,
            mix: None,
            info: info.collect(),
            limits: vec![],
            adjusted: vec![],
            used: BTreeSet::new(),
            low: 0.,
            rise: None,
        }
    }
    fn low_at(&self, t: f64) -> f64 {
        self.low
            * self
                .rise
                .map_or(1., |(t0, d)| 1. - smooth((t - t0) / d.max(1e-9)))
    }
    /// A biped's landing point moved off the other foot when it would stand on it or across it.
    fn clear_of_other(&self, i: usize, at: P, yaw: f64) -> P {
        let Some((side, need, len)) = self.c.b.foot_room(i) else {
            return at;
        };
        // planted, or in the air on its way from there
        let Some(o) = self.steps.iter().rfind(|s| s.limb == 1 - i) else {
            return at;
        };
        let d = unrot(yaw, sub(at, xz(o.at)));
        // feet turned against each other need more: a toe or heel swings across the gap
        let k = ((o.td * self.c.fps) as usize).min(self.fr.len().saturating_sub(1));
        let turned = self.fr.get(k).map_or(0., |f| (yaw - f.q.yaw).sin().abs());
        let miss = need + 0.25 * len * turned - side * d[0];
        if d[1].abs() >= len || miss <= 0. {
            return at;
        }
        add(at, rot(yaw, [side * miss, 0.]))
    }
    fn mark(&mut self, i: usize, t0: f64, t1: f64, dist: f64, gait: Option<usize>, src: String) {
        let m = &mut self.info[i];
        (m.t0, m.t1, m.dist, m.gait, m.src) = (m.t0.min(t0), m.t1.max(t1), dist, gait, src);
    }
    fn limit(&mut self, what: &str, field: &str, t0: f64, t1: f64, want: f64, used: f64) {
        self.limits.push(arr([
            st(what),
            st(field),
            rn(t0, 100.),
            rn(t1, 100.),
            rn(want, 1000.),
            rn(used, 1000.),
        ]));
    }
    fn touch(&mut self, i: usize, td: f64, at: P) {
        self.steps.push(Step {
            limb: i,
            td,
            lo: f64::INFINITY,
            at: V(at[0], self.c.b.ground_y, at[1]),
        });
        self.ft[i] = Ft::Down(self.steps.len() - 1);
    }
    fn lift(&mut self, i: usize, lo: f64, to: Ft) {
        if let Ft::Down(s) = self.ft[i] {
            self.steps[s].lo = lo.max(self.steps[s].td);
        }
        self.ft[i] = to;
    }
    /// Seconds until the clock-driven swings in progress land (the clock runs on at f_last).
    fn pending(&self) -> f64 {
        (0..self.ft.len())
            .filter(|&k| self.ft[k] == Ft::Clock)
            .map(|k| (1. - (self.phi - self.ob(k).0).rem_euclid(1.)) / self.f_last.max(1e-9))
            .fold(0., f64::max)
    }
    fn w(&self) -> f64 {
        self.mix
            .map_or(1., |(_, _, p)| (self.phi - p).clamp(0., 1.))
    }
    /// A gait change blends phase offsets and duty over one cycle (a change during a blend restarts
    /// from its target).
    fn blend_to(&mut self, g: usize) {
        match self.mix {
            Some((_, b, _)) if b == g => {}
            Some((_, b, _)) => self.mix = Some((b, g, self.phi)),
            None => self.mix = Some((g, g, self.phi)),
        }
    }
    fn ob(&self, i: usize) -> (f64, f64) {
        let (a, b, _) = self.mix.unwrap_or((WALK, WALK, 0.));
        let (ga, gb, w) = (&self.c.gps[a], &self.c.gps[b], self.w());
        let d = gb.o[i] - ga.o[i];
        (
            ga.o[i] + (d - d.round()) * w,
            lerp(ga.beta[i], gb.beta[i], w),
        )
    }
    fn cad(&self, q: &Pose) -> f64 {
        let gw = &self.c.gps[WALK];
        if q.turning {
            return gw.cad(gw.v);
        }
        let (a, b, _) = self.mix.unwrap_or((q.gait, q.gait, 0.));
        let f = lerp(
            self.c.gps[a].cad(q.speed),
            self.c.gps[b].cad(q.speed),
            self.w(),
        );
        // Going sideways the feet close instead of passing: shorter steps, at a higher rate.
        match self.c.side_stride(q.gait) {
            Some(lam) if q.side > 0. => {
                let gp = &self.c.gps[q.gait];
                f.max((q.speed * q.side / lam).min(2. * gp.cad(gp.v)))
            }
            _ => f,
        }
    }
    /// Start phase after standing: fewest limbs in swing, those nearest their liftoff.
    /// Out of a lunge the trailing foot comes along at once, before the body leaves it behind.
    fn pick_phi(&self, q: &Pose, next: P) -> f64 {
        if self.low != 0. {
            let ahead = |i: usize| match self.ft[i] {
                Ft::Down(s) => dot(sub(xz(self.steps[s].at), q.pos), sub(next, q.pos)),
                _ => f64::MAX,
            };
            let last = (0..self.ft.len()).min_by(|&x, &y| ahead(x).total_cmp(&ahead(y)));
            if let Some(i) = last {
                let (o, b) = self.ob(i);
                return o + b - 0.05;
            }
        }
        let score = |p: f64| {
            let (mut n, mut s) = (0, 0.);
            for i in 0..self.ft.len() {
                let (o, b) = self.ob(i);
                let u = (p - o).rem_euclid(1.);
                if u >= b {
                    n += 1;
                    s += u - b;
                }
            }
            (n, s)
        };
        (0..100)
            .map(|k| k as f64 / 100.)
            .min_by(|&x, &y| {
                let (a, b) = (score(x), score(y));
                a.0.cmp(&b.0).then(a.1.total_cmp(&b.1))
            })
            .unwrap_or(0.)
    }

    /// Samples the output frames inside [t, t + dur) from `ev` (segment time) and advances
    /// contacts.
    fn run(&mut self, dur: f64, mode: Mode, ev: &dyn Fn(f64) -> Pose) {
        let c = self.c;
        let (t0, dt, n) = (self.t, 1. / c.fps, c.b.limbs.len());
        let foot = |i: usize, t: f64| {
            let q = ev((t - t0).clamp(0., dur));
            add(q.pos, rot(q.yaw, c.b.limbs[i].neutral))
        };
        let still = matches!(mode, Mode::Still);
        let events: &[Swing] = match &mode {
            Mode::Events(e) => e,
            _ => &[],
        };
        let mut done = vec![0u8; events.len()];
        let mut k = self.fr.len();
        while (k as f64) * dt < t0 + dur - 1e-9 {
            let (tk, tp) = (k as f64 * dt, (k as f64 - 1.) * dt);
            let mut q = ev(tk - t0);
            let swinging = self.ft.contains(&Ft::Clock);
            let gait_mode = matches!(mode, Mode::Gait);
            if gait_mode {
                self.blend_to(q.gait);
            }
            let moving = gait_mode && (q.turning || q.speed >= c.stand_v);
            // Out of a lunge the hips rise once the feet step, not over feet still spread.
            if self.low != 0. && self.rise.is_none() && (moving || !gait_mode && !still) {
                let gw = &c.gps[WALK];
                self.rise = Some((tk.max(t0), 1. / gw.cad(gw.v)));
            }
            q.dy -= self.low_at(tk);
            let f = if moving {
                self.cad(&q)
            } else if swinging {
                self.f_last
            } else {
                0.
            };
            if moving && !swinging && self.fr.last().is_none_or(|p| p.f == 0.) {
                if let Some((_, b, _)) = self.mix {
                    self.mix = Some((b, b, self.phi));
                }
                self.phi = self.phi.floor() + 1. + self.pick_phi(&q, ev(tk - t0 + 0.2).pos);
            }
            let (phi0, phi1) = (self.phi, self.phi + f * dt);
            self.phi = phi1;
            if moving {
                self.f_last = f;
            }
            for i in 0..n {
                let (o, beta) = self.ob(i);
                let u1 = (phi1 - o).rem_euclid(1.);
                match self.ft[i] {
                    Ft::Down(_) if moving && u1 >= beta => {
                        let x = phi1 - (u1 - beta);
                        let lo = if x > phi0 {
                            tp + (x - phi0) / (phi1 - phi0) * dt
                        } else {
                            tp
                        };
                        self.lift(i, lo.max(0.), Ft::Clock);
                    }
                    Ft::Clock if phi1 > phi0 && u1 < beta => {
                        let td =
                            (tp + ((phi1 - u1 - phi0) / (phi1 - phi0)).clamp(0., 1.) * dt).max(0.);
                        // Raibert neutral point: under the hip at mid-stance
                        let at = foot(i, td + 0.5 * beta / f);
                        let at = self.clear_of_other(i, at, ev((td - t0).clamp(0., dur)).yaw);
                        self.touch(i, td, at);
                    }
                    _ => {}
                }
            }
            for (e, &(i, lo, td, at)) in events.iter().enumerate() {
                if done[e] == 0 && t0 + lo <= tk + 1e-9 {
                    done[e] = 1;
                    self.lift(i, t0 + lo, Ft::Air);
                }
                if done[e] == 1 && t0 + td <= tk + 1e-9 {
                    done[e] = 2;
                    self.touch(i, t0 + td, at.unwrap_or_else(|| foot(i, t0 + td)));
                }
            }
            if let Mode::Act(a) = &mode {
                let fi = (((tk - t0) * 60.).max(0.) as usize).min(a.locked.len().saturating_sub(1));
                if let Some(lk) = a.locked.get(fi) {
                    for i in 0..n {
                        match (self.ft[i], lk[i]) {
                            (Ft::Down(_), false) => self.lift(i, tk, Ft::Air),
                            (Ft::Air, true) => self.touch(i, tk, foot(i, tk)),
                            _ => {}
                        }
                    }
                }
            }
            let ws = if moving {
                let (a, b, _) = self.mix.unwrap_or((WALK, WALK, 0.));
                lerp((a != WALK) as u8 as f64, (b != WALK) as u8 as f64, self.w())
            } else {
                0.
            };
            // reported phase: limb 0 touches down at integers
            self.fr.push(Frm {
                t: tk,
                q,
                phi: phi1 - self.ob(0).0,
                f,
                ws,
            });
            k += 1;
        }
        // Events of a segment shorter than a frame, and free act limbs at the act's end.
        for (e, &(i, lo, td, at)) in events.iter().enumerate() {
            if done[e] == 0 {
                self.lift(i, t0 + lo, Ft::Air);
            }
            if done[e] < 2 {
                self.touch(i, t0 + td, at.unwrap_or_else(|| foot(i, t0 + td)));
            }
        }
        if matches!(mode, Mode::Act(_)) {
            for i in 0..n {
                if self.ft[i] == Ft::Air {
                    self.touch(i, t0 + dur, foot(i, t0 + dur));
                }
            }
        }
        self.t = t0 + dur;
        self.last = ev(dur);
        if self.rise.is_some_and(|(a, d)| self.t >= a + d) {
            (self.low, self.rise) = (0., None);
        }
    }
}

#[derive(Clone, Copy)]
struct Piece {
    p: P,
    h: f64,
    len: f64,
    k: f64,
    leg: usize,
    /// From an Arc move (else a corner turn of a polyline).
    arc: bool,
}
impl Piece {
    fn at(&self, s: f64) -> (P, f64) {
        if self.k.abs() < 1e-12 {
            return (add(self.p, mul(dir(self.h), s)), self.h);
        }
        let h1 = self.h + self.k * s;
        (
            add(
                self.p,
                [
                    (self.h.cos() - h1.cos()) / self.k,
                    (h1.sin() - self.h.sin()) / self.k,
                ],
            ),
            h1,
        )
    }
}
/// Arc-length path; beyond its ends it continues straight along the end headings.
struct Path {
    pc: Vec<Piece>,
    st: Vec<f64>,
    len: f64,
    p0: P,
    y0: f64,
}
impl Path {
    fn new(pc: Vec<Piece>, p0: P, y0: f64) -> Path {
        let mut st = vec![];
        let mut s = 0.;
        for q in &pc {
            st.push(s);
            s += q.len;
        }
        Path {
            pc,
            st,
            len: s,
            p0,
            y0,
        }
    }
    fn piece(&self, s: f64) -> Option<usize> {
        (!self.pc.is_empty() && s > 0. && s < self.len)
            .then(|| self.st.partition_point(|&x| x <= s) - 1)
    }
    fn at(&self, s: f64) -> (P, f64) {
        if let Some(j) = self.piece(s) {
            return self.pc[j].at(s - self.st[j]);
        }
        let (p, h, s) = match (self.pc.first(), self.pc.last()) {
            (Some(a), _) if s <= 0. => (a.p, a.h, s),
            (_, Some(b)) => {
                let (p, h) = b.at(b.len);
                (p, h, s - self.len)
            }
            _ => (self.p0, self.y0, s),
        };
        (add(p, mul(dir(h), s)), h)
    }
}
/// Turn of radius r from (p, heading h) toward q, then straight to q (passes through q exactly).
fn cs(pc: &mut Vec<Piece>, p: &mut P, h: &mut f64, q: P, r: f64, leg: usize) {
    let d = sub(q, *p);
    let dl = norm(d);
    if dl < 1e-9 {
        return;
    }
    let nl = [h.cos(), -h.sin()]; // positive curvature turns toward this side
    let side = dot(d, nl);
    if side.abs() > 1e-9 * dl || dot(d, dir(*h)) < 0. {
        let sg = if side >= 0. { 1. } else { -1. };
        let r = if side.abs() > 1e-12 {
            r.min(dl * dl / (2. * side.abs()))
        } else {
            r
        };
        let c = add(*p, mul(nl, sg * r));
        let w = sub(q, c);
        let l = (dot(w, w) - r * r).max(0.).sqrt();
        let h1 = hdg(w) + (sg * r).atan2(l);
        let a = (sg * (h1 - *h)).rem_euclid(2. * PI);
        if a * r > 1e-9 {
            let piece = Piece {
                p: *p,
                h: *h,
                len: a * r,
                k: sg / r,
                leg,
                arc: false,
            };
            (*p, *h) = piece.at(piece.len);
            pc.push(piece);
        }
    }
    let l = norm(sub(q, *p));
    if l > 1e-9 {
        pc.push(Piece {
            p: *p,
            h: *h,
            len: l,
            k: 0.,
            leg,
            arc: false,
        });
    }
    *p = q;
}

struct Leg {
    i: usize,
    gait: usize,
    v: f64,
    s: Option<f64>,
}
struct Prof {
    v: Vec<f64>,
    s: Vec<f64>,
    tb: Vec<f64>,
    end: f64,
    dur: f64,
}
impl Prof {
    fn at(&self, t: f64) -> (f64, f64) {
        let x = (t / DT).clamp(0., (self.s.len() - 1) as f64);
        let (i, w) = (x.floor() as usize, x.fract());
        let j = (i + 1).min(self.s.len() - 1);
        (lerp(self.s[i], self.s[j], w), lerp(self.v[i], self.v[j], w))
    }
    fn cross(&self, s: f64) -> f64 {
        self.s
            .partition_point(|&x| x < s - 1e-9)
            .min(self.s.len() - 1) as f64
            * DT
    }
    fn leg_span(&self, l: usize) -> (f64, f64) {
        (if l == 0 { 0. } else { self.tb[l - 1] }, self.tb[l])
    }
}

impl Ctx<'_> {
    fn gait_of(&self, i: usize, want: Option<Gait>, v: Option<f64>) -> R<usize> {
        let fr = v.map_or(FR0[WALK], |v| v * v / (self.g * self.h));
        let biped = self.b.kind == BodyKind::Biped;
        let g = match want {
            Some(g @ (Gait::Trot | Gait::Gallop)) if biped => {
                return fail(&format!(
                    "locomotion.moves.{i}.do: {} needs four support limbs (plan biped); accepted: walk, run, move, turn, stop, hold, lunge, pounce, act",
                    NAMES[g as usize]
                ));
            }
            Some(Gait::Run) if self.b.kind == BodyKind::Quadruped => Gait::Gallop,
            Some(g) => g,
            None if fr < self.tn("move_walk_fr")? => Gait::Walk,
            None if biped => Gait::Run,
            None if fr < self.tn("move_gallop_fr")? => Gait::Trot,
            None => Gait::Gallop,
        };
        Ok(g as usize)
    }

    /// Path from `p0` heading `y0`; `by` offsets are in the frame of the facing `yf` (the facing
    /// before any pre-turn).
    fn path(&self, legs: &[Leg], p0: P, y0: f64, yf: f64, last: bool) -> R<(Path, Vec<f64>)> {
        let (mut pc, mut bounds) = (vec![], vec![]);
        let (mut p, mut h, mut fy) = (p0, y0, yf);
        for (l, leg) in legs.iter().enumerate() {
            let mv = &self.req.moves[leg.i];
            let gp = &self.gps[leg.gait];
            let r = (leg.v * leg.v / gp.lim.lat).max(1e-6 * self.h);
            match &mv.geo {
                Geometry::To { via, to } => {
                    if l == 0 && !matches!(mv.face, Face::Path) {
                        h = hdg(sub(*via.first().unwrap_or(to), p));
                    }
                    for q in via.iter().chain([to]) {
                        cs(&mut pc, &mut p, &mut h, *q, r, l);
                    }
                }
                Geometry::By(b) => {
                    let q = add(p, rot(fy, *b));
                    if l == 0 && !matches!(mv.face, Face::Path) {
                        h = hdg(sub(q, p));
                    }
                    cs(&mut pc, &mut p, &mut h, q, r, l);
                }
                Geometry::Arc { dist, turn_deg } => {
                    let th = turn_deg.to_radians();
                    let d = dist.map_or(r * th.abs(), |x| x / self.u);
                    if d > 1e-9 {
                        let piece = Piece {
                            p,
                            h,
                            len: d,
                            k: th / d,
                            leg: l,
                            arc: true,
                        };
                        (p, h) = piece.at(d);
                        pc.push(piece);
                    }
                }
                Geometry::Straight(d) => {
                    let d = d.map_or(leg.s.map_or(gp.v / gp.cad(gp.v), |s| leg.v * s), |x| {
                        x / self.u
                    });
                    let piece = Piece {
                        p,
                        h,
                        len: d,
                        k: 0.,
                        leg: l,
                        arc: false,
                    };
                    (p, h) = piece.at(d);
                    pc.push(piece);
                }
                Geometry::InPlace => {}
            }
            bounds.push(pc.iter().map(|q| q.len).sum());
            fy = match &mv.face {
                Face::Path => h,
                Face::Keep => fy,
                f => self.face_yaw(f, p, fy),
            };
        }
        if let Some(leg) = legs.last().filter(|_| last) {
            // The plan ends moving: the gait continues for `extend_cycles` so the COM solve sees
            // the next steps.
            let gp = &self.gps[leg.gait];
            let ext = self.tn("extend_cycles")? * leg.v / gp.cad(leg.v).max(1e-9);
            pc.push(Piece {
                p,
                h,
                len: ext,
                k: 0.,
                leg: legs.len() - 1,
                arc: false,
            });
        }
        Ok((Path::new(pc, p0, y0), bounds))
    }

    /// Speed over the chain: forward/backward passes under accel/decel and the curvature cap
    /// sqrt(lat/k), then ramps shaped by a box filter of width accel/jerk (S-curve; area, i.e.
    /// distance, preserved).
    fn speeds(
        &self,
        legs: &[Leg],
        path: &Path,
        bounds: &[f64],
        caps: &[f64],
        ka: f64,
        last: bool,
    ) -> Prof {
        let len = path.len;
        // At least two steps: a chain that ends in a stop pins both end samples to 0, and a
        // one-step profile then has no sample to move at (its time would be 2 ds / 1e-9).
        let n = ((len / (0.01 * self.h)).ceil() as usize).clamp(2, 100_000);
        let ds = len / n as f64;
        let leg_at = |s: f64| {
            bounds
                .partition_point(|&b| b < s - 1e-9)
                .min(legs.len() - 1)
        };
        let lim = |j: usize| self.gps[legs[leg_at(j as f64 * ds)].gait].lim;
        let mut v: Vec<f64> = (0..=n)
            .map(|j| {
                let s = j as f64 * ds;
                let cap = caps[leg_at(s)];
                match path.piece(s).map(|q| path.pc[q].k.abs()) {
                    Some(k) if k > 1e-12 => cap.min((lim(j).lat * ka / k).sqrt()),
                    _ => cap,
                }
            })
            .collect();
        v[0] = 0.;
        if !last {
            v[n] = 0.;
        }
        for j in 1..=n {
            v[j] = v[j].min((v[j - 1].powi(2) + 2. * lim(j - 1).acc * ka * ds).sqrt());
        }
        for j in (0..n).rev() {
            v[j] = v[j].min((v[j + 1].powi(2) + 2. * lim(j + 1).dec * ka * ds).sqrt());
        }
        let mut t = vec![0.; n + 1];
        for j in 1..=n {
            t[j] = t[j - 1]
                + if len > 0. {
                    2. * ds / (v[j - 1] + v[j]).max(1e-9)
                } else {
                    0.
                };
        }
        let m = (t[n] / DT).ceil() as usize + 1;
        let mut vf = Vec::with_capacity(m);
        let mut j = 0;
        for q in 0..m {
            let tq = q as f64 * DT;
            while j + 1 < n && t[j + 1] < tq {
                j += 1;
            }
            vf.push(lerp(
                v[j],
                v[j + 1],
                ((tq - t[j]) / (t[j + 1] - t[j]).max(1e-12)).clamp(0., 1.),
            ));
        }
        // Accel scaled by ka is time compressed by sqrt(ka), so jerk scales by ka^1.5 and the ramp
        // by 1/sqrt(ka).
        let wb = ((lim(0).acc / lim(0).jerk / ka.sqrt() / DT).round() as usize).max(1);
        let pad = if last { vf[m - 1] } else { 0. };
        let total = m + wb - 1;
        let (mut out, mut acc) = (Vec::with_capacity(total), 0.);
        for q in 0..total {
            acc += if q < m { vf[q] } else { pad };
            if q >= wb {
                acc -= if q - wb < m { vf[q - wb] } else { pad };
            }
            out.push(acc / wb as f64);
        }
        let mut s = vec![0.; total];
        for q in 1..total {
            s[q] = s[q - 1] + 0.5 * (out[q - 1] + out[q]) * DT;
        }
        if !last && s[total - 1] > 0. {
            let k = len / s[total - 1];
            s.iter_mut().for_each(|x| *x *= k);
            out.iter_mut().for_each(|x| *x *= k);
        }
        let mut p = Prof {
            v: out,
            s,
            tb: vec![],
            end: 0.,
            dur: (total - 1) as f64 * DT,
        };
        p.end = if last {
            p.cross(bounds.last().copied().unwrap_or_default())
        } else {
            p.dur
        };
        p.tb = bounds.iter().map(|&b| p.cross(b)).collect();
        if let Some(x) = p.tb.last_mut() {
            *x = p.end;
        }
        p
    }

    /// Consecutive travel moves: one path, one speed profile, footsteps from the gait clock.
    fn chain(&self, sim: &mut Sim, i0: usize, i1: usize, last: bool) -> R<()> {
        let (u, quad) = (self.u, self.b.kind == BodyKind::Quadruped);
        let (p0, mut y0) = (sim.last.pos, sim.last.yaw);
        let yf = y0;
        let mv0 = &self.req.moves[i0];
        if matches!(mv0.face, Face::Path) {
            let q = match &mv0.geo {
                Geometry::To { via, to } => Some(*via.first().unwrap_or(to)),
                Geometry::By(b) => Some(add(p0, rot(y0, *b))),
                _ => None,
            };
            if let Some(q) = q.filter(|q| norm(sub(*q, p0)) > 1e-9) {
                let d = wrap(hdg(sub(q, p0)) - y0);
                if d.abs() > self.turn_step {
                    self.turn(sim, i0, y0 + d, None)?;
                    y0 += d;
                }
            }
        }
        let mut legs = vec![];
        for i in i0..i1 {
            let mv = &self.req.moves[i];
            let want = match &mv.kind {
                Kind::Travel(g) => *g,
                _ => None,
            };
            let nominal = mv.speed.map(|x| x / u);
            let gait = self.gait_of(i, want, nominal)?;
            legs.push(Leg {
                i,
                gait,
                v: nominal.unwrap_or(self.gps[gait].v),
                s: mv.s,
            });
        }
        let (mut path, mut bounds) = self.path(&legs, p0, y0, yf, last)?;
        // "move" with only `s`: the gait follows the Froude number of the length it must cover in
        // s.
        let mut again = false;
        for l in 0..legs.len() {
            let mv = &self.req.moves[legs[l].i];
            if let (Kind::Travel(None), None, Some(s)) = (&mv.kind, mv.speed, mv.s) {
                let d = bounds[l] - if l == 0 { 0. } else { bounds[l - 1] };
                if matches!(mv.geo, Geometry::Straight(None)) {
                    continue;
                }
                legs[l].v = d / s;
                legs[l].gait = self.gait_of(legs[l].i, None, Some(d / s))?;
                again = true;
            }
        }
        if again {
            (path, bounds) = self.path(&legs, p0, y0, yf, last)?;
        }
        let mut caps: Vec<f64> = legs.iter().map(|l| l.v).collect();
        let sides = self.side_shares(&legs, &path, &bounds, yf);
        let mut side_cap = vec![None; legs.len()];
        for (l, leg) in legs.iter().enumerate() {
            let gp = &self.gps[leg.gait];
            if let Some(lam) = self.side_stride(leg.gait)
                && leg.s.is_none()
                && caps[l] * sides[l] > lam * SIDE_CADENCE * gp.cad(gp.v)
            {
                caps[l] = lam * SIDE_CADENCE * gp.cad(gp.v) / sides[l];
                side_cap[l] = Some(caps[l]);
            }
        }
        let mut ka = 1.;
        for _ in 0..3 {
            for l in 0..legs.len() {
                let Some(want) = legs[l].s else { continue };
                let span = |caps: &[f64], x: f64, ka: f64| {
                    let mut c2 = caps.to_vec();
                    c2[l] = x;
                    let p = self.speeds(&legs, &path, &bounds, &c2, ka, last);
                    let (a, b) = p.leg_span(l);
                    b - a
                };
                let hi = legs[l].v.max(1e-6) * 1e3;
                if span(&caps, hi, ka) > want {
                    // Too short for the default limits: the given s still executes, the
                    // accelerations rise.
                    caps[l] = hi;
                    let (mut a, mut b) = (ka, ka * 1e6);
                    for _ in 0..60 {
                        let mid = (a * b).sqrt();
                        if span(&caps, hi, mid) > want {
                            a = mid
                        } else {
                            b = mid
                        }
                    }
                    ka = b;
                } else {
                    let (mut a, mut b) = (0., hi);
                    for _ in 0..60 {
                        let mid = 0.5 * (a + b);
                        if span(&caps, mid, ka) > want {
                            a = mid
                        } else {
                            b = mid
                        }
                    }
                    caps[l] = b;
                }
            }
        }
        let prof = self.speeds(&legs, &path, &bounds, &caps, ka, last);
        let t0 = sim.t;
        if ka > 1. + 1e-9 {
            let acc = self.gps[legs[0].gait].lim.acc;
            sim.limit(
                "accel",
                "limits.accel_mps2",
                t0,
                t0 + prof.end,
                acc * u,
                acc * ka * u,
            );
        }
        // Yaw: the target of each move's `face`, reached from the previous facing within the
        // yaw-rate limit.
        let quad_path = |l: usize| quad && matches!(self.req.moves[legs[l].i].face, Face::Path);
        let base = |l: usize, t: f64| -> (P, f64) {
            let (s, _) = prof.at(t);
            let (pm, hm) = path.at(s);
            if !quad_path(l) {
                return (pm, hm);
            }
            let (a, b) = (path.at(s + self.off[0]).0, path.at(s + self.off[1]).0);
            if norm(sub(b, a)) < 1e-9 {
                return (pm, hm);
            }
            // The hind girdle follows the front girdle's track: heading of the chord hind -> front.
            let hc = hm + wrap(hdg(sub(b, a)) - hm);
            (
                sub(
                    mul(add(a, b), 0.5),
                    rot(hc, [0., 0.5 * (self.off[0] + self.off[1])]),
                ),
                hc,
            )
        };
        let tgt = |l: usize, t: f64, held: f64| -> f64 {
            let (pos, hb) = base(l, t);
            match &self.req.moves[legs[l].i].face {
                Face::Path => hb,
                Face::Keep => held,
                Face::Deg(d) => d.to_radians(),
                Face::Point(q) => hb + wrap(hdg(sub(*q, pos)) - hb),
            }
        };
        let mut ylegs: Vec<(f64, f64, f64, f64, f64)> = vec![]; // t0, e, shift, te, held
        let mut y = y0;
        for (l, leg) in legs.iter().enumerate() {
            let (a, b) = prof.leg_span(l);
            let t_a = tgt(l, a, y);
            let e = wrap(y - t_a);
            let shift = y - t_a - e;
            let lim = &self.gps[leg.gait].lim;
            let om = lim.yaw.min(lim.lat / caps[l].max(1e-9));
            let te = (1.5 * e.abs() / om).max((6. * e.abs() / lim.yaw_acc).sqrt());
            let aim = tgt(l, b, y) + shift;
            let y_end = aim + e * (1. - smooth((b - a) / te.max(1e-9)));
            let mv = &self.req.moves[leg.i];
            if (y_end - aim).abs() > 0.05_f64.to_radians() {
                let field = format!("locomotion.moves.{}.face", leg.i);
                match &mv.face {
                    Face::Deg(d) => sim.adjusted.push((
                        field,
                        J::Num(*d),
                        rn(d + (y_end - aim).to_degrees(), 10.),
                        "yaw_limit",
                    )),
                    Face::Point(q) => sim.adjusted.push((
                        field,
                        arr([J::Num(q[0]), J::Num(q[1])]),
                        rn(wrap(y_end).to_degrees(), 10.),
                        "yaw_limit",
                    )),
                    _ => {}
                }
            }
            ylegs.push((a, e, shift, te, y));
            y = y_end;
        }
        let n_sp = self.b.spine.len();
        let ev = |t: f64| -> Pose {
            let (s, v) = prof.at(t);
            let l = prof.tb.partition_point(|&b| b < t).min(legs.len() - 1);
            let (ta, e, shift, te, held) = ylegs[l];
            let dec = shift + e * (1. - smooth((t - ta) / te.max(1e-9)));
            let pos = base(l, t).0;
            let gp = &self.gps[legs[l].gait];
            let spine = quad_path(l).then(|| {
                (0..n_sp)
                    .map(|k| {
                        path.at(s
                            + self.off[0]
                            + (k + 1) as f64 / (n_sp + 1) as f64 * (self.off[1] - self.off[0]))
                            .1
                            + dec
                    })
                    .collect()
            });
            Pose {
                yaw: tgt(l, t, held) + dec,
                speed: v,
                gait: legs[l].gait,
                side: sides[l],
                crouch: gp.crouch * (v / caps[l].max(1e-9)).min(1.),
                spine,
                ..Pose::still(pos, 0., legs[l].i)
            }
        };
        sim.run(prof.dur, Mode::Gait, &ev);
        if last {
            sim.end = Some(t0 + prof.end);
            sim.last = ev(prof.end);
        }
        // moves rows, limits rows (curvature), adjusted speeds
        for (l, leg) in legs.iter().enumerate() {
            let (a, b) = prof.leg_span(l);
            let dist = bounds[l] - if l == 0 { 0. } else { bounds[l - 1] };
            let gp = &self.gps[leg.gait];
            let src = gp
                .clip
                .as_ref()
                .map_or("proc".to_string(), |c| format!("clip:{c}"));
            sim.mark(leg.i, t0 + a, t0 + b, dist, Some(leg.gait), src);
            sim.used.insert(leg.gait);
            let mut corner = f64::INFINITY;
            for (q, j) in path
                .pc
                .iter()
                .zip(0..)
                .filter(|(q, _)| q.leg == l && q.k.abs() > 1e-12)
            {
                let vc = (gp.lim.lat * ka / q.k.abs()).sqrt();
                if vc < 0.98 * caps[l] {
                    corner = corner.min(vc);
                    let (s0, s1) = (path.st[j], path.st[j] + q.len);
                    let what = if q.arc { "lat_accel" } else { "corner" };
                    let field = format!("moves.{}.speed_mps", leg.i);
                    sim.limit(
                        what,
                        &field,
                        t0 + prof.cross(s0),
                        t0 + prof.cross(s1),
                        caps[l] * u,
                        vc * u,
                    );
                }
            }
            if let Some(v) = side_cap[l] {
                sim.adjusted.push((
                    format!("locomotion.moves.{}.speed_mps", leg.i),
                    rn(leg.v * u, 1000.),
                    rn(v * u, 1000.),
                    "sidestep_limit",
                ));
                continue;
            }
            let Some(given) = self.req.moves[leg.i].speed else {
                continue;
            };
            let peak = prof
                .v
                .iter()
                .enumerate()
                .filter(|(q, _)| (*q as f64 * DT) >= a && (*q as f64 * DT) <= b)
                .map(|(_, x)| *x)
                .fold(0., f64::max);
            // A corner slowed below the given speed is a change even when a straight reaches it.
            let (used, why) = if corner.is_finite() {
                (corner, "lateral_accel_limit")
            } else if peak * u < 0.98 * given {
                let vv = given / u;
                let need = if l == 0 {
                    vv * vv / (2. * gp.lim.acc)
                } else {
                    0.
                } + if l + 1 == legs.len() && !last {
                    vv * vv / (2. * gp.lim.dec)
                } else {
                    0.
                };
                (
                    peak,
                    if dist < need {
                        "move_too_short"
                    } else {
                        "accel_limit"
                    },
                )
            } else {
                continue;
            };
            sim.adjusted.push((
                format!("locomotion.moves.{}.speed_mps", leg.i),
                J::Num(given),
                rn(used * u, 1000.),
                why,
            ));
        }
        Ok(())
    }

    /// Turn in place: walk phases for ceil(|turn|/turn_step) cycles, longer if the yaw-rate limits
    /// need it.
    fn turn(&self, sim: &mut Sim, i: usize, y1: f64, s: Option<f64>) -> R<()> {
        let (p, y0, t0) = (sim.last.pos, sim.last.yaw, sim.t);
        let d = y1 - y0;
        let gw = &self.gps[WALK];
        let need = (1.5 * d.abs() / gw.lim.yaw).max((6. * d.abs() / gw.lim.yaw_acc).sqrt());
        let dur = match s {
            Some(s) => {
                if need > s + 1e-9 {
                    sim.limit(
                        "yaw_rate",
                        "limits.yaw_rate_dps",
                        t0,
                        t0 + s,
                        gw.lim.yaw.to_degrees(),
                        (1.5 * d.abs() / s).to_degrees(),
                    );
                }
                s
            }
            None => ((d.abs() / self.turn_step).ceil() / gw.cad(gw.v)).max(need),
        };
        let turning = d.abs() > 1e-9;
        sim.run(dur, Mode::Gait, &|t| Pose {
            turning,
            ..Pose::still(p, y0 + d * smooth(t / dur.max(1e-9)), i)
        });
        if turning {
            sim.used.insert(WALK);
            sim.info[i].turn += dur;
        }
        sim.mark(i, t0, t0 + dur, 0., turning.then_some(WALK), "proc".into());
        Ok(())
    }

    /// Swings in progress land, then each limb more than square_frac*len off its neutral point
    /// steps to it, in walk phase order.
    fn stop(&self, sim: &mut Sim, i: usize) -> R<()> {
        let (p, y, t0) = (sim.last.pos, sim.last.yaw, sim.t);
        let gw = &self.gps[WALK];
        let period = 1. / gw.cad(gw.v);
        let pend = sim.pending();
        let sq = self.tn("square_frac")?;
        let mut order: Vec<usize> = (0..sim.ft.len())
            .filter(|&k| match sim.ft[k] {
                Ft::Down(s) => {
                    let l = &self.b.limbs[k];
                    norm(sub(xz(sim.steps[s].at), add(p, rot(y, l.neutral)))) > sq * l.len
                }
                _ => false,
            })
            .collect();
        order.sort_by(|&a, &b| gw.o[a].total_cmp(&gw.o[b]));
        let mut t = pend;
        let mut evs = vec![];
        for k in order {
            let sw = (1. - gw.beta[k]) * period;
            evs.push((k, t, t + sw, None));
            t += sw;
        }
        if sim.low != 0. && sim.rise.is_none() {
            t = t.max(0.5 * period);
            sim.rise = Some((t0, t));
        }
        if !evs.is_empty() {
            sim.used.insert(WALK);
        }
        sim.run(t, Mode::Events(evs), &|_| Pose::still(p, y, i));
        sim.mark(i, t0, t0 + t, 0., None, "proc".into());
        Ok(())
    }

    fn act(&self, sim: &mut Sim, i: usize) -> R<()> {
        let mv = &self.req.moves[i];
        let a = self
            .clips
            .acts
            .get(&i)
            .ok_or_else(|| format!("locomotion.moves.{i}: no act clip was measured"))?;
        let dur = mv.s.unwrap_or(a.duration);
        let (p, y, t0) = (sim.last.pos, sim.last.yaw, sim.t);
        let (r0, ry0) = root_at(a, 0.);
        // The clip's root motion moves the body frame; the walk continues from where the act ends.
        let at = |t: f64| {
            let (r, ry) = root_at(a, t);
            (add(p, rot(y, sub(r, r0))), y + ry - ry0)
        };
        let ev = |t: f64| {
            let (pos, yaw) = at(t);
            let speed = norm(sub(at(t + 1e-3).0, at((t - 1e-3).max(0.)).0))
                / (t + 1e-3 - (t - 1e-3).max(0.));
            Pose {
                speed,
                act_t: Some(t),
                fixed: true,
                ..Pose::still(pos, yaw, i)
            }
        };
        sim.run(dur, Mode::Act(a), &ev);
        let dist = norm(sub(sim.last.pos, p));
        sim.mark(i, t0, t0 + dur, dist, None, act_src(&mv.act));
        Ok(())
    }

    /// The stride a biped may cover sideways: the trailing foot closes up to the other instead of
    /// passing it, and is still within `LUNGE_SPLIT` leg lengths of its hip when it lifts. None for
    /// other bodies.
    fn side_stride(&self, gait: usize) -> Option<f64> {
        let (_, need, _) = self.b.foot_room(0)?;
        let [l, r] = [&self.b.limbs[0], &self.b.limbs[1]];
        let own = (l.neutral[0] - r.neutral[0]).abs();
        let reach = LUNGE_SPLIT * 0.5 * (l.len + r.len);
        Some((reach + own - need) / (0.5 + 0.5 * mean(&self.gps[gait].beta)))
    }

    /// Per leg of a chain, the largest share of its travel that goes sideways of its facing.
    fn side_shares(&self, legs: &[Leg], path: &Path, bounds: &[f64], yf: f64) -> Vec<f64> {
        let (mut held, mut s0) = (yf, 0.);
        legs.iter()
            .zip(bounds)
            .map(|(leg, &s1)| {
                let face = &self.req.moves[leg.i].face;
                let yaw = |p: P, h: f64| match face {
                    Face::Path => h,
                    Face::Keep => held,
                    f => self.face_yaw(f, p, held),
                };
                let mut share = 0f64;
                for k in 0..16 {
                    let (p, h) = path.at(lerp(s0, s1, (k as f64 + 0.5) / 16.));
                    share = share.max((h - yaw(p, h)).sin().abs());
                }
                let (p, h) = path.at(s1 - 1e-9);
                held = yaw(p, h);
                s0 = s1;
                if share < 1e-9 { 0. } else { share }
            })
            .collect()
    }

    /// Swings of a lunge pushing from `a` for `tp` seconds, and how many steps it takes. The front
    /// foot (a biped's leg already in the air, else the planted one furthest behind; a quadruped's
    /// front pair) lands ahead of the goal by the split once its hip can reach the spot. The rear
    /// foot stays where it is while its hip can reach it and steps up behind the goal once it
    /// cannot; a biped going too far even for that takes evenly timed steps on the way.
    fn lunge_swings(
        &self,
        sim: &Sim,
        ev: &dyn Fn(f64) -> Pose,
        (a, tp, dur): (f64, f64, f64),
        (end, dr, y1): (P, f64, f64),
        split: f64,
    ) -> (Vec<Swing>, usize) {
        let limbs = &self.b.limbs;
        let foot = |k: usize| match sim.ft[k] {
            Ft::Down(s) => Some(xz(sim.steps[s].at)),
            _ => None,
        };
        let spot =
            |k: usize, along: f64| add(add(end, mul(dir(dr), along)), rot(y1, limbs[k].neutral));
        // A foot is in reach while the leg, a little short of straight, spans it from the lowered
        // hip. Hips that are not lowered yet sink for a foot trailing by `least` leg lengths.
        let least = if split > 0. { 0.35 } else { LUNGE_SPLIT };
        let fits = |k: usize, at: P, t: f64| {
            let (q, len) = (ev(t), limbs[k].len);
            let up = len + (q.dy - sim.low_at(sim.t + t)).min(0.);
            let reach = ((0.98 * len).powi(2) - up * up)
                .max((least * len).powi(2))
                .sqrt();
            norm(sub(add(q.pos, rot(q.yaw, limbs[k].neutral)), at)) <= reach
        };
        let steps = 240;
        let grid = |j: usize| a + tp * j as f64 / steps as f64;
        let lands = |k: usize, at: P| {
            (0..=steps)
                .map(grid)
                .find(|&t| t >= a + LUNGE_LAND * tp && fits(k, at, t))
                .unwrap_or(a + tp)
        };
        let leaves = |k: usize, at: P| {
            (0..=steps)
                .map(grid)
                .find(|&t| !fits(k, at, t))
                .or((!fits(k, at, dur)).then_some(a + tp))
        };
        let biped = self.b.kind == BodyKind::Biped;
        let lead: Vec<usize> = if self.n_g[1] > 0 {
            (0..limbs.len())
                .filter(|&k| limbs[k].girdle == Girdle::Front)
                .collect()
        } else {
            // Going sideways the foot on that side leads, so the legs do not cross.
            let sideways = (dr - y1).sin().abs() > 0.5;
            let along = |k: usize| match foot(k) {
                Some(_) if sideways => -dot(rot(y1, limbs[k].neutral), dir(dr)),
                Some(p) => dot(p, dir(dr)),
                None => f64::MIN,
            };
            (0..limbs.len())
                .min_by(|&x, &y| along(x).total_cmp(&along(y)))
                .into_iter()
                .collect()
        };
        let mut out: Vec<Swing> = lead
            .iter()
            .map(|&k| (k, a, lands(k, spot(k, split)), Some(spot(k, split))))
            .collect();
        let landed = out.iter().map(|x| x.2).fold(a, f64::max);
        let swing = (self.h / self.g).sqrt();
        let mut count = 1;
        for k in (0..limbs.len()).filter(|k| !lead.contains(k)) {
            let Some(at) = foot(k) else { continue };
            let Some(t) = leaves(k, at) else { continue };
            if biped && t < landed - 0.05 * tp {
                return self.lunge_walk((lead[0], k), ev, (a, tp), (end, dr), &spot, split);
            }
            let t = if biped { t.max(landed) } else { t };
            let td = (t + swing).max(a + tp).min(dur.max(t));
            out.push((k, t, td, Some(spot(k, -split))));
            count = 2;
        }
        (out, count)
    }

    /// A lunge too long for one step: an odd number of alternating steps in equal times, the last
    /// two taking the lunge stance, the others under the middle of the hips' travel over them.
    fn lunge_walk(
        &self,
        (lead, rear): (usize, usize),
        ev: &dyn Fn(f64) -> Pose,
        (a, tp): (f64, f64),
        (end, dr): (P, f64),
        spot: &dyn Fn(usize, f64) -> P,
        split: f64,
    ) -> (Vec<Swing>, usize) {
        // how far the hips are along the lunge, 0 at its end
        let hip = |t: f64| dot(sub(ev(t).pos, end), dir(dr));
        let len = 0.5 * (self.b.limbs[lead].len + self.b.limbs[rear].len);
        let mut n = 3;
        let span = |n: usize| {
            (1..n)
                .map(|k| {
                    hip(a + tp * (k + 1) as f64 / n as f64) - hip(a + tp * k as f64 / n as f64)
                })
                .fold(0., f64::max)
        };
        while n < 15 && span(n) > 2. * 0.6 * len {
            n += 2;
        }
        let t = |k: usize| a + tp * k as f64 / n as f64;
        let evs = (1..=n)
            .map(|k| {
                let who = if k % 2 == 1 { lead } else { rear };
                let along = if k == n {
                    split
                } else if k + 1 == n {
                    -split
                } else {
                    0.5 * (hip(t(k)) + hip(t(k + 1)))
                };
                (who, t(k - 1), t(k), Some(spot(who, along)))
            })
            .collect();
        (evs, n)
    }

    /// Lunge / pounce in units of t* = sqrt(h/g): wind-up (COM back and down), push, ballistic
    /// flight at the takeoff angle (pounce: v0 = sqrt(g D / sin 2a), t_f = 2 v0 sin a / g), absorb,
    /// settle (damped, zeta, w). The body centre lands on `to`; a clip's hit is aligned to the
    /// landing. A lunge pushes long enough to stay within the friction limit, and a biped's ends in
    /// a lunge stance with the hips `lunge_depth` lower (a clip or keys shape their own).
    fn leap(&self, sim: &mut Sim, i: usize) -> R<()> {
        let mv = &self.req.moves[i];
        let (g, h, u) = (self.g, self.h, self.u);
        let pounce = matches!(mv.kind, Kind::Pounce);
        let (p0, y0, t0) = (sim.last.pos, sim.last.yaw, sim.t);
        let goal = match &mv.geo {
            Geometry::To { to, .. } => *to,
            Geometry::By(b) => add(p0, rot(y0, *b)),
            _ => p0,
        };
        let dist = norm(sub(goal, p0));
        let dr = if dist > 1e-9 { hdg(sub(goal, p0)) } else { y0 };
        let y1 = y0
            + wrap(
                if matches!(mv.face, Face::Path) {
                    dr
                } else {
                    self.face_yaw(&mv.face, p0, y0)
                } - y0,
            );
        let ts = (h / g).sqrt();
        let clip = self.clips.acts.get(&i);
        let keyed = clip.is_some();
        // Wind-up and settle are 0 when a clip or keys shape the action.
        let tw = match mv.windup_s {
            Some(x) => x,
            None if keyed => 0.,
            None => self.tn("windup_t")? * ts,
        };
        let tset = match mv.settle_s {
            Some(x) => x,
            None if keyed => 0.,
            None => self.tn("settle_t")? * ts,
        };
        let tp = self.tn("push_t")? * ts;
        let (b, dn) = if tw > 0. {
            // Hips still low between the spread feet of a lunge are wound up already.
            let ready = if sim.low != 0. { 0. } else { h };
            (
                self.tn("windup_back")? * ready,
                self.tn("windup_down")? * ready,
            )
        } else {
            (0., 0.)
        };
        let tp = if pounce {
            tp
        } else {
            let mu = self.gps[WALK].lim.mu;
            tp.max((SMOOTHER_PEAK_ACC * (dist + b) / (mu * g).max(1e-9)).sqrt())
        };
        if tp > 1.001 * self.tn("push_t")? * ts {
            sim.adjusted.push((
                "locomotion.tuning.push_t".into(),
                J::Num(self.tn("push_t")?),
                rn(tp / ts, 100.),
                "friction_limit",
            ));
        }
        let stance = !pounce && !keyed && self.b.kind == BodyKind::Biped;
        let (low, split) = if stance {
            (
                self.tn("lunge_depth")?.max(0.) * h,
                LUNGE_SPLIT * mean(&self.b.limbs.iter().map(|l| l.len).collect::<Vec<_>>()),
            )
        } else {
            (0., 0.)
        };
        let th = self.tn("takeoff_deg")?.to_radians();
        // The push ramps speed as s^4 at the most, so it covers at least speed*push_time/5: the
        // takeoff point sits that far ahead of (and above) the wind-up pose and the flight covers
        // the rest; horizontally (x + b)^2 = k^2 c (dist - x).
        let (k, c) = (th.cos() * tp / 5., g / (2. * th).sin());
        let kc = k * k * c;
        let x_to = if pounce {
            ((kc * (kc + 4. * b + 4. * dist)).sqrt() - kc - 2. * b).max(0.) / 2.
        } else {
            0.
        };
        let v0 = if pounce {
            (c * (dist - x_to).max(1e-3 * h)).sqrt()
        } else {
            0.
        };
        let (vh, vy) = (v0 * th.cos(), v0 * th.sin());
        let (y_to, tf) = ((vy * tp / 5. - dn).max(0.), 2. * vy / g);
        let absorb = self.tn("absorb_frac")? * h;
        let tabs = if pounce {
            2. * absorb / vy.max(1e-9)
        } else {
            0.
        };
        let tset = if pounce { tset.max(tabs) } else { tset };
        let (zeta, w) = (
            self.tn("settle_zeta")?,
            self.tn("settle_w")? * (g / h).sqrt(),
        );
        let land = tw + tp + tf;
        let hit = mv.hit_s.or(clip.and_then(|a| a.hit_s));
        let pre = hit.map_or(0., |x| (x - land).max(0.));
        if sim.low != 0. && sim.rise.is_none() {
            // The push trades the lowering left from the lunge before for its own.
            sim.rise = Some((sim.t + pre + tw, tp));
        }
        let a0 = hit.map_or(0., |x| pre + land - x);
        let dur = (pre + land + tabs + tset).max(clip.map_or(0., |a| a0 + a.duration));
        if !pounce {
            let (key, max) = if self.b.kind == BodyKind::Biped {
                (
                    "lunge_max_biped",
                    self.tn("lunge_max_biped")?
                        * mean(&self.b.limbs.iter().map(|l| l.len).collect::<Vec<_>>()),
                )
            } else {
                ("lunge_max", self.tn("lunge_max")? * self.b.girdle_dist)
            };
            if dist > max {
                sim.limit(
                    "lunge",
                    &format!("tuning.{key}"),
                    t0 + pre + tw,
                    t0 + pre + land,
                    max * u,
                    dist * u,
                );
            }
        }
        let gw = &self.gps[WALK];
        if tw + tp > 0. && 1.5 * (y1 - y0).abs() / (tw + tp) > gw.lim.yaw {
            sim.limit(
                "yaw_rate",
                "limits.yaw_rate_dps",
                t0 + pre,
                t0 + pre + tw + tp,
                gw.lim.yaw.to_degrees(),
                (1.5 * (y1 - y0).abs() / (tw + tp)).to_degrees(),
            );
        }
        let fin = if pounce { dist + vh * tabs / 2. } else { dist };
        // (along the leap direction, up) at leap time x
        let curve = |x: f64| -> (f64, f64) {
            if x <= 0. {
                (0., 0.)
            } else if x < tw {
                (-b * smoother(x / tw), -dn * smooth(x / tw))
            } else if x < tw + tp {
                let s = (x - tw) / tp;
                if pounce {
                    (
                        push(-b, b + x_to, vh * tp, s),
                        push(-dn, dn + y_to, vy * tp, s),
                    )
                } else {
                    (-b + (dist + b) * smoother(s), -dn + (dn - low) * smooth(s))
                }
            } else if x < land {
                let s = x - tw - tp;
                (x_to + vh * s, y_to + vy * s - 0.5 * g * s * s)
            } else if x < land + tabs {
                let s = x - land;
                (
                    dist + vh * s - vh * s * s / (2. * tabs),
                    y_to - vy * s + vy * s * s / (2. * tabs),
                )
            } else if pounce {
                let s = x - land - tabs;
                let wd = w * (1. - zeta * zeta).max(1e-6).sqrt();
                let y = (y_to - absorb)
                    * (-zeta * w * s).exp()
                    * ((wd * s).cos() + zeta * w / wd * (wd * s).sin());
                (fin, y * (1. - smooth(s / tset.max(1e-9))))
            } else {
                (fin, -low)
            }
        };
        let ev = |t: f64| {
            let x = t - pre;
            let (al, up) = curve(x);
            let speed = (curve(x + 1e-3).0 - curve(x - 1e-3).0).abs() / 2e-3;
            Pose {
                speed,
                act_t: clip.map(|_| (t - a0).max(0.)),
                dy: up,
                fixed: true,
                ..Pose::still(
                    add(p0, mul(dir(dr), al)),
                    y0 + (y1 - y0) * smooth(x / (tw + tp).max(1e-9)),
                    i,
                )
            }
        };
        let n = self.b.limbs.len();
        let front = |k: usize| self.b.limbs[k].girdle == Girdle::Front;
        let evs: Vec<Swing> = if pounce {
            let hind_land = self.tn("hind_land_frac")? * tabs;
            (0..n)
                .map(|k| {
                    (
                        k,
                        pre + tw + tp,
                        pre + land
                            + if front(k) || self.n_g[1] == 0 {
                                0.
                            } else {
                                hind_land
                            },
                        None,
                    )
                })
                .collect()
        } else {
            let end = add(p0, mul(dir(dr), dist));
            let (evs, steps) =
                self.lunge_swings(sim, &ev, (pre + tw, tp, dur), (end, dr, y1), split);
            if steps > 1 {
                sim.adjusted.push((
                    format!("locomotion.moves.{i}.do"),
                    st("lunge"),
                    st(&format!("lunge in {steps} steps")),
                    "rear_foot_out_of_reach",
                ));
            }
            evs
        };
        sim.run(dur, Mode::Events(evs), &ev);
        // The lowering now belongs to what follows, not to the pose the plan ends on.
        sim.last.dy = 0.;
        if low > 0. {
            (sim.low, sim.rise) = (low, None);
        }
        sim.mark(i, t0, t0 + dur, dist, None, act_src(&mv.act));
        Ok(())
    }
}

fn act_src(a: &Option<ActSrc>) -> String {
    match a {
        Some(ActSrc::Clip(c)) => format!("clip:{c}"),
        Some(ActSrc::Keys(_)) => "keys".into(),
        None => "proc".into(),
    }
}
fn root_at(a: &ActClip, t: f64) -> (P, f64) {
    let r = &a.root;
    let j = r.partition_point(|x| x.0 <= t);
    match (j, r.len()) {
        (_, 0) => ([0.; 2], 0.),
        (0, _) => (r[0].1, r[0].2),
        (j, n) if j == n => (r[n - 1].1, r[n - 1].2),
        (j, _) => {
            let (x, y) = (r[j - 1], r[j]);
            let w = ((t - x.0) / (y.0 - x.0).max(1e-12)).clamp(0., 1.);
            (
                [lerp(x.1[0], y.1[0], w), lerp(x.1[1], y.1[1], w)],
                lerp(x.2, y.2, w),
            )
        }
    }
}

/// Horizontal acceleration the trunk leans with, per frame: that of the body's path (starting,
/// stopping, turning, a leap's push), not of the solved COM, which sways from foot to foot every
/// step and would rock the trunk with it. At most what friction (`mu`) can give, and averaged over
/// one step (half a `cadence` cycle; sqrt(h/g) in a leap), about the time a trunk takes to tip.
fn lean_acc(
    fr: &[Frm],
    fps: f64,
    g: f64,
    (mu, h): (f64, f64),
    cadence: impl Fn(&Frm) -> f64,
) -> Vec<P> {
    let n = fr.len();
    let raw: Vec<P> = (0..n)
        .map(|k| {
            if k == 0 || k + 1 >= n {
                return [0.; 2];
            }
            // Where a prescribed path meets a travelled one the speed may jump: difference on the
            // frame's own side.
            let same = |j: usize| fr[j].q.fixed == fr[k].q.fixed;
            let m = if same(k - 1) && same(k + 1) {
                k
            } else if k >= 2 && same(k - 1) && same(k - 2) {
                k - 1
            } else if k + 2 < n && same(k + 1) && same(k + 2) {
                k + 1
            } else {
                k
            };
            let (a, b, c) = (fr[m - 1].q.pos, fr[m].q.pos, fr[m + 1].q.pos);
            let acc = mul(add(sub(a, b), sub(c, b)), fps * fps);
            // A leap brakes over feet already set down ahead of the body, which carry it upright.
            let braking = fr[k].q.fixed && dot(acc, sub(c, a)) < 0.;
            let part = if braking { BRAKE_LEAN } else { 1. };
            mul(acc, part * (mu * g / norm(acc).max(1e-12)).min(1.))
        })
        .collect();
    (0..n)
        .map(|k| {
            let width = if fr[k].q.fixed {
                (h / g).sqrt()
            } else {
                0.5 / cadence(&fr[k])
            };
            let hw = (0.5 * width * fps).round() as usize;
            let s = raw[k.saturating_sub(hw)..(k + hw + 1).min(n)]
                .iter()
                .fold([0.; 2], |s, a| add(s, *a));
            // the ends of the plan keep the pose they stand in
            let end = smooth(k.min(n - 1 - k) as f64 / hw.max(1) as f64);
            mul(s, end / (2 * hw + 1) as f64)
        })
        .collect()
}

enum Row {
    Fix(P),
    Zmp(P),
    Flight,
}
/// c - (h/g) c'' = p per axis as a tridiagonal finite-difference system (Thomas, O(n)); flight rows
/// c'' = 0.
fn solve(rows: &[Row], al: f64, ax: usize) -> Vec<f64> {
    let n = rows.len();
    let (mut a, mut b, mut c, mut d) = (vec![0.; n], vec![1.; n], vec![0.; n], vec![0.; n]);
    for (k, r) in rows.iter().enumerate() {
        match r {
            Row::Fix(p) => d[k] = p[ax],
            Row::Zmp(p) => (a[k], b[k], c[k], d[k]) = (-al, 1. + 2. * al, -al, p[ax]),
            Row::Flight => (a[k], b[k], c[k]) = (-1., 2., -1.),
        }
    }
    for k in 1..n {
        let m = a[k] / b[k - 1];
        b[k] -= m * c[k - 1];
        d[k] -= m * d[k - 1];
    }
    let mut x = vec![0.; n];
    for k in (0..n).rev() {
        x[k] = (d[k] - if k + 1 < n { c[k] * x[k + 1] } else { 0. }) / b[k];
    }
    x
}

/// Plans every move on the output-fps grid (pure math, no Model): samples, footfalls, the moves
/// table, limits rows, derived values (request keys) and the caller-given values the plan did not
/// reach.
pub(crate) fn plan(body: &LocoBody, req: &Request, clips: &Clips, fps: f64) -> R<Planned> {
    let c = Ctx::new(body, req, clips, fps)?;
    let p0 = req.start_at.unwrap_or(xz(body.center));
    let y0 = req
        .start_face
        .map_or(hdg(xz(body.forward)), f64::to_radians);
    let mut sim = Sim::new(&c, p0, y0);
    let n = req.moves.len();
    let mut i = 0;
    while i < n {
        let mv = &req.moves[i];
        let (p, y) = (sim.last.pos, sim.last.yaw);
        match &mv.kind {
            Kind::Travel(_) => {
                let j = (i..n)
                    .find(|&k| !matches!(req.moves[k].kind, Kind::Travel(_)))
                    .unwrap_or(n);
                c.chain(&mut sim, i, j, j == n)?;
                i = j;
                continue;
            }
            Kind::Turn => {
                let y1 = match mv.turn_deg {
                    Some(d) => y + d.to_radians(),
                    None => y + wrap(c.face_yaw(&mv.face, p, y) - y),
                };
                c.turn(&mut sim, i, y1, mv.s)?;
            }
            Kind::Stop => c.stop(&mut sim, i)?,
            Kind::Hold => {
                let t0 = sim.t;
                let dur = mv.s.unwrap_or(0.);
                sim.run(dur, Mode::Still, &|_| Pose::still(p, y, i));
                sim.mark(i, t0, t0 + dur, 0., None, "proc".into());
            }
            Kind::Lunge | Kind::Pounce => c.leap(&mut sim, i)?,
            Kind::Act => c.act(&mut sim, i)?,
        }
        i += 1;
    }
    if sim.end.is_none() {
        // A plan that ends standing lands the swings still in the air (one frame of margin).
        let pend = sim.pending();
        if pend > 0. {
            let q = Pose::still(sim.last.pos, sim.last.yaw, sim.last.mv);
            sim.run(pend + 1. / fps, Mode::Still, &|_| q.clone());
        }
    }
    c.finish(sim)
}

impl Ctx<'_> {
    fn finish(&self, mut sim: Sim) -> R<Planned> {
        let (b, g, fps, u) = (self.b, self.g, self.fps, self.u);
        let dt = 1. / fps;
        let end = sim.end.unwrap_or(sim.t);
        let n_out = (end * fps - 1e-9).ceil().max(0.) as usize + 1;
        if sim.fr.len() < n_out {
            let mut q = sim.last.clone();
            q.speed = 0.;
            let pad = n_out as f64 * dt - sim.t;
            sim.run(pad, Mode::Still, &|_| q.clone());
        }
        let (fr, steps, nf) = (&sim.fr, &sim.steps, sim.fr.len());
        let mut stance: Vec<Vec<usize>> = vec![vec![]; nf];
        for (si, s) in steps.iter().enumerate() {
            let k0 = ((s.td * fps - 1e-9).ceil().max(0.) as usize).min(nf);
            let k1 = if s.lo.is_finite() {
                ((s.lo * fps - 1e-9).ceil().max(0.) as usize).min(nf)
            } else {
                nf
            };
            for row in &mut stance[k0..k1.max(k0)] {
                row.push(si);
            }
        }
        let gi = |l: usize| (b.limbs[l].girdle == Girdle::Front) as usize;
        // Walk: inverted pendulum over each stance leg (Cavagna 1977), bob_scale per Saunders et
        // al. 1953.
        let (bob_scale, bob_smooth, bob) = (
            self.tn("bob_scale")?,
            self.tn("bob_smooth")?,
            self.style("bob")?,
        );
        let raw: Vec<[f64; 2]> = (0..nf)
            .map(|k| {
                let q = &fr[k].q;
                let (mut sum, mut cnt) = ([0.; 2], [0usize; 2]);
                for s in stance[k].iter().map(|&si| &steps[si]).filter(|_| !q.fixed) {
                    let l = &b.limbs[s.limb];
                    let le = l.hip_h - (l.contact.1 - b.ground_y);
                    if le > 0. {
                        let d = norm(sub(xz(s.at), add(q.pos, rot(q.yaw, l.neutral)))).min(le);
                        sum[gi(s.limb)] += (le * le - d * d).sqrt() - le;
                        cnt[gi(s.limb)] += 1;
                    }
                }
                [0, 1].map(|x| {
                    if cnt[x] > 0 {
                        sum[x] / cnt[x] as f64 * bob_scale * bob
                    } else {
                        0.
                    }
                })
            })
            .collect();
        let pend: Vec<[f64; 2]> = (0..nf)
            .map(|k| {
                let hw = if fr[k].f > 0. {
                    (bob_smooth / fr[k].f * fps / 2.).round() as usize
                } else {
                    0
                };
                let (k0, k1) = (k.saturating_sub(hw), (k + hw + 1).min(nf));
                let s = raw[k0..k1].iter().fold([0.; 2], |a, x| add(a, *x));
                mul(s, 1. / (k1 - k0) as f64)
            })
            .collect();
        // Trot/run/gallop: spring-mass (Blickhan 1989), half-sine stance force of peak pi m g / (2
        // n beta) per leg.
        let mut spring = vec![[0.; 2]; nf];
        let mut k = 0;
        while k < nf {
            if fr[k].ws <= 0. {
                k += 1;
                continue;
            }
            let k0 = k;
            while k < nf && fr[k].ws > 0. {
                k += 1;
            }
            for gg in (0..2).filter(|&x| self.n_g[x] > 0) {
                let acc: Vec<f64> = (k0..k)
                    .map(|j| {
                        let t = fr[j].t;
                        let lift: f64 = stance[j]
                            .iter()
                            .map(|&si| &steps[si])
                            .filter(|s| gi(s.limb) == gg && s.lo.is_finite() && s.lo > s.td)
                            .map(|s| {
                                let beta = ((s.lo - s.td) * fr[j].f).max(1e-3);
                                PI * g / (2. * self.n_g[gg] as f64 * beta)
                                    * (PI * (t - s.td) / (s.lo - s.td)).sin()
                            })
                            .sum();
                        lift - g
                    })
                    .collect();
                let mut v = integrate(&acc, dt);
                detrend(&mut v);
                let mut y = integrate(&v, dt);
                detrend(&mut y);
                // Each girdle bounces as if it carried itself; a gallop's long gaps between the
                // steps of one girdle would drop it through its legs, which the other prevents.
                let most = y.iter().fold(0f64, |a, x| a.max(x.abs()));
                let cap = MAX_SPRING * self.h;
                y.iter_mut()
                    .for_each(|x| *x *= (cap / most.max(1e-9)).min(1.));
                for (j, yj) in (k0..k).zip(y) {
                    let cyc = 1. / fr[j].f.max(1e-9);
                    spring[j][gg] = yj
                        * smooth((fr[j].t - fr[k0].t) / cyc)
                            .min(smooth((fr[k - 1].t - fr[j].t) / cyc));
                }
            }
        }
        let dy: Vec<[f64; 2]> = (0..nf)
            .map(|k| {
                let (f, q) = (&fr[k], &fr[k].q);
                // A frame posed from a cycle clip with real bob keeps the clip's vertical root
                // motion (bob and crouch).
                let own = !(q.speed >= self.stand_v && !q.fixed && self.clip_bob(q.gait));
                let bob = [0, 1].map(|x| {
                    if own {
                        (1. - f.ws) * pend[k][x] + f.ws * spring[k][x] - q.crouch
                    } else {
                        0.
                    }
                });
                // Hips a lunge left lowered are already lower than the pendulum over their spread
                // feet asks: take the lower of the two, not both.
                let mut d = [0, 1].map(|x| {
                    if q.dy < 0. && bob[x] < 0. {
                        bob[x].min(q.dy)
                    } else {
                        bob[x] + q.dy
                    }
                });
                if self.n_g[0] == 0 {
                    d[0] = d[1];
                }
                if self.n_g[1] == 0 {
                    d[1] = d[0];
                }
                d
            })
            .collect();
        // ZMP reference: load-ramped contacts, girdle shares from the lever rule, plus the rest COM
        // offset.
        let ramp = self.tn("load_ramp")?;
        let t_last = fr[nf - 1].t;
        let mut rows: Vec<Row> = (0..nf)
            .map(|k| {
                let (q, t) = (&fr[k].q, fr[k].t);
                if q.fixed {
                    return Row::Fix(add(q.pos, rot(q.yaw, self.com_body)));
                }
                let (mut acc, mut ws) = ([[0.; 2]; 2], [0.; 2]);
                for s in stance[k].iter().map(|&si| &steps[si]) {
                    let r = ramp * (s.lo.min(t_last) - s.td);
                    let up = if s.td <= 0. || r <= 0. {
                        1.
                    } else {
                        smooth((t - s.td) / r)
                    };
                    let dn = if !s.lo.is_finite() || r <= 0. {
                        1.
                    } else {
                        smooth((s.lo - t) / r)
                    };
                    let w = (up * dn).max(1e-6);
                    acc[gi(s.limb)] = add(acc[gi(s.limb)], mul(xz(s.at), w));
                    ws[gi(s.limb)] += w;
                }
                let share = [self.share, 1. - self.share];
                let (mut p, mut tw) = ([0.; 2], 0.);
                for x in (0..2).filter(|&x| ws[x] > 0.) {
                    let wg = share[x].max(1e-9) * ws[x].min(1.);
                    p = add(p, mul(acc[x], wg / ws[x]));
                    tw += wg;
                }
                if tw > 0. {
                    Row::Zmp(add(mul(p, 1. / tw), rot(q.yaw, self.delta)))
                } else {
                    Row::Flight
                }
            })
            .collect();
        for k in [0, nf - 1] {
            let q = &fr[k].q;
            rows[k] = match rows[k] {
                Row::Zmp(p) | Row::Fix(p) => Row::Fix(p),
                Row::Flight => Row::Fix(add(q.pos, rot(q.yaw, self.com_body))),
            };
        }
        let al = self.hc / (g * dt * dt);
        let (cx, cz) = (solve(&rows, al, 0), solve(&rows, al, 1));
        let (bank, lean) = (self.style("bank")?, self.pitch_lean()?);
        let quad = b.kind == BodyKind::Quadruped;
        let push = lean_acc(fr, fps, g, (self.gps[WALK].lim.mu, self.h), |f| {
            if f.f > 0. {
                f.f
            } else {
                self.gps[WALK].cad(self.gps[WALK].v)
            }
        });
        let samples: Vec<Sample> = (0..n_out)
            .map(|k| {
                let (f, q, d) = (&fr[k], &fr[k].q, dy[k]);
                // Lean so gravity plus the inertial force passes through the support.
                let cdd = push[k];
                let (lat, lon) = (dot(cdd, rot(q.yaw, [1., 0.])), dot(cdd, dir(q.yaw)));
                let girdle_pitch = if quad {
                    ((d[1] - d[0]) / b.girdle_dist.max(1e-9)).atan()
                } else {
                    0.
                };
                Sample {
                    t: f.t,
                    com: V(
                        cx[k],
                        b.com_rest.1 + self.share * d[0] + (1. - self.share) * d[1],
                        cz[k],
                    ),
                    center: V(q.pos[0], b.ground_y, q.pos[1]),
                    yaw: q.yaw,
                    bank: (lat / g).atan() * bank,
                    pitch: (lon / g).atan() * lean - girdle_pitch,
                    girdle_dy: d,
                    spine_heading: q
                        .spine
                        .clone()
                        .unwrap_or_else(|| vec![q.yaw; b.spine.len()]),
                    phase: f.phi,
                    speed: q.speed,
                    mv: q.mv,
                    act_t: q.act_t,
                    flight: stance[k].is_empty(),
                }
            })
            .collect();
        let jerk = (0..n_out)
            .map(|k| {
                if k >= 2 && k + 2 < nf {
                    (fr[k + 2].q.speed - 2. * fr[k].q.speed + fr[k - 2].q.speed) / (4. * dt * dt)
                        * u
                } else {
                    0.
                }
            })
            .collect();
        // Open stances close at the last sample (the clip duration). A plan that ends moving walks
        // off: a limb in the air there keeps its next landing (td past the end, lo = td), so its
        // swing heads for that footprint instead of the one it left.
        let t_out = (n_out - 1) as f64 * dt;
        let landing = |s: &Step| {
            let mine = || steps.iter().filter(|x| x.limb == s.limb);
            !mine().any(|x| x.td <= t_out + 1e-9 && x.lo >= t_out - 1e-9)
                && !mine().any(|x| x.td > t_out + 1e-9 && x.td < s.td)
        };
        let out_steps = steps
            .iter()
            .filter(|s| s.td <= t_out + 1e-9 || landing(s))
            .map(|s| Step {
                limb: s.limb,
                td: s.td,
                lo: s.lo.min(t_out).max(s.td),
                at: s.at,
            })
            .collect();
        let moves = self.moves_table(&sim);
        let derived = self.derived(&sim)?;
        Ok(Planned {
            samples,
            steps: out_steps,
            moves,
            limits: sim.limits,
            derived,
            jerk,
            adjusted: sim.adjusted,
        })
    }

    fn moves_table(&self, sim: &Sim) -> J {
        let u = self.u;
        let cols = [
            "i", "do", "t0", "t1", "turn_s", "dist_m", "v_mean", "v_peak", "Fr", "gait",
            "stride_m", "cad_hz", "duty", "src",
        ];
        let rows = self
            .req
            .moves
            .iter()
            .zip(&sim.info)
            .enumerate()
            .map(|(i, (mv, inf))| {
                let (t0, t1) = (inf.t0, inf.t1);
                let peak = sim
                    .fr
                    .iter()
                    .filter(|f| f.t >= t0 - 1e-9 && f.t <= t1 + 1e-9)
                    .map(|f| f.q.speed)
                    .fold(0., f64::max);
                let name = match mv.kind {
                    Kind::Travel(None) => "move",
                    Kind::Travel(Some(g)) => NAMES[g as usize],
                    Kind::Turn => "turn",
                    Kind::Stop => "stop",
                    Kind::Hold => "hold",
                    Kind::Lunge => "lunge",
                    Kind::Pounce => "pounce",
                    Kind::Act => "act",
                };
                let [gait, stride, cad, duty] = match inf.gait {
                    Some(gq) => {
                        let gp = &self.gps[gq];
                        let f = gp.cad(if peak > 0. { peak } else { gp.v });
                        [
                            st(NAMES[gq]),
                            if peak > 0. {
                                rn(peak / f * u, 1000.)
                            } else {
                                J::Null
                            },
                            rn(f, 100.),
                            rn(mean(&gp.beta), 100.),
                        ]
                    }
                    None => [J::Null, J::Null, J::Null, J::Null],
                };
                arr([
                    num(i),
                    st(name),
                    rn(t0, 100.),
                    rn(t1, 100.),
                    rn(inf.turn, 100.),
                    rn(inf.dist * u, 1000.),
                    if t1 - t0 - inf.turn > 1e-9 {
                        rn(inf.dist / (t1 - t0 - inf.turn) * u, 1000.)
                    } else {
                        J::Null
                    },
                    rn(peak * u, 1000.),
                    rn(peak * peak / (self.g * self.h), 100.),
                    gait,
                    stride,
                    cad,
                    duty,
                    st(&inf.src),
                ])
            });
        obj([("cols", arr(cols.map(st))), ("rows", arr(rows))])
    }

    /// Engine-chosen values under the request's own keys, so an override is a copy of the echo.
    fn derived(&self, sim: &Sim) -> R<J> {
        let u = self.u;
        let used: Vec<usize> = if sim.used.is_empty() {
            vec![WALK]
        } else {
            sim.used.iter().copied().collect()
        };
        let mut gaits = BTreeMap::new();
        for &gq in &used {
            let gp = &self.gps[gq];
            let f = gp.cad(gp.v);
            let phase = self
                .b
                .limbs
                .iter()
                .zip(&gp.o)
                .map(|(l, o)| (l.key.clone(), rn(*o, 1000.)))
                .collect();
            let mut o = obj([
                ("speed_mps", rn(gp.v * u, 1000.)),
                ("phase", J::Obj(phase)),
                ("swing_h_m", rn(gp.swing * u, 1000.)),
                ("crouch_m", rn(gp.crouch * u, 1000.)),
            ]);
            // A cycle clip owns stride, cadence and duty; echoing them would switch the clip off on
            // copy-back.
            if gp.clip.is_none() {
                o["stride_m"] = rn(gp.v / f * u, 1000.);
                o["cadence_hz"] = rn(f, 1000.);
                o["duty"] = rn(mean(&gp.beta), 1000.);
            }
            gaits.insert(NAMES[gq].to_string(), o);
        }
        let l = self.gps[used[0]].lim;
        let limits = obj([
            ("accel_mps2", rn(l.acc * u, 1000.)),
            ("decel_mps2", rn(l.dec * u, 1000.)),
            ("lat_accel_mps2", rn(l.lat * u, 1000.)),
            ("jerk_mps3", rn(l.jerk * u, 1000.)),
            ("yaw_rate_dps", rn(l.yaw.to_degrees(), 10.)),
            ("yaw_accel_dps2", rn(l.yaw_acc.to_degrees(), 10.)),
            ("friction", rn(l.mu, 1000.)),
        ]);
        let mut style = self.req.style.clone();
        style["pitch_lean"] = rn(self.pitch_lean()?, 1000.);
        let cycle_clips = match &self.req.cycle_clips {
            None => J::Bool(false),
            Some(_) => J::Obj(
                self.clips
                    .cycles
                    .iter()
                    .map(|(k, c)| (k.clone(), st(&c.clip)))
                    .collect(),
            ),
        };
        Ok(obj([
            ("gaits", J::Obj(gaits)),
            ("limits", limits),
            ("cycle_clips", cycle_clips),
            ("style", style),
            ("tuning", J::Obj(self.req.tuning.clone())),
        ]))
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Foot, LocoLimb, parse};
    use super::*;

    fn limb(key: &str, girdle: Girdle, left: bool, neutral: P, h: f64) -> LocoLimb {
        let w = rot(0., neutral);
        let contact = V(w[0], 0., w[1]);
        LocoLimb {
            key: key.into(),
            bones: [0; 3],
            contact_node: 0,
            contact,
            heel: contact,
            girdle,
            left,
            hip_h: h,
            len: h,
            pole_body: V(0., 0., 1.),
            foot: Foot::Digitigrade,
            neutral,
        }
    }
    /// Quadruped: hip height 0.6, contacts at +-0.15 right, +-0.4 forward, COM 0.05 ahead of
    /// centre. Biped: hip height 0.9, feet at +-0.1 right.
    fn body(quad: bool) -> LocoBody {
        let h = if quad { 0.6 } else { 0.9 };
        let limbs = if quad {
            vec![
                limb("HL", Girdle::Hind, true, [-0.15, -0.4], h),
                limb("HR", Girdle::Hind, false, [0.15, -0.4], h),
                limb("FL", Girdle::Front, true, [-0.15, 0.4], h),
                limb("FR", Girdle::Front, false, [0.15, 0.4], h),
            ]
        } else {
            vec![
                limb("L", Girdle::Hind, true, [-0.1, 0.], h),
                limb("R", Girdle::Hind, false, [0.1, 0.], h),
            ]
        };
        LocoBody {
            kind: if quad {
                BodyKind::Quadruped
            } else {
                BodyKind::Biped
            },
            limbs,
            forward: V(0., 0., 1.),
            lateral: V(-1., 0., 0.),
            fwd_src: "request",
            root: 0,
            girdle_bones: [None; 2],
            girdle_dist: if quad { 0.8 } else { 0.5 },
            spine: vec![1, 2],
            neck: vec![],
            head: None,
            tails: vec![],
            arms: vec![],
            ground_y: 0.,
            hip_h: h,
            com_rest: if quad {
                V(0., 0.55, 0.05)
            } else {
                V(0., 0.95, 0.)
            },
            center: V(0., 0., 0.),
            hind_share: if quad { 0.4375 } else { 1. },
            mass: crate::dynamics::mass::MassModel {
                preset: Default::default(),
                total_mass_kg: 1.,
                prop_mass_kg: 0.,
                bones: Default::default(),
                fallback_mesh_count: 0,
            },
        }
    }
    fn run(quad: bool, spec: &str) -> R<Planned> {
        run_clips(
            quad,
            spec,
            Clips {
                cycles: BTreeMap::new(),
                acts: BTreeMap::new(),
            },
        )
    }
    fn run_clips(quad: bool, spec: &str, clips: Clips) -> R<Planned> {
        let req = parse(&crate::json::parse(spec.as_bytes())?, 9.81)?;
        plan(&body(quad), &req, &clips, 60.)
    }
    fn num_at(j: &J) -> f64 {
        j.f().unwrap_or(f64::NAN)
    }

    #[test]
    fn a_walk_shorter_than_one_profile_step_before_a_stop_takes_a_finite_time() {
        // 5 mm is under the 0.01 h speed-profile step, and the stop pins the chain's end speed
        // to 0 as well as its start: both samples of a one-step profile were 0, the step's time
        // 2 ds / 1e-9 and the sample count tens of gigabytes
        for d in [0.0005, 0.005, 0.02] {
            let p = run(
                false,
                &format!(r#"{{"moves":[{{"do":"walk","dist_m":{d}}},{{"do":"stop"}}]}}"#),
            )
            .unwrap();
            let end = p.samples.len() as f64 / 60.;
            assert!(end < 10., "{d} m walk planned over {end} s");
        }
    }

    #[test]
    fn a_lunge_stays_within_friction_and_keeps_every_planted_foot_in_reach() {
        for (quad, by) in [
            (false, 0.3),
            (false, 0.6),
            (false, 1.0),
            (false, 1.5),
            (false, 3.0),
            (true, 0.3),
            (true, 0.6),
        ] {
            let p = run(
                quad,
                &format!(r#"{{"moves":[{{"do":"lunge","by":[0,{by}]}},{{"do":"hold","s":0.5}}]}}"#),
            )
            .unwrap();
            let z = |k: usize| p.samples[k].center.2;
            for k in 1..p.samples.len() - 1 {
                // the wind-up is milder than the push, which is timed for 0.8 g
                let acc = (z(k + 1) - 2. * z(k) + z(k - 1)) * 3600.;
                assert!(acc.abs() < 0.8 * 9.81 * 1.02, "{by}: {acc} m/s^2 at {k}");
            }
            assert!((z(p.samples.len() - 1) - by).abs() < 1e-6);
            let b = body(quad);
            for s in &p.steps {
                let l = &b.limbs[s.limb];
                for x in p.samples.iter().filter(|x| x.t >= s.td && x.t < s.lo) {
                    let hip = add(xz(x.center), rot(0., l.neutral));
                    let far = norm(sub(xz(s.at), hip));
                    assert!(
                        far < 0.75 * l.len,
                        "{by}: {} trails {far} at {}",
                        l.key,
                        x.t
                    );
                }
            }
        }
    }

    #[test]
    fn a_sidestep_never_lands_a_foot_on_or_across_the_other() {
        for spec in [
            r#"{"do":"walk","by":[1.5,0],"face":"keep"}"#,
            r#"{"do":"walk","by":[-1.5,0],"face":"keep"}"#,
            r#"{"do":"run","by":[3,0],"face":"keep"}"#,
        ] {
            let p = run(false, &format!(r#"{{"moves":[{spec},{{"do":"stop"}}]}}"#)).unwrap();
            for (i, s) in p.steps.iter().enumerate() {
                for o in p.steps[..i].iter().filter(|o| o.limb != s.limb) {
                    if o.lo > s.td && s.lo > o.td {
                        // left is +x here; rest spacing 0.2
                        let left = if s.limb == 0 { 1. } else { -1. };
                        let gap = (s.at.0 - o.at.0) * left;
                        assert!(gap > 0.17, "{spec}: feet {gap} m apart at {} s", s.td);
                    }
                }
            }
        }
    }

    #[test]
    fn speed_and_stride_from_froude() {
        let p = run(true, r#"{"moves":[{"do":"walk","dist_m":3}]}"#).unwrap();
        let w = &p.derived["gaits"]["walk"];
        // v = sqrt(Fr g h) at Fr 0.2; stride = 2.3 h Fr^0.3 (Alexander 1976); cadence = v / stride
        let (v, lam) = ((0.2 * 9.81 * 0.6_f64).sqrt(), 2.3 * 0.6 * 0.2_f64.powf(0.3));
        assert!((num_at(&w["speed_mps"]) - v).abs() < 1e-3);
        assert!((num_at(&w["stride_m"]) - lam).abs() < 1e-3);
        assert!((num_at(&w["cadence_hz"]) - v / lam).abs() < 1e-3);
    }

    #[test]
    fn duty_stays_in_each_gait_range() {
        for (quad, gait, gi) in [
            (true, "walk", 0),
            (false, "walk", 0),
            (true, "trot", 1),
            (false, "run", 2),
            (true, "gallop", 3),
        ] {
            let h: f64 = if quad { 0.6 } else { 0.9 };
            for fr in [0.01, 0.3, 1., 3., 8.] {
                let v = (fr * 9.81 * h).sqrt();
                let spec = format!(
                    r#"{{"moves":[{{"do":"{gait}","dist_m":2}}],"gaits":{{"{gait}":{{"speed_mps":{v}}}}}}}"#
                );
                let d = num_at(&run(quad, &spec).unwrap().derived["gaits"][gait]["duty"]);
                let [a, k, lo, hi] = DUTY[gi];
                assert!(d >= lo - 1e-9 && d <= hi + 1e-9, "{gait} Fr {fr}: duty {d}");
                assert!(
                    (d - (a - k * fr).clamp(lo, hi)).abs() < 1e-3,
                    "{gait} Fr {fr}: duty {d}"
                );
            }
        }
    }

    #[test]
    fn straight_walk_spaces_footholds_by_stride() {
        let p = run(true, r#"{"moves":[{"do":"walk","dist_m":12}]}"#).unwrap();
        let lam = num_at(&p.derived["gaits"]["walk"]["stride_m"]);
        for limb in 0..4 {
            let cruise: Vec<&Step> = p
                .steps
                .iter()
                .filter(|s| s.limb == limb && s.td > 3. && s.td < 9.)
                .collect();
            assert!(cruise.len() >= 3);
            for w in cruise.windows(2) {
                let d = w[1].at.2 - w[0].at.2;
                assert!((d - lam).abs() < 0.01 * lam, "limb {limb}: {d} vs {lam}");
            }
        }
    }

    #[test]
    fn walk_to_and_stop_ends_on_goal() {
        let p = run(
            true,
            r#"{"moves":[{"do":"walk","to":[1,3]},{"do":"stop"}]}"#,
        )
        .unwrap();
        let s = p.samples.last().unwrap();
        assert!(
            (s.center.0 - 1.).hypot(s.center.2 - 3.) < 0.02,
            "{:?}",
            s.center
        );
        assert!(s.speed.abs() < 1e-6);
    }

    #[test]
    fn com_moves_over_the_stance_foot_before_the_first_liftoff() {
        let p = run(
            false,
            r#"{"moves":[{"do":"walk","dist_m":3},{"do":"stop"}]}"#,
        )
        .unwrap();
        let first = p
            .steps
            .iter()
            .filter(|s| s.td == 0.)
            .min_by(|a, b| a.lo.total_cmp(&b.lo))
            .unwrap();
        let stance = p
            .steps
            .iter()
            .find(|s| s.td == 0. && s.limb != first.limb)
            .unwrap();
        let (c0, c) = (
            p.samples[0].com,
            p.samples[(first.lo * 60.).floor() as usize].com,
        );
        let toward = (c.0 - c0.0) * (stance.at.0 - c0.0).signum();
        assert!(
            toward > 0.01,
            "lateral shift toward the stance foot {toward}"
        );
    }

    /// Distance from `q` to the convex hull of `pts` (0 inside).
    fn hull_out(q: P, pts: &[P]) -> f64 {
        if pts.is_empty() {
            return f64::MAX;
        }
        let mut s = pts.to_vec();
        s.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
        let cross =
            |o: P, a: P, b: P| (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0]);
        let mut h: Vec<P> = vec![];
        for pass in [s.clone(), s.iter().rev().copied().collect()] {
            let k0 = h.len();
            for p in pass {
                while h.len() >= k0 + 2 && cross(h[h.len() - 2], h[h.len() - 1], p) <= 0. {
                    h.pop();
                }
                h.push(p);
            }
            h.pop();
        }
        if h.len() >= 3 && (0..h.len()).all(|i| cross(h[i], h[(i + 1) % h.len()], q) >= 0.) {
            return 0.;
        }
        let seg = |a: P, b: P| {
            let ab = sub(b, a);
            let t = (dot(sub(q, a), ab) / dot(ab, ab).max(1e-18)).clamp(0., 1.);
            norm(sub(q, add(a, mul(ab, t))))
        };
        let poly = if h.len() >= 3 { h } else { s };
        (0..poly.len())
            .map(|i| seg(poly[i], poly[(i + 1) % poly.len()]))
            .fold(f64::MAX, f64::min)
    }

    #[test]
    fn slow_walk_keeps_the_com_over_the_support() {
        let spec = r#"{"moves":[{"do":"walk","dist_m":1.5},{"do":"stop"}],"gaits":{"walk":{"speed_mps":0.25,"duty":0.85}}}"#;
        let p = run(true, spec).unwrap();
        let pad = 0.04 * 0.6;
        for s in &p.samples {
            let pts: Vec<P> = p
                .steps
                .iter()
                .filter(|x| x.td <= s.t + 1e-9 && s.t <= x.lo + 1e-9)
                .map(|x| xz(x.at))
                .collect();
            let out = hull_out(xz(s.com), &pts);
            assert!(out <= pad, "t {:.2}: COM {out:.4} outside the support", s.t);
        }
    }

    #[test]
    fn pounce_flight_time_is_ballistic() {
        let p = run(true, r#"{"moves":[{"do":"pounce","by":[0,2]}]}"#).unwrap();
        let v0 = (9.81 * 2. / 50_f64.to_radians().sin()).sqrt();
        let tf = 2. * v0 * 25_f64.to_radians().sin() / 9.81;
        let flight = p.samples.iter().filter(|s| s.flight).count() as f64 / 60.;
        assert!((flight - tf).abs() < 0.1 * tf, "{flight} vs {tf}");
        // the centre crosses the goal at touchdown and never moves back past the wind-up (0.15 h)
        let last_air = p.samples.iter().rposition(|s| s.flight).unwrap();
        let (a, b) = (
            p.samples[last_air].center.2,
            p.samples[last_air + 1].center.2,
        );
        assert!(a <= 2. && b >= 2., "touchdown between {a} and {b}");
        let back = p
            .samples
            .iter()
            .map(|s| s.center.2)
            .fold(f64::MAX, f64::min);
        assert!(back >= -0.15 * 0.6 - 1e-9, "{back}");
        // the front paws land the goal distance ahead of where they stood
        for limb in [2, 3] {
            let s: Vec<&Step> = p.steps.iter().filter(|s| s.limb == limb).collect();
            let d = s[s.len() - 1].at.2 - s[0].at.2;
            assert!((d - 2.).abs() < 0.02, "limb {limb}: {d}");
        }
    }

    #[test]
    fn a_cycle_clip_with_bob_drives_the_move_and_keeps_its_vertical() {
        let cycle = super::super::Cycle {
            clip: "walk_cycle".into(),
            period: 0.8,
            offsets: vec![0., 0.5, 0.25, 0.75],
            duty: vec![0.65; 4],
            speed: 1.,
            root_bob: 0.05,
            phase0: 0.,
        };
        let clips = Clips {
            cycles: [("walk".to_string(), cycle)].into_iter().collect(),
            acts: BTreeMap::new(),
        };
        let p = run_clips(
            true,
            r#"{"moves":[{"do":"walk","dist_m":6},{"do":"stop"}]}"#,
            clips,
        )
        .unwrap();
        assert_eq!(
            p.moves["rows"].items().unwrap()[0].items().unwrap()[13]
                .s()
                .unwrap(),
            "clip:walk_cycle"
        );
        assert!(p.derived["gaits"]["walk"]["swing_h_m"].f().unwrap() > 0.);
        let stand = 0.05 * (9.81 * 0.6_f64).sqrt();
        for s in p.samples.iter().filter(|s| s.speed >= stand) {
            assert_eq!(s.girdle_dy, [0., 0.], "t {}", s.t);
        }
    }

    #[test]
    fn the_derived_echo_copies_back() {
        let spec = r#"{"moves":[{"do":"trot","dist_m":4},{"do":"walk","dist_m":2},{"do":"stop"}]}"#;
        let a = run(true, spec).unwrap();
        let mut j = crate::json::parse(spec.as_bytes()).unwrap();
        for k in ["gaits", "style", "limits", "cycle_clips"] {
            j[k] = a.derived[k].clone();
        }
        assert!(parse(&j, 9.81).is_ok());
        // one limits set serves all gaits, so copying it back changes the other gaits
        j["limits"] = J::Null;
        let b = run(true, &j.dump()).unwrap();
        let (sa, sb) = (a.samples.last().unwrap(), b.samples.last().unwrap());
        assert!((sa.t - sb.t).abs() <= 2. / 60., "{} vs {}", sa.t, sb.t);
        assert!((sa.com.0 - sb.com.0).hypot(sa.com.2 - sb.com.2) < 0.01);
    }

    #[test]
    fn trot_on_a_biped_names_the_field() {
        let e = match run(false, r#"{"moves":[{"do":"trot","dist_m":1}]}"#) {
            Err(e) => e.to_string(),
            Ok(_) => String::new(),
        };
        assert!(e.starts_with("locomotion.moves.0.do: trot"), "{e}");
    }
}
