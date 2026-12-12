//! First-frame probe: numbers measured on the final frame; codes only for the numbers the request bounds with
//! `probe_thresholds` (see `judge`). There are no built-in limits.
use crate::contract_types::{FrameAovView, ProbeReport, ProbeViolation, is_allowed};
use crate::json::J;

/// Share of the frame's pixels that clip white.
pub const CLIPPED: &str = "clipped";
/// Share of the frame's pixels that are black.
pub const BLACK: &str = "black";
/// `CLIPPED` over the subject: the hero mask, else every pixel a surface covers (depth != 0).
pub const SUBJECT_CLIPPED: &str = "subject_clipped";
/// `BLACK` over the subject.
pub const SUBJECT_BLACK: &str = "subject_black";
/// Share of lit pixels that are magenta/purple smeared or hard-clipped in one channel (`is_skewed`).
pub const CHROMA_SKEW: &str = "chroma_skew";
/// Share of hero-mask pixels brighter than twice the hero's median luma and skewed.
pub const HERO_OCCLUSION: &str = "hero_occlusion";
/// Effect region: pixel count in the skirt (5-25% of the core's mean luma) over the core (top 20% by luma).
pub const SKIRT_SPILL: &str = "skirt_spill";
/// Luma-weighted covariance eigenvalue ratio (l1/l2) of the effect core's pixel coordinates; 1 is round.
pub const HALO_ANISOTROPY: &str = "halo_anisotropy";
/// DOF blur diameter at the subject's sharpest depth over its on-screen size, larger of the two axes.
pub const DEFOCUS_RATIO: &str = "defocus_ratio";

/// A pixel clips white when all three channels reach 250/255 (sRGB), linearized.
const CLIP_WHITE: f32 = 0.955_973;
/// A pixel is black at display luma <= 0.03 (`frame_probe::metrics` `bg_dark_ratio`), as linear luminance.
const BLACK_LUMA: f32 = 0.03 / 12.92;
/// Below a 1 px radius the DOF passes leave the pixel as it is (they round to whole pixels or skip under 0.35 px).
const MIN_BLUR_PX: f64 = 1.0;

const LIT_FLOOR: f32 = 0.05;
const SKEW_RATIO: f32 = 1.6;
const SKEW_MIN: f32 = 0.25;
const CLIP_LEVEL: f32 = 1.0;
const CLIP_OTHERS: f32 = 0.25;
const HERO_LUM_FACTOR: f32 = 2.0;
const CORE_PERCENTILE: f32 = 0.8;
const SKIRT_LO: f32 = 0.05;
const SKIRT_HI: f32 = 0.25;
const MIN_REGION_PIXELS: usize = 8;
/// Effect pixels are brighter than the median luma outside the hero by this much.
const BG_MARGIN: f32 = 0.01;

fn luma(p: &[f32]) -> f32 {
    0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2]
}

/// Magenta/purple smear (R and B both far above G) or hard clip (one channel saturated, others low).
fn is_skewed(p: &[f32]) -> bool {
    let (r, g, b) = (p[0], p[1], p[2]);
    let rb = r.min(b);
    if rb > SKEW_RATIO * g && rb > SKEW_MIN {
        return true;
    }
    let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
    mx >= CLIP_LEVEL && (r + g + b - mx - mn) < CLIP_OTHERS * mx
}

fn median(mut v: Vec<f32>) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    let mid = v.len() / 2;
    *v.select_nth_unstable_by(mid, f32::total_cmp).1
}

/// Luminance-weighted covariance eigenvalue ratio l1/l2 of pixel coordinates.
fn anisotropy(region: &[usize], lum: &[f32], w: usize) -> f32 {
    let (mut s, mut sx, mut sy, mut sxx, mut syy, mut sxy) = (0f64, 0f64, 0f64, 0f64, 0f64, 0f64);
    for &i in region {
        let (wt, x, y) = (lum[i] as f64, (i % w) as f64, (i / w) as f64);
        s += wt;
        sx += wt * x;
        sy += wt * y;
        sxx += wt * x * x;
        syy += wt * y * y;
        sxy += wt * x * y;
    }
    if s <= 0.0 {
        return f32::MAX;
    }
    let (mx, my) = (sx / s, sy / s);
    let (cxx, cyy, cxy) = (sxx / s - mx * mx, syy / s - my * my, sxy / s - mx * my);
    let half = (cxx + cyy) / 2.0;
    let d = (((cxx - cyy) / 2.0).powi(2) + cxy * cxy).sqrt();
    ((half + d) / (half - d).max(1e-6)) as f32
}

