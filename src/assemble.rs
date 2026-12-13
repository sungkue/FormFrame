use crate::{R, fail, json::*, math::*, model::Model};
use std::{path::Path, sync::Arc};

pub fn transform(a: &J) -> R<Tr> {
    let vec = |key: &str, default: [f64; 3]| -> R<V> {
        Ok(if a[key] == J::Null {
            default
        } else {
            a[key].numbers()?
        }
        .into())
    };
    Ok(Tr {
        t: vec("offset", [0.; 3])?,
        s: vec("scale", [1.; 3])?,
        q: Q::from_euler_zyx_deg(vec("rot_deg", [0.; 3])?),
    })
}
fn shift(v: &mut J, by: usize) -> R<()> {
    if *v != J::Null {
        *v = num(v.u()?.checked_add(by).ok_or("glTF index overflow")?)
    }
    Ok(())
}
fn shift_field(v: &mut J, key: &str, by: usize) -> R<()> {
    if let Some(index) = v.get_mut(key) {
        shift(index, by)?;
    }
    Ok(())
}
fn textures(v: &mut J, by: usize) -> R<()> {
    if let J::Obj(o) = v {
        for (k, v) in o {
            if k.ends_with("Texture") && v["index"] != J::Null {
                shift(&mut v["index"], by)?
            } else {
                textures(v, by)?
            }
        }
    }
    Ok(())
}
fn resources(doc: &mut J, bin: &mut Vec<u8>, prop: &Model) -> R<(usize, usize)> {
    let offset = crate::buffers::append(bin, &prop.bin)?;
    let views = doc["bufferViews"].list()?.len();
    let images = doc["images"].list()?.len();
    let samplers = doc["samplers"].list()?.len();
    let tex = doc["textures"].list()?.len();
    let acc = doc["accessors"].list()?.len();
    let mat = doc["materials"].list()?.len();
    for key in [
        "bufferViews",
        "accessors",
        "images",
        "samplers",
        "textures",
        "materials",
    ] {
        for item in prop.doc[key].list()? {
            let mut v = item.clone();
            match key {
                "bufferViews" => v["byteOffset"] = num(v["byteOffset"].opt_u(0)? + offset),
                "accessors" | "images" => shift_field(&mut v, "bufferView", views)?,
                "textures" => {
                    shift_field(&mut v, "source", images)?;
                    shift_field(&mut v, "sampler", samplers)?
                }
                "materials" => textures(&mut v, tex)?,
                _ => {}
            }
            doc[key].push(v)?;
        }
    }
    for k in ["extensionsUsed", "extensionsRequired"] {
        for ext in prop.doc[k].list()? {
            if !doc[k].list()?.contains(ext) {
                doc[k].push(ext.clone())?;
            }
        }
    }
    Ok((acc, mat))
}
pub(crate) fn accessor(
    doc: &mut J,
    bin: &mut Vec<u8>,
    bytes: &[u8],
    ty: &str,
    count: usize,
    component: usize,
) -> R<J> {
    let offset = crate::buffers::append(bin, bytes)?;
    let view = doc["bufferViews"].push(obj([
        ("buffer", num(0)),
        ("byteOffset", num(offset)),
        ("byteLength", num(bytes.len())),
    ]))?;
    Ok(num(doc["accessors"].push(obj([
        ("bufferView", num(view)),
        ("count", num(count)),
        ("type", st(ty)),
        ("componentType", num(component)),
    ]))?))
}
pub(crate) fn vector_accessor(doc: &mut J, bin: &mut Vec<u8>, values: &[V], bounds: bool) -> R<J> {
    let mut bytes = Vec::with_capacity(values.len() * 12);
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for v in values {
        for (k, x) in v.a().into_iter().enumerate() {
            let x = x as f32;
            if !x.is_finite() {
                return fail("nonfinite vertex attribute");
            }
            bytes.extend(x.to_le_bytes());
            lo[k] = lo[k].min(x as f64);
            hi[k] = hi[k].max(x as f64);
        }
    }
    let id = accessor(doc, bin, &bytes, "VEC3", values.len(), 5126)?;
    if bounds && let J::Arr(acc) = &mut doc["accessors"] {
        acc[id.u()?]["min"] = nums(lo);
        acc[id.u()?]["max"] = nums(hi);
    }
    Ok(id)
}
#[derive(Clone, Copy)]
pub(crate) struct Sample {
    pub p: V,
    pub mesh: usize,
    pub vertex: usize,
}
pub(crate) fn tree(samples: &mut [Sample], axis: usize) {
    if samples.is_empty() {
        return;
    }
    let (l, _, r) = samples.select_nth_unstable_by(samples.len() / 2, |a, b| {
        a.p.a()[axis]
            .total_cmp(&b.p.a()[axis])
            .then(a.mesh.cmp(&b.mesh))
            .then(a.vertex.cmp(&b.vertex))
    });
    tree(l, (axis + 1) % 3);
    tree(r, (axis + 1) % 3)
}
pub(crate) fn nearest(s: &[Sample], p: V, axis: usize, best: &mut (f64, Sample)) {
    if s.is_empty() {
        return;
    }
    let mid = s.len() / 2;
    let x = s[mid];
    let d = x.p - p;
    let dist = d.dot(d);
    if dist < best.0 {
        *best = (dist, x)
    }
    let delta = d.a()[axis];
    let (a, b) = (&s[..mid], &s[mid + 1..]);
    let (a, b) = if delta > 0. { (a, b) } else { (b, a) };
    nearest(a, p, (axis + 1) % 3, best);
    if delta * delta <= best.0 {
        nearest(b, p, (axis + 1) % 3, best)
    }
}
/// The `k` samples nearest `p` as (squared distance, sample), closest first; with `k` 1 the same
/// sample `nearest` finds.
fn nearest_k(s: &[Sample], p: V, axis: usize, k: usize, best: &mut Vec<(f64, Sample)>) {
    if s.is_empty() {
        return;
    }
    let mid = s.len() / 2;
    let x = s[mid];
    let d = x.p - p;
    let dist = d.dot(d);
    let full = best.len() == k;
    if !full || dist < best[k - 1].0 {
        let at = best.partition_point(|b| b.0 <= dist);
        best.insert(at, (dist, x));
        best.truncate(k);
    }
    let delta = d.a()[axis];
    let (a, b) = (&s[..mid], &s[mid + 1..]);
    let (a, b) = if delta > 0. { (a, b) } else { (b, a) };
    nearest_k(a, p, (axis + 1) % 3, k, best);
    if best.len() < k || delta * delta <= best[k - 1].0 {
        nearest_k(b, p, (axis + 1) % 3, k, best)
    }
}
struct Transfer<'a> {
    base: &'a Model,
    world: &'a crate::model::World,
    samples: Vec<Sample>,
    skin: usize,
    /// request path of the attach entry, for errors
    field: String,
    neighbors: usize,
    max_distance: f64,
}
/// Nearest-donor distance of every weight-transferred vertex, in base model world units.
#[derive(Default)]
struct Reach {
    sum: f64,
    max: f64,
    count: usize,
}
impl<'a> Transfer<'a> {
    fn new(base: &'a Model, world: &'a crate::model::World, a: &J, field: String) -> R<Self> {
        let filter = a["source_mesh"].s().ok().map(|s| base.id(s)).transpose()?;
        let mut samples = vec![];
        let mut skin = None;
        for (i, m) in base
            .meshes
            .iter()
            .enumerate()
            .filter(|(_, m)| !m.binds.is_empty() && filter.is_none_or(|n| n == m.node))
        {
            let id = base.doc["nodes"].items()?[m.node]["skin"].u()?;
            if skin.replace(id).is_some_and(|s| s != id) {
                return fail("multiple donor skins: select source_mesh");
            }
            samples.extend(
                m.skin(world)
                    .into_iter()
                    .enumerate()
                    .filter(|(v, _)| !m.weights[*v].is_empty())
                    .map(|(vertex, p)| Sample { p, mesh: i, vertex }),
            );
        }
        if samples.is_empty() {
            return fail("weight_transfer requires a weighted source mesh");
        }
        tree(&mut samples, 0);
        Ok(Self {
            base,
            world,
            samples,
            skin: skin.unwrap(),
            field,
            neighbors: a["neighbors"].opt_u(1)?,
            max_distance: a["max_distance"].opt_f(f64::INFINITY)?,
        })
    }
    /// The donor weights of `p`: the nearest donor vertex's (`neighbors` 1), else the inverse-
    /// distance blend of the `neighbors` nearest within `max_distance` (a donor at distance 0 alone).
    fn weights_at(&self, p: V, reach: &mut Reach) -> R<(&crate::model::Mesh, Vec<(usize, f64)>)> {
        let k = self.neighbors.min(self.samples.len());
        let mut near = Vec::with_capacity(k);
        nearest_k(&self.samples, p, 0, k, &mut near);
        let d0 = near[0].0.sqrt();
        if d0 > self.max_distance {
            return fail(&format!(
                "{}.max_distance: got {}, a prop vertex is {d0} from its nearest donor vertex (base model world units)",
                self.field, self.max_distance
            ));
        }
        reach.sum += d0;
        reach.max = reach.max.max(d0);
        reach.count += 1;
        let source = &self.base.meshes[near[0].1.mesh];
        if near.len() == 1 || d0 == 0. {
            return Ok((source, source.weights[near[0].1.vertex].clone()));
        }
        // donors share one skin (checked in new), so joint indices agree across their meshes
        let mut blend = std::collections::BTreeMap::<usize, f64>::new();
        for (d2, s) in near {
            let d = d2.sqrt();
            if d > self.max_distance {
                break;
            }
            for &(joint, w) in &self.base.meshes[s.mesh].weights[s.vertex] {
                *blend.entry(joint).or_default() += w / d;
            }
        }
        Ok((source, blend.into_iter().collect()))
    }
    #[allow(clippy::too_many_arguments)]
    fn bake(
        &self,
        doc: &mut J,
        bin: &mut Vec<u8>,
        prim: &mut J,
        mesh: &crate::model::Mesh,
        prop_world: &crate::model::World,
        placement: M,
        reach: &mut Reach,
    ) -> R<()> {
        let (mut positions, mut normals, mut joints, mut weights) =
            (vec![], vec![], vec![], vec![]);
        let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        let palette: Vec<_> = mesh
            .binds
            .iter()
            .map(|(id, bind)| prop_world[*id].mul(*bind))
            .collect();
        let mut neg_det = 0usize;
        let mut deltas: Vec<_> = mesh
            .targets
            .iter()
            .map(|_| (Vec::new(), Vec::new()))
            .collect();
        for (i, &v) in mesh.verts.iter().enumerate() {
            let mut transform = prop_world[mesh.node];
            if let Some(ws) = mesh.weights.get(i).filter(|w| !w.is_empty()) {
                transform = M([V::default(); 3], V::default());
                let sum = ws.iter().map(|v| v.1).sum::<f64>();
                for &(j, w) in ws {
                    let w = w / sum;
                    for k in 0..3 {
                        transform.0[k] = transform.0[k] + palette[j].0[k] * w
                    }
                    transform.1 = transform.1 + palette[j].1 * w
                }
            }
            let placed = placement.mul(transform);
            let p = placed.pt(v);
            let (source, mut ws) = self.weights_at(p, reach)?;
            ws.sort_by(|a, b| b.1.total_cmp(&a.1));
            ws.truncate(4);
            let sum = ws.iter().map(|w| w.1).sum::<f64>();
            ws.resize(4, (0, 0.));
            let mut bind = M([V::default(); 3], V::default());
            for (j, w) in ws {
                let w = w / sum;
                joints.extend(u16::try_from(j)?.to_le_bytes());
                weights.extend((w as f32).to_le_bytes());
                let (id, ib) = source.binds[j];
                let b = self.world[id].mul(ib);
                for (k, c) in b.0.iter().enumerate() {
                    bind.0[k] = bind.0[k] + *c * w
                }
                bind.1 = bind.1 + b.1 * w;
            }
            let local = bind.inv_dir(p - bind.1);
            let relative = M(placed.0.map(|column| bind.inv_dir(column)), V::default());
            let [x, y, z] = relative.0;
            let cofactors = M([y.cross(z), z.cross(x), x.cross(y)], V::default());
            let raw_normal = cofactors.dir(mesh.normals[i]);
            let det = x.dot(y.cross(z));
            if det < 0.0 {
                neg_det += 1;
            }
            let scale = if det < 0. { -1. } else { 1. } / raw_normal.len().max(1e-15);
            let n = raw_normal * scale;
            for ((pos, norm), (dp, dn)) in mesh.targets.iter().zip(&mut deltas) {
                if let Some(d) = pos.get(i) {
                    dp.push(relative.dir(*d))
                }
                if let Some(d) = norm.get(i) {
                    dn.push(cofactors.dir(*d) * scale)
                }
            }
            for (k, x) in local.a().into_iter().enumerate() {
                if !(x as f32).is_finite() {
                    return fail("singular donor bind transform");
                }
                lo[k] = lo[k].min(x as f32 as f64);
                hi[k] = hi[k].max(x as f32 as f64);
                positions.extend((x as f32).to_le_bytes())
            }
            for x in n.a() {
                normals.extend((x as f32).to_le_bytes())
            }
            if i % 4096 == 0 {
                crate::tick()?
            }
        }
        let count = mesh.verts.len();
        if let Some(J::Arr(ts)) = prim.get_mut("targets") {
            for (target, (dp, dn)) in ts.iter_mut().zip(deltas) {
                for (key, values) in [("POSITION", dp), ("NORMAL", dn)] {
                    if !values.is_empty() {
                        target[key] = vector_accessor(doc, bin, &values, key == "POSITION")?;
                    }
                }
            }
        }
        let attrs = &mut prim["attributes"];
        for (k, data, ty, component) in [
            ("POSITION", positions, "VEC3", 5126),
            ("NORMAL", normals, "VEC3", 5126),
            ("JOINTS_0", joints, "VEC4", 5123),
            ("WEIGHTS_0", weights, "VEC4", 5126),
        ] {
            let id = accessor(doc, bin, &data, ty, count, component)?;
            if k == "POSITION"
                && let J::Arr(v) = &mut doc["accessors"]
            {
                v[id.u()?]["min"] = nums(lo);
                v[id.u()?]["max"] = nums(hi)
            }
            attrs[k] = id;
        }
        if neg_det * 2 > count && prim["mode"].opt_u(4)? == 4 && !mesh.triangles.is_empty() {
            let use_u32 = count > u16::MAX as usize;
            let comp = if use_u32 { 5125 } else { 5123 };
            let mut idx_bytes =
                Vec::with_capacity(mesh.triangles.len() * 3 * if use_u32 { 4 } else { 2 });
            for &[a, b, c] in &mesh.triangles {
                for v in [a, c, b] {
                    if use_u32 {
                        idx_bytes.extend(u32::try_from(v)?.to_le_bytes());
                    } else {
                        idx_bytes.extend(u16::try_from(v)?.to_le_bytes());
                    }
                }
            }
            prim["indices"] = accessor(
                doc,
                bin,
                &idx_bytes,
                "SCALAR",
                mesh.triangles.len() * 3,
                comp,
            )?;
        }
        Ok(())
    }
}
pub fn execute(j: &J, load: impl Fn(&Path) -> R<Arc<Model>>) -> R<J> {
    let base = load(Path::new(j["model"].s()?))?;
    let mut doc = base.doc.clone();
    let mut bin = base.bin.clone();
    let world = base.world(&base.rest);
    let mut hidden = 0;
    for name in j["hide_meshes"].list()? {
        let i = base.id(name.s()?)?;
        if let J::Arr(v) = &mut doc["nodes"]
            && let J::Obj(n) = &mut v[i]
            && let Some(mesh) = n.remove("mesh")
        {
            hidden += base.doc["meshes"]
                .items()?
                .get(mesh.u()?)
                .ok_or("invalid mesh")?["primitives"]
                .items()?
                .len();
            n.remove("skin");
            n.remove("weights");
        }
    }
    let scene = doc["scene"].opt_u(0)?;
    if doc["scenes"].list()?.is_empty() {
        doc["scenes"] = arr([obj([(
            "nodes",
            arr(base
                .order
                .iter()
                .filter(|&&i| base.parent[i].is_none())
                .map(|&i| num(i))),
        )])])
    }
    let before = doc["materials"].list()?.len();
    let (mut primitives, mut rigid, mut weighted) = (0, 0, 0);
    let mut reach = Reach::default();
    for (ai, a) in j["attach"].list()?.iter().enumerate() {
        let prop = load(Path::new(a["model"].s()?))?;
        let parent = a["parent_bone"].s().ok().map(|n| base.id(n)).transpose()?;
        let tr = transform(a)?;
        let prefix = a["name"].s().unwrap_or("part");
        let transfer = if a["mode"].s().ok() == Some("weight_transfer") {
            weighted += 1;
            Some(Transfer::new(&base, &world, a, format!("attach.{ai}"))?)
        } else {
            rigid += 1;
            None
        };
        let (acc, mat) = resources(&mut doc, &mut bin, &prop)?;
        let pw = prop.world(&prop.rest);
        let group = doc["nodes"].push(obj([
            ("name", st(prefix)),
            ("translation", nums(tr.t.a())),
            ("rotation", nums(tr.q.a())),
            ("scale", nums(tr.s.a())),
        ]))?;
        if let Some(p) = parent {
            if let J::Arr(ns) = &mut doc["nodes"] {
                ns[p]["children"].push(num(group))?;
            }
        } else if let J::Arr(ss) = &mut doc["scenes"] {
            ss.get_mut(scene).ok_or("invalid scene")?["nodes"].push(num(group))?;
        }
        let start = doc["nodes"].list()?.len();
        for anim in prop.doc["animations"].list()? {
            let mut anim = anim.clone();
            if let Ok(name) = anim["name"].s() {
                anim["name"] = st(&format!("{prefix}/{name}"))
            }
            if let J::Arr(ss) = &mut anim["samplers"] {
                for s in ss {
                    shift(&mut s["input"], acc)?;
                    shift(&mut s["output"], acc)?;
                }
            }
            if let J::Arr(cs) = &mut anim["channels"] {
                for c in cs {
                    shift_field(&mut c["target"], "node", start)?;
                }
            }
            doc["animations"].push(anim)?;
        }
        let cameras = doc["cameras"].list()?.len();
        for camera in prop.doc["cameras"].list()? {
            doc["cameras"].push(camera.clone())?;
        }
        let skins = doc["skins"].list()?.len();
        if transfer.is_none() {
            for src in prop.doc["skins"].list()? {
                let mut skin = src.clone();
                shift_field(&mut skin, "inverseBindMatrices", acc)?;
                shift_field(&mut skin, "skeleton", start)?;
                if let J::Arr(js) = &mut skin["joints"] {
                    for j in js {
                        shift(j, start)?
                    }
                }
                doc["skins"].push(skin)?;
            }
        }
        for (i, src) in prop.doc["nodes"].items()?.iter().enumerate() {
            let mut node = src.clone();
            shift_field(&mut node, "camera", cameras)?;
            if transfer.is_none() {
                shift_field(&mut node, "skin", skins)?
            }
            node["name"] = st(&format!("{prefix}/{}", prop.names[i]));
            if let Some(J::Arr(cs)) = node.get_mut("children") {
                for c in cs {
                    shift(c, start)?
                }
            }
            if let Ok(id) = src["mesh"].u() {
                let mut mesh = prop.doc["meshes"]
                    .items()?
                    .get(id)
                    .ok_or("invalid prop mesh")?
                    .clone();
                if let J::Arr(ps) = &mut mesh["primitives"] {
                    for (k, p) in ps.iter_mut().enumerate() {
                        shift_field(p, "indices", acc)?;
                        shift_field(p, "material", mat)?;
                        if let J::Obj(attrs) = &mut p["attributes"] {
                            for v in attrs.values_mut() {
                                shift(v, acc)?
                            }
                        }
                        if let Some(J::Arr(ts)) = p.get_mut("targets") {
                            for target in ts {
                                if let J::Obj(attrs) = target {
                                    for v in attrs.values_mut() {
                                        shift(v, acc)?
                                    }
                                }
                            }
                        }
                        if let Some(t) = &transfer {
                            let m = prop
                                .meshes
                                .iter()
                                .filter(|m| m.node == i)
                                .nth(k)
                                .ok_or("inactive prop mesh in weight transfer")?;
                            let place = parent.map_or(tr.mat(), |n| world[n].mul(tr.mat()));
                            if let J::Obj(attributes) = &mut p["attributes"] {
                                attributes.retain(|key, _| {
                                    !key.starts_with("JOINTS_")
                                        && !key.starts_with("WEIGHTS_")
                                        && key != "TANGENT"
                                });
                            }
                            t.bake(&mut doc, &mut bin, p, m, &pw, place, &mut reach)?;
                            node["skin"] = num(t.skin);
                        }
                        primitives += 1;
                    }
                }
                node["mesh"] = num(doc["meshes"].push(mesh)?);
            }
            doc["nodes"].push(node)?;
        }
        let roots = if prop.doc["scenes"].list()?.is_empty() {
            prop.order
                .iter()
                .copied()
                .filter(|&i| prop.parent[i].is_none())
                .collect()
        } else {
            prop.doc["scenes"].items()?[prop.doc["scene"].opt_u(0)?]["nodes"]
                .list()?
                .iter()
                .map(J::u)
                .collect::<R<Vec<_>>>()?
        };
        if let J::Arr(ns) = &mut doc["nodes"] {
            ns[group]["children"] = arr(roots.into_iter().map(|r| num(start + r)))
        }
        crate::tick()?
    }
    let mut result = obj([
        (
            "nodes_added",
            num(doc["nodes"].list()?.len() - base.rest.len()),
        ),
        (
            "materials_added",
            num(doc["materials"].list()?.len() - before),
        ),
        ("primitives_added", num(primitives)),
        ("primitives_hidden", num(hidden)),
        (
            "mode_summary",
            obj([("rigid", num(rigid)), ("weight_transfer", num(weighted))]),
        ),
    ]);
    if reach.count > 0 {
        result["transfer_distance_max"] = J::Num(reach.max);
        result["transfer_distance_mean"] = J::Num(reach.sum / reach.count as f64);
    }
    let out = crate::model::write_glb(doc, &bin, &[], Path::new(j["output"].s()?))?;
    Model::load(&out.tmp)?;
    out.finish()?;
    Ok(result)
}
