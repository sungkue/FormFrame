use super::{Frame, NEAR, View};
use crate::{film::Film, json::J, math::V};
use std::sync::atomic::{AtomicBool, Ordering};

// Energy caps of the CPU screen-space passes. A cap that lowers a value in a frame is reported
// once per job as an `adjusted` row (the GPU shaders hard-code their own and do not report).
const GI_SOURCE_MAX: f64 = 2.2;
const GI_BOUNCE_MAX: f64 = 2.5;
const SSR_MAX: f64 = 5.5;
const GOD_RAY_SOURCE_MAX: f64 = 4.0;

fn capped(field: &str, cap: f64, why: &str) {
    crate::system::adjusted(field, J::Null, J::Num(cap), why);
}

/// A requested pass this CPU path skips for the view: reported, then nothing is drawn.
fn skipped(field: &str, strength: f64, ortho: bool) {
    let why = if ortho {
        "unsupported_orthographic"
    } else {
        "unsupported_non_pbr"
    };
    crate::system::adjusted(field, J::Num(strength), J::Null, why);
}

impl Frame {
    pub(super) fn add_screen_space_gi(
        &mut self,
        view: View,
        film: &Film,
        w: usize,
        h: usize,
        ss: usize,
    ) {
        let Some(gi_strength) = film.ssgi else {
            return;
        };
        if gi_strength > 0.0 && (!film.pbr || view.ortho) {
            skipped("ssgi", gi_strength, view.ortho);
            return;
        }
        if gi_strength <= 0.0
            || self.hdr.is_empty()
            || self.normals.is_empty()
            || self.albedo.is_empty()
            || w == 0
            || h == 0
        {
            return;
        }
        let src_max = GI_SOURCE_MAX as f32;
        let mut src_capped = false;
        let gi_src: Vec<[f32; 3]> = self
            .hdr
            .iter()
            .map(|c| {
                c.map(|v| {
                    src_capped |= v > src_max;
                    v.min(src_max)
                })
            })
            .collect();
        if src_capped {
            capped("ssgi", GI_SOURCE_MAX, "gi_source_capped");
        }
        let bounce_capped = AtomicBool::new(false);
        let mips = build_hdr_mips(&gi_src, w, h);
        let focal = view.focal / ss as f64;
        let cx = w as f64 * 0.5;
        let cy = h as f64 * 0.5;
        let z_buf = &self.z;
        let normals = &self.normals;
        let albedo = &self.albedo;
        let min_dim = w.min(h) as f64;
        let r0 = (min_dim * 0.020).clamp(2.0, 16.0);
        let r1 = (min_dim * 0.065).clamp(4.0, 48.0);
        let r2 = (min_dim * 0.180).clamp(6.0, 130.0);
        use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, FRAC_PI_8, PI};
        let taps: [(f64, usize, f64); 12] = [
            (r0, 2, 0.0),
            (r0, 2, FRAC_PI_2),
            (r0, 2, PI),
            (r0, 2, 3.0 * FRAC_PI_2),
            (r1, 3, FRAC_PI_8),
            (r1, 3, 5.0 * FRAC_PI_8),
            (r1, 3, 9.0 * FRAC_PI_8),
            (r1, 3, 13.0 * FRAC_PI_8),
            (r2, 3, FRAC_PI_4),
            (r2, 3, 3.0 * FRAC_PI_4),
            (r2, 3, 5.0 * FRAC_PI_4),
            (r2, 3, 7.0 * FRAC_PI_4),
        ];

