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
use std::sync::{OnceLock, mpsc};

#[derive(Clone, Copy)]
pub(crate) struct GpuOutlineConfig {
    pub ink: bool,
    pub color: [f32; 3],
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
    pub shadow: usize,
    pub ao: bool,
    pub ao_strength: f32,
    pub contact: bool,
    pub floor: bool,
    pub floor_y: Option<f32>,
    pub floor_color: Option<[f32; 3]>,
    pub pbr: bool,
    pub tone: bool,
    pub tone_mode: i32,
    pub transparent: bool,
    pub ssr: Option<f32>,
    pub ssgi: Option<f32>,
    pub npr: crate::material::NprStyle,
    pub outline: Option<GpuOutlineConfig>,
    pub aerial_fog: Option<GpuAerialFogConfig>,
    pub god_rays: Option<GpuGodRaysConfig>,
    pub ca: Option<f32>,
    pub sharpen: Option<f32>,
    pub fog: Option<([f32; 3], f32, f32, f32)>,
    pub bloom: Option<(f32, f32, usize)>,
    pub dof: Option<(Option<f32>, f32)>,
    pub balance: Option<[[f32; 3]; 3]>,
    pub vignette: Option<[f32; 3]>,
    pub grain: Option<[f32; 2]>,
    pub lens: Option<crate::film::LensConfig>,
    pub atmosphere: Option<crate::film::AtmosphereConfig>,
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

pub(crate) struct GpuShotSetup {
    pub w: usize,
    pub h: usize,
    pub ss: usize,
    pub sw: usize,
    pub sh: usize,
    pub passes: Vec<String>,
    pub has_rgb: bool,
    pub stream_readback: bool,
    pub film: GpuFilmConfig,
    pub center: [f32; 3],
    pub radius: f32,
    pub default_floor_y: f32,
    pub meshes: Vec<GpuMeshStatic>,
    pub terrain_mesh_ids: Vec<usize>,
    pub instance_groups: Vec<GpuInstanceGroupStatic>,
    pub gltf_textures: Vec<(usize, usize, usize, usize, Vec<u8>, Option<AssetKey>)>,
    pub vfx_textures: Vec<(usize, usize, usize, Vec<u8>)>,
    pub custom_shaders: Vec<(usize, usize, CustomShaderSpec)>,
    pub ext_passes: Vec<std::sync::Arc<dyn crate::ext::PreparedRenderShot>>,
    /// `volumetric_scale` in `0.25..=1.0`; `1.0` keeps every volumetric pass at full res.
    pub volumetric_scale: f32,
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

pub(crate) struct GpuMeshFrame {
    pub static_id: usize,
    pub pos_norms: Vec<[f32; 6]>,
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

pub(crate) struct GpuVfxQuad {
    pub points: [[f32; 3]; 4],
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
    pub ink_color: [f32; 3],
    pub wash_steps: [f32; 3],
    pub opacity: f32,
    pub standing_clear: [f32; 2],
    pub floor_y: f32,
}

pub(crate) type EnvLevels = Vec<(usize, usize, Vec<[f32; 3]>)>;

pub(crate) struct GpuFrameInput {
    pub frame: usize,
    pub time: f32,
    pub view: crate::shot::View,
    pub prev_view: Option<crate::shot::View>,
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
}

pub(crate) struct GpuFrameOutput {
    pub frame: usize,
    pub images: Vec<(String, Image)>,
    pub hero_mask: Vec<u8>,
    pub vfx_cover: Vec<u8>,
    pub z_nonzero: Vec<f32>,
    pub is_impact_flash: bool,
    pub raw_rgba: Option<(usize, usize, Vec<u8>)>,
}

impl GpuFrameOutput {
    fn from_raw_rgba(
        frame: usize,
        w: usize,
        h: usize,
        raw: Vec<u8>,
        is_impact_flash: bool,
    ) -> Self {
        Self {
            frame,
            images: Vec::new(),
            hero_mask: Vec::new(),
            vfx_cover: Vec::new(),
            z_nonzero: Vec::new(),
            is_impact_flash,
            raw_rgba: Some((w, h, raw)),
        }
    }

