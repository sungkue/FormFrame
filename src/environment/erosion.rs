//! A single bounded field feeds the mesh, its shadows and scatter queries.
use super::{SplitMix, TerrainConfig, smoothstep};
use crate::{J, R, fail};

#[derive(Clone, Debug)]
pub(super) struct Grid {
    n: usize,
    pub(super) cell: f64,
    heights: Vec<f64>,
}

impl Grid {
    pub(super) fn build(cfg: &TerrainConfig, j: &J) -> R<Option<Self>> {
        if *j == J::Null {
            return Ok(None);
        }
        for k in j.obj()?.keys() {
            if !matches!(k.as_str(), "droplets" | "thermal_iters" | "talus_deg") {
                return fail(&format!("terrain.erosion: unknown field {k}"));
            }
        }
        let drops = j["droplets"].opt_u(4096)?;
        // Preserve sharp terrace walls unless relaxation is explicitly requested.
        let default_passes = if cfg.shape == super::TerrainShape::Canyon {
            0
        } else {
            2
        };
        let passes = j["thermal_iters"].opt_u(default_passes)?;
        let angle = j["talus_deg"].opt_f(36.)?;
        if drops > 200_000 || passes > 24 || !(0.0..=89.).contains(&angle) {
            return fail(
                "terrain.erosion: expected droplets 0..200000, thermal_iters 0..24, talus_deg 0..89",
            );
        }
        if (drops == 0 && passes == 0) || cfg.height == 0. || cfg.flat_radius >= cfg.radius {
            return Ok(None);
        }
        let n = cfg
            .rings
            .max(cfg.sectors)
            .clamp(64, 256)
            .next_multiple_of(2)
            + 1;
        let cell = 2. * cfg.radius / (n - 1) as f64;
        let mut heights = Vec::with_capacity(n * n);
        for z in 0..n {
            for x in 0..n {
                heights.push(cfg.height_at(
                    x as f64 * cell - cfg.radius,
                    z as f64 * cell - cfg.radius,
                    [0.; 2],
                ));
            }
        }
        let mut field = Self {
            n,
            cell,
            heights: heights.clone(),
        };
        field.erode(cfg.seed.to_bits(), drops, passes, angle, cfg.flat_radius);
        // Interpolate only the change. Resampling the underlying height here
        // would smooth cliffs even where no droplet passed.
        for (h, original) in field.heights.iter_mut().zip(heights) {
            *h -= original;
        }
        Ok(Some(field))
    }

    #[allow(clippy::manual_is_multiple_of)]
    fn erode(&mut self, seed: u64, drops: usize, passes: usize, angle: f64, flat_radius: f64) {
        let n = self.n;
        let h = &mut self.heights;
        let mut rng = SplitMix::new(seed);
        // Limit even the terminal deposit to half a metre or 10% of
        // cell width. The thermal budget is shared across four edges.
        let limit = (self.cell * 0.1).min(0.5);
        // Each drop follows steepest descent. Keep sediment local and return
        // the remaining load at its endpoint, including on the field boundary.
        // Sample the visible annulus, excluding the protected central pad.
        // A square draw wasted over one fifth of droplets beyond the disk.
        let radius = (n - 1) as f64 * 0.5;
        let inner_sq = (flat_radius / self.cell).powi(2);
        let width_sq = radius * radius - inner_sq;
        for _ in 0..drops {
            let r = (inner_sq + width_sq * rng.f64()).sqrt();
            let (sin, cos) = (rng.f64() * std::f64::consts::TAU).sin_cos();
            let index = |v: f64| (radius + r * v).round() as usize;
            let mut i = index(sin) * n + index(cos);
            let mut load = 0.;
            for _ in 0..24 {
                if i < n || i >= n * (n - 1) || i % n == 0 || i % n == n - 1 {
                    break;
                }
                let mut next = i;
                let mut slope = 0.;
                for (j, weight) in [
                    (i - 1, 1.),
                    (i + 1, 1.),
                    (i - n, 1.),
                    (i + n, 1.),
                    (i - n - 1, std::f64::consts::FRAC_1_SQRT_2),
                    (i - n + 1, std::f64::consts::FRAC_1_SQRT_2),
                    (i + n - 1, std::f64::consts::FRAC_1_SQRT_2),
                    (i + n + 1, std::f64::consts::FRAC_1_SQRT_2),
                ] {
                    let drop = (h[i] - h[j]) * weight;
                    if drop > slope {
                        slope = drop;
                        next = j;
                    }
                }
                if next == i {
                    break;
                }
                let exchange = ((slope * 0.35).min(limit) - load) * 0.5;
                h[i] -= exchange;
                load += exchange;
                i = next;
            }
            h[i] += load;
        }

        // Synchronous four-way relaxation. A cell moves at most half its
        // excess in one pass, so a cliff can't invert from one update.
        if passes > 0 {
            let threshold = self.cell * angle.to_radians().tan();
            let mut delta = vec![0.; h.len()];
            for _ in 0..passes {
                delta.fill(0.);
                for i in 0..h.len() {
                    for j in [i + 1, i + n] {
                        if j >= h.len() || (j == i + 1 && j % n == 0) {
                            continue;
                        }
                        let d = h[i] - h[j];
                        let transfer = ((d.abs() - threshold).max(0.) * 0.125)
                            .min(limit * 0.25)
                            .copysign(d);
                        delta[i] -= transfer;
                        delta[j] += transfer;
                    }
                }
                for (a, b) in h.iter_mut().zip(&delta) {
                    *a += b;
                }
            }
        }
    }

