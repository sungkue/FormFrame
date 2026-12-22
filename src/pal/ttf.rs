//! Installed TrueType fonts for the Linux text path: discovery by family and weight, cmap lookup,
//! `glyf` outlines (simple and composite) and an anti-aliased coverage rasterizer. CFF-only fonts
//! (most `.otf` files) have no `glyf` table and are skipped.
use std::{
    collections::HashMap,
    fs,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
};

fn u16_at(d: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_be_bytes(d.get(o..o + 2)?.try_into().ok()?))
}
fn i16_at(d: &[u8], o: usize) -> Option<i16> {
    u16_at(d, o).map(|v| v as i16)
}
fn u32_at(d: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_be_bytes(d.get(o..o + 4)?.try_into().ok()?))
}

/// Offset and length of each table of the font at `font` within `d`.
fn tables(d: &[u8], font: usize) -> Option<HashMap<[u8; 4], (usize, usize)>> {
    let n = u16_at(d, font + 4)? as usize;
    let mut out = HashMap::new();
    for i in 0..n {
        let r = font + 12 + 16 * i;
        let tag: [u8; 4] = d.get(r..r + 4)?.try_into().ok()?;
        let (off, len) = (u32_at(d, r + 8)? as usize, u32_at(d, r + 12)? as usize);
        if off.checked_add(len)? <= d.len() {
            out.insert(tag, (off, len));
        }
    }
    Some(out)
}

/// One parsed face. Offsets index `data`, the whole file.
pub(crate) struct Face {
    data: Arc<[u8]>,
    pub(crate) weight: u16,
    upem: f32,
    ascender: f32,
    descender: f32,
    num_glyphs: u16,
    hmtx: usize,
    n_hmetrics: u16,
    loca: usize,
    long_loca: bool,
    glyf: (usize, usize),
    cmap: (usize, u16),
}

impl Face {
    fn parse(data: Arc<[u8]>, font: usize, weight: u16) -> Option<Self> {
        let d = &data[..];
        let t = tables(d, font)?;
        let get = |tag: &[u8; 4]| t.get(tag).copied();
        let (head, _) = get(b"head")?;
        let (hhea, _) = get(b"hhea")?;
        let (maxp, _) = get(b"maxp")?;
        let (cmap, _) = get(b"cmap")?;
        let (loca, _) = get(b"loca")?;
        let glyf = get(b"glyf")?;
        let (hmtx, _) = get(b"hmtx")?;
        let upem = f32::from(u16_at(d, head + 18)?.max(16));
        let long_loca = i16_at(d, head + 50)? != 0;
        // (platform, encoding) in order of preference; format 12 covers every plane
        let n = u16_at(d, cmap + 2)? as usize;
        let mut best: Option<(u8, usize, u16)> = None;
        for i in 0..n {
            let r = cmap + 4 + 8 * i;
            let (p, e) = (u16_at(d, r)?, u16_at(d, r + 2)?);
            let sub = cmap + u32_at(d, r + 4)? as usize;
            let Some(fmt) = u16_at(d, sub) else { continue };
            let rank = match (p, e, fmt) {
                (3, 10, 12) | (0, 4 | 6, 12) => 0,
                (3, 1, 4) | (0, 3, 4) => 1,
                (0, _, 4) => 2,
                _ => continue,
            };
            if best.is_none_or(|b| rank < b.0) {
                best = Some((rank, sub, fmt));
            }
        }
        let (_, sub, fmt) = best?;
        Some(Self {
            weight,
            upem,
            ascender: f32::from(i16_at(d, hhea + 4)?),
            descender: f32::from(i16_at(d, hhea + 6)?),
            num_glyphs: u16_at(d, maxp + 4)?,
            hmtx,
            n_hmetrics: u16_at(d, hhea + 34)?.max(1),
            loca,
            long_loca,
            glyf,
            cmap: (sub, fmt),
            data,
        })
    }