        crate::parallel::rows(&mut self.hdr, w, |y, row| {
            let row_off = y * w;
            let mut row_capped = false;
            for (x, px) in row.iter_mut().enumerate() {
                let i = row_off + x;
                let iz = z_buf[i];
                if iz <= 0.0 {
                    continue;
                }
                let depth = 1.0 / iz as f64;
                let p_cam = V(
                    (x as f64 + 0.5 - cx) * depth / focal,
                    (cy - y as f64 - 0.5) * depth / focal,
                    depth,
                );
                let n_raw = normals[i];
                let n_cam = V(
                    n_raw[0] as f64 / 127.0,
                    n_raw[1] as f64 / 127.0,
                    -(n_raw[2] as f64) / 127.0,
                )
                .unit();
                if n_cam.len() < 0.5 {
                    continue;
                }
                let mut h_seed =
                    (x as u32).wrapping_mul(0x9e3779b1) ^ (y as u32).wrapping_mul(0x85ebca77);
                h_seed ^= h_seed >> 16;
                h_seed = h_seed.wrapping_mul(0x7feb352d);
                h_seed ^= h_seed >> 15;
                let rot = (h_seed as f64 / u32::MAX as f64) * std::f64::consts::TAU;
                let mut sum = [0.0_f64; 3];
                let mut hits = 0usize;
                for (radius, mip_lvl, base_ang) in taps {
                    let (sa, ca) = (rot + base_ang).sin_cos();
                    let nx = (x as f64 + radius * ca).round() as isize;
                    let ny = (y as f64 + radius * sa).round() as isize;
                    if nx < 0 || ny < 0 || nx >= w as isize || ny >= h as isize {
                        continue;
                    }
                    let j = ny as usize * w + nx as usize;
                    let jz = z_buf[j];
                    if jz <= 0.0 {
                        continue;
                    }
                    let dj = 1.0 / jz as f64;
                    let pj = V(
                        (nx as f64 + 0.5 - cx) * dj / focal,
                        (cy - ny as f64 - 0.5) * dj / focal,
                        dj,
                    );
                    let diff = pj - p_cam;
                    let dist2 = diff.dot(diff);
                    if dist2 < 0.01 || dist2 > 30.0 {
                        continue;
                    }
                    let dir = diff * (1.0 / dist2.sqrt());
                    let facing = n_cam.dot(dir).max(0.0);
                    if facing <= 0.0 {
                        continue;
                    }
                    let nj_raw = normals[j];
                    let nj = V(
                        nj_raw[0] as f64 / 127.0,
                        nj_raw[1] as f64 / 127.0,
                        -(nj_raw[2] as f64) / 127.0,
                    )
                    .unit();
                    let back = if nj.len() > 0.5 {
                        0.35 + 0.65 * nj.dot(-dir).max(0.0)
                    } else {
                        0.5
                    };
                    let weight = facing * back / (1.0 + dist2 * 0.35);
                    let sample = sample_mip(&mips, mip_lvl as f64, nx as f64, ny as f64);
                    for k in 0..3 {
                        sum[k] += sample[k] as f64 * weight;
                    }
                    hits += 1;
                }
                if hits == 0 {
                    continue;
                }
                let scale = gi_strength * 0.42 / (hits.max(3) as f64);
                let alb = albedo[i];
                for k in 0..3 {
                    let bounce = (sum[k] * scale * (alb[k] as f64 / 255.0)) as f32;
                    row_capped |= bounce > GI_BOUNCE_MAX as f32;
                    px[k] += bounce.min(GI_BOUNCE_MAX as f32);
                }
            }
            if row_capped {
                bounce_capped.store(true, Ordering::Relaxed);
            }
        });
        if bounce_capped.into_inner() {
            capped("ssgi", GI_BOUNCE_MAX, "gi_bounce_capped");
        }
    }

    pub(super) fn add_screen_space_reflections(
        &mut self,
        view: View,
        film: &Film,
        w: usize,
        h: usize,
        ss: usize,
    ) {
        let Some(ssr_strength) = film.ssr else {
            return;
        };
        if ssr_strength > 0.0 && (!film.pbr || view.ortho) {
            skipped("ssr", ssr_strength, view.ortho);
            return;
        }
        if ssr_strength <= 0.0
            || self.hdr.is_empty()
            || self.normals.is_empty()
            || self.ssr_surf.is_empty()
            || w == 0
            || h == 0
        {
            return;
        }
        let hit_capped = AtomicBool::new(false);
        let focal = view.focal / ss as f64;
        let cx = w as f64 * 0.5;
        let cy = h as f64 * 0.5;
        let mips = build_hdr_mips(&self.hdr, w, h);
        let z_buf = &self.z;
        let normals = &self.normals;
        let surf = &self.ssr_surf;
        const STEPS: usize = 48;
        const MAX_DIST: f64 = 16.0;

        crate::parallel::rows(&mut self.hdr, w, |y, row| {
            let row_off = y * w;
            let mut row_capped = false;
            for (x, px) in row.iter_mut().enumerate() {
                let i = row_off + x;
                let iz = z_buf[i];
                if iz <= 0.0 {
                    continue;
                }
                let rough = surf[i][0] as f64 / 255.0;
                if rough >= 0.55 {
                    continue;
                }
                let f0 = surf[i][1] as f64 / 255.0;
                let depth = 1.0 / iz as f64;
                let p_cam = V(
                    (x as f64 + 0.5 - cx) * depth / focal,
                    (cy - y as f64 - 0.5) * depth / focal,
                    depth,
                );
                let n_raw = normals[i];
                let n_cam = V(
                    n_raw[0] as f64 / 127.0,
                    n_raw[1] as f64 / 127.0,
                    -(n_raw[2] as f64) / 127.0,
                )
                .unit();
                if n_cam.len() < 0.5 {
                    continue;
                }
                let v_in = p_cam.unit();
                let ndotv = (-v_in.dot(n_cam)).clamp(0.01, 1.0);
                let r_cam = (v_in - n_cam * (2.0 * v_in.dot(n_cam))).unit();
                if r_cam.2 <= 0.04 {
                    continue;
                }
                let ign = (52.9829189_f64
                    * (0.06711056 * x as f64 + 0.00583715 * y as f64).fract())
                .fract();
                let ray_origin = p_cam + n_cam * (depth * 0.015).clamp(0.02, 0.08);
                let mut step = (depth * 0.025).clamp(0.04, 0.18);
                let mut prev_t = step * (0.4 + 0.4 * ign);
                let mut t = prev_t + step * (0.6 + 0.4 * ign);
                let mut hit: Option<(f64, f64, f64)> = None;
                for _ in 0..STEPS {
                    let q = ray_origin + r_cam * t;
                    if q.2 <= NEAR || t > MAX_DIST {
                        break;
                    }
                    let sx = cx + q.0 * focal / q.2;
                    let sy = cy - q.1 * focal / q.2;
                    if sx < 0.0 || sy < 0.0 || sx >= w as f64 || sy >= h as f64 {
                        break;
                    }
                    let hx = sx as usize;
                    let hy = sy as usize;
                    if hx == x && hy == y {
                        prev_t = t;
                        t += step;
                        step *= 1.06;
                        continue;
                    }
                    let hiz = z_buf[hy * w + hx];
                    if hiz > 0.0 {
                        let scene_d = 1.0 / hiz as f64;
                        let thickness = (step * 2.4).max(0.18);
                        if q.2 > scene_d && q.2 - scene_d < thickness {
                            let mut lo = prev_t;
                            let mut hi = t;
                            let mut best = (sx, sy, hi);
                            for _ in 0..4 {
                                let mid = 0.5 * (lo + hi);
                                let mq = ray_origin + r_cam * mid;
                                if mq.2 <= NEAR {
                                    break;
                                }
                                let msx = cx + mq.0 * focal / mq.2;
                                let msy = cy - mq.1 * focal / mq.2;
                                if msx < 0.0 || msy < 0.0 || msx >= w as f64 || msy >= h as f64 {
                                    break;
                                }
                                let miz = z_buf[msy as usize * w + msx as usize];
                                if miz > 0.0 && mq.2 > 1.0 / miz as f64 {
                                    hi = mid;
                                    best = (msx, msy, mid);
                                } else {
                                    lo = mid;
                                }
                            }
                            hit = Some(best);
                            break;
                        }
                    }
                    prev_t = t;
                    t += step;
                    step *= 1.06;
                }
                let Some((hsx, hsy, hit_t)) = hit else {
                    continue;
                };
                let mip_lvl = (rough * 6.5).clamp(0.0, 3.0);
                let hit_rgb = sample_mip(&mips, mip_lvl, hsx, hsy);
                let fres = f0 + (1.0 - f0) * (1.0 - ndotv).powi(5);
                let rough_fade = (1.0 - rough / 0.55).max(0.0).powi(2);
                let edge_x = ((hsx.min(w as f64 - hsx)) / (w as f64 * 0.08)).clamp(0.0, 1.0);
                let edge_y = ((hsy.min(h as f64 - hsy)) / (h as f64 * 0.08)).clamp(0.0, 1.0);
                let dist_fade = (1.0 - hit_t / MAX_DIST).clamp(0.2, 1.0);
                let weight =
                    (fres * rough_fade * edge_x * edge_y * dist_fade * ssr_strength * 1.35) as f32;
                for k in 0..3 {
                    let reflected = hit_rgb[k] * weight;
                    row_capped |= reflected > SSR_MAX as f32;
                    px[k] += reflected.min(SSR_MAX as f32);
                }
            }
            if row_capped {
                hit_capped.store(true, Ordering::Relaxed);
            }
        });
        if hit_capped.into_inner() {
            capped("ssr", SSR_MAX, "reflection_capped");
        }
    }

    pub(super) fn add_volumetric_scatter(
        &mut self,
        view: View,
        film: &Film,
        w: usize,
        h: usize,
        ss: usize,
    ) {
        if !film.pbr
            || self.hdr.is_empty()
            || w == 0
            || h == 0
            || !self
                .local
                .iter()
                .any(|l| l.scatter() > 0. && l.intensity() > 0.)
        {
            return;
        }
        let focal = view.focal / ss as f64;
        let local: Vec<(usize, &crate::render_types::LocalLight)> = self
            .local
            .iter()
            .enumerate()
            .filter(|(_, l)| l.scatter() > 0. && l.intensity() > 0.)
            .collect();
        let local_shadows = &self.local_shadows;
        let z_buf = &self.z;
        const STEPS: usize = 12;
        const G: f64 = 0.55;
        const ONE_MINUS_G2: f64 = 1.0 - G * G;
        const INV_4PI: f64 = 1.0 / (4.0 * std::f64::consts::PI);

        crate::parallel::rows(&mut self.hdr, w, |y, row| {
            let sy = (h as f64 * 0.5 - y as f64 - 0.5) / focal;
            let row_z = &z_buf[y * w..(y + 1) * w];
            for (x, px) in row.iter_mut().enumerate() {
                let sx = (x as f64 + 0.5 - w as f64 * 0.5) / focal;
                let axis = view.right * sx + view.up * sy;
                let (origin, ray) = if view.ortho {
                    (view.eye + axis, -view.back)
                } else {
                    (view.eye, axis - view.back)
                };
                let ray_len = ray.len();
                let ray_dir = ray * (1.0 / ray_len);
                let iz = row_z[x];
                let d_surface = if iz > 0.0 {
                    (1.0 / iz as f64) * ray_len
                } else {
                    40.0
                };
                let ign = (52.9829189_f64
                    * (0.06711056 * x as f64 + 0.00583715 * y as f64).fract())
                .fract();

                for &(li, light) in &local {
                    let scatter = light.scatter();
                    let range = light.range();
                    let oc = origin - light.pos();
                    let b = oc.dot(ray_dir);
                    let c2 = oc.dot(oc) - range * range;
                    let disc = b * b - c2;
                    if disc <= 0.0 {
                        continue;
                    }
                    let root = disc.sqrt();
                    let s0 = (-b - root).max(0.05);
                    let s1 = (-b + root).min(d_surface);
                    if s1 <= s0 {
                        continue;
                    }
                    let ds = (s1 - s0) / STEPS as f64;
                    let shadow = local_shadows.get(li).and_then(|m| m.as_ref());
                    let mut sum = [0.0_f64; 3];
                    for step in 0..STEPS {
                        let s = s0 + (step as f64 + ign) * ds;
                        let sample_p = origin + ray_dir * s;
                        let Some((l, radiance)) = light.incident(sample_p) else {
                            continue;
                        };
                        if let Some(m) = shadow
                            && m.visibility_point(sample_p) <= 0.0
                        {
                            continue;
                        }
                        let cos_theta = ray_dir.dot(l);
                        let denom = (1.0 + G * G - 2.0 * G * cos_theta).max(1e-4);
                        let phase = ONE_MINUS_G2 * INV_4PI / (denom * denom.sqrt());
                        let d2 = (light.pos() - sample_p).dot(light.pos() - sample_p);
                        let core_smooth = d2 / (d2 + 0.04);
                        let weight = scatter * 1.15 * phase * core_smooth * ds;
                        let r_a = radiance.a();
                        for (s, &rad) in sum.iter_mut().zip(r_a.iter()) {
                            *s += rad * weight;
                        }
                    }
                    for k in 0..3 {
                        px[k] += sum[k] as f32;
                    }
                }
            }
        });
    }

    pub(super) fn add_god_rays(&mut self, view: View, film: &Film, w: usize, h: usize, ss: usize) {
        let Some(gr) = &film.god_rays else {
            return;
        };
        if gr.intensity > 0.0 && !film.pbr {
            skipped("god_rays", gr.intensity, false);
            return;
        }
        if gr.intensity <= 0.0 || self.hdr.is_empty() || w < 2 || h < 2 {
            return;
        }
        let (lx, ly, facing_gain) = if let Some([nx, ny]) = gr.light_pos {
            (nx * w as f64, ny * h as f64, 1.0_f64)
        } else {
            let k_cam = view.normal(view.key()).unit();
            let fwd = -k_cam.2;
            let denom = fwd.max(0.25);
            let focal = view.focal / ss.max(1) as f64;
            let sx = (w as f64 * 0.5 + (k_cam.0 / denom) * focal)
                .clamp(-(w as f64) * 1.5, w as f64 * 2.5);
            let sy = (h as f64 * 0.5 - (k_cam.1 / denom) * focal)
                .clamp(-(h as f64) * 1.5, h as f64 * 2.5);
            (sx, sy, 0.4 + 0.6 * fwd.clamp(0.0, 1.0))
        };

        let hw = (w / 2).max(1);
        let hh = (h / 2).max(1);
        let mut occ = vec![0.0_f32; hw * hh];
        let mut source_capped = false;
        for hy in 0..hh {
            let y0 = (hy * 2).min(h - 1);
            let y1 = (y0 + 1).min(h - 1);
            for hx in 0..hw {
                let x0 = (hx * 2).min(w - 1);
                let x1 = (x0 + 1).min(w - 1);
                let mut sum = 0.0_f64;
                for yy in [y0, y1] {
                    for xx in [x0, x1] {
                        let i = yy * w + xx;
                        let c = self.hdr[i];
                        let luma =
                            0.2126 * c[0] as f64 + 0.7152 * c[1] as f64 + 0.0722 * c[2] as f64;
                        let zv = self.z[i];
                        let contrib = if zv == 0.0 {
                            let sky_boost = 0.65 + 0.55 * (1.0 - yy as f64 / h.max(1) as f64);
                            (luma - gr.threshold * 0.35).max(0.18) * sky_boost
                        } else if zv < 0.0 {
                            (luma - gr.threshold).max(0.25)
                        } else if luma > gr.threshold * 1.5 {
                            luma - gr.threshold * 1.5
                        } else {
                            0.0
                        };
                        source_capped |= contrib > GOD_RAY_SOURCE_MAX;
                        sum += contrib.min(GOD_RAY_SOURCE_MAX);
                    }
                }
                occ[hy * hw + hx] = (sum * 0.25) as f32;
            }
        }
        if source_capped {
            capped("god_rays", GOD_RAY_SOURCE_MAX, "ray_source_capped");
        }

        let sample_occ = |fx: f64, fy: f64| -> f64 {
            let ux = (fx * 0.5).clamp(0.0, (hw - 1) as f64);
            let uy = (fy * 0.5).clamp(0.0, (hh - 1) as f64);
            let x0 = ux.floor() as usize;
            let y0 = uy.floor() as usize;
            let x1 = (x0 + 1).min(hw - 1);
            let y1 = (y0 + 1).min(hh - 1);
            let tx = ux - x0 as f64;
            let ty = uy - y0 as f64;
            let v00 = occ[y0 * hw + x0] as f64;
            let v10 = occ[y0 * hw + x1] as f64;
            let v01 = occ[y1 * hw + x0] as f64;
            let v11 = occ[y1 * hw + x1] as f64;
            (v00 * (1.0 - tx) + v10 * tx) * (1.0 - ty) + (v01 * (1.0 - tx) + v11 * tx) * ty
        };

        let samples = gr.samples;
        let density = gr.density;
        let decay = gr.decay;
        let weight_scale = (gr.intensity * facing_gain) / samples as f64;
        let ray_color = gr.color;

        crate::parallel::rows(&mut self.hdr, w, |y, row| {
            for (x, px) in row.iter_mut().enumerate() {
                let fx = x as f64 + 0.5;
                let fy = y as f64 + 0.5;
                let step_x = (fx - lx) * (density / samples as f64);
                let step_y = (fy - ly) * (density / samples as f64);
                let ign = (52.9829189_f64
                    * (0.06711056 * x as f64 + 0.00583715 * y as f64).fract())
                .fract();
                let mut sx = fx - step_x * ign;
                let mut sy = fy - step_y * ign;
                let mut ill_decay = 1.0_f64;
                let mut acc = 0.0_f64;
                for _ in 0..samples {
                    sx -= step_x;
                    sy -= step_y;
                    if sx < 0.0 || sy < 0.0 || sx >= w as f64 || sy >= h as f64 {
                        break;
                    }
                    acc += sample_occ(sx, sy) * ill_decay;
                    ill_decay *= decay;
                }
                let ray_v = (acc * weight_scale) as f32;
                if ray_v > 0.0 {
                    for k in 0..3 {
                        px[k] += ray_v * ray_color[k];
                    }
                }
            }
        });
    }
}

