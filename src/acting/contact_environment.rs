//! Upright actor cylinder against a static world AABB, resolved in the horizontal (XZ) plane. A body
//! that lies or sits on the box is not upright beside it: the caller leaves those pairs out.

use crate::math::V;

/// Static world AABB of a scene obstacle (`contact_role != "ignore"`).
#[derive(Clone, Debug)]
pub(crate) struct Obstacle {
    pub label: String,
    pub lo: V,
    pub hi: V,
}

/// Gap (m) still counted as touching; absorbs sweep rounding.
const TOUCH: f64 = 1e-9;

/// Vertical lift (m) needed to keep a sphere `(p, r)` above the top face of obstacle `lo..hi`.
///
/// When `from_above` is true (e.g. a hand approaching or withdrawing a prop resting on top of
/// a counter), any penetration below `hi.1 + r` within the horizontal footprint is lifted back
/// onto the top face, even if the unconstrained motion dipped below `lo.1`.
pub(super) fn surface_lift(p: V, r: f64, lo: V, hi: V, from_above: bool) -> f64 {
    if p.0 < lo.0 - r || p.0 > hi.0 + r || p.2 < lo.2 - r || p.2 > hi.2 + r {
        return 0.;
    }
    let top = hi.1 + r;
    if p.1 >= top - TOUCH {
        return 0.;
    }
    if from_above || p.1 > lo.1 - r {
        top - p.1
    } else {
        0.
    }
}

/// Largest vertical lift across `points` against `obstacles`, with the winning obstacle index.
pub(super) fn max_surface_lift(
    points: &[(V, f64)],
    obstacles: &[Obstacle],
    from_above: bool,
) -> (f64, Option<usize>) {
    let mut best = 0.;
    let mut hit = None;
    for (idx, obs) in obstacles.iter().enumerate() {
        for &(p, r) in points {
            let lift = surface_lift(p, r, obs.lo, obs.hi, from_above);
            if lift > best {
                best = lift;
                hit = Some(idx);
            }
        }
    }
    (best, hit)
}

/// Highest obstacle top face supporting `target` (e.g. a prop on a counter or tray).
pub(crate) fn supporting_top(
    target: V,
    obstacles: &[Obstacle],
    margin: f64,
) -> Option<(f64, usize)> {
    obstacles
        .iter()
        .enumerate()
        .filter(|(_, o)| {
            target.0 >= o.lo.0 - margin
                && target.0 <= o.hi.0 + margin
                && target.2 >= o.lo.2 - margin
                && target.2 <= o.hi.2 + margin
                && o.hi.1 <= target.1 + 0.02
                && target.1 - o.hi.1 <= 0.45
        })
        .max_by(|(_, a), (_, b)| a.hi.1.total_cmp(&b.hi.1))
        .map(|(i, o)| (o.hi.1, i))
}

/// Horizontal world offset that moves an actor of radius `r` heading from `prev` to `p` out of the box `lo..hi`.
///
/// The actor is a point swept against the box grown by `r` with rounded corners. It stops at the first contact,
/// slides along it, and a start already inside leaves through the side nearest to `prev`, never the one nearest to `p`.
pub(super) fn push_out(p: V, prev: V, r: f64, lo: V, hi: V) -> V {
    let mut at = V(prev.0, p.1, prev.2);
    // shortcut: 8 passes stop short on long slides round a corner, raise if one frame must travel further.
    for _ in 0..8 {
        let (gap, n) = surface(at, r, lo, hi);
        if gap > TOUCH {
            match sweep(at, p - at, r, lo, hi) {
                Some(t) => at = at.lerp(p, t),
                None => return V::default(),
            }
            continue;
        }
        let into = n.dot(p - at) + gap;
        // The grown box is convex, so everything on the outer side of the contact plane is free.
        if into >= 0. {
            return V::default();
        }
        let next = p - n * into;
        let moved = (next - at).len();
        at = next;
        if moved < TOUCH {
            break;
        }
    }
    at - p
}

/// Signed distance from `at` to the grown box (negative inside) and the outward horizontal normal there.
fn surface(at: V, r: f64, lo: V, hi: V) -> (f64, V) {
    let off = at - nearest(at, lo, hi);
    let dist = off.len();
    if dist > 1e-12 {
        return (dist - r, off * (1. / dist));
    }
    let (depth, n) = [
        (at.0 - lo.0, V(-1., 0., 0.)),
        (hi.0 - at.0, V(1., 0., 0.)),
        (at.2 - lo.2, V(0., 0., -1.)),
        (hi.2 - at.2, V(0., 0., 1.)),
    ]
    .into_iter()
    .fold((f64::INFINITY, V::default()), |best, side| {
        if side.0 < best.0 { side } else { best }
    });
    (-depth - r, n)
}