    /// Glyph index of `c`, 0 (.notdef) when the face has none.
    pub(crate) fn glyph(&self, c: char) -> u16 {
        let (d, (sub, fmt), c) = (&self.data[..], self.cmap, c as u32);
        let g = if fmt == 12 {
            (|| {
                let n = u32_at(d, sub + 12)? as usize;
                let (mut lo, mut hi) = (0, n);
                while lo < hi {
                    let mid = (lo + hi) / 2;
                    let r = sub + 16 + 12 * mid;
                    let (a, b) = (u32_at(d, r)?, u32_at(d, r + 4)?);
                    if c < a {
                        hi = mid;
                    } else if c > b {
                        lo = mid + 1;
                    } else {
                        return Some(u32_at(d, r + 8)? + (c - a));
                    }
                }
                Some(0)
            })()
        } else {
            (|| {
                if c > 0xFFFF {
                    return Some(0);
                }
                let seg2 = u16_at(d, sub + 6)? as usize;
                let ends = sub + 14;
                let starts = ends + seg2 + 2;
                let deltas = starts + seg2;
                let ranges = deltas + seg2;
                for i in (0..seg2).step_by(2) {
                    if u32::from(u16_at(d, ends + i)?) < c {
                        continue;
                    }
                    let start = u32::from(u16_at(d, starts + i)?);
                    if c < start {
                        return Some(0);
                    }
                    let delta = u32::from(u16_at(d, deltas + i)?);
                    let ro = u16_at(d, ranges + i)? as usize;
                    if ro == 0 {
                        return Some((c + delta) & 0xFFFF);
                    }
                    let at = ranges + i + ro + 2 * (c - start) as usize;
                    let g = u32::from(u16_at(d, at)?);
                    return Some(if g == 0 { 0 } else { (g + delta) & 0xFFFF });
                }
                Some(0)
            })()
        };
        g.filter(|&g| g < u32::from(self.num_glyphs))
            .map_or(0, |g| g as u16)
    }

    fn advance_units(&self, g: u16) -> f32 {
        let i = g.min(self.n_hmetrics - 1) as usize;
        u16_at(&self.data, self.hmtx + 4 * i).map_or(0., f32::from)
    }

    fn glyph_range(&self, g: u16) -> Option<(usize, usize)> {
        let (d, g) = (&self.data[..], g as usize);
        let (a, b) = if self.long_loca {
            (
                u32_at(d, self.loca + 4 * g)? as usize,
                u32_at(d, self.loca + 4 * g + 4)? as usize,
            )
        } else {
            (
                2 * u16_at(d, self.loca + 2 * g)? as usize,
                2 * u16_at(d, self.loca + 2 * g + 2)? as usize,
            )
        };
        (a < b && b <= self.glyf.1).then_some((self.glyf.0 + a, self.glyf.0 + b))
    }