    pub(crate) fn unpack(mut self) -> Self {
        if let Some((w, h, raw)) = self.raw_rgba.take() {
            let unpacked = unpack_readback_rgba(self.frame, w, h, &raw, self.is_impact_flash);
            self.images = unpacked.images;
            self.hero_mask = unpacked.hero_mask;
            self.vfx_cover = unpacked.vfx_cover;
            self.z_nonzero = unpacked.z_nonzero;
        }
        self
    }
}

enum WorkerCmd {
    Probe(mpsc::Sender<Result<GpuCaps, String>>),
    BeginShot(Box<GpuShotSetup>, mpsc::Sender<R<()>>),
    RenderFrame(Box<GpuFrameInput>, mpsc::Sender<R<Option<GpuFrameOutput>>>),
    EndShot(mpsc::Sender<R<Vec<GpuFrameOutput>>>),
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
    shadow_instanced: Option<GLuint>,
    mesh_instanced: Option<GLuint>,
    fluid: Option<GLuint>,
    ghost: Option<GLuint>,
    vfx: Option<GLuint>,
    ssgi: Option<GLuint>,
    ssr: Option<GLuint>,
    volumetric: Option<GLuint>,
    god_rays: Option<GLuint>,
    outline: Option<GLuint>,
    dof: Option<GLuint>,
    dof_anamorphic: Option<GLuint>,
    motion_blur: Option<GLuint>,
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
        let mesh = gl.compile_program(shaders::MESH_VS, &mesh_fs)?;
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
            shadow_instanced: None,
            mesh_instanced: None,
            fluid: None,
            ghost: None,
            vfx: None,
            ssgi: None,
            ssr: None,
            volumetric: None,
            god_rays: None,
            outline: None,
            dof: None,
            dof_anamorphic: None,
            motion_blur: None,
            streaks: None,
            vol_sky_bake: None,
            atmosphere: None,
            final_fx: None,
            aov_pack: None,
            shell_scene: None,
        })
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
        lazy_prog(
            &mut self.mesh_instanced,
            gl,
            shaders::MESH_INSTANCED_VS,
            &fs,
        )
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
    fn vfx(&mut self, gl: &Gl) -> Result<GLuint, String> {
        if let Some(id) = self.vfx {
            return Ok(id);
        }
        let fs = shaders::vfx_fs();
        lazy_prog(&mut self.vfx, gl, shaders::VFX_VS, &fs)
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
        let fs = shaders::volumetric_fs();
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
        lazy_prog(&mut self.shell_scene, gl, shaders::SHELL_SCENE_VS, &fs)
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
            &mut self.shadow_instanced,
            &mut self.mesh_instanced,
            &mut self.fluid,
            &mut self.ghost,
            &mut self.vfx,
            &mut self.ssgi,
            &mut self.ssr,
            &mut self.volumetric,
            &mut self.god_rays,
            &mut self.outline,
            &mut self.dof,
            &mut self.dof_anamorphic,
            &mut self.motion_blur,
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
        gl.tex_image_2d(GL_TEXTURE_2D, 0, internal, w, h, format, ty, null());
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
                    GL_DEPTH_COMPONENT24,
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

        let make_rgba8 = |tw: usize, th: usize| -> Result<(GLuint, GLuint), String> {
            let f = gl.gen_framebuffer();
            let t = Self::new_tex_2d(gl, GL_RGBA8, tw, th, GL_RGBA, GL_UNSIGNED_BYTE, GL_LINEAR);
            gl.bind_framebuffer(f);
            gl.fbo_tex_2d(GL_COLOR_ATTACHMENT0, t);
            gl.draw_buffers(&[GL_COLOR_ATTACHMENT0]);
            gl.check_framebuffer()?;
            Ok((f, t))
        };
        let (ldr_fbo, ldr_tex) = make_rgba8(w, h)?;
        let (out_fbo, out_tex) = make_rgba8(w, h)?;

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
        let local_shadow_fbo = gl.gen_framebuffer();
        let local_shadow_tex = gl.gen_texture();
        gl.bind_texture(GL_TEXTURE_2D_ARRAY, local_shadow_tex);
        gl.tex_image_3d(
            GL_TEXTURE_2D_ARRAY,
            0,
            GL_DEPTH_COMPONENT32F,
            local_shadow_size,
            local_shadow_size,
            32,
            GL_DEPTH_COMPONENT,
            GL_FLOAT,
            null(),
        );
        gl.tex_param_i(GL_TEXTURE_2D_ARRAY, GL_TEXTURE_MIN_FILTER, GL_NEAREST);
        gl.tex_param_i(GL_TEXTURE_2D_ARRAY, GL_TEXTURE_MAG_FILTER, GL_NEAREST);
        gl.tex_param_i(GL_TEXTURE_2D_ARRAY, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE);
        gl.tex_param_i(GL_TEXTURE_2D_ARRAY, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);
        gl.bind_framebuffer(local_shadow_fbo);
        gl.fbo_tex_layer(GL_DEPTH_ATTACHMENT, local_shadow_tex, 0);
        gl.draw_buffers(&[GL_NONE]);
        gl.read_buffer(GL_NONE);
        gl.check_framebuffer()?;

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
}

#[derive(Clone)]
struct UploadedMesh {
    /// Owned by `WorkerState::resident_meshes`; shot teardown must not free it.
    resident: bool,
    vao: GLuint,
    ebo: GLuint,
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

struct ActiveShot {
    setup: GpuShotSetup,
    meshes: Vec<UploadedMesh>,
    inst_groups: Vec<UploadedInstanceGroup>,
    gltf_tex: BTreeMap<(usize, usize), (GLuint, bool)>, // (texture, resident-owned)
    vfx_tex: BTreeMap<usize, GLuint>,
    custom_progs: BTreeMap<
        (usize, usize),
        (
            GLuint,
            CustomBlend,
            bool,
            BTreeMap<String, CustomUniformVal>,
        ),
    >,
    fluid_tex: GLuint,
    backdrop_tex: GLuint,
    env_tex: GLuint,
    vol_sky_fbo: GLuint,
    vol_sky_tex: GLuint,
    vol_sky_baked: bool,
    cloud_noise_tex: GLuint,
    last_lights: Option<GpuLightsConfig>,
    env_max_lod: f32,
    pending: VecDeque<(usize, usize, bool)>, // (frame_idx, pbo_idx, is_impact_flash)
    pbo_idx: usize,
    ext_passes: Vec<Box<dyn crate::ext::GpuRenderPassState>>,
    /// Reduced-res targets: `vol_ext` (sw x sh) for opted-in PostVfx passes, `vol_post` (w x h)
    /// for the local-light scatter pass. `None` at `volumetric_scale == 1.0`.
    vol_ext: Option<VolumetricTargets>,
    vol_post: Option<VolumetricTargets>,
}

struct WorkerState {
    gl: Gl,
    _ctx: backend::PlatformContext,
    progs: Programs,
    empty_vao: GLuint,
    dyn_vao: GLuint,
    dyn_vbo: GLuint,
    dyn_ebo: GLuint,
    pbos: [GLuint; 3],
    pbo_bytes: usize,
    targets: Option<Targets>,
    cloud_noise_3d: Option<GLuint>,
    shot: Option<ActiveShot>,
    resident_meshes: ResidentGpuStore<UploadedMesh>,
    resident_tex: ResidentGpuStore<GLuint>,
}

impl WorkerState {
    fn upload_rgba_tex(gl: &Gl, w: usize, h: usize, rgba: &[u8], wrap: [usize; 2]) -> GLuint {
        let tex = gl.gen_texture();
        gl.bind_texture(GL_TEXTURE_2D, tex);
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

    fn end_shot(&mut self) -> R<Vec<GpuFrameOutput>> {
        let mut trailing = Vec::new();
        if let Some(mut s) = self.shot.take() {
            if !s.pending.is_empty() {
                let bytes = s.setup.w * s.setup.h * 4;
                self.gl.finish();
                while let Some((f_idx, pbo_i, flash)) = s.pending.pop_front() {
                    let mut raw = vec![0u8; bytes];
                    self.gl.bind_buffer(GL_PIXEL_PACK_BUFFER, self.pbos[pbo_i]);
                    self.gl
                        .get_buffer_sub_data(GL_PIXEL_PACK_BUFFER, 0, &mut raw);
                    trailing.push(GpuFrameOutput::from_raw_rgba(
                        f_idx, s.setup.w, s.setup.h, raw, flash,
                    ));
                }
                self.gl.bind_buffer(GL_PIXEL_PACK_BUFFER, 0);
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
            for (prog, _, _, _) in s.custom_progs.into_values() {
                self.gl.delete_program(prog);
            }
            self.gl.delete_texture(s.fluid_tex);
            self.gl.delete_texture(s.backdrop_tex);
            self.gl.delete_texture(s.env_tex);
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
        }
        Ok(trailing)
    }

    fn ensure_cloud_noise_3d(&mut self) -> GLuint {
        if let Some(t) = self.cloud_noise_3d {
            return t;
        }
        let data = generate_cloud_noise_3d();
        let tex = self.gl.gen_texture();
        self.gl.bind_texture(GL_TEXTURE_3D, tex);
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
        }
    }

    fn begin_shot(&mut self, setup: GpuShotSetup) -> R<()> {
        let _ = self.end_shot();
        self.ensure_targets(setup.w, setup.h, setup.ss, setup.film.shadow)?;
        if setup.stream_readback {
            self.ensure_pbo_size(setup.w * setup.h * 4);
        }

        // GL-thread eviction of resident assets idle past FORMFRAME_CACHE_TTL_S or changed on disk.
        // shortcut: runs only when a shot begins; an idle daemon keeps VRAM until the next shot.
        let now = std::time::Instant::now();
        let ttl = resident_cache::cache_ttl();
        for m in self.resident_meshes.evict(now, ttl) {
            Self::free_mesh(&self.gl, &m);
        }
        for t in self.resident_tex.evict(now, ttl) {
            self.gl.delete_texture(t);
        }

        let mut gltf_tex = BTreeMap::new();
        for (actor_idx, tex_id, w, h, rgba, key) in &setup.gltf_textures {
            let upload = |gl: &Gl| Self::upload_rgba_tex(gl, *w, *h, rgba, [10497, 10497]);
            let entry = match key {
                None => (upload(&self.gl), false),
                Some(k) => match self.resident_tex.get(k, now) {
                    Some(&t) => {
                        resident_cache::record_hit();
                        (t, true)
                    }
                    None => {
                        resident_cache::record_upload();
                        let t = upload(&self.gl);
                        for old in self.resident_tex.insert(k.clone(), t, now) {
                            self.gl.delete_texture(old);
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
            if let Some(um) = self.resident_meshes.get(key, now) {
                resident_cache::record_hit();
                // geometry is fingerprinted into the key; paint is per-shot metadata
                meshes.push(UploadedMesh { paint: sm.paint, ..um.clone() });
                continue;
            }
            resident_cache::record_upload();
            let um = UploadedMesh { resident: true, ..Self::upload_static_mesh(&self.gl, sm, 0) };
            for old in self.resident_meshes.insert(key.clone(), um.clone(), now) {
                Self::free_mesh(&self.gl, &old);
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
        for (actor_idx, sidx, spec) in &setup.custom_shaders {
            let (fs_src, user_line) = shaders::build_custom_mesh_fs(spec);
            match self.gl.compile_program(shaders::MESH_VS, &fs_src) {
                Ok(prog) => {
                    custom_progs.insert(
                        (*actor_idx, *sidx),
                        (prog, spec.blend, spec.depth_write, spec.uniforms.clone()),
                    );
                }
                Err(e) => {
                    for (prog, _, _, _) in custom_progs.into_values() {
                        self.gl.delete_program(prog);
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
                    return fail(&format!(
                        "custom_shader '{}' (user code starts at expanded line {}): {e}",
                        spec.source_path, user_line
                    ));
                }
            }
        }

        let use_vol_sky = setup.film.atmosphere.is_some()
            && !setup.film.transparent
            && setup.film.backdrop_rgba.is_none();
        let (vol_sky_fbo, vol_sky_tex) = if use_vol_sky {
            let t = Targets::new_tex_2d(
                &self.gl, GL_RGBA16F, 1024, 512, GL_RGBA, GL_FLOAT, GL_LINEAR,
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
        self.shot = Some(ActiveShot {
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
            vol_sky_baked: false,
            cloud_noise_tex,
            last_lights: None,
            env_max_lod: 0.0,
            pending: VecDeque::new(),
            pbo_idx: 0,
            ext_passes,
            vol_ext,
            vol_post,
        });
        Ok(())
    }

    fn set_view_uniforms(
        gl: &Gl,
        prog: GLuint,
        view: &crate::shot::View,
        w: usize,
        h: usize,
        focal: f64,
    ) {
        gl.u3f(prog, "u_view_eye", view.eye.a().map(|v| v as f32));
        gl.u3f(prog, "u_view_right", view.right.a().map(|v| v as f32));
        gl.u3f(prog, "u_view_up", view.up.a().map(|v| v as f32));
        gl.u3f(prog, "u_view_back", view.back.a().map(|v| v as f32));
        gl.u1f(prog, "u_view_focal", focal as f32);
        gl.u2f(prog, "u_view_size", [w as f32, h as f32]);
        gl.u1i(prog, "u_view_ortho", i32::from(view.ortho));
        gl.u1f(prog, "u_view_near", view.near.max(crate::shot::NEAR) as f32);
        gl.u2f(
            prog,
            "u_view_range",
            [view.range[0] as f32, view.range[1] as f32],
        );
    }

    fn render_frame(&mut self, input: GpuFrameInput) -> R<Option<GpuFrameOutput>> {
        let Some(mut shot) = self.shot.take() else {
            return fail("GPU worker has no active shot");
        };
        let res = self.render_frame_inner(&mut shot, input);
        self.shot = Some(shot);
        res
    }

    fn render_frame_inner(
        &mut self,
        shot: &mut ActiveShot,
        input: GpuFrameInput,
    ) -> R<Option<GpuFrameOutput>> {
        let gl = &self.gl;
        let progs = &mut self.progs;
        let targets = self.targets.as_ref().ok_or("missing GPU targets")?;
        let (w, h, sw, sh, ss) = (
            shot.setup.w,
            shot.setup.h,
            shot.setup.sw,
            shot.setup.sh,
            shot.setup.ss,
        );
        let film = &shot.setup.film;

        // 0. Per-frame material keys / trigger-driven emission
        for mf in &input.meshes {
            if let Some(p) = mf.paint_override {
                shot.meshes[mf.static_id].paint = Some(p);
            }
        }
        // Track which input mesh index occupies each static mesh's stream VBOs (supports shared instances)
        let mut uploaded_pos = vec![usize::MAX; shot.meshes.len()];
        let mut uploaded_blend = vec![usize::MAX; shot.meshes.len()];
        let upload_pos = |gl: &Gl, uploaded: &mut [usize], mf_idx: usize, mf: &GpuMeshFrame| {
            let sid = mf.static_id;
            if uploaded[sid] != mf_idx {
                let um = &shot.meshes[sid];
                gl.bind_buffer(GL_ARRAY_BUFFER, um.pos_vbo);
                gl.buffer_data_empty(GL_ARRAY_BUFFER, mf.pos_norms.len() * 24, GL_STREAM_DRAW);
                gl.buffer_sub_data_slice(GL_ARRAY_BUFFER, 0, &mf.pos_norms);
                gl.bind_buffer(GL_ARRAY_BUFFER, 0);
                uploaded[sid] = mf_idx;
            }
        };

        // 2. Upload Environment mip pyramid (64x32 RGB32F) only when lights change
        if shot.last_lights != Some(input.lights) {
            if let Some(ref levels) = input.env_levels
                && !levels.is_empty()
            {
                gl.bind_texture(GL_TEXTURE_2D, shot.env_tex);
                for (lvl, (lw, lh, px)) in levels.iter().enumerate() {
                    gl.tex_image_2d(
                        GL_TEXTURE_2D,
                        lvl as i32,
                        GL_RGB32F,
                        *lw,
                        *lh,
                        GL_RGB,
                        GL_FLOAT,
                        px.as_ptr().cast(),
                    );
                }
                shot.env_max_lod = (levels.len() - 1) as f32;
                gl.tex_param_i(
                    GL_TEXTURE_2D,
                    GL_TEXTURE_MAX_LEVEL,
                    (levels.len() - 1) as u32,
                );
                gl.tex_param_i(
                    GL_TEXTURE_2D,
                    GL_TEXTURE_MIN_FILTER,
                    GL_LINEAR_MIPMAP_LINEAR,
                );
                gl.tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_LINEAR);
                gl.tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_REPEAT);
                gl.tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);
            } else {
                shot.env_max_lod = 0.0;
            }
            shot.last_lights = Some(input.lights);
        }
        let env_max_lod = shot.env_max_lod;

        // 3. Directional Shadow Map
        let dir_shadow = if film.shadow > 0 {
            let sz = film.shadow;
            let key = input.view.key();
            let right = if key.1.abs() > 0.999999 {
                V(1., 0., 0.)
            } else {
                V::Y
            }
            .cross(key)
            .unit();
            let up = key.cross(right);
            let region = input.view.shadow_region();
            let mut rlo = [f64::INFINITY; 2];
            let mut rhi = [f64::NEG_INFINITY; 2];
            for (i, axis) in [right, up].iter().enumerate() {
                for p in &region {
                    let v = p.dot(*axis);
                    rlo[i] = rlo[i].min(v);
                    rhi[i] = rhi[i].max(v);
                }
            }
            let mut lo = [f64::INFINITY; 3];
            let mut hi = [f64::NEG_INFINITY; 3];
            for mf in &input.meshes {
                for pn in &mf.pos_norms {
                    let p = V(pn[0] as f64, pn[1] as f64, pn[2] as f64);
                    for (i, a) in [right, up, key].iter().enumerate() {
                        let x = p.dot(*a);
                        lo[i] = lo[i].min(x);
                        hi[i] = hi[i].max(x);
                    }
                }
            }
            for ig in shot.inst_groups.iter().filter(|ig| ig.cast_shadows) {
                for sp in &ig.shadow_spheres {
                    let p = V(f64::from(sp[0]), f64::from(sp[1]), f64::from(sp[2]));
                    let rad = f64::from(sp[3]);
                    let x = p.dot(right);
                    let y = p.dot(up);
                    if x + rad >= rlo[0]
                        && x - rad <= rhi[0]
                        && y + rad >= rlo[1]
                        && y - rad <= rhi[1]
                    {
                        let z = p.dot(key);
                        lo[0] = lo[0].min(x - rad);
                        hi[0] = hi[0].max(x + rad);
                        lo[1] = lo[1].min(y - rad);
                        hi[1] = hi[1].max(y + rad);
                        lo[2] = lo[2].min(z - rad);
                        hi[2] = hi[2].max(z + rad);
                    }
                }
            }
            for i in 0..2 {
                lo[i] = lo[i].max(rlo[i]);
                hi[i] = hi[i].min(rhi[i]);
            }
            let z_span = (hi[2] - lo[2]).max(0.0001);
            let scale = [0, 1].map(|i| (sz - 4) as f64 / (hi[i] - lo[i]).max(0.0001));
            let texel = 1.0 / scale[0].min(scale[1]);

            gl.bind_framebuffer(targets.dir_shadow_fbo);
            gl.viewport(0, 0, sz as i32, sz as i32);
            gl.enable(GL_DEPTH_TEST);
            gl.depth_func(GL_LESS);
            gl.depth_mask(true);
            gl.disable(GL_CULL_FACE);
            gl.disable(GL_BLEND);
            gl.color_mask(false, false, false, false);
            gl.clear_depth(1.0);
            gl.clear(GL_DEPTH_BUFFER_BIT);

            gl.use_program(progs.shadow);
            gl.u1i(progs.shadow, "u_mode", 0);
            gl.u3f(progs.shadow, "u_axis_r", right.a().map(|v| v as f32));
            gl.u3f(progs.shadow, "u_axis_u", up.a().map(|v| v as f32));
            gl.u3f(progs.shadow, "u_axis_k", key.a().map(|v| v as f32));
            gl.u3f(progs.shadow, "u_origin_lo", lo.map(|v| v as f32));
            gl.u2f(progs.shadow, "u_scale", [scale[0] as f32, scale[1] as f32]);
            gl.u2f(progs.shadow, "u_size_span", [sz as f32, z_span as f32]);
            gl.u1i(progs.shadow, "u_base_tex", 0);

            for (mf_idx, mf) in input.meshes.iter().enumerate() {
                if mf.blended_indices.is_some() {
                    continue;
                }
                upload_pos(gl, &mut uploaded_pos, mf_idx, mf);
                let um = &shot.meshes[mf.static_id];
                let cut = mf
                    .mat_mod
                    .alpha_cutoff
                    .unwrap_or_else(|| um.paint.as_ref().map_or(0.0, |p| p.cut as f32));
                gl.u1f(progs.shadow, "u_alpha_cut", cut);
                gl.u2f(progs.shadow, "u_uv_offset", mf.mat_mod.uv_offset);
                gl.u2f(progs.shadow, "u_uv_scale", mf.mat_mod.uv_scale);
                if cut > 0.0
                    && let Some(ref paint) = um.paint
                {
                    gl.u4f(
                        progs.shadow,
                        "u_base_factor",
                        paint.factor.map(|v| v as f32),
                    );
                    if let Some(m) = paint.maps[0]
                        && let Some(&(tid, _)) = shot.gltf_tex.get(&(um.actor_idx, m.image))
                    {
                        gl.u1i(progs.shadow, "u_has_base_tex", 1);
                        gl.u1i(progs.shadow, "u_base_uv_idx", m.uv as i32);
                        gl.active_texture(0);
                        gl.bind_texture(GL_TEXTURE_2D, tid);
                    } else {
                        gl.u1i(progs.shadow, "u_has_base_tex", 0);
                    }
                } else {
                    gl.u1i(progs.shadow, "u_has_base_tex", 0);
                }
                gl.bind_vao(um.vao);
                gl.bind_buffer(GL_ELEMENT_ARRAY_BUFFER, um.ebo);
                gl.draw_elements_u32(GL_TRIANGLES, um.index_count as i32);
            }
            if shot.inst_groups.iter().any(|ig| ig.cast_shadows) {
                let sh_inst = progs.shadow_instanced(gl)?;
                gl.use_program(sh_inst);
                gl.u1i(sh_inst, "u_mode", 0);
                gl.u3f(sh_inst, "u_axis_r", right.a().map(|v| v as f32));
                gl.u3f(sh_inst, "u_axis_u", up.a().map(|v| v as f32));
                gl.u3f(sh_inst, "u_axis_k", key.a().map(|v| v as f32));
                gl.u3f(sh_inst, "u_origin_lo", lo.map(|v| v as f32));
                gl.u2f(sh_inst, "u_scale", [scale[0] as f32, scale[1] as f32]);
                gl.u2f(sh_inst, "u_size_span", [sz as f32, z_span as f32]);
                gl.u1i(sh_inst, "u_base_tex", 0);
                gl.u2f(sh_inst, "u_uv_offset", [0.0, 0.0]);
                gl.u2f(sh_inst, "u_uv_scale", [1.0, 1.0]);
                for ig in &shot.inst_groups {
                    if !ig.cast_shadows || ig.instance_count == 0 {
                        continue;
                    }
                    gl.u4f(
                        sh_inst,
                        "u_wind_params",
                        [
                            ig.wind_sway,
                            input.time,
                            1.8,
                            (ig.crown_center_ext[3] * 2.0).max(0.5),
                        ],
                    );
                    gl.u4f(sh_inst, "u_crown_ext", ig.crown_center_ext);
                    for um in &ig.meshes {
                        let cut = um.paint.as_ref().map_or(0.0, |p| p.cut as f32);
                        gl.u1f(sh_inst, "u_alpha_cut", cut);
                        if cut > 0.0
                            && let Some(ref paint) = um.paint
                        {
                            gl.u4f(sh_inst, "u_base_factor", paint.factor.map(|v| v as f32));
                            if let Some(m) = paint.maps[0]
                                && let Some(&(tid, _)) = shot.gltf_tex.get(&(um.actor_idx, m.image))
                            {
                                gl.u1i(sh_inst, "u_has_base_tex", 1);
                                gl.u1i(sh_inst, "u_base_uv_idx", m.uv as i32);
                                gl.active_texture(0);
                                gl.bind_texture(GL_TEXTURE_2D, tid);
                            } else {
                                gl.u1i(sh_inst, "u_has_base_tex", 0);
                            }
                        } else {
                            gl.u1i(sh_inst, "u_has_base_tex", 0);
                        }
                        gl.bind_vao(um.vao);
                        gl.bind_buffer(GL_ELEMENT_ARRAY_BUFFER, um.ebo);
                        gl.draw_elements_instanced_u32(
                            GL_TRIANGLES,
                            um.index_count as i32,
                            ig.instance_count as i32,
                        );
                    }
                }
            }
            gl.color_mask(true, true, true, true);
            Some((
                right,
                up,
                key,
                lo,
                scale,
                sz as f32,
                z_span as f32,
                texel as f32,
            ))
        } else {
            None
        };

        // 4. Local Shadow Map Array (up to 32 layers)
        let mut ls_right_tan = Vec::with_capacity(32);
        let mut ls_up_focal = Vec::with_capacity(32);
        let mut ls_fwd_near = Vec::with_capacity(32);
        let mut ls_origin_range = Vec::with_capacity(32);
        let mut ll_shadow_start = vec![(-1i32, 0.0f32, 1.0f32); input.local_lights.len().min(32)];

        if film.pbr {
            const CUBE_DIRS: [V; 6] = [
                V(1., 0., 0.),
                V(-1., 0., 0.),
                V(0., 1., 0.),
                V(0., -1., 0.),
                V(0., 0., 1.),
                V(0., 0., -1.),
            ];
            gl.bind_framebuffer(targets.local_shadow_fbo);
            gl.enable(GL_DEPTH_TEST);
            gl.depth_func(GL_LESS);
            gl.depth_mask(true);
            gl.disable(GL_CULL_FACE);
            gl.disable(GL_BLEND);
            gl.color_mask(false, false, false, false);
            gl.clear_depth(1.0);
            gl.use_program(progs.shadow);
            gl.u1i(progs.shadow, "u_mode", 1);
            gl.u1i(progs.shadow, "u_base_tex", 0);

            for (li, light) in input.local_lights.iter().take(32).enumerate() {
                if !light.cast_shadows || light.intensity <= 0.0 {
                    continue;
                }
                let is_spot = light.cone.is_some_and(|[_, oc]| oc >= 0.35);
                let needed = if is_spot { 1 } else { 6 };
                if ls_right_tan.len() + needed > 32 {
                    continue;
                }
                let lsz = light.shadow_size.clamp(32, targets.local_shadow_size);
                let tan_h = if let Some([_, outer_cos]) = light.cone
                    && is_spot
                {
                    let oc = outer_cos as f64;
                    ((1.0 - oc * oc).max(0.0).sqrt() / oc).max(0.05) * 1.04
                } else {
                    1.03
                };
                let near = (light.range as f64 * 0.015).clamp(0.03, 0.12);
                let spot_dir = V::from(light.dir.map(f64::from));
                let dirs: &[V] = if is_spot {
                    std::slice::from_ref(&spot_dir)
                } else {
                    &CUBE_DIRS
                };
                let start_layer = ls_right_tan.len() as i32;
                ll_shadow_start[li] = (
                    start_layer,
                    if is_spot { 0.0 } else { 1.0 },
                    lsz as f32 / targets.local_shadow_size as f32,
                );

                for &d in dirs {
                    let layer = ls_right_tan.len() as i32;
                    let fwd = d.unit();
                    let ref_up = if fwd.1.abs() > 0.99 {
                        V(1., 0., 0.)
                    } else {
                        V::Y
                    };
                    let rax = ref_up.cross(fwd).unit();
                    let uax = fwd.cross(rax);

                    ls_right_tan.push([rax.0 as f32, rax.1 as f32, rax.2 as f32, tan_h as f32]);
                    ls_up_focal.push([uax.0 as f32, uax.1 as f32, uax.2 as f32, lsz as f32]);
                    ls_fwd_near.push([fwd.0 as f32, fwd.1 as f32, fwd.2 as f32, near as f32]);
                    ls_origin_range.push([light.pos[0], light.pos[1], light.pos[2], light.range]);

                    gl.fbo_tex_layer(GL_DEPTH_ATTACHMENT, targets.local_shadow_tex, layer);
                    gl.viewport(0, 0, lsz as i32, lsz as i32);
                    gl.clear(GL_DEPTH_BUFFER_BIT);

                    gl.u3f(progs.shadow, "u_axis_r", rax.a().map(|v| v as f32));
                    gl.u3f(progs.shadow, "u_axis_u", uax.a().map(|v| v as f32));
                    gl.u3f(progs.shadow, "u_axis_k", fwd.a().map(|v| v as f32));
                    gl.u3f(progs.shadow, "u_origin_lo", light.pos);
                    gl.u2f(progs.shadow, "u_size_span", [tan_h as f32, light.range]);
                    gl.u1f(progs.shadow, "u_near", near as f32);

                    for (mf_idx, mf) in input.meshes.iter().enumerate() {
                        if mf.blended_indices.is_some() {
                            continue;
                        }
                        let um = &shot.meshes[mf.static_id];
                        if um.paint.as_ref().is_some_and(|p| {
                            p.finish
                                .and_then(|f| f.emission)
                                .unwrap_or(p.emission)
                                .iter()
                                .any(|&e| e > 0.0)
                        }) {
                            continue;
                        }
                        upload_pos(gl, &mut uploaded_pos, mf_idx, mf);
                        let cut = mf
                            .mat_mod
                            .alpha_cutoff
                            .unwrap_or_else(|| um.paint.as_ref().map_or(0.0, |p| p.cut as f32));
                        gl.u1f(progs.shadow, "u_alpha_cut", cut);
                        gl.u2f(progs.shadow, "u_uv_offset", mf.mat_mod.uv_offset);
                        gl.u2f(progs.shadow, "u_uv_scale", mf.mat_mod.uv_scale);
                        if cut > 0.0
                            && let Some(ref paint) = um.paint
                        {
                            gl.u4f(
                                progs.shadow,
                                "u_base_factor",
                                paint.factor.map(|v| v as f32),
                            );
                            if let Some(m) = paint.maps[0]
                                && let Some(&(tid, _)) = shot.gltf_tex.get(&(um.actor_idx, m.image))
                            {
                                gl.u1i(progs.shadow, "u_has_base_tex", 1);
                                gl.u1i(progs.shadow, "u_base_uv_idx", m.uv as i32);
                                gl.active_texture(0);
                                gl.bind_texture(GL_TEXTURE_2D, tid);
                            } else {
                                gl.u1i(progs.shadow, "u_has_base_tex", 0);
                            }
                        } else {
                            gl.u1i(progs.shadow, "u_has_base_tex", 0);
                        }
                        gl.bind_vao(um.vao);
                        gl.bind_buffer(GL_ELEMENT_ARRAY_BUFFER, um.ebo);
                        gl.draw_elements_u32(GL_TRIANGLES, um.index_count as i32);
                    }
                }
            }
            gl.color_mask(true, true, true, true);
        }

        // Prepare shared lighting uniforms helper
        let num_local = input.local_lights.len().min(32);
        let mut ll_pos_range = Vec::with_capacity(num_local);
        let mut ll_color_int = Vec::with_capacity(num_local);
        let mut ll_dir_inner = Vec::with_capacity(num_local);
        let mut ll_axis_len = Vec::with_capacity(num_local);
        let mut ll_shadow_outer = Vec::with_capacity(num_local);
        let mut ll_scatter = Vec::with_capacity(num_local);
        for (i, l) in input.local_lights.iter().take(32).enumerate() {
            ll_pos_range.push([l.pos[0], l.pos[1], l.pos[2], l.range]);
            ll_color_int.push([l.color[0], l.color[1], l.color[2], l.intensity]);
            let [inner, outer] = l.cone.unwrap_or([0.0, -2.0]);
            ll_dir_inner.push([l.dir[0], l.dir[1], l.dir[2], inner]);
            ll_axis_len.push([l.axis[0], l.axis[1], l.axis[2], l.length]);
            let (sl, ip, sc) = ll_shadow_start[i];
            ll_shadow_outer.push([outer, sl as f32, ip, sc]);
            ll_scatter.push(l.scatter);
        }

        let bind_lighting = |prog: GLuint| {
            Self::set_view_uniforms(gl, prog, &input.view, sw, sh, input.view.focal);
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

            if let Some((r, u, k, lo, sc, sz, span, texel)) = dir_shadow {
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
            gl.u1i(prog, "u_has_env", i32::from(input.env_levels.is_some()));
            gl.u1f(prog, "u_env_max_lod", env_max_lod);
            gl.u1i(prog, "u_num_local", num_local as i32);
            if num_local > 0 {
                gl.u4fv(prog, "u_ll_pos_range", &ll_pos_range);
                gl.u4fv(prog, "u_ll_color_int", &ll_color_int);
                gl.u4fv(prog, "u_ll_dir_inner", &ll_dir_inner);
                gl.u4fv(prog, "u_ll_axis_len", &ll_axis_len);
                gl.u4fv(prog, "u_ll_shadow_outer", &ll_shadow_outer);
            }
            if !ls_right_tan.is_empty() {
                gl.u4fv(prog, "u_ls_right_tan", &ls_right_tan);
                gl.u4fv(prog, "u_ls_up_focal", &ls_up_focal);
                gl.u4fv(prog, "u_ls_fwd_near", &ls_fwd_near);
                gl.u4fv(prog, "u_ls_origin_range", &ls_origin_range);
            }
        };

        // 5. Scene FBO (sw x sh) — Bake physical volumetric sky buffer if enabled, then Backdrop + Analytical Floor
        let use_vol_sky = shot.vol_sky_tex != 0;
        let has_pre_opaque = shot
            .ext_passes
            .iter()
            .any(|p| p.stage() == crate::ext::RenderStage::PreOpaque);
        let sky_tonemapped = use_vol_sky || has_pre_opaque;
        if let Some(atmo) = film.atmosphere
            && use_vol_sky
        {
            let animated_clouds = atmo.clouds.is_some_and(|c| c.speed > 0.0);
            if !shot.vol_sky_baked || animated_clouds {
                let bake_prog = progs.vol_sky_bake(gl)?;
                gl.bind_framebuffer(shot.vol_sky_fbo);
                gl.draw_buffers(&[GL_COLOR_ATTACHMENT0]);
                gl.viewport(0, 0, 1024, 512);
                gl.disable(GL_DEPTH_TEST);
                gl.disable(GL_CULL_FACE);
                gl.disable(GL_BLEND);
                gl.use_program(bake_prog);
                gl.active_texture(0);
                gl.bind_texture(GL_TEXTURE_3D, shot.cloud_noise_tex);
                gl.u1i(bake_prog, "u_cloud_noise_3d", 0);
                gl.u3f(bake_prog, "u_sun_dir", atmo.sun_dir);
                gl.u3f(bake_prog, "u_sun_color", atmo.sun_color);
                if let Some(cl) = atmo.clouds {
                    gl.u1i(bake_prog, "u_has_clouds", 1);
                    gl.u4f(
                        bake_prog,
                        "u_cloud_p0",
                        [cl.coverage, cl.erosion, cl.alto, cl.cirrus],
                    );
                    gl.u4f(
                        bake_prog,
                        "u_cloud_p1",
                        [cl.storm, cl.shadow_strength, cl.seed, input.time * cl.speed],
                    );
                } else {
                    gl.u1i(bake_prog, "u_has_clouds", 0);
                    gl.u4f(bake_prog, "u_cloud_p0", [0.0; 4]);
                    gl.u4f(bake_prog, "u_cloud_p1", [0.0; 4]);
                }
                gl.bind_vao(self.empty_vao);
                gl.draw_arrays(GL_TRIANGLES, 0, 3);
                shot.vol_sky_baked = true;
            }
        }

        gl.bind_framebuffer(targets.scene_fbo);
        gl.draw_buffers(&[
            GL_COLOR_ATTACHMENT0,
            GL_COLOR_ATTACHMENT1,
            GL_COLOR_ATTACHMENT2,
            GL_COLOR_ATTACHMENT3,
            GL_COLOR_ATTACHMENT4,
            GL_COLOR_ATTACHMENT5,
        ]);
        gl.viewport(0, 0, sw as i32, sh as i32);
        gl.clear_depth(1.0);
        gl.clear(GL_DEPTH_BUFFER_BIT);
        gl.disable(GL_DEPTH_TEST);
        gl.disable(GL_CULL_FACE);
        gl.disable(GL_BLEND);

        gl.use_program(progs.backdrop_floor);
        bind_lighting(progs.backdrop_floor);
        gl.u1i(progs.backdrop_floor, "u_backdrop_tex", 0);
        gl.u1i(progs.backdrop_floor, "u_dir_shadow_tex", 1);
        gl.u1i(progs.backdrop_floor, "u_env_tex", 2);
        gl.u1i(progs.backdrop_floor, "u_local_shadow_tex", 3);
        gl.u1i(progs.backdrop_floor, "u_vol_sky_tex", 4);
        gl.active_texture(0);
        gl.bind_texture(GL_TEXTURE_2D, shot.backdrop_tex);
        gl.active_texture(1);
        gl.bind_texture(GL_TEXTURE_2D, targets.dir_shadow_tex);
        gl.active_texture(2);
        gl.bind_texture(GL_TEXTURE_2D, shot.env_tex);
        gl.active_texture(3);
        gl.bind_texture(GL_TEXTURE_2D_ARRAY, targets.local_shadow_tex);
        gl.active_texture(4);
        gl.bind_texture(GL_TEXTURE_2D, shot.vol_sky_tex);

        gl.u1i(
            progs.backdrop_floor,
            "u_has_backdrop",
            i32::from(shot.setup.film.backdrop_rgba.is_some()),
        );
        gl.u1i(
            progs.backdrop_floor,
            "u_has_vol_sky",
            i32::from(use_vol_sky),
        );
        gl.u1i(
            progs.backdrop_floor,
            "u_transparent",
            i32::from(film.transparent),
        );
        gl.u1i(progs.backdrop_floor, "u_has_floor", i32::from(film.floor));
        gl.u1f(
            progs.backdrop_floor,
            "u_floor_y",
            film.floor_y.unwrap_or(shot.setup.default_floor_y),
        );
        let fl_lin = film.floor_color.unwrap_or([0.11, 0.12, 0.13]);
        let fl_srgb = film
            .floor_color
            .map_or([106.0 / 255.0, 109.0 / 255.0, 114.0 / 255.0], |c| {
                c.map(|v| crate::material::encode(v as f64) as f32)
            });
        gl.u3f(progs.backdrop_floor, "u_floor_color", fl_lin);
        gl.u3f(progs.backdrop_floor, "u_floor_legacy_srgb", fl_srgb);
        gl.u3f(progs.backdrop_floor, "u_scene_center", shot.setup.center);
        gl.u1f(progs.backdrop_floor, "u_scene_radius", shot.setup.radius);

        gl.bind_vao(self.empty_vao);
        gl.draw_arrays(GL_TRIANGLES, 0, 3);

        // 5b. Registered extension PreOpaque passes (e.g. Pro cosmos volumetric/planet pass)
        let ext_view = crate::ext::RenderViewUniforms {
            time: input.time,
            frame: input.frame,
            width: sw,
            height: sh,
            focal: input.view.focal as f32,
            near: input.view.near.max(crate::shot::NEAR) as f32,
            far: input.view.range[1] as f32,
            eye: input.view.eye.a(),
            view_right: input.view.right.a().map(|v| v as f32),
            view_up: input.view.up.a().map(|v| v as f32),
            view_back: input.view.back.a().map(|v| v as f32),
            key_dir: input.lights.dir[0],
            key_color: input.lights.color[0],
            key_intensity: input.lights.intensity[0],
            exposure: input.lights.exposure,
        };
        for (idx, pass) in shot.ext_passes.iter().enumerate() {
            if pass.stage() == crate::ext::RenderStage::PreOpaque {
                let payload = input
                    .ext_frames
                    .get(idx)
                    .map(|b| (&**b) as &dyn std::any::Any);
                pass.draw(gl, &ext_view, payload, self.empty_vao);
            }
        }

        // 6. Main Opaque Geometry Pass
        gl.enable(GL_DEPTH_TEST);
        gl.depth_func(GL_LESS);
        gl.depth_mask(true);
        gl.use_program(progs.mesh);
        bind_lighting(progs.mesh);
        gl.vertex_attrib_4f(4, [1.0, 1.0, 1.0, 1.0]);
        gl.u1iv(progs.mesh, "u_tex", &[0, 1, 2, 3, 4]);
        gl.u1i(progs.mesh, "u_dir_shadow_tex", 5);
        gl.u1i(progs.mesh, "u_env_tex", 6);
        gl.u1i(progs.mesh, "u_local_shadow_tex", 7);
        gl.u1i(progs.mesh, "u_erosion_tex", 8);
        gl.u1i(progs.mesh, "u_back_tex", 9);
        gl.active_texture(5);
        gl.bind_texture(GL_TEXTURE_2D, targets.dir_shadow_tex);
        gl.active_texture(6);
        gl.bind_texture(GL_TEXTURE_2D, shot.env_tex);
        gl.active_texture(7);
        gl.bind_texture(GL_TEXTURE_2D_ARRAY, targets.local_shadow_tex);
        gl.u1i(progs.mesh, "u_flat_shading", i32::from(film.shading_flat));

        let bind_npr = |prog: GLuint, finish_opt: Option<&crate::material::GpuFinishDesc>| {
            let mut npr = if film.npr.active() {
                film.npr
            } else {
                crate::material::NprStyle::default()
            };
            if let Some(fin) = finish_opt {
                fin.npr.apply_to(&mut npr);
            }
            let (rmode, rb, rp1, rtint) = match npr.ramp {
                RampMode::None => (0, 3.0f32, 0.08f32, [0.45f32, 0.48, 0.62]),
                RampMode::Cel {
                    bands,
                    softness,
                    shadow_tint,
                } => (
                    1,
                    bands as f32,
                    softness as f32,
                    shadow_tint.map(|v| v as f32),
                ),
                RampMode::InkWash {
                    bands,
                    bleed,
                    paper_warmth,
                } => (
                    2,
                    bands as f32,
                    bleed as f32,
                    [paper_warmth as f32, 0.0, 0.0],
                ),
            };
            gl.u1i(prog, "u_npr_ramp", rmode);
            gl.u1f(prog, "u_npr_bands", rb);
            gl.u1f(prog, "u_npr_param1", rp1);
            gl.u3f(prog, "u_npr_tint", rtint);
            gl.u4f(
                prog,
                "u_npr_rim",
                [
                    npr.rim_strength as f32,
                    npr.rim_power as f32,
                    npr.rim_backlit as f32,
                    0.0,
                ],
            );
            gl.u3f(prog, "u_npr_rim_col", npr.rim_color.map(|v| v as f32));
            gl.u1f(prog, "u_npr_sss_wrap", npr.sss_wrap as f32);
            gl.u3f(prog, "u_npr_sss_col", npr.sss_color.map(|v| v as f32));
        };

        let bind_mesh_material = |prog: GLuint,
                                  um: &UploadedMesh,
                                  mat_mod: &GpuFrameMatMod,
                                  is_blend: bool,
                                  mask_rgb: [f32; 3],
                                  mid_u16: f32,
                                  hero_mask: f32| {
            let mc = mat_mod.color.unwrap_or([0.0; 3]);
            let me = mat_mod.emissive.unwrap_or([0.0; 3]);
            gl.u3f(prog, "u_mask_rgb", mask_rgb);
            gl.u1f(prog, "u_mask_id", mid_u16);
            gl.u1f(prog, "u_hero_mask", hero_mask);
            gl.u1i(prog, "u_is_blend", i32::from(is_blend));
            gl.u1f(prog, "u_mat_opacity", mat_mod.opacity);
            gl.u2f(prog, "u_uv_offset", mat_mod.uv_offset);
            gl.u2f(prog, "u_uv_scale", mat_mod.uv_scale);
            gl.u4f(
                prog,
                "u_mat_color",
                [
                    mc[0],
                    mc[1],
                    mc[2],
                    if mat_mod.color.is_some() { 1.0 } else { 0.0 },
                ],
            );
            gl.u4f(
                prog,
                "u_mat_emit",
                [
                    me[0],
                    me[1],
                    me[2],
                    if mat_mod.emissive.is_some() { 1.0 } else { 0.0 },
                ],
            );

            let mut has_tex = [0i32; 5];
            let mut tex_uv = [0i32; 5];
            if let Some(ref paint) = um.paint {
                let mut em = paint.emission;
                if let Some(fin) = paint.finish
                    && let Some(fe) = fin.emission
                {
                    em = fe;
                }
                let emits = (film.ao || film.contact)
                    && (em.iter().any(|&c| c > 0.0)
                        || paint.maps[4].is_some()
                        || mat_mod.emissive.is_some_and(|e| e.iter().any(|&c| c > 0.0)));
                gl.u1i(prog, "u_is_emitter", i32::from(emits));
                gl.u1f(
                    prog,
                    "u_alpha_cut",
                    mat_mod.alpha_cutoff.unwrap_or(paint.cut as f32),
                );
                gl.u1f(prog, "u_depth_bias_m", paint.depth_bias_m as f32);
                gl.u1i(
                    prog,
                    "u_unlit",
                    i32::from(mat_mod.unlit.unwrap_or(paint.unlit)),
                );
                if let Some(er_id) = paint.erosion_image
                    && let Some(&(tid, _)) = shot.gltf_tex.get(&(um.actor_idx, er_id))
                {
                    gl.active_texture(8);
                    gl.bind_texture(GL_TEXTURE_2D, tid);
                    gl.tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_REPEAT);
                    gl.tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_REPEAT);
                    gl.u1i(prog, "u_has_erosion", 1);
                    gl.u4f(
                        prog,
                        "u_erosion_params",
                        [
                            mat_mod.erosion.unwrap_or(paint.erosion as f32),
                            paint.erosion_softness.max(1e-4) as f32,
                            paint.edge_width as f32,
                            if paint.edge_color.is_some() { 1.0 } else { 0.0 },
                        ],
                    );
                    gl.u3f(
                        prog,
                        "u_edge_color",
                        paint.edge_color.unwrap_or([0.0; 3]).map(|v| v as f32),
                    );
                } else {
                    gl.u1i(prog, "u_has_erosion", 0);
                    gl.u4f(prog, "u_erosion_params", [0.0; 4]);
                    gl.u3f(prog, "u_edge_color", [0.0; 3]);
                }
                if let Some(bk_id) = paint.back_image
                    && let Some(&(tid, _)) = shot.gltf_tex.get(&(um.actor_idx, bk_id))
                {
                    gl.active_texture(9);
                    gl.bind_texture(GL_TEXTURE_2D, tid);
                    gl.tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE);
                    gl.tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);
                    gl.u1i(prog, "u_has_back_tex", 1);
                } else {
                    gl.u1i(prog, "u_has_back_tex", 0);
                }
                if let Some(b) = paint.alpha_bands {
                    gl.u4f(
                        prog,
                        "u_alpha_bands",
                        [b[0] as f32, b[1] as f32, b[2] as f32, 1.0],
                    );
                } else {
                    gl.u4f(prog, "u_alpha_bands", [0.0; 4]);
                }
                gl.u4f(prog, "u_base_factor", paint.factor.map(|v| v as f32));
                gl.u4f(prog, "u_legacy_factor", paint.legacy.map(|v| v as f32));
                gl.u1f(prog, "u_metallic", paint.metallic as f32);
                gl.u1f(prog, "u_rough", paint.rough as f32);
                gl.u3f(prog, "u_emission", paint.emission.map(|v| v as f32));
                gl.u1f(prog, "u_norm_scale", paint.scale as f32);
                gl.u1f(prog, "u_ao_tex_strength", paint.strength as f32);

                for (slot, m_opt) in paint.maps.iter().enumerate() {
                    if let Some(m) = m_opt
                        && let Some(&(tid, _)) = shot.gltf_tex.get(&(um.actor_idx, m.image))
                    {
                        has_tex[slot] = 1;
                        tex_uv[slot] = m.uv as i32;
                        gl.active_texture(slot as u32);
                        gl.bind_texture(GL_TEXTURE_2D, tid);
                        let wrap_mode = |w: usize| match w {
                            33071 => GL_CLAMP_TO_EDGE,
                            33648 => GL_MIRRORED_REPEAT,
                            _ => GL_REPEAT,
                        };
                        gl.tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, wrap_mode(m.wrap[0]));
                        gl.tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, wrap_mode(m.wrap[1]));
                    }
                }
                gl.u1iv(prog, "u_has_tex", &has_tex);
                gl.u1iv(prog, "u_tex_uv", &tex_uv);

                if let Some(fin) = paint.finish {
                    gl.u1i(prog, "u_proc_shader", fin.shader_id as i32);
                    let c = fin.color.unwrap_or([0.0; 3]);
                    gl.u4f(
                        prog,
                        "u_proc_color",
                        [
                            c[0] as f32,
                            c[1] as f32,
                            c[2] as f32,
                            if fin.color.is_some() { 1.0 } else { 0.0 },
                        ],
                    );
                    let sc = fin.secondary_color.unwrap_or([0.0; 3]);
                    gl.u4f(
                        prog,
                        "u_proc_sec_color",
                        [
                            sc[0] as f32,
                            sc[1] as f32,
                            sc[2] as f32,
                            if fin.secondary_color.is_some() {
                                1.0
                            } else {
                                0.0
                            },
                        ],
                    );
                    let fe = fin.emission.unwrap_or([0.0; 3]);
                    gl.u4f(
                        prog,
                        "u_proc_emit",
                        [
                            fe[0] as f32,
                            fe[1] as f32,
                            fe[2] as f32,
                            if fin.emission.is_some() { 1.0 } else { 0.0 },
                        ],
                    );
                    gl.u4f(
                        prog,
                        "u_proc_params0",
                        [
                            fin.rough.unwrap_or(0.0) as f32,
                            fin.metal.unwrap_or(0.0) as f32,
                            fin.strength.unwrap_or(0.0) as f32,
                            fin.scale.unwrap_or(1.0) as f32,
                        ],
                    );
                    let default_wear = if fin.shader_id == 11 { 0.15 } else { 0.45 };
                    gl.u4f(
                        prog,
                        "u_proc_params1",
                        [
                            fin.sheen.unwrap_or(0.0) as f32,
                            fin.wear.unwrap_or(default_wear) as f32,
                            fin.wetness.unwrap_or(0.55) as f32,
                            fin.dado_height.unwrap_or(1.12) as f32,
                        ],
                    );
                    gl.u4i(
                        prog,
                        "u_proc_flags",
                        [
                            i32::from(fin.rough.is_some()),
                            i32::from(fin.metal.is_some()),
                            i32::from(fin.strength.is_some()),
                            i32::from(fin.sheen.is_some()),
                        ],
                    );
                    gl.u1f(prog, "u_glint_cap", fin.glint_cap.unwrap_or(0.0) as f32);
                    bind_npr(prog, Some(&fin));
                } else {
                    gl.u1i(prog, "u_proc_shader", -1);
                    gl.u1f(prog, "u_glint_cap", 0.0);
                    bind_npr(prog, None);
                }
            } else {
                gl.u1f(prog, "u_glint_cap", 0.0);
                gl.u1i(
                    prog,
                    "u_is_emitter",
                    i32::from(
                        (film.ao || film.contact)
                            && mat_mod.emissive.is_some_and(|e| e.iter().any(|&c| c > 0.0)),
                    ),
                );
                gl.u1f(prog, "u_alpha_cut", mat_mod.alpha_cutoff.unwrap_or(0.0));
                gl.u1f(prog, "u_depth_bias_m", 0.0);
                gl.u1i(prog, "u_unlit", i32::from(mat_mod.unlit.unwrap_or(false)));
                gl.u1i(prog, "u_has_erosion", 0);
                gl.u4f(prog, "u_erosion_params", [0.0; 4]);
                gl.u3f(prog, "u_edge_color", [0.0; 3]);
                gl.u1i(prog, "u_has_back_tex", 0);
                gl.u4f(prog, "u_alpha_bands", [0.0; 4]);
                gl.u4f(prog, "u_base_factor", [0.74, 0.65, 0.49, 1.0]);
                gl.u4f(
                    prog,
                    "u_legacy_factor",
                    [223.0 / 255.0, 211.0 / 255.0, 185.0 / 255.0, 1.0],
                );
                gl.u1f(prog, "u_metallic", 0.0);
                gl.u1f(prog, "u_rough", 0.75);
                gl.u3f(prog, "u_emission", [0.0, 0.0, 0.0]);
                gl.u1f(prog, "u_norm_scale", 1.0);
                gl.u1f(prog, "u_ao_tex_strength", 1.0);
                gl.u1iv(prog, "u_has_tex", &has_tex);
                gl.u1iv(prog, "u_tex_uv", &tex_uv);
                gl.u1i(prog, "u_proc_shader", -1);
                bind_npr(prog, None);
            }
        };

        let mesh_prog = progs.mesh;
        let mut draw_mesh = |mf_idx: usize, mf: &GpuMeshFrame, is_blend: bool| {
            upload_pos(gl, &mut uploaded_pos, mf_idx, mf);
            let um = &shot.meshes[mf.static_id];
            if um.double_sided {
                gl.disable(GL_CULL_FACE);
            } else {
                gl.enable(GL_CULL_FACE);
                gl.cull_face(GL_BACK);
                gl.front_face(if mf.winding >= 0.0 { GL_CCW } else { GL_CW });
            }
            let mask_id_raw = (1 + mf.node_offset + um.node).wrapping_mul(0x9e3779);
            let mask_rgb = [
                ((mask_id_raw) & 0xFF) as f32 / 255.0,
                ((mask_id_raw >> 8) & 0xFF) as f32 / 255.0,
                ((mask_id_raw >> 16) & 0xFF) as f32 / 255.0,
            ];
            let mid_u16 = (((mf.node_offset + um.node) % 65534) + 1) as f32;
            let mc = mf.mat_mod.color.unwrap_or([0.0; 3]);
            let me = mf.mat_mod.emissive.unwrap_or([0.0; 3]);

            if let Some(ref paint) = um.paint
                && let Some(sidx) = paint.custom_shader_idx
                && let Some(&(cprog, cblend, cdepth_write, ref defaults)) =
                    shot.custom_progs.get(&(um.actor_idx, sidx))
            {
                let mut em = paint.emission;
                if let Some(fin) = paint.finish
                    && let Some(fe) = fin.emission
                {
                    em = fe;
                }
                let emits = (film.ao || film.contact)
                    && (em.iter().any(|&c| c > 0.0)
                        || paint.maps[4].is_some()
                        || mf
                            .mat_mod
                            .emissive
                            .is_some_and(|e| e.iter().any(|&c| c > 0.0)));
                gl.use_program(cprog);
                Self::set_view_uniforms(gl, cprog, &input.view, sw, sh, input.view.focal);
                gl.u1f(cprog, "u_time", input.time);
                gl.u1i(cprog, "u_frame", input.frame as i32);
                gl.u1f(cprog, "u_depth_bias_m", paint.depth_bias_m as f32);
                gl.u1f(cprog, "u_mat_opacity", mf.mat_mod.opacity);
                gl.u2f(cprog, "u_uv_offset", mf.mat_mod.uv_offset);
                gl.u2f(cprog, "u_uv_scale", mf.mat_mod.uv_scale);
                gl.u4f(
                    cprog,
                    "u_mat_color",
                    [
                        mc[0],
                        mc[1],
                        mc[2],
                        if mf.mat_mod.color.is_some() { 1.0 } else { 0.0 },
                    ],
                );
                gl.u4f(
                    cprog,
                    "u_mat_emit",
                    [
                        me[0],
                        me[1],
                        me[2],
                        if mf.mat_mod.emissive.is_some() {
                            1.0
                        } else {
                            0.0
                        },
                    ],
                );
                gl.u1i(cprog, "u_pbr", i32::from(film.pbr));
                gl.u1i(cprog, "u_is_blend", i32::from(is_blend));
                gl.u3f(cprog, "u_mask_rgb", mask_rgb);
                gl.u1f(cprog, "u_mask_id", mid_u16);
                gl.u1f(
                    cprog,
                    "u_hero_mask",
                    if mf.node_offset == 0 { 1.0 } else { 0.0 },
                );
                gl.u1i(cprog, "u_is_emitter", i32::from(emits));

                gl.u1i(cprog, "u_base_tex", 0);
                if let Some(m) = paint.maps[0]
                    && let Some(&(tid, _)) = shot.gltf_tex.get(&(um.actor_idx, m.image))
                {
                    gl.u1i(cprog, "u_has_base_tex", 1);
                    gl.active_texture(0);
                    gl.bind_texture(GL_TEXTURE_2D, tid);
                } else {
                    gl.u1i(cprog, "u_has_base_tex", 0);
                }
                let mut has_custom = [0i32; 4];
                gl.u1i(cprog, "u_tex0", 1);
                gl.u1i(cprog, "u_tex1", 2);
                gl.u1i(cprog, "u_tex2", 3);
                gl.u1i(cprog, "u_tex3", 4);
                for (slot, img_opt) in paint.custom_tex_images.iter().enumerate() {
                    if let Some(img_id) = img_opt
                        && let Some(&(tid, _)) = shot.gltf_tex.get(&(um.actor_idx, *img_id))
                    {
                        has_custom[slot] = 1;
                        gl.active_texture((slot + 1) as u32);
                        gl.bind_texture(GL_TEXTURE_2D, tid);
                        gl.tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_REPEAT);
                        gl.tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_REPEAT);
                    }
                }
                gl.u1iv(cprog, "u_has_custom_tex", &has_custom);
                gl.u1i(cprog, "u_scene_rt1", 5);
                if is_blend {
                    gl.active_texture(5);
                    gl.bind_texture(GL_TEXTURE_2D, targets.scene_rts[1]);
                }

                for (uname, uval) in defaults {
                    gl.set_custom_uniform(cprog, uname, uval.as_slice());
                }
                for (uname, uval) in &mf.mat_mod.custom_uniforms {
                    gl.set_custom_uniform(cprog, uname, uval.as_slice());
                }

                gl.depth_mask(cdepth_write);
                if is_blend && cblend == CustomBlend::Add {
                    gl.blend_func_separate(GL_SRC_ALPHA, GL_ONE, GL_ZERO, GL_ONE);
                }

                gl.bind_vao(um.vao);
                if is_blend {
                    if let Some(ref bidx) = mf.blended_indices {
                        gl.bind_buffer(GL_ELEMENT_ARRAY_BUFFER, um.blend_ebo);
                        if uploaded_blend[mf.static_id] != mf_idx {
                            gl.buffer_data_empty(
                                GL_ELEMENT_ARRAY_BUFFER,
                                bidx.len() * 4,
                                GL_STREAM_DRAW,
                            );
                            gl.buffer_sub_data_slice(GL_ELEMENT_ARRAY_BUFFER, 0, bidx);
                            uploaded_blend[mf.static_id] = mf_idx;
                        }
                        gl.draw_elements_u32(GL_TRIANGLES, bidx.len() as i32);
                    }
                } else {
                    gl.bind_buffer(GL_ELEMENT_ARRAY_BUFFER, um.ebo);
                    gl.draw_elements_u32(GL_TRIANGLES, um.index_count as i32);
                }

                if is_blend && cblend == CustomBlend::Add {
                    gl.blend_func_separate(
                        GL_SRC_ALPHA,
                        GL_ONE_MINUS_SRC_ALPHA,
                        GL_ONE,
                        GL_ONE_MINUS_SRC_ALPHA,
                    );
                }
                gl.depth_mask(!is_blend);
                gl.use_program(mesh_prog);
                gl.active_texture(5);
                gl.bind_texture(GL_TEXTURE_2D, targets.dir_shadow_tex);
                return;
            }

            bind_mesh_material(
                mesh_prog,
                um,
                &mf.mat_mod,
                is_blend,
                mask_rgb,
                mid_u16,
                if mf.node_offset == 0 { 1.0 } else { 0.0 },
            );

            gl.bind_vao(um.vao);
            if is_blend {
                if let Some(ref bidx) = mf.blended_indices {
                    gl.bind_buffer(GL_ELEMENT_ARRAY_BUFFER, um.blend_ebo);
                    if uploaded_blend[mf.static_id] != mf_idx {
                        gl.buffer_data_empty(
                            GL_ELEMENT_ARRAY_BUFFER,
                            bidx.len() * 4,
                            GL_STREAM_DRAW,
                        );
                        gl.buffer_sub_data_slice(GL_ELEMENT_ARRAY_BUFFER, 0, bidx);
                        uploaded_blend[mf.static_id] = mf_idx;
                    }
                    gl.draw_elements_u32(GL_TRIANGLES, bidx.len() as i32);
                }
            } else {
                gl.bind_buffer(GL_ELEMENT_ARRAY_BUFFER, um.ebo);
                gl.draw_elements_u32(GL_TRIANGLES, um.index_count as i32);
            }
        };

        for (mf_idx, mf) in input.meshes.iter().enumerate() {
            if mf.blended_indices.is_some() {
                continue;
            }
            draw_mesh(mf_idx, mf, false);
        }

        let has_dynamic_shells = input.meshes.iter().any(|mf| {
            mf.blended_indices.is_none()
                && mf.shell_state.is_some()
                && shot
                    .meshes
                    .get(mf.static_id)
                    .is_some_and(|um| um.shell_vbo != 0 && um.shell_meta.is_some())
        });
        if has_dynamic_shells {
            let shell_prog = progs.shell_scene(gl)?;
            gl.use_program(shell_prog);
            bind_lighting(shell_prog);
            gl.disable(GL_CULL_FACE);
            gl.enable(GL_DEPTH_TEST);
            gl.depth_func(GL_LESS);
            gl.depth_mask(true);
            gl.disable(GL_BLEND);

            for mf in &input.meshes {
                if mf.blended_indices.is_some() {
                    continue;
                }
                let Some(st) = mf.shell_state else {
                    continue;
                };
                let um = &shot.meshes[mf.static_id];
                let Some(meta) = um.shell_meta else {
                    continue;
                };
                if um.shell_vbo == 0 || um.index_count == 0 {
                    continue;
                }
                let active_paint = mf.paint_override.as_ref().or(um.paint.as_ref());
                let mat_rgb = if let Some(c) = mf.mat_mod.color {
                    c
                } else if let Some(p) = active_paint {
                    [p.factor[0] as f32, p.factor[1] as f32, p.factor[2] as f32]
                } else {
                    [0.74, 0.65, 0.49]
                };
                let mask_id_raw = (1 + mf.node_offset + um.node).wrapping_mul(0x9e3779);
                let mask_rgb = [
                    ((mask_id_raw) & 0xFF) as f32 / 255.0,
                    ((mask_id_raw >> 8) & 0xFF) as f32 / 255.0,
                    ((mask_id_raw >> 16) & 0xFF) as f32 / 255.0,
                ];
                let mid_u16 = (((mf.node_offset + um.node) % 65534) + 1) as f32;

                gl.u1i(shell_prog, "u_layers", st.layers as i32);
                gl.u1f(shell_prog, "u_length", meta.length);
                gl.u1f(shell_prog, "u_density", meta.density);
                gl.u1f(shell_prog, "u_clump", meta.clump);
                gl.u1f(shell_prog, "u_taper", meta.taper);
                gl.u1f(shell_prog, "u_curl", meta.curl);
                gl.u3f(shell_prog, "u_flow", meta.flow);
                gl.u3f(shell_prog, "u_gravity", meta.gravity);
                gl.u1f(shell_prog, "u_ao", meta.ao);
                gl.u3f(shell_prog, "u_base_color", meta.base_color);
                gl.u3f(shell_prog, "u_tip_color", meta.tip_color);
                gl.u3f(shell_prog, "u_mat_base_rgb", mat_rgb);
                gl.u1f(shell_prog, "u_material_tint", st.material_tint);
                gl.u1f(shell_prog, "u_coord_scale", meta.coord_scale);
                gl.u1f(shell_prog, "u_seed", (meta.seed % 10_000) as f32);
                gl.u1i(shell_prog, "u_has_uv", i32::from(meta.has_uv));

                gl.u3f(shell_prog, "u_pivot", st.pivot);
                gl.u3f(shell_prog, "u_rot_x", st.rot_cols[0]);
                gl.u3f(shell_prog, "u_rot_y", st.rot_cols[1]);
                gl.u3f(shell_prog, "u_rot_z", st.rot_cols[2]);
                gl.u3f(shell_prog, "u_inertia_lin", st.inertia_lin);
                gl.u3f(shell_prog, "u_inertia_ang", st.inertia_ang);
                gl.u3f(shell_prog, "u_wind", st.wind);
                gl.u1f(shell_prog, "u_wind_gust", st.wind_gust);
                gl.u1f(shell_prog, "u_wind_freq", st.wind_freq);
                gl.u1f(shell_prog, "u_time", st.time);
                gl.u3f(shell_prog, "u_mask_rgb", mask_rgb);
                gl.u1f(shell_prog, "u_mask_id", mid_u16);
                gl.u1f(
                    shell_prog,
                    "u_hero_mask",
                    if mf.node_offset == 0 { 1.0 } else { 0.0 },
                );

                gl.bind_vao(um.vao);
                gl.bind_buffer(GL_ELEMENT_ARRAY_BUFFER, um.ebo);
                gl.draw_elements_instanced_u32(
                    GL_TRIANGLES,
                    um.index_count as i32,
                    st.layers as i32,
                );
            }
            gl.use_program(mesh_prog);
        }

        if !shot.setup.terrain_mesh_ids.is_empty() {
            let default_mod = GpuFrameMatMod {
                opacity: 1.0,
                uv_offset: [0.0, 0.0],
                uv_scale: [1.0, 1.0],
                alpha_cutoff: None,
                color: None,
                emissive: None,
                erosion: None,
                unlit: None,
                custom_uniforms: Vec::new(),
            };
            gl.enable(GL_CULL_FACE);
            gl.cull_face(GL_BACK);
            gl.front_face(GL_CCW);
            for &sid in &shot.setup.terrain_mesh_ids {
                let um = &shot.meshes[sid];
                bind_mesh_material(mesh_prog, um, &default_mod, false, [0.0; 3], 0.0, 0.0);
                gl.bind_vao(um.vao);
                gl.bind_buffer(GL_ELEMENT_ARRAY_BUFFER, um.ebo);
                gl.draw_elements_u32(GL_TRIANGLES, um.index_count as i32);
            }
        }

        let has_inst = !shot.inst_groups.is_empty();
        let inst_prog = if has_inst {
            Some(progs.mesh_instanced(gl)?)
        } else {
            None
        };
        if let Some(inst_prog) = inst_prog {
            let default_mod = GpuFrameMatMod {
                opacity: 1.0,
                uv_offset: [0.0, 0.0],
                uv_scale: [1.0, 1.0],
                alpha_cutoff: None,
                color: None,
                emissive: None,
                erosion: None,
                unlit: None,
                custom_uniforms: Vec::new(),
            };
            gl.use_program(inst_prog);
            bind_lighting(inst_prog);
            gl.vertex_attrib_4f(4, [1.0, 1.0, 1.0, 1.0]);
            gl.u1iv(inst_prog, "u_tex", &[0, 1, 2, 3, 4]);
            gl.u1i(inst_prog, "u_dir_shadow_tex", 5);
            gl.u1i(inst_prog, "u_env_tex", 6);
            gl.u1i(inst_prog, "u_local_shadow_tex", 7);
            gl.u1i(inst_prog, "u_erosion_tex", 8);
            gl.u1i(inst_prog, "u_back_tex", 9);
            gl.active_texture(5);
            gl.bind_texture(GL_TEXTURE_2D, targets.dir_shadow_tex);
            gl.active_texture(6);
            gl.bind_texture(GL_TEXTURE_2D, shot.env_tex);
            gl.active_texture(7);
            gl.bind_texture(GL_TEXTURE_2D_ARRAY, targets.local_shadow_tex);
            gl.u1i(inst_prog, "u_flat_shading", i32::from(film.shading_flat));
            for (gi, ig) in shot.inst_groups.iter().enumerate() {
                if ig.instance_count == 0 {
                    continue;
                }
                gl.u4f(
                    inst_prog,
                    "u_wind_params",
                    [
                        ig.wind_sway,
                        input.time,
                        1.8,
                        (ig.crown_center_ext[3] * 2.0).max(0.5),
                    ],
                );
                let mut crown = ig.crown_center_ext;
                if !ig.crown_shadow {
                    crown[3] = 0.0;
                }
                gl.u4f(inst_prog, "u_crown_ext", crown);
                for um in &ig.meshes {
                    if um.double_sided {
                        gl.disable(GL_CULL_FACE);
                    } else {
                        gl.enable(GL_CULL_FACE);
                        gl.cull_face(GL_BACK);
                        gl.front_face(GL_CCW);
                    }
                    let mask_id_raw = (5000 + gi * 32 + um.node).wrapping_mul(0x9e3779);
                    let mask_rgb = [
                        ((mask_id_raw) & 0xFF) as f32 / 255.0,
                        ((mask_id_raw >> 8) & 0xFF) as f32 / 255.0,
                        ((mask_id_raw >> 16) & 0xFF) as f32 / 255.0,
                    ];
                    bind_mesh_material(inst_prog, um, &default_mod, false, mask_rgb, 0.0, 0.0);
                    gl.bind_vao(um.vao);
                    gl.bind_buffer(GL_ELEMENT_ARRAY_BUFFER, um.ebo);
                    gl.draw_elements_instanced_u32(
                        GL_TRIANGLES,
                        um.index_count as i32,
                        ig.instance_count as i32,
                    );
                }
            }
            gl.use_program(mesh_prog);
        }

        // 7. Depth-sorted BLEND Geometry Pass
        let has_blends = input.meshes.iter().any(|mf| mf.blended_indices.is_some());
        if has_blends {
            gl.draw_buffers(&[GL_COLOR_ATTACHMENT0]);
            gl.depth_mask(false);
            gl.depth_func(GL_LEQUAL);
            gl.enable(GL_BLEND);
            gl.blend_equation(GL_FUNC_ADD);
            gl.blend_func_separate(
                GL_SRC_ALPHA,
                GL_ONE_MINUS_SRC_ALPHA,
                GL_ONE,
                GL_ONE_MINUS_SRC_ALPHA,
            );
            let mut blend_order: Vec<(usize, f32)> = input
                .meshes
                .iter()
                .enumerate()
                .filter(|(_, mf)| mf.blended_indices.is_some())
                .map(|(idx, mf)| (idx, mf.sort_depth))
                .collect();
            blend_order.sort_unstable_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
            for (idx, _) in blend_order {
                draw_mesh(idx, &input.meshes[idx], true);
            }
            gl.disable(GL_BLEND);
            gl.depth_mask(true);
            gl.depth_func(GL_LESS);
        }

        // Note: u_proc_flags uniform uses ivec4; wait — Gl needs u4i helper or we switch u_proc_flags!
        // Let's handle that via u_proc_flags helper on Gl if needed.

        // 7b. 2.5D Ground Fluid Sheet Pass (after opaque + blend geometry, before ghosts & VFX)
        if !input.fluids.is_empty() {
            let fluid_prog = progs.fluid(gl)?;
            gl.use_program(fluid_prog);
            Self::set_view_uniforms(gl, fluid_prog, &input.view, sw, sh, input.view.focal);
            gl.u1i(fluid_prog, "u_scene_rt1", 0);
            gl.u1i(fluid_prog, "u_scene_rt2", 1);
            gl.u1i(fluid_prog, "u_gas_tex", 2);
            gl.active_texture(0);
            gl.bind_texture(GL_TEXTURE_2D, targets.scene_rts[1]);
            gl.active_texture(1);
            gl.bind_texture(GL_TEXTURE_2D, targets.scene_rts[2]);

            gl.disable(GL_CULL_FACE);
            gl.enable(GL_BLEND);
            gl.disable(GL_DEPTH_TEST);
            gl.depth_mask(false);
            gl.bind_vao(self.dyn_vao);

            for fl in &input.fluids {
                if fl.verts.is_empty() || fl.indices.is_empty() || fl.gas_n == 0 {
                    continue;
                }
                gl.active_texture(2);
                gl.bind_texture(GL_TEXTURE_2D, shot.fluid_tex);
                gl.tex_image_2d(
                    GL_TEXTURE_2D,
                    0,
                    GL_RG32F,
                    fl.gas_n,
                    fl.gas_n,
                    GL_RG,
                    GL_FLOAT,
                    fl.gas_rg.as_ptr().cast(),
                );

                gl.bind_buffer(GL_ARRAY_BUFFER, self.dyn_vbo);
                gl.buffer_data_slice(GL_ARRAY_BUFFER, &fl.verts, GL_STREAM_DRAW);
                gl.vertex_attrib_f32(0, 3, 20, 0);
                gl.vertex_attrib_f32(1, 2, 20, 12);
                gl.bind_buffer(GL_ELEMENT_ARRAY_BUFFER, self.dyn_ebo);
                gl.buffer_data_slice(GL_ELEMENT_ARRAY_BUFFER, &fl.indices, GL_STREAM_DRAW);

                let ink_col = if shot.setup.film.pbr {
                    fl.ink_color
                } else {
                    fl.ink_color
                        .map(|c| crate::material::encode(f64::from(c)) as f32)
                };
                gl.u3f(fluid_prog, "u_ink_color", ink_col);
                gl.u3f(fluid_prog, "u_wash_steps", fl.wash_steps);
                gl.u1f(fluid_prog, "u_opacity", fl.opacity);
                gl.u2f(fluid_prog, "u_standing_clear", fl.standing_clear);
                gl.u1f(fluid_prog, "u_floor_y", fl.floor_y);

                gl.draw_buffers(&[GL_COLOR_ATTACHMENT0]);
                gl.blend_func_separate(GL_ONE, GL_ONE_MINUS_SRC_ALPHA, GL_ZERO, GL_ONE);
                gl.u1i(fluid_prog, "u_cover_pass", 0);
                gl.draw_elements_u32(GL_TRIANGLES, fl.indices.len() as i32);

                if shot.setup.has_rgb {
                    gl.draw_buffers(&[GL_COLOR_ATTACHMENT3]);
                    gl.color_mask(false, false, false, true);
                    gl.blend_func_separate(GL_ONE, GL_ONE, GL_ONE, GL_ONE);
                    gl.u1i(fluid_prog, "u_cover_pass", 1);
                    gl.draw_elements_u32(GL_TRIANGLES, fl.indices.len() as i32);
                    gl.color_mask(true, true, true, true);
                }
            }

            gl.draw_buffers(&[GL_COLOR_ATTACHMENT0]);
            gl.disable(GL_BLEND);
            gl.depth_mask(true);
            gl.enable(GL_DEPTH_TEST);
        }

        // 8. Ghost Trails Pass (depth pre-pass + GL_EQUAL single-surface blend)
        if !input.ghosts.is_empty() {
            let ghost_prog = progs.ghost(gl)?;
            gl.use_program(ghost_prog);
            Self::set_view_uniforms(gl, ghost_prog, &input.view, sw, sh, input.view.focal);
            gl.u1i(ghost_prog, "u_scene_rt1", 0);
            gl.u1i(ghost_prog, "u_scene_rt2", 1);
            gl.active_texture(0);
            gl.bind_texture(GL_TEXTURE_2D, targets.scene_rts[1]);
            gl.active_texture(1);
            gl.bind_texture(GL_TEXTURE_2D, targets.scene_rts[2]);

            gl.enable(GL_DEPTH_TEST);
            for g in &input.ghosts {
                let um = &shot.meshes[g.static_id];
                gl.bind_buffer(GL_ARRAY_BUFFER, self.dyn_vbo);
                gl.buffer_data_empty(GL_ARRAY_BUFFER, g.pos_norms.len() * 24, GL_STREAM_DRAW);
                gl.buffer_sub_data_slice(GL_ARRAY_BUFFER, 0, &g.pos_norms);
                gl.bind_vao(self.dyn_vao);
                gl.bind_buffer(GL_ARRAY_BUFFER, self.dyn_vbo);
                gl.vertex_attrib_f32(0, 3, 24, 0);
                gl.vertex_attrib_f32(1, 3, 24, 12);
                gl.bind_buffer(GL_ELEMENT_ARRAY_BUFFER, um.ebo);

                if g.double_sided {
                    gl.disable(GL_CULL_FACE);
                } else {
                    gl.enable(GL_CULL_FACE);
                    gl.cull_face(GL_BACK);
                    gl.front_face(if g.winding >= 0.0 { GL_CCW } else { GL_CW });
                }

                // Clear ghost region depth isn't trivial without overwrite, OR render frontmost against scene_depth:
                // Use scene_depth directly with GL_LESS + colorMask blend!
                gl.depth_mask(false);
                gl.depth_func(GL_LEQUAL);
                gl.draw_buffers(&[GL_COLOR_ATTACHMENT0]);
                gl.enable(GL_BLEND);
                gl.blend_equation(GL_FUNC_ADD);
                gl.blend_func_separate(GL_ONE, GL_ONE_MINUS_SRC_ALPHA, GL_ZERO, GL_ONE);
                gl.u1i(ghost_prog, "u_cover_pass", 0);
                gl.u3f(ghost_prog, "u_tint", g.tint);
                gl.u1f(ghost_prog, "u_alpha", g.alpha);
                gl.u1f(ghost_prog, "u_rim_boost", g.rim_boost);
                gl.u1i(ghost_prog, "u_add", i32::from(g.add));
                gl.draw_elements_u32(GL_TRIANGLES, um.index_count as i32);

                if shot.setup.has_rgb {
                    gl.draw_buffers(&[GL_COLOR_ATTACHMENT3]);
                    gl.color_mask(false, false, false, true);
                    gl.blend_func_separate(GL_ONE, GL_ONE, GL_ONE, GL_ONE);
                    gl.u1i(ghost_prog, "u_cover_pass", 1);
                    gl.draw_elements_u32(GL_TRIANGLES, um.index_count as i32);
                    gl.color_mask(true, true, true, true);
                }
            }
            gl.disable(GL_BLEND);
            gl.depth_mask(true);
            gl.depth_func(GL_LESS);
        }

        // 9. VFX Quads Pass
        if !input.vfx_quads.is_empty() {
            let vfx_prog = progs.vfx(gl)?;
            gl.disable(GL_CULL_FACE);
            gl.disable(GL_DEPTH_TEST);
            gl.depth_mask(false);
            gl.enable(GL_BLEND);
            gl.blend_equation(GL_FUNC_ADD);
            gl.use_program(vfx_prog);
            Self::set_view_uniforms(gl, vfx_prog, &input.view, sw, sh, input.view.focal);
            gl.u1i(vfx_prog, "u_scene_rt1", 0);
            gl.u1i(vfx_prog, "u_scene_rt2", 1);
            gl.u1i(vfx_prog, "u_tex", 2);
            gl.active_texture(0);
            gl.bind_texture(GL_TEXTURE_2D, targets.scene_rts[1]);
            gl.active_texture(1);
            gl.bind_texture(GL_TEXTURE_2D, targets.scene_rts[2]);

            let quad_idx: [u32; 6] = [0, 1, 2, 0, 2, 3];
            gl.bind_buffer(GL_ELEMENT_ARRAY_BUFFER, self.dyn_ebo);
            gl.buffer_data_slice(GL_ELEMENT_ARRAY_BUFFER, &quad_idx, GL_STREAM_DRAW);
            gl.bind_vao(self.dyn_vao);
            gl.bind_buffer(GL_ARRAY_BUFFER, self.dyn_vbo);
            gl.vertex_attrib_f32(0, 3, 20, 0);
            gl.vertex_attrib_f32(1, 2, 20, 12);
            gl.bind_buffer(GL_ELEMENT_ARRAY_BUFFER, self.dyn_ebo);

            for q in &input.vfx_quads {
                let verts: [[f32; 5]; 4] = [
                    [q.points[0][0], q.points[0][1], q.points[0][2], 0.0, 0.0],
                    [q.points[1][0], q.points[1][1], q.points[1][2], 1.0, 0.0],
                    [q.points[2][0], q.points[2][1], q.points[2][2], 1.0, 1.0],
                    [q.points[3][0], q.points[3][1], q.points[3][2], 0.0, 1.0],
                ];
                gl.buffer_data_empty(
                    GL_ARRAY_BUFFER,
                    std::mem::size_of_val(&verts),
                    GL_STREAM_DRAW,
                );
                gl.buffer_sub_data_slice(GL_ARRAY_BUFFER, 0, &verts);

                gl.u1i(vfx_prog, "u_kind", q.kind_id);
                gl.u1f(vfx_prog, "u_streak_r", q.streak_r);
                gl.u1f(vfx_prog, "u_erosion", q.erosion);
                gl.u1f(vfx_prog, "u_ink_edge", q.ink_edge);
                gl.u3f(vfx_prog, "u_color0", q.colors[0]);
                gl.u3f(vfx_prog, "u_color1", q.colors[1]);
                gl.u2f(vfx_prog, "u_alpha", q.alpha);
                gl.u2f(vfx_prog, "u_longitudinal", q.longitudinal);
                gl.u1i(vfx_prog, "u_add", i32::from(q.add));
                gl.u1f(vfx_prog, "u_noise", q.noise);
                let ec = q.edge_color.unwrap_or([0.0; 3]);
                gl.u4f(
                    vfx_prog,
                    "u_edge_color",
                    [
                        ec[0],
                        ec[1],
                        ec[2],
                        if q.edge_color.is_some() { 1.0 } else { 0.0 },
                    ],
                );
                gl.u1f(vfx_prog, "u_age", q.age);
                gl.u1ui(vfx_prog, "u_seed", q.seed);
                gl.u1f(vfx_prog, "u_soft_depth", q.soft_depth);
                if let Some(tidx) = q.tex_idx
                    && let Some(&tid) = shot.vfx_tex.get(&tidx)
                {
                    gl.u1i(vfx_prog, "u_has_tex", 1);
                    gl.active_texture(2);
                    gl.bind_texture(GL_TEXTURE_2D, tid);
                } else {
                    gl.u1i(vfx_prog, "u_has_tex", 0);
                }

                gl.draw_buffers(&[GL_COLOR_ATTACHMENT0]);
                gl.blend_func_separate(GL_ONE, GL_ONE_MINUS_SRC_ALPHA, GL_ZERO, GL_ONE);
                gl.u1i(vfx_prog, "u_cover_pass", 0);
                gl.draw_elements_u32(GL_TRIANGLES, 6);

                if shot.setup.has_rgb {
                    gl.draw_buffers(&[GL_COLOR_ATTACHMENT3]);
                    gl.color_mask(false, false, false, true);
                    gl.blend_func_separate(GL_ONE, GL_ONE, GL_ONE, GL_ONE);
                    gl.u1i(vfx_prog, "u_cover_pass", 1);
                    gl.draw_elements_u32(GL_TRIANGLES, 6);
                    gl.color_mask(true, true, true, true);
                }
            }
            gl.disable(GL_BLEND);
            gl.depth_mask(true);
        }

        // 9b. Registered extension PostVfx passes (e.g. volumetric smoke/refraction/schlieren);
        // opted-in passes draw at `volumetric_scale` and are bilateral-upsampled over the scene.
        let depth_src = {
            let far = (input.view.range[1] as f32).max(1.0);
            let near = (input.view.near.max(crate::shot::NEAR) as f32).max(if far > 200.0 { 0.05 } else { 0.001 });
            DepthSource { tex: targets.scene_depth, w: sw, h: sh, near, far, ortho: input.view.ortho }
        };
        let ext_payload = |idx: usize| input.ext_frames.get(idx).map(|b| (&**b) as &dyn std::any::Any);
        let mut reduced = Vec::new();
        for (idx, pass) in shot.ext_passes.iter().enumerate() {
            if pass.stage() == crate::ext::RenderStage::PostVfx {
                if shot.vol_ext.is_some() && pass.supports_reduced_res() {
                    reduced.push(idx);
                } else {
                    pass.draw(gl, &ext_view, ext_payload(idx), self.empty_vao);
                }
            }
        }
        if let Some(vt) = shot.vol_ext.as_ref().filter(|_| !reduced.is_empty()) {
            vt.begin(gl, &depth_src, self.empty_vao);
            let low_view = crate::ext::RenderViewUniforms {
                width: vt.low_w,
                height: vt.low_h,
                focal: ext_view.focal * vt.low_w as f32 / sw as f32,
                ..ext_view
            };
            for idx in reduced {
                shot.ext_passes[idx].draw(gl, &low_view, ext_payload(idx), self.empty_vao);
            }
            vt.composite(gl, targets.scene_fbo, &depth_src, self.empty_vao);
            gl.draw_buffers(&[
                GL_COLOR_ATTACHMENT0,
                GL_COLOR_ATTACHMENT1,
                GL_COLOR_ATTACHMENT2,
                GL_COLOR_ATTACHMENT3,
                GL_COLOR_ATTACHMENT4,
                GL_COLOR_ATTACHMENT5,
            ]);
        }

        // 10. Supersample Resolve (ss == 2 -> w x h)
        gl.disable(GL_DEPTH_TEST);
        gl.disable(GL_CULL_FACE);
        gl.disable(GL_BLEND);
        let rts = if ss > 1 {
            const RT_NAMES: [&str; 6] = ["u_rt0", "u_rt1", "u_rt2", "u_rt3", "u_rt4", "u_rt5"];
            gl.bind_framebuffer(targets.res_fbo);
            gl.draw_buffers(&[
                GL_COLOR_ATTACHMENT0,
                GL_COLOR_ATTACHMENT1,
                GL_COLOR_ATTACHMENT2,
                GL_COLOR_ATTACHMENT3,
                GL_COLOR_ATTACHMENT4,
                GL_COLOR_ATTACHMENT5,
            ]);
            gl.viewport(0, 0, w as i32, h as i32);
            gl.use_program(progs.resolve);
            for (i, &rt) in targets.scene_rts.iter().enumerate() {
                gl.active_texture(i as u32);
                gl.bind_texture(GL_TEXTURE_2D, rt);
                gl.u1i(progs.resolve, RT_NAMES[i], i as i32);
            }
            gl.bind_vao(self.empty_vao);
            gl.draw_arrays(GL_TRIANGLES, 0, 3);
            targets.res_rts
        } else {
            targets.scene_rts
        };

        // 11. Screen-Space Post Processing Pipeline (only enabled passes run)
        gl.viewport(0, 0, w as i32, h as i32);
        gl.bind_vao(self.empty_vao);
        let mut cur_hdr = rts[0];
        let mut ping = 0usize;
        let mut next_hdr = |gl: &Gl| -> (GLuint, GLuint) {
            let f = targets.hdr_ping_fbo[ping];
            let t = targets.hdr_ping_tex[ping];
            ping = 1 - ping;
            gl.bind_framebuffer(f);
            gl.draw_buffers(&[GL_COLOR_ATTACHMENT0]);
            (f, t)
        };
        let focal_res = (input.view.focal / ss as f64) as f32;

        if shot.setup.has_rgb && film.pbr {
            let gen_mips = |gl: &Gl, tex: GLuint| {
                gl.bind_texture(GL_TEXTURE_2D, tex);
                gl.tex_param_i(
                    GL_TEXTURE_2D,
                    GL_TEXTURE_MIN_FILTER,
                    GL_LINEAR_MIPMAP_LINEAR,
                );
                gl.generate_mipmap(GL_TEXTURE_2D);
            };
            if let Some(ssgi_str) = film.ssgi
                && ssgi_str > 0.0
                && !input.view.ortho
            {
                let ssgi_prog = progs.ssgi(gl)?;
                gen_mips(gl, cur_hdr);
                let (_, dst_t) = next_hdr(gl);
                gl.use_program(ssgi_prog);
                gl.active_texture(0);
                gl.bind_texture(GL_TEXTURE_2D, cur_hdr);
                gl.active_texture(1);
                gl.bind_texture(GL_TEXTURE_2D, rts[1]);
                gl.active_texture(2);
                gl.bind_texture(GL_TEXTURE_2D, rts[3]);
                gl.u1i(ssgi_prog, "u_hdr", 0);
                gl.u1i(ssgi_prog, "u_rt1", 1);
                gl.u1i(ssgi_prog, "u_rt3", 2);
                gl.u1f(ssgi_prog, "u_strength", ssgi_str);
                gl.u1f(ssgi_prog, "u_focal", focal_res);
                gl.u2f(ssgi_prog, "u_size", [w as f32, h as f32]);
                gl.draw_arrays(GL_TRIANGLES, 0, 3);
                cur_hdr = dst_t;
            }
            if let Some(ssr_str) = film.ssr
                && ssr_str > 0.0
                && !input.view.ortho
            {
                let ssr_prog = progs.ssr(gl)?;
                gen_mips(gl, cur_hdr);
                let (_, dst_t) = next_hdr(gl);
                gl.use_program(ssr_prog);
                gl.active_texture(0);
                gl.bind_texture(GL_TEXTURE_2D, cur_hdr);
                gl.active_texture(1);
                gl.bind_texture(GL_TEXTURE_2D, rts[1]);
                gl.active_texture(2);
                gl.bind_texture(GL_TEXTURE_2D, rts[2]);
                gl.u1i(ssr_prog, "u_hdr", 0);
                gl.u1i(ssr_prog, "u_rt1", 1);
                gl.u1i(ssr_prog, "u_rt2", 2);
                gl.u1f(ssr_prog, "u_strength", ssr_str);
                gl.u1f(ssr_prog, "u_focal", focal_res);
                gl.u2f(ssr_prog, "u_size", [w as f32, h as f32]);
                gl.draw_arrays(GL_TRIANGLES, 0, 3);
                cur_hdr = dst_t;
            }
            if input
                .local_lights
                .iter()
                .any(|l| l.scatter > 0.0 && l.intensity > 0.0)
            {
                let vol_prog = progs.volumetric(gl)?;
                let draw_vol = |mode: i32, px_scale: [f32; 2]| {
                    gl.use_program(vol_prog);
                    bind_lighting(vol_prog);
                    gl.u1f(vol_prog, "u_view_focal", focal_res);
                    gl.u2f(vol_prog, "u_view_size", [w as f32, h as f32]);
                    gl.active_texture(0);
                    gl.bind_texture(GL_TEXTURE_2D, cur_hdr);
                    gl.active_texture(1);
                    gl.bind_texture(GL_TEXTURE_2D, rts[1]);
                    gl.active_texture(7);
                    gl.bind_texture(GL_TEXTURE_2D_ARRAY, targets.local_shadow_tex);
                    gl.u1i(vol_prog, "u_hdr", 0);
                    gl.u1i(vol_prog, "u_rt1", 1);
                    gl.u1i(vol_prog, "u_local_shadow_tex", 7);
                    gl.u1fv(vol_prog, "u_ll_scatter", &ll_scatter);
                    gl.u1i(vol_prog, "u_mode", mode);
                    gl.u2f(vol_prog, "u_px_scale", px_scale);
                    gl.bind_vao(self.empty_vao);
                    gl.draw_arrays(GL_TRIANGLES, 0, 3);
                };
                if let Some(vt) = shot.vol_post.as_ref() {
                    // scatter at reduced res, copy hdr at full res, then bilateral-add the scatter
                    vt.begin(gl, &depth_src, self.empty_vao);
                    draw_vol(1, [w as f32 / vt.low_w as f32, h as f32 / vt.low_h as f32]);
                    let (dst_f, dst_t) = next_hdr(gl);
                    gl.viewport(0, 0, w as i32, h as i32);
                    draw_vol(2, [1.0, 1.0]);
                    vt.composite(gl, dst_f, &depth_src, self.empty_vao);
                    cur_hdr = dst_t;
                } else {
                    let (_, dst_t) = next_hdr(gl);
                    draw_vol(0, [1.0, 1.0]);
                    cur_hdr = dst_t;
                }
            }
            if let Some(atmo) = film.atmosphere {
                let atmo_prog = progs.atmosphere(gl)?;
                let (_, dst_t) = next_hdr(gl);
                gl.use_program(atmo_prog);
                bind_lighting(atmo_prog);
                gl.u1f(atmo_prog, "u_view_focal", focal_res);
                gl.u2f(atmo_prog, "u_view_size", [w as f32, h as f32]);
                gl.u2f(atmo_prog, "u_size", [w as f32, h as f32]);
                gl.active_texture(0);
                gl.bind_texture(GL_TEXTURE_2D, cur_hdr);
                gl.active_texture(1);
                gl.bind_texture(GL_TEXTURE_2D, rts[1]);
                gl.active_texture(2);
                gl.bind_texture(GL_TEXTURE_2D, rts[5]);
                gl.active_texture(3);
                gl.bind_texture(GL_TEXTURE_2D, targets.dir_shadow_tex);
                gl.u1i(atmo_prog, "u_hdr", 0);
                gl.u1i(atmo_prog, "u_rt1", 1);
                gl.u1i(atmo_prog, "u_rt5", 2);
                gl.u1i(atmo_prog, "u_dir_shadow_tex", 3);
                gl.u3f(atmo_prog, "u_sun_dir", atmo.sun_dir);
                gl.u3f(atmo_prog, "u_sun_color", atmo.sun_color);
                gl.u4f(
                    atmo_prog,
                    "u_atmo_p0",
                    [
                        atmo.haze_density,
                        atmo.height_fog_density,
                        atmo.height_fog_falloff,
                        atmo.height_fog_base_y,
                    ],
                );
                let (ccov, csh, cseed, ctime) = atmo.clouds.map_or((0.0, 0.0, 0.0, 0.0), |c| {
                    (c.coverage, c.shadow_strength, c.seed, input.time * c.speed)
                });
                gl.u4f(
                    atmo_prog,
                    "u_atmo_p1",
                    [atmo.volumetric_scatter, ccov, csh, cseed],
                );
                gl.u1f(atmo_prog, "u_cloud_time", ctime);
                gl.draw_arrays(GL_TRIANGLES, 0, 3);
                cur_hdr = dst_t;
            }
            if let Some(gr) = film.god_rays
                && gr.intensity > 0.0
                && w >= 2
                && h >= 2
            {
                let gr_prog = progs.god_rays(gl)?;
                gen_mips(gl, cur_hdr);
                let (lx, ly, facing_gain) = if let Some([nx, ny]) = gr.light_pos {
                    (nx * w as f32, ny * h as f32, 1.0f32)
                } else {
                    let kc = input.view.normal(input.view.key()).unit();
                    let fwd = -kc.2;
                    let denom = fwd.max(0.25);
                    let sx = (w as f64 * 0.5 + (kc.0 / denom) * focal_res as f64)
                        .clamp(-(w as f64) * 1.5, w as f64 * 2.5)
                        as f32;
                    let sy = (h as f64 * 0.5 - (kc.1 / denom) * focal_res as f64)
                        .clamp(-(h as f64) * 1.5, h as f64 * 2.5)
                        as f32;
                    (sx, sy, (0.4 + 0.6 * fwd.clamp(0.0, 1.0)) as f32)
                };
                let (_, dst_t) = next_hdr(gl);
                gl.use_program(gr_prog);
                gl.active_texture(0);
                gl.bind_texture(GL_TEXTURE_2D, cur_hdr);
                gl.active_texture(1);
                gl.bind_texture(GL_TEXTURE_2D, rts[1]);
                gl.u1i(gr_prog, "u_hdr", 0);
                gl.u1i(gr_prog, "u_rt1", 1);
                gl.u2f(gr_prog, "u_size", [w as f32, h as f32]);
                gl.u2f(gr_prog, "u_light_pos_px", [lx, ly]);
                gl.u1f(gr_prog, "u_facing_gain", facing_gain);
                gl.u1f(gr_prog, "u_intensity", gr.intensity);
                gl.u1f(gr_prog, "u_decay", gr.decay);
                gl.u1f(gr_prog, "u_density", gr.density);
                gl.u1i(gr_prog, "u_samples", gr.samples);
                gl.u1f(gr_prog, "u_threshold", gr.threshold);
                gl.u3f(gr_prog, "u_color", gr.color);
                gl.draw_arrays(GL_TRIANGLES, 0, 3);
                cur_hdr = dst_t;
            }
        }

        if shot.setup.has_rgb {
            let need_hdr_fx = film.pbr
                || film.ao
                || film.fog.is_some()
                || film.aerial_fog.is_some()
                || film.outline.is_some()
                || film.bloom.is_some()
                || film.dof.is_some()
                || film.lens.is_some();

            if need_hdr_fx
                && (film.ao || film.contact || film.fog.is_some() || film.aerial_fog.is_some())
            {
                let (_, dst_t) = next_hdr(gl);
                gl.use_program(progs.ao_fog);
                gl.active_texture(0);
                gl.bind_texture(GL_TEXTURE_2D, cur_hdr);
                gl.active_texture(1);
                gl.bind_texture(GL_TEXTURE_2D, rts[1]);
                gl.active_texture(2);
                gl.bind_texture(GL_TEXTURE_2D, rts[5]);
                gl.u1i(progs.ao_fog, "u_hdr", 0);
                gl.u1i(progs.ao_fog, "u_rt1", 1);
                gl.u1i(progs.ao_fog, "u_rt5", 2);
                gl.u2f(progs.ao_fog, "u_size", [w as f32, h as f32]);
                gl.u1i(progs.ao_fog, "u_ao", i32::from(film.ao));
                gl.u1f(progs.ao_fog, "u_ao_strength", film.ao_strength);
                gl.u1i(progs.ao_fog, "u_contact", i32::from(film.contact));
                gl.u1f(progs.ao_fog, "u_focal", focal_res);
                gl.u1i(progs.ao_fog, "u_ortho", i32::from(input.view.ortho));
                gl.u3f(
                    progs.ao_fog,
                    "u_view_key",
                    input.view.normal(input.view.key()).a().map(|v| v as f32),
                );
                if let Some((fc, fa, fb, fd)) = film.fog {
                    gl.u1i(progs.ao_fog, "u_has_fog", 1);
                    gl.u4f(progs.ao_fog, "u_fog_rgb_density", [fc[0], fc[1], fc[2], fd]);
                    gl.u2f(progs.ao_fog, "u_fog_range", [fa, fb]);
                } else {
                    gl.u1i(progs.ao_fog, "u_has_fog", 0);
                }
                if let Some(af) = film.aerial_fog {
                    gl.u1i(progs.ao_fog, "u_has_af", 1);
                    gl.u4f(
                        progs.ao_fog,
                        "u_af_near",
                        [af.near_color[0], af.near_color[1], af.near_color[2], 0.0],
                    );
                    gl.u4f(
                        progs.ao_fog,
                        "u_af_mid",
                        [af.mid_color[0], af.mid_color[1], af.mid_color[2], 0.0],
                    );
                    gl.u4f(
                        progs.ao_fog,
                        "u_af_far",
                        [af.far_color[0], af.far_color[1], af.far_color[2], 0.0],
                    );
                    gl.u4f(
                        progs.ao_fog,
                        "u_af_params",
                        [af.near_start, af.mid_dist, af.far_end, af.density],
                    );
                    gl.u3f(
                        progs.ao_fog,
                        "u_af_mods",
                        [af.desaturate_mid, af.desaturate_far, af.height_falloff],
                    );
                } else {
                    gl.u1i(progs.ao_fog, "u_has_af", 0);
                }
                gl.draw_arrays(GL_TRIANGLES, 0, 3);
                cur_hdr = dst_t;
            }

            if let Some(ol) = film.outline
                && ol.opacity > 0.0
                && w >= 2
                && h >= 2
            {
                let ol_prog = progs.outline(gl)?;
                let (_, dst_t) = next_hdr(gl);
                gl.use_program(ol_prog);
                gl.active_texture(0);
                gl.bind_texture(GL_TEXTURE_2D, cur_hdr);
                gl.active_texture(1);
                gl.bind_texture(GL_TEXTURE_2D, rts[1]);
                gl.active_texture(2);
                gl.bind_texture(GL_TEXTURE_2D, rts[4]);
                gl.u1i(ol_prog, "u_hdr", 0);
                gl.u1i(ol_prog, "u_rt1", 1);
                gl.u1i(ol_prog, "u_rt4", 2);
                gl.u2f(ol_prog, "u_size", [w as f32, h as f32]);
                gl.u1i(ol_prog, "u_ink", i32::from(ol.ink));
                gl.u3f(ol_prog, "u_color", ol.color);
                gl.u4f(
                    ol_prog,
                    "u_params0",
                    [
                        ol.width_px,
                        ol.depth_threshold,
                        ol.normal_threshold,
                        ol.curvature_strength,
                    ],
                );
                gl.u4f(
                    ol_prog,
                    "u_params1",
                    [
                        ol.distance_falloff,
                        ol.light_taper,
                        ol.dry_brush,
                        ol.ink_noise,
                    ],
                );
                gl.u1f(ol_prog, "u_opacity", ol.opacity);
                gl.u1f(ol_prog, "u_focus", input.view.focus as f32);
                gl.u3f(
                    ol_prog,
                    "u_key",
                    input.view.normal(input.view.key()).a().map(|v| v as f32),
                );
                gl.draw_arrays(GL_TRIANGLES, 0, 3);
                cur_hdr = dst_t;
            }

            if let Some(lens) = film.lens
                && (lens.dof_anamorphic < 0.999 || lens.edge_blur > 0.0)
            {
                let dof_prog = progs.dof_anamorphic(gl)?;
                let (focus_d, aperture) = match film.dof {
                    Some((focus_opt, ap)) => (focus_opt.unwrap_or(input.view.focus as f32), ap),
                    None => (input.view.focus as f32, 0.0),
                };
                let max_rad = if lens.edge_blur > 0.0 { 24.0 } else { 16.0 };
                let (_, dst_t) = next_hdr(gl);
                gl.use_program(dof_prog);
                gl.active_texture(0);
                gl.bind_texture(GL_TEXTURE_2D, cur_hdr);
                gl.active_texture(1);
                gl.bind_texture(GL_TEXTURE_2D, rts[1]);
                gl.u1i(dof_prog, "u_hdr", 0);
                gl.u1i(dof_prog, "u_rt1", 1);
                gl.u1f(dof_prog, "u_focus", focus_d);
                gl.u1f(dof_prog, "u_aperture", aperture);
                gl.u1f(dof_prog, "u_max_rad", max_rad);
                gl.u1f(dof_prog, "u_oval_x", lens.dof_anamorphic);
                gl.u1f(dof_prog, "u_edge_blur", lens.edge_blur);
                gl.u2f(dof_prog, "u_size", [w as f32, h as f32]);
                gl.draw_arrays(GL_TRIANGLES, 0, 3);
                cur_hdr = dst_t;
            } else if let Some((focus_opt, aperture)) = film.dof
                && aperture > 0.0
            {
                let dof_prog = progs.dof(gl)?;
                let focus_d = focus_opt.unwrap_or(input.view.focus as f32);
                for dir_i in 0..2 {
                    let (_, dst_t) = next_hdr(gl);
                    gl.use_program(dof_prog);
                    gl.active_texture(0);
                    gl.bind_texture(GL_TEXTURE_2D, cur_hdr);
                    gl.active_texture(1);
                    gl.bind_texture(GL_TEXTURE_2D, rts[1]);
                    gl.u1i(dof_prog, "u_hdr", 0);
                    gl.u1i(dof_prog, "u_rt1", 1);
                    gl.u1f(dof_prog, "u_focus", focus_d);
                    gl.u1f(dof_prog, "u_aperture", aperture);
                    gl.u1f(dof_prog, "u_max_rad", 16.0);
                    gl.u1i(dof_prog, "u_dir", dir_i);
                    gl.u2f(dof_prog, "u_size", [w as f32, h as f32]);
                    gl.draw_arrays(GL_TRIANGLES, 0, 3);
                    cur_hdr = dst_t;
                }
            }

            if let Some(mb) = film.lens.and_then(|l| l.motion_blur)
                && let Some(prev_v) = input.prev_view
                && !input.view.ortho
                && !prev_v.ortho
            {
                let mb_prog = progs.motion_blur(gl)?;
                let (_, dst_t) = next_hdr(gl);
                gl.use_program(mb_prog);
                gl.active_texture(0);
                gl.bind_texture(GL_TEXTURE_2D, cur_hdr);
                gl.active_texture(1);
                gl.bind_texture(GL_TEXTURE_2D, rts[1]);
                gl.u1i(mb_prog, "u_hdr", 0);
                gl.u1i(mb_prog, "u_rt1", 1);
                gl.u2f(mb_prog, "u_size", [w as f32, h as f32]);
                gl.u3f(mb_prog, "u_cur_eye", input.view.eye.a().map(|v| v as f32));
                gl.u3f(
                    mb_prog,
                    "u_cur_right",
                    input.view.right.a().map(|v| v as f32),
                );
                gl.u3f(mb_prog, "u_cur_up", input.view.up.a().map(|v| v as f32));
                gl.u3f(mb_prog, "u_cur_back", input.view.back.a().map(|v| v as f32));
                gl.u1f(mb_prog, "u_cur_focal", focal_res);
                gl.u3f(mb_prog, "u_prev_eye", prev_v.eye.a().map(|v| v as f32));
                gl.u3f(mb_prog, "u_prev_right", prev_v.right.a().map(|v| v as f32));
                gl.u3f(mb_prog, "u_prev_up", prev_v.up.a().map(|v| v as f32));
                gl.u3f(mb_prog, "u_prev_back", prev_v.back.a().map(|v| v as f32));
                gl.u1f(mb_prog, "u_prev_focal", (prev_v.focal / ss as f64) as f32);
                gl.u1f(mb_prog, "u_shutter", mb.shutter);
                gl.u1i(mb_prog, "u_samples", mb.samples as i32);
                gl.u1f(mb_prog, "u_max_px", mb.max_px);
                gl.draw_arrays(GL_TRIANGLES, 0, 3);
                cur_hdr = dst_t;
            }

            if let Some(lens) = film.lens
                && (lens.anamorphic_streaks > 0.0 || lens.anamorphic_ghosts > 0.0)
                && w >= 2
                && h >= 2
            {
                let st_prog = progs.streaks(gl)?;
                gl.bind_texture(GL_TEXTURE_2D, cur_hdr);
                gl.tex_param_i(
                    GL_TEXTURE_2D,
                    GL_TEXTURE_MIN_FILTER,
                    GL_LINEAR_MIPMAP_LINEAR,
                );
                gl.generate_mipmap(GL_TEXTURE_2D);
                let (_, dst_t) = next_hdr(gl);
                gl.use_program(st_prog);
                gl.active_texture(0);
                gl.bind_texture(GL_TEXTURE_2D, cur_hdr);
                gl.active_texture(1);
                gl.bind_texture(GL_TEXTURE_2D, rts[1]);
                gl.u1i(st_prog, "u_hdr", 0);
                gl.u1i(st_prog, "u_rt1", 1);
                gl.u2f(st_prog, "u_size", [w as f32, h as f32]);
                gl.u1f(st_prog, "u_streaks", lens.anamorphic_streaks);
                gl.u1f(st_prog, "u_ghosts", lens.anamorphic_ghosts);
                gl.u1i(st_prog, "u_tone", i32::from(film.tone));
                gl.u1i(st_prog, "u_tone_mode", film.tone_mode);
                gl.u1i(st_prog, "u_tonemap_sky", i32::from(sky_tonemapped));
                gl.draw_arrays(GL_TRIANGLES, 0, 3);
                gl.bind_texture(GL_TEXTURE_2D, cur_hdr);
                gl.tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR);
                cur_hdr = dst_t;
            }

            let halation = film.lens.map_or(0.0f32, |l| l.halation);
            let bloom_cfg = match film.bloom {
                Some((threshold, intensity, radius)) if intensity > 0.0 || halation > 0.0 => {
                    Some((threshold, intensity, radius))
                }
                _ if halation > 0.0 => Some((1.0f32, 0.0f32, 6usize)),
                _ => None,
            };
            let mut bloom_active = false;
            let mut bloom_gain = 0.0f32;
            let mut bloom_level_scale = 1.0f32;
            let mut exposure_done_in_bloom = false;
            if let Some((threshold, intensity, radius)) = bloom_cfg {
                let max_levels = (1 + radius.max(1).ilog2() as usize).min(4);
                let stride = (radius >> max_levels).max(1) as f32;
                let (mut dw, mut dh) = (w.div_ceil(2).max(1), h.div_ceil(2).max(1));
                gl.bind_framebuffer(targets.bloom_fbo[0]);
                gl.viewport(0, 0, dw as i32, dh as i32);
                gl.use_program(progs.bloom_extract);
                gl.active_texture(0);
                gl.bind_texture(GL_TEXTURE_2D, cur_hdr);
                gl.active_texture(1);
                gl.bind_texture(GL_TEXTURE_2D, rts[1]);
                gl.u1i(progs.bloom_extract, "u_hdr", 0);
                gl.u1i(progs.bloom_extract, "u_rt1", 1);
                gl.u1f(progs.bloom_extract, "u_threshold", threshold);
                gl.u1f(progs.bloom_extract, "u_exposure", input.lights.exposure);
                gl.u1i(progs.bloom_extract, "u_apply_exposure", i32::from(film.pbr));
                gl.draw_arrays(GL_TRIANGLES, 0, 3);
                exposure_done_in_bloom = film.pbr;

                gl.use_program(progs.bloom_blur);
                gl.u1i(progs.bloom_blur, "u_tex", 0);
                gl.u1i(progs.bloom_blur, "u_add_up", 0);
                for l in 0..max_levels {
                    if l > 0 {
                        dw = dw.div_ceil(2).max(1);
                        dh = dh.div_ceil(2).max(1);
                        gl.viewport(0, 0, dw as i32, dh as i32);
                        gl.bind_framebuffer(targets.bloom_tmp_fbo[l]);
                        gl.active_texture(0);
                        gl.bind_texture(GL_TEXTURE_2D, targets.bloom_tex[l - 1]);
                        gl.u2f(progs.bloom_blur, "u_step", [stride / dw as f32, 0.0]);
                        gl.draw_arrays(GL_TRIANGLES, 0, 3);
                    } else {
                        gl.viewport(0, 0, dw as i32, dh as i32);
                        gl.bind_framebuffer(targets.bloom_tmp_fbo[0]);
                        gl.active_texture(0);
                        gl.bind_texture(GL_TEXTURE_2D, targets.bloom_tex[0]);
                        gl.u2f(progs.bloom_blur, "u_step", [stride / dw as f32, 0.0]);
                        gl.draw_arrays(GL_TRIANGLES, 0, 3);
                    }
                    gl.bind_framebuffer(targets.bloom_fbo[l]);
                    gl.active_texture(0);
                    gl.bind_texture(GL_TEXTURE_2D, targets.bloom_tmp_tex[l]);
                    gl.u2f(progs.bloom_blur, "u_step", [0.0, stride / dh as f32]);
                    gl.draw_arrays(GL_TRIANGLES, 0, 3);
                }

                if max_levels > 1 {
                    let mut dims = [(w.div_ceil(2).max(1), h.div_ceil(2).max(1)); 4];
                    for i in 1..max_levels {
                        dims[i] = (
                            dims[i - 1].0.div_ceil(2).max(1),
                            dims[i - 1].1.div_ceil(2).max(1),
                        );
                    }
                    for l in (0..max_levels - 1).rev() {
                        gl.viewport(0, 0, dims[l].0 as i32, dims[l].1 as i32);
                        gl.bind_framebuffer(targets.bloom_tmp_fbo[l]);
                        gl.active_texture(0);
                        gl.bind_texture(GL_TEXTURE_2D, targets.bloom_tex[l]);
                        gl.active_texture(1);
                        gl.bind_texture(GL_TEXTURE_2D, targets.bloom_tex[l + 1]);
                        gl.u1i(progs.bloom_blur, "u_add_up", 1);
                        gl.u1i(progs.bloom_blur, "u_up_tex", 1);
                        gl.u2f(progs.bloom_blur, "u_step", [0.0, 0.0]);
                        gl.draw_arrays(GL_TRIANGLES, 0, 3);
                        // Copy tmp back to bloom_tex[l] for next level up
                        gl.bind_framebuffer(targets.bloom_fbo[l]);
                        gl.active_texture(0);
                        gl.bind_texture(GL_TEXTURE_2D, targets.bloom_tmp_tex[l]);
                        gl.u1i(progs.bloom_blur, "u_add_up", 0);
                        gl.draw_arrays(GL_TRIANGLES, 0, 3);
                    }
                }
                gl.viewport(0, 0, w as i32, h as i32);
                bloom_active = intensity > 0.0;
                bloom_gain = intensity;
                bloom_level_scale = 1.0 / max_levels as f32;
            }

            let distortion = film.lens.map_or(0.0f32, |l| l.distortion);
            let need_final_fx = film.ca.is_some_and(|v| v > 0.0)
                || film.sharpen.is_some_and(|v| v > 0.0)
                || distortion.abs() > 1e-5
                || input.impact_flash.is_some()
                || input.impact_shock.is_some();

            gl.bind_framebuffer(if need_final_fx {
                targets.ldr_fbo
            } else {
                targets.out_fbo
            });
            gl.draw_buffers(&[GL_COLOR_ATTACHMENT0]);
            gl.use_program(progs.tonemap_grade);
            gl.active_texture(0);
            gl.bind_texture(GL_TEXTURE_2D, cur_hdr);
            gl.tex_param_i(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR);
            gl.active_texture(1);
            gl.bind_texture(GL_TEXTURE_2D, rts[1]);
            gl.active_texture(2);
            gl.bind_texture(GL_TEXTURE_2D, rts[2]);
            gl.active_texture(3);
            gl.bind_texture(GL_TEXTURE_2D, rts[3]);
            gl.active_texture(4);
            gl.bind_texture(GL_TEXTURE_2D, targets.bloom_tex[0]);

            gl.u1i(progs.tonemap_grade, "u_hdr", 0);
            gl.u1i(progs.tonemap_grade, "u_rt1", 1);
            gl.u1i(progs.tonemap_grade, "u_rt2", 2);
            gl.u1i(progs.tonemap_grade, "u_rt3", 3);
            gl.u1i(progs.tonemap_grade, "u_bloom_tex", 4);
            gl.u1i(
                progs.tonemap_grade,
                "u_pack_readability",
                i32::from(shot.setup.has_rgb),
            );
            gl.u1i(progs.tonemap_grade, "u_has_bloom", i32::from(bloom_active));
            gl.u1f(progs.tonemap_grade, "u_bloom_intensity", bloom_gain);
            gl.u1f(
                progs.tonemap_grade,
                "u_bloom_level_scale",
                bloom_level_scale,
            );
            gl.u1f(progs.tonemap_grade, "u_halation", halation);
            gl.u1i(progs.tonemap_grade, "u_pbr", i32::from(film.pbr));
            gl.u1i(
                progs.tonemap_grade,
                "u_exposure_done_in_bloom",
                i32::from(exposure_done_in_bloom),
            );
            gl.u1f(progs.tonemap_grade, "u_exposure", input.lights.exposure);
            gl.u1i(progs.tonemap_grade, "u_tone", i32::from(film.tone));
            gl.u1i(progs.tonemap_grade, "u_tone_mode", film.tone_mode);
            gl.u1i(progs.tonemap_grade, "u_tonemap_sky", i32::from(sky_tonemapped));
            if let Some([lift, gamma, gain]) = film.balance {
                gl.u1i(progs.tonemap_grade, "u_has_balance", 1);
                gl.u3f(progs.tonemap_grade, "u_lift", lift);
                gl.u3f(progs.tonemap_grade, "u_gamma", gamma);
                gl.u3f(progs.tonemap_grade, "u_gain", gain);
            } else {
                gl.u1i(progs.tonemap_grade, "u_has_balance", 0);
            }
            if let Some(g) = film.lens.and_then(|l| l.grade) {
                gl.u1i(progs.tonemap_grade, "u_has_cine_grade", 1);
                gl.u1i(progs.tonemap_grade, "u_split_tone", i32::from(g.split_tone));
                gl.u3f(progs.tonemap_grade, "u_warm_hi", g.warm_highlights);
                gl.u3f(progs.tonemap_grade, "u_cool_sh", g.cool_shadows);
                gl.u1f(progs.tonemap_grade, "u_shadow_str", g.shadow_strength);
                gl.u1f(progs.tonemap_grade, "u_black_lift", g.black_lift);
                gl.u1f(progs.tonemap_grade, "u_contrast", g.contrast);
                gl.u1f(progs.tonemap_grade, "u_saturation", g.saturation);
            } else {
                gl.u1i(progs.tonemap_grade, "u_has_cine_grade", 0);
            }
            if let Some(vg) = film.vignette {
                gl.u1i(progs.tonemap_grade, "u_has_vignette", 1);
                gl.u3f(progs.tonemap_grade, "u_vignette", vg);
            } else {
                gl.u1i(progs.tonemap_grade, "u_has_vignette", 0);
            }
            if let Some(gr) = film.grain {
                gl.u1i(progs.tonemap_grade, "u_has_grain", 1);
                gl.u2f(progs.tonemap_grade, "u_grain", gr);
            } else {
                gl.u1i(progs.tonemap_grade, "u_has_grain", 0);
            }
            gl.u1ui(progs.tonemap_grade, "u_frame", input.frame as u32);
            gl.u2f(progs.tonemap_grade, "u_size", [w as f32, h as f32]);
            gl.u1i(progs.tonemap_grade, "u_flip_y", i32::from(!need_final_fx));
            gl.draw_arrays(GL_TRIANGLES, 0, 3);

            if need_final_fx {
                let final_prog = progs.final_fx(gl)?;
                gl.bind_framebuffer(targets.out_fbo);
                gl.draw_buffers(&[GL_COLOR_ATTACHMENT0]);
                gl.use_program(final_prog);
                gl.active_texture(0);
                gl.bind_texture(GL_TEXTURE_2D, targets.ldr_tex);
                gl.active_texture(1);
                gl.bind_texture(GL_TEXTURE_2D, rts[2]);
                gl.u1i(final_prog, "u_tex", 0);
                gl.u1i(final_prog, "u_rt2", 1);
                gl.u2f(final_prog, "u_size", [w as f32, h as f32]);
                gl.u1f(final_prog, "u_ca", film.ca.unwrap_or(0.0));
                gl.u1f(final_prog, "u_sharpen", film.sharpen.unwrap_or(0.0));
                gl.u1f(final_prog, "u_distortion", distortion);
                if let Some(fl) = input.impact_flash {
                    gl.u1i(final_prog, "u_has_flash", 1);
                    gl.u1i(final_prog, "u_flash_mode", fl.mode);
                    gl.u1f(final_prog, "u_flash_strength", fl.strength);
                    gl.u1f(final_prog, "u_flash_thresh", fl.threshold);
                    gl.u1f(final_prog, "u_flash_contrast", fl.contrast);
                    let t = fl.tint.unwrap_or([0.0; 3]);
                    gl.u4f(
                        final_prog,
                        "u_flash_tint",
                        [t[0], t[1], t[2], if fl.tint.is_some() { 1.0 } else { 0.0 }],
                    );
                    gl.u1i(final_prog, "u_flash_hero_invert", i32::from(fl.hero_invert));
                } else {
                    gl.u1i(final_prog, "u_has_flash", 0);
                }
                if let Some(swv) = input.impact_shock {
                    gl.u1i(final_prog, "u_has_shock", 1);
                    gl.u2f(final_prog, "u_shock_center_ff", swv.center_ff);
                    gl.u1f(final_prog, "u_shock_r", swv.radius);
                    gl.u1f(final_prog, "u_shock_w", swv.ring_width);
                    gl.u1f(final_prog, "u_shock_amp_px", swv.amp_px);
                    gl.u1f(final_prog, "u_shock_ca", swv.ca);
                } else {
                    gl.u1i(final_prog, "u_has_shock", 0);
                }
                gl.draw_arrays(GL_TRIANGLES, 0, 3);
            }
        }

