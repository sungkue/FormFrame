use super::publish::RealizedPart;
use super::types::{Aabb, LayoutPlan, RawMesh, Spec};
use crate::mesh_bvh::FlatBvh;
use crate::{J, V, arr, num, obj, st};
use std::collections::{BTreeMap, BTreeSet};

const SYMBOLS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";

#[inline]
fn rounded(x: f64, scale: f64) -> J {
    if x.is_finite() {
        J::Num((x * scale).round() / scale + 0.0)
    } else {
        J::Null
    }
}

#[inline]
fn vec3(v: V, scale: f64) -> J {
    arr([
        rounded(v.0 * scale, 1000.0),
        rounded(v.1 * scale, 1000.0),
        rounded(v.2 * scale, 1000.0),
    ])
}

#[inline]
fn project(p: V, view: usize) -> [f32; 3] {
    let (x, y, z) = (p.0 as f32, p.1 as f32, p.2 as f32);
    match view {
        0 => [x, y, z],
        1 => [-x, y, -z],
        2 => [z, y, x],
        3 => [-z, y, -x],
        _ => [x, -z, y],
    }
}

fn raster(
    parts: &[&RealizedPart],
    bounds: Aabb,
    view: usize,
    width: usize,
    height: usize,
) -> Vec<u16> {
    let corners = [bounds.min, bounds.max];
    let mut lo = [f32::INFINITY; 2];
    let mut hi = [f32::NEG_INFINITY; 2];
    for &x in &[corners[0].0, corners[1].0] {
        for &y in &[corners[0].1, corners[1].1] {
            for &z in &[corners[0].2, corners[1].2] {
                let p = project(V(x, y, z), view);
                lo[0] = lo[0].min(p[0]);
                lo[1] = lo[1].min(p[1]);
                hi[0] = hi[0].max(p[0]);
                hi[1] = hi[1].max(p[1]);
            }
        }
    }
    let sx = width as f32 / (hi[0] - lo[0]).max(1e-6);
    let sy = height as f32 / (hi[1] - lo[1]).max(1e-6);
    let mut ids = vec![u16::MAX; width * height];
    let mut depth = vec![f32::NEG_INFINITY; width * height];
    let edge = |a: [f32; 3], b: [f32; 3], x: f32, y: f32| -> f32 {
        (x - a[0]) * (b[1] - a[1]) - (y - a[1]) * (b[0] - a[0])
    };

    for (id, part) in parts.iter().enumerate() {
        let id16 = id as u16;
        let mesh = &part.mesh;
        let n_pos = mesh.pos.len();
        // When a dense voxel mesh has > 16k sub-pixel triangles on an 84x84 grid (~30 tris/px),
        // fast point-splat its vertices with a 2x2 footprint instead of rasterizing 200k micro-tris!
        if mesh.tris.len() > 16_000 {
            let stride = (n_pos / 12_000).max(1);
            for vi in (0..n_pos).step_by(stride) {
                let q = project(mesh.pos[vi], view);
                let cx = ((q[0] - lo[0]) * sx) as isize;
                let cy = ((hi[1] - q[1]) * sy) as isize;
                let d = q[2];
                for dy in 0..=1 {
                    let y = cy + dy;
                    if y < 0 || y >= height as isize {
                        continue;
                    }
                    let row = y as usize * width;
                    for dx in 0..=1 {
                        let x = cx + dx;
                        if x >= 0 && x < width as isize {
                            let idx = row + x as usize;
                            if d > depth[idx] {
                                depth[idx] = d;
                                ids[idx] = id16;
                            }
                        }
                    }
                }
            }
            continue;
        }

        for &[i0, i1, i2] in &mesh.tris {
            let (u0, u1, u2) = (i0 as usize, i1 as usize, i2 as usize);
            if u0 >= n_pos || u1 >= n_pos || u2 >= n_pos {
                continue;
            }
            let q0 = project(mesh.pos[u0], view);
            let q1 = project(mesh.pos[u1], view);
            let q2 = project(mesh.pos[u2], view);
            let p0 = [(q0[0] - lo[0]) * sx, (hi[1] - q0[1]) * sy, q0[2]];
            let p1 = [(q1[0] - lo[0]) * sx, (hi[1] - q1[1]) * sy, q1[2]];
            let p2 = [(q2[0] - lo[0]) * sx, (hi[1] - q2[1]) * sy, q2[2]];

            let min_x = p0[0].min(p1[0]).min(p2[0]).floor().max(0.0) as usize;
            let max_x = (p0[0].max(p1[0]).max(p2[0]).ceil().max(0.0) as usize).min(width);
            let min_y = p0[1].min(p1[1]).min(p2[1]).floor().max(0.0) as usize;
            let max_y = (p0[1].max(p1[1]).max(p2[1]).ceil().max(0.0) as usize).min(height);
            if min_x >= max_x || min_y >= max_y {
                continue;
            }
            let area = edge(p0, p1, p2[0], p2[1]);
            if area.abs() < 1e-8 {
                let idx = min_y.min(height - 1) * width + min_x.min(width - 1);
                if p0[2] > depth[idx] {
                    depth[idx] = p0[2];
                    ids[idx] = id16;
                }
                continue;
            }
            let inv_area = 1.0 / area;
            for y in min_y..max_y {
                let py = y as f32 + 0.5;
                let row_off = y * width;
                for x in min_x..max_x {
                    let px = x as f32 + 0.5;
                    let a = edge(p1, p2, px, py) * inv_area;
                    let b = edge(p2, p0, px, py) * inv_area;
                    let c = 1.0 - a - b;
                    if a >= -1e-5 && b >= -1e-5 && c >= -1e-5 {
                        let d = a * p0[2] + b * p1[2] + c * p2[2];
                        let idx = row_off + x;
                        if d > depth[idx] {
                            depth[idx] = d;
                            ids[idx] = id16;
                        }
                    }
                }
            }
        }
    }
    ids
}

