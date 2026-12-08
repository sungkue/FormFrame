use crate::{R, fail};

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
#[path = "stub.rs"]
mod backend;
#[cfg(target_os = "linux")]
#[path = "egl.rs"]
mod backend;
#[cfg(target_os = "windows")]
#[path = "wgl.rs"]
mod backend;

pub mod gl;
mod pipeline;
mod shaders;
pub(crate) mod shell;

pub(crate) use pipeline::{
    GpuAerialFogConfig, GpuFilmConfig, GpuFluidDraw, GpuFrameInput, GpuFrameOutput, GpuGhostFrame,
    GpuGodRaysConfig, GpuImpactFlash, GpuImpactShock, GpuInstanceGroupStatic, GpuLightsConfig,
    GpuLocalLightConfig, GpuMeshFrame, GpuMeshStatic, GpuOutlineConfig, GpuSession, GpuShotSetup,
    GpuVfxQuad, probe,
};

#[derive(Clone, Debug)]
pub(crate) struct GpuCaps {
    pub renderer: String,
    pub version: String,
    pub is_nvidia: bool,
    pub max_tex_size: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RendererMode {
    Cpu,
    Gpu,
    Auto,
}

pub(crate) fn parse_renderer_mode(s: &str) -> R<RendererMode> {
    match s {
        "cpu" => Ok(RendererMode::Cpu),
        "gpu" => Ok(RendererMode::Gpu),
        "auto" => Ok(RendererMode::Auto),
        other => fail(&format!(
            "unknown renderer '{other}'; expected cpu, gpu, or auto"
        )),
    }
}