        let is_flash = input.impact_flash.is_some();

        // 12. 3-PBO Ring Async Streaming OR Synchronous Multi-Pass Readback
        if shot.setup.stream_readback {
            let bytes = w * h * 4;
            let cur_pbo = shot.pbo_idx;
            shot.pbo_idx = (cur_pbo + 1) % 3;

            gl.bind_framebuffer(targets.out_fbo);
            gl.read_buffer(GL_COLOR_ATTACHMENT0);
            gl.bind_buffer(GL_PIXEL_PACK_BUFFER, self.pbos[cur_pbo]);
            gl.read_pixels_offset(w, h, GL_RGBA, GL_UNSIGNED_BYTE, 0);
            gl.flush();

            shot.pending.push_back((input.frame, cur_pbo, is_flash));
            let result = if shot.pending.len() >= 3
                && let Some((prev_f, prev_pbo, prev_flash)) = shot.pending.pop_front()
            {
                let mut raw = vec![0u8; bytes];
                gl.bind_buffer(GL_PIXEL_PACK_BUFFER, self.pbos[prev_pbo]);
                gl.get_buffer_sub_data(GL_PIXEL_PACK_BUFFER, 0, &mut raw);
                Some(GpuFrameOutput::from_raw_rgba(prev_f, w, h, raw, prev_flash))
            } else {
                None
            };
            gl.bind_buffer(GL_PIXEL_PACK_BUFFER, 0);
            return Ok(result);
        }

