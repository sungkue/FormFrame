use crate::{
    R, fail,
    image::Image,
    json::*,
    math::V,
    model::{Model, World},
    motion_diff::{MotionAnalysis, WorldBasis, analyze_clip, collect_markers, round2},
    tracks::rate,
};
use std::{path::Path, time::Instant};

#[derive(Clone, Copy)]
struct Rect {
    x0: usize,
    y0: usize,
    w: usize,
    h: usize,
}

impl Rect {
    fn cx(self) -> f64 {
        self.x0 as f64 + self.w as f64 * 0.5
    }
    fn cy(self) -> f64 {
        self.y0 as f64 + self.h as f64 * 0.5
    }
}

enum Proj {
    Ortho {
        center: V,
        right: V,
        up: V,
        scale_px: f64,
        rect: Rect,
    },
    Persp {
        eye: V,
        fwd: V,
        right: V,
        up: V,
        focal: f64,
        rect: Rect,
    },
}

impl Proj {
    fn project(&self, p: V) -> Option<(f64, f64)> {
        match *self {
            Proj::Ortho {
                center,
                right,
                up,
                scale_px,
                rect,
            } => {
                let d = p - center;
                let sx = rect.cx() + d.dot(right) * scale_px;
                let sy = rect.cy() - d.dot(up) * scale_px;
                Some((sx, sy))
            }
            Proj::Persp {
                eye,
                fwd,
                right,
                up,
                focal,
                rect,
            } => {
                let d = p - eye;
                let z = d.dot(fwd);
                if z <= 1e-4 {
                    return None;
                }
                let x = d.dot(right) / z;
                let y = d.dot(up) / z;
                Some((rect.cx() + x * focal, rect.cy() - y * focal))
            }
        }
    }

    fn rect(&self) -> Rect {
        match *self {
            Proj::Ortho { rect, .. } | Proj::Persp { rect, .. } => rect,
        }
    }
}

#[inline]
fn blend_px(img: &mut Image, r: Rect, x: i32, y: i32, c: [u8; 3], a: f64) {
    if x < r.x0 as i32 || y < r.y0 as i32 || x >= (r.x0 + r.w) as i32 || y >= (r.y0 + r.h) as i32 {
        return;
    }
    let idx = 3 * (img.w * y as usize + x as usize);
    let ia = 1.0 - a;
    img.rgb[idx] = (img.rgb[idx] as f64 * ia + c[0] as f64 * a)
        .round()
        .clamp(0.0, 255.0) as u8;
    img.rgb[idx + 1] = (img.rgb[idx + 1] as f64 * ia + c[1] as f64 * a)
        .round()
        .clamp(0.0, 255.0) as u8;
    img.rgb[idx + 2] = (img.rgb[idx + 2] as f64 * ia + c[2] as f64 * a)
        .round()
        .clamp(0.0, 255.0) as u8;
}

fn fill_rect(img: &mut Image, x0: usize, y0: usize, w: usize, h: usize, c: [u8; 3]) {
    let x1 = (x0 + w).min(img.w);
    let y1 = (y0 + h).min(img.h);
    for y in y0..y1 {
        for x in x0..x1 {
            let idx = 3 * (img.w * y + x);
            img.rgb[idx..idx + 3].copy_from_slice(&c);
        }
    }
}