    /// Contours of glyph `g` in font units: points with their on-curve flag.
    fn outline(&self, g: u16, xf: [f32; 6], depth: u8, out: &mut Vec<Vec<(f32, f32, bool)>>) {
        if depth > 8 {
            return;
        }
        let Some((start, end)) = self.glyph_range(g) else {
            return;
        };
        let d = &self.data[start..end];
        let Some(n) = i16_at(d, 0) else { return };
        let apply = |x: f32, y: f32| (xf[0] * x + xf[2] * y + xf[4], xf[1] * x + xf[3] * y + xf[5]);
        if n >= 0 {
            let _ = (|| -> Option<()> {
                let n = n as usize;
                let mut ends = Vec::with_capacity(n);
                for i in 0..n {
                    ends.push(u16_at(d, 10 + 2 * i)? as usize);
                }
                let count = ends.last().map_or(0, |&e| e + 1);
                let mut p = 10 + 2 * n;
                p += 2 + u16_at(d, p)? as usize;
                let mut flags = Vec::with_capacity(count);
                while flags.len() < count {
                    let f = *d.get(p)?;
                    p += 1;
                    flags.push(f);
                    if f & 8 != 0 {
                        let r = *d.get(p)?;
                        p += 1;
                        for _ in 0..r {
                            flags.push(f);
                        }
                    }
                }
                flags.truncate(count);
                let mut coord = |short: u8, same: u8| -> Option<Vec<f32>> {
                    let mut v = 0i32;
                    let mut out = Vec::with_capacity(count);
                    for &f in &flags {
                        if f & short != 0 {
                            let b = i32::from(*d.get(p)?);
                            p += 1;
                            v += if f & same != 0 { b } else { -b };
                        } else if f & same == 0 {
                            v += i32::from(i16_at(d, p)?);
                            p += 2;
                        }
                        out.push(v as f32);
                    }
                    Some(out)
                };
                let xs = coord(2, 16)?;
                let ys = coord(4, 32)?;
                let mut first = 0;
                for &e in &ends {
                    let contour = (first..=e.min(count.saturating_sub(1)))
                        .map(|i| {
                            let (x, y) = apply(xs[i], ys[i]);
                            (x, y, flags[i] & 1 != 0)
                        })
                        .collect::<Vec<_>>();
                    if contour.len() > 1 {
                        out.push(contour);
                    }
                    first = e + 1;
                }
                Some(())
            })();
        } else {
            let mut p = 10;
            loop {
                let (Some(flags), Some(child)) = (u16_at(d, p), u16_at(d, p + 2)) else {
                    return;
                };
                p += 4;
                let (dx, dy) = if flags & 1 != 0 {
                    let v = (i16_at(d, p), i16_at(d, p + 2));
                    p += 4;
                    (v.0.unwrap_or(0) as f32, v.1.unwrap_or(0) as f32)
                } else {
                    let v = (d.get(p).copied(), d.get(p + 1).copied());
                    p += 2;
                    (
                        f32::from(v.0.unwrap_or(0) as i8),
                        f32::from(v.1.unwrap_or(0) as i8),
                    )
                };
                // point-matched components (ARGS_ARE_XY_VALUES unset) are placed at the origin
                let (dx, dy) = if flags & 2 != 0 { (dx, dy) } else { (0., 0.) };
                let f2 = |o: usize| i16_at(d, o).map_or(0., |v| f32::from(v) / 16384.);
                let m = if flags & 8 != 0 {
                    let s = f2(p);
                    p += 2;
                    [s, 0., 0., s]
                } else if flags & 0x40 != 0 {
                    let m = [f2(p), 0., 0., f2(p + 2)];
                    p += 4;
                    m
                } else if flags & 0x80 != 0 {
                    let m = [f2(p), f2(p + 2), f2(p + 4), f2(p + 6)];
                    p += 8;
                    m
                } else {
                    [1., 0., 0., 1.]
                };
                // child -> parent (m, offset), then parent -> output (xf)
                let (ox, oy) = apply(dx, dy);
                let child_xf = [
                    xf[0] * m[0] + xf[2] * m[1],
                    xf[1] * m[0] + xf[3] * m[1],
                    xf[0] * m[2] + xf[2] * m[3],
                    xf[1] * m[2] + xf[3] * m[3],
                    ox,
                    oy,
                ];
                self.outline(child, child_xf, depth + 1, out);
                if flags & 0x20 == 0 {
                    return;
                }
            }
        }
    }
}

/// Line segments of TrueType contours (quadratic splines with implied on-curve midpoints).
fn segments(contours: &[Vec<(f32, f32, bool)>], tol: f32) -> Vec<[(f32, f32); 2]> {
    let mut out = Vec::new();
    let mid = |a: (f32, f32), b: (f32, f32)| ((a.0 + b.0) / 2., (a.1 + b.1) / 2.);
    for c in contours {
        let n = c.len();
        if n == 0 {
            continue;
        }
        let pt = |i: usize| (c[i % n].0, c[i % n].1);
        let on = |i: usize| c[i % n].2;
        // Start on an on-curve point and walk the other n - 1 points back to it; with none on
        // the curve, start on the implied midpoint of points 0 and 1 and walk all n points
        // (1, 2, .., n - 1, 0) as controls before closing.
        let (start, first, steps) = match (0..n).find(|&i| on(i)) {
            Some(i) => (pt(i), i, n),
            None => (mid(pt(0), pt(1)), 0, n + 1),
        };
        let mut cur = start;
        let mut ctrl: Option<(f32, f32)> = None;
        for k in 1..=steps {
            let i = first + k;
            let p = if k == steps { start } else { pt(i) };
            let p_on = k == steps || on(i);
            match (ctrl, p_on) {
                (None, true) => {
                    out.push([cur, p]);
                    cur = p;
                }
                (None, false) => ctrl = Some(p),
                (Some(q), true) => {
                    quad(&mut out, cur, q, p, tol);
                    cur = p;
                    ctrl = None;
                }
                (Some(q), false) => {
                    let m = mid(q, p);
                    quad(&mut out, cur, q, m, tol);
                    cur = m;
                    ctrl = Some(p);
                }
            }
        }
        if let Some(q) = ctrl {
            quad(&mut out, cur, q, start, tol);
        }
    }
    out
}

