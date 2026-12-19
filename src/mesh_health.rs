use crate::{json::*, math::V, model::Model};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AngleHistogram {
    pub lt_5: usize,
    pub deg_5_15: usize,
    pub deg_15_30: usize,
    pub gte_30: usize,
}

#[derive(Clone, Debug, Default)]
pub struct MeshHealth {
    pub triangle_count: usize,
    pub vertex_count: usize,
    pub non_manifold_edges: usize,
    pub non_manifold_vertices: usize,
    pub boundary_edges: usize,
    pub boundary_loops: usize,
    pub watertight: bool,
    pub signed_volume: f64,
    pub self_intersections: usize,
    pub degenerate_triangles: usize,
    pub min_angle_deg: f64,
    pub p05_angle_deg: f64,
    pub mean_min_angle_deg: f64,
    pub bad_aspect_triangles: usize,
    pub bad_aspect_pct: f64,
    pub angle_histogram: AngleHistogram,
    pub has_uv: bool,
    pub uv_l2_stretch: f64,
    pub uv_area_stretch: f64,
    pub uv_flipped_triangles: usize,
    pub uv_degenerate_triangles: usize,
    pub uv_overlap_pct: f64,
    pub warnings: Vec<String>,
}

fn round4(x: f64) -> f64 {
    if !x.is_finite() {
        0.0
    } else {
        (x * 10_000.0).round() / 10_000.0
    }
}

pub fn signed_volume(p: &[V], f: &[[usize; 3]]) -> f64 {
    f.iter()
        .map(|&[a, b, c]| p[a].dot(p[b].cross(p[c])) / 6.0)
        .sum()
}

pub fn tri_min_angle_rad(a: V, b: V, c: V) -> f64 {
    let ab = b - a;
    let bc = c - b;
    let ca = a - c;
    let la = ab.len();
    let lb = bc.len();
    let lc = ca.len();
    let area2 = ab.cross(c - a).len();
    if area2 <= 1e-12 || la <= 1e-12 || lb <= 1e-12 || lc <= 1e-12 {
        return 0.0;
    }
    let ang_a = (ab.dot(c - a) / (la * lc)).clamp(-1.0, 1.0).acos();
    let ang_b = ((-ab).dot(bc) / (la * lb)).clamp(-1.0, 1.0).acos();
    let ang_c = (bc.dot(ca) / (lb * lc)).clamp(-1.0, 1.0).acos();
    ang_a.min(ang_b).min(ang_c)
}

pub fn tri_aspect_ratio(a: V, b: V, c: V) -> f64 {
    let la = (b - a).len();
    let lb = (c - b).len();
    let lc = (a - c).len();
    let area2 = (b - a).cross(c - a).len();
    if area2 <= 1e-12 || la <= 1e-12 || lb <= 1e-12 || lc <= 1e-12 {
        return f64::INFINITY;
    }
    let lmax = la.max(lb).max(lc);
    lmax * lmax / area2
}

/// Weld split UV/normal seams within a few f32 rounding steps at model scale.
pub(crate) fn weld_parts<'a>(
    parts: impl IntoIterator<Item = (&'a [V], &'a [[usize; 3]])> + Clone,
) -> (f64, Vec<V>, Vec<Vec<usize>>) {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    let mut shortest_sq = f64::INFINITY;
    for (points, faces) in parts.clone() {
        for p in points {
            for (k, x) in p.a().into_iter().enumerate() {
                lo[k] = lo[k].min(x);
                hi[k] = hi[k].max(x);
            }
        }
        for &[a, b, c] in faces {
            for edge in [
                points[b] - points[a],
                points[c] - points[b],
                points[a] - points[c],
            ] {
                let sq = edge.dot(edge);
                if sq > 0.0 {
                    shortest_sq = shortest_sq.min(sq);
                }
            }
        }
    }
    let (center, diag) = if lo[0].is_finite() {
        (
            (V::from(lo) + V::from(hi)) * 0.5,
            (V::from(hi) - V::from(lo)).len(),
        )
    } else {
        (V::default(), 1.0)
    };
    // A pair sharing a representative is at most 2*sqrt(3)*cell apart. Keep
    // that below every positive edge length and the old 0.1 mm per-axis limit.
    let cell = (diag * 4.0 * f32::EPSILON as f64)
        .min(5e-5)
        .min(shortest_sq.sqrt() * 0.25);
    // Beyond the grid's integer precision use exact positions, including signed zero.
    let exact = cell <= diag * f64::EPSILON;
    let mut cells = HashMap::<[i64; 3], usize>::new();
    let mut welded = Vec::<V>::new();
    let mut weld = |p: V| {
        let key = if exact {
            p.a().map(|x| if x == 0.0 { 0 } else { x.to_bits() as i64 })
        } else {
            (p - center).a().map(|x| (x / cell).floor() as i64)
        };
        if let Some(&id) = cells.get(&key) {
            return id;
        }
        // A seam can straddle a cell boundary after rotation. Compare against the
        // original representative, never chain through previously merged copies.
        if !exact {
            let [x, y, z] = key;
            for i in x - 1..=x + 1 {
                for j in y - 1..=y + 1 {
                    for k in z - 1..=z + 1 {
                        if let Some(&id) = cells.get(&[i, j, k])
                            && (p - welded[id]).a().iter().all(|d| d.abs() <= cell)
                        {
                            return id;
                        }
                    }
                }
            }
        }
        let id = welded.len();
        cells.insert(key, id);
        welded.push(p);
        id
    };
    let ids = parts
        .into_iter()
        .map(|(p, _)| p.iter().copied().map(&mut weld).collect())
        .collect();
    (diag, welded, ids)
}

pub(crate) fn welded_vertices(p: &[V], f: &[[usize; 3]]) -> (Vec<usize>, usize) {
    let (_, welded, mut ids) = weld_parts([(p, f)]);
    (ids.pop().unwrap(), welded.len())
}

#[derive(Clone, Copy, Debug)]
struct BvhNode3 {
    min: [f64; 3],
    max: [f64; 3],
    left: usize,
    right: usize,
    start: usize,
    count: usize,
}

