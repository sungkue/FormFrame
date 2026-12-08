use crate::buffers::read_file;
use crate::{R, fail, json::*, math::*};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    path::Path,
};
fn u32le(a: &[u8]) -> usize {
    u32::from_le_bytes(a[..4].try_into().unwrap()) as usize
}
pub struct Model {
    pub deps: Vec<crate::buffers::Dependency>,
    pub doc: J,
    pub bin: Vec<u8>,
    pub names: Vec<String>,
    pub parent: Vec<Option<usize>>,
    pub order: Vec<usize>,
    pub rest: Vec<Tr>,
    pub meshes: Vec<Mesh>,
}
#[derive(Clone, Default)]
pub struct World {
    pub nodes: Vec<M>,
    pub morph: std::collections::BTreeMap<usize, Vec<f64>>,
}
impl std::ops::Deref for World {
    type Target = [M];
    fn deref(&self) -> &[M] {
        &self.nodes
    }
}
impl std::ops::DerefMut for World {
    fn deref_mut(&mut self) -> &mut [M] {
        &mut self.nodes
    }
}
pub struct Mesh {
    pub targets: Vec<(Vec<V>, Vec<V>)>,
    pub defaults: Vec<f64>,
    pub material: Option<usize>,
    pub double_sided: bool,
    pub uv: Vec<(usize, usize)>,
    pub node: usize,
    pub verts: Vec<V>,
    pub normals: Vec<V>,
    pub colors: Vec<[f32; 4]>,
    pub shell_mask: Vec<[f32; 4]>,
    pub triangles: Vec<[usize; 3]>,
    pub weights: Vec<Vec<(usize, f64)>>,
    pub binds: Vec<(usize, M)>,
}
struct Access<'a> {
    bytes: &'a [u8],
    step: usize,
    ct: usize,
    count: usize,
    dim: usize,
    size: usize,
    norm: bool,
}
impl Access<'_> {
    fn n(&self, i: usize, c: usize) -> f64 {
        let p = &self.bytes[i * self.step + c * self.size..];
        let n = match self.ct {
            5120 => p[0] as i8 as f64,
            5121 => p[0] as f64,
            5122 => i16::from_le_bytes(p[..2].try_into().unwrap()) as f64,
            5123 => u16::from_le_bytes(p[..2].try_into().unwrap()) as f64,
            5125 => u32le(p) as f64,
            _ => f32::from_le_bytes(p[..4].try_into().unwrap()) as f64,
        };
        if self.norm {
            (n / match self.ct {
                5120 => 127.,
                5121 => 255.,
                5122 => 32767.,
                5123 => 65535.,
                _ => 1.,
            })
            .max(-1.)
        } else {
            n
        }
    }
    fn row<const N: usize>(&self, i: usize) -> [f64; N] {
        std::array::from_fn(|j| self.n(i, j))
    }
}
fn at(j: &J, i: usize) -> R<&J> {
    j.items()?
        .get(i)
        .ok_or_else(|| format!("invalid glTF index {i}").into())
}
fn index_ref(s: &str) -> Option<usize> {
    s.strip_prefix('#')?.parse().ok()
}
pub fn axis_name_from_vec(v: V, exclude: Option<usize>) -> (&'static str, usize) {
    let a = v.a();
    let mut best_i = if exclude == Some(0) { 1 } else { 0 };
    for i in 0..3 {
        if Some(i) == exclude {
            continue;
        }
        if a[i].abs() > a[best_i].abs() {
            best_i = i;
        }
    }
    let sign = a[best_i] >= 0.0;
    let label = match (best_i, sign) {
        (0, true) => "+X",
        (0, false) => "-X",
        (1, true) => "+Y",
        (1, false) => "-Y",
        (2, true) => "+Z",
        _ => "-Z",
    };
    (label, best_i)
}

#[derive(Clone, Copy, Debug)]
pub struct AxisHint {
    pub twist: &'static str,
    pub flexion: &'static str,
    pub twist_vec: [f64; 3],
    pub flexion_vec: [f64; 3],
}

impl Model {
    pub fn axis_hints(
        &self,
        world: &World,
        front: V,
    ) -> std::collections::BTreeMap<usize, AxisHint> {
        let mut children = vec![Vec::new(); self.names.len()];
        for &i in &self.order {
            if let Some(p) = self.parent[i] {
                children[p].push(i);
            }
        }
        let mut skin = vec![false; self.names.len()];
        for m in &self.meshes {
            for &(j, _) in &m.binds {
                skin[j] = true;
            }
        }
        if !skin.iter().any(|&v| v)
            && let Ok(skins) = self.doc["skins"].list()
        {
            for s in skins {
                if let Ok(joints) = s["joints"].items() {
                    for j in joints {
                        if let Ok(idx) = j.u()
                            && idx < skin.len()
                        {
                            skin[idx] = true;
                        }
                    }
                }
            }
        }
        let forward = if V(front.0, 0., front.2).len() > 1e-6 {
            V(front.0, 0., front.2).unit()
        } else {
            V(0., 0., 1.)
        };
        let lateral = V::Y.cross(forward).unit();

        let mut out = std::collections::BTreeMap::new();
        for &i in &self.order {
            if !skin[i] {
                continue;
            }
            let [mx, my, mz] = world[i].0;
            if mx.dot(my.cross(mz)).abs() <= 1e-12 {
                continue;
            }
            let same_side = side(&self.names[i]);
            let primary_child = children[i]
                .iter()
                .copied()
                .filter(|&c| (world[c].1 - world[i].1).len() > 1e-5)
                .max_by(|&a, &b| {
                    let key = |c: usize| {
                        (
                            skin[c] as u8,
                            (side(&self.names[c]) == same_side) as u8,
                            ((world[c].1 - world[i].1).len() * 1e6) as i64,
                        )
                    };
                    key(a).cmp(&key(b))
                });

            let w_twist = if let Some(c) = primary_child {
                (world[c].1 - world[i].1).unit()
            } else if let Some(p) = self.parent[i]
                && (world[i].1 - world[p].1).len() > 1e-5
            {
                (world[i].1 - world[p].1).unit()
            } else {
                V::Y
            };

            let w_flex = if let (Some(p), Some(c)) = (self.parent[i], primary_child) {
                let d1 = world[i].1 - world[p].1;
                let d2 = world[c].1 - world[i].1;
                if d1.len() > 1e-5 && d2.len() > 1e-5 {
                    let cross = d1.unit().cross(d2.unit());
                    if cross.len() > 0.05 {
                        let mut n = cross.unit();
                        if n.dot(lateral) < -1e-4 {
                            n = -n;
                        }
                        n
                    } else if w_twist.dot(lateral).abs() > 0.85 {
                        w_twist.cross(forward).unit()
                    } else {
                        let proj = lateral - w_twist * lateral.dot(w_twist);
                        if proj.len() > 1e-5 {
                            proj.unit()
                        } else {
                            w_twist.perp()
                        }
                    }
                } else {
                    let proj = lateral - w_twist * lateral.dot(w_twist);
                    if proj.len() > 1e-5 {
                        proj.unit()
                    } else {
                        w_twist.perp()
                    }
                }
            } else if w_twist.dot(lateral).abs() > 0.85 {
                w_twist.cross(forward).unit()
            } else {
                let proj = lateral - w_twist * lateral.dot(w_twist);
                if proj.len() > 1e-5 {
                    proj.unit()
                } else {
                    w_twist.perp()
                }
            };

            let l_twist = world[i].inv_dir(w_twist).unit();
            let l_flex = world[i].inv_dir(w_flex).unit();
            let (twist, twist_idx) = axis_name_from_vec(l_twist, None);
            let (flexion, _) = axis_name_from_vec(l_flex, Some(twist_idx));
            out.insert(
                i,
                AxisHint {
                    twist,
                    flexion,
                    twist_vec: l_twist.a(),
                    flexion_vec: l_flex.a(),
                },
            );
        }
        out
    }

