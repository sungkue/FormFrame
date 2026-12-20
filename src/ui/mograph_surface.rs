use super::*;
type Pixel = [f32; 4];

#[derive(Clone, Copy, Default, Debug)]
pub(super) struct Affine {
    pub a: f64,
    pub b: f64,
    pub c: f64,
    pub d: f64,
    pub e: f64,
    pub f: f64,
}
impl Affine {
    pub fn identity() -> Self {
        Self {
            a: 1.,
            d: 1.,
            ..Self::default()
        }
    }
    pub fn apply(self, [x, y]: [f64; 2]) -> [f64; 2] {
        [
            self.a * x + self.c * y + self.e,
            self.b * x + self.d * y + self.f,
        ]
    }
    pub fn inverse(self) -> Option<Self> {
        let det = self.a * self.d - self.b * self.c;
        if !det.is_finite() || det.abs() < 1e-12 {
            return None;
        }
        let mut m = Self {
            a: self.d / det,
            b: -self.b / det,
            c: -self.c / det,
            d: self.a / det,
            e: 0.,
            f: 0.,
        };
        [m.e, m.f] = m.apply([-self.e, -self.f]);
        Some(m)
    }
    pub fn then(self, o: Self) -> Self {
        let [e, f] = o.apply([self.e, self.f]);
        Self {
            a: o.a * self.a + o.c * self.b,
            b: o.b * self.a + o.d * self.b,
            c: o.a * self.c + o.c * self.d,
            d: o.b * self.c + o.d * self.d,
            e,
            f,
        }
    }
    pub fn rect(self, b: Rect) -> Rect {
        let mut r = EMPTY;
        for x in [b[0], b[2]] {
            for y in [b[1], b[3]] {
                let [u, v] = self.apply([x, y]);
                r = union(r, [u, v, u, v]);
            }
        }
        r
    }
}

