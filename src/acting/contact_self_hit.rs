//! Keeps a character's own arms out of its torso and head after the contact IK has run.
//! Every size is a ratio of the rig's own bones, so units and proportions do not matter.
use crate::{
    body::{Body, Limb, Plan},
    kinematics::{arm_ik, axis},
    math::*,
    model::{Model, World},
};

/// Arm radius over forearm length (the ratio `motion_diff` uses for bone capsules).
const ARM_RATIO: f64 = 0.14;
/// Torso radius over pelvis-chest length on a rig without legs.
const LEGLESS_TORSO_RATIO: f64 = 0.25;
/// A volume stops at this fraction of the shoulder's distance, so a resting arm never counts.
const SHOULDER_CLEARANCE: f64 = 0.9;
/// Overlap below this fraction of the contact distance is float noise.
const SLACK: f64 = 1e-3;
const PASSES: usize = 4;
const SWIVEL_STEP_DEG: f64 = 10.;
const SWIVEL_STEPS: usize = 9;

/// A body volume; `a == b` is a sphere.
// shortcut: round sections from joints only, switch to skinned-mesh ellipses when broad or bulky bodies still clip
#[derive(Clone, Copy, Debug)]
struct Capsule {
    a: V,
    b: V,
    r: f64,
}
impl Capsule {
    fn closest(&self, p: V) -> V {
        let d = self.b - self.a;
        self.a + d * ((p - self.a).dot(d) / d.dot(d).max(1e-30)).clamp(0., 1.)
    }
    /// The shortest move that takes a ball of radius `pad` at `p` out; `front` when `p` is on the axis.
    // shortcut: no memory between frames, pass the previous exit side in if a hand crossing the axis pops
    fn push(&self, p: V, pad: f64, front: V) -> Option<V> {
        let n = p - self.closest(p);
        let (d, reach) = (n.len(), self.r + pad);
        (reach - d > SLACK * reach).then(|| {
            let out = if d > SLACK * reach { n.unit() } else { front };
            out * (reach - d)
        })
    }
    /// This volume shrunk to leave `shoulder` outside; None when nothing is left.
    fn beside(self, shoulder: V, pad: f64) -> Option<Capsule> {
        let room = SHOULDER_CLEARANCE * (shoulder - self.closest(shoulder)).len() - pad;
        let r = self.r.min(room);
        (r > 0.).then_some(Capsule { r, ..self })
    }
}

/// Pelvis-chest and chest-neck capsules plus a head sphere, as far as the rig has the bones.
fn volumes(m: &Model, body: &Body, w: &World, depth: f64) -> Vec<Capsule> {
    let at = |i: usize| w[i].1;
    let mut out = vec![];
    if let (Some(pelvis), Some(chest)) = (body.pelvis, body.chest.or(body.spine.last().copied()))
        && pelvis != chest
    {
        let (a, b) = (at(pelvis), at(chest));
        let hip = |s: usize| body.legs[s].as_ref().and_then(|l| l.upper).map(at);
        let r = hip(0)
            .zip(hip(1))
            .map_or((b - a).len() * LEGLESS_TORSO_RATIO, |(l, r)| {
                (l - r).len() * 0.5
            });
        let r = if depth > 0. { depth } else { r };
        out.push(Capsule { a, b, r });
        // A single spine capsule misses the sides of a broad chest.
        if let [Some(l), Some(h)] = body.arms.each_ref().map(|arm| arm.as_ref()?.upper.map(at)) {
            let half = (h - l) * 0.5;
            let side = half.unit() * (half.len() - r).max(0.);
            if side.len() > 0. {
                out.push(Capsule {
                    a: b - side,
                    b: b + side,
                    r,
                });
            }
        }
        if let Some(&neck) = body.neck.first().or(body.head.as_ref()) {
            // the cap ends at the neck joint, not a radius above it
            let up = at(neck) - b;
            let span = up.len() - r;
            if span > 0. {
                out.push(Capsule {
                    a: b,
                    b: b + up.unit() * span,
                    r,
                });
            }
        }
    }
    if let Some(head) = body.head {
        let [_, _, up] = body.carried(m, w, head);
        let base = at(head);
        // eyes give the skull's height and depth; else the smaller of neck length and torso radius
        let skull = if let [Some(l), Some(r)] = body.eyes {
            let face = at(l).lerp(at(r), 0.5) - base;
            let rise = face.dot(up);
            Some((rise, (face - up * rise).len()))
        } else {
            let neck = body.neck.first().map(|&n| (base - at(n)).len());
            [out.first().map(|c| c.r), neck]
                .into_iter()
                .flatten()
                .reduce(f64::min)
                .map(|r| (r, r))
        };
        if let Some((rise, r)) = skull {
            let c = base + up * rise;
            out.push(Capsule { a: c, b: c, r });
        }
    }
    out
}

