//! Locomotion pose: the model's own cycle and action clips measured, then the pose per output frame
//! (base pose, body frame, spine and head, planted limbs, COM match, tail springs).
use super::{
    ActClip, ActSrc, BodyKind, Clips, Cycle, Foot, Girdle, Kind, LocoBody, LocoLimb, Planned,
    Request, Sample, at, body::tune,
};
use crate::{
    R,
    anim_layers::Inertial,
    fail,
    json::*,
    kinematics::{axis, ik, turn},
    math::{Q, Tr, V},
    model::{Clip, Model, World},
};
use std::collections::BTreeMap;
use std::f64::consts::{PI, TAU};

/// Rate (Hz) of clip measurement and of `ActClip` tracks.
const HZ: f64 = 60.;

/// Yaw of a direction about +Y, rad (0 = +Z).
fn heading(v: V) -> f64 {
    v.0.atan2(v.2)
}
fn wrap(a: f64) -> f64 {
    (a + PI).rem_euclid(TAU) - PI
}
fn frac(x: f64) -> f64 {
    x - x.floor()
}
/// Minimum-jerk ease 0..1 (Flash & Hogan 1985).
fn mj(u: f64) -> f64 {
    u * u * u * (10. + u * (-15. + 6. * u))
}

/// Each limb's contact point in its contact node's rest frame: posed contact = `w[node].pt(local)`.
fn contact_locals(body: &LocoBody, rest: &World) -> Vec<V> {
    body.limbs
        .iter()
        .map(|l| rest[l.contact_node].inv_dir(l.contact - rest[l.contact_node].1))
        .collect()
}

/// Heading change (rad) of the body forward carried by the root since rest.
fn root_yaw(body: &LocoBody, rest: &World, w: &World) -> f64 {
    let r = body.root;
    let f = (w[r].decomp().q * rest[r].decomp().q.inv()).rot(body.forward);
    wrap(heading(f) - heading(body.forward))
}

/// Sets `node`'s local transform so its world position and rotation become `pos`, `q`
/// (`w` = world of `pose`).
fn set_world(m: &Model, pose: &mut [Tr], w: &World, node: usize, pos: V, q: Q) {
    match m.parent[node].map(|p| w[p]) {
        Some(p) => {
            pose[node].t = p.inv_dir(pos - p.1);
            pose[node].q = (p.decomp().q.inv() * q).unit();
        }
        None => {
            pose[node].t = pos;
            pose[node].q = q;
        }
    }
}

/// Puts the root back over its rest ground point and rest heading; its height is kept when `keep_y`.
fn strip(m: &Model, body: &LocoBody, rest: &World, pose: &mut [Tr], keep_y: bool) {
    let w = m.world(pose);
    let r = body.root;
    let (now, home) = (w[r].1, rest[r].1);
    let q = axis(V::Y, -root_yaw(body, rest, &w).to_degrees()) * w[r].decomp().q;
    let y = if keep_y { now.1 } else { home.1 };
    set_world(m, pose, &w, r, V(home.0, y, home.2), q.unit());
}

/// Pose at `t` s of frames sampled at `rate` Hz, held past either end.
fn lerp_poses(poses: &[Vec<Tr>], rate: f64, t: f64) -> Vec<Tr> {
    let x = (t * rate).clamp(0., (poses.len() - 1) as f64);
    let (i, u) = (x.floor() as usize, x.fract());
    let j = (i + 1).min(poses.len() - 1);
    poses[i]
        .iter()
        .zip(&poses[j])
        .map(|(a, b)| Tr {
            t: a.t.lerp(b.t, u),
            q: a.q.slerp(b.q, u),
            s: a.s.lerp(b.s, u),
        })
        .collect()
}

/// `pose_at` sampled at `HZ` from 0 to `duration` s, both ends included.
fn sample_hz(duration: f64, pose_at: impl Fn(f64) -> Vec<Tr>) -> Vec<Vec<Tr>> {
    (0..=(duration * HZ).ceil() as usize)
        .map(|k| pose_at((k as f64 / HZ).min(duration)))
        .collect()
}

type Stepping = (Vec<f64>, Vec<f64>, f64, Vec<f64>);

/// Stepping of one loop of `tracks` (per limb, the forward contact coordinate per sample, the seam
/// sample excluded): touchdown = most forward sample (AEP), liftoff = most backward (PEP).
/// Returns per-limb offsets and duties (cycle fractions, limb 0 touching down at 0), the loop
/// fraction at which limb 0 touches down, and per-limb stance speed (travel / stance time).
/// None when some limb's contact never moves fore and aft.
fn stepping(tracks: &[Vec<f64>], period: f64) -> Option<Stepping> {
    let (mut td, mut duty, mut speed) = (vec![], vec![], vec![]);
    for s in tracks {
        let n = s.len() as f64;
        let arg = |better: fn(f64, f64) -> bool| {
            (0..s.len()).fold(0, |b, k| if better(s[k], s[b]) { k } else { b })
        };
        let (a, l) = (arg(|x, y| x > y), arg(|x, y| x < y));
        let beta = frac((l as f64 - a as f64) / n);
        if beta == 0. {
            return None;
        }
        td.push(a as f64 / n);
        duty.push(beta);
        speed.push((s[a] - s[l]) / (beta * period));
    }
    let phase0 = *td.first()?;
    let offsets = td.iter().map(|t| frac(t - phase0)).collect();
    Some((offsets, duty, phase0, speed))
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    let n = v.len();
    if n % 2 == 1 {
        v[n / 2]
    } else {
        0.5 * (v[n / 2 - 1] + v[n / 2])
    }
}