fn quad(out: &mut Vec<[(f32, f32); 2]>, a: (f32, f32), q: (f32, f32), b: (f32, f32), tol: f32) {
    let dd = ((a.0 - 2. * q.0 + b.0).powi(2) + (a.1 - 2. * q.1 + b.1).powi(2)).sqrt();
    let n = ((dd / tol).sqrt().ceil() as usize).clamp(1, 32);
    let mut prev = a;
    for k in 1..=n {
        let t = k as f32 / n as f32;
        let u = 1. - t;
        let p = (
            u * u * a.0 + 2. * u * t * q.0 + t * t * b.0,
            u * u * a.1 + 2. * u * t * q.1 + t * t * b.1,
        );
        out.push([prev, p]);
        prev = p;
    }
}

/// Signed-area coverage of closed polylines in a `w` x `h` grid (y down); 0..=64 per pixel,
/// rows padded to `w.next_multiple_of(4)`.
fn fill(lines: &[[(f32, f32); 2]], w: usize, h: usize) -> Vec<u8> {
    let stride = w + 2;
    let mut acc = vec![0f32; stride * h];
    for &[p0, p1] in lines {
        if p0.1 == p1.1 {
            continue;
        }
        let (dir, a, b) = if p0.1 < p1.1 {
            (1f32, p0, p1)
        } else {
            (-1f32, p1, p0)
        };
        let dxdy = (b.0 - a.0) / (b.1 - a.1);
        let y_first = a.1.max(0.);
        let mut x = a.0 + (y_first - a.1) * dxdy;
        let y_end = (b.1.ceil().max(0.) as usize).min(h);
        for y in (y_first as usize)..y_end {
            let row = y * stride;
            let dy = ((y + 1) as f32).min(b.1) - (y as f32).max(a.1);
            if dy <= 0. {
                continue;
            }
            let xnext = x + dxdy * dy;
            let d = dy * dir;
            let (x0, x1) = if x < xnext { (x, xnext) } else { (xnext, x) };
            let (x0, x1) = (x0.clamp(0., w as f32), x1.clamp(0., w as f32));
            let mut add = |xi: i64, v: f32| {
                if (0..stride as i64).contains(&xi) {
                    acc[row + xi as usize] += v;
                }
            };
            let x0f = x0.floor();
            let x0i = x0f as i64;
            let x1c = x1.ceil();
            let x1i = x1c as i64;
            if x1i <= x0i + 1 {
                let xm = 0.5 * (x0 + x1) - x0f;
                add(x0i, d - d * xm);
                add(x0i + 1, d * xm);
            } else {
                let s = 1. / (x1 - x0);
                let x0r = x0 - x0f;
                let a0 = 0.5 * s * (1. - x0r) * (1. - x0r);
                let x1r = x1 - x1c + 1.;
                let am = 0.5 * s * x1r * x1r;
                add(x0i, d * a0);
                if x1i == x0i + 2 {
                    add(x0i + 1, d * (1. - a0 - am));
                } else {
                    let a1 = s * (1.5 - x0r);
                    add(x0i + 1, d * (a1 - a0));
                    for xi in x0i + 2..x1i - 1 {
                        add(xi, d * s);
                    }
                    let a2 = a1 + (x1i - x0i - 3) as f32 * s;
                    add(x1i - 1, d * (1. - a2 - am));
                }
                add(x1i, d * am);
            }
            x = xnext;
        }
    }
    let out_stride = w.next_multiple_of(4);
    let mut bits = vec![0u8; out_stride * h];
    for y in 0..h {
        let mut sum = 0f32;
        for x in 0..w {
            sum += acc[y * stride + x];
            bits[y * out_stride + x] = (sum.abs().min(1.) * 64.).round() as u8;
        }
    }
    bits
}

