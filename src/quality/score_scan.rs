use super::score_input::Setup;
use super::{GateAccum, Peak, angle, mark, measure_fidelity, measure_geometry_from_verts};
use crate::mesh_bvh::{FlatBvh, MeshCollisionAsset, MeshCollisionConfig, PairAggregate};
use crate::{R, json::*, math::*, model::*};
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Metrics {
    pub(super) peaks: BTreeMap<&'static str, Peak>,
}

impl Metrics {
    fn see(&mut self, key: &'static str, val: f64, f: usize) {
        self.peaks.entry(key).or_default().see(val, f);
    }
    pub(super) fn set(&mut self, key: &'static str, peak: Peak) {
        self.peaks.insert(key, peak);
    }
}

#[derive(Default)]
pub(super) struct FootTrack {
    anchor: Option<V>,
    pub(super) slide: Peak,
    pub(super) contact_frames: usize,
    sole: Option<Sole>,
}

#[derive(Default)]
struct Sole {
    patch: Vec<(usize, Vec<usize>)>,
    anchor: Vec<V>,
    slide: Peak,
    penetration: Peak,
}

impl Sole {
    // Follow the same vertices after touchdown. Reselecting the lowest point each
    // frame hides a sole rotating under a stationary ankle.
    fn at_contact(m: &Model, s: &Setup, w: &World, foot: usize) -> Self {
        let mut part = vec![false; m.names.len()];
        for &i in &m.order {
            part[i] = i == foot || m.parent[i].is_some_and(|p| part[p]);
        }
        let mut candidates = vec![];
        let mut low = f64::INFINITY;
        for (k, mesh) in m.meshes.iter().enumerate() {
            let ids: Vec<_> = mesh
                .weights
                .iter()
                .enumerate()
                .filter_map(|(i, weights)| {
                    let &(j, weight) = weights.iter().max_by(|a, b| a.1.total_cmp(&b.1))?;
                    (weight > 0. && part[mesh.binds.get(j)?.0]).then_some(i)
                })
                .collect();
            if !ids.is_empty() {
                let points = mesh.skin_indices(w, ids.iter().copied());
                for p in &points {
                    low = low.min(p.dot(s.up_axis));
                }
                candidates.push((k, ids, points));
            }
        }
        let mut sole = Self::default();
        for (k, ids, points) in candidates {
            let patch: Vec<_> = ids
                .into_iter()
                .zip(points)
                .filter_map(|(i, p)| ((p.dot(s.up_axis) - low) * s.units <= 0.005).then_some(i))
                .collect();
            if !patch.is_empty() {
                sole.patch.push((k, patch));
            }
        }
        sole
    }

    fn observe(&mut self, m: &Model, s: &Setup, w: &World, f: usize, first: bool) {
        if first {
            self.anchor.clear();
        }
        let points = self
            .patch
            .iter()
            .flat_map(|(k, ids)| m.meshes[*k].skin_indices(w, ids.iter().copied()));
        for (i, p) in points.enumerate() {
            if first {
                self.anchor.push(p);
            }
            let d = p - self.anchor[i];
            let horizontal = d - s.up_axis * d.dot(s.up_axis);
            self.slide.see(horizontal.len() * s.units * 100., f);
            self.penetration
                .see((s.floor - p.dot(s.up_axis)) * s.unit_scale_to_cm, f);
        }
    }
}

impl FootTrack {
    pub(super) fn sole_report(&self) -> J {
        match &self.sole {
            Some(sole) if !sole.anchor.is_empty() => obj([
                ("vertices", num(sole.anchor.len())),
                ("slide_cm", sole.slide.report()),
                ("penetration_cm", sole.penetration.report()),
            ]),
            _ => J::Null,
        }
    }
}

#[derive(Default)]
pub(super) struct FidelityRows {
    pub(super) sums: BTreeMap<&'static str, (f64, usize)>,
    pub(super) peak_bones: BTreeMap<&'static str, (f64, usize)>,
    pub(super) worst: Vec<(f64, J)>,
}

