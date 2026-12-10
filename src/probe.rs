//! Universal frame probe with zero-declaration fallbacks.
use crate::contract_types::{
    ExpectedShape, FrameAovView, MaskSpec, ParamSpec, PassTag, ProbeReport, ProbeViolation,
    SuggestedPatch, is_allowed,
};
use crate::json::J;

const CHROMATIC_SKEW: &str = "CHROMATIC_SKEW";
const HERO_OCCLUSION: &str = "HERO_OCCLUSION";
const SKIRT_SPILL_EXCEEDED: &str = "SKIRT_SPILL_EXCEEDED";
const ISOTROPIC_HALO_BLEED: &str = "ISOTROPIC_HALO_BLEED";
pub(crate) const SUBJECT_DEFOCUSED: &str = "SUBJECT_DEFOCUSED";
const HIGHLIGHT_CLIPPED: &str = "HIGHLIGHT_CLIPPED";
const UNDEREXPOSED: &str = "UNDEREXPOSED";
const CODES: [&str; 7] = [
    CHROMATIC_SKEW,
    HERO_OCCLUSION,
    SKIRT_SPILL_EXCEEDED,
    ISOTROPIC_HALO_BLEED,
    SUBJECT_DEFOCUSED,
    HIGHLIGHT_CLIPPED,
    UNDEREXPOSED,
];
/// A pixel clips white when all three channels reach 250/255 (sRGB), linearized: readability's clip rule.
const CLIP_WHITE: f32 = 0.9560;
/// Share of the subject (else the frame) that may clip white: readability's `hdr_highlight_clipping` 5%.
const CLIP_MAX_FRACTION: f32 = 0.05;
/// A pixel is black at display luma <= 0.03 (`frame_probe::metrics` `bg_dark_ratio`), as linear luminance.
const BLACK_LUMA: f32 = 0.03 / 12.92;
/// Underexposed when fewer than 5% of the subject's pixels rise above black: the clip rule mirrored.
const BLACK_MAX_FRACTION: f32 = 1.0 - CLIP_MAX_FRACTION;
/// Blur diameter over the subject's on-screen width (or height) at which it is lost: a blur disk at least as wide
/// as the subject mixes every subject pixel with what lies around it, so no part keeps its full contrast or outline.
const DEFOCUS_RATIO: f64 = 1.0;
/// Below a 1 px radius the DOF passes leave the pixel as it is (they round to whole pixels or skip under 0.35 px).
const MIN_BLUR_PX: f64 = 1.0;

const LIT_FLOOR: f32 = 0.05;
const SKEW_RATIO: f32 = 1.6;
const SKEW_MIN: f32 = 0.25;
const CLIP_LEVEL: f32 = 1.0;
const CLIP_OTHERS: f32 = 0.25;
const SKEW_MAX_FRACTION: f32 = 0.03;
const HERO_LUM_FACTOR: f32 = 2.0;
const HERO_MAX_FRACTION: f32 = 0.10;
const CORE_PERCENTILE: f32 = 0.8;
const SKIRT_LO: f32 = 0.05;
const SKIRT_HI: f32 = 0.25;
const DEFAULT_MAX_SPILL: f32 = 6.0;
const DEFAULT_MIN_ANISOTROPY: f32 = 2.5;
const MIN_REGION_PIXELS: usize = 8;
const BG_MARGIN: f32 = 0.01;

#[derive(Clone, Copy)]
enum Act {
    Reduce,
    Shrink,
    Raise,
}

impl Act {
    fn apply(self, spec: &ParamSpec, from: f32) -> f32 {
        let to = match self {
            Act::Reduce if spec.log_scale => from * 0.7,
            Act::Reduce => from - spec.jnd_step,
            Act::Shrink => from * 0.75,
            Act::Raise => from + 2.0 * spec.jnd_step,
        };
        to.max(spec.min).min(spec.max)
    }
    fn verb(self) -> &'static str {
        match self {
            Act::Reduce => "reduce",
            Act::Shrink => "shrink",
            Act::Raise => "raise",
        }
    }
}

