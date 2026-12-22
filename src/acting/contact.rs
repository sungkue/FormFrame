//! Shared actor-clock contacts. Bake only corrections, never a second copy of the skeleton.
use super::{CastRef, Script, To, Verb, flat};
use crate::{R, body::Body, fail, json::*, math::*, model::Model};
#[path = "contact_elbow.rs"]
mod elbow;
#[path = "contact_environment.rs"]
mod environment;
pub(crate) use environment::{Obstacle, supporting_top};
#[path = "contact_knee.rs"]
mod knee;
#[path = "contact_limits.rs"]
pub(super) mod limits;
#[path = "contact_manifold.rs"]
mod manifold;
#[path = "contact_profile.rs"]
mod profile;
#[path = "contact_sweep.rs"]
mod sweep;
use manifold::Shell;
use profile::{Kind, Profile};
#[path = "contact_grip.rs"]
mod grip;
#[path = "contact_pair.rs"]
mod pair;
#[path = "contact_pair_ik.rs"]
mod pair_ik;
#[path = "contact_response.rs"]
mod response;
#[path = "contact_seat.rs"]
mod seat;
#[path = "contact_self_hit.rs"]
mod self_hit;
#[path = "contact_support.rs"]
pub(super) mod support;

pub(crate) struct Pickup {
    pub side: usize,
    pub start: f64,
    pub at: f64,
    pub end: f64,
    pub delta: V,
    pub orientation: Option<Q>,
    pub overhead: bool,
    pub low: bool,
    pub flat_card: bool,
    pub late_curl: bool,
    pub target: V,
    pub two: bool,
    pub clearance: V,
    pub pad: V,
    pub support_y: Option<f64>,
    pub prop_half_y: f64,
}
pub(crate) struct Grip {
    pub start: f64,
    pub end: f64,
    // Local targets make a held pose seekable; no previous-frame state.
    lead: f64,
    finger_lead: f64,
    side: usize,
    compression: Option<(usize, usize, f64)>,
    support: Option<Box<(V, [V; 3], Tr)>>,
    joints: Vec<(usize, Q, bool)>,
}
pub(crate) struct Shape {
    pub sphere: bool,
    pub com: V,
    pub two: bool,
    pub centre: V,
    pub axes: [V; 3],
    pub parts: Vec<(V, [V; 3])>,
}
struct Seat {
    point: V,
    start: f64,
    end: f64,
    blend: f64,
}
#[derive(Clone, Copy, Default)]
struct Frame {
    offset: V,
    impulse: V,
    orientation: [Option<(V, V)>; 2],
    goals: [Option<(V, f64)>; 2],
}
#[derive(Default)]
pub(crate) struct Track {
    fps: f64,
    frames: Vec<Frame>,
    seat: Option<Seat>,
    pub pickups: Vec<Pickup>,
    pub grips: Vec<Grip>,
    pub obstacles: Vec<Obstacle>,
    pub preserved_hands: [bool; 2],
    protected: [bool; 2],
    profile: Profile,
}
fn ease(f: f64) -> f64 {
    let u = f.clamp(0., 1.);
    u * u * (3. - 2. * u)
}
/// Interpolate the elbow bend plane around the shoulder-to-wrist ray without
/// collapsing when `source` and `target` point in opposite directions.
fn blend_elbow_pole(source: V, target: V, ray: V, u: f64) -> V {
    let u = u.clamp(0., 1.);
    if ray.len() < 1e-4 {
        let mix = source * (1. - u) + target * u;
        return if mix.len() > 1e-6 { mix } else { target };
    }
    let ray_u = ray.unit();
    let s_lat = elbow::lateral(source, ray_u);
    let t_lat = elbow::lateral(target, ray_u);
    if s_lat.len() < 1e-5 {
        return target;
    }
    if t_lat.len() < 1e-5 {
        return source;
    }
    let (a, b) = (s_lat.unit(), t_lat.unit());
    let deg = a.cross(b).dot(ray_u).atan2(a.dot(b)).to_degrees();
    crate::kinematics::axis(ray_u, deg * u).rot(a)
}
fn parse_preserve_hands(spec: &J) -> R<[bool; 2]> {
    match spec {
        J::Null | J::Bool(false) => Ok([false, false]),
        J::Bool(true) => Ok([true, true]),
        J::Arr(items) => {
            let mut out = [false, false];
            for item in items {
                match item.s()? {
                    "L" => out[0] = true,
                    "R" => out[1] = true,
                    other => {
                        return fail(&format!(
                            "preserve_hands: expected \"L\" or \"R\", got \"{other}\""
                        ));
                    }
                }
            }
            Ok(out)
        }
        other => fail(&format!(
            "preserve_hands: expected boolean or [\"L\"|\"R\"], got {}",
            other.got()
        )),
    }
}
impl Track {
    fn frame(&self, t: f64) -> Frame {
        let x = (t * self.fps).max(0.);
        let i = x as usize;
        let Some(&a) = self.frames.get(i) else {
            return self.frames.last().copied().unwrap_or_default();
        };
        let Some(&b) = self.frames.get(i + 1) else {
            return a;
        };
        let u = x.fract();
        if u == 0. {
            return a;
        }
        Frame {
            offset: a.offset.lerp(b.offset, u),
            impulse: a.impulse.lerp(b.impulse, u),
            orientation: std::array::from_fn(|s| match (a.orientation[s], b.orientation[s]) {
                (Some((x, y)), Some((p, q))) => Some((x.lerp(p, u).unit(), y.lerp(q, u).unit())),
                (x, y) => x.or(y),
            }),
            goals: std::array::from_fn(|s| match (a.goals[s], b.goals[s]) {
                (Some((p, w)), Some((q, v))) => Some((p.lerp(q, u), w + (v - w) * u)),
                (Some((p, w)), _) => Some((p, w * (1. - u))),
                (_, Some((p, w))) => Some((p, w * u)),
                _ => None,
            }),
        }
    }
    pub(crate) fn offset(&self, t: f64) -> V {
        self.frame(t).offset
    }
    pub(crate) fn palm_inward(&self, side: usize) -> V {
        self.profile.palm[side].inward
    }
    fn clamp_world_point(&self, pt: V, radius: f64, from_above: bool) -> V {
        let (lift, _) = environment::max_surface_lift(&[(pt, radius)], &self.obstacles, from_above);
        if lift > 0. { pt + V::Y * lift } else { pt }
    }
    fn hand_obstacle_samples(
        &self,
        m: &Model,
        b: &Body,
        world: &crate::model::World,
        place: M,
        side: usize,
        active_pick: Option<&Pickup>,
    ) -> Vec<(V, f64)> {
        let Some(chain) = b.arms[side].as_ref().and_then(|a| a.chain()) else {
            return Vec::new();
        };
        let scale = place.0[1].len().max(1e-6);
        let hand_r = (self.profile.hand[side] * scale).max(0.018);
        let pad_r = active_pick.map_or(hand_r * 0.65, |pick| {
            (pick.prop_half_y + 0.004).max(hand_r * 0.65)
        });
        let finger_r = (hand_r * 0.45).max(0.008);
        let h = chain[2];
        let prefix = if side == 0 { "left_" } else { "right_" };
        let mut pts = Vec::with_capacity(2 + b.fingers.len());
        pts.push((place.pt(world[h].1), hand_r));
        if let Some(pick) = active_pick {
            pts.push((place.pt(world[h].pt(pick.pad)), pad_r));
        }
        for (name, &bone) in &b.fingers {
            if name.starts_with(prefix)
                || std::iter::successors(Some(bone), |&k| m.parent[k]).any(|k| k == h)
            {
                pts.push((place.pt(world[bone].1), finger_r));
            }
        }
        pts
    }
    fn enforce_hand_obstacles(&self, m: &Model, b: &Body, p: &mut [Tr], place: M, t: f64) {
        if self.obstacles.is_empty() {
            return;
        }
        for side in 0..2 {
            let Some(chain) = b.arms[side].as_ref().and_then(|a| a.chain()) else {
                continue;
            };
            let active_pick = self.pickups.iter().find(|pick| {
                if pick.side != side {
                    return false;
                }
                let dur = (pick.at - pick.start).max(f64::EPSILON);
                t >= pick.start && t <= pick.end + dur
            });
            let active_grip = self
                .grips
                .iter()
                .any(|g| g.side == side && t >= g.start - g.lead && t < g.end);
            if active_pick.is_none() && !active_grip {
                continue;
            }
            let from_above = active_pick.is_some_and(|pick| pick.support_y.is_some());
            let h = chain[2];
            for _ in 0..2 {
                let mut world = m.world(p);
                let pts = self.hand_obstacle_samples(m, b, &world, place, side, active_pick);
                let (lift, _) = environment::max_surface_lift(&pts, &self.obstacles, from_above);
                if lift <= 1e-5 {
                    break;
                }
                let saved_q = world[h].decomp().q;
                let goal = world[h].1 + place.inv_dir(V::Y * lift);
                let pole = elbow::pole(m, b, &world, side);
                crate::kinematics::solve_prepared(
                    m,
                    p,
                    chain,
                    goal,
                    (pole, true),
                    Some(V::default()),
                    &mut world,
                );
                let forward = saved_q.rot(self.profile.palm[side].along);
                let clamped_q = limits::wrist(saved_q, forward, world[h].1 - world[chain[1]].1);
                crate::kinematics::turn(m, p, &world, h, clamped_q * world[h].decomp().q.inv());
            }
        }
    }
    pub(crate) fn apply(&self, m: &Model, b: &Body, p: &mut [Tr], place: M, t: f64) {
        self.apply_inner(m, b, p, place, t, None);
    }
    fn diagnose_wrist_reasons(
        &self,
        m: &Model,
        b: &Body,
        base_pose: &[Tr],
        base_place: M,
        t: f64,
        side: usize,
        hand_bone: usize,
    ) -> Vec<&'static str> {
        let mut reasons = Vec::new();
        let mut shifted_place = base_place;
        shifted_place.1 = shifted_place.1 + self.offset(t);
        if (shifted_place.1 - base_place.1).len() > 1e-5 {
            reasons.push("body_shift");
        }
        let mut p = base_pose.to_vec();
        self.apply_inner(
            m,
            b,
            &mut p,
            shifted_place,
            t,
            Some((side, hand_bone, &mut reasons)),
        );
        reasons
    }
    fn apply_inner(
        &self,
        m: &Model,
        b: &Body,
        p: &mut [Tr],
        place: M,
        t: f64,
        mut probe: Option<(usize, usize, &mut Vec<&'static str>)>,
    ) {
        let snap = |p: &[Tr], probe: &Option<(usize, usize, &mut Vec<&'static str>)>| {
            probe.as_ref().map(|&(_, h, _)| {
                let d = place.mul(m.world(p)[h]).decomp();
                (d.t, d.q)
            })
        };
        let record =
            |before: Option<(V, Q)>,
             p: &[Tr],
             label: &'static str,
             probe: &mut Option<(usize, usize, &mut Vec<&'static str>)>| {
                if let (Some((t0, q0)), Some((_, h, reasons))) = (before, probe.as_mut()) {
                    let d = place.mul(m.world(p)[*h]).decomp();
                    let deg = 2. * q0.dot(d.q).abs().clamp(0., 1.).acos().to_degrees();
                    if (d.t - t0).len() > 1e-5 || deg > 0.02 {
                        reasons.push(label);
                    }
                }
            };
        let f = self.frame(t);
        if let Some(s) = &self.seat {
            let w = ease(((t - s.start) / s.blend).min((s.end - t) / s.blend));
            if w > 0. {
                let before = snap(p, &probe);
                seat::sit(m, b, p, place, s.point, w);
                record(before, p, "seat", &mut probe);
            }
        }
        if f.impulse.len() > 0. {
            let before = snap(p, &probe);
            response::react(m, b, p, place.inv_dir(f.impulse));
            record(before, p, "balance_impulse", &mut probe);
        }
        let before = snap(p, &probe);
        knee::apply(m, b, p);
        limits::apply(m, b, p, self.protected);
        record(before, p, "joint_limits", &mut probe);
        let mut locked = self.protected;
        let before = snap(p, &probe);
        for (s, goal) in f.goals.into_iter().enumerate() {
            let Some((target, w)) = goal else { continue };
            if w <= 0. || self.protected[s] {
                continue;
            }
            let Some(chain) = b.arms[s].as_ref().and_then(|l| l.chain()) else {
                continue;
            };
            let mut world = m.world(p);
            let wrist = world[chain[2]].1;
            let pole = world[chain[1]].1 - world[chain[0]].1;
            let mut want = wrist.lerp(place.inv_dir(target - place.1), w);
            // Fold the elbow away from the intended finger direction. Preserve
            // the existing pole through entry and release.
            let guided = f.orientation[s].map(|(along, _)| {
                let d = place.inv_dir(along).unit();
                let shoulder = world[chain[0]].1;
                let ray = want - shoulder;
                let dir = ray.unit();
                let bend = dir.dot(d).clamp(-1., 1.).acos() - limits::WRIST_SWING.to_radians();
                // Reserve enough elbow flexion to turn the palm without bending
                // the wrist past its cone when the other actor is still far away.
                if bend > 0. {
                    let h = (wrist - world[chain[1]].1).len();
                    let reserve = h * bend.sin();
                    let limit =
                        h * bend.cos() + (pole.dot(pole) - reserve * reserve).max(0.).sqrt();
                    if limit > 0. && ray.len() > limit {
                        want = shoulder + dir * limit;
                    }
                }
                pole.unit().lerp(
                    -d - b.frame.up
                        * (1. - ease(bend.max(0.) / limits::WRIST_SWING.to_radians() * 4.)),
                    w,
                )
            });
            crate::kinematics::solve_prepared(
                m,
                p,
                chain,
                want,
                (guided.unwrap_or(pole), guided.is_some()),
                Some(V::default()),
                &mut world,
            );
            if let Some((along, inward)) = f.orientation[s] {
                let palm = self.profile.palm[s];
                let q = world[chain[2]].decomp().q;
                let d = place.inv_dir(along).unit();
                let face = place.inv_dir(inward).unit();
                let swing = Q::arc(q.rot(palm.along), d);
                let normal = swing.rot(q.rot(palm.inward));
                let roll = normal
                    .cross(face)
                    .dot(d)
                    .atan2(normal.dot(face))
                    .to_degrees();
                let delta = crate::kinematics::axis(d, roll) * swing;
                let turn = Q::default().slerp(delta, w);
                let forearm = (world[chain[2]].1 - world[chain[1]].1).unit();
                let finger = turn.rot(q.rot(palm.along));
                let turn = limits::wrist(turn, finger, forearm);
                crate::kinematics::turn(m, p, &world, chain[2], turn);
            }
            locked[s] = true;
        }
        record(before, p, "contact_reach", &mut probe);
        let active_arm = |side: usize| {
            self.pickups.iter().any(|pick| {
                pick.side == side && {
                    let dur = (pick.at - pick.start).max(f64::EPSILON);
                    t >= pick.start && t <= pick.end + dur
                }
            }) || self
                .grips
                .iter()
                .any(|g| g.side == side && t >= g.start - g.lead && t < g.end)
        };
        let skip_preserved = std::array::from_fn(|s| self.preserved_hands[s] && !active_arm(s));
        let before = snap(p, &probe);
        self_hit::protect(m, b, p, locked, skip_preserved, &self.profile);
        record(before, p, "self_collision", &mut probe);
        let before = snap(p, &probe);
        for pick in &self.pickups {
            let duration = (pick.at - pick.start).max(f64::EPSILON);
            let weight =
                ease((t - pick.start) / duration).min(ease(1. - (t - pick.end) / duration));
            if weight <= 0. {
                continue;
            }
            let Some(chain) = b.arms[pick.side].as_ref().and_then(|a| a.chain()) else {
                continue;
            };
            if pick.low
                && b.pelvis.is_some()
                && b.legs
                    .iter()
                    .all(|leg| leg.as_ref().and_then(|l| l.chain()).is_some())
            {
                self.low_take(m, b, p, place, t, pick, chain, duration);
                locked[pick.side] = true;
                continue;
            }
            let w = m.world(p);
            let u = ((t - pick.start) / duration).clamp(0., 1.);
            let arc = ease(u * 1.5) * ease((1. - u) * if pick.overhead { 4.5 } else { 4. });
            let ret_arc = if pick.support_y.is_some() && t > pick.end {
                let ur = ((t - pick.end) / duration).clamp(0., 1.);
                ease(ur * 3.) * ease((1. - ur) * 2.)
            } else {
                0.
            };
            let ret_lift = if ret_arc > 0. {
                V::Y * (pick.clearance.1.max(0.04) * ret_arc)
            } else {
                V::default()
            };
            let mut want = w[chain[2]].pt(pick.pad)
                + place.inv_dir(pick.delta * weight + pick.clearance * arc + ret_lift);
            if !self.obstacles.is_empty() {
                let scale = place.0[1].len().max(1e-6);
                let pad_r = (pick.prop_half_y + 0.004)
                    .max((self.profile.hand[pick.side] * scale).max(0.018) * 0.65);
                let clamped =
                    self.clamp_world_point(place.pt(want), pad_r, pick.support_y.is_some());
                want = place.inv_dir(clamped - place.1);
            }
            // Return the bend plane to the clip before the pickup IK switches off.
            let fade = duration.min(0.32).max(f64::EPSILON);
            let release = ease((pick.end + duration - t) / fade);
            let mut source = w[chain[1]].1 - w[chain[0]].1;
            let pole = elbow::pole(m, b, &w, pick.side);
            let base_ray = (w[chain[2]].1 - w[chain[0]].1).unit();
            if !self.preserved_hands[pick.side] && base_ray.len() >= 0.5 {
                let old = elbow::lateral(source, base_ray);
                let g0 = elbow::lateral(pole, base_ray);
                if old.len() >= source.len() * 0.01 && g0.len() > 1e-4 {
                    let cos = old.unit().dot(g0.unit());
                    if cos < 0.5 {
                        let ue = ((0.5 - cos) * 2.).clamp(0., 1.);
                        source = old.unit().lerp(g0.unit(), ue * ue * (3. - 2. * ue));
                    }
                }
            }
            if let Some(delta) = pick.orientation {
                let h = chain[2];
                let q = w[h].decomp().q;
                let contact = q * Q::default().slerp(delta, ease(u * 1.5) * weight);
                let end = place.inv_dir(pick.target - place.1);
                let mut at = if t <= pick.at && pick.overhead {
                    // Raise outside the silhouette, traverse above the handle, then lower.
                    let from = w[h].pt(pick.pad);
                    let travel = from.lerp(end, ease((u - 0.35) * 2.2));
                    let lift = from.lerp(end, ease(u * 1.9));
                    let up = place.inv_dir(V::Y);
                    travel
                        + up * ((lift - travel).dot(up) / up.dot(up).max(1e-12))
                        + place.inv_dir(pick.clearance) * arc
                } else if t <= pick.at {
                    w[h].pt(pick.pad).lerp(end, weight) + place.inv_dir(pick.clearance) * arc
                } else {
                    want
                };
                if !self.obstacles.is_empty() {
                    let scale = place.0[1].len().max(1e-6);
                    let pad_r = (pick.prop_half_y + 0.004)
                        .max((self.profile.hand[pick.side] * scale).max(0.018) * 0.65);
                    let clamped =
                        self.clamp_world_point(place.pt(at), pad_r, pick.support_y.is_some());
                    at = place.inv_dir(clamped - place.1);
                }
                let goal = at - contact.rot(q.inv().rot(w[h].dir(pick.pad)));
                let forward = contact.rot(self.profile.palm[pick.side].along);
                let guide = blend_elbow_pole(
                    source,
                    pole - forward * weight * 2.,
                    goal - w[chain[0]].1,
                    release,
                );
                let mut solved = w;
                crate::kinematics::solve_prepared(
                    m,
                    p,
                    chain,
                    goal,
                    (guide, true),
                    Some(V::default()),
                    &mut solved,
                );
                // Keep the solved elbow plane. Re-steering it invalidates the wrist limit.
                locked[pick.side] = true;
                let contact = limits::wrist(contact, forward, solved[h].1 - solved[chain[1]].1);
                crate::kinematics::turn(m, p, &solved, h, contact * solved[h].decomp().q.inv());
                continue;
            }
            let guide = blend_elbow_pole(source, pole, want - w[chain[0]].1, release);
            crate::kinematics::solve_chain(m, p, chain, want, guide, true, Some(pick.pad));
            locked[pick.side] = true;
        }
        record(before, p, "pickup_ik", &mut probe);
        let before = snap(p, &probe);
        for g in &self.grips {
            let Some(&(centre, axes, entry)) = g.support.as_deref() else {
                continue;
            };
            let other = 1 - g.side;
            if t < g.start - g.lead
                || t >= g.end
                || locked[other]
                || self
                    .grips
                    .iter()
                    .any(|x| x.side == other && t >= x.start - x.lead && t < x.end)
            {
                continue;
            }
            let Some(arm) = &b.arms[g.side] else { continue };
            // While approaching, the prop still belongs to the scene.
            let wrist = if t < g.start {
                entry
            } else {
                place.mul(m.world(p)[arm.end]).decomp()
            };
            let local = |v| place.inv_dir(wrist.q.rot(v));
            let blend =
                ease((t - g.start + g.lead) / g.lead.max(0.125)).min(ease((g.end - t) * 8.));
            support::apply(
                m,
                b,
                p,
                g.side,
                blend,
                place.inv_dir(wrist.t - place.1) + local(centre),
                axes.map(local),
                self.profile.palm[other],
            );
            locked[other] = true;
        }
        record(before, p, "two_hand_support", &mut probe);
        let before = snap(p, &probe);
        elbow::finish(m, b, p, &self.profile, locked, skip_preserved);
        record(before, p, "elbow_stabilize", &mut probe);
        let before = snap(p, &probe);
        limits::distribute(m, b, p, self.protected);
        record(before, p, "twist_distribute", &mut probe);
        for g in &self.grips {
            if t < g.start - g.lead || t >= g.end {
                continue;
            }
            let weight = ease(
                (t - g.start + g.finger_lead)
                    / if g.finger_lead > 0. {
                        g.finger_lead
                    } else {
                        0.125
                    },
            )
            .min(ease((g.end - t) * 8.));
            // For overhead handles the thumb clears the rail before the fingers curl.
            let thumb_weight = if g.lead > 0. {
                ease(1. + (t - g.start) / (g.lead * 0.92)).min(ease((g.end - t) * 8.))
            } else {
                weight
            };
            for &(bone, target, thumb) in &g.joints {
                let weight = if thumb { thumb_weight } else { weight };
                p[bone].q = p[bone].q.slerp(target, weight);
            }
        }
        let before = snap(p, &probe);
        self.enforce_hand_obstacles(m, b, p, place, t);
        record(before, p, "obstacle_clamp", &mut probe);
    }

    #[allow(clippy::too_many_arguments)]
    fn low_take(
        &self,
        m: &Model,
        b: &Body,
        p: &mut [Tr],
        place: M,
        t: f64,
        pick: &Pickup,
        chain: [usize; 3],
        duration: f64,
    ) {
        let before = m.world(p);
        let hips = b.pelvis.unwrap();
        let legs = b
            .legs
            .each_ref()
            .map(|l| l.as_ref().unwrap().chain().unwrap());
        let up = place.inv_dir(V::Y).unit();
        let target = place.inv_dir(pick.target - place.1);
        let feet = (before[legs[0][2]].1 + before[legs[1][2]].1) * 0.5;
        let front = b.carried(m, &before, hips)[0];
        let forward = (front - up * front.dot(up)).unit();
        let leg = (before[hips].1 - feet).dot(up).max(1e-6);
        let u = (t - pick.at) / duration;
        let bend = ease(1. + u) * ease(1. - u);
        let shift =
            (-up * (leg * 0.69 - (target - feet).dot(up).max(0.)) - forward * leg * 0.13) * bend;
        p[hips].t = p[hips].t + m.parent[hips].map_or(shift, |i| before[i].inv_dir(shift));
        if let Some(&spine) = b.spine.first() {
            crate::kinematics::turn(
                m,
                p,
                &before,
                spine,
                crate::kinematics::axis(up.cross(forward).unit(), 72. * bend),
            );
        }
        for leg in legs {
            crate::kinematics::ik(m, p, leg, before[leg[2]].1, forward, true);
        }
        let mut world = m.world(p);
        let other = 1 - pick.side;
        if bend > 0.
            && !self.protected[other]
            && !self
                .grips
                .iter()
                .any(|g| g.side == other && t >= g.start - g.lead && t < g.end)
            && let Some(arm) = b.arms[other].as_ref().and_then(|a| a.chain())
        {
            let shoulder = arm[0];
            let counter = before[shoulder].decomp().q * world[shoulder].decomp().q.inv();
            crate::kinematics::turn(m, p, &world, shoulder, Q::default().slerp(counter, 0.75));
        }
        let [shoulder, _, hand] = chain;
        let palm = self.profile.palm[pick.side];
        let initial = before[hand].decomp().q;
        let forward_hand = (forward - up * if pick.flat_card { 0.62 } else { 0.36 }).unit();
        let swing = Q::arc(initial.rot(palm.along), forward_hand);
        let inward = swing.rot(initial.rot(palm.inward));
        let roll = inward.cross(-up).dot(forward_hand).atan2(inward.dot(-up));
        let down = crate::kinematics::axis(forward_hand, roll.to_degrees()) * swing * initial;

        let carry = ease(u) * ease(1. - (t - pick.end) / duration);
        let q = if palm.along.len() > 0.5 {
            initial.slerp(down, ease(1. + u) * ease(1. - u * 0.65))
        } else {
            initial
        };
        let rest = before[hand].1;
        let contact = target - q.rot(initial.inv().rot(before[hand].dir(pick.pad)));
        let raised = before[shoulder].1 + forward * leg * 0.4 - up * leg * 0.45;
        let goal =
            rest.lerp(contact, bend).lerp(raised, carry) + up * leg * 0.24 * bend * (1. - bend);
        let pole = elbow::pole(m, b, &world, pick.side);
        crate::kinematics::solve_prepared(
            m,
            p,
            chain,
            goal,
            (pole, true),
            Some(V::default()),
            &mut world,
        );
        crate::kinematics::turn(m, p, &world, hand, q * world[hand].decomp().q.inv());
    }
    // Compress only wrist-weighted skin. Keep solved fingertips and attachment pivots fixed.
    pub(crate) fn compress(&self, w: &mut crate::model::World, t: f64) {
        for g in &self.grips {
            if let Some((bone, axis, depth)) = g.compression {
                let weight =
                    ease(1. + (t - g.start) / g.lead.max(0.125)).min(ease((g.end - t) * 8.));
                w[bone].0[axis] = w[bone].0[axis] * (1. - weight * depth);
            }
        }
    }
    pub(crate) fn prepare(
        &self,
        c: &CastRef,
        side: usize,
        start: f64,
        end: f64,
        g: Shape,
        free: &[J],
    ) -> Grip {
        let m = c.model;
        let b = &c.timeline.body;
        let mut p = m.rest.clone();
        let mut joints = vec![];
        let mut compression = None;
        let mut entry = None;
        if let Some(arm) = &b.arms[side] {
            let (actual, place) = c.timeline.at(m, start);
            let attached = place.mul(actual[arm.end]).decomp();
            entry = Some(attached);
            let wrist = place.mul(m.world(&p)[arm.end]).decomp();
            let local = |v| place.inv_dir(wrist.q.rot(v));
            let origin = place.inv_dir(wrist.t - place.1);
            let axes = g.axes.map(local);
            let basis = axes.map(|v| v.unit());
            let parts: Vec<_> = g
                .parts
                .iter()
                .filter(|_| !g.sphere)
                .map(|&(centre, a)| {
                    (
                        origin + local(centre),
                        V::from(a.map(|v| local(v).len())),
                        basis,
                    )
                })
                .collect();
            let masked = |name: &str| {
                free.iter().any(|v| {
                    v.s().is_ok_and(|s| {
                        name.contains(s)
                            || (matches!(s, "pinky" | "little")
                                && (name.contains("pinky") || name.contains("little")))
                    })
                })
            };
            let mut partial;
            let body = if free.is_empty() {
                b
            } else {
                partial = b.clone();
                partial.fingers.retain(|name, _| !masked(name));
                &partial
            };
            let gap = grip::grasp_parts(
                m,
                body,
                &mut p,
                side,
                origin + local(g.centre),
                V::from(axes.map(|v| v.len())),
                basis,
                1.,
                g.sphere,
                &parts,
                (origin + local(g.com), local(attached.q.inv().rot(-V::Y))),
                |bone| {
                    self.profile
                        .parts
                        .iter()
                        .find(|p| p.a == bone && p.kind == Kind::Finger(side))
                        .map_or(0., |p| p.r)
                },
            );
            let palm = self.profile.palm[side];
            let depth = wrist.q.rot(palm.inward);
            let radius = place.inv_dir(depth * palm.thickness).len();
            if radius > 0. && gap < radius && gap >= 0. {
                let axis = (0..3)
                    .max_by(|&i, &j| {
                        palm.inward.a()[i]
                            .abs()
                            .total_cmp(&palm.inward.a()[j].abs())
                    })
                    .unwrap();
                compression = Some((arm.end, axis, (1. - gap / radius).min(0.04)));
            }
            for (name, &bone) in &body.fingers {
                if p[bone].q.dot(m.rest[bone].q).abs() >= 1. - 1e-12 {
                    continue;
                }
                joints.push((bone, p[bone].q, name.contains("thumb")));
            }
        }
        let pickup = self
            .pickups
            .iter()
            .find(|v| v.at == start && v.side == side);
        let lead = pickup.map_or(0., |pick| (start - pick.start) * 0.45);
        let finger_lead = if pickup.is_some_and(|pick| pick.late_curl) {
            lead * 0.38
        } else {
            lead
        };
        let two = g.two
            || self
                .pickups
                .iter()
                .any(|v| v.at == start && v.side == side && v.two);
        Grip {
            side,
            compression,
            support: entry.filter(|_| two).map(|w| Box::new((g.com, g.axes, w))),
            start,
            end,
            lead,
            finger_lead,
            joints,
        }
    }
}