/// A rasterized glyph: ink offset from the pen point (x right, y down from the baseline to the
/// top row), size and 0..=64 coverage rows padded to a multiple of 4.
pub(crate) struct Ink {
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) bits: Vec<u8>,
}

impl Face {
    /// Pen advance in px at em height `px`.
    pub(crate) fn advance(&self, g: u16, px: f32) -> f32 {
        self.advance_units(g) * px / self.upem
    }
    pub(crate) fn ascent(&self, px: f32) -> f32 {
        self.ascender * px / self.upem
    }
    pub(crate) fn descent(&self, px: f32) -> f32 {
        -self.descender * px / self.upem
    }
    /// Ink of glyph `g` at em height `px`; None for a glyph without contours (a space).
    pub(crate) fn ink(&self, g: u16, px: f32, raster: bool) -> Option<Ink> {
        let s = px / self.upem;
        let mut contours = Vec::new();
        self.outline(g, [s, 0., 0., s, 0., 0.], 0, &mut contours);
        let pts = contours.iter().flatten();
        let (mut lo, mut hi) = ((f32::MAX, f32::MAX), (f32::MIN, f32::MIN));
        for &(x, y, _) in pts {
            lo = (lo.0.min(x), lo.1.min(y));
            hi = (hi.0.max(x), hi.1.max(y));
        }
        if contours.is_empty() || lo.0 > hi.0 {
            return None;
        }
        let (x0, x1) = (lo.0.floor(), hi.0.ceil());
        let (bottom, top) = (lo.1.floor(), hi.1.ceil());
        let (w, h) = ((x1 - x0) as usize, (top - bottom) as usize);
        if w == 0 || h == 0 || w > 4096 || h > 4096 {
            return None;
        }
        let bits = if raster {
            let lines: Vec<_> = segments(&contours, 0.2)
                .into_iter()
                .map(|[a, b]| [(a.0 - x0, top - a.1), (b.0 - x0, top - b.1)])
                .collect();
            fill(&lines, w, h)
        } else {
            Vec::new()
        };
        Some(Ink {
            x: x0 as i32,
            y: -(top as i32),
            width: w,
            height: h,
            bits,
        })
    }
}

/// One face found on disk (not yet loaded).
struct Entry {
    path: PathBuf,
    offset: usize,
    family: String,
    weight: u16,
    italic: bool,
}

fn read_at(f: &mut fs::File, off: u64, len: usize) -> Option<Vec<u8>> {
    f.seek(SeekFrom::Start(off)).ok()?;
    let mut buf = vec![0u8; len];
    f.read_exact(&mut buf).ok()?;
    Some(buf)
}

/// Family name (typographic family first), weight class and italic flag of the font at `font`,
/// read without loading the whole file. None when it has no `glyf` table.
fn describe(f: &mut fs::File, font: u64) -> Option<(String, u16, bool)> {
    let head = read_at(f, font, 12)?;
    let n = u16_at(&head, 4)? as usize;
    let dir = read_at(f, font + 12, 16 * n)?;
    let find = |tag: &[u8]| {
        (0..n).find_map(|i| {
            let r = 16 * i;
            (&dir[r..r + 4] == tag).then(|| (u32_at(&dir, r + 8), u32_at(&dir, r + 12)))
        })
    };
    find(b"glyf")?;
    let (Some(off), Some(len)) = find(b"name")? else {
        return None;
    };
    let name = read_at(f, u64::from(off), (len as usize).min(1 << 20))?;
    let count = u16_at(&name, 2)? as usize;
    let strings = u16_at(&name, 4)? as usize;
    let mut best: Option<(u8, String)> = None;
    for i in 0..count {
        let r = 6 + 12 * i;
        let (p, lang, id) = (
            u16_at(&name, r)?,
            u16_at(&name, r + 4)?,
            u16_at(&name, r + 6)?,
        );
        let (l, o) = (
            u16_at(&name, r + 8)? as usize,
            u16_at(&name, r + 10)? as usize,
        );
        let Some(raw) = name.get(strings + o..strings + o + l) else {
            continue;
        };
        let text = match p {
            0 | 3 => String::from_utf16_lossy(
                &raw.chunks_exact(2)
                    .map(|c| u16::from_be_bytes([c[0], c[1]]))
                    .collect::<Vec<_>>(),
            ),
            1 => raw.iter().map(|&b| b as char).collect(),
            _ => continue,
        };
        let rank = match (id, p, lang) {
            (16, 3, 0x409) => 0,
            (16, ..) => 1,
            (1, 3, 0x409) => 2,
            (1, ..) => 3,
            _ => continue,
        };
        if best.as_ref().is_none_or(|b| rank < b.0) && !text.trim().is_empty() {
            best = Some((rank, text.trim().to_lowercase()));
        }
    }
    let (weight, italic) = match find(b"OS/2") {
        Some((Some(off), Some(len))) if len >= 64 => {
            let os2 = read_at(f, u64::from(off), 64)?;
            (u16_at(&os2, 4)?, u16_at(&os2, 62)? & 1 != 0)
        }
        _ => (400, false),
    };
    Some((best?.1, weight.clamp(1, 1000), italic))
}

