//! `probe_json` shot key: per-frame diagnostics of the final 8-bit frame, one JSON object per line (JSONL).
use crate::{R, image::Image, json::{J, obj}};
use std::{fs::File, io::Write, path::Path, sync::Mutex};

pub struct FrameProbe(Mutex<File>);

impl FrameProbe {
    pub fn open(path: &str) -> R<Self> {
        Ok(Self(Mutex::new(File::create(Path::new(path))?)))
    }
    pub fn record(&self, frame: usize, img: &Image) -> R<()> {
        let line = metrics(frame, img).dump();
        writeln!(self.0.lock().unwrap_or_else(|p| p.into_inner()), "{line}")?;
        Ok(())
    }
}

fn n(x: f64) -> J {
    J::Num(if x.is_finite() { x } else { 0.0 })
}

/// Luma is Rec.709 weights as integers (54,183,19 / 256) so the pass stays cheap (~2 ms at 1080p).
pub fn metrics(frame: usize, img: &Image) -> J {
    let (w, h) = (img.w, img.h);
    let px = (w * h).max(1);
    let mut luma = vec![0u8; px];
    let (mut sum, mut clip, mut dark, mut bright, mut purple) = ([0u64; 3], 0usize, 0usize, 0usize, 0usize);
    let (mut bx, mut by) = (0u64, 0u64);
    let mut hist = [0usize; 256];
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let (r, g, b) = (img.rgb[i * 3] as u32, img.rgb[i * 3 + 1] as u32, img.rgb[i * 3 + 2] as u32);
            let l = 54 * r + 183 * g + 19 * b; // 0..=65280, luma * 255 * 256
            sum[0] += r as u64;
            sum[1] += g as u64;
            sum[2] += b as u64;
            clip += (r.max(g).max(b) >= 250) as usize;
            dark += (l <= 1958) as usize; // < 0.03
            purple += (4 * b > 5 * g && 10 * r > 11 * g && l > 5222) as usize; // luma > 0.08
            if l > 55488 {
                // > 0.85
                bright += 1;
                bx += x as u64;
                by += y as u64;
            }
            luma[i] = (l >> 8) as u8;
            hist[luma[i] as usize] += 1;
        }
    }
    let nf = px as f64;
    let median = {
        let (mut c, mut m) = (0, 0);
        while m < 255 && (c + hist[m]) * 2 < px {
            c += hist[m];
            m += 1;
        }
        m as f64 / 255.0
    };
    // Brightest blob centroid: pixels > 0.85, else the top 0.1 % of pixels.
    let (cx, cy) = if bright > 0 {
        (bx as f64 / bright as f64, by as f64 / bright as f64)
    } else {
        let want = (px / 1000).max(1);
        let (mut c, mut t) = (0, 255);
        while t > 0 && c < want {
            c += hist[t];
            t -= 1;
        }
        let (mut sx, mut sy, mut k) = (0u64, 0u64, 0u64);
        for (i, &l) in luma.iter().enumerate() {
            if l as usize > t {
                sx += (i % w) as u64;
                sy += (i / w) as u64;
                k += 1;
            }
        }
        (sx as f64 / k.max(1) as f64, sy as f64 / k.max(1) as f64)
    };
    // r50: radius holding half of the energy above 0.5 luma, via a radial histogram (1 px bins).
    let mut radial = vec![0f64; w + h + 2];
    for (i, &l) in luma.iter().enumerate() {
        if l >= 128 {
            let (dx, dy) = ((i % w) as f64 - cx, (i / w) as f64 - cy);
            radial[(dx * dx + dy * dy).sqrt() as usize] += l as f64 / 255.0 - 0.5;
        }
    }
    let total: f64 = radial.iter().sum();
    let mut acc = 0.0;
    let mut r50 = 2.0f64;
    for (r, e) in radial.iter().enumerate() {
        acc += e;
        if acc >= total * 0.5 {
            r50 = (r as f64 + 1.0).max(2.0);
            break;
        }
    }
    let (mut inner, mut ni, mut ann, mut na) = (0f64, 0usize, 0f64, 0usize);
    let (x0, x1) = (((cx - 6.0 * r50).floor().max(0.0)) as usize, ((cx + 6.0 * r50).ceil() as usize).min(w.saturating_sub(1)));
    let (y0, y1) = (((cy - 6.0 * r50).floor().max(0.0)) as usize, ((cy + 6.0 * r50).ceil() as usize).min(h.saturating_sub(1)));
    for y in y0..=y1 {
        for x in x0..=x1 {
            let (dx, dy) = (x as f64 - cx, y as f64 - cy);
            let d = (dx * dx + dy * dy).sqrt();
            let l = luma[y * w + x] as f64 / 255.0;
            if d <= r50 {
                inner += l;
                ni += 1;
            } else if d >= 2.0 * r50 && d <= 6.0 * r50 {
                ann += l;
                na += 1;
            }
        }
    }
    let inner_mean = inner / ni.max(1) as f64;
    let halo = if inner_mean > 1e-6 { (ann / na.max(1) as f64 - median) / inner_mean } else { 0.0 };
    // Ship box: central 30 % x 40 %.
    let (bx0, bx1, by0, by1) = (w * 35 / 100, w * 65 / 100, h * 30 / 100, h * 70 / 100);
    let (mut s, mut s2, mut k) = (0f64, 0f64, 0usize);
    for y in by0..by1 {
        for &l in &luma[y * w + bx0..y * w + bx1] {
            let l = l as f64 / 255.0;
            s += l;
            s2 += l * l;
            k += 1;
        }
    }
    let mean = s / k.max(1) as f64;
    let contrast = if mean > 1e-6 { (s2 / k as f64 - mean * mean).max(0.0).sqrt() / mean } else { 0.0 };
    obj([
        ("frame", n(frame as f64)),
        ("mean_rgb", J::Arr(sum.iter().map(|&v| n(v as f64 / nf / 255.0)).collect())),
        ("highlight_clip_pct", n(clip as f64 * 100.0 / nf)),
        ("bg_dark_ratio", n(dark as f64 / nf)),
        ("plume_bright_px", n(bright as f64)),
        ("halo_bleed_ratio", n(halo)),
        ("purple_ratio", n(purple as f64 / nf)),
        ("ship_region_contrast", n(contrast)),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Dark frame with a tight bright dot, optionally plus a wide soft gaussian fog around it.
    fn frame(fog: bool) -> Image {
        let (w, h) = (256, 256);
        let mut img = Image { w, h, rgb: vec![0; w * h * 3] };
        for y in 0..h {
            for x in 0..w {
                let d2 = ((x as f64 - 128.0).powi(2) + (y as f64 - 128.0).powi(2)) as f64;
                let dot = if d2 < 9.0 { 1.0 } else { 0.0 };
                let v = (dot + if fog { 0.45 * (-d2 / (2.0 * 30.0 * 30.0)).exp() } else { 0.0 }).min(1.0);
                let p = (y * w + x) * 3;
                img.rgb[p..p + 3].fill((v * 255.0) as u8);
            }
        }
        img
    }

    #[test]
    fn halo_bleed_separates_tight_dot_from_fog() {
        let bleed = |f| metrics(0, &frame(f))["halo_bleed_ratio"].f().unwrap();
        let (tight, foggy) = (bleed(false), bleed(true));
        assert!(tight < 0.05, "tight {tight}");
        assert!(foggy > 0.3 && foggy > 10.0 * tight, "foggy {foggy} tight {tight}");
    }
}