fn longer(a: &V, b: &V) -> std::cmp::Ordering {
    a.len().total_cmp(&b.len())
}

/// The wrist position that takes the wrist and the finger joints (offsets from it) out.
fn lift(shapes: &[Capsule], wrist: V, fingers: &[V], pad: f64, front: V) -> V {
    let mut goal = wrist;
    for _ in 0..PASSES {
        let hit = shapes
            .iter()
            .flat_map(|c| {
                std::iter::once((goal, pad))
                    .chain(fingers.iter().map(|&f| (goal + f, 0.)))
                    .filter_map(|(p, pad)| c.push(p, pad, front))
            })
            .max_by(longer);
        let Some(v) = hit else { break };
        goal = goal + v;
    }
    goal
}

/// The deepest overlap of the arm between shoulder and wrist, as the move that clears it. A wrist
/// held inside a volume (staged contact) excuses the forearm in proportion to its nearness.
fn arm_push(shapes: &[Capsule], [x, e, h]: [V; 3], pad: f64, front: V) -> Option<V> {
    shapes
        .iter()
        .flat_map(|c| {
            let held = c.push(h, pad, front).map_or(0., V::len);
            [0.5, 0.75]
                .map(|t| (x.lerp(e, t), 0.))
                .into_iter()
                .chain([0., 0.25, 0.5, 0.75].map(|t| (e.lerp(h, t), held * t)))
                .filter_map(move |(p, spare)| {
                    let v = c.push(p, pad, front)?;
                    let excess = v.len() - spare;
                    (excess > SLACK * (c.r + pad)).then(|| v.unit() * excess)
                })
        })
        .max_by(longer)
}

/// The elbow turned about shoulder-wrist by the least angle that clears the arm, and whether it
/// does; otherwise the least overlapping elbow in range. Both are refined past the search step so
/// the elbow moves smoothly from frame to frame.
fn swivel(shapes: &[Capsule], [x, e, h]: [V; 3], pad: f64, front: V) -> (V, bool) {
    let dir = (h - x).unit();
    let at = |deg: f64| x + axis(dir, deg).rot(e - x);
    let depth = |deg: f64| arm_push(shapes, [x, at(deg), h], pad, front).map_or(0., V::len);
    let mut best = (0., depth(0.));
    for k in 1..=SWIVEL_STEPS {
        for step in [SWIVEL_STEP_DEG, -SWIVEL_STEP_DEG] {
            let deg = step * k as f64;
            let d = depth(deg);
            if d == 0. {
                let (mut blocked, mut clear) = (deg - step, deg);
                for _ in 0..10 {
                    let mid = (blocked + clear) * 0.5;
                    if depth(mid) == 0. {
                        clear = mid;
                    } else {
                        blocked = mid;
                    }
                }
                return (at(clear), true);
            }
            if d < best.1 {
                best = (deg, d);
            }
        }
    }
    if best.0 == 0. {
        return (e, false);
    }
    let (mut lo, mut hi) = (best.0 - SWIVEL_STEP_DEG, best.0 + SWIVEL_STEP_DEG);
    for _ in 0..12 {
        let third = (hi - lo) / 3.;
        if depth(lo + third) <= depth(hi - third) {
            hi -= third;
        } else {
            lo += third;
        }
    }
    (at((lo + hi) * 0.5), false)
}

