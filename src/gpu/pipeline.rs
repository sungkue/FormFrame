#![allow(clippy::too_many_arguments)]
use super::backend;
use super::gl::*;
use super::resident_cache::{self, AssetKey, ResidentGpuStore};
use super::volumetric_upscale::{DepthSource, VolumetricTargets};
use super::{GpuCaps, shaders};
use crate::image::Image;
use crate::material::{CustomBlend, CustomShaderSpec, CustomUniformVal, GpuPaintDesc, RampMode};
use crate::math::V;
use crate::{R, fail};
use std::collections::{BTreeMap, VecDeque};
use std::ptr::null;
use std::sync::{Arc, OnceLock, Weak, mpsc};
use std::time::Instant;

#[derive(Clone, Copy)]
pub(crate) struct GpuOutlineConfig {
    pub ink: bool,
    pub color: crate::film::OutlineColor,
    pub width_px: f32,
    pub depth_threshold: f32,
    pub normal_threshold: f32,
    pub curvature_strength: f32,
    pub distance_falloff: f32,
    pub light_taper: f32,
    pub dry_brush: f32,
    pub ink_noise: f32,
    pub opacity: f32,
}

#[derive(Clone, Copy)]
pub(crate) struct GpuAerialFogConfig {
    pub near_start: f32,
    pub mid_dist: f32,
    pub far_end: f32,
    pub near_color: [f32; 3],
    pub mid_color: [f32; 3],
    pub far_color: [f32; 3],
    pub density: f32,
    pub desaturate_mid: f32,
    pub desaturate_far: f32,
    pub height_falloff: f32,
}

#[derive(Clone, Copy)]
pub(crate) struct GpuGodRaysConfig {
    pub intensity: f32,
    pub decay: f32,
    pub density: f32,
    pub samples: i32,
    pub threshold: f32,
    pub color: [f32; 3],
    pub light_pos: Option<[f32; 2]>,
}

#[derive(Clone)]
pub(crate) struct GpuFilmConfig {
    pub cinematic: bool,
    pub shadow: usize,
    pub ao: bool,
    pub ao_strength: f32,
    pub contact: bool,
    pub floor: bool,
    /// World (absolute); made relative to the render origin per frame.
    pub floor_y: Option<f64>,
    pub floor_color: Option<[f32; 3]>,
    pub pbr: bool,
    pub tone: bool,
    pub tone_mode: i32,
    pub transparent: bool,
    pub ssr: Option<f32>,
    pub planar_reflection: Option<crate::film::PlanarReflection>,
    pub ssgi: Option<f32>,
    pub npr: crate::material::NprStyle,
    pub outline: Option<GpuOutlineConfig>,
    pub aerial_fog: Option<GpuAerialFogConfig>,
    pub god_rays: Option<GpuGodRaysConfig>,
    pub ca: Option<f32>,
    pub sharpen: Option<f32>,
    pub fog: Option<([f32; 3], f32, f32, f32)>,
    pub fog_exp2: bool,
    /// `Film::fog_height`: (base_y world m, falloff m).
    pub fog_height: Option<(f64, f64)>,
    /// `Film::fog_noise`: (scale m, amount, wind [x, z] m/s).
    pub fog_noise: Option<(f64, f64, [f64; 2])>,
    pub bloom: Option<(f32, f32, usize)>,
    pub dof: Option<(Option<f32>, f32)>,
    pub balance: Option<[[f32; 3]; 3]>,
    pub vignette: Option<[f32; 3]>,
    pub grain: Option<[f32; 2]>,
    pub lens: Option<crate::film::LensConfig>,
    pub atmosphere: Option<crate::film::AtmosphereConfig>,
    pub hdri: Option<crate::film::Hdri>,
    pub background_source: crate::film::BackgroundSource,
    pub shading_flat: bool,
    pub shading_toon: bool,
    pub lighting_dramatic: bool,
    pub pbr_ambient_base: f32,
    pub backdrop_rgba: Option<(usize, usize, Vec<f32>)>,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct GpuLightsConfig {
    pub dir: [[f32; 3]; 3],
    pub color: [[f32; 3]; 3],
    pub intensity: [f32; 3],
    pub ambient: [f32; 3],
    pub exposure: f32,
}

#[derive(Clone, Copy)]
pub(crate) struct GpuLocalLightConfig {
    pub ies: Option<[f32; 16]>,
    pub pos: [f32; 3],
    pub color: [f32; 3],
    pub intensity: f32,
    pub range: f32,
    pub dir: [f32; 3],
    pub cone: Option<[f32; 2]>,
    pub axis: [f32; 3],
    pub length: f32,
    pub cast_shadows: bool,
    pub shadow_size: usize,
    pub scatter: f32,
    pub glow: [f32; 2],
}

impl GpuLocalLightConfig {
    fn casts_shadow(&self) -> bool {
        self.cast_shadows && self.intensity > 0.0
    }

    /// Lists in `adjusted` what the GPU path leaves out of `lights` (the request's point_lights, then
    /// its spot_lights): the lights past `MAX_LOCAL_LIGHTS` (not drawn at all), and the lights that
    /// cast shadows but got no shadow layer because `MAX_SHADOW_LAYERS` was full (only with film
    /// `pbr`, which alone draws them). Job thread only; `adjusted` keeps one row per field and why.
    fn report_dropped(lights: &[Self], pbr: bool) {
        use crate::json::J;
        let points = lights.iter().filter(|l| l.cone.is_none()).count();
        let field = |i: usize| match i.checked_sub(points) {
            Some(s) => format!("spot_lights.{s}"),
            None => format!("point_lights.{i}"),
        };
        let starts = lighting::shadow_layer_starts(lights, pbr);
        for (i, l) in lights.iter().enumerate() {
            match starts.get(i) {
                None => {
                    crate::system::adjusted(&field(i), J::Null, J::Null, "gpu_local_light_limit")
                }
                Some(None) if pbr && l.casts_shadow() => crate::system::adjusted(
                    &format!("{}.cast_shadows", field(i)),
                    J::Bool(true),
                    J::Bool(false),
                    "gpu_shadow_layer_limit",
                ),
                Some(_) => {}
            }
        }
    }
}

pub(crate) struct GpuMeshStatic {
    /// Set for file-backed actor meshes: buffers stay in VRAM across shots under this key.
    pub resident: Option<AssetKey>,
    pub actor_idx: usize,
    pub paint: Option<GpuPaintDesc>,
    pub double_sided: bool,
    pub node: usize,
    pub vertex_count: usize,
    pub indices: Vec<u32>,
    pub uv0: Vec<[f32; 2]>,
    pub uv1: Vec<[f32; 2]>,
    pub colors: Vec<[f32; 4]>,
    pub shell_mask: Vec<[f32; 4]>,
    pub rest_pos: Vec<[f32; 3]>,
    pub shell_meta: Option<crate::shell::ShellAssetMeta>,
    pub static_pos_norms: Option<Vec<[f32; 6]>>,
}

pub(crate) struct GpuInstanceGroupStatic {
    pub meshes: Vec<GpuMeshStatic>,
    pub instances: Vec<[f32; 20]>,
    pub wind_sway: f32,
    pub crown_shadow: bool,
    pub cast_shadows: bool,
    pub crown_center_ext: [f32; 4],
}

type GltfTexture = (usize, usize, usize, usize, Vec<u8>, Option<AssetKey>);

pub(crate) struct GpuShotSetup {
    pub gpu_profile: Option<Arc<OnceLock<crate::json::J>>>,
    pub w: usize,
    pub h: usize,
    pub ss: usize,
    pub sw: usize,
    pub sh: usize,
    pub passes: Vec<String>,
    pub has_rgb: bool,
    pub stream_readback: bool,
    pub film: GpuFilmConfig,
    /// World (absolute), like `default_floor_y`; made relative to the render origin per frame.
    pub center: V,
    pub radius: f32,
    pub default_floor_y: f64,
    pub meshes: Vec<GpuMeshStatic>,
    pub terrain_mesh_ids: Vec<usize>,
    pub instance_groups: Vec<GpuInstanceGroupStatic>,
    pub gltf_textures: Vec<GltfTexture>,
    pub vfx_textures: Vec<(usize, usize, usize, Vec<u8>)>,
    pub custom_shaders: Vec<(usize, usize, CustomShaderSpec)>,
    pub ext_passes: Vec<std::sync::Arc<dyn crate::ext::PreparedRenderShot>>,
    /// `volumetric_scale` in `0.25..=1.0`; `1.0` keeps every volumetric pass at full res.
    pub volumetric_scale: f32,
    /// I13 actor slots: per slot k (0-based) the [first, last] node id of that actor; empty = no slot code.
    pub slot_ids: Vec<[f32; 2]>,
    pub actor_id_max: f32,
    /// `GpuMeshFrame::node_offset` of the hero actor (`u_hero_mask`).
    pub hero_node_offset: usize,
    pub combustion: Option<crate::film::combustion::Combustion>,
    pub screen_shaders: Vec<crate::screen_shader::ScreenShaderSpec>,
    /// Picture paths of `ScreenTo::Image(k)`.
    pub screen_pictures: Vec<String>,
}

#[derive(Clone)]
pub(crate) struct GpuFrameMatMod {
    pub opacity: f32,
    pub uv_offset: [f32; 2],
    pub uv_scale: [f32; 2],
    pub alpha_cutoff: Option<f32>,
    pub color: Option<[f32; 3]>,
    pub emissive: Option<[f32; 3]>,
    pub erosion: Option<f32>,
    pub unlit: Option<bool>,
    pub custom_uniforms: Vec<(String, CustomUniformVal)>,
}

impl From<crate::material::FrameMatMod> for GpuFrameMatMod {
    fn from(m: crate::material::FrameMatMod) -> Self {
        Self {
            opacity: m.opacity as f32,
            uv_offset: [m.uv_offset[0] as f32, m.uv_offset[1] as f32],
            uv_scale: [m.uv_scale[0] as f32, m.uv_scale[1] as f32],
            alpha_cutoff: m.alpha_cutoff.map(|v| v as f32),
            color: m.color.map(|c| c.map(|v| v as f32)),
            emissive: m.emissive.map(|c| c.map(|v| v as f32)),
            erosion: m.erosion.map(|v| v as f32),
            unlit: m.unlit,
            custom_uniforms: m.custom_uniforms.into_iter().collect(),
        }
    }
}

/// Share immutable placed vertices and their content fingerprints across static frames.
/// A re-posed mesh gets a new allocation and cannot inherit stale keys.
pub(crate) struct VertexRows {
    data: Vec<[f32; 6]>,
    keys: OnceLock<[u64; 2]>,
}

impl VertexRows {
    pub(crate) fn new(data: Vec<[f32; 6]>) -> Arc<Self> {
        Arc::new(Self {
            data,
            keys: OnceLock::new(),
        })
    }

