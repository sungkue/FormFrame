//! GGX importance prefilter for the equirect reflection environment.
use std::f64::consts::{PI, TAU};

/// Mip chain whose level `l` holds the GGX lobe (n = v = r) for roughness `l / (levels - 1)`.
///
/// Level 0 is `image` unchanged. The chain stops at four rows: a 2x1 level has no texel facing
/// up, down or along X, so it cannot hold a directional roughness 1 lobe.
pub(super) fn ggx(w: usize, h: usize, image: Vec<[f32; 3]>) -> Vec<(usize, usize, Vec<[f32; 3]>)> {
    let last = (h / 4).max(1).ilog2();
    let mut levels = vec![(w, h, image)];
    let mut footprint = Vec::new();
    for level in 1..=last {
        let (mw, mh) = (w >> level, h >> level);
        // Wider lobes need more samples and have fewer texels, so every level costs the same.
        let lobe = lobe(f64::from(level) / f64::from(last), 64 << (2 * level));
        let source = &levels[0].2;
        let mut mip = Vec::with_capacity(mw * mh);
        for y in 0..mh {
            // Texels of one row differ only by longitude: project the lobe once, then slide it.
            let (sin, cos) = (PI * (0.5 - (y as f64 + 0.5) / mh as f64)).sin_cos();
            footprint.clear();
            footprint.extend(lobe.iter().map(|&([east, north, out], weight)| {
                let du = east.atan2(cos * out - sin * north) / TAU * w as f64;
                let lat = (sin * out + cos * north).clamp(-1., 1.).asin();
                let v = ((0.5 - lat / PI) * h as f64 - 0.5).clamp(0., (h - 1) as f64);
                let row = v as usize;
                (du, row * w, (row + 1).min(h - 1) * w, v.fract(), weight)
            }));
            for x in 0..mw {
                let center = (x as f64 + 0.5) / mw as f64 * w as f64 - 0.5;
                let mut sum = [0.; 3];
                for &(du, top, bottom, fy, weight) in &footprint {
                    let u = center + du;
                    let fx = u - u.floor();
                    let a = (u.floor() as isize).rem_euclid(w as isize) as usize;
                    let b = (a + 1) % w;
                    for (i, total) in sum.iter_mut().enumerate() {
                        let row = |k: usize| {
                            f64::from(source[k + a][i]) * (1. - fx)
                                + f64::from(source[k + b][i]) * fx
                        };
                        *total += weight * (row(top) * (1. - fy) + row(bottom) * fy);
                    }
                }
                mip.push(sum.map(|c| c as f32));
            }
        }
        levels.push((mw, mh, mip));
    }
    levels
}

/// Hammersley GGX reflections as (east, north, outward) directions with normalized cosine weights.
fn lobe(roughness: f64, count: u32) -> Vec<([f64; 3], f64)> {
    let a2 = roughness.powi(4);
    let mut lobe: Vec<_> = (0..count)
        .filter_map(|i| {
            let e = (f64::from(i) + 0.5) / f64::from(count);
            let phi = TAU * f64::from(i.reverse_bits()) / 2f64.powi(32);
            let cos2 = (1. - e) / (1. + (a2 - 1.) * e);
            let nl = 2. * cos2 - 1.;
            let sin = 2. * (cos2 * (1. - cos2)).sqrt();
            (nl > 0.).then(|| ([sin * phi.cos(), sin * phi.sin(), nl], nl))
        })
        .collect();
    let total: f64 = lobe.iter().map(|s| s.1).sum();
    lobe.iter_mut().for_each(|s| s.1 /= total);
    lobe
}

#[cfg(test)]
mod tests {
    use super::*;

    const SUN: [f64; 3] = [0.48, 0.6, 0.64];

    /// Cosine between the sun and a texel centre, in the `Environment::new` convention.
    fn facing(w: usize, h: usize, k: usize) -> f64 {
        let lat = PI * (0.5 - ((k / w) as f64 + 0.5) / h as f64);
        let lon = TAU * (((k % w) as f64 + 0.5) / w as f64 - 0.5);
        SUN[0] * lon.cos() * lat.cos() + SUN[1] * lat.sin() + SUN[2] * lon.sin() * lat.cos()
    }

    fn sun() -> Vec<[f32; 3]> {
        (0..64 * 32)
            .map(|k| [facing(64, 32, k).max(0.).powi(96) as f32; 3])
            .collect()
    }

    #[test]
    fn constant_sky_keeps_its_energy() {
        let color = [0.25, 1., 7.];
        let levels = ggx(64, 32, vec![color; 64 * 32]);
        let sizes: Vec<_> = levels.iter().map(|l| (l.0, l.1, l.2.len())).collect();
        assert_eq!(
            sizes,
            [(64, 32, 2048), (32, 16, 512), (16, 8, 128), (8, 4, 32)]
        );
        for pixel in levels.iter().flat_map(|l| &l.2) {
            for i in 0..3 {
                assert!((pixel[i] / color[i] - 1.).abs() < 1e-5);
            }
        }
    }

    #[test]
    fn sun_blurs_around_its_own_direction() {
        let image = sun();
        let levels = ggx(64, 32, image.clone());
        assert_eq!(levels[0].2, image);
        let peak = |l: usize| levels[l].2.iter().map(|p| p[0]).fold(0., f32::max);
        assert!((1..levels.len()).all(|l| peak(l) < peak(l - 1)));
        // Roughness 1 is a cosine lobe, so a cos^96 sun integrates to (n.s) * 2 / 98.
        let (w, h, rough) = &levels[3];
        for (k, pixel) in rough.iter().enumerate() {
            let (nl, got) = (facing(*w, *h, k), f64::from(pixel[0]));
            if nl > 0.3 {
                let want = nl * 2. / 98.;
                assert!((got / want - 1.).abs() < 0.2, "texel {k}: {got} vs {want}");
            } else if nl < -0.3 {
                assert!(got < 1e-3, "texel {k} faces away: {got}");
            }
        }
    }

    #[test]
    fn longitude_wraps_without_a_seam() {
        let image = sun();
        let levels = ggx(64, 32, image.clone());
        for turn in 1..8 {
            let mut turned = image.clone();
            turned
                .chunks_mut(64)
                .for_each(|row| row.rotate_right(turn * 8));
            for ((w, _, want), (_, _, got)) in levels.iter().zip(ggx(64, 32, turned)) {
                for (want, got) in want.chunks(*w).zip(got.chunks(*w)) {
                    for x in 0..*w {
                        let moved = got[(x + turn * w / 8) % w][0];
                        assert!((want[x][0] - moved).abs() < 1e-5);
                    }
                }
            }
        }
    }
}
