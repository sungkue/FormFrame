//! Shot world continuity: material/emission keys, actor proximity triggers with event output,
//! per-actor IK / gaze post-processing set-up, and cross-cut world state snapshots.
use crate::{
    R, fail,
    json::*,
    keys::mix,
    material::{MatKey, MatTrack, Materials, PaintPatch, parse_material_keys},
    math::*,
    model::Model,
    render_types::LocalLight,
    shot_beats::{IkGoal, LookGoal, Timeline, Track, heading},
};
use std::path::Path;

fn rgb(v: &J, what: &str) -> R<Option<[f64; 3]>> {
    if *v == J::Null {
        return Ok(None);
    }
    let c = v.numbers::<3>()?;
    if c.iter().any(|x| !x.is_finite() || *x < 0.) {
        return fail(&format!("{what} must be three nonnegative numbers"));
    }
    Ok(Some(c))
}
fn mix3(a: [f64; 3], b: [f64; 3], u: f64) -> [f64; 3] {
    std::array::from_fn(|i| (a[i] + (b[i] - a[i]) * u).max(0.))
}

struct Action {
    light: Option<String>,
    material: Option<String>,
    intensity: Option<f64>,
    color: Option<[f64; 3]>,
    emissive: Option<[f64; 3]>,
    scale: f64,
}
pub struct Trigger {
    pub id: String,
    pub actor: usize,
    pub bone: Option<String>,
    pub offset: V,
    pub pos: V,
    radius: f64,
    hysteresis: f64,
    hold: f64,
    attack: f64,
    decay: f64,
    overshoot: f64,
    /// Share of `attack` spent rising to `overshoot`; the rest settles to 1.
    overshoot_at: f64,
    /// Easing of each envelope segment (`keys::curve` spec).
    curve: J,
    /// A point within `radius` at frame 0 fires no enter; the trigger arms after it leaves.
    ignore_start_inside: bool,
    actions: Vec<Action>,
}
#[derive(Clone, Copy)]
enum Phase {
    Off,
    Rise { t0: f64, l0: f64 },
    Fall { t0: f64, l1: f64 },
}
impl Trigger {
    fn ease(&self, u: f64) -> f64 {
        // `curve` was checked in `WorldFx::parse`; `u` is clamped into the curve's 0..=1 domain
        crate::keys::curve(&self.curve, u.clamp(0., 1.)).unwrap_or(u)
    }
    fn level(&self, phase: Phase, t: f64) -> f64 {
        match phase {
            Phase::Off => 0.,
            Phase::Rise { t0, l0 } => {
                if self.attack <= 0. {
                    return 1.;
                }
                let u = (t - t0) / self.attack;
                let peak = self.overshoot_at;
                if u >= 1. {
                    1.
                } else if u < peak {
                    l0 + (self.overshoot - l0) * self.ease(u / peak)
                } else {
                    self.overshoot + (1. - self.overshoot) * self.ease((u - peak) / (1. - peak))
                }
            }
            Phase::Fall { t0, l1 } => {
                let d = t - t0 - self.hold;
                if d <= 0. {
                    l1
                } else if self.decay <= 0. {
                    0.
                } else {
                    l1 * (1. - self.ease(d / self.decay))
                }
            }
        }
    }
}
pub struct Event {
    pub frame: usize,
    pub time_s: f64,
    pub trigger: usize,
    pub enter: bool,
    pub pos: V,
    pub distance: f64,
}
pub struct Run {
    levels: Vec<f64>,
    inside_end: bool,
    seeded_inside: bool,
    first_enter: Option<usize>,
    enter_count: usize,
    /// Closest approach over frames `0..=end`: (distance m, frame, tracked world point).
    closest: (f64, usize, V),
}

