//! Props in hand and in flight (w3g 2.6). A prop (any actor named by an item's `prop`) rides the hand
//! that takes or holds it, leaves it at a throw's release on the 6-DOF solver (free_6dof, plate or box
//! aero, gravity -Y 9.80665 m/s²), then sticks to the receiver's skeleton or falls to `floor_y`.
//! An anchor is a rigid world motion applied to the prop's own placement, sampled per frame at actor
//! seconds f/fps and interpolated.

#[path = "handling_family.rs"]
mod family;
use super::{CastRef, Item, Script, Verb};
use crate::{
    R,
    dynamics::solver6dof::{self, Trajectory6Dof},
    ext::WorldTransformFn,
    fail,
    gate::round1,
    json::*,
    math::*,
    model::World,
    motion_diff::{round2, round4},
};
use family::Family;
use std::{collections::BTreeSet, f64::consts::PI, sync::Arc};

const G: f64 = 9.80665;
/// Hand length per forearm length (Winter, Biomechanics and Motor Control of Human Movement:
/// hand 0.108 H, forearm 0.146 H).
const HAND_PER_FOREARM: f64 = 0.74;
/// Palm point: this fraction of the hand length past the wrist, along forearm -> hand.
const PALM_AT: f64 = 0.4;
/// Plate mass per area (kg/m², 80 g/m² paper) and box density (kg/m³).
const PLATE_KG_M2: f64 = 0.08;
const BOX_KG_M3: f64 = 400.;
/// A prop is a plate when its smallest extent is below this fraction of its largest.
const PLATE_RATIO: f64 = 0.05;
const FLIGHT_MAX_S: f64 = 5.;
/// Central-difference half step (s) of the release velocity.
const DIFF_S: f64 = 1. / 240.;
/// Contact radius = half the prop's largest extent + this fraction of the receiver's height.
const CONTACT_PER_H: f64 = 0.08;
/// Speed kept when a prop bounces off the receiver (`then: "fall"`).
const FALL_KEEP: f64 = 0.3;
/// Throw `effort` when the item has none (verb table e0).
const THROW_EFFORT: f64 = 0.6;

/// First-guess flight time (s) of a throw over `dxz_m` horizontal metres: horizontal launch speed
/// 4 + 8·effort m/s.
pub fn flight_time(dxz_m: f64, effort: f64) -> f64 {
    dxz_m / (4. + 8. * effort)
}

/// A hand (or the fallback bone of a rig without arms).
#[derive(Clone, Copy)]
struct Hand {
    bone: usize,
    fore: Option<usize>,
}

/// What carries the prop from a time on.
enum Seg {
    Own,
    Hand { actor: usize, hand: Hand, rel: Tr },
    Stuck { actor: usize, bone: usize, rel: Tr },
    Flight { path: Trajectory6Dof, rel: Tr },
    Rest(Tr),
}

/// What an item does with its prop.
#[derive(Clone, Copy)]
enum Act {
    Grab,
    Give,
    Throw,
}

enum Launch {
    Aim,
    Hand,
}

enum Then {
    Stick,
    Fall,
}

enum Target {
    Actor(usize, Option<usize>),
    Point(V),
}

/// Mass, inertia and aero of the flying prop; body axes x = longest extent a, y = smallest c,
/// z = middle b (the solver's forward is -z, so a plate's span is a and its chord b).
struct Body6 {
    mass: f64,
    inertia: [f64; 3],
    aero: J,
    /// Body axes in the prop's model space.
    q_pm: Q,
    /// Half extents along body x, y, z.
    half: [f64; 3],
    shape: &'static str,
}

/// State at the start of a free flight (actor seconds, world).
struct State {
    t0: f64,
    pos: V,
    vel: V,
    q: Q,
    omega: V,
}

fn compose(a: Tr, b: Tr) -> Tr {
    Tr {
        t: a.t + a.q.rot(b.t),
        q: (a.q * b.q).unit(),
        ..Tr::default()
    }
}

fn inv(a: Tr) -> Tr {
    let q = a.q.inv();
    Tr {
        t: -q.rot(a.t),
        q,
        ..Tr::default()
    }
}

fn rigid(m: M) -> Tr {
    let d = m.decomp();
    Tr {
        t: d.t,
        q: d.q,
        ..Tr::default()
    }
}

/// `rot_deg` [x,y,z] (R = Rz·Ry·Rx) of a rotation: the inverse of `Q::from_euler_zyx_deg`.
fn euler_zyx_deg(q: Q) -> V {
    let (x, y, z) = (q.rot(V(1., 0., 0.)), q.rot(V::Y), q.rot(V(0., 0., 1.)));
    let ry = (-x.2).clamp(-1., 1.).asin().to_degrees();
    if x.2.abs() < 1. - 1e-12 {
        V(y.2.atan2(z.2).to_degrees(), ry, x.1.atan2(x.0).to_degrees())
    } else {
        // gimbal lock: X and Z turn about one axis, all of it goes on Z
        V(0., ry, (-y.0).atan2(y.1).to_degrees())
    }
}

/// World angular velocity (rad/s) that turns `a` into `b` in `dt` s.
fn omega(a: Q, b: Q, dt: f64) -> V {
    let d = (b * a.inv()).unit();
    let (v, w) = if d.1 < 0. { (-d.0, -d.1) } else { (d.0, d.1) };
    let s = v.len();
    if s < 1e-15 {
        return V::default();
    }
    v * (2. * s.atan2(w) / s / dt)
}

fn seg_dist(x: V, a: V, b: V) -> f64 {
    let ab = b - a;
    let l2 = ab.dot(ab);
    let u = if l2 > 1e-18 {
        ((x - a).dot(ab) / l2).clamp(0., 1.)
    } else {
        0.
    };
    (x - (a + ab * u)).len()
}

/// Lowest world y of a box with half extents `half` along body x, y, z, centred at height `cy`.
fn lowest(q: Q, cy: f64, half: [f64; 3]) -> f64 {
    let axes = [V(1., 0., 0.), V::Y, V(0., 0., 1.)];
    cy - axes
        .into_iter()
        .zip(half)
        .map(|(ax, h)| q.rot(ax).1.abs() * h)
        .sum::<f64>()
}

/// Mass, inertia and the built-in aero block from world extents `ext` (model axes x, y, z).
/// Plate: wing_area ab, AR a/b, cl_alpha 2π·AR/(2 + sqrt(AR² + 4)), stall 15°, k_ind 1/(0.9π·AR),
/// cd0 0.8 (time-mean drag of a tumbling plate), cm_alpha -0.25·b·cl_alpha (centre of pressure ahead
/// of the centre: flutter). Box: cd0 1.05 on the mean face area, no lift.
fn physical(ext: [f64; 3], mass_kg: Option<f64>) -> Body6 {
    let mut ord = [0usize, 1, 2];
    ord.sort_by(|&i, &k| ext[k].total_cmp(&ext[i]));
    // shortcut: extents below 1 mm count as 1 mm so a flat or empty mesh keeps a positive inertia
    let [a, b, c] = ord.map(|i| ext[i].max(1e-3));
    let axis = |i: usize| {
        let mut v = [0.; 3];
        v[i] = 1.;
        V::from(v)
    };
    let (bx, by) = (axis(ord[0]), axis(ord[2]));
    let plate = c < PLATE_RATIO * a;
    let mass = mass_kg.unwrap_or(if plate {
        PLATE_KG_M2 * a * b
    } else {
        BOX_KG_M3 * a * b * c
    });
    let aero = if plate {
        let ar = a / b;
        let cla = 2. * PI * ar / (2. + (ar * ar + 4.).sqrt());
        obj([
            ("wing_area", J::Num(a * b)),
            ("cl0", J::Num(0.)),
            ("cl_alpha", J::Num(cla)),
            ("stall_deg", J::Num(15.)),
            ("k_ind", J::Num(1. / (0.9 * PI * ar))),
            ("cd0", J::Num(0.8)),
            ("cm_alpha", J::Num(-0.25 * b * cla)),
            ("cy_beta", J::Num(0.)),
        ])
    } else {
        obj([
            ("wing_area", J::Num((a * b + b * c + c * a) / 3.)),
            ("cl0", J::Num(0.)),
            ("cl_alpha", J::Num(0.)),
            ("k_ind", J::Num(0.)),
            ("cd0", J::Num(1.05)),
            ("cm_alpha", J::Num(0.)),
            ("cy_beta", J::Num(0.)),
        ])
    };
    Body6 {
        mass,
        inertia: [
            mass * (b * b + c * c) / 12.,
            mass * (a * a + b * b) / 12.,
            mass * (a * a + c * c) / 12.,
        ],
        aero,
        q_pm: M([bx, by, bx.cross(by)], V::default()).decomp().q,
        half: [a / 2., c / 2., b / 2.],
        shape: if plate { "plate" } else { "box" },
    }
}

