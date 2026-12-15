//! Coverage camera (`shot.coverage`, w3g 2.7): cuts around the line between two actors. A cut's eye, aim and lens
//! are fixed at the cut's start time; `push` moves the eye over the cut; focus follows the cut's subject every frame
//! and `rack` pulls it to another one. Metres, degrees; cut times are output seconds from shot frame 0.

use crate::{
    R,
    acting::{CastRef, timing::min_jerk},
    fail,
    json::*,
    math::*,
    model::{Model, World},
    motion_diff::{round2, round4},
    render_types::{NEAR, View},
    shot::{
        SubjectFrame,
        camera_moves::{CameraMove, MoveKind, apply_moves, default_framing},
        shot_size_fields, sig,
    },
    vfx::Clock,
};
use std::sync::OnceLock;

/// Default lens per shot, 35 mm full-frame equivalent: (name, focal length mm, f-number). `tool preset coverage_shot`.
pub(crate) const LENSES: [(&str, f64, f64); 7] = [
    ("master", 28., 5.6),
    ("two", 40., 4.),
    ("ots", 50., 2.8),
    ("single_medium", 50., 2.8),
    ("single_closeup", 85., 2.),
    ("single_extreme_closeup", 100., 2.),
    ("insert", 100., 2.8),
];
/// Full-frame sensor height (m): vertical fov 2·atan(12 mm / f) and the circle of confusion in pixels.
const SENSOR_H: f64 = 0.024;
/// |n·(facing A + facing B)| below this picks the right side (the pair faces each other or along the line).
const SIDE_TIE: f64 = 0.3;
/// Insert eye elevation above the target, degrees.
const INSERT_DOWN_DEG: f64 = 35.;
/// Skinned points sampled per mesh for an actor's box at a cut start.
const BOX_SAMPLES: usize = 4096;
/// Share of the frame height left above a framed head's top (single, ots).
const HEADROOM: f64 = 0.08;
/// Over the shoulder: the eye stands `OTS_BACK` x Y's height behind Y's head (camera.rs over_shoulder's 0.48 H), or
/// further back when X's closeup needs it; Y's inner edge sits `OTS_Y` of the frame width in from Y's side; X's head
/// is `OTS_X` (NDC) toward the other side.
const OTS_BACK: f64 = 0.48;
const OTS_Y: f64 = 0.3;
const OTS_X: f64 = 0.3;
const COLS: [&str; 17] = [
    "cut", "from", "to", "shot", "on", "side", "lens_mm", "f_stop", "aperture", "dist_m", "look_x",
    "ab_x", "f", "eye_m", "head_in", "h_frac", "fg_cover",
];
/// `result.coverage` head_in / h_frac / fg_cover: vertices sampled per mesh on each output frame.
pub(crate) const MEASURE_SAMPLES: usize = 512;

/// `tool preset coverage_shot <name>`: the default lens of one `LENSES` row.
pub(crate) fn shot_preset(name: &str) -> Option<J> {
    LENSES.iter().find(|l| l.0 == name).map(|&(_, mm, f_stop)| {
        obj([
            ("lens_mm", J::Num(mm)),
            ("f_stop", J::Num(f_stop)),
            ("vfov_deg", J::Num(round2(vfov(mm)))),
        ])
    })
}

/// Side of the A→B line the camera stands on; right = û × up, A's right while A faces B.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Side {
    Right,
    Left,
}

impl Side {
    fn parse(v: &J, field: &str) -> R<Option<Side>> {
        if *v == J::Null {
            return Ok(None);
        }
        match v.s()? {
            "right" => Ok(Some(Side::Right)),
            "left" => Ok(Some(Side::Left)),
            other => fail(&format!(
                "{field}: unknown side '{other}'; accepted: right, left"
            )),
        }
    }
    fn sign(self) -> f64 {
        match self {
            Side::Right => 1.,
            Side::Left => -1.,
        }
    }
    fn name(self) -> &'static str {
        match self {
            Side::Right => "right",
            Side::Left => "left",
        }
    }
}

#[derive(Clone, Copy)]
enum Size {
    Medium,
    Closeup,
    ExtremeCloseup,
}

impl Size {
    /// The `camera.shot_size` row whose target and frame height a single of this size takes.
    fn name(self) -> &'static str {
        match self {
            Size::Medium => "medium",
            Size::Closeup => "closeup",
            Size::ExtremeCloseup => "extreme_closeup",
        }
    }
}

/// What a cut field names: an actor (eye midpoint, else head, else the middle of its nodes) or one of its nodes.
enum Aim {
    Actor(usize),
    Node(usize, String),
}

/// A point located every frame: the pair's midpoint, an actor or an actor's node.
#[derive(Clone, Copy)]
enum Point<'a> {
    Pair,
    Actor(usize),
    Node(usize, &'a str),
}

impl Aim {
    fn point(&self) -> Point<'_> {
        match self {
            Aim::Actor(i) => Point::Actor(*i),
            Aim::Node(i, name) => Point::Node(*i, name),
        }
    }
}

enum Shot {
    Master {
        on: Option<usize>,
    },
    Two {
        on: Option<usize>,
    },
    Ots {
        on: usize,
        over: usize,
    },
    Single {
        on: usize,
        over: usize,
        size: Size,
        angle_deg: f64,
    },
    Insert(Aim),
}

impl Shot {
    fn name(&self) -> &'static str {
        match self {
            Shot::Master { .. } => "master",
            Shot::Two { .. } => "two",
            Shot::Ots { .. } => "ots",
            Shot::Single { .. } => "single",
            Shot::Insert(_) => "insert",
        }
    }
    /// Row of `LENSES` with this shot's default lens.
    fn lens_row(&self) -> usize {
        match self {
            Shot::Master { .. } => 0,
            Shot::Two { .. } => 1,
            Shot::Ots { .. } => 2,
            Shot::Single { size, .. } => match size {
                Size::Medium => 3,
                Size::Closeup => 4,
                Size::ExtremeCloseup => 5,
            },
            Shot::Insert(_) => 6,
        }
    }
    /// Cut fields this shot does not read.
    fn unused(&self) -> &'static [&'static str] {
        match self {
            Shot::Master { .. } | Shot::Two { .. } | Shot::Insert(_) => {
                &["over", "size", "angle_deg"]
            }
            Shot::Ots { .. } => &["size", "angle_deg"],
            Shot::Single { .. } => &[],
        }
    }
}

struct Rack {
    to: Aim,
    /// Output s.
    at: f64,
    dur_s: f64,
    /// `space: "dioptre"`: the pull eases 1 / distance instead of metres.
    dioptre: bool,
}

impl Rack {
    /// The focus `u` of the way from depth `on` to depth `to`.
    fn pull(&self, on: f64, to: f64, u: f64) -> f64 {
        if self.dioptre {
            let (on, to) = (on.max(NEAR), to.max(NEAR));
            1. / (1. / on + (1. / to - 1. / on) * u)
        } else {
            on + (to - on) * u
        }
    }
}

struct Cut {
    /// Output s from shot frame 0.
    at: f64,
    shot: Shot,
    lens_mm: f64,
    f_stop: f64,
    /// Requested side in force at this cut (its own, else the previous cut's, else `coverage.side`).
    side: Option<Side>,
    /// Fraction of the eye-target distance covered over the cut; negative pulls out.
    push: f64,
    rack: Option<Rack>,
}