pub struct WorldFx {
    /// Paint-driving material key tracks; `Some(actor)` for an actor's own `material_keys`.
    groups: Vec<(Option<usize>, MatTrack)>,
    pub triggers: Vec<Trigger>,
    runs: Vec<Run>,
    pub events: Vec<Event>,
    names: Vec<Vec<[String; 3]>>,
    labels: Vec<String>,
}
pub fn actor_index(labels: &[String], key: &str) -> R<usize> {
    if let Some(i) = labels.iter().position(|l| l == key) {
        return Ok(i);
    }
    match key.parse::<usize>() {
        Ok(i) if i < labels.len() => Ok(i),
        _ => fail(&format!(
            "unknown actor '{key}' (use actors[].label or index)"
        )),
    }
}
fn light_ids(j: &J) -> R<Vec<String>> {
    let mut ids = vec![];
    for name in ["point_lights", "spot_lights"] {
        for l in j[name].list()? {
            if let Ok(id) = l["id"].s() {
                ids.push(id.to_owned());
            }
        }
    }
    Ok(ids)
}
impl WorldFx {
    pub fn parse(j: &J, labels: Vec<String>, models: &[&Model]) -> R<Self> {
        // labels list the shot's own model first (when it has one), then actors[].
        let actors = j["actors"].list()?;
        let first_actor = labels.len() - actors.len();
        let mut groups: Vec<(Option<usize>, MatTrack)> = parse_material_keys(&j["material_keys"])?
            .into_iter()
            .map(|t| (None, t))
            .collect();
        for (i, a) in actors.iter().enumerate() {
            for t in parse_material_keys(&a["material_keys"])? {
                groups.push((Some(first_actor + i), t));
            }
        }
        groups.retain(|(_, t)| t.keys.states().any(MatKey::drives_paint));
        let ids = light_ids(j)?;
        let mut triggers = vec![];
        for t in j["proximity_triggers"].list()? {
            let id = t["id"].s()?.to_owned();
            if id.is_empty() || triggers.iter().any(|x: &Trigger| x.id == id) {
                return fail("proximity_triggers ids must be nonempty and unique");
            }
            let actor = match &t["actor"] {
                J::Null => 0,
                J::Num(_) => {
                    let i = t["actor"].u()?;
                    if i >= labels.len() {
                        return fail("proximity_triggers.actor out of range");
                    }
                    i
                }
                v => actor_index(&labels, v.s()?)?,
            };
            let bone = t["bone"].s().ok().map(str::to_owned);
            if let (Some(b), Some(m)) = (&bone, models.get(actor)) {
                m.id(b)?;
            }
            let radius = t["radius"].f()?;
            let hysteresis = t["hysteresis"].opt_f(0.25)?;
            let hold = t["hold_s"].opt_f(0.)?;
            let attack = t["attack_s"].opt_f(0.06)?;
            let decay = t["decay_s"].opt_f(0.35)?;
            let overshoot = t["overshoot"].opt_f(1.)?;
            let overshoot_at = t["overshoot_at"].opt_f(0.6)?;
            if !radius.is_finite()
                || radius <= 0.
                || [hysteresis, hold, attack, decay]
                    .iter()
                    .any(|v| !v.is_finite() || *v < 0.)
                || !(0.0..=1.).contains(&overshoot_at)
            {
                return fail(
                    "proximity trigger needs radius > 0, nonnegative hysteresis/hold_s/attack_s/decay_s and overshoot_at in 0..=1",
                );
            }
            let curve = match &t["curve"] {
                J::Null => st("smoothstep"),
                c => {
                    crate::keys::curve(c, 0.5)
                        .map_err(|e| format!("proximity_triggers '{id}'.curve: {e}"))?;
                    c.clone()
                }
            };
            let mut actions = vec![];
            for a in t["actions"].list()? {
                let light = a["light_id"].s().ok().map(str::to_owned);
                let material = a["material_match"].s().ok().map(str::to_owned);
                if light.is_some() == material.is_some() {
                    return fail("trigger action needs exactly one of light_id or material_match");
                }
                if let Some(l) = &light
                    && !ids.iter().any(|i| i == l)
                {
                    return fail(&format!(
                        "trigger action light_id '{l}' matches no point/spot light id"
                    ));
                }
                if material.as_deref() == Some("") {
                    return fail("trigger action material_match must be nonempty");
                }
                let intensity = if a["intensity"] == J::Null {
                    None
                } else {
                    let v = a["intensity"].f()?;
                    if v < 0. {
                        return fail("trigger action intensity must be nonnegative");
                    }
                    Some(v)
                };
                let scale = a["emissive_scale"].opt_f(1.)?;
                if scale < 0. {
                    return fail("emissive_scale must be nonnegative");
                }
                let act = Action {
                    light,
                    material,
                    intensity,
                    color: rgb(&a["color"], "trigger action color")?,
                    emissive: rgb(&a["emissive"], "trigger action emissive")?,
                    scale,
                };
                if act.intensity.is_none() && act.color.is_none() && act.emissive.is_none() {
                    return fail("trigger action needs intensity, color or emissive");
                }
                if act.light.is_some() && act.emissive.is_some() {
                    return fail("emissive applies to material_match actions");
                }
                if act.material.is_some() && act.intensity.is_some() {
                    return fail("intensity applies to light_id actions");
                }
                actions.push(act);
            }
            triggers.push(Trigger {
                id,
                actor,
                bone,
                offset: if t["offset"] == J::Null {
                    V::default()
                } else {
                    t["offset"].numbers::<3>()?.into()
                },
                pos: t["pos"].numbers::<3>()?.into(),
                radius,
                hysteresis,
                hold,
                attack,
                decay,
                overshoot,
                overshoot_at,
                curve,
                ignore_start_inside: t["ignore_start_inside"] == J::Bool(true),
                actions,
            });
        }
        Ok(Self {
            groups,
            triggers,
            runs: vec![],
            events: vec![],
            names: models.iter().map(|m| Materials::mesh_names(m)).collect(),
            labels,
        })
    }
    pub fn active(&self) -> bool {
        !self.groups.is_empty() || !self.triggers.is_empty()
    }
    /// Steps every trigger over shot frames `0..=end` (output time) from optional inherited seeds.
    pub fn run(
        &mut self,
        end: usize,
        fps: f64,
        seeds: &J,
        mut sample: impl FnMut(&Trigger, usize) -> R<V>,
    ) -> R<()> {
        self.runs.clear();
        self.events.clear();
        for (ti, trig) in self.triggers.iter().enumerate() {
            let seed = seeds
                .list()?
                .iter()
                .find(|s| s["id"].s().ok() == Some(trig.id.as_str()));
            let mut inside = seed.is_some_and(|s| s["inside"] == J::Bool(true));
            let seed_level = seed.map_or(Ok(0.), |s| s["level"].opt_f(0.))?;
            let mut phase = if inside {
                Phase::Rise {
                    t0: f64::NEG_INFINITY,
                    l0: seed_level,
                }
            } else if seed_level > 0. {
                Phase::Fall {
                    t0: -trig.hold,
                    l1: seed_level,
                }
            } else {
                Phase::Off
            };
            let seeded_inside = inside;
            let mut first_enter = None;
            let mut enter_count = 0;
            let mut levels = Vec::with_capacity(end + 1);
            let mut closest = (f64::INFINITY, 0, V::default());
            // ignore_start_inside: no enter until the point has left radius + hysteresis once
            let mut wait_exit = false;
            for f in 0..=end {
                crate::tick()?;
                let t = f as f64 / fps;
                let p = sample(trig, f)?;
                let d = (p - trig.pos).len();
                if d < closest.0 {
                    closest = (d, f, p);
                }
                if f == 0 && trig.ignore_start_inside && !inside && d <= trig.radius {
                    wait_exit = true;
                }
                if wait_exit {
                    wait_exit = d <= trig.radius + trig.hysteresis;
                } else if !inside && d <= trig.radius {
                    inside = true;
                    first_enter.get_or_insert(f);
                    enter_count += 1;
                    phase = Phase::Rise {
                        t0: t,
                        l0: trig.level(phase, t),
                    };
                    self.events.push(Event {
                        frame: f,
                        time_s: t,
                        trigger: ti,
                        enter: true,
                        pos: p,
                        distance: d,
                    });
                } else if inside && d > trig.radius + trig.hysteresis {
                    inside = false;
                    phase = Phase::Fall {
                        t0: t,
                        l1: trig.level(phase, t),
                    };
                    self.events.push(Event {
                        frame: f,
                        time_s: t,
                        trigger: ti,
                        enter: false,
                        pos: p,
                        distance: d,
                    });
                }
                levels.push(trig.level(phase, t));
            }
            self.runs.push(Run {
                levels,
                inside_end: inside,
                seeded_inside,
                first_enter,
                enter_count,
                closest,
            });
        }
        self.events
            .sort_by(|a, b| a.frame.cmp(&b.frame).then(a.trigger.cmp(&b.trigger)));
        Ok(())
    }
    pub fn level(&self, trigger: usize, f: usize) -> f64 {
        self.runs
            .get(trigger)
            .and_then(|r| r.levels.get(f).or(r.levels.last()))
            .copied()
            .unwrap_or(0.)
    }
    /// Frame of the first `enter`, `Some(None)` when inherited already inside, `None` if never.
    pub fn fire(&self, trigger: usize) -> Option<Option<usize>> {
        let run = self.runs.get(trigger)?;
        if run.seeded_inside {
            return Some(None);
        }
        run.first_enter.map(Some)
    }
    pub fn trigger_index(&self, id: &str) -> R<usize> {
        self.triggers
            .iter()
            .position(|t| t.id == id)
            .ok_or_else(|| {
                format!("look_at.on_trigger '{id}' matches no proximity_triggers id").into()
            })
    }
    pub fn apply_lights(&self, f: usize, lights: &mut [LocalLight]) {
        for (ti, trig) in self.triggers.iter().enumerate() {
            let e = self.level(ti, f);
            for a in &trig.actions {
                let Some(id) = &a.light else { continue };
                for l in lights.iter_mut().filter(|l| l.id() == Some(id.as_str())) {
                    if let Some(target) = a.intensity {
                        let base = l.intensity();
                        l.set_intensity(base + (target - base) * e);
                    }
                    if let Some(c) = a.color {
                        let base = l.color().a();
                        l.set_color(mix3(base, c, e.min(1.)).into());
                    }
                }
            }
        }
    }
    fn touches(&self, actor: usize, mid: usize) -> bool {
        let Some(names) = self.names.get(actor).and_then(|n| n.get(mid)) else {
            return false;
        };
        self.groups.iter().any(|(scope, g)| {
            scope.is_none_or(|s| s == actor) && Materials::name_matches(&g.pattern, names)
        }) || self.triggers.iter().any(|t| {
            t.actions.iter().any(|a| {
                a.material
                    .as_ref()
                    .is_some_and(|p| Materials::name_matches(p, names))
            })
        })
    }
    /// Meshes whose material state may change during the shot (GPU re-uploads these every frame).
    pub fn dynamic(&self, actor: usize) -> Vec<bool> {
        let n = self.names.get(actor).map_or(0, Vec::len);
        (0..n).map(|mid| self.touches(actor, mid)).collect()
    }
    /// `f`: output frame (trigger levels); `key_frame`: actor-clock frame (material keys).
    fn patch(
        &self,
        actor: usize,
        mid: usize,
        f: usize,
        key_frame: f64,
        paint: &Materials,
    ) -> PaintPatch {
        let names = &self.names[actor][mid];
        let mut patch = PaintPatch::default();
        let lerp = |x: f64, y: f64, u: f64| x + (y - x) * u;
        for (scope, g) in &self.groups {
            if scope.is_some_and(|s| s != actor) || !Materials::name_matches(&g.pattern, names) {
                continue;
            }
            let Some((a, b, u)) = g.keys.at(key_frame) else {
                continue;
            };
            // A later track wins for the fields it keys; a field first keyed at `b` blends from the material.
            patch.emission =
                mix(a.emissive, b.emissive, u, paint.base_emission(mid), mix3).or(patch.emission);
            patch.color = mix(a.color, b.color, u, paint.base_color(mid), mix3).or(patch.color);
            patch.rough =
                mix(a.roughness, b.roughness, u, paint.base_rough(mid), lerp).or(patch.rough);
        }
        for (ti, trig) in self.triggers.iter().enumerate() {
            let e = self.level(ti, f);
            if e <= 0. {
                continue;
            }
            for a in &trig.actions {
                if !a
                    .material
                    .as_ref()
                    .is_some_and(|p| Materials::name_matches(p, names))
                {
                    continue;
                }
                if let Some(em) = a.emissive {
                    let target = em.map(|v| v * a.scale);
                    let base = patch.emission.unwrap_or(paint.base_emission(mid));
                    patch.emission = Some(mix3(base, target, e));
                }
                if let Some(c) = a.color {
                    let base = patch.color.unwrap_or(paint.base_color(mid));
                    patch.color = Some(mix3(base, c, e.min(1.)));
                }
            }
        }
        patch
    }
    /// Per-frame patched materials for one actor, or `None` when nothing changes. `paint` is the one
    /// this frame draws (a mesh_sequence frame's or the model's); `key_frame` is the actor-clock frame
    /// (`keys::frame(clock.at(t), fps)`), the same time `MaterialKeys::evaluate` gets.
    pub fn paint(
        &self,
        actor: usize,
        f: usize,
        key_frame: f64,
        paint: Option<&Materials>,
    ) -> Option<Materials> {
        let paint = paint?;
        if !self.active() {
            return None;
        }
        // shortcut: a mesh_sequence frame is matched by the first frame's mesh names; upgrade if
        // sequences change their mesh layout per frame.
        let meshes = self
            .names
            .get(actor)
            .map_or(0, Vec::len)
            .min(paint.mesh_count());
        let patches: Vec<(usize, PaintPatch)> = (0..meshes)
            .filter(|&mid| self.touches(actor, mid))
            .map(|mid| (mid, self.patch(actor, mid, f, key_frame, paint)))
            .filter(|(_, p)| !p.is_empty())
            .collect();
        (!patches.is_empty()).then(|| paint.patched(&patches))
    }
    /// One row per trigger over frames `0..=end`: enter count and the closest approach of the
    /// tracked point to `pos` (world metres), with its frame and world position.
    pub(crate) fn proximity_report(&self) -> J {
        arr(self.triggers.iter().zip(&self.runs).map(|(t, run)| {
            let (distance, frame, at) = run.closest;
            obj([
                ("id", st(&t.id)),
                ("enter_count", num(run.enter_count)),
                ("min_distance_m", J::Num(distance)),
                ("min_distance_frame", num(frame)),
                ("min_distance_pos", nums(at.a())),
            ])
        }))
    }
    /// `time_s`: output seconds from frame 0; `video_s`: seconds into the rendered video, whose first
    /// frame is `start` (negative before it).
    pub fn events_json(&self, start: usize, fps: f64) -> J {
        arr(self.events.iter().map(|e| {
            let t = &self.triggers[e.trigger];
            obj([
                ("frame", num(e.frame)),
                ("time_s", J::Num(e.time_s)),
                ("video_s", J::Num((e.frame as f64 - start as f64) / fps)),
                ("trigger_id", st(&t.id)),
                ("kind", st(if e.enter { "enter" } else { "exit" })),
                ("actor", st(&self.labels[t.actor])),
                ("pos", nums(e.pos.a())),
                ("trigger_pos", nums(t.pos.a())),
                ("distance", J::Num(e.distance)),
            ])
        }))
    }
    fn trigger_state(&self, end: usize) -> J {
        arr(self.triggers.iter().enumerate().map(|(ti, t)| {
            let run = &self.runs[ti];
            obj([
                ("id", st(&t.id)),
                ("inside", J::Bool(run.inside_end)),
                ("level", J::Num(self.level(ti, end))),
                (
                    "fired",
                    J::Bool(run.seeded_inside || run.first_enter.is_some()),
                ),
                ("enter_count", num(run.enter_count)),
            ])
        }))
    }
    fn material_state(&self, end: usize, key_frame: f64, paints: &[Option<&Materials>]) -> J {
        let mut patterns: Vec<String> = vec![];
        for (_, g) in &self.groups {
            if !patterns.contains(&g.pattern) {
                patterns.push(g.pattern.clone());
            }
        }
        for t in &self.triggers {
            for a in &t.actions {
                if let Some(p) = &a.material {
                    let p = p.to_lowercase();
                    if !patterns.contains(&p) {
                        patterns.push(p);
                    }
                }
            }
        }
        let mut out = vec![];
        for pattern in patterns {
            let mut entry = obj([("match", st(&pattern))]);
            let mut any = false;
            let hit = self.names.iter().enumerate().find_map(|(ai, meshes)| {
                meshes
                    .iter()
                    .position(|n| Materials::name_matches(&pattern, n))
                    .and_then(|mid| paints.get(ai).copied().flatten().map(|p| (ai, mid, p)))
            });
            if let Some((ai, mid, paint)) = hit {
                let patch = self.patch(ai, mid, end, key_frame, paint);
                if let Some(e) = patch.emission {
                    entry["emissive"] = nums(e);
                    any = true;
                }
                if let Some(c) = patch.color {
                    entry["color"] = nums(c);
                    any = true;
                }
                if let Some(r) = patch.rough {
                    entry["roughness"] = J::Num(r);
                    any = true;
                }
            } else if let Some((a, b, u)) = self
                .groups
                .iter()
                .find(|(_, g)| g.pattern == pattern)
                .and_then(|(_, g)| g.keys.at(key_frame))
            {
                // No loaded material: a field not yet keyed at `a` still blends from an unknown value, so
                // it is left out.
                let keyed3 =
                    |x: Option<[f64; 3]>, y: Option<[f64; 3]>| x.zip(y).map(|(x, y)| mix3(x, y, u));
                if let Some(e) = keyed3(a.emissive, b.emissive) {
                    entry["emissive"] = nums(e);
                    any = true;
                }
                if let Some(c) = keyed3(a.color, b.color) {
                    entry["color"] = nums(c);
                    any = true;
                }
                if let Some((x, y)) = a.roughness.zip(b.roughness) {
                    entry["roughness"] = J::Num(x + (y - x) * u);
                    any = true;
                }
            }
            if any {
                out.push(entry);
            }
        }
        arr(out)
    }
}