fn is_visible_in_local_view(
    target_idx: usize,
    parts: &[&RealizedPart],
    boxes: &[Aabb],
    view: usize,
) -> bool {
    let target = boxes[target_idx];
    let size = target.size();
    let pad = size.0.max(size.1).max(size.2).mul_add(0.35, 0.01);
    let padding = V(pad, pad, pad);
    let mut window = Aabb {
        min: target.min - padding,
        max: target.max + padding,
    };
    let global = boxes.iter().copied().reduce(Aabb::union).unwrap();
    match view {
        0 | 1 => {
            window.min.2 = global.min.2;
            window.max.2 = global.max.2;
        }
        2 | 3 => {
            window.min.0 = global.min.0;
            window.max.0 = global.max.0;
        }
        _ => {
            window.min.1 = global.min.1;
            window.max.1 = global.max.1;
        }
    }
    let mut subset = Vec::new();
    let mut target_id = 0;
    for (i, (&part, bb)) in parts.iter().zip(boxes).enumerate() {
        if bb.min.0 <= window.max.0
            && bb.max.0 >= window.min.0
            && bb.min.1 <= window.max.1
            && bb.max.1 >= window.min.1
            && bb.min.2 <= window.max.2
            && bb.max.2 >= window.min.2
        {
            if i == target_idx {
                target_id = subset.len();
            }
            subset.push(part);
        }
    }
    raster(&subset, window, view, 48, 48).contains(&(target_id as u16))
}

fn is_visible_locally(target_idx: usize, parts: &[&RealizedPart], boxes: &[Aabb]) -> bool {
    (0..5).any(|view| is_visible_in_local_view(target_idx, parts, boxes, view))
}

fn downsample_ascii(ids_hi: &[u16], hi_w: usize, hi_h: usize, out_w: usize, out_h: usize) -> J {
    arr((0..out_h).map(|oy| {
        let y = (oy * hi_h + hi_h / 2) / out_h;
        let line: String = (0..out_w)
            .map(|ox| {
                let x = (ox * hi_w + hi_w / 2) / out_w;
                let id = ids_hi[y.min(hi_h - 1) * hi_w + x.min(hi_w - 1)];
                if id == u16::MAX {
                    '.'
                } else {
                    SYMBOLS.get(id as usize).copied().unwrap_or(b'?') as char
                }
            })
            .collect();
        st(&line)
    }))
}

fn slices(parts: &[&RealizedPart], bounds: Aabb) -> J {
    let span_y = (bounds.max.1 - bounds.min.1).max(1e-9);
    let inv_step = 8.0 / span_y;
    let mut bands = [Aabb::empty(); 8];
    let mut found = [false; 8];
    for part in parts {
        let pos = &part.mesh.pos;
        let stride = (pos.len() / 4_096).max(1);
        for i in (0..pos.len()).step_by(stride) {
            let v = pos[i];
            let b = (((v.1 - bounds.min.1) * inv_step).floor() as isize).clamp(0, 7) as usize;
            bands[b].include(v);
            found[b] = true;
        }
    }
    let step = span_y / 8.0;
    arr((0..8).map(|i| {
        let y_mid = bounds.min.1 + step * (i as f64 + 0.5);
        obj([
            ("y_m", rounded(y_mid, 1000.0)),
            (
                "width_cm",
                if found[i] {
                    rounded(bands[i].size().0 * 100.0, 10.0)
                } else {
                    J::Null
                },
            ),
            (
                "depth_cm",
                if found[i] {
                    rounded(bands[i].size().2 * 100.0, 10.0)
                } else {
                    J::Null
                },
            ),
            (
                "x_center_cm",
                if found[i] {
                    rounded(bands[i].center().0 * 100.0, 10.0)
                } else {
                    J::Null
                },
            ),
        ])
    }))
}