    pub fn footprint(&self) -> usize {
        self.bin.capacity()
            + self.doc.footprint()
            + self.rest.len() * 256
            + self
                .meshes
                .iter()
                .map(|m| {
                    m.targets
                        .iter()
                        .map(|(p, n)| (p.len() + n.len()) * 24)
                        .sum::<usize>()
                        + m.verts.len() * 48
                        + m.colors.len() * 16
                        + m.weights.capacity() * 24
                        + m.triangles.len() * 24
                        + m.binds.len() * 112
                        + m.weights.iter().map(|w| w.capacity() * 16).sum::<usize>()
                })
                .sum::<usize>()
    }
    pub fn compact(&self) -> R<J> {
        let world = self.world(&self.rest);
        let points = self
            .meshes
            .iter()
            .map(|m| m.skin(&world))
            .collect::<Vec<_>>();
        let (lo, hi) = if points.is_empty() {
            bounds(&[world.iter().map(|m| m.1).collect()])?
        } else {
            bounds(&points)?
        };
        let front = facing(self, &world, &J::Null)?;
        let hints = self.axis_hints(&world, front);
        let mut joints = std::collections::BTreeSet::new();
        for s in self.doc["skins"].list()? {
            for j in s["joints"].items()? {
                joints.insert(j.u()?);
            }
        }
        let mut bones = obj([]);
        let mut limb_axes = obj([]);
        let match_role = |name: &str, aliases: &[&str]| {
            let n = name.to_lowercase();
            aliases
                .iter()
                .any(|a| n.ends_with(a) || n.split(['.', '_', ':', '-']).any(|s| s == *a))
        };
        for &i in &joints {
            let name = self.names.get(i).ok_or("invalid skin joint")?;
            for (role, aliases) in [
                ("pelvis", &["hips", "pelvis"][..]),
                ("chest", &["chest", "spine2"]),
                ("head", &["head", "skull"]),
                ("hand", &["hand", "wrist"]),
                ("foot", &["foot", "ankle"]),
            ] {
                if match_role(name, aliases) {
                    let role = if matches!(role, "hand" | "foot") {
                        match side(name) {
                            Some(true) => format!("{role}.L"),
                            Some(false) => format!("{role}.R"),
                            None => continue,
                        }
                    } else {
                        role.into()
                    };
                    if bones[&role] == J::Null {
                        let mut entry = obj([("name", st(name)), ("id", st(&format!("#{i}")))]);
                        if let Some(h) = hints.get(&i) {
                            entry["twist"] = st(h.twist);
                            entry["flexion"] = st(h.flexion);
                        }
                        bones[&role] = entry;
                    }
                }
            }
            for (role, aliases, sided) in [
                ("pelvis", &["hips", "pelvis"][..], false),
                ("chest", &["chest", "spine2"][..], false),
                ("head", &["head", "skull"][..], false),
                (
                    "upper_arm",
                    &["upperarm", "upper_arm", "shoulder"][..],
                    true,
                ),
                ("forearm", &["forearm", "lower_arm", "elbow"][..], true),
                ("hand", &["hand", "wrist"][..], true),
                ("thigh", &["thigh", "upleg", "upper_leg"][..], true),
                ("shin", &["shin", "calf", "lower_leg", "knee"][..], true),
                ("foot", &["foot", "ankle"][..], true),
                ("front_paw", &["front_paw", "forepaw"][..], true),
                ("back_paw", &["back_paw", "hindpaw"][..], true),
            ] {
                if match_role(name, aliases) {
                    let key = if sided {
                        match side(name) {
                            Some(true) => format!("{role}.L"),
                            Some(false) => format!("{role}.R"),
                            None => continue,
                        }
                    } else {
                        role.into()
                    };
                    if limb_axes[&key] == J::Null
                        && let Some(h) = hints.get(&i)
                    {
                        limb_axes[&key] = obj([
                            ("bone", st(name)),
                            ("id", st(&format!("#{i}"))),
                            ("twist", st(h.twist)),
                            ("flexion", st(h.flexion)),
                        ]);
                    }
                }
            }
        }
        let mut clips = vec![];
        for (i, c) in self.doc["animations"].list()?.iter().enumerate() {
            let id = format!("#{i}");
            let mut duration = 0f64;
            for sampler in c["samplers"].items()? {
                let t = self.acc(sampler["input"].u()?, 1)?;
                duration = duration.max(t.n(t.count - 1, 0));
            }
            clips.push(obj([
                ("id", st(&id)),
                ("name", c["name"].clone()),
                ("duration_s", J::Num(duration)),
            ]))
        }
        let meshes = arr(self.meshes.chunk_by(|a, b| a.node == b.node).map(|group| {
            let node = group[0].node;
            let materials: std::collections::BTreeSet<_> =
                group.iter().map(|m| m.material).collect();
            let mut values = materials
                .into_iter()
                .map(|m| m.map_or(J::Null, num))
                .collect::<Vec<_>>();
            let material = if values.len() == 1 {
                values.pop().unwrap()
            } else {
                arr(values)
            };
            obj([
                ("id", st(&format!("#{node}"))),
                ("name", st(&self.names[node])),
                ("verts", num(group.iter().map(|m| m.verts.len()).sum())),
                ("tris", num(group.iter().map(|m| m.triangles.len()).sum())),
                ("material", material),
            ])
        }));
        let rig_map = crate::rig::HumanoidRigMap::resolve_humanoid(self);
        let mut out = obj([
            ("bounds_min", nums(lo.a())),
            ("bounds_max", nums(hi.a())),
            ("height", J::Num(hi.1 - lo.1)),
            ("estimated_front", nums(front.a())),
            ("node_count", num(self.rest.len())),
            ("skin_joint_count", num(joints.len())),
            ("key_bones", bones),
            ("limb_axes", limb_axes),
            ("auto_rig", rig_map.to_json(self)),
            ("mesh_nodes", meshes),
            ("clips", arr(clips)),
        ]);
        if let Some(warnings) = crate::mesh_health::analyze_model(self).compact_warnings_json() {
            out["mesh_health_warnings"] = warnings;
        }
        Ok(out)
    }
    pub fn inspect(&self) -> R<J> {
        self.inspect_inner(true)
    }
    pub fn inspect_lightweight(&self, compact: bool) -> R<J> {
        if compact {
            let world = self.world(&self.rest);
            let points = self
                .meshes
                .iter()
                .map(|m| m.skin(&world))
                .collect::<Vec<_>>();
            let (lo, hi) = if points.is_empty() {
                bounds(&[world.iter().map(|m| m.1).collect()])?
            } else {
                bounds(&points)?
            };
            let front = facing(self, &world, &J::Null)?;
            let rig_map = crate::rig::HumanoidRigMap::resolve_humanoid(self);
            let mut joints = std::collections::BTreeSet::new();
            for s in self.doc["skins"].list()? {
                for j in s["joints"].items()? {
                    joints.insert(j.u()?);
                }
            }
            let clips = Self::summarize_clips(&self.doc, None)?;
            let meshes = arr(self.meshes.chunk_by(|a, b| a.node == b.node).map(|group| {
                let node = group[0].node;
                obj([
                    ("id", st(&format!("#{node}"))),
                    ("name", st(&self.names[node])),
                    ("verts", num(group.iter().map(|m| m.verts.len()).sum())),
                    ("tris", num(group.iter().map(|m| m.triangles.len()).sum())),
                ])
            }));
            Ok(obj([
                ("bounds_min", nums(lo.a())),
                ("bounds_max", nums(hi.a())),
                ("height", J::Num(hi.1 - lo.1)),
                ("estimated_front", nums(front.a())),
                ("node_count", num(self.rest.len())),
                ("skin_joint_count", num(joints.len())),
                ("auto_rig", rig_map.to_json(self)),
                ("mesh_nodes", meshes),
                ("clips", clips),
                ("fast_path", J::Bool(true)),
            ]))
        } else {
            self.inspect_inner(false)
        }
    }
    fn inspect_inner(&self, with_health: bool) -> R<J> {
        let ws = self.world(&self.rest);
        let front = facing(self, &ws, &J::Null)?;
        let hints = self.axis_hints(&ws, front);
        let mut skin = vec![false; self.names.len()];
        for m in &self.meshes {
            for &(j, _) in &m.binds {
                skin[j] = true
            }
        }
        if !skin.iter().any(|&v| v)
            && let Ok(skins) = self.doc["skins"].list()
        {
            for s in skins {
                if let Ok(joints) = s["joints"].items() {
                    for j in joints {
                        if let Ok(idx) = j.u()
                            && idx < skin.len()
                        {
                            skin[idx] = true;
                        }
                    }
                }
            }
        }
        let nodes = arr(self.order.iter().map(|&i| {
            let mut row = obj([
                ("id", st(&format!("#{i}"))),
                ("name", st(&self.names[i])),
                (
                    "parent",
                    self.parent[i].map_or(J::Null, |p| st(&format!("#{p}"))),
                ),
                ("skin_joint", J::Bool(skin[i])),
                ("world_rest", nums(ws[i].1.a())),
            ]);
            if skin[i]
                && let Some(h) = hints.get(&i)
            {
                row["axis_hints"] = obj([
                    ("twist", st(h.twist)),
                    ("flexion", st(h.flexion)),
                    ("twist_vec", nums(h.twist_vec)),
                    ("flexion_vec", nums(h.flexion_vec)),
                ]);
            }
            row
        }));
        let clips = Self::summarize_clips(&self.doc, (!self.bin.is_empty()).then_some(self))?;
        let rig_map = crate::rig::HumanoidRigMap::resolve_humanoid(self);
        let mut out = obj([
            ("nodes", nodes),
            ("clips", clips),
            ("primitives", num(self.meshes.len())),
            ("auto_rig", rig_map.to_json(self)),
            ("materials", Self::summarize_materials(&self.doc)),
        ]);
        if with_health {
            let health = crate::mesh_health::analyze_model(self);
            out["mesh_health"] = health.to_json();
        }
        Ok(out)
    }

    fn summarize_materials(doc: &J) -> J {
        let Ok(mats) = doc["materials"].list() else {
            return arr([]);
        };
        arr(mats.iter().enumerate().map(|(i, mat)| {
            let pbr = &mat["pbrMetallicRoughness"];
            let mut row = obj([
                ("index", num(i)),
                ("name", mat["name"].clone()),
                (
                    "has_base_color_texture",
                    J::Bool(pbr["baseColorTexture"] != J::Null),
                ),
                ("alpha_mode", st(mat["alphaMode"].s().unwrap_or("OPAQUE"))),
                ("double_sided", J::Bool(mat["doubleSided"] == J::Bool(true))),
            ]);
            if pbr["baseColorFactor"] != J::Null {
                row["base_color_factor"] = pbr["baseColorFactor"].clone();
            }
            row
        }))
    }

    fn summarize_clips(doc: &J, model_opt: Option<&Self>) -> R<J> {
        let mut clips = vec![];
        for (i, c) in doc["animations"].list()?.iter().enumerate() {
            let id = format!("#{i}");
            let mut duration = 0f64;
            let samplers = c["samplers"].list()?;
            for sampler in samplers {
                if let Ok(acc_i) = sampler["input"].u()
                    && let Ok(acc) = at(&doc["accessors"], acc_i)
                {
                    if let Ok(mx) = acc["max"].items()
                        && let Some(v) = mx.first().and_then(|x| x.f().ok())
                    {
                        duration = duration.max(v);
                    } else if let Some(m) = model_opt
                        && let Ok(t) = m.acc(acc_i, 1)
                    {
                        duration = duration.max(t.n(t.count - 1, 0));
                    }
                }
            }
            clips.push(obj([
                ("id", st(&id)),
                ("name", c["name"].clone()),
                ("duration_s", J::Num(duration)),
                ("channels", num(c["channels"].list()?.len())),
                ("samplers", num(samplers.len())),
            ]));
        }
        Ok(arr(clips))
    }