/// One loop of `clip` as a gait cycle (2.3.6); None when it has no stepping. The clip's linear
/// root travel is taken out of the contact tracks, so the stance speed equals the root speed of a
/// clip with root motion.
fn cycle(m: &Model, body: &LocoBody, local: &[V], name: &str, clip: &Clip) -> Option<Cycle> {
    let period = clip.duration;
    if period <= 0. {
        return None;
    }
    let n = ((period * HZ).round() as usize).max(2);
    let r = body.root;
    let worlds: Vec<World> = (0..n)
        .map(|k| m.world(&clip.pose(m, k as f64 * period / n as f64)))
        .collect();
    let d = m.world(&clip.pose(m, period))[r].1 - worlds[0][r].1;
    let travel = V(d.0, 0., d.2);
    let tracks: Vec<Vec<f64>> = body
        .limbs
        .iter()
        .zip(local)
        .map(|(l, o)| {
            worlds
                .iter()
                .enumerate()
                .map(|(k, w)| {
                    (w[l.contact_node].pt(*o) - travel * (k as f64 / n as f64)).dot(body.forward)
                })
                .collect()
        })
        .collect();
    let (offsets, duty, phase0, speeds) = stepping(&tracks, period)?;
    let ys: Vec<f64> = worlds.iter().map(|w| w[r].1.1).collect();
    let root_bob = ys.iter().copied().fold(f64::NEG_INFINITY, f64::max)
        - ys.iter().copied().fold(f64::INFINITY, f64::min);
    Some(Cycle {
        clip: name.to_string(),
        period,
        offsets,
        duty,
        speed: median(speeds),
        root_bob,
        phase0,
    })
}

/// First animation whose name has a whole-word token of `gait` (2.3.6).
fn auto_clip(m: &Model, gait: &str) -> Option<String> {
    let words: &[&str] = match gait {
        "walk" => &["walk"],
        "trot" => &["trot"],
        "run" => &["run", "jog"],
        _ => &["gallop", "run"],
    };
    m.doc["animations"]
        .list()
        .ok()?
        .iter()
        .filter_map(|a| a["name"].s().ok())
        .find(|n| {
            crate::body::name_tokens(n)
                .iter()
                .any(|t| words.contains(&t.as_str()))
        })
        .map(str::to_string)
}

pub(crate) fn measure_clips(m: &Model, body: &LocoBody, req: &Request, fps: f64) -> R<Clips> {
    let rest = m.world(&m.rest);
    let local = contact_locals(body, &rest);
    let mut cycles = BTreeMap::new();
    if let Some(given) = &req.cycle_clips {
        for (gait, name) in given {
            let path = format!("locomotion.cycle_clips.{gait}");
            let clip = at(&path, m.clip(name))?;
            let c = cycle(m, body, &local, name, &clip).ok_or_else(|| {
                format!("{path}: clip '{name}' has no stepping cycle; accepted: a looping clip whose limb contacts move fore and aft")
            })?;
            cycles.insert(gait.clone(), c);
        }
        let auto: &[&str] = if body.kind == BodyKind::Biped {
            &["walk", "run"]
        } else {
            &["walk", "trot", "gallop"]
        };
        for gait in auto.iter().filter(|g| !given.contains_key(**g)) {
            if let Some(name) = auto_clip(m, gait)
                && let Ok(clip) = m.clip(&name)
                && let Some(c) = cycle(m, body, &local, &name, &clip)
            {
                cycles.insert(gait.to_string(), c);
            }
        }
    }
    let lock_h = tune(req, "lock_height_frac")?.f()? * body.hip_h;
    let lock_v = tune(req, "lock_speed_frac")?.f()? * (req.g * body.hip_h).sqrt();
    let mut acts = BTreeMap::new();
    for (i, mv) in req.moves.iter().enumerate() {
        let Some(src) = &mv.act else { continue };
        let path = format!("locomotion.moves.{i}");
        let (raw, duration, hit) = match src {
            ActSrc::Clip(name) => {
                let clip = at(&format!("{path}.clip"), m.clip(name))?;
                let duration = mv.s.unwrap_or(clip.duration);
                let ev = &m.animation(name)?["extras"]["formframe_events"];
                let hit = ev["hit_s"]
                    .f()
                    .ok()
                    .or_else(|| Some(ev["hit_frame"].u().ok()? as f64 / ev["fps"].f().ok()?));
                (sample_hz(duration, |t| clip.pose(m, t)), duration, hit)
            }
            ActSrc::Keys(keys) => {
                let mut spec = obj([("keyposes", keys.clone())]);
                if let Some(s) = mv.s {
                    spec["frames"] = num((s * fps).round() as usize + 1)
                }
                let (frames, ..) = at(
                    &format!("{path}.keyposes"),
                    crate::pose_synth::synthesize(m, None, &spec, fps),
                )?;
                let duration = (frames.len() - 1) as f64 / fps;
                (
                    sample_hz(duration, |t| lerp_poses(&frames, fps, t)),
                    duration,
                    None,
                )
            }
        };
        let worlds: Vec<World> = raw.iter().map(|q| m.world(q)).collect();
        let r = body.root;
        let (p0, y0) = (worlds[0][r].1, root_yaw(body, &rest, &worlds[0]));
        let root = worlds
            .iter()
            .enumerate()
            .map(|(k, w)| {
                let d = w[r].1 - p0;
                (
                    (k as f64 / HZ).min(duration),
                    [d.dot(body.lateral), d.dot(body.forward)],
                    wrap(root_yaw(body, &rest, w) - y0),
                )
            })
            .collect();
        let pts: Vec<Vec<V>> = worlds
            .iter()
            .map(|w| {
                body.limbs
                    .iter()
                    .zip(&local)
                    .map(|(l, o)| w[l.contact_node].pt(*o))
                    .collect()
            })
            .collect();
        let last = pts.len() - 1;
        let locked = (0..=last)
            .map(|k| {
                let (a, b) = (k.saturating_sub(1), (k + 1).min(last));
                (0..body.limbs.len())
                    .map(|l| {
                        let speed = (pts[b][l] - pts[a][l]).len() * HZ / (b - a).max(1) as f64;
                        pts[k][l].1 - body.ground_y <= lock_h && speed <= lock_v
                    })
                    .collect()
            })
            .collect();
        let poses = raw
            .into_iter()
            .map(|mut q| {
                strip(m, body, &rest, &mut q, true);
                q
            })
            .collect();
        acts.insert(
            i,
            ActClip {
                duration,
                root,
                hit_s: mv.hit_s.or(hit),
                locked,
                poses,
            },
        );
    }
    Ok(Clips { cycles, acts })
}