/// The flying body of a throw item: `physical(ext)` with the item's `mass_kg` and `aero`.
fn body_of(e: &J, id: &str, ext: [f64; 3]) -> R<Body6> {
    let field = |key: &str| format!("script item {id}.{key}");
    let mass = match &e["mass_kg"] {
        J::Null => None,
        v => Some(v.f().map_err(|x| format!("{}: {x}", field("mass_kg")))?),
    };
    let mut body = physical(ext, mass);
    match &e["aero"] {
        J::Null | J::Bool(true) => {}
        J::Bool(false) => body.aero = obj([("enabled", J::Bool(false))]),
        v @ J::Obj(_) => body.aero = v.clone(),
        v => {
            return fail(&format!(
                "{}: expected false or an aero object, got {}",
                field("aero"),
                v.got()
            ));
        }
    }
    Ok(body)
}

/// Rest bounds (lo, hi) of a model, model space.
fn rest_bounds(m: &crate::model::Model) -> (V, V) {
    let rest = m.world(&m.rest);
    let pts: Vec<Vec<V>> = m.meshes.iter().map(|mesh| mesh.skin(&rest)).collect();
    crate::model::bounds(&pts).unwrap_or_default()
}

/// Closest distance (m) of a solved path to `p`.
fn miss_of(path: &Trajectory6Dof, p: V) -> f64 {
    path.samples
        .windows(2)
        .map(|w| seg_dist(p, w[0].1.t, w[1].1.t))
        .fold((path.samples[0].1.t - p).len(), f64::min)
}

/// An aimed throw whose path passes farther than its contact `radius` from the target: reported once
/// per item with the closest approach reached and the launch speed used.
fn report_short(k: usize, to: &J, miss: f64, radius: f64, launch: V) {
    if miss > radius {
        crate::system::adjusted(
            &format!("script.{k}.to"),
            to.clone(),
            obj([
                ("miss_m", J::Num(round2(miss))),
                ("launch_mps", J::Num(round2(launch.len()))),
            ]),
            "target_not_reached",
        );
    }
}

/// Vacuum launch velocity from `from` that reaches `to` after `tf` s.
fn vacuum_launch(from: V, to: V, tf: f64) -> V {
    (to - from + V(0., 0.5 * G * tf * tf, 0.)) * (1. / tf)
}

/// The launch velocity a throw's swing delivers from the planned release point (w3g 2.6): for a
/// `launch: aim` prop the run's body and aim toward the planned target, else the vacuum arc. A dry
/// run also flies the aimed launch, so the plan carries the run's solver error or
/// target_not_reached row. `prop` / `receiver` are (model, placement); `tf` the planned flight time.
#[allow(clippy::too_many_arguments)]
pub(super) fn plan_throw(
    e: &J,
    k: usize,
    id: &str,
    prop: Option<(&crate::model::Model, M)>,
    receiver: Option<(&crate::model::Model, M)>,
    release: V,
    target: V,
    tf: f64,
    fps: f64,
    dry: bool,
) -> R<V> {
    let tf = tf.max(1. / fps);
    let Some(prop) = prop.filter(|_| matches!(e["launch"].s(), Err(_) | Ok("aim"))) else {
        return Ok(vacuum_launch(release, target, tf));
    };
    let (lo, hi) = rest_bounds(prop.0);
    let s = prop.1.decomp().s;
    let ext = [
        (hi.0 - lo.0) * s.0.abs(),
        (hi.1 - lo.1) * s.1.abs(),
        (hi.2 - lo.2) * s.2.abs(),
    ];
    let body = body_of(e, id, ext)?;
    let state = State {
        t0: 0.,
        pos: release,
        vel: V::default(),
        q: (rigid(prop.1).q * body.q_pm).unit(),
        omega: V::default(),
    };
    let err = |x: Box<dyn std::error::Error + Send + Sync>| format!("script item {id} flight: {x}");
    let vel = aim(&state, &body, target, tf, fps).map_err(err)?;
    if dry {
        let flight_max = e["flight_max_s"].opt_f(FLIGHT_MAX_S)?;
        let path = fly(&State { vel, ..state }, &body, flight_max, fps).map_err(err)?;
        let radius = body.half[0]
            + receiver.map_or(0., |(m, place)| {
                let (lo, hi) = rest_bounds(m);
                CONTACT_PER_H * (hi.1 - lo.1) * place.decomp().s.1.abs()
            });
        report_short(k, &e["to"], miss_of(&path, target), radius, vel);
    }
    Ok(vel)
}

/// One free_6dof solve from `s` for `dur` s; `sample(t)` takes actor seconds.
fn fly(s: &State, b: &Body6, dur: f64, fps: f64) -> R<Trajectory6Dof> {
    let spec = obj([
        ("kind", st("free_6dof")),
        ("t0", J::Num(s.t0)),
        ("duration_s", J::Num(dur)),
        ("gravity", nums([0., -G, 0.])),
        ("pos", nums(s.pos.a())),
        ("vel", nums(s.vel.a())),
        ("rot_deg", nums(euler_zyx_deg(s.q).a())),
        // the solver integrates body-frame rates
        (
            "omega_deg_s",
            nums((s.q.inv().rot(s.omega) * (180. / PI)).a()),
        ),
        ("mass", J::Num(b.mass)),
        ("inertia", nums(b.inertia)),
        ("aero", b.aero.clone()),
    ]);
    solver6dof::solve(&spec, fps, dur)
}

/// Launch velocity toward `p_t` after `tf` s: the vacuum ballistic guess, then corrections through the
/// solve with the vacuum sensitivity ∂p/∂v = tf while each cuts the miss at tf by a tenth or more (at
/// most AIM_SOLVES solves; under drag a light, broad prop may not get there at any speed). Returns the
/// solved launch with the smallest miss.
fn aim(s: &State, b: &Body6, p_t: V, tf: f64, fps: f64) -> R<V> {
    const AIM_SOLVES: usize = 8;
    let mut v = vacuum_launch(s.pos, p_t, tf);
    let mut best = (f64::INFINITY, v);
    for _ in 0..AIM_SOLVES {
        let path = fly(&State { vel: v, ..*s }, b, tf, fps)?;
        let err = p_t - path.sample(s.t0 + tf).t;
        let stalled = err.len() > 0.9 * best.0;
        if err.len() < best.0 {
            best = (err.len(), v);
        }
        if stalled {
            break;
        }
        v = v + err * (1. / tf);
    }
    Ok(best.1)
}