type Rules = &'static [(&'static [&'static str], Act)];
const REDUCE_RULES: Rules = &[
    (
        &["gain", "intensity", "emission", "density", "exposure", "exp"],
        Act::Reduce,
    ),
    (&["radius"], Act::Shrink),
    (&["falloff"], Act::Raise),
];
const HALO_RULES: Rules = &[
    (&["falloff", "exp", "power", "sharpness"], Act::Raise),
    (&["radius"], Act::Shrink),
];
const DEFOCUS_RULES: Rules = &[(&["aperture"], Act::Reduce)];
const RAISE_RULES: Rules = &[(&["exposure", "intensity", "gain"], Act::Raise)];

/// Does the lowercased param `name` carry pattern `pat`? `exp` names an exponent, never `exposure` (a light scale,
/// matched by its own pattern), as in `shader_contract::heuristic`.
fn names(name: &str, pat: &str) -> bool {
    name.contains(pat) && !(pat == "exp" && name.contains("exposure"))
}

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
    v.sort_by(f32::total_cmp);
    v.get(v.len() / 2).copied().unwrap_or(0.0)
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

/// How far a verdict is past its limits, comparable across codes: 0 for a clean report, above 1 per violation
/// (its score over the code's limit; halo anisotropy and nothing else is lower-is-worse, so it is inverted).
/// The one weighing of probe violations: explore's hint and the ledger's best step both rank with it.
/// A code the probe does not measure (explore's RENDER_FAILED, PATCH_REJECTED) is infinite.
/// shortcut: skirt and halo use the default limits (the shot probe passes no declared masks); upgrade if masks reach it.
pub fn severity(report: &ProbeReport) -> f32 {
    report
        .violations
        .iter()
        .map(|v| match v.code {
            CHROMATIC_SKEW => v.score / SKEW_MAX_FRACTION,
            HERO_OCCLUSION => v.score / HERO_MAX_FRACTION,
            SKIRT_SPILL_EXCEEDED => v.score / DEFAULT_MAX_SPILL,
            ISOTROPIC_HALO_BLEED => DEFAULT_MIN_ANISOTROPY / v.score.max(1e-3),
            SUBJECT_DEFOCUSED => v.score / DEFOCUS_RATIO as f32,
            HIGHLIGHT_CLIPPED => v.score / CLIP_MAX_FRACTION,
            UNDEREXPOSED => v.score / BLACK_MAX_FRACTION,
            _ => f32::INFINITY,
        })
        .sum()
}

/// At most 2 patches for `violations`, from active params with their current values (declared or auto-inferred, may be empty).
/// `admit(param, to)` is the job's patch rule: the value to offer (e.g. snapped to an integer field), or None when the job
/// cannot take it; the next matching param is tried instead.
pub fn suggest_patches(
    violations: &[ProbeViolation],
    params: &[(ParamSpec, f32)],
    admit: &dyn Fn(&str, f32) -> Option<f32>,
) -> Vec<SuggestedPatch> {
    let mut out: Vec<SuggestedPatch> = Vec::new();
    for v in violations {
        if out.len() >= 2 {
            break;
        }
        let rules = match v.code {
            ISOTROPIC_HALO_BLEED => HALO_RULES,
            SUBJECT_DEFOCUSED => DEFOCUS_RULES,
            UNDEREXPOSED => RAISE_RULES,
            _ => REDUCE_RULES,
        };
        let found = rules.iter().find_map(|(pats, act)| {
            params.iter().find_map(|(spec, from)| {
                let name = spec.name.to_lowercase();
                if !pats.iter().any(|p| names(&name, p))
                    || out.iter().any(|o| o.param == spec.name)
                {
                    return None;
                }
                let to = admit(&spec.name, act.apply(spec, *from))?;
                (to != *from).then(|| SuggestedPatch {
                    param: spec.name.clone(),
                    from: *from,
                    to,
                    reason: format!("{}: {} {}", v.code, act.verb(), spec.name),
                })
            })
        });
        out.extend(found);
    }
    out
}

/// Violations parsed back from a `shot` response's `"probe"` value (`"ok"` or `{CODE: score}`); None when absent.
pub fn parse_violations(probe: &J) -> Option<Vec<ProbeViolation>> {
    if probe.s().ok() == Some("ok") {
        return Some(Vec::new());
    }
    let J::Obj(codes) = probe else { return None };
    Some(
        codes
            .iter()
            .filter_map(|(k, v)| {
                Some(ProbeViolation {
                    code: CODES.into_iter().find(|c| c == k)?,
                    score: v.f().ok()? as f32,
                    detail: String::new(),
                })
            })
            .collect(),
    )
}

/// `SUBJECT_DEFOCUSED` from the DOF blur radius `[x, y]` at the subject's sharpest depth and the subject's on-screen
/// `[width, height]`, both in output pixels; score is the larger blur-diameter-to-size ratio of the two axes.
pub fn subject_defocus(blur_px: [f64; 2], size_px: [f64; 2]) -> Option<ProbeViolation> {
    let ratio = (0..2)
        .map(|i| 2.0 * blur_px[i] / size_px[i].max(1.0))
        .fold(0.0, f64::max);
    (blur_px[0].max(blur_px[1]) >= MIN_BLUR_PX && ratio >= DEFOCUS_RATIO).then(|| ProbeViolation {
        code: SUBJECT_DEFOCUSED,
        score: ratio as f32,
        detail: format!(
            "DOF blur {:.1}x{:.1} px radius on a {:.0}x{:.0} px subject",
            blur_px[0], blur_px[1], size_px[0], size_px[1]
        ),
    })
}

/// `tags` maps mask ids to pass kinds; `masks` are declared @mask specs (may be empty).
/// Patches are left empty: only the caller knows the tunable params (see `suggest_patches`).
pub fn evaluate_frame_probe(
    view: &FrameAovView,
    tags: &[(u16, PassTag)],
    masks: &[MaskSpec],
    allowed_codes: &[String],
) -> ProbeReport {
    let w = view.width as usize;
    let n = w * view.height as usize;
    let px = view.linear_hdr_rgba;
    if n == 0 || px.len() < n * 4 {
        return ProbeReport::default();
    }
    let has_mask = view.mask_id.len() >= n;
    let at = |i: usize| &px[4 * i..4 * i + 3];
    let kind = |i: usize| -> Option<PassTag> {
        if !has_mask {
            return None;
        }
        let id = view.mask_id[i];
        tags.iter()
            .find(|t| t.0 == id)
            .map(|t| t.1)
            .or_else(|| {
                masks
                    .iter()
                    .find(|m| m.mask_id == id)
                    .and_then(|m| match m.shape {
                        ExpectedShape::SolidHero => Some(PassTag::OpaqueHero),
                        ExpectedShape::DirectionalCone { .. } => Some(PassTag::AdditiveDirectional),
                        ExpectedShape::BoundedVolume { .. } => Some(PassTag::AlphaVolume),
                        ExpectedShape::AutoPassInferred => None,
                    })
            })
            .or(Some(if id == 0 {
                PassTag::Background
            } else {
                PassTag::OpaqueHero
            }))
    };
    let lum: Vec<f32> = (0..n).map(|i| luma(at(i))).collect();
    let mut violations: Vec<ProbeViolation> = Vec::new();

    // 1. chromatic skew over lit pixels of the whole frame
    let lit = lum.iter().filter(|&&l| l > LIT_FLOOR).count();
    let skewed = (0..n)
        .filter(|&i| lum[i] > LIT_FLOOR && is_skewed(at(i)))
        .count();
    let skew_frac = skewed as f32 / lit.max(1) as f32;
    let chroma_tripped = lit > 0 && skew_frac > SKEW_MAX_FRACTION;
    if chroma_tripped {
        violations.push(ProbeViolation {
            code: CHROMATIC_SKEW,
            score: skew_frac,
            detail: format!(
                "{:.1}% of lit pixels are magenta/clipped",
                skew_frac * 100.0
            ),
        });
    }

    // 2. hero dominated by bright chroma-skewed contribution (no mask: `kind` is None, no hero)
    let hero: Vec<usize> = (0..n)
        .filter(|&i| kind(i) == Some(PassTag::OpaqueHero))
        .collect();
    if !hero.is_empty() {
        let med = median(hero.iter().map(|&i| lum[i]).collect());
        let dom = hero
            .iter()
            .filter(|&&i| lum[i] > HERO_LUM_FACTOR * med && is_skewed(at(i)))
            .count();
        let frac = dom as f32 / hero.len() as f32;
        if frac > HERO_MAX_FRACTION {
            violations.push(ProbeViolation {
                code: HERO_OCCLUSION,
                score: frac,
                detail: format!(
                    "{:.1}% of hero pixels overwhelmed by effect light",
                    frac * 100.0
                ),
            });
        }
    }

    // 3. skirt spill on the effect layer
    let effect: Vec<usize> = if has_mask {
        (0..n)
            .filter(|&i| {
                matches!(
                    kind(i),
                    Some(
                        PassTag::AdditiveDirectional | PassTag::AdditiveOmni | PassTag::AlphaVolume
                    )
                )
            })
            .collect()
    } else {
        let bg = median(lum.clone());
        (0..n).filter(|&i| lum[i] > bg + BG_MARGIN).collect()
    };
    let mut p80 = f32::MAX;
    if effect.len() >= MIN_REGION_PIXELS {
        let mut el: Vec<f32> = effect.iter().map(|&i| lum[i]).collect();
        el.sort_by(f32::total_cmp);
        p80 = el[((el.len() as f32 * CORE_PERCENTILE) as usize).min(el.len() - 1)];
        let core: Vec<f32> = el.iter().copied().filter(|&l| l >= p80).collect();
        let core_mean = core.iter().sum::<f32>() / core.len() as f32;
        if core_mean > 0.0 {
            let skirt = el
                .iter()
                .filter(|&&l| l >= SKIRT_LO * core_mean && l <= SKIRT_HI * core_mean)
                .count();
            let ratio = skirt as f32 / core.len() as f32;
            let max_spill = masks
                .iter()
                .filter_map(|m| match m.shape {
                    ExpectedShape::BoundedVolume { max_spill } => Some(max_spill),
                    _ if m.max_spill > 0.0 => Some(m.max_spill),
                    _ => None,
                })
                .min_by(f32::total_cmp)
                .unwrap_or(DEFAULT_MAX_SPILL);
            if ratio > max_spill {
                violations.push(ProbeViolation {
                    code: SKIRT_SPILL_EXCEEDED,
                    score: ratio,
                    detail: format!("skirt/core area {ratio:.1} > {max_spill:.1}"),
                });
            }
        }
    }

    // 4. isotropic halo where a directional cone is expected
    let halo: Vec<usize> = if has_mask {
        (0..n)
            .filter(|&i| kind(i) == Some(PassTag::AdditiveDirectional))
            .collect()
    } else if chroma_tripped {
        effect.iter().copied().filter(|&i| lum[i] >= p80).collect()
    } else {
        Vec::new()
    };
    if halo.len() >= MIN_REGION_PIXELS {
        let min_aniso = masks
            .iter()
            .filter_map(|m| match m.shape {
                ExpectedShape::DirectionalCone { min_anisotropy } => Some(min_anisotropy),
                _ => None,
            })
            .min_by(f32::total_cmp)
            .unwrap_or(DEFAULT_MIN_ANISOTROPY);
        let a = anisotropy(&halo, &lum, w);
        if a < min_aniso {
            violations.push(ProbeViolation {
                code: ISOTROPIC_HALO_BLEED,
                score: a,
                detail: format!("anisotropy {a:.2} < {min_aniso:.2}"),
            });
        }
    }

    // 5. exposure of the subject: the hero, else every pixel a surface covers. A small subject on a dark frame
    // is judged on itself, not diluted by the frame; with no subject, clipping reads the whole frame and
    // underexposure is not judged (a black sky around nothing is not a dark subject).
    let subject = if hero.len() >= MIN_REGION_PIXELS {
        hero
    } else {
        let has_depth = view.depth.len() >= n;
        (0..n)
            .filter(|&i| has_depth && view.depth[i] != 0.0)
            .collect()
    };
    let judged = subject.len() >= MIN_REGION_PIXELS;
    let white = |i: usize| at(i).iter().all(|&c| c >= CLIP_WHITE);
    let clipped = if judged {
        subject.iter().filter(|&&i| white(i)).count() as f32 / subject.len() as f32
    } else {
        (0..n).filter(|&i| white(i)).count() as f32 / n as f32
    };
    if clipped > CLIP_MAX_FRACTION {
        violations.push(ProbeViolation {
            code: HIGHLIGHT_CLIPPED,
            score: clipped,
            detail: format!(
                "{:.1}% of the {} clipped white",
                clipped * 100.0,
                if judged { "subject" } else { "frame" }
            ),
        });
    }
    let black = subject.iter().filter(|&&i| lum[i] <= BLACK_LUMA).count() as f32
        / subject.len().max(1) as f32;
    if judged && black > BLACK_MAX_FRACTION {
        violations.push(ProbeViolation {
            code: UNDEREXPOSED,
            score: black,
            detail: format!("{:.1}% of the subject is black", black * 100.0),
        });
    }

    // Filter after measuring: halo detection above depends on chroma_tripped even when CHROMATIC_SKEW is allowed.
    violations.retain(|v| !is_allowed(v.code, allowed_codes));
    ProbeReport {
        violations,
        suggested_patches: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contract_types::CostTier;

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

    fn has(r: &ProbeReport, code: &str) -> bool {
        r.violations.iter().any(|v| v.code == code)
    }

    #[test]
    fn zero_config_round_purple_halo() {
        let (w, h) = (64usize, 64usize);
        let rgba = frame(w, h, |x, y| {
            let d2 = ((x as f32 - 32.0).powi(2) + (y as f32 - 32.0).powi(2)) / (2.0 * 64.0);
            let f = (-d2).exp();
            [f + 0.01, 0.1 * f + 0.01, f + 0.01]
        });
        let view = FrameAovView {
            width: w as u32,
            height: h as u32,
            linear_hdr_rgba: &rgba,
            depth: &[],
            mask_id: &[],
        };
        let spec = ParamSpec {
            name: "glow_gain".into(),
            min: 0.01,
            max: 10.0,
            default: 1.0,
            jnd_step: 0.05,
            log_scale: true,
            cost: CostTier::UniformHot,
            auto_inferred: true,
        };
        let r = evaluate_frame_probe(&view, &[], &[], &[]);
        assert!(has(&r, CHROMATIC_SKEW));
        assert!(has(&r, ISOTROPIC_HALO_BLEED));
        assert!(
            suggest_patches(&r.violations, &[(spec, 1.0)], &|_, to| Some(to))
                .iter()
                .any(|p| p.param == "glow_gain" && p.to < p.from)
        );
    }

    fn purple_halo(w: usize, h: usize) -> Vec<f32> {
        frame(w, h, |x, y| {
            let d2 = ((x as f32 - 32.0).powi(2) + (y as f32 - 32.0).powi(2)) / (2.0 * 64.0);
            let f = (-d2).exp();
            [f + 0.01, 0.1 * f + 0.01, f + 0.01]
        })
    }

    fn halo_params() -> Vec<(ParamSpec, f32)> {
        let gain = ParamSpec {
            name: "glow_gain".into(),
            min: 0.01,
            max: 10.0,
            default: 1.0,
            jnd_step: 0.05,
            log_scale: true,
            cost: CostTier::UniformHot,
            auto_inferred: true,
        };
        let fall = ParamSpec {
            name: "falloff".into(),
            min: 0.5,
            max: 8.0,
            default: 1.0,
            jnd_step: 0.25,
            log_scale: false,
            cost: CostTier::UniformHot,
            auto_inferred: true,
        };
        vec![(gain, 1.0), (fall, 1.0)]
    }

    #[test]
    fn allow_filters_codes_and_patches() {
        let rgba = purple_halo(64, 64);
        let view = FrameAovView {
            width: 64,
            height: 64,
            linear_hdr_rgba: &rgba,
            depth: &[],
            mask_id: &[],
        };
        let r = evaluate_frame_probe(&view, &[], &[], &["chromatic_skew".to_string()]);
        assert!(!has(&r, CHROMATIC_SKEW));
        assert!(has(&r, ISOTROPIC_HALO_BLEED));
        let patches = suggest_patches(&r.violations, &halo_params(), &|_, to| Some(to));
        assert!(!patches.is_empty());
        assert!(patches.iter().all(|p| !p.reason.contains(CHROMATIC_SKEW)));
    }

    #[test]
    fn allow_all_is_ok() {
        let rgba = purple_halo(64, 64);
        let view = FrameAovView {
            width: 64,
            height: 64,
            linear_hdr_rgba: &rgba,
            depth: &[],
            mask_id: &[],
        };
        let allow = [
            "Chromatic_Skew".to_string(),
            "Isotropic_Halo_Bleed".to_string(),
        ];
        let r = evaluate_frame_probe(&view, &[], &[], &allow);
        assert!(r.is_ok());
        assert_eq!(r.to_json().dump(), r#"{"probe":"ok"}"#);
    }

    #[test]
    fn directional_cone_is_not_isotropic() {
        let (w, h) = (96usize, 48usize);
        let cone = |x: usize, y: usize| {
            let (dx, dy) = (x as f32 - 48.0, y as f32 - 24.0);
            (-(dx * dx) / (2.0 * 400.0) - (dy * dy) / (2.0 * 9.0)).exp()
        };
        let rgba = frame(w, h, |x, y| {
            let f = cone(x, y);
            [0.8 * f, 0.4 * f, 0.1 * f]
        });
        let mask: Vec<u16> = (0..w * h)
            .map(|i| u16::from(cone(i % w, i / w) > 0.05))
            .collect();
        let view = FrameAovView {
            width: w as u32,
            height: h as u32,
            linear_hdr_rgba: &rgba,
            depth: &[],
            mask_id: &mask,
        };
        let r = evaluate_frame_probe(&view, &[(1, PassTag::AdditiveDirectional)], &[], &[]);
        assert!(!has(&r, ISOTROPIC_HALO_BLEED));
    }

    #[test]
    fn clean_grey_hero_is_silent() {
        let (w, h) = (32usize, 32usize);
        let inside = |x: usize, y: usize| (8..24).contains(&x) && (8..24).contains(&y);
        let rgba = frame(w, h, |x, y| if inside(x, y) { [0.5; 3] } else { [0.02; 3] });
        let mask: Vec<u16> = (0..w * h)
            .map(|i| u16::from(inside(i % w, i / w)))
            .collect();
        let view = FrameAovView {
            width: w as u32,
            height: h as u32,
            linear_hdr_rgba: &rgba,
            depth: &[],
            mask_id: &mask,
        };
        let r = evaluate_frame_probe(&view, &[(1, PassTag::OpaqueHero)], &[], &[]);
        assert!(r.is_ok());
        assert_eq!(r.to_json().dump(), r#"{"probe":"ok"}"#);
    }

    /// A 32x32 frame of `bg` with a 4x4 first-actor subject of `fg` (16 px, 1.6% of the frame).
    fn subject_on(fg: [f32; 3], bg: [f32; 3]) -> ProbeReport {
        let (w, h) = (32usize, 32usize);
        let inside = |x: usize, y: usize| (14..18).contains(&x) && (14..18).contains(&y);
        let rgba = frame(w, h, |x, y| if inside(x, y) { fg } else { bg });
        let mask: Vec<u16> = (0..w * h)
            .map(|i| u16::from(inside(i % w, i / w)))
            .collect();
        let view = FrameAovView {
            width: w as u32,
            height: h as u32,
            linear_hdr_rgba: &rgba,
            depth: &[],
            mask_id: &mask,
        };
        evaluate_frame_probe(&view, &[(1, PassTag::OpaqueHero)], &[], &[])
    }

    fn whole(c: [f32; 3]) -> ProbeReport {
        let rgba = frame(16, 16, |_, _| c);
        let view = FrameAovView {
            width: 16,
            height: 16,
            linear_hdr_rgba: &rgba,
            depth: &[],
            mask_id: &[],
        };
        evaluate_frame_probe(&view, &[], &[], &[])
    }

    #[test]
    fn exposure_is_judged_on_the_subject() {
        // a blown-out subject is clipped although 98% of the frame is fine
        let blown = subject_on([1.0; 3], [0.02; 3]);
        assert!(has(&blown, HIGHLIGHT_CLIPPED) && !has(&blown, UNDEREXPOSED), "{blown:?}");
        let dark = subject_on([0.0; 3], [0.5; 3]);
        assert!(has(&dark, UNDEREXPOSED) && !has(&dark, HIGHLIGHT_CLIPPED), "{dark:?}");
        let fine = subject_on([0.5; 3], [0.02; 3]);
        assert!(!has(&fine, UNDEREXPOSED) && !has(&fine, HIGHLIGHT_CLIPPED), "{fine:?}");
        // no subject: a white frame still clips, a black one (empty sky) is not underexposed
        assert!(has(&whole([1.0; 3]), HIGHLIGHT_CLIPPED));
        assert!(!has(&whole([0.0; 3]), UNDEREXPOSED));
        // no hero mask: the subject is what a surface covers (depth != 0; the renderers write 0 for sky)
        let on_sky = |fg: [f32; 3]| {
            let (w, h) = (32usize, 32usize);
            let inside = |i: usize| (12..20).contains(&(i % w)) && (12..20).contains(&(i / w));
            let rgba = frame(w, h, |x, y| if inside(y * w + x) { fg } else { [0.0; 3] });
            let depth: Vec<f32> = (0..w * h).map(|i| if inside(i) { 1.0 } else { 0.0 }).collect();
            let view = FrameAovView {
                width: w as u32,
                height: h as u32,
                linear_hdr_rgba: &rgba,
                depth: &depth,
                mask_id: &[],
            };
            evaluate_frame_probe(&view, &[], &[], &[])
        };
        assert!(!has(&on_sky([0.3; 3]), UNDEREXPOSED), "a lit ship on a black sky");
        assert!(has(&on_sky([0.0; 3]), UNDEREXPOSED), "an unlit ship on a black sky");
    }

    #[test]
    fn severity_weighs_each_code_by_its_limit() {
        let one = |code, score| ProbeReport {
            violations: vec![ProbeViolation {
                code,
                score,
                detail: String::new(),
            }],
            suggested_patches: Vec::new(),
        };
        assert_eq!(severity(&ProbeReport::default()), 0.0);
        // twice the 5% clip limit is twice as bad as just past it
        assert!((severity(&one(HIGHLIGHT_CLIPPED, 0.10)) - 2.0).abs() < 1e-4);
        // a rounder halo (lower anisotropy) is the worse one
        assert!(severity(&one(ISOTROPIC_HALO_BLEED, 1.1)) > severity(&one(ISOTROPIC_HALO_BLEED, 1.3)));
        assert!(severity(&one(ISOTROPIC_HALO_BLEED, 1.3)) > 1.0);
        assert_eq!(severity(&one("RENDER_FAILED", 1.0)), f32::INFINITY);
    }

    #[test]
    fn a_refused_patch_moves_to_the_next_param() {
        let skew = [ProbeViolation {
            code: CHROMATIC_SKEW,
            score: 0.4,
            detail: String::new(),
        }];
        // the job cannot take glow_gain; the falloff patch is offered at the value the job admits
        let admit = |name: &str, to: f32| (name != "glow_gain").then_some(to.round());
        let p = suggest_patches(&skew, &halo_params(), &admit);
        assert_eq!(p.len(), 1);
        assert_eq!((p[0].param.as_str(), p[0].to), ("falloff", 2.0));
        // underexposure raises a light scale, never an exponent named like it
        let exposure = ParamSpec {
            name: "exposure".into(),
            min: 0.1,
            max: 8.0,
            default: 1.0,
            jnd_step: 0.1,
            log_scale: true,
            cost: CostTier::UniformHot,
            auto_inferred: true,
        };
        let dark = [ProbeViolation {
            code: UNDEREXPOSED,
            score: 0.99,
            detail: String::new(),
        }];
        let up = suggest_patches(&dark, &[(exposure.clone(), 1.0)], &|_, to| Some(to));
        assert!(up.len() == 1 && up[0].to > 1.0, "{up:?}");
        let halo = [ProbeViolation {
            code: ISOTROPIC_HALO_BLEED,
            score: 1.1,
            detail: String::new(),
        }];
        assert!(suggest_patches(&halo, &[(exposure, 1.0)], &|_, to| Some(to)).is_empty());
    }

    #[test]
    fn subject_defocused_when_blur_is_as_wide_as_the_subject() {
        // a 40 px subject under a 16 px radius blur keeps a sharp core; under a 16 px blur an 11 px one is lost
        assert_eq!(subject_defocus([16.0, 16.0], [40.0, 40.0]), None);
        let lost = subject_defocus([16.0, 16.0], [11.0, 11.0]).unwrap();
        assert_eq!(lost.code, SUBJECT_DEFOCUSED);
        assert!(lost.score > 2.0, "{}", lost.score);
        // the thin axis decides: a tall 4 px wide pole under an 8 px blur is lost
        assert!(subject_defocus([8.0, 8.0], [4.0, 300.0]).is_some());
        // sub-pixel blur changes nothing on screen, however small the subject
        assert_eq!(subject_defocus([0.4, 0.4], [0.5, 0.5]), None);
        let r = ProbeReport {
            violations: vec![lost],
            suggested_patches: vec![],
        };
        let back = parse_violations(&r.to_json()["probe"]).unwrap();
        assert_eq!(back[0].code, SUBJECT_DEFOCUSED);
        // the patch narrows the aperture, never an unrelated intensity
        let spec = |name: &str| ParamSpec {
            name: name.into(),
            min: 0.0,
            max: 16.0,
            default: 2.0,
            jnd_step: 0.25,
            log_scale: false,
            cost: CostTier::UniformHot,
            auto_inferred: true,
        };
        let patches = suggest_patches(
            &r.violations,
            &[(spec("bloom.intensity"), 0.3), (spec("dof.aperture"), 2.0)],
            &|_, to| Some(to),
        );
        assert_eq!(patches.len(), 1);
        assert_eq!(patches[0].param, "dof.aperture");
        assert!(patches[0].to < patches[0].from);
    }

    #[test]
    fn shot_probe_value_round_trips() {
        let r = ProbeReport {
            violations: vec![ProbeViolation {
                code: HERO_OCCLUSION,
                score: 0.5,
                detail: String::new(),
            }],
            suggested_patches: vec![],
        };
        let back = parse_violations(&r.to_json()["probe"]).unwrap();
        assert_eq!((back[0].code, back[0].score), (HERO_OCCLUSION, 0.5));
        assert_eq!(
            parse_violations(&ProbeReport::default().to_json()["probe"]),
            Some(vec![])
        );
        assert_eq!(parse_violations(&J::Null), None);
    }
}
