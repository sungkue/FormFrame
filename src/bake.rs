use crate::{
    R, fail,
    image::{Image, Png},
    json::*,
    material::{Materials, display},
    math::V,
    model::Model,
};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
pub fn maps(j: &J) -> R<Vec<&str>> {
    let maps = if j["maps"] == J::Null {
        vec!["base_color", "normal", "ao"]
    } else {
        j["maps"].items()?.iter().map(J::s).collect::<R<_>>()?
    };
    if maps.is_empty()
        || maps.iter().enumerate().any(|(i, s)| {
            !matches!(*s, "base_color" | "normal" | "ao" | "curvature" | "cavity")
                || maps[..i].contains(s)
        })
    {
        return fail("invalid or duplicate bake maps");
    }
    Ok(maps)
}
pub fn exported_maps(j: &J) -> R<Vec<&'static str>> {
    let req = maps(j)?;
    let mut out: Vec<&'static str> = req
        .into_iter()
        .map(|s| match s {
            "base_color" => "base_color",
            "normal" => "normal",
            "ao" => "ao",
            "curvature" => "curvature",
            _ => "cavity",
        })
        .collect();
    if j["edge_wear"] != J::Null {
        if !out.contains(&"base_color") {
            out.push("base_color");
        }
        out.push("metallic_roughness");
    }
    Ok(out)
}
#[derive(Clone, Copy)]
struct EdgeWear {
    strength: f64,
    roughness_delta: f64,
    metallic_delta: f64,
    highlight_tint: [f64; 3],
    cavity_occlusion: f64,
}
impl EdgeWear {
    fn parse(j: &J) -> R<Option<Self>> {
        if j["edge_wear"] == J::Null {
            return Ok(None);
        }
        let ew = &j["edge_wear"];
        let strength = ew["strength"].opt_f(0.65)?;
        let roughness_delta = ew["roughness_delta"].opt_f(-0.18)?;
        let metallic_delta = ew["metallic_delta"].opt_f(0.15)?;
        let cavity_occlusion = ew["cavity_occlusion"].opt_f(0.45)?;
        let highlight_tint = if ew["highlight_tint"] == J::Null {
            [0.92, 0.94, 0.98]
        } else {
            ew["highlight_tint"].numbers::<3>()?
        };
        Ok(Some(Self {
            strength,
            roughness_delta,
            metallic_delta,
            highlight_tint,
            cavity_occlusion,
        }))
    }
}
/// The `composite` request object: constants of the cavity map and the edge-wear compositing.
#[derive(Clone, Copy)]
struct Composite {
    convex_start: f64,
    convex_span: f64,
    highlight_mix: f64,
    crevice_roughness: f64,
    cavity_concave: f64,
}
impl Composite {
    fn parse(j: &J) -> R<Self> {
        let c = &j["composite"];
        Ok(Self {
            convex_start: c["convex_start"].opt_f(0.52)?,
            convex_span: c["convex_span"].opt_f(0.48)?,
            highlight_mix: c["highlight_mix"].opt_f(0.55)?,
            crevice_roughness: c["crevice_roughness"].opt_f(0.15)?,
            cavity_concave: c["cavity_concave"].opt_f(0.65)?,
        })
    }
}
fn srgb_u8_to_linear(v: u8) -> f64 {
    let x = v as f64 / 255.0;
    if x <= 0.04045 {
        x / 12.92
    } else {
        ((x + 0.055) / 1.055).powf(2.4)
    }
}
pub fn png_path(dst: &Path, map: &str) -> PathBuf {
    dst.with_file_name(format!(
        "{}_{map}.png",
        dst.file_stem().unwrap_or_default().to_string_lossy()
    ))
}
struct Triangle {
    mesh: usize,
    idx: [usize; 3],
    p: [V; 3],
    bend: Bend,
}
/// Signed wear strength of the edges of one high-mesh triangle, in `[-1, 1]` (`+` convex, `-` concave).
#[derive(Clone, Copy, Default)]
struct Bend {
    /// Edge `(k, k + 1)`.
    edge: [f64; 3],
    /// Strongest edge through corner `k`, so edges owned by neighbour triangles reach in too.
    corner: [f64; 3],
}
impl Bend {
    /// Curvature at barycentric `(u, v)` of `p`: an edge fades out over `radius` from its line,
    /// so wear stays on the edge instead of spreading over the whole face.
    fn at(&self, p: [V; 3], u: f64, v: f64, radius: f64) -> f64 {
        let w = [1. - u - v, u, v];
        let q = mix(p, u, v);
        let area2 = (p[1] - p[0]).cross(p[2] - p[0]).len();
        let fade = |d: f64| {
            let t = (d / radius).clamp(0., 1.);
            (1. - t) * (1. - t) * (1. + 2. * t)
        };
        let mut c = 0f64;
        for k in 0..3 {
            let len = (p[(k + 1) % 3] - p[k]).len().max(1e-15);
            let edge = self.edge[k] * fade(area2 * w[(k + 2) % 3].max(0.) / len);
            let corner = self.corner[k] * fade((q - p[k]).len());
            for x in [edge, corner] {
                if x.abs() > c.abs() {
                    c = x
                }
            }
        }
        c
    }
}
/// Wear strength of every triangle edge of one mesh; vertices closer than `cell` are one point.
/// Only hard creases wear: edges whose two faces split the shading normal by 20 degrees or more,
/// full from 45. Smooth-shaded geometry (round shapes, soft bevels) and the faceting of spheres
/// stay unworn, and the shading normals keep CSG slivers from posing as creases.
fn bends(pos: &[V], nrm: &[V], tris: &[[usize; 3]], cell: f64) -> Vec<Bend> {
    let mut weld = std::collections::BTreeMap::new();
    let wid: Vec<usize> = pos
        .iter()
        .map(|p| {
            let next = weld.len();
            *weld
                .entry(p.a().map(|x| (x / cell).round() as i64))
                .or_insert(next)
        })
        .collect();
    let mut edges = std::collections::BTreeMap::<(usize, usize), Vec<(usize, usize)>>::new();
    for (t, tri) in tris.iter().enumerate() {
        for k in 0..3 {
            let (a, b) = (wid[tri[k]], wid[tri[(k + 1) % 3]]);
            if a != b {
                edges.entry((a.min(b), a.max(b))).or_default().push((t, k));
            }
        }
    }
    let mut out = vec![Bend::default(); tris.len()];
    let mut corner = vec![0f64; weld.len()];
    for faces in edges.values() {
        let &[(t0, k0), (t1, k1)] = faces.as_slice() else {
            continue;
        };
        let ends = |t: usize, k: usize| [tris[t][k], tris[t][(k + 1) % 3]];
        let (e0, mut e1) = (ends(t0, k0), ends(t1, k1));
        if wid[e1[0]] != wid[e0[0]] {
            e1.swap(0, 1)
        }
        let side = |e: [usize; 2]| (nrm[e[0]] + nrm[e[1]]).unit();
        let n0 = side(e0);
        let crease = n0.dot(side(e1)).clamp(-1., 1.).acos().to_degrees();
        let s = ((crease - 20.) / 25.).clamp(0., 1.);
        let mid = (pos[e0[0]] + pos[e0[1]]) * 0.5;
        let s = if n0.dot(pos[tris[t1][(k1 + 2) % 3]] - mid) <= 0. {
            s
        } else {
            -s
        };
        out[t0].edge[k0] = s;
        out[t1].edge[k1] = s;
        for w in [wid[e0[0]], wid[e0[1]]] {
            if s.abs() > corner[w].abs() {
                corner[w] = s
            }
        }
    }
    for (b, tri) in out.iter_mut().zip(tris) {
        b.corner = tri.map(|i| corner[wid[i]]);
    }
    out
}
struct Node {
    lo: [f64; 3],
    hi: [f64; 3],
    start: usize,
    end: usize,
    children: Option<[usize; 2]>,
}
struct Bvh {
    faces: Vec<Triangle>,
    nodes: Vec<Node>,
}
struct Hit {
    distance: f64,
    face: usize,
    u: f64,
    v: f64,
}
impl Bvh {
    fn build(&mut self, start: usize, end: usize) -> usize {
        let id = self.nodes.len();
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        for t in &self.faces[start..end] {
            for v in t.p {
                for (k, x) in v.a().into_iter().enumerate() {
                    lo[k] = lo[k].min(x);
                    hi[k] = hi[k].max(x)
                }
            }
        }
        self.nodes.push(Node {
            lo,
            hi,
            start,
            end,
            children: None,
        });
        if end - start > 8 {
            let axis = (0..3)
                .max_by(|&a, &b| (hi[a] - lo[a]).total_cmp(&(hi[b] - lo[b])))
                .unwrap();
            let mid = (end - start) / 2;
            self.faces[start..end].select_nth_unstable_by(mid, |a, b| {
                let center = |t: &Triangle| (t.p[0] + t.p[1] + t.p[2]).a()[axis];
                center(a).total_cmp(&center(b))
            });
            let l = self.build(start, start + mid);
            let r = self.build(start + mid, end);
            self.nodes[id].children = Some([l, r]);
        }
        id
    }
    fn query(&self, id: usize, p: V, ray: Option<V>, hit: &mut Hit, any: bool) -> bool {
        let node = &self.nodes[id];
        let mut near = 0_f64;
        let mut far = hit.distance;
        if let Some(d) = ray {
            for k in 0..3 {
                let (o, v) = (p.a()[k], d.a()[k]);
                if v.abs() < 1e-15 {
                    if o < node.lo[k] || o > node.hi[k] {
                        return false;
                    }
                } else {
                    let (a, b) = ((node.lo[k] - o) / v, (node.hi[k] - o) / v);
                    near = near.max(a.min(b));
                    far = far.min(a.max(b));
                    if near > far {
                        return false;
                    }
                }
            }
        } else {
            let dist: f64 = (0..3)
                .map(|k| {
                    (node.lo[k] - p.a()[k])
                        .max(p.a()[k] - node.hi[k])
                        .max(0.)
                        .powi(2)
                })
                .sum();
            if dist > far * far {
                return false;
            }
        }
        if let Some([l, r]) = node.children {
            let left = self.query(l, p, ray, hit, any);
            return (any && left) || self.query(r, p, ray, hit, any) || left;
        }
        let mut found = false;
        for (i, face) in self
            .faces
            .iter()
            .enumerate()
            .take(node.end)
            .skip(node.start)
        {
            let t = face.p;
            let [a, b, c] = t;
            let e = b - a;
            let f = c - a;
            let (distance, u, v) = if let Some(d) = ray {
                let h = d.cross(f);
                let det = e.dot(h);
                if det.abs() < 1e-14 {
                    continue;
                }
                let s = p - a;
                let q = s.cross(e);
                let (u, v, dist) = (s.dot(h) / det, d.dot(q) / det, f.dot(q) / det);
                if u < -1e-9
                    || v < -1e-9
                    || u + v > 1. + 1e-9
                    || dist < -1e-10
                    || dist > hit.distance
                {
                    continue;
                }
                (dist.max(0.), u, v)
            } else {
                let offset = crate::surface::closest_offset(p, t);
                let dist = offset.len();
                if dist > hit.distance {
                    continue;
                }
                let n = e.cross(f);
                let den = n.dot(n);
                if den < 1e-25 {
                    continue;
                }
                let s = p + offset - a;
                (dist, s.cross(f).dot(n) / den, e.cross(s).dot(n) / den)
            };
            *hit = Hit {
                distance,
                face: i,
                u,
                v,
            };
            found = true;
            if any {
                return true;
            }
        }
        found
    }
}
fn mix(p: [V; 3], u: f64, v: f64) -> V {
    p[0] + (p[1] - p[0]) * u + (p[2] - p[0]) * v
}
fn basis(n: V, t: V, b: V) -> (V, V) {
    let t = (t - n * n.dot(t)).unit();
    let t = if t.len() < 0.5 { n.perp() } else { t };
    let bit = n.cross(t);
    (t, if bit.dot(b) < 0. { -bit } else { bit })
}
/// Maps the bake computes: the exported ones plus the curvature and cavity edge wear reads.
fn computed_maps(emitted: &[&'static str], edge_wear: bool) -> Vec<&'static str> {
    let mut work_maps = emitted.to_vec();
    if edge_wear {
        if !work_maps.contains(&"curvature") {
            work_maps.push("curvature");
        }
        if !work_maps.contains(&"cavity") {
            work_maps.push("cavity");
        }
    }
    work_maps
}
/// `(size, ao_samples, pad_px)`. The rasters of the `maps` computed maps (3 B per texel each) and
/// the coverage mask (1 B per texel) must fit the working-memory budget (`--mem-mb`).
fn raster(j: &J, maps: usize) -> R<(usize, usize, usize)> {
    let size = j["size"].opt_u(512)?;
    let samples = j["ao_samples"].opt_u(12)?;
    let pad = j["pad_px"].opt_u(4)?;
    let texel_bytes = 1 + 3 * maps;
    let need = (size as f64).powi(2) * texel_bytes as f64;
    let budget = crate::system::mem_budget_bytes() as f64;
    if need > budget {
        let mb = |b: f64| b / (1 << 20) as f64;
        return fail(&format!(
            "bake-maps.size: got {size}, {size}x{size} texels x {texel_bytes} B ({maps} maps + mask) = {:.0} MB, over the {:.0} MB working-memory budget; lower size or raise --mem-mb",
            mb(need),
            mb(budget)
        ));
    }
    Ok((size, samples, pad))
}
const CAVITY_RAYS: usize = 16;
/// Rays per texel: the two cage projections, then the AO and cavity hemispheres.
fn cost(size: usize, samples: usize, work_maps: &[&str], sim_s: Option<f64>) -> J {
    let ao = if work_maps.contains(&"ao") {
        samples
    } else {
        0
    };
    let cavity = if work_maps.contains(&"cavity") {
        CAVITY_RAYS
    } else {
        0
    };
    let rays = 2 + ao + cavity;
    let mut halve = vec![("size", 0.25)];
    if ao > 0 {
        halve.push(("ao_samples", (rays as f64 - ao as f64 / 2.) / rays as f64));
    }
    crate::cost::entry(
        &[("texels", num(size * size)), ("rays_per_texel", num(rays))],
        (size * size * rays) as f64,
        "ray_casts",
        &halve,
        sim_s,
    )
}
/// Pre-run check (sync, async, batch step, dry run): the size's rasters fit the memory budget.
pub(crate) fn pre_run(j: &J) -> R<()> {
    let maps = computed_maps(&exported_maps(j)?, j["edge_wear"] != J::Null);
    raster(j, maps.len()).map(|_| ())
}
/// Dry-run cost: every bake input is a job field.
pub(crate) fn estimate_cost(j: &J) -> Option<J> {
    let maps = computed_maps(&exported_maps(j).ok()?, j["edge_wear"] != J::Null);
    let (size, samples, _) = raster(j, maps.len()).ok()?;
    Some(cost(size, samples, &maps, None))
}
pub fn execute(j: &J, load: impl Fn(&Path) -> R<Arc<Model>>) -> R<J> {
    let started = std::time::Instant::now();
    let edge_wear = EdgeWear::parse(j)?;
    let composite = Composite::parse(j)?;
    let emitted = exported_maps(j)?;
    let work_maps = computed_maps(&emitted, edge_wear.is_some());
    let need_curv = work_maps.contains(&"curvature");
    let need_cav = work_maps.contains(&"cavity");

    let (size, samples, pad) = raster(j, work_maps.len())?;
    let high = load(Path::new(j["high"].s()?))?;
    let low = load(Path::new(j["low"].s()?))?;
    let raster_bytes = size * size * (1 + 3 * work_maps.len());
    let model_bytes = high.footprint()
        + if Arc::ptr_eq(&high, &low) {
            0
        } else {
            low.footprint()
        };
    let texture_budget =
        crate::system::mem_budget_bytes().saturating_sub(raster_bytes.saturating_add(model_bytes));
    let mat = Materials::load_budget(&high, &obj([("quality", st("balanced"))]), texture_budget)?;
    let lw = low.world(&low.rest);
    let positions: Vec<_> = low.meshes.iter().map(|m| m.skin(&lw)).collect();
    let (lo, hi) = crate::model::bounds(&positions)?;
    let diagonal = (hi - lo).len();
    let cage = j["cage_distance"].opt_f(diagonal * 0.05)?;
    if cage < 0. {
        return fail("negative cage distance");
    }
    let bias = (diagonal * 1e-6).max(1e-8);
    // Edge-wear band half-width: about 4 mm on a 2 m figure.
    let wear_radius = diagonal * 0.002;
    let hw = high.world(&high.rest);
    let mut bvh = Bvh {
        nodes: vec![],
        faces: vec![],
    };
    let mut normals = vec![];
    for (id, m) in high.meshes.iter().enumerate() {
        let pos = m.skin(&hw);
        let ns = m.skin_normals(&hw);
        let bend = if need_curv || need_cav {
            bends(&pos, &ns, &m.triangles, bias)
        } else {
            vec![Bend::default(); m.triangles.len()]
        };
        bvh.faces
            .extend(m.triangles.iter().zip(bend).map(|(&idx, bend)| Triangle {
                mesh: id,
                idx,
                p: idx.map(|i| pos[i]),
                bend,
            }));
        normals.push(ns);
    }
    if bvh.faces.is_empty() {
        return fail("empty high mesh");
    }
    bvh.build(0, bvh.faces.len());
    let cavity_range = (diagonal * 0.025).max(bias * 12.0);
    let fresh = |distance| Hit {
        distance,
        face: usize::MAX,
        u: 0.,
        v: 0.,
    };
    let mut images: Vec<_> = work_maps
        .iter()
        .map(|&s| Image {
            w: size,
            h: size,
            rgb: match s {
                "normal" => [128, 128, 255],
                "ao" | "cavity" => [255; 3],
                "curvature" => [128; 3],
                "metallic_roughness" => [255, 128, 0],
                _ => [0; 3],
            }
            .repeat(size * size),
        })
        .collect();
    // Per texel, the wear (|curvature| in 1/255) of the surface point it shows; None while unpainted.
    // Overlapping UVs (CSG unions, re-meshed grooves, instances) share a texel among several points;
    // the least worn one keeps it, so crease wear never lands on a face that happens to share it.
    let mut painted: Vec<Option<u8>> = vec![None; size * size];
    let hemi_dirs = |count: usize| -> Vec<V> {
        (0..count)
            .map(|k| {
                let r = ((k as f64 + 0.5) / count as f64).sqrt();
                let (s, c) = (k as f64 * 2.39996322972865).sin_cos();
                V(r * c, r * s, (1. - r * r).sqrt())
            })
            .collect()
    };
    let hemisphere = hemi_dirs(samples);
    let cav_hemisphere = hemi_dirs(CAVITY_RAYS);
    for (m, p) in low.meshes.iter().zip(&positions) {
        let ns = m.skin_normals(&lw);
        let uv = low.uv(
            m.uv.iter()
                .find(|x| x.0 == 0)
                .ok_or("low mesh needs TEXCOORD_0")?
                .1,
            m.verts.len(),
        )?;
        let paint_band =
            |first: usize, painted: &mut [Option<u8>], mut images: Vec<&mut [u8]>| -> R<()> {
                let last = first + painted.len() / size;
                for &tri in &m.triangles {
                    let [a, b, c] = tri.map(|i| uv[i]);
                    let [u, v] = [b[0] - a[0], b[1] - a[1]];
                    let [s, t] = [c[0] - a[0], c[1] - a[1]];
                    let det = u * t - v * s;
                    if det.abs() < 1e-14 {
                        continue;
                    }
                    let xyz = tri.map(|i| p[i]);
                    let (e, f) = (xyz[1] - xyz[0], xyz[2] - xyz[0]);
                    let lt = (e * t - f * v) * (1. / det);
                    let lb = (f * u - e * s) * (1. / det);
                    let range = |k: usize| {
                        let lo = a[k].min(b[k]).min(c[k]);
                        let hi = a[k].max(b[k]).max(c[k]);
                        ((lo * size as f64 - 0.5).ceil().clamp(0., size as f64) as usize)
                            ..((hi * size as f64 + 0.5).floor().clamp(0., size as f64) as usize)
                    };
                    let yr = range(1);
                    for y in yr.start.max(first)..yr.end.min(last) {
                        crate::system::check_canceled()?;
                        for x in range(0) {
                            let pixel = (y - first) * size + x;
                            if painted[pixel] == Some(0) {
                                continue;
                            }
                            let dx = (x as f64 + 0.5) / size as f64 - a[0];
                            let dy = (y as f64 + 0.5) / size as f64 - a[1];
                            let (u, v) = ((dx * t - dy * s) / det, (dy * u - dx * v) / det);
                            if u < -1e-10 || v < -1e-10 || u + v > 1. + 1e-10 {
                                continue;
                            }
                            let pos = mix(xyz, u, v);
                            let n = mix(tri.map(|i| ns[i]), u, v).unit();
                            let mut hit = fresh(cage);
                            bvh.query(0, pos, Some(n), &mut hit, false);
                            bvh.query(0, pos, Some(-n), &mut hit, false);
                            if hit.face == usize::MAX && !bvh.query(0, pos, None, &mut hit, false) {
                                continue;
                            }
                            let h = &bvh.faces[hit.face];
                            let signed_curv = h.bend.at(h.p, hit.u, hit.v, wear_radius);
                            let wear = (signed_curv.abs() * 255.).round() as u8;
                            if painted[pixel].is_some_and(|w| wear >= w) {
                                continue;
                            }
                            let Some(paint) = mat.surface(h.mesh, h.idx, hit.u, hit.v) else {
                                continue;
                            };
                            let hn = mix(h.idx.map(|i| normals[h.mesh][i]), hit.u, hit.v).unit();
                            let detail = if let Some((t, b)) = mat.basis(h.mesh, h.idx, h.p) {
                                let (t, b) = basis(hn, t, b);
                                (t * paint.n.0 + b * paint.n.1 + hn * paint.n.2).unit()
                            } else {
                                hn
                            };
                            for (map, img) in work_maps.iter().zip(images.iter_mut()) {
                                let rgb = match *map {
                                    "base_color" => paint.base.map(display),
                                    "normal" => {
                                        let (t, b) = basis(n, lt, lb);
                                        [detail.dot(t), detail.dot(b), detail.dot(n)]
                                            .map(|x| ((x * 0.5 + 0.5) * 255.).round() as u8)
                                    }
                                    "curvature" => {
                                        [((0.5 + 0.5 * signed_curv).clamp(0.0, 1.0) * 255.0).round()
                                            as u8; 3]
                                    }
                                    "cavity" => {
                                        let start = mix(h.p, hit.u, hit.v) + hn * bias;
                                        let t = hn.perp();
                                        let b = hn.cross(t);
                                        let visible = cav_hemisphere
                                            .iter()
                                            .filter(|d| {
                                                !bvh.query(
                                                    0,
                                                    start,
                                                    Some(t * d.0 + b * d.1 + hn * d.2),
                                                    &mut fresh(cavity_range),
                                                    true,
                                                )
                                            })
                                            .count();
                                        let short_ao = visible as f64 / cav_hemisphere.len() as f64;
                                        let concave = (-signed_curv).max(0.0);
                                        let cav = (short_ao
                                            * (1.0 - composite.cavity_concave * concave))
                                            .clamp(0.0, 1.0);
                                        [(cav * 255.0).round() as u8; 3]
                                    }
                                    "metallic_roughness" => [
                                        255,
                                        (paint.rough.clamp(0.04, 1.0) * 255.0).round() as u8,
                                        (paint.metal.clamp(0.0, 1.0) * 255.0).round() as u8,
                                    ],
                                    _ => {
                                        let start = mix(h.p, hit.u, hit.v) + hn * bias;
                                        let t = hn.perp();
                                        let b = hn.cross(t);
                                        let visible = hemisphere
                                            .iter()
                                            .filter(|d| {
                                                !bvh.query(
                                                    0,
                                                    start,
                                                    Some(t * d.0 + b * d.1 + hn * d.2),
                                                    &mut fresh(f64::INFINITY),
                                                    true,
                                                )
                                            })
                                            .count();
                                        [(255. * visible as f64 / samples as f64).round() as u8; 3]
                                    }
                                };
                                img[pixel * 3..pixel * 3 + 3].copy_from_slice(&rgb)
                            }
                            painted[pixel] = Some(wear)
                        }
                    }
                    crate::tick()?
                }
                Ok(())
            };
        let permits = crate::parallel::take_extra_permits(size.saturating_sub(1));
        let lanes = (permits.len() + 1).min(size).max(1);
        let band = size.div_ceil(lanes) * size;
        let mut slices = images
            .iter_mut()
            .map(|img| img.rgb.chunks_mut(3 * band))
            .collect::<Vec<_>>();
        let mut chunks = painted.chunks_mut(band).enumerate();
        if let Some((i0, rows0)) = chunks.next() {
            let imgs0 = slices
                .iter_mut()
                .map(|parts| parts.next().unwrap())
                .collect();
            std::thread::scope(|scope| -> R<()> {
                let mut workers = vec![];
                let mut permit_iter = permits.into_iter();
                for (i, rows) in chunks {
                    let images = slices
                        .iter_mut()
                        .map(|parts| parts.next().unwrap())
                        .collect();
                    if let Some(permit) = permit_iter.next() {
                        let ctx = crate::system::worker_context();
                        let paint = &paint_band;
                        workers.push(scope.spawn(move || {
                            let _permit = permit;
                            ctx.run(|| paint(i * band / size, rows, images))
                        }));
                    } else {
                        paint_band(i * band / size, rows, images)?;
                    }
                }
                let first_res = paint_band(i0 * band / size, rows0, imgs0);
                for w in workers {
                    w.join().map_err(|_| "bake worker stopped")??;
                }
                first_res?;
                Ok(())
            })?;
        }
    }
    let mut mask: Vec<u8> = painted.iter().map(|w| w.is_some() as u8).collect();
    let covered = mask.iter().filter(|&&x| x == 1).count();
    if covered == 0 {
        return fail("no bake hits: check UVs, world alignment and cage_distance");
    }
    if let Some(ew) = edge_wear {
        let base_idx = work_maps.iter().position(|&m| m == "base_color").unwrap();
        let curv_idx = work_maps.iter().position(|&m| m == "curvature").unwrap();
        let cav_idx = work_maps.iter().position(|&m| m == "cavity").unwrap();
        let mr_idx = work_maps
            .iter()
            .position(|&m| m == "metallic_roughness")
            .unwrap();
        for (px_i, &mval) in mask.iter().enumerate() {
            if mval != 1 {
                continue;
            }
            let off = px_i * 3;
            let curv_f = images[curv_idx].rgb[off] as f64 / 255.0;
            let cav_f = images[cav_idx].rgb[off] as f64 / 255.0;
            let convex =
                ((curv_f - composite.convex_start) / composite.convex_span).clamp(0.0, 1.0);
            let crevice = (1.0 - cav_f).clamp(0.0, 1.0);
            // strength scales the mask as given; only the texel values below are kept in range
            let wear_mask = convex * ew.strength;

            for ch in 0..3 {
                let lin = srgb_u8_to_linear(images[base_idx].rgb[off + ch]);
                let darkened = lin * (1.0 - ew.cavity_occlusion * crevice);
                let worn = darkened
                    + (ew.highlight_tint[ch] - darkened) * (wear_mask * composite.highlight_mix);
                images[base_idx].rgb[off + ch] = display(worn.clamp(0.0, 1.0));
            }

            let base_r = images[mr_idx].rgb[off + 1] as f64 / 255.0;
            let base_m = images[mr_idx].rgb[off + 2] as f64 / 255.0;
            let new_r = (base_r
                + ew.roughness_delta * wear_mask
                + composite.crevice_roughness * ew.cavity_occlusion * crevice)
                .clamp(0.04, 1.0);
            let new_m = (base_m + ew.metallic_delta * wear_mask).clamp(0.0, 1.0);
            images[mr_idx].rgb[off] = 255;
            images[mr_idx].rgb[off + 1] = (new_r * 255.0).round() as u8;
            images[mr_idx].rgb[off + 2] = (new_m * 255.0).round() as u8;
        }
    }
    // dilation: 1 = covered or filled by an earlier pass (a donor), 2 = filled by this pass
    for _ in 0..pad {
        let mut grew = false;
        for i in 0..mask.len() {
            if mask[i] != 0 {
                continue;
            }
            let x = i % size;
            let donor = [
                (x > 0).then(|| i - 1),
                (x + 1 < size).then_some(i + 1),
                i.checked_sub(size),
                (i + size < mask.len()).then_some(i + size),
            ]
            .into_iter()
            .flatten()
            .find(|&k| mask[k] == 1);
            if let Some(k) = donor {
                for img in &mut images {
                    img.rgb.copy_within(k * 3..k * 3 + 3, i * 3)
                }
                mask[i] = 2;
                grew = true
            }
        }
        // a pass that fills nothing leaves every later pass nothing to fill
        if !grew {
            break;
        }
        for m in &mut mask {
            if *m == 2 {
                *m = 1
            }
        }
    }
    let mut doc = low.doc.clone();
    let mut bin = low.bin.clone();
    let dst = Path::new(j["output"].s()?);
    let mut staged = vec![];
    let mut sidecars = vec![];
    let mut bytes = 0;
    let sampler = doc["samplers"].push(obj([
        ("magFilter", num(9729)),
        ("minFilter", num(9987)),
        ("wrapS", num(33071)),
        ("wrapT", num(33071)),
    ]))?;
    let mut bindings = vec![];
    for (map, img) in work_maps.iter().zip(images) {
        if !emitted.contains(map) {
            continue;
        }
        let path = png_path(dst, map);
        let export = j["export_pngs"] == J::Bool(true);
        let scratch = dst.with_extension(format!("{map}.bake"));
        let mut png = Png::new(if export { &path } else { &scratch }, size, size)?;
        png.rows(&img)?;
        let file = png.staged()?;
        let data = std::fs::read(&file.tmp)?;
        bytes += data.len();
        let off = crate::buffers::append(&mut bin, &data)?;
        let view = doc["bufferViews"].push(obj([
            ("buffer", num(0)),
            ("byteOffset", num(off)),
            ("byteLength", num(data.len())),
        ]))?;
        let source = doc["images"].push(obj([
            ("bufferView", num(view)),
            ("mimeType", st("image/png")),
            ("name", st(map)),
        ]))?;
        let texture =
            doc["textures"].push(obj([("source", num(source)), ("sampler", num(sampler))]))?;
        bindings.push((*map, obj([("index", num(texture))])));
        if export {
            sidecars.push(st(&path.to_string_lossy()));
            staged.push(file)
        }
    }
    let default = doc["materials"].list()?.len();
    let mut need = false;
    if let J::Arr(ms) = &mut doc["meshes"] {
        for m in ms {
            if let J::Arr(ps) = &mut m["primitives"] {
                for p in ps {
                    if p["material"] == J::Null {
                        p["material"] = num(default);
                        need = true
                    }
                }
            }
        }
    }
    if need {
        doc["materials"].push(obj([]))?;
    }
    if let J::Arr(ms) = &mut doc["materials"] {
        for mat in ms {
            for (map, info) in &bindings {
                match *map {
                    "base_color" => {
                        if mat["pbrMetallicRoughness"] == J::Null {
                            mat["pbrMetallicRoughness"] = obj([])
                        }
                        let p = &mut mat["pbrMetallicRoughness"];
                        let alpha = p["baseColorFactor"].numbers::<4>().unwrap_or([1.; 4])[3];
                        p["baseColorFactor"] = nums([1., 1., 1., alpha]);
                        p["baseColorTexture"] = info.clone()
                    }
                    "metallic_roughness" => {
                        if mat["pbrMetallicRoughness"] == J::Null {
                            mat["pbrMetallicRoughness"] = obj([])
                        }
                        let p = &mut mat["pbrMetallicRoughness"];
                        p["metallicFactor"] = J::Num(1.0);
                        p["roughnessFactor"] = J::Num(1.0);
                        p["metallicRoughnessTexture"] = info.clone()
                    }
                    "normal" => mat["normalTexture"] = info.clone(),
                    "ao" => mat["occlusionTexture"] = info.clone(),
                    "curvature" | "cavity" => {
                        if mat["extras"] == J::Null {
                            mat["extras"] = obj([])
                        }
                        let key = format!("formframe_{map}Texture");
                        mat["extras"][key.as_str()] = info.clone();
                    }
                    _ => {}
                }
            }
        }
    }
    let glb = crate::model::write_glb(doc, &bin, &[], dst)?;
    Model::load(&glb.tmp)?;
    let mut published = vec![];
    for f in staged.into_iter().chain([glb]) {
        let path = f.path.clone();
        if let Err(e) = f.finish() {
            for p in published {
                let _ = std::fs::remove_file(p);
            }
            return Err(e);
        }
        published.push(path)
    }
    let mut result = obj([
        ("size", num(size)),
        (
            "coverage_pct",
            J::Num(100. * covered as f64 / (size * size) as f64),
        ),
        ("maps_baked", arr(emitted.into_iter().map(st))),
        ("edge_wear_applied", J::Bool(edge_wear.is_some())),
        ("bytes_embedded", num(bytes)),
        ("png_outputs", arr(sidecars)),
    ]);
    let sim_s = started.elapsed().as_secs_f64();
    crate::cost::attach(
        &mut result,
        vec![("bake_maps", cost(size, samples, &work_maps, Some(sim_s)))],
    );
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cage_projection_and_occluders() {
        let mut bvh = Bvh {
            faces: (0..12)
                .map(|i| {
                    let z = i as f64;
                    Triangle {
                        mesh: i,
                        idx: [0, 1, 2],
                        p: [V(0., 0., z), V(1., 0., z), V(0., 1., z)],
                        bend: Bend::default(),
                    }
                })
                .collect(),
            nodes: vec![],
        };
        bvh.build(0, 12);
        let hit = |p, ray, distance, any| {
            let mut h = Hit {
                face: usize::MAX,
                distance,
                u: 0.,
                v: 0.,
            };
            bvh.query(0, p, ray, &mut h, any).then_some(h)
        };
        let p = V(0.25, 0.25, 5.2);
        let d = V(0., 0., 1.);
        assert!(hit(p, Some(d), 0.3, false).is_none());
        let h = hit(p, Some(-d), 0.3, false).unwrap();
        assert_eq!(bvh.faces[h.face].mesh, 5);
        assert!((h.u - 0.25).abs() < 1e-12 && (h.v - 0.25).abs() < 1e-12);
        let h = hit(V(1.1, 0., 5.), None, 0.11, false).unwrap();
        assert_eq!(bvh.faces[h.face].mesh, 5);
        assert!((h.u - 1.).abs() < 1e-12);
        assert!(hit(p, Some(d), f64::INFINITY, true).is_some());
        assert!(hit(V(0.25, 0.25, 11.00001), Some(d), f64::INFINITY, true).is_none());
    }
}