    fn keys(&self) -> [u64; 2] {
        *self.keys.get_or_init(|| rain::vertex_keys(&self.data))
    }
}

impl std::ops::Deref for VertexRows {
    type Target = [[f32; 6]];
    fn deref(&self) -> &Self::Target {
        &self.data
    }
}

pub(crate) struct GpuMeshFrame {
    pub static_id: usize,
    pub pos_norms: Arc<VertexRows>,
    pub winding: f64,
    pub blended_indices: Option<Vec<u32>>,
    pub sort_depth: f32,
    pub node_offset: usize,
    pub mat_mod: GpuFrameMatMod,
    /// Per-frame material state (`material_keys` / `proximity_triggers`) replacing the static paint.
    pub paint_override: Option<GpuPaintDesc>,
    pub shell_state: Option<crate::shell::ShellFrameState>,
}

pub(crate) struct GpuGhostFrame {
    pub static_id: usize,
    pub pos_norms: Vec<[f32; 6]>,
    pub winding: f64,
    pub double_sided: bool,
    pub tint: [f32; 3],
    pub alpha: f32,
    pub rim_boost: f32,
    pub add: bool,
}

/// One sprite quad; every field added after `tex_idx` defaults to the drawing of the fields before it.
#[derive(Default)]
pub(crate) struct GpuVfxQuad {
    pub points: [[f32; 3]; 4],
    pub uv: [[f32; 2]; 4],
    pub colors: [[f32; 3]; 2],
    pub add: bool,
    pub noise: f32,
    pub edge_color: Option<[f32; 3]>,
    pub alpha: [f32; 2],
    pub longitudinal: [f32; 2],
    pub age: f32,
    pub seed: u32,
    pub soft_depth: f32,
    pub kind_id: i32,
    pub streak_r: f32,
    pub erosion: f32,
    pub ink_edge: f32,
    pub tex_idx: Option<usize>,
    /// Lit sprite (w3v §2.5): [wrap, curvature, bump, scatter, scatter_g].
    pub lit: Option<[f32; 5]>,
    /// Unit right and up axes of the sprite; the lit normal frame is (right, up, right x up).
    pub axes: [[f32; 3]; 2],
    /// Linear rgb added to the colour after lighting, before coverage; beams scale it by the core.
    pub emission: [f32; 3],
    /// Premul blend: destination keep = 1 - (1 - keep) x occlusion, on a quad with `add` false.
    pub occlusion: Option<f32>,
    /// Alpha x (1 - tail_fade x (1 - v)); v = 0 at the streak tail.
    pub tail_fade: f32,
    /// Beam [core width (0 = no core), noise u offset].
    pub beam: [f32; 2],
    /// Crack decal [radius m, cell m, crack width, radial]; cellular seed = `seed`.
    pub cracks: Option<[f32; 4]>,
    /// Flipbook (cell rect, next cell rect, mix); rect [u0, v0, du, dv] in image uv (v = 0 top).
    pub cell: Option<([f32; 4], [f32; 4], f32)>,
    /// Row of `result.vfx_emitters` (I12).
    pub emitter: u32,
}

#[derive(Clone, Copy)]
pub(crate) struct GpuImpactFlash {
    pub mode: i32,
    pub strength: f32,
    pub threshold: f32,
    pub contrast: f32,
    pub tint: Option<[f32; 3]>,
    pub hero_invert: bool,
}

#[derive(Clone, Copy)]
pub(crate) struct GpuImpactShock {
    pub center_ff: [f32; 2],
    pub radius: f32,
    pub ring_width: f32,
    pub amp_px: f32,
    pub ca: f32,
}

pub(crate) struct GpuFluidDraw {
    pub verts: Vec<[f32; 5]>,
    pub indices: Vec<u32>,
    pub gas_n: usize,
    pub gas_rg: Vec<[f32; 2]>,
    pub bands: Option<std::sync::Arc<Vec<[f32; 4]>>>,
    pub volumetric: bool,
    pub window_xz: [f32; 2],
    pub size_m: f32,
    pub band_centres: [f32; 4],
    pub ink_color: [f32; 3],
    pub wash_steps: [f32; 3],
    pub opacity: f32,
    pub standing_clear: [f32; 2],
    pub floor_y: f32,
}

pub(crate) type EnvLevels = Vec<(usize, usize, Vec<[f32; 3]>)>;

/// One frame for the GPU worker. Positions in it (`meshes`, `ghosts`, `fluids`, `vfx_quads`,
/// `local_lights`) are world minus `origin`, cast to f32 after the subtraction; `view` and
/// `prev_view` stay absolute (f64) and become relative only in uniforms.
pub(crate) struct GpuFrameInput {
    pub frame: usize,
    pub time: f32,
    pub combustion_tick: Option<usize>,
    /// Render origin, `gpu::render_origin(view.eye)`.
    pub origin: V,
    pub view: crate::render_types::View,
    pub prev_view: Option<crate::render_types::View>,
    pub actor_motions: Vec<crate::film::ActorMotionSpan>,
    pub lights: GpuLightsConfig,
    pub env_levels: Option<EnvLevels>,
    pub local_lights: Vec<GpuLocalLightConfig>,
    pub meshes: Vec<GpuMeshFrame>,
    pub fluids: Vec<GpuFluidDraw>,
    pub ghosts: Vec<GpuGhostFrame>,
    pub vfx_quads: Vec<GpuVfxQuad>,
    pub impact_flash: Option<GpuImpactFlash>,
    pub impact_shock: Option<GpuImpactShock>,
    pub ext_frames: Vec<Box<dyn std::any::Any + Send + Sync>>,
    /// Sensor row frame (I12/I13): count fragments per emitter and return the actor slot bits.
    pub measure: bool,
    pub fog_key: Option<[f32; 3]>,
    pub bloom_key: Option<[f32; 2]>,
    /// Screen passes drawn this frame: (index into `GpuShotSetup::screen_shaders`, eased progress, to).
    pub screen: Vec<(usize, f32, crate::screen_shader::ScreenTo)>,
    pub screen_roots: Vec<[f32; 3]>,
}

pub(crate) struct GpuFrameOutput {
    pub frame: usize,
    pub images: Vec<(String, Image)>,
    pub hero_mask: Vec<u8>,
    pub vfx_cover: Vec<u8>,
    pub z_nonzero: Vec<f32>,
    pub is_impact_flash: bool,
    /// I13 actor slot per output pixel (alpha bits 0-4); empty unless the frame had `measure`.
    pub slots: Vec<u8>,
    /// Sprite fragments that passed the depth test per emitter id, at render res; length 1 + the
    /// largest id drawn, empty unless the frame had `measure` and drew a quad.
    pub emitter_frags: Vec<u32>,
    /// Stream pixels not unpacked yet: (w, h, rgba, measure).
    pub raw_rgba: Option<(usize, usize, Vec<u8>, bool)>,
}

// Read a full group before writing its shorter RGB representation over it.
// The destination never reaches the next unread group.
fn compact_rgb(raw: &mut [u8]) {
    let groups = raw.len() / 16;
    for i in 0..groups {
        let [a, b, c, _, d, e, f, _, g, h, j, _, k, l, m, _] = raw.as_chunks::<16>().0[i];
        raw.as_chunks_mut::<12>().0[i] = [a, b, c, d, e, f, g, h, j, k, l, m];
    }
    for i in groups * 4..raw.len() / 4 {
        raw.copy_within(4 * i..4 * i + 3, 3 * i);
    }
}

#[test]
#[allow(clippy::chunks_exact_to_as_chunks)]
fn compact_rgb_matches_scalar_for_tail_pixels() {
    for n in 0..32 {
        let mut data: Vec<u8> = (0..4 * n).map(|v| v as u8).collect();
        let expected: Vec<_> = data
            .chunks_exact(4)
            .flat_map(|p| p[..3].iter().copied())
            .collect();
        compact_rgb(&mut data);
        assert_eq!(&data[..3 * n], expected);
    }
}

impl GpuFrameOutput {
    pub(crate) fn unpack(mut self, need_masks: bool) -> Self {
        if let Some((w, h, mut raw, measure)) = self.raw_rgba.take() {
            if !need_masks && !measure {
                compact_rgb(&mut raw);
                raw.truncate(3 * w * h);
                self.images.push(("rgb".into(), Image { w, h, rgb: raw }));
                return self;
            }
            let unpacked =
                unpack_readback_rgba(self.frame, w, h, &raw, self.is_impact_flash, measure);
            self.images = unpacked.images;
            self.hero_mask = unpacked.hero_mask;
            self.vfx_cover = unpacked.vfx_cover;
            self.z_nonzero = unpacked.z_nonzero;
            self.slots = unpacked.slots;
        }
        self
    }
}

enum WorkerCmd {
    Probe(mpsc::Sender<Result<GpuCaps, String>>),
    Compute(Box<dyn FnOnce(&Gl) + Send>),
    // shared with the session, which begins the shot again after lending the GPU
    BeginShot(Arc<GpuShotSetup>, mpsc::Sender<R<()>>),
    RenderFrame(Box<GpuFrameInput>, mpsc::Sender<R<Option<GpuFrameOutput>>>),
    /// Oldest streamed frame still in the PBO ring, if any.
    CollectFrame(mpsc::Sender<Option<GpuFrameOutput>>),
    /// `EndShot` of a shot that `BeginShot` resumes with the same setup.
    PauseShot(mpsc::Sender<()>),
    EndShot(mpsc::Sender<()>),
}

struct Programs {
    shadow: GLuint,
    backdrop_floor: GLuint,
    mesh: GLuint,
    resolve: GLuint,
    ao_fog: GLuint,
    bloom_extract: GLuint,
    bloom_blur: GLuint,
    tonemap_grade: GLuint,
    ao_fog_layered: Option<GLuint>,
    shadow_instanced: Option<GLuint>,
    mesh_instanced: Option<GLuint>,
    fluid: Option<GLuint>,
    ghost: Option<GLuint>,
    vfx: Option<GLuint>,
    vfx_full: Option<GLuint>,
    ssgi: Option<GLuint>,
    ssr: Option<GLuint>,
    volumetric: Option<GLuint>,
    god_rays: Option<GLuint>,
    outline: Option<GLuint>,
    dof: Option<GLuint>,
    dof_anamorphic: Option<GLuint>,
    motion_blur: Option<GLuint>,
    radial_blur: Option<GLuint>,
    streaks: Option<GLuint>,
    vol_sky_bake: Option<GLuint>,
    atmosphere: Option<GLuint>,
    final_fx: Option<GLuint>,
    aov_pack: Option<GLuint>,
    shell_scene: Option<GLuint>,
}

fn lazy_prog(slot: &mut Option<GLuint>, gl: &Gl, vs: &str, fs: &str) -> Result<GLuint, String> {
    if let Some(id) = *slot {
        return Ok(id);
    }
    let id = gl.compile_program(vs, fs)?;
    *slot = Some(id);
    Ok(id)
}

impl Programs {
    fn compile(gl: &Gl) -> Result<Self, String> {
        let bf_fs = shaders::backdrop_floor_fs();
        let mesh_fs = shaders::mesh_fs();
        let shadow = gl.compile_program(shaders::SHADOW_VS, shaders::SHADOW_FS)?;
        let backdrop_floor = gl.compile_program(shaders::FULLSCREEN_VS, &bf_fs)?;
        let mesh_vs = super::with_depth_glsl(shaders::MESH_VS, gl.depth_mode());
        let mesh = gl.compile_program(&mesh_vs, &mesh_fs)?;
        let resolve = gl.compile_program(shaders::FULLSCREEN_VS, shaders::RESOLVE_FS)?;
        let ao_fog = gl.compile_program(shaders::FULLSCREEN_VS, shaders::AO_FOG_FS)?;
        let bloom_extract =
            gl.compile_program(shaders::FULLSCREEN_VS, shaders::BLOOM_EXTRACT_FS)?;
        let bloom_blur = gl.compile_program(shaders::FULLSCREEN_VS, shaders::BLOOM_BLUR_FS)?;
        let tonemap_grade =
            gl.compile_program(shaders::FULLSCREEN_VS, shaders::TONEMAP_GRADE_FS)?;
        Ok(Self {
            shadow,
            backdrop_floor,
            mesh,
            resolve,
            ao_fog,
            bloom_extract,
            bloom_blur,
            tonemap_grade,
            ao_fog_layered: None,
            shadow_instanced: None,
            mesh_instanced: None,
            fluid: None,
            ghost: None,
            vfx: None,
            vfx_full: None,
            ssgi: None,
            ssr: None,
            volumetric: None,
            god_rays: None,
            outline: None,
            dof: None,
            dof_anamorphic: None,
            motion_blur: None,
            radial_blur: None,
            streaks: None,
            vol_sky_bake: None,
            atmosphere: None,
            final_fx: None,
            aov_pack: None,
            shell_scene: None,
        })
    }

    fn ao_fog_layered(&mut self, gl: &Gl) -> Result<GLuint, String> {
        if let Some(id) = self.ao_fog_layered {
            return Ok(id);
        }
        let fs = shaders::ao_fog_layered_fs();
        lazy_prog(&mut self.ao_fog_layered, gl, shaders::FULLSCREEN_VS, &fs)
    }
    fn shadow_instanced(&mut self, gl: &Gl) -> Result<GLuint, String> {
        lazy_prog(
            &mut self.shadow_instanced,
            gl,
            shaders::SHADOW_INSTANCED_VS,
            shaders::SHADOW_FS,
        )
    }
    fn mesh_instanced(&mut self, gl: &Gl) -> Result<GLuint, String> {
        if let Some(id) = self.mesh_instanced {
            return Ok(id);
        }
        let fs = shaders::mesh_fs();
        let vs = super::with_depth_glsl(shaders::MESH_INSTANCED_VS, gl.depth_mode());
        lazy_prog(&mut self.mesh_instanced, gl, &vs, &fs)
    }
    fn fluid(&mut self, gl: &Gl) -> Result<GLuint, String> {
        if let Some(id) = self.fluid {
            return Ok(id);
        }
        let fs = shaders::fluid_fs();
        lazy_prog(&mut self.fluid, gl, shaders::FLUID_VS, &fs)
    }
    fn ghost(&mut self, gl: &Gl) -> Result<GLuint, String> {
        lazy_prog(&mut self.ghost, gl, shaders::GHOST_VS, shaders::GHOST_FS)
    }
    fn vfx(&mut self, gl: &Gl, program: shaders::VfxProgram) -> Result<GLuint, String> {
        let slot = match program {
            shaders::VfxProgram::Base => &mut self.vfx,
            shaders::VfxProgram::Full => &mut self.vfx_full,
        };
        if let Some(id) = *slot {
            return Ok(id);
        }
        let fs = shaders::vfx_fs(program);
        lazy_prog(slot, gl, shaders::VFX_VS, &fs)
    }
    fn ssgi(&mut self, gl: &Gl) -> Result<GLuint, String> {
        lazy_prog(&mut self.ssgi, gl, shaders::FULLSCREEN_VS, shaders::SSGI_FS)
    }
    fn ssr(&mut self, gl: &Gl) -> Result<GLuint, String> {
        lazy_prog(&mut self.ssr, gl, shaders::FULLSCREEN_VS, shaders::SSR_FS)
    }
    fn volumetric(&mut self, gl: &Gl) -> Result<GLuint, String> {
        if let Some(id) = self.volumetric {
            return Ok(id);
        }
        let fs = super::with_depth_glsl(&shaders::volumetric_fs(), gl.depth_mode());
        lazy_prog(&mut self.volumetric, gl, shaders::FULLSCREEN_VS, &fs)
    }
    fn god_rays(&mut self, gl: &Gl) -> Result<GLuint, String> {
        lazy_prog(
            &mut self.god_rays,
            gl,
            shaders::FULLSCREEN_VS,
            shaders::GOD_RAYS_FS,
        )
    }
    fn outline(&mut self, gl: &Gl) -> Result<GLuint, String> {
        if let Some(id) = self.outline {
            return Ok(id);
        }
        let fs = shaders::outline_fs();
        lazy_prog(&mut self.outline, gl, shaders::FULLSCREEN_VS, &fs)
    }
    fn dof(&mut self, gl: &Gl) -> Result<GLuint, String> {
        lazy_prog(&mut self.dof, gl, shaders::FULLSCREEN_VS, shaders::DOF_FS)
    }
    fn dof_anamorphic(&mut self, gl: &Gl) -> Result<GLuint, String> {
        lazy_prog(
            &mut self.dof_anamorphic,
            gl,
            shaders::FULLSCREEN_VS,
            shaders::DOF_ANAMORPHIC_FS,
        )
    }
    fn motion_blur(&mut self, gl: &Gl) -> Result<GLuint, String> {
        lazy_prog(
            &mut self.motion_blur,
            gl,
            shaders::FULLSCREEN_VS,
            shaders::MOTION_BLUR_FS,
        )
    }
    fn radial_blur(&mut self, gl: &Gl) -> Result<GLuint, String> {
        lazy_prog(
            &mut self.radial_blur,
            gl,
            shaders::FULLSCREEN_VS,
            shaders::RADIAL_BLUR_FS,
        )
    }
    fn streaks(&mut self, gl: &Gl) -> Result<GLuint, String> {
        lazy_prog(
            &mut self.streaks,
            gl,
            shaders::FULLSCREEN_VS,
            shaders::STREAKS_FS,
        )
    }
    fn vol_sky_bake(&mut self, gl: &Gl) -> Result<GLuint, String> {
        if let Some(id) = self.vol_sky_bake {
            return Ok(id);
        }
        let fs = shaders::vol_sky_bake_fs();
        lazy_prog(&mut self.vol_sky_bake, gl, shaders::FULLSCREEN_VS, &fs)
    }
    fn atmosphere(&mut self, gl: &Gl) -> Result<GLuint, String> {
        if let Some(id) = self.atmosphere {
            return Ok(id);
        }
        let fs = shaders::atmosphere_fs();
        lazy_prog(&mut self.atmosphere, gl, shaders::FULLSCREEN_VS, &fs)
    }
    fn final_fx(&mut self, gl: &Gl) -> Result<GLuint, String> {
        lazy_prog(
            &mut self.final_fx,
            gl,
            shaders::FULLSCREEN_VS,
            shaders::FINAL_FX_FS,
        )
    }
    fn aov_pack(&mut self, gl: &Gl) -> Result<GLuint, String> {
        lazy_prog(
            &mut self.aov_pack,
            gl,
            shaders::FULLSCREEN_VS,
            shaders::AOV_PACK_FS,
        )
    }
    fn shell_scene(&mut self, gl: &Gl) -> Result<GLuint, String> {
        if let Some(id) = self.shell_scene {
            return Ok(id);
        }
        let fs = shaders::shell_scene_fs();
        let vs = super::with_depth_glsl(shaders::SHELL_SCENE_VS, gl.depth_mode());
        lazy_prog(&mut self.shell_scene, gl, &vs, &fs)
    }

