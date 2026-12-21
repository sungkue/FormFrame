use crate::{
    R, fail,
    json::*,
    math::*,
    model::{Clip, Model, World},
};
use std::{
    collections::BTreeMap,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

/// Name-matched pose transfer from an external GLB skeleton onto the actor skeleton.
struct Ext {
    model: Arc<Model>,
    map: Vec<Option<usize>>,
    same: bool,
    main_rest_wq: Vec<Q>,
    ext_rest_wq: Vec<Q>,
    root: Option<(usize, usize)>,
    scale: f64,
}
impl Ext {
    fn new(main: &Model, ext: Arc<Model>, main_root: Option<usize>) -> R<Self> {
        let same = ext.names == main.names && ext.parent == main.parent;
        let mut index: BTreeMap<&str, Option<usize>> = BTreeMap::new();
        for (i, n) in ext.names.iter().enumerate() {
            index
                .entry(n.as_str())
                .and_modify(|v| *v = None)
                .or_insert(Some(i));
        }
        let map: Vec<Option<usize>> = main
            .names
            .iter()
            .map(|n| index.get(n.as_str()).copied().flatten())
            .collect();
        if !same && map.iter().all(Option::is_none) {
            return fail("beat model shares no bone names with the actor model");
        }
        let main_rest = main.world(&main.rest);
        let ext_rest = ext.world(&ext.rest);
        let root = main_root.and_then(|r| map[r].map(|k| (r, k)));
        let scale = root
            .map(|(r, k)| {
                let (a, b) = (main_rest[r].1.1, ext_rest[k].1.1);
                if a.abs() > 1e-6 && b.abs() > 1e-6 {
                    a / b
                } else {
                    1.
                }
            })
            .unwrap_or(1.);
        Ok(Self {
            main_rest_wq: main_rest.iter().map(|w| w.decomp().q).collect(),
            ext_rest_wq: ext_rest.iter().map(|w| w.decomp().q).collect(),
            model: ext,
            map,
            same,
            root,
            scale,
        })
    }
    fn retarget(&self, main: &Model, src: &[Tr]) -> Vec<Tr> {
        if self.same {
            return src.to_vec();
        }
        let ext_w = self.model.world(src);
        let mut out = main.rest.clone();
        let mut wq = vec![Q::default(); main.rest.len()];
        for &i in &main.order {
            let parent_q = main.parent[i].map_or(Q::default(), |p| wq[p]);
            let target = if let Some(k) = self.map[i] {
                let delta = ext_w[k].decomp().q * self.ext_rest_wq[k].inv();
                (delta * self.main_rest_wq[i]).unit()
            } else {
                (parent_q * main.rest[i].q).unit()
            };
            out[i].q = (parent_q.inv() * target).unit();
            wq[i] = target;
        }
        if let Some((r, k)) = self.root {
            out[r].t = main.rest[r].t + (src[k].t - self.model.rest[k].t) * self.scale;
        }
        out
    }
}

struct Source {
    name: String,
    clip: Clip,
    ext: Option<Arc<Ext>>,
}

struct Beat {
    start: f64,
    end: f64,
    src: usize,
    speed: f64,
    clip_t0: f64,
    clip_t1: Option<f64>,
    repeat: bool,
    from: [f64; 4],
    to: [f64; 4],
    ease: J,
    fade: f64,
    chain: bool,
    origin: Tr,
    transition: Transition,
}

struct WallPlane {
    point: V,
    normal: V,
    margin: f64,
    soft_zone: f64,
}

struct BoundsClamp {
    min_x: Option<f64>,
    max_x: Option<f64>,
    min_z: Option<f64>,
    max_z: Option<f64>,
    margin: f64,
    soft_zone: f64,
    walls: Vec<WallPlane>,
}

fn c1_halfspace_clamp(d: f64, margin: f64, soft_zone: f64) -> f64 {
    if soft_zone <= 1e-9 {
        return d.max(margin);
    }
    let h = soft_zone;
    if d >= margin + h {
        d
    } else if d <= margin - h {
        margin
    } else {
        margin + (d - (margin - h)).powi(2) / (4.0 * h)
    }
}

impl BoundsClamp {
    fn parse(bc: &J) -> R<Option<Self>> {
        if *bc == J::Null {
            return Ok(None);
        }
        bc.obj()?;
        let margin = bc["margin"].opt_f(0.0)?;
        if !margin.is_finite() || margin < 0.0 {
            return fail("bounds_clamp margin must be >= 0");
        }
        let soft_zone = bc["soft_zone"].opt_f(0.0)?;
        if !soft_zone.is_finite() || soft_zone < 0.0 {
            return fail("bounds_clamp soft_zone must be >= 0");
        }
        let opt_bound = |key: &str| -> R<Option<f64>> {
            if bc[key] == J::Null {
                Ok(None)
            } else {
                let v = bc[key].f()?;
                if !v.is_finite() {
                    return fail("bounds_clamp bound must be finite");
                }
                Ok(Some(v))
            }
        };
        let min_x = opt_bound("min_x")?;
        let max_x = opt_bound("max_x")?;
        let min_z = opt_bound("min_z")?;
        let max_z = opt_bound("max_z")?;
        if let (Some(lo), Some(hi)) = (min_x, max_x)
            && hi - lo < 2.0 * margin
        {
            return fail("bounds_clamp max_x - min_x must be >= 2 * margin");
        }
        if let (Some(lo), Some(hi)) = (min_z, max_z)
            && hi - lo < 2.0 * margin
        {
            return fail("bounds_clamp max_z - min_z must be >= 2 * margin");
        }
        let mut walls = Vec::new();
        for w in bc["walls"].list()? {
            w.obj()?;
            let pt = w["point"].numbers::<3>()?;
            if pt.iter().any(|x| !x.is_finite()) {
                return fail("bounds_clamp wall point must be finite");
            }
            let nr = w["normal"].numbers::<3>()?;
            if nr.iter().any(|x| !x.is_finite()) {
                return fail("bounds_clamp wall normal must be finite");
            }
            let n = V::from(nr);
            if !n.len().is_finite() || n.len() <= 1e-9 {
                return fail("bounds_clamp wall normal must be nonzero");
            }
            let w_margin = w["margin"].opt_f(margin)?;
            if !w_margin.is_finite() || w_margin < 0.0 {
                return fail("bounds_clamp wall margin must be >= 0");
            }
            let w_soft = w["soft_zone"].opt_f(soft_zone)?;
            if !w_soft.is_finite() || w_soft < 0.0 {
                return fail("bounds_clamp wall soft_zone must be >= 0");
            }
            walls.push(WallPlane {
                point: V::from(pt),
                normal: n.unit(),
                margin: w_margin,
                soft_zone: w_soft,
            });
        }
        Ok(Some(Self {
            min_x,
            max_x,
            min_z,
            max_z,
            margin,
            soft_zone,
            walls,
        }))
    }

    fn clamp_point(&self, mut p: V) -> V {
        let hx = match (self.min_x, self.max_x) {
            (Some(lo), Some(hi)) => self.soft_zone.min((0.5 * (hi - lo) - self.margin).max(0.0)),
            _ => self.soft_zone,
        };
        let hz = match (self.min_z, self.max_z) {
            (Some(lo), Some(hi)) => self.soft_zone.min((0.5 * (hi - lo) - self.margin).max(0.0)),
            _ => self.soft_zone,
        };
        for _ in 0..2 {
            for wall in &self.walls {
                let d = (p - wall.point).dot(wall.normal);
                let d_new = c1_halfspace_clamp(d, wall.margin, wall.soft_zone);
                if d_new > d {
                    p = p + wall.normal * (d_new - d);
                }
            }
            if let Some(min_x) = self.min_x {
                p.0 = min_x + c1_halfspace_clamp(p.0 - min_x, self.margin, hx);
            }
            if let Some(max_x) = self.max_x {
                p.0 = max_x - c1_halfspace_clamp(max_x - p.0, self.margin, hx);
            }
            if let Some(min_z) = self.min_z {
                p.2 = min_z + c1_halfspace_clamp(p.2 - min_z, self.margin, hz);
            }
            if let Some(max_z) = self.max_z {
                p.2 = max_z - c1_halfspace_clamp(max_z - p.2, self.margin, hz);
            }
        }
        p
    }
}

enum Transition {
    Crossfade,
    Inertialize {
        frames: usize,
        offset: Option<crate::anim_layers::Inertial>,
    },
}

/// World-space target sampled per timeline frame (sim time × fps).
pub enum Track {
    Static(V),
    Samples(Vec<(f64, V)>),
}
impl Track {
    pub fn at(&self, t: f64) -> V {
        match self {
            Track::Static(v) => *v,
            Track::Samples(s) => {
                let i = s.partition_point(|(st, _)| *st <= t);
                if i == 0 {
                    return s[0].1;
                }
                if i >= s.len() {
                    return s[s.len() - 1].1;
                }
                let (a, b) = (s[i - 1], s[i]);
                let u = if b.0 > a.0 {
                    (t - a.0) / (b.0 - a.0)
                } else {
                    0.
                };
                a.1.lerp(b.1, u.clamp(0., 1.))
            }
        }
    }
}

// Explicit actor goals keep their world-space pole. Script goals are appended last.
fn ik_pole(fixed: Option<V>, tracks: &[Track], first: usize, i: usize, t: f64) -> Option<V> {
    i.checked_sub(first)
        .and_then(|k| tracks.get(k))
        .map(|p| p.at(t))
        .or(fixed)
}

pub struct IkGoal {
    pub ids: [usize; 3],
    pub target: Track,
    pub pole: Option<V>,
    pub weight: f64,
    pub from: f64,
    pub to: f64,
    pub ease_in: f64,
    pub ease_out: f64,
}
impl IkGoal {
    pub fn envelope(&self, frame: f64) -> f64 {
        if frame < self.from - 1e-9 || frame > self.to + 1e-9 {
            return 0.;
        }
        let ramp = |d: f64, k: f64| {
            if k <= 0. {
                1.
            } else {
                crate::timeline::smoothstep(d / k)
            }
        };
        self.weight
            * ramp(frame - self.from, self.ease_in).min(ramp(self.to - frame, self.ease_out))
    }
}

pub struct LookGoal {
    pub(crate) gaze: crate::micro_motion::Gaze,
    /// [yaw, pitch] limits (deg) in the gaze base frame.
    pub caps: [f64; 2],
    pub target: Track,
    pub weight: f64,
    /// Timeline seconds at which the gaze starts turning; `None` means always on.
    pub fire: Option<f64>,
    pub delay: f64,
    pub duration: f64,
    pub(crate) mode: crate::micro_motion::LookMode,
}
impl LookGoal {
    pub fn envelope(&self, t: f64) -> f64 {
        let Some(fire) = self.fire else {
            return self.weight;
        };
        let start = fire + self.delay;
        if t < start {
            return 0.;
        }
        if self.duration <= 0. {
            return self.weight;
        }
        self.weight * crate::timeline::smoothstep((t - start) / self.duration)
    }
}

#[derive(Default)]
pub struct Post {
    pub(crate) contact: Option<Box<crate::acting::contact::Track>>,
    pub fps: f64,
    pub iks: Vec<IkGoal>,
    pub look: Option<LookGoal>,
    pub(crate) gaze: Option<crate::acting::GazeTrack>,
    /// Largest gaze angle (deg, as f64 bits) asked past the look limits in any pose evaluated so
    /// far; poses are evaluated on many threads, and the largest one is the same in any order.
    // shortcut: also counts poses evaluated outside the rendered range (follow camera before start,
    // physics ticks), so the angle may not show in an output frame; track per frame if that matters.
    look_unreached: AtomicU64,
}
impl Post {
    /// Largest gaze angle (deg) asked past the look caps (`LookGoal.caps`), if any.
    pub fn look_unreached(&self) -> Option<f64> {
        let deg = f64::from_bits(self.look_unreached.load(Ordering::Relaxed));
        (deg > 0.).then_some(deg)
    }
}

type LocomotionReport = (J, Vec<(String, J, J, &'static str)>);

pub struct Timeline {
    pub(crate) lips: Option<crate::shot::direct::Lips>,
    /// Actor offset * rot_deg * scale; scale alone once a 6-DOF solve owns position and attitude.
    base: M,
    /// `motion_6dof`: world translation of the solve frame (the actor offset).
    origin: V,
    /// `flight_6dof`: `(offset, scale)` placement taken on when shot attaches the solved anchor.
    flight_frame: Option<(V, M)>,
    sources: Vec<Source>,
    beats: Vec<Beat>,
    motion_6dof: Option<crate::dynamics::solver6dof::Trajectory6Dof>,
    travel: [[f64; 3]; 2],
    quant: Option<f64>,
    /// Roles and character frame of the actor model, `rig_roles` applied.
    pub(crate) body: crate::body::Body,
    /// Pelvis, else its top ancestor, else the first node: a boneless model (rocket, prop) keeps a root.
    root: Option<usize>,
    /// A mesh of the actor model is bound to joints.
    skinned: bool,
    rest_wq: Vec<Q>,
    pub post: Post,
    anchor: Option<crate::ext::WorldTransformFn>,
    pub(crate) physics_pose: Option<crate::ext::ActorPoseFn>,
    additive: Vec<crate::anim_layers::Additive>,
    acting: Option<crate::acting::Layer>,
    /// `locomotion`: the plan report and the caller values it did not reach (`adjusted` rows).
    loco: Option<LocomotionReport>,
    /// `locomotion`: the planted spans per contact node (`formframe_events`: fps, foot_contacts).
    loco_events: J,
    bounds_clamp: Option<BoundsClamp>,
    fps: f64,
}
fn interpolate(a: Tr, b: Tr, t: f64) -> Tr {
    Tr {
        t: a.t.lerp(b.t, t),
        q: a.q.slerp(b.q, t),
        s: a.s.lerp(b.s, t),
    }
}
fn compose(a: Tr, b: Tr) -> Tr {
    Tr {
        t: a.t + a.q.rot(b.t),
        q: (a.q * b.q).unit(),
        s: b.s,
    }
}
pub fn yaw_q(deg: f64) -> Q {
    let half = deg.to_radians() * 0.5;
    Q(V::Y * half.sin(), half.cos())
}
/// Heading (degrees about +Y) of a rotation applied to +Z.
pub fn heading(q: Q) -> f64 {
    let f = q.rot(V(0., 0., 1.));
    f.0.atan2(f.2).to_degrees()
}
/// Root/hips bone used for chaining, retarget root motion and state snapshots.
pub(crate) fn root_bone(body: &crate::body::Body) -> Option<usize> {
    body.pelvis.or(body.root)
}
fn default_loader(p: &Path) -> R<Arc<Model>> {
    Ok(Arc::new(Model::load(p)?))
}
/// The actor's `key` 6-DOF block with the actor `rot_deg` as its initial attitude: the solve
/// owns the actor's rotation, so `rot_deg` seeds it instead of turning the solved frame.
pub fn solver_spec(actor: &J, key: &str) -> R<J> {
    let mut spec = actor[key].clone();
    if actor["rot_deg"] != J::Null {
        spec.obj()?;
        if spec["rot_deg"] != J::Null {
            return fail(&format!(
                "{key}: give the initial attitude once, as the actor rot_deg or {key}.rot_deg"
            ));
        }
        spec["rot_deg"] = actor["rot_deg"].clone();
    }
    Ok(spec)
}
impl Timeline {
    pub fn new(j: &J, m: &Model) -> R<Self> {
        Self::with_loader(j, m, &mut default_loader)
    }
    pub fn with_loader(j: &J, m: &Model, load: &mut dyn FnMut(&Path) -> R<Arc<Model>>) -> R<Self> {
        let place = crate::assemble::transform(j)?;
        let (motion, flight) = (j["motion_6dof"] != J::Null, j["flight_6dof"] != J::Null);
        if motion && flight {
            return fail("an actor takes one 6-DOF solve: motion_6dof or flight_6dof, not both");
        }
        if (motion || flight) && j["inherit_state"] == J::Bool(true) {
            return fail(
                "inherit_state cannot re-anchor a motion_6dof/flight_6dof actor: the solve owns its world placement; copy the inherited root into motion_6dof.pos or flight_6dof.position instead",
            );
        }
        if let Some(f) = ["mode", "bone"]
            .into_iter()
            .find(|f| j["motion_6dof"][*f] != J::Null)
        {
            return fail(&format!(
                "motion_6dof.{f} is a clip-edit solve_6dof field; shot actors do not read it"
            ));
        }
        // world = translate(offset) * solve(t) * scale; rot_deg is the solve's initial attitude (solver_spec).
        let driven = (
            place.t,
            Tr {
                s: place.s,
                ..Tr::default()
            }
            .mat(),
        );
        let (origin, base) = if motion {
            driven
        } else {
            (V::default(), place.mat())
        };
        let body = crate::body::Body::resolve(m, &j["rig_roles"], "actors[].rig_roles")?;
        let root = root_bone(&body).or_else(|| m.order.first().copied());
        let initial = j["clip"].s().unwrap_or("@rest");
        let mut keys: Vec<(String, String)> = vec![(String::new(), initial.to_owned())];
        let mut travel = [[0.; 3]; 2];
        let mut loco = None;
        let mut loco_events = J::Null;
        let base_source = if j["locomotion"] == J::Null {
            Source {
                name: initial.to_owned(),
                clip: m.clip(initial)?,
                ext: None,
            }
        } else {
            if let Some(f) = ["clip", "beats", "motion_6dof", "flight_6dof"]
                .into_iter()
                .find(|f| j[*f] != J::Null)
            {
                return fail(&format!(
                    "locomotion: an actor takes one base-pose source; got locomotion and {f}, accepted: locomotion without clip, beats, motion_6dof, flight_6dof"
                ));
            }
            let fps = j["locomotion"]["fps"].opt_f(60.)?;
            // bones the spring chains drive stay out of the synthesized pose
            let mut skip = vec![];
            for c in j["spring_chains"].list()? {
                let bones = if c["Bones"] != J::Null {
                    &c["Bones"]
                } else {
                    &c["bones"]
                };
                for b in bones.list()? {
                    skip.push(m.id(b.s()?)?);
                }
            }
            let built = crate::locomotion::build(m, &j["locomotion"], &body, fps, 9.81, &skip)?;
            let mut clip = Clip::from_poses(m, fps, &built.poses);
            clip.duration = clip.duration.max(built.duration);
            travel = built.travel;
            loco = Some((built.report, built.adjusted));
            loco_events = built.events;
            Source {
                name: "@locomotion".to_owned(),
                clip,
                ext: None,
            }
        };
        let mut sources = vec![base_source];
        let mut exts: BTreeMap<String, Arc<Ext>> = BTreeMap::new();
        let mut beats: Vec<Beat> = vec![];
        let mut last = [0.; 4];
        for b in j["beats"].list()? {
            let (start, end) = (b["t0"].f()?, b["t1"].f()?);
            let speed = b["speed"].opt_f(1.)?;
            let clip_t0 = b["clip_t0"].opt_f(0.)?;
            if !clip_t0.is_finite() || clip_t0 < 0. {
                return fail("invalid beat clip_t0");
            }
            let clip_t1 = if b["clip_t1"] == J::Null {
                None
            } else {
                let t1 = b["clip_t1"].f()?;
                if !t1.is_finite() {
                    return fail("invalid beat clip_t1");
                }
                if t1 < clip_t0 {
                    return fail("beat clip_t1 must be >= clip_t0");
                }
                Some(t1)
            };
            let mut fade = b["crossfade_s"].opt_f(0.)?;
            let transition = match b["transition_mode"].s().unwrap_or("crossfade") {
                "crossfade" => Transition::Crossfade,
                "inertialize" => {
                    if b["crossfade_s"] != J::Null {
                        return fail("inertialize cannot be combined with crossfade_s");
                    }
                    Transition::Inertialize {
                        frames: b["transition_frames"].opt_u(8)?,
                        offset: None,
                    }
                }
                _ => return fail("invalid transition_mode"),
            };
            if start < 0. || end <= start || speed < 0. || fade < 0. || fade > end - start {
                return fail("invalid beat times, speed or crossfade_s");
            }
            if let Some(prev) = beats.last() {
                if start <= prev.start || end <= prev.end {
                    return fail("beat start and end times must increase");
                }
                if matches!(transition, Transition::Crossfade) {
                    fade = fade.max(prev.end - start);
                }
            }
            let chain = if b["chain_root"] == J::Null {
                false
            } else {
                b["chain_root"].flag()?
            };
            if chain && beats.is_empty() {
                return fail("chain_root needs a previous beat to continue from");
            }
            let from = if b["from"] != J::Null {
                b["from"].numbers()?
            } else if chain {
                [0.; 4]
            } else {
                last
            };
            last = if b["to"] == J::Null {
                from
            } else {
                b["to"].numbers()?
            };
            if !((end - start) * speed).is_finite()
                || (0..4).any(|i| !(last[i] - from[i]).is_finite())
            {
                return fail("beat movement or playback time exceeds numeric range");
            }
            let name = b["clip"].s()?;
            let model_key = b["model"].s().unwrap_or("").to_owned();
            let key = (model_key.clone(), name.to_owned());
            let src = if let Some(i) = keys.iter().position(|k| *k == key) {
                i
            } else {
                let (clip, ext) = if model_key.is_empty() {
                    (m.clip(name)?, None)
                } else {
                    let ext = if let Some(e) = exts.get(&model_key) {
                        e.clone()
                    } else {
                        let other = load(Path::new(&model_key))?;
                        let e = Arc::new(Ext::new(m, other, root)?);
                        exts.insert(model_key.clone(), e.clone());
                        e
                    };
                    (ext.model.clip(name)?, Some(ext))
                };
                sources.push(Source {
                    name: name.to_owned(),
                    clip,
                    ext,
                });
                keys.push(key);
                sources.len() - 1
            };
            crate::timeline::ease(&b["ease"], 0.5)?;
            beats.push(Beat {
                start,
                end,
                src,
                speed,
                clip_t0,
                clip_t1,
                repeat: if b["loop"] == J::Null {
                    false
                } else {
                    b["loop"].flag()?
                },
                from,
                to: last,
                ease: b["ease"].clone(),
                fade,
                chain,
                origin: Tr::default(),
                transition,
            });
        }
        let quant = if j["sample_fps"] == J::Null {
            None
        } else {
            let s = j["sample_fps"].f()?;
            if !s.is_finite() || s <= 0. {
                return fail(&format!(
                    "sample_fps: got {s}, expected a finite number > 0"
                ));
            }
            Some(s)
        };
        let motion_6dof = if motion {
            let fallback_dur = j["motion_6dof"]["duration_s"].opt_f(10.0)?;
            Some(crate::dynamics::solver6dof::solve(
                &solver_spec(j, "motion_6dof")?,
                24.0,
                fallback_dur,
            )?)
        } else {
            None
        };
        let bounds_clamp = BoundsClamp::parse(&j["bounds_clamp"])?;
        let rest = m.world(&m.rest);
        let mut tl = Self {
            base,
            origin,
            flight_frame: flight.then_some(driven),
            sources,
            beats,
            motion_6dof,
            travel,
            quant,
            body,
            root,
            skinned: m.meshes.iter().any(|mesh| !mesh.binds.is_empty()),
            rest_wq: rest.iter().map(|w| w.decomp().q).collect(),
            post: Post::default(),
            anchor: None,
            lips: None,
            physics_pose: None,
            additive: crate::anim_layers::Additive::parse(m, &j["additive_layers"])?,
            acting: None,
            loco,
            loco_events,
            bounds_clamp,
            fps: 30.,
        };
        tl.resolve_chains(m);
        let mut travel = tl.travel;
        for b in &tl.beats {
            for p in [b.from, b.to] {
                let p = b.origin.t + b.origin.q.rot(V(p[0], p[1], p[2]));
                for (i, x) in p.a().into_iter().enumerate() {
                    travel[0][i] = travel[0][i].min(x);
                    travel[1][i] = travel[1][i].max(x);
                }
            }
        }
        tl.travel = travel;
        tl.set_fps(m, 30.);
        Ok(tl)
    }
    pub fn set_fps(&mut self, m: &Model, fps: f64) {
        self.fps = fps;
        for index in 0..self.beats.len() {
            let frames = match self.beats[index].transition {
                Transition::Inertialize { frames, .. } => frames,
                Transition::Crossfade => continue,
            };
            let start = self.beats[index].start;
            let dt = 1. / fps;
            let before = self.base_pose(m, start - dt).0;
            let last = self.base_pose(m, start - 1e-9).0;
            let (dst0, time2, _) = self.sample(index + 1, start);
            let (dst1, time3, _) = self.sample(index + 1, start + dt);
            let next0 = self.source_pose(m, dst0, time2);
            let next1 = self.source_pose(m, dst1, time3);
            let mut offset = crate::anim_layers::Inertial::new(
                &before,
                &last,
                &next0,
                &next1,
                dt,
                frames as f64 / fps,
            );
            if self.beats[index].chain
                && let Some(root) = self.root()
            {
                offset.remove_root_motion(m, &next0, root);
            }
            self.beats[index].transition = Transition::Inertialize {
                frames,
                offset: Some(offset),
            };
        }
    }
    fn resolve_chains(&mut self, m: &Model) {
        for k in 0..self.beats.len() {
            if !self.beats[k].chain {
                continue;
            }
            let t = self.beats[k].start;
            // Previous beat (sample index k) evaluated at the start of the chained beat.
            let (src, time, place) = self.sample(k, t);
            let Some(root) = self.root() else {
                // No hips/pelvis: continue from the previous beat's placement instead.
                self.beats[k].origin = place;
                continue;
            };
            let prev = m.world(&self.source_pose(m, src, time));
            let prev_pos = place.mat().pt(prev[root].1);
            let prev_heading = heading(place.q * prev[root].decomp().q * self.rest_wq[root].inv());
            let next_src = self.beats[k].src;
            let next = m.world(&self.source_pose(m, next_src, self.sample(k + 1, t).1));
            let next_heading = heading(next[root].decomp().q * self.rest_wq[root].inv());
            let q = yaw_q(prev_heading - next_heading);
            let p = q.rot(next[root].1);
            self.beats[k].origin = Tr {
                t: V(prev_pos.0 - p.0, place.t.1, prev_pos.2 - p.2),
                q,
                ..Tr::default()
            };
        }
    }
    /// Re-anchor the actor so that its root at timeline start continues an inherited world root.
    /// `bone` is the root bone the state file names; the model's bone of that name is the one that
    /// continues, so state files written with another root pick still chain.
    pub fn inherit(
        &mut self,
        m: &Model,
        root_pos: V,
        yaw_deg: f64,
        ground_y: f64,
        bone: Option<&str>,
    ) {
        let scale = self.base.decomp().s;
        self.base = Tr::default().mat();
        let (pose, _, place) = self.local_pose(m, 0.);
        let w = m.world(&pose);
        let root = bone.and_then(|b| m.id(b).ok()).or(self.root());
        let (p, h) = if let Some(r) = root {
            (
                place.pt(w[r].1),
                heading(place.decomp().q * w[r].decomp().q * self.rest_wq[r].inv()),
            )
        } else {
            (place.1, heading(place.decomp().q))
        };
        let q = yaw_q(yaw_deg - h);
        let rp = q.rot(V(p.0 * scale.0, p.1 * scale.1, p.2 * scale.2));
        self.base = Tr {
            t: V(root_pos.0 - rp.0, ground_y, root_pos.2 - rp.2),
            q,
            s: scale,
        }
        .mat();
    }
    pub fn anchor_to(&mut self, anchor: crate::ext::WorldTransformFn) {
        // Only shot attaches the solved flight; other ops keep the flight actor's static placement.
        let anchor: crate::ext::WorldTransformFn = match self.flight_frame.take() {
            Some((origin, base)) => {
                self.base = base;
                Arc::new(move |t| {
                    let mut solved = anchor(t);
                    solved.1 = solved.1 + origin;
                    solved
                })
            }
            None => anchor,
        };
        self.anchor = Some(anchor);
    }
    pub(crate) fn apply_correction(&mut self, delta: crate::ext::WorldTransformFn) {
        let original = self.anchor.take();
        self.anchor = Some(match original {
            Some(base) => Arc::new(move |t| delta(t).mul(base(t))),
            None => delta,
        });
    }
    fn anchored(&self, t: f64, place: M) -> M {
        self.anchor
            .as_ref()
            .map_or(place, |anchor| anchor(t).mul(place))
    }
    /// `base`, carried by the `motion_6dof` solve frame (translated by the actor offset) if any.
    fn solved(&self, t: f64) -> M {
        match &self.motion_6dof {
            Some(m6) => {
                let mut frame = m6.sample(t).mat().mul(self.base);
                frame.1 = frame.1 + self.origin;
                frame
            }
            None => self.base,
        }
    }
    pub fn bounds(&self, p: V, lo: &mut [f64; 3], hi: &mut [f64; 3]) {
        // shot.rs skips anchored actors unless every actor is anchored; then their frame-0 pose frames the shot
        let base = self.anchored(0., self.solved(0.));
        let mut include = |w: V| {
            for (i, x) in w.a().into_iter().enumerate() {
                lo[i] = lo[i].min(x);
                hi[i] = hi[i].max(x);
            }
        };
        include(base.pt(p));
        if let Some(ref m6) = self.motion_6dof {
            // The track box is in the solve frame, which the actor offset only translates.
            let r = self.base.dir(p).len();
            include(m6.bounds_min - V(r, r, r) + self.origin);
            include(m6.bounds_max + V(r, r, r) + self.origin);
        }
        // The swept horizontal circle bounds every intermediate yaw, including crossfades.
        if self.beats.is_empty() && self.loco.is_none() {
            return;
        }
        let r = p.0.hypot(p.2);
        let [a, b] = self.travel;
        for x in [a[0] - r, b[0] + r] {
            for y in [a[1], b[1]] {
                for z in [a[2] - r, b[2] + r] {
                    include(base.pt(V(x, p.1 + y, z)));
                }
            }
        }
    }
    pub fn duration(&self) -> f64 {
        let base_dur = self
            .beats
            .last()
            .map_or(self.sources[0].clip.duration, |b| b.end);
        self.motion_6dof
            .as_ref()
            .map_or(base_dur, |m6| (m6.t0 + m6.duration_s).max(base_dur))
    }
    pub(crate) fn motion_6dof(&self) -> Option<&crate::dynamics::solver6dof::Trajectory6Dof> {
        self.motion_6dof.as_ref()
    }
    pub fn quantize(&self, t: f64) -> f64 {
        match self.quant {
            Some(s) => ((t * s + 1e-9).floor() / s).max(0.),
            None => t,
        }
    }
    pub fn root(&self) -> Option<usize> {
        self.root
    }
    pub fn rest_q(&self, bone: usize) -> Q {
        self.rest_wq[bone]
    }
    /// Clip name and local clip time active at timeline time `t`.
    pub fn active_clip(&self, t: f64) -> (String, f64) {
        let t = self.quantize(t);
        let i = self.beats.partition_point(|b| b.start <= t);
        let (src, time, _) = self.sample(i, t);
        (self.sources[src].name.clone(), time)
    }
    /// Timeline seconds, ascending, at which the actor model's clip `clip` (the name as the request
    /// wrote it) passes its local time `local_s`: the base clip before the first beat, and every
    /// pass of each beat that plays it at a speed > 0. Beats playing another model's clip are skipped.
    pub(crate) fn clip_event_times(&self, clip: &str, local_s: f64) -> Vec<f64> {
        let mut out = vec![];
        let base = &self.sources[0].clip;
        let first = self.beats.first().map_or(f64::INFINITY, |b| b.start);
        if self.sources[0].name == clip && local_s <= base.duration && local_s < first {
            out.push(local_s);
        }
        for b in &self.beats {
            let s = &self.sources[b.src];
            let d = s.clip.duration;
            if s.name != clip || s.ext.is_some() || b.speed <= 0. || d <= 0. {
                continue;
            }
            let eff_end = b.clip_t1.map_or(d, |t1| t1.min(d));
            if !b.repeat {
                let t = b.start + (local_s - b.clip_t0) / b.speed;
                if (b.clip_t0..=eff_end).contains(&local_s) && t < b.end {
                    out.push(t);
                }
                continue;
            }
            // the loop window of `sample`: [clip_t0, clip_t1) with clip_t1, else the whole clip
            let (lo, span) = match b.clip_t1 {
                Some(_) => (b.clip_t0, eff_end - b.clip_t0),
                None => (0., d),
            };
            if span <= 1e-9 || local_s < lo || local_s >= lo + span {
                continue;
            }
            let mut k = ((b.clip_t0 - local_s) / span).ceil().max(0.);
            loop {
                let t = b.start + (local_s - b.clip_t0 + k * span) / b.speed;
                if t >= b.end {
                    break;
                }
                out.push(t);
                k += 1.;
            }
        }
        out.sort_by(f64::total_cmp);
        out
    }
    /// `[start, end)` timeline seconds of every beat, in request order.
    pub(crate) fn beat_spans(&self) -> Vec<(f64, f64)> {
        self.beats.iter().map(|b| (b.start, b.end)).collect()
    }
    /// True when a skinned actor renders its bind pose at `t` because nothing poses it: every clip
    /// blended there has no keys and no additive layer, acting layer, IK goal, look or gaze is set.
    pub fn bind_pose_at(&self, t: f64) -> bool {
        if !self.skinned
            || !self.additive.is_empty()
            || self.acting.is_some()
            || !self.post.iks.is_empty()
            || self.post.look.is_some()
            || self.post.gaze.is_some()
        {
            return false;
        }
        let t = self.quantize(t);
        let i = self.beats.partition_point(|b| b.start <= t);
        (self.first_blended(i, t)..=i).all(|k| {
            let src = if k == 0 { 0 } else { self.beats[k - 1].src };
            !self.sources[src].clip.has_keys()
        })
    }
    /// `locomotion`: the plan report and the caller values the plan did not reach.
    pub(crate) fn locomotion(&self) -> Option<&LocomotionReport> {
        self.loco.as_ref()
    }
    /// `locomotion`: each touchdown as (timeline s, contact node): the start of a planted span
    /// after the first frame (the plan starts every limb planted).
    pub(crate) fn footfalls(&self) -> Vec<(f64, usize)> {
        let fps = self.loco_events["fps"].f().unwrap_or(0.);
        let mut out = vec![];
        if fps <= 0. {
            return out;
        }
        for (key, spans) in self.loco_events["foot_contacts"]
            .obj()
            .into_iter()
            .flatten()
        {
            let Some(node) = key.strip_prefix('#').and_then(|n| n.parse::<usize>().ok()) else {
                continue;
            };
            for span in spans.items().unwrap_or(&[]) {
                if let Some(a) = span.items().ok().and_then(|c| c.first()?.u().ok())
                    && a > 0
                {
                    out.push((a as f64 / fps, node));
                }
            }
        }
        out.sort_by(|x, y| x.0.total_cmp(&y.0));
        out
    }
    /// Installs the acting layer, gaze track and IK goals of a script performance; the IK goals
    /// run after the actor's own `ik_targets`.
    pub(crate) fn set_performance(&mut self, p: crate::acting::ActorPerf) {
        self.acting = p.layer;
        self.post.gaze = p.gaze;
        self.post.iks.extend(p.ik);
        self.post.fps = self.fps;
    }
    fn source_pose(&self, m: &Model, src: usize, time: f64) -> Vec<Tr> {
        let s = &self.sources[src];
        match &s.ext {
            None => s.clip.pose(m, time),
            Some(e) => e.retarget(m, &s.clip.pose(&e.model, time)),
        }
    }
    fn source_weights(&self, src: usize, node: usize, time: f64, defaults: &[f64]) -> Vec<f64> {
        let s = &self.sources[src];
        if s.ext.is_some() {
            defaults.to_vec()
        } else {
            s.clip.weights(node, time, defaults)
        }
    }
    fn sample(&self, i: usize, t: f64) -> (usize, f64, Tr) {
        if i == 0 {
            return (0, t, Tr::default());
        }
        let b = &self.beats[i - 1];
        let u = (t - b.start).clamp(0., b.end - b.start);
        let d = self.sources[b.src].clip.duration;
        let progress =
            crate::timeline::ease(&b.ease, u / (b.end - b.start)).expect("validated beat ease");
        let elapsed = u * b.speed;
        let eff_end = b.clip_t1.map_or(d, |t1| t1.min(d));
        let time = if b.repeat && d > 0. {
            if b.clip_t1.is_some() {
                let span = (eff_end - b.clip_t0).max(0.0);
                if span > 1e-9 {
                    b.clip_t0 + (elapsed % span)
                } else {
                    b.clip_t0.min(d)
                }
            } else {
                (b.clip_t0 + elapsed) % d
            }
        } else if d > 0. {
            (b.clip_t0 + elapsed)
                .min(eff_end.max(b.clip_t0.min(d)))
                .min(d)
        } else {
            0.0
        };
        let angle = yaw(b.from[3], b.to[3], progress).to_radians() * 0.5;
        let pos = |v: [f64; 4]| V(v[0], v[1], v[2]);
        let rel = Tr {
            t: pos(b.from).lerp(pos(b.to), progress),
            q: Q(V::Y * angle.sin(), angle.cos()),
            ..Tr::default()
        };
        (
            b.src,
            time,
            if b.chain { compose(b.origin, rel) } else { rel },
        )
    }
    /// First sample index blended at `t`, given the active index `i`: crossfades still running
    /// reach back to the beats they fade from.
    fn first_blended(&self, i: usize, t: f64) -> usize {
        let mut first = i;
        while first > 0 {
            let b = &self.beats[first - 1];
            if matches!(b.transition, Transition::Inertialize { .. }) || t >= b.start + b.fade {
                break;
            }
            first -= 1;
        }
        first
    }
    /// Local pose, morph weights and full placement (base × beat place) before post-processing.
    fn local_pose(&self, m: &Model, t: f64) -> (Vec<Tr>, BTreeMap<usize, Vec<f64>>, M) {
        let (mut pose, mut morph, place) = self.base_pose(m, t);
        for layer in &self.additive {
            layer.apply(m, &mut pose, t * self.fps, self.fps);
        }
        if let Some(a) = &self.acting {
            a.apply(m, &mut pose, t);
            a.morph(t, &mut morph);
        }
        if let Some(lips) = &self.lips {
            lips.apply(t, &mut morph);
        }
        (pose, morph, place)
    }
    fn base_pose(&self, m: &Model, t: f64) -> (Vec<Tr>, BTreeMap<usize, Vec<f64>>, M) {
        let morph_of = |src: usize, time: f64| {
            let mut morph = BTreeMap::new();
            for mesh in &m.meshes {
                if !mesh.targets.is_empty() {
                    morph.entry(mesh.node).or_insert_with(|| {
                        self.source_weights(src, mesh.node, time, &mesh.defaults)
                    });
                }
            }
            morph
        };
        if self.beats.is_empty() {
            return (self.source_pose(m, 0, t), morph_of(0, t), self.solved(t));
        }
        let i = self.beats.partition_point(|b| b.start <= t);
        let first = self.first_blended(i, t);
        let (id, time, mut place) = self.sample(first, t);
        let mut pose = self.source_pose(m, id, time);
        if first > 0 {
            let b = &self.beats[first - 1];
            if let Transition::Inertialize {
                offset: Some(offset),
                ..
            } = &b.transition
            {
                offset.apply(&mut pose, t - b.start);
            }
        }
        let mut morph = morph_of(id, time);
        if first == i {
            return (pose, morph, self.solved(t).mul(place.mat()));
        }
        // Compose active fades in time order, in local bone space before forward kinematics.
        for index in first + 1..=i {
            let b = &self.beats[index - 1];
            let mix = crate::timeline::smoothstep((t - b.start) / b.fade);
            let (id, time, next) = self.sample(index, t);
            for (old, new) in pose.iter_mut().zip(self.source_pose(m, id, time)) {
                *old = interpolate(*old, new, mix);
            }
            place = interpolate(place, next, mix);
            for (node, weights) in &mut morph {
                if let Some(mesh) = m.meshes.iter().find(|v| v.node == *node) {
                    for (a, b) in
                        weights
                            .iter_mut()
                            .zip(self.source_weights(id, *node, time, &mesh.defaults))
                    {
                        *a += (b - *a) * mix;
                    }
                }
            }
        }
        (pose, morph, self.solved(t).mul(place.mat()))
    }
    fn apply_bounds_clamp(&self, m: &Model, pose: &[Tr], mut place: M) -> M {
        if let Some(ref bc) = self.bounds_clamp {
            let root_world = if let Some(r) = self.root() {
                let w = m.world(pose);
                place.pt(w[r].1)
            } else {
                place.1
            };
            let clamped = bc.clamp_point(root_world);
            place.1 = place.1 + (clamped - root_world);
        }
        place
    }
    /// Pose without IK / gaze bone post-processing (still honours `sample_fps`; gaze blinks included).
    pub fn at_raw(&self, m: &Model, t: f64) -> (World, M) {
        let t = self.quantize(t);
        let (pose, mut morph, place) = self.local_pose(m, t);
        let place = self.apply_bounds_clamp(m, &pose, self.anchored(t, place));
        if let Some(g) = &self.post.gaze {
            g.morph(t, &mut morph);
        }
        let mut world = m.world(&pose);
        world.morph = morph;
        (world, place)
    }
    pub fn at(&self, m: &Model, t: f64) -> (World, M) {
        self.eval_at(m, t, true)
    }
    pub fn at_without_contact(&self, m: &Model, t: f64) -> (World, M) {
        self.eval_at(m, t, false)
    }
    pub(crate) fn base_pose_at(&self, m: &Model, t: f64) -> (Vec<Tr>, M, f64) {
        let t = self.quantize(t);
        let (mut pose, _, place) = self.local_pose(m, t);
        let place = self.apply_bounds_clamp(m, &pose, self.anchored(t, place));
        if !self.post.iks.is_empty() || self.post.look.is_some() || self.post.gaze.is_some() {
            self.apply_post(m, t, &mut pose, place);
        }
        (pose, place, t)
    }
    fn eval_at(&self, m: &Model, t: f64, with_contact: bool) -> (World, M) {
        let t = self.quantize(t);
        let (mut pose, mut morph, place) = self.local_pose(m, t);
        let mut place = self.apply_bounds_clamp(m, &pose, self.anchored(t, place));
        if with_contact && let Some(c) = &self.post.contact {
            place.1 = place.1 + c.offset(t);
        }
        if !self.post.iks.is_empty() || self.post.look.is_some() || self.post.gaze.is_some() {
            self.apply_post(m, t, &mut pose, place);
        }
        if with_contact && let Some(c) = &self.post.contact {
            c.apply(m, &self.body, &mut pose, place, t);
        }
        if let Some(g) = &self.post.gaze {
            g.morph(t, &mut morph);
        }
        let mut world = m.world(&pose);
        world.morph = morph;
        if with_contact && let Some(contact) = &self.post.contact {
            contact.compress(&mut world, t);
        }
        if let Some(response) = &self.physics_pose {
            response(t, m, &mut world, place);
        }
        (world, place)
    }
    fn apply_post(&self, m: &Model, t: f64, pose: &mut [Tr], place: M) {
        let to_local = |p: V| place.inv_dir(p - place.1);
        let frame = t * self.post.fps;
        let poles = self
            .acting
            .as_ref()
            .map_or(&[][..], |layer| layer.arm_poles());
        let first_arm = self.post.iks.len() - poles.len();
        for (i, g) in self.post.iks.iter().enumerate() {
            let w = g.envelope(frame);
            if w <= 0. {
                continue;
            }
            let goal = to_local(g.target.at(t));
            let pole =
                ik_pole(g.pole, poles, first_arm, i, t).map_or(V(0., 0., 1.), |p| place.inv_dir(p));
            let solve = if i >= first_arm {
                crate::kinematics::arm_ik
            } else {
                crate::kinematics::ik
            };
            if w >= 1. - 1e-9 {
                solve(m, pose, g.ids, goal, pole, g.pole.is_some());
            } else {
                let mut solved = pose.to_vec();
                solve(m, &mut solved, g.ids, goal, pole, g.pole.is_some());
                for &i in &g.ids {
                    pose[i].q = pose[i].q.slerp(solved[i].q, w).unit();
                }
            }
        }
        if let Some(g) = &self.post.gaze {
            g.apply(m, pose, t);
        }
        if let Some(look) = &self.post.look {
            let w = look.envelope(t);
            if w > 0. {
                let target = to_local(look.target.at(t));
                if let Some(want) = look.gaze.want(m, &m.world(pose), target) {
                    let [yaw, pitch] = look.caps;
                    let clamped = [want[0].clamp(-yaw, yaw), want[1].clamp(-pitch, pitch)];
                    look.gaze.turn_to(m, pose, clamped, w, look.mode);
                    let past = want.iter().zip(look.caps).filter(|(a, c)| a.abs() > *c);
                    if let Some(deg) = past.map(|(a, _)| a.abs()).reduce(f64::max) {
                        // bit order equals value order for non-negative angles
                        self.post
                            .look_unreached
                            .fetch_max(deg.to_bits(), Ordering::Relaxed);
                    }
                }
            }
        }
    }
}

fn yaw(from: f64, to: f64, t: f64) -> f64 {
    from + ((to - from + 180.).rem_euclid(360.) - 180.) * t
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explicit_pole_stays_fixed_while_script_pole_turns() {
        let tracks = [Track::Samples(vec![
            (0., V(1., 0., 0.)),
            (1., -V(1., 0., 0.)),
        ])];
        for t in [0., 1.] {
            assert!((ik_pole(Some(V::Y), &tracks, 1, 0, t).unwrap() - V::Y).len() < 1e-9);
        }
        assert!(
            (ik_pole(Some(V(1., 0., 0.)), &tracks, 1, 1, 1.).unwrap() + V(1., 0., 0.)).len() < 1e-9
        );
    }

    #[test]
    fn shortest_turn() {
        assert_eq!(yaw(170., -170., 0.5), 180.);
        assert_eq!(yaw(-170., 170., 0.5), -180.);
    }
    #[test]
    fn heading_and_yaw_round_trip() {
        for d in [-170., -45., 0., 30., 135.] {
            assert!((heading(yaw_q(d)) - d).abs() < 1e-9);
        }
    }
    #[test]
    fn c1_halfspace_clamp_continuity_and_floor() {
        let margin = 0.25;
        let soft = 0.4;
        // Hard-clamp fallback when soft_zone == 0.
        assert_eq!(c1_halfspace_clamp(0.1, margin, 0.0), margin);
        assert_eq!(c1_halfspace_clamp(0.6, margin, 0.0), 0.6);

        // Exact boundary values at margin - soft_zone and margin + soft_zone.
        let lo = margin - soft;
        let hi = margin + soft;
        assert!((c1_halfspace_clamp(lo, margin, soft) - margin).abs() < 1e-12);
        assert!((c1_halfspace_clamp(hi, margin, soft) - hi).abs() < 1e-12);
        assert!((c1_halfspace_clamp(1.5, margin, soft) - 1.5).abs() < 1e-12);
        assert!((c1_halfspace_clamp(-1.0, margin, soft) - margin).abs() < 1e-12);

        // C1 derivative matching across both splice boundaries.
        let eps = 1e-6;
        let d_hi_left = (c1_halfspace_clamp(hi, margin, soft)
            - c1_halfspace_clamp(hi - eps, margin, soft))
            / eps;
        let d_hi_right = (c1_halfspace_clamp(hi + eps, margin, soft)
            - c1_halfspace_clamp(hi, margin, soft))
            / eps;
        assert!((d_hi_left - 1.0).abs() < 1e-5, "d_hi_left={d_hi_left}");
        assert!((d_hi_right - 1.0).abs() < 1e-5, "d_hi_right={d_hi_right}");

        let d_lo_left = (c1_halfspace_clamp(lo, margin, soft)
            - c1_halfspace_clamp(lo - eps, margin, soft))
            / eps;
        let d_lo_right = (c1_halfspace_clamp(lo + eps, margin, soft)
            - c1_halfspace_clamp(lo, margin, soft))
            / eps;
        assert!(d_lo_left.abs() < 1e-5, "d_lo_left={d_lo_left}");
        assert!(d_lo_right.abs() < 1e-5, "d_lo_right={d_lo_right}");

        // Monotonically non-decreasing and strictly >= margin everywhere.
        let mut prev = margin;
        for k in -200..=200 {
            let d = k as f64 * 0.01;
            let y = c1_halfspace_clamp(d, margin, soft);
            assert!(y >= margin - 1e-12 && y >= d - 1e-12, "d={d} -> y={y}");
            assert!(y + 1e-12 >= prev, "non-monotone at d={d}: {prev} -> {y}");
            prev = y;
        }
    }
    #[test]
    fn bounds_clamp_xz_box_and_oblique_wall() {
        let j = crate::json::parse(
            br#"{
                "min_x": -2.0, "max_x": 2.0,
                "min_z": -3.0, "max_z": 3.0,
                "margin": 0.25, "soft_zone": 0.4,
                "walls": [
                    { "point": [1.5, 0.0, 1.5], "normal": [-1.0, 0.0, -1.0], "margin": 0.3, "soft_zone": 0.5 }
                ]
            }"#,
        )
        .unwrap();
        let bc = BoundsClamp::parse(&j).unwrap().unwrap();
        let wall_n = V(-1.0, 0.0, -1.0).unit();
        let wall_p = V(1.5, 0.0, 1.5);

        // Far interior point is untouched.
        let inside = bc.clamp_point(V(0.0, 1.1, 0.0));
        assert!((inside - V(0.0, 1.1, 0.0)).len() < 1e-12);

        // Point inside soft_zone of max_x is gently pushed back while preserving Y.
        let soft_pt = bc.clamp_point(V(1.55, 1.1, -1.0));
        assert!(soft_pt.0 < 1.55 && soft_pt.0 > 1.35);
        assert!((soft_pt.1 - 1.1).abs() < 1e-12);

        // Point driven deep past the corner of max_x, max_z, and the oblique wall satisfies all three.
        let corner = bc.clamp_point(V(4.0, 1.25, 5.0));
        assert!((corner.1 - 1.25).abs() < 1e-12);
        assert!(corner.0 <= 2.0 - 0.25 + 1e-9 && corner.0 >= -2.0 + 0.25 - 1e-9);
        assert!(corner.2 <= 3.0 - 0.25 + 1e-9 && corner.2 >= -3.0 + 0.25 - 1e-9);
        let wall_dist = (corner - wall_p).dot(wall_n);
        assert!(wall_dist >= 0.3 - 1e-9, "wall_dist={wall_dist}");

        // Invalid range (max_x - min_x < 2 * margin) is rejected.
        let bad = crate::json::parse(br#"{"min_x": 0.0, "max_x": 0.4, "margin": 0.25}"#).unwrap();
        assert!(BoundsClamp::parse(&bad).is_err());
    }
}
