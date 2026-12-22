use crate::image::Image;
use crate::pal::glyph::{Bitmap, Line, lay};
pub(crate) use crate::pal::glyph::{FontReq, backend};
/// Per char of the text (Rust `char`s): pen advance in px; the face's ascent above and descent
/// below the baseline in px (both >= 0); whether the face has no glyph for the char (the OS then
/// draws the face's default glyph); the weight of the face the OS picked.
pub(crate) struct Metrics {
    pub advances: Vec<f32>,
    pub ascent: f32,
    pub descent: f32,
    pub missing: Vec<bool>,
    pub weight: u16,
}
/// One line of text drawn by the OS text path: `w` x `h` coverage 0..=1, rows top-down (empty when
/// not rasterised); `baseline` = baseline row from the top; per char the ink box [x0, y0, x1, y1]
/// in bitmap px (zero size at the pen point on the baseline for a char without ink). The pen starts
/// at x = 0 and moves by whole px; ink left of x = 0 is cut.
pub(crate) struct TextRun {
    pub w: usize,
    pub h: usize,
    pub cov: Vec<f32>,
    pub baseline: f32,
    pub boxes: Vec<[f32; 4]>,
    pub m: Metrics,
}
/// The text path every `ui` element is drawn with: `text` on one line in face `f`; with `raster`
/// false only the metrics and boxes are made.
pub(crate) fn text_run(text: &str, f: &FontReq, raster: bool) -> crate::R<TextRun> {
    let laid = lay(text, f, raster)?;
    let mut pens = Vec::with_capacity(laid.chars.len());
    let mut pen = 0f32;
    let (mut top, mut bottom) = (-laid.ascent.ceil() as i32, laid.descent.ceil() as i32);
    let mut right = 0i32;
    for (advance, ink) in &laid.chars {
        let x = pen.round() as i32;
        pens.push(x);
        if let Some(b) = ink {
            top = top.min(b.y);
            bottom = bottom.max(b.y + b.height as i32);
            right = right.max(x + b.x + b.width as i32);
        }
        pen += advance;
    }
    let w = right.max(pen.ceil() as i32).max(0) as usize;
    let (h, baseline) = ((bottom - top) as usize, -top);
    let mut cov = vec![0f32; if raster { w * h } else { 0 }];
    let mut boxes = Vec::with_capacity(laid.chars.len());
    for ((_, ink), &x) in laid.chars.iter().zip(&pens) {
        let Some(b) = ink else {
            boxes.push([x as f32, baseline as f32, x as f32, baseline as f32]);
            continue;
        };
        let (x0, y0) = (x + b.x, baseline + b.y);
        let (x1, y1) = (x0 + b.width as i32, y0 + b.height as i32);
        boxes.push([x0 as f32, y0 as f32, x1 as f32, y1 as f32]);
        if !raster {
            continue;
        }
        let stride = b.width.next_multiple_of(4);
        for row in 0..b.height {
            for col in 0..b.width {
                let px = x0 + col as i32;
                if px < 0 {
                    continue;
                }
                let a = f32::from(b.bits[row * stride + col]) / 64.;
                let c = &mut cov[(y0 as usize + row) * w + px as usize];
                // union of overlapping glyphs, as painting one over another
                *c += a - *c * a;
            }
        }
    }
    Ok(TextRun {
        w,
        h,
        cov,
        baseline: baseline as f32,
        boxes,
        m: Metrics {
            advances: laid.chars.iter().map(|c| c.0).collect(),
            ascent: laid.ascent,
            descent: laid.descent,
            missing: laid.missing,
            weight: laid.weight,
        },
    })
}
pub fn draw(img: &mut Image, x: usize, y: usize, s: &str) {
    sized(img, x, y, s, 14)
}
pub fn sized(img: &mut Image, x: usize, y: usize, s: &str, height: usize) {
    Line::new(s, height).paint(img, x as i32, y as i32, 1., [250; 3]);
}
impl Line {
    fn paint(&self, img: &mut Image, x: i32, y: i32, opacity: f64, color: [u8; 3]) {
        for glyph in &self.glyphs {
            for row in 0..glyph.height {
                for col in 0..glyph.width {
                    let coverage =
                        glyph.bits[row * glyph.width.next_multiple_of(4) + col] as f64 / 64.;
                    if coverage > 0. {
                        blend(
                            img,
                            x + glyph.x + col as i32,
                            y + glyph.y + row as i32,
                            color,
                            coverage.min(1.) * opacity,
                        );
                    }
                }
            }
        }
    }
}
fn blend(img: &mut Image, x: i32, y: i32, color: [u8; 3], alpha: f64) {
    if x < 0 || y < 0 || x >= img.w as i32 || y >= img.h as i32 {
        return;
    }
    let i = 3 * (y as usize * img.w + x as usize);
    crate::material::over(&mut img.rgb[i..i + 3], color, alpha);
}
pub struct Chapter {
    start: f64,
    end: f64,
    fade: f64,
    left: bool,
    top: bool,
    lines: Vec<Line>,
    /// text then subtitle, for `missing`
    chars: String,
}
/// Both chapter title and subtitle are rasterized by the same backend.
pub(crate) fn chapter_warning(chapters: &[Chapter], backend: &str) -> Option<String> {
    let problem = match backend {
        "boxes" if chapters.iter().any(|c| !c.chars.is_ascii()) => {
            "contains non-ASCII text. The boxes backend displays placeholders for all glyphs."
        }
        "truetype" if chapters.iter().any(|c| !c.missing().is_empty()) => {
            "contains characters that no installed TrueType font covers, so they are not readable."
        }
        _ => return None,
    };
    Some(format!(
        "shot.chapters {problem} Install a TrueType font that covers the text (NanumGothic for Hangul) or set FORMFRAME_FONT_DIRS to a font folder. A running daemon keeps its font list: restart it or add --no-daemon."
    ))
}
impl Chapter {
    pub fn new(j: &crate::json::J, remaining: &mut usize) -> crate::R<Self> {
        let start = j["t0"].f()?;
        let end = j["t1"].f()?;
        let fade = j["fade_s"].opt_f(0.15)?;
        let size = j["size"].opt_u(24)?;
        if start < 0. || end <= start || fade < 0. || !(1..=256).contains(&size) {
            return crate::fail("invalid chapter times or size");
        }
        let position = j["position"].s().unwrap_or("bottom-center");
        let mut lines = Vec::new();
        let mut chars = String::new();
        for (text, height) in std::iter::once((j["text"].s()?, size))
            .chain(j["subtitle"].s().ok().map(|s| (s, (size * 3 / 4).max(1))))
        {
            let estimate = text.chars().count().saturating_mul(
                height.next_multiple_of(4) * height + std::mem::size_of::<Bitmap>(),
            );
            if estimate > *remaining {
                return crate::fail("chapter glyphs exceed shot memory budget");
            }
            let line = Line::new(text, height);
            let bytes = line.glyphs.iter().map(|g| g.bits.capacity()).sum::<usize>()
                + line.glyphs.capacity() * std::mem::size_of::<Bitmap>();
            *remaining = remaining
                .checked_sub(bytes)
                .ok_or("chapter glyphs exceed shot memory budget")?;
            lines.push(line);
            chars.push_str(text);
        }
        Ok(Self {
            start,
            end,
            fade,
            left: position.ends_with("left"),
            top: position.starts_with("top"),
            lines,
            chars,
        })
    }
    fn pad(&self) -> i32 {
        (self.lines[0].height / 4).max(2)
    }
    /// The painted box [x0, y0, x1, y1] in px on a `w` x `h` frame (it may extend past the frame).
    pub fn layout(&self, w: usize, h: usize) -> [i32; 4] {
        let pad = self.pad();
        let bw = self.lines.iter().map(|l| l.width).max().unwrap() + 2 * pad;
        let bh = self.lines.iter().map(|l| l.height).sum::<i32>() + 2 * pad;
        let x = if self.left { pad } else { (w as i32 - bw) / 2 };
        let y = if self.top { pad } else { h as i32 - bh - pad };
        [x, y, x + bw, y + bh]
    }
    /// Chars of text and subtitle the chapter face has no glyph for, each once in text order (every
    /// non-space char when the OS gives no face at all).
    pub fn missing(&self) -> String {
        let face = FontReq {
            family: None,
            weight: 600,
            px: self.lines[0].height as f32,
        };
        let flags = text_run(&self.chars, &face, false).map(|run| run.m.missing);
        let mut out = String::new();
        for (i, c) in self.chars.chars().enumerate() {
            let gone = flags.as_ref().map_or(!c.is_whitespace(), |m| m[i]);
            if gone && !out.contains(c) {
                out.push(c);
            }
        }
        out
    }
    pub fn paint(&self, img: &mut Image, t: f64, alpha_mask: bool) {
        if t < self.start || t > self.end {
            return;
        }
        let a = if self.fade == 0. {
            1.
        } else {
            crate::timeline::smoothstep(
                ((t - self.start).min(self.end - t) / self.fade).clamp(0., 1.),
            )
        };
        if a <= 0. {
            return;
        }
        let pad = self.pad();
        let [x, y, x1, y1] = self.layout(img.w, img.h);
        let w = x1 - x;
        for yy in y.max(0)..y1.min(img.h as i32) {
            for xx in x.max(0)..x1.min(img.w as i32) {
                let dx = (pad - (xx - x).min(x1 - 1 - xx)).max(0);
                let dy = (pad - (yy - y).min(y1 - 1 - yy)).max(0);
                if dx * dx + dy * dy <= pad * pad {
                    blend(
                        img,
                        xx,
                        yy,
                        if alpha_mask { [255; 3] } else { [15, 18, 22] },
                        0.72 * a,
                    );
                }
            }
        }
        let mut yy = y + pad;
        for line in &self.lines {
            line.paint(
                img,
                if self.left {
                    x + pad
                } else {
                    x + (w - line.width) / 2
                },
                yy,
                a,
                if alpha_mask { [255; 3] } else { [250; 3] },
            );
            yy += line.height;
        }
    }
}