/// World velocity and angular velocity of a solved path at actor time `t`.
fn rates(path: &Trajectory6Dof, t: f64) -> (V, V) {
    let h = crate::physics::DT;
    let (a, b) = (path.sample(t - h), path.sample(t + h));
    ((b.t - a.t) * (0.5 / h), omega(a.q, b.q, 2. * h))
}

/// First solver sample where the prop box is at or below `floor_y` after being above it or while
/// moving down (a bounce off a low bone can start below the floor): (actor time, body pose lifted
/// onto the floor).
fn floor_hit(path: &Trajectory6Dof, half: [f64; 3], floor_y: f64) -> Option<(f64, Tr)> {
    let (mut above, mut prev_y) = (false, f64::NEG_INFINITY);
    for &(tau, tr) in &path.samples {
        let low = lowest(tr.q, tr.t.1, half);
        if low > floor_y {
            above = true;
        } else if above || tr.t.1 < prev_y {
            return Some((
                path.t0 + tau,
                Tr {
                    t: tr.t + V(0., floor_y - low, 0.),
                    q: tr.q,
                    ..Tr::default()
                },
            ));
        }
        prev_y = tr.t.1;
    }
    None
}

fn hand_of(c: &CastRef, side: &str) -> Hand {
    let body = &c.timeline.body;
    let sides = if side == "L" { ["L", "R"] } else { ["R", "L"] };
    sides
        .iter()
        .find_map(|s| {
            body.role(&format!("hand.{s}")).map(|bone| Hand {
                bone,
                fore: body.role(&format!("forearm.{s}")),
            })
        })
        // no arm chain: the prop rides the chest, else the pelvis, else the top node
        .unwrap_or_else(|| Hand {
            bone: body.chest.or(body.pelvis).unwrap_or(c.model.order[0]),
            fore: None,
        })
}

fn palm(w: &World, place: M, h: Hand) -> V {
    let wrist = place.pt(w[h.bone].1);
    h.fore.map_or(wrist, |f| {
        wrist + (wrist - place.pt(w[f].1)) * (PALM_AT * HAND_PER_FOREARM)
    })
}

fn bone_frame(c: &CastRef, bone: usize, t: f64) -> Tr {
    let (w, place) = c.timeline.at(c.model, t);
    rigid(place.mul(w[bone]))
}

fn field(e: &Item, key: &str) -> String {
    format!("script item {}.{key}", e.id)
}

fn side(e: &Item) -> &str {
    e.spec["side"].s().unwrap_or("R")
}

fn target(e: &Item, cast: &[CastRef]) -> R<Target> {
    let f = field(e, "to");
    match &e.spec["to"] {
        J::Str(s) => {
            let (label, bone) = s
                .split_once(':')
                .map_or((s.as_str(), None), |(l, b)| (l, Some(b)));
            let Some(k) = cast.iter().position(|c| c.label == label) else {
                return fail(&format!("{f}: no actor '{label}'"));
            };
            let c = &cast[k];
            let bone = bone
                .map(|b| c.timeline.body.bone(c.model, b, &f))
                .transpose()?;
            Ok(Target::Actor(k, bone))
        }
        v @ J::Arr(_) => Ok(Target::Point(V::from(
            v.numbers::<3>().map_err(|e| format!("{f}: {e}"))?,
        ))),
        v => fail(&format!(
            "{f}: expected an actor label, \"label:bone\" or [x,y,z], got {}",
            v.got()
        )),
    }
}

/// World point a throw aims at: the bone, else the chest (pelvis, root) of an actor.
fn target_point(to: &Target, cast: &[CastRef], t: f64) -> V {
    match *to {
        Target::Point(p) => p,
        Target::Actor(k, bone) => {
            let c = &cast[k];
            let body = &c.timeline.body;
            let bone = bone
                .or(body.chest)
                .or(body.pelvis)
                .or(body.root)
                .unwrap_or(c.model.order[0]);
            let (w, place) = c.timeline.at(c.model, t);
            place.pt(w[bone].1)
        }
    }
}

/// Skin joints with their nearest joint ancestor (all nodes for a model without a skin).
fn skeleton(c: &CastRef) -> Vec<(usize, Option<usize>)> {
    let m = c.model;
    let mut joints: BTreeSet<usize> = m
        .meshes
        .iter()
        .flat_map(|mesh| mesh.binds.iter().map(|b| b.0))
        .collect();
    if joints.is_empty() {
        joints = (0..m.names.len()).collect();
    }
    joints
        .iter()
        .map(|&j| {
            let up =
                std::iter::successors(m.parent[j], |p| m.parent[*p]).find(|p| joints.contains(p));
            (j, up)
        })
        .collect()
}

/// Rest height (m) of an actor under its placement at t = 0.
fn height(c: &CastRef) -> f64 {
    let (lo, hi) = rest_bounds(c.model);
    (hi.1 - lo.1) * c.timeline.at_raw(c.model, 0.).1.decomp().s.1.abs()
}

/// One prop's carrier segments, in time order.
struct Track {
    prop: usize,
    /// Rest bounds centre (centre of mass) and grasp point, model space.
    centre: V,
    grasp: V,
    socket: bool,
    /// Rest bounds extents, model space.
    ext: V,
    /// Rigid multi-primitive props only. Model-space centres and half extents.
    parts: Vec<(V, V)>,
    sphere: bool,
    segs: Vec<(f64, Seg)>,
}

impl Track {
    fn new(prop: usize, c: &CastRef) -> Track {
        let m = c.model;
        let rest = m.world(&m.rest);
        let pts: Vec<Vec<V>> = m.meshes.iter().map(|mesh| mesh.skin(&rest)).collect();
        let (lo, hi) = crate::model::bounds(&pts).unwrap_or_default();
        let centre = lo.lerp(hi, 0.5);
        let socket = m.names.iter().position(|n| {
            let n = n.to_lowercase();
            n.contains("grip") || n.contains("socket")
        });
        let grasp = socket.map_or(centre, |i| rest[i].1);
        Track {
            prop,
            centre,
            grasp,
            socket: socket.is_some(),
            ext: hi - lo,
            parts: if pts.len() > 1 && m.meshes.iter().all(|mesh| mesh.binds.is_empty()) {
                pts.iter()
                    .filter_map(|v| crate::model::bounds(std::slice::from_ref(v)).ok())
                    .map(|(a, b)| (a.lerp(b, 0.5), (b - a) * 0.5))
                    .collect()
            } else {
                Vec::new()
            },
            sphere: {
                let r = (hi.0 - lo.0) * 0.5;
                r > 0.
                    && pts.iter().map(Vec::len).sum::<usize>() >= 12
                    && pts
                        .iter()
                        .flatten()
                        .all(|&v| ((v - centre).len() - r).abs() < r * 0.01)
            },
            segs: vec![(0., Seg::Own)],
        }
    }

    fn seg_at(&self, t: f64) -> &Seg {
        &self
            .segs
            .iter()
            .rev()
            .find(|(s, _)| *s <= t)
            .unwrap_or(&self.segs[0])
            .1
    }

    /// The carrier from `t` on replaces everything from `t` on.
    fn push(&mut self, t: f64, seg: Seg) {
        self.segs.retain(|(s, _)| *s < t);
        self.segs.push((t, seg));
    }

    /// Rigid world motion of the prop's own placement at actor time `t`.
    fn eval(&self, cast: &[CastRef], t: f64) -> Tr {
        match self.seg_at(t) {
            Seg::Own => Tr::default(),
            Seg::Hand {
                actor,
                hand: Hand { bone, .. },
                rel,
            }
            | Seg::Stuck { actor, bone, rel } => compose(bone_frame(&cast[*actor], *bone, t), *rel),
            Seg::Flight { path, rel } => compose(path.sample(t), *rel),
            Seg::Rest(a) => *a,
        }
    }

