use crate::{R, fail, image::Image, json::*, math::*, model::*, video::Video};
use std::path::Path;

pub fn calibration(p: &J, h: f64, v: &Video) -> R<Projection> {
    let mut m = crate::stages::projection(p, h)?;
    for k in 0..4 {
        m[0][k] = m[0][k] * v.scale.0 + (v.pad.0 as f64 + v.panel_offset * v.scale.0) * m[2][k];
        m[1][k] = m[1][k] * v.scale.1 + v.pad.1 as f64 * m[2][k];
    }
    Ok(m)
}

pub fn foreground(
    img: &Image,
    pad: (usize, usize),
    scaled: (usize, usize),
    j: &J,
    binary: bool,
) -> R<Vec<u8>> {
    let (x0, y0) = pad;
    let (x1, y1) = (x0 + scaled.0, y0 + scaled.1);
    let rgb = |x, y| &img.rgb[3 * (y * img.w + x)..][..3];
    let bg = if binary {
        [0.; 3]
    } else if j["bg_color"] != J::Null {
        j["bg_color"].numbers()?
    } else {
        let mut hist = [[0usize; 256]; 3];
        let mut count = 0;
        let mut add = |x, y| {
            for (channel, &c) in rgb(x, y).iter().enumerate() {
                hist[channel][c as usize] += 1;
            }
            count += 1;
        };
        for x in x0..x1 {
            add(x, y0);
            add(x, y1 - 1);
        }
        for y in y0..y1 {
            add(x0, y);
            add(x1 - 1, y);
        }
        hist.map(|bins| {
            let mut n = 0;
            bins.iter()
                .position(|v| {
                    n += v;
                    n > count / 2
                })
                .unwrap() as f64
        })
    };
    let plane = !binary && j["bg_mode"].s().ok() == Some("bilinear");
    // Sample both strips meeting at each corner. Medians reject isolated border noise.
    let corners: [[f64; 3]; 4] = std::array::from_fn(|k| {
        if !plane {
            return bg;
        }
        let ox = |i| if k & 1 == 0 { x0 + i } else { x1 - 1 - i };
        let oy = |i| if k & 2 == 0 { y0 + i } else { y1 - 1 - i };
        std::array::from_fn(|c| {
            let mut samples: Vec<_> = (0..(scaled.0 / 24).max(1))
                .map(|i| rgb(ox(i), oy(0))[c])
                .chain((0..(scaled.1 / 24).max(1)).map(|i| rgb(ox(0), oy(i))[c]))
                .collect();
            samples.sort_unstable();
            samples[samples.len() / 2] as f64
        })
    });
    let suppress = j["shadow_suppress"] == J::Bool(true);
    let chroma = j["shadow_chroma"].opt_f(0.065)?;
    let threshold = j["bg_threshold"].opt_f(24.)?.powi(2);
    let mut mask = vec![0; img.w * img.h];
    for y in y0..y1 {
        for x in x0..x1 {
            let p = rgb(x, y);
            mask[y * img.w + x] = u8::from(if binary {
                p[0] >= 128
            } else {
                let bg = if plane {
                    let u = (x - x0) as f64 / (scaled.0 - 1).max(1) as f64;
                    let v = (y - y0) as f64 / (scaled.1 - 1).max(1) as f64;
                    std::array::from_fn(|i| {
                        (1. - v) * ((1. - u) * corners[0][i] + u * corners[1][i])
                            + v * ((1. - u) * corners[2][i] + u * corners[3][i])
                    })
                } else {
                    bg
                };
                let shadow = suppress && {
                    let p = [p[0] as f64, p[1] as f64, p[2] as f64];
                    let luma = |a: [f64; 3]| 0.2126 * a[0] + 0.7152 * a[1] + 0.0722 * a[2];
                    let (bl, pl) = (luma(bg), luma(p));
                    let (bs, ps) = (1. + bg.iter().sum::<f64>(), 1. + p.iter().sum::<f64>());
                    pl >= 0.38 * bl
                        && pl <= 0.96 * bl
                        && (0..3)
                            .map(|i| (p[i] / ps - bg[i] / bs).powi(2))
                            .sum::<f64>()
                            < chroma * chroma
                };
                !shadow && (0..3).map(|i| (p[i] as f64 - bg[i]).powi(2)).sum::<f64>() > threshold
            });
        }
    }
    // Separable 3x3 opening followed by closing, clipped to the actual image area.
    let mut tmp = mask.clone();
    for dilate in [false, true, true, false] {
        let combine = |a: u8, b: u8| if dilate { a | b } else { a & b };
        for y in y0..y1 {
            for x in x0..x1 {
                let i = y * img.w + x;
                tmp[i] = combine(
                    mask[i],
                    combine(
                        mask[i - usize::from(x > x0)],
                        mask[i + usize::from(x + 1 < x1)],
                    ),
                );
            }
        }
        for y in y0..y1 {
            for x in x0..x1 {
                let i = y * img.w + x;
                mask[i] = combine(
                    tmp[i],
                    combine(
                        tmp[i - img.w * usize::from(y > y0)],
                        tmp[i + img.w * usize::from(y + 1 < y1)],
                    ),
                );
            }
        }
    }
    Ok(mask)
}