/// Tail springs baked after the pose: `follow_through` chains, or (auto) the body's tails;
/// chains on the actor's own `spring_chains` bones are left out. Hz = `tail_tone` x the first
/// mode of a uniform rod hinged at its root, (1/2pi) sqrt(3g / 2l), l = chain span from its parent.
pub(crate) fn follow_chains(
    m: &Model,
    body: &LocoBody,
    req: &Request,
    skip_bones: &[usize],
) -> R<Vec<(Vec<usize>, f64, f64)>> {
    let rest = m.world(&m.rest);
    let (tone, zeta) = (tune(req, "tail_tone")?.f()?, tune(req, "tail_zeta")?.f()?);
    let hz = |bones: &[usize]| {
        let pts: Vec<V> = m.parent[bones[0]]
            .into_iter()
            .chain(bones.iter().copied())
            .map(|b| rest[b].1)
            .collect();
        let span: f64 = pts.windows(2).map(|p| (p[1] - p[0]).len()).sum();
        tone / TAU * (3. * req.g / (2. * span.max(1e-9))).sqrt()
    };
    match &req.follow {
        J::Bool(false) => Ok(vec![]),
        J::Arr(list) => list
            .iter()
            .enumerate()
            .map(|(i, c)| -> R<(Vec<usize>, f64, f64)> {
                let path = format!("locomotion.follow_through.{i}");
                let bones = c["bones"]
                    .items()?
                    .iter()
                    .enumerate()
                    .map(|(k, b)| at(&format!("{path}.bones.{k}"), m.id(b.s()?)))
                    .collect::<R<Vec<usize>>>()?;
                if bones.is_empty() {
                    return fail(&format!(
                        "{path}.bones: empty; accepted: 1 or more bone names"
                    ));
                }
                if let Some(&b) = bones.iter().find(|b| skip_bones.contains(b)) {
                    return fail(&format!(
                        "{path}.bones: '{}' is in the actor's spring_chains; accepted: bones outside them",
                        m.names[b]
                    ));
                }
                let h = c["hz"].opt_f(hz(&bones))?;
                Ok((bones, h, c["zeta"].opt_f(zeta)?))
            })
            .collect(),
        _ => Ok(body
            .tails
            .iter()
            .filter(|t| !t.iter().any(|b| skip_bones.contains(b)))
            .map(|t| (t.clone(), hz(t), zeta))
            .collect()),
    }
}

/// Foot roll angles (rad) and the stance fractions where they change (2.3.5 step 6).
struct Roll {
    heel: f64,
    flat_u: f64,
    heel_off: f64,
    toe: f64,
    digi_u: f64,
    digi: f64,
}

/// Foot pitch (rad, + toes up) at stance fraction `u`: a plantigrade foot lands on its heel
/// (`heel_in`), and both kinds roll onto the toe before a following liftoff (`toe_out`).
fn stance_roll(r: &Roll, foot: Foot, u: f64, heel_in: bool, toe_out: bool) -> f64 {
    let ramp = |a: f64, b: f64| mj(((u - a) / (b - a).max(1e-9)).clamp(0., 1.));
    match foot {
        Foot::Plantigrade if heel_in && u < r.flat_u => r.heel * (1. - ramp(0., r.flat_u)),
        Foot::Plantigrade if toe_out => -r.toe * ramp(r.heel_off, 1.),
        Foot::Digitigrade if toe_out => -r.digi * ramp(r.digi_u, 1.),
        _ => 0.,
    }
}

/// Rotation from rest of a foot turned `yaw` rad and pitched `roll` rad (+ toes up) about its own
/// right axis (`right` = rest body right).
fn foot_q(right: V, yaw: f64, roll: f64) -> Q {
    let qy = axis(V::Y, yaw.to_degrees());
    (axis(qy.rot(right), roll.to_degrees()) * qy).unit()
}

/// A foot whose flat contact sits at `at`, turned and pitched about its heel (roll > 0) or its
/// contact: (contact point, end-bone goal, rotation from rest).
fn foot_at(l: &LocoLimb, right: V, end_rest: V, at: V, yaw: f64, roll: f64) -> (V, V, Q) {
    let q = foot_q(right, yaw, roll);
    let pivot_rest = if roll > 0. { l.heel } else { l.contact };
    let pivot = at + axis(V::Y, yaw.to_degrees()).rot(pivot_rest - l.contact);
    (
        pivot + q.rot(l.contact - pivot_rest),
        pivot + q.rot(end_rest - pivot_rest),
        q,
    )
}

/// Body rotation from rest heading `yaw0` to heading `yaw`, tilted by `bank` (+ top toward the
/// body right) and `pitch` (+ top toward forward), all rad: (rotation, tilt alone).
fn body_q(yaw: f64, bank: f64, pitch: f64, yaw0: f64) -> (Q, Q) {
    let fwd = V(yaw.sin(), 0., yaw.cos());
    let tilt = (axis(fwd, bank.to_degrees()) * axis(fwd.cross(V::Y), -pitch.to_degrees())).unit();
    ((tilt * axis(V::Y, (yaw - yaw0).to_degrees())).unit(), tilt)
}

