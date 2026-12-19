//! Worn sawn-board edges: turns a sharp 24-vertex box into a 44-triangle irregularly chamfered one.
use super::RawMesh;
use crate::V;

/// Chamfer inset range in meters. max/min < 2 keeps every corner facet facing outward.
const INSET: (f64, f64) = (0.0008, 0.0014);
/// Boxes with a thinner side stay sharp: the chamfer would eat the shape.
const MIN_SIDE: f64 = 0.008;

/// Bounds of an untouched axis-aligned hard-normal box: all 8 corners, each with its 3 face normals.
fn sharp_box(mesh: &RawMesh) -> Option<[[f64; 3]; 2]> {
    if mesh.pos.len() != 24 || mesh.nrm.len() != 24 || mesh.tris.len() != 12 {
        return None;
    }
    let bb = mesh.aabb()?;
    let b = [bb.min.a(), bb.max.a()];
    let mut seen = 0u32;
    for (p, n) in mesh.pos.iter().zip(&mesh.nrm) {
        let (p, n) = (p.a(), n.a());
        let corner = (0..3).fold(0usize, |c, i| {
            c | usize::from(p[i] > 0.5 * (b[0][i] + b[1][i])) << i
        });
        let k = (0..3).find(|&i| n[i].abs() > 1.0 - 1e-6)?;
        if (n[k] > 0.0) != (corner >> k & 1 == 1)
            || (0..3).any(|i| (p[i] - b[corner >> i & 1][i]).abs() > 1e-6)
        {
            return None;
        }
        seen |= 1 << (corner * 3 + k);
    }
    (seen == 0xFF_FFFF).then_some(b)
}

/// Convex facet from a boundary loop, wound to face `n`, with one flat normal so that a later
/// normal-based UV projection never straddles two mappings inside a facet.
fn facet(m: &mut RawMesh, pts: &[V], n: V) {
    let base = m.pos.len() as u32;
    for i in 1..pts.len() - 1 {
        let (b, c) = (base + i as u32, base + i as u32 + 1);
        let out = (pts[i] - pts[0]).cross(pts[i + 1] - pts[0]).dot(n) > 0.0;
        m.tris.push(if out { [base, b, c] } else { [base, c, b] });
    }
    m.pos.extend_from_slice(pts);
    m.nrm.extend(pts.iter().map(|_| n));
    m.uv.extend(pts.iter().map(|_| [0.0; 2]));
}

/// Chamfer a raw box in place, keeping its exact bounds. Other or tiny meshes are left alone.
/// UVs are zeroed for the following `grain_uv::apply`. Returns whether the mesh was chamfered.
pub(super) fn soften(mesh: &mut RawMesh, seed: u32) -> bool {
    let Some(b) = sharp_box(mesh) else {
        return false;
    };
    let thin = (0..3)
        .map(|i| b[1][i] - b[0][i])
        .fold(f64::INFINITY, f64::min);
    if thin < MIN_SIDE {
        return false;
    }
    // Heavy beams wear wider than slats; one common factor keeps the INSET ratio.
    let scale = (thin / 0.04).clamp(1.0, 3.0);
    let inset = |corner: usize, k: usize, a: usize| {
        // splitmix64 finalizer over (seed, slot)
        let slot = (corner * 9 + k * 3 + a + 1) as u64;
        let mut z = (u64::from(seed) << 32 | slot).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        let t = ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64;
        scale * (INSET.0 + (INSET.1 - INSET.0) * t)
    };
    let sign = |corner: usize, i: usize| if corner >> i & 1 == 1 { 1.0 } else { -1.0 };
    // Corner vertex lying on face k: on the bound along k, pulled in along the other two axes.
    let vert = |corner: usize, k: usize| {
        V::from(std::array::from_fn::<f64, 3, _>(|i| {
            let edge = b[corner >> i & 1][i];
            if i == k {
                edge
            } else {
                edge - sign(corner, i) * inset(corner, k, i)
            }
        }))
    };
    // Outward direction of a corner restricted to the axes in `axes`.
    let normal = |corner: usize, axes: &[usize]| {
        let mut n = [0.0; 3];
        for &i in axes {
            n[i] = sign(corner, i);
        }
        V::from(n).unit()
    };

    let mut out = RawMesh::default();
    for k in 0..3 {
        let (a1, a2) = (1 << ((k + 1) % 3), 1 << ((k + 2) % 3));
        for c in [0, 1 << k] {
            let quad = [c, c | a1, c | a1 | a2, c | a2].map(|c| vert(c, k));
            facet(&mut out, &quad, normal(c, &[k]));
        }
        // The 4 edges running along k, between faces i and j.
        let (i, j) = ((k + 1) % 3, (k + 2) % 3);
        for c in [0, a1, a2, a1 | a2] {
            let d = c | 1 << k;
            let quad = [vert(c, i), vert(d, i), vert(d, j), vert(c, j)];
            facet(&mut out, &quad, normal(c, &[i, j]));
        }
    }
    for c in 0..8 {
        facet(
            &mut out,
            &[vert(c, 0), vert(c, 1), vert(c, 2)],
            normal(c, &[0, 1, 2]),
        );
    }
    *mesh = out;
    true
}

