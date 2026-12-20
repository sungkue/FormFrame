use super::Scene;
use crate::{R, fail, json::*, math::*, timeline::ease};
use std::{borrow::Cow, sync::Arc};
#[path = "direct_dynamics.rs"]
mod dynamics;
#[path = "direct_lut.rs"]
mod lut;
pub(super) use dynamics::physical_materials;
pub(super) use lut::Lut;

pub(crate) fn check(j: &J) -> R<()> {
    let d = &j["dof"];
    let keys = d["focus_keys"].list()?;
    if !keys.is_empty() {
        if ["focus_distance", "focus_actor", "focus_bone"]
            .iter()
            .any(|k| d[k] != J::Null)
            || j["coverage"] != J::Null
        {
            return fail("dof.focus_keys conflicts with fixed, actor or coverage focus");
        }
        for k in keys {
            ease(&k["ease"], 0.5)?;
        }
        for pair in keys.windows(2) {
            if pair[0]["frame"].u()? >= pair[1]["frame"].u()? {
                return fail("dof.focus_keys: frames must increase");
            }
        }
    }
    let dir = &j["direct"];
    camera_settings(j)?;
    if *dir == J::Null {
        return Ok(());
    }
    let n = j["actors"].list()?.len()
        + usize::from(j["model"] != J::Null || j["mesh_sequence"] != J::Null);
    for m in dir["motion"].list()? {
        let ids = selection(m, n)?;
        if m["t1"].f()? <= m["t0"].opt_f(0.)? {
            return fail("direct.motion requires t1 > t0");
        }
        let kind = m["kind"].s()?;
        let target = m["target"].u().ok();
        let avoid = m["avoid"].list()?;
        let aimed = matches!(kind, "magnet" | "snap");
        if (kind == "snap" && target.is_none())
            || (kind == "magnet" && (target.is_some() == (m["center"] != J::Null)))
            || (!aimed && target.is_some())
            || (kind != "snap" && m["face"] != J::Null)
            || (kind == "snap" && m["center"] != J::Null)
            || (aimed && (m["by"] != J::Null || m["distance_m"] != J::Null))
            || (!avoid.is_empty() && !aimed && kind != "move")
            || (m["clearance_m"] != J::Null && kind != "snap" && avoid.is_empty())
        {
            return fail(
                "direct.motion: snap needs target, magnet needs target or center; avoid applies to move, snap or magnet",
            );
        }
        for id in target.into_iter().map(Ok).chain(avoid.iter().map(J::u)) {
            let id = id?;
            if id >= n || ids.contains(&id) {
                return fail(
                    "direct.motion target and obstacles must be separate actors in the scene",
                );
            }
        }
        if matches!(kind, "move" | "rotate") && m["by"] == J::Null {
            return fail("direct.motion move/rotate requires by");
        }
        if m["distance_m"] != J::Null && (m["by"] != J::Null || matches!(kind, "move" | "rotate")) {
            return fail("direct.motion distance_m only applies to radial motion");
        }
        ease(&m["ease"], 0.5)?;
    }
    if physics(dir) {
        let p = &dir["physics"];
        let ids = selection(p, n)?;
        let surfaces = p["surfaces"].list()?;
        if !surfaces.is_empty() && surfaces.len() != ids.len() {
            return fail("direct.physics.surfaces requires one entry per selected actor");
        }
        for c in p["colliders"].list()? {
            dynamics::collider_bounds(c)?;
        }
        if p["substeps"] == num(0) {
            return fail("direct.physics.substeps must be positive");
        }
        if j["hitstops"] != J::Null || j["time_scale_keys"] != J::Null {
            return crate::fail_heal(
                "direct.physics uses a fixed output clock",
                None,
                "Remove time_scale_keys and hitstops. For 4x slow motion, render at 120 fps and play the frames at 30 fps.",
            );
        }
        if p["sphere_radius_m"] != J::Null && p["liquid_radius_m"] != J::Null {
            return fail("direct.physics: choose sphere_radius_m or liquid_radius_m, not both");
        }
        if p["sweep_static"] == J::Bool(true) && p["sphere_radius_m"] == J::Null {
            return fail("direct.physics.sweep_static requires sphere_radius_m");
        }
        if p["liquid_radius_m"] == J::Null
            && (p["cohesion"] != J::Null || p["viscosity"] != J::Null)
        {
            return fail("cohesion and viscosity require liquid_radius_m");
        }
    }
    Ok(())
}

