use crate::{
    R,
    assemble::{Sample, accessor, nearest, tree},
    fail,
    json::*,
    math::{M, V},
    model::{Mesh, Model},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

pub(crate) struct Attribute {
    pub(crate) target: Option<usize>,
    pub(crate) name: String,
    pub(crate) width: usize,
    pub(crate) values: Vec<[f64; 4]>,
}
struct SimplifyOpts {
    target: usize,
    protect: f64,
    smooth_iters: usize,
    align_joint_loops: f64,
    crease_angle_deg: f64,
    split_creases: bool,
    purify_slivers: bool,
    edge_flip_iters: usize,
    post_smooth_flip_iters: usize,
    bone_axes: BTreeMap<usize, V>,
}
#[derive(Default)]
struct PurifyStats {
    edge_flips: usize,
    taubin_iters: usize,
    volume_before: f64,
    volume_after: f64,
}
pub(crate) struct Geometry {
    pub(crate) p: Vec<V>,
    pub(crate) f: Vec<[usize; 3]>,
    pub(crate) attrs: Vec<Attribute>,
    pub(crate) skin: Vec<Vec<(usize, f64)>>,
    pub(crate) normals: Vec<V>,
}
fn normals(p: &[V], f: &[[usize; 3]]) -> Vec<V> {
    let mut n = vec![V::default(); p.len()];
    for &[a, b, c] in f {
        let d = (p[b] - p[a]).cross(p[c] - p[a]);
        for i in [a, b, c] {
            n[i] = n[i] + d
        }
    }
    n.into_iter().map(V::unit).collect()
}
fn weights(a: &[(usize, f64)], b: &[(usize, f64)], t: f64) -> Vec<(usize, f64)> {
    let mut m = BTreeMap::new();
    for (list, k) in [(a, 1. - t), (b, t)] {
        for &(id, w) in list {
            *m.entry(id).or_insert(0.) += k * w
        }
    }
    let mut v: Vec<_> = m.into_iter().filter(|p| p.1 > 0.).collect();
    v.sort_by(|a, b| b.1.total_cmp(&a.1));
    v.truncate(4);
    let sum = v.iter().map(|p| p.1).sum::<f64>();
    for p in &mut v {
        p.1 /= sum
    }
    v
}
impl Geometry {
    pub(crate) fn read(m: &Model, mesh: &Mesh, prim: &J, skin: bool) -> R<Self> {
        let mut attrs = vec![];
        for (target, set) in std::iter::once((None, &prim["attributes"])).chain(
            prim["targets"]
                .list()?
                .iter()
                .enumerate()
                .map(|(k, t)| (Some(k), t)),
        ) {
            for (name, a) in set.obj()? {
                if target.is_none()
                    && (matches!(name.as_str(), "POSITION" | "NORMAL" | "TANGENT")
                        || name.starts_with("JOINTS_")
                        || name.starts_with("WEIGHTS_"))
                {
                    continue;
                }
                let (width, values) = m.attribute(a.u()?, mesh.verts.len())?;
                attrs.push(Attribute {
                    target,
                    name: name.clone(),
                    width,
                    values,
                });
            }
        }
        Ok(Self {
            p: mesh.verts.clone(),
            normals: vec![],
            f: mesh.triangles.clone(),
            attrs,
            skin: if skin {
                mesh.weights.iter().map(|w| weights(w, &[], 0.)).collect()
            } else {
                vec![]
            },
        })
    }
    fn remap(&mut self, ids: &[usize]) {
        for a in &mut self.attrs {
            a.values = ids.iter().map(|&i| a.values[i]).collect()
        }
        if !self.skin.is_empty() {
            self.skin = ids.iter().map(|&i| self.skin[i].clone()).collect()
        }
        if !self.normals.is_empty() {
            self.normals = ids.iter().map(|&i| self.normals[i]).collect()
        }
        self.p = ids.iter().map(|&i| self.p[i]).collect()
    }
    fn set_uv(&mut self, uv: Vec<[f64; 4]>) {
        self.attrs.retain(|a| a.name != "TEXCOORD_0");
        self.attrs.push(Attribute {
            target: None,
            name: "TEXCOORD_0".into(),
            width: 2,
            values: uv,
        })
    }
    fn vertex_bone_axis(&self, v: usize, bone_axes: &BTreeMap<usize, V>) -> Option<V> {
        let mut acc = V::default();
        let mut ref_axis: Option<V> = None;
        for &(j, w) in self.skin.get(v)? {
            if let Some(&ax) = bone_axes.get(&j) {
                let aligned = match ref_axis {
                    Some(r) if ax.dot(r) < 0.0 => -ax,
                    Some(_) => ax,
                    None => {
                        ref_axis = Some(ax);
                        ax
                    }
                };
                acc = acc + aligned * w;
            }
        }
        (acc.len() > 1e-6).then(|| acc.unit())
    }
    fn skin_distance(&self, a: usize, b: usize) -> f64 {
        let wa = &self.skin[a];
        let wb = &self.skin[b];
        if wa.is_empty() && wb.is_empty() {
            return 0.0;
        }
        let mut diff = BTreeMap::<usize, f64>::new();
        for &(j, w) in wa {
            *diff.entry(j).or_insert(0.0) += w;
        }
        for &(j, w) in wb {
            *diff.entry(j).or_insert(0.0) -= w;
        }
        diff.into_values().map(f64::abs).sum()
    }
    fn pos_key(p: V) -> [i64; 3] {
        p.a().map(|c| (c * 1e4).clamp(-9e15, 9e15).round() as i64)
    }
    fn seam_mask(&self) -> Vec<bool> {
        let mut seam = vec![false; self.p.len()];
        let mut locations = BTreeMap::new();
        for (i, &p) in self.p.iter().enumerate() {
            if let Some(old) = locations.insert(Self::pos_key(p), i) {
                seam[i] = true;
                seam[old] = true;
            }
        }
        seam
    }
    fn purify_edge_flips(&mut self, crease_cos: f64, max_iters: usize) -> usize {
        if max_iters == 0 || self.f.len() < 2 {
            return 0;
        }
        let uv_attr = self
            .attrs
            .iter()
            .position(|a| a.target.is_none() && a.name == "TEXCOORD_0");
        let seam = self.seam_mask();
        let mut total_flips = 0usize;
        for _ in 0..max_iters {
            let mut edge_faces = BTreeMap::<(usize, usize), Vec<usize>>::new();
            let mut edge_set = BTreeSet::<(usize, usize)>::new();
            for (fi, &tri) in self.f.iter().enumerate() {
                for i in 0..3 {
                    let u = tri[i];
                    let v = tri[(i + 1) % 3];
                    let key = (u.min(v), u.max(v));
                    edge_faces.entry(key).or_default().push(fi);
                    edge_set.insert(key);
                }
            }
            let mut touched = vec![false; self.f.len()];
            let mut flips_this_pass = 0usize;
            for (&(u, v), faces) in &edge_faces {
                if faces.len() != 2 || seam[u] || seam[v] {
                    continue;
                }
                let (fa, fb) = (faces[0], faces[1]);
                if touched[fa] || touched[fb] {
                    continue;
                }
                let ta = self.f[fa];
                let tb = self.f[fb];
                let opp_in = |tri: [usize; 3], p0: usize, p1: usize| -> Option<usize> {
                    for k in 0..3 {
                        if tri[k] == p0 && tri[(k + 1) % 3] == p1 {
                            return Some(tri[(k + 2) % 3]);
                        }
                    }
                    None
                };
                let (f0, f1, opp0, opp1) =
                    if let (Some(o0), Some(o1)) = (opp_in(ta, u, v), opp_in(tb, v, u)) {
                        (fa, fb, o0, o1)
                    } else if let (Some(o0), Some(o1)) = (opp_in(tb, u, v), opp_in(ta, v, u)) {
                        (fb, fa, o0, o1)
                    } else {
                        continue;
                    };
                if opp0 == opp1 || edge_set.contains(&(opp0.min(opp1), opp0.max(opp1))) {
                    continue;
                }
                let min_ang = |tri: [usize; 3]| {
                    crate::mesh_health::tri_min_angle_rad(
                        self.p[tri[0]],
                        self.p[tri[1]],
                        self.p[tri[2]],
                    )
                };
                const SLIVER_NORMAL_RAD: f64 = 8.0 * std::f64::consts::PI / 180.0;
                let before_min = min_ang(self.f[f0]).min(min_ang(self.f[f1]));
                let is_sliver = before_min < SLIVER_NORMAL_RAD;
                let face_raw_n = |tri: [usize; 3]| {
                    let [a, b, c] = tri.map(|idx| self.p[idx]);
                    (b - a).cross(c - a)
                };
                let n0_raw = face_raw_n(self.f[f0]);
                let n1_raw = face_raw_n(self.f[f1]);
                let (l0, l1) = (n0_raw.len(), n1_raw.len());
                if l0 <= 1e-12 || l1 <= 1e-12 {
                    continue;
                }
                let (n0, n1) = (n0_raw * (1.0 / l0), n1_raw * (1.0 / l1));
                if !is_sliver && n0.dot(n1) < crease_cos {
                    continue;
                }
                if !self.skin.is_empty() {
                    let cur_s = self.skin_distance(u, v);
                    let new_s = self.skin_distance(opp0, opp1);
                    if new_s > 1.25 && new_s > cur_s + 0.5 {
                        continue;
                    }
                }
                let t0 = [u, opp1, opp0];
                let t1 = [v, opp0, opp1];
                let n0_new_raw = face_raw_n(t0);
                let n1_new_raw = face_raw_n(t1);
                let (ln0, ln1) = (n0_new_raw.len(), n1_new_raw.len());
                if ln0 <= 1e-12 || ln1 <= 1e-12 {
                    continue;
                }
                let (n0_new, n1_new) = (n0_new_raw * (1.0 / ln0), n1_new_raw * (1.0 / ln1));
                let avg_n = (n0_raw + n1_raw).unit();
                let ori_ok = if is_sliver {
                    n0_new.dot(avg_n) > 0.25
                        && n1_new.dot(avg_n) > 0.25
                        && n0_new.dot(n1_new) >= crease_cos
                } else {
                    n0_new.dot(n0) > 0.25
                        && n0_new.dot(n1) > 0.25
                        && n1_new.dot(n0) > 0.25
                        && n1_new.dot(n1) > 0.25
                        && n0_new.dot(n1_new) >= crease_cos
                };
                if !ori_ok {
                    continue;
                }
                if let Some(ui) = uv_attr {
                    let uvs = &self.attrs[ui].values;
                    let uv_area2 = |tri: [usize; 3]| {
                        let [a, b, c] = tri.map(|idx| uvs[idx]);
                        (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])
                    };
                    let oa0 = uv_area2(self.f[f0]);
                    let oa1 = uv_area2(self.f[f1]);
                    if oa0.abs() > 1e-12 && oa1.abs() > 1e-12 {
                        let na0 = uv_area2(t0);
                        let na1 = uv_area2(t1);
                        if na0 * oa0 <= 1e-20 || na1 * oa1 <= 1e-20 {
                            continue;
                        }
                    }
                }
                let after_min = min_ang(t0).min(min_ang(t1));
                if after_min <= before_min + 1e-4 {
                    continue;
                }
                self.f[f0] = t0;
                self.f[f1] = t1;
                edge_set.remove(&(u, v));
                edge_set.insert((opp0.min(opp1), opp0.max(opp1)));
                touched[f0] = true;
                touched[f1] = true;
                flips_this_pass += 1;
            }
            total_flips += flips_this_pass;
            if flips_this_pass == 0 {
                break;
            }
        }
        total_flips
    }
    fn is_welded_closed(&self) -> bool {
        if self.f.is_empty() {
            return false;
        }
        let mut weld_map = BTreeMap::<[i64; 3], usize>::new();
        let mut w = Vec::with_capacity(self.p.len());
        let mut next = 0usize;
        for &v in &self.p {
            let q = [
                (v.0 * 1e4).clamp(-9e15, 9e15).round() as i64,
                (v.1 * 1e4).clamp(-9e15, 9e15).round() as i64,
                (v.2 * 1e4).clamp(-9e15, 9e15).round() as i64,
            ];
            let id = *weld_map.entry(q).or_insert_with(|| {
                let id = next;
                next += 1;
                id
            });
            w.push(id);
        }
        let mut edge_counts = BTreeMap::<(usize, usize), usize>::new();
        for &[a, b, c] in &self.f {
            let wt = [w[a], w[b], w[c]];
            for i in 0..3 {
                let u = wt[i];
                let v = wt[(i + 1) % 3];
                if u != v {
                    *edge_counts.entry((u.min(v), u.max(v))).or_insert(0) += 1;
                }
            }
        }
        edge_counts.values().all(|&c| c == 2)
    }
    fn commit_safe_positions(p: &mut Vec<V>, f: &[[usize; 3]], mut next: Vec<V>) -> f64 {
        let mut scale = 1.0_f64;
        for _ in 0..12 {
            let safe = f.iter().all(|&tri| {
                let [a, b, c] = tri.map(|i| p[i]);
                let [x, y, z] = tri.map(|i| next[i]);
                let n_old = (b - a).cross(c - a);
                let n_new = (y - x).cross(z - x);
                n_old.dot(n_old) <= 1e-24 || (n_new.dot(n_new) > 1e-24 && n_old.dot(n_new) > 0.0)
            });
            if safe {
                *p = next;
                return scale;
            }
            for (q, old) in next.iter_mut().zip(p.iter()) {
                *q = q.lerp(*old, 0.5);
            }
            scale *= 0.5;
        }
        0.0
    }
    fn restore_closed_volume(&mut self, locked: &[bool], target_vol: f64) -> f64 {
        let mut vol_after = crate::mesh_health::signed_volume(&self.p, &self.f);
        if target_vol.abs() <= 1e-9 || !self.is_welded_closed() {
            return vol_after;
        }
        for _ in 0..3 {
            if (vol_after - target_vol).abs() / target_vol.abs() <= 1e-4 {
                break;
            }
            let mut grad = vec![V::default(); self.p.len()];
            for &[a, b, c] in &self.f {
                let area_vec = (self.p[b] - self.p[a]).cross(self.p[c] - self.p[a]) * (1.0 / 6.0);
                grad[a] = grad[a] + area_vec;
                grad[b] = grad[b] + area_vec;
                grad[c] = grad[c] + area_vec;
            }
            let mut denom = 0.0;
            let mut dirs = vec![V::default(); self.p.len()];
            for (i, g) in grad.iter().enumerate() {
                if locked[i] || g.len() <= 1e-12 {
                    continue;
                }
                let dir = g.unit();
                dirs[i] = dir;
                denom += g.dot(dir);
            }
            if denom.abs() <= 1e-9 {
                break;
            }
            let alpha = (target_vol - vol_after) / denom;
            let mut next = self.p.clone();
            for (i, dir) in dirs.iter().enumerate() {
                if !locked[i] && dir.len() > 0.5 {
                    next[i] = self.p[i] + *dir * alpha;
                }
            }
            if Self::commit_safe_positions(&mut self.p, &self.f, next) == 0.0 {
                break;
            }
            vol_after = crate::mesh_health::signed_volume(&self.p, &self.f);
        }
        vol_after
    }
    fn taubin_locked_mask(&self, crease_cos: f64) -> Vec<bool> {
        const SLIVER_NORMAL_RAD: f64 = 8.0 * std::f64::consts::PI / 180.0;
        let mut locked = self.seam_mask();
        let mut edges = BTreeMap::<(usize, usize), Vec<usize>>::new();
        for (fi, &tri) in self.f.iter().enumerate() {
            for i in 0..3 {
                let a = tri[i];
                let b = tri[(i + 1) % 3];
                edges.entry((a.min(b), a.max(b))).or_default().push(fi);
            }
        }
        let face_unit_n = |tri: [usize; 3]| {
            let [a, b, c] = tri.map(|idx| self.p[idx]);
            (b - a).cross(c - a).unit()
        };
        let tri_min = |tri: [usize; 3]| {
            crate::mesh_health::tri_min_angle_rad(self.p[tri[0]], self.p[tri[1]], self.p[tri[2]])
        };
        for (&(a, b), faces) in &edges {
            if faces.len() != 2 {
                locked[a] = true;
                locked[b] = true;
            } else {
                let f0 = self.f[faces[0]];
                let f1 = self.f[faces[1]];
                let both_healthy =
                    tri_min(f0) >= SLIVER_NORMAL_RAD && tri_min(f1) >= SLIVER_NORMAL_RAD;
                if both_healthy && face_unit_n(f0).dot(face_unit_n(f1)) < crease_cos {
                    locked[a] = true;
                    locked[b] = true;
                }
            }
        }
        locked
    }
    fn taubin_smooth(&mut self, crease_cos: f64, iters: usize, target_vol: f64) -> (f64, f64) {
        let vol_before = target_vol;
        if iters == 0 || self.f.is_empty() {
            return (
                vol_before,
                crate::mesh_health::signed_volume(&self.p, &self.f),
            );
        }
        const LAMBDA: f64 = 0.50;
        let locked = self.taubin_locked_mask(crease_cos);
        let mut nbr_sets = vec![BTreeSet::<usize>::new(); self.p.len()];
        let mut vert_faces = vec![Vec::<usize>::new(); self.p.len()];
        for (fi, &[a, b, c]) in self.f.iter().enumerate() {
            nbr_sets[a].extend([b, c]);
            nbr_sets[b].extend([a, c]);
            nbr_sets[c].extend([a, b]);
            vert_faces[a].push(fi);
            vert_faces[b].push(fi);
            vert_faces[c].push(fi);
        }
        let neighbors: Vec<Vec<usize>> = nbr_sets
            .into_iter()
            .map(|s| s.into_iter().collect())
            .collect();
        let build_laplacian = |p: &[V], factor: f64, guard_incident: bool| -> Vec<V> {
            let mut next = p.to_vec();
            for (i, nbrs) in neighbors.iter().enumerate() {
                if locked[i] || nbrs.is_empty() {
                    continue;
                }
                let mut sum = V::default();
                for &j in nbrs {
                    sum = sum + (p[j] - p[i]);
                }
                let mut cand = p[i] + sum * (factor / nbrs.len() as f64);
                if guard_incident {
                    for _ in 0..6 {
                        let ok = vert_faces[i].iter().all(|&fi| {
                            let tri = self.f[fi];
                            let [a, b, c] = tri.map(|k| p[k]);
                            let [x, y, z] = tri.map(|k| if k == i { cand } else { p[k] });
                            let n_old = (b - a).cross(c - a);
                            let n_new = (y - x).cross(z - x);
                            n_old.dot(n_old) <= 1e-24
                                || (n_new.dot(n_new) > 1e-24 && n_old.dot(n_new) > 0.0)
                        });
                        if ok {
                            break;
                        }
                        cand = cand.lerp(p[i], 0.5);
                    }
                }
                next[i] = cand;
            }
            next
        };
        for _ in 0..iters {
            let lambda_next = build_laplacian(&self.p, LAMBDA, true);
            let lambda_scale = Self::commit_safe_positions(&mut self.p, &self.f, lambda_next);
            let eff_lambda = LAMBDA * lambda_scale;
            if eff_lambda > 1e-6 {
                let eff_mu = -eff_lambda / (1.0 - 0.1 * eff_lambda);
                let mu_next = build_laplacian(&self.p, eff_mu, false);
                let _ = Self::commit_safe_positions(&mut self.p, &self.f, mu_next);
            }
        }
        let vol_after = self.restore_closed_volume(&locked, vol_before);
        (vol_before, vol_after)
    }
    fn apply_crease_normals(&mut self, crease_cos: f64) {
        if self.f.is_empty() {
            return;
        }
        let face_n: Vec<V> = self
            .f
            .iter()
            .map(|&[a, b, c]| (self.p[b] - self.p[a]).cross(self.p[c] - self.p[a]))
            .collect();
        let face_unit: Vec<V> = face_n.iter().map(|n| n.unit()).collect();
        let old_len = self.p.len();
        let mut incident = vec![Vec::<usize>::new(); old_len];
        let mut edge_faces = BTreeMap::<(usize, usize), Vec<usize>>::new();
        for (fi, &tri) in self.f.iter().enumerate() {
            for k in 0..3 {
                let a = tri[k];
                let b = tri[(k + 1) % 3];
                incident[a].push(fi);
                edge_faces.entry((a.min(b), a.max(b))).or_default().push(fi);
            }
        }
        let mut vert_edges: Vec<Vec<(usize, usize)>> = vec![Vec::new(); old_len];
        for (&(ea, eb), faces) in &edge_faces {
            for idx_a in 0..faces.len() {
                for idx_b in (idx_a + 1)..faces.len() {
                    let pair = (faces[idx_a], faces[idx_b]);
                    vert_edges[ea].push(pair);
                    if eb != ea {
                        vert_edges[eb].push(pair);
                    }
                }
            }
        }
        let mut split_normals = vec![V::default(); old_len];
        for v in 0..old_len {
            let inc = &incident[v];
            if inc.is_empty() {
                continue;
            }
            let mut inc_pos = BTreeMap::new();
            for (li, &fi) in inc.iter().enumerate() {
                inc_pos.insert(fi, li);
            }
            let mut adj = vec![Vec::<usize>::new(); inc.len()];
            for &(fa, fb) in &vert_edges[v] {
                if face_unit[fa].dot(face_unit[fb]) >= crease_cos
                    && let (Some(&la), Some(&lb)) = (inc_pos.get(&fa), inc_pos.get(&fb))
                {
                    adj[la].push(lb);
                    adj[lb].push(la);
                }
            }
            let mut visited = vec![false; inc.len()];
            let mut clusters = Vec::<Vec<usize>>::new();
            for start in 0..inc.len() {
                if visited[start] {
                    continue;
                }
                visited[start] = true;
                let mut stack = vec![start];
                let mut comp = vec![];
                while let Some(cur) = stack.pop() {
                    comp.push(inc[cur]);
                    for &nxt in &adj[cur] {
                        if !visited[nxt] {
                            visited[nxt] = true;
                            stack.push(nxt);
                        }
                    }
                }
                comp.sort_unstable();
                clusters.push(comp);
            }
            let cluster_norm = |comp: &[usize]| {
                comp.iter()
                    .fold(V::default(), |acc, &fi| acc + face_n[fi])
                    .unit()
            };
            split_normals[v] = cluster_norm(&clusters[0]);
            for comp in clusters.into_iter().skip(1) {
                let new_v = self.p.len();
                self.p.push(self.p[v]);
                for attr in &mut self.attrs {
                    let row = attr.values[v];
                    attr.values.push(row);
                }
                if !self.skin.is_empty() {
                    let w = self.skin[v].clone();
                    self.skin.push(w);
                }
                split_normals.push(cluster_norm(&comp));
                for fi in comp {
                    for corner in &mut self.f[fi] {
                        if *corner == v {
                            *corner = new_v;
                        }
                    }
                }
            }
        }
        self.normals = split_normals;
    }
    fn simplify(&mut self, opts: &SimplifyOpts) -> R<PurifyStats> {
        let crease_cos = opts.crease_angle_deg.to_radians().cos();
        let mut quad = vec![[0.; 10]; self.p.len()];
        for &f in &self.f {
            let [a, b, c] = f.map(|i| self.p[i]);
            let n = (b - a).cross(c - a).unit();
            let plane = [n.0, n.1, n.2, -n.dot(a)];
            for i in f {
                let mut k = 0;
                for u in 0..4 {
                    for v in u..4 {
                        quad[i][k] += plane[u] * plane[v];
                        k += 1
                    }
                }
            }
        }
        let mut exhausted = false;
        loop {
            let pos_keys: Vec<[i64; 3]> = self.p.iter().copied().map(Self::pos_key).collect();
            let mut pos_groups = BTreeMap::<[i64; 3], Vec<usize>>::new();
            for (i, &pk) in pos_keys.iter().enumerate() {
                pos_groups.entry(pk).or_default().push(i);
            }
            let seam: Vec<bool> = pos_keys.iter().map(|pk| pos_groups[pk].len() > 1).collect();
            let mut incident = vec![vec![]; self.p.len()];
            let mut edges = BTreeMap::<_, (usize, usize)>::new();
            let mut spatial_edges = BTreeMap::<([i64; 3], [i64; 3]), usize>::new();
            let mut crease_edges = BTreeSet::<(usize, usize)>::new();
            let mut on_crease = vec![false; self.p.len()];
            let mut protected = seam.clone();
            let mut boundary = vec![false; self.p.len()];
            let mut boundary_degree = vec![0usize; self.p.len()];
            let mut singular = vec![false; self.p.len()];
            for (k, &f) in self.f.iter().enumerate() {
                for i in 0..3 {
                    let (a, b) = (f[i], f[(i + 1) % 3]);
                    incident[a].push(k);
                    let (ka, kb) = (pos_keys[a], pos_keys[b]);
                    if ka != kb {
                        let skey = if ka <= kb { (ka, kb) } else { (kb, ka) };
                        *spatial_edges.entry(skey).or_insert(0) += 1;
                    }
                    let key = (a.min(b), a.max(b));
                    let e = edges.entry(key).or_insert((0, k));
                    e.0 += 1;
                    if e.0 == 2 {
                        let normal = |t: [usize; 3]| {
                            let [a, b, c] = t.map(|v| self.p[v]);
                            (b - a).cross(c - a).unit()
                        };
                        if normal(self.f[e.1]).dot(normal(f)) < crease_cos {
                            protected[a] = true;
                            protected[b] = true;
                            on_crease[a] = true;
                            on_crease[b] = true;
                            crease_edges.insert(key);
                        }
                    }
                }
            }
            let mut spatial_boundary = vec![false; self.p.len()];
            for (&(ka, kb), &scount) in &spatial_edges {
                if scount != 2 {
                    for &v in pos_groups[&ka].iter().chain(&pos_groups[&kb]) {
                        spatial_boundary[v] = true;
                    }
                }
            }
            for (&(a, b), &(count, _)) in &edges {
                if count > 2 {
                    singular[a] = true;
                    singular[b] = true;
                }
                if count == 1 {
                    boundary_degree[a] += 1;
                    boundary_degree[b] += 1
                }
                if count != 2 {
                    boundary[a] = true;
                    boundary[b] = true;
                    protected[a] = true;
                    protected[b] = true
                }
            }
            if self.f.len() <= opts.target || exhausted {
                break;
            }
            struct CollapseCand {
                cost: f64,
                t: f64,
                twins: Vec<(usize, usize, usize)>,
            }
            let mut candidates: Vec<CollapseCand> = Vec::with_capacity(edges.len());
            let mut seen_seam_edges = BTreeSet::<([i64; 3], [i64; 3])>::new();
            let eval_edge_factor = |a: usize, b: usize, key: (usize, usize)| -> f64 {
                let d = self.p[b] - self.p[a];
                let mut factor = if protected[a]
                    || protected[b]
                    || (!self.skin.is_empty() && (self.skin[a].len() > 1 || self.skin[b].len() > 1))
                {
                    opts.protect
                } else {
                    1.
                };
                if opts.split_creases && crease_edges.contains(&key) {
                    factor = factor.max(8.0);
                }
                let mut loop_factor = 1.0;
                if opts.align_joint_loops > 0.0
                    && !self.skin.is_empty()
                    && !opts.bone_axes.is_empty()
                {
                    let d_len = d.len();
                    if d_len > 1e-9 {
                        let ax_a = self.vertex_bone_axis(a, &opts.bone_axes);
                        let ax_b = self.vertex_bone_axis(b, &opts.bone_axes);
                        let b_axis = match (ax_a, ax_b) {
                            (Some(va), Some(vb)) => {
                                let sum = va + if va.dot(vb) < 0.0 { -vb } else { vb };
                                (sum.len() > 1e-6).then(|| sum.unit())
                            }
                            (Some(va), None) => Some(va),
                            (None, Some(vb)) => Some(vb),
                            (None, None) => None,
                        };
                        if let Some(ax) = b_axis {
                            let parallel = (d * (1.0 / d_len)).dot(ax).abs().clamp(0.0, 1.0);
                            let orth = 1.0 - parallel;
                            let bend_scale = if self.skin[a].len() > 1 || self.skin[b].len() > 1 {
                                1.0
                            } else {
                                0.5
                            };
                            loop_factor = 1.0 + opts.align_joint_loops * orth * orth * bend_scale;
                        }
                    }
                }
                factor * loop_factor
            };
            let solve_t = |q: &[f64; 10], x: V, y: V, pin: Option<f64>| -> (f64, f64) {
                let cost = |p: V| {
                    let [x, y, z] = p.a();
                    q[0] * x * x
                        + 2. * x * (q[1] * y + q[2] * z + q[3])
                        + q[4] * y * y
                        + 2. * y * (q[5] * z + q[6])
                        + q[7] * z * z
                        + 2. * q[8] * z
                        + q[9]
                };
                let t = pin.unwrap_or_else(|| {
                    let (l, r, mid) = (cost(x), cost(y), cost(x.lerp(y, 0.5)));
                    let curvature = 2. * (l + r - 2. * mid);
                    if curvature > 1e-14 {
                        (0.5 + (l - r) / (2. * curvature)).clamp(0., 1.)
                    } else {
                        0.5
                    }
                });
                let d = y - x;
                (t, cost(x.lerp(y, t)).max(0.) + d.dot(d) * 0.001)
            };

            for (&(a, b), &(count, _)) in &edges {
                if singular[a] || singular[b] || (incident[a].len() == 1 && incident[b].len() == 1)
                {
                    continue;
                }
                if !seam[a] && !seam[b] {
                    if boundary_degree[a] > 2
                        || boundary_degree[b] > 2
                        || count > 2
                        || boundary[a] != boundary[b]
                        || (boundary[a] && count != 1)
                    {
                        continue;
                    }
                    let q = std::array::from_fn::<_, 10, _>(|i| quad[a][i] + quad[b][i]);
                    let pin = (opts.crease_angle_deg < 179.9 && on_crease[a] != on_crease[b])
                        .then_some(if on_crease[a] { 0.0 } else { 1.0 });
                    let (t, base_cost) = solve_t(&q, self.p[a], self.p[b], pin);
                    let w = eval_edge_factor(a, b, (a, b));
                    candidates.push(CollapseCand {
                        cost: base_cost * w,
                        t,
                        twins: vec![(a, b, count)],
                    });
                } else if seam[a] != seam[b] {
                    if count != 2 || spatial_boundary[a] || spatial_boundary[b] {
                        continue;
                    }
                    // Pin to the seam vertex so coincident twin seam vertices stay stationary.
                    let pin = Some(if seam[a] { 0.0 } else { 1.0 });
                    let q = std::array::from_fn::<_, 10, _>(|i| quad[a][i] + quad[b][i]);
                    let (t, base_cost) = solve_t(&q, self.p[a], self.p[b], pin);
                    let w = eval_edge_factor(a, b, (a, b));
                    candidates.push(CollapseCand {
                        cost: base_cost * w,
                        t,
                        twins: vec![(a, b, count)],
                    });
                } else {
                    let (ka, kb) = (pos_keys[a], pos_keys[b]);
                    if ka == kb {
                        continue;
                    }
                    let skey = if ka <= kb { (ka, kb) } else { (kb, ka) };
                    if !seen_seam_edges.insert(skey) {
                        continue;
                    }
                    let group_a = &pos_groups[&ka];
                    let group_b = &pos_groups[&kb];
                    let mut twins = Vec::new();
                    let mut used_b = BTreeSet::new();
                    let mut ok = true;
                    for &ak in group_a {
                        let mut matched: Option<(usize, usize)> = None;
                        for &bk in group_b {
                            let ekey = (ak.min(bk), ak.max(bk));
                            if let Some(&(ck, _)) = edges.get(&ekey) {
                                if matched.is_some() || !used_b.insert(bk) || ck > 2 || singular[bk]
                                {
                                    ok = false;
                                    break;
                                }
                                matched = Some((bk, ck));
                            }
                        }
                        if !ok || singular[ak] {
                            ok = false;
                            break;
                        }
                        if let Some((bk, ck)) = matched {
                            if spatial_boundary[ak] != spatial_boundary[bk]
                                || (incident[ak].len() == 1 && incident[bk].len() == 1)
                            {
                                ok = false;
                                break;
                            }
                            twins.push((ak, bk, ck));
                        }
                    }
                    let scount = spatial_edges.get(&skey).copied().unwrap_or(0);
                    if !ok
                        || twins.is_empty()
                        || (spatial_boundary[a] && scount != 1)
                        || (!spatial_boundary[a] && scount != 2)
                    {
                        continue;
                    }
                    let all_a_paired = twins.len() == group_a.len();
                    let all_b_paired = twins.len() == group_b.len();
                    if !all_a_paired && !all_b_paired {
                        continue;
                    }
                    let pin = if all_a_paired && all_b_paired {
                        let ca = twins.iter().any(|&(ak, _, _)| on_crease[ak]);
                        let cb = twins.iter().any(|&(_, bk, _)| on_crease[bk]);
                        (opts.crease_angle_deg < 179.9 && ca != cb).then_some(if ca {
                            0.0
                        } else {
                            1.0
                        })
                    } else if all_b_paired {
                        Some(0.0)
                    } else {
                        Some(1.0)
                    };
                    let mut q = [0.0; 10];
                    let mut w = 1.0_f64;
                    for &(ak, bk, _) in &twins {
                        for k in 0..10 {
                            q[k] += quad[ak][k] + quad[bk][k];
                        }
                        w = w.max(eval_edge_factor(ak, bk, (ak.min(bk), ak.max(bk))));
                    }
                    let (t, base_cost) = solve_t(&q, self.p[a], self.p[b], pin);
                    candidates.push(CollapseCand {
                        cost: base_cost * w,
                        t,
                        twins,
                    });
                }
            }
            candidates.sort_unstable_by(|a, b| {
                a.cost
                    .total_cmp(&b.cost)
                    .then(a.twins[0].0.cmp(&b.twins[0].0))
                    .then(a.twins[0].1.cmp(&b.twins[0].1))
            });
            let mut locked = vec![false; self.p.len()];
            let mut parent: Vec<_> = (0..self.p.len()).collect();
            let mut left = self.f.len();
            for cand in candidates {
                if left <= opts.target {
                    break;
                }
                let removed: usize = cand.twins.iter().map(|t| t.2).sum();
                if left <= removed
                    || cand
                        .twins
                        .iter()
                        .any(|&(ak, bk, _)| locked[ak] || locked[bk])
                {
                    continue;
                }
                let neighbors = |i: usize| {
                    incident[i]
                        .iter()
                        .flat_map(|&k| self.f[k])
                        .filter(|&v| v != i)
                        .collect::<BTreeSet<_>>()
                };
                let mut pair_nbrs = Vec::with_capacity(cand.twins.len());
                let mut link_ok = true;
                for &(ak, bk, ck) in &cand.twins {
                    let (na, nb) = (neighbors(ak), neighbors(bk));
                    if na.intersection(&nb).count() != ck {
                        link_ok = false;
                        break;
                    }
                    pair_nbrs.push((na, nb));
                }
                if !link_ok {
                    continue;
                }
                let (a0, b0, _) = cand.twins[0];
                let new = self.p[a0].lerp(self.p[b0], cand.t);
                let mut b_to_a = BTreeMap::new();
                let mut moved = BTreeSet::new();
                let mut check_faces = BTreeSet::new();
                for &(ak, bk, _) in &cand.twins {
                    b_to_a.insert(bk, ak);
                    moved.insert(ak);
                    moved.insert(bk);
                    for &fi in incident[ak].iter().chain(&incident[bk]) {
                        check_faces.insert(fi);
                    }
                }
                let mut seen = BTreeSet::new();
                let valid = check_faces.into_iter().all(|k| {
                    let f = self.f[k];
                    let collapses = cand
                        .twins
                        .iter()
                        .any(|&(ak, bk, _)| f.contains(&ak) && f.contains(&bk));
                    if collapses {
                        return true;
                    }
                    let mut ids = f.map(|i| b_to_a.get(&i).copied().unwrap_or(i));
                    ids.sort();
                    if !seen.insert(ids) {
                        return false;
                    }
                    let [x, y, z] = f.map(|i| self.p[i]);
                    let [u, v, w] = f.map(|i| if moved.contains(&i) { new } else { self.p[i] });
                    (y - x).cross(z - x).dot((v - u).cross(w - u)) > 0.
                });
                if !valid {
                    continue;
                }
                for (na, nb) in pair_nbrs {
                    for &i in na.union(&nb) {
                        locked[i] = true;
                    }
                }
                for &(ak, bk, _) in &cand.twins {
                    for &pk in &[pos_keys[ak], pos_keys[bk]] {
                        for &twin_v in &pos_groups[&pk] {
                            locked[twin_v] = true;
                        }
                    }
                }
                for (ak, bk, ck) in cand.twins {
                    parent[bk] = ak;
                    self.p[ak] = new;
                    left -= ck;
                    for k in 0..10 {
                        quad[ak][k] += quad[bk][k];
                    }
                    for attr in &mut self.attrs {
                        for k in 0..attr.width {
                            attr.values[ak][k] +=
                                (attr.values[bk][k] - attr.values[ak][k]) * cand.t;
                        }
                    }
                    if !self.skin.is_empty() {
                        self.skin[ak] = weights(&self.skin[ak], &self.skin[bk], cand.t);
                    }
                }
            }
            if self.f.len() == left {
                exhausted = true;
                continue;
            }
            for f in &mut self.f {
                *f = f.map(|i| parent[i])
            }
            self.f
                .retain(|f| f[0] != f[1] && f[0] != f[2] && f[1] != f[2]);
            crate::system::check_canceled()?;
            crate::tick()?
        }
        let mut stats = PurifyStats {
            taubin_iters: opts.smooth_iters,
            ..Default::default()
        };
        let vol_initial = crate::mesh_health::signed_volume(&self.p, &self.f);
        if opts.purify_slivers {
            stats.edge_flips += self.purify_edge_flips(crease_cos, opts.edge_flip_iters);
            let (vb, va) = self.taubin_smooth(crease_cos, opts.smooth_iters, vol_initial);
            stats.volume_before = vb;
            stats.volume_after = va;
            if opts.smooth_iters > 0 {
                let extra = self.purify_edge_flips(crease_cos, opts.post_smooth_flip_iters);
                stats.edge_flips += extra;
                if extra > 0 {
                    let locked = self.taubin_locked_mask(crease_cos);
                    stats.volume_after = self.restore_closed_volume(&locked, vol_initial);
                } else {
                    stats.volume_after = crate::mesh_health::signed_volume(&self.p, &self.f);
                }
            }
        } else {
            let (vb, va) = self.taubin_smooth(crease_cos, opts.smooth_iters, vol_initial);
            stats.volume_before = vb;
            stats.volume_after = va;
        }
        if opts.split_creases {
            self.apply_crease_normals(crease_cos);
        }
        self.compact();
        Ok(stats)
    }
    pub(crate) fn compact(&mut self) {
        let mut ids = vec![];
        let mut remap = vec![usize::MAX; self.p.len()];
        for i in self.f.iter_mut().flatten() {
            if remap[*i] == usize::MAX {
                remap[*i] = ids.len();
                ids.push(*i)
            }
            *i = remap[*i]
        }
        self.remap(&ids)
    }
    pub(crate) fn write(&self, doc: &mut J, bin: &mut Vec<u8>, prim: &mut J) -> R<()> {
        let mut attrs = obj([]);
        let mut targets = prim["targets"].clone();
        attrs["POSITION"] = crate::assemble::vector_accessor(doc, bin, &self.p, true)?;
        let generated;
        let n = if self.normals.is_empty() {
            generated = normals(&self.p, &self.f);
            &generated
        } else {
            &self.normals
        };
        attrs["NORMAL"] = crate::assemble::vector_accessor(doc, bin, n, false)?;
        for a in &self.attrs {
            if a.name == "POSITION"
                && let Some(k) = a.target
                && let J::Arr(ts) = &mut targets
            {
                let values = a
                    .values
                    .iter()
                    .map(|v| V(v[0], v[1], v[2]))
                    .collect::<Vec<_>>();
                ts[k]["POSITION"] = crate::assemble::vector_accessor(doc, bin, &values, true)?;
                continue;
            }
            let bytes: Vec<_> = a
                .values
                .iter()
                .flat_map(|row| {
                    row[..a.width]
                        .iter()
                        .flat_map(|x| (*x as f32).to_le_bytes())
                })
                .collect();
            let id = accessor(
                doc,
                bin,
                &bytes,
                ["", "SCALAR", "VEC2", "VEC3", "VEC4"][a.width],
                self.p.len(),
                5126,
            )?;
            if let Some(k) = a.target {
                if let J::Arr(v) = &mut targets {
                    v[k][&a.name[..]] = id
                }
            } else {
                attrs[&a.name[..]] = id
            }
        }
        if !self.skin.is_empty() {
            let (mut joints, mut ws) = (vec![], vec![]);
            for row in &self.skin {
                for i in 0..4 {
                    let (j, w) = row.get(i).copied().unwrap_or_default();
                    joints.extend(u16::try_from(j)?.to_le_bytes());
                    ws.extend((w as f32).to_le_bytes())
                }
            }
            attrs["JOINTS_0"] = accessor(doc, bin, &joints, "VEC4", self.p.len(), 5123)?;
            attrs["WEIGHTS_0"] = accessor(doc, bin, &ws, "VEC4", self.p.len(), 5126)?;
        }
        let ix: Vec<_> = self
            .f
            .iter()
            .flatten()
            .flat_map(|i| (*i as u32).to_le_bytes())
            .collect();
        prim["indices"] = accessor(doc, bin, &ix, "SCALAR", self.f.len() * 3, 5125)?;
        prim["attributes"] = attrs;
        prim["mode"] = num(4);
        if targets != J::Null {
            prim["targets"] = targets
        }
        Ok(())
    }
}

