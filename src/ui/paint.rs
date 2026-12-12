//! Element layers (box, shadow, outline, fill) built once at parse, composited per frame onto the
//! 8-bit picture, and the contrast histograms measured while compositing.
use super::Target;
use crate::{R, fail, image::Image};
use std::sync::OnceLock;

/// Coverage of one text run (`w*h`, 0..1) with its top-left at `x, top` (frame px).
pub(super) struct Run {
    pub x: f32,
    pub top: f32,
    pub w: usize,
    pub h: usize,
    pub cov: Vec<f32>,
    pub color: [u8; 3],
}
/// Text: fill runs at `opacity`, outline (radius px, colour, opacity), shadow ([dx, dy] px, blur px,
/// colour, opacity).
pub(super) struct Ink {
    pub runs: Vec<Run>,
    pub opacity: f32,
    pub outline: Option<(f32, [u8; 3], f32)>,
    pub shadow: Option<([f32; 2], f32, [u8; 3], f32)>,
}
/// Rounded rectangle [x0, y0, x1, y1] (frame px): fill (colour, opacity), border (width px, colour, opacity).
pub(super) struct Panel {
    pub rect: [f32; 4],
    pub radius: f32,
    pub fill: Option<([u8; 3], f32)>,
    pub border: Option<(f32, [u8; 3], f32)>,
}
/// Typewriter: per line (band top y, cluster start xs, global index of its first cluster), frame px;
/// `at[k]` = s after t0 when cluster k shows, `fade` = s of its ramp.
pub(super) struct RevealIn {
    pub lines: Vec<(f32, Vec<f32>, usize)>,
    pub at: Vec<f32>,
    pub fade: f32,
}
struct Reveal {
    map: Vec<u32>,
    at: Vec<f32>,
    fade: f32,
}
/// Premultiplied RGBA planes (rgb 0..255 x alpha, alpha 0..255): `under` = box, shadow, outline;
/// `fill` = the glyphs. `ink` = painted extent in layer px [x0, y0, x1, y1).
pub(super) struct Layer {
    pub x: i32,
    pub y: i32,
    w: usize,
    h: usize,
    under: Vec<[u8; 4]>,
    fill: Vec<[u8; 4]>,
    ink: [i32; 4],
    measure_min: Option<u8>,
    reveal: Option<Reveal>,
}

fn union(b: &mut [f32; 4], r: [f32; 4]) {
    *b = [
        b[0].min(r[0]),
        b[1].min(r[1]),
        b[2].max(r[2]),
        b[3].max(r[3]),
    ];
}
fn blend(d: &mut [f32; 4], c: [u8; 3], a: f32) {
    if a > 0. {
        for k in 0..3 {
            d[k] = c[k] as f32 * a + d[k] * (1. - a);
        }
        d[3] = a + d[3] * (1. - a);
    }
}
/// Signed distance (px) from the rounded rectangle `r` with corner radius `rad`.
fn rrect(x: f32, y: f32, r: [f32; 4], rad: f32) -> f32 {
    let (hx, hy) = ((r[2] - r[0]) / 2., (r[3] - r[1]) / 2.);
    let rad = rad.min(hx).min(hy).max(0.);
    let qx = (x - (r[0] + r[2]) / 2.).abs() - hx + rad;
    let qy = (y - (r[1] + r[3]) / 2.).abs() - hy + rad;
    qx.max(0.).hypot(qy.max(0.)) + qx.max(qy).min(0.) - rad
}
/// Moving average of radius `r` along x then y, zero outside.
fn box_blur(s: &mut [f32], w: usize, h: usize, r: usize) {
    let win = (2 * r + 1) as f32;
    let mut line = vec![0f32; w.max(h)];
    for (n, stride, len) in [(h, 1, w), (w, w, h)] {
        for i in 0..n {
            let base = if stride == 1 { i * w } else { i };
            for (j, v) in line[..len].iter_mut().enumerate() {
                *v = s[base + j * stride];
            }
            let mut acc: f32 = line[..len.min(r)].iter().sum();
            for j in 0..len {
                if j + r < len {
                    acc += line[j + r];
                }
                s[base + j * stride] = acc / win;
                if j >= r {
                    acc -= line[j - r];
                }
            }
        }
    }
}
/// Anti-aliased max filter over a disc of radius `r` px.
fn dilate(cov: &[f32], w: usize, h: usize, r: f32) -> Vec<f32> {
    let reach = r.ceil() as i32 + 1;
    let mut taps = vec![];
    for dy in -reach..=reach {
        for dx in -reach..=reach {
            let k = (r + 0.5 - ((dx * dx + dy * dy) as f32).sqrt()).clamp(0., 1.);
            if k > 0. {
                taps.push((dx, dy, k));
            }
        }
    }
    let mut out = vec![0f32; w * h];
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let mut m = 0f32;
            for &(dx, dy, k) in &taps {
                let (sx, sy) = (x + dx, y + dy);
                if sx >= 0 && sy >= 0 && sx < w as i32 && sy < h as i32 {
                    m = m.max(cov[(sy * w as i32 + sx) as usize] * k);
                }
            }
            out[(y * w as i32 + x) as usize] = m;
        }
    }
    out
}

