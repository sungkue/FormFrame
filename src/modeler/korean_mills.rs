//! A mill has one low work room. The water side stays clear of the entry.
use super::{Frame, R, Roof, V};
use std::f64::consts::TAU;

const OAK: u32 = 0x755439;
const END: u32 = 0xab855a;
const WET: u32 = 0x523f31;
const STONE: u32 = 0x908a7b;

pub(super) fn build(f: &mut Frame, id: u32, variant: u32, seed: u32) -> R<()> {
    let wheel = id == 9;
    let west = -2.56;
    let east = if wheel { 0.48 } else { 1.94 };
    let cx = (west + east) * 0.5;
    let w = (east - west) * 0.5;
    let z = 1.22;
    let h = 2.13 + 0.04 * f64::from(seed % 4);
    let cut = if wheel { cx } else { 0.56 };
    let finish = if variant == 0 {
        Roof::Straw
    } else {
        Roof::Shingle
    };
    f.roof(
        V(cx, h, 0.),
        w + 0.44,
        z + 0.47,
        if variant == 0 { 0.86 } else { 1.01 },
        finish,
        seed,
    )?;
    // The left bay contains a small grain store. In the open bay the
    // axle runs between posts, with neither a wall nor a sill in its path.
    for x in [west, cut, east] {
        for s in [-1., 1.] {
            f.block(V(x, 0.12, s * z), [0.34, 0.24, 0.33], STONE)?;
            f.rod(V(x, 0.24, s * z), V(x, h, s * z), 0.092, OAK)?;
            f.block(V(x, h - 0.19, s * z), [0.26, 0.11, 0.29], WET)?;
            f.beam(
                V(x, h - 0.53, s * z),
                V(x, h - 0.06, s * (z - 0.48)),
                0.079,
                OAK,
            )?;
        }
        f.block(V(x, h - 0.04, 0.), [0.14, 0.17, 2. * z + 0.62], OAK)?;
    }
    for s in [-1., 1.] {
        f.block(V(cx, h - 0.07, s * z), [2. * w + 0.55, 0.14, 0.16], WET)?;
    }
    let mid = (west + cut) * 0.5;
    let span = cut - west;
    f.block(V(mid, 0.13, 0.), [span, 0.25, 2. * z], STONE)?;
    for j in 0..14 {
        let zz = z * ((j as f64 + 0.5) / 7. - 1.);
        f.block(
            V(mid, 0.274, zz),
            [span, 0.047, z / 7. - 0.008],
            if j % 3 == 0 { END } else { OAK },
        )?;
    }
    for j in 0..11 {
        let yy = 0.31 + (h - 0.52) * (j as f64 + 0.5) / 11.;
        let colour = [0x836346, 0x99764f, 0x956f4c][j % 3];
        f.block(
            V(west, yy, 0.),
            [0.085, (h - 0.52) / 11. - 0.009, 2. * z - 0.09],
            colour,
        )?;
        f.block(
            V(mid, yy, -z),
            [span - 0.09, (h - 0.52) / 11. - 0.009, 0.085],
            colour,
        )?;
    }
    // A plastered panel and its lattice leave a full door opening beside them.
    let panel = span - 0.94;
    let mx = west + panel * 0.5;
    f.block(
        V(mx, (h + 0.11) * 0.5, z),
        [panel, h - 0.5, 0.083],
        0xcbb98f,
    )?;
    f.block(
        V(west + panel, (h + 0.11) * 0.5, z),
        [0.097, h - 0.49, 0.12],
        OAK,
    )?;
    f.block(V(mx, 1.39, z + 0.05), [panel * 0.63, 0.52, 0.04], WET)?;
    for k in -2..=2 {
        f.block(
            V(mx + panel * 0.12 * k as f64, 1.39, z + 0.08),
            [0.028, 0.55, 0.024],
            END,
        )?;
    }
    for y in [1.13, 1.39, 1.65] {
        f.block(V(mx, y, z + 0.09), [panel * 0.68, 0.035, 0.027], OAK)?;
    }
    f.block(V(cut - 0.49, 0.09, z + 0.24), [0.88, 0.18, 0.39], STONE)?;
    if wheel {
        waterwheel(f, variant, seed)
    } else {
        pestle(f, seed)
    }
}

