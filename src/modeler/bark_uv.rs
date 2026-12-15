//! Bark for untransformed `tube(..., cap=False)` meshes (`build::mesh::tube`): metric UVs, then sculpt.
use super::RawMesh;
use crate::{R, V, fail_hint};
use std::collections::BTreeMap;
use std::f64::consts::TAU;
use std::sync::OnceLock;

const HINT: &str = "apply bark_uv() once, directly to an untransformed tube(..., cap=False)";

/// Displacement scan of the bark albedo/normal set: row 0 is V = 0, one tile spans `SCAN_METERS`.
static SCAN: &[u8; SCAN_N * SCAN_N] = include_bytes!("surfaces/cedar_height.raw");
const SCAN_N: usize = 512;
const SCAN_METERS: [f64; 2] = [1.0, 2.0];

/// UV offset in meters that the script's `bark_uv(seed)` adds after sculpting; keep both in step.
fn scan_phase(seed: u32) -> [f64; 2] {
    let h = seed.wrapping_mul(2654435761);
    [f64::from(h & 65535) / 32768.0, f64::from(h >> 16) / 32768.0]
}

/// Integral of the zero-mean, endlessly tiled scan from the origin to `(x, y)` in texels.
fn scan_integral(x: f64, y: f64) -> f64 {
    static SUMS: OnceLock<Vec<f64>> = OnceLock::new();
    const W: usize = SCAN_N + 1;
    let sums = SUMS.get_or_init(|| {
        let mean = SCAN.iter().map(|&b| f64::from(b)).sum::<f64>() / SCAN.len() as f64;
        let mut s = vec![0.0; W * W];
        for j in 0..SCAN_N {
            let mut row = 0.0;
            for i in 0..SCAN_N {
                row += (f64::from(SCAN[j * SCAN_N + i]) - mean) / 255.0;
                s[(j + 1) * W + i + 1] = s[j * W + i + 1] + row;
            }
        }
        s
    });
    let size = SCAN_N as f64;
    let within = |x: f64, y: f64| {
        let (i, j) = ((x as usize).min(SCAN_N - 1), (y as usize).min(SCAN_N - 1));
        let (fx, fy) = (x - i as f64, y - j as f64);
        let at = |i: usize, j: usize| sums[j * W + i];
        (at(i, j) * (1.0 - fx) + at(i + 1, j) * fx) * (1.0 - fy)
            + (at(i, j + 1) * (1.0 - fx) + at(i + 1, j + 1) * fx) * fy
    };
    // Whole tiles in both directions integrate to zero, so only the partial strips remain.
    let (tx, ty) = (x.div_euclid(size), y.div_euclid(size));
    let (x, y) = (x.rem_euclid(size), y.rem_euclid(size));
    within(x, y) + tx * within(size, y) + ty * within(x, size)
}

/// Mean scan height (zero-mean, full range 1) over a box of `span` meters centered on `at`.
fn scan_height(at: [f64; 2], span: [f64; 2]) -> f64 {
    let edges = |i: usize| {
        let k = SCAN_N as f64 / SCAN_METERS[i];
        let half = 0.5 * (span[i] * k).max(1.0);
        (at[i] * k - half, at[i] * k + half)
    };
    let ((x0, x1), (y0, y1)) = (edges(0), edges(1));
    (scan_integral(x1, y1) - scan_integral(x0, y1) - scan_integral(x1, y0) + scan_integral(x0, y0))
        / ((x1 - x0) * (y1 - y0))
}

/// [`scan_height`] around a tube: the last stretch before `u = circ` blends into the scan left of
/// `u = 0`, so the relief closes although the circumference is not a whole number of tiles.
fn scan_around(u: f64, v: f64, circ: f64, span: [f64; 2], phase: [f64; 2]) -> f64 {
    let h = |u: f64| scan_height([u + phase[0], v + phase[1]], span);
    let w = smoothstep(0.85 * circ, circ, u);
    if w > 0.0 {
        h(u) * (1.0 - w) + h(u - circ) * w
    } else {
        h(u)
    }
}

