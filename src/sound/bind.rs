//! The link to the picture: shot trajectories, events and VFX trigger frames in; source geometry
//! relative to the camera of the active shot out (distance, delay, air, pan, Doppler, breaks).
use super::{CTL, Notes, Ramp, Sig, Signal, dsp, fnum, from_db, opt, vec3};
use crate::{R, fail, json::*, math::V};
use std::{f64::consts::FRAC_PI_2, path::Path};

#[derive(Clone, Copy, PartialEq)]
enum Delay {
    Full,
    Doppler,
    Off,
}

/// `layers[].space`.
pub(super) struct Space {
    pub(super) distance_m: Option<f64>,
    azimuth_deg: f64,
    elevation_deg: f64,
    ref_m: f64,
    rolloff: f64,
    air_k: f64,
    delay: Delay,
    pub(super) c: f64,
    pan_scale: f64,
    xfade_s: f64,
    occluders: Vec<Occluder>,
}

struct Occluder {
    bounds: (V, V),
    loss_db: f64,
    lowpass_hz: f64,
}

#[derive(Clone, Copy, Default, PartialEq)]
struct Hit {
    boxes: usize,
    loss_db: f64,
    hz: Option<f64>,
}

#[derive(Clone, Default)]
pub(super) struct OcclusionMeter {
    tested: usize,
    blocked: usize,
    missing: usize,
    first: Option<usize>,
    last: Option<usize>,
    peak: Hit,
}

impl OcclusionMeter {
    pub(super) fn row(&self, id: &str) -> J {
        arr([
            st(id),
            num(self.tested),
            num(self.blocked),
            num(self.missing),
            self.first.map_or(J::Null, num),
            self.last.map_or(J::Null, num),
            num(self.peak.boxes),
            J::Num(self.peak.loss_db),
            self.peak.hz.map_or(J::Null, J::Num),
        ])
    }

    fn observe(&mut self, hit: Option<Hit>, sample: usize) {
        let Some(h) = hit else {
            self.missing += 1;
            return;
        };
        self.tested += 1;
        if h.boxes == 0 {
            return;
        }
        self.blocked += 1;
        self.first = Some(self.first.map_or(sample, |a| a.min(sample)));
        self.last = Some(self.last.map_or(sample, |a| a.max(sample)));
        self.peak.boxes = self.peak.boxes.max(h.boxes);
        self.peak.loss_db = self.peak.loss_db.max(h.loss_db);
        if let Some(hz) = h.hz {
            self.peak.hz = Some(self.peak.hz.map_or(hz, |a| a.min(hz)));
        }
    }
}

/// A source spatialised once: constant delay, gain, air low-pass and pan.
#[derive(Clone, Copy)]
pub(super) struct Fixed {
    pub(super) tau: f64,
    pub(super) dist: f64,
    gain: f64,
    air_hz: Option<f64>,
    pan: f64,
    hit: Hit,
}

pub(super) enum Place {
    Off,
    Fixed(Fixed),
    /// the layer's `follow` path, every control block
    Follow,
}

impl Space {
    pub(super) fn parse(v: &J, at: &str, sr: f64) -> R<Self> {
        let boxes = v["occluders"].list()?;
        if boxes.len().saturating_mul(size_of::<Occluder>()) > crate::system::mem_budget_bytes() {
            return fail(&format!("{at}.occluders exceeds working memory"));
        }
        let mut occluders = Vec::with_capacity(boxes.len());
        for (i, b) in boxes.iter().enumerate() {
            let path = format!("{at}.occluders[{i}]");
            let lo = vec3(&b["min"], &format!("{path}.min"))?;
            let hi = vec3(&b["max"], &format!("{path}.max"))?;
            if (0..3).any(|k| lo.a()[k] >= hi.a()[k]) {
                return fail(&format!("{path}: min must be below max on all axes"));
            }
            let loss_db = opt(&b["loss_db"], &format!("{path}.loss_db"), 12.)?;
            let lowpass_hz = opt(&b["lowpass_hz"], &format!("{path}.lowpass_hz"), 1500.)?;
            if !(0. ..=120.).contains(&loss_db) {
                return fail(&format!("{path}.loss_db: expected 0..120"));
            }
            if lowpass_hz != 0. && !(1. ..=0.45 * sr).contains(&lowpass_hz) {
                return fail(&format!(
                    "{path}.lowpass_hz: expected 0 or 1..0.45 * sample_rate"
                ));
            }
            occluders.push(Occluder {
                bounds: (lo, hi),
                loss_db,
                lowpass_hz,
            });
        }
        let f = |k: &str, d: f64| opt(&v[k], &format!("{at}.{k}"), d);
        let delay = match v["delay"].s().unwrap_or("full") {
            "full" => Delay::Full,
            "doppler" => Delay::Doppler,
            "none" => Delay::Off,
            x => {
                return fail(&format!(
                    "{at}.delay: got {x:?}; expected full, doppler or none"
                ));
            }
        };
        let c = f("speed_of_sound_mps", 343.)?;
        if !c.is_finite() || c <= 0. {
            return fail(&format!(
                "{at}.speed_of_sound_mps must be positive and finite"
            ));
        }
        Ok(Self {
            distance_m: match v["distance_m"] {
                J::Null => None,
                _ => Some(f("distance_m", 0.)?),
            },
            azimuth_deg: f("azimuth_deg", 0.)?,
            elevation_deg: f("elevation_deg", 0.)?,
            ref_m: f("ref_m", 1.)?,
            rolloff: f("rolloff", 1.)?,
            air_k: f("air_k", 43000.)?,
            delay,
            c,
            pan_scale: f("pan_scale", 1.)?,
            xfade_s: f("cut_xfade_s", 0.01)?,
            occluders,
        })
    }

