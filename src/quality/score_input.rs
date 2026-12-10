use super::{Bodies, Capsules, Fidelity, apparel, joints, load_thresholds, marker};
use crate::{R, fail, json::*, math::*, model::*, tracks::rate};
use std::collections::{BTreeMap, BTreeSet};

pub(super) struct Warns {
    pub(super) jitter: f64,
    pub(super) foot_slide: f64,
    pub(super) bone_length: f64,
    pub(super) joint_limit: f64,
    pub(super) floor_pen: f64,
    pub(super) apparel_pen: f64,
    pub(super) reproj: f64,
    pub(super) bone_dir: f64,
}

pub(super) struct Foot {
    pub(super) id: usize,
    pub(super) mask: Vec<bool>,
    pub(super) spans: Vec<usize>,
}

pub(super) struct Setup {
    pub(super) gate_mode: bool,
    pub(super) thresholds: J,
    pub(super) warn: Warns,
    pub(super) clip: Clip,
    pub(super) cfg: J,
    pub(super) allow_fall: bool,
    /// Interpenetration is the intended performance (stab, face buried in hands): pairs stay
    /// listed in `mesh_penetrations` but are not rated and get no issues or patches.
    pub(super) allow_penetration: bool,
    allow_bone_stretch: Vec<String>,
    pub(super) fps: f64,
    pub(super) n: usize,
    pub(super) units: f64,
    pub(super) rest: World,
    pub(super) base: World,
    pub(super) ids: Vec<usize>,
    pub(super) fidelity: Option<Fidelity>,
    pub(super) silhouette: Option<crate::silhouette::Reference>,
    pub(super) frame_parts: bool,
    pub(super) labels: Vec<Vec<u8>>,
    pub(super) rig: crate::rig::HumanoidRigMap,
    pub(super) skin_set: BTreeSet<usize>,
    pub(super) pelvis_subtree: BTreeSet<usize>,
    pub(super) up_axis: V,
    pub(super) unit_scale_to_cm: f64,
    pub(super) warnings: Vec<J>,
    pub(super) feet: Vec<Foot>,
    pub(super) limits: Vec<(usize, f64, f64)>,
    pub(super) collisions: Capsules,
    pub(super) surfaces: Bodies,
    pub(super) event: Option<(usize, V)>,
    pub(super) dyn_markers: Vec<(String, usize, V)>,
    pub(super) floor: f64,
    pub(super) expected: Option<usize>,
    pub(super) game: Option<f64>,
    pub(super) event_window: [f64; 2],
}

