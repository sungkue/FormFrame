use crate::{R, fail, image::Image, json::*};
use std::sync::OnceLock;

/// VFX coverage byte (0..=255) at which a pixel counts as covered by VFX, for occlusion and for the
/// white-clip rule. The CPU accumulates the byte per pixel; the GPU packs one coverage bit set at
/// `rt3.a * 255 >= 5.67` and unpacks it as 8, so this is the level both renderers report.
const VFX_COVERED: u8 = 6;

/// `hero_actor`: the actor whose pixels form the hero mask (visual_readability, impact-frame
/// `hero_invert`, VFX cover passes), by label or index into the shot's actor list (`labels`: the
/// shot's own model first when it has one, then `actors[]`); 0 when absent.
pub(crate) fn hero_actor(j: &J, labels: &[String]) -> R<usize> {
    match &j["hero_actor"] {
        J::Null => Ok(0),
        J::Num(_) => {
            let i = j["hero_actor"].u()?;
            if i < labels.len() {
                Ok(i)
            } else {
                fail(&format!(
                    "hero_actor: {i} is not an actor index (the shot has {} actors)",
                    labels.len()
                ))
            }
        }
        v => crate::shot_world::actor_index(labels, v.s()?)
            .map_err(|e| format!("hero_actor: {e}").into()),
    }
}

#[derive(Clone, Debug)]
pub struct FrameReadability {
    pub frame: usize,
    pub hero_pixels: usize,
    pub boundary_pixels: usize,
    pub figure_ground_contrast: f64,
    pub mean_luma_contrast_ratio: f64,
    pub hero_mean_luma: f64,
    pub bg_border_mean_luma: f64,
    pub vfx_occlusion_ratio: f64,
    pub highlight_clipping_pct: f64,
    pub is_impact_flash: bool,
}

fn srgb_lut() -> &'static [f64; 256] {
    static LUT: OnceLock<[f64; 256]> = OnceLock::new();
    LUT.get_or_init(|| {
        std::array::from_fn(|i| {
            let c = i as f64 / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        })
    })
}

#[inline]
fn pixel_luma_lut(px: &[u8], lut: &[f64; 256]) -> f64 {
    0.2126 * lut[px[0] as usize] + 0.7152 * lut[px[1] as usize] + 0.0722 * lut[px[2] as usize]
}

#[inline]
fn round4(v: f64) -> f64 {
    (v * 10000.0).round() / 10000.0
}

