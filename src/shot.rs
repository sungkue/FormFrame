use crate::{
    Output, R, fail,
    film::Film,
    image::Image,
    json::*,
    material::{Materials, Surface},
    math::*,
    model::Model,
    render_types::{Lights, NEAR, Style, View},
    shadow::{LocalShadow, Shadow},
};
mod camera;
pub(crate) mod camera_moves;
mod clock;
mod coupled;
pub(crate) mod direct;
pub(crate) mod facts;
mod frame_ir;
mod frame_probe;
mod frames;
mod mat_eval;
mod meter;
mod output_plan;
mod physics_link;
mod renderer;
mod report;
mod scene;
mod screen_fx;
mod sensors;
mod simulate;
mod skin;
mod views;
mod world;
#[cfg(test)]
use camera::camera;
pub use camera::tracks_only;
pub(crate) use camera::{
    SubjectFrame, evaluate_camera, evaluate_posed_camera, shot_size_fields, track_vec,
};
pub(crate) use frame_ir::{StaticActorIR, StaticSceneIR};
use mat_eval::prepare_look;
use output_plan::OutputPlan;
use renderer::Renderer;
pub(crate) use report::{estimate as estimate_cost, recommendations, summarize_shot};
use scene::Scene;
pub(crate) use sensors::{check_report_keys, sheet_path, sig};
use simulate::Vfx;
use skin::{PlacedRows, Skin, gpu_rows};
use std::{
    borrow::Cow,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use views::{CameraRig, Lighting, Subject, Tracks, Views};
use world::World;
pub use world::{TRACK_OUTPUTS, track_output};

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
    /// `flight_6dof` solver track behind the anchor, for `trajectory_out` solver state.
    flight: Option<FlightTrack>,
    skeleton: Vec<(usize, Option<usize>)>,
    shell_meta: Option<crate::shell::ShellAssetMeta>,
    shell_states: Vec<crate::shell::ShellFrameState>,
    fp_hide_mesh: Vec<bool>,
    fp_filtered_tris: camera::FilteredTriangles,
}
impl Actor {
    // The snapshot index is relative to the shot, even when the actor clock is held.
    fn apply_snapshot(
        &self,
        i: usize,
        world: &mut crate::model::World,
        place: M,
    ) -> Option<&crate::physics::State> {
        let state = self.snapshots.get(i)?;
        self.physics.pose(state, world, place);
        Some(state)
    }

    /// Material keys of mesh `mid`; None when the rig or a key hides it.
    fn visible_mod(&self, mid: usize, key_frame: f64) -> Option<crate::material::FrameMatMod> {
        if self.fp_hide_mesh.get(mid).copied() == Some(true) {
            return None;
        }
        Some(self.mat_keys.evaluate(mid, key_frame)).filter(|m| m.visible)
    }

