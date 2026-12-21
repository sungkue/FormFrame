//! `ui` on `shot`: texts, subtitles and cards. Laid out and rasterised once at parse through the OS
//! text path (`text::text_run`), composited per frame onto the final 8-bit picture after chapters,
//! and measured into `result.ui` (boxes, wrapped lines, overflow, contrast, reading rate, missing
//! glyphs). Numbers only: a `pass` column exists only when `ui.thresholds` is given.
mod layout;
pub(crate) mod mograph;
mod paint;

use crate::{
    R, fail,
    image::Image,
    json::*,
    output::{Output, Sealed},
    text::{FontReq, text_run},
};
use layout::{Align, Break, Justify, Kind, Node, Wrap};
use paint::{Hist, Ink, Layer, Panel, RevealIn, Run};
use std::{collections::BTreeMap, io::Write, ops::RangeInclusive, path::Path};

/// Fields a container passes down to the texts below it.
const STYLE_KEYS: [&str; 19] = [
    "font",
    "weight",
    "size",
    "color",
    "opacity",
    "outline",
    "shadow",
    "box",
    "align",
    "line_height",
    "wrap",
    "break",
    "no_break_before",
    "no_break_after",
    "max_width",
    "max_lines",
    "fade_in_s",
    "fade_out_s",
    "fit",
];
const NO_BREAK_BEFORE: &str = "!%),.:;?]}¢°’”…‥、。〉》」』】〕）．，：；？！～ー";
const NO_BREAK_AFTER: &str = "([{‘“〈《「『【〔（";

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Target {
    Rgb,
    Alpha,
}

#[derive(Clone, Copy, PartialEq)]
enum Use {
    Text,
    Subtitle,
    Card,
}

struct Stroke {
    width: f64,
    color: [u8; 3],
    opacity: f64,
}
struct Shadow {
    d: [f64; 2],
    blur: f64,
    color: [u8; 3],
    opacity: f64,
}
struct Boxed {
    color: [u8; 3],
    opacity: f64,
    pad: f64,
    radius: f64,
}
/// Resolved text style; lengths in em unless named otherwise, `size` in H-units.
struct Style {
    font: Option<String>,
    weight: u16,
    /// Request path of the style that gave `weight` (None = default).
    weight_from: Option<String>,
    size: f64,
    size_from: Option<String>,
    color: [u8; 3],
    opacity: f64,
    outline: Option<Stroke>,
    shadow: Option<Shadow>,
    boxed: Option<Boxed>,
    align: Option<f32>,
    line_height: Option<f64>,
    wrap: Wrap,
    brk: Break,
    nbb: String,
    nba: String,
    max_width: f64,
    max_lines: Option<usize>,
    fade: [f64; 2],
    shrink: bool,
}

/// sRGB 0..255 colour `field`, `d` when absent.
fn rgb(v: &J, d: [u8; 3], field: &str) -> R<[u8; 3]> {
    if *v == J::Null {
        return Ok(d);
    }
    Ok(crate::color::parse(v, crate::color::Space::Srgb8, field)?.map(|c| c.round() as u8))
}
/// Absent = `on` (the defaults), `false` = None, `true` = the defaults, an object = its fields.
fn toggle<T>(v: &J, on: bool, f: impl Fn(&J) -> R<T>) -> R<Option<T>> {
    match v {
        J::Null if !on => Ok(None),
        J::Bool(false) => Ok(None),
        _ => f(v).map(Some),
    }
}
/// Style keys of `over` replace those of `base`; `<key>@` records the request path that gave each key.
/// Font files are refused here, where they are given.
fn merged(base: &J, over: &J, field: &str) -> R<J> {
    if let Ok(f) = over["font"].s() {
        let lower = f.to_ascii_lowercase();
        if f.contains(['/', '\\'])
            || [".ttf", ".ttc", ".otf", ".otc"]
                .iter()
                .any(|e| lower.ends_with(e))
        {
            return fail(&format!(
                "{field}.font: font files need the built-in rasteriser (not in this build); give a family name"
            ));
        }
    }
    let mut m = base.clone();
    for k in STYLE_KEYS {
        if over[k] != J::Null {
            m[k] = over[k].clone();
            m[format!("{k}@").as_str()] = st(field);
        }
    }
    Ok(m)
}

impl Style {
    /// `j` = the merged style keys (`merged`).
    fn parse(j: &J, kind: Use) -> R<Style> {
        let from = |k: &str| j[format!("{k}@").as_str()].s().ok().map(str::to_owned);
        // a colour that is not absent was given, so `from(top)` names it
        let color = |v: &J, d, top: &str, k: &str| {
            rgb(v, d, &format!("{}.{k}", from(top).unwrap_or_default()))
        };
        Ok(Style {
            font: j["font"].s().ok().map(str::to_owned),
            weight: j["weight"].opt_u(700)? as u16,
            weight_from: from("weight"),
            size: j["size"].opt_f(if kind == Use::Card { 0.045 } else { 0.05 })?,
            size_from: from("size"),
            color: color(&j["color"], [255; 3], "color", "color")?,
            opacity: j["opacity"].opt_f(1.)?,
            outline: toggle(&j["outline"], kind != Use::Card, |v| {
                Ok(Stroke {
                    width: v["width"].opt_f(0.06)?,
                    color: color(&v["color"], [0; 3], "outline", "outline.color")?,
                    opacity: v["opacity"].opt_f(0.9)?,
                })
            })?,
            shadow: toggle(&j["shadow"], false, |v| {
                Ok(Shadow {
                    d: [v["dx"].opt_f(0.04)?, v["dy"].opt_f(0.04)?],
                    blur: v["blur"].opt_f(0.06)?,
                    color: color(&v["color"], [0; 3], "shadow", "shadow.color")?,
                    opacity: v["opacity"].opt_f(0.5)?,
                })
            })?,
            // card nodes draw their own bg; a box inherited from ui.style does not apply there
            boxed: toggle(&j["box"], false, |v| {
                Ok(Boxed {
                    color: color(&v["color"], [0; 3], "box", "box.color")?,
                    opacity: v["opacity"].opt_f(0.55)?,
                    pad: v["pad"].opt_f(0.35)?,
                    radius: v["radius"].opt_f(0.25)?,
                })
            })?
            .filter(|_| kind != Use::Card),
            align: match j["align"].s() {
                Ok("left") => Some(0.),
                Ok("right") => Some(1.),
                Ok(_) => Some(0.5),
                Err(_) => None,
            },
            line_height: j["line_height"].f().ok(),
            wrap: match j["wrap"].s() {
                Ok("greedy") => Wrap::Greedy,
                Ok("none") => Wrap::None,
                _ => Wrap::Balanced,
            },
            brk: if j["break"].s().ok() == Some("any") {
                Break::Any
            } else {
                Break::Word
            },
            nbb: j["no_break_before"]
                .s()
                .unwrap_or(NO_BREAK_BEFORE)
                .to_owned(),
            nba: j["no_break_after"].s().unwrap_or(NO_BREAK_AFTER).to_owned(),
            max_width: j["max_width"].opt_f(if kind == Use::Subtitle { 0.8 } else { 1. })?,
            max_lines: if j["max_lines"] == J::Null {
                None
            } else {
                Some(j["max_lines"].u()?)
            },
            fade: [j["fade_in_s"].opt_f(0.15)?, j["fade_out_s"].opt_f(0.15)?],
            shrink: j["fit"].s().ok() != Some("none"),
        })
    }
    fn font(&self, px: f32) -> FontReq<'_> {
        FontReq {
            family: self.font.as_deref(),
            weight: self.weight,
            px,
        }
    }
    /// px the paint reaches past the line boxes: outline plus shadow offset and blur, or the box pad.
    fn margin(&self, px: f32) -> f32 {
        let px = px as f64;
        let ink = self.outline.as_ref().map_or(0., |o| o.width * px)
            + self
                .shadow
                .as_ref()
                .map_or(0., |s| (s.d[0].abs().max(s.d[1].abs()) + s.blur) * px);
        self.boxed.as_ref().map_or(ink, |b| (b.pad * px).max(ink)) as f32
    }
    fn ink(&self, px: f32, runs: Vec<Run>, op: f64) -> Ink {
        let px = px as f64;
        Ink {
            runs,
            opacity: (self.opacity * op) as f32,
            outline: self
                .outline
                .as_ref()
                .filter(|o| o.width > 0.)
                .map(|o| ((o.width * px) as f32, o.color, (o.opacity * op) as f32)),
            shadow: self.shadow.as_ref().map(|s| {
                let d = [(s.d[0] * px) as f32, (s.d[1] * px) as f32];
                (d, (s.blur * px) as f32, s.color, (s.opacity * op) as f32)
            }),
        }
    }
}