    pub(super) fn has_occluders(&self) -> bool {
        !self.occluders.is_empty()
    }

    fn trace(&self, listener: V, source: V) -> Hit {
        let mut h = Hit::default();
        if !self.has_occluders() || (source - listener).len() == 0. {
            return h;
        }
        for b in &self.occluders {
            if crate::modeler::spec::route::hits(listener, source, &b.bounds) {
                h.boxes += 1;
                h.loss_db += b.loss_db;
                if b.lowpass_hz > 0. {
                    h.hz = Some(h.hz.map_or(b.lowpass_hz, |v| v.min(b.lowpass_hz)));
                }
            }
        }
        h
    }

    /// Constant spatialisation of a source `dist` metres away at camera-space pan `pan`.
    fn fixed(&self, dist: f64, pan: f64, hit: Hit) -> Fixed {
        Fixed {
            // a constant delay keeps no Doppler; `doppler` subtracts it
            tau: if self.delay == Delay::Full {
                dist / self.c
            } else {
                0.
            },
            dist,
            gain: self.gain(dist),
            air_hz: self.air(dist),
            pan: pan * self.pan_scale,
            hit,
        }
    }

    fn gain(&self, d: f64) -> f64 {
        (self.ref_m / d.max(0.1 * self.ref_m)).powf(self.rolloff)
    }

    /// One-pole cutoff fitted to ISO 9613-1 air absorption; `air_k` 0 is off.
    fn air(&self, d: f64) -> Option<f64> {
        (self.air_k > 0.).then(|| self.air_k / d.max(1e-6).sqrt())
    }

    /// `distance_m` at `azimuth_deg` (+ right) and `elevation_deg` in camera space.
    pub(super) fn static_place(&self) -> Option<Fixed> {
        let d = self.distance_m?;
        let (az, el) = (
            self.azimuth_deg.to_radians(),
            self.elevation_deg.to_radians(),
        );
        let dir = V(az.sin() * el.cos(), el.sin(), az.cos() * el.cos());
        Some(self.fixed(
            d,
            dir.0.atan2(dir.2).sin(),
            self.trace(V::default(), dir * d),
        ))
    }

    pub(super) fn place(&self, g: &Geo) -> Fixed {
        self.fixed(g.dist, g.pan, self.trace(g.listener, g.source))
    }
}

/// Catmull-Rom through per-frame samples at frame position `u`: value and derivative per frame;
/// held, with zero derivative, outside the frames.
fn cr(p: &[V], u: f64) -> (V, V) {
    let last = p.len() - 1;
    let w = u.clamp(0., last as f64);
    let i = (w.floor() as usize).min(last.saturating_sub(1));
    let f = w - i as f64;
    let at = |k: usize| p[(i + k).saturating_sub(1).min(last)];
    let (p0, p1, p2, p3) = (at(0), at(1), at(2), at(3));
    let b = p2 - p0;
    let c = p0 * 2. - p1 * 5. + p2 * 4. - p3;
    let d = (p1 - p2) * 3. + p3 - p0;
    let pos = p1 + (b * f + c * (f * f) + d * (f * f * f)) * 0.5;
    let vel = if u == w {
        (b + c * (2. * f) + d * (3. * f * f)) * 0.5
    } else {
        V::default()
    };
    (pos, vel)
}

fn lin(p: &[f64], u: f64) -> f64 {
    let w = u.clamp(0., (p.len() - 1) as f64);
    let i = w.floor() as usize;
    let j = (i + 1).min(p.len() - 1);
    p[i] + (p[j] - p[i]) * (w - i as f64)
}

/// One shot's `trajectory_out`, placed on the sound timeline.
struct Traj {
    t0: f64,
    fps: f64,
    cam_pos: Vec<V>,
    cam_target: Vec<V>,
    cam_up: Vec<V>,
    /// timeline seconds of rows with `camera.cut`
    cuts: Vec<f64>,
    /// label, root position per frame (`root.pos`, else `pos`), flight throttle per frame (NaN
    /// without flight)
    actors: Vec<(String, Vec<V>, Vec<f64>)>,
}

impl Traj {
    // shortcut: rows are taken as consecutive frames from frames[0]; read `frame` per row if
    // trajectories with gaps appear.
    fn parse(d: &J, t0: f64, at: &str) -> R<Self> {
        let fps = fnum(&d["fps"], &format!("{at}.fps"))?;
        let frames = d["frames"]
            .items()
            .map_err(|e| format!("{at}.frames: {e}"))?;
        if frames.is_empty() || fps <= 0. {
            return fail(&format!(
                "{at}: needs fps > 0 and at least one frame; got fps {fps}, {} frames",
                frames.len()
            ));
        }
        let labels = frames[0]["actors"]
            .obj()
            .map(|o| o.keys().cloned().collect::<Vec<_>>())
            .unwrap_or_default();
        let mut tr = Self {
            t0,
            fps,
            cam_pos: Vec::with_capacity(frames.len()),
            cam_target: Vec::with_capacity(frames.len()),
            cam_up: Vec::with_capacity(frames.len()),
            cuts: vec![],
            actors: labels.into_iter().map(|l| (l, vec![], vec![])).collect(),
        };
        for (i, fr) in frames.iter().enumerate() {
            let row = format!("{at}.frames[{i}]");
            let c = &fr["camera"];
            tr.cam_pos
                .push(vec3(&c["pos"], &format!("{row}.camera.pos"))?);
            tr.cam_target
                .push(vec3(&c["target"], &format!("{row}.camera.target"))?);
            tr.cam_up.push(match c["up"] {
                J::Null => V::Y,
                _ => vec3(&c["up"], &format!("{row}.camera.up"))?,
            });
            if c["cut"] == J::Bool(true) {
                tr.cuts.push(t0 + i as f64 / fps);
            }
            for (label, pos, throttle) in &mut tr.actors {
                let a = &fr["actors"][label.as_str()];
                // the body's root where the shot gives it (a walk moves the root, not the
                // placement), else the placement
                pos.push(match &a["root"]["pos"] {
                    J::Null => vec3(&a["pos"], &format!("{row}.actors.{label}.pos"))?,
                    p => vec3(p, &format!("{row}.actors.{label}.root.pos"))?,
                });
                throttle.push(a["flight"]["throttle"].f().unwrap_or(f64::NAN));
            }
        }
        Ok(tr)
    }