type PointKey = [i64; 3];
#[inline]
fn point_key(p: V) -> PointKey {
    [
        (p.0 * 1e7).round() as i64,
        (p.1 * 1e7).round() as i64,
        (p.2 * 1e7).round() as i64,
    ]
}

/// Zero-tree-allocation edge topology check using flat `Vec` + `sort_unstable`.
fn edge_counts(mesh: &RawMesh) -> Option<(usize, usize)> {
    if mesh.tris.len() > crate::system::mem_budget_bytes() / (3 * size_of::<(PointKey, PointKey)>())
    {
        return None;
    }
    let n_pos = mesh.pos.len();
    let mut raw_edges = Vec::with_capacity(mesh.tris.len() * 3);
    for &[i0, i1, i2] in &mesh.tris {
        let (u0, u1, u2) = (i0 as usize, i1 as usize, i2 as usize);
        if u0 >= n_pos || u1 >= n_pos || u2 >= n_pos {
            continue;
        }
        let p = [
            point_key(mesh.pos[u0]),
            point_key(mesh.pos[u1]),
            point_key(mesh.pos[u2]),
        ];
        for k in 0..3 {
            let (a, b) = (p[k], p[(k + 1) % 3]);
            raw_edges.push(if a <= b { (a, b) } else { (b, a) });
        }
    }
    raw_edges.sort_unstable();
    let (mut open, mut nm, mut idx) = (0usize, 0usize, 0usize);
    while idx < raw_edges.len() {
        let cur = raw_edges[idx];
        let mut end = idx + 1;
        while end < raw_edges.len() && raw_edges[end] == cur {
            end += 1;
        }
        let cnt = end - idx;
        if cnt == 1 {
            open += 1;
        } else if cnt > 2 {
            nm += 1;
        }
        idx = end;
    }
    Some((open, nm))
}

struct FastSurface<'a> {
    mesh: &'a RawMesh,
    tris: Vec<[usize; 3]>,
    bvh: FlatBvh,
}

impl<'a> FastSurface<'a> {
    fn new(mesh: &'a RawMesh) -> Self {
        let n_pos = mesh.pos.len();
        let stride = (mesh.tris.len() / 2_500).max(1);
        let tris: Vec<[usize; 3]> = mesh
            .tris
            .iter()
            .step_by(stride)
            .map(|t| [t[0] as usize, t[1] as usize, t[2] as usize])
            .filter(|t| t[0] < n_pos && t[1] < n_pos && t[2] < n_pos)
            .collect();
        let bvh = FlatBvh::build(&mesh.pos, &tris);
        Self { mesh, tris, bvh }
    }

    fn gap_from(&self, points: &[V]) -> f64 {
        if points.is_empty() || self.bvh.is_empty() {
            return f64::INFINITY;
        }
        let n = points.len().min(48);
        (0..n)
            .map(|i| {
                let p = points[i * points.len() / n];
                let (d, q, face_n) = self.bvh.nearest_surface(p, &self.mesh.pos, &self.tris);
                if (p - q).dot(face_n) < 0.0 { -d } else { d }
            })
            .fold(f64::INFINITY, f64::min)
    }
}

#[inline]
fn near(a: Aabb, b: Aabb) -> bool {
    a.min.0 - 0.02 <= b.max.0 + 0.02
        && a.max.0 + 0.02 >= b.min.0 - 0.02
        && a.min.1 - 0.02 <= b.max.1 + 0.02
        && a.max.1 + 0.02 >= b.min.1 - 0.02
        && a.min.2 - 0.02 <= b.max.2 + 0.02
        && a.max.2 + 0.02 >= b.min.2 - 0.02
}

