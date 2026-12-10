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
    pub depth_mode: gl::DepthMode,
}

/// GLSL for the scene depth convention of `mode` (`Gl::depth_mode`). Every shader that writes or
/// reads the scene depth buffer includes it, core and extension passes alike:
/// - `float ff_clip_z(float cz, float near)`: perspective `gl_Position.z` for view depth `cz`
///   (`gl_Position.w = cz`); there is no far plane.
/// - `float ff_ortho_clip_z(float nz)` / `float ff_ortho_nz(float d)`: orthographic `gl_Position.z`
///   (`w = 1`) for `nz` = 0 at near .. 1 at the far span, and its inverse from window depth.
/// - `float ff_depth_encode(float vz, float near)`: window depth (`gl_FragDepth`) of view depth `vz`.
/// - `float ff_view_z(float d, float near)`: view depth of a window depth `d != FF_DEPTH_EMPTY`.
/// - `FF_DEPTH_EMPTY`: the depth clear value (no geometry).
///
/// `near` is `u_view_near` / `RenderViewUniforms::near`, already decided by `DepthMode::near`.
pub fn depth_glsl(mode: gl::DepthMode) -> &'static str {
    match mode {
        gl::DepthMode::ReversedZ => {
            "#define FF_DEPTH_EMPTY 0.0
float ff_clip_z(float cz, float near) { return near; }
float ff_ortho_clip_z(float nz) { return 1.0 - nz; }
float ff_ortho_nz(float d) { return 1.0 - d; }
float ff_depth_encode(float vz, float near) { return near / vz; }
float ff_view_z(float d, float near) { return near / d; }
"
        }
        gl::DepthMode::StandardInfinite => {
            "#define FF_DEPTH_EMPTY 1.0
float ff_clip_z(float cz, float near) { return cz * (1.0 - 0.00000048) - 2.0 * near; }
float ff_ortho_clip_z(float nz) { return nz * 2.0 - 1.0; }
float ff_ortho_nz(float d) { return d; }
float ff_depth_encode(float vz, float near) { return 1.0 - 0.00000024 - near / vz; }
float ff_view_z(float d, float near) { return near / (1.0 - 0.00000024 - d); }
"
        }
    }
}

/// `src` (first line `#version ...`) with `depth_glsl(mode)` spliced in after the version line.
pub fn with_depth_glsl(src: &str, mode: gl::DepthMode) -> String {
    let (version, body) = src.split_once('\n').unwrap_or((src, ""));
    format!("{version}\n{}{body}", depth_glsl(mode))
}

/// Render origin for a frame: the eye rounded to a 4096 m grid per axis, so GPU positions are
/// `world - origin` before the f32 cast. `|eye_i| < 2048` gives `+0.0` (bytes as without it);
/// a multiple of 4096 below 2^24 * 4096 is exact in f32.
pub(crate) fn render_origin(eye: crate::math::V) -> crate::math::V {
    const CELL: f64 = 4096.0;
    // `+ 0.0` turns the `-0.0` of a small negative eye into `+0.0`
    let snap = |x: f64| (x / CELL).round() * CELL + 0.0;
    crate::math::V(snap(eye.0), snap(eye.1), snap(eye.2))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::V;

    #[test]
    fn render_origin_is_zero_near_the_world_origin_and_a_4096_grid_beyond() {
        for eye in [V(0., 0., 0.), V(2047.9, -2047.9, 1e-9), V(-0.0, -1.0, 0.5)] {
            let o = render_origin(eye);
            for c in o.a() {
                assert_eq!(c.to_bits(), 0.0f64.to_bits(), "{eye:?} -> {o:?}");
            }
        }
        let o = render_origin(V(2e7 + 30.0, -2048.5, 1e9));
        assert_eq!(o.a(), [20_000_768.0, -4096.0, 1_000_001_536.0]);
        for c in o.a() {
            assert_eq!((c as f32) as f64, c, "origin must be exact in f32");
            assert!((c / 4096.0).fract() == 0.0);
        }
    }

    #[test]
    fn standard_depth_glsl_uses_the_cpu_epsilon() {
        let eps = gl::STANDARD_DEPTH_EPS;
        let glsl = depth_glsl(gl::DepthMode::StandardInfinite);
        assert!(glsl.contains(&format!("1.0 - {eps}")), "{glsl}");
        assert!(glsl.contains(&format!("1.0 - {} -", eps * 0.5)), "{glsl}");
    }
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
    let start = std::time::Instant::now();
    let lease = GPU_LEASE.lock().unwrap_or_else(|p| p.into_inner());
    crate::system::waited(crate::system::Wait::Gpu, start.elapsed());
    lease
}

pub(crate) fn try_lease_gpu() -> Option<GpuLease> {
    match GPU_LEASE.try_lock() {
        Ok(g) => Some(g),
        Err(std::sync::TryLockError::Poisoned(p)) => Some(p.into_inner()),
        Err(std::sync::TryLockError::WouldBlock) => None,
    }
}

/// Waits up to `limit` for the lease; std's Mutex has no timed lock, so this polls. The wait is
/// reported as `metrics.gpu_wait_s` also when it times out (the shot then falls back to CPU).
pub(crate) fn lease_gpu_within(limit: std::time::Duration) -> Option<GpuLease> {
    let start = std::time::Instant::now();
    let lease = loop {
        if let Some(lease) = try_lease_gpu() {
            break Some(lease);
        }
        if start.elapsed() >= limit {
            break None;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    crate::system::waited(crate::system::Wait::Gpu, start.elapsed());
    lease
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
