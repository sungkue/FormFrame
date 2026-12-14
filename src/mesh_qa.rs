use crate::{
    R,
    json::*,
    math::V,
    mesh_health::{analyze_model_parts, tri_aspect_ratio, tri_min_angle_rad},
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

/// Bevel-strip exemption of the razor classification (request `thresholds.bevel_max_deg`,
/// `thresholds.bevel_strip_width_diag`).
#[derive(Clone, Copy)]
struct Bevel {
    max_deg: f64,
    strip_width_diag: f64,
}
const BEVEL: Bevel = Bevel {
    max_deg: 55.0,
    strip_width_diag: 0.14,
};

fn analyze_welded(m: &Model, world: &World, razor_angle_deg: f64, bevel: Bevel) -> WeldedAnalysis {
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
    // An edge with dihedral >= razor_angle_deg is razor UNLESS theta < bevel.max_deg AND
    // at least one incident face is a narrow bevel strip
    // (min_alt < bevel.strip_width_diag*diag and < 0.45*len) whose other edge on that face
    // (or across a coplanar diagonal on a quad bevel strip) is also a same-sign fold
    // (10..bevel.max_deg deg).
    let edge_meta: Vec<(f64, f64, usize, usize)> = edges
        .iter()
        .map(|e| (e.angle_deg, e.signed_sign, e.f0, e.f1))
        .collect();

    for (ei, edge) in edges.iter_mut().enumerate() {
        if edge.angle_deg < razor_angle_deg {
            continue;
        }
        let mut part_of_bevel_strip = false;
        if edge.angle_deg < bevel.max_deg {
            for fi in [edge.f0, edge.f1] {
                let face = &tris[fi];
                let alt_f = if edge.len > 1e-12 {
                    2.0 * face.area / edge.len
                } else {
                    0.0
                };
                if alt_f > 0.0 && alt_f < bevel.strip_width_diag * diag && alt_f < 0.45 * edge.len {
                    let has_partner = tri_edges[fi].iter().flatten().any(|&oei| {
                        if oei == ei {
                            return false;
                        }
                        let (oa, osign, of0, of1) = edge_meta[oei];
                        if osign == edge.signed_sign && oa >= 10.0 && oa < bevel.max_deg {
                            return true;
                        }
                        if oa < 5.0 {
                            let adj_f = if of0 == fi { of1 } else { of0 };
                            return tri_edges[adj_f].iter().flatten().any(|&nei| {
                                let (na, nsign, _, _) = edge_meta[nei];
                                nei != oei
                                    && nsign == edge.signed_sign
                                    && na >= 10.0
                                    && na < bevel.max_deg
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
    let wa = analyze_welded(m, world, razor_angle_deg, BEVEL);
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

// Compare duplicated endpoints across a smooth edge, excluding nearby but separate surfaces.
fn seam_angle(wa: &WeldedAnalysis, e: &ManifoldEdge) -> Option<f64> {
    let (a, b) = (&wa.tris[e.f0], &wa.tris[e.f1]);
    if a.mesh_idx != b.mesh_idx {
        return None;
    }
    let pos = &wa.positions[a.mesh_idx];
    let normals = &wa.normals[a.mesh_idx];
    let mut gap = None;
    for w in [e.u, e.v] {
        let i = a.orig[a.w.iter().position(|&v| v == w)?];
        let j = b.orig[b.w.iter().position(|&v| v == w)?];
        if pos[i].a() != pos[j].a() {
            return None;
        }
        if i != j {
            let (n, m) = (*normals.get(i)?, *normals.get(j)?);
            if n.len() < 0.5 || m.len() < 0.5 {
                return None;
            }
            let angle = n.unit().dot(m.unit()).clamp(-1.0, 1.0).acos().to_degrees();
            gap = Some(angle.max(gap.unwrap_or(0.0)));
        }
    }
    gap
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

/// The checks a mesh-qa verdict is made of, in report order.
#[derive(Clone, Copy)]
enum Check {
    NonManifold,
    DegenerateFaces,
    FloatingIslands,
    SliverFaces,
    CurvatureSpike,
    TooFlat,
    RazorEdges,
    ShadingPinch,
    NoisyOverdetail,
    NotWatertight,
    UvOverlap,
    TexelDensityCv,
}

impl Check {
    fn code(self) -> &'static str {
        match self {
            Check::NonManifold => "NON_MANIFOLD",
            Check::DegenerateFaces => "DEGENERATE_FACES",
            Check::FloatingIslands => "FLOATING_ISLANDS",
            Check::SliverFaces => "SLIVER_FACES",
            Check::CurvatureSpike => "CURVATURE_SPIKE",
            Check::TooFlat => "TOO_FLAT",
            Check::RazorEdges => "RAZOR_EDGES",
            Check::ShadingPinch => "SHADING_PINCH",
            Check::NoisyOverdetail => "NOISY_OVERDETAIL",
            Check::NotWatertight => "NOT_WATERTIGHT",
            Check::UvOverlap => "UV_OVERLAP",
            Check::TexelDensityCv => "TEXEL_DENSITY_CV",
        }
    }
}

pub fn execute(m: &Model, j: &J) -> R<J> {
    let style = j["style"].s().unwrap_or("hard_surface");
    let stage = if j["stage"] == J::Null {
        None
    } else {
        Some(j["stage"].u()?)
    };
    let th = &j["thresholds"];
    let default_razor = if style == "organic" { 45.0 } else { 35.0 };
    let razor_angle_deg = j["razor_angle_deg"].opt_f(default_razor)?;
    let bevel = Bevel {
        max_deg: th["bevel_max_deg"].opt_f(BEVEL.max_deg)?,
        strip_width_diag: th["bevel_strip_width_diag"].opt_f(BEVEL.strip_width_diag)?,
    };
    let compact = j["compact"] == J::Bool(true);

    let mut parts = Vec::new();
    let health = analyze_model_parts(m, &mut |index, h| {
        let counts = [
            h.non_manifold_edges,
            h.degenerate_triangles,
            h.boundary_edges,
        ];
        if counts != [0; 3] {
            parts.push((index, counts));
        }
    });
    let worst_part = |column: usize| {
        parts
            .iter()
            .filter(|(_, counts)| counts[column] > 0)
            .max_by_key(|(_, counts)| counts[column])
            .map(|&(index, _)| part_name(m, index))
            .unwrap_or_else(|| "model".to_owned())
    };
    let world = m.world(&m.rest);
    let wa = analyze_welded(m, &world, razor_angle_deg, bevel);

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
        tris: usize,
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
        let mut tris = 0usize;
        let mut area = 0.0;
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        while let Some(cur) = q.pop_front() {
            let tri = &wa.tris[cur];
            tris += 1;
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
            tris,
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
    // One measured row per component (comps[0] is the largest); rows are listed up to
    // max_components, so the nearest-gap scan costs max_components x components.
    let max_components = j["max_components"].opt_u(16)?;
    let row = |i: usize| {
        let (c, main) = (&comps[i], &comps[0]);
        let gap_nearest = comps
            .iter()
            .enumerate()
            .filter(|&(k, _)| k != i)
            .map(|(_, o)| aabb_dist(c.lo, c.hi, o.lo, o.hi))
            .reduce(f64::min);
        arr([
            num(c.tris),
            J::Num(round4(c.area / total_area.max(1e-12))),
            J::Num(round4(c.diag / main.diag.max(1e-6))),
            J::Num(round4(aabb_dist(c.lo, c.hi, main.lo, main.hi) / wa.diag)),
            gap_nearest.map_or(J::Null, |g| J::Num(round4(g / wa.diag))),
        ])
    };
    let components_json = obj([
        (
            "cols",
            arr([
                "triangles",
                "area_ratio",
                "diag_ratio",
                "aabb_gap_main_diag",
                "aabb_gap_nearest_diag",
            ]
            .map(st)),
        ),
        ("rows", arr((0..comps.len()).take(max_components).map(&row))),
    ]);
    // The floating-island classification a verdict judges (thresholds floating_*), as indices
    // into comps.
    let floating_diag_ratio = th["floating_diag_ratio"].opt_f(0.08)?;
    let floating_area_ratio = th["floating_area_ratio"].opt_f(0.015)?;
    let floating_gap_diag = th["floating_gap_diag"].opt_f(0.005)?;
    let floating: Vec<usize> = (1..comps.len())
        .filter(|&i| {
            let (c, main) = (&comps[i], &comps[0]);
            c.diag < floating_diag_ratio * main.diag.max(1e-6)
                && c.area < floating_area_ratio * total_area.max(1e-12)
                && aabb_dist(c.lo, c.hi, main.lo, main.hi) > floating_gap_diag * wa.diag
        })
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
    let mut seam_edges = 0;
    let mut seam_breaks = 0;
    let mut max_seam_angle = 0.0;
    let mut worst_seam = J::Null;
    for e in &wa.edges {
        if !e.is_razor && e.angle_deg < 15.0 {
            welded_smooth_edge[e.u] = true;
            welded_smooth_edge[e.v] = true;
            if !compact && let Some(angle) = seam_angle(&wa, e) {
                seam_edges += 1;
                let angle = round2(angle);
                seam_breaks += usize::from(angle > 0.0);
                if angle > max_seam_angle {
                    max_seam_angle = angle;
                    let mi = wa.tris[e.f0].mesh_idx;
                    let mid = (wa.welded_pos[e.u] + wa.welded_pos[e.v]) * 0.5;
                    worst_seam = obj([
                        ("mesh_index", num(mi)),
                        ("part", st(&part_name(m, mi))),
                        ("midpoint_m", nums(mid.a().map(round4))),
                    ]);
                }
            }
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
    // Cluster pinch hits spatially per mesh using grid cells of size pinch_cell_diag * diag
    let pinch_cell = (wa.diag * th["pinch_cell_diag"].opt_f(0.08)?).max(1e-4);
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
        let mut radii = [None::<f64>; BINS];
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
            for (b, radius) in radii.iter_mut().enumerate() {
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
                    *radius = Some(r_max);
                }
            }
        } else {
            let mut sum_o1 = [0.0; BINS];
            let mut sum_o2 = [0.0; BINS];
            let mut counts = [0usize; BINS];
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

    // 4. Detail Hierarchy (Rest : Secondary : Micro area shares)
    let rest_deg = th["rest_dihedral_deg"].opt_f(8.0)?;
    let secondary_deg = th["secondary_dihedral_deg"].opt_f(28.0)?;
    let secondary_size = th["secondary_face_size_diag"].opt_f(0.04)?;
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
        if max_dih < rest_deg {
            rest_area += tri.area;
        } else if max_dih < secondary_deg || tri_scale >= secondary_size * wa.diag {
            sec_area += tri.area;
        } else {
            micro_area += tri.area;
        }
    }
    let hier_total = (rest_area + sec_area + micro_area).max(1e-12);
    let rest_pct = 100.0 * rest_area / hier_total;
    let secondary_pct = 100.0 * sec_area / hier_total;
    let micro_pct = 100.0 * micro_area / hier_total;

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

    // 6. Verdict, produced only when the request asks for one. A check judges when `stage`
    // reaches it, when `thresholds` names its limit, or (gate output without stage) when it is
    // in the stage-less gate table. The detail-share checks judge only on a caller limit.
    let gate = crate::gate::is_gate(j);
    let named = |keys: &[&str]| keys.iter().any(|k| th[*k] != J::Null);
    let on = |min_stage: usize, stageless_gate: bool, keys: &[&str]| {
        named(keys) || stage.map_or(gate && stageless_gate, |s| s >= min_stage)
    };
    let razor_default = match style {
        "hard_surface" => 0.05,
        "stylized" => 0.12,
        _ => 0.15,
    };
    let pinch_default = if style == "stylized" { 2.0 } else { 0.0 };
    let spike_default = if style == "organic" { 1.0 } else { 2.0 };
    // (check, limit it is judged against, failed)
    let mut checks = Vec::<(Check, f64, bool)>::new();
    let mut not_applicable = Vec::<&'static str>::new();
    if on(1, true, &[]) {
        checks.push((Check::NonManifold, 0.0, health.non_manifold_edges > 0));
        checks.push((Check::DegenerateFaces, 0.0, health.degenerate_triangles > 0));
    }
    if on(
        1,
        true,
        &[
            "floating_diag_ratio",
            "floating_area_ratio",
            "floating_gap_diag",
        ],
    ) {
        checks.push((Check::FloatingIslands, 0.0, !floating.is_empty()));
    }
    if on(2, true, &["sliver_face_ratio"]) {
        let lim = th["sliver_face_ratio"].opt_f(0.03)?;
        checks.push((Check::SliverFaces, lim, sliver_face_ratio > lim));
    }
    if on(2, false, &["curvature_spike_count"]) {
        let lim = th["curvature_spike_count"].opt_f(spike_default)?;
        checks.push((
            Check::CurvatureSpike,
            lim,
            curvature_spikes.len() as f64 > lim,
        ));
    }
    if named(&["rest_pct_max"]) {
        let lim = th["rest_pct_max"].f()?;
        checks.push((Check::TooFlat, lim, rest_pct > lim));
    }
    if on(3, true, &["razor_edge_ratio"]) {
        let lim = th["razor_edge_ratio"].opt_f(razor_default)?;
        checks.push((Check::RazorEdges, lim, razor_edge_ratio > lim));
    }
    if on(3, true, &["shading_pinch_count"]) {
        let lim = th["shading_pinch_count"].opt_f(pinch_default)?;
        checks.push((Check::ShadingPinch, lim, shading_pinch_count as f64 > lim));
    }
    if named(&["rest_pct_min"]) {
        let lim = th["rest_pct_min"].f()?;
        checks.push((Check::NoisyOverdetail, lim, rest_pct < lim));
    }
    if on(4, false, &[]) {
        checks.push((Check::NotWatertight, 0.0, !health.watertight));
    }
    for (check, key, default, value) in [
        (
            Check::UvOverlap,
            "uv_overlap_ratio",
            0.02,
            uv_qa.map(|u| u.0),
        ),
        (
            Check::TexelDensityCv,
            "texel_density_cv",
            0.35,
            uv_qa.map(|u| u.1),
        ),
    ] {
        if on(4, false, &[key]) {
            match value {
                Some(v) => {
                    let lim = th[key].opt_f(default)?;
                    checks.push((check, lim, v > lim));
                }
                None => not_applicable.push(check.code()),
            }
        }
    }
    let verdict = !checks.is_empty() || !not_applicable.is_empty();
    let failed: Vec<(Check, f64)> = checks.iter().filter(|c| c.2).map(|c| (c.0, c.1)).collect();
    let passed = failed.is_empty();
    let floating_judged = checks.iter().any(|c| matches!(c.0, Check::FloatingIslands));
    let root = m.names.first().map(|s| s.as_str()).unwrap_or("root");

    let wt_str = if health.watertight {
        "ok".to_string()
    } else {
        format!(
            "open(B={},NM={})",
            health.boundary_edges, health.non_manifold_edges
        )
    };
    let measured = format!(
        "WT={wt_str} RAZOR={:.1}% PINCH={} SLIVER={:.1}% HIER={:.0}/{:.0}/{:.0}",
        razor_edge_ratio * 100.0,
        shading_pinch_count,
        sliver_face_ratio * 100.0,
        rest_pct,
        secondary_pct,
        micro_pct
    );
    let word = if passed { "PASS" } else { "FAIL" };
    let summary = match (verdict, stage) {
        (false, _) => measured,
        (true, Some(s)) => format!("STAGE{s}={word} {measured}"),
        (true, None) => format!("MESH_QA={word} {measured}"),
    };

    if gate {
        let center_of = |lo: [f64; 3], hi: [f64; 3]| {
            [
                (lo[0] + hi[0]) * 0.5,
                (lo[1] + hi[1]) * 0.5,
                (lo[2] + hi[2]) * 0.5,
            ]
        };
        let main_center = comps.first().map(|c| center_of(c.lo, c.hi));
        let issue = |metric: &str, target: &str, severity: f64, max_val: f64, pos| {
            crate::gate::GateIssue::target(metric, target, severity, max_val, 0, vec![0], pos)
        };
        let mut issues = Vec::new();
        // A row carries its bound when its value is the judged quantity; razor, pinch and spike
        // rows carry a per-span angle or magnitude while the bound is a mesh-wide ratio or count.
        for &(check, lim) in &failed {
            match check {
                Check::NonManifold => {
                    let n = health.non_manifold_edges as f64;
                    issues.push(
                        issue("non_manifold_edges", "mesh", 100.0 + n, n, main_center)
                            .with_threshold(lim),
                    );
                }
                Check::DegenerateFaces => {
                    let n = health.degenerate_triangles as f64;
                    issues.push(
                        issue("degenerate_faces", "mesh", 90.0 + n, n, main_center)
                            .with_threshold(lim),
                    );
                }
                Check::FloatingIslands => issues.extend(floating.iter().map(|&i| {
                    let pos = Some(center_of(comps[i].lo, comps[i].hi));
                    issue(
                        "floating_islands",
                        "debris",
                        80.0,
                        floating.len() as f64,
                        pos,
                    )
                    .with_threshold(lim)
                })),
                Check::SliverFaces => issues.push(
                    issue(
                        "sliver_face_pct",
                        root,
                        sliver_face_ratio * 100.0 / 3.0,
                        sliver_face_ratio * 100.0,
                        main_center,
                    )
                    .with_threshold(lim * 100.0),
                ),
                Check::CurvatureSpike => issues.extend(curvature_spikes.iter().map(|sp| {
                    let pos = Some(center_of(sp.lo, sp.hi));
                    let sev = 50.0 + sp.magnitude;
                    issue("curvature_spike", sp.part.as_str(), sev, sp.magnitude, pos)
                })),
                Check::TooFlat | Check::NoisyOverdetail => issues.push(
                    issue(
                        "rest_pct",
                        root,
                        (rest_pct - lim).abs(),
                        rest_pct,
                        main_center,
                    )
                    .with_threshold(lim),
                ),
                Check::RazorEdges => issues.extend(razor_spans.iter().map(|sp| {
                    let pos = Some(center_of(sp.lo, sp.hi));
                    let sev = razor_edge_ratio * 100.0;
                    issue(
                        "razor_edges",
                        sp.part.as_str(),
                        sev,
                        sp.mean_dihedral_deg,
                        pos,
                    )
                })),
                Check::ShadingPinch => issues.extend(pinch_regions.iter().map(|pr| {
                    let pos = Some(center_of(pr.lo, pr.hi));
                    issue(
                        "shading_pinch_deg",
                        pr.part.as_str(),
                        pr.max_dev,
                        pr.max_dev,
                        pos,
                    )
                })),
                Check::NotWatertight => {
                    let n = health.boundary_edges as f64;
                    issues.push(
                        issue("boundary_edges", root, 40.0, n, main_center).with_threshold(lim),
                    );
                }
                Check::UvOverlap => {
                    if let Some((ov, _)) = uv_qa {
                        let pct = ov * 100.0;
                        issues.push(
                            issue("uv_overlap_pct", "uv0", pct, pct, main_center)
                                .with_threshold(lim * 100.0),
                        );
                    }
                }
                Check::TexelDensityCv => {
                    if let Some((_, cv)) = uv_qa {
                        issues.push(
                            issue("texel_density_cv", "uv0", cv * 10.0, cv, main_center)
                                .with_threshold(lim),
                        );
                    }
                }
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

    // Patches only for checks the request asked to judge and that failed.
    let patch = |check: Check, part: &str, aabb: Option<([f64; 3], [f64; 3])>, action: String| {
        let mut p = obj([
            ("check", st(check.code())),
            ("part", st(part)),
            ("action", st(&action)),
        ]);
        if let Some((lo, hi)) = aabb {
            p["aabb"] = aabb_json(lo, hi);
        }
        p
    };
    let mut suggested_patches = Vec::<J>::new();
    for &(check, lim) in &failed {
        match check {
            Check::NonManifold => suggested_patches.push(patch(
                check,
                &worst_part(0),
                None,
                format!(
                    "Fix {} non-manifold edges across the model, starting with this part",
                    health.non_manifold_edges
                ),
            )),
            Check::DegenerateFaces => suggested_patches.push(patch(
                check,
                &worst_part(1),
                None,
                format!(
                    "Collapse {} zero-area degenerate triangles across the model, starting with this part",
                    health.degenerate_triangles
                ),
            )),
            Check::FloatingIslands => {
                suggested_patches.extend(floating.iter().take(2).map(|&i| {
                    patch(
                        check,
                        "disconnected_debris",
                        Some((comps[i].lo, comps[i].hi)),
                        "Remove detached floating geometry island or weld to main body".into(),
                    )
                }))
            }
            Check::SliverFaces => suggested_patches.push(patch(
                check,
                root,
                None,
                format!(
                    "Remesh or split {} sliver triangles (aspect > 15:1 or min_angle < 5°)",
                    sliver_face_count
                ),
            )),
            Check::CurvatureSpike => {
                if let Some(sp) = curvature_spikes.first() {
                    suggested_patches.push(patch(
                        check,
                        sp.part.as_str(),
                        Some((sp.lo, sp.hi)),
                        format!(
                            "Smooth abrupt radial curvature kink along {}-axis in [{:.3}, {:.3}]m",
                            sp.axis, sp.span[0], sp.span[1]
                        ),
                    ));
                }
            }
            Check::TooFlat => suggested_patches.push(patch(
                check,
                root,
                None,
                format!(
                    "Add secondary structural breaks, chamfers, or silhouette cutouts (rest surface is {rest_pct:.1}%, limit {lim}%)"
                ),
            )),
            Check::RazorEdges => suggested_patches.extend(razor_spans.iter().take(2).map(|sp| {
                patch(
                    check,
                    sp.part.as_str(),
                    Some((sp.lo, sp.hi)),
                    format!(
                        "Add 2-3 segment bevel/chamfer along un-beveled {:.1}° edge chain ({} edges)",
                        sp.mean_dihedral_deg, sp.edge_count
                    ),
                )
            })),
            Check::ShadingPinch => {
                if let Some(pr) = pinch_regions.first() {
                    suggested_patches.push(patch(
                        check,
                        pr.part.as_str(),
                        Some((pr.lo, pr.hi)),
                        format!(
                            "Add support edge loop or clean fan poles to fix {:.1}° normal pinching across {} smooth vertices",
                            pr.max_dev, pr.count
                        ),
                    ));
                }
            }
            Check::NoisyOverdetail => suggested_patches.push(patch(
                check,
                root,
                None,
                format!(
                    "Restore clean rest areas (rest surface is {rest_pct:.1}%, limit {lim}%)"
                ),
            )),
            Check::NotWatertight => suggested_patches.push(patch(
                check,
                &worst_part(2),
                None,
                format!(
                    "Cap or bridge {} boundary edges across the model, starting with this part",
                    health.boundary_edges
                ),
            )),
            Check::UvOverlap => {
                if let Some((ov, _)) = uv_qa {
                    suggested_patches.push(patch(
                        check,
                        "uv0",
                        None,
                        format!("Repack overlapping UV islands ({:.1}% overlap)", ov * 100.0),
                    ));
                }
            }
            Check::TexelDensityCv => {
                if let Some((_, cv)) = uv_qa {
                    suggested_patches.push(patch(
                        check,
                        "uv0",
                        None,
                        format!("Normalize UV island texel density (CV {cv:.2} > {lim})"),
                    ));
                }
            }
        }
    }

    // Compact keeps every number a verdict can be fed by; the full output adds the lists.
    let mut out = obj([
        ("ok", J::Bool(true)),
        ("op", st("mesh-qa")),
        ("summary", st(&summary)),
        (
            "topology",
            obj([
                ("watertight", J::Bool(health.watertight)),
                ("non_manifold_edges", num(health.non_manifold_edges)),
                ("boundary_edges", num(health.boundary_edges)),
                ("degenerate_faces", num(health.degenerate_triangles)),
                ("disconnected_parts", num(comps.len())),
                ("components", components_json),
            ]),
        ),
        (
            "edge_finish",
            obj([("razor_edge_ratio", J::Num(razor_edge_ratio))]),
        ),
        (
            "surface_flow",
            obj([
                ("shading_pinch_count", num(shading_pinch_count)),
                ("sliver_face_ratio", J::Num(sliver_face_ratio)),
                ("curvature_spike_count", num(curvature_spikes.len())),
            ]),
        ),
        (
            "detail_hierarchy",
            obj([
                ("rest_pct", J::Num(rest_pct)),
                ("secondary_pct", J::Num(round2(secondary_pct))),
                ("micro_pct", J::Num(round2(micro_pct))),
            ]),
        ),
    ]);
    if let Some((uv_overlap_ratio, texel_density_cv)) = uv_qa {
        out["uv_qa"] = obj([
            ("uv_overlap_ratio", J::Num(uv_overlap_ratio)),
            ("texel_density_cv", J::Num(texel_density_cv)),
        ]);
    }
    if floating_judged {
        out["topology"]["floating_islands"] = obj([
            ("count", num(floating.len())),
            (
                "rows",
                arr(floating.iter().take(max_components).map(|&i| row(i))),
            ),
        ]);
    }
    let failed_checks = arr(failed.iter().map(|(c, _)| st(c.code())));
    if compact {
        if verdict {
            out["passed"] = J::Bool(passed);
            if !passed {
                out["failed_checks"] = failed_checks;
                out["suggested_patches"] = arr(suggested_patches.into_iter().take(3));
            }
            if !not_applicable.is_empty() {
                out["not_applicable"] = arr(not_applicable.iter().map(|s| st(s)));
            }
        }
        return Ok(out);
    }

    out["style"] = st(style);
    out["topology"]["part_issues"] = arr(parts.iter().map(|&(index, counts)| {
        obj([
            ("mesh_index", num(index)),
            ("part", st(&part_name(m, index))),
            ("non_manifold_edges", num(counts[0])),
            ("degenerate_faces", num(counts[1])),
            ("boundary_edges", num(counts[2])),
        ])
    }));
    out["razor_angle_deg"] = J::Num(round2(razor_angle_deg));
    if floating_judged {
        out["topology"]["floating_islands"]["aabbs"] = arr(floating
            .iter()
            .take(8)
            .map(|&i| aabb_json(comps[i].lo, comps[i].hi)));
    }
    let ef = &mut out["edge_finish"];
    ef["razor_edge_count"] = num(razor_edge_count);
    ef["beveled_edge_count"] = num(beveled_edge_count);
    ef["total_manifold_edges"] = num(wa.edges.len());
    ef["worst_razor_spans"] = arr(worst_razor_json);
    let sf = &mut out["surface_flow"];
    sf["normal_seams"] = obj([
        ("checked_edges", num(seam_edges)),
        ("split_edges", num(seam_breaks)),
        ("max_angle_deg", J::Num(max_seam_angle)),
        ("worst", worst_seam),
    ]);
    sf["worst_pinch_regions"] = arr(worst_pinch_json);
    sf["sliver_face_count"] = num(sliver_face_count);
    sf["curvature_spikes"] = arr(curvature_spikes_json);
    if verdict {
        out["passed"] = J::Bool(passed);
        let mut g = obj([
            ("passed", J::Bool(passed)),
            ("failed_checks", failed_checks),
            ("suggested_patches", arr(suggested_patches)),
        ]);
        if let Some(st_num) = stage {
            g["stage"] = num(st_num);
        }
        if !not_applicable.is_empty() {
            g["not_applicable"] = arr(not_applicable.iter().map(|s| st(s)));
        }
        out["gate"] = g;
    }
    Ok(out)
}