fn waterwheel(f: &mut Frame, variant: u32, seed: u32) -> R<()> {
    let y = if variant == 0 { 1.39 } else { 1.58 };
    let r = y - 0.18;
    let x = 1.67;
    for xx in [0.62, 2.44] {
        f.block(V(xx, 0.11, 0.), [0.39, 0.22, 0.54], STONE)?;
        f.block(V(xx, y * 0.5, 0.), [0.16, y, 0.18], OAK)?;
        for s in [-1., 1.] {
            f.beam(V(xx, 0., s * 0.69), V(xx, y - 0.24, 0.), 0.108, WET)?;
        }
        f.block(V(xx, y - 0.14, 0.), [0.24, 0.13, 0.35], END)?;
    }
    // Drop water just behind the crown. The channel bottom clears the
    // complete swept disc, even on the larger variant.
    let top = y + r + 0.21;
    for xx in [1.24, 2.1] {
        f.block(V(xx, top / 2., -1.65), [0.111, top, 0.111], OAK)?;
    }
    f.block(V(x, top - 0.11, -1.65), [1.12, 0.12, 0.17], WET)?;
    f.block(V(x, top, -1.22), [0.53, 0.094, 1.85], OAK)?;
    for side in [-1., 1.] {
        f.block(
            V(x + 0.25 * side, top + 0.103, -1.22),
            [0.055, 0.15, 1.85],
            WET,
        )?;
    }
    let start = f.0.parts.len();
    f.rod(V(-0.32, y, 0.), V(2.66, y, 0.), 0.08, WET)?;
    f.rod(V(x - 0.41, y, 0.), V(x + 0.41, y, 0.), 0.19, OAK)?;
    let n = 16 + 2 * (seed % 4);
    for k in 0..n {
        let angle = TAU * k as f64 / n as f64;
        let radius = |a: f64| V(0., a.cos(), a.sin());
        let a = radius(angle);
        let b = radius(angle + TAU / n as f64);
        for side in [-1., 1.] {
            let c = V(x + side * 0.273, y, 0.);
            f.beam(c + a * r, c + b * r, 0.083, OAK)?;
            f.beam(c + a * (r - 0.19), c + b * (r - 0.19), 0.061, WET)?;
            if k % 2 == 0 {
                f.beam(c + a * 0.12, c + a * r, 0.071, OAK)?;
            }
            f.rod(c + a * r, c + a * r + V(side * 0.061, 0., 0.), 0.03, END)?;
        }
        for j in 0..4 {
            let p = V(x, y, 0.) + a * (r - 0.192 + 0.058 * j as f64);
            f.beam(
                p - V(0.245, 0., 0.),
                p + V(0.245, 0., 0.),
                0.06,
                if k % 3 == 0 { END } else { OAK },
            )?;
        }
    }
    for part in &mut f.0.parts[start..] {
        part.name.insert_str(0, "wheel_")
    }
    Ok(())
}

fn pestle(f: &mut Frame, seed: u32) -> R<()> {
    // Unity turns the model half a turn about Y before rotating X. Positive
    // local Z is therefore the rising pestle, negative Z the filling scoop.
    let x = 1.25;
    for xx in [x - 0.39, x + 0.39] {
        f.block(V(xx, 0.13, 0.), [0.28, 0.26, 0.34], STONE)?;
        f.block(V(xx, 0.52, 0.), [0.15, 0.68, 0.16], OAK)?;
    }
    let z = 1.16 + 0.06 * f64::from(seed % 4);
    f.rod(V(x, 0., z), V(x, 0.19, z), 0.33, STONE)?;
    f.rod(V(x, 0.19, z), V(x, 0.2, z), 0.19, WET)?;
    for j in 0..16 {
        let p = |k: u32| {
            let t = TAU * k as f64 / 16.;
            V(x + 0.26 * t.cos(), 0.225, z + 0.26 * t.sin())
        };
        f.beam(p(j), p(j + 1), 0.108, STONE)?;
    }
    f.block(V(x, 1.33, -1.79), [0.32, 0.083, 0.74], WET)?;
    for s in [-1., 1.] {
        f.block(V(x + s * 0.15, 1.398, -1.79), [0.046, 0.114, 0.74], OAK)?;
        f.block(V(x + s * 0.36, 0.59, -1.91), [0.085, 1.18, 0.085], OAK)?;
    }
    f.block(V(x, 1.23, -1.91), [0.89, 0.12, 0.14], WET)?;
    let start = f.0.parts.len();
    f.rod(V(x - 0.55, 0.86, 0.), V(x + 0.55, 0.86, 0.), 0.071, WET)?;
    f.block(V(x, 0.86, z * 0.5 - 0.22), [0.17, 0.17, z + 0.69], OAK)?;
    f.rod(V(x, 0.204, z), V(x, 1.06, z), 0.087, END)?;
    f.block(V(x, 0.802, -1.15), [0.48, 0.085, 1.29], OAK)?;
    for s in [-1., 1.] {
        f.block(V(x + s * 0.216, 0.94, -1.15), [0.053, 0.23, 1.29], END)?;
        f.block(V(x, 0.94, -1.15 + s * 0.616), [0.385, 0.23, 0.06], WET)?;
    }
    for part in &mut f.0.parts[start..] {
        part.name.insert_str(0, "lever_")
    }
    Ok(())
}
#[test]
fn mechanism_stays_clear_through_its_stroke() -> R<()> {
    for variant in 0..2 {
        let axle = if variant == 0 { 1.39 } else { 1.58 };
        for id in [9, 10] {
            let scene = super::generate(id, variant, 3)?;
            let prefix = if id == 9 { "wheel_" } else { "lever_" };
            let parts: Vec<_> = scene
                .parts
                .iter()
                .filter(|p| p.name.starts_with(prefix))
                .collect();
            assert!(!parts.is_empty());
            for v in parts.iter().flat_map(|p| &p.mesh.pos) {
                if id == 9 {
                    // The lower rim never dips into the terrain. The upper
                    // rim clears the trough, even halfway between paddles.
                    assert!((v.1 - axle).hypot(v.2) < axle);
                } else {
                    for angle in 0..=12 {
                        let (s, c) = (angle as f64).to_radians().sin_cos();
                        let y = 0.86 + (v.1 - 0.86) * c + v.2 * s;
                        assert!(y > 0.19 && y < 1.7);
                    }
                }
            }
        }
    }
    Ok(())
}
