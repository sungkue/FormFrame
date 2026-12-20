use crate::{R, fail, json::*, math::V, model::Model, retopo::Geometry};
use std::{
    cmp::Ordering,
    collections::{BTreeMap, BTreeSet, BinaryHeap},
    path::Path,
};

#[derive(Clone, Copy)]
struct Candidate {
    cost: f64,
    length: f64,
    from: usize,
    to: usize,
    vf: usize,
    vt: usize,
}
impl PartialEq for Candidate {
    fn eq(&self, other: &Self) -> bool {
        self.cost == other.cost
            && self.length == other.length
            && self.from == other.from
            && self.to == other.to
            && self.vf == other.vf
            && self.vt == other.vt
    }
}
impl Eq for Candidate {}
impl PartialOrd for Candidate {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Candidate {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .cost
            .total_cmp(&self.cost)
            .then_with(|| other.length.total_cmp(&self.length))
            .then_with(|| self.from.cmp(&other.from))
            .then_with(|| self.to.cmp(&other.to))
            .then_with(|| self.vf.cmp(&other.vf))
            .then_with(|| self.vt.cmp(&other.vt))
    }
}
fn error(q: &[f64; 10], p: V) -> f64 {
    let [x, y, z] = p.a();
    (q[0] * x * x
        + 2.0 * q[1] * x * y
        + 2.0 * q[2] * x * z
        + 2.0 * q[3] * x
        + q[4] * y * y
        + 2.0 * q[5] * y * z
        + 2.0 * q[6] * y
        + q[7] * z * z
        + 2.0 * q[8] * z
        + q[9])
        .max(0.0)
}
fn add_candidate(
    heap: &mut BinaryHeap<Candidate>,
    p: &[V],
    q: &[[f64; 10]],
    versions: &[usize],
    locked: &[bool],
    from: usize,
    to: usize,
) {
    if locked[from] {
        return;
    }
    let sum = std::array::from_fn(|i| q[from][i] + q[to][i]);
    heap.push(Candidate {
        cost: error(&sum, p[to]),
        length: (p[from] - p[to]).len(),
        from,
        to,
        vf: versions[from],
        vt: versions[to],
    });
}
pub(crate) fn simplify(
    p: &[V],
    faces: &[[usize; 3]],
    locked: &[bool],
    target: usize,
    max_error: f64,
) -> (Vec<[usize; 3]>, f64) {
    let faces: Vec<[usize; 3]> = faces
        .iter()
        .copied()
        .filter(|&[a, b, c]| {
            a != b && b != c && a != c && (p[b] - p[a]).cross(p[c] - p[a]).len() > 1e-15
        })
        .collect();
    let mut tris: Vec<Option<[usize; 3]>> = faces.iter().copied().map(Some).collect();
    let mut incident = vec![Vec::new(); p.len()];
    let mut q = vec![[0.0; 10]; p.len()];
    for (i, &[a, b, c]) in faces.iter().enumerate() {
        for v in [a, b, c] {
            incident[v].push(i);
        }
        let n = (p[b] - p[a]).cross(p[c] - p[a]);
        if n.len() <= 1e-15 {
            continue;
        }
        let n = n.unit();
        let [x, y, z] = n.a();
        let d = -n.dot(p[a]);
        let quad = [
            x * x,
            x * y,
            x * z,
            x * d,
            y * y,
            y * z,
            y * d,
            z * z,
            z * d,
            d * d,
        ];
        for v in [a, b, c] {
            for k in 0..10 {
                q[v][k] += quad[k];
            }
        }
    }
    let mut versions = vec![0; p.len()];
    let mut radius = vec![0.0f64; p.len()];
    let mut heap = BinaryHeap::new();
    let mut edges = Vec::with_capacity(faces.len() * 3);
    for &[a, b, c] in &faces {
        for (u, v) in [(a, b), (b, c), (c, a)] {
            edges.push((u.min(v), u.max(v)));
        }
    }
    edges.sort_unstable();
    edges.dedup();
    for (u, v) in edges {
        add_candidate(&mut heap, p, &q, &versions, locked, u, v);
        add_candidate(&mut heap, p, &q, &versions, locked, v, u);
    }
    let mut left = faces.len();
    let mut used: f64 = 0.0;
    while left > target {
        let Some(c) = heap.pop() else {
            break;
        };
        if c.vf != versions[c.from] || c.vt != versions[c.to] {
            continue;
        }
        let displacement = radius[c.to].max(radius[c.from] + (p[c.from] - p[c.to]).len());
        if displacement > max_error {
            continue;
        }
        let affected = incident[c.from].clone();
        let mut removed = 0;
        let mut flip = false;
        for &i in &incident[c.from] {
            let t = tris[i].unwrap();
            if t.contains(&c.to) {
                removed += 1;
                continue;
            }
            let old = (p[t[1]] - p[t[0]]).cross(p[t[2]] - p[t[0]]);
            let nt = t.map(|v| if v == c.from { c.to } else { v });
            let new = (p[nt[1]] - p[nt[0]]).cross(p[nt[2]] - p[nt[0]]);
            if new.len() <= 1e-15 || old.dot(new) <= 0.0 {
                flip = true;
                break;
            }
        }
        if removed == 0 || left <= removed || incident[c.to].len() == removed || flip {
            continue;
        }
        let neighbors = |v: usize| -> Vec<usize> {
            let mut result: Vec<_> = incident[v]
                .iter()
                .flat_map(|&i| tris[i].unwrap())
                .filter(|&x| x != v)
                .collect();
            result.sort_unstable();
            result.dedup();
            result
        };
        let from_neighbors = neighbors(c.from);
        let to_neighbors = neighbors(c.to);
        if from_neighbors
            .iter()
            .filter(|v| to_neighbors.binary_search(v).is_ok())
            .count()
            != removed
        {
            continue;
        }
        let disappearing_locked = incident[c.from]
            .iter()
            .filter_map(|&i| tris[i])
            .filter(|t| t.contains(&c.to))
            .flat_map(|t| t.into_iter())
            .filter(|&v| locked[v])
            .any(|v| {
                incident[v]
                    .iter()
                    .all(|&i| tris[i].is_some_and(|t| t.contains(&c.from) && t.contains(&c.to)))
            });
        if disappearing_locked {
            continue;
        }
        radius[c.to] = displacement;
        used = used.max(displacement);
        for k in 0..10 {
            q[c.to][k] += q[c.from][k];
        }
        for &i in &affected {
            if let Some(t) = tris[i] {
                for v in t {
                    let at = incident[v].iter().position(|&face| face == i).unwrap();
                    incident[v].swap_remove(at);
                }
            }
        }
        for &i in &affected {
            if let Some(t) = tris[i] {
                let t = t.map(|v| if v == c.from { c.to } else { v });
                if t[0] == t[1] || t[1] == t[2] || t[0] == t[2] {
                    tris[i] = None;
                    left -= 1;
                } else {
                    tris[i] = Some(t);
                    for v in t {
                        incident[v].push(i);
                    }
                }
            }
        }
        versions[c.from] += 1;
        versions[c.to] += 1;
        let mut neighbors: Vec<_> = incident[c.to]
            .iter()
            .flat_map(|&i| tris[i].unwrap())
            .filter(|&v| v != c.to)
            .collect();
        neighbors.sort_unstable();
        neighbors.dedup();
        for v in neighbors {
            add_candidate(&mut heap, p, &q, &versions, locked, c.to, v);
            add_candidate(&mut heap, p, &q, &versions, locked, v, c.to);
        }
    }
    (tris.into_iter().flatten().collect(), used)
}
fn acmr(faces: &[[usize; 3]]) -> f64 {
    if faces.is_empty() {
        return 0.0;
    }
    let mut cache: Vec<usize> = Vec::new();
    let mut misses = 0;
    for &v in faces.iter().flatten() {
        if let Some(i) = cache.iter().position(|&x| x == v) {
            cache.remove(i);
        } else {
            misses += 1;
        }
        cache.insert(0, v);
        cache.truncate(32);
    }
    misses as f64 / faces.len() as f64
}
fn optimize(faces: &mut Vec<[usize; 3]>, vertices: usize) {
    let before = acmr(faces);
    let mut offsets = vec![0usize; vertices + 1];
    for &v in faces.iter().flatten() {
        offsets[v + 1] += 1;
    }
    for v in 0..vertices {
        offsets[v + 1] += offsets[v];
    }
    let mut remaining: Vec<usize> = offsets.windows(2).map(|w| w[1] - w[0]).collect();
    let mut next_offset = offsets[..vertices].to_vec();
    let mut incident = vec![0; offsets[vertices]];
    for (i, face) in faces.iter().enumerate() {
        for &v in face {
            incident[next_offset[v]] = i;
            next_offset[v] += 1;
        }
    }
    let score = |remaining: usize, position: Option<usize>| {
        if remaining == 0 {
            return 0.0;
        }
        2.0 / (remaining as f64).sqrt()
            + position.map_or(0.0, |k| {
                if k < 3 {
                    0.75
                } else {
                    (1.0 - (k - 3) as f64 / 29.0).powf(1.5)
                }
            })
    };
    let mut vertex_scores: Vec<f64> = remaining.iter().map(|&n| score(n, None)).collect();
    let mut triangle_scores: Vec<f64> = faces
        .iter()
        .map(|t| t.iter().map(|&v| vertex_scores[v]).sum())
        .collect();
    let mut done = vec![false; faces.len()];
    let mut marked = vec![false; faces.len()];
    let mut cache: Vec<usize> = Vec::new();
    let mut out = Vec::with_capacity(faces.len());
    let mut cursor = 0;
    let mut next = None;
    while out.len() < faces.len() {
        let chosen = next.take().unwrap_or_else(|| {
            while done[cursor] {
                cursor += 1;
            }
            cursor
        });
        done[chosen] = true;
        let t = faces[chosen];
        out.push(t);
        let mut changed = cache.clone();
        for v in t {
            remaining[v] -= 1;
            if let Some(i) = cache.iter().position(|&x| x == v) {
                cache.remove(i);
            }
            cache.insert(0, v);
            cache.truncate(32);
            if !changed.contains(&v) {
                changed.push(v);
            }
        }
        let mut affected = Vec::new();
        for &v in &changed {
            let new_score = score(remaining[v], cache.iter().position(|&x| x == v));
            vertex_scores[v] = new_score;
            for &i in &incident[offsets[v]..offsets[v + 1]] {
                if !done[i] && !marked[i] {
                    marked[i] = true;
                    affected.push(i);
                }
            }
        }
        for i in affected {
            marked[i] = false;
            triangle_scores[i] = faces[i].iter().map(|&v| vertex_scores[v]).sum();
            if !faces[i].iter().any(|v| cache.contains(v)) {
                continue;
            }
            if next.is_none_or(|best| {
                triangle_scores[i]
                    .total_cmp(&triangle_scores[best])
                    .then_with(|| best.cmp(&i))
                    .is_gt()
            }) {
                next = Some(i);
            }
        }
    }
    if acmr(&out) <= before {
        *faces = out;
    }
}

