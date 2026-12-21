//! Gaze track (w3g 2.4): the schedule of where an actor looks and, per target change, the eyes -> head -> chest
//! cascade. Chest, neck and head turn through the one gaze solve (`micro_motion::Gaze::turn_parts`, Aim); the eye
//! bones turn here. Angles are [yaw, pitch] deg in the solve's base frame: yaw + toward the character's left,
//! pitch + below. Everything is solved per frame at build time; `apply` only interpolates.
use super::{
    CastRef, Script, Verb, timing,
    verbs::{Aim, Layer, Part, Tuning, locals},
};
use crate::{
    R,
    body::Body,
    fail,
    gate::round1,
    json::*,
    kinematics::{axis, turn},
    math::*,
    micro_motion::{Gaze, LookMode},
    model::Model,
    motion_diff::round2,
};
use std::collections::BTreeMap;

/// `actors[].gaze` (defaults w3g 2.4) and the shot's `script_tuning`.
struct Cfg {
    eyes: bool,
    head_align: f64,
    torso_align: f64,
    eye_comfort: f64,
    head_comfort: f64,
    chest_max: f64,
    blink: bool,
    saccades: bool,
    aversion: bool,
    seed: u64,
    tu: Tuning,
}
impl Cfg {
    fn parse(j: &J, body: &Body, label: &str, tu: Tuning) -> R<Cfg> {
        let f = |k: &str, d: f64| j[k].opt_f(d).map_err(|e| format!("gaze.{k}: {e}"));
        let b = |k: &str| -> R<bool> {
            Ok(match &j[k] {
                J::Null => true,
                v => v.flag().map_err(|e| format!("gaze.{k}: {e}"))?,
            })
        };
        let eyes = match &j["eyes"] {
            J::Null => true,
            v => match v.s()? {
                "auto" => true,
                "none" => false,
                x => return fail(&format!("gaze.eyes: '{x}'; accepted auto, none")),
            },
        };
        Ok(Cfg {
            eyes: eyes && body.eyes.iter().any(Option::is_some),
            head_align: f("head_align", 1.)?,
            torso_align: f("torso_align", 0.6)?,
            eye_comfort: f("eye_comfort_deg", 15.)?,
            head_comfort: f("head_comfort_deg", 40.)?,
            chest_max: f("chest_max_deg", 35.)?,
            blink: b("blink")?,
            saccades: b("saccades")?,
            aversion: b("aversion")?,
            seed: match &j["seed"] {
                J::Null => crate::contract_types::fnv1a64(label.as_bytes()),
                v => v.u().map_err(|e| format!("gaze.seed: {e}"))? as u64,
            },
            tu,
        })
    }
}

/// Seeded uniform 0..1 (splitmix64).
struct Rng(u64);
impl Rng {
    fn uniform(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Lead,
    Mutual,
    Avert,
    Glance,
}
impl Mode {
    fn name(self) -> &'static str {
        match self {
            Mode::Lead => "lead",
            Mode::Mutual => "mutual",
            Mode::Avert => "avert",
            Mode::Glance => "glance",
        }
    }
}

/// One scheduled target; the highest `prio` covering t wins, ties go to the later start.
struct Span {
    t0: f64,
    t1: f64,
    prio: u8,
    aim: Aim,
    name: String,
    /// Added to the wanted [yaw, pitch] (aversion).
    off: [f64; 2],
    mode: Mode,
    /// turn_to: the chest takes its share from 0 deg instead of past head_comfort.
    torso: bool,
    /// A face (actor label): micro-saccades apply.
    face: bool,
    e: f64,
}

/// One target change: the state it starts from and the cascade durations.
#[derive(Clone, Copy)]
struct Shift {
    t0: f64,
    g0: [f64; 2],
    h0: [f64; 2],
    c0: f64,
    de: f64,
    dh: f64,
    dc: f64,
    /// Head and chest start times.
    head_at: f64,
    chest_at: f64,
}
impl Shift {
    /// Gaze angle `a` deg from (g0, h0, c0) at `t0` with effort `e` (w3g 2.4 durations).
    fn new(t0: f64, from: State, a: f64, e: f64, tu: &Tuning) -> Shift {
        // k(e)/k(0.5) of the timing model
        let k = timing::phases(1., 1., 1., e, 0.5, 1., false).act_s;
        let dh = (tu.head_s[0] + tu.head_s[1] * a) * k;
        Shift {
            t0,
            g0: from.g,
            h0: from.h,
            c0: from.c,
            de: tu.saccade_s[0] + tu.saccade_s[1] * a,
            dh,
            dc: tu.chest_per_head * dh,
            head_at: t0 + tu.head_lag_s,
            chest_at: t0 + tu.chest_lag_s,
        }
    }
    #[cfg(test)]
    fn done(&self, t: f64) -> bool {
        t >= (self.t0 + self.de)
            .max(self.head_at + self.dh)
            .max(self.chest_at + self.dc)
    }
}