    fn u(&self, t: f64) -> f64 {
        (t - self.t0) * self.fps
    }

    /// Camera position, forward, right and velocity at timeline `t`.
    fn ear(&self, t: f64) -> (V, V, V, V) {
        let u = self.u(t);
        let (p, v) = cr(&self.cam_pos, u);
        let fwd = (cr(&self.cam_target, u).0 - p).unit();
        (
            p,
            fwd,
            fwd.cross(cr(&self.cam_up, u).0).unit(),
            v * self.fps,
        )
    }

    /// Root position, velocity and throttle of actor `a` at timeline `t`.
    fn actor(&self, a: usize, t: f64) -> (V, Option<V>, f64) {
        let u = self.u(t);
        let (p, v) = cr(&self.actors[a].1, u);
        (p, Some(v * self.fps), lin(&self.actors[a].2, u))
    }

    fn find(&self, label: &str) -> Option<usize> {
        self.actors.iter().position(|a| a.0 == label)
    }
}

/// One row of `events`, `vfx_triggers` or a mark export, on the sound timeline.
pub(super) struct Event {
    pub(super) impact: Option<(String, f64)>,
    pub(super) name: String,
    pub(super) kind: Option<String>,
    pub(super) t: f64,
    pub(super) pos: Option<V>,
    pub(super) actor: Option<String>,
    pub(super) speed: Option<f64>,
    pub(super) shot: usize,
}

pub(super) struct Scene {
    pub(super) source_digest: String,
    trajs: Vec<Option<Traj>>,
    pub(super) events: Vec<Event>,
    /// some shot gives `events` or `vfx_triggers`
    pub(super) has_events: bool,
    /// latest `offset_s + frames / fps` over the trajectories
    pub(super) end_s: Option<f64>,
}

fn doc(v: &J, at: &str) -> R<J> {
    match v {
        J::Str(p) => crate::read_config(Path::new(p)).map_err(|e| format!("{at}: {e}").into()),
        _ => Ok(v.clone()),
    }
}

/// Listener-relative geometry of a source.
pub(super) struct Geo {
    listener: V,
    source: V,
    pub(super) dist: f64,
    pub(super) tau: f64,
    pan: f64,
    speed: Option<f64>,
    radial: Option<f64>,
    height: f64,
    throttle: f64,
    shot: usize,
}

impl Geo {
    /// The bindable signals it carries: speed, distance, radial_speed (+ receding), height, throttle.
    pub(super) fn signals(&self, sig: &mut Sig) {
        sig[Signal::Speed as usize] = self.speed;
        sig[Signal::Distance as usize] = Some(self.dist);
        sig[Signal::RadialSpeed as usize] = self.radial;
        sig[Signal::Height as usize] = Some(self.height);
        sig[Signal::Throttle as usize] = (!self.throttle.is_nan()).then_some(self.throttle);
    }
}

/// Source emitting from `src` (position, velocity, throttle), heard by the camera of `tr` at `t`.
fn geo(tr: &Traj, shot: usize, src: (V, Option<V>, f64), t: f64, tau: f64) -> Geo {
    let (lp, fwd, right, lv) = tr.ear(t);
    let (p, v, throttle) = src;
    let d = p - lp;
    let dir = d.unit();
    Geo {
        listener: lp,
        source: p,
        dist: d.len(),
        tau,
        pan: dir.dot(right).atan2(dir.dot(fwd)).sin(),
        speed: v.map(|v| v.len()),
        radial: v.map(|v| (v - lv).dot(dir)),
        height: p.1,
        throttle,
        shot,
    }
}