/// Loads `initial_state` and folds inherited light / material values into the job.
pub fn inherit_job(j: &J) -> R<Option<(J, J)>> {
    let Ok(path) = j["initial_state"].s() else {
        return Ok(None);
    };
    let state = crate::read_json(Path::new(path)).map_err(|e| format!("initial_state: {e}"))?;
    if state["formframe_state"] == J::Null {
        return fail("initial_state is not a FormFrame shot state_out file");
    }
    let mut job = j.clone();
    for (field, kind) in [("point_lights", "point"), ("spot_lights", "spot")] {
        if let J::Arr(lights) = &mut job[field] {
            for l in lights.iter_mut() {
                let Ok(id) = l["id"].s().map(str::to_owned) else {
                    continue;
                };
                let Some(s) = state["lights"].list()?.iter().find(|s| {
                    s["id"].s().ok() == Some(id.as_str()) && s["kind"].s().ok() == Some(kind)
                }) else {
                    continue;
                };
                for key in ["intensity", "color"] {
                    if l[key] == J::Null && s[key] != J::Null {
                        l[key] = s[key].clone();
                    }
                }
            }
        }
    }
    let keyed: Vec<String> = j["material_keys"]
        .list()?
        .iter()
        .filter_map(|k| k["match"].s().ok().map(str::to_lowercase))
        .collect();
    for m in state["materials"].list()? {
        let pattern = m["match"].s()?.to_lowercase();
        if keyed.contains(&pattern) {
            continue;
        }
        let field_overridden = |field: &str| -> R<bool> {
            Ok(j["material_overrides"].list()?.iter().any(|o| {
                o["match"].s().is_ok_and(|p| p.to_lowercase() == pattern) && o[field] != J::Null
            }))
        };
        let mut key = obj([("frame", num(0)), ("match", st(&pattern))]);
        let mut any = false;
        for (src, dst) in [
            ("emissive", "emissive"),
            ("color", "color"),
            ("roughness", "roughness"),
        ] {
            if m[src] != J::Null && !field_overridden(src)? {
                key[dst] = m[src].clone();
                any = true;
            }
        }
        if any {
            job["material_keys"].push(key)?;
        }
    }
    Ok(Some((job, state)))
}

