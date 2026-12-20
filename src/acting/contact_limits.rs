//! Bind-relative rotational envelopes for cinematic bipeds. The angle pairs below
//! are animation defaults in degrees, not medical measurements. Contact IK runs last.
use crate::{
    body::{Body, Plan},
    kinematics::axis,
    math::{Q, Tr, V},
    model::Model,
};

pub(super) const WRIST_SWING: f64 = 75.;

pub(in crate::acting) fn reachable_tangent(reach: V, tangent: V) -> bool {
    reach.unit().dot(tangent.unit()).abs() >= WRIST_SWING.to_radians().cos()
}
#[test]
fn automatic_loop_requires_a_reachable_tangent() {
    let reach = V(0., 0., 1.);
    assert!(!reachable_tangent(reach, V::Y));
    assert!(reachable_tangent(reach, -reach));
    assert!(!reachable_tangent(reach, V::default()));
}
/// Contact IK may replace the orientation after the bind-relative limits ran.
/// Clamp only the excess swing, preserving the solver's roll.
pub(super) fn wrist(orientation: Q, fingers: V, forearm: V) -> Q {
    let limit = WRIST_SWING.to_radians();
    let fore = forearm.unit();
    if fingers.len() < 0.5 || fore.len() < 0.5 {
        return orientation;
    }
    let dot = fore.dot(fingers.unit()).clamp(-1., 1.);
    if dot >= limit.cos() {
        return orientation;
    }
    Q::default().slerp(Q::arc(fingers.unit(), fore), 1. - limit / dot.acos()) * orientation
}
#[test]
fn final_contact_cannot_reverse_a_wrist() {
    for sign in [-1., 1.] {
        let forward = V(0., 0., 1.);
        for angle in [0., 38., 75., 120., 179., 180.] {
            let q = axis(V::Y, angle * sign);
            let corrected = wrist(q, q.rot(forward), forward);
            let bend = corrected
                .rot(forward)
                .dot(forward)
                .clamp(-1., 1.)
                .acos()
                .to_degrees();
            assert!(
                (bend - angle.min(WRIST_SWING)).abs() < 1e-5,
                "{angle}: {bend}"
            );
        }
    }
}

/// Shortest swing followed by twist about the bind bone. Only rebuild a
/// quaternion when outside the cone, so in-range poses survive bit for bit.
fn constrain(bind: Q, pose: Q, direction: V, swing: f64, twist: f64) -> Q {
    let d = bind.inv() * pose;
    let d = if d.1 < 0. { Q(-d.0, -d.1) } else { d };
    let a = direction.unit();
    if a.dot(a) < 0.99 {
        return pose;
    }
    let projection = d.0.dot(a);
    let t2 = d.1 * d.1 + projection * projection;
    let max_s = (0.5 * swing.to_radians()).cos();
    let max_t = (0.5 * twist.to_radians()).cos();
    let excess_s = t2 < max_s * max_s;
    let excess_t = d.1 * d.1 < t2 * max_t * max_t;
    if !excess_s && !excess_t {
        return pose;
    }
    let t = Q(a * projection, d.1).unit();
    let s = d * t.inv();
    let s = if excess_s { axis(s.0.unit(), swing) } else { s };
    let t = if excess_t {
        axis(a, twist * projection.signum())
    } else {
        t
    };
    (bind * s * t).unit()
}

