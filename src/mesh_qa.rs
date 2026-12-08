use crate::{
    R, fail,
    json::*,
    math::V,
    mesh_health::{analyze_model, tri_aspect_ratio, tri_min_angle_rad},
    model::{Model, World},
};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

fn round4(x: f64) -> f64 {
    if !x.is_finite() {
        0.0
    } else {
        (x * 10_000.0).round() / 10_000.0
    }
}

fn round2(x: f64) -> f64 {
    if !x.is_finite() {
        0.0
    } else {
        (x * 100.0).round() / 100.0
    }
}

fn quantize_with_scale(p: V, scale: f64) -> [i64; 3] {
    let q = |x: f64| (x * scale).clamp(-9e15, 9e15).round() as i64;
    [q(p.0), q(p.1), q(p.2)]
}

#[derive(Clone, Copy)]
struct GlobalTri {
    mesh_idx: usize,
    w: [usize; 3],
    orig: [usize; 3],
    normal: V,
    centroid: V,
    area: f64,
}

#[derive(Clone)]
struct ManifoldEdge {
    u: usize,
    v: usize,
    f0: usize,
    f1: usize,
    len: f64,
    angle_deg: f64,
    signed_sign: f64, // +1.0 convex, -1.0 concave
    is_razor: bool,
}

struct WeldedAnalysis {
    positions: Vec<Vec<V>>,
    normals: Vec<Vec<V>>,
    diag: f64,
    welded_verts: Vec<Vec<usize>>,
    welded_pos: Vec<V>,
    tris: Vec<GlobalTri>,
    tri_offset: Vec<usize>,
    edges: Vec<ManifoldEdge>,
    vert_edges: Vec<Vec<usize>>,
    tri_edges: Vec<[Option<usize>; 3]>,
}

fn analyze_welded(m: &Model, world: &World, razor_angle_deg: f64) -> WeldedAnalysis {
    let mut positions = Vec::with_capacity(m.meshes.len());
    let mut normals = Vec::with_capacity(m.meshes.len());
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for mesh in &m.meshes {
        let pts = mesh.skin(world);
        for p in &pts {
            let a = p.a();
            for k in 0..3 {
                lo[k] = lo[k].min(a[k]);
                hi[k] = hi[k].max(a[k]);
            }
        }
        positions.push(pts);
        normals.push(mesh.skin_normals(world));
    }
    let diag = if lo[0].is_finite() {
        (V::from(hi) - V::from(lo)).len().max(1e-4)
    } else {
        1.0
    };
    let weld_scale = 1e4 / diag.max(1e-4);

    let mut weld_map = BTreeMap::<[i64; 3], usize>::new();
    let mut welded_pos = Vec::new();
    let mut welded_verts = Vec::with_capacity(m.meshes.len());
    for pts in &positions {
        let mut ids = Vec::with_capacity(pts.len());
        for &p in pts {
            let key = quantize_with_scale(p, weld_scale);
            let id = *weld_map.entry(key).or_insert_with(|| {
                let next = welded_pos.len();
                welded_pos.push(p);
                next
            });
            ids.push(id);
        }
        welded_verts.push(ids);
    }

    let mut tris = Vec::new();
    let mut tri_offset = Vec::with_capacity(m.meshes.len());
    let mut edge_faces = BTreeMap::<(usize, usize), Vec<usize>>::new();
    for (mesh_idx, mesh) in m.meshes.iter().enumerate() {
        tri_offset.push(tris.len());
        let pts = &positions[mesh_idx];
        let wids = &welded_verts[mesh_idx];
        for &orig in &mesh.triangles {
            let p0 = pts[orig[0]];
            let p1 = pts[orig[1]];
            let p2 = pts[orig[2]];
            let cross = (p1 - p0).cross(p2 - p0);
            let area2 = cross.len();
            let normal = if area2 > 1e-14 {
                cross * (1.0 / area2)
            } else {
                V::default()
            };
            let w = [wids[orig[0]], wids[orig[1]], wids[orig[2]]];
            let gti = tris.len();
            tris.push(GlobalTri {
                mesh_idx,
                w,
                orig,
                normal,
                centroid: (p0 + p1 + p2) * (1.0 / 3.0),
                area: 0.5 * area2,
            });
            for k in 0..3 {
                let u0 = w[k];
                let u1 = w[(k + 1) % 3];
                if u0 != u1 {
                    edge_faces
                        .entry((u0.min(u1), u0.max(u1)))
                        .or_default()
                        .push(gti);
                }
            }
        }
    }

    let mut edges = Vec::new();
    let mut vert_edges = vec![Vec::new(); welded_pos.len()];
    let mut tri_edges = vec![[None; 3]; tris.len()];
    let mut edge_lookup = BTreeMap::<(usize, usize), usize>::new();

    for ((u, v), faces) in edge_faces {
        if faces.len() != 2 {
            continue;
        }
        let (f0, f1) = (faces[0], faces[1]);
        let t0 = &tris[f0];
        let t1 = &tris[f1];
        if t0.area <= 1e-12 || t1.area <= 1e-12 {
            continue;
        }
        let n0 = t0.normal;
        let n1 = t1.normal;
        let cos_a = n0.dot(n1).clamp(-1.0, 1.0);
        let angle_deg = cos_a.acos().to_degrees();
        let d = t1.centroid - t0.centroid;
        let signed_sign = if n0.dot(d) <= 0.0 { 1.0 } else { -1.0 };
        let len = (welded_pos[v] - welded_pos[u]).len();

        let ei = edges.len();
        edges.push(ManifoldEdge {
            u,
            v,
            f0,
            f1,
            len,
            angle_deg,
            signed_sign,
            is_razor: false,
        });
        edge_lookup.insert((u, v), ei);
        vert_edges[u].push(ei);
        vert_edges[v].push(ei);
    }

    for (ti, tri) in tris.iter().enumerate() {
        for k in 0..3 {
            let a = tri.w[k];
            let b = tri.w[(k + 1) % 3];
            if a != b {
                tri_edges[ti][k] = edge_lookup.get(&(a.min(b), a.max(b))).copied();
            }
        }
    }

    // Second pass: classify razor edges vs smooth bevel strip folds.
    // An edge with dihedral >= razor_angle_deg is razor UNLESS theta < 55 deg AND
    // at least one incident face is a narrow bevel strip (min_alt < 0.14*diag and < 0.45*len)
    // whose other edge on that face (or across a coplanar diagonal on a quad bevel strip)
    // is also a same-sign fold (10..55 deg).
    let edge_meta: Vec<(f64, f64, usize, usize)> = edges
        .iter()
        .map(|e| (e.angle_deg, e.signed_sign, e.f0, e.f1))
        .collect();

    for (ei, edge) in edges.iter_mut().enumerate() {
        if edge.angle_deg < razor_angle_deg {
            continue;
        }
        let mut part_of_bevel_strip = false;
        if edge.angle_deg < 55.0 {
            for fi in [edge.f0, edge.f1] {
                let face = &tris[fi];
                let alt_f = if edge.len > 1e-12 {
                    2.0 * face.area / edge.len
                } else {
                    0.0
                };
                if alt_f > 0.0 && alt_f < 0.14 * diag && alt_f < 0.45 * edge.len {
                    let has_partner = tri_edges[fi].iter().flatten().any(|&oei| {
                        if oei == ei {
                            return false;
                        }
                        let (oa, osign, of0, of1) = edge_meta[oei];
                        if osign == edge.signed_sign && oa >= 10.0 && oa < 55.0 {
                            return true;
                        }
                        if oa < 5.0 {
                            let adj_f = if of0 == fi { of1 } else { of0 };
                            return tri_edges[adj_f].iter().flatten().any(|&nei| {
                                let (na, nsign, _, _) = edge_meta[nei];
                                nei != oei && nsign == edge.signed_sign && na >= 10.0 && na < 55.0
                            });
                        }
                        false
                    });
                    if has_partner {
                        part_of_bevel_strip = true;
                        break;
                    }
                }
            }
        }
        edge.is_razor = !part_of_bevel_strip;
    }

    WeldedAnalysis {
        positions,
        normals,
        diag,
        welded_verts,
        welded_pos,
        tris,
        tri_offset,
        edges,
        vert_edges,
        tri_edges,
    }
}

