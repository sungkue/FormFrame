use crate::{
    R,
    batch::sha256,
    fail,
    json::*,
    math::{Q, Tr, V},
    model::Model,
};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Instant,
};

const MAX_HISTORY: usize = 24;
const MAX_BASE_CACHE: usize = 8;

#[derive(Clone)]
pub struct AnimBlob {
    pub anim_json: J,
    // (old_acc_idx, acc_meta_without_bv, offset_in_blob, byte_len)
    pub accessors: Vec<(usize, J, usize, usize)>,
    pub blob: Vec<u8>,
}

#[derive(Clone)]
pub struct DeltaSnapshot {
    pub checkpoint_id: String,
    pub seq: u64,
    pub op: String,
    pub source_model: PathBuf,
    pub target_output: PathBuf,
    pub parent_checkpoint: Option<String>,
    pub node_rest: Vec<Tr>,
    pub animations: Vec<AnimBlob>,
    pub snapshot_bytes: usize,
}

fn check_finite_v(v: V, field: &str, bone: &str, frame: Option<usize>) -> R<()> {
    if !v.0.is_finite() || !v.1.is_finite() || !v.2.is_finite() {
        let loc = frame.map_or_else(|| "rest".to_string(), |f| format!("frame {f}"));
        return fail(&format!(
            "atomic rollback: non-finite {field} on bone '{bone}' at {loc}"
        ));
    }
    Ok(())
}

fn check_tr_integrity(tr: &Tr, bone: &str, frame: Option<usize>, rest_scale: V) -> R<()> {
    check_finite_v(tr.t, "translation", bone, frame)?;
    check_finite_v(tr.q.0, "rotation.xyz", bone, frame)?;
    if !tr.q.1.is_finite() {
        let loc = frame.map_or_else(|| "rest".to_string(), |f| format!("frame {f}"));
        return fail(&format!(
            "atomic rollback: non-finite rotation.w on bone '{bone}' at {loc}"
        ));
    }
    check_finite_v(tr.s, "scale", bone, frame)?;
    let q_norm = (tr.q.0.dot(tr.q.0) + tr.q.1 * tr.q.1).sqrt();
    if !(0.99..=1.01).contains(&q_norm) {
        let loc = frame.map_or_else(|| "rest".to_string(), |f| format!("frame {f}"));
        return fail(&format!(
            "atomic rollback: non-unit quaternion (norm={q_norm:.4}) on bone '{bone}' at {loc}"
        ));
    }
    let zero_scale = (rest_scale.0.abs() > 1e-8 && tr.s.0.abs() <= 1e-8)
        || (rest_scale.1.abs() > 1e-8 && tr.s.1.abs() <= 1e-8)
        || (rest_scale.2.abs() > 1e-8 && tr.s.2.abs() <= 1e-8);
    if zero_scale {
        let loc = frame.map_or_else(|| "rest".to_string(), |f| format!("frame {f}"));
        return fail(&format!(
            "atomic rollback: collapsed zero scale on bone '{bone}' at {loc}"
        ));
    }
    Ok(())
}

pub fn validate_hierarchy(parent: &[Option<usize>], names: &[String], doc: &J) -> R<()> {
    let n = names.len();
    for i in 0..n {
        let mut cur = parent[i];
        let mut hops = 0usize;
        while let Some(p) = cur {
            if p >= n || hops >= n {
                return fail(&format!(
                    "atomic rollback: corrupted bone hierarchy cycle/OOB near node '{}'",
                    names[i]
                ));
            }
            cur = parent[p];
            hops += 1;
        }
    }
    for skin in doc["skins"].list()? {
        for j in skin["joints"].items()? {
            let ji = j.u()?;
            if ji >= n {
                return fail(&format!(
                    "atomic rollback: out-of-bounds skin joint #{ji} (node count {n})"
                ));
            }
        }
    }
    Ok(())
}