#[derive(Default, Clone, Copy)]
struct Sample {
    pelvis: V,
    chest: V,
    r: f64,
    front: V,
    lateral: f64,
    surface: [Option<(V, V)>; 2],
    palm: [profile::Palm; 2],
    hand: [f64; 2],
    arms: [Option<(V, f64, usize)>; 2],
    /// Height of the lower knee.
    knee: f64,
}
impl Sample {
    /// Lying: the trunk within 30 degrees of level and no knee hanging below it.
    fn lies(self) -> bool {
        let trunk = self.chest - self.pelvis;
        trunk.1.abs() < 0.5 * trunk.len() && self.knee > self.pelvis.1 - self.r
    }
    /// Whether the box `lo..hi` carries the body instead of standing in its way: a body lying on it
    /// (or level with its top beside it), or one sitting on it with its knees up there too. `at` is
    /// where the pelvis was accepted last.
    // shortcut: the box is the obstacle's bounds, so a bed whose headboard counts to the top is
    // taken as one block; its lying body is then only covered while the pelvis is over it.
    fn rests_on(self, at: V, lo: V, hi: V) -> bool {
        let over = at.0 > lo.0 && at.0 < hi.0 && at.2 > lo.2 && at.2 < hi.2;
        if self.lies() {
            return over || self.pelvis.1 >= hi.1;
        }
        let top = hi.1 - self.r;
        over && self.pelvis.1 >= top && self.knee >= top
    }
    fn radius(self, axis: V) -> f64 {
        let d = self.front.dot(axis).clamp(-1., 1.);
        (self.r * self.r * d * d + self.lateral * self.lateral * (1. - d * d)).sqrt()
    }
}
fn sample(c: &CastRef, t: f64, profile: &Profile, shell: &mut Shell, multi: bool) -> Sample {
    let (w, place) = c.timeline.at(c.model, t);
    let pose = super::Pose {
        m: c.model,
        body: &c.timeline.body,
        w,
        place,
    };
    let pelvis = pose.pelvis();
    let chest = pose.chest();
    let scale = place.0[1].len();
    if multi {
        shell.sample(&pose, profile, scale);
    }
    Sample {
        pelvis,
        chest,
        front: pose.facing()[0],
        r: profile.depth * scale,
        lateral: profile.torso * scale,
        surface: profile.chest_surface.map(|s| {
            let (v, n) = s?;
            let mat = place.mul(pose.w[pose.body.chest?]);
            Some((mat.pt(v), mat.dir(n).unit()))
        }),
        palm: profile.palm.map(|p| profile::Palm {
            thickness: p.thickness * scale,
            cross: p.cross * scale,
            length: p.length * scale,
            ..p
        }),
        hand: profile.hand.map(|v| v * scale),
        arms: std::array::from_fn(|s| Some((pose.shoulder(s), pose.reach(s), pose.arm(s)?[2]))),
        knee: c
            .timeline
            .body
            .legs
            .iter()
            .flatten()
            .filter_map(|l| l.lower)
            .map(|k| pose.bone(k).1)
            .fold(f64::INFINITY, f64::min),
    }
}
fn bounds(c: &CastRef) -> Option<(V, V)> {
    let (w, place) = c.timeline.at_raw(c.model, 0.);
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for p in c.model.meshes.iter().flat_map(|m| m.skin(&w)) {
        for (i, x) in place.pt(p).a().into_iter().enumerate() {
            lo[i] = lo[i].min(x);
            hi[i] = hi[i].max(x)
        }
    }
    (lo[0] <= hi[0]).then(|| (lo.into(), hi.into()))
}

