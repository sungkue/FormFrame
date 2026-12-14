use super::types::{Aabb, RawMesh};
use crate::{R, V, image::Image};
use std::path::Path;

pub struct PreviewMesh<'a> {
    pub name: &'a str,
    pub mesh: &'a RawMesh,
    /// Display sRGB color in 0.0..=1.0
    pub srgb: [f64; 3],
    pub metallic: f64,
    pub roughness: f64,
}

#[derive(Clone, Copy)]
struct Vertex {
    p: V,
    n: V,
    z: f64,
}

struct Camera {
    pos: V,
    right: V,
    up: V,
    forward: V,
    near: f64,
}

impl Camera {
    fn new(bounds: Aabb, yaw: f64, pitch: f64) -> Self {
        let (sy, cy) = yaw.to_radians().sin_cos();
        let (sp, cp) = pitch.to_radians().sin_cos();
        let direction = V(sy * cp, sp, cy * cp);
        let forward = -direction;
        let right = V::Y.cross(direction).unit();
        let up = direction.cross(right).unit();
        let center = bounds.center();
        let tan = 16f64.to_radians().tan() * 0.9;
        let mut distance = 1e-6f64;
        for x in [bounds.min.0, bounds.max.0] {
            for y in [bounds.min.1, bounds.max.1] {
                for z in [bounds.min.2, bounds.max.2] {
                    let d = V(x, y, z) - center;
                    distance = distance
                        .max(d.dot(direction) + d.dot(right).abs().max(d.dot(up).abs()) / tan);
                }
            }
        }
        Self {
            pos: center + direction * distance,
            right,
            up,
            forward,
            near: (distance * 0.001).max(1e-8),
        }
    }

    #[inline]
    fn vertex(&self, p: V, n: V) -> Vertex {
        Vertex {
            p,
            n,
            z: (p - self.pos).dot(self.forward),
        }
    }

    #[inline]
    fn project(&self, v: Vertex, size: usize) -> (f64, f64) {
        let d = v.p - self.pos;
        let scale = size as f64 * 0.5 / (16f64.to_radians().tan() * v.z);
        (
            size as f64 * 0.5 + d.dot(self.right) * scale,
            size as f64 * 0.5 - d.dot(self.up) * scale,
        )
    }
}

fn clip_near(vertices: [Vertex; 3], near: f64) -> ([Vertex; 4], usize) {
    let mut out = [vertices[0]; 4];
    let mut len = 0usize;
    for i in 0..3 {
        let a = vertices[i];
        let b = vertices[(i + 1) % 3];
        if a.z >= near && len < 4 {
            out[len] = a;
            len += 1;
        }
        if (a.z >= near) != (b.z >= near) && len < 4 {
            let t = (near - a.z) / (b.z - a.z);
            out[len] = Vertex {
                p: a.p.lerp(b.p, t),
                n: a.n.lerp(b.n, t),
                z: near,
            };
            len += 1;
        }
    }
    (out, len)
}

#[inline]
fn edge(a: (f64, f64), b: (f64, f64), p: (f64, f64)) -> f64 {
    (p.0 - a.0) * (b.1 - a.1) - (p.1 - a.1) * (b.0 - a.0)
}

#[inline]
fn srgb_to_linear(x: f64) -> f64 {
    let x = if x.is_finite() { x.clamp(0., 1.) } else { 0. };
    if x <= 0.04045 {
        x / 12.92
    } else {
        ((x + 0.055) / 1.055).powf(2.4)
    }
}

#[inline]
fn linear_to_srgb(x: f64) -> u8 {
    let x = x.max(0.) / (1. + x.max(0.) * 0.35);
    let x = if x <= 0.0031308 {
        x * 12.92
    } else {
        1.055 * x.powf(1. / 2.4) - 0.055
    };
    (x.clamp(0., 1.) * 255. + 0.5) as u8
}

struct Lights {
    key: V,
    fill: V,
    rim: V,
}

struct Material {
    diffuse: [f64; 3],
    reflectance: [f64; 3],
    shininess: f64,
}