/// Gaze state at one frame: total gaze g, head facing h (both in the base frame), chest yaw c, eye-in-head.
#[derive(Clone, Copy, Default)]
struct State {
    g: [f64; 2],
    h: [f64; 2],
    c: f64,
    eye: [f64; 2],
    body_turn: f64,
}

fn sub(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [a[0] - b[0], a[1] - b[1]]
}
fn mix(a: [f64; 2], b: [f64; 2], u: f64) -> [f64; 2] {
    [a[0] + (b[0] - a[0]) * u, a[1] + (b[1] - a[1]) * u]
}
fn norm(a: [f64; 2]) -> f64 {
    a[0].hypot(a[1])
}
fn progress(t: f64, start: f64, dur: f64) -> f64 {
    timing::min_jerk(((t - start) / dur.max(1e-6)).clamp(0., 1.))
}

/// The cascade at `t` toward `want` after shift `s`: eyes take up to eye_comfort at once (saccade), the head
/// covers the rest (x head_align), the chest takes torso_align of the head yaw past head_comfort (0 for turn_to),
/// at most chest_max; the head stays within head_max_deg of the chest and the rest is `body_turn`.
fn cascade(s: &Shift, want: [f64; 2], t: f64, cfg: &Cfg, torso: bool) -> State {
    let ec = if cfg.eyes { cfg.eye_comfort } else { 0. };
    let d = sub(want, s.h0);
    let dl = norm(d);
    let hg = if dl <= ec {
        s.h0
    } else {
        mix(s.h0, want, cfg.head_align * (dl - ec) / dl)
    };
    let past = hg[0].abs() - if torso { 0. } else { cfg.head_comfort };
    let cg = if past > 0. {
        hg[0].signum() * (cfg.torso_align * past).min(cfg.chest_max)
    } else {
        0.
    };
    let rel = hg[0] - cg;
    let held = rel.clamp(-cfg.tu.head_max_deg, cfg.tu.head_max_deg);
    let hg = [cg + held, hg[1]];
    let h = mix(s.h0, hg, progress(t, s.head_at, s.dh));
    let c = s.c0 + (cg - s.c0) * progress(t, s.chest_at, s.dc);
    let g = mix(s.g0, want, progress(t, s.t0, s.de));
    let off = sub(g, h);
    let ol = norm(off);
    let eye = if ec <= 0. || ol <= 1e-12 {
        [0., 0.]
    } else {
        off.map(|v| v * (ec / ol).min(1.))
    };
    State {
        g: [h[0] + eye[0], h[1] + eye[1]],
        h,
        c,
        eye,
        body_turn: (rel - held).abs(),
    }
}

/// The wanted [yaw, pitch] `next` kept continuous with the last one `prev` (same target): yaw is unwrapped
/// so a target passing straight behind stays over the same shoulder (yaw past +-180) instead of flipping to
/// the other side within a frame; once it is `behind_switch_deg` past 180 it switches shoulders, and the
/// caller eases that like a new target (`true`).
fn behind(next: [f64; 2], prev: Option<[f64; 2]>, tu: &Tuning) -> ([f64; 2], bool) {
    let Some(prev) = prev else {
        return (next, false);
    };
    let yaw = next[0] + 360. * ((prev[0] - next[0]) / 360.).round();
    if yaw.abs() > 180. + tu.behind_switch_deg {
        return ([yaw - 360. * yaw.signum(), next[1]], true);
    }
    ([yaw, next[1]], false)
}

/// Gaze weight at `t` after shift `s`: from `from` toward 1 while a target is active (`on`), else toward 0,
/// eased like the head turn of the shift.
fn gaze_weight(s: &Shift, from: f64, on: bool, t: f64) -> f64 {
    let to = if on { 1. } else { 0. };
    from + (to - from) * progress(t, s.head_at, s.dh)
}
/// Runs `gaze` on `pose` and keeps weight `w` of its rotations over the clip pose (0 = the clip, untouched).
fn weighted(pose: &mut [Tr], w: f64, gaze: impl FnOnce(&mut [Tr])) {
    if w <= 0. {
        return;
    }
    let clip = pose.to_vec();
    gaze(pose);
    if w < 1. {
        for (p, c) in pose.iter_mut().zip(&clip) {
            p.q = c.q.slerp(p.q, w);
        }
    }
}