impl Scene {
    /// `shots[]`: trajectories, event rows (time = `video_s` > `t_s` > `time_s - start_frame/fps`
    /// > `(frame - start_frame)/fps`, plus `offset_s`) and `vfx_triggers` rows named `vfx.<i>`.
    pub(super) fn parse(j: &J, notes: &mut Notes) -> R<Self> {
        let mut hash = crate::batch::sha256::Hash::new()?;
        let mut sc = Self {
            source_digest: String::new(),
            trajs: vec![],
            events: vec![],
            has_events: false,
            end_s: None,
        };
        let shots = j["shots"].list().map_err(|e| format!("shots: {e}"))?;
        for (k, s) in shots.iter().enumerate() {
            let at = format!("shots[{k}]");
            let traj = doc(&s["trajectory"], &format!("{at}.trajectory"))?;
            let evs = doc(&s["events"], &format!("{at}.events"))?;
            // Hash the actual parsed documents, including path-backed events and poses.
            hash.add_source(&[s.dump().as_bytes()])?;
            for (field, input) in [("trajectory", &traj), ("events", &evs)] {
                if matches!(s[field], J::Str(_)) {
                    hash.add_source(&[input.dump().as_bytes()])?;
                }
            }
            let offset = opt(&s["offset_s"], &format!("{at}.offset_s"), 0.)?;
            let first = traj["frames"]
                .list()
                .map_err(|e| format!("{at}.trajectory.frames: {e}"))?
                .first()
                .map_or(&J::Null, |f| &f["frame"]);
            let pick = |vs: [&J; 3], key: &str| -> R<Option<f64>> {
                vs.into_iter()
                    .find(|v| **v != J::Null)
                    .map(|v| fnum(v, &format!("{at}.{key}")))
                    .transpose()
            };
            let fps = pick([&s["fps"], &traj["fps"], &evs["fps"]], "fps")?;
            let start = pick(
                [&s["start_frame"], first, &evs["start_frame"]],
                "start_frame",
            )?;
            let need = |v: Option<f64>, key: &str, row: &str| {
                v.ok_or_else(|| {
                    format!(
                        "{at}.{key}: {row} counts frames; give {at}.{key} or a trajectory or events document that has it"
                    )
                })
            };
            // a marks table (a shot's `result.marks`) is read after the event rows
            let table = evs["cols"] != J::Null;
            let rows = match &evs {
                _ if table => Ok(&[][..]),
                J::Obj(_) => evs["events"].items(),
                _ => evs.list(),
            }
            .map_err(|e| format!("{at}.events: {e}"))?;
            sc.has_events |= evs != J::Null || s["vfx_triggers"] != J::Null;
            for (i, e) in rows.iter().enumerate() {
                let row = format!("{at}.events[{i}]");
                let Some(name) = ["trigger_id", "event", "id", "name"]
                    .iter()
                    .find_map(|key| e[*key].s().ok())
                else {
                    notes.add(&row, J::Null, J::Null, "event_unnamed");
                    continue;
                };
                let f = |key: &str| fnum(&e[key], &format!("{row}.{key}"));
                let t = if e["video_s"] != J::Null {
                    f("video_s")?
                } else if e["t_s"] != J::Null {
                    f("t_s")?
                } else if e["time_s"] != J::Null {
                    f("time_s")? - need(start, "start_frame", &row)? / need(fps, "fps", &row)?
                } else if e["frame"] != J::Null {
                    (f("frame")? - need(start, "start_frame", &row)?) / need(fps, "fps", &row)?
                } else {
                    notes.add(&row, J::Null, J::Null, "event_untimed");
                    continue;
                };
                sc.events.push(Event {
                    impact: if e["kind"].s().ok() == Some("impact") && e["impulse_ns"] != J::Null {
                        let impulse = f("impulse_ns")?;
                        if impulse < 0. {
                            return fail("negative impulse_ns");
                        }
                        Some((
                            e["impact_preset"].s().unwrap_or("impact").to_owned(),
                            impulse,
                        ))
                    } else {
                        None
                    },
                    name: name.into(),
                    kind: e["kind"].s().ok().map(str::to_owned),
                    t: offset + t,
                    pos: match e["pos"] {
                        J::Null => None,
                        _ => Some(vec3(&e["pos"], &format!("{row}.pos"))?),
                    },
                    actor: e["actor"].s().ok().map(str::to_owned),
                    speed: match e["speed_mps"] {
                        J::Null => None,
                        _ => Some(f("speed_mps")?),
                    },
                    shot: k,
                });
            }
            if table {
                for (name, t) in crate::bind::table_rows(&evs, &format!("{at}.events"))? {
                    sc.events.push(Event {
                        impact: None,
                        name,
                        kind: None,
                        t: offset + t,
                        pos: None,
                        actor: None,
                        speed: None,
                        shot: k,
                    });
                }
            }
            let vfx = s["vfx_triggers"]
                .list()
                .map_err(|e| format!("{at}.vfx_triggers: {e}"))?;
            for (i, r) in vfx.iter().enumerate() {
                let row = format!("{at}.vfx_triggers[{i}]");
                let kind = r["kind"].s().ok().map(str::to_owned);
                let frames = r["fired_frames"]
                    .list()
                    .map_err(|e| format!("{row}.fired_frames: {e}"))?;
                for f in frames {
                    let t = (fnum(f, &format!("{row}.fired_frames"))?
                        - need(start, "start_frame", &row)?)
                        / need(fps, "fps", &row)?;
                    sc.events.push(Event {
                        impact: None,
                        name: format!("vfx.{i}"),
                        kind: kind.clone(),
                        t: offset + t,
                        pos: None,
                        actor: None,
                        speed: None,
                        shot: k,
                    });
                }
            }
            let tr = match traj {
                J::Null => None,
                _ => Some(Traj::parse(&traj, offset, &format!("{at}.trajectory"))?),
            };
            if let Some(tr) = &tr {
                let end = tr.t0 + tr.cam_pos.len() as f64 / tr.fps;
                sc.end_s = Some(sc.end_s.map_or(end, |e| e.max(end)));
            }
            sc.trajs.push(tr);
        }
        sc.source_digest = hash.finish()?;
        Ok(sc)
    }

    /// Every actor label in some trajectory.
    pub(super) fn labels(&self) -> Vec<&str> {
        let mut l: Vec<&str> = self
            .trajs
            .iter()
            .flatten()
            .flat_map(|t| t.actors.iter().map(|a| a.0.as_str()))
            .collect();
        l.sort_unstable();
        l.dedup();
        l
    }