pub fn validate_pose_integrity(m: &Model, poses: &[Vec<Tr>]) -> R<()> {
    validate_hierarchy(&m.parent, &m.names, &m.doc)?;
    for (i, tr) in m.rest.iter().enumerate() {
        check_tr_integrity(tr, &m.names[i], None, tr.s)?;
    }
    for (f, pose) in poses.iter().enumerate() {
        if pose.len() != m.rest.len() {
            return fail(&format!(
                "atomic rollback: pose node count mismatch at frame {f} ({} != {})",
                pose.len(),
                m.rest.len()
            ));
        }
        for (i, tr) in pose.iter().enumerate() {
            check_tr_integrity(tr, &m.names[i], Some(f), m.rest[i].s)?;
        }
    }
    Ok(())
}

pub fn validate_doc_hierarchy(doc: &J) -> R<()> {
    let nodes = doc["nodes"].items()?;
    let n = nodes.len();
    let mut parent = vec![None; n];
    let mut names = Vec::with_capacity(n);
    for (i, node) in nodes.iter().enumerate() {
        names.push(node["name"].s().unwrap_or("").to_string());
        for c in node["children"].list()? {
            let ci = c.u()?;
            if ci >= n || parent[ci].is_some() {
                return fail("atomic rollback: invalid or cyclic child node in skeleton");
            }
            parent[ci] = Some(i);
        }
    }
    validate_hierarchy(&parent, &names, doc)
}

fn comp_bytes(ct: usize) -> R<usize> {
    match ct {
        5120 | 5121 => Ok(1),
        5122 | 5123 => Ok(2),
        5125 | 5126 => Ok(4),
        _ => fail(&format!("unsupported accessor componentType {ct}")),
    }
}

fn type_elems(kind: &str) -> R<usize> {
    match kind {
        "SCALAR" => Ok(1),
        "VEC2" => Ok(2),
        "VEC3" => Ok(3),
        "VEC4" | "MAT2" => Ok(4),
        "MAT3" => Ok(9),
        "MAT4" => Ok(16),
        _ => fail(&format!("unsupported accessor type '{kind}'")),
    }
}

fn canonical_or_abs(p: &Path) -> PathBuf {
    if let Ok(c) = p.canonicalize() {
        return c;
    }
    if let (Some(par), Some(name)) = (p.parent(), p.file_name()) {
        let base = if par.as_os_str().is_empty() {
            Path::new(".")
        } else {
            par
        };
        if let Ok(cpar) = base.canonicalize() {
            return cpar.join(name);
        }
    }
    std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf())
}

impl DeltaSnapshot {
    pub fn capture(
        m: &Model,
        source: &Path,
        target: &Path,
        op: &str,
        parent_checkpoint: Option<String>,
        seq: u64,
    ) -> R<Self> {
        let mut animations = Vec::new();
        let all_accs = if m.doc["accessors"] != J::Null {
            m.doc["accessors"].items()?
        } else {
            &[]
        };
        let all_bvs = if m.doc["bufferViews"] != J::Null {
            m.doc["bufferViews"].items()?
        } else {
            &[]
        };

        for anim in m.doc["animations"].list()? {
            let mut acc_ids = BTreeSet::new();
            for s in anim["samplers"].list()? {
                acc_ids.insert(s["input"].u()?);
                acc_ids.insert(s["output"].u()?);
            }
            let mut blob = Vec::new();
            let mut accessors = Vec::with_capacity(acc_ids.len());
            for acc_id in acc_ids {
                let acc = all_accs
                    .get(acc_id)
                    .ok_or("missing animation accessor in snapshot")?;
                let bv_id = acc["bufferView"].u()?;
                let bv = all_bvs
                    .get(bv_id)
                    .ok_or("missing animation bufferView in snapshot")?;
                let elem_bytes =
                    comp_bytes(acc["componentType"].u()?)? * type_elems(acc["type"].s()?)?;
                let count = acc["count"].u()?;
                let bv_off = bv["byteOffset"].opt_u(0)?;
                let acc_off = acc["byteOffset"].opt_u(0)?;
                let stride = bv["byteStride"].opt_u(elem_bytes)?;
                while blob.len() % 4 != 0 {
                    blob.push(0);
                }
                let start_off = blob.len();
                if stride == elem_bytes {
                    let len = count.saturating_mul(elem_bytes);
                    let src_end = bv_off + acc_off + len;
                    if src_end > m.bin.len() {
                        return fail("animation accessor slice exceeds buffer length");
                    }
                    blob.extend_from_slice(&m.bin[bv_off + acc_off..src_end]);
                } else {
                    for k in 0..count {
                        let s0 = bv_off + acc_off + k * stride;
                        let s1 = s0 + elem_bytes;
                        if s1 > m.bin.len() {
                            return fail("strided animation accessor exceeds buffer length");
                        }
                        blob.extend_from_slice(&m.bin[s0..s1]);
                    }
                }
                let byte_len = blob.len() - start_off;
                let mut meta = acc.clone();
                if let J::Obj(obj) = &mut meta {
                    obj.remove("bufferView");
                    obj.remove("byteOffset");
                }
                accessors.push((acc_id, meta, start_off, byte_len));
            }
            animations.push(AnimBlob {
                anim_json: anim.clone(),
                accessors,
                blob,
            });
        }

        let rest_bytes = m.rest.len() * std::mem::size_of::<Tr>();
        let anim_bytes: usize = animations
            .iter()
            .map(|a| a.blob.len() + a.anim_json.footprint())
            .sum();
        Ok(Self {
            checkpoint_id: format!("cp-{seq:04}"),
            seq,
            op: op.to_string(),
            source_model: canonical_or_abs(source),
            target_output: canonical_or_abs(target),
            parent_checkpoint,
            node_rest: m.rest.clone(),
            animations,
            snapshot_bytes: rest_bytes + anim_bytes,
        })
    }

