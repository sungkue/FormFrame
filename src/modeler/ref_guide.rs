use super::preview_render::PreviewMesh;
use super::types::Aabb;
use crate::{J, R, V, arr, fail_hint, image::Image, img_decode::decode_image_rgba, num, obj, st};
use std::path::Path;

struct RefGrid {
    w: usize,
    h: usize,
    fg: Vec<bool>,
    depth: Option<Vec<f64>>,
    normal: Option<Vec<V>>,
    u_min: usize,
    u_max: usize,
    v_min: usize,
    v_max: usize,
}

#[inline]
fn rnum(x: f64, scale: f64) -> J {
    let r = (x * scale).round() / scale + 0.0;
    if r.is_finite() { J::Num(r) } else { J::Null }
}

fn load_ref_grid(depth_path: Option<&Path>, normal_path: Option<&Path>) -> R<RefGrid> {
    if depth_path.is_none() && normal_path.is_none() {
        return fail_hint(
            "ref_guide requires at least one of ref_depth or ref_normal",
            "Pass --ref-depth <depth.png> and/or --ref-normal <normal.png>.",
        );
    }
    let dec_d = match depth_path {
        Some(p) => {
            let bytes = std::fs::read(p)
                .map_err(|e| format!("failed to read ref_depth '{}': {e}", p.display()))?;
            Some(
                decode_image_rgba(&bytes, 512)?
                    .ok_or_else(|| format!("unsupported image format in '{}'", p.display()))?,
            )
        }
        None => None,
    };
    let dec_n = match normal_path {
        Some(p) => {
            let bytes = std::fs::read(p)
                .map_err(|e| format!("failed to read ref_normal '{}': {e}", p.display()))?;
            Some(
                decode_image_rgba(&bytes, 512)?
                    .ok_or_else(|| format!("unsupported image format in '{}'", p.display()))?,
            )
        }
        None => None,
    };

    let (w, h) = match (&dec_d, &dec_n) {
        (Some(d), _) => (d.w, d.h),
        (None, Some(n)) => (n.w, n.h),
        (None, None) => unreachable!(),
    };
    let total = w * h;
    let sample_rgba = |img: &crate::img_decode::DecodedImage, x: usize, y: usize| -> [u8; 4] {
        let sx = (x * img.w / w.max(1)).min(img.w.saturating_sub(1));
        let sy = (y * img.h / h.max(1)).min(img.h.saturating_sub(1));
        let o = (sy * img.w + sx) * 4;
        [
            img.rgba[o],
            img.rgba[o + 1],
            img.rgba[o + 2],
            img.rgba[o + 3],
        ]
    };

    let mut fg = vec![false; total];
    let has_alpha_cutout = (0..total).any(|i| {
        let (x, y) = (i % w, i / w);
        let ad = dec_d.as_ref().map_or(255, |im| sample_rgba(im, x, y)[3]);
        let an = dec_n.as_ref().map_or(255, |im| sample_rgba(im, x, y)[3]);
        ad < 32 || an < 32
    });

    // Corner background reference for opaque depth/normal images
    let corners = [
        (0, 0),
        (w.saturating_sub(1), 0),
        (0, h.saturating_sub(1)),
        (w.saturating_sub(1), h.saturating_sub(1)),
    ];
    let bg_d = dec_d.as_ref().map_or(0.0, |im| {
        corners
            .iter()
            .map(|&(cx, cy)| {
                let c = sample_rgba(im, cx, cy);
                (c[0] as f64 + c[1] as f64 + c[2] as f64) / (3.0 * 255.0)
            })
            .sum::<f64>()
            * 0.25
    });
    let bg_n = dec_n.as_ref().map_or([128.0, 128.0, 255.0], |im| {
        let mut acc = [0.0; 3];
        for &(cx, cy) in &corners {
            let c = sample_rgba(im, cx, cy);
            acc[0] += c[0] as f64;
            acc[1] += c[1] as f64;
            acc[2] += c[2] as f64;
        }
        [acc[0] * 0.25, acc[1] * 0.25, acc[2] * 0.25]
    });

    let mut depth_buf = dec_d.as_ref().map(|_| vec![0.0; total]);
    let mut norm_buf = dec_n.as_ref().map(|_| vec![V(0.0, 0.0, 1.0); total]);

    for y in 0..h {
        for x in 0..w {
            let idx = y * w + x;
            let mut is_fg = false;
            if has_alpha_cutout {
                let ad = dec_d.as_ref().map_or(255, |im| sample_rgba(im, x, y)[3]);
                let an = dec_n.as_ref().map_or(255, |im| sample_rgba(im, x, y)[3]);
                is_fg = ad >= 32 && an >= 32;
            }
            if let (Some(im), Some(db)) = (&dec_d, &mut depth_buf) {
                let c = sample_rgba(im, x, y);
                let luma = (c[0] as f64 + c[1] as f64 + c[2] as f64) / (3.0 * 255.0);
                db[idx] = luma;
                if !has_alpha_cutout && (luma - bg_d).abs() > 0.03 {
                    is_fg = true;
                }
            }
            if let (Some(im), Some(nb)) = (&dec_n, &mut norm_buf) {
                let c = sample_rgba(im, x, y);
                let nx = (c[0] as f64 / 255.0) * 2.0 - 1.0;
                let ny = (c[1] as f64 / 255.0) * 2.0 - 1.0;
                let nz = ((c[2] as f64 / 255.0) * 2.0 - 1.0).max(0.05);
                nb[idx] = V(nx, ny, nz).unit();
                if !has_alpha_cutout && dec_d.is_none() {
                    let diff = ((c[0] as f64 - bg_n[0]).abs()
                        + (c[1] as f64 - bg_n[1]).abs()
                        + (c[2] as f64 - bg_n[2]).abs())
                        / 255.0;
                    if diff > 0.06 {
                        is_fg = true;
                    }
                }
            }
            fg[idx] = is_fg;
        }
    }

    let (mut u_min, mut u_max, mut v_min, mut v_max) = (w, 0usize, h, 0usize);
    let mut fg_count = 0usize;
    for y in 0..h {
        for x in 0..w {
            if fg[y * w + x] {
                u_min = u_min.min(x);
                u_max = u_max.max(x);
                v_min = v_min.min(y);
                v_max = v_max.max(y);
                fg_count += 1;
            }
        }
    }
    if fg_count == 0 || u_min > u_max || v_min > v_max {
        return fail_hint(
            "reference depth/normal map has no detectable foreground silhouette",
            "Provide a PNG with alpha cutout or dark background (depth > 0 on the subject).",
        );
    }

    // Auto-detect DirectX (-Y green channel) vs OpenGL (+Y green channel):
    // Near the top silhouette rim (`v_min .. v_min + fg_h/6`), upward-facing top surfaces have `ny > 0` in OpenGL.
    if let Some(nb) = &mut norm_buf {
        let top_band = (v_min + ((v_max - v_min) / 8).max(2)).min(v_max);
        let (mut sum_ny, mut cnt) = (0.0, 0usize);
        for y in v_min..=top_band {
            for x in u_min..=u_max {
                if fg[y * w + x] && (y == 0 || !fg[(y - 1) * w + x]) {
                    sum_ny += nb[y * w + x].1;
                    cnt += 1;
                }
            }
        }
        if cnt >= 4 && (sum_ny / cnt as f64) < -0.08 {
            for n in nb.iter_mut() {
                n.1 = -n.1;
            }
        }
    }

    Ok(RefGrid {
        w,
        h,
        fg,
        depth: depth_buf,
        normal: norm_buf,
        u_min,
        u_max,
        v_min,
        v_max,
    })
}