    /// The shot whose camera is the listener at `t`: the latest trajectory starting at or before
    /// `t`, else the earliest.
    fn active(&self, t: f64) -> Option<(usize, &Traj)> {
        let with = || {
            self.trajs
                .iter()
                .enumerate()
                .filter_map(|(k, tr)| Some((k, tr.as_ref()?)))
        };
        with()
            .filter(|(_, tr)| tr.t0 <= t)
            .max_by(|a, b| a.1.t0.total_cmp(&b.1.t0))
            .or_else(|| with().min_by(|a, b| a.1.t0.total_cmp(&b.1.t0)))
    }

    fn traj_for(&self, shot: Option<usize>, t: f64) -> Option<(usize, &Traj)> {
        shot.and_then(|k| Some((k, self.trajs[k].as_ref()?)))
            .or_else(|| self.active(t))
    }

    /// A point source emitting at `t` in shot `shot` (or the active one).
    pub(super) fn at_point(&self, shot: Option<usize>, p: V, t: f64) -> Option<Geo> {
        let (k, tr) = self.traj_for(shot, t)?;
        Some(geo(tr, k, (p, None, f64::NAN), t, 0.))
    }

    /// Actor `label`'s root emitting at `t` in shot `shot` (or the active one).
    pub(super) fn at_actor(&self, shot: Option<usize>, label: &str, t: f64) -> Option<Geo> {
        let (k, tr) = self.traj_for(shot, t)?;
        let a = tr.find(label)?;
        Some(geo(tr, k, tr.actor(a, t), t, 0.))
    }

    /// Solve c*tau = d(t - tau) for one direct arrival. Fast motion can make
    /// fixed-point iteration diverge. Multiple arrivals are outside this delay-line model.
    fn heard(&self, label: &str, t: f64, c: f64) -> Option<Geo> {
        let (k, tr) = self.active(t)?;
        let a = tr.find(label)?;
        let lp = cr(&tr.cam_pos, tr.u(t)).0;
        // Before the first frame the actor holds its initial position.
        let mut hi = (t - tr.t0).max((tr.actors[a].1[0] - lp).len() / c);
        let mut lo = 0.;
        let mut tau = 0.;
        for i in 0..48 {
            let (p, v) = cr(&tr.actors[a].1, tr.u(t - tau));
            let d = p - lp;
            let dist = d.len();
            let residual = dist - c * tau;
            if residual.abs() <= c * 1e-9 {
                break;
            }
            if residual > 0. {
                lo = tau;
            } else {
                hi = tau;
            }
            let next = tau + residual / (c + d.dot(v) * tr.fps / dist);
            tau = if i < 8 && next > lo && next <= hi {
                next
            } else {
                0.5 * (lo + hi)
            };
        }
        Some(geo(tr, k, tr.actor(a, t - tau), t, tau))
    }

    /// Some trajectory marks camera cuts (`camera.cut`, Needs N1).
    pub(super) fn has_cuts(&self) -> bool {
        self.trajs.iter().flatten().any(|t| !t.cuts.is_empty())
    }

    fn cut_in(&self, shot: usize, from: f64, to: f64) -> bool {
        self.trajs[shot]
            .as_ref()
            .is_some_and(|tr| tr.cuts.iter().any(|&c| c > from && c <= to))
    }

    /// First envelope arrival of each supersonic flyby. For a straight segment,
    /// minimize emission time + range / c and retain tangencies on this segment.
    /// Sample the moving listener at arrival, excluding jumps across camera cuts.
    fn boom_samples(&self, label: &str, c: f64, sr: f64, n: usize) -> Vec<usize> {
        let mut times = Vec::new();
        for (shot, tr) in self
            .trajs
            .iter()
            .enumerate()
            .filter_map(|(k, tr)| Some((k, tr.as_ref()?)))
        {
            let Some(index) = tr.find(label) else {
                continue;
            };
            for (i, p) in tr.actors[index].1.windows(2).enumerate() {
                let v = (p[1] - p[0]) * tr.fps;
                let speed = v.len();
                if speed <= c || !speed.is_finite() {
                    continue;
                }
                let axis = v * (1. / speed);
                let beta = ((speed / c).powi(2) - 1.).sqrt();
                let start = tr.t0 + i as f64 / tr.fps;
                let mut arrival = start;
                for _ in 0..12 {
                    let d = cr(&tr.cam_pos, tr.u(arrival)).0 - p[0];
                    let along = d.dot(axis);
                    let offset = (d - axis * along).len();
                    let next = start + (along + offset * beta) / speed;
                    if (next - arrival).abs() * sr < 0.25 {
                        let emission = (along - offset / beta) / speed;
                        if emission >= 0.
                            && emission < 1. / tr.fps
                            && next >= 0.
                            && next * sr < n as f64
                            && !self.cut_in(shot, start, next)
                            && self.active(next).is_some_and(|(k, _)| k == shot)
                        {
                            times.push((next * sr).round() as usize);
                        }
                        break;
                    }
                    arrival = next;
                }
            }
        }
        times.sort_unstable();
        // Coalesce coincident tangencies of adjacent piecewise linear frames.
        times.dedup_by(|a, b| ((*a - *b) as f64) < BOOM_S * sr);
        times
    }