    fn peek_doc(p: &Path) -> R<(J, Option<(File, u64)>, u64)> {
        let mut f = File::open(p).map_err(|e| format!("{}: {e}", p.display()))?;
        let file_len = f.metadata()?.len();
        if file_len > 128 << 20 {
            return fail("model exceeds 128 MiB");
        }
        let mut header = [0; 20];
        if file_len >= 20 {
            f.read_exact(&mut header)?;
        }
        if file_len >= 20 && &header[..4] == b"glTF" {
            if u32le(&header[4..]) != 2
                || u32le(&header[8..]) as u64 != file_len
                || &header[16..] != b"JSON"
            {
                return fail("invalid GLB header");
            }
            let json_len = u32le(&header[12..]);
            if json_len > (16 << 20) {
                return fail("GLB JSON too large");
            }
            let mut jb = vec![0; json_len];
            f.read_exact(&mut jb)?;
            let doc = parse(&jb)?;
            let bin_info = if 20 + json_len as u64 + 8 <= file_len {
                let mut chunk = [0; 8];
                f.read_exact(&mut chunk)?;
                if &chunk[4..] == b"BIN\0" {
                    Some((f, 20 + json_len as u64 + 8))
                } else {
                    None
                }
            } else {
                None
            };
            Ok((doc, bin_info, file_len))
        } else {
            let doc = parse(&read_file(p, 16 << 20)?)?;
            Ok((doc, None, file_len))
        }
    }

    pub fn inspect_should_fast_path(p: &Path) -> R<bool> {
        let (doc, _, file_len) = Self::peek_doc(p)?;
        if file_len > 512 * 1024 || !doc["images"].list()?.is_empty() {
            return Ok(true);
        }
        let accs = doc["accessors"].list()?;
        let mut total_verts = 0usize;
        let mut total_tris = 0usize;
        for mesh in doc["meshes"].list()? {
            for prim in mesh["primitives"].list()? {
                if let Ok(pi) = prim["attributes"]["POSITION"].u()
                    && let Some(a) = accs.get(pi)
                {
                    let vc = a["count"].opt_u(0)?;
                    total_verts += vc;
                    if let Ok(ii) = prim["indices"].u()
                        && let Some(ia) = accs.get(ii)
                    {
                        total_tris += ia["count"].opt_u(0)? / 3;
                    } else {
                        total_tris += vc / 3;
                    }
                }
            }
        }
        Ok(total_verts > 4096 || total_tris > 8192)
    }