fn draw_triangle(
    rgb: &mut [[u8; 3]],
    depth: &mut [f32],
    size: usize,
    camera: &Camera,
    lights: &Lights,
    tri: [Vertex; 3],
    material: &Material,
) {
    let p = tri.map(|v| camera.project(v, size));
    let area = edge(p[0], p[1], p[2]);
    if !area.is_finite() || area.abs() < 1e-10 {
        return;
    }
    let sf = size as f64 - 1.0;
    let lo_x = p[0].0.min(p[1].0).min(p[2].0);
    let hi_x = p[0].0.max(p[1].0).max(p[2].0);
    let lo_y = p[0].1.min(p[1].1).min(p[2].1);
    let hi_y = p[0].1.max(p[1].1).max(p[2].1);
    if hi_x < 0.0 || lo_x > sf + 1.0 || hi_y < 0.0 || lo_y > sf + 1.0 {
        return;
    }
    let min_x = lo_x.floor().clamp(0., sf) as usize;
    let max_x = hi_x.ceil().clamp(0., sf) as usize;
    let min_y = lo_y.floor().clamp(0., sf) as usize;
    let max_y = hi_y.ceil().clamp(0., sf) as usize;
    let inv_area = 1.0 / area;
    let warm = [1., 0.98, 0.94];
    let cool = [0.82, 0.90, 1.];
    let shininess = material.shininess;

    for y in min_y..=max_y {
        let py = y as f64 + 0.5;
        let row = y * size;
        for x in min_x..=max_x {
            let point = (x as f64 + 0.5, py);
            let w0 = edge(p[1], p[2], point) * inv_area;
            let w1 = edge(p[2], p[0], point) * inv_area;
            let w2 = edge(p[0], p[1], point) * inv_area;
            if w0 < 0. || w1 < 0. || w2 < 0. {
                continue;
            }
            let inv_z = w0 / tri[0].z + w1 / tri[1].z + w2 / tri[2].z;
            if inv_z <= 0. {
                continue;
            }
            let z = 1. / inv_z;
            let idx = row + x;
            if z >= depth[idx] as f64 {
                continue;
            }
            let b0 = w0 / tri[0].z * z;
            let b1 = w1 / tri[1].z * z;
            let b2 = w2 / tri[2].z * z;
            let world = tri[0].p * b0 + tri[1].p * b1 + tri[2].p * b2;
            let view = (camera.pos - world).unit();
            let mut n = (tri[0].n * b0 + tri[1].n * b1 + tri[2].n * b2).unit();
            if n.dot(view) < 0. {
                n = -n;
            }
            let nv = n.dot(view).clamp(0., 1.);
            let diffuse_key = n.dot(lights.key).max(0.) * 1.15;
            let diffuse_fill = n.dot(lights.fill).max(0.) * 0.45;
            let rim_light = n.dot(lights.rim).max(0.) * 0.55 * (1. - nv).powi(3);
            let ambient = 0.15 + 0.14 * (n.1 * 0.5 + 0.5);
            let spec = n.dot((lights.key + view).unit()).max(0.).powf(shininess) * diffuse_key
                + n.dot((lights.fill + view).unit()).max(0.).powf(shininess) * diffuse_fill;
            rgb[idx] = std::array::from_fn(|c| {
                let diffuse = material.diffuse[c]
                    * (ambient + diffuse_key * warm[c] + diffuse_fill * cool[c] + rim_light);
                linear_to_srgb(diffuse + spec * material.reflectance[c])
            });
            depth[idx] = z as f32;
        }
    }
}

