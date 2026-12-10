use crate::buffers::read_file;
use crate::model::{Model, at, bounds, facing, side, u32le};
use crate::{R, fail, json::*, math::*};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
};
impl Model {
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
            if 20 + json_len as u64 > file_len {
                return fail(&format!(
                    "invalid GLB: JSON chunk of {json_len} B, {} B in the file",
                    file_len - 20
                ));
            }
            // the fast path reads only the JSON chunk
            Self::check_load_budget(p, json_len as u64, json_len as u64)?;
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
            Self::check_load_budget(p, file_len, file_len)?;
            let doc = parse(&read_file(p, file_len)?)?;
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