    pub fn inspect_fast(p: &Path, compact: bool) -> R<J> {
        let (doc, mut bin_info, _) = Self::peek_doc(p)?;
        if doc["asset"]["version"].s()? != "2.0" {
            return fail("expected glTF 2.0");
        }
        let ns = doc["nodes"].items()?;
        let mut names = vec![];
        let mut rest = vec![];
        let mut parent = vec![None; ns.len()];
        let mut order = vec![];
        for (i, n) in ns.iter().enumerate() {
            names.push(n["name"].s().unwrap_or("").into());
            let mut t = Tr::default();
            if n["matrix"] != J::Null {
                t = M::from(n["matrix"].numbers()?).decomp();
            } else {
                if n["translation"] != J::Null {
                    t.t = n["translation"].numbers::<3>()?.into();
                }
                if n["rotation"] != J::Null {
                    t.q = Q::from(n["rotation"].numbers()?);
                }
                if n["scale"] != J::Null {
                    t.s = n["scale"].numbers::<3>()?.into();
                }
            }
            rest.push(t);
            for c in n["children"].list()? {
                let idx = c.u()?;
                if parent
                    .get_mut(idx)
                    .ok_or("invalid child")?
                    .replace(i)
                    .is_some()
                {
                    return fail("multiple node parents");
                }
            }
        }
        let mut queue: Vec<_> = (0..ns.len()).filter(|i| parent[*i].is_none()).collect();
        while let Some(i) = queue.pop() {
            order.push(i);
            for c in ns[i]["children"].list()? {
                queue.push(c.u()?);
            }
        }
        if order.len() != ns.len() {
            return fail("cyclic hierarchy");
        }
        let m = Self {
            deps: vec![],
            doc,
            bin: vec![],
            rest,
            names,
            parent,
            order,
            meshes: vec![],
        };
        let ws = m.world(&m.rest);
        let front = facing(&m, &ws, &J::Null)?;
        let hints = m.axis_hints(&ws, front);
        let rig_map = crate::rig::HumanoidRigMap::resolve_humanoid(&m);

        let mut joints = std::collections::BTreeSet::new();
        for s in m.doc["skins"].list()? {
            for j in s["joints"].items()? {
                joints.insert(j.u()?);
            }
        }
        let mut skin_mask = vec![false; m.names.len()];
        for &j in &joints {
            if j < skin_mask.len() {
                skin_mask[j] = true;
            }
        }

        // Fast bounds from POSITION accessor min/max transformed by world[node]
        let accs = m.doc["accessors"].list()?;
        let doc_meshes = m.doc["meshes"].list()?;
        let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        let mut prim_count = 0usize;
        let mut mesh_node_rows = Vec::new();
        for (node, n) in m.doc["nodes"].items()?.iter().enumerate() {
            let Ok(mi) = n["mesh"].u() else { continue };
            let Some(mesh_j) = doc_meshes.get(mi) else {
                continue;
            };
            let prims = mesh_j["primitives"].list()?;
            let mut node_verts = 0usize;
            let mut node_tris = 0usize;
            let mut mat_set = std::collections::BTreeSet::new();
            for prim in prims {
                prim_count += 1;
                if let Ok(mat_i) = prim["material"].u() {
                    mat_set.insert(Some(mat_i));
                } else {
                    mat_set.insert(None);
                }
                if let Ok(pi) = prim["attributes"]["POSITION"].u()
                    && let Some(pa) = accs.get(pi)
                {
                    let vc = pa["count"].opt_u(0)?;
                    node_verts += vc;
                    if let Ok(ii) = prim["indices"].u()
                        && let Some(ia) = accs.get(ii)
                    {
                        node_tris += ia["count"].opt_u(0)? / 3;
                    } else {
                        node_tris += vc / 3;
                    }
                    if let (Ok(amin), Ok(amax)) =
                        (pa["min"].numbers::<3>(), pa["max"].numbers::<3>())
                    {
                        let wm = ws[node];
                        for sx in 0..2 {
                            for sy in 0..2 {
                                for sz in 0..2 {
                                    let c = V(
                                        if sx == 0 { amin[0] } else { amax[0] },
                                        if sy == 0 { amin[1] } else { amax[1] },
                                        if sz == 0 { amin[2] } else { amax[2] },
                                    );
                                    let wp = wm.pt(c).a();
                                    for k in 0..3 {
                                        lo[k] = lo[k].min(wp[k]);
                                        hi[k] = hi[k].max(wp[k]);
                                    }
                                }
                            }
                        }
                    }
                }
            }
            let mut values = mat_set
                .into_iter()
                .map(|mv| mv.map_or(J::Null, num))
                .collect::<Vec<_>>();
            let material = if values.len() == 1 {
                values.pop().unwrap()
            } else {
                arr(values)
            };
            mesh_node_rows.push(obj([
                ("id", st(&format!("#{node}"))),
                ("name", st(&m.names[node])),
                ("verts", num(node_verts)),
                ("tris", num(node_tris)),
                ("material", material),
            ]));
        }
        if !lo[0].is_finite() {
            for &i in &m.order {
                let wp = ws[i].1.a();
                for k in 0..3 {
                    lo[k] = lo[k].min(wp[k]);
                    hi[k] = hi[k].max(wp[k]);
                }
            }
            if !lo[0].is_finite() {
                lo = [0.0; 3];
                hi = [0.0; 3];
            }
        }

        // Clips metadata (using JSON max or quick seek for last float)
        let bvs = m.doc["bufferViews"].list()?;
        let mut clips = Vec::new();
        for (i, c) in m.doc["animations"].list()?.iter().enumerate() {
            let mut duration = 0.0f64;
            let samplers = c["samplers"].list()?;
            for sampler in samplers {
                if let Ok(acc_i) = sampler["input"].u()
                    && let Some(acc) = accs.get(acc_i)
                {
                    if let Ok(mx) = acc["max"].items()
                        && let Some(v) = mx.first().and_then(|x| x.f().ok())
                    {
                        duration = duration.max(v);
                    } else if let (Some((f, bin_start)), Ok(bvi), Ok(cnt)) =
                        (bin_info.as_mut(), acc["bufferView"].u(), acc["count"].u())
                        && cnt > 0
                        && let Some(bv) = bvs.get(bvi)
                        && bv["buffer"].opt_u(0)? == 0
                        && acc["componentType"].opt_u(0)? == 5126
                    {
                        let stride = bv["byteStride"].opt_u(4)?;
                        let off = bv["byteOffset"].opt_u(0)? + acc["byteOffset"].opt_u(0)?;
                        let seek_off = *bin_start + (off + (cnt - 1) * stride) as u64;
                        if f.seek(SeekFrom::Start(seek_off)).is_ok() {
                            let mut buf = [0u8; 4];
                            if f.read_exact(&mut buf).is_ok() {
                                duration = duration.max(f64::from(f32::from_le_bytes(buf)));
                            }
                        }
                    }
                }
            }
            clips.push(obj([
                ("id", st(&format!("#{i}"))),
                ("name", c["name"].clone()),
                ("duration_s", J::Num(duration)),
                ("channels", num(c["channels"].list()?.len())),
                ("samplers", num(samplers.len())),
            ]));
        }

        // Probe image headers without decoding pixels
        let parent_dir = p.parent().unwrap_or_else(|| Path::new("."));
        let mut tex_meta = Vec::new();
        for (idx, img) in m.doc["images"].list()?.iter().enumerate() {
            let mut probed: Option<(&'static str, usize, usize)> = None;
            let mut byte_len = 0usize;
            if let Ok(bvi) = img["bufferView"].u()
                && let Some(bv) = bvs.get(bvi)
            {
                byte_len = bv["byteLength"].opt_u(0)?;
                if let Some((f, bin_start)) = bin_info.as_mut()
                    && bv["buffer"].opt_u(0)? == 0
                {
                    let off = bv["byteOffset"].opt_u(0)?;
                    let read_len = byte_len.min(64 * 1024);
                    let mut hdr_buf = vec![0u8; read_len];
                    if f.seek(SeekFrom::Start(*bin_start + off as u64)).is_ok()
                        && f.read_exact(&mut hdr_buf).is_ok()
                    {
                        probed = crate::img_decode::probe_image_header(&hdr_buf);
                    }
                }
            } else if let Ok(uri_s) = img["uri"].s() {
                if let Some(data_rest) = uri_s.strip_prefix("data:") {
                    if let Some((_, b64)) = data_rest.split_once(',') {
                        let prefix: String = b64
                            .bytes()
                            .filter(|b| !matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
                            .take(4096)
                            .map(char::from)
                            .collect();
                        if let Ok(hdr_buf) = decode_b64_prefix(&prefix) {
                            probed = crate::img_decode::probe_image_header(&hdr_buf);
                        }
                    }
                } else {
                    let ext_p = parent_dir.join(uri_s);
                    if let Ok(mut ef) = File::open(&ext_p) {
                        byte_len = ef.metadata().map(|md| md.len() as usize).unwrap_or(0);
                        let mut hdr_buf = vec![0u8; byte_len.min(64 * 1024)];
                        if ef.read_exact(&mut hdr_buf).is_ok() {
                            probed = crate::img_decode::probe_image_header(&hdr_buf);
                        }
                    }
                }
            }
            let mime = img["mimeType"]
                .s()
                .ok()
                .or_else(|| probed.map(|x| x.0))
                .unwrap_or("unknown");
            let mut row = obj([
                ("index", num(idx)),
                ("mime_type", st(mime)),
                ("byte_length", num(byte_len)),
            ]);
            if let Some((_, iw, ih)) = probed {
                row["width"] = num(iw);
                row["height"] = num(ih);
            }
            tex_meta.push(row);
        }

        let materials_summary = Self::summarize_materials(&m.doc);

        if compact {
            let mut key_bones = obj([]);
            let mut limb_axes = obj([]);
            let match_role = |name: &str, aliases: &[&str]| {
                let n = name.to_lowercase();
                aliases
                    .iter()
                    .any(|a| n.ends_with(a) || n.split(['.', '_', ':', '-']).any(|s| s == *a))
            };
            for &i in &joints {
                let name = m.names.get(i).ok_or("invalid skin joint")?;
                for (role, aliases) in [
                    ("pelvis", &["hips", "pelvis"][..]),
                    ("chest", &["chest", "spine2"]),
                    ("head", &["head", "skull"]),
                    ("hand", &["hand", "wrist"]),
                    ("foot", &["foot", "ankle"]),
                ] {
                    if match_role(name, aliases) {
                        let role = if matches!(role, "hand" | "foot") {
                            match side(name) {
                                Some(true) => format!("{role}.L"),
                                Some(false) => format!("{role}.R"),
                                None => continue,
                            }
                        } else {
                            role.into()
                        };
                        if key_bones[&role] == J::Null {
                            let mut entry = obj([("name", st(name)), ("id", st(&format!("#{i}")))]);
                            if let Some(h) = hints.get(&i) {
                                entry["twist"] = st(h.twist);
                                entry["flexion"] = st(h.flexion);
                            }
                            key_bones[&role] = entry;
                        }
                    }
                }
                for (role, aliases, sided) in [
                    ("pelvis", &["hips", "pelvis"][..], false),
                    ("chest", &["chest", "spine2"][..], false),
                    ("head", &["head", "skull"][..], false),
                    (
                        "upper_arm",
                        &["upperarm", "upper_arm", "shoulder"][..],
                        true,
                    ),
                    ("forearm", &["forearm", "lower_arm", "elbow"][..], true),
                    ("hand", &["hand", "wrist"][..], true),
                    ("thigh", &["thigh", "upleg", "upper_leg"][..], true),
                    ("shin", &["shin", "calf", "lower_leg", "knee"][..], true),
                    ("foot", &["foot", "ankle"][..], true),
                ] {
                    if match_role(name, aliases) {
                        let key = if sided {
                            match side(name) {
                                Some(true) => format!("{role}.L"),
                                Some(false) => format!("{role}.R"),
                                None => continue,
                            }
                        } else {
                            role.into()
                        };
                        if limb_axes[&key] == J::Null
                            && let Some(h) = hints.get(&i)
                        {
                            limb_axes[&key] = obj([
                                ("bone", st(name)),
                                ("id", st(&format!("#{i}"))),
                                ("twist", st(h.twist)),
                                ("flexion", st(h.flexion)),
                            ]);
                        }
                    }
                }
            }
            return Ok(obj([
                ("bounds_min", nums(lo)),
                ("bounds_max", nums(hi)),
                ("height", J::Num(hi[1] - lo[1])),
                ("estimated_front", nums(front.a())),
                ("node_count", num(m.rest.len())),
                ("skin_joint_count", num(joints.len())),
                ("key_bones", key_bones),
                ("limb_axes", limb_axes),
                ("auto_rig", rig_map.to_json(&m)),
                ("mesh_nodes", arr(mesh_node_rows)),
                ("materials", materials_summary),
                ("textures", arr(tex_meta)),
                ("clips", arr(clips)),
                ("fast_path", J::Bool(true)),
            ]));
        }

        let nodes = arr(m.order.iter().map(|&i| {
            let mut row = obj([
                ("id", st(&format!("#{i}"))),
                ("name", st(&m.names[i])),
                (
                    "parent",
                    m.parent[i].map_or(J::Null, |p| st(&format!("#{p}"))),
                ),
                ("skin_joint", J::Bool(skin_mask[i])),
                ("world_rest", nums(ws[i].1.a())),
            ]);
            if skin_mask[i]
                && let Some(h) = hints.get(&i)
            {
                row["axis_hints"] = obj([
                    ("twist", st(h.twist)),
                    ("flexion", st(h.flexion)),
                    ("twist_vec", nums(h.twist_vec)),
                    ("flexion_vec", nums(h.flexion_vec)),
                ]);
            }
            row
        }));
        Ok(obj([
            ("bounds_min", nums(lo)),
            ("bounds_max", nums(hi)),
            ("height", J::Num(hi[1] - lo[1])),
            ("nodes", nodes),
            ("clips", arr(clips)),
            ("primitives", num(prim_count)),
            ("mesh_nodes", arr(mesh_node_rows)),
            ("auto_rig", rig_map.to_json(&m)),
            ("materials", materials_summary),
            ("textures", arr(tex_meta)),
            ("fast_path", J::Bool(true)),
        ]))
    }

    pub fn load(p: &Path) -> R<Self> {
        Self::open(p, true)
    }
    pub fn rig(p: &Path) -> R<Self> {
        Self::open(p, false)
    }
    fn open(p: &Path, mesh: bool) -> R<Self> {
        let mut f = File::open(p).map_err(|e| format!("{}: {e}", p.display()))?;
        if f.metadata()?.len() > 128 << 20 {
            return fail("model exceeds 128 MiB");
        };
        let mut header = [0; 20];
        f.read_exact(&mut header)?;
        let (mut doc, bin) = if &header[..4] == b"glTF" {
            if u32le(&header[4..]) != 2
                || u32le(&header[8..]) as u64 != f.metadata()?.len()
                || &header[16..] != b"JSON"
            {
                return fail("invalid GLB header");
            }
            let mut jb = vec![0; u32le(&header[12..]).min(16 << 20)];
            if jb.len() != u32le(&header[12..]) {
                return fail("GLB JSON too large");
            }
            f.read_exact(&mut jb)?;
            let mut chunk = [0; 8];
            f.read_exact(&mut chunk)?;
            if &chunk[4..] != b"BIN\0" {
                return fail("missing GLB BIN");
            }
            let bin_len = u32le(&chunk);
            if bin_len > (128 << 20) {
                return fail("GLB BIN exceeds 128 MiB");
            }
            let mut bin = vec![0u8; bin_len];
            f.read_exact(&mut bin)?;
            (parse(&jb)?, bin)
        } else {
            (parse(&read_file(p, 16 << 20)?)?, vec![])
        };
        if doc["asset"]["version"].s()? != "2.0" {
            return fail("expected glTF 2.0");
        }
        let (bin, deps) = crate::buffers::pack(&mut doc, bin, p)?;
        if doc["extensionsRequired"]
            .list()?
            .iter()
            .any(|x| x.s().ok() != Some("KHR_mesh_quantization"))
        {
            return fail("unsupported required glTF extension");
        }
        if let J::Arr(a) = &mut doc["buffers"]
            && let J::Obj(b) = &mut a[0]
        {
            b.remove("uri");
        }
        let ns = doc["nodes"].items()?;
        let mut names = vec![];
        let mut rest = vec![];
        let mut parent = vec![None; ns.len()];
        let mut order = vec![];
        for (i, n) in ns.iter().enumerate() {
            names.push(n["name"].s().unwrap_or("").into());
            let mut t = Tr::default();
            if n["matrix"] != J::Null {
                t = M::from(n["matrix"].numbers()?).decomp()
            } else {
                if n["translation"] != J::Null {
                    t.t = n["translation"].numbers::<3>()?.into()
                }
                if n["rotation"] != J::Null {
                    t.q = Q::from(n["rotation"].numbers()?)
                }
                if n["scale"] != J::Null {
                    t.s = n["scale"].numbers::<3>()?.into()
                }
            }
            rest.push(t);
            for c in n["children"].list()? {
                let idx = c.u()?;
                if parent
                    .get_mut(idx)
                    .ok_or("invalid child")?
                    .replace(i)
                    .is_some()
                {
                    return fail("multiple node parents");
                }
            }
        }
        let mut queue: Vec<_> = (0..ns.len()).filter(|i| parent[*i].is_none()).collect();
        while let Some(i) = queue.pop() {
            order.push(i);
            for c in ns[i]["children"].list()? {
                queue.push(c.u()?)
            }
        }
        if order.len() != ns.len() {
            return fail("cyclic hierarchy");
        }
        let mut m = Self {
            deps,
            doc,
            bin,
            rest,
            names,
            parent,
            order,
            meshes: vec![],
        };
        if mesh {
            m.meshes = m.geometry()?;
        }
        Ok(m)
    }
    pub fn id(&self, name: &str) -> R<usize> {
        if let Some(i) = index_ref(name) {
            return if i < self.names.len() {
                Ok(i)
            } else {
                fail("node index out of range")
            };
        }
        let mut it = self
            .names
            .iter()
            .enumerate()
            .filter(|(_, s)| s.as_str() == name);
        let i = it.next().ok_or_else(|| format!("missing bone {name}"))?.0;
        if it.next().is_some() {
            return fail(&format!("ambiguous bone {name}"));
        }
        Ok(i)
    }
    fn acc(&self, i: usize, dim: usize) -> R<Access<'_>> {
        let a = at(&self.doc["accessors"], i)?;
        if a["sparse"] != J::Null {
            return fail("sparse accessor unsupported");
        }
        let v = at(&self.doc["bufferViews"], a["bufferView"].u()?)?;
        let ct = a["componentType"].u()?;
        let size = match ct {
            5120 | 5121 => 1,
            5122 | 5123 => 2,
            5125 | 5126 => 4,
            _ => return fail("bad component type"),
        };
        let dims = match a["type"].s()? {
            "SCALAR" => 1,
            "VEC2" => 2,
            "VEC3" => 3,
            "VEC4" => 4,
            "MAT4" => 16,
            _ => return fail("bad accessor type"),
        };
        if dims != dim {
            return fail("accessor width mismatch");
        }
        let count = a["count"].u()?;
        let step = v["byteStride"].opt_u(dim * size)?;
        let base = v["byteOffset"].opt_u(0)?;
        let view = self
            .bin
            .get(base..base + v["byteLength"].u()?)
            .ok_or("view out of bounds")?;
        let data = view
            .get(a["byteOffset"].opt_u(0)?..)
            .ok_or("accessor offset")?;
        if count == 0
            || step < dim * size
            || (count - 1)
                .checked_mul(step)
                .and_then(|s| s.checked_add(dim * size))
                .is_none_or(|s| s > data.len())
        {
            return fail("accessor out of bounds");
        }
        Ok(Access {
            bytes: data,
            step,
            ct,
            count,
            dim,
            size,
            norm: a["normalized"] == J::Bool(true),
        })
    }
    pub fn attribute(&self, id: usize, count: usize) -> R<(usize, Vec<[f64; 4]>)> {
        let dim = match at(&self.doc["accessors"], id)?["type"].s()? {
            "SCALAR" => 1,
            "VEC2" => 2,
            "VEC3" => 3,
            "VEC4" => 4,
            _ => return fail("unsupported vertex attribute"),
        };
        let a = self.acc(id, dim)?;
        if count != a.count {
            return fail("attribute count mismatch");
        }
        Ok((
            dim,
            (0..count)
                .map(|i| std::array::from_fn(|k| if k < dim { a.n(i, k) } else { 0. }))
                .collect(),
        ))
    }
    fn geometry(&self) -> R<Vec<Mesh>> {
        let mut meshes = vec![];
        let scenes = self.doc["scenes"].list()?;
        let mut visible = vec![scenes.is_empty(); self.rest.len()];
        if !scenes.is_empty() {
            let scene = scenes
                .get(self.doc["scene"].opt_u(0)?)
                .ok_or("invalid default scene")?;
            for node in scene["nodes"].list()? {
                *visible.get_mut(node.u()?).ok_or("invalid scene root")? = true
            }
            for &i in &self.order {
                if let Some(p) = self.parent[i] {
                    visible[i] |= visible[p]
                }
            }
        }
        let mut vertex_count = 0;
        let mut morph_bytes = 0usize;
        for (node, n) in self.doc["nodes"].items()?.iter().enumerate() {
            if !visible[node] || n["mesh"] == J::Null {
                continue;
            }
            let mut binds = vec![];
            if n["skin"] != J::Null {
                let s = at(&self.doc["skins"], n["skin"].u()?)?;
                let bm = if s["inverseBindMatrices"] != J::Null {
                    Some(self.acc(s["inverseBindMatrices"].u()?, 16)?)
                } else {
                    None
                };
                for (i, j) in s["joints"].items()?.iter().enumerate() {
                    let id = j.u()?;
                    if id >= self.rest.len() || bm.as_ref().is_some_and(|a| i >= a.count) {
                        return fail("invalid skin bind");
                    }
                    binds.push((
                        id,
                        bm.as_ref()
                            .map_or(Tr::default().mat(), |a| M::from(a.row(i))),
                    ))
                }
            }
            for p in at(&self.doc["meshes"], n["mesh"].u()?)?["primitives"].items()? {
                let mode = p["mode"].opt_u(4)?;
                let a = &p["attributes"];
                let pos = self.acc(a["POSITION"].u()?, 3)?;
                vertex_count += pos.count;
                if vertex_count > 750_000 {
                    return fail("mesh exceeds 750000 vertex memory budget");
                };
                let verts = (0..pos.count).map(|i| V::from(pos.row(i))).collect();
                let mut weights = if binds.is_empty() {
                    vec![]
                } else {
                    vec![vec![]; pos.count]
                };
                let mut set = 0;
                while !binds.is_empty() && a[&format!("JOINTS_{set}")[..]] != J::Null {
                    let joints = self.acc(a[&format!("JOINTS_{set}")[..]].u()?, 4)?;
                    let w = self.acc(a[&format!("WEIGHTS_{set}")[..]].u()?, 4)?;
                    if joints.count != pos.count || w.count != pos.count {
                        return fail("skin vertex count mismatch");
                    }
                    for (i, ws) in weights.iter_mut().enumerate() {
                        for j in 0..4 {
                            let wt = w.n(i, j);
                            if wt > 0. {
                                let id = joints.n(i, j) as usize;
                                if id >= binds.len() {
                                    return fail("skin joint index");
                                }
                                ws.push((id, wt))
                            }
                        }
                    }
                    set += 1
                }
                if !binds.is_empty() && set == 0 {
                    return fail("missing skin weights");
                }
                let idx = if p["indices"] != J::Null {
                    let ix = self.acc(p["indices"].u()?, 1)?;
                    (0..ix.count)
                        .map(|i| ix.n(i, 0) as usize)
                        .collect::<Vec<_>>()
                } else {
                    (0..pos.count).collect()
                };
                if (mode == 4 && idx.len() % 3 != 0) || idx.iter().any(|i| *i >= pos.count) {
                    return fail("bad triangle indices");
                }
                let material = p["material"].u().ok();
                let double_sided = match material {
                    Some(id) => match &at(&self.doc["materials"], id)?["doubleSided"] {
                        J::Null => false,
                        value => value.flag()?,
                    },
                    None => false,
                };
                let uv = a
                    .obj()?
                    .iter()
                    .filter_map(|(key, value)| {
                        Some((
                            key.strip_prefix("TEXCOORD_")?.parse().ok()?,
                            value.u().ok()?,
                        ))
                    })
                    .collect();
                let normals = if let Ok(id) = a["NORMAL"].u() {
                    let n = self.acc(id, 3)?;
                    if n.count != pos.count {
                        return fail("NORMAL count mismatch");
                    }
                    (0..n.count).map(|i| V::from(n.row(i))).collect()
                } else {
                    vec![]
                };
                let colors = if let Ok(id) = a["COLOR_0"].u() {
                    let c_acc_j = at(&self.doc["accessors"], id)?;
                    let dim = match c_acc_j["type"].s().unwrap_or("") {
                        "VEC3" => 3,
                        "VEC4" => 4,
                        _ => return fail("COLOR_0 must be VEC3 or VEC4"),
                    };
                    let mut c = self.acc(id, dim)?;
                    if matches!(c.ct, 5120 | 5121 | 5122 | 5123) {
                        c.norm = true;
                    }
                    if c.count != pos.count {
                        return fail("COLOR_0 count mismatch");
                    }
                    (0..c.count)
                        .map(|i| {
                            let r = c.n(i, 0).clamp(0.0, 1.0) as f32;
                            let g = c.n(i, 1).clamp(0.0, 1.0) as f32;
                            let b = c.n(i, 2).clamp(0.0, 1.0) as f32;
                            let al = if dim == 4 {
                                c.n(i, 3).clamp(0.0, 1.0) as f32
                            } else {
                                1.0
                            };
                            [r, g, b, al]
                        })
                        .collect()
                } else {
                    vec![]
                };
                let shell_mask = if let Ok(id) = a["_SHELL_MASK"].u() {
                    let sm = self.acc(id, 4)?;
                    if sm.count != pos.count {
                        return fail("_SHELL_MASK count mismatch");
                    }
                    (0..sm.count)
                        .map(|i| {
                            let r = sm.row::<4>(i);
                            [r[0] as f32, r[1] as f32, r[2] as f32, r[3] as f32]
                        })
                        .collect()
                } else {
                    vec![]
                };
                let targets = p["targets"]
                    .list()?
                    .iter()
                    .map(|t| {
                        let mut delta = |key: &str| -> R<Vec<V>> {
                            if t[key] == J::Null {
                                return Ok(vec![]);
                            }
                            let a = self.acc(t[key].u()?, 3)?;
                            if a.count != pos.count {
                                return fail("morph target count mismatch");
                            }
                            morph_bytes =
                                morph_bytes.saturating_add(a.count * std::mem::size_of::<V>());
                            if morph_bytes > 96 << 20 {
                                return fail("decoded morph targets exceed 96 MiB");
                            }
                            Ok((0..a.count).map(|i| V::from(a.row(i))).collect())
                        };
                        Ok((delta("POSITION")?, delta("NORMAL")?))
                    })
                    .collect::<R<Vec<_>>>()?;
                let defaults = self.morph_defaults(node)?;
                if defaults.len() != targets.len() {
                    return fail("inconsistent morph target counts");
                }
                meshes.push(Mesh {
                    targets,
                    defaults,
                    normals,
                    colors,
                    shell_mask,
                    material,
                    double_sided,
                    uv,
                    node,
                    verts,
                    weights,
                    binds: binds.clone(),
                    triangles: match mode {
                        4 => idx
                            .as_chunks::<3>()
                            .0
                            .iter()
                            .map(|v| [v[0], v[1], v[2]])
                            .collect(),
                        5 => idx
                            .windows(3)
                            .enumerate()
                            .map(|(i, v)| {
                                if i % 2 == 0 {
                                    [v[0], v[1], v[2]]
                                } else {
                                    [v[1], v[0], v[2]]
                                }
                            })
                            .collect(),
                        6 => (2..idx.len())
                            .map(|i| [idx[0], idx[i - 1], idx[i]])
                            .collect(),
                        _ => return fail("non-triangle primitive"),
                    },
                });
                let mesh = meshes.last_mut().unwrap();
                if mesh.normals.is_empty() {
                    mesh.normals = vec![V::default(); pos.count];
                    for &[a, b, c] in &mesh.triangles {
                        let n =
                            (mesh.verts[b] - mesh.verts[a]).cross(mesh.verts[c] - mesh.verts[a]);
                        for i in [a, b, c] {
                            mesh.normals[i] = mesh.normals[i] + n
                        }
                    }
                    for n in &mut mesh.normals {
                        *n = n.unit()
                    }
                }
            }
        }
        Ok(meshes)
    }
    pub fn uv(&self, id: usize, n: usize) -> R<Vec<[f64; 2]>> {
        let a = self.acc(id, 2)?;
        if a.count != n {
            return fail("UV count differs from positions");
        }
        Ok((0..n).map(|i| a.row(i)).collect())
    }
    pub fn morph_defaults(&self, node: usize) -> R<Vec<f64>> {
        let n = at(&self.doc["nodes"], node)?;
        let mesh = at(&self.doc["meshes"], n["mesh"].u()?)?;
        let count = mesh["primitives"].items()?.first().ok_or("empty mesh")?["targets"]
            .list()?
            .len();
        let weights = if n["weights"] != J::Null {
            &n["weights"]
        } else {
            &mesh["weights"]
        };
        if *weights == J::Null {
            return Ok(vec![0.; count]);
        }
        if weights.items()?.len() != count {
            return fail("morph weight count mismatch");
        }
        weights.items()?.iter().map(J::f).collect()
    }
    pub fn world(&self, pose: &[Tr]) -> World {
        let mut w = vec![Tr::default().mat(); pose.len()];
        for &i in &self.order {
            let m = pose[i].mat();
            w[i] = self.parent[i].map_or(m, |p| w[p].mul(m))
        }
        World {
            nodes: w,
            ..Default::default()
        }
    }
    pub fn animation(&self, name: &str) -> R<&J> {
        if name == "@rest" {
            return Ok(&J::Null);
        }
        let list = self.doc["animations"].list()?;
        let a = if let Some(i) = index_ref(name) {
            list.get(i).ok_or("clip index out of range")?
        } else {
            let mut hits = list.iter().filter(|a| a["name"].s().ok() == Some(name));
            let a = hits.next().ok_or_else(|| format!("missing clip {name}"))?;
            if hits.next().is_some() {
                return fail("duplicate clip name, use #index");
            }
            a
        };
        Ok(a)
    }
    pub fn clip(&self, name: &str) -> R<Clip> {
        if name == "@rest" {
            return Ok(Clip {
                channels: vec![],
                qa: J::Null,
                duration: 0.,
            });
        }
        let a = self.animation(name)?;
        let mut channels = vec![];
        let mut duration: f64 = 0.;
        for c in a["channels"].items()? {
            let sampler = at(&a["samplers"], c["sampler"].u()?)?;
            let path = match c["target"]["path"].s()? {
                "rotation" => PathKind::Rot,
                "translation" => PathKind::Pos,
                "scale" => PathKind::Scale,
                "weights" => PathKind::Weight(0),
                _ => return fail("unsupported animation target"),
            };
            let node = c["target"]["node"].u()?;
            if node >= self.rest.len() {
                return fail("invalid target node");
            }
            let mode = match sampler["interpolation"].s().unwrap_or("LINEAR") {
                "LINEAR" => Mode::Linear,
                "STEP" => Mode::Step,
                "CUBICSPLINE" => Mode::Cubic,
                _ => return fail("unsupported interpolation"),
            };
            let input = self.acc(sampler["input"].u()?, 1)?;
            let output = self.acc(
                sampler["output"].u()?,
                match path {
                    PathKind::Rot => 4,
                    PathKind::Weight(_) => 1,
                    _ => 3,
                },
            )?;
            let times: Vec<_> = (0..input.count).map(|i| input.n(i, 0)).collect();
            let width = if matches!(path, PathKind::Weight(_)) {
                self.morph_defaults(node)?.len()
            } else {
                1
            };
            if width == 0
                || times.is_empty()
                || times.iter().any(|t| !t.is_finite())
                || times.windows(2).any(|v| v[1] <= v[0])
                || output.count != width * times.len() * if mode == Mode::Cubic { 3 } else { 1 }
            {
                return fail("invalid keyframes");
            }
            duration = duration.max(*times.last().unwrap());
            for k in 0..width {
                channels.push(Channel {
                    node,
                    path: if matches!(path, PathKind::Weight(_)) {
                        PathKind::Weight(k)
                    } else {
                        path
                    },
                    mode,
                    times: times.clone(),
                    values: (k..output.count)
                        .step_by(width)
                        .map(|i| {
                            std::array::from_fn(
                                |c| if c < output.dim { output.n(i, c) } else { 0. },
                            )
                        })
                        .collect(),
                })
            }
        }
        Ok(Clip {
            channels,
            duration,
            qa: a["extras"]["formframe_qa"].clone(),
        })
    }
}
impl Mesh {
    pub fn winding(&self, world: &World) -> f64 {
        if self.binds.is_empty() {
            return world[self.node].winding();
        }
        // Skinning ignores the mesh node. A reflection shared by the joint palette mirrors the primitive.
        if self
            .binds
            .iter()
            .all(|&(joint, bind)| world[joint].winding() * bind.winding() < 0.)
        {
            -1.
        } else {
            1.
        }
    }
    fn morphed(&self, w: &World, i: usize, normal: bool) -> V {
        let mut v = if normal {
            self.normals[i]
        } else {
            self.verts[i]
        };
        for ((pos, n), &weight) in self
            .targets
            .iter()
            .zip(w.morph.get(&self.node).unwrap_or(&self.defaults))
        {
            if let Some(d) = if normal { n.get(i) } else { pos.get(i) } {
                v = v + *d * weight
            }
        }
        v
    }