pub fn analyze_frame(
    frame: usize,
    rgb: &Image,
    hero_mask: &[u8],
    vfx_cover: &[u8],
    z: &[f32],
    backdrop_near_white: bool,
    is_impact_flash: bool,
) -> FrameReadability {
    let w = rgb.w;
    let h = rgb.h;
    let total = w.saturating_mul(h);
    if total == 0 || rgb.rgb.len() < total * 3 {
        return FrameReadability {
            frame,
            hero_pixels: 0,
            boundary_pixels: 0,
            figure_ground_contrast: 1.0,
            mean_luma_contrast_ratio: 1.0,
            hero_mean_luma: 0.0,
            bg_border_mean_luma: 0.0,
            vfx_occlusion_ratio: 0.0,
            highlight_clipping_pct: 0.0,
            is_impact_flash,
        };
    }

    let has_hero_buf = hero_mask.len() == total;
    let has_vfx_buf = vfx_cover.len() == total;
    let has_z_buf = z.len() == total;

    let mut hero_pixels = 0usize;
    let mut occluded_hero = 0usize;
    let mut clipped_pixels = 0usize;
    let mut hero_luma_sum = 0.0_f64;

    let mut boundary_pixels = 0usize;
    let mut score_sum = 0.0_f64;
    let mut ratio_sum = 0.0_f64;
    let mut bg_border_luma_sum = 0.0_f64;

    let lut = srgb_lut();
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let px = &rgb.rgb[3 * i..3 * i + 3];
            let cov = if has_vfx_buf { vfx_cover[i] } else { 0 };
            let zi = if has_z_buf { z[i].abs() } else { 0.0 };

            if px[0] >= 250
                && px[1] >= 250
                && px[2] >= 250
                && (zi > 0.0 || cov >= VFX_COVERED || !backdrop_near_white)
            {
                clipped_pixels += 1;
            }

            if !has_hero_buf || hero_mask[i] == 0 {
                continue;
            }

            let luma = pixel_luma_lut(px, lut);
            hero_pixels += 1;
            hero_luma_sum += luma;
            if cov >= VFX_COVERED {
                occluded_hero += 1;
            }

            // Check if pixel lies on the 8-connected silhouette boundary of Actor 0.
            let mut on_boundary = false;
            'nbr: for dy in -1isize..=1 {
                let yy = y as isize + dy;
                if yy < 0 || yy >= h as isize {
                    continue;
                }
                for dx in -1isize..=1 {
                    if dx == 0 && dy == 0 {
                        continue;
                    }
                    let xx = x as isize + dx;
                    if xx < 0 || xx >= w as isize {
                        continue;
                    }
                    let j = yy as usize * w + xx as usize;
                    if hero_mask[j] == 0 {
                        on_boundary = true;
                        break 'nbr;
                    }
                }
            }
            if !on_boundary {
                continue;
            }

            let mut in_l = 0.0_f64;
            let mut in_c = [0.0_f64; 3];
            let mut in_cnt = 0usize;
            for dy in -1isize..=1 {
                let yy = y as isize + dy;
                if yy < 0 || yy >= h as isize {
                    continue;
                }
                for dx in -1isize..=1 {
                    let xx = x as isize + dx;
                    if xx < 0 || xx >= w as isize {
                        continue;
                    }
                    let j = yy as usize * w + xx as usize;
                    if hero_mask[j] != 0 {
                        let p = &rgb.rgb[3 * j..3 * j + 3];
                        in_l += pixel_luma_lut(p, lut);
                        for k in 0..3 {
                            in_c[k] += p[k] as f64 / 255.0;
                        }
                        in_cnt += 1;
                    }
                }
            }

            let mut out_l = 0.0_f64;
            let mut out_c = [0.0_f64; 3];
            let mut out_cnt = 0usize;
            for dy in -2isize..=2 {
                let yy = y as isize + dy;
                if yy < 0 || yy >= h as isize {
                    continue;
                }
                for dx in -2isize..=2 {
                    let xx = x as isize + dx;
                    if xx < 0 || xx >= w as isize {
                        continue;
                    }
                    let j = yy as usize * w + xx as usize;
                    if hero_mask[j] == 0 {
                        let p = &rgb.rgb[3 * j..3 * j + 3];
                        out_l += pixel_luma_lut(p, lut);
                        for k in 0..3 {
                            out_c[k] += p[k] as f64 / 255.0;
                        }
                        out_cnt += 1;
                    }
                }
            }

            if in_cnt == 0 || out_cnt == 0 {
                continue;
            }
            let l_in = in_l / in_cnt as f64;
            let l_out = out_l / out_cnt as f64;
            let ci = in_c.map(|v| v / in_cnt as f64);
            let co = out_c.map(|v| v / out_cnt as f64);

            let ratio = (l_in.max(l_out) + 0.05) / (l_in.min(l_out) + 0.05);
            let lum_score = ((ratio - 1.0) / 5.0).clamp(0.0, 1.0);
            let rgb_dist =
                ((ci[0] - co[0]).powi(2) + (ci[1] - co[1]).powi(2) + (ci[2] - co[2]).powi(2))
                    .sqrt()
                    / 3.0_f64.sqrt();
            let chroma_score = (rgb_dist / 0.45).clamp(0.0, 1.0);
            let edge_score = (0.72 * lum_score + 0.28 * chroma_score).clamp(0.0, 1.0);

            boundary_pixels += 1;
            score_sum += edge_score;
            ratio_sum += ratio;
            bg_border_luma_sum += l_out;
        }
    }

    let figure_ground_contrast = if boundary_pixels > 0 {
        score_sum / boundary_pixels as f64
    } else {
        1.0
    };
    let mean_luma_contrast_ratio = if boundary_pixels > 0 {
        ratio_sum / boundary_pixels as f64
    } else {
        1.0
    };
    let hero_mean_luma = if hero_pixels > 0 {
        hero_luma_sum / hero_pixels as f64
    } else {
        0.0
    };
    let bg_border_mean_luma = if boundary_pixels > 0 {
        bg_border_luma_sum / boundary_pixels as f64
    } else {
        0.0
    };
    let vfx_occlusion_ratio = if hero_pixels > 0 {
        occluded_hero as f64 / hero_pixels as f64
    } else {
        0.0
    };
    let highlight_clipping_pct = 100.0 * clipped_pixels as f64 / total as f64;

    FrameReadability {
        frame,
        hero_pixels,
        boundary_pixels,
        figure_ground_contrast,
        mean_luma_contrast_ratio,
        hero_mean_luma,
        bg_border_mean_luma,
        vfx_occlusion_ratio,
        highlight_clipping_pct,
        is_impact_flash,
    }
}