/// Advances of one text at one px size (OS text path, no pixels). `\n` is measured as a space.
/// `weight` = weight of the face the OS picked.
struct Measured {
    chars: Vec<char>,
    adv: Vec<f32>,
    missing: Vec<bool>,
    ascent: f32,
    descent: f32,
    weight: u16,
}
/// A drawn line: cluster starts `ks` (char index), their x from the line start, `end` = char after the
/// last drawn cluster, `k0` = typing index of its first cluster.
struct Line {
    ks: Vec<usize>,
    xs: Vec<f32>,
    end: usize,
    w: f32,
    k0: usize,
}
#[derive(Default)]
struct Wrapped {
    lines: Vec<Line>,
    dropped: usize,
    w: f32,
    clusters: usize,
}
/// A text at one size, wrapped: `margin` px of paint around the lines, `pitch` px between baselines.
struct Block {
    px: f32,
    m: Measured,
    wr: Wrapped,
    pitch: f32,
    margin: f32,
}
impl Block {
    fn new(text: &str, st: &Style, px: f32) -> R<Block> {
        let flat: String = text
            .chars()
            .map(|c| if c == '\n' { ' ' } else { c })
            .collect();
        let run = text_run(&flat, &st.font(px), false)?;
        let m = Measured {
            chars: text.chars().collect(),
            adv: run.m.advances,
            missing: run.m.missing,
            ascent: run.m.ascent,
            descent: run.m.descent,
            weight: run.m.weight,
        };
        let pitch = st
            .line_height
            .map_or(m.ascent + m.descent, |l| (l * px as f64) as f32);
        Ok(Block {
            px,
            m,
            wr: Wrapped::default(),
            pitch,
            margin: st.margin(px),
        })
    }
    /// Wraps so the block with its margin is at most `max` px wide.
    fn wrap(&mut self, st: &Style, max: f32) {
        let (chars, max) = (&self.m.chars, max - 2. * self.margin);
        let mut wr = Wrapped::default();
        let mut a = 0;
        while a <= chars.len() {
            let b = (a..chars.len())
                .find(|&i| chars[i] == '\n')
                .unwrap_or(chars.len());
            let starts = layout::clusters(chars, a, b);
            let widths: Vec<f32> = (0..starts.len())
                .map(|i| {
                    self.m.adv[starts[i]..starts.get(i + 1).copied().unwrap_or(b)]
                        .iter()
                        .sum()
                })
                .collect();
            let u = layout::units(chars, &starts, &widths, st.brk, &st.nbb, &st.nba);
            let ranges = match st.wrap {
                Wrap::Balanced => layout::balanced(&u, max),
                Wrap::Greedy => layout::greedy(&u, max),
                Wrap::None => vec![(0, u.len())],
            };
            for (s, e) in ranges {
                let e = (s..e).rev().find(|&i| !u[i].space).map_or(s, |i| i + 1);
                let mut xs = Vec::with_capacity(e - s);
                let mut x = 0.;
                for unit in &u[s..e] {
                    xs.push(x);
                    x += unit.w;
                }
                wr.w = wr.w.max(x);
                let end = starts.get(e).copied().unwrap_or(b);
                wr.lines.push(Line {
                    ks: starts[s..e].to_vec(),
                    xs,
                    end,
                    w: x,
                    k0: wr.clusters + s,
                });
            }
            // the line break is one step of the typing order
            wr.clusters += starts.len() + 1;
            a = b + 1;
        }
        if let Some(max) = st.max_lines.filter(|&m| wr.lines.len() > m) {
            wr.dropped = wr.lines.len() - max;
            wr.lines.truncate(max);
            wr.w = wr.lines.iter().map(|l| l.w).fold(0., f32::max);
        }
        self.wr = wr;
    }
    fn size(&self) -> [f32; 2] {
        let n = self.wr.lines.len() as f32;
        [
            self.wr.w + 2. * self.margin,
            n * self.pitch + 2. * self.margin,
        ]
    }
    /// x of line `l` when the block's top-left (margin included) is at `ox`, lines aligned by `align`.
    fn line_x(&self, l: &Line, ox: f32, align: f32) -> f32 {
        ox + self.margin + (self.wr.w - l.w) * align
    }
    /// Rasterised lines; chars before `lab` (a speaker label) take `lab_color`.
    fn runs(
        &self,
        st: &Style,
        o: [f32; 2],
        align: f32,
        lab: usize,
        lab_color: [u8; 3],
    ) -> R<Vec<Run>> {
        let mut out = vec![];
        for (i, l) in self.wr.lines.iter().enumerate() {
            let Some(&c0) = l.ks.first() else { continue };
            let x = self.line_x(l, o[0], align);
            let base = o[1] + self.margin + i as f32 * self.pitch + self.m.ascent;
            let cut = lab.clamp(c0, l.end);
            for (a, b, color) in [(c0, cut, lab_color), (cut, l.end, st.color)] {
                if a < b {
                    let text: String = self.m.chars[a..b].iter().collect();
                    let r = text_run(&text, &st.font(self.px), true)?;
                    let dx: f32 = self.m.adv[c0..a].iter().sum();
                    out.push(Run {
                        x: x + dx,
                        top: base - r.baseline,
                        w: r.w,
                        h: r.h,
                        cov: r.cov,
                        color,
                    });
                }
            }
        }
        Ok(out)
    }
    fn facts(&self, given: &str) -> Facts {
        let chars = &self.m.chars;
        let drawn: Vec<String> = self
            .wr
            .lines
            .iter()
            .map(|l| {
                l.ks.first()
                    .map_or(String::new(), |&c0| chars[c0..l.end].iter().collect())
            })
            .collect();
        let mut missing = String::new();
        for (&c, _) in chars
            .iter()
            .zip(&self.m.missing)
            .filter(|(c, m)| **m && !c.is_whitespace())
        {
            if !missing.contains(c) {
                missing.push(c);
            }
        }
        Facts {
            px: self.px,
            weight: self.m.weight,
            lines: (drawn.len() != 1 || drawn[0] != given).then_some(drawn),
            dropped: self.wr.dropped,
            glyphs: layout::clusters(chars, 0, chars.len())
                .iter()
                .filter(|&&i| !layout::space(chars[i]))
                .count(),
            missing,
        }
    }
}