pub fn analyze_model(_spec: &Spec, plan: &LayoutPlan, realized: &[RealizedPart]) -> J {
    let mut parts: Vec<&RealizedPart> = realized.iter().filter(|p| !p.mesh.is_empty()).collect();
    parts.sort_by(|a, b| a.name.cmp(&b.name));
    let boxes: Vec<Aabb> = parts.iter().map(|p| p.mesh.aabb().unwrap()).collect();
    let bounds = boxes.iter().copied().reduce(Aabb::union);
    let total: usize = parts.iter().map(|p| p.mesh.tris.len()).sum();

    let mut facts = BTreeMap::new();
    for (part, &bb) in parts.iter().zip(&boxes) {
        let tris = part.mesh.tris.len();
        let edges = edge_counts(&part.mesh);
        facts.insert(
            part.name.clone(),
            obj([
                ("tris", num(tris)),
                (
                    "tri_pct",
                    rounded(100.0 * tris as f64 / total.max(1) as f64, 10.0),
                ),
                ("open_edges", edges.map_or(J::Null, |e| num(e.0))),
                ("non_manifold_edges", edges.map_or(J::Null, |e| num(e.1))),
                ("size_cm", vec3(bb.size(), 100.0)),
                ("center", vec3(bb.center(), 1.0)),
            ]),
        );
    }

    let mut by_part = BTreeMap::new();
    let mut buried = Vec::new();
    let mut hidden = Vec::new();
    let mut legend = BTreeMap::new();
    let (front, side, height_slices) = if let Some(bb) = bounds {
        let views: Vec<Vec<u16>> = (0..5).map(|v| raster(&parts, bb, v, 80, 80)).collect();
        let mut counts = vec![[0usize; 5]; parts.len()];
        let mut totals = [0usize; 5];
        for (v, pixels) in views.iter().enumerate() {
            for &id in pixels {
                if id != u16::MAX {
                    counts[id as usize][v] += 1;
                    totals[v] += 1;
                }
            }
        }
        for (i, part) in parts.iter().enumerate() {
            let pct = |v: usize| 100.0 * counts[i][v] as f64 / totals[v].max(1) as f64;
            by_part.insert(
                part.name.clone(),
                obj([
                    ("front_pct", rounded(pct(0), 10.0)),
                    ("side_pct", rounded(pct(2).max(pct(3)), 10.0)),
                    ("back_pct", rounded(pct(1), 10.0)),
                    ("top_pct", rounded(pct(4), 10.0)),
                ]),
            );
            if counts[i].iter().all(|&n| n == 0) && !is_visible_locally(i, &parts, &boxes) {
                buried.push(st(&part.name));
            }
            if counts[i][0] == 0 && !is_visible_in_local_view(i, &parts, &boxes, 0) {
                hidden.push(st(&part.name));
            }
            if let Some(&symbol) = SYMBOLS.get(i) {
                legend.insert((symbol as char).to_string(), st(&part.name));
            }
        }
        (
            downsample_ascii(&views[0], 80, 80, 28, 18),
            downsample_ascii(&views[2], 80, 80, 24, 18),
            slices(&parts, bb),
        )
    } else {
        (
            arr((0..18).map(|_| st(&".".repeat(28)))),
            arr((0..18).map(|_| st(&".".repeat(24)))),
            arr([]),
        )
    };

    // Only measure extra non-relation nearby pairs here (declared relation pairs are already in `result.contacts`!)
    let mut declared = BTreeSet::new();
    for r in &plan.relations {
        if let Some(tp) = &r.target_part {
            let a = r.part.as_str();
            let b = tp.as_str();
            declared.insert(if a < b { (a, b) } else { (b, a) });
        }
    }
    let mut candidates = Vec::new();
    for i in 0..parts.len() {
        for j in i + 1..parts.len() {
            let (na, nb) = (parts[i].name.as_str(), parts[j].name.as_str());
            let key = if na < nb { (na, nb) } else { (nb, na) };
            if !declared.contains(&key) && near(boxes[i], boxes[j]) {
                candidates.push((i, j));
            }
        }
    }
    candidates.truncate(12);
    let mut surfaces = BTreeMap::new();
    for &(i, j) in &candidates {
        for k in [i, j] {
            surfaces
                .entry(k)
                .or_insert_with(|| FastSurface::new(&parts[k].mesh));
        }
    }
    let proximity = arr(candidates.into_iter().map(|(i, j)| {
        let a = &surfaces[&i];
        let b = &surfaces[&j];
        let gap = a.gap_from(&b.mesh.pos).min(b.gap_from(&a.mesh.pos));
        obj([
            ("pair", arr([st(&parts[i].name), st(&parts[j].name)])),
            ("gap_cm", rounded(gap * 100.0, 100.0)),
        ])
    }));

    obj([
        (
            "visibility",
            obj([
                ("by_part", J::Obj(by_part)),
                ("completely_buried", arr(buried.clone())),
                ("front_hidden", arr(hidden.clone())),
            ]),
        ),
        ("completely_buried", arr(buried)),
        ("front_hidden", arr(hidden)),
        (
            "ascii_views",
            obj([
                ("front", front),
                ("side", side),
                ("legend", J::Obj(legend)),
                ("front_axis", st("left -X, right +X, up +Y")),
                ("side_axis", st("left -Z, right +Z, up +Y; camera +X")),
            ]),
        ),
        ("height_slices", height_slices),
        ("proximity", proximity),
        ("mesh_facts", J::Obj(facts)),
    ])
}

