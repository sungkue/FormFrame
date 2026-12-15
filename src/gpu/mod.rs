use crate::jobs::{Lane, PerLane};
use crate::{R, fail};
use std::{
    collections::VecDeque,
    sync::{Condvar, Mutex, PoisonError},
    time::{Duration, Instant},
};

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
pub(crate) use shaders::screen_lighting;
pub(crate) use shaders::{CUSTOM_FS_MAIN, CUSTOM_FS_PRELUDE, MAX_LOCAL_LIGHTS, MAX_SHADOW_LAYERS};
pub(crate) mod shell;
pub(crate) mod volumetric_upscale;
pub use pipeline::with_compute;

pub(crate) use pipeline::{
    GpuAerialFogConfig, GpuFilmConfig, GpuFluidDraw, GpuFrameInput, GpuFrameOutput, GpuGhostFrame,
    GpuGodRaysConfig, GpuImpactFlash, GpuImpactShock, GpuInstanceGroupStatic, GpuLightsConfig,
    GpuLocalLightConfig, GpuMeshFrame, GpuMeshStatic, GpuOutlineConfig, GpuSession, GpuShotSetup,
    GpuVfxQuad, VertexRows, probe,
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

    #[test]
    fn a_denied_request_cannot_release_the_current_gpu_lease() {
        let _holder = lease_gpu();
        assert!(try_lease_gpu().is_none());
        assert!(lease_gpu_within(Duration::ZERO).is_none());
        assert!(try_lease_gpu().is_none());
    }

    #[test]
    fn a_heavy_holder_lends_the_gpu_to_lights_queued_before_it_resumes() {
        let mut s = FREE;
        let queue = |s: &mut Lease, lane: Lane| {
            s.last += 1;
            s.queue.of_mut(lane).push_back(s.last);
            s.last
        };
        assert!(s.admits(Lane::Heavy, None));
        s.heavy = Some(Heavy::Active);
        let early = queue(&mut s, Lane::Light);
        // a light waits while the sequence draws, and a second heavy waits for the whole of it
        assert!(!s.admits(Lane::Light, Some(early)));
        let second = queue(&mut s, Lane::Heavy);
        assert!(!s.admits(Lane::Heavy, Some(second)));
        // between frames the light goes first
        s.heavy = Some(Heavy::Resuming { after: s.last });
        assert!(!s.resumes());
        assert!(s.admits(Lane::Light, Some(early)));
        s.queue.light.pop_front();
        s.light = true;
        let late = queue(&mut s, Lane::Light);
        assert!(
            !s.admits(Lane::Light, Some(late)),
            "one light holder at a time"
        );
        assert!(!s.resumes(), "the sequence resumes after the light holder");
        s.light = false;
        // a light that queued after the sequence asked to resume waits for its next frame
        assert!(s.resumes());
        assert!(!s.admits(Lane::Light, Some(late)));
        s.heavy = Some(Heavy::Idle);
        assert!(s.admits(Lane::Light, Some(late)));
        // a try never passes a waiter of its lane
        assert!(!s.admits(Lane::Light, None));
        s.queue.light.clear();
        assert!(s.admits(Lane::Light, None));
        assert!(
            !s.admits(Lane::Heavy, Some(second)),
            "heavy holders do not overlap"
        );
        s.heavy = None;
        assert!(s.admits(Lane::Heavy, Some(second)));
    }
}

/// Runs `f` on a throwaway headless GL context with the shared fullscreen vertex shader (for `shader-check`).
pub fn with_scratch_gl<T>(f: impl FnOnce(&gl::Gl, &str) -> T) -> Result<T, String> {
    let (gl, _caps, _ctx) = backend::create_context()?;
    Ok(f(&gl, shaders::FULLSCREEN_VS))
}