/// Rewrites tube UVs `(phase, arc fraction)` to meters: `U` around the mean circumference, `V`
/// along the centerline arc. The seam copy keeps `U = C` so no triangle wraps across the texture.
pub(super) fn apply(mesh: &mut RawMesh) -> R<()> {
    if !mesh.uv.iter().flatten().all(|x| (0.0..=1.0).contains(x)) {
        return fail_hint(
            "bark_uv: tube UVs must lie in [0, 1]; this mesh is already in meters or is not a tube",
            HINT,
        );
    }
    let t = Tube::of(mesh)?;
    let (mut arc, mut area) = (0.0, 0.0);
    for w in t.rings.windows(2) {
        arc += (w[1].c - w[0].c).len();
        area += 0.5 * (w[0].r + w[1].r) * (w[1].v - w[0].v);
    }
    let span = t.rings[t.rings.len() - 1].v - t.rings[0].v;
    let (circ, len) = (TAU * area / span, arc / span);
    if !(circ > 0.0 && len > 0.0 && circ.is_finite() && len.is_finite()) {
        return fail_hint(
            format!("bark_uv: degenerate tube (circumference {circ} m, length {len} m)"),
            "give the tube a positive radius and a path with distinct points",
        );
    }
    for uv in &mut mesh.uv {
        *uv = [
            (f64::from(uv[0]) * circ) as f32,
            (f64::from(uv[1]) * len) as f32,
        ];
    }
    Ok(())
}