/// Fast (< 2 ms) anomaly-only summary for script mode; returns `None` when clean.
pub fn compact_alerts(realized: &[RealizedPart]) -> Option<J> {
    let parts: Vec<&RealizedPart> = realized.iter().filter(|p| !p.mesh.is_empty()).collect();
    if parts.is_empty() {
        return None;
    }
    let mut alert_map = BTreeMap::new();
    let mut open_map = BTreeMap::new();
    let mut nm_map = BTreeMap::new();
    let mut unchecked = Vec::new();
    for p in &parts {
        if let Some((op, nm)) = edge_counts(&p.mesh) {
            if op > 0 {
                open_map.insert(p.name.clone(), num(op));
            }
            if nm > 0 {
                nm_map.insert(p.name.clone(), num(nm));
            }
        } else {
            unchecked.push(st(&p.name));
        }
    }
    if !unchecked.is_empty() {
        alert_map.insert("edge_checks_over_budget".to_owned(), arr(unchecked));
    }
    if !open_map.is_empty() {
        alert_map.insert("open_edge_parts".to_owned(), J::Obj(open_map));
    }
    if !nm_map.is_empty() {
        alert_map.insert("non_manifold_parts".to_owned(), J::Obj(nm_map));
    }
    if parts.len() >= 2
        && let Some(bb) = parts
            .iter()
            .filter_map(|p| p.mesh.aabb())
            .reduce(Aabb::union)
    {
        let boxes: Vec<Aabb> = parts.iter().map(|p| p.mesh.aabb().unwrap()).collect();
        let mut seen = vec![false; parts.len()];
        for v in 0..5 {
            for id in raster(&parts, bb, v, 64, 64) {
                if (id as usize) < seen.len() {
                    seen[id as usize] = true;
                }
            }
        }
        let buried: Vec<J> = parts
            .iter()
            .enumerate()
            .filter(|(i, _)| !seen[*i] && !is_visible_locally(*i, &parts, &boxes))
            .map(|(_, p)| st(&p.name))
            .collect();
        if !buried.is_empty() {
            alert_map.insert("completely_buried".to_owned(), arr(buried));
        }
    }
    (!alert_map.is_empty()).then_some(J::Obj(alert_map))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn box_part(name: &str, min: V, max: V) -> RealizedPart {
        let pos = vec![
            V(min.0, min.1, min.2),
            V(max.0, min.1, min.2),
            V(max.0, max.1, min.2),
            V(min.0, max.1, min.2),
            V(min.0, min.1, max.2),
            V(max.0, min.1, max.2),
            V(max.0, max.1, max.2),
            V(min.0, max.1, max.2),
        ];
        let tris = vec![
            [0, 2, 1],
            [0, 3, 2],
            [4, 5, 6],
            [4, 6, 7],
            [0, 1, 5],
            [0, 5, 4],
            [3, 7, 6],
            [3, 6, 2],
            [0, 4, 7],
            [0, 7, 3],
            [1, 2, 6],
            [1, 6, 5],
        ];
        RealizedPart {
            name: name.to_owned(),
            mesh: Arc::new(RawMesh {
                pos,
                tris,
                ..Default::default()
            }),
            from_cache: false,
        }
    }

    #[test]
    fn small_visible_part_is_not_buried_but_enclosed_part_is() {
        let parts = vec![
            box_part("body", V(-0.25, 0.0, -0.15), V(0.25, 1.7, 0.15)),
            box_part("head", V(-0.12, 1.7, -0.10), V(0.12, 2.0, 0.10)),
            box_part("brows", V(0.015, 1.86, 0.10), V(0.055, 1.864, 0.104)),
            box_part("collar", V(-0.02, 0.8, -0.02), V(0.02, 0.84, 0.02)),
        ];
        let alerts = compact_alerts(&parts).unwrap();
        assert_eq!(alerts["completely_buried"], arr([st("collar")]));
    }
}
