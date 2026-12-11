//! Pure layout: clusters, break opportunities, wrapping, row/column boxes, subtitle timing and the
//! SRT/VTT text forms. No font access: widths come in as numbers (px).

/// Characters drawn on the previous base: combining marks, Hangul jamo V/T, variation selectors.
fn joins(c: char) -> bool {
    matches!(c as u32, 0x300..=0x36F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF
        | 0xFE20..=0xFE2F | 0x1160..=0x11FF | 0xD7B0..=0xD7FF | 0xFE00..=0xFE0F | 0xE0100..=0xE01EF)
}

/// Start char index of every cluster of `chars[a..b]` (a base plus the marks after it; ZWJ takes the
/// next char too).
pub(super) fn clusters(chars: &[char], a: usize, b: usize) -> Vec<usize> {
    let mut starts = vec![];
    let mut i = a;
    while i < b {
        starts.push(i);
        i += 1;
        while i < b {
            match chars[i] {
                '\u{200D}' => i = (i + 2).min(b),
                c if joins(c) => i += 1,
                _ => break,
            }
        }
    }
    starts
}

/// Ideographs and kana: `word` breaks fall between two of them.
fn ideograph(c: char) -> bool {
    matches!(c as u32, 0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0xFF66..=0xFF9F)
}

/// Hangul or CJK: the line reads at the `cjk` rate.
pub(super) fn cjk(mut text: impl Iterator<Item = char>) -> bool {
    text.any(|c| {
        ideograph(c)
            || matches!(c as u32, 0xAC00..=0xD7A3 | 0x1100..=0x11FF | 0x3130..=0x318F | 0xA960..=0xA97F | 0xD7B0..=0xD7FF)
    })
}

/// Scripts drawn unshaped, left to right (no GSUB/GPOS, no bidi on this path).
const SHAPED: [(u32, u32, &str); 16] = [
    (0x0590, 0x05FF, "hebrew"),
    (0x0600, 0x06FF, "arabic"),
    (0x0700, 0x074F, "syriac"),
    (0x0750, 0x077F, "arabic"),
    (0x0780, 0x07BF, "thaana"),
    (0x08A0, 0x08FF, "arabic"),
    (0x0900, 0x0DFF, "indic"),
    (0x0F00, 0x0FFF, "tibetan"),
    (0x1000, 0x109F, "myanmar"),
    (0x1100, 0x11FF, "hangul_jamo"),
    (0x1780, 0x17FF, "khmer"),
    (0xA960, 0xA97F, "hangul_jamo"),
    (0xD7B0, 0xD7FF, "hangul_jamo"),
    (0xFB1D, 0xFB4F, "hebrew"),
    (0xFB50, 0xFDFF, "arabic"),
    (0xFE70, 0xFEFC, "arabic"),
];
pub(super) fn needs_shaping(text: &str) -> Option<&'static str> {
    text.chars().find_map(|c| {
        SHAPED
            .iter()
            .find(|(a, b, _)| (*a..=*b).contains(&(c as u32)))
            .map(|s| s.2)
    })
}