        // Synchronous readback (single still / png_seq / multi-AOV passes)
        let mut images = Vec::new();
        let mut hero_mask = Vec::new();
        let mut vfx_cover = Vec::new();
        let mut z_nonzero = Vec::new();

        if shot.setup.has_rgb {
            let mut raw = vec![0u8; w * h * 4];
            gl.bind_framebuffer(targets.out_fbo);
            gl.read_buffer(GL_COLOR_ATTACHMENT0);
            gl.read_pixels_slice(w, h, GL_RGBA, GL_UNSIGNED_BYTE, &mut raw);
            let out = unpack_readback_rgba(input.frame, w, h, &raw, is_flash);
            hero_mask = out.hero_mask;
            vfx_cover = out.vfx_cover;
            z_nonzero = out.z_nonzero;
            images.extend(out.images);
        }

        for name in &shot.setup.passes {
            if name == "rgb" {
                continue;
            }
            let mode = match name.as_str() {
                "alpha" => 0,
                "depth" => 1,
                "normal" => 2,
                "mask" => 3,
                _ => continue,
            };
            let aov_prog = progs.aov_pack(gl)?;
            gl.bind_framebuffer(targets.out_fbo);
            gl.draw_buffers(&[GL_COLOR_ATTACHMENT0]);
            gl.use_program(aov_prog);
            gl.active_texture(0);
            gl.bind_texture(GL_TEXTURE_2D, rts[0]);
            gl.active_texture(1);
            gl.bind_texture(GL_TEXTURE_2D, rts[1]);
            gl.active_texture(2);
            gl.bind_texture(GL_TEXTURE_2D, rts[4]);
            gl.u1i(aov_prog, "u_rt0", 0);
            gl.u1i(aov_prog, "u_rt1", 1);
            gl.u1i(aov_prog, "u_rt4", 2);
            gl.u1i(aov_prog, "u_mode", mode);
            gl.u2f(
                aov_prog,
                "u_range",
                [input.view.range[0] as f32, input.view.range[1] as f32],
            );
            gl.draw_arrays(GL_TRIANGLES, 0, 3);

            let mut rgb = vec![0u8; w * h * 3];
            gl.read_buffer(GL_COLOR_ATTACHMENT0);
            gl.read_pixels_slice(w, h, GL_RGB, GL_UNSIGNED_BYTE, &mut rgb);
            images.push((name.clone(), Image { w, h, rgb }));
        }