/// Root placement an actor inherits from a previous cut (`actors[].inherit_state`) and the root bone
/// the state file names.
pub fn inherit_actor<'s>(
    state: &'s J,
    key: &str,
    index: usize,
) -> R<(V, f64, f64, Option<&'s str>)> {
    let actors = state["actors"].list()?;
    let s = actors
        .iter()
        .find(|a| a["key"].s().ok() == Some(key))
        .or_else(|| actors.iter().find(|a| a["index"].u().ok() == Some(index)))
        .ok_or_else(|| format!("initial_state has no actor '{key}' to inherit"))?;
    let pos: V = s["pos"].numbers::<3>()?.into();
    if s["root"] != J::Null {
        let r = &s["root"];
        Ok((
            r["pos"].numbers::<3>()?.into(),
            r["yaw_deg"].f()?,
            pos.1,
            r["bone"].s().ok(),
        ))
    } else if s["rot_xyzw"] != J::Null {
        Ok((
            pos,
            heading(Q::from(s["rot_xyzw"].numbers::<4>()?)),
            pos.1,
            None,
        ))
    } else {
        // state files written before `rot_xyzw` stored only the heading, as rot_deg[1]
        Ok((pos, s["rot_deg"].numbers::<3>()?[1], pos.1, None))
    }
}