/// Blink starts: exponential intervals (blink_mean_s while speaking, otherwise) plus one per large shift,
/// kept at least one blink apart.
fn blink_times(
    rng: &mut Rng,
    t_end: f64,
    speaking: &[(f64, f64)],
    shifts: &[f64],
    tu: &Tuning,
) -> Vec<f64> {
    let mut out = shifts.to_vec();
    let mut t = 0.;
    let [talk, idle] = tu.blink_mean_s;
    // a mean that cannot advance time (<= 0, NaN) schedules no interval blinks instead of looping forever
    if talk > 0. && idle > 0. {
        loop {
            let mean = if speaking.iter().any(|(a, b)| (*a..=*b).contains(&t)) {
                talk
            } else {
                idle
            };
            t += -mean * (1. - rng.uniform()).ln();
            if t > t_end {
                break;
            }
            out.push(t);
        }
    }
    out.sort_by(f64::total_cmp);
    let mut kept: Vec<f64> = Vec::new();
    for b in out {
        if kept
            .last()
            .is_none_or(|k| b - k >= tu.blink_s[0] + tu.blink_s[1])
        {
            kept.push(b);
        }
    }
    kept
}
/// Lid closure 0..1 at `t` (`[close, open]` s).
fn blink_weight(times: &[f64], t: f64, [close, open]: [f64; 2]) -> f64 {
    let i = times.partition_point(|b| *b <= t);
    if i == 0 {
        return 0.;
    }
    let tau = t - times[i - 1];
    if tau < close {
        timing::min_jerk(tau / close)
    } else if tau < close + open {
        1. - timing::min_jerk((tau - close) / open)
    } else {
        0.
    }
}

/// Micro-saccade keys on a face: every U(micro_every_s) s a new eye offset within +-micro_deg [yaw, pitch].
fn micro_keys(rng: &mut Rng, t_end: f64, tu: &Tuning) -> Vec<(f64, [f64; 2])> {
    let ([lo, hi], [yaw, pitch]) = (tu.micro_every_s, tu.micro_deg);
    let mut out = vec![(0., [0., 0.])];
    // an interval that cannot advance time (<= 0, NaN) schedules no saccade instead of looping forever
    if !(lo > 0. && hi > 0.) {
        return out;
    }
    let mut t = 0.;
    loop {
        t += lo + (hi - lo) * rng.uniform();
        if t > t_end {
            return out;
        }
        out.push((
            t,
            [
                yaw * (2. * rng.uniform() - 1.),
                pitch * (2. * rng.uniform() - 1.),
            ],
        ));
    }
}
/// Micro-saccade offset at `t`: each key is reached by a saccade of the main-sequence duration `saccade_s`.
fn micro_at(keys: &[(f64, [f64; 2])], t: f64, saccade_s: [f64; 2]) -> [f64; 2] {
    let i = keys.partition_point(|k| k.0 <= t);
    if i == 0 {
        return [0., 0.];
    }
    let (t0, to) = keys[i - 1];
    let from = if i >= 2 { keys[i - 2].1 } else { to };
    mix(
        from,
        to,
        progress(t, t0, saccade_s[0] + saccade_s[1] * norm(sub(to, from))),
    )
}

/// A morph target named like a blink (/blink|eye.?close/i): (mesh node, target).
fn blink_morph(m: &Model) -> Option<(usize, usize)> {
    let named = |n: &str| {
        let n = n.to_lowercase();
        n.contains("blink")
            || n.match_indices("eye").any(|(i, _)| {
                let r = &n[i + 3..];
                r.starts_with("close")
                    || r.char_indices()
                        .nth(1)
                        .is_some_and(|(j, _)| r[j..].starts_with("close"))
            })
    };
    m.meshes
        .iter()
        .filter(|x| !x.targets.is_empty())
        .find_map(|x| {
            let mesh = m.doc["nodes"].items().ok()?.get(x.node)?["mesh"].u().ok()?;
            let names = &m.doc["meshes"].items().ok()?.get(mesh)?["extras"]["targetNames"];
            let k = names
                .list()
                .ok()?
                .iter()
                .position(|v| v.s().is_ok_and(&named))?;
            Some((x.node, k))
        })
}