    /// The prop's own placement (its offset, rotation and scale, no anchor).
    fn place(&self, cast: &[CastRef], t: f64) -> M {
        let c = &cast[self.prop];
        c.timeline.at_raw(c.model, t).1
    }

    fn round(&self, axes: [V; 3]) -> bool {
        self.sphere
            && axes
                .iter()
                .all(|a| (a.len() - axes[0].len()).abs() < axes[0].len() * 0.001)
    }

    #[allow(clippy::too_many_arguments)]
    fn pad(
        &self,
        c: &CastRef,
        hand: Hand,
        w: &World,
        place: M,
        axes: [V; 3],
        target_point: V,
        hint: &str,
    ) -> Option<(V, Option<Q>, Family)> {
        let frame = rigid(place.mul(w[hand.bone]));
        let articulated_palm = || -> Option<(V, Option<Q>, Family)> {
            let fingers = &c.timeline.body.fingers;
            let mut roots = Vec::new();
            let mut thumb = None;
            for (name, &i) in fingers {
                if c.model.parent[i] != Some(hand.bone)
                    || !fingers.values().any(|&j| c.model.parent[j] == Some(i))
                {
                    continue;
                }
                let p = place.pt(w[i].1);
                if name.contains("thumb") {
                    thumb = Some(p);
                } else {
                    roots.push(p);
                }
            }
            let wrist = frame.t;
            let first = *roots.first()?;
            let centre = roots.iter().fold(V::default(), |s, &p| s + p) * (1. / roots.len() as f64);
            let across = roots
                .iter()
                .map(|&p| p - first)
                .max_by(|a, b| a.len().total_cmp(&b.len()))?;
            let along = centre - wrist;
            let mut normal = along.cross(across).unit();
            let facing = normal.dot(thumb? - wrist);
            if facing.abs() < 1e-6 {
                return None;
            }
            normal = normal * facing.signum();
            if let Some(contact) = c.timeline.post.contact.as_ref()
                && let Some(side) = c
                    .timeline
                    .body
                    .arms
                    .iter()
                    .position(|a| a.as_ref().is_some_and(|a| a.end == hand.bone))
            {
                let inward = contact.palm_inward(side);
                if inward.len() > 0.5 && normal.dot(frame.q.rot(inward)) < 0. {
                    normal = -normal;
                }
            }
            // Fit the local surface around the socket, excluding remote bulk.
            let local = self
                .parts
                .iter()
                .filter(|_| self.socket)
                .filter(|&&(c, h)| {
                    let delta = (self.grasp - c).a();
                    (0..3).all(|k| delta[k].abs() <= h.a()[k] + 1e-8)
                })
                .min_by(|a, b| a.1.len().total_cmp(&b.1.len()));
            let (centre, half) = local.copied().unwrap_or((self.centre, self.ext * 0.5));
            let extent = V::from(std::array::from_fn(|k| axes[k].len() * half.a()[k] * 2.));
            let longest = (0..3).max_by(|&i, &j| extent.a()[i].total_cmp(&extent.a()[j]))?;
            let bar = axes[longest].unit();
            let offset = M(axes, V::default()).dir(self.grasp - self.centre);
            let kind = family::classify(
                hint,
                extent,
                along.len(),
                self.round(axes),
                !self.parts.is_empty(),
                bar,
                offset,
            );
            let arm = c
                .timeline
                .body
                .arms
                .iter()
                .flatten()
                .find(|arm| arm.end == hand.bone)
                .and_then(|arm| arm.chain());
            let reach = arm.map_or(along, |ids| target_point - place.pt(w[ids[0]].1));
            // For unreachable side loops, use the natural reach plane.
            let oblique = kind == Family::SideHook
                && (hint == "auto" || hint.is_empty())
                && !super::contact::limits::reachable_tangent(reach, offset.cross(bar));
            let kind = if oblique { Family::Handle } else { kind };
            let desired = match kind {
                Family::TwoHands => {
                    let arms = &c.timeline.body.arms;
                    let side = arms
                        .iter()
                        .position(|a| a.as_ref().is_some_and(|a| a.end == hand.bone))?;
                    let shoulders = [
                        arms[side].as_ref()?.chain()?[0],
                        arms[1 - side].as_ref()?.chain()?[0],
                    ];
                    let across = place.dir(w[shoulders[1]].1 - w[shoulders[0]].1);
                    super::contact::support::face(axes, across).map(|v| v.unit())
                }
                Family::Handle if oblique && bar.cross(reach.unit()).len() > 0.5 => {
                    // Fit the knuckle line to a transverse bar without reversing the palm.
                    let n = bar.cross(reach).unit();
                    Some(if n.dot(normal) < 0. { -n } else { n })
                }
                Family::TopHook => Some(-V::Y),
                Family::Support => Some(V::Y),
                Family::SideHook if offset.len() > 1e-6 => Some(-offset.unit()),
                _ => None,
            };
            let rotation = desired.map(|target| {
                let swing = Q::arc(normal, target);
                let mut delta = swing;
                if matches!(kind, Family::TopHook | Family::SideHook | Family::Handle) {
                    let mut forward = target.cross(bar).unit();
                    let from = swing.rot(along.unit());
                    if forward.len() > 0.5 {
                        // Use the reach direction when the palm must turn over.
                        // The shortest rotation alone is ambiguous at half a turn.
                        let projection = reach.dot(forward);
                        if (if projection.abs() > along.len() {
                            projection
                        } else {
                            from.dot(forward)
                        }) < 0.
                        {
                            forward = -forward;
                        }
                        let spin = from.cross(forward).dot(target).atan2(from.dot(forward));
                        delta = crate::kinematics::axis(target, spin.to_degrees()) * swing;
                    }
                }
                frame.q.inv() * delta * frame.q
            });
            let facing = desired.unwrap_or(normal);
            let (centre, half) = if kind == Family::TwoHands {
                (self.centre, self.ext * 0.5)
            } else {
                (centre, half)
            };
            let depth = if self.round(axes) {
                extent.0 * 0.5
            } else {
                (0..3)
                    .map(|k| {
                        let proj = axes[k].dot(facing);
                        proj.abs() * half.a()[k] + proj * (self.grasp - centre).a()[k]
                    })
                    .sum::<f64>()
            };
            // Seat a ball behind the knuckle line so the fingers follow its arc.
            let reach = if kind == Family::Ball && self.round(axes) {
                1. - 0.5 * (depth / along.len().max(1e-9)).min(0.5)
            } else if oblique {
                1. + (depth / along.len().max(1e-9)).clamp(0., 0.25)
            } else if kind == Family::TopHook {
                0.89
            } else {
                kind.along()
            };
            Some((
                wrist
                    + along * reach
                    + normal
                        * (depth
                            + along.len()
                                * match kind {
                                    Family::Support => 0.39,
                                    Family::TwoHands => 0.30,
                                    Family::TopHook => 0.24,
                                    _ => 0.21,
                                }),
                rotation,
                kind,
            ))
        };
        if c.timeline.post.contact.is_some() && !c.timeline.body.fingers.is_empty() {
            articulated_palm()
        } else {
            None
        }
    }