/// Inverse of the `actors[].rot_deg` rotation (`assemble::transform`): `[x, y, z]` degrees with
/// q = Rz(z) * Ry(y) * Rx(x), y in -90..=90.
fn euler_deg(q: Q) -> [f64; 3] {
    let (x, y, z) = (q.rot(V(1., 0., 0.)), q.rot(V::Y), q.rot(V(0., 0., 1.)));
    let sin_y = (-x.2).clamp(-1., 1.);
    let [rx, rz] = if sin_y.abs() < 1. - 1e-12 {
        [y.2.atan2(z.2), x.1.atan2(x.0)]
    } else {
        // gimbal lock (y = +-90): only x -+ z is defined, so z is folded into x
        [(-z.1).atan2(y.1), 0.]
    };
    [rx, sin_y.asin(), rz].map(f64::to_degrees)
}

pub struct ActorView<'a> {
    pub model: &'a Model,
    pub timeline: &'a Timeline,
    pub spec: &'a J,
    pub label: String,
}

fn bone_track(
    actors: &[ActorView],
    actor: usize,
    bone: Option<&str>,
    offset: V,
    times: &[f64],
) -> R<Track> {
    let a = &actors[actor];
    let id = bone.map(|b| a.model.id(b)).transpose()?;
    Ok(Track::Samples(
        times
            .iter()
            .map(|&t| {
                let (world, place) = a.timeline.at(a.model, t);
                (t, place.pt(id.map_or(offset, |b| world[b].pt(offset))))
            })
            .collect(),
    ))
}

/// Builds `actors[].ik_targets` goals (target positions sampled from the un-post-processed poses).
pub fn ik_goals(actors: &[ActorView], sim_times: &[f64]) -> R<Vec<Vec<IkGoal>>> {
    let labels: Vec<String> = actors.iter().map(|a| a.label.clone()).collect();
    let mut out = vec![];
    for (ai, a) in actors.iter().enumerate() {
        let mut goals = vec![];
        for (gi, g) in a.spec["ik_targets"].list()?.iter().enumerate() {
            let what = format!("actors[{ai}].ik_targets[{gi}]");
            let bones = g["bones"].items()?;
            if bones.len() != 3 {
                return fail(&format!(
                    "{what}.bones needs [upper, lower, end] bone names"
                ));
            }
            let ids = [0, 1, 2].map(|k| bones[k].s().and_then(|n| a.model.id(n)));
            let ids = [ids[0].as_ref(), ids[1].as_ref(), ids[2].as_ref()];
            let mut resolved = [0; 3];
            for (k, id) in ids.into_iter().enumerate() {
                resolved[k] = *id.map_err(|e| format!("{what}: {e}"))?;
            }
            let offset = crate::kinematics::vec3(&g["target_offset"])?;
            let has_pos = g["target_pos"] != J::Null;
            let has_actor = g["target_actor"] != J::Null;
            let has_bone = g["target_bone"] != J::Null;
            if has_pos == (has_actor || has_bone) {
                return fail(&format!(
                    "{what} needs exactly one of target_pos or target_actor/target_bone"
                ));
            }
            let target = if has_pos {
                Track::Static(V::from(g["target_pos"].numbers::<3>()?) + offset)
            } else {
                let other = if has_actor {
                    actor_index(&labels, g["target_actor"].s()?)?
                } else {
                    ai
                };
                bone_track(actors, other, g["target_bone"].s().ok(), offset, sim_times)?
            };
            let weight = crate::kinematics::weight(&g["weight"])?;
            let from = g["from_frame"].opt_u(0)? as f64;
            let to = if g["to_frame"] == J::Null {
                f64::INFINITY
            } else {
                g["to_frame"].u()? as f64
            };
            if to < from {
                return fail(&format!("{what}: to_frame precedes from_frame"));
            }
            goals.push(IkGoal {
                ids: resolved,
                target,
                pole: if g["pole"] == J::Null {
                    None
                } else {
                    Some(g["pole"].numbers::<3>()?.into())
                },
                weight,
                from,
                to,
                ease_in: g["ease_in_f"].opt_u(0)? as f64,
                ease_out: g["ease_out_f"].opt_u(0)? as f64,
            });
        }
        out.push(goals);
    }
    Ok(out)
}