impl Setup {
    pub(super) fn read(m: &Model, j: &J) -> R<Self> {
        let gate_mode = crate::gate::is_gate(j);
        let mut thresholds = load_thresholds(j)?;
        // Detections the bundled table leaves unrated: judged by a built-in bound only where the
        // gate judged them (mesh penetration also when the request sets mesh_penetration); a
        // request entry for the key, null included, wins.
        for (metric, fails) in [
            ("mesh_penetration_cm", true),
            ("fall", true),
            ("popping", false),
            ("floating", false),
            ("com_drift", false),
        ] {
            let built_in =
                gate_mode || metric == "mesh_penetration_cm" && j["mesh_penetration"] != J::Null;
            if built_in && !thresholds.obj()?.contains_key(metric) {
                let mut bound = obj([("warn", J::Num(0.)), ("direction", st("max"))]);
                if fails {
                    bound["fail"] = J::Num(0.);
                }
                thresholds[metric] = bound;
            }
        }
        // per-frame gate records start above a metric's warn bound; an unrated metric records none
        let warn_of = |metric: &str| thresholds[metric]["warn"].opt_f(f64::INFINITY);
        let warn = Warns {
            jitter: warn_of("jitter_m_s2")?,
            foot_slide: warn_of("foot_slide_cm")?,
            bone_length: warn_of("bone_length_change_pct")?,
            joint_limit: warn_of("joint_limit_excess_deg")?,
            floor_pen: warn_of("floor_penetration_cm")?,
            apparel_pen: warn_of("apparel_penetration_cm")?,
            reproj: warn_of("reproj_error_px")?,
            bone_dir: warn_of("bone_dir_error_deg")?,
        };
        let clip = m.clip(j["clip"].s()?)?;
        let mut cfg = clip.qa.clone();
        if cfg == J::Null {
            cfg = obj([])
        }
        if let J::Obj(overrides) = crate::input_doc(j, "config")? {
            for (k, v) in overrides {
                cfg[k.as_str()] = v
            }
        }
        let allow_fall = qa_flag(j, &cfg, "allow_fall")?;
        let allow_penetration = qa_flag(j, &cfg, "allow_penetration")?;
        let allow_bone_stretch = qa_opt(j, &cfg, "allow_bone_stretch")
            .list()?
            .iter()
            .map(|v| v.s().map(str::to_owned))
            .collect::<R<Vec<_>>>()?;
        let fps = rate(&j["fps"], 30.)?;
        let n = (clip.duration * fps).round() as usize + 1;
        // score keeps one world pose per frame; within the old 36001-frame cap it always fit
        if n > 36001 {
            crate::dynamics::check_track_size(
                "score (one world pose per frame)",
                n as f64,
                m.rest.len() * std::mem::size_of::<M>(),
                "lower fps",
            )?;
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
        let fidelity = Fidelity::read(m, j, n, fps)?;
        let silhouette = if j["video"] != J::Null {
            Some(crate::silhouette::Reference::read(j, n, fps, false)?)
        } else {
            None
        };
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
        let rig = crate::rig::HumanoidRigMap::resolve_for_job(m, j, &cfg)?;
        let skin_set: BTreeSet<usize> = ids.iter().copied().collect();
        let pelvis_subtree = pelvis_subtree(m, &rig);
        let up_axis = crate::rig::HumanoidRigMap::detect_up_axis(m, &rest, &rig);
        let unit_scale_to_cm = j["unit_scale_to_cm"].opt_f(100.0 * units)?;
        if unit_scale_to_cm <= 0.0 || !unit_scale_to_cm.is_finite() {
            return fail("positive unit_scale_to_cm required");
        }
        let mut warnings = vec![];
        if j["unit_scale_to_cm"] == J::Null
            && cfg["meters_per_unit"] == J::Null
            && !m.meshes.is_empty()
        {
            warnings.extend(unit_warning(m, &rest, up_axis));
        }
        let feet = read_feet(m, &cfg, &clip, &rig, n, fps, &mut warnings)?;
        let limits = read_limits(m, &cfg)?;
        let (collisions, surfaces) = apparel(m, &cfg)?;
        let event = if cfg["event_marker"] == J::Null {
            None
        } else {
            Some(marker(m, &cfg["event_marker"], &base)?)
        };
        let dyn_markers = read_markers(m, j, event, &base)?;
        let floor = if cfg["floor_y"] != J::Null {
            cfg["floor_y"].f()?
        } else {
            lowest_point(m, &rig, &base, up_axis)
        };
        let expected = cfg["hit_frame"].u().ok();
        let game = cfg["game_duration_s"].f().ok();
        let event_window = if cfg["event_range"] == J::Null {
            [0., (n - 1) as f64]
        } else {
            cfg["event_range"].numbers()?
        };
        Ok(Self {
            gate_mode,
            thresholds,
            warn,
            clip,
            cfg,
            allow_fall,
            allow_penetration,
            allow_bone_stretch,
            fps,
            n,
            units,
            rest,
            base,
            ids,
            fidelity,
            silhouette,
            frame_parts,
            labels,
            rig,
            skin_set,
            pelvis_subtree,
            up_axis,
            unit_scale_to_cm,
            warnings,
            feet,
            limits,
            collisions,
            surfaces,
            event,
            dyn_markers,
            floor,
            expected,
            game,
            event_window,
        })
    }

    /// A segment parent->child is exempt when either endpoint is listed (or "*").
    pub(super) fn stretch_allowed(&self, name: &str) -> bool {
        self.allow_bone_stretch
            .iter()
            .any(|a| a == "*" || a.eq_ignore_ascii_case(name))
    }
}

/// Directorial overrides: job-level value wins over `config`.
fn qa_opt(j: &J, cfg: &J, k: &str) -> J {
    if j[k] != J::Null {
        j[k].clone()
    } else {
        cfg[k].clone()
    }
}

fn qa_flag(j: &J, cfg: &J, k: &str) -> R<bool> {
    match qa_opt(j, cfg, k) {
        J::Null => Ok(false),
        v => v.flag(),
    }
}

fn pelvis_subtree(m: &Model, rig: &crate::rig::HumanoidRigMap) -> BTreeSet<usize> {
    if let Some(pelvis) = rig.pelvis {
        m.order
            .iter()
            .copied()
            .filter(|&id| {
                std::iter::successors(m.parent[id], |&p| m.parent[p]).any(|p| p == pelvis)
            })
            .collect()
    } else {
        BTreeSet::new()
    }
}

fn unit_warning(m: &Model, rest: &World, up_axis: V) -> Option<J> {
    let mut r_lo = f64::INFINITY;
    let mut r_hi = f64::NEG_INFINITY;
    for mesh in &m.meshes {
        for v in mesh.skin(rest) {
            let h = v.dot(up_axis);
            r_lo = r_lo.min(h);
            r_hi = r_hi.max(h);
        }
    }
    let span = r_hi - r_lo;
    (span.is_finite() && (span > 25.0 || (span > 1e-6 && span < 0.05))).then(|| {
        st(&format!(
            "Model bind height ({span:.4}) looks non-meter; consider setting unit_scale_to_cm (default 100.0)"
        ))
    })
}

fn read_feet(
    m: &Model,
    cfg: &J,
    clip: &Clip,
    rig: &crate::rig::HumanoidRigMap,
    n: usize,
    fps: f64,
    warnings: &mut Vec<J>,
) -> R<Vec<Foot>> {
    let mut feet = vec![];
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
                warnings.push(st(&format!(
                    "{} contact mask has {} frames, clip has {n}; using automatic contact detection",
                    foot["bone"].s()?,
                    mask.len()
                )));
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
        feet.push(Foot { id, mask, spans })
    }
    if feet.is_empty() && cfg["feet"].list()?.is_empty() {
        for id in rig.foot_nodes() {
            feet.push(Foot {
                id,
                mask: vec![],
                spans: vec![],
            });
        }
    }
    Ok(feet)
}