/// The rest body frame carried onto a sample's: B(t)·B(rest)^-1 (2.3.5 step 2).
struct Frame {
    q: Q,
    tilt: Q,
    from: V,
    to: V,
}
impl Frame {
    fn pt(&self, x: V) -> V {
        self.q.rot(x - self.from) + self.to
    }
}
fn frame(body: &LocoBody, s: &Sample) -> Frame {
    let (q, tilt) = body_q(s.yaw, s.bank, s.pitch, heading(body.forward));
    let dy = 0.5 * (s.girdle_dy[0] + s.girdle_dy[1]);
    Frame {
        q,
        tilt,
        from: body.center,
        to: V(s.center.0, body.center.1 + dy, s.center.2),
    }
}

/// `q` shortened to at most `max` rad of rotation.
fn limit(q: Q, max: f64) -> Q {
    let angle = 2. * q.1.abs().min(1.).acos();
    if angle > max {
        Q::default().slerp(q, max / angle)
    } else {
        q
    }
}

/// The `tuning` and `style` values the pose pass reads; angles in rad.
struct Knobs {
    stand_v: f64,
    roll: Roll,
    head_max: [f64; 2],
    com_iters: usize,
    follow: f64,
    lead: Option<f64>,
    counter: [f64; 2],
    arm: f64,
}
impl Knobs {
    fn read(req: &Request, body: &LocoBody) -> R<Knobs> {
        let t = |key: &str| -> R<f64> { tune(req, key)?.f() };
        let style = &req.style;
        let on = style["foot_roll"].flag()?;
        let deg = |key: &str| -> R<f64> { Ok(if on { t(key)?.to_radians() } else { 0. }) };
        Ok(Knobs {
            stand_v: t("stand_speed_frac")? * (req.g * body.hip_h).sqrt(),
            roll: Roll {
                heel: deg("heel_strike_deg")?,
                flat_u: t("flat_u")?,
                heel_off: t("heel_off_u")?,
                toe: deg("toe_off_deg")?,
                digi_u: t("digi_roll_u")?,
                digi: deg("digi_roll_deg")?,
            },
            head_max: tune(req, "head_max_deg")?
                .numbers::<2>()?
                .map(f64::to_radians),
            com_iters: tune(req, "com_iters")?.u()?,
            follow: style["spine_follow"].f()?,
            lead: match &style["head_lead_s"] {
                J::Bool(false) => None,
                v => Some(v.f()?),
            },
            counter: style["counter_rotation_deg"]
                .numbers::<2>()?
                .map(f64::to_radians),
            arm: style["arm_swing_deg"].f()?.to_radians(),
        })
    }
}

/// A looping base clip: a gait cycle (`phase0` Some, timed by the gait clock) or the idle clip
/// (timed by the sample time).
struct Loop {
    name: String,
    clip: Clip,
    keep_y: bool,
    phase0: Option<f64>,
}
impl Loop {
    fn time(&self, s: &Sample) -> f64 {
        let d = self.clip.duration;
        match self.phase0 {
            Some(p0) => frac(s.phase + p0) * d,
            None if d > 0. => s.t.rem_euclid(d),
            None => 0.,
        }
    }
}

/// Where a frame's base pose comes from (2.3.5 step 1).
#[derive(Clone, Copy, PartialEq)]
enum Src {
    Rest,
    Loop(usize),
    Act(usize),
}

/// Per move: the cycle loop posing it (moves table `src` "clip:<name>") and its swing clearance
/// (`derived.gaits.<gait>.swing_h_m`) in model units.
struct MoveInfo {
    cycle: Option<usize>,
    swing: f64,
}
fn move_info(p: &Planned, loops: &[Loop], moves: usize, mpu: f64) -> Vec<MoveInfo> {
    let cols = p.moves["cols"].list().unwrap_or(&[]);
    let col = |name: &str| cols.iter().position(|c| c.s().ok() == Some(name));
    let rows = p.moves["rows"].list().unwrap_or(&[]);
    let gaits = &p.derived["gaits"];
    let any_swing = gaits.obj().map_or(0., |o| {
        o.values()
            .filter_map(|g| g["swing_h_m"].f().ok())
            .fold(0., f64::max)
    });
    (0..moves)
        .map(|i| {
            let row = rows
                .iter()
                .filter_map(|r| r.items().ok())
                .find(|r| col("i").and_then(|c| r.get(c)?.u().ok()) == Some(i))
                .unwrap_or(&[]);
            let cell = |name: &str| col(name).and_then(|c| row.get(c)).unwrap_or(&J::Null);
            let name = cell("src").s().ok().and_then(|s| s.strip_prefix("clip:"));
            let gait = cell("gait").s().unwrap_or("");
            MoveInfo {
                cycle: name
                    .and_then(|n| loops.iter().position(|l| l.phase0.is_some() && l.name == n)),
                swing: gaits[gait]["swing_h_m"].f().unwrap_or(any_swing) / mpu,
            }
        })
        .collect()
}

/// One stance of a limb: touchdown `start` to liftoff `lo` (s), flat contact at `at` turned to body
/// yaw `yaw` (rad); a stance from t 0 starts flat.
struct Stance {
    start: f64,
    lo: f64,
    at: V,
    yaw: f64,
    heel_in: bool,
}

/// What the plant pass does with a limb on one frame.
enum Goal {
    Free,
    /// End-bone goal and world rotation.
    Plant(V, Q),
    /// End-bone goal; the end keeps the base pose's rotation.
    Move(V),
}

/// The farthest a girdle is lowered for a foot, in hip heights: a foot that needs more is out of
/// reach, and the `reach` and `slide` tables report it.
const MAX_LOWER: f64 = 0.27;
/// The lowest a foot may pull a hip in all, below its rest height, in hip heights.
const MAX_DEPTH: f64 = 0.42;
/// The farthest a swing goes round the other foot, in rooms the feet keep (`LocoBody::foot_room`):
/// a turn within a foot's length crosses the legs however the foot swings.
const MAX_DETOUR: f64 = 3.;

