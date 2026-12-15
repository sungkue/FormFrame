use crate::{
    R, fail,
    json::*,
    math::{M, V},
    model::{Mesh, Model},
    surface::Surface,
};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    f64::consts::PI,
    path::Path,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum PolishMode {
    Auto,
    EdgeBevel,
    SdfFillet,
}

impl PolishMode {
    fn parse(s: &str) -> R<Self> {
        match s {
            "auto" => Ok(Self::Auto),
            "edge_bevel" => Ok(Self::EdgeBevel),
            "sdf_fillet" => Ok(Self::SdfFillet),
            _ => fail("mesh-polish mode must be auto, edge_bevel, or sdf_fillet"),
        }
    }
    fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::EdgeBevel => "edge_bevel",
            Self::SdfFillet => "sdf_fillet",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum GrooveProfile {
    V,
    U,
    Square,
    Bevel,
}

impl GrooveProfile {
    fn parse(s: &str) -> R<Self> {
        match s {
            "v" => Ok(Self::V),
            "u" => Ok(Self::U),
            "square" => Ok(Self::Square),
            "bevel" => Ok(Self::Bevel),
            _ => fail("groove profile must be v, u, square, or bevel"),
        }
    }
    fn eval(self, u: f64) -> f64 {
        let u = u.clamp(0.0, 1.0);
        match self {
            Self::V => 1.0 - u,
            Self::U => 0.5 * (1.0 + (u * PI).cos()),
            Self::Square => {
                if u < 0.78 {
                    1.0
                } else {
                    ((1.0 - u) / 0.22).clamp(0.0, 1.0)
                }
            }
            Self::Bevel => {
                if u < 0.5 {
                    1.0
                } else {
                    (2.0 * (1.0 - u)).clamp(0.0, 1.0)
                }
            }
        }
    }
}

#[derive(Clone)]
pub(crate) enum GrooveKind {
    PlaneRing {
        point: V,
        normal: V,
    },
    CollarGroove {
        center: V,
        axis: V,
        radius: Option<f64>,
        radius_tol: Option<f64>,
    },
    LineGroove {
        start: V,
        end: V,
    },
}

#[derive(Clone)]
pub(crate) struct GrooveSpec {
    pub(crate) kind: GrooveKind,
    pub(crate) part_pattern: Option<String>,
    pub(crate) width: f64,
    pub(crate) depth: f64,
    pub(crate) profile: GrooveProfile,
}

impl GrooveSpec {
    fn to_local(&self, xf: M) -> Self {
        let map_pt = |p: V| xf.inv_dir(p - xf.1);
        let map_dir = |d: V| {
            let v = xf.inv_dir(d);
            if v.len() > 1e-12 { v.unit() } else { V::Y }
        };
        let scale_len = {
            let s0 = xf.0[0].len();
            let s1 = xf.0[1].len();
            let s2 = xf.0[2].len();
            ((s0 + s1 + s2) / 3.0).max(1e-6)
        };
        let kind = match &self.kind {
            GrooveKind::PlaneRing { point, normal } => GrooveKind::PlaneRing {
                point: map_pt(*point),
                normal: map_dir(*normal),
            },
            GrooveKind::CollarGroove {
                center,
                axis,
                radius,
                radius_tol,
            } => GrooveKind::CollarGroove {
                center: map_pt(*center),
                axis: map_dir(*axis),
                radius: radius.map(|r| r / scale_len),
                radius_tol: radius_tol.map(|t| t / scale_len),
            },
            GrooveKind::LineGroove { start, end } => GrooveKind::LineGroove {
                start: map_pt(*start),
                end: map_pt(*end),
            },
        };
        Self {
            kind,
            part_pattern: self.part_pattern.clone(),
            width: self.width / scale_len,
            depth: self.depth / scale_len,
            profile: self.profile,
        }
    }

    fn distance(&self, p: V) -> f64 {
        match &self.kind {
            GrooveKind::PlaneRing { point, normal } => (p - *point).dot(*normal).abs(),
            GrooveKind::CollarGroove {
                center,
                axis,
                radius,
                radius_tol,
            } => {
                let d_vec = p - *center;
                let axial = d_vec.dot(*axis).abs();
                if let Some(r_target) = radius {
                    let radial_vec = d_vec - *axis * d_vec.dot(*axis);
                    let r_actual = radial_vec.len();
                    let tol = radius_tol.unwrap_or(self.width * 2.5).max(self.width);
                    let r_excess = ((r_actual - r_target).abs() - tol).max(0.0);
                    (axial * axial + r_excess * r_excess).sqrt()
                } else {
                    axial
                }
            }
            GrooveKind::LineGroove { start, end } => {
                let ab = *end - *start;
                let ab2 = ab.dot(ab);
                if ab2 < 1e-18 {
                    (p - *start).len()
                } else {
                    let t = ((p - *start).dot(ab) / ab2).clamp(0.0, 1.0);
                    (p - (*start + ab * t)).len()
                }
            }
        }
    }