impl Cut {
    fn parse(
        c: &J,
        k: usize,
        prev: Option<&Cut>,
        side: Option<Side>,
        pair: [usize; 2],
        labels: &[String],
    ) -> R<Cut> {
        let path = format!("coverage.cuts[{k}]");
        let at = match (&c["at"], prev) {
            (J::Null, None) => 0.,
            (J::Null, Some(_)) => {
                return fail(&format!(
                    "{path}.at: give the cut time; only the first cut defaults to 0 s"
                ));
            }
            (v, _) => v.f()?,
        };
        if let Some(p) = prev
            && at <= p.at
        {
            return fail(&format!(
                "{path}.at: {at} s is not after cuts[{}].at {} s; cuts are in time order",
                k - 1,
                p.at
            ));
        }
        let opt_actor = |key: &str| -> R<Option<usize>> {
            match &c[key] {
                J::Null => Ok(None),
                v => actor(v, labels, &format!("{path}.{key}")).map(Some),
            }
        };
        let name = c["shot"].s()?;
        let subject = || -> R<usize> {
            opt_actor("on")?
                .ok_or_else(|| format!("{path}.on: give the actor the {name} cut shows").into())
        };
        let partner = |on: usize| -> R<usize> {
            match opt_actor("over")? {
                Some(over) if over == on => fail(&format!(
                    "{path}.over: '{}' is also the cut's on actor",
                    labels[on]
                )),
                Some(over) => Ok(over),
                None if pair.contains(&on) => Ok(pair[usize::from(pair[0] == on)]),
                None => fail(&format!(
                    "{path}.over: give the actor '{}' looks at (it is not in coverage.pair)",
                    labels[on]
                )),
            }
        };
        let shot = match name {
            "master" => Shot::Master {
                on: opt_actor("on")?,
            },
            "two" => Shot::Two {
                on: opt_actor("on")?,
            },
            "ots" => {
                let on = subject()?;
                Shot::Ots {
                    on,
                    over: partner(on)?,
                }
            }
            "single" => {
                let on = subject()?;
                let size = match &c["size"] {
                    J::Null => Size::Medium,
                    v => match v.s()? {
                        "medium" => Size::Medium,
                        "closeup" => Size::Closeup,
                        "extreme_closeup" => Size::ExtremeCloseup,
                        other => {
                            return fail(&format!(
                                "{path}.size: unknown size '{other}'; accepted: medium, closeup, extreme_closeup"
                            ));
                        }
                    },
                };
                Shot::Single {
                    on,
                    over: partner(on)?,
                    size,
                    angle_deg: c["angle_deg"].opt_f(15.)?,
                }
            }
            "insert" => Shot::Insert(aim(&c["on"], labels, &format!("{path}.on"))?),
            other => {
                return fail(&format!(
                    "{path}.shot: unknown shot '{other}'; accepted: master, two, ots, single, insert"
                ));
            }
        };
        for key in shot.unused().iter().filter(|key| c[**key] != J::Null) {
            crate::system::adjusted(
                &format!("coverage.cuts.{k}.{key}"),
                c[*key].clone(),
                J::Null,
                "not_used_by_shot",
            );
        }
        let rack = match &c["rack"] {
            J::Null => None,
            r => Some(Rack {
                to: aim(&r["to"], labels, &format!("{path}.rack.to"))?,
                at: r["at"].opt_f(at)?,
                dur_s: r["dur_s"].opt_f(0.6)?,
                dioptre: match r["space"].s().unwrap_or("m") {
                    "m" => false,
                    "dioptre" => true,
                    other => {
                        return fail(&format!(
                            "{path}.rack.space must be 'm' or 'dioptre', got '{other}'"
                        ));
                    }
                },
            }),
        };
        let (_, lens_mm, f_stop) = LENSES[shot.lens_row()];
        Ok(Cut {
            at,
            lens_mm: c["lens_mm"].opt_f(lens_mm)?,
            f_stop: c["f_stop"].opt_f(f_stop)?,
            side: Side::parse(&c["side"], &format!("{path}.side"))?
                .or(prev.map_or(side, |p| p.side)),
            push: c["push"].opt_f(0.)?,
            rack,
            shot,
        })
    }

    /// The actor the cut is on (look_x); none for the pair and for inserts.
    fn subject(&self) -> Option<usize> {
        match &self.shot {
            Shot::Master { on } | Shot::Two { on } => *on,
            Shot::Ots { on, .. } | Shot::Single { on, .. } => Some(*on),
            Shot::Insert(_) => None,
        }
    }

    fn focus(&self) -> Point<'_> {
        match &self.shot {
            Shot::Master { on } | Shot::Two { on } => on.map_or(Point::Pair, Point::Actor),
            Shot::Ots { on, .. } | Shot::Single { on, .. } => Point::Actor(*on),
            Shot::Insert(a) => a.point(),
        }
    }
}

/// A cut's camera at its start time.
struct Setup {
    eye: V,
    target: V,
    fov: f64,
    /// The framed actor; `apply_moves` scales truck/crane by its height.
    subject: SubjectFrame,
}

pub(crate) struct Coverage {
    pair: [usize; 2],
    /// `coverage.side`.
    side: Option<Side>,
    cuts: Vec<Cut>,
    fps: f64,
    /// Side from the pair's facing at the first cut, for cuts without a requested side.
    derived: OnceLock<(Side, &'static str)>,
    /// Each cut's camera, built when the cut is first shown (a pure function of the cut, cached).
    setups: Vec<OnceLock<Setup>>,
}

impl Coverage {
    /// `j` = the shot job. None without `coverage`. Cut times are numbers here (the request boundary rewrote marks).
    pub(crate) fn parse(j: &J, labels: &[String], fps: f64) -> R<Option<Coverage>> {
        let c = &j["coverage"];
        if *c == J::Null {
            return Ok(None);
        }
        exclusive(j)?;
        let pair = match &c["pair"] {
            J::Null => speakers(&j["script"], labels)?,
            p => {
                let [a, b] = p.items()? else {
                    return fail("coverage.pair: give two actor labels");
                };
                [
                    actor(a, labels, "coverage.pair[0]")?,
                    actor(b, labels, "coverage.pair[1]")?,
                ]
            }
        };
        if pair[0] == pair[1] {
            return fail(&format!(
                "coverage.pair: give two different actors, got '{}' twice",
                labels[pair[0]]
            ));
        }
        let side = Side::parse(&c["side"], "coverage.side")?;
        let master = obj([("shot", st("master"))]);
        let list = match c["cuts"].list()? {
            [] => std::slice::from_ref(&master),
            list => list,
        };
        let mut cuts: Vec<Cut> = Vec::with_capacity(list.len());
        for (k, cut) in list.iter().enumerate() {
            let cut = Cut::parse(cut, k, cuts.last(), side, pair, labels)?;
            cuts.push(cut);
        }
        let setups = cuts.iter().map(|_| OnceLock::new()).collect();
        Ok(Some(Coverage {
            pair,
            side,
            cuts,
            fps,
            derived: OnceLock::new(),
            setups,
        }))
    }

    /// View of output frame `f` and whether a cut starts at `f`. `end` = the shot's last frame (the last cut's push
    /// ends there); `center`/`radius` = the scene bounds sphere every camera source fits its depth range to.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn view(
        &self,
        f: usize,
        clock: &Clock,
        cast: &[CastRef],
        sw: usize,
        sh: usize,
        near: f64,
        end: usize,
        center: V,
        radius: f64,
    ) -> R<(View, bool)> {
        let k = self.active(f);
        let cut = &self.cuts[k];
        let s = match self.setups[k].get() {
            Some(s) => s,
            None => {
                let s = self.setup(k, clock, cast, sw.max(1) as f64 / sh.max(1) as f64)?;
                self.setups[k].get_or_init(|| s)
            }
        };
        let (mut eye, mut target) = (s.eye, s.target);
        if cut.push != 0. {
            let f0 = cut.at * self.fps;
            let f1 = self
                .cuts
                .get(k + 1)
                .map_or(end as f64, |next| next.at * self.fps - 1.);
            let push = CameraMove {
                kind: if cut.push > 0. {
                    MoveKind::PushIn
                } else {
                    MoveKind::PullOut
                },
                amount: cut.push.abs(),
                frames: [f0, f1.max(f0 + 1.)],
                curve: st("ease_in_out"),
            };
            (eye, target) = apply_moves(&[push], eye, target, f as f64, self.fps, &s.subject)?;
        }
        let view = look(eye, target, s.fov, near, sw, sh)?.fit_depth(center, radius, 0.);
        Ok((view, f > 0 && self.active(f - 1) != k))
    }

    /// Focus and aperture of frame `f`'s final view (after camera.move, shake and kicks, PLAN I9): the depth of the
    /// cut's subject, pulled toward `rack.to` over the rack.
    pub(crate) fn focus(
        &self,
        view: &mut View,
        f: usize,
        clock: &Clock,
        cast: &[CastRef],
    ) -> R<()> {
        let k = self.active(f);
        let cut = &self.cuts[k];
        let t = clock.at(f as f64 / self.fps);
        let on = view.space(self.locate(cut.focus(), cast, t, k, "on")?).2;
        let focus = match &cut.rack {
            None => on,
            Some(r) => {
                let to = view
                    .space(self.locate(r.to.point(), cast, t, k, "rack.to")?)
                    .2;
                r.pull(on, to, min_jerk((f as f64 / self.fps - r.at) / r.dur_s))
            }
        };
        view.focus = focus.max(NEAR);
        view.aperture = aperture(cut.lens_mm, cut.f_stop, view.focus, view.h);
        Ok(())
    }