pub(crate) fn dist_map_wh(mask: &[u8], w: usize, h: usize) -> Vec<u16> {
    let cap = (w + h) as u16;
    let mut d: Vec<_> = mask.iter().map(|&p| if p == 0 { cap } else { 0 }).collect();
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            if x > 0 {
                d[i] = d[i].min(d[i - 1].saturating_add(1));
            }
            if y > 0 {
                d[i] = d[i].min(d[i - w].saturating_add(1));
            }
        }
    }
    for y in (0..h).rev() {
        for x in (0..w).rev() {
            let i = y * w + x;
            if x + 1 < w {
                d[i] = d[i].min(d[i + 1].saturating_add(1));
            }
            if y + 1 < h {
                d[i] = d[i].min(d[i + w].saturating_add(1));
            }
        }
    }
    d
}

pub(super) fn dist_map(mask: &[u8], s: usize) -> Vec<u16> {
    dist_map_wh(mask, s, s)
}

pub(crate) fn packed(mask: &[u8]) -> Vec<u64> {
    mask.chunks(64)
        .map(|chunk| {
            chunk
                .iter()
                .enumerate()
                .fold(0, |a, (i, &p)| a | ((p as u64) << i))
        })
        .collect()
}
pub(crate) fn iou(a: &[u64], b: &[u64]) -> f64 {
    let (mut intersection, mut union) = (0, 0);
    for (&x, &y) in a.iter().zip(b) {
        intersection += (x & y).count_ones();
        union += (x | y).count_ones();
    }
    if union == 0 {
        1.
    } else {
        intersection as f64 / union as f64
    }
}
pub(crate) fn pyramid(j: &J) -> R<Vec<usize>> {
    if j["pyramid"] != J::Null {
        let v = j["pyramid"]
            .items()?
            .iter()
            .map(J::u)
            .collect::<R<Vec<_>>>()?;
        // the upper bound is the u16 pixel distance map (dist_map_wh); memory is checked per op
        if v.is_empty()
            || v.iter().any(|s| !(32..=32767).contains(s))
            || v.windows(2).any(|p| p[0] >= p[1])
        {
            return fail(&format!(
                "pyramid {v:?}: expected strictly increasing sides within 32..=32767 px"
            ));
        }
        return Ok(v);
    }
    if j["op"].s().ok() == Some("calibrate-camera") {
        return Ok(vec![96, 256]);
    }
    let s = j["work_size"].opt_u(96)?;
    Ok(if s > 320 {
        vec![96, 256, s]
    } else if s > 160 {
        vec![96, s]
    } else {
        vec![s]
    })
}
pub(super) fn moments(bits: &[u64], s: usize) -> Option<([f64; 2], [f64; 2])> {
    let (mut n, mut x, mut y) = (0usize, 0usize, 0usize);
    let (mut lo, mut hi) = ([s; 2], [0; 2]);
    for (k, &word) in bits.iter().enumerate() {
        let mut w = word;
        while w != 0 {
            let i = k * 64 + w.trailing_zeros() as usize;
            let pixel = [i % s, i / s];
            x += pixel[0];
            y += pixel[1];
            n += 1;
            for a in 0..2 {
                lo[a] = lo[a].min(pixel[a]);
                hi[a] = hi[a].max(pixel[a])
            }
            w &= w - 1;
        }
    }
    (n > 0).then(|| {
        (
            [x as f64 / n as f64, y as f64 / n as f64],
            std::array::from_fn(|a| (hi[a] + 1 - lo[a]) as f64),
        )
    })
}
pub(super) fn shift(a: &[u64], b: &[u64], s: usize, scale: (f64, f64)) -> [f64; 2] {
    let center = |v| moments(v, s).map_or([(s as f64 - 1.) * 0.5; 2], |v| v.0);
    let (a, b) = (center(a), center(b));
    [(a[0] - b[0]) / scale.0, (a[1] - b[1]) / scale.1]
}
pub(super) struct Target {
    pub(super) mask: Vec<u8>,
    pub(super) dist: Vec<u16>,
}
impl Target {
    pub(super) fn new(bits: &[u64], s: usize) -> Self {
        let mask = (0..s * s)
            .map(|i| ((bits[i / 64] >> (i % 64)) & 1) as u8)
            .collect::<Vec<_>>();
        Self {
            dist: dist_map(&mask, s),
            mask,
        }
    }
    pub(super) fn score(&self, render: &[u8], s: usize) -> f64 {
        let d = dist_map(render, s);
        self.region_score(render, &d, s, [0, 0, s, s])
    }
    pub(super) fn region_score(
        &self,
        render: &[u8],
        d: &[u16],
        s: usize,
        [x0, y0, x1, y1]: [usize; 4],
    ) -> f64 {
        let (mut a, mut b, mut common, mut ab, mut ba) = (0usize, 0usize, 0usize, 0usize, 0usize);
        for y in y0..y1 {
            for i in y * s + x0..y * s + x1 {
                if render[i] != 0 {
                    a += 1;
                    ab += self.dist[i] as usize;
                }
                if self.mask[i] != 0 {
                    b += 1;
                    ba += d[i] as usize;
                }
                common += (self.mask[i] & render[i]) as usize;
            }
        }
        if a + b == 0 {
            return 1.;
        }
        let chamfer = (ab as f64 / a.max(1) as f64 + ba as f64 / b.max(1) as f64) / (2. * s as f64);
        0.65 * common as f64 / (a + b - common) as f64 + 0.35 / (1. + 6. * chamfer)
    }
}

