use super::build::merge_raw_meshes;
use super::types::RawMesh;
use crate::mesh_bvh::{Aabb, FlatBvh};
use crate::mesh_polish::{TriMesh, build_weighted_normals_and_split_with_map};
use crate::{R, V};
use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet, VecDeque};
use std::f64::consts::PI;

/// Geometric tolerance: points closer than this are one vertex, and a point this close to a
/// plane, edge or segment lies on it. Well above the 1e-7 grid the edge diagnostics round to.
const EPS: f64 = 1e-6;

#[inline]
fn pad_aabb(mut bb: Aabb, pad: f64) -> Aabb {
    for k in 0..3 {
        bb.lo[k] -= pad;
        bb.hi[k] += pad;
    }
    bb
}

fn query_aabb(bvh: &FlatBvh, qbb: Aabb, out: &mut Vec<usize>) {
    out.clear();
    if bvh.nodes.is_empty() {
        return;
    }
    let mut stack = [0u32; 128];
    let mut sp = 1usize;
    stack[0] = 0;
    let mut extra = Vec::new();
    while sp > 0 || !extra.is_empty() {
        let ni = if sp > 0 {
            sp -= 1;
            stack[sp]
        } else {
            extra.pop().unwrap()
        };
        let n = bvh.nodes[ni as usize];
        if !n.bb.overlaps(qbb) {
            continue;
        }
        if n.count > 0 {
            let s = n.start as usize;
            for &ti in &bvh.tri_order[s..s + n.count as usize] {
                out.push(ti as usize);
            }
        } else {
            for ch in [n.left, n.right] {
                if sp < stack.len() {
                    stack[sp] = ch;
                    sp += 1;
                } else {
                    extra.push(ch);
                }
            }
        }
    }
}

#[inline]
fn edge_key(a: u32, b: u32) -> [u32; 2] {
    if a < b { [a, b] } else { [b, a] }
}

