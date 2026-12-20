//! Time expressions, named marks and bound positions (w3b). `resolve` rewrites them at the request
//! boundary into the plain numbers and position forms every reader takes, so readers stay unchanged
//! and a request without them is returned untouched.
use crate::{
    R, fail,
    json::*,
    math::*,
    model::{Model, World},
    shot_beats::Timeline,
    spec::{AddlProps, SchemaSpec, TypeSpec},
    vfx::Clock,
};
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::Arc,
};

/// Clock of a named time: output (frame / fps), world (`time_scale_keys`), actor (`time_scale_keys`
/// and `hitstops`).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum TimeClock {
    Output,
    World,
    Actor,
}

/// Axes of a bind offset: world (Y up), actor placement, bone frame, view (right, up, back).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Space {
    World,
    Actor,
    Bone,
    Camera,
}

impl Space {
    pub fn parse(v: &J, default: Space, field: &str) -> R<Space> {
        Ok(match v.s() {
            _ if *v == J::Null => default,
            Ok("world") => Space::World,
            Ok("actor") => Space::Actor,
            Ok("bone") => Space::Bone,
            Ok("camera") => Space::Camera,
            _ => {
                return fail(&format!(
                    "{field}: got {}, accepted: \"world\", \"actor\", \"bone\", \"camera\"",
                    v.got()
                ));
            }
        })
    }
    fn name(self) -> &'static str {
        match self {
            Space::World => "world",
            Space::Actor => "actor",
            Space::Bone => "bone",
            Space::Camera => "camera",
        }
    }
}

#[derive(Clone, Copy)]
pub struct Bind {
    pub actor: usize,
    pub bone: Option<usize>,
    pub offset: V,
    pub space: Space,
}

#[derive(Clone, Copy)]
pub enum Pos {
    At(V),
    Bound(Bind),
}

pub enum Mode {
    /// Every run and leaf dry run: models load, everything resolves or fails.
    Full,
    /// Batch dry run: no models; names that need them stay pending.
    Plan,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Unit {
    S,
    F,
}

impl Unit {
    fn secs(self, n: f64, fps: f64) -> f64 {
        match self {
            Unit::S => n,
            Unit::F => n / fps,
        }
    }
}

/// The schema `x-time` value of a field.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    At(TimeClock, Unit),
    Len(Unit),
    Edit,
    /// A request mark: keeps the clock of the time it names.
    Native,
}

fn parse_kind(k: &str) -> Option<Kind> {
    use TimeClock::*;
    Some(match k {
        "s:output" => Kind::At(Output, Unit::S),
        "s:world" => Kind::At(World, Unit::S),
        "s:actor" => Kind::At(Actor, Unit::S),
        "f:output" => Kind::At(Output, Unit::F),
        "f:world" => Kind::At(World, Unit::F),
        "f:actor" => Kind::At(Actor, Unit::F),
        "len:s" => Kind::Len(Unit::S),
        "len:f" => Kind::Len(Unit::F),
        "s:edit" => Kind::Edit,
        _ => return None,
    })
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Base<'a> {
    Lit(f64, Unit),
    After,
    AfterName(&'a str, u32),
    Name(&'a str, u32),
}

#[derive(Debug)]
struct Expr<'a> {
    base: Base<'a>,
    /// Summed offsets: [seconds, frames].
    off: [f64; 2],
}

impl Expr<'_> {
    fn offset(&self, fps: f64) -> f64 {
        self.off[0] + self.off[1] / fps
    }

    fn at(&self, base: f64, fps: f64) -> f64 {
        if self.off == [0., 0.] {
            return base;
        }
        let t = base + self.offset(fps);
        // Only absorb arithmetic roundoff at a frame edge, including cancellation.
        let edge = (t * fps).round() / fps;
        let scale = base.abs() + self.off[0].abs() + (self.off[1] / fps).abs();
        if (t - edge).abs() <= 2. * f64::EPSILON * scale {
            edge
        } else {
            t
        }
    }
}

fn unexpected(e: &str, i: usize) -> String {
    match e[i..].chars().next() {
        Some(c) => format!("unexpected '{c}' at {i}"),
        None => format!("unexpected end at {i}"),
    }
}

/// `[0-9]+ ('.' [0-9]+)?` at `i`: (value, end).
fn number(e: &str, i: usize) -> Option<(f64, usize)> {
    let b = e.as_bytes();
    let digits = |from: usize| {
        b[from.min(b.len())..]
            .iter()
            .take_while(|c| c.is_ascii_digit())
            .count()
    };
    let n = digits(i);
    if n == 0 {
        return None;
    }
    let mut j = i + n;
    if b.get(j) == Some(&b'.') {
        let m = digits(j + 1);
        if m == 0 {
            return None;
        }
        j += 1 + m;
    }
    Some((e[i..j].parse().ok()?, j))
}

fn unit(c: Option<&u8>) -> Option<Unit> {
    match c {
        Some(b's') => Some(Unit::S),
        Some(b'f') => Some(Unit::F),
        _ => None,
    }
}

/// `(('+'|'-') num unit)*` from `i` to the end, summed as [seconds, frames].
fn offsets(e: &str, mut i: usize) -> Result<[f64; 2], String> {
    let b = e.as_bytes();
    let mut off = [0.; 2];
    while i < b.len() {
        let sign = match b[i] {
            b'+' => 1.,
            b'-' => -1.,
            _ => return Err(unexpected(e, i)),
        };
        let (n, j) = number(e, i + 1).ok_or_else(|| unexpected(e, i + 1))?;
        let u =
            unit(b.get(j)).ok_or_else(|| format!("offset '{}' needs a unit s or f", &e[i..j]))?;
        off[u as usize] += sign * n;
        i = j + 1;
    }
    Ok(off)
}

/// A mark name from `i`: (name, nth, end). A `-<n>s|f` tail is an offset, never name text.
fn name_at(e: &str, i: usize) -> Result<(&str, u32, usize), String> {
    let b = e.as_bytes();
    let (mut j, mut seg) = (i, 0);
    while let Some(&c) = b.get(j) {
        if c.is_ascii_alphanumeric() || c == b'_' || (c == b'-' && offsets(e, j).is_err()) {
            seg += 1;
        } else if c == b':' && seg > 0 {
            seg = 0;
        } else {
            break;
        }
        j += 1;
    }
    if seg == 0 {
        return Err(unexpected(e, j));
    }
    if b.get(j) != Some(&b'#') {
        return Ok((&e[i..j], 1, j));
    }
    let n = b[j + 1..].iter().take_while(|c| c.is_ascii_digit()).count();
    match e[j + 1..j + 1 + n].parse::<u32>() {
        Ok(k) if k > 0 && b[j + 1] != b'0' => Ok((&e[i..j], k, j + 1 + n)),
        _ => Err(unexpected(e, j + 1)),
    }
}

/// One left-to-right pass of the w3b grammar: `base offset*`, no allocation.
fn parse(e: &str) -> Result<Expr<'_>, String> {
    let b = e.as_bytes();
    let lit = number(e, 0).and_then(|(n, j)| match (unit(b.get(j)), b.get(j + 1)) {
        (Some(u), None | Some(b'+' | b'-')) => Some((Base::Lit(n, u), j + 1)),
        _ => None,
    });
    let (base, i) = if let Some(x) = lit {
        x
    } else if let Some((_, j)) = number(e, 0)
        && matches!(b.get(j), None | Some(b'+' | b'-'))
    {
        return Err(format!("number '{}' needs a unit s or f", &e[..j]));
    } else if e.starts_with("after") && offsets(e, 5).is_ok() {
        (Base::After, 5)
    } else if e.starts_with("after:") {
        let (n, k, j) = name_at(e, 6)?;
        (Base::AfterName(n, k), j)
    } else {
        let (n, k, j) = name_at(e, 0)?;
        (Base::Name(n, k), j)
    };
    Ok(Expr {
        base,
        off: offsets(e, i)?,
    })
}

fn not_time(expr: &str, why: &str) -> String {
    format!(
        "'{expr}' is not a time: {why}; accepted: number, \"<n>s\", \"<n>f\", \"<mark>\", \"<mark>+<n>s\", \"after:<mark>-<n>f\""
    )
}

fn not_length(expr: &str) -> String {
    format!(
        "'{expr}' names a mark but this field is a length; accepted: number, \"<n>s\", \"<n>f\""
    )
}

/// Seconds of a length string: literals and offsets only.
fn length(e: &str, fps: f64, field: &str) -> R<f64> {
    match parse(e) {
        Ok(
            x @ Expr {
                base: Base::Lit(n, u),
                ..
            },
        ) => Ok(x.at(u.secs(n, fps), fps)),
        Ok(_) => fail(&format!("{field}: {}", not_length(e))),
        Err(why) => fail(&format!("{field}: {}", not_time(e, &why))),
    }
}

/// Syntax of a string at an `x-time` field (`kind` = the schema value). Err is the message
/// without the field: the caller writes `"{field}: {err}"`.
pub fn check_syntax(expr: &str, kind: &str) -> Result<(), String> {
    let k = parse_kind(kind).ok_or_else(|| format!("unknown x-time kind '{kind}'"))?;
    let x = parse(expr).map_err(|why| not_time(expr, &why))?;
    match (k, x.base) {
        (Kind::Len(_), Base::Lit(..)) => Ok(()),
        (Kind::Len(_), _) => Err(not_length(expr)),
        _ => Ok(()),
    }
}

/// Request mark names: one segment, not reserved, not a time literal.
fn check_name(n: &str, field: &str) -> R<()> {
    let seg = !n.is_empty()
        && n.bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-');
    let plain = matches!(parse(n), Ok(Expr { base: Base::Name(m, 1), off: [0., 0.] }) if m == n);
    if seg && plain && !matches!(n, "start" | "end" | "after") {
        Ok(())
    } else {
        fail(&format!(
            "{field}: '{n}' is not a mark name; accepted: letters, digits, _ and - in one segment, not start, end, after or a time like \"2s\""
        ))
    }
}

type MarkEntry = (Vec<(f64, TimeClock)>, Option<String>);

/// Named times: name -> occurrences on one clock, and who declared it (None: an engine mark,
/// which may occur several times). Actor labels share the namespace.
#[derive(Default)]
pub struct Marks {
    map: BTreeMap<String, MarkEntry>,
    labels: Vec<String>,
}

impl Marks {
    fn new(labels: Vec<String>) -> Self {
        Self {
            map: BTreeMap::new(),
            labels,
        }
    }
    /// `<index>:..` names an actor by index; the table keys actors by label.
    fn canon(&self, name: &str) -> String {
        match name.split_once(':') {
            Some((head, tail)) => match head.parse::<usize>() {
                Ok(i) if i < self.labels.len() => format!("{}:{tail}", self.labels[i]),
                _ => name.to_owned(),
            },
            None => name.to_owned(),
        }
    }
    /// `nth` is 1-based (`#n`); 1 = the first occurrence.
    pub fn get(&self, name: &str, nth: u32) -> Option<(f64, TimeClock)> {
        let at = &self.map.get(&self.canon(name))?.0;
        at.get((nth as usize).checked_sub(1)?).copied()
    }
    /// A script mark (the only caller outside this module is `acting::Script::resolve`).
    pub fn define(&mut self, name: String, t: f64, clock: TimeClock) -> R<()> {
        self.add(name, t, clock, Some("script".into()))
    }
    fn add(&mut self, name: String, t: f64, clock: TimeClock, from: Option<String>) -> R<()> {
        if let Some(f) = &from
            && self.labels.contains(&name)
        {
            return fail(&format!(
                "mark '{name}' is defined twice: actor label and {f}"
            ));
        }
        match self.map.get_mut(&name) {
            Some((at, None)) if from.is_none() => {
                at.push((t, clock));
                if at.len() > 1 && at[at.len() - 2].0 > t {
                    at.sort_by(|a, b| a.0.total_cmp(&b.0));
                }
                Ok(())
            }
            Some((_, old)) => {
                let who =
                    |f: &Option<String>| f.clone().unwrap_or_else(|| "an engine event".into());
                fail(&format!(
                    "mark '{name}' is defined twice: {} and {}",
                    who(old),
                    who(&from)
                ))
            }
            None => {
                self.map.insert(name, (vec![(t, clock)], from));
                Ok(())
            }
        }
    }
    fn names(&self) -> String {
        let all: Vec<&str> = self.map.keys().map(String::as_str).collect();
        if all.is_empty() {
            "none".into()
        } else {
            all.join(", ")
        }
    }
}

/// Seconds `x` on clock `from` to clock `to`.
fn conv(x: f64, from: TimeClock, to: TimeClock, clock: &Clock) -> R<f64> {
    use TimeClock::*;
    Ok(match (from, to) {
        (Output, Output) | (World, World) | (Actor, Actor) => x,
        (Output, World) => clock.world_at(x),
        (Output, Actor) => clock.at(x),
        (World, Actor) => clock.world_to_actor(x),
        (World, Output) => output_of(clock, x, false)?,
        (Actor, Output) => output_of(clock, x, true)?,
        (Actor, World) => clock.world_at(output_of(clock, x, true)?),
    })
}