/// Numbers only. Impact-flash frames are left out of every value unless all frames are flash frames;
/// frames without hero silhouette pixels are left out of contrast and occlusion (`*_frame` null when
/// no frame has them). [`judge`] adds a verdict when the request gives thresholds.
pub fn summarize(frames: &[FrameReadability]) -> J {
    let flash = frames.iter().filter(|f| f.is_impact_flash).count();
    let excluded_flash = if flash < frames.len() { flash } else { 0 };
    let eval: Vec<&FrameReadability> = frames
        .iter()
        .filter(|f| excluded_flash == 0 || !f.is_impact_flash)
        .collect();

    if eval.is_empty() {
        return obj([
            ("frames_measured", num(0)),
            ("impact_flash_frames_excluded", num(0)),
            ("frames_without_hero", num(0)),
            ("figure_ground_contrast", J::Num(1.0)),
            ("min_figure_ground_contrast", J::Num(1.0)),
            ("min_figure_ground_contrast_frame", J::Null),
            ("min_figure_ground_contrast_hero_luma", J::Null),
            ("min_figure_ground_contrast_border_luma", J::Null),
            ("luma_contrast_ratio", J::Num(1.0)),
            ("vfx_occlusion_ratio", J::Num(0.0)),
            ("max_vfx_occlusion_ratio", J::Num(0.0)),
            ("max_vfx_occlusion_ratio_frame", J::Null),
            ("highlight_clipping_pct", J::Num(0.0)),
            ("max_highlight_clipping_pct", J::Num(0.0)),
            ("max_highlight_clipping_pct_frame", J::Null),
            ("hero_pixel_ratio", J::Num(0.0)),
        ]);
    }

    let hero_frames: Vec<&&FrameReadability> = eval
        .iter()
        .filter(|f| f.hero_pixels > 0 && f.boundary_pixels > 0)
        .collect();
    let has_hero = !hero_frames.is_empty();

    let n = eval.len() as f64;
    let mean_fg = if has_hero {
        hero_frames
            .iter()
            .map(|f| f.figure_ground_contrast)
            .sum::<f64>()
            / hero_frames.len() as f64
    } else {
        1.0
    };
    let mean_ratio = if has_hero {
        hero_frames
            .iter()
            .map(|f| f.mean_luma_contrast_ratio)
            .sum::<f64>()
            / hero_frames.len() as f64
    } else {
        1.0
    };
    let mean_occ = if has_hero {
        hero_frames
            .iter()
            .map(|f| f.vfx_occlusion_ratio)
            .sum::<f64>()
            / hero_frames.len() as f64
    } else {
        0.0
    };
    let mean_clip = eval.iter().map(|f| f.highlight_clipping_pct).sum::<f64>() / n;

    let mut min_fg = 1.0_f64;
    let mut worst_contrast_frame = eval[0].frame;
    let mut worst_hero_luma = 0.0_f64;
    let mut worst_bg_luma = 0.0_f64;
    if has_hero {
        min_fg = f64::INFINITY;
        for f in &hero_frames {
            if f.figure_ground_contrast < min_fg {
                min_fg = f.figure_ground_contrast;
                worst_contrast_frame = f.frame;
                worst_hero_luma = f.hero_mean_luma;
                worst_bg_luma = f.bg_border_mean_luma;
            }
        }
    }

    let mut max_occ = 0.0_f64;
    let mut worst_occ_frame = hero_frames.first().map_or(eval[0].frame, |f| f.frame);
    for f in &hero_frames {
        if f.vfx_occlusion_ratio > max_occ {
            max_occ = f.vfx_occlusion_ratio;
            worst_occ_frame = f.frame;
        }
    }

    let mut max_clip = -1.0_f64;
    let mut worst_clip_frame = eval[0].frame;
    for f in &eval {
        if f.highlight_clipping_pct > max_clip {
            max_clip = f.highlight_clipping_pct;
            worst_clip_frame = f.frame;
        }
    }
    let max_clip = max_clip.max(0.0);

    let hero_pixel_ratio = if has_hero {
        let tot_hero: usize = hero_frames.iter().map(|f| f.hero_pixels).sum();
        let tot_bound: usize = hero_frames.iter().map(|f| f.boundary_pixels).sum();
        if tot_bound > 0 {
            tot_hero as f64 / (tot_bound as f64 * 12.0).max(tot_hero as f64)
        } else {
            0.0
        }
    } else {
        0.0
    };

    let hero_num = |v: f64| if has_hero { J::Num(round4(v)) } else { J::Null };
    obj([
        ("frames_measured", num(eval.len())),
        ("impact_flash_frames_excluded", num(excluded_flash)),
        ("frames_without_hero", num(eval.len() - hero_frames.len())),
        ("figure_ground_contrast", J::Num(round4(mean_fg))),
        ("min_figure_ground_contrast", J::Num(round4(min_fg))),
        (
            "min_figure_ground_contrast_frame",
            if has_hero {
                num(worst_contrast_frame)
            } else {
                J::Null
            },
        ),
        (
            "min_figure_ground_contrast_hero_luma",
            hero_num(worst_hero_luma),
        ),
        (
            "min_figure_ground_contrast_border_luma",
            hero_num(worst_bg_luma),
        ),
        ("luma_contrast_ratio", J::Num(round4(mean_ratio))),
        ("vfx_occlusion_ratio", J::Num(round4(mean_occ))),
        ("max_vfx_occlusion_ratio", J::Num(round4(max_occ))),
        (
            "max_vfx_occlusion_ratio_frame",
            if has_hero {
                num(worst_occ_frame)
            } else {
                J::Null
            },
        ),
        ("highlight_clipping_pct", J::Num(round4(mean_clip))),
        ("max_highlight_clipping_pct", J::Num(round4(max_clip))),
        ("max_highlight_clipping_pct_frame", num(worst_clip_frame)),
        ("hero_pixel_ratio", J::Num(round4(hero_pixel_ratio))),
    ])
}

