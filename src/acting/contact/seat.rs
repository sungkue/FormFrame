use crate::{
    body::Body,
    kinematics::{ik, turn},
    math::{M, Q, Tr, V},
    model::Model,
};

/// The seat is a world-space point on the support surface. Preserve ankle
/// targets from the incoming pose, so actor placement and rig units cancel.
pub(super) fn sit(m: &Model, body: &Body, pose: &mut [Tr], place: M, seat: V, weight: f64) {
    let weight = weight.clamp(0., 1.);
    if weight == 0. {
        return;
    }
    let (Some(hips), [Some(left), Some(right)]) = (
        body.pelvis,
        body.legs.each_ref().map(|leg| leg.as_ref()?.chain()),
    ) else {
        return;
    };
    let w = m.world(pose);
    let up = place.inv_dir(V::Y).unit();
    let thighs = [left, right];
    // Allow for rigs with the pelvis origin above or below the hip sockets.
    let clearance = thighs
        .iter()
        .map(|&[hip, knee, _]| (w[hip].1 - w[knee].1).len() * 0.16 + (w[hips].1 - w[hip].1).dot(up))
        .sum::<f64>()
        * 0.5;
    let target = place.inv_dir(seat - place.1) + up * clearance;
    let shift = (target - w[hips].1) * weight;
    let local = m.parent[hips].map_or(shift, |p| w[p].inv_dir(shift));
    pose[hips].t = pose[hips].t + local;

    let [facing, _, _] = body.carried(m, &w, hips);
    let forward = (facing - up * facing.dot(up)).unit();
    if let Some(&spine) = body.spine.first() {
        // Shift the chest over the feet in transit, relax once seated.
        let lean = weight * (0.10 + 1.25 * (1. - weight));
        turn(m, pose, &w, spine, Q::arc(up, (up + forward * lean).unit()));
    }
    for leg in thighs {
        ik(m, pose, leg, w[leg[2]].1, forward, true);
    }
}
