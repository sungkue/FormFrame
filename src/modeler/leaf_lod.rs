//! Index-only LOD for merged leaf blades: drops every second row of modeler `patch` grids.

const COLS: u32 = 3;

/// One index layout `patch` can emit for a blade, relative to the blade's first vertex.
struct Layout {
    full: Vec<u32>,
    coarse: Vec<u32>,
    rows: u32,
    /// Pruned pole copies: column 0 of a collapsed first row, column 2 of a collapsed last row.
    start: u32,
    end: u32,
}

impl Layout {
    fn new(rows: u32, start: u32, end: u32, flip: bool) -> Self {
        // Mirrors `Lathe::emit` in modeler/build/mesh.rs, which skips the degenerate pole triangles.
        let emit = |step: usize| {
            let kept: Vec<u32> = (0..rows).step_by(step).collect();
            let id = |row: u32, col: u32| row * COLS + col - start;
            let mut out = Vec::<u32>::new();
            let mut tri =
                |a: u32, b: u32, c: u32| out.extend(if flip { [a, c, b] } else { [a, b, c] });
            for band in kept.windows(2) {
                let (r, s) = (band[0], band[1]);
                for c in 0..COLS - 1 {
                    if start == 0 || r != 0 {
                        tri(id(r, c), id(s, c), id(r, c + 1));
                    }
                    if end == 0 || s != rows - 1 {
                        tri(id(r, c + 1), id(s, c), id(s, c + 1));
                    }
                }
            }
            out
        };
        Self {
            full: emit(1),
            coarse: emit(2),
            rows,
            start,
            end,
        }
    }

    fn matches(&self, uv: &[[f32; 2]], refs: &[usize], indices: &[u32]) -> bool {
        let Some(tris) = indices.get(..self.full.len()) else {
            return false;
        };
        // The first emitted corner is the blade's lowest vertex in every layout.
        let base = tris[0];
        if !tris
            .iter()
            .zip(&self.full)
            .all(|(i, rel)| i.wrapping_sub(base) == *rel)
        {
            return false;
        }
        let range = base as usize..(base + self.rows * COLS - self.start - self.end) as usize;
        // Every reference to these vertices is ours, so this is a whole component, not part of one.
        if refs[range.clone()].iter().sum::<usize>() != tris.len() {
            return false;
        }
        let uv = &uv[range];
        // Row 1 has every column, column 1 exists in every row.
        let at = |row: u32, col: u32| uv[(row * COLS + col - self.start) as usize];
        let u = [0, 1, 2].map(|c| at(1, c)[0]);
        let v: Vec<f32> = (0..self.rows).map(|r| at(r, 1)[1]).collect();
        let span = u[2] - u[0];
        span.abs() > 0.0
            && (u[1] - 0.5 * (u[0] + u[2])).abs() <= 1e-3 * span.abs()
            && (v.is_sorted_by(|a, b| a < b) || v.is_sorted_by(|a, b| a > b))
            && uv
                .iter()
                .zip(self.start..)
                .all(|(&p, k)| p == [u[(k % COLS) as usize], v[(k / COLS) as usize]])
    }
}

/// Halves the rows of every 7- or 9-row leaf blade, keeping all blades, both ends and the original
/// vertex buffer. Anything that is not exactly such an isolated patch keeps its triangles.
/// `None` when the input is malformed or holds no blade.
pub(crate) fn build(uv: &[[f32; 2]], indices: &[u32]) -> Option<(Vec<u32>, Vec<[u32; 3]>)> {
    if !indices.len().is_multiple_of(3) {
        return None;
    }
    let mut refs = vec![0usize; uv.len()];
    for &i in indices {
        *refs.get_mut(i as usize)? += 1;
    }
    let mut layouts = Vec::new();
    for rows in [7, 9] {
        for (start, end) in [(1, 1), (1, 0), (0, 1), (0, 0)] {
            for flip in [false, true] {
                layouts.push(Layout::new(rows, start, end, flip));
            }
        }
    }
    let mut out = Vec::with_capacity(indices.len());
    let mut probes = Vec::new();
    let mut at = 0;
    while at < indices.len() {
        let rest = &indices[at..];
        if let Some(l) = layouts.iter().find(|l| l.matches(uv, &refs, rest)) {
            let id = |r: u32, c: u32| rest[0] + r * COLS + c - l.start;
            for r in (1..l.rows - 1).step_by(2) {
                for c in [0, 2] {
                    probes.push([
                        id(r - 1, if r == 1 { 1 } else { c }),
                        id(r, c),
                        id(r + 1, if r == l.rows - 2 { 1 } else { c }),
                    ]);
                }
            }
            out.extend(l.coarse.iter().map(|rel| rest[0] + rel));
            at += l.full.len();
        } else {
            out.extend_from_slice(&rest[..3]);
            at += 3;
        }
    }
    (out.len() < indices.len()).then_some((out, probes))
}