fn font_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(v) = std::env::var_os("FORMFRAME_FONT_DIRS") {
        dirs.extend(std::env::split_paths(&v));
    }
    if let Some(v) = std::env::var_os("XDG_DATA_HOME") {
        dirs.push(PathBuf::from(v).join("fonts"));
    }
    if let Some(home) = std::env::var_os("HOME") {
        let home = PathBuf::from(home);
        dirs.push(home.join(".local/share/fonts"));
        dirs.push(home.join(".fonts"));
    }
    dirs.push("/usr/local/share/fonts".into());
    dirs.push("/usr/share/fonts".into());
    dirs
}

fn walk(dir: &Path, depth: u8, files: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            if depth < 6 {
                walk(&p, depth + 1, files);
            }
        } else if p
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| ["ttf", "ttc", "otf"].contains(&e.to_ascii_lowercase().as_str()))
        {
            files.push(p);
        }
    }
}

fn entries() -> &'static [Entry] {
    static INDEX: OnceLock<Vec<Entry>> = OnceLock::new();
    INDEX.get_or_init(|| {
        let mut files = Vec::new();
        for d in font_dirs() {
            walk(&d, 0, &mut files);
        }
        let mut out = Vec::new();
        for path in files {
            let Ok(mut f) = fs::File::open(&path) else {
                continue;
            };
            let Some(head) = read_at(&mut f, 0, 12) else {
                continue;
            };
            let offsets: Vec<u64> = if &head[0..4] == b"ttcf" {
                let n = u32_at(&head, 8).unwrap_or(0).min(64) as usize;
                read_at(&mut f, 12, 4 * n)
                    .map(|v| {
                        (0..n)
                            .filter_map(|i| u32_at(&v, 4 * i))
                            .map(u64::from)
                            .collect()
                    })
                    .unwrap_or_default()
            } else {
                vec![0]
            };
            for offset in offsets {
                if let Some((family, weight, italic)) = describe(&mut f, offset) {
                    out.push(Entry {
                        path: path.clone(),
                        offset: offset as usize,
                        family,
                        weight,
                        italic,
                    });
                }
            }
        }
        out
    })
}

/// True when at least one TrueType face was found.
pub(crate) fn available() -> bool {
    !entries().is_empty()
}

/// Families tried when the request names none, then as fallbacks for missing chars: Korean
/// families first (they also cover Latin), then common Latin sans faces.
const DEFAULTS: [&str; 10] = [
    "noto sans kr",
    "nanumgothic",
    "nanum gothic",
    "malgun gothic",
    "noto sans",
    "dejavu sans",
    "liberation sans",
    "freesans",
    "wenquanyi zen hei",
    "unifont",
];

/// Parsed faces by (file, font offset); None remembers a file that failed to parse.
type FaceCache = Mutex<HashMap<(PathBuf, usize), Option<Arc<Face>>>>;

fn load(e: &Entry) -> Option<Arc<Face>> {
    static FACES: OnceLock<FaceCache> = OnceLock::new();
    let cache = FACES.get_or_init(Default::default);
    let key = (e.path.clone(), e.offset);
    if let Some(f) = cache.lock().ok()?.get(&key) {
        return f.clone();
    }
    let face = fs::read(&e.path)
        .ok()
        .and_then(|d| Face::parse(Arc::from(d), e.offset, e.weight).map(Arc::new));
    cache.lock().ok()?.insert(key, face.clone());
    face
}