fn physics(dir: &J) -> bool {
    !matches!(dir["physics"], J::Null | J::Bool(false))
}
fn selection(m: &J, n: usize) -> R<Vec<usize>> {
    if n == 0 {
        return fail("direct.motion and direct.physics require actors");
    }
    if m["actors"] == J::Null {
        return Ok((0..n).collect());
    }
    let mut ids = Vec::new();
    for v in m["actors"].items()? {
        let id = v.u()?;
        if id >= n || ids.contains(&id) {
            return fail(&format!(
                "direct: actor index {id} repeated or outside 0..{n}"
            ));
        }
        ids.push(id);
    }
    Ok(ids)
}

pub(crate) fn focus(keys: &[J], f: usize) -> R<f64> {
    let b = keys.partition_point(|k| k["frame"].u().is_ok_and(|n| n <= f));
    if b == 0 {
        return keys[0]["m"].f();
    }
    let a = &keys[b - 1];
    if b == keys.len() {
        return a["m"].f();
    }
    let frame = a["frame"].u()?;
    let t = (f - frame) as f64 / (keys[b]["frame"].u()? - frame) as f64;
    Ok(a["m"].f()? + (keys[b]["m"].f()? - a["m"].f()?) * ease(&a["ease"], t)?)
}

#[derive(Default)]
struct CameraSettings {
    gain: Option<f64>,
    shutter: Option<f64>,
    dof: bool,
    fov: Option<f64>,
}

fn camera_settings(j: &J) -> R<CameraSettings> {
    let c = &j["direct"]["camera"];
    let calibrated = crate::film::configured(c).is_some();
    if !calibrated && j["exposure"] != J::Bool(true) {
        return Ok(CameraSettings::default());
    }
    let exposure = c["exposure"] != J::Bool(false) && j["exposure"] != J::Bool(false);
    let blur = calibrated
        && c["motion_blur"] != J::Bool(false)
        && j["lens"] != J::Bool(false)
        && j["lens"]["motion_blur"] != J::Bool(false);
    let dof = c["dof"] == J::Bool(true);
    if exposure
        && (matches!(j["exposure"], J::Num(_))
            || crate::film::configured(&j["auto"]["exposure"]).is_some())
    {
        return fail(
            "direct.camera owns exposure; set direct.camera.exposure=false for manual or auto gain",
        );
    }
    if blur && !matches!(j["lens"]["motion_blur"], J::Null | J::Bool(true)) {
        return fail(
            "direct.camera owns lens.motion_blur; set direct.camera.motion_blur=false to detach it",
        );
    }
    if !exposure && j["exposure"] == J::Bool(true) {
        return fail("exposure:true conflicts with direct.camera.exposure:false");
    }
    if dof
        && (j["dof"] == J::Bool(false)
            || j["dof"]["aperture"] != J::Null
            || crate::film::configured(&j["coverage"]).is_some()
            || j["projection"].s().ok() == Some("ortho"))
    {
        return fail(
            "direct.camera.dof needs perspective and owns aperture; remove coverage, dof:false or dof.aperture",
        );
    }
    let fps = crate::tracks::rate(&j["fps"], 30.)?;
    let shutter = c["shutter_deg"].opt_f(180.)? / 360.;
    let gain = 2f64.powf(c["reference_ev100"].opt_f(10.)?) * shutter / fps
        * c["iso"].opt_f(100.)?
        / 100.
        / c["f_number"].opt_f(4.)?.powi(2);
    if exposure && !(1e-12..=1e12).contains(&gain) {
        return fail("direct.camera exposure gain outside 1e-12..1e12");
    }
    let fov = if c["focal_mm"] != J::Null {
        if j["camera"]["fov_deg"] != J::Null
            || j["fov_deg"] != J::Null
            || j["projection"].s().ok() == Some("ortho")
        {
            return fail(
                "direct.camera focal_mm conflicts with explicit FOV or orthographic projection",
            );
        }
        let fov = 2.
            * (c["sensor_h_mm"].opt_f(24.)? / (2. * c["focal_mm"].f()?))
                .atan()
                .to_degrees();
        if !(1.0..179.0).contains(&fov) {
            return fail("direct.camera vertical FOV outside 1..179");
        }
        Some(fov)
    } else if c["sensor_h_mm"] != J::Null && !dof {
        return fail("sensor_h_mm requires focal_mm or direct.camera.dof");
    } else {
        None
    };
    Ok(CameraSettings {
        gain: exposure.then_some(gain),
        shutter: blur.then_some(shutter),
        dof,
        fov,
    })
}