    fn to_meta_json(&self) -> J {
        let rest_arr = arr(self.node_rest.iter().map(|t| {
            obj([
                ("t", nums(t.t.a())),
                ("q", nums(t.q.a())),
                ("s", nums(t.s.a())),
            ])
        }));
        let anims_meta = arr(self.animations.iter().map(|a| {
            let accs = arr(a.accessors.iter().map(|(old_id, meta, off, len)| {
                obj([
                    ("id", num(*old_id)),
                    ("meta", meta.clone()),
                    ("off", num(*off)),
                    ("len", num(*len)),
                ])
            }));
            obj([("anim", a.anim_json.clone()), ("accessors", accs)])
        }));
        obj([
            ("checkpoint_id", st(&self.checkpoint_id)),
            ("seq", J::Num(self.seq as f64)),
            ("op", st(&self.op)),
            ("source_model", st(&self.source_model.to_string_lossy())),
            ("target_output", st(&self.target_output.to_string_lossy())),
            (
                "parent_checkpoint",
                self.parent_checkpoint.as_deref().map_or(J::Null, st),
            ),
            ("node_rest", rest_arr),
            ("animations", anims_meta),
            ("snapshot_bytes", num(self.snapshot_bytes)),
        ])
    }

    fn from_meta_and_blobs(meta: &J, blobs: Vec<Vec<u8>>) -> R<Self> {
        let mut node_rest = Vec::new();
        for item in meta["node_rest"].items()? {
            let t: V = item["t"].numbers::<3>()?.into();
            let q = Q::from(item["q"].numbers::<4>()?);
            let s: V = item["s"].numbers::<3>()?.into();
            node_rest.push(Tr { t, q, s });
        }
        let anim_items = meta["animations"].items()?;
        if anim_items.len() != blobs.len() {
            return fail("corrupted transaction journal animation blob count");
        }
        let mut animations = Vec::with_capacity(anim_items.len());
        for (am, blob) in anim_items.iter().zip(blobs) {
            let mut accessors = Vec::new();
            for acc in am["accessors"].items()? {
                accessors.push((
                    acc["id"].u()?,
                    acc["meta"].clone(),
                    acc["off"].u()?,
                    acc["len"].u()?,
                ));
            }
            animations.push(AnimBlob {
                anim_json: am["anim"].clone(),
                accessors,
                blob,
            });
        }
        Ok(Self {
            checkpoint_id: meta["checkpoint_id"].s()?.to_string(),
            seq: meta["seq"].u()? as u64,
            op: meta["op"].s()?.to_string(),
            source_model: PathBuf::from(meta["source_model"].s()?),
            target_output: PathBuf::from(meta["target_output"].s()?),
            parent_checkpoint: meta["parent_checkpoint"].s().ok().map(str::to_string),
            node_rest,
            animations,
            snapshot_bytes: meta["snapshot_bytes"].u()?,
        })
    }
}