    fn destroy(&mut self, gl: &Gl) {
        gl.delete_program(self.shadow);
        gl.delete_program(self.backdrop_floor);
        gl.delete_program(self.mesh);
        gl.delete_program(self.resolve);
        gl.delete_program(self.ao_fog);
        gl.delete_program(self.bloom_extract);
        gl.delete_program(self.bloom_blur);
        gl.delete_program(self.tonemap_grade);
        for opt in [
            &mut self.ao_fog_layered,
            &mut self.shadow_instanced,
            &mut self.mesh_instanced,
            &mut self.fluid,
            &mut self.ghost,
            &mut self.vfx,
            &mut self.vfx_full,
            &mut self.ssgi,
            &mut self.ssr,
            &mut self.volumetric,
            &mut self.god_rays,
            &mut self.outline,
            &mut self.dof,
            &mut self.dof_anamorphic,
            &mut self.motion_blur,
            &mut self.radial_blur,
            &mut self.streaks,
            &mut self.vol_sky_bake,
            &mut self.atmosphere,
            &mut self.final_fx,
            &mut self.aov_pack,
            &mut self.shell_scene,
        ] {
            if let Some(id) = opt.take() {
                gl.delete_program(id);
            }
        }
    }
}

struct Targets {
    w: usize,
    h: usize,
    ss: usize,
    scene_fbo: GLuint,
    scene_rts: [GLuint; 6],
    scene_depth: GLuint,
    res_fbo: GLuint,
    res_rts: [GLuint; 6],
    hdr_ping_fbo: [GLuint; 2],
    hdr_ping_tex: [GLuint; 2],
    bloom_fbo: [GLuint; 4],
    bloom_tex: [GLuint; 4],
    bloom_tmp_fbo: [GLuint; 4],
    bloom_tmp_tex: [GLuint; 4],
    ldr_fbo: GLuint,
    ldr_tex: GLuint,
    /// Second display picture (fbo, tex) for screen passes; made by the first shot that has them.
    ldr2: Option<(GLuint, GLuint)>,
    out_fbo: GLuint,
    out_tex: GLuint,
    dir_shadow_size: usize,
    dir_shadow_fbo: GLuint,
    dir_shadow_tex: GLuint,
    local_shadow_size: usize,
    local_shadow_fbo: GLuint,
    local_shadow_tex: GLuint,
}

impl Targets {
    fn new_tex_2d(
        gl: &Gl,
        internal: GLenum,
        w: usize,
        h: usize,
        format: GLenum,
        ty: GLenum,
        filter: GLenum,
    ) -> GLuint {
        let t = gl.gen_texture();
        gl.bind_texture(GL_TEXTURE_2D, t);
        // SAFETY: Null requests texture storage only. No pixel unpack buffer is bound.
        unsafe { gl.tex_image_2d(GL_TEXTURE_2D, 0, internal, w, h, format, ty, null()) };
        gl.tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, filter);
        gl.tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, filter);
        gl.tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE);
        gl.tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);
        t
    }

    fn destroy(&mut self, gl: &Gl) {
        gl.delete_framebuffer(self.scene_fbo);
        for t in self.scene_rts {
            gl.delete_texture(t);
        }
        gl.delete_texture(self.scene_depth);
        gl.delete_framebuffer(self.res_fbo);
        for t in self.res_rts {
            gl.delete_texture(t);
        }
        for i in 0..2 {
            gl.delete_framebuffer(self.hdr_ping_fbo[i]);
            gl.delete_texture(self.hdr_ping_tex[i]);
        }
        for i in 0..4 {
            gl.delete_framebuffer(self.bloom_fbo[i]);
            gl.delete_texture(self.bloom_tex[i]);
            gl.delete_framebuffer(self.bloom_tmp_fbo[i]);
            gl.delete_texture(self.bloom_tmp_tex[i]);
        }
        gl.delete_framebuffer(self.ldr_fbo);
        gl.delete_texture(self.ldr_tex);
        if let Some((f, t)) = self.ldr2.take() {
            gl.delete_framebuffer(f);
            gl.delete_texture(t);
        }
        gl.delete_framebuffer(self.out_fbo);
        gl.delete_texture(self.out_tex);
        gl.delete_framebuffer(self.dir_shadow_fbo);
        gl.delete_texture(self.dir_shadow_tex);
        gl.delete_framebuffer(self.local_shadow_fbo);
        gl.delete_texture(self.local_shadow_tex);
    }

    fn create(
        gl: &Gl,
        w: usize,
        h: usize,
        ss: usize,
        dir_sz: usize,
        local_sz: usize,
    ) -> Result<Self, String> {
        let sw = w * ss;
        let sh = h * ss;
        let make_mrt = |tw: usize,
                        th: usize,
                        with_depth: bool|
         -> Result<(GLuint, [GLuint; 6], GLuint), String> {
            let fbo = gl.gen_framebuffer();
            gl.bind_framebuffer(fbo);
            let specs = [
                (GL_RGBA32F, GL_RGBA, GL_FLOAT, GL_LINEAR),
                (GL_RGBA32F, GL_RGBA, GL_FLOAT, GL_NEAREST),
                (GL_RGBA8, GL_RGBA, GL_UNSIGNED_BYTE, GL_NEAREST),
                (GL_RGBA8, GL_RGBA, GL_UNSIGNED_BYTE, GL_NEAREST),
                (GL_RGBA32F, GL_RGBA, GL_FLOAT, GL_NEAREST),
                (GL_RGBA16F, GL_RGBA, GL_FLOAT, GL_NEAREST),
            ];
            let mut rts = [0; 6];
            for (idx, (int_f, fmt, ty, flt)) in specs.into_iter().enumerate() {
                rts[idx] = Self::new_tex_2d(gl, int_f, tw, th, fmt, ty, flt);
                gl.fbo_tex_2d(GL_COLOR_ATTACHMENT0 + idx as u32, rts[idx]);
            }
            let depth = if with_depth {
                let d = Self::new_tex_2d(
                    gl,
                    GL_DEPTH_COMPONENT32F,
                    tw,
                    th,
                    GL_DEPTH_COMPONENT,
                    GL_FLOAT,
                    GL_NEAREST,
                );
                gl.fbo_tex_2d(GL_DEPTH_ATTACHMENT, d);
                d
            } else {
                0
            };
            gl.draw_buffers(&[
                GL_COLOR_ATTACHMENT0,
                GL_COLOR_ATTACHMENT1,
                GL_COLOR_ATTACHMENT2,
                GL_COLOR_ATTACHMENT3,
                GL_COLOR_ATTACHMENT4,
                GL_COLOR_ATTACHMENT5,
            ]);
            gl.check_framebuffer()?;
            Ok((fbo, rts, depth))
        };

        let (scene_fbo, scene_rts, scene_depth) = make_mrt(sw, sh, true)?;
        let (res_fbo, res_rts, _) = if ss > 1 {
            make_mrt(w, h, false)?
        } else {
            (0, [0; 6], 0)
        };

        let mut hdr_ping_fbo = [0; 2];
        let mut hdr_ping_tex = [0; 2];
        for i in 0..2 {
            let f = gl.gen_framebuffer();
            let t = Self::new_tex_2d(gl, GL_RGBA32F, w, h, GL_RGBA, GL_FLOAT, GL_LINEAR);
            gl.bind_framebuffer(f);
            gl.fbo_tex_2d(GL_COLOR_ATTACHMENT0, t);
            gl.draw_buffers(&[GL_COLOR_ATTACHMENT0]);
            gl.check_framebuffer()?;
            hdr_ping_fbo[i] = f;
            hdr_ping_tex[i] = t;
        }

        let mut bloom_fbo = [0; 4];
        let mut bloom_tex = [0; 4];
        let mut bloom_tmp_fbo = [0; 4];
        let mut bloom_tmp_tex = [0; 4];
        let (mut bw, mut bh) = (w, h);
        for i in 0..4 {
            bw = bw.div_ceil(2).max(1);
            bh = bh.div_ceil(2).max(1);
            for (fbos, texs) in [
                (&mut bloom_fbo, &mut bloom_tex),
                (&mut bloom_tmp_fbo, &mut bloom_tmp_tex),
            ] {
                let f = gl.gen_framebuffer();
                let t = Self::new_tex_2d(gl, GL_RGBA16F, bw, bh, GL_RGBA, GL_FLOAT, GL_LINEAR);
                gl.bind_framebuffer(f);
                gl.fbo_tex_2d(GL_COLOR_ATTACHMENT0, t);
                gl.draw_buffers(&[GL_COLOR_ATTACHMENT0]);
                gl.check_framebuffer()?;
                fbos[i] = f;
                texs[i] = t;
            }
        }

        let (ldr_fbo, ldr_tex) = Self::rgba8(gl, w, h)?;
        let (out_fbo, out_tex) = Self::rgba8(gl, w, h)?;

        let dir_shadow_size = dir_sz.max(32);
        let dir_shadow_fbo = gl.gen_framebuffer();
        let dir_shadow_tex = Self::new_tex_2d(
            gl,
            GL_DEPTH_COMPONENT32F,
            dir_shadow_size,
            dir_shadow_size,
            GL_DEPTH_COMPONENT,
            GL_FLOAT,
            GL_NEAREST,
        );
        gl.bind_framebuffer(dir_shadow_fbo);
        gl.fbo_tex_2d(GL_DEPTH_ATTACHMENT, dir_shadow_tex);
        gl.draw_buffers(&[GL_NONE]);
        gl.read_buffer(GL_NONE);
        gl.check_framebuffer()?;

        let local_shadow_size = local_sz.max(64);
        let (local_shadow_fbo, local_shadow_tex) = Self::local_shadow_array(gl, local_shadow_size)?;

        gl.bind_framebuffer(0);
        Ok(Self {
            w,
            h,
            ss,
            scene_fbo,
            scene_rts,
            scene_depth,
            res_fbo,
            res_rts,
            hdr_ping_fbo,
            hdr_ping_tex,
            bloom_fbo,
            bloom_tex,
            bloom_tmp_fbo,
            bloom_tmp_tex,
            ldr_fbo,
            ldr_tex,
            ldr2: None,
            out_fbo,
            out_tex,
            dir_shadow_size,
            dir_shadow_fbo,
            dir_shadow_tex,
            local_shadow_size,
            local_shadow_fbo,
            local_shadow_tex,
        })
    }

    /// An RGBA8 colour target (fbo, tex) of `w` x `h`, LINEAR, CLAMP.
    fn rgba8(gl: &Gl, w: usize, h: usize) -> Result<(GLuint, GLuint), String> {
        let f = gl.gen_framebuffer();
        let t = Self::new_tex_2d(gl, GL_RGBA8, w, h, GL_RGBA, GL_UNSIGNED_BYTE, GL_LINEAR);
        gl.bind_framebuffer(f);
        gl.fbo_tex_2d(GL_COLOR_ATTACHMENT0, t);
        gl.draw_buffers(&[GL_COLOR_ATTACHMENT0]);
        gl.check_framebuffer()?;
        Ok((f, t))
    }

    /// FBO and `MAX_SHADOW_LAYERS`-layer depth array of `size`² texels for the local shadow maps.
    fn local_shadow_array(gl: &Gl, size: usize) -> Result<(GLuint, GLuint), String> {
        let fbo = gl.gen_framebuffer();
        let tex = gl.gen_texture();
        gl.bind_texture(GL_TEXTURE_2D_ARRAY, tex);
        // SAFETY: Null requests texture storage only. No pixel unpack buffer is bound.
        unsafe {
            gl.tex_image_3d(
                GL_TEXTURE_2D_ARRAY,
                0,
                GL_DEPTH_COMPONENT32F,
                size,
                size,
                shaders::MAX_SHADOW_LAYERS,
                GL_DEPTH_COMPONENT,
                GL_FLOAT,
                null(),
            );
        }
        gl.tex_param_i(GL_TEXTURE_2D_ARRAY, GL_TEXTURE_MIN_FILTER, GL_NEAREST);
        gl.tex_param_i(GL_TEXTURE_2D_ARRAY, GL_TEXTURE_MAG_FILTER, GL_NEAREST);
        gl.tex_param_i(GL_TEXTURE_2D_ARRAY, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE);
        gl.tex_param_i(GL_TEXTURE_2D_ARRAY, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);
        gl.bind_framebuffer(fbo);
        gl.fbo_tex_layer(GL_DEPTH_ATTACHMENT, tex, 0);
        gl.draw_buffers(&[GL_NONE]);
        gl.read_buffer(GL_NONE);
        gl.check_framebuffer()?;
        Ok((fbo, tex))
    }

    /// Reallocates the local shadow array when a light asks for more than `local_shadow_size`
    /// texels per side; it never shrinks, like the directional map.
    fn grow_local_shadow(&mut self, gl: &Gl, size: usize) -> Result<(), String> {
        if size <= self.local_shadow_size {
            return Ok(());
        }
        let (fbo, tex) = Self::local_shadow_array(gl, size)?;
        gl.delete_framebuffer(self.local_shadow_fbo);
        gl.delete_texture(self.local_shadow_tex);
        (
            self.local_shadow_fbo,
            self.local_shadow_tex,
            self.local_shadow_size,
        ) = (fbo, tex, size);
        gl.bind_framebuffer(0);
        Ok(())
    }
}