pub(super) fn camera(j: &J) -> R<Cow<'_, J>> {
    let camera = camera_settings(j)?;
    let mut out = Cow::Borrowed(j);
    if let Some(gain) = camera.gain {
        out.to_mut()["exposure"] = J::Num(gain);
    }
    if let Some(fov) = camera.fov {
        out.to_mut()["fov_deg"] = J::Num(fov);
    }
    for (block, field, value) in [
        ("lens", "motion_blur", camera.shutter),
        ("dof", "aperture", camera.dof.then_some(0.)),
    ] {
        if let Some(v) = value {
            let settings = &mut out.to_mut()[block];
            if !matches!(settings, J::Obj(_)) {
                *settings = obj([]);
            }
            settings[field] = J::Num(v);
        }
    }
    Ok(out)
}

// Fill before the look, so authored settings (including false and zero) always win.
pub(super) fn clarity(job: &mut Cow<'_, J>) -> R<()> {
    if job["render_profile"] != J::Null {
        if job["render_profile"].s()? != "cinematic" {
            return fail("render_profile must be cinematic");
        }
        // Keep the authored timeline, lighting and camera. A preset may still supply
        // the look but must not silently re-enable 4x the geometry samples.
        let j = job.to_mut();
        crate::film::fill(
            j,
            &obj([
                ("quality", st("high")),
                ("ssaa", num(1)),
                ("clarity", J::Bool(true)),
            ]),
        );
    }
    if job["clarity"] == J::Null || !job["clarity"].flag()? {
        return Ok(());
    }
    let j = job.to_mut();
    crate::film::fill(&mut j["grain"], &J::Bool(false));
    crate::film::fill(&mut j["chromatic_aberration"], &num(0));
    if let Ok(name) = j["look_preset"].s() {
        let lens = &crate::film::look_presets()[name]["defaults"]["lens"];
        if matches!(lens, J::Obj(_)) {
            let mut clean = obj([
                ("motion_blur", J::Bool(false)),
                ("edge_blur", num(0)),
                ("distortion", num(0)),
                ("anamorphic_streaks", num(0)),
                ("anamorphic_ghosts", num(0)),
                ("halation", num(0)),
            ]);
            if matches!(lens["grade"], J::Obj(_)) {
                clean["grade"] = obj([("black_lift", num(0))]);
            }
            crate::film::fill(&mut j["lens"], &clean);
        }
    }
    Ok(())
}

// Expand after preset merge so a boolean replaces the entire preset block.
pub(super) fn switches(job: &mut Cow<'_, J>) {
    for key in [
        "atmosphere",
        "grain",
        "vignette",
        "fog",
        "lens",
        "chromatic_aberration",
        "sharpen",
    ] {
        if job[key] == J::Bool(true) {
            job.to_mut()[key] = match key {
                "fog" => obj([
                    ("color", arr([num(180), num(180), num(180)])),
                    ("start", num(0)),
                    ("end", num(20)),
                ]),
                "lens" => obj([("motion_blur", J::Num(0.5))]),
                "chromatic_aberration" => num(1),
                "sharpen" => J::Num(0.5),
                _ => obj([]),
            };
        } else if matches!(key, "chromatic_aberration" | "sharpen") && job[key] == J::Bool(false) {
            job.to_mut()[key] = num(0);
        }
    }
    fn expand_wind(a: &mut J) {
        if let J::Bool(on) = a["wind"] {
            a["wind"] = nums([if on { 1. } else { 0. }, 0., 0.]);
        }
    }
    if matches!(job["wind"], J::Bool(_)) {
        expand_wind(job.to_mut());
    }
    if job["actors"]
        .list()
        .is_ok_and(|a| a.iter().any(|actor| matches!(actor["wind"], J::Bool(_))))
        && let J::Arr(actors) = &mut job.to_mut()["actors"]
    {
        actors.iter_mut().for_each(expand_wind);
    }
}

