use crate::{
    R,
    autorig::skeleton::{branch_of, branch_report, branches_incompatible},
    fail,
    json::*,
};
use std::collections::{BTreeMap, BTreeSet};

pub struct WeightEditReport {
    pub isolated_verts: usize,
    pub smoothed_passes: usize,
    pub max_influences: usize,
    pub mean_influences_per_vert: f64,
    /// `isolate_branches: true` only: bones whose branch came from the caller or the fallback.
    pub branch_source: J,
}

fn normalize_and_clamp(ws: &mut Vec<(usize, f64)>, max_influences: usize, min_weight: f64) {
    ws.retain(|&(_, w)| w.is_finite() && w > 0.0);
    if ws.is_empty() {
        ws.push((0, 1.0));
        return;
    }
    // Collapse duplicate bone entries deterministically
    let mut map: BTreeMap<usize, f64> = BTreeMap::new();
    for &(b, w) in ws.iter() {
        *map.entry(b).or_default() += w;
    }
    let best = map
        .iter()
        .max_by(|a, b| a.1.total_cmp(b.1).then(b.0.cmp(a.0)))
        .map(|(&id, &w)| (id, w))
        .unwrap();

    let mut clean: Vec<(usize, f64)> = map.into_iter().filter(|&(_, w)| w >= min_weight).collect();
    if clean.is_empty() {
        clean.push(best);
    }
    clean.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    clean.truncate(max_influences);
    let sum: f64 = clean.iter().map(|x| x.1).sum();
    if sum > 0.0 {
        for x in &mut clean {
            x.1 /= sum;
        }
    } else {
        clean.clear();
        clean.push((best.0, 1.0));
    }
    *ws = clean;
}

fn subtree(root: usize, parents: &[Option<usize>]) -> BTreeSet<usize> {
    let mut out = BTreeSet::new();
    out.insert(root);
    let mut changed = true;
    while changed {
        changed = false;
        for (i, p) in parents.iter().enumerate() {
            if let Some(pid) = p
                && out.contains(pid)
                && out.insert(i)
            {
                changed = true;
            }
        }
    }
    out
}

fn find_bone_idx(bone_names: &[String], target: &str) -> R<usize> {
    if let Some(pos) = bone_names.iter().position(|n| n == target) {
        return Ok(pos);
    }
    fail(&format!(
        "unknown bone '{target}' in weight_edit{}",
        crate::discovery::name_help(target, bone_names.iter().map(String::as_str))
    ))
}

fn apply_curve(
    mesh_weights: &mut [Vec<Vec<(usize, f64)>>],
    tris_per_mesh: &[&[[usize; 3]]],
    mode: &str,
    strength: f64,
    only_bone: Option<usize>,
    field: &str,
) -> R<usize> {
    match mode {
        "sharpen" => {
            let gamma = 1.0 + strength;
            for mw in mesh_weights.iter_mut() {
                for vw in mw.iter_mut() {
                    if let Some(target) = only_bone
                        && !vw.iter().any(|&(b, _)| b == target)
                    {
                        continue;
                    }
                    for &mut (_, ref mut w) in vw.iter_mut() {
                        *w = w.powf(gamma);
                    }
                }
            }
            Ok(0)
        }
        "smooth" => {
            let iters = strength.round().max(1.0) as usize;
            if strength.round() < 1.0 {
                crate::system::adjusted(
                    field,
                    J::Num(strength),
                    num(1),
                    "smooth_runs_at_least_one_pass",
                );
            }
            for (mw, &tris) in mesh_weights.iter_mut().zip(tris_per_mesh.iter()) {
                let nv = mw.len();
                let mut adj = vec![BTreeSet::new(); nv];
                for &[a, b, c] in tris {
                    for (u, v) in [(a, b), (b, c), (c, a)] {
                        if u < nv && v < nv && u != v {
                            adj[u].insert(v);
                            adj[v].insert(u);
                        }
                    }
                }
                for _ in 0..iters {
                    let prev = mw.clone();
                    for v in 0..nv {
                        if adj[v].is_empty() {
                            continue;
                        }
                        if let Some(target) = only_bone
                            && !prev[v].iter().any(|&(b, _)| b == target)
                        {
                            continue;
                        }
                        let mut acc: BTreeMap<usize, f64> = BTreeMap::new();
                        for &(b, w) in &prev[v] {
                            *acc.entry(b).or_default() += 0.5 * w;
                        }
                        let nb_factor = 0.5 / adj[v].len() as f64;
                        for &u in &adj[v] {
                            for &(b, w) in &prev[u] {
                                *acc.entry(b).or_default() += w * nb_factor;
                            }
                        }
                        mw[v] = acc.into_iter().filter(|&(_, w)| w > 1e-6).collect();
                    }
                }
            }
            Ok(iters)
        }
        other => fail(&format!("unknown falloff_curve mode '{other}'")),
    }
}