fn locks(g: &Geometry, borders: bool, seams: bool) -> Vec<bool> {
    let mut locked = vec![false; g.p.len()];
    let mut edges = BTreeMap::new();
    if borders {
        for &[a, b, c] in &g.f {
            for (u, v) in [(a, b), (b, c), (c, a)] {
                *edges.entry((u.min(v), u.max(v))).or_insert(0usize) += 1;
            }
        }
        for ((a, b), count) in edges {
            if count == 1 {
                locked[a] = true;
                locked[b] = true;
            }
        }
    }
    let uv = g
        .attrs
        .iter()
        .find(|a| a.target.is_none() && a.name == "TEXCOORD_0");
    let mut locations: BTreeMap<[u64; 3], Vec<usize>> = BTreeMap::new();
    for (i, p) in g.p.iter().enumerate() {
        locations
            .entry(p.a().map(|x| if x == 0.0 { 0 } else { x.to_bits() }))
            .or_default()
            .push(i);
    }
    for ids in locations.values() {
        if ids.len() < 2 {
            continue;
        }
        for &a in ids {
            for &b in ids {
                let uv_diff = seams && uv.is_some_and(|u| u.values[a] != u.values[b]);
                let normal_diff =
                    !g.normals.is_empty() && (g.normals[a] - g.normals[b]).len() > 1e-6;
                if uv_diff || normal_diff {
                    locked[a] = true;
                    locked[b] = true;
                }
            }
        }
    }
    locked
}