#[derive(Clone, Copy, Default)]
struct Sample {
    /// [chest, neck, head] [yaw, pitch] increments for `Gaze::turn_parts`.
    parts: [[f64; 2]; 3],
    eye: [f64; 2],
    /// Weight of the gaze over the clip (0 = no target: the clip's head).
    w: f64,
}

/// The gaze of one actor: per-frame part angles, eye angles and blinks.
pub struct GazeTrack {
    solve: Gaze,
    head: usize,
    eyes: Vec<usize>,
    /// Head-local [front, up] at rest.
    head_axes: [V; 2],
    fps: f64,
    frames: Vec<Sample>,
    /// (mesh node, morph target, blink starts, [close, open] s)
    blink: Option<(usize, usize, Vec<f64>, [f64; 2])>,
}
impl GazeTrack {
    fn sample(&self, t: f64) -> Sample {
        let x = (t * self.fps).clamp(0., (self.frames.len() - 1) as f64);
        let i = x.floor() as usize;
        let (a, b) = (
            self.frames[i],
            self.frames[(i + 1).min(self.frames.len() - 1)],
        );
        let u = x - i as f64;
        let l = |p: [f64; 2], q: [f64; 2]| mix(p, q, u);
        Sample {
            parts: [
                l(a.parts[0], b.parts[0]),
                l(a.parts[1], b.parts[1]),
                l(a.parts[2], b.parts[2]),
            ],
            eye: l(a.eye, b.eye),
            w: a.w + (b.w - a.w) * u,
        }
    }
    /// Turns chest, neck and head through the gaze solve, then the eyes; returns the gaze direction (model
    /// space; the head's front when there are no eyes).
    fn aim_parts(&self, m: &Model, pose: &mut [Tr], s: Sample) -> V {
        self.solve.turn_parts(m, pose, s.parts, LookMode::Aim);
        let w = m.world(pose);
        let hq = w[self.head].decomp().q;
        let (f, up) = (
            hq.rot(self.head_axes[0]).unit(),
            hq.rot(self.head_axes[1]).unit(),
        );
        if self.eyes.is_empty() {
            return f;
        }
        let q = (axis(up, s.eye[0]) * axis(up.cross(f).unit(), s.eye[1])).unit();
        for &e in &self.eyes {
            turn(m, pose, &w, e, q);
        }
        q.rot(f)
    }
    pub fn apply(&self, m: &Model, pose: &mut [Tr], t: f64) {
        let s = self.sample(t);
        weighted(pose, s.w, |p| {
            self.aim_parts(m, p, s);
        });
    }
    /// Blink morph weight at `t`: max(existing, weight).
    pub fn morph(&self, t: f64, morph: &mut BTreeMap<usize, Vec<f64>>) {
        if let Some((node, target, times, shape)) = &self.blink
            && let Some(w) = morph.get_mut(node).and_then(|w| w.get_mut(*target))
        {
            *w = w.max(blink_weight(times, t, *shape));
        }
    }
}

