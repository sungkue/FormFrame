//! Reach the free hand to the opposite side of a rigid two-hand carry.
use super::{elbow, limits, profile::Palm};
use crate::{
    body::Body,
    kinematics::{axis, solve_prepared, turn},
    math::*,
    model::Model,
};

/// Signed half-axis toward the supporting shoulder. Ignore the sign of the
/// underlying box basis so mirrored props have the same physical contacts.
pub(in crate::acting) fn face(axes: [V; 3], across: V) -> Option<V> {
    let a = axes.into_iter().filter(|a| a.len() > 1e-9).max_by(|a, b| {
        a.unit()
            .dot(across)
            .abs()
            .total_cmp(&b.unit().dot(across).abs())
    })?;
    let d = a.dot(across);
    (d.abs() > 1e-12).then_some(a * d.signum())
}

#[allow(clippy::too_many_arguments)]
pub(super) fn apply(
    m: &Model,
    b: &Body,
    p: &mut [Tr],
    primary: usize,
    weight: f64,
    centre: V,
    axes: [V; 3],
    palm: Palm,
) {
    if primary > 1
        || !weight.is_finite()
        || weight <= 0.
        || palm.inward.len() < 0.5
        || palm.along.len() < 0.5
    {
        return;
    }
    let side = 1 - primary;
    let Some(ids) = b.arms[side].as_ref().and_then(|a| a.chain()) else {
        return;
    };
    let Some(main) = b.arms[primary].as_ref().and_then(|a| a.chain()) else {
        return;
    };
    if ids.iter().any(|i| main.contains(i)) {
        return;
    }
    let [shoulder, elbow_id, hand] = ids;
    let mut world = m.world(p);
    let shoulder_pos = world[shoulder].1;
    let Some(offset) = face(axes, shoulder_pos - world[main[0]].1) else {
        return;
    };
    let normal = offset.unit();
    let tangent = elbow::lateral(centre - shoulder_pos, normal).unit();
    if tangent.len() < 0.5 {
        return;
    }
    let weight = weight.min(1.);
    let goal = centre + offset + normal * (palm.thickness * (1. + 4. * weight * (1. - weight)))
        - tangent * palm.length
        - tangent.cross(-normal) * palm.cross;
    let pole = elbow::pole(m, b, &world, side);
    let current = world[elbow_id].1 - shoulder_pos;
    let want = world[hand].1.lerp(goal, weight);
    solve_prepared(
        m,
        p,
        ids,
        want,
        (current.unit().lerp(pole, weight), true),
        Some(V::default()),
        &mut world,
    );

    let q = world[hand].decomp().q;
    let swing = Q::arc(q.rot(palm.along), tangent);
    let inward = swing.rot(q.rot(palm.inward));
    let roll = inward
        .cross(-normal)
        .dot(tangent)
        .atan2(inward.dot(-normal));
    let mut delta = Q::default().slerp(axis(tangent, roll.to_degrees()) * swing, weight);
    let fore = (world[hand].1 - world[elbow_id].1).unit();
    let fingers = delta.rot(q.rot(palm.along));
    delta = limits::wrist(delta, fingers, fore);
    turn(m, p, &world, hand, delta);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reversed_box_basis_keeps_the_supporting_face() {
        let x = V(0.25, 0., 0.);
        for sign in [-1., 1.] {
            let f = face([V::Y, -x, V(0., 0., 0.12)], x * sign).unwrap();
            assert!((f - x * sign).len() < 1e-9);
        }
        assert!(face([V::default(); 3], x).is_none());
    }
}
