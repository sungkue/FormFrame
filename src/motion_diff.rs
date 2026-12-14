use crate::{
    R,
    dynamics::kinetics::{
        POPPING_KEYS, convex_hull_xz, ground_axes, pick_balance_target, support_margin,
    },
    dynamics::mass::{MassOptions, MassPreset, estimate, is_weapon_or_prop_name},
    json::*,
    math::{M, Q, V},
    model::{Model, World, side},
};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug)]
pub struct WorldBasis {
    pub forward: V,
    pub right: V,
    pub up: V,
}

impl WorldBasis {
    pub fn resolve(m: &Model, rest_world: &World, j: &J, up: V) -> Self {
        // model::facing reads a Y-up rig: ask it about the rig turned so `up` is +Y (the identity
        // for a Y-up rig), then turn its answer back
        let to_y = Q::arc(up, V::Y);
        let turned = World {
            nodes: rest_world
                .iter()
                .map(|w| M(w.0.map(|a| to_y.rot(a)), to_y.rot(w.1)))
                .collect(),
            morph: Default::default(),
        };
        let front = match j["front"].numbers::<3>() {
            Ok(f) => obj([("front", nums(to_y.rot(f.into()).a()))]),
            Err(_) => J::Null,
        };
        let forward = to_y.inv().rot(
            crate::model::facing(m, &turned, &front)
                .unwrap_or(V(0.0, 0.0, 1.0))
                .unit(),
        );
        let mut right = forward.cross(up).unit();
        let left_sample = m
            .names
            .iter()
            .enumerate()
            .filter(|(i, n)| {
                side(n) == Some(true) && *i < rest_world.len() && {
                    let lo = n.to_ascii_lowercase();
                    lo.contains("hand")
                        || lo.contains("foot")
                        || lo.contains("shoulder")
                        || lo.contains("arm")
                        || lo.contains("leg")
                }
            })
            .map(|(i, _)| rest_world[i].1)
            .next();
        let right_sample = m
            .names
            .iter()
            .enumerate()
            .filter(|(i, n)| {
                side(n) == Some(false) && *i < rest_world.len() && {
                    let lo = n.to_ascii_lowercase();
                    lo.contains("hand")
                        || lo.contains("foot")
                        || lo.contains("shoulder")
                        || lo.contains("arm")
                        || lo.contains("leg")
                }
            })
            .map(|(i, _)| rest_world[i].1)
            .next();
        if let (Some(lp), Some(rp)) = (left_sample, right_sample)
            && (rp - lp).dot(right) < -1e-4
        {
            right = -right;
        }
        Self { forward, right, up }
    }

    pub fn project_delta(&self, d: V) -> [f64; 3] {
        [
            round2(d.dot(self.forward)),
            round2(d.dot(self.right)),
            round2(d.dot(self.up)),
        ]
    }
}

#[derive(Clone, Debug)]
pub struct MarkerPoint {
    pub label: String,
    pub node: usize,
    pub offset: V,
    pub is_end_effector: bool,
}

#[derive(Clone, Debug)]
pub struct RedMarker {
    pub frame: usize,
    pub pos: V,
}

pub struct MotionAnalysis {
    pub basis: WorldBasis,
    pub floor_y: f64,
    pub sampled_frames: Vec<usize>,
    pub after_worlds: Vec<World>,
    pub com_positions: Vec<V>,
    pub support_polys: Vec<Vec<(f64, f64)>>,
    pub markers: Vec<RedMarker>,
    pub warnings: Vec<J>,
    pub diff_json: J,
}

pub fn round2(x: f64) -> f64 {
    if !x.is_finite() {
        0.0
    } else {
        let r = (x * 100.0).round() / 100.0;
        if r == 0.0 { 0.0 } else { r }
    }
}

pub fn round4(x: f64) -> f64 {
    if !x.is_finite() {
        0.0
    } else {
        let r = (x * 10_000.0).round() / 10_000.0;
        if r == 0.0 { 0.0 } else { r }
    }
}

pub fn seg_seg_dist(a0: V, a1: V, b0: V, b1: V) -> f64 {
    let u = a1 - a0;
    let v = b1 - b0;
    let w = a0 - b0;
    let a = u.dot(u);
    let b = u.dot(v);
    let c = v.dot(v);
    let d = u.dot(w);
    let e = v.dot(w);
    let big_d = a * c - b * b;
    let (mut s_n, mut s_d) = (0.0, 1.0);
    let (mut t_n, mut t_d);
    if big_d < 1e-12 {
        t_n = e;
        t_d = c;
    } else {
        s_n = b * e - c * d;
        s_d = big_d;
        t_n = a * e - b * d;
        t_d = big_d;
        if s_n < 0.0 {
            s_n = 0.0;
            t_n = e;
            t_d = c;
        } else if s_n > s_d {
            s_n = s_d;
            t_n = e + b;
            t_d = c;
        }
    }
    if t_n < 0.0 {
        t_n = 0.0;
        if -d < 0.0 {
            s_n = 0.0;
        } else if -d > a {
            s_n = s_d;
        } else {
            s_n = -d;
            s_d = a;
        }
    } else if t_n > t_d {
        t_n = t_d;
        if (-d + b) < 0.0 {
            s_n = 0.0;
        } else if (-d + b) > a {
            s_n = s_d;
        } else {
            s_n = -d + b;
            s_d = a;
        }
    }
    let sc = if s_n.abs() < 1e-12 { 0.0 } else { s_n / s_d };
    let tc = if t_n.abs() < 1e-12 { 0.0 } else { t_n / t_d };
    (w + u * sc - v * tc).len()
}