impl BvhNode3 {
    fn overlaps(&self, other: &Self) -> bool {
        self.min[0] <= other.max[0]
            && self.max[0] >= other.min[0]
            && self.min[1] <= other.max[1]
            && self.max[1] >= other.min[1]
            && self.min[2] <= other.max[2]
            && self.max[2] >= other.min[2]
    }
}

struct TriBvh3 {
    nodes: Vec<BvhNode3>,
    order: Vec<usize>,
    bounds: Vec<([f64; 3], [f64; 3])>,
}

impl TriBvh3 {
    fn build(p: &[V], f: &[[usize; 3]]) -> Self {
        let mut bounds = Vec::with_capacity(f.len());
        let mut order = Vec::with_capacity(f.len());
        for (idx, &[a, b, c]) in f.iter().enumerate() {
            let va = p[a].a();
            let vb = p[b].a();
            let vc = p[c].a();
            let mn = [
                va[0].min(vb[0]).min(vc[0]),
                va[1].min(vb[1]).min(vc[1]),
                va[2].min(vb[2]).min(vc[2]),
            ];
            let mx = [
                va[0].max(vb[0]).max(vc[0]),
                va[1].max(vb[1]).max(vc[1]),
                va[2].max(vb[2]).max(vc[2]),
            ];
            bounds.push((mn, mx));
            order.push(idx);
        }
        let mut bvh = Self {
            nodes: Vec::with_capacity(f.len().max(1) * 2),
            order,
            bounds,
        };
        if !f.is_empty() {
            bvh.build_node(0, f.len());
        }
        bvh
    }

    fn build_node(&mut self, start: usize, count: usize) -> usize {
        let mut mn = [f64::INFINITY; 3];
        let mut mx = [f64::NEG_INFINITY; 3];
        let mut cmn = [f64::INFINITY; 3];
        let mut cmx = [f64::NEG_INFINITY; 3];
        for &tid in &self.order[start..start + count] {
            let (bmn, bmx) = self.bounds[tid];
            for k in 0..3 {
                mn[k] = mn[k].min(bmn[k]);
                mx[k] = mx[k].max(bmx[k]);
                let cent = 0.5 * (bmn[k] + bmx[k]);
                cmn[k] = cmn[k].min(cent);
                cmx[k] = cmx[k].max(cent);
            }
        }
        let id = self.nodes.len();
        self.nodes.push(BvhNode3 {
            min: mn,
            max: mx,
            left: usize::MAX,
            right: usize::MAX,
            start,
            count,
        });
        if count <= 4 {
            return id;
        }
        let extent = [cmx[0] - cmn[0], cmx[1] - cmn[1], cmx[2] - cmn[2]];
        let axis = if extent[0] >= extent[1] && extent[0] >= extent[2] {
            0
        } else if extent[1] >= extent[2] {
            1
        } else {
            2
        };
        if extent[axis] <= 1e-12 {
            return id;
        }
        let mid = count / 2;
        let bounds = &self.bounds;
        self.order[start..start + count].select_nth_unstable_by(mid, |&a, &b| {
            let ca = 0.5 * (bounds[a].0[axis] + bounds[a].1[axis]);
            let cb = 0.5 * (bounds[b].0[axis] + bounds[b].1[axis]);
            ca.total_cmp(&cb).then(a.cmp(&b))
        });
        let left = self.build_node(start, mid);
        let right = self.build_node(start + mid, count - mid);
        self.nodes[id].left = left;
        self.nodes[id].right = right;
        id
    }