/// The upright face of `family` closest to `weight`, if installed.
fn pick(family: &str, weight: u16) -> Option<&'static Entry> {
    entries()
        .iter()
        .filter(|e| e.family == family)
        .min_by_key(|e| (e.italic, e.weight.abs_diff(weight)))
}

/// Faces for a request: the named family (or the first installed default) and the fallbacks
/// searched in order for chars it lacks.
pub(crate) fn faces(family: Option<&str>, weight: u16) -> Vec<Arc<Face>> {
    let mut names: Vec<String> = Vec::new();
    if let Some(f) = family {
        names.push(f.trim().to_lowercase());
    }
    names.extend(DEFAULTS.iter().map(|s| (*s).to_owned()));
    let mut out: Vec<Arc<Face>> = Vec::new();
    for n in &names {
        if let Some(face) = pick(n, weight).and_then(load)
            && !out
                .iter()
                .any(|f| Arc::ptr_eq(&f.data, &face.data) && f.glyf == face.glyf)
        {
            out.push(face);
        }
    }
    if out.is_empty()
        && let Some(face) = entries()
            .iter()
            .filter(|e| !e.italic)
            .min_by_key(|e| e.weight.abs_diff(weight))
            .and_then(load)
    {
        out.push(face);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_square_fills_its_inside_and_leaves_its_outside() {
        let sq = [
            [(1., 1.), (5., 1.)],
            [(5., 1.), (5., 5.)],
            [(5., 5.), (1., 5.)],
            [(1., 5.), (1., 1.)],
        ];
        let bits = fill(&sq, 6, 6);
        let at = |x: usize, y: usize| bits[y * 8 + x];
        assert_eq!(at(3, 3), 64);
        assert_eq!(at(0, 0), 0);
        assert_eq!(at(5, 3), 0);
        // a half-covered edge pixel
        let half = [
            [(0.5, 0.), (2., 0.)],
            [(2., 0.), (2., 2.)],
            [(2., 2.), (0.5, 2.)],
            [(0.5, 2.), (0.5, 0.)],
        ];
        let bits = fill(&half, 2, 2);
        assert_eq!(bits[0], 32);
        assert_eq!(bits[1], 64);
    }

    #[test]
    fn implied_midpoints_close_an_all_off_curve_contour() {
        let ring = vec![vec![
            (0., -1., false),
            (1., 0., false),
            (0., 1., false),
            (-1., 0., false),
        ]];
        let segs = segments(&ring, 0.01);
        let first = segs.first().unwrap()[0];
        let last = segs.last().unwrap()[1];
        assert!((first.0 - last.0).abs() < 1e-6 && (first.1 - last.1).abs() < 1e-6);
        // every control shapes the ring: each of the four arcs bulges to 0.75 on its axis
        let pts: Vec<(f32, f32)> = segs.iter().map(|s| s[0]).collect();
        let ext = |f: &dyn Fn(&(f32, f32)) -> f32| pts.iter().map(f).fold(f32::MIN, f32::max);
        for (name, e) in [
            ("+x", ext(&|p| p.0)),
            ("-x", ext(&|p| -p.0)),
            ("+y", ext(&|p| p.1)),
            ("-y", ext(&|p| -p.1)),
        ] {
            assert!((e - 0.75).abs() < 0.02, "{name} extent {e}");
        }
    }

    #[test]
    fn an_empty_contour_draws_nothing() {
        assert!(segments(&[vec![]], 0.01).is_empty());
    }

    #[test]
    fn installed_faces_draw_latin_with_partial_coverage() {
        let Some(face) = faces(None, 400).into_iter().next() else {
            eprintln!("no TrueType face installed; skipped");
            return;
        };
        let g = face.glyph('A');
        assert_ne!(g, 0);
        let ink = face.ink(g, 32., true).unwrap();
        assert!(ink.y < 0 && ink.height > 10, "{} {}", ink.y, ink.height);
        assert!(ink.bits.iter().any(|&b| b == 64));
        assert!(ink.bits.iter().any(|&b| (1..64).contains(&b)));
        assert!(face.advance(g, 32.) > 10.);
        assert!(face.ink(face.glyph(' '), 32., true).is_none());
    }
}