/// Wrap at `max_w`, then (style `fit: shrink`) scale the size down until the block fits `max_w` x
/// `max_h` with no dropped line; 8 tries.
fn fitted(text: &str, st: &Style, h: f32, max_w: f32, max_h: f32) -> R<Block> {
    let mut k = 1f32;
    let mut tries = 0;
    loop {
        let mut b = Block::new(text, st, st.size as f32 * h * k)?;
        b.wrap(st, max_w);
        let [w, hh] = b.size();
        let kept = b.wr.lines.len() as f32;
        let r = (max_w / w)
            .min(max_h / hh)
            .min((kept / (kept + b.wr.dropped as f32)).sqrt());
        tries += 1;
        if !st.shrink || r >= 1. || tries == 8 {
            return Ok(b);
        }
        k *= r.min(0.97);
    }
}

/// Measured facts of a text row (`weight` = the face's).
struct Facts {
    px: f32,
    weight: u16,
    lines: Option<Vec<String>>,
    dropped: usize,
    glyphs: usize,
    missing: String,
}
struct Row {
    id: String,
    facts: Option<Facts>,
    subject: Option<f64>,
}
enum Look {
    Backdrop([u8; 3], f32),
    Layer(Box<Layer>, Row),
}
/// Subtitle with `place: auto`: `dy` px moves it from the bottom to the top position.
struct Auto {
    dy: i32,
    asked: bool,
    avoid: f64,
}
struct Item {
    t: [f64; 2],
    fade: [f64; 2],
    look: Look,
    auto: Option<Auto>,
}
struct Limits {
    contrast_min: Option<f64>,
    cps_max: Option<f64>,
    over_px_max: Option<f64>,
}

type SubtitleCue = (f64, f64, Option<String>, String);

pub(crate) struct Ui {
    w: usize,
    h: usize,
    fps: f64,
    safe: [f32; 4],
    items: Vec<Item>,
    graph: Option<mograph::Graph>,
    cues: Vec<SubtitleCue>,
    srt_out: Option<String>,
    vtt_out: Option<String>,
    limits: Option<Limits>,
    end: Option<f64>,
}

/// Contrast histograms of the rows measured in one frame: (item, [over the ui layers below, over the
/// picture before any ui layer]).
pub(crate) struct UiFrame(Vec<(usize, [Hist; 2])>, mograph::Measures);
#[derive(Default)]
pub(crate) struct UiMeasure(BTreeMap<usize, [Hist; 2]>, mograph::Measures);
impl UiMeasure {
    pub(crate) fn add(&mut self, f: UiFrame) {
        self.1.merge(f.1);
        for (i, h) in f.0 {
            let e = self.0.entry(i).or_default();
            e[0].merge(&h[0]);
            e[1].merge(&h[1]);
        }
    }
}

/// The one place a ui time is read (output s). Mark names were resolved at the request boundary.
fn time(v: &J, d: f64, field: &str) -> R<f64> {
    match v {
        J::Null => Ok(d),
        J::Num(x) => Ok(*x),
        J::Str(s) => fail(&format!("{field}: unresolved mark '{s}'")),
        other => fail(&format!("{field}: expected seconds, got {}", other.got())),
    }
}
/// [t0, t1); absent t1 = to the end of the output (no fade out).
fn span(j: &J, field: &str) -> R<[f64; 2]> {
    let t0 = time(&j["t0"], 0., &format!("{field}.t0"))?;
    let t1 = time(&j["t1"], f64::INFINITY, &format!("{field}.t1"))?;
    if t1 < t0 {
        return fail(&format!("{field}.t1: {t1} is before t0 {t0}"));
    }
    Ok([t0, t1])
}
fn pos(v: &J, d: [f64; 2]) -> R<[f64; 2]> {
    if *v == J::Null {
        Ok(d)
    } else {
        v.numbers::<2>()
    }
}
/// Line alignment that follows the anchor: left third left, right third right, else centre.
fn side(x: f64) -> f32 {
    if x < 1. / 3. {
        0.
    } else if x > 2. / 3. {
        1.
    } else {
        0.5
    }
}
/// `adjusted` rows of one text: missing glyphs and unshaped scripts at `<field>.text`; a given size shrunk
/// and a given weight the face lacks at the path of the style that gave them.
fn notes(field: &str, text: &str, facts: &Facts, style: &Style, h: f32) {
    let f = format!("{field}.text");
    if !facts.missing.is_empty() {
        crate::system::adjusted(
            &f,
            J::Str(facts.missing.clone()),
            st("notdef"),
            "glyph_missing",
        );
    }
    if let Some(script) = layout::needs_shaping(text) {
        crate::system::adjusted(&f, st(script), st("unshaped_ltr"), "needs_shaping");
    }
    let used = facts.px as f64 / h as f64;
    if let Some(at) = &style.size_from
        && used < style.size * 0.999
    {
        let used = (used * 1e4).round() / 1e4;
        crate::system::adjusted(
            &format!("{at}.size"),
            J::Num(style.size),
            J::Num(used),
            "shrunk_to_fit",
        );
    }
    if let Some(at) = &style.weight_from
        && facts.weight != style.weight
    {
        let (got, used) = (num(style.weight as usize), num(facts.weight as usize));
        crate::system::adjusted(&format!("{at}.weight"), got, used, "weight_unavailable");
    }
}
fn panel(style: &Style, o: [f32; 2], size: [f32; 2], px: f32) -> Option<Panel> {
    style.boxed.as_ref().map(|b| Panel {
        rect: [o[0], o[1], o[0] + size[0], o[1] + size[1]],
        radius: (b.radius * px as f64) as f32,
        fill: Some((b.color, b.opacity as f32)),
        border: None,
    })
}