/// Spans of actor `who` from the script (w3g 2.4 priority: look/turn_to, glances at `on` sources, verb
/// targets, aversion, lines, the pair default).
fn spans(script: &Script, who: usize, cast: &[CastRef], cfg: &Cfg, rng: &mut Rng) -> R<Vec<Span>> {
    // a target: label (face), "label:bone" or [x,y,z]
    let span = |v: &J,
                id: &str,
                key: &str,
                (t0, t1): (f64, f64),
                prio: u8,
                mode: Mode,
                e: f64|
     -> R<Span> {
        Ok(Span {
            t0,
            t1,
            prio,
            aim: Aim::parse(v, cast, Part::Eyes, &format!("{id}.{key}"))?,
            name: v.s().map_or_else(|_| "point".to_string(), str::to_string),
            off: [0., 0.],
            mode,
            torso: false,
            face: matches!(v, J::Str(s) if !s.contains(':')),
            e,
        })
    };
    let mut out = Vec::new();
    for it in &script.items {
        let ix = format!("script[{}]", it.k);
        let e = it.spec["effort"].opt_f(0.5)?;
        let to = &it.spec["to"];
        let hold = match &it.spec["timing"]["hold_s"] {
            J::Null => super::verbs::row(it.verb).map_or(0., |r| r.hold_s),
            v => v.f()?,
        };
        if it.who != who {
            if it.verb == Verb::Say {
                let speaker = J::Str(cast[it.who].label.to_string());
                out.push(span(
                    &speaker,
                    &ix,
                    "who",
                    (it.start, it.main_end),
                    1,
                    Mode::Mutual,
                    e,
                )?);
            }
            continue;
        }
        let back = match &it.spec["back"] {
            J::Null => it.spec["on"] != J::Null,
            v => v.flag()?,
        };
        match it.verb {
            Verb::Look | Verb::TurnTo if *to != J::Null => {
                let t1 = if back {
                    it.main_end.max(it.start) + hold
                } else {
                    f64::INFINITY
                };
                out.push(Span {
                    torso: it.verb == Verb::TurnTo,
                    ..span(to, &ix, "to", (it.start, t1), 5, Mode::Lead, e)?
                });
            }
            Verb::Startle | Verb::Recoil if it.spec["src"]["pos"] != J::Null => {
                let t = (it.start, it.main_end + hold);
                out.push(span(
                    &it.spec["src"]["pos"],
                    &ix,
                    "src.pos",
                    t,
                    4,
                    Mode::Glance,
                    e,
                )?);
            }
            Verb::Point
            | Verb::Give
            | Verb::Throw
            | Verb::Reach
            | Verb::Take
            | Verb::Beckon
            | Verb::Shout
            | Verb::Recoil
                if *to != J::Null =>
            {
                out.push(span(
                    to,
                    &ix,
                    "to",
                    (it.start, it.main_end),
                    3,
                    Mode::Lead,
                    e,
                )?);
            }
            Verb::Say if *to != J::Null => {
                let line = span(to, &ix, "to", (it.start, it.main_end), 1, Mode::Mutual, e)?;
                let dur = it.main_end - it.start;
                // Kendon 1967: a long turn looks aside early and is back on the addressee before its end
                let tu = &cfg.tu;
                let [start_s, max_s, back_s] = tu.aversion_s;
                let a0 = it.start + start_s;
                let a1 = (a0 + (tu.aversion_share * dur).min(max_s)).min(it.main_end - back_s);
                if cfg.aversion && dur >= tu.aversion_min_line_s && a1 > a0 {
                    let [aside, down] = tu.aversion_deg;
                    let side = if rng.uniform() < 0.5 { -aside } else { aside };
                    let avert = span(to, &ix, "to", (a0, a1), 2, Mode::Avert, e)?;
                    out.push(Span {
                        off: [side, down],
                        face: false,
                        ..avert
                    });
                }
                out.push(line);
            }
            _ => {}
        }
    }
    if let Some(pair) = script.pair
        && pair.contains(&who)
        && let Some(&other) = pair.iter().find(|&&a| a != who)
    {
        let other = J::Str(cast[other].label.to_string());
        out.push(span(
            &other,
            "script",
            "pair",
            (f64::NEG_INFINITY, f64::INFINITY),
            0,
            Mode::Mutual,
            0.5,
        )?);
    }
    // a held look/turn_to lasts to the actor's next gaze key (w3g 2.2 "to next key")
    let starts: Vec<f64> = out.iter().filter(|s| s.prio > 0).map(|s| s.t0).collect();
    for s in out.iter_mut().filter(|s| s.prio == 5 && s.t1.is_infinite()) {
        s.t1 = starts
            .iter()
            .copied()
            .filter(|&t| t > s.t0)
            .fold(f64::INFINITY, f64::min);
    }
    Ok(out)
}
/// Index of the span active at `t`.
fn active(spans: &[Span], t: f64) -> Option<usize> {
    (0..spans.len())
        .filter(|&i| spans[i].t0 <= t && t < spans[i].t1)
        .max_by(|&a, &b| {
            spans[a]
                .prio
                .cmp(&spans[b].prio)
                .then(spans[a].t0.total_cmp(&spans[b].t0))
        })
}