/// Builds `actors[].look_at` gaze goals; `fire_time` maps a trigger index to timeline seconds.
pub fn look_goals(
    actors: &[ActorView],
    sim_times: &[f64],
    fx: &WorldFx,
    fire_time: impl Fn(usize) -> Option<f64>,
) -> R<Vec<Option<LookGoal>>> {
    let labels: Vec<String> = actors.iter().map(|a| a.label.clone()).collect();
    let mut out = vec![];
    for a in actors {
        let spec = &a.spec["look_at"];
        if *spec == J::Null {
            out.push(None);
            continue;
        }
        let forward = match &spec["forward"] {
            J::Null => None,
            f => {
                let v = V::from(f.numbers::<3>()?).unit();
                if v.len() < 0.5 {
                    return fail("actors[].look_at.forward cannot be zero");
                }
                Some(v)
            }
        };
        let gaze =
            crate::micro_motion::Gaze::new(a.model, &a.timeline.body, forward, [0.15, 0.35, 0.5])
                .map_err(|e| format!("actors[].{e}"))?;
        let trigger = spec["on_trigger"]
            .s()
            .ok()
            .map(|id| fx.trigger_index(id))
            .transpose()?;
        let offset = crate::kinematics::vec3(&spec["target_offset"])?;
        let target = if spec["target"] != J::Null {
            Track::Static(V::from(spec["target"].numbers::<3>()?) + offset)
        } else if spec["target_actor"] != J::Null {
            let other = actor_index(&labels, spec["target_actor"].s()?)?;
            bone_track(
                actors,
                other,
                spec["target_bone"].s().ok(),
                offset,
                sim_times,
            )?
        } else if let Some(ti) = trigger {
            Track::Static(fx.triggers[ti].pos + offset)
        } else {
            return fail("actors[].look_at needs target, target_actor or on_trigger");
        };
        let weight = crate::kinematics::weight(&spec["weight"])?;
        let max_deg = spec["max_deg"].opt_f(75.)?;
        let max_pitch = spec["max_pitch_deg"].opt_f(max_deg.min(60.))?;
        let delay = spec["delay_s"].opt_f(0.)?;
        let duration = spec["duration_s"].opt_f(0.35)?;
        if !(0.0..=180.).contains(&max_deg)
            || !(0.0..=180.).contains(&max_pitch)
            || delay < 0.
            || duration < 0.
        {
            return fail(
                "look_at needs max_deg and max_pitch_deg in 0..180 and nonnegative delay_s/duration_s",
            );
        }
        let mode = match spec["mode"].s() {
            Ok("aim") => crate::micro_motion::LookMode::Aim,
            _ => crate::micro_motion::LookMode::Additive,
        };
        let fire = trigger.map(|ti| fire_time(ti).unwrap_or(f64::INFINITY));
        out.push(Some(LookGoal {
            gaze,
            caps: [max_deg, max_pitch],
            target,
            weight,
            fire,
            delay,
            duration,
            mode,
        }));
    }
    Ok(out)
}

/// Shot-end world snapshot written by `state_out` and read by `initial_state`. `poses` are the
/// rendered actor poses at `end` (physics applied), one per actor.
#[allow(clippy::too_many_arguments)]
pub fn snapshot(
    actors: &[ActorView],
    poses: &[(crate::model::World, M)],
    fx: &WorldFx,
    paints: &[Option<&Materials>],
    lights: &[LocalLight],
    end: usize,
    fps: f64,
    sim_t: f64,
) -> J {
    let actors_json = arr(actors
        .iter()
        .zip(poses)
        .enumerate()
        .map(|(i, (a, (world, place)))| {
            let (clip, time) = a.timeline.active_clip(sim_t);
            let Tr { q, s, .. } = place.decomp();
            let mut row = obj([
                ("key", st(&a.label)),
                ("index", num(i)),
                ("model", a.spec["model"].clone()),
                ("pos", nums(place.1.a())),
                ("rot_xyzw", nums(q.a())),
                ("rot_deg", nums(euler_deg(q))),
                ("scale", nums(s.a())),
                ("clip", st(&clip)),
                ("clip_time_s", J::Num(time)),
            ]);
            let mut bones = obj([]);
            for (b, name) in a.model.names.iter().enumerate() {
                if !name.is_empty() && bones[name.as_str()] == J::Null {
                    bones[name.as_str()] = nums(place.pt(world[b].1).a());
                }
            }
            row["bones"] = bones;
            if let Some(r) = a.timeline.root() {
                row["root"] = obj([
                    ("bone", st(&a.model.names[r])),
                    ("pos", nums(place.pt(world[r].1).a())),
                    (
                        "yaw_deg",
                        J::Num(heading(
                            q * world[r].decomp().q * a.timeline.rest_q(r).inv(),
                        )),
                    ),
                ]);
            }
            row
        }));
    let lights_json = arr(lights.iter().enumerate().map(|(i, l)| {
        let mut row = obj([
            ("kind", st(if l.is_spot() { "spot" } else { "point" })),
            ("intensity", J::Num(l.intensity())),
            ("color", nums(l.color().a())),
            ("pos", nums(l.pos().a())),
        ]);
        row["id"] = l.id().map_or_else(|| st(&format!("#{i}")), st);
        row
    }));
    obj([
        ("formframe_state", num(1)),
        (
            "units",
            obj([
                ("pos", st("m")),
                ("rot_xyzw", st("quat_xyzw")),
                (
                    "rot_deg",
                    st("deg [x,y,z], q = Rz(z)*Ry(y)*Rx(x) as actors[].rot_deg"),
                ),
            ]),
        ),
        ("frame", num(end)),
        ("time_s", J::Num(end as f64 / fps)),
        ("fps", J::Num(fps)),
        ("actors", actors_json),
        ("lights", lights_json),
        (
            "materials",
            fx.material_state(end, crate::keys::frame(sim_t, fps), paints),
        ),
        ("triggers", fx.trigger_state(end)),
    ])
}

/// Measured IK reach error and gaze turn per actor (No Silent Override: reported, never altered).
pub fn reports(
    actors: &[ActorView],
    start: usize,
    end: usize,
    fps: f64,
    clock: &crate::vfx::Clock,
) -> J {
    let mut res = obj([]);
    let mut ik = vec![];
    let mut look = vec![];
    for a in actors {
        let post = &a.timeline.post;
        for g in &post.iks {
            let (mut n, mut max, mut sum) = (0usize, 0f64, 0f64);
            let mut miss = crate::kinematics::ReachMiss::default();
            for f in start..=end {
                let t = clock.at(f as f64 / fps);
                let tq = a.timeline.quantize(t);
                let weight = g.envelope(tq * post.fps);
                if weight <= 0. {
                    continue;
                }
                // the chain as the solve sees it: gaze and later goals move it only afterwards
                let (raw, place) = a.timeline.at_raw(a.model, t);
                let [x, y, z] = g.ids.map(|i| place.pt(raw[i].1));
                miss.add(
                    f,
                    crate::kinematics::reach_deficit(x, y, z, g.target.at(tq)),
                );
                if weight < 0.999 {
                    continue;
                }
                let (world, place) = a.timeline.at(a.model, t);
                let err = (place.pt(world[g.ids[2]].1) - g.target.at(tq)).len();
                n += 1;
                max = max.max(err);
                sum += err;
            }
            let mut row = obj([
                ("actor", st(&a.label)),
                ("bones", arr(g.ids.iter().map(|&i| st(&a.model.names[i])))),
                ("frames_checked", num(n)),
                ("max_error_m", J::Num(max)),
                (
                    "mean_error_m",
                    J::Num(if n > 0 { sum / n as f64 } else { 0. }),
                ),
            ]);
            miss.fill(&mut row);
            ik.push(row);
        }
        if let Some(l) = &post.look {
            let (mut first, mut peak, mut last) = (None, 0f64, 0f64);
            for f in start..=end {
                let t = clock.at(f as f64 / fps);
                let (w1, _) = a.timeline.at(a.model, t);
                let (w0, _) = a.timeline.at_raw(a.model, t);
                let d = w1[l.gaze.head]
                    .decomp()
                    .q
                    .dot(w0[l.gaze.head].decomp().q)
                    .abs()
                    .min(1.);
                let deg = 2. * d.acos().to_degrees();
                if deg > 0.5 && first.is_none() {
                    first = Some(f);
                }
                peak = peak.max(deg);
                last = deg;
            }
            let mut row = obj([
                ("actor", st(&a.label)),
                ("head", st(&a.model.names[l.gaze.head])),
                ("max_turn_deg", J::Num(peak)),
                ("end_turn_deg", J::Num(last)),
            ]);
            row["first_turn_frame"] = first.map_or(J::Null, num);
            row["fire_time_s"] = l.fire.filter(|t| t.is_finite()).map_or(J::Null, J::Num);
            if let Ok(id) = a.spec["look_at"]["on_trigger"].s() {
                row["on_trigger"] = st(id);
            }
            look.push(row);
        }
    }
    if !ik.is_empty() {
        res["ik_report"] = arr(ik);
    }
    if !look.is_empty() {
        res["look_at_report"] = arr(look);
    }
    res
}

