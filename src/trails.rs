use crate::{
    R, fail,
    json::*,
    math::V,
    model::{Model, World},
    quality::Fidelity,
    tracks::track,
};
use std::collections::{BTreeMap, BTreeSet};

fn anatomy(name: &str, animal: bool) -> Option<&'static str> {
    let n = name.to_ascii_lowercase();
    let has = |terms: &[&str]| terms.iter().any(|t| n.contains(t));
    if n.contains('+') {
        return Some(if has(&["ear", "eye"]) {
            "head"
        } else {
            "torso"
        });
    }
    if has(&["tail"]) {
        return Some("tail");
    }
    if n == "neck_base" {
        return Some("torso");
    }
    if let Some(left) = crate::model::side(name) {
        if has(&[
            "front", "fore", "arm", "hand", "wrist", "shoulder", "elbow", "finger",
        ]) {
            return Some(match (animal, left) {
                (true, true) => "front_left",
                (true, false) => "front_right",
                (false, true) => "arm.L",
                _ => "arm.R",
            });
        }
        if has(&[
            "back", "hind", "rear", "leg", "thigh", "calf", "shin", "foot", "ankle", "hip", "toe",
            "knee",
        ]) {
            return Some(match (animal, left) {
                (true, true) => "back_left",
                (true, false) => "back_right",
                (false, true) => "leg.L",
                _ => "leg.R",
            });
        }
    }
    if has(&["nose", "ear", "eye", "head", "neck", "jaw", "skull"]) {
        return Some("head");
    }
    has(&["pelvis", "spine", "chest", "back", "root", "hips"]).then_some("torso")
}