fn draw_line(
    img: &mut Image,
    r: Rect,
    a: (f64, f64),
    b: (f64, f64),
    width: f64,
    c: [u8; 3],
    alpha: f64,
) {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let dist = dx.hypot(dy);
    if dist < 1e-4 {
        draw_disc(img, r, a, width * 0.5, c, alpha);
        return;
    }
    if width <= 1.2 && alpha >= 0.99 {
        let mut xa = a.0;
        let mut ya = a.1;
        let mut xb = b.0;
        let mut yb = b.1;
        let xlo = r.x0 as f64;
        let xhi = (r.x0 + r.w - 1) as f64;
        let ylo = r.y0 as f64;
        let yhi = (r.y0 + r.h - 1) as f64;
        if (xa < xlo && xb < xlo)
            || (xa > xhi && xb > xhi)
            || (ya < ylo && yb < ylo)
            || (ya > yhi && yb > yhi)
        {
            return;
        }
        xa = xa.clamp(xlo - 2.0, xhi + 2.0);
        xb = xb.clamp(xlo - 2.0, xhi + 2.0);
        ya = ya.clamp(ylo - 2.0, yhi + 2.0);
        yb = yb.clamp(ylo - 2.0, yhi + 2.0);
        let steps = (xb - xa).abs().max((yb - ya).abs()).ceil() as usize;
        for s in 0..=steps {
            let t = s as f64 / steps.max(1) as f64;
            let px = (xa + t * (xb - xa)).round() as i32;
            let py = (ya + t * (yb - ya)).round() as i32;
            if px >= r.x0 as i32
                && py >= r.y0 as i32
                && px < (r.x0 + r.w) as i32
                && py < (r.y0 + r.h) as i32
            {
                let idx = 3 * (img.w * py as usize + px as usize);
                img.rgb[idx..idx + 3].copy_from_slice(&c);
            }
        }
        return;
    }

    let rad = (width * 0.5).max(0.6);
    let rad_sq = rad * rad;
    let x_min = ((a.0.min(b.0) - rad).floor() as i32).max(r.x0 as i32);
    let x_max = ((a.0.max(b.0) + rad).ceil() as i32).min((r.x0 + r.w - 1) as i32);
    let y_min = ((a.1.min(b.1) - rad).floor() as i32).max(r.y0 as i32);
    let y_max = ((a.1.max(b.1) + rad).ceil() as i32).min((r.y0 + r.h - 1) as i32);
    if x_min > x_max || y_min > y_max {
        return;
    }
    let len_sq = dx * dx + dy * dy;
    let inv_len_sq = 1.0 / len_sq.max(1e-9);
    for py in y_min..=y_max {
        let fy = py as f64 - a.1;
        for px in x_min..=x_max {
            let fx = px as f64 - a.0;
            let t = ((fx * dx + fy * dy) * inv_len_sq).clamp(0.0, 1.0);
            let qx = fx - t * dx;
            let qy = fy - t * dy;
            if qx * qx + qy * qy <= rad_sq {
                blend_px(img, r, px, py, c, alpha);
            }
        }
    }
}

fn draw_disc(img: &mut Image, r: Rect, c_pt: (f64, f64), rad: f64, c: [u8; 3], alpha: f64) {
    let ri = rad.ceil() as i32;
    let rad_sq = rad * rad;
    let cx = c_pt.0.round() as i32;
    let cy = c_pt.1.round() as i32;
    let x0 = (cx - ri).max(r.x0 as i32);
    let x1 = (cx + ri).min((r.x0 + r.w - 1) as i32);
    let y0 = (cy - ri).max(r.y0 as i32);
    let y1 = (cy + ri).min((r.y0 + r.h - 1) as i32);
    for py in y0..=y1 {
        let dy = py as f64 - c_pt.1;
        for px in x0..=x1 {
            let dx = px as f64 - c_pt.0;
            if dx * dx + dy * dy <= rad_sq {
                blend_px(img, r, px, py, c, alpha);
            }
        }
    }
}

fn draw_ring(img: &mut Image, r: Rect, c_pt: (f64, f64), rad: f64, c: [u8; 3], alpha: f64) {
    let inner = (rad - 1.5).max(0.0);
    let outer_sq = rad * rad;
    let inner_sq = inner * inner;
    let ri = rad.ceil() as i32;
    let cx = c_pt.0.round() as i32;
    let cy = c_pt.1.round() as i32;
    let x0 = (cx - ri).max(r.x0 as i32);
    let x1 = (cx + ri).min((r.x0 + r.w - 1) as i32);
    let y0 = (cy - ri).max(r.y0 as i32);
    let y1 = (cy + ri).min((r.y0 + r.h - 1) as i32);
    for py in y0..=y1 {
        let dy = py as f64 - c_pt.1;
        for px in x0..=x1 {
            let dx = px as f64 - c_pt.0;
            let d2 = dx * dx + dy * dy;
            if d2 <= outer_sq && d2 >= inner_sq {
                blend_px(img, r, px, py, c, alpha);
            }
        }
    }
}

