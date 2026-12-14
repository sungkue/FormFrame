use super::{
    mask::*,
    parts::*,
    report::Report,
    solver::{Solver, Stage, Symmetry},
};
use crate::{R, fail, json::*, math::*, model::*};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};
// Collapse nearby vertices sharing a dominant joint, retaining their original skin and morph attributes.
pub(super) fn proxy(mesh: &Mesh, target: usize) -> Mesh {
    let mut cells = BTreeMap::new();
    let mut selected = vec![];
    let mut indices = vec![];
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for p in &mesh.verts {
        for (i, x) in p.a().into_iter().enumerate() {
            lo[i] = lo[i].min(x);
            hi[i] = hi[i].max(x);
        }
    }
    let mut resolution = (target as f64).sqrt().max(2.);
    let faces = loop {
        selected.clear();
        indices.clear();
        cells.clear();
        let size = (0..3).map(|i| hi[i] - lo[i]).fold(1e-12, f64::max) / resolution;
        for (i, p) in mesh.verts.iter().enumerate() {
            let xyz = p.a();
            let cell: [i64; 3] = std::array::from_fn(|k| ((xyz[k] - lo[k]) / size).floor() as i64);
            let joint = mesh
                .weights
                .get(i)
                .and_then(|ws| ws.iter().max_by(|a, b| a.1.total_cmp(&b.1)))
                .map(|v| v.0);
            indices.push(*cells.entry((cell, joint)).or_insert_with(|| {
                selected.push(i);
                selected.len() - 1
            }));
        }
        let mut unique = BTreeSet::new();
        let faces: Vec<_> = mesh
            .triangles
            .iter()
            .map(|f| f.map(|i| indices[i]))
            .filter(|f| {
                let mut k = *f;
                k.sort_unstable();
                k[0] != k[1] && k[1] != k[2] && unique.insert(k)
            })
            .collect();
        if faces.len() <= target || resolution <= 2. {
            break faces;
        }
        resolution = (resolution * 0.75).max(2.);
    };
    Mesh {
        node: mesh.node,
        binds: mesh.binds.clone(),
        verts: selected.iter().map(|&i| mesh.verts[i]).collect(),
        weights: selected
            .iter()
            .filter_map(|&i| mesh.weights.get(i).cloned())
            .collect(),
        targets: mesh
            .targets
            .iter()
            .map(|(p, _)| {
                (
                    selected.iter().filter_map(|&i| p.get(i).copied()).collect(),
                    vec![],
                )
            })
            .collect(),
        defaults: mesh.defaults.clone(),
        triangles: faces,
        uv: vec![],
        normals: vec![],
        colors: vec![],
        shell_mask: vec![],
        material: None,
        double_sided: mesh.double_sided,
    }
}