pub(super) fn thin_lens(j: &J, scene: &Scene, cameras: &mut super::Views, gpu: bool) -> R<()> {
    let c = &j["direct"]["camera"];
    if c["dof"] != J::Bool(true) {
        return Ok(());
    }
    let sensor = c["sensor_h_mm"].opt_f(24.)? * 0.001;
    let n = c["f_number"].opt_f(4.)?;
    let fixed = scene.film.dof().and_then(|d| d.0);
    let scale = scene.film.dof_scale(gpu);
    for view in cameras
        .views
        .iter_mut()
        .chain(cameras.fp_views.iter_mut().flatten())
    {
        let focal = sensor / (2. * (0.5 * view.fov.to_radians()).tan());
        let focus = fixed.unwrap_or(view.focus);
        if view.ortho || focus <= focal {
            return fail(
                "direct.camera.dof requires perspective and focus beyond the focal length",
            );
        }
        // The pass multiplies this radius by |depth - focus| / depth.
        let r = focal * focal * scene.h as f64 / (2. * n * (focus - focal) * sensor);
        if !(r > 0. && (r as f32).is_finite()) {
            return fail("direct.camera.dof invalid blur radius");
        }
        view.aperture = r / scale;
    }
    Ok(())
}

fn extend(scene: &mut Scene, id: usize, lo: V, hi: V) {
    let (a, b) = &mut scene.actor_bounds[id];
    *a = V::from(std::array::from_fn(|i| a.a()[i].min(lo.a()[i])));
    *b = V::from(std::array::from_fn(|i| b.a()[i].max(hi.a()[i])));
    for k in 0..3 {
        scene.lo[k] = scene.lo[k].min(lo.a()[k]);
        scene.hi[k] = scene.hi[k].max(hi.a()[k]);
    }
}

pub(crate) struct Lips {
    node: usize,
    open: usize,
    start: f64,
    gain: f64,
    rms: Vec<f64>,
    poses: Vec<(usize, f64, f64, f64)>,
}
impl Lips {
    pub(crate) fn apply(&self, t: f64, morph: &mut std::collections::BTreeMap<usize, Vec<f64>>) {
        let t = t - self.start;
        let Some(row) = morph.get_mut(&self.node) else {
            return;
        };
        if t < 0. || t * 100. >= self.rms.len() as f64 {
            return;
        }
        let a = (t * 100.).floor() as usize;
        let level = self.rms[a]
            + (self.rms.get(a + 1).copied().unwrap_or_default() - self.rms[a])
                * (t * 100. - a as f64);
        row[self.open] = (level * self.gain).clamp(0., 1.);
        let i = self.poses.partition_point(|k| k.1 <= t);
        if i > 0 {
            let (index, start, end, amp) = self.poses[i - 1];
            if t < end {
                let smooth = ((t - start).min(end - t) / 0.035).clamp(0., 1.);
                row[index] = amp * smooth;
            }
        }
    }
}

fn seat(m: &J, center: V, half: V, bounds: &[(V, V)]) -> R<V> {
    let Ok(id) = m["target"].u() else {
        return Ok(V::from(m["center"].numbers()?) - center);
    };
    let (lo, hi) = bounds[id];
    let delta = (lo + hi) * 0.5 - center;
    if !delta.len().is_finite() {
        return fail("direct.motion target needs finite rest bounds");
    }
    if m["kind"].s()? == "magnet" {
        return Ok(delta);
    }
    let extent = (hi - lo) * 0.5 + half;
    let (axis, sign) = if let Ok(name) = m["face"].s() {
        let i = ["+X", "-X", "+Y", "-Y", "+Z", "-Z"]
            .iter()
            .position(|&v| v == name)
            .ok_or("invalid snap face")?;
        (i / 2, if i % 2 == 0 { 1. } else { -1. })
    } else {
        let out = delta.a();
        let k = (0..3)
            .max_by(|&a, &b| {
                (out[a].abs() - extent.a()[a]).total_cmp(&(out[b].abs() - extent.a()[b]))
            })
            .unwrap();
        (k, if out[k] > 0. { -1. } else { 1. })
    };
    let mut displacement = delta.a();
    displacement[axis] += sign * (extent.a()[axis] + m["clearance_m"].opt_f(0.)?);
    Ok(V::from(displacement))
}