/// The GL worker holds one active shot (`BeginShot` replaces it), so shots take turns on a lease,
/// taken in the lane of the request ([`crate::jobs::current_lane`]), first come first served
/// within a lane. One light and one heavy request may hold it at once: the heavy one uses the
/// GPU only inside its `GpuSession`, and lends it to the light requests queued when it stops
/// (between two frames, see `GpuSession::submit_frame`, and outside its sessions). So a light
/// still waits about one heavy frame, never a whole sequence; a light holder never lends.
struct Lease {
    light: bool,
    heavy: Option<Heavy>,
    queue: PerLane<VecDeque<u64>>,
    /// Last waiter id; ids grow, so a lower one queued earlier.
    last: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Heavy {
    /// Preparing, reporting or between frames: a light request may use the GPU.
    Idle,
    /// Wants the GPU back once no light request holds it and those queued up to `after` are done.
    Resuming {
        after: u64,
    },
    Active,
}
impl Lease {
    /// Whether waiter `id` of `lane` may take the lease now; `None` is a try that does not queue,
    /// so it never passes a queued request.
    fn admits(&self, lane: Lane, id: Option<u64>) -> bool {
        let first = match id {
            Some(id) => self.queue.of(lane).front() == Some(&id),
            None => self.queue.of(lane).is_empty(),
        };
        first
            && match lane {
                Lane::Heavy => self.heavy.is_none(),
                Lane::Light => {
                    !self.light
                        && match self.heavy {
                            None | Some(Heavy::Idle) => true,
                            Some(Heavy::Active) => false,
                            Some(Heavy::Resuming { after }) => id.is_some_and(|id| id <= after),
                        }
                }
            }
    }
    fn resumes(&self) -> bool {
        match self.heavy {
            Some(Heavy::Resuming { after }) => {
                !self.light && self.queue.light.front().is_none_or(|&id| id > after)
            }
            _ => false,
        }
    }
}
const FREE: Lease = Lease {
    light: false,
    heavy: None,
    queue: PerLane {
        light: VecDeque::new(),
        heavy: VecDeque::new(),
    },
    last: 0,
};
static LEASE: Mutex<Lease> = Mutex::new(FREE);
static LEASE_CHANGED: Condvar = Condvar::new();
fn lease_state() -> std::sync::MutexGuard<'static, Lease> {
    // every update is a whole assignment, so a panicking holder leaves no half state
    LEASE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A request's claim on the GPU, released on drop.
pub(crate) struct GpuLease {
    lane: Lane,
}
impl GpuLease {
    /// Before GPU commands: a heavy holder waits while a light request holds the GPU and for the
    /// light requests queued now; the wait counts as `metrics.gpu_wait_s`.
    pub(crate) fn activate(&self) {
        if self.lane == Lane::Light {
            return;
        }
        let start = Instant::now();
        let mut s = lease_state();
        s.heavy = Some(Heavy::Resuming { after: s.last });
        s = LEASE_CHANGED
            .wait_while(s, |s| !s.resumes())
            .unwrap_or_else(PoisonError::into_inner);
        s.heavy = Some(Heavy::Active);
        drop(s);
        crate::system::waited(crate::system::Wait::Gpu, start.elapsed());
    }
    /// After GPU commands (between frames or at the end of a session): light requests may use the GPU.
    pub(crate) fn deactivate(&self) {
        if self.lane == Lane::Heavy {
            lease_state().heavy = Some(Heavy::Idle);
            LEASE_CHANGED.notify_all();
        }
    }
    /// A light request waits for the GPU this heavy holder uses.
    pub(crate) fn wanted(&self) -> bool {
        self.lane == Lane::Heavy && !lease_state().queue.light.is_empty()
    }
}
impl Drop for GpuLease {
    fn drop(&mut self) {
        let mut s = lease_state();
        match self.lane {
            Lane::Light => s.light = false,
            Lane::Heavy => s.heavy = None,
        }
        drop(s);
        LEASE_CHANGED.notify_all();
    }
}

enum Patience {
    /// Takes the lease only if it is free for this lane now, without queueing.
    Never,
    Within(Duration),
    Forever,
}
fn acquire(patience: Patience) -> Option<GpuLease> {
    let lane = crate::jobs::current_lane();
    let start = Instant::now();
    let mut s = lease_state();
    let queued = |s: &mut Lease| {
        s.last += 1;
        let id = s.last;
        s.queue.of_mut(lane).push_back(id);
        id
    };
    let granted = match patience {
        Patience::Never => s.admits(lane, None),
        Patience::Within(limit) => {
            let id = queued(&mut s);
            s = LEASE_CHANGED
                .wait_timeout_while(s, limit, |s| !s.admits(lane, Some(id)))
                .unwrap_or_else(PoisonError::into_inner)
                .0;
            let granted = s.admits(lane, Some(id));
            s.queue.of_mut(lane).retain(|&q| q != id);
            granted
        }
        Patience::Forever => {
            let id = queued(&mut s);
            s = LEASE_CHANGED
                .wait_while(s, |s| !s.admits(lane, Some(id)))
                .unwrap_or_else(PoisonError::into_inner);
            s.queue.of_mut(lane).retain(|&q| q != id);
            true
        }
    };
    if granted {
        match lane {
            Lane::Light => s.light = true,
            Lane::Heavy => s.heavy = Some(Heavy::Idle),
        }
    }
    drop(s);
    // leaving the queue (granted or timed out) may admit the next waiter
    LEASE_CHANGED.notify_all();
    if !matches!(patience, Patience::Never) {
        crate::system::waited(crate::system::Wait::Gpu, start.elapsed());
    }
    // A temporary guard on denial would drop the current holder's lease.
    granted.then(|| GpuLease { lane })
}

pub(crate) fn lease_gpu() -> GpuLease {
    acquire(Patience::Forever).expect("an unlimited wait ends with the lease")
}

pub(crate) fn try_lease_gpu() -> Option<GpuLease> {
    acquire(Patience::Never)
}

/// Waits up to `limit` for the lease. The wait is reported as `metrics.gpu_wait_s` also when it
/// times out (the shot then falls back to CPU).
pub(crate) fn lease_gpu_within(limit: Duration) -> Option<GpuLease> {
    acquire(Patience::Within(limit))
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
