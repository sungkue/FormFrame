//! Shared hand target for two actors touching hands.
use crate::math::V;

/// Contact slack in metres; absorbs rounding at the reach limit.
const EPS: f64 = 1e-9;

/// Hand targets `(for a, for b)`. Both are the reachable point nearest `preferred`, or the
/// closest points of the two reach spheres when the actors stand too far apart.
/// shortcut: reach is a solid ball, add an inner radius if elbows must not fold fully.
pub(super) fn meeting(a: V, b: V, ra: f64, rb: f64, preferred: V) -> (V, V) {
    let axis = b - a;
    let d = axis.len();
    let n = axis.unit();
    if d > ra + rb {
        return (a + n * ra, b - n * rb);
    }

    // A projection onto one ball that also lies in the other is optimal for both.
    let clamp = |c: V, r: f64| {
        let v = preferred - c;
        c + v * (r / v.len().max(1e-15)).min(1.)
    };
    let pa = clamp(a, ra);
    if (pa - b).len() <= rb + EPS {
        return (pa, pa);
    }
    let pb = clamp(b, rb);
    if (pb - a).len() <= ra + EPS {
        return (pb, pb);
    }

    // Both limits bind: take the nearest point on the circle where the spheres cross.
    // Here d > 0, since for concentric balls the smaller one's projection returned above.
    let x = ((d * d + ra * ra - rb * rb) / (2. * d)).clamp(-ra, ra);
    let centre = a + n * x;
    let v = preferred - centre;
    let radial = v - n * v.dot(n);
    let dir = if radial.len() > EPS {
        radial.unit()
    } else {
        n.perp()
    };
    let p = centre + dir * (ra * ra - x * x).max(0.).sqrt();
    (p, p)
}

#[cfg(test)]
mod tests {
    use super::*;

    const O: V = V(0., 0., 0.);

    fn check(b: V, ra: f64, rb: f64, preferred: V, want: (V, V)) {
        // Offset the scene so nothing depends on the world origin.
        let o = V(12., -3., 40.);
        let (pa, pb) = meeting(o, o + b, ra, rb, o + preferred);
        assert!((pa - o - want.0).len() < 1e-6, "a: {pa:?}");
        assert!((pb - o - want.1).len() < 1e-6, "b: {pb:?}");
    }

    fn check_shared(b: V, ra: f64, rb: f64, preferred: V, want: V) {
        check(b, ra, rb, preferred, (want, want));
    }

    #[test]
    fn keeps_a_preferred_point_both_can_reach() {
        let p = V(3., 1., -1.);
        check_shared(V(6., 0., 0.), 5., 5., p, p);
    }

    #[test]
    fn clamps_to_the_arm_that_limits_reach() {
        let b = V(6., 0., 0.);
        check_shared(b, 5., 5., V(10., 0., 0.), V(5., 0., 0.));
        check_shared(b, 5., 5., V(-4., 0., 0.), V(1., 0., 0.));
    }

    #[test]
    fn uses_the_crossing_circle_when_both_arms_are_extended() {
        let b = V(6., 0., 0.);
        check_shared(b, 5., 5., V(3., 10., 0.), V(3., 4., 0.));
        check_shared(b, 5., 5., V(3., 0., -10.), V(3., 0., -4.));
    }

    #[test]
    fn separated_actors_reach_towards_each_other() {
        check(
            V(10., 0., 0.),
            2.,
            3.,
            V(5., 8., 0.),
            (V(2., 0., 0.), V(7., 0., 0.)),
        );
    }

    #[test]
    fn handles_degenerate_spheres() {
        // Just touching.
        check_shared(V(2., 0., 0.), 1., 1., V(1., 5., 0.), V(1., 0., 0.));
        // One inside the other.
        check_shared(V(1., 0., 0.), 5., 1., V(9., 0., 0.), V(2., 0., 0.));
        // Same centre, equal and unequal reach.
        check_shared(O, 1., 1., V(0., 3., 0.), V(0., 1., 0.));
        check_shared(O, 2., 1., V(0., 3., 0.), V(0., 1., 0.));
        // Zero reach.
        check_shared(O, 0., 0., O, O);
    }

    #[test]
    fn no_shared_point_is_nearer_to_preferred() {
        let (b, ra, rb) = (V(0.7, 0.2, -0.3), 0.6, 0.5);
        let grid = |i: i32| f64::from(i) * 0.1;
        for preferred in [V(0.4, 0.9, 0.1), V(-1., 0.3, 0.5), V(1.5, -0.4, -0.9)] {
            let (p, q) = meeting(O, b, ra, rb, preferred);
            assert!((p - q).len() < 1e-12);
            assert!(p.len() <= ra + 1e-6 && (p - b).len() <= rb + 1e-6);
            let best = (p - preferred).len();
            for x in -12..=12 {
                for y in -12..=12 {
                    for z in -12..=12 {
                        let s = V(grid(x), grid(y), grid(z));
                        if s.len() <= ra && (s - b).len() <= rb {
                            assert!((s - preferred).len() >= best - 1e-6, "{s:?}");
                        }
                    }
                }
            }
        }
    }
}
