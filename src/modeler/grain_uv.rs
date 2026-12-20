//! Physical wood-grain UVs in meters, computed in the primitive's local frame before merging.
use crate::V;

fn axis(v: V, i: usize) -> f64 {
    [v.0, v.1, v.2][i]
}

/// Sizes closer than this ratio count as equal, so float noise never turns the grain.
const TIE: f64 = 1.0 + 1e-6;

fn argmax(f: impl Fn(usize) -> f64) -> usize {
    (1..3).fold(0, |m, i| if f(i) > f(m) * TIE { i } else { m })
}

/// Grain axis (longest side) and end-cut U axis (thinnest side, whichever axis it was built along).
fn board_axes(size: V) -> (usize, usize) {
    let grain = argmax(|i| axis(size, i));
    let (a, b) = ((grain + 1) % 3, (grain + 2) % 3);
    let b_thinner = axis(size, b) * TIE < axis(size, a);
    (grain, if b_thinner { b } else { a })
}

/// Longest local extent is the board grain (U); each vertex is mapped by its own (hard) normal.
pub(super) fn apply(mesh: &mut super::RawMesh) {
    let Some(bb) = mesh.aabb() else { return };
    debug_assert_eq!(mesh.pos.len(), mesh.nrm.len());
    let (grain, thin) = board_axes(bb.max - bb.min);
    mesh.uv = mesh
        .pos
        .iter()
        .zip(&mesh.nrm)
        .map(|(&p, &n)| {
            let a = argmax(|i| axis(n, i).abs());
            // End grain (normal along the grain) runs U through the board's thickness.
            let u = if a == grain { thin } else { grain };
            let v = 3 - a - u;
            // V = N x U keeps the texture unmirrored on negative-facing sides.
            let sign = if axis(n, a) < 0.0 { -1.0 } else { 1.0 };
            let handed = if u == (a + 1) % 3 { 1.0 } else { -1.0 };
            let q = |i| axis(p, i) - axis(bb.min, i);
            [q(u) as f32, (sign * handed * q(v)) as f32]
        })
        .collect();
}

/// End cuts show fibres head-on: tighten U so long streaks read as short flecks.
const END_FLECK: f64 = 4.0;
/// Mean distance between knots along a board face, in meters.
const KNOT_SPACING: f64 = 0.8;
/// Peak cross-grain stretch at a knot; below 1 the mapping can never fold.
const KNOT_PULL: f64 = 0.6;

pub(super) fn hash01(island: usize, k: u32, seed: u32) -> f64 {
    let mut h = (island as u32).wrapping_mul(0x8da6b343) ^ k.wrapping_mul(0xd8163841) ^ seed;
    h = (h ^ (h >> 16)).wrapping_mul(0x7feb352d);
    h = (h ^ (h >> 15)).wrapping_mul(0x846ca68b);
    (h ^ (h >> 16)) as f64 / u32::MAX as f64
}

/// Triangles grouped by shared vertex indices, ordered by each group's lowest vertex.
fn islands(mesh: &super::RawMesh) -> Vec<Vec<[u32; 3]>> {
    fn find(root: &mut [usize], mut i: usize) -> usize {
        while root[i] != i {
            root[i] = root[root[i]];
            i = root[i];
        }
        i
    }
    let mut root: Vec<usize> = (0..mesh.pos.len()).collect();
    for t in &mesh.tris {
        for k in 1..3 {
            let a = find(&mut root, t[0] as usize);
            let b = find(&mut root, t[k] as usize);
            root[a.max(b)] = a.min(b);
        }
    }
    let mut groups = std::collections::BTreeMap::<usize, Vec<[u32; 3]>>::new();
    for &t in &mesh.tris {
        groups
            .entry(find(&mut root, t[0] as usize))
            .or_default()
            .push(t);
    }
    groups.into_values().collect()
}

