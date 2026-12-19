//! Seats merged open bark tubes on the limb they grow from: the buried base ring becomes a flared
//! footprint on the parent's actual surface and takes the parent's normals, so shading runs through.
// shortcut: parent and child stay separate shells, weld them if the joint must be watertight.
use super::RawMesh;
use crate::V;
use std::collections::HashMap;
use std::ops::Range;

/// Footprint radius relative to the limb radius just outside the parent.
const FLARE: f64 = 1.45;
/// Landed vertices sit this far toward the parent axis so facet chords leave no gap.
const EMBED: f64 = 0.985;

/// Moves only attached tube ends; indices, `U` and seam twins stay, and non-tube parts are ignored.
pub(super) fn blend(mesh: &mut RawMesh) {
    let n = mesh.pos.len();
    if mesh.uv.len() != n
        || mesh.nrm.len() != n
        || !mesh.pos.iter().all(|p| p.a().iter().all(|x| x.is_finite()))
    {
        return;
    }
    let tubes = tubes(mesh);
    let Some(grid) = Grid::new(&tubes) else {
        return;
    };
    let based: Vec<Option<Shape>> = tubes
        .iter()
        .enumerate()
        .map(|(me, t)| {
            let (host, seg) = grid.host(&tubes, me, t.rings[0].c, |_, _| true)?;
            seat_base(mesh, t, &tubes[host], seg)
        })
        .collect();
    let mut done = Vec::new();
    for (me, t) in tubes.iter().enumerate() {
        // A limb under a seated collar stays as is, otherwise two flares would z-fight.
        let covered = grid.collar(&tubes, me).is_some_and(|c| based[c].is_some());
        let base = based[me].as_ref().filter(|_| !covered).cloned();
        let last = t.rings.len() - 1;
        let (tip, dir) = (&t.rings[last], t.dir(last - 1));
        let sleeve = grid
            .host(&tubes, me, tip.c, |d, r| {
                d.dot(dir).abs() > 0.9 && (0.75..1.35).contains(&(tip.r / r))
            })
            .and_then(|(host, seg)| seat_tip(mesh, t, &tubes[host], seg));
        if base.is_none() && sleeve.is_none() {
            continue;
        }
        let mut shape = base.unwrap_or_else(|| Shape::of(mesh, t));
        for (j, (p, nrm)) in sleeve.into_iter().flatten().enumerate() {
            shape.pos[last * t.cols + j] = p;
            shape.nrm[last * t.cols + j] = nrm;
        }
        done.push((me, shape));
    }
    for (me, s) in done {
        let t = &tubes[me];
        for i in 0..t.rings.len() {
            for j in 0..t.cols {
                // The seam copy repeats column 0 but keeps its own `U`.
                let (to, from) = (t.at(i, j), i * t.cols + j % (t.cols - 1));
                mesh.pos[to] = s.pos[from];
                mesh.nrm[to] = s.nrm[from];
                mesh.uv[to][1] = s.v[from];
            }
        }
    }
}

struct Ring {
    c: V,
    r: f64,
    /// Arc length from the base ring.
    s: f64,
}

/// One open tube, rings ordered from the thicker end (base) to the thinner one (tip).
struct Tube {
    start: usize,
    /// Vertices per ring, including the seam copy.
    cols: usize,
    rev: bool,
    rings: Vec<Ring>,
}

