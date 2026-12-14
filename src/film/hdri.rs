//! Radiance RGBE panorama in ff_env coordinates (+Y north, +X at the centre).
//! Decoded and projected once per shot. All lighting values stay linear.
use crate::{R, fail};
use std::{
    f64::consts::{PI, TAU},
    fs::File,
    io::{BufRead, BufReader, Read},
    path::Path,
};

type Level = (usize, usize, Vec<[f32; 3]>);

#[derive(Debug)]
pub struct Image {
    pub levels: Vec<Level>,
    /// Cosine-convolved irradiance / PI in the real SH basis used by the mesh shader.
    pub sh: [[f32; 3]; 9],
}

impl Image {
    pub fn load(path: &Path, rotation_deg: f64) -> R<Self> {
        let file = File::open(path).map_err(|e| format!("hdri: {}: {e}", path.display()))?;
        Self::decode(BufReader::new(file), rotation_deg)
            .map_err(|e| format!("hdri: {}: {e}", path.display()).into())
    }

    fn decode(mut src: impl BufRead, rotation_deg: f64) -> R<Self> {
        if !rotation_deg.is_finite() {
            return fail("rotation_deg must be finite");
        }
        let mut header = src.by_ref().take(65536);
        let mut lines = (&mut header).lines();
        if !matches!(
            lines.next().transpose()?.as_deref(),
            Some("#?RADIANCE" | "#?RGBE")
        ) {
            return fail("expected Radiance RGBE signature");
        }
        let mut format = false;
        for line in lines.by_ref() {
            let line = line?;
            if line.is_empty() {
                break;
            }
            if let Some(name) = line.strip_prefix("FORMAT=") {
                if name != "32-bit_rle_rgbe" {
                    return fail("only FORMAT=32-bit_rle_rgbe is supported");
                }
                format = true;
            }
        }
        if !format {
            return fail("missing RGBE FORMAT header");
        }
        let size = lines
            .next()
            .ok_or("missing resolution or oversized header")??;
        let parts = size.split_whitespace().collect::<Vec<_>>();
        let ["-Y", h, "+X", w] = parts[..] else {
            return fail("expected -Y height +X width");
        };
        let (w, h) = (w.parse::<usize>()?, h.parse::<usize>()?);
        if !(1..=8192).contains(&w) || !(1..=4096).contains(&h) {
            return fail("HDR dimensions must be within 8192 x 4096");
        }
        let shift = rotation_deg.rem_euclid(360.) / 360. * w as f64;
        let t = shift.fract() as f32;
        let mut row = vec![[0u8; 4]; w];
        let mut pixels = Vec::new();
        let mut linear = vec![[0f32; 3]; w];
        for _ in 0..h {
            scanline(&mut src, &mut row)?;
            for (&[r, g, b, e], p) in row.iter().zip(&mut linear) {
                // Match the Three.js HDRLoader convention for RGBE mantissas.
                let k = if e == 0 {
                    0.
                } else {
                    2f32.powi(i32::from(e) - 128) / 255.
                };
                *p = [r, g, b].map(|x| f32::from(x) * k);
            }
            linear.rotate_left(shift as usize % w);
            for x in 0..w {
                let a = linear[x];
                let b = linear[(x + 1) % w];
                pixels.push(std::array::from_fn(|i| a[i] + t * (b[i] - a[i])));
            }
        }
        let mut levels = vec![(w, h, pixels)];
        let sh = diffuse(&levels[0]);
        while let Some(prev) = levels.last() {
            if prev.1 == 1 || prev.0 == 1 {
                break;
            }
            levels.push(downsample(prev));
        }
        Ok(Self { levels, sh })
    }
}

/// Modern channel RLE or flat RGBE. Reject old run markers rather than decoding them as colour.
fn scanline(mut src: impl Read, row: &mut [[u8; 4]]) -> R<()> {
    let mut head = [0u8; 4];
    src.read_exact(&mut head)?;
    if row.len() < 8 || head[0..2] != [2, 2] || head[2] >= 128 {
        row[0] = head;
        for px in &mut row[1..] {
            src.read_exact(px)?;
        }
        if row.iter().any(|px| px[0..3] == [1, 1, 1]) {
            return fail("old-style RGBE runs are unsupported");
        }
        return Ok(());
    }
    if usize::from(u16::from_be_bytes([head[2], head[3]])) != row.len() {
        return fail("RGBE scanline width mismatch");
    }
    let mut bytes = [0u8; 128];
    for c in 0..4 {
        let mut dst = &mut *row;
        while !dst.is_empty() {
            src.read_exact(&mut bytes[..1])?;
            let count = usize::from(bytes[0]);
            let repeat = count > 128;
            let n = if repeat { count - 128 } else { count };
            if n == 0 || n > dst.len() {
                return fail("invalid RGBE run length");
            }
            src.read_exact(&mut bytes[..if repeat { 1 } else { n }])?;
            for (i, p) in dst[..n].iter_mut().enumerate() {
                p[c] = bytes[if repeat { 0 } else { i }];
            }
            dst = &mut dst[n..];
        }
    }
    Ok(())
}