pub(super) fn space(c: char) -> bool {
    c.is_whitespace() && c != '\u{a0}' && c != '\u{202f}'
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Wrap {
    Balanced,
    Greedy,
    None,
}
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Break {
    Word,
    Any,
}

/// One cluster as wrapping sees it: width px, whether it is a space, whether a line may start here.
pub(super) struct Unit {
    pub w: f32,
    pub space: bool,
    pub brk: bool,
}

/// Units of one paragraph; `starts` are its cluster starts, `widths` their advances (px).
pub(super) fn units(
    chars: &[char],
    starts: &[usize],
    widths: &[f32],
    brk: Break,
    nbb: &str,
    nba: &str,
) -> Vec<Unit> {
    let mut out: Vec<Unit> = Vec::with_capacity(starts.len());
    for (i, (&s, &w)) in starts.iter().zip(widths).enumerate() {
        let c = chars[s];
        let is_space = space(c);
        let brk = i > 0 && !is_space && {
            let p = chars[s - 1];
            let opening = match brk {
                Break::Any => true,
                Break::Word => out[i - 1].space || (ideograph(p) && ideograph(c)),
            };
            opening && !nbb.contains(c) && !nba.contains(p)
        };
        out.push(Unit {
            w,
            space: is_space,
            brk,
        });
    }
    out
}

/// Width of units `a..b` without the trailing spaces.
pub(super) fn width(u: &[Unit], a: usize, b: usize) -> f32 {
    let end = (a..b).rev().find(|&i| !u[i].space).map_or(a, |i| i + 1);
    u[a..end].iter().map(|x| x.w).sum()
}

/// First-fit lines as unit ranges. A word wider than the line splits between clusters.
pub(super) fn greedy(u: &[Unit], max: f32) -> Vec<(usize, usize)> {
    let mut lines = vec![];
    let mut s = 0;
    while s < u.len() {
        let (mut w, mut last, mut e) = (0f32, None, s);
        while e < u.len() {
            if e > s && u[e].brk {
                last = Some(e);
            }
            if !u[e].space && w + u[e].w > max && e > s {
                break;
            }
            w += u[e].w;
            e += 1;
        }
        let cut = if e == u.len() { e } else { last.unwrap_or(e) };
        lines.push((s, cut));
        s = cut;
    }
    if lines.is_empty() {
        lines.push((0, 0));
    }
    lines
}

/// Greedy line count at `max`, then the smallest width (12 halvings) that keeps that count.
pub(super) fn balanced(u: &[Unit], max: f32) -> Vec<(usize, usize)> {
    let lines = greedy(u, max);
    if lines.len() < 2 {
        return lines;
    }
    // the widest unbreakable segment: below it greedy would split a word
    let mut floor = 0f32;
    let mut seg = 0;
    for i in 1..=u.len() {
        if i == u.len() || u[i].brk {
            floor = floor.max(width(u, seg, i));
            seg = i;
        }
    }
    let (mut lo, mut hi) = (floor.min(max), max);
    if greedy(u, lo).len() <= lines.len() {
        return greedy(u, lo);
    }
    for _ in 0..12 {
        let mid = (lo + hi) / 2.;
        if greedy(u, mid).len() <= lines.len() {
            hi = mid
        } else {
            lo = mid
        }
    }
    greedy(u, hi)
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Align {
    Start,
    Center,
    End,
    Stretch,
}
impl Align {
    pub(super) fn frac(self) -> f32 {
        match self {
            Align::Start => 0.,
            Align::Center | Align::Stretch => 0.5,
            Align::End => 1.,
        }
    }
}
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Justify {
    Start,
    Center,
    End,
    Between,
}
pub(super) enum Kind {
    Text(usize),
    Row(Vec<Node>),
    Col(Vec<Node>),
    Space(f32),
}
/// A card node. Lengths are H-units; `measure`/`place` take `s` = px per H-unit and leave px in
/// `size` and `rect` ([x, y, w, h]).
pub(super) struct Node {
    pub look: usize,
    pub kind: Kind,
    pub fixed: [Option<f32>; 2],
    pub grow: f32,
    pub pad: [f32; 2],
    pub gap: f32,
    pub align: Align,
    pub justify: Justify,
    pub size: [f32; 2],
    pub rect: [f32; 4],
}
impl Node {
    /// Size inside `avail` px of width; `text(leaf, avail)` wraps a text leaf and returns its size.
    pub(super) fn measure(
        &mut self,
        avail: f32,
        s: f32,
        text: &mut dyn FnMut(usize, f32) -> [f32; 2],
    ) -> [f32; 2] {
        let pad = [self.pad[0] * s, self.pad[1] * s];
        let fixed = self.fixed.map(|v| v.map(|v| v * s));
        let inner = (fixed[0].unwrap_or(avail) - 2. * pad[0]).max(0.);
        let gap = self.gap * s;
        let solid = |n: &Node| !matches!(n.kind, Kind::Space(_));
        let content = match &mut self.kind {
            Kind::Text(i) => text(*i, inner),
            Kind::Space(v) => [*v * s; 2],
            Kind::Col(kids) => {
                let mut size = [0f32, gap * kids.len().saturating_sub(1) as f32];
                for k in kids.iter_mut() {
                    let m = k.measure(inner, s, text);
                    if solid(k) {
                        size[0] = size[0].max(m[0]);
                    }
                    size[1] += m[1];
                }
                size
            }
            Kind::Row(kids) => {
                let gaps = gap * kids.len().saturating_sub(1) as f32;
                let mut sum: f32 = kids.iter_mut().map(|k| k.measure(inner, s, text)[0]).sum();
                if sum + gaps > inner {
                    let flex = |n: &Node| n.fixed[0].is_none() && solid(n);
                    let rigid: f32 = kids.iter().filter(|n| !flex(n)).map(|n| n.size[0]).sum();
                    let weight: f32 = kids
                        .iter()
                        .filter(|n| flex(n))
                        .map(|n| n.grow.max(1.))
                        .sum();
                    let free = (inner - gaps - rigid).max(0.);
                    for k in kids.iter_mut().filter(|n| flex(n)) {
                        let share = free * k.grow.max(1.) / weight;
                        k.measure(share, s, text);
                    }
                    sum = kids.iter().map(|n| n.size[0]).sum();
                }
                let high = kids.iter().filter(|n| solid(n)).map(|n| n.size[1]);
                [sum + gaps, high.fold(0., f32::max)]
            }
        };
        self.size = [
            fixed[0].unwrap_or(content[0] + 2. * pad[0]),
            fixed[1].unwrap_or(content[1] + 2. * pad[1]),
        ];
        self.size
    }
    /// Places this node at `x, y` with size `w, h` (px) and its children inside.
    pub(super) fn place(&mut self, x: f32, y: f32, w: f32, h: f32, s: f32) {
        self.rect = [x, y, w, h];
        let pad = [self.pad[0] * s, self.pad[1] * s];
        let gap = self.gap * s;
        let (align, justify) = (self.align, self.justify);
        let (axis, kids) = match &mut self.kind {
            Kind::Row(k) => (0, k),
            Kind::Col(k) => (1, k),
            Kind::Text(_) | Kind::Space(_) => return,
        };
        let cross = 1 - axis;
        let inner = [w - 2. * pad[0], h - 2. * pad[1]];
        let origin = [x + pad[0], y + pad[1]];
        let n = kids.len();
        let mut main: Vec<f32> = kids.iter().map(|k| k.size[axis]).collect();
        let mut left = inner[axis] - main.iter().sum::<f32>() - gap * n.saturating_sub(1) as f32;
        let grow: f32 = kids.iter().map(|k| k.grow).sum();
        if left > 0. && grow > 0. {
            for (m, k) in main.iter_mut().zip(kids.iter()) {
                *m += left * k.grow / grow;
            }
            left = 0.;
        }
        let (mut pos, step) = match justify {
            Justify::Start => (0., gap),
            Justify::Center => (left / 2., gap),
            Justify::End => (left, gap),
            Justify::Between if n > 1 => (0., gap + left.max(0.) / (n - 1) as f32),
            Justify::Between => (left / 2., gap),
        };
        for (k, m) in kids.iter_mut().zip(main) {
            let c = if align == Align::Stretch {
                inner[cross]
            } else {
                k.size[cross]
            };
            let mut at = [0f32; 2];
            let mut size = [0f32; 2];
            at[axis] = origin[axis] + pos;
            at[cross] = origin[cross] + (inner[cross] - c) * align.frac();
            size[axis] = m;
            size[cross] = c;
            k.place(at[0], at[1], size[0], size[1], s);
            pos += m + step;
        }
    }
}

/// Subtitle end when the request left `t1` open: reading time at `cps`, at least 1 s, ending 2 frames
/// before the next line.
pub(super) fn read_t1(t0: f64, glyphs: usize, cps: f64, next_t0: Option<f64>, fps: f64) -> f64 {
    let t = t0 + (glyphs as f64 / cps).max(1.);
    next_t0.map_or(t, |n| t.min(n - 2. / fps)).max(t0)
}

pub(super) struct Cue {
    pub t0: f64,
    pub t1: f64,
    pub speaker: Option<String>,
    pub text: String,
}

/// `HH:MM:SS,mmm`, `HH:MM:SS.mmm` or `MM:SS.mmm` -> seconds.
fn stamp(s: &str) -> Option<f64> {
    let parts: Vec<&str> = s.trim().split(':').collect();
    if !(2..=3).contains(&parts.len()) {
        return None;
    }
    let sec: f64 = parts[parts.len() - 1].replace(',', ".").parse().ok()?;
    let mut t = sec;
    for (p, unit) in parts[..parts.len() - 1].iter().rev().zip([60., 3600.]) {
        t += p.parse::<u32>().ok()? as f64 * unit;
    }
    Some(t)
}

/// Cues of an SRT or WebVTT text. `<v Name>` gives the speaker; other tags are dropped.
pub(super) fn cues(src: &str) -> Result<Vec<Cue>, String> {
    let src = src.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let lines: Vec<&str> = src.split('\n').collect();
    let mut out = vec![];
    let mut i = 0;
    while i < lines.len() {
        if lines[i].trim().is_empty() {
            i += 1;
            continue;
        }
        let start = i;
        while i < lines.len() && !lines[i].trim().is_empty() {
            i += 1;
        }
        let block = &lines[start..i];
        if ["WEBVTT", "NOTE", "STYLE", "REGION"]
            .iter()
            .any(|k| block[0].starts_with(k))
        {
            continue;
        }
        let Some(k) = block.iter().position(|l| l.contains("-->")) else {
            return Err(format!("line {}: expected 'start --> end'", start + 1));
        };
        let (a, b) = block[k].split_once("-->").unwrap_or_default();
        let b = b.split_whitespace().next().unwrap_or("");
        let (Some(t0), Some(t1)) = (stamp(a), stamp(b)) else {
            return Err(format!(
                "line {}: expected 'HH:MM:SS,mmm --> HH:MM:SS,mmm', got '{}'",
                start + k + 1,
                block[k].trim()
            ));
        };
        let raw = block[k + 1..].join("\n");
        let speaker = raw.strip_prefix("<v").and_then(|r| {
            let r = r.split_once('>')?.0;
            r.split_once(' ').map(|(_, name)| name.trim().to_owned())
        });
        let mut text = String::new();
        let mut tag = false;
        for c in raw.chars() {
            match c {
                '<' => tag = true,
                '>' if tag => tag = false,
                c if !tag => text.push(c),
                _ => {}
            }
        }
        let text = text
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&amp;", "&");
        out.push(Cue {
            t0,
            t1,
            speaker,
            text,
        });
    }
    Ok(out)
}

fn stamp_text(t: f64, sep: char) -> String {
    let ms = (t.max(0.) * 1000.).round() as u64;
    format!(
        "{:02}:{:02}:{:02}{sep}{:03}",
        ms / 3_600_000,
        ms / 60_000 % 60,
        ms / 1000 % 60,
        ms % 1000
    )
}

/// SRT (`vtt` false) or WebVTT text of `(t0, t1, label, text)` cues, LF line ends.
pub(super) fn sidecar(cues: &[(f64, f64, Option<String>, String)], vtt: bool) -> String {
    let mut s = String::from(if vtt { "WEBVTT\n\n" } else { "" });
    for (n, (t0, t1, label, text)) in cues.iter().enumerate() {
        let sep = if vtt { '.' } else { ',' };
        if !vtt {
            s += &format!("{}\n", n + 1);
        }
        s += &format!("{} --> {}\n", stamp_text(*t0, sep), stamp_text(*t1, sep));
        match (label, vtt) {
            (Some(l), true) => s += &format!("<v {l}>{text}\n\n"),
            (Some(l), false) => s += &format!("{l}: {text}\n\n"),
            (None, _) => s += &format!("{text}\n\n"),
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    const NBB: &str = "!%),.:;?]}¢°’”…‥、。〉》」』】〕）．，：；？！～ー";
    const NBA: &str = "([{‘“〈《「『【〔（";
    /// Stand-in metrics: Hangul/CJK 1 em, other 0.55 em, space 0.3 em.
    fn adv(c: char, px: f32) -> f32 {
        if cjk(std::iter::once(c)) {
            px
        } else if c == ' ' {
            0.3 * px
        } else {
            0.55 * px
        }
    }
    fn lines(text: &str, px: f32, max: f32, wrap: Wrap, brk: Break) -> Vec<String> {
        let chars: Vec<char> = text.chars().collect();
        let starts = clusters(&chars, 0, chars.len());
        let mut ends = starts[1..].to_vec();
        ends.push(chars.len());
        let widths: Vec<f32> = starts
            .iter()
            .zip(&ends)
            .map(|(&a, &b)| chars[a..b].iter().map(|&c| adv(c, px)).sum())
            .collect();
        let u = units(&chars, &starts, &widths, brk, NBB, NBA);
        let ls = match wrap {
            Wrap::Balanced => balanced(&u, max),
            Wrap::Greedy => greedy(&u, max),
            Wrap::None => vec![(0, u.len())],
        };
        for &(a, b) in &ls {
            assert!(
                width(&u, a, b) <= max + 1e-3 || b - a == 1,
                "line wider than {max}"
            );
        }
        ls.iter()
            .map(|&(a, b)| {
                let e = if b == starts.len() {
                    chars.len()
                } else {
                    starts[b]
                };
                chars[starts[a]..e]
                    .iter()
                    .collect::<String>()
                    .trim_end()
                    .to_owned()
            })
            .collect()
    }

    #[test]
    fn long_korean_sentence_wraps_at_spaces_inside_640px() {
        // 640x360, safe 5 %: safe width 576 px; size 0.08 H = 28.8 px
        let text = "왜 여기까지 들어왔느냐! 여긴 네가 감당할 곳이 아니다, 어서 돌아가라!";
        let ls = lines(text, 28.8, 576., Wrap::Balanced, Break::Word);
        assert!(ls.len() >= 2, "{ls:?}");
        // keep-all: every line break falls at a space, so the words come back whole
        assert_eq!(ls.join(" "), text);
        assert!(ls.iter().all(|l| !l.starts_with(['!', ',', '.'])));
        // balanced: line lengths in clusters differ by little
        let n: Vec<usize> = ls.iter().map(|l| l.chars().count()).collect();
        assert!(
            n.iter().max().unwrap() - n.iter().min().unwrap() <= 4,
            "{n:?}"
        );
    }

    #[test]
    fn hangul_word_wider_than_the_line_splits_between_syllables() {
        let ls = lines(
            "가나다라마바사아자차카타파하",
            20.,
            100.,
            Wrap::Greedy,
            Break::Word,
        );
        assert_eq!(ls, ["가나다라마", "바사아자차", "카타파하"]);
        // `any` breaks between syllables without a space
        let any = lines("가나다 라마바사", 20., 100., Wrap::Greedy, Break::Any);
        assert_eq!(any, ["가나다 라", "마바사"]);
    }

    #[test]
    fn closing_punctuation_never_starts_a_line() {
        // break:any would put the full stop first; it stays with its syllable
        let ls = lines("가나다라마.", 20., 100., Wrap::Greedy, Break::Any);
        assert_eq!(ls, ["가나다라", "마."]);
        let open = lines("가나다라(마", 20., 100., Wrap::Greedy, Break::Any);
        assert_eq!(open, ["가나다라", "(마"]);
    }

    #[test]
    fn english_title_fits_on_one_line_and_balanced_evens_lines() {
        assert_eq!(
            lines("Thanks for playing", 36., 576., Wrap::Balanced, Break::Word),
            ["Thanks for playing"]
        );
        let words = "가나 다라 마바 사아 자차 카타 파하 가나";
        let g = lines(words, 20., 270., Wrap::Greedy, Break::Word);
        let b = lines(words, 20., 270., Wrap::Balanced, Break::Word);
        let spread = |l: &[String]| {
            let n: Vec<usize> = l
                .iter()
                .map(|s| s.chars().filter(|c| *c != ' ').count())
                .collect();
            n.iter().max().unwrap() - n.iter().min().unwrap()
        };
        assert_eq!(g.len(), b.len());
        assert!(spread(&g) > 2 && spread(&b) <= 2, "{g:?} {b:?}");
    }

    #[test]
    fn marks_and_jamo_stay_in_their_cluster() {
        let chars: Vec<char> = "e\u{301}\u{1100}\u{1161}a\u{200d}b".chars().collect();
        assert_eq!(clusters(&chars, 0, chars.len()), [0, 2, 4]);
        assert_eq!(needs_shaping("\u{1100}\u{1161}"), Some("hangul_jamo"));
        assert_eq!(needs_shaping("한글 abc"), None);
    }

    fn leaf(look: usize, i: usize) -> Node {
        Node {
            look,
            kind: Kind::Text(i),
            fixed: [None; 2],
            grow: 0.,
            pad: [0.035, 0.016],
            gap: 0.02,
            align: Align::Center,
            justify: Justify::Center,
            size: [0.; 2],
            rect: [0.; 4],
        }
    }

    #[test]
    fn card_with_two_buttons_side_by_side_stays_in_the_safe_area() {
        // 640x360: safe area [32, 18, 608, 342], s = 360 px per H-unit
        let s = 360f32;
        let texts = ["Thanks for playing the demo", "Try again", "Wishlist"];
        let mut row = leaf(1, 0);
        row.kind = Kind::Row(vec![leaf(2, 1), leaf(3, 2)]);
        row.pad = [0., 0.];
        row.gap = 0.04;
        let mut root = leaf(0, 0);
        root.kind = Kind::Col(vec![leaf(4, 0), row]);
        root.pad = [0., 0.];
        root.gap = 0.08;
        let px = 0.045 * s;
        let mut wrap = |i: usize, avail: f32| {
            let w: f32 = texts[i].chars().map(|c| adv(c, px)).sum();
            [w.min(avail), px * 1.3]
        };
        let size = root.measure(576., s, &mut wrap);
        assert!(size[0] <= 576. && size[1] <= 324.);
        let (x, y) = (
            32. + 0.5 * 576. - 0.5 * size[0],
            18. + 0.5 * 324. - 0.5 * size[1],
        );
        root.place(x, y, size[0], size[1], s);
        let Kind::Col(kids) = &root.kind else {
            unreachable!()
        };
        let Kind::Row(buttons) = &kids[1].kind else {
            unreachable!()
        };
        let (a, b) = (buttons[0].rect, buttons[1].rect);
        assert!(a[0] + a[2] <= b[0], "disjoint: {a:?} {b:?}");
        assert_eq!(a[1], b[1]);
        let centre = (a[0] + b[0] + b[2]) / 2.;
        assert!((centre - 320.).abs() <= 2., "{centre}");
        for r in [a, b, kids[0].rect] {
            assert!(
                r[0] >= 32. && r[0] + r[2] <= 608. && r[1] >= 18. && r[1] + r[3] <= 342.,
                "{r:?}"
            );
        }
    }

    #[test]
    fn row_wider_than_its_box_rewraps_its_children() {
        let s = 100f32;
        let mut row = leaf(0, 0);
        row.kind = Kind::Row(vec![leaf(1, 0), leaf(2, 1)]);
        row.pad = [0., 0.];
        row.gap = 0.;
        let mut asked = vec![];
        let mut wrap = |i: usize, avail: f32| {
            asked.push((i, avail));
            [avail.min(400.), 20.]
        };
        let size = row.measure(300., s, &mut wrap);
        assert!(size[0] <= 300. + 1e-3, "{size:?}");
        // second pass: each child gets half of the inner width minus its pad
        assert!(
            asked.iter().any(|&(_, a)| (a - (150. - 7.)).abs() < 1e-3),
            "{asked:?}"
        );
    }

    #[test]
    fn srt_and_vtt_timestamps_round_trip() {
        let srt = "1\r\n00:00:01,500 --> 00:00:03,250\r\n아버지: 돌아가라!\r\n\r\n2\r\n00:01:02,005 --> 01:00:00,000\r\n<i>two</i>\r\nlines\r\n";
        let c = cues(srt).unwrap();
        assert_eq!(c.len(), 2);
        assert_eq!((c[0].t0, c[0].t1), (1.5, 3.25));
        assert_eq!(c[1].t0, 62.005);
        assert_eq!(c[1].t1, 3600.);
        assert_eq!(c[1].text, "two\nlines");
        let vtt =
            "WEBVTT\n\nNOTE x\n\nid1\n00:02.000 --> 00:04.100 align:start\n<v Father>Go back</v>\n";
        let v = cues(vtt).unwrap();
        assert_eq!((v[0].t0, v[0].t1), (2., 4.1));
        assert_eq!(v[0].speaker.as_deref(), Some("Father"));
        assert_eq!(v[0].text, "Go back");
        assert!(matches!(cues("1\n00:00:01 -> 2\nx\n"), Err(e) if e.starts_with("line 1:")));
        let out = sidecar(
            &[
                (1.5, 3.25, Some("아버지".into()), "돌아가라!".into()),
                (62.005, 63., None, "x".into()),
            ],
            false,
        );
        assert_eq!(
            out,
            "1\n00:00:01,500 --> 00:00:03,250\n아버지: 돌아가라!\n\n2\n00:01:02,005 --> 00:01:03,000\nx\n\n"
        );
        let out = sidecar(&[(1.5, 3.25, Some("A".into()), "hi".into())], true);
        assert_eq!(out, "WEBVTT\n\n00:00:01.500 --> 00:00:03.250\n<v A>hi\n\n");
    }

    #[test]
    fn open_subtitle_end_follows_reading_rate() {
        // 24 clusters at 12 cps = 2 s
        assert_eq!(read_t1(1., 24, 12., None, 24.), 3.);
        // at least 1 s, and 2 frames before the next line
        assert_eq!(read_t1(1., 3, 12., None, 24.), 2.);
        assert!((read_t1(1., 24, 12., Some(2.5), 25.) - 2.42).abs() < 1e-9);
    }
}
