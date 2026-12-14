use crate::{J, Model, R, V, arr, fail, num, obj, read_config, st, tracks};
use std::path::Path;

fn keys(input: &J, allowed: &[&str]) -> R<()> {
    if let Some(key) = input.obj()?.keys().find(|k| !allowed.contains(&k.as_str())) {
        return fail(&format!("unknown beat-review field '{key}'"));
    }
    Ok(())
}

fn peak(values: impl IntoIterator<Item = f64>, first: usize) -> R<[J; 2]> {
    let mut best = None;
    for (i, value) in values.into_iter().enumerate() {
        if !value.is_finite() {
            return fail("non-finite motion measurement");
        }
        if best.is_none_or(|(_, max)| value > max) {
            best = Some((first + i, value));
        }
    }
    Ok(best.map_or([J::Null, J::Null], |(f, v)| [J::Num(v), num(f)]))
}

fn effects(dir: &Path, pair: &J, hit: usize, first: usize, last: usize) -> R<J> {
    let [base, effect] = pair.items()? else {
        return fail("vfx needs [base_dir,effect_dir]");
    };
    let (a, b) = (dir.join(base.s()?), dir.join(effect.s()?));
    if !a.is_dir() || !b.is_dir() {
        return fail("vfx needs paired rgb_NNNN.png directories");
    }
    let report = super::vfx_review::review(&a, &b)?;
    let rows = report["rows"]
        .items()?
        .iter()
        .map(J::items)
        .collect::<R<Vec<_>>>()?;
    let (lo, hi) = (rows[0][0].u()?, rows[rows.len() - 1][0].u()?);
    if lo < first || hi > last || !(lo..=hi).contains(&hit) {
        return fail("vfx frames must lie inside range and include hit_f");
    }
    // Use the same coverage threshold as vfx-review. Sub-threshold decoder noise is not an onset.
    let mut visible = rows
        .iter()
        .filter(|r| r[2].f().is_ok_and(|v| v > 0.))
        .peekable();
    let onset = visible.peek().map_or(J::Null, |r| r[0].clone());
    let mut peak: Option<&[J]> = None;
    let mut end = J::Null;
    for row in visible {
        if peak.is_none_or(|best| row[1].f().unwrap() > best[1].f().unwrap()) {
            peak = Some(row);
        }
        end = row[0].clone();
    }
    let (peak_f, delta, coverage) = if let Some(row) = peak {
        (
            row[0].clone(),
            J::Num(row[0].f()? - hit as f64),
            row[2].clone(),
        )
    } else {
        (J::Null, J::Null, J::Null)
    };
    Ok(obj([
        ("frames", arr([num(lo), num(hi)])),
        ("visible_f", arr([onset, end])),
        ("peak_f", peak_f),
        ("peak_minus_hit_f", delta),
        ("cover_at_peak", coverage),
        ("cover_at_hit", rows[hit - lo][2].clone()),
    ]))
}

struct Scene<'a> {
    dir: &'a Path,
    model: Model,
    fps: f64,
    scale: f64,
    eye: V,
    pin: Option<usize>,
}