    pub(super) fn offset(&self, x: f64, z: f64, dist: f64, cfg: &TerrainConfig) -> f64 {
        let n = self.n;
        let coord = |v: f64| ((v + cfg.radius) / self.cell).clamp(0., (n - 1) as f64);
        let (x, z) = (coord(x), coord(z));
        let (ix, iz) = ((x as usize).min(n - 2), (z as usize).min(n - 2));
        let (u, v) = (x - ix as f64, z - iz as f64);
        let h = &self.heights;
        let row = |i: usize| h[i] + (h[i + 1] - h[i]) * u;
        let i = iz * n + ix;
        let y = row(i) * (1. - v) + row(i + n) * v;
        y * smoothstep(cfg.flat_radius, cfg.flat_radius + self.cell, dist)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse;

    #[test]
    fn erosion_is_optional_seeded_and_grounded() -> R<()> {
        let config = |s: &[u8]| TerrainConfig::parse(&parse(s)?);
        let plain = TerrainConfig::preset("alpine")?;
        let zero =
            config(br#"{"preset":"alpine","erosion":{"droplets":0,"thermal_iters":0}}"#)?.unwrap();
        assert!(zero.erosion.is_none());
        assert_eq!(
            plain.height_at(405., 213., [0.; 2]),
            zero.height_at(405., 213., [0.; 2])
        );
        let data = br#"{"preset":"alpine","base_y":3,"erosion":{}}"#;
        let first = config(data)?.unwrap();
        let second = config(data)?.unwrap();
        assert_eq!(
            first.erosion.as_ref().unwrap().heights,
            second.erosion.unwrap().heights
        );
        assert_eq!(first.height_at(14., 17., [11., 12.]), 3.);
        let at = first.height_at(800., -600., [0.; 2]);
        assert_eq!(at, first.height_at(901., -410., [101., 190.]));
        assert!(first.normal_at(800., -600., [0.; 2], 0.6).1 > 0.);
        assert!(config(br#"{"erosion":{"droplets":200001}}"#).is_err());
        assert!(config(br#"{"erosion":{"thermal_iters":25}}"#).is_err());
        Ok(())
    }

    #[test]
    fn canyon_preserves_untouched_cliffs_and_limits_each_pass() -> R<()> {
        let plain = TerrainConfig::preset("canyon")?;
        let one =
            TerrainConfig::parse(&parse(br#"{"preset":"canyon","erosion":{"droplets":1}}"#)?)?
                .unwrap();
        for (x, z) in [(744., 0.), (731., 0.), (747., 3.), (-743., -2.)] {
            assert_eq!(plain.height_at(x, z, [0.; 2]), one.height_at(x, z, [0.; 2]));
        }
        let grid = one.erosion.unwrap();
        assert!(grid.heights.iter().filter(|&&h| h != 0.).count() <= 25);
        for (d, t) in [(1, 0), (0, 1)] {
            let mut g = Grid {
                n: 9,
                cell: 30.,
                heights: (0..81).map(|i| if i % 9 < 5 { 200. } else { 0. }).collect(),
            };
            let original = g.heights.clone();
            g.erode(0, d, t, 0., 0.);
            assert!(
                g.heights
                    .iter()
                    .zip(original)
                    .all(|(a, b)| (a - b).abs() <= 0.5)
            );
        }
        Ok(())
    }

    #[test]
    fn single_drop_starts_on_visible_slope() {
        let mut g = Grid {
            n: 65,
            cell: 1.,
            heights: (0..65 * 65).map(|i| (i % 65) as f64).collect(),
        };
        // This seed previously landed in the first row, outside the disk.
        g.erode(38, 1, 0, 0., 16.);
        let source = g
            .heights
            .iter()
            .enumerate()
            .rfind(|(i, y)| **y < (*i % 65) as f64)
            .unwrap()
            .0;
        let r = ((source % 65) as f64 - 32.).hypot((source / 65) as f64 - 32.);
        assert!((16.0..32.0).contains(&r));
    }

    #[test]
    fn both_passes_move_soil_without_losing_it() {
        let mut g = Grid {
            n: 9,
            cell: 1.,
            heights: (0..81).map(|i| ((i * 31) % 47) as f64).collect(),
        };
        let total = g.heights.iter().sum::<f64>();
        for (d, t) in [(100, 0), (0, 2)] {
            let before = g.heights.clone();
            g.erode(0, d, t, 30., 0.);
            assert_ne!(before, g.heights);
            assert!((total - g.heights.iter().sum::<f64>()).abs() < 1e-9);
        }
    }
}
