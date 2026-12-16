//! Knee flexion has a sign. Swing a backward-bent knee to the pelvis front,
//! keeping hip, ankle position and foot world rotation.
use super::elbow::lateral;
use crate::{
    body::{Body, Plan},
    kinematics::ik,
    math::*,
    model::Model,
};

pub(super) fn apply(m: &Model, b: &Body, p: &mut [Tr]) {
    if b.plan != Plan::Biped {
        return;
    }
    let w = m.world(p);
    let front = b.pelvis.map_or(b.frame.front, |i| b.carried(m, &w, i)[0]);
    for leg in b.legs.iter().flatten() {
        let Some(ids) = leg.chain() else { continue };
        let [s, k, goal] = ids.map(|i| w[i].1);
        let ray = (goal - s).unit();
        let bend = lateral(k - s, ray);
        let guide = lateral(front, ray);
        // Straight leg, or the leg points along the front: no bend plane to judge.
        if ray.len() < 0.5 || bend.len() < (k - s).len() * 0.02 || guide.len() < 1e-3 {
            continue;
        }
        // Walking knees sit forward or near-sideways; only a clear reversal is fixed.
        if bend.unit().dot(guide.unit()) > -0.25 {
            continue;
        }
        // tip None: ik keeps the foot's world rotation and lands on the same ankle point.
        ik(m, p, ids, goal, guide.unit(), true);
    }
}