/// Parse-time state: frame height, safe area [x0, y0, x1, y1] px, memory left for layers, items so far.
struct Ctx {
    h: usize,
    fps: f64,
    safe: [f32; 4],
    left: usize,
    items: Vec<Item>,
}
impl Ctx {
    fn sw(&self) -> f32 {
        self.safe[2] - self.safe[0]
    }
    fn sh(&self) -> f32 {
        self.safe[3] - self.safe[1]
    }
    /// Top-left of a `size` box whose `anchor` point (fraction of the box) sits at `at` (fraction of
    /// the safe area).
    fn origin(&self, at: [f64; 2], anchor: [f64; 2], size: [f32; 2]) -> [f32; 2] {
        [
            self.safe[0] + at[0] as f32 * self.sw() - anchor[0] as f32 * size[0],
            self.safe[1] + at[1] as f32 * self.sh() - anchor[1] as f32 * size[1],
        ]
    }

    fn text(&mut self, j: &J, base: &J, field: &str) -> R<()> {
        let st = Style::parse(&merged(base, j, field)?, Use::Text)?;
        let t = span(j, field)?;
        let at = pos(&j["at"], [0.5, 0.5])?;
        let anchor = pos(&j["anchor"], at)?;
        let text = j["text"].s()?;
        let h = self.h as f32;
        let b = fitted(text, &st, h, st.max_width as f32 * self.sw(), self.sh())?;
        let size = b.size();
        let o = self.origin(at, anchor, size);
        let align = st.align.unwrap_or(side(at[0]));
        let reveal = reveal(&j["reveal"], &b, o, align, field)?;
        let ink = st.ink(b.px, b.runs(&st, o, align, 0, st.color)?, 1.);
        let layer = paint::build(
            panel(&st, o, size, b.px).as_ref(),
            Some(&ink),
            reveal,
            &mut self.left,
            field,
        )?;
        let facts = b.facts(text);
        notes(field, text, &facts, &st, h);
        let row = Row {
            id: field.into(),
            facts: Some(facts),
            subject: None,
        };
        self.items.push(Item {
            t,
            fade: st.fade,
            look: Look::Layer(Box::new(layer), row),
            auto: None,
        });
        Ok(())
    }

    /// Subtitle rows from `lines`, `file` (SRT/VTT) and `from: "script"` (`said`), sorted by t0;
    /// returns the cues for the sidecars.
    fn subtitles(
        &mut self,
        s: &J,
        base: &J,
        said: &[(&str, &str, f64, f64)],
    ) -> R<Vec<SubtitleCue>> {
        let field = "ui.subtitles";
        let st = Style::parse(&merged(base, s, field)?, Use::Subtitle)?;
        struct Src {
            id: String,
            t0: f64,
            t1: Option<f64>,
            who: Option<String>,
            text: String,
        }
        let mut src = vec![];
        for (i, l) in s["lines"].list()?.iter().enumerate() {
            let id = format!("{field}.lines.{i}");
            src.push(Src {
                t0: time(&l["t0"], 0., &format!("{id}.t0"))?,
                t1: if l["t1"] == J::Null {
                    None
                } else {
                    Some(time(&l["t1"], 0., &format!("{id}.t1"))?)
                },
                who: l["speaker"].s().ok().map(str::to_owned),
                text: l["text"].s()?.to_owned(),
                id,
            });
        }
        if let Ok(p) = s["file"].s() {
            let text = std::fs::read_to_string(p).map_err(|e| format!("{field}.file: {p}: {e}"))?;
            let cues = layout::cues(&text).map_err(|e| format!("{field}.file: {p}: {e}"))?;
            for (i, c) in cues.into_iter().enumerate() {
                let id = format!("{field}.file.{i}");
                src.push(Src {
                    id,
                    t0: c.t0,
                    t1: Some(c.t1),
                    who: c.speaker,
                    text: c.text,
                });
            }
        }
        if s["from"] != J::Null {
            if said.is_empty() {
                return fail(&format!("{field}.from: the shot has no script say lines"));
            }
            for (i, &(who, text, t0, t1)) in said.iter().enumerate() {
                let id = format!("{field}.from.{i}");
                src.push(Src {
                    id,
                    t0,
                    t1: Some(t1),
                    who: Some(who.into()),
                    text: text.into(),
                });
            }
        }
        src.sort_by(|a, b| a.t0.total_cmp(&b.t0));
        let speakers = &s["speakers"];
        let prefix = match s["label"].s() {
            Ok(mode) => mode == "prefix",
            Err(_) => speakers
                .obj()
                .is_ok_and(|m| m.values().any(|v| v["label"] != J::Null)),
        };
        let rates = [
            s["read_cps"]["cjk"].opt_f(12.)?,
            s["read_cps"]["other"].opt_f(17.)?,
        ];
        let place = s["place"].s().unwrap_or("auto");
        let avoid = s["avoid_overlap"].opt_f(0.1)?;
        let burn = s["burn"].flag().unwrap_or(true);
        let h = self.h as f32;
        let mut cues = vec![];
        for (k, l) in src.iter().enumerate() {
            let who = l.who.as_deref().map(|w| (w, &speakers[w]));
            let label = who
                .filter(|_| prefix)
                .map(|(w, sp)| sp["label"].s().unwrap_or(w).to_owned());
            let shown = label
                .as_ref()
                .map_or(l.text.clone(), |lb| format!("{lb}: {}", l.text));
            let chars: Vec<char> = shown.chars().collect();
            let glyphs = layout::clusters(&chars, 0, chars.len())
                .iter()
                .filter(|&&i| !layout::space(chars[i]))
                .count();
            let t1 = match l.t1 {
                Some(t1) if t1 < l.t0 => {
                    return fail(&format!("{}.t1: {t1} is before t0 {}", l.id, l.t0));
                }
                Some(t1) => t1,
                None => {
                    let cps = rates[if layout::cjk(l.text.chars()) { 0 } else { 1 }];
                    layout::read_t1(l.t0, glyphs, cps, src.get(k + 1).map(|n| n.t0), self.fps)
                }
            };
            cues.push((l.t0, t1, label.clone(), l.text.clone()));
            if !burn {
                continue;
            }
            let lab = label.as_ref().map_or(0, |lb| lb.chars().count() + 2);
            let lab_color = match who {
                Some((w, sp)) => rgb(
                    &sp["color"],
                    st.color,
                    &format!("{field}.speakers.{w}.color"),
                )?,
                None => st.color,
            };
            let b = fitted(&shown, &st, h, st.max_width as f32 * self.sw(), self.sh())?;
            let size = b.size();
            let bottom = self.origin([0.5, 1.], [0.5, 1.], size);
            let top = self.origin([0.5, 0.], [0.5, 0.], size);
            let o = if place == "top" { top } else { bottom };
            let ink = st.ink(
                b.px,
                b.runs(&st, o, st.align.unwrap_or(0.5), lab, lab_color)?,
                1.,
            );
            let layer = paint::build(
                panel(&st, o, size, b.px).as_ref(),
                Some(&ink),
                None,
                &mut self.left,
                &l.id,
            )?;
            let facts = b.facts(&shown);
            notes(&l.id, &shown, &facts, &st, h);
            let auto = (place == "auto").then(|| Auto {
                dy: (top[1] - bottom[1]).round() as i32,
                asked: s["place"] != J::Null,
                avoid,
            });
            let row = Row {
                id: l.id.clone(),
                facts: Some(facts),
                subject: None,
            };
            self.items.push(Item {
                t: [l.t0, t1],
                fade: st.fade,
                look: Look::Layer(Box::new(layer), row),
                auto,
            });
        }
        Ok(cues)
    }