fn journal_path_for_dir(dir: &Path) -> PathBuf {
    let norm = canonical_or_abs(dir).to_string_lossy().to_lowercase();
    let hash = (|| -> R<String> {
        let mut h = sha256::Hash::new()?;
        h.add(norm.as_bytes())?;
        h.finish()
    })()
    .unwrap_or_else(|_| "default".to_string());
    std::env::temp_dir()
        .join("formframe_tx")
        .join(format!("{hash}.fftx"))
}

fn encode_journal(entries: &[&DeltaSnapshot]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"FFTX");
    out.extend_from_slice(&1u32.to_le_bytes());
    out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    for e in entries {
        let meta = e.to_meta_json().dump().into_bytes();
        out.extend_from_slice(&(meta.len() as u32).to_le_bytes());
        out.extend_from_slice(&meta);
        out.extend_from_slice(&(e.animations.len() as u32).to_le_bytes());
        for a in &e.animations {
            out.extend_from_slice(&(a.blob.len() as u32).to_le_bytes());
            out.extend_from_slice(&a.blob);
        }
    }
    out
}

fn decode_journal(bytes: &[u8]) -> R<Vec<DeltaSnapshot>> {
    if bytes.len() < 12 || &bytes[..4] != b"FFTX" {
        return fail("invalid transaction journal header");
    }
    let ver = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
    if ver != 1 {
        return fail("unsupported transaction journal version");
    }
    let count = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
    let mut at = 12usize;
    let read_u32 = |at: &mut usize| -> R<usize> {
        if *at + 4 > bytes.len() {
            return fail("truncated transaction journal");
        }
        let v = u32::from_le_bytes(bytes[*at..*at + 4].try_into().unwrap()) as usize;
        *at += 4;
        Ok(v)
    };
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let mlen = read_u32(&mut at)?;
        if at + mlen > bytes.len() {
            return fail("truncated transaction metadata");
        }
        let meta = parse(&bytes[at..at + mlen])?;
        at += mlen;
        let n_anim = read_u32(&mut at)?;
        let mut blobs = Vec::with_capacity(n_anim);
        for _ in 0..n_anim {
            let blen = read_u32(&mut at)?;
            if at + blen > bytes.len() {
                return fail("truncated transaction blob");
            }
            blobs.push(bytes[at..at + blen].to_vec());
            at += blen;
        }
        out.push(DeltaSnapshot::from_meta_and_blobs(&meta, blobs)?);
    }
    Ok(out)
}

#[derive(Default)]
pub struct TxStore {
    next_seq: u64,
    entries: VecDeque<DeltaSnapshot>,
    base_models: BTreeMap<PathBuf, Arc<Model>>,
    base_order: VecDeque<PathBuf>,
}

impl TxStore {
    pub fn latest_checkpoint_for(&mut self, source_model: &Path) -> Option<String> {
        let canon = canonical_or_abs(source_model);
        if let Some(found) = self.entries.iter().rev().find(|e| e.target_output == canon) {
            return Some(found.checkpoint_id.clone());
        }
        if let Some(parent) = canon.parent() {
            self.load_journal_for_dir(parent);
            return self
                .entries
                .iter()
                .rev()
                .find(|e| e.target_output == canon)
                .map(|e| e.checkpoint_id.clone());
        }
        None
    }

    pub fn next_seq_for(&mut self, dir: Option<&Path>) -> u64 {
        if let Some(d) = dir {
            self.load_journal_for_dir(d);
        }
        self.next_seq += 1;
        self.next_seq
    }