pub fn fit(m: &Model, j: &J) -> R<J> {
    let direct = j["from_video"] == J::Bool(true)
        || (j["from_video"] == J::Null && j["source_clip"] == J::Null);
    let use_pts = j["use_video_pts"] == J::Bool(true);
    if use_pts && !direct {
        return fail("use_video_pts requires from_video mode");
    }
    let mut key_times = None;
    let mut timing = None;
    let inferred;
    let source = if direct && j["init_clip"] != J::Null {
        j["init_clip"].s()?
    } else if direct && j["source_clip"] == J::Null {
        inferred = crate::rig::idle(m)?;
        &inferred
    } else {
        j["source_clip"].s()?
    };
    let mut c = m.clip(source)?;
    let mut spec = j.clone();
    let (fps, n) = if direct {
        let pts = crate::reference::timestamps(Path::new(j["video"].s()?))?;
        let fps = crate::tracks::rate(
            &j["fps"],
            if pts.len() > 1 {
                (pts.len() - 1) as f64 / (pts[pts.len() - 1] - pts[0])
            } else {
                30.
            },
        )?;
        let [a, b] = if j["video_range"] == J::Null {
            [0, pts.len() - 1]
        } else {
            crate::timeline::pair(&j["video_range"])?
        };
        if a > b || b >= pts.len() {
            return fail(&format!(
                "video_range [{a},{b}]: expected first <= last < {} decoded frames",
                pts.len()
            ));
        }
        let mut worst = (0., a);
        let mut last = 0.;
        let mut keys = use_pts.then(|| Vec::with_capacity(b - a + 1));
        for (i, &t) in pts[a..=b].iter().enumerate() {
            let rel = t - pts[a];
            let key = if use_pts { rel } else { i as f64 / fps } as f32;
            if let Some(keys) = &mut keys {
                keys.push(key);
            }
            last = key as f64;
            let delta = (last - rel).abs();
            if delta > worst.0 {
                worst = (delta, a + i);
            }
        }
        timing = Some(obj([
            ("basis", st(if use_pts { "video_pts" } else { "fps" })),
            ("source_start_s", J::Num(pts[a])),
            ("source_span_s", J::Num(pts[b] - pts[a])),
            ("key_span_s", J::Num(last)),
            ("max_abs_delta_s", J::Num(worst.0)),
            ("worst_source_frame", num(worst.1)),
        ]));
        key_times = keys;
        spec["source_frames"] = arr((a..=b).map(num));
        if spec["shadow_suppress"] == J::Null {
            spec["shadow_suppress"] = J::Bool(true)
        }
        let init = j["init_frame"].opt_u(0)?;
        if init > (c.duration * fps).round() as usize {
            return fail("init_frame outside init_clip");
        }
        c.freeze(init as f64 / fps);
        (fps, b - a + 1)
    } else {
        let fps = crate::tracks::rate(&j["fps"], 30.)?;
        (fps, (c.duration * fps).round() as usize + 1)
    };
    // per frame and bone: the fitted pose, its world transform and the export copy
    crate::dynamics::check_track_size(
        "silhouette-fit poses (frames x bones)",
        n as f64 * m.rest.len() as f64,
        2 * std::mem::size_of::<Tr>() + std::mem::size_of::<M>(),
        "shorten video_range or the source clip",
    )?;
    let step = j["keyframe_step"].opt_u(if direct || n <= 32 { 1 } else { 3 })?;
    let mut keys = if j["keyframes"] != J::Null {
        j["keyframes"]
            .items()?
            .iter()
            .map(J::u)
            .collect::<R<Vec<_>>>()?
    } else {
        let mut v: Vec<_> = (0..n).step_by(step).collect();
        if v.last() != Some(&(n - 1)) {
            v.push(n - 1);
        }
        v
    };
    keys.sort_unstable();
    if keys.is_empty() || keys.last().unwrap() >= &n {
        return fail("keyframes outside clip");
    }
    let auto = !direct
        && j["auto_align_frames"] == J::Bool(true)
        && j["source_frames"] == J::Null
        && j["retime"] == J::Null;
    let kp_weight = j["keypoint_weight"].opt_f(0.15)?;
    let kp_min_conf = j["keypoint_confidence_min"].opt_f(0.15)?;
    if !(0.0..=1.0).contains(&kp_min_conf) {
        return fail("keypoint_confidence_min must be 0..=1");
    }
    let levels = pyramid(j)?;
    spec["work_size"] = num(levels[0]);
    let mut reference = Reference::read(&spec, n, fps, auto)?;
    let finest = *levels.last().unwrap();
    let panel_count = reference.panels.len();
    let pixel_bytes = |side: usize| panel_count.saturating_mul(side * side).saturating_mul(46);
    crate::dynamics::check_track_size(
        "silhouette-fit work buffers (panels x side^2 px at the finest level)",
        pixel_bytes(finest) as f64,
        1,
        "lower work_size or pyramid",
    )?;
    if auto {
        reference.align(m, &c, &keys, fps)?;
    }
    let matched = (0..n)
        .map(|f| reference.source_frame(f))
        .collect::<Vec<_>>();
    let mut guide_spec = j.clone();
    if direct || auto || j["retime"] != J::Null {
        guide_spec["source_frames"] = arr(matched.iter().copied().map(num))
    }
    let guide = crate::quality::Fidelity::read(m, &guide_spec, n, fps)?;
    let anatomy = Anatomy::new(
        m,
        j,
        guide
            .iter()
            .flat_map(|g| g.joints.iter().map(|(i, r)| (*i, r.as_str()))),
    )?;
    let joints: BTreeSet<_> = m
        .meshes
        .iter()
        .flat_map(|m| {
            m.binds
                .iter()
                .map(|b| b.0)
                .chain(m.binds.is_empty().then_some(m.node))
        })
        .collect();
    let root = *m
        .order
        .iter()
        .find(|i| joints.contains(i))
        .or(m.order.first())
        .ok_or("empty skeleton")?;
    let rest = m.world(&m.rest);
    let symmetry = Symmetry::new(m, &joints, &rest, root);
    let deforming: BTreeSet<_> = m
        .meshes
        .iter()
        .flat_map(|mesh| {
            mesh.weights
                .iter()
                .flatten()
                .filter(|w| w.1 > 0.)
                .map(|w| mesh.binds[w.0].0)
                .chain(mesh.binds.is_empty().then_some(mesh.node))
        })
        .collect();
    let mut tail = if j["tail_bones"] == J::Null {
        m.order
            .iter()
            .copied()
            .filter(|i| {
                anatomy.bones[*i] == 12
                    && (deforming.contains(i)
                        || m.names[*i].to_ascii_lowercase().contains("tail")
                        || m.parent.contains(&Some(*i)))
            })
            .collect()
    } else {
        j["tail_bones"]
            .items()?
            .iter()
            .map(|b| m.id(b.s()?))
            .collect::<R<Vec<_>>>()?
    };

    let mut chosen = if j["bones"] != J::Null {
        j["bones"]
            .items()?
            .iter()
            .map(|v| m.id(v.s()?))
            .collect::<R<BTreeSet<_>>>()?
    } else {
        joints.clone()
    };
    let fit_root = j["fit_root"] != J::Bool(false);
    if fit_root {
        chosen.insert(root);
    }
    if !fit_root && j["bones"] == J::Null {
        chosen.remove(&root);
    }
    let mut bones: Vec<_> = m
        .order
        .iter()
        .copied()
        .filter(|i| chosen.contains(i) && !tail.contains(i))
        .collect();
    if j["fit_tail"] == J::Bool(false) {
        tail.clear()
    }
    bones.sort_by_key(|&i| anatomy.bones[i]);
    let mut affected: Vec<u16> = anatomy.bones.iter().map(|&p| 1 << p).collect();
    let mut chains = vec![];
    for &c in m.order.iter().rev() {
        if let Some(b) = m.parent[c] {
            affected[b] |= affected[c];
            if j["fit_ik"] != J::Bool(false)
                && let Some(a) = m.parent[b]
                && chosen.contains(&a)
                && chosen.contains(&b)
                && (4..12).contains(&anatomy.bones[c])
                && anatomy.bones[a] == anatomy.bones[c]
                && anatomy.bones[b] == anatomy.bones[c]
                && m.parent[a].is_none_or(|p| anatomy.bones[p] != anatomy.bones[a])
            {
                chains.push([a, b, c]);
            }
        }
    }
    let count = m.meshes.iter().map(|m| m.triangles.len()).sum::<usize>();
    let budget = j["proxy_faces"].opt_u(2500)?;
    let make_proxy = |budget: usize| {
        if count > 4000 && count > budget {
            Some(
                m.meshes
                    .iter()
                    .map(|m| proxy(m, (budget.saturating_mul(m.triangles.len()) / count).max(1)))
                    .collect::<Vec<_>>(),
            )
        } else {
            None
        }
    };
    let proxies = make_proxy(budget);
    let detailed = if *levels.last().unwrap() >= 256 {
        make_proxy(budget.saturating_mul(4))
    } else {
        None
    };
    let meshes = proxies.as_deref().unwrap_or(&m.meshes);
    let cfg = crate::input_doc(j, "config")?;
    let (limits, limits_report) =
        super::stabilize::limits(m, j, &cfg, &c, &chosen, &anatomy, root, &rest, direct)?;
    let hull_hits = std::sync::atomic::AtomicUsize::new(0);
    let use_hull = reference.panels.len() >= 2
        && (j["use_hull"] == J::Bool(true) || direct && j["use_hull"] == J::Null);
    let hull_res = j["hull_res"].opt_u(48)?;
    if use_hull {
        // two voxel bit sets plus, at worst, one candidate point (32 B) per voxel
        crate::dynamics::check_track_size(
            "silhouette-fit hull (hull_res^3 voxels)",
            (hull_res as f64).powi(3),
            33,
            "lower hull_res",
        )?;
    }
    let (lo, hi) = bounds(&meshes.iter().map(|p| p.skin(&rest)).collect::<Vec<_>>())?;
    let first = fit_root && j["root_first"] != J::Bool(false);
    let mut schedule = vec![];
    if first {
        for (l, &size) in levels.iter().enumerate() {
            schedule.push((Stage::Root, size, l))
        }
    }
    for (l, &size) in levels.iter().enumerate() {
        schedule.push((if first { Stage::Pose } else { Stage::Combined }, size, l))
    }
    if !tail.is_empty() {
        schedule.push((Stage::Tail, *levels.last().unwrap(), 0))
    }
    let iterations = j["iterations"].opt_u(2)?;
    let delta_bytes = keys
        .len()
        .saturating_mul(m.rest.len())
        .saturating_mul(size_of::<Tr>());
    crate::dynamics::check_track_size(
        "silhouette-fit keyframe transforms",
        delta_bytes as f64,
        1,
        "reduce keyframes",
    )?;
    let model_bytes = m.footprint();
    let mut deltas = vec![vec![Tr::default(); m.rest.len()]; keys.len()];
    for (stage, size, level) in schedule {
        if reference.size != size {
            drop(reference);
            spec["work_size"] = num(size);
            spec["retime"] = J::Null;
            spec["source_frames"] = arr(matched.iter().copied().map(num));
            reference = Reference::read(&spec, n, fps, false)?;
        }
        let active_meshes = if size >= 256 {
            detailed.as_deref().unwrap_or(&m.meshes)
        } else {
            meshes
        };
        let labels = anatomy.labels(active_meshes);
        let mut partitions = BTreeMap::new();
        if stage != Stage::Root {
            let mut remaining = crate::system::mem_budget_bytes()
                .saturating_sub(pixel_bytes(size))
                .saturating_sub(delta_bytes)
                .saturating_sub(model_bytes)
                .saturating_sub(reference.mask_bytes());
            for &i in if stage == Stage::Tail { &tail } else { &bones } {
                let p =
                    super::raster::Partition::new(&m.parent, &m.order, i, active_meshes, &labels);
                // A smaller later partition can still fit. Misses rebuild per move.
                let bytes = p.bytes() + size_of_val(&p) + size_of::<usize>();
                if bytes > remaining {
                    continue;
                }
                remaining -= bytes;
                partitions.insert(i, p);
            }
        }
        let mut solver = Solver {
            partitions,
            direct,
            hull_hits: &hull_hits,
            hull_res: use_hull.then_some(hull_res),
            anatomy: &anatomy,
            affected: &affected,
            labels,
            chains: &chains,
            robust: j["robust_panels"] != J::Bool(false),
            m,
            c: &c,
            reference: &reference,
            meshes: active_meshes,
            bones: if stage == Stage::Tail {
                tail.clone()
            } else {
                bones.clone()
            },
            root,
            fit_root,
            stage,
            step: (hi - lo).len().max(1e-6),
            max: match stage {
                Stage::Root => j["max_root_tilt_deg"]
                    .opt_f(j["max_angle_deg"].opt_f(if direct { 150. } else { 25. })?)?,
                Stage::Tail => j["tail_max_angle_deg"].opt_f(40.)?,
                _ => j["max_angle_deg"].opt_f(if direct { 150. } else { 28. })?,
            },
            regularize: j["regularize"].opt_f(if direct { 0.015 } else { 0.08 })?,
            limits: &limits,
            fps,
            tail: &tail,
            tail_smooth: j["tail_smooth"].opt_f(0.12)?,
            symmetry: &symmetry,
            symmetry_weight: j["symmetry_weight"].opt_f(0.)?,
            guidance: guide.as_ref(),
            kp_weight,
            kp_min_conf,
            rest: &rest,
        };
        let workspace = reference.panels.len() * size * size * 46
            + solver
                .meshes
                .iter()
                .map(|m| m.verts.len() * 64)
                .sum::<usize>()
            + m.rest.len() * 512;
        let steps = [12., 6., 3., 1.5, 0.75];
        let sweeps = match stage {
            Stage::Root if level == 0 => iterations.max(3),
            Stage::Tail => iterations.max(2),
            _ => iterations,
        };
        for sweep in 0..sweeps {
            if stage == Stage::Tail && sweep == 1 {
                solver.bones.reverse()
            }
            let step = steps[(sweep + level).min(4)];
            let solve = |k: usize, deltas: &[Vec<Tr>], seed: Option<usize>| -> R<Vec<Tr>> {
                let f = keys[k];
                let base = c.pose(m, f as f64 / fps);
                let mut pose = base.clone();
                for (p, v) in pose.iter_mut().zip(&deltas[k]) {
                    p.q = p.q * v.q;
                    p.t = p.t + v.t;
                }
                let neighbors = k
                    .checked_sub(1)
                    .into_iter()
                    .chain((k + 1 < keys.len()).then_some(k + 1))
                    .filter(|&i| !direct || seed.is_none() || Some(i) == seed)
                    .map(|i| deltas[i].as_slice())
                    .collect::<Vec<_>>();
                let velocity = if direct && k >= 2 && seed == Some(k - 1) {
                    Some(
                        deltas[k - 2]
                            .iter()
                            .zip(&deltas[k - 1])
                            .map(|(a, b)| Tr {
                                q: a.q.slerp(b.q, 1.65),
                                t: a.t.lerp(b.t, 1.65),
                                ..*b
                            })
                            .collect::<Vec<_>>(),
                    )
                } else {
                    None
                };
                solver.sweep(
                    f,
                    &mut pose,
                    step,
                    &neighbors,
                    seed.map(|i| deltas[i].as_slice()),
                    velocity.as_deref(),
                )?;
                for (p, b) in pose.iter_mut().zip(base) {
                    p.q = b.q.inv() * p.q;
                    p.t = p.t - b.t
                }
                Ok(pose)
            };
            if level == 0 && sweep == 0 && keys.len() > 1 && j["warm_start"] != J::Bool(false) {
                for k in 0..keys.len() {
                    deltas[k] = solve(k, &deltas, k.checked_sub(1))?
                }
                for k in (0..keys.len() - 1).rev() {
                    deltas[k] = solve(k, &deltas, Some(k + 1))?
                }
            } else {
                let mut next = vec![];
                crate::parallel::ordered(
                    keys.len(),
                    workspace,
                    |k| solve(k, &deltas, None),
                    |_, d| {
                        next.push(d);
                        Ok(())
                    },
                )?;
                deltas = next;
            }
        }
    }
    let src = m.animation(source)?;
    let (events, qa) = crate::clip_edit::metadata(src, &c, n, fps)?;
    let mut feet = vec![];
    if j["preserve_feet"] != J::Bool(false) {
        for foot in qa["feet"].list()? {
            let i = m.id(foot["bone"].s()?)?;
            if let Some(b) = m.parent[i]
                && let Some(a) = m.parent[b]
            {
                feet.push(([a, b, i], foot, None::<V>));
            }
        }
    }
    let mut poses = vec![];
    let mut fitted_worlds = Vec::with_capacity(n);
    let mut before = vec![];
    let mut after = vec![];
    let mut shift_before = vec![];
    let mut shift_after = vec![];
    let mut frame_shifts = vec![];
    let mut crossovers = vec![];
    let mut max_twist = 0_f64;
    let mut prev_roll = vec![0.; symmetry.torso.len()];
    let labels = anatomy.labels(&m.meshes);
    let (mut pre, mut post) = (Report::default(), Report::default());
    let measure = |report: &mut Report, w: &World, f| {
        let (data, _) = report.observe(
            &reference,
            m,
            w,
            f,
            &labels,
            j["robust_panels"] != J::Bool(false),
            false,
        );
        (
            data.iter().map(|x| x.0).sum::<f64>() / data.len() as f64,
            data.iter().map(|(_, d)| d[0].hypot(d[1])).sum::<f64>() / data.len() as f64,
            data,
        )
    };
    for f in 0..n {
        crate::system::check_canceled()?;
        let t = f as f64 / fps;
        let mut pose = c.pose(m, t);
        let (a, b, u) = bracket(&keys, f);
        let u = crate::timeline::smoothstep(u);
        for (i, p) in pose.iter_mut().enumerate() {
            let (l, r) = (deltas[a][i], deltas[b][i]);
            p.q = (p.q * l.q.slerp(r.q, u)).unit();
            p.t = p.t + l.t.lerp(r.t, u);
        }
        poses.push(pose);
    }
    drop(deltas);
    let smooth_sigma = j["smooth_sigma"].opt_f(if direct { 0.8 } else { 0. })?;
    crate::timeline::smooth_rotations(&mut poses, smooth_sigma, None, 0)?;
    // the floor: config.floor_y, else the source clip's qa floor_y, else the rest mesh's lowest point;
    // the preserve_feet lift below uses only the first two
    let floor_given = if cfg["floor_y"] != J::Null {
        Some((cfg["floor_y"].f()?, "config.floor_y"))
    } else if qa["floor_y"] != J::Null {
        Some((qa["floor_y"].f()?, "source_clip_qa"))
    } else {
        None
    };
    let (floor, floor_rule) = floor_given.unwrap_or((lo.1, "rest_mesh_min_y"));
    let foot_lock =
        j["auto_foot_lock"] == J::Bool(true) || direct && j["auto_foot_lock"] == J::Null;
    let locked = if foot_lock {
        super::stabilize::feet(
            m,
            &mut poses,
            &anatomy,
            fps,
            (hi.1 - lo.1).max(1e-6),
            floor,
            &qa,
        )?
    } else {
        0
    };
    for (f, pose) in poses.iter_mut().enumerate() {
        crate::system::check_canceled()?;
        let t = f as f64 / fps;
        let original = c.world(m, t);
        let (iou, d, initial) = measure(&mut pre, &original, f);
        before.push(iou);
        shift_before.push(d);
        if feet.iter().any(|(_, foot, _)| {
            foot["contacts"]
                .items()
                .is_ok_and(|v| v.get(f) == Some(&J::Bool(true)))
        }) && let Some((floor, _)) = floor_given
        {
            let w = c.world_pose(m, t, pose);
            let lift = (floor - crate::motion::lowest(m, &w)).max(0.);
            for &i in &m.order {
                if m.parent[i].is_none() {
                    pose[i].t.1 += lift;
                }
            }
        }
        for (chain, foot, anchor) in &mut feet {
            if foot["contacts"].list()?.get(f) == Some(&J::Bool(true)) {
                let ids = foot["contact_ids"].list()?;
                if f > 0 && ids.get(f) != ids.get(f - 1) {
                    *anchor = None;
                }
                let goal = *anchor.get_or_insert(original[chain[2]].1);
                crate::kinematics::ik(m, pose, *chain, goal, V(0., 0., 1.), false);
            } else {
                *anchor = None;
            }
        }
        for rule in &limits {
            rule.apply(m, pose);
        }
        let w = c.world_pose(m, t, pose);
        for (l, r, margin) in symmetry.margins(&w, root) {
            if margin < -1e-6 {
                crossovers.push(obj([
                    ("frame", num(f)),
                    ("pair", arr([st(&m.names[l]), st(&m.names[r])])),
                    ("lateral_margin", J::Num(margin)),
                ]))
            }
        }
        for (last, &i) in prev_roll.iter_mut().zip(&symmetry.torso) {
            let roll = symmetry.roll(&w, &rest, i);
            let delta = roll - *last;
            max_twist = max_twist.max(delta.sin().atan2(delta.cos()).abs().to_degrees());
            *last = roll
        }
        let (iou, d, fitted) = measure(&mut post, &w, f);
        let mut panels = obj([]);
        for ((name, (_, a)), (_, b)) in reference.names().zip(initial).zip(fitted) {
            panels[name] = obj([
                ("shift_before_px", J::Num(a[0].hypot(a[1]))),
                ("shift_after_px", J::Num(b[0].hypot(b[1]))),
            ]);
        }
        frame_shifts.push(obj([
            ("frame", num(f)),
            ("source_frame", num(reference.source_frame(f))),
            ("panels", panels),
        ]));
        after.push(iou);
        shift_after.push(d);
        fitted_worlds.push(w);
    }
    export_animation_timed(
        m,
        j["clip"].s()?,
        (fps, key_times.as_deref()),
        &poses,
        false,
        Path::new(j["output"].s()?),
        AnimationOptions {
            keep_static_bones: j["keep_static_bones"] == J::Bool(true),
            source: (!direct).then_some(src),
            morph: if direct {
                let mut morph = BTreeMap::new();
                for mesh in &m.meshes {
                    if mesh.targets.is_empty() || morph.contains_key(&mesh.node) {
                        continue;
                    }
                    let values = c.weights(mesh.node, 0., &mesh.defaults);
                    if values != mesh.defaults {
                        morph.insert(
                            mesh.node,
                            values
                                .into_iter()
                                .map(|x| x as f32)
                                .collect::<Vec<_>>()
                                .repeat(n),
                        );
                    }
                }
                morph
            } else {
                BTreeMap::new()
            },
            qa: Some(&qa),
            events: Some(&events),
            ..Default::default()
        },
    )?;
    let min = |v: &[f64]| v.iter().copied().fold(100., f64::min);
    let mean_after = mean(&after);
    // the fit is judged by the bound `score` flags silhouette_iou_pct at (the job's `thresholds` over
    // the bundled table), so a reached fit scores clean; a metric the job leaves unrated gets no verdict
    let iou_target = crate::quality::warn_bound_in(j, "silhouette_iou_pct")?;
    let mut result = obj([
        ("frames", num(n)),
        ("fps", J::Num(fps)),
        ("fitted_keyframes", arr(keys.into_iter().map(num))),
        ("panels_used", arr(reference.names().map(st))),
        ("mean_iou_before_pct", J::Num(mean(&before))),
        ("mean_iou_after_pct", J::Num(mean_after)),
        ("min_iou_before_pct", J::Num(min(&before))),
        ("min_iou_after_pct", J::Num(min(&after))),
        (
            "improved_frames",
            num(before.iter().zip(&after).filter(|(a, b)| b > a).count()),
        ),
        ("per_frame_iou", arr(after.into_iter().map(J::Num))),
    ]);
    if let Some(timing) = timing {
        result["timing"] = timing;
    }
    if let Some(target) = iou_target {
        result["iou_target_pct"] = J::Num(target);
        result["target_reached"] = J::Bool(mean_after >= target);
    }
    let mut warnings = vec![];
    if !crossovers.is_empty() {
        warnings.push(st("Left/right limbs crossed"))
    }
    if max_twist > 45. {
        warnings.push(st("Abrupt torso roll"))
    }
    result["symmetry_report"] = obj([
        ("checked_pairs", num(symmetry.pairs.len())),
        ("crossovers", arr(crossovers)),
        ("max_torso_twist_deg", J::Num(max_twist)),
        ("warnings", arr(warnings.clone())),
    ]);
    result["hull_seeded_limbs"] = num(hull_hits.load(std::sync::atomic::Ordering::Relaxed));
    result["auto_locked_foot_frames"] = num(locked);
    // resolved values of the from_video-dependent defaults
    result["smooth_sigma"] = J::Num(smooth_sigma);
    result["use_hull"] = J::Bool(use_hull);
    result["auto_foot_lock"] = J::Bool(foot_lock);
    result["floor_y"] = J::Num(floor);
    result["floor_rule"] = st(floor_rule);
    result["joint_limits"] = limits_report;
    result["parts_before"] = pre.parts(true);
    result["parts_after"] = post.parts(true);
    result["panel_reliability"] = post.reliability();
    result["symmetry_warnings"] = arr(warnings.clone());
    if let Some(target) = iou_target
        && mean_after < target
    {
        warnings.push(st(&format!(
            "silhouette-fit: mean silhouette IoU after the fit is {mean_after:.1} %, below the {target} % target"
        )));
    }
    result["warnings"] = arr(warnings);
    result["tail_bones_fitted"] = num(tail.len());
    result["per_frame_shift"] = arr(frame_shifts);
    result["mean_shift_before_px"] = J::Num(mean(&shift_before));
    result["mean_shift_after_px"] = J::Num(mean(&shift_after));
    if auto || direct {
        result["matched_source_frames"] = arr(matched.into_iter().map(num));
    }
    if let Some(g) = &guide
        && g.has_views2d()
        && kp_weight > 0.
    {
        result["keypoint_anchor_report"] = g.anchor_report(&fitted_worlds, kp_min_conf)?;
    }
    Ok(result)
}