#[derive(Default)]
pub(super) struct SilhouetteRows {
    pub(super) report: crate::silhouette::Report,
    pub(super) measurements: Vec<Vec<(f64, [f64; 2])>>,
    pub(super) part_frames: Vec<J>,
}

pub(super) struct LimitScan {
    pub(super) count: usize,
    pub(super) last_frame_by_node: J,
    pub(super) worst: (f64, usize),
}

pub(super) struct PoseScan {
    pub(super) worlds: Vec<World>,
    pub(super) feet: Vec<FootTrack>,
    pub(super) limits: LimitScan,
    pub(super) length_fixes: Vec<(usize, usize, V)>,
    pub(super) event_speed: Vec<f64>,
    pub(super) event_peak: Peak,
    pub(super) fidelity: FidelityRows,
    pub(super) silhouette: SilhouetteRows,
}

pub(super) fn scan_poses(
    m: &Model,
    s: &Setup,
    gate_acc: &mut GateAccum,
    metrics: &mut Metrics,
) -> R<PoseScan> {
    let (fps, n) = (s.fps, s.n);
    let mut scan = PoseScan {
        worlds: Vec::with_capacity(n),
        feet: s.feet.iter().map(|_| FootTrack::default()).collect(),
        limits: LimitScan {
            count: 0,
            last_frame_by_node: obj([]),
            worst: (0., 0usize),
        },
        length_fixes: vec![],
        event_speed: vec![],
        event_peak: Peak::default(),
        fidelity: FidelityRows::default(),
        silhouette: SilhouetteRows::default(),
    };
    let mut prev = s.base.clone();
    let mut lastvel = vec![V::default(); m.names.len()];
    for f in 0..n {
        let pose = s.clip.pose(m, f as f64 / fps);
        let w = s.clip.world_pose(m, f as f64 / fps, &pose);
        if let Some(r) = &s.silhouette {
            let rows = &mut scan.silhouette;
            let (row, parts) = rows
                .report
                .observe(r, m, &w, f, &s.labels, true, s.frame_parts);
            rows.measurements.push(row);
            rows.part_frames.push(parts);
        }
        if let Some(reference) = &s.fidelity {
            let rows = &mut scan.fidelity;
            measure_fidelity(
                m,
                reference,
                &w,
                f,
                &mut rows.sums,
                &mut rows.peak_bones,
                &mut rows.worst,
                |key, val| metrics.see(key, val, f),
                s.gate_mode
                    .then_some((&mut *gate_acc, s.warn.reproj, s.warn.bone_dir)),
            )?;
        }
        scan_joints(
            m,
            s,
            f,
            &w,
            &prev,
            &mut lastvel,
            &mut scan.length_fixes,
            gate_acc,
            metrics,
        );
        scan_feet(m, s, f, &w, &prev, &mut scan.feet, gate_acc, metrics)?;
        scan_limits(m, s, f, &w, &pose, &mut scan.limits, gate_acc, metrics);
        if let Some(mk) = s.event {
            let speed = (mark(&w, mk) - mark(&prev, mk)).len() * fps * s.units;
            scan.event_speed.push(speed);
            if (f as f64) >= s.event_window[0] && (f as f64) <= s.event_window[1] {
                scan.event_peak.see(speed, f)
            }
        }
        scan.worlds.push(w.clone());
        prev = w;
        crate::tick()?
    }
    Ok(scan)
}

