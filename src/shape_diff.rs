use crate::{
    R, fail,
    image::Image,
    json::*,
    material::decode_rgba,
    math::*,
    model::{Model, bounds},
    shot::{render_diagnostic_buffers, view_from_camera_spec},
    silhouette::{dist_map_wh, foreground, iou, packed},
};
use std::path::Path;

fn round4(x: f64) -> f64 {
    if !x.is_finite() {
        0.0
    } else {
        (x * 10_000.0).round() / 10_000.0
    }
}

fn round2(x: f64) -> f64 {
    if !x.is_finite() {
        0.0
    } else {
        (x * 100.0).round() / 100.0
    }
}

struct RefViewInput<'a> {
    name: &'a str,
    image_path: &'a str,
    camera: &'a J,
}

fn mask_bbox(mask: &[u8], w: usize, h: usize) -> Option<(usize, usize, usize, usize, f64, f64)> {
    let mut min_x = w;
    let mut max_x = 0usize;
    let mut min_y = h;
    let mut max_y = 0usize;
    let mut sum_x = 0.0;
    let mut sum_y = 0.0;
    let mut n = 0usize;
    for y in 0..h {
        let row = &mask[y * w..(y + 1) * w];
        for (x, &v) in row.iter().enumerate() {
            if v != 0 {
                min_x = min_x.min(x);
                max_x = max_x.max(x);
                min_y = min_y.min(y);
                max_y = max_y.max(y);
                sum_x += x as f64;
                sum_y += y as f64;
                n += 1;
            }
        }
    }
    (n > 0).then(|| {
        (
            min_x,
            max_x + 1,
            min_y,
            max_y + 1,
            sum_x / n as f64,
            sum_y / n as f64,
        )
    })
}

fn pad_reference<T: Copy + Default>(
    data: Vec<T>,
    width: usize,
    w: usize,
    h: usize,
    x: usize,
    y: usize,
) -> Vec<T> {
    if width == w && data.len() == w * h {
        return data;
    }
    let mut padded = vec![T::default(); w * h];
    for (row, src) in data.chunks_exact(width).enumerate() {
        let i = (row + y) * w + x;
        padded[i..i + width].copy_from_slice(src);
    }
    padded
}

fn extract_boundary(mask: &[u8], w: usize, h: usize) -> Vec<u8> {
    let mut edge = vec![0u8; w * h];
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            if mask[i] == 0 {
                continue;
            }
            let is_border = x == 0
                || y == 0
                || x + 1 == w
                || y + 1 == h
                || mask[i - 1] == 0
                || mask[i + 1] == 0
                || mask[i - w] == 0
                || mask[i + w] == 0;
            if is_border {
                edge[i] = 1;
            }
        }
    }
    edge
}

fn erode_3px(mask: &[u8], w: usize, h: usize) -> Vec<u8> {
    let dist = dist_map_wh(
        &mask.iter().map(|&v| u8::from(v == 0)).collect::<Vec<_>>(),
        w,
        h,
    );
    dist.into_iter().map(|d| u8::from(d > 3)).collect()
}

fn extract_ref_mask(
    rgba: &[u8],
    rw: usize,
    rh: usize,
    bg_mode: &str,
    j: &J,
) -> R<(Vec<u8>, Vec<f32>)> {
    let mut luma = Vec::with_capacity(rw * rh);
    let mut rgb = Vec::with_capacity(rw * rh * 3);
    let mut has_alpha = false;
    let (pixels, _) = rgba.as_chunks::<4>();
    for px in pixels {
        if px[3] < 250 {
            has_alpha = true;
        }
        rgb.extend_from_slice(&px[..3]);
        luma.push(0.2126 * px[0] as f32 + 0.7152 * px[1] as f32 + 0.0722 * px[2] as f32);
    }

    let use_alpha = match bg_mode {
        "alpha" => true,
        "border" | "chroma" | "bilinear" => false,
        "auto" => has_alpha,
        _ => return fail("bg_mode must be auto, alpha, border, chroma, or bilinear"),
    };

    let mask = if use_alpha {
        pixels.iter().map(|px| u8::from(px[3] >= 128)).collect()
    } else {
        let img = Image { w: rw, h: rh, rgb };
        let mut cfg = obj([]);
        if bg_mode == "chroma" {
            cfg["shadow_suppress"] = J::Bool(true);
        } else if bg_mode == "bilinear" {
            cfg["bg_mode"] = st("bilinear");
        }
        if j["bg_threshold"] != J::Null {
            cfg["bg_threshold"] = j["bg_threshold"].clone();
        }
        if j["bg_color"] != J::Null {
            cfg["bg_color"] = j["bg_color"].clone();
        }
        foreground(&img, (0, 0), (rw, rh), &cfg, false)?
    };
    Ok((mask, luma))
}