    /// `who`'s `hand` takes the prop at `t`: its grasp point moves onto the palm and stays fixed
    /// to the hand.
    fn grab(&mut self, cast: &[CastRef], who: usize, hand: Hand, t: f64, contact: Option<&Item>) {
        let a = self.eval(cast, t);
        let prop = self.place(cast, t);
        let grasp = a.mat().pt(prop.pt(self.grasp));
        let c = &cast[who];
        let (w, place) = c.timeline.at(c.model, t);
        let frame = rigid(place.mul(w[hand.bone]));
        let anchor = contact
            .filter(|e| e.verb == Verb::Take)
            .and_then(|e| {
                let pick = c
                    .timeline
                    .post
                    .contact
                    .as_ref()?
                    .pickups
                    .iter()
                    .find(|v| v.at == t && v.side == usize::from(side(e) == "R"))?;
                Some(place.pt(w[hand.bone].pt(pick.pad)))
            })
            .or_else(|| {
                self.pad(
                    c,
                    hand,
                    &w,
                    place,
                    a.mat().mul(prop).0,
                    grasp,
                    contact
                        .and_then(|e| e.spec["grasp"].s().ok())
                        .unwrap_or("auto"),
                )
                .map(|plan| plan.0)
            });
        let delta = anchor.unwrap_or_else(|| palm(&w, place, hand)) - grasp;
        // Same contact radius as a thrown prop. Initial holds have no approach to check.
        if let Some(e) = contact.filter(|e| e.verb != Verb::Hold) {
            let s = prop.decomp().s;
            let size = (self.ext.0 * s.0)
                .abs()
                .max((self.ext.1 * s.1).abs())
                .max((self.ext.2 * s.2).abs());
            let radius = 0.5 * size + CONTACT_PER_H * height(c);
            if delta.len() > radius {
                crate::system::adjusted(
                    &format!("script.{}.prop", e.k),
                    st(cast[self.prop].label),
                    obj([("miss_m", J::Num(round4(delta.len())))]),
                    "target_not_reached",
                );
            }
        }
        let snapped = Tr {
            t: a.t + delta,
            q: a.q,
            ..Tr::default()
        };
        let rel = compose(inv(frame), snapped);
        self.push(
            t,
            Seg::Hand {
                actor: who,
                hand,
                rel,
            },
        );
    }

    /// A throw or give needs the prop in the item's hand at its main-phase end: a prop never handled
    /// before is in that hand from frame 0; held in the actor's other hand, it changes hands at the
    /// item start.
    fn ensure_held(&mut self, e: &Item, cast: &[CastRef]) -> R<()> {
        let want = hand_of(&cast[e.who], side(e));
        let grab_at = match self.seg_at(e.main_end) {
            Seg::Hand { actor, hand, .. } if *actor == e.who => {
                (hand.bone != want.bone).then(|| e.start.max(self.segs.last().map_or(0., |s| s.0)))
            }
            Seg::Own if self.segs.len() == 1 => Some(0.),
            _ => {
                return fail(&format!(
                    "{}: '{}' is not in {}'s hand at {:.2} s; take or hold it first",
                    field(e, "prop"),
                    cast[self.prop].label,
                    cast[e.who].label,
                    e.main_end
                ));
            }
        };
        if let Some(t) = grab_at {
            self.grab(cast, e.who, want, t, None);
        }
        Ok(())
    }

    /// Hand off at main-phase end, using the same palm anchor as take and hold.
    fn give(&mut self, e: &Item, cast: &[CastRef]) -> R<()> {
        self.ensure_held(e, cast)?;
        let Target::Actor(k, bone) = target(e, cast)? else {
            return fail(&format!("{}: give needs an actor", field(e, "to")));
        };
        let t = e.main_end;
        let c = &cast[k];
        let (l, r) = (hand_of(c, "L"), hand_of(c, "R"));
        let hand = match bone {
            Some(bone) => [l, r]
                .into_iter()
                .find(|h| h.bone == bone)
                .unwrap_or(Hand { bone, fore: None }),
            None => {
                let (w, place) = c.timeline.at(c.model, t);
                let grasp = self
                    .eval(cast, t)
                    .mat()
                    .pt(self.place(cast, t).pt(self.grasp));
                let near = |h: Hand| (palm(&w, place, h) - grasp).len();
                if near(l) < near(r) { l } else { r }
            }
        };
        self.grab(cast, k, hand, t, Some(e));
        Ok(())
    }