/// Builds the layer of a panel and/or text. Bytes kept (8 per px, +4 with `reveal`) come out of `left`;
/// past it the request fails naming `field`.
pub(super) fn build(
    panel: Option<&Panel>,
    ink: Option<&Ink>,
    reveal: Option<RevealIn>,
    left: &mut usize,
    field: &str,
) -> R<Layer> {
    let mut b = [
        f32::INFINITY,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NEG_INFINITY,
    ];
    if let Some(p) = panel {
        union(&mut b, p.rect);
    }
    let reach = ink.map_or(0., |i| {
        let o = i.outline.map_or(0., |o| o.0 + 1.);
        let s = i
            .shadow
            .map_or(0., |s| s.0[0].abs().max(s.0[1].abs()) + s.1 + 2.);
        o.max(s)
    });
    for r in ink.iter().flat_map(|i| &i.runs) {
        union(
            &mut b,
            [
                r.x - reach,
                r.top - reach,
                r.x + r.w as f32 + reach,
                r.top + r.h as f32 + reach,
            ],
        );
    }
    if b[0] > b[2] {
        b = [0.; 4];
    }
    let (x0, y0) = (b[0].floor() as i32, b[1].floor() as i32);
    let w = (b[2].ceil() as i32 - x0).max(0) as usize;
    let h = (b[3].ceil() as i32 - y0).max(0) as usize;
    let per_px = if reveal.is_some() { 12 } else { 8 };
    let bytes = w * h * per_px;
    if bytes > *left {
        return fail(&format!(
            "{field}: layer {w}x{h} px x {per_px} B = {:.1} MB exceeds the remaining ui memory budget {:.1} MB",
            bytes as f64 / 1e6,
            *left as f64 / 1e6
        ));
    }
    *left -= bytes;
    let n = w * h;
    let (fx, fy) = (x0 as f32, y0 as f32);
    let mut under = vec![[0f32; 4]; n];
    let mut fill = vec![[0f32; 4]; n];
    if let Some(p) = panel {
        for (i, u) in under.iter_mut().enumerate() {
            let d = rrect(
                fx + (i % w) as f32 + 0.5,
                fy + (i / w) as f32 + 0.5,
                p.rect,
                p.radius,
            );
            let inside = (0.5 - d).clamp(0., 1.);
            if let Some((c, o)) = p.fill {
                blend(u, c, inside * o);
            }
            if let Some((bw, c, o)) = p.border {
                blend(u, c, (inside - (0.5 - d - bw).clamp(0., 1.)) * o);
            }
        }
    }
    if let Some(i) = ink {
        let mut cov = vec![0f32; n];
        for r in &i.runs {
            let (ox, oy) = ((r.x - fx).round() as i32, (r.top - fy).round() as i32);
            for (k, &c) in r.cov.iter().enumerate() {
                let (px, py) = (ox + (k % r.w) as i32, oy + (k / r.w) as i32);
                if c > 0. && px >= 0 && py >= 0 && (px as usize) < w && (py as usize) < h {
                    let p = py as usize * w + px as usize;
                    cov[p] = cov[p].max(c);
                    blend(&mut fill[p], r.color, c * i.opacity);
                }
            }
        }
        if let Some(([dx, dy], blur, c, o)) = i.shadow {
            let (dx, dy) = (dx.round() as i32, dy.round() as i32);
            let mut s = vec![0f32; n];
            for (p, v) in s.iter_mut().enumerate() {
                let (sx, sy) = ((p % w) as i32 - dx, (p / w) as i32 - dy);
                if sx >= 0 && sy >= 0 && (sx as usize) < w && (sy as usize) < h {
                    *v = cov[sy as usize * w + sx as usize];
                }
            }
            for _ in 0..3 {
                box_blur(&mut s, w, h, (blur / 3.).round() as usize);
            }
            for (u, v) in under.iter_mut().zip(&s) {
                blend(u, c, v * o);
            }
        }
        if let Some((r, c, o)) = i.outline {
            for (u, v) in under.iter_mut().zip(dilate(&cov, w, h, r)) {
                blend(u, c, v * o);
            }
        }
    }
    let quantise = |v: Vec<[f32; 4]>| -> Vec<[u8; 4]> {
        v.into_iter()
            .map(|p| {
                [
                    p[0].round() as u8,
                    p[1].round() as u8,
                    p[2].round() as u8,
                    (p[3] * 255.).round() as u8,
                ]
            })
            .collect()
    };
    let (under, fill) = (quantise(under), quantise(fill));
    let mut ext = [i32::MAX, i32::MAX, i32::MIN, i32::MIN];
    for p in (0..n).filter(|&p| under[p][3] > 0 || fill[p][3] > 0) {
        let (x, y) = ((p % w) as i32, (p / w) as i32);
        ext = [
            ext[0].min(x),
            ext[1].min(y),
            ext[2].max(x + 1),
            ext[3].max(y + 1),
        ];
    }
    if ext[0] > ext[2] {
        ext = [0, 0, w as i32, h as i32];
    }
    let reveal = reveal
        .filter(|r| !r.lines.is_empty() && !r.at.is_empty())
        .map(|r| {
            let last = r.at.len() - 1;
            let mut map = vec![0u32; n];
            for (p, m) in map.iter_mut().enumerate() {
                let (x, y) = (fx + (p % w) as f32 + 0.5, fy + (p / w) as f32 + 0.5);
                let (_, xs, k0) = &r.lines[r.lines.iter().rposition(|l| l.0 <= y).unwrap_or(0)];
                let j = xs.iter().rposition(|&s| s <= x).unwrap_or(0);
                *m = (k0 + j).min(last) as u32;
            }
            Reveal {
                map,
                at: r.at,
                fade: r.fade,
            }
        });
    Ok(Layer {
        x: x0,
        y: y0,
        w,
        h,
        under,
        fill,
        ink: ext,
        measure_min: ink.map(|i| ((0.5 * i.opacity * 255.).ceil() as u8).max(1)),
        reveal,
    })
}

