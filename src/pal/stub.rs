use super::gl::Gl;
use crate::gpu::GpuCaps;

pub(crate) struct PlatformContext;

pub(crate) fn create_context() -> Result<(Gl, GpuCaps, PlatformContext), String> {
    Err("GPU OpenGL backend is currently supported on Windows and Linux; using CPU renderer".into())
}