#[inline]
fn orient(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

#[inline]
fn len2d(a: [f64; 2], b: [f64; 2]) -> f64 {
    (b[0] - a[0]).hypot(b[1] - a[1])
}

/// Union-find whose roots are the smallest member, so component order is deterministic.
struct Dsu(Vec<usize>);

impl Dsu {
    fn new(n: usize) -> Self {
        Self((0..n).collect())
    }

    fn find(&mut self, mut i: usize) -> usize {
        while self.0[i] != i {
            self.0[i] = self.0[self.0[i]];
            i = self.0[i];
        }
        i
    }

    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.find(a), self.find(b));
        self.0[a.max(b)] = a.min(b);
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Side {
    A,
    B,
}

/// One operand as a whole, queried by generalized winding number (`w > 0.5` => inside), so
/// overlapping primitives merged without CSG still count as one solid.
struct Solid {
    tris: Vec<[usize; 3]>,
    bvh: FlatBvh,
    node_area: Vec<V>,
}

impl Solid {
    fn new(pos: &[V], tris: Vec<[usize; 3]>) -> Self {
        let bvh = FlatBvh::build(pos, &tris);
        let mut node_area = vec![V::default(); bvh.nodes.len()];
        for i in (0..bvh.nodes.len()).rev() {
            let n = bvh.nodes[i];
            if n.count > 0 {
                let s = n.start as usize;
                let mut acc = V::default();
                for &ti in &bvh.tri_order[s..s + n.count as usize] {
                    let [a, b, c] = tris[ti as usize].map(|i| pos[i]);
                    acc = acc + (b - a).cross(c - a) * 0.5;
                }
                node_area[i] = acc;
            } else {
                node_area[i] = node_area[n.left as usize] + node_area[n.right as usize];
            }
        }
        Self {
            tris,
            bvh,
            node_area,
        }
    }

    #[inline]
    fn tri_solid_angle(p: V, a: V, b: V, c: V) -> f64 {
        let (pa, pb, pc) = (a - p, b - p, c - p);
        let (la, lb, lc) = (pa.len(), pb.len(), pc.len());
        if la < 1e-12 || lb < 1e-12 || lc < 1e-12 {
            return 0.0;
        }
        let num = pa.dot(pb.cross(pc));
        let den = la * lb * lc + pa.dot(pb) * lc + pb.dot(pc) * la + pc.dot(pa) * lb;
        2.0 * num.atan2(den)
    }

    /// Generalized winding number `w(p)` via exact solid angle + BVH dipole pruning.
    fn winding(&self, pos: &[V], p: V) -> f64 {
        let mut omega = 0.0;
        let mut stack = [0u32; 128];
        let mut sp = 1usize;
        stack[0] = 0;
        let mut extra = Vec::new();
        while sp > 0 || !extra.is_empty() {
            let ni = if sp > 0 {
                sp -= 1;
                stack[sp] as usize
            } else {
                extra.pop().unwrap() as usize
            };
            let n = self.bvh.nodes[ni];
            let cx = 0.5 * (n.bb.lo[0] + n.bb.hi[0]);
            let cy = 0.5 * (n.bb.lo[1] + n.bb.hi[1]);
            let cz = 0.5 * (n.bb.lo[2] + n.bb.hi[2]);
            let hx = 0.5 * (n.bb.hi[0] - n.bb.lo[0]);
            let hy = 0.5 * (n.bb.hi[1] - n.bb.lo[1]);
            let hz = 0.5 * (n.bb.hi[2] - n.bb.lo[2]);
            let r2 = hx * hx + hy * hy + hz * hz;
            let diff = V(cx, cy, cz) - p;
            let d2 = diff.dot(diff);
            if d2 > 36.0 * r2 && d2 > 1e-12 {
                omega += self.node_area[ni].dot(diff) / (d2 * d2.sqrt());
                continue;
            }
            if n.count > 0 {
                let s = n.start as usize;
                for &ti in &self.bvh.tri_order[s..s + n.count as usize] {
                    let [a, b, c] = self.tris[ti as usize].map(|i| pos[i]);
                    omega += Self::tri_solid_angle(p, a, b, c);
                }
            } else {
                for ch in [n.left, n.right] {
                    if sp < stack.len() {
                        stack[sp] = ch;
                        sp += 1;
                    } else {
                        extra.push(ch);
                    }
                }
            }
        }
        omega / (4.0 * PI)
    }

    fn contains(&self, pos: &[V], p: V) -> bool {
        self.bvh.root_bb().contains_point(p, EPS) && self.winding(pos, p) > 0.5
    }
}

struct Tri {
    v: [u32; 3],
    uv: [[f32; 2]; 3],
    side: Side,
    /// Connected component within its operand (see `Soup::assign_shells`).
    shell: u32,
    n: V,
    d: f64,
}

impl Tri {
    #[inline]
    fn dist(&self, p: V) -> f64 {
        self.n.dot(p) - self.d
    }
}

/// In-plane coordinates of one triangle (counter-clockwise when seen from its normal).
struct Frame {
    o: V,
    e1: V,
    e2: V,
}

impl Frame {
    fn of(t: &Tri, pos: &[V]) -> Self {
        let o = pos[t.v[0] as usize];
        let e1 = (pos[t.v[1] as usize] - o).unit();
        Self {
            o,
            e1,
            e2: t.n.cross(e1),
        }
    }

    #[inline]
    fn p2(&self, p: V) -> [f64; 2] {
        let q = p - self.o;
        [q.dot(self.e1), q.dot(self.e2)]
    }

    fn corners(&self, t: &Tri, pos: &[V]) -> [[f64; 2]; 3] {
        t.v.map(|i| self.p2(pos[i as usize]))
    }
}

/// Where a cut segment inside a triangle comes from; decides how its crossings are computed.
#[derive(Clone, Copy)]
enum Src {
    /// Intersection line with the plane of another triangle.
    Plane(usize),
    /// An edge of a same-plane triangle.
    Edge([u32; 2]),
}

#[derive(Clone, Copy)]
struct Seg {
    a: u32,
    b: u32,
    src: Src,
}

/// Both operands as one triangle soup over a single welded vertex table. Every intersection
/// point is computed once from canonical inputs and interned, so the triangles on both sides
/// of a seam or of an original edge receive the very same vertex ids.
struct Soup {
    pos: Vec<V>,
    grid: HashMap<[i64; 3], Vec<u32>>,
    tris: Vec<Tri>,
    /// Per triangle: cut segments, same-plane partners and points located strictly inside.
    segs: Vec<Vec<Seg>>,
    coplanar: Vec<Vec<usize>>,
    inner: Vec<Vec<u32>>,
    /// Points located on an original edge, shared by both triangles of that edge.
    edge_pts: HashMap<[u32; 2], Vec<u32>>,
}

type Subdivision = (Vec<[u32; 3]>, Vec<[u32; 2]>);

impl Soup {
    fn new(a: &RawMesh, b: &RawMesh) -> R<Self> {
        let mut s = Soup {
            pos: Vec::new(),
            grid: HashMap::new(),
            tris: Vec::new(),
            segs: Vec::new(),
            coplanar: Vec::new(),
            inner: Vec::new(),
            edge_pts: HashMap::new(),
        };
        for (side, m) in [(Side::A, a), (Side::B, b)] {
            let mut ids = vec![u32::MAX; m.pos.len()];
            for tri in &m.tris {
                let mut v = [0u32; 3];
                for k in 0..3 {
                    let i = tri[k] as usize;
                    let p = *m
                        .pos
                        .get(i)
                        .ok_or("boolean: triangle index out of bounds")?;
                    if !(p.0.is_finite() && p.1.is_finite() && p.2.is_finite()) {
                        return Err("boolean: non-finite vertex".into());
                    }
                    if ids[i] == u32::MAX {
                        ids[i] = s.intern(p);
                    }
                    v[k] = ids[i];
                }
                let [p0, p1, p2] = v.map(|i| s.pos[i as usize]);
                let nr = (p1 - p0).cross(p2 - p0);
                if v[0] == v[1] || v[1] == v[2] || v[2] == v[0] || nr.len() <= 1e-16 {
                    continue;
                }
                let n = nr.unit();
                s.tris.push(Tri {
                    v,
                    uv: tri.map(|i| m.uv.get(i as usize).copied().unwrap_or([0.0; 2])),
                    side,
                    shell: 0,
                    n,
                    d: n.dot(p0),
                });
            }
        }
        let n = s.tris.len();
        s.segs = vec![Vec::new(); n];
        s.coplanar = vec![Vec::new(); n];
        s.inner = vec![Vec::new(); n];
        Ok(s)
    }

    fn intern(&mut self, p: V) -> u32 {
        let c = [
            (p.0 / EPS).floor() as i64,
            (p.1 / EPS).floor() as i64,
            (p.2 / EPS).floor() as i64,
        ];
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    if let Some(ids) = self.grid.get(&[c[0] + dx, c[1] + dy, c[2] + dz]) {
                        for &id in ids {
                            if (self.pos[id as usize] - p).len() <= EPS {
                                return id;
                            }
                        }
                    }
                }
            }
        }
        let id = self.pos.len() as u32;
        self.pos.push(p);
        self.grid.entry(c).or_default().push(id);
        id
    }

    /// Splits each operand into shells: components joined across edges that exactly two of its
    /// triangles share, so primitives merged without CSG stay apart even where they touch.
    /// Returns the shell count per operand.
    fn assign_shells(&mut self) -> [u32; 2] {
        let mut half: Vec<(Side, [u32; 2], usize)> = Vec::with_capacity(self.tris.len() * 3);
        for (i, t) in self.tris.iter().enumerate() {
            for k in 0..3 {
                half.push((t.side, edge_key(t.v[k], t.v[(k + 1) % 3]), i));
            }
        }
        half.sort_unstable();
        let mut dsu = Dsu::new(self.tris.len());
        for g in half.chunk_by(|x, y| (x.0, x.1) == (y.0, y.1)) {
            if let [x, y] = g {
                dsu.join(x.2, y.2);
            }
        }
        let mut id_of_root = vec![u32::MAX; self.tris.len()];
        let mut count = [0u32; 2];
        for i in 0..self.tris.len() {
            let r = dsu.find(i);
            let side = self.tris[i].side as usize;
            if id_of_root[r] == u32::MAX {
                id_of_root[r] = count[side];
                count[side] += 1;
            }
            self.tris[i].shell = id_of_root[r];
        }
        count
    }

    /// Edge `a`-`b` crossing the plane of triangle `t`, computed the same way from both sides.
    fn edge_plane(&self, a: u32, b: u32, t: usize) -> V {
        let [a, b] = edge_key(a, b);
        let (pa, pb) = (self.pos[a as usize], self.pos[b as usize]);
        let (da, db) = (self.tris[t].dist(pa), self.tris[t].dist(pb));
        pa + (pb - pa) * (da / (da - db))
    }

    /// Crossing of two same-plane edges, computed the same way from both sides.
    fn edge_edge(&self, e: [u32; 2], f: [u32; 2]) -> V {
        let (e, f) = if e < f { (e, f) } else { (f, e) };
        let [a, b, c, d] = [e[0], e[1], f[0], f[1]].map(|i| self.pos[i as usize]);
        let (u, w) = (b - a, d - c);
        let n = u.cross(w);
        a + u * ((c - a).cross(w).dot(n) / n.dot(n))
    }

    /// Common point of three planes, independent of the order they are given in.
    fn three_planes(&self, t: usize, u: usize, w: usize) -> Option<V> {
        let mut ids = [t, u, w];
        ids.sort_unstable();
        let [a, b, c] = ids.map(|i| &self.tris[i]);
        let det = a.n.dot(b.n.cross(c.n));
        (det.abs() > 1e-6).then(|| {
            (b.n.cross(c.n) * a.d + c.n.cross(a.n) * b.d + a.n.cross(b.n) * c.d) * (1.0 / det)
        })
    }

    /// Signed distances of `of`'s corners to the plane of `plane`, snapped to zero within EPS.
    fn plane_dists(&self, plane: usize, of: usize) -> [f64; 3] {
        let pl = &self.tris[plane];
        self.tris[of].v.map(|i| {
            let d = pl.dist(self.pos[i as usize]);
            if d.abs() <= EPS { 0.0 } else { d }
        })
    }

    /// The part of triangle `t` lying on the plane of `u`, when it is a segment.
    fn plane_cut(&mut self, t: usize, u: usize, d: [f64; 3]) -> Option<[u32; 2]> {
        let v = self.tris[t].v;
        let mut out: Vec<u32> = Vec::with_capacity(3);
        for k in 0..3 {
            let j = (k + 1) % 3;
            if d[k] == 0.0 {
                out.push(v[k]);
            }
            if d[k] * d[j] < 0.0 {
                let p = self.edge_plane(v[k], v[j], u);
                out.push(self.intern(p));
            }
        }
        out.dedup();
        if out.len() > 1 && out[0] == out[out.len() - 1] {
            out.pop();
        }
        (out.len() == 2).then(|| [out[0], out[1]])
    }

    /// Cut segment shared by two triangles of different shells, or their same-plane overlap.
    fn intersect(&mut self, t: usize, u: usize) {
        let dt = self.plane_dists(u, t);
        if dt.iter().all(|&d| d > 0.0) || dt.iter().all(|&d| d < 0.0) {
            return;
        }
        let du = self.plane_dists(t, u);
        if du.iter().all(|&d| d > 0.0) || du.iter().all(|&d| d < 0.0) {
            return;
        }
        if dt == [0.0; 3] || du == [0.0; 3] {
            self.coplanar(t, u);
            self.coplanar(u, t);
            return;
        }
        let (Some(p), Some(q)) = (self.plane_cut(t, u, dt), self.plane_cut(u, t, du)) else {
            return;
        };
        let dir = self.tris[t].n.cross(self.tris[u].n);
        let s = |i: u32| dir.dot(self.pos[i as usize]);
        let (p0, p1) = if s(p[0]) <= s(p[1]) {
            (p[0], p[1])
        } else {
            (p[1], p[0])
        };
        let (q0, q1) = if s(q[0]) <= s(q[1]) {
            (q[0], q[1])
        } else {
            (q[1], q[0])
        };
        let a = if s(p0) >= s(q0) { p0 } else { q0 };
        let b = if s(p1) <= s(q1) { p1 } else { q1 };
        if a == b || s(b) - s(a) <= EPS * dir.len() {
            return;
        }
        self.segs[t].push(Seg {
            a,
            b,
            src: Src::Plane(u),
        });
        self.segs[u].push(Seg {
            a,
            b,
            src: Src::Plane(t),
        });
    }

    /// Same-plane pair: the parts of `u`'s edges inside `t` become cut segments of `t`.
    fn coplanar(&mut self, t: usize, u: usize) {
        self.coplanar[t].push(u);
        let f = Frame::of(&self.tris[t], &self.pos);
        let c = f.corners(&self.tris[t], &self.pos);
        let (tv, uv) = (self.tris[t].v, self.tris[u].v);
        for k in 0..3 {
            let (ea, eb) = (uv[k], uv[(k + 1) % 3]);
            let (pa, pb) = (f.p2(self.pos[ea as usize]), f.p2(self.pos[eb as usize]));
            let (mut s0, mut s1) = (0.0f64, 1.0f64);
            let (mut by0, mut by1) = (None, None);
            for j in 0..3 {
                let (ca, cb) = (c[j], c[(j + 1) % 3]);
                let len = len2d(ca, cb);
                let (ga, gb) = (orient(ca, cb, pa) / len, orient(ca, cb, pb) / len);
                if ga < -EPS && gb < -EPS {
                    (s0, s1) = (1.0, 0.0);
                } else if ga < -EPS || gb < -EPS {
                    let sx = ga / (ga - gb);
                    if ga < gb {
                        if sx > s0 {
                            (s0, by0) = (sx, Some(j));
                        }
                    } else if sx < s1 {
                        (s1, by1) = (sx, Some(j));
                    }
                }
            }
            if (s1 - s0) * len2d(pa, pb) <= EPS {
                continue;
            }
            let fe = edge_key(ea, eb);
            let [a, b] = [(by0, ea), (by1, eb)].map(|(by, vertex)| match by {
                None => vertex,
                Some(j) => {
                    let p = self.edge_edge(edge_key(tv[j], tv[(j + 1) % 3]), fe);
                    self.intern(p)
                }
            });
            if a != b {
                self.segs[t].push(Seg {
                    a,
                    b,
                    src: Src::Edge(fe),
                });
            }
        }
    }

    /// Points where two cut segments of `t` cross. Each is computed from the planes and edges
    /// that define it, so every triangle through the point computes the same one.
    fn cross_segments(&mut self, t: usize) -> Vec<u32> {
        let mut out = Vec::new();
        if self.segs[t].len() < 2 {
            return out;
        }
        let segs = std::mem::take(&mut self.segs[t]);
        let f = Frame::of(&self.tris[t], &self.pos);
        let p2: Vec<[[f64; 2]; 2]> = segs
            .iter()
            .map(|s| [s.a, s.b].map(|i| f.p2(self.pos[i as usize])))
            .collect();
        let proper = |x: f64, y: f64| (x > EPS && y < -EPS) || (x < -EPS && y > EPS);
        for i in 0..segs.len() {
            for j in i + 1..segs.len() {
                let (s1, s2) = (segs[i], segs[j]);
                let ([a1, b1], [a2, b2]) = (p2[i], p2[j]);
                let (l1, l2) = (len2d(a1, b1), len2d(a2, b2));
                let (o1, o2) = (orient(a1, b1, a2) / l1, orient(a1, b1, b2) / l1);
                let (o3, o4) = (orient(a2, b2, a1) / l2, orient(a2, b2, b1) / l2);
                if !(proper(o1, o2) && proper(o3, o4)) {
                    continue;
                }
                let exact = match (s1.src, s2.src) {
                    (Src::Plane(u), Src::Plane(w)) => self.three_planes(t, u, w),
                    (Src::Plane(u), Src::Edge(e)) | (Src::Edge(e), Src::Plane(u)) => {
                        Some(self.edge_plane(e[0], e[1], u))
                    }
                    (Src::Edge(e), Src::Edge(g)) => Some(self.edge_edge(e, g)),
                };
                let p = exact.unwrap_or_else(|| {
                    let k = o3 / (o3 - o4);
                    let [x, y] = [a1[0] + (b1[0] - a1[0]) * k, a1[1] + (b1[1] - a1[1]) * k];
                    f.o + f.e1 * x + f.e2 * y
                });
                out.push(self.intern(p));
            }
        }
        self.segs[t] = segs;
        out
    }

    /// Registers point `p` with every triangle it lies on: on an original edge (shared with
    /// the neighbour through `edge_pts`) or inside.
    fn locate(&mut self, bvh: &FlatBvh, p: u32, hits: &mut Vec<usize>) {
        let q = self.pos[p as usize];
        query_aabb(bvh, pad_aabb(Aabb::from_tri(q, q, q), EPS), hits);
        for &x in hits.iter() {
            let tri = &self.tris[x];
            if tri.v.contains(&p) || tri.dist(q).abs() > EPS {
                continue;
            }
            let f = Frame::of(tri, &self.pos);
            let c = f.corners(tri, &self.pos);
            let q2 = f.p2(q);
            let g =
                [0, 1, 2].map(|k| orient(c[k], c[(k + 1) % 3], q2) / len2d(c[k], c[(k + 1) % 3]));
            if g.iter().any(|&g| g < -EPS) {
                continue;
            }
            let k = (0..3).min_by(|&i, &j| g[i].total_cmp(&g[j])).unwrap();
            if g[k] <= EPS {
                let e = edge_key(tri.v[k], tri.v[(k + 1) % 3]);
                self.edge_pts.entry(e).or_default().push(p);
            } else {
                self.inner[x].push(p);
            }
        }
    }

    /// Constrained triangulation of `t` over the points located on it and its cut segments.
    /// Adds no vertex, so the pieces meet their neighbours exactly at shared ids. Returns
    /// `None` when nothing touches `t`, otherwise its pieces and the cut edges between them.
    fn subdivide(&self, t: usize) -> Option<Subdivision> {
        let tri = &self.tris[t];
        let boundary: [Vec<u32>; 3] = std::array::from_fn(|k| {
            let (a, b) = (tri.v[k], tri.v[(k + 1) % 3]);
            let Some(list) = self.edge_pts.get(&edge_key(a, b)) else {
                return Vec::new();
            };
            let (pa, ab) = (
                self.pos[a as usize],
                self.pos[b as usize] - self.pos[a as usize],
            );
            let mut on: Vec<(f64, u32)> = list
                .iter()
                .map(|&p| ((self.pos[p as usize] - pa).dot(ab) / ab.dot(ab), p))
                .filter(|&(s, p)| p != a && p != b && s > 0.0 && s < 1.0)
                .collect();
            on.sort_by(|x, y| x.0.total_cmp(&y.0));
            on.into_iter().map(|x| x.1).collect()
        });
        let segs = &self.segs[t];
        if segs.is_empty() && self.inner[t].is_empty() && boundary.iter().all(Vec::is_empty) {
            return None;
        }
        let mut gid: Vec<u32> = tri.v.to_vec();
        let mut local: HashMap<u32, usize> =
            tri.v.iter().enumerate().map(|(i, &g)| (g, i)).collect();
        let mut fresh = |g: u32| match local.entry(g) {
            Entry::Occupied(_) => None,
            Entry::Vacant(slot) => {
                slot.insert(gid.len());
                gid.push(g);
                Some(gid.len() - 1)
            }
        };
        let boundary_local =
            boundary.map(|list| list.into_iter().filter_map(&mut fresh).collect::<Vec<_>>());
        let first_inner = 3 + boundary_local.iter().map(Vec::len).sum::<usize>();
        for &g in self.inner[t]
            .iter()
            .chain(segs.iter().flat_map(|s| [&s.a, &s.b]))
        {
            fresh(g);
        }
        let f = Frame::of(tri, &self.pos);
        let mut cdt = Cdt::new(gid.iter().map(|&g| f.p2(self.pos[g as usize])).collect());
        for (k, pts) in boundary_local.iter().enumerate() {
            let mut prev = k;
            for &x in pts {
                cdt.split_boundary(prev, (k + 1) % 3, x);
                prev = x;
            }
        }
        for x in first_inner..gid.len() {
            cdt.insert(x);
        }
        let mut fixed = Vec::new();
        for s in segs {
            let (a, b) = (local[&s.a], local[&s.b]);
            let (pa, pb) = (self.pos[s.a as usize], self.pos[s.b as usize]);
            let ab = pb - pa;
            let mut chain: Vec<(f64, usize)> = (0..gid.len())
                .filter(|&x| x != a && x != b && cdt.placed[x])
                .filter_map(|x| {
                    let q = self.pos[gid[x] as usize];
                    let s = (q - pa).dot(ab) / ab.dot(ab);
                    (s > 0.0 && s < 1.0 && (pa + ab * s - q).len() <= EPS).then_some((s, x))
                })
                .collect();
            chain.sort_by(|x, y| x.0.total_cmp(&y.0));
            let mut prev = a;
            for x in chain.into_iter().map(|c| c.1).chain([b]) {
                if cdt.constrain(prev, x) {
                    fixed.push(edge_key(gid[prev], gid[x]));
                }
                prev = x;
            }
        }
        let pieces = cdt.tri.iter().map(|t| t.map(|i| gid[i])).collect();
        Some((pieces, fixed))
    }

    /// UV of point `g` on triangle `t`, interpolated from its corners.
    fn uv_at(&self, t: usize, g: u32) -> [f32; 2] {
        let tri = &self.tris[t];
        if let Some(k) = tri.v.iter().position(|&v| v == g) {
            return tri.uv[k];
        }
        let f = Frame::of(tri, &self.pos);
        let c = f.corners(tri, &self.pos);
        let p = f.p2(self.pos[g as usize]);
        let area = orient(c[0], c[1], c[2]);
        let l = [
            orient(c[1], c[2], p),
            orient(c[2], c[0], p),
            orient(c[0], c[1], p),
        ]
        .map(|x| x / area);
        let mix = |i: usize| (0..3).map(|k| l[k] * tri.uv[k][i] as f64).sum::<f64>() as f32;
        [mix(0), mix(1)]
    }
}