/// Re-projects each flat face island with one shared frame, then adds per-face grain irregularity
/// and knots. Call right after `apply`: it overwrites UVs, so add any seed offset afterwards.
/// Curved islands (cylinders, welded boxes) keep the UVs from `apply`.
pub(super) fn warp(mesh: &mut super::RawMesh, seed: u32) {
    let Some(bb) = mesh.aabb() else { return };
    debug_assert_eq!(mesh.pos.len(), mesh.uv.len());
    let (grain, thin) = board_axes(bb.max - bb.min);
    for (id, tris) in islands(mesh).iter().enumerate() {
        let mut sum = V(0.0, 0.0, 0.0);
        for t in tris {
            let [a, b, c] = t.map(|i| mesh.pos[i as usize]);
            let area = (b - a).cross(c - a).len();
            for &i in t {
                sum = sum + mesh.nrm[i as usize] * area;
            }
        }
        let n = sum.unit();
        // Rounded box corners reach 0.577, so bevel rims stay with their own face.
        if tris
            .iter()
            .flatten()
            .any(|&i| mesh.nrm[i as usize].dot(n) <= 0.5)
        {
            continue;
        }
        let end = axis(n, grain).abs() > 0.8;
        let mut along = [0.0; 3];
        along[if end { thin } else { grain }] = 1.0;
        let along = V::from(along);
        // Measuring in the face plane keeps chamfers at true scale instead of smearing them.
        let u = (along - n * n.dot(along)).unit();
        let v = n.cross(u);
        let flat: std::collections::BTreeMap<u32, [f64; 2]> = tris
            .iter()
            .flatten()
            .map(|&i| {
                let q = mesh.pos[i as usize] - bb.min;
                (i, [q.dot(u), q.dot(v)])
            })
            .collect();
        let rand = |k| hash01(id, k, seed);
        let knots = if end {
            Vec::new()
        } else {
            knots(tris, &flat, rand)
        };
        let slope = (rand(0) - 0.5) * 0.03;
        let shift = rand(1);
        for (&i, &[x, y]) in &flat {
            let bend: f64 = knots
                .iter()
                .map(|&[cx, cy, r]| {
                    let (dx, dy) = ((x - cx) / (3.0 * r), (y - cy) / (1.5 * r));
                    -KNOT_PULL * (y - cy) * (-dx * dx - dy * dy).exp()
                })
                .sum();
            let x_scale = if end { END_FLECK } else { 1.0 };
            mesh.uv[i as usize] = [(x * x_scale) as f32, (y + slope * x + shift + bend) as f32];
        }
    }
}