    /// `result.coverage`: one row per cut shown in `views` (frames `start..`), measured at the cut's middle frame;
    /// head_in / h_frac / fg_cover at its worst frame (`worst_frame`, `drawn`).
    pub(crate) fn report(
        &self,
        views: &[View],
        cast: &[CastRef],
        clock: &Clock,
        start: usize,
        drawn: &dyn Fn(usize) -> Vec<Drawn>,
    ) -> J {
        let mut rows = Vec::new();
        let mut flips = Vec::new();
        let mut prev: Option<(usize, f64)> = None;
        let mut i = 0;
        while i < views.len() {
            let k = self.active(start + i);
            let j = (i + 1..views.len())
                .find(|&j| self.active(start + j) != k)
                .unwrap_or(views.len());
            let mid = (i + j - 1) / 2;
            let (v, t) = (&views[mid], clock.at((start + mid) as f64 / self.fps));
            let cut = &self.cuts[k];
            let look_x = cut
                .subject()
                .and_then(|o| head_forward(&cast[o], t))
                .map(|d| v.right.dot(d));
            let [xa, xb] = self.pair.map(|p| screen_x(v, anchor_at(&cast[p], t)));
            let eyeline = match cut.shot {
                Shot::Ots { on, .. } | Shot::Single { on, .. } => look_x.map(|x| (on, x)),
                _ => None,
            };
            if let (Some((o0, x0)), Some((o1, x1))) = (prev, eyeline)
                && o0 != o1
                && x0 * x1 >= 0.
            {
                flips.push(num(rows.len()));
            }
            prev = eyeline;
            let on = match &cut.shot {
                Shot::Insert(Aim::Node(a, node)) => st(&format!("{}:{node}", cast[*a].label)),
                Shot::Insert(Aim::Actor(a)) => st(cast[*a].label),
                _ => cut.subject().map_or(J::Null, |o| st(cast[o].label)),
            };
            let side = cut.side.or_else(|| self.derived.get().map(|d| d.0));
            let worst = self.worst_frame(cut, &views[i..j], start + i, drawn);
            rows.push(arr([
                num(k),
                J::Num(round2((start + i) as f64 / self.fps)),
                J::Num(round2((start + j) as f64 / self.fps)),
                st(cut.shot.name()),
                on,
                side.map_or(J::Null, |s| st(s.name())),
                J::Num(cut.lens_mm),
                J::Num(cut.f_stop),
                J::Num(round4(v.aperture)),
                J::Num(round2(v.focus)),
                look_x.map_or(J::Null, |x| J::Num(round2(x))),
                J::Num(if xa > xb {
                    1.
                } else if xa < xb {
                    -1.
                } else {
                    0.
                }),
                worst.map_or(J::Null, |w| num(w.0)),
                worst.map_or(J::Null, |w| nums(w.1.a().map(round2))),
                worst
                    .and_then(|w| w.2[0])
                    .map_or(J::Null, |x| J::Num(sig(x, 2))),
                worst
                    .and_then(|w| w.2[1])
                    .map_or(J::Null, |x| J::Num(sig(x, 2))),
                worst
                    .and_then(|w| w.2[2])
                    .map_or(J::Null, |x| J::Num(sig(x, 2))),
            ]));
            i = j;
        }
        let side_source = match (self.side, self.derived.get()) {
            (Some(_), _) => "request",
            (None, Some(d)) => d.1,
            (None, None) => "cuts",
        };
        obj([
            ("cols", arr(COLS.map(st))),
            ("rows", J::Arr(rows)),
            ("side_source", st(side_source)),
            ("eyeline_flips", J::Arr(flips)),
        ])
    }