#[derive(Clone)]
struct UploadedMesh {
    /// Owned by `WorkerState::resident_meshes`; shot teardown must not free it.
    resident: bool,
    vao: GLuint,
    ebo: GLuint,
    /// Coarse index buffer and the clusters that choose between it and `ebo`.
    leaf_lod: Option<(GLuint, std::sync::Arc<crate::modeler::leaf_lod::LeafLod>)>,
    blend_ebo: GLuint,
    pos_vbo: GLuint,
    uv_vbo: GLuint,
    color_vbo: GLuint,
    shell_vbo: GLuint,
    shell_meta: Option<crate::shell::ShellAssetMeta>,
    index_count: usize,
    actor_idx: usize,
    paint: Option<GpuPaintDesc>,
    double_sided: bool,
    node: usize,
    /// Buffer bytes, charged to the resident budget when cached.
    gpu_bytes: usize,
}

/// One cached GPU asset of `WorkerState::resident`.
enum Resident {
    Mesh(Box<UploadedMesh>),
    Tex(GLuint),
}

struct UploadedInstanceGroup {
    meshes: Vec<UploadedMesh>,
    inst_vbo: GLuint,
    instance_count: usize,
    wind_sway: f32,
    crown_shadow: bool,
    cast_shadows: bool,
    crown_center_ext: [f32; 4],
    shadow_spheres: Vec<[f32; 4]>,
}

/// What the volumetric sky texture holds: the first bake fills the whole equirect, later bakes only
/// the region a view sees, so a new view direction redraws it.
#[derive(Clone, Copy, PartialEq)]
enum VolSky {
    Unbaked,
    Full {
        origin: [f32; 3],
    },
    Region {
        origin: [f32; 3],
        view: ([f64; 3], f64),
    },
}

struct ActiveShot {
    stream_keys: BTreeMap<GLuint, [u64; 2]>,
    // Only indirect radiance and inverse depth, never the camera image or reflections.
    gi_cache: Option<[GLuint; 2]>,
    gi_frame: std::cell::Cell<Option<usize>>,
    mirror: Option<geometry::MirrorTarget>,
    rain: Option<rain::RainMap>,
    bounce: bounce::Cache,
    shadow_bounds: std::cell::RefCell<lighting::CasterBounds>,
    setup: Arc<GpuShotSetup>,
    meshes: Vec<UploadedMesh>,
    inst_groups: Vec<UploadedInstanceGroup>,
    gltf_tex: BTreeMap<(usize, usize), (GLuint, bool)>, // (texture, resident-owned)
    vfx_tex: BTreeMap<usize, GLuint>,
    custom_progs: BTreeMap<(usize, usize), CustomProg>,
    fluid_tex: GLuint,
    backdrop_tex: GLuint,
    env_tex: GLuint,
    vol_sky_fbo: GLuint,
    vol_sky_tex: GLuint,
    sky_size: [i32; 2],
    vol_sky: VolSky,
    cloud_noise_tex: GLuint,
    last_lights: Option<GpuLightsConfig>,
    env_max_lod: f32,
    pending: VecDeque<PendingFrame>,
    pbo_idx: usize,
    ext_passes: Vec<Box<dyn crate::ext::GpuRenderPassState>>,
    /// Reduced-res targets: `vol_ext` (sw x sh) for opted-in PostVfx passes, `vol_post` (w x h)
    /// for the local-light scatter pass. `None` at `volumetric_scale == 1.0`.
    vol_ext: Option<VolumetricTargets>,
    vol_post: Option<VolumetricTargets>,
    plume: Option<combustion::Volume>,
    screen: ScreenRes,
}

/// `ActiveShot::gi_cache` and `gi_frame` of a shot paused to lend the GPU.
struct PausedGi {
    setup: Weak<GpuShotSetup>,
    pair: [GLuint; 2],
    frame: Option<usize>,
}

/// GL state of `GpuShotSetup::screen_shaders`: one program and the `textures` per pass (0 = slot
/// not given), and the `screen_pictures` of `ScreenTo::Image`.
#[derive(Default)]
struct ScreenRes {
    progs: Vec<GLuint>,
    tex: Vec<[GLuint; 4]>,
    pictures: Vec<GLuint>,
}

impl ScreenRes {
    /// Compiles every pass and uploads its images; on an error frees what it made.
    fn load(gl: &Gl, setup: &GpuShotSetup) -> R<Self> {
        let mut res = Self::default();
        if let Err(e) = res.fill(gl, setup) {
            res.destroy(gl);
            return Err(e);
        }
        Ok(res)
    }

    fn fill(&mut self, gl: &Gl, setup: &GpuShotSetup) -> R<()> {
        // decoded at full size, top row first: t = 0 is the top of the image
        let mut budget = crate::system::mem_budget_bytes();
        let max_side = gl.get_integer(GL_MAX_TEXTURE_SIZE).max(0) as usize;
        let mut image = |path: &str, wrap: usize| -> R<GLuint> {
            let bytes = crate::buffers::read_file(std::path::Path::new(path), budget as u64)
                .map_err(|e| format!("screen_shaders '{path}': {e}"))?;
            let available = budget.saturating_sub(bytes.capacity());
            let Some(img) = crate::img_decode::decode_image_rgba_budget(&bytes, available)? else {
                return fail(&format!("screen_shaders '{path}': not a PNG or JPEG image"));
            };
            if img.w.max(img.h) > max_side {
                return fail(&format!(
                    "screen_shaders '{path}': image {}x{} px exceeds GPU max texture size {max_side} px",
                    img.w, img.h
                ));
            }
            budget -= img.rgba.len();
            Ok(WorkerState::upload_rgba_tex(
                gl,
                img.w,
                img.h,
                &img.rgba,
                [wrap, wrap],
            ))
        };
        for (i, spec) in setup.screen_shaders.iter().enumerate() {
            let (fs, start) = crate::screen_shader::build_screen_fs(spec);
            let prog = gl
                .compile_program(shaders::FULLSCREEN_VS, &fs)
                .map_err(|e| {
                    format!(
                        "screen_shaders.{i} '{}': {}",
                        spec.name,
                        shaders::user_glsl_lines(&e, start, spec.source.lines().count())
                    )
                })?;
            self.progs.push(prog);
            self.tex.push([0; 4]);
            for (slot, path) in spec.textures.iter().enumerate() {
                if let Some(p) = path {
                    self.tex[i][slot] = image(p.as_str(), 10497)?;
                }
            }
        }
        for p in &setup.screen_pictures {
            self.pictures.push(image(p.as_str(), 33071)?);
        }
        Ok(())
    }

    fn destroy(&mut self, gl: &Gl) {
        for p in self.progs.drain(..) {
            gl.delete_program(p);
        }
        for t in self.tex.drain(..).flatten().chain(self.pictures.drain(..)) {
            if t != 0 {
                gl.delete_texture(t);
            }
        }
    }
}

/// A stream frame read back into PBO `pbo`, collected two frames later.
struct PendingFrame {
    frame: usize,
    pbo: usize,
    is_impact_flash: bool,
    measure: bool,
    /// `overlay::vfx_pass` queries of the frame and their emitters.
    frags: Vec<(GLuint, u32)>,
}

/// A compiled custom_shader program of `ActiveShot::custom_progs`.
struct CustomProg {
    prog: GLuint,
    /// The prelude "Opt-in lighting" group is in: the lighting uniforms are bound per draw.
    lit: bool,
    /// Index into `GpuShotSetup::custom_shaders`.
    spec: usize,
}

#[path = "pipeline_bounce.rs"]
mod bounce;
#[path = "pipeline_combustion.rs"]
mod combustion;
#[path = "pipeline_geometry.rs"]
mod geometry;
#[path = "pipeline_lighting.rs"]
mod lighting;
#[path = "pipeline_overlay.rs"]
mod overlay;
#[path = "pipeline_post.rs"]
mod post;
#[path = "pipeline_rain.rs"]
mod rain;
#[path = "pipeline_readback.rs"]
mod readback;
#[path = "pipeline_timers.rs"]
mod timers;

/// Directional shadow projection: axes (right, up, key), origin, xy scale, map size, depth span, texel.
type DirShadow = (V, V, V, [f64; 3], [f64; 2], f32, f32, f32);

/// Which input mesh index occupies each static mesh's stream VBOs (supports shared instances).
struct StreamSlots {
    keys: Vec<[u64; 2]>,
    previous: BTreeMap<GLuint, [u64; 2]>,
    pos: Vec<usize>,
    blend: Vec<usize>,
}

impl StreamSlots {
    fn upload_pos(&mut self, gl: &Gl, meshes: &[UploadedMesh], mf_idx: usize, mf: &GpuMeshFrame) {
        let sid = mf.static_id;
        if self.pos[sid] != mf_idx {
            let um = &meshes[sid];
            // The driver keeps stream contents until the next write. Key the actual
            // VBO, not the actor, so a different pose cannot reuse stale vertices.
            let key = self.keys[mf_idx];
            if self.previous.insert(um.pos_vbo, key) == Some(key) {
                self.pos[sid] = mf_idx;
                return;
            }
            gl.bind_buffer(GL_ARRAY_BUFFER, um.pos_vbo);
            gl.buffer_data_empty(GL_ARRAY_BUFFER, mf.pos_norms.len() * 24, GL_STREAM_DRAW);
            gl.buffer_sub_data_slice(GL_ARRAY_BUFFER, 0, &mf.pos_norms);
            gl.bind_buffer(GL_ARRAY_BUFFER, 0);
            self.pos[sid] = mf_idx;
        }
    }
}

/// One entry per rendered local shadow map layer (`u_ls_*` uniform arrays).
struct LocalShadowLayers {
    right_tan: Vec<[f32; 4]>,
    up_focal: Vec<[f32; 4]>,
    fwd_near: Vec<[f32; 4]>,
    origin_range: Vec<[f32; 4]>,
}

/// One entry per local light, at most 32 (`u_ll_*` uniform arrays).
struct LocalLightUniforms {
    ies: Vec<[f32; 4]>,
    pos_range: Vec<[f32; 4]>,
    color_int: Vec<[f32; 4]>,
    dir_inner: Vec<[f32; 4]>,
    axis_len: Vec<[f32; 4]>,
    shadow_outer: Vec<[f32; 4]>,
    scatter_glow: Vec<[f32; 3]>,
}

/// Per-frame state shared by the passes from the scene FBO on, built once after the shadow maps.
struct FrameCtx<'a> {
    reflected: Option<crate::render_types::View>,
    gl: &'a Gl,
    targets: &'a Targets,
    input: &'a GpuFrameInput,
    shot: &'a ActiveShot,
    empty_vao: GLuint,
    dyn_vao: GLuint,
    dyn_vbo: GLuint,
    dyn_ebo: GLuint,
    vfx_vao: GLuint,
    vfx_vbo: GLuint,
    dir_shadow: Option<DirShadow>,
    env_max_lod: f32,
    ll: LocalLightUniforms,
    ls: LocalShadowLayers,
    use_vol_sky: bool,
    sky_tonemapped: bool,
}

impl FrameCtx<'_> {
    fn set_view_uniforms(&self, prog: GLuint) {
        let (gl, input, setup) = (self.gl, self.input, &self.shot.setup);
        let (view, w, h) = match &self.reflected {
            Some(v) => (v, v.w, v.h),
            None => (&input.view, setup.sw, setup.sh),
        };
        gl.u3f(
            prog,
            "u_view_eye",
            (view.eye - input.origin).a().map(|v| v as f32),
        );
        gl.u3f(prog, "u_render_origin", input.origin.a().map(|v| v as f32));
        gl.u3f(prog, "u_view_right", view.right.a().map(|v| v as f32));
        gl.u3f(prog, "u_view_up", view.up.a().map(|v| v as f32));
        gl.u3f(prog, "u_view_back", view.back.a().map(|v| v as f32));
        gl.u1f(prog, "u_view_focal", view.focal as f32);
        gl.u2f(prog, "u_view_size", [w as f32, h as f32]);
        gl.u1i(prog, "u_view_ortho", i32::from(view.ortho));
        gl.u1f(
            prog,
            "u_view_near",
            gl.depth_mode().near(view.near, view.range[1]),
        );
        gl.u2f(
            prog,
            "u_view_range",
            [view.range[0] as f32, view.range[1] as f32],
        );
    }

    /// Shared lighting uniforms (view, key lights, shadows, environment, local lights).
    fn bind_lighting(&self, prog: GLuint) {
        let (gl, input, setup) = (self.gl, self.input, &self.shot.setup);
        let film = &setup.film;
        self.set_view_uniforms(prog);
        gl.u1i(prog, "u_pbr", i32::from(film.pbr));
        gl.u1i(prog, "u_shading_toon", i32::from(film.shading_toon));
        gl.u1i(
            prog,
            "u_lighting_dramatic",
            i32::from(film.lighting_dramatic),
        );
        gl.u1f(prog, "u_exposure", input.lights.exposure);
        gl.u1f(prog, "u_pbr_ambient_base", film.pbr_ambient_base);
        gl.u3fv(prog, "u_lights_dir", &input.lights.dir);
        gl.u3fv(prog, "u_lights_color", &input.lights.color);
        gl.u1fv(prog, "u_lights_intensity", &input.lights.intensity);
        gl.u3f(prog, "u_lights_ambient", input.lights.ambient);
        let bounce = &self.shot.bounce;
        gl.u1i(prog, "u_ff_bounce_count", bounce.count);
        if bounce.count > 0 {
            gl.u4fv(prog, "u_ff_bounce", &bounce.discs);
        }

        if let Some((r, u, k, lo, sc, sz, span, texel)) = self.dir_shadow {
            gl.u1i(prog, "u_has_dir_shadow", 1);
            gl.u3f(prog, "u_ds_axis_r", r.a().map(|v| v as f32));
            gl.u3f(prog, "u_ds_axis_u", u.a().map(|v| v as f32));
            gl.u3f(prog, "u_ds_axis_k", k.a().map(|v| v as f32));
            gl.u3f(prog, "u_ds_lo", lo.map(|v| v as f32));
            gl.u2f(prog, "u_ds_scale", [sc[0] as f32, sc[1] as f32]);
            gl.u2f(prog, "u_ds_size_span", [sz, span]);
            gl.u1f(prog, "u_ds_texel", texel);
        } else {
            gl.u1i(prog, "u_has_dir_shadow", 0);
        }
        let hdri = film.hdri.as_ref();
        gl.u1i(
            prog,
            "u_has_env",
            i32::from(input.env_levels.is_some() || hdri.is_some()),
        );
        gl.u1f(
            prog,
            "u_hdri_gain",
            hdri.map_or(-1., |h| h.intensity as f32),
        );
        if let Some(h) = hdri {
            gl.u3fv(prog, "u_hdri_sh", &h.image.sh);
        }
        gl.u1f(prog, "u_env_max_lod", self.env_max_lod);
        gl.u1i(prog, "u_num_local", self.ll.pos_range.len() as i32);
        if !self.ll.pos_range.is_empty() {
            gl.u4fv(prog, "u_ll_pos_range", &self.ll.pos_range);
            gl.u4fv(prog, "u_ll_color_int", &self.ll.color_int);
            gl.u4fv(prog, "u_ll_dir_inner", &self.ll.dir_inner);
            gl.u4fv(prog, "u_ll_axis_len", &self.ll.axis_len);
            gl.u4fv(prog, "u_ll_shadow_outer", &self.ll.shadow_outer);
            gl.u1i(prog, "u_ies_count", (self.ll.ies.len() / 4) as i32);
            if !self.ll.ies.is_empty() {
                gl.u4fv(prog, "u_ies", &self.ll.ies);
            }
        }
        if !self.ls.right_tan.is_empty() {
            gl.u4fv(prog, "u_ls_right_tan", &self.ls.right_tan);
            gl.u4fv(prog, "u_ls_up_focal", &self.ls.up_focal);
            gl.u4fv(prog, "u_ls_fwd_near", &self.ls.fwd_near);
            gl.u4fv(prog, "u_ls_origin_range", &self.ls.origin_range);
        }
    }
}