/// Smallest output time `t >= 0` whose actor (`at`) or world (`world_at`) time reaches `x`.
pub fn output_of(clock: &Clock, x: f64, actor: bool) -> R<f64> {
    if !clock.has_speed_ramp() {
        if !actor {
            return Ok(x);
        }
        // Without a ramp actor time only stands still inside hitstops: add the stops before x.
        let mut held = 0.;
        for &(s, d) in clock.stops() {
            if s - held >= x {
                break;
            }
            held += d;
        }
        return Ok(x + held);
    }
    let g = |t: f64| {
        if actor {
            clock.at(t)
        } else {
            clock.world_at(t)
        }
    };
    let mut hi = x.max(1.);
    while g(hi) < x - 1e-12 {
        hi *= 2.;
        if hi > 1e7 {
            return fail(&format!(
                "{x:.3} s of {} time is never reached: time_scale_keys hold the clock at scale 0",
                if actor { "actor" } else { "world" }
            ));
        }
    }
    let mut lo = 0.;
    for _ in 0..60 {
        let mid = 0.5 * (lo + hi);
        if g(mid) >= x - 1e-12 {
            hi = mid
        } else {
            lo = mid
        }
    }
    Ok(hi)
}

/// For script use: an instant in actor seconds. A number is output seconds from frame 0;
/// `Ok(None)` = a name is not defined yet.
pub fn try_time(
    v: &J,
    marks: &Marks,
    prev_end: Option<f64>,
    fps: f64,
    clock: &Clock,
    field: &str,
) -> R<Option<f64>> {
    let e = match v {
        J::Num(t) => return Ok(Some(clock.at(*t))),
        J::Str(e) => e,
        v => {
            return fail(&format!(
                "{field}: got {}, accepted: number or time string",
                v.got()
            ));
        }
    };
    let x = parse(e).map_err(|why| format!("{field}: {}", not_time(e, &why)))?;
    let (t, c) = match x.base {
        Base::Lit(n, u) => (u.secs(n, fps), TimeClock::Output),
        Base::After => (
            prev_end.ok_or_else(|| format!("{field}: 'after' needs a previous item"))?,
            TimeClock::Actor,
        ),
        Base::AfterName(n, k) => match marks
            .get(&format!("{n}:end"), k)
            .or_else(|| marks.get(n, k))
        {
            Some(v) => v,
            None => return Ok(None),
        },
        Base::Name(n, k) => match marks.get(n, k) {
            Some(v) => v,
            None => return Ok(None),
        },
    };
    let t = conv(t, c, TimeClock::Actor, clock).map_err(|err| format!("{field}: {err}"))?;
    let t = x.at(t, fps);
    if t < -1e-9 {
        return fail(&format!(
            "{field}: '{e}' resolves to {t:.3} s, before frame 0"
        ));
    }
    Ok(Some(t))
}

/// A marks table (`result.marks`, or edit's `{cols:["name","s"]}`) -> (name, video_s | s);
/// pending rows (null time) are skipped.
pub fn table_rows(v: &J, field: &str) -> R<Vec<(String, f64)>> {
    let cols = v["cols"].list().unwrap_or(&[]);
    let col = |c: &str| cols.iter().position(|x| x.s().ok() == Some(c));
    let (Some(n), Some(t)) = (col("name"), col("video_s").or(col("s"))) else {
        return fail(&format!(
            "{field}: expected a marks table {{\"cols\":[\"name\",..,\"video_s\"],\"rows\":[..]}}, got {}",
            v.got()
        ));
    };
    let mut out = vec![];
    for r in v["rows"].list()? {
        let r = r.items()?;
        if let (Some(Ok(name)), Some(Ok(s))) = (r.get(n).map(J::s), r.get(t).map(J::f)) {
            out.push((name.to_owned(), s));
        }
    }
    Ok(out)
}

fn event_name(name: &str) -> bool {
    let code = name.split(':').next().unwrap_or_default();
    code.contains('_')
        && code
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
}

pub(crate) fn time_name(expr: &str) -> Option<&str> {
    if let Base::Name(..) = parse(expr).ok()?.base {
        // The sync report's reference time must keep #n when stripping a layer offset.
        Some(&expr[..name_at(expr, 0).ok()?.2])
    } else {
        None
    }
}

fn graphics_slots(v: &J, path: &mut Vec<Seg>, timed: bool, found: &mut Found) {
    match v {
        J::Str(expr) if timed => found.slots.push(Slot::field(
            path.clone(),
            false,
            expr,
            Kind::At(TimeClock::Output, Unit::S),
        )),
        J::Obj(map) => {
            for (k, value) in map {
                if k == "with" {
                    continue;
                }
                path.push(Seg::K(k.clone()));
                graphics_slots(
                    value,
                    path,
                    matches!(k.as_str(), "t0" | "t1" | "t" | "_base"),
                    found,
                );
                path.pop();
            }
        }
        J::Arr(list) => {
            for (i, value) in list.iter().enumerate() {
                path.push(Seg::I(i));
                graphics_slots(value, path, timed, found);
                path.pop();
            }
        }
        _ => {}
    }
}

/// Resolve request marks after trims and transitions have placed the clip marks.
/// Keep repeated clip names in edit order, even across overlapping clips.
pub(crate) fn edit_marks(
    declarations: &J,
    rows: &mut Vec<(String, f64)>,
    fps: f64,
    total: f64,
) -> R<()> {
    let mut cx = Ctx::new(&J::Null, Mode::Full, "edit", Found::default(), &|_| {
        fail("edit marks cannot load a model")
    })?;
    cx.fps = fps;
    for (name, t) in rows.iter() {
        let (times, _) = cx.marks.map.entry(name.clone()).or_default();
        times.push((*t, TimeClock::Output));
    }
    for (name, t) in [("start", 0.), ("end", total)] {
        cx.marks
            .map
            .entry(name.into())
            .or_insert((vec![(t, TimeClock::Output)], None));
    }
    for (name, value) in declarations.obj()? {
        check_name(name, &format!("marks.{name}"))?;
        cx.request_mark(name, value)?;
    }
    cx.run(false)?;
    if !cx.slots.is_empty() {
        cx.diagnose(Node::Slot(0))?;
    }
    for (name, (times, from)) in cx.marks.map {
        if from.is_some() {
            rows.push((name, times[0].0));
        }
    }
    Ok(())
}

/// An `s:edit` time: number = edit seconds, literals, `<mark>[#n][+-<n>s|f]` over `marks`.
pub fn edit_time(v: &J, marks: &[(String, f64)], fps: f64, total: f64, field: &str) -> R<f64> {
    let Ok(e) = v.s() else {
        return v.f().map_err(|err| format!("{field}: {err}").into());
    };
    let x = parse(e).map_err(|why| format!("{field}: {}", not_time(e, &why)))?;
    let base = match x.base {
        Base::Lit(n, u) => u.secs(n, fps),
        Base::Name(n, k) | Base::AfterName(n, k) => {
            let lookup = |name: &str| marks.iter().filter(|m| m.0 == name).nth(k as usize - 1);
            let span = if matches!(x.base, Base::AfterName(..)) {
                lookup(&format!("{n}:end"))
            } else {
                None
            };
            // As in edit_marks, explicit clip rows take precedence over the edit boundaries.
            let boundary = match (n, k) {
                ("start", 1) => Some(0.),
                ("end", 1) => Some(total),
                _ => None,
            };
            let Some(t) = span.or_else(|| lookup(n)).map(|m| m.1).or(boundary) else {
                let names: Vec<&str> = marks.iter().map(|m| m.0.as_str()).collect();
                return fail(&format!(
                    "{field}: '{n}' is in no clip window; marks: {}",
                    if names.is_empty() {
                        "none".into()
                    } else {
                        names.join(", ")
                    }
                ));
            };
            t
        }
        Base::After => {
            return fail(&format!(
                "{field}: '{e}' uses after; edit times take a number, \"<n>s\", \"<n>f\" or \"<mark>[+-<n>s|f]\""
            ));
        }
    };
    let t = x.at(base, fps);
    if t < -1e-9 {
        return fail(&format!("{field}: '{e}' resolves to {t:.3} s, before 0"));
    }
    Ok(t)
}

pub fn fixed_point(v: &J, field: &str) -> R<V> {
    Ok(v.numbers::<3>()
        .map_err(|e| format!("{field}: {e}"))?
        .into())
}

/// After `resolve`: `[x,y,z]` or the canonical bind object.
pub fn parse_pos(v: &J, field: &str) -> R<Pos> {
    let J::Obj(_) = v else {
        return Ok(Pos::At(fixed_point(v, field)?));
    };
    let bone = match &v["bone"] {
        J::Null => None,
        b => Some(
            b.s()
                .ok()
                .and_then(crate::model::Model::parse_bone_index)
                .ok_or_else(|| format!("{field}.bone: expected \"#<node>\", got {}", b.got()))?,
        ),
    };
    let offset = match &v["offset"] {
        J::Null => V::default(),
        o => fixed_point(o, &format!("{field}.offset"))?,
    };
    Ok(Pos::Bound(Bind {
        actor: v["actor"].u().map_err(|e| format!("{field}.actor: {e}"))?,
        bone,
        offset,
        space: Space::parse(&v["space"], Space::World, &format!("{field}.space"))?,
    }))
}

/// The point `offset` from `bone` of a posed actor (`world`, `place` from `Timeline::at`), in
/// `space` axes; `cam` = the view's [right, up, back] (world axes when absent).
pub fn place_point(
    world: &World,
    place: M,
    bone: Option<usize>,
    offset: V,
    space: Space,
    cam: Option<[V; 3]>,
) -> V {
    let anchor = |o: V| place.pt(bone.map_or(o, |b| world[b].pt(o)));
    match space {
        Space::Bone => anchor(offset),
        Space::World => anchor(V::default()) + offset,
        Space::Actor => anchor(V::default()) + place.dir(offset).unit() * offset.len(),
        Space::Camera => {
            let [r, u, b] = cam.unwrap_or([V(1., 0., 0.), V::Y, V(0., 0., 1.)]);
            anchor(V::default()) + r * offset.0 + u * offset.1 + b * offset.2
        }
    }
}

pub fn point(b: &Bind, world: &World, place: M, cam: Option<[V; 3]>) -> V {
    place_point(world, place, b.bone, b.offset, b.space, cam)
}

/// Clip events an actor's timeline plays: (event name, actor seconds), ascending. From each
/// animation's `extras.formframe_events`: `x_frame: n` -> `x`, `x_frames: [..]` -> `x:0`, `x:1`, ..
fn clip_marks(m: &Model, tl: &Timeline) -> Vec<(String, f64)> {
    let mut out = vec![];
    for (i, a) in m.doc["animations"].list().unwrap_or(&[]).iter().enumerate() {
        let ev = &a["extras"]["formframe_events"];
        let Ok(keys) = ev.obj() else { continue };
        // clip-edit writes `fps`; events without it count frames at the default 30
        let rate = ev["fps"].f().unwrap_or(30.);
        let names = [a["name"].s().ok().map(str::to_owned), Some(format!("#{i}"))];
        for (k, v) in keys {
            let locals: Vec<(String, f64)> = if let Some(x) = k.strip_suffix("_frames") {
                let frames = v.list().unwrap_or(&[]);
                frames
                    .iter()
                    .enumerate()
                    .filter_map(|(n, f)| Some((format!("{x}:{n}"), f.f().ok()? / rate)))
                    .collect()
            } else if let Some(x) = k.strip_suffix("_frame")
                && let Ok(f) = v.f()
            {
                vec![(x.to_owned(), f / rate)]
            } else {
                continue;
            };
            for (name, local) in locals {
                let mut ts: Vec<f64> = names
                    .iter()
                    .flatten()
                    .flat_map(|clip| tl.clip_event_times(clip, local))
                    .collect();
                ts.sort_by(f64::total_cmp);
                ts.dedup();
                out.extend(ts.into_iter().map(|t| (name.clone(), t)));
            }
        }
    }
    out.sort_by(|a, b| a.1.total_cmp(&b.1));
    out
}

/// Frame of `t` seconds at `fps`: a whole frame that went through seconds comes back whole
/// (31 / 30 * 30 is not 31 in f64), so a named time and its numeric twin give the same number.
fn frame_of(t: f64, fps: f64) -> f64 {
    let f = t * fps;
    let r = f.round();
    if (f - r).abs() <= 1e-9 * r.abs().max(1.) {
        r
    } else {
        f
    }
}

/// `{fps, window, cols:[name,frame,video_s], rows}`: frame = output frame of the whole shot (2
/// decimals), video_s = seconds after `window[0]` (3 decimals); None when there are no rows.
fn marks_table(
    fps: f64,
    window: [Option<f64>; 2],
    mut rows: Vec<(String, Option<f64>)>,
) -> Option<J> {
    if rows.is_empty() {
        return None;
    }
    let key = |f: &Option<f64>| f.unwrap_or(f64::INFINITY);
    rows.sort_by(|a, b| key(&a.1).total_cmp(&key(&b.1)).then_with(|| a.0.cmp(&b.0)));
    rows.dedup();
    let round = |x: f64, k: f64| J::Num((x * k).round() / k);
    let start = window[0].unwrap_or(0.);
    Some(obj([
        ("fps", J::Num(fps)),
        ("window", arr(window.map(|w| w.map_or(J::Null, J::Num)))),
        ("cols", arr(["name", "frame", "video_s"].map(st))),
        (
            "rows",
            arr(rows.into_iter().map(|(n, f)| {
                arr([
                    st(&n),
                    f.map_or(J::Null, |f| round(f, 100.)),
                    f.map_or(J::Null, |f| round((f - start) / fps, 1000.)),
                ])
            })),
        ),
    ]))
}

