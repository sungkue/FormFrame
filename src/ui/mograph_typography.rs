//! An OS cluster atlas and a fixed text layout. Geometry probes and drawing use the same placements.
use super::{Affine, Curve, Props, Rect, Surface, check, union};
use crate::{
    R, fail,
    json::*,
    text::text_run,
    ui::{self, Block, Style, Use, layout, rgb},
    vfx::random,
};
use std::collections::BTreeMap;

type Color = [u8; 3];

fn seconds(j: &J, key: &str, default: f64) -> R<f64> {
    let t = j[key].opt_f(default)?;
    if !(0.0..=86400.).contains(&t) {
        return fail(&format!("{key} must be in 0..86400 s"));
    }
    Ok(t)
}
fn fraction(t: f64, dur: f64) -> f64 {
    if t < 0. {
        0.
    } else if t >= dur {
        1.
    } else {
        t / dur
    }
}
fn mix(a: f64, b: f64, u: f64) -> f64 {
    a + (b - a) * u
}
fn pixel_box(s: &Surface, [x, y, r, b]: Rect) -> [i32; 4] {
    let [l, t, w, h] = s.bounds();
    [
        (x.floor() as i32).max(l),
        (y.floor() as i32).max(t),
        (r.ceil() as i32).min(w),
        (b.ceil() as i32).min(h),
    ]
}

// A summed-area table supports fractional blur and minification with four integral samples.
// Dry-runs keep just the metrics and ink rectangle.
struct Glyph {
    w: usize,
    h: usize,
    baseline: f64,
    ink: Rect,
    area: Vec<f64>,
}
impl Glyph {
    fn integral(&self, x: f64, y: f64) -> f64 {
        let x = x.clamp(0., self.w as f64);
        let y = y.clamp(0., self.h as f64);
        let (i, j) = ((x as usize).min(self.w - 1), (y as usize).min(self.h - 1));
        let stride = self.w + 1;
        let a = j * stride + i;
        let row = |k: usize| mix(self.area[k], self.area[k + 1], x - i as f64);
        mix(row(a), row(a + stride), y - j as f64)
    }
    fn coverage(&self, x: f64, y: f64, r: f64) -> f64 {
        let (x0, x1, y0, y1) = (x - r, x + r, y - r, y + r);
        ((self.integral(x1, y1) - self.integral(x0, y1) - self.integral(x1, y0)
            + self.integral(x0, y0))
            / (4. * r * r))
            .clamp(0., 1.)
    }
}

#[derive(Default)]
struct Atlas {
    budget: usize,
    glyphs: BTreeMap<String, Glyph>,
    bytes: usize,
}
impl Atlas {
    fn add(&mut self, key: &str, st: &Style, px: f32, raster: bool) -> R<()> {
        if self.glyphs.contains_key(key) {
            return Ok(());
        }
        if key.chars().count() > 64 || key.chars().count() as f32 * px * px > 8_000_000. {
            return fail("cluster exceeds 64 chars or 8M em pixels");
        }
        let f = st.font(px);
        let mut run = text_run(key, &f, false)?;
        let (w, h) = (run.w, run.h);
        let bytes = (w + 1) * (h + 1) * size_of::<f64>();
        self.bytes += bytes;
        if self.bytes > self.budget {
            return fail("text glyph atlas exceeds the remaining UI memory budget");
        }
        let mut area = vec![];
        if raster {
            run = text_run(key, &f, true)?;
            if (run.w, run.h) != (w, h) {
                return fail("font metrics changed while preparing text atlas");
            }
            area.resize((w + 1) * (h + 1), 0.);
            for y in 0..h {
                let mut row = 0.;
                for x in 0..w {
                    row += run.cov[y * w + x] as f64;
                    let k = (y + 1) * (w + 1) + x + 1;
                    area[k] = row + area[k - w - 1];
                }
            }
        }
        let ink = run
            .boxes
            .iter()
            .map(|b| b.map(f64::from))
            .filter(|b| b[2] > b[0] && b[3] > b[1])
            .reduce(union)
            .unwrap_or_default();
        self.glyphs.insert(
            key.into(),
            Glyph {
                w,
                h,
                baseline: run.baseline as f64,
                ink: [ink[0].max(0.), ink[1], ink[2], ink[3]],
                area,
            },
        );
        Ok(())
    }
}

