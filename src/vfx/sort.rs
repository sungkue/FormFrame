//! `vfx_sort`: the order in which `Effects::draw` hands quads to the renderer.
use super::Sprite;
use crate::{R, fail, json::J, math::V};

/// `emission` (default): the order `Effects::draw` builds them. `depth`: coplanar (decal) units first in
/// emission order, then every other unit far to near, equal depths in emission order.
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

/// Quad sink of `Effects::draw`. A unit is one sprite or one whole strip (ribbon, trail, bolt), so a
/// strip stays contiguous; `unit` opens the next one.
pub(super) enum Sink<'a, F> {
    Emission(F),
    Depth {
        out: F,
        /// Camera forward (up × right): a larger dot product is farther.
        front: V,
        quads: Vec<([V; 4], Sprite<'a>)>,
        /// Index of the first quad of each unit.
        starts: Vec<usize>,
    },
}
impl<'a, F: FnMut([V; 4], Sprite<'a>)> Sink<'a, F> {
    pub(super) fn new(order: Order, right: V, up: V, out: F) -> Self {
        match order {
            Order::Emission => Self::Emission(out),
            Order::Depth => Self::Depth {
                out,
                front: up.cross(right),
                quads: Vec::new(),
                starts: Vec::new(),
            },
        }
    }
    pub(super) fn unit(&mut self) {
        if let Self::Depth { quads, starts, .. } = self
            && starts.last() != Some(&quads.len())
        {
            starts.push(quads.len());
        }
    }
    pub(super) fn quad(&mut self, corners: [V; 4], sprite: Sprite<'a>) {
        match self {
            Self::Emission(out) => out(corners, sprite),
            Self::Depth { quads, starts, .. } => {
                if starts.is_empty() {
                    starts.push(0);
                }
                quads.push((corners, sprite));
            }
        }
    }
    /// Emits the buffered units in depth order (nothing is buffered in emission order).
    pub(super) fn finish(self) {
        let Self::Depth {
            mut out,
            front,
            quads,
            starts,
        } = self
        else {
            return;
        };
        let ends = starts.iter().skip(1).copied().chain([quads.len()]);
        let units: Vec<(usize, usize)> = starts
            .iter()
            .copied()
            .zip(ends)
            .filter(|(a, b)| a < b)
            .collect();
        let keys: Vec<(bool, f64)> = units
            .iter()
            .map(|&(a, b)| {
                let sum = quads[a..b]
                    .iter()
                    .flat_map(|(c, _)| c)
                    .fold(V::default(), |s, &p| s + p);
                (quads[a].1.coplanar(), sum.dot(front) / (4 * (b - a)) as f64)
            })
            .collect();
        for u in depth_order(&keys) {
            let (a, b) = units[u];
            for &(c, s) in &quads[a..b] {
                out(c, s);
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