    fn card(&mut self, c: &J, base: &J, field: &str) -> R<()> {
        let st = Style::parse(&merged(base, c, field)?, Use::Card)?;
        let t = span(c, field)?;
        let at = pos(&c["at"], [0.5, 0.5])?;
        let anchor = pos(&c["anchor"], at)?;
        let mut parts = Parts {
            looks: vec![],
            leaves: vec![],
            blocks: vec![],
        };
        let mut root = parts.node(c, base, field)?;
        let (sw, sh, h) = (self.sw(), self.sh(), self.h as f32);
        let mut k = 1f32;
        let mut tries = 0;
        let (size, s) = loop {
            let s = h * k;
            parts.blocks = parts
                .leaves
                .iter()
                .map(|l| Block::new(&l.text, &l.st, l.st.size as f32 * s))
                .collect::<R<_>>()?;
            let (leaves, blocks) = (&parts.leaves, &mut parts.blocks);
            let size = root.measure(sw, s, &mut |i: usize, avail: f32| {
                blocks[i].wrap(&leaves[i].st, avail.min(leaves[i].st.max_width as f32 * sw));
                blocks[i].size()
            });
            let r = (sw / size[0]).min(sh / size[1]);
            tries += 1;
            if !st.shrink || r >= 1. || tries == 8 {
                break (size, s);
            }
            k *= r.min(0.97);
        };
        let o = self.origin(at, anchor, size);
        root.place(o[0], o[1], size[0], size[1], s);
        if c["backdrop"] != J::Null {
            let look = Look::Backdrop(
                rgb(&c["backdrop"], [0; 3], &format!("{field}.backdrop"))?,
                c["backdrop_opacity"].opt_f(1.)? as f32,
            );
            self.items.push(Item {
                t,
                fade: st.fade,
                look,
                auto: None,
            });
        }
        self.flatten(&parts, &root, s, 1., t, st.fade)
    }

    /// One item per node that draws (bg, border or text), parents before children.
    fn flatten(
        &mut self,
        p: &Parts,
        n: &Node,
        s: f32,
        op: f64,
        t: [f64; 2],
        fade: [f64; 2],
    ) -> R<()> {
        let lk = &p.looks[n.look];
        let op = op * lk.opacity;
        let [x, y, w, h] = n.rect;
        let panel = (lk.bg.is_some() || lk.border.is_some()).then(|| Panel {
            rect: [x, y, x + w, y + h],
            radius: lk.radius as f32 * s,
            fill: lk.bg.map(|(c, o)| (c, (o * op) as f32)),
            border: lk.border.map(|(bw, c)| (bw as f32 * s, c, op as f32)),
        });
        let text = match &n.kind {
            Kind::Text(i) => {
                let (l, b) = (&p.leaves[*i], &p.blocks[*i]);
                let size = b.size();
                let (px, py) = (n.pad[0] * s, n.pad[1] * s);
                let a = n.align.frac();
                let o = [
                    x + px + (w - 2. * px - size[0]) * a,
                    y + py + (h - 2. * py - size[1]) / 2.,
                ];
                let ink = l.st.ink(b.px, b.runs(&l.st, o, a, 0, l.st.color)?, op);
                let facts = b.facts(&l.text);
                notes(&lk.field, &l.text, &facts, &l.st, self.h as f32);
                Some((ink, facts))
            }
            _ => None,
        };
        if panel.is_some() || text.is_some() {
            let (ink, facts) = text.unzip();
            let layer = paint::build(
                panel.as_ref(),
                ink.as_ref(),
                None,
                &mut self.left,
                &lk.field,
            )?;
            let row = Row {
                id: lk.field.clone(),
                facts,
                subject: None,
            };
            self.items.push(Item {
                t,
                fade,
                look: Look::Layer(Box::new(layer), row),
                auto: None,
            });
        }
        if let Kind::Row(kids) | Kind::Col(kids) = &n.kind {
            for k in kids {
                self.flatten(p, k, s, op, t, fade)?;
            }
        }
        Ok(())
    }
}

/// Typewriter timing per cluster: a unit (char, word, line) shows once the typing count reaches its
/// last cluster; cps = clusters / duration_s when that is given.
fn reveal(r: &J, b: &Block, o: [f32; 2], align: f32, field: &str) -> R<Option<RevealIn>> {
    if *r == J::Null {
        return Ok(None);
    }
    let total = b.wr.clusters;
    let cps = match (r["cps"].f().ok(), r["duration_s"].f().ok()) {
        (Some(_), Some(_)) => {
            return fail(&format!("{field}.reveal: give cps or duration_s, not both"));
        }
        (Some(c), None) => c,
        (None, Some(d)) => total as f64 / d,
        (None, None) if layout::cjk(b.m.chars.iter().copied()) => 12.,
        (None, None) => 17.,
    };
    let by = r["by"].s().unwrap_or("char");
    let mut at = vec![0f32; total];
    let mut lines = vec![];
    for (i, l) in b.wr.lines.iter().enumerate() {
        let x = b.line_x(l, o[0], align);
        lines.push((
            o[1] + b.margin + i as f32 * b.pitch,
            l.xs.iter().map(|v| x + v).collect(),
            l.k0,
        ));
        let n = l.ks.len();
        let mut end = n;
        for j in (0..n).rev() {
            if layout::space(b.m.chars[l.ks[j]]) {
                end = j;
            }
            let last = match by {
                "word" => end.max(j + 1),
                "line" => n,
                _ => j + 1,
            };
            at[l.k0 + j] = ((l.k0 + last) as f64 / cps) as f32;
        }
    }
    Ok(Some(RevealIn {
        lines,
        at,
        fade: r["fade_s"].opt_f(0.)? as f32,
    }))
}

