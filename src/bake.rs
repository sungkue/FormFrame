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
    if Weathering::parse(j)?.is_some() || j["edge_wear"] != J::Null {
        if !out.contains(&"base_color") {
            out.push("base_color");
        }
        out.push("metallic_roughness");
    }
    Ok(out)
}
// Seed droplets and spread them on a periodic volume once per bake. Sampling
// in world coordinates keeps adjoining UV islands and mesh boundaries aligned.
struct DepositField(Vec<u8>);
impl DepositField {
    const N: usize = 16;
    fn build(seed: i32) -> R<Self> {
        let xml = r#"<sequence values="BW">
            <convolution neighborhood="VonNeumann" in="B" out="W" p="0.02" steps="1"/>
            <convolution neighborhood="VonNeumann" periodic="True" steps="3">
                <rule in="B" out="W" values="W" sum="1..6" p="0.5"/>
            </convolution>
        </sequence>"#;
        let assets = crate::mjcore::Assets::new(Path::new("."));
        let mut program = crate::mjcore::Program::load(xml, [Self::N; 3], &assets)?;
        Ok(Self(program.run(seed, 5, false)?.grid.state.clone()))
    }

    fn warped(&self, p: V, grain: f64) -> f64 {
        // Rotate the horizontal lattice away from façades and displace it
        // with the existing grain, avoiding another noise lookup.
        let offset = grain - 0.5;
        self.sample(V(
            0.93 * p.0 + 0.37 * p.2 + 0.32 * offset,
            p.1 - 0.21 * offset,
            0.93 * p.2 - 0.37 * p.0 + 0.25 * offset,
        ))
    }

    fn sample(&self, p: V) -> f64 {
        // ~10 cm cells elongated vertically along runoff. Smooth interpolation
        // softens the binary frontier without a second volume or extra rays.
        let axis = |x: f64| {
            let lo = x.floor();
            let i = lo as i64 as usize & (Self::N - 1);
            let t = x - lo;
            (i, (i + 1) & (Self::N - 1), t * t * (3. - 2. * t))
        };
        let (x, x1, u) = axis(p.0 * 10.);
        let (y, y1, v) = axis(p.1 * 6.);
        let (z, z1, w) = axis(p.2 * 10.);
        let lerp = |a: f64, b: f64, t| a + (b - a) * t;
        let row = |j: usize, k: usize| {
            let off = Self::N * (j + Self::N * k);
            lerp(self.0[off + x] as f64, self.0[off + x1] as f64, u)
        };
        let plane = |k| lerp(row(y, k), row(y1, k), v);
        lerp(plane(z), plane(z1), w)
    }
}
/// Apply in the existing UV pass, without extra cavity rays or mask textures.
#[derive(Clone, Copy)]
struct Weathering {
    seed: Option<i32>,
    edge: f64,
    dirt: f64,
    top: f64,
    wet: f64,
}
impl Weathering {
    fn parse(j: &J) -> R<Option<Self>> {
        let w = &j["weathering"];
        if *w == J::Null {
            return Ok(None);
        }
        let seed = i32::try_from(w["seed"].opt_u(42)?)
            .map_err(|_| "weathering.seed must be 0..2147483647")?;
        let seed = match &w["layout"] {
            J::Null => None,
            layout if layout.s()? == "rules" => Some(seed),
            _ => return fail("weathering.layout must be rules"),
        };
        for (key, v) in w.obj()? {
            if matches!(key.as_str(), "seed" | "layout") {
                continue;
            }
            if !matches!(
                key.as_str(),
                "edge_wear" | "cavity_dirt" | "top_accumulation" | "wetness"
            ) || !(0.0..=1.).contains(&v.f()?)
            {
                return fail(&format!(
                    "weathering.{key}: expected a supported strength in 0..1"
                ));
            }
        }
        // The explicit edge_wear pass owns both edges and crevices.
        let manual = j["edge_wear"] != J::Null;
        let edge = if manual {
            0.
        } else {
            w["edge_wear"].opt_f(0.35)?
        };
        let dirt = if manual {
            0.
        } else {
            w["cavity_dirt"].opt_f(0.4)?
        };
        let top = w["top_accumulation"].opt_f(0.25)?;
        let wet = w["wetness"].opt_f(0.15)?;
        Ok((edge + dirt + top + wet > 0.).then_some(Self {
            seed,
            edge,
            dirt,
            top,
            wet,
        }))
    }