/// Torso envelope: elliptical swing with separate flexion (toward `front`) and
/// extension caps, symmetric lateral bend, and a twist cap. Axes are bind-local.
fn directional(bind: Q, pose: Q, along: V, front: V, [flex, ext, lat, twist]: [f64; 4]) -> Q {
    let a = along.unit();
    let f = front - a * front.dot(a);
    if a.dot(a) < 0.99 || f.dot(f) < 1e-6 {
        return constrain(bind, pose, along, flex.max(ext).max(lat), twist);
    }
    let f = f.unit();
    let flex_axis = a.cross(f); // positive rotation tips the bone toward front
    let d = bind.inv() * pose;
    let d = if d.1 < 0. { Q(-d.0, -d.1) } else { d };
    let proj = d.0.dot(a);
    let n = (d.1 * d.1 + proj * proj).sqrt();
    let t = if n > 1e-12 {
        Q(a * (proj / n), d.1 / n)
    } else {
        Q::default()
    };
    let s = d * t.inv();
    let sin = s.0.len();
    let theta = 2. * sin.atan2(s.1).to_degrees();
    let dir = if sin > 1e-12 {
        s.0 * (1. / sin)
    } else {
        flex_axis
    };
    let x = theta * dir.dot(flex_axis);
    let y = theta * dir.dot(f);
    let e = (x / if x >= 0. { flex } else { ext }).powi(2) + (y / lat).powi(2);
    let tw = 2. * proj.atan2(d.1).to_degrees();
    if e <= 1. && tw.abs() <= twist {
        return pose;
    }
    let s = if e > 1. {
        axis(dir, theta / e.sqrt())
    } else {
        s
    };
    let t = if tw.abs() > twist {
        axis(a, twist * tw.signum())
    } else {
        t
    };
    (bind * s * t).unit()
}

/// Follow intermediate helper joints without evaluating or allocating a world pose.
fn along(m: &Model, i: usize, child: Option<usize>) -> V {
    if let Some(mut j) = child {
        let mut offset = V::default();
        while j != i {
            let Some(parent) = m.parent[j] else { break };
            offset = m.rest[j].mat().pt(offset);
            if parent == i && offset.dot(offset) > 0. {
                return offset;
            }
            j = parent;
        }
    }
    // Terminal joints (e.g. no toe/finger bones) inherit the incoming axis.
    m.rest[i].q.inv().rot(m.rest[i].t)
}

pub(super) fn apply(m: &Model, b: &Body, p: &mut [Tr], locked: [bool; 2]) {
    if b.plan != Plan::Biped {
        return;
    }
    // [flexion, extension, lateral, twist]; the largest swing matches the old symmetric cap.
    let mut envelope = |i: usize, child: Option<usize>, lim: [f64; 4]| {
        let bind = m.rest[i].q;
        let q = p[i].q;
        if q.dot(bind).abs()
            >= (0.5 * lim.iter().fold(180., |a: f64, &b| a.min(b)).to_radians()).cos()
        {
            return;
        }
        // Parent rest chain only, then into this joint's bind space.
        let mut w = Tr::default().mat();
        let mut j = m.parent[i];
        while let Some(k) = j {
            w = m.rest[k].mat().mul(w);
            j = m.parent[k];
        }
        let front = bind.inv().rot(w.inv_dir(b.frame.front));
        p[i].q = directional(bind, q, along(m, i, child), front, lim);
    };
    let neck = b.neck.first().copied().or(b.head);
    if !locked.contains(&true) {
        for (k, &i) in b.spine.iter().enumerate() {
            if Some(i) != b.chest && Some(i) != b.pelvis {
                envelope(
                    i,
                    b.spine.get(k + 1).copied().or(b.chest).or(neck),
                    [40., 25., 30., 35.],
                );
            }
        }
        if let Some(i) = b.chest.filter(|&i| Some(i) != b.pelvis) {
            envelope(i, neck, [50., 30., 35., 55.]);
        }
    }
    for (k, &i) in b.neck.iter().enumerate() {
        envelope(
            i,
            b.neck.get(k + 1).copied().or(b.head),
            [45., 55., 45., 65.],
        );
    }
    if let Some(i) = b.head {
        envelope(i, None, [50., 65., 45., 85.]);
    }
    for (side, lock) in locked.into_iter().enumerate() {
        if !lock && let Some(arm) = &b.arms[side] {
            if let Some(i) = arm.girdle {
                envelope(i, arm.upper, [48., 38., 45., 45.]);
            }
            if let Some(i) = arm.upper {
                envelope(i, arm.lower, [168., 100., 165., 135.]);
            }
            if let Some(i) = arm.lower {
                envelope(i, Some(arm.end), [155., 155., 155., 100.]);
            }
            envelope(arm.end, None, [WRIST_SWING, 70., 35., 45.]);
        }
        if let Some(leg) = &b.legs[side] {
            if let Some(i) = leg.upper {
                envelope(i, leg.lower, [140., 70., 70., 70.]);
            }
            if let Some(i) = leg.lower {
                envelope(i, Some(leg.end), [160., 160., 160., 40.]);
            }
            envelope(leg.end, None, [50., 45., 40., 40.]);
        }
    }
}