#[inline]
fn speed_color(u: f64) -> [u8; 3] {
    let lerp =
        |a: u8, b: u8, t: f64| -> u8 { (a as f64 + (b as f64 - a as f64) * t).round() as u8 };
    let t = u.clamp(0.0, 1.0);
    if t < 0.5 {
        let s = t * 2.0;
        [lerp(45, 250, s), lerp(140, 220, s), lerp(255, 55, s)]
    } else {
        let s = (t - 0.5) * 2.0;
        [lerp(250, 255, s), lerp(220, 55, s), lerp(55, 55, s)]
    }
}

fn draw_skeleton_pose(
    img: &mut Image,
    proj: &Proj,
    m: &Model,
    w: &World,
    color: [u8; 3],
    alpha: f64,
    limb_width: f64,
) {
    let r = proj.rect();
    for c in 0..m.rest.len() {
        if let Some(p) = m.parent[c]
            && p < w.len()
            && c < w.len()
            && let (Some(a), Some(b)) = (proj.project(w[p].1), proj.project(w[c].1))
        {
            draw_line(img, r, a, b, limb_width, color, alpha);
        }
    }
    for (i, nm) in m.names.iter().enumerate() {
        if i >= w.len() {
            continue;
        }
        if let Some(pt) = proj.project(w[i].1) {
            if nm.to_ascii_lowercase().contains("head") {
                draw_ring(img, r, pt, limb_width * 2.4, color, alpha);
            } else {
                draw_disc(img, r, pt, limb_width * 0.75, color, alpha);
            }
        }
    }
}

fn draw_grid(
    img: &mut Image,
    proj: &Proj,
    basis: WorldBasis,
    center: V,
    floor_y: f64,
    radius: f64,
) {
    let r = proj.rect();
    let base_c = V(center.0, floor_y, center.2);
    let step = (radius * 0.4).max(0.25);
    let steps = 4i32;
    let span = step * steps as f64;
    for k in -steps..=steps {
        let off = k as f64 * step;
        let col = if k == 0 { [72, 86, 106] } else { [38, 44, 54] };
        let a = base_c + basis.forward * (-span) + basis.right * off;
        let b = base_c + basis.forward * span + basis.right * off;
        if let (Some(pa), Some(pb)) = (proj.project(a), proj.project(b)) {
            draw_line(img, r, pa, pb, 1.0, col, 1.0);
        }
        let c = base_c + basis.right * (-span) + basis.forward * off;
        let d = base_c + basis.right * span + basis.forward * off;
        if let (Some(pc), Some(pd)) = (proj.project(c), proj.project(d)) {
            draw_line(img, r, pc, pd, 1.0, col, 1.0);
        }
    }
}

fn draw_axis_triad(img: &mut Image, proj: &Proj, basis: WorldBasis) {
    let r = proj.rect();
    let ox = r.x0 as f64 + 26.0;
    let oy = (r.y0 + r.h) as f64 - 24.0;
    let vec_dir = |v: V| -> (f64, f64) {
        match *proj {
            Proj::Ortho { right, up, .. } | Proj::Persp { right, up, .. } => {
                (v.dot(right), -v.dot(up))
            }
        }
    };
    let len = 14.0;
    for (dir_v, col, lbl) in [
        (basis.forward, [255, 95, 85], "F"),
        (basis.right, [90, 225, 115], "R"),
        (basis.up, [95, 165, 255], "U"),
    ] {
        let (dx, dy) = vec_dir(dir_v);
        let mag = dx.hypot(dy);
        if mag > 0.08 {
            let ex = ox + dx * len;
            let ey = oy + dy * len;
            draw_line(img, r, (ox, oy), (ex, ey), 1.6, col, 1.0);
            crate::text::sized(
                img,
                (ex + 2.0).clamp(r.x0 as f64, (r.x0 + r.w - 10) as f64) as usize,
                (ey - 5.0).clamp(r.y0 as f64, (r.y0 + r.h - 12) as f64) as usize,
                lbl,
                10,
            );
        }
    }
}