#[allow(clippy::too_many_arguments)]
fn scan_joints(
    m: &Model,
    s: &Setup,
    f: usize,
    w: &World,
    prev: &World,
    lastvel: &mut [V],
    length_fixes: &mut Vec<(usize, usize, V)>,
    gate_acc: &mut GateAccum,
    metrics: &mut Metrics,
) {
    let rest = &s.rest;
    for &i in &s.ids {
        let vel = (w[i].1 - prev[i].1) * (s.fps * s.units);
        if f >= 2 {
            let jv = (vel - lastvel[i]).len() * s.fps;
            if s.gate_mode {
                gate_acc.record(
                    "jitter_m_s2",
                    &m.names[i],
                    false,
                    s.warn.jitter,
                    jv,
                    f,
                    Some(w[i].1.a()),
                );
            }
            metrics.see("jitter_m_s2", jv, f)
        }
        lastvel[i] = vel;
        if let Some(p) = m.parent[i] {
            let is_pelvis = s.rig.pelvis == Some(i);
            let parent_is_skin = s.skin_set.contains(&p);
            let detached = crate::rig::is_detached_or_control_bone(&m.names[i])
                || crate::rig::is_detached_or_control_bone(&m.names[p]);
            let in_anatomy = s.rig.pelvis.is_none() || s.pelvis_subtree.contains(&i);
            let allowed = s.exemptions.stretch_allowed(&m.names[i])
                || s.exemptions.stretch_allowed(&m.names[p]);
            if !is_pelvis && parent_is_skin && !detached && in_anatomy && !allowed {
                let len = (rest[i].1 - rest[p].1).len();
                if len > 1e-6 {
                    let d = w[i].1 - w[p].1;
                    let change = (d.len() / len - 1.).abs() * 100.;
                    if !s.gate_mode && change > s.warn.bone_length {
                        let dir = if d.len() > 1e-10 {
                            d.unit()
                        } else {
                            (rest[i].1 - rest[p].1).unit()
                        };
                        length_fixes.push((f, i, w[p].inv_dir(dir * len - d)));
                    }
                    if s.gate_mode {
                        let pair_name = format!("{}->{}", m.names[p], m.names[i]);
                        let mid = ((w[p].1 + w[i].1) * 0.5).a();
                        gate_acc.record(
                            "bone_length_change_pct",
                            &pair_name,
                            true,
                            s.warn.bone_length,
                            change,
                            f,
                            Some(mid),
                        );
                    }
                    metrics.see("bone_length_change_pct", change, f)
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn scan_feet(
    m: &Model,
    s: &Setup,
    f: usize,
    w: &World,
    prev: &World,
    tracks: &mut [FootTrack],
    gate_acc: &mut GateAccum,
    metrics: &mut Metrics,
) -> R<()> {
    let (up_axis, units, cfg) = (s.up_axis, s.units, &s.cfg);
    for (foot, track) in s.feet.iter().zip(tracks) {
        let i = foot.id;
        let p = w[i].1;
        let contact = if foot.mask.is_empty() {
            (p.dot(up_axis) - s.base[i].1.dot(up_axis)) * units
                <= cfg["contact_height_m"].opt_f(0.035)?
                && (p.dot(up_axis) - prev[i].1.dot(up_axis)).abs() * s.fps * units
                    <= cfg["contact_vertical_speed_m_s"].opt_f(0.25)?
        } else {
            foot.mask[f]
        };
        if f > 0 && !foot.spans.is_empty() && foot.spans[f] != foot.spans[f - 1] {
            track.anchor = None;
        }
        if contact {
            track.contact_frames += 1;
            if !s.gate_mode {
                track
                    .sole
                    .get_or_insert_with(|| Sole::at_contact(m, s, w, i))
                    .observe(m, s, w, f, track.anchor.is_none());
            }
            let initial = *track.anchor.get_or_insert(p);
            let delta = p - initial;
            let horiz = delta - up_axis * delta.dot(up_axis);
            let cm = horiz.len() * 100. * units;
            track.slide.see(cm, f);
            if s.gate_mode {
                gate_acc.record(
                    "foot_slide_cm",
                    &m.names[i],
                    false,
                    s.warn.foot_slide,
                    cm,
                    f,
                    Some(p.a()),
                );
            }
            metrics.see("foot_slide_cm", cm, f)
        } else {
            track.anchor = None
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn scan_limits(
    m: &Model,
    s: &Setup,
    f: usize,
    w: &World,
    pose: &[Tr],
    scan: &mut LimitScan,
    gate_acc: &mut GateAccum,
    metrics: &mut Metrics,
) {
    for &(i, lo, hi) in &s.limits {
        let d = angle(pose[i].q, m.rest[i].q);
        let excess = (lo - d).max(d - hi).max(0.);
        if excess > scan.worst.0 {
            scan.worst = (excess, i)
        }
        if excess > 1e-4 {
            scan.count += 1;
            scan.last_frame_by_node[&format!("#{i}")[..]] = num(f)
        }
        if s.gate_mode {
            gate_acc.record(
                "joint_limit_excess_deg",
                &m.names[i],
                false,
                s.warn.joint_limit,
                excess,
                f,
                Some(w[i].1.a()),
            );
        }
        metrics.see("joint_limit_excess_deg", excess, f)
    }
}

pub(super) struct GeometryScan {
    pub(super) col_cfg: MeshCollisionConfig,
    pub(super) mesh_pen_aggs: Vec<PairAggregate>,
    pub(super) grip_summaries: Vec<crate::grip_qa::GripConstraintSummary>,
    /// the checks behind grip_summaries, same order
    pub(super) grip_specs: Vec<crate::grip_qa::GripSpec>,
}

/// Append static meshes from `mesh_penetration.external` into an augmented model/world copy.
fn with_external_meshes(
    m: &Model,
    j: &J,
    worlds: &[World],
    load: &dyn Fn(&std::path::Path) -> R<std::sync::Arc<Model>>,
) -> R<Option<(Model, Vec<World>)>> {
    let entries = match j["mesh_penetration"]["external"].list() {
        Ok(list) if !list.is_empty() => list,
        _ => return Ok(None),
    };
    let mut aug = Model {
        deps: Vec::new(),
        doc: J::Null,
        bin: Vec::new(),
        names: m.names.clone(),
        parent: m.parent.clone(),
        order: m.order.clone(),
        rest: m.rest.clone(),
        meshes: m
            .meshes
            .iter()
            .map(|mesh| Mesh {
                targets: mesh.targets.clone(),
                defaults: mesh.defaults.clone(),
                material: mesh.material,
                double_sided: mesh.double_sided,
                uv: mesh.uv.clone(),
                node: mesh.node,
                verts: mesh.verts.clone(),
                normals: mesh.normals.clone(),
                colors: mesh.colors.clone(),
                shell_mask: mesh.shell_mask.clone(),
                triangles: mesh.triangles.clone(),
                weights: mesh.weights.clone(),
                binds: mesh.binds.clone(),
            })
            .collect(),
    };
    let mut added_nodes = 0usize;
    for entry in entries {
        let model_path = entry["model"].s()?;
        let ext = load(std::path::Path::new(model_path))?;
        let place = crate::assemble::transform(entry)?.mat();
        let ext_rest = ext.world(&ext.rest);
        let req: Vec<String> = match entry["nodes"].list() {
            Ok(list) => list
                .iter()
                .map(|v| v.s().map(str::to_owned))
                .collect::<R<_>>()?,
            Err(_) => Vec::new(),
        };
        let mut matched = vec![false; req.len()];
        for (mi, smesh) in ext.meshes.iter().enumerate() {
            let dname = crate::mesh_bvh::mesh_display_name(&ext, mi);
            if !req.is_empty() {
                let mut any = false;
                for (ri, want) in req.iter().enumerate() {
                    let hit = dname == *want
                        || std::iter::successors(Some(smesh.node), |&k| ext.parent[k])
                            .any(|k| ext.names.get(k).map(String::as_str) == Some(want.as_str()));
                    if hit {
                        matched[ri] = true;
                        any = true;
                    }
                }
                if !any {
                    continue;
                }
            }
            let node_idx = aug.names.len();
            let label = if dname.is_empty() {
                format!("external_{added_nodes}")
            } else {
                dname
            };
            aug.names.push(label);
            aug.parent.push(None);
            aug.order.push(node_idx);
            aug.rest.push(Tr::default());
            let verts: Vec<V> = smesh
                .skin(&ext_rest)
                .into_iter()
                .map(|v| place.pt(v))
                .collect();
            aug.meshes.push(Mesh {
                targets: Vec::new(),
                defaults: Vec::new(),
                material: None,
                double_sided: smesh.double_sided,
                uv: Vec::new(),
                node: node_idx,
                verts,
                normals: Vec::new(),
                colors: Vec::new(),
                shell_mask: Vec::new(),
                triangles: smesh.triangles.clone(),
                weights: Vec::new(),
                binds: Vec::new(),
            });
            added_nodes += 1;
        }
        for (want, hit) in req.iter().zip(matched) {
            if !hit {
                return crate::fail(&format!(
                    "mesh_penetration.external node '{want}' not found in {model_path}"
                ));
            }
        }
    }
    if added_nodes == 0 {
        return Ok(None);
    }
    let aug_worlds: Vec<World> = worlds
        .iter()
        .map(|w| {
            let mut nodes = Vec::with_capacity(w.nodes.len() + added_nodes);
            nodes.extend_from_slice(&w.nodes);
            nodes.resize(w.nodes.len() + added_nodes, Tr::default().mat());
            World {
                nodes,
                morph: w.morph.clone(),
            }
        })
        .collect();
    Ok(Some((aug, aug_worlds)))
}

/// Single-pass skinned-mesh geometry + BVH penetration + hand-prop grip evaluation
pub(super) fn scan_geometry(
    m: &Model,
    j: &J,
    s: &Setup,
    worlds: &[World],
    load: &dyn Fn(&std::path::Path) -> R<std::sync::Arc<Model>>,
    gate_acc: &mut GateAccum,
    metrics: &mut Metrics,
) -> R<GeometryScan> {
    let actor_mesh_count = m.meshes.len();
    let ext_aug = with_external_meshes(m, j, worlds, load)?;
    let (m, worlds): (&Model, &[World]) = match &ext_aug {
        Some((am, aw)) => (am, aw),
        None => (m, worlds),
    };
    let grip_set =
        crate::grip_qa::GripConstraintSet::parse(m, j, &s.rig, worlds, s.unit_scale_to_cm)?;
    let col_cfg = MeshCollisionConfig::from_job(j, s.unit_scale_to_cm);
    let col_asset = if (col_cfg.enabled || !grip_set.specs.is_empty()) && !m.meshes.is_empty() {
        let bind;
        let baseline_world = match col_cfg.baseline_frame.and_then(|bf| worlds.get(bf)) {
            Some(w) => w,
            None => {
                bind = bind_pose(m, &s.rest);
                &bind
            }
        };
        Some(MeshCollisionAsset::build(
            m,
            &s.rig,
            baseline_world,
            &grip_set.prop_names,
            &col_cfg,
        ))
    } else {
        None
    };
    let frame_geo = FrameGeometry {
        m,
        actor_mesh_count,
        worlds,
        s,
        col_asset: &col_asset,
        col_cfg: &col_cfg,
        grip_set: &grip_set,
    }
    .all_frames();

    let mut mesh_peak = Peak::default();
    let mut mesh_pen_map: BTreeMap<usize, PairAggregate> = BTreeMap::new();
    let mut grip_per_frame = Vec::with_capacity(s.n);
    for (f, fg) in frame_geo.into_iter().enumerate() {
        mesh_peak.see(fg.floor_pen_cm, f);
        if let Some(ap_cm) = fg.apparel_max_cm {
            metrics.see("apparel_penetration_cm", ap_cm, f);
        }
        if s.gate_mode {
            if let Some((fpen, pos, k)) = fg.floor_worst {
                let target = m
                    .names
                    .get(m.meshes[k].node)
                    .map(String::as_str)
                    .unwrap_or("body");
                gate_acc.record(
                    "floor_penetration_cm",
                    target,
                    false,
                    s.warn.floor_pen,
                    fpen,
                    f,
                    Some(pos),
                );
            }
            for (k, apen, pos) in fg.apparel_worst {
                let target = m
                    .names
                    .get(m.meshes[k].node)
                    .map(String::as_str)
                    .unwrap_or("apparel");
                gate_acc.record(
                    "apparel_penetration_cm",
                    target,
                    false,
                    s.warn.apparel_pen,
                    apen,
                    f,
                    Some(pos),
                );
            }
        }
        if let Some(asset) = &col_asset {
            for (pi, hit) in fg.pen_hits {
                match mesh_pen_map.entry(pi) {
                    std::collections::btree_map::Entry::Vacant(v) => {
                        v.insert(PairAggregate::new(asset, &asset.pairs[pi], f, hit));
                    }
                    std::collections::btree_map::Entry::Occupied(mut o) => {
                        let entry = o.get_mut();
                        entry.frames.push(f);
                        if hit.depth_cm > entry.max_depth_cm {
                            *entry = PairAggregate {
                                frames: std::mem::take(&mut entry.frames),
                                ..PairAggregate::new(asset, &asset.pairs[pi], f, hit)
                            };
                        }
                    }
                }
            }
        }
        grip_per_frame.push(fg.grip_row);
    }

    let mut mesh_pen_aggs: Vec<PairAggregate> = mesh_pen_map.into_values().collect();
    mesh_pen_aggs.sort_by(|a, b| {
        b.max_depth_cm
            .total_cmp(&a.max_depth_cm)
            .then_with(|| a.label.cmp(&b.label))
    });
    let grip_summaries = grip_set.aggregate(&grip_per_frame);
    metrics.set("floor_penetration_cm", mesh_peak);
    if col_cfg.enabled && col_asset.is_some() {
        // deepest pair first; 0 when no pair goes past min_depth_cm
        let deepest = mesh_pen_aggs.first().map_or(Peak::default(), |p| Peak {
            value: p.max_depth_cm,
            frame: p.peak_frame,
        });
        metrics.set("mesh_penetration_cm", deepest);
    }
    if !grip_set.specs.is_empty() {
        // frames where a check is past its own tolerance, summed over the checks
        let worst = grip_summaries.iter().max_by_key(|g| g.failed_frames.len());
        metrics.set(
            "grip_failed_frames",
            Peak {
                value: grip_summaries
                    .iter()
                    .map(|g| g.failed_frames.len())
                    .sum::<usize>() as f64,
                frame: worst.map_or(0, |g| g.peak_frame),
            },
        );
    }
    Ok(GeometryScan {
        col_cfg,
        mesh_pen_aggs,
        grip_summaries,
        grip_specs: grip_set.specs,
    })
}

/// The pose the skinned meshes were authored in, the reference for the overlap a model has before
/// any animation. In it every skin joint has the same skinning matrix (joint world x inverse bind
/// matrix), so skinning returns the authored vertices under one transform (an armature scale, say);
/// that shared matrix is the one of the bound joint nearest the root. A rest pose that differs from
/// it (an auto-rigged model) bends the mesh before any animation; joints whose rest already is the
/// bind pose keep the rest matrix exactly.
fn bind_pose(m: &Model, rest: &World) -> World {
    let mut w = rest.clone();
    if w.nodes.len() < m.rest.len() {
        w.nodes.resize(m.rest.len(), Tr::default().mat());
    }
    let close = |a: M, b: M| {
        let near = |u: V, v: V| (u - v).len() <= 1e-3 * (1. + v.len());
        (0..3).all(|k| near(a.0[k], b.0[k])) && near(a.1, b.1)
    };
    let depth = |mut b: usize| {
        let mut d = 0;
        while let Some(p) = m.parent[b] {
            (b, d) = (p, d + 1);
        }
        d
    };
    for mesh in &m.meshes {
        let Some(&(root, root_ibm)) = mesh.binds.iter().min_by_key(|(b, _)| depth(*b)) else {
            continue;
        };
        let shared = rest[root].mul(root_ibm);
        for &(joint, ibm) in &mesh.binds {
            let inv = M(
                [V(1., 0., 0.), V::Y, V(0., 0., 1.)].map(|a| ibm.inv_dir(a)),
                -ibm.inv_dir(ibm.1),
            );
            let bind = shared.mul(inv);
            let finite = bind.0.iter().chain([&bind.1]).all(|v| v.len().is_finite());
            if finite && !close(rest[joint].mul(ibm), shared) {
                w[joint] = bind;
            }
        }
    }
    w
}

struct FrameGeoOut {
    floor_pen_cm: f64,
    floor_worst: Option<(f64, [f64; 3], usize)>,
    apparel_max_cm: Option<f64>,
    apparel_worst: Vec<(usize, f64, [f64; 3])>,
    pen_hits: Vec<(usize, crate::mesh_bvh::PairHit)>,
    grip_row: Vec<Option<crate::grip_qa::GripFrameSample>>,
}

struct GeoBuffers {
    verts: Vec<Vec<V>>,
    bvh: Vec<FlatBvh>,
    part_bvh: Vec<Vec<FlatBvh>>,
    stack: Vec<(u32, u32)>,
    cand: Vec<(u32, u32)>,
}

impl GeoBuffers {
    fn new(m: &Model, actor_mesh_count: usize, col_asset: &Option<MeshCollisionAsset>) -> Self {
        Self {
            verts: m
                .meshes
                .iter()
                .enumerate()
                .map(|(k, mesh)| {
                    if k >= actor_mesh_count {
                        mesh.verts.clone()
                    } else {
                        Vec::with_capacity(mesh.verts.len())
                    }
                })
                .collect(),
            bvh: col_asset.as_ref().map_or_else(Vec::new, |ca| {
                ca.meshes.iter().map(|ma| ma.rest_bvh.clone()).collect()
            }),
            part_bvh: col_asset.as_ref().map_or_else(Vec::new, |ca| {
                ca.meshes
                    .iter()
                    .map(|ma| ma.parts.iter().map(|p| p.rest_bvh.clone()).collect())
                    .collect()
            }),
            stack: Vec::with_capacity(64),
            cand: Vec::with_capacity(128),
        }
    }
}

struct FrameGeometry<'a> {
    m: &'a Model,
    actor_mesh_count: usize,
    worlds: &'a [World],
    s: &'a Setup,
    col_asset: &'a Option<MeshCollisionAsset>,
    col_cfg: &'a MeshCollisionConfig,
    grip_set: &'a crate::grip_qa::GripConstraintSet,
}

impl FrameGeometry<'_> {
    fn eval(&self, f: usize, bufs: &mut GeoBuffers) -> FrameGeoOut {
        let (m, worlds, s, col_cfg, grip_set) =
            (self.m, self.worlds, self.s, self.col_cfg, self.grip_set);
        for (k, mesh) in m.meshes.iter().enumerate().take(self.actor_mesh_count) {
            mesh.skin_into(&worlds[f], &mut bufs.verts[k]);
        }
        let (floor_pen_cm, floor_worst, apparel_max_cm, apparel_worst) =
            measure_geometry_from_verts(
                m,
                &worlds[f],
                &bufs.verts[..self.actor_mesh_count],
                &s.collisions,
                &s.surfaces,
                s.unit_scale_to_cm,
                s.floor,
                s.up_axis,
                s.gate_mode,
            );
        let mut pen_hits = Vec::new();
        if let Some(asset) = self.col_asset {
            for (k, mesh) in m.meshes.iter().enumerate().take(self.actor_mesh_count) {
                if !bufs.bvh[k].is_empty() {
                    bufs.bvh[k].refit(&bufs.verts[k], &mesh.triangles);
                }
                if col_cfg.enabled {
                    for p in &mut bufs.part_bvh[k] {
                        p.refit(&bufs.verts[k], &mesh.triangles);
                    }
                }
            }
            if col_cfg.enabled {
                for (pi, pair) in asset.pairs.iter().enumerate() {
                    if pair.allowed_at(f) {
                        continue;
                    }
                    let hit = match pair.kind {
                        crate::mesh_bvh::PairKind::MeshPair { a, b, .. } => {
                            crate::mesh_bvh::measure_pair_penetration(
                                pair,
                                &asset.meshes[a],
                                &asset.meshes[b],
                                &bufs.verts[a],
                                &bufs.verts[b],
                                &bufs.bvh[a],
                                &bufs.bvh[b],
                                &m.meshes[a].triangles,
                                &m.meshes[b].triangles,
                                false,
                                col_cfg,
                                &mut bufs.stack,
                                &mut bufs.cand,
                            )
                        }
                        crate::mesh_bvh::PairKind::SelfPartPair { mesh, pa, pb } => {
                            crate::mesh_bvh::measure_pair_penetration(
                                pair,
                                &asset.meshes[mesh],
                                &asset.meshes[mesh],
                                &bufs.verts[mesh],
                                &bufs.verts[mesh],
                                &bufs.part_bvh[mesh][pa],
                                &bufs.part_bvh[mesh][pb],
                                &m.meshes[mesh].triangles,
                                &m.meshes[mesh].triangles,
                                true,
                                col_cfg,
                                &mut bufs.stack,
                                &mut bufs.cand,
                            )
                        }
                    };
                    if let Some(h) = hit {
                        pen_hits.push((pi, h));
                    }
                }
            }
        }
        let grip_row = if let Some(asset) = self.col_asset
            && !grip_set.specs.is_empty()
        {
            grip_set.evaluate_frame(m, f, &worlds[f], &bufs.verts, &bufs.bvh, asset)
        } else if !grip_set.specs.is_empty() {
            let empty_bvhs: Vec<FlatBvh> = Vec::new();
            let dummy_asset = MeshCollisionAsset {
                meshes: Vec::new(),
                pairs: Vec::new(),
            };
            grip_set.evaluate_frame(m, f, &worlds[f], &bufs.verts, &empty_bvhs, &dummy_asset)
        } else {
            Vec::new()
        };
        FrameGeoOut {
            floor_pen_cm,
            floor_worst,
            apparel_max_cm,
            apparel_worst,
            pen_hits,
            grip_row,
        }
    }

    fn all_frames(&self) -> Vec<FrameGeoOut> {
        let (m, n) = (self.m, self.s.n);
        let total_verts: usize = m.meshes.iter().map(|mesh| mesh.verts.len()).sum();
        if n <= 4 || (total_verts < 48 && self.col_asset.is_none()) {
            let mut bufs = GeoBuffers::new(m, self.actor_mesh_count, self.col_asset);
            return (0..n).map(|f| self.eval(f, &mut bufs)).collect();
        }
        let desired = crate::system::threads().min(n).max(1);
        let permits = crate::parallel::take_extra_permits(desired.saturating_sub(1));
        let workers_n = (permits.len() + 1).min(n);
        let next_f = std::sync::atomic::AtomicUsize::new(0);
        let mut slots: Vec<Option<FrameGeoOut>> = (0..n).map(|_| None).collect();
        let chunk_results: Vec<Vec<(usize, FrameGeoOut)>> = std::thread::scope(|scope| {
            let mut handles = Vec::with_capacity(workers_n);
            for wi in 0..workers_n {
                let next_f = &next_f;
                let ctx = crate::system::worker_context();
                handles.push(scope.spawn(move || {
                    ctx.run(|| {
                        let mut bufs = GeoBuffers::new(m, self.actor_mesh_count, self.col_asset);
                        let mut local = Vec::new();
                        loop {
                            if wi > 0 && crate::parallel::should_yield_worker(wi - 1) {
                                break;
                            }
                            let f = next_f.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            if f >= n {
                                break;
                            }
                            local.push((f, self.eval(f, &mut bufs)));
                        }
                        local
                    })
                }));
            }
            handles
                .into_iter()
                .map(|h| h.join().unwrap_or_default())
                .collect()
        });
        drop(permits);
        for chunk in chunk_results {
            for (f, res) in chunk {
                slots[f] = Some(res);
            }
        }
        slots
            .into_iter()
            .enumerate()
            .map(|(f, item)| {
                item.unwrap_or_else(|| {
                    self.eval(
                        f,
                        &mut GeoBuffers::new(m, self.actor_mesh_count, self.col_asset),
                    )
                })
            })
            .collect()
    }
}