    fn posed_mesh(
        &self,
        mid: usize,
        world: &crate::model::World,
        place: M,
        state: Option<&crate::physics::State>,
        normal: impl Fn(V) -> V,
    ) -> R<Skin> {
        let mut skin = Skin::placed(&self.model, mid, world, place, &normal)?;
        if let Some(state) = state {
            self.physics
                .cloth(state, mid, world, place, &mut skin.positions);
            if let Some(normals) = self.physics.sheet_normals(state, mid) {
                skin.normals = normals.map(normal).collect();
            }
        }
        Ok(skin)
    }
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
struct Frame {
    images: Vec<(String, Image)>,
    pub(super) hdr: Vec<[f32; 3]>,
    has_emitter: bool,
    emission: Vec<[f32; 3]>,
    pub(super) local: Vec<crate::render_types::LocalLight>,
    pub(super) local_shadows: Vec<Option<LocalShadow>>,
    /// Depth seen from straight above: what keeps rain off `RainFilm` surfaces.
    rain_cover: Option<Shadow>,
    rain_time: f64,
    environment: Option<crate::render_types::Environment>,
    pub(super) z: Vec<f32>,
    pub(super) normals: Vec<[i8; 3]>,
    pub(super) ssr_surf: Vec<[u8; 2]>,
    pub(super) albedo: Vec<[u8; 3]>,
    pub(super) mask_id: Vec<u16>,
    pub(super) hero_mask: Vec<u8>,
    /// Node offset of the `hero_actor` draws: `hero_mask` holds the pixels they cover.
    hero_offset: usize,
    /// `frames_report` pixel slot per sample, row frames only (else empty): 0 nothing opaque, 1..=29 listed actor,
    /// 30 opaque non-actor, 31 actor without a slot.
    actor_slot: Vec<u8>,
    /// `frames_report` sprite fragments per emitter id (I12), row frames only (else empty: no counting).
    pub(super) frags: Vec<u32>,
    pub(super) vfx_cover: Vec<u8>,
    pub(super) diag_n: Vec<[f32; 3]>,
    pub(super) diag_curv: Vec<f32>,
    pub(super) actor_motions: Vec<crate::film::ActorMotionSpan>,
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
        let mask_id = if (film.outline.is_some() || film.has_actor_motion_blur()) && !hdr.is_empty()
        {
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
            hero_offset: 0,
            actor_slot: Vec::new(),
            frags: Vec::new(),
            vfx_cover,
            diag_n,
            diag_curv,
            actor_motions: Vec::new(),
            readability: None,
            hdr,
            has_emitter: false,
            emission: Vec::new(),
            local: Vec::new(),
            local_shadows: Vec::new(),
            rain_cover: None,
            rain_time: 0.,
            environment: None,
            normals: if need_n { vec![[0; 3]; w * h] } else { vec![] },
            z: vec![0.; w * h],
        }
    }
    fn effect_quad(&mut self, quad: crate::vfx::Quad, sprite: crate::vfx::Sprite, view: View) {
        let uv = quad.uv;
        let corners = quad.points.map(|p| view.space(p));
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
                    let sd = sprite.soft_depth();
                    let soft = sd > 0. && opaque > 0.;
                    let fade = if soft {
                        let scene_d = 1. / f64::from(opaque);
                        let frag_d = if view.ortho { d } else { 1. / d };
                        let t = ((scene_d - frag_d).max(0.) / sd).clamp(0., 1.);
                        t * t * (3. - 2. * t)
                    } else {
                        1.
                    };
                    // the GPU query's rule: past the depth test and not faded out by soft depth
                    if fade > 0.
                        && let Some(n) = self.frags.get_mut(sprite.emitter())
                    {
                        *n += 1;
                    }
                    // shortcut: lit sprites are shaded flat on the CPU path, build a PixelLight from the stage lights when CPU lit sprites matter
                    let light = crate::vfx::PixelLight {
                        irradiance: &|_, _| V(1., 1., 1.),
                        key_dir: V::Y,
                        key_radiance: V::default(),
                        to_eye: V(0., 0., 1.),
                    };
                    let (color, mut alpha, mut dst) = sprite.shade(uv.0, uv.1, &light);
                    if alpha <= 0. {
                        continue;
                    }
                    if soft {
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
        let expanded = snap.expand(cfg);
        let snap = expanded.as_ref().unwrap_or(snap);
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

        for tri_idx in indices.as_chunks::<3>().0 {
            let vtx = tri_idx.map(|i| verts[i as usize]);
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
                        let [gas_r, gas_h] = crate::fluid2d::sample_gas_bilinear(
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
                        let (alpha, ink, ink_enc) = if cfg.volumetric {
                            let step = 1.0 / snap.gas_n as f64;
                            let grad = |u, v| {
                                (crate::fluid2d::sample_gas_bilinear(&snap.gas, snap.gas_n, [u, v])
                                    [0]
                                    - gas_r)
                                    / (step * f64::from(snap.size_m))
                            };
                            let slope = [grad(uv.0 + step, uv.1), grad(uv.0, uv.1 + step)];
                            let color =
                                mist::mist_light(gas_r, gas_h / gas_r, slope, [uv.0, uv.1], ink);
                            let alpha = -(-gas_r * cfg.opacity).exp_m1();
                            (
                                alpha,
                                color,
                                color.map(|v| crate::material::encode(v) * 255.0),
                            )
                        } else {
                            (
                                crate::fluid2d::eval_wash_alpha(
                                    gas_r,
                                    [wp.0, wp.2],
                                    cfg.wash_steps,
                                    cfg.opacity,
                                    cfg.standing_clear,
                                    scene_y,
                                    f64::from(snap.floor_y),
                                ),
                                ink,
                                ink_enc,
                            )
                        };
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
        self.rain_time = time as f64;
        if !self.hdr.is_empty() {
            let rig = view
                .lights
                .unwrap_or_else(|| Lights::preset(style, film.exposure, view.basis(), true));
            self.environment = Some(film.reflections(rig, time));
            if let Some(atmo) = film.sky_atmosphere() {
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
                            let eye = if view.ortho {
                                view.back
                            } else {
                                (view.eye - p).unit()
                            };
                            let mut wn = view.world_normal(normal);
                            if wn.dot(eye) < 0. {
                                wn = -wn;
                            }
                            let geometric = wn;
                            if let Some((t, b)) = basis {
                                let t = (t - wn * wn.dot(t)).unit();
                                let bt = wn.cross(t);
                                let mapped = t * surface.n.0
                                    + bt * (bt.dot(b).signum() * surface.n.1)
                                    + wn * surface.n.2;
                                if mapped.dot(mapped) > 1e-12 {
                                    wn = mapped.unit();
                                }
                            }
                            if film.npr.active() {
                                surface.npr = film.npr;
                            }
                            if let Some(m) = paint {
                                m.procedural(
                                    mid,
                                    p,
                                    &mut surface,
                                    &mut wn,
                                    eye,
                                    self.rain_time,
                                    || {
                                        self.rain_cover
                                            .as_ref()
                                            .map_or(1., |r| r.exposure(p, geometric))
                                    },
                                );
                            }
                            wn = crate::material::visible_normal(wn, geometric, eye);
                            normal = view.normal(wn);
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
                            let n = if !film.pbr && normal.2 < 0. {
                                -normal
                            } else {
                                normal
                            };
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
                            self.hero_mask[i] = u8::from(node_offset == self.hero_offset);
                        }
                        if !blend && !self.diag_n.is_empty() {
                            let n_f = if !film.pbr && normal.2 < 0.0 {
                                -normal
                            } else {
                                normal
                            };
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
    ) -> R<()> {
        if effects.ghost_trails.is_empty()
            || (self.hdr.is_empty() && !self.images.iter().any(|(n, _)| n == "rgb"))
        {
            return Ok(());
        }
        let w = view.w;
        let h = view.h;
        if w == 0 || h == 0 {
            return Ok(());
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
                let gvfx_t = clock.world_at(gf as f64 / fps);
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
                    let Skin {
                        mut positions,
                        normals: norms,
                    } = Skin::placed(&actor.model, mid, &world, place, |n| view.normal(n))?;
                    if gf >= start
                        && let Some(state) = actor.snapshots.get(gf - start)
                    {
                        actor
                            .physics
                            .cloth(state, mid, &world, place, &mut positions);
                    }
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
        Ok(())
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
                                let v = (px[c] as f64 / 255.) * (1. - *strength)
                                    + target[c].clamp(0., 1.) * *strength;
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
                    let Some([cx, cy]) = shockwave_center(*center, *resolved_pos, view, ss, w, h)
                    else {
                        continue;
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
        readability: bool,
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
            let mut actor_slot = if !self.actor_slot.is_empty() {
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
            if !actor_slot.is_empty() {
                crate::parallel::rows(&mut actor_slot, w, |y, row| {
                    for (x, s) in row.iter_mut().enumerate() {
                        *s = self.actor_slot[closest(samples(y * w + x))];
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
            self.actor_slot = actor_slot;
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
            let contact_light = if let Some(rig) = view.lights {
                let dir_idx = (rig.intensity[0] > 1e-4).then_some(0).or_else(|| {
                    (1..3)
                        .filter(|&i| rig.intensity[i] > 1e-4)
                        .max_by(|&a, &b| rig.intensity[a].total_cmp(&rig.intensity[b]))
                });
                if let Some(di) = dir_idx {
                    crate::film::ContactLight::Directional(view.normal(rig.dir[di]))
                } else if let Some(l) = self
                    .local
                    .iter()
                    .filter(|l| l.intensity() > 1e-4)
                    .max_by(|a, b| a.intensity().total_cmp(&b.intensity()))
                {
                    crate::film::ContactLight::Local(view.normal(l.pos() - view.eye))
                } else {
                    crate::film::ContactLight::Off
                }
            } else {
                crate::film::ContactLight::Directional(view.normal(view.key()))
            };
            film.post(
                rgb,
                &mut self.hdr,
                &self.z,
                &self.normals,
                &self.mask_id,
                &self.emission,
                crate::film::FilmView {
                    focus: view.focus,
                    aperture: view.aperture,
                    fog_key: view.lights.and_then(|l| l.fog),
                    bloom_key: view.lights.and_then(|l| l.bloom),
                    center_depth: view.center_depth(),
                    focal: view.focal / ss as f64,
                    ortho: view.ortho,
                    key: view.normal(view.key()),
                    contact_light: Some(contact_light),
                    exposure: view.lights.map_or(film.exposure, |l| l.exposure),
                    frame,
                    time,
                    cur_cam: Some(camera_basis(&view, ss)),
                    prev_cam: prev_view.map(|pv| camera_basis(&pv, ss)),
                    actor_motions: std::mem::take(&mut self.actor_motions),
                },
            );
            let is_impact_flash =
                Self::apply_impact_frames(rgb, &self.hero_mask, impacts, frame, view, ss);
            if readability {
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
        optical_scene: Option<&crate::material::OpticalScene>,
    ) {
        const STRIP_H: usize = 16;
        let w = view.w;
        let h = view.h;
        if w == 0 || h == 0 || opaque_indices.is_empty() {
            return;
        }
        let num_strips = h.div_ceil(STRIP_H);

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
            let refracting = paint.is_some_and(|m| m.optics(mid).is_some());
            let emitter =
                film.occludes() && !self.hdr.is_empty() && paint.is_some_and(|m| m.emits(mid));
            let alpha_test =
                paint.is_some_and(|m| refracting || m.alpha_test_eval(mid, &g.mat_mod));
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
                    if area.abs() < 1e-10
                        || (!refracting && !g.mesh.double_sided && area * g.winding >= 0.)
                    {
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
        let use_actor_slot = !self.actor_slot.is_empty();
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
        let mut slot_bands: Vec<&mut [u8]> = if use_actor_slot {
            self.actor_slot.chunks_mut(strip_elems).collect()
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
            actor_slot: Option<&'a mut [u8]>,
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
            let slot_slice = if use_actor_slot {
                slot_bands.pop()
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
                    actor_slot: slot_slice,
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
        let rain_time = self.rain_time;
        let rain_cover_ref = self.rain_cover.as_ref();
        let clipped_ref = &clipped;
        let key = view.key();
        let hero_offset = self.hero_offset;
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
                                || (m.optics(g.mid).is_some()
                                    && m.surface_alpha_eval(
                                        g.mid, tri, bar.1, bar.2, &g.mat_mod, vcol, ct.front,
                                    ) == 0.)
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
                    let mut coverage = 1.;
                    let mut surface = if let Some(m) = paint {
                        let Some((s, alpha, edge_b)) =
                            m.surface_eval(mid, tri, bar.1, bar.2, &g.mat_mod, vcol, ct.front)
                        else {
                            continue;
                        };
                        eb = edge_b;
                        coverage = alpha;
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
                    let eye = if view.ortho {
                        view.back
                    } else {
                        (view.eye - p).unit()
                    };
                    let mut wn = view.world_normal(normal);
                    if wn.dot(eye) < 0. {
                        wn = -wn;
                    }
                    let geometric = wn;
                    if let Some((t, b)) = ct.basis {
                        let t = (t - wn * wn.dot(t)).unit();
                        let bt = wn.cross(t);
                        let mapped = t * surface.n.0
                            + bt * (bt.dot(b).signum() * surface.n.1)
                            + wn * surface.n.2;
                        if mapped.dot(mapped) > 1e-12 {
                            wn = mapped.unit();
                        }
                    }
                    if film.npr.active() {
                        surface.npr = film.npr;
                    }
                    if let Some(m) = paint {
                        m.procedural(mid, p, &mut surface, &mut wn, eye, rain_time, || {
                            rain_cover_ref.map_or(1., |r| r.exposure(p, geometric))
                        });
                    }
                    wn = crate::material::visible_normal(wn, geometric, eye);
                    normal = view.normal(wn);
                    if let Some(m) = paint {
                        m.finalize_surface(mid, &g.mat_mod, vcol, eb, &mut surface);
                    }
                    if let (Some(env), Some(hdr)) = (env_ref, sw.hdr.as_deref_mut()) {
                        let shade = |surface: &Surface| {
                            surface.shade(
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
                            )
                        };
                        hdr[li] = if let Some(scene) = optical_scene
                            && let Some(o) = paint.and_then(|m| m.optics(mid))
                        {
                            // Unit reflectance reuses the PBR light + environment calculation.
                            // The optical interface applies its own Fresnel weighting per channel.
                            let mut mirror = Surface::clay();
                            mirror.base = [0.; 3];
                            mirror.rough = surface.rough;
                            mirror.dielectric = 1.;
                            mirror.ao = surface.ao;
                            mirror.glint_cap = surface.glint_cap;
                            let color = scene.shade(
                                o,
                                crate::material::OpticalHit {
                                    origin: sw.y0 * w + li,
                                    entering: ct.front,
                                    p,
                                    n: wn,
                                    surface: &surface,
                                    reflected: shade(&mirror),
                                    coverage,
                                },
                            );
                            surface.base = [0.; 3];
                            surface.metal = 0.;
                            surface.dielectric = ((o.ior - 1.) / (o.ior + 1.)).powi(2);
                            color
                        } else {
                            shade(&surface)
                        };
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
                    let n = if !film.pbr && normal.2 < 0. {
                        -normal
                    } else {
                        normal
                    };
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
                    h_buf[li] = u8::from(g.offset == hero_offset);
                }
                if let Some(s_buf) = sw.actor_slot.as_deref_mut() {
                    s_buf[li] = g.slot;
                }
                if let Some(dn_buf) = sw.diag_n.as_deref_mut() {
                    let n_f = if !film.pbr && normal.2 < 0.0 {
                        -normal
                    } else {
                        normal
                    };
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
    /// Pixel slot of this draw on `frames_report` row frames (`Sensors::slot_of_offset(offset)`), else 0.
    slot: u8,
    winding: f64,
    is_env: bool,
    /// `instances[].cast_shadows`; true for everything else.
    cast_shadows: bool,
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
    let is_local_caster = |g: &Geometry| {
        g.cast_shadows
            && !g
                .paint
                .is_some_and(|p| p.is_blend(g.mid) || p.emits(g.mid) || p.optics(g.mid).is_some())
            && g.mat_mod.opacity >= 1.0
    };
    let is_static_local_caster = |g: &Geometry| {
        g.is_env
            && is_local_caster(g)
            && !g
                .paint
                .is_some_and(|p| p.alpha_test_eval(g.mid, &g.mat_mod))
    };
    let mut local_cached = Vec::new();
    let mut has_dynamic_local = false;
    let mut local_shadows = if film.pbr
        && !frame.hdr.is_empty()
        && frame.local.iter().any(|l| l.cast_shadows())
    {
        let has_static_local = geometry.iter().any(is_static_local_caster);
        has_dynamic_local = geometry
            .iter()
            .any(|g| is_local_caster(g) && !is_static_local_caster(g));
        let static_scene_hash = has_static_local.then(|| {
            let mut h = 0xcbf2_9ce4_8422_2325_u64;
            let mut feed = |bytes: &[u8]| {
                for &b in bytes {
                    h ^= u64::from(b);
                    h = h.wrapping_mul(0x0100_0000_01b3);
                }
            };
            for g in geometry.iter().filter(|g| is_static_local_caster(g)) {
                feed(&(g.positions.len() as u64).to_le_bytes());
                for p in g.positions.iter() {
                    feed(&p.0.to_bits().to_le_bytes());
                    feed(&p.1.to_bits().to_le_bytes());
                    feed(&p.2.to_bits().to_le_bytes());
                }
                let tris = g.tris();
                feed(&(tris.len() as u64).to_le_bytes());
                for t in tris {
                    for &idx in t {
                        feed(&(idx as u64).to_le_bytes());
                    }
                }
                feed(&[0u8]); // alpha_test = false
            }
            h
        });
        local_cached.reserve(frame.local.len());
        frame
            .local
            .iter()
            .map(|l| {
                if !l.cast_shadows() {
                    local_cached.push(false);
                    return None;
                }
                let mut map =
                    LocalShadow::new(l.pos(), l.dir(), l.range(), l.cone(), l.shadow_size());
                let mut used_cache = false;
                if let Some(scene_hash) = static_scene_hash {
                    let tan_half_fov = if let Some([_, outer_cos]) = l.cone()
                        && outer_cos >= 0.35
                    {
                        ((1. - outer_cos * outer_cos).max(0.).sqrt() / outer_cos).max(0.05) * 1.04
                    } else {
                        // Negative sign distinguishes 6-face point cubemaps from 1-face spots.
                        -1.03
                    };
                    let key = crate::shadow::StaticShadowKey {
                        scene_hash,
                        light_transform_hash: crate::shadow::StaticShadowKey::light_transform_hash(
                            l.shadow_size(),
                            l.pos(),
                            l.dir(),
                            tan_half_fov,
                            l.range(),
                        ),
                    };
                    if let Ok((faces, _)) =
                        crate::shadow::cached_static_perspective_faces(key, || {
                            let mut base = LocalShadow::new(
                                l.pos(),
                                l.dir(),
                                l.range(),
                                l.cone(),
                                l.shadow_size(),
                            );
                            for face in base.faces_mut() {
                                for g in geometry.iter().filter(|g| is_static_local_caster(g)) {
                                    face.caster(&g.positions, g.tris(), None, g.mid);
                                }
                            }
                            Ok(base.faces_mut().to_vec())
                        })
                        && faces.len() == map.faces_mut().len()
                    {
                        for (dst, cached) in map.faces_mut().iter_mut().zip(faces.iter()) {
                            *dst = cached.clone();
                        }
                        used_cache = true;
                    }
                }
                local_cached.push(used_cache);
                Some(map)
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
    let rained = film.pbr
        && geometry
            .iter()
            .any(|g| g.paint.is_some_and(|p| p.has_rain_film(g.mid)));
    // Vertical rain; sized like the key shadow, with a floor so `shadow_size: 0` still has shelter.
    let mut rain_cover = rained.then(|| {
        Shadow::new(
            film.shadow.max(512),
            V::Y,
            geometry.iter().flat_map(|g| g.positions.iter().copied()),
            view.shadow_region(),
        )
    });

    {
        enum ShadowTask<'a> {
            Rain(&'a mut Shadow),
            Dir(&'a mut Shadow),
            Local(&'a mut crate::shadow::PerspectiveShadow, bool),
        }
        let mut tasks = Vec::new();
        if let Some(dir_map) = shadows.as_mut() {
            tasks.push(ShadowTask::Dir(dir_map));
        }
        if let Some(map) = rain_cover.as_mut() {
            tasks.push(ShadowTask::Rain(map));
        }
        for (slot, &skip_static) in local_shadows.iter_mut().zip(local_cached.iter()) {
            if let Some(map) = slot.as_mut()
                && (!skip_static || has_dynamic_local)
            {
                for face in map.faces_mut() {
                    tasks.push(ShadowTask::Local(face, skip_static));
                }
            }
        }
        let casters = || geometry.iter().filter(|g| g.cast_shadows);
        let run_task = |task: ShadowTask<'_>| match task {
            ShadowTask::Rain(map) => {
                for g in casters() {
                    if g.paint.is_some_and(|p| {
                        p.is_blend(g.mid) || p.optics(g.mid).is_some() || p.lets_rain_through(g.mid)
                    }) || g.mat_mod.opacity < 1.0
                    {
                        continue;
                    }
                    map.caster(&g.positions, g.tris(), None, g.mid);
                }
            }
            ShadowTask::Dir(map) => {
                for g in casters() {
                    if g.paint
                        .is_some_and(|p| p.is_blend(g.mid) || p.optics(g.mid).is_some())
                        || g.mat_mod.opacity < 1.0
                    {
                        continue;
                    }
                    let paint = g.paint.map(|p| (p, &g.mat_mod));
                    map.caster(&g.positions, g.tris(), paint, g.mid);
                }
            }
            ShadowTask::Local(face, skip_static) => {
                for g in casters() {
                    if !is_local_caster(g) || (skip_static && is_static_local_caster(g)) {
                        continue;
                    }
                    let paint = g.paint.map(|p| (p, &g.mat_mod));
                    face.caster(&g.positions, g.tris(), paint, g.mid);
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
    frame.rain_cover = rain_cover;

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
    let mut glass_indices = Vec::new();
    let mut blended = Vec::new();
    let mut blended_camera: Vec<Option<Vec<V>>> = vec![None; geometry.len()];
    for (index, g) in geometry.iter().enumerate() {
        if g.paint.is_some_and(|p| p.optics(g.mid).is_some()) {
            if g.mat_mod.opacity > 0. {
                glass_indices.push(index);
            }
        } else if g.paint.is_some_and(|p| p.is_blend(g.mid)) || g.mat_mod.opacity < 1.0 {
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
        None,
    );
    if !glass_indices.is_empty() {
        let scene = (!frame.hdr.is_empty()).then(|| crate::material::OpticalScene {
            hdr: frame.hdr.clone(),
            depth: frame.z.clone(),
            view,
        });
        frame.draw_opaque_parallel(
            geometry,
            &glass_indices,
            view,
            style,
            ground,
            radius,
            film,
            shadows.as_ref(),
            scene.as_ref(),
        );
    }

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
        actor_range: [focus - radius, focus + radius],
        focus,
        aperture: 0.0,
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
            slot: 0,
            winding: mesh.winding(world),
            is_env: false,
            cast_shadows: true,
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
    frame.resolve(
        film,
        view,
        None,
        frame_index,
        0.0,
        &geometry,
        style,
        &[],
        false,
    );
    frame.images.pop().unwrap().1
}

pub(crate) fn view_from_camera_spec(
    m: &Model,
    world: &crate::model::World,
    cam_spec: &J,
    (w, h): (usize, usize),
    view_name: &str,
    lo: V,
    hi: V,
) -> R<View> {
    let center = lo.lerp(hi, 0.5);
    let extent = hi - lo;
    let radius = (hi - center).len().max(0.01);
    let body = crate::body::Body::resolve(m, &J::Null, "rig_roles").unwrap_or_default();
    let subj = SubjectFrame::from_actor(
        m,
        &body,
        world,
        crate::math::Tr::default().mat(),
        lo,
        hi,
        None,
    );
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
    evaluate_camera(&wrapper, 0.0, 30.0, &subj, V::default(), w, h, None, &[])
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
            slot: 0,
            winding: mesh.winding(world),
            is_env: false,
            cast_shadows: true,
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
/// What a shot writes: one PNG still with `frame`, a directory of PNGs for png_seq, otherwise MP4.
pub(crate) fn output_ext(j: &J) -> Option<&'static str> {
    if j["frame"] != J::Null {
        Some("png")
    } else if j["format"].s().ok() == Some("png_seq") {
        None
    } else {
        Some("mp4")
    }
}
pub fn batch_path(j: &J, folder: &Path, id: &str) -> PathBuf {
    match output_ext(j) {
        Some("mp4") => folder.join("video").join(format!("{id}.mp4")),
        Some(ext) => folder.join("sheets").join(format!("{id}.{ext}")),
        None => folder.join("sheets").join(id),
    }
}
pub(crate) fn path(out: &Path, name: &str, i: usize) -> R<PathBuf> {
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
pub(crate) fn sidecars(j: &J) -> impl Iterator<Item = &str> {
    let sub = &j["ui"]["subtitles"];
    [
        &j["probe_json"],
        &j["facts_out"],
        &sub["srt_out"],
        &sub["vtt_out"],
    ]
    .into_iter()
    .filter_map(|p| p.s().ok())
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
    for field in [
        "camera_track",
        "light_track",
        "state_out",
        "events_out",
        "trajectory_out",
        "sheet",
    ] {
        if let Ok(p) = result[field].s() {
            paths.push(PathBuf::from(p));
        }
    }
    paths.extend(sidecars(j).map(PathBuf::from));
    Ok(paths)
}
struct Movie {
    child: Child,
    out: Option<Output>,
    profile: crate::media::EncodingProfile,
    /// FIFO to a writer thread that owns ffmpeg's stdin, so encoder backpressure does not stall rendering.
    queue: Option<std::sync::mpsc::SyncSender<Vec<u8>>>,
    writer: Option<std::thread::JoinHandle<std::io::Result<()>>>,
}
impl Drop for Movie {
    fn drop(&mut self) {
        drop(self.queue.take());
        let _ = self.child.kill();
        if let Some(w) = self.writer.take() {
            let _ = w.join();
        }
        let _ = self.child.wait();
    }
}
impl Movie {
    // NVENC can block on the third input frame during startup. Keep the same byte cap.
    fn queue_depth(w: usize, h: usize, fps: f64, codec: &str) -> usize {
        let seconds = if codec == "h264_nvenc" { 4. } else { 1. };
        ((fps * seconds).ceil() as usize).min((160 << 20) / (w * h * 3).max(1))
    }
    /// Hands one frame to the writer in order; a dead writer surfaces the encoder failure.
    fn write(&mut self, rgb: &[u8]) -> R<()> {
        let queue = self.queue.as_ref().ok_or("encoder closed")?;
        if queue.send(rgb.to_vec()).is_err() {
            self.close()?;
            return Err("encoder closed".into());
        }
        Ok(())
    }
    /// Drains queued frames, closes stdin and waits for ffmpeg to succeed.
    fn finish(&mut self) -> R<()> {
        self.close()?;
        if !self.child.wait()?.success() {
            return self.encoding_failed();
        }
        Ok(())
    }
    fn close(&mut self) -> R<()> {
        drop(self.queue.take());
        if let Some(w) = self.writer.take()
            && w.join().map_err(|_| "encoder writer panicked")?.is_err()
        {
            return self.encoding_failed();
        }
        Ok(())
    }
    fn encoding_failed(&self) -> R<()> {
        // cancellation kills ffmpeg, which says nothing about the encoder
        crate::system::check_canceled()?;
        // a stale cached hardware encoder must not fail every later run
        crate::media::invalidate_encoder_cache(self.profile);
        crate::fail_hint(
            "shot encoding failed; check codec and audio availability (encoder cache cleared, retry re-probes)",
            crate::media::FF_HINT,
        )
    }
    fn open(
        p: &Path,
        j: &J,
        w: usize,
        h: usize,
        fps: f64,
        audio_frames: Option<usize>,
        codec: &[&str],
    ) -> R<Self> {
        let profile = crate::media::EncodingProfile::from_job(j);
        let out = Output::new(p)?;
        let mut cmd = Command::new(crate::media::ffmpeg());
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
        if let Some(frames) = audio_frames
            && let Ok(file) = j["audio"].s()
        {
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
            ]);
            if profile == crate::media::EncodingProfile::Legacy {
                cmd.arg("-shortest");
            } else {
                cmd.args(["-t", &(frames as f64 / fps).to_string()]);
            }
            cmd.args(profile.aac());
        } else {
            cmd.arg("-an");
        }
        if j["low_latency_encode"] == J::Bool(true) && codec[0] == "h264_nvenc" {
            // Avoid lookahead and B-frame reordering on the live capture path.
            cmd.args([
                "-filter_threads",
                "2",
                "-c:v",
                "h264_nvenc",
                "-preset",
                "p4",
                "-tune",
                "ll",
                "-rc",
                "vbr",
                "-cq",
                "14",
                "-b:v",
                "0",
                "-rc-lookahead",
                "0",
                "-bf",
                "0",
                "-delay",
                "0",
            ]);
        } else {
            cmd.args(["-filter_threads", "1", "-c:v"]).args(codec);
        }
        if profile == crate::media::EncodingProfile::Legacy && codec[0] == "libx264" {
            cmd.args(["-tune", "zerolatency"]);
        }
        let child = cmd
            .args(["-threads", "1", "-pix_fmt", "yuv420p", "-f", "mp4", "-y"])
            .arg(&out.tmp)
            .stdin(Stdio::piped())
            .spawn()
            .map_err(crate::media::launch_error)?;
        let mut movie = Self {
            child,
            out: Some(out),
            profile,
            queue: None,
            writer: None,
        };
        crate::system::track_child(&movie.child, !matches!(codec[0], "libx264" | "mpeg4"))?;
        let mut stdin = movie.child.stdin.take().ok_or("encoder stdin missing")?;
        let (queue, frames) =
            std::sync::mpsc::sync_channel::<Vec<u8>>(Self::queue_depth(w, h, fps, codec[0]));
        movie.queue = Some(queue);
        movie.writer = Some(std::thread::Builder::new().spawn(move || {
            for frame in frames {
                std::io::Write::write_all(&mut stdin, &frame)?;
            }
            Ok(())
        })?);
        Ok(movie)
    }
}
pub fn dimensions(j: &J) -> R<(usize, usize)> {
    let s = j["size"].opt_u(512)?;
    let w = j["width"].opt_u(s)?;
    let h = j["height"].opt_u(s)?;
    crate::render_types::dimensions(w, h)?;
    Ok((w, h))
}
type FlightTrack = Arc<crate::dynamics::flight_trajectory::InMemoryFlightTrack>;
type ActorAnchors = (
    Vec<Option<crate::ext::WorldTransformFn>>,
    Vec<Option<FlightTrack>>,
    Option<f64>,
);

pub(crate) fn prepare_ext_anchors(
    j: &J,
    specs: &[&J],
    labels: &[String],
    fps: f64,
) -> R<ActorAnchors> {
    initial_anchors(j, specs, labels, fps, true)
}

fn initial_anchors(
    j: &J,
    specs: &[&J],
    labels: &[String],
    fps: f64,
    binding: bool,
) -> R<ActorAnchors> {
    let mut anchored: Vec<Option<crate::ext::WorldTransformFn>> = vec![None; labels.len()];
    let mut flights: Vec<Option<FlightTrack>> = vec![None; labels.len()];
    let mut flight_ms = None;
    for ((dst, flight), spec) in anchored.iter_mut().zip(&mut flights).zip(specs) {
        if spec["flight_6dof"] != J::Null {
            let (anchor, track, ms) =
                crate::ext::flight_anchor(&crate::shot_beats::solver_spec(spec, "flight_6dof")?)?;
            *dst = Some(anchor);
            *flight = Some(track);
            *flight_ms.get_or_insert(0.0) += ms;
        }
    }
    if let Some(reg) = crate::ext::current() {
        for hook in reg.physics_hooks() {
            if (hook.uses_motion() && !binding)
                || hook.shot_field().is_some_and(|k| j[k] == J::Null)
            {
                continue;
            }
            let hook_anchors = hook.prepare_actor_anchors(j, specs, labels, fps)?;
            for (i, ((dst, flight), src)) in anchored
                .iter_mut()
                .zip(&mut flights)
                .zip(hook_anchors)
                .enumerate()
            {
                if hook.uses_motion() {
                    if let Some(delta) = src {
                        let base = dst.take();
                        let offset = if flight.is_some() && specs[i]["offset"] != J::Null {
                            V::from(specs[i]["offset"].numbers::<3>()?)
                        } else {
                            V::default()
                        };
                        *dst = Some(Arc::new(move |t| {
                            let mut x = delta(t);
                            x.1 = x.1 + x.dir(offset) - offset;
                            base.as_ref().map_or(x, |base| x.mul(base(t)))
                        }));
                    }
                } else if src.is_some() {
                    *dst = src;
                    // the hook's anchor now moves the actor, not the flight solve
                    *flight = None;
                }
            }
        }
    }
    Ok((anchored, flights, flight_ms))
}

pub fn execute(j: &J, load: impl Fn(&Path) -> R<Arc<Model>>) -> R<J> {
    let mut j = direct::camera(j)?;
    let declared = crate::film::Declared::of(&j);
    // what the request wrote decides which `auto` parts are open, not what synthesis or a preset adds
    let auto = crate::film::auto::AutoSwitch::parse(&j)?;
    direct::clarity(&mut j)?;
    let preset_filled = crate::film::auto::preset_filled(&j)?;
    // extension scene synthesis runs before anything reads terrain/instances/actors
    if let Some(scene) = crate::ext::synthesize_scene(&j)? {
        j = Cow::Owned(scene);
    }
    let preset = j["look_preset"].clone();
    let auto_haze = crate::film::auto::photographic(&j) && j["aerial_fog"] == J::Null;
    let fog_distances = crate::film::AerialFogConfig::has_distances(&j["aerial_fog"]);
    mat_eval::resolve_job_look_and_materials(&mut j, auto.stage)?;
    let j = j.as_ref();
    let expanded = crate::vfx_presets::expand(j, &|p: &Path| load(p))?;
    let (j, vfx_effects) = match &expanded {
        Some((job, table)) => {
            crate::vfx::check(job)?;
            (job, Some(table.clone()))
        }
        None => (j, None),
    };
    let inherited = crate::shot_world::inherit_job(j)?;
    let (j, state_in) = match &inherited {
        Some((job, state)) => (job, Some(state)),
        None => (j, None),
    };
    let mut scene = Scene::load(j, state_in, &load, auto)?;
    let world = World::animate(j, &mut scene, state_in)?;
    let mut linked = Cow::Borrowed(j);
    let links = physics_link::apply(&mut linked, &world, scene.fps)?;
    let j = linked.as_ref();
    let plan = OutputPlan::check(j, &mut scene, &world)?;
    let vfx = Vfx::simulate(j, &mut scene, &world, &plan, &load)?;
    let lighting = Lighting::parse(j)?;
    // a dry run (`trajectory_out` or `frames_report` preview) evaluates motion and camera: no GPU, encoder or frames
    let device = if j["dry_run"] == J::Bool(true) {
        None
    } else {
        Some((
            Renderer::select(j, &mut scene, &plan, &world, &lighting, &vfx)?,
            plan.codec,
        ))
    };
    let ext = match &device {
        Some((renderer, _)) => frames::ExtPasses::prepare(j, &scene, &world, renderer)?,
        None => frames::ExtPasses::default(),
    };
    scene
        .film
        .settle_background(declared, ext.background.as_deref())?;
    let rig = CameraRig::parse(j, &scene)?;
    let mut tracks = Tracks::open(j, &scene)?;
    let subject = Subject::rig(j, &mut scene)?;
    let mut cameras = Views::shoot(
        j,
        &scene,
        &world,
        (rig, subject),
        &lighting,
        &mut tracks,
        &vfx.effects.kicks,
    )?;
    direct::thin_lens(
        j,
        &scene,
        &mut cameras,
        device.as_ref().is_some_and(|(r, _)| r.is_gpu()),
    )?;
    // Fit once across the shot, before either renderer starts. A passing
    // foreground object must not change the haze on the background.
    if !fog_distances && scene.film.aerial_fog.is_some() {
        let focus = scene.film.dof().and_then(|(f, _)| f);
        let (center, _) = scene::bounds_sphere(scene.lo, scene.hi);
        let half = V::from(scene.hi) - center;
        let mut depths = Vec::with_capacity(cameras.views.len());
        let mut ends = Vec::with_capacity(cameras.views.len());
        for v in &cameras.views {
            depths.push(focus.unwrap_or(v.focus).max(v.near));
            // Project the scene box onto the camera axis without the extra
            // shadow/clip padding used by View::fit_depth.
            let reach = V(v.back.0.abs(), v.back.1.abs(), v.back.2.abs()).dot(half);
            ends.push(v.space(center).2 + reach.max(scene.env_far));
        }
        if let (Some(near), Some(far), Some(af)) = (
            crate::timeline::median(depths),
            crate::timeline::median(ends),
            scene.film.aerial_fog.as_mut(),
        ) {
            af.fit(near, far);
            if auto_haze && let Some(sky) = scene.film.atmosphere {
                af.density = af
                    .density
                    .min(f64::from(sky.haze_density) * (af.far_end - af.near_start));
            }
        }
    }
    if scene.ui.is_some() {
        let all: Vec<usize> = (0..scene.actors.len()).collect();
        let boxes = sensors::screen_boxes(&scene, &world, &cameras.views, &all)?;
        if let Some(ui) = scene.ui.as_mut() {
            ui.place(world.start..=world.end, &boxes);
            ui.check_samples()?;
        }
    }
    let ui_report = |m: &crate::ui::UiMeasure, dry: bool| {
        scene
            .ui
            .as_ref()
            .and_then(|u| crate::ui::report(Some(u), m, &scene.chapters, scene.w, scene.h, dry))
    };
    let trajectory = j["trajectory_out"]
        .s()
        .ok()
        .map(|p| world.write_trajectory(p, &scene, &cameras.views))
        .transpose()?
        .flatten();
    let Some((mut renderer, codec)) = device else {
        let wants_report = matches!(j["frames_report"], J::Bool(true) | J::Obj(_));
        if j["trajectory_out"] == J::Null
            && !wants_report
            && j["applied"] != J::Bool(true)
            && j["ui"]["report"] == J::Null
            && j["ui"]["measure"]["all"] != J::Bool(true)
        {
            return fail("a shot dry run evaluates only with trajectory_out or frames_report");
        }
        let frames_report = if wants_report {
            sensors::Sensors::plan(j, &scene, &world, &vfx, &cameras, &plan)?
        } else {
            None
        };
        let mut preview = obj([("frames", num(cameras.views.len()))]);
        if let Some(s) = frames_report {
            preview["frames_report"] = s.dry();
        }
        if let Some(file) = trajectory {
            preview["trajectory_out"] = st(&file.path.to_string_lossy());
            file.publish()?;
        } else if j["trajectory_out"] != J::Null {
            preview["trajectory_out"] = j["trajectory_out"].clone();
            preview["trajectory_reused"] = J::Bool(true);
        }
        report::solve_reports(&scene, &world, &mut preview)?;
        if let Some(auto) = report::auto(&scene, &cameras) {
            preview["auto"] = auto;
        }
        report::applied(j, &scene, &cameras, &mut preview, 1.);
        if let Some(u) = ui_report(&crate::ui::UiMeasure::default(), true) {
            preview["ui"] = facts::reply(j, u);
        }
        if let Some(t) = vfx_effects {
            preview["vfx_effects"] = t;
        }
        report_look_limits(j, &scene);
        if !links.is_empty() {
            preview["physics_links"] = J::Arr(links);
        }
        return Ok(preview);
    };
    let world_files = world.write_outputs(j, &scene, &lighting)?;
    let mut track_files = tracks.close(j, &cameras.views)?;
    track_files.sealed.extend(world_files.files);
    if let Some(file) = trajectory {
        track_files.result["trajectory_out"] = st(&file.path.to_string_lossy());
        track_files.sealed.push(file);
    } else if j["trajectory_out"] != J::Null {
        track_files.result["trajectory_out"] = j["trajectory_out"].clone();
        track_files.result["trajectory_reused"] = J::Bool(true);
    }
    if let Some(ui) = &scene.ui {
        track_files.sealed.extend(ui.write_sidecars()?);
    }
    let rendered = frames::render(
        j,
        &scene,
        &world,
        &plan,
        codec,
        &mut renderer,
        &vfx,
        &cameras,
        &lighting,
        ext,
        track_files.sealed,
    )?;
    report_look_limits(j, &scene);
    let mut result = report::report(
        j,
        &scene,
        &world,
        &plan,
        codec,
        &renderer,
        &vfx,
        &cameras,
        &rendered,
        &track_files.result,
        &world_files.result,
    )?;
    // clip-event rows; the server replaces them with its table when the request named marks
    report::applied(j, &scene, &cameras, &mut result, rendered.exposure_gain);
    let pairs: Vec<(&Model, &crate::shot_beats::Timeline)> = scene
        .actors
        .iter()
        .map(|a| (&*a.model, &a.timeline))
        .collect();
    let window = [world.start, world.end];
    let marks = crate::bind::event_rows(&scene.labels, &pairs, &world.clock, scene.fps, window);
    if let Some(m) = marks {
        result["marks"] = m;
    }
    if !links.is_empty() {
        result["physics_links"] = J::Arr(links);
    }
    if let Some(u) = rendered.ui {
        let key = if scene.ui.is_some() { "ui" } else { "facts" };
        result[key] = facts::reply(j, u);
    }
    if let Some(t) = vfx_effects {
        result["vfx_effects"] = t;
    }
    if let Ok(name) = preset.s() {
        let filled = preset_filled.into_iter().map(st).collect();
        result["look_preset"] = obj([("name", st(name)), ("filled", J::Arr(filled))]);
    }
    if preset != J::Null {
        result["preset_applied"] = preset;
    }
    for (source, fragment) in rendered.ext_fragments {
        crate::ext::merge_fragment(&mut result, &source, fragment)?;
    }
    Ok(result)
}
/// One `adjusted` row per actor whose `look_at` target lay past `max_deg` (or the 60° pitch limit)
/// in some evaluated pose; `got` is the largest angle asked, in degrees.
fn report_look_limits(j: &J, scene: &Scene) {
    // the shot's own model is actor 0 when it has one, then `actors[]` (`Scene::load`)
    let own = usize::from(scene.specs.first().is_some_and(|s| std::ptr::eq(*s, j)));
    for (ai, a) in scene.actors.iter().enumerate() {
        if let Some(deg) = a.timeline.post.look_unreached() {
            let field = match ai.checked_sub(own) {
                None => "look_at".to_string(),
                Some(k) => format!("actors.{k}.look_at"),
            };
            crate::system::adjusted(&field, J::Num(deg), J::Null, "look_at_angle_limit");
        }
    }
}
struct ShotStaticMap {
    actors: Vec<Vec<usize>>,
    sequences: Vec<Vec<Vec<usize>>>,
    particles: Vec<Vec<usize>>,
    rows: PlacedRows,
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

    let backdrop_rgba = if has_rgb && film.backplate() {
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
                let k = key(crate::gpu::resident_cache::fingerprint_u64s(&[
                    tw as u64, th as u64, fp,
                ]));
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
                use crate::gpu::resident_cache::{
                    fingerprint, fingerprint_f32s, fingerprint_u32s, fingerprint_u64s,
                };
                key(fingerprint_u64s(&[
                    owner_idx as u64, // skinned pos VBOs are per actor
                    mid as u64,
                    m.verts.len() as u64,
                    u64::from(m.double_sided),
                    // foliage uploads an extra leaf LOD index buffer
                    u64::from(
                        paint_desc
                            .as_ref()
                            .and_then(|p| p.finish)
                            .is_some_and(|f| f.shader_id == 14),
                    ),
                    m.node as u64,
                    fingerprint_u32s(&indices),
                    fingerprint_f32s(&uv0),
                    fingerprint_f32s(&uv1),
                    fingerprint_f32s(&colors),
                    fingerprint_f32s(&shell_mask),
                    fingerprint_f32s(&rest_pos),
                    fingerprint(
                        format!("{:?}", (!m.shell_mask.is_empty()).then_some(shell_meta))
                            .as_bytes(),
                    ),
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
        let built = build_static_meshes(
            model,
            source,
            paint,
            false,
            shell_meta,
            hide_mesh,
            filtered_tris,
        );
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
            let proto =
                build_static_meshes(&ig.model, None, ig.paint.as_ref(), true, None, &[], &[]);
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
        cinematic: film.cinematic,
        fog_exp2: film.fog_exp2,
        fog_height: film.fog_height(),
        fog_noise: film.fog_noise(),
        shadow: film.shadow,
        ao: film.ao,
        ao_strength: film.ao_strength() as f32,
        contact: film.contact(),
        floor: film.floor,
        floor_y: film.floor_y,
        floor_color: film.floor_color.map(|c| c.map(|v| v as f32)),
        pbr: film.pbr,
        tone: film.tone,
        tone_mode: film.tone_mode() as i32,
        transparent: film.transparent,
        planar_reflection: film.planar_reflection,
        hdri: film.hdri.clone(),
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
        background_source: film.background_source.clone(),
        shading_flat: style.shading == "flat",
        shading_toon: style.shading == "toon" || style.lighting == "toon",
        lighting_dramatic: style.lighting == "dramatic",
        pbr_ambient_base: Lights::pbr_ambient(style) as f32,
        backdrop_rgba,
    };

    (
        crate::gpu::GpuShotSetup {
            gpu_profile: None,
            w,
            h,
            ss: film.ss,
            sw,
            sh,
            passes,
            has_rgb,
            stream_readback,
            film: gpu_film,
            center,
            radius: radius as f32,
            default_floor_y,
            meshes,
            terrain_mesh_ids,
            instance_groups,
            gltf_textures,
            vfx_textures,
            custom_shaders,
            ext_passes: ext_passes.to_vec(),
            volumetric_scale: 1.0,
            slot_ids: Vec::new(),
            actor_id_max: 0.0,
            hero_node_offset: 0,
            combustion: film.combustion,
            screen_shaders: Vec::new(),
            screen_pictures: Vec::new(),
        },
        ShotStaticMap {
            actors: actor_ids,
            sequences: seq_ids,
            particles: particle_ids,
            rows: PlacedRows::default(),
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

fn actor_center_at(
    a: &Actor,
    frame_idx: usize,
    start: usize,
    fps: f64,
    clock: &crate::vfx::Clock,
) -> V {
    let points = actor_samples_at(a, frame_idx, start, fps, clock, 16);
    if points.is_empty() {
        let t = clock.at(frame_idx as f64 / fps);
        return a.timeline.at(&a.model, t).1.1;
    }
    points.iter().fold(V::default(), |s, &p| s + p) * (1.0 / points.len() as f64)
}

/// World positions of about `per_mesh` vertices of each drawn mesh of `a` on frame `frame_idx` (pose, physics,
/// mesh sequence; first-person hidden meshes left out).
fn actor_samples_at(
    a: &Actor,
    frame_idx: usize,
    start: usize,
    fps: f64,
    clock: &crate::vfx::Clock,
    per_mesh: usize,
) -> Vec<V> {
    let (place, drawn) = actor_drawn_at(a, frame_idx, start, fps, clock);
    drawn.map_or_else(Vec::new, |(m, world, hidden)| {
        let mut points = Vec::new();
        for (mid, mesh) in m.meshes.iter().enumerate() {
            if mesh.verts.is_empty() || hidden.get(mid).copied() == Some(true) {
                continue;
            }
            let stride = (mesh.verts.len() / per_mesh).max(1);
            // a loose sheet is nowhere near its rest pose
            if let Some(state) = (frame_idx.checked_sub(start))
                .and_then(|i| a.snapshots.get(i))
                .filter(|_| a.physics.has_sheet())
            {
                let mut all: Vec<V> = mesh.skin(&world).into_iter().map(|p| place.pt(p)).collect();
                a.physics.cloth(state, mid, &world, place, &mut all);
                points.extend(all.into_iter().step_by(stride));
                continue;
            }
            points.extend(
                mesh.skin_samples(&world, stride)
                    .into_iter()
                    .map(|p| place.pt(p)),
            );
        }
        points
    })
}

type DrawnModel<'a> = (&'a Model, crate::model::World, &'a [bool]);

/// The root placement remains available even if a sequence has no mesh at this time.
fn actor_drawn_at<'a>(
    a: &'a Actor,
    frame_idx: usize,
    start: usize,
    fps: f64,
    clock: &crate::vfx::Clock,
) -> (M, Option<DrawnModel<'a>>) {
    let (world, place) = actor_pose_at(a, frame_idx, start, fps, clock);
    let drawn = match &a.sequence {
        Some(seq) => {
            let eval_f = crate::keys::frame(clock.at(frame_idx as f64 / fps), fps);
            seq.resolve_index(eval_f, fps).map(|sf| {
                let sm = &*seq.frames[sf].0;
                (sm, sm.world(&sm.rest), &[][..])
            })
        }
        None => Some((&*a.model, world, a.fp_hide_mesh.as_slice())),
    };
    (place, drawn)
}

/// `a`'s own model posed on frame `frame_idx` (timeline, then physics) and its placement.
fn actor_pose_at(
    a: &Actor,
    frame_idx: usize,
    start: usize,
    fps: f64,
    clock: &crate::vfx::Clock,
) -> (crate::model::World, M) {
    let (mut world, place) = a.timeline.at(&a.model, clock.at(frame_idx as f64 / fps));
    if frame_idx >= start {
        a.apply_snapshot(frame_idx - start, &mut world, place);
    }
    (world, place)
}

struct FramingPose {
    geometry: crate::coverage::Drawn,
    place: M,
    anchor: V,
}

/// Keep only the geometry and transforms needed by one measurement row.
fn actor_framing_at(
    a: &Actor,
    frame_idx: usize,
    start: usize,
    fps: f64,
    clock: &crate::vfx::Clock,
    per_mesh: usize,
) -> FramingPose {
    let (place, drawn) = actor_drawn_at(a, frame_idx, start, fps, clock);
    let mut anchor = place.1;
    let geometry = drawn.map_or_else(Default::default, |(m, w, hidden)| {
        let body = a.sequence.is_none().then_some(&a.timeline.body);
        if let Some(i) = body.and_then(|b| b.pelvis) {
            anchor = place.pt(w[i].1);
        }
        crate::coverage::Drawn::of(m, &w, place, body, hidden, per_mesh)
    });
    FramingPose {
        geometry,
        place,
        anchor,
    }
}

/// Node offset of each actor's draws (prefix sums of the actors' node counts, in draw order), then the total:
/// `actors.len() + 1` entries.
fn node_starts(actors: &[Actor]) -> Vec<usize> {
    std::iter::once(0)
        .chain(actors.iter().scan(0, |n, a| {
            *n += a.model.names.len();
            Some(*n)
        }))
        .collect()
}

fn compute_actor_motion_spans(
    actors: &[Actor],
    f: usize,
    start: usize,
    fps: f64,
    clock: &crate::vfx::Clock,
    cut: bool,
) -> Vec<crate::film::ActorMotionSpan> {
    if f == 0 || cut || fps <= 0.0 {
        return Vec::new();
    }
    let mut spans = Vec::new();
    let mut node_offset = 0usize;
    for a in actors {
        let n_nodes = a.model.names.len();
        if n_nodes > 0 && node_offset + n_nodes <= 65534 {
            let cur = actor_center_at(a, f, start, fps, clock);
            let prev = actor_center_at(a, f - 1, start, fps, clock);
            let delta = cur - prev;
            if delta.len() > 1e-6 {
                spans.push(crate::film::ActorMotionSpan {
                    id_lo: (node_offset + 1) as u16,
                    id_hi: (node_offset + n_nodes) as u16,
                    world_delta: [delta.0 as f32, delta.1 as f32, delta.2 as f32],
                });
            }
        }
        node_offset += n_nodes;
    }
    spans
}

#[allow(clippy::too_many_arguments)]
fn prepare_gpu_frame(
    frame_ir: frame_ir::FrameIR<'_>,
    start: usize,
    fps: f64,
    w: usize,
    h: usize,
    film: &Film,
    style: Style,
    actors: &[Actor],
    effects: &crate::vfx::Effects,
    fluid_system: &crate::fluid2d::FluidSystem,
    clock: &crate::vfx::Clock,
    static_map: &ShotStaticMap,
    need_pose2d: bool,
    dynamic_meshes: &[Vec<bool>],
    ext_passes: &[Arc<dyn crate::ext::PreparedRenderShot>],
    measure: bool,
) -> R<(crate::gpu::GpuFrameInput, Option<Image>, [Vec<usize>; 2])> {
    let tick = frame_ir.tick;
    let f = tick.frame;
    let i = frame_ir.frame_index;
    let view = frame_ir.view;
    let prev_view = frame_ir.prev_view;
    let ext_actors = if ext_passes.is_empty() && frame_ir.screen_passes.is_empty() {
        Vec::new()
    } else {
        frame_ir.ext_actors()
    };
    let actor_motions = frame_ir.actor_motions;
    let local = frame_ir.local_lights;
    let screen = frame_ir.screen_passes;
    let particle_instances = frame_ir.particle_instances;
    let frame_actors = frame_ir.actors;
    // GPU positions are world - origin, subtracted in f64 before every f32 cast below
    let origin = crate::gpu::render_origin(view.eye);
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
    let env_levels = if film.pbr && film.hdri.is_none() {
        Some(
            // the drawn sky's clock (`vfx_t`), so mirrored clouds follow time_scale_keys too
            film.reflections(rig, tick.fx_t as f32).into_levels(),
        )
    } else {
        None
    };
    let local_lights = local
        .iter()
        .map(|l| crate::gpu::GpuLocalLightConfig {
            ies: l.ies,
            pos: (l.pos() - origin).a().map(|v| v as f32),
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
            glow: l.glow.map(|v| v as f32),
        })
        .collect();

    let mut meshes = Vec::new();
    let mut pose2d_img = need_pose2d.then(|| Image {
        w,
        h,
        rgb: vec![0; w * h * 3],
    });
    let push_gpu_mesh =
        |meshes_out: &mut Vec<crate::gpu::GpuMeshFrame>,
         static_id: usize,
         mid: usize,
         mesh: &crate::model::Mesh,
         filtered_tris: Option<&[[usize; 3]]>,
         paint: Option<&Materials>,
         pos_norms: Arc<crate::gpu::VertexRows>,
         // world positions, read only to sort a blended mesh
         positions: &mut dyn Iterator<Item = V>,
         winding: f64,
         node_offset: usize,
         mat_mod: crate::material::FrameMatMod,
         shell_state: Option<crate::shell::ShellFrameState>| {
            let is_blend = paint.is_some_and(|p| p.is_blend(mid)) || mat_mod.opacity < 1.0;
            let depth_bias_m = paint.map_or(0.0, |p| p.depth_bias_m(mid));
            let tris = filtered_tris.unwrap_or(&mesh.triangles);
            let (blended_indices, sort_depth) = if is_blend {
                let cam_verts: Vec<V> = positions
                    .map(|p| {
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
    for slice in frame_actors {
        let actor_idx = slice.actor_idx;
        let a = &actors[actor_idx];
        let world = slice.world;
        let place = slice.place;
        let state = slice.state;
        let material = slice.material;
        if let Some(ref seq) = a.sequence {
            if let Some(sf) = material.active_seq_frame {
                let (ref sm, _) = seq.frames[sf];
                let sworld = sm.world(&sm.rest);
                let seq_paint = material.effective_paint();
                for (mid, mesh) in sm.meshes.iter().enumerate() {
                    let Some(mat_mod) = material.eval_mesh_mod(a, mid, true) else {
                        continue;
                    };
                    let skin = Skin::get(sm, mid, &sworld)?;
                    push_gpu_mesh(
                        &mut meshes,
                        static_map.sequences[actor_idx][sf][mid],
                        mid,
                        mesh,
                        None,
                        seq_paint,
                        (static_map.rows).get((actor_idx, mid), mesh, &skin, place, origin),
                        &mut skin.positions.iter().map(|&p| place.pt(p)),
                        place.winding() * mesh.winding(&sworld),
                        node_offset,
                        mat_mod,
                        None,
                    );
                    if dynamic_meshes
                        .get(actor_idx)
                        .and_then(|d| d.get(mid))
                        .copied()
                        .unwrap_or(false)
                        && let Some(last) = meshes.last_mut()
                    {
                        last.paint_override = seq_paint.map(|p| p.paint_desc(mid));
                    }
                }
            }
        } else {
            let effective_paint = material.effective_paint();
            for (mid, mesh) in a.model.meshes.iter().enumerate() {
                let Some(mat_mod) = material.eval_mesh_mod(a, mid, false) else {
                    continue;
                };
                // Cloth moves vertices after placement, outside the pose key: its meshes repack.
                // Springs are already in `world`, so in the key.
                let (pos_norms, skin, unplaced) = if state.is_none() || !a.physics.cloth_moves(mid)
                {
                    let skin = Skin::get(&a.model, mid, &world)?;
                    let slot = (actor_idx, mid);
                    let rows = static_map.rows.get(slot, mesh, &skin, place, origin);
                    (rows, skin, Some(place))
                } else {
                    let skin = a.posed_mesh(mid, &world, place, state, V::unit)?;
                    let rows = gpu_rows(
                        skin.positions.iter().copied(),
                        skin.normals.iter().copied(),
                        origin,
                    );
                    (rows, Arc::new(skin), None)
                };
                let mesh_shell_state = if a.shell_meta.is_some() && !mesh.shell_mask.is_empty() {
                    a.shell_states
                        .get(i)
                        .map(|&st| crate::shell::ShellFrameState {
                            // shortcut: the pivot is already f32 world (1 m steps at 2e7 m); it only scales the whip
                            pivot: std::array::from_fn(|k| st.pivot[k] - origin.a()[k] as f32),
                            ..st
                        })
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
                    pos_norms,
                    &mut (skin.positions.iter()).map(|&p| unplaced.map_or(p, |m| m.pt(p))),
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
    for inst in particle_instances {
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
            let Skin { positions, normals } =
                Skin::placed(pm, mid, &pworld, inst.transform, V::unit)?;
            push_gpu_mesh(
                &mut meshes,
                static_map.particles[inst.model_idx][mid],
                mid,
                mesh,
                None,
                pp.as_ref(),
                gpu_rows(positions.iter().copied(), normals.iter().copied(), origin),
                &mut positions.iter().copied(),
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
            let gvfx_t = clock.world_at(gf as f64 / fps);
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
                let Skin {
                    mut positions,
                    normals: norms,
                } = Skin::placed(&actor.model, mid, &world, place, V::unit)?;
                if gf >= start
                    && let Some(state) = actor.snapshots.get(gf - start)
                {
                    actor
                        .physics
                        .cloth(state, mid, &world, place, &mut positions);
                }
                let pos_norms: Vec<[f32; 6]> = positions
                    .iter()
                    .zip(&norms)
                    .map(|(&p, n)| {
                        let p = p - origin;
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

    let vfx_t = tick.fx_t;
    let mut fluids = Vec::new();
    for layer in &fluid_system.layers {
        if let Some(Some(snap)) = layer.frames.get(i) {
            let cfg = &layer.config;
            let expanded = snap.expand(cfg);
            let snap = expanded.as_ref().unwrap_or(snap);
            let (mut verts, indices) = if cfg.volumetric {
                (Vec::new(), Vec::new())
            } else {
                crate::fluid2d::build_sheet_mesh(snap, cfg.rows, cfg.settle_y as f32)
            };
            // shortcut: the sheet is built in f32 world, so it keeps f32 world precision; fine for floor-sized sheets
            let o = origin.a().map(|v| v as f32);
            for v in &mut verts {
                // [x, y, z, u, v]: the zip stops after xyz
                for (c, ok) in v.iter_mut().zip(o) {
                    *c -= ok;
                }
            }
            if cfg.volumetric || (!verts.is_empty() && !indices.is_empty()) {
                fluids.push(crate::gpu::GpuFluidDraw {
                    volumetric: cfg.volumetric,
                    window_xz: [snap.window_xz[0] - o[0], snap.window_xz[1] - o[2]],
                    size_m: snap.size_m,
                    band_centres: crate::fluid2d::volume_centres(cfg),
                    bands: snap.bands.clone(),
                    verts,
                    indices,
                    gas_n: snap.gas_n,
                    gas_rg: snap.gas.clone(),
                    ink_color: cfg.color.map(|v| v as f32),
                    wash_steps: cfg.wash_steps.map(|v| v as f32),
                    opacity: cfg.opacity as f32,
                    standing_clear: cfg.standing_clear.map(|v| v as f32),
                    floor_y: snap.floor_y - o[1],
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
                points: quad.points.map(|p| (p - origin).a().map(|v| v as f32)),
                uv: quad.uv.map(|v| [v.0 as f32, v.1 as f32]),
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
                tail_fade: d.tail_fade as f32,
                emitter: d.emitter as u32,
                lit: d.lit.map(|l| l.map(|v| v as f32)),
                axes: d.axes.map(|a| a.a().map(|v| v as f32)),
                emission: d.emission.a().map(|v| v as f32),
                occlusion: d.occlusion.map(|o| o as f32),
                beam: d.beam.map(|v| v as f32),
                cracks: d.cracks.map(|c| c.map(|v| v as f32)),
                ..Default::default()
            });
        },
    );

    let mut impact_flash = None;
    let mut impact_shock = None;
    // The GPU applies one flash and one shockwave per frame (the last active one), the CPU all of
    // them: the start frames of the ones overwritten here go back to the job thread.
    let mut drawn: [Option<usize>; 2] = [None; 2];
    let mut dropped: [Vec<usize>; 2] = Default::default();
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
                if let Some(prev) = drawn[0].replace(imp.start_frame) {
                    dropped[0].push(prev);
                }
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
                let Some([cx, cy]) = shockwave_center(*center, *resolved_pos, view, film.ss, w, h)
                else {
                    continue;
                };
                if let Some(prev) = drawn[1].replace(imp.start_frame) {
                    dropped[1].push(prev);
                }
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
            screen_roots: if screen.is_empty() {
                vec![]
            } else {
                ext_actors
                    .iter()
                    .take(64)
                    .map(|(_, m)| m.1.a().map(|x| x as f32))
                    .collect()
            },
            frame: f,
            time: vfx_t as f32,
            combustion_tick: film.combustion.and_then(|c| c.tick(vfx_t)),
            origin,
            view,
            prev_view,
            actor_motions,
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
                .map(|p| {
                    p.prepare_frame(&crate::ext::FrameSample {
                        frame: f,
                        time_s: tick.sim_t,
                        eye: view.eye,
                        actors: &ext_actors,
                    })
                })
                .collect(),
            measure,
            fog_key: rig.fog.map(|k| k.map(|v| v as f32)),
            bloom_key: rig.bloom.map(|k| k.map(|v| v as f32)),
            screen,
        },
        pose2d_img,
        dropped,
    ))
}

/// Screen centre of a shockwave as a fraction of the output width and height (top-down): `center`,
/// else `resolved_pos` projected (outside 0..1 when off screen), else the frame centre. None when
/// `resolved_pos` is behind the camera: that shockwave is not drawn.
fn shockwave_center(
    center: Option<[f64; 2]>,
    resolved_pos: Option<V>,
    view: View,
    ss: usize,
    w: usize,
    h: usize,
) -> Option<[f64; 2]> {
    match (center, resolved_pos) {
        (Some(c), _) => Some(c),
        (None, Some(p3)) => {
            let sp = view.space(p3);
            (sp.2 >= NEAR).then(|| {
                let pr = view.project(sp);
                [
                    pr.0 / ss.max(1) as f64 / w as f64,
                    pr.1 / ss.max(1) as f64 / h as f64,
                ]
            })
        }
        (None, None) => Some([0.5, 0.5]),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::render_types::LocalLights;
    #[test]
    fn a_broken_encoder_pipe_reports_the_encoding_failure() -> R<()> {
        for write in [true, false] {
            let (queue, frames) = std::sync::mpsc::sync_channel(1);
            drop(frames);
            let mut movie = Movie {
                // any process that exits by itself stands in for ffmpeg
                child: Command::new(std::env::current_exe()?)
                    .arg("--list")
                    .stdout(Stdio::null())
                    .spawn()?,
                out: None,
                profile: crate::media::EncodingProfile::Legacy,
                queue: Some(queue),
                writer: Some(std::thread::spawn(|| {
                    Err(std::io::ErrorKind::BrokenPipe.into())
                })),
            };
            let result = if write {
                movie.write(&[0; 3])
            } else {
                movie.finish()
            };
            let error = result.unwrap_err().to_string();
            assert!(error.contains("encoder cache cleared"), "{error}");
        }
        Ok(())
    }
    #[test]
    fn animated_ortho_scale() -> R<()> {
        let j=parse(br#"{"camera":{"projection":"ortho","distance":4},"camera_keys":[{"frame":0,"ortho_scale":2},{"frame":10,"ortho_scale":4}]}"#)?;
        let view = camera(&j, 5.0, 30.0, V::default(), 1., V::default(), 120, 90, &[])?;
        assert!(view.ortho);
        assert_eq!(view.focal, 30.);
        assert_eq!(view.project(V(0., 1., 2.)).1, 15.);
        Ok(())
    }
    #[test]
    fn unity_handedness_conversion() -> R<()> {
        let j = parse(br#"{"camera":{"pos":[3,4,5],"target":[-2,1,0],"up":[0.2,1,0]}}"#)?;
        let v = camera(&j, 0.0, 30.0, V::default(), 1., V::default(), 320, 240, &[])?;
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
        let view = camera(&j, 0.0, 30.0, V::default(), 5., V::default(), 16, 16, &[])?;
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
        let view = camera(&j, 0.0, 30.0, V::default(), 5., V::default(), 16, 16, &[])?;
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
        let view = camera(&j, 0.0, 30.0, V::default(), 5., V::default(), 64, 48, &[])?;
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
            slot: 0,
            winding: 1.,
            is_env: false,
            cast_shadows: true,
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
        seq_frame.resolve(
            &film,
            view,
            None,
            0,
            0.0,
            &geom,
            Style::legacy(),
            &[],
            false,
        );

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
        par_frame.resolve(
            &film,
            view,
            None,
            0,
            0.0,
            &geom,
            Style::legacy(),
            &[],
            false,
        );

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

    #[test]
    fn geometry_with_cast_shadows_off_stays_out_of_shadow_maps() -> R<()> {
        let j = parse(
            br#"{
            "camera":{"pos":[0,1.2,3.5],"target":[0,0.8,0]},
            "floor":false,
            "pbr":true,
            "point_lights":[{"pos":[0,2,0],"range":6.0,"cast_shadows":true}]
        }"#,
        )?;
        let film = Film::new(&j, 64, 48)?;
        let view = camera(&j, 0.0, 30.0, V::default(), 5., V::default(), 64, 48, &[])?;
        let mesh = crate::model::Mesh {
            targets: vec![],
            defaults: vec![],
            material: None,
            double_sided: false,
            uv: vec![],
            node: 0,
            verts: vec![V(-0.4, 1., -0.4), V(0.4, 1., -0.4), V(0., 1., 0.4)],
            normals: vec![V::Y; 3],
            colors: vec![],
            shell_mask: vec![],
            triangles: vec![[0, 1, 2]],
            weights: vec![],
            binds: vec![],
        };
        for (cast_shadows, lit) in [(true, 0.), (false, 1.)] {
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
                slot: 0,
                winding: 1.,
                is_env: true,
                cast_shadows,
            }];
            let mut frame = Frame::new(&["rgb".into()], view.w, view.h, &film);
            frame.prepare_environment(view, Style::legacy(), &film, 0.0);
            frame.local = LocalLights::parse(&j)?.resolve(0, |_, _| unreachable!())?;
            draw(
                &mut frame,
                &geom,
                view,
                Style::legacy(),
                &film,
                V::default(),
                3.,
                0.,
            );
            let map = frame.local_shadows[0].as_ref().unwrap();
            assert_eq!(map.visibility_point(V::default()), lit);
        }
        Ok(())
    }
}

#[path = "fluid2d/lighting.rs"]
mod mist;