    pub fn skin_normals(&self, w: &World) -> Vec<V> {
        if self.binds.is_empty() {
            return self
                .normals
                .iter()
                .enumerate()
                .map(|(i, _)| w[self.node].normal(self.morphed(w, i, true)))
                .collect();
        }
        let palette: Vec<_> = self.binds.iter().map(|(i, b)| w[*i].mul(*b)).collect();
        self.normals
            .iter()
            .zip(&self.weights)
            .enumerate()
            .map(|(i, (_, weights))| {
                let n = self.morphed(w, i, true);
                if weights.is_empty() {
                    w[self.node].normal(n)
                } else {
                    let mut cols = [V::default(); 3];
                    for &(j, weight) in weights {
                        for (a, b) in cols.iter_mut().zip(palette[j].0) {
                            *a = *a + b * weight
                        }
                    }
                    M(cols, V::default()).normal(n)
                }
            })
            .collect()
    }
    pub fn skin(&self, w: &World) -> Vec<V> {
        self.skin_samples(w, 1)
    }
    pub fn skin_into(&self, w: &World, out: &mut Vec<V>) {
        out.clear();
        out.reserve(self.verts.len());
        if self.binds.is_empty() || self.weights.is_empty() {
            let xf = w[self.node];
            if self.targets.is_empty() {
                for &v in &self.verts {
                    out.push(xf.pt(v));
                }
            } else {
                for i in 0..self.verts.len() {
                    out.push(xf.pt(self.morphed(w, i, false)));
                }
            }
            return;
        }
        let palette: Vec<_> = self.binds.iter().map(|(i, b)| w[*i].mul(*b)).collect();
        let node_xf = w[self.node];
        for i in 0..self.verts.len() {
            let v = if self.targets.is_empty() {
                self.verts[i]
            } else {
                self.morphed(w, i, false)
            };
            let ws = self.weights.get(i).map(Vec::as_slice).unwrap_or_default();
            if ws.is_empty() {
                out.push(node_xf.pt(v));
                continue;
            }
            let (mut p, mut sum) = (V::default(), 0.0);
            for &(j, k) in ws {
                if let Some(m) = palette.get(j) {
                    p = p + m.pt(v) * k;
                    sum += k;
                }
            }
            out.push(if sum > 1e-12 {
                p * (1.0 / sum)
            } else {
                node_xf.pt(v)
            });
        }
    }
    pub fn skin_samples(&self, w: &World, stride: usize) -> Vec<V> {
        self.skin_indices(w, (0..self.verts.len()).step_by(stride))
    }
    pub(crate) fn skin_indices(&self, w: &World, indices: impl Iterator<Item = usize>) -> Vec<V> {
        let palette: Vec<_> = self.binds.iter().map(|(i, b)| w[*i].mul(*b)).collect();
        indices
            .map(|i| {
                let v = self.morphed(w, i, false);
                let ws = self.weights.get(i).map(Vec::as_slice).unwrap_or_default();
                if palette.is_empty() || ws.is_empty() {
                    return w[self.node].pt(v);
                }
                let (mut p, mut sum) = (V::default(), 0.);
                for &(j, k) in ws {
                    p = p + palette[j].pt(v) * k;
                    sum += k;
                }
                p * (1. / sum)
            })
            .collect()
    }
}
#[derive(Clone, Copy, PartialEq)]
enum PathKind {
    Weight(usize),
    Pos,
    Rot,
    Scale,
}
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Linear,
    Step,
    Cubic,
}
struct Channel {
    node: usize,
    path: PathKind,
    mode: Mode,
    times: Vec<f64>,
    values: Vec<[f64; 4]>,
}
pub struct Clip {
    pub qa: J,
    channels: Vec<Channel>,
    pub duration: f64,
}
impl Channel {
    fn sample(&self, t: f64) -> [f64; 4] {
        let c = self;
        let hi = c.times.partition_point(|v| *v <= t).min(c.times.len() - 1);
        let lo = if t >= c.times[hi] {
            hi
        } else {
            hi.saturating_sub(1)
        };
        let dt = c.times[hi] - c.times[lo];
        let u = if dt > 0. {
            ((t - c.times[lo]) / dt).clamp(0., 1.)
        } else {
            0.
        };
        let a = c.values[lo];
        let b = c.values[hi];
        match c.mode {
            Mode::Step => a,
            Mode::Linear if c.path == PathKind::Rot => Q::from(a).slerp(Q::from(b), u).a(),
            Mode::Linear => std::array::from_fn(|k| a[k] + u * (b[k] - a[k])),
            Mode::Cubic => std::array::from_fn(|k| {
                let a = c.values[lo * 3 + 1][k];
                let b = c.values[hi * 3 + 1][k];
                let l = a + dt * c.values[lo * 3 + 2][k] / 3.;
                let r = b - dt * c.values[hi * 3][k] / 3.;
                let v = 1. - u;
                v * v * v * a + 3. * v * v * u * l + 3. * v * u * u * r + u * u * u * b
            }),
        }
    }
}
impl Clip {
    pub(crate) fn freeze(&mut self, t: f64) {
        for channel in &mut self.channels {
            let value = channel.sample(t);
            channel.values = vec![value];
            channel.times = vec![0.];
            channel.mode = Mode::Step;
        }
    }
    pub fn weights(&self, node: usize, t: f64, defaults: &[f64]) -> Vec<f64> {
        let mut ws = defaults.to_vec();
        for c in &self.channels {
            if c.node == node
                && let PathKind::Weight(k) = c.path
            {
                ws[k] = c.sample(t)[0];
            }
        }
        ws
    }
    pub fn world(&self, m: &Model, t: f64) -> World {
        self.world_pose(m, t, &self.pose(m, t))
    }
    pub fn world_pose(&self, m: &Model, t: f64, p: &[Tr]) -> World {
        let mut w = m.world(p);
        for mesh in &m.meshes {
            if !mesh.targets.is_empty() {
                w.morph
                    .entry(mesh.node)
                    .or_insert_with(|| self.weights(mesh.node, t, &mesh.defaults));
            }
        }
        w
    }
    pub fn pose(&self, m: &Model, t: f64) -> Vec<Tr> {
        let mut p = m.rest.clone();
        for c in &self.channels {
            if matches!(c.path, PathKind::Weight(_)) {
                continue;
            }
            let v = c.sample(t);
            let val = V(v[0], v[1], v[2]);
            match c.path {
                PathKind::Weight(_) => {}
                PathKind::Rot => p[c.node].q = Q::from(v),
                PathKind::Pos => p[c.node].t = val,
                PathKind::Scale => p[c.node].s = val,
            }
        }
        p
    }
}
pub fn export(
    m: &Model,
    clip: &str,
    fps: f64,
    poses: &[Vec<Tr>],
    cubic: bool,
    dst: &Path,
    keep_static_bones: bool,
) -> R<()> {
    export_animation(
        m,
        clip,
        fps,
        poses,
        cubic,
        dst,
        AnimationOptions {
            keep_static_bones,
            ..Default::default()
        },
    )
    .map(|_| ())
}

