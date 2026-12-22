use crate::{
    body::Body,
    json::J,
    math::V,
    model::{Mesh, Model, World},
    surface::closest_offset,
};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

#[derive(Clone, Copy, Debug)]
pub struct Aabb {
    pub lo: [f64; 3],
    pub hi: [f64; 3],
}

impl Aabb {
    pub fn empty() -> Self {
        Self {
            lo: [f64::INFINITY; 3],
            hi: [f64::NEG_INFINITY; 3],
        }
    }

    pub fn from_tri(a: V, b: V, c: V) -> Self {
        let aa = a.a();
        let ba = b.a();
        let ca = c.a();
        Self {
            lo: [
                aa[0].min(ba[0]).min(ca[0]),
                aa[1].min(ba[1]).min(ca[1]),
                aa[2].min(ba[2]).min(ca[2]),
            ],
            hi: [
                aa[0].max(ba[0]).max(ca[0]),
                aa[1].max(ba[1]).max(ca[1]),
                aa[2].max(ba[2]).max(ca[2]),
            ],
        }
    }

    #[inline]
    pub fn union(self, other: Self) -> Self {
        Self {
            lo: [
                self.lo[0].min(other.lo[0]),
                self.lo[1].min(other.lo[1]),
                self.lo[2].min(other.lo[2]),
            ],
            hi: [
                self.hi[0].max(other.hi[0]),
                self.hi[1].max(other.hi[1]),
                self.hi[2].max(other.hi[2]),
            ],
        }
    }

    #[inline]
    pub fn overlaps(self, other: Self) -> bool {
        self.lo[0] <= other.hi[0]
            && self.hi[0] >= other.lo[0]
            && self.lo[1] <= other.hi[1]
            && self.hi[1] >= other.lo[1]
            && self.lo[2] <= other.hi[2]
            && self.hi[2] >= other.lo[2]
    }

    #[inline]
    pub fn contains_point(self, p: V, pad: f64) -> bool {
        p.0 >= self.lo[0] - pad
            && p.0 <= self.hi[0] + pad
            && p.1 >= self.lo[1] - pad
            && p.1 <= self.hi[1] + pad
            && p.2 >= self.lo[2] - pad
            && p.2 <= self.hi[2] + pad
    }

    #[inline]
    pub fn dist2_point(self, p: V) -> f64 {
        let a = p.a();
        let dx = (self.lo[0] - a[0]).max(a[0] - self.hi[0]).max(0.0);
        let dy = (self.lo[1] - a[1]).max(a[1] - self.hi[1]).max(0.0);
        let dz = (self.lo[2] - a[2]).max(a[2] - self.hi[2]).max(0.0);
        dx * dx + dy * dy + dz * dz
    }

    #[inline]
    pub fn ray_hit(self, orig: [f64; 3], inv_dir: [f64; 3]) -> bool {
        let mut tmin = 0.0f64;
        let mut tmax = f64::INFINITY;
        for k in 0..3 {
            // An axis-parallel ray on a slab boundary would multiply zero by infinity.
            if inv_dir[k].is_infinite() {
                if orig[k] < self.lo[k] || orig[k] > self.hi[k] {
                    return false;
                }
                continue;
            }
            let t0 = (self.lo[k] - orig[k]) * inv_dir[k];
            let t1 = (self.hi[k] - orig[k]) * inv_dir[k];
            let (lo, hi) = if t0 <= t1 { (t0, t1) } else { (t1, t0) };
            tmin = tmin.max(lo);
            tmax = tmax.min(hi);
        }
        tmin <= tmax
    }

    pub fn diag(self) -> f64 {
        let dx = (self.hi[0] - self.lo[0]).max(0.0);
        let dy = (self.hi[1] - self.lo[1]).max(0.0);
        let dz = (self.hi[2] - self.lo[2]).max(0.0);
        (dx * dx + dy * dy + dz * dz).sqrt()
    }
}

#[derive(Clone, Copy, Debug)]
pub struct BvhNode {
    pub bb: Aabb,
    pub left: u32,
    pub right: u32,
    pub start: u32,
    pub count: u32,
}

#[derive(Clone, Debug)]
pub struct FlatBvh {
    pub nodes: Vec<BvhNode>,
    pub tri_order: Vec<u32>,
}

const BVH_LEAF_MAX: usize = 4;

impl FlatBvh {
    pub fn build(verts: &[V], tris: &[[usize; 3]]) -> Self {
        let all: Vec<u32> = (0..tris.len() as u32).collect();
        Self::build_subset(verts, tris, &all)
    }

    pub fn build_subset(verts: &[V], tris: &[[usize; 3]], subset: &[u32]) -> Self {
        if subset.is_empty() {
            return Self {
                nodes: Vec::new(),
                tri_order: Vec::new(),
            };
        }
        let mut tri_order = subset.to_vec();
        let mut nodes = Vec::with_capacity(tri_order.len().max(1) * 2);
        Self::build_node(verts, tris, &mut tri_order, 0, subset.len(), &mut nodes);
        Self { nodes, tri_order }
    }

    fn build_node(
        verts: &[V],
        tris: &[[usize; 3]],
        tri_order: &mut [u32],
        start: usize,
        end: usize,
        nodes: &mut Vec<BvhNode>,
    ) -> u32 {
        let count = end - start;
        let mut bb = Aabb::empty();
        for &ti in &tri_order[start..end] {
            let [i0, i1, i2] = tris[ti as usize];
            bb = bb.union(Aabb::from_tri(verts[i0], verts[i1], verts[i2]));
        }
        let idx = nodes.len() as u32;
        if count <= BVH_LEAF_MAX {
            nodes.push(BvhNode {
                bb,
                left: 0,
                right: 0,
                start: start as u32,
                count: count as u32,
            });
            return idx;
        }
        let mut axis = 0usize;
        let mut best_span = bb.hi[0] - bb.lo[0];
        for k in 1..3 {
            let sp = bb.hi[k] - bb.lo[k];
            if sp > best_span {
                best_span = sp;
                axis = k;
            }
        }
        let mid = start + count / 2;
        tri_order[start..end].select_nth_unstable_by(mid - start, |&ta, &tb| {
            let ca = {
                let [a, b, c] = tris[ta as usize];
                (verts[a] + verts[b] + verts[c]).a()[axis]
            };
            let cb = {
                let [a, b, c] = tris[tb as usize];
                (verts[a] + verts[b] + verts[c]).a()[axis]
            };
            ca.total_cmp(&cb)
        });
        nodes.push(BvhNode {
            bb,
            left: 0,
            right: 0,
            start: 0,
            count: 0,
        });
        let left = Self::build_node(verts, tris, tri_order, start, mid, nodes);
        let right = Self::build_node(verts, tris, tri_order, mid, end, nodes);
        nodes[idx as usize].left = left;
        nodes[idx as usize].right = right;
        idx
    }

    pub fn refit(&mut self, verts: &[V], tris: &[[usize; 3]]) {
        for i in (0..self.nodes.len()).rev() {
            let node = self.nodes[i];
            if node.count > 0 {
                let s = node.start as usize;
                let e = s + node.count as usize;
                let mut bb = Aabb::empty();
                for &ti in &self.tri_order[s..e] {
                    let [i0, i1, i2] = tris[ti as usize];
                    bb = bb.union(Aabb::from_tri(verts[i0], verts[i1], verts[i2]));
                }
                self.nodes[i].bb = bb;
            } else {
                let lbb = self.nodes[node.left as usize].bb;
                let rbb = self.nodes[node.right as usize].bb;
                self.nodes[i].bb = lbb.union(rbb);
            }
        }
    }