    fn displacement_at(&self, p: V) -> f64 {
        let half = (self.width * 0.5).max(1e-6);
        let d = self.distance(p);
        if d >= half {
            0.0
        } else {
            self.depth * self.profile.eval(d / half)
        }
    }
}

struct PartRule {
    pattern: String,
    mode: Option<PolishMode>,
    bevel_radius: Option<f64>,
    segments: Option<usize>,
    angle_deg: Option<f64>,
    preserve_sharp: bool,
}

fn glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let t: Vec<char> = text.to_lowercase().chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star = None;
    let mut match_ti = 0usize;
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            match_ti = ti;
            pi += 1;
        } else if let Some(sp) = star {
            pi = sp + 1;
            match_ti += 1;
            ti = match_ti;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

fn match_labels(pattern: &str, labels: &[&str]) -> bool {
    labels.iter().any(|l| {
        !l.is_empty()
            && (glob_match(pattern, l) || l.to_lowercase().contains(&pattern.to_lowercase()))
    })
}

fn bounds_of(pts: &[V]) -> (V, V, f64) {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for p in pts {
        for (k, x) in p.a().into_iter().enumerate() {
            lo[k] = lo[k].min(x);
            hi[k] = hi[k].max(x);
        }
    }
    let lo_v = V::from(lo);
    let hi_v = V::from(hi);
    let diag = if lo[0].is_finite() {
        (hi_v - lo_v).len().max(1e-4)
    } else {
        1.0
    };
    (lo_v, hi_v, diag)
}

fn quantize(p: V, scale: f64) -> [i64; 3] {
    let q = |x: f64| (x * scale).clamp(-9e15, 9e15).round() as i64;
    [q(p.0), q(p.1), q(p.2)]
}

#[derive(Clone)]
pub(crate) struct TriMesh {
    pub(crate) pos: Vec<V>,
    pub(crate) tris: Vec<[usize; 3]>,
}

fn weld_positions(verts: &[V], triangles: &[[usize; 3]]) -> TriMesh {
    let (_, _, diag) = bounds_of(verts);
    let scale = 1e5 / diag.max(1e-5);
    let mut map = BTreeMap::<[i64; 3], usize>::new();
    let mut pos = Vec::new();
    let mut remap = Vec::with_capacity(verts.len());
    for &p in verts {
        let k = quantize(p, scale);
        let id = *map.entry(k).or_insert_with(|| {
            let next = pos.len();
            pos.push(p);
            next
        });
        remap.push(id);
    }
    let mut tris = Vec::with_capacity(triangles.len());
    for &[a, b, c] in triangles {
        let ra = remap[a];
        let rb = remap[b];
        let rc = remap[c];
        if ra == rb || rb == rc || rc == ra {
            continue;
        }
        let cross = (pos[rb] - pos[ra]).cross(pos[rc] - pos[ra]);
        if cross.len() <= 1e-14 {
            continue;
        }
        tris.push([ra, rb, rc]);
    }
    TriMesh { pos, tris }
}

struct ManifoldCheck {
    watertight: bool,
    multi_shell: bool,
    sharp_edge_count: usize,
}

fn inspect_topology(tm: &TriMesh, angle_deg: f64) -> ManifoldCheck {
    let mut edge_faces = BTreeMap::<(usize, usize), Vec<usize>>::new();
    let mut normals = Vec::with_capacity(tm.tris.len());
    for (ti, &[a, b, c]) in tm.tris.iter().enumerate() {
        let n = (tm.pos[b] - tm.pos[a]).cross(tm.pos[c] - tm.pos[a]);
        let l = n.len();
        normals.push(if l > 1e-15 { n * (1.0 / l) } else { V::Y });
        for (u, v) in [(a, b), (b, c), (c, a)] {
            edge_faces.entry((u.min(v), u.max(v))).or_default().push(ti);
        }
    }
    let mut adj = vec![Vec::new(); tm.tris.len()];
    let mut watertight = !edge_faces.is_empty();
    let mut sharp_edge_count = 0usize;
    for fs in edge_faces.values() {
        if fs.len() != 2 {
            watertight = false;
            continue;
        }
        let (f0, f1) = (fs[0], fs[1]);
        adj[f0].push(f1);
        adj[f1].push(f0);
        let d = normals[f0]
            .dot(normals[f1])
            .clamp(-1.0, 1.0)
            .acos()
            .to_degrees();
        if d >= angle_deg {
            sharp_edge_count += 1;
        }
    }
    let mut seen = vec![false; tm.tris.len()];
    let mut shells = 0usize;
    for s in 0..tm.tris.len() {
        if seen[s] {
            continue;
        }
        shells += 1;
        let mut q = VecDeque::new();
        seen[s] = true;
        q.push_back(s);
        while let Some(cur) = q.pop_front() {
            for &nxt in &adj[cur] {
                if !seen[nxt] {
                    seen[nxt] = true;
                    q.push_back(nxt);
                }
            }
        }
    }
    ManifoldCheck {
        watertight,
        multi_shell: shells > 1,
        sharp_edge_count,
    }
}

fn tri_normal(pos: &[V], t: [usize; 3]) -> V {
    let n = (pos[t[1]] - pos[t[0]]).cross(pos[t[2]] - pos[t[0]]);
    let l = n.len();
    if l > 1e-16 { n * (1.0 / l) } else { V::Y }
}

fn tri_area(pos: &[V], t: [usize; 3]) -> f64 {
    0.5 * (pos[t[1]] - pos[t[0]]).cross(pos[t[2]] - pos[t[0]]).len()
}

/// Solve 3x3 linear system A * x = b via partial-pivoted Gaussian elimination.
/// Returns None if matrix is singular (det ~ 0).
fn solve_3x3(mut a: [[f64; 3]; 3], mut b: [f64; 3]) -> Option<[f64; 3]> {
    for col in 0..3 {
        let mut piv = col;
        let mut best = a[col][col].abs();
        for (r, row) in a.iter().enumerate().skip(col + 1) {
            if row[col].abs() > best {
                best = row[col].abs();
                piv = r;
            }
        }
        if best < 1e-10 {
            return None;
        }
        if piv != col {
            a.swap(col, piv);
            b.swap(col, piv);
        }
        let inv = 1.0 / a[col][col];
        for r in col + 1..3 {
            let f = a[r][col] * inv;
            for c in col..3 {
                a[r][c] -= f * a[col][c];
            }
            b[r] -= f * b[col];
        }
    }
    let mut x = [0.0; 3];
    for r in (0..3).rev() {
        let mut s = b[r];
        for c in r + 1..3 {
            s -= a[r][c] * x[c];
        }
        x[r] = s / a[r][r];
    }
    if x.iter().all(|v| v.is_finite()) {
        Some(x)
    } else {
        None
    }
}

/// Returns the beveled mesh and the offset applied to each sharp edge (local units).
fn edge_bevel_manifold(
    tm: &TriMesh,
    angle_deg: f64,
    bevel_radius: f64,
    span_fraction: f64,
    segments: usize,
    min_groove_w: f64,
) -> Option<(TriMesh, Vec<f64>)> {
    if tm.tris.is_empty() {
        return None;
    }
    // Map directed half-edges (a, b) -> (tri, opp_v)
    let mut dir_edge = BTreeMap::<(usize, usize), usize>::new();
    for (ti, &[a, b, c]) in tm.tris.iter().enumerate() {
        for (u, v) in [(a, b), (b, c), (c, a)] {
            if dir_edge.insert((u, v), ti).is_some() {
                return None; // non-manifold oriented edge
            }
        }
    }
    for &(u, v) in dir_edge.keys() {
        if !dir_edge.contains_key(&(v, u)) {
            return None; // open boundary
        }
    }

    let tri_n: Vec<V> = tm.tris.iter().map(|&t| tri_normal(&tm.pos, t)).collect();
    let tri_a: Vec<f64> = tm.tris.iter().map(|&t| tri_area(&tm.pos, t)).collect();

    // Collect undirected sharp edges and assign edge offsets clamped locally
    #[derive(Clone)]
    struct SharpEdge {
        u: usize,
        v: usize,
        t_uv: usize, // triangle with directed (u -> v)
        t_vu: usize, // triangle with directed (v -> u)
        offset: f64,
        dihedral_rad: f64,
        long_segs: usize,
    }
    let mut sharp_map = BTreeMap::<(usize, usize), usize>::new();
    let mut sharp_edges = Vec::<SharpEdge>::new();

    // First compute incident minimum edge length per vertex to safely bound miter/inset on narrow ribs
    let mut vert_min_edge = vec![f64::INFINITY; tm.pos.len()];
    for &(u, v) in dir_edge.keys() {
        if u < v {
            let l = (tm.pos[v] - tm.pos[u]).len();
            vert_min_edge[u] = vert_min_edge[u].min(l);
            vert_min_edge[v] = vert_min_edge[v].min(l);
        }
    }

    for (&(u, v), &t_uv) in &dir_edge {
        if u >= v {
            continue;
        }
        let t_vu = dir_edge[&(v, u)];
        let dihedral_rad = tri_n[t_uv].dot(tri_n[t_vu]).clamp(-1.0, 1.0).acos();
        let dihedral_deg = dihedral_rad.to_degrees();
        if dihedral_deg < angle_deg {
            continue;
        }
        // Check local span along faces on both sides so bevel stays comfortably inside smallest local face span
        let span_cap = vert_min_edge[u].min(vert_min_edge[v]) * span_fraction;
        let offset = bevel_radius.min(span_cap).max(1e-6);
        let strip_w = ((offset * dihedral_rad.max(0.2)) / segments.max(1) as f64).max(1e-5);
        let elen = (tm.pos[v] - tm.pos[u]).len();
        let mut long_segs = ((elen / (strip_w * 6.0)).ceil() as usize).clamp(1, 128);
        if min_groove_w.is_finite() {
            let g_segs = ((elen / (min_groove_w * 3.0)).ceil() as usize).clamp(1, 20);
            long_segs = long_segs.max(g_segs);
        }
        let id = sharp_edges.len();
        sharp_map.insert((u, v), id);
        sharp_edges.push(SharpEdge {
            u,
            v,
            t_uv,
            t_vu,
            offset,
            dihedral_rad,
            long_segs,
        });
    }

    if sharp_edges.is_empty() {
        return Some((tm.clone(), Vec::new()));
    }
    let offsets: Vec<f64> = sharp_edges.iter().map(|e| e.offset).collect();

    // Build incident triangle list per vertex v
    let mut vert_tris = vec![Vec::<usize>::new(); tm.pos.len()];
    for (ti, &t) in tm.tris.iter().enumerate() {
        for v in t {
            vert_tris[v].push(ti);
        }
    }

    // Helper: inside triangle `ti` containing `v`, return (next_v, prev_v) in CCW order around `ti`.
    let tri_neighbors = |ti: usize, v: usize| -> (usize, usize) {
        let [a, b, c] = tm.tris[ti];
        if a == v {
            (b, c)
        } else if b == v {
            (c, a)
        } else {
            (a, b)
        }
    };

    // Around vertex v, walk the cyclic triangle fan (CCW looking from outside normal):
    // From triangle ti, outgoing edge is (v -> next), twin is across (v -> next) or (next -> v)?
    // Directed edge of ti incident to v are outgoing (v -> next) and incoming (prev -> v).
    // Twin of outgoing edge (v -> next) belongs to next_tri using directed edge (next -> v), whose outgoing from v is that edge! Wait: in CCW around v:
    // Incoming edge (prev -> v) twin is (v -> prev) on the CCW-previous triangle.
    // Let's trace carefully:
    // Triangle T0 = [v, next, prev]: outgoing from v is (v -> next), incoming is (prev -> v).
    // Next triangle across (v -> next) has directed edge (next -> v), so in that triangle T1 = [next, v, prev1],
    // relative to v its vertices are [v, prev1, next]: prev1 is T1's next vertex, next is T1's prev vertex!
    // Yes! Advancing to `dir_edge[&(next, v)]` cycles around v cleanly!
    let mut tri_corner_sector = vec![[usize::MAX; 3]; tm.tris.len()];
    let mut sector_positions = Vec::<V>::new();
    // Pre-existing unsplit vertex indices stay 1:1? No, we build brand new vertex pool so everything is clean.

    #[derive(Clone)]
    struct VertexCorner {
        sharp_count: usize,
        // Consecutive sectors in cyclic fan around v: sectors[k] lies between boundary sharp edge k and k+1
        sector_vids: Vec<usize>,
    }
    let mut v_corners = vec![None::<VertexCorner>; tm.pos.len()];

    for v in 0..tm.pos.len() {
        let Some(&start_tri) = vert_tris[v].first() else {
            continue;
        };
        let mut ring_tris = Vec::with_capacity(vert_tris[v].len());
        let mut cur_tri = start_tri;
        loop {
            ring_tris.push(cur_tri);
            let (next_v, _) = tri_neighbors(cur_tri, v);
            cur_tri = dir_edge[&(next_v, v)];
            if cur_tri == start_tri {
                break;
            }
            if ring_tris.len() > vert_tris[v].len() + 2 {
                return None; // pinch/non-manifold vertex fan
            }
        }
        if ring_tris.len() != vert_tris[v].len() {
            return None; // multiple disjoint umbrellas (pinch vertex)
        }

        // Boundaries before each ring_tris[k]: incoming edge `(prev -> v)` where prev = prev_v of ring_tris[k], which equals next_v of ring_tris[k-1].
        let r = ring_tris.len();
        let mut edge_nbr = vec![0usize; r];
        let mut sharp_indices = Vec::new();
        for k in 0..r {
            let ti = ring_tris[k];
            let (_, prev_v) = tri_neighbors(ti, v);
            let key = (v.min(prev_v), v.max(prev_v));
            edge_nbr[k] = prev_v;
            if sharp_map.contains_key(&key) {
                sharp_indices.push(k);
            }
        }

        if sharp_indices.is_empty() {
            let vid = sector_positions.len();
            sector_positions.push(tm.pos[v]);
            for &ti in &ring_tris {
                let slot = tm.tris[ti].iter().position(|&x| x == v).unwrap();
                tri_corner_sector[ti][slot] = vid;
            }
            v_corners[v] = Some(VertexCorner {
                sharp_count: 0,
                sector_vids: vec![vid],
            });
            continue;
        }

        if sharp_indices.len() == 1 {
            // Single terminating sharp crease at vertex v: taper bevel offset to 0 at v to avoid topological cracks.
            let vid = sector_positions.len();
            sector_positions.push(tm.pos[v]);
            for &ti in &ring_tris {
                let slot = tm.tris[ti].iter().position(|&x| x == v).unwrap();
                tri_corner_sector[ti][slot] = vid;
            }
            v_corners[v] = Some(VertexCorner {
                sharp_count: 1,
                sector_vids: vec![vid],
            });
            continue;
        }

        // Partition ring_tris at sharp_indices into K sectors
        let k_cnt = sharp_indices.len();
        let mut sector_vids = Vec::with_capacity(k_cnt);
        for si in 0..k_cnt {
            let start_idx = sharp_indices[si];
            let end_idx = sharp_indices[(si + 1) % k_cnt];
            let mut tris_in_sec = Vec::new();
            let mut idx = start_idx;
            loop {
                tris_in_sec.push(ring_tris[idx]);
                idx = (idx + 1) % r;
                if idx == end_idx {
                    break;
                }
            }

            // Compute sector inset displacement dx relative to tm.pos[v]
            let left_nbr = edge_nbr[start_idx];
            let right_nbr = edge_nbr[end_idx];
            let eid_l = sharp_map[&(v.min(left_nbr), v.max(left_nbr))];
            let eid_r = sharp_map[&(v.min(right_nbr), v.max(right_nbr))];
            let d_l = sharp_edges[eid_l].offset;
            let d_r = sharp_edges[eid_r].offset;

            // Mean weighted normal of sector
            let mut n_sec = V::default();
            for &ti in &tris_in_sec {
                n_sec = n_sec + tri_n[ti] * tri_a[ti].max(1e-12);
            }
            let n_sec = if n_sec.len() > 1e-15 {
                n_sec.unit()
            } else {
                tri_n[tris_in_sec[0]]
            };

            // Left boundary edge tri is tris_in_sec[0]; incoming edge is (left_nbr -> v), so inward tangent is N_left x (v - left_nbr)
            // Wait: in CCW triangle [v, ..., left_nbr], edge (left_nbr -> v) goes INTO v; inward direction into triangle lies along n x edge_dir!
            let t_first = tris_in_sec[0];
            let n_first = tri_n[t_first];
            let e_dir_l = (tm.pos[v] - tm.pos[left_nbr]).unit();
            let t_in_l = n_first.cross(e_dir_l).unit();

            // Right boundary edge tri is tris_in_sec.last(); outgoing edge from v to right_nbr is (v -> right_nbr), inward tangent is n_last x (right_nbr - v)
            let t_last = *tris_in_sec.last().unwrap();
            let n_last = tri_n[t_last];
            let e_dir_r = (tm.pos[right_nbr] - tm.pos[v]).unit();
            let t_in_r = n_last.cross(e_dir_r).unit();

            // Determine if sector spans multiple significantly tilted planes (like a cylinder side wall between two vertical facets)
            let max_internal_tilt = tris_in_sec
                .iter()
                .map(|&ti| n_sec.dot(tri_n[ti]).clamp(-1.0, 1.0).acos().to_degrees())
                .fold(0.0, f64::max);

            let dx = if max_internal_tilt > 1.5 && tris_in_sec.len() >= 2 {
                // Cylinder/cone curved sector: keep point on BOTH extreme planes n_first & n_last (their seam intersection),
                // shifted inward along the seam direction by average offset projected!
                let t_avg = (t_in_l + t_in_r).unit();
                let d_avg = 0.5 * (d_l + d_r);
                let mat = [n_first.a(), n_last.a(), t_avg.a()];
                let rhs = [0.0, 0.0, d_avg];
                solve_3x3(mat, rhs)
                    .map(V::from)
                    .unwrap_or_else(|| t_avg * d_avg)
            } else {
                // Single planar sector: stay on plane n_sec and satisfy both inward edge offsets t_in_l · dx = d_l, t_in_r · dx = d_r
                let mat = [n_sec.a(), t_in_l.a(), t_in_r.a()];
                let rhs = [0.0, d_l, d_r];
                solve_3x3(mat, rhs).map(V::from).unwrap_or_else(|| {
                    let t_avg = t_in_l + t_in_r;
                    let len = t_avg.len();
                    if len > 1e-8 {
                        t_avg * (0.5 * (d_l + d_r) / len)
                    } else {
                        t_in_l * d_l
                    }
                })
            };

            // Clamp miter magnitude to prevent extreme spikes on acute angles
            let max_miter = (d_l.max(d_r) * 1.8).min(vert_min_edge[v] * 0.42);
            let dx_clamped = if dx.len() > max_miter && dx.len() > 1e-12 {
                dx * (max_miter / dx.len())
            } else {
                dx
            };
            // Re-project onto n_sec if nearly planar to guarantee crisp flatness
            let dx_final = if max_internal_tilt <= 1.5 {
                dx_clamped - n_sec * dx_clamped.dot(n_sec)
            } else {
                dx_clamped
            };

            let q_pos = tm.pos[v] + dx_final;
            let vid = sector_positions.len();
            sector_positions.push(q_pos);
            for &ti in &tris_in_sec {
                let slot = tm.tris[ti].iter().position(|&x| x == v).unwrap();
                tri_corner_sector[ti][slot] = vid;
            }
            sector_vids.push(vid);
        }

        v_corners[v] = Some(VertexCorner {
            sharp_count: k_cnt,
            sector_vids,
        });
    }

    // Build shared rational circular bevel arcs for every sharp sector boundary around every vertex
    // Key: (v, min(vid_a, vid_b), max(vid_a, vid_b)) -> Vec<usize> ordered from vid_a .. vid_b (length = segments + 1)
    let mut corner_arcs = BTreeMap::<(usize, usize, usize), Vec<usize>>::new();
    let get_or_create_arc = |v: usize,
                             vid_a: usize,
                             vid_b: usize,
                             theta_rad: f64,
                             pos: &mut Vec<V>,
                             arcs: &mut BTreeMap<(usize, usize, usize), Vec<usize>>|
     -> Vec<usize> {
        let lo = vid_a.min(vid_b);
        let hi = vid_a.max(vid_b);
        let forward = vid_a <= vid_b;
        let stored = arcs.entry((v, lo, hi)).or_insert_with(|| {
            if lo == hi {
                return vec![lo; segments + 1];
            }
            let qa = pos[lo];
            let qb = pos[hi];
            let pv = tm.pos[v];
            let w = (0.5 * theta_rad).cos().clamp(0.15, 0.99);
            let mut pts = Vec::with_capacity(segments + 1);
            pts.push(lo);
            for s in 1..segments {
                let t = s as f64 / segments as f64;
                let omt = 1.0 - t;
                let w0 = omt * omt;
                let w1 = 2.0 * w * omt * t;
                let w2 = t * t;
                let p = (qa * w0 + pv * w1 + qb * w2) * (1.0 / (w0 + w1 + w2));
                let id = pos.len();
                pos.push(p);
                pts.push(id);
            }
            pts.push(hi);
            pts
        });
        if forward {
            stored.clone()
        } else {
            stored.iter().copied().rev().collect()
        }
    };

    let mut out_tris = Vec::<[usize; 3]>::new();

    // Emit edge bevel strips along each sharp edge, storing longitudinal subdivided vertices along each side
    // edge_side_chains[(tri_idx, a, b)] = Vec<usize> from inset(a) .. inset(b)
    let mut edge_chains = BTreeMap::<(usize, usize, usize), Vec<usize>>::new();

    for se in &sharp_edges {
        let u = se.u;
        let v = se.v;
        // t_uv has directed (u -> v); t_vu has directed (v -> u)
        let u_slot_uv = tm.tris[se.t_uv].iter().position(|&x| x == u).unwrap();
        let v_slot_uv = tm.tris[se.t_uv].iter().position(|&x| x == v).unwrap();
        let v_slot_vu = tm.tris[se.t_vu].iter().position(|&x| x == v).unwrap();
        let u_slot_vu = tm.tris[se.t_vu].iter().position(|&x| x == u).unwrap();

        let qu_uv = tri_corner_sector[se.t_uv][u_slot_uv];
        let qv_uv = tri_corner_sector[se.t_uv][v_slot_uv];
        let qu_vu = tri_corner_sector[se.t_vu][u_slot_vu];
        let qv_vu = tri_corner_sector[se.t_vu][v_slot_vu];

        let arc_u = get_or_create_arc(
            u,
            qu_uv,
            qu_vu,
            se.dihedral_rad,
            &mut sector_positions,
            &mut corner_arcs,
        );
        let arc_v = get_or_create_arc(
            v,
            qv_uv,
            qv_vu,
            se.dihedral_rad,
            &mut sector_positions,
            &mut corner_arcs,
        );

        let k_long = se.long_segs;
        let mut grid = vec![vec![0usize; segments + 1]; k_long + 1];
        grid[0] = arc_u.clone();
        grid[k_long] = arc_v.clone();

        for (i, row) in grid.iter_mut().enumerate().take(k_long).skip(1) {
            let t = i as f64 / k_long as f64;
            for s in 0..=segments {
                let p = sector_positions[arc_u[s]].lerp(sector_positions[arc_v[s]], t);
                let id = sector_positions.len();
                sector_positions.push(p);
                row[s] = id;
            }
        }

        // Save longitudinal chains for both t_uv (from qu_uv to qv_uv -> s=0) and t_vu (from qv_vu to qu_vu -> s=segments reversed)
        let chain_uv: Vec<usize> = (0..=k_long).map(|i| grid[i][0]).collect();
        let chain_vu: Vec<usize> = (0..=k_long).rev().map(|i| grid[i][segments]).collect();
        edge_chains.insert((se.t_uv, u, v), chain_uv);
        edge_chains.insert((se.t_vu, v, u), chain_vu);

        // Emit quads between grid[i][s] -> grid[i+1][s] -> grid[i+1][s+1] -> grid[i][s+1]
        // Check outward winding against outward bevel normal!
        let exp_mid_n = (tri_n[se.t_uv] + tri_n[se.t_vu]).unit();
        for i in 0..k_long {
            for s in 0..segments {
                let p00 = grid[i][s];
                let p10 = grid[i + 1][s];
                let p11 = grid[i + 1][s + 1];
                let p01 = grid[i][s + 1];
                if p00 == p01 && p10 == p11 {
                    continue;
                }
                if p00 == p01 {
                    let tri = [p00, p10, p11];
                    let tri = if tri_normal(&sector_positions, tri).dot(exp_mid_n) >= 0.0 {
                        tri
                    } else {
                        [tri[0], tri[2], tri[1]]
                    };
                    out_tris.push(tri);
                } else if p10 == p11 {
                    let tri = [p00, p10, p01];
                    let tri = if tri_normal(&sector_positions, tri).dot(exp_mid_n) >= 0.0 {
                        tri
                    } else {
                        [tri[0], tri[2], tri[1]]
                    };
                    out_tris.push(tri);
                } else {
                    // Check diagonal alignment with exp_mid_n: on t_uv (u->v), inward into t_uv is to left of (u->v),
                    // so going from qu_uv (s=0) toward qu_vu (s=segments) goes across the edge RIGHTWARD relative to (u->v)!
                    // Wait: (u->v) x t_uv_normal points OUTWARD across edge toward t_vu!
                    // Thus [p00, p01, p11] has cross (p01-p00) x (p11-p00) ~ (across) x (along u->v) -> Wait: better verify orientation explicitly with dot(exp_mid_n)!
                    let t1 = [p00, p01, p11];
                    let t2 = [p00, p11, p10];
                    if tri_normal(&sector_positions, t1).dot(exp_mid_n) >= 0.0 {
                        out_tris.push(t1);
                        out_tris.push(t2);
                    } else {
                        out_tris.push([p00, p11, p01]);
                        out_tris.push([p00, p10, p11]);
                    }
                }
            }
        }
    }

    // Emit watertight spherical/rounded corner patches at vertices with K >= 3 sharp edges
    for (v, corner_opt) in v_corners.iter().enumerate() {
        let Some(corner) = corner_opt else {
            continue;
        };
        if corner.sharp_count < 3 {
            continue;
        }
        let k_cnt = corner.sharp_count;
        // Trace closed boundary loop around v using corner_arcs between consecutive sector_vids
        let mut loop_vids = Vec::with_capacity(k_cnt * segments);
        for c in 0..k_cnt {
            let va = corner.sector_vids[c];
            let vb = corner.sector_vids[(c + 1) % k_cnt];
            let arc =
                get_or_create_arc(v, va, vb, PI * 0.5, &mut sector_positions, &mut corner_arcs);
            loop_vids.extend(&arc[..arc.len() - 1]);
        }
        // Compute expected outward normal at vertex v from area-weighted incident face normals
        // (falls back to pv - c_loop only if incident normals cancel).
        let mut avg_n = V::default();
        for &ti in &vert_tris[v] {
            avg_n = avg_n + tri_n[ti] * tri_a[ti].max(1e-12);
        }
        let pv = tm.pos[v];
        let mut loop_sum = V::default();
        for &id in &loop_vids {
            loop_sum = loop_sum + sector_positions[id];
        }
        let c_loop = loop_sum * (1.0 / loop_vids.len() as f64);
        let to_pv = pv - c_loop;
        let n_out = if avg_n.len() > 1e-12 {
            avg_n.unit()
        } else if to_pv.len() > 1e-12 {
            to_pv.unit()
        } else {
            V::Y
        };
        // Place corner apex on spherical bevel cap (~70% toward c_loop from pv)
        let apex_pos = pv + (c_loop - pv) * 0.70;
        let apex_id = sector_positions.len();
        sector_positions.push(apex_pos);

        let n_ring = loop_vids.len();
        if segments <= 1 {
            for i in 0..n_ring {
                let a = loop_vids[i];
                let b = loop_vids[(i + 1) % n_ring];
                if a == b {
                    continue;
                }
                let tri = if tri_normal(&sector_positions, [a, b, apex_id]).dot(n_out) >= 0.0 {
                    [a, b, apex_id]
                } else {
                    [b, a, apex_id]
                };
                out_tris.push(tri);
            }
        } else {
            // One inner ring halfway along rounded dome toward apex for smooth catchlight transitions
            let mut inner_ring = Vec::with_capacity(n_ring);
            for &id in &loop_vids {
                let p = sector_positions[id].lerp(apex_pos, 0.52) + to_pv * 0.14;
                let nid = sector_positions.len();
                sector_positions.push(p);
                inner_ring.push(nid);
            }
            for i in 0..n_ring {
                let a0 = loop_vids[i];
                let b0 = loop_vids[(i + 1) % n_ring];
                let a1 = inner_ring[i];
                let b1 = inner_ring[(i + 1) % n_ring];
                if a0 != b0 {
                    let t1 = if tri_normal(&sector_positions, [a0, b0, b1]).dot(n_out) >= 0.0 {
                        [a0, b0, b1]
                    } else {
                        [b0, a0, b1]
                    };
                    let t2 = if tri_normal(&sector_positions, [a0, b1, a1]).dot(n_out) >= 0.0 {
                        [a0, b1, a1]
                    } else {
                        [a0, a1, b1]
                    };
                    out_tris.push(t1);
                    out_tris.push(t2);
                }
                let t3 = if tri_normal(&sector_positions, [a1, b1, apex_id]).dot(n_out) >= 0.0 {
                    [a1, b1, apex_id]
                } else {
                    [b1, a1, apex_id]
                };
                out_tris.push(t3);
            }
        }
    }

    // Subdivide non-sharp long edges inside flat/smooth faces proportionally to neighboring subdivided edges
    // so long thin planar boxes/blades become clean quad-ladders instead of high-aspect diagonal needles.
    let mut nonsharp_chains = BTreeMap::<(usize, usize), Vec<usize>>::new();
    for (&(u, v), &t_uv) in &dir_edge {
        if u >= v || sharp_map.contains_key(&(u, v)) {
            continue;
        }
        let t_vu = dir_edge[&(v, u)];
        let dihedral_deg = tri_n[t_uv]
            .dot(tri_n[t_vu])
            .clamp(-1.0, 1.0)
            .acos()
            .to_degrees();
        // Only split coplanar internal diagonals (not curved smooth seams!)
        if dihedral_deg > 1.5 {
            continue;
        }
        let su_0 = tri_corner_sector[t_uv][tm.tris[t_uv].iter().position(|&x| x == u).unwrap()];
        let sv_0 = tri_corner_sector[t_uv][tm.tris[t_uv].iter().position(|&x| x == v).unwrap()];
        let su_1 = tri_corner_sector[t_vu][tm.tris[t_vu].iter().position(|&x| x == u).unwrap()];
        let sv_1 = tri_corner_sector[t_vu][tm.tris[t_vu].iter().position(|&x| x == v).unwrap()];
        if su_0 != su_1 || sv_0 != sv_1 {
            continue;
        }
        let max_inc_segs = [t_uv, t_vu]
            .into_iter()
            .flat_map(|ti| {
                let [a, b, c] = tm.tris[ti];
                [(a, b), (b, c), (c, a)]
            })
            .filter_map(|(x, y)| {
                sharp_map
                    .get(&(x.min(y), x.max(y)))
                    .map(|&id| sharp_edges[id].long_segs)
            })
            .max()
            .unwrap_or(1);
        if max_inc_segs <= 1 {
            continue;
        }
        let k_diag = max_inc_segs.max(2);
        let mut chain = Vec::with_capacity(k_diag + 1);
        chain.push(su_0);
        for i in 1..k_diag {
            let p = sector_positions[su_0].lerp(sector_positions[sv_0], i as f64 / k_diag as f64);
            let id = sector_positions.len();
            sector_positions.push(p);
            chain.push(id);
        }
        chain.push(sv_0);
        edge_chains.insert((t_uv, u, v), chain.clone());
        let rev_chain: Vec<usize> = chain.iter().copied().rev().collect();
        edge_chains.insert((t_vu, v, u), rev_chain.clone());
        nonsharp_chains.insert((u, v), chain);
    }
    let _ = nonsharp_chains;

    // Emit inset original triangles (preserving exact planarity and zipping subdivided edges cleanly without slivers)
    for (ti, &[a, b, c]) in tm.tris.iter().enumerate() {
        let [sa, sb, sc] = tri_corner_sector[ti];
        let owned = |chain_opt: Option<&Vec<usize>>, s0: usize, s1: usize| -> Vec<usize> {
            match chain_opt {
                Some(ch) if ch.len() >= 2 => ch.clone(),
                _ => vec![s0, s1],
            }
        };
        let e_ab = owned(edge_chains.get(&(ti, a, b)), sa, sb);
        let e_bc = owned(edge_chains.get(&(ti, b, c)), sb, sc);
        let e_ca = owned(edge_chains.get(&(ti, c, a)), sc, sa);

        let n0 = e_ab.len();
        let n1 = e_bc.len();
        let n2 = e_ca.len();
        if n0 == 2 && n1 == 2 && n2 == 2 {
            if sa != sb && sb != sc && sc != sa {
                out_tris.push([sa, sb, sc]);
            }
            continue;
        }

        // Rotate corners so the SHORTEST chain is the base (s0 -> s1), and the two LONG chains run (s0 -> apex) and (s1 -> apex)
        let (base, left, right) = if n0 <= n1 && n0 <= n2 {
            // base = a->b, left = a->c (rev of c->a), right = b->c
            let l: Vec<usize> = e_ca.iter().copied().rev().collect();
            (e_ab, l, e_bc)
        } else if n1 <= n0 && n1 <= n2 {
            // base = b->c, left = b->a (rev of a->b), right = c->a
            let l: Vec<usize> = e_ab.iter().copied().rev().collect();
            (e_bc, l, e_ca)
        } else {
            // base = c->a, left = c->b (rev of b->c), right = a->b
            let l: Vec<usize> = e_bc.iter().copied().rev().collect();
            (e_ca, l, e_ab)
        };

        // Row-tapering conformal grid zipper: matches base, left, and right vertex chains 1:1 with zero fan slivers
        let stitch_rows = |bot: &[usize], top: &[usize], tris: &mut Vec<[usize; 3]>| {
            let b_len = bot.len();
            let t_len = top.len();
            if b_len == 0 || t_len == 0 || (b_len == 1 && t_len == 1) {
                return;
            }
            let (mut i, mut j) = (0usize, 0usize);
            while i + 1 < b_len || j + 1 < t_len {
                let fb = if b_len > 1 {
                    (i + 1) as f64 / (b_len - 1) as f64
                } else {
                    2.0
                };
                let ft = if t_len > 1 {
                    (j + 1) as f64 / (t_len - 1) as f64
                } else {
                    2.0
                };
                if i + 1 < b_len && (j + 1 >= t_len || fb <= ft) {
                    let tri = [bot[i], bot[i + 1], top[j]];
                    if tri[0] != tri[1] && tri[1] != tri[2] && tri[2] != tri[0] {
                        tris.push(tri);
                    }
                    i += 1;
                } else {
                    let tri = [bot[i], top[j + 1], top[j]];
                    if tri[0] != tri[1] && tri[1] != tri[2] && tri[2] != tri[0] {
                        tris.push(tri);
                    }
                    j += 1;
                }
            }
        };

        let l_last = left.len() - 1;
        let r_last = right.len() - 1;
        let total_rows = l_last.max(r_last);
        let base_segs = base.len() - 1;
        let mut prev_row = base;
        let (mut li, mut ri) = (0usize, 0usize);

        for _row_idx in 1..=total_rows {
            if li + 1 >= l_last && ri + 1 >= r_last {
                // Reached apex row
                li = l_last;
                ri = r_last;
            } else {
                let fl = if li < l_last {
                    (li + 1) as f64 / l_last as f64
                } else {
                    2.0
                };
                let fr = if ri < r_last {
                    (ri + 1) as f64 / r_last as f64
                } else {
                    2.0
                };
                if (li + 1 < l_last && ri + 1 < r_last && (fl - fr).abs() < 0.20)
                    || (li + 1 == l_last && ri + 1 == r_last)
                {
                    if li < l_last {
                        li += 1;
                    }
                    if ri < r_last {
                        ri += 1;
                    }
                } else if fl <= fr && li < l_last {
                    li += 1;
                } else if ri < r_last {
                    ri += 1;
                }
            }

            let cur_row = if li == l_last && ri == r_last {
                vec![left[l_last]]
            } else {
                let vl = left[li];
                let vr = right[ri];
                let frac =
                    0.5 * (li as f64 / l_last.max(1) as f64 + ri as f64 / r_last.max(1) as f64);
                let cols = ((base_segs as f64) * (1.0 - frac)).round().max(1.0) as usize;
                let mut row = Vec::with_capacity(cols + 1);
                row.push(vl);
                if vl != vr && cols > 1 {
                    let pl = sector_positions[vl];
                    let pr = sector_positions[vr];
                    for k in 1..cols {
                        let id = sector_positions.len();
                        sector_positions.push(pl.lerp(pr, k as f64 / cols as f64));
                        row.push(id);
                    }
                }
                row.push(vr);
                row
            };
            stitch_rows(&prev_row, &cur_row, &mut out_tris);
            prev_row = cur_row;
            if li == l_last && ri == r_last {
                break;
            }
        }
        if prev_row.len() > 1 {
            stitch_rows(&prev_row, &[left[l_last]], &mut out_tris);
        }
    }

    // Remove unused vertices so vertex pool stays compact
    let beveled = compact_tri_mesh(TriMesh {
        pos: sector_positions,
        tris: out_tris,
    });
    Some((beveled, offsets))
}

pub(crate) fn compact_tri_mesh(tm: TriMesh) -> TriMesh {
    let mut remap = vec![usize::MAX; tm.pos.len()];
    let mut pos = Vec::new();
    let mut tris = Vec::with_capacity(tm.tris.len());
    for t in tm.tris {
        if t[0] == t[1] || t[1] == t[2] || t[2] == t[0] {
            continue;
        }
        let mut nt = [0usize; 3];
        for k in 0..3 {
            let old = t[k];
            if remap[old] == usize::MAX {
                remap[old] = pos.len();
                pos.push(tm.pos[old]);
            }
            nt[k] = remap[old];
        }
        tris.push(nt);
    }
    TriMesh { pos, tris }
}

/// Slice a closed manifold TriMesh cleanly along an infinite plane `(p - point) · normal == 0`.
/// Any edge straddling the plane beyond `snap_eps` is split at the exact intersection point
/// keyed by sorted `(u, v)` so twin triangles share the exact vertex ID with zero T-junctions.
pub(crate) fn slice_mesh_by_plane(mut tm: TriMesh, point: V, normal: V, snap_eps: f64) -> TriMesh {
    if tm.tris.is_empty() {
        return tm;
    }
    let sd: Vec<f64> = tm
        .pos
        .iter()
        .map(|&p| {
            let d = (p - point).dot(normal);
            if d.abs() <= snap_eps { 0.0 } else { d }
        })
        .collect();

    let mut split_map = BTreeMap::<(usize, usize), usize>::new();
    let mut get_split = |u: usize, v: usize, pos: &mut Vec<V>| -> usize {
        let key = (u.min(v), u.max(v));
        *split_map.entry(key).or_insert_with(|| {
            let du = sd[u];
            let dv = sd[v];
            let t = (du / (du - dv)).clamp(1e-6, 1.0 - 1e-6);
            let p = pos[u].lerp(pos[v], t);
            let id = pos.len();
            pos.push(p);
            id
        })
    };

    let mut next_tris = Vec::with_capacity(tm.tris.len() + 64);
    for &[a, b, c] in &tm.tris {
        let s = [sd[a], sd[b], sd[c]];
        let pos_cnt = s.iter().filter(|&&v| v > 0.0).count();
        let neg_cnt = s.iter().filter(|&&v| v < 0.0).count();
        if pos_cnt == 0 || neg_cnt == 0 {
            next_tris.push([a, b, c]);
            continue;
        }
        // Check if one vertex lies strictly on the plane (s[k] == 0.0) and the other two have opposite signs
        let rot = if (s[0] > 0.0 && s[1] < 0.0 && s[2] == 0.0)
            || (s[0] < 0.0 && s[1] > 0.0 && s[2] == 0.0)
        {
            Some((c, a, b)) // c is on plane; split (a, b)
        } else if (s[1] > 0.0 && s[2] < 0.0 && s[0] == 0.0)
            || (s[1] < 0.0 && s[2] > 0.0 && s[0] == 0.0)
        {
            Some((a, b, c)) // a is on plane; split (b, c)
        } else if (s[2] > 0.0 && s[0] < 0.0 && s[1] == 0.0)
            || (s[2] < 0.0 && s[0] > 0.0 && s[1] == 0.0)
        {
            Some((b, c, a)) // b is on plane; split (c, a)
        } else {
            None
        };
        if let Some((v0, v1, v2)) = rot {
            let m = get_split(v1, v2, &mut tm.pos);
            next_tris.push([v0, v1, m]);
            next_tris.push([v0, m, v2]);
            continue;
        }
        // Standard 1 vs 2 split: find lone vertex with unique sign
        let (lone, o1, o2) = if (s[0] > 0.0) != (s[1] > 0.0) && (s[0] > 0.0) != (s[2] > 0.0) {
            (a, b, c)
        } else if (s[1] > 0.0) != (s[0] > 0.0) && (s[1] > 0.0) != (s[2] > 0.0) {
            (b, c, a)
        } else {
            (c, a, b)
        };
        let m1 = get_split(lone, o1, &mut tm.pos);
        let m2 = get_split(lone, o2, &mut tm.pos);
        next_tris.push([lone, m1, m2]);
        // Quad [m1, o1, o2, m2]: split along shorter diagonal to maximize min angle!
        if (tm.pos[m1] - tm.pos[o2]).len() <= (tm.pos[m2] - tm.pos[o1]).len() {
            next_tris.push([m1, o1, o2]);
            next_tris.push([m1, o2, m2]);
        } else {
            next_tris.push([m1, o1, m2]);
            next_tris.push([m2, o1, o2]);
        }
    }
    tm.tris = next_tris;
    tm
}

/// Engrave procedural grooves into a watertight TriMesh via exact watertight plane-slicing
/// (for plane_ring / collar_groove) or conformal adaptive bisection (for line_groove),
/// followed by smooth-normal-aligned inward displacement.
pub(crate) fn engrave_grooves_manifold(mut tm: TriMesh, grooves: &[GrooveSpec]) -> TriMesh {
    if grooves.is_empty() || tm.tris.is_empty() {
        return tm;
    }

    // 1. Exact planar slicing for PlaneRing and CollarGroove (zero sawtooth pinches, 100% watertight)
    for g in grooves {
        let offsets: &[f64] = match g.profile {
            GrooveProfile::V => &[-0.5, 0.0, 0.5],
            GrooveProfile::U => &[-0.5, -0.2, 0.2, 0.5],
            GrooveProfile::Square | GrooveProfile::Bevel => &[-0.5, -0.35, 0.35, 0.5],
        };
        let plane_spec = match &g.kind {
            GrooveKind::PlaneRing { point, normal } => Some((*point, *normal)),
            GrooveKind::CollarGroove { center, axis, .. } => Some((*center, *axis)),
            GrooveKind::LineGroove { .. } => None,
        };
        if let Some((origin, normal)) = plane_spec {
            let snap = (g.width * 0.11).max(1e-5);
            for &f in offsets {
                let pt = origin + normal * (f * g.width);
                tm = slice_mesh_by_plane(tm, pt, normal, snap);
            }
        }
    }

    // 2. Bounded conformal refinement ONLY for active line_grooves
    let line_grooves: Vec<&GrooveSpec> = grooves
        .iter()
        .filter(|g| matches!(g.kind, GrooveKind::LineGroove { .. }))
        .collect();
    if !line_grooves.is_empty() {
        for _pass in 0..2 {
            let mut edge_split = BTreeMap::<(usize, usize), usize>::new();
            let mut tri_needs_split = vec![false; tm.tris.len()];
            for (ti, &[a, b, c]) in tm.tris.iter().enumerate() {
                let pts = [tm.pos[a], tm.pos[b], tm.pos[c]];
                let cen = (pts[0] + pts[1] + pts[2]) * (1.0 / 3.0);
                let max_e = (pts[1] - pts[0])
                    .len()
                    .max((pts[2] - pts[1]).len())
                    .max((pts[0] - pts[2]).len());
                for g in &line_grooves {
                    let d_min = pts
                        .iter()
                        .map(|&p| g.distance(p))
                        .fold(g.distance(cen), f64::min);
                    if d_min <= g.width * 1.2 + max_e * 0.5 && max_e > g.width * 0.55 {
                        tri_needs_split[ti] = true;
                        break;
                    }
                }
            }
            if !tri_needs_split.iter().any(|&x| x) {
                break;
            }
            for (ti, &flag) in tri_needs_split.iter().enumerate() {
                if !flag {
                    continue;
                }
                let [a, b, c] = tm.tris[ti];
                for (u, v) in [(a, b), (b, c), (c, a)] {
                    edge_split.entry((u.min(v), u.max(v))).or_insert_with(|| {
                        let mid = (tm.pos[u] + tm.pos[v]) * 0.5;
                        let id = tm.pos.len();
                        tm.pos.push(mid);
                        id
                    });
                }
            }
            tm = apply_conformal_edge_splits(tm, &edge_split);
        }
    }

    // 3. Compute smooth area-weighted vertex normals for clean inward displacement
    let mut v_norm = vec![V::default(); tm.pos.len()];
    for &[a, b, c] in &tm.tris {
        let cr = (tm.pos[b] - tm.pos[a]).cross(tm.pos[c] - tm.pos[a]);
        v_norm[a] = v_norm[a] + cr;
        v_norm[b] = v_norm[b] + cr;
        v_norm[c] = v_norm[c] + cr;
    }
    for n in &mut v_norm {
        *n = if n.len() > 1e-15 { n.unit() } else { V::Y };
    }

    let (_, _, diag) = bounds_of(&tm.pos);
    for (vi, p) in tm.pos.iter_mut().enumerate() {
        let mut total_disp: f64 = 0.0;
        for g in grooves {
            total_disp = total_disp.max(g.displacement_at(*p));
        }
        if total_disp > 0.0 {
            let safe_disp = total_disp.min(diag * 0.06);
            *p = *p - v_norm[vi] * safe_disp;
        }
    }
    compact_tri_mesh(tm)
}

fn apply_conformal_edge_splits(
    mut tm: TriMesh,
    edge_split: &BTreeMap<(usize, usize), usize>,
) -> TriMesh {
    let mut next_tris = Vec::with_capacity(tm.tris.len() + edge_split.len() * 2);
    for &[a, b, c] in &tm.tris {
        let mab = edge_split.get(&(a.min(b), a.max(b))).copied();
        let mbc = edge_split.get(&(b.min(c), b.max(c))).copied();
        let mca = edge_split.get(&(c.min(a), c.max(a))).copied();
        match (mab, mbc, mca) {
            (None, None, None) => next_tris.push([a, b, c]),
            (Some(m), None, None) => {
                next_tris.push([a, m, c]);
                next_tris.push([m, b, c]);
            }
            (None, Some(m), None) => {
                next_tris.push([a, b, m]);
                next_tris.push([a, m, c]);
            }
            (None, None, Some(m)) => {
                next_tris.push([a, b, m]);
                next_tris.push([m, b, c]);
            }
            (Some(m0), Some(m1), None) => {
                next_tris.push([m0, b, m1]);
                if (tm.pos[a] - tm.pos[m1]).len() <= (tm.pos[c] - tm.pos[m0]).len() {
                    next_tris.push([a, m0, m1]);
                    next_tris.push([a, m1, c]);
                } else {
                    next_tris.push([a, m0, c]);
                    next_tris.push([m0, m1, c]);
                }
            }
            (None, Some(m1), Some(m2)) => {
                next_tris.push([m2, m1, c]);
                if (tm.pos[a] - tm.pos[m1]).len() <= (tm.pos[b] - tm.pos[m2]).len() {
                    next_tris.push([a, b, m1]);
                    next_tris.push([a, m1, m2]);
                } else {
                    next_tris.push([a, b, m2]);
                    next_tris.push([m2, b, m1]);
                }
            }
            (Some(m0), None, Some(m2)) => {
                next_tris.push([a, m0, m2]);
                if (tm.pos[b] - tm.pos[m2]).len() <= (tm.pos[c] - tm.pos[m0]).len() {
                    next_tris.push([m0, b, m2]);
                    next_tris.push([m2, b, c]);
                } else {
                    next_tris.push([m0, b, c]);
                    next_tris.push([m0, c, m2]);
                }
            }
            (Some(m0), Some(m1), Some(m2)) => {
                next_tris.push([a, m0, m2]);
                next_tris.push([m0, b, m1]);
                next_tris.push([m2, m1, c]);
                next_tris.push([m0, m1, m2]);
            }
        }
    }
    tm.tris = next_tris;
    tm
}

/// Pure-Rust narrow-band voxel SDF + morphological closing/smoothing fillet + Surface Nets isosurface + Taubin smoothing.
/// No sign change or empty input yields no mesh. Always preserve the padded domain.
fn sdf_fillet_mesh(
    tm: &TriMesh,
    bevel_radius: f64,
    sdf_res: usize,
    taubin_iters: usize,
    grooves: &[GrooveSpec],
) -> R<Option<TriMesh>> {
    if tm.tris.is_empty() {
        return Ok(None);
    }
    let (lo, hi, diag) = bounds_of(&tm.pos);
    let span = hi - lo;
    let max_span = span.0.max(span.1).max(span.2).max(1e-4);
    let vox = max_span / sdf_res as f64;
    let pad = (bevel_radius * 2.0 + vox * 3.0).max(vox * 3.0);
    let org = lo - V(pad, pad, pad);
    let full = span + V(2.0 * pad, 2.0 * pad, 2.0 * pad);
    let [nx, ny, nz] =
        [full.0, full.1, full.2].map(|e| ((e / vox).ceil() + 1.0).max(16.0) as usize);
    // Peak working set of the blur is phi and three f64 copies. Never crop one side of the mesh.
    let budget = crate::system::mem_budget_bytes();
    let cells = nx.checked_mul(ny).and_then(|n| n.checked_mul(nz));
    if cells.is_none_or(|n| n > budget / 32) {
        let mb = |b: f64| b / (1 << 20) as f64;
        return fail(&format!(
            "mesh-polish sdf_resolution {sdf_res}: a {nx}x{ny}x{nz} voxel grid x 32 B = {:.0} MB, over the {:.0} MB working-memory budget; lower sdf_resolution or bevel_radius, or raise --mem-mb",
            mb(nx as f64 * ny as f64 * nz as f64 * 32.0),
            mb(budget as f64)
        ));
    }
    let raw_tris: Vec<[V; 3]> = tm
        .tris
        .iter()
        .map(|&[a, b, c]| [tm.pos[a], tm.pos[b], tm.pos[c]])
        .collect();
    let surf = Surface::build(raw_tris);
    let stride_y = nx;
    let stride_z = nx * ny;

    // 1. Deterministic z-slice parallel SDF evaluation reusing BVH Surface::signed_distance
    let band_margin = (bevel_radius * 2.2 + vox * 3.5).min(diag * 0.25);
    let mut phi = vec![0.0_f64; nx * ny * nz];
    crate::parallel::rows(&mut phi, stride_z, |z, slice| {
        let pz = org.2 + z as f64 * vox;
        for y in 0..ny {
            let py = org.1 + y as f64 * vox;
            for x in 0..nx {
                let p = V(org.0 + x as f64 * vox, py, pz);
                let mut val = surf.signed_distance(p).clamp(-band_margin, band_margin);
                if !grooves.is_empty() && val.abs() <= band_margin {
                    let mut g_disp: f64 = 0.0;
                    for g in grooves {
                        g_disp = g_disp.max(g.displacement_at(p));
                    }
                    if g_disp > 0.0 {
                        val += g_disp;
                    }
                }
                slice[y * nx + x] = val;
            }
        }
    });

    // 2. Separable 3D narrow-band fillet smoothing (rounds convex edges & welds concave boolean junctions cleanly)
    let r_smooth = bevel_radius * 0.55;
    if r_smooth > vox * 0.35 {
        // Morphological close (offset -r -> smooth -> offset +r) + open to blend bevels cleanly
        let pass_blur = |src: &[f64]| -> Vec<f64> {
            let mut tmp1 = src.to_vec();
            let mut tmp2 = src.to_vec();
            // Separable [0.25, 0.5, 0.25] binomial 3D blur
            for z in 0..nz {
                for y in 0..ny {
                    for x in 1..nx - 1 {
                        let i = z * stride_z + y * stride_y + x;
                        tmp1[i] = 0.25 * src[i - 1] + 0.5 * src[i] + 0.25 * src[i + 1];
                    }
                }
            }
            for z in 0..nz {
                for y in 1..ny - 1 {
                    for x in 0..nx {
                        let i = z * stride_z + y * stride_y + x;
                        tmp2[i] =
                            0.25 * tmp1[i - stride_y] + 0.5 * tmp1[i] + 0.25 * tmp1[i + stride_y];
                    }
                }
            }
            let mut out = tmp2.clone();
            for z in 1..nz - 1 {
                for y in 0..ny {
                    for x in 0..nx {
                        let i = z * stride_z + y * stride_y + x;
                        out[i] =
                            0.25 * tmp2[i - stride_z] + 0.5 * tmp2[i] + 0.25 * tmp2[i + stride_z];
                    }
                }
            }
            out
        };
        let passes = ((bevel_radius / vox).round() as usize).clamp(1, 5);
        for _ in 0..passes {
            phi = pass_blur(&phi);
        }
    }

    let result = extract_surface_nets_f64(org, vox, [nx, ny, nz], &phi, taubin_iters);
    Ok((!result.tris.is_empty()).then_some(result))
}

#[test]
fn sdf_over_budget_never_crops_even_at_low_resolution() {
    let mesh = TriMesh {
        pos: vec![V(0., 0., 0.), V(1., 0., 0.), V(0., 1., 0.)],
        tris: vec![[0, 1, 2]],
    };
    for resolution in [56, 128, 129] {
        let err = sdf_fillet_mesh(&mesh, 1e6, resolution, 0, &[])
            .err()
            .unwrap();
        assert!(err.to_string().contains("working-memory budget"));
    }
}

pub(crate) fn extract_surface_nets_f32(
    org: V,
    vox: f64,
    dims: [usize; 3],
    phi: &[f32],
    taubin_iters: usize,
) -> TriMesh {
    let [nx, ny, nz] = dims;
    if nx < 2 || ny < 2 || nz < 2 {
        return TriMesh {
            pos: Vec::new(),
            tris: Vec::new(),
        };
    }
    let stride_y = nx;
    let stride_z = nx * ny;
    let cx = nx - 1;
    let cy = ny - 1;
    let cz = nz - 1;
    let cell_idx = |x: usize, y: usize, z: usize| (z * cy + y) * cx + x;

    let mut cell_vid = vec![u32::MAX; cx * cy * cz];
    let mut verts = Vec::<V>::new();
    let mut active_cells = Vec::<[u32; 3]>::new();

    let corners = [
        [0, 0, 0],
        [1, 0, 0],
        [1, 1, 0],
        [0, 1, 0],
        [0, 0, 1],
        [1, 0, 1],
        [1, 1, 1],
        [0, 1, 1],
    ];
    let cube_edges = [
        (0, 1),
        (1, 2),
        (2, 3),
        (3, 0),
        (4, 5),
        (5, 6),
        (6, 7),
        (7, 4),
        (0, 4),
        (1, 5),
        (2, 6),
        (3, 7),
    ];

    for z in 0..cz {
        let z0 = z * stride_z;
        let z1 = z0 + stride_z;
        for y in 0..cy {
            let r00 = &phi[z0 + y * stride_y..z0 + y * stride_y + nx];
            let r10 = &phi[z0 + (y + 1) * stride_y..z0 + (y + 1) * stride_y + nx];
            let r01 = &phi[z1 + y * stride_y..z1 + y * stride_y + nx];
            let r11 = &phi[z1 + (y + 1) * stride_y..z1 + (y + 1) * stride_y + nx];
            for x in 0..cx {
                let vals = [
                    r00[x],
                    r00[x + 1],
                    r10[x + 1],
                    r10[x],
                    r01[x],
                    r01[x + 1],
                    r11[x + 1],
                    r11[x],
                ];
                let s0 = vals[0] < 0.0;
                if (vals[1] < 0.0) == s0
                    && (vals[2] < 0.0) == s0
                    && (vals[3] < 0.0) == s0
                    && (vals[4] < 0.0) == s0
                    && (vals[5] < 0.0) == s0
                    && (vals[6] < 0.0) == s0
                    && (vals[7] < 0.0) == s0
                {
                    continue;
                }
                let mut sum = [0.0_f32; 3];
                let mut cnt = 0u32;
                for &(e0, e1) in &cube_edges {
                    let v0 = vals[e0];
                    let v1 = vals[e1];
                    if (v0 < 0.0) == (v1 < 0.0) {
                        continue;
                    }
                    let t = (v0 / (v0 - v1)).clamp(0.0, 1.0);
                    let c0 = corners[e0];
                    let c1 = corners[e1];
                    sum[0] += c0[0] as f32 + (c1[0] as f32 - c0[0] as f32) * t;
                    sum[1] += c0[1] as f32 + (c1[1] as f32 - c0[1] as f32) * t;
                    sum[2] += c0[2] as f32 + (c1[2] as f32 - c0[2] as f32) * t;
                    cnt += 1;
                }
                if cnt > 0 {
                    let inv = 1.0 / cnt as f64;
                    let world_p = V(
                        org.0 + (x as f64 + sum[0] as f64 * inv) * vox,
                        org.1 + (y as f64 + sum[1] as f64 * inv) * vox,
                        org.2 + (z as f64 + sum[2] as f64 * inv) * vox,
                    );
                    cell_vid[cell_idx(x, y, z)] = verts.len() as u32;
                    verts.push(world_p);
                    active_cells.push([x as u32, y as u32, z as u32]);
                }
            }
        }
    }

    let mut tris = Vec::with_capacity(active_cells.len() * 2);
    let emit_quad = |tris: &mut Vec<[usize; 3]>, q: [u32; 4], flip: bool| {
        if q.contains(&u32::MAX) {
            return;
        }
        let q = [q[0] as usize, q[1] as usize, q[2] as usize, q[3] as usize];
        if !flip {
            tris.push([q[0], q[1], q[2]]);
            tris.push([q[0], q[2], q[3]]);
        } else {
            tris.push([q[0], q[2], q[1]]);
            tris.push([q[0], q[3], q[2]]);
        }
    };

    let val_at = |x: usize, y: usize, z: usize| phi[z * stride_z + y * stride_y + x];
    for &[xu, yu, zu] in &active_cells {
        let (x, y, z) = (xu as usize, yu as usize, zu as usize);
        let s0 = val_at(x, y, z) < 0.0;
        if y >= 1 && z >= 1 && (val_at(x + 1, y, z) < 0.0) != s0 {
            let q = [
                cell_vid[cell_idx(x, y - 1, z - 1)],
                cell_vid[cell_idx(x, y, z - 1)],
                cell_vid[cell_idx(x, y, z)],
                cell_vid[cell_idx(x, y - 1, z)],
            ];
            emit_quad(&mut tris, q, !s0);
        }
        if x >= 1 && z >= 1 && (val_at(x, y + 1, z) < 0.0) != s0 {
            let q = [
                cell_vid[cell_idx(x - 1, y, z - 1)],
                cell_vid[cell_idx(x - 1, y, z)],
                cell_vid[cell_idx(x, y, z)],
                cell_vid[cell_idx(x, y, z - 1)],
            ];
            emit_quad(&mut tris, q, !s0);
        }
        if x >= 1 && y >= 1 && (val_at(x, y, z + 1) < 0.0) != s0 {
            let q = [
                cell_vid[cell_idx(x - 1, y - 1, z)],
                cell_vid[cell_idx(x, y - 1, z)],
                cell_vid[cell_idx(x, y, z)],
                cell_vid[cell_idx(x - 1, y, z)],
            ];
            emit_quad(&mut tris, q, !s0);
        }
    }

    if tris.is_empty() {
        return TriMesh {
            pos: Vec::new(),
            tris: Vec::new(),
        };
    }

    // Zero-BTreeSet flat Taubin smoothing: every manifold interior edge appears twice across `tris`.
    if taubin_iters > 0 {
        let n_v = verts.len();
        let mut sum = vec![V::default(); n_v];
        let mut deg = vec![0u32; n_v];
        let mut step_taubin = |verts: &mut [V], lambda: f64| {
            sum.fill(V::default());
            deg.fill(0);
            for &[a, b, c] in &tris {
                let (pa, pb, pc) = (verts[a], verts[b], verts[c]);
                sum[a] = sum[a] + pb + pc;
                sum[b] = sum[b] + pa + pc;
                sum[c] = sum[c] + pa + pb;
                deg[a] += 2;
                deg[b] += 2;
                deg[c] += 2;
            }
            for i in 0..n_v {
                let d = deg[i];
                if d > 0 {
                    let mean = sum[i] * (1.0 / d as f64);
                    verts[i] = verts[i] + (mean - verts[i]) * lambda;
                }
            }
        };
        for _ in 0..taubin_iters {
            step_taubin(&mut verts, 0.50);
            step_taubin(&mut verts, -0.53);
        }
    }

    TriMesh { pos: verts, tris }
}

fn extract_surface_nets_f64(
    org: V,
    vox: f64,
    dims: [usize; 3],
    phi: &[f64],
    taubin_iters: usize,
) -> TriMesh {
    let [nx, ny, nz] = dims;
    let stride_y = nx;
    let stride_z = nx * ny;
    // 3. Surface Nets dual isosurface extraction (watertight manifold quad -> tri mesh)
    let mut cell_vid = vec![usize::MAX; (nx - 1) * (ny - 1) * (nz - 1)];
    let mut verts = Vec::<V>::new();
    let corners = [
        [0, 0, 0],
        [1, 0, 0],
        [1, 1, 0],
        [0, 1, 0],
        [0, 0, 1],
        [1, 0, 1],
        [1, 1, 1],
        [0, 1, 1],
    ];
    let cube_edges = [
        (0, 1),
        (1, 2),
        (2, 3),
        (3, 0),
        (4, 5),
        (5, 6),
        (6, 7),
        (7, 4),
        (0, 4),
        (1, 5),
        (2, 6),
        (3, 7),
    ];

    let cell_idx = |x: usize, y: usize, z: usize| z * ((nx - 1) * (ny - 1)) + y * (nx - 1) + x;
    let val_at = |x: usize, y: usize, z: usize| phi[z * stride_z + y * stride_y + x];

    for z in 0..nz - 1 {
        for y in 0..ny - 1 {
            for x in 0..nx - 1 {
                let vals = corners.map(|[dx, dy, dz]| val_at(x + dx, y + dy, z + dz));
                let mut mask = 0u8;
                for (ci, &v) in vals.iter().enumerate() {
                    if v < 0.0 {
                        mask |= 1 << ci;
                    }
                }
                if mask == 0 || mask == 255 {
                    continue;
                }
                let mut sum = V::default();
                let mut cnt = 0usize;
                for &(e0, e1) in &cube_edges {
                    let v0 = vals[e0];
                    let v1 = vals[e1];
                    if (v0 < 0.0) == (v1 < 0.0) {
                        continue;
                    }
                    let t = (v0 / (v0 - v1)).clamp(0.0, 1.0);
                    let p0 = V(
                        (x + corners[e0][0]) as f64,
                        (y + corners[e0][1]) as f64,
                        (z + corners[e0][2]) as f64,
                    );
                    let p1 = V(
                        (x + corners[e1][0]) as f64,
                        (y + corners[e1][1]) as f64,
                        (z + corners[e1][2]) as f64,
                    );
                    sum = sum + p0.lerp(p1, t);
                    cnt += 1;
                }
                if cnt > 0 {
                    let avg = sum * (1.0 / cnt as f64);
                    let world_p = org + avg * vox;
                    cell_vid[cell_idx(x, y, z)] = verts.len();
                    verts.push(world_p);
                }
            }
        }
    }

    let mut tris = Vec::new();
    let emit_quad = |tris: &mut Vec<[usize; 3]>, q: [usize; 4], flip: bool| {
        if q.contains(&usize::MAX) {
            return;
        }
        if !flip {
            tris.push([q[0], q[1], q[2]]);
            tris.push([q[0], q[2], q[3]]);
        } else {
            tris.push([q[0], q[2], q[1]]);
            tris.push([q[0], q[3], q[2]]);
        }
    };

    // Emit quad for every sign-changing grid edge
    for z in 1..nz - 1 {
        for y in 1..ny - 1 {
            for x in 0..nx - 1 {
                let s0 = val_at(x, y, z) < 0.0;
                let s1 = val_at(x + 1, y, z) < 0.0;
                if s0 != s1 {
                    let q = [
                        cell_vid[cell_idx(x, y - 1, z - 1)],
                        cell_vid[cell_idx(x, y, z - 1)],
                        cell_vid[cell_idx(x, y, z)],
                        cell_vid[cell_idx(x, y - 1, z)],
                    ];
                    emit_quad(&mut tris, q, !s0);
                }
            }
        }
    }
    for z in 1..nz - 1 {
        for y in 0..ny - 1 {
            for x in 1..nx - 1 {
                let s0 = val_at(x, y, z) < 0.0;
                let s1 = val_at(x, y + 1, z) < 0.0;
                if s0 != s1 {
                    let q = [
                        cell_vid[cell_idx(x - 1, y, z - 1)],
                        cell_vid[cell_idx(x - 1, y, z)],
                        cell_vid[cell_idx(x, y, z)],
                        cell_vid[cell_idx(x, y, z - 1)],
                    ];
                    emit_quad(&mut tris, q, !s0);
                }
            }
        }
    }
    for z in 0..nz - 1 {
        for y in 1..ny - 1 {
            for x in 1..nx - 1 {
                let s0 = val_at(x, y, z) < 0.0;
                let s1 = val_at(x, y, z + 1) < 0.0;
                if s0 != s1 {
                    let q = [
                        cell_vid[cell_idx(x - 1, y - 1, z)],
                        cell_vid[cell_idx(x, y - 1, z)],
                        cell_vid[cell_idx(x, y, z)],
                        cell_vid[cell_idx(x - 1, y, z)],
                    ];
                    emit_quad(&mut tris, q, !s0);
                }
            }
        }
    }

    if tris.is_empty() {
        return TriMesh {
            pos: vec![],
            tris: vec![],
        };
    }

    // 4. Volume-preserving Taubin smoothing
    let mut nbrs = vec![BTreeSet::<usize>::new(); verts.len()];
    for &[a, b, c] in &tris {
        nbrs[a].insert(b);
        nbrs[a].insert(c);
        nbrs[b].insert(a);
        nbrs[b].insert(c);
        nbrs[c].insert(a);
        nbrs[c].insert(b);
    }
    let nbr_list: Vec<Vec<usize>> = nbrs.into_iter().map(|s| s.into_iter().collect()).collect();
    let step_taubin = |verts: &mut Vec<V>, lambda: f64| {
        let snap = verts.clone();
        for (i, nbs) in nbr_list.iter().enumerate() {
            if nbs.is_empty() {
                continue;
            }
            let mean =
                nbs.iter().fold(V::default(), |acc, &j| acc + snap[j]) * (1.0 / nbs.len() as f64);
            verts[i] = snap[i] + (mean - snap[i]) * lambda;
        }
    };
    for _ in 0..taubin_iters {
        step_taubin(&mut verts, 0.50);
        step_taubin(&mut verts, -0.53);
    }

    compact_tri_mesh(TriMesh { pos: verts, tris })
}

/// Compute area- and angle-weighted vertex normals, splitting vertices only along intentional creases
/// >= split_crease_deg so flat faces stay crisp while smooth bevels show zero shading pinches.
fn build_weighted_normals_and_split(
    tm: &TriMesh,
    split_crease_deg: f64,
) -> (Vec<V>, Vec<V>, Vec<[usize; 3]>) {
    let (pos, nrm, tris, _) = build_weighted_normals_and_split_with_map(tm, split_crease_deg);
    (pos, nrm, tris)
}

pub(crate) fn build_weighted_normals_and_split_with_map(
    tm: &TriMesh,
    split_crease_deg: f64,
) -> (Vec<V>, Vec<V>, Vec<[usize; 3]>, Vec<usize>) {
    if tm.tris.is_empty() {
        return (vec![], vec![], vec![], vec![]);
    }
    let tri_n: Vec<V> = tm.tris.iter().map(|&t| tri_normal(&tm.pos, t)).collect();
    let tri_a: Vec<f64> = tm.tris.iter().map(|&t| tri_area(&tm.pos, t)).collect();

    // Cluster smooth triangle fans per vertex so bevel borders share smooth normals while > split_crease_deg stay sharp
    let mut vert_tris = vec![Vec::<usize>::new(); tm.pos.len()];
    for (ti, &t) in tm.tris.iter().enumerate() {
        for v in t {
            vert_tris[v].push(ti);
        }
    }

    let cos_thresh = split_crease_deg.to_radians().cos();
    let seed_cos_thresh = 34.0_f64.to_radians().cos();
    let mut out_pos = Vec::with_capacity(tm.pos.len());
    let mut out_nrm = Vec::with_capacity(tm.pos.len());
    let mut orig_map = Vec::with_capacity(tm.pos.len());
    let mut out_tris = tm.tris.clone();

    for v in 0..tm.pos.len() {
        let incident = &vert_tris[v];
        if incident.is_empty() {
            continue;
        }
        // Group incident triangles around v into smooth shading groups bounded both across edges
        // and relative to the group seed normal so no vertex normal can deviate > 25 deg.
        let mut group_id = vec![usize::MAX; incident.len()];
        let mut groups = Vec::<Vec<usize>>::new();
        for i in 0..incident.len() {
            if group_id[i] != usize::MAX {
                continue;
            }
            let gid = groups.len();
            let seed_n = tri_n[incident[i]];
            let mut grp = Vec::new();
            let mut q = VecDeque::new();
            group_id[i] = gid;
            q.push_back(i);
            while let Some(ci) = q.pop_front() {
                let ti = incident[ci];
                grp.push(ti);
                for j in 0..incident.len() {
                    if group_id[j] != usize::MAX {
                        continue;
                    }
                    let tj = incident[j];
                    let shares_edge = tm.tris[ti]
                        .iter()
                        .filter(|x| tm.tris[tj].contains(x))
                        .count()
                        >= 2;
                    if shares_edge
                        && tri_n[ti].dot(tri_n[tj]) >= cos_thresh
                        && seed_n.dot(tri_n[tj]) >= seed_cos_thresh
                    {
                        group_id[j] = gid;
                        q.push_back(j);
                    }
                }
            }
            groups.push(grp);
        }

        for grp in groups {
            let mut sum_n = V::default();
            for &ti in &grp {
                let [a, b, c] = tm.tris[ti];
                let (e0, e1) = if a == v {
                    (
                        (tm.pos[b] - tm.pos[a]).unit(),
                        (tm.pos[c] - tm.pos[a]).unit(),
                    )
                } else if b == v {
                    (
                        (tm.pos[c] - tm.pos[b]).unit(),
                        (tm.pos[a] - tm.pos[b]).unit(),
                    )
                } else {
                    (
                        (tm.pos[a] - tm.pos[c]).unit(),
                        (tm.pos[b] - tm.pos[c]).unit(),
                    )
                };
                let angle = e0.dot(e1).clamp(-1.0, 1.0).acos().max(0.05);
                // Angle-only weighting ensures small bevel strips are not pulled past 28 deg by huge flat faces
                let w = if tri_a[ti] > 1e-14 { angle } else { 1e-6 };
                sum_n = sum_n + tri_n[ti] * w;
            }
            let n = if sum_n.len() > 1e-15 {
                sum_n.unit()
            } else {
                V::Y
            };
            let new_vid = out_pos.len();
            out_pos.push(tm.pos[v]);
            orig_map.push(v);
            out_nrm.push(n);
            for &ti in &grp {
                for slot in 0..3 {
                    if tm.tris[ti][slot] == v {
                        out_tris[ti][slot] = new_vid;
                    }
                }
            }
        }
    }

    (out_pos, out_nrm, out_tris, orig_map)
}

type VertexWeights = [(u16, f32); 4];

fn transfer_skin_weights(
    m: &Model,
    mesh: &Mesh,
    prim: &J,
    out_pos: &[V],
) -> R<Option<Vec<VertexWeights>>> {
    if mesh.binds.is_empty() {
        return Ok(None);
    }
    if out_pos.is_empty() {
        return Ok(Some(Vec::new()));
    }
    let vcount = mesh.verts.len();
    let mut set = 0usize;
    while prim["attributes"][&format!("JOINTS_{set}")[..]] != J::Null {
        let w_id = prim["attributes"][&format!("WEIGHTS_{set}")[..]].u()?;
        let (_, weights) = m.attribute(w_id, vcount)?;
        if weights
            .iter()
            .any(|row| row.iter().any(|w| !w.is_finite() || *w < 0.0))
        {
            return fail("mesh-polish invalid skin joints or weights");
        }
        set += 1;
    }

    let mut source_skin = Vec::with_capacity(vcount);
    let mut samples = Vec::with_capacity(vcount);
    for (vertex, (&p, ws)) in mesh.verts.iter().zip(&mesh.weights).enumerate() {
        let mut merged = BTreeMap::<u16, f64>::new();
        for &(j_id, w) in ws {
            if !w.is_finite() || w < 0.0 || j_id >= mesh.binds.len() {
                return fail("mesh-polish invalid skin joints or weights");
            }
            if w > 0.0 {
                let j_u16 =
                    u16::try_from(j_id).map_err(|_| "mesh-polish skin joint index exceeds u16")?;
                *merged.entry(j_u16).or_insert(0.0) += w;
            }
        }
        let mut top: Vec<(u16, f64)> = merged.into_iter().filter(|e| e.1 > 0.0).collect();
        top.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        top.truncate(4);
        let sum: f64 = top.iter().map(|e| e.1).sum();
        if sum.is_finite() && sum > 0.0 {
            let mut row = [(0u16, 0.0f32); 4];
            let mut sum32 = 0.0f32;
            for (slot, &(j, w)) in row.iter_mut().zip(&top) {
                let wf = (w / sum) as f32;
                *slot = (j, wf);
                sum32 += wf;
            }
            if sum32.is_finite() && sum32 > 0.0 {
                for slot in &mut row {
                    slot.1 /= sum32;
                }
                source_skin.push(Some(row));
                samples.push(crate::assemble::Sample { p, mesh: 0, vertex });
                continue;
            }
        }
        source_skin.push(None);
    }
    if samples.is_empty() {
        return fail("mesh-polish invalid skin joints or weights");
    }
    crate::assemble::tree(&mut samples, 0);

    let mut rebuilt = Vec::with_capacity(out_pos.len());
    for &p in out_pos {
        let mut best = (f64::INFINITY, samples[0]);
        crate::assemble::nearest(&samples, p, 0, &mut best);
        let row =
            source_skin[best.1.vertex].ok_or("mesh-polish missing source vertex skin weights")?;
        rebuilt.push(row);
    }
    Ok(Some(rebuilt))
}

/// Input-model data a remesh does not carry: primitives per dropped vertex attribute, primitives
/// that had morph targets, removed morph-weight animation channels.
#[derive(Default)]
pub(crate) struct Dropped {
    attributes: BTreeMap<String, usize>,
    pub(crate) targets: usize,
    pub(crate) weight_channels: usize,
}

impl Dropped {
    /// One `adjusted` row on `model`, none when nothing was dropped.
    pub(crate) fn report(self) {
        let mut got = obj([]);
        if !self.attributes.is_empty() {
            got["attributes"] = J::Obj(
                self.attributes
                    .into_iter()
                    .map(|(name, prims)| (name, num(prims)))
                    .collect(),
            );
        }
        if self.targets > 0 {
            got["targets"] = num(self.targets);
        }
        if self.weight_channels > 0 {
            got["weight_channels"] = num(self.weight_channels);
        }
        if got != obj([]) {
            crate::system::adjusted("model", got, J::Null, "dropped_by_remesh");
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn write_primitive_geometry(
    doc: &mut J,
    bin: &mut Vec<u8>,
    prim: &mut J,
    verts: &[V],
    normals: &[V],
    tris: &[[usize; 3]],
    skin_weights: Option<&[VertexWeights]>,
    dropped: &mut Dropped,
) -> R<()> {
    let pos_acc = crate::assemble::vector_accessor(doc, bin, verts, true)?;
    let nrm_acc = crate::assemble::vector_accessor(doc, bin, normals, false)?;

    let flat_indices: Vec<usize> = tris.iter().flatten().copied().collect();
    let max_idx = flat_indices.iter().copied().max().unwrap_or(0);
    let (idx_bytes, idx_ct) = if max_idx <= u16::MAX as usize {
        let mut b = Vec::with_capacity(flat_indices.len() * 2);
        for i in &flat_indices {
            b.extend((*i as u16).to_le_bytes());
        }
        (b, 5123usize)
    } else {
        let mut b = Vec::with_capacity(flat_indices.len() * 4);
        for i in &flat_indices {
            b.extend((*i as u32).to_le_bytes());
        }
        (b, 5125usize)
    };
    let idx_acc =
        crate::assemble::accessor(doc, bin, &idx_bytes, "SCALAR", flat_indices.len(), idx_ct)?;

    let mut attrs = obj([("POSITION", pos_acc), ("NORMAL", nrm_acc)]);
    if let Some(skin) = skin_weights {
        let mut joints_bytes = Vec::with_capacity(verts.len() * 8);
        let mut weights_bytes = Vec::with_capacity(verts.len() * 16);
        for row in skin {
            for &(j_id, w) in row {
                joints_bytes.extend_from_slice(&j_id.to_le_bytes());
                weights_bytes.extend_from_slice(&w.to_le_bytes());
            }
        }
        attrs["JOINTS_0"] =
            crate::assemble::accessor(doc, bin, &joints_bytes, "VEC4", verts.len(), 5123)?;
        attrs["WEIGHTS_0"] =
            crate::assemble::accessor(doc, bin, &weights_bytes, "VEC4", verts.len(), 5126)?;
    }
    // The rebuilt surface has new vertices, so per-vertex data other than position, normal and skin is not carried.
    if let Ok(old) = prim["attributes"].obj() {
        for name in old.keys().filter(|k| attrs[k.as_str()] == J::Null) {
            *dropped.attributes.entry(name.clone()).or_default() += 1;
        }
    }
    if let J::Obj(p_obj) = prim {
        p_obj.insert("attributes".into(), std::mem::take(&mut attrs));
        p_obj.insert("indices".into(), idx_acc);
        if p_obj.contains_key("mode") {
            p_obj.insert("mode".into(), num(4));
        }
        if p_obj.remove("targets").is_some() {
            dropped.targets += 1;
        }
    }
    Ok(())
}

enum Operation {
    Polish,
    Simplify,
}

fn operation(j: &J) -> R<Operation> {
    let simplify = j["simplify_target_ratio"] != J::Null || j["simplify_max_tris"] != J::Null;
    if !simplify {
        return Ok(Operation::Polish);
    }
    if (j["mode"] != J::Null && j["mode"].s()? != "auto")
        || [
            "bevel_radius",
            "bevel_span_fraction",
            "grooves",
            "part_rules",
            "segments",
            "sdf_resolution",
            "taubin_iters",
        ]
        .iter()
        .any(|key| j[*key] != J::Null)
    {
        return fail("mesh-polish simplification cannot be combined with bevel fields");
    }
    for key in ["lock_borders", "preserve_uv_seams", "optimize_vertex_cache"] {
        if j[key] != J::Null {
            j[key].flag()?;
        }
    }
    Ok(Operation::Simplify)
}

fn sdf_resolution(j: &J) -> R<usize> {
    j["sdf_resolution"].opt_u(56)
}
/// Polish work is the SDF grid: up to `sdf_resolution` voxels per axis for each part that is
/// filleted through it (`sdf_parts: None` in a dry run counts one).
fn polish_cost(sdf_res: usize, sdf_parts: Option<usize>, sim_s: Option<f64>) -> J {
    let voxels = sdf_res.saturating_pow(3);
    crate::cost::entry(
        &[
            ("voxels_per_part", num(voxels)),
            ("sdf_parts", sdf_parts.map_or(J::Null, num)),
        ],
        voxels.saturating_mul(sdf_parts.unwrap_or(1)) as f64,
        "voxels",
        &[("sdf_resolution", 0.125)],
        sim_s,
    )
}
/// Dry-run cost: only `mode: sdf_fillet` sends parts through the SDF before the model is seen;
/// `part_rules` may still route some elsewhere, so the part count stays unknown.
pub(crate) fn estimate_cost(j: &J) -> Option<J> {
    let polish = matches!(operation(j), Ok(Operation::Polish));
    if !polish || j["mode"].s().ok() != Some("sdf_fillet") {
        return None;
    }
    Some(polish_cost(sdf_resolution(j).ok()?, None, None))
}
pub fn execute(m: &Model, j: &J) -> R<J> {
    let started = std::time::Instant::now();
    if let Operation::Simplify = operation(j)? {
        let mut result = crate::mesh_simplify::execute(m, j)?;
        let faces: usize = m.meshes.iter().map(|s| s.triangles.len()).sum();
        let sim_s = started.elapsed().as_secs_f64();
        let counts = [("faces_before", num(faces))];
        let cost = crate::cost::entry(&counts, faces as f64, "faces", &[], Some(sim_s));
        crate::cost::attach(&mut result, vec![("mesh_simplify", cost)]);
        return Ok(result);
    }
    if m.meshes.is_empty() {
        return fail("mesh-polish requires a model with at least one mesh primitive");
    }
    let default_mode = PolishMode::parse(j["mode"].s().unwrap_or("auto"))?;
    let default_angle = j["angle_deg"].opt_f(45.0)?;
    let default_segments = j["segments"].opt_u(2)?;
    let explicit_radius = if j["bevel_radius"] == J::Null {
        None
    } else {
        let r = j["bevel_radius"].f()?;
        if !r.is_finite() || r <= 0.0 {
            return fail("mesh-polish bevel_radius must be positive");
        }
        Some(r)
    };
    let span_fraction = j["bevel_span_fraction"].opt_f(0.36)?;
    let sdf_res = sdf_resolution(j)?;
    let taubin_iters = j["taubin_iters"].opt_u(4)?;

    let mut rules = Vec::<PartRule>::new();
    if let Ok(items) = j["part_rules"].items() {
        for r in items {
            let pattern = r["match"].s()?.to_owned();
            let mode = if r["mode"] == J::Null {
                None
            } else {
                Some(PolishMode::parse(r["mode"].s()?)?)
            };
            let bevel_radius = if r["bevel_radius"] == J::Null {
                None
            } else {
                let br = r["bevel_radius"].f()?;
                if !br.is_finite() || br <= 0.0 {
                    return fail("part_rules bevel_radius must be positive");
                }
                Some(br)
            };
            let segments = if r["segments"] == J::Null {
                None
            } else {
                Some(r["segments"].u()?)
            };
            let angle_deg = if r["angle_deg"] == J::Null {
                None
            } else {
                Some(r["angle_deg"].f()?)
            };
            let preserve_sharp = r["preserve_sharp"] == J::Bool(true);
            rules.push(PartRule {
                pattern,
                mode,
                bevel_radius,
                segments,
                angle_deg,
                preserve_sharp,
            });
        }
    }

    let mut grooves = Vec::<GrooveSpec>::new();
    if let Ok(items) = j["grooves"].items() {
        for g in items {
            let kind_str = g["kind"].s()?;
            let width = g["width"].f()?;
            let depth = g["depth"].f()?;
            if !width.is_finite() || width <= 0.0 || !depth.is_finite() || depth <= 0.0 {
                return fail("groove width and depth must be positive");
            }
            let profile = GrooveProfile::parse(g["profile"].s().unwrap_or("v"))?;
            let part_pattern = g["part"].s().ok().map(str::to_owned);
            let kind = match kind_str {
                "plane_ring" => {
                    let point = V::from(g["point"].numbers::<3>()?);
                    let normal_v = V::from(g["normal"].numbers::<3>()?);
                    if normal_v.len() < 1e-12 {
                        return fail("plane_ring normal cannot be zero");
                    }
                    GrooveKind::PlaneRing {
                        point,
                        normal: normal_v.unit(),
                    }
                }
                "collar_groove" => {
                    let center = V::from(g["center"].numbers::<3>()?);
                    let axis_v = V::from(g["axis"].numbers::<3>()?);
                    if axis_v.len() < 1e-12 {
                        return fail("collar_groove axis cannot be zero");
                    }
                    // Ranges (radius >= 0, radius_tol > 0) are checked by the request schema.
                    let radius = if g["radius"] == J::Null {
                        None
                    } else {
                        Some(g["radius"].f()?)
                    };
                    let radius_tol = if g["radius_tol"] == J::Null {
                        None
                    } else {
                        Some(g["radius_tol"].f()?)
                    };
                    GrooveKind::CollarGroove {
                        center,
                        axis: axis_v.unit(),
                        radius,
                        radius_tol,
                    }
                }
                "line_groove" => {
                    let start = V::from(g["start"].numbers::<3>()?);
                    let end = V::from(g["end"].numbers::<3>()?);
                    GrooveKind::LineGroove { start, end }
                }
                _ => return fail("groove kind must be plane_ring, collar_groove, or line_groove"),
            };
            grooves.push(GrooveSpec {
                kind,
                part_pattern,
                width,
                depth,
                profile,
            });
        }
    }

    // Measurement only: the razor/topology/flow numbers do not depend on a stage, so no verdict is requested.
    let qa_req = obj([
        ("op", st("mesh-qa")),
        ("style", st("hard_surface")),
        ("razor_angle_deg", J::Num(default_angle)),
    ]);
    let before_qa = crate::mesh_qa::execute(m, &qa_req)?;
    let razor_before = before_qa["edge_finish"]["razor_edge_ratio"]
        .f()
        .unwrap_or(0.0);

    let ws = m.world(&m.rest);
    let mut doc = m.doc.clone();
    let mut bin = m.bin.clone();

    let mut group = BTreeMap::<usize, Vec<&Mesh>>::new();
    for mesh in &m.meshes {
        group.entry(mesh.node).or_default().push(mesh);
    }
    let polished_nodes: BTreeSet<usize> = group.keys().copied().collect();
    let mut uses = vec![0usize; m.doc["meshes"].items()?.len()];
    for n in m.doc["nodes"].items()? {
        if let Ok(mid) = n["mesh"].u() {
            uses[mid] += 1;
        }
    }

    let mut part_reports = Vec::<J>::new();
    let mut grooves_applied = 0usize;
    let mut faces_before = 0usize;
    let mut faces_after = 0usize;
    let mut sdf_parts = 0usize;
    // Algorithms that actually ran, in part order.
    let mut algos = Vec::<&str>::new();
    // Applied bevel radii of every part, world units.
    let mut applied_all = Vec::<f64>::new();
    // Radius field -> (requested value, smallest applied radius) where the edge-span cap cut it.
    let mut capped = BTreeMap::<String, (J, f64)>::new();
    let mut dropped = Dropped::default();

    for (node_idx, meshes) in group {
        let mid = m.doc["nodes"].items()?[node_idx]["mesh"].u()?;
        let node_name = m.names.get(node_idx).map(String::as_str).unwrap_or("");
        let mesh_name = m.doc["meshes"].items()?[mid]["name"].s().unwrap_or("");
        let mut data = m.doc["meshes"].items()?[mid].clone();
        if let J::Obj(map) = &mut data {
            map.remove("weights");
        }
        let node_xf = ws[node_idx];

        if let J::Arr(ps) = &mut data["primitives"] {
            for (pi, (mesh, prim)) in meshes.iter().zip(ps.iter_mut()).enumerate() {
                crate::system::check_canceled()?;
                let mat_name = mesh
                    .material
                    .and_then(|mi| m.doc["materials"].items().ok()?.get(mi))
                    .and_then(|mat| mat["name"].s().ok())
                    .unwrap_or("");
                let labels = [node_name, mesh_name, mat_name];

                // Last matching rule wins so specific overrides trump wildcards like "*"
                let rule_at = rules
                    .iter()
                    .rposition(|r| match_labels(&r.pattern, &labels));
                let matched_rule = rule_at.map(|ri| &rules[ri]);
                // Dotted request path of the field that set `key` for this part.
                let source = |key: &str, from_rule: bool| match rule_at {
                    Some(ri) if from_rule => format!("part_rules.{ri}.{key}"),
                    _ => key.to_owned(),
                };

                let req_mode = matched_rule.and_then(|r| r.mode).unwrap_or(default_mode);
                let mode_field = source("mode", matched_rule.is_some_and(|r| r.mode.is_some()));
                let eff_angle = matched_rule
                    .and_then(|r| r.angle_deg)
                    .unwrap_or(default_angle);
                let eff_segs = matched_rule
                    .and_then(|r| r.segments)
                    .unwrap_or(default_segments);
                let preserve_sharp = matched_rule.is_some_and(|r| r.preserve_sharp);

                let (_, _, local_diag) = bounds_of(&mesh.verts);
                let xf_scale = ((node_xf.0[0].len() + node_xf.0[1].len() + node_xf.0[2].len())
                    / 3.0)
                    .max(1e-6);
                let world_radius = matched_rule
                    .and_then(|r| r.bevel_radius)
                    .or(explicit_radius)
                    .unwrap_or((local_diag * xf_scale) * 0.008);
                let local_radius = (world_radius / xf_scale).max(1e-5);

                faces_before += mesh.triangles.len();
                let welded = weld_positions(&mesh.verts, &mesh.triangles);
                let topo = inspect_topology(&welded, eff_angle);

                let local_grooves: Vec<GrooveSpec> = grooves
                    .iter()
                    .filter(|g| {
                        g.part_pattern
                            .as_ref()
                            .is_none_or(|pat| match_labels(pat, &labels))
                    })
                    .map(|g| g.to_local(node_xf))
                    .collect();

                let mut active_grooves = 0usize;
                for g in &local_grooves {
                    let hits_vert = welded.pos.iter().any(|&p| g.displacement_at(p) > 0.0);
                    let crosses_tri = welded.tris.iter().any(|&[a, b, c]| {
                        let pts = [welded.pos[a], welded.pos[b], welded.pos[c]];
                        match &g.kind {
                            GrooveKind::PlaneRing { point, normal } => {
                                let s = pts.map(|p| (p - *point).dot(*normal));
                                (s[0] <= 0.0 || s[1] <= 0.0 || s[2] <= 0.0)
                                    && (s[0] >= 0.0 || s[1] >= 0.0 || s[2] >= 0.0)
                            }
                            GrooveKind::CollarGroove { center, axis, .. } => {
                                let s = pts.map(|p| (p - *center).dot(*axis));
                                (s[0] <= 0.0 || s[1] <= 0.0 || s[2] <= 0.0)
                                    && (s[0] >= 0.0 || s[1] >= 0.0 || s[2] >= 0.0)
                            }
                            GrooveKind::LineGroove { .. } => false,
                        }
                    });
                    if hits_vert || crosses_tri {
                        active_grooves += 1;
                    }
                }
                grooves_applied += active_grooves;

                let mut used_algo: &str;
                // Bevel offset applied to each beveled edge (one entry for an SDF fillet), local units.
                let mut offsets = Vec::<f64>::new();
                let mut polished = if preserve_sharp {
                    used_algo = "preserve_sharp";
                    if local_grooves.is_empty() {
                        welded
                    } else {
                        engrave_grooves_manifold(welded, &local_grooves)
                    }
                } else {
                    let mode = match req_mode {
                        PolishMode::Auto if topo.watertight && !topo.multi_shell => {
                            PolishMode::EdgeBevel
                        }
                        PolishMode::Auto => PolishMode::SdfFillet,
                        resolved => resolved,
                    };
                    let bevel_try = if mode == PolishMode::EdgeBevel {
                        let min_gw = local_grooves
                            .iter()
                            .map(|g| g.width)
                            .fold(f64::INFINITY, f64::min);
                        edge_bevel_manifold(
                            &welded,
                            eff_angle,
                            local_radius,
                            span_fraction,
                            eff_segs,
                            min_gw,
                        )
                        .filter(|(b, _)| {
                            !topo.watertight
                                || inspect_topology(&weld_positions(&b.pos, &b.tris), eff_angle)
                                    .watertight
                        })
                    } else {
                        None
                    };
                    if let Some((beveled, applied)) = bevel_try {
                        used_algo = "edge_bevel";
                        offsets = applied;
                        if local_grooves.is_empty() {
                            beveled
                        } else {
                            engrave_grooves_manifold(beveled, &local_grooves)
                        }
                    } else {
                        if mode == PolishMode::EdgeBevel {
                            crate::system::adjusted(
                                &mode_field,
                                st(req_mode.as_str()),
                                st("sdf_fillet"),
                                "edge_bevel_failed",
                            );
                        }
                        sdf_parts += 1;
                        let filleted = sdf_fillet_mesh(
                            &welded,
                            local_radius,
                            sdf_res,
                            taubin_iters,
                            &local_grooves,
                        )?;
                        match filleted {
                            Some(filleted) => {
                                used_algo = "sdf_fillet";
                                offsets.push(local_radius);
                                filleted
                            }
                            None => {
                                used_algo = "unchanged";
                                welded
                            }
                        }
                    }
                };

                if polished.tris.is_empty() {
                    polished = welded_fallback(mesh);
                    used_algo = "unchanged";
                    offsets.clear();
                }
                if used_algo == "unchanged" {
                    let (field, got) = if preserve_sharp {
                        (source("preserve_sharp", true), J::Bool(true))
                    } else {
                        (mode_field, st(req_mode.as_str()))
                    };
                    crate::system::adjusted(&field, got, st("unchanged"), "no_surface_produced");
                }
                if !algos.contains(&used_algo) {
                    algos.push(used_algo);
                }
                let applied: Vec<f64> = offsets.iter().map(|o| o * xf_scale).collect();
                if offsets.iter().any(|&o| o < local_radius) {
                    let from_rule = matched_rule.is_some_and(|r| r.bevel_radius.is_some());
                    let got = matched_rule
                        .and_then(|r| r.bevel_radius)
                        .or(explicit_radius)
                        .map_or(J::Null, J::Num);
                    let low = applied.iter().copied().fold(f64::INFINITY, f64::min);
                    let row = capped
                        .entry(source("bevel_radius", from_rule))
                        .or_insert((got, low));
                    row.1 = row.1.min(low);
                }
                let (applied_min, applied_mean) = min_mean(&applied);
                applied_all.extend(applied);

                // Recompute clean area/angle-weighted normals (preserve sharp crease breaks on preserve_sharp parts)
                let crease_split = if preserve_sharp {
                    eff_angle.min(50.0)
                } else {
                    32.0
                };
                let (out_pos, out_nrm, out_tris) =
                    build_weighted_normals_and_split(&polished, crease_split);
                faces_after += out_tris.len();
                let skin_weights = transfer_skin_weights(m, mesh, prim, &out_pos)?;
                write_primitive_geometry(
                    &mut doc,
                    &mut bin,
                    prim,
                    &out_pos,
                    &out_nrm,
                    &out_tris,
                    skin_weights.as_deref(),
                    &mut dropped,
                )?;

                let label = if !node_name.is_empty() {
                    node_name.to_owned()
                } else if !mesh_name.is_empty() {
                    mesh_name.to_owned()
                } else {
                    format!("node_{node_idx}_prim_{pi}")
                };
                part_reports.push(obj([
                    ("part", st(&label)),
                    ("algorithm", st(used_algo)),
                    ("bevel_radius", J::Num((world_radius * 1e5).round() / 1e5)),
                    ("bevel_radius_applied_min", applied_min),
                    ("bevel_radius_applied_mean", applied_mean),
                    ("preserve_sharp", J::Bool(preserve_sharp)),
                    ("sharp_edges_input", num(topo.sharp_edge_count)),
                    ("grooves_matched", num(active_grooves)),
                    ("faces_after", num(out_tris.len())),
                ]));
            }
        }

        uses[mid] -= 1;
        let id = if uses[mid] == 0 {
            let J::Arr(ms) = &mut doc["meshes"] else {
                return fail("missing meshes");
            };
            ms[mid] = data;
            mid
        } else {
            doc["meshes"].push(data)?
        };
        if let J::Arr(ns) = &mut doc["nodes"] {
            ns[node_idx]["mesh"] = num(id);
            if let J::Obj(map) = &mut ns[node_idx] {
                map.remove("weights");
            }
        }
    }

    for (field, (got, used)) in capped {
        crate::system::adjusted(&field, got, J::Num(used), "capped_by_edge_span");
    }

    let mut remove_empty_animations = false;
    if let Some(J::Arr(animations)) = doc.get_mut("animations") {
        for animation in animations.iter_mut() {
            if let J::Arr(channels) = &mut animation["channels"] {
                let before = channels.len();
                // Morph-weight channels of remeshed nodes; an animation left with 0 channels is removed below.
                channels.retain(|channel| {
                    channel["target"]["path"].s().ok() != Some("weights")
                        || !channel["target"]["node"]
                            .u()
                            .is_ok_and(|id| polished_nodes.contains(&id))
                });
                dropped.weight_channels += before - channels.len();
            }
            let used: BTreeSet<_> = animation["channels"]
                .items()?
                .iter()
                .map(|channel| channel["sampler"].u())
                .collect::<R<_>>()?;
            let samplers = animation["samplers"].items()?;
            let mut remap = BTreeMap::new();
            let mut kept = Vec::new();
            for id in used {
                remap.insert(id, kept.len());
                kept.push(samplers.get(id).ok_or("invalid animation sampler")?.clone());
            }
            animation["samplers"] = arr(kept);
            if let J::Arr(channels) = &mut animation["channels"] {
                for channel in channels {
                    channel["sampler"] = num(remap[&channel["sampler"].u()?]);
                }
            }
        }
        animations.retain(|a| !a["channels"].items().map_or(true, |c| c.is_empty()));
        remove_empty_animations = animations.is_empty();
    }
    dropped.report();
    if remove_empty_animations && let J::Obj(root) = &mut doc {
        root.remove("animations");
    }

    if doc["extensionsUsed"]
        .list()?
        .iter()
        .all(|e| e.s().ok() == Some("KHR_mesh_quantization"))
    {
        bin = crate::retopo::compact_buffers(&mut doc, &bin)?;
    }

    let dst = Path::new(j["output"].s()?);
    let out = crate::model::write_glb(doc, &bin, &[], dst)?;
    let reloaded = Model::load(&out.tmp)?;
    let after_qa = crate::mesh_qa::execute(&reloaded, &qa_req)?;
    out.finish()?;

    let razor_after = after_qa["edge_finish"]["razor_edge_ratio"]
        .f()
        .unwrap_or(0.0);
    let wt = after_qa["topology"]["watertight"] == J::Bool(true);
    let pinch = after_qa["surface_flow"]["shading_pinch_count"]
        .u()
        .unwrap_or(0);
    let sliver = after_qa["surface_flow"]["sliver_face_ratio"]
        .f()
        .unwrap_or(0.0);
    let mode_used = algos.join("+");
    let (applied_min, applied_mean) = min_mean(&applied_all);

    let summary = format!(
        "POLISH=DONE MODE={} WT={} RAZOR={:.1}%->{:.1}% PINCH={} SLIVER={:.1}% GROOVES={}",
        mode_used,
        if wt { "ok" } else { "open" },
        razor_before * 100.0,
        razor_after * 100.0,
        pinch,
        sliver * 100.0,
        grooves_applied
    );
    let with_cost = |mut result: J| {
        let sim_s = started.elapsed().as_secs_f64();
        let cost = polish_cost(sdf_res, Some(sdf_parts), Some(sim_s));
        crate::cost::attach(&mut result, vec![("mesh_polish", cost)]);
        result
    };

    if j["compact"] == J::Bool(true) {
        return Ok(with_cost(obj([
            ("ok", J::Bool(true)),
            ("op", st("mesh-polish")),
            ("summary", st(&summary)),
            ("mode", st(&mode_used)),
            ("bevel_radius_applied_min", applied_min),
            ("bevel_radius_applied_mean", applied_mean),
            ("output", st(&dst.to_string_lossy())),
        ])));
    }

    Ok(with_cost(obj([
        ("ok", J::Bool(true)),
        ("op", st("mesh-polish")),
        ("summary", st(&summary)),
        ("mode", st(&mode_used)),
        ("bevel_radius_applied_min", applied_min),
        ("bevel_radius_applied_mean", applied_mean),
        ("output", st(&dst.to_string_lossy())),
        ("faces_before", num(faces_before)),
        ("faces_after", num(faces_after)),
        ("razor_edge_ratio_before", J::Num(razor_before)),
        ("razor_edge_ratio_after", J::Num(razor_after)),
        ("watertight", J::Bool(wt)),
        ("shading_pinch_count", num(pinch)),
        ("sliver_face_ratio", J::Num(sliver)),
        ("grooves_applied", num(grooves_applied)),
        ("parts", arr(part_reports)),
    ])))
}

/// (min, mean) of the values, both null when there are none.
fn min_mean(v: &[f64]) -> (J, J) {
    if v.is_empty() {
        return (J::Null, J::Null);
    }
    let min = v.iter().copied().fold(f64::INFINITY, f64::min);
    (J::Num(min), J::Num(v.iter().sum::<f64>() / v.len() as f64))
}

fn welded_fallback(mesh: &Mesh) -> TriMesh {
    TriMesh {
        pos: mesh.verts.clone(),
        tris: mesh.triangles.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notched_cube_trimesh() -> TriMesh {
        // 2x2x2 cube [0,2]^3 with the [1,2]^3 octant removed, built via 6-neighborhood voxel faces
        // so (1,1,1) is a closed manifold concave 3-edge inner corner with outward normals (+X,+Y,+Z).
        let occ = |x: isize, y: isize, z: isize| -> bool {
            (0..=1).contains(&x)
                && (0..=1).contains(&y)
                && (0..=1).contains(&z)
                && !(x == 1 && y == 1 && z == 1)
        };
        let mut vid = BTreeMap::<[usize; 3], usize>::new();
        let mut pos = Vec::<V>::new();
        let mut vert = |x: isize, y: isize, z: isize| -> usize {
            let key = [x as usize, y as usize, z as usize];
            if let Some(&id) = vid.get(&key) {
                return id;
            }
            let id = pos.len();
            pos.push(V(x as f64, y as f64, z as f64));
            vid.insert(key, id);
            id
        };
        let mut tris = Vec::<[usize; 3]>::new();
        let mut push_quad = |q: [[isize; 3]; 4]| {
            let i0 = vert(q[0][0], q[0][1], q[0][2]);
            let i1 = vert(q[1][0], q[1][1], q[1][2]);
            let i2 = vert(q[2][0], q[2][1], q[2][2]);
            let i3 = vert(q[3][0], q[3][1], q[3][2]);
            tris.push([i0, i1, i2]);
            tris.push([i0, i2, i3]);
        };
        for x in 0..=1 {
            for y in 0..=1 {
                for z in 0..=1 {
                    if !occ(x, y, z) {
                        continue;
                    }
                    if !occ(x + 1, y, z) {
                        push_quad([
                            [x + 1, y, z],
                            [x + 1, y + 1, z],
                            [x + 1, y + 1, z + 1],
                            [x + 1, y, z + 1],
                        ]);
                    }
                    if !occ(x - 1, y, z) {
                        push_quad([[x, y, z], [x, y, z + 1], [x, y + 1, z + 1], [x, y + 1, z]]);
                    }
                    if !occ(x, y + 1, z) {
                        push_quad([
                            [x, y + 1, z],
                            [x, y + 1, z + 1],
                            [x + 1, y + 1, z + 1],
                            [x + 1, y + 1, z],
                        ]);
                    }
                    if !occ(x, y - 1, z) {
                        push_quad([[x, y, z], [x + 1, y, z], [x + 1, y, z + 1], [x, y, z + 1]]);
                    }
                    if !occ(x, y, z + 1) {
                        push_quad([
                            [x, y, z + 1],
                            [x + 1, y, z + 1],
                            [x + 1, y + 1, z + 1],
                            [x, y + 1, z + 1],
                        ]);
                    }
                    if !occ(x, y, z - 1) {
                        push_quad([[x, y, z], [x, y + 1, z], [x + 1, y + 1, z], [x + 1, y, z]]);
                    }
                }
            }
        }
        TriMesh { pos, tris }
    }

    #[test]
    fn edge_bevel_concave_corner_caps_keep_consistent_outward_winding() {
        let tm = notched_cube_trimesh();
        let diag = V(1.0, 1.0, 1.0).unit();
        for segments in [1usize, 2usize] {
            let (out, _) = edge_bevel_manifold(&tm, 45.0, 0.08, 0.25, segments, f64::INFINITY)
                .expect("manifold notched cube should bevel cleanly");

            let mut dir_counts = BTreeMap::<(usize, usize), usize>::new();
            for &[a, b, c] in &out.tris {
                for (u, v) in [(a, b), (b, c), (c, a)] {
                    *dir_counts.entry((u, v)).or_insert(0) += 1;
                }
            }
            assert!(
                !dir_counts.is_empty(),
                "bevel output must not be empty for segments={segments}"
            );
            for (&(u, v), &cnt) in &dir_counts {
                assert_eq!(
                    cnt, 1,
                    "segments={segments}: directed edge ({u}, {v}) count={cnt} (expected 1)"
                );
                assert_eq!(
                    dir_counts.get(&(v, u)).copied().unwrap_or(0),
                    1,
                    "segments={segments}: opposite directed edge ({v}, {u}) missing"
                );
            }

            let corner = V(1.0, 1.0, 1.0);
            let corner_tris: Vec<[usize; 3]> = out
                .tris
                .iter()
                .copied()
                .filter(|&[a, b, c]| {
                    let centroid = (out.pos[a] + out.pos[b] + out.pos[c]) * (1.0 / 3.0);
                    (centroid - corner).len() < 0.20
                })
                .collect();
            assert!(
                !corner_tris.is_empty(),
                "segments={segments}: expected corner-cap triangles near concave corner (1,1,1)"
            );
            for t in corner_tris {
                let n = tri_normal(&out.pos, t);
                assert!(
                    n.dot(diag) > 0.0,
                    "segments={segments}: concave corner tri {t:?} has inward normal {n:?}"
                );
            }
        }
    }
}