/// Minimum mean distance between wear stations along a board, in meters.
const STATION_GAP: f64 = 0.3;
const MAX_STATIONS: usize = 4;

/// Split the long edges of a board from `soften` or `wear_edges` at a few shared stations and vary
/// the edge width there. Faces stay on their planes, so bounds hold; short boards are left alone.
/// shortcut: only edges along the longest axis vary, extend to the second axis for wide panels.
pub(super) fn vary_edges(m: &mut RawMesh, seed: u32) {
    use super::grain_uv::hash01;
    let Some(bb) = m.aabb() else { return };
    let (lo, hi) = (bb.min.a(), bb.max.a());
    let side: [f64; 3] = std::array::from_fn(|i| hi[i] - lo[i]);
    let grain = (1..3).fold(0, |g, i| if side[i] > side[g] { i } else { g });
    let thin = side.into_iter().fold(f64::INFINITY, f64::min);
    let count = ((side[grain] / STATION_GAP.max(8.0 * thin)) as usize).min(MAX_STATIONS);
    if count == 0 {
        return;
    }
    let stations: Vec<f64> = (1..=count)
        .map(|s| {
            let jitter = 0.6 * (hash01(4, s as u32, seed) - 0.5);
            lo[grain] + side[grain] * (s as f64 + jitter) / (count + 1) as f64
        })
        .collect();
    let mid = 0.5 * (lo[grain] + hi[grain]);
    let mut rails = std::collections::HashMap::<[u32; 2], Vec<u32>>::new();
    let old = std::mem::take(&mut m.tris);
    // Both board builders emit each quad as two consecutive triangles fanned from one vertex.
    for pair in old.chunks(2) {
        let quad = match *pair {
            [[a, b, c], [d, e, f]] if a == d && c == e => Some([a, b, c, f]),
            [[a, b, c], [d, e, f]] if a == d && b == f => Some([a, e, f, c]),
            _ => None,
        };
        // Rotate the loop to low, high, high, low along the grain, keeping its winding.
        let long = quad.and_then(|q| {
            let high = q.map(|i| m.pos[i as usize].a()[grain] > mid);
            (0..4)
                .map(|r| [r, r + 1, r + 2, r + 3].map(|i| i % 4))
                .find(|r| r.map(|i| high[i]) == [false, true, true, false])
                .map(|r| r.map(|i| q[i]))
        });
        let Some([a0, a1, b1, b0]) = long else {
            m.tris.extend_from_slice(pair);
            continue;
        };
        // Cached per vertex pair so that each face stays one welded island for `grain_uv::warp`.
        let [a, b] = [[a0, a1], [b0, b1]].map(|ends| {
            rails
                .entry(ends)
                .or_insert_with(|| split_rail(m, ends, &stations, grain, [lo, hi], seed))
                .clone()
        });
        for (a, b) in a.windows(2).zip(b.windows(2)) {
            m.tris.push([a[0], a[1], b[1]]);
            m.tris.push([a[0], b[1], b[0]]);
        }
    }
}