/// Default `result.marks` of a shot whose job had no expressions: clip events inside `window`.
pub fn event_rows(
    labels: &[String],
    actors: &[(&Model, &Timeline)],
    clock: &Clock,
    fps: f64,
    window: [usize; 2],
) -> Option<J> {
    let w = window.map(|f| f as f64);
    let mut rows = vec![];
    for (label, (m, tl)) in labels.iter().zip(actors) {
        for (ev, t) in clip_marks(m, tl) {
            if let Ok(s) = output_of(clock, t, true)
                && frame_of(s, fps) >= w[0] - 1e-6
                && frame_of(s, fps) <= w[1] + 1e-6
            {
                rows.push((format!("{label}:{ev}"), Some(frame_of(s, fps))));
            }
        }
    }
    marks_table(fps, [Some(w[0]), Some(w[1])], rows)
}

#[derive(Clone, PartialEq, Debug)]
enum Seg {
    K(String),
    I(usize),
}

/// `a.1.b`, the `adjusted` field form.
fn dotted(p: &[Seg]) -> String {
    let parts: Vec<String> = p
        .iter()
        .map(|s| match s {
            Seg::K(k) => k.clone(),
            Seg::I(i) => i.to_string(),
        })
        .collect();
    parts.join(".")
}

/// `a[1].b`, the error form.
fn label(p: &[Seg]) -> String {
    let mut out = String::new();
    for s in p {
        match s {
            Seg::K(k) if out.is_empty() => out.push_str(k),
            Seg::K(k) => {
                out.push('.');
                out.push_str(k)
            }
            Seg::I(i) => out.push_str(&format!("[{i}]")),
        }
    }
    out
}

fn get<'j>(j: &'j J, p: &[Seg]) -> &'j J {
    p.iter().fold(j, |j, s| match s {
        Seg::K(k) => &j[k.as_str()],
        Seg::I(i) => j.list().ok().and_then(|a| a.get(*i)).unwrap_or(&J::Null),
    })
}

/// The value at `p`, object keys created on the way (paths come from walking this job).
fn at_mut<'j>(j: &'j mut J, p: &[Seg]) -> &'j mut J {
    match p.split_first() {
        None => j,
        Some((Seg::K(k), rest)) => at_mut(&mut j[k.as_str()], rest),
        Some((Seg::I(i), rest)) => match j {
            J::Arr(a) => at_mut(&mut a[*i], rest),
            _ => panic!("expected JSON array"),
        },
    }
}