    /// The path of a `follow` layer over `n` samples, scanned per control block: where the delay
    /// read jumps (shot change, `camera.cut`, |dtau/dt| >= 0.9) and each segment's least delay.
    pub(super) fn follow(
        &self,
        label: &str,
        space: &Space,
        boom: bool,
        sr: f64,
        n: usize,
    ) -> Follow {
        let dt = CTL as f64 / sr;
        let (mut breaks, mut segs, mut min) = (vec![], vec![], f64::INFINITY);
        let (mut prev, mut absent, mut throttle) = (None::<(f64, usize)>, false, true);
        let mut taus = Vec::with_capacity(n / CTL + 2);
        for k in 0..=n / CTL + 1 {
            let t = k as f64 * dt;
            let Some(g) = self.heard(label, t, space.c) else {
                absent = true;
                taus.push(f64::NAN);
                continue;
            };
            throttle &= !g.throttle.is_nan();
            if let Some((tau0, shot0)) = prev
                && (shot0 != g.shot
                    || (g.tau - tau0).abs() >= 0.9 * dt
                    || self.cut_in(g.shot, t - dt, t))
            {
                breaks.push(k);
                segs.push(min);
                min = f64::INFINITY;
            }
            min = min.min(g.tau);
            prev = Some((g.tau, g.shot));
            taus.push(g.tau);
        }
        segs.push(min);
        let mut path = Follow {
            booms: if boom {
                self.boom_samples(label, space.c, sr, n)
            } else {
                Vec::new()
            },
            label: label.into(),
            breaks,
            segs,
            range: [f64::INFINITY, 0.],
            max_tau: 0.,
            absent,
            throttle,
            delay: space.delay,
            xfade: ((space.xfade_s * sr).round() as usize).max(1),
        };
        for (k, &tau) in taus.iter().enumerate().filter(|(_, t)| !t.is_nan()) {
            let a = path.applied(k, tau);
            path.range = [path.range[0].min(a), path.range[1].max(a)];
            path.max_tau = path.max_tau.max(a);
        }
        if absent && path.range[0] == f64::INFINITY {
            path.range = [0., 0.];
        }
        path
    }
}

const BOOM_S: f64 = 0.12;
pub(super) struct Follow {
    booms: Vec<usize>,
    pub(super) label: String,
    /// control blocks where the delay read jumps
    breaks: Vec<usize>,
    /// least delay of each segment between breaks
    segs: Vec<f64>,
    /// applied delay, least and most, s
    pub(super) range: [f64; 2],
    max_tau: f64,
    /// the actor is missing from the active shot somewhere: the layer is muted there
    pub(super) absent: bool,
    /// every frame carries `flight.throttle`
    pub(super) throttle: bool,
    delay: Delay,
    xfade: usize,
}

impl Follow {
    fn applied(&self, k: usize, tau: f64) -> f64 {
        match self.delay {
            Delay::Full => tau,
            Delay::Doppler => tau - self.segs[self.breaks.partition_point(|&b| b <= k)],
            Delay::Off => 0.,
        }
    }

    pub(super) fn breaks_s(&self, sr: f64) -> impl Iterator<Item = f64> + '_ {
        let dt = CTL as f64 / sr;
        // a run of consecutive break blocks is one break
        self.breaks
            .iter()
            .enumerate()
            .filter(move |&(i, &k)| i == 0 || self.breaks[i - 1] + 1 != k)
            .map(move |(_, &k)| k as f64 * dt)
    }
}

enum Kind<'a> {
    Off,
    Fixed,
    Follow {
        scene: &'a Scene,
        path: &'a Follow,
        c: f64,
        /// one per channel; empty with `delay: none`
        lines: Vec<dsp::DelayLine>,
        /// read delay in samples and its step per sample
        d: f64,
        dd: f64,
        /// crossfade from a delay held at the last value: (delay, samples done)
        xf: Option<(f64, usize)>,
    },
}

struct Occlusion {
    hit: Option<Hit>,
    gain: Ramp,
    wet: Ramp,
    filters: [dsp::OnePole; 2],
}

impl Occlusion {
    fn new(hit: Option<Hit>, sr: f64) -> Self {
        let mut oc = Self {
            hit: None,
            gain: Ramp::new(f64::NAN),
            wet: Ramp::new(f64::NAN),
            filters: Default::default(),
        };
        oc.target(hit, sr);
        oc
    }

    fn target(&mut self, hit: Option<Hit>, sr: f64) {
        let h = hit.unwrap_or_default();
        if hit != self.hit
            && let Some(hz) = h.hz
        {
            for f in &mut self.filters {
                f.set(hz, sr);
            }
        }
        self.hit = hit;
        self.gain.to(from_db(-h.loss_db));
        self.wet.to(if h.hz.is_some() { 1. } else { 0. });
    }

    fn apply(&mut self, samples: &mut [f64]) {
        let gain = self.gain.next();
        let wet = self.wet.next();
        for (f, x) in self.filters.iter_mut().zip(samples) {
            if wet > 0. {
                *x += wet * (f.lp(*x) - *x);
            }
            *x *= gain;
        }
    }
}

/// Per-voice spatial stage: propagation delay (Doppler), air low-pass, distance gain, pan.
pub(super) struct Ear<'a> {
    kind: Kind<'a>,
    space: &'a Space,
    air: Vec<dsp::OnePole>,
    air_on: bool,
    occlusion: Option<Box<Occlusion>>,
    gain: f64,
    dgain: f64,
    /// geometric pan x `pan_scale` for the current control block
    pub(super) pan: f64,
    sr: f64,
}