fn touch(frame: &mut Frame, pose: Sample, side: usize, point: V, along: V, inward: V, w: f64) {
    let palm = pose.palm[side];
    // The fingers trace an arc while the wrist turns. Leave clearance on entry
    // and withdrawal, converging to the measured surface at full weight.
    let arc = 4. * w * (1. - w);
    let point = point
        - inward * (pose.hand[side] * arc + palm.length.abs() * f64::from(f32::EPSILON.sqrt()));
    let mut wrist = point - inward * pose.hand[side];
    if palm.thickness > 0. {
        frame.orientation[side] = Some((along, inward));
        wrist = point
            - along * palm.length
            - inward * palm.thickness
            - along.cross(inward) * palm.cross;
    }
    frame.goals[side] = Some((wrist, w));
}
fn reach_weight(it: &super::Item, t: f64) -> f64 {
    let timing = &it.spec["timing"];
    let hold = timing["hold_s"].f().unwrap_or(0.);
    let span = (it.main_end - it.start).max(1e-6);
    let release = it.main_end + hold + timing["settle_s"].f().unwrap_or(0.);
    let act = timing["act_s"].f().unwrap_or(span).max(1e-6);
    ease(((t - it.start) / act).min(1. + (release - t) / act))
}
fn links(cast: &[CastRef], script: &Script, poses: &[Sample], curr: &mut [Frame], t: f64) {
    for (it, target) in script.items.iter().zip(&script.targets) {
        let (Verb::Reach, Some(To::Bone(j, bone))) = (it.verb, *target) else {
            continue;
        };
        let i = it.who;
        if poses[i].r == 0. {
            continue;
        }
        if i == j || poses[j].r == 0. || t < it.start {
            continue;
        }
        let w = reach_weight(it, t);
        if w <= 0. {
            continue;
        }
        let side = usize::from(it.spec["side"].s().ok() != Some("L"));
        let Some((sh, r, _)) = poses[i].arms[side] else {
            continue;
        };
        let a = sh + curr[i].offset;
        let other = poses[j];
        if let Some(s) = other
            .arms
            .iter()
            .position(|arm| arm.is_some_and(|x| x.2 == bone))
        {
            let (sh2, r2, _) = other.arms[s].unwrap();
            let b = sh2 + curr[j].offset;
            let preferred = a.lerp(b, 0.5) - V::Y * (r.min(r2) * 0.35);
            let (p, q) = pair_ik::meeting(a, b, r, r2, preferred);
            let n = flat(other.pelvis + curr[j].offset - poses[i].pelvis - curr[i].offset).unit();
            let intent = script
                .items
                .iter()
                .zip(&script.targets)
                .find_map(|(partner, target)| {
                    let partner_side = usize::from(partner.spec["side"].s().ok() != Some("L"));
                    if partner.who != j
                        || partner.verb != Verb::Reach
                        || t < partner.start
                        || partner_side != s
                    {
                        return None;
                    }
                    let Some(To::Bone(actor, hand)) = *target else {
                        return None;
                    };
                    if actor != i || !poses[i].arms[side].is_some_and(|arm| arm.2 == hand) {
                        return None;
                    }
                    let v = reach_weight(partner, t);
                    (v > 0.).then_some(v)
                });
            if let Some(v) = intent {
                if i > j {
                    continue;
                }
                let weight = ease(w.min(v));
                let across = V::Y.cross(n) * if side == 1 { 1. } else { -1. };
                touch(&mut curr[i], poses[i], side, p, n, across, weight);
                touch(&mut curr[j], other, s, q, -n, -across, weight);
            } else if let Some([_, _, tip]) = cast[j].timeline.body.arms[s]
                .as_ref()
                .and_then(|l| l.chain())
            {
                let (world, place) = cast[j].timeline.at(cast[j].model, t);
                let pos = place.pt(world[tip].1) + curr[j].offset;
                curr[i].goals[side] = Some((
                    pos + (a - pos).unit() * (poses[i].hand[side] + other.hand[s]),
                    w,
                ));
            }
        } else if cast[j].timeline.body.chest == Some(bone) {
            let chest = other.chest + curr[j].offset;
            let normal =
                flat(poses[i].pelvis + curr[i].offset - other.pelvis - curr[j].offset).unit();
            let side_axis = V::Y.cross(normal);
            let lateral = (a - chest)
                .dot(side_axis)
                .clamp(-other.lateral * 0.38, other.lateral * 0.38);
            let point = chest + normal * other.radius(normal) + side_axis * lateral;
            let (point, normal) = other
                .surface
                .into_iter()
                .flatten()
                .filter(|(_, n)| n.dot(normal) > 0.5)
                .min_by(|(p, _), (q, _)| {
                    (*p + curr[j].offset - point)
                        .len()
                        .total_cmp(&(*q + curr[j].offset - point).len())
                })
                .map_or((point, normal), |(p, n)| (p + curr[j].offset, n));
            // Keep a consistent side even as the moving shoulder crosses
            // the normal. Projecting the reach alone is singular head-on.
            let up = (V::Y - normal * normal.dot(V::Y)).unit();
            let across = normal.cross(up) * if side == 1 { 1. } else { -1. };
            let along = (across * r + up * (point - a).dot(up)).unit();
            touch(&mut curr[i], poses[i], side, point, along, -normal, w);
        }
    }
}
type Plans = Vec<Option<Box<Track>>>;
pub(crate) fn plan(
    cast: &[CastRef],
    specs: &[&J],
    script: Option<&Script>,
    job_preserve: &J,
    fps: f64,
    end: usize,
) -> R<(Plans, J)> {
    let global_preserve = parse_preserve_hands(job_preserve)?;
    let n = cast.len();
    let mut tracks: Plans = (0..n).map(|_| None).collect();
    let mut characters = Vec::new();
    let mut obstacles = Vec::new();
    for (i, c) in cast.iter().enumerate() {
        let role = specs[i]["contact_role"].s().unwrap_or("auto");
        if role == "ignore" || script.is_some_and(|s| s.items.iter().any(|e| e.prop == Some(i))) {
            continue;
        }
        let b = &c.timeline.body;
        if role != "obstacle"
            && b.plan != crate::body::Plan::Quadruped
            && b.pelvis.is_some()
            && b.legs.iter().any(Option::is_some)
        {
            let seat = &specs[i]["seat"];
            let preserved_hands = if specs[i]["preserve_hands"] != J::Null {
                parse_preserve_hands(&specs[i]["preserve_hands"])?
            } else {
                global_preserve
            };
            let mut tr = Track {
                profile: Profile::new(c.model, b),
                fps,
                preserved_hands,
                ..Default::default()
            };
            if *seat != J::Null {
                let label = seat["on"].s()?;
                let Some(j) = cast.iter().position(|a| a.label == label) else {
                    return fail("seat.on must name a scene actor");
                };
                if j == i {
                    return fail("seat.on cannot name its own actor");
                }
                let point = if seat["point"] != J::Null {
                    seat["point"].numbers::<3>()?.into()
                } else {
                    let Some((lo, hi)) = bounds(&cast[j]) else {
                        return fail("seat.on has no geometry");
                    };
                    V((lo.0 + hi.0) * 0.5, hi.1, (lo.2 + hi.2) * 0.5)
                };
                let start = seat["from_s"].opt_f(0.)?;
                let end = seat["until_s"].opt_f(f64::INFINITY)?;
                let blend = seat["blend_s"].opt_f(0.8)?;
                if end <= start || start < 0. || blend <= 0. {
                    return fail("seat needs 0 <= from_s < until_s and blend_s > 0");
                }
                tr.seat = Some(Seat {
                    point,
                    start,
                    end,
                    blend: blend.min((end - start) * 0.5),
                });
            }
            for s in 0..2 {
                tr.protected[s] = tr.preserved_hands[s]
                    || (specs[i]["ik_targets"] != J::Null
                        && b.arms[s].as_ref().is_some_and(|a| {
                            c.timeline.post.iks.iter().any(|g| g.ids[2] == a.end)
                        }));
            }
            tracks[i] = Some(Box::new(tr));
            characters.push(i);
        } else if let Some((lo, hi)) = bounds(c) {
            obstacles.push((i, lo, hi));
        }
    }
    if characters.is_empty() {
        return Ok((tracks, J::Null));
    }
    let track_obstacles: Vec<Obstacle> = obstacles
        .iter()
        .map(|&(j, lo, hi)| Obstacle {
            label: cast[j].label.to_string(),
            lo,
            hi,
        })
        .collect();
    for &i in &characters {
        tracks[i].as_mut().unwrap().obstacles = track_obstacles.clone();
    }
    if characters.len() == 1 && obstacles.is_empty() {
        return Ok((tracks, J::Null));
    }
    let tops: std::collections::BTreeMap<usize, f64> =
        obstacles.iter().map(|&(j, _, hi)| (j, hi.1)).collect();
    let mut shells: Vec<Shell> = (0..n).map(|_| Shell::default()).collect();
    let mut hits = 0usize;
    let mut prev = vec![V::default(); n];
    let mut last_raw = prev.clone();
    let mut poses = vec![Sample::default(); n];
    let mut curr = vec![Frame::default(); n];
    let mut peak = 0f64;
    let mut last_velocity = vec![V::default(); n];
    let mut peak_reaction = 0f64;
    let mut linked = 0;
    // per (character, obstacle): how far a lying body's pelvis joint is under the top it lies on
    let mut sunk = std::collections::BTreeMap::<(usize, usize), (f64, f64)>::new();
    let frames = end.checked_add(1).ok_or("contact span too long")?;
    for &i in &characters {
        tracks[i]
            .as_mut()
            .unwrap()
            .frames
            .try_reserve_exact(frames)
            .map_err(|_| "character contact frame allocation failed")?;
    }
    for f in 0..=end {
        let t = f as f64 / fps;
        for &i in &characters {
            poses[i] = sample(
                &cast[i],
                t,
                &tracks[i].as_ref().unwrap().profile,
                &mut shells[i],
                characters.len() > 1,
            );
            if f == 0 {
                prev[i] = poses[i].pelvis;
                last_raw[i] = prev[i];
            }
            curr[i] = Frame::default();
            shells[i].pushes = [V::default(); 2];
            // Integrate the next authored step from the last accepted position.
            // Reapplying the whole rejected distance each tick swaps crossing actors.
            curr[i].offset = flat(prev[i] - last_raw[i]);
        }
        if let Some(s) = script {
            links(cast, s, &poses, &mut curr, t);
        }
        // Gauss-Seidel contacts. Always start sweeps at the last accepted position.
        for pass in 0..6 {
            let mut changed = false;
            for (k, &i) in characters.iter().enumerate() {
                let a = poses[i];
                for &(j, lo, hi) in &obstacles {
                    if (specs[i]["seat"]["on"].s().ok() == Some(cast[j].label)
                        && tracks[i]
                            .as_ref()
                            .and_then(|tr| tr.seat.as_ref())
                            .is_some_and(|s| t >= s.start - s.blend && t <= s.end + s.blend))
                        || hi.1 <= a.pelvis.1 - a.r
                        || lo.1 >= a.chest.1 + a.r
                    {
                        continue;
                    }
                    if specs[j]["contact_role"].s().ok() != Some("obstacle")
                        && lo.1 < a.pelvis.1
                        && hi.1 > a.chest.1
                        && lo.0 < prev[i].0
                        && hi.0 > prev[i].0
                        && lo.2 < prev[i].2
                        && hi.2 > prev[i].2
                    {
                        continue;
                    }
                    if a.rests_on(prev[i], lo, hi) {
                        let depth = hi.1 - a.pelvis.1;
                        if a.lies() && depth > sunk.get(&(i, j)).map_or(0., |s| s.0) {
                            sunk.insert((i, j), (depth, t));
                        }
                        continue;
                    }
                    let shift =
                        environment::push_out(a.pelvis + curr[i].offset, prev[i], a.r, lo, hi);
                    if shift.len() > 1e-8 {
                        curr[i].offset = curr[i].offset + shift;
                        changed = true;
                    }
                }
                for &j in &characters[..k] {
                    let b = poses[j];
                    let stacked =
                        a.pelvis.1 - a.r > b.chest.1 + b.r || b.pelvis.1 - b.r > a.chest.1 + a.r;
                    let mobile = |id: usize| flat(poses[id].pelvis - last_raw[id]).len() > 1e-6;
                    let axis = flat(prev[j] - prev[i]).unit();
                    let toward = |v: V| v.dot(axis).max(0.);
                    let (x, y) = if stacked {
                        (V::default(), V::default())
                    } else {
                        pair::separate(
                            a.pelvis + curr[i].offset,
                            b.pelvis + curr[j].offset,
                            prev[i],
                            prev[j],
                            a.radius(axis) + toward(a.chest - a.pelvis),
                            b.radius(axis) + toward(b.pelvis - b.chest),
                            mobile(i),
                            mobile(j),
                        )
                    };
                    if x.len() + y.len() > 1e-8 {
                        curr[i].offset = curr[i].offset + x;
                        curr[j].offset = curr[j].offset + y;
                        changed = true;
                    }
                    if pass < 3 {
                        let correction =
                            manifold::project(&mut shells, &mut curr, i, j, axis, pass == 0);
                        if correction.len() > 1e-7 {
                            let share = match (mobile(i), mobile(j)) {
                                (true, false) => 1.,
                                (false, true) => 0.,
                                _ => 0.5,
                            };
                            curr[i].offset = curr[i].offset + correction * share;
                            curr[j].offset = curr[j].offset - correction * (1. - share);
                            hits += 1;
                            changed = true;
                        }
                    }
                }
            }
            if !changed {
                break;
            }
        }
        if let Some(s) = script {
            links(cast, s, &poses, &mut curr, t);
        }
        for &i in &characters {
            let track = tracks[i].as_mut().unwrap();
            shells[i].finish(&mut curr[i], track.protected);
            let mut step = curr[i];
            if let Some(prior) = track.frames.last() {
                let mut blocked = (step.offset - prior.offset) * fps;
                // A planned stop can absorb contact before projection. Feed its
                // measured braking into the same damped balance response.
                let v = flat(poses[i].pelvis - last_raw[i]) * fps;
                if v.len() < last_velocity[i].len()
                    && characters.iter().any(|&j| {
                        j != i
                            && (poses[i].pelvis - poses[j].pelvis).len()
                                < 2. * (poses[i].r + poses[j].r)
                    })
                {
                    let slowing = (last_velocity[i].len() - v.len()).max(0.);
                    blocked = blocked - last_velocity[i].unit() * slowing;
                }
                last_velocity[i] = v;
                let decay = (-12. / fps).exp();
                step.impulse = prior.impulse * decay + blocked * (1. - decay);
            }
            // A planted reciprocal hand absorbs braking; avoid moving the
            // contact surface again after computing its partner's target.
            let planted = step
                .orientation
                .iter()
                .enumerate()
                .filter_map(|(s, g)| g.and(step.goals[s]).map(|(_, w)| w))
                .fold(0., f64::max);
            step.impulse = step.impulse * (1. - planted);
            peak_reaction = peak_reaction.max(step.impulse.len());
            peak = peak.max(step.offset.len());
            if step.goals.iter().any(Option::is_some) {
                linked += 1;
            }
            last_raw[i] = poses[i].pelvis;
            prev[i] = last_raw[i] + step.offset;
            track.frames.push(step);
        }
    }
    for ((i, j), (depth, t)) in sunk {
        crate::system::input_warning(format!(
            "actor '{}' lies inside '{}': its pelvis joint is {depth:.2} m below the top (y {:.2}) at {t:.2} s; character_contacts does not lift a lying body, so raise its position or clip",
            cast[i].label, cast[j].label, tops[&j]
        ));
    }
    Ok((
        tracks,
        obj([
            ("body_projections", num(hits)),
            ("max_shift_m", J::Num(crate::motion_diff::round4(peak))),
            ("linked_actor_frames", num(linked)),
            (
                "peak_response_mps",
                J::Num(crate::motion_diff::round4(peak_reaction)),
            ),
        ]),
    ))
}