fn pack_uniform_uv_atlas(items: &mut [(&mut Geometry, M)]) {
    struct TriBox {
        item_idx: usize,
        ti: usize,
        rot: usize,
        w: f64,
        h: f64,
        u2: f64,
    }
    let mut boxes = Vec::<TriBox>::new();
    let mut uvs: Vec<Vec<[f64; 4]>> = Vec::with_capacity(items.len());
    for (item_idx, (g, xf)) in items.iter_mut().enumerate() {
        if g.normals.is_empty() {
            g.normals = normals(&g.p, &g.f);
        }
        let ids: Vec<usize> = g.f.iter().flatten().copied().collect();
        g.remap(&ids);
        for (ti, f) in g.f.iter_mut().enumerate() {
            *f = [3 * ti, 3 * ti + 1, 3 * ti + 2];
            let pts = f.map(|vi| xf.pt(g.p[vi]));
            let lens = [
                (pts[1] - pts[0]).len(),
                (pts[2] - pts[1]).len(),
                (pts[0] - pts[2]).len(),
            ];
            let mut rot = 0usize;
            if lens[1] > lens[rot] {
                rot = 1;
            }
            if lens[2] > lens[rot] {
                rot = 2;
            }
            let p0 = pts[rot];
            let p1 = pts[(rot + 1) % 3];
            let p2 = pts[(rot + 2) % 3];
            let l0 = (p1 - p0).len();
            let (w, h, u2) = if l0 > 1e-12 {
                let u_axis = (p1 - p0) * (1.0 / l0);
                let u2 = (p2 - p0).dot(u_axis).clamp(0.0, l0);
                let h = ((p2 - p0) - u_axis * u2).len().max(1e-7);
                (l0, h, u2)
            } else {
                (1e-6, 1e-6, 0.0)
            };
            boxes.push(TriBox {
                item_idx,
                ti,
                rot,
                w,
                h,
                u2,
            });
        }
        uvs.push(vec![[0.0; 4]; g.f.len() * 3]);
    }
    if boxes.is_empty() {
        return;
    }
    boxes.sort_by(|a, b| {
        b.h.total_cmp(&a.h)
            .then_with(|| b.w.total_cmp(&a.w))
            .then_with(|| a.item_idx.cmp(&b.item_idx))
            .then_with(|| a.ti.cmp(&b.ti))
    });
    let pad_ratio = (0.22 / (boxes.len().max(1) as f64).sqrt()).clamp(0.001, 0.004);
    let max_w = boxes.iter().map(|b| b.w).fold(0.0_f64, f64::max);
    let max_h = boxes.iter().map(|b| b.h).fold(0.0_f64, f64::max);
    let total_box_area: f64 = boxes.iter().map(|b| b.w * b.h).sum();
    let fits = |side: f64| -> Option<Vec<(f64, f64)>> {
        let pad = side * pad_ratio;
        let mut cx = pad;
        let mut cy = pad;
        let mut row_h = 0.0_f64;
        let mut out = Vec::with_capacity(boxes.len());
        for b in &boxes {
            if cx + b.w + pad > side && cx > pad {
                cy += row_h + pad;
                cx = pad;
                row_h = 0.0;
            }
            if cx + b.w + pad > side || cy + b.h + pad > side {
                return None;
            }
            out.push((cx, cy));
            cx += b.w + pad;
            row_h = row_h.max(b.h);
        }
        if cy + row_h + pad <= side {
            Some(out)
        } else {
            None
        }
    };
    let mut lo = max_w.max(max_h).max(1e-6);
    let mut hi = (total_box_area.sqrt() * 2.0 + max_w + max_h).max(lo * 2.0);
    while fits(hi).is_none() {
        hi *= 2.0;
    }
    for _ in 0..24 {
        let mid = 0.5 * (lo + hi);
        if fits(mid).is_some() {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    let placements = fits(hi).expect("atlas side fit");
    let inv_l = 1.0 / hi;
    for (b, (ox, oy)) in boxes.iter().zip(placements) {
        let corners = [
            [(ox) * inv_l, (oy) * inv_l, 0.0, 0.0],
            [(ox + b.w) * inv_l, (oy) * inv_l, 0.0, 0.0],
            [(ox + b.u2) * inv_l, (oy + b.h) * inv_l, 0.0, 0.0],
        ];
        for (k, uv) in corners.into_iter().enumerate() {
            uvs[b.item_idx][3 * b.ti + ((b.rot + k) % 3)] = uv;
        }
    }
    for ((g, _), uv) in items.iter_mut().zip(uvs) {
        g.set_uv(uv);
    }
}

// Instant Meshes does the remesh; skin weights and attributes move to the nearest source vertex.
fn instant_meshes(g: &mut Geometry, j: &J, target: usize, dst: &Path) -> R<()> {
    let path = tool_path(j)?;
    let mut objfile = crate::Output::staged(dst.with_extension("input.obj").as_path(), "obj")?;
    {
        let mut w = std::io::BufWriter::new(&mut objfile.file);
        for p in &g.p {
            writeln!(w, "v {} {} {}", p.0, p.1, p.2)?
        }
        for &[a, b, c] in &g.f {
            writeln!(w, "f {} {} {}", a + 1, b + 1, c + 1)?
        }
        w.flush()?
    }
    let remeshed = crate::Output::staged(&dst.with_extension("remesh.obj"), "obj")?;
    let mut command = Command::new(path);
    if j["tool_args"] == J::Null {
        command.args(["-r", "6", "-p", "3"]);
    } else {
        for a in j["tool_args"].items()? {
            command.arg(a.s()?);
        }
    }
    let result = crate::system::child_output(
        command
            .args(["-f", &target.to_string(), "-o"])
            .arg(&remeshed.tmp)
            .arg(&objfile.tmp)
            .stdin(Stdio::null()),
    )
    .or_else(|e| {
        if e.is::<std::io::Error>() {
            crate::fail_hint(format!("Instant Meshes launch failed: {e}"), INSTANT_HINT)
        } else {
            Err(e)
        }
    })?;
    if !result.status.success() {
        return crate::fail_hint(
            format!(
                "Instant Meshes failed: {}",
                String::from_utf8_lossy(&result.stderr)
            ),
            INSTANT_HINT,
        );
    }
    let (p, f) = read_obj(&std::fs::read_to_string(&remeshed.tmp)?)?;
    if f.is_empty() {
        return fail("Instant Meshes produced no faces");
    }
    let mut samples: Vec<_> =
        g.p.iter()
            .enumerate()
            .map(|(vertex, &p)| Sample { p, mesh: 0, vertex })
            .collect();
    tree(&mut samples, 0);
    let ids: Vec<_> = p
        .iter()
        .map(|&p| {
            let mut best = (f64::INFINITY, samples[0]);
            nearest(&samples, p, 0, &mut best);
            best.1.vertex
        })
        .collect();
    g.remap(&ids);
    g.p = p;
    g.f = f;
    g.normals.clear();
    Ok(())
}
// Triangulated OBJ positions and faces; `a/t/n` indices and polygons (fanned) are accepted.
fn read_obj(text: &str) -> R<(Vec<V>, Vec<[usize; 3]>)> {
    let (mut p, mut f) = (vec![], vec![]);
    for line in text.lines() {
        let mut t = line.split_whitespace();
        match t.next() {
            Some("v") => {
                let c = t.take(3).map(str::parse).collect::<Result<Vec<f64>, _>>()?;
                let [x, y, z] = c[..] else {
                    return fail("OBJ vertex needs 3 coordinates");
                };
                p.push(V(x, y, z))
            }
            Some("f") => {
                let ids = t
                    .map(|s| {
                        let i: i64 = s.split('/').next().unwrap_or("").parse()?;
                        let id = if i < 0 { p.len() as i64 + i } else { i - 1 };
                        if !(0..p.len() as i64).contains(&id) {
                            return fail("OBJ face index out of range");
                        }
                        Ok(id as usize)
                    })
                    .collect::<R<Vec<_>>>()?;
                for k in 1..ids.len().saturating_sub(1) {
                    f.push([ids[0], ids[k], ids[k + 1]])
                }
            }
            _ => {}
        }
    }
    Ok((p, f))
}
// Rebuild referenced core glTF data. Unknown extensions may address tables by index.
pub(crate) fn compact_buffers(doc: &mut J, bin: &[u8]) -> R<Vec<u8>> {
    fn remap(id: &mut J, old: &[J], used: &mut BTreeMap<usize, usize>, new: &mut Vec<J>) -> R<()> {
        if *id == J::Null {
            return Ok(());
        }
        let i = id.u()?;
        let entry = old.get(i).ok_or("invalid resource reference")?;
        *id = num(*used.entry(i).or_insert_with(|| {
            new.push(entry.clone());
            new.len() - 1
        }));
        Ok(())
    }
    let old = std::mem::take(&mut doc["accessors"]);
    let mut used = BTreeMap::new();
    let mut acc = vec![];
    let mut keep = |a: &mut J| remap(a, old.items()?, &mut used, &mut acc);
    if let J::Arr(ms) = &mut doc["meshes"] {
        for m in ms {
            if let J::Arr(ps) = &mut m["primitives"] {
                for p in ps {
                    if let J::Obj(attrs) = &mut p["attributes"] {
                        for a in attrs.values_mut() {
                            keep(a)?
                        }
                    }
                    if let Some(J::Arr(ts)) = p.get_mut("targets") {
                        for t in ts {
                            if let J::Obj(attrs) = t {
                                for a in attrs.values_mut() {
                                    keep(a)?
                                }
                            }
                        }
                    }
                    if p["indices"] != J::Null {
                        keep(&mut p["indices"])?
                    }
                }
            }
        }
    }
    if let Some(J::Arr(ss)) = doc.get_mut("skins") {
        for skin in ss {
            if skin["inverseBindMatrices"] != J::Null {
                keep(&mut skin["inverseBindMatrices"])?
            }
        }
    }
    if let Some(J::Arr(animations)) = doc.get_mut("animations") {
        for a in animations {
            if let J::Arr(ss) = &mut a["samplers"] {
                for s in ss {
                    keep(&mut s["input"])?;
                    keep(&mut s["output"])?
                }
            }
        }
    }
    let old = std::mem::take(&mut doc["bufferViews"]);
    let mut used = BTreeMap::new();
    let mut views = vec![];
    let mut view = |v: &mut J| remap(v, old.items()?, &mut used, &mut views);
    for a in &mut acc {
        view(&mut a["bufferView"])?
    }
    if let Some(J::Arr(images)) = doc.get_mut("images") {
        for image in images {
            if image["bufferView"] != J::Null {
                view(&mut image["bufferView"])?
            }
        }
    }
    let mut bytes = vec![];
    for v in &mut views {
        let start = v["byteOffset"].opt_u(0)?;
        let len = v["byteLength"].u()?;
        let off = crate::buffers::append(
            &mut bytes,
            bin.get(start..start + len).ok_or("invalid retained view")?,
        )?;
        v["byteOffset"] = num(off)
    }
    doc["accessors"] = J::Arr(acc);
    doc["bufferViews"] = J::Arr(views);
    Ok(bytes)
}
const INSTANT_HINT: &str = "Set tool_path or FORMFRAME_INSTANT_MESHES to a compatible Instant Meshes executable and verify tool_args.";

pub fn tool_path(j: &J) -> R<PathBuf> {
    let path = if let Ok(p) = j["tool_path"].s() {
        PathBuf::from(p)
    } else if let Some(p) = std::env::var_os("FORMFRAME_INSTANT_MESHES") {
        PathBuf::from(p)
    } else {
        // `<root>/bin/formframe` installs and `<root>/target/<profile>/formframe` builds share `<root>/tools`
        let exe = std::env::current_exe()?;
        let base = exe
            .parent()
            .and_then(Path::parent)
            .ok_or("missing FormFrame installation directory")?;
        let root = if base.ends_with("target") {
            base.parent().unwrap_or(base)
        } else {
            base
        };
        root.join("tools/instant_meshes")
            .join(format!("Instant Meshes{}", std::env::consts::EXE_SUFFIX))
    };
    if !path.is_file() {
        return crate::fail_hint(
            format!(
                "install Instant Meshes at {} or set tool_path",
                path.display()
            ),
            INSTANT_HINT,
        );
    }
    Ok(path)
}

#[test]
fn missing_explicit_tool_never_falls_back() {
    let job = crate::json::obj([("tool_path", crate::json::st(""))]);
    let err = tool_path(&job).unwrap_err();
    assert!(
        err.downcast_ref::<crate::HintError>()
            .unwrap()
            .hint
            .contains("FORMFRAME_INSTANT_MESHES")
    );
}

fn mesh_bone_axes(m: &Model, mesh: &Mesh, ws: &[crate::math::M]) -> BTreeMap<usize, V> {
    let mut children = vec![Vec::<usize>::new(); m.names.len()];
    for (idx, p) in m.parent.iter().enumerate() {
        if let Some(parent) = p {
            children[*parent].push(idx);
        }
    }
    let skin_nodes: BTreeSet<usize> = mesh.binds.iter().map(|&(j, _)| j).collect();
    let xf = ws[mesh.node];
    let [cx, cy, cz] = xf.0;
    let inv_valid = cx.dot(cy.cross(cz)).abs() > 1e-12;
    let mut axes = BTreeMap::new();
    for (bind_idx, &(joint, _)) in mesh.binds.iter().enumerate() {
        let mut dir_world = V::default();
        let skin_kids: Vec<usize> = children[joint]
            .iter()
            .copied()
            .filter(|c| skin_nodes.contains(c))
            .collect();
        let used_kids = if skin_kids.is_empty() {
            &children[joint][..]
        } else {
            &skin_kids[..]
        };
        for &c in used_kids {
            dir_world = dir_world + (ws[c].1 - ws[joint].1);
        }
        if dir_world.len() <= 1e-8
            && let Some(p) = m.parent[joint]
        {
            dir_world = ws[joint].1 - ws[p].1;
        }
        if dir_world.len() <= 1e-8 {
            continue;
        }
        let local = if inv_valid {
            xf.inv_dir(dir_world)
        } else {
            dir_world
        };
        if local.len() > 1e-8 {
            axes.insert(bind_idx, local.unit());
        }
    }
    axes
}

pub fn execute(m: &Model, j: &J) -> R<J> {
    let started = std::time::Instant::now();
    let mode = j["mode"].s().unwrap_or("skin_aware");
    let ratio = j["ratio"].opt_f(0.5)?;
    let protect = j["joint_protect"].opt_f(4.)?;
    let iters = j["smooth_iters"].opt_u(1)?;
    let align_joint_loops = j["align_joint_loops"].opt_f(0.)?;
    let split_creases = j["crease_angle_deg"] != J::Null;
    let crease_angle_deg = j["crease_angle_deg"].opt_f(45.)?;
    let purify_slivers = j["purify_slivers"] != J::Bool(false);
    let edge_flip_iters = j["edge_flip_iters"].opt_u(4)?;
    let post_smooth_flip_iters = j["post_smooth_flip_iters"].opt_u(edge_flip_iters.min(2))?;
    let skin = j["preserve_skin"] != J::Bool(false);
    let unwrap = j["unwrap_uv"] == J::Bool(true);
    // the schema bounds every option (mode enum, ratio > 0, ...); what is left is what a mode ignores
    let ignored: &[&str] = match mode {
        "skin_aware" => &["tool_path", "tool_args", "voxel_size"],
        _ => &[
            "voxel_size",
            "joint_protect",
            "align_joint_loops",
            "crease_angle_deg",
            "purify_slivers",
            "edge_flip_iters",
            "post_smooth_flip_iters",
            "smooth_iters",
        ],
    };
    for &field in ignored {
        if j[field] != J::Null {
            crate::system::adjusted(field, j[field].clone(), J::Null, "not_used_by_mode");
        }
    }
    let before: usize = m.meshes.iter().map(|s| s.triangles.len()).sum();
    if before == 0 {
        return fail("retopo needs triangles");
    }
    let goal = j["target_faces"].opt_u(((before as f64 * ratio).round() as usize).max(1))?;
    let health_before = crate::mesh_health::analyze_model(m);
    let ws = m.world(&m.rest);
    let dst = Path::new(j["output"].s()?);
    let mut doc = m.doc.clone();
    let mut bin = m.bin.clone();
    let (mut after, mut va, mut vb) = (0, 0, 0);
    let mut total_flips = 0usize;
    let mut taubin_iters = 0usize;
    // triangles left above each part's share of the goal: collapses that would break the mesh
    let mut over = 0usize;
    let mut vol_before_sum = 0.0;
    let mut vol_after_sum = 0.0;
    let mut group = BTreeMap::<usize, Vec<&Mesh>>::new();
    for mesh in &m.meshes {
        group.entry(mesh.node).or_default().push(mesh)
    }
    let mut uses = vec![0; m.doc["meshes"].items()?.len()];
    for n in m.doc["nodes"].items()? {
        if let Ok(mid) = n["mesh"].u() {
            *uses.get_mut(mid).ok_or("invalid mesh reference")? += 1
        }
    }
    struct NodeEntry {
        node: usize,
        mid: usize,
        data: J,
        prims: Vec<(usize, Geometry)>,
    }
    let mut entries = Vec::<NodeEntry>::with_capacity(group.len());
    for (node, meshes) in group {
        let mid = m.doc["nodes"].items()?[node]["mesh"].u()?;
        let data = m.doc["meshes"].items()?[mid].clone();
        let ps = data["primitives"].list()?;
        let mut prims = Vec::with_capacity(meshes.len());
        for (pi, (mesh, prim)) in meshes.iter().zip(ps).enumerate() {
            let mut g = Geometry::read(m, mesh, prim, skin)?;
            let target = ((goal as f64 * g.f.len() as f64 / before as f64).round() as usize).max(1);
            vb += g.p.len();
            if mode == "skin_aware" {
                // UV seams duplicate corners. Keep authored shading when only the atlas changes.
                if unwrap
                    && target >= g.f.len()
                    && iters == 0
                    && !split_creases
                    && (!purify_slivers || edge_flip_iters == 0)
                    && prim["attributes"]["NORMAL"] != J::Null
                {
                    g.normals.clone_from(&mesh.normals);
                }
                let opts = SimplifyOpts {
                    target,
                    protect,
                    smooth_iters: iters,
                    align_joint_loops,
                    crease_angle_deg,
                    split_creases,
                    purify_slivers,
                    edge_flip_iters,
                    post_smooth_flip_iters,
                    bone_axes: if align_joint_loops > 0.0 {
                        mesh_bone_axes(m, mesh, &ws)
                    } else {
                        BTreeMap::new()
                    },
                };
                let st = g.simplify(&opts)?;
                over += g.f.len().saturating_sub(target);
                total_flips += st.edge_flips;
                taubin_iters = taubin_iters.max(st.taubin_iters);
                vol_before_sum += st.volume_before;
                vol_after_sum += st.volume_after;
            } else {
                instant_meshes(&mut g, j, target, dst)?
            }
            if g.f.is_empty() {
                return fail("empty retopology result");
            }
            prims.push((pi, g));
        }
        entries.push(NodeEntry {
            node,
            mid,
            data,
            prims,
        });
    }
    if unwrap {
        let mut pack_items: Vec<(&mut Geometry, M)> = entries
            .iter_mut()
            .flat_map(|e| {
                let xf = ws[e.node];
                e.prims.iter_mut().map(move |(_, g)| (g, xf))
            })
            .collect();
        pack_uniform_uv_atlas(&mut pack_items);
    }
    for mut entry in entries {
        if let J::Arr(ps) = &mut entry.data["primitives"] {
            for (pi, g) in entry.prims {
                va += g.p.len();
                after += g.f.len();
                g.write(&mut doc, &mut bin, &mut ps[pi])?;
            }
        }
        uses[entry.mid] -= 1;
        let id = if uses[entry.mid] == 0 {
            let J::Arr(ms) = &mut doc["meshes"] else {
                return fail("missing meshes");
            };
            ms[entry.mid] = entry.data;
            entry.mid
        } else {
            doc["meshes"].push(entry.data)?
        };
        if let J::Arr(ns) = &mut doc["nodes"] {
            ns[entry.node]["mesh"] = num(id);
            if !skin && let J::Obj(n) = &mut ns[entry.node] {
                n.remove("skin");
            }
        }
    }
    if doc["extensionsUsed"]
        .list()?
        .iter()
        .all(|e| e.s().ok() == Some("KHR_mesh_quantization"))
    {
        bin = compact_buffers(&mut doc, &bin)?;
    }
    let out = crate::model::write_glb(doc, &bin, &[], dst)?;
    let reloaded = Model::load(&out.tmp)?;
    let health_after = crate::mesh_health::analyze_model(&reloaded);
    out.finish()?;
    let vol_drift_pct = if vol_before_sum.abs() > 1e-9 {
        ((100.0 * (vol_after_sum - vol_before_sum).abs() / vol_before_sum.abs()) * 10_000.0).round()
            / 10_000.0
    } else if health_before.signed_volume.abs() > 1e-9 {
        ((100.0 * (health_after.signed_volume - health_before.signed_volume).abs()
            / health_before.signed_volume.abs())
            * 10_000.0)
            .round()
            / 10_000.0
    } else {
        0.0
    };
    let mut result = obj([
        ("faces_before", num(before)),
        ("faces_after", num(after)),
        ("verts_before", num(vb)),
        ("verts_after", num(va)),
        (
            "reduction_pct",
            J::Num(100. * (1. - after as f64 / before as f64)),
        ),
        ("mode", st(mode)),
        (
            "skin_preserved",
            J::Bool(skin && m.meshes.iter().any(|m| !m.binds.is_empty())),
        ),
        ("uv_generated", J::Bool(unwrap)),
        (
            "purify_stats",
            obj([
                ("edge_flips", num(total_flips)),
                ("taubin_iters", num(taubin_iters)),
                ("volume_drift_pct", J::Num(vol_drift_pct)),
            ]),
        ),
        ("mesh_health_before", health_before.to_json()),
        ("mesh_health", health_after.to_json()),
        ("target_faces", num(goal)),
    ]);
    // external remeshers aim at a face count rather than hit it, so only the built-in collapse is judged
    if mode == "skin_aware" {
        let reach = crate::dynamics::Convergence {
            error: over as f64,
            tolerance: 0.,
        };
        result["target_reached"] = J::Bool(reach.converged());
        if let Some(w) = reach.warning(
            "retopo",
            "triangles",
            "every edge left would flip or pinch a face, or sits on an open border, UV seam or non-manifold spot; raise target_faces or ratio, or close holes and weld seams first",
        ) {
            result["warnings"] = arr([st(&w)]);
        }
    }
    // simplification work follows the input faces; no job field scales it by a fixed ratio
    let cost = crate::cost::entry(
        &[("faces_before", num(before)), ("target_faces", num(goal))],
        before as f64,
        "faces",
        &[],
        Some(started.elapsed().as_secs_f64()),
    );
    crate::cost::attach(&mut result, vec![("retopo", cost)]);
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_obj_fans_polygons_and_rejects_bad_indices() {
        let (p, f) = read_obj(
            "# im\nv 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvn 0 0 1\nf 1//1 2//1 3//1 -1//1\n",
        )
        .unwrap();
        assert_eq!(p.len(), 4);
        assert_eq!(f, vec![[0, 1, 2], [0, 2, 3]]);
        assert!(read_obj("v 0 0 0\nf 1 2 3\n").is_err());
        assert!(read_obj("v 0 0\n").is_err());
    }

    #[test]
    fn apply_crease_normals_splits_manifold_and_non_manifold_creases() {
        // Two coplanar +Z triangles (f0, f1) sharing smooth edge (0,2) and a third 90-deg +Y
        // fin triangle (f2) also attached to edge (0,1) creating a 3-face non-manifold edge (0,1):
        //   f0: (0, 1, 2) normal +Z
        //   f1: (0, 2, 3) normal +Z
        //   f2: (0, 1, 4) normal +Y (orthogonal to +Z)
        let mut g = Geometry {
            p: vec![
                V(0.0, 0.0, 0.0),
                V(1.0, 0.0, 0.0),
                V(1.0, 1.0, 0.0),
                V(0.0, 1.0, 0.0),
                V(0.0, 0.0, -1.0),
            ],
            f: vec![[0, 1, 2], [0, 2, 3], [0, 1, 4]],
            attrs: vec![],
            skin: vec![
                vec![(0, 0.75), (1, 0.25)],
                vec![(0, 0.25), (1, 0.75)],
                vec![(1, 1.0)],
                vec![(0, 1.0)],
                vec![(0, 0.5), (1, 0.5)],
            ],
            normals: vec![],
        };
        g.apply_crease_normals(45.0_f64.to_radians().cos());

        // Vertices 0 and 1 each see two normal clusters (+Z from f0/f1 vs +Y from f2) -> 2 splits -> 7 verts
        assert_eq!(g.p.len(), 7);
        assert_eq!(g.normals.len(), 7);
        assert_eq!(g.skin.len(), 7);
        // f0 and f1 stay connected across smooth edge (0,2) and share vertex 0 with +Z normal
        assert_eq!(g.f[0][0], 0);
        assert_eq!(g.f[1][0], 0);
        assert_ne!(g.f[2][0], 0);
        assert_ne!(g.f[2][1], 1);
        assert!((g.normals[0].2 - 1.0).abs() < 1e-9);
        assert!((g.normals[g.f[2][0]].1 - 1.0).abs() < 1e-9);
        assert_eq!(g.skin[g.f[2][0]], vec![(0, 0.75), (1, 0.25)]);
        assert_eq!(g.skin[g.f[2][1]], vec![(0, 0.25), (1, 0.75)]);
    }
}
