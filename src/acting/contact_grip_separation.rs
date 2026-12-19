//! How deep two digits, as polylines with a radius, sink into each other.
use crate::math::V;

/// Deepest overlap between the two capsule chains, 0 when they are clear or either is empty.
pub(super) fn overlap(points: &[V], r: f64, other: &[V], s: f64) -> f64 {
    segments(points)
        .flat_map(|a| segments(other).map(move |b| r + s - distance(a, b)))
        .fold(0., f64::max)
}

/// The last point repeats as a zero-length segment, so a lone point is a sphere.
fn segments(p: &[V]) -> impl Iterator<Item = (V, V)> + '_ {
    p.iter()
        .enumerate()
        .map(move |(i, &a)| (a, p.get(i + 1).copied().unwrap_or(a)))
}

/// The minimum lies at an endpoint or where the common perpendicular meets both segments.
fn distance((a, b): (V, V), (c, d): (V, V)) -> f64 {
    let ends = to_segment(a, c, d)
        .min(to_segment(b, c, d))
        .min(to_segment(c, a, b))
        .min(to_segment(d, a, b));
    let (u, v, w) = (b - a, d - c, c - a);
    let n = u.cross(v);
    let nn = n.dot(n);
    if nn <= 0. {
        return ends;
    }
    // clamped points stay on the segments, so near-parallel rounding never reports too close
    let p = a + u * (w.cross(v).dot(n) / nn).clamp(0., 1.);
    let q = c + v * (w.cross(u).dot(n) / nn).clamp(0., 1.);
    ends.min((p - q).len())
}

fn to_segment(p: V, a: V, b: V) -> f64 {
    let ab = b - a;
    let sq = ab.dot(ab);
    let t = if sq > 0. {
        ((p - a).dot(ab) / sq).clamp(0., 1.)
    } else {
        0.
    };
    (p - (a + ab * t)).len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlap_is_the_deepest_capsule_penetration() {
        let o = V::default();
        let x = V(2., 0., 0.);
        let check = |a: &[V], b: &[V], want: f64| {
            for got in [overlap(a, 0.5, b, 0.75), overlap(b, 0.75, a, 0.5)] {
                assert!((got - want).abs() < 1e-12, "{got} != {want}");
            }
        };
        // crossing mid-segment, one apart
        check(&[o, x], &[V(1., -1., 1.), V(1., 1., 1.)], 0.25);
        // axes intersect
        check(&[o, x], &[V(1., -1., 0.), V(1., 1., 0.)], 1.25);
        // parallel, then collinear with a gap
        check(&[o, x], &[V(1., 1., 0.), V(3., 1., 0.)], 0.25);
        check(&[o, x], &[V(3., 0., 0.), V(5., 0., 0.)], 0.25);
        // only the last phalanx touches
        check(
            &[o, x, V(2., 4., 0.)],
            &[V(9., 3., 0.), V(3., 3., 0.)],
            0.25,
        );
        // clear
        check(&[o, x], &[V(0., 5., 0.), V(2., 5., 0.)], 0.);
        // zero-length segments, lone points and empty chains
        check(&[o, x], &[V(1., 1., 0.), V(1., 1., 0.)], 0.25);
        check(&[o, x], &[V(1., 1., 0.)], 0.25);
        check(&[o], &[o], 1.25);
        check(&[o, o], &[V(0., 1., 0.); 2], 0.25);
        check(&[], &[o, x], 0.);
    }
}