/// Constrained triangulation inside one triangle (local vertices 0..3 are its corners).
struct Cdt {
    p: Vec<[f64; 2]>,
    placed: Vec<bool>,
    tri: Vec<[usize; 3]>,
    owner: HashMap<(usize, usize), usize>,
    fixed: HashSet<(usize, usize)>,
}

impl Cdt {
    fn new(p: Vec<[f64; 2]>) -> Self {
        let mut placed = vec![false; p.len()];
        placed[..3].fill(true);
        let mut cdt = Self {
            p,
            placed,
            tri: Vec::new(),
            owner: HashMap::new(),
            fixed: HashSet::new(),
        };
        cdt.put(0, [0, 1, 2]);
        cdt
    }

    fn put(&mut self, i: usize, t: [usize; 3]) {
        if i < self.tri.len() {
            let old = self.tri[i];
            for k in 0..3 {
                let e = (old[k], old[(k + 1) % 3]);
                if self.owner.get(&e) == Some(&i) {
                    self.owner.remove(&e);
                }
            }
            self.tri[i] = t;
        } else {
            self.tri.push(t);
        }
        for k in 0..3 {
            self.owner.insert((t[k], t[(k + 1) % 3]), i);
        }
    }

    fn third(t: [usize; 3], a: usize, b: usize) -> usize {
        t.into_iter().find(|&x| x != a && x != b).unwrap()
    }