struct Cell {
    key: String,
    index: usize,
    line: usize,
    word: usize,
    rect: Rect,
    // Extra spaces and baseline pitches relative to the block anchor.
    shift: [f64; 2],
}
struct Pose {
    offset: [f64; 2],
    scale: [f64; 2],
    rotate: f64,
    opacity: f64,
    color: Option<Color>,
    blur: f64,
    weight: Option<f64>,
}
impl Pose {
    fn parse(j: &J) -> R<Self> {
        if *j != J::Null {
            check(j, "offset scale rotate opacity color blur weight")?
        }
        let scale = match &j["scale"] {
            J::Num(x) => [*x; 2],
            other => ui::pos(other, [1.; 2])?,
        };
        let offset = ui::pos(&j["offset"], [0.; 2])?;
        let rotate = j["rotate"].opt_f(0.)?;
        let opacity = j["opacity"].opt_f(1.)?;
        let blur = j["blur"].opt_f(0.)?;
        let weight = if j["weight"] == J::Null {
            None
        } else {
            Some(super::bounded(&j["weight"], 700., 1., 1000.)?)
        };
        if !(0.0..=1.).contains(&opacity)
            || !(0.0..=1.).contains(&blur)
            || rotate.abs() > 1e6
            || offset.iter().chain(&scale).any(|v| v.abs() > 1e3)
        {
            return fail(
                "opacity and blur require 0..1, abs(offset, scale) <= 1000 and abs(rotate) <= 1e6",
            );
        }
        let color = if j["color"] == J::Null {
            None
        } else {
            Some(rgb(&j["color"], [0; 3], "color")?)
        };
        Ok(Self {
            offset,
            scale,
            rotate,
            opacity,
            color,
            blur,
            weight,
        })
    }
}
struct Unit {
    delay: f64,
    pivot: [f64; 2],
    shift: [f64; 2],
}
struct Animator {
    units: Vec<Unit>,
    by: usize,
    from: Pose,
    to: Pose,
    dur: f64,
    curve: Curve,
    clip: bool,
    end: f64,
    facts: J,
}
impl Animator {
    fn parse(j: &J, cells: &[Cell]) -> R<Self> {
        check(
            j,
            "by from to dur_s delay_s curve stagger_s stagger order seed mask",
        )?;
        let key = if j["by"] == J::Null {
            "char"
        } else {
            j["by"].s()?
        };
        let by = match key {
            "char" => 0,
            "word" => 1,
            "line" => 2,
            _ => return fail("by expects char, word or line"),
        };
        let mut boxes = Vec::<Rect>::new();
        let mut last = vec![];
        let mut shifts = vec![];
        for (i, c) in cells.iter().enumerate() {
            let id = [i, c.word, c.line][by];
            if id == boxes.len() {
                boxes.push(c.rect);
                shifts.push((c.shift, c.shift));
                last.push(c.index + 1)
            } else {
                boxes[id] = union(boxes[id], c.rect);
                shifts[id].1 = c.shift;
                last[id] = c.index + 1
            }
        }
        let n = boxes.len();
        let mut order: Vec<_> = (0..n).collect();
        let mode = if j["order"] == J::Null {
            "forward"
        } else {
            j["order"].s()?
        };
        match mode {
            "forward" => {}
            "backward" => order.reverse(),
            "center" => order.sort_by_key(|&k| (2 * k + 1).abs_diff(n)),
            "random" => {
                let mut seed = j["seed"]
                    .u()
                    .map_err(|_| "order random requires unsigned seed")?
                    as u32;
                for k in (1..n).rev() {
                    order.swap(k, (random(&mut seed) * (k + 1) as f64) as usize);
                }
            }
            _ => return fail("order expects forward, backward, center or random"),
        }
        let dur = seconds(j, "dur_s", 0.35)?;
        let delay = seconds(j, "delay_s", 0.)?;
        let stagger = seconds(j, "stagger_s", 0.)?;
        let cadence = if j["stagger"] == J::Null {
            "uniform"
        } else {
            j["stagger"].s()?
        };
        if !matches!(cadence, "uniform" | "cluster_index") {
            return fail("stagger expects uniform or cluster_index");
        }
        let mut units: Vec<_> = boxes
            .iter()
            .zip(shifts)
            .map(|([x, y, r, b], (first, last))| Unit {
                pivot: [(x + r) * 0.5, (y + b) * 0.5],
                shift: [(first[0] + last[0]) * 0.5, first[1] + 0.5],
                delay: 0.,
            })
            .collect();
        let mut end: f64 = 0.;
        for (i, k) in order.into_iter().enumerate() {
            let step = if cadence == "cluster_index" {
                last[i]
            } else {
                i
            };
            units[k].delay = delay + step as f64 * stagger;
            end = end.max(units[k].delay + dur);
        }
        let clip = match &j["mask"] {
            J::Null => false,
            J::Str(s) if s == "line" => true,
            _ => return fail("mask expects line"),
        };
        let facts = obj([
            ("by", st(key)),
            ("order", st(mode)),
            ("units", num(n)),
            ("stagger_s", J::Num(stagger)),
            ("delay_s", J::Num(delay)),
            ("dur_s", J::Num(dur)),
            ("span_s", J::Num(end)),
            ("stagger", st(cadence)),
        ]);
        Ok(Self {
            units,
            by,
            from: Pose::parse(&j["from"])?,
            to: Pose::parse(&j["to"])?,
            dur,
            curve: Curve::parse(&j["curve"])?,
            clip,
            end,
            facts,
        })
    }
    fn unit(&self, i: usize, c: &Cell, t: f64) -> (&Unit, f64) {
        let u = &self.units[[i, c.word, c.line][self.by]];
        let k = self.curve.at(fraction(t - u.delay, self.dur), self.dur);
        (u, k)
    }
    fn apply(&self, p: &mut Placement<'_>, i: usize, c: &Cell, t: f64, spacing: Spacing) {
        let (u, k) = self.unit(i, c, t);
        let (a, b) = (&self.from, &self.to);
        let [x, y] = [
            u.pivot[0] + u.shift[0] * spacing.tracking,
            u.pivot[1] + u.shift[1] * spacing.pitch,
        ];
        let (sn, cs) = mix(a.rotate, b.rotate, k).to_radians().sin_cos();
        let sx = mix(a.scale[0], b.scale[0], k);
        let sy = mix(a.scale[1], b.scale[1], k);
        let m = Affine {
            a: cs * sx,
            b: sn * sx,
            c: -sn * sy,
            d: cs * sy,
            e: x + mix(a.offset[0], b.offset[0], k) - cs * sx * x + sn * sy * y,
            f: y + mix(a.offset[1], b.offset[1], k) - sn * sx * x - cs * sy * y,
        };
        p.m = p.m.then(m);
        p.opacity *= mix(a.opacity, b.opacity, k).clamp(0., 1.);
        p.blur += mix(a.blur, b.blur, k).max(0.);
        p.clip |= self.clip;
        if a.color.is_some() || b.color.is_some() {
            let (a, b) = (a.color.unwrap_or(p.color), b.color.unwrap_or(p.color));
            p.color = std::array::from_fn(|i| mix(a[i] as f64, b[i] as f64, k).round() as u8);
        }
    }
}