/// How much of its shortfall a swinging foot may ask of the girdle at swing fraction `u`: all of it
/// at liftoff and touchdown, where the planted foot asks for the same, none in the air between.
fn swing_hold(u: f64) -> f64 {
    let ramp = |x: f64| mj(x.clamp(0., 1.));
    (1. - ramp(u / 0.5)).max(ramp((u - 0.6) / 0.4))
}

/// How far a hip `off` away from its goal has to sink for a leg of length `len` to reach it, at
/// most `max`. A goal farther aside than the leg is long is not reached from any height, so the
/// lowering fades out beyond that.
fn sink(off: V, len: f64, max: f64) -> f64 {
    let flat = off.0.hypot(off.2);
    if flat < len {
        (-off.1 - (len * len - flat * flat).sqrt()).min(max)
    } else {
        (-off.1).clamp(0., max) * (1. - mj(((flat / len - 1.) / 0.3).clamp(0., 1.)))
    }
}

/// Two-bone IK of every limb with a goal; a girdle whose limbs fall short is lowered until the
/// farthest goal is within reach (`sink`, times the limb's `hold`), plus `drop`, and its limbs
/// solved once more (2.3.5 step 6, reach).
#[allow(clippy::too_many_arguments)]
fn plant(
    m: &Model,
    body: &LocoBody,
    pose: &mut [Tr],
    goals: &[Goal],
    poles: &[V],
    hold: &[f64],
    drop: f64,
) {
    for retry in [false, true] {
        let w = m.world(pose);
        let mut short = [0f64; 2];
        for (((l, g), &pole), &hold) in body.limbs.iter().zip(goals).zip(poles).zip(hold) {
            let end = l.bones[2];
            let goal = match *g {
                Goal::Free => continue,
                Goal::Move(goal) => goal,
                Goal::Plant(goal, q) => {
                    // ik keeps the end's world rotation, so it is set first.
                    turn(m, pose, &w, end, (q * w[end].decomp().q.inv()).unit());
                    goal
                }
            };
            let gi = match l.girdle {
                Girdle::Hind => 0,
                Girdle::Front => 1,
            };
            let deficit = ik(m, pose, l.bones, goal, pole, true);
            if deficit > 1e-9 {
                // Lowering by the 3D deficit leaves a goal off to the side short: drop the hip until
                // the goal sits at the chain's full length (a fold-limit miss asks for no drop).
                let [a, b, c] = l.bones;
                let len = (w[b].1 - w[a].1).len() + (w[c].1 - w[b].1).len();
                let above = w[a].1.1 - (body.ground_y + (1. - MAX_DEPTH) * l.hip_h);
                let most = above.clamp(0., MAX_LOWER * l.hip_h);
                let need = sink(goal - w[a].1, len, most);
                short[gi] = short[gi].max(need * hold);
            }
        }
        if retry || short.iter().all(|&d| d <= 1e-9) {
            return;
        }
        // Both shortfalls were measured on this pose. The chest hangs from the pelvis and has
        // already come down with it, so it is lowered only by what is still missing.
        for (gi, d) in short.into_iter().enumerate().filter(|(_, d)| *d > 1e-9) {
            let b = body.girdle_bones[gi].unwrap_or(body.root);
            let at = m.world(pose);
            let y = at[b].1.1.min(w[b].1.1 - (d + drop));
            set_world(
                m,
                pose,
                &at,
                b,
                V(at[b].1.0, y, at[b].1.2),
                at[b].decomp().q,
            );
        }
    }
}

/// Largest sideways offset (at mid-swing) that takes limb `li`'s swing from stance `a` to `b` round
/// the other foot of a biped, where the straight line would pass through or across it; zero when it
/// is clear.
fn detour(
    body: &LocoBody,
    li: usize,
    (a, b): (&Stance, &Stance),
    others: &[Stance],
    yaw0: f64,
) -> V {
    let Some((side, need, len)) = body.foot_room(li) else {
        return V::default();
    };
    let (mut push, mut out) = (0f64, V::default());
    for j in 1..20 {
        let u = j as f64 / 20.;
        let t = a.lo + u * (b.start - a.lo);
        let Some(o) = others.iter().rfind(|o| o.start <= t).filter(|o| t <= o.lo) else {
            continue;
        };
        let q = axis(V::Y, (o.yaw - yaw0).to_degrees());
        let right = q.rot(body.lateral) * side;
        let d = a.at.lerp(b.at, mj(u)) - o.at;
        if d.dot(q.rot(body.forward)).abs() < len {
            let miss = (need - d.dot(right)) / (PI * u).sin().max(0.3);
            if miss > push {
                (push, out) = (miss, right);
            }
        }
    }
    out * push.min(MAX_DETOUR * need)
}

type PosesAndContacts = (Vec<Vec<Tr>>, Vec<Vec<bool>>);

