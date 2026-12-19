use crate::body::{Body, Plan};
use crate::buffers::read_file;
use crate::model::{AxisHint, Model, at, bounds, facing, u32le};
use crate::{R, fail, json::*, math::*};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
};

type BinChunk = (File, u64);

impl Model {
    pub fn compact(&self, rig_roles: &J) -> R<J> {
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
        let body = Body::resolve(self, rig_roles, "rig_roles")?;
        let (bones, limb_axes) = role_axes(self, &body, &hints);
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
        let mut out = obj([
            ("bounds_min", nums(lo.a())),
            ("bounds_max", nums(hi.a())),
            ("height", J::Num(hi.1 - lo.1)),
            ("estimated_front", nums(front.a())),
            ("node_count", num(self.rest.len())),
            ("skin_joint_count", num(joints.len())),
            ("key_bones", bones),
            ("limb_axes", limb_axes),
            ("auto_rig", body.auto_rig_json(self)),
            ("body", body.summary(self)),
            ("mesh_nodes", meshes),
            ("clips", arr(clips)),
        ]);
        if let Some(warnings) = crate::mesh_health::analyze_model(self).compact_warnings_json() {
            out["mesh_health_warnings"] = warnings;
        }
        let has_health_warn = out["mesh_health_warnings"] != J::Null;
        attach_model_affordances(
            &self.doc,
            &self.names,
            joints.len(),
            has_health_warn,
            &mut out,
        );
        Ok(out)
    }
    pub fn inspect(&self, rig_roles: &J) -> R<J> {
        self.inspect_inner(true, rig_roles)
    }
    pub fn inspect_lightweight(&self, compact: bool, rig_roles: &J) -> R<J> {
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
            let body = Body::resolve(self, rig_roles, "rig_roles")?;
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
            let mut out = obj([
                ("bounds_min", nums(lo.a())),
                ("bounds_max", nums(hi.a())),
                ("height", J::Num(hi.1 - lo.1)),
                ("estimated_front", nums(front.a())),
                ("node_count", num(self.rest.len())),
                ("skin_joint_count", num(joints.len())),
                ("auto_rig", body.auto_rig_json(self)),
                ("body", body.summary(self)),
                ("mesh_nodes", meshes),
                ("clips", clips),
                ("fast_path", J::Bool(true)),
            ]);
            attach_model_affordances(&self.doc, &self.names, joints.len(), false, &mut out);
            Ok(out)
        } else {
            self.inspect_inner(false, rig_roles)
        }
    }
    fn inspect_inner(&self, with_health: bool, rig_roles: &J) -> R<J> {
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
        let body = Body::resolve(self, rig_roles, "rig_roles")?;
        let mut out = obj([
            ("nodes", nodes),
            ("clips", clips),
            ("primitives", num(self.meshes.len())),
            ("auto_rig", body.auto_rig_json(self)),
            ("body", body.summary(self)),
            ("materials", Self::summarize_materials(&self.doc)),
        ]);
        let mut has_health_warn = false;
        if with_health {
            let health = crate::mesh_health::analyze_model(self);
            has_health_warn = health.compact_warnings_json().is_some();
            out["mesh_health"] = health.to_json();
        }
        let skin_joint_count = skin.iter().filter(|&&v| v).count();
        attach_model_affordances(
            &self.doc,
            &self.names,
            skin_joint_count,
            has_health_warn,
            &mut out,
        );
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

    fn peek_doc(p: &Path) -> R<(J, Option<BinChunk>, u64)> {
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

    /// SHA-256 over the ordered file digests of the model and its external buffers and images.
    pub fn source_digest(p: &Path) -> R<String> {
        let (doc, _, _) = Self::peek_doc(p)?;
        Self::digest_sources(p, &doc)
    }

    pub(crate) fn digest_sources(p: &Path, doc: &J) -> R<String> {
        use crate::batch::sha256::{Hash, hash_file};
        let mut h = Hash::new()?;
        h.add(hash_file(p)?.as_bytes())?;
        let mut parent = None;
        for source in doc["buffers"].list()?.iter().chain(doc["images"].list()?) {
            if let Ok(uri) = source["uri"].s()
                && !uri.starts_with("data:")
            {
                let dir = match &parent {
                    Some(dir) => dir,
                    None => parent.insert(crate::buffers::resource_dir(p)?),
                };
                let dep = crate::buffers::external_path(dir, uri)?;
                h.add(hash_file(&dep)?.as_bytes())?;
            }
        }
        h.finish()
    }

    pub fn inspect_should_fast_path(p: &Path) -> R<bool> {
        let (doc, _, file_len) = Self::peek_doc(p)?;
        Self::fast_inspection(&doc, file_len)
    }

    pub(crate) fn fast_inspection(doc: &J, file_len: u64) -> R<bool> {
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
                    total_verts = total_verts.saturating_add(vc);
                    if let Ok(ii) = prim["indices"].u()
                        && let Some(ia) = accs.get(ii)
                    {
                        total_tris = total_tris.saturating_add(ia["count"].opt_u(0)? / 3);
                    } else {
                        total_tris = total_tris.saturating_add(vc / 3);
                    }
                }
            }
        }
        Ok(total_verts > 4096 || total_tris > 8192)
    }

    pub fn inspect_fast(p: &Path, compact: bool, rig_roles: &J) -> R<J> {
        let (doc, bin_info, _) = Self::peek_doc(p)?;
        Self::inspect_doc(p, compact, rig_roles, doc, bin_info)
    }

    pub(crate) fn inspect_auto(p: &Path, compact: bool, rig_roles: &J) -> R<Option<J>> {
        let (doc, bin_info, len) = Self::peek_doc(p)?;
        if !Self::fast_inspection(&doc, len)? {
            return Ok(None);
        }
        Self::inspect_doc(p, compact, rig_roles, doc, bin_info).map(Some)
    }

    fn inspect_doc(
        p: &Path,
        compact: bool,
        rig_roles: &J,
        doc: J,
        mut bin_info: Option<BinChunk>,
    ) -> R<J> {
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
        let body = Body::resolve(&m, rig_roles, "rig_roles")?;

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
        let mut parent_dir = None;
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
                    let dir = match &parent_dir {
                        Some(dir) => dir,
                        None => parent_dir.insert(crate::buffers::resource_dir(p)?),
                    };
                    if let Ok(ext_p) = crate::buffers::external_path(dir, uri_s)
                        && let Ok(mut ef) = File::open(ext_p)
                    {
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
            let (key_bones, limb_axes) = role_axes(&m, &body, &hints);
            let mut out = obj([
                ("bounds_min", nums(lo)),
                ("bounds_max", nums(hi)),
                ("height", J::Num(hi[1] - lo[1])),
                ("estimated_front", nums(front.a())),
                ("node_count", num(m.rest.len())),
                ("skin_joint_count", num(joints.len())),
                ("key_bones", key_bones),
                ("limb_axes", limb_axes),
                ("auto_rig", body.auto_rig_json(&m)),
                ("body", body.summary(&m)),
                ("mesh_nodes", arr(mesh_node_rows)),
                ("materials", materials_summary),
                ("textures", arr(tex_meta)),
                ("clips", arr(clips)),
                ("fast_path", J::Bool(true)),
            ]);
            attach_model_affordances(&m.doc, &m.names, joints.len(), false, &mut out);
            return Ok(out);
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
        let mut out = obj([
            ("bounds_min", nums(lo)),
            ("bounds_max", nums(hi)),
            ("height", J::Num(hi[1] - lo[1])),
            ("nodes", nodes),
            ("clips", arr(clips)),
            ("primitives", num(prim_count)),
            ("mesh_nodes", arr(mesh_node_rows)),
            ("auto_rig", body.auto_rig_json(&m)),
            ("body", body.summary(&m)),
            ("materials", materials_summary),
            ("textures", arr(tex_meta)),
            ("fast_path", J::Bool(true)),
        ]);
        attach_model_affordances(&m.doc, &m.names, joints.len(), false, &mut out);
        Ok(out)
    }
}
/// Roles shown in `limb_axes` (when their bone has axis hints); `true`: also in `key_bones`.
const ROLE_ROWS: [(&str, bool); 15] = [
    ("pelvis", true),
    ("chest", true),
    ("head", true),
    ("upper_arm.L", false),
    ("forearm.L", false),
    ("hand.L", true),
    ("thigh.L", false),
    ("shin.L", false),
    ("foot.L", true),
    ("upper_arm.R", false),
    ("forearm.R", false),
    ("hand.R", true),
    ("thigh.R", false),
    ("shin.R", false),
    ("foot.R", true),
];
/// `key_bones` and `limb_axes`: the body's roles, with the axis hints of their bones.
fn role_axes(m: &Model, body: &Body, hints: &BTreeMap<usize, AxisHint>) -> (J, J) {
    let mut key_bones = obj([]);
    let mut limb_axes = obj([]);
    let mut axes = |key: &str, i: usize| {
        if let Some(h) = hints.get(&i) {
            limb_axes[key] = obj([
                ("bone", st(&m.names[i])),
                ("id", st(&format!("#{i}"))),
                ("twist", st(h.twist)),
                ("flexion", st(h.flexion)),
            ]);
        }
    };
    for (role, key) in ROLE_ROWS {
        let Some(i) = body.role(role) else { continue };
        if key {
            let mut entry = obj([("name", st(&m.names[i])), ("id", st(&format!("#{i}")))]);
            if let Some(h) = hints.get(&i) {
                entry["twist"] = st(h.twist);
                entry["flexion"] = st(h.flexion);
            }
            key_bones[role] = entry;
        }
        axes(role, i);
    }
    // the paw keys older replies carried, now the quadruped's limb ends
    if body.plan == Plan::Quadruped {
        for (part, limbs) in [("front_paw", &body.arms), ("back_paw", &body.legs)] {
            for (limb, side) in limbs.iter().zip(["L", "R"]) {
                if let Some(l) = limb {
                    axes(format!("{part}.{side}").as_str(), l.end);
                }
            }
        }
    }
    (key_bones, limb_axes)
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

fn name_tokens(s: &str) -> Vec<String> {
    let chars: Vec<char> = s.chars().collect();
    let mut out = Vec::new();
    let mut cur = String::new();
    for (i, &ch) in chars.iter().enumerate() {
        if !ch.is_ascii_alphanumeric() {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            continue;
        }
        if !cur.is_empty() {
            let prev = chars[i - 1];
            let camel = (prev.is_ascii_lowercase() && ch.is_ascii_uppercase())
                || (prev.is_ascii_uppercase()
                    && ch.is_ascii_uppercase()
                    && chars.get(i + 1).is_some_and(|n| n.is_ascii_lowercase()));
            let digit_boundary = prev.is_ascii_digit() != ch.is_ascii_digit();
            if camel || digit_boundary {
                out.push(std::mem::take(&mut cur));
            }
        }
        cur.push(ch.to_ascii_lowercase());
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn has_keyword(s: &str, keywords: &[&str]) -> bool {
    name_tokens(s).iter().any(|tok| {
        let base = tok.strip_suffix('s').unwrap_or(tok.as_str());
        keywords.iter().any(|&kw| {
            tok == kw || base == kw || (kw.len() >= 4 && (tok.starts_with(kw) || tok.ends_with(kw)))
        })
    })
}

pub(crate) fn is_weapon_name(s: &str) -> bool {
    const KW: &[&str] = &[
        "weapon", "sword", "blade", "katana", "dagger", "axe", "spear", "lance", "staff", "hammer",
        "scythe", "bow", "gun", "rifle", "shield",
    ];
    has_keyword(s, KW)
}

pub(crate) fn is_cloth_name(s: &str) -> bool {
    const KW: &[&str] = &[
        "cape", "cloak", "cloth", "skirt", "dress", "robe", "coat", "sleeve", "scarf", "ribbon",
        "fabric", "silk", "banner", "curtain",
    ];
    has_keyword(s, KW)
}

fn attach_model_affordances(
    doc: &J,
    names: &[String],
    skin_joint_count: usize,
    has_health_warn: bool,
    out: &mut J,
) {
    let mut has_prim = false;
    let mut has_shell_mask = false;
    let mut has_skin_attr = false;
    let mut has_weapon = names.iter().any(|n| is_weapon_name(n));
    let mut has_cloth = names.iter().any(|n| is_cloth_name(n));

    if let Ok(meshes) = doc["meshes"].list() {
        for mesh in meshes {
            if let Ok(mn) = mesh["name"].s() {
                has_weapon |= is_weapon_name(mn);
                has_cloth |= is_cloth_name(mn);
            }
            if let Ok(prims) = mesh["primitives"].list() {
                for prim in prims {
                    has_prim = true;
                    if let Ok(attrs) = prim["attributes"].obj() {
                        if attrs.contains_key("_SHELL_MASK") {
                            has_shell_mask = true;
                        }
                        if attrs
                            .keys()
                            .any(|k| k.starts_with("JOINTS_") || k.starts_with("WEIGHTS_"))
                        {
                            has_skin_attr = true;
                        }
                    }
                }
            }
        }
    }

    let mut all_opaque = true;
    if let Ok(mats) = doc["materials"].list() {
        for mat in mats {
            if let Ok(mn) = mat["name"].s() {
                has_cloth |= is_cloth_name(mn);
            }
            let alpha = mat["alphaMode"].s().unwrap_or("OPAQUE");
            if alpha != "OPAQUE" || mat["extensions"]["KHR_materials_transmission"] != J::Null {
                all_opaque = false;
            }
        }
    }

    let anims_empty = doc["animations"].list().is_ok_and(|a| a.is_empty());
    let has_skin =
        skin_joint_count > 0 || has_skin_attr || doc["skins"].list().is_ok_and(|s| !s.is_empty());
    let is_static_photoreal = anims_empty && !has_skin && has_prim && all_opaque;

    let mut cands = Vec::with_capacity(8);
    if has_shell_mask {
        cands.push("shot.shell_dynamics");
    }
    if has_health_warn {
        cands.push("mesh-qa");
        cands.push("mesh-polish");
    }
    if has_weapon {
        cands.push("shot.vfx_trails");
        cands.push("trigger:on_hitstop");
    }
    if has_cloth {
        cands.push("shot.cloth_sway");
        cands.push("clip-edit.bake_physics");
    }
    if has_weapon {
        cands.push("shot.ghost_trail");
    }
    if is_static_photoreal {
        cands.push("shot --photoreal on");
    }
    if has_skin && anims_empty {
        cands.push("clip-edit:@keyposes_ik");
    }

    if let Some(aff) = crate::spec::capability::pack_affordances(&cands) {
        out["affordances"] = aff;
    }
}