    fn apply(
        self,
        paint: &mut crate::material::Surface,
        pos: V,
        up: f64,
        bend: f64,
        field: Option<&DepositField>,
    ) {
        let upward = up.clamp(0., 1.);
        let edge = bend.max(0.) * self.edge;
        let occlusion = (1. - paint.ao).clamp(0., 1.);
        let dirt = (-bend).max(0.5 * occlusion) * self.dirt;
        let top = upward * upward * self.top * (1. - occlusion);
        if self.wet == 0. && edge == 0. && dirt == 0. && top == 0. {
            return;
        }
        // Shared spatial mask follows the model across UV seams. Break up
        // deposits at multiple scales without extra textures or frame-time work.
        let grain = crate::material::fbm(pos * 4.);
        let patch = ((grain - 0.34) * 3.2).clamp(0., 1.);
        let patch = match field {
            Some(f) => (0.28 * patch + 0.85 * f.warped(pos, grain)).min(1.),
            None => patch,
        };
        let edge = edge * (0.5 + 0.5 * patch);
        let dirt = dirt * (0.6 + 0.4 * patch);
        let top = top * patch;
        let wet = self.wet * (0.25 + 0.75 * upward) * (0.45 + 0.55 * patch);
        for (c, deposit) in paint.base.iter_mut().zip([0.105, 0.16, 0.055]) {
            *c += (0.65 - *c) * edge;
            *c *= 1. - 0.74 * dirt;
            *c += (deposit - *c) * top;
            *c *= 1. - 0.4 * wet;
        }
        let cover = top + dirt * (1. - top);
        paint.metal *= 1. - cover;
        paint.rough += (0.27 - paint.rough) * edge;
        paint.rough += (1. - paint.rough) * cover;
        paint.rough *= 1. - 0.7 * wet;
    }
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
    /// Keep the legacy 8-bit composite inputs, then allow top deposits and
    /// moisture to cover the exposed metal without a second image pass.
    fn apply(
        self,
        paint: &mut crate::material::Surface,
        composite: Composite,
        curvature: u8,
        cavity: u8,
    ) {
        let convex = ((curvature as f64 / 255. - composite.convex_start) / composite.convex_span)
            .clamp(0., 1.);
        let wear = convex * self.strength;
        let crevice = 1. - cavity as f64 / 255.;
        for (c, tint) in paint.base.iter_mut().zip(self.highlight_tint) {
            let darkened = srgb_u8_to_linear(display(*c)) * (1. - self.cavity_occlusion * crevice);
            *c = (darkened + (tint - darkened) * (wear * composite.highlight_mix)).clamp(0., 1.);
        }
        let base_r = (paint.rough.clamp(0.04, 1.) * 255.).round() / 255.;
        let base_m = (paint.metal.clamp(0., 1.) * 255.).round() / 255.;
        paint.rough = (base_r
            + self.roughness_delta * wear
            + composite.crevice_roughness * self.cavity_occlusion * crevice)
            .clamp(0.04, 1.);
        paint.metal = (base_m + self.metallic_delta * wear).clamp(0., 1.);
    }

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
fn bends(
    pos: &[V],
    nrm: &[V],
    tris: &[[usize; 3]],
    cell: f64,
    band: f64,
    hollow: &mut Vec<u8>,
) -> Vec<Bend> {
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
    // A smooth groove has no split normal. Measure inward curvature per metre,
    // keeping the strongest direction at shared corners (including UV splits).
    if band > 0. {
        let mut depth = vec![0u8; weld.len()];
        for &[a, b, c] in tris {
            for (i, j) in [(a, b), (b, c), (c, a)] {
                let d = pos[j] - pos[i];
                let turn = (nrm[i] - nrm[j]).dot(d);
                if turn <= 0. {
                    continue;
                }
                let k = band * turn / d.dot(d).max((band * 0.05).powi(2));
                let amount = (((k - 0.15) / 0.85).clamp(0., 1.) * 255.).round() as u8;
                for v in [wid[i], wid[j]] {
                    depth[v] = depth[v].max(amount);
                }
            }
        }
        hollow.extend(wid.iter().map(|&v| depth[v]));
    }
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
fn bytes_per_texel(maps: usize) -> usize {
    std::mem::size_of::<u16>() + 3 * maps
}
/// `(size, ao_samples, pad_px)`. The rasters of the `maps` computed maps (3 B per texel each) and
/// the shared wear/coverage mask (2 B per texel) must fit the working-memory budget (`--mem-mb`).
fn raster(j: &J, maps: usize) -> R<(usize, usize, usize)> {
    let size = j["size"].opt_u(512)?;
    let samples = j["ao_samples"].opt_u(12)?;
    let pad = j["pad_px"].opt_u(4)?;
    let texel_bytes = bytes_per_texel(maps);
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
    let maps = exported_maps(j)?;
    raster(j, maps.len()).map(|_| ())
}
/// Dry-run cost: every bake input is a job field.
pub(crate) fn estimate_cost(j: &J) -> Option<J> {
    let emitted = exported_maps(j).ok()?;
    let maps = computed_maps(&emitted, j["edge_wear"] != J::Null);
    let (size, samples, _) = raster(j, emitted.len()).ok()?;
    Some(cost(size, samples, &maps, None))
}
pub fn execute(j: &J, load: impl Fn(&Path) -> R<Arc<Model>>) -> R<J> {
    let started = std::time::Instant::now();
    let edge_wear = EdgeWear::parse(j)?;
    let weathering = Weathering::parse(j)?;
    let field = weathering
        .and_then(|w| w.seed)
        .map(DepositField::build)
        .transpose()?;
    let composite = Composite::parse(j)?;
    let emitted = exported_maps(j)?;
    let work_maps = computed_maps(&emitted, edge_wear.is_some());
    let cavity_needed = work_maps.contains(&"cavity");
    let bends_needed = work_maps.contains(&"curvature")
        || cavity_needed
        || weathering.is_some_and(|w| w.edge > 0. || w.dirt > 0.);

    let local_only = weathering.is_some() && !cavity_needed && !work_maps.contains(&"curvature");
    let (size, samples, pad) = raster(j, emitted.len())?;
    let high = load(Path::new(j["high"].s()?))?;
    let low = load(Path::new(j["low"].s()?))?;
    let raster_bytes = size * size * bytes_per_texel(emitted.len());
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
    let mut masks = vec![];
    for (id, m) in high.meshes.iter().enumerate() {
        let pos = m.skin(&hw);
        let ns = m.skin_normals(&hw);
        let mut hollow = Vec::new();
        let span = if weathering.is_some() && !pos.is_empty() {
            let (a, b) = crate::model::bounds(std::slice::from_ref(&pos))?;
            (b - a).len()
        } else {
            diagonal
        };
        let band = if weathering.is_some_and(|w| w.dirt > 0.) {
            (span * 0.025).min(0.08)
        } else {
            0.
        };
        let bend = if bends_needed {
            bends(&pos, &ns, &m.triangles, bias, band, &mut hollow)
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
        masks.push(((span * 0.002).min(0.012).max(bias), hollow));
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
    let mut images: Vec<_> = emitted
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
    // Per texel, the wear (|curvature| in 1/255) of the surface point it shows; u16::MAX while unpainted.
    // Overlapping UVs (CSG unions, re-meshed grooves, instances) share a texel among several points;
    // the least worn one keeps it, so crease wear never lands on a face that happens to share it.
    let mut painted = vec![u16::MAX; size * size];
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
        let paint_band = |first: usize, painted: &mut [u16], mut images: Vec<&mut [u8]>| -> R<()> {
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
                        if painted[pixel] == 0 {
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
                        let (local, hollow) = &masks[h.mesh];
                        let radius = if local_only { *local } else { wear_radius };
                        let signed_curv = if bends_needed {
                            h.bend.at(h.p, hit.u, hit.v, radius)
                        } else {
                            0.
                        };
                        let groove = if hollow.is_empty() {
                            0.
                        } else {
                            let [a, b, c] = h.idx.map(|i| hollow[i] as f64);
                            (a + (b - a) * hit.u + (c - a) * hit.v) / 255.
                        };
                        let wear = u16::from((signed_curv.abs().max(groove) * 255.).round() as u8);
                        if wear >= painted[pixel] {
                            continue;
                        }
                        let Some(mut paint) = mat.surface(h.mesh, h.idx, hit.u, hit.v) else {
                            continue;
                        };
                        let hn = mix(h.idx.map(|i| normals[h.mesh][i]), hit.u, hit.v).unit();
                        let curvature =
                            ((0.5 + 0.5 * signed_curv).clamp(0., 1.) * 255.).round() as u8;
                        let cavity = if cavity_needed {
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
                            let cav = (short_ao * (1.0 - composite.cavity_concave * concave))
                                .clamp(0.0, 1.0);
                            (cav * 255.).round() as u8
                        } else {
                            255
                        };
                        if let Some(ew) = edge_wear {
                            ew.apply(&mut paint, composite, curvature, cavity);
                        }
                        if let Some(w) = weathering {
                            let local = *local;
                            let bend = if local == radius || (w.edge == 0. && w.dirt == 0.) {
                                signed_curv
                            } else {
                                h.bend.at(h.p, hit.u, hit.v, local)
                            };
                            let bend = if groove > bend.abs() { -groove } else { bend };
                            w.apply(
                                &mut paint,
                                mix(h.p, hit.u, hit.v),
                                hn.1,
                                bend,
                                field.as_ref(),
                            );
                        }
                        let detail = if let Some((t, b)) = mat.basis(h.mesh, h.idx, h.p) {
                            let (t, b) = basis(hn, t, b);
                            (t * paint.n.0 + b * paint.n.1 + hn * paint.n.2).unit()
                        } else {
                            hn
                        };
                        for (map, img) in emitted.iter().zip(images.iter_mut()) {
                            let rgb = match *map {
                                "base_color" => paint.base.map(display),
                                "normal" => {
                                    let (t, b) = basis(n, lt, lb);
                                    [detail.dot(t), detail.dot(b), detail.dot(n)]
                                        .map(|x| ((x * 0.5 + 0.5) * 255.).round() as u8)
                                }
                                "curvature" => [curvature; 3],
                                "cavity" => [cavity; 3],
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
                        painted[pixel] = wear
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
    // Reuse the priority buffer once all overlapping UVs have been resolved.
    let mut mask = painted;
    for w in &mut mask {
        *w = u16::from(*w != u16::MAX);
    }
    let covered = mask.iter().filter(|&&x| x == 1).count();
    if covered == 0 {
        return fail("no bake hits: check UVs, world alignment and cage_distance");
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
    for (map, img) in emitted.iter().zip(images) {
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
    if j["weathering"] != J::Null {
        result["weathering_applied"] = J::Bool(weathering.is_some());
    }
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
    fn smooth_grooves_collect_dirt_but_convex_edges_do_not() {
        let p = [V(-0.01, 0., 0.), V(0.01, 0., 0.), V(0., 0., 0.01)];
        for sign in [-1., 1.] {
            let mut hollow = vec![];
            let normals = p.map(|v| (V::Y - v * (sign * 25.)).unit());
            bends(&p, &normals, &[[0, 1, 2]], 1e-6, 0.06, &mut hollow);
            assert_eq!(hollow, vec![if sign > 0. { 255 } else { 0 }; 3]);
        }
    }

    #[test]
    fn rule_deposits_wrap_across_negative_coordinates() -> R<()> {
        let j = parse(br#"{"maps":["base_color"],"weathering":{"layout":"rules","seed":17}}"#)?;
        assert_eq!(estimate_cost(&j).unwrap()["rays_per_texel"].u()?, 2);
        let seed = Weathering::parse(&j)?.unwrap().seed.unwrap();
        let f = DepositField::build(seed)?;
        assert_eq!(seed, 17);
        assert_eq!(f.0, DepositField::build(seed)?.0);
        assert_ne!(f.0, DepositField::build(seed + 1)?.0);
        assert!(f.0.contains(&0) && f.0.contains(&1));
        let p = V(-0.012, -0.52, -0.036);
        let n = DepositField::N as f64;
        assert!((f.sample(p) - f.sample(p + V(n / 10., n / 6., n / 10.))).abs() < 1e-12);
        // Isolate the deposit field itself: the additive grain alone would
        // also change the painted color even if the field still tiled.
        let field = |v: V| f.warped(v, crate::material::fbm(v * 4.));
        let w = Weathering::parse(&j)?.unwrap();
        let shade = |v: V| {
            let mut paint = crate::material::Surface::clay();
            w.apply(&mut paint, v, 1., 0., Some(&f));
            paint.base
        };
        assert!((0..128).any(|i| {
            let a = p + V(i as f64 * 0.05, 0., 0.);
            let b = a + V(1.6, 0., 0.);
            (field(a) - field(b)).abs() > 1e-6 && shade(a) != shade(b)
        }));
        Ok(())
    }

    #[test]
    fn weathering_masks_and_cost() -> R<()> {
        assert_eq!(bytes_per_texel(2), 8);
        let auto = parse(br#"{"maps":["base_color"],"weathering":{}}"#)?;
        assert_eq!(exported_maps(&auto)?, ["base_color", "metallic_roughness"]);
        assert_eq!(estimate_cost(&auto).unwrap()["rays_per_texel"].u()?, 2);
        let off = parse(br#"{"maps":["normal"],"weathering":{"edge_wear":0,"cavity_dirt":0,"wetness":0,"top_accumulation":0}}"#)?;
        assert_eq!(exported_maps(&off)?, ["normal"]);
        for bad in [
            br#"{"weathering":{"wetness":1.1}}"#.as_slice(),
            br#"{"weathering":{"unknown":1}}"#,
        ] {
            assert!(exported_maps(&parse(bad)?).is_err());
        }
        let w = Weathering::parse(&auto)?.unwrap();
        let shade = |x, up, curv| {
            let mut p = crate::material::Surface::clay();
            p.base = [0.31; 3];
            w.apply(&mut p, V(x, 0., 0.), up, curv, None);
            (p.base, p.rough)
        };
        let side = shade(0., 0., 0.);
        let mut sheltered = crate::material::Surface::clay();
        sheltered.base = [0.31; 3];
        sheltered.ao = 0.;
        w.apply(&mut sheltered, V::default(), 1., 0., None);
        assert!(sheltered.base[0] < side.0[0]);
        assert_eq!(sheltered.base[0], sheltered.base[1]);
        assert!(shade(0., 0., 1.).0[0] > side.0[0]);
        assert!(shade(0., 0., -1.).0[0] < side.0[0]);
        assert!(shade(0., 1., 0.).1 < side.1);
        // A pair of samples may fall in the same clear patch. Sweep a strip
        // and verify both clear and deposited areas, independent of wetness.
        let dry = Weathering { wet: 0., ..w };
        let mut clear = false;
        let mut deposited = false;
        for i in 0..128 {
            let mut p = crate::material::Surface::clay();
            p.base = [0.31; 3];
            dry.apply(&mut p, V(i as f64 * 0.05, 0., 0.), 1., 0., None);
            clear |= p.base == [0.31; 3];
            deposited |= p.base[1] > p.base[0] && p.base[0] < 0.31;
        }
        assert!(clear && deposited);
        let combined = parse(br#"{"edge_wear":{},"weathering":{"wetness":1}}"#)?;
        let w = Weathering::parse(&combined)?.unwrap();
        assert_eq!((w.edge, w.dirt), (0., 0.));
        let mut p = crate::material::Surface::clay();
        EdgeWear::parse(&combined)?
            .unwrap()
            .apply(&mut p, Composite::parse(&combined)?, 255, 255);
        let exposed = (p.metal, p.rough);
        let mut recess = crate::material::Surface::clay();
        recess.rough = 0.4;
        let ew = EdgeWear::parse(&combined)?.unwrap();
        let comp = Composite::parse(&combined)?;
        ew.apply(&mut recess, comp, 0, 0);
        assert_eq!(
            recess.rough,
            0.4 + comp.crevice_roughness * ew.cavity_occlusion
        );
        w.apply(&mut p, V::default(), 1., 1., None);
        assert!(p.metal <= exposed.0 && p.rough < exposed.1);
        Ok(())
    }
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