struct WorkerState {
    gl: Gl,
    _ctx: backend::PlatformContext,
    progs: Programs,
    empty_vao: GLuint,
    dyn_vao: GLuint,
    dyn_vbo: GLuint,
    dyn_ebo: GLuint,
    vfx_vao: GLuint,
    vfx_vbo: GLuint,
    /// Free `GL_SAMPLES_PASSED` queries (I12).
    queries: Vec<GLuint>,
    /// `Some` only for a shot with `gpu_profile: true`.
    timers: Option<timers::PassTimers>,
    pbos: [GLuint; 3],
    pbo_bytes: usize,
    targets: Option<Targets>,
    cloud_noise_3d: Option<GLuint>,
    shot: Option<ActiveShot>,
    paused_gi: Option<PausedGi>,
    combustion: Option<combustion::Checkpoint>,
    resident: ResidentGpuStore<Resident>,
    max_tex_size: usize,
}

fn rgba8_mip_bytes(mut w: usize, mut h: usize) -> usize {
    let mut bytes = 0;
    loop {
        bytes += w * h * 4;
        if w <= 1 && h <= 1 {
            return bytes;
        }
        w = (w / 2).max(1);
        h = (h / 2).max(1);
    }
}

#[test]
fn material_cache_counts_all_levels_including_thin_textures() {
    assert_eq!(rgba8_mip_bytes(1, 1), 4);
    assert_eq!(rgba8_mip_bytes(4, 4), (16 + 4 + 1) * 4);
    assert_eq!(rgba8_mip_bytes(3, 9), (27 + 4 + 2 + 1) * 4);
}