pub(super) fn spans(
    [a, b, c]: [(f64, f64, f64); 3],
    [x0, y0, x1, y1]: [usize; 4],
    mut fill: impl FnMut(usize, usize, usize),
) {
    let ymin = ((a.1.min(b.1).min(c.1) - 0.5).ceil() as usize).clamp(y0, y1);
    let ymax = ((a.1.max(b.1).max(c.1) - 0.5).ceil() as usize).clamp(y0, y1);
    for y in ymin..ymax {
        let cy = y as f64 + 0.5;
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for (u, v) in [(a, b), (b, c), (c, a)] {
            if (u.1 > cy) != (v.1 > cy) {
                let x = u.0 + (cy - u.1) * (v.0 - u.0) / (v.1 - u.1);
                lo = lo.min(x);
                hi = hi.max(x);
            }
        }
        let l = ((lo - 0.5).ceil() as usize).clamp(x0, x1);
        let r = ((hi - 0.5).ceil() as usize).clamp(x0, x1);
        if l < r {
            fill(y, l, r);
        }
    }
}

// Rasterize scanline spans at pixel centers. Depth and winding do not affect occupancy.
pub(crate) fn raster(
    meshes: &[Mesh],
    verts: &[Vec<V>],
    p: &Projection,
    s: usize,
    viewport: [usize; 4],
) -> Vec<u8> {
    let mut out = vec![0; s * s];
    for (mesh, points) in meshes.iter().zip(verts) {
        let projected: Vec<_> = points
            .iter()
            .map(|&v| crate::math::projected(p, v))
            .collect();
        for f in &mesh.triangles {
            let [Some(a), Some(b), Some(c)] = f.map(|i| projected[i]) else {
                continue;
            };
            spans([a, b, c], viewport, |y, l, r| {
                out[y * s + l..y * s + r].fill(1)
            });
        }
    }
    out
}