/// Indices along one long edge line, with a new vertex per station. Scaling the distance to the
/// physical edge depends on position only, so seam copies on neighbouring faces stay together.
fn split_rail(
    m: &mut RawMesh,
    ends: [u32; 2],
    stations: &[f64],
    grain: usize,
    [lo, hi]: [[f64; 3]; 2],
    seed: u32,
) -> Vec<u32> {
    let [i0, i1] = ends.map(|i| i as usize);
    let (p, q) = (m.pos[i0].a(), m.pos[i1].a());
    let (uv0, uv1) = (m.uv[i0], m.uv[i1]);
    let nrm = m.nrm[i0];
    let upper: [bool; 3] = std::array::from_fn(|i| p[i] + q[i] > lo[i] + hi[i]);
    let edge = usize::from(upper[(grain + 1) % 3]) + 2 * usize::from(upper[(grain + 2) % 3]);
    let mut rail = vec![ends[0]];
    for (s, &x) in stations.iter().enumerate() {
        let t = (x - p[grain]) / (q[grain] - p[grain]);
        let age = super::grain_uv::hash01(edge, 1000 + s as u32, seed);
        // Mostly light wear with an occasional deeper stretch.
        let wear = 0.6 + 1.4 * age * age;
        rail.push(m.pos.len() as u32);
        m.pos.push(V::from(std::array::from_fn::<f64, 3, _>(|i| {
            if i == grain {
                return x;
            }
            let bound = if upper[i] { hi[i] } else { lo[i] };
            bound + (p[i] + (q[i] - p[i]) * t - bound) * wear
        })));
        m.nrm.push(nrm);
        m.uv.push(std::array::from_fn(|i| {
            uv0[i] + (uv1[i] - uv0[i]) * t as f32
        }));
    }
    rail.push(ends[1]);
    rail
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    /// Sharp box built independently of `soften`: 6 hard faces, 24 vertices, 12 triangles.
    fn sharp(lo: [f64; 3], hi: [f64; 3]) -> RawMesh {
        let mut m = RawMesh::default();
        for k in 0..3 {
            let (a, b) = ((k + 1) % 3, (k + 2) % 3);
            for (side, s) in [(lo, -1.0), (hi, 1.0)] {
                let mut n = [0.0; 3];
                n[k] = s;
                let quad = [(lo, lo), (hi, lo), (hi, hi), (lo, hi)].map(|(pa, pb)| {
                    let mut p = side;
                    p[a] = pa[a];
                    p[b] = pb[b];
                    V::from(p)
                });
                facet(&mut m, &quad, V::from(n));
            }
        }
        m
    }

    fn bits(m: &RawMesh) -> Vec<[u64; 3]> {
        m.pos.iter().map(|p| p.a().map(f64::to_bits)).collect()
    }

    const LO: [f64; 3] = [-1.0, 0.2, -0.07];
    const HI: [f64; 3] = [1.0, 0.225, 0.07];

    #[test]
    fn closed_outward_chamfer_keeps_bounds_and_budget() {
        for seed in 0..64 {
            let mut m = sharp(LO, HI);
            soften(&mut m, seed);
            assert_eq!(m.tris.len(), 44);
            assert_eq!(m.nrm.len(), m.pos.len());
            assert_eq!(m.uv.len(), m.pos.len());
            let bb = m.aabb().unwrap();
            assert_eq!((bb.min.a(), bb.max.a()), (LO, HI));

            let key = bits(&m);
            let mut edges = HashSet::new();
            let mut vol = 0.0;
            for t in &m.tris {
                let [a, b, c] = t.map(|i| m.pos[i as usize]);
                let f = (b - a).cross(c - a);
                assert!(f.len() > 1e-8, "degenerate, seed {seed}");
                for i in t {
                    assert!(
                        f.unit().dot(m.nrm[*i as usize]) > 0.8,
                        "normal, seed {seed}"
                    );
                }
                vol += a.dot(b.cross(c)) / 6.0;
                for e in 0..3 {
                    assert!(edges.insert((key[t[e] as usize], key[t[(e + 1) % 3] as usize])));
                }
            }
            assert!(
                edges.iter().all(|&(a, b)| edges.contains(&(b, a))),
                "open, seed {seed}"
            );
            let full = 2.0 * 0.025 * 0.14;
            assert!(vol < full && vol > 0.99 * full, "volume {vol}");
        }
    }

    #[test]
    fn deterministic_and_seed_sensitive() {
        let run = |seed| {
            let mut m = sharp(LO, HI);
            soften(&mut m, seed);
            bits(&m)
        };
        assert_eq!(run(7), run(7));
        assert_ne!(run(7), run(8));
    }

    #[test]
    fn grain_uv_after_soften_is_not_smeared() {
        let mut m = sharp(LO, HI);
        soften(&mut m, 3);
        super::super::grain_uv::apply(&mut m);
        assert_eq!(m.uv.len(), m.pos.len());
        for t in &m.tris {
            for e in 0..3 {
                let (i, j) = (t[e] as usize, t[(e + 1) % 3] as usize);
                let d = [m.uv[i][0] - m.uv[j][0], m.uv[i][1] - m.uv[j][1]];
                let uv_len = f64::from(d[0].hypot(d[1]));
                assert!(uv_len <= (m.pos[i] - m.pos[j]).len() + 1e-6);
            }
        }
    }

    #[test]
    fn tiny_and_non_box_meshes_are_untouched() {
        let mut tiny = sharp([0.0; 3], [1.0, 0.004, 0.1]);
        let mut skewed = sharp(LO, HI);
        skewed.pos[5].0 += 0.01;
        let mut soft = sharp(LO, HI);
        soften(&mut soft, 1);
        for m in [&mut tiny, &mut skewed, &mut soft] {
            let before = bits(m);
            soften(m, 2);
            assert_eq!(bits(m), before);
        }
    }
}