impl WorkerState {
    fn upload_rgba_tex(gl: &Gl, w: usize, h: usize, rgba: &[u8], wrap: [usize; 2]) -> GLuint {
        let tex = gl.gen_texture();
        gl.bind_texture(GL_TEXTURE_2D, tex);
        // SAFETY: The decoded RGBA8 slice contains four bytes per pixel and lives through the upload.
        unsafe {
            gl.tex_image_2d(
                GL_TEXTURE_2D,
                0,
                GL_RGBA8,
                w,
                h,
                GL_RGBA,
                GL_UNSIGNED_BYTE,
                rgba.as_ptr().cast(),
            );
        }
        gl.tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR);
        gl.tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_LINEAR);
        let to_gl_wrap = |w: usize| match w {
            33071 => GL_CLAMP_TO_EDGE,
            33648 => GL_MIRRORED_REPEAT,
            _ => GL_REPEAT,
        };
        gl.tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, to_gl_wrap(wrap[0]));
        gl.tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, to_gl_wrap(wrap[1]));
        tex
    }

    fn ensure_pbo_size(&mut self, bytes: usize) {
        if bytes <= self.pbo_bytes {
            return;
        }
        for p in self.pbos {
            self.gl.bind_buffer(GL_PIXEL_PACK_BUFFER, p);
            self.gl
                .buffer_data_empty(GL_PIXEL_PACK_BUFFER, bytes, GL_STREAM_READ);
        }
        self.gl.bind_buffer(GL_PIXEL_PACK_BUFFER, 0);
        self.pbo_bytes = bytes;
    }

    fn ensure_targets(&mut self, w: usize, h: usize, ss: usize, dir_sz: usize) -> R<()> {
        let need = match &self.targets {
            Some(t) => {
                t.w != w || t.h != h || t.ss != ss || (dir_sz > 0 && t.dir_shadow_size < dir_sz)
            }
            None => true,
        };
        if need {
            if let Some(mut old) = self.targets.take() {
                old.destroy(&self.gl);
            }
            let dsz = dir_sz.max(32);
            self.targets = Some(Targets::create(&self.gl, w, h, ss, dsz, 512)?);
        }
        Ok(())
    }

    /// Reads back the oldest pending stream frame, waiting for that frame only.
    fn collect_next(&mut self) -> Option<GpuFrameOutput> {
        let s = self.shot.as_mut()?;
        let p = s.pending.pop_front()?;
        let out = readback::collect(
            &self.gl,
            &self.pbos,
            &mut self.queries,
            (s.setup.w, s.setup.h),
            p,
        );
        self.gl.bind_buffer(GL_PIXEL_PACK_BUFFER, 0);
        Some(out)
    }

    fn free_gi(gl: &Gl, pair: [GLuint; 2]) {
        for t in pair {
            gl.delete_texture(t);
        }
    }

    /// Ends the shot but keeps its SSGI history for the `begin_shot` that resumes it.
    fn pause_shot(&mut self) {
        if let Some(s) = &mut self.shot
            && let Some(pair) = s.gi_cache.take()
            && let Some(old) = self.paused_gi.replace(PausedGi {
                setup: Arc::downgrade(&s.setup),
                pair,
                frame: s.gi_frame.get(),
            })
        {
            Self::free_gi(&self.gl, old.pair);
        }
        self.end_shot();
    }

    fn end_shot(&mut self) {
        // a session that failed to resume left its history
        if let Some(gi) = self.paused_gi.take_if(|gi| gi.setup.strong_count() == 0) {
            Self::free_gi(&self.gl, gi.pair);
        }
        // only an abandoned shot still has frames here; collecting them repools their queries
        while self.collect_next().is_some() {}
        if let Some(mut s) = self.shot.take() {
            if let Some(mut t) = self.timers.take() {
                t.stop(&self.gl);
                // the last frames' timer results must be ready: poll never waits
                self.gl.finish();
                t.poll(&self.gl);
                if let Some(profile) = &s.setup.gpu_profile {
                    let _ = profile.set(t.summary());
                }
                t.destroy(&self.gl);
            }
            for m in s.meshes {
                Self::delete_uploaded_mesh(&self.gl, m);
            }
            for ig in s.inst_groups {
                for m in ig.meshes {
                    Self::delete_uploaded_mesh(&self.gl, m);
                }
                self.gl.delete_buffer(ig.inst_vbo);
            }
            for (t, resident) in s.gltf_tex.into_values() {
                if !resident {
                    self.gl.delete_texture(t);
                }
            }
            for t in s.vfx_tex.into_values() {
                self.gl.delete_texture(t);
            }
            for cp in s.custom_progs.into_values() {
                self.gl.delete_program(cp.prog);
            }
            self.gl.delete_texture(s.fluid_tex);
            self.gl.delete_texture(s.backdrop_tex);
            self.gl.delete_texture(s.env_tex);
            if let Some(mirror) = s.mirror {
                mirror.destroy(&self.gl);
            }
            if let Some(rain) = s.rain {
                rain.destroy(&self.gl);
            }
            if let Some(pair) = s.gi_cache {
                Self::free_gi(&self.gl, pair);
            }
            if s.vol_sky_fbo != 0 {
                self.gl.delete_framebuffer(s.vol_sky_fbo);
            }
            if s.vol_sky_tex != 0 {
                self.gl.delete_texture(s.vol_sky_tex);
            }
            for pass in &s.ext_passes {
                pass.destroy(&self.gl);
            }
            for vt in s.vol_ext.iter().chain(&s.vol_post) {
                vt.destroy(&self.gl);
            }
            #[allow(clippy::collapsible_if)]
            if let (Some(volume), Some(config)) = (s.plume, s.setup.combustion) {
                if let Some(old) = self.combustion.replace(combustion::Checkpoint {
                    config,
                    volume,
                    stored: Instant::now(),
                }) {
                    old.volume.destroy(&self.gl);
                }
            }
            s.screen.destroy(&self.gl);
        }
        self.trim_resident(resident_cache::cache_ttl());
    }

    fn trim_resident(&mut self, ttl: std::time::Duration) {
        debug_assert!(self.shot.is_none());
        let mut dropped = self.resident.evict(Instant::now(), ttl);
        let vram = self.gl.video_memory();
        if let Some(field) = self.combustion.take() {
            let budget = crate::system::cache_budget();
            let bytes = field.bytes();
            if bytes <= budget.gpu_resident
                && (ttl.is_zero() || field.stored.elapsed() < ttl)
                && vram.is_none_or(|(total, free)| free >= total / 8 && bytes <= total / 4)
            {
                self.combustion = Some(field);
            } else {
                field.volume.destroy(&self.gl);
            }
        }
        let bytes = self.combustion.as_ref().map_or(0, |field| field.bytes());
        dropped.extend(self.resident.trim_after_shot(vram, bytes));
        for r in dropped {
            Self::release(&self.gl, r);
        }
        self.resident.publish();
    }

    fn release(gl: &Gl, r: Resident) {
        match r {
            Resident::Mesh(m) => Self::free_mesh(gl, &m),
            Resident::Tex(t) => gl.delete_texture(t),
        }
    }

    fn ensure_cloud_noise_3d(&mut self) -> GLuint {
        if let Some(t) = self.cloud_noise_3d {
            return t;
        }
        let data = generate_cloud_noise_3d();
        let tex = self.gl.gen_texture();
        self.gl.bind_texture(GL_TEXTURE_3D, tex);
        // SAFETY: The noise generator fills every voxel with four bytes in the requested cubic volume.
        unsafe {
            self.gl.tex_image_3d(
                GL_TEXTURE_3D,
                0,
                GL_RGBA8,
                64,
                64,
                64,
                GL_RGBA,
                GL_UNSIGNED_BYTE,
                data.as_ptr().cast(),
            );
        }
        self.gl
            .tex_param_i(GL_TEXTURE_3D, GL_TEXTURE_MIN_FILTER, GL_LINEAR);
        self.gl
            .tex_param_i(GL_TEXTURE_3D, GL_TEXTURE_MAG_FILTER, GL_LINEAR);
        self.gl
            .tex_param_i(GL_TEXTURE_3D, GL_TEXTURE_WRAP_S, GL_REPEAT);
        self.gl
            .tex_param_i(GL_TEXTURE_3D, GL_TEXTURE_WRAP_T, GL_REPEAT);
        self.gl
            .tex_param_i(GL_TEXTURE_3D, GL_TEXTURE_WRAP_R, GL_REPEAT);
        self.cloud_noise_3d = Some(tex);
        tex
    }

    fn delete_uploaded_mesh(gl: &Gl, m: UploadedMesh) {
        if !m.resident {
            Self::free_mesh(gl, &m);
        }
    }

    fn free_mesh(gl: &Gl, m: &UploadedMesh) {
        gl.delete_vao(m.vao);
        gl.delete_buffer(m.ebo);
        if let Some((id, ..)) = &m.leaf_lod {
            gl.delete_buffer(*id);
        }
        gl.delete_buffer(m.blend_ebo);
        gl.delete_buffer(m.pos_vbo);
        gl.delete_buffer(m.uv_vbo);
        if m.color_vbo != 0 {
            gl.delete_buffer(m.color_vbo);
        }
        if m.shell_vbo != 0 {
            gl.delete_buffer(m.shell_vbo);
        }
    }

    fn upload_static_mesh(gl: &Gl, sm: &GpuMeshStatic, inst_vbo: GLuint) -> UploadedMesh {
        let vao = gl.gen_vao();
        let ebo = gl.gen_buffer();
        let blend_ebo = gl.gen_buffer();
        let pos_vbo = gl.gen_buffer();
        let uv_vbo = gl.gen_buffer();

        let n_verts = sm.vertex_count.max(sm.uv0.len()).max(sm.uv1.len()).max(1);
        let mut uvs = Vec::with_capacity(n_verts);
        for i in 0..n_verts {
            let a = sm.uv0.get(i).copied().unwrap_or([0.0, 0.0]);
            let b = sm.uv1.get(i).copied().unwrap_or([0.0, 0.0]);
            uvs.push([a[0], a[1], b[0], b[1]]);
        }

        gl.bind_vao(vao);
        gl.bind_buffer(GL_ARRAY_BUFFER, pos_vbo);
        if let Some(ref pns) = sm.static_pos_norms {
            gl.buffer_data_slice(GL_ARRAY_BUFFER, pns, GL_STATIC_DRAW);
        }
        gl.vertex_attrib_f32(0, 3, 24, 0);
        gl.vertex_attrib_f32(1, 3, 24, 12);

        gl.bind_buffer(GL_ARRAY_BUFFER, uv_vbo);
        gl.buffer_data_slice(GL_ARRAY_BUFFER, &uvs, GL_STATIC_DRAW);
        gl.vertex_attrib_f32(2, 2, 16, 0);
        gl.vertex_attrib_f32(3, 2, 16, 8);

        let color_vbo = if sm.colors.len() == n_verts && !sm.colors.is_empty() {
            let c_vbo = gl.gen_buffer();
            gl.bind_buffer(GL_ARRAY_BUFFER, c_vbo);
            gl.buffer_data_slice(GL_ARRAY_BUFFER, &sm.colors, GL_STATIC_DRAW);
            gl.vertex_attrib_f32(4, 4, 16, 0);
            c_vbo
        } else {
            0
        };

        let shell_vbo = if sm.shell_mask.len() == n_verts
            && !sm.shell_mask.is_empty()
            && sm.shell_meta.is_some()
        {
            let s_vbo = gl.gen_buffer();
            let mut packed = Vec::<[f32; 8]>::with_capacity(n_verts);
            for i in 0..n_verts {
                let m = sm.shell_mask[i];
                let rp = sm.rest_pos.get(i).copied().unwrap_or([0.0; 3]);
                packed.push([m[0], m[1], m[2], m[3], rp[0], rp[1], rp[2], 0.0]);
            }
            gl.bind_buffer(GL_ARRAY_BUFFER, s_vbo);
            gl.buffer_data_slice(GL_ARRAY_BUFFER, &packed, GL_STATIC_DRAW);
            gl.vertex_attrib_f32(10, 4, 32, 0);
            gl.vertex_attrib_f32(11, 3, 32, 16);
            s_vbo
        } else {
            0
        };

        if inst_vbo != 0 {
            gl.bind_buffer(GL_ARRAY_BUFFER, inst_vbo);
            for slot in 0..5u32 {
                gl.vertex_attrib_f32(5 + slot, 4, 80, (slot as usize) * 16);
                gl.vertex_attrib_divisor(5 + slot, 1);
            }
        }

        let mut extra_bytes = 0;
        let leaf_lod = if inst_vbo == 0
            && sm
                .paint
                .as_ref()
                .and_then(|p| p.finish)
                .is_some_and(|f| f.shader_id == 14)
        {
            crate::modeler::leaf_lod::build(&sm.uv0, &sm.indices).map(|(indices, lod)| {
                let buffer = gl.gen_buffer();
                gl.bind_buffer(GL_ELEMENT_ARRAY_BUFFER, buffer);
                gl.buffer_data_slice(GL_ELEMENT_ARRAY_BUFFER, &indices, GL_STATIC_DRAW);
                extra_bytes = indices.len() * 4 + lod.probes.len() * 12;
                (buffer, std::sync::Arc::new(lod))
            })
        } else {
            None
        };
        gl.bind_buffer(GL_ELEMENT_ARRAY_BUFFER, ebo);
        gl.buffer_data_slice(GL_ELEMENT_ARRAY_BUFFER, &sm.indices, GL_STATIC_DRAW);

        gl.bind_vao(0);
        let shell_meta = sm.shell_meta.map(|mut meta| {
            if sm.uv0.is_empty() {
                meta.has_uv = false;
            }
            meta
        });

        UploadedMesh {
            resident: false,
            vao,
            ebo,
            leaf_lod,
            blend_ebo,
            pos_vbo,
            uv_vbo,
            color_vbo,
            shell_vbo,
            shell_meta,
            index_count: sm.indices.len(),
            actor_idx: sm.actor_idx,
            paint: sm.paint,
            double_sided: sm.double_sided,
            node: sm.node,
            // pos+normal and uv0+uv1 per vertex, optional colour and shell data, index + blend index
            gpu_bytes: n_verts * (24 + 16)
                + if color_vbo != 0 { n_verts * 16 } else { 0 }
                + if shell_vbo != 0 { n_verts * 32 } else { 0 }
                + sm.indices.len() * 8
                + extra_bytes,
        }
    }

    fn begin_shot(&mut self, setup: Arc<GpuShotSetup>) -> R<()> {
        self.end_shot();
        if setup.film.shadow > self.max_tex_size {
            return fail(&format!(
                "shadow_size: got {}, above this GPU's max texture size {} px per side",
                setup.film.shadow, self.max_tex_size
            ));
        }
        self.ensure_targets(setup.w, setup.h, setup.ss, setup.film.shadow)?;
        if setup.stream_readback {
            self.ensure_pbo_size(setup.w * setup.h * 4);
        }
        if !setup.screen_shaders.is_empty()
            && let Some(t) = self.targets.as_mut()
            && t.ldr2.is_none()
        {
            t.ldr2 = Some(Targets::rgba8(&self.gl, setup.w, setup.h)?);
            self.gl.bind_framebuffer(0);
        }
        let mut screen = ScreenRes::load(&self.gl, &setup)?;

        let now = Instant::now();
        let mut gltf_tex = BTreeMap::new();
        for (actor_idx, tex_id, w, h, rgba, key) in &setup.gltf_textures {
            let upload = |gl: &Gl| {
                let tex = Self::upload_rgba_tex(gl, *w, *h, rgba, [10497, 10497]);
                gl.filter_material_texture();
                tex
            };
            let entry = match key {
                None => (upload(&self.gl), false),
                Some(k) => match self.resident.get(k, now) {
                    Some(&Resident::Tex(t)) => {
                        resident_cache::record_hit();
                        (t, true)
                    }
                    _ => {
                        resident_cache::record_upload();
                        let t = upload(&self.gl);
                        let bytes = rgba8_mip_bytes(*w, *h);
                        for old in self
                            .resident
                            .insert(k.clone(), Resident::Tex(t), bytes, now)
                        {
                            Self::release(&self.gl, old);
                        }
                        (t, true)
                    }
                },
            };
            gltf_tex.insert((*actor_idx, *tex_id), entry);
        }
        let mut vfx_tex = BTreeMap::new();
        for (tex_idx, w, h, rgba) in &setup.vfx_textures {
            vfx_tex.insert(
                *tex_idx,
                Self::upload_rgba_tex(&self.gl, *w, *h, rgba, [33071, 33071]),
            );
        }
        let backdrop_tex = if let Some((bw, bh, ref data)) = setup.film.backdrop_rgba {
            let t = self.gl.gen_texture();
            self.gl.bind_texture(GL_TEXTURE_2D, t);
            // SAFETY: The backdrop holds bw * bh contiguous RGB float triples and remains live through upload.
            unsafe {
                self.gl.tex_image_2d(
                    GL_TEXTURE_2D,
                    0,
                    GL_RGB32F,
                    bw,
                    bh,
                    GL_RGB,
                    GL_FLOAT,
                    data.as_ptr().cast(),
                );
            }
            self.gl
                .tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR);
            self.gl
                .tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_LINEAR);
            self.gl
                .tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE);
            self.gl
                .tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);
            t
        } else {
            Self::upload_rgba_tex(&self.gl, 1, 1, &[0, 0, 0, 0], [33071, 33071])
        };
        let env_tex = Self::upload_rgba_tex(&self.gl, 1, 1, &[0, 0, 0, 255], [10497, 33071]);
        let fluid_tex = self.gl.gen_texture();
        self.gl.bind_texture(GL_TEXTURE_2D, fluid_tex);
        self.gl
            .tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR);
        self.gl
            .tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_LINEAR);
        self.gl
            .tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_BORDER);
        self.gl
            .tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_BORDER);

        let mut meshes = Vec::with_capacity(setup.meshes.len());
        for sm in &setup.meshes {
            let Some(key) = &sm.resident else {
                meshes.push(Self::upload_static_mesh(&self.gl, sm, 0));
                continue;
            };
            if let Some(Resident::Mesh(um)) = self.resident.get(key, now) {
                resident_cache::record_hit();
                // geometry is fingerprinted into the key; paint is per-shot metadata
                meshes.push(UploadedMesh {
                    paint: sm.paint,
                    ..um.as_ref().clone()
                });
                continue;
            }
            resident_cache::record_upload();
            let um = UploadedMesh {
                resident: true,
                ..Self::upload_static_mesh(&self.gl, sm, 0)
            };
            let bytes = um.gpu_bytes;
            for old in self.resident.insert(
                key.clone(),
                Resident::Mesh(Box::new(um.clone())),
                bytes,
                now,
            ) {
                Self::release(&self.gl, old);
            }
            meshes.push(um);
        }

        let mut inst_groups = Vec::with_capacity(setup.instance_groups.len());
        for ig in &setup.instance_groups {
            let inst_vbo = self.gl.gen_buffer();
            self.gl.bind_buffer(GL_ARRAY_BUFFER, inst_vbo);
            self.gl
                .buffer_data_slice(GL_ARRAY_BUFFER, &ig.instances, GL_STATIC_DRAW);
            self.gl.bind_buffer(GL_ARRAY_BUFFER, 0);
            let group_meshes = ig
                .meshes
                .iter()
                .map(|sm| Self::upload_static_mesh(&self.gl, sm, inst_vbo))
                .collect();
            let shadow_spheres = if ig.cast_shadows {
                let mut bmin = [f32::INFINITY; 3];
                let mut bmax = [f32::NEG_INFINITY; 3];
                for sm in &ig.meshes {
                    if let Some(ref pns) = sm.static_pos_norms {
                        for pn in pns {
                            for k in 0..3 {
                                bmin[k] = bmin[k].min(pn[k]);
                                bmax[k] = bmax[k].max(pn[k]);
                            }
                        }
                    }
                }
                if bmin[0].is_finite() {
                    let pc = [
                        0.5 * (bmin[0] + bmax[0]),
                        0.5 * (bmin[1] + bmax[1]),
                        0.5 * (bmin[2] + bmax[2]),
                    ];
                    let dx = bmax[0] - bmin[0];
                    let dy = bmax[1] - bmin[1];
                    let dz = bmax[2] - bmin[2];
                    let pr = 0.5 * (dx * dx + dy * dy + dz * dz).sqrt();
                    ig.instances
                        .iter()
                        .map(|row| {
                            let cx = row[0] * pc[0] + row[4] * pc[1] + row[8] * pc[2] + row[12];
                            let cy = row[1] * pc[0] + row[5] * pc[1] + row[9] * pc[2] + row[13];
                            let cz = row[2] * pc[0] + row[6] * pc[1] + row[10] * pc[2] + row[14];
                            let sx = (row[0] * row[0] + row[1] * row[1] + row[2] * row[2]).sqrt();
                            let sy = (row[4] * row[4] + row[5] * row[5] + row[6] * row[6]).sqrt();
                            let sz = (row[8] * row[8] + row[9] * row[9] + row[10] * row[10]).sqrt();
                            [cx, cy, cz, pr * sx.max(sy).max(sz)]
                        })
                        .collect()
                } else {
                    Vec::new()
                }
            } else {
                Vec::new()
            };
            inst_groups.push(UploadedInstanceGroup {
                meshes: group_meshes,
                inst_vbo,
                instance_count: ig.instances.len(),
                wind_sway: ig.wind_sway,
                crown_shadow: ig.crown_shadow,
                cast_shadows: ig.cast_shadows,
                crown_center_ext: ig.crown_center_ext,
                shadow_spheres,
            });
        }

        let mut custom_progs = BTreeMap::new();
        // instanced meshes have no custom_shader draw (shot/renderer.rs reports it): nothing to compile
        let instanced: Vec<usize> = setup
            .instance_groups
            .iter()
            .flat_map(|ig| ig.meshes.iter().map(|m| m.actor_idx))
            .collect();
        for (spec_idx, (actor_idx, sidx, spec)) in setup.custom_shaders.iter().enumerate() {
            if instanced.contains(actor_idx) {
                continue;
            }
            let (fs_src, user_line, lit) = shaders::build_custom_mesh_fs(spec);
            let vs_src = super::with_depth_glsl(shaders::MESH_VS, self.gl.depth_mode());
            match self.gl.compile_program(&vs_src, &fs_src) {
                Ok(prog) => {
                    custom_progs.insert(
                        (*actor_idx, *sidx),
                        CustomProg {
                            prog,
                            lit,
                            spec: spec_idx,
                        },
                    );
                }
                Err(e) => {
                    for cp in custom_progs.into_values() {
                        self.gl.delete_program(cp.prog);
                    }
                    for m in meshes {
                        Self::delete_uploaded_mesh(&self.gl, m);
                    }
                    for ig in inst_groups {
                        for m in ig.meshes {
                            Self::delete_uploaded_mesh(&self.gl, m);
                        }
                        self.gl.delete_buffer(ig.inst_vbo);
                    }
                    for (t, resident) in gltf_tex.into_values() {
                        if !resident {
                            self.gl.delete_texture(t);
                        }
                    }
                    for t in vfx_tex.into_values() {
                        self.gl.delete_texture(t);
                    }
                    self.gl.delete_texture(fluid_tex);
                    self.gl.delete_texture(backdrop_tex);
                    self.gl.delete_texture(env_tex);
                    screen.destroy(&self.gl);
                    return fail(&format!(
                        "custom_shader '{}': {}",
                        spec.source_path,
                        shaders::user_glsl_lines(&e, user_line, spec.source.lines().count())
                    ));
                }
            }
        }

        let use_vol_sky = setup.film.background_source == crate::film::BackgroundSource::Atmosphere;
        // Moving and stationary clouds share the same angular resolution.
        let sky_size = if setup.film.cinematic {
            let h = setup.sh.clamp(512, 1280) as i32;
            [(2 * setup.sw as i32).clamp(2 * h, 4096), h]
        } else {
            [1024, 512]
        };
        let (vol_sky_fbo, vol_sky_tex) = if use_vol_sky {
            let t = Targets::new_tex_2d(
                &self.gl,
                GL_RGBA32F,
                sky_size[0] as usize,
                sky_size[1] as usize,
                GL_RGBA,
                GL_FLOAT,
                GL_LINEAR,
            );
            self.gl.bind_texture(GL_TEXTURE_2D, t);
            self.gl
                .tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_REPEAT);
            self.gl
                .tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);
            let f = self.gl.gen_framebuffer();
            self.gl.bind_framebuffer(f);
            self.gl.fbo_tex_2d(GL_COLOR_ATTACHMENT0, t);
            self.gl.bind_framebuffer(0);
            (f, t)
        } else {
            (0, 0)
        };
        let cloud_noise_tex = if setup.film.atmosphere.and_then(|a| a.clouds).is_some() {
            self.ensure_cloud_noise_3d()
        } else {
            0
        };

        let setup = setup;
        let mut ext_passes = Vec::with_capacity(setup.ext_passes.len());
        for p in &setup.ext_passes {
            ext_passes.push(p.create_gpu_state(&self.gl, shaders::FULLSCREEN_VS)?);
        }
        let scale = setup.volumetric_scale;
        let reduced_ext = ext_passes
            .iter()
            .any(|p| p.stage() == crate::ext::RenderStage::PostVfx && p.supports_reduced_res());
        let vol_ext = if reduced_ext {
            VolumetricTargets::create(&self.gl, setup.sw, setup.sh, scale)?
        } else {
            None
        };
        let vol_post = VolumetricTargets::create(&self.gl, setup.w, setup.h, scale)?;
        self.timers = setup
            .gpu_profile
            .as_ref()
            .map(|_| timers::PassTimers::default());
        let resumed = self
            .paused_gi
            .take_if(|gi| gi.setup.as_ptr() == Arc::as_ptr(&setup));
        let gi_frame = resumed.as_ref().and_then(|gi| gi.frame);
        let gi_cache = resumed.map(|gi| gi.pair).or_else(|| {
            (setup.stream_readback
                && setup.film.cinematic
                && setup.film.pbr
                && setup.film.ssgi.is_some_and(|v| v > 0.0))
            .then(|| {
                std::array::from_fn(|_| {
                    Targets::new_tex_2d(
                        &self.gl, GL_RGBA16F, setup.w, setup.h, GL_RGBA, GL_FLOAT, GL_NEAREST,
                    )
                })
            })
        });
        self.shot = Some(ActiveShot {
            stream_keys: BTreeMap::new(),
            gi_cache,
            gi_frame: std::cell::Cell::new(gi_frame),
            mirror: None,
            rain: None,
            bounce: bounce::Cache::default(),
            shadow_bounds: Default::default(),
            setup,
            meshes,
            inst_groups,
            gltf_tex,
            vfx_tex,
            custom_progs,
            fluid_tex,
            backdrop_tex,
            env_tex,
            vol_sky_fbo,
            vol_sky_tex,
            sky_size,
            vol_sky: VolSky::Unbaked,
            cloud_noise_tex,
            last_lights: None,
            env_max_lod: 0.0,
            pending: VecDeque::new(),
            pbo_idx: 0,
            ext_passes,
            vol_ext,
            vol_post,
            plume: None,
            screen,
        });
        Ok(())
    }

    fn render_frame(&mut self, input: GpuFrameInput) -> R<Option<GpuFrameOutput>> {
        let Some(mut shot) = self.shot.take() else {
            return fail("GPU worker has no active shot");
        };
        if let Some(t) = &mut self.timers {
            t.poll(&self.gl);
        }
        let res = self.render_frame_inner(&mut shot, input);
        // a pass that failed left its query running; end it so the next frame's does not nest
        if let Some(t) = &mut self.timers {
            t.stop(&self.gl);
        }
        if res.is_err()
            && let Some(volume) = shot.plume.take()
        {
            volume.destroy(&self.gl);
        }
        self.shot = Some(shot);
        res
    }

    fn render_frame_inner(
        &mut self,
        shot: &mut ActiveShot,
        input: GpuFrameInput,
    ) -> R<Option<GpuFrameOutput>> {
        if let Some(fl) = input.fluids.iter().find(|fl| fl.gas_n > self.max_tex_size) {
            return fail(&format!(
                "vfx_fluid_2d gas_n: got {}, above this GPU's max texture size {} px per side (uploaded as a gas_n x gas_n texture)",
                fl.gas_n, self.max_tex_size
            ));
        }
        let shadow_starts = lighting::shadow_layer_starts(&input.local_lights, shot.setup.film.pbr);
        let shadow_size = input
            .local_lights
            .iter()
            .zip(&shadow_starts)
            .filter(|(_, s)| s.is_some())
            .map(|(l, _)| l.shadow_size)
            .max();
        if let (Some(t), Some(size)) = (self.targets.as_mut(), shadow_size) {
            t.grow_local_shadow(&self.gl, size)?;
        }
        let gl = &self.gl;
        let progs = &mut self.progs;
        let targets = self.targets.as_ref().ok_or("missing GPU targets")?;
        // opt-in timing: each call ends the previous group's query before starting its own
        let mut pass = |name: &'static str| {
            if let Some(t) = &mut self.timers {
                t.start(gl, name);
            }
        };

        if shot.setup.has_rgb
            && let Some(c) = shot.setup.combustion
            && let Some(tick) = input.combustion_tick
        {
            pass("sim");
            if shot.plume.is_none()
                && let Some(field) = self.combustion.take()
            {
                if field.reusable(c, tick) {
                    resident_cache::restored_combustion();
                    shot.plume = Some(field.volume);
                } else {
                    field.volume.destroy(gl);
                }
            }
            if shot.plume.is_none() {
                shot.plume = Some(combustion::Volume::new(
                    gl,
                    c.resolution,
                    self.max_tex_size,
                )?);
            }
            shot.plume
                .as_mut()
                .unwrap()
                .advance(gl, self.empty_vao, c, tick);
        }
        pass("shadow");
        geometry::apply_paint_overrides(shot, &input);
        let mut slots = StreamSlots {
            keys: input.meshes.iter().map(|m| m.pos_norms.keys()).collect(),
            previous: std::mem::take(&mut shot.stream_keys),
            pos: vec![usize::MAX; shot.meshes.len()],
            blend: vec![usize::MAX; shot.meshes.len()],
        };
        shot.bounce.update(&shot.setup, &input, &slots.keys);
        lighting::upload_env_mips(gl, shot, &input);
        let env_max_lod = shot.env_max_lod;
        let dir_shadow = lighting::dir_shadow_pass(gl, progs, targets, shot, &input, &mut slots)?;
        let (ls, ll_shadow_start) = lighting::local_shadow_pass(
            gl,
            progs,
            targets,
            shot,
            &input,
            &mut slots,
            &shadow_starts,
        )?;
        let ll = lighting::local_light_uniforms(&input, &ll_shadow_start);
        rain::shelter_pass(gl, progs, shot, &input, &mut slots, self.max_tex_size)?;
        pass("sky");
        let (use_vol_sky, sky_tonemapped) =
            geometry::bake_vol_sky(gl, progs, shot, &input, self.empty_vao)?;

        pass("geometry");
        if shot.mirror.is_none()
            && let Some(m) = shot.setup.film.planar_reflection
            && m.strength > 0.0
            && input.view.eye.1 > m.y
        {
            shot.mirror = Some(geometry::MirrorTarget::create(gl, &shot.setup, m.scale)?);
        }
        let mut f = FrameCtx {
            reflected: None,
            gl,
            targets,
            input: &input,
            shot,
            empty_vao: self.empty_vao,
            dyn_vao: self.dyn_vao,
            dyn_vbo: self.dyn_vbo,
            dyn_ebo: self.dyn_ebo,
            vfx_vao: self.vfx_vao,
            vfx_vbo: self.vfx_vbo,
            dir_shadow,
            env_max_lod,
            ll,
            ls,
            use_vol_sky,
            sky_tonemapped,
        };
        geometry::mirror_pass(&mut f, progs, &mut slots)?;
        geometry::backdrop_floor_pass(&f, progs);
        let ext_view = overlay::ext_view_uniforms(&f);
        overlay::ext_pre_opaque(&f, &ext_view);
        // clip control is global GL state: scene geometry only, left off on every exit
        gl.scene_clip(true);
        let geometry = geometry::opaque_pass(&f, progs, &mut slots)
            .map(|()| geometry::blend_pass(&f, progs.mesh, &mut slots));
        gl.scene_clip(false);
        geometry?;
        pass("overlay");
        overlay::fluid_pass(&f, progs)?;
        overlay::ghost_pass(&f, progs)?;
        // shortcut: a later pass failing leaks these queries; repool them if that gets common
        let frags = overlay::vfx_pass(&f, progs, &mut self.queries)?;
        let depth_src = overlay::depth_source(&f);
        overlay::ext_post_vfx(&f, &ext_view, &depth_src);
        pass("resolve");
        let mut rts = post::resolve_pass(&f, progs);
        pass("post");
        let hdr = post::post_pass(&f, progs, &rts, &depth_src)?;
        if input.combustion_tick.is_some() {
            // Alpha AOV reads coverage before grading repacks alpha as readability flags.
            rts[0] = hdr;
        }
        pass("readback");
        shot.stream_keys = slots.previous;
        readback::readback_pass(
            gl,
            targets,
            &self.pbos,
            &mut self.queries,
            progs,
            shot,
            &input,
            rts,
            frags,
        )
    }
}