impl<'a> Ear<'a> {
    pub(super) fn new(
        place: &Place,
        scene: &'a Scene,
        space: &'a Space,
        follow: Option<&'a Follow>,
        ch: usize,
        sr: f64,
    ) -> Self {
        let mut ear = Self {
            kind: Kind::Off,
            space,
            air: (0..ch).map(|_| dsp::OnePole::default()).collect(),
            air_on: false,
            occlusion: None,
            gain: 1.,
            dgain: 0.,
            pan: 0.,
            sr,
        };
        let mut hit = None;
        match (place, follow) {
            (Place::Fixed(f), _) => {
                hit = Some(f.hit);
                ear.set_air(f.air_hz);
                ear.gain = f.gain;
                ear.pan = f.pan;
                ear.kind = Kind::Fixed;
            }
            (Place::Follow, Some(path)) => {
                let len = (path.max_tau * sr).ceil() as usize + CTL + 8;
                let lines = if path.delay == Delay::Off {
                    vec![]
                } else {
                    (0..ch).map(|_| dsp::DelayLine::new(len)).collect()
                };
                let (mut d, mut gain) = (0., 0.);
                if let Some(g) = scene.heard(&path.label, 0., space.c) {
                    hit = Some(space.trace(g.listener, g.source));
                    d = path.applied(0, g.tau) * sr;
                    gain = space.gain(g.dist);
                    ear.set_air(space.air(g.dist));
                    ear.pan = g.pan * space.pan_scale;
                }
                ear.gain = gain;
                ear.kind = Kind::Follow {
                    scene,
                    path,
                    c: space.c,
                    lines,
                    d,
                    dd: 0.,
                    xf: None,
                };
            }
            _ => {}
        }
        if space.has_occluders() {
            ear.occlusion = Some(Box::new(Occlusion::new(hit, sr)));
        }
        ear
    }

    pub(super) fn measure(&self, meter: &mut OcclusionMeter, sample: usize) {
        if let Some(oc) = &self.occlusion {
            meter.observe(oc.hit, sample);
        }
    }

    fn set_air(&mut self, hz: Option<f64>) {
        self.air_on = hz.is_some_and(|h| h < 0.45 * self.sr);
        if let Some(h) = hz.filter(|_| self.air_on) {
            for a in &mut self.air {
                a.set(h, self.sr);
            }
        }
    }

    /// A follow voice keeps sound in flight: it never stops before the timeline ends.
    pub(super) fn in_flight(&self) -> bool {
        matches!(self.kind, Kind::Follow { .. })
    }

    /// Targets reached at the end of control block `k`; a follow voice updates its signals.
    pub(super) fn block(&mut self, k: usize, sig: &mut Sig) {
        let sr = self.sr;
        let Kind::Follow {
            scene,
            path,
            c,
            d,
            dd,
            xf,
            ..
        } = &mut self.kind
        else {
            return;
        };
        let n = CTL as f64;
        let Some(g) = scene.heard(&path.label, (k + 1) as f64 * n / sr, *c) else {
            for s in [
                Signal::Speed,
                Signal::Distance,
                Signal::RadialSpeed,
                Signal::Height,
                Signal::Throttle,
            ] {
                sig[s as usize] = None;
            }
            self.dgain = -self.gain / n;
            if let Some(oc) = &mut self.occlusion {
                oc.target(None, sr);
            }
            return;
        };
        g.signals(sig);
        let target = path.applied(k + 1, g.tau) * sr;
        if path.breaks.binary_search(&(k + 1)).is_ok() {
            *xf = Some((*d, 0));
            *d = target;
            *dd = 0.;
        } else {
            *dd = (target - *d) / n;
        }
        let air = self.space.air(g.dist);
        self.dgain = (self.space.gain(g.dist) - self.gain) / n;
        self.pan = g.pan * self.space.pan_scale;
        if let Some(oc) = &mut self.occlusion {
            oc.target(Some(self.space.trace(g.listener, g.source)), sr);
        }
        self.set_air(air);
    }

    /// One frame: delayed, air-filtered signal after distance gain, and the send tap taken
    /// before distance gain.
    pub(super) fn tick(
        &mut self,
        x: [f64; 2],
        ch: usize,
        sample: usize,
        gain: f64,
    ) -> ([f64; 2], f64) {
        let mut y = x;
        if let Kind::Follow {
            lines,
            d,
            dd,
            xf,
            path,
            ..
        } = &mut self.kind
            && !lines.is_empty()
        {
            for (line, &v) in lines.iter_mut().zip(&x) {
                line.push(v);
            }
            for (out, line) in y.iter_mut().zip(lines.iter()) {
                *out = line.read(d.max(1.));
            }
            if let Some((old, i)) = *xf {
                let u = i as f64 / path.xfade as f64 * FRAC_PI_2;
                for (out, line) in y.iter_mut().zip(lines.iter()) {
                    *out = *out * u.sin() + line.read(old.max(1.)) * u.cos();
                }
                *xf = (i + 1 < path.xfade).then_some((old, i + 1));
            }
            *d += *dd;
        }
        // A bipolar N-wave at listener time, after the delay line, before air and occlusion.
        if let Kind::Follow { path, .. } = &self.kind
            && !path.booms.is_empty()
        {
            let i = path.booms.partition_point(|&at| at <= sample);
            if i > 0 {
                let elapsed = (sample - path.booms[i - 1]) as f64 / self.sr;
                if elapsed < BOOM_S {
                    let ramp = elapsed.min(BOOM_S - elapsed).min(0.001) * 1000.;
                    let pulse = gain * ramp * (1. - 2. * elapsed / BOOM_S);
                    for out in &mut y[..ch] {
                        *out += pulse;
                    }
                }
            }
        }
        if self.air_on {
            for (out, a) in y.iter_mut().zip(&mut self.air) {
                *out = a.lp(*out);
            }
        }
        let send = if ch == 2 { 0.5 * (y[0] + y[1]) } else { y[0] };
        // The diffuse reverb tap remains independent of direct-path obstructions.
        if let Some(oc) = &mut self.occlusion {
            oc.apply(&mut y[..ch]);
        }
        let g = self.gain;
        self.gain += self.dgain;
        ([y[0] * g, y[1] * g], send)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn event_times_count_from_the_first_rendered_frame() -> R<()> {
        let j = parse(
            br#"{"shots":[
              {"events":{"fps":24,"start_frame":12,"events":[{"trigger_id":"hit","frame":36},{"trigger_id":"t","time_s":1}]}},
              {"offset_s":2,"fps":30,"start_frame":30,"vfx_triggers":[{"kind":"on_contact","fired_frames":[45]}],"events":[{"id":"x","video_s":0.25}]}]}"#,
        )?;
        let sc = Scene::parse(&j, &mut Notes::default())?;
        let got: Vec<(&str, f64)> = sc.events.iter().map(|e| (e.name.as_str(), e.t)).collect();
        // (36 - 12) / 24; 1 - 12 / 24; 2 + 0.25; 2 + (45 - 30) / 30
        assert_eq!(got, [("hit", 1.), ("t", 0.5), ("x", 2.25), ("vfx.0", 2.5)]);
        let err = Scene::parse(
            &parse(br#"{"shots":[{"events":[{"trigger_id":"a","frame":3}]}]}"#)?,
            &mut Notes::default(),
        )
        .err()
        .map(|e| e.to_string())
        .unwrap_or_default();
        assert!(err.contains("shots[0].start_frame"), "{err}");
        Ok(())
    }

