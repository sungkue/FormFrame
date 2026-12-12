//! `vfx_sort`: the order in which `Effects::draw` hands quads to the renderer.
use super::Sprite;
use crate::{R, fail, json::J, math::V};

/// `emission` (default): the order `Effects::draw` builds them. `depth`: decals first in emission
/// order, then sprites and strip segments far to near, equal depths in emission order.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Order {
    Emission,
    Depth,
}
impl Order {
    pub(super) fn parse(j: &J) -> R<Self> {
        match &j["vfx_sort"] {
            J::Null => Ok(Self::Emission),
            v => match v.s()? {
                "emission" => Ok(Self::Emission),
                "depth" => Ok(Self::Depth),
                other => fail(&format!(
                    "vfx_sort: unknown '{other}'; expected emission or depth"
                )),
            },
        }
    }
}

pub(crate) struct Quad {
    pub points: [V; 4],
    pub uv: [V; 4],
}
const UV: [V; 4] = [V(0., 0., 0.), V(1., 0., 0.), V(1., 1., 0.), V(0., 1., 0.)];

pub(super) enum Sink<'a, F> {
    Emission(F),
    Depth {
        out: F,
        /// Camera forward (up × right): a larger dot product is farther.
        front: V,
        quads: Vec<([V; 4], Sprite<'a>)>,
    },
}
impl<'a, F: FnMut(Quad, Sprite<'a>)> Sink<'a, F> {
    pub(super) fn new(order: Order, right: V, up: V, out: F) -> Self {
        match order {
            Order::Emission => Self::Emission(out),
            Order::Depth => Self::Depth {
                out,
                front: up.cross(right),
                quads: Vec::new(),
            },
        }
    }
    pub(super) fn quad(&mut self, points: [V; 4], sprite: Sprite<'a>) {
        match self {
            Self::Emission(out) => out(Quad { points, uv: UV }, sprite),
            Self::Depth { quads, .. } => quads.push((points, sprite)),
        }
    }
    pub(super) fn finish(self) {
        let Self::Depth {
            mut out,
            front,
            quads,
        } = self
        else {
            return;
        };
        // Camera-facing sprites are planes of constant view depth. A long segment can cross
        // one even when the strip has a single sample interval.
        const EPS: f64 = 1e-9;
        let depths = |p: [V; 4]| {
            let z = p.map(|v| v.dot(front));
            let lo = z.into_iter().fold(f64::INFINITY, f64::min);
            let hi = z.into_iter().fold(f64::NEG_INFINITY, f64::max);
            (lo, hi, z.iter().sum::<f64>() * 0.25)
        };
        let mut planes = Vec::new();
        for &(p, s) in &quads {
            let (lo, hi, mid) = depths(p);
            if !s.coplanar() && hi - lo <= EPS {
                planes.push(mid);
            }
        }
        planes.sort_unstable_by(f64::total_cmp);
        planes.dedup_by(|a, b| (*a - *b).abs() <= EPS);

        let mut keys = Vec::with_capacity(quads.len());
        let mut pieces = Vec::with_capacity(quads.len());
        // Bound geometry growth on dense smoke. Sample quantiles when many planes cross
        // a segment. Keep only intervals until drawing, not copies of the sprite data.
        let mut remaining = 2048;
        for (i, &(p, s)) in quads.iter().enumerate() {
            let (lo, hi, mid) = depths(p);
            if !s.coplanar() && hi - lo > 2. * EPS && remaining > 0 {
                let first = planes.partition_point(|&z| z <= lo + EPS);
                let last = planes.partition_point(|&z| z < hi - EPS);
                if first < last {
                    let cuts = &planes[first..last];
                    let n = cuts.len().min(8).min(remaining);
                    remaining -= n;
                    let mut a = lo;
                    for k in 0..=n {
                        let b = if k == n {
                            hi
                        } else {
                            cuts[(2 * k + 1) * cuts.len() / (2 * n)]
                        };
                        keys.push((false, (a + b) * 0.5));
                        pieces.push((i, Some([a, b])));
                        a = b;
                    }
                    continue;
                }
            }
            keys.push((s.coplanar(), mid));
            pieces.push((i, None));
        }
        for k in depth_order(&keys) {
            let (i, interval) = pieces[k];
            let (points, sprite) = quads[i];
            if let Some([lo, hi]) = interval {
                clip_band(points, front, lo, hi, |q| out(q, sprite));
            } else {
                out(Quad { points, uv: UV }, sprite);
            }
        }
    }
}