/// Shared geometric curvature + razor-edge classification for the `"curvature"` AOV pass
/// and `shape-diff` internal ridge matching.
///
/// Returns `(per_mesh_vertex_curvature, per_mesh_tri_razor_mask)`:
/// - `per_mesh_vertex_curvature`: `[-1.0..=1.0]` signed mean incident dihedral curvature,
///   or `>= 2.0` when incident to an un-beveled razor edge.
/// - `per_mesh_tri_razor_mask`: 1 byte per triangle (`bit0` = edge `(0,1)`, `bit1` = `(1,2)`, `bit2` = `(2,0)`).
pub(crate) fn vertex_curvature_markers(
    m: &Model,
    world: &World,
    razor_angle_deg: f64,
) -> (Vec<Vec<f32>>, Vec<Vec<u8>>) {
    let wa = analyze_welded(m, world, razor_angle_deg);
    let mut w_sum = vec![0.0f64; wa.welded_pos.len()];
    let mut w_weight = vec![0.0f64; wa.welded_pos.len()];
    let mut w_razor_ang = vec![0.0f64; wa.welded_pos.len()];

    for e in &wa.edges {
        let s_k = e.signed_sign * (e.angle_deg / 60.0).clamp(0.0, 1.0);
        let wt = e.len.max(1e-6);
        for v in [e.u, e.v] {
            w_sum[v] += s_k * wt;
            w_weight[v] += wt;
            if e.is_razor {
                w_razor_ang[v] = w_razor_ang[v].max(e.angle_deg);
            }
        }
    }

    let mut vert_curv = Vec::with_capacity(m.meshes.len());
    let mut tri_masks = Vec::with_capacity(m.meshes.len());
    for (mi, mesh) in m.meshes.iter().enumerate() {
        let wids = &wa.welded_verts[mi];
        let mut vc = Vec::with_capacity(mesh.verts.len());
        for &wid in wids {
            if w_razor_ang[wid] > 0.0 {
                vc.push((2.0 + w_razor_ang[wid] / 180.0) as f32);
            } else if w_weight[wid] > 0.0 {
                vc.push((w_sum[wid] / w_weight[wid]).clamp(-1.0, 1.0) as f32);
            } else {
                vc.push(0.0);
            }
        }
        vert_curv.push(vc);

        let off = wa.tri_offset[mi];
        let mut tm = Vec::with_capacity(mesh.triangles.len());
        for ti in 0..mesh.triangles.len() {
            let mut mask = 0u8;
            for (k, eo) in wa.tri_edges[off + ti].iter().enumerate() {
                if let Some(ei) = eo
                    && wa.edges[*ei].is_razor
                {
                    mask |= 1u8 << k;
                }
            }
            tm.push(mask);
        }
        tri_masks.push(tm);
    }

    (vert_curv, tri_masks)
}

/// Pure signed mean curvature in `[-1.0, 1.0]` per vertex for high-to-low `bake-maps`
/// (`0.0` flat, `> 0.0` convex bevels, `< 0.0` concave grooves/crevices).
pub(crate) fn signed_vertex_curvature(m: &Model, world: &World) -> Vec<Vec<f32>> {
    let wa = analyze_welded(m, world, 179.0);
    let mut w_sum = vec![0.0f64; wa.welded_pos.len()];
    let mut w_weight = vec![0.0f64; wa.welded_pos.len()];
    for e in &wa.edges {
        if e.angle_deg < 0.5 {
            continue;
        }
        let s_k = e.signed_sign * (e.angle_deg / 45.0).clamp(0.0, 1.0);
        let wt = e.len.max(1e-6);
        for v in [e.u, e.v] {
            w_sum[v] += s_k * wt;
            w_weight[v] += wt;
        }
    }
    m.meshes
        .iter()
        .enumerate()
        .map(|(mi, mesh)| {
            wa.welded_verts[mi]
                .iter()
                .take(mesh.verts.len())
                .map(|&wid| {
                    if w_weight[wid] > 0.0 {
                        (w_sum[wid] / w_weight[wid]).clamp(-1.0, 1.0) as f32
                    } else {
                        0.0
                    }
                })
                .collect()
        })
        .collect()
}

fn vec_aabb_union(pts: impl Iterator<Item = V>) -> ([f64; 3], [f64; 3]) {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for p in pts {
        let a = p.a();
        for k in 0..3 {
            lo[k] = lo[k].min(a[k]);
            hi[k] = hi[k].max(a[k]);
        }
    }
    if !lo[0].is_finite() {
        ([0.0; 3], [0.0; 3])
    } else {
        (lo, hi)
    }
}