/// Equirectangular texels shrink near the poles. Weight mip reductions by solid
/// angle so bright polar pixels don't dominate rough reflections.
fn downsample((w, h, src): &Level) -> Level {
    let (nw, nh) = (w / 2, h / 2);
    let mut out = Vec::with_capacity(nw * nh);
    for y in 0..nh {
        let (y0, y1) = (y * h / nh, (y + 1) * h / nh);
        let weight = |v: usize| ((v as f64 + 0.5) * PI / *h as f64).sin() as f32;
        let weights = [weight(y0), weight(y0 + 1), weight(y0 + 2)];
        let sum: f32 = weights[..y1 - y0].iter().sum();
        for x in 0..nw {
            let (x0, x1) = (x * w / nw, (x + 1) * w / nw);
            let mut rgb = [0f32; 3];
            for j in y0..y1 {
                let k = weights[j - y0] / (sum * (x1 - x0) as f32);
                for p in &src[j * w + x0..j * w + x1] {
                    for i in 0..3 {
                        rgb[i] += p[i] * k;
                    }
                }
            }
            out.push(rgb);
        }
    }
    (nw, nh, out)
}

/// 3 SH bands. Integrate every texel to retain small, bright emitters. The
/// polynomial normalization below includes Lambert's factors 1, 2/3 and 1/4.
fn diffuse((w, h, src): &Level) -> [[f32; 3]; 9] {
    let mut sh = [[0f64; 3]; 9];
    // Integrate each pixel's angular footprint rather than treating each centre
    // as a point light. Even a 1x1 constant map must light all normals equally.
    let da = PI / *w as f64;
    let sinc1 = da.sin() / da;
    let sinc2 = (2. * da).sin() / (2. * da);
    let azimuth: Vec<_> = (0..*w)
        .map(|x| {
            let (s, c) = (((x as f64 + 0.5) / *w as f64 - 0.5) * TAU).sin_cos();
            (
                s * sinc1,
                c * sinc1,
                s * c * sinc2,
                0.5 + 0.5 * (c * c - s * s) * sinc2,
            )
        })
        .collect();
    let dt = PI / *h as f64;
    for (j, row) in src.chunks_exact(*w).enumerate() {
        let (r0, y0) = (j as f64 * dt).sin_cos();
        let (r1, y1) = ((j + 1) as f64 * dt).sin_cos();
        let weight = y0 - y1;
        let y = (y0 + y1) * 0.5;
        let yy = (y0 * y0 + y0 * y1 + y1 * y1) / 3.;
        let r = (dt + r0 * y0 - r1 * y1) * 0.5 / weight;
        let ry = (r1 * r1 * r1 - r0 * r0 * r0) / (3. * weight);
        for (&p, &(s, c, sc, cc)) in row.iter().zip(&azimuth) {
            let basis = [
                1.,
                r * c,
                y,
                r * s,
                ry * c,
                ry * s,
                (1. - yy) * sc,
                (1. - yy) * cc - yy,
                3. * (1. - yy) * (1. - cc) - 1.,
            ];
            for (coef, b) in sh.iter_mut().zip(basis) {
                for i in 0..3 {
                    coef[i] += f64::from(p[i]) * b * weight;
                }
            }
        }
    }
    let area = 2. * *w as f64;
    let norm = [1., 2., 2., 2., 3.75, 3.75, 3.75, 0.9375, 0.3125];
    std::array::from_fn(|i| sh[i].map(|v| (v * norm[i] / area) as f32))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hdri_hdr_rle_and_diffuse() {
        let mut src = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 32 +X 64\n".to_vec();
        for _ in 0..32 {
            src.extend([2, 2, 0, 64, 192, 255, 192, 0, 192, 0, 192, 129]);
        }
        let img = Image::decode(&src[..], 0.).unwrap();
        assert_eq!(img.levels.len(), 6);
        assert_eq!(img.levels[0].2[0], [2., 0., 0.]);
        assert!((img.levels[5].2[0][0] - 2.).abs() < 1e-5);
        assert_eq!(img.sh[0], [2., 0., 0.]);
        assert!(img.sh[1..].iter().all(|c| c[0].abs() < 1e-6));
        let single = diffuse(&(1, 1, vec![[1.; 3]]));
        assert!(single[1..].iter().all(|c| c[0].abs() < 1e-6));
        src.pop();
        assert!(Image::decode(&src[..], 0.).is_err());
    }

    #[test]
    fn hdri_rotation_and_limits() {
        let mut src = b"#?RGBE\nFORMAT=32-bit_rle_rgbe\n\n-Y 1 +X 2\n".to_vec();
        src.extend([255, 0, 0, 128, 0, 0, 255, 128]);
        assert_eq!(
            Image::decode(&src[..], 180.).unwrap().levels[0].2[0],
            [0., 0., 1.]
        );
        assert_eq!(
            Image::decode(&src[..], -90.).unwrap().levels[0].2[1],
            [0.5, 0., 0.5]
        );
        for n in [0, 9, 137] {
            assert!(scanline(&[2u8, 2, 0, 8, n][..], &mut [[0; 4]; 8]).is_err());
        }
        assert!(
            Image::decode(
                &b"#?RGBE\nFORMAT=32-bit_rle_rgbe\n\n-Y 99999 +X 2\n"[..],
                0.
            )
            .is_err()
        );
    }
}