/// Extracts distortion-corrected 3D cross-section profiles and normal crease landmarks
/// from a single front-view reference depth map and/or normal map PNG/JPEG.
pub fn extract_ref_guide(
    depth_path: Option<&Path>,
    normal_path: Option<&Path>,
    target_height_m: f64,
    ground_y: f64,
) -> R<J> {
    let g = load_ref_grid(depth_path, normal_path)?;
    let h_m = target_height_m.max(0.05);
    let fg_h_px = (g.v_max - g.v_min + 1).max(1) as f64;
    let fg_w_px = (g.u_max - g.u_min + 1).max(1) as f64;
    let mpp = h_m / fg_h_px;
    let u_mid = 0.5 * (g.u_min + g.u_max) as f64;

    // 1. Anti-distortion step A: calibrate raw depth [0..1] scale against normal-map slopes `-nx / nz`!
    let (calibrated_z_scale_m, calib_mode) = match (&g.depth, &g.normal) {
        (Some(db), Some(nb)) => {
            let mut ratios = Vec::new();
            for y in g.v_min..=g.v_max {
                for x in (g.u_min + 1)..g.u_max {
                    let i = y * g.w + x;
                    if g.fg[i] && g.fg[i - 1] && g.fg[i + 1] {
                        let n = nb[i];
                        let dd = (db[i + 1] - db[i - 1]).abs() * 0.5;
                        if n.2 > 0.38 && n.0.abs() > 0.06 && dd > 0.0015 {
                            let dz_true = (n.0.abs() / n.2) * mpp;
                            let ratio = dz_true / dd;
                            if ratio.is_finite() && ratio > 0.01 * h_m && ratio < 4.0 * h_m {
                                ratios.push(ratio);
                            }
                        }
                    }
                }
            }
            if ratios.len() >= 8 {
                ratios.sort_by(|a, b| a.total_cmp(b));
                let med = ratios[ratios.len() / 2].clamp(0.06 * h_m, 1.25 * h_m);
                (med, "normal_slope_calibrated")
            } else {
                (
                    (fg_w_px * mpp * 0.55).clamp(0.05 * h_m, 0.9 * h_m),
                    "aspect_fallback",
                )
            }
        }
        _ => (
            (fg_w_px * mpp * 0.55).clamp(0.05 * h_m, 0.9 * h_m),
            "silhouette_prior",
        ),
    };

    // 2. Anti-distortion step B: 20-slice height profile with `mean_nz` flat-blade vs 3D-volume classification!
    let n_slices = 20usize;
    let mut slices_out = Vec::with_capacity(n_slices);
    for s in 0..n_slices {
        // Slice `s=0` is bottom (`ground_y`), `s=n_slices-1` is top (`ground_y + h_m`)
        let t0 = s as f64 / n_slices as f64;
        let t1 = (s + 1) as f64 / n_slices as f64;
        let y_world = ground_y + h_m * (0.5 * (t0 + t1));
        let row_hi = (g.v_max as f64 - t0 * (fg_h_px - 1.0)).round() as usize;
        let row_lo = (g.v_max as f64 - t1 * (fg_h_px - 1.0)).round() as usize;
        let r0 = row_lo.min(row_hi).clamp(g.v_min, g.v_max);
        let r1 = row_lo.max(row_hi).clamp(g.v_min, g.v_max);

        let mut u_lo = g.w;
        let mut u_hi = 0usize;
        let mut d_lo = f64::INFINITY;
        let mut d_hi = f64::NEG_INFINITY;
        let mut sum_nz = 0.0;
        let mut cnt = 0usize;
        let mut max_runs = 0usize;
        let mut max_single_run_px = 0usize;

        for y in r0..=r1 {
            let mut in_run = false;
            let mut runs = 0usize;
            let mut cur_run = 0usize;
            for x in g.u_min..=g.u_max {
                let i = y * g.w + x;
                if g.fg[i] {
                    if !in_run {
                        in_run = true;
                        runs += 1;
                        cur_run = 0;
                    }
                    cur_run += 1;
                    max_single_run_px = max_single_run_px.max(cur_run);
                    u_lo = u_lo.min(x);
                    u_hi = u_hi.max(x);
                    if let Some(db) = &g.depth {
                        d_lo = d_lo.min(db[i]);
                        d_hi = d_hi.max(db[i]);
                    }
                    if let Some(nb) = &g.normal {
                        sum_nz += nb[i].2;
                    }
                    cnt += 1;
                } else {
                    in_run = false;
                }
            }
            max_runs = max_runs.max(runs);
        }
        if cnt == 0 || u_lo > u_hi {
            continue;
        }
        let rx_m = 0.5 * ((u_hi - u_lo + 1) as f64) * mpp;
        let x_center_m = (0.5 * (u_lo + u_hi) as f64 - u_mid) * mpp;
        let mean_nz = if g.normal.is_some() {
            sum_nz / cnt as f64
        } else {
            0.78
        };
        let dz_front_m = if d_hi > d_lo {
            (d_hi - d_lo) * calibrated_z_scale_m
        } else {
            0.0
        };
        let limb_rx_m = 0.5 * (max_single_run_px as f64) * mpp;
        let ref_rx = if max_runs >= 2 {
            limb_rx_m.max(rx_m * 0.32)
        } else {
            rx_m
        };
        let (shape_kind, rz_m) = if mean_nz >= 0.91 {
            // Flat blade / thin plate: prevent cylindrical over-inflation!
            let thin = (ref_rx * (1.22 - mean_nz).clamp(0.08, 0.36))
                .max(dz_front_m * 0.85)
                .max(0.002);
            ("flat", thin)
        } else {
            // Rounded 3D body / limb / helm / grip: prevent 2.5D bas-relief coin-flattening!
            let roll = (1.10 - 0.34 * ((mean_nz - 0.62) / 0.29).clamp(0.0, 1.0)).clamp(0.68, 1.0);
            let full_rz = (ref_rx * roll * 0.86)
                .max(dz_front_m * 1.65)
                .min(rx_m * 1.15);
            (
                if max_runs >= 2 {
                    "split_round"
                } else {
                    "round"
                },
                full_rz,
            )
        };
        let mut row_j = obj([
            ("y_m", rnum(y_world, 1e4)),
            ("x_center_m", rnum(x_center_m, 1e4)),
            ("rx_m", rnum(rx_m, 1e4)),
            ("rz_m", rnum(rz_m, 1e4)),
            ("section", st(shape_kind)),
            ("mean_nz", rnum(mean_nz, 1e3)),
        ]);
        if max_runs >= 2 {
            row_j["segments"] = num(max_runs);
            row_j["limb_rx_m"] = rnum(limb_rx_m, 1e4);
        }
        slices_out.push(row_j);
    }

    // 3. Normal discontinuities: horizontal crease heights & centerline groove/slit range!
    let mut creases_y = Vec::new();
    let mut groove_rows = Vec::new();
    if let Some(nb) = &g.normal {
        let mut row_grad = vec![0.0; g.h];
        for y in (g.v_min + 1)..g.v_max {
            let (mut sg, mut c) = (0.0, 0usize);
            for x in g.u_min..=g.u_max {
                let i = y * g.w + x;
                if g.fg[i] && g.fg[i - g.w] && g.fg[i + g.w] {
                    sg += (nb[i + g.w] - nb[i - g.w]).len();
                    c += 1;
                }
            }
            if c >= 3 {
                row_grad[y] = sg / c as f64;
            }
            // Check inward-facing groove/slit near centerline (`u_mid ± 4px`)
            let um = (u_mid.round() as usize).clamp(3, g.w.saturating_sub(4));
            let nl = nb[y * g.w + um - 2];
            let nr = nb[y * g.w + um + 2];
            let slit_gap = !g.fg[y * g.w + um]
                && (1..=8).any(|d| um >= d && g.fg[y * g.w + um - d])
                && (1..=8).any(|d| um + d < g.w && g.fg[y * g.w + um + d]);
            if slit_gap || (g.fg[y * g.w + um] && nl.0 > 0.10 && nr.0 < -0.10) {
                let ym = ground_y + h_m * ((g.v_max - y) as f64 / (fg_h_px - 1.0).max(1.0));
                groove_rows.push(ym);
            }
        }
        let min_sep_px = ((fg_h_px * 0.05) as usize).max(3);
        let mut peaks: Vec<(f64, usize)> = ((g.v_min + 2)..(g.v_max.saturating_sub(1)))
            .filter(|&y| {
                row_grad[y] > 0.10
                    && row_grad[y] >= row_grad[y - 1]
                    && row_grad[y] >= row_grad[y + 1]
            })
            .map(|y| (row_grad[y], y))
            .collect();
        peaks.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut chosen_y_px: Vec<usize> = Vec::new();
        for (_, y) in peaks {
            if chosen_y_px.iter().all(|&py| py.abs_diff(y) >= min_sep_px) {
                chosen_y_px.push(y);
                if chosen_y_px.len() >= 6 {
                    break;
                }
            }
        }
        chosen_y_px.sort_unstable();
        for y in chosen_y_px.into_iter().rev() {
            let ym = ground_y + h_m * ((g.v_max - y) as f64 / (fg_h_px - 1.0).max(1.0));
            creases_y.push(rnum(ym, 1e4));
        }
    }
    let groove_range = if groove_rows.len() >= 4 {
        let lo = groove_rows.iter().copied().fold(f64::INFINITY, f64::min);
        let hi = groove_rows
            .iter()
            .copied()
            .fold(f64::NEG_INFINITY, f64::max);
        arr([rnum(lo, 1e4), rnum(hi, 1e4)])
    } else {
        J::Null
    };

    Ok(obj([
        ("target_height_m", rnum(h_m, 1e4)),
        ("ground_y_m", rnum(ground_y, 1e4)),
        ("total_width_m", rnum(fg_w_px * mpp, 1e4)),
        ("calibrated_z_scale_m", rnum(calibrated_z_scale_m, 1e4)),
        ("distortion_calibration", st(calib_mode)),
        ("height_profile", arr(slices_out)),
        (
            "normal_features",
            obj([
                ("horizontal_creases_y_m", arr(creases_y)),
                ("center_groove_or_slit_y_m", groove_range),
            ]),
        ),
    ]))
}