pub(super) struct Surface {
    box_px: [i32; 4],
    w: usize,
    p: Vec<Pixel>,
}
impl Surface {
    pub fn new(b: Rect, w: usize, h: usize) -> Self {
        let x0 = (b[0].floor() as i32).clamp(0, w as i32);
        let y0 = (b[1].floor() as i32).clamp(0, h as i32);
        let x1 = (b[2].ceil() as i32).clamp(x0, w as i32);
        let y1 = (b[3].ceil() as i32).clamp(y0, h as i32);
        let width = (x1 - x0) as usize;
        Self {
            box_px: [x0, y0, x1, y1],
            w: width,
            p: vec![[0.; 4]; width * (y1 - y0) as usize],
        }
    }
    pub fn bounds(&self) -> [i32; 4] {
        self.box_px
    }
    fn idx(&self, x: i32, y: i32) -> usize {
        (y - self.box_px[1]) as usize * self.w + (x - self.box_px[0]) as usize
    }
    pub(super) fn get(&self, x: i32, y: i32) -> Pixel {
        let [l, t, r, b] = self.box_px;
        if x < l || x >= r || y < t || y >= b {
            [0.; 4]
        } else {
            self.p[self.idx(x, y)]
        }
    }
    pub(super) fn sample(&self, x: f64, y: f64) -> Pixel {
        let [l, t, r, b] = self.box_px;
        if x <= l as f64 - 1. || y <= t as f64 - 1. || x >= r as f64 || y >= b as f64 {
            return [0.; 4];
        }
        let i = x.floor() as i32;
        let j = y.floor() as i32;
        let (u, v) = ((x - i as f64) as f32, (y - j as f64) as f32);
        let a = self.get(i, j);
        let b = self.get(i + 1, j);
        let c = self.get(i, j + 1);
        let d = self.get(i + 1, j + 1);
        std::array::from_fn(|k| {
            (a[k] * (1. - u) + b[k] * u) * (1. - v) + (c[k] * (1. - u) + d[k] * u) * v
        })
    }
    pub(super) fn copy(&self) -> Self {
        Self {
            box_px: self.box_px,
            w: self.w,
            p: self.p.clone(),
        }
    }
    pub fn over(&mut self, x: i32, y: i32, rgb: [u8; 3], opacity: f64) {
        let a = opacity.clamp(0., 1.) as f32;
        let [l, t, r, b] = self.box_px;
        if a <= 0. || x < l || x >= r || y < t || y >= b {
            return;
        }
        let i = self.idx(x, y);
        let d = &mut self.p[i];
        for c in 0..3 {
            d[c] = rgb[c] as f32 * (a / 255.) + d[c] * (1. - a)
        }
        d[3] = a + d[3] * (1. - a);
    }
    pub fn each(&mut self, mut f: impl FnMut(i32, i32, &mut Pixel)) {
        if self.w == 0 {
            return;
        }
        for (y, row) in self.p.chunks_mut(self.w).enumerate() {
            for (x, p) in row.iter_mut().enumerate() {
                f(self.box_px[0] + x as i32, self.box_px[1] + y as i32, p)
            }
        }
    }
    pub fn alpha(&mut self, f: f32) {
        if f != 1. {
            for p in &mut self.p {
                *p = p.map(|v| v * f)
            }
        }
    }
    pub fn mask(&mut self, matte: &Self, mode: &str) {
        let luma = mode.starts_with("luma");
        let inv = mode.ends_with("_inv");
        self.each(|x, y, p| {
            let m = matte.get(x, y);
            let k = if luma {
                0.2126 * m[0] + 0.7152 * m[1] + 0.0722 * m[2]
            } else {
                m[3]
            };
            *p = p.map(|v| v * if inv { 1. - k } else { k });
        });
    }
    pub fn blur(&mut self, r: usize) {
        if r == 0 || self.p.is_empty() {
            return;
        }
        let w = self.w;
        let h = self.p.len() / w;
        let mut temp = vec![[0.; 4]; self.p.len()];
        let size = (2 * r + 1) as f32;
        let pass = |from: &[Pixel],
                    to: &mut [Pixel],
                    n: usize,
                    lines: usize,
                    stride: usize,
                    step: usize| {
            for l in 0..lines {
                let start = l * step;
                let mut sum = [0.; 4];
                for i in 0..n + r {
                    for c in 0..4 {
                        if i < n {
                            sum[c] += from[start + i * stride][c]
                        }
                        if i > 2 * r {
                            sum[c] -= from[start + (i - 2 * r - 1) * stride][c]
                        }
                        if i >= r {
                            to[start + (i - r) * stride][c] = (sum[c] / size).clamp(0., 1.)
                        }
                    }
                }
            }
        };
        pass(&self.p, &mut temp, w, h, 1, w);
        pass(&temp, &mut self.p, h, w, w, 1);
    }
    pub fn shadow(&mut self, color: [u8; 3], offset: [i32; 2], radius: usize, a: f32) {
        let mut shade = self.copy();
        shade.blur(radius);
        self.each(|x, y, p| {
            let opacity = shade.get(x.saturating_sub(offset[0]), y.saturating_sub(offset[1]))[3]
                * a
                * (1. - p[3]);
            for c in 0..3 {
                p[c] += opacity * color[c] as f32 / 255.
            }
            p[3] += opacity;
        })
    }
    pub fn texture(&mut self, grain: f32, seed: u32, pattern: &str, pitch: f64, strength: f32) {
        if grain == 0. && pattern.is_empty() {
            return;
        }
        self.each(|x, y, p| {
            if p[3] == 0. {
                return;
            }
            let mut n =
                (x as u32).wrapping_mul(747796405) ^ (y as u32).wrapping_mul(2891336453) ^ seed;
            n = (n ^ (n >> 16)).wrapping_mul(0x7feb352d);
            n = (n ^ (n >> 15)).wrapping_mul(0x846ca68b);
            let noise = (n as f32 / u32::MAX as f32 - 0.5) * grain;
            let d = |x: i32| ((x as f64 / pitch + 0.5).fract() - 0.5).abs() * pitch;
            let v = match pattern {
                "grid" => d(x).min(d(y)),
                "dots" => d(x).hypot(d(y)) - pitch * 0.07,
                "lines" => d(x + y) * std::f64::consts::FRAC_1_SQRT_2,
                _ => 2.,
            };
            let delta = (noise - strength * (1. - v).clamp(0., 1.) as f32) * p[3];
            for c in 0..3 {
                p[c] = (p[c] + delta).clamp(0., p[3])
            }
        })
    }
    pub fn composite(&mut self, src: &Self, mode: &str, factor: f32) {
        if mode == "intersect" || mode == "subtract" {
            self.mask(
                src,
                if mode == "intersect" {
                    "alpha"
                } else {
                    "alpha_inv"
                },
            );
            return;
        }
        let [l, t, r, b] = src.box_px;
        let x0 = l.max(self.box_px[0]);
        let x1 = r.min(self.box_px[2]);
        if x1 <= x0 {
            return;
        }
        for y in t.max(self.box_px[1])..b.min(self.box_px[3]) {
            let i = self.idx(x0, y);
            let j = src.idx(x0, y);
            for x in 0..(x1 - x0) as usize {
                let s = src.p[j + x].map(|v| v * factor);
                let d = &mut self.p[i + x];
                if mode == "average" {
                    for c in 0..4 {
                        d[c] += s[c]
                    }
                } else if mode == "xor" {
                    *d = std::array::from_fn(|c| d[c] * (1. - s[3]) + s[c] * (1. - d[3]))
                } else if s[3] > 0. {
                    blend(d, s, mode)
                }
            }
        }
    }
    pub fn measure(
        &self,
        base: &Self,
        ancestors: &[&Self],
        img: &Image,
        hist: &mut [super::super::Hist; 2],
        mut underlay: Option<&mut Vec<[u8; 3]>>,
    ) -> (usize, f64, Rect) {
        if let Some(values) = &mut underlay {
            values.resize(self.p.len(), [0; 3]);
        }
        let mut count = 0;
        let mut area = 0.;
        let mut bx = EMPTY;
        let mut last = None;
        let mut ratios = [0.; 2];
        let mut dst = [0; 3];
        for (i, p) in self.p.iter().enumerate() {
            if p[3] < 0.5 / 255. {
                continue;
            }
            let (x, y) = (
                self.box_px[0] + (i % self.w) as i32,
                self.box_px[1] + (i / self.w) as i32,
            );
            bx = union(bx, [x as f64, y as f64, x as f64 + 1., y as f64 + 1.]);
            area += p[3] as f64;
            if p[3] < 0.99 {
                continue;
            }
            count += 1;
            let j = 3 * (y as usize * img.w + x as usize);
            let bg = &img.rgb[j..j + 3];
            let mut under = base.get(x, y);
            for parent in ancestors.iter().rev() {
                if under[3] >= 1. {
                    break;
                }
                let behind = parent.get(x, y);
                let remain = 1. - under[3];
                for c in 0..4 {
                    under[c] += remain * behind[c];
                }
            }
            // Reuse contrast across flat fills, keeping every sample in order.
            let colors = (*p, under, bg);
            if last != Some(colors) {
                dst = std::array::from_fn(|c| {
                    (under[c] * 255. + bg[c] as f32 * (1. - under[3])).round() as u8
                });
                let fill = p.map(|v| (v * 255.).round() as u8);
                ratios = [
                    super::super::paint::ratio(fill, &dst),
                    super::super::paint::ratio(fill, bg),
                ];
                last = Some(colors);
            }
            if let Some(values) = &mut underlay {
                values[i] = dst;
            }
            hist[0].add(ratios[0]);
            hist[1].add(ratios[1]);
        }
        (count, area, bx)
    }
    pub fn finish(&self, img: &mut Image, target: super::super::Target) {
        if target == super::super::Target::Alpha && img.rgb.len() == img.w * img.h {
            for (px, p) in img.rgb.iter_mut().zip(&self.p) {
                *px = (255. * p[3] + (1. - p[3]) * *px as f32).round() as u8;
            }
            return;
        }
        for (px, p) in img.rgb.as_chunks_mut::<3>().0.iter_mut().zip(&self.p) {
            let a = p[3];
            if a > 0. {
                for c in 0..3 {
                    let v = if target == super::super::Target::Alpha {
                        a
                    } else {
                        p[c]
                    };
                    px[c] = (255. * v + (1. - a) * px[c] as f32).round() as u8
                }
            }
        }
    }
    pub fn background(&mut self, img: &Image) {
        for (p, c) in self.p.iter_mut().zip(img.rgb.as_chunks::<3>().0) {
            *p = [
                c[0] as f32 / 255.,
                c[1] as f32 / 255.,
                c[2] as f32 / 255.,
                1.,
            ]
        }
    }
}