struct Counter {
    from: f64,
    to: f64,
    dur: f64,
    curve: Curve,
    decimals: usize,
    comma: bool,
    start: usize,
    slots: usize,
}
impl Counter {
    fn parse(j: &J, text: &mut String) -> R<Self> {
        check(j, "from to format dur_s curve")?;
        let fmt = if j["format"] == J::Null {
            "{}"
        } else {
            j["format"].s()?
        };
        let (prefix, rest) = fmt
            .split_once('{')
            .ok_or("counter.format needs {} or {:.2}")?;
        let (spec, suffix) = rest
            .split_once('}')
            .ok_or("counter.format has no closing brace")?;
        if prefix.contains('}') || suffix.contains(['{', '}']) {
            return fail("counter.format needs one placeholder");
        }
        let spec = spec.strip_prefix(':').unwrap_or(spec);
        let comma = spec.starts_with(',');
        let spec = spec.strip_prefix(',').unwrap_or(spec);
        let decimals = if spec.is_empty() {
            0
        } else {
            spec.strip_prefix('.')
                .and_then(|s| s.trim_end_matches('f').parse::<usize>().ok())
                .filter(|&n| n <= 6)
                .ok_or("counter.format precision must be .0 through .6")?
        };
        text.push_str(prefix);
        let chars: Vec<_> = text.chars().collect();
        let mut out = Self {
            from: j["from"].opt_f(0.)?,
            to: j["to"].f()?,
            dur: seconds(j, "dur_s", 1.)?,
            curve: Curve::parse(&j["curve"])?,
            decimals,
            comma,
            start: layout::clusters(&chars, 0, chars.len()).len(),
            slots: 0,
        };
        if out.from.abs().max(out.to.abs()) > 1e15 {
            return fail("counter endpoints must be within +/-1e15");
        }
        let a = out.number(out.from);
        let b = out.number(out.to);
        let longest = if a.len() > b.len() { &a } else { &b };
        out.slots = longest.len();
        text.push_str(longest);
        text.push_str(suffix);
        Ok(out)
    }
    fn number(&self, x: f64) -> String {
        let mut s = format!("{:.*}", self.decimals, x);
        if self.comma {
            let mut pos = s.find('.').unwrap_or(s.len());
            let sign = usize::from(s.starts_with('-'));
            while pos > sign + 3 {
                pos -= 3;
                s.insert(pos, ',');
            }
        }
        s
    }
    fn value(&self, t: f64) -> String {
        let k = self.curve.at(fraction(t, self.dur), self.dur).clamp(0., 1.);
        let n = self.number(if k == 1. {
            self.to
        } else {
            mix(self.from, self.to, k)
        });
        format!("{n:>width$}", width = self.slots)
    }
}
struct Scramble {
    dur: f64,
    alphabet: Vec<String>,
    seed: u32,
}
impl Scramble {
    fn parse(j: &J) -> R<Self> {
        check(j, "dur_s charset seed")?;
        let chars: Vec<_> = (if j["charset"] == J::Null {
            "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789"
        } else {
            j["charset"].s()?
        })
        .chars()
        .collect();
        if chars.is_empty() || chars.len() > 256 || chars.iter().any(|c| c.is_whitespace()) {
            return fail("scramble.charset needs 1..256 non-space chars");
        }
        let starts = layout::clusters(&chars, 0, chars.len());
        let alphabet = starts
            .iter()
            .enumerate()
            .map(|(i, &a)| {
                chars[a..starts.get(i + 1).copied().unwrap_or(chars.len())]
                    .iter()
                    .collect()
            })
            .collect();
        Ok(Self {
            dur: seconds(j, "dur_s", 0.6)?,
            alphabet,
            seed: j["seed"]
                .u()
                .map_err(|_| "scramble requires unsigned seed")? as u32,
        })
    }
}

struct Decoration {
    bands: Vec<(Rect, [f64; 3])>,
    underline: bool,
    color: Color,
    dur: f64,
    delay: f64,
}
impl Decoration {
    fn parse(j: &J, underline: bool, cells: &[Cell], text: &str, em: f64, color: Color) -> R<Self> {
        check(j, "range color dur_s delay_s")?;
        let chars: Vec<_> = text.chars().collect();
        let starts = layout::clusters(&chars, 0, chars.len());
        let (start, end) = match &j["range"] {
            J::Str(s) if !s.is_empty() => {
                let byte = text
                    .find(s)
                    .ok_or("range substring does not occur in text")?;
                let first = text[..byte].chars().count();
                let last = first + s.chars().count();
                (
                    starts.partition_point(|&i| i <= first) - 1,
                    starts.partition_point(|&i| i < last),
                )
            }
            J::Arr(v) if v.len() == 2 => (v[0].u()?, v[1].u()?),
            J::Null => (0, starts.len()),
            _ => return fail("range expects a substring or [first, end) cluster indices"),
        };
        if start >= end || end > starts.len() {
            return fail("range outside text");
        }
        let mut bands = Vec::new();
        for line in cells.chunk_by(|a, b| a.line == b.line) {
            let mut subset = line.iter().filter(|c| (start..end).contains(&c.index));
            if let Some(first) = subset.next() {
                let mut band = first.rect;
                let mut last = first;
                for c in subset {
                    band = union(band, c.rect);
                    last = c;
                }
                if underline {
                    band[1] = band[3] - 0.07 * em
                }
                bands.push((band, [first.shift[0], last.shift[0], first.shift[1]]));
            }
        }
        let default = if underline { color } else { [255, 211, 68] };
        Ok(Self {
            bands,
            underline,
            color: rgb(&j["color"], default, "color")?,
            dur: seconds(j, "dur_s", 0.)?,
            delay: seconds(j, "delay_s", 0.)?,
        })
    }
    fn rects(&self, t: f64, spacing: Spacing) -> impl Iterator<Item = Rect> + '_ {
        let k = fraction(t - self.delay, self.dur);
        self.bands
            .iter()
            .filter(move |_| k > 0.)
            .map(move |&([x, y, r, b], [lo, hi, row])| {
                let x = x + lo * spacing.tracking;
                let r = r + hi * spacing.tracking;
                let dy = row * spacing.pitch;
                [
                    x,
                    y + dy + if self.underline { spacing.pitch } else { 0. },
                    mix(x, r, k),
                    b + dy + spacing.pitch,
                ]
            })
    }
}