fn detour(m: &J, center: V, half: V, delta: V, bounds: &[(V, V)]) -> R<Vec<(f64, V)>> {
    let gap = m["clearance_m"].opt_f(0.)?;
    let mut boxes = vec![];
    for id in m["avoid"].items()? {
        let (lo, hi) = bounds[id.u()?];
        boxes.push(arr([
            nums((lo - half - center).a()),
            nums((hi + half - center).a()),
        ]));
    }
    let units = crate::modeler::types::UnitContext::from_json(&J::Null)?;
    let path =
        crate::modeler::spec::route::detour(&units, vec![V::default(), delta], &arr(boxes), gap)
            .map_err(|e| format!("direct.motion.avoid: {e}"))?;
    let mut track = vec![(0., V::default())];
    let mut length = 0.;
    for w in path.windows(2) {
        let d = (w[1] - w[0]).len();
        if d > 0. {
            length += d;
            track.push((length, w[1]));
        }
    }
    Ok(track)
}

fn offset(track: &[(f64, V)], u: f64) -> V {
    let distance = track.last().unwrap().0 * u.clamp(0., 1.);
    let end = track.partition_point(|x| x.0 < distance);
    if end == 0 {
        return track[0].1;
    }
    let (a, p) = track[end - 1];
    let (b, q) = track[end];
    p.lerp(q, (distance - a) / (b - a))
}