/// Card parts: per node its look (pre-order), text leaves and their blocks at the chosen size.
struct NodeLook {
    field: String,
    bg: Option<([u8; 3], f64)>,
    border: Option<(f64, [u8; 3])>,
    radius: f64,
    opacity: f64,
}
struct Leaf {
    st: Style,
    text: String,
}
struct Parts {
    looks: Vec<NodeLook>,
    leaves: Vec<Leaf>,
    blocks: Vec<Block>,
}
impl Parts {
    fn node(&mut self, j: &J, style: &J, field: &str) -> R<Node> {
        let mut sj = merged(style, j, field)?;
        // node opacity multiplies down the tree in `flatten`; the text style keeps the inherited one
        sj["opacity"] = style["opacity"].clone();
        let keys: Vec<&str> = ["text", "row", "col", "space"]
            .into_iter()
            .filter(|k| j[*k] != J::Null)
            .collect();
        let &[key] = keys.as_slice() else {
            let got = if keys.is_empty() {
                "none".to_owned()
            } else {
                keys.join(", ")
            };
            return fail(&format!(
                "{field}: a node takes exactly one of text, row, col, space; got {got}"
            ));
        };
        let look = self.looks.len();
        self.looks.push(NodeLook {
            field: field.into(),
            bg: if j["bg"] == J::Null {
                None
            } else {
                Some((
                    rgb(&j["bg"], [0; 3], &format!("{field}.bg"))?,
                    j["bg_opacity"].opt_f(1.)?,
                ))
            },
            border: match j["border"].opt_f(0.)? {
                bw if bw > 0. => Some((
                    bw,
                    rgb(
                        &j["border_color"],
                        [255; 3],
                        &format!("{field}.border_color"),
                    )?,
                )),
                _ => None,
            },
            radius: j["radius"].opt_f(0.)?,
            opacity: j["opacity"].opt_f(1.)?,
        });
        let kind = match key {
            "text" => {
                self.leaves.push(Leaf {
                    st: Style::parse(&sj, Use::Card)?,
                    text: j["text"].s()?.into(),
                });
                Kind::Text(self.leaves.len() - 1)
            }
            "space" => Kind::Space(j["space"].f()? as f32),
            _ => {
                let kids = j[key]
                    .items()?
                    .iter()
                    .enumerate()
                    .map(|(i, c)| self.node(c, &sj, &format!("{field}.{key}.{i}")))
                    .collect::<R<Vec<_>>>()?;
                if key == "row" {
                    Kind::Row(kids)
                } else {
                    Kind::Col(kids)
                }
            }
        };
        let len = |v: &J| -> R<Option<f32>> {
            Ok(if *v == J::Null {
                None
            } else {
                Some(v.f()? as f32)
            })
        };
        let pad = match &j["pad"] {
            J::Null => [0.; 2],
            J::Num(v) => [*v as f32; 2],
            v => v.numbers::<2>()?.map(|v| v as f32),
        };
        Ok(Node {
            look,
            kind,
            fixed: [len(&j["w"])?, len(&j["h"])?],
            grow: j["grow"].opt_f(0.)? as f32,
            pad,
            gap: j["gap"].opt_f(0.02)? as f32,
            align: match j["align"].s() {
                Ok("start") => Align::Start,
                Ok("end") => Align::End,
                Ok("stretch") => Align::Stretch,
                _ => Align::Center,
            },
            justify: match j["justify"].s() {
                Ok("start") => Justify::Start,
                Ok("end") => Justify::End,
                Ok("between") => Justify::Between,
                _ => Justify::Center,
            },
            size: [0.; 2],
            rect: [0.; 4],
        })
    }
}

/// Exact fraction of a subtitle box covered by the union of subject rectangles.
fn covered(b: [i32; 4], boxes: &[[f32; 4]], w: f32, h: f32) -> f32 {
    if boxes.is_empty() || b[2] <= b[0] || b[3] <= b[1] {
        return 0.;
    }
    let [l, t, r, bottom] = b.map(f64::from);
    let (w, h) = (f64::from(w), f64::from(h));
    let mut rects = Vec::new();
    let mut xs = Vec::new();
    for q in boxes {
        let [x0, y0, x1, y1] = q.map(f64::from);
        let (x0, x1) = (l.max(x0 * w), r.min(x1 * w));
        let (y0, y1) = (t.max(y0 * h), bottom.min(y1 * h));
        if x0 < x1 && y0 < y1 {
            rects.push((x0, y0, x1, y1));
            xs.extend([x0, x1]);
        }
    }
    xs.sort_unstable_by(f64::total_cmp);
    xs.dedup();
    rects.sort_unstable_by(|a, b| a.1.total_cmp(&b.1));
    let mut area = 0.;
    for x in xs.windows(2) {
        let mut end = t;
        for &(x0, y0, x1, y1) in &rects {
            if x0 <= x[0] && x1 >= x[1] && y1 > end {
                area += (x[1] - x[0]) * (y1 - y0.max(end));
                end = y1;
            }
        }
    }
    (area / ((r - l) * (bottom - t))).clamp(0., 1.) as f32
}

#[test]
fn thin_subjects_and_overlapping_boxes_are_measured_once() {
    let boxes = [[0., 0., 0.01, 1.], [0., 0.5, 0.02, 1.]];
    assert!((covered([0, 0, 100, 100], &boxes, 100., 100.) - 0.015).abs() < 1e-6);
}

/// Element alpha at `t`: smoothstep of the nearer edge over its fade (chapters' curve, in and out apart).
fn fade(t: f64, span: [f64; 2], fade: [f64; 2]) -> f64 {
    if t < span[0] || t >= span[1] {
        return 0.;
    }
    let ramp = |d: f64, f: f64| if f > 0. { d / f } else { 1. };
    crate::timeline::smoothstep(ramp(t - span[0], fade[0]).min(ramp(span[1] - t, fade[1])))
}