pub(super) struct Panel {
    pub(super) name: String,
    pub(super) p: Projection,
    pub(super) scale: (f64, f64),
    pub(super) frames: Vec<Vec<u64>>,
    pub(super) viewport: [usize; 4],
}
pub struct Reference {
    pub(super) panels: Vec<Panel>,
    pub(super) map: Vec<usize>,
    pub(super) size: usize,
    pub(super) sources: Vec<usize>,
}
impl Reference {
    pub fn read(j: &J, n: usize, fps: f64, align: bool) -> R<Self> {
        let cams = crate::input_doc(j, "cameras")?;
        let qa = j["op"].s().ok() == Some("score");
        let s = j[if qa { "silhouette_size" } else { "work_size" }].opt_u(96)?;
        let selected = &j[if qa { "silhouette_panels" } else { "panels" }];
        let video = Path::new(j["video"].s()?);
        let (width, height) = Video::dimensions(video)?;
        if height != cams["H"].u()? {
            return fail("video height differs from camera calibration");
        }
        let names = if *selected == J::Null {
            cams["panels"]
                .items()?
                .iter()
                .filter(|c| {
                    c["x0"].opt_u(0).is_ok_and(|x| {
                        c["w"]
                            .u()
                            .is_ok_and(|w| x.checked_add(w).is_some_and(|end| end <= width))
                    })
                })
                .map(|c| c["name"].s())
                .collect::<R<Vec<_>>>()?
        } else {
            selected.items()?.iter().map(J::s).collect::<R<_>>()?
        };
        if names.is_empty() {
            return fail("no silhouette panels");
        }
        let mut spec = j.clone();
        let binary = j["mask_video"] != J::Null;
        if binary {
            let mask = Path::new(j["mask_video"].s()?);
            if Video::dimensions(mask)? != (width, height) {
                return fail("mask video must match source dimensions");
            }
            let pts = crate::reference::timestamps(video)?;
            let mask_pts = crate::reference::timestamps(mask)?;
            if pts.len() != mask_pts.len()
                || pts
                    .iter()
                    .zip(&mask_pts)
                    .any(|(a, b)| ((a - pts[0]) - (b - mask_pts[0])).abs() > 0.002)
            {
                return fail("mask video must match source frame timestamps");
            }
            spec["video"] = j["mask_video"].clone();
        }
        let mut panels = vec![];
        let mut map = vec![];
        let mut source_indices = vec![];
        for name in &names {
            let panel = crate::stages::panel(&cams, name)?;
            let mut v = Video::open_panel(
                &spec,
                s,
                fps,
                Some([panel["x0"].opt_u(0)?, panel["w"].u()?]),
            )?;
            let p = calibration(panel, cams["H"].f()?, &v)?;
            if (j["retime"] != J::Null || j["source_frames"] != J::Null) && v.frames.len() != n {
                return fail("source mapping must cover each clip frame");
            }
            let sources: Vec<_> = if align {
                (0..v.count).collect()
            } else {
                (0..n)
                    .map(|i| v.frames[i.min(v.frames.len() - 1)])
                    .collect()
            };
            crate::dynamics::check_track_size(
                "silhouette reference masks (frames x panels)",
                sources.len() as f64 * names.len() as f64,
                24 + 8 * (s * s).div_ceil(64),
                "reduce work_size, select panels or shorten the frame range",
            )?;
            let mut frames = vec![];
            for &f in &sources {
                crate::tick()?;
                let (pad, scaled) = (v.pad, v.scaled);
                frames.push(packed(&foreground(v.at(f)?, pad, scaled, &spec, binary)?));
            }
            panels.push(Panel {
                name: name.to_string(),
                viewport: [v.pad.0, v.pad.1, v.pad.0 + v.scaled.0, v.pad.1 + v.scaled.1],
                p,
                scale: v.scale,
                frames,
            });
            if panels.len() == 1 {
                source_indices = sources;
                map = (0..n)
                    .map(|i| {
                        if align {
                            v.frames[i.min(v.frames.len() - 1)]
                        } else {
                            i
                        }
                    })
                    .collect();
            }
        }
        Ok(Self {
            panels,
            map,
            size: s,
            sources: source_indices,
        })
    }
    pub(super) fn masks(&self, meshes: &[Mesh], w: &World) -> Vec<Vec<u8>> {
        let verts: Vec<_> = meshes.iter().map(|m| m.skin(w)).collect();
        self.panels
            .iter()
            .map(|p| raster(meshes, &verts, &p.p, self.size, p.viewport))
            .collect()
    }
    pub fn source_frame(&self, f: usize) -> usize {
        self.sources[self.map[f]]
    }
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.panels.iter().map(|p| p.name.as_str())
    }
    pub(super) fn mask_bytes(&self) -> usize {
        self.panels
            .iter()
            .map(|p| {
                p.frames.capacity() * size_of::<Vec<u64>>()
                    + p.frames
                        .iter()
                        .map(|frame| frame.capacity() * size_of::<u64>())
                        .sum::<usize>()
            })
            .sum()
    }
    pub(super) fn align(&mut self, m: &Model, c: &Clip, keys: &[usize], fps: f64) -> R<()> {
        let count = self.panels[0].frames.len();
        let workspace = self
            .mask_bytes()
            .saturating_add(m.footprint())
            .saturating_add(self.panels.len().saturating_mul(self.size * self.size * 2));
        check_alignment(
            keys.len(),
            count,
            crate::system::mem_budget_bytes().saturating_sub(workspace),
        )?;
        let mut back = Vec::with_capacity(keys.len());
        let mut prev = vec![0.; count];
        for &f in keys {
            crate::system::check_canceled()?;
            let masks: Vec<_> = self
                .masks(&m.meshes, &c.world(m, f as f64 / fps))
                .iter()
                .map(|m| packed(m))
                .collect();
            let mut row = vec![0; count];
            let mut next = vec![0.; count];
            let mut best = 0;
            for t in 0..count {
                if t % 64 == 0 {
                    crate::system::check_canceled()?;
                }
                if prev[t] > prev[best] {
                    best = t;
                }
                row[t] = best as u32;
                let score = masks
                    .iter()
                    .zip(&self.panels)
                    .map(|(a, p)| iou(a, &p.frames[t]))
                    .sum::<f64>();
                next[t] = prev[best] + score - 1e-9 * t.abs_diff(self.map[f]) as f64;
            }
            prev = next;
            back.push(row);
        }
        let mut t = (0..count)
            .max_by(|&a, &b| prev[a].total_cmp(&prev[b]))
            .unwrap();
        let mut matched = vec![0; keys.len()];
        for k in (0..keys.len()).rev() {
            matched[k] = t;
            t = back[k][t] as usize;
        }
        for f in 0..self.map.len() {
            let (a, b, u) = bracket(keys, f);
            self.map[f] =
                (matched[a] as f64 + (matched[b] - matched[a]) as f64 * u).round() as usize;
        }
        Ok(())
    }
}
fn check_alignment(keys: usize, count: usize, budget: usize) -> R<()> {
    let row = count
        .saturating_mul(size_of::<u32>())
        .saturating_add(size_of::<Vec<u32>>() + size_of::<usize>());
    let bytes = keys
        .saturating_mul(row)
        .saturating_add(count.saturating_mul(2 * size_of::<f64>()));
    if count == 0 || count > u32::MAX as usize || bytes > budget {
        return fail(
            "silhouette alignment exceeds frame index or working-memory budget; shorten the clip or raise --mem-mb",
        );
    }
    Ok(())
}