/// A micro-beveled box already has an edge ring. Vary its radius per physical corner,
/// including all seam copies, without changing board dimensions or adding triangles.
/// Returns whether the mesh was such a box.
pub(super) fn wear_edges(m: &mut super::RawMesh, seed: u32) -> bool {
    if m.pos.len() != 96 || m.nrm.len() != 96 || m.tris.len() != 108 {
        return false;
    }
    let Some(bb) = m.aabb() else {
        return false;
    };
    let span = bb.max - bb.min;
    let radius = super::build::mesh::micro_bevel(span.a());
    if radius <= 0.0 {
        return false;
    }
    let center = (bb.max + bb.min) * 0.5;
    let inner = span.a().map(|s| 0.5 * s - radius);
    // Respect custom bevels and arbitrary meshes with the same vertex count.
    if !m.pos.iter().zip(&m.nrm).all(|(&p, &n)| {
        let anchor = (p - center - n * radius).a();
        (0..3).all(|i| (anchor[i].abs() - inner[i]).abs() < radius * 1e-5)
    }) {
        return false;
    }
    let delta: [f64; 8] = std::array::from_fn(|i| {
        let mut h = seed ^ (i as u32).wrapping_mul(0x9e3779b9);
        h = (h ^ (h >> 16)).wrapping_mul(0x7feb352d);
        let age = f64::from(h ^ (h >> 15)) / f64::from(u32::MAX);
        radius * (1.65 * age * age - 0.24)
    });
    for (p, &n) in m.pos.iter_mut().zip(&m.nrm) {
        let s = (*p - center).a().map(f64::signum);
        let corner =
            usize::from(s[0] > 0.) + 2 * usize::from(s[1] > 0.) + 4 * usize::from(s[2] > 0.);
        *p = *p + (n - crate::V::from(s)) * delta[corner];
    }
    true
}