impl Tube {
    fn at(&self, i: usize, j: usize) -> usize {
        let row = if self.rev {
            self.rings.len() - 1 - i
        } else {
            i
        };
        self.start + row * self.cols + j
    }
    fn dir(&self, seg: usize) -> V {
        (self.rings[seg + 1].c - self.rings[seg].c).unit()
    }
    fn radius(&self, seg: usize, t: f64) -> f64 {
        self.rings[seg].r + (self.rings[seg + 1].r - self.rings[seg].r) * t
    }
    /// Closest centerline point within `segs`: `(segment, fraction, point)`.
    fn closest(&self, segs: Range<usize>, p: V) -> (usize, f64, V) {
        let mut best = (segs.start, 0.0, self.rings[segs.start].c);
        let mut dist = f64::INFINITY;
        for i in segs {
            let (a, e) = (self.rings[i].c, self.rings[i + 1].c - self.rings[i].c);
            let t = ((p - a).dot(e) / e.dot(e).max(1e-30)).clamp(0.0, 1.0);
            let q = a + e * t;
            if (p - q).len() < dist {
                dist = (p - q).len();
                best = (i, t, q);
            }
        }
        best
    }
    /// Segments within `reach` of arc on both sides of `seg`, so long hosts are not rescanned.
    fn span(&self, seg: usize, reach: f64) -> Range<usize> {
        let (mut lo, mut hi) = (seg, seg + 1);
        while lo > 0 && self.rings[seg].s - self.rings[lo].s < reach {
            lo -= 1;
        }
        while hi + 1 < self.rings.len() && self.rings[hi].s - self.rings[seg + 1].s < reach {
            hi += 1;
        }
        lo..hi
    }
    /// Where a ray from inside leaves the actual mesh: slightly embedded point and smooth normal.
    fn cast(&self, mesh: &RawMesh, segs: Range<usize>, o: V, dir: V) -> Option<(V, V)> {
        let mut best: Option<(f64, V)> = None;
        for i in segs {
            for j in 0..self.cols - 1 {
                let (a, b) = (self.at(i, j), self.at(i + 1, j));
                let (c, d) = (self.at(i, j + 1), self.at(i + 1, j + 1));
                for tri in [[a, b, c], [b, d, c]] {
                    let [p, q, r] = tri.map(|k| mesh.pos[k]);
                    let (e1, e2) = (q - p, r - p);
                    let h = dir.cross(e2);
                    let det = e1.dot(h);
                    if det.abs() < 1e-18 {
                        continue;
                    }
                    let s = o - p;
                    let k = s.cross(e1);
                    let (u, v, t) = (s.dot(h) / det, dir.dot(k) / det, e2.dot(k) / det);
                    if u >= -1e-6
                        && v >= -1e-6
                        && u + v <= 1.0 + 1e-6
                        && t > 0.0
                        && best.is_none_or(|b| t < b.0)
                    {
                        let [x, y, z] = tri.map(|k| mesh.nrm[k]);
                        best = Some((t, x * (1.0 - u - v) + y * u + z * v));
                    }
                }
            }
        }
        best.map(|(t, n)| (o + dir * (t * EMBED), n.unit()))
    }
}

/// Splits the mesh into vertex runs no triangle bridges and keeps those that are open tube grids.
fn tubes(mesh: &RawMesh) -> Vec<Tube> {
    let n = mesh.pos.len();
    let (mut bridge, mut count) = (vec![0i64; n + 1], vec![0usize; n]);
    for &[a, b, c] in &mesh.tris {
        let (lo, hi) = (a.min(b).min(c) as usize, a.max(b).max(c) as usize);
        bridge[lo + 1] += 1;
        bridge[hi + 1] -= 1;
        count[lo] += 1;
    }
    let (mut out, mut start, mut depth) = (Vec::new(), 0, 0i64);
    for (i, b) in bridge.iter().enumerate().skip(1) {
        depth += b;
        if depth == 0 {
            out.extend(tube(mesh, start..i, count[start..i].iter().sum()));
            start = i;
        }
    }
    out
}

#[allow(clippy::manual_is_multiple_of)]
fn tube(mesh: &RawMesh, run: Range<usize>, tris: usize) -> Option<Tube> {
    let v = |i: usize| mesh.uv[i][1];
    let cols = run.clone().take_while(|&i| v(i) == v(run.start)).count();
    if cols < 4 || run.len() % cols != 0 {
        return None;
    }
    let rows = run.len() / cols;
    if rows < 2 || tris != 2 * (cols - 1) * (rows - 1) {
        return None;
    }
    let m = cols - 1;
    let mut rings: Vec<Ring> = Vec::with_capacity(rows);
    for a in run.clone().step_by(cols) {
        if mesh.pos[a].a() != mesh.pos[a + m].a() || (a..a + cols).any(|i| v(i) != v(a)) {
            return None;
        }
        let row = &mesh.pos[a..a + m];
        let c = row.iter().fold(V::default(), |s, p| s + *p) * (1.0 / m as f64);
        let r = row.iter().map(|p| (*p - c).len()).sum::<f64>() / m as f64;
        rings.push(Ring { c, r, s: 0.0 });
    }
    let rev = rings[rows - 1].r > rings[0].r;
    if rev {
        rings.reverse();
    }
    for i in 1..rows {
        rings[i].s = rings[i - 1].s + (rings[i].c - rings[i - 1].c).len();
    }
    Some(Tube {
        start: run.start,
        cols,
        rev,
        rings,
    })
}