fn blend(d: &mut Pixel, s: Pixel, mode: &str) {
    let (a, b) = (s[3], d[3]);
    if mode == "normal" || mode == "union" || b == 0. {
        for c in 0..4 {
            d[c] = s[c] + d[c] * (1. - a)
        }
        return;
    }
    for c in 0..3 {
        let (x, y) = (d[c] / b, s[c] / a);
        let overlay = |x: f32, y: f32| {
            if x <= 0.5 {
                2. * x * y
            } else {
                1. - 2. * (1. - x) * (1. - y)
            }
        };
        let v = match mode {
            "screen" => x + y - x * y,
            "add" => (x + y).min(1.),
            "multiply" => x * y,
            "darken" => x.min(y),
            "lighten" => x.max(y),
            "overlay" => overlay(x, y),
            "hard_light" => overlay(y, x),
            "difference" => (x - y).abs(),
            "exclusion" => x + y - 2. * x * y,
            "soft_light" => {
                if y <= 0.5 {
                    x - (1. - 2. * y) * x * (1. - x)
                } else {
                    let g = if x <= 0.25 {
                        ((16. * x - 12.) * x + 4.) * x
                    } else {
                        x.sqrt()
                    };
                    x + (2. * y - 1.) * (g - x)
                }
            }
            _ => y,
        };
        d[c] = s[c] * (1. - b) + d[c] * (1. - a) + a * b * v;
    }
    d[3] = a + b - a * b;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contrast_counts_survive_more_than_four_billion_opaque_pixels() {
        let mut hist = Hist::default();
        hist.add(3.);
        for _ in 0..32 {
            hist.merge(&hist.clone());
        }
        assert_eq!(hist.p10(), Some(3.));
    }

    #[test]
    fn contrast_tracks_changes_in_fill_underlay_and_picture() {
        let layer = || Surface::new([0., 0., 10., 1.], 10, 1);
        let mut ink = layer();
        ink.p.fill([1.; 4]);
        let mut base = layer();
        base.p.fill([0., 0., 0., 1.]);
        let mut image = Image::new(10, 1);
        image.rgb.fill(0);
        let measure = |s: &Surface, b: &Surface, img: &Image| {
            let mut hist = [Hist::default(), Hist::default()];
            let (count, area, _) = s.measure(b, &[], img, &mut hist, None);
            assert_eq!((count, area), (10, 10.));
            hist.map(|h| h.p10().unwrap())
        };
        let high = super::super::super::paint::ratio([255; 4], &[0; 3]) as f64;
        assert_eq!(measure(&ink, &base, &image), [high, high]);
        image.put(9, 0, [255; 3]);
        assert_eq!(measure(&ink, &base, &image), [high, 1.]);
        base.p[9] = [1.; 4];
        assert_eq!(measure(&ink, &base, &image), [1., 1.]);
        ink.p[9] = [0., 0., 0., 1.];
        assert_eq!(measure(&ink, &base, &image), [high, high]);
    }

    #[test]
    fn premultiplied_blends_and_mattes() {
        let mut p = [0.25, 0.25, 0.25, 0.5];
        blend(&mut p, [0.5, 0., 0., 0.5], "multiply");
        assert_eq!(p, [0.5, 0.125, 0.125, 0.75]);
        let mut s = Surface::new([0., 0., 2., 2.], 2, 2);
        s.over(0, 0, [255; 3], 1.);
        let mut mask = Surface::new([0., 0., 1., 1.], 1, 1);
        mask.over(0, 0, [255, 0, 0], 0.5);
        s.mask(&mask, "luma_inv");
        assert!((s.p[0][3] - 0.8937).abs() < 1e-5);
    }
}