/// Verdict on a [`summarize`] report against the request's `readability_thresholds`, keyed by
/// measurement name: a `min_*` value below its threshold or a `max_*` value above it is a warning.
/// Adds `status` (ok|warn), `warnings` and `worst_frames`; a threshold whose measurement has no
/// frame (no hero pixels) is listed in `unmeasured` and does not count. No thresholds: unchanged.
pub(crate) fn judge(report: &mut J, thresholds: &J) {
    let J::Obj(limits) = thresholds else {
        return;
    };
    let mut warnings = Vec::new();
    let mut worst_frames = Vec::new();
    let mut unmeasured = Vec::new();
    for (key, issue) in [
        ("min_figure_ground_contrast", "low_figure_ground_contrast"),
        ("max_vfx_occlusion_ratio", "high_vfx_silhouette_occlusion"),
        ("max_highlight_clipping_pct", "hdr_highlight_clipping"),
    ] {
        let Some(limit) = limits.get(key).and_then(|v| v.f().ok()) else {
            continue;
        };
        let frame = report[format!("{key}_frame").as_str()].clone();
        let Ok(value) = report[key].f() else {
            continue;
        };
        if frame == J::Null {
            unmeasured.push(st(key));
            continue;
        }
        let low = key.starts_with("min_");
        if (low && value < limit) || (!low && value > limit) {
            warnings.push(st(issue));
            worst_frames.push(obj([
                ("issue", st(issue)),
                ("frame", frame),
                ("value", J::Num(value)),
                ("threshold", J::Num(limit)),
            ]));
        }
    }
    report["status"] = st(if warnings.is_empty() { "ok" } else { "warn" });
    if !warnings.is_empty() {
        report["warnings"] = arr(warnings);
        report["worst_frames"] = arr(worst_frames);
    }
    if !unmeasured.is_empty() {
        report["unmeasured"] = arr(unmeasured);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_scene(
        w: usize,
        h: usize,
        bg: [u8; 3],
        hero: [u8; 3],
        cover: u8,
    ) -> (Image, Vec<u8>, Vec<u8>, Vec<f32>) {
        let mut img = Image::new(w, h);
        img.rgb.resize(w * h * 3, 0);
        let mut hero_mask = vec![0u8; w * h];
        let mut vfx_cover = vec![0u8; w * h];
        let mut z = vec![0.0_f32; w * h];
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                let in_hero = x >= w / 4 && x < 3 * w / 4 && y >= h / 4 && y < 3 * h / 4;
                let c = if in_hero {
                    hero_mask[i] = 1;
                    vfx_cover[i] = cover;
                    z[i] = 0.4;
                    hero
                } else {
                    bg
                };
                img.rgb[3 * i..3 * i + 3].copy_from_slice(&c);
            }
        }
        (img, hero_mask, vfx_cover, z)
    }

    fn thresholds() -> J {
        crate::json::parse(
            br#"{"min_figure_ground_contrast":0.28,"max_vfx_occlusion_ratio":0.35,"max_highlight_clipping_pct":5}"#,
        )
        .unwrap()
    }

    #[test]
    fn summary_is_numbers_until_thresholds_judge_it() {
        let (img, hm, vc, z) = make_scene(32, 32, [14, 14, 16], [18, 18, 22], 0);
        let fr = analyze_frame(0, &img, &hm, &vc, &z, false, false);
        assert!(fr.figure_ground_contrast < 0.28);
        let mut rep = summarize(&[fr]);
        for key in ["status", "warnings", "hints", "worst_frames"] {
            assert_eq!(rep[key], J::Null, "{key}");
        }
        assert_eq!(rep["min_figure_ground_contrast_frame"], num(0));
        judge(&mut rep, &J::Null);
        assert_eq!(rep["status"], J::Null);
        judge(&mut rep, &thresholds());
        assert_eq!(rep["status"].s().unwrap(), "warn");
        assert_eq!(rep["warnings"], arr([st("low_figure_ground_contrast")]));
    }

    #[test]
    fn bright_hero_on_dark_bg_passes_given_thresholds() {
        let (img, hm, vc, z) = make_scene(32, 32, [18, 20, 26], [210, 175, 130], 0);
        let fr = analyze_frame(0, &img, &hm, &vc, &z, false, false);
        assert!(fr.figure_ground_contrast > 0.7);
        let mut rep = summarize(&[fr]);
        judge(&mut rep, &thresholds());
        assert_eq!(rep["status"].s().unwrap(), "ok");
        assert_eq!(rep["warnings"], J::Null);
    }

    #[test]
    fn occlusion_and_clipping_judged_separately() {
        let (img, hm, vc, z) = make_scene(32, 32, [20, 20, 24], [254, 254, 254], 180);
        let fr = analyze_frame(0, &img, &hm, &vc, &z, false, false);
        let mut rep = summarize(&[fr]);
        judge(&mut rep, &thresholds());
        assert_eq!(rep["status"].s().unwrap(), "warn");
        let warns = rep["warnings"].items().unwrap();
        assert!(warns.contains(&st("high_vfx_silhouette_occlusion")));
        assert!(warns.contains(&st("hdr_highlight_clipping")));
        assert_eq!(rep["hints"], J::Null);
    }

    #[test]
    fn gpu_coverage_bit_counts_as_cpu_coverage() {
        // the GPU unpacks its one coverage bit as 8; the CPU writes the accumulated byte
        let (img, hm, gpu, z) = make_scene(32, 32, [20, 20, 24], [120, 120, 120], 8);
        let (_, _, cpu, _) = make_scene(32, 32, [20, 20, 24], [120, 120, 120], 180);
        let g = analyze_frame(0, &img, &hm, &gpu, &z, false, false);
        let c = analyze_frame(0, &img, &hm, &cpu, &z, false, false);
        assert_eq!(g.vfx_occlusion_ratio, 1.0);
        assert_eq!(c.vfx_occlusion_ratio, 1.0);
    }

    #[test]
    fn flash_and_heroless_frames_are_counted() {
        let (img, hm, vc, z) = make_scene(16, 16, [20, 20, 24], [200, 200, 200], 0);
        let hero = analyze_frame(0, &img, &hm, &vc, &z, false, false);
        let flash = analyze_frame(1, &img, &hm, &vc, &z, false, true);
        let empty = analyze_frame(2, &img, &vec![0; 256], &vc, &z, false, false);
        let rep = summarize(&[hero, flash, empty]);
        assert_eq!(rep["frames_measured"], num(2));
        assert_eq!(rep["impact_flash_frames_excluded"], num(1));
        assert_eq!(rep["frames_without_hero"], num(1));
    }
}