/// Tube segments hashed by a cell no smaller than any segment, so each fills at most 8 cells.
struct Grid {
    cell: f64,
    map: HashMap<[i64; 3], Vec<(usize, usize)>>,
}

impl Grid {
    fn new(tubes: &[Tube]) -> Option<Grid> {
        let cell = tubes
            .iter()
            .flat_map(|t| t.rings.windows(2))
            .map(|w| w[1].s - w[0].s + 2.0 * w[0].r.max(w[1].r))
            .fold(0.0, f64::max);
        if cell <= 0.0 {
            return None;
        }
        let mut grid = Grid {
            cell,
            map: HashMap::new(),
        };
        for (k, t) in tubes.iter().enumerate() {
            for (seg, w) in t.rings.windows(2).enumerate() {
                let r = w[0].r.max(w[1].r);
                let (a, b) = (w[0].c.a(), w[1].c.a());
                let lo = grid.key(V::from([0, 1, 2].map(|x| a[x].min(b[x]) - r)));
                let hi = grid.key(V::from([0, 1, 2].map(|x| a[x].max(b[x]) + r)));
                for x in lo[0]..=hi[0] {
                    for y in lo[1]..=hi[1] {
                        for z in lo[2]..=hi[2] {
                            grid.map.entry([x, y, z]).or_default().push((k, seg));
                        }
                    }
                }
            }
        }
        Some(grid)
    }
    fn key(&self, p: V) -> [i64; 3] {
        p.a().map(|x| (x / self.cell).floor() as i64)
    }
    fn near(&self, p: V) -> &[(usize, usize)] {
        self.map.get(&self.key(p)).map_or(&[][..], Vec::as_slice)
    }
    /// The tube burying `p` deepest, away from its own ends so siblings sharing a root never match.
    /// `ok` sees the host direction and radius.
    fn host(
        &self,
        tubes: &[Tube],
        me: usize,
        p: V,
        ok: impl Fn(V, f64) -> bool,
    ) -> Option<(usize, usize)> {
        let mut best = None;
        let mut depth = 0.0;
        for &(k, seg) in self.near(p).iter().filter(|e| e.0 != me) {
            let h = &tubes[k];
            let (_, t, q) = h.closest(seg..seg + 1, p);
            let r = h.radius(seg, t);
            let s = h.rings[seg].s + (h.rings[seg + 1].s - h.rings[seg].s) * t;
            let inner = s.min(h.rings[h.rings.len() - 1].s - s) > 0.5 * r;
            if inner && r - (p - q).len() > depth && ok(h.dir(seg), r) {
                depth = r - (p - q).len();
                best = Some((k, seg));
            }
        }
        best
    }
    /// A thicker tube leaving the same point in the same direction, i.e. a sleeve around `me`.
    fn collar(&self, tubes: &[Tube], me: usize) -> Option<usize> {
        let (t, root) = (&tubes[me], &tubes[me].rings[0]);
        self.near(root.c).iter().map(|e| e.0).find(|&k| {
            let o = &tubes[k];
            k != me
                && (o.rings[0].c - root.c).len() < 0.05 * root.r
                && o.rings[0].r > root.r
                && o.dir(0).dot(t.dir(0)) > 0.9
        })
    }
}

/// New vertex data of one tube in base-to-tip order.
#[derive(Clone)]
struct Shape {
    pos: Vec<V>,
    nrm: Vec<V>,
    v: Vec<f32>,
}

impl Shape {
    fn of(mesh: &RawMesh, t: &Tube) -> Shape {
        let ids = || (0..t.rings.len()).flat_map(move |i| (0..t.cols).map(move |j| t.at(i, j)));
        Shape {
            pos: ids().map(|i| mesh.pos[i]).collect(),
            nrm: ids().map(|i| mesh.nrm[i]).collect(),
            v: ids().map(|i| mesh.uv[i][1]).collect(),
        }
    }
}