fn deref(mut s: &'static SchemaSpec) -> &'static SchemaSpec {
    while let Some(r) = s.ref_name {
        let key = r.rsplit('/').next().unwrap_or(r);
        let next = if let Some(op) = key.strip_prefix("op_") {
            crate::spec::find_op(op).map(|o| &o.schema)
        } else {
            crate::spec::find_facet(key)
        };
        match next {
            Some(target) => s = target,
            None => return &SchemaSpec::EMPTY,
        }
    }
    s
}

/// `x-time` annotation of a schema node: on the node itself or on the `$defs` entry it refers to.
fn note_x_time(s: &'static SchemaSpec) -> Option<&'static str> {
    s.x_time.or_else(|| deref(s).x_time)
}

/// `x-pos` annotation of a schema node: on the node itself or on the `$defs` entry it refers to.
fn note_x_pos(s: &'static SchemaSpec) -> bool {
    s.x_pos || deref(s).x_pos
}

/// `x-span` annotation of a schema node: on the node itself or on the `$defs` entry it refers to.
fn note_x_span(s: &'static SchemaSpec) -> &'static [&'static str] {
    if !s.x_span.is_empty() {
        s.x_span
    } else {
        deref(s).x_span
    }
}

fn branches(s: &'static SchemaSpec) -> impl Iterator<Item = &'static SchemaSpec> {
    s.all_of.iter().chain(s.one_of).chain(s.any_of)
}

/// Schema of property `k`, through `$ref` and `allOf`/`oneOf`/`anyOf` branches.
fn prop(s: &'static SchemaSpec, k: &str) -> Option<&'static SchemaSpec> {
    let s = deref(s);
    if let Some(p) = s.property(k) {
        return Some(p);
    }
    if let Some(p) = branches(s).find_map(|b| prop(b, k)) {
        return Some(p);
    }
    match s.additional_properties {
        AddlProps::Schema(extra) => Some(extra),
        _ => None,
    }
}

fn items(s: &'static SchemaSpec) -> Option<&'static SchemaSpec> {
    let s = deref(s);
    match s.items {
        Some(i) => Some(i),
        None => branches(s).find_map(items),
    }
}

/// Where an `x-span` list item starts and ends.
enum End {
    Start,
    Field(String, Unit),
    Plus(String, Unit),
}

struct List {
    path: Vec<Seg>,
    start: String,
    end: End,
    clock: TimeClock,
    unit: Unit,
}

#[derive(Clone, PartialEq, Debug)]
enum Need {
    Name(String),
    Clock,
    Prev,
    Timeline(usize),
    World,
}

enum To {
    Field(Vec<Seg>, bool),
    Mark(String, Option<f64>),
}

struct Slot {
    to: To,
    expr: String,
    kind: Kind,
    /// (list, item) of the `x-span` list item holding the field.
    item: Option<(usize, usize)>,
    /// Span fill `t1 = X:end`: dropped when `X` turns out to be no span.
    fill: Option<String>,
    need: Option<Need>,
}

/// Fields every actor timeline reads; a time there must resolve before the timeline exists.
const TIMELINE_KEYS: [&str; 5] = [
    "beats",
    "motion_6dof",
    "flight_6dof",
    "additive_layers",
    "locomotion",
];
/// Fields resolved before the script runs: naming a script mark there can never resolve.
const EARLY_KEYS: [&str; 9] = [
    "beats",
    "motion_6dof",
    "flight_6dof",
    "additive_layers",
    "locomotion",
    "ik_targets",
    "hitstops",
    "time_scale_keys",
    "proximity_triggers",
];

impl Slot {
    fn field(path: Vec<Seg>, int: bool, expr: &str, kind: Kind) -> Self {
        Self {
            to: To::Field(path, int),
            expr: expr.to_owned(),
            kind,
            item: None,
            fill: None,
            need: None,
        }
    }
    fn path(&self) -> Option<&[Seg]> {
        match &self.to {
            To::Field(p, _) => Some(p),
            To::Mark(..) => None,
        }
    }
    fn label(&self) -> String {
        match &self.to {
            To::Field(p, _) => label(p),
            To::Mark(n, _) => format!("marks.{n}"),
        }
    }
    fn under(&self, k: &str) -> bool {
        matches!(self.path().and_then(|p| p.first()), Some(Seg::K(x)) if x == k)
    }
    fn has(&self, k: &str) -> bool {
        self.path()
            .is_some_and(|p| p.iter().any(|s| matches!(s, Seg::K(x) if x == k)))
    }
    fn is_at(&self, list: &str, key: &str) -> bool {
        matches!(self.path(), Some([Seg::K(a), Seg::I(_), Seg::K(b)]) if a == list && b == key)
    }
    fn window(&self) -> bool {
        matches!(self.path(), Some([Seg::K(k)]) if matches!(k.as_str(), "start_frame" | "end_frame" | "frame"))
    }
    fn blocks(&self, prefix: &[Seg]) -> bool {
        self.path().is_some_and(|p| {
            p.starts_with(prefix)
                && matches!(p.get(prefix.len()), Some(Seg::K(k)) if TIMELINE_KEYS.contains(&&**k))
        })
    }
    /// Inside request mark `name` (a `{trigger}` mark's own times).
    fn in_mark(&self, name: &str) -> bool {
        matches!(self.path(), Some([Seg::K(m), Seg::K(x), ..]) if m == "marks" && x == name)
    }
    fn defines(&self, name: &str) -> bool {
        matches!(&self.to, To::Mark(n, _) if n == name || name.strip_suffix(":end") == Some(n.as_str()))
    }
}

#[derive(Default)]
struct Found {
    slots: Vec<Slot>,
    lists: Vec<List>,
    pos: Vec<Vec<Seg>>,
}

fn span(path: &[Seg], it: &'static SchemaSpec) -> Option<List> {
    let sp = note_x_span(it);
    if sp.is_empty() {
        return None;
    }
    let start = *sp.first()?;
    let kind_of = |k: &str| parse_kind(note_x_time(prop(it, k)?)?);
    let Some(Kind::At(clock, unit)) = kind_of(start) else {
        return None;
    };
    let unit_of = |k: &str| match kind_of(k) {
        Some(Kind::At(_, u) | Kind::Len(u)) => Some(u),
        _ => None,
    };
    let end = match sp.get(1).copied() {
        None => End::Start,
        Some(k) => match k.strip_prefix('+') {
            Some(k) => End::Plus(k.to_owned(), unit_of(k)?),
            None => End::Field(k.to_owned(), unit_of(k)?),
        },
    };
    Some(List {
        path: path.to_vec(),
        start: start.to_owned(),
        end,
        clock,
        unit,
    })
}

/// Collects, guided by the request's own keys: strings at `x-time` fields, objects at `x-pos`
/// fields, `x-span` lists, span fills.
fn walk(v: &J, s: &'static SchemaSpec, path: &mut Vec<Seg>, f: &mut Found) {
    if let Some(k) = note_x_time(s) {
        if let (J::Str(e), Some(kind)) = (v, parse_kind(k))
            && kind != Kind::Edit
        {
            let int = deref(s).ty == TypeSpec::One("integer");
            f.slots.push(Slot::field(path.clone(), int, e, kind));
        }
        return;
    }
    if note_x_pos(s) {
        if let J::Obj(_) = v {
            f.pos.push(path.clone());
        }
        return;
    }
    let s = deref(s);
    match v {
        J::Arr(a) => {
            let Some(it) = items(s) else { return };
            if let Some(l) = span(path, it) {
                if let End::Field(k, _) = &l.end
                    && let Some(p) = prop(it, k)
                    && let Some(kind) = note_x_time(p).and_then(parse_kind)
                {
                    let int = deref(p).ty == TypeSpec::One("integer");
                    for (i, x) in a.iter().enumerate() {
                        let Ok(e) = x[l.start.as_str()].s() else {
                            continue;
                        };
                        if x[k.as_str()] == J::Null
                            && let Ok(Expr {
                                base: Base::Name(n, 1),
                                off,
                            }) = parse(e)
                            && off == [0., 0.]
                        {
                            let mut at = path.clone();
                            at.extend([Seg::I(i), Seg::K(k.clone())]);
                            let mut slot = Slot::field(at, int, &format!("{n}:end"), kind);
                            slot.fill = Some(n.to_owned());
                            f.slots.push(slot);
                        }
                    }
                }
                f.lists.push(l);
            }
            for (i, x) in a.iter().enumerate() {
                path.push(Seg::I(i));
                walk(x, it, path, f);
                path.pop();
            }
        }
        J::Obj(o) => {
            for (k, x) in o {
                if let Some(p) = prop(s, k) {
                    path.push(Seg::K(k.clone()));
                    walk(x, p, path, f);
                    path.pop();
                }
            }
        }
        _ => {}
    }
}

/// What a live bind becomes at its field.
enum Target {
    Generic,
    Light,
    Attach,
    LookAt,
    FrozenOnly(&'static str),
}

fn target(path: &[Seg]) -> Target {
    let key = |k: usize| match path.len().checked_sub(k).and_then(|i| path.get(i)) {
        Some(Seg::K(s)) => s.as_str(),
        _ => "",
    };
    match (key(3), key(2), key(1)) {
        ("point_lights" | "spot_lights", _, "pos") => Target::Light,
        ("spot_lights", _, "target") => Target::FrozenOnly("spot light targets do not move"),
        ("vfx_particles" | "impact_frames", _, "pos") => Target::Attach,
        ("proximity_triggers", _, "pos") => Target::FrozenOnly("zones do not move"),
        (_, "look_at", "target") => Target::LookAt,
        _ => Target::Generic,
    }
}

/// A resolved instant: seconds on `clock`, and the mark it named.
struct Val {
    t: f64,
    clock: TimeClock,
    name: Option<String>,
}

#[derive(Clone, PartialEq)]
enum Node {
    Slot(usize),
    Pos(usize),
    Clock,
    Timeline(usize),
    World,
    Proximity,
    Script,
}

enum Stop {
    Unknown(String),
    Never(String, String),
    Missing(usize),
    Pending,
}

enum Step {
    Next(Node),
    Stop(Stop),
}

struct Actor {
    /// Path of the actor spec: `[]` for the shot's own model, else `actors[k]`.
    prefix: Vec<Seg>,
    model: Option<Arc<Model>>,
    /// Staging's placement (`offset`, `rot_deg`), when the actor has `stage`.
    staged: Option<J>,
    tl: Option<Timeline>,
}

struct Ctx<'a> {
    job: J,
    full: bool,
    /// Ops with actors and a shot window (`shot`, `framing-qa`): engine marks exist.
    engine: bool,
    op: String,
    fps: f64,
    slots: Vec<Slot>,
    lists: Vec<List>,
    listed: BTreeSet<(usize, usize)>,
    pos: Vec<(Vec<Seg>, Option<Need>)>,
    /// Request marks `{trigger, n}`: (name, n); the trigger stays in the job, where its own
    /// times resolve.
    sensors: Vec<(String, usize)>,
    marks: Marks,
    used: BTreeSet<String>,
    /// Request marks built from literals only (`time_scale_keys` may name them).
    lit: BTreeSet<String>,
    /// Clip-event names (default rows inside the window).
    events: BTreeSet<String>,
    clock: Option<Clock>,
    actors: Vec<Actor>,
    end: Option<usize>,
    /// IK goals installed: sensors and frozen binds may sample poses.
    world: bool,
    proximity: bool,
    script_ran: bool,
    state: Option<J>,
    load: &'a dyn Fn(&Path) -> R<Arc<Model>>,
}

type ResolvedJob = (J, Option<J>, Option<J>);

/// Rewrites every time expression, request/list/script mark and bind of `j` into today's plain
/// forms. None = nothing to do (the job runs unchanged). Some((job, plan copy, marks table)):
/// `job` to run; the copy (Plan only) has pending instants and lengths 0 and pending binds
/// `[0,0,0]` for validators; the table is `result.marks` / `plan.marks`.
pub fn resolve(j: &J, mode: Mode, load: &dyn Fn(&Path) -> R<Arc<Model>>) -> R<Option<ResolvedJob>> {
    let op = j["op"].s()?;
    // batch merges its marks into each step; edit and sound resolve names against marks tables
    if matches!(op, "batch" | "edit" | "sound") {
        return Ok(None);
    }
    let prepared = if matches!(mode, Mode::Full) {
        crate::ui::mograph::prepare(j)?
    } else {
        None
    };
    let j = prepared.as_ref().unwrap_or(j);
    let Some(op_spec) = crate::spec::find_op(op) else {
        return fail(&format!(
            "unknown operation '{op}'; run: formframe tool index"
        ));
    };
    let mut found = Found::default();
    walk(j, &op_spec.schema, &mut vec![], &mut found);
    if prepared.is_some() {
        for key in ["layers", "camera", "report_at"] {
            graphics_slots(
                &j["ui"][key],
                &mut vec![Seg::K("ui".into()), Seg::K(key.into())],
                key == "report_at",
                &mut found,
            );
        }
    }
    let script = j["script"].list().unwrap_or(&[]);
    let full = matches!(mode, Mode::Full);
    if !full {
        // a plan loads no models, so its throws fly nowhere: say so instead of looking clean
        for (k, _) in script
            .iter()
            .enumerate()
            .filter(|(_, s)| s["do"] == st("throw"))
        {
            crate::system::input_warning(format!(
                "script.{k}: a batch dry run loads no models, so this throw's flight (miss_m, \
                 target_not_reached) is not solved; dry-run the shot alone to measure it"
            ));
        }
    }
    // a leaf dry run plans the script as the run does (it refuses what the run refuses and reports
    // the throw flights it solves), named marks or not
    let script_named = (full && j["dry_run"] == J::Bool(true) && !script.is_empty())
        || script
            .iter()
            .any(|s| s["at"].s().is_ok() || s["on"].s().is_ok());
    let list_marks = found.lists.iter().any(|l| {
        get(j, &l.path)
            .list()
            .unwrap_or(&[])
            .iter()
            .any(|x| x["mark"] != J::Null)
    });
    if found.slots.is_empty()
        && found.pos.is_empty()
        && !list_marks
        && !script_named
        && j["marks"] == J::Null
        && prepared.is_none()
    {
        return Ok(None);
    }
    let mut cx = Ctx::new(j, mode, op, found, load)?;
    cx.run(script_named)?;
    cx.finish(script_named)
}

impl<'a> Ctx<'a> {
    fn new(
        j: &J,
        mode: Mode,
        op: &str,
        found: Found,
        load: &'a dyn Fn(&Path) -> R<Arc<Model>>,
    ) -> R<Self> {
        let full = matches!(mode, Mode::Full);
        let engine = matches!(op, "shot" | "framing-qa");
        if let (false, Some(p)) = (engine, found.pos.first()) {
            return fail(&format!(
                "{}: binds need a shot's actors; {op} takes [x,y,z]",
                label(p)
            ));
        }
        let mut prefixes: Vec<Vec<Seg>> = vec![];
        if engine && (j["model"] != J::Null || j["mesh_sequence"] != J::Null) {
            prefixes.push(vec![]);
        }
        if engine {
            let n = j["actors"].list()?.len();
            prefixes.extend((0..n).map(|k| vec![Seg::K("actors".into()), Seg::I(k)]));
        }
        let labels: Vec<String> = prefixes
            .iter()
            .enumerate()
            .map(|(i, p)| {
                get(j, p)["label"]
                    .s()
                    .map_or_else(|_| i.to_string(), str::to_owned)
            })
            .collect();
        let mut actors = vec![];
        for prefix in prefixes {
            let spec = get(j, &prefix);
            // shortcut: mesh_sequence actors load no model here (no engine marks, `end` ignores
            // their length); load one when a mark names them
            let model = match (full, spec["model"].s()) {
                (true, Ok(p)) => Some(load(Path::new(p))?),
                _ => None,
            };
            actors.push(Actor {
                prefix,
                model,
                staged: None,
                tl: None,
            });
        }
        let specs: Vec<&J> = actors.iter().map(|a| get(j, &a.prefix)).collect();
        let staging = j["script"] != J::Null || specs.iter().any(|s| s["stage"] != J::Null);
        if full
            && staging
            && let Some(models) = actors
                .iter()
                .map(|a| a.model.clone())
                .collect::<Option<Vec<_>>>()
        {
            let (patched, _) = crate::staging::resolve(&specs, &labels, &models)?;
            for (a, p) in actors.iter_mut().zip(patched) {
                a.staged = p;
            }
        }
        let needs_state = specs.iter().any(|s| s["inherit_state"] == J::Bool(true))
            || j["proximity_triggers"] != J::Null;
        let state = if full && engine && needs_state {
            crate::shot_world::inherit_job(j)?.map(|(_, s)| s)
        } else {
            None
        };
        let fps = crate::tracks::rate(&j["fps"], 30.)?;
        let mut cx = Self {
            job: j.clone(),
            full,
            engine,
            op: op.to_owned(),
            fps,
            slots: found.slots,
            lists: found.lists,
            listed: BTreeSet::new(),
            pos: found.pos.into_iter().map(|p| (p, None)).collect(),
            sensors: vec![],
            marks: Marks::new(labels),
            used: BTreeSet::new(),
            lit: BTreeSet::new(),
            events: BTreeSet::new(),
            clock: None,
            actors,
            end: None,
            world: false,
            proximity: false,
            script_ran: false,
            state,
            load,
        };
        for s in &mut cx.slots {
            if let Some(p) = s.path() {
                s.item = cx.lists.iter().enumerate().find_map(|(li, l)| {
                    match p.strip_prefix(l.path.as_slice()) {
                        Some([Seg::I(i), Seg::K(_)]) => Some((li, *i)),
                        _ => None,
                    }
                });
            }
        }
        if let Ok(m) = j["marks"].obj() {
            for (name, v) in m {
                check_name(name, &format!("marks.{name}"))?;
                cx.request_mark(name, v)?;
            }
        }
        if let Ok(m) = j["ui"]["_marks"].obj() {
            for (name, v) in m {
                cx.request_mark(name, v)?;
            }
        }
        Ok(cx)
    }

    fn request_mark(&mut self, name: &str, v: &J) -> R<()> {
        let field = format!("marks.{name}");
        let at = if v["trigger"] != J::Null {
            if !self.engine {
                return fail(&format!(
                    "{field}: trigger marks need a shot; {} takes numbers, time strings and {{at, dur}}",
                    self.op
                ));
            }
            self.sensors.push((name.to_owned(), v["n"].opt_u(1)?));
            return Ok(());
        } else if let J::Obj(_) = v {
            &v["at"]
        } else {
            v
        };
        let dur = match &v["dur"] {
            J::Null => None,
            J::Num(d) => Some(*d),
            d => Some(length(d.s()?, self.fps, &format!("{field}.dur"))?),
        };
        match at {
            J::Num(t) => {
                self.def(name, *t, TimeClock::Output, dur, &field)?;
                self.lit.insert(name.to_owned());
            }
            J::Str(e) => self.slots.push(Slot {
                to: To::Mark(name.to_owned(), dur),
                expr: e.clone(),
                kind: Kind::Native,
                item: None,
                fill: None,
                need: None,
            }),
            v => {
                return fail(&format!(
                    "{field}: got {}, accepted: number, time string, {{at, dur}}, {{trigger, n}}",
                    v.got()
                ));
            }
        }
        Ok(())
    }

    fn def(&mut self, name: &str, t: f64, clock: TimeClock, dur: Option<f64>, from: &str) -> R<()> {
        self.marks
            .add(name.to_owned(), t, clock, Some(from.to_owned()))?;
        if let Some(d) = dur {
            self.marks
                .add(format!("{name}:end"), t + d, clock, Some(from.to_owned()))?;
        }
        Ok(())
    }

    fn spec(&self, a: usize) -> &J {
        get(&self.job, &self.actors[a].prefix)
    }

    /// The spec a timeline reads: today's (resolved) fields with staging's placement.
    fn placed(&self, a: usize) -> Cow<'_, J> {
        let spec = self.spec(a);
        match &self.actors[a].staged {
            None => Cow::Borrowed(spec),
            Some(p) => {
                let mut s = spec.clone();
                for k in ["offset", "rot_deg"] {
                    s[k] = p[k].clone();
                }
                Cow::Owned(s)
            }
        }
    }

    fn run(&mut self, script_named: bool) -> R<()> {
        let mut physics_checked = false;
        loop {
            let mut progress = self.step_slots()?;
            if self.job["ui"]["layers"] != J::Null && self.full
                && self.slots.iter().any(|s| matches!(&s.need, Some(Need::Name(n)) if n.starts_with("layer:") && n.contains(":edge")))
            {
                for (name,t) in crate::ui::mograph::edges(&self.job["ui"]["layers"], 0.)? {
                    if self.marks.get(&name, 1).is_none() {
                        self.marks.define(name, t, TimeClock::Output)?;
                        progress = true;
                    }
                }
            }
            progress |= self.step_lists()?;
            if self.clock.is_none()
                && !self
                    .slots
                    .iter()
                    .any(|s| s.under("hitstops") || s.under("time_scale_keys"))
            {
                self.clock = Some(Clock::from_job(&self.job)?);
                progress = true;
            }
            if self.engine {
                progress |= self.step_window()?;
            }
            if self.full && self.engine {
                progress |= self.step_actors()?;
                progress |= self.step_sensors()?;
                progress |= self.step_proximity()?;
                progress |= self.step_pos()?;
            }
            if progress {
                continue;
            }
            if self.engine && self.full && !physics_checked {
                physics_checked = true;
                if self.physics_marks()? {
                    continue;
                }
            }
            let wants_script = script_named
                || self
                    .slots
                    .iter()
                    .any(|s| matches!(&s.need, Some(Need::Name(n)) if self.script_name(n)));
            if self.full
                && self.engine
                && self.job["script"] != J::Null
                && !self.script_ran
                && wants_script
                && self.clock.is_some()
            {
                self.run_script()?;
                continue;
            }
            return Ok(());
        }
    }

    // Resolve only unclaimed event names, after ordinary marks, triggers and timelines settle.
    fn physics_marks(&mut self) -> R<bool> {
        let Some(reg) = crate::ext::current() else {
            return Ok(false);
        };
        let mut wanted = BTreeSet::new();
        let mut request = |name: &str| {
            if event_name(name)
                && !wanted.contains(name)
                && self.marks.get(name, 1).is_none()
                && matches!(self.provider(name), Step::Stop(Stop::Unknown(_)))
            {
                wanted.insert(name.to_owned());
            }
        };
        for slot in &self.slots {
            if let Some(Need::Name(name)) = &slot.need {
                request(name);
            }
        }
        // A frozen bind may still be waiting on the timeline, hiding its own time dependency.
        let times = self.pos.iter().map(|(p, _)| &get(&self.job, p)["at"]);
        let script = self.job["script"]
            .list()?
            .iter()
            .flat_map(|s| [&s["at"], &s["on"]]);
        for value in times.chain(script) {
            if let Ok(e) = value.s()
                && let Ok(Expr {
                    base: Base::Name(n, _) | Base::AfterName(n, _),
                    ..
                }) = parse(e)
            {
                request(n);
            }
        }
        if wanted.is_empty() {
            return Ok(false);
        }
        // A hitstop triggered by an event can shorten the actor clock only after that event.
        // Preview the actor range with known pauses and keep the original job for final timing.
        let mut preview = Cow::Borrowed(&self.job);
        if self.slots.iter().any(|s| s.is_at("hitstops", "t"))
            && let J::Arr(stops) = &mut preview.to_mut()["hitstops"]
        {
            stops.retain(|s| s["t"].f().is_ok());
        }
        let mut added = false;
        for hook in reg.physics_hooks() {
            if let Some(field) = hook.shot_field() {
                if self.job[field] == J::Null {
                    continue;
                }
                if let Some(input) = self.slots.iter().find(|s| s.under(field)) {
                    return fail(&format!(
                        "{}: physics event depends on unresolved simulation input",
                        input.label()
                    ));
                }
            }
            for (name, t) in hook.event_marks(&preview, self.fps)? {
                if wanted.contains(&name) {
                    if !t.is_finite() || t < 0. {
                        return fail(&format!(
                            "{}: invalid physics event time for '{name}'",
                            hook.name()
                        ));
                    }
                    self.events.insert(name.clone());
                    self.marks.add(name, t, TimeClock::Actor, None)?;
                    added = true;
                }
            }
        }
        Ok(added)
    }

    fn step_slots(&mut self) -> R<bool> {
        let mut progress = false;
        let mut i = 0;
        while i < self.slots.len() {
            if let Some(x) = &self.slots[i].fill
                && self.marks.get(x, 1).is_some()
                && self.marks.get(&format!("{x}:end"), 1).is_none()
            {
                self.slots.remove(i);
                progress = true;
                continue;
            }
            match self.eval(i)? {
                Ok(v) => {
                    let s = self.slots.remove(i);
                    self.apply(&s, v)?;
                    progress = true;
                }
                Err(n) => {
                    self.slots[i].need = Some(n);
                    i += 1;
                }
            }
        }
        Ok(progress)
    }

    /// The base of `x` on its own clock. `item` = the list item the field belongs to (`after`).
    fn base(
        &self,
        x: &Expr,
        field: &str,
        item: Option<(usize, usize)>,
        window: bool,
    ) -> R<Result<Val, Need>> {
        let named = |n: &str, k: u32| -> R<Result<Val, Need>> {
            if window && (n == "start" || n == "end") {
                return fail(&format!(
                    "{field}: '{n}' is the shot window this field sets; give a number or another mark"
                ));
            }
            let name = self.marks.canon(n);
            Ok(match self.marks.get(&name, k) {
                Some((t, clock)) => Ok(Val {
                    t,
                    clock,
                    name: Some(name),
                }),
                None => Err(Need::Name(name)),
            })
        };
        match x.base {
            Base::Lit(n, u) => Ok(Ok(Val {
                t: u.secs(n, self.fps),
                clock: TimeClock::Output,
                name: None,
            })),
            Base::After => {
                let Some((li, i)) = item.filter(|&(_, i)| i > 0) else {
                    return fail(&format!(
                        "{field}: 'after' needs a previous item in the same list"
                    ));
                };
                Ok(match self.item_end(li, i - 1) {
                    Some(t) => Ok(Val {
                        t,
                        clock: self.lists[li].clock,
                        name: None,
                    }),
                    None => Err(Need::Prev),
                })
            }
            Base::AfterName(n, k) => {
                let end = format!("{n}:end");
                if self.marks.get(&end, k).is_some() {
                    named(&end, k)
                } else {
                    named(n, k)
                }
            }
            Base::Name(n, k) => named(n, k),
        }
    }

    fn eval(&self, i: usize) -> R<Result<Val, Need>> {
        let s = &self.slots[i];
        let field = s.label();
        let x = parse(&s.expr).map_err(|why| format!("{field}: {}", not_time(&s.expr, &why)))?;
        let target = match s.kind {
            Kind::Len(_) => {
                let t = length(&s.expr, self.fps, &field)?;
                return Ok(Ok(Val {
                    t,
                    clock: TimeClock::Output,
                    name: None,
                }));
            }
            Kind::At(c, _) => Some(c),
            Kind::Native | Kind::Edit => None,
        };
        if s.is_at("time_scale_keys", "t") && !matches!(x.base, Base::Lit(..)) {
            match x.base {
                Base::Name(n, _) if self.lit.contains(n) => {}
                Base::Name(n, _) if self.slots.iter().any(|o| o.defines(n)) => {
                    return Ok(Err(Need::Name(n.to_owned())));
                }
                _ => {
                    return fail(&format!(
                        "{field}: '{}' needs the clock this field defines; accepted: numbers, \"<n>s\", \"<n>f\", request marks built from them",
                        s.expr
                    ));
                }
            }
        }
        let b = match self.base(&x, &field, s.item, s.window())? {
            Ok(b) => b,
            Err(n) => return Ok(Err(n)),
        };
        let to = target.unwrap_or(b.clock);
        let t = if b.clock == to {
            b.t
        } else if s.is_at("hitstops", "t") {
            match self.hitstop_output(i, b.t, b.clock)? {
                Ok(t) => t,
                Err(n) => return Ok(Err(n)),
            }
        } else {
            match &self.clock {
                Some(k) => conv(b.t, b.clock, to, k).map_err(|e| format!("{field}: {e}"))?,
                None => return Ok(Err(Need::Clock)),
            }
        };
        Ok(Ok(Val {
            t: x.at(t, self.fps),
            clock: to,
            name: b.name,
        }))
    }

    /// A hitstop at a world or actor time, before the full clock exists: world times through the
    /// ramp; actor times in ascending order, each through the stops resolved before it (a later
    /// stop never moves an earlier instant).
    fn hitstop_output(&self, i: usize, x: f64, c: TimeClock) -> R<Result<f64, Need>> {
        if self.slots.iter().any(|o| o.under("time_scale_keys")) {
            return Ok(Err(Need::Clock));
        }
        let clock = |stops: J| {
            Clock::from_job(&obj([
                ("hitstops", stops),
                ("time_scale_keys", self.job["time_scale_keys"].clone()),
            ]))
        };
        let field = self.slots[i].label();
        if c == TimeClock::World {
            return Ok(Ok(
                output_of(&clock(J::Null)?, x, false).map_err(|e| format!("{field}: {e}"))?
            ));
        }
        let Some((_, me)) = self.slots[i].item else {
            return Ok(Err(Need::Clock));
        };
        for (k, o) in self.slots.iter().enumerate() {
            if k == i || !o.under("hitstops") {
                continue;
            }
            // a pending stop that starts after this instant cannot move it
            let it = o.item.map_or(0, |x| x.1);
            let later = o.is_at("hitstops", "t")
                && match parse(&o.expr) {
                    Ok(Expr {
                        base: Base::Name(n, nth),
                        ..
                    }) => self
                        .marks
                        .get(n, nth)
                        .is_some_and(|(y, yc)| yc == TimeClock::Actor && (y, it) > (x, me)),
                    Ok(
                        y @ Expr {
                            base: Base::After, ..
                        },
                    ) => it > me && y.offset(self.fps) >= 0.,
                    _ => false,
                };
            if !later {
                return Ok(Err(Need::Clock));
            }
        }
        let stops = arr(self.job["hitstops"]
            .list()?
            .iter()
            .filter(|h| h["t"].f().is_ok())
            .cloned());
        Ok(Ok(
            output_of(&clock(stops)?, x, true).map_err(|e| format!("{field}: {e}"))?
        ))
    }

    fn apply(&mut self, s: &Slot, v: Val) -> R<()> {
        let field = s.label();
        if v.t < -1e-9 {
            return fail(&format!(
                "{field}: '{}' resolves to {:.3} s, before frame 0",
                s.expr, v.t
            ));
        }
        let lit = v.name.as_ref().is_none_or(|n| self.lit.contains(n));
        if let Some(n) = v.name {
            self.used.insert(n);
        }
        match &s.to {
            To::Mark(name, dur) => {
                self.def(name, v.t, v.clock, *dur, &field)?;
                if lit {
                    self.lit.insert(name.clone());
                }
            }
            To::Field(path, int) => {
                let x = match s.kind {
                    Kind::At(_, Unit::F) | Kind::Len(Unit::F) => frame_of(v.t, self.fps),
                    _ => v.t,
                };
                let x = if *int {
                    let r = (x + 0.5).floor();
                    if (x - r).abs() > 1e-6 {
                        crate::system::adjusted(
                            &dotted(path),
                            st(&s.expr),
                            J::Num(r),
                            "rounded_to_frame",
                        );
                    }
                    r
                } else {
                    x
                };
                *at_mut(&mut self.job, path) = J::Num(x);
            }
        }
        Ok(())
    }

    /// Start of list item `i` in seconds of the list clock, when it is a number.
    fn item_start(&self, li: usize, i: usize) -> Option<f64> {
        let l = &self.lists[li];
        let item = get(&self.job, &l.path).list().ok()?.get(i)?;
        item[l.start.as_str()]
            .f()
            .ok()
            .map(|v| l.unit.secs(v, self.fps))
    }

    fn item_end(&self, li: usize, i: usize) -> Option<f64> {
        let l = &self.lists[li];
        let start = self.item_start(li, i)?;
        let item = get(&self.job, &l.path).list().ok()?.get(i)?;
        match &l.end {
            End::Start => Some(start),
            End::Field(k, u) => match &item[k.as_str()] {
                J::Null
                    if !self
                        .slots
                        .iter()
                        .any(|s| s.fill.is_some() && s.item == Some((li, i))) =>
                {
                    Some(start)
                }
                v => v.f().ok().map(|v| u.secs(v, self.fps)),
            },
            End::Plus(k, u) => match &item[k.as_str()] {
                J::Null => Some(start),
                v => v.f().ok().map(|v| start + u.secs(v, self.fps)),
            },
        }
    }

    /// List `mark`s: `<mark>` = item start, `<mark>:end` = item end, on the list's clock.
    fn step_lists(&mut self) -> R<bool> {
        let mut progress = false;
        for li in 0..self.lists.len() {
            let n = get(&self.job, &self.lists[li].path)
                .list()
                .map_or(0, <[J]>::len);
            for i in 0..n {
                if self.listed.contains(&(li, i)) {
                    continue;
                }
                let Ok(name) = get(&self.job, &self.lists[li].path).list()?[i]["mark"]
                    .s()
                    .map(str::to_owned)
                else {
                    continue;
                };
                let (Some(a), Some(b)) = (self.item_start(li, i), self.item_end(li, i)) else {
                    continue;
                };
                let field = format!("{}[{i}].mark", label(&self.lists[li].path));
                check_name(&name, &field)?;
                let clock = self.lists[li].clock;
                self.marks
                    .add(name.clone(), a, clock, Some(field.clone()))?;
                self.marks
                    .add(format!("{name}:end"), b, clock, Some(field))?;
                self.listed.insert((li, i));
                progress = true;
            }
        }
        Ok(progress)
    }

    fn step_window(&mut self) -> R<bool> {
        let pending = |k: &str| self.slots.iter().any(|s| s.under(k));
        let mut progress = false;
        if self.marks.get("start", 1).is_none() && !pending("start_frame") && !pending("frame") {
            let f = match self.job["frame"].u() {
                Ok(f) => f,
                Err(_) => self.job["start_frame"].opt_u(0)?,
            };
            self.marks
                .add("start".into(), f as f64 / self.fps, TimeClock::Output, None)?;
            progress = true;
        }
        if !self.full {
            return Ok(progress);
        }
        if self.end.is_none()
            && !pending("end_frame")
            && !pending("frame")
            && let Some(clock) = &self.clock
            && self
                .actors
                .iter()
                .all(|a| a.tl.is_some() || a.model.is_none())
        {
            let end = match (self.job["frame"].u(), self.job["end_frame"].u()) {
                (Ok(f), _) | (_, Ok(f)) => f,
                _ => {
                    let longest = self
                        .actors
                        .iter()
                        .filter_map(|a| a.tl.as_ref())
                        .map(Timeline::duration)
                        .fold(0., f64::max);
                    frame_of(clock.duration_checked(longest)?, self.fps).ceil() as usize
                }
            };
            self.end = Some(end);
            self.marks
                .add("end".into(), end as f64 / self.fps, TimeClock::Output, None)?;
            progress = true;
        }
        if !self.world && self.end.is_some() && !self.slots.iter().any(|s| s.has("ik_targets")) {
            if !self.actors.is_empty()
                && (!self.sensors.is_empty()
                    || self
                        .pos
                        .iter()
                        .any(|(path, _)| get(&self.job, path)["at"] != J::Null)
                    || self.wants_proximity())
            {
                let specs: Vec<_> = (0..self.actors.len()).map(|i| self.spec(i)).collect();
                let (anchors, _, _) = crate::shot::prepare_ext_anchors(
                    &self.job,
                    &specs,
                    &self.marks.labels,
                    self.fps,
                )?;
                for (actor, anchor) in self.actors.iter_mut().zip(anchors) {
                    if let (Some(tl), Some(anchor)) = (&mut actor.tl, anchor) {
                        tl.anchor_to(anchor);
                    }
                }
            }
            self.install_ik()?;
            self.world = true;
            progress = true;
        }
        Ok(progress)
    }

    /// The shot's IK goals on the boundary timelines, so sensors sample the poses the shot draws.
    fn install_ik(&mut self) -> R<()> {
        let (Some(clock), Some(end)) = (&self.clock, self.end) else {
            return Ok(());
        };
        let fps = self.fps;
        let goals = {
            let specs: Vec<&J> = (0..self.actors.len()).map(|a| self.spec(a)).collect();
            if !specs.iter().any(|s| s["ik_targets"] != J::Null) {
                return Ok(());
            }
            let views = self
                .actors
                .iter()
                .zip(specs)
                .zip(&self.marks.labels)
                .map(|((a, spec), l)| {
                    Some(crate::shot_world::ActorView {
                        model: a.model.as_deref()?,
                        timeline: a.tl.as_ref()?,
                        spec,
                        label: l.clone(),
                    })
                })
                .collect::<Option<Vec<_>>>();
            // shortcut: an actor without a model (mesh_sequence) leaves IK out of sensor poses
            let Some(views) = views else { return Ok(()) };
            let sim: Vec<f64> = (0..=end + 1).map(|f| clock.at(f as f64 / fps)).collect();
            crate::shot_world::ik_goals(&views, &sim)?
        };
        for (a, g) in self.actors.iter_mut().zip(goals) {
            if let Some(tl) = &mut a.tl {
                tl.post.fps = fps;
                tl.post.iks = g;
            }
        }
        Ok(())
    }

    /// Builds each actor timeline once its timeline fields are numbers, and defines its engine
    /// marks: clip events, beat spans, motion_6dof touchdown/liftoff (actor clock).
    fn step_actors(&mut self) -> R<bool> {
        let mut progress = false;
        for a in 0..self.actors.len() {
            if self.actors[a].tl.is_some() {
                continue;
            }
            let Some(model) = self.actors[a].model.clone() else {
                continue;
            };
            if self.slots.iter().any(|s| s.blocks(&self.actors[a].prefix)) {
                continue;
            }
            let load = self.load;
            // shortcut: no look_at posts or script walks here (clip events precede the script,
            // PLAN I3): frozen binds and sensors sample the unscripted pose
            let mut tl = Timeline::with_loader(&self.placed(a), &model, &mut |p: &Path| load(p))?;
            tl.set_fps(&model, self.fps);
            let label = self.marks.labels[a].clone();
            if self.spec(a)["inherit_state"] == J::Bool(true) {
                let state = self
                    .state
                    .as_ref()
                    .ok_or("actors[].inherit_state requires initial_state")?;
                let (root, yaw, ground, bone) = crate::shot_world::inherit_actor(state, &label, a)?;
                tl.inherit(&model, root, yaw, ground, bone);
            }
            for (ev, t) in clip_marks(&model, &tl) {
                let name = format!("{label}:{ev}");
                self.events.insert(name.clone());
                self.marks.add(name, t, TimeClock::Actor, None)?;
            }
            for (k, (t0, t1)) in tl.beat_spans().into_iter().enumerate() {
                self.marks
                    .add(format!("{label}:beat{k}"), t0, TimeClock::Actor, None)?;
                self.marks
                    .add(format!("{label}:beat{k}:end"), t1, TimeClock::Actor, None)?;
            }
            if let Some(m6) = tl.motion_6dof() {
                for key in ["touchdown", "liftoff"] {
                    if let Ok(t) = m6.report[format!("{key}_s").as_str()].f() {
                        self.marks.add(
                            format!("{label}:{key}"),
                            m6.t0 + t,
                            TimeClock::Actor,
                            None,
                        )?;
                    }
                }
            }
            self.actors[a].tl = Some(tl);
            progress = true;
        }
        Ok(progress)
    }

    /// Request marks `{trigger, n}`: frame of the n-th event over frames 0..=end (output clock).
    fn step_sensors(&mut self) -> R<bool> {
        if !self.world || self.sensors.is_empty() {
            return Ok(false);
        }
        let (Some(clock), Some(end)) = (&self.clock, self.end) else {
            return Ok(false);
        };
        let fps = self.fps;
        let actors = &self.actors;
        let resolve = |a: usize, name: Option<&str>| -> R<Option<usize>> {
            let m = actors
                .get(a)
                .and_then(|x| x.model.as_ref())
                .ok_or("attachment actor out of range")?;
            name.map(|n| m.id(n)).transpose()
        };
        let sample = |a: usize, bone: Option<usize>, offset: V, t: f64| -> V {
            match actors
                .get(a)
                .and_then(|x| Some((x.model.as_ref()?, x.tl.as_ref()?)))
            {
                Some((m, tl)) => {
                    let (w, place) = tl.at(m, t);
                    place.pt(bone.map_or(offset, |b| w[b].pt(offset)))
                }
                None => offset,
            }
        };
        let auto = |a: usize| {
            actors
                .get(a)
                .and_then(|x| x.model.as_ref())
                .map_or_else(Vec::new, |m| crate::vfx::contact_bones(m))
        };
        let mut found = vec![];
        for (name, n) in &self.sensors {
            let field = format!("marks.{name}");
            if self.slots.iter().any(|s| s.in_mark(name)) {
                continue;
            }
            let trig = &self.job["marks"][name.as_str()]["trigger"];
            let res = crate::vfx::evaluate_trigger(
                trig,
                &field,
                0,
                None,
                V::default(),
                end,
                fps,
                clock,
                &resolve,
                &sample,
                &auto,
            )?;
            match n.checked_sub(1).and_then(|k| res.events.get(k)) {
                Some(e) => found.push((name.clone(), e.frame as f64 / fps)),
                None => {
                    return fail(&format!(
                        "{field}: '{name}' never happens in frames 0..={end} (trigger {} fires {} times, n {n})",
                        trig["kind"].s().unwrap_or("?"),
                        res.events.len()
                    ));
                }
            }
        }
        if found.is_empty() {
            return Ok(false);
        }
        self.sensors.retain(|s| found.iter().all(|f| f.0 != s.0));
        for (name, t) in found {
            self.marks.add(
                name.clone(),
                t,
                TimeClock::Output,
                Some(format!("marks.{name}")),
            )?;
        }
        Ok(true)
    }

    fn trigger_ids(&self) -> Vec<String> {
        self.job["proximity_triggers"]
            .list()
            .unwrap_or(&[])
            .iter()
            .filter_map(|t| t["id"].s().ok().map(str::to_owned))
            .collect()
    }

    fn wants_proximity(&self) -> bool {
        let ids = self.trigger_ids();
        if ids.is_empty() {
            return false;
        }
        self.slots
            .iter()
            .map(|s| &s.need)
            .chain(self.pos.iter().map(|p| &p.1))
            .any(|n| {
                let Some(Need::Name(name)) = n else {
                    return false;
                };
                let head = name.split(':').next().unwrap_or_default();
                ids.iter().any(|id| id == head)
            })
    }

    /// Proximity marks `<id>` (enter), `<id>:exit` (output clock); run only when a time names one.
    fn step_proximity(&mut self) -> R<bool> {
        if self.proximity || !self.world || !self.wants_proximity() {
            return Ok(false);
        }
        let pending = self.slots.iter().any(|s| s.has("proximity_triggers"))
            || self
                .pos
                .iter()
                .any(|p| p.0.first() == Some(&Seg::K("proximity_triggers".into())));
        let (Some(clock), Some(end)) = (&self.clock, self.end) else {
            return Ok(false);
        };
        if pending {
            return Ok(false);
        }
        let fps = self.fps;
        let models = self
            .actors
            .iter()
            .map(|a| a.model.as_deref())
            .collect::<Option<Vec<&Model>>>();
        let Some(models) = models else {
            return fail(
                "proximity_triggers: an actor has no model at the request boundary (mesh_sequence); trigger marks need every actor's pose",
            );
        };
        // the triggers alone: material_keys parsed beside them may still wait on these marks
        let actors = self.job["actors"].list().map_or(0, <[J]>::len);
        let zones = obj([
            ("proximity_triggers", self.job["proximity_triggers"].clone()),
            ("point_lights", self.job["point_lights"].clone()),
            ("spot_lights", self.job["spot_lights"].clone()),
            ("actors", arr((0..actors).map(|_| obj([])))),
        ]);
        let mut fx = crate::shot_world::WorldFx::parse(&zones, self.marks.labels.clone(), &models)?;
        let seeds = self
            .state
            .as_ref()
            .map_or(J::Null, |s| s["triggers"].clone());
        let actors = &self.actors;
        fx.run(end, fps, &seeds, |trig, f| {
            let a = &actors[trig.actor];
            let (Some(m), Some(tl)) = (a.model.as_deref(), a.tl.as_ref()) else {
                return fail("proximity trigger actor has no timeline");
            };
            let (world, place) = tl.at(m, clock.at(f as f64 / fps));
            let bone = trig
                .bone
                .as_deref()
                .map(|b| m.id(b))
                .transpose()?
                .or(tl.root());
            Ok(place.pt(bone.map_or(trig.offset, |b| world[b].pt(trig.offset))))
        })?;
        for e in &fx.events {
            let id = &fx.triggers[e.trigger].id;
            let name = if e.enter {
                id.clone()
            } else {
                format!("{id}:exit")
            };
            self.marks
                .add(name, e.frame as f64 / fps, TimeClock::Output, None)?;
        }
        self.proximity = true;
        Ok(true)
    }

    fn step_pos(&mut self) -> R<bool> {
        let mut progress = false;
        let mut i = 0;
        while i < self.pos.len() {
            match self.bind(i)? {
                Some(n) => {
                    self.pos[i].1 = Some(n);
                    i += 1;
                }
                None => {
                    self.pos.remove(i);
                    progress = true;
                }
            }
        }
        Ok(progress)
    }

    /// An `s:output` instant outside a slot (bind `at`, script `at`/`on`).
    fn instant(&self, e: &str, field: &str) -> R<Result<f64, Need>> {
        let x = parse(e).map_err(|why| format!("{field}: {}", not_time(e, &why)))?;
        let b = match self.base(&x, field, None, false)? {
            Ok(b) => b,
            Err(n) => return Ok(Err(n)),
        };
        let t = match (&self.clock, b.clock) {
            (_, TimeClock::Output) => b.t,
            (Some(k), c) => {
                conv(b.t, c, TimeClock::Output, k).map_err(|err| format!("{field}: {err}"))?
            }
            (None, _) => return Ok(Err(Need::Clock)),
        };
        Ok(Ok(x.at(t, self.fps)))
    }

    fn actor_list(&self) -> String {
        let all: Vec<String> = self
            .marks
            .labels
            .iter()
            .enumerate()
            .map(|(i, l)| format!("{i} {l}"))
            .collect();
        if all.is_empty() {
            "none".into()
        } else {
            all.join(", ")
        }
    }

    /// Resolves bind `i`: frozen (`at`) to `[x,y,z]`, live to the canonical bind or the field's
    /// attach form. Some(need) = waits.
    fn bind(&mut self, i: usize) -> R<Option<Need>> {
        let path = self.pos[i].0.clone();
        let field = label(&path);
        let v = get(&self.job, &path).clone();
        let actor = match &v["actor"] {
            J::Num(_) => v["actor"].u().ok().filter(|&a| a < self.actors.len()),
            J::Str(s) => self.marks.labels.iter().position(|l| l == s),
            _ => None,
        };
        let Some(actor) = actor else {
            return fail(&format!(
                "{field}.actor: '{}' is not an actor; actors: {}",
                v["actor"]
                    .s()
                    .map_or_else(|_| v["actor"].dump(), str::to_owned),
                self.actor_list()
            ));
        };
        let Some(model) = self.actors[actor].model.clone() else {
            return fail(&format!(
                "{field}.actor: actor {} has no model at the request boundary",
                self.marks.labels[actor]
            ));
        };
        let Some(tl) = &self.actors[actor].tl else {
            return Ok(Some(Need::Timeline(actor)));
        };
        let bone = match &v["bone"] {
            J::Null => tl.root(),
            b => Some(model.id(b.s()?).map_err(|e| format!("{field}.bone: {e}"))?),
        };
        let offset = match &v["offset"] {
            J::Null => V::default(),
            o => fixed_point(o, &format!("{field}.offset"))?,
        };
        let space = Space::parse(&v["space"], Space::World, &format!("{field}.space"))?;
        if space == Space::Camera {
            return fail(&format!(
                "{field}.space: camera is not available yet; accepted: world, actor, bone"
            ));
        }
        let at = match &v["at"] {
            J::Null => None,
            J::Num(t) => Some(*t),
            J::Str(e) => match self.instant(e, &format!("{field}.at"))? {
                Ok(t) => Some(t),
                Err(n) => return Ok(Some(n)),
            },
            a => {
                return fail(&format!(
                    "{field}.at: got {}, accepted: number or time string",
                    a.got()
                ));
            }
        };
        let frozen = match at {
            Some(t) => {
                if !self.world {
                    return Ok(Some(Need::World));
                }
                let Some(clock) = &self.clock else {
                    return Ok(Some(Need::Clock));
                };
                let (w, place) = tl.at(&model, clock.at(t));
                Some(place_point(&w, place, bone, offset, space, None))
            }
            None => None,
        };
        let bone_ref = bone.map(|b| st(&format!("#{b}")));
        let zero = offset.len() == 0.;
        let target = target(&path);
        let (parent, key) = path.split_at(path.len() - 1);
        let entry = get(&self.job, parent);
        let lowered = || -> R<()> {
            if space != Space::Bone && !zero {
                return fail(&format!(
                    "{field}.space: a live {} offset here is not available yet; accepted: \"space\":\"bone\", a zero offset, or \"at\"",
                    space.name()
                ));
            }
            Ok(())
        };
        let taken = |keys: &[&str]| {
            keys.iter()
                .find(|k| entry[**k] != J::Null)
                .map(|k| k.to_string())
        };
        let mut out: Vec<(&str, J)> = vec![];
        let mut drop_key = false;
        match (&target, frozen) {
            (Target::Light, _) if taken(&["attach_actor", "attach_bone", "offset"]).is_some() => {
                return fail(&format!(
                    "{field}: give the light's place once: a bind in {} or attach_actor/attach_bone/offset",
                    dotted(key)
                ));
            }
            (Target::LookAt, _)
                if taken(&["target_actor", "target_bone", "target_offset"]).is_some() =>
            {
                return fail(&format!(
                    "{field}: give the look target once: a bind in target or target_actor/target_bone/target_offset"
                ));
            }
            (Target::Attach, _) if entry["attach"] != J::Null => {
                return fail(&format!("{field}: give pos or attach, not both"));
            }
            (_, Some(p)) => out.push(("", nums(p.a()))),
            (Target::FrozenOnly(why), None) => {
                return fail(&format!("{field}: give \"at\" ({why})"));
            }
            (Target::Generic, None) => {
                let mut b = obj([
                    ("actor", num(actor)),
                    ("offset", nums(offset.a())),
                    ("space", st(space.name())),
                ]);
                if let Some(r) = bone_ref {
                    b["bone"] = r;
                }
                out.push(("", b));
            }
            (Target::Light, None) => {
                lowered()?;
                out.push(("", nums([0.; 3])));
                out.push(("attach_actor", num(actor)));
                if let Some(r) = bone_ref {
                    out.push(("attach_bone", r));
                }
                if !zero {
                    out.push(("offset", nums(offset.a())));
                }
            }
            (Target::LookAt, None) => {
                lowered()?;
                drop_key = true;
                out.push(("target_actor", st(&self.marks.labels[actor])));
                if let Some(r) = bone_ref {
                    out.push(("target_bone", r));
                }
                if !zero {
                    out.push(("target_offset", nums(offset.a())));
                }
            }
            (Target::Attach, None) => {
                drop_key = true;
                let mut a = obj([("actor", num(actor))]);
                if let Some(r) = bone_ref {
                    a["bone"] = r;
                }
                if !zero {
                    a["offset"] = nums(offset.a());
                    if space != Space::Bone {
                        a["space"] = st(space.name());
                    }
                }
                out.push(("attach", a));
            }
        }
        let parent = parent.to_vec();
        for (k, x) in out {
            match k {
                "" => *at_mut(&mut self.job, &path) = x,
                k => at_mut(&mut self.job, &parent)[k] = x,
            }
        }
        if drop_key
            && let (J::Obj(o), Some(Seg::K(k))) = (at_mut(&mut self.job, &parent), path.last())
        {
            o.remove(k);
        }
        Ok(None)
    }

    fn script_ids(&self) -> Vec<String> {
        self.job["script"]
            .list()
            .unwrap_or(&[])
            .iter()
            .filter_map(|s| s["id"].s().ok().map(str::to_owned))
            .collect()
    }

    /// Names the script defines: `<id>..`, and `<prop>:contact` / `<prop>:floor`.
    fn script_name(&self, n: &str) -> bool {
        let (head, tail) = n.split_once(':').unwrap_or((n, ""));
        self.job["script"] != J::Null
            && (self.script_ids().iter().any(|i| i == head)
                || (matches!(tail, "contact" | "floor")
                    && self.marks.labels.iter().any(|l| l == head)))
    }

    /// Staging + script: `Script::resolve` defines the script marks into the table, then every
    /// string `script[k].at` / `on` becomes output seconds from frame 0.
    fn run_script(&mut self) -> R<()> {
        self.script_ran = true;
        for s in &self.slots {
            if let Some(Need::Name(n)) = &s.need
                && EARLY_KEYS.iter().any(|k| s.has(k))
                && self.script_name(n)
            {
                return fail(&format!(
                    "{}: '{n}' is a script mark; script marks are defined after actor timelines",
                    s.label()
                ));
            }
        }
        let labels = self.marks.labels.clone();
        let mut rest = vec![];
        for (a, x) in self.actors.iter().enumerate() {
            let Some(m) = x.model.as_deref() else {
                return fail(&format!(
                    "script: actor {} has no model at the request boundary",
                    labels[a]
                ));
            };
            rest.push((m, crate::assemble::transform(&self.placed(a))?.mat()));
        }
        if let Some(script) =
            crate::acting::Script::resolve(&self.job, &labels, &rest, Some(&mut self.marks))?
        {
            script.rewrite(&mut self.job["script"]);
        }
        Ok(())
    }

    fn need_of(&self, node: &Node) -> Option<&Need> {
        match node {
            Node::Slot(i) => self.slots[*i].need.as_ref(),
            Node::Pos(i) => self.pos[*i].1.as_ref(),
            _ => None,
        }
    }

    fn first_slot(&self, f: impl Fn(&Slot) -> bool) -> Option<Node> {
        self.slots.iter().position(f).map(Node::Slot)
    }

    /// What blocks `node`; `seen` = the chain so far.
    fn next(&self, node: &Node, seen: &[Node]) -> Step {
        let pending = Step::Stop(Stop::Pending);
        match node {
            Node::Slot(_) | Node::Pos(_) => match self.need_of(node) {
                Some(Need::Name(n)) => self.provider(n),
                Some(Need::Clock) => Step::Next(Node::Clock),
                Some(Need::World) => Step::Next(Node::World),
                Some(Need::Timeline(a)) => Step::Next(Node::Timeline(*a)),
                Some(Need::Prev) => match node {
                    Node::Slot(i) => match self.slots[*i].item {
                        Some((li, k)) if k > 0 => self
                            .first_slot(|s| s.item == Some((li, k - 1)))
                            .map_or(pending, Step::Next),
                        _ => pending,
                    },
                    _ => pending,
                },
                None => pending,
            },
            Node::Clock => {
                let clocks = |s: &Slot| s.under("hitstops") || s.under("time_scale_keys");
                let free = (0..self.slots.len())
                    .find(|&i| clocks(&self.slots[i]) && !seen.contains(&Node::Slot(i)));
                free.map(Node::Slot)
                    .or_else(|| self.first_slot(clocks))
                    .map_or(pending, Step::Next)
            }
            Node::Timeline(a) => {
                if self.actors[*a].model.is_none() {
                    return Step::Stop(Stop::Missing(*a));
                }
                let prefix = &self.actors[*a].prefix;
                self.first_slot(|s| s.blocks(prefix))
                    .map_or(pending, Step::Next)
            }
            Node::World => {
                if self.clock.is_none() {
                    return Step::Next(Node::Clock);
                }
                if let Some(a) = self
                    .actors
                    .iter()
                    .position(|a| a.tl.is_none() && a.model.is_some())
                {
                    return Step::Next(Node::Timeline(a));
                }
                self.first_slot(|s| s.window() || s.has("ik_targets"))
                    .map_or(pending, Step::Next)
            }
            Node::Proximity => {
                if !self.world {
                    return Step::Next(Node::World);
                }
                if let Some(n) = self.first_slot(|s| s.has("proximity_triggers")) {
                    return Step::Next(n);
                }
                let prox = Seg::K("proximity_triggers".into());
                self.pos
                    .iter()
                    .position(|p| p.0.first() == Some(&prox))
                    .map_or(pending, |i| Step::Next(Node::Pos(i)))
            }
            Node::Script => match self.clock {
                None => Step::Next(Node::Clock),
                Some(_) => pending,
            },
        }
    }

    /// Who would define `n`.
    fn provider(&self, n: &str) -> Step {
        let base = n.strip_suffix(":end").unwrap_or(n);
        if let Some(s) = self.first_slot(|s| s.defines(n)) {
            return Step::Next(s);
        }
        let listed = self.lists.iter().enumerate().find_map(|(li, l)| {
            let items = get(&self.job, &l.path).list().ok()?;
            let i = items
                .iter()
                .position(|x| x["mark"].s().ok() == Some(base))?;
            Some((li, i))
        });
        if let Some(item) = listed {
            return self
                .first_slot(|s| s.item == Some(item))
                .map_or(Step::Stop(Stop::Pending), Step::Next);
        }
        let head = n.split(':').next().unwrap_or("");
        let defer = |s: Step| {
            if self.full {
                s
            } else {
                Step::Stop(Stop::Pending)
            }
        };
        if !self.engine {
            return Step::Stop(Stop::Unknown(n.to_owned()));
        }
        if n == "start" {
            return self
                .first_slot(Slot::window)
                .map_or(Step::Stop(Stop::Pending), Step::Next);
        }
        if self.sensors.iter().any(|s| s.0 == n) {
            let own = self.first_slot(|s| s.in_mark(n));
            return defer(Step::Next(own.unwrap_or(Node::World)));
        }
        if n == "end" {
            return defer(Step::Next(Node::World));
        }
        if self.script_name(n) {
            return match (self.full, self.script_ran) {
                (false, _) => Step::Stop(Stop::Pending),
                (true, false) => Step::Next(Node::Script),
                (true, true) => Step::Stop(Stop::Unknown(n.to_owned())),
            };
        }
        if let Some(a) = self.marks.labels.iter().position(|l| l == head) {
            return match (self.full, &self.actors[a].tl) {
                (false, _) => Step::Stop(Stop::Pending),
                (true, Some(_)) => {
                    let own: Vec<&str> = self
                        .events
                        .iter()
                        .filter(|e| e.split(':').next() == Some(head))
                        .map(String::as_str)
                        .collect();
                    let src = if own.is_empty() {
                        format!("{head} plays no clip with events")
                    } else {
                        format!("{head} events: {}", own.join(", "))
                    };
                    Step::Stop(Stop::Never(n.to_owned(), src))
                }
                (true, None) => Step::Next(Node::Timeline(a)),
            };
        }
        if self.trigger_ids().iter().any(|t| t == head) {
            return match (self.full, self.proximity) {
                (false, _) => Step::Stop(Stop::Pending),
                (true, true) => Step::Stop(Stop::Never(
                    n.to_owned(),
                    format!("proximity_triggers {head}"),
                )),
                (true, false) => Step::Next(Node::Proximity),
            };
        }
        if !self.full
            && event_name(n)
            && crate::ext::current().is_some_and(|reg| {
                reg.physics_hooks().iter().any(|h| {
                    h.shot_field()
                        .is_none_or(|field| self.job[field] != J::Null)
                })
            })
        {
            return Step::Stop(Stop::Pending);
        }
        Step::Stop(Stop::Unknown(n.to_owned()))
    }

    fn node_name(&self, n: &Node) -> String {
        match n {
            Node::Slot(i) => match &self.slots[*i].to {
                To::Mark(name, _) => name.clone(),
                To::Field(p, _) => label(p),
            },
            Node::Pos(i) => label(&self.pos[*i].0),
            Node::Clock => "clock".into(),
            Node::Timeline(a) => format!("{} timeline", self.marks.labels[*a]),
            Node::World => "end".into(),
            Node::Proximity => "proximity_triggers".into(),
            Node::Script => "script".into(),
        }
    }

    fn node_field(&self, n: &Node) -> (String, String) {
        match n {
            Node::Slot(i) => (self.slots[*i].label(), self.slots[*i].expr.clone()),
            Node::Pos(i) => (
                label(&self.pos[*i].0),
                get(&self.job, &self.pos[*i].0)["at"]
                    .s()
                    .unwrap_or("")
                    .to_owned(),
            ),
            n => (self.node_name(n), String::new()),
        }
    }

    /// Follows what blocks `start` to a cycle (E5), an unknown name (E2/E8), a name that never
    /// happens (E4), or a pending engine name (Plan: Ok).
    fn diagnose(&self, start: Node) -> R<()> {
        let mut chain = vec![start];
        loop {
            let cur = chain.last().cloned().unwrap_or(Node::Clock);
            match self.next(&cur, &chain) {
                Step::Next(n) => {
                    if let Some(p) = chain.iter().position(|x| *x == n) {
                        let (field, expr) = self.node_field(&chain[0]);
                        let names: Vec<String> = chain[p..]
                            .iter()
                            .chain([&n])
                            .map(|x| self.node_name(x))
                            .collect();
                        return fail(&format!(
                            "{field}: '{expr}' depends on itself: {}; replace one link with a number or a request mark",
                            names.join(" -> ")
                        ));
                    }
                    chain.push(n);
                }
                Step::Stop(stop) => {
                    let (field, _) = self.node_field(&cur);
                    let end = self.end.map_or("?".into(), |e| e.to_string());
                    return match stop {
                        Stop::Pending if !self.full => Ok(()),
                        Stop::Pending => fail(&format!(
                            "{field}: '{}' cannot be resolved",
                            self.node_field(&chain[0]).1
                        )),
                        Stop::Unknown(n) if self.engine => fail(&format!(
                            "{field}: '{n}' is not a mark; marks: {}",
                            self.marks.names()
                        )),
                        Stop::Unknown(n) => fail(&format!(
                            "{field}: '{n}' is not a request mark; {} resolves only \"marks\" entries",
                            self.op
                        )),
                        Stop::Never(n, src) => fail(&format!(
                            "{field}: '{n}' never happens in frames 0..={end} ({src})"
                        )),
                        Stop::Missing(a) => fail(&format!(
                            "{field}: actor {} has no model at the request boundary",
                            self.marks.labels[a]
                        )),
                    };
                }
            }
        }
    }

    fn finish(self, script_named: bool) -> R<Option<ResolvedJob>> {
        let starts = (0..self.slots.len())
            .map(Node::Slot)
            .chain((0..self.pos.len()).map(Node::Pos));
        for n in starts.collect::<Vec<_>>() {
            self.diagnose(n)?;
        }
        if self.full && !self.sensors.is_empty() {
            self.diagnose(Node::World)?;
        }
        if self.full && script_named && !self.script_ran {
            self.diagnose(Node::Script)?;
        }
        let table = self.table();
        let copy = (!self.full).then(|| {
            let mut c = self.job.clone();
            for s in &self.slots {
                if let To::Field(p, _) = &s.to {
                    *at_mut(&mut c, p) = J::Num(0.);
                }
            }
            for (p, _) in &self.pos {
                *at_mut(&mut c, p) = nums([0.; 3]);
            }
            if let J::Arr(items) = &mut c["script"] {
                for x in items {
                    for key in ["at", "on"] {
                        if x[key].s().is_ok() {
                            x[key] = J::Num(0.);
                        }
                    }
                }
            }
            c
        });
        Ok(Some((self.job, copy, table)))
    }

    /// `result.marks` / `plan.marks`: declared marks, engine marks some time used, clip events
    /// inside the window; in Plan also pending names (frame null).
    fn table(&self) -> Option<J> {
        let fps = self.fps;
        let start = self
            .marks
            .get("start", 1)
            .map_or(0., |s| frame_of(s.0, fps));
        let out = |t: f64, c: TimeClock| -> Option<f64> {
            match (c, &self.clock) {
                (TimeClock::Output, _) => Some(frame_of(t, fps)),
                (c, Some(k)) => conv(t, c, TimeClock::Output, k)
                    .ok()
                    .map(|s| frame_of(s, fps)),
                (_, None) => None,
            }
        };
        let inside = |f: f64| f >= start - 1e-6 && self.end.is_none_or(|e| f <= e as f64 + 1e-6);
        let mut rows = vec![];
        for (name, (at, from)) in &self.marks.map {
            let shown = from.is_some() || self.used.contains(name);
            if !shown && !self.events.contains(name) {
                continue;
            }
            for &(t, c) in at {
                let f = out(t, c);
                if shown || f.is_some_and(inside) {
                    rows.push((name.clone(), f));
                }
            }
        }
        if !self.full {
            for s in &self.slots {
                if let To::Mark(n, _) = &s.to {
                    rows.push((n.clone(), None));
                }
                if let Some(Need::Name(n)) = &s.need {
                    rows.push((n.clone(), None));
                }
            }
            rows.extend(self.sensors.iter().map(|s| (s.0.clone(), None)));
        }
        let window = if self.engine {
            [Some(start), self.end.map(|e| e as f64)]
        } else {
            [None, None]
        };
        marks_table(fps, window, rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(s: &str) -> J {
        crate::json::parse(s.as_bytes()).unwrap()
    }

    #[derive(Default)]
    struct Physics(Arc<std::sync::atomic::AtomicUsize>);

    impl crate::ext::PhysicsStepHook for Physics {
        fn name(&self) -> &str {
            "mock"
        }
        fn shot_field(&self) -> Option<&str> {
            Some("mock")
        }
        fn event_marks(&self, j: &J, _: f64) -> R<Vec<(String, f64)>> {
            Clock::from_job(j)?;
            self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            Ok(vec![
                ("JOINT_BREAK:hinge".into(), 0.2),
                ("JOINT_BREAK:hinge".into(), 0.5),
                ("JOINT_BREAK".into(), 0.2),
            ])
        }
        fn prepare_actor_anchors(
            &self,
            _: &J,
            _: &[&J],
            labels: &[String],
            _: f64,
        ) -> R<Vec<Option<crate::ext::WorldTransformFn>>> {
            let anchor: crate::ext::WorldTransformFn = Arc::new(|s| {
                Tr {
                    t: V(s, 1. - s, 0.),
                    ..Tr::default()
                }
                .mat()
            });
            Ok(vec![Some(anchor); labels.len()])
        }
    }

    #[test]
    fn physics_marks_are_lazy_and_sync_the_requested_occurrence() {
        let hook = Physics::default();
        let calls = hook.0.clone();
        let mut reg = crate::ext::ExtensionRegistry::new();
        reg.register_physics(hook);
        crate::ext::with_test_registry(reg, || {
            let load = |_: &Path| unreachable!();
            let plan = job(r#"{"op":"shot","mock":{},"marks":{"hit":"JOINT_BREAK"}}"#);
            resolve(&plan, Mode::Plan, &load).unwrap().unwrap();
            let own =
                job(r#"{"op":"shot","mock":{},"marks":{"JOINT_BREAK":0.1,"hit":"JOINT_BREAK"}}"#);
            resolve(&own, Mode::Full, &load).unwrap().unwrap();
            assert_eq!(calls.load(std::sync::atomic::Ordering::Relaxed), 0);
            let j = job(r#"{"op":"shot","mock":{},"fps":10,"end_frame":15,
                "hitstops":[{"t":"JOINT_BREAK:hinge+1f","duration_s":0.1}],
                "marks":{"JOINT_BREAK":0.1},
                "ui":{"layers":[{"text":"x","t0":"JOINT_BREAK:hinge#2+1f","t1":1.1},
                                {"text":"y","t0":"JOINT_BREAK","t1":1.0}]}}"#);
            let (j, _, _) = resolve(&j, Mode::Full, &load).unwrap().unwrap();
            assert!((j["hitstops"].items().unwrap()[0]["t"].f().unwrap() - 0.3).abs() < 1e-8);
            let layers = j["ui"]["layers"].items().unwrap();
            assert_eq!(layers[0]["_mark"], st("JOINT_BREAK:hinge#2"));
            assert!((layers[0]["_base"].f().unwrap() - 0.6).abs() < 1e-8);
            assert!((layers[0]["t0"].f().unwrap() - 0.7).abs() < 1e-8);
            assert_eq!(layers[1]["t0"], J::Num(0.1));
            assert_eq!(calls.load(std::sync::atomic::Ordering::Relaxed), 1);
        });
    }

    #[test]
    fn extension_anchors_drive_sensor_proximity_and_frozen_bind() {
        let mut reg = crate::ext::ExtensionRegistry::new();
        reg.register_physics(Physics::default());
        crate::ext::with_test_registry(reg, || {
            let model = Arc::new(Model {
                deps: vec![],
                doc: J::Null,
                bin: vec![],
                names: vec!["root".into()],
                parent: vec![None],
                order: vec![0],
                rest: vec![Tr::default()],
                meshes: vec![],
            });
            let j = job(
                r#"{"op":"shot","model":"root.gltf","fps":10,"end_frame":12,"mock":{},
                "marks":{"touch":{"trigger":{"kind":"on_contact","bone":"root","ground":0,
                                             "height":0.01,"speed":2}},"in_zone":"zone"},
                "proximity_triggers":[{"id":"zone","actor":0,"pos":[0.5,0.5,0],"radius":0.01}],
                "point_lights":[{"pos":{"actor":0,"at":"zone"}}],
                "ui":{"layers":[{"text":"touch","t0":"touch"}]}}"#,
            );
            let (j, _, _) = resolve(&j, Mode::Full, &|_| Ok(model.clone()))
                .unwrap()
                .unwrap();
            assert_eq!(j["ui"]["layers"].items().unwrap()[0]["t0"], J::Num(1.));
            assert_eq!(
                j["point_lights"].items().unwrap()[0]["pos"],
                nums([0.5, 0.5, 0.])
            );
        });
    }

    #[test]
    fn syntax_reasons_and_lengths() {
        for ok in [
            "45f",
            "1.5s-1f",
            "after",
            "after+0.3s",
            "after:reply",
            "afterglow",
            "line-2-0.5s",
            "0:hit#2+3f",
        ] {
            assert_eq!(check_syntax(ok, "s:output"), Ok(()), "{ok}");
        }
        let bad = |e: &str| check_syntax(e, "f:world").unwrap_err();
        assert!(bad("hit+2").starts_with(
            "'hit+2' is not a time: offset '+2' needs a unit s or f; accepted: number,"
        ));
        assert!(bad("45").contains(": number '45' needs a unit s or f;"));
        assert!(bad("a::b").contains(": unexpected ':' at 2;"));
        assert!(bad("hit#0").contains(": unexpected '0' at 4;"));
        assert!(bad("").contains(": unexpected end at 0;"));
        assert_eq!(check_syntax("0.2s+1f", "len:f"), Ok(()));
        assert_eq!(
            check_syntax("hit", "len:s").unwrap_err(),
            "'hit' names a mark but this field is a length; accepted: number, \"<n>s\", \"<n>f\""
        );
    }

    #[test]
    fn edit_times_split_names_from_offsets() {
        let marks = [
            ("line-2".to_owned(), 3.0),
            ("hit".to_owned(), 2.0),
            ("hit".to_owned(), 5.0),
        ];
        let t = |e: &str| edit_time(&st(e), &marks, 30., 6., "f").unwrap();
        assert_eq!(t("line-2-0.5s"), 2.5);
        assert!((t("hit#2+3f") - 5.1).abs() < 1e-12);
        assert_eq!(t("45f"), 1.5);
        assert_eq!(t("start+3f"), 0.1);
        assert_eq!(t("end-15f"), 5.5);
        assert!(edit_time(&st("end#2"), &marks, 30., 6., "f").is_err());
        assert_eq!(edit_time(&J::Num(3.), &marks, 30., 6., "f").unwrap(), 3.);
        let e = edit_time(&st("roar"), &marks, 30., 6., "f")
            .unwrap_err()
            .to_string();
        assert!(
            e.starts_with("f: 'roar' is in no clip window; marks: line-2, hit"),
            "{e}"
        );
    }

    #[test]
    fn marks_count_occurrences_and_refuse_duplicates() {
        let mut m = Marks::new(vec!["hero".into()]);
        m.define("call".into(), 1., TimeClock::Actor).unwrap();
        assert_eq!(m.get("call", 1), Some((1., TimeClock::Actor)));
        assert_eq!(m.get("call", 2), None);
        let e = m
            .define("call".into(), 2., TimeClock::Output)
            .unwrap_err()
            .to_string();
        assert_eq!(e, "mark 'call' is defined twice: script and script");
    }

    #[test]
    fn output_of_inverts_hitstops_and_ramps() {
        let stops = Clock::from_job(&job(r#"{"hitstops":[{"t":0.2,"duration_s":0.1}]}"#)).unwrap();
        assert_eq!(output_of(&stops, 0.9, true).unwrap(), 1.0);
        assert_eq!(output_of(&stops, 0.2, true).unwrap(), 0.2);
        assert_eq!(output_of(&stops, 0.9, false).unwrap(), 0.9);
        let ramp = Clock::from_job(&job(
            r#"{"time_scale_keys":[{"t":0,"scale":1},{"t":1,"scale":0.5}],"hitstops":[{"t":0.5,"duration_s":0.25}]}"#,
        ))
        .unwrap();
        for x in [0.3, 0.6, 1.4] {
            let t = output_of(&ramp, x, true).unwrap();
            assert!((ramp.at(t) - x).abs() < 1e-9, "{x} -> {t}");
            let w = output_of(&ramp, x, false).unwrap();
            assert!((ramp.world_at(w) - x).abs() < 1e-9);
        }
        let stall = Clock::from_job(&job(r#"{"time_scale_keys":[{"t":0,"scale":0}]}"#)).unwrap();
        assert!(output_of(&stall, 1., false).is_err());
    }

    #[test]
    fn table_rows_read_both_table_forms() {
        let shot = job(
            r#"{"fps":30,"window":[0,120],"cols":["name","frame","video_s"],"rows":[["c",10.5,0.35],["b",43,1.433],["a",null,null]]}"#,
        );
        assert_eq!(
            table_rows(&shot, "e").unwrap(),
            vec![("c".to_owned(), 0.35), ("b".to_owned(), 1.433)]
        );
        let edit = job(r#"{"cols":["name","s"],"rows":[["x",2]]}"#);
        assert_eq!(table_rows(&edit, "e").unwrap(), vec![("x".to_owned(), 2.)]);
        assert!(table_rows(&job("[1]"), "e").is_err());
    }

    #[test]
    fn place_point_spaces() {
        let place = Tr {
            t: V(1., 0., 0.),
            q: Q::from_euler_zyx_deg(V(0., 90., 0.)),
            ..Tr::default()
        }
        .mat();
        let w = World::default();
        let o = V(0., 0., 2.);
        let bone = place_point(&w, place, None, o, Space::Bone, None);
        assert!((bone - V(3., 0., 0.)).len() < 1e-9, "{bone:?}");
        assert!((place_point(&w, place, None, o, Space::Actor, None) - bone).len() < 1e-9);
        assert!((place_point(&w, place, None, o, Space::World, None) - V(1., 0., 2.)).len() < 1e-9);
        let cam = place_point(
            &w,
            place,
            None,
            o,
            Space::Camera,
            Some([V(0., 0., -1.), V::Y, V(1., 0., 0.)]),
        );
        assert!((cam - V(3., 0., 0.)).len() < 1e-9);
    }
}