    pub fn commit(&mut self, snap: DeltaSnapshot, base_model: Arc<Model>) -> String {
        let cp = snap.checkpoint_id.clone();
        self.next_seq = self.next_seq.max(snap.seq);
        if !self.base_models.contains_key(&snap.source_model) {
            self.base_models
                .insert(snap.source_model.clone(), base_model);
            self.base_order.push_back(snap.source_model.clone());
            while self.base_order.len() > MAX_BASE_CACHE {
                if let Some(old) = self.base_order.pop_front() {
                    self.base_models.remove(&old);
                }
            }
        }
        let dir = snap.target_output.parent().map(Path::to_path_buf);
        self.entries
            .retain(|e| e.checkpoint_id != snap.checkpoint_id);
        self.entries.push_back(snap);
        while self.entries.len() > MAX_HISTORY {
            self.entries.pop_front();
        }
        if let Some(d) = dir {
            self.save_journal_for_dir(&d);
        }
        cp
    }

    fn load_journal_for_dir(&mut self, dir: &Path) {
        let jpath = journal_path_for_dir(dir);
        let Ok(bytes) = fs::read(&jpath) else {
            return;
        };
        let Ok(loaded) = decode_journal(&bytes) else {
            return;
        };
        let mut seen: BTreeSet<String> = self
            .entries
            .iter()
            .map(|e| e.checkpoint_id.clone())
            .collect();
        for snap in loaded {
            self.next_seq = self.next_seq.max(snap.seq);
            if seen.insert(snap.checkpoint_id.clone()) {
                self.entries.push_back(snap);
            }
        }
        let mut vec: Vec<_> = self.entries.drain(..).collect();
        vec.sort_by_key(|e| e.seq);
        if vec.len() > MAX_HISTORY {
            vec.drain(..vec.len() - MAX_HISTORY);
        }
        self.entries.extend(vec);
    }

    fn save_journal_for_dir(&self, dir: &Path) {
        let canon_dir = canonical_or_abs(dir);
        let dir_entries: Vec<&DeltaSnapshot> = self
            .entries
            .iter()
            .filter(|e| e.target_output.parent().is_some_and(|p| p == canon_dir))
            .collect();
        let jpath = journal_path_for_dir(dir);
        if let Some(p) = jpath.parent() {
            let _ = fs::create_dir_all(p);
        }
        let payload = encode_journal(&dir_entries);
        let tmp = jpath.with_extension(format!("tmp.{}", std::process::id()));
        if fs::write(&tmp, payload).is_ok() {
            let _ = fs::rename(&tmp, &jpath);
        }
    }

    pub fn find_rollback_chain(
        &mut self,
        model_path: &Path,
        steps: usize,
        checkpoint_id: Option<&str>,
    ) -> R<(DeltaSnapshot, Vec<String>, usize)> {
        let canon = canonical_or_abs(model_path);
        if let Some(parent) = canon.parent() {
            self.load_journal_for_dir(parent);
        }
        if let Some(cp_id) = checkpoint_id {
            let target_idx = self
                .entries
                .iter()
                .rposition(|e| e.checkpoint_id == cp_id)
                .ok_or_else(|| format!("undo: unknown checkpoint_id '{cp_id}'"))?;
            let target = self.entries[target_idx].clone();
            let mut reverted_ops = Vec::new();
            let mut cur = self
                .entries
                .iter()
                .rev()
                .find(|e| e.target_output == canon)
                .cloned();
            while let Some(node) = cur {
                reverted_ops.push(node.op.clone());
                if node.checkpoint_id == target.checkpoint_id {
                    break;
                }
                cur = node.parent_checkpoint.as_deref().and_then(|pid| {
                    self.entries
                        .iter()
                        .rev()
                        .find(|e| e.checkpoint_id == pid)
                        .cloned()
                });
            }
            if reverted_ops.is_empty() {
                reverted_ops.push(target.op.clone());
            }
            let remaining = self.entries.iter().filter(|e| e.seq < target.seq).count();
            return Ok((target, reverted_ops, remaining));
        }

        let start = self
            .entries
            .iter()
            .rev()
            .find(|e| e.target_output == canon || e.source_model == canon)
            .cloned()
            .ok_or_else(|| {
                format!(
                    "undo: no recorded transaction snapshot for '{}'",
                    model_path.display()
                )
            })?;

        let mut cur = start;
        let mut reverted_ops = vec![cur.op.clone()];
        for step in 1..steps {
            let Some(pid) = cur.parent_checkpoint.as_deref() else {
                return fail(&format!(
                    "undo: requested {steps} steps but history only has {step} step(s)"
                ));
            };
            cur = self
                .entries
                .iter()
                .rev()
                .find(|e| e.checkpoint_id == pid)
                .cloned()
                .ok_or_else(|| {
                    format!("undo: parent checkpoint '{pid}' was evicted from history")
                })?;
            reverted_ops.push(cur.op.clone());
        }
        let remaining = self.entries.iter().filter(|e| e.seq < cur.seq).count();
        Ok((cur, reverted_ops, remaining))
    }
}