/// Clip the two original triangles separately so a twisted strip retains its diagonal,
/// texture and alpha ramp. A triangle between two parallel planes has at most five vertices.
fn clip_band(points: [V; 4], front: V, lo: f64, hi: f64, mut out: impl FnMut(Quad)) {
    let z = points.map(|v| v.dot(front));
    for tri in [[0, 1, 2], [0, 2, 3]] {
        let mut polygon = [(V::default(), V::default()); 5];
        let mut n = 0;
        for k in 0..3 {
            let (a, b) = (tri[k], tri[(k + 1) % 3]);
            if (lo..=hi).contains(&z[a]) {
                polygon[n] = (points[a], UV[a]);
                n += 1;
            }
            // Always interpolate from the shallower endpoint for identical shared edges.
            let (i, j, cuts) = if z[a] < z[b] {
                (a, b, [lo, hi])
            } else {
                (b, a, [hi, lo])
            };
            for cut in cuts {
                if z[i] < cut && cut < z[j] {
                    let t = (cut - z[i]) / (z[j] - z[i]);
                    polygon[n] = (points[i].lerp(points[j], t), UV[i].lerp(UV[j], t));
                    n += 1;
                }
            }
        }
        let mut emit = |idx: [usize; 4]| {
            out(Quad {
                points: idx.map(|k| polygon[k].0),
                uv: idx.map(|k| polygon[k].1),
            })
        };
        if n >= 3 {
            emit([0, 1, 2, 3.min(n - 1)]);
            if n == 5 {
                emit([0, 3, 4, 4]);
            }
        }
    }
}

/// Unit order for `depth` from (coplanar, centroid · camera forward) per unit in emission order.
fn depth_order(units: &[(bool, f64)]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..units.len()).collect();
    // sort_by is stable: decals and equal depths keep emission order
    order.sort_by(|&a, &b| match (units[a].0, units[b].0) {
        (true, true) => std::cmp::Ordering::Equal,
        (true, false) => std::cmp::Ordering::Less,
        (false, true) => std::cmp::Ordering::Greater,
        (false, false) => units[b].1.total_cmp(&units[a].1),
    });
    order
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipping_a_twisted_strip_preserves_area_and_uv_across_multiple_planes() {
        let points = [V(0., 0., -2.), V(1., 0., 0.), V(1., 1., 2.), V(0., 1., 1.)];
        let mut area = 0.;
        for (lo, hi) in [(-2., -1.), (-1., 0.75), (0.75, 2.)] {
            clip_band(points, V(0., 0., 1.), lo, hi, |q| {
                for (p, uv) in q.points.into_iter().zip(q.uv) {
                    assert!((lo..=hi).contains(&p.2));
                    assert_eq!([p.0, p.1], [uv.0, uv.1]);
                }
                let [a, b, c, d] = q.points;
                let twice_area = (c - a).cross(d - b).2;
                assert!(twice_area > 0.);
                area += 0.5 * twice_area;
            });
        }
        assert!((area - 1.).abs() < 1e-12);
    }

    #[test]
    fn decals_first_then_far_to_near_and_stable() {
        let units = [
            (false, 1.0),
            (true, 5.0),
            (false, 3.0),
            (false, 1.0),
            (true, 0.0),
        ];
        assert_eq!(depth_order(&units), [1, 4, 2, 0, 3]);
    }

    #[test]
    fn equal_depths_keep_emission_order() {
        let units = [(false, 2.0); 5];
        assert_eq!(depth_order(&units), [0, 1, 2, 3, 4]);
    }

    #[test]
    fn vfx_sort_parses_and_rejects_unknown() -> R<()> {
        assert!(Order::parse(&J::Null)? == Order::Emission);
        let depth = crate::json::parse(br#"{"vfx_sort":"depth"}"#)?;
        assert!(Order::parse(&depth)? == Order::Depth);
        let bad = crate::json::parse(br#"{"vfx_sort":"back"}"#)?;
        let err = Order::parse(&bad)
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default();
        assert!(err.starts_with("vfx_sort: unknown 'back'"), "{err}");
        Ok(())
    }
}
