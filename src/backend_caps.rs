//! Backend capability matrix, pre-flight shot router, and execution metadata reporting.

use crate::{
    R, fail,
    gpu::{MAX_LOCAL_LIGHTS, MAX_SHADOW_LAYERS, RendererMode},
    json::*,
};

/// Logical render backend identifier reported in execution metadata.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackendId {
    Cpu,
    OpenGl,
    #[allow(dead_code)]
    PathHdr,
}

impl BackendId {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Cpu => "cpu",
            Self::OpenGl => "gpu",
            Self::PathHdr => "path",
        }
    }

    #[allow(dead_code)]
    pub const fn caps(self) -> &'static BackendCaps {
        match self {
            Self::Cpu => &CPU_CAPS,
            Self::OpenGl => &OPENGL_CAPS,
            Self::PathHdr => &PATH_HDR_CAPS,
        }
    }
}

/// Static feature and capacity table for each render backend.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BackendCaps {
    pub id: BackendId,
    pub deterministic_bit_exact: bool,
    pub supports_diag_passes: bool,
    pub supports_optics: bool,
    pub supports_custom_shader: bool,
    pub supports_dynamic_shell: bool,
    pub supports_hdri: bool,
    pub supports_planar_reflection: bool,
    pub supports_combustion: bool,
    pub supports_screen_shaders: bool,
    pub supports_point_light_glow: bool,
    pub static_scene_only: bool,
    pub max_local_lights: Option<usize>,
    pub max_shadow_layers: Option<usize>,
}

pub const CPU_CAPS: BackendCaps = BackendCaps {
    id: BackendId::Cpu,
    deterministic_bit_exact: true,
    supports_diag_passes: true,
    supports_optics: true,
    supports_custom_shader: false,
    supports_dynamic_shell: false,
    supports_hdri: false,
    supports_planar_reflection: false,
    supports_combustion: false,
    supports_screen_shaders: false,
    supports_point_light_glow: false,
    static_scene_only: false,
    max_local_lights: None,
    max_shadow_layers: None,
};

pub const OPENGL_CAPS: BackendCaps = BackendCaps {
    id: BackendId::OpenGl,
    deterministic_bit_exact: false,
    supports_diag_passes: false,
    supports_optics: false,
    supports_custom_shader: true,
    supports_dynamic_shell: true,
    supports_hdri: true,
    supports_planar_reflection: true,
    supports_combustion: true,
    supports_screen_shaders: true,
    supports_point_light_glow: true,
    static_scene_only: false,
    max_local_lights: Some(MAX_LOCAL_LIGHTS),
    max_shadow_layers: Some(MAX_SHADOW_LAYERS),
};

#[allow(dead_code)]
pub const PATH_HDR_CAPS: BackendCaps = BackendCaps {
    id: BackendId::PathHdr,
    deterministic_bit_exact: false,
    supports_diag_passes: false,
    supports_optics: false,
    supports_custom_shader: false,
    supports_dynamic_shell: false,
    supports_hdri: true,
    supports_planar_reflection: false,
    supports_combustion: false,
    supports_screen_shaders: false,
    supports_point_light_glow: false,
    static_scene_only: true,
    max_local_lights: Some(0),
    max_shadow_layers: Some(0),
};

/// Features requested by a shot that require the OpenGL backend.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GpuRequirement {
    pub needs_gpu_custom_shader: bool,
    pub has_glow: bool,
    pub has_planar_reflection: bool,
    pub has_hdri: bool,
    pub has_combustion: bool,
    pub has_screen_shaders: bool,
    pub has_dynamic_shell: bool,
}

impl GpuRequirement {
    pub fn point_glow(j: &J) -> R<bool> {
        Ok(std::iter::once(j).chain(j["light_keys"].list()?).any(|k| {
            k["point_lights"]
                .list()
                .is_ok_and(|lights| lights.iter().any(|l| l["glow"] != J::Null))
        }))
    }

    pub const fn must_gpu(self) -> bool {
        self.needs_gpu_custom_shader
            || self.has_glow
            || self.has_planar_reflection
            || self.has_hdri
            || self.has_combustion
            || self.has_screen_shaders
            || self.has_dynamic_shell
    }
}

/// Pure description of shot features needed by the pre-flight backend router.
#[derive(Clone, Copy, Debug)]
pub struct ShotFeatureProfile<'a> {
    pub zero_passes: bool,
    pub has_diag_pass: bool,
    pub has_optics: bool,
    pub local_light_misfit: Option<&'a str>,
    pub gpu_req: GpuRequirement,
    pub waits_for_gpu: bool,
    pub gpu_wait_s: u64,
}