/// Lands the last buried ring on the host as a flared footprint and eases the rings after it.
/// `None` when the limb never fully leaves the host or the footprint would miss it.
fn seat_base(mesh: &RawMesh, t: &Tube, host: &Tube, seg: usize) -> Option<Shape> {
    let (m, cols, rows) = (t.cols - 1, t.cols, t.rings.len());
    let near = host.span(seg, 4.0 * (host.rings[seg].r + t.rings[0].r));
    let clear = |p: V| {
        let (i, f, q) = host.closest(near.clone(), p);
        (p - q).len() - host.radius(i, f)
    };
    // `k` is the first ring wholly outside; the centerline crosses the surface in segment `e`.
    let k = (1..rows).find(|&i| (0..m).all(|j| clear(mesh.pos[t.at(i, j)]) > 0.0))?;
    let e = (0..k).find(|&i| clear(t.rings[i].c) <= 0.0 && clear(t.rings[i + 1].c) > 0.0)?;
    let (a, b) = (clear(t.rings[e].c), clear(t.rings[e + 1].c));
    let f = a / (a - b);
    let exit = t.rings[e].c.lerp(t.rings[e + 1].c, f);
    let (hs, hf, root) = host.closest(near.clone(), exit);
    let (hr, axis) = (host.radius(hs, hf), host.dir(hs));
    let (ck, rk) = (t.rings[k].c, t.rings[k].r);
    if rk <= 0.0 || rk >= hr {
        return None;
    }
    let out = exit - root;
    let out = (out - axis * out.dot(axis)).unit();
    let (side, dir) = (axis.cross(out), t.dir(e));
    let foot = (FLARE * rk).max(1.1 * t.radius(e, f));

    let mut shape = Shape::of(mesh, t);
    // Flare decays over one limb diameter past the surface.
    let mut eased = k;
    for i in k..rows {
        let x = ((ck - exit).len() + t.rings[i].s - t.rings[k].s) / (2.0 * rk);
        if x >= 1.0 {
            break;
        }
        let scale = 1.0 + (foot / rk - 1.0) * (1.0 - x).powi(2);
        for p in &mut shape.pos[i * cols..(i + 1) * cols] {
            *p = t.rings[i].c + (*p - t.rings[i].c) * scale;
        }
        eased = i + 1;
    }
    let land = k - 1;
    let toward = (shape.v[k * cols] - shape.v[land * cols]).signum();
    for j in 0..m {
        // Slide the ring offset along the limb onto the host: oblique limbs get a long footprint.
        let w = (mesh.pos[t.at(k, j)] - ck) * (foot / rk);
        let w = w - dir * (w.dot(out) / dir.dot(out).max(0.35));
        let th = (w.dot(side) / hr).clamp(-0.95, 0.95).asin();
        let o = host.closest(near.clone(), root + axis * w.dot(axis)).2;
        let ray = out * th.cos() + side * th.sin();
        let (p, n) = host.cast(mesh, near.clone(), o, ray)?;
        // Earlier rings fold back inside the host.
        for i in 0..=land {
            shape.pos[i * cols + j] = o.lerp(p, (i + 1) as f64 / k as f64);
        }
        shape.nrm[land * cols + j] = n;
        // Keep bark at metric density over the shortened first span.
        let gap = (shape.pos[k * cols + j] - p).len() as f32;
        shape.v[land * cols + j] = shape.v[k * cols + j] - toward * gap;
    }
    for i in k..=eased.min(rows - 1) {
        for j in 0..m {
            let at = |i: usize, j: usize| shape.pos[i * cols + j % m];
            let around = at(i, j + 1) - at(i, j + m - 1);
            let mut along = (at(i, j) - at(i - 1, j)).unit();
            if i + 1 < rows {
                along = along + (at(i + 1, j) - at(i, j)).unit();
            }
            let n = around.cross(along).unit();
            let old = shape.nrm[i * cols + j];
            shape.nrm[i * cols + j] = if n.dot(old) < 0.0 { -n } else { n };
        }
    }
    Some(shape)
}