/// Sculpts a metric-UV tube from [`apply`] into wood: asymmetric lobed sections, a base collar,
/// buttress roots on thick trunks, ribs, ridges, branch scars and scanned bark relief aligned with
/// the bark texture, sized in meters and faded on twigs.
/// Rings keep their centers, seam copies stay on their twins, and normals are recomputed smooth.
pub(super) fn sculpt(mesh: &mut RawMesh, seed: u32) -> R<()> {
    let t = Tube::of(mesh)?;
    let (first, last) = (t.rings[0], t.rings[t.rings.len() - 1]);
    let base_first = first.r >= last.r;
    let r_base = first.r.max(last.r);
    // Mix in the base position so sibling tubes sharing one seed still differ.
    let base = if base_first { first.c } else { last.c };
    let mix = base.a().iter().fold(seed, |h, x| {
        h.rotate_left(11) ^ ((x * 1e3).round() as i64 as u32)
    });
    let rnd = |i: u32| {
        let mut x = mix ^ i.wrapping_mul(0x9E37_79B9);
        x ^= x >> 16;
        x = x.wrapping_mul(0x7FEB_352D);
        x ^= x >> 15;
        x = x.wrapping_mul(0x846C_A68B);
        x ^= x >> 16;
        f64::from(x) / 4_294_967_296.0
    };
    // (harmonic, relative amplitude, phase); a harmonic needs 2k < segs to avoid aliasing.
    let lobes: Vec<(f64, f64, f64)> = [2u32, 3]
        .into_iter()
        .filter(|&k| 2 * k < t.segs as u32)
        .map(|k| {
            (
                f64::from(k),
                0.025 + 0.025 * rnd(2 * k),
                TAU * rnd(2 * k + 1),
            )
        })
        .collect();
    let len_phase = TAU * rnd(9);
    let bt = smoothstep(0.08, 0.3, r_base);
    let nb = 4 + (rnd(10) * 3.0) as u32;
    let roots: Vec<(f64, f64)> = (0..nb)
        .map(|j| {
            let ang = TAU * (f64::from(j) + 0.6 * (rnd(11 + j) - 0.5)) / f64::from(nb);
            (ang, 0.25 + 0.45 * rnd(20 + j))
        })
        .collect();
    // Ribs about 9 cm apart and finer ridges about 5 cm apart, capped by what the segments resolve.
    let circ = TAU * t.rings.iter().map(|g| g.r).sum::<f64>() / t.rings.len() as f64;
    let count = |pitch: f64, cap: usize| match ((circ / pitch).round() as usize).min(cap) {
        0..=2 => 0.0,
        n => n as f64,
    };
    let nf = count(0.09, t.segs / 3);
    let nr = count(0.05, t.segs.saturating_sub(1) / 2);
    let len = last.v - first.v;
    let gap = t
        .rings
        .windows(2)
        .map(|w| w[1].v - w[0].v)
        .fold(0.0, f64::max);
    // Variation along the grain spans at least four rings.
    let wave = TAU / (4.0 * gap).max(1.3);
    let col = TAU / t.segs as f64;
    // Healed branch scars (distance from base, angle, half-width), clear of the flare and the tip.
    let scars = if r_base < 0.06 {
        0
    } else {
        ((len - 4.0 * r_base) / 0.7).clamp(0.0, 8.0) as u32
    };
    let knots: Vec<(f64, f64, f64)> = (0..scars)
        .filter(|j| rnd(40 + 4 * j) < 0.6)
        .map(|j| {
            let d = 2.0 * r_base + 0.7 * (f64::from(j) + rnd(41 + 4 * j));
            (d, TAU * rnd(42 + 4 * j), 0.035 + 0.02 * rnd(43 + 4 * j))
        })
        .collect();
    // Averaging the scan over two vertex spacings removes what the mesh would alias.
    let seam = f64::from(t.seam_u);
    let (span, phase) = ([2.0 * seam / t.segs as f64, 2.0 * gap], scan_phase(seed));
    let mut pos = mesh.pos.clone();
    for (i, p) in pos.iter_mut().enumerate() {
        let g = t.rings[t.of[i]];
        if g.r <= 0.0 {
            continue;
        }
        let [u, v] = mesh.uv[i].map(f64::from);
        let th = if mesh.uv[i][0] >= t.seam_u {
            0.0
        } else {
            TAU * u / f64::from(t.seam_u)
        };
        let d = if base_first { v - first.v } else { last.v - v };
        let swell = 0.75 + 0.25 * (TAU * v / 1.7 + len_phase).sin();
        let lobe: f64 = lobes
            .iter()
            .map(|&(k, a, ph)| a * swell * (k * (th - ph - 0.25 * v)).cos())
            .sum();
        let collar = 0.12 * (-d / (1.5 * r_base)).exp();
        let root: f64 = roots
            .iter()
            .map(|&(ang, a)| a * (6.0 * ((th - ang).cos() - 1.0)).exp())
            .sum();
        let buttress = bt * (-d / (1.2 * r_base)).exp() * (0.15 + root);
        // Uneven rib spacing with a slow wander; whole harmonics of `th` keep the seam closed.
        let x = th + 0.2 * (th + TAU * rnd(30)).sin() - 0.12 * v;
        let wander = 0.5 * (wave * v + TAU * rnd(31)).sin();
        let mut relief = 0.0;
        if nf > 0.0 {
            // Rounded ribs meeting in narrow furrows; 2/pi is the mean of |cos|.
            let rib = (0.5 * (nf * x + wander)).cos().abs() - 2.0 / std::f64::consts::PI;
            let fade = 0.7 + 0.3 * (2.0 * th + wave * v + TAU * rnd(32)).sin();
            relief += (0.07 * g.r).min(0.014) * fade * rib;
        }
        if nr > 0.0 {
            relief += (0.02 * g.r).min(0.003) * (nr * x - wander + TAU * rnd(33)).cos();
        }
        for &(kd, ang, w) in &knots {
            // Coarse meshes get a wider, proportionally lower swelling instead of a one-vertex spike.
            let (wu, wv) = (w.max(0.7 * col * g.r), (1.3 * w).max(0.7 * gap));
            let q = (1.0 - (th - ang).cos()) * (g.r / wu).powi(2) + 0.5 * ((d - kd) / wv).powi(2);
            let hollow = if col * g.r < 0.5 * w && gap < 0.5 * w {
                0.8 * (-4.0 * q).exp()
            } else {
                0.0
            };
            relief += 0.4 * w * (w / wu) * ((-q).exp() - hollow);
        }
        // Below 5 mm radius the fade under `s` drops all relief, so twigs skip the lookup.
        if g.r > 0.005 {
            let u = if mesh.uv[i][0] >= t.seam_u { 0.0 } else { u };
            relief += (0.06 * g.r).min(0.012) * scan_around(u, v, seam, span, phase);
        }
        // Fade the relief where this tube meets another; a thick base keeps it down to the ground.
        let ends = bt.max(smoothstep(0.0, 2.0 * r_base, d))
            * smoothstep(0.0, 2.0 * first.r.min(last.r), len - d);
        let s =
            1.0 + smoothstep(0.005, 0.04, g.r) * (lobe + collar + buttress + ends * relief / g.r);
        *p = g.c + (*p - g.c) * s.max(0.5);
    }
    // Lobes and roots pull the centroid; shift each ring back as a whole so the axis stays put.
    let mut sums = vec![(V::default(), 0.0); t.rings.len()];
    for (i, p) in pos.iter().enumerate() {
        if mesh.uv[i][0] < t.seam_u {
            let e = &mut sums[t.of[i]];
            *e = (e.0 + *p, e.1 + 1.0);
        }
    }
    for (i, p) in pos.iter_mut().enumerate() {
        let (s, n) = sums[t.of[i]];
        *p = *p + (t.rings[t.of[i]].c - s * (1.0 / n));
    }
    let mut acc = vec![V::default(); pos.len()];
    for tri in &mesh.tris {
        let [a, b, c] = (*tri).map(|i| i as usize);
        let f = (pos[b] - pos[a]).cross(pos[c] - pos[a]).unit();
        // Corner-angle weights keep the quad diagonals from tilting the shading of the ribs.
        for (k, m, n) in [(a, b, c), (b, c, a), (c, a, b)] {
            let (e, g) = (pos[m] - pos[k], pos[n] - pos[k]);
            acc[k] = acc[k] + f * e.cross(g).len().atan2(e.dot(g));
        }
    }
    // Seam twins and pole fans share a position: sum them so the seam shades smoothly.
    let key = |p: &V| p.a().map(f64::to_bits);
    let mut weld: BTreeMap<[u64; 3], V> = BTreeMap::new();
    for (p, a) in pos.iter().zip(&acc) {
        let e = weld.entry(key(p)).or_default();
        *e = *e + *a;
    }
    let mut nrm: Vec<V> = pos.iter().map(|p| weld[&key(p)].unit()).collect();
    let outward: f64 = (0..pos.len())
        .map(|i| nrm[i].dot(pos[i] - t.rings[t.of[i]].c))
        .sum();
    if outward < 0.0 {
        nrm.iter_mut().for_each(|n| *n = -*n);
    }
    mesh.pos = pos;
    mesh.nrm = nrm;
    Ok(())
}