        Ok(Some(GpuFrameOutput {
            frame: input.frame,
            images,
            hero_mask,
            vfx_cover,
            z_nonzero,
            is_impact_flash: is_flash,
            raw_rgba: None,
        }))
    }
}

fn unpack_readback_rgba(
    frame: usize,
    w: usize,
    h: usize,
    raw: &[u8],
    is_impact_flash: bool,
) -> GpuFrameOutput {
    let n = w * h;
    let mut rgb = vec![0u8; n * 3];
    let mut hero_mask = vec![0u8; n];
    let mut vfx_cover = vec![0u8; n];
    let mut z_nonzero = vec![0.0f32; n];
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
        raw_rgba: None,
    }
}

struct GpuWorkerHandle {
    tx: mpsc::SyncSender<WorkerCmd>,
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
            let pbos = [gl.gen_buffer(), gl.gen_buffer(), gl.gen_buffer()];
            let mut state = WorkerState {
                gl,
                _ctx: ctx,
                progs,
                empty_vao,
                dyn_vao,
                dyn_vbo,
                dyn_ebo,
                pbos,
                pbo_bytes: 0,
                targets: None,
                cloud_noise_3d: None,
                shot: None,
                resident_meshes: ResidentGpuStore::default(),
                resident_tex: ResidentGpuStore::default(),
            };
            let _ = init_tx.send(Ok(()));