/// How long `auto` should wait for a busy GPU lease.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GpuWait {
    None,
    Bounded(u64),
    Unlimited,
}

/// Outcome of the pure pre-flight router prior to acquiring a GPU lease.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RouteDecision {
    UseCpu { fallback: Option<String> },
    TryGpu { wait: GpuWait },
}

/// Pure pre-flight backend selection for `shot`.
pub fn route_shot_backend(
    mode: RendererMode,
    profile: &ShotFeatureProfile<'_>,
) -> R<RouteDecision> {
    let must_gpu = profile.gpu_req.must_gpu();
    if profile.zero_passes {
        Ok(RouteDecision::UseCpu { fallback: None })
    } else if let Some(reason) = profile.local_light_misfit {
        if matches!(mode, RendererMode::Gpu) || must_gpu {
            return fail(&format!(
                "{reason}. Use auto or cpu without GPU-only features to keep every local light"
            ));
        }
        Ok(RouteDecision::UseCpu {
            fallback: matches!(mode, RendererMode::Auto).then(|| reason.to_owned()),
        })
    } else if profile.has_optics && !OPENGL_CAPS.supports_optics {
        if matches!(mode, RendererMode::Gpu) || must_gpu {
            return fail(
                "material_overrides.optics requires CPU rendering. Use renderer cpu or auto without GPU-only features",
            );
        }
        Ok(RouteDecision::UseCpu {
            fallback: matches!(mode, RendererMode::Auto)
                .then(|| "material_overrides.optics requires CPU".into()),
        })
    } else if profile.has_diag_pass && !OPENGL_CAPS.supports_diag_passes {
        Ok(RouteDecision::UseCpu {
            fallback: (!matches!(mode, RendererMode::Cpu)).then(|| {
                "diagnostic passes (zebra/curvature) routed to deterministic CPU path".into()
            }),
        })
    } else {
        match mode {
            RendererMode::Cpu => Ok(RouteDecision::UseCpu { fallback: None }),
            RendererMode::Auto => {
                let wait = if must_gpu {
                    GpuWait::Unlimited
                } else if profile.waits_for_gpu {
                    GpuWait::Bounded(profile.gpu_wait_s)
                } else {
                    GpuWait::None
                };
                Ok(RouteDecision::TryGpu { wait })
            }
            RendererMode::Gpu => Ok(RouteDecision::TryGpu {
                wait: GpuWait::Unlimited,
            }),
        }
    }
}

/// Validates GPU-only features after the CPU backend has been selected.
pub fn validate_cpu_features(
    zero_passes: bool,
    gpu_req: GpuRequirement,
    fallback: &mut Option<String>,
) -> R<()> {
    if !zero_passes && gpu_req.has_dynamic_shell && !CPU_CAPS.supports_dynamic_shell {
        let msg = "dynamic shell rendering requires GPU renderer (--renderer gpu|auto)";
        *fallback = Some(match fallback.take() {
            Some(prev) => format!("{prev}; {msg}"),
            None => msg.into(),
        });
    }
    if !zero_passes && gpu_req.has_glow && !CPU_CAPS.supports_point_light_glow {
        return fail("point_lights.glow requires GPU renderer (gpu or auto)");
    }
    if !zero_passes && gpu_req.has_planar_reflection && !CPU_CAPS.supports_planar_reflection {
        return fail("planar_reflection requires GPU renderer (gpu or auto)");
    }
    if gpu_req.has_hdri && !CPU_CAPS.supports_hdri {
        return fail("hdri requires GPU renderer (gpu or auto)");
    }
    if gpu_req.needs_gpu_custom_shader && !CPU_CAPS.supports_custom_shader {
        return fail(
            "custom_shader requires GPU renderer (set renderer: \"gpu\" or \"auto\" with an OpenGL 3.3+ GPU)",
        );
    }
    if gpu_req.has_combustion && !CPU_CAPS.supports_combustion {
        return fail("vfx_combustion requires GPU renderer (gpu or auto)");
    }
    if gpu_req.has_screen_shaders && !CPU_CAPS.supports_screen_shaders {
        return fail(
            "screen_shaders requires GPU renderer (set renderer: \"gpu\" or \"auto\" with an OpenGL 3.3+ GPU)",
        );
    }
    Ok(())
}

/// Shared execution metadata emitted by render ops (`shot`, `shell`, and CPU review ops).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenderExecutionMeta {
    pub requested: RendererMode,
    pub executed: BackendId,
    pub fallback_reason: Option<String>,
    pub gpu_device: Option<String>,
    pub depth_mode: Option<&'static str>,
}