/// 4 significant digits (an exact power of ten on both sides, so the result prints short).
fn round4(v: f64) -> f64 {
    if v == 0.0 || !v.is_finite() {
        return v;
    }
    let e = 3 - v.abs().log10().floor() as i32;
    if e >= 0 {
        let p = 10f64.powi(e);
        (v * p).round() / p
    } else {
        let p = 10f64.powi(-e);
        (v / p).round() * p
    }
}

/// Adds the finite `v` as `name` (a non-finite number would not be valid JSON).
fn put(out: &mut Vec<(&'static str, f64)>, name: &'static str, v: f64) {
    if v.is_finite() {
        out.push((name, round4(v)));
    }
}

/// `DEFOCUS_RATIO` from the DOF blur radius `[x, y]` at the subject's sharpest depth and the subject's on-screen
/// `[width, height]`, both in output pixels. A blur under `MIN_BLUR_PX` changes no pixel, so it measures 0.
pub fn defocus(blur_px: [f64; 2], size_px: [f64; 2]) -> Option<(&'static str, f64)> {
    let ratio = if blur_px[0].max(blur_px[1]) < MIN_BLUR_PX {
        0.0
    } else {
        (0..2)
            .map(|i| 2.0 * blur_px[i] / size_px[i].max(1.0))
            .fold(0.0, f64::max)
    };
    ratio.is_finite().then(|| (DEFOCUS_RATIO, round4(ratio)))
}

/// Codes from the request's `probe_thresholds` (`thresholds`: name -> `{min?, max?}`): a measurement whose number is
/// below `min` or above `max` is a code unless `allow` (`intent_allow` / `--allow`) names it; a bounded name with no
/// number on this frame is listed in `unmeasured`. Without thresholds nothing is judged.
pub fn judge(report: &mut ProbeReport, thresholds: &J, allow: &[String]) {
    report.violations.clear();
    report.unmeasured.clear();
    let Ok(bounds) = thresholds.obj() else {
        return;
    };
    for (name, range) in bounds {
        match report.numbers.iter().find(|(n, _)| n == name) {
            Some(&(code, v)) => {
                let out = range["min"].f().is_ok_and(|lo| v < lo)
                    || range["max"].f().is_ok_and(|hi| v > hi);
                if out && !is_allowed(code, allow) {
                    report.violations.push(ProbeViolation { code });
                }
            }
            None => report.unmeasured.push(name.clone()),
        }
    }
}

/// The frame's numbers (see the name constants). `mask_id != 0` is the hero.
pub fn measure(view: &FrameAovView) -> ProbeReport {
    let w = view.width as usize;
    let n = w * view.height as usize;
    let px = view.linear_hdr_rgba;
    let mut out = Vec::new();
    if n == 0 || px.len() < n * 4 {
        return ProbeReport::default();
    }
    let at = |i: usize| &px[4 * i..4 * i + 3];
    let lum: Vec<f32> = (0..n).map(|i| luma(at(i))).collect();
    let share = |count: usize, of: usize| count as f64 / of as f64;
    let white = |i: usize| at(i).iter().all(|&c| c >= CLIP_WHITE);
    let black = |i: usize| lum[i] <= BLACK_LUMA;

    put(
        &mut out,
        CLIPPED,
        share((0..n).filter(|&i| white(i)).count(), n),
    );
    put(
        &mut out,
        BLACK,
        share((0..n).filter(|&i| black(i)).count(), n),
    );

    let has_mask = view.mask_id.len() >= n;
    let hero: Vec<usize> = (0..n)
        .filter(|&i| has_mask && view.mask_id[i] != 0)
        .collect();
    let covered: Vec<usize>;
    let subject = if hero.len() >= MIN_REGION_PIXELS || view.depth.len() < n {
        &hero
    } else {
        covered = (0..n).filter(|&i| view.depth[i] != 0.0).collect();
        &covered
    };
    if subject.len() >= MIN_REGION_PIXELS {
        let of = subject.len();
        put(
            &mut out,
            SUBJECT_CLIPPED,
            share(subject.iter().filter(|&&i| white(i)).count(), of),
        );
        put(
            &mut out,
            SUBJECT_BLACK,
            share(subject.iter().filter(|&&i| black(i)).count(), of),
        );
    }

    let lit = lum.iter().filter(|&&l| l > LIT_FLOOR).count();
    if lit > 0 {
        let skewed = (0..n)
            .filter(|&i| lum[i] > LIT_FLOOR && is_skewed(at(i)))
            .count();
        put(&mut out, CHROMA_SKEW, share(skewed, lit));
    }

    if !hero.is_empty() {
        let med = median(hero.iter().map(|&i| lum[i]).collect());
        let dom = hero
            .iter()
            .filter(|&&i| lum[i] > HERO_LUM_FACTOR * med && is_skewed(at(i)))
            .count();
        put(&mut out, HERO_OCCLUSION, share(dom, hero.len()));
    }

    // The effect layer: pixels outside the hero brighter than the median there.
    let outside: Vec<usize> = (0..n)
        .filter(|&i| !has_mask || view.mask_id[i] == 0)
        .collect();
    let bg = median(outside.iter().map(|&i| lum[i]).collect());
    let effect: Vec<usize> = outside
        .into_iter()
        .filter(|&i| lum[i] > bg + BG_MARGIN)
        .collect();
    if effect.len() >= MIN_REGION_PIXELS {
        let mut el: Vec<f32> = effect.iter().map(|&i| lum[i]).collect();
        let rank = ((el.len() as f32 * CORE_PERCENTILE) as usize).min(el.len() - 1);
        let p80 = *el.select_nth_unstable_by(rank, f32::total_cmp).1;
        let core: Vec<usize> = effect.iter().copied().filter(|&i| lum[i] >= p80).collect();
        let core_mean = core.iter().map(|&i| lum[i]).sum::<f32>() / core.len() as f32;
        if core_mean > 0.0 {
            let skirt = el
                .iter()
                .filter(|&&l| l >= SKIRT_LO * core_mean && l <= SKIRT_HI * core_mean)
                .count();
            put(&mut out, SKIRT_SPILL, share(skirt, core.len()));
        }
        if core.len() >= MIN_REGION_PIXELS {
            put(&mut out, HALO_ANISOTROPY, anisotropy(&core, &lum, w) as f64);
        }
    }

    ProbeReport {
        numbers: out,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::parse;

    fn frame(w: usize, h: usize, f: impl Fn(usize, usize) -> [f32; 3]) -> Vec<f32> {
        let mut v = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            for x in 0..w {
                let c = f(x, y);
                v.extend_from_slice(&[c[0], c[1], c[2], 1.0]);
            }
        }
        v
    }

    fn get(r: &ProbeReport, name: &str) -> Option<f64> {
        r.numbers.iter().find(|(n, _)| *n == name).map(|p| p.1)
    }

    fn purple_halo(w: usize, h: usize) -> Vec<f32> {
        frame(w, h, |x, y| {
            let d2 = ((x as f32 - 32.0).powi(2) + (y as f32 - 32.0).powi(2)) / (2.0 * 64.0);
            let f = (-d2).exp();
            [f + 0.01, 0.1 * f + 0.01, f + 0.01]
        })
    }

    fn view<'a>(w: usize, h: usize, rgba: &'a [f32], mask: &'a [u16]) -> FrameAovView<'a> {
        FrameAovView {
            width: w as u32,
            height: h as u32,
            linear_hdr_rgba: rgba,
            depth: &[],
            mask_id: mask,
        }
    }

    #[test]
    fn a_round_purple_halo_measures_skewed_and_round_with_no_codes() {
        let rgba = purple_halo(64, 64);
        let r = measure(&view(64, 64, &rgba, &[]));
        assert!(get(&r, CHROMA_SKEW).unwrap() > 0.03, "{r:?}");
        assert!(get(&r, HALO_ANISOTROPY).unwrap() < 2.5, "{r:?}");
        assert!(get(&r, HERO_OCCLUSION).is_none(), "no hero mask");
        assert!(r.violations.is_empty());
        assert_eq!(r.to_json()["probe"]["codes"], J::Null);
    }

    #[test]
    fn a_directional_cone_is_anisotropic() {
        let (w, h) = (96usize, 48usize);
        let rgba = frame(w, h, |x, y| {
            let (dx, dy) = (x as f32 - 48.0, y as f32 - 24.0);
            let f = (-(dx * dx) / (2.0 * 400.0) - (dy * dy) / (2.0 * 9.0)).exp();
            [0.8 * f, 0.4 * f, 0.1 * f]
        });
        let r = measure(&view(w, h, &rgba, &[]));
        assert!(get(&r, HALO_ANISOTROPY).unwrap() > 2.5, "{r:?}");
    }

    #[test]
    fn thresholds_make_codes_and_allow_drops_them() {
        let rgba = purple_halo(64, 64);
        let mut r = measure(&view(64, 64, &rgba, &[]));
        let t = parse(br#"{"chroma_skew":{"max":0.03},"halo_anisotropy":{"min":2.5},"clipped":{"max":1},"hero_occlusion":{"max":0.1}}"#).unwrap();
        let mut plain = r.clone();
        judge(&mut plain, &J::Null, &[]);
        assert_eq!(plain, r, "no thresholds, no judgment");
        let mut judged = r.clone();
        judge(&mut judged, &t, &[]);
        let codes: Vec<&str> = judged.violations.iter().map(|v| v.code).collect();
        assert_eq!(codes, [CHROMA_SKEW, HALO_ANISOTROPY]);
        assert_eq!(judged.unmeasured, [HERO_OCCLUSION]);
        let j = judged.to_json();
        assert_eq!(j["probe"]["codes"].items().unwrap().len(), 2);
        assert_eq!(
            j["probe"]["unmeasured"].items().unwrap()[0].s().unwrap(),
            HERO_OCCLUSION
        );
        judge(&mut judged, &J::Null, &[]);
        assert_eq!(judged, plain);
        judge(&mut r, &t, &["Chroma_Skew".to_string()]);
        assert_eq!(
            r.violations,
            [ProbeViolation {
                code: HALO_ANISOTROPY
            }]
        );
    }

    /// A 32x32 frame of `bg` with a 4x4 hero of `fg` (16 px, 1.6% of the frame).
    fn subject_on(fg: [f32; 3], bg: [f32; 3]) -> ProbeReport {
        let (w, h) = (32usize, 32usize);
        let inside = |x: usize, y: usize| (14..18).contains(&x) && (14..18).contains(&y);
        let rgba = frame(w, h, |x, y| if inside(x, y) { fg } else { bg });
        let mask: Vec<u16> = (0..w * h)
            .map(|i| u16::from(inside(i % w, i / w)))
            .collect();
        measure(&view(w, h, &rgba, &mask))
    }

    #[test]
    fn exposure_is_measured_on_the_frame_and_on_the_subject() {
        let blown = subject_on([1.0; 3], [0.02; 3]);
        assert_eq!(get(&blown, SUBJECT_CLIPPED), Some(1.0));
        assert_eq!(get(&blown, CLIPPED), Some(round4(16.0 / 1024.0)));
        assert_eq!(get(&blown, SUBJECT_BLACK), Some(0.0));
        let dark = subject_on([0.0; 3], [0.5; 3]);
        assert_eq!(get(&dark, SUBJECT_BLACK), Some(1.0));
        assert_eq!(get(&dark, HERO_OCCLUSION), Some(0.0));
        // no hero mask, no depth: no subject numbers
        let rgba = frame(16, 16, |_, _| [0.0; 3]);
        let none = measure(&view(16, 16, &rgba, &[]));
        assert_eq!(get(&none, BLACK), Some(1.0));
        assert_eq!(get(&none, SUBJECT_BLACK), None);
        // no hero mask: the subject is what a surface covers (depth != 0; the renderers write 0 for sky)
        let (w, h) = (32usize, 32usize);
        let inside = |i: usize| (12..20).contains(&(i % w)) && (12..20).contains(&(i / w));
        let rgba = frame(w, h, |x, y| {
            if inside(y * w + x) {
                [0.3; 3]
            } else {
                [0.0; 3]
            }
        });
        let depth: Vec<f32> = (0..w * h)
            .map(|i| if inside(i) { 1.0 } else { 0.0 })
            .collect();
        let lit = measure(&FrameAovView {
            width: w as u32,
            height: h as u32,
            linear_hdr_rgba: &rgba,
            depth: &depth,
            mask_id: &[],
        });
        assert_eq!(get(&lit, SUBJECT_BLACK), Some(0.0));
    }

    #[test]
    fn defocus_ratio_is_blur_diameter_over_subject_size() {
        let ratio = |blur, size| defocus(blur, size).unwrap().1;
        assert_eq!(
            defocus([16.0, 16.0], [40.0, 40.0]),
            Some((DEFOCUS_RATIO, 0.8))
        );
        assert!(ratio([16.0, 16.0], [11.0, 11.0]) > 2.0);
        // the thin axis decides: a tall 4 px wide pole under an 8 px blur
        assert_eq!(ratio([8.0, 8.0], [4.0, 300.0]), 4.0);
        // sub-pixel blur changes nothing on screen, however small the subject
        assert_eq!(ratio([0.4, 0.4], [0.5, 0.5]), 0.0);
    }

    #[test]
    fn numbers_round_to_four_digits() {
        assert_eq!(round4(0.031249999), 0.03125);
        assert_eq!(round4(12345.6), 12350.0);
        assert_eq!(round4(0.0), 0.0);
    }
}