/// Model-free structural checks for `ik_targets[]` entries (shot or clip-edit).
pub fn validate_ik(g: &J, shot: bool) -> R<()> {
    if g["bones"].items()?.len() != 3 {
        return fail("ik_targets.bones needs [upper, lower, end] bone names");
    }
    let has_pos = g["target_pos"] != J::Null;
    let has_ref = g["target_actor"] != J::Null || g["target_bone"] != J::Null;
    if has_pos == has_ref {
        return fail("ik_targets needs exactly one of target_pos or target_actor/target_bone");
    }
    if !shot && g["target_actor"] != J::Null {
        return fail(
            "clip-edit ik_targets use target_pos or target_bone (target_actor is shot-only)",
        );
    }
    if g["from_frame"] != J::Null
        && g["to_frame"] != J::Null
        && g["to_frame"].u()? < g["from_frame"].u()?
    {
        return fail("ik_targets to_frame precedes from_frame");
    }
    crate::kinematics::weight(&g["weight"])?;
    Ok(())
}

/// Actor keys for preflight and the final scene, including actors added by scene hooks.
pub(crate) fn actor_specs(j: &J) -> R<(Vec<&J>, Vec<String>)> {
    let specs: Vec<&J> = std::iter::once(j)
        .filter(|j| j["model"] != J::Null || j["mesh_sequence"] != J::Null)
        .chain(j["actors"].list()?)
        .collect();
    let labels: Vec<String> = specs
        .iter()
        .enumerate()
        .map(|(i, a)| a["label"].s().map_or_else(|_| i.to_string(), str::to_owned))
        .collect();
    let mut seen = std::collections::BTreeMap::new();
    for (i, label) in labels.iter().enumerate() {
        if let Some(first) = seen.insert(label, i) {
            return fail(&format!(
                "duplicate actor label '{label}' for actors {first} and {i}; give each actor a unique label (defaults to its index)"
            ));
        }
    }
    crate::shot::check_report_keys(j, &labels)?;
    Ok((specs, labels))
}

