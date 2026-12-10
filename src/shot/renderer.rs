use super::{
    Scene,
    output_plan::{Frames, OutputPlan},
};
use crate::{
    R, fail,
    gpu::{GpuCaps, GpuLease, RendererMode},
    json::*,
};

/// A fallback reason exists only on CPU; the GPU lease is held until the shot is done.
pub(super) enum Renderer {
    Cpu { fallback: Option<String> },
    Gpu { caps: GpuCaps, _lease: GpuLease },
}

impl Renderer {
    pub(super) fn select(j: &J, scene: &Scene, plan: &OutputPlan) -> R<Self> {
        let zero = scene.names.is_empty();
        let (sw, sh) = scene.render_size();
        let requested_renderer = j["renderer"]
            .s()
            .ok()
            .unwrap_or_else(|| crate::system::default_renderer());
        let renderer_mode = crate::gpu::parse_renderer_mode(requested_renderer)?;
        let has_diag_pass = scene.names.iter().any(|n| n == "zebra" || n == "curvature");
        let needs_gpu_custom_shader = scene.actors.iter().any(|a| {
            a.paint.as_ref().is_some_and(|p| p.has_custom_shaders())
                || a.sequence.as_ref().is_some_and(|s| {
                    s.frames
                        .iter()
                        .any(|(_, sp)| sp.as_ref().is_some_and(|p| p.has_custom_shaders()))
                })
        });
        // auto waits for a busy GPU when the scene cannot render on CPU, and for sequences and videos,
        // where the CPU fallback costs far more than the wait; a still falls back at once
        let waits_for_gpu = needs_gpu_custom_shader
            || scene.actors.iter().any(|a| a.shell_meta.is_some())
            || matches!(
                plan.frames,
                Some(Frames::Sequence { .. } | Frames::Video(_))
            );
        let cpu = |reason: String| Self::Cpu {
            fallback: Some(reason),
        };
        let mut renderer = if zero {
            Self::Cpu { fallback: None }
        } else if has_diag_pass {
            Self::Cpu {
                fallback: (!matches!(renderer_mode, RendererMode::Cpu)).then(|| {
                    "diagnostic passes (zebra/curvature) routed to deterministic CPU path".into()
                }),
            }
        } else {
            match renderer_mode {
                RendererMode::Cpu => Self::Cpu { fallback: None },
                RendererMode::Auto => {
                    let lease = if waits_for_gpu {
                        Some(crate::gpu::lease_gpu())
                    } else {
                        crate::gpu::try_lease_gpu()
                    };
                    match lease.map(|l| (l, crate::gpu::probe())) {
                        None => cpu("GPU busy with another shot".into()),
                        Some((lease, Ok(caps))) => {
                            if sw.max(sh) > caps.max_tex_size {
                                cpu(format!(
                                    "render size {sw}x{sh} exceeds GPU max texture size {}",
                                    caps.max_tex_size
                                ))
                            } else {
                                Self::Gpu {
                                    caps,
                                    _lease: lease,
                                }
                            }
                        }
                        Some((_, Err(reason))) => cpu(reason),
                    }
                }
                RendererMode::Gpu => {
                    let lease = crate::gpu::lease_gpu();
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
                    Self::Gpu {
                        caps,
                        _lease: lease,
                    }
                }
            }
        };
        match &mut renderer {
            Self::Cpu { fallback } => {
                if !zero && scene.actors.iter().any(|a| a.shell_meta.is_some()) {
                    let msg = "dynamic shell rendering requires GPU renderer (--renderer gpu|auto)";
                    *fallback = Some(match fallback.take() {
                        Some(prev) => format!("{prev}; {msg}"),
                        None => msg.into(),
                    });
                }
                if needs_gpu_custom_shader {
                    return fail(
                        "custom_shader requires GPU renderer (set renderer: \"gpu\" or \"auto\" with an OpenGL 3.3+ GPU)",
                    );
                }
            }
            Self::Gpu { .. } => crate::system::mark_gpu_active(),
        }
        Ok(renderer)
    }

    pub(super) fn is_gpu(&self) -> bool {
        matches!(self, Self::Gpu { .. })
    }
}