    /// Splits the hull edge `a`->`b` at `x`, which lies on it.
    fn split_boundary(&mut self, a: usize, b: usize, x: usize) {
        let i = self.owner[&(a, b)];
        let c = Self::third(self.tri[i], a, b);
        self.put(i, [a, x, c]);
        self.put(self.tri.len(), [x, b, c]);
        self.placed[x] = true;
        self.legalize(&[(c, a), (b, c)]);
    }

    fn insert(&mut self, x: usize) {
        let px = self.p[x];
        let edge_d =
            |s: &Self, a: usize, b: usize| orient(s.p[a], s.p[b], px) / len2d(s.p[a], s.p[b]);
        let mut best = (f64::NEG_INFINITY, 0);
        for (i, t) in self.tri.iter().enumerate() {
            let m = (0..3)
                .map(|k| edge_d(self, t[k], t[(k + 1) % 3]))
                .fold(f64::INFINITY, f64::min);
            if m > best.0 {
                best = (m, i);
            }
        }
        let (i, t) = (best.1, self.tri[best.1]);
        if best.0 < -EPS || t.iter().any(|&v| len2d(self.p[v], px) <= EPS) {
            return;
        }
        self.placed[x] = true;
        for k in 0..3 {
            let (a, b, c) = (t[k], t[(k + 1) % 3], t[(k + 2) % 3]);
            if edge_d(self, a, b).abs() > EPS {
                continue;
            }
            self.put(i, [a, x, c]);
            self.put(self.tri.len(), [x, b, c]);
            match self.owner.get(&(b, a)) {
                Some(&j) => {
                    let d = Self::third(self.tri[j], b, a);
                    self.put(j, [b, x, d]);
                    self.put(self.tri.len(), [x, a, d]);
                    self.legalize(&[(c, a), (b, c), (d, b), (a, d)]);
                }
                None => self.legalize(&[(c, a), (b, c)]),
            }
            return;
        }
        let [a, b, c] = t;
        self.put(i, [a, b, x]);
        self.put(self.tri.len(), [b, c, x]);
        self.put(self.tri.len(), [c, a, x]);
        self.legalize(&[(a, b), (b, c), (c, a)]);
    }