#[derive(Default)]
pub struct AnimationOptions<'a> {
    pub keep_static_bones: bool,
    pub morph: std::collections::BTreeMap<usize, Vec<f32>>,
    pub qa: Option<&'a J>,
    pub events: Option<&'a J>,
    pub tolerance: Option<(f64, f64)>,
    pub source: Option<&'a J>,
}
pub fn export_animation(
    m: &Model,
    clip: &str,
    fps: f64,
    poses: &[Vec<Tr>],
    cubic: bool,
    dst: &Path,
    options: AnimationOptions<'_>,
) -> R<(usize, usize)> {
    crate::tx::validate_pose_integrity(m, poses)?;
    let AnimationOptions {
        qa,
        events,
        tolerance,
        source,
        morph,
        keep_static_bones,
    } = options;
    let mut joints = std::collections::BTreeSet::new();
    if keep_static_bones {
        for skin in m.doc["skins"].list()? {
            for joint in skin["joints"].items()? {
                joints.insert(joint.u()?);
            }
        }
    }
    let qa = qa.unwrap_or(&J::Null);
    let events = events.unwrap_or(&J::Null);
    let (mut before, mut after) = (0, 0);
    let mut doc = m.doc.clone();
    if doc["images"]
        .list()?
        .iter()
        .any(|i| i["uri"].s().is_ok_and(|u| !u.starts_with("data:")))
    {
        return fail("export requires embedded images");
    }
    let mut extra = vec![];
    let base = m.bin.len().next_multiple_of(4);
    let mut add = |vs: &[f32], dim: usize, kind: &str, time: bool| -> R<usize> {
        let offset = base + extra.len();
        for v in vs {
            if !v.is_finite() {
                return fail("nonfinite output transform");
            }
            extra.extend(v.to_le_bytes())
        }
        let view = doc["bufferViews"].push(obj([
            ("buffer", num(0)),
            ("byteOffset", num(offset)),
            ("byteLength", num(vs.len() * 4)),
        ]))?;
        let mut a = obj([
            ("bufferView", num(view)),
            ("componentType", num(5126)),
            ("count", num(vs.len() / dim)),
            ("type", st(kind)),
        ]);
        if time {
            a["min"] = nums([0.]);
            a["max"] = nums([*vs.last().unwrap() as f64])
        }
        doc["accessors"].push(a)
    };
    let ts = (0..poses.len())
        .map(|i| (i as f64 / fps) as f32)
        .collect::<Vec<_>>();
    let mut time_inputs = std::collections::BTreeMap::new();
    let mut channels = arr([]);
    let mut samplers = arr([]);
    for n in 0..m.rest.len() {
        for (kind, dim) in [("translation", 3), ("rotation", 4), ("scale", 3)] {
            let values = |t: &Tr| match kind {
                "rotation" => t.q.a(),
                "translation" => [t.t.0, t.t.1, t.t.2, 0.],
                _ => [t.s.0, t.s.1, t.s.2, 0.],
            };
            let rest = values(&m.rest[n]);
            let mut keys = vec![];
            let mut prev = rest;
            for p in poses {
                let mut v = values(&p[n]);
                if kind == "rotation" && (0..4).map(|k| prev[k] * v[k]).sum::<f64>() < 0. {
                    v = v.map(|x| -x)
                }
                prev = v;
                keys.push(v)
            }
            let at_rest = keys
                .iter()
                .all(|v| (0..dim).all(|k| (rest[k] - v[k]).abs() < 1e-9));
            let cubic = cubic && !at_rest;
            let kept = if at_rest {
                if !joints.contains(&n)
                    || !(kind == "rotation"
                        || kind == "translation"
                            && !std::iter::successors(m.parent[n], |p| m.parent[*p])
                                .any(|p| joints.contains(&p)))
                {
                    continue;
                }
                keys.fill(rest);
                if keys.len() == 1 {
                    vec![0]
                } else {
                    vec![0, keys.len() - 1]
                }
            } else if let Some((deg, m)) = tolerance {
                reduce(
                    &keys,
                    kind,
                    cubic,
                    if kind == "rotation" {
                        deg
                    } else if kind == "translation" {
                        m
                    } else {
                        0.
                    },
                )
            } else {
                (0..keys.len()).collect()
            };
            before += keys.len();
            after += kept.len();
            let ti = if let Some(&id) = time_inputs.get(&kept) {
                id
            } else {
                let id = add(
                    &kept.iter().map(|&i| ts[i]).collect::<Vec<_>>(),
                    1,
                    "SCALAR",
                    true,
                )?;
                time_inputs.insert(kept.clone(), id);
                id
            };
            let mut data = vec![];
            for &i in &kept {
                let v = &keys[i];
                let a = i.saturating_sub(1);
                let b = (i + 1).min(keys.len() - 1);
                let tangent = std::array::from_fn::<_, 4, _>(|k| {
                    ((keys[b][k] - keys[a][k]) * fps / (b - a).max(1) as f64) as f32
                });
                if cubic {
                    data.extend_from_slice(&tangent[..dim])
                }
                data.extend(v[..dim].iter().map(|x| *x as f32));
                if cubic {
                    data.extend_from_slice(&tangent[..dim])
                }
            }
            let out = add(&data, dim, if dim == 4 { "VEC4" } else { "VEC3" }, false)?;
            let sid = samplers.push(obj([
                ("input", num(ti)),
                ("output", num(out)),
                (
                    "interpolation",
                    st(if cubic { "CUBICSPLINE" } else { "LINEAR" }),
                ),
            ]))?;
            channels.push(obj([
                ("sampler", num(sid)),
                ("target", obj([("node", num(n)), ("path", st(kind))])),
            ]))?;
        }
    }
    for (&node, data) in &morph {
        let ti = add(&ts, 1, "SCALAR", true)?;
        let out = add(data, 1, "SCALAR", false)?;
        let sid = samplers.push(obj([("input", num(ti)), ("output", num(out))]))?;
        channels.push(obj([
            ("sampler", num(sid)),
            (
                "target",
                obj([("node", num(node)), ("path", st("weights"))]),
            ),
        ]))?;
        before += ts.len();
        after += ts.len();
    }
    if channels.items()?.is_empty() {
        let indices: Vec<_> = if tolerance.is_some() && poses.len() > 2 {
            vec![0, poses.len() - 1]
        } else {
            (0..poses.len()).collect()
        };
        let ti = add(
            &indices.iter().map(|&i| ts[i]).collect::<Vec<_>>(),
            1,
            "SCALAR",
            true,
        )?;
        before += poses.len();
        after += indices.len();
        let v = indices
            .iter()
            .flat_map(|&i| poses[i][0].q.a().map(|x| x as f32))
            .collect::<Vec<_>>();
        let out = add(&v, 4, "VEC4", false)?;
        samplers.push(obj([("input", num(ti)), ("output", num(out))]))?;
        channels.push(obj([
            ("sampler", num(0)),
            ("target", obj([("node", num(0)), ("path", st("rotation"))])),
        ]))?;
    }
    if let Some(src) = source {
        for c in src["channels"]
            .list()?
            .iter()
            .filter(|c| c["target"]["path"].s().ok() == Some("weights"))
        {
            if morph.contains_key(&c["target"]["node"].u()?) {
                continue;
            }
            let mut c = c.clone();
            c["sampler"] = num(samplers.push(src["samplers"].items()?[c["sampler"].u()?].clone())?);
            channels.push(c)?;
        }
    }
    // Animated nodes must use TRS, including matrix-authored nodes.
    if let J::Arr(nodes) = &mut doc["nodes"] {
        for c in channels.items()? {
            let i = c["target"]["node"].u()?;
            if let J::Obj(ref mut props) = nodes[i]
                && props.remove("matrix").is_some()
            {
                props.insert("translation".into(), nums(m.rest[i].t.a()));
                props.insert("rotation".into(), nums(m.rest[i].q.a()));
                props.insert("scale".into(), nums(m.rest[i].s.a()));
            }
        }
    }
    let mut anim = obj([
        ("name", st(clip)),
        ("samplers", samplers),
        ("channels", channels),
    ]);
    if let Some(src) = source
        && src["extras"] != J::Null
    {
        anim["extras"] = src["extras"].clone();
    }
    if (*qa != J::Null || *events != J::Null) && !matches!(anim["extras"], J::Obj(_)) {
        anim["extras"] = obj([]);
    }
    if *qa != J::Null {
        anim["extras"]["formframe_qa"] = qa.clone();
    }
    if *events != J::Null {
        anim["extras"]["formframe_events"] = events.clone();
    }
    if let J::Arr(v) = &mut doc["animations"] {
        v.retain(|a| a["name"].s().ok() != Some(clip))
    }
    doc["animations"].push(anim)?;
    let f = write_glb(doc, &m.bin, &extra, dst)?;
    let saved = Model::load(&f.tmp)?;
    let animation = saved.clip(clip)?;
    for (frame, expected) in poses.iter().enumerate() {
        let decoded = animation.pose(&saved, frame as f64 / fps);
        for (want, got) in expected.iter().zip(decoded) {
            let bad = |a: V, b: V| (a - b).len() > 2e-5 * (1. + a.len());
            let (deg, meters) = tolerance.unwrap_or_default();
            if (want.t - got.t).len() > meters + 2e-5 * (1. + want.t.len())
                || bad(want.s, got.s)
                || (if tolerance.is_some() {
                    2. * want.q.dot(got.q).abs().min(1.).acos().to_degrees() > deg + 0.001
                } else {
                    1. - want.q.dot(got.q).abs() > 2e-6
                })
            {
                return fail(&format!("GLB round-trip mismatch at frame {frame}"));
            }
        }
        crate::tick()?
    }
    f.finish()?;
    Ok((before, after))
}