fn unpack_readback_rgba(
    frame: usize,
    w: usize,
    h: usize,
    raw: &[u8],
    is_impact_flash: bool,
    measure: bool,
) -> GpuFrameOutput {
    let n = w * h;
    let mut rgb = vec![0u8; n * 3];
    let mut hero_mask = vec![0u8; n];
    let mut vfx_cover = vec![0u8; n];
    let mut z_nonzero = vec![0.0f32; n];
    let slots = if measure {
        raw.as_chunks::<4>().0.iter().map(|px| px[3] & 31).collect()
    } else {
        Vec::new()
    };
    for (i, (px, rgb_out)) in raw
        .as_chunks::<4>()
        .0
        .iter()
        .zip(rgb.as_chunks_mut::<3>().0.iter_mut())
        .enumerate()
    {
        rgb_out[0] = px[0];
        rgb_out[1] = px[1];
        rgb_out[2] = px[2];
        let bits = px[3];
        hero_mask[i] = u8::from((bits & 128) != 0);
        z_nonzero[i] = if (bits & 64) != 0 { 1.0 } else { 0.0 };
        vfx_cover[i] = if (bits & 32) != 0 { 8 } else { 0 };
    }
    GpuFrameOutput {
        frame,
        images: vec![("rgb".into(), Image { w, h, rgb })],
        hero_mask,
        vfx_cover,
        z_nonzero,
        is_impact_flash,
        slots,
        emitter_frags: Vec::new(),
        raw_rgba: None,
    }
}

struct GpuWorkerHandle {
    tx: mpsc::SyncSender<WorkerCmd>,
}

fn recv_command(
    rx: &mpsc::Receiver<WorkerCmd>,
    deadline: Option<Instant>,
    active: bool,
) -> Result<WorkerCmd, mpsc::RecvTimeoutError> {
    let Some(deadline) = deadline.filter(|_| !active) else {
        return Ok(rx.recv()?);
    };
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(mpsc::RecvTimeoutError::Timeout);
    }
    rx.recv_timeout(remaining)
}

#[test]
fn idle_expiry_wakes_gpu_worker_without_a_new_shot() {
    let (tx, rx) = mpsc::channel();
    let deadline = Instant::now() + std::time::Duration::from_millis(2);
    assert!(matches!(
        recv_command(&rx, Some(deadline), false),
        Err(mpsc::RecvTimeoutError::Timeout)
    ));
    // A queued probe cannot postpone expiry. An active shot must never be interrupted.
    tx.send(WorkerCmd::Probe(mpsc::channel().0)).unwrap();
    assert!(matches!(
        recv_command(&rx, Some(deadline), false),
        Err(mpsc::RecvTimeoutError::Timeout)
    ));
    assert!(matches!(
        recv_command(&rx, Some(deadline), true),
        Ok(WorkerCmd::Probe(_))
    ));
    drop(tx);
    assert!(matches!(
        recv_command(&rx, None, false),
        Err(mpsc::RecvTimeoutError::Disconnected)
    ));
}

fn spawn_worker() -> Result<GpuWorkerHandle, String> {
    let (tx, rx) = mpsc::sync_channel::<WorkerCmd>(8);
    let (init_tx, init_rx) = mpsc::channel::<Result<(), String>>();
    std::thread::Builder::new()
        .name("formframe-gpu".into())
        .spawn(move || {
            let (gl, caps, ctx) = match backend::create_context() {
                Ok(v) => v,
                Err(e) => {
                    let _ = init_tx.send(Err(e));
                    return;
                }
            };
            gl.pixel_store_i(GL_PACK_ALIGNMENT, 1);
            gl.pixel_store_i(GL_UNPACK_ALIGNMENT, 1);
            let progs = match Programs::compile(&gl) {
                Ok(p) => p,
                Err(e) => {
                    let _ = init_tx.send(Err(e));
                    return;
                }
            };
            let empty_vao = gl.gen_vao();
            let dyn_vao = gl.gen_vao();
            let dyn_vbo = gl.gen_buffer();
            let dyn_ebo = gl.gen_buffer();
            let vfx_vao = gl.gen_vao();
            let vfx_vbo = gl.gen_buffer();
            overlay::vfx_vertex_layout(&gl, vfx_vao, vfx_vbo);
            let pbos = [gl.gen_buffer(), gl.gen_buffer(), gl.gen_buffer()];
            let mut state = WorkerState {
                gl,
                _ctx: ctx,
                progs,
                empty_vao,
                dyn_vao,
                dyn_vbo,
                dyn_ebo,
                vfx_vao,
                vfx_vbo,
                queries: Vec::new(),
                timers: None,
                pbos,
                pbo_bytes: 0,
                targets: None,
                cloud_noise_3d: None,
                shot: None,
                paused_gi: None,
                combustion: None,
                resident: ResidentGpuStore::default(),
                max_tex_size: caps.max_tex_size,
            };
            let _ = init_tx.send(Ok(()));

            // Arm one wakeup after a shot. Probes and compute commands do not extend its deadline.
            let ttl = resident_cache::cache_ttl();
            let mut deadline = None;
            loop {
                let cmd = match recv_command(&rx, deadline, state.shot.is_some()) {
                    Ok(cmd) => cmd,
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        state.trim_resident(ttl);
                        deadline = None;
                        continue;
                    }
                };
                let ended = matches!(cmd, WorkerCmd::PauseShot(_) | WorkerCmd::EndShot(_));
                match cmd {
                    WorkerCmd::Probe(reply) => {
                        let _ = reply.send(Ok(caps.clone()));
                    }
                    WorkerCmd::Compute(run) => run(&state.gl),
                    WorkerCmd::BeginShot(setup, reply) => {
                        let _ = reply.send(state.begin_shot(setup));
                    }
                    WorkerCmd::RenderFrame(frame, reply) => {
                        let _ = reply.send(state.render_frame(*frame));
                    }
                    WorkerCmd::CollectFrame(reply) => {
                        let _ = reply.send(state.collect_next());
                    }
                    WorkerCmd::PauseShot(reply) => {
                        state.pause_shot();
                        let _ = reply.send(());
                    }
                    WorkerCmd::EndShot(reply) => {
                        state.end_shot();
                        let _ = reply.send(());
                    }
                }
                if ended && !ttl.is_zero() {
                    deadline = Instant::now().checked_add(ttl);
                }
            }
            state.end_shot();
            if let Some(gi) = state.paused_gi.take() {
                WorkerState::free_gi(&state.gl, gi.pair);
            }
            if let Some(field) = state.combustion.take() {
                field.volume.destroy(&state.gl);
            }
            for r in state.resident.drain() {
                WorkerState::release(&state.gl, r);
            }
            if let Some(mut t) = state.targets.take() {
                t.destroy(&state.gl);
            }
            if let Some(t3d) = state.cloud_noise_3d.take() {
                state.gl.delete_texture(t3d);
            }
            state.progs.destroy(&state.gl);
            state.gl.delete_vao(state.empty_vao);
            state.gl.delete_vao(state.dyn_vao);
            state.gl.delete_buffer(state.dyn_vbo);
            state.gl.delete_buffer(state.dyn_ebo);
            state.gl.delete_vao(state.vfx_vao);
            state.gl.delete_buffer(state.vfx_vbo);
            for &q in &state.queries {
                state.gl.delete_query(q);
            }
            if let Some(t) = state.timers.take() {
                t.destroy(&state.gl);
            }
            for p in state.pbos {
                state.gl.delete_buffer(p);
            }
        })
        .map_err(|e| format!("failed to spawn GPU worker thread: {e}"))?;

    match init_rx.recv() {
        Ok(Ok(())) => Ok(GpuWorkerHandle { tx }),
        Ok(Err(e)) => Err(e),
        Err(_) => Err("GPU worker terminated during initialization".into()),
    }
}

