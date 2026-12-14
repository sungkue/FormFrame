use crate::{
    R,
    image::{Image, Png},
};
use std::{
    f64::consts::TAU,
    sync::atomic::{AtomicUsize, Ordering},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum GrainKind {
    Cloth,
    Leather,
    Hammered,
    Brushed,
    Wood,
}

impl GrainKind {
    pub fn parse(s: &str) -> R<Self> {
        match s {
            "cloth" | "weave" | "silk" | "fabric" => Ok(Self::Cloth),
            "leather" | "hide" => Ok(Self::Leather),
            "hammered" | "forged" | "iron" => Ok(Self::Hammered),
            "brushed" | "steel" | "metal" => Ok(Self::Brushed),
            "wood" | "timber" | "grain" => Ok(Self::Wood),
            _ => crate::fail_hint(
                format!("unknown grain kind: {s}"),
                "Use cloth, leather, hammered, brushed, or wood.",
            ),
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cloth => "cloth",
            Self::Leather => "leather",
            Self::Hammered => "hammered",
            Self::Brushed => "brushed",
            Self::Wood => "wood",
        }
    }
    pub fn default_scale(self) -> f64 {
        match self {
            Self::Cloth => 0.45,
            Self::Leather => 0.55,
            Self::Hammered | Self::Wood => 0.50,
            Self::Brushed => 0.30,
        }
    }
}

const N: usize = 128;

fn hash(x: i32, y: i32, seed: u32) -> f64 {
    let mut h = (x as u32).wrapping_mul(0x8da6b343) ^ (y as u32).wrapping_mul(0xd8163841) ^ seed;
    h ^= h >> 16;
    h = h.wrapping_mul(0x7feb352d);
    h ^= h >> 15;
    h = h.wrapping_mul(0x846ca68b);
    h ^= h >> 16;
    h as f64 / u32::MAX as f64
}

fn noise(u: f64, v: f64, cells: i32, seed: u32) -> f64 {
    let x = u * cells as f64;
    let y = v * cells as f64;
    let ix = x.floor() as i32;
    let iy = y.floor() as i32;
    let smooth = |t: f64| t * t * (3.0 - 2.0 * t);
    let (a, b) = (smooth(x - ix as f64), smooth(y - iy as f64));
    let value = |dx: i32, dy: i32| {
        hash(
            (ix + dx).rem_euclid(cells),
            (iy + dy).rem_euclid(cells),
            seed,
        )
    };
    let low = value(0, 0) * (1.0 - a) + value(1, 0) * a;
    let high = value(0, 1) * (1.0 - a) + value(1, 1) * a;
    low * (1.0 - b) + high * b
}

fn voronoi(u: f64, v: f64, cells: i32) -> f64 {
    let (x, y) = (u * cells as f64, v * cells as f64);
    let (ix, iy) = (x.floor() as i32, y.floor() as i32);
    let mut nearest = f64::INFINITY;
    for dy in -1..=1 {
        for dx in -1..=1 {
            let (cx, cy) = (ix + dx, iy + dy);
            let (wx, wy) = (cx.rem_euclid(cells), cy.rem_euclid(cells));
            let px = cx as f64 + 0.15 + 0.7 * hash(wx, wy, 13);
            let py = cy as f64 + 0.15 + 0.7 * hash(wx, wy, 91);
            nearest = nearest.min((x - px).powi(2) + (y - py).powi(2));
        }
    }
    nearest
}

fn height(kind: GrainKind, u: f64, v: f64) -> f64 {
    match kind {
        GrainKind::Cloth => {
            let (warp, weft) = ((TAU * 16.0 * u).sin(), (TAU * 16.0 * v).sin());
            0.32 * (warp + weft) + 0.22 * warp * weft + 0.07 * noise(u, v, 64, 7)
        }
        GrainKind::Leather => {
            let d = voronoi(u, v, 16).sqrt().min(1.0);
            0.55 * (1.0 - d * d * (3.0 - 2.0 * d))
                + 0.20 * noise(u, v, 8, 21)
                + 0.08 * noise(u, v, 16, 22)
        }
        GrainKind::Hammered => 0.55 * voronoi(u, v, 10) + 0.06 * noise(u, v, 64, 31),
        GrainKind::Brushed => {
            0.22 * (TAU * 39.0 * u).sin()
                + 0.12 * (TAU * (53.0 * u + 0.12)).sin()
                + 0.06 * (TAU * (61.0 * u + 0.31)).sin()
                + 0.04 * noise(u, v, 16, 41)
        }
        GrainKind::Wood => {
            let warp = noise(u, v, 4, 51) - 0.5;
            0.35 * (TAU * (8.0 * u + 1.2 * warp)).sin()
                + 0.06 * (TAU * (32.0 * u + 0.35 * warp)).sin()
                + 0.04 * noise(u, v, 32, 52)
        }
    }
}

/// Generates a seamless tileable 128x128 tangent-space normal-map PNG byte buffer (cached per process).
pub fn build_grain_normal_png(kind: GrainKind) -> R<Vec<u8>> {
    use std::sync::OnceLock;
    static CACHE: [OnceLock<Vec<u8>>; 5] = [
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
    ];
    let slot = match kind {
        GrainKind::Cloth => 0,
        GrainKind::Leather => 1,
        GrainKind::Hammered => 2,
        GrainKind::Brushed => 3,
        GrainKind::Wood => 4,
    };
    if let Some(cached) = CACHE[slot].get() {
        return Ok(cached.clone());
    }
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let mut heights = vec![0.0; N * N];
    for y in 0..N {
        for x in 0..N {
            heights[y * N + x] = height(kind, x as f64 / N as f64, y as f64 / N as f64);
        }
    }
    let mut img = Image {
        w: N,
        h: N,
        rgb: vec![0; N * N * 3],
    };
    for y in 0..N {
        for x in 0..N {
            let dx = heights[y * N + ((x + 1) & 127)] - heights[y * N + (x.wrapping_sub(1) & 127)];
            let dy = heights[((y + 1) & 127) * N + x] - heights[(y.wrapping_sub(1) & 127) * N + x];
            let (nx, ny) = (-2.0 * dx, -2.0 * dy);
            let inv = 1.0 / (nx * nx + ny * ny + 1.0).sqrt();
            let i = (y * N + x) * 3;
            for (channel, value) in [nx * inv, ny * inv, inv].into_iter().enumerate() {
                img.rgb[i + channel] = ((value * 0.5 + 0.5) * 255.0).round() as u8;
            }
        }
    }
    let tmp = std::env::temp_dir().join(format!(
        "ff_grain_{}_{}_{}.png",
        kind.as_str(),
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let mut png = Png::new(&tmp, N, N)?;
    png.rows(&img)?;
    let staged = png.staged()?;
    let bytes = std::fs::read(&staged.tmp)?;
    drop(staged);
    let _ = CACHE[slot].set(bytes.clone());
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grain_pngs_are_nonflat_and_tile_continuously() {
        for kind in [
            GrainKind::Cloth,
            GrainKind::Leather,
            GrainKind::Hammered,
            GrainKind::Brushed,
            GrainKind::Wood,
        ] {
            let png = build_grain_normal_png(kind).unwrap();
            assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
            assert_eq!(&png[12..16], b"IHDR");
            assert_eq!(&png[16..24], &[0, 0, 0, 128, 0, 0, 0, 128]);
            let mut at = 8;
            let mut z = Vec::new();
            while at < png.len() {
                let len = u32::from_be_bytes(png[at..at + 4].try_into().unwrap()) as usize;
                if &png[at + 4..at + 8] == b"IDAT" {
                    z.extend_from_slice(&png[at + 8..at + 8 + len]);
                }
                at += len + 12;
            }
            let mut pos = 2;
            let mut raw = Vec::new();
            loop {
                let last = z[pos] & 1 != 0;
                assert_eq!(z[pos] & 6, 0);
                let len = u16::from_le_bytes([z[pos + 1], z[pos + 2]]) as usize;
                assert_eq!(u16::from_le_bytes([z[pos + 3], z[pos + 4]]), !(len as u16));
                raw.extend_from_slice(&z[pos + 5..pos + 5 + len]);
                pos += 5 + len;
                if last {
                    break;
                }
            }
            assert_eq!(raw.len(), N * (1 + 3 * N));
            let mut rgb = Vec::with_capacity(N * N * 3);
            for row in raw.as_chunks::<{ 1 + 3 * N }>().0 {
                assert_eq!(row[0], 0);
                rgb.extend_from_slice(&row[1..]);
            }
            assert!(
                rgb.as_chunks::<3>()
                    .0
                    .iter()
                    .any(|&pixel| pixel != [128, 128, 255]),
                "{kind:?}"
            );
            for horizontal in [true, false] {
                let mut seam = 0u64;
                let mut inside = 0u64;
                for line in 0..N {
                    for p in 0..N {
                        let index = |q: usize| {
                            if horizontal {
                                (line * N + q) * 3
                            } else {
                                (q * N + line) * 3
                            }
                        };
                        for channel in 0..3 {
                            let delta = rgb[index(p) + channel]
                                .abs_diff(rgb[index((p + 1) & 127) + channel])
                                as u64;
                            if p == N - 1 {
                                seam += delta;
                            } else {
                                inside += delta;
                            }
                        }
                    }
                }
                assert!(
                    seam * 127 <= inside * 3 + 127 * N as u64 * 2,
                    "{kind:?} horizontal={horizontal} seam={seam} inside={inside}"
                );
            }
        }
    }
}