    /// Boxes that hold every pose between `a` and `b`.
    pub fn refit_swept(&mut self, a: &[V], b: &[V], tris: &[[usize; 3]]) {
        self.refit(a, tris);
        let first: Vec<Aabb> = self.nodes.iter().map(|n| n.bb).collect();
        self.refit(b, tris);
        for (n, bb) in self.nodes.iter_mut().zip(first) {
            n.bb = n.bb.union(bb);
        }
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    #[inline]
    pub fn root_bb(&self) -> Aabb {
        self.nodes.first().map_or_else(Aabb::empty, |n| n.bb)
    }

    pub fn query_bvh_pairs(
        &self,
        other: &FlatBvh,
        stack: &mut Vec<(u32, u32)>,
        out: &mut Vec<(u32, u32)>,
    ) {
        out.clear();
        if self.nodes.is_empty() || other.nodes.is_empty() {
            return;
        }
        if !self.nodes[0].bb.overlaps(other.nodes[0].bb) {
            return;
        }
        stack.clear();
        stack.push((0, 0));
        while let Some((ia, ib)) = stack.pop() {
            let na = self.nodes[ia as usize];
            let nb = other.nodes[ib as usize];
            if !na.bb.overlaps(nb.bb) {
                continue;
            }
            match (na.count > 0, nb.count > 0) {
                (true, true) => {
                    let sa = na.start as usize;
                    let ea = sa + na.count as usize;
                    let sb = nb.start as usize;
                    let eb = sb + nb.count as usize;
                    for &ta in &self.tri_order[sa..ea] {
                        for &tb in &other.tri_order[sb..eb] {
                            out.push((ta, tb));
                        }
                    }
                }
                (true, false) => {
                    stack.push((ia, nb.left));
                    stack.push((ia, nb.right));
                }
                (false, true) => {
                    stack.push((na.left, ib));
                    stack.push((na.right, ib));
                }
                (false, false) => {
                    if na.bb.diag() >= nb.bb.diag() {
                        stack.push((na.left, ib));
                        stack.push((na.right, ib));
                    } else {
                        stack.push((ia, nb.left));
                        stack.push((ia, nb.right));
                    }
                }
            }
        }
    }

    /// Visits every triangle index whose BVH leaf overlaps `qbb`.
    pub fn visit_overlaps(&self, qbb: Aabb, mut visit: impl FnMut(u32)) {
        if self.nodes.is_empty() {
            return;
        }
        let mut stack = [0u32; 128];
        let mut sp = 1usize;
        stack[0] = 0;
        let mut heap_stack: Vec<u32> = Vec::new();
        while sp > 0 || !heap_stack.is_empty() {
            let ni = if sp > 0 {
                sp -= 1;
                stack[sp]
            } else {
                heap_stack.pop().unwrap()
            };
            let n = self.nodes[ni as usize];
            if !n.bb.overlaps(qbb) {
                continue;
            }
            if n.count > 0 {
                let s = n.start as usize;
                let e = s + n.count as usize;
                for &ti in &self.tri_order[s..e] {
                    visit(ti);
                }
            } else {
                for ch in [n.left, n.right] {
                    if sp < stack.len() {
                        stack[sp] = ch;
                        sp += 1;
                    } else {
                        heap_stack.push(ch);
                    }
                }
            }
        }
    }

    /// Returns `(dist, closest_pt, unit_face_normal)` to the mesh surface.
    pub fn nearest_surface(&self, p: V, verts: &[V], tris: &[[usize; 3]]) -> (f64, V, V) {
        let (dist, closest, unit_n, _) = self.nearest_surface_tri(p, verts, tris);
        (dist, closest, unit_n)
    }

    fn nearest_surface_tri(&self, p: V, verts: &[V], tris: &[[usize; 3]]) -> (f64, V, V, usize) {
        if self.nodes.is_empty() {
            return (f64::INFINITY, p, V::Y, 0);
        }
        let (best_off, best_tri) = self
            .nearest_within(p, verts, tris, f64::INFINITY, None)
            .unwrap_or((V(f64::INFINITY, 0.0, 0.0), 0));
        let [i0, i1, i2] = tris[best_tri as usize];
        let n_raw = (verts[i1] - verts[i0]).cross(verts[i2] - verts[i0]);
        let unit_n = if n_raw.dot(n_raw) > 1e-22 {
            n_raw.unit()
        } else {
            V::Y
        };
        (best_off.len(), p + best_off, unit_n, best_tri as usize)
    }

    /// Offset from `p` to the closest surface point nearer than `limit`, and its triangle.
    /// `hint` is a triangle likely to be close (the last answer): it only makes the search shorter.
    pub fn nearest_within(
        &self,
        p: V,
        verts: &[V],
        tris: &[[usize; 3]],
        limit: f64,
        hint: Option<u32>,
    ) -> Option<(V, u32)> {
        if self.nodes.is_empty() {
            return None;
        }
        let mut best_d2 = limit * limit;
        let mut best: Option<(V, u32)> = None;
        if let Some(t) = hint {
            let off = closest_offset(p, tris[t as usize].map(|i| verts[i]));
            if off.dot(off) < best_d2 {
                best_d2 = off.dot(off);
                best = Some((off, t));
            }
        }
        let mut stack = [0u32; 128];
        let mut sp = 1usize;
        stack[0] = 0;
        let mut heap_stack: Vec<u32> = Vec::new();
        while sp > 0 || !heap_stack.is_empty() {
            let ni = if sp > 0 {
                sp -= 1;
                stack[sp]
            } else {
                heap_stack.pop().unwrap()
            };
            let n = self.nodes[ni as usize];
            if n.bb.dist2_point(p) >= best_d2 {
                continue;
            }
            if n.count > 0 {
                let s = n.start as usize;
                let e = s + n.count as usize;
                for &ti in &self.tri_order[s..e] {
                    let [i0, i1, i2] = tris[ti as usize];
                    let off = closest_offset(p, [verts[i0], verts[i1], verts[i2]]);
                    let d2 = off.dot(off);
                    if d2 < best_d2 {
                        best_d2 = d2;
                        best = Some((off, ti));
                    }
                }
            } else {
                let dl = self.nodes[n.left as usize].bb.dist2_point(p);
                let dr = self.nodes[n.right as usize].bb.dist2_point(p);
                let (near, far, far_d) = if dl <= dr {
                    (n.left, n.right, dr)
                } else {
                    (n.right, n.left, dl)
                };
                if far_d < best_d2 {
                    if sp < stack.len() {
                        stack[sp] = far;
                        sp += 1;
                    } else {
                        heap_stack.push(far);
                    }
                }
                if sp < stack.len() {
                    stack[sp] = near;
                    sp += 1;
                } else {
                    heap_stack.push(near);
                }
            }
        }
        best
    }

    /// Point-in-mesh by 3-axis ray parity majority vote: one ray grazing an edge/vertex is outvoted.
    pub fn contains_point(&self, p: V, verts: &[V], tris: &[[usize; 3]]) -> bool {
        if self.nodes.is_empty() || !self.nodes[0].bb.contains_point(p, 1e-9) {
            return false;
        }
        // Near-axis rays with distinct irrational jitter so centred points miss shared face diagonals.
        [
            V(1.0, 0.013_731_9, 0.007_129_3),
            V(0.009_317_7, 1.0, 0.015_101_1),
            V(0.011_923_3, 0.006_719_9, 1.0),
        ]
        .into_iter()
        .filter(|&dir| self.ray_crossings(p, dir, verts, tris).len() % 2 == 1)
        .count()
            >= 2
    }

    /// Sorted, de-duplicated ray parameters `t` (> 0) where `p + t * dir` crosses the surface.
    fn ray_crossings(&self, p: V, dir: V, verts: &[V], tris: &[[usize; 3]]) -> Vec<f64> {
        let mut crossings = Vec::with_capacity(16);
        self.visit_ray(p, dir, verts, tris, |t, _| crossings.push(t));
        crossings.sort_by(f64::total_cmp);
        crossings.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
        crossings
    }

    pub(crate) fn first_hit(
        &self,
        p: V,
        dir: V,
        verts: &[V],
        tris: &[[usize; 3]],
    ) -> Option<(V, V)> {
        let mut best = f64::INFINITY;
        let mut hit = None;
        self.visit_ray(p, dir, verts, tris, |t, i| {
            if t < best {
                let [a, b, c] = tris[i].map(|j| verts[j]);
                let n = (b - a).cross(c - a).unit();
                hit = Some((p + dir * t, if dir.dot(n) > 0.0 { -n } else { n }));
                best = t;
            }
        });
        hit
    }

    fn visit_ray(
        &self,
        p: V,
        dir: V,
        verts: &[V],
        tris: &[[usize; 3]],
        mut visit: impl FnMut(f64, usize),
    ) {
        if self.is_empty() {
            return;
        }
        let orig = p.a();
        let inv_dir = [1.0 / dir.0, 1.0 / dir.1, 1.0 / dir.2];
        let mut stack = [0u32; 128];
        let mut sp = 1usize;
        stack[0] = 0;
        let mut heap_stack: Vec<u32> = Vec::new();
        while sp > 0 || !heap_stack.is_empty() {
            let ni = if sp > 0 {
                sp -= 1;
                stack[sp]
            } else {
                heap_stack.pop().unwrap()
            };
            let n = self.nodes[ni as usize];
            if !n.bb.ray_hit(orig, inv_dir) {
                continue;
            }
            if n.count > 0 {
                let s = n.start as usize;
                let e = s + n.count as usize;
                for &ti in &self.tri_order[s..e] {
                    let [i0, i1, i2] = tris[ti as usize];
                    let (a, b, c) = (verts[i0], verts[i1], verts[i2]);
                    let e1 = b - a;
                    let e2 = c - a;
                    let h = dir.cross(e2);
                    let det = e1.dot(h);
                    if det.abs() < 1e-14 {
                        continue;
                    }
                    let inv_det = 1.0 / det;
                    let sv = p - a;
                    let u = sv.dot(h) * inv_det;
                    if !(0.0..=1.0).contains(&u) {
                        continue;
                    }
                    let q = sv.cross(e1);
                    let v = dir.dot(q) * inv_det;
                    if v < 0.0 || u + v > 1.0 {
                        continue;
                    }
                    let t = e2.dot(q) * inv_det;
                    if t > 1e-10 {
                        visit(t, ti as usize);
                    }
                }
            } else {
                for ch in [n.left, n.right] {
                    if sp < stack.len() {
                        stack[sp] = ch;
                        sp += 1;
                    } else {
                        heap_stack.push(ch);
                    }
                }
            }
        }
    }

    fn is_on_open_boundary(
        &self,
        closest: V,
        best_tri: usize,
        verts: &[V],
        tris: &[[usize; 3]],
    ) -> bool {
        let qkey = |v: V| -> [i64; 3] {
            [
                (v.0 * 1e5).round() as i64,
                (v.1 * 1e5).round() as i64,
                (v.2 * 1e5).round() as i64,
            ]
        };
        let ekey = |a: [i64; 3], b: [i64; 3]| -> ([i64; 3], [i64; 3]) {
            if a <= b { (a, b) } else { (b, a) }
        };
        let [i0, i1, i2] = tris[best_tri];
        let v_tri = [verts[i0], verts[i1], verts[i2]];
        let k_tri = [qkey(v_tri[0]), qkey(v_tri[1]), qkey(v_tri[2])];
        let mut near_edges: Vec<([i64; 3], [i64; 3])> = Vec::with_capacity(3);
        for &(u, v) in &[(0usize, 1usize), (1, 2), (2, 0)] {
            if k_tri[u] != k_tri[v] && dist_point_to_seg(closest, v_tri[u], v_tri[v]) < 1e-5 {
                let ek = ekey(k_tri[u], k_tri[v]);
                if !near_edges.contains(&ek) {
                    near_edges.push(ek);
                }
            }
        }
        if near_edges.is_empty() {
            return false;
        }
        let pad = 1e-4;
        let ca = closest.a();
        let qbb = Aabb {
            lo: [ca[0] - pad, ca[1] - pad, ca[2] - pad],
            hi: [ca[0] + pad, ca[1] + pad, ca[2] + pad],
        };
        let mut counts = [0usize; 3];
        self.visit_overlaps(qbb, |ti| {
            let [a, b, c] = tris[ti as usize];
            let ks = [qkey(verts[a]), qkey(verts[b]), qkey(verts[c])];
            for &(u, v) in &[(0usize, 1usize), (1, 2), (2, 0)] {
                if ks[u] == ks[v] {
                    continue;
                }
                let ek = ekey(ks[u], ks[v]);
                for (idx, ne) in near_edges.iter().enumerate() {
                    if *ne == ek {
                        counts[idx] += 1;
                    }
                }
            }
        });
        counts[..near_edges.len()].contains(&1)
    }

    pub fn signed_distance(
        &self,
        p: V,
        verts: &[V],
        tris: &[[usize; 3]],
        is_closed: bool,
        normal_sign: f64,
    ) -> (f64, V) {
        let (dist, closest, face_n, best_tri) = self.nearest_surface_tri(p, verts, tris);
        if !dist.is_finite() {
            return (f64::INFINITY, p);
        }
        let out_n = face_n * normal_sign;
        let inside = if is_closed {
            self.contains_point(p, verts, tris)
        } else {
            let delta = p - closest;
            let nd = delta.dot(out_n);
            if self.root_bb().contains_point(p, 0.05) && nd < -1e-6 {
                let tang = delta - out_n * nd;
                let clamped = tang.dot(tang) > 1e-12;
                !(clamped && self.is_on_open_boundary(closest, best_tri, verts, tris))
            } else {
                false
            }
        };
        (if inside { -dist } else { dist }, closest)
    }
}

#[inline]
fn dist_point_to_seg(p: V, a: V, b: V) -> f64 {
    let ab = b - a;
    let ab2 = ab.dot(ab);
    let t = if ab2 > 1e-25 {
        ((p - a).dot(ab) / ab2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p - (a + ab * t)).len()
}

/// Exact Möller triangle-triangle intersection test returning midpoint of intersection segment.
pub fn tri_tri_intersect(a0: V, a1: V, a2: V, b0: V, b1: V, b2: V) -> Option<V> {
    let nb = (b1 - b0).cross(b2 - b0);
    let nb_len = nb.len();
    if nb_len < 1e-12 {
        return None;
    }
    let eps_b = 1e-10 * nb_len;
    let mut da = [nb.dot(a0 - b0), nb.dot(a1 - b0), nb.dot(a2 - b0)];
    for d in &mut da {
        if d.abs() < eps_b {
            *d = 0.0;
        }
    }
    if (da[0] > 0.0 && da[1] > 0.0 && da[2] > 0.0) || (da[0] < 0.0 && da[1] < 0.0 && da[2] < 0.0) {
        return None;
    }

    let na = (a1 - a0).cross(a2 - a0);
    let na_len = na.len();
    if na_len < 1e-12 {
        return None;
    }
    let eps_a = 1e-10 * na_len;
    let mut db = [na.dot(b0 - a0), na.dot(b1 - a0), na.dot(b2 - a0)];
    for d in &mut db {
        if d.abs() < eps_a {
            *d = 0.0;
        }
    }
    if (db[0] > 0.0 && db[1] > 0.0 && db[2] > 0.0) || (db[0] < 0.0 && db[1] < 0.0 && db[2] < 0.0) {
        return None;
    }

    let dir_raw = na.cross(nb);
    let dir_len = dir_raw.len();
    if dir_len < 1e-11 * na_len * nb_len {
        // Coplanar / tangent triangles: grazing contact only, not interior crossing unless edges cross inside
        return coplanar_tri_overlap(a0, a1, a2, b0, b1, b2, na);
    }
    let dir = dir_raw * (1.0 / dir_len);

    let (ta0, ta1, qa0, qa1) = edge_plane_interval([a0, a1, a2], da, dir)?;
    let (tb0, tb1, _, _) = edge_plane_interval([b0, b1, b2], db, dir)?;

    let lo = ta0.max(tb0);
    let hi = ta1.min(tb1);
    if hi <= lo + 1e-7 {
        return None;
    }
    let t_mid = 0.5 * (lo + hi);
    let span = (ta1 - ta0).abs();
    let u = if span > 1e-12 {
        ((t_mid - ta0) / (ta1 - ta0)).clamp(0.0, 1.0)
    } else {
        0.5
    };
    Some(qa0.lerp(qa1, u))
}

fn edge_plane_interval(v: [V; 3], d: [f64; 3], dir: V) -> Option<(f64, f64, V, V)> {
    let mut pts = Vec::with_capacity(3);
    for &(i, j) in &[(0usize, 1usize), (1, 2), (2, 0)] {
        if d[i] == 0.0 && d[j] == 0.0 {
            pts.push(v[i]);
            pts.push(v[j]);
        } else if d[i] == 0.0 {
            pts.push(v[i]);
        } else if (d[i] > 0.0) != (d[j] > 0.0) && d[j] != 0.0 {
            let t = d[i] / (d[i] - d[j]);
            pts.push(v[i].lerp(v[j], t));
        }
    }
    if pts.len() < 2 {
        return None;
    }
    let mut min_t = f64::INFINITY;
    let mut max_t = f64::NEG_INFINITY;
    let mut p_min = pts[0];
    let mut p_max = pts[0];
    for p in pts {
        let t = p.dot(dir);
        if t < min_t {
            min_t = t;
            p_min = p;
        }
        if t > max_t {
            max_t = t;
            p_max = p;
        }
    }
    Some((min_t, max_t, p_min, p_max))
}

fn coplanar_tri_overlap(a0: V, a1: V, a2: V, b0: V, b1: V, b2: V, n: V) -> Option<V> {
    let u = ((a1 - a0).unit()).perp().cross(n.unit()).unit();
    let v = n.unit().cross(u).unit();
    let proj = |p: V| (p.dot(u), p.dot(v));
    let pa = [proj(a0), proj(a1), proj(a2)];
    let pb = [proj(b0), proj(b1), proj(b2)];
    let seg_cross = |p: (f64, f64), q: (f64, f64), r: (f64, f64), s: (f64, f64)| -> Option<f64> {
        let rx = q.0 - p.0;
        let ry = q.1 - p.1;
        let sx = s.0 - r.0;
        let sy = s.1 - r.1;
        let denom = rx * sy - ry * sx;
        if denom.abs() < 1e-12 {
            return None;
        }
        let dx = r.0 - p.0;
        let dy = r.1 - p.1;
        let t = (dx * sy - dy * sx) / denom;
        let w = (dx * ry - dy * rx) / denom;
        if t > 1e-5 && t < 1.0 - 1e-5 && w > 1e-5 && w < 1.0 - 1e-5 {
            Some(t)
        } else {
            None
        }
    };
    let va3 = [a0, a1, a2];
    for &(i, j) in &[(0, 1), (1, 2), (2, 0)] {
        for &(k, l) in &[(0, 1), (1, 2), (2, 0)] {
            if let Some(t) = seg_cross(pa[i], pa[j], pb[k], pb[l]) {
                return Some(va3[i].lerp(va3[j], t));
            }
        }
    }
    None
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PartGroup {
    Head,
    Torso,
    LeftUpperArm,
    LeftForeArm,
    LeftHand,
    RightUpperArm,
    RightForeArm,
    RightHand,
    LeftThigh,
    LeftShin,
    LeftFoot,
    RightThigh,
    RightShin,
    RightFoot,
    Other(usize),
}

impl PartGroup {
    pub fn label(self) -> &'static str {
        match self {
            Self::Head => "Head",
            Self::Torso => "Torso",
            Self::LeftUpperArm => "LeftUpperArm",
            Self::LeftForeArm => "LeftForeArm",
            Self::LeftHand => "LeftHand",
            Self::RightUpperArm => "RightUpperArm",
            Self::RightForeArm => "RightForeArm",
            Self::RightHand => "RightHand",
            Self::LeftThigh => "LeftThigh",
            Self::LeftShin => "LeftShin",
            Self::LeftFoot => "LeftFoot",
            Self::RightThigh => "RightThigh",
            Self::RightShin => "RightShin",
            Self::RightFoot => "RightFoot",
            Self::Other(_) => "Part",
        }
    }
}

#[derive(Clone, Debug)]
pub struct PartPartition {
    pub group: PartGroup,
    pub name: String,
    pub rest_bvh: FlatBvh,
}

#[derive(Clone, Debug)]
pub struct MeshAsset {
    pub name: String,
    pub is_skinned: bool,
    pub is_prop: bool,
    pub is_closed: bool,
    pub normal_sign: f64,
    pub vert_adj: Vec<Vec<u32>>,
    pub tri_neighbors: Vec<Vec<u32>>,
    pub rest_verts: Vec<V>,
    pub rest_bvh: FlatBvh,
    pub parts: Vec<PartPartition>,
    pub adjacent_part_pairs: HashSet<(usize, usize)>,
}

#[derive(Clone, Debug)]
pub enum PairKind {
    MeshPair {
        a: usize,
        b: usize,
        same_actor: bool,
    },
    SelfPartPair {
        mesh: usize,
        pa: usize,
        pb: usize,
    },
}

#[derive(Clone, Debug)]
pub struct ActiveCheckPair {
    pub kind: PairKind,
    pub label: String,
    pub baseline_tri_pairs: HashSet<(u32, u32)>,
    pub baseline_vert_depth: HashMap<(u8, u32), f64>,
    /// Inclusive frame spans where a directorial override allows this pair to interpenetrate.
    pub allowed_frames: Vec<[usize; 2]>,
}

impl ActiveCheckPair {
    pub fn allowed_at(&self, f: usize) -> bool {
        self.allowed_frames.iter().any(|r| r[0] <= f && f <= r[1])
    }
}

/// Directorial whitelist entry: `["A","B"]` (whole clip) or `{"pair":["A","B"],"frames":[s,e]}`.
#[derive(Clone, Debug)]
pub struct PairRule {
    pub a: String,
    pub b: String,
    pub frames: Option<[usize; 2]>,
}

impl PairRule {
    fn parse_list(v: &J) -> Vec<Self> {
        let Ok(items) = v.items() else {
            return Vec::new();
        };
        items
            .iter()
            .filter_map(|item| {
                let (names, frames) = match item {
                    J::Obj(_) => (&item["pair"], item["frames"].numbers::<2>().ok()),
                    _ => (item, None),
                };
                let pair = names.items().ok()?;
                let (Ok(a), Ok(b)) = (pair.first()?.s(), pair.get(1)?.s()) else {
                    return None;
                };
                Some(Self {
                    a: a.to_string(),
                    b: b.to_string(),
                    // Schema guarantees non-negative ints; a reversed span is read as written backwards.
                    frames: frames.map(|[s, e]| [s.min(e) as usize, s.max(e) as usize]),
                })
            })
            .collect()
    }

    /// `None` = allowed for the whole clip (skip the pair); `Some(spans)` = allowed only inside `spans`.
    fn allowed_spans(rules: &[Self], a: &str, b: &str) -> Option<Vec<[usize; 2]>> {
        rules
            .iter()
            .filter(|r| pair_matches_pattern(a, b, &r.a, &r.b))
            .map(|r| r.frames)
            .collect()
    }
}

#[derive(Clone, Debug)]
pub struct MeshCollisionConfig {
    pub enabled: bool,
    pub min_depth_cm: f64,
    pub unit_scale_to_cm: f64,
    pub baseline_frame: Option<usize>,
    pub self_collision: bool,
    pub mesh_pairs: Vec<(String, String)>,
    pub exclude_pairs: Vec<PairRule>,
    pub allow_self_penetration: Vec<PairRule>,
}

impl MeshCollisionConfig {
    pub fn from_job(j: &J, unit_scale_to_cm: f64) -> Self {
        let mp = &j["mesh_penetration"];
        let mut cfg = Self {
            enabled: *mp != J::Bool(false),
            min_depth_cm: 0.3,
            unit_scale_to_cm,
            baseline_frame: None,
            self_collision: *mp != J::Bool(false),
            mesh_pairs: Vec::new(),
            exclude_pairs: Vec::new(),
            allow_self_penetration: Vec::new(),
        };
        if let J::Obj(_) = mp {
            if let Ok(v) = mp["enabled"].flag() {
                cfg.enabled = v;
            }
            if let Ok(v) = mp["min_depth_cm"].f() {
                cfg.min_depth_cm = v.max(0.01);
            }
            if let Ok(v) = mp["baseline_frame"].u() {
                cfg.baseline_frame = Some(v);
            }
            if let Ok(v) = mp["self_collision"].flag() {
                cfg.self_collision = v;
            }
            if let Ok(items) = mp["mesh_pairs"].items() {
                for item in items {
                    if let Ok(pair) = item.items()
                        && pair.len() == 2
                        && let (Ok(a), Ok(b)) = (pair[0].s(), pair[1].s())
                    {
                        cfg.mesh_pairs.push((a.to_string(), b.to_string()));
                    }
                }
            }
            cfg.exclude_pairs = PairRule::parse_list(&mp["exclude_pairs"]);
            cfg.allow_self_penetration = PairRule::parse_list(&mp["allow_self_penetration"]);
        }
        cfg
    }
}

pub struct MeshCollisionAsset {
    pub meshes: Vec<MeshAsset>,
    pub pairs: Vec<ActiveCheckPair>,
}

#[derive(Clone, Copy, Debug)]
pub struct PairHit {
    pub depth_cm: f64,
    pub focus_pos: [f64; 3],
    /// Translation (cm) that moves the penetrating side (`mover_side`: 0 = A, 1 = B) back outside its partner.
    pub escape_cm: [f64; 3],
    pub mover_side: u8,
}

#[derive(Clone, Debug)]
pub struct PairAggregate {
    pub label: String,
    pub mover: String,
    pub frames: Vec<usize>,
    pub max_depth_cm: f64,
    pub peak_frame: usize,
    pub focus_pos: [f64; 3],
    pub escape_cm: [f64; 3],
    /// deepest vertex overlap of the pair in the baseline pose (model units), subtracted per vertex
    /// before max_depth_cm; 0 for pairs of different actors or props
    pub rest_depth: f64,
}

impl PairAggregate {
    pub fn new(asset: &MeshCollisionAsset, pair: &ActiveCheckPair, f: usize, hit: PairHit) -> Self {
        let side = |s: u8| match pair.kind {
            PairKind::MeshPair { a, b, .. } => {
                asset.meshes[if s == 0 { a } else { b }].name.clone()
            }
            PairKind::SelfPartPair { mesh, pa, pb } => asset.meshes[mesh].parts
                [if s == 0 { pa } else { pb }]
            .name
            .clone(),
        };
        Self {
            label: pair.label.clone(),
            mover: side(hit.mover_side),
            frames: vec![f],
            max_depth_cm: hit.depth_cm,
            peak_frame: f,
            focus_pos: hit.focus_pos,
            escape_cm: hit.escape_cm,
            rest_depth: pair
                .baseline_vert_depth
                .values()
                .fold(0.0, |a, &d| a.max(d)),
        }
    }
}

/// How far behind a zero-thickness open shell (mask, cape) a vertex may sit and still count as through it.
fn open_shell_reach(bb: Aabb) -> f64 {
    bb.diag().max(0.05) * 0.45
}

pub fn mesh_display_name(m: &Model, mesh_idx: usize) -> String {
    let mesh = &m.meshes[mesh_idx];
    let node_name = m.names.get(mesh.node).map(String::as_str).unwrap_or("");
    if !node_name.is_empty() {
        return node_name.to_string();
    }
    if let Ok(nodes) = m.doc["nodes"].items()
        && let Some(n) = nodes.get(mesh.node)
        && let Ok(mi) = n["mesh"].u()
        && let Ok(doc_meshes) = m.doc["meshes"].items()
        && let Some(dm) = doc_meshes.get(mi)
        && let Ok(mn) = dm["name"].s()
        && !mn.is_empty()
    {
        return mn.to_string();
    }
    format!("Mesh#{mesh_idx}")
}

fn is_prop_name(name: &str) -> bool {
    let low = name.to_ascii_lowercase();
    let is_token = |t: &str| {
        low == t
            || low
                .split(|c: char| !c.is_ascii_alphanumeric())
                .any(|p| p == t)
            || low.contains(t)
    };
    [
        "prop", "box", "crate", "cube", "bottle", "cup", "mug", "sword", "weapon", "gun", "knife",
        "shield", "tool", "bag", "item", "table", "chair", "wall", "floor", "ground", "pillar",
        "barrel", "rock", "crate",
    ]
    .iter()
    .any(|t| is_token(t))
}

fn check_closed_and_sign(verts: &[V], tris: &[[usize; 3]]) -> (bool, f64) {
    if tris.len() < 4 || verts.len() < 4 {
        return (false, 1.0);
    }
    let mut edges: HashMap<(u64, u64), usize> = HashMap::with_capacity(tris.len() * 2);
    let qkey = |v: V| -> [i64; 3] {
        [
            (v.0 * 1e5).round() as i64,
            (v.1 * 1e5).round() as i64,
            (v.2 * 1e5).round() as i64,
        ]
    };
    let mut pt_ids: HashMap<[i64; 3], u64> = HashMap::with_capacity(verts.len());
    let mut v_id = Vec::with_capacity(verts.len());
    let mut next_id = 0u64;
    for &v in verts {
        let k = qkey(v);
        let id = *pt_ids.entry(k).or_insert_with(|| {
            let cur = next_id;
            next_id += 1;
            cur
        });
        v_id.push(id);
    }
    let mut signed_vol = 0.0f64;
    for &[i0, i1, i2] in tris {
        let a = verts[i0];
        let b = verts[i1];
        let c = verts[i2];
        signed_vol += a.dot(b.cross(c));
        let ks = [v_id[i0], v_id[i1], v_id[i2]];
        for (u, v) in [(ks[0], ks[1]), (ks[1], ks[2]), (ks[2], ks[0])] {
            let pair = if u <= v { (u, v) } else { (v, u) };
            *edges.entry(pair).or_insert(0) += 1;
        }
    }
    let is_closed = !edges.is_empty() && edges.values().all(|&c| c == 2);
    let normal_sign = if is_closed && signed_vol < -1e-12 {
        -1.0
    } else {
        1.0
    };
    (is_closed, normal_sign)
}

fn build_vert_tri_adj(verts_len: usize, tris: &[[usize; 3]]) -> (Vec<Vec<u32>>, Vec<Vec<u32>>) {
    let mut v_tris: Vec<Vec<u32>> = vec![Vec::new(); verts_len];
    let mut vert_adj: Vec<Vec<u32>> = vec![Vec::new(); verts_len];
    for (ti, &[a, b, c]) in tris.iter().enumerate() {
        let t = ti as u32;
        v_tris[a].push(t);
        v_tris[b].push(t);
        v_tris[c].push(t);
        for (u, v) in [(a, b), (b, a), (b, c), (c, b), (c, a), (a, c)] {
            vert_adj[u].push(v as u32);
        }
    }
    for adj in &mut vert_adj {
        adj.sort_unstable();
        adj.dedup();
    }
    // 1-ring triangle neighbors (2-ring checked by expanding 1 step during lookup or direct vertex adjacency)
    let mut tri_neighbors: Vec<Vec<u32>> = Vec::with_capacity(tris.len());
    for (ti, &[a, b, c]) in tris.iter().enumerate() {
        let mut ns = Vec::new();
        for &v in &[a, b, c] {
            for &nt in &v_tris[v] {
                if nt as usize != ti {
                    ns.push(nt);
                }
            }
        }
        ns.sort_unstable();
        ns.dedup();
        tri_neighbors.push(ns);
    }
    (vert_adj, tri_neighbors)
}

fn bone_part_group(m: &Model, body: &Body, node: usize) -> PartGroup {
    // a helper bone (twist, roll, socket) skins the part of its nearest non-helper ancestor
    let node = std::iter::successors(Some(node), |&b| m.parent[b])
        .find(|b| !body.helpers.contains(b))
        .unwrap_or(node);
    let is_desc = |mut cur: usize, target: usize| -> bool {
        let mut guard = 0usize;
        while cur != target && guard < 128 {
            if let Some(p) = m.parent.get(cur).copied().flatten() {
                cur = p;
                guard += 1;
            } else {
                return false;
            }
        }
        cur == target
    };
    let [arm_l, arm_r] = &body.arms;
    let [leg_l, leg_r] = &body.legs;

    if arm_l.as_ref().is_some_and(|l| is_desc(node, l.end)) {
        return PartGroup::LeftHand;
    }
    if arm_r.as_ref().is_some_and(|l| is_desc(node, l.end)) {
        return PartGroup::RightHand;
    }
    if arm_l.as_ref().is_some_and(|l| l.lower == Some(node)) {
        return PartGroup::LeftForeArm;
    }
    if arm_r.as_ref().is_some_and(|l| l.lower == Some(node)) {
        return PartGroup::RightForeArm;
    }
    if arm_l
        .as_ref()
        .is_some_and(|l| l.upper == Some(node) || l.girdle == Some(node))
    {
        return PartGroup::LeftUpperArm;
    }
    if arm_r
        .as_ref()
        .is_some_and(|l| l.upper == Some(node) || l.girdle == Some(node))
    {
        return PartGroup::RightUpperArm;
    }
    if body.head.is_some_and(|h| is_desc(node, h)) || body.neck.contains(&node) {
        return PartGroup::Head;
    }
    if leg_l
        .as_ref()
        .is_some_and(|l| is_desc(node, l.end) || l.toe == Some(node))
    {
        return PartGroup::LeftFoot;
    }
    if leg_r
        .as_ref()
        .is_some_and(|l| is_desc(node, l.end) || l.toe == Some(node))
    {
        return PartGroup::RightFoot;
    }
    if leg_l.as_ref().is_some_and(|l| l.lower == Some(node)) {
        return PartGroup::LeftShin;
    }
    if leg_r.as_ref().is_some_and(|l| l.lower == Some(node)) {
        return PartGroup::RightShin;
    }
    if leg_l.as_ref().is_some_and(|l| l.upper == Some(node)) {
        return PartGroup::LeftThigh;
    }
    if leg_r.as_ref().is_some_and(|l| l.upper == Some(node)) {
        return PartGroup::RightThigh;
    }
    if body.is_torso(node) {
        return PartGroup::Torso;
    }

    // Fallback keyword match on bone name
    let word = m
        .names
        .get(node)
        .map(String::as_str)
        .unwrap_or("")
        .to_ascii_lowercase();
    let side = crate::model::side(m.names.get(node).map(String::as_str).unwrap_or(""));
    if word.contains("hand") || word.contains("wrist") || word.contains("finger") {
        return match side {
            Some(true) => PartGroup::LeftHand,
            Some(false) => PartGroup::RightHand,
            None => PartGroup::Other(node),
        };
    }
    if word.contains("forearm") || word.contains("lowerarm") || word.contains("elbow") {
        return match side {
            Some(true) => PartGroup::LeftForeArm,
            Some(false) => PartGroup::RightForeArm,
            None => PartGroup::Other(node),
        };
    }
    if word.contains("arm") || word.contains("shoulder") || word.contains("clavicle") {
        return match side {
            Some(true) => PartGroup::LeftUpperArm,
            Some(false) => PartGroup::RightUpperArm,
            None => PartGroup::Other(node),
        };
    }
    if word.contains("head")
        || word.contains("neck")
        || word.contains("jaw")
        || word.contains("mask")
    {
        return PartGroup::Head;
    }
    if word.contains("foot") || word.contains("ankle") || word.contains("toe") {
        return match side {
            Some(true) => PartGroup::LeftFoot,
            Some(false) => PartGroup::RightFoot,
            None => PartGroup::Other(node),
        };
    }
    if word.contains("leg")
        || word.contains("calf")
        || word.contains("shin")
        || word.contains("knee")
    {
        if word.contains("upleg") || word.contains("thigh") || word.contains("upperleg") {
            return match side {
                Some(true) => PartGroup::LeftThigh,
                Some(false) => PartGroup::RightThigh,
                None => PartGroup::Other(node),
            };
        }
        return match side {
            Some(true) => PartGroup::LeftShin,
            Some(false) => PartGroup::RightShin,
            None => PartGroup::Other(node),
        };
    }
    if word.contains("hips")
        || word.contains("pelvis")
        || word.contains("spine")
        || word.contains("chest")
        || word.contains("torso")
    {
        return PartGroup::Torso;
    }
    PartGroup::Other(node)
}

fn canonical_group_adjacent(a: PartGroup, b: PartGroup) -> bool {
    if a == b {
        return true;
    }
    let (x, y) = if a < b { (a, b) } else { (b, a) };
    matches!(
        (x, y),
        (PartGroup::Head, PartGroup::Torso)
            | (PartGroup::Torso, PartGroup::LeftUpperArm)
            | (PartGroup::Torso, PartGroup::RightUpperArm)
            | (PartGroup::LeftUpperArm, PartGroup::LeftForeArm)
            | (PartGroup::LeftForeArm, PartGroup::LeftHand)
            | (PartGroup::RightUpperArm, PartGroup::RightForeArm)
            | (PartGroup::RightForeArm, PartGroup::RightHand)
            | (PartGroup::Torso, PartGroup::LeftThigh)
            | (PartGroup::Torso, PartGroup::RightThigh)
            | (PartGroup::LeftThigh, PartGroup::LeftShin)
            | (PartGroup::LeftShin, PartGroup::LeftFoot)
            | (PartGroup::RightThigh, PartGroup::RightShin)
            | (PartGroup::RightShin, PartGroup::RightFoot)
    )
}

/// Parts of one skinned mesh and their adjacent pairs.
fn build_mesh_partitions(
    m: &Model,
    mesh: &Mesh,
    body: &Body,
    rest_verts: &[V],
) -> (Vec<PartPartition>, HashSet<(usize, usize)>) {
    if mesh.binds.is_empty() || mesh.weights.is_empty() || mesh.triangles.len() < 8 {
        return (Vec::new(), HashSet::new());
    }
    let bind_groups: Vec<PartGroup> = mesh
        .binds
        .iter()
        .map(|&(bone_id, _)| bone_part_group(m, body, bone_id))
        .collect();
    let mut group_tris: BTreeMap<PartGroup, Vec<u32>> = BTreeMap::new();
    for (ti, &[a, b, c]) in mesh.triangles.iter().enumerate() {
        let mut wsum: BTreeMap<PartGroup, f64> = BTreeMap::new();
        for &vi in &[a, b, c] {
            for &(bi, w) in mesh.weights.get(vi).into_iter().flatten() {
                if let Some(&g) = bind_groups.get(bi) {
                    *wsum.entry(g).or_default() += w;
                }
            }
        }
        if let Some((&best_g, _)) = wsum.iter().max_by(|x, y| x.1.total_cmp(y.1)) {
            group_tris.entry(best_g).or_default().push(ti as u32);
        }
    }
    if group_tris.len() < 2 {
        return (Vec::new(), HashSet::new());
    }
    let parts: Vec<PartPartition> = group_tris
        .into_iter()
        .filter(|(_, ts)| !ts.is_empty())
        .map(|(g, ts)| {
            let bvh = FlatBvh::build_subset(rest_verts, &mesh.triangles, &ts);
            let name = match g {
                PartGroup::Other(b) => m.names.get(b).cloned().unwrap_or_else(|| "Part".into()),
                _ => g.label().to_string(),
            };
            PartPartition {
                group: g,
                name,
                rest_bvh: bvh,
            }
        })
        .collect();

    // Adjacent: canonical anatomy neighbours, or a bone of one part that is the parent of a bone of
    // the other or its sibling on the same side (siblings meet at their parent joint: a twist helper
    // and the shin under the thigh; the left and right thighs under the hips can still cross)
    let mut bone_groups: BTreeMap<PartGroup, BTreeSet<usize>> = BTreeMap::new();
    for (&(bone_id, _), &g) in mesh.binds.iter().zip(&bind_groups) {
        bone_groups.entry(g).or_default().insert(bone_id);
    }
    let parent = |b: usize| m.parent.get(b).copied().flatten();
    let side = |b: usize| crate::model::side(m.names.get(b).map_or("", String::as_str));
    let linked = |a: usize, b: usize| {
        parent(a) == Some(b)
            || parent(b) == Some(a)
            || parent(a).is_some() && parent(a) == parent(b) && side(a) == side(b)
    };
    let mut adj_pairs = HashSet::new();
    for i in 0..parts.len() {
        for j in (i + 1)..parts.len() {
            let ga = parts[i].group;
            let gb = parts[j].group;
            let mut adj = canonical_group_adjacent(ga, gb);
            if !adj && let (Some(ba), Some(bb)) = (bone_groups.get(&ga), bone_groups.get(&gb)) {
                adj = ba.iter().any(|&ua| bb.iter().any(|&ub| linked(ua, ub)));
            }
            if adj {
                adj_pairs.insert((i, j));
            }
        }
    }
    (parts, adj_pairs)
}

fn shares_skeleton(
    m: &Model,
    ma: &MeshAsset,
    mb: &MeshAsset,
    mesh_a: &Mesh,
    mesh_b: &Mesh,
) -> bool {
    if !ma.is_skinned || !mb.is_skinned {
        return false;
    }
    let root_of = |mut node: usize| -> usize {
        let mut g = 0;
        while let Some(p) = m.parent.get(node).copied().flatten() {
            node = p;
            g += 1;
            if g > 128 {
                break;
            }
        }
        node
    };
    let roots_a: BTreeSet<usize> = mesh_a.binds.iter().map(|&(b, _)| root_of(b)).collect();
    let roots_b: BTreeSet<usize> = mesh_b.binds.iter().map(|&(b, _)| root_of(b)).collect();
    !roots_a.is_disjoint(&roots_b)
}

fn pair_matches_pattern(a: &str, b: &str, pa: &str, pb: &str) -> bool {
    let al = a.to_ascii_lowercase();
    let bl = b.to_ascii_lowercase();
    let pal = pa.to_ascii_lowercase();
    let pbl = pb.to_ascii_lowercase();
    let m = |s: &str, pat: &str| pat == "*" || s == pat || s.contains(pat);
    (m(&al, &pal) && m(&bl, &pbl)) || (m(&al, &pbl) && m(&bl, &pal))
}

fn are_tris_within_2ring(tris_neighbors: &[Vec<u32>], ta: u32, tb: u32) -> bool {
    if ta == tb {
        return true;
    }
    let na = &tris_neighbors[ta as usize];
    if na.contains(&tb) {
        return true;
    }
    for &mid in na {
        if tris_neighbors[mid as usize].contains(&tb) {
            return true;
        }
    }
    false
}

impl MeshCollisionAsset {
    pub fn build(
        m: &Model,
        body: &Body,
        baseline_world: &World,
        prop_names: &BTreeSet<String>,
        cfg: &MeshCollisionConfig,
    ) -> Self {
        let mut meshes = Vec::with_capacity(m.meshes.len());
        for (idx, mesh) in m.meshes.iter().enumerate() {
            let name = mesh_display_name(m, idx);
            let rest_verts = mesh.skin(baseline_world);
            let rest_bvh = FlatBvh::build(&rest_verts, &mesh.triangles);
            let is_skinned = !mesh.binds.is_empty() && !mesh.weights.is_empty();
            let low = name.to_ascii_lowercase();
            let explicitly_prop = prop_names.iter().any(|p| {
                let pl = p.to_ascii_lowercase();
                low == pl || low.contains(&pl)
            });
            let is_prop = !is_skinned || explicitly_prop || is_prop_name(&name);
            let (is_closed, normal_sign) = check_closed_and_sign(&rest_verts, &mesh.triangles);
            let (vert_adj, tri_neighbors) = build_vert_tri_adj(mesh.verts.len(), &mesh.triangles);
            let (parts, adjacent_part_pairs) = if cfg.self_collision && is_skinned && !is_prop {
                build_mesh_partitions(m, mesh, body, &rest_verts)
            } else {
                (Vec::new(), HashSet::new())
            };
            meshes.push(MeshAsset {
                name,
                is_skinned,
                is_prop,
                is_closed,
                normal_sign,
                vert_adj,
                tri_neighbors,
                rest_verts,
                rest_bvh,
                parts,
                adjacent_part_pairs,
            });
        }

        let mut pairs = Vec::new();
        let mut stack = Vec::with_capacity(64);
        let mut cand = Vec::with_capacity(128);

        for i in 0..meshes.len() {
            for j in (i + 1)..meshes.len() {
                if meshes[i].rest_bvh.is_empty() || meshes[j].rest_bvh.is_empty() {
                    continue;
                }
                if !cfg.mesh_pairs.is_empty()
                    && !cfg.mesh_pairs.iter().any(|(pa, pb)| {
                        pair_matches_pattern(&meshes[i].name, &meshes[j].name, pa, pb)
                    })
                {
                    continue;
                }
                let Some(allowed_frames) =
                    PairRule::allowed_spans(&cfg.exclude_pairs, &meshes[i].name, &meshes[j].name)
                else {
                    continue;
                };
                // Ignore two completely static non-moving props colliding against each other when neither is skinned
                // UNLESS user explicitly listed them in mesh_pairs
                if !meshes[i].is_skinned && !meshes[j].is_skinned && cfg.mesh_pairs.is_empty() {
                    continue;
                }

                let same_actor = !meshes[i].is_prop
                    && !meshes[j].is_prop
                    && shares_skeleton(m, &meshes[i], &meshes[j], &m.meshes[i], &m.meshes[j]);

                let mut base_tris = HashSet::new();
                let mut base_depths = HashMap::new();
                if same_actor {
                    collect_baseline(
                        &meshes[i],
                        &meshes[j],
                        &meshes[i].rest_verts,
                        &meshes[j].rest_verts,
                        &meshes[i].rest_bvh,
                        &meshes[j].rest_bvh,
                        &m.meshes[i].triangles,
                        &m.meshes[j].triangles,
                        None,
                        &mut stack,
                        &mut cand,
                        &mut base_tris,
                        &mut base_depths,
                    );
                }

                let label = format!("{}<->{}", meshes[i].name, meshes[j].name);
                pairs.push(ActiveCheckPair {
                    kind: PairKind::MeshPair {
                        a: i,
                        b: j,
                        same_actor,
                    },
                    label,
                    baseline_tri_pairs: base_tris,
                    baseline_vert_depth: base_depths,
                    allowed_frames,
                });
            }
        }

        // Single-mesh self-penetration pairs between non-adjacent anatomical partitions
        if cfg.self_collision {
            for (mi, ma) in meshes.iter().enumerate() {
                if ma.parts.len() < 2 {
                    continue;
                }
                for pa in 0..ma.parts.len() {
                    for pb in (pa + 1)..ma.parts.len() {
                        if ma.adjacent_part_pairs.contains(&(pa, pb)) {
                            continue;
                        }
                        let Some(allowed_frames) = PairRule::allowed_spans(
                            &cfg.allow_self_penetration,
                            &ma.parts[pa].name,
                            &ma.parts[pb].name,
                        ) else {
                            continue;
                        };
                        let mut base_tris = HashSet::new();
                        let mut base_depths = HashMap::new();
                        collect_baseline(
                            ma,
                            ma,
                            &ma.rest_verts,
                            &ma.rest_verts,
                            &ma.parts[pa].rest_bvh,
                            &ma.parts[pb].rest_bvh,
                            &m.meshes[mi].triangles,
                            &m.meshes[mi].triangles,
                            Some(&ma.tri_neighbors),
                            &mut stack,
                            &mut cand,
                            &mut base_tris,
                            &mut base_depths,
                        );
                        let label = format!(
                            "{}({})<->{}({})",
                            ma.name, ma.parts[pa].name, ma.name, ma.parts[pb].name
                        );
                        pairs.push(ActiveCheckPair {
                            kind: PairKind::SelfPartPair { mesh: mi, pa, pb },
                            label,
                            baseline_tri_pairs: base_tris,
                            baseline_vert_depth: base_depths,
                            allowed_frames,
                        });
                    }
                }
            }
        }

        Self { meshes, pairs }
    }
}

#[allow(clippy::too_many_arguments)]
fn collect_baseline(
    ma: &MeshAsset,
    mb: &MeshAsset,
    va: &[V],
    vb: &[V],
    bvha: &FlatBvh,
    bvhb: &FlatBvh,
    ta: &[[usize; 3]],
    tb: &[[usize; 3]],
    same_mesh_neighbors: Option<&[Vec<u32>]>,
    stack: &mut Vec<(u32, u32)>,
    cand: &mut Vec<(u32, u32)>,
    out_tris: &mut HashSet<(u32, u32)>,
    out_depths: &mut HashMap<(u8, u32), f64>,
) {
    bvha.query_bvh_pairs(bvhb, stack, cand);
    let mut seed_va = Vec::new();
    let mut seed_vb = Vec::new();
    for &(ia, ib) in cand.iter() {
        if let Some(nbrs) = same_mesh_neighbors
            && are_tris_within_2ring(nbrs, ia, ib)
        {
            continue;
        }
        let [a0, a1, a2] = ta[ia as usize];
        let [b0, b1, b2] = tb[ib as usize];
        if tri_tri_intersect(va[a0], va[a1], va[a2], vb[b0], vb[b1], vb[b2]).is_some() {
            out_tris.insert((ia, ib));
            seed_va.extend([a0 as u32, a1 as u32, a2 as u32]);
            seed_vb.extend([b0 as u32, b1 as u32, b2 as u32]);
        }
    }
    seed_va.sort_unstable();
    seed_va.dedup();
    seed_vb.sort_unstable();
    seed_vb.dedup();

    let is_self_part = same_mesh_neighbors.is_some();
    for &vi in &seed_va {
        let (d, _, _) = vertex_penetration_in(
            va[vi as usize],
            bvhb,
            vb,
            tb,
            !is_self_part && mb.is_closed,
            mb.normal_sign,
        );
        if d > 0.0 {
            out_depths.insert((0, vi), d);
        }
    }
    for &vi in &seed_vb {
        let (d, _, _) = vertex_penetration_in(
            vb[vi as usize],
            bvha,
            va,
            ta,
            !is_self_part && ma.is_closed,
            ma.normal_sign,
        );
        if d > 0.0 {
            out_depths.insert((1, vi), d);
        }
    }

    // Also record rest-pose interior vertices for tight-fitting garments (even without tri-tri crossing)
    if !is_self_part {
        let bbb = bvhb.root_bb();
        for (vi, &p) in va.iter().enumerate() {
            if bbb.contains_point(p, 0.005) {
                let (sd, _) = bvhb.signed_distance(p, vb, tb, mb.is_closed, mb.normal_sign);
                if sd <= 0.004 {
                    let cur = out_depths.entry((0, vi as u32)).or_insert(0.0);
                    *cur = cur.max((-sd).max(0.0));
                }
            }
        }
        let bba = bvha.root_bb();
        for (vi, &p) in vb.iter().enumerate() {
            if bba.contains_point(p, 0.005) {
                let (sd, _) = bvha.signed_distance(p, va, ta, ma.is_closed, ma.normal_sign);
                if sd <= 0.004 {
                    let cur = out_depths.entry((1, vi as u32)).or_insert(0.0);
                    *cur = cur.max((-sd).max(0.0));
                }
            }
        }
    }
}

/// Computes positive penetration depth if `p` lies inside `partner`, else `(0.0, p, p)`.
#[inline]
fn vertex_penetration_in(
    p: V,
    partner_bvh: &FlatBvh,
    partner_verts: &[V],
    partner_tris: &[[usize; 3]],
    partner_closed: bool,
    partner_normal_sign: f64,
) -> (f64, V, V) {
    let bb = partner_bvh.root_bb();
    let max_depth = open_shell_reach(bb);
    if !bb.contains_point(p, if partner_closed { 1e-6 } else { max_depth }) {
        return (0.0, p, V::Y);
    }
    if partner_closed {
        if !partner_bvh.contains_point(p, partner_verts, partner_tris) {
            return (0.0, p, V::Y);
        }
        let (dist, closest, face_n) = partner_bvh.nearest_surface(p, partner_verts, partner_tris);
        return (dist, closest, face_n * partner_normal_sign);
    }
    let (dist, closest, face_n) = partner_bvh.nearest_surface(p, partner_verts, partner_tris);
    let out_n = face_n * partner_normal_sign;
    let delta = p - closest;
    if delta.dot(out_n) < -1e-6 && dist < max_depth {
        (dist, closest, out_n)
    } else {
        (0.0, p, out_n)
    }
}

#[allow(clippy::too_many_arguments)]
pub fn measure_pair_penetration(
    pair: &ActiveCheckPair,
    ma: &MeshAsset,
    mb: &MeshAsset,
    va: &[V],
    vb: &[V],
    bvha: &FlatBvh,
    bvhb: &FlatBvh,
    ta: &[[usize; 3]],
    tb: &[[usize; 3]],
    is_self_part: bool,
    cfg: &MeshCollisionConfig,
    stack: &mut Vec<(u32, u32)>,
    cand: &mut Vec<(u32, u32)>,
) -> Option<PairHit> {
    // Root-AABB broad phase (not leaf candidates): a hand buried inside a crate overlaps no face leaf.
    if !bvha.root_bb().overlaps(bvhb.root_bb()) {
        return None;
    }
    bvha.query_bvh_pairs(bvhb, stack, cand);

    let same_actor = matches!(
        pair.kind,
        PairKind::MeshPair {
            same_actor: true,
            ..
        } | PairKind::SelfPartPair { .. }
    );
    let mut seed_va = Vec::new();
    let mut seed_vb = Vec::new();
    let mut hit_count = 0usize;
    // (net depth m, focus, escape direction * depth for the mover, mover side)
    let mut edge_fallback_best = (0.0f64, [0.0; 3], V::default(), 0u8);

    for &(ia, ib) in cand.iter() {
        if is_self_part && are_tris_within_2ring(&ma.tri_neighbors, ia, ib) {
            continue;
        }
        if same_actor && pair.baseline_tri_pairs.contains(&(ia, ib)) {
            continue;
        }
        let [a0, a1, a2] = ta[ia as usize];
        let [b0, b1, b2] = tb[ib as usize];
        if let Some(hit_pt) = tri_tri_intersect(va[a0], va[a1], va[a2], vb[b0], vb[b1], vb[b2]) {
            hit_count += 1;
            seed_va.extend([a0 as u32, a1 as u32, a2 as u32]);
            seed_vb.extend([b0 as u32, b1 as u32, b2 as u32]);

            // Plane-projection edge fallback depth in case neither tri has an enclosed vertex
            let nb = (vb[b1] - vb[b0]).cross(vb[b2] - vb[b0]);
            if nb.dot(nb) > 1e-20 {
                let nb_u = nb.unit() * mb.normal_sign;
                for &vi in &[a0, a1, a2] {
                    let d = -(va[vi] - vb[b0]).dot(nb_u);
                    let pad = if mb.is_closed {
                        1e-4
                    } else {
                        open_shell_reach(bvhb.root_bb())
                    };
                    if d > 0.0 && bvhb.root_bb().contains_point(va[vi], pad) {
                        let (ns_d, _, _) = bvhb.nearest_surface(va[vi], vb, tb);
                        let raw = d.min(ns_d);
                        let net = if same_actor {
                            (raw - pair
                                .baseline_vert_depth
                                .get(&(0, vi as u32))
                                .copied()
                                .unwrap_or(0.0))
                            .max(0.0)
                        } else {
                            raw
                        };
                        if net > edge_fallback_best.0 {
                            edge_fallback_best = (net, va[vi].lerp(hit_pt, 0.5).a(), nb_u * net, 0);
                        }
                    }
                }
            }
            let na = (va[a1] - va[a0]).cross(va[a2] - va[a0]);
            if na.dot(na) > 1e-20 {
                let na_u = na.unit() * ma.normal_sign;
                for &vi in &[b0, b1, b2] {
                    let d = -(vb[vi] - va[a0]).dot(na_u);
                    let pad = if ma.is_closed {
                        1e-4
                    } else {
                        open_shell_reach(bvha.root_bb())
                    };
                    if d > 0.0 && bvha.root_bb().contains_point(vb[vi], pad) {
                        let (ns_d, _, _) = bvha.nearest_surface(vb[vi], va, ta);
                        let raw = d.min(ns_d);
                        let net = if same_actor {
                            (raw - pair
                                .baseline_vert_depth
                                .get(&(1, vi as u32))
                                .copied()
                                .unwrap_or(0.0))
                            .max(0.0)
                        } else {
                            raw
                        };
                        if net > edge_fallback_best.0 {
                            edge_fallback_best = (net, vb[vi].lerp(hit_pt, 0.5).a(), na_u * net, 1);
                        }
                    }
                }
            }
        }
    }

    if hit_count == 0 {
        // Complete containment only applies against a foreign closed solid; same-actor/self overlaps
        // without surface crossings are bind-pose layering, not burial.
        if same_actor {
            return None;
        }
        return [(0u8, va, mb, bvhb, vb, tb), (1, vb, ma, bvha, va, ta)]
            .into_iter()
            .filter_map(|(side, src, partner, pbvh, pv, pt)| {
                buried_escape(src, partner, pbvh, pv, pt).map(|(d, pos, esc)| (side, d, pos, esc))
            })
            .max_by(|x, y| x.1.total_cmp(&y.1))
            .map(|(side, d, pos, esc)| PairHit {
                depth_cm: d * cfg.unit_scale_to_cm,
                focus_pos: pos.a(),
                escape_cm: (esc * cfg.unit_scale_to_cm).a(),
                mover_side: side,
            })
            .filter(|h| h.depth_cm >= cfg.min_depth_cm);
    }

    let mut best_depth_m = 0.0f64;
    let mut best_pos = edge_fallback_best.1;
    let mut best_escape = edge_fallback_best.2;
    let mut best_side = edge_fallback_best.3;

    // Directional BFS interior vertex flood-fill from intersecting triangles: A inside B, then B inside A.
    let mut flood_side = |side_id: u8,
                          seeds: &[u32],
                          src_verts: &[V],
                          src_adj: &[Vec<u32>],
                          partner_bvh: &FlatBvh,
                          partner_verts: &[V],
                          partner_tris: &[[usize; 3]],
                          partner_closed: bool,
                          partner_nsign: f64| {
        let mut visited: HashSet<u32> = HashSet::with_capacity(seeds.len() * 4);
        let mut q: VecDeque<(u32, bool)> = VecDeque::with_capacity(seeds.len() * 2);
        for &sv in seeds {
            if visited.insert(sv) {
                q.push_back((sv, true));
            }
        }
        let mut budget = 4096usize;
        while let Some((vi, is_seed)) = q.pop_front() {
            if budget == 0 {
                break;
            }
            budget -= 1;
            let p = src_verts[vi as usize];
            let (raw_d, closest, out_n) = vertex_penetration_in(
                p,
                partner_bvh,
                partner_verts,
                partner_tris,
                partner_closed,
                partner_nsign,
            );
            let base_d = if same_actor {
                pair.baseline_vert_depth
                    .get(&(side_id, vi))
                    .copied()
                    .unwrap_or(0.0)
            } else {
                0.0
            };
            let net_d = (raw_d - base_d).max(0.0);
            if net_d > best_depth_m {
                best_depth_m = net_d;
                best_pos = p.a();
                let to_surf = closest - p;
                let dir = if to_surf.len() > 1e-9 {
                    to_surf.unit()
                } else {
                    out_n
                };
                best_escape = dir * net_d;
                best_side = side_id;
            }
            if raw_d > 0.0 || is_seed {
                for &nbr in &src_adj[vi as usize] {
                    if visited.insert(nbr) {
                        q.push_back((nbr, false));
                    }
                }
            }
        }
    };

    seed_va.sort_unstable();
    seed_va.dedup();
    seed_vb.sort_unstable();
    seed_vb.dedup();

    flood_side(
        0,
        &seed_va,
        va,
        &ma.vert_adj,
        bvhb,
        vb,
        tb,
        !is_self_part && mb.is_closed,
        mb.normal_sign,
    );
    flood_side(
        1,
        &seed_vb,
        vb,
        &mb.vert_adj,
        bvha,
        va,
        ta,
        !is_self_part && ma.is_closed,
        ma.normal_sign,
    );

    if best_depth_m <= 1e-6 && edge_fallback_best.0 > 0.0 {
        best_depth_m = edge_fallback_best.0;
        best_pos = edge_fallback_best.1;
        best_escape = edge_fallback_best.2;
        best_side = edge_fallback_best.3;
    }

    let depth_cm = best_depth_m * cfg.unit_scale_to_cm;
    if depth_cm >= cfg.min_depth_cm {
        Some(PairHit {
            depth_cm,
            focus_pos: best_pos,
            escape_cm: (best_escape * cfg.unit_scale_to_cm).a(),
            mover_side: best_side,
        })
    } else {
        None
    }
}

/// Full burial of `src` inside a closed, outward-wound prop `partner` with zero surface crossings.
/// Samples the centroid plus the 6 axis-extreme vertices; all must vote inside. The escape direction
/// is toward the wall nearest the deepest sample; its length is the farthest any `src` vertex must
/// travel along it to exit, so the whole mesh clears. Returns (escape m, focus, escape vector).
fn buried_escape(
    src: &[V],
    partner: &MeshAsset,
    pbvh: &FlatBvh,
    pv: &[V],
    pt: &[[usize; 3]],
) -> Option<(f64, V, V)> {
    // Inward-wound closed meshes (rooms, skyboxes) enclose the actor by design.
    if !partner.is_prop || !partner.is_closed || partner.normal_sign < 0.0 || src.is_empty() {
        return None;
    }
    let mut samples = vec![src.iter().fold(V::default(), |s, &p| s + p) * (1.0 / src.len() as f64)];
    for axis in 0..3 {
        let by_axis = |a: &&V, b: &&V| a.a()[axis].total_cmp(&b.a()[axis]);
        samples.extend(src.iter().min_by(by_axis));
        samples.extend(src.iter().max_by(by_axis));
    }
    if !samples.iter().all(|&p| pbvh.contains_point(p, pv, pt)) {
        return None;
    }
    let (_, deepest, dir) = samples
        .into_iter()
        .map(|p| {
            let (d, closest, n) = pbvh.nearest_surface(p, pv, pt);
            let to_surf = closest - p;
            (
                d,
                p,
                if to_surf.len() > 1e-9 {
                    to_surf.unit()
                } else {
                    n * partner.normal_sign
                },
            )
        })
        .max_by(|x, y| x.0.total_cmp(&y.0))?;
    let escape = src
        .iter()
        .filter_map(|&v| pbvh.ray_crossings(v, dir, pv, pt).first().copied())
        .fold(0.0f64, f64::max);
    Some((escape, deepest, dir * escape))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn box_mesh(lo: [f64; 3], hi: [f64; 3]) -> (Vec<V>, Vec<[usize; 3]>) {
        let verts = vec![
            V(lo[0], lo[1], lo[2]),
            V(hi[0], lo[1], lo[2]),
            V(hi[0], hi[1], lo[2]),
            V(lo[0], hi[1], lo[2]),
            V(lo[0], lo[1], hi[2]),
            V(hi[0], lo[1], hi[2]),
            V(hi[0], hi[1], hi[2]),
            V(lo[0], hi[1], hi[2]),
        ];
        // Outward-facing CCW triangles
        let tris = vec![
            [0, 2, 1],
            [0, 3, 2],
            [4, 5, 6],
            [4, 6, 7],
            [0, 1, 5],
            [0, 5, 4],
            [2, 3, 7],
            [2, 7, 6],
            [1, 2, 6],
            [1, 6, 5],
            [3, 0, 4],
            [3, 4, 7],
        ];
        (verts, tris)
    }

    #[test]
    fn bvh_refit_moller_and_box_penetration_depth_cm() {
        let (verts_box, tris_box) = box_mesh([-0.25, 0.0, -0.25], [0.25, 1.0, 0.25]);
        let (mut verts_hand, tris_hand) = box_mesh([-0.05, 1.05, -0.05], [0.05, 1.15, 0.05]);
        let bvh_box = FlatBvh::build(&verts_box, &tris_box);
        let mut bvh_hand = FlatBvh::build(&verts_hand, &tris_hand);

        // No overlap initially
        let mut stack = Vec::new();
        let mut cand = Vec::new();
        bvh_box.query_bvh_pairs(&bvh_hand, &mut stack, &mut cand);
        let cross_init = cand.iter().any(|&(ia, ib)| {
            let [a0, a1, a2] = tris_box[ia as usize];
            let [b0, b1, b2] = tris_hand[ib as usize];
            tri_tri_intersect(
                verts_box[a0],
                verts_box[a1],
                verts_box[a2],
                verts_hand[b0],
                verts_hand[b1],
                verts_hand[b2],
            )
            .is_some()
        });
        assert!(!cross_init);

        // Dip hand down 8cm so bottom goes from 1.05 -> 0.97 (3.0cm below y=1.00 box top!)
        for v in &mut verts_hand {
            v.1 -= 0.08;
        }
        bvh_hand.refit(&verts_hand, &tris_hand);

        let (closed_b, sign_b) = check_closed_and_sign(&verts_box, &tris_box);
        let (closed_h, sign_h) = check_closed_and_sign(&verts_hand, &tris_hand);
        assert!(closed_b && closed_h);
        let (adj_b, nbr_b) = build_vert_tri_adj(verts_box.len(), &tris_box);
        let (adj_h, nbr_h) = build_vert_tri_adj(verts_hand.len(), &tris_hand);

        let ma = MeshAsset {
            name: "Box".into(),
            is_skinned: false,
            is_prop: true,
            is_closed: closed_b,
            normal_sign: sign_b,
            vert_adj: adj_b,
            tri_neighbors: nbr_b,
            rest_verts: verts_box.clone(),
            rest_bvh: bvh_box.clone(),
            parts: Vec::new(),
            adjacent_part_pairs: HashSet::new(),
        };
        let mb = MeshAsset {
            name: "Hand".into(),
            is_skinned: true,
            is_prop: false,
            is_closed: closed_h,
            normal_sign: sign_h,
            vert_adj: adj_h,
            tri_neighbors: nbr_h,
            rest_verts: verts_hand.clone(),
            rest_bvh: bvh_hand.clone(),
            parts: Vec::new(),
            adjacent_part_pairs: HashSet::new(),
        };
        let pair = ActiveCheckPair {
            kind: PairKind::MeshPair {
                a: 0,
                b: 1,
                same_actor: false,
            },
            label: "Box<->Hand".into(),
            baseline_tri_pairs: HashSet::new(),
            baseline_vert_depth: HashMap::new(),
            allowed_frames: Vec::new(),
        };
        let cfg = MeshCollisionConfig {
            enabled: true,
            min_depth_cm: 0.3,
            unit_scale_to_cm: 100.0,
            baseline_frame: None,
            self_collision: true,
            mesh_pairs: Vec::new(),
            exclude_pairs: Vec::new(),
            allow_self_penetration: Vec::new(),
        };
        let hit = measure_pair_penetration(
            &pair,
            &ma,
            &mb,
            &verts_box,
            &verts_hand,
            &bvh_box,
            &bvh_hand,
            &tris_box,
            &tris_hand,
            false,
            &cfg,
            &mut stack,
            &mut cand,
        )
        .expect("expected 3.0 cm penetration");
        assert!(
            (hit.depth_cm - 3.0).abs() < 0.05,
            "expected ~3.0 cm depth, got {:.3} cm",
            hit.depth_cm
        );
        // Hand (side B) escapes straight up by the depth.
        assert_eq!(hit.mover_side, 1);
        assert!(
            (hit.escape_cm[1] - 3.0).abs() < 0.05 && hit.escape_cm[0].abs() < 0.05,
            "{:?}",
            hit.escape_cm
        );
    }

    #[test]
    fn flat_open_shell_reports_depth_behind_zero_thickness_sheet() {
        // Single-layer mask quad at z = 0.12 facing +Z; bbox has zero Z thickness.
        let verts = vec![
            V(-0.1, 1.5, 0.12),
            V(0.1, 1.5, 0.12),
            V(0.1, 1.8, 0.12),
            V(-0.1, 1.8, 0.12),
        ];
        let tris = vec![[0, 1, 2], [0, 2, 3]];
        let bvh = FlatBvh::build(&verts, &tris);
        let (d, _, _) = vertex_penetration_in(V(0.0, 1.65, 0.08), &bvh, &verts, &tris, false, 1.0);
        assert!(
            (d - 0.04).abs() < 1e-9,
            "expected 4.0 cm behind the sheet, got {d}"
        );
        let (front, _, _) =
            vertex_penetration_in(V(0.0, 1.65, 0.16), &bvh, &verts, &tris, false, 1.0);
        assert_eq!(front, 0.0);
    }

    #[test]
    fn buried_escape_moves_the_whole_mesh_out_of_a_prop() {
        let (cv, ct) = box_mesh([-0.25, 0.0, -0.25], [0.25, 1.0, 0.25]);
        let (hv, _) = box_mesh([-0.05, 0.45, -0.05], [0.05, 0.55, 0.05]);
        let (adj, nbr) = build_vert_tri_adj(cv.len(), &ct);
        let crate_bvh = FlatBvh::build(&cv, &ct);
        let partner = MeshAsset {
            name: "Crate".into(),
            is_skinned: false,
            is_prop: true,
            is_closed: true,
            normal_sign: 1.0,
            vert_adj: adj,
            tri_neighbors: nbr,
            rest_verts: cv.clone(),
            rest_bvh: crate_bvh.clone(),
            parts: Vec::new(),
            adjacent_part_pairs: HashSet::new(),
        };
        let (d, _, esc) =
            buried_escape(&hv, &partner, &crate_bvh, &cv, &ct).expect("hand is buried");
        // Centroid is 25 cm from the side walls; the far face of the 10 cm hand must travel 30 cm.
        assert!((d - 0.30).abs() < 1e-6, "escape {d}");
        assert!(
            hv.iter()
                .all(|&v| !crate_bvh.contains_point(v + esc * 1.001, &cv, &ct))
        );
        assert!(
            buried_escape(
                &hv,
                &MeshAsset {
                    is_prop: false,
                    ..partner
                },
                &crate_bvh,
                &cv,
                &ct
            )
            .is_none()
        );
    }

    #[test]
    fn open_mesh_signed_distance_boundary_vs_interior_and_shared_edge() {
        // Quad on y = 0 facing +Y: x in [-0.05, 0.05], z in [-0.05, 0.05].
        let verts = vec![
            V(-0.05, 0.0, -0.05),
            V(-0.05, 0.0, 0.05),
            V(0.05, 0.0, 0.05),
            V(0.05, 0.0, -0.05),
        ];
        let tris = vec![[0, 1, 2], [0, 2, 3]];
        let bvh = FlatBvh::build(&verts, &tris);

        // Directly behind interior face -> negative signed distance (real penetration).
        let (sd_in, _) = bvh.signed_distance(V(0.0, -0.01, 0.0), &verts, &tris, false, 1.0);
        assert!((sd_in + 0.01).abs() < 1e-9, "interior behind face: {sd_in}");

        // Laterally outside boundary edge x = 0.05, slightly behind plane -> positive distance.
        let (sd_edge, _) = bvh.signed_distance(V(0.089, -0.001, 0.0), &verts, &tris, false, 1.0);
        let expect_edge = 0.039f64.hypot(0.001);
        assert!(
            (sd_edge - expect_edge).abs() < 1e-9,
            "outside boundary edge: {sd_edge} vs {expect_edge}"
        );

        // Laterally outside corner vertex -> positive distance.
        let (sd_corner, _) = bvh.signed_distance(V(0.08, -0.002, 0.08), &verts, &tris, false, 1.0);
        let expect_corner = (0.03f64 * 0.03 + 0.03 * 0.03 + 0.002 * 0.002).sqrt();
        assert!(
            (sd_corner - expect_corner).abs() < 1e-9,
            "outside corner vertex: {sd_corner} vs {expect_corner}"
        );

        // The two faces meet along the y axis. Their normals are -X and +Z.
        let f_verts = vec![
            V(0.0, 0.0, -1.0),
            V(0.0, 0.0, 0.0),
            V(0.0, 1.0, 0.0),
            V(1.0, 0.0, 0.0),
        ];
        let f_tris = vec![[0, 1, 2], [1, 3, 2]];
        let f_bvh = FlatBvh::build(&f_verts, &f_tris);
        // Both perpendicular projections lie on their faces, 0.2 from the query.
        let (sd_face, _) = f_bvh.signed_distance(V(0.2, 0.5, -0.2), &f_verts, &f_tris, false, 1.0);
        assert!((sd_face + 0.2).abs() < 1e-9, "inside fold: {sd_face}");

        // Outside both face extents the projections clamp to the shared edge.
        // Reverse the normals so the query is behind both faces, within the 5 cm pad.
        let (sd_shared, closest) =
            f_bvh.signed_distance(V(-0.02, 0.5, 0.02), &f_verts, &f_tris, false, -1.0);
        assert!((closest - V(0.0, 0.5, 0.0)).len() < 1e-9);
        let expect_shared = -0.02f64.hypot(0.02);
        assert!(
            (sd_shared - expect_shared).abs() < 1e-9,
            "behind shared internal edge: {sd_shared} vs {expect_shared}"
        );
    }

    #[test]
    fn three_axis_vote_handles_centred_point_on_face_diagonals() {
        let (verts, tris) = box_mesh([-0.25, 0.0, -0.25], [0.25, 1.0, 0.25]);
        let bvh = FlatBvh::build(&verts, &tris);
        assert!(bvh.contains_point(V(0.0, 0.5, 0.0), &verts, &tris));
        assert!(!bvh.contains_point(V(0.0, 1.2, 0.0), &verts, &tris));
    }
}