pub fn collect_markers(m: &Model, rest_world: &World, j: &J) -> Vec<MarkerPoint> {
    let mut explicitly_edited = Vec::new();
    for entry in j["deltas"].list().unwrap_or(&[]) {
        if let Ok(b) = entry["bone"].s()
            && let Ok(id) = m.id(b)
        {
            explicitly_edited.push(id);
        }
    }
    for kp in j["keyposes"].list().unwrap_or(&[]) {
        if let Ok(rots) = kp["bone_rot_deg"].obj() {
            for k in rots.keys() {
                if let Ok(id) = m.id(k) {
                    explicitly_edited.push(id);
                }
            }
        }
        for ik in kp["ik"].list().unwrap_or(&[]) {
            if let Some(last) = ik["bones"].list().unwrap_or(&[]).last()
                && let Ok(b) = last.s()
                && let Ok(id) = m.id(b)
            {
                explicitly_edited.push(id);
            }
        }
    }

    let is_semantic = |name: &str| -> bool {
        let s = name.to_ascii_lowercase();
        let is_foot =
            s.contains("foot") || s.contains("ankle") || s.contains("toe") || s.contains("paw");
        is_foot
            || s.contains("hand")
            || s.contains("wrist")
            || s.contains("head")
            || s.contains("hips")
            || s.contains("pelvis")
            || s.contains("root")
    };

    let mut out = Vec::new();
    let mut seen_nodes = std::collections::BTreeSet::new();

    for mesh in &m.meshes {
        if mesh.binds.is_empty() && is_weapon_or_prop_name(&m.names[mesh.node]) {
            let bone = m.parent[mesh.node].unwrap_or(mesh.node);
            if !rest_world.is_empty() && !mesh.verts.is_empty() {
                let far = mesh
                    .verts
                    .iter()
                    .map(|&v| rest_world[mesh.node].pt(v))
                    .max_by(|a, b| {
                        (*a - rest_world[bone].1)
                            .len()
                            .total_cmp(&(*b - rest_world[bone].1).len())
                    });
                if let Some(tip) = far {
                    let off = rest_world[bone].inv_dir(tip - rest_world[bone].1);
                    out.push(MarkerPoint {
                        label: format!("{}:tip", m.names[mesh.node]),
                        node: bone,
                        offset: off,
                        is_end_effector: true,
                    });
                }
            }
        }
    }

    for id in explicitly_edited {
        if seen_nodes.insert(id) {
            let label = if m.names[id].is_empty() {
                format!("#{id}")
            } else {
                m.names[id].clone()
            };
            out.push(MarkerPoint {
                label,
                node: id,
                offset: V::default(),
                is_end_effector: true,
            });
        }
    }

    for (i, name) in m.names.iter().enumerate() {
        let eff = is_semantic(name);
        if eff && seen_nodes.insert(i) {
            out.push(MarkerPoint {
                label: if name.is_empty() {
                    format!("#{i}")
                } else {
                    name.clone()
                },
                node: i,
                offset: V::default(),
                is_end_effector: true,
            });
        }
    }

    if out.is_empty() {
        for &i in &m.order {
            if seen_nodes.insert(i) {
                out.push(MarkerPoint {
                    label: if m.names[i].is_empty() {
                        format!("#{i}")
                    } else {
                        m.names[i].clone()
                    },
                    node: i,
                    offset: V::default(),
                    is_end_effector: true,
                });
            }
        }
    }
    out
}

fn analysis_range(last: usize, sheet: Option<&J>) -> R<std::ops::RangeInclusive<usize>> {
    let Some(j) = sheet else { return Ok(0..=last) };
    let start = j["start_frame"].opt_u(0)?;
    let end = j["end_frame"].opt_u(last)?.min(last);
    if start > end {
        return crate::fail("motion-sheet: start_frame must be <= end_frame within the clip");
    }
    Ok(start..=end)
}

