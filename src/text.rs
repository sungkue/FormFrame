use crate::image::Image;
#[cfg(target_os = "macos")]
use mac_text::lay;
#[cfg(any(windows, target_os = "macos"))]
use std::ffi::c_void;
#[cfg(all(unix, not(target_os = "macos")))]
use unix_text::lay;
#[cfg(windows)]
const GGO_GRAY8_BITMAP: u32 = 6;
#[cfg(windows)]
const GGI_MARK_NONEXISTING_GLYPHS: u32 = 1;
/// The face chapters and diagnostic labels use.
#[cfg(windows)]
const DEFAULT_FAMILY: &str = "Malgun Gothic";
#[cfg(windows)]
type H = *mut c_void;
#[cfg(windows)]
#[repr(C)]
struct Glyph {
    width: u32,
    height: u32,
    x: i32,
    y: i32,
    advance: i16,
    dy: i16,
}
#[cfg(windows)]
#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateCompatibleDC(h: H) -> H;
    fn CreateFontW(
        height: i32,
        width: i32,
        esc: i32,
        orientation: i32,
        weight: i32,
        italic: u32,
        underline: u32,
        strike: u32,
        charset: u32,
        out: u32,
        clip: u32,
        quality: u32,
        pitch: u32,
        name: *const u16,
    ) -> H;
    fn SelectObject(dc: H, obj: H) -> H;
    fn DeleteObject(h: H) -> i32;
    fn DeleteDC(h: H) -> i32;
    fn GetGlyphOutlineW(
        dc: H,
        c: u32,
        format: u32,
        metrics: *mut Glyph,
        size: u32,
        data: *mut c_void,
        mat: *const u32,
    ) -> u32;
    fn GetTextMetricsW(dc: H, metrics: *mut c_void) -> i32;
    fn GetGlyphIndicesW(dc: H, s: *const u16, n: i32, out: *mut u16, flags: u32) -> u32;
    fn EnumFontFamiliesExW(
        dc: H,
        logfont: *const c_void,
        found: unsafe extern "system" fn(*const c_void, *const c_void, u32, isize) -> i32,
        param: isize,
        flags: u32,
    ) -> i32;
}
/// `f` on a memory DC with `family` at CSS `weight` and an em of `px` pixels selected; None when
/// GDI cannot make the DC or the font.
#[cfg(windows)]
fn with_font<T>(family: &str, weight: u16, px: i32, f: impl FnOnce(H) -> T) -> Option<T> {
    let name: Vec<u16> = family.encode_utf16().chain([0]).collect();
    unsafe {
        let dc = CreateCompatibleDC(std::ptr::null_mut());
        if dc.is_null() {
            return None;
        }
        // DEFAULT_CHARSET 1, ANTIALIASED_QUALITY 4
        let font = CreateFontW(
            -px,
            0,
            0,
            0,
            i32::from(weight),
            0,
            0,
            0,
            1,
            0,
            0,
            4,
            0,
            name.as_ptr(),
        );
        if font.is_null() {
            DeleteDC(dc);
            return None;
        }
        let old = SelectObject(dc, font);
        let out = f(dc);
        SelectObject(dc, old);
        DeleteObject(font);
        DeleteDC(dc);
        Some(out)
    }
}
/// GDI metrics of `c` and its ink: GGO_GRAY8 coverage 0..=64, rows padded to 4 bytes (empty
/// without `bits`); no ink for an empty glyph or a failed bitmap read. None: GDI has no outline.
#[cfg(windows)]
fn gdi_glyph(dc: H, c: char, bits: bool) -> Option<(Glyph, Option<Vec<u8>>)> {
    let identity = [65536, 0, 0, 65536];
    unsafe {
        let mut g: Glyph = std::mem::zeroed();
        let n = GetGlyphOutlineW(
            dc,
            c as u32,
            GGO_GRAY8_BITMAP,
            &mut g,
            0,
            std::ptr::null_mut(),
            identity.as_ptr(),
        );
        if n == u32::MAX || n > 1024 * 1024 {
            return None;
        }
        if n == 0 || !bits {
            return Some((g, (n > 0).then(Vec::new)));
        }
        let mut buf = vec![0u8; n as usize];
        let read = GetGlyphOutlineW(
            dc,
            c as u32,
            GGO_GRAY8_BITMAP,
            &mut g,
            n,
            buf.as_mut_ptr().cast(),
            identity.as_ptr(),
        ) != u32::MAX;
        Some((g, read.then_some(buf)))
    }
}
/// Whether GDI knows `family` (English or localised name); CreateFontW silently substitutes another
/// face for an unknown one.
#[cfg(windows)]
fn installed(family: &str) -> bool {
    unsafe extern "system" fn found(_: *const c_void, _: *const c_void, _: u32, hit: isize) -> i32 {
        unsafe { *(hit as *mut bool) = true };
        0
    }
    // LOGFONTW: 5 LONG, 8 BYTE (lfCharSet at 23), WCHAR lfFaceName[32] at 28
    let mut logfont = [0u8; 92];
    logfont[23] = 1;
    for (i, u) in family.encode_utf16().take(31).enumerate() {
        logfont[28 + 2 * i..30 + 2 * i].copy_from_slice(&u.to_le_bytes());
    }
    let mut hit = false;
    unsafe {
        let dc = CreateCompatibleDC(std::ptr::null_mut());
        if dc.is_null() {
            return false;
        }
        EnumFontFamiliesExW(
            dc,
            logfont.as_ptr().cast(),
            found,
            &mut hit as *mut bool as isize,
            0,
        );
        DeleteDC(dc);
    }
    hit
}
#[cfg(windows)]
fn lay(text: &str, f: &FontReq, raster: bool) -> crate::R<Laid> {
    let family = f.family.unwrap_or(DEFAULT_FAMILY);
    if f.family.is_some() && !installed(family) {
        return crate::fail(&format!("font family {family:?} is not installed"));
    }
    let laid = with_font(family, f.weight, f.px.round() as i32, |dc| {
        // TEXTMETRICW: 11 LONG (ascent [1], descent [2], weight [7]), 4 WCHAR, 5 BYTE
        let mut tm = [0i32; 15];
        let units: Vec<u16> = text.encode_utf16().collect();
        let mut gids = vec![0u16; units.len()];
        unsafe {
            GetTextMetricsW(dc, tm.as_mut_ptr().cast());
            GetGlyphIndicesW(
                dc,
                units.as_ptr(),
                units.len() as i32,
                gids.as_mut_ptr(),
                GGI_MARK_NONEXISTING_GLYPHS,
            );
        }
        let mut laid = Laid {
            chars: Vec::new(),
            ascent: tm[1] as f32,
            descent: tm[2] as f32,
            weight: tm[7] as u16,
            missing: Vec::new(),
        };
        let mut unit = 0;
        for c in text.chars() {
            let n = c.len_utf16();
            laid.missing.push(gids[unit..unit + n].contains(&0xFFFF));
            unit += n;
            laid.chars.push(match gdi_glyph(dc, c, raster) {
                None => (0., None),
                Some((g, ink)) => (
                    f32::from(g.advance),
                    ink.map(|bits| Bitmap {
                        x: g.x,
                        y: -g.y,
                        width: g.width as usize,
                        height: g.height as usize,
                        bits,
                    }),
                ),
            });
        }
        laid
    });
    Ok(laid.ok_or_else(|| format!("GDI could not make font {family:?}"))?)
}
#[cfg(target_os = "macos")]
mod mac_text {
    use super::*;
    type CFRef = *const c_void;
    const UTF8: u32 = 0x0800_0100;
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct CGPoint {
        x: f64,
        y: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct CGSize {
        width: f64,
        height: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct CGRect {
        origin: CGPoint,
        size: CGSize,
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        static kCFBooleanTrue: CFRef;
        fn CFStringCreateWithBytes(
            alloc: CFRef,
            bytes: *const u8,
            len: isize,
            encoding: u32,
            external: u8,
        ) -> CFRef;
        fn CFDictionaryCreate(
            alloc: CFRef,
            keys: *const CFRef,
            values: *const CFRef,
            count: isize,
            key_cb: CFRef,
            val_cb: CFRef,
        ) -> CFRef;
        fn CFAttributedStringCreate(alloc: CFRef, s: CFRef, attrs: CFRef) -> CFRef;
        fn CFRelease(obj: CFRef);
    }
    #[link(name = "CoreText", kind = "framework")]
    unsafe extern "C" {
        static kCTFontAttributeName: CFRef;
        static kCTForegroundColorFromContextAttributeName: CFRef;
        fn CTFontCreateWithName(name: CFRef, size: f64, matrix: CFRef) -> CFRef;
        fn CTLineCreateWithAttributedString(attr: CFRef) -> CFRef;
        fn CTLineGetTypographicBounds(
            line: CFRef,
            ascent: *mut f64,
            descent: *mut f64,
            leading: *mut f64,
        ) -> f64;
        fn CTLineDraw(line: CFRef, ctx: CFRef);
        fn CTFontGetAscent(font: CFRef) -> f64;
        fn CTFontGetDescent(font: CFRef) -> f64;
        fn CTFontGetGlyphsForCharacters(
            font: CFRef,
            chars: *const u16,
            glyphs: *mut u16,
            count: isize,
        ) -> bool;
        fn CTFontGetAdvancesForGlyphs(
            font: CFRef,
            orientation: u32,
            glyphs: *const u16,
            advances: *mut CGSize,
            count: isize,
        ) -> f64;
        fn CTFontGetBoundingRectsForGlyphs(
            font: CFRef,
            orientation: u32,
            glyphs: *const u16,
            rects: *mut CGRect,
            count: isize,
        ) -> CGRect;
        fn CTFontDrawGlyphs(
            font: CFRef,
            glyphs: *const u16,
            positions: *const CGPoint,
            count: usize,
            ctx: CFRef,
        );
    }
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGColorSpaceCreateDeviceGray() -> CFRef;
        fn CGColorSpaceRelease(cs: CFRef);
        fn CGBitmapContextCreate(
            data: *mut c_void,
            width: usize,
            height: usize,
            bits_per_component: usize,
            bytes_per_row: usize,
            space: CFRef,
            bitmap_info: u32,
        ) -> CFRef;
        fn CGContextRelease(ctx: CFRef);
        fn CGContextSetGrayFillColor(ctx: CFRef, gray: f64, alpha: f64);
        fn CGContextSetShouldAntialias(ctx: CFRef, enable: bool);
        fn CGContextSetTextPosition(ctx: CFRef, x: f64, y: f64);
    }
    pub fn rasterize(s: &str, height: usize) -> Line {
        let mut out = Line {
            width: 0,
            height: height as i32,
            glyphs: Vec::new(),
        };
        if s.is_empty() {
            return out;
        }
        unsafe {
            let fname_bytes = b"AppleSDGothicNeo-SemiBold";
            let fname = CFStringCreateWithBytes(
                std::ptr::null(),
                fname_bytes.as_ptr(),
                fname_bytes.len() as isize,
                UTF8,
                0,
            );
            if fname.is_null() {
                return out;
            }
            let font = CTFontCreateWithName(fname, height as f64, std::ptr::null());
            CFRelease(fname);
            if font.is_null() {
                return out;
            }
            let text_cf =
                CFStringCreateWithBytes(std::ptr::null(), s.as_ptr(), s.len() as isize, UTF8, 0);
            if text_cf.is_null() {
                CFRelease(font);
                return out;
            }
            let keys = [
                kCTFontAttributeName,
                kCTForegroundColorFromContextAttributeName,
            ];
            let vals = [font, kCFBooleanTrue];
            let attrs = CFDictionaryCreate(
                std::ptr::null(),
                keys.as_ptr(),
                vals.as_ptr(),
                2,
                std::ptr::null(),
                std::ptr::null(),
            );
            let attr_str = if !attrs.is_null() {
                CFAttributedStringCreate(std::ptr::null(), text_cf, attrs)
            } else {
                std::ptr::null()
            };
            let ct_line = if !attr_str.is_null() {
                CTLineCreateWithAttributedString(attr_str)
            } else {
                std::ptr::null()
            };
            if !ct_line.is_null() {
                let (mut ascent, mut descent, mut leading) = (0.0f64, 0.0f64, 0.0f64);
                let w_f =
                    CTLineGetTypographicBounds(ct_line, &mut ascent, &mut descent, &mut leading);
                let w = (w_f.ceil().max(1.0) as usize).min(4096);
                let h = ((ascent + descent).ceil().max(height as f64) as usize).min(512);
                let stride = w.next_multiple_of(4);
                let mut raw = vec![0u8; stride * h];
                let cs = CGColorSpaceCreateDeviceGray();
                if !cs.is_null() {
                    let ctx =
                        CGBitmapContextCreate(raw.as_mut_ptr().cast(), w, h, 8, stride, cs, 0);
                    if !ctx.is_null() {
                        CGContextSetShouldAntialias(ctx, true);
                        CGContextSetGrayFillColor(ctx, 1.0, 1.0);
                        CGContextSetTextPosition(ctx, 0.0, descent.ceil());
                        CTLineDraw(ct_line, ctx);
                        CGContextRelease(ctx);
                        // CoreGraphics gray buffer is 0..=255; convert to 0..=64 coverage.
                        for b in &mut raw {
                            *b = ((*b as u16 * 64 + 127) / 255) as u8;
                        }
                        out.width = w as i32;
                        out.glyphs.push(Bitmap {
                            x: 0,
                            y: 0,
                            width: w,
                            height: h,
                            bits: raw,
                        });
                    }
                    CGColorSpaceRelease(cs);
                }
                CFRelease(ct_line);
            }
            if !attr_str.is_null() {
                CFRelease(attr_str);
            }
            if !attrs.is_null() {
                CFRelease(attrs);
            }
            CFRelease(text_cf);
            CFRelease(font);
        }
        out
    }
    /// Apple SD Gothic Neo's nine faces, by CSS weight / 100 - 1.
    const FACES: [&str; 9] = [
        "Thin",
        "UltraLight",
        "Light",
        "Regular",
        "Medium",
        "SemiBold",
        "Bold",
        "ExtraBold",
        "Heavy",
    ];
    pub(super) fn lay(text: &str, f: &FontReq, raster: bool) -> crate::R<Laid> {
        // shortcut: a named family is used as given and its weight reported as asked; resolve the
        // face through a CTFontDescriptor weight trait if named families need weights.
        let (name, weight) = match f.family {
            Some(name) => (name.to_owned(), f.weight),
            None => {
                let k = (f.weight.clamp(100, 900) + 50) / 100 - 1;
                (
                    format!("AppleSDGothicNeo-{}", FACES[usize::from(k)]),
                    (k + 1) * 100,
                )
            }
        };
        unsafe {
            let cf = CFStringCreateWithBytes(
                std::ptr::null(),
                name.as_ptr(),
                name.len() as isize,
                UTF8,
                0,
            );
            if cf.is_null() {
                return crate::fail(&format!("CoreText could not read font name {name:?}"));
            }
            let font = CTFontCreateWithName(cf, f64::from(f.px), std::ptr::null());
            CFRelease(cf);
            if font.is_null() {
                return crate::fail(&format!("CoreText could not make font {name:?}"));
            }
            let gray = if raster {
                CGColorSpaceCreateDeviceGray()
            } else {
                std::ptr::null()
            };
            let mut laid = Laid {
                chars: Vec::new(),
                ascent: CTFontGetAscent(font) as f32,
                descent: CTFontGetDescent(font) as f32,
                weight,
                missing: Vec::new(),
            };
            for c in text.chars() {
                let mut buf = [0u16; 2];
                let units = c.encode_utf16(&mut buf);
                let mut glyphs = [0u16; 2];
                let found = CTFontGetGlyphsForCharacters(
                    font,
                    units.as_ptr(),
                    glyphs.as_mut_ptr(),
                    units.len() as isize,
                );
                laid.missing.push(!found);
                let mut advance = CGSize::default();
                CTFontGetAdvancesForGlyphs(font, 0, glyphs.as_ptr(), &mut advance, 1);
                let mut r = CGRect::default();
                CTFontGetBoundingRectsForGlyphs(font, 0, glyphs.as_ptr(), &mut r, 1);
                // glyph space is y up from the baseline; the bitmap rows run top-down
                let (x0, x1) = (r.origin.x.floor(), (r.origin.x + r.size.width).ceil());
                let (y0, y1) = (r.origin.y.floor(), (r.origin.y + r.size.height).ceil());
                let (w, h) = ((x1 - x0) as usize, (y1 - y0) as usize);
                let ink = if w == 0 || h == 0 {
                    None
                } else {
                    let stride = w.next_multiple_of(4);
                    let mut bits = vec![0u8; if raster { stride * h } else { 0 }];
                    if !gray.is_null() {
                        let ctx = CGBitmapContextCreate(
                            bits.as_mut_ptr().cast(),
                            w,
                            h,
                            8,
                            stride,
                            gray,
                            0,
                        );
                        if !ctx.is_null() {
                            CGContextSetShouldAntialias(ctx, true);
                            CGContextSetGrayFillColor(ctx, 1.0, 1.0);
                            let at = CGPoint { x: -x0, y: -y0 };
                            CTFontDrawGlyphs(font, glyphs.as_ptr(), &at, 1, ctx);
                            CGContextRelease(ctx);
                        }
                        for b in &mut bits {
                            *b = ((*b as u16 * 64 + 127) / 255) as u8;
                        }
                    }
                    Some(Bitmap {
                        x: x0 as i32,
                        y: -(y1 as i32),
                        width: w,
                        height: h,
                        bits,
                    })
                };
                laid.chars.push((advance.width as f32, ink));
            }
            if !gray.is_null() {
                CGColorSpaceRelease(gray);
            }
            CFRelease(font);
            Ok(laid)
        }
    }
}
#[cfg(all(unix, not(target_os = "macos")))]
mod unix_text {
    use super::*;
    pub fn rasterize(s: &str, height: usize) -> Line {
        let mut out = Line {
            width: 0,
            height: height as i32,
            glyphs: Vec::new(),
        };
        let cw = ((height * 3) / 5).max(4);
        let step = cw + (height / 8).max(1);
        let mut pen = 0i32;
        for c in s.chars() {
            if !c.is_whitespace() {
                let stride = cw.next_multiple_of(4);
                let mut bits = vec![0u8; stride * height];
                let h0 = height / 6;
                let h1 = height.saturating_sub(height / 6).max(h0 + 1);
                for row in h0..h1 {
                    for col in 1..cw.saturating_sub(1).max(2) {
                        let edge = row == h0 || row + 1 == h1 || col == 1 || col + 2 == cw;
                        bits[row * stride + col] = if edge { 32 } else { 56 };
                    }
                }
                out.glyphs.push(Bitmap {
                    x: pen,
                    y: 0,
                    width: cw,
                    height,
                    bits,
                });
            }
            pen += step as i32;
        }
        out.width = pen;
        out
    }
    /// The placeholder box of each char (no font is read): ascent one em, descent 0, nothing
    /// reported missing.
    pub(super) fn lay(text: &str, f: &FontReq, _raster: bool) -> crate::R<Laid> {
        let px = f.px.round().max(1.) as usize;
        let mut buf = [0u8; 4];
        Ok(Laid {
            chars: text
                .chars()
                .map(|c| {
                    let mut cell = rasterize(c.encode_utf8(&mut buf), px);
                    let ink = cell.glyphs.pop().map(|b| Bitmap {
                        y: -(px as i32),
                        ..b
                    });
                    (cell.width as f32, ink)
                })
                .collect(),
            ascent: px as f32,
            descent: 0.,
            weight: f.weight,
            missing: vec![false; text.chars().count()],
        })
    }
}
/// Text path of this build: "gdi" (Windows), "coretext" (macOS), "boxes" (placeholder boxes, no
/// font).
#[cfg(windows)]
pub(crate) const BACKEND: &str = "gdi";
#[cfg(target_os = "macos")]
pub(crate) const BACKEND: &str = "coretext";
#[cfg(all(unix, not(target_os = "macos")))]
pub(crate) const BACKEND: &str = "boxes";
/// Face of `text_run`: family name (None = Malgun Gothic on Windows, Apple SD Gothic Neo on
/// macOS), CSS weight 100..=900, em height in px.
pub(crate) struct FontReq<'a> {
    pub family: Option<&'a str>,
    pub weight: u16,
    pub px: f32,
}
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
/// One line as the OS lays it out: per char the pen advance and the ink (x from the char's pen
/// point, y from the baseline, y down; coverage 0..=64), the face's ascent and descent, its weight
/// and the chars it has no glyph for.
struct Laid {
    chars: Vec<(f32, Option<Bitmap>)>,
    ascent: f32,
    descent: f32,
    weight: u16,
    missing: Vec<bool>,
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
struct Bitmap {
    x: i32,
    y: i32,
    width: usize,
    height: usize,
    bits: Vec<u8>,
}
struct Line {
    width: i32,
    height: i32,
    glyphs: Vec<Bitmap>,
}
impl Line {
    fn new(s: &str, height: usize) -> Self {
        #[cfg(target_os = "macos")]
        {
            mac_text::rasterize(s, height)
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            unix_text::rasterize(s, height)
        }
        #[cfg(windows)]
        {
            let mut line = Self {
                width: 0,
                height: height as i32,
                glyphs: Vec::new(),
            };
            with_font(DEFAULT_FAMILY, 600, height as i32, |dc| {
                let mut pen = 0;
                for c in s.chars() {
                    let Some((g, ink)) = gdi_glyph(dc, c, true) else {
                        continue;
                    };
                    if let Some(bits) = ink {
                        line.glyphs.push(Bitmap {
                            x: pen + g.x,
                            y: height as i32 - 1 - g.y,
                            width: g.width as usize,
                            height: g.height as usize,
                            bits,
                        });
                    }
                    pen += i32::from(g.advance);
                }
                line.width = pen;
            });
            line
        }
    }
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
