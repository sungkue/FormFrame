//! Elbow flexion has a sign. A cone limit alone admits the mirror pose.
use super::Profile;
use crate::{
    body::{Body, Plan},
    kinematics::{axis, turn},
    math::*,
    model::{Model, World},
};

pub(super) fn lateral(v: V, axis: V) -> V {
    v - axis * v.dot(axis)
}

/// Flexor direction in the bind upper-arm frame. Prefer a pre-bent bind
/// pose and use the character's forward direction on straight T/A rigs.
pub(super) fn bind(b: &Body, w: &World, ids: [usize; 3]) -> V {
    let [s, e, h] = ids.map(|i| w[i].1);
    let d = (e - s).unit();
    let bend = lateral((h - e).unit(), d);
    let front = lateral(b.frame.front, d);
    let tangent = if bend.len() > 0.1 && bend.dot(front) >= 0. {
        bend
    } else {
        front
    };
    w[ids[0]].decomp().q.inv().rot(tangent.unit())
}

pub(super) fn pole(m: &Model, b: &Body, w: &World, side: usize) -> V {
    let [front, right, up] = b
        .chest
        .or(b.pelvis)
        .map_or([b.frame.front, b.frame.right, b.frame.up], |i| {
            b.carried(m, w, i)
        });
    let out = if side == 0 { -right } else { right };
    (out - front - up * 1.6).unit()
}

/// Stabilize the bend plane after contact IK. Rotate the upper arm around
/// its own axis to carry its flexion axis with it, counter-rotating the
/// lower arm so the world hand transform is unchanged.
pub(super) fn finish(
    m: &Model,
    b: &Body,
    p: &mut [Tr],
    profile: &Profile,
    locks: [bool; 2],
    skip: [bool; 2],
) {
    if b.plan != Plan::Biped {
        return;
    }
    let mut w = m.world(p);
    for side in 0..2 {
        if skip[side] {
            continue;
        }
        let Some(ids) = b.arms[side].as_ref().and_then(|l| l.chain()) else {
            continue;
        };
        let [a, e, h] = ids;
        let [s, mid, goal] = ids.map(|i| w[i].1);
        let ray = (goal - s).unit();
        let old = lateral(mid - s, ray);
        if old.len() < (mid - s).len() * 0.01 || ray.len() < 0.5 {
            continue;
        }
        let guide = lateral(pole(m, b, &w, side), ray);
        if !locks[side] && guide.len() > 1e-4 {
            let cos = old.unit().dot(guide.unit());
            if cos < 0.5 {
                let u = ((0.5 - cos) * 2.).clamp(0., 1.);
                let steer = old.unit().lerp(guide.unit(), u * u * (3. - 2. * u));
                crate::kinematics::ik(m, p, ids, goal, steer, true);
                w = m.world(p);
            }
        }
        let upper = (w[e].1 - w[a].1).unit();
        let flex = lateral(w[h].1 - w[e].1, upper).unit();
        let local = lateral(w[a].decomp().q.rot(profile.flex[side]), upper).unit();
        if flex.len() < 0.5 || local.len() < 0.5 || local.dot(flex) > 0.999999 {
            continue;
        }
        let q = w[e].decomp().q;
        let roll = local.cross(flex).dot(upper).atan2(local.dot(flex));
        turn(m, p, &w, a, axis(upper, roll.to_degrees()));
        if m.parent[e] == Some(a) {
            let root = p[a].mat();
            w[a] = m.parent[a].map_or(root, |i| w[i].mul(root));
            w[e] = w[a].mul(p[e].mat());
        } else {
            w = m.world(p);
        }
        turn(m, p, &w, e, q * w[e].decomp().q.inv());
    }
}