fn write_glb_inner(mut doc: J, bin: &[u8], extra: &[u8], mut f: crate::Output) -> R<crate::Output> {
    let base = bin.len().next_multiple_of(4);
    if let J::Arr(a) = &mut doc["buffers"] {
        a[0]["byteLength"] = num(base + extra.len())
    }
    let mut j = doc.dump().into_bytes();
    j.resize(j.len().next_multiple_of(4), b' ');
    let sz = base + extra.len();
    let le = |n: usize| (n as u32).to_le_bytes();
    for part in [
        &b"glTF"[..],
        &le(2),
        &le(28 + j.len() + sz),
        &le(j.len()),
        b"JSON",
        &j,
        &le(sz),
        b"BIN\0",
        bin,
        &[0; 3][..base - bin.len()],
        extra,
    ] {
        f.file.write_all(part)?
    }
    f.file.flush()?;
    drop(doc);
    drop(j);
    Ok(f)
}

pub fn write_glb(doc: J, bin: &[u8], extra: &[u8], dst: &Path) -> R<crate::Output> {
    write_glb_inner(doc, bin, extra, crate::Output::new(dst)?)
}

pub fn write_glb_replace(doc: J, bin: &[u8], extra: &[u8], dst: &Path) -> R<crate::Output> {
    write_glb_inner(doc, bin, extra, crate::Output::staged_replace(dst, "part")?)
}

