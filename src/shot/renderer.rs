use super::{
    Lighting, Scene, Vfx, World,
    output_plan::{Frames, OutputPlan},
};
use crate::{
    R, fail,
    gpu::{GpuCaps, GpuLease, RendererMode},
    json::*,
};

/// Video shots release the lease after readback and keep the device details for reporting.
pub(super) enum Renderer {
    Cpu {
        fallback: Option<String>,
    },
    Gpu {
        caps: GpuCaps,
        lease: Option<GpuLease>,
    },
}

impl Renderer {
    pub(super) fn select(
        j: &J,
        scene: &mut Scene,
        plan: &OutputPlan,
        world: &World,
        lighting: &Lighting,
        vfx: &Vfx,
    ) -> R<Self> {
        let zero = scene.names.is_empty();
        let (sw, sh) = scene.render_size();
        let requested_renderer = j["renderer"]
            .s()
            .ok()
            .unwrap_or_else(|| crate::system::default_renderer());
        let renderer_mode = crate::gpu::parse_renderer_mode(requested_renderer)?;
        let has_diag_pass = scene.names.iter().any(|n| n == "zebra" || n == "curvature");
        // neither renderer has a custom_shader draw for instanced meshes: they keep the built-in material
        for (gi, ig) in scene.instance_groups.iter().enumerate() {
            if let Some(p) = ig.paint.as_ref().filter(|p| p.has_custom_shaders()) {
                crate::system::adjusted(
                    &format!("instances.{gi}"),
                    arr(p.custom_shaders().iter().map(|s| st(&s.source_path))),
                    J::Null,
                    "custom_shader_not_drawn_on_instances",
                );
            }
        }
        let needs_gpu_custom_shader = scene.actors.iter().any(|a| {
            a.paint.as_ref().is_some_and(|p| p.has_custom_shaders())
                || a.sequence.as_ref().is_some_and(|s| {
                    s.frames
                        .iter()
                        .any(|(_, sp)| sp.as_ref().is_some_and(|p| p.has_custom_shaders()))
                })
        });
        // auto waits without limit for a busy GPU when the scene cannot render on CPU; it waits up to
        // FORMFRAME_GPU_WAIT_S (default 60 s) for sequences, videos, 720p+ and heavy scenes, where the
        // CPU fallback costs far more than the wait; a small plain still falls back at once
        let has_glow = std::iter::once(j).chain(j["light_keys"].list()?).any(|k| {
            k["point_lights"]
                .list()
                .is_ok_and(|lights| lights.iter().any(|l| l["glow"] != J::Null))
        });
        let must_gpu = needs_gpu_custom_shader
            || has_glow
            || scene.film.planar_reflection.is_some()
            || scene.film.hdri.is_some()
            || scene.film.combustion.is_some()
            || !scene.screen.is_empty()
            || scene.actors.iter().any(|a| a.shell_meta.is_some());
        let waits_for_gpu = matches!(
            plan.frames,
            Some(Frames::Sequence { .. } | Frames::Video(_))
        ) || sw * sh >= 1280 * 720
            || scene.film.atmosphere.is_some()
            || scene.terrain_built.is_some()
            || !scene.instance_groups.is_empty()
            || j["vfx_particles"].list().is_ok_and(|l| !l.is_empty());
        let gpu_wait_s = std::env::var("FORMFRAME_GPU_WAIT_S")
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .unwrap_or(60);
        let cpu = |reason: String| Self::Cpu {
            fallback: Some(reason),
        };
        // Decide once for the shot, so light bursts never switch the renderer mid-sequence.
        let (misfit, shadow_bytes) = if zero {
            (None, 0)
        } else {
            local_light_requirements(j, scene, world, lighting, vfx)?
        };
        let mut renderer = if zero {
            Self::Cpu { fallback: None }
        } else if let Some(reason) = misfit {
            if matches!(renderer_mode, RendererMode::Gpu) || must_gpu {
                return fail(&format!(
                    "{reason}. Use auto or cpu without GPU-only features to keep every local light"
                ));
            }
            Self::Cpu {
                fallback: matches!(renderer_mode, RendererMode::Auto).then_some(reason),
            }
        } else if scene.has_optics {
            if matches!(renderer_mode, RendererMode::Gpu) || must_gpu {
                return fail(
                    "material_overrides.optics requires CPU rendering. Use renderer cpu or auto without GPU-only features",
                );
            }
            Self::Cpu {
                fallback: matches!(renderer_mode, RendererMode::Auto)
                    .then(|| "material_overrides.optics requires CPU".into()),
            }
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
                    let lease = if must_gpu {
                        Some(crate::gpu::lease_gpu())
                    } else if waits_for_gpu {
                        crate::gpu::lease_gpu_within(std::time::Duration::from_secs(gpu_wait_s))
                    } else {
                        crate::gpu::try_lease_gpu()
                    };
                    match lease.map(|l| (l, crate::gpu::probe())) {
                        None if waits_for_gpu => cpu(format!("GPU busy for {gpu_wait_s} s")),
                        None => cpu("GPU busy with another shot".into()),
                        Some((lease, Ok(caps))) => match gpu_misfit(scene, caps.max_tex_size) {
                            Some(reason) => cpu(reason),
                            None => Self::Gpu {
                                caps,
                                lease: Some(lease),
                            },
                        },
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
                    if let Some(reason) = gpu_misfit(scene, caps.max_tex_size) {
                        return fail(&reason);
                    }
                    Self::Gpu {
                        caps,
                        lease: Some(lease),
                    }
                }
            }
        };
        match &mut renderer {
            Self::Cpu { fallback } => {
                scene.budget = scene.budget.saturating_add(shadow_bytes);
                if scene.budget > scene.mem_limit {
                    return super::scene::over_budget(
                        "local shadows",
                        scene.budget,
                        scene.mem_limit,
                    );
                }
                if scene.budget.saturating_add(plan.encoder_bytes) > scene.video_limit() {
                    return super::scene::over_budget(
                        "local shadows and encoder",
                        scene.budget.saturating_add(plan.encoder_bytes),
                        scene.video_limit(),
                    );
                }
                if !zero && scene.actors.iter().any(|a| a.shell_meta.is_some()) {
                    let msg = "dynamic shell rendering requires GPU renderer (--renderer gpu|auto)";
                    *fallback = Some(match fallback.take() {
                        Some(prev) => format!("{prev}; {msg}"),
                        None => msg.into(),
                    });
                }
                if !zero && has_glow {
                    return fail("point_lights.glow requires GPU renderer (gpu or auto)");
                }
                if !zero && scene.film.planar_reflection.is_some() {
                    return fail("planar_reflection requires GPU renderer (gpu or auto)");
                }
                if scene.film.hdri.is_some() {
                    return fail("hdri requires GPU renderer (gpu or auto)");
                }
                if needs_gpu_custom_shader {
                    return fail(
                        "custom_shader requires GPU renderer (set renderer: \"gpu\" or \"auto\" with an OpenGL 3.3+ GPU)",
                    );
                }
                if scene.film.combustion.is_some() {
                    return fail("vfx_combustion requires GPU renderer (gpu or auto)");
                }
                if !scene.screen.is_empty() {
                    return fail(
                        "screen_shaders requires GPU renderer (set renderer: \"gpu\" or \"auto\" with an OpenGL 3.3+ GPU)",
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

/// GPU arrays are per frame. CPU shadow faces are f32 depth images retained for one frame.
fn local_light_requirements(
    j: &J,
    scene: &Scene,
    world: &World,
    lighting: &Lighting,
    vfx: &Vfx,
) -> R<(Option<String>, usize)> {
    use crate::gpu::{MAX_LOCAL_LIGHTS, MAX_SHADOW_LAYERS};
    let fixed = j["point_lights"].list()?.len() + j["spot_lights"].list()?.len();
    let keyed = !j["light_keys"].list()?.is_empty() || !world.world_fx.triggers.is_empty();
    let shadow_maps = scene.film.pbr && scene.names.iter().any(|n| n == "rgb");
    let mut peak_bytes = 0;
    let mut misfit = None;
    let (mut layers, mut texels) = (0usize, 0usize);
    for f in world.start..=world.end {
        let (emitters, shadowed) = vfx.effects.light_counts(f - world.start);
        let count = fixed + emitters;
        if count > MAX_LOCAL_LIGHTS && misfit.is_none() {
            misfit = Some(format!(
                "frame {f} needs {count} local lights, GPU supports {MAX_LOCAL_LIGHTS}"
            ));
        }
        if !scene.film.pbr {
            continue;
        }
        if fixed > 0 && (f == world.start || keyed) {
            layers = 0;
            texels = 0;
            for light in lighting
                .local_at(scene, world, f)?
                .iter()
                .filter(|l| l.cast_shadows())
            {
                let faces = if light.cone().is_some_and(|[_, outer]| outer >= 0.35) {
                    1
                } else {
                    6
                };
                if light.intensity() as f32 > 0. {
                    layers += faces;
                }
                texels += faces * light.shadow_size().pow(2);
            }
        }
        let needed = layers + shadowed * 6;
        if needed > MAX_SHADOW_LAYERS && misfit.is_none() {
            misfit = Some(format!(
                "frame {f} needs {needed} local shadow layers, GPU supports {MAX_SHADOW_LAYERS}"
            ));
        }
        if shadow_maps {
            peak_bytes = peak_bytes.max((texels + shadowed * 6 * 256 * 256) * size_of::<f32>());
        }
    }
    Ok((misfit, peak_bytes))
}

/// Why this GPU cannot draw the scene: the render target or a decoded model texture (its side is at
/// most texture_max) above the device texture limit. `auto` falls back to CPU on it, `gpu` fails with it.
fn gpu_misfit(scene: &Scene, max: usize) -> Option<String> {
    let (sw, sh) = scene.render_size();
    if sw.max(sh) > max {
        return Some(format!(
            "render size {sw}x{sh} exceeds GPU max texture size {max}"
        ));
    }
    let actors = scene.actors.iter().enumerate().flat_map(|(ai, a)| {
        let frames = a
            .sequence
            .iter()
            .flat_map(|s| s.frames.iter().filter_map(|(_, p)| p.as_ref()));
        a.paint
            .iter()
            .chain(frames)
            .map(move |p| (format!("actor {}", scene.labels[ai]), p))
    });
    let groups = scene
        .instance_groups
        .iter()
        .enumerate()
        .filter_map(|(gi, g)| Some((format!("instances[{gi}]"), g.paint.as_ref()?)));
    let terrain = scene
        .terrain_built
        .iter()
        .map(|t| ("terrain".to_string(), &t.paint));
    for (owner, paint) in actors.chain(groups).chain(terrain) {
        for (id, tex) in paint.image_entries() {
            let (w, h, _) = tex.dims_rgba();
            if w.max(h) > max {
                return Some(format!(
                    "texture_max: {owner} glTF images[{id}] decodes to {w}x{h} px, above this GPU's max texture size {max} px per side"
                ));
            }
        }
    }
    None
}