/// Audit `take` approach and withdrawal against obstacle top faces after props and grips are baked.
/// Records residual penetration in `acting["contacts"]` and emits an `adjusted` diagnostic when
/// an obstacle clearance constraint cannot be satisfied (e.g. arm reach or joint-limit exhaustion).
pub(crate) fn audit_hand_obstacles(
    cast: &[CastRef],
    script: &Script,
    fps: f64,
    start: usize,
    end: usize,
    acting: &mut J,
) {
    let mut global_max = 0f64;
    let mut checked = false;
    for e in &script.items {
        if e.verb != Verb::Take {
            continue;
        }
        let Some(prop_idx) = e.prop else { continue };
        let c = &cast[e.who];
        let Some(track) = c.timeline.post.contact.as_ref() else {
            continue;
        };
        if track.obstacles.is_empty() {
            continue;
        }
        let side = usize::from(e.spec["side"].s().ok() != Some("L"));
        let Some(chain) = c.timeline.body.arms[side].as_ref().and_then(|a| a.chain()) else {
            continue;
        };
        let Some(pick) = track
            .pickups
            .iter()
            .find(|p| p.side == side && (p.at - e.main_end).abs() < 1e-6)
        else {
            continue;
        };
        let dur = (pick.at - pick.start).max(f64::EPSILON);
        let t0 = pick.start.max(0.);
        let t1 = (pick.end + dur).min(end as f64 / fps);
        let f0 = ((t0 * fps).floor().max(0.) as usize).max(start);
        let f1 = ((t1 * fps).ceil() as usize).min(end);
        if f0 > f1 {
            continue;
        }
        checked = true;
        let prop = &cast[prop_idx];
        let prop_rest = prop.model.world(&prop.model.rest);
        let prop_pts: Vec<V> = prop
            .model
            .meshes
            .iter()
            .flat_map(|m| m.skin(&prop_rest))
            .collect();
        let (prop_lo, prop_hi) = if prop_pts.is_empty() {
            (V::default(), V::default())
        } else {
            let mut lo = [f64::INFINITY; 3];
            let mut hi = [f64::NEG_INFINITY; 3];
            for p in &prop_pts {
                for k in 0..3 {
                    lo[k] = lo[k].min(p.a()[k]);
                    hi[k] = hi[k].max(p.a()[k]);
                }
            }
            (V::from(lo), V::from(hi))
        };
        let prop_corners: [V; 8] = [
            V(prop_lo.0, prop_lo.1, prop_lo.2),
            V(prop_hi.0, prop_lo.1, prop_lo.2),
            V(prop_lo.0, prop_hi.1, prop_lo.2),
            V(prop_hi.0, prop_hi.1, prop_lo.2),
            V(prop_lo.0, prop_lo.1, prop_hi.2),
            V(prop_hi.0, prop_lo.1, prop_hi.2),
            V(prop_lo.0, prop_hi.1, prop_hi.2),
            V(prop_hi.0, prop_hi.1, prop_hi.2),
        ];
        let from_above = pick.support_y.is_some();
        let mut item_max = 0f64;
        let mut worst_frame = f0;
        let mut worst_obs = 0usize;
        for f in f0..=f1 {
            let t = f as f64 / fps;
            let (w, place) = c.timeline.at(c.model, t);
            let mut pts =
                track.hand_obstacle_samples(c.model, &c.timeline.body, &w, place, side, Some(pick));
            if t >= pick.at && !prop_pts.is_empty() {
                let (_, p_place) = prop.timeline.at(prop.model, t);
                for &corner in &prop_corners {
                    pts.push((p_place.pt(corner), 0.));
                }
            }
            let (pen, hit) = environment::max_surface_lift(&pts, &track.obstacles, from_above);
            if pen > item_max {
                item_max = pen;
                worst_frame = f;
                if let Some(idx) = hit {
                    worst_obs = idx;
                }
            }
        }
        let _ = chain;
        global_max = global_max.max(item_max);
        if item_max > 0.002 {
            crate::system::adjusted(
                &format!("script.{}.prop", e.k),
                st(prop.label),
                obj([
                    ("obstacle", st(&track.obstacles[worst_obs].label)),
                    ("frame", num(worst_frame)),
                    (
                        "penetration_m",
                        J::Num(crate::motion_diff::round4(item_max)),
                    ),
                ]),
                "obstacle_clearance_unmet",
            );
        }
    }
    if checked && matches!(acting["contacts"], J::Obj(_)) {
        acting["contacts"]["max_hand_obstacle_penetration_m"] =
            J::Num(crate::motion_diff::round4(global_max));
    }
}

