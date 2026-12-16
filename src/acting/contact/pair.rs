//! Keeps two upright torso cylinders apart on the ground plane.

use crate::math::V;

/// Overlap below this (metres) counts as touching, so resolved pairs stay put.
const SLOP: f64 = 1e-9;

/// Horizontal offsets to add to `a` and `b` so the torsos no longer overlap.
///
/// `prev_a` and `prev_b` must be last frame's *corrected* centres: they decide which side
/// each actor stays on. `mobile_*` marks an actor that is travelling. A lone traveller takes
/// the whole correction; otherwise (both travelling or both standing) it is split evenly.
#[allow(clippy::too_many_arguments)]
pub(super) fn separate(
    a: V,
    b: V,
    prev_a: V,
    prev_b: V,
    ra: f64,
    rb: f64,
    mobile_a: bool,
    mobile_b: bool,
) -> (V, V) {
    let r = ra + rb;
    let from = flat(prev_b - prev_a);
    let to = flat(b - a);
    let Some(n) = contact_normal(from, to, r) else {
        return (V::default(), V::default());
    };

    // Slide `to` along the contact normal until it leaves the disc on the entry side.
    // Inside the near hemisphere the radial projection is the exact
    // minimum translation. Beyond it keep the incoming side of the sweep.
    let n = if to.dot(n) > SLOP && to.len() < r {
        to.unit()
    } else {
        n
    };
    let along = to.dot(n);
    let side = to - n * along;
    let rim = (r * r - side.dot(side)).max(0.).sqrt();
    // Past the centre plane the rim alone would let a fast, off-centre step slip through.
    let push = rim.max((-along).min(r)) - along;
    if push <= SLOP {
        return (V::default(), V::default());
    }

    let share_a = match (mobile_a, mobile_b) {
        (true, false) => 1.,
        (false, true) => 0.,
        _ => 0.5,
    };
    (n * (-push * share_a), n * (push * (1. - share_a)))
}

/// Direction from `a` to `b` where the relative path `from -> to` first meets the disc of
/// radius `r`, or `None` when it never does.
fn contact_normal(from: V, to: V, r: f64) -> Option<V> {
    let gap = from.dot(from) - r * r;
    if gap <= 0. {
        // Coincident centres have no side yet: use the new direction, then a fixed axis.
        return Some(
            [from, to]
                .into_iter()
                .find(|d| d.len() > SLOP)
                .map_or(V(1., 0., 0.), V::unit),
        );
    }
    let step = to - from;
    let toward = -from.dot(step);
    let cross = from.cross(step);
    let disc = step.dot(step) * r * r - cross.dot(cross);
    if toward <= 0. || disc <= 0. {
        return None;
    }
    let t = gap / (toward + disc.sqrt());
    (t < 1.).then(|| (from + step * t).unit())
}

fn flat(v: V) -> V {
    V(v.0, 0., v.2)
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: f64 = 0.25;
    const O: V = V(0., 0., 0.);

    fn near(x: V, y: V) {
        assert!((x - y).len() < 1e-9, "{x:?} != {y:?}");
    }

    #[test]
    fn standing_overlap_splits_the_minimum_evenly() {
        // Different heights must not matter or leak into the offsets.
        let (a, b) = (V(0., 1., 0.), V(0.3, 1.4, 0.));
        for mobile in [false, true] {
            let (da, db) = separate(a, b, a, b, R, R, mobile, mobile);
            near(da, V(-0.1, 0., 0.));
            near(db, V(0.1, 0., 0.));
        }
    }

    #[test]
    fn mover_takes_the_whole_correction() {
        let start = V(-1., 0., 0.);
        let end = V(-0.3, 0., 0.);
        let (da, db) = separate(end, O, start, O, R, R, true, false);
        near(da, V(-0.2, 0., 0.));
        near(db, O);

        let (da, db) = separate(O, end, O, start, R, R, false, true);
        near(da, O);
        near(db, V(-0.2, 0., 0.));
    }

    #[test]
    fn fast_crossing_stays_on_the_entry_side() {
        let (da, db) = separate(V(2., 0., 0.), O, V(-2., 0., 0.), O, R, R, true, false);
        near(V(2., 0., 0.) + da, V(-0.5, 0., 0.));
        near(db, O);

        // Off-centre, and ending well clear of the other torso.
        let end = V(2., 0., 0.1);
        let (da, _) = separate(end, O, V(-2., 0., 0.1), O, R, R, true, false);
        let a = end + da;
        assert!(a.0 < 0. && a.len() >= 0.5 - 1e-9, "{a:?}");
    }

    #[test]
    fn clear_paths_and_separating_contacts_are_untouched() {
        for (from, to) in [
            (V(0.5, 0., 0.), V(0.5, 0., 0.)),  // resting contact
            (V(0.5, 0., 0.), V(0.7, 0., 0.)),  // moving apart
            (V(0.5, 0., 0.), V(0.5, 0., 0.2)), // leaving along the tangent
            (V(0.3, 0., 0.), V(0.8, 0., 0.)),  // overlap already resolved
            (V(-1., 0., 0.5), V(1., 0., 0.5)), // grazing pass
            (V(-1., 0., 0.8), V(1., 0., 0.8)), // clear pass
        ] {
            let (da, db) = separate(O, to, O, from, R, R, true, true);
            near(da, O);
            near(db, O);
        }
    }

    #[test]
    fn coincident_centres_separate() {
        let (da, db) = separate(O, O, O, O, R, R, false, false);
        assert!(((db - da).len() - 0.5).abs() < 1e-9);
    }

    #[test]
    fn held_overlap_settles_without_oscillating() {
        let target = V(0.1, 0., 0.05);
        let mut prev = V(1., 0., 0.);
        for _ in 0..30 {
            let (_, db) = separate(O, target, O, prev, R, R, false, true);
            let next = target + db;
            assert!((next.len() - 0.5).abs() < 1e-9, "{next:?}");
            assert!(next.2 >= prev.2 - 1e-9, "{prev:?} -> {next:?}");
            prev = next;
        }
        near(prev, target.unit() * 0.5);
    }
}