#[test]
fn adjacent_text_and_subtitle_cues_switch_on_the_boundary_frame() -> R<()> {
    let j = parse(
        br#"{
        "style":{"fade_in_s":0,"fade_out_s":0},
        "texts":[{"text":"A","t1":0.25},{"text":"B","t0":0.25}],
        "subtitles":{"lines":[{"text":"C","t0":0,"t1":0.25},{"text":"D","t0":0.25,"t1":0.5}]}
    }"#,
    )?;
    let mut ui = Ui::parse(&j, 320, 180, 12., &[], true)?.unwrap();
    ui.place(2..=4, &[vec![], vec![[0., 0., 1., 1.]], vec![]]);
    assert!(matches!(&ui.items[2].look, Look::Layer(_, row) if row.subject.is_none()));
    for (frame, expected) in [(2, [0, 2]), (3, [1, 3]), (4, [1, 3])] {
        let rows = ui.paint(&mut Image::new(320, 180), frame, Target::Rgb).0;
        assert_eq!(rows.iter().map(|r| r.0).collect::<Vec<_>>(), expected);
    }
    Ok(())
}

impl Ui {
    /// `j` = the job's `ui` (None when null). `said` = script say lines (who label, text, t0, t1), output s.
    pub(crate) fn parse(
        j: &J,
        w: usize,
        h: usize,
        fps: f64,
        said: &[(&str, &str, f64, f64)],
        raster: bool,
    ) -> R<Option<Ui>> {
        if *j == J::Null {
            return Ok(None);
        }
        let m = j["safe"].opt_f(0.05)?;
        let (fw, fh) = (w as f64, h as f64);
        let safe = [fw * m, fh * m, fw * (1. - m), fh * (1. - m)].map(|v| v as f32);
        let mut cx = Ctx {
            h,
            fps,
            safe,
            left: crate::system::mem_budget_bytes(),
            items: vec![],
        };
        let base = merged(&obj([]), &j["style"], "ui.style")?;
        for (i, t) in j["texts"].list()?.iter().enumerate() {
            cx.text(t, &base, &format!("ui.texts.{i}"))?;
        }
        let cues = if j["subtitles"] == J::Null {
            vec![]
        } else {
            cx.subtitles(&j["subtitles"], &base, said)?
        };
        for (i, c) in j["cards"].list()?.iter().enumerate() {
            cx.card(c, &base, &format!("ui.cards.{i}"))?;
        }
        let path = |k: &str| j["subtitles"][k].s().ok().map(str::to_owned);
        let th = &j["thresholds"];
        Ok(Some(Ui {
            w,
            h,
            fps,
            safe,
            graph: mograph::Graph::parse(j, w, h, fps, safe, raster, cx.left)?,
            items: cx.items,
            cues,
            srt_out: path("srt_out"),
            vtt_out: path("vtt_out"),
            limits: (*th != J::Null).then(|| Limits {
                contrast_min: th["contrast_min"].f().ok(),
                cps_max: th["cps_max"].f().ok(),
                over_px_max: th["over_px_max"].f().ok(),
            }),
            end: None,
        }))
    }

    pub(crate) fn check_samples(&mut self) -> R<()> {
        if let Some(g) = &mut self.graph {
            g.check_samples()?;
        }
        Ok(())
    }
    /// Before frames: the output end (`end_frame`, for open t1), subtitles `place: auto` (top when the
    /// subject boxes cover more than `avoid_overlap` of the bottom box on more than half of the line's
    /// frames), and each row's `subject`. `frames` = the rendered output frames (World start..=end);
    /// `boxes[f - start]` = actor screen boxes at output frame f, uv (I17 `screen_boxes`).
    pub(crate) fn place(&mut self, frames: RangeInclusive<usize>, boxes: &[Vec<[f32; 4]>]) {
        let (fps, start, end_frame) = (self.fps, *frames.start(), *frames.end());
        self.end = Some(end_frame as f64 / fps);
        if let Some(g) = &mut self.graph {
            g.place(start, end_frame);
        }
        let at = |f: usize| boxes.get(f - start).map_or(&[][..], Vec::as_slice);
        let (w, h) = (self.w as f32, self.h as f32);
        if boxes.iter().all(Vec::is_empty)
            && self
                .items
                .iter()
                .any(|it| it.auto.as_ref().is_some_and(|a| a.asked))
        {
            crate::system::adjusted(
                "ui.subtitles.place",
                st("auto"),
                st("bottom"),
                "no_subject_boxes",
            );
        }
        for it in &mut self.items {
            let Look::Layer(layer, row) = &mut it.look else {
                continue;
            };
            // Compare frame / fps just as paint does, even when t * fps rounds up.
            let [f0, f1] = it.t.map(|t| {
                let f = ((t * fps) as usize).clamp(start, end_frame);
                f + usize::from(f as f64 / fps < t)
            });
            if f0 >= f1 {
                continue;
            }
            if let Some(a) = &it.auto {
                let busy = (f0..f1)
                    .filter(|&f| covered(layer.bbox(), at(f), w, h) as f64 > a.avoid)
                    .count();
                if busy * 2 > f1 - f0 {
                    layer.y += a.dy;
                }
            }
            let best = (f0..f1)
                .map(|f| covered(layer.bbox(), at(f), w, h))
                .fold(0., f32::max);
            row.subject = (best > 0.).then_some(best as f64);
        }
    }

    /// Paints every element live at output frame `frame` (t = frame / fps): texts, subtitles, cards in
    /// request order. `Rgb` also measures contrast; `Alpha` writes coverage as white.
    pub(crate) fn paint(&self, img: &mut Image, frame: usize, target: Target) -> UiFrame {
        let t = frame as f64 / self.fps;
        let live: Vec<(usize, f32)> = (self.items.iter().enumerate())
            .filter_map(|(i, it)| {
                let a = fade(t, it.t, it.fade) as f32;
                (a > 0.).then_some((i, a))
            })
            .collect();
        let mut rows = vec![];
        if target == Target::Rgb {
            for &(i, a) in &live {
                let it = &self.items[i];
                if let Look::Layer(l, _) = &it.look
                    && l.measures()
                    && a >= 0.99
                {
                    let mut bg = Hist::default();
                    l.measure_bg(img, a, (t - it.t[0]) as f32, &mut bg);
                    rows.push((i, [Hist::default(), bg]));
                }
            }
        }
        let measured = self
            .graph
            .as_ref()
            .map(|g| g.paint(img, t, target))
            .unwrap_or_default();
        for &(i, a) in &live {
            let it = &self.items[i];
            match &it.look {
                Look::Backdrop(c, o) => paint::backdrop(img, *c, o * a, target),
                Look::Layer(l, _) => {
                    let hist = rows.iter_mut().find(|r| r.0 == i).map(|r| &mut r.1[0]);
                    l.paint(img, a, (t - it.t[0]) as f32, target, hist);
                }
            }
        }
        UiFrame(rows, measured)
    }

    pub(crate) fn working_bytes(&self) -> usize {
        self.graph.as_ref().map_or(0, mograph::Graph::bytes)
    }