impl Scene<'_> {
    fn measure(&self, beat: &J) -> R<J> {
        keys(
            beat,
            &["clip", "range", "hit_f", "track", "plants", "flight", "vfx"],
        )?;
        let clip = self.model.clip(beat["clip"].s()?)?;
        let [start, end] = beat["range"].items()? else {
            return fail("range needs [first,last]");
        };
        let (first, last, hit) = (start.u()?, end.u()?, beat["hit_f"].u()?);
        if first >= last
            || last - first >= 36000
            || last > (clip.duration * self.fps).round() as usize
            || !(first..=last).contains(&hit)
        {
            return fail("need 2..36000 consecutive frames within clip, including hit_f");
        }
        let bones = beat["track"].items()?;
        if bones.is_empty() || bones.len() > 128 {
            return fail("track needs 1..128 bones");
        }
        let ids = bones
            .iter()
            .map(|b| self.model.id(b.s()?))
            .collect::<R<Vec<_>>>()?;
        let mut paths: Vec<_> = ids
            .iter()
            .map(|_| Vec::with_capacity(last - first + 1))
            .collect();
        for f in first..=last {
            let world = self
                .model
                .world(&clip.pose(&self.model, f as f64 / self.fps));
            let origin = self.pin.map_or(V::default(), |id| {
                let V(x, _, z) = world[id].1;
                V(x, 0., z)
            });
            for (path, &id) in paths.iter_mut().zip(&ids) {
                path.push((world[id].1 - origin) * self.scale);
            }
        }
        let mut tracks = vec![];
        for (bone, p) in bones.iter().zip(&paths) {
            let steps = || p.windows(2).map(|w| w[1] - w[0]);
            let [speed, sf] = peak(steps().map(|v| v.len() * self.fps), first + 1)?;
            let [accel, af] = peak(
                p.windows(3)
                    .map(|w| ((w[2] - w[1]) - (w[1] - w[0])).len() * self.fps.powi(2)),
                first + 1,
            )?;
            let distance = steps().map(V::len).sum::<f64>();
            let projected = steps().map(|v| v.cross(self.eye).len()).sum::<f64>();
            tracks.push(arr([
                bone.clone(),
                J::Num(distance),
                J::Num(projected),
                speed,
                sf,
                accel,
                af,
            ]));
        }
        let mut out = obj([
            ("clip", beat["clip"].clone()),
            ("hit_f", num(hit)),
            ("range", beat["range"].clone()),
            ("tracks", arr(tracks)),
        ]);
        let span = |b: &J, a: &J, z: &J| -> R<(&[V], usize)> {
            let id = bones
                .iter()
                .position(|n| n == b)
                .ok_or_else(|| format!("include {} in track", b.dump()))?;
            let (a, z) = (a.u()?, z.u()?);
            if a < first || a >= z || z > last {
                return fail("invalid plant or flight interval within range");
            }
            Ok((&paths[id][a - first..=z - first], a))
        };
        for plant in beat["plants"].list()? {
            let [b, a, z] = plant.items()? else {
                return fail("plant needs [bone,first,last]");
            };
            let (p, f) = span(b, a, z)?;
            let [slip, sf] = peak(p.iter().map(|v| (*v - p[0]).cross(V::Y).len() * 100.), f)?;
            let [lift, lf] = peak(p.iter().map(|v| (v.1 - p[0].1).abs() * 100.), f)?;
            out["plants"].push(arr([b.clone(), a.clone(), z.clone(), slip, sf, lift, lf]))?;
        }
        if beat["flight"] != J::Null {
            let [b, a, z, g] = beat["flight"].items()? else {
                return fail("flight needs [bone,first,last,gravity_m_s2]");
            };
            let (p, f) = span(b, a, z)?;
            let g = g.f()?;
            if p.len() < 3 || g <= 0. {
                return fail("flight needs an interior frame and positive gravity");
            }
            let n = p.len() - 1;
            let duration = n as f64 / self.fps;
            // Eliminate initial velocity with the measured endpoints, including unequal landing height.
            let [err, ef] = peak(
                p.iter().enumerate().map(|(i, &point)| {
                    let t = i as f64 / self.fps;
                    let expected = p[0].lerp(p[n], i as f64 / n as f64)
                        + V::Y * (0.5 * g * t * (duration - t));
                    (point - expected).len() * 100.
                }),
                f,
            )?;
            out["flight"] = obj([
                ("bone", b.clone()),
                ("range", arr([a.clone(), z.clone()])),
                ("gravity_m_s2", J::Num(g)),
                ("max_error_cm", err),
                ("at_f", ef),
            ]);
        }
        if beat["vfx"] != J::Null {
            out["vfx"] = effects(self.dir, &beat["vfx"], hit, first, last)?;
        }
        Ok(out)
    }
}

pub(super) fn report(path: &Path) -> R<J> {
    let j = read_config(path)?;
    keys(
        &j,
        &[
            "model",
            "fps",
            "meters_per_unit",
            "view_deg",
            "beats",
            "pin_xz",
        ],
    )?;
    let dir = path.parent().unwrap_or(Path::new("."));
    let [yaw, pitch] = j["view_deg"].numbers()?;
    let (sy, cy) = yaw.to_radians().sin_cos();
    let (sp, cp) = pitch.to_radians().sin_cos();
    let scale = j["meters_per_unit"].f()?;
    let beats = j["beats"].items()?;
    if scale <= 0. || beats.is_empty() {
        return fail("need positive meters_per_unit and nonempty beats");
    }
    let model = Model::rig(&dir.join(j["model"].s()?))?;
    let scene = Scene {
        dir,
        pin: match &j["pin_xz"] {
            J::Null => None,
            bone => Some(model.id(bone.s()?)?),
        },
        model,
        fps: tracks::rate(&j["fps"], 60.)?,
        scale,
        eye: V(sy * cp, sp, cy * cp),
    };
    let mut rows = vec![];
    for (i, b) in beats.iter().enumerate() {
        rows.push(scene.measure(b).map_err(|e| format!("beats[{i}]: {e}"))?);
    }
    let mut out = obj([
        ("fps", J::Num(scene.fps)),
        ("space", st("model")),
        ("meters_per_unit", J::Num(scale)),
        ("view_deg", j["view_deg"].clone()),
        (
            "track_cols",
            arr([
                "bone",
                "path_m",
                "projected_m",
                "peak_mps",
                "speed_f",
                "peak_mps2",
                "accel_f",
            ]
            .map(st)),
        ),
        ("beats", arr(rows)),
    ]);
    if scene.pin.is_some() {
        out["pin_xz"] = j["pin_xz"].clone();
    }
    if beats.iter().any(|b| b["plants"] != J::Null) {
        out["plant_cols"] =
            arr(["bone", "first", "last", "xz_cm", "xz_f", "abs_y_cm", "y_f"].map(st));
    }
    Ok(out)
}