pub fn analyze_clip(
    before_m: Option<&Model>,
    before_clip: Option<&str>,
    after_m: &Model,
    clip_name: &str,
    fps: f64,
    j: &J,
) -> R<MotionAnalysis> {
    let fps = fps.max(1.0);
    let rest_world = after_m.world(&after_m.rest);
    let up = *[V(1.0, 0.0, 0.0), V::Y, V(0.0, 0.0, 1.0)]
        .get(j["up_axis"].opt_u(1)?)
        .ok_or("up_axis: expected 0 (x), 1 (y) or 2 (z)")?;
    let (hu, hv) = ground_axes(up);
    let ground = |p: V| (p.dot(hu), p.dot(hv));
    let basis = WorldBasis::resolve(after_m, &rest_world, j, up);

    let after_clip = after_m.clip(clip_name)?;
    let (floor_y, floor_source) = if j["floor_y"] != J::Null {
        (j["floor_y"].f()?, "request")
    } else if let Ok(y) = after_clip.qa["floor_y"].f() {
        (y, "clip_qa")
    } else {
        (0.0, "assumed")
    };
    let last_frame = ((after_clip.duration * fps).round() as usize).max(1);
    let range = analysis_range(last_frame, before_m.is_none().then_some(j))?;
    let n = (range.end() - range.start()).saturating_add(1);
    // Retain all requested frames. Budget the two worlds, rotation history,
    // marker series, per-frame analysis scratch and support polygons before allocating.
    let nodes = after_m.rest.len();
    let baseline = before_m.map_or(0, |m| m.rest.len());
    let markers = j["motion_diff_bones"].list()?.len().max(nodes);
    let step_bytes = (nodes + baseline) * size_of::<M>()
        + nodes * (size_of::<Q>() + size_of::<(f64, f64)>())
        + (markers + 5) * size_of::<V>()
        + 2 * size_of::<World>()
        + 2 * size_of::<Vec<V>>()
        + size_of::<usize>();
    crate::dynamics::check_track_size(
        "motion analysis",
        n as f64,
        step_bytes,
        "shorten the clip or lower fps",
    )?;
    let frame_indices: Vec<usize> = range.collect();
    let mut rotations = Vec::with_capacity(n);
    let mut after_worlds = Vec::with_capacity(n);
    for &f in &frame_indices {
        let t = (f as f64 / fps).min(after_clip.duration);
        let p = after_clip.pose(after_m, t);
        let w = after_m.world(&p);
        rotations.push(p.iter().map(|tr| tr.q).collect::<Vec<_>>());
        after_worlds.push(w);
    }

    let before_worlds: Vec<World> = if let (Some(bm), Some(bclip_name)) = (before_m, before_clip)
        && bclip_name != "@rest"
        && let Ok(bclip) = bm.clip(bclip_name)
    {
        frame_indices
            .iter()
            .map(|&f| {
                let t = (f as f64 / fps).min(bclip.duration);
                bm.world(&bclip.pose(bm, t))
            })
            .collect()
    } else {
        before_m.map_or_else(Vec::new, |bm| vec![bm.world(&bm.rest); n])
    };

    let node_count = after_m.rest.len();
    let label = |b: usize| {
        if after_m.names[b].is_empty() {
            format!("#{b}")
        } else {
            after_m.names[b].clone()
        }
    };
    // Measured nodes: skin joints and unskinned mesh nodes, never transform-only ancestors (scene
    // roots; a joint above the lowest common ancestor of the weighted joints, e.g. `_rootJoint`);
    // a model with neither measures every node.
    let mut measured = vec![false; node_count];
    let mut weighted = vec![false; node_count];
    for mesh in &after_m.meshes {
        if mesh.binds.is_empty() {
            measured[mesh.node] = true;
        }
        for &(node, _) in &mesh.binds {
            measured[node] = true;
        }
        for &(k, w) in mesh.weights.iter().flatten() {
            if w > 0.0
                && let Some(&(node, _)) = mesh.binds.get(k)
            {
                weighted[node] = true;
            }
        }
    }
    let deforming: Vec<usize> = (0..node_count).filter(|&b| weighted[b]).collect();
    let up_from = move |b: usize| std::iter::successors(Some(b), move |&p| after_m.parent[p]);
    // the lowest common ancestor of the weighted joints stays; every node above it is transform-only
    if let Some(&first) = deforming.first()
        && let Some(lca) =
            up_from(first).find(|&a| deforming.iter().all(|&d| up_from(d).any(|x| x == a)))
    {
        for a in up_from(lca).skip(1) {
            measured[a] = false;
        }
    }
    if !measured.contains(&true) {
        measured.fill(true);
    }
    let point = |node: usize| MarkerPoint {
        label: label(node),
        node,
        offset: V::default(),
        is_end_effector: false,
    };
    let requested = j["motion_diff_bones"] != J::Null;
    let markers: Vec<MarkerPoint> = if requested {
        let mut out = Vec::new();
        for (i, name) in j["motion_diff_bones"].items()?.iter().enumerate() {
            match after_m.id(name.s()?) {
                Ok(b) => out.push(point(b)),
                Err(_) => crate::system::adjusted(
                    &format!("motion_diff_bones.{i}"),
                    name.clone(),
                    J::Null,
                    "unknown_bone",
                ),
            }
        }
        out
    } else {
        // every measured node, plus the prop tips collect_markers places off their bone's origin
        collect_markers(after_m, &rest_world, j)
            .into_iter()
            .filter(|mk| mk.node < node_count && mk.offset.len() > 1e-9)
            .chain((0..node_count).filter(|&b| measured[b]).map(point))
            .collect()
    };

    struct BoneStat {
        label: String,
        node: usize,
        tip: bool,
        series: Vec<V>,
        peak_f: usize,
        delta: [f64; 3],
        delta_mag: f64,
        arc_m: f64,
        peak_vel_mps: f64,
        peak_vel_f: usize,
        peak_acc_mps2: f64,
        jerk_spike: Option<(usize, f64, V)>,
    }

    let mut stats = Vec::new();
    let mut red_markers = Vec::new();

    for mk in &markers {
        let mut pts = Vec::with_capacity(n);
        for w in &after_worlds {
            pts.push(w[mk.node].pt(mk.offset));
        }
        let mut peak_f = frame_indices[0];
        let mut max_delta = 0.0;
        let mut best_d = V::default();
        let mut series = Vec::with_capacity(n);
        for (fi, &orig_f) in frame_indices.iter().enumerate() {
            let bp = before_worlds
                .get(fi)
                .and_then(|bw| bw.get(mk.node).copied())
                .map_or(rest_world[mk.node].pt(mk.offset), |xf| xf.pt(mk.offset));
            let d = pts[fi] - bp;
            series.push(d);
            let len = d.len();
            if len > max_delta {
                max_delta = len;
                peak_f = orig_f;
                best_d = d;
            }
        }

        let mut arc_m = 0.0;
        let mut vels = Vec::with_capacity(n.saturating_sub(1));
        let mut accs = Vec::with_capacity(n.saturating_sub(1));
        let mut peak_vel = 0.0;
        let mut peak_vel_f = frame_indices[0];
        for i in 1..n {
            let ds = (pts[i] - pts[i - 1]).len();
            arc_m += ds;
            let vel = (pts[i] - pts[i - 1]) * fps;
            let sp = vel.len();
            if sp > peak_vel {
                peak_vel = sp;
                peak_vel_f = frame_indices[i];
            }
            vels.push(vel);
        }
        let mut peak_acc = 0.0;
        for i in 1..vels.len() {
            let acc = (vels[i] - vels[i - 1]) * fps;
            let mag = acc.len();
            if mag > peak_acc {
                peak_acc = mag;
            }
            accs.push(acc);
        }
        let mut jerks = Vec::with_capacity(accs.len().saturating_sub(1));
        let mut max_jerk = 0.0;
        let mut max_jerk_f = frame_indices[0];
        for i in 1..accs.len() {
            let jmag = (accs[i] - accs[i - 1]).len() * fps;
            if jmag > max_jerk {
                max_jerk = jmag;
                max_jerk_f = frame_indices[(i + 1).min(n - 1)];
            }
            jerks.push(jmag);
        }
        let jerk_spike = if !jerks.is_empty() {
            let mut sorted = jerks.clone();
            sorted.sort_by(f64::total_cmp);
            let med = sorted[sorted.len() / 2];
            if max_jerk > 250.0 && max_jerk > 5.0 * med.max(1.0) {
                let pos_idx = frame_indices.iter().position(|&f| f == max_jerk_f);
                Some((max_jerk_f, round2(max_jerk), pts[pos_idx.unwrap_or(0)]))
            } else {
                None
            }
        } else {
            None
        };

        stats.push(BoneStat {
            label: mk.label.clone(),
            node: mk.node,
            tip: mk.offset.len() > 1e-9,
            series,
            peak_f,
            delta: basis.project_delta(best_d),
            delta_mag: max_delta,
            arc_m,
            peak_vel_mps: peak_vel,
            peak_vel_f,
            peak_acc_mps2: peak_acc,
            jerk_spike,
        });
    }

    let score = |s: &BoneStat| s.delta_mag + 0.25 * s.arc_m;
    // two delta series within 1 cm (or 10% of the larger peak delta) at every frame: one motion
    let same_motion = |a: &BoneStat, b: &BoneStat| {
        let tol = (0.1 * a.delta_mag.max(b.delta_mag)).max(0.01);
        a.series
            .iter()
            .zip(&b.series)
            .all(|(p, q)| (*p - *q).len() <= tol)
    };
    let kept_bones: Vec<&BoneStat> = if requested {
        stats.iter().collect()
    } else {
        let of_node: BTreeMap<usize, &BoneStat> = stats
            .iter()
            .filter(|s| !s.tip)
            .map(|s| (s.node, s))
            .collect();
        let ancestors =
            move |b: usize| std::iter::successors(after_m.parent[b], move |&p| after_m.parent[p]);
        // a node whose motion matches the node standing for its nearest measured ancestor is
        // represented by that node (parents come first in `order`)
        let mut stands_for: BTreeMap<usize, usize> = BTreeMap::new();
        for &b in &after_m.order {
            let Some(&s) = of_node.get(&b) else { continue };
            let rep = ancestors(b)
                .find_map(|a| stands_for.get(&a).copied())
                .filter(|r| same_motion(s, of_node[r]))
                .unwrap_or(b);
            stands_for.insert(b, rep);
        }
        let named = |b: usize, terms: &[&str]| {
            let lo = after_m.names[b].to_ascii_lowercase();
            terms.iter().any(|t| lo.contains(t))
        };
        let nodes: Vec<usize> = after_m
            .order
            .iter()
            .copied()
            .filter(|b| of_node.contains_key(b))
            .collect();
        // chain ends: the topmost hand / foot / head of each chain; the last node of each tail chain
        let mut ends: Vec<usize> = Vec::new();
        let chains: [&[&str]; 3] = [
            &["hand", "wrist"],
            &["foot", "ankle", "paw", "hoof"],
            &["head"],
        ];
        for terms in chains {
            ends.extend(nodes.iter().copied().filter(|&b| {
                named(b, terms)
                    && !ancestors(b).any(|a| of_node.contains_key(&a) && named(a, terms))
            }));
        }
        let tails: Vec<usize> = nodes
            .iter()
            .copied()
            .filter(|&b| {
                named(b, &["tail"])
                    && !nodes
                        .iter()
                        .any(|&d| d != b && named(d, &["tail"]) && ancestors(d).any(|a| a == b))
            })
            .collect();
        // prop tips and tail ends first, then the other chain ends, then the rest
        let tier = |s: &BoneStat| {
            if s.tip || tails.contains(&s.node) {
                0
            } else if ends.contains(&s.node) {
                1
            } else {
                2
            }
        };
        // the pelvis (else the topmost measured node), then the moving nodes by tier and largest
        // motion, 6 in all; a motion that repeats a reported one is skipped
        let mut kept: Vec<&BoneStat> = nodes
            .iter()
            .copied()
            .find(|&b| named(b, &["pelvis", "hips"]))
            .or(nodes.first().copied())
            .map(|b| of_node[&b])
            .into_iter()
            .collect();
        let mut rest: Vec<&BoneStat> = stats
            .iter()
            .filter(|s| {
                (tier(s) < 2 || stands_for.get(&s.node) == Some(&s.node))
                    && (s.delta_mag >= 0.005 || s.arc_m >= 0.005)
            })
            .collect();
        rest.sort_by(|a, b| {
            tier(a)
                .cmp(&tier(b))
                .then(score(b).total_cmp(&score(a)))
                .then(a.node.cmp(&b.node))
        });
        for s in rest {
            if kept.len() >= 6 {
                break;
            }
            if !kept.iter().any(|k| same_motion(k, s)) {
                kept.push(s);
            }
        }
        kept.sort_by(|a, b| score(b).total_cmp(&score(a)).then(a.node.cmp(&b.node)));
        kept
    };
    for b in &kept_bones {
        if let Some((frame, _, pos)) = b.jerk_spike {
            red_markers.push(RedMarker { frame, pos });
        }
    }

    let mut warnings = Vec::new();

    // 1. ground_penetration
    let mut best_pen: Option<(usize, String, f64, usize, usize, V)> = None;
    for b in (0..node_count).filter(|&b| measured[b]) {
        let mut worst_depth = 0.0;
        let mut first_f = usize::MAX;
        let mut last_f = 0usize;
        let mut worst_pos = V::default();
        for (fi, &orig_f) in frame_indices.iter().enumerate() {
            let p = after_worlds[fi][b].1;
            let depth = floor_y - p.dot(up);
            if depth > 0.01 {
                first_f = first_f.min(orig_f);
                last_f = last_f.max(orig_f);
                if depth > worst_depth {
                    worst_depth = depth;
                    worst_pos = p;
                }
            }
        }
        if worst_depth > 0.01
            && best_pen
                .as_ref()
                .is_none_or(|(_, _, d, _, _, _)| worst_depth > *d)
        {
            let name = if after_m.names[b].is_empty() {
                format!("#{b}")
            } else {
                after_m.names[b].clone()
            };
            best_pen = Some((b, name, worst_depth, first_f, last_f, worst_pos));
        }
    }
    if let Some((_, name, depth, start_f, end_f, pos)) = best_pen {
        red_markers.push(RedMarker {
            frame: start_f,
            pos,
        });
        warnings.push(obj([
            ("type", st("ground_penetration")),
            ("bone", st(&name)),
            ("max_depth_m", J::Num(round2(depth))),
            ("frames", arr([num(start_f), num(end_f)])),
        ]));
    }

    // Estimate character height and rest foot clearance
    let (mut min_ry, mut max_ry) = (f64::INFINITY, f64::NEG_INFINITY);
    for mxf in rest_world.iter() {
        min_ry = min_ry.min(mxf.1.dot(up));
        max_ry = max_ry.max(mxf.1.dot(up));
    }
    let char_height = if min_ry.is_finite() {
        (max_ry - min_ry).max(0.5)
    } else {
        1.7
    };

    // 2. foot_sliding
    let foot_nodes: Vec<usize> = after_m
        .names
        .iter()
        .enumerate()
        .filter(|&(i, nm)| {
            let lo = nm.to_ascii_lowercase();
            measured[i]
                && (lo.contains("foot")
                    || lo.contains("ankle")
                    || lo.contains("toe")
                    || lo.contains("paw"))
        })
        .map(|(i, _)| i)
        .collect();

    let mut foot_grounded_per_frame = vec![Vec::<usize>::new(); n];
    let mut worst_slide: Option<(String, f64, usize, usize)> = None;
    let ground_thresh = (0.04 * char_height).clamp(0.03, 0.08);
    for &b in &foot_nodes {
        let clearance = (rest_world[b].1.dot(up) - min_ry).clamp(0.0, 0.15);
        let mut grounded = vec![false; n];
        for (fi, g) in grounded.iter_mut().enumerate() {
            let h = after_worlds[fi][b].1.dot(up) - clearance - floor_y;
            if h <= ground_thresh {
                *g = true;
                foot_grounded_per_frame[fi].push(b);
            }
        }
        let mut cur_dist = 0.0;
        let mut cur_start = None;
        let mut best_span: Option<(f64, usize, usize)> = None;
        for fi in 1..n {
            if grounded[fi - 1] && grounded[fi] {
                let (g0, g1) = (
                    ground(after_worlds[fi - 1][b].1),
                    ground(after_worlds[fi][b].1),
                );
                let horiz = (g1.0 - g0.0).hypot(g1.1 - g0.1);
                let h_speed = horiz * fps;
                if h_speed > 0.35 {
                    cur_dist += horiz;
                    let s = *cur_start.get_or_insert(frame_indices[fi - 1]);
                    let e = frame_indices[fi];
                    if best_span.is_none_or(|(bd, _, _)| cur_dist > bd) {
                        best_span = Some((cur_dist, s, e));
                    }
                } else {
                    cur_dist = 0.0;
                    cur_start = None;
                }
            } else {
                cur_dist = 0.0;
                cur_start = None;
            }
        }
        if let Some((dist, sf, ef)) = best_span
            && dist > 0.02
            && worst_slide.as_ref().is_none_or(|(_, bd, _, _)| dist > *bd)
        {
            let name = if after_m.names[b].is_empty() {
                format!("#{b}")
            } else {
                after_m.names[b].clone()
            };
            worst_slide = Some((name, dist, sf, ef));
        }
    }
    if let Some((bone, dist, sf, ef)) = worst_slide {
        warnings.push(obj([
            ("type", st("foot_sliding")),
            ("bone", st(&bone)),
            ("slide_m", J::Num(round2(dist))),
            ("frames", arr([num(sf), num(ef)])),
        ]));
    }

    // 3. balance: the CoM and the capture point (CoM + horizontal CoM velocity x sqrt(h / g)) against
    // the support polygon of the grounded feet; a verdict only on a bound the request gives
    let mass_options = MassOptions {
        preset: MassPreset::parse(&j["mass_preset"])?,
        ..MassOptions::default()
    };
    let mass_model = estimate(after_m, &rest_world, &mass_options);
    let com_positions: Vec<V> = after_worlds
        .iter()
        .map(|w| mass_model.com(w, &after_m.order))
        .collect();

    let (balance_id, balance_name, mass_shift_gain) =
        pick_balance_target(after_m, &mass_model, &after_m.order, &foot_nodes);

    let pad_r = (0.06 * char_height).clamp(0.05, 0.12);
    let th = crate::input_doc(j, "thresholds")?;
    let com_bound = th["balance_offset_m"].opt_f(f64::INFINITY)?;
    let capture_bound = th["capture_point_offset_m"].opt_f(f64::INFINITY)?;
    // the snap patch is score's non_hit_angular_pop: only when thresholds names popping
    let asks_popping = POPPING_KEYS.iter().any(|k| th[*k] != J::Null);
    let mut support_polys = Vec::with_capacity(n);
    let mut worst_bal = None;
    let mut worst_capture: Option<(f64, usize)> = None;
    let mut frames_supported = 0usize;
    // [CoM, capture point]: (largest offset outside the polygon m, its frame, frames outside)
    let mut outside = [(0.0_f64, 0usize, 0usize); 2];
    for fi in 0..n {
        let feet: Vec<(f64, f64)> = foot_grounded_per_frame[fi]
            .iter()
            .map(|&fb| ground(after_worlds[fi][fb].1))
            .collect();
        if !feet.is_empty() {
            frames_supported += 1;
            let hull = convex_hull_xz(feet.clone());
            let com = com_positions[fi];
            let com_g = ground(com);
            let (prev, next) = (fi.saturating_sub(1), (fi + 1).min(n - 1));
            let com_vel =
                (com_positions[next] - com_positions[prev]) * (fps / (next - prev).max(1) as f64);
            let height = (com.dot(up) - floor_y).max(0.0);
            let capture = ground(com + com_vel * (height / 9.81).sqrt());
            let ((near_x, near_z), offset) = support_margin(com_g, &hull, pad_r);
            let (_, capture_offset) = support_margin(capture, &hull, pad_r);
            for (o, v) in outside.iter_mut().zip([offset, capture_offset]) {
                if v > 0.0 {
                    o.2 += 1;
                }
                if v > o.0 {
                    (o.0, o.1) = (v, frame_indices[fi]);
                }
            }
            if capture_offset > capture_bound
                && worst_capture.is_none_or(|(bd, _)| capture_offset > bd)
            {
                worst_capture = Some((capture_offset, frame_indices[fi]));
            }
            if offset > com_bound {
                let inv = 1.0 / hull.len() as f64;
                let cx = hull.iter().map(|c| c.0).sum::<f64>() * inv;
                let cz = hull.iter().map(|c| c.1).sum::<f64>() * inv;
                let lean = basis.project_delta(hu * (com_g.0 - cx) + hv * (com_g.1 - cz));
                let com_speed = if fi > 0 {
                    (com_positions[fi] - com_positions[fi - 1]).len() * fps
                } else {
                    0.0
                };
                if worst_bal.is_none_or(|(bd, _, _, _, _)| offset > bd) {
                    let inward = hu * (cx - com_g.0) + hv * (cz - com_g.1);
                    let nudge = if inward.len() > 1e-6 {
                        inward.unit() * 0.02
                    } else {
                        V::default()
                    };
                    let shift_w = (hu * (near_x - com_g.0) + hv * (near_z - com_g.1) + nudge)
                        * mass_shift_gain;
                    let shift_local = after_m
                        .parent
                        .get(balance_id)
                        .and_then(|p| *p)
                        .map_or(shift_w, |par| after_worlds[fi][par].inv_dir(shift_w));
                    worst_bal = Some((
                        offset,
                        frame_indices[fi],
                        lean,
                        com_speed < 0.5,
                        shift_local.a().map(round4),
                    ));
                }
            }
        }
        // drawn by motion-sheet: the grounded feet dilated by pad_r as diamonds
        support_polys.push(convex_hull_xz(
            feet.iter()
                .flat_map(|&(x, z)| {
                    [
                        (x + pad_r, z),
                        (x - pad_r, z),
                        (x, z + pad_r),
                        (x, z - pad_r),
                    ]
                })
                .collect(),
        ));
    }
    let mut suggested_patches = Vec::new();
    if let Some((offset_m, f, lean, is_static, trans_local)) = worst_bal {
        warnings.push(obj([
            ("type", st("balance_instability")),
            ("offset_m", J::Num(round2(offset_m))),
            ("frame", num(f)),
            (
                "lean_m",
                obj([("fwd", J::Num(lean[0])), ("right", J::Num(lean[1]))]),
            ),
            (
                "phase_hint",
                st(if is_static {
                    "static_stance"
                } else {
                    "dynamic_leap_or_dash"
                }),
            ),
        ]));
        suggested_patches.push(obj([
            ("op", st("clip-edit")),
            ("issue", st("com_support_drift")),
            ("frame", num(f)),
            (
                "patch",
                obj([(
                    "deltas",
                    arr([obj([
                        ("bone", st(&balance_name)),
                        ("from_frame", num(f.saturating_sub(2))),
                        ("to_frame", num((f + 2).min(last_frame))),
                        ("trans", nums(trans_local)),
                        ("ease_in_f", num(2)),
                        ("ease_out_f", num(2)),
                    ])]),
                )]),
            ),
            (
                "reason",
                st(&format!(
                    "CoM outside foot support by {:.2}m at frame {f}; shift '{balance_name}'.",
                    offset_m
                )),
            ),
        ]));
    }
    if let Some((offset_m, f)) = worst_capture {
        warnings.push(obj([
            ("type", st("capture_point_outside")),
            ("offset_m", J::Num(round2(offset_m))),
            ("frame", num(f)),
        ]));
    }
    let balance_json = (frames_supported > 0).then(|| {
        let summary = |(max_m, f, count): (f64, usize, usize)| {
            let mut s = obj([
                ("max_offset_m", J::Num(round4(max_m))),
                ("frames_outside", num(count)),
            ]);
            if count > 0 {
                s["frame"] = num(f);
            }
            s
        };
        obj([
            ("frames_supported", num(frames_supported)),
            ("support_pad_m", J::Num(round4(pad_r))),
            ("com", summary(outside[0])),
            ("capture_point", summary(outside[1])),
        ])
    });

    // 4. self_collision_or_hyperextension (<1 ms bone-capsule distance + quat flip/snap)
    let m_nodes = after_m.rest.len();
    let mut capsules = Vec::new();
    for c in 0..m_nodes {
        if let Some(p) = after_m.parent[c]
            && p < m_nodes
        {
            let len = (rest_world[c].1 - rest_world[p].1).len();
            if len > 0.04 && measured[p] && measured[c] {
                capsules.push((p, c, (0.14 * len).clamp(0.02, 0.10)));
            }
        }
    }
    // A parent tree has only three ways for distinct nodes to be within
    // two hops: parent/child, grandparent/child or siblings.
    let parent = |b: usize| after_m.parent[b];
    let near = |a, b| {
        a == b
            || parent(a) == Some(b)
            || parent(b) == Some(a)
            || parent(a).and_then(parent) == Some(b)
            || parent(b).and_then(parent) == Some(a)
            || (parent(a).is_some() && parent(a) == parent(b))
    };

    let mut worst_col: Option<(String, String, f64, usize)> = None;
    for i in 0..capsules.len() {
        let (a0, a1, ra) = capsules[i];
        for &(b0, b1, rb) in &capsules[i + 1..] {
            if near(a0, b0) || near(a0, b1) || near(a1, b0) || near(a1, b1) {
                continue;
            }
            for (fi, &orig_f) in frame_indices.iter().enumerate() {
                let d = seg_seg_dist(
                    after_worlds[fi][a0].1,
                    after_worlds[fi][a1].1,
                    after_worlds[fi][b0].1,
                    after_worlds[fi][b1].1,
                );
                let pen = (ra + rb) - d;
                if pen > 0.03 && worst_col.as_ref().is_none_or(|(_, _, bp, _)| pen > *bp) {
                    let na = if after_m.names[a1].is_empty() {
                        format!("#{a1}")
                    } else {
                        after_m.names[a1].clone()
                    };
                    let nb = if after_m.names[b1].is_empty() {
                        format!("#{b1}")
                    } else {
                        after_m.names[b1].clone()
                    };
                    worst_col = Some((na, nb, pen, orig_f));
                }
            }
        }
    }

    let mut worst_snap: Option<(usize, String, f64, usize, bool)> = None;
    for fi in 1..n {
        for b in (0..m_nodes).filter(|&b| measured[b]) {
            let q0 = rotations[fi - 1][b];
            let q1 = rotations[fi][b];
            let raw_dot = q0.dot(q1);
            let deg = 2.0 * raw_dot.abs().min(1.0).acos().to_degrees();
            if (raw_dot < -0.1 && deg > 60.0) || deg > 115.0 {
                let name = if after_m.names[b].is_empty() {
                    format!("#{b}")
                } else {
                    after_m.names[b].clone()
                };
                if worst_snap.as_ref().is_none_or(|(_, _, bd, _, _)| deg > *bd) {
                    worst_snap = Some((b, name, deg, frame_indices[fi], raw_dot < -0.1));
                }
            }
        }
    }

    if let Some((b_id, name, deg, f, is_flip)) = worst_snap {
        red_markers.push(RedMarker {
            frame: f,
            pos: after_worlds[frame_indices.iter().position(|&x| x == f).unwrap_or(0)][b_id].1,
        });
        warnings.push(obj([
            ("type", st("self_collision_or_hyperextension")),
            (
                "kind",
                st(if is_flip {
                    "quaternion_flip"
                } else {
                    "hyperextension_snap"
                }),
            ),
            ("bone", st(&name)),
            ("jump_deg", J::Num(round2(deg))),
            ("frame", num(f)),
        ]));
        if asks_popping {
            suggested_patches.push(obj([
                ("op", st("clip-edit")),
                ("issue", st("non_hit_angular_pop")),
                ("frame", num(f)),
                (
                    "patch",
                    obj([
                        ("interpolation", st("bezier")),
                        (
                            "smooth_spans",
                            arr([obj([
                                ("bone", st(&name)),
                                ("from_frame", num(f.saturating_sub(2))),
                                ("to_frame", num((f + 2).min(last_frame))),
                                ("sigma", J::Num(1.4)),
                            ])]),
                        ),
                    ]),
                ),
                (
                    "reason",
                    st(&format!(
                        "Quaternion/angular snap ({deg:.1} deg) on '{name}' at frame {f}; smooth span."
                    )),
                ),
            ]));
        }
    } else if let Some((ba, bb, pen, f)) = worst_col {
        warnings.push(obj([
            ("type", st("self_collision_or_hyperextension")),
            ("kind", st("capsule_penetration")),
            ("bones", arr([st(&ba), st(&bb)])),
            ("penetration_m", J::Num(round2(pen))),
            ("frame", num(f)),
        ]));
    }

    warnings.truncate(6);

    let bones_json = arr(kept_bones.iter().map(|b| {
        let mut entry = obj([
            ("bone", st(&b.label)),
            ("peak_f", num(b.peak_f)),
            (
                "delta_m",
                obj([
                    ("fwd", J::Num(b.delta[0])),
                    ("right", J::Num(b.delta[1])),
                    ("up", J::Num(b.delta[2])),
                ]),
            ),
            ("arc_m", J::Num(round2(b.arc_m))),
            ("peak_vel_mps", J::Num(round2(b.peak_vel_mps))),
            ("peak_vel_f", num(b.peak_vel_f)),
            ("peak_acc_mps2", J::Num(round2(b.peak_acc_mps2))),
        ]);
        if let Some((jf, jm, _)) = b.jerk_spike {
            entry["jerk_spike"] = obj([("f", num(jf)), ("mps3", J::Num(jm))]);
        }
        entry
    }));

    let head_summary = if let Some(b) = kept_bones.first() {
        format!(
            "{} {:+.2}m Fwd {:+.2}m Right {:+.2}m Up (arc {:.2}m, vmax {:.2}m/s@f{})",
            b.label,
            b.delta[0],
            b.delta[1],
            b.delta[2],
            round2(b.arc_m),
            round2(b.peak_vel_mps),
            b.peak_vel_f
        )
    } else {
        "No significant bone displacement".to_string()
    };
    let summary = if warnings.is_empty() {
        head_summary
    } else {
        let kinds: Vec<_> = warnings.iter().filter_map(|w| w["type"].s().ok()).collect();
        format!(
            "{head_summary}; {} warning(s): {}",
            warnings.len(),
            kinds.join(", ")
        )
    };

    let mut diff_json = obj([
        ("summary", st(&summary)),
        (
            "basis",
            obj([
                ("forward", nums(basis.forward.a().map(round4))),
                ("right", nums(basis.right.a().map(round4))),
                ("up", nums(basis.up.a().map(round4))),
            ]),
        ),
        ("bones", bones_json),
        ("floor_height_m", J::Num(floor_y)),
        ("floor_source", st(floor_source)),
    ]);
    if let Some(b) = balance_json {
        diff_json["balance"] = b;
    }
    if !warnings.is_empty() {
        diff_json["warnings"] = arr(warnings.clone());
    }
    if !suggested_patches.is_empty() {
        suggested_patches.truncate(3);
        diff_json["suggested_patches"] = arr(suggested_patches);
    }

    Ok(MotionAnalysis {
        basis,
        floor_y,
        sampled_frames: frame_indices,
        after_worlds,
        com_positions,
        support_polys,
        markers: red_markers,
        warnings,
        diff_json,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::{M, Q, Tr};

    #[test]
    fn long_clips_keep_odd_frames_and_single_frame_sheets() {
        assert_eq!(analysis_range(2999, None).unwrap().count(), 3000);
        let j = obj([("start_frame", num(1001)), ("end_frame", num(1001))]);
        assert_eq!(analysis_range(2999, Some(&j)).unwrap(), 1001..=1001);
        assert!(analysis_range(1000, Some(&j)).is_err());
    }

    #[test]
    fn seg_seg_dist_handles_crossing_and_parallel_segments() {
        // Orthogonal skew crossing in XZ separated by 0.25 along Y
        let d = seg_seg_dist(
            V(-1.0, 0.0, 0.0),
            V(1.0, 0.0, 0.0),
            V(0.0, 0.25, -1.0),
            V(0.0, 0.25, 1.0),
        );
        assert!((d - 0.25).abs() < 1e-6);

        // Intersecting segments at origin
        let d0 = seg_seg_dist(
            V(-1.0, 0.0, 0.0),
            V(1.0, 0.0, 0.0),
            V(0.0, -1.0, 0.0),
            V(0.0, 1.0, 0.0),
        );
        assert!(d0 < 1e-9);
    }

    #[test]
    fn character_basis_maps_world_forward_right_up() {
        let rest_w = World {
            nodes: vec![
                M(
                    [V(1., 0., 0.), V(0., 1., 0.), V(0., 0., 1.)],
                    V(0., 1.0, 0.),
                ),
                M(
                    [V(1., 0., 0.), V(0., 1., 0.), V(0., 0., 1.)],
                    V(0., 1.7, 0.),
                ),
                M(
                    [V(1., 0., 0.), V(0., 1., 0.), V(0., 0., 1.)],
                    V(0.3, 1.2, 0.),
                ),
                M(
                    [V(1., 0., 0.), V(0., 1., 0.), V(0., 0., 1.)],
                    V(-0.3, 1.2, 0.),
                ),
            ],
            morph: BTreeMap::new(),
        };
        let m = Model {
            deps: vec![],
            doc: obj([("asset", obj([("version", st("2.0"))]))]),
            bin: vec![],
            names: vec![
                "Hips".into(),
                "Head".into(),
                "LeftHand".into(),
                "RightHand".into(),
            ],
            parent: vec![None, Some(0), Some(0), Some(0)],
            order: vec![0, 1, 2, 3],
            rest: vec![Tr::default(); 4],
            meshes: vec![],
        };
        let basis = WorldBasis::resolve(&m, &rest_w, &J::Null, V::Y);
        assert!((basis.forward.2 - 1.0).abs() < 1e-6);
        assert!((basis.right.0 - (-1.0)).abs() < 1e-6);
        let d = basis.project_delta(V(-0.4, 0.5, 0.6));
        assert_eq!(d, [0.6, 0.4, 0.5]);
        let _ = Q::default();
    }
}