fn worker() -> Result<&'static GpuWorkerHandle, String> {
    static WORKER: OnceLock<Result<GpuWorkerHandle, String>> = OnceLock::new();
    match WORKER.get_or_init(spawn_worker) {
        Ok(w) => Ok(w),
        Err(e) => Err(e.clone()),
    }
}

/// Submit an extension's compute pass to the existing render context. Buffer names stay valid
/// across calls. Never wait for a nested command from inside a render pass.
pub fn with_compute<T: Send + 'static>(
    run: impl FnOnce(&Gl) -> T + Send + 'static,
) -> Result<T, String> {
    if std::thread::current().name() == Some("formframe-gpu") {
        return Err("nested GPU dispatch".into());
    }
    let (tx, rx) = mpsc::channel();
    worker()?
        .tx
        .send(WorkerCmd::Compute(Box::new(move |gl| {
            let _ = tx.send(run(gl));
        })))
        .map_err(|_| "GPU worker unavailable")?;
    rx.recv().map_err(|_| "GPU compute response dropped".into())
}

pub(crate) fn probe() -> Result<GpuCaps, String> {
    let w = worker()?;
    let (tx, rx) = mpsc::channel();
    w.tx.send(WorkerCmd::Probe(tx))
        .map_err(|_| "GPU worker unavailable".to_string())?;
    rx.recv()
        .map_err(|_| "GPU probe response dropped".to_string())?
}

/// One shot on the GPU worker while its request holds `lease`. A heavy shot lends the GPU to
/// waiting light requests between frames: it collects its frames still on the GPU, ends the shot
/// and begins it again from the same setup afterwards. A frame depends only on that setup, its
/// own input (environment, sky bake, paint overrides and extension draws are rebuilt from them)
/// and the SSGI history, which the worker keeps over the pause, so the frames come out as without it.
pub(crate) struct GpuSession<'l> {
    tx: mpsc::SyncSender<WorkerCmd>,
    setup: Arc<GpuShotSetup>,
    lease: &'l super::GpuLease,
    in_flight: VecDeque<mpsc::Receiver<R<Option<GpuFrameOutput>>>>,
    /// Outputs read back but not returned yet; more than one only after the GPU was lent.
    held: VecDeque<GpuFrameOutput>,
    /// Frames sent since `BeginShot`; the GPU is lent only after one, so the shot always advances.
    since_begin: usize,
    active: bool,
}

impl<'l> GpuSession<'l> {
    pub(crate) fn start(setup: GpuShotSetup, lease: &'l super::GpuLease) -> R<Self> {
        let w = worker().map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { e.into() })?;
        let mut session = Self {
            tx: w.tx.clone(),
            setup: Arc::new(setup),
            lease,
            in_flight: VecDeque::new(),
            held: VecDeque::new(),
            since_begin: 0,
            active: false,
        };
        session.begin()?;
        Ok(session)
    }

    fn begin(&mut self) -> R<()> {
        self.lease.activate();
        self.active = true;
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(WorkerCmd::BeginShot(self.setup.clone(), reply_tx))
            .map_err(|_| "GPU worker channel closed")?;
        reply_rx.recv().map_err(|_| "GPU init response lost")??;
        self.since_begin = 0;
        Ok(())
    }

    /// Next submitted frame not yet returned, in frame order; None once all are. Handing these out
    /// one by one keeps the last frames from waiting for each other and for the shot teardown.
    pub(crate) fn next_submitted(&mut self) -> R<Option<GpuFrameOutput>> {
        if let Some(out) = self.held.pop_front() {
            return Ok(Some(out));
        }
        while let Some(rx) = self.in_flight.pop_front() {
            let out = rx.recv().map_err(|_| "GPU frame response lost")??;
            if out.is_some() {
                return Ok(out);
            }
        }
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(WorkerCmd::CollectFrame(reply_tx))
            .map_err(|_| "GPU worker channel closed")?;
        Ok(reply_rx.recv().map_err(|_| "GPU frame response lost")?)
    }

    /// `cmd`: `EndShot`, or `PauseShot` when the shot begins again.
    fn end(&mut self, cmd: fn(mpsc::Sender<()>) -> WorkerCmd) -> R<Vec<GpuFrameOutput>> {
        let mut out = Vec::new();
        while let Some(frame) = self.next_submitted()? {
            out.push(frame);
        }
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(cmd(reply_tx))
            .map_err(|_| "GPU worker channel closed")?;
        reply_rx.recv().map_err(|_| "GPU finish response lost")?;
        self.active = false;
        self.lease.deactivate();
        Ok(out)
    }

    /// Sends `frame`; returns the output due now, if any, in frame order. Lending the GPU does not
    /// change which one: temporal exposure feeds each output back into the next frame's gain.
    pub(crate) fn submit_frame(&mut self, frame: GpuFrameInput) -> R<Vec<GpuFrameOutput>> {
        GpuLocalLightConfig::report_dropped(&frame.local_lights, self.setup.film.pbr);
        if self.since_begin > 0 && self.lease.wanted() {
            self.held = self.end(WorkerCmd::PauseShot)?.into();
            self.begin()?;
        }
        let submitted = frame.frame;
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(WorkerCmd::RenderFrame(Box::new(frame), reply_tx))
            .map_err(|_| "GPU worker channel closed")?;
        self.since_begin += 1;
        self.in_flight.push_back(reply_rx);
        if self.in_flight.len() >= 2
            && let Some(prev_rx) = self.in_flight.pop_front()
        {
            self.held
                .extend(prev_rx.recv().map_err(|_| "GPU frame response lost")??);
        }
        // one reply in flight, plus the two frames the PBO ring keeps
        let lag = if self.setup.stream_readback { 3 } else { 1 };
        Ok(release(&mut self.held, submitted, lag)
            .into_iter()
            .collect())
    }

    pub(crate) fn finish(mut self) -> R<Vec<GpuFrameOutput>> {
        self.end(WorkerCmd::EndShot)
    }
}

/// The oldest held output once it is `lag` frames behind the `submitted` one.
fn release(
    held: &mut VecDeque<GpuFrameOutput>,
    submitted: usize,
    lag: usize,
) -> Option<GpuFrameOutput> {
    if held.front()?.frame + lag > submitted {
        return None;
    }
    held.pop_front()
}

#[test]
fn lending_the_gpu_keeps_the_output_lag() {
    let output = |frame| GpuFrameOutput {
        frame,
        images: vec![],
        hero_mask: vec![],
        vfx_cover: vec![],
        z_nonzero: vec![],
        is_impact_flash: false,
        slots: vec![],
        emitter_frags: vec![],
        raw_rgba: None,
    };
    for lag in [1, 3] {
        let mut held = VecDeque::new();
        let mut begin = 0;
        for n in 0usize..12 {
            // lent before the ring filled, in steady state, and again while outputs are held
            if [1, 5, 6].contains(&n) {
                held.extend((begin.max(n.saturating_sub(lag))..n).map(output));
                begin = n;
            }
            if n >= begin + lag {
                held.push_back(output(n - lag));
            }
            let out = release(&mut held, n, lag).map(|o| o.frame);
            assert_eq!(out, n.checked_sub(lag), "lag {lag}, frame {n}");
        }
    }
}

impl Drop for GpuSession<'_> {
    fn drop(&mut self) {
        if self.active {
            while let Some(rx) = self.in_flight.pop_front() {
                let _ = rx.recv();
            }
            let (reply_tx, reply_rx) = mpsc::channel();
            let _ = self.tx.send(WorkerCmd::EndShot(reply_tx));
            let _ = reply_rx.recv();
            self.lease.deactivate();
        }
    }
}

fn hash3_periodic(ix: i32, iy: i32, iz: i32, period: i32, salt: u32) -> [f32; 3] {
    let wx = ix.rem_euclid(period) as u32;
    let wy = iy.rem_euclid(period) as u32;
    let wz = iz.rem_euclid(period) as u32;
    let mix = |s: u32| -> f32 {
        let mut h = wx
            .wrapping_mul(0x9e37_79b1)
            .wrapping_add(wy.wrapping_mul(0x85eb_ca77))
            .wrapping_add(wz.wrapping_mul(0xc2b2_ae3d))
            .wrapping_add(s);
        h ^= h >> 16;
        h = h.wrapping_mul(0x7feb_352d);
        h ^= h >> 15;
        h = h.wrapping_mul(0x846c_a68b);
        h ^= h >> 16;
        (h & 0x00ff_ffff) as f32 / 16_777_216.0
    };
    [
        mix(salt),
        mix(salt.wrapping_add(0x517c_c1b7)),
        mix(salt.wrapping_add(0xa29d_3f11)),
    ]
}

fn worley3_tile(u: f32, v: f32, w: f32, period: i32, salt: u32) -> f32 {
    let pf = period as f32;
    let px = u * pf;
    let py = v * pf;
    let pz = w * pf;
    let ix = px.floor() as i32;
    let iy = py.floor() as i32;
    let iz = pz.floor() as i32;
    let mut min_d2 = 9.0f32;
    for dz in -1..=1 {
        for dy in -1..=1 {
            for dx in -1..=1 {
                let cx = ix + dx;
                let cy = iy + dy;
                let cz = iz + dz;
                let jit = hash3_periodic(cx, cy, cz, period, salt);
                let fx = cx as f32 + jit[0] - px;
                let fy = cy as f32 + jit[1] - py;
                let fz = cz as f32 + jit[2] - pz;
                let d2 = fx * fx + fy * fy + fz * fz;
                if d2 < min_d2 {
                    min_d2 = d2;
                }
            }
        }
    }
    (1.0 - min_d2.sqrt().clamp(0.0, 1.0)).clamp(0.0, 1.0)
}

fn value3_tile(u: f32, v: f32, w: f32, period: i32, salt: u32) -> f32 {
    let pf = period as f32;
    let px = u * pf;
    let py = v * pf;
    let pz = w * pf;
    let ix = px.floor() as i32;
    let iy = py.floor() as i32;
    let iz = pz.floor() as i32;
    let fx = px - ix as f32;
    let fy = py - iy as f32;
    let fz = pz - iz as f32;
    let sx = fx * fx * (3.0 - 2.0 * fx);
    let sy = fy * fy * (3.0 - 2.0 * fy);
    let sz = fz * fz * (3.0 - 2.0 * fz);
    let c = |dx: i32, dy: i32, dz: i32| hash3_periodic(ix + dx, iy + dy, iz + dz, period, salt)[0];
    let x00 = c(0, 0, 0) + (c(1, 0, 0) - c(0, 0, 0)) * sx;
    let x10 = c(0, 1, 0) + (c(1, 1, 0) - c(0, 1, 0)) * sx;
    let x01 = c(0, 0, 1) + (c(1, 0, 1) - c(0, 0, 1)) * sx;
    let x11 = c(0, 1, 1) + (c(1, 1, 1) - c(0, 1, 1)) * sx;
    let y0 = x00 + (x10 - x00) * sy;
    let y1 = x01 + (x11 - x01) * sy;
    y0 + (y1 - y0) * sz
}

fn perlin_fbm_tile(u: f32, v: f32, w: f32) -> f32 {
    value3_tile(u, v, w, 4, 211) * 0.57
        + value3_tile(u, v, w, 8, 337) * 0.29
        + value3_tile(u, v, w, 16, 503) * 0.14
}

fn generate_cloud_noise_3d() -> Vec<u8> {
    const N: usize = 64;
    let mut out = vec![0u8; N * N * N * 4];
    crate::parallel::rows(&mut out, N * N * 4, |z, slice| {
        let w = (z as f32 + 0.5) / N as f32;
        for y in 0..N {
            let v = (y as f32 + 0.5) / N as f32;
            for x in 0..N {
                let u = (x as f32 + 0.5) / N as f32;
                let w1 = worley3_tile(u, v, w, 4, 17);
                let w2 = worley3_tile(u, v, w, 8, 53);
                let w3 = worley3_tile(u, v, w, 16, 109);
                let p = perlin_fbm_tile(u, v, w);
                let w_fbm = w1 * 0.625 + w2 * 0.25 + w3 * 0.125;
                let r = ((p * 0.65 + w_fbm * 0.55 - 0.15) / 0.85).clamp(0.0, 1.0);
                let idx = (y * N + x) * 4;
                slice[idx] = (r * 255.0).round() as u8;
                slice[idx + 1] = (w1 * 255.0).round() as u8;
                slice[idx + 2] = (w2 * 255.0).round() as u8;
                slice[idx + 3] = (w3 * 255.0).round() as u8;
            }
        }
    });
    out
}

#[test]
fn streamed_rgb_matches_full_readback_for_all_mask_bits() {
    let frame = |measure| GpuFrameOutput {
        frame: 7,
        images: vec![],
        hero_mask: vec![],
        vfx_cover: vec![],
        z_nonzero: vec![],
        is_impact_flash: false,
        slots: vec![],
        emitter_frags: vec![9],
        raw_rgba: Some((
            16,
            16,
            (0u8..=255).flat_map(|b| [b, !b, b ^ 85, b]).collect(),
            measure,
        )),
    };
    let rgb = frame(false).unpack(false);
    let full = frame(false).unpack(true);
    assert_eq!(rgb.images[0].1.rgb, full.images[0].1.rgb);
    assert!(rgb.hero_mask.is_empty() && rgb.vfx_cover.is_empty() && rgb.z_nonzero.is_empty());
    assert_eq!(full.hero_mask[128], 1);
    assert_eq!(full.vfx_cover[32], 8);
    assert_eq!(full.z_nonzero[64], 1.);
    let measured = frame(true).unpack(false);
    assert_eq!(measured.hero_mask, full.hero_mask);
    assert_eq!(measured.slots[255], 31);
    assert_eq!(measured.emitter_frags, [9]);
}