pub(super) fn animate(j: &J, scene: &mut Scene) -> R<(f64, Vec<J>)> {
    let dir = &j["direct"];
    let mut duration: f64 = 0.;
    let lips_entries: Vec<(String, &J)> = match &dir["lips"] {
        J::Null => Vec::new(),
        J::Obj(_) => vec![("direct.lips".to_owned(), &dir["lips"])],
        J::Arr(items) => items
            .iter()
            .enumerate()
            .map(|(i, item)| (format!("direct.lips[{i}]"), item))
            .collect(),
        _ => return fail("direct.lips expected object or array"),
    };
    let mut lip_actors = Vec::with_capacity(lips_entries.len());
    for (path, l) in lips_entries {
        let actor_idx = l["actor"].opt_u(0)?;
        if lip_actors.contains(&actor_idx) {
            return fail(&format!("{path}: duplicate actor {actor_idx}"));
        }
        lip_actors.push(actor_idx);
        let actor = scene
            .actors
            .get_mut(actor_idx)
            .ok_or_else(|| format!("{path}.actor outside scene"))?;
        let node = actor.model.id(l["node"].s()?)?;
        let n = actor.model.morph_defaults(node)?.len();
        let open = l["open"].u()?;
        if open >= n {
            return fail(&format!("{path}.open outside mesh morphs"));
        }
        let mut poses = vec![];
        let mut prev = 0.;
        for k in l["visemes"].list()? {
            let (target, s, e) = (k["target"].u()?, k["t0"].f()?, k["t1"].f()?);
            if target >= n || s < prev || e <= s {
                return fail(&format!(
                    "{path}.visemes needs valid targets and increasing, non-overlapping intervals"
                ));
            }
            poses.push((target, s, e, k["weight"].opt_f(1.)?));
            prev = e;
        }
        let rms = crate::ui::mograph::jaw_envelope(l["audio"].s()?)?;
        let start = l["t0"].opt_f(0.)?;
        duration = duration.max(start + rms.len() as f64 / 100.);
        actor.timeline.lips = Some(Lips {
            node,
            open,
            start,
            gain: l["gain"].opt_f(1.)?,
            rms,
            poses,
        });
    }
    let n = scene.actors.len();
    let mut moved = vec![false; n];
    let mut exploded = vec![None; n];
    let rest = scene.actor_bounds.clone();
    for m in dir["motion"].list()? {
        let ids = selection(m, n)?;
        let kind = m["kind"].s()?;
        let pivot = m["center"].numbers::<3>().ok().map(V::from);
        let by = m["by"].numbers::<3>().ok().map(V::from);
        let start = m["t0"].opt_f(0.)?;
        let span = m["t1"].f()? - start;
        let delay = m["stagger_s"].opt_f(0.)?;
        for (index, &i) in ids.iter().enumerate() {
            let t0 = start + delay * index as f64;
            duration = duration.max(t0 + span);
            let a = &scene.actors[i];
            let root = crate::assemble::transform(scene.specs[i])?.t;
            let r = root - pivot.unwrap_or_default();
            let mut delta = if let Some(v) = by {
                v
            } else {
                let axis = if r.len() > 1e-9 {
                    r.unit()
                } else {
                    let theta = std::f64::consts::TAU * index as f64 / ids.len() as f64;
                    V(theta.cos(), theta.sin(), 0.)
                };
                axis * m["distance_m"].opt_f(1.)?
            };
            if scene.script.is_some() {
                return fail("direct.motion and script may both own prop placement");
            }
            let rotate = kind == "rotate";
            let mut reverse = kind == "assemble";
            if kind == "explode" {
                exploded[i] = Some(delta);
            }
            if reverse && let Some(previous) = exploded[i].take() {
                if (by.is_some() || m["distance_m"] != J::Null) && (previous - delta).len() > 1e-8 {
                    return fail(
                        "assemble after explode must use the same displacement or omit by and distance_m",
                    );
                }
                delta = -previous;
                reverse = false;
            }
            let center = pivot.unwrap_or(root);
            let curve = m["ease"].clone();
            let (lo, hi) = scene.actor_bounds[i];
            if !lo.0.is_finite() || !hi.0.is_finite() {
                return fail("direct.motion needs finite actor geometry");
            }
            let mid = (lo + hi) * 0.5;
            let half = (hi - lo) * 0.5;
            let routed = m["avoid"] != J::Null;
            let aimed = matches!(kind, "magnet" | "snap");
            if (routed || aimed) && moved[i] {
                return fail(
                    "direct.motion: snap, magnet and avoid must be the first motion of each moving actor",
                );
            }
            if aimed {
                delta = seat(m, mid, half, &rest)?;
            }
            if a.timeline.motion_6dof().is_some() && rotate {
                return fail("direct.motion rotate conflicts with motion_6dof");
            }
            let track = if routed {
                detour(m, mid, half, delta, &rest)?
            } else {
                vec![]
            };
            for &(_, d) in &track {
                extend(scene, i, lo + d, hi + d);
            }
            let transform = move |t: f64| {
                let u = ease(&curve, ((t - t0) / span).clamp(0., 1.)).expect("validated curve");
                let d = if routed {
                    offset(&track, u)
                } else {
                    delta * if reverse { 1. - u } else { u }
                };
                if rotate {
                    let q = Q::from_euler_zyx_deg(d);
                    Tr {
                        q,
                        t: center - q.rot(center),
                        ..Tr::default()
                    }
                    .mat()
                } else {
                    Tr {
                        t: d,
                        ..Tr::default()
                    }
                    .mat()
                }
            };
            scene.actors[i]
                .timeline
                .apply_correction(Arc::new(transform));
            if rotate {
                let bound = V::from(std::array::from_fn(|k| {
                    (lo.a()[k] - center.a()[k])
                        .abs()
                        .max((hi.a()[k] - center.a()[k]).abs())
                }))
                .len();
                let v = V(bound, bound, bound);
                extend(scene, i, center - v, center + v);
            } else {
                extend(scene, i, lo + delta, hi + delta);
            }
            moved[i] = true;
        }
    }
    if physics(dir) {
        let span = scene
            .actors
            .iter()
            .map(|a| a.timeline.duration())
            .fold(duration, f64::max);
        let (t, events) = dynamics::solve(j, scene, &moved, span)?;
        return Ok((duration.max(t), events));
    }
    Ok((duration, vec![]))
}