// Share excess axial rotation with the forearm after contact IK. Opposite
// rotations about the same segment leave the wrist target and palm unchanged.
pub(super) fn distribute(m: &Model, b: &Body, p: &mut [Tr], protected: [bool; 2]) {
    if b.plan != Plan::Biped {
        return;
    }
    for (side, arm) in b.arms.iter().enumerate() {
        let Some([_, e, h]) = arm.as_ref().and_then(|a| a.chain()) else {
            continue;
        };
        if protected[side] || m.parent[h] != Some(e) {
            continue;
        }
        // A non-uniformly scaled parent does not commute with the counter-roll.
        let scale = p[e].s;
        if (scale.0 - scale.1).abs() + (scale.1 - scale.2).abs() > 1e-6 {
            continue;
        }
        let a = p[h].t.unit();
        if a.len() < 0.99 {
            continue;
        }
        let twist = |d: Q| {
            let d = if d.1 < 0. { Q(-d.0, -d.1) } else { d };
            2. * d.0.dot(a).atan2(d.1).to_degrees()
        };
        let fore = twist(m.rest[e].q.inv() * p[e].q);
        let wrist = twist(p[h].q * m.rest[h].q.inv());
        let sum = (fore + wrist + 180.).rem_euclid(360.) - 180.;
        let target = fore.clamp(
            (sum - 45.).clamp(-100., 100.),
            (sum + 45.).clamp(-100., 100.),
        );
        if (target - fore).abs() < 1e-7 {
            continue;
        }
        let q = axis(a, target - fore);
        p[e].q = (p[e].q * q).unit();
        p[h].q = (q.inv() * p[h].q).unit();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn separate_caps_in_rolled_bind_space_and_unchanged_authored_rotations() {
        let bind = axis(V(1., 0., 0.), 37.);
        let n = V(1., 0., 1.).unit();
        for sign in [-1., 1.] {
            let q = bind * axis(V::Y, sign * 115.) * axis(n, sign * 90.);
            let expected = bind * axis(V::Y, sign * 75.) * axis(n, sign * 45.);
            for p in [q, Q(-q.0, -q.1)] {
                let c = constrain(bind, p, n, 75., 45.);
                assert!(c.dot(expected).abs() > 1. - 1e-10);
                assert!(constrain(bind, c, n, 75., 45.).dot(c).abs() > 1. - 1e-10);
            }
            let small = bind * axis(V::Y, 60.) * axis(n, sign * 34.);
            assert_eq!(constrain(bind, small, n, 75., 45.).a(), small.a());
        }
    }

    #[test]
    fn torso_flexion_and_extension_caps_differ_in_rolled_bind_space() {
        let bind = axis(V(1., 0., 0.), 37.);
        let lim = [45., 55., 40., 65.];
        // Bind-local bone +Y, front +Z, so flexion is +X and extension -X.
        let (x, z) = (V(1., 0., 0.), V(0., 0., 1.));
        let run = |deg: f64| directional(bind, bind * axis(x, deg), V::Y, z, lim);
        for (deg, want) in [(60., 45.), (-70., -55.)] {
            assert!(run(deg).dot(bind * axis(x, want)).abs() > 1. - 1e-10);
        }
        let ok = bind * axis(x, -50.) * axis(V::Y, 60.);
        assert_eq!(directional(bind, ok, V::Y, z, lim).a(), ok.a());
        let twisted = directional(bind, bind * axis(V::Y, -90.), V::Y, z, lim);
        assert!(twisted.dot(bind * axis(V::Y, -65.)).abs() > 1. - 1e-10);
    }

    #[test]
    fn half_turn_and_zero_length_are_finite() {
        let q = Q(V(1., 0., 0.), 0.);
        let limited = constrain(Q::default(), q, V::Y, 75., 45.);
        assert!(limited.dot(axis(q.0, 75.)).abs() > 1. - 1e-10);
        assert_eq!(
            constrain(Q::default(), q, V::default(), 75., 45.).a(),
            q.a()
        );
    }
}
