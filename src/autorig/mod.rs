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
        )?;
        total_isolated += rep.isolated_verts;
        total_smoothed += rep.smoothed_passes;
        max_inf = rep.max_influences;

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
    let qa_res = if j["rig_qa"] != J::Bool(false) {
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

pub fn execute(m: &Model, j: &J) -> R<J> {
    let mode = j["mode"].s().unwrap_or("auto");
    let has_skin = m.meshes.iter().any(|p| !p.binds.is_empty());

    let resolved_mode = match mode {
        "qa_only" => "qa_only",
        "weight_edit" => "weight_edit",
        "bind" => "bind",
        "auto" => {
            if has_skin
                && j["skeleton"] == J::Null
                && j["bones"] == J::Null
                && j["landmarks"] == J::Null
            {
                if j["weight_edit"] != J::Null && j["output"] != J::Null {
                    "weight_edit"
                } else {
                    "qa_only"
                }
            } else {
                "bind"
            }
        }
        other => return fail(&format!("unknown rig mode '{other}'")),
    };

    if resolved_mode == "qa_only" {
        let mut qa_j = qa::run_rig_qa(m, j)?;
        if crate::gate::is_gate(j) {
            let rest_world = m.world(&m.rest);
            let mut issues = Vec::new();
            if let Ok(items) = qa_j["problem_joints"].items() {
                for p in items {
                    let bname = p["bone"].s().unwrap_or("bone");
                    let collapse = p["volume_collapse_pct"].f().unwrap_or(0.0);
                    let pull = p["opposite_limb_pull_verts"].u().unwrap_or(0) as f64;
                    let spikes = p["weight_spike_verts"].u().unwrap_or(0) as f64;
                    let (metric, val, sev) = if pull > 0.0 {
                        ("opposite_limb_pull_verts", pull, 100.0 + pull)
                    } else if collapse > 12.0 {
                        ("volume_collapse_pct", collapse, collapse)
                    } else {
                        ("weight_spike_verts", spikes, spikes.max(1.0))
                    };
                    let pos = m.id(bname).ok().map(|id| rest_world[id].1.a());
                    issues.push(crate::gate::GateIssue::target(
                        metric,
                        bname,
                        sev,
                        val,
                        0,
                        vec![0],
                        pos,
                    ));
                }
            }
            return Ok(crate::gate::build_gate_report(
                qa_j["status"].s().unwrap_or("pass"),
                [0, 0],
                issues,
                crate::gate::max_issues(j),
            ));
        }
        let mut res = obj([("mode", st("qa_only"))]);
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
    let bind_mode = voxel_geodesic::BindingMode::parse(&j["binding"])?;
    let voxel_res = j["voxel_res"].opt_u(48)?;
    let falloff_power = j["falloff_power"].opt_f(4.0)?;
    if !(1.0..=12.0).contains(&falloff_power) {
        return fail("falloff_power must be 1..=12");
    }

    let grid = if bind_mode == voxel_geodesic::BindingMode::Geodesic {
        Some(voxel_geodesic::voxelize_meshes(
            &mesh_verts_world,
            &tris_refs,
            voxel_res,
        )?)
    } else {
        None
    };

    let mut mesh_weights = voxel_geodesic::bind_weights(
        grid.as_ref(),
        &built.bones,
        &mesh_verts_world,
        &tris_refs,
        bind_mode,
        falloff_power,
    )?;

    let bone_names: Vec<String> = built.bones.iter().map(|b| b.name.clone()).collect();
    let bone_parents: Vec<Option<usize>> = built.bones.iter().map(|b| b.parent).collect();
    let we_rep = weights::apply_weight_edit(
        &mut mesh_weights,
        &tris_refs,
        &bone_names,
        &bone_parents,
        &j["weight_edit"],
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
    for (node, prims) in node_to_targets {
        let w_mesh = rest_world[node];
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

        let mid = doc["nodes"].items()?[node]["mesh"].u()?;
        let mut mesh_doc = doc["meshes"].items()?[mid].clone();
        let all_node_prims = &node_prim_counts[&node];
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
            ns[node]["mesh"] = num(new_mid);
            ns[node]["skin"] = num(skin_id);
        }
    }

    crate::model::validate_doc_hierarchy(&doc)?;
    let out = write_glb(doc, &bin, &[], Path::new(out_path))?;
    let saved = Model::load(&out.tmp)?;
    let qa_res = if j["rig_qa"] != J::Bool(false) {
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
            st(match bind_mode {
                voxel_geodesic::BindingMode::Geodesic => "geodesic",
                voxel_geodesic::BindingMode::Euclidean => "euclidean",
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
