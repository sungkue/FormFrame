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
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Instant,
};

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
        let snap = Self {
            checkpoint_id: format!("cp-{seq:04}"),
            seq,
            op: op.to_string(),
            source_model: canonical_or_abs(source),
            target_output: canonical_or_abs(target),
            parent_checkpoint,
            node_rest: m.rest.clone(),
            animations,
            snapshot_bytes: rest_bytes + anim_bytes,
        };
        if snap.retained_bytes() > crate::system::mem_budget_bytes() {
            return fail("undo snapshot exceeds working memory budget");
        }
        Ok(snap)
    }

    fn retained_bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            + self.node_rest.capacity() * std::mem::size_of::<Tr>()
            + self.source_model.as_os_str().len()
            + self.target_output.as_os_str().len()
            + self.checkpoint_id.capacity()
            + self.op.capacity()
            + self.parent_checkpoint.as_ref().map_or(0, String::capacity)
            + self.animations.capacity() * std::mem::size_of::<AnimBlob>()
            + self
                .animations
                .iter()
                .map(|a| {
                    a.blob.capacity()
                        + a.anim_json.footprint()
                        + a.accessors
                            .iter()
                            .map(|(_, meta, _, _)| {
                                3 * std::mem::size_of::<usize>() + meta.footprint()
                            })
                            .sum::<usize>()
                })
                .sum::<usize>()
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