pub fn execute_undo(
    j: &J,
    current_model: Arc<Model>,
    tx: &Mutex<TxStore>,
) -> R<(J, Option<PathBuf>)> {
    let t0 = Instant::now();
    let model_path = Path::new(j["model"].s()?);
    let in_place = j["in_place"] == J::Bool(true);
    let dst_str = if in_place && j["output"] == J::Null {
        j["model"].s()?
    } else if j["output"] != J::Null {
        j["output"].s()?
    } else {
        return fail("undo: specify 'output' or 'in_place': true");
    };
    let dst = Path::new(dst_str);
    let steps = j["steps"].opt_u(1)?;
    if steps == 0 {
        return fail("undo: steps must be >= 1");
    }
    let cp_arg = j["checkpoint_id"].s().ok();

    let (snap, reverted_ops, remaining) = {
        let mut store = tx.lock().unwrap();
        store.find_rollback_chain(model_path, steps, cp_arg)?
    };

    let mut doc = current_model.doc.clone();
    if let J::Arr(nodes) = &mut doc["nodes"] {
        for (i, tr) in snap.node_rest.iter().enumerate() {
            if i < nodes.len()
                && let J::Obj(props) = &mut nodes[i]
            {
                props.remove("matrix");
                props.insert("translation".into(), nums(tr.t.a()));
                props.insert("rotation".into(), nums(tr.q.a()));
                props.insert("scale".into(), nums(tr.s.a()));
            }
        }
    }

    let base = current_model.bin.len().next_multiple_of(4);
    let mut extra = Vec::new();
    let mut anims_out = Vec::with_capacity(snap.animations.len());
    let mut clip_names = Vec::with_capacity(snap.animations.len());

    for ab in &snap.animations {
        while extra.len() % 4 != 0 {
            extra.push(0);
        }
        let blob_base = base + extra.len();
        extra.extend_from_slice(&ab.blob);

        let mut acc_remap = BTreeMap::new();
        for (old_acc, meta_ref, rel_off, byte_len) in &ab.accessors {
            let mut meta = meta_ref.clone();
            let new_bv = doc["bufferViews"].push(obj([
                ("buffer", num(0)),
                ("byteOffset", num(blob_base + *rel_off)),
                ("byteLength", num(*byte_len)),
            ]))?;
            meta["bufferView"] = num(new_bv);
            let new_acc = doc["accessors"].push(meta)?;
            acc_remap.insert(*old_acc, new_acc);
        }

        let mut anim = ab.anim_json.clone();
        if let J::Arr(samplers) = &mut anim["samplers"] {
            for s in samplers {
                if let Ok(inp) = s["input"].u()
                    && let Some(&mapped) = acc_remap.get(&inp)
                {
                    s["input"] = num(mapped);
                }
                if let Ok(out) = s["output"].u()
                    && let Some(&mapped) = acc_remap.get(&out)
                {
                    s["output"] = num(mapped);
                }
            }
        }
        if let Ok(name) = anim["name"].s() {
            clip_names.push(st(name));
        } else {
            clip_names.push(st(""));
        }
        anims_out.push(anim);
    }

    if let J::Obj(root) = &mut doc {
        if anims_out.is_empty() {
            root.remove("animations");
        } else {
            root.insert("animations".into(), arr(anims_out));
        }
    }

    let replace_target = in_place || canonical_or_abs(dst) == canonical_or_abs(model_path);
    let out = if replace_target {
        crate::model::write_glb_replace(doc, &current_model.bin, &extra, dst)?
    } else {
        crate::model::write_glb(doc, &current_model.bin, &extra, dst)?
    };
    Model::load(&out.tmp)?;
    let invalidated = if replace_target {
        out.finish_replace()?;
        Some(canonical_or_abs(dst))
    } else {
        out.finish()?;
        None
    };

    let elapsed_ms = ((t0.elapsed().as_secs_f64() * 1000.0) * 100.0).round() / 100.0;
    let summary = format!(
        "Restored '{}' to {} ({} step(s): {})",
        snap.source_model
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("model"),
        snap.checkpoint_id,
        reverted_ops.len(),
        reverted_ops.join(" -> ")
    );

    let res = obj([
        ("restored", J::Bool(true)),
        ("checkpoint_id", st(&snap.checkpoint_id)),
        ("steps_reverted", num(reverted_ops.len())),
        ("reverted_ops", arr(reverted_ops.iter().map(|op| st(op)))),
        ("output", st(&dst.to_string_lossy())),
        ("clips", arr(clip_names)),
        ("remaining_checkpoints", num(remaining)),
        ("snapshot_bytes", num(snap.snapshot_bytes)),
        ("elapsed_ms", J::Num(elapsed_ms)),
        ("summary", st(&summary)),
    ]);
    Ok((res, invalidated))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Mesh, World};

    fn dummy_model(nodes: usize) -> Model {
        Model {
            deps: vec![],
            doc: obj([("asset", obj([("version", st("2.0"))]))]),
            bin: vec![],
            names: (0..nodes).map(|i| format!("Bone{i}")).collect(),
            parent: (0..nodes).map(|i| (i > 0).then(|| i - 1)).collect(),
            order: (0..nodes).collect(),
            rest: vec![Tr::default(); nodes],
            meshes: vec![Mesh {
                targets: vec![],
                defaults: vec![],
                material: None,
                double_sided: false,
                uv: vec![],
                node: 0,
                verts: vec![V(0., 0., 0.); 5000],
                normals: vec![],
                colors: vec![],
                shell_mask: vec![],
                triangles: vec![[0, 1, 2]; 8000],
                weights: vec![],
                binds: vec![],
            }],
        }
    }

    #[test]
    fn integrity_guard_rejects_nan_non_unit_quat_and_cycle() {
        let mut m = dummy_model(3);
        let mut bad_nan = vec![m.rest.clone()];
        bad_nan[0][1].t.0 = f64::NAN;
        let err = validate_pose_integrity(&m, &bad_nan)
            .unwrap_err()
            .to_string();
        assert!(err.contains("non-finite"), "err={err}");

        let mut bad_q = vec![m.rest.clone()];
        bad_q[0][2].q = Q(V(1.0, 1.0, 0.0), 1.5);
        let err_q = validate_pose_integrity(&m, &bad_q).unwrap_err().to_string();
        assert!(err_q.contains("non-unit quaternion"), "err={err_q}");

        // Cycle in hierarchy: 0 -> 1 -> 0
        m.parent[0] = Some(1);
        let err_c = validate_pose_integrity(&m, &[m.rest.clone()])
            .unwrap_err()
            .to_string();
        assert!(err_c.contains("hierarchy cycle"), "err={err_c}");
        let _ = World::default();
    }

    #[test]
    fn delta_snapshot_excludes_heavy_mesh_buffers() {
        let m = dummy_model(12);
        let snap = DeltaSnapshot::capture(
            &m,
            Path::new("in.glb"),
            Path::new("out.glb"),
            "clip-edit",
            None,
            1,
        )
        .unwrap();
        assert!(
            snap.snapshot_bytes < 4096,
            "expected lightweight snapshot without 5000-vert mesh, got {} bytes",
            snap.snapshot_bytes
        );
    }
}