fn read_limits(m: &Model, cfg: &J) -> R<Vec<(usize, f64, f64)>> {
    let mut limits = vec![];
    for l in cfg["limits"].list()? {
        let lo = l["min_deg"].opt_f(0.)?;
        let hi = l["max_deg"].f()?;
        if lo > hi {
            return fail("invalid joint angle range");
        }
        limits.push((m.id(l["bone"].s()?)?, lo, hi))
    }
    Ok(limits)
}

fn read_markers(
    m: &Model,
    j: &J,
    event: Option<(usize, V)>,
    base: &World,
) -> R<Vec<(String, usize, V)>> {
    let mut dyn_markers = Vec::new();
    if j["markers"] != J::Null {
        let mut counts = BTreeMap::<String, usize>::new();
        for a in j["markers"].items()? {
            let (id, off) = marker(m, a, base)?;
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
    Ok(dyn_markers)
}

/// Floor = lowest of the frame-0 mesh and the initial foot/toe contact joints, so a
/// mesh that does not reach the feet (torso-only skin) cannot lift the floor plane.
fn lowest_point(m: &Model, rig: &crate::rig::HumanoidRigMap, base: &World, up_axis: V) -> f64 {
    let mut min_h = f64::INFINITY;
    for mesh in &m.meshes {
        for v in mesh.skin(base) {
            min_h = min_h.min(v.dot(up_axis));
        }
    }
    for id in rig.contact_nodes() {
        min_h = min_h.min(base[id].1.dot(up_axis));
    }
    if min_h.is_finite() { min_h } else { 0.0 }
}