/// Closes a sleeve's thin end onto the limb inside it: one `(position, normal)` per column.
fn seat_tip(mesh: &RawMesh, t: &Tube, host: &Tube, seg: usize) -> Option<Vec<(V, V)>> {
    let last = t.rings.len() - 1;
    let near = host.span(seg, 4.0 * t.rings[last].r);
    (0..t.cols - 1)
        .map(|j| {
            let p = mesh.pos[t.at(last, j)];
            let o = host.closest(near.clone(), p).2;
            host.cast(mesh, near.clone(), o, (p - o).unit())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modeler::build::merge_raw_meshes;
    use std::f64::consts::TAU;

    /// Open tube from `o` along `d` with `(distance, radius)` rings.
    fn limb(o: V, d: V, rings: &[(f64, f64)], m: usize) -> RawMesh {
        let a = d.perp().unit();
        let b = d.cross(a);
        let mut mesh = RawMesh::default();
        for (i, &(s, r)) in rings.iter().enumerate() {
            for j in 0..=m {
                let th = TAU * (j % m) as f64 / m as f64;
                let n = a * th.cos() + b * th.sin();
                mesh.pos.push(o + d * s + n * r);
                mesh.nrm.push(n);
                mesh.uv.push([j as f32 / m as f32, s as f32]);
                if i > 0 && j < m {
                    let (p, c) = (((i - 1) * (m + 1) + j) as u32, (i * (m + 1) + j) as u32);
                    mesh.tris.push([p, p + 1, c]);
                    mesh.tris.push([p + 1, c + 1, c]);
                }
            }
        }
        mesh
    }
    fn even(n: usize, step: f64, r0: f64, r1: f64) -> Vec<(f64, f64)> {
        (0..=n)
            .map(|i| (i as f64 * step, r0 + (r1 - r0) * i as f64 / n as f64))
            .collect()
    }

    #[test]
    fn limb_lands_flared_on_its_parent_and_nothing_else_moves() {
        let (x, y, z) = (V(1.0, 0.0, 0.0), V(0.0, 1.0, 0.0), V(0.0, 0.0, 1.0));
        let root = z * 1.5;
        let parts = [
            limb(V::default(), z, &even(12, 0.25, 0.15, 0.15), 12),
            limb(root, x, &even(10, 0.1, 0.05, 0.03), 8),
            // Crosses the first limb without growing from it.
            limb(V(0.6, -1.0, 1.5), y, &even(10, 0.2, 0.02, 0.02), 6),
            // A limb sleeved by a collar from the same root.
            limb(root, y, &even(10, 0.1, 0.06, 0.04), 8),
            limb(root, y, &[(0.0, 0.14), (0.3, 0.062)], 8),
        ];
        let before = merge_raw_meshes(&parts);
        let mut after = before.clone();
        blend(&mut after);

        assert_eq!(after.tris, before.tris);
        assert!(after.uv.iter().zip(&before.uv).all(|(a, b)| a[0] == b[0]));
        let starts: Vec<usize> = parts
            .iter()
            .scan(0, |s, p| {
                *s += p.pos.len();
                Some(*s - p.pos.len())
            })
            .collect();
        for still in [0, 2, 3] {
            for i in starts[still]..starts[still] + parts[still].pos.len() {
                assert_eq!(after.pos[i].a(), before.pos[i].a(), "part {still} moved");
            }
        }
        // Ring 1 of the bare limb and ring 0 of the collar are the visible footprints.
        for (ring, across, r) in [(starts[1] + 9, y, 0.05), (starts[4], x, 0.062)] {
            let mut wide: f64 = 0.0;
            for i in ring..ring + 9 {
                let (p, n) = (after.pos[i], after.nrm[i]);
                let d = V(p.0, p.1, 0.0);
                assert!(
                    (0.14..=0.15).contains(&d.len()),
                    "off the parent: {}",
                    d.len()
                );
                assert!(n.dot(d.unit()) > 0.95, "shading breaks at the footprint");
                wide = wide.max(p.dot(across).abs()).max((p.2 - 1.5).abs());
            }
            assert!(wide > 1.2 * r, "no flare: {wide}");
            assert_eq!(after.pos[ring].a(), after.pos[ring + 8].a(), "seam opened");
            assert_eq!(after.nrm[ring].a(), after.nrm[ring + 8].a());
            assert_eq!(after.uv[ring][1], after.uv[ring + 8][1]);
        }
        // The collar's far ring closes onto the limb inside it (radius 0.054 at 0.3 m).
        for p in &after.pos[starts[4] + 9..starts[4] + 18] {
            let d = V(p.0, 0.0, p.2 - 1.5).len();
            assert!((0.048..=0.0545).contains(&d), "collar lip stands off: {d}");
        }
        assert!(after.nrm.iter().all(|n| (n.len() - 1.0).abs() < 1e-9));
    }

    #[test]
    fn non_tube_parts_are_left_alone() {
        let mut mesh = limb(V::default(), V(0.0, 0.0, 1.0), &even(4, 0.2, 0.1, 0.1), 6);
        mesh.tris.pop();
        let before = mesh.pos.clone();
        blend(&mut mesh);
        assert!(mesh.pos.iter().zip(&before).all(|(a, b)| a.a() == b.a()));
    }
}