struct Placement<'a> {
    g: &'a Glyph,
    m: Affine,
    warp: Affine,
    clip: bool,
    line: [f64; 2],
    blur: f64,
    opacity: f64,
    color: Color,
}
impl Placement<'_> {
    fn bounds(&self, height: f64) -> Rect {
        let d = self.blur * height;
        let [x, y, r, b] = self.g.ink;
        let mut bounds = self.m.rect([x - d, y - d, r + d, b + d]);
        if self.clip {
            bounds[1] = bounds[1].max(self.line[0]);
            bounds[3] = bounds[3].min(self.line[1]);
        }
        if super::valid(bounds) {
            self.warp.rect(bounds)
        } else {
            bounds
        }
    }
    fn paint(&self, s: &mut Surface, m: Affine, h: f64, bounds: Rect) {
        let warped = self.warp.then(m);
        let Some(inv) = self.m.then(warped).inverse() else {
            return;
        };
        let Some(local) = warped.inverse() else {
            return;
        };
        let [l, t, r, b] = m.rect(bounds);
        let [x0, y0, x1, y1] = pixel_box(s, [l - 1., t - 1., r + 1., b + 1.]);
        let radius = 0.5 * inv.a.hypot(inv.c).max(inv.b.hypot(inv.d)).max(1.) + self.blur * h;
        for y in y0..y1 {
            for x in x0..x1 {
                let at = [x as f64 + 0.5, y as f64 + 0.5];
                if self.clip {
                    let py = local.apply(at)[1];
                    if py < self.line[0] || py >= self.line[1] {
                        continue;
                    }
                }
                let [u, v] = inv.apply(at);
                let a = self.g.coverage(u, v, radius) * self.opacity;
                if a > 0. {
                    s.over(x, y, self.color, a)
                }
            }
        }
    }
}

struct TextPath {
    points: Vec<[f64; 2]>,
    distances: Vec<f64>,
    length: f64,
    orient: bool,
}
impl TextPath {
    fn new(j: &J) -> R<Self> {
        check(j, "d start orient reverse")?;
        let mut points = super::vector::text_contour(j["d"].s()?)?;
        if super::boolean(&j["reverse"])? {
            points.reverse()
        }
        points.dedup();
        let mut distances = vec![0.];
        let mut length = 0.;
        for edge in points.windows(2) {
            length += (edge[1][0] - edge[0][0]).hypot(edge[1][1] - edge[0][1]);
            distances.push(length);
        }
        if !length.is_finite() || length <= 0. {
            return fail("text_path.d needs a nonzero curve");
        }
        Ok(Self {
            points,
            distances,
            length,
            orient: j["orient"] == J::Null || j["orient"].flag()?,
        })
    }
    // Text extending past an open endpoint follows its tangent instead of piling up.
    fn map(&self, x: f64, baseline: f64, start: f64) -> Affine {
        let s = start * self.length + x;
        let k = self
            .distances
            .partition_point(|&d| d <= s)
            .clamp(1, self.points.len() - 1);
        let [ax, ay] = self.points[k - 1];
        let [bx, by] = self.points[k];
        let (dx, dy) = (bx - ax, by - ay);
        let len = dx.hypot(dy);
        let (u, v) = (dx / len, dy / len);
        let offset = s - self.distances[k - 1];
        let (tx, ty) = (ax + offset * u, ay + offset * v);
        let (cos, sin) = if self.orient { (u, v) } else { (1., 0.) };
        Affine {
            a: cos,
            b: sin,
            c: -sin,
            d: cos,
            e: tx - x * cos + baseline * sin,
            f: ty - x * sin - baseline * cos,
        }
    }
}

#[derive(Clone, Copy)]
struct Spacing {
    tracking: f64,
    pitch: f64,
    weight: f64,
    start: f64,
}

struct Weights {
    animator: Option<usize>,
    grades: Vec<(u16, u16, Option<Atlas>)>,
}
impl Weights {
    fn new(
        st: &mut Style,
        main: &mut Atlas,
        b: &Block,
        animations: &[Animator],
        j: &J,
        raster: bool,
        field: &str,
    ) -> R<Self> {
        let base = st.weight;
        let (mut low, mut high) = (base, base);
        let mut include = |v: f64| {
            low = low.min(v.floor() as u16);
            high = high.max(v.ceil() as u16);
        };
        let mut animator = None;
        for (i, a) in animations.iter().enumerate() {
            if a.from.weight.is_some() || a.to.weight.is_some() {
                if animator.replace(i).is_some() {
                    return fail("only one animator may control weight");
                }
                for w in [a.from.weight, a.to.weight].into_iter().flatten() {
                    include(w)
                }
            }
        }
        for k in j["weight"]["keys"].list()? {
            include(k["v"].f()?)
        }
        let mut levels = vec![base, low, high];
        levels.extend((100..=1000).step_by(100).filter(|&v| v > low && v < high));
        levels.sort_unstable();
        levels.dedup();
        let mut grades = vec![];
        for level in levels {
            st.weight = level;
            let selected = if level == base {
                b.m.weight
            } else {
                text_run("A", &st.font(b.px), false)?.m.weight
            };
            let extra = if selected == b.m.weight {
                None
            } else {
                let mut alt = Atlas {
                    budget: main.budget,
                    bytes: main.bytes,
                    ..Default::default()
                };
                for key in main.glyphs.keys() {
                    alt.add(key, st, b.px, raster)?
                }
                main.bytes = alt.bytes;
                Some(alt)
            };
            grades.push((level, selected, extra));
        }
        st.weight = base;
        let bank = Self { animator, grades };
        if low != high {
            crate::system::adjusted(
                &format!("{field}.weight"),
                nums([low as f64, high as f64]),
                bank.facts(),
                "weight_steps",
            );
        }
        Ok(bank)
    }
    fn get(&self, value: f64) -> (u16, Option<&Atlas>) {
        let (_, selected, alt) = self
            .grades
            .iter()
            .min_by(|a, b| ((a.0 as f64 - value).abs()).total_cmp(&(b.0 as f64 - value).abs()))
            .unwrap();
        (*selected, alt.as_ref())
    }
    fn facts(&self) -> J {
        arr(self
            .grades
            .iter()
            .map(|(given, used, _)| nums([*given as f64, *used as f64])))
    }
}