// Extensions and custom extras may index the original tables. make-model's
// extras describe parts and materials. The loader expands sparse accessors.
fn can_compact(value: &J, from_modeler: bool) -> bool {
    match value {
        J::Arr(items) => items.iter().all(|v| can_compact(v, from_modeler)),
        J::Obj(fields) => fields.iter().all(|(key, v)| match key.as_str() {
            "extensions" | "extensionsUsed" | "extensionsRequired" | "sparse" => false,
            "extras" if !from_modeler => false,
            _ => can_compact(v, from_modeler),
        }),
        _ => true,
    }
}

pub(crate) fn execute(m: &Model, j: &J) -> R<J> {
    let ratio = j["simplify_target_ratio"].opt_f(1.0)?;
    let before: usize = m.meshes.iter().map(|x| x.triangles.len()).sum();
    if before == 0 {
        return fail("mesh-polish simplification needs triangles");
    }
    let target = j["simplify_max_tris"].opt_u(((before as f64 * ratio).round() as usize).max(1))?;
    let max_error = j["max_geometric_error"].opt_f(f64::INFINITY)?;
    let borders = j["lock_borders"] != J::Bool(false);
    let seams = j["preserve_uv_seams"] != J::Bool(false);
    let cache = j["optimize_vertex_cache"] != J::Bool(false);
    let mut doc = m.doc.clone();
    let mut bin = m.bin.clone();
    let mut uses = vec![0; doc["meshes"].items()?.len()];
    for n in doc["nodes"].items()? {
        if let Ok(id) = n["mesh"].u() {
            *uses.get_mut(id).ok_or("invalid mesh reference")? += 1;
        }
    }
    let mut group = BTreeMap::<usize, Vec<_>>::new();
    for mesh in &m.meshes {
        group.entry(mesh.node).or_default().push(mesh);
    }
    let mut after = 0;
    // triangles left above each part's goal: what no collapse could remove
    let mut over = 0;
    let mut parts = Vec::new();
    let mut max_used: f64 = 0.0;
    let mut old_misses = 0.0;
    let mut new_misses = 0.0;
    let simplified_nodes: BTreeSet<_> = group.keys().copied().collect();
    let mut dropped = crate::mesh_polish::Dropped::default();
    for (node, meshes) in group {
        let mid = m.doc["nodes"].items()?[node]["mesh"].u()?;
        let mut data = m.doc["meshes"].items()?[mid].clone();
        if let J::Obj(map) = &mut data {
            map.remove("weights");
        }
        if let J::Arr(prims) = &mut data["primitives"] {
            for (mesh, prim) in meshes.iter().zip(prims.iter_mut()) {
                let mut g = Geometry::read(m, mesh, prim, !mesh.binds.is_empty())?;
                g.attrs.retain(|a| a.target.is_none());
                g.normals = mesh.normals.clone();
                if !mesh.binds.is_empty() {
                    let (_, joints) =
                        m.attribute(prim["attributes"]["JOINTS_0"].u()?, g.p.len())?;
                    let (_, weights) =
                        m.attribute(prim["attributes"]["WEIGHTS_0"].u()?, g.p.len())?;
                    g.skin.clear();
                    for (joints, weights) in joints.iter().zip(weights.iter()) {
                        let sum: f64 = weights.iter().sum();
                        if !sum.is_finite()
                            || sum <= 0.0
                            || weights.iter().any(|w| !w.is_finite() || *w < 0.0)
                            || joints.iter().any(|j| {
                                *j < 0.0 || j.fract() != 0.0 || *j >= mesh.binds.len() as f64
                            })
                        {
                            return fail("mesh-polish invalid skin joints or weights");
                        }
                        g.skin.push(
                            (0..4)
                                .map(|i| (joints[i] as usize, weights[i] / sum))
                                .collect(),
                        );
                    }
                }
                let n = g.f.len();
                let goal = ((target as f64 * n as f64 / before as f64).round() as usize).max(1);
                let locked = locks(&g, borders, seams);
                let (faces, used) = simplify(&g.p, &g.f, &locked, goal, max_error);
                g.f = faces;
                if g.f.is_empty() {
                    return fail("mesh-polish simplification produced no triangles");
                }
                let cb = acmr(&g.f);
                if cache {
                    optimize(&mut g.f, g.p.len());
                }
                let ca = acmr(&g.f);
                old_misses += cb * g.f.len() as f64;
                new_misses += ca * g.f.len() as f64;
                max_used = max_used.max(used);
                after += g.f.len();
                over += g.f.len().saturating_sub(goal);
                parts.push(obj([
                    ("node", num(node)),
                    ("tris_before", num(n)),
                    ("tris_target", num(goal)),
                    ("tris_after", num(g.f.len())),
                    ("max_error_used", J::Num(used)),
                    ("acmr_before", J::Num(cb)),
                    ("acmr_after", J::Num(ca)),
                ]));
                g.compact();
                if let J::Obj(map) = prim
                    && map.remove("targets").is_some()
                {
                    dropped.targets += 1;
                }
                g.write(&mut doc, &mut bin, prim)?;
            }
        }
        uses[mid] -= 1;
        let id = if uses[mid] == 0 {
            if let J::Arr(ms) = &mut doc["meshes"] {
                ms[mid] = data;
            }
            mid
        } else {
            doc["meshes"].push(data)?
        };
        if let J::Arr(ns) = &mut doc["nodes"] {
            ns[node]["mesh"] = num(id);
            if let J::Obj(map) = &mut ns[node] {
                map.remove("weights");
            }
        }
    }
    if let Some(J::Arr(animations)) = doc.get_mut("animations") {
        for animation in animations {
            if let J::Arr(channels) = &mut animation["channels"] {
                let before = channels.len();
                channels.retain(|channel| {
                    channel["target"]["path"].s().ok() != Some("weights")
                        || !channel["target"]["node"]
                            .u()
                            .is_ok_and(|id| simplified_nodes.contains(&id))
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
    }
    dropped.report();
    let from_modeler = doc["asset"]["generator"].s().ok() == Some("FormFrame make-model");
    if can_compact(&doc, from_modeler) {
        bin = crate::retopo::compact_buffers(&mut doc, &bin)?;
    }
    let dst = Path::new(j["output"].s()?);
    let out = crate::model::write_glb(doc, &bin, &[], dst)?;
    Model::load(&out.tmp)?;
    out.finish()?;
    let summary = format!(
        "SIMPLIFY=DONE TRIS={before}->{after} RATIO={:.3} ACMR={:.3}->{:.3}",
        after as f64 / before as f64,
        old_misses / after as f64,
        new_misses / after as f64
    );
    let mut warnings = Vec::<J>::new();
    let reach = crate::dynamics::Convergence {
        error: over as f64,
        tolerance: 0.,
    };
    warnings.extend(
        reach
            .warning(
                "mesh-polish simplification",
                "triangles",
                "try a higher triangle target or raise max_geometric_error within your tolerance. Keep lock_borders and preserve_uv_seams enabled for closed surfaces and verify the result with mesh-qa",
            )
            .map(|w| st(&w)),
    );
    if j["compact"] == J::Bool(true) {
        return Ok(obj([
            ("ok", J::Bool(true)),
            ("op", st("mesh-polish")),
            ("summary", st(&summary)),
            ("output", st(&dst.to_string_lossy())),
            ("warnings", arr(warnings)),
        ]));
    }
    Ok(obj([
        ("ok", J::Bool(true)),
        ("op", st("mesh-polish")),
        ("summary", st(&summary)),
        ("output", st(&dst.to_string_lossy())),
        ("faces_before", num(before)),
        ("faces_after", num(after)),
        ("target_faces", num(target)),
        ("target_reached", J::Bool(reach.converged())),
        ("achieved_ratio", J::Num(after as f64 / before as f64)),
        ("max_error_used", J::Num(max_used)),
        ("acmr_before", J::Num(old_misses / after as f64)),
        ("acmr_after", J::Num(new_misses / after as f64)),
        ("cache_size", num(32)),
        ("weights_normalized", J::Bool(true)),
        ("uv_seams_preserved", J::Bool(seams)),
        ("borders_locked", J::Bool(borders)),
        ("parts", arr(parts)),
        ("warnings", arr(warnings)),
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn collapse_keeps_winding_and_removes_degenerate_faces() {
        let mut p = Vec::new();
        for y in 0..5 {
            for x in 0..5 {
                p.push(V(x as f64, y as f64, 0.0));
            }
        }
        let mut f = Vec::new();
        for y in 0..4 {
            for x in 0..4 {
                let a = y * 5 + x;
                f.push([a, a + 1, a + 5]);
                f.push([a + 1, a + 6, a + 5]);
            }
        }
        let (out, _) = simplify(&p, &f, &vec![false; p.len()], 12, f64::INFINITY);
        assert!(out.len() <= 12);
        for [a, b, c] in out {
            assert!(a != b && b != c && a != c);
            assert!((p[b] - p[a]).cross(p[c] - p[a]).2 > 0.0);
        }
    }
}
