//! Safe text layout and glyph rasterization for the active platform.
#[cfg(target_os = "macos")]
pub(crate) use mac_text::lay;
#[cfg(any(windows, target_os = "macos"))]
use std::ffi::c_void;
#[cfg(all(unix, not(target_os = "macos")))]
pub(crate) use unix_text::lay;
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
    // SAFETY: The UTF-16 name is terminated and live through CreateFontW. The private DC and
    // selected font stay live for the callback and are released after deselection.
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
    // SAFETY: with_font lends a live DC. Glyph is an all-integer GLYPHMETRICS, identity
    // holds four FIXED values, and the second call receives exactly the queried byte count.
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
        // SAFETY: EnumFontFamiliesExW invokes this callback synchronously with the address
        // of the live local hit flag.
        unsafe { *(hit as *mut bool) = true };
        0
    }
    // LOGFONTW: 5 LONG, 8 BYTE (lfCharSet at 23), WCHAR lfFaceName[32] at 28
    #[repr(C, align(4))]
    struct LogFont([u8; 92]);
    let mut storage = LogFont([0; 92]);
    let logfont = &mut storage.0;
    logfont[23] = 1;
    for (i, u) in family.encode_utf16().take(31).enumerate() {
        logfont[28 + 2 * i..30 + 2 * i].copy_from_slice(&u.to_le_bytes());
    }
    let mut hit = false;
    // SAFETY: The aligned LOGFONTW buffer includes a trailing UTF-16 NUL. The DC and
    // callback flag outlive synchronous enumeration.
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
pub(crate) fn lay(text: &str, f: &FontReq, raster: bool) -> crate::R<Laid> {
    let family = f.family.unwrap_or(DEFAULT_FAMILY);
    if f.family.is_some() && !installed(family) {
        return crate::fail(&format!("font family {family:?} is not installed"));
    }
    let laid = with_font(family, f.weight, f.px.round() as i32, |dc| {
        // TEXTMETRICW: 11 LONG (ascent [1], descent [2], weight [7]), 4 WCHAR, 5 BYTE
        let mut tm = [0i32; 15];
        let units: Vec<u16> = text.encode_utf16().collect();
        let mut gids = vec![0u16; units.len()];
        // SAFETY: with_font keeps dc live. tm holds 60 bytes for TEXTMETRICW and gids has
        // one slot per UTF-16 unit.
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
        // SAFETY: UTF-8 buffers and both attribute pairs outlive their reads. Each created
        // object is checked before use, and the bounded stride * h buffer outlives the
        // drawing context.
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
    pub(crate) fn lay(text: &str, f: &FontReq, raster: bool) -> crate::R<Laid> {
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
        // SAFETY: The checked font stays live throughout layout. Two slots cover one UTF-16
        // scalar, geometry calls request one glyph, and each grayscale buffer outlives its
        // context.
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
                    let Some((stride, bytes)) = w
                        .checked_next_multiple_of(4)
                        .and_then(|stride| stride.checked_mul(h).map(|n| (stride, n)))
                    else {
                        if !gray.is_null() {
                            CGColorSpaceRelease(gray);
                        }
                        CFRelease(font);
                        return crate::fail("CoreText glyph size overflow");
                    };
                    let mut bits = vec![0u8; if raster { bytes } else { 0 }];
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
                        // Coverage is 0..=64: the interior is fully inked so the placeholder
                        // carries the text colour exactly (white reaches 255), the rim is half
                        // covered like an anti-aliased edge.
                        let edge = row == h0 || row + 1 == h1 || col == 1 || col + 2 == cw;
                        bits[row * stride + col] = if edge { 32 } else { 64 };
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
    /// Installed TrueType faces: the requested family (or the first default) and fallbacks for
    /// chars it lacks. Without any face, placeholder boxes with every non-space char missing.
    pub(crate) fn lay(text: &str, f: &FontReq, raster: bool) -> crate::R<Laid> {
        let faces = crate::pal::ttf::faces(f.family, f.weight);
        let Some(primary) = faces.first() else {
            return Ok(boxes(text, f));
        };
        let px = f.px.max(1.);
        let mut laid = Laid {
            chars: Vec::with_capacity(text.len()),
            ascent: primary.ascent(px),
            descent: primary.descent(px),
            weight: primary.weight,
            missing: Vec::with_capacity(text.len()),
        };
        for c in text.chars() {
            let found = faces.iter().find_map(|face| {
                let g = face.glyph(c);
                (g != 0).then_some((face, g))
            });
            // a char no face has draws the primary face's .notdef glyph
            let (face, g) = found.unwrap_or((primary, 0));
            laid.missing.push(found.is_none() && !c.is_whitespace());
            let ink = face.ink(g, px, raster).map(|i| Bitmap {
                x: i.x,
                y: i.y,
                width: i.width,
                height: i.height,
                bits: i.bits,
            });
            laid.chars.push((face.advance(g, px), ink));
        }
        Ok(laid)
    }
    /// The placeholder boxes (no TrueType face found) ink their interior fully (coverage 64 of
    /// 64), so white text is delivered as white (255) and counts in the probe's clipped share,
    /// with a half-covered rim like an anti-aliased edge.
    #[cfg(test)]
    #[test]
    fn placeholder_boxes_are_fully_inked_inside() {
        let l = rasterize("H", 24);
        let bits = &l.glyphs[0].bits;
        assert!(bits.contains(&64));
        assert!(bits.contains(&32));
        assert!(bits.iter().all(|&b| b == 0 || b == 32 || b == 64));
    }
    /// One line of `height` px rows: the em sized so ascent plus descent fit, baseline at the
    /// ascent.
    pub(crate) fn line(s: &str, height: usize) -> Line {
        let faces = crate::pal::ttf::faces(None, 600);
        let Some(primary) = faces.first() else {
            return rasterize(s, height);
        };
        let full = primary.ascent(1.) + primary.descent(1.);
        let px = height as f32 / full.max(0.5);
        let req = FontReq {
            family: None,
            weight: 600,
            px,
        };
        let Ok(laid) = lay(s, &req, true) else {
            return rasterize(s, height);
        };
        let base = laid.ascent.round() as i32;
        let mut out = Line {
            width: 0,
            height: height as i32,
            glyphs: Vec::new(),
        };
        let mut pen = 0f32;
        for (advance, ink) in laid.chars {
            if let Some(b) = ink {
                out.glyphs.push(Bitmap {
                    x: pen.round() as i32 + b.x,
                    y: base + b.y,
                    ..b
                });
            }
            pen += advance;
        }
        out.width = pen.ceil() as i32;
        out
    }
    /// Placeholder boxes use no font. Report non-space glyphs as missing.
    fn boxes(text: &str, f: &FontReq) -> Laid {
        let px = f.px.round().max(1.) as usize;
        let mut buf = [0u8; 4];
        Laid {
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
            missing: text.chars().map(|c| !c.is_whitespace()).collect(),
        }
    }
}
/// Text path of this process: "gdi" (Windows), "coretext" (macOS), "truetype" (installed
/// TrueType fonts on other Unix systems) or "boxes" (placeholder boxes, no font found).
pub(crate) fn backend() -> &'static str {
    #[cfg(windows)]
    {
        "gdi"
    }
    #[cfg(target_os = "macos")]
    {
        "coretext"
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if crate::pal::ttf::available() {
            "truetype"
        } else {
            "boxes"
        }
    }
}
/// Face of `text_run`: family name (None = Malgun Gothic on Windows, Apple SD Gothic Neo on
/// macOS), CSS weight 100..=900, em height in px.
pub(crate) struct FontReq<'a> {
    pub family: Option<&'a str>,
    pub weight: u16,
    pub px: f32,
}
/// One line as the OS lays it out: per char the pen advance and the ink (x from the char's pen
/// point, y from the baseline, y down; coverage 0..=64), the face's ascent and descent, its weight
/// and the chars it has no glyph for.
pub(crate) struct Laid {
    pub(crate) chars: Vec<(f32, Option<Bitmap>)>,
    pub(crate) ascent: f32,
    pub(crate) descent: f32,
    pub(crate) weight: u16,
    pub(crate) missing: Vec<bool>,
}
pub(crate) struct Bitmap {
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) bits: Vec<u8>,
}
pub(crate) struct Line {
    pub(crate) width: i32,
    pub(crate) height: i32,
    pub(crate) glyphs: Vec<Bitmap>,
}
impl Line {
    pub(crate) fn new(s: &str, height: usize) -> Self {
        #[cfg(target_os = "macos")]
        {
            mac_text::rasterize(s, height)
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            unix_text::line(s, height)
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
}