fn render_view(items: &[PreviewMesh<'_>], bounds: Aabb, yaw: f64, pitch: f64, q: usize) -> Image {
    let _ = items.first().map(|m| m.name);
    let camera = Camera::new(bounds, yaw, pitch);
    let lights = Lights {
        key: V(0.52, 0.68, 0.51).unit(),
        fill: V(-0.60, 0.45, 0.66).unit(),
        rim: V(-0.35, 0.55, -0.75).unit(),
    };
    let size = q * 2;
    let mut rgb = vec![[0u8; 3]; size * size];
    let mut depth = vec![f32::INFINITY; size * size];
    for y in 0..size {
        let t = y as f64 / (size - 1) as f64;
        let c =
            std::array::from_fn(|i| ([32., 36., 44.][i] * (1. - t) + [52., 58., 68.][i] * t) as u8);
        rgb[y * size..(y + 1) * size].fill(c);
    }
    for item in items {
        let base = item.srgb.map(srgb_to_linear);
        let metal = if item.metallic.is_finite() {
            item.metallic.clamp(0., 1.)
        } else {
            0.
        };
        let rough = if item.roughness.is_finite() {
            item.roughness.clamp(0., 1.)
        } else {
            0.5
        };
        let material = Material {
            diffuse: base.map(|c| c * (1. - metal * 0.65)),
            reflectance: base.map(|c| 0.04 * (1. - metal) + c * metal),
            shininess: 2f64.powf(10. * (1. - rough)),
        };
        for indices in &item.mesh.tris {
            let [a, b, c] = indices.map(|i| i as usize);
            let (Some(&pa), Some(&pb), Some(&pc)) = (
                item.mesh.pos.get(a),
                item.mesh.pos.get(b),
                item.mesh.pos.get(c),
            ) else {
                continue;
            };
            if ![pa, pb, pc]
                .iter()
                .all(|p| p.0.is_finite() && p.1.is_finite() && p.2.is_finite())
            {
                continue;
            }
            let raw_face = (pb - pa).cross(pc - pa);
            if raw_face.dot(raw_face) < 1e-24 {
                continue;
            }
            let face = raw_face.unit();
            let normal = |i: usize| {
                item.mesh
                    .nrm
                    .get(i)
                    .copied()
                    .filter(|n| {
                        n.0.is_finite() && n.1.is_finite() && n.2.is_finite() && n.dot(*n) > 1e-24
                    })
                    .unwrap_or(face)
            };
            let (poly, plen) = clip_near(
                [
                    camera.vertex(pa, normal(a)),
                    camera.vertex(pb, normal(b)),
                    camera.vertex(pc, normal(c)),
                ],
                camera.near,
            );
            for i in 1..plen.saturating_sub(1) {
                draw_triangle(
                    &mut rgb,
                    &mut depth,
                    size,
                    &camera,
                    &lights,
                    [poly[0], poly[i], poly[i + 1]],
                    &material,
                );
            }
        }
    }
    let mut image = Image::new(q, q);
    let mut small_depth = vec![f32::INFINITY; q * q];
    for y in 0..q {
        for x in 0..q {
            let ids = [
                (2 * y) * size + 2 * x,
                (2 * y) * size + 2 * x + 1,
                (2 * y + 1) * size + 2 * x,
                (2 * y + 1) * size + 2 * x + 1,
            ];
            let i = y * q + x;
            small_depth[i] = ids.iter().map(|&j| depth[j]).fold(f32::INFINITY, f32::min);
            for c in 0..3 {
                image.rgb[i * 3 + c] =
                    ((ids.iter().map(|&j| rgb[j][c] as u32).sum::<u32>() + 2) / 4) as u8;
            }
        }
    }
    let threshold = (bounds.size().len() * 0.025).max(1e-8) as f32;
    for y in 0..q {
        for x in 0..q {
            let i = y * q + x;
            let z = small_depth[i];
            if !z.is_finite() {
                continue;
            }
            let neighbors = [
                x.checked_sub(1).map(|v| y * q + v),
                (x + 1 < q).then_some(i + 1),
                y.checked_sub(1).map(|v| v * q + x),
                (y + 1 < q).then_some(i + q),
            ];
            if neighbors
                .into_iter()
                .flatten()
                .any(|j| small_depth[j] - z > threshold)
            {
                for c in 0..3 {
                    image.rgb[i * 3 + c] = (image.rgb[i * 3 + c] as f32 * 0.76) as u8;
                }
            }
        }
    }
    image
}

/// Renders a 2x2 quad-view (`FRONT`, `3/4 ISO`, `SIDE`, `DETAIL`) shaded preview PNG
/// directly from in-memory `RawMesh` buffers to a new file.
pub fn render_quad_preview(
    items: &[PreviewMesh<'_>],
    out_path: &Path,
    canvas_size: usize,
) -> R<()> {
    render_quad_preview_opts(items, out_path, canvas_size, false)
}

pub(super) fn render_quad_preview_opts(
    items: &[PreviewMesh<'_>],
    out_path: &Path,
    canvas_size: usize,
    overwrite: bool,
) -> R<()> {
    let size = canvas_size.max(384) & !1;
    // Four supersampled RGB/depth views plus canvas, reduced views and PNG encoding.
    let pixels = size.saturating_mul(size);
    if pixels > crate::system::mem_budget_bytes() / 40 {
        return crate::fail_hint(
            "preview exceeds working-memory budget",
            "reduce preview_size or raise --mem-mb",
        );
    }
    let q = size / 2;
    let mut canvas = Image::new(size, size);
    let bounds = Aabb::from_points(
        items
            .iter()
            .flat_map(|item| item.mesh.pos.iter().copied())
            .filter(|p| p.0.is_finite() && p.1.is_finite() && p.2.is_finite()),
    );
    if let Some(bounds) = bounds {
        let extent = bounds.size();
        let center = bounds.center();
        let thin_weapon =
            extent.0.min(extent.2) < 0.14 * extent.1 && extent.1 > 2.2 * extent.0.max(extent.2);
        let (detail, yaw, pitch, detail_label) = if thin_weapon {
            // Long thin blade/staff: zoom on crossguard / ricasso / fuller junction.
            let h = extent.1 * 0.28;
            let y = if bounds.min.1 < -0.05 && bounds.max.1 > 0.2 {
                0.04 * extent.1
            } else {
                bounds.min.1 + extent.1 * 0.28
            };
            let half = h * 0.5;
            (
                Aabb {
                    min: V(center.0 - half, y - half, center.2 - half),
                    max: V(center.0 + half, y + half, center.2 + half),
                },
                24.,
                10.,
                "CLOSEUP HILT",
            )
        } else if extent.1 > 1.15 * extent.0.max(extent.2) {
            // Character / tall figure (standing or A-pose): zoom on head, face, helmet & collar.
            let h = extent.1 * 0.33;
            let y = bounds.max.1 - extent.1 * 0.155;
            let half = h * 0.5;
            (
                Aabb {
                    min: V(center.0 - half, y - half, center.2 - half),
                    max: V(center.0 + half, y + half, center.2 + half),
                },
                16.,
                5.,
                "CLOSEUP HEAD",
            )
        } else {
            let half = extent * 0.35;
            (
                Aabb {
                    min: center - half,
                    max: center + half,
                },
                -38.,
                22.,
                "BACK ISO",
            )
        };
        let views = [
            (0, 0, bounds, 0., 4., "FRONT"),
            (q, 0, bounds, 34., 14., "ISO 3D"),
            (0, q, bounds, 88., 5., "SIDE"),
            (q, q, detail, yaw, pitch, detail_label),
        ];
        let rendered: Vec<Image> = crate::parallel::collect(4, pixels * 8, |idx| {
            let (_, _, b, yw, pt, _) = views[idx];
            Ok(render_view(items, b, yw, pt, q))
        })?;
        for (idx, img) in rendered.into_iter().enumerate() {
            let (vx, vy, _, _, _, _) = views[idx];
            canvas.paste(vx, vy, &img);
        }
        canvas.line((q as f64, 0.), (q as f64, (size - 1) as f64), [22, 25, 31]);
        canvas.line((0., q as f64), ((size - 1) as f64, q as f64), [22, 25, 31]);
        for (vx, vy, _, _, _, label) in views {
            canvas.label(vx + 10, vy + 10, label);
        }
    } else {
        for y in 0..size {
            let t = (y % q) as f64 / (q - 1) as f64;
            let c = std::array::from_fn(|i| {
                ([32., 36., 44.][i] * (1. - t) + [52., 58., 68.][i] * t) as u8
            });
            for x in 0..size {
                canvas.put(x as i32, y as i32, c);
            }
        }
    }

    save_preview(&canvas, out_path, overwrite)
}

pub(super) fn save_preview(canvas: &Image, out_path: &Path, overwrite: bool) -> R<()> {
    if let Some(parent) = out_path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    if !overwrite {
        return canvas.staged(out_path, None)?.finish();
    }
    let fname = out_path
        .file_name()
        .ok_or("preview path has no filename")?
        .to_string_lossy();
    let stage_target =
        out_path.with_file_name(format!(".{fname}.{}.stage.png", std::process::id()));
    let mut out = canvas.staged(&stage_target, None)?;
    out.path = out_path.to_path_buf();
    out.finish_replace()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camera_fits_bounds_and_clips_near_plane() {
        let bounds = Aabb {
            min: V(-1., -2., -0.5),
            max: V(1., 2., 0.5),
        };
        let camera = Camera::new(bounds, 34., 14.);
        for x in [bounds.min.0, bounds.max.0] {
            for y in [bounds.min.1, bounds.max.1] {
                for z in [bounds.min.2, bounds.max.2] {
                    let v = camera.vertex(V(x, y, z), V::Y);
                    let p = camera.project(v, 768);
                    assert!(
                        v.z > camera.near
                            && (38.3..=729.7).contains(&p.0)
                            && (38.3..=729.7).contains(&p.1)
                    );
                }
            }
        }
        let vertex = |z| Vertex {
            p: V(0., 0., z),
            n: V::Y,
            z,
        };
        let (clipped, len) = clip_near([vertex(0.5), vertex(2.), vertex(2.)], 1.);
        assert_eq!(len, 4);
        assert!(clipped[..len].iter().all(|v| v.z >= 1.));
    }
}
