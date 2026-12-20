//! Upper-body recoil when a contact stops the actor: the spine and chest lean along the push.
use crate::{
    body::Body,
    kinematics::{axis, turn},
    math::*,
    model::Model,
};

const G: f64 = 9.81;
/// Pushes up to this speed (m/s) are ignored; the response grows from zero above it.
const DEAD_SPEED: f64 = 0.05;
/// Share of the balance-recovery shift (speed / pendulum rate) the torso shows.
const GAIN: f64 = 0.1;
/// Largest total lean in radians.
const MAX_TILT: f64 = 0.1;
/// Share of the free support margin the lean may use.
const MARGIN_USE: f64 = 0.5;
/// Sole reach around an ankle or toe bone, as a fraction of the balance height.
const SOLE: f64 = 0.08;
/// A foot raised by this fraction of the balance height carries no support.
const LIFT: f64 = 0.1;

/// Leans the spine and chest along `push`, the horizontal velocity change (model space, m/s) a
/// contact gave the actor. The lean stays inside the support base; the feet never move.
// shortcut: trunk bones that carry a foot are skipped, so a quadruped does not react; re-solve its
// front legs with IK when it has to.
pub(super) fn react(m: &Model, body: &Body, pose: &mut [Tr], push: V) {
    let up = body.frame.up;
    let side = up.cross(push);
    let speed = side.len();
    if !speed.is_finite() || speed <= DEAD_SPEED {
        return;
    }
    let side = side * (1. / speed);
    let dir = side.cross(up);

    let limbs = body.contact_limbs();
    let carries_foot = |bone: usize| {
        limbs
            .iter()
            .any(|l| std::iter::successors(Some(l.end), |&i| m.parent[i]).any(|i| i == bone))
    };
    let bones: Vec<usize> = body
        .spine
        .iter()
        .copied()
        .chain(body.chest.filter(|c| !body.spine.contains(c)))
        .filter(|&b| !carries_foot(b))
        .collect();
    let (Some(pelvis), Some(&first), Some(&last)) = (body.pelvis, bones.first(), bones.last())
    else {
        return;
    };

    let w = m.world(pose);
    let center = w[pelvis].1.lerp(w[last].1, 0.5);
    let w = &w;
    let feet = {
        |along: V| {
            limbs.iter().map(move |l| {
                let end = w[l.end].1.dot(along);
                (end, l.toe.map_or(end, |t| w[t].1.dot(along)))
            })
        }
    };
    let low = feet(up).fold(f64::INFINITY, |a, (e, t)| a.min(e).min(t));
    let height = center.dot(up) - low;
    if !height.is_finite() || height <= 1e-6 {
        return;
    }
    // a lifting foot fades out of the support, so the lean does not pop at foot-off
    let margin = feet(up)
        .zip(feet(dir))
        .map(|((e, t), (end, toe))| {
            let planted = (1. - (e.min(t) - low) / (LIFT * height)).max(0.);
            planted * (end.max(toe) + SOLE * height - center.dot(dir))
        })
        .fold(0., f64::max);
    if margin <= 0. {
        return;
    }

    let top = body.head.unwrap_or(last);
    let lever = ((w[top].1 - w[first].1).len() * 0.5).max(0.2 * height);
    let limit = MAX_TILT.min(MARGIN_USE * margin / lever);
    let shift = GAIN * (speed - DEAD_SPEED) * (height / G).sqrt();
    let tilt = limit * (shift / (lever * limit)).tanh();
    let share = axis(side, tilt.to_degrees() / bones.len() as f64);
    // every turn shares one world axis, so the world taken before the first turn serves them all
    for &b in &bones {
        turn(m, pose, w, b, share);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        body::{Limb, Src},
        json::J,
    };

    const SPINE: usize = 1;
    const CHEST: usize = 2;
    const THIGH_L: usize = 4;
    const THIGH_R: usize = 8;
    const BACK: V = V(0., 0., -1.4);

    /// A 1.7 m biped facing +Z.
    fn rig() -> (Model, Body) {
        let nodes = [
            ("pelvis", None, V(0., 1., 0.)),
            ("spine", Some(0), V(0., 1.15, 0.)),
            ("chest", Some(1), V(0., 1.4, 0.)),
            ("head", Some(2), V(0., 1.65, 0.)),
            ("thigh.L", Some(0), V(0.1, 0.95, 0.)),
            ("shin.L", Some(4), V(0.1, 0.5, 0.)),
            ("foot.L", Some(5), V(0.1, 0.08, 0.)),
            ("toe.L", Some(6), V(0.1, 0., 0.15)),
            ("thigh.R", Some(0), V(-0.1, 0.95, 0.)),
            ("shin.R", Some(8), V(-0.1, 0.5, 0.)),
            ("foot.R", Some(9), V(-0.1, 0.08, 0.)),
            ("toe.R", Some(10), V(-0.1, 0., 0.15)),
        ];
        let m = Model {
            deps: vec![],
            doc: J::Null,
            bin: vec![],
            names: nodes.iter().map(|n| n.0.to_string()).collect(),
            parent: nodes.iter().map(|n| n.1).collect(),
            order: (0..nodes.len()).collect(),
            rest: nodes
                .iter()
                .map(|n| Tr {
                    t: n.2 - n.1.map_or(V::default(), |p: usize| nodes[p].2),
                    ..Default::default()
                })
                .collect(),
            meshes: vec![],
        };
        let leg = |k: usize| {
            Some(Limb {
                girdle: None,
                upper: Some(k),
                lower: Some(k + 1),
                end: k + 2,
                toe: Some(k + 3),
                src: Src::Names,
            })
        };
        let body = Body {
            pelvis: Some(0),
            spine: vec![SPINE],
            chest: Some(CHEST),
            head: Some(3),
            legs: [leg(THIGH_L), leg(THIGH_R)],
            ..Default::default()
        };
        (m, body)
    }

    fn reacted(m: &Model, body: &Body, pose: &[Tr], push: V) -> Vec<Tr> {
        let mut out = pose.to_vec();
        react(m, body, &mut out, push);
        out
    }

    /// Where `bone`'s turn between the two poses takes the up vector.
    fn lean(m: &Model, before: &[Tr], after: &[Tr], bone: usize) -> V {
        let q = |p: &[Tr]| m.world(p)[bone].decomp().q;
        (q(after) * q(before).inv()).rot(V::Y)
    }

    fn back_angle(m: &Model, before: &[Tr], after: &[Tr], bone: usize) -> f64 {
        let v = lean(m, before, after, bone);
        (-v.2).atan2(v.1)
    }

    fn same(a: &[Tr], b: &[Tr]) -> bool {
        a.iter()
            .zip(b)
            .all(|(a, b)| a.q.a() == b.q.a() && a.t.a() == b.t.a())
    }

    #[test]
    fn small_or_invalid_pushes_leave_the_pose() {
        let (m, body) = rig();
        for push in [
            V::default(),
            V(0.03, 0., -0.03),
            V(0., 5., 0.),
            V(f64::NAN, 0., 0.),
            V(f64::INFINITY, 0., 0.),
        ] {
            assert!(
                same(&m.rest, &reacted(&m, &body, &m.rest, push)),
                "{push:?}"
            );
        }
    }

    #[test]
    fn lean_follows_the_push_and_is_shared_along_the_trunk() {
        let (m, body) = rig();
        let mut pose = m.rest.clone();
        pose[SPINE].q = axis(V::Y, 30.);
        pose[CHEST].q = axis(V(1., 0., 0.), 10.);
        let out = reacted(&m, &body, &pose, BACK);
        let [spine, chest] = [SPINE, CHEST].map(|b| back_angle(&m, &pose, &out, b));
        assert!(spine > 0.01, "{spine}");
        assert!((chest - 2. * spine).abs() < 1e-9, "{spine} {chest}");

        let v = lean(&m, &pose, &reacted(&m, &body, &pose, V(1., 0., -1.)), CHEST);
        assert!(v.0 > 0.01 && (v.0 + v.2).abs() < 1e-9, "{v:?}");
    }

    #[test]
    fn lean_grows_with_the_push_up_to_the_limit() {
        let (m, body) = rig();
        let angles = [0.1, 0.4, 1.4, 100.].map(|s| {
            let out = reacted(&m, &body, &m.rest, V(0., 0., -s));
            back_angle(&m, &m.rest, &out, CHEST)
        });
        assert!(angles[0] > 0. && angles.is_sorted(), "{angles:?}");
        assert!(angles[3] <= MAX_TILT + 1e-9, "{angles:?}");
    }

    #[test]
    fn feet_and_pelvis_stay_in_place() {
        let (m, body) = rig();
        let out = reacted(&m, &body, &m.rest, BACK);
        let (a, b) = (m.world(&m.rest), m.world(&out));
        for i in std::iter::once(0).chain(THIGH_L..12) {
            assert!((a[i].1 - b[i].1).len() < 1e-12, "{}", m.names[i]);
        }
    }

    #[test]
    fn lean_stops_at_the_edge_of_the_planted_feet() {
        let (m, body) = rig();
        // the body sits 0.2 m behind both feet
        let mut pose = m.rest.clone();
        pose[0].t.2 -= 0.2;
        pose[THIGH_L].t.2 += 0.2;
        pose[THIGH_R].t.2 += 0.2;
        assert!(same(&pose, &reacted(&m, &body, &pose, BACK)));
        assert!(!same(&pose, &reacted(&m, &body, &pose, -BACK)));

        // a foot planted behind the body supports it, a raised one does not
        pose[THIGH_R].t.2 -= 0.3;
        assert!(!same(&pose, &reacted(&m, &body, &pose, BACK)));
        pose[THIGH_R].t.1 += 0.2;
        assert!(same(&pose, &reacted(&m, &body, &pose, BACK)));
    }

    #[test]
    fn a_trunk_that_carries_a_foot_or_has_none_is_left_alone() {
        let (mut m, mut body) = rig();
        m.parent[THIGH_L] = Some(CHEST);
        assert!(same(&m.rest, &reacted(&m, &body, &m.rest, BACK)));
        body.legs = [None, None];
        assert!(same(&m.rest, &reacted(&m, &body, &m.rest, BACK)));
    }
}