pub(crate) fn synthesize(
    m: &Model,
    body: &LocoBody,
    req: &Request,
    clips: &Clips,
    p: &Planned,
    fps: f64,
    skip_bones: &[usize],
) -> R<PosesAndContacts> {
    let n = p.samples.len();
    if n == 0 {
        return Ok((vec![], vec![]));
    }
    let dt = 1. / fps;
    let rest = m.world(&m.rest);
    let k = Knobs::read(req, body)?;
    let mpu = 9.81 / req.g;
    let yaw0 = heading(body.forward);
    let frame_of = |t: f64| ((t * fps).round().max(0.) as usize).min(n - 1);

    let mut loops = vec![];
    for c in clips.cycles.values() {
        loops.push(Loop {
            name: c.clip.clone(),
            clip: m.clip(&c.clip)?,
            keep_y: c.root_bob >= 0.01 * body.hip_h,
            phase0: Some(c.phase0),
        });
    }
    if let Some(name) = &req.idle {
        loops.push(Loop {
            name: name.clone(),
            clip: at("locomotion.idle", m.clip(name))?,
            keep_y: true,
            phase0: None,
        });
    }
    let idle = req.idle.as_ref().map(|_| loops.len() - 1);
    let info = move_info(p, &loops, req.moves.len(), mpu);
    let is_cycle = |s: Src| matches!(s, Src::Loop(i) if loops[i].phase0.is_some());
    let pick = |s: &Sample| {
        if s.act_t.is_some() && clips.acts.contains_key(&s.mv) {
            Src::Act(s.mv)
        } else if s.speed < k.stand_v && !s.flight {
            idle.map_or(Src::Rest, Src::Loop)
        } else {
            info[s.mv].cycle.map_or(Src::Rest, Src::Loop)
        }
    };
    let raw = |src: Src, s: &Sample| match src {
        Src::Rest => m.rest.clone(),
        Src::Loop(i) => {
            let lp = &loops[i];
            let mut pose = lp.clip.pose(m, lp.time(s));
            strip(m, body, &rest, &mut pose, lp.keep_y);
            pose
        }
        Src::Act(mv) => {
            let a = &clips.acts[&mv];
            lerp_poses(&a.poses, HZ, s.act_t.unwrap_or(a.duration))
        }
    };
    // Inertial blend length (s) when the base source changes: actions use their blend_s, gait
    // changes 0.5 (p§2.3.5), standing <-> gait 0.3 (PLAN I5).
    let blend_s = |a: Src, b: Src| match (a, b) {
        (_, Src::Act(i)) | (Src::Act(i), _) => req.moves[i].blend_s,
        _ if is_cycle(a) && is_cycle(b) => 0.5,
        _ => 0.3,
    };

    let head_chain: Vec<usize> = body.neck.iter().copied().chain(body.head).collect();
    let arm_left: Vec<bool> = body
        .arms
        .iter()
        .map(|a| (rest[a[0]].1 - body.center).dot(body.lateral) < 0.)
        .collect();
    let chest_on_pelvis = match body.girdle_bones {
        [Some(h), Some(c)] => std::iter::successors(m.parent[c], |&i| m.parent[i]).any(|a| a == h),
        _ => false,
    };

    // Pass 1: base pose, body frame, spine, head and arms.
    let mut pass1: Vec<Vec<Tr>> = Vec::with_capacity(n);
    let mut srcs: Vec<Src> = Vec::with_capacity(n);
    let mut hist: Vec<Vec<Tr>> = vec![];
    let mut blend: Option<(Inertial, usize, f64)> = None;
    for (f, s) in p.samples.iter().enumerate() {
        let src = pick(s);
        let mut pose = raw(src, s);
        if let Some(&prev) = srcs.last()
            && prev != src
        {
            let next = p
                .samples
                .get(f + 1)
                .map_or_else(|| pose.clone(), |s1| raw(src, s1));
            let last = &hist[hist.len() - 1];
            let before = &hist[hist.len().saturating_sub(2)];
            let d = blend_s(prev, src);
            blend = Some((Inertial::new(before, last, &pose, &next, dt, d), f, d));
        }
        if let Some((tr, f0, d)) = &blend {
            let t = (f - f0 + 1) as f64 * dt;
            if t < *d {
                tr.apply(&mut pose, t)
            }
        }
        hist.push(pose.clone());
        if hist.len() > 2 {
            hist.remove(0);
        }

        let fr = frame(body, s);
        let w = m.world(&pose);
        let r = body.root;
        set_world(
            m,
            &mut pose,
            &w,
            r,
            fr.pt(w[r].1),
            (fr.q * w[r].decomp().q).unit(),
        );
        // Turns about the one body-up axis commute, so a single world serves all of them.
        let w = m.world(&pose);
        let up = fr.tilt.rot(V::Y);
        let yaw_turn =
            |pose: &mut Vec<Tr>, b: usize, a: f64| turn(m, pose, &w, b, axis(up, a.to_degrees()));
        let mut acc = 0.;
        for (&b, h) in body.spine.iter().zip(&s.spine_heading) {
            let want = wrap(h - s.yaw) * k.follow;
            yaw_turn(&mut pose, b, want - acc);
            acc = want;
        }
        let acting = matches!(src, Src::Act(_));
        let gait_clip = is_cycle(src);
        let v = s.speed * mpu / 1.3;
        if body.kind == BodyKind::Biped && !acting && !gait_clip {
            let [hp, ch] = k.counter.map(|c| c * v.min(1.5) * (TAU * s.phase).sin());
            if let Some(b) = body.girdle_bones[0] {
                yaw_turn(&mut pose, b, hp);
            }
            if let Some(b) = body.girdle_bones[1] {
                yaw_turn(&mut pose, b, -ch - if chest_on_pelvis { hp } else { 0. });
            }
        }
        if let Some(lead) = k.lead
            && !acting
            && !head_chain.is_empty()
        {
            let ahead = p.samples[(f + (lead * fps).round() as usize).min(n - 1)].yaw;
            let want = wrap(ahead - s.yaw).clamp(-k.head_max[0], k.head_max[0]);
            let per = (want - acc) / head_chain.len() as f64;
            for &b in &head_chain {
                yaw_turn(&mut pose, b, per);
            }
        }
        let w = m.world(&pose);
        if body.kind == BodyKind::Biped && !acting && !gait_clip {
            let right = fr.q.rot(body.lateral);
            // Each arm swings against its own leg (left leg touches down at phase 0).
            let a = k.arm * v.min(2.) * (TAU * s.phase).cos();
            for (arm, &left) in body.arms.iter().zip(&arm_left) {
                let deg = (if left { -a } else { a }).to_degrees();
                turn(m, &mut pose, &w, arm[0], axis(right, deg));
            }
        }
        if let Some(hd) = body.head
            && !acting
        {
            turn(m, &mut pose, &w, hd, limit(fr.tilt.inv(), k.head_max[1]));
        }
        pass1.push(pose);
        srcs.push(src);
    }

    // Stances per limb in time order; plan starts every limb with a stance at t 0 (no heel strike).
    let yaw_at = |t: f64| p.samples[frame_of(t)].yaw;
    let mut stances: Vec<Vec<Stance>> = body.limbs.iter().map(|_| vec![]).collect();
    for step in &p.steps {
        stances[step.limb].push(Stance {
            start: step.td,
            lo: step.lo,
            at: V(step.at.0, body.limbs[step.limb].contact.1, step.at.2),
            yaw: yaw_at(step.td),
            heel_in: step.td > 0.,
        });
    }
    for v in &mut stances {
        v.sort_by(|a, b| a.start.total_cmp(&b.start));
    }
    let local = contact_locals(body, &rest);
    let base_pts: Vec<Vec<(V, V)>> = if srcs.iter().any(|&s| is_cycle(s)) {
        pass1
            .iter()
            .map(|q| {
                let w = m.world(q);
                body.limbs
                    .iter()
                    .zip(&local)
                    .map(|(l, o)| (w[l.contact_node].pt(*o), w[l.bones[2]].1))
                    .collect()
            })
            .collect()
    } else {
        vec![]
    };
    let ends: Vec<(V, Q)> = body
        .limbs
        .iter()
        .map(|l| (rest[l.bones[2]].1, rest[l.bones[2]].decomp().q))
        .collect();
    let drop = 0.002 / mpu;
    // How far aside each limb's swing after stance i goes round the other foot.
    let detours: Vec<Vec<V>> = (0..body.limbs.len())
        .map(|li| {
            let v = &stances[li];
            let others = stances.get(1 - li.min(1)).map_or(&[][..], |o| &o[..]);
            v.windows(2)
                .map(|ab| detour(body, li, (&ab[0], &ab[1]), others, yaw0))
                .collect()
        })
        .collect();

    // Pass 2: plant, then match the planned COM (not in `act` moves, whose clip owns the body).
    let mut poses = Vec::with_capacity(n);
    let mut contact = Vec::with_capacity(n);
    for (f, mut pose) in pass1.into_iter().enumerate() {
        let s = &p.samples[f];
        let fr = frame(body, s);
        let act_move = matches!(req.moves[s.mv].kind, Kind::Act);
        let free_swing = act_move || matches!(srcs[f], Src::Act(_));
        let mut goals = Vec::with_capacity(body.limbs.len());
        let mut on = Vec::with_capacity(body.limbs.len());
        let mut hold = vec![1.; body.limbs.len()];
        for (li, ((l, v), &(end_rest, end_q))) in
            body.limbs.iter().zip(&stances).zip(&ends).enumerate()
        {
            let Some(i) = v.partition_point(|x| x.start <= s.t).checked_sub(1) else {
                on.push(false);
                goals.push(Goal::Free);
                continue;
            };
            let a = &v[i];
            on.push(s.t <= a.lo || i + 1 == v.len());
            goals.push(match v.get(i + 1) {
                Some(b) if s.t > a.lo => {
                    if free_swing {
                        Goal::Free
                    } else {
                        let r0 = stance_roll(&k.roll, l.foot, 1., a.heel_in, true);
                        let r1 = stance_roll(&k.roll, l.foot, 0., b.heel_in, i + 2 < v.len());
                        let (c0, ..) = foot_at(l, body.lateral, end_rest, a.at, a.yaw - yaw0, r0);
                        let (c1, ..) = foot_at(l, body.lateral, end_rest, b.at, b.yaw - yaw0, r1);
                        let u = ((s.t - a.lo) / (b.start - a.lo).max(1e-9)).clamp(0., 1.);
                        hold[li] = swing_hold(u);
                        let round = detours[li][i] * (PI * u).sin();
                        if is_cycle(srcs[f]) {
                            let (c_lo, c_td) = (
                                base_pts[frame_of(a.lo)][li].0,
                                base_pts[frame_of(b.start)][li].0,
                            );
                            Goal::Move(base_pts[f][li].1 + (c0 - c_lo).lerp(c1 - c_td, u) + round)
                        } else {
                            let e = mj(u);
                            let yaw = a.yaw - yaw0 + wrap(b.yaw - a.yaw) * e;
                            let q = foot_q(body.lateral, yaw, r0 + (r1 - r0) * e);
                            let lift = info[p.samples[frame_of(b.start)].mv].swing * (PI * u).sin();
                            let c = c0.lerp(c1, e) + V::Y * lift + round;
                            Goal::Plant(c + q.rot(end_rest - l.contact), q * end_q)
                        }
                    }
                }
                next => {
                    let u = ((s.t - a.start) / (a.lo - a.start).max(1e-9)).clamp(0., 1.);
                    let roll = stance_roll(&k.roll, l.foot, u, a.heel_in, next.is_some());
                    let (_, goal, q) = foot_at(l, body.lateral, end_rest, a.at, a.yaw - yaw0, roll);
                    Goal::Plant(goal, q * end_q)
                }
            });
        }
        let poles: Vec<V> = body.limbs.iter().map(|l| fr.q.rot(l.pole_body)).collect();
        // Each COM step re-plants from the unplanted pose: plant only lowers, so a girdle lowered
        // for an earlier root position would otherwise stay lower than the final one needs.
        let base = pose.clone();
        plant(m, body, &mut pose, &goals, &poles, &hold, drop);
        if !act_move {
            let (r, mut shift) = (body.root, V::default());
            for _ in 0..k.com_iters {
                let c = body.mass.com(&m.world(&pose), &[r]);
                shift = shift + V(s.com.0 - c.0, 0., s.com.2 - c.2);
                pose = base.clone();
                let w = m.world(&pose);
                set_world(m, &mut pose, &w, r, w[r].1 + shift, w[r].decomp().q);
                plant(m, body, &mut pose, &goals, &poles, &hold, drop);
            }
        }
        poses.push(pose);
        contact.push(on);
    }

    let chains = follow_chains(m, body, req, skip_bones)?;
    if !chains.is_empty() {
        let springs = chains.iter().map(|(bones, hz, zeta)| {
            obj([
                ("Bones", arr(bones.iter().map(|b| st(&format!("#{b}"))))),
                ("Hz", J::Num(*hz)),
                ("Zeta", J::Num(*zeta)),
            ])
        });
        let spec = obj([("spring_chains", arr(springs)), ("warmup_s", J::Num(0.5))]);
        at(
            "locomotion.follow_through",
            crate::physics::bake_clip(m, &mut poses, fps, &spec),
        )?;
    }
    Ok((poses, contact))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn stepping_recovers_the_phase_duty_and_stance_speed_of_a_synthetic_cycle() {
        // Lateral-sequence walk: each contact slides back 2A at constant speed while in stance
        // (touchdown at +A), then swings forward by minimum jerk. 120 samples, limb 0 touches
        // down at loop fraction 0.2.
        let (n, period, amp) = (120, 1.2, 0.3);
        let (phase0, offsets, duty) = (0.2, [0., 0.5, 0.25, 0.75], [0.6, 0.6, 0.65, 0.65]);
        let tracks: Vec<Vec<f64>> = (0..4)
            .map(|i| {
                (0..n)
                    .map(|k| {
                        let x = frac(k as f64 / n as f64 - phase0 - offsets[i]);
                        if x < duty[i] {
                            amp - 2. * amp * x / duty[i]
                        } else {
                            -amp + 2. * amp * mj((x - duty[i]) / (1. - duty[i]))
                        }
                    })
                    .collect()
            })
            .collect();
        let (o, b, p0, v) = stepping(&tracks, period).unwrap();
        assert!(close(p0, phase0));
        for i in 0..4 {
            assert!(close(o[i], offsets[i]), "offset {i}: {}", o[i]);
            assert!(close(b[i], duty[i]), "duty {i}: {}", b[i]);
            assert!(
                close(v[i], 2. * amp / (duty[i] * period)),
                "speed {i}: {}",
                v[i]
            );
        }
        assert!(close(median(vec![3., 1., 2.]), 2.) && close(median(vec![4., 1., 3., 2.]), 2.5));
        // a contact that never moves fore and aft has no stepping
        assert!(stepping(&[vec![0.; 10], vec![0.; 10]], period).is_none());
    }

    #[test]
    fn a_hip_sinks_only_for_a_foot_that_sinking_can_reach() {
        // 0.9 m above the ground, 0.8 m leg: 0.3 m aside needs 0.9 - sqrt(0.64 - 0.09)
        let need = |flat: f64| sink(V(flat, -0.9, 0.), 0.8, 0.25);
        assert!(close(need(0.3), 0.9 - 0.55f64.sqrt()));
        // capped, and fading out for a foot farther aside than the leg is long
        assert!(close(need(0.75), 0.25) && close(need(0.8), 0.25));
        assert!(need(0.9) < 0.25 && close(need(1.2), 0.));
        // a swinging foot holds the hips at liftoff and touchdown only
        assert!(close(swing_hold(0.), 1.) && close(swing_hold(1.), 1.));
        assert!(close(swing_hold(0.55), 0.));
    }

    #[test]
    fn feet_land_on_the_heel_and_leave_from_the_toe() {
        let r = Roll {
            heel: 0.2,
            flat_u: 0.12,
            heel_off: 0.6,
            toe: 0.6,
            digi_u: 0.7,
            digi: 0.5,
        };
        let p = Foot::Plantigrade;
        assert!(close(stance_roll(&r, p, 0., true, true), 0.2));
        assert!(close(stance_roll(&r, p, 0.3, true, true), 0.));
        assert!(close(stance_roll(&r, p, 1., true, true), -0.6));
        // a final stance stays flat; a standing start has no heel strike
        assert!(close(stance_roll(&r, p, 1., true, false), 0.));
        assert!(close(stance_roll(&r, p, 0., false, true), 0.));
        let d = Foot::Digitigrade;
        assert!(close(stance_roll(&r, d, 0.5, true, true), 0.));
        assert!(close(stance_roll(&r, d, 1., true, true), -0.5));
        // positive roll lifts the toes: rest right is -X, forward +Z
        let q = foot_q(V(-1., 0., 0.), 0., 0.3);
        assert!(close(q.rot(V(0., 0., 1.)).1, 0.3f64.sin()));
    }

    #[test]
    fn the_body_frame_turns_banks_toward_the_right_and_pitches_forward() {
        let (q, _) = body_q(PI / 2., 0., 0., 0.);
        let f = q.rot(V(0., 0., 1.));
        assert!(close(f.0, 1.) && close(f.2, 0.));
        // facing +Z, right is -X: a positive bank tilts the top toward -X
        let (_, tilt) = body_q(0., 0.1, 0., 0.);
        assert!(close(tilt.rot(V::Y).0, -(0.1f64.sin())));
        let (_, tilt) = body_q(0., 0., 0.1, 0.);
        assert!(close(tilt.rot(V::Y).2, 0.1f64.sin()));
        assert!(close(limit(axis(V::Y, 90.), 0.5).1, (0.25f64).cos()));
    }
}