pub fn execute(m: &Model, j: &J) -> R<J> {
    let t0 = Instant::now();
    let dst = Path::new(j["output"].s()?);
    let size = j["size"].opt_u(800)?;
    if !(400..=1024).contains(&size) || !size.is_multiple_of(2) {
        return fail("motion-sheet: size must be an even integer in 400..=1024");
    }
    let clip_name = if j["clip"] != J::Null {
        j["clip"].s()?.to_string()
    } else if !m.doc["animations"].list()?.is_empty() {
        "#0".to_string()
    } else {
        "@rest".to_string()
    };
    let fps = rate(&j["fps"], m.clip(&clip_name)?.source_fps().unwrap_or(30.0))?;

    let analysis: MotionAnalysis = analyze_clip(None, None, m, &clip_name, fps, j)?;
    if analysis.after_worlds.is_empty() {
        return fail("motion-sheet: empty clip");
    }

    let start_f = j["start_frame"].opt_u(0)?;
    let max_f = analysis.frame_count.saturating_sub(1);
    let end_f = j["end_frame"].opt_u(max_f)?.min(max_f);
    if start_f > end_f {
        return fail("motion-sheet: start_frame must be <= end_frame");
    }

    let slice_indices: Vec<usize> = analysis
        .sampled_frames
        .iter()
        .enumerate()
        .filter(|&(_, &orig)| orig >= start_f && orig <= end_f)
        .map(|(si, _)| si)
        .collect();
    if slice_indices.is_empty() {
        return fail("motion-sheet: no frames in selected range");
    }

    // Determine tracked bones
    let tracked: Vec<(String, usize, V)> = if j["bones"] != J::Null {
        let mut list = Vec::new();
        for b in j["bones"].items()? {
            let name = b.s()?;
            let id = m.id(name)?;
            list.push((
                if m.names[id].is_empty() {
                    name.to_string()
                } else {
                    m.names[id].clone()
                },
                id,
                V::default(),
            ));
        }
        list
    } else {
        let rw = m.world(&m.rest);
        collect_markers(m, &rw, j)
            .into_iter()
            .filter(|mk| mk.is_end_effector)
            .take(6)
            .map(|mk| (mk.label, mk.node, mk.offset))
            .collect()
    };

    // Determine onion frames (frame numbers + index into slice_indices)
    let hero_slice_pos = {
        let mut best_pos = slice_indices.len() / 2;
        let mut best_v = -1.0;
        for k in 1..slice_indices.len() {
            let s0 = slice_indices[k - 1];
            let s1 = slice_indices[k];
            let mut sum = 0.0;
            for (_, b, off) in &tracked {
                sum += (analysis.after_worlds[s1][*b].pt(*off)
                    - analysis.after_worlds[s0][*b].pt(*off))
                .len();
            }
            if sum > best_v {
                best_v = sum;
                best_pos = k;
            }
        }
        best_pos
    };

    let onion_slice_indices: Vec<usize> = if j["onion_frames"] != J::Null {
        let mut out = Vec::new();
        for item in j["onion_frames"].items()? {
            let target_f = item.u()?;
            if let Some(&closest_si) = slice_indices
                .iter()
                .min_by_key(|&&si| analysis.sampled_frames[si].abs_diff(target_f))
                && !out.contains(&closest_si)
            {
                out.push(closest_si);
            }
        }
        out
    } else {
        let m_len = slice_indices.len();
        let picks = [0, m_len / 4, hero_slice_pos, (3 * m_len) / 4, m_len - 1];
        let mut out = Vec::new();
        for idx in picks {
            let si = slice_indices[idx.min(m_len - 1)];
            if !out.contains(&si) {
                out.push(si);
            }
        }
        out
    };
    let hero_si = slice_indices[hero_slice_pos];
    let hero_f = analysis.sampled_frames[hero_si];

    let tick_step = j["tick_step"].opt_u(if slice_indices.len() <= 45 { 1 } else { 2 })?;
    if tick_step == 0 || tick_step > 30 {
        return fail("motion-sheet: tick_step must be in 1..=30");
    }

    // Bounding volume across selected slice
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for &si in &slice_indices {
        let w = &analysis.after_worlds[si];
        for i in 0..m.rest.len() {
            for (k, v) in w[i].1.a().into_iter().enumerate() {
                lo[k] = lo[k].min(v);
                hi[k] = hi[k].max(v);
            }
        }
        for (k, v) in analysis.com_positions[si].a().into_iter().enumerate() {
            lo[k] = lo[k].min(v);
            hi[k] = hi[k].max(v);
        }
    }
    lo[1] = lo[1].min(analysis.floor_y);
    if !lo[0].is_finite() {
        return fail("motion-sheet: model has no drawable nodes");
    }
    let center = V(
        0.5 * (lo[0] + hi[0]),
        0.5 * (lo[1] + hi[1]),
        0.5 * (lo[2] + hi[2]),
    );
    let span_xyz = V(hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]);
    let radius = (span_xyz.len() * 0.5).max(0.45) * 1.18;

    let half = size / 2;
    let rects = [
        (
            "FRONT",
            Rect {
                x0: 0,
                y0: 0,
                w: half,
                h: half,
            },
        ),
        (
            "RIGHT",
            Rect {
                x0: half,
                y0: 0,
                w: half,
                h: half,
            },
        ),
        (
            "TOP",
            Rect {
                x0: 0,
                y0: half,
                w: half,
                h: half,
            },
        ),
        (
            "ISO",
            Rect {
                x0: half,
                y0: half,
                w: half,
                h: half,
            },
        ),
    ];

    let b = analysis.basis;
    let ortho_scale = (half as f64 * 0.42) / radius;
    let iso_fwd = (b.forward * (-0.70) + b.right * (-0.58) + b.up * (-0.42)).unit();
    let iso_eye = center - iso_fwd * (radius * 2.85);
    let iso_right = iso_fwd.cross(b.up).unit();
    let iso_up = iso_right.cross(iso_fwd).unit();
    let iso_focal = (half as f64 * 0.5) / (20.0_f64.to_radians()).tan();

    let projs = [
        Proj::Ortho {
            center,
            right: -b.right,
            up: b.up,
            scale_px: ortho_scale,
            rect: rects[0].1,
        },
        Proj::Ortho {
            center,
            right: b.forward,
            up: b.up,
            scale_px: ortho_scale,
            rect: rects[1].1,
        },
        Proj::Ortho {
            center,
            right: -b.right,
            up: b.forward,
            scale_px: ortho_scale,
            rect: rects[2].1,
        },
        Proj::Persp {
            eye: iso_eye,
            fwd: iso_fwd,
            right: iso_right,
            up: iso_up,
            focal: iso_focal,
            rect: rects[3].1,
        },
    ];

    // Dark slate background for crisp contrast
    let mut img = Image {
        w: size,
        h: size,
        rgb: [22, 26, 33].repeat(size * size),
    };

    // Precompute tracked bone speeds and v_max
    let dt_scale = fps
        / ((analysis.sampled_frames.get(1).copied().unwrap_or(1) - analysis.sampled_frames[0])
            .max(1) as f64);
    let mut track_pts = Vec::with_capacity(tracked.len());
    let mut v_max = 0.25_f64;
    for (_, b_id, off) in &tracked {
        let pts: Vec<V> = slice_indices
            .iter()
            .map(|&si| analysis.after_worlds[si][*b_id].pt(*off))
            .collect();
        let mut speeds = Vec::with_capacity(pts.len());
        for i in 0..pts.len() {
            let sp = if i == 0 {
                0.0
            } else {
                (pts[i] - pts[i - 1]).len() * dt_scale
            };
            v_max = v_max.max(sp);
            speeds.push(sp);
        }
        track_pts.push((pts, speeds));
    }

    for (vi, proj) in projs.iter().enumerate() {
        let (title, rect) = rects[vi];
        draw_grid(&mut img, proj, b, center, analysis.floor_y, radius);

        // Ground support polygon on hero frame
        let poly = &analysis.support_polys[hero_si];
        if poly.len() >= 2 {
            for i in 0..poly.len() {
                let p0 = V(poly[i].0, analysis.floor_y, poly[i].1);
                let p1 = V(
                    poly[(i + 1) % poly.len()].0,
                    analysis.floor_y,
                    poly[(i + 1) % poly.len()].1,
                );
                if let (Some(a), Some(bp)) = (proj.project(p0), proj.project(p1)) {
                    draw_line(&mut img, rect, a, bp, 1.5, [65, 195, 165], 0.65);
                }
            }
        }

        // CoM plumb line & floor marker on hero frame
        let com = analysis.com_positions[hero_si];
        let com_floor = V(com.0, analysis.floor_y, com.2);
        if let (Some(pc), Some(pf)) = (proj.project(com), proj.project(com_floor)) {
            draw_line(&mut img, rect, pc, pf, 1.3, [85, 225, 225], 0.75);
            draw_disc(&mut img, rect, pc, 3.5, [255, 220, 75], 0.95);
            draw_ring(&mut img, rect, pf, 5.0, [85, 225, 225], 0.9);
        }

        // Onion-skinning ghosts (past cold blue -> future warm orange -> hero crisp ivory)
        for &osi in &onion_slice_indices {
            if osi == hero_si {
                continue;
            }
            let col = if osi < hero_si {
                [70, 170, 255]
            } else {
                [255, 165, 65]
            };
            draw_skeleton_pose(
                &mut img,
                proj,
                m,
                &analysis.after_worlds[osi],
                col,
                0.38,
                2.2,
            );
        }
        draw_skeleton_pose(
            &mut img,
            proj,
            m,
            &analysis.after_worlds[hero_si],
            [245, 248, 255],
            0.96,
            3.2,
        );

        // Velocity-colored motion trails + tick dots
        for (pts, speeds) in &track_pts {
            for k in 1..pts.len() {
                if let (Some(a), Some(bp)) = (proj.project(pts[k - 1]), proj.project(pts[k])) {
                    let c = speed_color(speeds[k] / v_max);
                    draw_line(&mut img, rect, a, bp, 2.0, c, 0.92);
                }
            }
            for (k, pt) in pts.iter().enumerate() {
                if k % tick_step == 0
                    && let Some(sp_xy) = proj.project(*pt)
                {
                    let c = speed_color(speeds[k] / v_max);
                    draw_disc(&mut img, rect, sp_xy, 2.6, c, 0.95);
                    draw_disc(&mut img, rect, sp_xy, 1.1, [255, 255, 255], 0.95);
                }
            }
        }

        // Red warning markers
        for wm in &analysis.markers {
            if wm.frame >= start_f
                && wm.frame <= end_f
                && let Some(p_xy) = proj.project(wm.pos)
            {
                draw_ring(&mut img, rect, p_xy, 7.0, [255, 45, 45], 0.98);
                draw_line(
                    &mut img,
                    rect,
                    (p_xy.0 - 5.0, p_xy.1),
                    (p_xy.0 + 5.0, p_xy.1),
                    1.4,
                    [255, 65, 65],
                    0.98,
                );
                draw_line(
                    &mut img,
                    rect,
                    (p_xy.0, p_xy.1 - 5.0),
                    (p_xy.0, p_xy.1 + 5.0),
                    1.4,
                    [255, 65, 65],
                    0.98,
                );
            }
        }

        // Top-left header label + bottom-left mini axis indicator
        fill_rect(&mut img, rect.x0 + 6, rect.y0 + 6, 152, 20, [14, 17, 23]);
        crate::text::sized(
            &mut img,
            rect.x0 + 10,
            rect.y0 + 9,
            &format!("{title} F{start_f}-{end_f}"),
            13,
        );
        draw_axis_triad(&mut img, proj, b);
    }

    // Clean 2px quadrant dividers
    fill_rect(&mut img, half - 1, 0, 2, size, [70, 78, 92]);
    fill_rect(&mut img, 0, half - 1, size, 2, [70, 78, 92]);

    img.save(dst)?;

    let render_ms = round2(t0.elapsed().as_secs_f64() * 1000.0);
    let onion_list = arr(onion_slice_indices
        .iter()
        .map(|&si| num(analysis.sampled_frames[si])));
    let mut res = obj([
        ("output", st(&dst.to_string_lossy())),
        ("width", num(size)),
        ("height", num(size)),
        (
            "views",
            arr([st("FRONT"), st("RIGHT"), st("TOP"), st("ISO")]),
        ),
        ("frames", num(slice_indices.len())),
        ("hero_frame", num(hero_f)),
        (
            "tracked_bones",
            arr(tracked.iter().map(|(nm, _, _)| st(nm))),
        ),
        ("onion_frames", onion_list),
        ("render_ms", J::Num(render_ms)),
    ]);
    if !analysis.warnings.is_empty() {
        res["warnings"] = arr(analysis.warnings);
    }
    Ok(res)
}