pub(super) fn bracket(keys: &[usize], f: usize) -> (usize, usize, f64) {
    let b = keys.partition_point(|&k| k < f).min(keys.len() - 1);
    let a = if keys[b] <= f { b } else { b.saturating_sub(1) };
    (
        a,
        b,
        if a == b {
            0.
        } else {
            (f - keys[a]) as f64 / (keys[b] - keys[a]) as f64
        },
    )
}
pub(super) fn mean(xs: &[f64]) -> f64 {
    xs.iter().sum::<f64>() / xs.len() as f64
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::silhouette::raster::Partition;
    #[test]
    fn alignment_uses_available_memory_instead_of_frame_product() {
        assert!(check_alignment(3000, 3000, 40 << 20).is_ok());
        assert!(check_alignment(3000, 3000, 32 << 20).is_err());
        assert!(check_alignment(usize::MAX, 10, 40 << 20).is_err());
    }
    #[test]
    fn shadow_suppress_removes_floor_shadow_keeps_dark_object() {
        let mut img = Image::new(64, 64);
        for y in 0..64 {
            for x in 0..64 {
                let bg = 100. + (x + y) as f64;
                let val = if (10..20).contains(&x) && (10..20).contains(&y) {
                    bg * 0.65
                } else if (30..40).contains(&x) && (10..20).contains(&y) {
                    bg * 0.25
                } else {
                    bg
                };
                img.put(x, y, [val as u8; 3])
            }
        }
        let mut spec = obj([
            ("bg_mode", st("bilinear")),
            ("shadow_suppress", J::Bool(true)),
        ]);
        let mask = foreground(&img, (0, 0), (64, 64), &spec, false).unwrap();
        assert_eq!(mask.iter().map(|x| *x as usize).sum::<usize>(), 100);
        assert_eq!(mask[15 * 64 + 35], 1);
        spec["shadow_suppress"] = J::Bool(false);
        assert_eq!(
            foreground(&img, (0, 0), (64, 64), &spec, false).unwrap()[15 * 64 + 15],
            1
        );
    }
    #[test]
    fn incremental_raster_matches_full_raster() {
        let mut mesh = Mesh {
            node: 0,
            binds: (0..3).map(|i| (i, Tr::default().mat())).collect(),
            weights: vec![],
            verts: vec![],
            triangles: vec![],
            uv: vec![],
            normals: vec![],
            colors: vec![],
            shell_mask: vec![],
            targets: vec![],
            defaults: vec![],
            material: None,
            double_sided: false,
        };
        let mut ids = vec![];
        for i in 0..4096 {
            let x = (i % 64) as f64;
            let y = (i / 64) as f64;
            for dynamic in [i % 4 == 0, false] {
                let n = mesh.verts.len();
                mesh.verts
                    .extend([V(x, y, 0.), V(x + 1.9, y, 0.), V(x, y + 1.9, 0.)]);
                mesh.weights.extend(vec![
                    vec![(
                        if dynamic && i % 8 == 0 {
                            2
                        } else {
                            usize::from(dynamic)
                        },
                        1.
                    )];
                    3
                ]);
                mesh.triangles.push([n, n + 1, n + 2]);
                ids.extend([if dynamic { 4 } else { 2 }; 3]);
            }
        }
        // A mixed-weight triangle moves when either joint changes.
        mesh.weights[0] = vec![(0, 0.4), (1, 0.6)];
        let meshes = [mesh];
        let labels = [ids];
        let panel = Panel {
            name: "front".into(),
            p: [[1., 0., 0., 1.], [0., 1., 0., 1.], [0., 0., 0., 1.]],
            viewport: [0, 0, 68, 68],
            scale: (1., 1.),
            frames: vec![],
        };
        let r = Reference {
            size: 68,
            panels: vec![
                Panel {
                    name: "perspective".into(),
                    p: [[1., 0., 0., 1.], [0., 1., 0., 1.], [0., 0., 0.1, 1.]],
                    frames: vec![],
                    viewport: panel.viewport,
                    scale: panel.scale,
                },
                panel,
            ],
            sources: vec![],
            map: vec![],
        };
        let world = |x: f64, z: f64| World {
            nodes: vec![
                Tr::default().mat(),
                Tr {
                    t: V(x, 0., z),
                    ..Default::default()
                }
                .mat(),
                Tr {
                    t: V(x, 0., z),
                    ..Default::default()
                }
                .mat(),
            ],
            ..Default::default()
        };
        let partition = Partition::new(&[None, Some(0), Some(1)], &[0, 1, 2], 1, &meshes, &labels);
        let cache = partition.cache(&meshes, &labels, &world(0., 0.), &r);
        let full = |w: &World, k: usize| {
            super::super::parts::raster_parts(
                &meshes,
                &[meshes[0].skin(w)],
                &labels,
                &r.panels[k],
                68,
            )
        };
        let inc = |w: &World, k: usize| cache.render(k, &cache.skin(&meshes, w), &r.panels[k], 68);
        for w in [world(0., 0.), world(-0.7, -1.), world(1.3, 1.)] {
            for k in 0..2 {
                assert_eq!(full(&w, k), inc(&w, k));
            }
        }
        let bench = |render: &dyn Fn(&World) -> Vec<u8>| {
            let now = std::time::Instant::now();
            for i in 0..40 {
                std::hint::black_box(render(&world(i as f64 / 16., 0.)));
            }
            now.elapsed().as_secs_f64()
        };
        let a = bench(&|w| full(w, 1));
        let b = bench(&|w| inc(w, 1));
        println!(
            "Incremental skin + raster (40 candidates, 12.5% moving triangles, cached static surface): {:.2}x, full {:.3} ms, incremental {:.3} ms",
            a / b,
            a * 25.,
            b * 25.
        );
    }
}