fn encode_journal<'a>(
    newest_first: impl Iterator<Item = &'a DeltaSnapshot>,
) -> R<(Vec<u8>, usize)> {
    let budget = crate::system::mem_budget_bytes();
    let mut left = budget;
    let mut encoded = 12;
    let mut entries = Vec::new();
    for snap in newest_first {
        let Some(rest) = left.checked_sub(snap.retained_bytes()) else {
            break;
        };
        let meta = snap.to_meta_json().dump().into_bytes();
        let entry_size = 8
            + meta.len()
            + snap
                .animations
                .iter()
                .map(|a| 4 + a.blob.len())
                .sum::<usize>();
        if entry_size > budget - encoded {
            break;
        }
        encoded += entry_size;
        entries.push((snap, meta));
        left = rest;
    }
    let count = entries.len();
    if count == 0 {
        return fail("undo snapshot exceeds working memory budget");
    }
    let mut out = Vec::with_capacity(encoded);
    out.extend_from_slice(b"FFTX");
    out.extend_from_slice(&1u32.to_le_bytes());
    out.extend_from_slice(&u32::try_from(count)?.to_le_bytes());
    for (e, meta) in entries.into_iter().rev() {
        out.extend_from_slice(&u32::try_from(meta.len())?.to_le_bytes());
        out.extend_from_slice(&meta);
        out.extend_from_slice(&u32::try_from(e.animations.len())?.to_le_bytes());
        for a in &e.animations {
            out.extend_from_slice(&u32::try_from(a.blob.len())?.to_le_bytes());
            out.extend_from_slice(&a.blob);
        }
    }
    Ok((out, count))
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
    let mut out = Vec::new();
    for _ in 0..count {
        let mlen = read_u32(&mut at)?;
        if at + mlen > bytes.len() {
            return fail("truncated transaction metadata");
        }
        let meta = parse(&bytes[at..at + mlen])?;
        at += mlen;
        let n_anim = read_u32(&mut at)?;
        let mut blobs = Vec::new();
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
    // Only the active directory is resident. Other projects keep their own journals on disk.
    directory: Option<PathBuf>,
}

impl TxStore {
    fn open(&mut self, dir: &Path) -> R<()> {
        let dir = canonical_or_abs(dir);
        if self.directory.as_ref() == Some(&dir) {
            return Ok(());
        }
        let path = journal_path_for_dir(&dir);
        self.entries = VecDeque::new();
        self.directory = None;
        if path.try_exists()? {
            let bytes = crate::buffers::read_file(&path, crate::system::mem_budget_bytes() as u64)?;
            let entries = decode_journal(&bytes)
                .map_err(|e| format!("undo journal {}: {e}", path.display()))?;
            if let Some(max_seq) = entries.iter().map(|e| e.seq).max() {
                self.next_seq = self.next_seq.max(max_seq);
            }
            self.entries = entries.into();
        }
        self.directory = Some(dir);
        Ok(())
    }

    pub fn latest_checkpoint_for(&mut self, source_model: &Path) -> R<Option<String>> {
        let canon = canonical_or_abs(source_model);
        self.open(canon.parent().ok_or("missing source directory")?)?;
        Ok(self
            .entries
            .iter()
            .rev()
            .find(|e| e.target_output == canon)
            .map(|e| e.checkpoint_id.clone()))
    }

    pub fn next_seq_for(&mut self, target: &Path) -> R<u64> {
        self.open(
            canonical_or_abs(target)
                .parent()
                .ok_or("missing output directory")?,
        )?;
        self.next_seq += 1;
        Ok(self.next_seq)
    }

    pub fn commit(&mut self, snap: DeltaSnapshot) -> R<String> {
        let dir = snap
            .target_output
            .parent()
            .ok_or("missing output directory")?;
        self.open(dir)?;
        // Keep as much of this directory's history as fits, independent of other projects.
        let (bytes, count) =
            encode_journal(std::iter::once(&snap).chain(self.entries.iter().rev()))?;
        let skip = self.entries.len() + 1 - count;
        crate::contract_types::atomic_write(&journal_path_for_dir(dir), &bytes)?;
        let cp = snap.checkpoint_id.clone();
        self.entries.drain(..skip);
        self.entries.push_back(snap);
        Ok(cp)
    }

    #[cfg(test)]
    pub fn find_rollback_chain(
        &mut self,
        model_path: &Path,
        steps: usize,
        checkpoint_id: Option<&str>,
    ) -> R<(DeltaSnapshot, Vec<String>, usize)> {
        let plan = self.plan_rollback_chain(model_path, steps, checkpoint_id)?;
        Ok((plan.snap, plan.reverted_ops, plan.remaining))
    }

    fn plan_rollback_chain(
        &mut self,
        model_path: &Path,
        steps: usize,
        checkpoint_id: Option<&str>,
    ) -> R<RollbackPlan> {
        let model_canon = canonical_or_abs(model_path);
        let mut target = model_canon.clone();
        let mut expected: Option<String> = None;
        let mut reverted_ops = Vec::new();
        let mut reverted_for_model = Vec::new();
        let mut child_seq = u64::MAX;
        loop {
            self.open(target.parent().ok_or("missing model directory")?)?;
            let (_, cur) = self
                .entries
                .iter()
                .enumerate()
                .rev()
                .find(|(_, e)| {
                    e.target_output == target
                        && expected.as_ref().is_none_or(|id| *id == e.checkpoint_id)
                })
                .ok_or_else(|| {
                    format!(
                        "undo: no recorded transaction snapshot for '{}'",
                        target.display()
                    )
                })?;
            if cur.seq >= child_seq {
                return fail("undo: invalid checkpoint chain");
            }
            reverted_ops.push(cur.op.clone());
            if target == model_canon {
                reverted_for_model.push(cur.checkpoint_id.clone());
            }
            if checkpoint_id.map_or(reverted_ops.len() == steps, |id| id == cur.checkpoint_id) {
                let snap = cur.clone();
                let remaining = self.count_ancestors(&snap)?;
                return Ok(RollbackPlan {
                    snap,
                    reverted_ops,
                    reverted_for_model,
                    remaining,
                });
            }
            let Some(parent) = &cur.parent_checkpoint else {
                if let Some(id) = checkpoint_id {
                    return fail(&format!(
                        "undo: unknown checkpoint_id '{id}' for this model"
                    ));
                }
                return fail(&format!(
                    "undo: requested {steps} steps but history only has {} step(s)",
                    reverted_ops.len()
                ));
            };
            child_seq = cur.seq;
            target = cur.source_model.clone();
            expected = Some(parent.clone());
        }
    }

    fn count_ancestors(&mut self, snap: &DeltaSnapshot) -> R<usize> {
        let mut count = 0usize;
        let mut child_seq = snap.seq;
        let mut target = snap.source_model.clone();
        let mut expected = snap.parent_checkpoint.clone();
        while let Some(parent_id) = expected {
            let Some(dir) = target.parent() else {
                break;
            };
            self.open(dir)?;
            let Some(prev) = self
                .entries
                .iter()
                .rev()
                .find(|e| e.target_output == target && e.checkpoint_id == parent_id)
            else {
                break;
            };
            if prev.seq >= child_seq {
                break;
            }
            count += 1;
            child_seq = prev.seq;
            target = prev.source_model.clone();
            expected = prev.parent_checkpoint.clone();
        }
        Ok(count)
    }

    fn commit_rollback(
        &mut self,
        model_path: &Path,
        reverted_for_model: &[String],
        snap: &DeltaSnapshot,
    ) -> R<()> {
        let model_canon = canonical_or_abs(model_path);
        let continuation = if let Some(parent_id) = &snap.parent_checkpoint
            && snap.source_model != model_canon
        {
            if let Some(src_dir) = snap.source_model.parent() {
                self.open(src_dir)?;
                self.entries
                    .iter()
                    .rev()
                    .find(|e| e.target_output == snap.source_model && e.checkpoint_id == *parent_id)
                    .cloned()
                    .map(|mut parent| {
                        parent.target_output = model_canon.clone();
                        parent
                    })
            } else {
                None
            }
        } else {
            None
        };

        let dir = model_canon
            .parent()
            .ok_or("missing model directory")?
            .to_path_buf();
        self.open(&dir)?;
        self.entries.retain(|e| {
            !(e.target_output == model_canon && reverted_for_model.contains(&e.checkpoint_id))
        });
        if let Some(cont) = continuation
            && !self
                .entries
                .iter()
                .any(|e| e.target_output == model_canon && e.checkpoint_id == cont.checkpoint_id)
        {
            let insert_at = self
                .entries
                .iter()
                .position(|e| e.seq > cont.seq)
                .unwrap_or(self.entries.len());
            self.entries.insert(insert_at, cont);
        }

        let journal = journal_path_for_dir(&dir);
        if self.entries.is_empty() {
            if journal.try_exists()? {
                std::fs::remove_file(&journal)?;
            }
        } else {
            let (bytes, count) = encode_journal(self.entries.iter().rev())?;
            let skip = self.entries.len() - count;
            crate::contract_types::atomic_write(&journal, &bytes)?;
            self.entries.drain(..skip);
        }
        Ok(())
    }
}

struct RollbackPlan {
    snap: DeltaSnapshot,
    reverted_ops: Vec<String>,
    reverted_for_model: Vec<String>,
    remaining: usize,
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

    let RollbackPlan {
        snap,
        reverted_ops,
        reverted_for_model,
        remaining,
    } = {
        let mut store = tx.lock().unwrap();
        store.plan_rollback_chain(model_path, steps, cp_arg)?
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
        let mut store = tx.lock().unwrap();
        store.commit_rollback(model_path, &reverted_for_model, &snap)?;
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
    use crate::model::{Mesh, World, validate_pose_integrity};
    use std::fs;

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
    fn undo_follows_the_model_across_directories_and_past_24_edits() -> R<()> {
        let tmp = std::env::temp_dir().join(format!(
            "ff-tx-{:?}-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos(),
            std::process::id()
        ));
        let a = tmp.join("a");
        let b = tmp.join("b");
        fs::create_dir_all(&a)?;
        fs::create_dir_all(&b)?;
        let model = dummy_model(1);
        let mut store = TxStore::default();
        let mut source = a.join("in.glb");
        let mut first = String::new();
        for i in 1..=27 {
            let target = if i == 27 {
                b.join("final.glb")
            } else {
                a.join(format!("{i}.glb"))
            };
            let parent = store.latest_checkpoint_for(&source)?;
            let seq = store.next_seq_for(&target)?;
            let cp = store.commit(DeltaSnapshot::capture(
                &model, &source, &target, "edit", parent, seq,
            )?)?;
            if i == 1 {
                first = cp;
            }
            source = target;
        }
        let mut reopened = TxStore::default();
        let (snap, ops, _) = reopened.find_rollback_chain(&source, 27, None)?;
        assert_eq!(ops.len(), 27);
        assert_eq!(snap.checkpoint_id, first);
        assert!(
            reopened
                .find_rollback_chain(&a.join("1.glb"), 1, Some("cp-0002"))
                .is_err()
        );
        let journal = journal_path_for_dir(&a);
        fs::write(&journal, b"broken")?;
        assert!(
            TxStore::default()
                .next_seq_for(&a.join("more.glb"))
                .is_err()
        );
        assert_eq!(fs::read(&journal)?, b"broken");
        fs::remove_file(journal)?;
        fs::remove_file(journal_path_for_dir(&b))?;
        fs::remove_dir(a)?;
        fs::remove_dir(b)?;
        fs::remove_dir(tmp)?;
        Ok(())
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

    fn write_minimal_glb(path: &Path) -> R<()> {
        let doc = obj([
            ("asset", obj([("version", st("2.0"))])),
            ("buffers", arr([obj([("byteLength", num(0))])])),
            ("scenes", arr([obj([("nodes", arr([num(0)]))])])),
            ("scene", num(0)),
            (
                "nodes",
                arr([obj([
                    ("name", st("Root")),
                    ("translation", nums([0.0, 0.0, 0.0])),
                    ("rotation", nums([0.0, 0.0, 0.0, 1.0])),
                    ("scale", nums([1.0, 1.0, 1.0])),
                ])]),
            ),
        ]);
        let out = crate::model::write_glb(doc, &[], &[], path)?;
        out.finish()?;
        Ok(())
    }

    #[test]
    fn in_place_undo_pops_checkpoints_across_chained_and_same_file_edits() -> R<()> {
        let tmp =
            std::env::temp_dir().join(format!("ff_tx_inplace_undo_pop_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp)?;

        // Case 1: chained edits a.glb -> b.glb (cp-0001) -> c.glb (cp-0002), then two in-place undos on c.glb.
        let a = tmp.join("a.glb");
        let b = tmp.join("b.glb");
        let c = tmp.join("c.glb");
        write_minimal_glb(&a)?;
        write_minimal_glb(&b)?;
        write_minimal_glb(&c)?;

        let mut ma = Model::load(&a)?;
        ma.rest[0].t = V(1.0, 0.0, 0.0);
        let mut mb = Model::load(&b)?;
        mb.rest[0].t = V(2.0, 0.0, 0.0);

        let tx = Mutex::new(TxStore::default());
        {
            let mut store = tx.lock().unwrap();
            let p1 = store.latest_checkpoint_for(&a)?;
            let s1 = store.next_seq_for(&b)?;
            store.commit(DeltaSnapshot::capture(&ma, &a, &b, "clip-edit", p1, s1)?)?;
            let p2 = store.latest_checkpoint_for(&b)?;
            let s2 = store.next_seq_for(&c)?;
            store.commit(DeltaSnapshot::capture(&mb, &b, &c, "clip-edit", p2, s2)?)?;
        }

        let u1_req = obj([
            ("model", st(&c.to_string_lossy())),
            ("in_place", J::Bool(true)),
            ("steps", num(1)),
        ]);
        let (u1_res, _) = execute_undo(&u1_req, Arc::new(Model::load(&c)?), &tx)?;
        assert_eq!(u1_res["checkpoint_id"].s()?, "cp-0002");
        assert_eq!(u1_res["remaining_checkpoints"].u()?, 1);
        assert!((Model::load(&c)?.rest[0].t.0 - 2.0).abs() < 1e-6);

        let (u2_res, _) = execute_undo(&u1_req, Arc::new(Model::load(&c)?), &tx)?;
        assert_eq!(u2_res["checkpoint_id"].s()?, "cp-0001");
        assert_eq!(u2_res["remaining_checkpoints"].u()?, 0);
        assert!((Model::load(&c)?.rest[0].t.0 - 1.0).abs() < 1e-6);

        // Third undo on c.glb must fail cleanly, while b.glb keeps its cp-0001 checkpoint.
        assert!(execute_undo(&u1_req, Arc::new(Model::load(&c)?), &tx).is_err());
        let mut reopened = TxStore::default();
        assert_eq!(reopened.latest_checkpoint_for(&c)?, None);
        assert_eq!(
            reopened.latest_checkpoint_for(&b)?.as_deref(),
            Some("cp-0001")
        );

        // Case 2: same-file in-place edits d.glb -> d.glb -> d.glb, then step back twice and verify journal cleanup.
        let same_dir = tmp.join("same");
        fs::create_dir_all(&same_dir)?;
        let d = same_dir.join("d.glb");
        write_minimal_glb(&d)?;
        let tx_same = Mutex::new(TxStore::default());
        {
            let mut store = tx_same.lock().unwrap();
            let p1 = store.latest_checkpoint_for(&d)?;
            let s1 = store.next_seq_for(&d)?;
            store.commit(DeltaSnapshot::capture(&ma, &d, &d, "clip-edit", p1, s1)?)?;
            let p2 = store.latest_checkpoint_for(&d)?;
            let s2 = store.next_seq_for(&d)?;
            store.commit(DeltaSnapshot::capture(&mb, &d, &d, "clip-edit", p2, s2)?)?;
        }
        let d_req = obj([
            ("model", st(&d.to_string_lossy())),
            ("in_place", J::Bool(true)),
            ("steps", num(1)),
        ]);
        let (du1, _) = execute_undo(&d_req, Arc::new(Model::load(&d)?), &tx_same)?;
        assert_eq!(du1["checkpoint_id"].s()?, "cp-0002");
        assert_eq!(du1["remaining_checkpoints"].u()?, 1);

        let (du2, _) = execute_undo(&d_req, Arc::new(Model::load(&d)?), &tx_same)?;
        assert_eq!(du2["checkpoint_id"].s()?, "cp-0001");
        assert_eq!(du2["remaining_checkpoints"].u()?, 0);
        assert!(!journal_path_for_dir(&same_dir).exists());

        let _ = fs::remove_dir_all(&tmp);
        Ok(())
    }
}