impl RenderExecutionMeta {
    #[allow(dead_code)]
    pub const fn cpu_review_meta() -> Self {
        Self {
            requested: RendererMode::Cpu,
            executed: BackendId::Cpu,
            fallback_reason: None,
            gpu_device: None,
            depth_mode: None,
        }
    }

    /// Writes `shot` backend reporting keys and records `adjusted` only when explicit `gpu` fell back.
    pub fn write_shot_fields(&self, requested_raw: Option<&str>, result: &mut J) {
        result["renderer"] = st(self.executed.as_str());
        if self.executed == BackendId::OpenGl {
            if let Some(dev) = &self.gpu_device {
                result["gpu_device"] = st(dev);
            }
            if let Some(dm) = self.depth_mode {
                result["depth_mode"] = st(dm);
            }
        }
        if let Some(reason) = &self.fallback_reason {
            result["renderer_fallback"] = st(reason);
            // `auto` (given or the default) chose; only a `gpu` request was not honoured
            if requested_raw == Some("gpu") {
                crate::system::adjusted("renderer", st("gpu"), st("cpu"), "renderer_fallback");
            }
        }
    }

    /// Writes `shell` backend reporting keys (`renderer_used`, `renderer`, optional `renderer_fallback`).
    pub fn write_shell_fields(&self, requested_raw: Option<&str>, result: &mut J) {
        let name = self.executed.as_str();
        result["renderer_used"] = st(name);
        result["renderer"] = st(name);
        if self.executed == BackendId::OpenGl {
            crate::system::mark_gpu_active();
        }
        if let Some(reason) = &self.fallback_reason {
            result["renderer_fallback"] = st(reason);
            if requested_raw == Some("gpu") {
                crate::system::adjusted("renderer", st("gpu"), st("cpu"), "renderer_fallback");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain_profile() -> ShotFeatureProfile<'static> {
        ShotFeatureProfile {
            zero_passes: false,
            has_diag_pass: false,
            has_optics: false,
            local_light_misfit: None,
            gpu_req: GpuRequirement::default(),
            waits_for_gpu: false,
            gpu_wait_s: 60,
        }
    }

    #[test]
    fn capability_matrix_matches_backend_guarantees() {
        let cpu_id = std::hint::black_box(BackendId::Cpu);
        let gl_id = std::hint::black_box(BackendId::OpenGl);
        let path_id = std::hint::black_box(BackendId::PathHdr);
        assert_eq!(cpu_id.as_str(), "cpu");
        assert_eq!(gl_id.as_str(), "gpu");
        assert_eq!(path_id.as_str(), "path");

        let cpu = cpu_id.caps();
        assert!(cpu.deterministic_bit_exact);
        assert!(cpu.supports_diag_passes && cpu.supports_optics);
        assert!(!cpu.supports_hdri && !cpu.supports_custom_shader);
        assert_eq!(cpu.max_local_lights, None);
        assert_eq!(cpu.max_shadow_layers, None);

        let gl = gl_id.caps();
        assert!(!gl.deterministic_bit_exact);
        assert!(!gl.supports_diag_passes && !gl.supports_optics);
        assert!(gl.supports_custom_shader && gl.supports_dynamic_shell);
        assert!(gl.supports_hdri && gl.supports_planar_reflection);
        assert!(gl.supports_combustion && gl.supports_screen_shaders);
        assert!(gl.supports_point_light_glow);
        assert_eq!(gl.max_local_lights, Some(MAX_LOCAL_LIGHTS));
        assert_eq!(gl.max_shadow_layers, Some(MAX_SHADOW_LAYERS));

        let path = path_id.caps();
        assert!(path.static_scene_only);
        assert!(path.supports_hdri);
        assert_eq!(path.max_local_lights, Some(0));
        assert_eq!(path.max_shadow_layers, Some(0));
    }

    #[test]
    fn route_shot_backend_enforces_diag_optics_lights_and_gpu_waits() {
        let mut p = plain_profile();
        p.zero_passes = true;
        assert_eq!(
            route_shot_backend(RendererMode::Gpu, &p).unwrap(),
            RouteDecision::UseCpu { fallback: None }
        );

        let mut p = plain_profile();
        p.has_diag_pass = true;
        assert_eq!(
            route_shot_backend(RendererMode::Cpu, &p).unwrap(),
            RouteDecision::UseCpu { fallback: None }
        );
        match route_shot_backend(RendererMode::Auto, &p).unwrap() {
            RouteDecision::UseCpu { fallback: Some(r) } => assert!(r.contains("zebra/curvature")),
            other => panic!("unexpected route: {other:?}"),
        }
        match route_shot_backend(RendererMode::Gpu, &p).unwrap() {
            RouteDecision::UseCpu { fallback: Some(r) } => assert!(r.contains("zebra/curvature")),
            other => panic!("unexpected route: {other:?}"),
        }

        let mut p = plain_profile();
        p.has_optics = true;
        assert!(route_shot_backend(RendererMode::Gpu, &p).is_err());
        match route_shot_backend(RendererMode::Auto, &p).unwrap() {
            RouteDecision::UseCpu { fallback: Some(r) } => assert!(r.contains("optics")),
            other => panic!("unexpected route: {other:?}"),
        }
        let mut p_both = p;
        p_both.gpu_req.has_hdri = true;
        assert!(route_shot_backend(RendererMode::Auto, &p_both).is_err());

        let mut p_lights = plain_profile();
        p_lights.local_light_misfit = Some("frame 0 needs 40 local lights, GPU supports 32");
        assert!(route_shot_backend(RendererMode::Gpu, &p_lights).is_err());
        assert_eq!(
            route_shot_backend(RendererMode::Auto, &p_lights).unwrap(),
            RouteDecision::UseCpu {
                fallback: Some("frame 0 needs 40 local lights, GPU supports 32".into())
            }
        );

        let mut p_wait = plain_profile();
        assert_eq!(
            route_shot_backend(RendererMode::Auto, &p_wait).unwrap(),
            RouteDecision::TryGpu {
                wait: GpuWait::None
            }
        );
        p_wait.waits_for_gpu = true;
        p_wait.gpu_wait_s = 12;
        assert_eq!(
            route_shot_backend(RendererMode::Auto, &p_wait).unwrap(),
            RouteDecision::TryGpu {
                wait: GpuWait::Bounded(12)
            }
        );
        p_wait.gpu_req.has_glow = true;
        assert_eq!(
            route_shot_backend(RendererMode::Auto, &p_wait).unwrap(),
            RouteDecision::TryGpu {
                wait: GpuWait::Unlimited
            }
        );
    }

    #[test]
    fn validate_cpu_features_preserves_error_messages_and_shell_fallback() {
        let mut fb = Some("GPU busy".into());
        let shell_req = GpuRequirement {
            has_dynamic_shell: true,
            ..GpuRequirement::default()
        };
        validate_cpu_features(false, shell_req, &mut fb).unwrap();
        assert_eq!(
            fb.as_deref(),
            Some("GPU busy; dynamic shell rendering requires GPU renderer (--renderer gpu|auto)")
        );

        let mut fb = None;
        let err = validate_cpu_features(
            false,
            GpuRequirement {
                has_glow: true,
                ..GpuRequirement::default()
            },
            &mut fb,
        )
        .unwrap_err();
        assert!(err.to_string().contains("point_lights.glow requires GPU"));

        let err = validate_cpu_features(
            false,
            GpuRequirement {
                has_screen_shaders: true,
                ..GpuRequirement::default()
            },
            &mut fb,
        )
        .unwrap_err();
        assert!(err.to_string().contains("screen_shaders requires GPU"));
    }

    #[test]
    fn execution_meta_writes_expected_shot_and_shell_fields() {
        let cpu_review = RenderExecutionMeta::cpu_review_meta();
        assert_eq!(cpu_review.executed, BackendId::Cpu);

        let gpu_meta = RenderExecutionMeta {
            requested: RendererMode::Auto,
            executed: BackendId::OpenGl,
            fallback_reason: None,
            gpu_device: Some("Test GPU (GL 3.3)".into()),
            depth_mode: Some("reversed_z"),
        };
        let mut shot_out = obj([]);
        gpu_meta.write_shot_fields(Some("auto"), &mut shot_out);
        assert_eq!(shot_out["renderer"], st("gpu"));
        assert_eq!(shot_out["gpu_device"], st("Test GPU (GL 3.3)"));
        assert_eq!(shot_out["depth_mode"], st("reversed_z"));
        assert_eq!(shot_out["renderer_fallback"], J::Null);

        let fb_meta = RenderExecutionMeta {
            requested: RendererMode::Auto,
            executed: BackendId::Cpu,
            fallback_reason: Some("no display".into()),
            gpu_device: None,
            depth_mode: None,
        };
        let mut shell_out = obj([]);
        fb_meta.write_shell_fields(Some("auto"), &mut shell_out);
        assert_eq!(shell_out["renderer_used"], st("cpu"));
        assert_eq!(shell_out["renderer"], st("cpu"));
        assert_eq!(shell_out["renderer_fallback"], st("no display"));
    }
}