/// `[u, v, radius]` of the knots whose whole neighbourhood is tessellated finely enough to bend.
fn knots(
    tris: &[[u32; 3]],
    flat: &std::collections::BTreeMap<u32, [f64; 2]>,
    rand: impl Fn(u32) -> f64,
) -> Vec<[f64; 3]> {
    let bounds = |k: usize| {
        flat.values()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| {
                (lo.min(p[k]), hi.max(p[k]))
            })
    };
    let ((u0, u1), (v0, v1)) = (bounds(0), bounds(1));
    // One knot per fixed-length slot: a longer board gains knots without moving the existing ones.
    let slots = ((u1 - u0) / KNOT_SPACING).ceil() as u32;
    (0..slots)
        .map(|j| {
            let r = |k| rand(3 + 3 * j + k);
            [
                u0 + KNOT_SPACING * (j as f64 + 0.25 + 0.5 * r(0)),
                v0 + (v1 - v0) * (0.25 + 0.5 * r(1)),
                // Only boards narrower than 0.2 m shrink their knots.
                (v1 - v0).min(0.2) * (0.08 + 0.06 * r(2)),
            ]
        })
        .filter(|knot| knot[0] < u1)
        .filter(|&[cx, cy, r]| {
            tris.iter().all(|t| {
                let p = t.map(|i| flat[&i]);
                let apart = |k: usize, c: f64, reach: f64| {
                    p.iter().all(|q| q[k] < c - reach) || p.iter().all(|q| q[k] > c + reach)
                };
                apart(0, cx, 6.0 * r)
                    || apart(1, cy, 3.0 * r)
                    || (0..3).all(|e| {
                        let (a, b) = (p[e], p[(e + 1) % 3]);
                        (a[0] - b[0]).hypot(a[1] - b[1]) <= r
                    })
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Top face of a 2m x 0.2m board sampled at the given X and Z coordinates.
    fn face(xs: &[f64], zs: &[f64], nrm: impl Fn(f64, f64) -> V) -> super::super::RawMesh {
        let mut m = super::super::RawMesh::default();
        for &z in zs {
            for &x in xs {
                m.pos.push(V(x, 0.0, z));
                m.nrm.push(nrm(x, z).unit());
            }
        }
        let w = xs.len() as u32;
        for j in 0..zs.len() as u32 - 1 {
            for i in 0..w - 1 {
                let a = j * w + i;
                m.tris.push([a, a + w + 1, a + 1]);
                m.tris.push([a, a + w, a + w + 1]);
            }
        }
        m
    }

    fn steps(n: usize, size: f64) -> Vec<f64> {
        (0..=n).map(|i| size * i as f64 / n as f64).collect()
    }

    fn warped(mut m: super::super::RawMesh, seed: u32) -> super::super::RawMesh {
        apply(&mut m);
        warp(&mut m, seed);
        m
    }

    /// Largest departure of V from the plane through the first row/column corners.
    fn bend(m: &super::super::RawMesh, w: usize) -> f64 {
        let v = |i: usize| m.uv[i][1] as f64;
        let (du, dv) = (v(w - 1) - v(0), v(m.pos.len() - w) - v(0));
        (0..m.pos.len())
            .map(|i| (v(i) - v(0) - du * m.pos[i].0 / 2.0 - dv * m.pos[i].2 / 0.2).abs())
            .fold(0.0, f64::max)
    }

    #[test]
    fn knots_bend_dense_faces_without_folding_and_skip_coarse_ones() {
        let up = |_: f64, _: f64| V(0.0, 1.0, 0.0);
        for seed in 0..8 {
            let coarse = warped(face(&[0.0, 2.0], &[0.0, 0.2], up), seed);
            assert!(bend(&coarse, 2) < 1e-5, "{seed}");
            let dense = warped(face(&steps(200, 2.0), &steps(40, 0.2), up), seed);
            assert!(bend(&dense, 201) > 0.002, "{seed}");
            for i in 0..dense.uv.len() - 201 {
                assert!(
                    dense.uv[i + 201][1] < dense.uv[i][1],
                    "fold at {i}, seed {seed}"
                );
            }
        }
    }

    #[test]
    fn lengthening_a_board_keeps_the_existing_grain_and_knots() {
        let up = |_: f64, _: f64| V(0.0, 1.0, 0.0);
        for seed in 0..8 {
            let short = warped(face(&steps(200, 2.0), &steps(40, 0.2), up), seed);
            let long = warped(face(&steps(280, 2.8), &steps(40, 0.2), up), seed);
            for row in 0..=40 {
                // Stay clear of 1.8 m, where the next knot may exist only on the longer board.
                for i in 0..=150 {
                    let (a, b) = (short.uv[row * 201 + i], long.uv[row * 281 + i]);
                    assert!(
                        (a[0] - b[0]).abs() < 1e-5 && (a[1] - b[1]).abs() < 1e-5,
                        "{a:?} vs {b:?}, seed {seed}"
                    );
                }
            }
        }
    }

    #[test]
    fn board_axes_ignore_authoring_axis_and_float_noise() {
        let uv = |size: V, n: V, p: V| {
            let mut m = super::super::RawMesh {
                pos: vec![V(0.0, 0.0, 0.0), size, p],
                nrm: vec![n; 3],
                ..Default::default()
            };
            apply(&mut m);
            m.uv[2]
        };
        // Same board as `uv_of` with Y and Z swapped: end-cut U still measures the thickness.
        let end = uv(V(2.0, 0.5, 0.1), V(1.0, 0.0, 0.0), V(2.0, 0.4, 0.05));
        assert_eq!(end, [0.05, -0.4]);
        for noise in [-1e-12, 0.0, 1e-12] {
            let size = V(0.3, 0.3 + noise, 0.02);
            let top = uv(size, V(0.0, 0.0, 1.0), V(0.1, 0.2, 0.02));
            assert_eq!(top, [0.1, 0.2], "grain turned by {noise}");
        }
    }

    #[test]
    fn bevel_rims_stay_in_their_face_frame() {
        // 45-degree rim normals tie between two axes, which `apply` resolves per vertex.
        let (xs, zs) = ([0.0, 0.005, 1.995, 2.0], [0.0, 0.005, 0.195, 0.2]);
        let rim =
            |t: f64, size: f64| f64::from(u8::from(t == size)) - f64::from(u8::from(t == 0.0));
        let m = warped(face(&xs, &zs, |x, z| V(rim(x, 2.0), 1.0, rim(z, 0.2))), 5);
        for t in &m.tris {
            for e in 0..3 {
                let (a, b) = (t[e] as usize, t[(e + 1) % 3] as usize);
                let (p, q) = (m.uv[a], m.uv[b]);
                let uv = f64::from(p[0] - q[0]).hypot(f64::from(p[1] - q[1]));
                let len = (m.pos[a] - m.pos[b]).len();
                assert!((uv / len - 1.0).abs() < 0.03, "{uv} vs {len}");
            }
        }
    }

    #[test]
    fn chamfers_keep_true_scale_and_end_cuts_are_tightened() {
        let mut m = super::super::RawMesh {
            // Long chamfer (normal +Y+Z) and an end cut (normal +X) of one board.
            pos: vec![
                V(0.0, 0.1, 0.0),
                V(2.0, 0.1, 0.0),
                V(0.0, 0.0, 0.1),
                V(2.0, 0.0, 0.0),
                V(2.0, 0.1, 0.0),
                V(2.0, 0.0, 0.1),
            ],
            nrm: [vec![V(0.0, 1.0, 1.0).unit(); 3], vec![V(1.0, 0.0, 0.0); 3]].concat(),
            tris: vec![[0, 2, 1], [3, 4, 5]],
            ..Default::default()
        };
        apply(&mut m);
        warp(&mut m, 9);
        let d = |a: usize, b: usize, k: usize| f64::from(m.uv[a][k] - m.uv[b][k]).abs();
        assert!((d(0, 2, 1) - 0.02_f64.sqrt()).abs() < 1e-5);
        assert!((d(0, 1, 0) - 2.0).abs() < 1e-5);
        assert!((d(3, 4, 0) - 0.1 * END_FLECK).abs() < 1e-5);
    }

    fn uv_of(n: V, p: V) -> [f32; 2] {
        // Board 2m along X, 0.1m along Y, 0.5m along Z, plus the probe vertex.
        let mut m = super::super::RawMesh {
            pos: vec![V(0.0, 0.0, 0.0), V(2.0, 0.1, 0.5), p],
            nrm: vec![V(0.0, 1.0, 0.0), V(0.0, 1.0, 0.0), n],
            ..Default::default()
        };
        apply(&mut m);
        m.uv[2]
    }

    #[test]
    fn grain_runs_along_longest_axis_with_unmirrored_sides() {
        let p = V(1.5, 0.1, 0.25);
        assert_eq!(uv_of(V(0.0, 1.0, 0.0), p), [1.5, -0.25]); // top: V = +Y x +X = -Z
        assert_eq!(uv_of(V(0.0, -1.0, 0.0), p), [1.5, 0.25]); // bottom mirrors V back
        assert_eq!(uv_of(V(0.0, 0.0, 1.0), p), [1.5, 0.1]); // side: V = +Z x +X = +Y
    }

    #[test]
    fn end_grain_uses_transverse_axes() {
        let p = V(2.0, 0.05, 0.4);
        assert_eq!(uv_of(V(1.0, 0.0, 0.0), p), [0.05, 0.4]);
        assert_eq!(uv_of(V(-1.0, 0.0, 0.0), p), [0.05, -0.4]);
    }
}