    #[test]
    fn a_marks_table_gives_named_events_at_its_video_seconds() -> R<()> {
        let j = parse(
            br#"{"shots":[{"offset_s":2,"events":{"fps":30,"window":[30,90],"cols":["name","frame","video_s"],"rows":[["0:hit",45,0.5],["line1",60,1]]}}]}"#,
        )?;
        let sc = Scene::parse(&j, &mut Notes::default())?;
        let got: Vec<(&str, f64)> = sc.events.iter().map(|e| (e.name.as_str(), e.t)).collect();
        assert_eq!(got, [("0:hit", 2.5), ("line1", 3.)]);
        assert!(sc.has_events);
        Ok(())
    }

    #[test]
    fn flyby_boom_arrives_at_cone_and_subsonic_stays_quiet() -> R<()> {
        let mut scene = Scene::parse(&parse(br#"{"shots":[]}"#)?, &mut Notes::default())?;
        let c = 343.;
        let sr = 8000.;
        for mach in [0.8, 1., 2.] {
            let path = (0..9)
                .map(|k| V(c * mach * (k as f64 - 4.), c, 0.))
                .collect();
            scene.trajs = vec![Some(Traj {
                t0: 0.,
                fps: 1.,
                cam_pos: vec![V::default(); 9],
                cam_target: vec![V(1., 0., 0.); 9],
                cam_up: vec![V::Y; 9],
                cuts: vec![],
                actors: vec![("plane".into(), path, vec![0.; 9])],
            })];
            let space = Space::parse(&J::Null, "space", sr)?;
            let path = scene.follow("plane", &space, true, sr, 64000);
            if mach <= 1. {
                assert!(path.booms.is_empty());
                continue;
            }
            let at = ((4. + 3f64.sqrt() / 2.) * sr).round() as usize;
            assert_eq!(path.booms, [at]);
            let mut ear = Ear::new(&Place::Follow, &scene, &space, Some(&path), 1, sr);
            assert_eq!(ear.tick([0.; 2], 1, at - 1, 1.).0[0], 0.);
            assert!(ear.tick([0.; 2], 1, at + 10, 1.).0[0] > 0.);
            assert!(
                scene
                    .follow("plane", &space, false, sr, 64000)
                    .booms
                    .is_empty()
            );
        }
        Ok(())
    }

    #[test]
    fn moving_sources_obey_propagation_delay_across_mach_one() -> R<()> {
        let mut scene = Scene::parse(&parse(br#"{"shots":[]}"#)?, &mut Notes::default())?;
        let c = 343.;
        for mach in [-0.8, 0.99, 1., 1.2] {
            let path = (0..9)
                .map(|k| V(c * (0.5 + mach * (k as f64 - 6.)), 0., 0.))
                .collect();
            scene.trajs = vec![Some(Traj {
                t0: 0.,
                fps: 1.,
                cam_pos: vec![V::default(); 9],
                cam_target: vec![V(1., 0., 0.); 9],
                cam_up: vec![V::Y; 9],
                cuts: vec![],
                actors: vec![("plane".into(), path, vec![0.; 9])],
            })];
            let g = scene.heard("plane", 6., c).unwrap();
            assert!((g.tau - 0.5 / (1. + mach)).abs() < 1e-8);
            assert!((g.dist / c - g.tau).abs() < 1e-8);
        }
        Ok(())
    }

    #[test]
    fn catmull_rom_passes_through_frames_and_holds_outside() {
        let p = [V(0., 0., 0.), V(1., 0., 0.), V(2., 0., 0.), V(3., 0., 0.)];
        let (x, v) = cr(&p, 1.5);
        assert!((x.0 - 1.5).abs() < 1e-12 && (v.0 - 1.).abs() < 1e-12);
        let (x, v) = cr(&p, 9.);
        assert!((x.0 - 3.).abs() < 1e-12 && v.0 == 0.);
    }
}
