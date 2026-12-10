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
pub(crate) mod resident_cache;
pub(crate) mod shader_cache;
mod shaders;
pub(crate) use shaders::{CUSTOM_FS_MAIN, CUSTOM_FS_PRELUDE};
pub(crate) mod shell;
pub(crate) mod volumetric_upscale;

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
    pub max_tex_size: usize,
}

/// The GL worker holds one active shot (`BeginShot` replaces it), so concurrent shots must not
/// share it. Held for the whole `shot` render; poison is ignored because the guard protects no data.
static GPU_LEASE: std::sync::Mutex<()> = std::sync::Mutex::new(());
pub(crate) type GpuLease = std::sync::MutexGuard<'static, ()>;

/// Runs `f` on a throwaway headless GL context with the shared fullscreen vertex shader (for `shader-check`).
pub fn with_scratch_gl<T>(f: impl FnOnce(&gl::Gl, &str) -> T) -> Result<T, String> {
    let (gl, _caps, _ctx) = backend::create_context()?;
    Ok(f(&gl, shaders::FULLSCREEN_VS))
}

pub(crate) fn lease_gpu() -> GpuLease {
    GPU_LEASE.lock().unwrap_or_else(|p| p.into_inner())
}

pub(crate) fn try_lease_gpu() -> Option<GpuLease> {
    match GPU_LEASE.try_lock() {
        Ok(g) => Some(g),
        Err(std::sync::TryLockError::Poisoned(p)) => Some(p.into_inner()),
        Err(std::sync::TryLockError::WouldBlock) => None,
    }
}

/// Waits up to `limit` for the lease; std's Mutex has no timed lock, so this polls.
pub(crate) fn lease_gpu_within(limit: std::time::Duration) -> Option<GpuLease> {
    let start = std::time::Instant::now();
    loop {
        if let Some(lease) = try_lease_gpu() {
            return Some(lease);
        }
        if start.elapsed() >= limit {
            return None;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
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