pub(super) struct Typography {
    atlas: Atlas,
    weights: Weights,
    properties: Props,
    path: Option<TextPath>,
    t0: f64,
    tracking: f64,
    em: f64,
    pitch: f64,
    widths: Vec<(f64, usize)>,
    base_weight: u16,
    cells: Vec<Cell>,
    animations: Vec<Animator>,
    counter: Option<Counter>,
    scramble: Option<Scramble>,
    decorations: Vec<Decoration>,
    rest: Rect,
    h: f64,
    ascent: f64,
    color: Color,
    facts: J,
    duration: f64,
}

fn layout_block(text: &str, style: &Style, h: f32, width: f32, tracking: f32) -> R<Block> {
    if tracking == 0. {
        return ui::fitted(text, style, h, width, h);
    }
    let mut px = style.size as f32 * h;
    for attempt in 1..=8 {
        let mut b = Block::new(text, style, px)?;
        let step = tracking * px;
        for i in layout::clusters(&b.m.chars, 0, b.m.chars.len()) {
            b.m.adv[i] += step;
        }
        b.wrap(style, width + step);
        for line in &mut b.wr.lines {
            if !line.ks.is_empty() {
                line.w -= step;
            }
        }
        b.wr.w = b.wr.lines.iter().map(|l| l.w).fold(0., f32::max);
        let [w, hh] = b.size();
        let kept = b.wr.lines.len() as f32;
        let ratio = (width / w)
            .min(h / hh)
            .min((kept / (kept + b.wr.dropped as f32)).sqrt());
        if !style.shrink || ratio >= 1. || attempt == 8 {
            return Ok(b);
        }
        px *= ratio.min(0.97);
    }
    unreachable!()
}