    fn query_self_pairs(&self, mut cb: impl FnMut(usize, usize)) {
        if self.nodes.is_empty() {
            return;
        }
        let mut stack = vec![(0usize, 0usize)];
        while let Some((na, nb)) = stack.pop() {
            let a = self.nodes[na];
            let b = self.nodes[nb];
            if !a.overlaps(&b) {
                continue;
            }
            if na == nb {
                if a.left == usize::MAX {
                    for i in 0..a.count {
                        let ti = self.order[a.start + i];
                        for j in (i + 1)..a.count {
                            let tj = self.order[a.start + j];
                            cb(ti.min(tj), ti.max(tj));
                        }
                    }
                } else {
                    stack.push((a.left, a.left));
                    stack.push((a.right, a.right));
                    stack.push((a.left, a.right));
                }
            } else if a.left == usize::MAX && b.left == usize::MAX {
                for &ti in &self.order[a.start..a.start + a.count] {
                    for &tj in &self.order[b.start..b.start + b.count] {
                        cb(ti.min(tj), ti.max(tj));
                    }
                }
            } else if a.left == usize::MAX {
                stack.push((na, b.left));
                stack.push((na, b.right));
            } else if b.left == usize::MAX {
                stack.push((a.left, nb));
                stack.push((a.right, nb));
            } else {
                stack.push((a.left, b.left));
                stack.push((a.left, b.right));
                stack.push((a.right, b.left));
                stack.push((a.right, b.right));
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct BvhNode2 {
    min: [f64; 2],
    max: [f64; 2],
    left: usize,
    right: usize,
    start: usize,
    count: usize,
}

impl BvhNode2 {
    fn overlaps(&self, other: &Self) -> bool {
        self.min[0] <= other.max[0]
            && self.max[0] >= other.min[0]
            && self.min[1] <= other.max[1]
            && self.max[1] >= other.min[1]
    }
}

struct TriBvh2 {
    nodes: Vec<BvhNode2>,
    order: Vec<usize>,
    bounds: Vec<([f64; 2], [f64; 2])>,
}

impl TriBvh2 {
    fn build(polys: &[[[f64; 2]; 3]], valid_indices: &[usize]) -> Self {
        let mut bounds = vec![([0.0; 2], [0.0; 2]); polys.len()];
        for &idx in valid_indices {
            let [a, b, c] = polys[idx];
            bounds[idx] = (
                [a[0].min(b[0]).min(c[0]), a[1].min(b[1]).min(c[1])],
                [a[0].max(b[0]).max(c[0]), a[1].max(b[1]).max(c[1])],
            );
        }
        let order = valid_indices.to_vec();
        let mut bvh = Self {
            nodes: Vec::with_capacity(order.len().max(1) * 2),
            order,
            bounds,
        };
        if !valid_indices.is_empty() {
            bvh.build_node(0, valid_indices.len());
        }
        bvh
    }

    fn build_node(&mut self, start: usize, count: usize) -> usize {
        let mut mn = [f64::INFINITY; 2];
        let mut mx = [f64::NEG_INFINITY; 2];
        let mut cmn = [f64::INFINITY; 2];
        let mut cmx = [f64::NEG_INFINITY; 2];
        for &tid in &self.order[start..start + count] {
            let (bmn, bmx) = self.bounds[tid];
            for k in 0..2 {
                mn[k] = mn[k].min(bmn[k]);
                mx[k] = mx[k].max(bmx[k]);
                let cent = 0.5 * (bmn[k] + bmx[k]);
                cmn[k] = cmn[k].min(cent);
                cmx[k] = cmx[k].max(cent);
            }
        }
        let id = self.nodes.len();
        self.nodes.push(BvhNode2 {
            min: mn,
            max: mx,
            left: usize::MAX,
            right: usize::MAX,
            start,
            count,
        });
        if count <= 4 {
            return id;
        }
        let axis = if (cmx[0] - cmn[0]) >= (cmx[1] - cmn[1]) {
            0
        } else {
            1
        };
        if (cmx[axis] - cmn[axis]) <= 1e-12 {
            return id;
        }
        let mid = count / 2;
        let bounds = &self.bounds;
        self.order[start..start + count].select_nth_unstable_by(mid, |&a, &b| {
            let ca = 0.5 * (bounds[a].0[axis] + bounds[a].1[axis]);
            let cb = 0.5 * (bounds[b].0[axis] + bounds[b].1[axis]);
            ca.total_cmp(&cb).then(a.cmp(&b))
        });
        let left = self.build_node(start, mid);
        let right = self.build_node(start + mid, count - mid);
        self.nodes[id].left = left;
        self.nodes[id].right = right;
        id
    }

    fn query_self_pairs(&self, mut cb: impl FnMut(usize, usize)) {
        if self.nodes.is_empty() {
            return;
        }
        let mut stack = vec![(0usize, 0usize)];
        while let Some((na, nb)) = stack.pop() {
            let a = self.nodes[na];
            let b = self.nodes[nb];
            if !a.overlaps(&b) {
                continue;
            }
            if na == nb {
                if a.left == usize::MAX {
                    for i in 0..a.count {
                        let ti = self.order[a.start + i];
                        for j in (i + 1)..a.count {
                            let tj = self.order[a.start + j];
                            cb(ti.min(tj), ti.max(tj));
                        }
                    }
                } else {
                    stack.push((a.left, a.left));
                    stack.push((a.right, a.right));
                    stack.push((a.left, a.right));
                }
            } else if a.left == usize::MAX && b.left == usize::MAX {
                for &ti in &self.order[a.start..a.start + a.count] {
                    for &tj in &self.order[b.start..b.start + b.count] {
                        cb(ti.min(tj), ti.max(tj));
                    }
                }
            } else if a.left == usize::MAX {
                stack.push((na, b.left));
                stack.push((na, b.right));
            } else if b.left == usize::MAX {
                stack.push((a.left, nb));
                stack.push((a.right, nb));
            } else {
                stack.push((a.left, b.left));
                stack.push((a.left, b.right));
                stack.push((a.right, b.left));
                stack.push((a.right, b.right));
            }
        }
    }
}

fn seg_intersects_tri(u: V, v: V, t0: V, t1: V, t2: V) -> bool {
    let dir = v - u;
    let e1 = t1 - t0;
    let e2 = t2 - t0;
    let pvec = dir.cross(e2);
    let det = e1.dot(pvec);
    if det.abs() <= 1e-12 {
        return false;
    }
    let inv_det = 1.0 / det;
    let tvec = u - t0;
    let b1 = tvec.dot(pvec) * inv_det;
    if !(-1e-6..=1.0 + 1e-6).contains(&b1) {
        return false;
    }
    let qvec = tvec.cross(e1);
    let b2 = dir.dot(qvec) * inv_det;
    if b2 < -1e-6 || b1 + b2 > 1.0 + 1e-6 {
        return false;
    }
    let b0 = 1.0 - b1 - b2;
    let t = e2.dot(qvec) * inv_det;
    (t > 1e-6 && t < 1.0 - 1e-6)
        || ((-1e-6..=1.0 + 1e-6).contains(&t) && b0 > 1e-5 && b1 > 1e-5 && b2 > 1e-5)
}

fn cross2(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

fn poly_area2(poly: &[[f64; 2]]) -> f64 {
    if poly.len() < 3 {
        return 0.0;
    }
    let mut sum = 0.0;
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        sum += a[0] * b[1] - b[0] * a[1];
    }
    0.5 * sum
}

fn ensure_ccw(mut tri: [[f64; 2]; 3]) -> [[f64; 2]; 3] {
    if cross2(tri[0], tri[1], tri[2]) < 0.0 {
        tri.swap(1, 2);
    }
    tri
}

fn tri_overlap_area_2d(a: [[f64; 2]; 3], b: [[f64; 2]; 3]) -> f64 {
    let a = ensure_ccw(a);
    let b = ensure_ccw(b);
    let mut poly = vec![a[0], a[1], a[2]];
    for i in 0..3 {
        if poly.is_empty() {
            return 0.0;
        }
        let e0 = b[i];
        let e1 = b[(i + 1) % 3];
        let mut next = Vec::with_capacity(poly.len() + 2);
        for j in 0..poly.len() {
            let cur = poly[j];
            let prev = poly[(j + poly.len() - 1) % poly.len()];
            let cur_in = cross2(e0, e1, cur) >= -1e-12;
            let prev_in = cross2(e0, e1, prev) >= -1e-12;
            let intersect = |p: [f64; 2], q: [f64; 2]| -> [f64; 2] {
                let dp = cross2(e0, e1, p);
                let dq = cross2(e0, e1, q);
                let denom = dp - dq;
                if denom.abs() <= 1e-15 {
                    p
                } else {
                    let t = (dp / denom).clamp(0.0, 1.0);
                    [p[0] + t * (q[0] - p[0]), p[1] + t * (q[1] - p[1])]
                }
            };
            if cur_in {
                if !prev_in {
                    next.push(intersect(prev, cur));
                }
                next.push(cur);
            } else if prev_in {
                next.push(intersect(prev, cur));
            }
        }
        poly = next;
    }
    poly_area2(&poly).max(0.0)
}

fn tris_intersect_3d(p0: V, p1: V, p2: V, q0: V, q1: V, q2: V) -> bool {
    let nq_raw = (q1 - q0).cross(q2 - q0);
    let nq_len = nq_raw.len();
    let np_raw = (p1 - p0).cross(p2 - p0);
    let np_len = np_raw.len();
    if nq_len <= 1e-12 || np_len <= 1e-12 {
        return false;
    }
    let nq = nq_raw * (1.0 / nq_len);
    let np = np_raw * (1.0 / np_len);
    let dp = [(p0 - q0).dot(nq), (p1 - q0).dot(nq), (p2 - q0).dot(nq)];
    if (dp[0] > 1e-7 && dp[1] > 1e-7 && dp[2] > 1e-7)
        || (dp[0] < -1e-7 && dp[1] < -1e-7 && dp[2] < -1e-7)
    {
        return false;
    }
    let dq = [(q0 - p0).dot(np), (q1 - p0).dot(np), (q2 - p0).dot(np)];
    if (dq[0] > 1e-7 && dq[1] > 1e-7 && dq[2] > 1e-7)
        || (dq[0] < -1e-7 && dq[1] < -1e-7 && dq[2] < -1e-7)
    {
        return false;
    }
    if dp.iter().all(|d| d.abs() <= 1e-6) {
        let [nx, ny, nz] = [nq.0.abs(), nq.1.abs(), nq.2.abs()];
        let proj = |v: V| -> [f64; 2] {
            if nx >= ny && nx >= nz {
                [v.1, v.2]
            } else if ny >= nz {
                [v.0, v.2]
            } else {
                [v.0, v.1]
            }
        };
        let a = [proj(p0), proj(p1), proj(p2)];
        let b = [proj(q0), proj(q1), proj(q2)];
        return tri_overlap_area_2d(a, b) > 1e-9;
    }
    for [u, v] in [[p0, p1], [p1, p2], [p2, p0]] {
        if seg_intersects_tri(u, v, q0, q1, q2) {
            return true;
        }
    }
    for [u, v] in [[q0, q1], [q1, q2], [q2, q0]] {
        if seg_intersects_tri(u, v, p0, p1, p2) {
            return true;
        }
    }
    false
}

fn populate_warnings(h: &mut MeshHealth) {
    h.warnings.clear();
    if h.non_manifold_edges > 0 {
        h.warnings
            .push(format!("non_manifold_edges: {}", h.non_manifold_edges));
    }
    if h.non_manifold_vertices > 0 {
        h.warnings.push(format!(
            "non_manifold_vertices: {}",
            h.non_manifold_vertices
        ));
    }
    if h.boundary_loops > 0 {
        h.warnings
            .push(format!("open_boundary_loops: {}", h.boundary_loops));
    }
    if h.self_intersections > 0 {
        h.warnings
            .push(format!("self_intersections: {}", h.self_intersections));
    }
    if h.degenerate_triangles > 0 {
        h.warnings
            .push(format!("degenerate_triangles: {}", h.degenerate_triangles));
    }
    if h.bad_aspect_triangles > 0 {
        h.warnings.push(format!(
            "sliver_triangles: {} ({:.2}% aspect > 10)",
            h.bad_aspect_triangles, h.bad_aspect_pct
        ));
    }
    if h.triangle_count > 0 && h.min_angle_deg < 5.0 {
        h.warnings
            .push(format!("low_min_angle_deg: {:.2}", h.min_angle_deg));
    }
    if h.has_uv && h.uv_overlap_pct > 0.1 {
        h.warnings
            .push(format!("uv_overlap_pct: {:.2}%", h.uv_overlap_pct));
    }
    if h.has_uv && h.uv_l2_stretch > 2.5 {
        h.warnings
            .push(format!("high_uv_l2_stretch: {:.2}", h.uv_l2_stretch));
    }
    if h.has_uv && h.uv_flipped_triangles > 0 {
        h.warnings
            .push(format!("uv_flipped_triangles: {}", h.uv_flipped_triangles));
    }
}

struct UvHealthStats {
    sum_auv: f64,
    sum_a3d: f64,
    sum_a3d_l2: f64,
    weighted_area_stretch: f64,
    uv_flipped_triangles: usize,
    uv_degenerate_triangles: usize,
    uv_overlap_area: f64,
}

type UvMeshInput<'a> = (&'a [V], &'a [[usize; 3]], &'a [[f64; 2]]);

fn analyze_uv_group(items: &[UvMeshInput<'_>]) -> UvHealthStats {
    let mut polys = vec![];
    let mut tri_auvs = vec![];
    let mut valid_indices = vec![];
    let mut pos_sign = 0usize;
    let mut neg_sign = 0usize;
    let mut uv_deg = 0usize;
    let mut raw_records = vec![];
    let mut sum_a3d = 0.0;
    let mut sum_auv = 0.0;
    let mut sum_a3d_l2 = 0.0;

    for &(p, f, uv) in items {
        for &[i0, i1, i2] in f {
            let p0 = p[i0];
            let p1 = p[i1];
            let p2 = p[i2];
            let a3d = 0.5 * (p1 - p0).cross(p2 - p0).len();
            let u0 = uv[i0];
            let u1 = uv[i1];
            let u2 = uv[i2];
            let du1 = u1[0] - u0[0];
            let dv1 = u1[1] - u0[1];
            let du2 = u2[0] - u0[0];
            let dv2 = u2[1] - u0[1];
            let uv_area2 = du1 * dv2 - du2 * dv1;
            let auv = 0.5 * uv_area2.abs();
            if uv_area2.abs() <= 1e-12 {
                uv_deg += 1;
            } else if uv_area2 > 0.0 {
                pos_sign += 1;
            } else {
                neg_sign += 1;
            }
            if a3d > 1e-12 && auv > 1e-12 {
                let inv = 1.0 / uv_area2;
                let ss = ((p1 - p0) * dv2 - (p2 - p0) * dv1) * inv;
                let st = ((p2 - p0) * du1 - (p1 - p0) * du2) * inv;
                let l2_sq = (0.5 * (ss.dot(ss) + st.dot(st))).min(1e6);
                sum_a3d += a3d;
                sum_auv += auv;
                sum_a3d_l2 += a3d * l2_sq;
                raw_records.push((a3d, auv));
            }
            let tid = polys.len();
            polys.push([u0, u1, u2]);
            tri_auvs.push(auv);
            if auv > 1e-10 {
                valid_indices.push(tid);
            }
        }
    }

    let uv_flipped_triangles = if pos_sign >= neg_sign {
        neg_sign
    } else {
        pos_sign
    };
    let mut weighted_area_stretch = 0.0;
    if sum_a3d > 1e-12 && sum_auv > 1e-12 {
        for (a3d, auv) in raw_records {
            let ratio = ((a3d / sum_a3d) / (auv / sum_auv)).clamp(1e-4, 1e4);
            weighted_area_stretch += a3d * ratio.max(1.0 / ratio);
        }
    }

    let mut overlap_accum = vec![0.0; polys.len()];
    if valid_indices.len() > 1 {
        let bvh = TriBvh2::build(&polys, &valid_indices);
        bvh.query_self_pairs(|i, j| {
            let ov = tri_overlap_area_2d(polys[i], polys[j]);
            if ov > 1e-10 {
                overlap_accum[i] = (overlap_accum[i] + ov).min(tri_auvs[i]);
                overlap_accum[j] = (overlap_accum[j] + ov).min(tri_auvs[j]);
            }
        });
    }
    let uv_overlap_area: f64 = overlap_accum.into_iter().sum::<f64>().min(sum_auv);
    UvHealthStats {
        sum_auv,
        sum_a3d,
        sum_a3d_l2,
        weighted_area_stretch,
        uv_flipped_triangles,
        uv_degenerate_triangles: uv_deg,
        uv_overlap_area,
    }
}

struct GeometryCore {
    health: MeshHealth,
    min_angles_deg: Vec<f64>,
}

fn analyze_geometry_core(
    p: &[V],
    f: &[[usize; 3]],
    uv: Option<&[[f64; 2]]>,
    check_uv_overlap: bool,
) -> GeometryCore {
    let mut h = MeshHealth {
        triangle_count: f.len(),
        vertex_count: p.len(),
        signed_volume: signed_volume(p, f),
        ..Default::default()
    };
    if f.is_empty() || p.is_empty() {
        h.watertight = false;
        return GeometryCore {
            health: h,
            min_angles_deg: vec![],
        };
    }

    // Weld coincident coordinates so split UV/normal seams do not register as open holes.
    let (w, w_count) = welded_vertices(p, f);

    let mut edge_faces = BTreeMap::<(usize, usize), Vec<usize>>::new();
    let mut vert_faces = vec![Vec::<usize>::new(); w_count];
    for (ti, &[a, b, c]) in f.iter().enumerate() {
        let wt = [w[a], w[b], w[c]];
        for v in wt {
            vert_faces[v].push(ti);
        }
        for i in 0..3 {
            let u0 = wt[i];
            let u1 = wt[(i + 1) % 3];
            if u0 != u1 {
                edge_faces
                    .entry((u0.min(u1), u0.max(u1)))
                    .or_default()
                    .push(ti);
            }
        }
    }

    let mut non_manifold_verts = vec![false; w_count];
    let mut boundary_adj = BTreeMap::<usize, Vec<usize>>::new();
    let mut vert_edges: Vec<Vec<(usize, usize)>> = vec![Vec::new(); w_count];
    for (&(u, v), faces) in &edge_faces {
        if faces.len() > 2 {
            h.non_manifold_edges += 1;
            non_manifold_verts[u] = true;
            non_manifold_verts[v] = true;
        } else if faces.len() == 1 {
            h.boundary_edges += 1;
            boundary_adj.entry(u).or_default().push(v);
            boundary_adj.entry(v).or_default().push(u);
        } else if faces.len() == 2 {
            vert_edges[u].push((faces[0], faces[1]));
            vert_edges[v].push((faces[0], faces[1]));
        }
    }

    for (v, inc) in vert_faces.iter().enumerate() {
        if non_manifold_verts[v] || inc.len() <= 1 {
            continue;
        }
        let mut inc_set = BTreeMap::<usize, usize>::new();
        for (local_idx, &fi) in inc.iter().enumerate() {
            inc_set.insert(fi, local_idx);
        }
        let mut adj = vec![Vec::<usize>::new(); inc.len()];
        for &(f0, f1) in &vert_edges[v] {
            if let (Some(&la), Some(&lb)) = (inc_set.get(&f0), inc_set.get(&f1)) {
                adj[la].push(lb);
                adj[lb].push(la);
            }
        }
        let mut seen = vec![false; inc.len()];
        let mut q = VecDeque::new();
        seen[0] = true;
        q.push_back(0usize);
        let mut reached = 0usize;
        while let Some(cur) = q.pop_front() {
            reached += 1;
            for &nxt in &adj[cur] {
                if !seen[nxt] {
                    seen[nxt] = true;
                    q.push_back(nxt);
                }
            }
        }
        if reached < inc.len() {
            non_manifold_verts[v] = true;
        }
    }
    h.non_manifold_vertices = non_manifold_verts.iter().filter(|&&x| x).count();

    let mut visited_boundary = BTreeSet::<usize>::new();
    for &start in boundary_adj.keys() {
        if !visited_boundary.insert(start) {
            continue;
        }
        h.boundary_loops += 1;
        let mut q = VecDeque::new();
        q.push_back(start);
        while let Some(cur) = q.pop_front() {
            if let Some(nbrs) = boundary_adj.get(&cur) {
                for &nxt in nbrs {
                    if visited_boundary.insert(nxt) {
                        q.push_back(nxt);
                    }
                }
            }
        }
    }
    h.watertight = h.boundary_edges == 0 && h.non_manifold_edges == 0 && !f.is_empty();

    let mut min_angles_deg = Vec::with_capacity(f.len());
    let mut sum_min_angle = 0.0;
    let mut deg = vec![false; f.len()];
    for (ti, &[a, b, c]) in f.iter().enumerate() {
        let pa = p[a];
        let pb = p[b];
        let pc = p[c];
        let area2 = (pb - pa).cross(pc - pa).len();
        if area2 <= 1e-12 {
            h.degenerate_triangles += 1;
            deg[ti] = true;
        }
        let angle_deg = tri_min_angle_rad(pa, pb, pc).to_degrees();
        let aspect = tri_aspect_ratio(pa, pb, pc);
        if aspect > 10.0 || !aspect.is_finite() {
            h.bad_aspect_triangles += 1;
        }
        if angle_deg < 5.0 {
            h.angle_histogram.lt_5 += 1;
        } else if angle_deg < 15.0 {
            h.angle_histogram.deg_5_15 += 1;
        } else if angle_deg < 30.0 {
            h.angle_histogram.deg_15_30 += 1;
        } else {
            h.angle_histogram.gte_30 += 1;
        }
        sum_min_angle += angle_deg;
        min_angles_deg.push(angle_deg);
    }

    min_angles_deg.sort_by(f64::total_cmp);
    h.min_angle_deg = min_angles_deg[0];
    let p05_idx =
        ((0.05 * (min_angles_deg.len() - 1) as f64).floor() as usize).min(min_angles_deg.len() - 1);
    h.p05_angle_deg = min_angles_deg[p05_idx];
    h.mean_min_angle_deg = sum_min_angle / min_angles_deg.len() as f64;
    h.bad_aspect_pct = 100.0 * h.bad_aspect_triangles as f64 / f.len() as f64;

    if f.len() > 1 {
        let bvh = TriBvh3::build(p, f);
        let mut tested = 0usize;
        bvh.query_self_pairs(|i, j| {
            if tested >= 500_000 || deg[i] || deg[j] {
                return;
            }
            let ti = f[i];
            let tj = f[j];
            let wi = [w[ti[0]], w[ti[1]], w[ti[2]]];
            let wj = [w[tj[0]], w[tj[1]], w[tj[2]]];
            if wi.iter().any(|u| wj.contains(u)) {
                return;
            }
            tested += 1;
            if tris_intersect_3d(p[ti[0]], p[ti[1]], p[ti[2]], p[tj[0]], p[tj[1]], p[tj[2]]) {
                h.self_intersections += 1;
            }
        });
    }

    if let Some(uvs) = uv
        && uvs.len() == p.len()
    {
        h.has_uv = true;
        if check_uv_overlap {
            let uv_stats = analyze_uv_group(&[(p, f, uvs)]);
            let sum_auv = uv_stats.sum_auv;
            let sum_a3d_uv = uv_stats.sum_a3d;
            let sum_a3d_l2 = uv_stats.sum_a3d_l2;
            let weighted_area_stretch = uv_stats.weighted_area_stretch;
            let uv_overlap_area = uv_stats.uv_overlap_area;
            h.uv_flipped_triangles = uv_stats.uv_flipped_triangles;
            h.uv_degenerate_triangles = uv_stats.uv_degenerate_triangles;
            h.uv_l2_stretch = if sum_a3d_uv > 1e-12 && sum_auv > 1e-12 {
                (sum_a3d_l2 / sum_a3d_uv).sqrt() * (sum_auv / sum_a3d_uv).sqrt()
            } else {
                0.0
            };
            h.uv_area_stretch = if sum_a3d_uv > 1e-12 {
                weighted_area_stretch / sum_a3d_uv
            } else {
                0.0
            };
            h.uv_overlap_pct = if sum_auv > 1e-12 {
                (100.0 * uv_overlap_area / sum_auv).clamp(0.0, 100.0)
            } else {
                0.0
            };
        }
    }

    populate_warnings(&mut h);
    GeometryCore {
        health: h,
        min_angles_deg,
    }
}

#[cfg(test)]
pub fn analyze_geometry(p: &[V], f: &[[usize; 3]], uv: Option<&[[f64; 2]]>) -> MeshHealth {
    analyze_geometry_core(p, f, uv, true).health
}

pub fn analyze_model(m: &Model) -> MeshHealth {
    analyze_model_parts(m, &mut |_, _| {})
}

pub(crate) fn analyze_model_parts(
    m: &Model,
    visit: &mut dyn FnMut(usize, &MeshHealth),
) -> MeshHealth {
    if m.meshes.is_empty() {
        return MeshHealth::default();
    }
    let ws = m.world(&m.rest);
    let mut world_verts = Vec::with_capacity(m.meshes.len());
    let mut uvs: Vec<Option<Vec<[f64; 2]>>> = Vec::with_capacity(m.meshes.len());
    for mesh in &m.meshes {
        let xf = ws[mesh.node];
        let pts: Vec<V> = mesh.verts.iter().map(|&v| xf.pt(v)).collect();
        world_verts.push(pts);
        let uv = mesh
            .uv
            .iter()
            .find(|&&(set, _)| set == 0)
            .and_then(|&(_, acc)| m.uv(acc, mesh.verts.len()).ok());
        uvs.push(uv);
    }

    let mut combined = MeshHealth::default();
    let mut all_angles = vec![];
    let mut sum_min_angle = 0.0;
    let mut any_watertight = true;
    let mut any_non_empty = false;

    for (idx, mesh) in m.meshes.iter().enumerate() {
        let core = analyze_geometry_core(
            &world_verts[idx],
            &mesh.triangles,
            uvs[idx].as_deref(),
            false,
        );
        let h = core.health;
        visit(idx, &h);
        if h.triangle_count > 0 {
            any_non_empty = true;
            any_watertight &= h.watertight;
            combined.min_angle_deg = if combined.triangle_count == 0 {
                h.min_angle_deg
            } else {
                combined.min_angle_deg.min(h.min_angle_deg)
            };
        }
        combined.triangle_count += h.triangle_count;
        combined.vertex_count += h.vertex_count;
        combined.non_manifold_edges += h.non_manifold_edges;
        combined.non_manifold_vertices += h.non_manifold_vertices;
        combined.boundary_edges += h.boundary_edges;
        combined.boundary_loops += h.boundary_loops;
        combined.signed_volume += h.signed_volume;
        combined.self_intersections += h.self_intersections;
        combined.degenerate_triangles += h.degenerate_triangles;
        combined.bad_aspect_triangles += h.bad_aspect_triangles;
        combined.angle_histogram.lt_5 += h.angle_histogram.lt_5;
        combined.angle_histogram.deg_5_15 += h.angle_histogram.deg_5_15;
        combined.angle_histogram.deg_15_30 += h.angle_histogram.deg_15_30;
        combined.angle_histogram.gte_30 += h.angle_histogram.gte_30;
        sum_min_angle += h.mean_min_angle_deg * h.triangle_count as f64;
        all_angles.extend(core.min_angles_deg);
    }

    combined.watertight = any_non_empty && any_watertight;
    if !all_angles.is_empty() {
        all_angles.sort_by(f64::total_cmp);
        combined.min_angle_deg = all_angles[0];
        let p05_idx =
            ((0.05 * (all_angles.len() - 1) as f64).floor() as usize).min(all_angles.len() - 1);
        combined.p05_angle_deg = all_angles[p05_idx];
        combined.mean_min_angle_deg = sum_min_angle / all_angles.len() as f64;
        combined.bad_aspect_pct =
            100.0 * combined.bad_aspect_triangles as f64 / combined.triangle_count as f64;
    }

    // Group UV primitives by material ID so distinct material atlases do not cross-overlap.
    let mut uv_groups = BTreeMap::<Option<usize>, Vec<usize>>::new();
    for (idx, mesh) in m.meshes.iter().enumerate() {
        if uvs[idx].is_some() && !mesh.triangles.is_empty() {
            uv_groups.entry(mesh.material).or_default().push(idx);
        }
    }
    if !uv_groups.is_empty() {
        combined.has_uv = true;
        let mut total_auv = 0.0;
        let mut total_a3d = 0.0;
        let mut total_a3d_l2 = 0.0;
        let mut total_area_stretch = 0.0;
        let mut total_overlap = 0.0;
        for indices in uv_groups.into_values() {
            let slice: Vec<_> = indices
                .into_iter()
                .map(|idx| {
                    (
                        world_verts[idx].as_slice(),
                        m.meshes[idx].triangles.as_slice(),
                        uvs[idx].as_deref().unwrap(),
                    )
                })
                .collect();
            let stats = analyze_uv_group(&slice);
            total_auv += stats.sum_auv;
            total_a3d += stats.sum_a3d;
            total_a3d_l2 += stats.sum_a3d_l2;
            total_area_stretch += stats.weighted_area_stretch;
            total_overlap += stats.uv_overlap_area;
            combined.uv_flipped_triangles += stats.uv_flipped_triangles;
            combined.uv_degenerate_triangles += stats.uv_degenerate_triangles;
        }
        combined.uv_l2_stretch = if total_a3d > 1e-12 && total_auv > 1e-12 {
            (total_a3d_l2 / total_a3d).sqrt() * (total_auv / total_a3d).sqrt()
        } else {
            0.0
        };
        combined.uv_area_stretch = if total_a3d > 1e-12 {
            total_area_stretch / total_a3d
        } else {
            0.0
        };
        combined.uv_overlap_pct = if total_auv > 1e-12 {
            (100.0 * total_overlap / total_auv).clamp(0.0, 100.0)
        } else {
            0.0
        };
    }

    populate_warnings(&mut combined);
    combined
}

impl MeshHealth {
    pub fn to_json(&self) -> J {
        obj([
            ("triangle_count", num(self.triangle_count)),
            ("vertex_count", num(self.vertex_count)),
            ("non_manifold_edges", num(self.non_manifold_edges)),
            ("non_manifold_vertices", num(self.non_manifold_vertices)),
            ("boundary_edges", num(self.boundary_edges)),
            ("boundary_loops", num(self.boundary_loops)),
            ("watertight", J::Bool(self.watertight)),
            ("signed_volume", J::Num(round4(self.signed_volume))),
            ("self_intersections", num(self.self_intersections)),
            ("degenerate_triangles", num(self.degenerate_triangles)),
            ("min_angle_deg", J::Num(round4(self.min_angle_deg))),
            ("p05_angle_deg", J::Num(round4(self.p05_angle_deg))),
            (
                "mean_min_angle_deg",
                J::Num(round4(self.mean_min_angle_deg)),
            ),
            ("bad_aspect_triangles", num(self.bad_aspect_triangles)),
            ("bad_aspect_pct", J::Num(round4(self.bad_aspect_pct))),
            (
                "angle_histogram",
                obj([
                    ("lt_5", num(self.angle_histogram.lt_5)),
                    ("deg_5_15", num(self.angle_histogram.deg_5_15)),
                    ("deg_15_30", num(self.angle_histogram.deg_15_30)),
                    ("gte_30", num(self.angle_histogram.gte_30)),
                ]),
            ),
            ("has_uv", J::Bool(self.has_uv)),
            ("uv_l2_stretch", J::Num(round4(self.uv_l2_stretch))),
            ("uv_area_stretch", J::Num(round4(self.uv_area_stretch))),
            ("uv_flipped_triangles", num(self.uv_flipped_triangles)),
            ("uv_degenerate_triangles", num(self.uv_degenerate_triangles)),
            ("uv_overlap_pct", J::Num(round4(self.uv_overlap_pct))),
            ("warnings", arr(self.warnings.iter().map(|w| st(w)))),
        ])
    }

    pub fn compact_warnings_json(&self) -> Option<J> {
        (!self.warnings.is_empty()).then(|| arr(self.warnings.iter().map(|w| st(w))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clean_box() -> (Vec<V>, Vec<[usize; 3]>, Vec<[f64; 2]>) {
        // 8 unique corners, clean closed box triangulated with well-shaped triangles + non-overlapping quad atlas UVs
        let p = [
            V(-1.0, -1.0, -1.0), // 0
            V(1.0, -1.0, -1.0),  // 1
            V(1.0, 1.0, -1.0),   // 2
            V(-1.0, 1.0, -1.0),  // 3
            V(-1.0, -1.0, 1.0),  // 4
            V(1.0, -1.0, 1.0),   // 5
            V(1.0, 1.0, 1.0),    // 6
            V(-1.0, 1.0, 1.0),   // 7
        ];
        // Split into 24 vertices for clean non-overlapping UV tiles across the 6 faces
        let faces = [
            [0, 3, 2, 1], // -Z
            [4, 5, 6, 7], // +Z
            [0, 1, 5, 4], // -Y
            [3, 7, 6, 2], // +Y
            [0, 4, 7, 3], // -X
            [1, 2, 6, 5], // +X
        ];
        let mut vp = vec![];
        let mut f = vec![];
        let mut uv = vec![];
        for (fi, quad) in faces.iter().enumerate() {
            let col = (fi % 3) as f64;
            let row = (fi / 3) as f64;
            let base = vp.len();
            let u0 = col / 3.0 + 0.02;
            let u1 = (col + 1.0) / 3.0 - 0.02;
            let v0 = row / 2.0 + 0.02;
            let v1 = (row + 1.0) / 2.0 - 0.02;
            vp.push(p[quad[0]]);
            vp.push(p[quad[1]]);
            vp.push(p[quad[2]]);
            vp.push(p[quad[3]]);
            uv.extend([[u0, v0], [u1, v0], [u1, v1], [u0, v1]]);
            f.push([base, base + 1, base + 2]);
            f.push([base, base + 2, base + 3]);
        }
        (vp, f, uv)
    }

    #[test]
    fn clean_box_is_healthy_and_watertight() {
        let (p, f, uv) = clean_box();
        let h = analyze_geometry(&p, &f, Some(&uv));
        assert!(h.watertight);
        assert_eq!(h.non_manifold_edges, 0);
        assert_eq!(h.non_manifold_vertices, 0);
        assert_eq!(h.boundary_loops, 0);
        assert_eq!(h.self_intersections, 0);
        assert_eq!(h.bad_aspect_triangles, 0);
        assert!(h.min_angle_deg >= 40.0);
        assert!((h.signed_volume - 8.0).abs() < 1e-6);
        assert!(
            h.uv_overlap_pct < 1e-4,
            "uv_overlap_pct={}",
            h.uv_overlap_pct
        );
        assert!(h.warnings.is_empty(), "warnings={:?}", h.warnings);
        assert!(h.compact_warnings_json().is_none());
    }

    #[test]
    fn split_seam_can_cross_a_cell_boundary_but_a_real_gap_stays_open() {
        for (gap, expected) in [(f32::EPSILON as f64, 4), (1e-5, 6)] {
            let points = [
                V(0., 0., 0.),
                V(1., 0., 0.),
                V(0., 1., 0.),
                V(1., 0., gap),
                V(0., 0., gap),
                V(1., -1., gap),
            ];
            let h = analyze_geometry(&points, &[[0, 1, 2], [3, 4, 5]], None);
            assert_eq!(h.boundary_edges, expected);
        }
    }

    #[test]
    fn thin_split_box_keeps_real_edges_and_openings_at_different_scales_and_offsets() {
        let (p, f, _) = clean_box();
        for (scale, half_width) in [(0.01, 0.01), (1.0, 0.01), (10.0, 0.01), (1.0, 100.0)] {
            for y in [0.0, 0.00005] {
                let points: Vec<_> = p
                    .iter()
                    .map(|v| {
                        V(half_width * v.0, 0.00004 * v.1, 0.005 * v.2) * scale + V(0.0, y, 0.0)
                    })
                    .collect();
                let closed = analyze_geometry(&points, &f, None);
                assert!(closed.watertight, "{closed:?}");
                let open = analyze_geometry(&points, &f[2..], None);
                assert_eq!((open.boundary_edges, open.non_manifold_edges), (4, 0));
            }
        }
    }

    #[test]
    fn detects_non_manifold_edge_and_sliver_triangle() {
        // 3 triangles sharing edge (0, 1) plus a very thin needle triangle (aspect > 20)
        let p = vec![
            V(0.0, 0.0, 0.0),
            V(10.0, 0.0, 0.0),
            V(5.0, 0.2, 0.0),
            V(5.0, 3.0, 0.0),
            V(5.0, 0.0, 3.0),
        ];
        let f = vec![[0, 1, 2], [0, 1, 3], [0, 1, 4]];
        let h = analyze_geometry(&p, &f, None);
        assert_eq!(h.non_manifold_edges, 1);
        assert_eq!(h.non_manifold_vertices, 2);
        assert!(h.bad_aspect_triangles >= 1);
        assert!(h.min_angle_deg < 5.0);
        assert!(h.compact_warnings_json().is_some());
    }

    #[test]
    fn detects_self_intersecting_tetrahedra() {
        let base = [
            V(-1.0, 0.0, -1.0),
            V(1.0, 0.0, -1.0),
            V(0.0, 0.0, 1.0),
            V(0.0, 1.5, 0.0),
        ];
        let mut p = base.to_vec();
        p.extend(base.into_iter().map(|v| v + V(0.35, 0.0, 0.0)));
        let f = vec![
            [0, 1, 2],
            [0, 3, 1],
            [1, 3, 2],
            [2, 3, 0],
            [4, 5, 6],
            [4, 7, 5],
            [5, 7, 6],
            [6, 7, 4],
        ];
        let h = analyze_geometry(&p, &f, None);
        assert!(h.self_intersections > 0, "expected self intersections");
    }

    #[test]
    fn detects_overlapping_uv_islands() {
        let p = vec![
            V(0.0, 0.0, 0.0),
            V(1.0, 0.0, 0.0),
            V(1.0, 1.0, 0.0),
            V(0.0, 1.0, 0.0),
            V(2.0, 0.0, 0.0),
            V(3.0, 0.0, 0.0),
            V(3.0, 1.0, 0.0),
            V(2.0, 1.0, 0.0),
        ];
        let f = vec![[0, 1, 2], [0, 2, 3], [4, 5, 6], [4, 6, 7]];
        let uv = vec![
            [0.0, 0.0],
            [1.0, 0.0],
            [1.0, 1.0],
            [0.0, 1.0],
            [0.0, 0.0],
            [1.0, 0.0],
            [1.0, 1.0],
            [0.0, 1.0],
        ];
        let h = analyze_geometry(&p, &f, Some(&uv));
        assert!(h.has_uv);
        assert!(
            h.uv_overlap_pct > 99.0,
            "uv_overlap_pct={}",
            h.uv_overlap_pct
        );
    }
}