/// Compares the realized 3D model (+Z front view) against the reference depth/normal maps.
pub fn compare_model_to_ref(
    items: &[PreviewMesh<'_>],
    depth_path: Option<&Path>,
    normal_path: Option<&Path>,
    diff_png_out: Option<&Path>,
) -> R<J> {
    let g = load_ref_grid(depth_path, normal_path)?;
    let Some(bounds) = Aabb::from_points(
        items
            .iter()
            .flat_map(|it| it.mesh.pos.iter().copied())
            .filter(|p| p.0.is_finite() && p.1.is_finite() && p.2.is_finite()),
    ) else {
        return fail_hint(
            "model has no vertices to compare",
            "Add at least one non-empty part.",
        );
    };

    const S: usize = 256;
    let ref_fg_w = (g.u_max - g.u_min + 1).max(1) as f64;
    let ref_fg_h = (g.v_max - g.v_min + 1).max(1) as f64;
    let ref_aspect = ref_fg_w / ref_fg_h;

    let m_ext = bounds.size();
    let m_h = m_ext.1.max(1e-6);
    let m_w = m_ext.0.max(1e-6);
    let mod_aspect = m_w / m_h;

    // Frame both reference and model in normalized height-aligned `[0..S]` canvas (vertical = 90% of S, horizontal centered by height scale!)
    let pad_frac = 0.05;
    let usable_h = S as f64 * (1.0 - 2.0 * pad_frac);
    let max_aspect = ref_aspect.max(mod_aspect).max(1.0);
    let scale_px_per_h = usable_h / max_aspect;

    // Sample reference onto S x S height-aligned frame
    let mut r_fg = vec![false; S * S];
    let mut r_d = vec![0.0f64; S * S];
    let mut r_n = vec![V(0.0, 0.0, 1.0); S * S];
    let r_px_w = ref_aspect * scale_px_per_h;
    let r_px_h = scale_px_per_h;
    let r_x0 = 0.5 * (S as f64 - r_px_w);
    let r_y0 = 0.5 * (S as f64 - r_px_h);
    for py in 0..S {
        let ty = (py as f64 + 0.5 - r_y0) / r_px_h;
        if !(0.0..=1.0).contains(&ty) {
            continue;
        }
        let sy = (g.v_min as f64 + ty * (ref_fg_h - 1.0)).round() as usize;
        let sy = sy.clamp(g.v_min, g.v_max);
        for px in 0..S {
            let tx = (px as f64 + 0.5 - r_x0) / r_px_w;
            if !(0.0..=1.0).contains(&tx) {
                continue;
            }
            let sx = (g.u_min as f64 + tx * (ref_fg_w - 1.0)).round() as usize;
            let sx = sx.clamp(g.u_min, g.u_max);
            let si = sy * g.w + sx;
            let di = py * S + px;
            r_fg[di] = g.fg[si];
            if let Some(db) = &g.depth {
                r_d[di] = db[si];
            }
            if let Some(nb) = &g.normal {
                r_n[di] = nb[si];
            }
        }
    }

    // Orthographic +Z raster of realized 3D model onto the same height-aligned S x S frame!
    let m_px_h = scale_px_per_h;
    let m_px_per_m = m_px_h / m_h;
    let m_cx = 0.5 * (bounds.min.0 + bounds.max.0);
    let m_cy = 0.5 * (bounds.min.1 + bounds.max.1);
    let mut m_fg = vec![false; S * S];
    let mut m_z = vec![f64::NEG_INFINITY; S * S];
    let mut m_n = vec![V(0.0, 0.0, 1.0); S * S];

    let proj = |p: V| -> (f64, f64, f64) {
        (
            0.5 * S as f64 + (p.0 - m_cx) * m_px_per_m,
            0.5 * S as f64 - (p.1 - m_cy) * m_px_per_m,
            p.2,
        )
    };
    let edge = |a: (f64, f64, f64), b: (f64, f64, f64), x: f64, y: f64| -> f64 {
        (x - a.0) * (b.1 - a.1) - (y - a.1) * (b.0 - a.0)
    };

    for item in items {
        for tri in &item.mesh.tris {
            let [ia, ib, ic] = tri.map(|i| i as usize);
            let (Some(&pa), Some(&pb), Some(&pc)) = (
                item.mesh.pos.get(ia),
                item.mesh.pos.get(ib),
                item.mesh.pos.get(ic),
            ) else {
                continue;
            };
            let raw_fn = (pb - pa).cross(pc - pa);
            if raw_fn.dot(raw_fn) < 1e-24 {
                continue;
            }
            let face_n = raw_fn.unit();
            let vn = |i: usize| {
                item.mesh
                    .nrm
                    .get(i)
                    .copied()
                    .filter(|n| n.dot(*n) > 1e-24)
                    .unwrap_or(face_n)
            };
            let (na, nb, nc) = (vn(ia), vn(ib), vn(ic));
            let (q0, q1, q2) = (proj(pa), proj(pb), proj(pc));
            let area = edge(q0, q1, q2.0, q2.1);
            if area.abs() < 1e-10 {
                continue;
            }
            let inv_a = 1.0 / area;
            let x0 = q0.0.min(q1.0).min(q2.0).floor().clamp(0.0, S as f64 - 1.0) as usize;
            let x1 = q0.0.max(q1.0).max(q2.0).ceil().clamp(0.0, S as f64 - 1.0) as usize;
            let y0 = q0.1.min(q1.1).min(q2.1).floor().clamp(0.0, S as f64 - 1.0) as usize;
            let y1 = q0.1.max(q1.1).max(q2.1).ceil().clamp(0.0, S as f64 - 1.0) as usize;
            for py in y0..=y1 {
                let fy = py as f64 + 0.5;
                for px in x0..=x1 {
                    let fx = px as f64 + 0.5;
                    let w0 = edge(q1, q2, fx, fy) * inv_a;
                    let w1 = edge(q2, q0, fx, fy) * inv_a;
                    let w2 = 1.0 - w0 - w1;
                    if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                        continue;
                    }
                    let z = w0 * q0.2 + w1 * q1.2 + w2 * q2.2;
                    let idx = py * S + px;
                    if z > m_z[idx] {
                        m_z[idx] = z;
                        m_fg[idx] = true;
                        let mut interp_n = (na * w0 + nb * w1 + nc * w2).unit();
                        if interp_n.2 < 0.0 {
                            interp_n = -interp_n;
                        }
                        m_n[idx] = interp_n;
                    }
                }
            }
        }
    }

    let (mut inter, mut uni) = (0usize, 0usize);
    let mut cos_sum = 0.0;
    let mut rd_vals = Vec::new();
    let mut mz_vals = Vec::new();
    for i in 0..(S * S) {
        if r_fg[i] || m_fg[i] {
            uni += 1;
        }
        if r_fg[i] && m_fg[i] {
            inter += 1;
            cos_sum += m_n[i].dot(r_n[i]).clamp(-1.0, 1.0);
            if g.depth.is_some() {
                rd_vals.push(r_d[i]);
                mz_vals.push(m_z[i]);
            }
        }
    }
    let iou = if uni > 0 {
        inter as f64 / uni as f64
    } else {
        0.0
    };
    let normal_cos_sim = if g.normal.is_some() && inter > 0 {
        rnum(cos_sum / inter as f64, 1e4)
    } else {
        J::Null
    };
    let depth_mae_norm = if g.depth.is_some() && rd_vals.len() >= 4 {
        let min_max = |v: &[f64]| {
            let lo = v.iter().copied().fold(f64::INFINITY, f64::min);
            let hi = v.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            (lo, (hi - lo).max(1e-9))
        };
        let (r_lo, r_sp) = min_max(&rd_vals);
        let (m_lo, m_sp) = min_max(&mz_vals);
        let mae: f64 = rd_vals
            .iter()
            .zip(&mz_vals)
            .map(|(&rv, &mv)| ((rv - r_lo) / r_sp - (mv - m_lo) / m_sp).abs())
            .sum::<f64>()
            / rd_vals.len() as f64;
        rnum(mae, 1e4)
    } else {
        J::Null
    };

    // 8 vertical bands (0 = bottom .. 7 = top): `(model_width - ref_width) / ref_height * 100`
    let mut band_deltas = Vec::with_capacity(8);
    let y_top = r_y0.round().clamp(0.0, S as f64 - 1.0) as usize;
    let y_bot = (r_y0 + r_px_h).round().clamp(1.0, S as f64) as usize;
    let span_rows = y_bot.saturating_sub(y_top).max(8);
    for b in 0..8 {
        // bottom-to-top
        let r_end = y_bot.saturating_sub(b * span_rows / 8);
        let r_start = y_bot.saturating_sub((b + 1) * span_rows / 8);
        let (mut rw_sum, mut mw_sum, mut rows_n) = (0.0, 0.0, 0usize);
        for py in r_start..r_end.min(S) {
            let span_of = |mask: &[bool]| -> f64 {
                let lo = (0..S).find(|&x| mask[py * S + x]);
                let hi = (0..S).rev().find(|&x| mask[py * S + x]);
                match (lo, hi) {
                    (Some(a), Some(b)) if b >= a => (b - a + 1) as f64,
                    _ => 0.0,
                }
            };
            rw_sum += span_of(&r_fg);
            mw_sum += span_of(&m_fg);
            rows_n += 1;
        }
        let delta_pct = if rows_n > 0 && r_px_h > 1e-6 {
            ((mw_sum - rw_sum) / rows_n as f64) / r_px_h * 100.0
        } else {
            0.0
        };
        band_deltas.push(rnum(delta_pct, 10.0));
    }

    if let Some(out_p) = diff_png_out {
        let mut canvas = Image::new(S * 2, S);
        for py in 0..S {
            for px in 0..S {
                let i = py * S + px;
                let sil_c = match (r_fg[i], m_fg[i]) {
                    (true, true) => [70, 200, 120],
                    (true, false) => [230, 80, 75],
                    (false, true) => [80, 145, 235],
                    (false, false) => [28, 32, 38],
                };
                canvas.put(px as i32, py as i32, sil_c);
                let err_c = if r_fg[i] && m_fg[i] {
                    let sim = if g.normal.is_some() {
                        m_n[i].dot(r_n[i]).clamp(0.0, 1.0)
                    } else {
                        1.0
                    };
                    let err = 1.0 - sim;
                    [
                        (45.0 + 205.0 * err).clamp(0.0, 255.0) as u8,
                        (95.0 + 75.0 * err).clamp(0.0, 255.0) as u8,
                        (115.0 * (1.0 - err) + 40.0 * err).clamp(0.0, 255.0) as u8,
                    ]
                } else if r_fg[i] || m_fg[i] {
                    [165, 65, 65]
                } else {
                    [28, 32, 38]
                };
                canvas.put((S + px) as i32, py as i32, err_c);
            }
        }
        canvas.label(8, 8, "SILHOUETTE DIFF");
        canvas.label(S + 8, 8, "NORMAL DIFF");
        if let Some(parent) = out_p.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        let fname = out_p
            .file_name()
            .ok_or("diff_png_out has no filename")?
            .to_string_lossy();
        let stage_target =
            out_p.with_file_name(format!(".{fname}.{}.stage.png", std::process::id()));
        let mut out = canvas.staged(&stage_target, None)?;
        out.path = out_p.to_path_buf();
        out.finish_replace()?;
    }

    let mut res = obj([
        ("silhouette_iou", rnum(iou, 1e4)),
        (
            "aspect_width_over_height",
            obj([
                ("ref", rnum(ref_aspect, 1e4)),
                ("model", rnum(mod_aspect, 1e4)),
            ]),
        ),
        ("normal_cos_sim", normal_cos_sim),
        ("depth_mae_norm", depth_mae_norm),
        ("band_width_delta_pct", arr(band_deltas)),
    ]);
    if let Some(dp) = diff_png_out {
        res["diff_preview"] = st(&dp.to_string_lossy());
    }
    Ok(res)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modeler::build::mesh::build_analytic_shape;
    use crate::modeler::types::{Dir, ShapeSpec};

    fn write_temp_rgba_png(tag: &str, w: usize, h: usize, rgba: &[u8]) -> std::path::PathBuf {
        let mut rgb_im = Image::new(w, h);
        let mut alpha_im = Image::new(w, h);
        for i in 0..(w * h) {
            rgb_im.rgb[i * 3..i * 3 + 3].copy_from_slice(&rgba[i * 4..i * 4 + 3]);
            alpha_im.rgb[i * 3..i * 3 + 3].fill(rgba[i * 4 + 3]);
        }
        let p = std::env::temp_dir().join(format!(
            "ff_ref_guide_{tag}_{}_{}.png",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        rgb_im
            .staged(&p, Some(&alpha_im))
            .unwrap()
            .finish()
            .unwrap();
        p
    }

    #[test]
    fn anti_distortion_recovers_crushed_cylinder_depth_and_keeps_flat_blade_thin() {
        let n = 128usize;
        let mut cyl_d = vec![0u8; n * n * 4];
        let mut cyl_n = vec![0u8; n * n * 4];
        let mut blade_n = vec![0u8; n * n * 4];
        for y in 16..112 {
            for x in 32..96 {
                let u = ((x as f64 - 63.5) / 32.0).clamp(-0.99, 0.99);
                let z = (1.0 - u * u).sqrt();
                let o = (y * n + x) * 4;
                // Deliberately 0.25x crushed depth!
                let d_crushed = ((0.30 + 0.15 * z) * 255.0) as u8;
                cyl_d[o..o + 4].copy_from_slice(&[d_crushed, d_crushed, d_crushed, 255]);
                // True cylinder normal `(u, 0, z)`
                cyl_n[o..o + 4].copy_from_slice(&[
                    ((u * 0.5 + 0.5) * 255.0) as u8,
                    128,
                    ((z * 0.5 + 0.5) * 255.0) as u8,
                    255,
                ]);
                // Flat blade normal (`nz ~ 0.98`)
                let bx = if u >= 0.0 { 0.18 } else { -0.18 };
                let bz = (1.0_f64 - bx * bx).sqrt();
                blade_n[o..o + 4].copy_from_slice(&[
                    ((bx * 0.5 + 0.5) * 255.0) as u8,
                    128,
                    ((bz * 0.5 + 0.5) * 255.0) as u8,
                    255,
                ]);
            }
        }
        let pd = write_temp_rgba_png("cyl_d", n, n, &cyl_d);
        let pn = write_temp_rgba_png("cyl_n", n, n, &cyl_n);
        let pb = write_temp_rgba_png("blade_n", n, n, &blade_n);

        let g_cyl = extract_ref_guide(Some(&pd), Some(&pn), 1.0, 0.0).unwrap();
        let mid = &g_cyl["height_profile"].items().unwrap()[10];
        let rx = mid["rx_m"].f().unwrap();
        let rz = mid["rz_m"].f().unwrap();
        assert_eq!(mid["section"], st("round"));
        assert!(
            rz >= 0.72 * rx,
            "anti-distortion should recover 3D cylinder depth: rx={rx}, rz={rz}"
        );

        let g_bl = extract_ref_guide(None, Some(&pb), 1.0, 0.0).unwrap();
        let bmid = &g_bl["height_profile"].items().unwrap()[10];
        assert_eq!(bmid["section"], st("flat"));
        assert!(bmid["rz_m"].f().unwrap() < 0.35 * bmid["rx_m"].f().unwrap());

        let cyl_mesh = build_analytic_shape(&ShapeSpec::Cyl {
            r_bottom: 0.33,
            r_top: 0.33,
            h: 1.0,
            axis: Dir::Up,
            segs: 32,
        })
        .unwrap();
        let pm = [PreviewMesh {
            name: "cyl",
            mesh: &cyl_mesh,
            srgb: [0.7, 0.7, 0.7],
            metallic: 0.1,
            roughness: 0.5,
        }];
        let cmp = compare_model_to_ref(&pm, Some(&pd), Some(&pn), None).unwrap();
        for forbidden in ["status", "pass", "passed", "ok"] {
            assert_eq!(cmp[forbidden], J::Null);
        }
        assert!(cmp["silhouette_iou"].f().unwrap() > 0.90);
        assert!(cmp["normal_cos_sim"].f().unwrap() > 0.90);

        let _ = std::fs::remove_file(&pd);
        let _ = std::fs::remove_file(&pn);
        let _ = std::fs::remove_file(&pb);
    }
}
