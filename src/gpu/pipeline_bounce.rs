//! Six area-weighted diffuse discs supplement screen-space GI with offscreen surfaces.
//! Mesh moments follow placed vertex fingerprints (including render-origin changes).
//! No frame history or screen readback. Material modulation and lights update every frame.
use super::{GpuFrameInput, GpuShotSetup, V};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Default)]
struct Moment {
    area: f64,
    center: V,
    rgb: [f64; 3],
}

fn moments(rows: &[[f32; 6]], indices: &[u32], colors: &[[f32; 4]]) -> [Moment; 6] {
    let mut bins = [Moment::default(); 6];
    let count = indices.len() / 3;
    // Midpoint quadrature bounds rebakes on deforming meshes.
    let samples = count.min(2048);
    for j in 0..samples {
        let k = 3 * ((2 * j + 1) * count / (2 * samples));
        let ids = [0, 1, 2].map(|i| indices[k + i] as usize);
        if ids.iter().any(|&i| i >= rows.len()) {
            continue;
        }
        let [a, b, c] = ids.map(|i| V(rows[i][0] as _, rows[i][1] as _, rows[i][2] as _));
        let mut normal = (b - a).cross(c - a);
        let area = normal.len() * 0.5 * count as f64 / samples as f64;
        if !area.is_finite() || area <= 0.0 {
            continue;
        }
        let r = rows[ids[0]];
        if normal.dot(V(r[3] as _, r[4] as _, r[5] as _)) < 0.0 {
            normal = -normal;
        }
        let n = normal.a();
        let axis = if n[0].abs() >= n[1].abs() && n[0].abs() >= n[2].abs() {
            0
        } else if n[1].abs() >= n[2].abs() {
            1
        } else {
            2
        };
        let m = &mut bins[axis * 2 + usize::from(n[axis] < 0.)];
        m.area += area;
        m.center = m.center + (a + b + c) * (area / 3.);
        for (i, sum) in m.rgb.iter_mut().enumerate() {
            *sum += area
                * if colors.len() == rows.len() {
                    ids.iter().map(|&id| colors[id][i] as f64).sum::<f64>() / 3.
                } else {
                    1.
                };
        }
    }
    bins
}

fn linear_mean(bytes: &[u8]) -> [f64; 3] {
    let mut sum = [0.; 3];
    let pixels = bytes.len() / 4;
    let samples = pixels.min(97);
    for j in 0..samples {
        let off = 4 * ((2 * j + 1) * pixels / (2 * samples));
        for i in 0..3 {
            let x = bytes[off + i] as f64 / 255.;
            sum[i] += (if x <= 0.04045 {
                x / 12.92
            } else {
                ((x + 0.055) / 1.055).powf(2.4)
            }) / samples as f64;
        }
    }
    sum
}

#[derive(Default)]
pub(super) struct Cache {
    shapes: Vec<Option<([u64; 2], [Moment; 6])>>,
    textures: BTreeMap<(usize, usize), [f64; 3]>,
    pub(super) discs: [[f32; 4]; 12],
    pub(super) count: i32,
}

impl Cache {
    pub(super) fn update(
        &mut self,
        setup: &GpuShotSetup,
        input: &GpuFrameInput,
        keys: &[[u64; 2]],
    ) {
        self.count = 0;
        let strength = setup.film.ssgi.unwrap_or_default().clamp(0., 1.);
        if !setup.film.pbr || setup.film.shading_toon || strength <= 0. || !setup.has_rgb {
            return;
        }
        self.shapes.resize(setup.meshes.len(), None);
        let mut bins = [Moment::default(); 6];
        for (mf, &key) in input.meshes.iter().zip(keys) {
            let mesh = &setup.meshes[mf.static_id];
            let Some(p) = mf.paint_override.or(mesh.paint) else {
                continue;
            };
            if p.finish
                .is_some_and(|f| f.npr.ramp.is_some() || f.npr.rim.is_some() || f.npr.sss.is_some())
                || mf.mat_mod.unlit.unwrap_or(p.unlit)
                || p.custom_shader_idx.is_some()
                || mf.blended_indices.is_some()
                || p.cut > 0.
                || mf.shell_state.is_some()
            {
                continue;
            }
            let diffuse = 1.
                - p.finish
                    .and_then(|f| f.metal)
                    .unwrap_or(p.metallic)
                    .clamp(0., 1.);
            if diffuse <= 0. {
                continue;
            }
            let mut tint = mf
                .mat_mod
                .color
                .map(|c| c.map(f64::from))
                .or_else(|| p.finish.and_then(|f| f.color))
                .unwrap_or([p.factor[0], p.factor[1], p.factor[2]]);
            if let Some(map) = p.maps[0] {
                let id = (mesh.actor_idx, map.image);
                let tex = self.textures.entry(id).or_insert_with(|| {
                    setup
                        .gltf_textures
                        .iter()
                        .find(|t| (t.0, t.1) == id)
                        .map_or([1.; 3], |t| linear_mean(&t.4))
                });
                for i in 0..3 {
                    tint[i] *= tex[i];
                }
            }
            let entry = &mut self.shapes[mf.static_id];
            if entry.as_ref().is_none_or(|s| s.0 != key) {
                *entry = Some((key, moments(&mf.pos_norms, &mesh.indices, &mesh.colors)));
            }
            for (m, total) in entry.as_ref().unwrap().1.iter().zip(&mut bins) {
                total.area += m.area;
                total.center = total.center + m.center;
                for (i, &t) in tint.iter().enumerate() {
                    total.rgb[i] += m.rgb[i] * t.clamp(0., 1.) * diffuse;
                }
            }
        }
        let l = &input.lights;
        for (axis, m) in bins.into_iter().enumerate() {
            if m.area <= 0. {
                continue;
            }
            let center = m.center * (1. / m.area);
            let sign = if axis % 2 == 0 { 1. } else { -1. };
            let key = (sign * l.dir[0][axis / 2]).max(0.) * l.intensity[0];
            let slot = 2 * self.count as usize;
            self.discs[slot] = [
                center.0 as _,
                center.1 as _,
                center.2 as _,
                (m.area / std::f64::consts::PI) as _,
            ];
            for i in 0..3 {
                let incident = (l.ambient[i] + l.color[0][i] * key).clamp(0., 2.);
                self.discs[slot + 1][i] = (m.rgb[i] / m.area) as f32 * incident * strength * 0.32;
            }
            self.discs[slot + 1][3] = sign * (axis / 2 + 1) as f32;
            self.count += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn offscreen_triangle_contributes_area_and_color_only_to_front_lobe() {
        let rows = [
            [30., 0., 0., 0., 1., 0.],
            [32., 0., 0., 0., 1., 0.],
            [30., 0., 2., 0., 1., 0.],
        ];
        let bins = moments(&rows, &[0, 1, 2, 0, 0, 0], &[[1., 0.25, 0., 1.]; 3]);
        assert_eq!(bins[2].area, 2.);
        assert_eq!(bins[2].rgb, [2., 0.5, 0.]);
        assert!((bins[2].center.0 / bins[2].area - (30. + 2. / 3.)).abs() < 1e-6);
        assert_eq!(bins.iter().map(|m| m.area).sum::<f64>(), 2.);
    }
    #[test]
    fn texture_albedo_is_averaged_in_linear_space() {
        let a = linear_mean(&[255, 0, 128, 255, 0, 0, 128, 255]);
        assert_eq!(a[0], 0.5);
        assert_eq!(a[1], 0.);
        assert!((a[2] - 0.21586).abs() < 1e-5);
    }
}