fn build_hdr_mips(src: &[[f32; 3]], w: usize, h: usize) -> Vec<(usize, usize, Vec<[f32; 3]>)> {
    let mut mips = Vec::with_capacity(4);
    mips.push((w, h, src.to_vec()));
    for _ in 0..3 {
        let (sw, sh, prev) = mips.last().unwrap();
        if *sw <= 1 && *sh <= 1 {
            break;
        }
        let dw = (*sw).div_ceil(2);
        let dh = (*sh).div_ceil(2);
        let mut down = vec![[0.0_f32; 3]; dw * dh];
        for y in 0..dh {
            for x in 0..dw {
                let mut sum = [0.0_f32; 3];
                let mut cnt = 0.0_f32;
                for sy in 2 * y..(2 * y + 2).min(*sh) {
                    for sx in 2 * x..(2 * x + 2).min(*sw) {
                        let c = prev[sy * *sw + sx];
                        for k in 0..3 {
                            sum[k] += c[k];
                        }
                        cnt += 1.0;
                    }
                }
                down[y * dw + x] = sum.map(|v| v / cnt.max(1.0));
            }
        }
        mips.push((dw, dh, down));
    }
    mips
}

fn sample_mip(mips: &[(usize, usize, Vec<[f32; 3]>)], level: f64, fx: f64, fy: f64) -> [f32; 3] {
    let (w0, h0, _) = mips[0];
    let u = ((fx + 0.5) / w0.max(1) as f64).clamp(0.0, 1.0);
    let v = ((fy + 0.5) / h0.max(1) as f64).clamp(0.0, 1.0);
    let sample_lvl = |idx: usize| -> [f32; 3] {
        let &(mw, mh, ref buf) = &mips[idx];
        let x = (u * mw as f64 - 0.5).clamp(0.0, (mw - 1) as f64);
        let y = (v * mh as f64 - 0.5).clamp(0.0, (mh - 1) as f64);
        let x0 = x.floor() as usize;
        let y0 = y.floor() as usize;
        let x1 = (x0 + 1).min(mw - 1);
        let y1 = (y0 + 1).min(mh - 1);
        let tx = (x - x0 as f64) as f32;
        let ty = (y - y0 as f64) as f32;
        let c00 = buf[y0 * mw + x0];
        let c10 = buf[y0 * mw + x1];
        let c01 = buf[y1 * mw + x0];
        let c11 = buf[y1 * mw + x1];
        std::array::from_fn(|k| {
            (c00[k] * (1.0 - tx) + c10[k] * tx) * (1.0 - ty)
                + (c01[k] * (1.0 - tx) + c11[k] * tx) * ty
        })
    };
    let max_idx = mips.len() - 1;
    let l0 = (level.floor() as usize).min(max_idx);
    let l1 = (l0 + 1).min(max_idx);
    if l0 == l1 {
        return sample_lvl(l0);
    }
    let frac = (level - l0 as f64).clamp(0.0, 1.0) as f32;
    let a = sample_lvl(l0);
    let b = sample_lvl(l1);
    std::array::from_fn(|k| a[k] * (1.0 - frac) + b[k] * frac)
}
