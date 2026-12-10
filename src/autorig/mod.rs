pub mod qa;
pub mod skeleton;
pub mod voxel_geodesic;
pub mod weights;

use crate::{
    R,
    assemble::accessor,
    fail,
    json::*,
    math::*,
    model::{Model, write_glb},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

fn matrix_inv_bind(w_joint: M, w_mesh: M) -> R<[f32; 16]> {
    let [x, y, z] = w_joint.0;
    if x.dot(y.cross(z)).abs() <= 1e-12 {
        return fail("singular joint transform in inverseBindMatrices");
    }
    let cols = w_mesh.0.map(|c| w_joint.inv_dir(c));
    let trans = w_joint.inv_dir(w_mesh.1 - w_joint.1);
    Ok([
        cols[0].0 as f32,
        cols[0].1 as f32,
        cols[0].2 as f32,
        0.0,
        cols[1].0 as f32,
        cols[1].1 as f32,
        cols[1].2 as f32,
        0.0,
        cols[2].0 as f32,
        cols[2].1 as f32,
        cols[2].2 as f32,
        0.0,
        trans.0 as f32,
        trans.1 as f32,
        trans.2 as f32,
        1.0,
    ])
}

fn write_skin_attributes(
    doc: &mut J,
    bin: &mut Vec<u8>,
    prim: &mut J,
    verts_len: usize,
    vert_weights: &[Vec<(usize, f64)>],
) -> R<()> {
    if let J::Obj(attrs) = &mut prim["attributes"] {
        attrs.retain(|k, _| !k.starts_with("JOINTS_") && !k.starts_with("WEIGHTS_"));
    }
    let mut joints_bytes = Vec::with_capacity(verts_len * 8);
    let mut weights_bytes = Vec::with_capacity(verts_len * 16);
    for vw in vert_weights {
        for slot in 0..4 {
            let (j_id, w) = vw.get(slot).copied().unwrap_or((0, 0.0));
            joints_bytes.extend_from_slice(&u16::try_from(j_id)?.to_le_bytes());
            weights_bytes.extend_from_slice(&(w as f32).to_le_bytes());
        }
    }
    let j_acc = accessor(doc, bin, &joints_bytes, "VEC4", verts_len, 5123)?;
    let w_acc = accessor(doc, bin, &weights_bytes, "VEC4", verts_len, 5126)?;
    prim["attributes"]["JOINTS_0"] = j_acc;
    prim["attributes"]["WEIGHTS_0"] = w_acc;
    Ok(())
}

fn resolve_target_meshes(m: &Model, j: &J) -> R<Vec<usize>> {
    if j["mesh_nodes"] == J::Null {
        return Ok((0..m.meshes.len()).collect());
    }
    let mut wanted = BTreeSet::new();
    for v in j["mesh_nodes"].items()? {
        wanted.insert(m.id(v.s()?)?);
    }
    let out: Vec<usize> = m
        .meshes
        .iter()
        .enumerate()
        .filter(|(_, mesh)| wanted.contains(&mesh.node))
        .map(|(i, _)| i)
        .collect();
    if out.is_empty() {
        return fail("mesh_nodes matched no primitives");
    }
    Ok(out)
}

fn execute_weight_edit_only(m: &Model, j: &J) -> R<J> {
    if m.meshes.iter().all(|p| p.binds.is_empty()) {
        return fail("mode 'weight_edit' requires an already skinned model");
    }
    let out_path = j["output"].s()?;
    let target_indices = resolve_target_meshes(m, j)?;
    let target_set: BTreeSet<usize> = target_indices.iter().copied().collect();

    let mut doc = m.doc.clone();
    let mut bin = m.bin.clone();
    let mut total_isolated = 0usize;
    let mut total_smoothed = 0usize;
    let mut max_inf = 4usize;
    let mut branch_source = J::Null;

    let mut node_meshes: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for &mi in &target_indices {
        node_meshes.entry(m.meshes[mi].node).or_default().push(mi);
    }

    for (node, prim_indices) in node_meshes {
        let mut mesh_weights = Vec::with_capacity(prim_indices.len());
        let mut tris_refs: Vec<&[[usize; 3]]> = Vec::with_capacity(prim_indices.len());
        let first_binds = &m.meshes[prim_indices[0]].binds;
        if first_binds.is_empty() {
            continue;
        }
        let local_names: Vec<String> = first_binds
            .iter()
            .map(|&(id, _)| m.names[id].clone())
            .collect();
        let node_to_local: BTreeMap<usize, usize> = first_binds
            .iter()
            .enumerate()
            .map(|(li, &(nid, _))| (nid, li))
            .collect();
        let local_parents: Vec<Option<usize>> = first_binds
            .iter()
            .map(|&(nid, _)| m.parent[nid].and_then(|p| node_to_local.get(&p).copied()))
            .collect();

        for &mi in &prim_indices {
            mesh_weights.push(m.meshes[mi].weights.clone());
            tris_refs.push(&m.meshes[mi].triangles);
        }

        let rep = weights::apply_weight_edit(
            &mut mesh_weights,
            &tris_refs,
            &local_names,
            &local_parents,
            &j["weight_edit"],
            &j["branches"],
        )?;
        total_isolated += rep.isolated_verts;
        total_smoothed += rep.smoothed_passes;
        max_inf = rep.max_influences;
        // shortcut: keeps the last skinned node's report; upgrade to a union if nodes carry
        // different skins
        if rep.branch_source != J::Null {
            branch_source = rep.branch_source;
        }

        let mid = doc["nodes"].items()?[node]["mesh"].u()?;
        let mut mesh_doc = doc["meshes"].items()?[mid].clone();
        if let J::Arr(ps) = &mut mesh_doc["primitives"] {
            for (k, &mi) in prim_indices.iter().enumerate() {
                if target_set.contains(&mi) {
                    write_skin_attributes(
                        &mut doc,
                        &mut bin,
                        &mut ps[k],
                        m.meshes[mi].verts.len(),
                        &mesh_weights[k],
                    )?;
                }
            }
        }
        let new_mid = doc["meshes"].push(mesh_doc)?;
        if let J::Arr(ns) = &mut doc["nodes"] {
            ns[node]["mesh"] = num(new_mid);
        }
    }

    crate::model::validate_doc_hierarchy(&doc)?;
    let out = write_glb(doc, &bin, &[], Path::new(out_path))?;
    let saved = Model::load(&out.tmp)?;
    let qa_res = if j["rig_qa"] == J::Bool(true) {
        Some(qa::run_rig_qa(&saved, j)?)
    } else {
        None
    };
    out.finish()?;

    let mut res = obj([
        ("mode", st("weight_edit")),
        (
            "weight_edit",
            obj([
                ("isolated_verts", num(total_isolated)),
                ("smoothed_passes", num(total_smoothed)),
                ("max_influences", num(max_inf)),
            ]),
        ),
    ]);
    if branch_source != J::Null {
        res["weight_edit"]["branch_source"] = branch_source;
    }
    if let Some(mut qa_j) = qa_res {
        if qa_j["suggested_patches"] != J::Null {
            res["suggested_patches"] = qa_j["suggested_patches"].clone();
            if let J::Obj(o) = &mut qa_j {
                o.remove("suggested_patches");
            }
        }
        res["rig_qa"] = qa_j;
    }
    Ok(res)
}

/// Drops the target meshes' old skins and the joint nodes only they used. Returns the node
/// remap and what was removed or renamed (Null when nothing was).
fn strip_orphaned_rig(
    m: &Model,
    doc: &mut J,
    target_mesh_nodes: &BTreeSet<usize>,
    new_bone_names: &BTreeSet<String>,
) -> R<(Vec<Option<usize>>, J)> {
    let old_node_count = doc["nodes"].list()?.len();
    let old_skin_count = doc["skins"].list()?.len();
    if old_node_count == 0 || old_skin_count == 0 {
        return Ok(((0..old_node_count).map(Some).collect(), J::Null));
    }

    let mut target_old_skins = BTreeSet::new();
    let mut non_target_skins = BTreeSet::new();
    for (ni, node_j) in doc["nodes"].items()?.iter().enumerate() {
        if node_j["skin"] != J::Null {
            let sid = node_j["skin"].u()?;
            if target_mesh_nodes.contains(&ni) {
                target_old_skins.insert(sid);
            } else {
                non_target_skins.insert(sid);
            }
        }
    }

    let mut dead_skins: BTreeSet<usize> = target_old_skins
        .difference(&non_target_skins)
        .copied()
        .collect();
    if dead_skins.is_empty() {
        return Ok(((0..old_node_count).map(Some).collect(), J::Null));
    }

    let skins_slice = doc["skins"].items()?;
    let mut candidate_dead_nodes = BTreeSet::new();
    for &sid in &dead_skins {
        if let Some(s) = skins_slice.get(sid) {
            for jv in s["joints"].list()? {
                candidate_dead_nodes.insert(jv.u()?);
            }
            if s["skeleton"] != J::Null {
                candidate_dead_nodes.insert(s["skeleton"].u()?);
            }
        }
    }

    for (sid, s) in skins_slice.iter().enumerate() {
        if dead_skins.contains(&sid) || non_target_skins.contains(&sid) {
            continue;
        }
        let mut touches_dead =
            s["skeleton"] != J::Null && candidate_dead_nodes.contains(&s["skeleton"].u()?);
        if !touches_dead {
            for jv in s["joints"].list()? {
                if candidate_dead_nodes.contains(&jv.u()?) {
                    touches_dead = true;
                    break;
                }
            }
        }
        if touches_dead {
            dead_skins.insert(sid);
            for jv in s["joints"].list()? {
                candidate_dead_nodes.insert(jv.u()?);
            }
            if s["skeleton"] != J::Null {
                candidate_dead_nodes.insert(s["skeleton"].u()?);
            }
        }
    }

    let mut kept_skin_nodes = BTreeSet::new();
    for (sid, s) in skins_slice.iter().enumerate() {
        if dead_skins.contains(&sid) {
            continue;
        }
        for jv in s["joints"].list()? {
            kept_skin_nodes.insert(jv.u()?);
        }
        if s["skeleton"] != J::Null {
            kept_skin_nodes.insert(s["skeleton"].u()?);
        }
    }

    let nodes_slice = doc["nodes"].items()?;
    let mut children_of = vec![Vec::new(); old_node_count];
    for (i, n) in nodes_slice.iter().enumerate() {
        for c in n["children"].list()? {
            let ci = c.u()?;
            if ci < old_node_count {
                children_of[i].push(ci);
            }
        }
    }

    let has_payload = |i: usize, n: &J| -> bool {
        target_mesh_nodes.contains(&i)
            || kept_skin_nodes.contains(&i)
            || n["mesh"] != J::Null
            || n["camera"] != J::Null
            || n["extensions"] != J::Null
    };

    let mut keep_node = vec![true; old_node_count];
    for &i in m.order.iter().rev() {
        if i >= old_node_count {
            continue;
        }
        let n = &nodes_slice[i];
        let has_kept_child = children_of[i].iter().any(|&c| keep_node[c]);
        if candidate_dead_nodes.contains(&i) {
            keep_node[i] = has_payload(i, n) || has_kept_child;
        } else {
            keep_node[i] = children_of[i].is_empty() || has_kept_child || has_payload(i, n);
        }
    }

    let mut removed = obj([("skins", num(dead_skins.len()))]);
    let gone: Vec<J> = (0..old_node_count)
        .filter(|&i| !keep_node[i])
        .map(|i| nodes_slice[i]["name"].s().map_or_else(|_| num(i), st))
        .collect();
    if !gone.is_empty() {
        removed["nodes"] = arr(gone);
    }

    let mut node_remap = vec![None; old_node_count];
    let mut new_idx = 0usize;
    for (i, &k) in keep_node.iter().enumerate() {
        if k {
            node_remap[i] = Some(new_idx);
            new_idx += 1;
        }
    }

    let old_skins_vec = match std::mem::take(&mut doc["skins"]) {
        J::Arr(v) => v,
        _ => Vec::new(),
    };
    let mut skin_remap = vec![None; old_skin_count];
    let mut compacted_skins = Vec::with_capacity(old_skin_count);
    for (sid, mut s) in old_skins_vec.into_iter().enumerate() {
        if dead_skins.contains(&sid) {
            continue;
        }
        let mut joints = Vec::new();
        for jv in s["joints"].list()? {
            let nj = node_remap
                .get(jv.u()?)
                .and_then(|&x| x)
                .ok_or("kept skin joint missing after rig compaction")?;
            joints.push(num(nj));
        }
        if let J::Obj(o) = &mut s {
            o.insert("joints".into(), J::Arr(joints));
            let old_sk = match o.get("skeleton") {
                Some(v) if *v != J::Null => Some(v.u()?),
                _ => None,
            };
            if let Some(old_sk) = old_sk {
                if let Some(nsk) = node_remap.get(old_sk).and_then(|&x| x) {
                    o.insert("skeleton".into(), num(nsk));
                } else {
                    o.remove("skeleton");
                }
            }
        }
        skin_remap[sid] = Some(compacted_skins.len());
        compacted_skins.push(s);
    }
    doc["skins"] = J::Arr(compacted_skins);

    let old_nodes_vec = match std::mem::take(&mut doc["nodes"]) {
        J::Arr(v) => v,
        _ => Vec::new(),
    };
    let mut compacted_nodes = Vec::with_capacity(new_idx);
    let mut renamed = Vec::new();
    for (old_i, mut n) in old_nodes_vec.into_iter().enumerate() {
        if !keep_node[old_i] {
            continue;
        }
        if let J::Obj(o) = &mut n {
            let rename_to = if candidate_dead_nodes.contains(&old_i) {
                match o.get("name") {
                    Some(J::Str(name)) if new_bone_names.contains(name) => {
                        Some((name.clone(), format!("{name}_old_{old_i}")))
                    }
                    _ => None,
                }
            } else {
                None
            };
            if let Some((was, now)) = rename_to {
                o.insert("name".into(), st(&now));
                renamed.push(arr([st(&was), st(&now)]));
            }

            let remapped_ch = match o.get("children") {
                Some(ch_val) if *ch_val != J::Null => {
                    let mut new_ch = Vec::new();
                    for cv in ch_val.items()? {
                        if let Some(nc) = node_remap.get(cv.u()?).and_then(|&x| x) {
                            new_ch.push(num(nc));
                        }
                    }
                    Some(new_ch)
                }
                _ => None,
            };
            if let Some(new_ch) = remapped_ch {
                if new_ch.is_empty() {
                    o.remove("children");
                } else {
                    o.insert("children".into(), J::Arr(new_ch));
                }
            }

            if target_mesh_nodes.contains(&old_i) {
                o.remove("skin");
            } else {
                let old_skin = match o.get("skin") {
                    Some(sk_val) if *sk_val != J::Null => Some(sk_val.u()?),
                    _ => None,
                };
                if let Some(old_s) = old_skin {
                    let ns = skin_remap
                        .get(old_s)
                        .and_then(|&x| x)
                        .ok_or("kept node skin missing after rig compaction")?;
                    o.insert("skin".into(), num(ns));
                }
            }
        }
        compacted_nodes.push(n);
    }
    doc["nodes"] = J::Arr(compacted_nodes);
    if !renamed.is_empty() {
        removed["renamed_nodes"] = arr(renamed);
    }

    if let J::Arr(scenes) = &mut doc["scenes"] {
        for sc in scenes {
            if sc["nodes"] != J::Null {
                let mut new_roots = Vec::new();
                for rv in sc["nodes"].items()? {
                    if let Some(nr) = node_remap.get(rv.u()?).and_then(|&x| x) {
                        new_roots.push(num(nr));
                    }
                }
                sc["nodes"] = J::Arr(new_roots);
            }
        }
    }

    if let J::Arr(anims) = &mut doc["animations"] {
        let mut kept_anims = Vec::with_capacity(anims.len());
        let (mut dropped_channels, mut dropped_anims) = (0usize, Vec::new());
        for (ai, mut anim) in std::mem::take(anims).into_iter().enumerate() {
            let mut kept_channels = Vec::new();
            for mut ch in anim["channels"].list()?.iter().cloned() {
                if ch["target"]["node"] == J::Null {
                    kept_channels.push(ch);
                } else {
                    let old_n = ch["target"]["node"].u()?;
                    if let Some(nn) = node_remap.get(old_n).and_then(|&x| x) {
                        ch["target"]["node"] = num(nn);
                        kept_channels.push(ch);
                    } else {
                        dropped_channels += 1;
                    }
                }
            }
            if !kept_channels.is_empty() {
                anim["channels"] = J::Arr(kept_channels);
                kept_anims.push(anim);
            } else {
                dropped_anims.push(anim["name"].s().map_or_else(|_| num(ai), st));
            }
        }
        if dropped_channels > 0 {
            removed["animation_channels"] = num(dropped_channels);
        }
        if !dropped_anims.is_empty() {
            removed["animations"] = arr(dropped_anims);
        }
        if kept_anims.is_empty() {
            if let J::Obj(root) = doc {
                root.remove("animations");
            }
        } else {
            doc["animations"] = J::Arr(kept_anims);
        }
    }

    Ok((node_remap, removed))
}

/// Every key of the request's `branches` map names one of `names`.
fn check_branch_map(j: &J, names: &[String]) -> R<()> {
    if let Ok(map) = j["branches"].obj() {
        for k in map.keys() {
            if !names.contains(k) {
                return fail(&format!(
                    "branches: unknown bone '{k}'{}",
                    crate::discovery::name_help(k, names.iter().map(String::as_str))
                ));
            }
        }
    }
    Ok(())
}

/// Skin weights copied by vertex index from a GLB the caller skinned: model primitive `mi` takes
/// `src` primitive `mi`, each source joint mapped by node name to the bone of that name.
fn weights_from(
    m: &Model,
    targets: &[usize],
    bone_names: &[String],
    path: &str,
) -> R<Vec<Vec<Vec<(usize, f64)>>>> {
    let src = Model::load(Path::new(path))?;
    if src.meshes.len() != m.meshes.len() {
        return fail(&format!(
            "weights_from {path}: {} mesh primitives, the model has {}",
            src.meshes.len(),
            m.meshes.len()
        ));
    }
    let mut out = Vec::with_capacity(targets.len());
    for &mi in targets {
        let (from, to) = (&src.meshes[mi], &m.meshes[mi]);
        if from.verts.len() != to.verts.len() {
            return fail(&format!(
                "weights_from {path}: primitive {mi} has {} vertices, the model has {}",
                from.verts.len(),
                to.verts.len()
            ));
        }
        if from.binds.is_empty() {
            return fail(&format!("weights_from {path}: primitive {mi} has no skin"));
        }
        // a skin joint with no weight on any vertex (root, IK helper) needs no matching bone
        let slot_bone: Vec<Option<usize>> = from
            .binds
            .iter()
            .map(|&(node, _)| bone_names.iter().position(|n| *n == src.names[node]))
            .collect();
        let mut prim = Vec::with_capacity(from.weights.len());
        for ws in &from.weights {
            let mut row = Vec::with_capacity(ws.len());
            for &(slot, w) in ws {
                let bone = slot_bone
                    .get(slot)
                    .ok_or("weights_from: JOINTS_0 index past the skin's joints")?;
                match bone {
                    Some(b) => row.push((*b, w)),
                    None if w > 0.0 => {
                        let name = &src.names[from.binds[slot].0];
                        return fail(&format!(
                            "weights_from {path}: joint '{name}' is not a rig bone{}",
                            crate::discovery::name_help(
                                name,
                                bone_names.iter().map(String::as_str)
                            )
                        ));
                    }
                    None => {}
                }
            }
            prim.push(row);
        }
        out.push(prim);
    }
    Ok(out)
}

pub fn execute(m: &Model, j: &J) -> R<J> {
    let mode = j["mode"].s().unwrap_or("auto");
    let has_skin = m.meshes.iter().any(|p| !p.binds.is_empty());
    let wants_twist = j["twist_bones"] != J::Null
        && j["twist_bones"] != J::Bool(false)
        && !j["twist_bones"].items().is_ok_and(|a| a.is_empty());

    if mode == "weight_edit" && wants_twist {
        return fail(
            "mode 'weight_edit' cannot add twist_bones; use mode 'bind' or 'auto' to rebuild skeleton with twist bones",
        );
    }

    let resolved_mode = match mode {
        "qa_only" => "qa_only",
        "weight_edit" => "weight_edit",
        "bind" => "bind",
        "auto" => {
            if has_skin
                && j["skeleton"] == J::Null
                && j["bones"] == J::Null
                && j["landmarks"] == J::Null
                && j["weights_from"] == J::Null
                && !wants_twist
            {
                let used = if j["weight_edit"] != J::Null && j["output"] != J::Null {
                    "weight_edit"
                } else {
                    "qa_only"
                };
                crate::system::adjusted(
                    "mode",
                    st("auto"),
                    st(used),
                    "model_already_skinned",
                );
                used
            } else {
                "bind"
            }
        }
        other => return fail(&format!("unknown rig mode '{other}'")),
    };
    if resolved_mode != "bind" {
        check_branch_map(j, &m.names)?;
    }

    if resolved_mode == "qa_only" {
        if j["weight_edit"] != J::Null {
            let we = j["weight_edit"].clone();
            crate::system::adjusted("weight_edit", we, J::Null, "qa_only_mode");
        }
        // auto on a skinned model: `output` gets the input rig, the product a batch step expects
        let copy = match j["output"].s() {
            Ok(p) if mode == "auto" => {
                Some(write_glb(m.doc.clone(), &m.bin, &[], Path::new(p))?)
            }
            Ok(p) => {
                crate::system::adjusted("output", st(p), J::Null, "qa_only_mode");
                None
            }
            Err(_) => None,
        };
        let mut qa_j = qa::run_rig_qa(m, j)?;
        let copied = copy.is_some();
        if let Some(out) = copy {
            out.finish()?;
        }
        if crate::gate::is_gate(j) {
            if j["thresholds"] == J::Null {
                crate::system::adjusted(
                    "output_mode",
                    j["output_mode"].clone(),
                    st("advisory"),
                    "gate_needs_thresholds",
                );
            } else {
                let rest_world = m.world(&m.rest);
                let sev = |metric: &str, val: f64| match metric {
                    "opposite_limb_pull_verts" | "total_opposite_pull_verts" => 100.0 + val,
                    "volume_collapse_pct" | "max_volume_collapse_pct" => val,
                    _ => val.max(1.0),
                };
                // mesh-wide measurements past a bound: every number behind the status shows
                let mut issues = Vec::new();
                for k in qa_j["over"].list()? {
                    let metric = k.s()?;
                    let val = qa_j[metric].f()?;
                    issues.push(crate::gate::GateIssue::target(
                        metric,
                        "mesh",
                        sev(metric, val),
                        val,
                        0,
                        vec![0],
                        None,
                    ));
                }
                // with thresholds every listed joint is past a bound named first in its `over`
                for p in qa_j["problem_joints"].list()? {
                    let bname = p["bone"].s()?;
                    let metric = p["over"].items()?[0].s()?;
                    let val = p[metric].f()?;
                    let pos = m.id(bname).ok().map(|id| rest_world[id].1.a());
                    issues.push(crate::gate::GateIssue::target(
                        metric,
                        bname,
                        sev(metric, val),
                        val,
                        0,
                        vec![0],
                        pos,
                    ));
                }
                return Ok(crate::gate::build_gate_report(
                    qa_j["status"].s()?,
                    [0, 0],
                    issues,
                    crate::gate::max_issues(j),
                ));
            }
        }
        let mut res = obj([("mode", st("qa_only"))]);
        if copied {
            res["output_written"] = st("input_unchanged");
        }
        if qa_j["suggested_patches"] != J::Null {
            res["suggested_patches"] = qa_j["suggested_patches"].clone();
            if let J::Obj(o) = &mut qa_j {
                o.remove("suggested_patches");
            }
        }
        res["rig_qa"] = qa_j;
        return Ok(res);
    }

    if resolved_mode == "weight_edit" {
        return execute_weight_edit_only(m, j);
    }

    let out_path = j["output"]
        .s()
        .map_err(|_| "rig bind/auto on static mesh requires 'output' path")?;

    let target_indices = resolve_target_meshes(m, j)?;
    let rest_world = m.world(&m.rest);

    let mut mesh_verts_world = Vec::with_capacity(target_indices.len());
    let mut tris_refs: Vec<&[[usize; 3]]> = Vec::with_capacity(target_indices.len());
    for &mi in &target_indices {
        let mesh = &m.meshes[mi];
        let w = rest_world[mesh.node];
        mesh_verts_world.push(mesh.verts.iter().map(|&v| w.pt(v)).collect::<Vec<_>>());
        tris_refs.push(&mesh.triangles);
    }

    let built = skeleton::generate(m, &rest_world, &target_indices, j, &mesh_verts_world)?;
    let bone_names: Vec<String> = built.bones.iter().map(|b| b.name.clone()).collect();
    check_branch_map(j, &bone_names)?;
    let bind_mode = voxel_geodesic::BindingMode::parse(&j["binding"])?;
    let voxel_res = j["voxel_res"].opt_u(48)?;
    let falloff_power = j["falloff_power"].opt_f(4.0)?;

    let (grid, mut mesh_weights) = if let Ok(src) = j["weights_from"].s() {
        for k in ["binding", "voxel_res", "falloff_power"] {
            if j[k] != J::Null {
                crate::system::adjusted(k, j[k].clone(), J::Null, "weights_from_given");
            }
        }
        (None, weights_from(m, &target_indices, &bone_names, src)?)
    } else {
        let grid = if bind_mode == voxel_geodesic::BindingMode::Geodesic {
            let fields = built.bones.iter().filter(|b| !b.is_twist).count();
            Some(voxel_geodesic::voxelize_meshes(
                &mesh_verts_world,
                &tris_refs,
                voxel_res,
                fields,
            )?)
        } else {
            None
        };
        let w = voxel_geodesic::bind_weights(
            grid.as_ref(),
            &built.bones,
            &mesh_verts_world,
            &tris_refs,
            bind_mode,
            falloff_power,
        )?;
        (grid, w)
    };

    let bone_parents: Vec<Option<usize>> = built.bones.iter().map(|b| b.parent).collect();
    let we_rep = weights::apply_weight_edit(
        &mut mesh_weights,
        &tris_refs,
        &bone_names,
        &bone_parents,
        &j["weight_edit"],
        &j["branches"],
    )?;

    // Build updated glTF 2.0 doc + bin
    let mut doc = m.doc.clone();
    let mut bin = m.bin.clone();

    if doc["skins"] == J::Null {
        doc["skins"] = arr(Vec::<J>::new());
    }
    if doc["scenes"].list()?.is_empty() {
        doc["scenes"] = arr([obj([(
            "nodes",
            arr(m
                .order
                .iter()
                .filter(|&&i| m.parent[i].is_none())
                .map(|&i| num(i))),
        )])]);
    }
    let scene_idx = doc["scene"].opt_u(0)?;

    let target_mesh_nodes: BTreeSet<usize> =
        target_indices.iter().map(|&mi| m.meshes[mi].node).collect();
    let new_bone_name_set: BTreeSet<String> = bone_names.iter().cloned().collect();
    let (node_remap, removed) =
        strip_orphaned_rig(m, &mut doc, &target_mesh_nodes, &new_bone_name_set)?;
    if doc["skins"] == J::Null {
        doc["skins"] = arr(Vec::<J>::new());
    }

    // Append bone nodes to doc["nodes"]
    let bone_base = doc["nodes"].items()?.len();
    let mut bone_children = vec![Vec::new(); built.bones.len()];
    for (i, b) in built.bones.iter().enumerate() {
        if let Some(p) = b.parent {
            bone_children[p].push(bone_base + i);
        }
    }
    let mut joint_node_ids = Vec::with_capacity(built.bones.len());
    for (i, b) in built.bones.iter().enumerate() {
        let tr = built.local[i];
        let mut node_obj = obj([
            ("name", st(&b.name)),
            ("translation", nums(tr.t.a())),
            ("rotation", nums(tr.q.a())),
        ]);
        if !bone_children[i].is_empty() {
            node_obj["children"] = arr(bone_children[i].iter().copied().map(num));
        }
        let nid = doc["nodes"].push(node_obj)?;
        joint_node_ids.push(nid);
    }

    // Add root bones to default scene
    for (i, b) in built.bones.iter().enumerate() {
        if b.parent.is_none()
            && let J::Arr(scenes) = &mut doc["scenes"]
            && let Some(sc) = scenes.get_mut(scene_idx)
        {
            sc["nodes"].push(num(joint_node_ids[i]))?;
        }
    }

    // Group target primitives by glTF mesh node so each node receives a standard skin + inverseBindMatrices
    let mut node_to_targets: BTreeMap<usize, Vec<(usize, usize)>> = BTreeMap::new();
    for (ti, &mi) in target_indices.iter().enumerate() {
        node_to_targets
            .entry(m.meshes[mi].node)
            .or_default()
            .push((mi, ti));
    }

    // Map each mesh node -> primitive ordinal within its glTF mesh
    let mut node_prim_counts: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (mi, mesh) in m.meshes.iter().enumerate() {
        node_prim_counts.entry(mesh.node).or_default().push(mi);
    }

    let mut skin_count = 0usize;
    for (old_node, prims) in node_to_targets {
        let doc_node = node_remap
            .get(old_node)
            .and_then(|&x| x)
            .ok_or("target mesh node missing after rig compaction")?;
        let w_mesh = rest_world[old_node];
        let mut ibm_bytes = Vec::with_capacity(built.bones.len() * 64);
        for &w_j in &built.world {
            let mat = matrix_inv_bind(w_j, w_mesh)?;
            for x in mat {
                ibm_bytes.extend_from_slice(&x.to_le_bytes());
            }
        }
        let ibm_acc = accessor(
            &mut doc,
            &mut bin,
            &ibm_bytes,
            "MAT4",
            built.bones.len(),
            5126,
        )?;
        let root_nid = built
            .bones
            .iter()
            .position(|b| b.parent.is_none())
            .map_or(joint_node_ids[0], |i| joint_node_ids[i]);
        let skin_obj = obj([
            ("skeleton", num(root_nid)),
            ("joints", arr(joint_node_ids.iter().copied().map(num))),
            ("inverseBindMatrices", ibm_acc),
        ]);
        let skin_id = doc["skins"].push(skin_obj)?;
        skin_count += 1;

        let mid = doc["nodes"].items()?[doc_node]["mesh"].u()?;
        let mut mesh_doc = doc["meshes"].items()?[mid].clone();
        let all_node_prims = &node_prim_counts[&old_node];
        if let J::Arr(ps) = &mut mesh_doc["primitives"] {
            for (mi, ti) in prims {
                let prim_pos = all_node_prims
                    .iter()
                    .position(|&x| x == mi)
                    .ok_or("mesh primitive index mismatch")?;
                if let Some(p_doc) = ps.get_mut(prim_pos) {
                    write_skin_attributes(
                        &mut doc,
                        &mut bin,
                        p_doc,
                        m.meshes[mi].verts.len(),
                        &mesh_weights[ti],
                    )?;
                }
            }
        }
        let new_mid = doc["meshes"].push(mesh_doc)?;
        if let J::Arr(ns) = &mut doc["nodes"] {
            ns[doc_node]["mesh"] = num(new_mid);
            ns[doc_node]["skin"] = num(skin_id);
        }
    }

    crate::model::validate_doc_hierarchy(&doc)?;
    let out = write_glb(doc, &bin, &[], Path::new(out_path))?;
    let saved = Model::load(&out.tmp)?;
    let qa_res = if j["rig_qa"] == J::Bool(true) {
        Some(qa::run_rig_qa(&saved, j)?)
    } else {
        None
    };
    out.finish()?;

    let twist_count = built.bones.iter().filter(|b| b.is_twist).count();
    let mut res = obj([
        ("mode", st(resolved_mode)),
        ("skeleton_kind", st(&built.skeleton_kind)),
        ("bones_created", num(built.bones.len())),
        ("twist_bones_created", num(twist_count)),
        ("skins_created", num(skin_count)),
        ("joints", arr(bone_names.iter().map(|s| st(s)))),
        ("symmetry_x", J::Num(built.symmetry_x)),
        ("front", nums(built.front.a())),
        (
            "binding",
            st(if j["weights_from"] != J::Null {
                "weights_from"
            } else {
                match bind_mode {
                    voxel_geodesic::BindingMode::Geodesic => "geodesic",
                    voxel_geodesic::BindingMode::Euclidean => "euclidean",
                }
            }),
        ),
        (
            "voxel_res",
            grid.as_ref().map_or(J::Null, |_| num(voxel_res)),
        ),
        (
            "surface_voxels",
            grid.as_ref().map_or(J::Null, |g| num(g.surface_voxels)),
        ),
        (
            "solid_voxels",
            grid.as_ref().map_or(J::Null, |g| num(g.solid_voxels)),
        ),
        (
            "weight_edit",
            obj([
                ("isolated_verts", num(we_rep.isolated_verts)),
                ("smoothed_passes", num(we_rep.smoothed_passes)),
                ("max_influences", num(we_rep.max_influences)),
                (
                    "mean_influences_per_vert",
                    J::Num(we_rep.mean_influences_per_vert),
                ),
            ]),
        ),
    ]);
    if we_rep.branch_source != J::Null {
        res["weight_edit"]["branch_source"] = we_rep.branch_source;
    }
    if removed != J::Null {
        res["removed"] = removed;
    }
    if !built.estimated.is_empty() {
        res["estimated_joints"] = arr(built.estimated.iter().map(|s| st(s)));
    }
    if !built.mirrored.is_empty() {
        res["mirrored_landmarks"] = arr(built.mirrored.iter().map(|s| st(s)));
    }
    if let Some(mut qa_j) = qa_res {
        if qa_j["suggested_patches"] != J::Null {
            res["suggested_patches"] = qa_j["suggested_patches"].clone();
            if let J::Obj(o) = &mut qa_j {
                o.remove("suggested_patches");
            }
        }
        res["rig_qa"] = qa_j;
    }
    Ok(res)
}
