//! Capsule contacts in world space. Endpoints interpolate linearly between corrected poses.
use crate::math::V;

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Cap {
    pub a: V,
    pub b: V,
    pub r: f64,
}

impl Cap {
    fn at(self, end: Self, t: f64) -> Self {
        Self {
            a: self.a.lerp(end.a, t),
            b: self.b.lerp(end.b, t),
            r: self.r + (end.r - self.r) * t,
        }
    }

    // Difference of closest axis points, including sphere and parallel cases.
    fn delta(self, other: Self) -> V {
        let u = self.b - self.a;
        let v = other.b - other.a;
        let w = self.a - other.a;
        let (a, b, c, d, e) = (u.dot(u), u.dot(v), v.dot(v), u.dot(w), v.dot(w));
        let cross = u.cross(v);
        let det = cross.dot(cross);
        let s = if det > f64::EPSILON * a * c {
            (v.cross(w).dot(cross) / det).clamp(0., 1.)
        } else {
            0.
        };
        let t = if c > 0. {
            ((b * s + e) / c).clamp(0., 1.)
        } else {
            0.
        };
        let s = if a > 0. {
            ((b * t - d) / a).clamp(0., 1.)
        } else {
            0.
        };
        w + u * s - v * t
    }
}

/// Return the unit normal pushing A away from B, and the required translation along it.
pub(super) fn hit(a: Cap, b: Cap, old_a: Cap, old_b: Cap) -> Option<(V, f64)> {
    let radius = a.r + b.r;
    let r = radius.max(old_a.r + old_b.r);
    if r <= 0. {
        return None;
    }
    // Swept AABBs. Touching faces alone need no correction.
    for i in 0..3 {
        let range = |x: Cap, last: Cap| {
            let (p, q, s, t) = (x.a.a()[i], x.b.a()[i], last.a.a()[i], last.b.a()[i]);
            (p.min(q).min(s.min(t)), p.max(q).max(s.max(t)))
        };
        let (lo, hi) = range(a, old_a);
        let (l, h) = range(b, old_b);
        if lo >= h + r || l >= hi + r {
            return None;
        }
    }
    let eps = r * 1e-8;
    let now = a.delta(b);
    let dist = now.len();
    let overlap = || {
        if dist >= radius - eps {
            return None;
        }
        let n = if dist > eps {
            now.unit()
        } else {
            let u = a.b - a.a;
            let v = b.b - b.a;
            let axis = u.cross(v);
            if axis.len() > eps * eps {
                axis.unit()
            } else if u.len() > eps {
                u.unit().perp()
            } else if v.len() > eps {
                v.unit().perp()
            } else {
                V(1., 0., 0.)
            }
        };
        Some((n, radius - dist))
    };
    let mut t = 0.;
    // Projection onto the current closest normal gives a lower bound on separation
    // throughout the remaining step. Advance to the first possible plane crossing.
    // ponytail: bound work on grazing contacts; fall back to final overlap at the cap.
    for _ in 0..24 {
        let x = old_a.at(a, t);
        let y = old_b.at(b, t);
        let d = x.delta(y);
        let len = d.len();
        if len <= eps {
            return overlap();
        }
        let n = d * (1. / len);
        let gap = len - x.r - y.r;
        let push = radius + b.a.dot(n).max(b.b.dot(n)) - a.a.dot(n).min(a.b.dot(n));
        if push <= eps {
            return None;
        }
        if gap < -eps {
            // Use the shortest correction if still on the entry side. Let a pair
            // already overlapping at frame start move apart without pulling it back.
            if t == 0. && dist >= radius - eps && now.dot(n) >= 0. {
                return None;
            }
            if dist < radius - eps && now.dot(n) > eps {
                return overlap();
            }
            return Some((n, push));
        }
        // Seek a point strictly inside, so a tangent path cannot register as a hit.
        let dt = (gap + 2. * eps) / (gap + push);
        if dt >= 1. {
            return overlap();
        }
        t += (1. - t) * dt;
    }
    overlap()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ball(x: f64, y: f64, r: f64) -> Cap {
        let a = V(x, y, 0.);
        Cap { a, b: a, r }
    }
    #[test]
    fn thin_tips_cross_between_frames() {
        let b = Cap {
            a: -V::Y,
            b: V::Y,
            r: 0.001,
        };
        let from = ball(-5., 0., 0.001);
        let to = ball(4., 0., 0.001);
        let (n, p) = hit(to, b, from, b).unwrap();
        assert!(n.0 < -0.99999 && (p - 4.002).abs() < 1e-8);
        let (m, q) = hit(b, to, b, from).unwrap();
        assert!((m + n).len() < 1e-8 && (p - q).abs() < 1e-8);
    }
    #[test]
    fn tangency_and_separating_motion_are_free() {
        let b = ball(0., 0., 0.1);
        assert!(hit(ball(1., 0.2, 0.1), b, ball(-1., 0.2, 0.1), b).is_none());
        assert!(hit(ball(1., 0., 0.1), b, ball(0.15, 0., 0.1), b).is_none());
        let a = Cap {
            a: V(-1., 0., 0.),
            b: V(1., 0., 0.),
            r: 0.1,
        };
        let other = Cap {
            a: V(0., -1., 0.2),
            b: V(0., 1., 0.2),
            r: 0.1,
        };
        assert!(hit(a, other, a, other).is_none());
    }
    #[test]
    fn skew_parallel_and_coincident() {
        let a = Cap {
            a: V(-1., 0., 0.),
            b: V(1., 0., 0.),
            r: 0.1,
        };
        for b in [
            Cap {
                a: V(0.5, -1., 0.1),
                b: V(0.5, 2., 0.1),
                r: 0.1,
            },
            Cap {
                a: V(0.3, 0., 0.1),
                b: V(1.5, 0., 0.1),
                r: 0.1,
            },
        ] {
            let (n, p) = hit(a, b, a, b).unwrap();
            assert!((p - 0.1).abs() < 1e-8 && n.2 < -0.99999);
        }
        let (n, p) = hit(a, a, a, a).unwrap();
        assert!((n.len() - 1.).abs() < 1e-8 && p == 0.2);
    }
}