    /// `throw`: release at the item's main-phase end, fly, then stick to / bounce off the receiver
    /// or rest on the floor. Returns the throws row and the time the prop comes to rest on the floor.
    fn throw(
        &mut self,
        e: &Item,
        pred: Option<f64>,
        cast: &[CastRef],
        fps: f64,
        end: usize,
        floor_y: f64,
    ) -> R<(J, Option<f64>)> {
        self.ensure_held(e, cast)?;
        let to = target(e, cast)?;
        let launch = match &e.spec["launch"] {
            J::Null => Launch::Aim,
            J::Str(s) if s == "aim" => Launch::Aim,
            J::Str(s) if s == "hand" => Launch::Hand,
            v => {
                return fail(&format!(
                    "{}: expected aim or hand, got {}",
                    field(e, "launch"),
                    v.got()
                ));
            }
        };
        let then = match &e.spec["then"] {
            J::Null => Then::Stick,
            J::Str(s) if s == "stick" => Then::Stick,
            J::Str(s) if s == "fall" => Then::Fall,
            v => {
                return fail(&format!(
                    "{}: expected stick or fall, got {}",
                    field(e, "then"),
                    v.got()
                ));
            }
        };
        let num = |key: &str| -> R<Option<f64>> {
            match &e.spec[key] {
                J::Null => Ok(None),
                v => Ok(Some(v.f().map_err(|x| format!("{}: {x}", field(e, key)))?)),
            }
        };
        let effort = num("effort")?.unwrap_or(THROW_EFFORT);
        let flight_max = num("flight_max_s")?.unwrap_or(FLIGHT_MAX_S);
        let t_r = e.main_end;
        let place = self.place(cast, t_r);
        let s = place.decomp().s;
        let ext = [
            self.ext.0 * s.0.abs(),
            self.ext.1 * s.1.abs(),
            self.ext.2 * s.2.abs(),
        ];
        let body = body_of(&e.spec, &e.id, ext)?;
        // release state from the carrier: prop centre velocity and the hand's turn rate
        let (ta, tb) = ((t_r - DIFF_S).max(0.), t_r + DIFF_S);
        let c_own = place.pt(self.centre);
        let (aa, ar, ab) = (
            self.eval(cast, ta),
            self.eval(cast, t_r),
            self.eval(cast, tb),
        );
        let v_hand = (ab.mat().pt(c_own) - aa.mat().pt(c_own)) * (1. / (tb - ta));
        let s0 = Tr {
            t: ar.mat().pt(c_own),
            q: (ar.q * rigid(place).q * body.q_pm).unit(),
            ..Tr::default()
        };
        let rel = compose(inv(s0), ar);
        let state = State {
            t0: t_r,
            pos: s0.t,
            vel: v_hand,
            q: s0.q,
            omega: omega(aa.q, ab.q, tb - ta),
        };
        let at_release = target_point(&to, cast, t_r);
        let dxz = V(at_release.0 - s0.t.0, 0., at_release.2 - s0.t.2).len();
        let t_pred = pred
            .filter(|t| t - t_r >= 1. / fps)
            .unwrap_or_else(|| t_r + flight_time(dxz, effort).max(1. / fps));
        let p_t = target_point(&to, cast, t_pred);
        let solver_err = |x: Box<dyn std::error::Error + Send + Sync>| {
            format!("script item {} flight: {x}", e.id)
        };
        let vel = match launch {
            Launch::Hand => v_hand,
            Launch::Aim => aim(&state, &body, p_t, t_pred - t_r, fps).map_err(solver_err)?,
        };
        let state = State { vel, ..state };
        let path = fly(&state, &body, flight_max, fps).map_err(solver_err)?;
        let floor = floor_hit(&path, body.half, floor_y);
        let stop = floor.map_or(t_r + flight_max, |f| f.0);
        let radius = body.half[0]
            + match to {
                Target::Actor(k, _) => CONTACT_PER_H * height(&cast[k]),
                Target::Point(_) => 0.,
            };
        let miss = miss_of(&path, p_t);
        if let Launch::Aim = launch {
            report_short(e.k, &e.spec["to"], miss, radius, vel);
        }
        let contact = match to {
            Target::Actor(k, _) => {
                let c = &cast[k];
                let joints = skeleton(c);
                // A prop can cross the whole receiver between two output frames.
                // Use the same integration samples as floor_hit, up to the shot end.
                let last = stop.min(end as f64 / fps);
                path.samples
                    .iter()
                    .skip(1)
                    .take_while(|(dt, _)| path.t0 + dt <= last)
                    .find_map(|(dt, pose)| {
                        let t = path.t0 + dt;
                        let x = pose.t;
                        let (w, pl) = c.timeline.at(c.model, t);
                        joints
                            .iter()
                            .map(|&(j, up)| {
                                let a = pl.pt(w[j].1);
                                let b = up.map_or(a, |u| pl.pt(w[u].1));
                                (seg_dist(x, a, b), j)
                            })
                            .filter(|(d, _)| *d <= radius)
                            .min_by(|p, q| p.0.total_cmp(&q.0))
                            .map(|(_, j)| (t, k, j))
                    })
            }
            Target::Point(_) => None,
        };
        self.push(
            t_r,
            Seg::Flight {
                path: path.clone(),
                rel,
            },
        );
        let (with, hit, rest_at) = match (contact, floor) {
            (Some((tc, k, bone)), _) => {
                let (v, w) = rates(&path, tc);
                let a = self.eval(cast, tc);
                let rest_at = match then {
                    Then::Stick => {
                        let frame = bone_frame(&cast[k], bone, tc);
                        self.push(
                            tc,
                            Seg::Stuck {
                                actor: k,
                                bone,
                                rel: compose(inv(frame), a),
                            },
                        );
                        None
                    }
                    Then::Fall => {
                        let s = path.sample(tc);
                        let bounce = State {
                            t0: tc,
                            pos: s.t,
                            vel: v * FALL_KEEP,
                            q: s.q,
                            omega: w,
                        };
                        let fall = fly(&bounce, &body, flight_max, fps).map_err(solver_err)?;
                        let landed = floor_hit(&fall, body.half, floor_y);
                        self.push(tc, Seg::Flight { path: fall, rel });
                        landed.map(|(t, pose)| {
                            self.push(t, Seg::Rest(compose(pose, rel)));
                            t
                        })
                    }
                };
                (st(cast[k].label), Some((tc, v.len())), rest_at)
            }
            (None, Some((tf, pose))) => {
                self.push(tf, Seg::Rest(compose(pose, rel)));
                (st("floor"), Some((tf, rates(&path, tf).0.len())), Some(tf))
            }
            (None, None) => (J::Null, None, None),
        };
        let opt = |x: Option<f64>| x.map_or(J::Null, |x| J::Num(round2(x)));
        let dir_err = (v_hand.len() > 1e-9 && vel.len() > 1e-9).then(|| {
            round1(
                v_hand
                    .unit()
                    .dot(vel.unit())
                    .clamp(-1., 1.)
                    .acos()
                    .to_degrees(),
            )
        });
        // the thrower's posed body front at release against the horizontal direction to the target
        let me = &cast[e.who];
        let (w, pl) = me.timeline.at(me.model, t_r);
        let mb = &me.timeline.body;
        let from = mb.pelvis.or(mb.root).map_or(pl.1, |b| pl.pt(w[b].1));
        let (front, to_dir) = (pl.dir(mb.heading(me.model, &w)[0]), at_release - from);
        let (front, to_dir) = (V(front.0, 0., front.2), V(to_dir.0, 0., to_dir.2));
        let face_err = (front.len() > 1e-9 && to_dir.len() > 1e-9).then(|| {
            J::Num(round1(
                front
                    .unit()
                    .dot(to_dir.unit())
                    .clamp(-1., 1.)
                    .acos()
                    .to_degrees(),
            ))
        });
        let at = |p: V| nums(p.a().map(round2));
        let row = arr([
            st(cast[self.prop].label),
            st(me.label),
            J::Num(round2(t_r)),
            at(s0.t),
            J::Num(round2(v_hand.len())),
            J::Num(round2(vel.len())),
            dir_err.map_or(J::Null, J::Num),
            face_err.unwrap_or(J::Null),
            opt(hit.map(|h| h.0 - t_r)),
            opt(hit.map(|h| h.0)),
            J::Num(round2(t_pred)),
            with,
            at(path.sample(hit.map_or(t_r + flight_max, |h| h.0)).t),
            opt(hit.map(|h| h.1)),
            J::Num(round2(miss)),
            J::Num(round4(body.mass)),
            st(body.shape),
        ]);
        Ok((row, rest_at))
    }

    /// Per-frame samples of the carrier motion, interpolated by actor time.
    fn anchor(&self, cast: &[CastRef], fps: f64, end: usize) -> WorldTransformFn {
        let samples: Arc<Vec<Tr>> =
            Arc::new((0..=end).map(|f| self.eval(cast, f as f64 / fps)).collect());
        Arc::new(move |t: f64| {
            let x = (t * fps).clamp(0., (samples.len() - 1) as f64);
            let i = x.floor() as usize;
            let (a, b) = (samples[i], samples[(i + 1).min(samples.len() - 1)]);
            let u = x - i as f64;
            Tr {
                t: a.t.lerp(b.t, u),
                q: a.q.slerp(b.q, u),
                ..Tr::default()
            }
            .mat()
        })
    }
}
/// How far before and after a throw's contact a reacting item of the hit actor may start (s).
const REACT_WINDOW_S: [f64; 2] = [0.5, 1.0];

/// `metrics.warnings` lines for throws (the `throws` table) that hit an actor with arms who does
/// nothing about it: no startle, recoil, take or reach starts around the contact, and no item is
/// timed `on` the prop's contact mark. The engine adds no reaction of its own.
pub(crate) fn unanswered_hits(script: &Script, cast: &[CastRef], throws: &J) -> Vec<String> {
    let Ok(cols) = throws["cols"].items() else {
        return vec![];
    };
    let at = |name: &str| cols.iter().position(|c| c.s().ok() == Some(name));
    let (Some(ip), Some(iw), Some(it)) = (at("prop"), at("with"), at("contact_t")) else {
        return vec![];
    };
    let mut out = vec![];
    for row in throws["rows"].items().unwrap_or_default() {
        let Ok(row) = row.items() else { continue };
        let cell = |k: usize| row.get(k).unwrap_or(&J::Null);
        let (Ok(prop), Ok(with), Ok(t)) = (cell(ip).s(), cell(iw).s(), cell(it).f()) else {
            continue;
        };
        let Some(who) = cast.iter().position(|c| c.label == with) else {
            continue;
        };
        if cast[who].timeline.body.arms.iter().all(Option::is_none) {
            continue;
        }
        let mark = format!("{prop}:contact");
        let answered = script.items.iter().any(|e| {
            e.who == who
                && (e.spec["on"].s().ok() == Some(mark.as_str())
                    || matches!(
                        e.verb,
                        Verb::Startle | Verb::Recoil | Verb::Take | Verb::Reach
                    ) && (t - REACT_WINDOW_S[0]..=t + REACT_WINDOW_S[1]).contains(&e.start))
        });
        if !answered {
            out.push(format!(
                "script: {prop} hits {with} at {t:.2} s and {with} does not react (the engine adds \
                 no reaction); add {{\"do\":\"recoil\",\"who\":\"{with}\",\"on\":\"{mark}\"}} \
                 to flinch, or a take by {with} to catch it"
            ));
        }
    }
    out
}