            while let Ok(cmd) = rx.recv() {
                match cmd {
                    WorkerCmd::Probe(reply) => {
                        let _ = reply.send(Ok(caps.clone()));
                    }
                    WorkerCmd::BeginShot(setup, reply) => {
                        let _ = reply.send(state.begin_shot(*setup));
                    }
                    WorkerCmd::RenderFrame(frame, reply) => {
                        let _ = reply.send(state.render_frame(*frame));
                    }
                    WorkerCmd::EndShot(reply) => {
                        let _ = reply.send(state.end_shot());
                    }
                }
            }
            let _ = state.end_shot();
            for m in state.resident_meshes.drain() {
                WorkerState::free_mesh(&state.gl, &m);
            }
            for t in state.resident_tex.drain() {
                state.gl.delete_texture(t);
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

pub(crate) fn probe() -> Result<GpuCaps, String> {
    let w = worker()?;
    let (tx, rx) = mpsc::channel();
    w.tx.send(WorkerCmd::Probe(tx))
        .map_err(|_| "GPU worker unavailable".to_string())?;
    rx.recv()
        .map_err(|_| "GPU probe response dropped".to_string())?
}

pub(crate) struct GpuSession {
    tx: mpsc::SyncSender<WorkerCmd>,
    in_flight: VecDeque<mpsc::Receiver<R<Option<GpuFrameOutput>>>>,
    active: bool,
}

impl GpuSession {
    pub(crate) fn start(setup: GpuShotSetup) -> R<Self> {
        let w = worker().map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { e.into() })?;
        let (reply_tx, reply_rx) = mpsc::channel();
        w.tx.send(WorkerCmd::BeginShot(Box::new(setup), reply_tx))
            .map_err(|_| "GPU worker channel closed")?;
        reply_rx.recv().map_err(|_| "GPU init response lost")??;
        Ok(Self {
            tx: w.tx.clone(),
            in_flight: VecDeque::new(),
            active: true,
        })
    }

    pub(crate) fn submit_frame(&mut self, frame: GpuFrameInput) -> R<Option<GpuFrameOutput>> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(WorkerCmd::RenderFrame(Box::new(frame), reply_tx))
            .map_err(|_| "GPU worker channel closed")?;
        self.in_flight.push_back(reply_rx);
        if self.in_flight.len() >= 2
            && let Some(prev_rx) = self.in_flight.pop_front()
        {
            return prev_rx.recv().map_err(|_| "GPU frame response lost")?;
        }
        Ok(None)
    }

    pub(crate) fn finish(mut self) -> R<Vec<GpuFrameOutput>> {
        self.active = false;
        let mut out = Vec::new();
        while let Some(rx) = self.in_flight.pop_front() {
            if let Some(frame_out) = rx.recv().map_err(|_| "GPU frame response lost")?? {
                out.push(frame_out);
            }
        }
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(WorkerCmd::EndShot(reply_tx))
            .map_err(|_| "GPU worker channel closed")?;
        out.extend(reply_rx.recv().map_err(|_| "GPU finish response lost")??);
        Ok(out)
    }
}

impl Drop for GpuSession {
    fn drop(&mut self) {
        if self.active {
            while let Some(rx) = self.in_flight.pop_front() {
                let _ = rx.recv();
            }
            let (reply_tx, reply_rx) = mpsc::channel();
            let _ = self.tx.send(WorkerCmd::EndShot(reply_tx));
            let _ = reply_rx.recv();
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