pub fn bounds(points: &[Vec<V>]) -> R<(V, V)> {
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for p in points.iter().flatten() {
        for (i, v) in p.a().into_iter().enumerate() {
            lo[i] = lo[i].min(v);
            hi[i] = hi[i].max(v)
        }
    }
    if !lo[0].is_finite() {
        return fail("model has no drawable geometry");
    }
    Ok((lo.into(), hi.into()))
}
pub fn facing(m: &Model, w: &World, j: &J) -> R<V> {
    if j["front"] != J::Null {
        let v: V = j["front"].numbers::<3>()?.into();
        if v.1.abs() > 1e-6 || v.len() < 1e-8 {
            return fail("front must be a horizontal vector");
        }
        return Ok(v.unit());
    }
    let mut toes = V::default();
    let mut heads = vec![];
    let mut hips = vec![];
    for (i, name) in m.names.iter().enumerate() {
        let n = name.to_ascii_lowercase();
        if n.contains("toe")
            && let Some(p) = std::iter::successors(m.parent[i], |p| m.parent[*p]).find(|&k| {
                let s = m.names[k].to_lowercase();
                s.contains("foot") || s.contains("paw") || s.contains("ankle")
            })
        {
            let d = w[i].1 - w[p].1;
            toes = toes + V(d.0, 0., d.2).unit()
        }
        if n.contains("head") || n.contains("skull") {
            heads.push(i)
        }
        if n.contains("pelv") || n.contains("hips") {
            hips.push(i)
        }
    }
    if toes.len() > 0.5 {
        return Ok(toes.unit());
    }
    if let (Some(&a), Some(&b)) = (heads.first(), hips.first()) {
        let d = w[a].1 - w[b].1;
        let h = V(d.0, 0., d.2);
        if h.len() > 0.35 * d.len().max(1e-8) {
            return Ok(h.unit());
        }
    }
    Ok(V(0., 0., 1.))
}
fn decode_b64_prefix(enc: &str) -> R<Vec<u8>> {
    let mut out = Vec::with_capacity(enc.len() * 3 / 4);
    let (mut bits, mut carry) = (0, 0u32);
    for c in enc.bytes() {
        let n = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ => return fail("bad base64 data"),
        };
        carry = (carry << 6) | u32::from(n);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((carry >> bits) as u8);
        }
    }
    Ok(out)
}

pub fn side(name: &str) -> Option<bool> {
    let n = name.to_lowercase();
    let tokens: Vec<_> = n
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect();
    if n.contains("left") || tokens.contains(&"l") || tokens.contains(&"lf") {
        Some(true)
    } else if n.contains("right") || tokens.contains(&"r") || tokens.contains(&"rt") {
        Some(false)
    } else {
        None
    }
}
// Split failed intervals in half to bound the number of sample comparisons.
pub(crate) fn reduce(keys: &[[f64; 4]], kind: &str, cubic: bool, tol: f64) -> Vec<usize> {
    let last = keys.len() - 1;
    let mut keep = vec![false; keys.len()];
    keep[0] = true;
    keep[last] = true;
    let mut spans = vec![(0, last)];
    while let Some((a, b)) = spans.pop() {
        let error = |i: usize| {
            let u = (i - a) as f64 / (b - a) as f64;
            let v = if cubic {
                let slope = |i: usize, k: usize| {
                    let (lo, hi) = (i.saturating_sub(1), (i + 1).min(last));
                    (keys[hi][k] - keys[lo][k]) / (hi - lo).max(1) as f64
                };
                let h = (b - a) as f64;
                std::array::from_fn(|k| {
                    (1. - u) * (1. - u) * ((1. + 2. * u) * keys[a][k] + u * h * slope(a, k))
                        + u * u * ((3. - 2. * u) * keys[b][k] + (u - 1.) * h * slope(b, k))
                })
            } else if kind == "rotation" {
                Q::from(keys[a]).slerp(Q::from(keys[b]), u).a()
            } else {
                std::array::from_fn(|k| keys[a][k] + u * (keys[b][k] - keys[a][k]))
            };
            if kind == "rotation" {
                2. * Q::from(v)
                    .dot(Q::from(keys[i]))
                    .abs()
                    .min(1.)
                    .acos()
                    .to_degrees()
            } else {
                V(v[0] - keys[i][0], v[1] - keys[i][1], v[2] - keys[i][2]).len()
            }
        };
        if (a + 1..b).any(|i| error(i) > tol) {
            let mid = a + (b - a) / 2;
            keep[mid] = true;
            spans.extend([(a, mid), (mid, b)]);
        }
    }
    keep.iter()
        .enumerate()
        .filter_map(|(i, &k)| k.then_some(i))
        .collect()
}