    /// Flips edge `a`->`b` (triangles `a,b,c` and `b,a,d`) to `c`-`d` if that keeps both CCW.
    fn flip(&mut self, a: usize, b: usize) -> Option<(usize, usize)> {
        let (&i, &j) = (self.owner.get(&(a, b))?, self.owner.get(&(b, a))?);
        let c = Self::third(self.tri[i], a, b);
        let d = Self::third(self.tri[j], b, a);
        let p = &self.p;
        if orient(p[c], p[a], p[d]) <= 0.0 || orient(p[c], p[d], p[b]) <= 0.0 {
            return None;
        }
        self.put(i, [c, a, d]);
        self.put(j, [c, d, b]);
        Some((c, d))
    }

    /// Lawson flips toward Delaunay, starting from the given directed edges.
    fn legalize(&mut self, start: &[(usize, usize)]) {
        let mut stack = start.to_vec();
        let mut budget = 64 * (self.p.len() + 8);
        while let Some((a, b)) = stack.pop() {
            budget = match budget.checked_sub(1) {
                Some(n) => n,
                None => return,
            };
            if self.fixed.contains(&(a.min(b), a.max(b))) {
                continue;
            }
            let (Some(&i), Some(&j)) = (self.owner.get(&(a, b)), self.owner.get(&(b, a))) else {
                continue;
            };
            let c = Self::third(self.tri[i], a, b);
            let d = Self::third(self.tri[j], b, a);
            if !in_circle(self.p[a], self.p[b], self.p[c], self.p[d]) {
                continue;
            }
            if self.flip(a, b).is_some() {
                stack.push((a, d));
                stack.push((d, b));
            }
        }
    }