    /// `ui.subtitles.srt_out` / `vtt_out`, staged; the shot publishes them with its outputs.
    pub(crate) fn write_sidecars(&self) -> R<Vec<Sealed>> {
        let mut out = vec![];
        for (p, vtt) in [(&self.srt_out, false), (&self.vtt_out, true)] {
            if let Some(p) = p {
                let mut f = Output::new(Path::new(p))?;
                f.file
                    .write_all(layout::sidecar(&self.cues, vtt).as_bytes())?;
                f.file.flush()?;
                out.push(f.into_sealed());
            }
        }
        Ok(out)
    }
}

fn round(x: f64, d: f64) -> J {
    J::Num((x * d).round() / d)
}
/// px of `b` past `r` on each side [l, t, r, b]; null when inside.
fn past(b: [i32; 4], r: [f32; 4]) -> Option<[f64; 4]> {
    let d = [
        r[0] - b[0] as f32,
        r[1] - b[1] as f32,
        b[2] as f32 - r[2],
        b[3] as f32 - r[3],
    ];
    let d = d.map(|v| v.max(0.).round() as f64);
    d.iter().any(|&v| v > 0.).then_some(d)
}

impl Limits {
    /// False when a given threshold is crossed; unmeasured values (None) never fail.
    fn pass(&self, contrast: Option<f64>, cps: Option<f64>, worst_over: f64) -> J {
        let low = contrast.zip(self.contrast_min).is_some_and(|(v, m)| v < m);
        let fast = cps.zip(self.cps_max).is_some_and(|(v, m)| v > m);
        let over = self.over_px_max.is_some_and(|m| worst_over > m);
        J::Bool(!(low || fast || over))
    }
}

/// `result.ui`: one row per chapter, text, subtitle line and drawing card node. `dry` = no frames were
/// painted (contrast null).
pub(crate) fn report(
    ui: Option<&Ui>,
    m: &UiMeasure,
    chapters: &[crate::text::Chapter],
    w: usize,
    h: usize,
    dry: bool,
) -> Option<J> {
    if ui.is_none() && chapters.is_empty() {
        return None;
    }
    let (fw, fh) = (w as f32, h as f32);
    let safe = ui.map_or([fw * 0.05, fh * 0.05, fw * 0.95, fh * 0.95], |u| u.safe);
    let frame = [0., 0., fw, fh];
    let limits = ui.and_then(|u| u.limits.as_ref());
    let side = |v: Option<[f64; 4]>| v.map_or(J::Null, nums);
    let worst = |v: Option<[f64; 4]>, dropped: usize| {
        v.map_or(0., |o| o.into_iter().fold(0., f64::max))
            .max(dropped as f64)
    };
    let mut rows = vec![];
    for (i, c) in chapters.iter().enumerate() {
        let b = c.layout(w, h);
        let missing = c.missing();
        let over = past(b, safe);
        let mut cells = vec![
            st(&format!("chapters.{i}")),
            J::Null,
            nums(b.map(f64::from)),
            J::Null,
            J::Null,
            side(over),
            side(past(b, frame)),
            J::Null,
            J::Null,
            J::Null,
            if missing.is_empty() {
                J::Null
            } else {
                J::Str(missing)
            },
            J::Null,
            J::Null,
        ];
        cells.extend(limits.map(|l| l.pass(None, None, worst(over, 0))));
        rows.push(arr(cells));
    }
    if let Some(u) = ui {
        let drawn: Vec<(usize, &Row, [i32; 4], [f64; 2])> = (u.items.iter().enumerate())
            .filter_map(|(i, it)| match &it.look {
                Look::Layer(l, row) => Some((i, row, l.bbox(), it.t)),
                Look::Backdrop(..) => None,
            })
            .collect();
        let nested = |a: &str, b: &str| a.strip_prefix(b).is_some_and(|r| r.starts_with('.'));
        for &(i, row, b, t) in &drawn {
            let t1 = if t[1].is_finite() { Some(t[1]) } else { u.end };
            let f = row.facts.as_ref();
            let cps = f
                .zip(t1)
                .and_then(|(f, t1)| (t1 > t[0]).then(|| f.glyphs as f64 / (t1 - t[0])));
            let hist = m.0.get(&i).filter(|_| !dry);
            let contrast = hist.and_then(|h| h[0].p10());
            let bg = hist.and_then(|h| h[1].p10());
            let over = past(b, safe);
            let dropped = f.map_or(0, |f| f.dropped);
            let hits: Vec<J> = drawn
                .iter()
                .filter(|&&(j, other, ob, ot)| {
                    j != i
                        && t[0] < ot[1]
                        && ot[0] < t[1]
                        && b[0] < ob[2]
                        && ob[0] < b[2]
                        && b[1] < ob[3]
                        && ob[1] < b[3]
                        && !nested(&row.id, &other.id)
                        && !nested(&other.id, &row.id)
                })
                .map(|(_, other, ..)| st(&other.id))
                .collect();
            let mut cells = vec![
                st(&row.id),
                arr([round(t[0], 1e3), t1.map_or(J::Null, |t1| round(t1, 1e3))]),
                nums(b.map(f64::from)),
                f.map_or(J::Null, |f| round(f.px as f64, 10.)),
                f.and_then(|f| f.lines.as_ref())
                    .map_or(J::Null, |l| arr(l.iter().map(|s| st(s)))),
                match dropped {
                    0 => side(over),
                    n => nums(over.unwrap_or([0.; 4]).into_iter().chain([n as f64])),
                },
                side(past(b, frame)),
                contrast.map_or(J::Null, |c| round(c, 10.)),
                bg.map_or(J::Null, |c| round(c, 10.)),
                cps.map_or(J::Null, |c| round(c, 10.)),
                f.filter(|f| !f.missing.is_empty())
                    .map_or(J::Null, |f| st(&f.missing)),
                if hits.is_empty() { J::Null } else { arr(hits) },
                row.subject.map_or(J::Null, |s| round(s, 100.)),
            ];
            cells.extend(limits.map(|l| l.pass(contrast, cps, worst(over, dropped))));
            rows.push(arr(cells));
        }
    }
    let cols = [
        "id",
        "t",
        "box",
        "px",
        "lines",
        "over",
        "clip",
        "contrast",
        "bg_contrast",
        "cps",
        "missing",
        "hits",
        "subject",
    ];
    let cols = cols.into_iter().chain(limits.map(|_| "pass"));
    let mut out = obj([
        ("backend", st(crate::text::backend())),
        ("cols", arr(cols.map(st))),
        ("rows", arr(rows)),
    ]);
    if let Some(g) = ui.and_then(|u| u.graph.as_ref()) {
        g.report(&mut out, &m.1, dry);
    }
    Some(out)
}