fn aabb_json(lo: [f64; 3], hi: [f64; 3]) -> J {
    arr([nums(lo.map(round4)), nums(hi.map(round4))])
}

fn aabb_dist(a_lo: [f64; 3], a_hi: [f64; 3], b_lo: [f64; 3], b_hi: [f64; 3]) -> f64 {
    let mut sq = 0.0;
    for k in 0..3 {
        if a_hi[k] < b_lo[k] {
            let d = b_lo[k] - a_hi[k];
            sq += d * d;
        } else if b_hi[k] < a_lo[k] {
            let d = a_lo[k] - b_hi[k];
            sq += d * d;
        }
    }
    sq.sqrt()
}

fn part_name(m: &Model, mesh_idx: usize) -> String {
    let node = m.meshes[mesh_idx].node;
    let name = m.names.get(node).map(|s| s.as_str()).unwrap_or("");
    if name.is_empty() {
        format!("mesh_{mesh_idx}")
    } else {
        name.to_owned()
    }
}

pub fn execute(m: &Model, j: &J) -> R<J> {
    let style = j["style"].s().unwrap_or("hard_surface");
    if !matches!(style, "hard_surface" | "organic" | "stylized") {
        return fail("mesh-qa style must be hard_surface, organic, or stylized");
    }
    let stage = if j["stage"] != J::Null {
        let s = j["stage"].u()?;
        if !(1..=4).contains(&s) {
            return fail("mesh-qa stage must be 1..=4");
        }
        Some(s)
    } else {
        None
    };
    let default_razor = if style == "organic" { 45.0 } else { 35.0 };
    let razor_angle_deg = j["razor_angle_deg"].opt_f(default_razor)?;
    if !(1.0..=179.0).contains(&razor_angle_deg) {
        return fail("razor_angle_deg must be in 1..=179");
    }
    let compact = j["compact"] == J::Bool(true);

    let health = analyze_model(m);
    let world = m.world(&m.rest);
    let wa = analyze_welded(m, &world, razor_angle_deg);

    // 1. Disconnected parts & floating islands over welded vertices/triangles
    let mut adj = vec![Vec::<usize>::new(); wa.tris.len()];
    let mut vert_to_tris = vec![Vec::<usize>::new(); wa.welded_pos.len()];
    for (ti, tri) in wa.tris.iter().enumerate() {
        for &w in &tri.w {
            vert_to_tris[w].push(ti);
        }
    }
    for tris_at_v in &vert_to_tris {
        if tris_at_v.len() <= 1 {
            continue;
        }
        let first = tris_at_v[0];
        for &other in &tris_at_v[1..] {
            adj[first].push(other);
            adj[other].push(first);
        }
    }

    struct Comp {
        area: f64,
        diag: f64,
        lo: [f64; 3],
        hi: [f64; 3],
    }
    let mut comps = Vec::new();
    let mut seen_tri = vec![false; wa.tris.len()];
    let mut q = VecDeque::new();
    for start in 0..wa.tris.len() {
        if seen_tri[start] {
            continue;
        }
        seen_tri[start] = true;
        q.push_back(start);
        let mut area = 0.0;
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        while let Some(cur) = q.pop_front() {
            let tri = &wa.tris[cur];
            area += tri.area;
            for &vi in &tri.orig {
                let p = wa.positions[tri.mesh_idx][vi].a();
                for k in 0..3 {
                    lo[k] = lo[k].min(p[k]);
                    hi[k] = hi[k].max(p[k]);
                }
            }
            for &nxt in &adj[cur] {
                if !seen_tri[nxt] {
                    seen_tri[nxt] = true;
                    q.push_back(nxt);
                }
            }
        }
        let diag_c = (V::from(hi) - V::from(lo)).len();
        comps.push(Comp {
            area,
            diag: diag_c,
            lo,
            hi,
        });
    }
    comps.sort_by(|a, b| {
        b.area
            .total_cmp(&a.area)
            .then_with(|| a.lo[0].total_cmp(&b.lo[0]))
            .then_with(|| a.lo[1].total_cmp(&b.lo[1]))
            .then_with(|| a.lo[2].total_cmp(&b.lo[2]))
    });
    let total_area: f64 = comps.iter().map(|c| c.area).sum();
    let mut floating_aabbs = Vec::new();
    if let Some(main) = comps.first() {
        for c in comps.iter().skip(1) {
            let dist = aabb_dist(c.lo, c.hi, main.lo, main.hi);
            if c.diag < 0.08 * main.diag.max(1e-6)
                && c.area < 0.015 * total_area.max(1e-12)
                && dist > 0.005 * wa.diag
            {
                floating_aabbs.push((c.area, c.lo, c.hi));
            }
        }
    }
    let floating_count = floating_aabbs.len();
    let floating_json: Vec<J> = floating_aabbs
        .into_iter()
        .take(8)
        .map(|(_, lo, hi)| aabb_json(lo, hi))
        .collect();

    // 2. Edge Finish: razor vs beveled + worst razor spans (connected razor chains per mesh)
    let mut total_edge_len = 0.0;
    let mut razor_edge_len = 0.0;
    let mut razor_edge_count = 0usize;
    let mut beveled_edge_count = 0usize;
    for e in &wa.edges {
        total_edge_len += e.len;
        if e.is_razor {
            razor_edge_len += e.len;
            razor_edge_count += 1;
        } else if e.angle_deg >= 10.0 {
            beveled_edge_count += 1;
        }
    }
    let razor_edge_ratio = if total_edge_len > 1e-12 {
        (razor_edge_len / total_edge_len).clamp(0.0, 1.0)
    } else {
        0.0
    };

    #[derive(Clone)]
    struct RazorSpan {
        part: String,
        lo: [f64; 3],
        hi: [f64; 3],
        mean_dihedral_deg: f64,
        edge_length: f64,
        edge_count: usize,
    }
    let mut seen_edge = vec![false; wa.edges.len()];
    let mut razor_spans = Vec::new();
    for start_e in 0..wa.edges.len() {
        if seen_edge[start_e] || !wa.edges[start_e].is_razor {
            continue;
        }
        seen_edge[start_e] = true;
        let mesh_idx = wa.tris[wa.edges[start_e].f0].mesh_idx;
        let mut eq = VecDeque::new();
        eq.push_back(start_e);
        let mut pts = Vec::new();
        let mut sum_ang_len = 0.0;
        let mut sum_len = 0.0;
        let mut count = 0usize;
        while let Some(ei) = eq.pop_front() {
            let e = &wa.edges[ei];
            pts.push(wa.welded_pos[e.u]);
            pts.push(wa.welded_pos[e.v]);
            sum_ang_len += e.angle_deg * e.len.max(1e-6);
            sum_len += e.len.max(1e-6);
            count += 1;
            for vert in [e.u, e.v] {
                for &nei in &wa.vert_edges[vert] {
                    if !seen_edge[nei]
                        && wa.edges[nei].is_razor
                        && wa.tris[wa.edges[nei].f0].mesh_idx == mesh_idx
                    {
                        seen_edge[nei] = true;
                        eq.push_back(nei);
                    }
                }
            }
        }
        let (lo, hi) = vec_aabb_union(pts.into_iter());
        razor_spans.push(RazorSpan {
            part: part_name(m, mesh_idx),
            lo,
            hi,
            mean_dihedral_deg: sum_ang_len / sum_len.max(1e-9),
            edge_length: sum_len,
            edge_count: count,
        });
    }
    razor_spans.sort_by(|a, b| {
        b.edge_length
            .total_cmp(&a.edge_length)
            .then_with(|| b.mean_dihedral_deg.total_cmp(&a.mean_dihedral_deg))
            .then_with(|| a.part.cmp(&b.part))
            .then_with(|| a.lo[0].total_cmp(&b.lo[0]))
    });
    let worst_razor_json: Vec<J> = razor_spans
        .iter()
        .take(5)
        .map(|s| {
            obj([
                ("part", st(&s.part)),
                ("aabb", aabb_json(s.lo, s.hi)),
                ("mean_dihedral_deg", J::Num(round2(s.mean_dihedral_deg))),
                ("edge_length", J::Num(round4(s.edge_length))),
                ("edge_count", num(s.edge_count)),
            ])
        })
        .collect();

    // 3. Surface Flow: shading pinches, sliver faces, curvature spikes
    // First compute welded face-normal consistency + vertex normal spread on smooth regions.
    let mut welded_smooth_edge = vec![false; wa.welded_pos.len()];
    for e in &wa.edges {
        if !e.is_razor && e.angle_deg < 15.0 {
            welded_smooth_edge[e.u] = true;
            welded_smooth_edge[e.v] = true;
        }
    }
    struct PinchHit {
        mesh_idx: usize,
        pos: V,
        dev_deg: f64,
    }
    let mut pinch_hits = Vec::new();
    let mut pinched_welded = BTreeSet::new();
    for (ti, tri) in wa.tris.iter().enumerate() {
        if tri.area <= 1e-12 {
            continue;
        }
        let mesh_ns = &wa.normals[tri.mesh_idx];
        if mesh_ns.len() != wa.positions[tri.mesh_idx].len() {
            continue;
        }
        // Skip faces bordered by razor edges (intentional hard shading break)
        let touches_razor = wa.tri_edges[ti]
            .iter()
            .flatten()
            .any(|&ei| wa.edges[ei].is_razor);
        if touches_razor {
            continue;
        }
        for k in 0..3 {
            let vi = tri.orig[k];
            let wid = tri.w[k];
            if !welded_smooth_edge[wid] {
                continue;
            }
            let vn = mesh_ns[vi];
            if vn.len() < 0.5 {
                continue;
            }
            let vn = vn.unit();
            let dev_deg = vn.dot(tri.normal).abs().clamp(0.0, 1.0).acos().to_degrees();
            if dev_deg > 28.0 {
                // Confirm neighboring smooth triangles don't naturally bend that much
                let max_smooth_dihedral = wa.vert_edges[wid]
                    .iter()
                    .map(|&ei| wa.edges[ei].angle_deg)
                    .fold(0.0, f64::max);
                if max_smooth_dihedral < 25.0 || dev_deg > 42.0 {
                    pinched_welded.insert((tri.mesh_idx, wid));
                    pinch_hits.push(PinchHit {
                        mesh_idx: tri.mesh_idx,
                        pos: wa.welded_pos[wid],
                        dev_deg,
                    });
                }
            }
        }
    }
    // Cluster pinch hits spatially per mesh using grid cells of size 0.08 * diag
    let pinch_cell = (wa.diag * 0.08).max(1e-4);
    #[derive(Clone)]
    struct PinchRegion {
        part: String,
        lo: [f64; 3],
        hi: [f64; 3],
        max_dev: f64,
        count: usize,
    }
    let mut pinch_clusters = BTreeMap::<(usize, [i64; 3]), Vec<&PinchHit>>::new();
    for hit in &pinch_hits {
        let cell = quantize_with_scale(hit.pos, 1.0 / pinch_cell);
        pinch_clusters
            .entry((hit.mesh_idx, cell))
            .or_default()
            .push(hit);
    }
    let mut pinch_regions: Vec<PinchRegion> = pinch_clusters
        .into_iter()
        .map(|((mi, _), hits)| {
            let (lo, hi) = vec_aabb_union(hits.iter().map(|h| h.pos));
            let max_dev = hits.iter().map(|h| h.dev_deg).fold(0.0, f64::max);
            PinchRegion {
                part: part_name(m, mi),
                lo,
                hi,
                max_dev,
                count: hits.len(),
            }
        })
        .collect();
    pinch_regions.sort_by(|a, b| {
        b.max_dev
            .total_cmp(&a.max_dev)
            .then_with(|| b.count.cmp(&a.count))
            .then_with(|| a.part.cmp(&b.part))
    });
    let shading_pinch_count = pinched_welded.len();
    let worst_pinch_json: Vec<J> = pinch_regions
        .iter()
        .take(5)
        .map(|r| {
            obj([
                ("part", st(&r.part)),
                ("aabb", aabb_json(r.lo, r.hi)),
                ("max_deviation_deg", J::Num(round2(r.max_dev))),
                ("vertex_count", num(r.count)),
            ])
        })
        .collect();

    // Sliver faces
    let mut sliver_face_count = 0usize;
    for tri in &wa.tris {
        let pts = &wa.positions[tri.mesh_idx];
        let [pa, pb, pc] = tri.orig.map(|i| pts[i]);
        let aspect = tri_aspect_ratio(pa, pb, pc);
        let min_deg = tri_min_angle_rad(pa, pb, pc).to_degrees();
        if !aspect.is_finite() || aspect > 15.0 || min_deg < 5.0 {
            sliver_face_count += 1;
        }
    }
    let sliver_face_ratio = if wa.tris.is_empty() {
        0.0
    } else {
        sliver_face_count as f64 / wa.tris.len() as f64
    };

    // Curvature spikes along each mesh's principal axis (radial 2nd difference)
    #[derive(Clone)]
    struct CurvatureSpike {
        part: String,
        axis: &'static str,
        span: [f64; 2],
        lo: [f64; 3],
        hi: [f64; 3],
        magnitude: f64,
    }
    let mut curvature_spikes = Vec::new();
    const BINS: usize = 24;
    for (mi, pts) in wa.positions.iter().enumerate() {
        if pts.len() < 16 {
            continue;
        }
        let (lo, hi) = vec_aabb_union(pts.iter().copied());
        let ext = [hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]];
        let axis_idx = if ext[0] >= ext[1] && ext[0] >= ext[2] {
            0
        } else if ext[1] >= ext[2] {
            1
        } else {
            2
        };
        let axis_len = ext[axis_idx];
        if axis_len < 1e-5 {
            continue;
        }
        let o1 = (axis_idx + 1) % 3;
        let o2 = (axis_idx + 2) % 3;
        let mut radii = vec![None::<f64>; BINS];
        let tris_mi = &m.meshes[mi].triangles;
        if tris_mi.len() >= 4 {
            // Exact triangle-edge plane cross-sections prevent uneven vertex spacing from biasing radial max
            let mut edges_mi = Vec::with_capacity(tris_mi.len() * 3);
            let mut seen_e = BTreeSet::new();
            for &[ia, ib, ic] in tris_mi {
                for (u, v) in [(ia, ib), (ib, ic), (ic, ia)] {
                    if seen_e.insert((u.min(v), u.max(v))) {
                        edges_mi.push((pts[u].a(), pts[v].a()));
                    }
                }
            }
            for b in 0..BINS {
                let x_b = lo[axis_idx] + axis_len * ((b as f64 + 0.5) / BINS as f64);
                let mut ring = Vec::new();
                for &(p0, p1) in &edges_mi {
                    let d0 = p0[axis_idx] - x_b;
                    let d1 = p1[axis_idx] - x_b;
                    if (d0 <= 0.0 && d1 >= 0.0) || (d0 >= 0.0 && d1 <= 0.0) {
                        let denom = p1[axis_idx] - p0[axis_idx];
                        if denom.abs() > 1e-12 {
                            let t = ((x_b - p0[axis_idx]) / denom).clamp(0.0, 1.0);
                            ring.push([
                                p0[o1] + (p1[o1] - p0[o1]) * t,
                                p0[o2] + (p1[o2] - p0[o2]) * t,
                            ]);
                        }
                    }
                }
                if ring.len() >= 3 {
                    let c1 = ring.iter().map(|p| p[0]).sum::<f64>() / ring.len() as f64;
                    let c2 = ring.iter().map(|p| p[1]).sum::<f64>() / ring.len() as f64;
                    let r_max = ring
                        .iter()
                        .map(|p| (p[0] - c1).hypot(p[1] - c2))
                        .fold(0.0, f64::max);
                    radii[b] = Some(r_max);
                }
            }
        } else {
            let mut sum_o1 = vec![0.0; BINS];
            let mut sum_o2 = vec![0.0; BINS];
            let mut counts = vec![0usize; BINS];
            let mut bin_pts: Vec<Vec<[f64; 3]>> = vec![Vec::new(); BINS];
            for &p in pts {
                let a = p.a();
                let u = ((a[axis_idx] - lo[axis_idx]) / axis_len).clamp(0.0, 0.999999);
                let b = (u * BINS as f64) as usize;
                sum_o1[b] += a[o1];
                sum_o2[b] += a[o2];
                counts[b] += 1;
                bin_pts[b].push(a);
            }
            for b in 0..BINS {
                if counts[b] == 0 {
                    continue;
                }
                let c1 = sum_o1[b] / counts[b] as f64;
                let c2 = sum_o2[b] / counts[b] as f64;
                let r_max = bin_pts[b]
                    .iter()
                    .map(|a| (a[o1] - c1).hypot(a[o2] - c2))
                    .fold(0.0, f64::max);
                radii[b] = Some(r_max);
            }
        }
        let valid_r: Vec<f64> = radii.iter().flatten().copied().collect();
        if valid_r.len() < 5 {
            continue;
        }
        let mean_r = (valid_r.iter().sum::<f64>() / valid_r.len() as f64).max(1e-6);
        let mut d2_vals = Vec::new();
        for b in 1..BINS - 1 {
            if let (Some(rm), Some(rc), Some(rp)) = (radii[b - 1], radii[b], radii[b + 1]) {
                let d2 = (rp - 2.0 * rc + rm).abs() / mean_r;
                d2_vals.push((b, d2));
            }
        }
        if d2_vals.is_empty() {
            continue;
        }
        let mut sorted_d2: Vec<f64> = d2_vals.iter().map(|x| x.1).collect();
        sorted_d2.sort_by(f64::total_cmp);
        let med_d2 = sorted_d2[sorted_d2.len() / 2];
        let axis_name = ["x", "y", "z"][axis_idx];
        for (b, d2) in d2_vals {
            if d2 > 0.18 && d2 > 2.5 * med_d2.max(0.02) {
                let s0 = lo[axis_idx] + axis_len * (b as f64 / BINS as f64);
                let s1 = lo[axis_idx] + axis_len * ((b + 1) as f64 / BINS as f64);
                let mut blo = lo;
                let mut bhi = hi;
                blo[axis_idx] = s0;
                bhi[axis_idx] = s1;
                curvature_spikes.push(CurvatureSpike {
                    part: part_name(m, mi),
                    axis: axis_name,
                    span: [s0, s1],
                    lo: blo,
                    hi: bhi,
                    magnitude: d2,
                });
            }
        }
    }
    curvature_spikes.sort_by(|a, b| {
        b.magnitude
            .total_cmp(&a.magnitude)
            .then_with(|| a.part.cmp(&b.part))
            .then_with(|| a.span[0].total_cmp(&b.span[0]))
    });
    let curvature_spikes_json: Vec<J> = curvature_spikes
        .iter()
        .take(5)
        .map(|s| {
            obj([
                ("part", st(&s.part)),
                ("axis", st(s.axis)),
                ("span", nums(s.span.map(round4))),
                ("aabb", aabb_json(s.lo, s.hi)),
                ("spike_magnitude", J::Num(round4(s.magnitude))),
            ])
        })
        .collect();

    // 4. Detail Hierarchy (Rest : Secondary : Micro targeting 70 : 20 : 10)
    let mut rest_area = 0.0;
    let mut sec_area = 0.0;
    let mut micro_area = 0.0;
    for (ti, tri) in wa.tris.iter().enumerate() {
        if tri.area <= 1e-12 {
            continue;
        }
        let max_dih = wa.tri_edges[ti]
            .iter()
            .flatten()
            .map(|&ei| wa.edges[ei].angle_deg)
            .fold(0.0, f64::max);
        let tri_scale = tri.area.sqrt();
        if max_dih < 8.0 {
            rest_area += tri.area;
        } else if max_dih < 28.0 || tri_scale >= 0.04 * wa.diag {
            sec_area += tri.area;
        } else {
            micro_area += tri.area;
        }
    }
    let hier_total = (rest_area + sec_area + micro_area).max(1e-12);
    let rest_pct = 100.0 * rest_area / hier_total;
    let secondary_pct = 100.0 * sec_area / hier_total;
    let micro_pct = 100.0 * micro_area / hier_total;
    let hier_status = if secondary_pct + micro_pct < 5.0 {
        "too_flat"
    } else if rest_pct < 45.0 {
        "noisy_overdetail"
    } else {
        "balanced"
    };

    // 5. UV QA (if present)
    let uv_qa = if health.has_uv {
        let mut densities = Vec::new();
        for (mi, mesh) in m.meshes.iter().enumerate() {
            if let Some((_, acc)) = mesh.uv.iter().find(|&&(set, _)| set == 0)
                && let Ok(uvs) = m.uv(*acc, mesh.verts.len())
            {
                let pts = &wa.positions[mi];
                for &[a, b, c] in &mesh.triangles {
                    let a3d = 0.5 * (pts[b] - pts[a]).cross(pts[c] - pts[a]).len();
                    let ua = uvs[a];
                    let ub = uvs[b];
                    let uc = uvs[c];
                    let auv = 0.5
                        * ((ub[0] - ua[0]) * (uc[1] - ua[1]) - (ub[1] - ua[1]) * (uc[0] - ua[0]))
                            .abs();
                    if a3d > 1e-12 && auv > 1e-12 {
                        densities.push((auv / a3d).sqrt());
                    }
                }
            }
        }
        let texel_density_cv = if densities.len() > 1 {
            let mean = densities.iter().sum::<f64>() / densities.len() as f64;
            if mean > 1e-12 {
                let var = densities.iter().map(|d| (d - mean).powi(2)).sum::<f64>()
                    / densities.len() as f64;
                var.sqrt() / mean
            } else {
                0.0
            }
        } else {
            0.0
        };
        Some((
            round4(health.uv_overlap_pct / 100.0),
            round4(texel_density_cv),
        ))
    } else {
        None
    };

    // 6. Stage Gates & Non-destructive Suggested Patches
    let mut failed_checks = Vec::<&'static str>::new();
    let mut suggested_patches = Vec::<J>::new();

    let stage_eff = stage.unwrap_or(0);
    let razor_limit = match style {
        "hard_surface" => 0.05,
        "stylized" => 0.12,
        _ => 0.15,
    };
    let pinch_limit = if style == "stylized" { 2 } else { 0 };
    let spike_limit = if style == "organic" { 1 } else { 2 };

    // Always collect advisory patches for real defects; gate decides pass/fail against stage.
    if health.non_manifold_edges > 0 {
        if stage_eff >= 1 {
            failed_checks.push("NON_MANIFOLD");
        }
        suggested_patches.push(obj([
            ("check", st("NON_MANIFOLD")),
            (
                "part",
                st(m.names.first().map(|s| s.as_str()).unwrap_or("root")),
            ),
            (
                "action",
                st(&format!(
                    "Fix {} non-manifold edges (merge split edges or separate overlapping faces)",
                    health.non_manifold_edges
                )),
            ),
        ]));
    }
    if health.degenerate_triangles > 0 {
        if stage_eff >= 1 {
            failed_checks.push("DEGENERATE_FACES");
        }
        suggested_patches.push(obj([
            ("check", st("DEGENERATE_FACES")),
            (
                "part",
                st(m.names.first().map(|s| s.as_str()).unwrap_or("root")),
            ),
            (
                "action",
                st(&format!(
                    "Collapse {} zero-area degenerate triangles",
                    health.degenerate_triangles
                )),
            ),
        ]));
    }
    if floating_count > 0 {
        if stage_eff >= 1 {
            failed_checks.push("FLOATING_ISLANDS");
        }
        for (_, lo, hi) in comps
            .iter()
            .skip(1)
            .filter_map(|c| {
                let main = comps.first()?;
                if c.diag < 0.08 * main.diag.max(1e-6)
                    && c.area < 0.015 * total_area.max(1e-12)
                    && aabb_dist(c.lo, c.hi, main.lo, main.hi) > 0.005 * wa.diag
                {
                    Some((c.area, c.lo, c.hi))
                } else {
                    None
                }
            })
            .take(2)
        {
            suggested_patches.push(obj([
                ("check", st("FLOATING_ISLANDS")),
                ("part", st("disconnected_debris")),
                ("aabb", aabb_json(lo, hi)),
                (
                    "action",
                    st("Remove detached floating geometry island or weld to main body"),
                ),
            ]));
        }
    }

    if (stage_eff == 0 || stage_eff >= 2) && sliver_face_ratio > 0.03 {
        if stage_eff >= 2 {
            failed_checks.push("SLIVER_FACES");
        }
        suggested_patches.push(obj([
            ("check", st("SLIVER_FACES")),
            (
                "part",
                st(m.names.first().map(|s| s.as_str()).unwrap_or("root")),
            ),
            (
                "action",
                st(&format!(
                    "Remesh or split {} sliver triangles (aspect > 15:1 or min_angle < 5°)",
                    sliver_face_count
                )),
            ),
        ]));
    }
    if (stage_eff == 0 || stage_eff >= 2) && curvature_spikes.len() > spike_limit {
        if stage_eff >= 2 {
            failed_checks.push("CURVATURE_SPIKE");
        }
        if let Some(sp) = curvature_spikes.first() {
            suggested_patches.push(obj([
                ("check", st("CURVATURE_SPIKE")),
                ("part", st(&sp.part)),
                ("aabb", aabb_json(sp.lo, sp.hi)),
                (
                    "action",
                    st(&format!(
                        "Smooth abrupt radial curvature kink along {}-axis in [{:.3}, {:.3}]m",
                        sp.axis, sp.span[0], sp.span[1]
                    )),
                ),
            ]));
        }
    }
    if stage_eff >= 2 && secondary_pct + micro_pct < 5.0 {
        failed_checks.push("TOO_FLAT");
        suggested_patches.push(obj([
            ("check", st("TOO_FLAT")),
            ("part", st(m.names.first().map(|s| s.as_str()).unwrap_or("root"))),
            ("action", st("Add secondary structural breaks, chamfers, or silhouette cutouts (secondary+micro < 5%)")),
        ]));
    }

    if (stage_eff == 0 || stage_eff >= 3) && razor_edge_ratio > razor_limit {
        if stage_eff >= 3 {
            failed_checks.push("RAZOR_EDGES");
        }
        for sp in razor_spans.iter().take(2) {
            suggested_patches.push(obj([
                ("check", st("RAZOR_EDGES")),
                ("part", st(&sp.part)),
                ("aabb", aabb_json(sp.lo, sp.hi)),
                ("action", st(&format!(
                    "Add 2-3 segment bevel/chamfer along un-beveled {:.1}° edge chain ({} edges)",
                    sp.mean_dihedral_deg, sp.edge_count
                ))),
            ]));
        }
    }
    if (stage_eff == 0 || stage_eff >= 3) && shading_pinch_count > pinch_limit {
        if stage_eff >= 3 {
            failed_checks.push("SHADING_PINCH");
        }
        if let Some(pr) = pinch_regions.first() {
            suggested_patches.push(obj([
                ("check", st("SHADING_PINCH")),
                ("part", st(&pr.part)),
                ("aabb", aabb_json(pr.lo, pr.hi)),
                ("action", st(&format!(
                    "Add support edge loop or clean fan poles to fix {:.1}° normal pinching across {} smooth vertices",
                    pr.max_dev, pr.count
                ))),
            ]));
        }
    }
    if stage_eff >= 3 && rest_pct < 45.0 {
        failed_checks.push("NOISY_OVERDETAIL");
        suggested_patches.push(obj([
            ("check", st("NOISY_OVERDETAIL")),
            ("part", st(m.names.first().map(|s| s.as_str()).unwrap_or("root"))),
            ("action", st(&format!("Restore clean rest areas (rest surface is {:.1}%, target >= 45% around 70:20:10)", rest_pct))),
        ]));
    }

    if stage_eff >= 4 && !health.watertight {
        failed_checks.push("NOT_WATERTIGHT");
        suggested_patches.push(obj([
            ("check", st("NOT_WATERTIGHT")),
            (
                "part",
                st(m.names.first().map(|s| s.as_str()).unwrap_or("root")),
            ),
            (
                "action",
                st(&format!(
                    "Cap or bridge {} boundary edges to make mesh watertight",
                    health.boundary_edges
                )),
            ),
        ]));
    }
    if let Some((ov_ratio, td_cv)) = uv_qa {
        if stage_eff >= 4 && ov_ratio > 0.02 {
            failed_checks.push("UV_OVERLAP");
            suggested_patches.push(obj([
                ("check", st("UV_OVERLAP")),
                ("part", st("uv0")),
                (
                    "action",
                    st(&format!(
                        "Repack overlapping UV islands ({:.1}% overlap)",
                        ov_ratio * 100.0
                    )),
                ),
            ]));
        }
        if stage_eff >= 4 && td_cv > 0.35 {
            failed_checks.push("TEXEL_DENSITY_CV");
            suggested_patches.push(obj([
                ("check", st("TEXEL_DENSITY_CV")),
                ("part", st("uv0")),
                (
                    "action",
                    st(&format!(
                        "Normalize UV island texel density (CV {:.2} > 0.35)",
                        td_cv
                    )),
                ),
            ]));
        }
    }

    let passed = if stage.is_some() {
        failed_checks.is_empty()
    } else {
        health.non_manifold_edges == 0
            && health.degenerate_triangles == 0
            && floating_count == 0
            && razor_edge_ratio <= razor_limit
            && shading_pinch_count <= pinch_limit
            && sliver_face_ratio <= 0.03
    };

    let wt_str = if health.watertight {
        "ok".to_string()
    } else {
        format!(
            "open(B={},NM={})",
            health.boundary_edges, health.non_manifold_edges
        )
    };
    let status_prefix = if let Some(st_num) = stage {
        format!("STAGE{st_num}={}", if passed { "PASS" } else { "FAIL" })
    } else {
        format!("MESH_QA={}", if passed { "PASS" } else { "WARN" })
    };
    let summary = format!(
        "{status_prefix} WT={wt_str} RAZOR={:.1}% PINCH={} SLIVER={:.1}% HIER={:.0}/{:.0}/{:.0}",
        razor_edge_ratio * 100.0,
        shading_pinch_count,
        sliver_face_ratio * 100.0,
        rest_pct,
        secondary_pct,
        micro_pct
    );

    if crate::gate::is_gate(j) {
        let mut issues = Vec::new();
        let center_of = |lo: [f64; 3], hi: [f64; 3]| {
            [
                (lo[0] + hi[0]) * 0.5,
                (lo[1] + hi[1]) * 0.5,
                (lo[2] + hi[2]) * 0.5,
            ]
        };
        let main_center = comps
            .first()
            .map(|c| center_of(c.lo, c.hi));
        if health.non_manifold_edges > 0 {
            issues.push(crate::gate::GateIssue::target(
                "non_manifold_edges",
                "mesh",
                100.0 + health.non_manifold_edges as f64,
                health.non_manifold_edges as f64,
                0,
                vec![0],
                main_center,
            ));
        }
        if health.degenerate_triangles > 0 {
            issues.push(crate::gate::GateIssue::target(
                "degenerate_faces",
                "mesh",
                90.0 + health.degenerate_triangles as f64,
                health.degenerate_triangles as f64,
                0,
                vec![0],
                main_center,
            ));
        }
        if floating_count > 0 {
            for c in comps.iter().skip(1) {
                if let Some(main) = comps.first()
                    && c.diag < 0.08 * main.diag.max(1e-6)
                    && c.area < 0.015 * total_area.max(1e-12)
                    && aabb_dist(c.lo, c.hi, main.lo, main.hi) > 0.005 * wa.diag
                {
                    issues.push(crate::gate::GateIssue::target(
                        "floating_islands",
                        "debris",
                        80.0,
                        floating_count as f64,
                        0,
                        vec![0],
                        Some(center_of(c.lo, c.hi)),
                    ));
                }
            }
        }
        if (stage_eff == 0 || stage_eff >= 2) && sliver_face_ratio > 0.03 {
            issues.push(crate::gate::GateIssue::target(
                "sliver_face_pct",
                m.names.first().map(|s| s.as_str()).unwrap_or("root"),
                sliver_face_ratio * 100.0 / 3.0,
                sliver_face_ratio * 100.0,
                0,
                vec![0],
                main_center,
            ));
        }
        if (stage_eff == 0 || stage_eff >= 2) && curvature_spikes.len() > spike_limit {
            for sp in &curvature_spikes {
                issues.push(crate::gate::GateIssue::target(
                    "curvature_spike",
                    &sp.part,
                    50.0 + sp.magnitude,
                    sp.magnitude,
                    0,
                    vec![0],
                    Some(center_of(sp.lo, sp.hi)),
                ));
            }
        }
        if (stage_eff == 0 || stage_eff >= 3) && razor_edge_ratio > razor_limit {
            for sp in &razor_spans {
                issues.push(crate::gate::GateIssue::target(
                    "razor_edges",
                    &sp.part,
                    razor_edge_ratio * 100.0,
                    sp.mean_dihedral_deg,
                    0,
                    vec![0],
                    Some(center_of(sp.lo, sp.hi)),
                ));
            }
        }
        if (stage_eff == 0 || stage_eff >= 3) && shading_pinch_count > pinch_limit {
            for pr in &pinch_regions {
                issues.push(crate::gate::GateIssue::target(
                    "shading_pinch_deg",
                    &pr.part,
                    pr.max_dev,
                    pr.max_dev,
                    0,
                    vec![0],
                    Some(center_of(pr.lo, pr.hi)),
                ));
            }
        }
        if stage_eff >= 4 && !health.watertight {
            issues.push(crate::gate::GateIssue::target(
                "boundary_edges",
                m.names.first().map(|s| s.as_str()).unwrap_or("root"),
                40.0,
                health.boundary_edges as f64,
                0,
                vec![0],
                main_center,
            ));
        }
        if let Some((ov_ratio, td_cv)) = uv_qa {
            if stage_eff >= 4 && ov_ratio > 0.02 {
                issues.push(crate::gate::GateIssue::target(
                    "uv_overlap_pct",
                    "uv0",
                    ov_ratio * 100.0,
                    ov_ratio * 100.0,
                    0,
                    vec![0],
                    main_center,
                ));
            }
            if stage_eff >= 4 && td_cv > 0.35 {
                issues.push(crate::gate::GateIssue::target(
                    "texel_density_cv",
                    "uv0",
                    td_cv * 10.0,
                    td_cv,
                    0,
                    vec![0],
                    main_center,
                ));
            }
        }
        let g_status = if passed {
            "PASS"
        } else if stage.is_some() {
            "FAIL"
        } else {
            "WARN"
        };
        return Ok(crate::gate::build_gate_report(
            g_status,
            [0, 0],
            issues,
            crate::gate::max_issues(j),
        ));
    }

    if compact {
        let mut out = obj([
            ("ok", J::Bool(true)),
            ("op", st("mesh-qa")),
            ("passed", J::Bool(passed)),
            ("summary", st(&summary)),
        ]);
        if !passed {
            if !failed_checks.is_empty() {
                out["failed_checks"] = arr(failed_checks.iter().map(|s| st(s)));
            }
            out["suggested_patches"] = arr(suggested_patches.into_iter().take(3));
        }
        return Ok(out);
    }

    let mut out = obj([
        ("ok", J::Bool(true)),
        ("op", st("mesh-qa")),
        ("passed", J::Bool(passed)),
        ("summary", st(&summary)),
        ("style", st(style)),
        ("razor_angle_deg", J::Num(round2(razor_angle_deg))),
        (
            "topology",
            obj([
                ("watertight", J::Bool(health.watertight)),
                ("non_manifold_edges", num(health.non_manifold_edges)),
                ("boundary_edges", num(health.boundary_edges)),
                ("degenerate_faces", num(health.degenerate_triangles)),
                ("disconnected_parts", num(comps.len())),
                (
                    "floating_islands",
                    obj([
                        ("count", num(floating_count)),
                        ("aabbs", arr(floating_json)),
                    ]),
                ),
            ]),
        ),
        (
            "edge_finish",
            obj([
                ("razor_edge_ratio", J::Num(round4(razor_edge_ratio))),
                ("razor_edge_count", num(razor_edge_count)),
                ("beveled_edge_count", num(beveled_edge_count)),
                ("total_manifold_edges", num(wa.edges.len())),
                ("worst_razor_spans", arr(worst_razor_json)),
            ]),
        ),
        (
            "surface_flow",
            obj([
                ("shading_pinch_count", num(shading_pinch_count)),
                ("worst_pinch_regions", arr(worst_pinch_json)),
                ("sliver_face_ratio", J::Num(round4(sliver_face_ratio))),
                ("sliver_face_count", num(sliver_face_count)),
                ("curvature_spikes", arr(curvature_spikes_json)),
            ]),
        ),
        (
            "detail_hierarchy",
            obj([
                ("rest_pct", J::Num(round2(rest_pct))),
                ("secondary_pct", J::Num(round2(secondary_pct))),
                ("micro_pct", J::Num(round2(micro_pct))),
                ("status", st(hier_status)),
            ]),
        ),
    ]);
    if let Some((uv_overlap_ratio, texel_density_cv)) = uv_qa {
        out["uv_qa"] = obj([
            ("uv_overlap_ratio", J::Num(uv_overlap_ratio)),
            ("texel_density_cv", J::Num(texel_density_cv)),
        ]);
    }
    if let Some(st_num) = stage {
        out["gate"] = obj([
            ("stage", num(st_num)),
            ("passed", J::Bool(passed)),
            ("failed_checks", arr(failed_checks.iter().map(|s| st(s)))),
            ("suggested_patches", arr(suggested_patches)),
        ]);
    } else if !suggested_patches.is_empty() {
        out["suggested_patches"] = arr(suggested_patches);
    }
    Ok(out)
}