/// Measure per-hand wrist displacement and rotation caused by `character_contacts` and identify
/// the exact solver stage(s) responsible at the peak frame.
pub(crate) fn audit_wrist_adjustments(
    cast: &[CastRef],
    explicit_contacts: bool,
    fps: f64,
    start: usize,
    end: usize,
    acting: &mut J,
) {
    let mut rows = Vec::new();
    for c in cast {
        let Some(track) = c.timeline.post.contact.as_ref() else {
            continue;
        };
        for side in 0..2 {
            let Some(chain) = c.timeline.body.arms[side].as_ref().and_then(|a| a.chain()) else {
                continue;
            };
            let h = chain[2];
            let mut max_pos = 0f64;
            let mut max_rot = 0f64;
            let mut peak_score = 0f64;
            let mut peak_frame = start;
            for f in start..=end {
                let t = f as f64 / fps;
                let (w0, p0) = c.timeline.at_without_contact(c.model, t);
                let (w1, p1) = c.timeline.at(c.model, t);
                let d0 = p0.mul(w0[h]).decomp();
                let d1 = p1.mul(w1[h]).decomp();
                let pos_diff = (d1.t - d0.t).len();
                let rot_deg = 2. * d0.q.dot(d1.q).abs().clamp(0., 1.).acos().to_degrees();
                max_pos = max_pos.max(pos_diff);
                max_rot = max_rot.max(rot_deg);
                let score = pos_diff + rot_deg.to_radians() * 0.1;
                if score > peak_score {
                    peak_score = score;
                    peak_frame = f;
                }
            }
            if max_pos > 1e-4 || max_rot > 0.05 {
                let t_peak = peak_frame as f64 / fps;
                let (base_pose, base_place, qt) = c.timeline.base_pose_at(c.model, t_peak);
                let reasons = track.diagnose_wrist_reasons(
                    c.model,
                    &c.timeline.body,
                    &base_pose,
                    base_place,
                    qt,
                    side,
                    h,
                );
                rows.push(obj([
                    ("actor", st(c.label)),
                    ("side", st(if side == 0 { "L" } else { "R" })),
                    ("max_pos_m", J::Num(crate::motion_diff::round4(max_pos))),
                    ("max_rot_deg", J::Num(crate::motion_diff::round2(max_rot))),
                    ("peak_frame", num(peak_frame)),
                    ("reasons", arr(reasons.into_iter().map(st))),
                ]));
            }
        }
    }
    if acting["contacts"] == J::Null && (explicit_contacts || !rows.is_empty()) {
        acting["contacts"] = obj([
            ("body_projections", num(0)),
            ("max_shift_m", J::Num(0.)),
            ("linked_actor_frames", num(0)),
            ("peak_response_mps", J::Num(0.)),
        ]);
    }
    if (!rows.is_empty() || explicit_contacts) && matches!(acting["contacts"], J::Obj(_)) {
        acting["contacts"]["wrist_adjustments"] = arr(rows);
    }
}