/// Fraction of the horizontal move `d` at which a point outside the grown box first touches it.
fn sweep(at: V, d: V, r: f64, lo: V, hi: V) -> Option<f64> {
    let (mut enter, mut exit) = (0f64, 1f64);
    for (s, d, lo, hi) in [(at.0, d.0, lo.0, hi.0), (at.2, d.2, lo.2, hi.2)] {
        // A zero `d` yields infinities that keep or reject the whole slab.
        let (a, b) = ((lo - r - s) / d, (hi + r - s) / d);
        enter = enter.max(a.min(b));
        exit = exit.min(a.max(b));
    }
    if enter > exit {
        return None;
    }
    let hit = at + d * enter;
    let corner = nearest(hit, lo, hi);
    let off = hit - corner;
    if off.0 == 0. || off.2 == 0. {
        return Some(enter);
    }
    // Entered through a corner square: only its rounded quarter is solid, and missing it misses the box.
    let m = at - corner;
    let (a, b, c) = (d.dot(d), m.dot(d), m.dot(m) - r * r);
    let disc = b * b - a * c;
    if b >= 0. || disc <= 0. {
        return None;
    }
    let t = (-b - disc.sqrt()) / a;
    (t <= 1.).then_some(t)
}

/// Closest point of the box footprint, at the height of `at`.
fn nearest(at: V, lo: V, hi: V) -> V {
    V(at.0.clamp(lo.0, hi.0), at.1, at.2.clamp(lo.2, hi.2))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Resolved position for a 0.5 m actor against a 2 m box centred on the origin.
    fn resolve(prev: (f64, f64), p: (f64, f64)) -> (f64, f64) {
        let p = V(p.0, 0.1, p.1);
        let prev = V(prev.0, 0.4, prev.1);
        let off = push_out(p, prev, 0.5, V(-1., 0., -1.), V(1., 2., 1.));
        assert_eq!(off.1, 0., "offset must stay horizontal");
        (p.0 + off.0, p.2 + off.2)
    }

    fn assert_at(got: (f64, f64), want: (f64, f64)) {
        let miss = (got.0 - want.0).hypot(got.1 - want.1);
        assert!(miss < 1e-6, "got {got:?}, want {want:?}");
    }

    #[test]
    fn free_moves_are_untouched() {
        assert_at(resolve((-4., 0.), (-3., 0.)), (-3., 0.));
        // Leaving a contact.
        assert_at(resolve((-1.5, 0.), (-2., 0.3)), (-2., 0.3));
        // Standing still in contact.
        assert_at(resolve((-1.5, 0.), (-1.5, 0.)), (-1.5, 0.));
    }

    #[test]
    fn fast_move_cannot_tunnel() {
        assert_at(resolve((-3., 0.), (3., 0.2)), (-1.5, 0.2));
        assert_at(resolve((0.2, 9.), (0., -9.)), (0., 1.5));
    }

    #[test]
    fn contact_keeps_tangential_motion() {
        assert_at(resolve((-1.5, -0.5), (-1.2, 0.5)), (-1.5, 0.5));
    }

    #[test]
    fn corners_are_round() {
        // Cuts the square corner of the grown box but clears the 0.5 m arc.
        assert_at(resolve((-1.9, -1.), (-1., -1.9)), (-1., -1.9));
        // Head-on along the diagonal stops on the arc.
        let stop = -1. - 0.5 * std::f64::consts::FRAC_1_SQRT_2;
        assert_at(resolve((-3., -3.), (-1.1, -1.1)), (stop, stop));
    }

    #[test]
    fn walks_around_a_corner() {
        assert_at(resolve((-1.5, 0.9), (-0.9, 1.8)), (-0.9, 1.8));
    }

    #[test]
    fn inside_start_leaves_by_its_own_side() {
        assert_at(resolve((-0.9, 0.), (-0.9, 0.)), (-1.5, 0.));
        assert_at(resolve((-0.9, 0.), (0.6, 0.)), (-1.5, 0.));
        assert_at(resolve((-0.9, 0.), (3., 0.)), (-1.5, 0.));
    }

    #[test]
    fn surface_lift_keeps_hand_above_counter_top() {
        // Counter top centred at [0, 0.65, 0], size [3.21, 0.06, 0.463] -> y in [0.62, 0.68].
        let obs = Obstacle {
            label: "counter_top".into(),
            lo: V(-1.605, 0.62, -0.2315),
            hi: V(1.605, 0.68, 0.2315),
        };
        let card = V(0.16, 0.707, 0.107);
        assert_eq!(
            supporting_top(card, std::slice::from_ref(&obs), 0.05),
            Some((0.68, 0))
        );
        // Above the counter with clearance -> 0 lift.
        assert_eq!(
            surface_lift(V(0.16, 0.72, 0.107), 0.02, obs.lo, obs.hi, true),
            0.
        );
        // Dipping into the counter top -> lifted to hi.1 + r = 0.70.
        let lift = surface_lift(V(0.16, 0.65, 0.107), 0.02, obs.lo, obs.hi, true);
        assert!((lift - 0.05).abs() < 1e-9, "got {lift}");
        // Dipping below the counter bottom when approaching from above -> still lifted above top.
        let deep = surface_lift(V(0.16, 0.55, 0.107), 0.02, obs.lo, obs.hi, true);
        assert!((deep - 0.15).abs() < 1e-9, "got {deep}");
        // Outside footprint -> untouched.
        assert_eq!(
            surface_lift(V(0.16, 0.65, 0.6), 0.02, obs.lo, obs.hi, true),
            0.
        );
    }
}