fn detect_ref_internal_edges(luma: &[f32], interior: &[u8], w: usize, h: usize) -> Vec<u8> {
    let mut grad = vec![0.0f32; w * h];
    let mut vals = Vec::new();
    for y in 1..h.saturating_sub(1) {
        for x in 1..w.saturating_sub(1) {
            let i = y * w + x;
            if interior[i] == 0 {
                continue;
            }
            let l = |xx: usize, yy: usize| luma[yy * w + xx];
            let gx = -l(x - 1, y - 1) - 2.0 * l(x - 1, y) - l(x - 1, y + 1)
                + l(x + 1, y - 1)
                + 2.0 * l(x + 1, y)
                + l(x + 1, y + 1);
            let gy = -l(x - 1, y - 1) - 2.0 * l(x, y - 1) - l(x + 1, y - 1)
                + l(x - 1, y + 1)
                + 2.0 * l(x, y + 1)
                + l(x + 1, y + 1);
            let g = gx.hypot(gy) * 0.25;
            grad[i] = g;
            vals.push(g);
        }
    }
    let mut out = vec![0u8; w * h];
    if vals.is_empty() {
        return out;
    }
    let mean = vals.iter().sum::<f32>() / vals.len() as f32;
    let var = vals.iter().map(|&v| (v - mean).powi(2)).sum::<f32>() / vals.len() as f32;
    let thresh = (mean + 1.5 * var.sqrt()).max(18.0);
    for (i, &g) in grad.iter().enumerate() {
        if interior[i] != 0 && g >= thresh {
            out[i] = 1;
        }
    }
    out
}

fn detect_mod_internal_edges(
    normals: &[[f32; 3]],
    curv: &[f32],
    interior: &[u8],
    w: usize,
    h: usize,
) -> Vec<u8> {
    let mut out = vec![0u8; w * h];
    for y in 1..h.saturating_sub(1) {
        for x in 1..w.saturating_sub(1) {
            let i = y * w + x;
            if interior[i] == 0 {
                continue;
            }
            let diff = |a: [f32; 3], b: [f32; 3]| {
                ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
            };
            let gx = diff(normals[i + 1], normals[i - 1]);
            let gy = diff(normals[i + w], normals[i - w]);
            if gx.hypot(gy) > 0.35 || curv[i].abs() >= 0.45 {
                out[i] = 1;
            }
        }
    }
    out
}

struct ViewEval {
    view_name: String,
    iou: f64,
    chamfer_px: f64,
    /// chamfer_px as % of the image diagonal
    chamfer_diag_pct: f64,
    aspect_err_pct: f64,
    internal_edge_match: f64,
    slice_errors: Vec<SliceErr>,
    overlay: Option<Image>,
}

#[derive(Clone)]
struct SliceErr {
    view: String,
    span: [f64; 2],
    ref_width_px: f64,
    model_width_px: f64,
    width_err_pct: f64,
    center_shift_m: f64,
    recommended_scale: f64,
    recommended_offset_m: f64,
}