pub fn apply_weight_edit(
    mesh_weights: &mut [Vec<Vec<(usize, f64)>>],
    tris_per_mesh: &[&[[usize; 3]]],
    bone_names: &[String],
    bone_parents: &[Option<usize>],
    spec: &J,
    branch_map: &J,
) -> R<WeightEditReport> {
    let has_spec = *spec != J::Null;
    // 1..=4 (JOINTS_0 is VEC4) and min_weight >= 0 are checked by the request schema
    let max_influences = spec["max_influences"].opt_u(4)?;
    let min_weight = spec["min_weight"].opt_f(1e-4)?;

    let mut isolated_verts = 0usize;
    let mut smoothed_passes = 0usize;
    let mut branch_source = J::Null;

    if has_spec {
        // 1. falloff_curve FIRST (global + per_bone) so subsequent branch isolation isn't undone by smoothing
        if spec["falloff_curve"] != J::Null {
            let fc = &spec["falloff_curve"];
            if let Ok(mode) = fc["mode"].s() {
                let strength = fc["strength"].opt_f(1.0)?;
                smoothed_passes += apply_curve(
                    mesh_weights,
                    tris_per_mesh,
                    mode,
                    strength,
                    None,
                    "weight_edit.falloff_curve.strength",
                )?;
            }
            if fc["per_bone"] != J::Null {
                for (bname, bspec) in fc["per_bone"].obj()? {
                    let bid = find_bone_idx(bone_names, bname)?;
                    let mode = bspec["mode"].s()?;
                    let strength = bspec["strength"].opt_f(1.0)?;
                    smoothed_passes += apply_curve(
                        mesh_weights,
                        tris_per_mesh,
                        mode,
                        strength,
                        Some(bid),
                        &format!("weight_edit.falloff_curve.per_bone.{bname}.strength"),
                    )?;
                }
            }
        }

        // 2. isolate_branches AFTER smoothing so contralateral weights stay clean
        if spec["isolate_branches"] == J::Bool(true) {
            let rows: Vec<_> = bone_names
                .iter()
                .map(|n| branch_of(n, branch_map))
                .collect();
            let branches: Vec<&str> = rows.iter().map(|r| r.0).collect();
            branch_source = branch_report(
                bone_names
                    .iter()
                    .map(String::as_str)
                    .zip(rows.iter().map(|r| r.1)),
            );
            for mw in mesh_weights.iter_mut() {
                for vw in mw.iter_mut() {
                    let mut b_sums: BTreeMap<&str, f64> = BTreeMap::new();
                    for &(b, w) in vw.iter() {
                        *b_sums.entry(branches[b]).or_default() += w;
                    }
                    let dom = b_sums
                        .iter()
                        .max_by(|a, b| a.1.total_cmp(b.1).then(b.0.cmp(a.0)))
                        .map(|(&k, _)| k);
                    if let Some(dom_b) = dom
                        && dom_b != "torso"
                    {
                        let before = vw.len();
                        vw.retain(|&(b, _)| !branches_incompatible(dom_b, branches[b]));
                        if vw.len() < before {
                            isolated_verts += 1;
                        }
                    }
                }
            }
        } else if let Ok(pairs) = spec["isolate_branches"].items() {
            for pair in pairs {
                let p = pair.items()?;
                if p.len() != 2 {
                    return fail("isolate_branches pair must have 2 bone names");
                }
                let a = find_bone_idx(bone_names, p[0].s()?)?;
                let b = find_bone_idx(bone_names, p[1].s()?)?;
                let sub_a = subtree(a, bone_parents);
                let sub_b = subtree(b, bone_parents);
                for mw in mesh_weights.iter_mut() {
                    for vw in mw.iter_mut() {
                        let wa: f64 = vw
                            .iter()
                            .filter(|&&(id, _)| sub_a.contains(&id))
                            .map(|x| x.1)
                            .sum();
                        let wb: f64 = vw
                            .iter()
                            .filter(|&&(id, _)| sub_b.contains(&id))
                            .map(|x| x.1)
                            .sum();
                        if wa > 0.0 && wb > 0.0 {
                            let drop_b = wa >= wb;
                            let before = vw.len();
                            vw.retain(|&(id, _)| {
                                if drop_b {
                                    !sub_b.contains(&id)
                                } else {
                                    !sub_a.contains(&id)
                                }
                            });
                            if vw.len() < before {
                                isolated_verts += 1;
                            }
                        }
                    }
                }
            }
        }
    }

    // 3. Final clamp & normalize (standard glTF 2.0 max 4 influences)
    let mut total_verts = 0usize;
    let mut total_inf = 0usize;
    for mw in mesh_weights.iter_mut() {
        for vw in mw.iter_mut() {
            normalize_and_clamp(vw, max_influences, min_weight);
            total_verts += 1;
            total_inf += vw.len();
        }
    }

    Ok(WeightEditReport {
        isolated_verts,
        smoothed_passes,
        max_influences,
        mean_influences_per_vert: if total_verts > 0 {
            total_inf as f64 / total_verts as f64
        } else {
            0.0
        },
        branch_source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn isolate_branches_and_falloff_curve_normalize_to_4() {
        let names = vec![
            "pelvis".into(),
            "thigh.L".into(),
            "thigh.R".into(),
            "shin.L".into(),
            "shin.R".into(),
        ];
        let parents = vec![None, Some(0), Some(0), Some(1), Some(2)];
        // Vertex 0 is left-dominant but has residual right-leg bleed (0.20)
        // Vertex 1 is right-dominant
        let mut weights = vec![vec![
            vec![(1, 0.70), (2, 0.20), (3, 0.05), (4, 0.05)],
            vec![(2, 0.80), (1, 0.10), (4, 0.06), (3, 0.02), (0, 0.02)],
        ]];
        let tris: &[&[[usize; 3]]] = &[&[]];
        let spec = crate::json::parse(
            br#"{"isolate_branches":true,"falloff_curve":{"mode":"sharpen","strength":1.0},"max_influences":4}"#,
        )
        .unwrap();
        let rep = apply_weight_edit(&mut weights, tris, &names, &parents, &spec, &J::Null).unwrap();
        assert_eq!(rep.isolated_verts, 2);
        // Contralateral leg influences removed
        assert!(!weights[0][0].iter().any(|&(b, _)| b == 2 || b == 4));
        assert!(!weights[0][1].iter().any(|&(b, _)| b == 1 || b == 3));
        for vw in &weights[0] {
            assert!(vw.len() <= 4);
            let sum: f64 = vw.iter().map(|x| x.1).sum();
            assert!((sum - 1.0).abs() < 1e-9);
        }
    }
}