    /// Makes `a`-`b` an edge by flipping the edges it crosses (Sloan); false if it cannot.
    fn constrain(&mut self, a: usize, b: usize) -> bool {
        if !(self.placed[a] && self.placed[b]) {
            return false;
        }
        let (pa, pb) = (self.p[a], self.p[b]);
        let crosses = |s: &Self, u: usize, v: usize| {
            u != a && u != b && v != a && v != b && {
                let (pu, pv) = (s.p[u], s.p[v]);
                orient(pa, pb, pu) * orient(pa, pb, pv) < 0.0
                    && orient(pu, pv, pa) * orient(pu, pv, pb) < 0.0
            }
        };
        let mut queue: VecDeque<(usize, usize)> = VecDeque::new();
        for t in &self.tri {
            for k in 0..3 {
                let (u, v) = (t[k], t[(k + 1) % 3]);
                if u < v && crosses(self, u, v) {
                    queue.push_back((u, v));
                }
            }
        }
        let mut budget = 64 * (self.tri.len() + 8);
        while let Some((u, v)) = queue.pop_front() {
            if self.fixed.contains(&(u, v)) || budget == 0 {
                return false;
            }
            budget -= 1;
            match self.flip(u, v) {
                Some((c, d)) => {
                    if crosses(self, c, d) {
                        queue.push_back((c.min(d), c.max(d)));
                    }
                }
                None if self.owner.contains_key(&(u, v)) || self.owner.contains_key(&(v, u)) => {
                    queue.push_back((u, v));
                }
                None => {}
            }
        }
        let ok = self.owner.contains_key(&(a, b)) || self.owner.contains_key(&(b, a));
        if ok {
            self.fixed.insert((a.min(b), a.max(b)));
        }
        ok
    }
}

fn in_circle(a: [f64; 2], b: [f64; 2], c: [f64; 2], d: [f64; 2]) -> bool {
    let (adx, ady) = (a[0] - d[0], a[1] - d[1]);
    let (bdx, bdy) = (b[0] - d[0], b[1] - d[1]);
    let (cdx, cdy) = (c[0] - d[0], c[1] - d[1]);
    let (ad, bd, cd) = (
        adx * adx + ady * ady,
        bdx * bdx + bdy * bdy,
        cdx * cdx + cdy * cdy,
    );
    let (x, y, z) = (
        bdx * cdy - cdx * bdy,
        cdx * ady - adx * cdy,
        adx * bdy - bdx * ady,
    );
    let det = ad * x + bd * y + cd * z;
    let perm = ad * ((bdx * cdy).abs() + (cdx * bdy).abs())
        + bd * ((cdx * ady).abs() + (adx * cdy).abs())
        + cd * ((adx * bdy).abs() + (bdx * ady).abs());
    det > 1e-10 * perm
}