pub fn execute(m: &Model, j: &J) -> R<J> {
    let axis_str = j["axis"].s().unwrap_or("y");
    let axis_idx = match axis_str {
        "x" => 0,
        "y" => 1,
        "z" => 2,
        _ => return fail("shape-diff axis must be x, y, or z"),
    };
    let axis_unit = match axis_idx {
        0 => V(1.0, 0.0, 0.0),
        1 => V(0.0, 1.0, 0.0),
        _ => V(0.0, 0.0, 1.0),
    };
    let slices = j["slices"].opt_u(24)?;
    let auto_align = j["auto_align"] != J::Bool(false);
    let bg_mode = j["bg_mode"].s().unwrap_or("auto");
    let compact = j["compact"] == J::Bool(true);
    let want_overlay = j["output_overlay"] != J::Null;

    let mut refs = Vec::new();
    match &j["reference"] {
        J::Str(path) => {
            refs.push(RefViewInput {
                name: j["camera"]["view"].s().unwrap_or("front"),
                image_path: path.as_str(),
                camera: &j["camera"],
            });
        }
        J::Arr(items) => {
            for item in items {
                let img_p = item["image"].s()?;
                let vname = item["view"].s()?;
                let cam = if item["camera"] != J::Null {
                    &item["camera"]
                } else {
                    &j["camera"]
                };
                refs.push(RefViewInput {
                    name: vname,
                    image_path: img_p,
                    camera: cam,
                });
            }
        }
        _ => return fail("shape-diff reference must be an image path or array of view objects"),
    }

    let world = m.world(&m.rest);
    let pts: Vec<Vec<V>> = m.meshes.iter().map(|mesh| mesh.skin(&world)).collect();
    let (lo, hi) = bounds(&pts)?;
    let center = lo.lerp(hi, 0.5);
    let radius = (hi - center).len().max(0.01);
    let axis_min = lo.a()[axis_idx];
    let axis_max = hi.a()[axis_idx];
    let model_axis_m = (axis_max - axis_min).max(1e-5);

    let memory = crate::system::mem_budget_bytes().saturating_sub(m.footprint());
    let mut overlay_bytes = 0usize;
    let mut evals = Vec::with_capacity(refs.len());
    for rv in refs {
        let available = memory.saturating_sub(overlay_bytes);
        let (rw, rh, rgba) = decode_rgba(Path::new(rv.image_path), available)?;
        if rw < 8 || rh < 8 {
            return fail("reference image too small for shape-diff");
        }
        // Masks, normals, luminance, gradients and distance maps share the working budget.
        let fit = |w: usize, h: usize| -> R<()> {
            let needed = w.saturating_mul(h).saturating_mul(64);
            if w.saturating_add(h) > u16::MAX as usize || needed > available {
                return fail(&format!(
                    "shape-diff {w}x{h} px needs {needed} bytes with a {available}-byte working-memory budget and a u16 distance map"
                ));
            }
            Ok(())
        };
        fit(rw, rh)?;
        let (ref_mask, ref_luma) = extract_ref_mask(&rgba, rw, rh, bg_mode, j)?;
        let Some((rx0, rx1, ry0, ry1, rcx, rcy)) = mask_bbox(&ref_mask, rw, rh) else {
            return fail("reference image foreground mask is empty");
        };
        let rw_fg = (rx1 - rx0) as f64;
        let rh_fg = (ry1 - ry0) as f64;

        let view = view_from_camera_spec(m, &world, rv.camera, (rw, rh), rv.name, lo, hi)?;
        let bufs = render_diagnostic_buffers(m, &world, view, center, radius)?;
        let Some((mx0, mx1, my0, my1, mcx, mcy)) = mask_bbox(&bufs.mask, rw, rh) else {
            return fail("model rendered silhouette is empty in reference view");
        };
        let mw_fg = (mx1 - mx0) as f64;
        let mh_fg = (my1 - my0) as f64;

        // Determine whether `axis` runs vertically or horizontally in this camera view
        let proj_x = axis_unit.dot(view.right).abs();
        let proj_y = axis_unit.dot(view.up).abs();
        let slice_is_vertical = proj_y >= proj_x;
        let axis_positive_up = axis_unit.dot(view.up) >= 0.0;
        let axis_positive_right = axis_unit.dot(view.right) >= 0.0;

        // Strictly ISOTROPIC scale so aspect-ratio & slice width errors are never hidden!
        let (scale, ref_ax, mod_ax, ref_oy, mod_oy) = if auto_align {
            if slice_is_vertical {
                let s = rh_fg / mh_fg.max(1.0);
                (
                    s,
                    rcx,
                    mcx,
                    0.5 * (ry0 + ry1 - 1) as f64,
                    0.5 * (my0 + my1 - 1) as f64,
                )
            } else {
                let s = rw_fg / mw_fg.max(1.0);
                (
                    s,
                    0.5 * (rx0 + rx1 - 1) as f64,
                    0.5 * (mx0 + mx1 - 1) as f64,
                    rcy,
                    mcy,
                )
            }
        } else {
            (1.0, 0.0, 0.0, 0.0, 0.0)
        };

        // Aligned geometry outside the reference still counts as excess. Transform pixel
        // boundaries, then pad the comparison only, leaving the requested overlay at its input size.
        let extent = |lo: usize, hi: usize, src: f64, dst: f64, size: usize| {
            let edge = |v: usize| ((v as f64 - 0.5 - src) * scale + dst).ceil();
            let before = (-edge(lo)).max(0.0) as usize;
            (before, before.saturating_add(size.max(edge(hi) as usize)))
        };
        let (width, height) = (rw, rh);
        let (dx, rw) = extent(mx0, mx1, mod_ax, ref_ax, width);
        let (dy, rh) = extent(my0, my1, mod_oy, ref_oy, height);
        fit(rw, rh)?;
        let ref_mask = pad_reference(ref_mask, width, rw, rh, dx, dy);
        let ref_luma = pad_reference(ref_luma, width, rw, rh, dx, dy);
        let (rx0, rx1, ry0, ry1) = (rx0 + dx, rx1 + dx, ry0 + dy, ry1 + dy);
        let (rcx, rcy) = (rcx + dx as f64, rcy + dy as f64);
        let (ref_ax, ref_oy) = (ref_ax + dx as f64, ref_oy + dy as f64);
        let mut mod_mask = vec![0u8; rw * rh];
        let mut mod_norm = vec![[0.0f32; 3]; rw * rh];
        let mut mod_curv = vec![0.0f32; rw * rh];
        for y in 0..rh {
            let src_y_f = if auto_align {
                ((y as f64 - ref_oy) / scale + mod_oy).round()
            } else {
                y as f64
            };
            if src_y_f < 0.0 || src_y_f >= height as f64 {
                continue;
            }
            let sy = src_y_f as usize;
            for x in 0..rw {
                let src_x_f = if auto_align {
                    ((x as f64 - ref_ax) / scale + mod_ax).round()
                } else {
                    x as f64
                };
                if src_x_f < 0.0 || src_x_f >= width as f64 {
                    continue;
                }
                let sx = src_x_f as usize;
                let si = sy * width + sx;
                let di = y * rw + x;
                mod_mask[di] = bufs.mask[si];
                mod_norm[di] = bufs.normals[si];
                mod_curv[di] = bufs.curvature[si];
            }
        }

        let Some((amx0, amx1, amy0, amy1, _, _)) = mask_bbox(&mod_mask, rw, rh) else {
            return fail("aligned model silhouette fell outside image bounds");
        };
        let amw = (amx1 - amx0) as f64;
        let amh = (amy1 - amy0) as f64;
        let ref_ar = rw_fg / rh_fg.max(1.0);
        let mod_ar = mw_fg / mh_fg.max(1.0);
        let aspect_err_pct = (mod_ar - ref_ar) / ref_ar.max(1e-6) * 100.0;

        let sil_iou = iou(&packed(&ref_mask), &packed(&mod_mask));

        // Symmetric boundary Chamfer distance (px)
        let ref_edge = extract_boundary(&ref_mask, rw, rh);
        let mod_edge = extract_boundary(&mod_mask, rw, rh);
        let dist_to_mod = dist_map_wh(&mod_edge, rw, rh);
        let dist_to_ref = dist_map_wh(&ref_edge, rw, rh);
        let mean_edge_dist = |edge: &[u8], dist: &[u16]| -> f64 {
            let mut sum = 0u64;
            let mut cnt = 0u64;
            for (i, &e) in edge.iter().enumerate() {
                if e != 0 {
                    sum += dist[i] as u64;
                    cnt += 1;
                }
            }
            if cnt == 0 {
                0.0
            } else {
                sum as f64 / cnt as f64
            }
        };
        let chamfer_px = 0.5
            * (mean_edge_dist(&ref_edge, &dist_to_mod) + mean_edge_dist(&mod_edge, &dist_to_ref));

        // Internal edges inside eroded overlap
        let overlap_mask: Vec<u8> = ref_mask
            .iter()
            .zip(&mod_mask)
            .map(|(&a, &b)| u8::from(a != 0 && b != 0))
            .collect();
        let interior = erode_3px(&overlap_mask, rw, rh);
        let ref_int = detect_ref_internal_edges(&ref_luma, &interior, rw, rh);
        let mod_int = detect_mod_internal_edges(&mod_norm, &mod_curv, &interior, rw, rh);
        let dist_ref_int = dist_map_wh(&ref_int, rw, rh);
        let dist_mod_int = dist_map_wh(&mod_int, rw, rh);
        let (mut r_tot, mut r_hit, mut m_tot, mut m_hit) = (0usize, 0usize, 0usize, 0usize);
        for i in 0..rw * rh {
            if ref_int[i] != 0 {
                r_tot += 1;
                if dist_mod_int[i] <= 3 {
                    r_hit += 1;
                }
            }
            if mod_int[i] != 0 {
                m_tot += 1;
                if dist_ref_int[i] <= 3 {
                    m_hit += 1;
                }
            }
        }
        let internal_edge_match = if r_tot == 0 && m_tot == 0 {
            1.0
        } else if r_hit == 0 && m_hit == 0 {
            0.0
        } else {
            let prec = if m_tot > 0 {
                m_hit as f64 / m_tot as f64
            } else {
                1.0
            };
            let rec = if r_tot > 0 {
                r_hit as f64 / r_tot as f64
            } else {
                1.0
            };
            2.0 * prec * rec / (prec + rec).max(1e-6)
        };

        // Cross-section slice errors along `axis`
        let band_start = if slice_is_vertical {
            ry0.min(amy0) as f64
        } else {
            rx0.min(amx0) as f64
        };
        let band_end = if slice_is_vertical {
            ry1.max(amy1) as f64
        } else {
            rx1.max(amx1) as f64
        };
        let axis_px = if slice_is_vertical { amh } else { amw }.max(1.0);
        let px_to_meters = model_axis_m / axis_px;

        let scan_span =
            |mask: &[u8], line_idx: usize, vertical_slice: bool| -> Option<(f64, f64)> {
                let mut lo_p = usize::MAX;
                let mut hi_p = 0usize;
                if vertical_slice {
                    let row = &mask[line_idx * rw..(line_idx + 1) * rw];
                    for (x, &v) in row.iter().enumerate() {
                        if v != 0 {
                            lo_p = lo_p.min(x);
                            hi_p = hi_p.max(x);
                        }
                    }
                } else {
                    for y in 0..rh {
                        if mask[y * rw + line_idx] != 0 {
                            lo_p = lo_p.min(y);
                            hi_p = hi_p.max(y);
                        }
                    }
                }
                (lo_p <= hi_p).then(|| {
                    let width = (hi_p + 1 - lo_p) as f64;
                    let center_p = 0.5 * (lo_p + hi_p) as f64;
                    (width, center_p)
                })
            };

        let mut slice_errors = Vec::with_capacity(slices);
        let total_band = (band_end - band_start).max(1.0);
        for k in 0..slices {
            let t0 = k as f64 / slices as f64;
            let t1 = (k + 1) as f64 / slices as f64;
            let m0 = axis_min + model_axis_m * t0;
            let m1 = axis_min + model_axis_m * t1;
            // Map local model bin [t0, t1] to screen pixel band
            let (p0, p1) = if slice_is_vertical {
                if axis_positive_up {
                    // Up in world (+Y) is top of image (smaller y)
                    let y_hi = band_end - total_band * t0;
                    let y_lo = band_end - total_band * t1;
                    (y_lo.floor() as usize, y_hi.ceil() as usize)
                } else {
                    let y_lo = band_start + total_band * t0;
                    let y_hi = band_start + total_band * t1;
                    (y_lo.floor() as usize, y_hi.ceil() as usize)
                }
            } else if axis_positive_right {
                let x_lo = band_start + total_band * t0;
                let x_hi = band_start + total_band * t1;
                (x_lo.floor() as usize, x_hi.ceil() as usize)
            } else {
                let x_hi = band_end - total_band * t0;
                let x_lo = band_end - total_band * t1;
                (x_lo.floor() as usize, x_hi.ceil() as usize)
            };

            let lim = if slice_is_vertical { rh } else { rw };
            let s0 = p0.min(lim.saturating_sub(1));
            let s1 = p1.max(s0 + 1).min(lim);
            let mut ref_w_sum = 0.0;
            let mut ref_c_sum = 0.0;
            let mut ref_n = 0usize;
            let mut mod_w_sum = 0.0;
            let mut mod_c_sum = 0.0;
            let mut mod_n = 0usize;
            for line in s0..s1 {
                if let Some((wpx, cpx)) = scan_span(&ref_mask, line, slice_is_vertical) {
                    ref_w_sum += wpx;
                    ref_c_sum += cpx;
                    ref_n += 1;
                }
                if let Some((wpx, cpx)) = scan_span(&mod_mask, line, slice_is_vertical) {
                    mod_w_sum += wpx;
                    mod_c_sum += cpx;
                    mod_n += 1;
                }
            }
            if ref_n == 0 && mod_n == 0 {
                continue;
            }
            let rw_px = if ref_n > 0 {
                ref_w_sum / ref_n as f64
            } else {
                0.0
            };
            let mw_px = if mod_n > 0 {
                mod_w_sum / mod_n as f64
            } else {
                0.0
            };
            // an empty band falls back to the reference centroid on the scan's own screen axis
            let ref_c = if slice_is_vertical { rcx } else { rcy };
            let rc_px = if ref_n > 0 {
                ref_c_sum / ref_n as f64
            } else {
                ref_c
            };
            let mc_px = if mod_n > 0 {
                mod_c_sum / mod_n as f64
            } else {
                ref_c
            };
            let width_err_pct = if rw_px > 0.5 {
                (mw_px - rw_px) / rw_px * 100.0
            } else if mw_px > 0.5 {
                100.0
            } else {
                0.0
            };
            let center_shift_m = (mc_px - rc_px) * px_to_meters;
            let rec_scale = if mw_px > 0.5 && rw_px > 0.5 {
                rw_px / mw_px
            } else {
                1.0
            };
            slice_errors.push(SliceErr {
                view: rv.name.to_owned(),
                span: [m0, m1],
                ref_width_px: rw_px,
                model_width_px: mw_px,
                width_err_pct,
                center_shift_m,
                recommended_scale: rec_scale,
                recommended_offset_m: -center_shift_m,
            });
        }

        let overlay = want_overlay.then(|| {
            let mut img = Image::new(width, height);
            for (pixel, rgb) in img.rgb.as_chunks_mut::<3>().0.iter_mut().enumerate() {
                let i = (pixel / width + dy) * rw + pixel % width + dx;
                let r_fg = ref_mask[i] != 0;
                let m_fg = mod_mask[i] != 0;
                let base = ref_luma[i];
                let color = if !r_fg && !m_fg {
                    let g = (base * 0.25).round().clamp(0.0, 255.0) as u8;
                    [g, g, g]
                } else if !r_fg && m_fg {
                    // Red = excess model volume
                    [235, 45, 55]
                } else if r_fg && !m_fg {
                    // Blue = missing model volume
                    [45, 115, 245]
                } else {
                    // Matched interior: check contour or internal edge mismatch
                    let matched_contour = (ref_edge[i] != 0 && dist_to_mod[i] <= 2)
                        || (mod_edge[i] != 0 && dist_to_ref[i] <= 2);
                    let int_mismatch = (ref_int[i] != 0 && dist_mod_int[i] > 3)
                        || (mod_int[i] != 0 && dist_ref_int[i] > 3);
                    if matched_contour {
                        [40, 220, 95]
                    } else if int_mismatch {
                        [250, 215, 35]
                    } else {
                        let g = (base * 0.48 + 20.0).round().clamp(0.0, 255.0) as u8;
                        [g, g, g]
                    }
                };
                rgb.copy_from_slice(&color);
            }
            img
        });
        overlay_bytes += overlay.as_ref().map_or(0, |img| img.rgb.len());

        evals.push(ViewEval {
            view_name: rv.name.to_owned(),
            iou: sil_iou,
            chamfer_px,
            chamfer_diag_pct: chamfer_px / (width as f64).hypot(height as f64) * 100.0,
            aspect_err_pct,
            internal_edge_match,
            slice_errors,
            overlay,
        });
    }

    if let Ok(out_overlay) = j["output_overlay"].s() {
        let overlays: Vec<&Image> = evals.iter().filter_map(|e| e.overlay.as_ref()).collect();
        if !overlays.is_empty() {
            let total_w: usize = overlays.iter().map(|i| i.w).sum();
            let max_h: usize = overlays.iter().map(|i| i.h).max().unwrap_or(1);
            let needed = total_w.saturating_mul(max_h).saturating_mul(3);
            if needed > memory.saturating_sub(overlay_bytes) {
                return fail(&format!(
                    "shape-diff overlay {total_w}x{max_h} px needs {needed} bytes, exceeds the remaining working-memory budget"
                ));
            }
            let mut combined = Image::new(total_w, max_h);
            let mut x = 0usize;
            for ov in overlays {
                combined.paste(x, 0, ov);
                x += ov.w;
            }
            combined.save(Path::new(out_overlay))?;
        }
    }

    let n_views = evals.len().max(1) as f64;
    let avg_iou = evals.iter().map(|e| e.iou).sum::<f64>() / n_views;
    let avg_chamfer = evals.iter().map(|e| e.chamfer_px).sum::<f64>() / n_views;
    let avg_chamfer_diag_pct = evals.iter().map(|e| e.chamfer_diag_pct).sum::<f64>() / n_views;
    let worst_aspect_err = evals
        .iter()
        .map(|e| e.aspect_err_pct)
        .max_by(|a, b| a.abs().total_cmp(&b.abs()))
        .unwrap_or(0.0);
    let avg_int_edge = evals.iter().map(|e| e.internal_edge_match).sum::<f64>() / n_views;

    let mut all_slices: Vec<&SliceErr> = evals.iter().flat_map(|e| e.slice_errors.iter()).collect();
    all_slices.sort_by(|a, b| {
        b.width_err_pct
            .abs()
            .total_cmp(&a.width_err_pct.abs())
            .then_with(|| a.view.cmp(&b.view))
            .then_with(|| a.span[0].total_cmp(&b.span[0]))
    });
    // signed error of the slice with the largest |width_err_pct|
    let worst_slice_pct = all_slices.first().map_or(0.0, |s| s.width_err_pct);

    // Verdict only when the request asks for one: a limit named in `thresholds`, or gate output,
    // whose table keeps the built-in 0.90 / 4 px / 5 % / 8 % for the limits it does not name.
    let th = &j["thresholds"];
    let gate = crate::gate::is_gate(j);
    let limit = |key: &str, gate_default: Option<f64>| -> R<Option<f64>> {
        if th[key] == J::Null {
            Ok(gate_default.filter(|_| gate))
        } else {
            th[key].f().map(Some)
        }
    };
    let iou_min = limit("silhouette_iou", Some(0.90))?;
    let chamfer_max = limit("contour_chamfer_px", Some(4.0))?;
    let chamfer_diag_max = limit("contour_chamfer_diag_pct", None)?;
    let aspect_max = limit("aspect_ratio_err_pct", Some(5.0))?;
    let slice_max = limit("slice_width_err_pct", Some(8.0))?;
    let verdict = [
        iou_min,
        chamfer_max,
        chamfer_diag_max,
        aspect_max,
        slice_max,
    ]
    .iter()
    .any(|l| l.is_some());
    let passed = iou_min.is_none_or(|v| avg_iou >= v)
        && chamfer_max.is_none_or(|v| avg_chamfer <= v)
        && chamfer_diag_max.is_none_or(|v| avg_chamfer_diag_pct <= v)
        && aspect_max.is_none_or(|v| worst_aspect_err.abs() <= v)
        && slice_max.is_none_or(|v| worst_slice_pct.abs() <= v);
    let measured = format!(
        "IOU={:.3} CHAMFER={:.1}px ASPECT={:+.1}% INT_EDGE={:.2} MAX_SLICE={:+.1}%",
        avg_iou, avg_chamfer, worst_aspect_err, avg_int_edge, worst_slice_pct
    );
    let summary = if verdict {
        format!(
            "SHAPE_DIFF={} {measured}",
            if passed { "PASS" } else { "FAIL" }
        )
    } else {
        measured
    };
    // Slices past the caller's slice limit, worst first.
    let over_limit: Vec<&SliceErr> = slice_max.map_or(Vec::new(), |lim| {
        all_slices
            .iter()
            .copied()
            .take_while(|s| s.width_err_pct.abs() > lim)
            .collect()
    });

    if gate {
        let mut issues = Vec::new();
        let axis_center = [
            (lo.0 + hi.0) * 0.5,
            (lo.1 + hi.1) * 0.5,
            (lo.2 + hi.2) * 0.5,
        ];
        if let Some(min) = iou_min
            && avg_iou < min
        {
            issues.push(
                crate::gate::GateIssue::target(
                    "silhouette_iou_pct",
                    "mesh",
                    (1.0 - avg_iou) * 100.0,
                    avg_iou * 100.0,
                    0,
                    vec![0],
                    Some(axis_center),
                )
                .with_threshold(min * 100.0),
            );
        }
        if let Some(max) = chamfer_max
            && avg_chamfer > max
        {
            issues.push(
                crate::gate::GateIssue::target(
                    "contour_chamfer_px",
                    "mesh",
                    avg_chamfer * 5.0,
                    avg_chamfer,
                    0,
                    vec![0],
                    Some(axis_center),
                )
                .with_threshold(max),
            );
        }
        if let Some(max) = chamfer_diag_max
            && avg_chamfer_diag_pct > max
        {
            issues.push(
                crate::gate::GateIssue::target(
                    "contour_chamfer_diag_pct",
                    "mesh",
                    avg_chamfer_diag_pct,
                    avg_chamfer_diag_pct,
                    0,
                    vec![0],
                    Some(axis_center),
                )
                .with_threshold(max),
            );
        }
        if let Some(max) = aspect_max
            && worst_aspect_err.abs() > max
        {
            issues.push(
                crate::gate::GateIssue::target(
                    "aspect_ratio_err_pct",
                    "mesh",
                    worst_aspect_err.abs(),
                    worst_aspect_err,
                    0,
                    vec![0],
                    Some(axis_center),
                )
                .with_threshold(max),
            );
        }
        // over_limit is empty without a slice limit
        if let Some(lim) = slice_max {
            for s in &over_limit {
                let mut pos = axis_center;
                pos[axis_idx] = (s.span[0] + s.span[1]) * 0.5;
                issues.push(
                    crate::gate::GateIssue::target(
                        "slice_width_err_pct",
                        &s.view,
                        s.width_err_pct.abs(),
                        s.width_err_pct,
                        0,
                        vec![0],
                        Some(pos),
                    )
                    .with_threshold(lim),
                );
            }
        }
        return Ok(crate::gate::build_gate_report(
            if passed { "PASS" } else { "FAIL" },
            [0, 0],
            issues,
            crate::gate::max_issues(j),
        ));
    }

    let suggested_patches: Vec<J> = over_limit
        .iter()
        .take(if compact { 3 } else { over_limit.len() })
        .map(|s| {
            let kind = if s.width_err_pct > 0.0 {
                "excess volume"
            } else {
                "missing volume"
            };
            obj([
                ("view", st(&s.view)),
                ("axis", st(axis_str)),
                ("span", nums(s.span.map(round4))),
                ("width_err_pct", J::Num(s.width_err_pct)),
                ("center_shift_m", J::Num(round4(s.center_shift_m))),
                ("recommended_scale", J::Num(round4(s.recommended_scale))),
                ("recommended_offset_m", J::Num(round4(s.recommended_offset_m))),
                (
                    "action",
                    st(&format!(
                        "Scale cross-section by {:.3}x in {axis_str}=[{:.3}, {:.3}]m ({kind} {:+.1}%, offset {:+.4}m)",
                        s.recommended_scale, s.span[0], s.span[1], s.width_err_pct, s.recommended_offset_m
                    )),
                ),
            ])
        })
        .collect();

    // Every number a verdict can be fed by, in every output mode.
    let mut out = obj([
        ("ok", J::Bool(true)),
        ("op", st("shape-diff")),
        ("summary", st(&summary)),
        ("silhouette_iou", J::Num(avg_iou)),
        ("contour_chamfer_px", J::Num(avg_chamfer)),
        ("contour_chamfer_diag_pct", J::Num(avg_chamfer_diag_pct)),
        ("aspect_ratio_err_pct", J::Num(worst_aspect_err)),
        ("slice_width_err_pct", J::Num(worst_slice_pct)),
    ]);
    if let Ok(p) = j["output_overlay"].s() {
        out["output_overlay"] = st(p);
    }
    if verdict {
        out["passed"] = J::Bool(passed);
    }
    if compact {
        if !suggested_patches.is_empty() {
            if over_limit.len() > suggested_patches.len() {
                out["suggested_patches_omitted"] = num(over_limit.len() - suggested_patches.len());
            }
            out["suggested_patches"] = arr(suggested_patches);
        }
        return Ok(out);
    }

    let slice_json = |s: &SliceErr| {
        obj([
            ("view", st(&s.view)),
            ("axis", st(axis_str)),
            ("span", nums(s.span.map(round4))),
            ("ref_width_px", J::Num(round2(s.ref_width_px))),
            ("model_width_px", J::Num(round2(s.model_width_px))),
            ("width_err_pct", J::Num(s.width_err_pct)),
            ("center_shift_m", J::Num(round4(s.center_shift_m))),
            ("recommended_scale", J::Num(round4(s.recommended_scale))),
            (
                "recommended_offset_m",
                J::Num(round4(s.recommended_offset_m)),
            ),
        ])
    };

    let mut flat_slices = Vec::new();
    for e in &evals {
        for s in &e.slice_errors {
            flat_slices.push(slice_json(s));
        }
    }

    out["axis"] = st(axis_str);
    out["internal_edge_match"] = J::Num(round4(avg_int_edge));
    out["slice_errors"] = arr(flat_slices);
    if verdict {
        out["suggested_patches"] = arr(suggested_patches);
    }
    if evals.len() > 1 {
        out["views"] = arr(evals.iter().map(|e| {
            obj([
                ("view", st(&e.view_name)),
                ("silhouette_iou", J::Num(round4(e.iou))),
                ("contour_chamfer_px", J::Num(round2(e.chamfer_px))),
                (
                    "contour_chamfer_diag_pct",
                    J::Num(round4(e.chamfer_diag_pct)),
                ),
                ("aspect_ratio_err_pct", J::Num(round2(e.aspect_err_pct))),
                ("internal_edge_match", J::Num(round4(e.internal_edge_match))),
            ])
        }));
    }
    Ok(out)
}