fn mesh_node_names(m: &Model) -> Vec<J> {
    let mut seen = std::collections::BTreeSet::new();
    let mut out = Vec::new();
    for k in 0..m.meshes.len() {
        let name = crate::mesh_bvh::mesh_display_name(m, k);
        if !name.is_empty() && seen.insert(name.clone()) {
            out.push(st(&name));
            if out.len() >= 16 {
                break;
            }
        }
    }
    out
}

/// Summarize which actors, obstacles, pairs, and nodes `character_contacts` checked vs skipped.
pub(crate) fn build_contact_scope(
    j: &J,
    cast: &[CastRef],
    specs: &[&J],
    script: Option<&Script>,
    contacts_ran: bool,
) -> Option<J> {
    let relevant = j["character_contacts"] != J::Null
        || contacts_ran
        || specs.iter().any(|s| {
            s["contact_role"] != J::Null || s["preserve_hands"] != J::Null || s["seat"] != J::Null
        });
    if !relevant {
        return None;
    }
    let mut checked_characters: Vec<&str> = Vec::new();
    let mut checked_obstacles: Vec<&str> = Vec::new();
    let mut take_props: Vec<&str> = Vec::new();
    let mut other_props: Vec<(usize, &str)> = Vec::new();
    let mut unchecked = Vec::new();
    let mut preserved_hands = Vec::new();
    for (i, c) in cast.iter().enumerate() {
        let nodes = mesh_node_names(c.model);
        if !contacts_ran {
            let mut row = obj([
                ("actor", st(c.label)),
                ("reason", st("character_contacts=false")),
            ]);
            if c.model.meshes.len() > 1 && !nodes.is_empty() {
                row["nodes"] = arr(nodes);
            }
            unchecked.push(row);
            continue;
        }
        let role = specs[i]["contact_role"].s().unwrap_or("auto");
        if role == "ignore" {
            let mut row = obj([
                ("actor", st(c.label)),
                ("reason", st("contact_role=ignore")),
            ]);
            if !nodes.is_empty() {
                row["nodes"] = arr(nodes);
            }
            unchecked.push(row);
            continue;
        }
        if let Some(s) = script
            && s.items.iter().any(|e| e.prop == Some(i))
        {
            if s.items
                .iter()
                .any(|e| e.prop == Some(i) && e.verb == Verb::Take)
            {
                take_props.push(c.label);
            } else {
                other_props.push((i, c.label));
            }
            continue;
        }
        if let Some(track) = c.timeline.post.contact.as_ref() {
            checked_characters.push(c.label);
            let sides: Vec<J> = ["L", "R"]
                .into_iter()
                .enumerate()
                .filter_map(|(s, name)| track.protected[s].then(|| st(name)))
                .collect();
            if !sides.is_empty() {
                let reason = if track.preserved_hands.iter().any(|&v| v) {
                    "preserve_hands"
                } else {
                    "ik_targets"
                };
                preserved_hands.push(obj([
                    ("actor", st(c.label)),
                    ("sides", arr(sides)),
                    ("reason", st(reason)),
                ]));
            }
        } else if bounds(c).is_some() {
            checked_obstacles.push(c.label);
        } else {
            unchecked.push(obj([("actor", st(c.label)), ("reason", st("no_geometry"))]));
        }
    }
    if contacts_ran {
        for &(i, label) in &other_props {
            let nodes = mesh_node_names(cast[i].model);
            let mut row = obj([
                ("actor", st(label)),
                ("reason", st("script_prop_not_obstacle")),
            ]);
            if !nodes.is_empty() {
                row["nodes"] = arr(nodes);
            }
            unchecked.push(row);
        }
        if checked_obstacles.is_empty() {
            for label in &take_props {
                unchecked.push(obj([
                    ("actor", st(label)),
                    ("reason", st("script_prop_without_obstacles")),
                ]));
            }
        }
    }
    let mut checked_pairs = Vec::new();
    if contacts_ran {
        for a in 0..checked_characters.len() {
            for b in (a + 1)..checked_characters.len() {
                checked_pairs.push(arr([st(checked_characters[a]), st(checked_characters[b])]));
            }
        }
        for &ch in &checked_characters {
            for &obs in &checked_obstacles {
                checked_pairs.push(arr([st(ch), st(obs)]));
            }
        }
        if !checked_obstacles.is_empty() {
            for &pr in &take_props {
                for &obs in &checked_obstacles {
                    checked_pairs.push(arr([st(pr), st(obs)]));
                }
            }
        }
    }
    let status = if !contacts_ran {
        "disabled"
    } else if !unchecked.is_empty() || !preserved_hands.is_empty() || checked_pairs.is_empty() {
        "partial"
    } else {
        "active"
    };
    let mut out = obj([
        ("character_contacts", J::Bool(contacts_ran)),
        ("status", st(status)),
        (
            "checked_characters",
            arr(checked_characters.into_iter().map(st)),
        ),
        (
            "checked_obstacles",
            arr(checked_obstacles.into_iter().map(st)),
        ),
        ("checked_pairs", arr(checked_pairs)),
        ("unchecked", arr(unchecked)),
    ]);
    if !preserved_hands.is_empty() {
        out["preserved_hands"] = arr(preserved_hands);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blend_elbow_pole_stays_unit_and_smooth_even_when_opposite() {
        let ray = V(0., -0.5, 0.2);
        let source = V(-1., 0., 0.);
        let target = V(1., 0., 0.);
        let mut prev = blend_elbow_pole(source, target, ray, 0.);
        assert!((prev.len() - 1.).abs() < 1e-9);
        for step in 1..=10 {
            let u = step as f64 / 10.;
            let cur = blend_elbow_pole(source, target, ray, u);
            assert!((cur.len() - 1.).abs() < 1e-9, "u={u}: len={}", cur.len());
            assert!(
                (cur - prev).len() < 0.4,
                "u={u}: discontinuous step {:?} -> {:?}",
                prev,
                cur
            );
            prev = cur;
        }
        let end = blend_elbow_pole(source, target, ray, 1.);
        assert!((end - elbow::lateral(target, ray.unit()).unit()).len() < 1e-9);
    }

    #[test]
    fn take_release_elbow_moves_smoothly_across_termination_boundary() {
        use crate::body::{Body, Limb, Plan, Src};
        let nodes: [(&str, Option<usize>, [f64; 3]); 7] = [
            ("pelvis", None, [0., 1.0, 0.]),
            ("chest", Some(0), [0., 1.4, 0.]),
            ("thigh.L", Some(0), [0.1, 0.9, 0.]),
            ("thigh.R", Some(0), [-0.1, 0.9, 0.]),
            ("upper.R", Some(1), [-0.2, 1.4, 0.]),
            ("fore.R", Some(4), [-0.25, 1.12, 0.05]),
            ("hand.R", Some(5), [-0.25, 0.88, 0.08]),
        ];
        let at = |i: usize| V::from(nodes[i].2);
        let m = Model {
            deps: vec![],
            doc: J::Null,
            bin: vec![],
            names: nodes.iter().map(|n| n.0.to_string()).collect(),
            parent: nodes.iter().map(|n| n.1).collect(),
            order: (0..nodes.len()).collect(),
            rest: (0..nodes.len())
                .map(|i| Tr {
                    t: at(i) - nodes[i].1.map_or(V::default(), at),
                    ..Default::default()
                })
                .collect(),
            meshes: vec![],
        };
        let limb = |upper, lower, end| {
            Some(Limb {
                girdle: None,
                upper: Some(upper),
                lower,
                end,
                toe: None,
                src: Src::Names,
            })
        };
        let body = Body {
            plan: Plan::Biped,
            pelvis: Some(0),
            chest: Some(1),
            arms: [None, limb(4, Some(5), 6)],
            legs: [limb(2, None, 2), limb(3, None, 3)],
            frame: crate::body::Frame {
                front: V(0., 0., 1.),
                right: V(-1., 0., 0.),
                up: V::Y,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut profile = Profile::new(&m, &body);
        profile.palm[1] = profile::Palm {
            along: V(0., -1., 0.),
            inward: V(1., 0., 0.),
            thickness: 0.015,
            length: 0.08,
            cross: 0.,
        };
        for hold_s in [0.18, 0.38] {
            let pick = Pickup {
                side: 1,
                start: 1.0,
                at: 2.06,
                end: 2.06 + hold_s,
                delta: V(0.15, 0.12, 0.25),
                orientation: Some(crate::kinematics::axis(V(1., 0., 0.), -40.)),
                overhead: false,
                low: false,
                flat_card: true,
                late_curl: false,
                target: V(-0.1, 1.0, 0.33),
                two: false,
                clearance: V(0., 0.08, 0.),
                pad: V(0., -0.05, 0.),
                support_y: Some(0.68),
                prop_half_y: 0.0045,
            };
            let track = Track {
                fps: 24.,
                pickups: vec![pick],
                profile: profile.clone(),
                ..Default::default()
            };
            let release_end = 2.06 + hold_s + 1.06;
            let f_start = ((release_end - 0.5) * 24.).floor() as usize;
            let f_end = ((release_end + 0.3) * 24.).ceil() as usize;
            let mut prev_elbow: Option<V> = None;
            let mut max_step = 0f64;
            for f in f_start..=f_end {
                let mut pose = m.rest.clone();
                track.apply(&m, &body, &mut pose, Tr::default().mat(), f as f64 / 24.);
                let elbow = m.world(&pose)[5].1;
                if let Some(prev) = prev_elbow {
                    max_step = max_step.max((elbow - prev).len());
                }
                prev_elbow = Some(elbow);
            }
            assert!(
                max_step < 0.04,
                "hold_s={hold_s}: elbow jumped {max_step:.4} m in one frame across take release"
            );
        }
    }
}