impl Typography {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn parse(
        j: &J,
        style: &J,
        h: usize,
        width_px: f64,
        raster: bool,
        field: &str,
        t0: f64,
        budget: usize,
    ) -> R<Self> {
        let base = ui::merged(&obj([]), style, "ui.style")?;
        let mut sj = ui::merged(&base, j, field)?;
        let mut properties = Props::default();
        for (key, lo, hi) in [
            ("tracking", -0.5, 2.),
            ("line_height", 1e-6, 1000.),
            ("weight", 1., 1000.),
        ] {
            let v = &j[key];
            properties.put(key, v)?;
            if v["keys"] != J::Null {
                for k in v["keys"].items()? {
                    super::bounded(&k["v"], 0., lo, hi).map_err(|e| format!("{key}: {e}"))?;
                }
                let first = properties.v(key, t0, 0.).clamp(lo, hi);
                sj[key] = J::Num(if key == "weight" {
                    first.round()
                } else {
                    first
                });
            }
        }
        properties.put("text_path.start", &j["text_path"]["start"])?;
        let path = if j["text_path"] == J::Null {
            None
        } else {
            Some(TextPath::new(&j["text_path"]).map_err(|e| format!("text_path: {e}"))?)
        };
        // The layer compositor owns these transforms and effects, including keyed opacity.
        for k in ["opacity", "shadow", "box"] {
            sj[k] = J::Null
        }
        sj["outline"] = J::Bool(false);
        if sj["color"]["keys"] != J::Null {
            sj["color"] = base["color"].clone()
        }
        for (k, opts) in [
            ("fit", "shrink none"),
            ("wrap", "balanced greedy none"),
            ("break", "word any"),
            ("align", "center left right"),
        ] {
            if sj[k] != J::Null {
                super::choice(&sj[k], opts).map_err(|e| format!("{k}: {e}"))?;
            }
        }
        let mut stl = Style::parse(&sj, Use::Text)?;
        let tracking = if j["tracking"]["keys"] != J::Null {
            sj["tracking"].f()?
        } else {
            j["tracking"].opt_f(0.)?
        };
        if !(1..=1000).contains(&sj["weight"].opt_u(700)?)
            || !(-0.5..=2.).contains(&tracking)
            || stl.size <= 0.
            || stl.size * h as f64 > 1024.
            || stl.max_width <= 0.
            || stl.max_width > 1000.
            || stl.max_lines == Some(0)
            || stl.line_height.is_some_and(|l| l <= 0. || l > 1000.)
        {
            return fail(
                "text expects weight 1..1000, tracking -0.5..2, em (0,1024] px, positive max_width and line_height <=1000, max_lines >=1",
            );
        }
        let mut text = j["text"].s()?.to_owned();
        let counter = if j["counter"] != J::Null {
            Some(Counter::parse(&j["counter"], &mut text).map_err(|e| format!("counter: {e}"))?)
        } else {
            None
        };
        let scramble = if j["scramble"] != J::Null {
            Some(Scramble::parse(&j["scramble"]).map_err(|e| format!("scramble: {e}"))?)
        } else {
            None
        };
        if counter.is_some() && scramble.is_some() {
            return fail("text takes counter or scramble, not both");
        }
        let count = text.chars().count();
        if count > 4096 || j["animate"].list()?.len() > 16 || text.contains('\0') {
            return fail("text supports up to 4096 chars without NUL and 16 animators");
        }
        if crate::text::backend() == "boxes" && count as f64 * (stl.size * h as f64).powi(2) > 64e6
        {
            return fail("placeholder font text exceeds 64M em pixels");
        }
        let width = (stl.max_width * width_px) as f32;
        let b = layout_block(&text, &stl, h as f32, width, tracking as f32)?;
        let facts = b.facts(&text);
        ui::notes(field, &text, &facts, &stl, h as f32);
        let h = h as f64;
        let [w, hh] = b.size().map(|v| v as f64 / h);
        let rest = [-w * 0.5, -hh * 0.5, w * 0.5, hh * 0.5];
        let mut atlas = Atlas {
            budget,
            ..Default::default()
        };
        let mut cells: Vec<Cell> = vec![];
        let mut word = 0;
        let mut line = 0;
        let mut widths = vec![];
        for (n, l) in b.wr.lines.iter().enumerate() {
            let spaces = l.ks.len().saturating_sub(1);
            widths.push((l.w as f64, spaces));
            let x = b.line_x(l, 0., stl.align.unwrap_or(0.5)) as f64 / h + rest[0];
            let y = rest[1] + n as f64 * b.pitch as f64 / h;
            let mut start = true;
            let first = cells.len();
            for (k, &a) in l.ks.iter().enumerate() {
                if layout::space(b.m.chars[a]) {
                    start = true;
                    continue;
                }
                let end = l.ks.get(k + 1).copied().unwrap_or(l.end);
                let key: String = b.m.chars[a..end].iter().collect();
                atlas.add(&key, &stl, b.px, raster)?;
                if start && !cells.is_empty() {
                    word += 1
                }
                start = false;
                let left = x + l.xs[k] as f64 / h;
                let advance = b.m.adv[a..end].iter().sum::<f32>() - tracking as f32 * b.px;
                let rect = [left, y, left + advance as f64 / h, y + b.pitch as f64 / h];
                cells.push(Cell {
                    key,
                    index: l.k0 + k,
                    line,
                    word,
                    rect,
                    shift: [
                        k as f64 - stl.align.unwrap_or(0.5) as f64 * spaces as f64,
                        n as f64 - 0.5 * b.wr.lines.len() as f64,
                    ],
                });
            }
            if cells.len() > first {
                line += 1
            }
        }
        if counter.is_some() {
            for c in "0123456789,.-".chars() {
                atlas.add(&c.to_string(), &stl, b.px, raster)?
            }
        }
        if let Some(s) = &scramble {
            for c in &s.alphabet {
                atlas.add(c, &stl, b.px, raster)?
            }
        }
        let animations = j["animate"]
            .list()?
            .iter()
            .enumerate()
            .map(|(n, a)| {
                Animator::parse(a, &cells).map_err(|e| format!("animate.{n}: {e}").into())
            })
            .collect::<R<Vec<_>>>()?;
        let weights = Weights::new(&mut stl, &mut atlas, &b, &animations, j, raster, field)?;
        let mut decorations = vec![];
        for k in ["highlight", "underline"] {
            if j[k] != J::Null {
                decorations.push(
                    Decoration::parse(
                        &j[k],
                        k == "underline",
                        &cells,
                        &text,
                        b.px as f64 / h,
                        stl.color,
                    )
                    .map_err(|e| format!("{k}: {e}"))?,
                );
            }
        }
        let duration = animations
            .iter()
            .map(|a| a.end)
            .chain(decorations.iter().map(|d| d.delay + d.dur))
            .chain(counter.iter().map(|c| c.dur))
            .chain(scramble.iter().map(|s| s.dur))
            .fold((properties.end() - t0).max(0.), f64::max);
        let report = obj([
            ("clusters", num(cells.len())),
            ("px", J::Num(b.px as f64)),
            ("weight", num(b.m.weight as usize)),
            ("weight_steps", weights.facts()),
            (
                "path_length_h",
                path.as_ref().map_or(J::Null, |p| J::Num(p.length)),
            ),
            ("lines", num(b.wr.lines.len())),
            ("dropped", num(facts.dropped)),
            ("missing", st(&facts.missing)),
            (
                "line_widths_px",
                nums(b.wr.lines.iter().map(|l| l.w as f64)),
            ),
            ("stagger", arr(animations.iter().map(|a| a.facts.clone()))),
        ]);
        Ok(Self {
            atlas,
            weights,
            properties,
            path,
            t0,
            tracking,
            em: b.px as f64 / h,
            pitch: b.pitch as f64 / h,
            widths,
            base_weight: stl.weight,
            cells,
            animations,
            decorations,
            scramble,
            counter,
            h,
            ascent: b.m.ascent as f64 / h,
            rest,
            color: stl.color,
            facts: report,
            duration,
        })
    }
    pub(super) fn duration(&self) -> f64 {
        self.duration
    }
    pub(super) fn facts(&self) -> J {
        self.facts.clone()
    }
    pub(super) fn rest(&self) -> Rect {
        self.rest
    }
    pub(super) fn bytes(&self) -> usize {
        self.atlas.bytes
            + self.path.as_ref().map_or(0, |p| {
                p.points.capacity() * size_of::<[f64; 2]>()
                    + p.distances.capacity() * size_of::<f64>()
            })
    }
    fn spacing_at(&self, t: f64) -> Spacing {
        let time = self.t0 + t;
        let tracking = self
            .properties
            .v("tracking", time, self.tracking)
            .clamp(-0.5, 2.);
        let pitch = if self.properties.0.contains_key("line_height") {
            self.properties
                .v("line_height", time, 1.)
                .clamp(1e-6, 1000.)
                * self.em
                - self.pitch
        } else {
            0.
        };
        Spacing {
            tracking: (tracking - self.tracking) * self.em,
            pitch,
            weight: self
                .properties
                .v("weight", time, self.base_weight as f64)
                .clamp(1., 1000.),
            start: self.properties.v("text_path.start", time, 0.5),
        }
    }
    pub(super) fn spacing(&self, t: f64) -> J {
        let s = self.spacing_at(t);
        let em = self.em.max(f64::MIN_POSITIVE);
        arr([
            J::Num(self.tracking + s.tracking / em),
            J::Num((self.pitch + s.pitch) / em),
            J::Num(s.weight),
            num(self.weights.get(s.weight).0 as usize),
            nums(
                self.widths
                    .iter()
                    .map(|&(width, spaces)| width + s.tracking * self.h * spaces as f64),
            ),
            if self.path.is_some() {
                J::Num(s.start)
            } else {
                J::Null
            },
        ])
    }
    fn warp(&self, x: f64, spacing: Spacing) -> Affine {
        self.path.as_ref().map_or_else(Affine::identity, |path| {
            path.map(
                x,
                self.ascent - (self.pitch + spacing.pitch) * 0.5,
                spacing.start,
            )
        })
    }
    fn visit(
        &self,
        t: f64,
        spacing: Spacing,
        color: Option<Color>,
        mut emit: impl FnMut(Placement<'_>, Rect),
    ) {
        let value = self.counter.as_ref().map(|c| c.value(t));
        let mut seed = self
            .scramble
            .as_ref()
            .map_or(0, |s| s.seed.wrapping_add((t * 24.).floor() as u32));
        for (i, c) in self.cells.iter().enumerate() {
            let mut key = c.key.as_str();
            if let (Some(counter), Some(value)) = (&self.counter, &value)
                && let Some(k) = c.index.checked_sub(counter.start)
                && k < counter.slots
            {
                key = &value[k..k + 1];
                if key == " " {
                    continue;
                }
            }
            if let Some(s) = &self.scramble
                && i as f64 >= fraction(t, s.dur) * self.cells.len() as f64
            {
                key = &s.alphabet[(random(&mut seed) * s.alphabet.len() as f64) as usize];
            }
            let weight = if let Some(k) = self.weights.animator {
                let a = &self.animations[k];
                let (_, u) = a.unit(i, c, t);
                mix(
                    a.from.weight.unwrap_or(spacing.weight),
                    a.to.weight.unwrap_or(spacing.weight),
                    u,
                )
            } else {
                spacing.weight
            };
            let bank = self.weights.get(weight).1.unwrap_or(&self.atlas);
            let g = &bank.glyphs[key];
            if g.ink[2] <= g.ink[0] || g.ink[3] <= g.ink[1] {
                continue;
            }
            let [x, y, r, b] = c.rect;
            let dx = spacing.tracking * c.shift[0];
            let dy = spacing.pitch * c.shift[1];
            let mut p = Placement {
                g,
                warp: self.warp((x + r) * 0.5 + dx, spacing),
                m: Affine {
                    a: 1. / self.h,
                    b: 0.,
                    c: 0.,
                    d: 1. / self.h,
                    e: x + dx,
                    f: y + dy + self.ascent - g.baseline / self.h,
                },
                opacity: 1.,
                blur: 0.,
                color: color.unwrap_or(self.color),
                clip: false,
                line: [y + dy, b + dy + spacing.pitch],
            };
            for a in &self.animations {
                a.apply(&mut p, i, c, t, spacing)
            }
            if p.opacity > 0. && p.m.inverse().is_some() {
                let bounds = p.bounds(self.h);
                if bounds[2] > bounds[0] && bounds[3] > bounds[1] {
                    emit(p, bounds)
                }
            }
        }
    }
    fn bands(&self, t: f64, spacing: Spacing, mut emit: impl FnMut(Rect, Affine, Color)) {
        for d in &self.decorations {
            for [x, y, r, b] in d.rects(t, spacing) {
                if r <= x {
                    continue;
                }
                let n = if self.path.is_some() {
                    ((r - x) * self.h / 2.).ceil().clamp(1., 1024.) as usize
                } else {
                    1
                };
                let step = (r - x) / n as f64;
                for i in 0..n {
                    let x0 = x + step * i as f64;
                    emit(
                        [x0, y, x0 + step, b],
                        self.warp(x0 + step * 0.5, spacing),
                        d.color,
                    )
                }
            }
        }
    }
    pub(super) fn bounds(&self, t: f64) -> Rect {
        let spacing = self.spacing_at(t);
        let mut out = None;
        self.bands(t, spacing, |b, m, _| {
            let b = m.rect(b);
            out = Some(out.map_or(b, |a| union(a, b)));
        });
        self.visit(t, spacing, None, |_, b| {
            out = Some(out.map_or(b, |a| union(a, b)))
        });
        out.unwrap_or_default()
    }
    pub(super) fn paint(&self, s: &mut Surface, m: Affine, t: f64, color: Option<Color>) {
        let spacing = self.spacing_at(t);
        self.bands(t, spacing, |rect, warp, c| {
            let m = warp.then(m);
            let Some(inv) = m.inverse() else { return };
            let [x0, y0, x1, y1] = pixel_box(s, m.rect(rect));
            let scale = m.a.hypot(m.b).min(m.c.hypot(m.d));
            for y in y0..y1 {
                for x in x0..x1 {
                    let [u, v] = inv.apply([x as f64 + 0.5, y as f64 + 0.5]);
                    let dist = (u - rect[0])
                        .min(rect[2] - u)
                        .min(v - rect[1])
                        .min(rect[3] - v);
                    let a = (0.5 + dist * scale).clamp(0., 1.);
                    if a > 0. {
                        s.over(x, y, c, a)
                    }
                }
            }
        });
        self.visit(t, spacing, color, |p, b| {
            if !p.g.area.is_empty() {
                p.paint(s, m, self.h, b)
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(j: &str, raster: bool) -> R<Typography> {
        Typography::parse(
            &parse(j.as_bytes())?,
            &obj([]),
            480,
            840.,
            raster,
            "ui.layers.0",
            0.,
            crate::system::mem_budget_bytes(),
        )
    }
    #[test]
    fn spacing_and_path_follow_outgoing_time_keys() -> R<()> {
        let j = r#"{"text":"AB\nCD","tracking":{"keys":[{"t":2,"v":0},{"t":3,"v":0.2}]},"line_height":{"keys":[{"t":2,"v":1},{"t":3,"v":1.5}]},"weight":{"keys":[{"t":2,"v":400},{"t":3,"v":700}]}}"#;
        let spec = parse(j.as_bytes())?;
        let label = Typography::parse(
            &spec,
            &obj([]),
            480,
            840.,
            false,
            "ui.layers.0",
            2.,
            crate::system::mem_budget_bytes(),
        )?;
        let half = label.spacing(0.5);
        let v = half.items()?;
        assert!((v[0].f()? - 0.1).abs() < 1e-8);
        assert!((v[1].f()? - 1.25).abs() < 1e-8);
        assert_eq!(v[2], num(550));
        assert_eq!(label.duration(), 1.);
        assert_eq!(label.facts()["weight_steps"].items()?.len(), 4);
        let a = label.spacing(0.);
        let dw = v[4].items()?[0].f()? - a.items()?[4].items()?[0].f()?;
        assert!((dw - label.facts()["px"].f()? * 0.1).abs() < 1e-7);
        let path = r#"{"text":"AB","text_path":{"d":"M-0.25 0L0.25 0","start":{"keys":[{"t":0,"v":0.25},{"t":1,"v":0.75}]}}}"#;
        let dry = text(path, false)?;
        let wet = text(path, true)?;
        assert!((dry.bounds(1.)[0] - dry.bounds(0.)[0] - 0.25).abs() < 1e-8);
        assert_eq!(dry.bounds(1.), wet.bounds(1.));
        let mut s = Surface::new([0., 0., 480., 480.], 480, 480);
        wet.paint(
            &mut s,
            Affine {
                a: 480.,
                d: 480.,
                e: 240.,
                f: 240.,
                ..Default::default()
            },
            1.,
            None,
        );
        let mut count = 0;
        s.each(|x, _, p| {
            if p[3] > 0. {
                assert!(x > 240);
                count += 1
            }
        });
        assert!(count > 0);
        let curved = text(
            r#"{"text":"가나다","text_path":{"d":"M-0.2 0Q0 -0.2 0.2 0","reverse":true},"animate":[{"from":{"weight":100},"to":{"weight":500}}]}"#,
            false,
        )?;
        assert!(curved.facts()["path_length_h"].f()? > 0.4);
        assert!(super::super::valid(curved.bounds(0.15)));
        assert!(
            text(
                r#"{"text":"a","text_path":{"d":"M0 0L1 0M2 0L3 0"}}"#,
                false
            )
            .is_err()
        );
        Ok(())
    }
    #[test]
    fn measurements_follow_animated_ink() -> R<()> {
        let source = r#"{"text":"래치 vs 플립플롭","animate":[{"by":"word","from":{"offset":[0,0.03],"opacity":0},"dur_s":0.35,"stagger_s":0.06,"mask":"line"}]}"#;
        let dry = text(source, false)?;
        let wet = text(source, true)?;
        assert_eq!(dry.bounds(0.), [0.; 4]);
        assert_eq!(dry.facts()["stagger"].items()?[0]["units"], num(3));
        assert_eq!(dry.facts()["clusters"], num(8));
        assert!((dry.duration() - 0.47).abs() < 1e-9);
        for t in [0., 0.03, 0.1, 0.47, 1.] {
            assert_eq!(dry.bounds(t), wet.bounds(t));
        }
        assert!(dry.bounds(0.03)[2] < dry.bounds(0.47)[2]);
        let label = text(
            r#"{"text":"Á B\nC","tracking":0.05,"animate":[{"by":"char","stagger_s":0.2,"order":"center","from":{"scale":0}}],"highlight":{"range":"Á"},"underline":{"range":[2,5]}}"#,
            true,
        )?;
        assert_eq!(label.cells.len(), 3);
        assert_eq!(label.decorations[1].bands.len(), 2);
        assert_eq!(label.animations[0].units[1].delay, 0.);
        let g = &label.atlas.glyphs["B"];
        assert!(g.area.last().is_some_and(|&a| a > 0.));
        let mut coverage = 0.;
        for y in 0..g.h {
            for x in 0..g.w {
                coverage += g.coverage(x as f64 + 0.5, y as f64 + 0.5, 0.5)
            }
        }
        assert!((coverage - g.area.last().unwrap()).abs() < 1e-6);
        Ok(())
    }
    #[test]
    fn substitutions_use_prepared_glyphs_and_fixed_slots() -> R<()> {
        let j = r#"{"text":"","counter":{"from":-5,"to":1234.5,"dur_s":1,"format":"{:,.1}%"}}"#;
        let label = text(j, true)?;
        let counter = label.counter.as_ref().unwrap();
        assert_eq!(counter.value(0.), "   -5.0");
        assert_eq!(counter.value(1.), "1,234.5");
        assert_eq!(label.bounds(0.)[2], label.bounds(1.)[2]);
        let s = text(
            r#"{"text":"ABCD","scramble":{"charset":"12","seed":7,"dur_s":1}}"#,
            false,
        )?;
        assert_eq!(s.bounds(0.2), s.bounds(0.2));
        assert_eq!(s.bounds(1.), text(r#"{"text":"ABCD"}"#, false)?.bounds(1.));
        for bad in [
            r#"{"text":"abc","animate":[{"order":"random"}]}"#,
            r#"{"text":"abc","highlight":{"range":"not present"}}"#,
            r#"{"text":"","counter":{"to":1,"format":"{:.999999999}"}}"#,
            r#"{"text":"abc","scramble":{"seed":1,"charset":""}}"#,
            r#"{"text":"abc","animate":[{"from":{"opactiy":0}}]}"#,
        ] {
            assert!(text(bad, false).is_err(), "{bad}")
        }
        Ok(())
    }
}