static LIN: OnceLock<[f32; 256]> = OnceLock::new();
/// WCAG relative luminance of an sRGB colour.
fn lum(c: &[u8]) -> f32 {
    let lin = LIN.get_or_init(|| {
        std::array::from_fn(|i| {
            let c = i as f32 / 255.;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        })
    });
    0.2126 * lin[c[0] as usize] + 0.7152 * lin[c[1] as usize] + 0.0722 * lin[c[2] as usize]
}
/// Contrast ratio of the un-premultiplied fill against the pixel `px`.
pub(super) fn ratio(fill: [u8; 4], px: &[u8]) -> f32 {
    let a = fill[3] as f32;
    let c: [u8; 3] = std::array::from_fn(|k| (fill[k] as f32 * 255. / a).round() as u8);
    let (x, y) = (lum(&c), lum(px));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}
fn over(px: &mut [u8], s: [u8; 4], k: f32) {
    let a = s[3] as f32 / 255. * k;
    if a > 0. {
        for c in 0..3 {
            px[c] = (s[c] as f32 * k + px[c] as f32 * (1. - a)).round() as u8;
        }
    }
}
fn over_white(px: &mut [u8], a: f32) {
    if a > 0. {
        for v in px.iter_mut() {
            *v = (255. * a + *v as f32 * (1. - a)).round() as u8;
        }
    }
}