fn smoothstep(a: f64, b: f64, x: f64) -> f64 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[derive(Clone, Copy)]
struct Ring {
    v: f64,
    c: V,
    r: f64,
}

/// Rings sorted by `v`, each vertex's ring, the seam column's `u`, and segments per ring.
struct Tube {
    rings: Vec<Ring>,
    of: Vec<usize>,
    seam_u: f32,
    segs: usize,
}

impl Tube {
    fn of(m: &RawMesh) -> R<Tube> {
        if m.uv.len() != m.pos.len() {
            return fail_hint(
                format!(
                    "bark_uv: mesh has {} UVs for {} vertices",
                    m.uv.len(),
                    m.pos.len()
                ),
                HINT,
            );
        }
        if !m.uv.iter().all(|uv| uv[1].is_finite() && uv[1] >= 0.0) {
            return fail_hint(
                "bark_uv: tube V coordinates must be finite and nonnegative",
                HINT,
            );
        }
        // Rings share one exact v; nonnegative f32 bits sort like the values (+0.0 folds -0.0).
        let key = |uv: &[f32; 2]| (uv[1] + 0.0).to_bits();
        // Seam copies (u = max) repeat column 0.
        let seam_u = m.uv.iter().fold(0.0f32, |a, uv| a.max(uv[0]));
        let mut sums: BTreeMap<u32, (V, f64)> = BTreeMap::new();
        for (p, uv) in m.pos.iter().zip(&m.uv).filter(|(_, uv)| uv[0] < seam_u) {
            let e = sums.entry(key(uv)).or_default();
            *e = (e.0 + *p, e.1 + 1.0);
        }
        let keys: Vec<u32> = sums.keys().copied().collect();
        let segs = sums.values().fold(0.0, |a: f64, s| a.max(s.1)) as usize;
        let mut rings: Vec<Ring> = sums
            .iter()
            .map(|(k, (s, n))| Ring {
                v: f64::from(f32::from_bits(*k)),
                c: *s * (1.0 / n),
                r: 0.0,
            })
            .collect();
        let mut rmin = vec![f64::INFINITY; rings.len()];
        let mut of = Vec::with_capacity(m.pos.len());
        for (p, uv) in m.pos.iter().zip(&m.uv) {
            let Ok(i) = keys.binary_search(&key(uv)) else {
                return fail_hint(
                    format!("bark_uv: vertex row v={} holds only seam copies", uv[1]),
                    HINT,
                );
            };
            let d = (*p - rings[i].c).len();
            rings[i].r = rings[i].r.max(d);
            rmin[i] = rmin[i].min(d);
            of.push(i);
        }
        let rmax = rings.iter().fold(0.0, |a: f64, g| a.max(g.r));
        if rings.len() < 2 || rmax <= 0.0 {
            return fail_hint(
                "bark_uv: need at least two rings with a positive radius",
                HINT,
            );
        }
        // A tube ring is a circle around its centroid; anything else is not ours to remap.
        if let Some((g, lo)) = rings
            .iter()
            .zip(&rmin)
            .find(|&(g, &lo)| g.r - lo > 1e-4 * rmax)
        {
            return fail_hint(
                format!(
                    "bark_uv: ring at v={} is not circular (radius {lo} to {}); it was transformed, merged or already sculpted",
                    g.v, g.r
                ),
                HINT,
            );
        }
        Ok(Tube {
            rings,
            of,
            seam_u,
            segs,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Open tube along +Z with `m` segments; `rings` are `(z, radius)`, column `m` is the seam copy.
    fn tube_mesh(rings: &[(f64, f64)], m: usize) -> RawMesh {
        let mut mesh = RawMesh::default();
        let h = rings[rings.len() - 1].0;
        for (i, &(z, r)) in rings.iter().enumerate() {
            for j in 0..=m {
                let a = TAU * (j % m) as f64 / m as f64;
                mesh.pos.push(V(r * a.cos(), r * a.sin(), z));
                mesh.uv.push([j as f32 / m as f32, (z / h) as f32]);
                if i > 0 && j < m {
                    let (p, c) = (((i - 1) * (m + 1) + j) as u32, (i * (m + 1) + j) as u32);
                    mesh.tris.push([p, p + 1, c + 1]);
                    mesh.tris.push([p, c + 1, c]);
                }
            }
        }
        mesh
    }

    #[test]
    fn tube_uv_becomes_meters_and_non_tube_is_rejected() {
        let (r, h) = (0.5, 2.0);
        let mut mesh = tube_mesh(&[(0.0, r), (h, r)], 6);
        let mut bad = RawMesh {
            uv: vec![[0.5, 2.0]; mesh.pos.len()],
            ..mesh.clone()
        };
        apply(&mut mesh).unwrap();
        let seam = mesh.uv[mesh.uv.len() - 1];
        assert!((f64::from(seam[0]) - TAU * r).abs() < 1e-5);
        assert!((f64::from(seam[1]) - h).abs() < 1e-5);
        assert!(apply(&mut bad).is_err());
        assert_eq!(bad.uv, vec![[0.5, 2.0]; mesh.pos.len()]);
        assert!(apply(&mut mesh).is_err(), "a second apply must be refused");
    }

    #[test]
    fn sculpt_shapes_trunks_spares_twigs_and_keeps_seams_centers_normals() {
        let m = 24;
        let trunk: Vec<(f64, f64)> = (0..=10)
            .map(|i| (0.3 * i as f64, 0.4 - 0.02 * i as f64))
            .collect();
        let twig: Vec<(f64, f64)> = (0..=10)
            .map(|i| (0.03 * i as f64, 0.006 - 0.0003 * i as f64))
            .collect();
        for (rings, thick) in [(trunk, true), (twig, false)] {
            let mut mesh = tube_mesh(&rings, m);
            apply(&mut mesh).unwrap();
            sculpt(&mut mesh, 7).unwrap();
            for (i, &(z, r)) in rings.iter().enumerate() {
                let row = &mesh.pos[i * (m + 1)..(i + 1) * (m + 1)];
                assert_eq!(row[m].a(), row[0].a(), "seam twin moved apart");
                let c = row[..m].iter().fold(V::default(), |a, p| a + *p) * (1.0 / m as f64);
                assert!((c - V(0.0, 0.0, z)).len() < 1e-9, "ring center moved");
                let dev = row[..m]
                    .iter()
                    .map(|p| (V(p.0, p.1, 0.0).len() / r - 1.0).abs())
                    .fold(0.0, f64::max);
                if thick && i == 0 {
                    assert!(dev > 0.2, "trunk base lacks buttress flare: {dev}");
                }
                if thick {
                    assert!(dev > 0.01, "trunk ring {i} stayed circular");
                } else {
                    assert!(dev < 0.02, "twig ring {i} changed by {dev}");
                }
            }
            assert_eq!(mesh.nrm.len(), mesh.pos.len());
            for (n, p) in mesh.nrm.iter().zip(&mesh.pos) {
                assert!((n.len() - 1.0).abs() < 1e-9 && n.dot(V(p.0, p.1, 0.0)) > 0.0);
            }
            if thick {
                assert!(
                    sculpt(&mut mesh, 7).is_err(),
                    "a second sculpt must be refused"
                );
            }
        }
    }

    #[test]
    fn scan_lookup_hits_texels_tiles_filters_and_closes_the_seam() {
        let mean = SCAN.iter().map(|&b| f64::from(b)).sum::<f64>() / SCAN.len() as f64;
        let n = SCAN_N as f64;
        for (i, j) in [(0, 0), (511, 3), (200, 511)] {
            let at = [(i as f64 + 0.5) / n, 2.0 * (j as f64 + 0.5) / n];
            let want = (f64::from(SCAN[j * SCAN_N + i]) - mean) / 255.0;
            assert!((scan_height(at, [0.0; 2]) - want).abs() < 1e-6);
            let tiled = scan_height([at[0] - 1.0, at[1] + 4.0], [0.0; 2]);
            assert!(
                (tiled - want).abs() < 1e-6,
                "scan does not repeat every 1 m x 2 m"
            );
        }
        assert!(
            scan_height([0.3, 0.7], SCAN_METERS).abs() < 1e-6,
            "a whole tile averages out"
        );
        let (circ, span) = (0.73, [0.02, 0.1]);
        let at = |u: f64| scan_around(u, 0.4, circ, span, scan_phase(3));
        assert!(
            (at(circ - 1e-7) - at(0.0)).abs() < 1e-4,
            "relief steps at the seam"
        );
    }

    #[test]
    fn trunk_relief_follows_the_scan_under_the_script_uv_offset() {
        let (m, r, seed) = (192, 0.3, 7u32);
        let rings: Vec<(f64, f64)> = (0..=300).map(|i| (0.01 * i as f64, r)).collect();
        let mut mesh = tube_mesh(&rings, m);
        apply(&mut mesh).unwrap();
        sculpt(&mut mesh, seed).unwrap();
        // The offset script.rs adds to the UVs, in meters.
        let h = seed.wrapping_mul(2654435761);
        let off = [f64::from(h & 65535) / 32768.0, f64::from(h >> 16) / 32768.0];
        let span = [2.0 * TAU * r / m as f64, 0.02];
        let (mut xy, mut xx) = (0.0, 0.0);
        // Ring-to-ring steps cancel the slow sculpted shapes; stay clear of the seam blend.
        for i in 150..220 {
            for j in 0..m * 4 / 5 {
                let sample = |i: usize| {
                    let k = i * (m + 1) + j;
                    let (p, uv) = (mesh.pos[k], mesh.uv[k].map(f64::from));
                    (
                        p.0.hypot(p.1),
                        0.012 * scan_height([uv[0] + off[0], uv[1] + off[1]], span),
                    )
                };
                let ((r0, h0), (r1, h1)) = (sample(i), sample(i + 1));
                xy += (r1 - r0) * (h1 - h0);
                xx += (h1 - h0) * (h1 - h0);
            }
        }
        let slope = xy / xx;
        assert!(
            (0.5..1.5).contains(&slope),
            "relief is not aligned with the texture: {slope}"
        );
    }

    #[test]
    fn trunk_gets_many_shallow_ribs_without_bulges_or_new_triangles() {
        let m = 96;
        let rings: Vec<(f64, f64)> = (0..=60)
            .map(|i| (0.05 * i as f64, 0.3 - 0.001 * i as f64))
            .collect();
        for seed in [0, 1, 7, 12345] {
            let mut mesh = tube_mesh(&rings, m);
            apply(&mut mesh).unwrap();
            let (tris, uv) = (mesh.tris.clone(), mesh.uv.clone());
            sculpt(&mut mesh, seed).unwrap();
            assert!(
                mesh.tris == tris && mesh.uv == uv,
                "topology or UVs changed"
            );
            for (i, &(z, r)) in rings.iter().enumerate() {
                let o = i * (m + 1);
                assert_eq!(mesh.nrm[o].a(), mesh.nrm[o + m].a(), "seam normal split");
                // Between the root flare and the faded tip.
                if !(1.5..=2.2).contains(&z) {
                    continue;
                }
                let rad: Vec<f64> = mesh.pos[o..o + m].iter().map(|p| p.0.hypot(p.1)).collect();
                assert!(
                    rad.iter().all(|x| (x / r - 1.0).abs() < 0.25),
                    "gross bulge at z={z}"
                );
                let crests = (0..m)
                    .filter(|&j| rad[j] > rad[(j + m - 1) % m] && rad[j] > rad[(j + 1) % m])
                    .count();
                assert!(crests >= 10, "only {crests} ribs at z={z}");
            }
        }
    }
}