impl Image {
    pub fn label(&mut self, x: usize, y: usize, s: &str) {
        if !s.is_ascii() {
            draw(self, x, y, s);
            return;
        }
        const LETTERS: [&str; 38] = [
            "0e111f1111",
            "1e111e111e",
            "0f1010100f",
            "1e1111111e",
            "1f101e101f",
            "1f101e1010",
            "0f1013110f",
            "11111f1111",
            "0e0404040e",
            "070202120c",
            "11121c1211",
            "101010101f",
            "111b151111",
            "1119151311",
            "0e1111110e",
            "1e111e1010",
            "0e1111150f",
            "1e111e1211",
            "0f100e011e",
            "1f04040404",
            "111111110e",
            "1111110a04",
            "1111151b11",
            "110a040a11",
            "110a040404",
            "1f0204081f",
            "0e1315110e",
            "040c04040e",
            "0e1102041f",
            "1e010e011e",
            "02060a1f02",
            "1f101e011e",
            "0e101e110e",
            "1f01020408",
            "0e110e110e",
            "0e110f010e",
            "00001f0000",
            "0000000004",
        ];
        for (i, c) in s.to_ascii_uppercase().bytes().enumerate() {
            let x = x + i * 6;
            if x + 5 >= self.w {
                break;
            }
            let k = match c {
                b'A'..=b'Z' => (c - b'A') as usize,
                b'0'..=b'9' => 26 + (c - b'0') as usize,
                b'-' | b'_' => 36,
                b'.' => 37,
                _ => continue,
            };
            for row in 0..5 {
                let bits = u8::from_str_radix(&LETTERS[k][row * 2..row * 2 + 2], 16).unwrap();
                for col in 0..5 {
                    if bits & (1 << (4 - col)) != 0 {
                        self.put((x + col) as i32, (y + row) as i32, [246, 247, 249])
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn warns_for_non_ascii_chapter_titles_and_subtitles_on_boxes() -> crate::R<()> {
        use crate::json::{num, obj, st};
        for (title, subtitle, warn) in [("A", "B", false), ("한글", "", true), ("A", "字幕", true)]
        {
            let j = obj([
                ("t0", num(0)),
                ("t1", num(1)),
                ("text", st(title)),
                ("subtitle", st(subtitle)),
            ]);
            let chapters = [Chapter::new(&j, &mut 1_000_000)?];
            let warning = chapter_warning(&chapters, "boxes");
            assert_eq!(warning.is_some(), warn);
            // the fix on the same machine: a font, a daemon that reads it, or no daemon
            for step in ["TrueType", "FORMFRAME_FONT_DIRS", "--no-daemon"] {
                assert!(
                    warning.as_ref().is_none_or(|w| w.contains(step)),
                    "{warning:?}"
                );
            }
            assert!(chapter_warning(&chapters, "gdi").is_none());
            assert!(chapter_warning(&chapters, "coretext").is_none());
        }
        Ok(())
    }
    /// Fonts are installed but none has the character: the card shows empty boxes, so say it.
    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn warns_for_chapter_characters_no_installed_font_covers() -> crate::R<()> {
        use crate::json::{num, obj, st};
        // U+10FFFE is never assigned, so no font has it
        for (title, subtitle) in [("A\u{10fffe}", "B"), ("A", "B\u{10fffe}")] {
            let j = obj([
                ("t0", num(0)),
                ("t1", num(1)),
                ("text", st(title)),
                ("subtitle", st(subtitle)),
            ]);
            let chapters = [Chapter::new(&j, &mut 1_000_000)?];
            let warning = chapter_warning(&chapters, "truetype").unwrap_or_default();
            assert!(
                warning.contains("no installed TrueType font covers")
                    && warning.contains("FORMFRAME_FONT_DIRS"),
                "{warning:?}"
            );
        }
        let j = obj([("t0", num(0)), ("t1", num(1)), ("text", st("Take 1"))]);
        let chapters = [Chapter::new(&j, &mut 1_000_000)?];
        // the control needs a font: without one every character is missing
        if backend() != "boxes" {
            assert_eq!(chapter_warning(&chapters, "truetype"), None);
        }
        Ok(())
    }
    #[test]
    fn korean_glyphs_have_partial_coverage() {
        let l = Line::new("한글 A", 24);
        assert!(l.width > 24);
        assert!(
            l.glyphs
                .iter()
                .any(|g| g.bits.iter().any(|b| (1..64).contains(b)))
        );
    }
    #[test]
    fn text_run_boxes_follow_the_pen_and_stay_in_the_bitmap() -> crate::R<()> {
        let face = FontReq {
            family: None,
            weight: 400,
            px: 32.,
        };
        let run = text_run("Ab 한", &face, true)?;
        assert_eq!(run.cov.len(), run.w * run.h);
        assert_eq!(run.boxes.len(), 4);
        assert!(run.m.advances.iter().all(|&a| a >= 0.) && run.m.advances[0] > 0.);
        assert!(run.cov.iter().any(|&c| c > 0. && c < 1.));
        for b in &run.boxes {
            assert!(b[0] <= b[2] && b[1] <= b[3] && b[2] <= run.w as f32 && b[3] <= run.h as f32);
        }
        // the space has no ink: a zero box on the baseline
        assert_eq!(run.boxes[2][1], run.baseline);
        assert_eq!(run.boxes[2][1], run.boxes[2][3]);
        // B starts at or after A's pen advance minus its bearing
        assert!(run.boxes[1][0] + 2. >= run.m.advances[0]);
        let bare = text_run("Ab 한", &face, false)?;
        assert!(bare.cov.is_empty() && bare.boxes == run.boxes);
        Ok(())
    }
    #[cfg(windows)]
    #[test]
    fn gdi_reports_missing_glyphs_and_unknown_families() {
        let face = FontReq {
            family: None,
            weight: 600,
            px: 24.,
        };
        let run = text_run("A한\u{1F600}", &face, false).unwrap();
        assert_eq!(run.m.missing, [false, false, true]);
        let unknown = FontReq {
            family: Some("NoSuchFontFamilyX"),
            ..face
        };
        let err = text_run("A", &unknown, false).err().unwrap().to_string();
        assert!(err.contains("NoSuchFontFamilyX"), "{err}");
    }
}