/// Contrast ratios in 64 bins over ln(ratio) / ln(21), with the sum per bin.
#[derive(Clone)]
pub(super) struct Hist {
    n: [u32; 64],
    s: [f64; 64],
}
impl Default for Hist {
    fn default() -> Self {
        Self {
            n: [0; 64],
            s: [0.; 64],
        }
    }
}
impl Hist {
    pub(super) fn add(&mut self, r: f32) {
        let b = ((r.ln() / 21f32.ln() * 64.) as usize).min(63);
        self.n[b] += 1;
        self.s[b] += r as f64;
    }
    pub(super) fn merge(&mut self, o: &Hist) {
        for b in 0..64 {
            self.n[b] += o.n[b];
            self.s[b] += o.s[b];
        }
    }
    /// 10th percentile: the mean ratio of the bin that holds it; None when nothing was measured.
    pub(super) fn p10(&self) -> Option<f64> {
        let total: u64 = self.n.iter().map(|&n| n as u64).sum();
        let want = (total as f64 * 0.1).ceil().max(1.) as u64;
        let mut seen = 0u64;
        (0..64).find_map(|b| {
            seen += self.n[b] as u64;
            (seen >= want && self.n[b] > 0).then(|| self.s[b] / self.n[b] as f64)
        })
    }
}

impl Layer {
    /// Painted extent in frame px [x0, y0, x1, y1).
    pub(super) fn bbox(&self) -> [i32; 4] {
        [
            self.x + self.ink[0],
            self.y + self.ink[1],
            self.x + self.ink[2],
            self.y + self.ink[3],
        ]
    }
    pub(super) fn measures(&self) -> bool {
        self.measure_min.is_some()
    }
    /// Calls `f(layer px, rgb byte index, alpha)` for every layer pixel inside the frame that shows at
    /// element alpha `a`, `t` s after t0.
    fn each(&self, iw: usize, ih: usize, a: f32, t: f32, mut f: impl FnMut(usize, usize, f32)) {
        let shown = self.reveal.as_ref().map(|r| {
            let alphas: Vec<f32> =
                r.at.iter()
                    .map(|&s| {
                        if r.fade > 0. {
                            ((t - s) / r.fade).clamp(0., 1.)
                        } else if t >= s {
                            1.
                        } else {
                            0.
                        }
                    })
                    .collect();
            (alphas, &r.map)
        });
        let ys = (-self.y).max(0) as usize..(ih as i32 - self.y).clamp(0, self.h as i32) as usize;
        let xs = (-self.x).max(0) as usize..(iw as i32 - self.x).clamp(0, self.w as i32) as usize;
        for ly in ys {
            for lx in xs.clone() {
                let p = ly * self.w + lx;
                let k = shown
                    .as_ref()
                    .map_or(a, |(al, map)| a * al[map[p] as usize]);
                if k > 0. {
                    f(
                        p,
                        3 * ((ly as i32 + self.y) as usize * iw + (lx as i32 + self.x) as usize),
                        k,
                    );
                }
            }
        }
    }
    /// Contrast of the fill against the picture before any ui layer.
    pub(super) fn measure_bg(&self, img: &Image, a: f32, t: f32, hist: &mut Hist) {
        let Some(min) = self.measure_min else { return };
        self.each(img.w, img.h, a, t, |p, i, k| {
            if k >= 0.99 && self.fill[p][3] >= min {
                hist.add(ratio(self.fill[p], &img.rgb[i..i + 3]));
            }
        });
    }
    /// Composites under then fill ("over", sRGB bytes); on `Rgb` also measures the fill against the
    /// pixel under it into `hist`. `Alpha` writes white at the layer's alpha.
    pub(super) fn paint(
        &self,
        img: &mut Image,
        a: f32,
        t: f32,
        target: Target,
        mut hist: Option<&mut Hist>,
    ) {
        let (iw, ih) = (img.w, img.h);
        let rgb = &mut img.rgb;
        self.each(iw, ih, a, t, |p, i, k| {
            let px = &mut rgb[i..i + 3];
            match target {
                Target::Alpha => {
                    over_white(px, self.under[p][3] as f32 / 255. * k);
                    over_white(px, self.fill[p][3] as f32 / 255. * k);
                }
                Target::Rgb => {
                    over(px, self.under[p], k);
                    if let Some(h) = hist.as_deref_mut()
                        && let Some(min) = self.measure_min
                        && k >= 0.99
                        && self.fill[p][3] >= min
                    {
                        h.add(ratio(self.fill[p], px));
                    }
                    over(px, self.fill[p], k);
                }
            }
        });
    }
}

/// Full-frame colour at alpha `a` (white on the alpha image).
pub(super) fn backdrop(img: &mut Image, c: [u8; 3], a: f32, target: Target) {
    let c = if target == Target::Alpha { [255; 3] } else { c };
    for px in img.rgb.chunks_exact_mut(3) {
        for k in 0..3 {
            px[k] = (c[k] as f32 * a + px[k] as f32 * (1. - a)).round() as u8;
        }
    }
}