/// The gaze track of actor `who` (gaze settings `spec` = `actors[who].gaze`, `layer` = its acting layer) and its
/// `result.acting.gaze` rows [who,from_s,to_s,target,mode,body_turn_deg] (held spans; body_turn_deg = the
/// largest turn the cascade left to the body; the measured gaze error is `items.gaze_err_deg`). None for
/// an actor without a head, or one the script does not name and without `gaze`.
pub(crate) fn track(
    script: &Script,
    who: usize,
    cast: &[CastRef],
    fps: f64,
    end: usize,
    spec: &J,
    layer: Option<&Layer>,
) -> R<(Option<GazeTrack>, Vec<J>)> {
    let c = &cast[who];
    let (m, body) = (c.model, &c.timeline.body);
    let named = script.items.iter().any(|it| {
        it.who == who
            || it.spec["to"]
                .s()
                .is_ok_and(|s| s.split(':').next() == Some(c.label))
    });
    let Some(head) = body.head.filter(|_| named || *spec != J::Null) else {
        return Ok((None, Vec::new()));
    };
    let cfg = Cfg::parse(spec, body, c.label, Tuning::parse(&script.tuning)?)?;
    let mut rng = Rng(cfg.seed);
    let spans = spans(script, who, cast, &cfg, &mut rng)?;
    if spans.is_empty() && *spec == J::Null {
        return Ok((None, Vec::new()));
    }
    let solve = Gaze::new(m, body, None, [0.15, 0.35, 0.5])?;
    let rest = m.world(&m.rest);
    let hq = rest[head].decomp().q.inv();
    let head_axes = [
        hq.rot(body.frame.front).unit(),
        hq.rot(body.frame.up).unit(),
    ];
    let eyes: Vec<usize> = if cfg.eyes {
        body.eyes.iter().flatten().copied().collect()
    } else {
        Vec::new()
    };
    let t_end = end as f64 / fps;
    let micro = if cfg.saccades && !eyes.is_empty() {
        micro_keys(&mut rng, t_end, &cfg.tu)
    } else {
        Vec::new()
    };
    let mut gt = GazeTrack {
        solve,
        head,
        eyes,
        head_axes,
        fps,
        frames: Vec::with_capacity(end + 1),
        blink: None,
    };
    let mut state = State::default();
    let mut shift = Shift::new(f64::NEG_INFINITY, state, 0., 0.5, &cfg.tu);
    // gaze weight now and at the last shift: no target fades back to the clip's own head
    let (mut weight, mut weight_from) = (0., 0.);
    let mut want = [0., 0.];
    let mut cur: Option<usize> = None;
    let mut big_shifts = Vec::new();
    // per frame: (active span, body turn); the gaze error is measured on the final pose
    // (`items.gaze_err_deg`), not from the cascade's angles
    let mut meas: Vec<(Option<usize>, f64)> = Vec::with_capacity(end + 1);
    for f in 0..=end {
        let t = f as f64 / fps;
        let (w0, place) = c.timeline.at_raw(m, t);
        let mut pose = locals(m, &w0);
        if let Some(l) = layer {
            l.apply(m, &mut pose, t);
        }
        let w = m.world(&pose);
        let now = active(&spans, t);
        // the target in model space; without one the last target is held while the weight fades out
        let target = now.map(|i| (i, place.inv_dir(spans[i].aim.at(cast, t) - place.1)));
        let mut switched = false;
        if let Some((i, p)) = target
            && let Some(v) = gt.solve.want(m, &w, p)
        {
            let next = [v[0] + spans[i].off[0], v[1] + spans[i].off[1]];
            (want, switched) = behind(next, (now == cur && f > 0).then_some(want), &cfg.tu);
        }
        if f > 0 && (now != cur || switched) {
            // fading out turns back toward the front (the clip's head) over a head-turn time
            let a = norm(if now.is_some() {
                sub(want, state.g)
            } else {
                state.g
            });
            shift = Shift::new(t, state, a, now.map_or(0.5, |i| spans[i].e), &cfg.tu);
            weight_from = weight;
            if a > cfg.tu.blink_shift_deg {
                big_shifts.push(t);
            }
        }
        cur = now;
        weight = gaze_weight(&shift, weight_from, now.is_some(), t);
        let torso = now.is_some_and(|i| spans[i].torso);
        state = cascade(&shift, want, t, &cfg, torso);
        let mut eye = state.eye;
        if now.is_some_and(|i| spans[i].face) && !micro.is_empty() {
            let mo = micro_at(&micro, t, cfg.tu.saccade_s);
            eye = [eye[0] + mo[0], eye[1] + mo[1]];
        }
        let max = cfg.tu.head_max_deg;
        let rel = [(state.h[0] - state.c).clamp(-max, max), state.h[1]];
        let (neck, head_share) = if body.neck.is_empty() {
            (0., 1.)
        } else {
            (cfg.tu.neck_share, 1. - cfg.tu.neck_share)
        };
        let s = Sample {
            parts: [
                [state.c, 0.],
                rel.map(|v| v * neck),
                rel.map(|v| v * head_share),
            ],
            eye,
            w: weight,
        };
        meas.push((now, state.body_turn));
        // Aim sets the head absolutely: the layer's nods, shakes and beats ride on top of the gaze
        let [yaw, pitch] = layer.map_or([0., 0.], |l| l.head(t));
        let head = [s.parts[2][0] + yaw, s.parts[2][1] + pitch];
        gt.frames.push(Sample {
            parts: [s.parts[0], s.parts[1], head],
            ..s
        });
    }
    if cfg.blink
        && let Some((node, target)) = blink_morph(m)
    {
        let speaking: Vec<(f64, f64)> = script
            .items
            .iter()
            .filter(|it| it.who == who && it.verb == Verb::Say)
            .map(|it| (it.start, it.main_end))
            .collect();
        gt.blink = Some((
            node,
            target,
            blink_times(&mut rng, t_end, &speaking, &big_shifts, &cfg.tu),
            cfg.tu.blink_s,
        ));
    }
    let mut rows = Vec::new();
    let mut f0 = 0;
    for run in meas.chunk_by(|a, b| a.0 == b.0) {
        if let Some(i) = run[0].0 {
            let out_s = |f: usize| script.out_s(f as f64 / fps).map(|s| J::Num(round2(s)));
            rows.push(arr([
                st(c.label),
                out_s(f0)?,
                out_s(f0 + run.len() - 1)?,
                st(&spans[i].name),
                st(spans[i].mode.name()),
                J::Num(round1(run.iter().map(|r| r.1).fold(0., f64::max))),
            ]));
        }
        f0 += run.len();
    }
    Ok((Some(gt), rows))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(eyes: bool) -> Cfg {
        Cfg {
            eyes,
            head_align: 1.,
            torso_align: 0.6,
            eye_comfort: 15.,
            head_comfort: 40.,
            chest_max: 35.,
            blink: true,
            saccades: true,
            aversion: true,
            seed: 7,
            tu: Tuning::default(),
        }
    }

    #[test]
    fn eyes_lead_then_head_then_chest() {
        let s = Shift::new(1., State::default(), 90., 0.5, &Tuning::default());
        let want = [90., 0.];
        let at = |t: f64| cascade(&s, want, t, &cfg(true), false);
        // eyes: start at t0, main-sequence duration 0.021 + 0.0022 * 90 = 0.219 s, at most eye_comfort
        assert!(at(1.02).eye[0] > 0.1 && at(1.02).h[0] == 0.);
        assert!((at(1.0 + 0.219).eye[0] - 15.).abs() < 1e-9);
        // head starts 0.05 s after the eyes, chest 0.1 s
        assert_eq!(at(1.049).h[0], 0.);
        assert!(at(1.06).h[0] > 0.);
        assert_eq!(at(1.099).c, 0.);
        assert!(at(1.11).c > 0.);
        // settled: head covers 90 - 15, chest 0.6 * (75 - 40) = 21, gaze on target, eyes counter-rotated
        let end = at(5.);
        assert!((end.h[0] - 75.).abs() < 1e-9 && (end.c - 21.).abs() < 1e-9);
        assert!((end.g[0] - 90.).abs() < 1e-9 && (end.eye[0] - 15.).abs() < 1e-9);
        assert!(s.done(5.) && !s.done(1.2));
        // head duration (0.25 + 0.004 A) at e 0.5, chest 1.5 x
        assert!((s.dh - 0.61).abs() < 1e-9 && (s.dc - 0.915).abs() < 1e-9);
    }

    #[test]
    fn without_eyes_the_head_takes_all_and_turn_to_turns_the_chest() {
        let s = Shift::new(0., State::default(), 30., 0.5, &Tuning::default());
        let end = cascade(&s, [30., -10.], 9., &cfg(false), false);
        assert_eq!(end.eye, [0., 0.]);
        assert!((end.h[0] - 30.).abs() < 1e-9 && (end.h[1] + 10.).abs() < 1e-9 && end.c == 0.);
        let turned = cascade(&s, [30., 0.], 9., &cfg(false), true);
        assert!((turned.c - 18.).abs() < 1e-9 && (turned.h[0] - 30.).abs() < 1e-9);
        // past head 75 + chest 35: the rest is a body turn
        let far = cascade(
            &Shift::new(0., State::default(), 170., 0.5, &Tuning::default()),
            [170., 0.],
            9.,
            &cfg(false),
            false,
        );
        assert!(
            (far.c - 35.).abs() < 1e-9
                && (far.h[0] - 110.).abs() < 1e-9
                && (far.body_turn - 60.).abs() < 1e-9
        );
    }

    #[test]
    fn without_a_target_the_clip_head_passes_through_and_looks_ease_in_and_out() {
        let tu = Tuning::default();
        let clip = vec![
            Tr {
                t: V(0., 1., 0.),
                q: Q(V(0.1, 0.2, 0.), 0.97).unit(),
                s: V(1., 1., 1.),
            };
            3
        ];
        let gaze = Q(V(0., 0.6, 0.), 0.8);
        let looked = |w: f64| {
            let mut pose = clip.clone();
            weighted(&mut pose, w, |p| p[1].q = gaze);
            pose
        };
        // a script with no look: every frame is off from weight 0, and the pose stays bit for bit the clip's
        let none = Shift::new(f64::NEG_INFINITY, State::default(), 0., 0.5, &tu);
        for f in 0..48 {
            let w = gaze_weight(&none, 0., false, f as f64 / 24.);
            assert_eq!(w, 0.);
            let pose = looked(w);
            assert!(
                pose.iter()
                    .zip(&clip)
                    .all(|(a, b)| a.q.a() == b.q.a() && a.t.a() == b.t.a())
            );
        }
        // a look at 1 s eases in with its head turn; its end eases out the same way
        let on = Shift::new(1., State::default(), 40., 0.5, &tu);
        assert_eq!(gaze_weight(&on, 0., true, on.head_at), 0.);
        assert!((gaze_weight(&on, 0., true, on.head_at + 0.5 * on.dh) - 0.5).abs() < 1e-9);
        assert!((gaze_weight(&on, 0., true, on.head_at + on.dh + 1e-9) - 1.).abs() < 1e-12);
        let off = Shift::new(3., State::default(), 40., 0.5, &tu);
        assert!((gaze_weight(&off, 1., false, off.head_at + 0.5 * off.dh) - 0.5).abs() < 1e-9);
        assert!(gaze_weight(&off, 1., false, off.head_at + off.dh + 1e-9).abs() < 1e-12);
        // full weight is the gaze pose; half weight lies between the clip and the gaze
        assert!(looked(1.)[1].q.dot(gaze) > 1. - 1e-12);
        let half = looked(0.5)[1].q;
        assert!((half.dot(gaze) - half.dot(clip[1].q)).abs() < 1e-9);
    }

    #[test]
    fn blinks_and_micro_saccades_are_seeded_and_spaced() {
        let tu = Tuning::default();
        let times = blink_times(&mut Rng(3), 60., &[(10., 20.)], &[5.02], &tu);
        assert_eq!(
            times,
            blink_times(&mut Rng(3), 60., &[(10., 20.)], &[5.02], &tu)
        );
        assert!(times.windows(2).all(|w| w[1] - w[0] >= 0.25 - 1e-12));
        // the shift blink, or one already closing within a blink of it
        assert!(times.iter().any(|t| (*t - 5.02).abs() < 0.25));
        // mean intervals 2.5 s over the 10 s line, 4 s elsewhere: about 16 in 60 s
        assert!((8..=30).contains(&times.len()), "{}", times.len());
        let b = times[0];
        assert_eq!(blink_weight(&times, b, tu.blink_s), 0.);
        assert!((blink_weight(&times, b + 0.1, tu.blink_s) - 1.).abs() < 1e-9);
        assert!(blink_weight(&times, b + 0.2501, tu.blink_s) < 1e-9);
        let keys = micro_keys(&mut Rng(9), 30., &tu);
        assert!(
            keys.windows(2)
                .all(|w| (0.6..=1.8).contains(&(w[1].0 - w[0].0)))
        );
        assert!(
            keys.iter()
                .all(|k| k.1[0].abs() <= 1.5 && k.1[1].abs() <= 2.)
        );
        let k = keys[1];
        assert!(norm(sub(micro_at(&keys, k.0 + 0.1, tu.saccade_s), k.1)) < 1e-9);
        assert!(norm(micro_at(&keys, k.0 + 0.005, tu.saccade_s)) < norm(k.1));
    }

    #[test]
    fn intervals_that_cannot_advance_time_schedule_nothing() {
        for bad in [[0., 4.], [2.5, -1.], [f64::NAN, 4.]] {
            let tu = Tuning {
                blink_mean_s: bad,
                micro_every_s: bad,
                ..Tuning::default()
            };
            // only the shift blink, no interval blinks; the one rest key, no saccades
            assert_eq!(blink_times(&mut Rng(3), 60., &[(1., 9.)], &[5.], &tu), [5.]);
            assert_eq!(micro_keys(&mut Rng(9), 60., &tu), [(0., [0., 0.])]);
        }
    }
}