#[derive(Default)]
struct Metric {
    sum: f64,
    n: usize,
    peak: f64,
    frame: usize,
}
#[derive(Default)]
struct Motion {
    speed: f64,
    peak: usize,
    travel: f64,
    active: Option<(usize, usize)>,
}
impl Motion {
    fn step(&mut self, d: f64, f: usize, fps: f64) {
        self.travel += d;
        if d * fps > self.speed {
            self.speed = d * fps;
            self.peak = f
        }
        if d > 1e-9 {
            self.active.get_or_insert((f - 1, f)).1 = f
        }
    }
    fn json(&self, fps: f64) -> J {
        obj([
            ("peak_speed_frame", num(self.peak)),
            ("peak_speed_time_s", J::Num(self.peak as f64 / fps)),
            ("peak_speed_m_s", J::Num(self.speed)),
            ("travel_m", J::Num(self.travel)),
            (
                "active_window_s",
                self.active
                    .map_or(J::Null, |(a, b)| nums([a as f64 / fps, b as f64 / fps])),
            ),
        ])
    }
}
#[derive(Default)]
struct Part {
    ids: BTreeSet<usize>,
    metrics: [Metric; 2],
    current: [Option<f64>; 2],
    measured: usize,
    motion: Motion,
    source_peak: Option<(f64, usize)>,
    windows: Vec<J>,
    open: bool,
}
impl Part {
    fn record_window(
        &mut self,
        norm: Option<f64>,
        errors: [Option<f64>; 2],
        f: usize,
        src: f64,
        fps: f64,
    ) {
        if norm.is_some_and(|v| v > 1.) {
            if !self.open {
                self.windows.push(obj([
                    ("from_frame", num(f)),
                    ("from_s", J::Num(f as f64 / fps)),
                    ("source_from", J::Num(src)),
                ]))
            }
            let win = self.windows.last_mut().unwrap();
            win["to_frame"] = num(f);
            win["to_s"] = J::Num(f as f64 / fps);
            win["source_to"] = J::Num(src);
            for (key, e) in ["peak_px", "peak_deg"].into_iter().zip(errors) {
                if let Some(v) = e {
                    win[key] = J::Num(win[key].f().unwrap_or(0.).max(v))
                }
            }
            self.open = true
        } else {
            self.open = false
        }
    }
}
pub struct Analysis {
    markers: Vec<(usize, V, Option<V>, Motion)>,
    reference: Option<Fidelity>,
    parts: BTreeMap<String, Part>,
    members: Vec<Vec<String>>,
    anatomical: Vec<Option<&'static str>>,
    timeline_frames: Vec<f64>,
    prev: Vec<V>,
    units: f64,
    fps: f64,
    thresholds: [f64; 2],
    timeline: Option<Vec<J>>,
    worlds: Vec<World>,
    pub worst: Option<(f64, usize)>,
    heat: Vec<Option<f64>>,
}
impl Analysis {
    pub fn new(m: &Model, j: &J, count: usize, fps: f64, qa: &J, marks: &[(usize, V)]) -> R<Self> {
        let reference = Fidelity::read(m, j, count, fps)?;
        let units = j["meters_per_unit"].opt_f(
            qa["meters_per_unit"]
                .f()
                .ok()
                .or(reference.as_ref().and_then(|r| r.units))
                .unwrap_or(1.),
        )?;
        let thresholds = [
            j["error_threshold_px"].opt_f(6.)?,
            j["error_threshold_deg"].opt_f(15.)?,
        ];
        if units <= 0. || thresholds.iter().any(|v| *v <= 0.) {
            return fail("trail scale and error thresholds must be positive");
        }
        let mut ids: BTreeSet<_> = m
            .meshes
            .iter()
            .flat_map(|p| p.binds.iter().map(|b| b.0))
            .chain(marks.iter().map(|p| p.0))
            .collect();
        let mut keys = BTreeMap::new();
        if let Some(r) = &reference {
            for (id, key) in &r.joints {
                ids.insert(*id);
                keys.insert(*id, key.as_str());
            }
        }
        let animal = keys.values().any(|k| k.contains("front_left"))
            || ids.iter().any(|&i| {
                let n = m.names[i].to_lowercase();
                ["tail", "hind", "foreleg", "paw", "frontleg"]
                    .iter()
                    .any(|t| n.contains(t))
            });
        let mut parts = BTreeMap::<String, Part>::new();
        let mut anatomical = vec![None; m.names.len()];
        for id in ids {
            let name = keys
                .get(&id)
                .and_then(|k| anatomy(k, animal))
                .or_else(|| anatomy(&m.names[id], animal))
                .unwrap_or("torso");
            anatomical[id] = Some(name);
            parts.entry(name.into()).or_default().ids.insert(id);
        }
        if j["bone_groups"] != J::Null {
            for (name, bones) in j["bone_groups"].obj()? {
                for b in bones.items()? {
                    parts
                        .entry(name.clone())
                        .or_default()
                        .ids
                        .insert(m.id(b.s()?)?);
                }
            }
        }
        let mut members = vec![vec![]; m.names.len()];
        for (name, p) in &parts {
            for &id in &p.ids {
                members[id].push(name.clone())
            }
        }
        let timeline_frames = if reference.is_none() && j["timeline"] == J::Bool(true) {
            crate::quality::reference_frames(j, count, fps, fps, usize::MAX)?
        } else {
            vec![]
        };
        Ok(Self {
            anatomical,
            timeline_frames,
            markers: marks
                .iter()
                .map(|&(id, off)| (id, off, None, Motion::default()))
                .collect(),
            reference,
            parts,
            members,
            prev: vec![],
            units,
            fps,
            thresholds,
            timeline: (j["timeline"] == J::Bool(true)).then(Vec::new),
            worlds: Vec::with_capacity(count),
            worst: None,
            heat: vec![None; m.names.len()],
        })
    }
    pub fn frame(&mut self, f: usize, w: &World) -> R<()> {
        let src = self.reference.as_ref().map_or_else(
            || self.timeline_frames.get(f).copied().unwrap_or(f as f64),
            |r| r.frames[f],
        );
        let mut source_steps = BTreeMap::<usize, f64>::new();
        if let Some(r) = &self.reference {
            r.measure(f, w, |kind, _, _, id, e| {
                if !e.is_finite() {
                    return;
                }
                let k = usize::from(kind != "reproj_error_px");
                for name in &self.members[id] {
                    let p = self.parts.get_mut(name).unwrap();
                    let m = &mut p.metrics[k];
                    if m.n == 0 || e > m.peak {
                        m.peak = e;
                        m.frame = f
                    }
                    m.n += 1;
                    m.sum += e;
                    p.current[k] = Some(p.current[k].unwrap_or(0.).max(e));
                }
            })?;
            if f > 0 {
                let sources = (!r.tracks.is_empty())
                    .then_some(&r.tracks)
                    .into_iter()
                    .chain(r.views.iter().filter(|_| r.tracks.is_empty()).map(|v| &v.1));
                for tracks in sources {
                    for (id, key) in &r.joints {
                        if key.split('+').all(|s| tracks.contains_key(s)) {
                            let step = (track(tracks, key, src)?
                                - track(tracks, key, r.frames[f - 1])?)
                            .len();
                            if step.is_finite() {
                                let d = source_steps.entry(*id).or_default();
                                *d = d.max(step)
                            }
                        }
                    }
                }
            }
        }
        for (id, off, prev, motion) in &mut self.markers {
            let pos = w[*id].pt(*off);
            if let Some(old) = prev.replace(pos) {
                motion.step((pos - old).len() * self.units, f, self.fps)
            }
        }
        self.heat.fill(None);
        let mut worst = None;
        let mut maxima = [None::<f64>; 2];
        for (name, p) in &mut self.parts {
            if f > 0 {
                let d = p
                    .ids
                    .iter()
                    .map(|&i| (w[i].1 - self.prev[i]).len())
                    .fold(0., f64::max)
                    * self.units;
                p.motion.step(d, f, self.fps);
                if let Some(s) = p
                    .ids
                    .iter()
                    .filter_map(|i| source_steps.get(i))
                    .copied()
                    .reduce(f64::max)
                    && p.source_peak.is_none_or(|(v, _)| s > v)
                {
                    p.source_peak = Some((s, if s == 0. { 0 } else { f }))
                }
            }
            let errors = std::mem::take(&mut p.current);
            let mut norm = None::<f64>;
            for (k, e) in errors.iter().enumerate() {
                if let Some(v) = e {
                    maxima[k] = Some(maxima[k].unwrap_or(0.).max(*v));
                    norm = Some(norm.unwrap_or(0.).max(v / self.thresholds[k]));
                }
            }
            if let Some(value) = norm {
                p.measured += 1;
                for &id in &p.ids {
                    if self.anatomical[id].is_none_or(|n| n == name) {
                        self.heat[id] = Some(value)
                    }
                }
                if worst.as_ref().is_none_or(|(v, _)| value > *v) {
                    worst = Some((value, name.as_str()))
                }
            }
            p.record_window(norm, errors, f, src, self.fps);
        }
        if let Some((v, _)) = worst
            && self.worst.is_none_or(|(old, _)| v > old)
        {
            self.worst = Some((v, f))
        }
        if let Some(rows) = &mut self.timeline {
            let mut row = obj([
                ("frame", num(f)),
                ("time_s", J::Num(f as f64 / self.fps)),
                ("source_frame", J::Num(src)),
                ("worst_part", worst.map_or(J::Null, |(_, n)| st(n))),
            ]);
            for (k, v) in ["max_px", "max_deg"].into_iter().zip(maxima) {
                if let Some(v) = v {
                    row[k] = J::Num(v)
                }
            }
            rows.push(row)
        }
        self.prev.clear();
        self.prev.extend((0..self.members.len()).map(|i| w[i].1));
        self.worlds.push(w.clone());
        Ok(())
    }
    pub fn color(&self, id: usize) -> Option<[u8; 3]> {
        let n = self.heat[id]?;
        let yellow = V(250., 215., 60.);
        Some(
            if n <= 1. {
                V(60., 220., 95.).lerp(yellow, n)
            } else {
                yellow.lerp(V(245., 65., 65.), (n - 1.).min(1.))
            }
            .a()
            .map(|v| v.round() as u8),
        )
    }
    pub fn finish(self, m: &Model, j: &J, qa: &J, count: usize, result: &mut J) -> R<()> {
        let mut counts = BTreeMap::<String, usize>::new();
        let dyn_markers: Vec<_> = self
            .markers
            .iter()
            .map(|&(id, off, _, _)| {
                let base = m.names[id].clone();
                let c = counts.entry(base.clone()).or_insert(0);
                let label = if *c == 0 { base } else { format!("{base}#{c}") };
                *c += 1;
                (label, id, off)
            })
            .collect();
        let dyn_out = crate::dynamics::analyze(m, j, qa, &self.worlds, self.fps, &dyn_markers)?;
        let mut parts = obj([]);
        let mut scores = vec![];
        for (name, p) in self.parts {
            let mut r = p.motion.json(self.fps);
            r["bones"] = arr(p.ids.iter().map(|&i| st(&m.names[i])));
            r["samples"] = num(if self.reference.is_some() {
                p.measured
            } else {
                count
            });
            if let Some(reference) = &self.reference {
                let mut normalized = vec![];
                let mut worst = None;
                for (k, metric) in p.metrics.iter().enumerate() {
                    if metric.n > 0 {
                        let (unit, prefix) = if k == 0 {
                            ("reproj_px", "reproj")
                        } else {
                            ("dir_error_deg", "dir")
                        };
                        let mean = metric.sum / metric.n as f64;
                        r[&format!("mean_{unit}")] = J::Num(mean);
                        r[&format!("max_{unit}")] = J::Num(metric.peak);
                        for prefix in [prefix, "error"] {
                            let ratio = metric.peak / self.thresholds[k];
                            if prefix == "error" {
                                if worst.is_some_and(|v| v >= ratio) {
                                    continue;
                                }
                                worst = Some(ratio);
                            }
                            r[&format!("max_{prefix}_frame")] = num(metric.frame);
                            r[&format!("max_{prefix}_time_s")] =
                                J::Num(metric.frame as f64 / self.fps);
                            r[&format!("max_{prefix}_source_frame")] =
                                J::Num(reference.frames[metric.frame]);
                        }
                        normalized.push(mean / self.thresholds[k]);
                    }
                }
                if !normalized.is_empty() {
                    let accuracy =
                        100. / (1. + normalized.iter().sum::<f64>() / normalized.len() as f64);
                    r["accuracy_pct"] = J::Num(accuracy);
                    scores.push(accuracy)
                }
                if let Some((_, f)) = p
                    .source_peak
                    .or_else(|| (count == 1 && p.measured > 0).then_some((0., 0)))
                {
                    r["source_peak_speed_frame"] = J::Num(reference.frames[f]);
                    r["source_peak_speed_time_s"] =
                        J::Num(reference.frames[f] / reference.source_rate);
                    r["timing_delta_ms"] =
                        J::Num((p.motion.peak as f64 - f as f64) * 1000. / self.fps);
                }
                r["worst_windows"] = arr(p.windows);
            }
            parts[&name] = r
        }
        result["marker_kinematics"] = arr(self.markers.into_iter().map(|(id, _, _, motion)| {
            let mut row = motion.json(self.fps);
            row["bone"] = st(&m.names[id]);
            row
        }));
        result["parts"] = parts;
        result["overall_accuracy_pct"] = if scores.is_empty() {
            J::Null
        } else {
            J::Num(scores.iter().sum::<f64>() / scores.len() as f64)
        };
        if let Some(t) = self.timeline {
            result["timeline"] = arr(t)
        }
        result["arc_metrics"] = dyn_out.arc_metrics_json;
        result["dynamics"] = dyn_out.dynamics_json;
        if !dyn_out.suggested_patches.is_empty() {
            result["suggested_patches"] =
                arr(dyn_out.suggested_patches.into_iter().map(|(_, p)| p));
        }
        Ok(())
    }
}
pub fn hud(img: &mut crate::image::Image, result: &J) -> R<usize> {
    let mut rows: Vec<_> = result["parts"]
        .obj()?
        .iter()
        .filter_map(|(name, p)| Some((p["accuracy_pct"].f().ok()?, name, p)))
        .collect();
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    rows.truncate((img.h / 60).clamp(1, 4));
    let height = rows.len() * 14;
    let start = (img.h - height) * img.w * 3;
    for c in &mut img.rgb[start..] {
        *c /= 3
    }
    for (i, (score, name, p)) in rows.into_iter().enumerate() {
        let tag = match name.as_str() {
            "front_left" => "FL",
            "front_right" => "FR",
            "back_left" => "BL",
            "back_right" => "BR",
            s => s,
        };
        let mut label = format!("{tag} {score:.0}%");
        let (metric, time, unit) = if p["max_reproj_px"] != J::Null {
            ("max_reproj_px", "max_reproj_time_s", "px")
        } else {
            ("max_dir_error_deg", "max_dir_time_s", "deg")
        };
        let detail = format!(" {:.1}{unit}@{:.2}s", p[metric].f()?, p[time].f()?);
        let delta = p["timing_delta_ms"]
            .f()
            .ok()
            .map_or(String::new(), |v| format!(" ({v:+.0}ms)"));
        for field in [detail, delta] {
            if (label.chars().count() + field.len()) * 7 + 4 <= img.w {
                label.push_str(&field)
            } else {
                break;
            }
        }
        crate::text::sized(img, 2, img.h - height + i * 14, &label, 12)
    }
    Ok(height)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn anatomy_and_contiguous_error_windows() {
        assert_eq!(anatomy("LeftHand", true), Some("front_left"));
        assert_eq!(anatomy("RightFoot", false), Some("leg.R"));
        let mut part = Part::default();
        for (f, v) in [1., 2., 3., 1., 4.].into_iter().enumerate() {
            part.record_window(Some(v), [Some(v), None], f, 2. * f as f64, 8.);
        }
        assert_eq!(part.windows.len(), 2);
        assert_eq!(part.windows[0]["from_frame"].u().unwrap(), 1);
        assert_eq!(part.windows[0]["to_frame"].u().unwrap(), 2);
        assert_eq!(part.windows[0]["peak_px"].f().unwrap(), 3.);
        assert_eq!(part.windows[1]["source_from"].f().unwrap(), 8.);
    }
}