/// Align the palm before baking the prop trajectory.
pub(crate) fn pickups(script: &Script, cast: &[CastRef]) -> Vec<(usize, super::contact::Pickup)> {
    let mut out = Vec::new();
    for e in &script.items {
        if e.verb != Verb::Take {
            continue;
        }
        let Some(i) = e.prop else { continue };
        let c = &cast[e.who];
        let Some(contact) = c.timeline.post.contact.as_ref() else {
            continue;
        };
        let hand = hand_of(c, side(e));
        let t = e.main_end;
        let (w, place) = c.timeline.at(c.model, t);
        let track = Track::new(i, &cast[i]);
        let prop = track.place(cast, t);
        let target = prop.pt(track.grasp);
        let prop_half_y = 0.5
            * ((prop.0[0].1 * track.ext.0).abs()
                + (prop.0[1].1 * track.ext.1).abs()
                + (prop.0[2].1 * track.ext.2).abs());
        let prop_half_xz = 0.5
            * ((prop.0[0].0.hypot(prop.0[0].2) * track.ext.0)
                .max(prop.0[1].0.hypot(prop.0[1].2) * track.ext.1)
                .max(prop.0[2].0.hypot(prop.0[2].2) * track.ext.2));
        let support_y =
            super::contact::supporting_top(target, &contact.obstacles, prop_half_xz.max(0.05))
                .map(|(y, _)| y);
        let low = c
            .timeline
            .body
            .legs
            .iter()
            .flatten()
            .filter_map(|l| l.chain())
            .any(|leg| target.1 < place.pt(w[leg[1]].1).1);
        let Some((pad, orientation, kind)) = track
            .pad(
                c,
                hand,
                &w,
                place,
                prop.0,
                prop.pt(track.grasp),
                e.spec["grasp"].s().unwrap_or("auto"),
            )
            .or_else(|| {
                (low || support_y.is_some()).then(|| (palm(&w, place, hand), None, Family::Wrap))
            })
        else {
            continue;
        };
        let timing = &e.spec["timing"];
        let duration = timing["act_s"].f().unwrap_or(t - e.start);
        let end = t
            + timing["hold_s"].f().unwrap_or(f64::INFINITY)
            + timing["settle_s"].f().unwrap_or(0.);
        out.push((
            e.who,
            super::contact::Pickup {
                side: usize::from(side(e) == "R"),
                start: t - duration,
                at: t,
                end,
                delta: prop.pt(track.grasp) - pad,
                orientation,
                low,
                flat_card: kind == Family::Pinch,
                target,
                two: kind == Family::TwoHands,
                overhead: kind == Family::TopHook,
                late_curl: matches!(
                    kind,
                    Family::TopHook | Family::SideHook | Family::Precision | Family::Ball
                ),
                clearance: {
                    let wrist = place.pt(w[hand.bone].1);
                    let span = pad - wrist;
                    let along = c
                        .timeline
                        .body
                        .fingers
                        .iter()
                        .filter(|(name, ref_bone)| {
                            !name.contains("thumb") && c.model.parent[**ref_bone] == Some(hand.bone)
                        })
                        .map(|(_, &i)| place.pt(w[i].1) - wrist)
                        .fold(V::default(), |a, v| a + v)
                        .unit();
                    let normal = (span - along * span.dot(along)).unit();
                    // Route the thumb around the exposed edge as the palm approaches.
                    let across = normal.cross(along).unit();
                    let thumb = c
                        .timeline
                        .body
                        .fingers
                        .iter()
                        .find(|(name, i)| {
                            name.contains("thumb") && c.model.parent[**i] == Some(hand.bone)
                        })
                        .map_or(0., |(_, &i)| (place.pt(w[i].1) - wrist).dot(across));
                    let mut c_vec = if kind == Family::TopHook {
                        V::Y * span.len() * 1.4
                    } else if kind == Family::TwoHands {
                        -orientation.map_or(normal, |r| {
                            let q = place.mul(w[hand.bone]).decomp().q;
                            q.rot(r.rot(q.inv().rot(normal)))
                        }) * span.len()
                            * 0.5
                    } else if kind == Family::Support {
                        -V::Y * span.len() * 1.4
                    } else {
                        (-normal * span.len() + across * thumb) * 1.35 - along * span.len() * 0.68
                    };
                    if support_y.is_some() {
                        // Never sweep downward through a supporting surface (counter/table).
                        let min_lift = span.len().max(0.06) * 0.55;
                        if c_vec.1 < min_lift {
                            c_vec.1 = c_vec.1.abs().max(min_lift);
                        }
                    }
                    c_vec
                },
                pad: w[hand.bone].inv_dir(place.inv_dir(pad - place.1) - w[hand.bone].1),
                support_y,
                prop_half_y,
            },
        ));
    }
    out
}