#[cfg(test)]
#[test]
fn long_edges_vary_within_bounds_and_budget() {
    use super::build::mesh::{build_analytic_shape, micro_bevel};
    // Worn board plus its triangle count before the long edges were split.
    let worn = |size: [f64; 3], bevel: f64, seed: u32| {
        let shape = super::types::ShapeSpec::Box {
            size,
            bevel,
            segs: 1,
        };
        let mut m = build_analytic_shape(&shape).unwrap();
        assert!(wear_edges(&mut m, seed) || soften(&mut m, seed));
        let tris = m.tris.len();
        vary_edges(&mut m, seed);
        (m, tris)
    };
    // Z of the vertices on the flat top face along its +Z edge.
    let rim = |m: &RawMesh| -> Vec<f64> {
        let on_top = m
            .pos
            .iter()
            .zip(&m.nrm)
            .filter(|(p, n)| n.1 > 0.999 && p.2 > 0.0);
        on_top.map(|(p, _)| p.2).collect()
    };
    let bits =
        |m: &RawMesh| -> Vec<[u64; 3]> { m.pos.iter().map(|p| p.a().map(f64::to_bits)).collect() };
    let size = [2.0, 0.05, 0.14];
    for bevel in [0.0, micro_bevel(size)] {
        for seed in 0..32 {
            let (m, tris) = worn(size, bevel, seed);
            assert!(m.tris.len() > tris && m.tris.len() <= tris + 24 * MAX_STATIONS);
            assert_eq!((m.nrm.len(), m.uv.len()), (m.pos.len(), m.pos.len()));
            let bb = m.aabb().unwrap();
            assert!((bb.max - bb.min - V::from(size)).len() < 1e-10);
            for (p, n) in m.pos.iter().zip(&m.nrm) {
                assert!(
                    n.1 < 0.999 || (p.1 - bb.max.1).abs() < 1e-10,
                    "top not flat"
                );
            }
            for t in &m.tris {
                let [a, b, c] = t.map(|i| m.pos[i as usize]);
                assert!((b - a).cross(c - a).dot(m.nrm[t[0] as usize]) > 0.0);
            }
            let inner: Vec<f64> = m
                .pos
                .iter()
                .zip(&m.nrm)
                .filter(|(p, n)| n.1 > 0.999 && p.2 > 0.0 && p.0.abs() < 0.9)
                .map(|(p, _)| p.2)
                .collect();
            let (min, max) = inner
                .iter()
                .fold((f64::MAX, f64::MIN), |(l, h), &z| (l.min(z), h.max(z)));
            assert!(max - min > 1e-6, "straight edge, seed {seed}");
            if bevel == 0.0 {
                let key = bits(&m);
                let edges: std::collections::HashSet<_> = m
                    .tris
                    .iter()
                    .flat_map(|t| (0..3).map(|e| (t[e], t[(e + 1) % 3])))
                    .map(|(a, b)| (key[a as usize], key[b as usize]))
                    .collect();
                assert!(edges.iter().all(|&(a, b)| edges.contains(&(b, a))), "open");
            }
        }
        assert_eq!(bits(&worn(size, bevel, 7).0), bits(&worn(size, bevel, 7).0));
        assert_ne!(bits(&worn(size, bevel, 7).0), bits(&worn(size, bevel, 8).0));
    }
    // Short stock keeps its triangle count, and a thicker section wears wider.
    let inset = |side: f64| {
        let (m, tris) = worn([0.2, side, side], 0.0, 1);
        assert_eq!(m.tris.len(), tris);
        0.5 * side - rim(&m).into_iter().fold(0.0, f64::max)
    };
    assert!(inset(0.12) > 2.0 * inset(0.03));
}

#[cfg(test)]
#[test]
fn corner_wear_preserves_stock_size_and_topology() {
    let size = [1.5, 0.08, 0.18];
    let mut m = super::build::mesh::build_analytic_shape(&super::types::ShapeSpec::Box {
        size,
        bevel: super::build::mesh::micro_bevel(size),
        segs: 1,
    })
    .unwrap();
    let old = m.pos.clone();
    wear_edges(&mut m, 388);
    assert!(m.pos.iter().zip(old).any(|(&p, q)| (p - q).len() > 1e-6));
    let bb = m.aabb().unwrap();
    assert!((bb.max - bb.min - crate::V::from(size)).len() < 1e-10);
    for &[a, b, c] in &m.tris {
        let [x, y, z] = [a, b, c].map(|i| m.pos[i as usize]);
        assert!((y - x).cross(z - x).dot(m.nrm[a as usize]) > 0.);
    }
}