#[cfg(test)]
fn simplify(uv: &[[f32; 2]], indices: &[u32]) -> Option<Vec<u32>> {
    build(uv, indices).map(|v| v.0)
}
#[cfg(test)]
mod tests {
    use super::simplify;
    use crate::V;
    use crate::modeler::build::{merge_raw_meshes, mesh::patch};
    use crate::modeler::types::RawMesh;

    /// Real modeler output: a blade whose ends taper to a point when `tip` is set.
    fn grid(rows: usize, cols: usize, tip: bool) -> RawMesh {
        let points: Vec<Vec<V>> = (0..rows)
            .map(|r| {
                let w = if tip && (r == 0 || r == rows - 1) {
                    0.0
                } else {
                    0.1
                };
                (0..cols)
                    .map(|c| V(w * (c as f64 - 1.0), 0.0, r as f64))
                    .collect()
            })
            .collect();
        patch(&points, false, false).unwrap()
    }

    fn run(m: &RawMesh) -> Option<Vec<u32>> {
        simplify(&m.uv, &m.tris.concat())
    }

    fn area(m: &RawMesh, indices: &[u32]) -> f64 {
        indices
            .chunks(3)
            .map(|t| {
                let [a, b, c] = [t[0], t[1], t[2]].map(|i| m.pos[i as usize]);
                (b - a).cross(c - a).1
            })
            .sum()
    }

    #[test]
    fn blades_lose_alternate_rows_and_keep_both_ends() {
        for (rows, tip, tris) in [(7, true, 8), (9, true, 12), (7, false, 12), (9, false, 16)] {
            let m = grid(rows, 3, tip);
            let out = run(&m).unwrap();
            assert_eq!(out.len(), 3 * tris, "{rows} rows, tip {tip}");
            let z: std::collections::BTreeSet<usize> =
                out.iter().map(|&i| m.pos[i as usize].2 as usize).collect();
            assert!(z.into_iter().eq((0..rows).step_by(2)));
            // No degenerate or reversed triangle.
            let sign = area(&m, &m.tris.concat()).signum();
            assert!(out.chunks(3).all(|t| area(&m, t) * sign > 1e-6));
        }
    }

    #[test]
    fn mixed_merge_keeps_other_geometry_and_every_blade() {
        let twig = grid(7, 5, false);
        let mut mirrored = grid(9, 3, true);
        mirrored.tris.iter_mut().for_each(|t| t.swap(1, 2));
        let m = merge_raw_meshes(&[grid(7, 3, true), twig.clone(), mirrored]);
        let out = run(&m).unwrap();
        let twig_at = grid(7, 3, true).pos.len() as u32;
        let twig_tris: Vec<u32> = twig.tris.concat().iter().map(|i| i + twig_at).collect();
        assert_eq!(out.len(), 3 * (8 + 12) + twig_tris.len());
        assert_eq!(out[24..24 + twig_tris.len()], twig_tris);
    }

    #[test]
    fn scaled_uvs_still_match() {
        let mut m = grid(9, 3, true);
        for x in m.uv.iter_mut().flatten() {
            *x = 0.5 + (*x - 0.5) * 0.137;
        }
        assert!(run(&m).is_some());
    }

    #[test]
    fn anything_else_is_left_alone() {
        assert_eq!(run(&grid(11, 3, false)), None, "longer strip");
        assert_eq!(run(&grid(7, 5, false)), None, "wider grid");
        let m = grid(7, 3, true);
        let tris = m.tris.concat();
        assert_eq!(simplify(&m.uv, &tris[3..]), None, "cut blade");
        assert_eq!(simplify(&[], &tris), None, "missing uv");
        assert_eq!(simplify(&m.uv, &tris[1..]), None, "partial triangle");
        assert_eq!(simplify(&[], &[]), None, "empty");
        let shared = [&tris[..], &[5, 6, 8]].concat();
        assert_eq!(simplify(&m.uv, &shared), None, "shared vertices");
        let mut bent = m.uv.clone();
        bent[8][1] += 0.01;
        assert_eq!(simplify(&bent, &tris), None, "not a grid chart");
    }
}