    /// The frame of `views` (output frames `f0..`) whose
    /// framing numbers (`framing_numbers`, the worst actor the cut shows, every other actor an occluder) are worst:
    /// lowest head_in, then highest fg_cover, then lowest h_frac. `drawn(f)` = every cast actor's drawn geometry on
    /// output frame f. (output frame, eye, numbers); None for an insert.
    fn worst_frame(
        &self,
        cut: &Cut,
        views: &[View],
        f0: usize,
        drawn: &dyn Fn(usize) -> Vec<Drawn>,
    ) -> Option<(usize, V, [Option<f64>; 3])> {
        let shown = match cut.shot {
            Shot::Ots { on, .. } | Shot::Single { on, .. } => vec![on],
            Shot::Master { on } | Shot::Two { on } => on.map_or(self.pair.to_vec(), |o| vec![o]),
            Shot::Insert(_) => return None,
        };
        let key = |n: &[Option<f64>; 3]| {
            (
                n[0].unwrap_or(1.),
                -n[2].unwrap_or(0.),
                n[1].unwrap_or(f64::INFINITY),
            )
        };
        views
            .iter()
            .enumerate()
            .map(|(k, v)| {
                let cast = drawn(f0 + k);
                let worst = shown
                    .iter()
                    .map(|&a| {
                        let others: Vec<&Drawn> = (0..cast.len())
                            .filter(|&b| b != a)
                            .map(|b| &cast[b])
                            .collect();
                        framing_numbers(v, &cast[a], &others)
                    })
                    .reduce(|a, b| if key(&b) < key(&a) { b } else { a })
                    .unwrap_or([None; 3]);
                (f0 + k, v.eye, worst)
            })
            .min_by(|a, b| {
                key(&a.2)
                    .partial_cmp(&key(&b.2))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
    }

    /// Cut shown at output frame `f`: the last one starting at or before it (the first also covers earlier frames).
    fn active(&self, f: usize) -> usize {
        self.cuts
            .partition_point(|c| c.at * self.fps <= f as f64 + 1e-6)
            .saturating_sub(1)
    }

    fn derived(&self, clock: &Clock, cast: &[CastRef]) -> R<(Side, &'static str)> {
        if let Some(d) = self.derived.get() {
            return Ok(*d);
        }
        let at = self.cuts[0].at;
        let [a, b] = self.pair.map(|i| frame_of(&cast[i], clock.at(at)));
        let n = normal(&a, &b).ok_or_else(|| apart(cast, self.pair, at))?;
        Ok(*self
            .derived
            .get_or_init(|| facing_side(n, a.forward, b.forward)))
    }

    fn setup(&self, k: usize, clock: &Clock, cast: &[CastRef], aspect: f64) -> R<Setup> {
        let cut = &self.cuts[k];
        let t = clock.at(cut.at);
        let frames: Vec<SubjectFrame> = cast.iter().map(|c| frame_of(c, t)).collect();
        let [a, b] = self.pair;
        let n = normal(&frames[a], &frames[b]).ok_or_else(|| apart(cast, self.pair, cut.at))?;
        let side = match cut.side {
            Some(s) => s,
            None => self.derived(clock, cast)?.0,
        };
        let n = n * side.sign();
        let fov = vfov(cut.lens_mm);
        let (eye, target, fov, subject) = match &cut.shot {
            Shot::Master { .. } | Shot::Two { .. } => {
                // two subjects: default_framing adds no lead-room screen_offset
                let fr = default_framing(&[frames[a], frames[b]], aspect, fov, Some(yaw_deg(n)));
                (
                    fr.target + orbit(fr.yaw_deg, fr.pitch_deg) * fr.distance,
                    fr.target,
                    fr.fov_deg,
                    frames[a],
                )
            }
            Shot::Ots { on, over } => {
                let x = frames[*on];
                let head = head_of(&cast[*on], t, &x);
                let fh = single_height(Size::Closeup, &x, head[1].1 - head[0].1)?;
                let (y, yf) = (&cast[*over], &frames[*over]);
                let (w, place) = y.timeline.at(y.model, t);
                // behind Y's head joint, not its hips (a quadruped's are a body length back) nor its head-mesh
                // centre (hair and ribbons trail it)
                let c = head[0].lerp(head[1], 0.5);
                let along = flat(c - yf.hips).unit().dot(flat(c - yf.head)).max(0.);
                let dist = (along + OTS_BACK * height(yf)).max(fit_distance(fh, fov, aspect));
                let (eye, target) = ots_camera(
                    head,
                    yf.hips,
                    &samples(y.model, &w, place),
                    n,
                    fov,
                    aspect,
                    dist,
                );
                (eye, target, fov, x)
            }
            Shot::Single {
                on,
                over,
                size,
                angle_deg,
            } => {
                let x = frames[*on];
                // the head box's top plus headroom is the frame top, at the head's centre across
                let [lo, hi] = head_of(&cast[*on], t, &x);
                let fh = single_height(*size, &x, hi.1 - lo.1)?;
                let target = V(
                    0.5 * (lo.0 + hi.0),
                    hi.1 + (HEADROOM - 0.5) * fh,
                    0.5 * (lo.2 + hi.2),
                );
                let d = fit_distance(fh, fov, aspect);
                let dir = single_dir(x.hips, frames[*over].hips, n, *angle_deg);
                (target + dir * d, target, fov, x)
            }
            Shot::Insert(aim) => {
                let (target, size, x) = match aim {
                    Aim::Actor(i) => (frames[*i].center, extent(&frames[*i]), frames[*i]),
                    Aim::Node(i, name) => (
                        node_at(&cast[*i], name, t)
                            .map_err(|e| format!("coverage.cuts[{k}].on: {e}"))?,
                        // a node has no box of its own: 0.1 H, about a hand's length
                        0.1 * height(&frames[*i]),
                        frames[*i],
                    ),
                };
                let d = fit_distance((2.5 * size).max(0.12), fov, aspect);
                (target + insert_dir(n) * d, target, fov, x)
            }
        };
        Ok(Setup {
            eye,
            target,
            fov,
            subject,
        })
    }

    fn locate(&self, p: Point<'_>, cast: &[CastRef], t: f64, k: usize, key: &str) -> R<V> {
        Ok(match p {
            Point::Pair => {
                let [a, b] = self.pair.map(|i| anchor_at(&cast[i], t));
                a.lerp(b, 0.5)
            }
            Point::Actor(i) => anchor_at(&cast[i], t),
            Point::Node(i, name) => {
                node_at(&cast[i], name, t).map_err(|e| format!("coverage.cuts[{k}].{key}: {e}"))?
            }
        })
    }
}

/// Coverage sets the camera, lens and focus; a second source of any of them in the same job is refused.
fn exclusive(j: &J) -> R<()> {
    let top = [
        "camera_keys",
        "follow_actor",
        "follow_bone",
        "fov_deg",
        "camera_mode",
    ]
    .into_iter()
    .filter(|k| j[*k] != J::Null)
    .map(str::to_owned);
    let camera = j["camera"]
        .obj()
        .into_iter()
        .flatten()
        .filter(|(k, v)| {
            **v != J::Null && !matches!(k.as_str(), "near_clip" | "move" | "handheld_drift")
        })
        .map(|(k, _)| format!("camera.{k}"));
    let dof = ["focus_distance", "focus_actor", "focus_bone", "aperture"]
        .into_iter()
        .filter(|k| j["dof"][*k] != J::Null)
        .map(|k| format!("dof.{k}"));
    match top.chain(camera).chain(dof).next() {
        Some(field) => fail(&format!(
            "coverage: the request also gives {field}; coverage sets camera, lens and focus per cut (camera.near_clip, camera.move, handheld_drift still apply)"
        )),
        None => Ok(()),
    }
}

/// First two distinct `say` speakers of the script.
fn speakers(script: &J, labels: &[String]) -> R<[usize; 2]> {
    let mut found: Vec<usize> = Vec::new();
    for (k, item) in script.list()?.iter().enumerate() {
        if item["say"] == J::Null {
            continue;
        }
        let who = match &item["who"] {
            J::Arr(list) => list.as_slice(),
            one => std::slice::from_ref(one),
        };
        for name in who {
            let i = actor(name, labels, &format!("script[{k}].who"))?;
            if !found.contains(&i) {
                found.push(i);
            }
        }
    }
    match found[..] {
        [a, b, ..] => Ok([a, b]),
        _ => fail(&format!(
            "coverage.pair: give two actor labels; the script has {} speaker(s)",
            found.len()
        )),
    }
}

fn actor(v: &J, labels: &[String], field: &str) -> R<usize> {
    let name = v.s()?;
    labels.iter().position(|l| l == name).ok_or_else(|| {
        format!(
            "{field}: '{name}' is not an actor; actors: {}",
            labels.join(", ")
        )
        .into()
    })
}

fn aim(v: &J, labels: &[String], field: &str) -> R<Aim> {
    let name = match v {
        J::Null => return fail(&format!("{field}: give an actor label or 'label:node'")),
        v => v.s()?,
    };
    let find = |l: &str| labels.iter().position(|x| x == l);
    if let Some(i) = find(name) {
        return Ok(Aim::Actor(i));
    }
    match name
        .split_once(':')
        .and_then(|(l, node)| Some((find(l)?, node)))
    {
        Some((i, node)) => Ok(Aim::Node(i, node.to_owned())),
        None => fail(&format!(
            "{field}: '{name}' is neither an actor nor 'label:node'; actors: {}",
            labels.join(", ")
        )),
    }
}

fn apart(
    cast: &[CastRef],
    [a, b]: [usize; 2],
    at: f64,
) -> Box<dyn std::error::Error + Send + Sync> {
    format!(
        "coverage.pair: '{}' and '{}' stand on one spot at {at} s; the line between them needs them apart (stage or offset)",
        cast[a].label, cast[b].label
    )
    .into()
}

/// Actor posed at actor time `t`, framed by its skinned box.
fn frame_of(c: &CastRef, t: f64) -> SubjectFrame {
    let (w, place) = c.timeline.at(c.model, t);
    let (lo, hi) = mesh_box(c.model, &w, place);
    SubjectFrame::from_actor(c.model, &c.timeline.body, &w, place, lo, hi, None)
}

/// Box of the posed, skinned mesh samples (the nodes without meshes; the placement without nodes).
pub(crate) fn mesh_box(m: &Model, w: &World, place: M) -> (V, V) {
    hull(samples(m, w, place).into_iter())
        .or_else(|| hull(w.iter().map(|n| place.pt(n.1))))
        .unwrap_or((place.1, place.1))
}

/// About `BOX_SAMPLES` evenly strided vertices of each mesh, posed and placed.
fn samples(m: &Model, w: &World, place: M) -> Vec<V> {
    m.meshes
        .iter()
        .flat_map(|mesh| {
            mesh.skin_samples(w, (mesh.verts.len() / BOX_SAMPLES).max(1))
                .into_iter()
                .map(move |p| place.pt(p))
        })
        .collect()
}

/// Head samples: the posed vertices skinned mostly to the head role (else the last neck node) or a node under it
/// (hair, hat, horns), a mesh without skin by its own node, placed; meshes flagged in `hidden` left out. Empty
/// without a head role.
fn head_points(
    m: &Model,
    body: &crate::body::Body,
    w: &World,
    place: M,
    hidden: &[bool],
) -> Vec<V> {
    let Some(head) = body.head.or(body.neck.last().copied()) else {
        return vec![];
    };
    let under = |mut k: usize| loop {
        if k == head {
            break true;
        }
        match m.parent.get(k).copied().flatten() {
            Some(p) => k = p,
            None => break false,
        }
    };
    m.meshes
        .iter()
        .enumerate()
        .filter(|(mid, _)| hidden.get(*mid) != Some(&true))
        .flat_map(|(_, mesh)| {
            let node = |i: usize| {
                mesh.weights
                    .get(i)
                    .and_then(|ws| ws.iter().max_by(|a, b| a.1.total_cmp(&b.1)))
                    .and_then(|&(j, _)| mesh.binds.get(j))
                    .map_or(mesh.node, |b| b.0)
            };
            let keep = (0..mesh.verts.len())
                .step_by((mesh.verts.len() / BOX_SAMPLES).max(1))
                .filter(|&i| under(node(i)));
            mesh.skin_indices(w, keep)
                .into_iter()
                .map(move |p| place.pt(p))
        })
        .collect()
}

/// Head box at actor time `t` (`head_points`); `x`'s posed box without head samples.
fn head_of(c: &CastRef, t: f64, x: &SubjectFrame) -> [V; 2] {
    let (w, place) = c.timeline.at(c.model, t);
    hull(head_points(c.model, &c.timeline.body, &w, place, &[]).into_iter())
        .map_or([x.lo, x.hi], |(lo, hi)| [lo, hi])
}

/// One actor's drawn geometry on one frame, world space, what `framing_numbers` measures.
#[derive(Default)]
pub(crate) struct Drawn {
    pub(crate) body: Vec<V>,
    pub(crate) head: Vec<V>,
    pub(crate) tris: Vec<[V; 3]>,
}

impl Drawn {
    /// `m` posed by `w` and placed by `place`, meshes flagged in `hidden` left out: about `per_mesh` samples per
    /// mesh, head samples by `body`'s roles (`head_points`; none without `body`), every triangle.
    pub(crate) fn of(
        m: &Model,
        w: &World,
        place: M,
        body: Option<&crate::body::Body>,
        hidden: &[bool],
        per_mesh: usize,
    ) -> Self {
        let drawn = || {
            m.meshes
                .iter()
                .enumerate()
                .filter(|(mid, mesh)| !mesh.verts.is_empty() && hidden.get(*mid) != Some(&true))
                .map(|(_, mesh)| mesh)
        };
        Self {
            body: drawn()
                .flat_map(|mesh| {
                    mesh.skin_samples(w, (mesh.verts.len() / per_mesh).max(1))
                        .into_iter()
                        .map(move |p| place.pt(p))
                })
                .collect(),
            head: body.map_or_else(Vec::new, |b| head_points(m, b, w, place, hidden)),
            tris: drawn()
                .flat_map(|mesh| {
                    let p: Vec<V> = mesh.skin(w).into_iter().map(|v| place.pt(v)).collect();
                    mesh.triangles.iter().map(move |t| t.map(|i| p[i]))
                })
                .collect(),
        }
    }
}

/// Measured framing of `own` through `view` (uv 0..1 across the frame, y down; samples behind the eye left out):
/// [`head_in` share of the 2D box of its head samples in front that lies inside the frame, times the share of head
/// samples in front (0 with none in front, None without head samples); `h_frac` the height of the part of its box
/// inside the frame over the frame height; `fg_cover` share of the frame (64 x 36 cell centres) inside the
/// projected triangles of the `others` whose samples in front lie nearer on average (None without others)].
/// `h_frac` and `fg_cover` are None when no sample of `own` is inside the frame.
pub(crate) fn framing_numbers(view: &View, own: &Drawn, others: &[&Drawn]) -> [Option<f64>; 3] {
    // (uv box, mean depth, samples in front, samples inside the frame)
    let boxed = |pts: &[V]| {
        let inf = f64::INFINITY;
        let (mut b, mut depth, mut n, mut inside) = ([inf, inf, -inf, -inf], 0., 0usize, 0usize);
        for &p in pts {
            let v = view.space(p);
            if v.2 <= view.near {
                continue;
            }
            let s = view.project(v);
            let (u, w) = (s.0 / view.w as f64, s.1 / view.h as f64);
            b = [b[0].min(u), b[1].min(w), b[2].max(u), b[3].max(w)];
            depth += v.2;
            n += 1;
            // sensors' `in_frame`, so a frames_report row exists exactly when these are measured
            inside += usize::from((0.0..1.0).contains(&u) && (0.0..1.0).contains(&w));
        }
        (n > 0).then(|| (b, depth / n as f64, n, inside))
    };
    let clip = |b: [f64; 4]| b.map(|x| x.clamp(0., 1.));
    let area = |b: [f64; 4]| (b[2] - b[0]).max(0.) * (b[3] - b[1]).max(0.);
    let hd = (!own.head.is_empty()).then(|| {
        boxed(&own.head).map_or(0., |(b, _, n, _)| {
            let inside = match area(b) {
                a if a > 1e-12 => area(clip(b)) / a,
                _ => f64::from(u8::from(clip(b) == b)),
            };
            inside * n as f64 / own.head.len() as f64
        })
    });
    let Some((b, depth, ..)) = boxed(&own.body).filter(|o| o.3 > 0) else {
        return [hd, None, None];
    };
    let fg = (!others.is_empty()).then(|| {
        const GW: usize = 64;
        const GH: usize = 36;
        let mut cell = [false; GW * GH];
        let uv = |v: V| {
            let s = view.project(v);
            [
                s.0 / view.w as f64 * GW as f64,
                s.1 / view.h as f64 * GH as f64,
            ]
        };
        let edge = |p: [f64; 2], q: [f64; 2], r: [f64; 2]| {
            (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0])
        };
        // cells whose centre index k + 0.5 lies in [lo, hi], within 0..n
        let span = |lo: f64, hi: f64, n: usize| {
            (lo - 0.5).ceil().max(0.) as usize
                ..((hi - 0.5).floor() + 1.).clamp(0., n as f64) as usize
        };
        let nearer = others
            .iter()
            .filter(|o| boxed(&o.body).is_some_and(|b| b.1 < depth));
        for o in nearer {
            for t in &o.tris {
                // Clip before projection, as in the renderer. A triangle can become a quad.
                let points = t.map(|p| view.space(p));
                let mut poly = [V::default(); 4];
                let mut n = 0usize;
                for i in 0..3 {
                    let (a, b) = (points[(i + 2) % 3], points[i]);
                    if (a.2 < view.near) != (b.2 < view.near) {
                        poly[n] = a.lerp(b, (view.near - a.2) / (b.2 - a.2));
                        poly[n].2 = view.near;
                        n += 1;
                    }
                    if b.2 >= view.near {
                        poly[n] = b;
                        n += 1;
                    }
                }
                for i in 2..n {
                    let [a, b, c] = [poly[0], poly[i - 1], poly[i]].map(uv);
                    let area = edge(a, b, c);
                    if area.abs() < 1e-12 {
                        continue;
                    }
                    for y in span(a[1].min(b[1]).min(c[1]), a[1].max(b[1]).max(c[1]), GH) {
                        for x in span(a[0].min(b[0]).min(c[0]), a[0].max(b[0]).max(c[0]), GW) {
                            let p = [x as f64 + 0.5, y as f64 + 0.5];
                            if [edge(a, b, p), edge(b, c, p), edge(c, a, p)]
                                .iter()
                                .all(|e| e * area >= 0.)
                            {
                                cell[y * GW + x] = true;
                            }
                        }
                    }
                }
            }
        }
        cell.iter().filter(|&&c| c).count() as f64 / (GW * GH) as f64
    });
    let b = clip(b);
    [hd, Some(b[3] - b[1]), fg]
}

/// Frame height of a single of `size` on X: the size's share of X's height (`camera.shot_size`), at least X's head
/// height `hh` with headroom above and below.
fn single_height(size: Size, x: &SubjectFrame, hh: f64) -> R<f64> {
    let share = shot_size_fields(size.name())?["frame_height_x_subject_height"].f()?;
    Ok((share * height(x)).max(hh / (1. - 2. * HEADROOM)))
}

pub(crate) fn hull(points: impl Iterator<Item = V>) -> Option<(V, V)> {
    points.fold(None, |b, p| {
        Some(b.map_or((p, p), |(lo, hi): (V, V)| {
            (
                V(lo.0.min(p.0), lo.1.min(p.1), lo.2.min(p.2)),
                V(hi.0.max(p.0), hi.1.max(p.1), hi.2.max(p.2)),
            )
        }))
    })
}

/// Where a label points: the eye midpoint, else the head, else the middle of the actor's nodes.
fn anchor_at(c: &CastRef, t: f64) -> V {
    let (w, place) = c.timeline.at(c.model, t);
    let b = &c.timeline.body;
    match (b.eyes, b.head) {
        ([Some(l), Some(r)], _) => place.pt(w[l].1.lerp(w[r].1, 0.5)),
        (_, Some(h)) => place.pt(w[h].1),
        _ => hull(w.iter().map(|n| place.pt(n.1))).map_or(place.1, |(lo, hi)| lo.lerp(hi, 0.5)),
    }
}

fn node_at(c: &CastRef, name: &str, t: f64) -> R<V> {
    let id = c.model.id(name)?;
    let (w, place) = c.timeline.at(c.model, t);
    Ok(place.pt(w[id].1))
}

/// Head front (rest character front carried by the head bone), world, unit; None without a head role.
fn head_forward(c: &CastRef, t: f64) -> Option<V> {
    let b = &c.timeline.body;
    let head = b.head?;
    let (w, place) = c.timeline.at(c.model, t);
    Some(place.dir(b.carried(c.model, &w, head)[0]).unit())
}

/// Horizontal screen position (camera x over depth) of a world point.
fn screen_x(v: &View, p: V) -> f64 {
    let c = v.space(p);
    c.0 / c.2.max(1e-6)
}

/// Floor normal of the line A→B: û × up (camera on the right of A facing B); None when they share one spot.
fn normal(a: &SubjectFrame, b: &SubjectFrame) -> Option<V> {
    let u = flat(b.hips - a.hips);
    (u.len() > 1e-3).then(|| u.unit().cross(V::Y))
}

/// The side whose normal the pair's summed facing points along (both face the camera); under SIDE_TIE: right.
fn facing_side(n: V, fa: V, fb: V) -> (Side, &'static str) {
    let v = n.dot(fa + fb);
    if v.abs() < SIDE_TIE {
        (Side::Right, "tie")
    } else if v > 0. {
        (Side::Right, "facing")
    } else {
        (Side::Left, "facing")
    }
}

/// Over-the-shoulder (eye, target) on X past Y, from the n side. `head` = X's head box; `y_hips`, `y_pts` = Y's hips
/// and posed samples. The eye is level with X's head centre, `dist` back from it along the line Y hips - X head, and
/// aims so X's head top sits at the headroom line, `OTS_X` toward the n side. It steps out along n until the
/// innermost of Y's samples inside the frame height sits at `OTS_Y` of the width from Y's side (bisection; the edge
/// moves away from X as the eye steps out).
fn ots_camera(
    head: [V; 2],
    y_hips: V,
    y_pts: &[V],
    n: V,
    fov: f64,
    aspect: f64,
    dist: f64,
) -> (V, V) {
    let c = head[0].lerp(head[1], 0.5);
    let top = V(c.0, head[1].1, c.2);
    let back = flat(c - y_hips).unit() * -dist;
    let tv = (0.5 * fov.to_radians()).tan();
    let th = tv * aspect;
    // (up, right signed toward n, forward) of a camera at `eye` aimed at `at`
    let basis = |eye: V, at: V| {
        let b = (eye - at).unit();
        let r = V::Y.cross(b).unit();
        (b.cross(r), if r.dot(n) < 0. { -r } else { r }, -b)
    };
    let aim = |s: f64| {
        let eye = c + back + n * s;
        let (up, right, _) = basis(eye, top);
        let l = (top - eye).len();
        let target = top - right * (OTS_X * l * th) - up * ((1. - 2. * HEADROOM) * l * tv);
        (eye, target)
    };
    let edge = |s: f64| {
        let (eye, target) = aim(s);
        let (up, right, fwd) = basis(eye, target);
        y_pts
            .iter()
            .map(|&p| p - eye)
            .filter(|q| q.dot(fwd) > NEAR && q.dot(up).abs() <= tv * q.dot(fwd))
            .map(|q| q.dot(right) / (th * q.dot(fwd)))
            .fold(f64::NEG_INFINITY, f64::max)
    };
    let (mut lo, mut hi) = (0., back.len());
    for _ in 0..30 {
        let mid = 0.5 * (lo + hi);
        if edge(mid) > 2. * OTS_Y - 1. {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    aim(hi)
}

/// Single: direction from X toward Y on the floor, turned `angle_deg` about up toward the n side.
fn single_dir(x_hips: V, y_hips: V, n: V, angle_deg: f64) -> V {
    let u = flat(y_hips - x_hips).unit();
    let out = V::Y.cross(u);
    let out = if out.dot(n) < 0. { -out } else { out };
    let (s, c) = angle_deg.to_radians().sin_cos();
    u * c + out * s
}

/// Insert eye direction: from the n side, INSERT_DOWN_DEG above the target.
fn insert_dir(n: V) -> V {
    let (s, c) = INSERT_DOWN_DEG.to_radians().sin_cos();
    n * c + V::Y * s
}

/// Eye distance that fits frame height `fh` in the vertical fov (camera.rs shot_size distance rule).
fn fit_distance(fh: f64, fov_deg: f64, aspect: f64) -> f64 {
    (fh / (2. * (0.5 * fov_deg.to_radians()).tan()) / aspect.min(1.)).max(0.15)
}

/// Vertical fov (deg) of a full-frame lens: 2·atan(12 mm / f).
fn vfov(mm: f64) -> f64 {
    2. * (500. * SENSOR_H / mm).atan().to_degrees()
}

/// Renderer aperture whose blur radius |d−s|·a·8/d px equals the thin-lens circle of confusion
/// f²|d−s| / (N·d·(s−f)) on a 24 mm sensor `h_px` pixels high: a = f²·h_px / (16·N·(s−f)·0.024).
fn aperture(mm: f64, f_stop: f64, focus: f64, h_px: usize) -> f64 {
    let f = mm * 1e-3;
    f * f * h_px as f64 / (16. * f_stop * (focus - f).max(1e-3) * SENSOR_H)
}

/// Direction target→eye of camera.rs's orbit angles (yaw about +Y from +Z toward +X, pitch up).
fn orbit(yaw_deg: f64, pitch_deg: f64) -> V {
    let (y, p) = (yaw_deg.to_radians(), pitch_deg.to_radians());
    V(y.sin() * p.cos(), p.sin(), y.cos() * p.cos())
}

/// The orbit yaw whose direction is `v`'s floor direction.
fn yaw_deg(v: V) -> f64 {
    v.0.atan2(v.2).to_degrees()
}

fn flat(v: V) -> V {
    V(v.0, 0., v.2)
}

fn height(s: &SubjectFrame) -> f64 {
    (s.hi.1 - s.lo.1).max(0.25)
}

fn extent(s: &SubjectFrame) -> f64 {
    let d = s.hi - s.lo;
    d.0.max(d.1).max(d.2)
}

/// Perspective view from `eye` aimed at `target`, up +Y.
fn look(eye: V, target: V, fov: f64, near: f64, w: usize, h: usize) -> R<View> {
    let back = (eye - target).unit();
    let right = V::Y.cross(back).unit();
    if right.len() < 0.99 {
        return fail(&format!(
            "coverage camera has no view basis: eye {:?}, target {:?} (eye at or straight above its target)",
            eye.a(),
            target.a()
        ));
    }
    Ok(View {
        target,
        shake: V::default(),
        fov,
        lights: None,
        eye,
        right,
        up: back.cross(right),
        back,
        focal: 0.5 * h as f64 / (0.5 * fov.to_radians()).tan(),
        w,
        h,
        range: [f64::INFINITY, f64::NEG_INFINITY],
        actor_range: [0.; 2],
        near,
        focus: (eye - target).len(),
        ortho: false,
        aperture: 0.,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f64, b: f64, tol: f64) -> bool {
        (a - b).abs() <= tol
    }

    /// Upright actor of height `h` standing at floor point `at`, facing `forward`.
    fn person(at: V, h: f64, forward: V) -> SubjectFrame {
        let hips = at + V(0., 0.53 * h, 0.);
        SubjectFrame {
            center: at + V(0., 0.5 * h, 0.),
            radius: 0.5 * h,
            lo: at - V(0.25, 0., 0.15),
            hi: at + V(0.25, h, 0.15),
            head: at + V(0., 0.93 * h, 0.),
            chest: at + V(0., 0.72 * h, 0.),
            hips,
            forward,
            shoulder_span: None,
            scene_frame: None,
        }
    }

    fn labels() -> Vec<String> {
        ["A", "B", "charm"].map(String::from).to_vec()
    }

    fn job(coverage: &str) -> J {
        parse(format!(r#"{{"coverage":{coverage}}}"#).as_bytes()).unwrap()
    }

    #[test]
    fn line_normal_is_the_right_of_a_facing_b() {
        let a = person(V(0., 0., 0.), 1.75, V(1., 0., 0.));
        let b = person(V(2.4, 0., 0.), 1.75, V(-1., 0., 0.));
        let n = normal(&a, &b).unwrap();
        // A faces +X with up +Y: its right is +Z
        assert!(near(n.2, 1., 1e-12) && near(n.0, 0., 1e-12), "{n:?}");
        assert!(normal(&a, &person(V(0., 0., 0.0005), 1.7, V(0., 0., 1.))).is_none());
    }

    #[test]
    fn side_follows_the_summed_facing() {
        let n = V(0., 0., 1.);
        assert_eq!(
            facing_side(n, V(1., 0., 0.), V(-1., 0., 0.)),
            (Side::Right, "tie")
        );
        assert_eq!(
            facing_side(n, V(0., 0., 1.), V(0.6, 0., 0.8)),
            (Side::Right, "facing")
        );
        assert_eq!(
            facing_side(n, V(0., 0., -1.), V(0., 0., -1.)),
            (Side::Left, "facing")
        );
        assert_eq!(
            facing_side(n, V(0.99, 0., 0.1), V(-0.99, 0., 0.1)),
            (Side::Right, "tie")
        );
    }

    #[test]
    fn master_yaw_puts_the_eye_on_the_side_normal() {
        for n in [
            V(0., 0., 1.),
            V(0., 0., -1.),
            V(1., 0., 0.),
            V(-0.6, 0., 0.8),
        ] {
            let d = orbit(yaw_deg(n), 8.);
            assert!(near(d.len(), 1., 1e-12));
            assert!(
                near(d.1, 8f64.to_radians().sin(), 1e-12),
                "pitch 8 deg up: {d:?}"
            );
            let h = flat(d).unit();
            assert!(h.dot(n) > 1. - 1e-12, "{n:?} -> {d:?}");
        }
    }

    #[test]
    fn ots_puts_y_on_its_side_at_the_share_and_x_head_clear_of_it() {
        // Y: a 0.5 m x 1.75 m slab at the origin; X's head box 2.4 m away along +X
        let y_pts: Vec<V> = (0..=20)
            .flat_map(|i| (0..=10).map(move |k| V(0., i as f64 * 0.0875, k as f64 * 0.05 - 0.25)))
            .collect();
        let head = [V(2.3, 1.5, -0.1), V(2.5, 1.75, 0.1)];
        let (fov, aspect) = (vfov(50.), 16. / 9.);
        let dist = 2.4 + OTS_BACK * 1.75;
        for n in [V(0., 0., 1.), V(0., 0., -1.)] {
            let (eye, target) = ots_camera(head, V(0., 0.9, 0.), &y_pts, n, fov, aspect, dist);
            assert!(near(eye.0, 2.4 - dist, 1e-9), "0.48 H behind Y: {eye:?}");
            assert!(eye.dot(n) > 0.25, "out past Y's side toward n: {eye:?}");
            let v = look(eye, target, fov, NEAR, 1600, 900).unwrap();
            let tv = 0.5 * v.h as f64 / v.focal;
            // NDC x toward n of the points inside the frame height
            let x = |p: V| {
                let c = v.space(p);
                (c.1.abs() <= tv * c.2).then(|| c.0 / c.2 / v.right.dot(n).signum() / (tv * aspect))
            };
            let edge = y_pts
                .iter()
                .filter_map(|&p| x(p))
                .fold(f64::NEG_INFINITY, f64::max);
            assert!(near(edge, 2. * OTS_Y - 1., 0.01), "Y's inner edge {edge}");
            assert!(near(x(head[0].lerp(head[1], 0.5)).unwrap(), OTS_X, 0.05));
        }
    }

    #[test]
    fn single_turns_off_the_eyeline_toward_the_camera_side() {
        let (x, y) = (V(0., 0.9, 0.), V(2.4, 0.9, 0.));
        let d = single_dir(x, y, V(0., 0., 1.), 15.);
        assert!(
            near(d.0, 15f64.to_radians().cos(), 1e-12)
                && near(d.2, 15f64.to_radians().sin(), 1e-12)
        );
        let d = single_dir(x, y, V(0., 0., -1.), 15.);
        assert!(near(d.2, -15f64.to_radians().sin(), 1e-12), "{d:?}");
        // closeup of a 1.75 m actor at 85 mm, 2.39:1: frame height 0.38 H
        let d = fit_distance(0.38 * 1.75, vfov(85.), 2.39);
        assert!(
            near(d, 0.665 / (2. * 8.0353f64.to_radians().tan()), 1e-3),
            "{d}"
        );
    }

    #[test]
    fn insert_looks_down_35_from_the_camera_side() {
        let d = insert_dir(V(0., 0., -1.));
        assert!(near(d.1.asin().to_degrees(), 35., 1e-9) && d.2 < 0. && near(d.0, 0., 1e-12));
        // a 0.2 m prop fills 2.5 x its size; a 2 cm one still gets 0.12 m
        let fov = vfov(100.);
        assert!(near(
            fit_distance(0.5, fov, 1.5),
            0.5 / (2. * (fov.to_radians() / 2.).tan()),
            1e-12
        ));
        assert!(fit_distance((2.5_f64 * 0.02).max(0.12), fov, 1.5) > fit_distance(0.05, fov, 1.5));
    }

    #[test]
    fn lens_fov_and_aperture_match_a_full_frame_thin_lens() {
        assert!(near(vfov(85.), 16.07, 0.01), "{}", vfov(85.));
        assert!(near(vfov(50.), 26.99, 0.01));
        // shader radius |d-s|·a·8/d px == half the thin-lens circle of confusion in sensor pixels
        let (mm, n, s, d, h) = (50., 2., 3., 6., 1080usize);
        let a = aperture(mm, n, s, h);
        let f = mm * 1e-3;
        let coc_px = f * f * (d - s) / (n * d * (s - f)) / SENSOR_H * h as f64;
        assert!(near((d - s) * a * 8. / d, coc_px / 2., 1e-9));
    }

    #[test]
    fn cuts_parse_in_time_order_with_lens_defaults() {
        let j = job(
            r#"{"pair":["A","B"],"cuts":[{"shot":"master"},{"at":1.5,"shot":"ots","on":"B","push":0.2},
                {"at":3,"shot":"single","on":"A","size":"closeup","side":"left"},{"at":4,"shot":"insert","on":"charm"},
                {"at":5,"shot":"two","rack":{"to":"A:head","at":5.2}}]}"#,
        );
        let c = Coverage::parse(&j, &labels(), 24.).unwrap().unwrap();
        assert_eq!(c.pair, [0, 1]);
        assert_eq!(
            [
                c.active(0),
                c.active(35),
                c.active(36),
                c.active(72),
                c.active(500)
            ],
            [0, 0, 1, 2, 4]
        );
        let lens: Vec<(f64, f64)> = c.cuts.iter().map(|c| (c.lens_mm, c.f_stop)).collect();
        assert_eq!(
            lens,
            [(28., 5.6), (50., 2.8), (85., 2.), (100., 2.8), (40., 4.)]
        );
        assert!(matches!(c.cuts[1].shot, Shot::Ots { on: 1, over: 0 }));
        // a requested side carries to later cuts
        assert_eq!(
            c.cuts.iter().map(|c| c.side).collect::<Vec<_>>(),
            [
                None,
                None,
                Some(Side::Left),
                Some(Side::Left),
                Some(Side::Left)
            ]
        );
        assert!(matches!(c.cuts[4].focus(), Point::Pair));
        assert!(
            matches!(&c.cuts[4].rack, Some(Rack { to: Aim::Node(0, n), at, dur_s, dioptre: false }) if n == "head" && *at == 5.2 && *dur_s == 0.6)
        );
        assert_eq!(
            shot_preset("single_closeup").unwrap()["vfov_deg"],
            J::Num(16.07)
        );
    }

    #[test]
    fn rack_space_dioptre_pulls_evenly_in_one_over_distance() {
        let j = job(
            r#"{"pair":["A","B"],"cuts":[{"shot":"two","rack":{"to":"A"}},{"at":1,"shot":"two","rack":{"to":"B","space":"dioptre"}}]}"#,
        );
        let c = Coverage::parse(&j, &labels(), 24.).unwrap().unwrap();
        let [m, d] = [0, 1].map(|k| c.cuts[k].rack.as_ref().unwrap());
        assert!(!m.dioptre && d.dioptre);
        for u in [0., 0.25, 0.5, 0.9, 1.] {
            assert!(near(m.pull(2., 20., u), 2. + 18. * u, 1e-12));
            assert!(near(1. / d.pull(2., 20., u), 0.5 + (0.05 - 0.5) * u, 1e-12));
        }
        let bad =
            job(r#"{"pair":["A","B"],"cuts":[{"shot":"two","rack":{"to":"A","space":"ft"}}]}"#);
        assert!(Coverage::parse(&bad, &labels(), 24.).is_err());
    }

    #[test]
    fn pair_defaults_to_the_first_two_speakers() {
        let mut j = job(r#"{}"#);
        j["script"] = parse(
            br#"[{"who":"B","do":"approach","to":"A"},{"who":"B","say":"Hi"},{"who":["B","A"],"say":"Ho"}]"#,
        )
        .unwrap();
        let c = Coverage::parse(&j, &labels(), 30.).unwrap().unwrap();
        assert_eq!(c.pair, [1, 0]);
        assert_eq!(c.cuts.len(), 1, "no cuts = one master");
        assert!(
            Coverage::parse(&J::Obj(Default::default()), &labels(), 30.)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn errors_name_the_field() {
        let err = |cov: &str, extra: &str| {
            let mut j = job(cov);
            if !extra.is_empty() {
                let e = parse(extra.as_bytes()).unwrap();
                for (k, v) in e.obj().unwrap() {
                    j[k.as_str()] = v.clone();
                }
            }
            Coverage::parse(&j, &labels(), 24.)
                .err()
                .map(|e| e.to_string())
                .unwrap_or_default()
        };
        let pair = r#""pair":["A","B"]"#;
        assert!(
            err(
                &format!(r#"{{{pair},"cuts":[{{"shot":"master"}}]}}"#),
                r#"{"camera_keys":[]}"#
            )
            .contains("camera_keys")
        );
        assert!(
            err(&format!(r#"{{{pair}}}"#), r#"{"camera":{"pos":[0,1,2]}}"#).contains("camera.pos")
        );
        assert_eq!(
            err(
                &format!(r#"{{{pair}}}"#),
                r#"{"camera":{"near_clip":0.05}}"#
            ),
            ""
        );
        assert!(
            err(&format!(r#"{{{pair}}}"#), r#"{"dof":{"aperture":2}}"#).contains("dof.aperture")
        );
        assert!(
            err(
                &format!(r#"{{{pair},"cuts":[{{"shot":"master"}},{{"at":0,"shot":"two"}}]}}"#),
                ""
            )
            .starts_with("coverage.cuts[1].at")
        );
        assert!(
            err(
                &format!(r#"{{{pair},"cuts":[{{"shot":"master"}},{{"shot":"two"}}]}}"#),
                ""
            )
            .starts_with("coverage.cuts[1].at")
        );
        assert!(
            err(&format!(r#"{{{pair},"cuts":[{{"shot":"ots"}}]}}"#), "")
                .starts_with("coverage.cuts[0].on")
        );
        assert!(
            err(
                &format!(r#"{{{pair},"cuts":[{{"shot":"single","on":"charm"}}]}}"#),
                ""
            )
            .starts_with("coverage.cuts[0].over")
        );
        assert_eq!(
            err(
                &format!(r#"{{{pair},"cuts":[{{"shot":"master","size":"closeup"}}]}}"#),
                ""
            ),
            "",
            "a field the shot does not read is reported, not refused"
        );
        assert!(
            err(
                &format!(r#"{{{pair},"cuts":[{{"shot":"insert","on":"C:hand"}}]}}"#),
                ""
            )
            .starts_with("coverage.cuts[0].on")
        );
        assert!(err(r#"{"pair":["A","A"]}"#, "").starts_with("coverage.pair"));
        assert!(err(r#"{}"#, "").starts_with("coverage.pair"));
    }

    /// Eye 5 m out on +Z looking at the origin, 60 deg vfov, 16:9; the half-width and half-height of the frame on
    /// the plane z = 0.
    fn front_view() -> (View, f64, f64) {
        let v = look(V(0., 0., 5.), V::default(), 60., NEAR, 1600, 900).unwrap();
        let half = |px: usize| 5. * 0.5 * px as f64 / v.focal;
        let (hw, hh) = (half(v.w), half(v.h));
        (v, hw, hh)
    }

    /// The four corners of an axis-aligned square of half-size `r` at (x, y) on the plane z.
    fn square(x: f64, y: f64, z: f64, r: f64) -> Vec<V> {
        vec![
            V(x - r, y - r, z),
            V(x + r, y - r, z),
            V(x + r, y + r, z),
            V(x - r, y + r, z),
        ]
    }

    /// A quad [x0, x1] x [y0, y1] on the plane z: its corners and two triangles.
    fn wall(x: [f64; 2], y: [f64; 2], z: f64) -> Drawn {
        let c = [
            V(x[0], y[0], z),
            V(x[1], y[0], z),
            V(x[1], y[1], z),
            V(x[0], y[1], z),
        ];
        Drawn {
            body: c.to_vec(),
            head: vec![],
            tris: vec![[c[0], c[1], c[2]], [c[0], c[2], c[3]]],
        }
    }

    fn actor(body: Vec<V>, head: Vec<V>) -> Drawn {
        Drawn {
            body,
            head,
            tris: vec![],
        }
    }

    #[test]
    fn head_in_is_the_share_of_the_head_inside_the_frame() {
        let (v, hw, _) = front_view();
        let body = square(0., 0., 0., 1.);
        let n = |head: Vec<V>| framing_numbers(&v, &actor(body.clone(), head), &[])[0].unwrap();
        assert_eq!(n(square(0., 0., 0., 0.1)), 1.);
        // centred on the right edge of the frame
        assert!(near(n(square(hw, 0., 0., 0.1)), 0.5, 0.01));
        // wholly right of the frame, and behind the eye
        assert_eq!(n(square(3. * hw, 0., 0., 0.1)), 0.);
        assert_eq!(n(square(0., 0., 9., 0.1)), 0.);
        assert_eq!(
            framing_numbers(&v, &actor(body, vec![]), &[])[0],
            None,
            "no head"
        );
    }

    #[test]
    fn h_frac_is_the_height_of_the_part_inside_the_frame() {
        let (v, _, hh) = front_view();
        // a square and its centre
        let h = |r: f64| {
            let mut body = square(0., 0., 0., r);
            body.push(V::default());
            framing_numbers(&v, &actor(body, vec![]), &[])[1].unwrap()
        };
        // the middle half of the frame height
        assert!(near(h(0.5 * hh), 0.5, 1e-9));
        // three frame heights tall: the part inside is the whole height, not 3
        assert!(near(h(3. * hh), 1., 1e-9));
    }

    #[test]
    fn fg_cover_is_the_frame_share_under_a_nearer_actor() {
        let (v, _, _) = front_view();
        let own = actor(square(0., 0., 0., 1.), vec![]);
        // at 2.5 m from the eye, from past the left edge to the centre line, past the top and bottom
        let left = wall([-9., 0.], [-9., 9.], 2.5);
        assert_eq!(framing_numbers(&v, &own, &[&left])[2], Some(0.5));
        // the same wall behind the actor covers nothing in front of it
        let behind = wall([-9., 0.], [-9., 9.], -3.);
        assert_eq!(framing_numbers(&v, &own, &[&behind])[2], Some(0.));
        assert_eq!(framing_numbers(&v, &own, &[])[2], None, "no other actor");
        // Both triangles cross the near plane, but the visible part still covers the left half.
        let mut crossing = wall([-9., 0.], [-9., 9.], 2.5);
        for p in crossing
            .body
            .iter_mut()
            .chain(crossing.tris.iter_mut().flatten())
        {
            if p.0 < 0. {
                p.2 = 6.;
            }
        }
        assert_eq!(framing_numbers(&v, &own, &[&crossing])[2], Some(0.5));
    }

    #[test]
    fn an_actor_out_of_view_has_no_height_or_cover_and_its_head_reads_0() {
        let (v, hw, _) = front_view();
        let left = wall([-9., 0.], [-9., 9.], 2.5);
        for (x, z) in [(3. * hw, 0.), (0., 9.)] {
            let away = actor(square(x, 0., z, 1.), square(x, 0., z, 0.1));
            assert_eq!(
                framing_numbers(&v, &away, &[&left]),
                [Some(0.), None, None],
                "at x {x}, z {z}"
            );
        }
    }

    #[test]
    fn worst_frame_is_the_frame_whose_head_is_least_in() {
        let j = job(r#"{"pair":["A","B"],"cuts":[{"shot":"single","on":"A"}]}"#);
        let c = Coverage::parse(&j, &labels(), 24.).unwrap().unwrap();
        let (v, hw, _) = front_view();
        let views = [v; 240];
        // Only the very last frame has a cropped head.
        let mut head_x = [0.; 240];
        head_x[239] = hw;
        let drawn = |f: usize| {
            let x = head_x[f - 10];
            vec![
                actor(square(0., 0., 0., 1.), square(x, 0., 0., 0.1)),
                actor(square(3. * hw, 0., 0., 1.), vec![]),
            ]
        };
        let (f, eye, n) = c.worst_frame(&c.cuts[0], &views, 10, &drawn).unwrap();
        assert_eq!(f, 249);
        assert_eq!(eye.a(), [0., 0., 5.]);
        assert!(near(n[0].unwrap(), 0.5, 0.01), "{n:?}");
    }
}