/// Model-free validation of the shot world-continuity fields (run by `validate::request`).
pub fn validate(j: &J) -> R<()> {
    let (specs, labels) = actor_specs(j)?;
    let fx = WorldFx::parse(j, labels.clone(), &[])?;
    for (i, a) in specs.iter().enumerate() {
        for g in a["ik_targets"].list()? {
            validate_ik(g, true)?;
            if let Ok(t) = g["target_actor"].s() {
                actor_index(&labels, t)?;
            }
        }
        let look = &a["look_at"];
        if *look != J::Null {
            if look["target"] != J::Null && look["target_actor"] != J::Null {
                return fail("look_at accepts target or target_actor, not both");
            }
            if look["target"] == J::Null
                && look["target_actor"] == J::Null
                && look["on_trigger"] == J::Null
            {
                return fail("look_at needs target, target_actor or on_trigger");
            }
            if let Ok(t) = look["target_actor"].s() {
                actor_index(&labels, t)?;
            }
            if let Ok(id) = look["on_trigger"].s() {
                fx.trigger_index(id)?;
            }
        }
        if a["inherit_state"] == J::Bool(true) && j["initial_state"] == J::Null {
            return fail(&format!("actors[{i}].inherit_state requires initial_state"));
        }
        if a["beats"]
            .list()?
            .first()
            .is_some_and(|b| b["chain_root"] == J::Bool(true))
        {
            return fail("chain_root needs a previous beat to continue from");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actor_keys_reject_duplicates_before_model_loading() {
        for second in [r#""label":"same","#, ""] {
            let first = if second.is_empty() { "1" } else { "same" };
            let mut job = parse(format!(
                r#"{{"op":"shot","model":"a.glb","label":"{first}","actors":[{{{second}"model":"b.glb"}}],"passes":[],"trajectory_out":"path.json"}}"#
            ).as_bytes()).unwrap();
            for dry in [true, false] {
                job["dry_run"] = J::Bool(dry);
                let error = crate::validate::request(&job).unwrap_err().to_string();
                assert!(
                    error.contains("duplicate actor label") && error.contains(first),
                    "{error}"
                );
                let runtime = crate::shot::execute(&job, |_| panic!("loaded an ambiguous cast"));
                assert_eq!(runtime.unwrap_err().to_string(), error);
            }
        }
    }

    #[test]
    fn actor_keys_reserve_only_the_reported_table_metadata() {
        let mut job = parse(br#"{"op":"shot","dry_run":true,"model":"a.glb","actors":[{"model":"b.glb"}],"frame":0,"output":"still.png"}"#).unwrap();
        for key in ["cols", "screen", "luma", "hf"] {
            job["label"] = st(key);
            let error = crate::validate::request(&job).unwrap_err().to_string();
            assert!(
                error.contains("frames_report") && error.contains(key),
                "{error}"
            );
        }
        job["frames_report"] = J::Bool(false);
        crate::validate::request(&job).unwrap();
        job["frames_report"] = parse(br#"{"subject":1,"actors":[1]}"#).unwrap();
        crate::validate::request(&job).unwrap();
        job["frames_report"]["points"] = parse(br#"[{"id":"cols","pos":[0,0,0]}]"#).unwrap();
        let error = crate::validate::request(&job).unwrap_err().to_string();
        assert!(error.contains("frames_report.points[0].id"), "{error}");
        job["passes"] = arr([st("depth")]);
        crate::validate::request(&job).unwrap();
    }

    fn actor_q(rot_deg: [f64; 3]) -> Q {
        crate::assemble::transform(&obj([("rot_deg", nums(rot_deg))]))
            .unwrap()
            .q
    }

    #[test]
    fn euler_deg_inverts_actor_rot_deg() {
        for r in [
            [0., 0., 0.],
            [20., 35., -15.],
            [-170., 80., 120.],
            [0., 135., 0.],
            [10., 90., 30.],
            [-45., -90., 60.],
        ] {
            let q = actor_q(r);
            let e = euler_deg(q);
            assert!(e[1].abs() <= 90. + 1e-9, "{r:?} -> {e:?}");
            assert!(q.dot(actor_q(e)).abs() > 1. - 1e-12, "{r:?} -> {e:?}");
        }
    }

    #[test]
    fn rootless_actor_inherits_heading_beyond_90_deg() {
        let q = actor_q([0., 135., 0.]);
        let row = obj([
            ("key", st("prop")),
            ("index", num(0)),
            ("pos", nums([1., 0., 2.])),
            ("rot_xyzw", nums(q.a())),
            ("rot_deg", nums(euler_deg(q))),
        ]);
        let state = obj([("actors", arr([row]))]);
        let (pos, yaw, ground, _) = inherit_actor(&state, "prop", 0).unwrap();
        assert!((yaw - 135.).abs() < 1e-9, "{yaw}");
        assert_eq!((pos.a(), ground), ([1., 0., 2.], 0.));
    }

    #[test]
    fn material_state_omits_unkeyed_fields_for_wildcards() {
        let mut model = crate::model::Model {
            deps: vec![],
            doc: obj([
                ("asset", obj([("version", st("2.0"))])),
                (
                    "materials",
                    arr([
                        obj([
                            ("name", st("cel_armor_chest")),
                            (
                                "pbrMetallicRoughness",
                                obj([
                                    ("baseColorFactor", nums([0.86, 0.88, 0.92, 1.0])),
                                    ("roughnessFactor", J::Num(0.42)),
                                ]),
                            ),
                        ]),
                        obj([
                            ("name", st("cel_armor_cape")),
                            (
                                "pbrMetallicRoughness",
                                obj([
                                    ("baseColorFactor", nums([0.15, 0.20, 0.70, 1.0])),
                                    ("roughnessFactor", J::Num(0.85)),
                                ]),
                            ),
                        ]),
                    ]),
                ),
            ]),
            bin: vec![],
            names: vec!["root".into()],
            parent: vec![None],
            order: vec![0],
            rest: vec![Tr::default()],
            meshes: vec![
                crate::model::Mesh {
                    targets: vec![],
                    defaults: vec![],
                    material: Some(0),
                    double_sided: false,
                    uv: vec![],
                    node: 0,
                    verts: vec![],
                    normals: vec![],
                    colors: vec![],
                    shell_mask: vec![],
                    triangles: vec![],
                    weights: vec![],
                    binds: vec![],
                },
                crate::model::Mesh {
                    targets: vec![],
                    defaults: vec![],
                    material: Some(1),
                    double_sided: false,
                    uv: vec![],
                    node: 0,
                    verts: vec![],
                    normals: vec![],
                    colors: vec![],
                    shell_mask: vec![],
                    triangles: vec![],
                    weights: vec![],
                    binds: vec![],
                },
            ],
        };
        let _ = &mut model;
        let paints = Materials::load_budget(&model, &J::Null, 0).unwrap();
        let shot = obj([(
            "material_keys",
            arr([obj([
                ("frame", num(0)),
                ("match", st("cel_armor*")),
                ("emissive", nums([0.0, 0.0, 0.0])),
            ])]),
        )]);
        let fx = WorldFx::parse(&shot, vec!["knight".into()], &[&model]).unwrap();
        let mats = fx.material_state(0, 0.0, &[Some(&paints)]);
        let items = mats.list().unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["match"].s().unwrap(), "cel_armor*");
        assert!(items[0]["emissive"] != J::Null);
        assert_eq!(items[0]["color"], J::Null);
        assert_eq!(items[0]["roughness"], J::Null);
    }

    #[test]
    fn inherit_job_respects_color_and_roughness_material_overrides() {
        let dir =
            std::env::temp_dir().join(format!("ff_shot_world_inherit_test_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let state_path = dir.join("cut1_state.json");
        let state = obj([
            ("formframe_state", num(1)),
            ("lights", arr([])),
            ("actors", arr([])),
            ("triggers", arr([])),
            (
                "materials",
                arr([obj([
                    ("match", st("cel_armor*")),
                    ("emissive", nums([2.0, 0.5, 0.1])),
                    ("color", nums([0.86, 0.88, 0.92])),
                    ("roughness", J::Num(0.42)),
                ])]),
            ),
        ]);
        std::fs::write(&state_path, state.dump()).unwrap();

        let cut2 = obj([
            ("initial_state", st(&state_path.to_string_lossy())),
            (
                "material_overrides",
                arr([obj([
                    ("match", st("cel_armor*")),
                    ("color", nums([0.95, 0.1, 0.1])),
                    ("roughness", J::Num(0.8)),
                ])]),
            ),
        ]);
        let (inherited, _) = inherit_job(&cut2).unwrap().unwrap();
        let _ = std::fs::remove_dir_all(&dir);

        let keys = inherited["material_keys"].list().unwrap();
        assert_eq!(keys.len(), 1);
        assert_eq!(keys[0]["match"].s().unwrap(), "cel_armor*");
        assert!(keys[0]["emissive"] != J::Null);
        assert_eq!(keys[0]["color"], J::Null);
        assert_eq!(keys[0]["roughness"], J::Null);
    }
}