/// Anchors every prop named by a take / hold / give / throw item (cast index, anchor for
/// `Timeline::anchor_to`) and returns the throws table (J::Null without throws). Call after the
/// holders' performances are installed: the hands are sampled from their final poses. A throw aims
/// at `script.marks["<prop>:contact"]` when defined; the measured `<prop>:floor` is defined into
/// `script.marks` when the prop comes to rest on the floor.
#[allow(clippy::type_complexity)]
pub(crate) fn install_props(
    script: &mut Script,
    cast: &[CastRef],
    fps: f64,
    end: usize,
    floor_y: f64,
) -> R<(
    Vec<(usize, WorldTransformFn)>,
    J,
    Vec<(usize, super::contact::Grip)>,
)> {
    // (time, action, item): take grabs at .contact (main-phase end), hold at its start
    let mut events: Vec<(f64, Act, &Item)> = script
        .items
        .iter()
        .filter(|e| e.prop.is_some())
        .filter_map(|e| match e.verb {
            Verb::Take => Some((e.main_end, Act::Grab, e)),
            Verb::Hold => Some((e.start, Act::Grab, e)),
            Verb::Give => Some((e.main_end, Act::Give, e)),
            Verb::Throw => Some((e.main_end, Act::Throw, e)),
            _ => None,
        })
        .collect();
    events.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut props: Vec<usize> = events.iter().filter_map(|x| x.2.prop).collect();
    props.sort_unstable();
    props.dedup();
    let (mut anchors, mut rows, mut floors) = (Vec::new(), Vec::new(), Vec::new());
    let mut grips = Vec::new();
    for p in props {
        let mut track = Track::new(p, &cast[p]);
        for &(t, act, e) in events.iter().filter(|x| x.2.prop == Some(p)) {
            match act {
                Act::Grab => track.grab(cast, e.who, hand_of(&cast[e.who], side(e)), t, Some(e)),
                Act::Give => track.give(e, cast)?,
                Act::Throw => {
                    let pred = script
                        .marks
                        .get(&format!("{}:contact", cast[p].label))
                        .copied();
                    let (row, rest_at) = track.throw(e, pred, cast, fps, end, floor_y)?;
                    rows.push(row);
                    if let Some(t) = rest_at {
                        floors.push((format!("{}:floor", cast[p].label), t));
                    }
                }
            }
        }
        for (i, (start, seg)) in track.segs.iter().enumerate() {
            let Seg::Hand { actor, hand, rel } = seg else {
                continue;
            };
            let c = &cast[*actor];
            let Some(solver) = c.timeline.post.contact.as_ref() else {
                continue;
            };
            if c.timeline.body.fingers.is_empty() {
                continue;
            }
            let Some(side) = c
                .timeline
                .body
                .arms
                .iter()
                .position(|arm| arm.as_ref().is_some_and(|a| a.end == hand.bone))
            else {
                continue;
            };
            let prop = rel.mat().mul(track.place(cast, *start));
            grips.push((
                *actor,
                solver.prepare(
                    c,
                    side,
                    *start,
                    track.segs.get(i + 1).map_or(f64::INFINITY, |s| s.0),
                    super::contact::Shape {
                        sphere: track.round(prop.0),
                        com: prop.pt(track.centre),
                        two: events.iter().any(|(t, _, e)| {
                            t == start
                                && e.prop == Some(p)
                                && e.spec["grasp"].s().ok() == Some("two_hands")
                        }),
                        parts: track
                            .parts
                            .iter()
                            .map(|&(centre, half)| {
                                (
                                    prop.pt(centre),
                                    std::array::from_fn(|k| prop.0[k] * half.a()[k]),
                                )
                            })
                            .collect(),
                        centre: prop.pt(if track.parts.is_empty() {
                            track.centre
                        } else {
                            track.grasp
                        }),
                        axes: std::array::from_fn(|k| prop.0[k] * (track.ext.a()[k] * 0.5)),
                    },
                    events
                        .iter()
                        .find(|(t, _, e)| t == start && e.prop == Some(p) && e.who == *actor)
                        .and_then(|(_, _, e)| e.spec["free_fingers"].list().ok())
                        .unwrap_or(&[]),
                ),
            ));
        }
        anchors.push((p, track.anchor(cast, fps, end)));
    }
    for (name, t) in floors {
        script.marks.entry(name).or_insert(t);
    }
    let throws = if rows.is_empty() {
        J::Null
    } else {
        // times s on the actor clock; *_pos_m world [x,y,z]; dir_err_deg = angle between the hand's
        // release velocity and the launch velocity; face_err_deg = angle between the thrower's posed body
        // front at release and the direction to the target (0 = facing it); miss_m = closest pass of the
        // flight to the aim point at contact_pred_t (the `<prop>:contact` mark when defined); end_pos_m =
        // where it hit, rested or was after flight_max_s
        let cols = [
            "prop",
            "who",
            "release_t",
            "release_pos_m",
            "hand_mps",
            "launch_mps",
            "dir_err_deg",
            "face_err_deg",
            "flight_s",
            "contact_t",
            "contact_pred_t",
            "with",
            "end_pos_m",
            "contact_mps",
            "miss_m",
            "mass_kg",
            "shape",
        ];
        obj([("cols", arr(cols.map(st))), ("rows", arr(rows))])
    };
    Ok((anchors, throws, grips))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f64, b: f64, tol: f64) -> bool {
        (a - b).abs() <= tol
    }

    #[test]
    fn euler_round_trip_including_gimbal() {
        for r in [
            [0., 0., 0.],
            [20., 30., 40.],
            [-170., 89.9, 10.],
            [45., -89.999, -60.],
            [0., 90., 30.],
            [0., -90., -120.],
            [179., 5., -179.],
        ] {
            let q = Q::from_euler_zyx_deg(r.into());
            let back = Q::from_euler_zyx_deg(euler_zyx_deg(q));
            for v in [V(1., 0., 0.), V::Y, V(0., 0., 1.)] {
                assert!((q.rot(v) - back.rot(v)).len() < 1e-7, "{r:?}");
            }
        }
    }

    #[test]
    fn omega_of_a_turn() {
        let a = Q::from_euler_zyx_deg(V(10., 0., 0.));
        let b = Q::from_euler_zyx_deg(V(0., 30., 0.)) * a;
        let w = omega(a, b, 0.5);
        assert!(near(w.1, 30f64.to_radians() / 0.5, 1e-9) && w.0.abs() < 1e-9 && w.2.abs() < 1e-9);
    }

    #[test]
    fn box_floor_and_segments() {
        assert!(near(
            lowest(Q::default(), 1., [0.1, 0.05, 0.2]),
            0.95,
            1e-12
        ));
        let q = Q::from_euler_zyx_deg(V(0., 0., 90.));
        assert!(near(lowest(q, 1., [0.1, 0.05, 0.2]), 0.9, 1e-12));
        assert!(near(
            seg_dist(V(0., 1., 0.), V(-1., 0., 0.), V(1., 0., 0.)),
            1.,
            1e-12
        ));
        assert!(near(
            seg_dist(V(3., 0., 0.), V(-1., 0., 0.), V(1., 0., 0.)),
            2.,
            1e-12
        ));
        assert!(near(flight_time(4., 0.5), 0.5, 1e-12));
    }

    #[test]
    fn plate_and_box_parameters() {
        // paper 0.2 x 0.001 x 0.07 m
        let p = physical([0.2, 0.001, 0.07], None);
        assert_eq!(p.shape, "plate");
        assert!(near(p.mass, 0.08 * 0.2 * 0.07, 1e-12));
        // body y (normal) is model y, body x (span) model x
        assert!((p.q_pm.rot(V::Y) - V::Y).len() < 1e-12);
        assert!((p.q_pm.rot(V(1., 0., 0.)) - V(1., 0., 0.)).len() < 1e-12);
        assert!(near(p.half[1], 0.0005, 1e-12));
        let b = physical([0.1, 0.1, 0.1], Some(2.));
        assert_eq!(b.shape, "box");
        assert!(near(b.mass, 2., 0.) && near(b.inertia[0], 2. * 0.02 / 12., 1e-12));
        assert_eq!(b.aero["cl0"], J::Num(0.));
    }

    fn drop_state(pos: V) -> State {
        State {
            t0: 0.,
            pos,
            vel: V::default(),
            q: Q::default(),
            omega: V::default(),
        }
    }

    #[test]
    fn aim_hits_the_target_in_vacuum_and_with_drag() {
        let s = State {
            pos: V(0., 1.4, 0.),
            ..drop_state(V::default())
        };
        let target = V(0.3, 1.3, 4.);
        let tf = flight_time(4., 0.6);
        let mut b = physical([0.12, 0.06, 0.04], None);
        for vacuum in [false, true] {
            if vacuum {
                b.aero = obj([("enabled", J::Bool(false))]);
            }
            let v = aim(&s, &b, target, tf, 24.).unwrap();
            let path = fly(&State { vel: v, ..s }, &b, tf, 24.).unwrap();
            let miss = (path.sample(tf).t - target).len();
            assert!(miss <= 0.05, "vacuum {vacuum}: miss {miss}");
        }
    }

    #[test]
    fn paper_drop_flutters_down_slower_than_free_fall() {
        // spec w3g test 10: 0.2 x 0.07 x 0.001 m plate from rest at 2 m
        let b = physical([0.2, 0.001, 0.07], None);
        let path = fly(&drop_state(V(0., 2., 0.)), &b, 5., 60.).unwrap();
        let (t, pose) = floor_hit(&path, b.half, 0.).expect("lands");
        let free_fall = (2. * 2. / G).sqrt();
        assert!(t >= free_fall + 0.3, "lands at {t}");
        assert!(V(pose.t.0, 0., pose.t.2).len() > 0.05);
    }

    #[test]
    fn start_below_the_floor_rests_once_moving_down() {
        let b = physical([0.12, 0.06, 0.04], None);
        // lowest corner 0.01 m below the floor, falling: rests on the next solver step
        let path = fly(&drop_state(V(0., 0.01, 0.)), &b, 1., 60.).unwrap();
        let (t, pose) = floor_hit(&path, b.half, 0.).expect("rests");
        assert!(t < 0.02, "{t}");
        assert!(lowest(pose.q, pose.t.1, b.half).abs() < 1e-12);
        // rising from the floor (throw from floor level) does not rest at once
        let up = State {
            vel: V(0., 3., 0.),
            ..drop_state(V(0., 0.02, 0.))
        };
        let (t, _) = floor_hit(&fly(&up, &b, 2., 60.).unwrap(), b.half, 0.).expect("lands");
        assert!(t > 0.5, "{t}");
    }
}