fn finish(pos: &[V], tris: Vec<[usize; 3]>, uv_by_corner: Vec<[[f32; 2]; 3]>) -> RawMesh {
    let tm = TriMesh {
        pos: pos.to_vec(),
        tris,
    };
    let (pos, nrm, normal_tris, _) = build_weighted_normals_and_split_with_map(&tm, 52.0);
    let mut result = RawMesh::default();
    let mut map = HashMap::new();
    for (tri, uvs) in normal_tris.into_iter().zip(uv_by_corner) {
        let mut out = [0u32; 3];
        for k in 0..3 {
            let key = (tri[k], uvs[k][0].to_bits(), uvs[k][1].to_bits());
            out[k] = *map.entry(key).or_insert_with(|| {
                let id = result.pos.len() as u32;
                result.pos.push(pos[tri[k]]);
                result.nrm.push(nrm[tri[k]]);
                result.uv.push(uvs[k]);
                id
            });
        }
        result.tris.push(out);
    }
    result
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BoolOp {
    Union,
    Cut,
    Intersect,
}

fn bounds(mesh: &RawMesh) -> Aabb {
    let bb = mesh.aabb().unwrap();
    Aabb {
        lo: bb.min.a(),
        hi: bb.max.a(),
    }
}

fn boolean(a: &RawMesh, b: &RawMesh, op: BoolOp) -> R<RawMesh> {
    let only_a = || match op {
        BoolOp::Union | BoolOp::Cut => a.clone(),
        BoolOp::Intersect => RawMesh::default(),
    };
    let only_b = || match op {
        BoolOp::Union => b.clone(),
        BoolOp::Cut | BoolOp::Intersect => RawMesh::default(),
    };
    if a.is_empty() {
        return Ok(only_b());
    }
    if b.is_empty() {
        return Ok(only_a());
    }
    if !pad_aabb(bounds(a), EPS).overlaps(bounds(b)) {
        return Ok(match op {
            BoolOp::Union => merge_raw_meshes(&[a.clone(), b.clone()]),
            BoolOp::Cut => a.clone(),
            BoolOp::Intersect => RawMesh::default(),
        });
    }
    let mut soup = Soup::new(a, b)?;
    if !soup.tris.iter().any(|t| t.side == Side::A) {
        return Ok(only_b());
    }
    if !soup.tris.iter().any(|t| t.side == Side::B) {
        return Ok(only_a());
    }
    let shell_count = soup.assign_shells();
    let solids = [Side::A, Side::B].map(|side| {
        let tris = soup
            .tris
            .iter()
            .filter(|t| t.side == side)
            .map(|t| t.v.map(|i| i as usize));
        Solid::new(&soup.pos, tris.collect())
    });

    // 1. Cut segments between every two triangles of different shells.
    let tri_idx: Vec<[usize; 3]> = soup.tris.iter().map(|t| t.v.map(|i| i as usize)).collect();
    let bvh = FlatBvh::build(&soup.pos, &tri_idx);
    let mut hits = Vec::new();
    for t in 0..soup.tris.len() {
        let [p0, p1, p2] = tri_idx[t].map(|i| soup.pos[i]);
        query_aabb(&bvh, pad_aabb(Aabb::from_tri(p0, p1, p2), EPS), &mut hits);
        for &u in &hits {
            let (tt, uu) = (&soup.tris[t], &soup.tris[u]);
            if u > t && (tt.side != uu.side || tt.shell != uu.shell) {
                soup.intersect(t, u);
            }
        }
    }

    // 2. Crossings of the segments inside each triangle, then 3. every point onto every
    // triangle it lies on, so both sides of each seam and edge split at the same vertices.
    let mut points: Vec<u32> = soup
        .segs
        .iter()
        .flatten()
        .flat_map(|s| [s.a, s.b])
        .collect();
    for t in 0..soup.tris.len() {
        points.extend(soup.cross_segments(t));
    }
    points.sort_unstable();
    points.dedup();
    for &p in &points {
        soup.locate(&bvh, p, &mut hits);
    }

    // 4. Split touched triangles without adding vertices.
    let mut pieces: Vec<([u32; 3], usize)> = Vec::with_capacity(soup.tris.len() * 2);
    let mut seams: HashSet<[u32; 2]> = HashSet::new();
    for t in 0..soup.tris.len() {
        match soup.subdivide(t) {
            Some((sub, cut)) => {
                pieces.extend(sub.into_iter().map(|v| (v, t)));
                seams.extend(cut);
            }
            None => pieces.push((soup.tris[t].v, t)),
        }
    }

    // 5. Patches: pieces of one shell joined across non-seam edges share one classification,
    // taken at the widest piece.
    let mut dsu = Dsu::new(pieces.len());
    let mut first_on_edge: HashMap<[u32; 2], usize> = HashMap::new();
    for (i, (v, t)) in pieces.iter().enumerate() {
        for k in 0..3 {
            let e = edge_key(v[k], v[(k + 1) % 3]);
            if seams.contains(&e) {
                continue;
            }
            match first_on_edge.entry(e) {
                Entry::Vacant(slot) => {
                    slot.insert(i);
                }
                Entry::Occupied(slot) => {
                    let j = *slot.get();
                    let (ti, tj) = (&soup.tris[*t], &soup.tris[pieces[j].1]);
                    if ti.side == tj.side && ti.shell == tj.shell {
                        dsu.join(i, j);
                    }
                }
            }
        }
    }
    let mut widest: Vec<Option<(f64, usize)>> = vec![None; pieces.len()];
    for (i, (v, _)) in pieces.iter().enumerate() {
        let [p0, p1, p2] = v.map(|g| soup.pos[g as usize]);
        let perimeter = (p1 - p0).len() + (p2 - p1).len() + (p0 - p2).len();
        let r = (p1 - p0).cross(p2 - p0).len() / perimeter; // inradius
        let root = dsu.find(i);
        if widest[root].is_none_or(|(best, _)| r > best) {
            widest[root] = Some((r, i));
        }
    }

    // 6. Keep each patch per the operation, judged just in front of and behind its surface.
    let keep_patch = |(r, i): (f64, usize)| {
        let (v, t) = pieces[i];
        let tri = &soup.tris[t];
        let c = v
            .iter()
            .fold(V::default(), |acc, &g| acc + soup.pos[g as usize])
            * (1.0 / 3.0);
        let c = c - tri.n * tri.dist(c);
        let delta = (0.1 * r).clamp(4.0 * EPS, 1e-5);
        let (front, back) = (c + tri.n * delta, c - tri.n * delta);
        let (own, other) = match tri.side {
            Side::A => (&solids[0], &solids[1]),
            Side::B => (&solids[1], &solids[0]),
        };
        // Inside another primitive of its own operand, or a same-facing copy of a face of a
        // lower shell of it: either way not part of the operand's surface.
        let buried = shell_count[tri.side as usize] > 1 && own.contains(&soup.pos, front);
        let duplicate = soup.coplanar[t].iter().any(|&u| {
            let ut = &soup.tris[u];
            ut.side == tri.side && ut.shell < tri.shell && ut.n.dot(tri.n) > 0.0 && {
                let f = Frame::of(ut, &soup.pos);
                let q = f.corners(ut, &soup.pos);
                let pc = f.p2(c);
                (0..3).all(|k| orient(q[k], q[(k + 1) % 3], pc) > 0.0)
            }
        });
        if buried || duplicate {
            return false;
        }
        let (outer, inner) = (
            other.contains(&soup.pos, front),
            other.contains(&soup.pos, back),
        );
        match (tri.side, op) {
            (Side::A, BoolOp::Union) => !outer,
            (Side::A, BoolOp::Cut) => !inner,
            (Side::A, BoolOp::Intersect) => inner,
            (Side::B, BoolOp::Union) => !outer && !inner,
            (Side::B, BoolOp::Cut | BoolOp::Intersect) => outer && inner,
        }
    };
    let keep: Vec<bool> = widest.iter().map(|w| w.is_some_and(keep_patch)).collect();

    let mut out_tris = Vec::new();
    let mut out_uvs = Vec::new();
    for i in 0..pieces.len() {
        if !keep[dsu.find(i)] {
            continue;
        }
        let (mut v, t) = pieces[i];
        if soup.tris[t].side == Side::B && op == BoolOp::Cut {
            v.swap(1, 2);
        }
        out_uvs.push(v.map(|g| soup.uv_at(t, g)));
        out_tris.push(v.map(|g| g as usize));
    }
    Ok(finish(&soup.pos, out_tris, out_uvs))
}

/// Boolean subtraction `A \ B` (cuts closed volume `b` out of `a`).
pub fn mesh_cut(a: &RawMesh, b: &RawMesh) -> R<RawMesh> {
    boolean(a, b, BoolOp::Cut)
}

/// Boolean intersection `A ∩ B`.
pub fn mesh_intersect(a: &RawMesh, b: &RawMesh) -> R<RawMesh> {
    boolean(a, b, BoolOp::Intersect)
}

/// True CSG boolean union `A ∪ B` (fast disjoint path when bounds do not overlap; removes internal faces when overlapping).
pub fn mesh_union(a: &RawMesh, b: &RawMesh) -> RawMesh {
    boolean(a, b, BoolOp::Union).unwrap_or_else(|_| merge_raw_meshes(&[a.clone(), b.clone()]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn box_bounds(lo: V, hi: V) -> RawMesh {
        RawMesh {
            pos: vec![
                V(lo.0, lo.1, lo.2),
                V(hi.0, lo.1, lo.2),
                V(hi.0, hi.1, lo.2),
                V(lo.0, hi.1, lo.2),
                V(lo.0, lo.1, hi.2),
                V(hi.0, lo.1, hi.2),
                V(hi.0, hi.1, hi.2),
                V(lo.0, hi.1, hi.2),
            ],
            tris: vec![
                [0, 2, 1],
                [0, 3, 2],
                [4, 5, 6],
                [4, 6, 7],
                [0, 1, 5],
                [0, 5, 4],
                [1, 2, 6],
                [1, 6, 5],
                [2, 3, 7],
                [2, 7, 6],
                [3, 0, 4],
                [3, 4, 7],
            ],
            ..RawMesh::default()
        }
    }

    fn cube(lo: f64, hi: f64) -> RawMesh {
        box_bounds(V(lo, lo, lo), V(hi, hi, hi))
    }

    fn volume(mesh: &RawMesh) -> f64 {
        mesh.tris
            .iter()
            .map(|t| {
                let [a, b, c] = t.map(|i| mesh.pos[i as usize]);
                a.dot(b.cross(c)) / 6.0
            })
            .sum()
    }

    fn welded_edge_anomalies(mesh: &RawMesh) -> (usize, usize) {
        let key = |p: V| {
            [
                (p.0 * 1e7).round() as i64,
                (p.1 * 1e7).round() as i64,
                (p.2 * 1e7).round() as i64,
            ]
        };
        let mut counts: HashMap<([i64; 3], [i64; 3]), usize> = HashMap::new();
        for t in &mesh.tris {
            let p = t.map(|i| key(mesh.pos[i as usize]));
            for k in 0..3 {
                let (a, b) = (p[k], p[(k + 1) % 3]);
                let e = if a <= b { (a, b) } else { (b, a) };
                *counts.entry(e).or_default() += 1;
            }
        }
        let open = counts.values().filter(|&&c| c == 1).count();
        let nm = counts.values().filter(|&&c| c > 2).count();
        (open, nm)
    }

    #[test]
    fn closed_cube_boolean_and_coplanar_corner_cut() {
        let a = cube(0.0, 2.0);
        let inside = cube(0.5, 1.5);
        let corner = cube(0.0, 1.0);
        let far = cube(3.0, 4.0);
        assert!((volume(&mesh_cut(&a, &inside).unwrap()) - 7.0).abs() < 1e-5);
        assert!((volume(&mesh_intersect(&a, &inside).unwrap()) - 1.0).abs() < 1e-5);
        assert!((volume(&mesh_cut(&a, &corner).unwrap()) - 7.0).abs() < 1e-5);
        assert!((volume(&mesh_intersect(&a, &corner).unwrap()) - 1.0).abs() < 1e-5);
        assert!(mesh_cut(&a, &a).unwrap().is_empty());
        assert!((volume(&mesh_intersect(&a, &a).unwrap()) - 8.0).abs() < 1e-5);
        assert!(mesh_intersect(&a, &far).unwrap().is_empty());
        assert!((volume(&mesh_cut(&a, &far).unwrap()) - 8.0).abs() < 1e-5);
        for m in [
            mesh_cut(&a, &corner).unwrap(),
            mesh_intersect(&a, &corner).unwrap(),
            mesh_cut(&a, &inside).unwrap(),
        ] {
            assert_eq!(welded_edge_anomalies(&m), (0, 0));
        }
    }

    #[test]
    fn overlapping_compound_cutter_leaves_zero_open_edges() {
        let base = cube(0.0, 2.0);
        let bar_x = box_bounds(V(0.4, 0.8, -0.2), V(1.6, 1.2, 1.0));
        let bar_y = box_bounds(V(0.8, 0.4, -0.2), V(1.2, 1.6, 1.0));
        let cross_cutter = merge_raw_meshes(&[bar_x, bar_y]);
        let cut = mesh_cut(&base, &cross_cutter).unwrap();
        // Cutout inside [0..2]^3 is (1.2*0.4 + 0.4*1.2 - 0.4*0.4) * 1.0 = 0.80 -> remaining 7.20
        assert!(
            (volume(&cut) - 7.20).abs() < 1e-4,
            "unexpected volume: {}",
            volume(&cut)
        );
        let (open, nm) = welded_edge_anomalies(&cut);
        assert_eq!((open, nm), (0, 0), "expected watertight manifold cut");
    }

    #[test]
    fn groove_through_three_faces_stays_watertight() {
        // Bar pokes out through the front and both sides: T-junctions on far edges used to leak.
        let base = box_bounds(V(-0.03, 0.015, -0.03), V(0.03, 0.065, 0.03));
        let bar = box_bounds(V(-0.04, 0.038, 0.015), V(0.04, 0.042, 0.035));
        let cut = mesh_cut(&base, &bar).unwrap();
        assert!((volume(&cut) - (0.06 * 0.05 * 0.06 - 0.06 * 0.004 * 0.015)).abs() < 1e-9);
        assert_eq!(welded_edge_anomalies(&cut), (0, 0));
    }

    #[test]
    fn overlapping_compound_operands_union_into_one_closed_shell() {
        // Two overlapping boxes merged without CSG, minus a cutter crossing their seam.
        let a = merge_raw_meshes(&[
            box_bounds(V(0.0, 0.0, 0.0), V(2.0, 1.0, 1.0)),
            box_bounds(V(1.0, -0.5, -0.5), V(1.5, 1.5, 1.5)),
        ]);
        let cutter = box_bounds(V(0.5, 0.25, 0.75), V(1.75, 0.75, 2.0));
        let cut = mesh_cut(&a, &cutter).unwrap();
        // Union: 2*1*1 + 0.5*2*2 - 0.5*1*1 = 3.5. Cutter inside it: x 0.5..1.0 (z 0.75..1.0)
        // -> 0.5*0.5*0.25, plus x 1.0..1.5 (z 0.75..1.5) -> 0.5*0.5*0.75, plus x 1.5..1.75 (z 0.75..1.0).
        let removed = 0.5 * 0.5 * 0.25 + 0.5 * 0.5 * 0.75 + 0.25 * 0.5 * 0.25;
        assert!(
            (volume(&cut) - (3.5 - removed)).abs() < 1e-9,
            "volume {}",
            volume(&cut)
        );
        assert_eq!(welded_edge_anomalies(&cut), (0, 0));
    }
}
