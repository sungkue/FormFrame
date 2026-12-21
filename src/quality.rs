use crate::{R, fail, json::*, math::*, model::*, take::Take, tracks::rate};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};
#[derive(Default, Clone)]
struct Peak {
    value: f64,
    frame: usize,
}
impl Peak {
    fn see(&mut self, v: f64, f: usize) {
        if v > self.value {
            self.value = v;
            self.frame = f
        }
    }
    fn report(&self) -> J {
        obj([("value", J::Num(self.value)), ("frame", num(self.frame))])
    }
}
fn angle(a: Q, b: Q) -> f64 {
    2. * a.dot(b).abs().clamp(0., 1.).acos().to_degrees()
}
fn joints(m: &Model) -> Vec<usize> {
    m.meshes
        .iter()
        .flat_map(|p| p.binds.iter().map(|v| v.0))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}
fn marker(m: &Model, j: &J, w: &crate::model::World) -> R<(usize, V)> {
    if let Ok(n) = j.s() {
        return Ok((m.id(n)?, V::default()));
    }
    let i = m.id(j["bone"].s()?)?;
    if let Ok(n) = j["mesh_tip"].s() {
        let mesh = m.id(n)?;
        let far = m
            .meshes
            .iter()
            .filter(|s| s.node == mesh)
            .flat_map(|s| s.skin(w))
            .max_by(|a, b| (*a - w[i].1).len().total_cmp(&(*b - w[i].1).len()))
            .ok_or("mesh_tip mesh not found")?;
        return Ok((i, w[i].inv_dir(far - w[i].1)));
    }
    Ok((i, j["offset"].numbers::<3>()?.into()))
}
fn mark(w: &crate::model::World, m: (usize, V)) -> V {
    w[m.0].pt(m.1)
}
fn local(m: &Model, w: &crate::model::World, i: usize) -> Q {
    m.parent[i].map_or(Q::default(), |p| w[p].decomp().q.inv()) * w[i].decomp().q
}
fn capsule(p: V, a: V, b: V, r: f64) -> f64 {
    let d = b - a;
    let u = ((p - a).dot(d) / d.dot(d).max(1e-12)).clamp(0., 1.);
    (r - (p - a - d * u).len()).max(0.)
}
pub type Capsules = Vec<(Vec<usize>, usize, usize, f64)>;
pub type Bodies = Vec<(Vec<usize>, Vec<usize>)>;
pub fn apparel(m: &Model, cfg: &J) -> R<(Capsules, Bodies)> {
    let mut collisions = vec![];
    let mut surfaces = vec![];
    for c in cfg["apparel"].list()? {
        let target = if let Ok(node) = c["mesh"].s() {
            let idx = m.id(node)?;
            m.meshes
                .iter()
                .enumerate()
                .filter(|(_, p)| p.node == idx)
                .map(|(k, _)| k)
                .collect::<Vec<_>>()
        } else {
            vec![c["primitive"].u()?]
        };
        if target.is_empty() || target.iter().any(|k| *k >= m.meshes.len()) {
            return fail("apparel primitive missing");
        }
        if let Ok(name) = c["body_mesh"].s() {
            let node = m.id(name)?;
            let ids = m
                .meshes
                .iter()
                .enumerate()
                .filter_map(|(i, p)| (p.node == node).then_some(i))
                .collect::<Vec<_>>();
            if ids.iter().any(|i| target.contains(i)) {
                return fail("body and apparel must be distinct surfaces");
            }
            crate::surface::closed(m, &ids)?;
            surfaces.push((target, ids))
        } else {
            let a = m.id(c["body_from"].s()?)?;
            let b = m.id(c["body_to"].s()?)?;
            let r = c["radius"].f()?;
            if r <= 0. {
                return fail("body radius must be positive");
            }
            collisions.push((target, a, b, r))
        }
    }
    Ok((collisions, surfaces))
}
pub(crate) struct Fidelity {
    pub source_rate: f64,
    pub units: Option<f64>,
    pub tracks: crate::tracks::Tracks,
    pub views: Vec<(crate::math::Projection, crate::tracks::Tracks, f64)>,
    links: Vec<(usize, usize, String, String)>,
    pub joints: BTreeSet<(usize, String)>,
    pub frames: Vec<f64>,
}
pub(crate) fn reference_frames(
    j: &J,
    n: usize,
    source_rate: f64,
    fps: f64,
    reference_len: usize,
) -> R<Vec<f64>> {
    let frames =
        if j["op"].s().ok() == Some("trails") && (j["keys"] != J::Null || j["retime"] != J::Null) {
            if j["source_frames"] != J::Null || (j["keys"] != J::Null && j["retime"] != J::Null) {
                return fail("choose one source time mapping");
            }
            crate::video::anchor_map(j, reference_len, |a, b, t| a as f64 + (b - a) as f64 * t)?
        } else if j["source_frames"] == J::Null {
            (0..n).map(|i| i as f64 * source_rate / fps).collect()
        } else {
            j["source_frames"]
                .items()?
                .iter()
                .map(J::f)
                .collect::<R<Vec<_>>>()?
        };
    if frames.len() != n || frames.iter().any(|&f| f < 0.) {
        return fail("source_frames must cover each clip frame");
    }
    Ok(frames)
}
impl Fidelity {
    pub fn read(m: &Model, j: &J, n: usize, fps: f64) -> R<Option<Self>> {
        use crate::{
            stages::{named_views, panel, points, projection},
            tracks::{Tracks, axes, point},
        };
        let trails = j["op"].s().ok() == Some("trails");
        let has_views = j["views2d"] != J::Null && (!trails || j["cameras"] != J::Null);
        if has_views && j["cameras"] == J::Null
            || !has_views && j["cameras"] != J::Null && (trails || j["video"] == J::Null)
        {
            return fail("score needs views2d and cameras together");
        }
        if !has_views && j["tracks"] == J::Null {
            return Ok(None);
        }
        let meta = crate::input_doc(j, "tracks")?;
        let mut tracks = Tracks::new();
        if meta != J::Null {
            for (k, v) in meta["joints"].obj()? {
                tracks.insert(k.clone(), v.items()?.iter().map(point).collect::<R<_>>()?);
            }
        }
        let mut views = vec![];
        let mut units = meta["meters_per_unit"].f().ok();
        let mut source_rate = meta["fps"].f().ok();
        if has_views {
            let cams = crate::input_doc(j, "cameras")?;
            units = units.or(cams["meters_per_unit"].f().ok());
            let single_npz = j["views2d"].s().ok().is_some_and(|s| {
                Path::new(s)
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("npz"))
            });
            let mut sources = if single_npz {
                j["views2d"].clone()
            } else {
                named_views(j, "views2d")?
            };
            if single_npz || sources["joints"].obj().is_ok() {
                let [single] = cams["panels"].items()? else {
                    return fail(
                        "name the panel in a views2d map when cameras contains multiple panels",
                    );
                };
                sources = obj([(single["name"].s()?, sources)]);
            }
            let J::Obj(entries) = sources else {
                return fail("views2d must name camera panels");
            };
            for (name, source) in entries {
                let data = if let Ok(path) = source.s() {
                    crate::landmarks::read(Path::new(path), j)?
                } else {
                    source
                };
                let mut t = Tracks::new();
                for (k, line) in data["joints"].obj()? {
                    t.insert(
                        k.clone(),
                        line.items()?
                            .iter()
                            .map(|v| {
                                Ok(points(v)?.map_or(V(f64::NAN, 0., 0.), |(x, y, c)| {
                                    V(x, y, c.clamp(0., 1.))
                                }))
                            })
                            .collect::<R<_>>()?,
                    );
                }
                if let Ok(rate) = data["fps"].f() {
                    if source_rate.is_some_and(|v| (v - rate).abs() > 1e-4) {
                        return fail("reference frame rates disagree");
                    }
                    source_rate = Some(rate);
                }
                let panel = panel(&cams, &name)?;
                let h = cams["H"].f()?;
                views.push((
                    projection(panel, h)?,
                    t,
                    panel["w"].opt_f(h)?.max(h).max(1.),
                ));
            }
            if views.is_empty() {
                return fail("empty views2d");
            }
        }
        let anatomy = if tracks.is_empty() {
            &views.first().ok_or("empty reference tracks")?.1
        } else {
            &tracks
        };
        let mapping = if j["mapping"] == J::Null {
            crate::rig::infer(m, anatomy, &meta["space"])?.0
        } else {
            crate::input_doc(j, "mapping")?
        };
        let reference_len = anatomy.values().map(Vec::len).min().unwrap_or(0);
        if meta["space"].s().ok() != Some("gltf_y_up") {
            for p in tracks.values_mut().flatten() {
                *p = axes(&mapping, *p)?
            }
        }
        let source_rate = rate(&J::Num(source_rate.unwrap_or(fps)), fps)?;
        let frames = reference_frames(j, n, source_rate, fps, reference_len)?;
        let last = frames.iter().copied().fold(0., f64::max);
        for line in tracks
            .values()
            .chain(views.iter().flat_map(|v| v.1.values()))
        {
            if line.is_empty() || last > (line.len() - 1) as f64 + 1e-6 {
                return fail("score source frame outside reference");
            }
        }
        let mut links = vec![];
        let mut joints = BTreeSet::new();
        for b in mapping["bones"].items()? {
            let (a, z) = (b["from"].s()?, b["to"].s()?);
            if b["optional"] == J::Bool(true)
                && !tracks.is_empty()
                && [a, z]
                    .iter()
                    .flat_map(|k| k.split('+'))
                    .any(|k| !tracks.contains_key(k))
            {
                continue;
            }
            let (i, k) = (m.id(b["bone"].s()?)?, m.id(b["tip"].s()?)?);
            links.push((i, k, a.into(), z.into()));
            joints.insert((i, a.into()));
            joints.insert((k, z.into()));
        }
        Ok(Some(Self {
            units,
            source_rate,
            tracks,
            views,
            links,
            joints,
            frames,
        }))
    }
    pub fn measure(
        &self,
        f: usize,
        w: &World,
        see: impl FnMut(&'static str, &str, usize, usize, f64),
    ) -> R<()> {
        self.errors(f, w, false, see)
    }
    pub fn has_views2d(&self) -> bool {
        !self.views.is_empty()
    }
    pub fn soft_anchor_loss(
        &self,
        f: usize,
        w: &World,
        occluded: Option<&[bool]>,
        min_conf: f64,
    ) -> R<f64> {
        use crate::tracks::track;
        let t = self.frames[f];
        let mut sum = 0.;
        let mut weight_sum = 0.;
        if !self.tracks.is_empty() {
            for (a, b, from, to) in &self.links {
                let v = track(&self.tracks, to, t)? - track(&self.tracks, from, t)?;
                let d = w[*b].1 - w[*a].1;
                if v.len() > 1e-9 && d.len() > 1e-9 {
                    let radians = v.unit().dot(d.unit()).clamp(-1., 1.).acos();
                    sum += radians;
                    weight_sum += 1.;
                }
            }
        }
        for (p, view, dimension) in &self.views {
            for (i, key) in &self.joints {
                if key.split('+').any(|k| !view.contains_key(k)) {
                    continue;
                }
                let v = track(view, key, t)?;
                let conf = v.2;
                if !v.0.is_finite() || !v.1.is_finite() || conf < min_conf {
                    continue;
                }
                if let Some((x, y, _)) = crate::math::projected(p, w[*i].1) {
                    let err = (v.0 - x).hypot(v.1 - y) / dimension;
                    let robust = if err <= 0.15 {
                        err
                    } else {
                        0.15 + 0.35 * (err - 0.15)
                    };
                    let occ = if occluded.is_some_and(|o| o.get(*i).copied() == Some(true)) {
                        2.0
                    } else {
                        1.0
                    };
                    let wt = conf.clamp(0.05, 1.0) * occ;
                    sum += wt * robust;
                    weight_sum += wt;
                }
            }
        }
        Ok(if weight_sum > 0. {
            sum / weight_sum
        } else {
            0.
        })
    }
    pub fn triangulated_target(
        &self,
        f: usize,
        bone: usize,
        current: V,
        min_conf: f64,
    ) -> R<Option<V>> {
        if self.views.is_empty() {
            return Ok(None);
        }
        let key = self
            .joints
            .iter()
            .filter(|(i, _)| *i == bone)
            .min_by_key(|(_, k)| (k.contains('+'), k.len()))
            .map(|(_, k)| k.as_str());
        let Some(key) = key else {
            return Ok(None);
        };
        let t = self.frames[f];
        let mut obs = Vec::new();
        for (p, view, _) in &self.views {
            if key.split('+').any(|k| !view.contains_key(k)) {
                continue;
            }
            let v = crate::tracks::track(view, key, t)?;
            if v.0.is_finite() && v.1.is_finite() && v.2 >= min_conf {
                obs.push((*p, Some((v.0, v.1, v.2.clamp(0.05, 1.0)))));
            }
        }
        if obs.len() >= 2
            && let Some((pt, _)) = crate::multiview::solve(&obs)
        {
            return Ok(Some(pt));
        }
        if let Some((p, Some((u, v, _)))) = obs.first().copied()
            && let Some((cx, cy, w_proj)) = crate::math::projected(&p, current)
        {
            let r0 = V(
                p[0][0] - u * p[2][0],
                p[0][1] - u * p[2][1],
                p[0][2] - u * p[2][2],
            );
            let r1 = V(
                p[1][0] - v * p[2][0],
                p[1][1] - v * p[2][1],
                p[1][2] - v * p[2][2],
            );
            let n = V(p[0][0], p[0][1], p[0][2])
                .cross(V(p[1][0], p[1][1], p[1][2]))
                .unit();
            let cols = [V(r0.0, r1.0, n.0), V(r0.1, r1.1, n.1), V(r0.2, r1.2, n.2)];
            let det = cols[0].dot(cols[1].cross(cols[2]));
            if det.abs() > 1e-12 {
                let rhs = V((u - cx) * w_proj, (v - cy) * w_proj, 0.);
                let delta = M(cols, V::default()).inv_dir(rhs);
                if delta.len().is_finite() && delta.len() < 2.5 {
                    return Ok(Some(current + delta));
                }
            }
        }
        Ok(None)
    }
    pub fn anchor_report(&self, worlds: &[World], min_conf: f64) -> R<J> {
        let mut active_joints = BTreeSet::new();
        let mut sum_w_err = 0.;
        let mut sum_w = 0.;
        let mut peak_px = 0.0f64;
        for (f, w) in worlds.iter().enumerate() {
            let t = self.frames[f];
            for (p, view, _) in &self.views {
                for (i, key) in &self.joints {
                    if key.split('+').any(|k| !view.contains_key(k)) {
                        continue;
                    }
                    let v = crate::tracks::track(view, key, t)?;
                    if !v.0.is_finite() || !v.1.is_finite() || v.2 < min_conf {
                        continue;
                    }
                    if let Some((x, y, _)) = crate::math::projected(p, w[*i].1) {
                        let px = (v.0 - x).hypot(v.1 - y);
                        let wt = v.2.clamp(0.05, 1.0);
                        active_joints.insert(*i);
                        sum_w_err += wt * px;
                        sum_w += wt;
                        peak_px = peak_px.max(px);
                    }
                }
            }
        }
        Ok(obj([
            ("views_used", num(self.views.len())),
            ("active_joints", num(active_joints.len())),
            ("min_confidence", J::Num(min_conf)),
            (
                "mean_weighted_reproj_px",
                J::Num(if sum_w > 0. { sum_w_err / sum_w } else { 0. }),
            ),
            ("peak_weighted_reproj_px", J::Num(peak_px)),
        ]))
    }
    fn errors(
        &self,
        f: usize,
        w: &World,
        normalized: bool,
        mut see: impl FnMut(&'static str, &str, usize, usize, f64),
    ) -> R<()> {
        use crate::tracks::track;
        let t = self.frames[f];
        if !self.tracks.is_empty() {
            for (a, b, from, to) in &self.links {
                let v = track(&self.tracks, to, t)? - track(&self.tracks, from, t)?;
                let d = w[*b].1 - w[*a].1;
                if v.len() > 1e-9 && d.len() > 1e-9 {
                    let radians = v.unit().dot(d.unit()).clamp(-1., 1.).acos();
                    see(
                        "bone_dir_error_deg",
                        from,
                        *a,
                        *b,
                        if normalized {
                            radians
                        } else {
                            radians.to_degrees()
                        },
                    )
                }
            }
        }
        for (p, view, dimension) in &self.views {
            for (i, key) in &self.joints {
                if key.split('+').any(|k| !view.contains_key(k)) {
                    continue;
                }
                let v = track(view, key, t)?;
                if let Some((x, y, _)) = crate::math::projected(p, w[*i].1) {
                    let pixels = (v.0 - x).hypot(v.1 - y);
                    see(
                        "reproj_error_px",
                        key,
                        *i,
                        *i,
                        if normalized {
                            pixels / dimension
                        } else {
                            pixels
                        },
                    )
                }
            }
        }
        Ok(())
    }
}
#[derive(Default)]
struct GateAccum {
    issues: BTreeMap<(String, String), crate::gate::GateIssue>,
}

impl GateAccum {
    #[allow(clippy::too_many_arguments)]
    fn record(
        &mut self,
        metric: &str,
        target: &str,
        is_pair: bool,
        warn_thresh: f64,
        val: f64,
        frame: usize,
        focus_pos: Option<[f64; 3]>,
    ) {
        if !val.is_finite() || val <= warn_thresh {
            return;
        }
        let sev = if warn_thresh > 0.0 {
            val / warn_thresh
        } else {
            val
        };
        let key = (metric.to_string(), target.to_string());
        let entry = self.issues.entry(key).or_insert_with(|| {
            if is_pair {
                crate::gate::GateIssue::pair(metric, target, sev, val, frame, Vec::new(), focus_pos)
            } else {
                crate::gate::GateIssue::target(
                    metric,
                    target,
                    sev,
                    val,
                    frame,
                    Vec::new(),
                    focus_pos,
                )
            }
        });
        if entry.frames.last().copied() != Some(frame) {
            entry.frames.push(frame);
        }
        if val > entry.max_val {
            entry.max_val = val;
            entry.peak_frame = frame;
            entry.severity = sev;
            if focus_pos.is_some() {
                entry.focus_pos = focus_pos;
            }
        }
    }
}

const THRESHOLDS: &[u8] = include_bytes!("../profiles/thresholds.json");

/// The bundled table with each key of the request's `thresholds` replacing that key; a null entry
/// leaves the metric unrated.
fn load_thresholds(j: &J) -> R<J> {
    let mut table = parse(THRESHOLDS)?;
    if j["thresholds"] != J::Null {
        let request = crate::input_doc(j, "thresholds")?;
        for (k, v) in request.obj()? {
            table[k.as_str()] = v.clone();
        }
    }
    Ok(table)
}

/// The `warn` bound of a `score` metric in the job's merged table, None when unrated. A solver op
/// judges its own result by it, so what it reports as reached is what a later `score` passes.
pub(crate) fn warn_bound_in(j: &J, metric: &str) -> R<Option<f64>> {
    let table = load_thresholds(j)?;
    let rule = &table[metric];
    if *rule == J::Null {
        Ok(None)
    } else {
        rule["warn"].f().map(Some)
    }
}

/// A metric's rule in the bundled thresholds profile (`profiles/thresholds.json`): `{warn, fail,
/// direction}` or a bare number; null when the profile has no entry.
pub(crate) fn bundled_rule(metric: &str) -> J {
    load_thresholds(&J::Null).map_or(J::Null, |t| t[metric].clone())
}

/// The bundled `warn` bound of a `score` metric.
pub(crate) fn warn_bound(metric: &str) -> R<f64> {
    match warn_bound_in(&J::Null, metric)? {
        Some(v) => Ok(v),
        None => fail(&format!("no bundled {metric} bound")),
    }
}

/// The worse of two verdicts; a status other than warn or fail (unmeasured, unrated,
/// not_applicable) is no verdict.
fn worse(a: &'static str, b: &str) -> &'static str {
    let rank = |s: &str| match s {
        "fail" => 2,
        "warn" => 1,
        _ => 0,
    };
    match rank(a).max(rank(b)) {
        2 => "fail",
        1 => "warn",
        _ => "pass",
    }
}

mod analyzers;
mod diagnostics;
mod exemptions;
mod score_input;
mod score_report;
mod score_scan;

pub(crate) use exemptions::QaExemptions;

pub fn score(m: &Model, j: &J) -> R<J> {
    score_impl(m, j, &load_model, false)
}

fn load_model(p: &Path) -> R<std::sync::Arc<Model>> {
    Ok(std::sync::Arc::new(Model::load(p)?))
}

pub(crate) fn reach_gate(m: &Model, j: &J) -> R<J> {
    score_impl(m, j, &load_model, true)
}

pub fn score_with_loader(
    m: &Model,
    j: &J,
    load: &dyn Fn(&Path) -> R<std::sync::Arc<Model>>,
) -> R<J> {
    score_impl(m, j, load, false)
}

fn score_impl(
    m: &Model,
    j: &J,
    load: &dyn Fn(&Path) -> R<std::sync::Arc<Model>>,
    reach_only: bool,
) -> R<J> {
    if let Some(reg) = crate::ext::current() {
        for hook in reg.physics_hooks() {
            hook.validate_score(j)?;
        }
    }
    let s = score_input::Setup::read(m, j)?;
    let mut gate_acc = GateAccum::default();
    let mut metrics = score_scan::Metrics::default();
    let (scan, dyn_out) =
        analyzers::analyze_pose_and_arc_kinematics(m, j, &s, &mut gate_acc, &mut metrics)?;
    let geo = analyzers::analyze_bvh_and_apparel_penetration(
        m,
        j,
        &s,
        &scan.worlds,
        load,
        &mut gate_acc,
        &mut metrics,
    )?;
    let score_scan::PoseScan {
        worlds,
        feet,
        limits,
        length_fixes,
        event_speed,
        event_peak,
        fidelity,
        silhouette,
    } = scan;
    let diag = diagnostics::evaluate(m, j, &s, &worlds, load)?;

    let worst_limit = limits.worst;
    let mut detail = score_report::contact_detail(&s, &feet, limits);
    detail["frame_jumps"] = diag.frame_jumps;
    let peak_bones = analyzers::analyze_reference_and_silhouette_iou(
        &s,
        &event_speed,
        &event_peak,
        fidelity,
        silhouette,
        &mut detail,
        &mut metrics,
    )?;
    let (mut status, results, mut patches) = rate_metrics(
        j,
        &s,
        &metrics.peaks,
        &peak_bones,
        worst_limit,
        length_fixes,
    )?;
    score_report::silhouette_patches(j, &detail, &mut patches)?;

    // One issue list for crops and the gate report; an issue is kept only while its metric rates
    // warn or fail, so both output modes carry the same verdict.
    let mut gate_issues: Vec<crate::gate::GateIssue> = gate_acc.issues.into_values().collect();
    score_report::contact_issues(
        &geo.mesh_pen_aggs,
        &geo.grip_summaries,
        &geo.grip_specs,
        s.exemptions.allow_penetration,
        &mut gate_issues,
    );
    score_report::motion_issues(
        m,
        &s,
        &worlds,
        &dyn_out.kinetics,
        &results,
        &metrics,
        &mut gate_issues,
    );
    // crops are drawn for every detected issue, rated or not, as they were before issues were rated
    let rendered_crops =
        score_report::render_anomaly_crops(m, j, &s, &worlds, &mut gate_issues, load)?;
    gate_issues.retain_mut(|i| score_report::rate_issue(&results, &s.thresholds, i));
    if diag.failed {
        status = worse(status, "fail");
    }
    gate_issues.extend(diag.gate_issues);
    if reach_only {
        // Filter before sorting or truncation. Other clip metrics must not hide or escalate a contact.
        let metrics = [
            "grip_failed_frames",
            "bone_length_change_pct",
            "mesh_penetration_cm",
        ];
        gate_issues
            .retain(|i| i.metric.starts_with("grip_") || metrics.contains(&i.metric.as_str()));
        let status = metrics.into_iter().fold("pass", |level, k| {
            worse(level, results[k]["status"].s().unwrap_or(""))
        });
        return Ok(crate::gate::build_gate_report(
            status,
            [0, s.n.saturating_sub(1)],
            gate_issues,
            crate::gate::max_issues(j),
        ));
    }
    let framing = if score_report::wants_framing_qa(j) {
        let f = score_report::framing_qa(m, j, s.fps, s.n)?;
        // framing-qa says ok (advisory) or PASS (gate) when clean; only warn and fail, in any case,
        // are verdicts
        status = worse(status, &f["status"].s().unwrap_or("").to_ascii_lowercase());
        Some(f)
    } else {
        None
    };
    let mut events = Vec::new();
    let mut hook_issues = Vec::new();
    if let Some(reg) = crate::ext::current() {
        for hook in reg.gate_hooks() {
            for ev in hook.evaluate(m, j, s.fps, s.n)? {
                events.extend(ev.summary);
                if let Some(issue) = ev.issue {
                    let level = match issue.metric.as_str() {
                        "fsi_instability" | "cosmos_error" | "crowd_error" => "fail",
                        _ => "warn",
                    };
                    status = worse(status, level);
                    hook_issues.push(issue);
                }
            }
        }
    }
    if s.gate_mode {
        if let Some(f) = &framing {
            score_report::framing_issues(f, &mut gate_issues);
        }
        gate_issues.extend(hook_issues);
        let mut active_metrics: Vec<String> = results
            .obj()
            .into_iter()
            .flat_map(|map| map.iter())
            .filter(|(_, v)| matches!(v["status"].s(), Ok("warn" | "fail")))
            .map(|(k, _)| k.clone())
            .collect();
        active_metrics.extend(gate_issues.iter().map(|i| i.metric.clone()));
        let mut report = crate::gate::build_gate_report(
            status,
            [0, s.n.saturating_sub(1)],
            gate_issues,
            crate::gate::max_issues(j),
        );
        if let Some(f) = &framing {
            let omitted = f["omitted_count"].opt_u(0)?;
            if omitted > 0 {
                report["omitted_count"] = num(report["omitted_count"].opt_u(0)? + omitted);
            }
        }
        if j["jump_checks"] != J::Null
            || diag.support_checks.is_some()
            || diag.cloth_checks.is_some()
        {
            report["provenance"] = diag.provenance;
        }
        if let Some(sc) = diag.support_checks {
            report["support_checks"] = arr(sc);
        }
        if !diag.support_handoffs.is_empty() {
            report["support_handoffs"] = arr(diag.support_handoffs);
        }
        if let Some(cc) = diag.cloth_checks {
            report["cloth_checks"] = arr(cc);
        }
        if let Some(aff) = pack_quality_affordances(&active_metrics) {
            let aff_len = format!(r#","affordances":{}"#, aff.dump()).len();
            if report.dump().len() + aff_len + 360 <= 1_800 {
                report["affordances"] = aff;
            }
        }
        return Ok(report);
    }
    let mut out = score_report::advisory_report(
        j,
        &s,
        score_report::Advisory {
            status,
            patches,
            // measured metrics the merged table has an entry for (null included): a detection with
            // no entry (unrated unless named) is not counted, as before it was measured
            measured_metrics: {
                let table = s.thresholds.obj()?;
                metrics
                    .peaks
                    .keys()
                    .filter(|k| table.contains_key(**k))
                    .count()
            },
            results,
            detail,
            dyn_out,
            col_enabled: geo.col_cfg.enabled,
            mesh_pen_aggs: geo.mesh_pen_aggs,
            grip_summaries: geo.grip_summaries,
            grip_specs: geo.grip_specs,
        },
    )?;
    if let Some(f) = framing {
        out["framing_qa"] = f;
    }
    if !hook_issues.is_empty() {
        out["extension_issues"] = arr(hook_issues.iter().map(score_report::issue_json));
    }
    if !events.is_empty() {
        out["physics_events"] = arr(events);
    }
    if !rendered_crops.is_empty() {
        out["anomaly_crops"] = arr(rendered_crops);
    }
    out["provenance"] = diag.provenance;
    if let Some(sc) = diag.support_checks {
        out["support_checks"] = arr(sc);
    }
    if !diag.support_handoffs.is_empty() {
        out["support_handoffs"] = arr(diag.support_handoffs);
    }
    if let Some(cc) = diag.cloth_checks {
        out["cloth_checks"] = arr(cc);
    }
    let mut active_metrics: Vec<String> = out["metrics"]
        .obj()
        .into_iter()
        .flat_map(|map| map.iter())
        .filter(|(_, v)| matches!(v["status"].s(), Ok("warn" | "fail")))
        .map(|(k, _)| k.clone())
        .collect();
    active_metrics.extend(gate_issues.iter().map(|i| i.metric.clone()));
    if out["framing_qa"] != J::Null {
        let fq = &out["framing_qa"];
        if fq["out_of_frame_spans"].list().is_ok_and(|a| !a.is_empty()) {
            active_metrics.push("out_of_frame_pct".to_owned());
        }
        if fq["mesh_penetration_spans"]
            .list()
            .is_ok_and(|a| !a.is_empty())
        {
            active_metrics.push("camera_penetration_cm".to_owned());
        }
        if fq["line_of_action_violations"]
            .list()
            .is_ok_and(|a| !a.is_empty())
        {
            active_metrics.push("line_of_action_180".to_owned());
        }
    }
    if let Some(aff) = pack_quality_affordances(&active_metrics) {
        out["affordances"] = aff;
    }
    Ok(out)
}

fn pack_quality_affordances(metrics: &[String]) -> Option<J> {
    let mut cands = Vec::new();
    for m in metrics {
        match m.as_str() {
            "popping" | "jitter_m_s2" => {
                cands.push("clip-edit.smooth_spans");
                cands.push("shot:@time_warp_hitstop");
            }
            "foot_slide_cm" | "floor_penetration_cm" | "floating" | "com_drift" => {
                cands.push("contact-detect");
                cands.push("clip-edit.deltas");
            }
            "apparel_penetration_cm" | "mesh_penetration_cm" => {
                cands.push("shot.cloth_sway");
                cands.push("assemble.weight_transfer");
            }
            "joint_limit_excess_deg" | "bone_length_change_pct" => {
                cands.push("retarget.clamp_limits");
                cands.push("clip-edit:@keyposes_ik");
            }
            "out_of_frame_pct"
            | "camera_penetration_cm"
            | "camera_clearance_cm"
            | "line_of_action_180" => {
                cands.push("shot:@camera_rig");
            }
            s if s.starts_with("grip_") => {
                cands.push("clip-edit.reach_ik");
            }
            _ => {}
        }
    }
    crate::spec::capability::pack_affordances(&cands)
}
pub fn diff(m: &Model, j: &J) -> R<J> {
    let cs = j["clips"].items()?;
    if cs.len() < 2 {
        return fail("diff needs a reference and at least one comparison clip");
    }
    let path = Path::new(j["model"].s()?);
    if cs.len() == 2 {
        let takes = Take::many(m, cs, path)?;
        return diff_pair(m, j, &takes[0], &takes[1]);
    }
    // Only the reference and the current candidate need to stay resident.
    let reference = Take::many(m, &cs[..1], path)?;
    let mut comparisons = vec![];
    let mut remaining = crate::server::MAX_IPC_BYTES.saturating_sub(cs[0].dump().len());
    for candidate in &cs[1..] {
        crate::system::check_canceled()?;
        let take = Take::many(m, std::slice::from_ref(candidate), path)?;
        let mut row = diff_pair(m, j, &reference[0], &take[0])?;
        row["candidate"] = candidate.clone();
        remaining = remaining
            .checked_sub(row.dump().len() + 1)
            .ok_or("diff result exceeds IPC capacity; split the comparison clips")?;
        comparisons.push(row)
    }
    Ok(obj([
        ("reference", cs[0].clone()),
        ("comparisons", arr(comparisons)),
    ]))
}
fn diff_pair(m: &Model, j: &J, a: &Take, b: &Take) -> R<J> {
    let fps = rate(&j["fps"], 30.)?;
    let end = (a.clip.duration.max(b.clip.duration) * fps).round() as usize;
    let ids = joints(m);
    let rest = m.world(&m.rest);
    let marks = j["markers"]
        .list()?
        .iter()
        .map(|k| marker(m, k, &rest))
        .collect::<R<Vec<_>>>()?;
    let gate_mode = crate::gate::is_gate(j);
    // the gate keeps, per bone and marker, the frames past warn; within the old
    // validate::MAX_FRAMES cap that always fit
    if gate_mode && end > crate::validate::MAX_FRAMES {
        crate::dynamics::check_track_size(
            "diff gate (frames past warn per bone and marker)",
            end as f64 + 1.,
            (ids.len() + marks.len()) * std::mem::size_of::<usize>(),
            "lower fps",
        )?;
    }
    let mut bones = vec![(0., Peak::default()); ids.len()];
    let mut paths = vec![(0., Peak::default()); marks.len()];
    let mut highest = [Peak::default(), Peak::default()];
    let mut prev = [None, None];
    let unit = j["meters_per_unit"].opt_f(1.)?;
    // [warn, fail] per gate metric; a null entry never flags
    let bounds = if gate_mode {
        let t = load_thresholds(j)?;
        let pair = |k: &str| -> R<[f64; 2]> {
            Ok([
                t[k]["warn"].opt_f(f64::INFINITY)?,
                t[k]["fail"].opt_f(f64::INFINITY)?,
            ])
        };
        [pair("pose_diff_deg")?, pair("marker_diff_cm")?]
    } else {
        [[f64::INFINITY; 2]; 2]
    };
    let [[bone_warn, bone_fail], [mark_warn, mark_fail]] = bounds;
    let severity = |v: f64, warn: f64| if warn > 0. { v / warn } else { v };
    let mut gate_bones: Vec<_> = ids
        .iter()
        .map(|&id| (id, Vec::new(), Peak::default(), [0.0; 3]))
        .collect();
    let mut gate_marks: Vec<_> = marks
        .iter()
        .map(|&mk| (mk, Vec::new(), Peak::default(), [0.0; 3]))
        .collect();
    for i in 0..=end {
        let t = i as f64 / fps;
        let x = a.world(m, t);
        let y = b.world(m, t);
        for (k, &id) in ids.iter().enumerate() {
            let angle = angle(local(m, &x, id), local(m, &y, id));
            bones[k].0 += angle;
            bones[k].1.see(angle, i);
            if gate_mode && angle > bone_warn {
                gate_bones[k].1.push(i);
                if angle > gate_bones[k].2.value {
                    gate_bones[k].2 = Peak {
                        value: angle,
                        frame: i,
                    };
                    gate_bones[k].3 = x[id].1.a();
                }
            }
        }
        for (k, &mk) in marks.iter().enumerate() {
            let d = (mark(&x, mk) - mark(&y, mk)).len() * 100. * unit;
            paths[k].0 += d * d;
            paths[k].1.see(d, i);
            if gate_mode && d > mark_warn {
                gate_marks[k].1.push(i);
                if d > gate_marks[k].2.value {
                    gate_marks[k].2 = Peak { value: d, frame: i };
                    gate_marks[k].3 = mark(&x, mk).a();
                }
            }
        }
        if let Some(&mk) = marks.first() {
            for (k, w) in [&x, &y].into_iter().enumerate() {
                let p = mark(w, mk);
                if let Some(last) = prev[k] {
                    highest[k].see((p - last).len() * fps, i)
                }
                prev[k] = Some(p)
            }
        }
        crate::tick()?
    }
    if gate_mode {
        let mut issues = Vec::new();
        let mut status = "pass";
        for (id, frames, pk, pos) in gate_bones {
            if !frames.is_empty() {
                let (level, bound) = if pk.value > bone_fail {
                    ("fail", bone_fail)
                } else {
                    ("warn", bone_warn)
                };
                status = worse(status, level);
                issues.push(
                    crate::gate::GateIssue::target(
                        "pose_diff_deg",
                        &m.names[id],
                        severity(pk.value, bone_warn),
                        pk.value,
                        pk.frame,
                        frames,
                        Some(pos),
                    )
                    .with_threshold(bound),
                );
            }
        }
        for (mk, frames, pk, pos) in gate_marks {
            if !frames.is_empty() {
                let (level, bound) = if pk.value > mark_fail {
                    ("fail", mark_fail)
                } else {
                    ("warn", mark_warn)
                };
                status = worse(status, level);
                issues.push(
                    crate::gate::GateIssue::target(
                        "marker_diff_cm",
                        &m.names[mk.0],
                        severity(pk.value, mark_warn),
                        pk.value,
                        pk.frame,
                        frames,
                        Some(pos),
                    )
                    .with_threshold(bound),
                );
            }
        }
        return Ok(crate::gate::build_gate_report(
            status,
            [0, end],
            issues,
            crate::gate::max_issues(j),
        ));
    }
    Ok(obj([
        (
            "duration_delta_s",
            J::Num(b.clip.duration - a.clip.duration),
        ),
        (
            "peak_speed_frame_delta",
            if highest.iter().all(|x| x.value > 0.) {
                J::Num(highest[1].frame as f64 - highest[0].frame as f64)
            } else {
                J::Null
            },
        ),
        (
            "bones",
            arr(ids.iter().zip(bones).map(|(&i, (sum, pk))| {
                obj([
                    ("id", num(i)),
                    ("name", st(&m.names[i])),
                    ("mean_deg", J::Num(sum / (end + 1) as f64)),
                    ("peak_deg", pk.report()),
                ])
            })),
        ),
        (
            "markers",
            arr(j["markers"]
                .list()?
                .iter()
                .zip(paths)
                .map(|(mk, (sum, p))| {
                    obj([
                        ("marker", mk.clone()),
                        ("rms_cm", J::Num((sum / (end + 1) as f64).sqrt())),
                        ("peak_cm", p.report()),
                    ])
                })),
        ),
    ]))
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn measure_geometry_from_verts(
    m: &Model,
    w: &World,
    geometry: &[Vec<V>],
    collisions: &Capsules,
    surfaces: &Bodies,
    unit_scale_to_cm: f64,
    floor: f64,
    up_axis: V,
    collect_worst: bool,
) -> (
    f64,
    Option<(f64, [f64; 3], usize)>,
    Option<f64>,
    Vec<(usize, f64, [f64; 3])>,
) {
    let mut floor_pen_cm = 0.0f64;
    let mut worst_floor: Option<(f64, [f64; 3], usize)> = None;
    let mut apparel_max: Option<f64> = None;
    let mut worst_apparel: BTreeMap<usize, (f64, [f64; 3])> = BTreeMap::new();
    for (k, verts) in geometry.iter().enumerate() {
        for v in verts {
            let fpen = (floor - v.dot(up_axis)).max(0.0) * unit_scale_to_cm;
            if fpen > floor_pen_cm {
                floor_pen_cm = fpen;
            }
            if collect_worst && fpen > 0.0 && worst_floor.is_none_or(|(best, _, _)| fpen > best) {
                worst_floor = Some((fpen, v.a(), k));
            }
        }
        for (targets, a, b, r) in collisions {
            if targets.contains(&k) {
                for &v in verts {
                    let apen = capsule(v, w[*a].1, w[*b].1, *r) * unit_scale_to_cm;
                    apparel_max = Some(apparel_max.map_or(apen, |m| m.max(apen)));
                    if collect_worst
                        && apen > 0.0
                        && worst_apparel.get(&k).is_none_or(|(best, _)| apen > *best)
                    {
                        worst_apparel.insert(k, (apen, v.a()));
                    }
                }
            }
        }
    }
    for (target, body) in surfaces {
        let mut triangles = vec![];
        for &id in body {
            triangles.extend(
                m.meshes[id]
                    .triangles
                    .iter()
                    .map(|indices| indices.map(|i| geometry[id][i])),
            )
        }
        let bvh = crate::surface::Surface::build(triangles);
        for &id in target {
            for &v in &geometry[id] {
                let apen = bvh.penetration(v) * unit_scale_to_cm;
                apparel_max = Some(apparel_max.map_or(apen, |m| m.max(apen)));
                if collect_worst
                    && apen > 0.0
                    && worst_apparel.get(&id).is_none_or(|(best, _)| apen > *best)
                {
                    worst_apparel.insert(id, (apen, v.a()));
                }
            }
        }
    }
    let app_vec = worst_apparel
        .into_iter()
        .map(|(k, (v, p))| (k, v, p))
        .collect();
    (floor_pen_cm, worst_floor, apparel_max, app_vec)
}

#[allow(clippy::too_many_arguments)]
fn measure_fidelity(
    m: &Model,
    reference: &Fidelity,
    w: &World,
    f: usize,
    sums: &mut BTreeMap<&'static str, (f64, usize)>,
    peak_bones: &mut BTreeMap<&'static str, (f64, usize)>,
    worst: &mut Vec<(f64, J)>,
    mut see: impl FnMut(&'static str, f64),
    mut gate_fid: Option<(&mut GateAccum, f64, f64)>,
) -> R<()> {
    let mut frame_peak = None;
    reference.measure(f, w, |name, joint, bone, _, error| {
        if !error.is_finite() {
            return;
        }
        if peak_bones.get(name).is_none_or(|(e, _)| error > *e) {
            peak_bones.insert(name, (error, bone));
        }
        if let Some((ref mut acc, rp_warn, bd_warn)) = gate_fid {
            let thr = if name == "reproj_error_px" {
                rp_warn
            } else {
                bd_warn
            };
            let target = m.names.get(bone).map(String::as_str).unwrap_or(joint);
            let pos = w.get(bone).map(|t| t.1.a());
            acc.record(name, target, false, thr, error, f, pos);
        }
        see(name, error);
        let (sum, count) = sums.entry(name).or_insert((0., 0usize));
        *sum += error;
        *count += 1;
        let relative = error / if name == "reproj_error_px" { 4. } else { 10. };
        if frame_peak.as_ref().is_none_or(|(r, _)| relative > *r) {
            frame_peak = Some((
                relative,
                obj([
                    ("frame", num(f)),
                    ("source_frame", J::Num(reference.frames[f])),
                    ("metric", st(name)),
                    ("joint", st(joint)),
                    ("bone", st(&format!("#{bone}"))),
                    ("error", J::Num(error)),
                ]),
            ));
        }
    })?;
    if let Some(p) = frame_peak {
        worst.push(p);
        worst.sort_by(|a, b| b.0.total_cmp(&a.0));
        worst.truncate(5)
    }
    Ok(())
}

/// Rates every measured metric against the merged table. Only warn and fail reach the overall
/// verdict; unmeasured, unrated and not_applicable metrics are reported but never lower it.
fn rate_metrics(
    j: &J,
    s: &score_input::Setup,
    peaks: &BTreeMap<&str, Peak>,
    peak_bones: &BTreeMap<&str, (f64, usize)>,
    worst_limit: (f64, usize),
    length_fixes: Vec<(usize, usize, V)>,
) -> R<(&'static str, J, Vec<J>)> {
    let (cfg, thresholds, fps) = (&s.cfg, &s.thresholds, s.fps);
    // Only retarget writes clip qa metadata (clip-edit and silhouette-fit carry it on), so only such
    // a clip has a retarget request that a retarget patch can re-run.
    let from_retarget = s.clip.qa != J::Null;
    let mut patches = vec![];
    let mut results = obj([]);
    let mut overall = "pass";
    for name in [
        "jitter_m_s2",
        "foot_slide_cm",
        "bone_length_change_pct",
        "joint_limit_excess_deg",
        "floor_penetration_cm",
        "apparel_penetration_cm",
        "hit_error_f",
        "tell_hold_frames",
        "duration_error_pct",
        "reproj_error_px",
        "bone_dir_error_deg",
        "silhouette_iou_pct",
        "silhouette_shift_px",
        "mesh_penetration_cm",
        "grip_failed_frames",
        "fall",
        "popping",
        "floating",
        "com_drift",
    ] {
        // metrics that exist only when the request asks for them
        if (name.starts_with("silhouette_")
            || matches!(name, "mesh_penetration_cm" | "grip_failed_frames"))
            && !peaks.contains_key(name)
            || name == "bone_dir_error_deg" && j["tracks"] == J::Null
            || name == "reproj_error_px" && j["views2d"] == J::Null
        {
            continue;
        }
        let rule = &thresholds[name];
        let mut entry = if peaks.contains_key(name) {
            peaks[name].report()
        } else {
            obj([("value", J::Null)])
        };
        let waived = match name {
            "fall" | "com_drift" if s.exemptions.allow_fall => Some("allow_fall"),
            "mesh_penetration_cm" if s.exemptions.allow_penetration => Some("allow_penetration"),
            _ => None,
        };
        let status = if name == "tell_hold_frames" && cfg["tell_frames"].u().ok() == Some(0) {
            entry["reason"] = st("the authored game timing has zero anticipation frames");
            "not_applicable"
        } else if let Some(flag) = waived {
            entry["reason"] = st(flag);
            "not_applicable"
        } else if !peaks.contains_key(name) {
            "unmeasured"
        } else if *rule == J::Null {
            "unrated"
        } else {
            let x = peaks[name].value;
            let min = rule["direction"].s().unwrap_or("max") == "min";
            let warn = rule["warn"].f()?;
            // an entry without `fail` only warns
            let fail = rule["fail"].opt_f(if min {
                f64::NEG_INFINITY
            } else {
                f64::INFINITY
            })?;
            if (min && fail > warn) || (!min && fail < warn) {
                return crate::fail(&format!(
                    "inverted threshold bounds: thresholds.{name} fail {fail} is on the passing side of warn {warn} (direction {})",
                    if min { "min" } else { "max" }
                ));
            }
            if if min { x < fail } else { x > fail } {
                "fail"
            } else if if min { x < warn } else { x > warn } {
                "warn"
            } else {
                "pass"
            }
        };
        if name == "silhouette_shift_px" {
            entry["unit"] = st("px");
            entry["direction"] = st("max")
        }
        entry["status"] = st(status);
        entry["threshold"] = rule.clone();
        overall = worse(overall, status);
        if matches!(status, "fail" | "warn") {
            let frame = peaks[name].frame;
            if name == "silhouette_iou_pct" {
                let mut patch = obj([
                    ("model", j["model"].clone()),
                    ("source_clip", j["clip"].clone()),
                    ("clip", st("SilhouetteFit")),
                    ("output", st("silhouette_fit.glb")),
                    ("video", j["video"].clone()),
                    ("cameras", j["cameras"].clone()),
                    ("fps", J::Num(fps)),
                ]);
                for (a, b) in [
                    ("mask_video", "mask_video"),
                    ("source_frames", "source_frames"),
                    ("bg_color", "bg_color"),
                    ("bg_threshold", "bg_threshold"),
                    ("silhouette_panels", "panels"),
                    ("silhouette_size", "work_size"),
                    ("config", "config"),
                ] {
                    if j[a] != J::Null {
                        patch[b] = j[a].clone();
                    }
                }
                patches.push(obj([
                    ("op", st("silhouette-fit")),
                    ("patch", patch),
                    (
                        "reason",
                        st(&format!(
                            "Projected mesh disagrees with foreground; lowest IoU at frame {frame}."
                        )),
                    ),
                ]));
            }
            if matches!(name, "bone_dir_error_deg" | "reproj_error_px") {
                let action = if name == "bone_dir_error_deg" {
                    "Check the mapped bone and tip against the reference direction; correct the joint mapping or pose."
                } else {
                    "Check the source frame, panel crop and root position against the projected landmarks."
                };
                patches.push(obj([
                    ("op", st("sample")),
                    (
                        "patch",
                        obj([
                            ("clip", j["clip"].clone()),
                            ("fps", J::Num(fps)),
                            ("frames", arr([num(frame)])),
                            ("bones", arr([st(&format!("#{}", peak_bones[name].1))])),
                        ]),
                    ),
                    ("metric", st(name)),
                    ("frame", num(frame)),
                    ("reason", st(action)),
                ]));
            }
            let hint = match name {
                "joint_limit_excess_deg" if from_retarget => Some((
                    "retarget",
                    "clamp_limits",
                    J::Bool(true),
                    format!(
                        "Clamp rest-relative angle on #{} at frame {frame}",
                        worst_limit.1
                    ),
                )),
                "apparel_penetration_cm" if from_retarget => Some((
                    "retarget",
                    "resolve_apparel",
                    J::Bool(true),
                    format!("Push apparel outside the configured body at frame {frame}"),
                )),
                "jitter_m_s2" if from_retarget => Some((
                    "retarget",
                    "rotation_sigma",
                    J::Num(1.5),
                    format!("Smooth rotation around acceleration peak at frame {frame}"),
                )),
                "foot_slide_cm"
                    if !s.feet.is_empty()
                        && s.feet.iter().all(|f| {
                            !f.mask.is_empty() && f.mask.iter().all(|&v| v) && f.spans.is_empty()
                        }) =>
                {
                    Some((
                        "contact-detect",
                        "mode",
                        st("plant_all"),
                        format!(
                            "Keep the requested full-clip contacts when regenerating the masks. Check root motion at frame {frame} for the slide."
                        ),
                    ))
                }
                "floor_penetration_cm" if from_retarget => Some((
                    "retarget",
                    "config",
                    obj([("floor_y", J::Num(s.floor))]),
                    format!("Apply the measured floor height during retarget at frame {frame}"),
                )),
                "bone_length_change_pct" if !length_fixes.is_empty() => Some((
                    "clip-edit",
                    "deltas",
                    arr(length_fixes.iter().map(|&(f, bone, trans)| {
                        obj([
                            ("bone", st(&format!("#{bone}"))),
                            ("from_frame", num(f)),
                            ("to_frame", num(f)),
                            ("trans", nums(trans.a())),
                        ])
                    })),
                    format!("Restore rest lengths on affected frames (peak at {frame})"),
                )),
                "duration_error_pct" | "hit_error_f" | "tell_hold_frames" if from_retarget => {
                    let end = s.game.unwrap_or(s.clip.duration).max(3. / fps);
                    let hit = s
                        .expected
                        .map_or(end / 2., |f| f as f64 / fps)
                        .clamp(1. / fps, end - 1. / fps);
                    let tell = if name == "tell_hold_frames" {
                        rule["warn"].f()?
                    } else {
                        cfg["tell_frames"].opt_f(0.)?
                    };
                    Some((
                        "retarget",
                        "timing",
                        obj([
                            ("tell_s", J::Num((tell / fps).clamp(0., hit))),
                            ("hit_s", J::Num(hit)),
                            ("recovery_s", J::Num(end - hit)),
                        ]),
                        format!(
                            "Rebuild output timing for {name} at frame {frame}; replace explicit retime anchors"
                        ),
                    ))
                }
                _ => None,
            };
            if let Some((op, key, value, why)) = hint {
                patches.push(obj([
                    ("op", st(op)),
                    ("patch", obj([(key, value)])),
                    ("reason", st(&why)),
                ]))
            }
        }
        results[name] = entry
    }
    Ok((overall, results, patches))
}
