use crate::{
    Output, R, fail,
    film::Film,
    image::Image,
    json::*,
    material::{Materials, Surface},
    math::*,
    model::Model,
    render_types::{Environment, Lights, LocalLights, Style},
    shadow::{LocalShadow, Shadow},
};
mod camera;
mod frame_probe;
mod screen_fx;
pub use camera::tracks_only;
pub(crate) use camera::{SubjectFrame, View, evaluate_camera, track_vec};
use camera::{camera, light_track};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum SeqMode {
    Hide,
    Clamp,
    Loop,
}
struct MeshSequenceData {
    frames: Vec<(Arc<Model>, Option<Materials>)>,
    fps: f64,
    offset_frame: i64,
    mode: SeqMode,
}
impl MeshSequenceData {
    fn resolve_index(&self, eval_frame: f64, shot_fps: f64) -> Option<usize> {
        let len = self.frames.len();
        if len == 0 {
            return None;
        }
        let seq_f = ((eval_frame - self.offset_frame as f64) * (self.fps / shot_fps.max(1e-6)))
            .round() as isize;
        match self.mode {
            SeqMode::Hide => (seq_f >= 0 && (seq_f as usize) < len).then_some(seq_f as usize),
            SeqMode::Clamp => Some(seq_f.clamp(0, (len - 1) as isize) as usize),
            SeqMode::Loop => Some(seq_f.rem_euclid(len as isize) as usize),
        }
    }
}
pub(crate) fn expand_mesh_sequence(seq: &J) -> R<Vec<PathBuf>> {
    let pat = seq["pattern"].s()?;
    let start = seq["start"].u()?;
    let end = seq["end"].u()?;
    if end < start {
        return fail("mesh_sequence end must be >= start");
    }
    if end - start > 2048 {
        return fail("mesh_sequence cannot exceed 2049 frames");
    }
    let fmt_token = if let Some(pos) = pat.find("{:") {
        let rest = &pat[pos + 2..];
        let end_rel = rest
            .find("d}")
            .ok_or("mesh_sequence format specifier must end with d}")?;
        let spec = &rest[..end_rel];
        let zero_pad = spec.starts_with('0');
        let digits = if zero_pad { &spec[1..] } else { spec };
        let width: usize = digits
            .parse()
            .map_err(|_| "invalid width in mesh_sequence pattern")?;
        if !(1..=12).contains(&width) {
            return fail("mesh_sequence format width must be 1..=12");
        }
        Some((pos, pos + 2 + end_rel + 2, zero_pad, width))
    } else {
        None
    };
    let has_frame_kw = pat.contains("{frame}");
    if fmt_token.is_none() && !has_frame_kw && end > start {
        return fail("mesh_sequence pattern requires {frame} or {:0Nd} placeholder");
    }
    let mut out = Vec::with_capacity(end - start + 1);
    for f in start..=end {
        let rendered = if let Some((a, b, zp, w)) = fmt_token {
            let mid = if zp {
                format!("{f:0w$}")
            } else {
                format!("{f:w$}")
            };
            format!("{}{}{}", &pat[..a], mid, &pat[b..])
        } else if has_frame_kw {
            pat.replace("{frame}", &f.to_string())
        } else {
            pat.to_owned()
        };
        out.push(PathBuf::from(rendered));
    }
    Ok(out)
}
struct Actor {
    model: Arc<Model>,
    /// `actors[].model` file; keys the serve-resident GPU buffers.
    source: Option<std::path::PathBuf>,
    timeline: crate::shot_beats::Timeline,
    physics: crate::physics::Physics,
    snapshots: Vec<crate::physics::State>,
    paint: Option<Materials>,
    mat_keys: crate::material::MaterialKeys,
    sequence: Option<MeshSequenceData>,
    skeleton: Vec<(usize, Option<usize>)>,
    shell_meta: Option<crate::shell::ShellAssetMeta>,
    shell_states: Vec<crate::shell::ShellFrameState>,
    fp_hide_mesh: Vec<bool>,
    fp_filtered_tris: Vec<Option<Vec<[usize; 3]>>>,
}
fn interp_vcol(mesh: &crate::model::Mesh, tri: [usize; 3], bar: V) -> [f32; 4] {
    if mesh.colors.len() != mesh.verts.len() {
        return [1.0; 4];
    }
    let c0 = mesh.colors[tri[0]];
    let c1 = mesh.colors[tri[1]];
    let c2 = mesh.colors[tri[2]];
    let (w0, w1, w2) = (bar.0 as f32, bar.1 as f32, bar.2 as f32);
    std::array::from_fn(|k| c0[k] * w0 + c1[k] * w1 + c2[k] * w2)
}
#[derive(Clone, Copy)]
struct Vertex {
    p: V,
    bary: V,
}
pub(crate) const NEAR: f64 = 0.001;
struct Frame {
    images: Vec<(String, Image)>,
    pub(super) hdr: Vec<[f32; 3]>,
    has_emitter: bool,
    emission: Vec<[f32; 3]>,
    pub(super) local: Vec<crate::render_types::LocalLight>,
    pub(super) local_shadows: Vec<Option<LocalShadow>>,
    environment: Option<crate::render_types::Environment>,
    pub(super) z: Vec<f32>,
    pub(super) normals: Vec<[i8; 3]>,
    pub(super) ssr_surf: Vec<[u8; 2]>,
    pub(super) albedo: Vec<[u8; 3]>,
    pub(super) mask_id: Vec<u16>,
    pub(super) hero_mask: Vec<u8>,
    pub(super) vfx_cover: Vec<u8>,
    pub(super) diag_n: Vec<[f32; 3]>,
    pub(super) diag_curv: Vec<f32>,
    readability: Option<crate::readability::FrameReadability>,
}
impl Frame {
    fn new(names: &[String], w: usize, h: usize, film: &Film) -> Self {
        let has_rgb = names.iter().any(|n| n == "rgb");
        let hdr = if film.pbr && has_rgb {
            film.hdr_backdrop(w, h)
        } else {
            Vec::new()
        };
        let need_n = film.ao
            || ((film.ssr.is_some() || film.ssgi.is_some() || film.outline.is_some())
                && !hdr.is_empty());
        let need_zebra = names.iter().any(|n| n == "zebra");
        let need_curv = names.iter().any(|n| n == "curvature");
        let ssr_surf = if film.ssr.is_some() && !hdr.is_empty() {
            vec![[255, 0]; w * h]
        } else {
            Vec::new()
        };
        let albedo = if film.ssgi.is_some() && !hdr.is_empty() {
            vec![[0; 3]; w * h]
        } else {
            Vec::new()
        };
        let mask_id = if film.outline.is_some() && !hdr.is_empty() {
            vec![0; w * h]
        } else {
            Vec::new()
        };
        let hero_mask = if has_rgb { vec![0; w * h] } else { Vec::new() };
        let vfx_cover = if has_rgb { vec![0; w * h] } else { Vec::new() };
        let diag_n = if need_zebra || need_curv {
            vec![[0.0; 3]; w * h]
        } else {
            Vec::new()
        };
        let diag_curv = if need_curv {
            vec![0.0; w * h]
        } else {
            Vec::new()
        };
        Self {
            images: names
                .iter()
                .map(|n| {
                    let channels = match n.as_str() {
                        "rgb" if film.pbr => 0,
                        "alpha" | "depth" => 1,
                        _ => 3,
                    };
                    let mut i = Image {
                        w,
                        h,
                        rgb: vec![0; w * h * channels],
                    };
                    if n == "rgb" && !film.pbr {
                        film.backdrop(&mut i);
                    }
                    (n.clone(), i)
                })
                .collect(),
            ssr_surf,
            albedo,
            mask_id,
            hero_mask,
            vfx_cover,
            diag_n,
            diag_curv,
            readability: None,
            hdr,
            has_emitter: false,
            emission: Vec::new(),
            local: Vec::new(),
            local_shadows: Vec::new(),
            environment: None,
            normals: if need_n { vec![[0; 3]; w * h] } else { vec![] },
            z: vec![0.; w * h],
        }
    }
    fn effect_quad(&mut self, points: [V; 4], sprite: crate::vfx::Sprite, view: View) {
        let uv = [V(0., 0., 0.), V(1., 0., 0.), V(1., 1., 0.), V(0., 1., 0.)];
        let corners = points.map(|p| view.space(p));
        let mut clipped = [(V::default(), V::default()); 6];
        let mut n = 0;
        for i in 0..4 {
            let k = (i + 3) % 4;
            if (corners[i].2 < NEAR) != (corners[k].2 < NEAR) {
                let f = (NEAR - corners[k].2) / (corners[i].2 - corners[k].2);
                clipped[n] = (corners[k].lerp(corners[i], f), uv[k].lerp(uv[i], f));
                n += 1;
            }
            if corners[i].2 >= NEAR {
                clipped[n] = (corners[i], uv[i]);
                n += 1
            }
        }
        let Some((_, rgb)) = self.images.iter_mut().find(|(name, _)| name == "rgb") else {
            return;
        };
        for j in 1..n.saturating_sub(1) {
            let tri = [clipped[0], clipped[j], clipped[j + 1]];
            let [a, b, c] = tri.map(|(p, _)| view.project(p));
            let edge = |p: V, q: V| p.0 * q.1 - p.1 * q.0;
            let area = edge(b - a, c - a);
            if area.abs() < 1e-10 {
                continue;
            }
            let edges = [(b, c), (c, a), (a, b)]
                .map(|(l, r)| crate::material::includes_edge(r.0 - l.0, r.1 - l.1, area));
            for y in a.1.min(b.1).min(c.1).floor().max(0.) as usize
                ..a.1.max(b.1).max(c.1).ceil().min(view.h as f64) as usize
            {
                for x in a.0.min(b.0).min(c.0).floor().max(0.) as usize
                    ..a.0.max(b.0).max(c.0).ceil().min(view.w as f64) as usize
                {
                    let p = V(x as f64 + 0.5, y as f64 + 0.5, 0.);
                    let weights = [
                        edge(b - p, c - p) / area,
                        edge(c - p, a - p) / area,
                        edge(a - p, b - p) / area,
                    ];
                    if weights
                        .iter()
                        .zip(edges)
                        .any(|(&w, inclusive)| w < 0. || w == 0. && !inclusive)
                    {
                        continue;
                    }
                    let depth = [a.2, b.2, c.2];
                    let d = (0..3).map(|k| depth[k] * weights[k]).sum::<f64>();
                    let iz = if view.ortho { 1. / d } else { d };
                    let idx = y * view.w + x;
                    let opaque = self.z[idx].abs();
                    if (iz as f32) < opaque || iz as f32 == opaque && !sprite.coplanar() {
                        continue;
                    }
                    let uv = (0..3).fold(V::default(), |acc, k| {
                        acc + tri[k].1 * (weights[k] * if view.ortho { 1. } else { depth[k] / d })
                    });
                    let (color, mut alpha, mut dst) = sprite.shade(uv.0, uv.1);
                    if alpha <= 0. {
                        continue;
                    }
                    let sd = sprite.soft_depth();
                    if sd > 0. && opaque > 0. {
                        let scene_d = 1. / f64::from(opaque);
                        let frag_d = if view.ortho { d } else { 1. / d };
                        let t = ((scene_d - frag_d).max(0.) / sd).clamp(0., 1.);
                        let fade = t * t * (3. - 2. * t);
                        alpha *= fade;
                        if !sprite.is_add() {
                            dst = 1. - (1. - dst) * fade;
                        }
                        if alpha <= 1e-6 {
                            continue;
                        }
                    }
                    if !self.vfx_cover.is_empty() && self.hero_mask[idx] == 1 {
                        let cov = if sprite.is_add() {
                            ((0.2126 * color.0 + 0.7152 * color.1 + 0.0722 * color.2) * alpha)
                                .clamp(0., 1.)
                        } else {
                            (1. - dst).clamp(0., 1.)
                        };
                        self.vfx_cover[idx] = self.vfx_cover[idx]
                            .saturating_add((cov * 255.).round().clamp(0., 255.) as u8);
                    }
                    for (k, src) in color.a().into_iter().enumerate() {
                        if let Some(pixel) = self.hdr.get_mut(idx) {
                            pixel[k] = (f64::from(pixel[k]) * dst + src * alpha) as f32
                        } else {
                            let channel = &mut rgb.rgb[3 * idx + k];
                            *channel = (f64::from(*channel) * dst + 255. * src * alpha)
                                .round()
                                .clamp(0., 255.) as u8;
                        }
                    }
                }
            }
        }
    }
    fn draw_fluid_sheet(
        &mut self,
        layer: &crate::fluid2d::FluidLayer,
        snap: &crate::fluid2d::FluidFrameSnapshot,
        view: View,
    ) {
        let Some((_, rgb)) = self.images.iter_mut().find(|(name, _)| name == "rgb") else {
            return;
        };
        let cfg = &layer.config;
        let (verts, indices) =
            crate::fluid2d::build_sheet_mesh(snap, cfg.rows, cfg.settle_y as f32);
        if verts.is_empty() || indices.is_empty() {
            return;
        }
        let ink = cfg.color;
        let ink_enc = [
            crate::material::encode(ink[0]) * 255.0,
            crate::material::encode(ink[1]) * 255.0,
            crate::material::encode(ink[2]) * 255.0,
        ];
        let edge = |p: V, q: V| p.0 * q.1 - p.1 * q.0;
        let w_f = view.w as f64;
        let h_f = view.h as f64;

        for tri_idx in indices.chunks_exact(3) {
            let vtx = [
                verts[tri_idx[0] as usize],
                verts[tri_idx[1] as usize],
                verts[tri_idx[2] as usize],
            ];
            let corners =
                vtx.map(|v| view.space(V(f64::from(v[0]), f64::from(v[1]), f64::from(v[2]))));
            let uvs = vtx.map(|v| V(f64::from(v[3]), f64::from(v[4]), 0.0));
            let wpos = vtx.map(|v| V(f64::from(v[0]), f64::from(v[1]), f64::from(v[2])));
            let mut clipped = [(V::default(), V::default(), V::default()); 6];
            let mut n = 0;
            for i in 0..3 {
                let k = (i + 2) % 3;
                if (corners[i].2 < NEAR) != (corners[k].2 < NEAR) {
                    let f = (NEAR - corners[k].2) / (corners[i].2 - corners[k].2);
                    clipped[n] = (
                        corners[k].lerp(corners[i], f),
                        uvs[k].lerp(uvs[i], f),
                        wpos[k].lerp(wpos[i], f),
                    );
                    n += 1;
                }
                if corners[i].2 >= NEAR {
                    clipped[n] = (corners[i], uvs[i], wpos[i]);
                    n += 1;
                }
            }
            for j in 1..n.saturating_sub(1) {
                let tri = [clipped[0], clipped[j], clipped[j + 1]];
                let [a, b, c] = tri.map(|(p, _, _)| view.project(p));
                let area = edge(b - a, c - a);
                if area.abs() < 1e-10 {
                    continue;
                }
                let edges = [(b, c), (c, a), (a, b)]
                    .map(|(l, r)| crate::material::includes_edge(r.0 - l.0, r.1 - l.1, area));
                let y0 = a.1.min(b.1).min(c.1).floor().max(0.0) as usize;
                let y1 = a.1.max(b.1).max(c.1).ceil().min(h_f) as usize;
                let x0 = a.0.min(b.0).min(c.0).floor().max(0.0) as usize;
                let x1 = a.0.max(b.0).max(c.0).ceil().min(w_f) as usize;
                let depth = [a.2, b.2, c.2];
                for y in y0..y1 {
                    for x in x0..x1 {
                        let px = x as f64 + 0.5;
                        let py = y as f64 + 0.5;
                        let p = V(px, py, 0.0);
                        let weights = [
                            edge(b - p, c - p) / area,
                            edge(c - p, a - p) / area,
                            edge(a - p, b - p) / area,
                        ];
                        if weights
                            .iter()
                            .zip(edges)
                            .any(|(&wt, inclusive)| wt < 0.0 || wt == 0.0 && !inclusive)
                        {
                            continue;
                        }
                        let d =
                            depth[0] * weights[0] + depth[1] * weights[1] + depth[2] * weights[2];
                        let iz = if view.ortho { 1.0 / d } else { d };
                        let idx = y * view.w + x;
                        let opaque = f64::from(self.z[idx].abs());
                        if iz <= opaque {
                            continue;
                        }
                        let (uv, wp) = if view.ortho {
                            (
                                tri[0].1 * weights[0]
                                    + tri[1].1 * weights[1]
                                    + tri[2].1 * weights[2],
                                tri[0].2 * weights[0]
                                    + tri[1].2 * weights[1]
                                    + tri[2].2 * weights[2],
                            )
                        } else {
                            let ws = [
                                weights[0] * depth[0] / d,
                                weights[1] * depth[1] / d,
                                weights[2] * depth[2] / d,
                            ];
                            (
                                tri[0].1 * ws[0] + tri[1].1 * ws[1] + tri[2].1 * ws[2],
                                tri[0].2 * ws[0] + tri[1].2 * ws[1] + tri[2].2 * ws[2],
                            )
                        };
                        let [gas_r, _] = crate::fluid2d::sample_gas_bilinear(
                            &snap.gas,
                            snap.gas_n,
                            [uv.0, uv.1],
                        );
                        if gas_r <= 0.0 {
                            continue;
                        }
                        let scene_y = if opaque > 0.0 {
                            let sd = 1.0 / opaque;
                            let sx = (px - w_f * 0.5) / view.focal;
                            let sy = (h_f * 0.5 - py) / view.focal;
                            let axis = view.right * sx + view.up * sy;
                            let swp = if view.ortho {
                                view.eye + axis - view.back * sd
                            } else {
                                view.eye + (axis - view.back) * sd
                            };
                            Some(swp.1)
                        } else {
                            None
                        };
                        let alpha = crate::fluid2d::eval_wash_alpha(
                            gas_r,
                            wp.0,
                            wp.2,
                            cfg.wash_steps,
                            cfg.opacity,
                            cfg.standing_clear,
                            scene_y,
                            f64::from(snap.floor_y),
                        );
                        if alpha <= 1e-6 {
                            continue;
                        }
                        if !self.vfx_cover.is_empty() && self.hero_mask[idx] == 1 {
                            self.vfx_cover[idx] = self.vfx_cover[idx]
                                .saturating_add((alpha * 255.0).round().clamp(0.0, 255.0) as u8);
                        }
                        let dst = 1.0 - alpha;
                        if let Some(pixel) = self.hdr.get_mut(idx) {
                            for (k, ch) in pixel.iter_mut().enumerate() {
                                *ch = (f64::from(*ch) * dst + ink[k] * alpha) as f32;
                            }
                        } else {
                            for (k, enc) in ink_enc.iter().enumerate() {
                                let channel = &mut rgb.rgb[3 * idx + k];
                                *channel = (f64::from(*channel) * dst + enc * alpha)
                                    .round()
                                    .clamp(0.0, 255.0)
                                    as u8;
                            }
                        }
                    }
                }
            }
        }
    }
    fn prepare_environment(&mut self, view: View, style: Style, film: &Film, time: f32) {
        if !self.hdr.is_empty() {
            let rig = view
                .lights
                .unwrap_or_else(|| Lights::preset(style, film.exposure, view.basis(), true));
            self.environment = Some(Environment::new(rig, film.environment_source()));
            if film.tonemap_sky()
                && let Some(atmo) = film.atmosphere
            {
                self.hdr = crate::film::atmosphere::render_sky_hdr_cpu(
                    &atmo,
                    &camera_basis(&view, 1),
                    view.w,
                    view.h,
                    time,
                );
            }
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn mesh(
        &mut self,
        mesh: &crate::model::Mesh,
        triangles: &[[usize; 3]],
        paint: Option<&Materials>,
        mat_mod: &crate::material::FrameMatMod,
        verts: &[V],
        ns: &[V],
        view: View,
        style: Style,
        node_offset: usize,
        winding: f64,
        mid: usize,
        ground: f64,
        radius: f64,
        film: &Film,
        shadow: Option<&Shadow>,
    ) {
        let camera: Vec<_> = verts.iter().map(|&p| view.space(p)).collect();
        self.mesh_with_camera(
            mesh,
            triangles,
            paint,
            mat_mod,
            verts,
            ns,
            view,
            style,
            node_offset,
            winding,
            mid,
            ground,
            radius,
            film,
            shadow,
            &camera,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn mesh_with_camera(
        &mut self,
        mesh: &crate::model::Mesh,
        triangles: &[[usize; 3]],
        paint: Option<&Materials>,
        mat_mod: &crate::material::FrameMatMod,
        verts: &[V],
        ns: &[V],
        view: View,
        style: Style,
        node_offset: usize,
        winding: f64,
        mid: usize,
        ground: f64,
        radius: f64,
        film: &Film,
        shadow: Option<&Shadow>,
        camera: &[V],
    ) {
        let emitter =
            film.occludes() && !self.hdr.is_empty() && paint.is_some_and(|m| m.emits(mid));
        let replay = !self.emission.is_empty();
        let blend = paint.is_some_and(|m| m.is_blend(mid)) || mat_mod.opacity < 1.0;
        let depth_bias_m = paint.map_or(0.0, |m| m.depth_bias_m(mid));
        let key = view.key();
        let id = (1 + node_offset + mesh.node).wrapping_mul(0x9e3779);
        let mask = [0, 8, 16].map(|s| (id >> s) as u8);
        for (k, &tri) in triangles.iter().enumerate() {
            if triangles.len() > 1 && k % 256 == 0 && crate::tick().is_err() {
                return;
            }
            let near = view.near.max(NEAR);
            let [a, b, c] = tri.map(|i| camera[i]);
            if [a, b, c].iter().all(|p| p.2 < near) {
                continue;
            }
            let face = view
                .normal((verts[tri[1]] - verts[tri[0]]).cross(verts[tri[2]] - verts[tri[0]]))
                .unit()
                * winding;
            let basis = paint.and_then(|m| m.basis(mid, tri, tri.map(|i| verts[i])));
            let input = [
                Vertex {
                    p: a,
                    bary: V(1., 0., 0.),
                },
                Vertex { p: b, bary: V::Y },
                Vertex {
                    p: c,
                    bary: V(0., 0., 1.),
                },
            ];
            let mut poly = [input[0]; 4];
            let mut n: usize = 0;
            for i in 0..3 {
                let l = input[(i + 2) % 3];
                let r = input[i];
                if (l.p.2 < near) != (r.p.2 < near) {
                    let t = (near - l.p.2) / (r.p.2 - l.p.2);
                    poly[n] = Vertex {
                        p: l.p.lerp(r.p, t),
                        bary: l.bary.lerp(r.bary, t),
                    };
                    n += 1
                }
                if r.p.2 >= near {
                    poly[n] = r;
                    n += 1
                }
            }
            for t in 1..n.saturating_sub(1) {
                let clip = [poly[0], poly[t], poly[t + 1]];
                let [a, b, c] = clip.map(|v| view.project(v.p));
                let edge = |u: V, v: V| u.0 * v.1 - u.1 * v.0;
                let area = edge(b - a, c - a);
                if area.abs() < 1e-10 || (!mesh.double_sided && area * winding >= 0.) {
                    continue;
                }
                let edges = if blend {
                    [(b, c), (c, a), (a, b)]
                        .map(|(l, r)| crate::material::includes_edge(r.0 - l.0, r.1 - l.1, area))
                } else {
                    [true; 3]
                };
                let (xmin, xmax) = (
                    a.0.min(b.0).min(c.0).floor().max(0.) as usize,
                    a.0.max(b.0).max(c.0).ceil().min(view.w as f64) as usize,
                );
                let (ymin, ymax) = (
                    a.1.min(b.1).min(c.1).floor().max(0.) as usize,
                    a.1.max(b.1).max(c.1).ceil().min(view.h as f64) as usize,
                );
                let front = area * winding < 0.0;
                for y in ymin..ymax {
                    for x in xmin..xmax {
                        let d = V(x as f64 + 0.5 - a.0, y as f64 + 0.5 - a.1, 0.);
                        let v = edge(d, c - a) / area;
                        let q = edge(b - a, d) / area;
                        let u = 1. - v - q;
                        if u < 0. || v < 0. || q < 0. {
                            continue;
                        }
                        if blend
                            && ((u == 0. && !edges[0])
                                || (v == 0. && !edges[1])
                                || (q == 0. && !edges[2]))
                        {
                            continue;
                        }
                        let depth_v = u * a.2 + v * b.2 + q * c.2;
                        let iz = if depth_bias_m == 0.0 {
                            if view.ortho { 1. / depth_v } else { depth_v }
                        } else {
                            let cam_z = if view.ortho { depth_v } else { 1. / depth_v };
                            1.0 / (cam_z - depth_bias_m).max(NEAR)
                        };
                        let i = y * view.w + x;
                        // Negative depth marks the visible samples that contribute emission.
                        let depth = iz as f32;
                        let visible = if replay {
                            self.z[i] == -depth
                        } else {
                            depth > self.z[i].abs()
                        };
                        if !visible {
                            continue;
                        }
                        let bar = if view.ortho {
                            clip[0].bary * u + clip[1].bary * v + clip[2].bary * q
                        } else {
                            (clip[0].bary * (u * a.2)
                                + clip[1].bary * (v * b.2)
                                + clip[2].bary * (q * c.2))
                                * (1. / depth_v)
                        };
                        let vcol = interp_vcol(mesh, tri, bar);
                        if replay {
                            let m = paint.unwrap();
                            if m.opaque_eval(mid, tri, bar.1, bar.2, mat_mod, vcol, front) {
                                let j = (y / film.ss) * (view.w / film.ss) + x / film.ss;
                                for (dst, c) in self.emission[j]
                                    .iter_mut()
                                    .zip(m.emission(mid, tri, bar.1, bar.2))
                                {
                                    *dst += (c / (film.ss * film.ss) as f64) as f32;
                                }
                                self.z[i] = depth;
                            }
                            continue;
                        }
                        let alpha = if blend {
                            paint.map_or(mat_mod.opacity.clamp(0.0, 1.0), |m| {
                                m.surface_alpha_eval(mid, tri, bar.1, bar.2, mat_mod, vcol, front)
                            })
                        } else {
                            1.
                        };
                        if alpha == 0. {
                            continue;
                        }
                        let mut normal = if style.shading == "flat" {
                            face
                        } else {
                            (ns[tri[0]] * bar.0 + ns[tri[1]] * bar.1 + ns[tri[2]] * bar.2).unit()
                        };
                        let lit = if normal.2 < 0. { -normal } else { normal };
                        let mut ssr_sample = [255_u8, 0_u8];
                        let mut albedo_sample = [0_u8; 3];
                        let rgb = if film.pbr {
                            let mut eb = 0.0;
                            let mut surface = if let Some(m) = paint {
                                let Some((s, _, edge_b)) =
                                    m.surface_eval(mid, tri, bar.1, bar.2, mat_mod, vcol, front)
                                else {
                                    continue;
                                };
                                eb = edge_b;
                                s
                            } else {
                                let mut s = Surface::clay();
                                s.unlit = mat_mod.unlit.unwrap_or(false);
                                if let Some(mc) = mat_mod.color {
                                    s.base = mc;
                                }
                                if let Some(me) = mat_mod.emissive {
                                    s.emission = me;
                                }
                                for k in 0..3 {
                                    s.base[k] *= f64::from(vcol[k]);
                                }
                                s
                            };
                            let p = verts[tri[0]] * bar.0
                                + verts[tri[1]] * bar.1
                                + verts[tri[2]] * bar.2;
                            let mut wn = view.world_normal(normal);
                            if let Some((t, b)) = basis {
                                let t = (t - wn * wn.dot(t)).unit();
                                let bt = wn.cross(t);
                                wn = (t * surface.n.0
                                    + bt * (bt.dot(b).signum() * surface.n.1)
                                    + wn * surface.n.2)
                                    .unit();
                                normal = view.normal(wn)
                            }
                            let eye = if view.ortho {
                                view.back
                            } else {
                                (view.eye - p).unit()
                            };
                            if wn.dot(eye) < 0. {
                                wn = -wn
                            }
                            if film.npr.active() {
                                surface.npr = film.npr;
                            }
                            if paint.is_some_and(|m| m.procedural(mid, p, &mut surface, &mut wn)) {
                                normal = view.normal(wn);
                            }
                            if let Some(m) = paint {
                                m.finalize_surface(mid, mat_mod, vcol, eb, &mut surface);
                            }
                            if let Some(env) = &self.environment {
                                let shaded = surface.shade(
                                    p,
                                    wn,
                                    eye,
                                    key,
                                    shadow.map_or(1., |s| s.visibility(p, wn)),
                                    style,
                                    view.lights,
                                    &self.local,
                                    &self.local_shadows,
                                    env,
                                );
                                if blend {
                                    let a = alpha as f32;
                                    for c in 0..3 {
                                        self.hdr[i][c] = shaded[c] * a + self.hdr[i][c] * (1. - a);
                                    }
                                } else {
                                    self.hdr[i] = shaded;
                                }
                            }
                            let avg_base =
                                (surface.base[0] + surface.base[1] + surface.base[2]) / 3.0;
                            let f0 = surface.dielectric
                                + (avg_base - surface.dielectric) * surface.metal;
                            ssr_sample = [
                                (surface.rough.clamp(0., 1.) * 255.).round() as u8,
                                (f0.clamp(0., 1.) * 255.).round() as u8,
                            ];
                            albedo_sample =
                                surface.base.map(|c| (c.clamp(0., 1.) * 255.).round() as u8);
                            [0; 3]
                        } else if let Some(lights) = view.lights {
                            let wn = view.world_normal(lit);
                            let visibility = shadow.map_or(1., |s| {
                                s.visibility(
                                    verts[tri[0]] * bar.0
                                        + verts[tri[1]] * bar.1
                                        + verts[tri[2]] * bar.2,
                                    wn,
                                )
                            });
                            let shade = lights
                                .irradiance(
                                    wn,
                                    visibility,
                                    style.shading == "toon" || style.lighting == "toon",
                                )
                                .a();
                            let unlit = mat_mod
                                .unlit
                                .unwrap_or_else(|| paint.is_some_and(|m| m.is_unlit(mid)));
                            let color = if let Some(m) = paint {
                                let Some((c, _)) = m.pixel_rgba_eval(
                                    mid, tri, bar.1, bar.2, 1., mat_mod, vcol, front,
                                ) else {
                                    continue;
                                };
                                c
                            } else {
                                std::array::from_fn(|k| {
                                    let base =
                                        mat_mod.color.map_or([223.0, 211.0, 185.0][k], |mc| {
                                            crate::material::encode(mc[k]) * 255.0
                                        });
                                    (base * f64::from(vcol[k])).round().clamp(0.0, 255.0) as u8
                                })
                            };
                            if unlit {
                                color
                            } else {
                                std::array::from_fn(|i| {
                                    (color[i] as f64 * shade[i] * lights.exposure).round() as u8
                                })
                            }
                        } else {
                            let mut shade = style.light(lit);
                            if let Some(s) = shadow {
                                let p = verts[tri[0]] * bar.0
                                    + verts[tri[1]] * bar.1
                                    + verts[tri[2]] * bar.2;
                                shade *= 0.3 + 0.7 * s.visibility(p, view.world_normal(lit))
                            }
                            if style.lighting != "legacy" {
                                let h = verts[tri[0]].1 * bar.0
                                    + verts[tri[1]].1 * bar.1
                                    + verts[tri[2]].1 * bar.2
                                    - ground;
                                shade *= 1. - 0.22 * (1. - h / (0.12 * radius)).clamp(0., 1.)
                            }
                            if let Some(m) = paint {
                                let unlit = mat_mod.unlit.unwrap_or_else(|| m.is_unlit(mid));
                                let Some((c, _)) = m.pixel_rgba_eval(
                                    mid,
                                    tri,
                                    bar.1,
                                    bar.2,
                                    if unlit { 1.0 } else { shade.sqrt() },
                                    mat_mod,
                                    vcol,
                                    front,
                                ) else {
                                    continue;
                                };
                                if unlit { c } else { m.lit(mid, c, lit.2) }
                            } else {
                                std::array::from_fn(|k| {
                                    let base =
                                        mat_mod.color.map_or([223.0, 211.0, 185.0][k], |mc| {
                                            crate::material::encode(mc[k]) * 255.0
                                        });
                                    (base * f64::from(vcol[k]) * shade)
                                        .round()
                                        .clamp(0.0, 255.0) as u8
                                })
                            }
                        };
                        if !blend && !self.normals.is_empty() {
                            let n = if normal.2 < 0. { -normal } else { normal };
                            self.normals[i] = n.a().map(|v| (127. * v).round() as i8)
                        }
                        if !blend && !self.ssr_surf.is_empty() {
                            self.ssr_surf[i] = ssr_sample;
                        }
                        if !blend && !self.albedo.is_empty() {
                            self.albedo[i] = albedo_sample;
                        }
                        if !blend && !self.mask_id.is_empty() {
                            self.mask_id[i] = (((node_offset + mesh.node) % 65534) + 1) as u16;
                        }
                        if !blend && !self.hero_mask.is_empty() {
                            self.hero_mask[i] = u8::from(node_offset == 0);
                        }
                        if !blend && !self.diag_n.is_empty() {
                            let n_f = if normal.2 < 0.0 { -normal } else { normal };
                            self.diag_n[i] = [n_f.0 as f32, n_f.1 as f32, n_f.2 as f32];
                        }
                        if !blend {
                            self.z[i] = if emitter {
                                self.has_emitter = true;
                                -depth
                            } else {
                                depth
                            };
                        }
                        for (name, img) in &mut self.images {
                            if blend {
                                match name.as_str() {
                                    "rgb" if film.pbr => continue,
                                    "rgb" => {
                                        crate::material::over(
                                            &mut img.rgb[i * 3..i * 3 + 3],
                                            rgb,
                                            alpha,
                                        );
                                        continue;
                                    }
                                    "alpha" => {
                                        let bg = img.rgb[i] as f64;
                                        img.rgb[i] = (bg + (255. - bg) * alpha).round() as u8;
                                        continue;
                                    }
                                    _ if alpha < 0.5 => continue,
                                    _ => {}
                                }
                            }
                            let color = match name.as_str() {
                                "rgb" if film.pbr => continue,
                                "rgb" => rgb,
                                "alpha" => {
                                    img.rgb[i] = 255;
                                    continue;
                                }
                                "mask" => mask,
                                "depth" => {
                                    img.rgb[i] = (255.
                                        * ((view.range[1] - 1. / iz)
                                            / (view.range[1] - view.range[0]))
                                            .clamp(0., 1.))
                                    .round() as u8;
                                    continue;
                                }
                                "normal" => {
                                    normal.a().map(|n| ((n * 0.5 + 0.5) * 255.).round() as u8)
                                }
                                _ => continue,
                            };
                            img.rgb[i * 3..i * 3 + 3].copy_from_slice(&color)
                        }
                    }
                }
            }
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn floor(
        &mut self,
        view: View,
        style: Style,
        center: V,
        radius: f64,
        ground: f64,
        shadow: Option<&Shadow>,
        film: &Film,
    ) {
        #[derive(Clone, Copy)]
        enum FloorPass {
            RgbLegacy,
            Alpha,
            Normal,
            Depth,
        }

        let n = view.normal(V::Y);
        let n_ao = n.a().map(|v| (127. * v) as i8);
        let n_enc = n.a().map(|v| ((v * 0.5 + 0.5) * 255.).round() as u8);
        let key = view.key();
        let mut floor = Surface::clay();
        floor.base = film.floor_color.unwrap_or([0.11, 0.12, 0.13]);
        let legacy_floor = film.floor_color.map_or([106., 109., 114.], |c| {
            c.map(|v| crate::material::encode(v) * 255.)
        });

        let w = view.w;
        let h = view.h;
        if w == 0 || h == 0 {
            return;
        }
        let permits = if h >= 64 {
            crate::parallel::take_extra_permits(h.saturating_sub(1))
        } else {
            Vec::new()
        };
        let lanes = (permits.len() + 1).min(h).max(1);
        let band = h.div_ceil(lanes).max(1);
        let num_bands = h.div_ceil(band);
        let inv_r2 = 1. / (radius * radius);
        let inv_range = 1. / (view.range[1] - view.range[0]);
        let env = self.environment.as_ref();
        let local = &self.local;
        let local_shadows = &self.local_shadows;
        let use_ao = !self.normals.is_empty();
        let use_hdr = env.is_some() && !self.hdr.is_empty();

        let mut z_bands: Vec<&mut [f32]> = self.z.chunks_mut(band * w).collect();
        let mut n_bands: Vec<&mut [[i8; 3]]> = if use_ao {
            self.normals.chunks_mut(band * w).collect()
        } else {
            Vec::new()
        };
        let mut hdr_bands: Vec<&mut [[f32; 3]]> = if use_hdr {
            self.hdr.chunks_mut(band * w).collect()
        } else {
            Vec::new()
        };

        let mut img_bands: Vec<(FloorPass, Vec<&mut [u8]>)> = Vec::new();
        for (name, img) in &mut self.images {
            let (tag, stride) = match name.as_str() {
                "rgb" if !film.pbr => (FloorPass::RgbLegacy, w * 3),
                "alpha" => (FloorPass::Alpha, w),
                "normal" => (FloorPass::Normal, w * 3),
                "depth" => (FloorPass::Depth, w),
                _ => continue,
            };
            img_bands.push((tag, img.rgb.chunks_mut(band * stride).collect()));
        }

        // Pop per-band slices from the back so each band owns disjoint mutable slices.
        struct BandWork<'a> {
            y0: usize,
            z: &'a mut [f32],
            normals: Option<&'a mut [[i8; 3]]>,
            hdr: Option<&'a mut [[f32; 3]]>,
            imgs: Vec<(FloorPass, &'a mut [u8])>,
        }
        let mut works = Vec::with_capacity(num_bands);
        for b in (0..num_bands).rev() {
            let mut imgs = Vec::with_capacity(img_bands.len());
            for (tag, chunks) in &mut img_bands {
                if let Some(ch) = chunks.pop() {
                    imgs.push((*tag, ch));
                }
            }
            works.push(BandWork {
                y0: b * band,
                z: z_bands.pop().unwrap(),
                normals: if use_ao { n_bands.pop() } else { None },
                hdr: if use_hdr { hdr_bands.pop() } else { None },
                imgs,
            });
        }

        let run_band = |bw: BandWork<'_>| {
            let rows = bw.z.len() / w;
            let mut normals = bw.normals;
            let mut hdr = bw.hdr;
            let mut imgs = bw.imgs;
            for ly in 0..rows {
                if crate::system::check_canceled().is_err() {
                    return;
                }
                let y = bw.y0 + ly;
                let sy = (h as f64 * 0.5 - y as f64 - 0.5) / view.focal;
                for x in 0..w {
                    let sx = (x as f64 + 0.5 - w as f64 * 0.5) / view.focal;
                    let axis = view.right * sx + view.up * sy;
                    let (origin, ray) = if view.ortho {
                        (view.eye + axis, -view.back)
                    } else {
                        (view.eye, axis - view.back)
                    };
                    if ray.1 >= -1e-8 {
                        continue;
                    }
                    let d = (ground - origin.1) / ray.1;
                    if d < NEAR {
                        continue;
                    }
                    let p = origin + ray * d;
                    let r = ((p.0 - center.0).powi(2) + (p.2 - center.2).powi(2)) * inv_r2;
                    let fade = (1. - r / 16.).clamp(0., 1.).powi(2);
                    if fade <= 0. {
                        continue;
                    }
                    let i = ly * w + x;
                    let iz = (1. / d) as f32;
                    if iz <= bw.z[i].abs() {
                        continue;
                    }
                    let lit = shadow.map_or(1., |s| s.visibility(p, V::Y));
                    bw.z[i] = iz;
                    if let Some(ns) = normals.as_deref_mut() {
                        ns[i] = n_ao;
                    }
                    if let (Some(e_ref), Some(hdr_slice)) = (env, hdr.as_deref_mut()) {
                        let color = floor.shade(
                            p,
                            V::Y,
                            -ray.unit(),
                            key,
                            lit,
                            style,
                            view.lights,
                            local,
                            local_shadows,
                            e_ref,
                        );
                        for (bg, value) in hdr_slice[i].iter_mut().zip(color) {
                            *bg += fade as f32 * (value - *bg);
                        }
                    }
                    for (tag, buf) in &mut imgs {
                        match tag {
                            FloorPass::RgbLegacy => {
                                for k in 0..3 {
                                    let bg = buf[i * 3 + k] as f64;
                                    buf[i * 3 + k] =
                                        (bg + fade
                                            * (legacy_floor[k]
                                                * view.lights.map_or_else(
                                                    || (0.37 + 0.63 * lit) * film.exposure,
                                                    |l| {
                                                        l.irradiance(V::Y, lit, false).a()[k]
                                                            * l.exposure
                                                    },
                                                )
                                                - bg))
                                            .round() as u8
                                }
                            }
                            FloorPass::Alpha => {
                                buf[i] = (255. * fade).round() as u8;
                            }
                            FloorPass::Normal => {
                                buf[i * 3..i * 3 + 3].copy_from_slice(&n_enc);
                            }
                            FloorPass::Depth => {
                                buf[i] =
                                    (255. * ((view.range[1] - d) * inv_range).clamp(0., 1.)) as u8;
                            }
                        }
                    }
                }
            }
        };

        if works.len() <= 1 || permits.is_empty() {
            for bw in works {
                run_band(bw);
            }
        } else {
            let mut it = works.into_iter();
            if let Some(first) = it.next() {
                std::thread::scope(|scope| {
                    let mut permit_iter = permits.into_iter();
                    for bw in it {
                        if let Some(permit) = permit_iter.next() {
                            let ctx = crate::system::worker_context();
                            scope.spawn(move || {
                                let _permit = permit;
                                ctx.run(|| run_band(bw));
                            });
                        } else {
                            run_band(bw);
                        }
                    }
                    run_band(first);
                });
            }
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn draw_ghost_trails(
        &mut self,
        actors: &[Actor],
        effects: &crate::vfx::Effects,
        view: View,
        frame: usize,
        start: usize,
        fps: f64,
        clock: &crate::vfx::Clock,
    ) {
        if effects.ghost_trails.is_empty()
            || (self.hdr.is_empty() && !self.images.iter().any(|(n, _)| n == "rgb"))
        {
            return;
        }
        let w = view.w;
        let h = view.h;
        if w == 0 || h == 0 {
            return;
        }
        let mut ghost_z = vec![0.0_f32; w * h];
        let mut ghost_rim = vec![0u8; w * h];
        let edge = |p: V, q: V| p.0 * q.1 - p.1 * q.0;

        for gt in &effects.ghost_trails {
            let Some(actor) = actors.get(gt.actor) else {
                continue;
            };
            for k in (1..=gt.count).rev() {
                let Some(gf) = frame.checked_sub(k * gt.step_frames) else {
                    continue;
                };
                let gvfx_t = if clock.has_speed_ramp() {
                    clock.at(gf as f64 / fps)
                } else {
                    gf as f64 / fps
                };
                if !gt.active_at(gf, start, gvfx_t) {
                    continue;
                }
                let (mut world, place) = actor.timeline.at(&actor.model, clock.at(gf as f64 / fps));
                if gf >= start
                    && let Some(state) = actor.snapshots.get(gf - start)
                {
                    actor.physics.pose(state, &mut world, place);
                }

                ghost_z.fill(0.0);
                ghost_rim.fill(0);

                for (mid, mesh) in actor.model.meshes.iter().enumerate() {
                    if !gt.match_meshes.is_empty() {
                        let mname = actor
                            .model
                            .names
                            .get(mesh.node)
                            .map(String::as_str)
                            .unwrap_or("");
                        if !gt.match_meshes.iter().any(|pat| mname.contains(pat)) {
                            continue;
                        }
                    }
                    let mut positions: Vec<V> =
                        mesh.skin(&world).into_iter().map(|p| place.pt(p)).collect();
                    if gf >= start
                        && let Some(state) = actor.snapshots.get(gf - start)
                    {
                        actor
                            .physics
                            .cloth(state, mid, &world, place, &mut positions);
                    }
                    let norms: Vec<V> = mesh
                        .skin_normals(&world)
                        .into_iter()
                        .map(|n| view.normal(place.normal(n)))
                        .collect();
                    let cam: Vec<V> = positions.iter().map(|&p| view.space(p)).collect();
                    let winding = place.winding() * mesh.winding(&world);

                    for &tri in &mesh.triangles {
                        let [a, b, c] = tri.map(|i| cam[i]);
                        if [a, b, c].iter().all(|p| p.2 < NEAR) {
                            continue;
                        }
                        let face = view
                            .normal(
                                (positions[tri[1]] - positions[tri[0]])
                                    .cross(positions[tri[2]] - positions[tri[0]]),
                            )
                            .unit()
                            * winding;
                        let input = [(a, norms[tri[0]]), (b, norms[tri[1]]), (c, norms[tri[2]])];
                        let mut poly = [(V::default(), V::default()); 4];
                        let mut n = 0usize;
                        for i in 0..3 {
                            let l = input[(i + 2) % 3];
                            let r = input[i];
                            if (l.0.2 < NEAR) != (r.0.2 < NEAR) {
                                let t = (NEAR - l.0.2) / (r.0.2 - l.0.2);
                                poly[n] = (l.0.lerp(r.0, t), l.1.lerp(r.1, t));
                                n += 1;
                            }
                            if r.0.2 >= NEAR {
                                poly[n] = r;
                                n += 1;
                            }
                        }
                        for t in 1..n.saturating_sub(1) {
                            let clip = [poly[0], poly[t], poly[t + 1]];
                            let proj = clip.map(|(p, _)| view.project(p));
                            let [pa, pb, pc] = proj;
                            let area = edge(pb - pa, pc - pa);
                            if area.abs() < 1e-10 || (!mesh.double_sided && area * winding >= 0.) {
                                continue;
                            }
                            let edges = [(pb, pc), (pc, pa), (pa, pb)].map(|(l, r)| {
                                crate::material::includes_edge(r.0 - l.0, r.1 - l.1, area)
                            });
                            let x0 = pa.0.min(pb.0).min(pc.0).floor().max(0.) as usize;
                            let x1 = pa.0.max(pb.0).max(pc.0).ceil().min(w as f64) as usize;
                            let y0 = pa.1.min(pb.1).min(pc.1).floor().max(0.) as usize;
                            let y1 = pa.1.max(pb.1).max(pc.1).ceil().min(h as f64) as usize;
                            for y in y0..y1 {
                                for x in x0..x1 {
                                    let p = V(x as f64 + 0.5, y as f64 + 0.5, 0.);
                                    let w0 = edge(pb - p, pc - p) / area;
                                    let w1 = edge(pc - p, pa - p) / area;
                                    let w2 = edge(pa - p, pb - p) / area;
                                    let ws = [w0, w1, w2];
                                    if ws
                                        .iter()
                                        .zip(edges)
                                        .any(|(&wt, inc)| wt < 0. || wt == 0. && !inc)
                                    {
                                        continue;
                                    }
                                    let d = w0 * pa.2 + w1 * pb.2 + w2 * pc.2;
                                    let iz = if view.ortho { 1. / d } else { d };
                                    let depth = iz as f32;
                                    let idx = y * w + x;
                                    if depth <= self.z[idx].abs() || depth <= ghost_z[idx] {
                                        continue;
                                    }
                                    let interp_n = if !norms.is_empty() {
                                        let mut nn = if view.ortho {
                                            clip[0].1 * w0 + clip[1].1 * w1 + clip[2].1 * w2
                                        } else {
                                            (clip[0].1 * (w0 * pa.2)
                                                + clip[1].1 * (w1 * pb.2)
                                                + clip[2].1 * (w2 * pc.2))
                                                * (1. / iz)
                                        };
                                        if nn.len() < 1e-6 {
                                            nn = face;
                                        }
                                        nn.unit()
                                    } else {
                                        face
                                    };
                                    let fres = (1. - interp_n.2.abs().clamp(0., 1.)).powi(2);
                                    ghost_z[idx] = depth;
                                    ghost_rim[idx] = (fres * 255.).round().clamp(0., 255.) as u8;
                                }
                            }
                        }
                    }
                }

                let age_u = k as f64 / (gt.count + 1) as f64;
                let base_a = gt.opacity * (1. - age_u).powf(gt.fade_power);
                let tint = gt.tint.lerp(gt.end_tint, age_u) * gt.intensity;
                let tint_f = [tint.0 as f32, tint.1 as f32, tint.2 as f32];
                let gz_ref = &ghost_z;
                let gr_ref = &ghost_rim;
                let rim_boost = gt.rim_boost;
                let add = gt.add;

                if !self.hdr.is_empty() {
                    crate::parallel::rows(&mut self.hdr, w, |y, row| {
                        let base = y * w;
                        for (x, px) in row.iter_mut().enumerate() {
                            let idx = base + x;
                            if gz_ref[idx] <= 0. {
                                continue;
                            }
                            let rim = gr_ref[idx] as f64 / 255.;
                            let a = (base_a * (0.65 + rim_boost * rim)).clamp(0., 1.) as f32;
                            if add {
                                for c in 0..3 {
                                    px[c] += tint_f[c] * a;
                                }
                            } else {
                                for c in 0..3 {
                                    px[c] = px[c] * (1. - a) + tint_f[c] * a;
                                }
                            }
                        }
                    });
                } else if let Some((_, rgb)) = self.images.iter_mut().find(|(n, _)| n == "rgb") {
                    crate::parallel::rows(&mut rgb.rgb, w * 3, |y, row| {
                        let base = y * w;
                        for x in 0..w {
                            let idx = base + x;
                            if gz_ref[idx] <= 0. {
                                continue;
                            }
                            let rim = gr_ref[idx] as f64 / 255.;
                            let a = (base_a * (0.65 + rim_boost * rim)).clamp(0., 1.);
                            for c in 0..3 {
                                let cur = row[3 * x + c] as f64;
                                let val = if add {
                                    cur + 255. * f64::from(tint_f[c]) * a
                                } else {
                                    cur * (1. - a) + 255. * f64::from(tint_f[c]) * a
                                };
                                row[3 * x + c] = val.round().clamp(0., 255.) as u8;
                            }
                        }
                    });
                }

                if !self.vfx_cover.is_empty() && !self.hero_mask.is_empty() {
                    for idx in 0..w * h {
                        if gz_ref[idx] > 0. && self.hero_mask[idx] == 1 {
                            let rim = gr_ref[idx] as f64 / 255.;
                            let a = (base_a * (0.65 + rim_boost * rim)).clamp(0., 1.);
                            let cov = if add {
                                ((0.2126 * f64::from(tint_f[0])
                                    + 0.7152 * f64::from(tint_f[1])
                                    + 0.0722 * f64::from(tint_f[2]))
                                    * a)
                                    .clamp(0., 1.)
                            } else {
                                a
                            };
                            self.vfx_cover[idx] = self.vfx_cover[idx]
                                .saturating_add((cov * 255.).round().clamp(0., 255.) as u8);
                        }
                    }
                }
            }
        }
    }

    fn apply_impact_frames(
        rgb: &mut Image,
        hero_mask: &[u8],
        impacts: &[crate::vfx::ImpactInstance],
        frame: usize,
        view: View,
        ss: usize,
    ) -> bool {
        let w = rgb.w;
        let h = rgb.h;
        if w < 2 || h < 2 || impacts.is_empty() {
            return false;
        }
        let mut is_flash = false;
        for imp in impacts {
            if frame < imp.start_frame || frame >= imp.start_frame + imp.duration_frames {
                continue;
            }
            let u = (frame - imp.start_frame) as f64 / imp.duration_frames.max(1) as f64;
            match &imp.kind {
                crate::vfx::ImpactKind::Flash {
                    mode,
                    strength,
                    threshold,
                    contrast,
                    tint,
                    hero_invert,
                } => {
                    is_flash = true;
                    let strength = strength.clamp(0., 1.);
                    let has_hm = hero_mask.len() == w * h;
                    let tint = *tint;
                    crate::parallel::rows(&mut rgb.rgb, w * 3, |y, row| {
                        let base = y * w;
                        for x in 0..w {
                            let px = &mut row[3 * x..3 * x + 3];
                            let lum = (0.2126 * px[0] as f64
                                + 0.7152 * px[1] as f64
                                + 0.0722 * px[2] as f64)
                                / 255.;
                            let mono = match mode {
                                crate::vfx::FlashMode::Invert => {
                                    let c = ((lum - 0.5) * *contrast + 0.5).clamp(0., 1.);
                                    1. - c
                                }
                                crate::vfx::FlashMode::Flash => {
                                    if lum >= *threshold {
                                        ((lum - *threshold) * *contrast + 0.75).clamp(0., 1.)
                                    } else {
                                        (lum * 0.25 / (*contrast).max(0.5)).clamp(0., 1.)
                                    }
                                }
                                crate::vfx::FlashMode::BwSilhouette => {
                                    let is_hero = has_hm && hero_mask[base + x] == 1;
                                    let hi = if *hero_invert { is_hero } else { !is_hero };
                                    if hi { 1. } else { 0.02 }
                                }
                            };
                            let target = if let Some(t) = tint {
                                [mono * t.0, mono * t.1, mono * t.2]
                            } else {
                                [mono; 3]
                            };
                            for c in 0..3 {
                                let v = (px[c] as f64 / 255.) * (1. - strength)
                                    + target[c].clamp(0., 1.) * strength;
                                px[c] = (v * 255.).round().clamp(0., 255.) as u8;
                            }
                        }
                    });
                }
                crate::vfx::ImpactKind::Shockwave {
                    center,
                    resolved_pos,
                    strength,
                    radius_start,
                    radius_end,
                    ring_width,
                    ca,
                } => {
                    let [cx, cy] = if let Some(c) = center {
                        *c
                    } else if let Some(p3) = resolved_pos {
                        let sp = view.space(*p3);
                        if sp.2 >= NEAR {
                            let pr = view.project(sp);
                            [
                                (pr.0 / ss.max(1) as f64 / w as f64).clamp(0.0, 1.0),
                                (pr.1 / ss.max(1) as f64 / h as f64).clamp(0.0, 1.0),
                            ]
                        } else {
                            [0.5, 0.5]
                        }
                    } else {
                        [0.5, 0.5]
                    };
                    let src = rgb.rgb.clone();
                    let sample = |fx: f64, fy: f64, ch: usize| -> u8 {
                        let sx = fx.clamp(0., (w - 1) as f64);
                        let sy = fy.clamp(0., (h - 1) as f64);
                        let x0 = sx.floor() as usize;
                        let y0 = sy.floor() as usize;
                        let x1 = (x0 + 1).min(w - 1);
                        let y1 = (y0 + 1).min(h - 1);
                        let tx = sx - x0 as f64;
                        let ty = sy - y0 as f64;
                        let c00 = src[(y0 * w + x0) * 3 + ch] as f64;
                        let c10 = src[(y0 * w + x1) * 3 + ch] as f64;
                        let c01 = src[(y1 * w + x0) * 3 + ch] as f64;
                        let c11 = src[(y1 * w + x1) * 3 + ch] as f64;
                        ((c00 * (1. - tx) + c10 * tx) * (1. - ty)
                            + (c01 * (1. - tx) + c11 * tx) * ty)
                            .round()
                            .clamp(0., 255.) as u8
                    };
                    let cx_px = cx * w as f64;
                    let cy_px = cy * h as f64;
                    let r_curr = radius_start + (radius_end - radius_start) * u;
                    let rw = ring_width.max(1e-3);
                    let amp = *strength * h as f64 * (1. - 0.65 * u);
                    let ca = *ca;
                    crate::parallel::rows(&mut rgb.rgb, w * 3, |y, row| {
                        let dy = y as f64 + 0.5 - cy_px;
                        for x in 0..w {
                            let dx = x as f64 + 0.5 - cx_px;
                            let dist_px = dx.hypot(dy);
                            if dist_px < 1e-6 {
                                continue;
                            }
                            let dist_norm = dist_px / h as f64;
                            let band = (-((dist_norm - r_curr) / rw).powi(2)).exp();
                            if band <= 1e-4 {
                                continue;
                            }
                            let nx = dx / dist_px;
                            let ny = dy / dist_px;
                            let disp = amp * band;
                            row[3 * x] = sample(
                                x as f64 - nx * disp * (1. + ca),
                                y as f64 - ny * disp * (1. + ca),
                                0,
                            );
                            row[3 * x + 1] = sample(x as f64 - nx * disp, y as f64 - ny * disp, 1);
                            row[3 * x + 2] = sample(
                                x as f64 - nx * disp * (1. - ca),
                                y as f64 - ny * disp * (1. - ca),
                                2,
                            );
                        }
                    });
                }
            }
        }
        is_flash
    }

    fn resolve_diagnostic_passes(&mut self, view: View) {
        let sw = view.w;
        let sh = view.h;
        if sw == 0 || sh == 0 || (self.diag_n.is_empty() && self.diag_curv.is_empty()) {
            return;
        }
        let z = &self.z;
        let dn = &self.diag_n;
        let dc = &self.diag_curv;
        let view_vec = |px: usize, py: usize| -> V {
            if view.ortho {
                V(0.0, 0.0, 1.0)
            } else {
                let vx = (px as f64 + 0.5 - sw as f64 * 0.5) / view.focal.max(1e-6);
                let vy = (sh as f64 * 0.5 - (py as f64 + 0.5)) / view.focal.max(1e-6);
                V(-vx, -vy, 1.0).unit()
            }
        };
        let same_surf = |zc: f32, znb: f32| -> bool {
            znb != 0.0 && ((zc.abs() - znb.abs()).abs() / zc.abs().max(znb.abs()).max(1e-6)) < 0.03
        };
        let norm_at = |idx: usize, v: V| -> V {
            let raw = V(dn[idx][0] as f64, dn[idx][1] as f64, dn[idx][2] as f64);
            let n = if raw.len() < 1e-6 {
                V(0.0, 0.0, 1.0)
            } else {
                raw.unit()
            };
            if n.dot(v) < 0.0 { -n } else { n }
        };

        for (name, img) in &mut self.images {
            match name.as_str() {
                "zebra" if !dn.is_empty() => {
                    let phase_at = |px: usize, py: usize| -> f64 {
                        let v = view_vec(px, py);
                        let n = norm_at(py * sw + px, v);
                        let r = n * (2.0 * n.dot(v)) - v;
                        (0.94 * r.1 + 0.34 * r.0) * 14.0
                    };
                    crate::parallel::rows(&mut img.rgb, sw * 3, |y, row| {
                        for x in 0..sw {
                            let i = y * sw + x;
                            let zc = z[i];
                            if zc == 0.0 {
                                row[3 * x..3 * x + 3].copy_from_slice(&[26, 28, 34]);
                                continue;
                            }
                            let v = view_vec(x, y);
                            let n = norm_at(i, v);
                            let phi = phase_at(x, y);
                            let mut dphi_dx = 0.0;
                            let left_ok = x > 0 && same_surf(zc, z[i - 1]);
                            let right_ok = x + 1 < sw && same_surf(zc, z[i + 1]);
                            if left_ok && right_ok {
                                dphi_dx = 0.5 * (phase_at(x + 1, y) - phase_at(x - 1, y));
                            } else if right_ok {
                                dphi_dx = phase_at(x + 1, y) - phi;
                            } else if left_ok {
                                dphi_dx = phi - phase_at(x - 1, y);
                            }
                            let mut dphi_dy = 0.0;
                            let up_ok = y > 0 && same_surf(zc, z[i - sw]);
                            let down_ok = y + 1 < sh && same_surf(zc, z[i + sw]);
                            if up_ok && down_ok {
                                dphi_dy = 0.5 * (phase_at(x, y + 1) - phase_at(x, y - 1));
                            } else if down_ok {
                                dphi_dy = phase_at(x, y + 1) - phi;
                            } else if up_ok {
                                dphi_dy = phi - phase_at(x, y - 1);
                            }
                            let fw = dphi_dx.hypot(dphi_dy).max(0.03);
                            let s = (phi * std::f64::consts::PI).sin();
                            let sharp = (s / (fw * 1.15).max(0.06)).clamp(-1.0, 1.0);
                            let band = 0.5 + 0.5 * (sharp * (1.5 - 0.5 * sharp * sharp));
                            let atten = (-0.5 * (fw * 1.35).powi(2)).exp();
                            let val = 0.5 + (band - 0.5) * atten;
                            let c = 18.0 + val * 228.0;
                            let nv = n.dot(v).clamp(0.0, 1.0);
                            let rim = (1.0 - nv).powi(3);
                            row[3 * x] = c.round().clamp(0.0, 255.0) as u8;
                            row[3 * x + 1] =
                                (c * (1.0 - 0.08 * rim)).round().clamp(0.0, 255.0) as u8;
                            row[3 * x + 2] = (c + 14.0 * rim).round().clamp(0.0, 255.0) as u8;
                        }
                    });
                }
                "curvature" if !dn.is_empty() && !dc.is_empty() => {
                    let lerp_rgb = |a: [f64; 3], b: [f64; 3], t: f64| -> [u8; 3] {
                        let t = t.clamp(0.0, 1.0);
                        std::array::from_fn(|k| {
                            (a[k] + (b[k] - a[k]) * t).round().clamp(0.0, 255.0) as u8
                        })
                    };
                    crate::parallel::rows(&mut img.rgb, sw * 3, |y, row| {
                        for x in 0..sw {
                            let i = y * sw + x;
                            let zc = z[i];
                            if zc == 0.0 {
                                row[3 * x..3 * x + 3].copy_from_slice(&[32, 34, 40]);
                                continue;
                            }
                            if dc[i] >= 2.5 {
                                // Un-beveled razor edge warning (magenta/red)
                                row[3 * x..3 * x + 3].copy_from_slice(&[255, 24, 118]);
                                continue;
                            }
                            let vc = view_vec(x, y);
                            let nc = norm_at(i, vc);
                            let left_ok = x > 0 && same_surf(zc, z[i - 1]);
                            let right_ok = x + 1 < sw && same_surf(zc, z[i + 1]);
                            let div_x = if left_ok && right_ok {
                                let nl = norm_at(i - 1, view_vec(x - 1, y));
                                let nr = norm_at(i + 1, view_vec(x + 1, y));
                                0.5 * (nr.0 - nl.0)
                            } else if right_ok {
                                norm_at(i + 1, view_vec(x + 1, y)).0 - nc.0
                            } else if left_ok {
                                nc.0 - norm_at(i - 1, view_vec(x - 1, y)).0
                            } else {
                                0.0
                            };
                            let up_ok = y > 0 && same_surf(zc, z[i - sw]);
                            let down_ok = y + 1 < sh && same_surf(zc, z[i + sw]);
                            let div_y = if up_ok && down_ok {
                                let nu = norm_at(i - sw, view_vec(x, y - 1));
                                let nd = norm_at(i + sw, view_vec(x, y + 1));
                                0.5 * (nu.1 - nd.1)
                            } else if up_ok {
                                norm_at(i - sw, view_vec(x, y - 1)).1 - nc.1
                            } else if down_ok {
                                nc.1 - norm_at(i + sw, view_vec(x, y + 1)).1
                            } else {
                                0.0
                            };
                            // Concave depth pocket cavity term (z stores 1/cam_z; smaller z = further = valley)
                            let mut z_nb_sum = 0.0f32;
                            let mut z_nb_n = 0;
                            if left_ok {
                                z_nb_sum += z[i - 1].abs();
                                z_nb_n += 1;
                            }
                            if right_ok {
                                z_nb_sum += z[i + 1].abs();
                                z_nb_n += 1;
                            }
                            if up_ok {
                                z_nb_sum += z[i - sw].abs();
                                z_nb_n += 1;
                            }
                            if down_ok {
                                z_nb_sum += z[i + sw].abs();
                                z_nb_n += 1;
                            }
                            let cavity = if z_nb_n >= 2 {
                                let rel = ((zc.abs() - z_nb_sum / z_nb_n as f32)
                                    / zc.abs().max(1e-6))
                                    as f64;
                                (rel * 35.0).clamp(-0.6, 0.2)
                            } else {
                                0.0
                            };
                            let k = ((div_x + div_y) * 1.45 + dc[i] as f64 * 0.85 + cavity)
                                .clamp(-1.0, 1.0);
                            let color = if k.abs() < 0.06 {
                                [128, 128, 128]
                            } else if k > 0.0 {
                                let t = (k - 0.06) / 0.94;
                                if t < 0.55 {
                                    lerp_rgb([128.0, 128.0, 128.0], [245.0, 205.0, 55.0], t / 0.55)
                                } else {
                                    lerp_rgb(
                                        [245.0, 205.0, 55.0],
                                        [255.0, 130.0, 30.0],
                                        (t - 0.55) / 0.45,
                                    )
                                }
                            } else {
                                let t = (-k - 0.06) / 0.94;
                                if t < 0.55 {
                                    lerp_rgb([128.0, 128.0, 128.0], [40.0, 210.0, 225.0], t / 0.55)
                                } else {
                                    lerp_rgb(
                                        [40.0, 210.0, 225.0],
                                        [30.0, 105.0, 245.0],
                                        (t - 0.55) / 0.45,
                                    )
                                }
                            };
                            row[3 * x..3 * x + 3].copy_from_slice(&color);
                        }
                    });
                }
                _ => {}
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn resolve(
        &mut self,
        film: &Film,
        view: View,
        prev_view: Option<View>,
        frame: usize,
        time: f32,
        geometry: &[Geometry],
        style: Style,
        impacts: &[crate::vfx::ImpactInstance],
    ) {
        let ss = film.ss;
        let w = view.w / ss;
        let h = view.h / ss;
        self.resolve_diagnostic_passes(view);
        let depth = if ss == 2 {
            let mut depth = vec![0.; w * h];
            let mut normals = if !self.normals.is_empty() {
                vec![[0; 3]; w * h]
            } else {
                vec![]
            };
            let mut ssr_surf = if !self.ssr_surf.is_empty() {
                vec![[255, 0]; w * h]
            } else {
                vec![]
            };
            let mut albedo = if !self.albedo.is_empty() {
                vec![[0; 3]; w * h]
            } else {
                vec![]
            };
            let mut mask_id = if !self.mask_id.is_empty() {
                vec![0; w * h]
            } else {
                vec![]
            };
            let mut hero_mask = if !self.hero_mask.is_empty() {
                vec![0; w * h]
            } else {
                vec![]
            };
            let mut vfx_cover = if !self.vfx_cover.is_empty() {
                vec![0; w * h]
            } else {
                vec![]
            };
            let samples = |i: usize| {
                let a = 2 * (i / w) * view.w + 2 * (i % w);
                [a, a + 1, a + view.w, a + view.w + 1]
            };
            let closest = |s: [usize; 4]| {
                s.into_iter()
                    .max_by(|&l, &r| self.z[l].abs().total_cmp(&self.z[r].abs()))
                    .unwrap()
            };
            crate::parallel::rows(&mut depth, w, |y, row| {
                for (x, d) in row.iter_mut().enumerate() {
                    *d = self.z[closest(samples(y * w + x))].abs();
                }
            });
            if !normals.is_empty() {
                crate::parallel::rows(&mut normals, w, |y, row| {
                    for (x, n) in row.iter_mut().enumerate() {
                        *n = self.normals[closest(samples(y * w + x))];
                    }
                });
            }
            if !ssr_surf.is_empty() {
                crate::parallel::rows(&mut ssr_surf, w, |y, row| {
                    for (x, s) in row.iter_mut().enumerate() {
                        *s = self.ssr_surf[closest(samples(y * w + x))];
                    }
                });
            }
            if !albedo.is_empty() {
                crate::parallel::rows(&mut albedo, w, |y, row| {
                    for (x, a) in row.iter_mut().enumerate() {
                        *a = self.albedo[closest(samples(y * w + x))];
                    }
                });
            }
            if !mask_id.is_empty() {
                crate::parallel::rows(&mut mask_id, w, |y, row| {
                    for (x, m) in row.iter_mut().enumerate() {
                        *m = self.mask_id[closest(samples(y * w + x))];
                    }
                });
            }
            if !hero_mask.is_empty() {
                crate::parallel::rows(&mut hero_mask, w, |y, row| {
                    for (x, m) in row.iter_mut().enumerate() {
                        *m = self.hero_mask[closest(samples(y * w + x))];
                    }
                });
            }
            if !vfx_cover.is_empty() {
                crate::parallel::rows(&mut vfx_cover, w, |y, row| {
                    for (x, c) in row.iter_mut().enumerate() {
                        let s = samples(y * w + x);
                        *c = ((s.iter().map(|&j| self.vfx_cover[j] as u16).sum::<u16>() + 2) / 4)
                            as u8;
                    }
                });
            }
            for (name, img) in &mut self.images {
                img.w = w;
                img.h = h;
                if name == "rgb" && film.pbr {
                    continue;
                }
                let mut rgb = vec![0; w * h * 3];
                crate::parallel::rows(&mut rgb, w * 3, |y, row| {
                    for x in 0..w {
                        let s = samples(y * w + x);
                        let near = closest(s);
                        for k in 0..3 {
                            row[3 * x + k] = match name.as_str() {
                                "alpha" => {
                                    ((s.iter().map(|&j| img.rgb[j] as u16).sum::<u16>() + 2) / 4)
                                        as u8
                                }
                                "depth" => img.rgb[near],
                                "rgb" | "zebra" | "curvature" => {
                                    ((s.iter().map(|&j| img.rgb[3 * j + k] as u16).sum::<u16>()
                                        + 2)
                                        / 4) as u8
                                }
                                "pose2d" => s.iter().map(|&j| img.rgb[3 * j + k]).max().unwrap(),
                                _ => img.rgb[3 * near + k],
                            };
                        }
                    }
                });
                img.rgb = rgb;
            }
            self.normals = normals;
            self.ssr_surf = ssr_surf;
            self.albedo = albedo;
            self.mask_id = mask_id;
            self.hero_mask = hero_mask;
            self.vfx_cover = vfx_cover;
            if !self.hdr.is_empty() {
                for i in 0..w * h {
                    let [a, b, c, d] = samples(i);
                    self.hdr[i] = std::array::from_fn(|k| {
                        0.25 * (self.hdr[a][k] + self.hdr[b][k] + self.hdr[c][k] + self.hdr[d][k])
                    });
                }
                self.hdr.truncate(w * h);
                self.hdr.shrink_to_fit();
            }
            Some(depth)
        } else {
            for (name, img) in &mut self.images {
                if matches!(name.as_str(), "alpha" | "depth") {
                    img.rgb = img.rgb.iter().flat_map(|v| [*v; 3]).collect();
                }
            }
            None
        };
        if self.has_emitter {
            self.emission = vec![[0.; 3]; w * h];
            for g in geometry
                .iter()
                .filter(|g| g.paint.is_some_and(|m| m.emits(g.mid)))
            {
                self.mesh(
                    g.mesh,
                    &g.mesh.triangles,
                    g.paint,
                    &g.mat_mod,
                    &g.positions,
                    &g.normals,
                    view,
                    style,
                    g.offset,
                    g.winding,
                    g.mid,
                    0.,
                    1.,
                    film,
                    None,
                );
            }
        }
        if let Some(depth) = depth {
            self.z = depth;
        }
        self.add_screen_space_gi(view, film, w, h, ss);
        self.add_screen_space_reflections(view, film, w, h, ss);
        self.add_volumetric_scatter(view, film, w, h, ss);
        self.add_god_rays(view, film, w, h, ss);
        if let Some((_, rgb)) = self.images.iter_mut().find(|(n, _)| n == "rgb") {
            film.post(
                rgb,
                &mut self.hdr,
                &self.z,
                &self.normals,
                &self.mask_id,
                &self.emission,
                crate::film::FilmView {
                    focus: view.focus,
                    focal: view.focal / ss as f64,
                    ortho: view.ortho,
                    key: view.normal(view.key()),
                    exposure: view.lights.map_or(film.exposure, |l| l.exposure),
                    frame,
                    time,
                    cur_cam: Some(camera_basis(&view, ss)),
                    prev_cam: prev_view.map(|pv| camera_basis(&pv, ss)),
                },
            );
            let is_impact_flash =
                Self::apply_impact_frames(rgb, &self.hero_mask, impacts, frame, view, ss);
            self.readability = Some(crate::readability::analyze_frame(
                frame,
                rgb,
                &self.hero_mask,
                &self.vfx_cover,
                &self.z,
                film.backdrop_near_white(),
                is_impact_flash,
            ));
        }
        self.emission = Vec::new();
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_opaque_parallel(
        &mut self,
        geometry: &[Geometry],
        opaque_indices: &[usize],
        view: View,
        style: Style,
        ground: f64,
        radius: f64,
        film: &Film,
        shadow: Option<&Shadow>,
    ) {
        const STRIP_H: usize = 16;
        let w = view.w;
        let h = view.h;
        if w == 0 || h == 0 || opaque_indices.is_empty() {
            return;
        }
        let num_strips = h.div_ceil(STRIP_H);

        struct ClippedTri {
            geom_idx: usize,
            tri_idx: usize,
            proj: [V; 3],
            bary_v: [V; 3],
            face: V,
            basis: Option<(V, V)>,
            emitter: bool,
            alpha_test: bool,
            front: bool,
            clipped_near: bool,
            mask: [u8; 3],
            xmin: usize,
            xmax: usize,
            ymin: usize,
            ymax: usize,
        }

        #[derive(Clone, Copy)]
        struct VisHit {
            slot: u32,
            bar1: f64,
            bar2: f64,
            iz: f64,
        }

        #[derive(Clone, Copy)]
        enum ImgPass {
            RgbLegacy,
            Alpha,
            Mask,
            Depth,
            Normal,
        }

        let mut clipped = Vec::new();
        let mut bins: Vec<Vec<u32>> = vec![Vec::new(); num_strips];
        let edge = |u: V, v: V| u.0 * v.1 - u.1 * v.0;

        for &geom_idx in opaque_indices {
            let g = &geometry[geom_idx];
            let verts = &g.positions;
            let paint = g.paint;
            let mid = g.mid;
            let camera: Vec<_> = verts.iter().map(|&p| view.space(p)).collect();
            let emitter =
                film.occludes() && !self.hdr.is_empty() && paint.is_some_and(|m| m.emits(mid));
            let alpha_test = paint.is_some_and(|m| {
                m.alpha_test(mid) || g.mat_mod.alpha_cutoff.is_some_and(|c| c > 0.0)
            });
            let id = (1 + g.offset + g.mesh.node).wrapping_mul(0x9e3779);
            let mask = [0, 8, 16].map(|s| (id >> s) as u8);

            let near = view.near.max(NEAR);
            for (tri_idx, &tri) in g.tris().iter().enumerate() {
                if g.tris().len() > 1 && tri_idx % 256 == 0 && crate::tick().is_err() {
                    return;
                }
                let [a, b, c] = tri.map(|i| camera[i]);
                if [a, b, c].iter().all(|p| p.2 < near) {
                    continue;
                }
                let input = [
                    Vertex {
                        p: a,
                        bary: V(1., 0., 0.),
                    },
                    Vertex { p: b, bary: V::Y },
                    Vertex {
                        p: c,
                        bary: V(0., 0., 1.),
                    },
                ];
                let mut poly = [input[0]; 4];
                let mut n: usize = 0;
                for i in 0..3 {
                    let l = input[(i + 2) % 3];
                    let r = input[i];
                    if (l.p.2 < near) != (r.p.2 < near) {
                        let t = (near - l.p.2) / (r.p.2 - l.p.2);
                        poly[n] = Vertex {
                            p: l.p.lerp(r.p, t),
                            bary: l.bary.lerp(r.bary, t),
                        };
                        n += 1;
                    }
                    if r.p.2 >= near {
                        poly[n] = r;
                        n += 1;
                    }
                }
                for t in 1..n.saturating_sub(1) {
                    let clip = [poly[0], poly[t], poly[t + 1]];
                    let proj = clip.map(|v| view.project(v.p));
                    let [pa, pb, pc] = proj;
                    let area = edge(pb - pa, pc - pa);
                    if area.abs() < 1e-10 || (!g.mesh.double_sided && area * g.winding >= 0.) {
                        continue;
                    }
                    let (xmin, xmax) = (
                        pa.0.min(pb.0).min(pc.0).floor().max(0.) as usize,
                        pa.0.max(pb.0).max(pc.0).ceil().min(w as f64) as usize,
                    );
                    let (ymin, ymax) = (
                        pa.1.min(pb.1).min(pc.1).floor().max(0.) as usize,
                        pa.1.max(pb.1).max(pc.1).ceil().min(h as f64) as usize,
                    );
                    if xmin >= xmax || ymin >= ymax {
                        continue;
                    }
                    let face = view
                        .normal(
                            (verts[tri[1]] - verts[tri[0]]).cross(verts[tri[2]] - verts[tri[0]]),
                        )
                        .unit()
                        * g.winding;
                    let basis = paint.and_then(|m| m.basis(mid, tri, tri.map(|i| verts[i])));
                    let slot = clipped.len() as u32;
                    let clipped_near = n != 3 || a.2 < near || b.2 < near || c.2 < near;
                    clipped.push(ClippedTri {
                        geom_idx,
                        tri_idx,
                        proj,
                        bary_v: clip.map(|v| v.bary),
                        face,
                        basis,
                        emitter,
                        alpha_test,
                        front: area * g.winding < 0.0,
                        clipped_near,
                        mask,
                        xmin,
                        xmax,
                        ymin,
                        ymax,
                    });
                    let s_lo = ymin / STRIP_H;
                    let s_hi = (ymax - 1) / STRIP_H;
                    for bin in bins.iter_mut().take(s_hi + 1).skip(s_lo) {
                        bin.push(slot);
                    }
                }
            }
        }
        if clipped.is_empty() {
            return;
        }

        let strip_elems = STRIP_H * w;
        let use_hdr = !self.hdr.is_empty();
        let use_normals = !self.normals.is_empty();
        let use_ssr = !self.ssr_surf.is_empty();
        let use_albedo = !self.albedo.is_empty();
        let use_mask_id = !self.mask_id.is_empty();
        let use_hero_mask = !self.hero_mask.is_empty();
        let use_diag_n = !self.diag_n.is_empty();
        let use_diag_curv = !self.diag_curv.is_empty();

        let mut z_bands: Vec<&mut [f32]> = self.z.chunks_mut(strip_elems).collect();
        let mut hdr_bands: Vec<&mut [[f32; 3]]> = if use_hdr {
            self.hdr.chunks_mut(strip_elems).collect()
        } else {
            Vec::new()
        };
        let mut n_bands: Vec<&mut [[i8; 3]]> = if use_normals {
            self.normals.chunks_mut(strip_elems).collect()
        } else {
            Vec::new()
        };
        let mut ssr_bands: Vec<&mut [[u8; 2]]> = if use_ssr {
            self.ssr_surf.chunks_mut(strip_elems).collect()
        } else {
            Vec::new()
        };
        let mut alb_bands: Vec<&mut [[u8; 3]]> = if use_albedo {
            self.albedo.chunks_mut(strip_elems).collect()
        } else {
            Vec::new()
        };
        let mut mask_bands: Vec<&mut [u16]> = if use_mask_id {
            self.mask_id.chunks_mut(strip_elems).collect()
        } else {
            Vec::new()
        };
        let mut hero_bands: Vec<&mut [u8]> = if use_hero_mask {
            self.hero_mask.chunks_mut(strip_elems).collect()
        } else {
            Vec::new()
        };
        let mut diag_n_bands: Vec<&mut [[f32; 3]]> = if use_diag_n {
            self.diag_n.chunks_mut(strip_elems).collect()
        } else {
            Vec::new()
        };
        let mut diag_curv_bands: Vec<&mut [f32]> = if use_diag_curv {
            self.diag_curv.chunks_mut(strip_elems).collect()
        } else {
            Vec::new()
        };

        let mut img_bands: Vec<(ImgPass, Vec<&mut [u8]>)> = Vec::new();
        for (name, img) in &mut self.images {
            let (tag, stride) = match name.as_str() {
                "rgb" if !film.pbr => (ImgPass::RgbLegacy, w * 3),
                "alpha" => (ImgPass::Alpha, w),
                "mask" => (ImgPass::Mask, w * 3),
                "depth" => (ImgPass::Depth, w),
                "normal" => (ImgPass::Normal, w * 3),
                _ => continue,
            };
            img_bands.push((tag, img.rgb.chunks_mut(STRIP_H * stride).collect()));
        }

        struct StripWork<'a> {
            y0: usize,
            rows: usize,
            slots: &'a [u32],
            z: &'a mut [f32],
            hdr: Option<&'a mut [[f32; 3]]>,
            normals: Option<&'a mut [[i8; 3]]>,
            ssr_surf: Option<&'a mut [[u8; 2]]>,
            albedo: Option<&'a mut [[u8; 3]]>,
            mask_id: Option<&'a mut [u16]>,
            hero_mask: Option<&'a mut [u8]>,
            diag_n: Option<&'a mut [[f32; 3]]>,
            diag_curv: Option<&'a mut [f32]>,
            imgs: Vec<(ImgPass, &'a mut [u8])>,
        }

        let mut works = Vec::with_capacity(num_strips);
        for s in (0..num_strips).rev() {
            let mut imgs = Vec::with_capacity(img_bands.len());
            for (tag, chunks) in &mut img_bands {
                if let Some(ch) = chunks.pop() {
                    imgs.push((*tag, ch));
                }
            }
            let z_slice = z_bands.pop().unwrap();
            let rows = z_slice.len() / w;
            let hdr_slice = if use_hdr { hdr_bands.pop() } else { None };
            let n_slice = if use_normals { n_bands.pop() } else { None };
            let ssr_slice = if use_ssr { ssr_bands.pop() } else { None };
            let alb_slice = if use_albedo { alb_bands.pop() } else { None };
            let mask_slice = if use_mask_id { mask_bands.pop() } else { None };
            let hero_slice = if use_hero_mask {
                hero_bands.pop()
            } else {
                None
            };
            let diag_n_slice = if use_diag_n { diag_n_bands.pop() } else { None };
            let diag_curv_slice = if use_diag_curv {
                diag_curv_bands.pop()
            } else {
                None
            };
            if !bins[s].is_empty() {
                works.push(StripWork {
                    y0: s * STRIP_H,
                    rows,
                    slots: &bins[s],
                    z: z_slice,
                    hdr: hdr_slice,
                    normals: n_slice,
                    ssr_surf: ssr_slice,
                    albedo: alb_slice,
                    mask_id: mask_slice,
                    hero_mask: hero_slice,
                    diag_n: diag_n_slice,
                    diag_curv: diag_curv_slice,
                    imgs,
                });
            }
        }
        if works.is_empty() {
            return;
        }

        let env_ref = self.environment.as_ref();
        let local_ref = &self.local;
        let local_shadows_ref = &self.local_shadows;
        let clipped_ref = &clipped;
        let key = view.key();
        let has_emitter = AtomicBool::new(self.has_emitter);

        let run_strip = |mut sw: StripWork<'_>| {
            if crate::system::check_canceled().is_err() {
                return;
            }
            let mut vis = vec![
                VisHit {
                    slot: u32::MAX,
                    bar1: 0.0,
                    bar2: 0.0,
                    iz: 0.0,
                };
                sw.rows * w
            ];

            // Pass 1: Visibility buffer only (zero shading or shadow work on occluded fragments)
            for &slot in sw.slots {
                let ct = &clipped_ref[slot as usize];
                let g = &geometry[ct.geom_idx];
                let tri = g.tris()[ct.tri_idx];
                let depth_bias_m = g.paint.map_or(0.0, |m| m.depth_bias_m(g.mid));
                let [a, b, c] = ct.proj;
                let area = edge(b - a, c - a);
                let ca = c - a;
                let ba = b - a;
                let y0 = ct.ymin.max(sw.y0);
                let y1 = ct.ymax.min(sw.y0 + sw.rows);
                for y in y0..y1 {
                    let row_off = (y - sw.y0) * w;
                    let dy = y as f64 + 0.5 - a.1;
                    for x in ct.xmin..ct.xmax {
                        let d = V(x as f64 + 0.5 - a.0, dy, 0.);
                        let v = edge(d, ca) / area;
                        let q = edge(ba, d) / area;
                        let u = 1. - v - q;
                        if u < 0. || v < 0. || q < 0. {
                            continue;
                        }
                        let depth_v = u * a.2 + v * b.2 + q * c.2;
                        let iz = if depth_bias_m == 0.0 {
                            if view.ortho { 1. / depth_v } else { depth_v }
                        } else {
                            let cam_z = if view.ortho { depth_v } else { 1. / depth_v };
                            1.0 / (cam_z - depth_bias_m).max(NEAR)
                        };
                        let li = row_off + x;
                        let depth = iz as f32;
                        if depth <= sw.z[li].abs() {
                            continue;
                        }
                        let bar = if view.ortho {
                            ct.bary_v[0] * u + ct.bary_v[1] * v + ct.bary_v[2] * q
                        } else {
                            (ct.bary_v[0] * (u * a.2)
                                + ct.bary_v[1] * (v * b.2)
                                + ct.bary_v[2] * (q * c.2))
                                * (1. / depth_v)
                        };
                        if ct.alpha_test
                            && let Some(m) = g.paint
                        {
                            let mut vcol = interp_vcol(g.mesh, tri, bar);
                            if let Some(t) = g.tint {
                                vcol[0] *= t[0];
                                vcol[1] *= t[1];
                                vcol[2] *= t[2];
                            }
                            if !m.opaque_eval(g.mid, tri, bar.1, bar.2, &g.mat_mod, vcol, ct.front)
                            {
                                continue;
                            }
                        }
                        sw.z[li] = depth;
                        vis[li] = VisHit {
                            slot,
                            bar1: bar.1,
                            bar2: bar.2,
                            iz,
                        };
                    }
                }
            }

            // Pass 2: Deferred shading only for final visible pixels in this strip
            let mut strip_emitted = false;
            for (li, hit) in vis.iter().enumerate() {
                if hit.slot == u32::MAX {
                    continue;
                }
                let ct = &clipped_ref[hit.slot as usize];
                let g = &geometry[ct.geom_idx];
                let paint = g.paint;
                let mid = g.mid;
                let verts = &g.positions;
                let ns = &g.normals;
                let tri = g.tris()[ct.tri_idx];
                let bar = V(1. - hit.bar1 - hit.bar2, hit.bar1, hit.bar2);

                let mut normal = if style.shading == "flat" {
                    ct.face
                } else {
                    (ns[tri[0]] * bar.0 + ns[tri[1]] * bar.1 + ns[tri[2]] * bar.2).unit()
                };
                let lit = if normal.2 < 0. { -normal } else { normal };
                let mut ssr_sample = [255_u8, 0_u8];
                let mut albedo_sample = [0_u8; 3];

                let mut vcol = interp_vcol(g.mesh, tri, bar);
                if let Some(t) = g.tint {
                    vcol[0] *= t[0];
                    vcol[1] *= t[1];
                    vcol[2] *= t[2];
                }
                let rgb = if film.pbr {
                    let mut eb = 0.0;
                    let mut surface = if let Some(m) = paint {
                        let Some((s, _, edge_b)) =
                            m.surface_eval(mid, tri, bar.1, bar.2, &g.mat_mod, vcol, ct.front)
                        else {
                            continue;
                        };
                        eb = edge_b;
                        s
                    } else {
                        let mut s = Surface::clay();
                        s.unlit = g.mat_mod.unlit.unwrap_or(false);
                        if let Some(mc) = g.mat_mod.color {
                            s.base = mc;
                        }
                        if let Some(me) = g.mat_mod.emissive {
                            s.emission = me;
                        }
                        for k in 0..3 {
                            s.base[k] *= f64::from(vcol[k]);
                        }
                        s
                    };
                    let p = verts[tri[0]] * bar.0 + verts[tri[1]] * bar.1 + verts[tri[2]] * bar.2;
                    let mut wn = view.world_normal(normal);
                    if let Some((t, b)) = ct.basis {
                        let t = (t - wn * wn.dot(t)).unit();
                        let bt = wn.cross(t);
                        wn = (t * surface.n.0
                            + bt * (bt.dot(b).signum() * surface.n.1)
                            + wn * surface.n.2)
                            .unit();
                        normal = view.normal(wn);
                    }
                    let eye = if view.ortho {
                        view.back
                    } else {
                        (view.eye - p).unit()
                    };
                    if wn.dot(eye) < 0. {
                        wn = -wn;
                    }
                    if film.npr.active() {
                        surface.npr = film.npr;
                    }
                    if paint.is_some_and(|m| m.procedural(mid, p, &mut surface, &mut wn)) {
                        normal = view.normal(wn);
                    }
                    if let Some(m) = paint {
                        m.finalize_surface(mid, &g.mat_mod, vcol, eb, &mut surface);
                    }
                    if let (Some(env), Some(hdr)) = (env_ref, sw.hdr.as_deref_mut()) {
                        hdr[li] = surface.shade(
                            p,
                            wn,
                            eye,
                            key,
                            shadow.map_or(1., |s| s.visibility(p, wn)),
                            style,
                            view.lights,
                            local_ref,
                            local_shadows_ref,
                            env,
                        );
                    }
                    let avg_base = (surface.base[0] + surface.base[1] + surface.base[2]) / 3.0;
                    let f0 = surface.dielectric + (avg_base - surface.dielectric) * surface.metal;
                    ssr_sample = [
                        (surface.rough.clamp(0., 1.) * 255.).round() as u8,
                        (f0.clamp(0., 1.) * 255.).round() as u8,
                    ];
                    albedo_sample = surface.base.map(|c| (c.clamp(0., 1.) * 255.).round() as u8);
                    [0; 3]
                } else if let Some(lights) = view.lights {
                    let wn = view.world_normal(lit);
                    let visibility = shadow.map_or(1., |s| {
                        s.visibility(
                            verts[tri[0]] * bar.0 + verts[tri[1]] * bar.1 + verts[tri[2]] * bar.2,
                            wn,
                        )
                    });
                    let shade = lights
                        .irradiance(
                            wn,
                            visibility,
                            style.shading == "toon" || style.lighting == "toon",
                        )
                        .a();
                    let unlit = g
                        .mat_mod
                        .unlit
                        .unwrap_or_else(|| paint.is_some_and(|m| m.is_unlit(mid)));
                    let color = if let Some(m) = paint {
                        let Some((c, _)) = m.pixel_rgba_eval(
                            mid, tri, bar.1, bar.2, 1., &g.mat_mod, vcol, ct.front,
                        ) else {
                            continue;
                        };
                        c
                    } else {
                        std::array::from_fn(|k| {
                            let base = g.mat_mod.color.map_or([223.0, 211.0, 185.0][k], |mc| {
                                crate::material::encode(mc[k]) * 255.0
                            });
                            (base * f64::from(vcol[k])).round().clamp(0.0, 255.0) as u8
                        })
                    };
                    if unlit {
                        color
                    } else {
                        std::array::from_fn(|k| {
                            (color[k] as f64 * shade[k] * lights.exposure).round() as u8
                        })
                    }
                } else {
                    let mut shade = style.light(lit);
                    if let Some(s) = shadow {
                        let p =
                            verts[tri[0]] * bar.0 + verts[tri[1]] * bar.1 + verts[tri[2]] * bar.2;
                        shade *= 0.3 + 0.7 * s.visibility(p, view.world_normal(lit));
                    }
                    if style.lighting != "legacy" {
                        let h_pos = verts[tri[0]].1 * bar.0
                            + verts[tri[1]].1 * bar.1
                            + verts[tri[2]].1 * bar.2
                            - ground;
                        shade *= 1. - 0.22 * (1. - h_pos / (0.12 * radius)).clamp(0., 1.);
                    }
                    if let Some(m) = paint {
                        let unlit = g.mat_mod.unlit.unwrap_or_else(|| m.is_unlit(mid));
                        let Some((c, _)) = m.pixel_rgba_eval(
                            mid,
                            tri,
                            bar.1,
                            bar.2,
                            if unlit { 1.0 } else { shade.sqrt() },
                            &g.mat_mod,
                            vcol,
                            ct.front,
                        ) else {
                            continue;
                        };
                        if unlit { c } else { m.lit(mid, c, lit.2) }
                    } else {
                        std::array::from_fn(|k| {
                            let base = g.mat_mod.color.map_or([223.0, 211.0, 185.0][k], |mc| {
                                crate::material::encode(mc[k]) * 255.0
                            });
                            (base * f64::from(vcol[k]) * shade)
                                .round()
                                .clamp(0.0, 255.0) as u8
                        })
                    }
                };

                if let Some(ns_buf) = sw.normals.as_deref_mut() {
                    let n = if normal.2 < 0. { -normal } else { normal };
                    ns_buf[li] = n.a().map(|v| (127. * v).round() as i8);
                }
                if let Some(ssr_buf) = sw.ssr_surf.as_deref_mut() {
                    ssr_buf[li] = ssr_sample;
                }
                if let Some(alb_buf) = sw.albedo.as_deref_mut() {
                    alb_buf[li] = albedo_sample;
                }
                if let Some(m_buf) = sw.mask_id.as_deref_mut() {
                    m_buf[li] = (((g.offset + g.mesh.node) % 65534) + 1) as u16;
                }
                if let Some(h_buf) = sw.hero_mask.as_deref_mut() {
                    h_buf[li] = u8::from(g.offset == 0);
                }
                if let Some(dn_buf) = sw.diag_n.as_deref_mut() {
                    let n_f = if normal.2 < 0.0 { -normal } else { normal };
                    dn_buf[li] = [n_f.0 as f32, n_f.1 as f32, n_f.2 as f32];
                }
                if let Some(dc_buf) = sw.diag_curv.as_deref_mut() {
                    let mut cval = if let Some(cv) = g.diag_curv.as_deref() {
                        let c0 = cv[tri[0]].clamp(-1.0, 1.0);
                        let c1 = cv[tri[1]].clamp(-1.0, 1.0);
                        let c2 = cv[tri[2]].clamp(-1.0, 1.0);
                        c0 * bar.0 as f32 + c1 * bar.1 as f32 + c2 * bar.2 as f32
                    } else {
                        0.0
                    };
                    if let Some(rmask) = g.diag_razor.as_deref() {
                        let r = rmask[ct.tri_idx];
                        if r != 0 {
                            let near_razor = if !ct.clipped_near {
                                let px = (li % w) as f64 + 0.5;
                                let py = (sw.y0 + li / w) as f64 + 0.5;
                                let [pa, pb, pc] = ct.proj;
                                let edge_dist = |p: V, q: V| -> f64 {
                                    let len = (q.0 - p.0).hypot(q.1 - p.1).max(1e-4);
                                    ((q.0 - p.0) * (py - p.1) - (q.1 - p.1) * (px - p.0)).abs()
                                        / len
                                };
                                ((r & 1 != 0) && edge_dist(pa, pb) <= 1.8)
                                    || ((r & 2 != 0) && edge_dist(pb, pc) <= 1.8)
                                    || ((r & 4 != 0) && edge_dist(pc, pa) <= 1.8)
                            } else {
                                ((r & 1 != 0) && bar.2 <= 0.08)
                                    || ((r & 2 != 0) && bar.0 <= 0.08)
                                    || ((r & 4 != 0) && bar.1 <= 0.08)
                            };
                            if near_razor {
                                cval = 3.0;
                            }
                        }
                    }
                    dc_buf[li] = cval;
                }
                if ct.emitter {
                    sw.z[li] = -sw.z[li];
                    strip_emitted = true;
                }
                for (tag, buf) in &mut sw.imgs {
                    match tag {
                        ImgPass::RgbLegacy => {
                            buf[li * 3..li * 3 + 3].copy_from_slice(&rgb);
                        }
                        ImgPass::Alpha => buf[li] = 255,
                        ImgPass::Mask => buf[li * 3..li * 3 + 3].copy_from_slice(&ct.mask),
                        ImgPass::Depth => {
                            buf[li] = (255.
                                * ((view.range[1] - 1. / hit.iz) / (view.range[1] - view.range[0]))
                                    .clamp(0., 1.))
                            .round() as u8;
                        }
                        ImgPass::Normal => {
                            let enc = normal.a().map(|n| ((n * 0.5 + 0.5) * 255.).round() as u8);
                            buf[li * 3..li * 3 + 3].copy_from_slice(&enc);
                        }
                    }
                }
            }
            if strip_emitted {
                has_emitter.store(true, Ordering::Relaxed);
            }
        };

        let permits = crate::parallel::take_extra_permits(works.len().saturating_sub(1));
        if permits.is_empty() {
            for sw in works {
                run_strip(sw);
            }
        } else {
            let queue = &Mutex::new(works.into_iter());
            let has_em = &has_emitter;
            std::thread::scope(|scope| {
                let mut handles = Vec::with_capacity(permits.len());
                for (worker_idx, permit) in permits.into_iter().enumerate() {
                    let ctx = crate::system::worker_context();
                    handles.push(scope.spawn(move || {
                        let _permit = permit;
                        ctx.run(|| {
                            while !crate::parallel::should_yield_worker(worker_idx) {
                                let next = {
                                    let mut guard = queue.lock().unwrap();
                                    guard.next()
                                };
                                let Some(sw) = next else {
                                    break;
                                };
                                run_strip(sw);
                            }
                        });
                    }));
                }
                while let Some(sw) = {
                    let mut guard = queue.lock().unwrap();
                    guard.next()
                } {
                    run_strip(sw);
                }
                for h in handles {
                    let _ = h.join();
                }
            });
            let _ = has_em;
        }
        if has_emitter.load(Ordering::Relaxed) {
            self.has_emitter = true;
        }
    }

    fn pose(&mut self, actor: &Actor, world: &crate::model::World, place: M, view: View) {
        let Some((_, im)) = self.images.iter_mut().find(|(n, _)| n == "pose2d") else {
            return;
        };
        let pos = |i: usize| view.space(place.pt(world[i].1));
        for &(i, parent) in &actor.skeleton {
            let p = pos(i);
            if p.2 < NEAR {
                continue;
            }
            let a = view.project(p);
            if let Some(parent) = parent {
                let q = pos(parent);
                if q.2 >= NEAR {
                    let b = view.project(q);
                    im.line((a.0, a.1), (b.0, b.1), [80, 200, 255])
                }
            }
            for dx in -1..=1 {
                for dy in -1..=1 {
                    im.put(
                        (a.0.round() as i32).saturating_add(dx),
                        (a.1.round() as i32).saturating_add(dy),
                        [255, 230, 110],
                    )
                }
            }
        }
    }
}
struct Geometry<'a> {
    mesh: &'a crate::model::Mesh,
    filtered_tris: Option<&'a [[usize; 3]]>,
    paint: Option<&'a Materials>,
    mat_mod: crate::material::FrameMatMod,
    tint: Option<[f32; 3]>,
    positions: std::borrow::Cow<'a, [V]>,
    normals: Vec<V>,
    diag_curv: Option<std::borrow::Cow<'a, [f32]>>,
    diag_razor: Option<std::borrow::Cow<'a, [u8]>>,
    mid: usize,
    offset: usize,
    winding: f64,
    is_env: bool,
}
impl<'a> Geometry<'a> {
    fn tris(&self) -> &[[usize; 3]] {
        self.filtered_tris.unwrap_or(&self.mesh.triangles)
    }
}
#[allow(clippy::too_many_arguments)]
fn draw(
    frame: &mut Frame,
    geometry: &[Geometry],
    view: View,
    style: Style,
    film: &Film,
    center: V,
    radius: f64,
    ground: f64,
) {
    let mut local_shadows =
        if film.pbr && !frame.hdr.is_empty() && frame.local.iter().any(|l| l.cast_shadows()) {
            frame
                .local
                .iter()
                .map(|l| {
                    l.cast_shadows().then(|| {
                        LocalShadow::new(l.pos(), l.dir(), l.range(), l.cone(), l.shadow_size())
                    })
                })
                .collect()
        } else {
            Vec::new()
        };
    let mut shadows = (film.shadow > 0).then(|| {
        Shadow::new(
            film.shadow,
            view.key(),
            geometry.iter().flat_map(|g| g.positions.iter().copied()),
            view.shadow_region(),
        )
    });

    {
        enum ShadowTask<'a> {
            Dir(&'a mut Shadow),
            Local(&'a mut crate::shadow::PerspectiveShadow),
        }
        let mut tasks = Vec::new();
        if let Some(dir_map) = shadows.as_mut() {
            tasks.push(ShadowTask::Dir(dir_map));
        }
        for map in local_shadows.iter_mut().flatten() {
            for face in map.faces_mut() {
                tasks.push(ShadowTask::Local(face));
            }
        }
        let run_task = |task: ShadowTask<'_>| match task {
            ShadowTask::Dir(map) => {
                for g in geometry {
                    if g.paint.is_some_and(|p| p.is_blend(g.mid)) || g.mat_mod.opacity < 1.0 {
                        continue;
                    }
                    map.caster(&g.positions, g.tris(), g.paint, g.mid);
                }
            }
            ShadowTask::Local(face) => {
                for g in geometry {
                    if g.paint.is_some_and(|p| p.is_blend(g.mid) || p.emits(g.mid))
                        || g.mat_mod.opacity < 1.0
                    {
                        continue;
                    }
                    face.caster(&g.positions, g.tris(), g.paint, g.mid);
                }
            }
        };
        if tasks.len() <= 1 {
            for t in tasks {
                run_task(t);
            }
        } else {
            let permits = crate::parallel::take_extra_permits(tasks.len().saturating_sub(1));
            if permits.is_empty() {
                for t in tasks {
                    run_task(t);
                }
            } else {
                let queue = &Mutex::new(tasks.into_iter());
                std::thread::scope(|scope| {
                    let mut handles = Vec::with_capacity(permits.len());
                    for (worker_idx, permit) in permits.into_iter().enumerate() {
                        let ctx = crate::system::worker_context();
                        handles.push(scope.spawn(move || {
                            let _permit = permit;
                            ctx.run(|| {
                                while !crate::parallel::should_yield_worker(worker_idx) {
                                    let next = {
                                        let mut guard = queue.lock().unwrap();
                                        guard.next()
                                    };
                                    let Some(t) = next else {
                                        break;
                                    };
                                    run_task(t);
                                }
                            });
                        }));
                    }
                    while let Some(t) = {
                        let mut guard = queue.lock().unwrap();
                        guard.next()
                    } {
                        run_task(t);
                    }
                    for h in handles {
                        let _ = h.join();
                    }
                });
            }
        }
    }
    frame.local_shadows = local_shadows;

    if film.floor {
        let y = film.floor_y.unwrap_or_else(|| {
            let min_y = geometry
                .iter()
                .filter(|g| !g.is_env)
                .flat_map(|g| g.positions.iter())
                .map(|p| p.1)
                .fold(f64::INFINITY, f64::min);
            if min_y.is_finite() { min_y } else { ground }
        });
        frame.floor(view, style, center, radius, y, shadows.as_ref(), film)
    }

    let mut opaque_indices = Vec::with_capacity(geometry.len());
    let mut blended = Vec::new();
    let mut blended_camera: Vec<Option<Vec<V>>> = vec![None; geometry.len()];
    for (index, g) in geometry.iter().enumerate() {
        if g.paint.is_some_and(|p| p.is_blend(g.mid)) || g.mat_mod.opacity < 1.0 {
            let depth_bias_m = g.paint.map_or(0.0, |p| p.depth_bias_m(g.mid));
            let cam_verts: Vec<V> = g
                .positions
                .iter()
                .map(|&p| {
                    let mut c = view.space(p);
                    c.2 = (c.2 - depth_bias_m).max(NEAR);
                    c
                })
                .collect();
            for (k, tri) in g.tris().iter().enumerate() {
                let depth = tri.iter().map(|&i| cam_verts[i].2).sum::<f64>();
                blended.push((depth, index, k));
            }
            blended_camera[index] = Some(g.positions.iter().map(|&p| view.space(p)).collect());
        } else {
            opaque_indices.push(index);
        }
    }
    frame.draw_opaque_parallel(
        geometry,
        &opaque_indices,
        view,
        style,
        ground,
        radius,
        film,
        shadows.as_ref(),
    );

    blended.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    for (i, (_, index, k)) in blended.into_iter().enumerate() {
        if i % 256 == 0 && crate::tick().is_err() {
            return;
        }
        let g = &geometry[index];
        let cam_verts = blended_camera[index].as_deref().unwrap();
        frame.mesh_with_camera(
            g.mesh,
            &g.tris()[k..=k],
            g.paint,
            &g.mat_mod,
            &g.positions,
            &g.normals,
            view,
            style,
            g.offset,
            g.winding,
            g.mid,
            ground,
            radius,
            film,
            shadows.as_ref(),
            cam_verts,
        );
    }
}
#[allow(clippy::too_many_arguments)]
pub(crate) fn panel_pass(
    m: &Model,
    points: &[Vec<V>],
    cam: &crate::render_types::Camera,
    paint: Option<&Materials>,
    world: &crate::model::World,
    style: Style,
    film: &Film,
    frame_index: usize,
    pass: &str,
) -> Image {
    let radius = points
        .iter()
        .flatten()
        .map(|p| (*p - cam.center).len())
        .fold(0.01, f64::max);
    let focus = radius * 3.;
    let view = View {
        target: cam.center,
        shake: V::default(),
        fov: 0.,
        lights: None,
        eye: cam.center + cam.back * focus,
        right: cam.r,
        up: cam.u,
        back: cam.back,
        focal: cam.ppm * film.ss as f64,
        w: cam.w * film.ss,
        h: cam.h * film.ss,
        range: [focus - radius, focus + radius],
        focus,
        ortho: true,
        near: NEAR,
    };
    let mut frame = Frame::new(&[pass.to_owned()], view.w, view.h, film);
    if pass == "rgb" {
        frame.prepare_environment(view, style, film, 0.0);
    }
    let diag = (!frame.diag_curv.is_empty())
        .then(|| crate::mesh_qa::vertex_curvature_markers(m, world, 35.0));
    let geometry: Vec<_> = m
        .meshes
        .iter()
        .enumerate()
        .map(|(mid, mesh)| Geometry {
            mesh,
            filtered_tris: None,
            paint: if pass == "rgb" { paint } else { None },
            mat_mod: crate::material::FrameMatMod::default(),
            tint: None,
            positions: std::borrow::Cow::Borrowed(&points[mid]),
            normals: mesh
                .skin_normals(world)
                .into_iter()
                .map(|n| view.normal(n))
                .collect(),
            diag_curv: diag
                .as_ref()
                .map(|(c, _)| std::borrow::Cow::Borrowed(c[mid].as_slice())),
            diag_razor: diag
                .as_ref()
                .map(|(_, r)| std::borrow::Cow::Borrowed(r[mid].as_slice())),
            mid,
            offset: 0,
            winding: mesh.winding(world),
            is_env: false,
        })
        .collect();
    let ground = points
        .iter()
        .flatten()
        .map(|p| p.1)
        .fold(f64::INFINITY, f64::min);
    draw(
        &mut frame, &geometry, view, style, film, cam.center, radius, ground,
    );
    frame.resolve(film, view, None, frame_index, 0.0, &geometry, style, &[]);
    frame.images.pop().unwrap().1
}

pub(crate) fn view_from_camera_spec(
    m: &Model,
    world: &crate::model::World,
    cam_spec: &J,
    w: usize,
    h: usize,
    view_name: &str,
    lo: V,
    hi: V,
) -> R<View> {
    let center = lo.lerp(hi, 0.5);
    let extent = hi - lo;
    let radius = (hi - center).len().max(0.01);
    let subj = SubjectFrame::from_actor(m, world, crate::math::Tr::default().mat(), lo, hi, None);
    let cam = if *cam_spec != J::Null {
        cam_spec.clone()
    } else {
        let (yaw, pitch) = match view_name {
            "right" | "side" => (90.0, 0.0),
            "left" => (-90.0, 0.0),
            "back" => (180.0, 0.0),
            "top" => (0.0, 89.0),
            "three_quarter" | "q45" | "game" => (35.0, 18.0),
            _ => (0.0, 0.0),
        };
        let scale_h = (extent.1.max(extent.0).max(extent.2)) * 1.25;
        obj([
            ("projection", st("ortho")),
            ("yaw_deg", J::Num(yaw)),
            ("pitch_deg", J::Num(pitch)),
            ("ortho_scale", J::Num(scale_h.max(0.05))),
            ("distance", J::Num(radius * 4.0)),
            ("target", nums(center.a())),
        ])
    };
    let wrapper = obj([("camera", cam)]);
    evaluate_camera(&wrapper, 0.0, 30.0, &subj, V::default(), w, h)
}

pub(crate) struct DiagBuffers {
    pub mask: Vec<u8>,
    pub normals: Vec<[f32; 3]>,
    pub curvature: Vec<f32>,
}

pub(crate) fn render_diagnostic_buffers(
    m: &Model,
    world: &crate::model::World,
    view: View,
    center: V,
    radius: f64,
) -> R<DiagBuffers> {
    let film = Film::new(&obj([("quality", st("fast"))]), view.w, view.h)?;
    let style = Style::from(&J::Null, true);
    let mut frame = Frame::new(&["curvature".to_owned()], view.w, view.h, &film);
    let (curv, razor) = crate::mesh_qa::vertex_curvature_markers(m, world, 35.0);
    let geometry: Vec<_> = m
        .meshes
        .iter()
        .enumerate()
        .map(|(mid, mesh)| Geometry {
            mesh,
            filtered_tris: None,
            paint: None,
            mat_mod: crate::material::FrameMatMod::default(),
            tint: None,
            positions: std::borrow::Cow::Owned(mesh.skin(world)),
            normals: mesh
                .skin_normals(world)
                .into_iter()
                .map(|n| view.normal(n))
                .collect(),
            diag_curv: Some(std::borrow::Cow::Borrowed(curv[mid].as_slice())),
            diag_razor: Some(std::borrow::Cow::Borrowed(razor[mid].as_slice())),
            mid,
            offset: 0,
            winding: mesh.winding(world),
            is_env: false,
        })
        .collect();
    let ground = geometry
        .iter()
        .flat_map(|g| g.positions.iter())
        .map(|p| p.1)
        .fold(f64::INFINITY, f64::min);
    draw(
        &mut frame, &geometry, view, style, &film, center, radius, ground,
    );
    let mask = frame.z.iter().map(|&zv| u8::from(zv != 0.0)).collect();
    Ok(DiagBuffers {
        mask,
        normals: frame.diag_n,
        curvature: frame.diag_curv,
    })
}

fn views_of<'a>(
    actors: &'a [Actor],
    specs: &[&'a J],
    labels: &[String],
) -> Vec<crate::shot_world::ActorView<'a>> {
    actors
        .iter()
        .zip(specs)
        .zip(labels)
        .map(|((a, spec), label)| crate::shot_world::ActorView {
            model: &a.model,
            timeline: &a.timeline,
            spec,
            label: label.clone(),
        })
        .collect()
}
pub fn batch_path(j: &J, folder: &Path, id: &str) -> PathBuf {
    if j["frame"] != J::Null {
        folder.join("sheets").join(format!("{id}.png"))
    } else if j["format"].s().ok() == Some("png_seq") {
        folder.join("sheets").join(id)
    } else {
        folder.join("video").join(format!("{id}.mp4"))
    }
}
fn path(out: &Path, name: &str, i: usize) -> R<PathBuf> {
    Ok(if i == 0 {
        out.into()
    } else {
        out.with_file_name(format!(
            "{}_{}.{}",
            out.file_stem().ok_or("invalid output")?.to_string_lossy(),
            name,
            out.extension()
                .ok_or("missing output extension")?
                .to_string_lossy()
        ))
    })
}
pub fn products(out: &Path, j: &J, result: &J) -> R<Vec<PathBuf>> {
    let mut paths = vec![];
    if j["frame"] == J::Null && j["format"].s().ok() == Some("png_seq") {
        let start = j["start_frame"].opt_u(0)?;
        for f in start..start + result["frames"].u()? {
            for pass in result["passes"].items()? {
                paths.push(out.join(format!("{}_{f:04}.png", pass.s()?)))
            }
        }
    } else {
        for (i, n) in result["passes"].items()?.iter().enumerate() {
            paths.push(path(out, n.s()?, i)?)
        }
    }
    for field in ["camera_track", "light_track", "state_out", "events_out"] {
        if let Ok(p) = result[field].s() {
            paths.push(PathBuf::from(p));
        }
    }
    Ok(paths)
}
struct Movie {
    child: Child,
    out: Option<Output>,
}
impl Drop for Movie {
    fn drop(&mut self) {
        drop(self.child.stdin.take());
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Movie {
    fn open(p: &Path, j: &J, w: usize, h: usize, fps: f64, audio: bool, codec: &[&str]) -> R<Self> {
        let out = Output::new(p)?;
        let mut cmd = Command::new("ffmpeg");
        cmd.args([
            "-nostdin",
            "-v",
            "error",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "-s",
            &format!("{w}x{h}"),
            "-r",
            &fps.to_string(),
            "-i",
            "pipe:0",
        ]);
        if audio && let Ok(file) = j["audio"].s() {
            cmd.args([
                "-itsoffset",
                &j["audio_offset_s"].opt_f(0.)?.to_string(),
                "-i",
                file,
                "-map",
                "0:v",
                "-map",
                "1:a:0",
                "-af",
                "apad",
                "-shortest",
                "-c:a",
                "aac",
            ]);
        } else {
            cmd.arg("-an");
        }
        cmd.args(["-filter_threads", "1", "-c:v"]).args(codec);
        if codec[0] == "libx264" {
            cmd.args(["-tune", "zerolatency"]);
        }
        let child = cmd
            .args(["-threads", "1", "-pix_fmt", "yuv420p", "-f", "mp4", "-y"])
            .arg(&out.tmp)
            .stdin(Stdio::piped())
            .spawn()?;
        let movie = Self {
            child,
            out: Some(out),
        };
        crate::system::encoder(&movie.child)?;
        Ok(movie)
    }
}
pub fn dimensions(j: &J) -> R<(usize, usize)> {
    let s = j["size"].opt_u(512)?;
    let w = j["width"].opt_u(s)?;
    let h = j["height"].opt_u(s)?;
    if !(1..=8192).contains(&w) || !(1..=8192).contains(&h) {
        return fail("shot dimensions out of range");
    }
    crate::render_types::dimensions(w, h)?;
    Ok((w, h))
}
fn prepare_ext_anchors(
    j: &J,
    specs: &[&J],
    labels: &[String],
    fps: f64,
) -> R<(Vec<Option<crate::ext::WorldTransformFn>>, Option<f64>)> {
    let mut anchored: Vec<Option<crate::ext::WorldTransformFn>> = vec![None; labels.len()];
    let mut flight_ms = None;
    for (dst, spec) in anchored.iter_mut().zip(specs) {
        if spec["flight_6dof"] != J::Null {
            let (anchor, ms) = crate::ext::flight_anchor(&spec["flight_6dof"])?;
            *dst = Some(anchor);
            *flight_ms.get_or_insert(0.0) += ms;
        }
    }
    if let Some(reg) = crate::ext::current() {
        for hook in reg.physics_hooks() {
            let hook_anchors = hook.prepare_actor_anchors(j, specs, labels, fps)?;
            for (dst, src) in anchored.iter_mut().zip(hook_anchors) {
                if src.is_some() {
                    *dst = src;
                }
            }
        }
    }
    Ok((anchored, flight_ms))
}

pub fn execute(j: &J, load: impl Fn(&Path) -> R<Arc<Model>>) -> R<J> {
    // extension scene synthesis runs before anything reads terrain/instances/actors
    let synthesized = crate::ext::synthesize_scene(j)?;
    let j = synthesized.as_ref().unwrap_or(j);
    let j = crate::film::apply_look_preset(j)?;
    let j = j.as_ref();
    let inherited = crate::shot_world::inherit_job(j)?;
    let (j, state_in) = match &inherited {
        Some((job, state)) => (job, Some(state)),
        None => (j, None),
    };
    let (w, h) = dimensions(j)?;
    let names: Vec<String> = if j["passes"] == J::Null {
        vec!["rgb".into()]
    } else {
        j["passes"]
            .items()?
            .iter()
            .map(|v| Ok(v.s()?.to_owned()))
            .collect::<R<_>>()?
    };
    if names.iter().any(|n| {
        !matches!(
            n.as_str(),
            "rgb" | "alpha" | "depth" | "mask" | "normal" | "pose2d" | "zebra" | "curvature"
        )
    }) {
        return fail("unknown shot pass");
    }
    if names
        .iter()
        .collect::<std::collections::BTreeSet<_>>()
        .len()
        != names.len()
    {
        return fail("shot needs distinct passes");
    }
    let zero = names.is_empty();
    let camera_keys = j["camera_keys"].list()?;
    let complete =
        |key: &J| key["target"] != J::Null && (key["pos"] != J::Null || key["distance"] != J::Null);
    let has_rig = j["camera"]["shot_size"] != J::Null
        || j["camera"]["orbit_arc"] != J::Null
        || j["camera"]["dolly_zoom"] != J::Null
        || camera_keys.iter().any(|k| k["shot_size"] != J::Null);
    let fp_cfg = camera::FirstPersonConfig::parse(j)?;
    let explicit_camera = !fp_cfg.active
        && !has_rig
        && j["framing_qa"] != J::Bool(true)
        && (complete(&j["camera"])
            || (!camera_keys.is_empty() && camera_keys.iter().all(complete)))
        && std::iter::once(&j["camera"]).chain(camera_keys).all(|k| {
            k["projection"].s().ok() != Some("ortho")
                || k["ortho_scale"] != J::Null
                || j["camera"]["ortho_scale"] != J::Null
        });
    let mut film = if zero {
        Film::new(j, 1, 1)?
    } else {
        Film::new(j, w, h)?
    };
    let terrain_cfg = crate::environment::TerrainConfig::parse(&j["terrain"])?;
    if terrain_cfg.is_some() && j["floor"] == J::Null {
        film.floor = false;
    }
    let sw = w * film.ss;
    let sh = h * film.ss;
    let mut render_names = names.clone();
    if film.transparent && !names.iter().any(|n| n == "alpha") {
        render_names.push("alpha".into())
    }
    let fps = crate::tracks::rate(&j["fps"], 30.)?;
    let mem_limit = crate::system::mem_budget_bytes();
    let mut glyph_budget = mem_limit;
    let chapters = j["chapters"]
        .list()?
        .iter()
        .map(|j| crate::text::Chapter::new(j, &mut glyph_budget))
        .collect::<R<Vec<_>>>()?;
    let mut actors = vec![];
    let mut actor_shell_cfgs: Vec<Option<crate::shell::ShellDynamicsConfig>> = vec![];
    let parse_wind3 = |v: &J, d: [f32; 3]| -> R<[f32; 3]> {
        if *v == J::Null {
            Ok(d)
        } else {
            let n = v.numbers::<3>()?;
            Ok([n[0] as f32, n[1] as f32, n[2] as f32])
        }
    };
    let shot_wind = parse_wind3(&j["wind"], [0.0; 3])?;
    let shot_shell_dyn = crate::shell::parse_shell_dynamics(&j["shell_dynamics"], None, shot_wind)?;
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    let mut texture_budget = (mem_limit / 4).max(64 << 20);
    let mut budget = mem_limit - glyph_budget
        + if zero {
            0
        } else {
            film.working_bytes(w, h, &render_names)
        };
    let specs: Vec<&J> = std::iter::once(j)
        .filter(|j| j["model"] != J::Null || j["mesh_sequence"] != J::Null)
        .chain(j["actors"].list()?)
        .collect();
    let labels: Vec<String> = specs
        .iter()
        .enumerate()
        .map(|(i, a)| a["label"].s().map_or_else(|_| i.to_string(), str::to_owned))
        .collect();
    let (mut anchored, flight_solve_ms) = prepare_ext_anchors(j, &specs, &labels, fps)?;
    let all_anchored = anchored.iter().all(Option::is_some);
    for (ai, a) in specs.iter().copied().enumerate() {
        let sequence = if a["mesh_sequence"] != J::Null {
            let ms = &a["mesh_sequence"];
            let paths = expand_mesh_sequence(ms)?;
            let seq_fps = if ms["fps"] != J::Null {
                crate::tracks::rate(&ms["fps"], fps)?
            } else {
                fps
            };
            let offset_frame = ms["offset_frame"].opt_f(0.0)?.round() as i64;
            let mode = match ms["mode"].s().unwrap_or("hide") {
                "hide" => SeqMode::Hide,
                "clamp" => SeqMode::Clamp,
                "loop" => SeqMode::Loop,
                other => return fail(&format!("unknown mesh_sequence mode '{other}'")),
            };
            let need_mat_uv = a["material_keys"] != J::Null;
            let mut frames = Vec::with_capacity(paths.len());
            for (fi, p) in paths.iter().enumerate() {
                let sm = if zero && explicit_camera && fi > 0 {
                    continue;
                } else if zero && explicit_camera {
                    Arc::new(Model::rig(p)?)
                } else {
                    load(p)?
                };
                budget += sm.footprint();
                if budget > mem_limit {
                    return fail("mesh_sequence exceeds working memory estimate");
                }
                let sp = if !zero && j["appearance"].s().unwrap_or("material") == "material" {
                    let mat = Materials::load_budget_opts(
                        &sm,
                        j,
                        texture_budget.min(mem_limit - budget),
                        need_mat_uv,
                    )?;
                    texture_budget = texture_budget.saturating_sub(mat.texture_bytes());
                    budget += mat.footprint();
                    if budget > mem_limit {
                        return fail("mesh_sequence textures exceed working memory estimate");
                    }
                    Some(mat)
                } else {
                    None
                };
                frames.push((sm, sp));
            }
            Some(MeshSequenceData {
                frames,
                fps: seq_fps,
                offset_frame,
                mode,
            })
        } else {
            None
        };
        let has_explicit_model = a["model"] != J::Null;
        let model = if has_explicit_model {
            let src = Path::new(a["model"].s()?);
            let m = if zero && explicit_camera {
                Arc::new(Model::rig(src)?)
            } else {
                load(src)?
            };
            budget += m.footprint() + m.meshes.iter().map(|m| m.verts.len() * 96).sum::<usize>();
            if budget > mem_limit {
                return fail("shot exceeds working memory estimate");
            }
            m
        } else {
            sequence.as_ref().unwrap().frames[0].0.clone()
        };
        let mut timeline =
            crate::shot_beats::Timeline::with_loader(a, &model, &mut |p: &Path| load(p))?;
        timeline.set_fps(&model, fps);
        let is_anchored = anchored[ai].is_some();
        if let Some(anchor) = anchored[ai].take() {
            timeline.anchor_to(anchor);
        }
        if a["inherit_state"] == J::Bool(true) {
            let state = state_in.ok_or("actors[].inherit_state requires initial_state")?;
            let (root, yaw, ground) = crate::shot_world::inherit_actor(state, &labels[ai], ai)?;
            timeline.inherit(&model, root, yaw, ground);
        }
        let physics = crate::physics::Physics::new(a, &model)?;
        let mat_keys = crate::material::MaterialKeys::parse(a, &model)?;
        let paint = if has_explicit_model
            && !zero
            && j["appearance"].s().unwrap_or("material") == "material"
        {
            let material = Materials::load_budget_opts(
                &model,
                j,
                texture_budget.min(mem_limit - budget),
                !mat_keys.is_empty(),
            )?;
            texture_budget = texture_budget.saturating_sub(material.texture_bytes());
            Some(material)
        } else {
            None
        };
        budget += paint.as_ref().map_or(0, |p| {
            p.footprint()
                + model
                    .meshes
                    .iter()
                    .enumerate()
                    .filter(|(id, _)| p.is_blend(*id) || mat_keys.may_blend(*id))
                    .map(|(_, m)| m.triangles.len() * std::mem::size_of::<(f64, usize, usize)>())
                    .sum::<usize>()
        });
        if budget > mem_limit {
            return fail("shot textures exceed working memory estimate");
        }
        if !(zero && explicit_camera) && (!is_anchored || all_anchored) {
            if let Some(ref seq) = sequence {
                for (sm, _) in &seq.frames {
                    let world = sm.world(&sm.rest);
                    for mesh in &sm.meshes {
                        for p in mesh.skin(&world) {
                            timeline.bounds(p, &mut lo, &mut hi);
                        }
                    }
                }
            } else {
                let world = model.world(&model.rest);
                for mesh in &model.meshes {
                    for p in mesh.skin(&world) {
                        timeline.bounds(p, &mut lo, &mut hi);
                    }
                }
            }
        } else if zero && explicit_camera {
            lo = [0.; 3];
            hi = [0.; 3];
        }
        let mut joints = std::collections::BTreeSet::new();
        if names.iter().any(|n| n == "pose2d") {
            for skin in model.doc["skins"].list()? {
                for j in skin["joints"].items()? {
                    let i = j.u()?;
                    if i >= model.names.len() {
                        return fail("invalid skeleton joint");
                    }
                    joints.insert(i);
                }
            }
        }
        let skeleton = joints
            .iter()
            .map(|&i| {
                (
                    i,
                    std::iter::successors(model.parent[i], |p| model.parent[*p])
                        .find(|p| joints.contains(p)),
                )
            })
            .collect();
        let actor_wind = parse_wind3(&a["wind"], shot_wind)?;
        let actor_shell_dyn = crate::shell::parse_shell_dynamics(
            &a["shell_dynamics"],
            Some(shot_shell_dyn),
            actor_wind,
        )?;
        let raw_shell_meta = crate::shell::parse_shell_asset_meta(&model);
        let shell_meta = if actor_shell_dyn.enabled {
            raw_shell_meta
        } else {
            None
        };
        actor_shell_cfgs.push(shell_meta.map(|_| actor_shell_dyn));
        actors.push(Actor {
            skeleton,
            source: a["model"].s().ok().map(std::path::PathBuf::from),
            model,
            timeline,
            physics,
            snapshots: vec![],
            paint,
            mat_keys,
            sequence,
            shell_meta,
            shell_states: vec![],
            fp_hide_mesh: vec![],
            fp_filtered_tris: vec![],
        });
    }
    if !lo[0].is_finite() {
        return fail("shot requires drawable actors");
    }
    let center = V::from(lo).lerp(hi.into(), 0.5);
    let radius = (V::from(hi) - center).len().max(0.01);
    let terrain_sun_dir = film
        .atmosphere
        .map_or([-0.55f32, 0.45, -0.70], |a| a.sun_dir);
    let terrain_built = terrain_cfg
        .as_ref()
        .map(|t| crate::environment::build_terrain_mesh(t, [center.0, center.2], terrain_sun_dir));
    let instance_groups = if !zero {
        crate::environment::parse_instance_groups(
            j,
            terrain_cfg.as_ref(),
            [center.0, center.2],
            &mut |p| load(p),
            mem_limit,
            &mut budget,
            &mut texture_budget,
        )?
    } else {
        Vec::new()
    };
    let mut env_far = terrain_cfg.map_or(0.0f64, |t| t.radius * 1.45);
    for ig in &instance_groups {
        let sx = f64::from(ig.crown_center_ext[3]) * 2.0 + 50.0;
        for it in &ig.items {
            let dx = f64::from(it.mat[12]) - center.0;
            let dz = f64::from(it.mat[14]) - center.2;
            env_far = env_far.max((dx * dx + dz * dz).sqrt() + sx);
        }
    }
    let duration = actors
        .iter()
        .map(|a| a.timeline.duration())
        .fold(0., f64::max);
    let clock = crate::vfx::Clock::from_job(j)?;
    let duration = clock.duration_checked(duration)?;
    let has_ramp = clock.has_speed_ramp();
    let single = j["frame"].u().ok();
    let start = single.unwrap_or(j["start_frame"].opt_u(0)?);
    let end = single.unwrap_or(j["end_frame"].opt_u((duration * fps).ceil() as usize)?);
    if end < start || end - start > 36000 {
        return fail("invalid shot frame range");
    }
    // World continuity: IK goals, proximity triggers and trigger-driven gaze (pre-render, CPU/GPU shared).
    let fx_models: Vec<&Model> = actors.iter().map(|a| a.model.as_ref()).collect();
    let mut world_fx = crate::shot_world::WorldFx::parse(j, labels.clone(), &fx_models)?;
    drop(fx_models);
    let sim_times: Vec<f64> = (0..=end + 1).map(|f| clock.at(f as f64 / fps)).collect();
    if specs.iter().any(|a| a["ik_targets"] != J::Null) {
        let goals = crate::shot_world::ik_goals(&views_of(&actors, &specs, &labels), &sim_times)?;
        for (a, g) in actors.iter_mut().zip(goals) {
            a.timeline.post.fps = fps;
            a.timeline.post.iks = g;
        }
    }
    if !world_fx.triggers.is_empty() {
        let seeds = state_in.map_or(J::Null, |s| s["triggers"].clone());
        let actors_ref = &actors;
        let clock_ref = &clock;
        world_fx.run(end, fps, &seeds, |trig, f| {
            let a = &actors_ref[trig.actor];
            let (world, place) = a.timeline.at(&a.model, clock_ref.at(f as f64 / fps));
            let bone = trig
                .bone
                .as_deref()
                .map(|b| a.model.id(b))
                .transpose()?
                .or(a.timeline.root());
            Ok(place.pt(bone.map_or(trig.offset, |b| world[b].pt(trig.offset))))
        })?;
    }
    if specs.iter().any(|a| a["look_at"] != J::Null) {
        let looks = crate::shot_world::look_goals(
            &views_of(&actors, &specs, &labels),
            &sim_times,
            &world_fx,
            |ti| match world_fx.fire(ti) {
                None => None,
                Some(None) => Some(f64::NEG_INFINITY),
                Some(Some(f)) => Some(clock.at(f as f64 / fps)),
            },
        )?;
        for (a, l) in actors.iter_mut().zip(looks) {
            if l.is_some() {
                a.timeline.post.fps = fps;
                a.timeline.post.look = l;
            }
        }
    }
    let motion_reports =
        crate::shot_world::reports(&views_of(&actors, &specs, &labels), start, end, fps, &clock);
    let out = Path::new(j["output"].s().unwrap_or(""));
    let seq = !zero && single.is_none() && j["format"].s().ok() == Some("png_seq");
    let video = !zero && single.is_none() && !seq;
    if video && film.transparent {
        return fail("transparent background requires PNG output");
    }
    for a in actors.iter().filter(|a| a.physics.active()) {
        budget = budget.saturating_add(a.physics.snapshot_bytes().saturating_mul(end - start + 1));
    }
    if budget > mem_limit {
        return fail("physics snapshots exceed working memory estimate");
    }
    let video_limit = mem_limit.saturating_add(40 << 20).max(320 << 20);
    if video && budget + names.len() * (w * h * 12 + (12 << 20)) > video_limit {
        return fail("video encoder working set exceeds budget; use png_seq or reduce dimensions");
    }
    if video && (w % 2 != 0 || h % 2 != 0) {
        return fail("MP4 needs even dimensions");
    }
    if !video && !zero && j["audio"] != J::Null {
        return fail("audio requires MP4");
    }
    let new_dir = seq && !out.exists();
    let paths = if seq {
        vec![]
    } else {
        names
            .iter()
            .enumerate()
            .map(|(i, n)| path(out, n, i))
            .collect::<R<Vec<_>>>()?
    };
    if paths.iter().any(|p| p.exists()) {
        return fail("shot output already exists");
    }
    let requested_renderer = j["renderer"]
        .s()
        .ok()
        .unwrap_or_else(|| crate::system::default_renderer());
    let renderer_mode = crate::gpu::parse_renderer_mode(requested_renderer)?;
    let mut renderer_fallback: Option<String> = None;
    let has_diag_pass = names.iter().any(|n| n == "zebra" || n == "curvature");
    let needs_gpu_custom_shader = actors.iter().any(|a| {
        a.paint.as_ref().is_some_and(|p| p.has_custom_shaders())
            || a.sequence.as_ref().is_some_and(|s| {
                s.frames
                    .iter()
                    .any(|(_, sp)| sp.as_ref().is_some_and(|p| p.has_custom_shaders()))
            })
    });
    // auto waits for a busy GPU only when the scene cannot render on CPU
    let needs_gpu = needs_gpu_custom_shader || actors.iter().any(|a| a.shell_meta.is_some());
    let mut _gpu_lease: Option<crate::gpu::GpuLease> = None;
    let gpu_caps: Option<crate::gpu::GpuCaps> = if zero {
        None
    } else if has_diag_pass {
        if !matches!(renderer_mode, crate::gpu::RendererMode::Cpu) {
            renderer_fallback =
                Some("diagnostic passes (zebra/curvature) routed to deterministic CPU path".into());
        }
        None
    } else {
        match renderer_mode {
            crate::gpu::RendererMode::Cpu => None,
            crate::gpu::RendererMode::Auto => {
                let lease = if needs_gpu {
                    Some(crate::gpu::lease_gpu())
                } else {
                    crate::gpu::try_lease_gpu()
                };
                match lease.map(|l| (l, crate::gpu::probe())) {
                    None => {
                        renderer_fallback = Some("GPU busy with another shot".into());
                        None
                    }
                    Some((lease, Ok(caps))) => {
                        if sw.max(sh) > caps.max_tex_size {
                            renderer_fallback = Some(format!(
                                "render size {sw}x{sh} exceeds GPU max texture size {}",
                                caps.max_tex_size
                            ));
                            None
                        } else {
                            _gpu_lease = Some(lease);
                            Some(caps)
                        }
                    }
                    Some((_, Err(reason))) => {
                        renderer_fallback = Some(reason);
                        None
                    }
                }
            }
            crate::gpu::RendererMode::Gpu => {
                _gpu_lease = Some(crate::gpu::lease_gpu());
                let caps = crate::gpu::probe().map_err(
                    |e| -> Box<dyn std::error::Error + Send + Sync> {
                        format!("GPU renderer unavailable: {e}").into()
                    },
                )?;
                if sw.max(sh) > caps.max_tex_size {
                    return fail(&format!(
                        "render size {sw}x{sh} exceeds GPU max texture size {}",
                        caps.max_tex_size
                    ));
                }
                Some(caps)
            }
        }
    };
    let use_gpu = gpu_caps.is_some();
    if !zero && !use_gpu && actors.iter().any(|a| a.shell_meta.is_some()) {
        let msg = "dynamic shell rendering requires GPU renderer (--renderer gpu|auto)";
        renderer_fallback = Some(match renderer_fallback {
            Some(prev) => format!("{prev}; {msg}"),
            None => msg.into(),
        });
    }
    if needs_gpu_custom_shader && !use_gpu {
        return fail(
            "custom_shader requires GPU renderer (set renderer: \"gpu\" or \"auto\" with an OpenGL 3.3+ GPU)",
        );
    }
    if use_gpu {
        crate::system::mark_gpu_active();
    }
    let codec = if video {
        crate::render_types::codec(j["codec"].s().unwrap_or("h264"))?
    } else {
        &[if zero { "none" } else { "png" }]
    };
    let tracking = &j["follow_actor"];
    let actor_index = tracking.u().ok().unwrap_or(tracking["actor"].opt_u(0)?);
    let tracked = actors
        .get(actor_index)
        .ok_or("invalid follow_actor index")?;
    let bone = tracking["bone"]
        .s()
        .or_else(|_| j["follow_bone"].s())
        .ok()
        .map(|n| tracked.model.id(n))
        .transpose()?;
    let following = *tracking != J::Null || bone.is_some();
    let legacy = bone.is_some() && *tracking == J::Null && j["follow_damping_s"] == J::Null;
    let damping = tracking["damping_s"].opt_f(j["follow_damping_s"].opt_f(0.15)?)?;
    if damping < 0. {
        return fail("negative follow damping");
    }
    let alpha = if damping == 0. {
        1.
    } else {
        -(-1. / (fps * damping)).exp_m1()
    };
    let mut axes = [true; 3];
    if tracking["axes"] != J::Null {
        let values = tracking["axes"].items()?;
        if values.len() != 3 {
            return fail("follow_actor axes needs three booleans");
        }
        for (a, v) in axes.iter_mut().zip(values) {
            *a = v.flag()?;
        }
    }
    let offset = if tracking["offset"] == J::Null {
        V::default()
    } else {
        tracking["offset"].numbers::<3>()?.into()
    };
    let has_chase = tracking["chase_offset"] != J::Null;
    let chase_offset: V = if has_chase {
        tracking["chase_offset"].numbers::<3>()?.into()
    } else {
        V::default()
    };
    let chase_look_offset: V = if tracking["look_offset"] != J::Null {
        tracking["look_offset"].numbers::<3>()?.into()
    } else {
        V::default()
    };
    let chase_frame = tracking["chase_frame"].s().unwrap_or("heading");
    if has_chase && !matches!(chase_frame, "world" | "heading" | "body") {
        return fail("follow_actor.chase_frame must be 'world', 'heading', or 'body'");
    }
    let spring_hz = tracking["spring_hz"].opt_f(3.5)?;
    let spring_zeta = tracking["spring_zeta"].opt_f(0.95)?;
    let chase_fov = tracking["fov_deg"].opt_f(32.0)?;
    if !(0.1..=30.0).contains(&spring_hz)
        || !(0.1..=3.0).contains(&spring_zeta)
        || !(1.0..179.0).contains(&chase_fov)
    {
        return fail("invalid follow_actor spring_hz, spring_zeta, or fov_deg");
    }
    let resolve_bone = |actor: usize, name: Option<&str>| -> R<Option<usize>> {
        let a = actors.get(actor).ok_or("attachment actor out of range")?;
        name.map(|n| a.model.id(n)).transpose()
    };
    let dof = &j["dof"];
    let focus = if dof["focus_actor"] != J::Null || dof["focus_bone"] != J::Null {
        let id = dof["focus_actor"].opt_u(0)?;
        Some((id, resolve_bone(id, dof["focus_bone"].s().ok())?))
    } else {
        None
    };
    let mut remaining = mem_limit - budget;
    let sample_world = |actor: usize, bone: Option<usize>, offset: V, sim_t: f64| -> V {
        let Some(a) = actors.get(actor) else {
            return offset;
        };
        let (world, place) = a.timeline.at(&a.model, sim_t);
        place.pt(bone.map_or(offset, |b| world[b].pt(offset)))
    };
    let auto_bones = |actor: usize| -> Vec<usize> {
        let Some(a) = actors.get(actor) else {
            return Vec::new();
        };
        let feet: Vec<usize> = a
            .model
            .names
            .iter()
            .enumerate()
            .filter(|(_, n)| {
                let l = n.to_ascii_lowercase();
                l.contains("ankle")
                    || l.contains("foot")
                    || l.contains("paw")
                    || l.contains("toe")
                    || l.contains("heel")
            })
            .map(|(i, _)| i)
            .collect();
        if !feet.is_empty() {
            return feet;
        }
        a.model
            .names
            .iter()
            .enumerate()
            .filter(|(_, n)| {
                let l = n.to_ascii_lowercase();
                l.contains("hand") || l.contains("wrist")
            })
            .map(|(i, _)| i)
            .collect()
    };
    let fluid_cfgs = crate::fluid2d::FluidSystem::parse(j, &resolve_bone)?;
    let fluid_system = if fluid_cfgs.is_empty() {
        crate::fluid2d::FluidSystem::empty()
    } else {
        crate::fluid2d::FluidSystem::simulate(
            fluid_cfgs,
            start,
            end,
            fps,
            &clock,
            &mut remaining,
            sample_world,
        )?
    };
    let mut effects = crate::vfx::Effects::new(
        j,
        start,
        end,
        fps,
        &clock,
        &mut remaining,
        resolve_bone,
        sample_world,
        auto_bones,
    )?;
    if video && mem_limit - remaining + names.len() * (w * h * 12 + (12 << 20)) > video_limit {
        return fail("VFX and encoder exceed working memory estimate");
    }
    for (id, a) in actors.iter_mut().enumerate() {
        let mut requests = (0..effects.points.len())
            .filter(|&i| effects.points[i].actor == id)
            .collect::<Vec<_>>();
        requests.sort_unstable_by(|&i, &j| effects.points[i].t.total_cmp(&effects.points[j].t));
        let active = a.physics.active();
        if active {
            a.snapshots.reserve_exact(end - start + 1)
        }
        let mut next = requests.into_iter().peekable();
        let mut frame = if active { Some(start) } else { None };
        let mut tick = 0usize;
        while frame.is_some() || next.peek().is_some() {
            crate::tick()?;
            let ft = frame.map_or(f64::INFINITY, |f| {
                if has_ramp {
                    clock.at(f as f64 / fps)
                } else {
                    f as f64 / fps
                }
            });
            let pt = next.peek().map_or(f64::INFINITY, |&i| effects.points[i].t);
            let t = ft.min(pt);
            let actor_time = if has_ramp { t } else { clock.at(t) };
            if active {
                let last = (actor_time * 120. + 1e-10).floor() as usize;
                while tick <= last {
                    crate::tick()?;
                    let time = tick as f64 * crate::physics::DT;
                    let (world, place) = a.timeline.at(&a.model, time);
                    a.physics.advance(time, &world, place);
                    tick += 1;
                }
            }
            if pt == t {
                let (mut world, place) = a.timeline.at(&a.model, actor_time);
                if active {
                    a.physics.pose(&a.physics.snapshot(), &mut world, place);
                }
                while let Some(&i) = next.peek() {
                    let req = &mut effects.points[i];
                    if req.t != t {
                        break;
                    }
                    req.pos = place.pt(req.bone.map_or(req.offset, |b| world[b].pt(req.offset)));
                    next.next();
                }
            }
            if ft == t {
                a.snapshots.push(a.physics.snapshot());
                frame = frame.filter(|&f| f < end).map(|f| f + 1);
            }
        }
    }
    if !zero && actors.iter().any(|a| a.shell_meta.is_some()) {
        let frame_times: Vec<f64> = (start..=end).map(|f| f as f64 / fps).collect();
        for (a, dyn_cfg_opt) in actors.iter_mut().zip(actor_shell_cfgs.iter()) {
            let (Some(meta), Some(dyn_cfg)) = (a.shell_meta, dyn_cfg_opt) else {
                continue;
            };
            let clock_ref = &clock;
            a.shell_states = crate::shell::simulate_shell_dynamics(
                &a.model,
                &meta,
                dyn_cfg,
                |t| {
                    let (world, place) = a.timeline.at(&a.model, clock_ref.at(t));
                    if let Some(fm) = a.model.meshes.first() {
                        place.mul(world[fm.node])
                    } else {
                        place
                    }
                },
                &frame_times,
            );
        }
    }
    effects.simulate(start, end, fps, &clock)?;
    let keys = j["light_keys"].list()?;
    for field in ["camera_keys", "light_keys"] {
        let mut previous = None;
        for key in j[field].list()? {
            let frame = key["frame"].u()?;
            if previous.is_some_and(|p| p >= frame) {
                return fail(&format!("{field} frames must increase"));
            }
            previous = Some(frame);
        }
    }
    let space = j["track_space"].s().unwrap_or("gltf");
    let unity = match space {
        "unity" => true,
        "gltf" => false,
        _ => return fail("track_space must be gltf or unity"),
    };
    let mut tracks = Vec::new();
    for (field, name) in [
        ("camera_out", "camera_track"),
        ("light_track_out", "light_track"),
    ] {
        if let Ok(p) = j[field].s() {
            let mut file = Output::new(Path::new(p))?;
            write!(file.file, "{{\"space\":\"{space}\",\"fps\":{fps},")?;
            if field == "camera_out" {
                write!(file.file, "\"width\":{w},\"height\":{h},")?;
            }
            write!(file.file, "\"frames\":[")?;
            tracks.push((name, file));
        }
    }
    let subj_idx = j["camera"]["subject_actor"].opt_u(0)?;
    if subj_idx >= actors.len() {
        return fail("camera.subject_actor out of range");
    }
    let fp_rig_info = if fp_cfg.active || fp_cfg.show_gizmo || !fp_cfg.hide_meshes.is_empty() {
        let (fp_bone, fp_is_eye) = camera::resolve_fp_bone(&actors[subj_idx].model, &fp_cfg)?;
        let (def_fwd, def_up) = camera::fp_default_local_axes(&actors[subj_idx].model, fp_bone);
        if fp_cfg.active || !fp_cfg.hide_meshes.is_empty() {
            let (hide_m, filt_t) = camera::compute_fp_cull_masks(
                &actors[subj_idx].model,
                fp_bone,
                fp_cfg.cull_self_head,
                &fp_cfg.hide_meshes,
            );
            actors[subj_idx].fp_hide_mesh = hide_m;
            actors[subj_idx].fp_filtered_tris = filt_t;
        }
        Some((fp_bone, fp_is_eye, def_fwd, def_up))
    } else {
        None
    };
    let style = Style::from(j, true);
    let local = LocalLights::parse(j)?;
    let resolved_lights = |f: usize| {
        let mut poses = std::collections::BTreeMap::new();
        let mut lights = local.resolve(f, |index, bone| {
            let actor = actors.get(index).ok_or("light attach_actor out of range")?;
            let (world, place) = poses
                .entry(index)
                .or_insert_with(|| actor.timeline.at(&actor.model, clock.at(f as f64 / fps)));
            if let Some(bone) = bone {
                let id = actor.model.id(bone)?;
                Ok(place.mul(world[id]))
            } else {
                Ok(*place)
            }
        })?;
        world_fx.apply_lights(f, &mut lights);
        R::Ok(lights)
    };
    let mut world_outputs = vec![];
    let mut world_result = obj([]);
    if !world_fx.triggers.is_empty() {
        world_result["events"] = world_fx.events_json();
    }
    if let Ok(p) = j["events_out"].s() {
        let mut file = Output::new(Path::new(p))?;
        let doc = obj([("fps", J::Num(fps)), ("events", world_fx.events_json())]);
        file.file.write_all(doc.dump().as_bytes())?;
        file.file.flush()?;
        world_result["events_out"] = st(&file.path.to_string_lossy());
        world_outputs.push(file.into_sealed());
    }
    if let Ok(p) = j["state_out"].s() {
        let paints: Vec<Option<&Materials>> = actors.iter().map(|a| a.paint.as_ref()).collect();
        let snap = crate::shot_world::snapshot(
            &views_of(&actors, &specs, &labels),
            &world_fx,
            &paints,
            &resolved_lights(end)?,
            end,
            fps,
            clock.at(end as f64 / fps),
        );
        let mut file = Output::new(Path::new(p))?;
        file.file.write_all(snap.dump().as_bytes())?;
        file.file.flush()?;
        world_result["state_out"] = st(&file.path.to_string_lossy());
        world_outputs.push(file.into_sealed());
    }
    let mut views = Vec::with_capacity(end - start + 1);
    let mut fp_views: Vec<Option<View>> = Vec::with_capacity(end - start + 1);
    let mut qa_samples = Vec::with_capacity(end - start + 1);
    let mut prev_dir: Option<V> = None;
    let lo_v = V::from(lo);
    let hi_v = V::from(hi);
    let sh_idx_opt = if j["camera"]["shoulder_actor"] != J::Null {
        let idx = j["camera"]["shoulder_actor"].u()?;
        if idx >= actors.len() {
            return fail("camera.shoulder_actor out of range");
        }
        Some(idx)
    } else if actors.len() > 1 && subj_idx == 0 {
        Some(1)
    } else if actors.len() > 1 {
        Some(0)
    } else {
        None
    };
    let mut fov_range = [f64::INFINITY, f64::NEG_INFINITY];
    let tracked = &actors[actor_index];
    let position = |f: usize| {
        let (world, place) = tracked
            .timeline
            .at(&tracked.model, clock.at(f as f64 / fps));
        place.pt(bone.map_or(V::default(), |id| world[id].1))
    };
    let origin = if following { position(0) } else { V::default() };
    let follow_reference = if *tracking != J::Null {
        camera(j, 0.0, center, radius, V::default(), sw, sh)?.target
    } else {
        origin
    };
    let mut damped = origin;
    let chase_desired = |f: usize| -> (V, V) {
        let (world, place) = tracked
            .timeline
            .at(&tracked.model, clock.at(f as f64 / fps));
        let anchor = place.pt(bone.map_or(V::default(), |id| world[id].1));
        let q_actor = bone.map_or_else(|| place.decomp().q, |id| place.mul(world[id]).decomp().q);
        let rot_vec = |v: V| -> V {
            match chase_frame {
                "world" => v,
                "body" => q_actor.rot(v),
                _ => {
                    let f_w = q_actor.rot(V(0.0, 0.0, -1.0));
                    let f_xz = V(f_w.0, 0.0, f_w.2);
                    let fwd = if f_xz.len() > 1e-4 {
                        f_xz.unit()
                    } else {
                        V(0.0, 0.0, -1.0)
                    };
                    let right = fwd.cross(V::Y).unit();
                    right * v.0 + V::Y * v.1 + (-fwd) * v.2
                }
            }
        };
        (
            anchor + rot_vec(chase_offset),
            anchor + rot_vec(chase_look_offset),
        )
    };
    let (init_eye, init_tgt) = if has_chase {
        chase_desired(0)
    } else {
        (V::default(), V::default())
    };
    let mut eye_spring = crate::physics::Spring {
        u: init_eye,
        du: V::default(),
    };
    let mut tgt_spring = crate::physics::Spring {
        u: init_tgt,
        du: V::default(),
    };
    for f in (if following && !legacy { 0 } else { start })..=end {
        crate::system::check_canceled()?;
        let eval_f = if has_ramp {
            clock.at(f as f64 / fps) * fps
        } else {
            f as f64
        };
        let alpha_f = if has_ramp && f > 0 {
            let dt_sim = (clock.at(f as f64 / fps) - clock.at((f - 1) as f64 / fps)).max(0.0);
            if damping == 0. {
                1.
            } else {
                -(-dt_sim / damping).exp_m1()
            }
        } else {
            alpha
        };
        let follow = if has_chase {
            if f > 0 {
                let (d_eye, d_tgt) = chase_desired(f);
                let dt_sim = if has_ramp {
                    (clock.at(f as f64 / fps) - clock.at((f - 1) as f64 / fps)).max(0.0)
                } else {
                    1.0 / fps
                };
                let steps = (dt_sim / crate::physics::DT).ceil().max(1.0) as usize;
                for _ in 0..steps {
                    eye_spring.drive(d_eye, V::default(), spring_hz, spring_zeta, 0.0);
                    tgt_spring.drive(d_tgt, V::default(), spring_hz * 1.15, spring_zeta, 0.0);
                }
            }
            V::default()
        } else if legacy {
            (position(f.saturating_sub(1)) + position(f) * 2. + position(f.saturating_add(1)))
                * 0.25
                - origin
        } else if following {
            damped = damped.lerp(position(f), alpha_f);
            let delta = (damped - follow_reference).a();
            V::from(std::array::from_fn(|k| if axes[k] { delta[k] } else { 0. })) + offset
        } else {
            V::default()
        };
        if f < start {
            continue;
        }
        let sim_t_fp = clock.at(f as f64 / fps);
        let fp_view_opt = if let Some((fp_bone, fp_is_eye, def_fwd, def_up)) = fp_rig_info {
            let a_subj = &actors[subj_idx];
            let (mut ws_fp, ps_fp) = a_subj.timeline.at(&a_subj.model, sim_t_fp);
            if let Some(state) = a_subj.snapshots.get(f - start) {
                a_subj.physics.pose(state, &mut ws_fp, ps_fp);
            }
            Some(camera::evaluate_first_person(
                &ws_fp,
                ps_fp,
                fp_bone,
                fp_is_eye,
                &fp_cfg,
                def_fwd,
                def_up,
                radius,
                sw,
                sh,
            )?)
        } else {
            None
        };
        let mut view = if fp_cfg.active {
            fp_view_opt.unwrap()
        } else if has_chase {
            camera::look_at(eye_spring.u, tgt_spring.u, V::Y, chase_fov, radius, sw, sh)?
        } else if !explicit_camera {
            let sim_t = sim_t_fp;
            let (ws, ps) = actors[subj_idx].timeline.at(&actors[subj_idx].model, sim_t);
            let sec = if let Some(s_idx) = sh_idx_opt {
                let (w_sh, p_sh) = actors[s_idx].timeline.at(&actors[s_idx].model, sim_t);
                let sb_sh =
                    SubjectFrame::from_actor(&actors[s_idx].model, &w_sh, p_sh, lo_v, hi_v, None);
                let r_s = V::Y.cross(sb_sh.forward).unit();
                let sp = sb_sh.chest + r_s * (0.16 * (hi_v.1 - lo_v.1).max(0.25));
                let sb_tgt =
                    SubjectFrame::from_actor(&actors[subj_idx].model, &ws, ps, lo_v, hi_v, None);
                Some((sp, sb_tgt.head))
            } else {
                None
            };
            let subj = SubjectFrame::from_actor(&actors[subj_idx].model, &ws, ps, lo_v, hi_v, sec);
            evaluate_camera(j, eval_f, fps, &subj, follow, sw, sh)?
        } else {
            camera(j, eval_f, center, radius, follow, sw, sh)?
        };
        let step_cut = camera_keys
            .iter()
            .any(|k| k["frame"].u().ok() == Some(f) && k["curve"].s().ok() == Some("step"))
            || camera_keys.windows(2).any(|kw| {
                kw[0]["curve"].s().ok() == Some("step") && kw[1]["frame"].u().ok() == Some(f)
            });
        let cur_dir = (view.target - view.eye).unit();
        let angle_cut = prev_dir.is_some_and(|pd| pd.dot(cur_dir).clamp(-1.0, 1.0).acos() > 0.61);
        prev_dir = Some(cur_dir);
        qa_samples.push(crate::framing::FrameCameraSample {
            frame: f,
            view,
            cut_before: f > start && (step_cut || angle_cut),
        });

        if let Some((id, bone)) = focus {
            let a = &actors[id];
            let (mut world, place) = a.timeline.at(&a.model, clock.at(f as f64 / fps));
            if let Some(state) = a.snapshots.get(f - start) {
                a.physics.pose(state, &mut world, place);
            }
            view.focus = view
                .space(place.pt(bone.map_or(V::default(), |id| world[id].1)))
                .2
                .max(NEAR);
        }
        let light_f = if has_ramp { eval_f.round() as usize } else { f };
        let mut rig =
            Lights::preset(style, film.exposure, view.basis(), film.pbr).evaluate(keys, light_f)?;
        if keys.is_empty()
            && let Some(atmo) = film.atmosphere
        {
            rig.dir[0] = V(
                f64::from(atmo.sun_dir[0]),
                f64::from(atmo.sun_dir[1]),
                f64::from(atmo.sun_dir[2]),
            )
            .unit();
            rig.color[0] = V(
                f64::from(atmo.sun_color[0]),
                f64::from(atmo.sun_color[1]),
                f64::from(atmo.sun_color[2]),
            );
            rig.intensity[0] = 2.4;
            view.lights = Some(rig);
        } else if !keys.is_empty() {
            view.lights = Some(rig);
        }
        for (name, file) in &mut tracks {
            let time = f as f64 / fps;
            let row = if *name == "camera_track" {
                view.track(f, time, unity)
            } else {
                let mut row = light_track(rig, f, time, unity);
                LocalLights::write_track(&resolved_lights(f)?, &mut row, unity);
                row
            };
            write!(
                file.file,
                "{}{}",
                if f == start { "" } else { "," },
                row.dump()
            )?;
        }
        fov_range = [fov_range[0].min(view.fov), fov_range[1].max(view.fov)];
        if env_far > 0.0 {
            view.range[1] = view.range[1].max(env_far);
        }
        views.push(view);
        fp_views.push(fp_view_opt);
    }
    let mut track_result = obj([]);
    let mut staged_tracks = vec![];
    for (name, mut file) in tracks {
        write!(file.file, "]}}")?;
        track_result[name] = st(&file.path.to_string_lossy());
        file.file.flush()?;
        staged_tracks.push(file.into_sealed());
    }
    staged_tracks.extend(world_outputs);
    if j["camera_out"] != J::Null {
        track_result["camera_summary"] = obj([
            ("start_pos", nums(track_vec(views[0].eye, unity).a())),
            (
                "end_pos",
                nums(track_vec(views.last().unwrap().eye, unity).a()),
            ),
            ("fov_range", nums(fov_range)),
        ]);
    }
    let jsonl = j["probe_json"].s().ok().map(frame_probe::FrameProbe::open).transpose()?;
    let allow: Vec<String> = j["intent_allow"].items().map(|c| c.iter().filter_map(|c| c.s().ok()).map(String::from).collect()).unwrap_or_default();
    // The response probe judges the first frame only: one verdict per shot keeps the response small.
    let first_probe = std::sync::OnceLock::new();
    let mut movies = vec![];
    if video {
        for (i, p) in paths.iter().enumerate() {
            movies.push(Movie::open(p, j, w, h, fps, i == 0, codec)?)
        }
    }
    if seq {
        fs::create_dir_all(out)?;
    }
    let mut files = vec![];
    let mut publish_s = 0.;
    let png_write_us = std::sync::atomic::AtomicU64::new(0);
    let mut readabilities = Vec::new();
    let mut ext_passes: Vec<Arc<dyn crate::ext::PreparedRenderShot>> = Vec::new();
    let mut ext_physics_hooks = Vec::new();
    if let Some(reg) = crate::ext::current() {
        for hook in reg.render_hooks() {
            if let Some(prepared) = hook.prepare_shot(j)? {
                if hook.requires_gpu(j) && !use_gpu && !zero {
                    return fail(&hook.gpu_required_error());
                }
                ext_passes.push(Arc::from(prepared));
            }
        }
        for hook in reg.physics_hooks() {
            ext_physics_hooks.push(hook.clone());
        }
    }
    // full-res body, reduced-res volumetrics; "auto" halves them at 720p and above
    let volumetric_scale = match &j["volumetric_scale"] {
        J::Null => 1.0,
        v if v.s().ok() == Some("auto") => if w * h >= 1280 * 720 { 0.5 } else { 1.0 },
        v => match v.f()? {
            s if (0.25..=1.0).contains(&s) => s as f32,
            _ => return fail("volumetric_scale must be in 0.25..=1.0 or \"auto\""),
        },
    };
    let render = (|| -> R<()> {
        let mut pending = Vec::new();
        let count = end - start + 1;
        if !zero && use_gpu {
            let (mut setup, static_map) = build_gpu_shot_setup(
                w,
                h,
                sw,
                sh,
                video,
                seq,
                &render_names,
                &film,
                style,
                &actors,
                terrain_built.as_ref(),
                &instance_groups,
                &effects,
                center,
                radius,
                lo[1],
                &ext_passes,
            );
            setup.volumetric_scale = volumetric_scale;
            let dynamic_meshes: Vec<Vec<bool>> =
                (0..actors.len()).map(|ai| world_fx.dynamic(ai)).collect();
            let mut session = crate::gpu::GpuSession::start(setup)?;
            let frame_workspace = 1usize;
            let completed = std::sync::Mutex::new(0usize);
            let mut flush_gpu_output = |gpu_out: crate::gpu::GpuFrameOutput,
                                        pose2d: Option<Image>|
             -> R<()> {
                let gpu_out = gpu_out.unpack();
                let out_frame = gpu_out.frame;
                let time = out_frame as f64 / fps;
                if gpu_out.is_impact_flash || !gpu_out.hero_mask.is_empty() {
                    let has_rgb_img = gpu_out
                        .images
                        .iter()
                        .find(|(n, _)| n == "rgb")
                        .map(|(_, im)| im);
                    if let Some(rgb_im) = has_rgb_img {
                        readabilities.push(crate::readability::analyze_frame(
                            out_frame,
                            rgb_im,
                            &gpu_out.hero_mask,
                            &gpu_out.vfx_cover,
                            &gpu_out.z_nonzero,
                            film.backdrop_near_white(),
                            gpu_out.is_impact_flash,
                        ));
                    }
                }
                if out_frame == start
                    && let Some((_, rgb_im)) = gpu_out.images.iter().find(|(n, _)| n == "rgb")
                {
                    let _ = first_probe.set(frame_probe::report(rgb_im, &gpu_out.hero_mask, &gpu_out.z_nonzero, &allow));
                }
                let mut map: std::collections::BTreeMap<String, Image> =
                    gpu_out.images.into_iter().collect();
                if let Some(p2d) = pose2d {
                    map.insert("pose2d".into(), p2d);
                }
                let mut ordered_imgs: Vec<(String, Image)> = render_names
                    .iter()
                    .filter_map(|n| map.remove(n).map(|im| (n.clone(), im)))
                    .collect();
                if fp_cfg.show_gizmo
                    && let Some(idx) = out_frame.checked_sub(start)
                    && let Some(Some(fp_v)) = fp_views.get(idx)
                    && let Some(third_v) = views.get(idx)
                {
                    let ss_inv = 1.0 / film.ss.max(1) as f64;
                    let out_third = View {
                        focal: third_v.focal * ss_inv,
                        w,
                        h,
                        ..*third_v
                    };
                    for (name, image) in &mut ordered_imgs {
                        if name == "rgb" {
                            camera::draw_fp_camera_gizmo(
                                image,
                                out_third,
                                *fp_v,
                                fp_cfg.gizmo_frustum_len,
                                fp_cfg.gizmo_gaze_len,
                            );
                        }
                    }
                }
                if !chapters.is_empty() {
                    for (name, image) in &mut ordered_imgs {
                        if name == "rgb" || (film.transparent && name == "alpha") {
                            for chapter in &chapters {
                                chapter.paint(image, time, name == "alpha");
                            }
                        }
                    }
                }
                let alpha = if film.transparent {
                    ordered_imgs
                        .iter()
                        .find(|(n, _)| n == "alpha")
                        .map(|(_, im)| im)
                } else {
                    None
                };
                if let (Some(pr), Some((_, image))) = (&jsonl, ordered_imgs.iter().find(|(n, _)| n == "rgb")) {
                    pr.record(out_frame, image)?;
                }
                if seq {
                    let begin = std::time::Instant::now();
                    for (name, image) in ordered_imgs.iter().take(names.len()) {
                        let p = out.join(format!("{name}_{out_frame:04}.png"));
                        pending.push(
                            image
                                .staged(&p, alpha.filter(|_| name == "rgb"))?
                                .seal_buffered()?,
                        );
                    }
                    png_write_us.fetch_add(
                        begin.elapsed().as_micros() as u64,
                        std::sync::atomic::Ordering::Relaxed,
                    );
                } else {
                    let mut still_passes = Vec::new();
                    for (idx_p, (name, image)) in ordered_imgs.iter().take(names.len()).enumerate()
                    {
                        if video {
                            movies[idx_p]
                                .child
                                .stdin
                                .as_mut()
                                .ok_or("encoder closed")?
                                .write_all(&image.rgb)?
                        } else {
                            let output =
                                image.staged(&paths[idx_p], alpha.filter(|_| name == "rgb"))?;
                            if single.is_some() && names.len() > 1 {
                                still_passes.push(output);
                            } else {
                                pending.push(output.seal()?);
                            }
                        }
                    }
                    if !still_passes.is_empty() {
                        std::thread::scope(|scope| -> R<()> {
                            let flushes = still_passes
                                .into_iter()
                                .map(|out| scope.spawn(move || out.seal()))
                                .collect::<Vec<_>>();
                            for flush in flushes {
                                pending
                                    .push(flush.join().map_err(|_| "PNG flush worker panicked")??);
                            }
                            Ok(())
                        })?;
                    }
                }
                let mut done = completed.lock().unwrap();
                *done += 1;
                crate::system::progress(*done, count);
                Ok(())
            };
            let need_pose2d = names.iter().any(|n| n == "pose2d");
            let mut queued_pose2d: std::collections::VecDeque<Option<Image>> =
                std::collections::VecDeque::new();
            crate::parallel::ordered(
                count,
                frame_workspace,
                |i| {
                    let f = start + i;
                    let view = views[i];
                    let local = resolved_lights(f)?;
                    let prev_view = (i > 0 && !is_camera_cut(&views[i - 1], &views[i], radius))
                        .then(|| views[i - 1]);
                    prepare_gpu_frame(
                        f,
                        i,
                        start,
                        fps,
                        w,
                        h,
                        &film,
                        style,
                        view,
                        prev_view,
                        local,
                        &actors,
                        &effects,
                        &fluid_system,
                        &clock,
                        has_ramp,
                        &static_map,
                        need_pose2d,
                        &world_fx,
                        &dynamic_meshes,
                        &ext_passes,
                    )
                },
                |_index, (gpu_in, pose2d)| {
                    crate::system::check_canceled()?;
                    queued_pose2d.push_back(pose2d);
                    if let Some(gpu_out) = session.submit_frame(gpu_in)? {
                        let p2d = queued_pose2d.pop_front().unwrap_or(None);
                        flush_gpu_output(gpu_out, p2d)?;
                    }
                    Ok(())
                },
            )?;
            for trailing in session.finish()? {
                let p2d = queued_pose2d.pop_front().unwrap_or(None);
                flush_gpu_output(trailing, p2d)?;
            }
        } else if !zero {
            let render_frame = |i: usize| -> R<Frame> {
                let f = start + i;
                let time = f as f64 / fps;
                let view = views[i];
                let mut frame = Frame::new(&render_names, sw, sh, &film);
                frame.prepare_environment(view, style, &film, time as f32);
                frame.local = resolved_lights(f)?;
                let run_cpu_ext = |stage: crate::ext::RenderStage, frame: &mut Frame| -> R<()> {
                    if ext_passes.is_empty() || frame.hdr.is_empty() {
                        return Ok(());
                    }
                    let rig = view
                        .lights
                        .unwrap_or_else(|| Lights::preset(style, film.exposure, view.basis(), film.pbr));
                    let ext_view = crate::ext::RenderViewUniforms {
                        time: time as f32,
                        frame: f,
                        width: sw,
                        height: sh,
                        focal: view.focal as f32,
                        near: view.near.max(NEAR) as f32,
                        far: view.range[1] as f32,
                        eye: view.eye.a(),
                        view_right: view.right.a().map(|v| v as f32),
                        view_up: view.up.a().map(|v| v as f32),
                        view_back: view.back.a().map(|v| v as f32),
                        key_dir: rig.dir[0].a().map(|v| v as f32),
                        key_color: rig.color[0].a().map(|v| v as f32),
                        key_intensity: rig.intensity[0] as f32,
                        exposure: rig.exposure as f32,
                    };
                    for p in &ext_passes {
                        if p.stage() == stage {
                            let mut ctx = crate::ext::CpuRenderContext {
                                view: &ext_view,
                                width: sw,
                                height: sh,
                                rgb_linear: &mut frame.hdr,
                                depth: &mut frame.z,
                            };
                            p.render_cpu(f, &mut ctx)?;
                        }
                    }
                    Ok(())
                };
                run_cpu_ext(crate::ext::RenderStage::PreOpaque, &mut frame)?;
                let mut geometry = vec![];
                let mut node_offset = 0;
                let eval_frame = if has_ramp {
                    clock.at(time) * fps
                } else {
                    f as f64
                };
                let frame_paints: Vec<Option<Materials>> = actors
                    .iter()
                    .enumerate()
                    .map(|(ai, a)| world_fx.paint(ai, f, a.paint.as_ref()))
                    .collect();
                for (ai, a) in actors.iter().enumerate() {
                    let (mut world, place) = a.timeline.at(&a.model, clock.at(time));
                    let state = a.snapshots.get(i);
                    if let Some(state) = state {
                        a.physics.pose(state, &mut world, place);
                    }
                    if names.iter().any(|n| n != "pose2d") {
                        if let Some(ref seq) = a.sequence {
                            if let Some(sf) = seq.resolve_index(eval_frame, fps) {
                                let (ref sm, ref sp) = seq.frames[sf];
                                let sworld = sm.world(&sm.rest);
                                let diag = (!frame.diag_curv.is_empty()).then(|| {
                                    crate::mesh_qa::vertex_curvature_markers(sm, &sworld, 35.0)
                                });
                                for (mid, mesh) in sm.meshes.iter().enumerate() {
                                    let mat_mod = a.mat_keys.evaluate(mid, eval_frame);
                                    if !mat_mod.visible {
                                        continue;
                                    }
                                    let positions = mesh
                                        .skin(&sworld)
                                        .into_iter()
                                        .map(|p| place.pt(p))
                                        .collect::<Vec<_>>();
                                    let normals = mesh
                                        .skin_normals(&sworld)
                                        .into_iter()
                                        .map(|n| view.normal(place.normal(n)))
                                        .collect::<Vec<_>>();
                                    geometry.push(Geometry {
                                        mesh,
                                        filtered_tris: None,
                                        paint: sp.as_ref(),
                                        mat_mod,
                                        tint: None,
                                        positions: positions.into(),
                                        normals,
                                        diag_curv: diag
                                            .as_ref()
                                            .map(|(c, _)| std::borrow::Cow::Owned(c[mid].clone())),
                                        diag_razor: diag
                                            .as_ref()
                                            .map(|(_, r)| std::borrow::Cow::Owned(r[mid].clone())),
                                        mid,
                                        offset: node_offset,
                                        winding: place.winding() * mesh.winding(&sworld),
                                        is_env: false,
                                    });
                                }
                            }
                        } else {
                            let diag = (!frame.diag_curv.is_empty()).then(|| {
                                crate::mesh_qa::vertex_curvature_markers(&a.model, &world, 35.0)
                            });
                            for (mid, mesh) in a.model.meshes.iter().enumerate() {
                                if a.fp_hide_mesh.get(mid).copied() == Some(true) {
                                    continue;
                                }
                                let mat_mod = a.mat_keys.evaluate(mid, eval_frame);
                                if !mat_mod.visible {
                                    continue;
                                }
                                let mut positions = mesh
                                    .skin(&world)
                                    .into_iter()
                                    .map(|p| place.pt(p))
                                    .collect::<Vec<_>>();
                                if let Some(state) = state {
                                    a.physics.cloth(state, mid, &world, place, &mut positions);
                                }
                                let normals = mesh
                                    .skin_normals(&world)
                                    .into_iter()
                                    .map(|n| view.normal(place.normal(n)))
                                    .collect::<Vec<_>>();
                                let filtered_tris = a
                                    .fp_filtered_tris
                                    .get(mid)
                                    .and_then(|o| o.as_deref());
                                geometry.push(Geometry {
                                    mesh,
                                    filtered_tris,
                                    paint: frame_paints[ai].as_ref().or(a.paint.as_ref()),
                                    mat_mod,
                                    tint: None,
                                    positions: positions.into(),
                                    normals,
                                    diag_curv: diag
                                        .as_ref()
                                        .map(|(c, _)| std::borrow::Cow::Owned(c[mid].clone())),
                                    diag_razor: diag
                                        .as_ref()
                                        .map(|(_, r)| std::borrow::Cow::Owned(r[mid].clone())),
                                    mid,
                                    offset: node_offset,
                                    winding: place.winding() * mesh.winding(&world),
                                    is_env: false,
                                });
                            }
                        }
                    }
                    frame.pose(a, &world, place, view);
                    node_offset += a.model.names.len()
                }
                if !ext_physics_hooks.is_empty() {
                    let sample = crate::ext::PhysicsFrameSample {
                        frame: f,
                        time_s: time,
                        dt_s: 1.0 / fps.max(1e-6),
                        substep_hz: fps,
                    };
                    let mut p_actors = Vec::new();
                    let empty_verts: Vec<V> = Vec::new();
                    for (ai, a) in actors.iter().enumerate() {
                        p_actors.push(crate::ext::PhysicsActorState {
                            label: labels.get(ai).map_or("", String::as_str),
                            world_verts: &empty_verts,
                            rest_verts: &empty_verts,
                            root_transform: a.timeline.at(&a.model, clock.at(time)).1,
                        });
                    }
                    for hook in &ext_physics_hooks {
                        let _ = hook.step(j, &sample, &p_actors)?;
                    }
                }
                if names.iter().any(|n| n != "pose2d") {
                    let p_node_offset = node_offset.max(1);
                    for inst in effects.mesh_instances(i) {
                        let (ref pm, ref pp) = effects.particle_models()[inst.model_idx];
                        let pworld = pm.world(&pm.rest);
                        let mat_mod = crate::material::FrameMatMod {
                            visible: true,
                            opacity: inst.opacity,
                            color: Some(inst.color),
                            unlit: Some(inst.unlit),
                            ..Default::default()
                        };
                        for (mid, mesh) in pm.meshes.iter().enumerate() {
                            let positions = mesh
                                .skin(&pworld)
                                .into_iter()
                                .map(|p| inst.transform.pt(p))
                                .collect::<Vec<_>>();
                            let normals = mesh
                                .skin_normals(&pworld)
                                .into_iter()
                                .map(|n| view.normal(inst.transform.normal(n)))
                                .collect::<Vec<_>>();
                            geometry.push(Geometry {
                                mesh,
                                filtered_tris: None,
                                paint: pp.as_ref(),
                                mat_mod: mat_mod.clone(),
                                tint: None,
                                positions: positions.into(),
                                normals,
                                diag_curv: None,
                                diag_razor: None,
                                mid,
                                offset: p_node_offset,
                                winding: inst.transform.winding() * mesh.winding(&pworld),
                                is_env: false,
                            });
                        }
                    }
                }
                if let Some(ref tb) = terrain_built {
                    let tm = &tb.model.meshes[0];
                    let normals = tm.normals.iter().map(|&n| view.normal(n)).collect();
                    geometry.push(Geometry {
                        mesh: tm,
                        filtered_tris: None,
                        paint: Some(&tb.paint),
                        mat_mod: crate::material::FrameMatMod::default(),
                        tint: None,
                        positions: std::borrow::Cow::Borrowed(&tm.verts),
                        normals,
                        diag_curv: None,
                        diag_razor: None,
                        mid: 0,
                        offset: node_offset,
                        winding: 1.0,
                        is_env: true,
                    });
                    node_offset += 1;
                }
                if !instance_groups.is_empty() {
                    const CPU_MAX_INSTANCES_PER_GROUP: usize = 256;
                    for ig in &instance_groups {
                        let step = (ig.items.len() / CPU_MAX_INSTANCES_PER_GROUP).max(1);
                        let pworld = ig.model.world(&ig.model.rest);
                        let rest_meshes: Vec<(Vec<V>, Vec<V>, f64)> = ig
                            .model
                            .meshes
                            .iter()
                            .map(|m| (m.skin(&pworld), m.skin_normals(&pworld), m.winding(&pworld)))
                            .collect();
                        for (ii, item) in ig
                            .items
                            .iter()
                            .step_by(step)
                            .take(CPU_MAX_INSTANCES_PER_GROUP)
                            .enumerate()
                        {
                            let m = &item.mat;
                            let tint = item.tint_seed;
                            let has_tint = (tint[0] - 1.0).abs() > 1e-4
                                || (tint[1] - 1.0).abs() > 1e-4
                                || (tint[2] - 1.0).abs() > 1e-4;
                            let m_cof = [
                                [
                                    (m[5] * m[10] - m[9] * m[6]) as f64,
                                    (m[6] * m[8] - m[4] * m[10]) as f64,
                                    (m[4] * m[9] - m[5] * m[8]) as f64,
                                ],
                                [
                                    (m[9] * m[2] - m[1] * m[10]) as f64,
                                    (m[10] * m[0] - m[8] * m[2]) as f64,
                                    (m[8] * m[1] - m[9] * m[0]) as f64,
                                ],
                                [
                                    (m[1] * m[6] - m[5] * m[2]) as f64,
                                    (m[2] * m[4] - m[6] * m[0]) as f64,
                                    (m[0] * m[5] - m[1] * m[4]) as f64,
                                ],
                            ];
                            let det_pos = f64::from(m[0]) * m_cof[0][0]
                                + f64::from(m[1]) * m_cof[0][1]
                                + f64::from(m[2]) * m_cof[0][2];
                            let w_sign = if det_pos < 0.0 { -1.0 } else { 1.0 };
                            for (mid, mesh) in ig.model.meshes.iter().enumerate() {
                                let (ref rverts, ref rnorms, mw) = rest_meshes[mid];
                                let positions: Vec<V> = rverts
                                    .iter()
                                    .map(|p| {
                                        V(
                                            f64::from(m[0]) * p.0
                                                + f64::from(m[4]) * p.1
                                                + f64::from(m[8]) * p.2
                                                + f64::from(m[12]),
                                            f64::from(m[1]) * p.0
                                                + f64::from(m[5]) * p.1
                                                + f64::from(m[9]) * p.2
                                                + f64::from(m[13]),
                                            f64::from(m[2]) * p.0
                                                + f64::from(m[6]) * p.1
                                                + f64::from(m[10]) * p.2
                                                + f64::from(m[14]),
                                        )
                                    })
                                    .collect();
                                let normals: Vec<V> = rnorms
                                    .iter()
                                    .map(|n| {
                                        let wn = (V(
                                            m_cof[0][0] * n.0
                                                + m_cof[1][0] * n.1
                                                + m_cof[2][0] * n.2,
                                            m_cof[0][1] * n.0
                                                + m_cof[1][1] * n.1
                                                + m_cof[2][1] * n.2,
                                            m_cof[0][2] * n.0
                                                + m_cof[1][2] * n.1
                                                + m_cof[2][2] * n.2,
                                        ) * w_sign)
                                            .unit();
                                        view.normal(wn)
                                    })
                                    .collect();
                                geometry.push(Geometry {
                                    mesh,
                                    filtered_tris: None,
                                    paint: ig.paint.as_ref(),
                                    mat_mod: crate::material::FrameMatMod::default(),
                                    tint: has_tint.then_some([tint[0], tint[1], tint[2]]),
                                    positions: positions.into(),
                                    normals,
                                    diag_curv: None,
                                    diag_razor: None,
                                    mid,
                                    offset: node_offset + ii + 1,
                                    winding: w_sign * mw,
                                    is_env: true,
                                });
                            }
                        }
                        node_offset += ig.items.len() + 1;
                    }
                }
                if !geometry.is_empty() {
                    draw(
                        &mut frame, &geometry, view, style, &film, center, radius, lo[1],
                    )
                }
                if names.iter().any(|n| n != "pose2d") {
                    for layer in &fluid_system.layers {
                        if let Some(Some(snap)) = layer.frames.get(i) {
                            frame.draw_fluid_sheet(layer, snap, view);
                        }
                    }
                }
                frame.draw_ghost_trails(&actors, &effects, view, f, start, fps, &clock);
                let vfx_t = if has_ramp { clock.at(time) } else { time };
                effects.draw(
                    i,
                    vfx_t,
                    view.right,
                    view.up,
                    |pt| view.px_world(pt),
                    |quad, sprite| frame.effect_quad(quad, sprite, view),
                );
                let prev_view = (i > 0 && !is_camera_cut(&views[i - 1], &views[i], radius))
                    .then(|| views[i - 1]);
                run_cpu_ext(crate::ext::RenderStage::PostVfx, &mut frame)?;
                frame.resolve(
                    &film,
                    view,
                    prev_view,
                    f,
                    time as f32,
                    &geometry,
                    style,
                    &effects.impacts,
                );
                if fp_cfg.show_gizmo
                    && let Some(Some(fp_v)) = fp_views.get(i)
                {
                    let ss_inv = 1.0 / film.ss.max(1) as f64;
                    let out_third = View {
                        focal: view.focal * ss_inv,
                        w,
                        h,
                        ..view
                    };
                    for (name, image) in &mut frame.images {
                        if name == "rgb" {
                            camera::draw_fp_camera_gizmo(
                                image,
                                out_third,
                                *fp_v,
                                fp_cfg.gizmo_frustum_len,
                                fp_cfg.gizmo_gaze_len,
                            );
                        }
                    }
                }
                if !chapters.is_empty() {
                    for (name, image) in &mut frame.images {
                        if name == "rgb" || (film.transparent && name == "alpha") {
                            for chapter in &chapters {
                                chapter.paint(image, time, name == "alpha");
                            }
                        }
                    }
                }
                Ok(frame)
            };
            let frame_workspace = (film.working_bytes(w, h, &render_names)
                + actors
                    .iter()
                    .map(|a| {
                        a.model
                            .meshes
                            .iter()
                            .map(|m| m.verts.len() * 96)
                            .sum::<usize>()
                    })
                    .sum::<usize>())
            .max(1);
            if seq {
                let completed = std::sync::Mutex::new(0);
                for (handles, vr) in crate::parallel::collect(count, frame_workspace, |i| {
                    let rendered = render_frame(i)?;
                    let vr = rendered.readability;
                    if i == 0
                        && let Some((_, rgb_im)) = rendered.images.iter().find(|(n, _)| n == "rgb")
                    {
                        let _ = first_probe.set(frame_probe::report(rgb_im, &rendered.hero_mask, &rendered.z, &allow));
                    }
                    let images = rendered.images;
                    let begin = std::time::Instant::now();
                    let alpha = images
                        .iter()
                        .find(|(n, _)| film.transparent && n == "alpha")
                        .map(|(_, img)| img);
                    if let (Some(pr), Some((_, image))) = (&jsonl, images.iter().find(|(n, _)| n == "rgb")) {
                        pr.record(start + i, image)?;
                    }
                    let mut handles = Vec::new();
                    for (name, image) in images.iter().take(names.len()) {
                        let p = out.join(format!("{name}_{:04}.png", start + i));
                        handles.push(
                            image
                                .staged(&p, alpha.filter(|_| name == "rgb"))?
                                .seal_buffered()?,
                        );
                    }
                    png_write_us.fetch_add(
                        begin.elapsed().as_micros() as u64,
                        std::sync::atomic::Ordering::Relaxed,
                    );
                    let mut done = completed.lock().unwrap();
                    *done += 1;
                    crate::system::progress(*done, count);
                    Ok((handles, vr))
                })? {
                    pending.extend(handles);
                    if let Some(vr) = vr {
                        readabilities.push(vr);
                    }
                }
            } else {
                crate::parallel::ordered(count, frame_workspace, render_frame, |index, frame| {
                    crate::system::check_canceled()?;
                    if let Some(vr) = frame.readability {
                        readabilities.push(vr);
                    }
                    let alpha = if film.transparent {
                        Some(&frame.images.iter().find(|(n, _)| n == "alpha").unwrap().1)
                    } else {
                        None
                    };
                    if index == 0
                        && let Some((_, rgb_im)) = frame.images.iter().find(|(n, _)| n == "rgb")
                    {
                        let _ = first_probe.set(frame_probe::report(rgb_im, &frame.hero_mask, &frame.z, &allow));
                    }
                    if let (Some(pr), Some((_, image))) = (&jsonl, frame.images.iter().find(|(n, _)| n == "rgb")) {
                        pr.record(start + index, image)?;
                    }
                    let mut still_passes = Vec::new();
                    for (i, (name, image)) in frame.images.iter().take(names.len()).enumerate() {
                        if video {
                            movies[i]
                                .child
                                .stdin
                                .as_mut()
                                .ok_or("encoder closed")?
                                .write_all(&image.rgb)?
                        } else {
                            let output =
                                image.staged(&paths[i], alpha.filter(|_| name == "rgb"))?;
                            if single.is_some() && names.len() > 1 {
                                still_passes.push(output);
                            } else {
                                pending.push(output.seal()?);
                            }
                        }
                    }
                    // Issue independent durability barriers together after writing every AOV.
                    if !still_passes.is_empty() {
                        std::thread::scope(|scope| -> R<()> {
                            let flushes = still_passes
                                .into_iter()
                                .map(|out| scope.spawn(move || out.seal()))
                                .collect::<Vec<_>>();
                            for flush in flushes {
                                pending
                                    .push(flush.join().map_err(|_| "PNG flush worker panicked")??);
                            }
                            Ok(())
                        })?;
                    }
                    crate::system::progress(index + 1, count);
                    Ok(())
                })?;
            }
        }
        for m in &mut movies {
            drop(m.child.stdin.take());
            if !m.child.wait()?.success() {
                return fail("shot encoding failed; check codec and audio availability");
            }
        }
        for m in &mut movies {
            let o = m.out.take().unwrap();
            let p = o.path.clone();
            o.finish()?;
            files.push(p)
        }
        let publish_start = std::time::Instant::now();
        for image in pending.into_iter().chain(staged_tracks) {
            let path = image.path.clone();
            image.publish()?;
            files.push(path);
        }
        publish_s = publish_start.elapsed().as_secs_f64();
        Ok(())
    })();
    if let Err(e) = render {
        for p in files {
            let _ = fs::remove_file(p);
        }
        if new_dir {
            let _ = fs::remove_dir(out);
        }
        return Err(e);
    }
    let mut result = obj([
        ("frames", num(end - start + 1)),
        ("encoder", st(codec[0])),
        ("renderer", st(if use_gpu { "gpu" } else { "cpu" })),
        ("width", num(w)),
        ("height", num(h)),
        ("passes", arr(names.iter().map(|n| st(n)))),
        (
            "outputs",
            if seq {
                arr([st(&out.to_string_lossy())])
            } else {
                arr(paths.iter().map(|p| st(&p.to_string_lossy())))
            },
        ),
    ]);
    if let Some(ref caps) = gpu_caps {
        result["gpu_device"] = st(&format!("{} ({})", caps.renderer, caps.version));
    }
    if let Some(ms) = flight_solve_ms {
        result["flight_solve_ms"] = J::Num(ms);
    }
    if use_gpu && !zero {
        // process-cumulative: a resident `serve` shows hits climbing across submits
        let (sc, rc) = (crate::gpu::shader_cache::stats(), crate::gpu::resident_cache::stats());
        result["gpu_cache"] = obj([
            ("shader_mem_hits", J::Num(sc.mem_hits as f64)),
            ("shader_disk_hits", J::Num(sc.disk_hits as f64)),
            ("shader_misses", J::Num(sc.misses as f64)),
            ("resident_hits", J::Num(rc.hits as f64)),
            ("resident_uploads", J::Num(rc.uploads as f64)),
        ]);
        result["volumetric_scale"] = J::Num(volumetric_scale as f64);
    }
    if let Some(ref reason) = renderer_fallback {
        result["renderer_fallback"] = st(reason);
    }
    if seq {
        crate::system::png_times(png_write_us.into_inner() as f64 / 1e6, publish_s);
    }
    if has_ramp {
        let (min_s, max_s) = clock.scale_bounds();
        result["time_warp"] = obj([
            ("integrated_duration_s", J::Num(clock.at(end as f64 / fps))),
            ("min_scale", J::Num(min_s)),
            ("max_scale", J::Num(max_s)),
        ]);
    }
    if !readabilities.is_empty() {
        let vr = crate::readability::summarize(&readabilities);
        crate::system::set_visual_readability(vr.clone());
        result["visual_readability"] = vr;
    }
    if let Some(r) = first_probe.get() {
        result["probe"] = r.to_json()["probe"].clone();
    }
    if let Some(tr) = effects.trigger_summary() {
        result["vfx_triggers"] = tr;
    }
    if j["framing_qa"] == J::Bool(true) {
        let floor_y = if film.floor || j["floor_y"] != J::Null {
            Some(film.floor_y.unwrap_or(lo[1]))
        } else {
            None
        };
        let actor_refs: Vec<(&Model, &crate::shot_beats::Timeline)> = actors
            .iter()
            .map(|a| (a.model.as_ref(), &a.timeline))
            .collect();
        result["framing_qa"] =
            crate::framing::analyze_shot(&actor_refs, &qa_samples, fps, &clock, floor_y, j)?;
    }
    for (k, v) in track_result.obj()? {
        result[k.as_str()] = v.clone();
    }
    for (k, v) in world_result.obj()? {
        result[k.as_str()] = v.clone();
    }
    for (k, v) in motion_reports.obj()? {
        result[k.as_str()] = v.clone();
    }
    Ok(result)
}
struct ShotStaticMap {
    actors: Vec<Vec<usize>>,
    sequences: Vec<Vec<Vec<usize>>>,
    particles: Vec<Vec<usize>>,
}
#[allow(clippy::too_many_arguments)]
fn build_gpu_shot_setup(
    w: usize,
    h: usize,
    sw: usize,
    sh: usize,
    video: bool,
    seq: bool,
    render_names: &[String],
    film: &Film,
    style: Style,
    actors: &[Actor],
    terrain_built: Option<&crate::environment::TerrainBuilt>,
    instance_groups_built: &[crate::environment::InstanceGroupBuilt],
    effects: &crate::vfx::Effects,
    center: V,
    radius: f64,
    default_floor_y: f64,
    ext_passes: &[Arc<dyn crate::ext::PreparedRenderShot>],
) -> (crate::gpu::GpuShotSetup, ShotStaticMap) {
    let passes: Vec<String> = render_names
        .iter()
        .filter(|n| n.as_str() != "pose2d")
        .cloned()
        .collect();
    let has_rgb = passes.iter().any(|n| n == "rgb");
    let stream_readback = video && !seq && passes.len() == 1 && has_rgb && !film.transparent;

    let backdrop_rgba = if has_rgb && !film.transparent && !film.tonemap_sky() {
        if film.pbr {
            let data: Vec<f32> = film
                .hdr_backdrop(sw, sh)
                .into_iter()
                .flat_map(|c| c.into_iter())
                .collect();
            Some((sw, sh, data))
        } else {
            let mut img = Image::new(sw, sh);
            film.backdrop(&mut img);
            let data: Vec<f32> = img.rgb.into_iter().map(|b| b as f32 / 255.0).collect();
            Some((sw, sh, data))
        }
    } else {
        None
    };

    let mut meshes = Vec::new();
    let mut gltf_textures = Vec::new();
    let mut custom_shaders = Vec::new();
    let mut next_owner = 0usize;
    let mut build_static_meshes = |model: &Model,
                                   source: Option<&Path>,
                                   paint: Option<&Materials>,
                                   with_rest_pn: bool,
                                   shell_meta: Option<crate::shell::ShellAssetMeta>,
                                   hide_mesh: &[bool],
                                   filtered_tris: &[Option<Vec<[usize; 3]>>]|
     -> Vec<crate::gpu::GpuMeshStatic> {
        let owner_idx = next_owner;
        next_owner += 1;
        // file identity + content fingerprint: a hit is byte-identical GPU data
        let key = |variant: u64| {
            source.and_then(|p| crate::gpu::resident_cache::AssetKey::from_file(p, variant))
        };
        if let Some(p) = paint {
            for (tex_id, tex) in p.image_entries() {
                let (tw, th, rgba) = tex.dims_rgba();
                let fp = crate::gpu::resident_cache::fingerprint(rgba);
                let k = key(crate::gpu::resident_cache::fingerprint_u64s(&[tw as u64, th as u64, fp]));
                gltf_textures.push((owner_idx, tex_id, tw, th, rgba.to_vec(), k));
            }
            for (sidx, spec) in p.custom_shaders().iter().enumerate() {
                custom_shaders.push((owner_idx, sidx, spec.clone()));
            }
        }
        let world_opt = with_rest_pn.then(|| model.world(&model.rest));
        let mut built = Vec::with_capacity(model.meshes.len());
        for (mid, m) in model.meshes.iter().enumerate() {
            let paint_desc = paint.map(|p| p.paint_desc(mid));
            let mut uv0: Vec<[f32; 2]> = paint
                .and_then(|p| p.uv_set(mid, 0))
                .map(|s| s.iter().map(|uv| [uv[0] as f32, uv[1] as f32]).collect())
                .unwrap_or_default();
            if uv0.is_empty() && shell_meta.is_some_and(|sm| sm.has_uv) {
                uv0 =
                    m.uv.iter()
                        .find(|&&(set, _)| set == 0)
                        .and_then(|&(_, acc_id)| model.uv(acc_id, m.verts.len()).ok())
                        .map(|s| s.iter().map(|uv| [uv[0] as f32, uv[1] as f32]).collect())
                        .unwrap_or_default();
            }
            let uv1: Vec<[f32; 2]> = paint
                .and_then(|p| p.uv_set(mid, 1))
                .map(|s| s.iter().map(|uv| [uv[0] as f32, uv[1] as f32]).collect())
                .unwrap_or_default();
            let indices: Vec<u32> = if hide_mesh.get(mid).copied() == Some(true) {
                Vec::new()
            } else {
                let tris = filtered_tris
                    .get(mid)
                    .and_then(|o| o.as_deref())
                    .unwrap_or(&m.triangles);
                tris.iter()
                    .flat_map(|tri| tri.iter().map(|&i| i as u32))
                    .collect()
            };
            let colors = if m.colors.len() == m.verts.len() {
                m.colors.clone()
            } else {
                Vec::new()
            };
            let static_pos_norms = world_opt.as_ref().map(|world| {
                m.skin(world)
                    .into_iter()
                    .zip(m.skin_normals(world))
                    .map(|(p, n)| {
                        [
                            p.0 as f32, p.1 as f32, p.2 as f32, n.0 as f32, n.1 as f32, n.2 as f32,
                        ]
                    })
                    .collect()
            });
            let (shell_mask, rest_pos) = if shell_meta.is_some() && !m.shell_mask.is_empty() {
                (
                    m.shell_mask.clone(),
                    m.verts
                        .iter()
                        .map(|v| [v.0 as f32, v.1 as f32, v.2 as f32])
                        .collect(),
                )
            } else {
                (Vec::new(), Vec::new())
            };
            let resident = if with_rest_pn {
                None // instance-group meshes bind per-shot instance VBOs into their VAO
            } else {
                use crate::gpu::resident_cache::{fingerprint, fingerprint_f32s, fingerprint_u32s, fingerprint_u64s};
                key(fingerprint_u64s(&[
                    owner_idx as u64, // skinned pos VBOs are per actor
                    mid as u64,
                    m.verts.len() as u64,
                    u64::from(m.double_sided),
                    m.node as u64,
                    fingerprint_u32s(&indices),
                    fingerprint_f32s(&uv0),
                    fingerprint_f32s(&uv1),
                    fingerprint_f32s(&colors),
                    fingerprint_f32s(&shell_mask),
                    fingerprint_f32s(&rest_pos),
                    fingerprint(format!("{:?}", (!m.shell_mask.is_empty()).then_some(shell_meta)).as_bytes()),
                ]))
            };
            built.push(crate::gpu::GpuMeshStatic {
                resident,
                actor_idx: owner_idx,
                paint: paint_desc,
                double_sided: m.double_sided,
                node: m.node,
                vertex_count: m.verts.len(),
                indices,
                uv0,
                uv1,
                colors,
                shell_mask,
                rest_pos,
                shell_meta: if m.shell_mask.is_empty() {
                    None
                } else {
                    shell_meta
                },
                static_pos_norms,
            });
        }
        built
    };
    let mut register_model = |model: &Model,
                              source: Option<&Path>,
                              paint: Option<&Materials>,
                              shell_meta: Option<crate::shell::ShellAssetMeta>,
                              hide_mesh: &[bool],
                              filtered_tris: &[Option<Vec<[usize; 3]>>]|
     -> Vec<usize> {
        let built = build_static_meshes(model, source, paint, false, shell_meta, hide_mesh, filtered_tris);
        let mut ids = Vec::with_capacity(built.len());
        for gm in built {
            ids.push(meshes.len());
            meshes.push(gm);
        }
        ids
    };

    let mut actor_ids = Vec::with_capacity(actors.len());
    let mut seq_ids = Vec::with_capacity(actors.len());
    for a in actors {
        actor_ids.push(register_model(
            &a.model,
            a.source.as_deref(),
            a.paint.as_ref(),
            a.shell_meta,
            &a.fp_hide_mesh,
            &a.fp_filtered_tris,
        ));
        if let Some(ref s) = a.sequence {
            seq_ids.push(
                s.frames
                    .iter()
                    .map(|(sm, sp)| register_model(sm, None, sp.as_ref(), None, &[], &[]))
                    .collect(),
            );
        } else {
            seq_ids.push(Vec::new());
        }
    }
    let particle_ids = effects
        .particle_models()
        .iter()
        .map(|(pm, pp)| register_model(pm, None, pp.as_ref(), None, &[], &[]))
        .collect();
    let terrain_mesh_ids = if let Some(tb) = terrain_built {
        let built = build_static_meshes(&tb.model, None, Some(&tb.paint), true, None, &[], &[]);
        let mut ids = Vec::with_capacity(built.len());
        for gm in built {
            ids.push(meshes.len());
            meshes.push(gm);
        }
        ids
    } else {
        Vec::new()
    };
    let instance_groups: Vec<crate::gpu::GpuInstanceGroupStatic> = instance_groups_built
        .iter()
        .map(|ig| {
            let proto = build_static_meshes(&ig.model, None, ig.paint.as_ref(), true, None, &[], &[]);
            let instances = ig
                .items
                .iter()
                .map(|it| {
                    let mut row = [0.0f32; 20];
                    row[..16].copy_from_slice(&it.mat);
                    row[16..20].copy_from_slice(&it.tint_seed);
                    row
                })
                .collect();
            crate::gpu::GpuInstanceGroupStatic {
                meshes: proto,
                instances,
                wind_sway: ig.wind_sway,
                crown_shadow: ig.crown_shadow,
                cast_shadows: ig.cast_shadows,
                crown_center_ext: ig.crown_center_ext,
            }
        })
        .collect();

    let vfx_textures = effects
        .textures()
        .iter()
        .enumerate()
        .map(|(i, tex)| {
            let (tw, th, rgba) = tex.dims_rgba();
            (i, tw, th, rgba.to_vec())
        })
        .collect();

    let gpu_film = crate::gpu::GpuFilmConfig {
        shadow: film.shadow,
        ao: film.ao,
        ao_strength: film.ao_strength() as f32,
        contact: film.contact(),
        floor: film.floor,
        floor_y: film.floor_y.map(|v| v as f32),
        floor_color: film.floor_color.map(|c| c.map(|v| v as f32)),
        pbr: film.pbr,
        tone: film.tone,
        tone_mode: film.tone_mode() as i32,
        transparent: film.transparent,
        ssr: film.ssr.map(|v| v as f32),
        ssgi: film.ssgi.map(|v| v as f32),
        npr: film.npr,
        outline: film
            .outline
            .as_ref()
            .map(|ol| crate::gpu::GpuOutlineConfig {
                ink: ol.ink,
                color: ol.color,
                width_px: ol.width_px as f32,
                depth_threshold: ol.depth_threshold as f32,
                normal_threshold: ol.normal_threshold as f32,
                curvature_strength: ol.curvature_strength as f32,
                distance_falloff: ol.distance_falloff as f32,
                light_taper: ol.light_taper as f32,
                dry_brush: ol.dry_brush as f32,
                ink_noise: ol.ink_noise as f32,
                opacity: ol.opacity as f32,
            }),
        aerial_fog: film
            .aerial_fog
            .as_ref()
            .map(|af| crate::gpu::GpuAerialFogConfig {
                near_start: af.near_start as f32,
                mid_dist: af.mid_dist as f32,
                far_end: af.far_end as f32,
                near_color: af.near_color,
                mid_color: af.mid_color,
                far_color: af.far_color,
                density: af.density as f32,
                desaturate_mid: af.desaturate_mid as f32,
                desaturate_far: af.desaturate_far as f32,
                height_falloff: af.height_falloff as f32,
            }),
        god_rays: film
            .god_rays
            .as_ref()
            .map(|gr| crate::gpu::GpuGodRaysConfig {
                intensity: gr.intensity as f32,
                decay: gr.decay as f32,
                density: gr.density as f32,
                samples: gr.samples as i32,
                threshold: gr.threshold as f32,
                color: gr.color,
                light_pos: gr.light_pos.map(|[x, y]| [x as f32, y as f32]),
            }),
        ca: film.ca().map(|v| v as f32),
        sharpen: film.sharpen().map(|v| v as f32),
        fog: film.fog().map(|(c, a, b, d)| {
            let lin = c.map(|v| {
                let s = v as f64 / 255.0;
                crate::material::decode(s) as f32
            });
            (lin, a as f32, b as f32, d as f32)
        }),
        bloom: film.bloom().map(|(t, i, r)| (t as f32, i as f32, r)),
        dof: film.dof().map(|(f, a)| (f.map(|v| v as f32), a as f32)),
        balance: film.balance(),
        vignette: film.vignette(),
        grain: film.grain(),
        lens: film.lens,
        atmosphere: film.atmosphere,
        shading_flat: style.shading == "flat",
        shading_toon: style.shading == "toon" || style.lighting == "toon",
        lighting_dramatic: style.lighting == "dramatic",
        pbr_ambient_base: Lights::pbr_ambient(style) as f32,
        backdrop_rgba,
    };

    (
        crate::gpu::GpuShotSetup {
            w,
            h,
            ss: film.ss,
            sw,
            sh,
            passes,
            has_rgb,
            stream_readback,
            film: gpu_film,
            center: center.a().map(|v| v as f32),
            radius: radius as f32,
            default_floor_y: default_floor_y as f32,
            meshes,
            terrain_mesh_ids,
            instance_groups,
            gltf_textures,
            vfx_textures,
            custom_shaders,
            ext_passes: ext_passes.to_vec(),
            volumetric_scale: 1.0,
        },
        ShotStaticMap {
            actors: actor_ids,
            sequences: seq_ids,
            particles: particle_ids,
        },
    )
}
fn camera_basis(v: &View, ss: usize) -> crate::film::CameraBasis {
    crate::film::CameraBasis {
        eye: v.eye,
        right: v.right,
        up: v.up,
        back: v.back,
        focal: v.focal / ss.max(1) as f64,
        ortho: v.ortho,
    }
}

fn is_camera_cut(prev: &View, cur: &View, scene_radius: f64) -> bool {
    if prev.ortho != cur.ortho {
        return true;
    }
    if prev.back.dot(cur.back).clamp(-1.0, 1.0) < 0.85 {
        return true;
    }
    (cur.eye - prev.eye).len() > (scene_radius * 2.5).max(8.0)
}

#[allow(clippy::too_many_arguments)]
fn prepare_gpu_frame(
    f: usize,
    i: usize,
    start: usize,
    fps: f64,
    w: usize,
    h: usize,
    film: &Film,
    style: Style,
    view: View,
    prev_view: Option<View>,
    local: Vec<crate::render_types::LocalLight>,
    actors: &[Actor],
    effects: &crate::vfx::Effects,
    fluid_system: &crate::fluid2d::FluidSystem,
    clock: &crate::vfx::Clock,
    has_ramp: bool,
    static_map: &ShotStaticMap,
    need_pose2d: bool,
    world_fx: &crate::shot_world::WorldFx,
    dynamic_meshes: &[Vec<bool>],
    ext_passes: &[Arc<dyn crate::ext::PreparedRenderShot>],
) -> R<(crate::gpu::GpuFrameInput, Option<Image>)> {
    let time = f as f64 / fps;
    let rig = view
        .lights
        .unwrap_or_else(|| Lights::preset(style, film.exposure, view.basis(), film.pbr));
    let lights = crate::gpu::GpuLightsConfig {
        dir: rig.dir.map(|d| d.a().map(|v| v as f32)),
        color: rig.color.map(|c| c.a().map(|v| v as f32)),
        intensity: rig.intensity.map(|v| v as f32),
        ambient: rig.ambient.a().map(|v| v as f32),
        exposure: rig.exposure as f32,
    };
    let env_levels = if film.pbr {
        Some(
            Environment::new(rig, film.environment_source())
                .levels()
                .to_vec(),
        )
    } else {
        None
    };
    let local_lights = local
        .iter()
        .map(|l| crate::gpu::GpuLocalLightConfig {
            pos: l.pos().a().map(|v| v as f32),
            color: l.color().a().map(|v| v as f32),
            intensity: l.intensity() as f32,
            range: l.range() as f32,
            dir: l.dir().a().map(|v| v as f32),
            cone: l.cone().map(|[a, b]| [a as f32, b as f32]),
            axis: l.axis().a().map(|v| v as f32),
            length: l.length() as f32,
            cast_shadows: l.cast_shadows(),
            shadow_size: l.shadow_size(),
            scatter: l.scatter() as f32,
        })
        .collect();

    let mut meshes = Vec::new();
    let mut pose2d_img = need_pose2d.then(|| Image {
        w,
        h,
        rgb: vec![0; w * h * 3],
    });
    let eval_frame = if has_ramp {
        clock.at(time) * fps
    } else {
        f as f64
    };
    let push_gpu_mesh =
        |meshes_out: &mut Vec<crate::gpu::GpuMeshFrame>,
         static_id: usize,
         mid: usize,
         mesh: &crate::model::Mesh,
         filtered_tris: Option<&[[usize; 3]]>,
         paint: Option<&Materials>,
         positions: &[V],
         normals: &[V],
         winding: f64,
         node_offset: usize,
         mat_mod: crate::material::FrameMatMod,
         shell_state: Option<crate::shell::ShellFrameState>| {
            let pos_norms: Vec<[f32; 6]> = positions
                .iter()
                .zip(normals)
                .map(|(p, n)| {
                    [
                        p.0 as f32, p.1 as f32, p.2 as f32, n.0 as f32, n.1 as f32, n.2 as f32,
                    ]
                })
                .collect();
            let is_blend = paint.is_some_and(|p| p.is_blend(mid)) || mat_mod.opacity < 1.0;
            let depth_bias_m = paint.map_or(0.0, |p| p.depth_bias_m(mid));
            let tris = filtered_tris.unwrap_or(&mesh.triangles);
            let (blended_indices, sort_depth) = if is_blend {
                let cam_verts: Vec<V> = positions
                    .iter()
                    .map(|&p| {
                        let mut c = view.space(p);
                        c.2 = (c.2 - depth_bias_m).max(view.near.max(NEAR));
                        c
                    })
                    .collect();
                let mut sorted: Vec<(f64, usize)> = tris
                    .iter()
                    .enumerate()
                    .map(|(k, tri)| (tri.iter().map(|&vi| cam_verts[vi].2).sum::<f64>(), k))
                    .collect();
                let avg = if sorted.is_empty() {
                    0.0
                } else {
                    sorted.iter().map(|&(d, _)| d).sum::<f64>() / (3.0 * sorted.len() as f64)
                };
                sorted.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
                (
                    Some(
                        sorted
                            .into_iter()
                            .flat_map(|(_, k)| tris[k].into_iter().map(|vi| vi as u32))
                            .collect(),
                    ),
                    avg as f32,
                )
            } else {
                (None, 0.0)
            };
            meshes_out.push(crate::gpu::GpuMeshFrame {
                static_id,
                pos_norms,
                winding,
                blended_indices,
                sort_depth,
                node_offset,
                mat_mod: mat_mod.into(),
                paint_override: None,
                shell_state,
            });
        };
    let mut node_offset = 0usize;
    for (actor_idx, a) in actors.iter().enumerate() {
        let (mut world, place) = a.timeline.at(&a.model, clock.at(time));
        let frame_paint = world_fx.paint(actor_idx, f, a.paint.as_ref());
        let state = a.snapshots.get(i);
        if let Some(state) = state {
            a.physics.pose(state, &mut world, place);
        }
        if let Some(ref seq) = a.sequence {
            if let Some(sf) = seq.resolve_index(eval_frame, fps) {
                let (ref sm, ref sp) = seq.frames[sf];
                let sworld = sm.world(&sm.rest);
                for (mid, mesh) in sm.meshes.iter().enumerate() {
                    let mat_mod = a.mat_keys.evaluate(mid, eval_frame);
                    if !mat_mod.visible {
                        continue;
                    }
                    let positions: Vec<V> = mesh
                        .skin(&sworld)
                        .into_iter()
                        .map(|p| place.pt(p))
                        .collect();
                    let normals: Vec<V> = mesh
                        .skin_normals(&sworld)
                        .into_iter()
                        .map(|n| place.normal(n).unit())
                        .collect();
                    push_gpu_mesh(
                        &mut meshes,
                        static_map.sequences[actor_idx][sf][mid],
                        mid,
                        mesh,
                        None,
                        sp.as_ref(),
                        &positions,
                        &normals,
                        place.winding() * mesh.winding(&sworld),
                        node_offset,
                        mat_mod,
                        None,
                    );
                }
            }
        } else {
            for (mid, mesh) in a.model.meshes.iter().enumerate() {
                if a.fp_hide_mesh.get(mid).copied() == Some(true) {
                    continue;
                }
                let mat_mod = a.mat_keys.evaluate(mid, eval_frame);
                if !mat_mod.visible {
                    continue;
                }
                let mut positions: Vec<V> =
                    mesh.skin(&world).into_iter().map(|p| place.pt(p)).collect();
                if let Some(state) = state {
                    a.physics.cloth(state, mid, &world, place, &mut positions);
                }
                let normals: Vec<V> = mesh
                    .skin_normals(&world)
                    .into_iter()
                    .map(|n| place.normal(n).unit())
                    .collect();
                let effective_paint = frame_paint.as_ref().or(a.paint.as_ref());
                let mesh_shell_state = if a.shell_meta.is_some() && !mesh.shell_mask.is_empty() {
                    a.shell_states.get(i).copied()
                } else {
                    None
                };
                push_gpu_mesh(
                    &mut meshes,
                    static_map.actors[actor_idx][mid],
                    mid,
                    mesh,
                    a.fp_filtered_tris.get(mid).and_then(|o| o.as_deref()),
                    effective_paint,
                    &positions,
                    &normals,
                    place.winding() * mesh.winding(&world),
                    node_offset,
                    mat_mod,
                    mesh_shell_state,
                );
                if dynamic_meshes
                    .get(actor_idx)
                    .and_then(|d| d.get(mid))
                    .copied()
                    .unwrap_or(false)
                    && let Some(last) = meshes.last_mut()
                {
                    last.paint_override = effective_paint.map(|p| p.paint_desc(mid));
                }
            }
        }
        if let Some(ref mut im) = pose2d_img {
            let ss_inv = 1.0 / film.ss.max(1) as f64;
            let pos = |idx: usize| view.space(place.pt(world[idx].1));
            for &(joint, parent) in &a.skeleton {
                let p = pos(joint);
                if p.2 < NEAR {
                    continue;
                }
                let pt_a = view.project(p);
                let ax = pt_a.0 * ss_inv;
                let ay = pt_a.1 * ss_inv;
                if let Some(parent) = parent {
                    let q = pos(parent);
                    if q.2 >= NEAR {
                        let pt_b = view.project(q);
                        im.line((ax, ay), (pt_b.0 * ss_inv, pt_b.1 * ss_inv), [80, 200, 255]);
                    }
                }
                for dx in -1..=1 {
                    for dy in -1..=1 {
                        im.put(
                            (ax.round() as i32).saturating_add(dx),
                            (ay.round() as i32).saturating_add(dy),
                            [255, 230, 110],
                        );
                    }
                }
            }
        }
        node_offset += a.model.names.len();
    }
    let p_node_offset = node_offset.max(1);
    for inst in effects.mesh_instances(i) {
        let (ref pm, ref pp) = effects.particle_models()[inst.model_idx];
        let pworld = pm.world(&pm.rest);
        let mat_mod = crate::material::FrameMatMod {
            visible: true,
            opacity: inst.opacity,
            color: Some(inst.color),
            unlit: Some(inst.unlit),
            ..Default::default()
        };
        for (mid, mesh) in pm.meshes.iter().enumerate() {
            let positions: Vec<V> = mesh
                .skin(&pworld)
                .into_iter()
                .map(|p| inst.transform.pt(p))
                .collect();
            let normals: Vec<V> = mesh
                .skin_normals(&pworld)
                .into_iter()
                .map(|n| inst.transform.normal(n).unit())
                .collect();
            push_gpu_mesh(
                &mut meshes,
                static_map.particles[inst.model_idx][mid],
                mid,
                mesh,
                None,
                pp.as_ref(),
                &positions,
                &normals,
                inst.transform.winding() * mesh.winding(&pworld),
                p_node_offset,
                mat_mod.clone(),
                None,
            );
        }
    }

    let mut ghosts = Vec::new();
    for gt in &effects.ghost_trails {
        let Some(actor) = actors.get(gt.actor) else {
            continue;
        };
        for k in (1..=gt.count).rev() {
            let Some(gf) = f.checked_sub(k * gt.step_frames) else {
                continue;
            };
            let gvfx_t = if clock.has_speed_ramp() {
                clock.at(gf as f64 / fps)
            } else {
                gf as f64 / fps
            };
            if !gt.active_at(gf, start, gvfx_t) {
                continue;
            }
            let (mut world, place) = actor.timeline.at(&actor.model, clock.at(gf as f64 / fps));
            if gf >= start
                && let Some(state) = actor.snapshots.get(gf - start)
            {
                actor.physics.pose(state, &mut world, place);
            }
            let age_u = k as f64 / (gt.count + 1) as f64;
            let base_a = gt.opacity * (1. - age_u).powf(gt.fade_power);
            let tint = gt.tint.lerp(gt.end_tint, age_u) * gt.intensity;
            let tint_f = [tint.0 as f32, tint.1 as f32, tint.2 as f32];
            for (mid, mesh) in actor.model.meshes.iter().enumerate() {
                if !gt.match_meshes.is_empty() {
                    let mname = actor
                        .model
                        .names
                        .get(mesh.node)
                        .map(String::as_str)
                        .unwrap_or("");
                    if !gt.match_meshes.iter().any(|pat| mname.contains(pat)) {
                        continue;
                    }
                }
                let mut positions: Vec<V> =
                    mesh.skin(&world).into_iter().map(|p| place.pt(p)).collect();
                if gf >= start
                    && let Some(state) = actor.snapshots.get(gf - start)
                {
                    actor
                        .physics
                        .cloth(state, mid, &world, place, &mut positions);
                }
                let norms: Vec<V> = mesh
                    .skin_normals(&world)
                    .into_iter()
                    .map(|n| place.normal(n).unit())
                    .collect();
                let pos_norms: Vec<[f32; 6]> = positions
                    .iter()
                    .zip(&norms)
                    .map(|(p, n)| {
                        [
                            p.0 as f32, p.1 as f32, p.2 as f32, n.0 as f32, n.1 as f32, n.2 as f32,
                        ]
                    })
                    .collect();
                ghosts.push(crate::gpu::GpuGhostFrame {
                    static_id: static_map.actors[gt.actor][mid],
                    pos_norms,
                    winding: place.winding() * mesh.winding(&world),
                    double_sided: mesh.double_sided,
                    tint: tint_f,
                    alpha: base_a as f32,
                    rim_boost: gt.rim_boost as f32,
                    add: gt.add,
                });
            }
        }
    }

    let vfx_t = if has_ramp { clock.at(time) } else { time };
    let mut fluids = Vec::new();
    for layer in &fluid_system.layers {
        if let Some(Some(snap)) = layer.frames.get(i) {
            let cfg = &layer.config;
            let (verts, indices) =
                crate::fluid2d::build_sheet_mesh(snap, cfg.rows, cfg.settle_y as f32);
            if !verts.is_empty() && !indices.is_empty() {
                fluids.push(crate::gpu::GpuFluidDraw {
                    verts,
                    indices,
                    gas_n: snap.gas_n,
                    gas_rg: snap.gas.clone(),
                    ink_color: cfg.color.map(|v| v as f32),
                    wash_steps: cfg.wash_steps.map(|v| v as f32),
                    opacity: cfg.opacity as f32,
                    standing_clear: cfg.standing_clear.map(|v| v as f32),
                    floor_y: snap.floor_y,
                });
            }
        }
    }
    let mut vfx_quads = Vec::new();
    let vfx_tex_list = effects.textures();
    let vfx_tex_base = vfx_tex_list.as_ptr() as usize;
    let vfx_tex_stride = std::mem::size_of::<crate::material::Texture>();
    effects.draw(
        i,
        vfx_t,
        view.right,
        view.up,
        |pt| view.px_world(pt),
        |quad, sprite| {
            let d = sprite.gpu_desc();
            let (kind_id, streak_r, erosion, ink_edge) = match d.kind {
                crate::vfx::GpuSpriteKind::Ribbon => (0, 0.0f32, 0.0f32, 0.0f32),
                crate::vfx::GpuSpriteKind::Ring => (1, 0.0, 0.0, 0.0),
                crate::vfx::GpuSpriteKind::Disc => (2, 0.0, 0.0, 0.0),
                crate::vfx::GpuSpriteKind::Smoke { alpha_erosion } => {
                    (3, 0.0, alpha_erosion as f32, 0.0)
                }
                crate::vfx::GpuSpriteKind::InkPuff {
                    alpha_erosion,
                    ink_edge,
                } => (4, 0.0, alpha_erosion as f32, ink_edge as f32),
                crate::vfx::GpuSpriteKind::Streak(r) => (5, r as f32, 0.0, 0.0),
                crate::vfx::GpuSpriteKind::Beam => (6, 0.0, 0.0, 0.0),
                crate::vfx::GpuSpriteKind::Decal => (7, 0.0, 0.0, 0.0),
            };
            let tex_idx = d.texture.and_then(|t| {
                if vfx_tex_list.is_empty() {
                    None
                } else {
                    let ptr = (t as *const crate::material::Texture) as usize;
                    (ptr >= vfx_tex_base
                        && ptr < vfx_tex_base + std::mem::size_of_val(vfx_tex_list)
                        && (ptr - vfx_tex_base).is_multiple_of(vfx_tex_stride))
                    .then_some((ptr - vfx_tex_base) / vfx_tex_stride)
                }
            });
            vfx_quads.push(crate::gpu::GpuVfxQuad {
                points: quad.map(|p| p.a().map(|v| v as f32)),
                colors: d.colors.map(|c| c.a().map(|v| v as f32)),
                add: d.add,
                noise: d.noise as f32,
                edge_color: d.edge_color.map(|c| c.a().map(|v| v as f32)),
                alpha: d.alpha.map(|v| v as f32),
                longitudinal: d.longitudinal.map(|v| v as f32),
                age: d.age as f32,
                seed: d.seed,
                soft_depth: d.soft_depth as f32,
                kind_id,
                streak_r,
                erosion,
                ink_edge,
                tex_idx,
            });
        },
    );

    let mut impact_flash = None;
    let mut impact_shock = None;
    for imp in &effects.impacts {
        if f < imp.start_frame || f >= imp.start_frame + imp.duration_frames {
            continue;
        }
        let u = (f - imp.start_frame) as f64 / imp.duration_frames.max(1) as f64;
        match &imp.kind {
            crate::vfx::ImpactKind::Flash {
                mode,
                strength,
                threshold,
                contrast,
                tint,
                hero_invert,
            } => {
                impact_flash = Some(crate::gpu::GpuImpactFlash {
                    mode: match mode {
                        crate::vfx::FlashMode::Invert => 0,
                        crate::vfx::FlashMode::Flash => 1,
                        crate::vfx::FlashMode::BwSilhouette => 2,
                    },
                    strength: *strength as f32,
                    threshold: *threshold as f32,
                    contrast: *contrast as f32,
                    tint: tint.map(|t| [t.0 as f32, t.1 as f32, t.2 as f32]),
                    hero_invert: *hero_invert,
                });
            }
            crate::vfx::ImpactKind::Shockwave {
                center,
                resolved_pos,
                strength,
                radius_start,
                radius_end,
                ring_width,
                ca,
            } => {
                let [cx, cy] = if let Some(c) = center {
                    *c
                } else if let Some(p3) = resolved_pos {
                    let sp = view.space(*p3);
                    if sp.2 >= NEAR {
                        let pr = view.project(sp);
                        [
                            (pr.0 / film.ss.max(1) as f64 / w as f64).clamp(0.0, 1.0),
                            (pr.1 / film.ss.max(1) as f64 / h as f64).clamp(0.0, 1.0),
                        ]
                    } else {
                        [0.5, 0.5]
                    }
                } else {
                    [0.5, 0.5]
                };
                impact_shock = Some(crate::gpu::GpuImpactShock {
                    center_ff: [cx as f32, cy as f32],
                    radius: (radius_start + (radius_end - radius_start) * u) as f32,
                    ring_width: *ring_width as f32,
                    amp_px: (*strength * h as f64 * (1.0 - 0.65 * u)) as f32,
                    ca: *ca as f32,
                });
            }
        }
    }

    Ok((
        crate::gpu::GpuFrameInput {
            frame: f,
            time: vfx_t as f32,
            view,
            prev_view,
            lights,
            env_levels,
            local_lights,
            meshes,
            fluids,
            ghosts,
            vfx_quads,
            impact_flash,
            impact_shock,
            ext_frames: ext_passes
                .iter()
                .map(|p| p.prepare_frame(f, view.eye))
                .collect(),
        },
        pose2d_img,
    ))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn animated_ortho_scale() -> R<()> {
        let j=parse(br#"{"camera":{"projection":"ortho","distance":4},"camera_keys":[{"frame":0,"ortho_scale":2},{"frame":10,"ortho_scale":4}]}"#)?;
        let view = camera(&j, 5.0, V::default(), 1., V::default(), 120, 90)?;
        assert!(view.ortho);
        assert_eq!(view.focal, 30.);
        assert_eq!(view.project(V(0., 1., 2.)).1, 15.);
        Ok(())
    }
    #[test]
    fn unity_handedness_conversion() -> R<()> {
        let j = parse(br#"{"camera":{"pos":[3,4,5],"target":[-2,1,0],"up":[0.2,1,0]}}"#)?;
        let v = camera(&j, 0.0, V::default(), 1., V::default(), 320, 240)?;
        let row = v.track(0, 0., true);
        assert_eq!(row["pos"].numbers::<3>()?, [3., 4., -5.]);
        let q = Q::from(row["rot_quat"].numbers::<4>()?);
        assert!((q.rot(V(0., 0., 1.)) - track_vec(-v.back, true)).len() < 1e-10);
        assert!((q.rot(V::Y) - track_vec(v.up, true)).len() < 1e-10);
        Ok(())
    }

    #[test]
    fn ssr_reflects_bright_source_onto_glossy_floor() -> R<()> {
        let j = parse(br#"{"camera":{"pos":[0,1,3],"target":[0,1,0]},"ssr":0.9,"quality":"fast","tonemap":true}"#)?;
        let film = Film::new(&j, 16, 16)?;
        let view = camera(&j, 0.0, V::default(), 5., V::default(), 16, 16)?;
        let mut frame = Frame::new(&["rgb".into()], 16, 16, &film);
        for y in 0..16 {
            for x in 0..16 {
                let i = y * 16 + x;
                if y < 12 {
                    frame.z[i] = 1.0 / 6.0;
                    frame.hdr[i] = [3.0, 6.0, 4.0];
                    frame.normals[i] = [0, 0, 127];
                    frame.ssr_surf[i] = [240, 10];
                } else {
                    let floor_d = view.focal / (y as f64 + 0.5 - 8.0);
                    frame.z[i] = (1.0 / floor_d) as f32;
                    frame.hdr[i] = [0.0, 0.0, 0.0];
                    frame.normals[i] = [0, 127, 0];
                    frame.ssr_surf[i] = [10, 140];
                }
            }
        }
        frame.add_screen_space_reflections(view, &film, 16, 16, 1);
        let floor_px = frame.hdr[13 * 16 + 8];
        assert!(floor_px[0] > 0.1 && floor_px[1] > 0.2, "got {floor_px:?}");
        Ok(())
    }

    #[test]
    fn ssgi_bounces_green_floor_onto_matte_wall() -> R<()> {
        let j = parse(br#"{"camera":{"pos":[0,1,3],"target":[0,1,0]},"ssgi":1.0,"quality":"fast","tonemap":true}"#)?;
        let film = Film::new(&j, 16, 16)?;
        let view = camera(&j, 0.0, V::default(), 5., V::default(), 16, 16)?;
        let mut frame = Frame::new(&["rgb".into()], 16, 16, &film);
        for y in 0..16 {
            for x in 0..16 {
                let i = y * 16 + x;
                if y < 10 {
                    frame.z[i] = 1.0 / 3.5;
                    frame.hdr[i] = [0.0, 0.0, 0.0];
                    frame.normals[i] = [0, 0, 127];
                    frame.albedo[i] = [220, 220, 220];
                } else {
                    frame.z[i] = 1.0 / 3.2;
                    frame.hdr[i] = [0.0, 4.0, 0.0];
                    frame.normals[i] = [0, 127, 0];
                    frame.albedo[i] = [180, 180, 180];
                }
            }
        }
        frame.add_screen_space_gi(view, &film, 16, 16, 1);
        let wall_px = frame.hdr[8 * 16 + 8];
        assert!(wall_px[1] > 0.04 && wall_px[0] == 0.0, "got {wall_px:?}");
        Ok(())
    }

    #[test]
    fn parallel_opaque_visibility_raster_matches_reference_mesh() -> R<()> {
        let j = parse(
            br#"{
            "camera":{"pos":[0,1.2,3.5],"target":[0,0.8,0]},
            "quality":"balanced",
            "floor":false,
            "tonemap_mode":"agx",
            "ssr":0.5,
            "ssgi":0.4,
            "point_lights":[{"pos":[0.3,2.0,1.5],"color":[0.8,1.0,0.9],"intensity":2.5,"range":6.0}]
        }"#,
        )?;
        let film = Film::new(&j, 64, 48)?;
        let view = camera(&j, 0.0, V::default(), 5., V::default(), 64, 48)?;
        let mesh = crate::model::Mesh {
            targets: vec![],
            defaults: vec![],
            material: None,
            double_sided: false,
            uv: vec![],
            node: 0,
            verts: vec![
                V(-1.5, 0., -1.5),
                V(1.5, 0., -1.5),
                V(1.5, 0., 1.5),
                V(-1.5, 0., 1.5),
                V(-0.4, 0., 0.),
                V(0.4, 0., 0.),
                V(0.0, 1.3, 0.),
            ],
            normals: vec![
                V::Y,
                V::Y,
                V::Y,
                V::Y,
                V(0., 0., 1.),
                V(0., 0., 1.),
                V(0., 0., 1.),
            ],
            colors: vec![],
            shell_mask: vec![],
            triangles: vec![[0, 1, 2], [0, 2, 3], [4, 5, 6]],
            weights: vec![],
            binds: vec![],
        };
        let geom = [Geometry {
            mesh: &mesh,
            filtered_tris: None,
            paint: None,
            mat_mod: crate::material::FrameMatMod::default(),
            tint: None,
            positions: std::borrow::Cow::Borrowed(&mesh.verts),
            normals: mesh.normals.clone(),
            diag_curv: None,
            diag_razor: None,
            mid: 0,
            offset: 0,
            winding: 1.,
            is_env: false,
        }];

        let local = LocalLights::parse(&j)?.resolve(0, |_, _| unreachable!())?;
        let mut seq_frame = Frame::new(&["rgb".into()], view.w, view.h, &film);
        seq_frame.prepare_environment(view, Style::legacy(), &film, 0.0);
        seq_frame.local = local.clone();
        seq_frame.mesh(
            geom[0].mesh,
            &mesh.triangles,
            None,
            &geom[0].mat_mod,
            &geom[0].positions,
            &geom[0].normals,
            view,
            Style::legacy(),
            0,
            1.,
            0,
            0.,
            3.,
            &film,
            None,
        );
        seq_frame.resolve(&film, view, None, 0, 0.0, &geom, Style::legacy(), &[]);

        let mut par_frame = Frame::new(&["rgb".into()], view.w, view.h, &film);
        par_frame.prepare_environment(view, Style::legacy(), &film, 0.0);
        par_frame.local = local;
        draw(
            &mut par_frame,
            &geom,
            view,
            Style::legacy(),
            &film,
            V::default(),
            3.,
            0.,
        );
        par_frame.resolve(&film, view, None, 0, 0.0, &geom, Style::legacy(), &[]);

        let seq_rgb = &seq_frame
            .images
            .iter()
            .find(|(n, _)| n == "rgb")
            .unwrap()
            .1
            .rgb;
        let par_rgb = &par_frame
            .images
            .iter()
            .find(|(n, _)| n == "rgb")
            .unwrap()
            .1
            .rgb;
        assert_eq!(seq_rgb, par_rgb);
        Ok(())
    }
}