/// Moves each arm out of the character's own torso and head, in model space. A locked wrist keeps
/// its place and only its elbow swivels; a pose without overlap is left untouched.
// shortcut: best effort, an arm that cannot clear within PASSES keeps its least overlap; return it if a gate needs it
pub(super) fn protect(
    m: &Model,
    body: &Body,
    pose: &mut [Tr],
    locked: [bool; 2],
    skip: [bool; 2],
    profile: &super::Profile,
) {
    // a quadruped's arms are its front legs
    if body.plan == Plan::Quadruped {
        return;
    }
    let w = m.world(pose);
    let all = volumes(m, body, &w, profile.depth);
    if all.is_empty() {
        return;
    }
    let [front, _, up] = body.chest.or(body.pelvis).map_or(
        [body.frame.front, body.frame.right, body.frame.up],
        |bone| body.carried(m, &w, bone),
    );
    // only bends an arm that is dead straight: elbows fold back and down
    let fold = -(front + up);
    for (side, ((limb, locked), skip)) in body.arms.iter().zip(locked).zip(skip).enumerate() {
        if skip {
            continue;
        }
        let Some(ids) = limb.as_ref().and_then(Limb::chain) else {
            continue;
        };
        let mut joints = ids.map(|i| w[i].1);
        let [shoulder, elbow, wrist] = joints;
        // The hand envelope can include the full finger length on rigs without
        // knuckles. Use the forearm radius up to the wrist and test digits below.
        let pad = if profile.forearm[side] > 0. {
            profile.forearm[side]
        } else {
            ARM_RATIO * (wrist - elbow).len()
        };
        let shapes: Vec<Capsule> = all.iter().filter_map(|c| c.beside(shoulder, pad)).collect();
        // Reproject fingertips after each arm rotation.
        let bones: Vec<usize> = body
            .fingers
            .values()
            .filter(|&&f| std::iter::successors(m.parent[f], |&p| m.parent[p]).any(|p| p == ids[2]))
            .copied()
            .collect();
        let offsets = |w: &crate::model::World| {
            bones
                .iter()
                .map(|&i| w[i].1 - w[ids[2]].1)
                .collect::<Vec<_>>()
        };
        let mut fingers = offsets(&w);
        let mut solve = |goal: V, pole: V, prefer_pole: bool, fingers: &mut Vec<V>| {
            if locked {
                crate::kinematics::ik(m, pose, ids, goal, pole, prefer_pole);
            } else {
                arm_ik(m, pose, ids, goal, pole, prefer_pole);
            }
            let w = m.world(pose);
            *fingers = offsets(&w);
            ids.map(|i| w[i].1)
        };
        for pass in 1..=PASSES {
            if !locked {
                let goal = lift(&shapes, joints[2], &fingers, pad, front);
                if (goal - joints[2]).len() > 0. {
                    joints = solve(goal, fold, false, &mut fingers);
                }
            }
            let Some(out) = arm_push(&shapes, joints, pad, front) else {
                break;
            };
            let (elbow, clear) = swivel(&shapes, joints, pad, front);
            if clear || locked || pass == PASSES {
                if (elbow - joints[1]).len() > 0. {
                    solve(joints[2], elbow - joints[0], true, &mut fingers);
                }
                break;
            }
            // the middle of the forearm moves half as far as the wrist
            joints = solve(joints[2] + out * 2., fold, false, &mut fingers);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{body::Src, json::J};

    #[test]
    fn authored_wrist_follows_the_forearm_and_the_pad_hits_its_goal() {
        let (m, _) = rig(1., [0.2, 1.1, 0.], [0.2, 0.85, 0.]);
        let mut p = m.rest.clone();
        p[WRIST].q = axis(FRONT, 17.);
        let authored = p[WRIST].q;
        let pad = V(0.04, -0.08, 0.);
        let goal = V(0.3, 1.32, 0.42);
        let ids = [4, ELBOW, WRIST];
        arm_ik(&m, &mut p, ids, goal, -V::Y, true);
        assert!((m.world(&p)[WRIST].1 - goal).len() < 1e-7);
        assert!((p[WRIST].q.rot(V::Y) - authored.rot(V::Y)).len() < 1e-8);
        crate::kinematics::solve_chain(&m, &mut p, ids, goal, -V::Y, true, Some(pad));
        assert!((m.world(&p)[WRIST].pt(pad) - goal).len() < 1e-7);
        assert!((p[WRIST].q.rot(V::Y) - authored.rot(V::Y)).len() < 1e-8);
    }

    const FRONT: V = V(0., 0., 1.);
    const ELBOW: usize = 5;
    const WRIST: usize = 6;

    /// A torso on the Y axis (pelvis 1.0, chest 1.4, radius 0.1), a head joint at 1.6 and a left
    /// arm from (0.2, 1.4, 0), all scaled by `k`.
    fn rig(k: f64, elbow: [f64; 3], wrist: [f64; 3]) -> (Model, Body) {
        let nodes: [(&str, Option<usize>, [f64; 3]); 8] = [
            ("pelvis", None, [0., 1., 0.]),
            ("chest", Some(0), [0., 1.4, 0.]),
            ("thigh.L", Some(0), [0.1, 0.9, 0.]),
            ("thigh.R", Some(0), [-0.1, 0.9, 0.]),
            ("upper.L", Some(1), [0.2, 1.4, 0.]),
            ("fore.L", Some(4), elbow),
            ("hand.L", Some(5), wrist),
            ("head", Some(1), [0., 1.6, 0.]),
        ];
        let at = |i: usize| V::from(nodes[i].2) * k;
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
            pelvis: Some(0),
            chest: Some(1),
            head: Some(7),
            arms: [limb(4, Some(ELBOW), WRIST), None],
            legs: [limb(2, None, 2), limb(3, None, 3)],
            ..Default::default()
        };
        (m, body)
    }

    #[test]
    fn mirrored_elbow_recovers_without_moving_the_hand() {
        let (m, mut b) = rig(1., [0.2, 1.1, 0.], [0.2, 0.85, 0.05]);
        b.plan = Plan::Biped;
        b.frame.front = FRONT;
        b.frame.up = V::Y;
        b.frame.right = V(-1., 0., 0.);
        let profile = super::super::Profile::new(&m, &b);
        let mut p = m.rest.clone();
        crate::kinematics::ik(&m, &mut p, [4, ELBOW, WRIST], V(0.2, 1.18, 0.3), V::Y, true);
        let old = m.world(&p);
        super::super::elbow::finish(&m, &b, &mut p, &profile, [false; 2], [false; 2]);
        let w = m.world(&p);
        assert!(w[ELBOW].1.1 < old[ELBOW].1.1);
        assert!((w[WRIST].1 - w[ELBOW].1).dot(w[4].decomp().q.rot(profile.flex[0])) > 0.);
        for v in [V::default(), FRONT, V::Y] {
            assert!((w[WRIST].pt(v) - old[WRIST].pt(v)).len() < 1e-7);
        }
    }

    #[test]
    fn reverse_knee_keeps_the_ankle_and_foot_target() {
        let (m, mut b) = rig(1., [0.2, 1.12, -0.15], [0.2, 0.85, 0.]);
        b.plan = Plan::Biped;
        b.legs[0] = b.arms[0].take();
        let mut p = m.rest.clone();
        let before = m.world(&p);
        super::super::knee::apply(&m, &b, &mut p);
        let after = m.world(&p);
        assert!(after[ELBOW].1.dot(FRONT) > 0.);
        for v in [V::default(), FRONT, V::Y] {
            assert!((after[WRIST].pt(v) - before[WRIST].pt(v)).len() < 1e-7);
        }
    }

    fn inside(m: &Model, body: &Body, pose: &[Tr], bone: usize) -> bool {
        let w = m.world(pose);
        volumes(m, body, &w, 0.)
            .iter()
            .any(|c| c.push(w[bone].1, 0., FRONT).is_some())
    }

    #[test]
    fn push_reaches_the_surface_and_ignores_points_outside() {
        let c = Capsule {
            a: V::default(),
            b: V(0., 2., 0.),
            r: 1.,
        };
        assert!(c.push(V(1.6, 1., 0.), 0.5, FRONT).is_none());
        assert!(c.push(V(0., 3.1, 0.), 0., FRONT).is_none());
        let v = c.push(V(0.5, 1., 0.), 0.5, FRONT).unwrap();
        assert!((v - V(1., 0., 0.)).len() < 1e-12, "{v:?}");
        let v = c.push(V(0., 1., 0.), 0., FRONT).unwrap();
        assert!((v - FRONT).len() < 1e-12, "{v:?}");
    }

    #[test]
    fn a_clear_arm_and_a_held_contact_stay_untouched() {
        for (elbow, wrist, locked) in [
            ([0.25, 1.15, -0.05], [0.25, 1.0, 0.2], false),
            // the locked wrist rests in the torso, the rest of the arm is outside
            ([0.3, 1.2, 0.1], [0.07, 1.2, 0.07], true),
        ] {
            let (m, body) = rig(1., elbow, wrist);
            let mut pose = m.rest.clone();
            protect(
                &m,
                &body,
                &mut pose,
                [locked; 2],
                [false; 2],
                &Default::default(),
            );
            for (a, b) in pose.iter().zip(&m.rest) {
                assert_eq!((a.t.a(), a.q.a()), (b.t.a(), b.q.a()));
            }
        }
    }

    #[test]
    fn a_free_hand_leaves_the_torso_and_the_head_at_any_scale() {
        for k in [1., 100.] {
            for (elbow, wrist) in [
                ([0.3, 1.15, 0.05], [0.05, 1.2, 0.05]),
                ([0.35, 1.6, 0.05], [0.03, 1.72, 0.05]),
            ] {
                let (m, body) = rig(k, elbow, wrist);
                let mut pose = m.rest.clone();
                assert!(inside(&m, &body, &pose, WRIST));
                protect(
                    &m,
                    &body,
                    &mut pose,
                    [false; 2],
                    [false; 2],
                    &Default::default(),
                );
                assert!(!inside(&m, &body, &pose, WRIST), "scale {k}, {wrist:?}");
            }
        }
    }

    #[test]
    fn a_locked_wrist_holds_while_its_elbow_leaves_the_torso() {
        for k in [1., 100.] {
            let (m, body) = rig(k, [0.05, 1.2, 0.05], [0.2, 1.0, 0.2]);
            let mut pose = m.rest.clone();
            assert!(inside(&m, &body, &pose, ELBOW));
            protect(
                &m,
                &body,
                &mut pose,
                [true; 2],
                [false; 2],
                &Default::default(),
            );
            assert!(!inside(&m, &body, &pose, ELBOW));
            let (was, now) = (m.world(&m.rest)[WRIST], m.world(&pose)[WRIST]);
            assert!((now.1 - was.1).len() < 1e-6 * k, "{:?}", now.1);
            assert!(now.decomp().q.dot(was.decomp().q).abs() > 1. - 1e-9);
        }
    }
}
