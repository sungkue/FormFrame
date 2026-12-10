//! Frame inputs for the `probe.rs` verdict (`report`), plus the `probe_json` shot key: per-frame scene metrics
//! of the final 8-bit frame, one JSON object per line (JSONL). Chroma skew and halo bleed are judged only by `probe.rs`.
use crate::{
    R,
    contract_types::{FrameAovView, ProbeReport},
    image::Image,
    json::{J, obj},
};
use std::{fs::File, io::Write, path::Path, sync::Mutex};

fn srgb_to_linear(c: u8) -> f32 {
    let c = c as f32 / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Fills `FrameAovView` from a finished frame: hero mask -> id 1, depth when it matches the frame.
/// shortcut: rgb is the tonemapped 8-bit frame linearized, not float HDR (shot keeps no HDR buffer after tonemap
/// on the GPU path); upgrade when a float readback exists on both renderers.
pub(crate) fn report(rgb: &Image, hero_mask: &[u8], z: &[f32], allow: &[String]) -> ProbeReport {
    let n = rgb.w * rgb.h;
    let lin: Vec<f32> = rgb
        .rgb
        .chunks_exact(3)
        .flat_map(|p| {
            [
                srgb_to_linear(p[0]),
                srgb_to_linear(p[1]),
                srgb_to_linear(p[2]),
                1.0,
            ]
        })
        .collect();
    let mask: Vec<u16> = if hero_mask.len() == n {
        hero_mask.iter().map(|&m| u16::from(m != 0)).collect()
    } else {
        Vec::new()
    };
    let depth = if z.len() == n { z } else { &[] };
    let view = FrameAovView {
        width: rgb.w as u32,
        height: rgb.h as u32,
        linear_hdr_rgba: &lin,
        depth,
        mask_id: &mask,
    };
    crate::probe::evaluate_frame_probe(&view, &[], &[], allow)
}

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
    let (mut sum, mut clip, mut dark, mut bright) = ([0u64; 3], 0usize, 0usize, 0usize);
    for (i, p) in img.rgb.chunks_exact(3).enumerate().take(px) {
        let (r, g, b) = (p[0] as u32, p[1] as u32, p[2] as u32);
        let l = 54 * r + 183 * g + 19 * b; // 0..=65280, luma * 255 * 256
        sum[0] += r as u64;
        sum[1] += g as u64;
        sum[2] += b as u64;
        clip += (r.max(g).max(b) >= 250) as usize;
        dark += (l <= 1958) as usize; // < 0.03
        bright += (l > 55488) as usize; // > 0.85
        luma[i] = (l >> 8) as u8;
    }
    let nf = px as f64;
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
    let contrast = if mean > 1e-6 {
        (s2 / k as f64 - mean * mean).max(0.0).sqrt() / mean
    } else {
        0.0
    };
    obj([
        ("frame", n(frame as f64)),
        (
            "mean_rgb",
            J::Arr(sum.iter().map(|&v| n(v as f64 / nf / 255.0)).collect()),
        ),
        ("highlight_clip_pct", n(clip as f64 * 100.0 / nf)),
        ("bg_dark_ratio", n(dark as f64 / nf)),
        ("plume_bright_px", n(bright as f64)),
        ("ship_region_contrast", n(contrast)),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Dim grey hero square on a dark ground; `smoke` lays hot magenta light over a quarter of the hero.
    fn frame(smoke: bool) -> (Image, Vec<u8>) {
        let (w, h) = (64, 64);
        let mut img = Image {
            w,
            h,
            rgb: vec![0; w * h * 3],
        };
        let mut mask = vec![0u8; w * h];
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                let hero = (16..48).contains(&x) && (16..48).contains(&y);
                mask[i] = u8::from(hero);
                let c = if smoke && (24..40).contains(&x) && (24..40).contains(&y) {
                    [255, 20, 255]
                } else if hero {
                    [60; 3]
                } else {
                    [8; 3]
                };
                img.rgb[i * 3..i * 3 + 3].copy_from_slice(&c);
            }
        }
        (img, mask)
    }

    #[test]
    fn clean_hero_is_ok_and_smoke_over_hero_is_occlusion() {
        let (img, mask) = frame(false);
        assert_eq!(
            report(&img, &mask, &[], &[]).to_json().dump(),
            r#"{"probe":"ok"}"#
        );
        let (img, mask) = frame(true);
        let r = report(&img, &mask, &[], &[]);
        assert!(
            r.violations.iter().any(|v| v.code == "HERO_OCCLUSION"),
            "{:?}",
            r.violations
        );
        assert!(
            report(
                &img,
                &mask,
                &[],
                &["hero_occlusion".into(), "chromatic_skew".into()]
            )
            .is_ok()
        );
    }

    #[test]
    fn jsonl_metrics_leave_probe_verdicts_to_probe_rs() {
        let (mut img, _) = frame(true);
        img.rgb[..3].copy_from_slice(&[255; 3]);
        let j = metrics(0, &img);
        for key in ["purple_ratio", "halo_bleed_ratio", "probe"] {
            assert_eq!(j[key], J::Null, "{key}");
        }
        assert_eq!(j["plume_bright_px"].f().unwrap(), 1.0);
    }
}
