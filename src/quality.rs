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
pub(crate) fn params(j: &J) -> R<J> {
    if let Ok(p) = j["config"].s() {
        crate::read_config(Path::new(p))
    } else {
        Ok(j["config"].clone())
    }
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
            stages::{doc, named_views, panel, points, projection},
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
        let meta = doc(j, "tracks")?;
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
            let cams = doc(j, "cameras")?;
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
            doc(j, "mapping")?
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
                crate::gate::GateIssue::pair(
                    metric,
                    target,
                    sev,
                    val,
                    frame,
                    Vec::new(),
                    focus_pos,
                )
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

fn load_thresholds(j: &J) -> R<J> {
    if let Ok(p) = j["thresholds"].s() {
        crate::read_json(Path::new(p))
    } else if j["thresholds"] != J::Null {
        Ok(j["thresholds"].clone())
    } else {
        parse(include_bytes!("../profiles/thresholds.json"))
    }
}

pub fn score(m: &Model, j: &J) -> R<J> {
    let load = |p: &Path| -> R<std::sync::Arc<Model>> {
        Ok(std::sync::Arc::new(Model::load(p)?))
    };
    score_with_loader(m, j, &load)
}

pub fn score_with_loader(
    m: &Model,
    j: &J,
    load: &dyn Fn(&Path) -> R<std::sync::Arc<Model>>,
) -> R<J> {
    if let Some(reg) = crate::ext::current() {
        for hook in reg.physics_hooks() {
            hook.validate_score(j)?;
        }
    }
    let gate_mode = crate::gate::is_gate(j);
    let thresholds = load_thresholds(j)?;
    let warn_of = |metric: &str, def: f64| {
        thresholds[metric]["warn"].opt_f(def).unwrap_or(def)
    };
    let jt_warn = warn_of("jitter_m_s2", 150.0);
    let fs_warn = warn_of("foot_slide_cm", 1.0);
    let bl_warn = warn_of("bone_length_change_pct", 1.5);
    let jl_warn = warn_of("joint_limit_excess_deg", 0.0);
    let fp_warn = warn_of("floor_penetration_cm", 1.0);
    let ap_warn = warn_of("apparel_penetration_cm", 0.5);
    let rp_warn = warn_of("reproj_error_px", 12.0);
    let bd_warn = warn_of("bone_dir_error_deg", 12.0);
    let mut gate_acc = GateAccum::default();
    let clip = m.clip(j["clip"].s()?)?;
    let mut cfg = clip.qa.clone();
    if cfg == J::Null {
        cfg = obj([])
    }
    if let J::Obj(overrides) = params(j)? {
        for (k, v) in overrides {
            cfg[k.as_str()] = v
        }
    }
    // Directorial overrides: job-level value wins over `config`.
    let qa_opt = |k: &str| if j[k] != J::Null { j[k].clone() } else { cfg[k].clone() };
    let allow_fall = match qa_opt("allow_fall") {
        J::Null => false,
        v => v.flag()?,
    };
    let allow_bone_stretch = qa_opt("allow_bone_stretch")
        .list()?
        .iter()
        .map(|v| v.s().map(str::to_owned))
        .collect::<R<Vec<_>>>()?;
    // A segment parent->child is exempt when either endpoint is listed (or "*").
    let stretch_allowed = |name: &str| {
        allow_bone_stretch
            .iter()
            .any(|a| a == "*" || a.eq_ignore_ascii_case(name))
    };
    let fps = rate(&j["fps"], 30.)?;
    let n = (clip.duration * fps).round() as usize + 1;
    if n > 36001 {
        return fail("clip exceeds QA frame limit");
    }
    let units = cfg["meters_per_unit"].opt_f(1.)?;
    if units <= 0. {
        return fail("positive meters_per_unit required");
    }
    let rest = m.world(&m.rest);
    let base = clip.world(m, 0.);
    let ids = joints(m);
    if ids.is_empty() {
        return fail("no skin joints");
    }
    let mut peaks = BTreeMap::new();
    let mut known = BTreeSet::new();
    let fidelity = Fidelity::read(m, j, n, fps)?;
    let silhouette = if j["video"] != J::Null {
        Some(crate::silhouette::Reference::read(j, n, fps, false)?)
    } else {
        None
    };
    let mut silhouette_frames = vec![];
    let frame_parts = j["silhouette_parts"] != J::Bool(false);
    let labels = if silhouette.is_some() {
        crate::silhouette::Anatomy::new(
            m,
            j,
            fidelity
                .iter()
                .flat_map(|g| g.joints.iter().map(|(i, r)| (*i, r.as_str()))),
        )?
        .labels(&m.meshes)
    } else {
        vec![]
    };
    let mut report = crate::silhouette::Report::default();
    let mut part_frames = vec![];
    let mut measurements = vec![];
    let mut sums = BTreeMap::new();
    let mut peak_bones = BTreeMap::new();
    let mut worst = vec![];
    let mut detail = obj([]);
    let rig = crate::rig::HumanoidRigMap::resolve_for_job(m, j, &cfg)?;
    let skin_set: BTreeSet<usize> = ids.iter().copied().collect();
    let pelvis_subtree: BTreeSet<usize> = if let Some(pelvis) = rig.pelvis {
        m.order
            .iter()
            .copied()
            .filter(|&id| {
                std::iter::successors(m.parent[id], |&p| m.parent[p]).any(|p| p == pelvis)
            })
            .collect()
    } else {
        BTreeSet::new()
    };
    let up_axis = crate::rig::HumanoidRigMap::detect_up_axis(m, &rest, &rig);
    let unit_scale_to_cm = j["unit_scale_to_cm"].opt_f(100.0 * units)?;
    if unit_scale_to_cm <= 0.0 || !unit_scale_to_cm.is_finite() {
        return fail("positive unit_scale_to_cm required");
    }
    let mut feet = vec![];
    let mut warnings = vec![];
    if j["unit_scale_to_cm"] == J::Null && cfg["meters_per_unit"] == J::Null && !m.meshes.is_empty()
    {
        let mut r_lo = f64::INFINITY;
        let mut r_hi = f64::NEG_INFINITY;
        for mesh in &m.meshes {
            for v in mesh.skin(&rest) {
                let h = v.dot(up_axis);
                r_lo = r_lo.min(h);
                r_hi = r_hi.max(h);
            }
        }
        let span = r_hi - r_lo;
        if span.is_finite() && (span > 25.0 || (span > 1e-6 && span < 0.05)) {
            warnings.push(st(&format!(
                "Model bind height ({span:.4}) looks non-meter; consider setting unit_scale_to_cm (default 100.0)"
            )));
        }
    }
    for foot in cfg["feet"].list()? {
        let id = m.id(foot["bone"].s()?)?;
        let mut mask = vec![];
        let embedded = clip.qa["feet"]
            .list()?
            .iter()
            .find(|v| v["bone"].s().ok().and_then(|v| m.id(v).ok()) == Some(id));
        let mut spans = Vec::new();
        if foot["contacts"] != J::Null && !embedded.is_some_and(|v| v == foot) {
            mask = foot["contacts"]
                .items()?
                .iter()
                .map(J::flag)
                .collect::<R<Vec<_>>>()?;
            if mask.len() != n {
                warnings.push(st(&format!("{} contact mask has {} frames, clip has {n}; using automatic contact detection",foot["bone"].s()?,mask.len())));
                mask.clear();
            }
        } else if let Some(src) = embedded {
            let flags = src["contacts"].list()?;
            let ids = src["contact_ids"].list()?;
            if !flags.is_empty() {
                let rate = clip.qa["fps"].f()?;
                for f in 0..n {
                    let k = ((f as f64 * rate / fps).round() as usize).min(flags.len() - 1);
                    mask.push(flags[k].flag()?);
                    spans.push(ids.get(k).map(J::u).transpose()?.unwrap_or(0));
                }
            }
        }
        feet.push((id, mask, spans, None::<V>, Peak::default(), 0usize))
    }
    if feet.is_empty() && cfg["feet"].list()?.is_empty() {
        for id in rig.foot_nodes() {
            feet.push((id, vec![], vec![], None::<V>, Peak::default(), 0usize));
        }
    }
    let mut limits = vec![];
    for l in cfg["limits"].list()? {
        let lo = l["min_deg"].opt_f(0.)?;
        let hi = l["max_deg"].f()?;
        if lo > hi {
            return fail("invalid joint angle range");
        }
        limits.push((m.id(l["bone"].s()?)?, lo, hi))
    }
    let (collisions, surfaces) = apparel(m, &cfg)?;
    let event = if cfg["event_marker"] == J::Null {
        None
    } else {
        Some(marker(m, &cfg["event_marker"], &base)?)
    };
    let mut dyn_markers = Vec::new();
    if j["markers"] != J::Null {
        let mut counts = BTreeMap::<String, usize>::new();
        for a in j["markers"].items()? {
            let (id, off) = marker(m, a, &base)?;
            let base_name = if let Ok(tip) = a["mesh_tip"].s() {
                format!("{tip}:tip")
            } else {
                m.names[id].clone()
            };
            let n_seen = counts.entry(base_name.clone()).or_insert(0);
            let label = if *n_seen == 0 {
                base_name
            } else {
                format!("{base_name}#{}", *n_seen)
            };
            *n_seen += 1;
            dyn_markers.push((label, id, off));
        }
    } else if let Some(mk) = event {
        dyn_markers.push((m.names[mk.0].clone(), mk.0, mk.1));
    }
    let floor = if cfg["floor_y"] != J::Null {
        cfg["floor_y"].f()?
    } else {
        // Floor = lowest of the frame-0 mesh and the initial foot/toe contact joints, so a
        // mesh that does not reach the feet (torso-only skin) cannot lift the floor plane.
        let mut min_h = f64::INFINITY;
        for mesh in &m.meshes {
            for v in mesh.skin(&base) {
                min_h = min_h.min(v.dot(up_axis));
            }
        }
        for id in rig.contact_nodes() {
            min_h = min_h.min(base[id].1.dot(up_axis));
        }
        if min_h.is_finite() { min_h } else { 0.0 }
    };
    let expected = cfg["hit_frame"].u().ok();
    let game = cfg["game_duration_s"].f().ok();
    let mut prev = base.clone();
    let mut worlds = Vec::with_capacity(n);
    let mut lastvel = vec![V::default(); m.names.len()];
    let mut event_speed = vec![];
    let mut event_peak = Peak::default();
    let event_window = if cfg["event_range"] == J::Null {
        [0., (n - 1) as f64]
    } else {
        cfg["event_range"].numbers()?
    };
    let mut lim_count = 0;
    let mut worst_length = (0., 0usize, V::default());
    let mut worst_limit = (0., 0usize);
    let mut maxbone = obj([]);
    let mut mesh_peak = Peak::default();
    for f in 0..n {
        let pose = clip.pose(m, f as f64 / fps);
        let w = clip.world_pose(m, f as f64 / fps, &pose);
        if let Some(r) = &silhouette {
            let (row, parts) = report.observe(r, m, &w, f, &labels, true, frame_parts);
            measurements.push(row);
            part_frames.push(parts);
        }
        let mut see = |key: &'static str, val: f64| {
            known.insert(key);
            peaks.entry(key).or_insert_with(Peak::default).see(val, f);
        };
        if let Some(reference) = &fidelity {
            measure_fidelity(
                m,
                reference,
                &w,
                f,
                &mut sums,
                &mut peak_bones,
                &mut worst,
                &mut see,
                gate_mode.then_some((&mut gate_acc, rp_warn, bd_warn)),
            )?;
        }
        for &i in &ids {
            let vel = (w[i].1 - prev[i].1) * (fps * units);
            if f >= 2 {
                let jv = (vel - lastvel[i]).len() * fps;
                if gate_mode {
                    gate_acc.record(
                        "jitter_m_s2",
                        &m.names[i],
                        false,
                        jt_warn,
                        jv,
                        f,
                        Some(w[i].1.a()),
                    );
                }
                see("jitter_m_s2", jv)
            }
            lastvel[i] = vel;
            if let Some(p) = m.parent[i] {
                let is_pelvis = rig.pelvis == Some(i);
                let parent_is_skin = skin_set.contains(&p);
                let detached = crate::rig::is_detached_or_control_bone(&m.names[i])
                    || crate::rig::is_detached_or_control_bone(&m.names[p]);
                let in_anatomy = rig.pelvis.is_none() || pelvis_subtree.contains(&i);
                let allowed = stretch_allowed(&m.names[i]) || stretch_allowed(&m.names[p]);
                if !is_pelvis && parent_is_skin && !detached && in_anatomy && !allowed {
                    let len = (rest[i].1 - rest[p].1).len();
                    if len > 1e-6 {
                        let d = w[i].1 - w[p].1;
                        let change = (d.len() / len - 1.).abs() * 100.;
                        if change > worst_length.0 {
                            let dir = if d.len() > 1e-10 {
                                d.unit()
                            } else {
                                (rest[i].1 - rest[p].1).unit()
                            };
                            worst_length = (change, i, w[p].inv_dir(dir * len - d));
                        }
                        if gate_mode {
                            let pair_name = format!("{}->{}", m.names[p], m.names[i]);
                            let mid = ((w[p].1 + w[i].1) * 0.5).a();
                            gate_acc.record(
                                "bone_length_change_pct",
                                &pair_name,
                                true,
                                bl_warn,
                                change,
                                f,
                                Some(mid),
                            );
                        }
                        see("bone_length_change_pct", change)
                    }
                }
            }
        }
        for (i, mask, spans, anchor, peak, count) in &mut feet {
            let p = w[*i].1;
            let contact = if mask.is_empty() {
                (p.dot(up_axis) - base[*i].1.dot(up_axis)) * units
                    <= cfg["contact_height_m"].opt_f(0.035)?
                    && (p.dot(up_axis) - prev[*i].1.dot(up_axis)).abs() * fps * units
                        <= cfg["contact_vertical_speed_m_s"].opt_f(0.25)?
            } else {
                mask[f]
            };
            if f > 0 && !spans.is_empty() && spans[f] != spans[f - 1] {
                *anchor = None;
            }
            if contact {
                *count += 1;
                let initial = *anchor.get_or_insert(p);
                let delta = p - initial;
                let horiz = delta - up_axis * delta.dot(up_axis);
                let cm = horiz.len() * 100. * units;
                peak.see(cm, f);
                if gate_mode {
                    gate_acc.record(
                        "foot_slide_cm",
                        &m.names[*i],
                        false,
                        fs_warn,
                        cm,
                        f,
                        Some(p.a()),
                    );
                }
                see("foot_slide_cm", cm)
            } else {
                *anchor = None
            }
        }
        for &(i, lo, hi) in &limits {
            let d = angle(pose[i].q, m.rest[i].q);
            let excess = (lo - d).max(d - hi).max(0.);
            if excess > worst_limit.0 {
                worst_limit = (excess, i)
            }
            if excess > 1e-4 {
                lim_count += 1;
                maxbone[&format!("#{i}")[..]] = num(f)
            }
            if gate_mode {
                gate_acc.record(
                    "joint_limit_excess_deg",
                    &m.names[i],
                    false,
                    jl_warn,
                    excess,
                    f,
                    Some(w[i].1.a()),
                );
            }
            see("joint_limit_excess_deg", excess)
        }
        if let Some(mk) = event {
            let speed = (mark(&w, mk) - mark(&prev, mk)).len() * fps * units;
            event_speed.push(speed);
            if (f as f64) >= event_window[0] && (f as f64) <= event_window[1] {
                event_peak.see(speed, f)
            }
        }
        worlds.push(w.clone());
        prev = w;
        crate::tick()?
    }

    // Single-pass skinned-mesh geometry + BVH penetration + hand-prop grip evaluation
    let grip_set =
        crate::grip_qa::GripConstraintSet::parse(m, j, &rig, &worlds, unit_scale_to_cm)?;
    let col_cfg = crate::mesh_bvh::MeshCollisionConfig::from_job(j, unit_scale_to_cm);
    let baseline_world = col_cfg
        .baseline_frame
        .and_then(|bf| worlds.get(bf))
        .unwrap_or(&rest);
    let col_asset = if (col_cfg.enabled || !grip_set.specs.is_empty()) && !m.meshes.is_empty() {
        Some(crate::mesh_bvh::MeshCollisionAsset::build(
            m,
            &rig,
            baseline_world,
            &grip_set.prop_names,
            &col_cfg,
        ))
    } else {
        None
    };

    struct FrameGeoOut {
        floor_pen_cm: f64,
        floor_worst: Option<(f64, [f64; 3], usize)>,
        apparel_max_cm: Option<f64>,
        apparel_worst: Vec<(usize, f64, [f64; 3])>,
        pen_hits: Vec<(usize, crate::mesh_bvh::PairHit)>,
        grip_row: Vec<Option<crate::grip_qa::GripFrameSample>>,
    }

    let eval_frame_geo = |f: usize,
                          verts_buf: &mut Vec<Vec<V>>,
                          bvh_buf: &mut Vec<crate::mesh_bvh::FlatBvh>,
                          part_bvh_buf: &mut Vec<Vec<crate::mesh_bvh::FlatBvh>>,
                          stack: &mut Vec<(u32, u32)>,
                          cand: &mut Vec<(u32, u32)>|
     -> FrameGeoOut {
        for (k, mesh) in m.meshes.iter().enumerate() {
            mesh.skin_into(&worlds[f], &mut verts_buf[k]);
        }
        let (floor_pen_cm, floor_worst, apparel_max_cm, apparel_worst) = measure_geometry_from_verts(
            m,
            &worlds[f],
            verts_buf,
            &collisions,
            &surfaces,
            unit_scale_to_cm,
            floor,
            up_axis,
            gate_mode,
        );
        let mut pen_hits = Vec::new();
        if let Some(asset) = &col_asset {
            for (k, mesh) in m.meshes.iter().enumerate() {
                if !bvh_buf[k].is_empty() {
                    bvh_buf[k].refit(&verts_buf[k], &mesh.triangles);
                }
                if col_cfg.enabled {
                    for p in &mut part_bvh_buf[k] {
                        p.refit(&verts_buf[k], &mesh.triangles);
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
                                &verts_buf[a],
                                &verts_buf[b],
                                &bvh_buf[a],
                                &bvh_buf[b],
                                &m.meshes[a].triangles,
                                &m.meshes[b].triangles,
                                false,
                                &col_cfg,
                                stack,
                                cand,
                            )
                        }
                        crate::mesh_bvh::PairKind::SelfPartPair { mesh, pa, pb } => {
                            crate::mesh_bvh::measure_pair_penetration(
                                pair,
                                &asset.meshes[mesh],
                                &asset.meshes[mesh],
                                &verts_buf[mesh],
                                &verts_buf[mesh],
                                &part_bvh_buf[mesh][pa],
                                &part_bvh_buf[mesh][pb],
                                &m.meshes[mesh].triangles,
                                &m.meshes[mesh].triangles,
                                true,
                                &col_cfg,
                                stack,
                                cand,
                            )
                        }
                    };
                    if let Some(h) = hit {
                        pen_hits.push((pi, h));
                    }
                }
            }
        }
        let grip_row = if let Some(asset) = &col_asset
            && !grip_set.specs.is_empty()
        {
            grip_set.evaluate_frame(m, f, &worlds[f], verts_buf, bvh_buf, asset)
        } else if !grip_set.specs.is_empty() {
            let empty_bvhs: Vec<crate::mesh_bvh::FlatBvh> = Vec::new();
            let dummy_asset = crate::mesh_bvh::MeshCollisionAsset {
                meshes: Vec::new(),
                pairs: Vec::new(),
            };
            grip_set.evaluate_frame(m, f, &worlds[f], verts_buf, &empty_bvhs, &dummy_asset)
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
    };

    let total_verts: usize = m.meshes.iter().map(|mesh| mesh.verts.len()).sum();
    let frame_geo: Vec<FrameGeoOut> = if n <= 4 || (total_verts < 48 && col_asset.is_none()) {
        let mut verts_buf: Vec<Vec<V>> = m
            .meshes
            .iter()
            .map(|mesh| Vec::with_capacity(mesh.verts.len()))
            .collect();
        let mut bvh_buf: Vec<crate::mesh_bvh::FlatBvh> = col_asset
            .as_ref()
            .map_or_else(Vec::new, |ca| ca.meshes.iter().map(|ma| ma.rest_bvh.clone()).collect());
        let mut part_bvh_buf: Vec<Vec<crate::mesh_bvh::FlatBvh>> = col_asset
            .as_ref()
            .map_or_else(Vec::new, |ca| {
                ca.meshes
                    .iter()
                    .map(|ma| ma.parts.iter().map(|p| p.rest_bvh.clone()).collect())
                    .collect()
            });
        let mut stack = Vec::with_capacity(64);
        let mut cand = Vec::with_capacity(128);
        (0..n)
            .map(|f| {
                eval_frame_geo(
                    f,
                    &mut verts_buf,
                    &mut bvh_buf,
                    &mut part_bvh_buf,
                    &mut stack,
                    &mut cand,
                )
            })
            .collect()
    } else {
        let desired = crate::system::threads().min(n).max(1);
        let permits = crate::parallel::take_extra_permits(desired.saturating_sub(1));
        let workers_n = (permits.len() + 1).min(n);
        let next_f = std::sync::atomic::AtomicUsize::new(0);
        let mut slots: Vec<Option<FrameGeoOut>> = (0..n).map(|_| None).collect();
        let chunk_results: Vec<Vec<(usize, FrameGeoOut)>> = std::thread::scope(|scope| {
            let mut handles = Vec::with_capacity(workers_n);
            for wi in 0..workers_n {
                let next_f = &next_f;
                let col_asset_ref = &col_asset;
                let ctx = crate::system::worker_context();
                handles.push(scope.spawn(move || {
                    ctx.run(|| {
                        let mut verts_buf: Vec<Vec<V>> = m
                            .meshes
                            .iter()
                            .map(|mesh| Vec::with_capacity(mesh.verts.len()))
                            .collect();
                        let mut bvh_buf: Vec<crate::mesh_bvh::FlatBvh> = col_asset_ref
                            .as_ref()
                            .map_or_else(Vec::new, |ca| {
                                ca.meshes.iter().map(|ma| ma.rest_bvh.clone()).collect()
                            });
                        let mut part_bvh_buf: Vec<Vec<crate::mesh_bvh::FlatBvh>> = col_asset_ref
                            .as_ref()
                            .map_or_else(Vec::new, |ca| {
                                ca.meshes
                                    .iter()
                                    .map(|ma| ma.parts.iter().map(|p| p.rest_bvh.clone()).collect())
                                    .collect()
                            });
                        let mut stack = Vec::with_capacity(64);
                        let mut cand = Vec::with_capacity(128);
                        let mut local = Vec::new();
                        loop {
                            if wi > 0 && crate::parallel::should_yield_worker(wi - 1) {
                                break;
                            }
                            let f = next_f.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            if f >= n {
                                break;
                            }
                            local.push((
                                f,
                                eval_frame_geo(
                                    f,
                                    &mut verts_buf,
                                    &mut bvh_buf,
                                    &mut part_bvh_buf,
                                    &mut stack,
                                    &mut cand,
                                ),
                            ));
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
                    let mut verts_buf: Vec<Vec<V>> = m
                        .meshes
                        .iter()
                        .map(|mesh| Vec::with_capacity(mesh.verts.len()))
                        .collect();
                    let mut bvh_buf: Vec<crate::mesh_bvh::FlatBvh> = col_asset
                        .as_ref()
                        .map_or_else(Vec::new, |ca| {
                            ca.meshes.iter().map(|ma| ma.rest_bvh.clone()).collect()
                        });
                    let mut part_bvh_buf: Vec<Vec<crate::mesh_bvh::FlatBvh>> = col_asset
                        .as_ref()
                        .map_or_else(Vec::new, |ca| {
                            ca.meshes
                                .iter()
                                .map(|ma| ma.parts.iter().map(|p| p.rest_bvh.clone()).collect())
                                .collect()
                        });
                    let mut stack = Vec::with_capacity(64);
                    let mut cand = Vec::with_capacity(128);
                    eval_frame_geo(
                        f,
                        &mut verts_buf,
                        &mut bvh_buf,
                        &mut part_bvh_buf,
                        &mut stack,
                        &mut cand,
                    )
                })
            })
            .collect()
    };

    let mut mesh_pen_map: BTreeMap<usize, crate::mesh_bvh::PairAggregate> = BTreeMap::new();
    let mut grip_per_frame = Vec::with_capacity(n);
    for (f, fg) in frame_geo.into_iter().enumerate() {
        mesh_peak.see(fg.floor_pen_cm, f);
        if let Some(ap_cm) = fg.apparel_max_cm {
            known.insert("apparel_penetration_cm");
            peaks
                .entry("apparel_penetration_cm")
                .or_insert_with(Peak::default)
                .see(ap_cm, f);
        }
        if gate_mode {
            if let Some((fpen, pos, k)) = fg.floor_worst {
                let target = m
                    .names
                    .get(m.meshes[k].node)
                    .map(String::as_str)
                    .unwrap_or("body");
                gate_acc.record("floor_penetration_cm", target, false, fp_warn, fpen, f, Some(pos));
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
                    ap_warn,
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
                        v.insert(crate::mesh_bvh::PairAggregate::new(asset, &asset.pairs[pi], f, hit));
                    }
                    std::collections::btree_map::Entry::Occupied(mut o) => {
                        let entry = o.get_mut();
                        entry.frames.push(f);
                        if hit.depth_cm > entry.max_depth_cm {
                            *entry = crate::mesh_bvh::PairAggregate {
                                frames: std::mem::take(&mut entry.frames),
                                ..crate::mesh_bvh::PairAggregate::new(asset, &asset.pairs[pi], f, hit)
                            };
                        }
                    }
                }
            }
        }
        grip_per_frame.push(fg.grip_row);
    }

    let mut mesh_pen_aggs: Vec<crate::mesh_bvh::PairAggregate> =
        mesh_pen_map.into_values().collect();
    mesh_pen_aggs.sort_by(|a, b| {
        b.max_depth_cm
            .total_cmp(&a.max_depth_cm)
            .then_with(|| a.label.cmp(&b.label))
    });
    let grip_summaries = grip_set.aggregate(&grip_per_frame);
    known.insert("floor_penetration_cm");
    peaks.insert("floor_penetration_cm", mesh_peak);
    detail["feet"] = arr(feet.iter().map(|(i, _, _, _, p, n)| {
        obj([
            ("node", num(*i)),
            ("contact_frames", num(*n)),
            ("slide", p.report()),
        ])
    }));
    detail["joint_limit_violations"] = num(lim_count);
    detail["joint_limit_last_frame_by_node"] = maxbone;
    if event.is_some() && event_peak.value > 0. {
        detail["observed_peak_frame"] = num(event_peak.frame);
        if let Some(target) = expected {
            known.insert("hit_error_f");
            peaks.insert(
                "hit_error_f",
                Peak {
                    value: target.abs_diff(event_peak.frame) as f64,
                    frame: event_peak.frame,
                },
            );
        }
    }
    if let (Some(until), Some(_)) = (expected, event) {
        let threshold = cfg["hold_speed_m_s"].opt_f(0.035)?;
        let (mut longest, mut current, mut end) = (0, 0, 0);
        for (f, &speed) in event_speed.iter().enumerate().take(until.min(n)).skip(1) {
            if speed <= threshold {
                current += 1;
                if current > longest {
                    longest = current;
                    end = f
                }
            } else {
                current = 0
            }
        }
        detail["tell_hold_frames"] = num(longest);
        known.insert("tell_hold_frames");
        peaks.insert(
            "tell_hold_frames",
            Peak {
                value: longest as f64,
                frame: end,
            },
        );
    }
    if let Some(d) = game {
        if d <= 0. {
            return fail("game_duration_s must be positive");
        }
        detail["game_duration_ratio"] = J::Num(clip.duration / d);
        known.insert("duration_error_pct");
        peaks.insert(
            "duration_error_pct",
            Peak {
                value: (clip.duration / d - 1.).abs() * 100.,
                frame: n - 1,
            },
        );
    }
    if fidelity.is_some() {
        detail["worst_frames"] = arr(worst.into_iter().map(|(_, v)| v));
        for (&k, &(sum, count)) in &sums {
            detail[k] = obj([
                ("peak", J::Num(peaks[k].value)),
                ("mean", J::Num(sum / count as f64)),
                ("samples", num(count)),
            ]);
        }
    }
    if let Some(r) = silhouette {
        let mut panel_summary = obj([]);
        let mut legacy = obj([]);
        let mut frame_summary = vec![];
        let mut max_shift = Peak::default();
        let mut shift_sum = 0.;
        let mut first_shift: f64 = 0.;
        for (k, name) in r.names().enumerate() {
            let mut sum = 0.;
            let mut min = 100_f64;
            let mut shifts = 0.;
            let mut peak = 0_f64;
            for (f, row) in measurements.iter().enumerate() {
                let (iou, [dx, dy]) = row[k];
                let shift = dx.hypot(dy);
                sum += iou;
                min = min.min(iou);
                shifts += shift;
                peak = peak.max(shift);
                max_shift.see(shift, f);
            }
            let [x, y] = measurements[0][k].1;
            first_shift = first_shift.max(x.hypot(y));
            legacy[name] = J::Num(sum / n as f64);
            panel_summary[name] = obj([
                ("mean_iou_pct", legacy[name].clone()),
                ("min_iou_pct", J::Num(min)),
                ("mean_shift_px", J::Num(shifts / n as f64)),
                ("max_shift_px", J::Num(peak)),
                ("f0_shift_px", J::Num(x.hypot(y))),
            ]);
        }
        for (f, row) in measurements.iter().enumerate() {
            let mut panels = obj([]);
            let mut sum = 0.;
            let mut shifts = 0.;
            for (name, &(iou, [dx, dy])) in r.names().zip(row) {
                let d = dx.hypot(dy);
                sum += iou;
                shifts += d;
                panels[name] = obj([
                    ("iou_pct", J::Num(iou)),
                    ("shift_xy_px", nums([dx, dy])),
                    ("shift_px", J::Num(d)),
                ]);
            }
            let avg = sum / row.len() as f64;
            let drift = shifts / row.len() as f64;
            shift_sum += drift;
            silhouette_frames.push((avg, f));
            frame_summary.push(obj([
                ("frame", num(f)),
                ("source_frame", num(r.source_frame(f))),
                ("mean_iou_pct", J::Num(avg)),
                ("mean_shift_px", J::Num(drift)),
                ("panels", panels),
            ]));
            if frame_parts {
                frame_summary.last_mut().unwrap()["parts"] =
                    std::mem::replace(&mut part_frames[f], J::Null);
            }
        }
        let mean = silhouette_frames.iter().map(|x| x.0).sum::<f64>() / n as f64;
        silhouette_frames.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (min, frame) = silhouette_frames[0];
        detail["silhouette"] = obj([
            ("mean_iou_pct", J::Num(mean)),
            ("min_iou_pct", J::Num(min)),
            ("min_iou_frame", num(frame)),
            ("mean_shift_px", J::Num(shift_sum / n as f64)),
            ("max_shift_px", J::Num(max_shift.value)),
            ("max_shift_frame", num(max_shift.frame)),
            ("f0_shift_px", J::Num(first_shift)),
            ("per_panel_mean_pct", legacy),
            ("per_panel", panel_summary),
            ("per_frame", arr(frame_summary)),
        ]);
        detail["silhouette"]["parts"] = report.parts(false);
        detail["silhouette"]["panel_reliability"] = report.reliability();
        known.insert("silhouette_shift_px");
        peaks.insert("silhouette_shift_px", max_shift);
        let mut frames = detail["worst_frames"].list()?.to_vec();
        frames.extend(silhouette_frames.iter().take(8).map(|&(v, f)| {
            obj([
                ("frame", num(f)),
                ("metric", st("silhouette_iou_pct")),
                ("value", J::Num(v)),
            ])
        }));
        detail["worst_frames"] = arr(frames);
        known.insert("silhouette_iou_pct");
        peaks.insert("silhouette_iou_pct", Peak { value: mean, frame });
    }
    let (overall, results, mut patches) = rate_metrics(
        j,
        &cfg,
        &thresholds,
        fps,
        clip.duration,
        &known,
        &peaks,
        &peak_bones,
        worst_limit,
        worst_length,
        floor,
        expected,
        game,
    )?;
    if let J::Obj(parts) = &detail["silhouette"]["parts"] {
        let torso = ["lower_torso", "upper_torso"]
            .iter()
            .filter_map(|k| parts.get(*k))
            .filter_map(|v| v["mean_local_iou_pct"].f().ok())
            .reduce(f64::min);
        if let Some(good) = torso
            && good >= 75.
            && let Some((part, row, _)) = parts
                .iter()
                .filter(|(k, _)| !matches!(k.as_str(), "lower_torso" | "upper_torso" | "other"))
                .filter_map(|(k, v)| {
                    Some((
                        k,
                        v,
                        v["mean_local_iou_pct"]
                            .f()
                            .ok()?
                            .min(v["mean_coverage_pct"].f().ok()?),
                    ))
                })
                .filter(|(_, _, x)| *x < good - 15.)
                .min_by(|a, b| a.2.total_cmp(&b.2))
        {
            patches.push(obj([
                ("op", st("silhouette-fit")),
                (
                    "patch",
                    obj([("part_weights", obj([(part.as_str(), J::Num(2.))]))]),
                ),
                ("frame", row["min_frame"].clone()),
                (
                    "reason",
                    st(&format!("Low local silhouette agreement on {part}")),
                ),
            ]));
        }
    }
    if let Ok(drift) = detail["silhouette"]["f0_shift_px"].f()
        && drift > 6.
    {
        let mut patch = obj([
            ("output", st("calibrated.cameras.json")),
            (
                "video_frame",
                detail["silhouette"]["per_frame"].items()?[0]["source_frame"].clone(),
            ),
        ]);
        for key in [
            "model",
            "clip",
            "video",
            "cameras",
            "fps",
            "bg_color",
            "bg_threshold",
            "mask_video",
        ] {
            if j[key] != J::Null {
                patch[key] = j[key].clone()
            }
        }
        if j["silhouette_panels"] != J::Null {
            patch["panels"] = j["silhouette_panels"].clone()
        }
        patches.insert(0,obj([("op",st("calibrate-camera")),("patch",patch),("reason",st(&format!("f0 silhouette centroid shifted by {drift:.2} px; calibrate cameras before pose fitting")))]));
    }
    let dyn_out = crate::dynamics::analyze(m, j, &cfg, &worlds, fps, &dyn_markers)?;
    // allow_penetration: interpenetration is the intended performance (stab, face buried in hands);
    // pairs stay listed in `mesh_penetrations` but never fail, gate, or get patches.
    let allow_penetration = match qa_opt("allow_penetration") {
        J::Null => false,
        v => v.flag()?,
    };
    let has_mesh_pen_fail = !allow_penetration && !mesh_pen_aggs.is_empty();
    let has_grip_fail = grip_summaries.iter().any(|g| g.status == "FAIL");
    let mesh_pen_strict = gate_mode || j["mesh_penetration"] != J::Null;
    let effective_overall = if (mesh_pen_strict && has_mesh_pen_fail) || has_grip_fail {
        "fail"
    } else {
        overall
    };

    // Build unified QA issues list (shared by VLM crop assist & Gate mode)
    let mut gate_issues: Vec<crate::gate::GateIssue> = gate_acc.issues.into_values().collect();
    for p in mesh_pen_aggs.iter().filter(|_| !allow_penetration) {
        let mut issue = crate::gate::GateIssue::pair(
            "mesh_penetration_cm",
            &p.label,
            100.0 + p.max_depth_cm * 10.0,
            p.max_depth_cm,
            p.peak_frame,
            p.frames.clone(),
            Some(p.focus_pos),
        );
        issue.fix = Some(obj([
            ("move", st(&p.mover)),
            ("escape_vector_cm", nums(crate::gate::round1_pos(p.escape_cm))),
        ]));
        gate_issues.push(issue);
        patches.push(obj([
            ("op", st("clip-edit")),
            ("issue", st("mesh_penetration")),
            ("pair", st(&p.label)),
            ("move", st(&p.mover)),
            ("frames", st(&crate::gate::merge_frames(&p.frames))),
            ("peak_frame", num(p.peak_frame)),
            ("escape_vector_cm", nums(crate::gate::round1_pos(p.escape_cm))),
            ("reason", st(&format!(
                "{} penetrates {:.1} cm at f{}; translating it by escape_vector_cm clears the peak (advisory, scene untouched)",
                p.mover, p.max_depth_cm, p.peak_frame
            ))),
        ]));
    }
    for g in &grip_summaries {
        if g.status != "FAIL" {
            continue;
        }
        let (metric, val) = if g.failed_pen && (!g.failed_dist || g.max_penetration_cm >= g.max_drift_cm) {
            ("grip_penetration_cm", g.max_penetration_cm)
        } else if g.failed_dist {
            ("grip_drift_cm", g.max_drift_cm)
        } else {
            ("grip_angle_deg", g.max_angle_deg)
        };
        let mut issue = crate::gate::GateIssue::target(
            metric,
            &g.id,
            100.0 + val * 10.0,
            val,
            g.peak_frame,
            g.failed_frames.clone(),
            Some(g.focus_pos),
        );
        // + lifts a buried palm out of the surface, - closes an air gap; pure rotation errors get no vector hint.
        let hint = match (g.fix, metric) {
            (crate::grip_qa::GripFix::Snap(v), _) => Some(("snap_vector_cm", nums(crate::gate::round1_pos(v)))),
            (crate::grip_qa::GripFix::PalmClearance, "grip_penetration_cm") => {
                Some(("palm_clearance_cm_delta", J::Num(crate::gate::round1(val))))
            }
            (crate::grip_qa::GripFix::PalmClearance, "grip_drift_cm") => {
                Some(("palm_clearance_cm_delta", J::Num(crate::gate::round1(-val))))
            }
            _ => None,
        };
        if let Some((key, value)) = hint {
            issue.fix = Some(obj([(key, value.clone())]));
            patches.push(obj([
                ("op", st("clip-edit")),
                ("issue", st(metric.trim_end_matches("_cm").trim_end_matches("_deg"))),
                ("grip", st(&g.id)),
                ("frames", st(&g.frame_ranges)),
                ("peak_frame", num(g.peak_frame)),
                (key, value),
                ("reason", st(&format!(
                    "grip '{}' off by {:.1} at f{}; apply {key} (e.g. via reach_ik) to restore contact (advisory, scene untouched)",
                    g.id, val, g.peak_frame
                ))),
            ]));
        }
        gate_issues.push(issue);
    }

    let pelvis_idx = rig.pelvis.or_else(|| m.order.first().copied()).unwrap_or(0);
    let pelvis_name = m
        .names
        .get(pelvis_idx)
        .map(String::as_str)
        .unwrap_or("root");
    let pos_at = |frame: usize, bone_idx: usize| -> Option<[f64; 3]> {
        worlds
            .get(frame)
            .and_then(|w| w.get(bone_idx))
            .map(|t| t.1.a())
    };
    let bone_idx_by_name = |name: &str| -> usize { m.id(name).unwrap_or(pelvis_idx) };

    let kin = &dyn_out.kinetics;
    let mut has_fall = false;
    if !kin.fall_frames.is_empty() && !allow_fall {
        has_fall = true;
        let mut frames = Vec::with_capacity(kin.fall_frames.len());
        let mut peak_f = kin.fall_frames[0].0;
        let mut max_tilt = kin.fall_frames[0].1;
        for &(ff, tilt, _) in &kin.fall_frames {
            frames.push(ff);
            if tilt > max_tilt {
                max_tilt = tilt;
                peak_f = ff;
            }
        }
        gate_issues.push(crate::gate::GateIssue::target(
            "fall",
            pelvis_name,
            100.0 + max_tilt,
            max_tilt,
            peak_f,
            frames,
            pos_at(peak_f, pelvis_idx),
        ));
    }
    if gate_mode {
        for metric in [
            "silhouette_iou_pct",
            "silhouette_shift_px",
            "hit_error_f",
            "tell_hold_frames",
            "duration_error_pct",
        ] {
            let status = results[metric]["status"].s().unwrap_or("pass");
            if matches!(status, "warn" | "fail")
                && let Some(pk) = peaks.get(metric)
            {
                let thr = thresholds[metric]["warn"].opt_f(1.0).unwrap_or(1.0).abs().max(1e-6);
                let sev = if status == "fail" {
                    10.0 + (pk.value / thr)
                } else {
                    (pk.value / thr).max(1.0)
                };
                gate_issues.push(crate::gate::GateIssue::target(
                    metric,
                    pelvis_name,
                    sev,
                    pk.value,
                    pk.frame,
                    vec![pk.frame],
                    pos_at(pk.frame, pelvis_idx),
                ));
            }
        }
        if !kin.floating_frames.is_empty() && kin.min_floating_clearance_m > 0.01 {
            let pf = kin.floating_frames[0];
            gate_issues.push(crate::gate::GateIssue::target(
                "floating",
                pelvis_name,
                (kin.min_floating_clearance_m / 0.03).max(1.0),
                kin.min_floating_clearance_m * 100.0,
                pf,
                kin.floating_frames.clone(),
                pos_at(pf, pelvis_idx),
            ));
        }
        // allow_fall: losing balance (CoM outside support) is the intended performance.
        for sp in kin.drift_spans.iter().filter(|_| !allow_fall) {
            let bi = bone_idx_by_name(&sp.balance_bone);
            gate_issues.push(crate::gate::GateIssue::target(
                "com_drift",
                &sp.balance_bone,
                (sp.max_margin_m / 0.05).max(1.0),
                sp.max_margin_m * 100.0,
                sp.peak_frame,
                (sp.from_frame..=sp.to_frame).collect(),
                pos_at(sp.peak_frame, bi),
            ));
        }
        for sp in &kin.popping_spans {
            let bi = bone_idx_by_name(&sp.bone);
            gate_issues.push(crate::gate::GateIssue::target(
                "popping",
                &sp.bone,
                (sp.peak_delta_deg / 30.0).max(1.0),
                sp.peak_delta_deg,
                sp.peak_frame,
                (sp.from_frame..=sp.to_frame).collect(),
                pos_at(sp.peak_frame, bi),
            ));
        }
    }

    let mut rendered_crops: Vec<J> = Vec::new();
    if j["render_anomaly_crops"] == J::Bool(true)
        && j["model"] != J::Null
        && !gate_issues.is_empty()
    {
        let crop_limit = j["anomaly_crop_limit"].opt_u(3).unwrap_or(3).clamp(1, 8);
        let crop_size = j["anomaly_crop_size"].opt_u(384).unwrap_or(384).clamp(128, 1024);
        let base_dir = if let Ok(cd) = j["anomaly_crop_dir"].s() {
            std::path::PathBuf::from(cd)
        } else {
            Path::new(j["model"].s()?)
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."))
                .join("anomaly_crops")
        };
        std::fs::create_dir_all(&base_dir)?;

        let mut order: Vec<usize> = (0..gate_issues.len())
            .filter(|&i| gate_issues[i].focus_pos.is_some())
            .collect();
        order.sort_by(|&ia, &ib| {
            gate_issues[ib]
                .severity
                .total_cmp(&gate_issues[ia].severity)
                .then_with(|| gate_issues[ib].max_val.abs().total_cmp(&gate_issues[ia].max_val.abs()))
        });
        for (slot_idx, &gi) in order.iter().take(crop_limit).enumerate() {
            let pf = gate_issues[gi].peak_frame.min(worlds.len().saturating_sub(1));
            let focus = gate_issues[gi].focus_pos.unwrap();
            let front = facing(m, &worlds[pf], j).unwrap_or(V(0.0, 0.0, 1.0));
            let right = up_axis.cross(front);
            let right_u = if right.len() > 1e-6 {
                right.unit()
            } else {
                V(1.0, 0.0, 0.0)
            };
            let cam_dir = (front * 0.82 + right_u * 0.45 + up_axis * 0.30).unit();
            let span_m = ((gate_issues[gi].max_val.abs() / unit_scale_to_cm) * 6.0).clamp(0.42, 1.35);
            let eye = V::from(focus) + cam_dir * span_m;

            let mut crop_path = base_dir.join(format!("crop_{slot_idx}_f{pf}.png"));
            if crop_path.exists() {
                let mut rev = 1usize;
                loop {
                    let cand_p = base_dir.join(format!("crop_{slot_idx}_f{pf}_{rev}.png"));
                    if !cand_p.exists() {
                        crop_path = cand_p;
                        break;
                    }
                    rev += 1;
                }
            }
            let crop_path_s = crop_path.to_string_lossy().replace('\\', "/");
            let mut crop_job = obj([
                ("op", st("shot")),
                ("model", j["model"].clone()),
                ("fps", J::Num(fps)),
                ("frame", num(pf)),
                ("width", num(crop_size)),
                ("height", num(crop_size)),
                ("quality", st("fast")),
                ("appearance", st("material")),
                ("floor", J::Bool(false)),
                ("output", st(&crop_path_s)),
                (
                    "camera",
                    obj([
                        ("pos", nums(eye.a())),
                        ("target", nums(focus)),
                        ("up", nums(up_axis.a())),
                        ("fov_deg", J::Num(32.0)),
                    ]),
                ),
            ]);
            if j["clip"] != J::Null {
                crop_job["clip"] = j["clip"].clone();
            }
            crate::shot::execute(&crop_job, load)?;
            let short_name = crop_path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| crop_path_s.clone());
            gate_issues[gi].crop = Some(crop_path_s.clone());
            rendered_crops.push(obj([
                ("metric", st(&gate_issues[gi].metric)),
                ("target", st(&gate_issues[gi].target)),
                ("frame", num(pf)),
                ("focus_pos", nums(crate::gate::round1_pos(focus))),
                ("file", st(&crop_path_s)),
                ("name", st(&short_name)),
            ]));
        }
    }

    if gate_mode {
        let mut issues = gate_issues;
        let has_measured_warn_or_fail = results.obj().ok().is_some_and(|map| {
            map.values()
                .any(|entry| matches!(entry["status"].s().ok(), Some("warn" | "fail")))
        });
        let mut gate_overall = if effective_overall == "fail" || has_fall {
            "fail"
        } else if has_measured_warn_or_fail || !issues.is_empty() {
            "warn"
        } else {
            "pass"
        };

        if j["framing_qa"] == J::Bool(true) || j["camera"] != J::Null || j["camera_keys"] != J::Null
        {
            let mut fj = j.clone();
            if let J::Obj(map) = &mut fj {
                if !map.contains_key("start_frame") {
                    map.insert("start_frame".into(), num(0));
                }
                if !map.contains_key("end_frame") {
                    map.insert("end_frame".into(), num(n.saturating_sub(1)));
                }
            }
            let clock = crate::vfx::Clock::from_job(&fj)?;
            let (w_f, h_f) = crate::shot::dimensions(&fj)?;
            let mut tl = crate::shot_beats::Timeline::new(&fj, m)?;
            tl.set_fps(m, fps);
            let actor_ref: [(&Model, &crate::shot_beats::Timeline); 1] = [(m, &tl)];
            let mut lo = [f64::INFINITY; 3];
            let mut hi = [f64::NEG_INFINITY; 3];
            for mesh in &m.meshes {
                for p in mesh.skin(&rest) {
                    tl.bounds(p, &mut lo, &mut hi);
                }
            }
            let (lo_v, hi_v) = (V::from(lo), V::from(hi));
            let mut samples = Vec::with_capacity(n);
            for f in 0..n {
                let sim_t = clock.at(f as f64 / fps);
                let (ws, ps) = tl.at(m, sim_t);
                let subj = crate::shot::SubjectFrame::from_actor(m, &ws, ps, lo_v, hi_v, None);
                let view = crate::shot::evaluate_camera(
                    &fj,
                    f as f64,
                    fps,
                    &subj,
                    V::default(),
                    w_f,
                    h_f,
                )?;
                samples.push(crate::framing::FrameCameraSample {
                    frame: f,
                    view,
                    cut_before: false,
                });
            }
            let floor_y = if fj["floor"] == J::Bool(true) || fj["floor_y"] != J::Null {
                Some(fj["floor_y"].opt_f(lo[1])?)
            } else {
                None
            };
            let fqa = crate::framing::analyze_shot(&actor_ref, &samples, fps, &clock, floor_y, &fj)?;
            let f_status = fqa["status"].s().unwrap_or("PASS");
            if f_status.eq_ignore_ascii_case("fail") {
                gate_overall = "fail";
            } else if f_status.eq_ignore_ascii_case("warn") && gate_overall == "pass" {
                gate_overall = "warn";
            }
            if let Ok(items) = fqa["failures"].items() {
                for item in items {
                    let metric = item["metric"].s().unwrap_or("framing");
                    let target = item["target"].s().unwrap_or("camera");
                    let pk_f = item["peak_frame"].u().unwrap_or(0);
                    let max_val = item["max_val"].f().unwrap_or(0.0);
                    let focus = item["focus_pos"].numbers::<3>().ok();
                    issues.push(crate::gate::GateIssue::target(
                        metric,
                        target,
                        if f_status.eq_ignore_ascii_case("fail") {
                            50.0 + max_val
                        } else {
                            10.0 + max_val
                        },
                        max_val,
                        pk_f,
                        vec![pk_f],
                        focus,
                    ));
                }
            }
        }

        if let Some(reg) = crate::ext::current() {
            for hook in reg.gate_hooks() {
                for ev in hook.evaluate(m, j, fps, n)? {
                    if let Some(issue) = ev.issue {
                        if !matches!(gate_overall, "fail")
                            && matches!(
                                issue.metric.as_str(),
                                "fsi_instability" | "cosmos_error" | "crowd_error"
                            )
                        {
                            gate_overall = "fail";
                        }
                        issues.push(issue);
                    }
                }
            }
        }

        if !issues.is_empty() && gate_overall == "pass" {
            gate_overall = "warn";
        }
        return Ok(crate::gate::build_gate_report(
            gate_overall,
            [0, n.saturating_sub(1)],
            issues,
            crate::gate::max_issues(j),
        ));
    }
    // allow_fall: never suggest "fixing" the intended loss of balance.
    patches.extend(
        dyn_out
            .suggested_patches
            .into_iter()
            .filter(|p| !(allow_fall && p["issue"] == J::Str("com_support_drift".into()))),
    );
    let mut out = obj([
        ("status", st(effective_overall)),
        ("suggested_patches", arr(patches)),
        ("warnings", arr(warnings)),
        ("measured_metrics", num(known.len())),
        ("score_measured_100", {
            let ratings: Vec<_> = results
                .obj()?
                .values()
                .filter_map(|x| match x["status"].s().ok()? {
                    "pass" => Some(1.),
                    "warn" => Some(0.5),
                    "fail" => Some(0.),
                    _ => None,
                })
                .collect();
            if ratings.is_empty() {
                J::Null
            } else {
                J::Num(100. * ratings.iter().sum::<f64>() / ratings.len() as f64)
            }
        }),
        ("clip", j["clip"].clone()),
        ("frames", num(n)),
        ("duration_s", J::Num(clip.duration)),
        ("metrics", results),
        ("detail", detail),
        ("arc_metrics", dyn_out.arc_metrics_json),
        ("dynamics", dyn_out.dynamics_json),
        (
            "apparel_method",
            st(if surfaces.is_empty() {
                "animated body capsules"
            } else if collisions.is_empty() {
                "closed animated triangle mesh, ray parity and nearest surface"
            } else {
                "closed triangle surfaces and body capsules"
            }),
        ),
    ]);
    if j["framing_qa"] == J::Bool(true) || j["camera"] != J::Null || j["camera_keys"] != J::Null {
        let mut fj = j.clone();
        if let J::Obj(map) = &mut fj {
            if !map.contains_key("start_frame") {
                map.insert("start_frame".into(), num(0));
            }
            if !map.contains_key("end_frame") {
                map.insert("end_frame".into(), num(n.saturating_sub(1)));
            }
        }
        let clock = crate::vfx::Clock::from_job(&fj)?;
        let (w_f, h_f) = crate::shot::dimensions(&fj)?;
        let mut tl = crate::shot_beats::Timeline::new(&fj, m)?;
        tl.set_fps(m, fps);
        let model_arc = std::sync::Arc::new(Model {
            deps: m.deps.clone(),
            doc: m.doc.clone(),
            bin: Vec::new(),
            names: m.names.clone(),
            parent: m.parent.clone(),
            order: m.order.clone(),
            rest: m.rest.clone(),
            meshes: Vec::new(),
        });
        let _ = model_arc;
        // Project via a zero-copy sample of views when m is already loaded:
        let actor_ref: [(&Model, &crate::shot_beats::Timeline); 1] = [(m, &tl)];
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        let world_rest = m.world(&m.rest);
        for mesh in &m.meshes {
            for p in mesh.skin(&world_rest) {
                tl.bounds(p, &mut lo, &mut hi);
            }
        }
        let lo_v = V::from(lo);
        let hi_v = V::from(hi);
        let mut samples = Vec::with_capacity(n);
        for f in 0..n {
            let sim_t = clock.at(f as f64 / fps);
            let (ws, ps) = tl.at(m, sim_t);
            let subj = crate::shot::SubjectFrame::from_actor(m, &ws, ps, lo_v, hi_v, None);
            let view =
                crate::shot::evaluate_camera(&fj, f as f64, fps, &subj, V::default(), w_f, h_f)?;
            samples.push(crate::framing::FrameCameraSample {
                frame: f,
                view,
                cut_before: false,
            });
        }
        let floor_y = if fj["floor"] == J::Bool(true) || fj["floor_y"] != J::Null {
            Some(fj["floor_y"].opt_f(lo[1])?)
        } else {
            None
        };
        out["framing_qa"] =
            crate::framing::analyze_shot(&actor_ref, &samples, fps, &clock, floor_y, &fj)?;
    }
    if col_cfg.enabled || !mesh_pen_aggs.is_empty() {
        out["mesh_penetrations"] = arr(mesh_pen_aggs.iter().map(|p| {
            obj([
                ("pair", st(&p.label)),
                ("frame_ranges", st(&crate::gate::merge_frames(&p.frames))),
                ("max_depth_cm", J::Num(crate::gate::round1(p.max_depth_cm))),
                ("peak_frame", num(p.peak_frame)),
                (
                    "focus_pos",
                    nums(crate::gate::round1_pos(p.focus_pos)),
                ),
                ("move", st(&p.mover)),
                ("escape_vector_cm", nums(crate::gate::round1_pos(p.escape_cm))),
            ])
        }));
    }
    if !grip_summaries.is_empty() {
        out["grip_checks"] = arr(grip_summaries
            .iter()
            .map(crate::grip_qa::GripConstraintSummary::to_json));
    }
    if let Some(reg) = crate::ext::current() {
        let mut events = Vec::new();
        for hook in reg.gate_hooks() {
            for ev in hook.evaluate(m, j, fps, n)? {
                if let Some(s) = ev.summary {
                    events.push(s);
                }
                if let Some(issue) = ev.issue
                    && out["status"].s().ok() == Some("pass")
                {
                    out["status"] = st("warn");
                    let _ = issue;
                }
            }
        }
        if !events.is_empty() {
            out["physics_events"] = arr(events);
        }
    }
    if !rendered_crops.is_empty() {
        out["anomaly_crops"] = arr(rendered_crops);
    }
    Ok(out)
}
pub fn diff(m: &Model, j: &J) -> R<J> {
    let cs = j["clips"].items()?;
    if !(2..=16).contains(&cs.len()) {
        return fail("diff needs a reference and 1..15 comparison clips");
    }
    let takes = Take::many(m, cs, Path::new(j["model"].s()?))?;
    if cs.len() == 2 {
        return diff_pair(m, j, &takes[0], &takes[1]);
    }
    let mut comparisons = vec![];
    for (i, t) in takes.iter().enumerate().skip(1) {
        let mut row = diff_pair(m, j, &takes[0], t)?;
        row["candidate"] = cs[i].clone();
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
    if end > 36000 {
        return fail("diff exceeds frame budget");
    }
    let ids = joints(m);
    let rest = m.world(&m.rest);
    let marks = j["markers"]
        .list()?
        .iter()
        .map(|k| marker(m, k, &rest))
        .collect::<R<Vec<_>>>()?;
    let mut bones = vec![(0., Peak::default()); ids.len()];
    let mut paths = vec![(0., Peak::default()); marks.len()];
    let mut highest = [Peak::default(), Peak::default()];
    let mut prev = [None, None];
    let unit = j["meters_per_unit"].opt_f(1.)?;
    let gate_mode = crate::gate::is_gate(j);
    let mut gate_bones: Vec<(usize, Vec<usize>, Peak, [f64; 3])> = ids
        .iter()
        .map(|&id| (id, Vec::new(), Peak::default(), [0.0; 3]))
        .collect();
    let mut gate_marks: Vec<((usize, V), Vec<usize>, Peak, [f64; 3])> = marks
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
            if gate_mode && angle > 5.0 {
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
            if gate_mode && d > 5.0 {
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
                if pk.value > 25.0 {
                    status = "fail";
                } else if status == "pass" {
                    status = "warn";
                }
                issues.push(crate::gate::GateIssue::target(
                    "pose_diff_deg",
                    &m.names[id],
                    pk.value / 5.0,
                    pk.value,
                    pk.frame,
                    frames,
                    Some(pos),
                ));
            }
        }
        for (mk, frames, pk, pos) in gate_marks {
            if !frames.is_empty() {
                if pk.value > 15.0 {
                    status = "fail";
                } else if status == "pass" {
                    status = "warn";
                }
                issues.push(crate::gate::GateIssue::target(
                    "marker_diff_cm",
                    &m.names[mk.0],
                    pk.value / 5.0,
                    pk.value,
                    pk.frame,
                    frames,
                    Some(pos),
                ));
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
) -> (f64, Option<(f64, [f64; 3], usize)>, Option<f64>, Vec<(usize, f64, [f64; 3])>) {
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
            if collect_worst
                && fpen > 0.0
                && worst_floor.is_none_or(|(best, _, _)| fpen > best)
            {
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

#[allow(clippy::too_many_arguments)]
fn rate_metrics(
    j: &J,
    cfg: &J,
    thresholds: &J,
    fps: f64,
    duration: f64,
    known: &BTreeSet<&str>,
    peaks: &BTreeMap<&str, Peak>,
    peak_bones: &BTreeMap<&str, (f64, usize)>,
    worst_limit: (f64, usize),
    worst_length: (f64, usize, V),
    floor: f64,
    expected: Option<usize>,
    game: Option<f64>,
) -> R<(&'static str, J, Vec<J>)> {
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
    ] {
        if name.starts_with("silhouette_") && !known.contains(name)
            || name == "bone_dir_error_deg" && j["tracks"] == J::Null
            || name == "reproj_error_px" && j["views2d"] == J::Null
        {
            continue;
        }
        let rule = &thresholds[name];
        let mut entry = if known.contains(name) {
            peaks[name].report()
        } else {
            obj([("value", J::Null)])
        };
        let status = if name == "tell_hold_frames" && cfg["tell_frames"].u().ok() == Some(0) {
            entry["reason"] = st("the authored game timing has zero anticipation frames");
            "not_applicable"
        } else if !known.contains(name) {
            "unmeasured"
        } else if *rule == J::Null {
            "unrated"
        } else {
            let x = peaks[name].value;
            let warn = rule["warn"].f()?;
            let fail = rule["fail"].f()?;
            let min = rule["direction"].s().unwrap_or("max") == "min";
            if (min && fail > warn) || (!min && fail < warn) {
                return crate::fail("inverted threshold bounds");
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
        if status == "fail" {
            overall = "fail"
        } else if status != "pass" && status != "not_applicable" && overall == "pass" {
            overall = "warn"
        }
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
                "joint_limit_excess_deg" => Some((
                    "retarget",
                    "clamp_limits",
                    J::Bool(true),
                    format!(
                        "Clamp rest-relative angle on #{} at frame {frame}",
                        worst_limit.1
                    ),
                )),
                "apparel_penetration_cm" => Some((
                    "retarget",
                    "resolve_apparel",
                    J::Bool(true),
                    format!("Push apparel outside the configured body at frame {frame}"),
                )),
                "jitter_m_s2" => Some((
                    "retarget",
                    "rotation_sigma",
                    J::Num(1.5),
                    format!("Smooth rotation around acceleration peak at frame {frame}"),
                )),
                "foot_slide_cm" => Some((
                    "contact-detect",
                    "mode",
                    st("plant_all"),
                    format!("Rebuild plant windows for slide at frame {frame}"),
                )),
                "floor_penetration_cm" => Some((
                    "retarget",
                    "config",
                    obj([("floor_y", J::Num(floor))]),
                    format!("Apply the measured floor height during retarget at frame {frame}"),
                )),
                "bone_length_change_pct" => Some((
                    "clip-edit",
                    "deltas",
                    arr([obj([
                        ("bone", st(&format!("#{}", worst_length.1))),
                        ("from_frame", num(frame)),
                        ("to_frame", num(frame)),
                        ("trans", nums(worst_length.2.a())),
                    ])]),
                    format!("Restore rest length at peak frame {frame}"),
                )),
                "duration_error_pct" | "hit_error_f" | "tell_hold_frames" => {
                    let end = game.unwrap_or(duration).max(3. / fps);
                    let hit = expected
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
