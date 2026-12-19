use super::{
    Frame, Geometry, Movie, Scene, ShotStaticMap, Skin, View, build_gpu_shot_setup, camera,
    compute_actor_motion_spans, draw, frame_probe, is_camera_cut, meter, node_starts,
    output_plan::{Frames, OutputPlan},
    prepare_gpu_frame,
    renderer::Renderer,
    scene::bounds_sphere,
    sensors::Sensors,
    simulate::Vfx,
    views::{Lighting, Views},
    world::World,
};
use crate::{
    R, fail,
    gpu::GpuLease,
    image::Image,
    json::*,
    material::Materials,
    math::*,
    output::Sealed,
    render_types::{Lights, LocalLight, NEAR},
};
use std::{
    fs,
    io::Write,
    path::Path,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
};

struct FrameCtx<'a> {
    scene: &'a Scene<'a>,
    world: &'a World,
    vfx: &'a Vfx,
    cameras: &'a Views,
    lighting: &'a Lighting<'a>,
    out: &'a Path,
    ext_passes: Vec<Arc<dyn crate::ext::PreparedRenderShot>>,
    jsonl: Option<crate::Output>,
    facts: Option<crate::Output>,
    changes: std::sync::Mutex<super::facts::Changes>,
    tags: crate::screen_shader::Tags,
    first_probe: OnceLock<crate::contract_types::ProbeReport>,
    png_write_us: AtomicU64,
    volumetric_scale: f32,
    /// `readability_report: true`: the per-frame readability analysis runs only then.
    readability: bool,
    /// `instances[].cpu_max_instances` per group: how many instances the CPU path draws at most.
    cpu_instance_caps: Vec<usize>,
    cpu_instance_bytes: usize,
    /// Node offset of the `hero_actor` draws (`node_starts`).
    hero_offset: usize,
    /// `frames_report`; `write_shot` takes it to finish before publishing.
    sensors: Option<Sensors>,
    /// `auto.exposure` gain on every frame's exposure (1 without a metered change).
    exposure_gain: f64,
    balance_gain: Option<[f32; 3]>,
    implicit_meter: bool,
    gpu_profile: Option<Arc<OnceLock<J>>>,
    /// Cinematic RGB video only: when each frame reached the encoder.
    frame_done: Option<std::sync::Mutex<Vec<std::time::Instant>>>,
}

impl FrameCtx<'_> {
    // Sample after the last overlay on both renderers. PNG workers return lines in frame order.
    fn probe(
        &self,
        frame: usize,
        images: &[(String, Image)],
        mask: &[u8],
        z: &[f32],
    ) -> Option<String> {
        if frame != self.world.start && self.jsonl.is_none() {
            return None;
        }
        let (_, rgb) = images.iter().find(|(n, _)| n == "rgb")?;
        if frame == self.world.start {
            let _ = self.first_probe.set(frame_probe::report(rgb, mask, z));
        }
        self.jsonl
            .as_ref()
            .map(|_| frame_probe::metrics(frame, rgb).dump())
    }

    fn write_probe(&self, line: Option<String>) -> R<()> {
        if let (Some(out), Some(line)) = (&self.jsonl, line) {
            writeln!(&out.file, "{line}")?;
        }
        Ok(())
    }

    fn local_lights(&self, i: usize) -> R<Vec<LocalLight>> {
        // Scene keys use absolute frames, simulated emitters use the shot-relative index.
        let mut lights = self
            .lighting
            .local_at(self.scene, self.world, self.world.start + i)?;
        lights.extend(
            self.vfx
                .effects
                .lights_at(i)
                .iter()
                .map(LocalLight::emitter),
        );
        Ok(lights)
    }
}

/// The shot's prepared extension render passes and the `(name, shot field)` of each one's hook.
/// They are made before rendering so the film can settle who draws the background.
#[derive(Default)]
pub(super) struct ExtPasses {
    passes: Vec<Arc<dyn crate::ext::PreparedRenderShot>>,
    hooks: Vec<(String, String)>,
    /// The shot field of the first pass that draws the background and will run.
    pub(super) background: Option<String>,
}

impl ExtPasses {
    pub(super) fn prepare(j: &J, scene: &Scene, world: &World, renderer: &Renderer) -> R<Self> {
        let mut out = Self::default();
        if let Some(reg) = crate::ext::current() {
            for hook in reg.render_hooks() {
                let prepared = match world.physics.passes.get(hook.shot_field()) {
                    Some(pass) => Some(pass.clone()),
                    None => hook.prepare_shot(j)?.map(Arc::from),
                };
                if let Some(prepared) = prepared {
                    if hook.requires_gpu(j) && !renderer.is_gpu() && !scene.names.is_empty() {
                        return fail(&hook.gpu_required_error());
                    }
                    out.passes.push(prepared);
                    out.hooks
                        .push((hook.name().to_owned(), hook.shot_field().to_owned()));
                }
            }
        }
        // CPU passes run on the HDR frame only (`cpu_frame`); without it the core backdrop stays
        if !renderer.is_gpu() && !scene.film.pbr {
            for (_, field) in &out.hooks {
                crate::system::input_warning(format!(
                    "{field} is not drawn: CPU extension passes need the HDR film (set lighting, tonemap, exposure or a look_preset, or render on the GPU)"
                ));
            }
        } else {
            out.background = out
                .passes
                .iter()
                .zip(&out.hooks)
                .find(|(p, _)| p.draws_background())
                .map(|(_, (_, field))| field.clone());
        }
        Ok(out)
    }
}

type FramesReport = (J, Option<String>);

pub(super) struct Rendered {
    pub(super) publish_s: f64,
    pub(super) png_write_s: f64,
    pub(super) readabilities: Vec<crate::readability::FrameReadability>,
    pub(super) probe: Option<crate::contract_types::ProbeReport>,
    pub(super) volumetric_scale: f32,
    /// `(hook name, fragment)` for [`crate::ext::merge_fragment`]: pass reports and physics telemetry.
    pub(super) ext_fragments: Vec<(String, J)>,
    /// `result.frames_report` and the contact sheet path when one was written.
    pub(super) sensors: Option<FramesReport>,
    /// `result.auto.exposure` when the meter changed the exposure.
    pub(super) exposure: Option<J>,
    pub(super) exposure_gain: f64,
    /// Full UI report, including measurements collected during painting.
    pub(super) ui: Option<J>,
    /// `(pass, name, frames drawn)` of every screen pass that drew.
    pub(super) screen_rows: Vec<(usize, String, usize)>,
    pub(super) gpu_profile: Option<J>,
    /// Monotonic time each frame reached the encoder (empty unless a cinematic RGB video).
    pub(super) frame_done: Vec<std::time::Instant>,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render(
    j: &J,
    scene: &Scene,
    world: &World,
    plan: &OutputPlan,
    codec: &[&str],
    renderer: &mut Renderer,
    vfx: &Vfx,
    cameras: &Views,
    lighting: &Lighting,
    ext: ExtPasses,
    staged: Vec<Sealed>,
) -> R<Rendered> {
    let (w, h, fps) = (scene.w, scene.h, scene.fps);
    let starts = node_starts(&scene.actors);
    let hero_offset = starts[crate::readability::hero_actor(j, &scene.labels)?];
    let mut cpu_instance_caps = Vec::new();
    let mut cpu_instance_bytes = 0usize;
    let mut mask_nodes = starts[scene.actors.len()] + usize::from(scene.terrain_built.is_some());
    if !renderer.is_gpu() {
        for (group, spec) in scene.instance_groups.iter().zip(j["instances"].list()?) {
            let cap = spec["cpu_max_instances"].opt_u(group.items.len())?;
            if cap == 0 {
                return fail("instances.cpu_max_instances must be positive");
            }
            cpu_instance_caps.push(cap);
            let drawn = group.items.len().min(cap);
            mask_nodes = mask_nodes
                .saturating_add(drawn.saturating_mul(group.model.names.len()))
                .saturating_add(1);
            // CPU instances expand to geometry, transformed vertices and rasterizer data per frame.
            for mesh in &group.model.meshes {
                let bytes = size_of::<Geometry>()
                    .saturating_add(mesh.verts.len().saturating_mul(3 * size_of::<V>()))
                    .saturating_add(
                        mesh.triangles
                            .len()
                            .saturating_mul(size_of::<super::ClippedTri>()),
                    );
                cpu_instance_bytes = cpu_instance_bytes.saturating_add(drawn.saturating_mul(bytes));
            }
        }
    }
    if (scene.film.has_actor_motion_blur() || scene.film.outline.is_some()) && mask_nodes > 65534 {
        crate::system::input_warning(
            "outline and actor motion blur use 16-bit node identifiers and may merge nodes beyond 65534".into(),
        );
    }
    let instance_bytes = if renderer.is_gpu() {
        // Upload staging duplicates each transform and tint.
        scene
            .instance_groups
            .iter()
            .map(|g| g.items.len() * size_of::<[f32; 20]>())
            .sum()
    } else {
        cpu_instance_bytes
    };
    let need = scene.budget.saturating_add(instance_bytes);
    if instance_bytes > 0 && need > scene.mem_limit {
        return super::scene::over_budget(
            "instance geometry (for CPU previews set instances[].cpu_max_instances)",
            need,
            scene.mem_limit,
        );
    }
    if instance_bytes > 0 && need.saturating_add(plan.encoder_bytes) > scene.video_limit() {
        return super::scene::over_budget(
            "instance geometry and encoder",
            need.saturating_add(plan.encoder_bytes),
            scene.video_limit(),
        );
    }
    let sensors = Sensors::plan(j, scene, world, vfx, cameras, plan)?;
    let jsonl = j["probe_json"]
        .s()
        .ok()
        .map(|p| crate::Output::new(Path::new(p)))
        .transpose()?;
    // The response probe judges the first frame only: one verdict per shot keeps the response small.
    let first_probe = std::sync::OnceLock::new();
    let mut movies = vec![];
    if let Some(Frames::Video(paths)) = &plan.frames {
        for (i, p) in paths.iter().enumerate() {
            let audio_frames = (i == 0).then_some(world.end - world.start + 1);
            movies.push(Movie::open(p, j, w, h, fps, audio_frames, codec)?)
        }
    }
    if let Some(Frames::Sequence { .. }) = plan.frames {
        fs::create_dir_all(plan.out)?;
    }
    let ExtPasses {
        passes: ext_passes,
        hooks: ext_hooks,
        ..
    } = ext;
    let mut ext_fragments = world.physics.telemetry.clone();
    // full-res body, reduced-res volumetrics; omitted or "auto" halves them at 720p and above
    let volumetric_scale = resolve_volumetric_scale(&j["volumetric_scale"], w, h)?;
    let mut ctx = FrameCtx {
        scene,
        world,
        vfx,
        cameras,
        lighting,
        out: plan.out,
        ext_passes,
        jsonl,
        changes: Default::default(),
        tags: Default::default(),
        facts: j["facts_out"]
            .s()
            .ok()
            .map(|p| crate::Output::new(Path::new(p)))
            .transpose()?,
        first_probe,
        png_write_us: AtomicU64::new(0),
        volumetric_scale,
        readability: j["readability_report"] == J::Bool(true),
        cpu_instance_caps,
        cpu_instance_bytes,
        hero_offset,
        sensors,
        exposure_gain: 1.,
        balance_gain: None,
        implicit_meter: j["auto"] == J::Null,
        gpu_profile: (j["gpu_profile"] == J::Bool(true)).then(Default::default),
        frame_done: (scene.film.cinematic && scene.names.iter().any(|n| n == "rgb"))
            .then(Default::default),
    };
    let mut files = vec![];
    let mut readabilities = Vec::new();
    let mut publish_s = 0.;
    let written = write_shot(
        &mut ctx,
        plan.frames.as_ref(),
        renderer,
        &mut movies,
        staged,
        &mut files,
        &mut readabilities,
        &mut publish_s,
    );
    let (sensors, ui, exposure) = match written {
        Ok(written) => written,
        Err(e) => {
            for p in files {
                let _ = fs::remove_file(p);
            }
            if let Some(Frames::Sequence { new_dir: true }) = plan.frames {
                let _ = fs::remove_dir(plan.out);
            }
            return Err(e);
        }
    };
    for ((name, _), pass) in ext_hooks.into_iter().zip(&ctx.ext_passes) {
        if let Some(report) = pass.report() {
            ext_fragments.push((name, report));
        }
    }
    // a pass draws on every rendered frame where it has progress (GPU only: the CPU refuses screen passes)
    let screen_rows = (scene.screen.iter().enumerate())
        .filter(|_| plan.frames.is_some())
        .filter_map(|(k, (spec, window, hold, _))| {
            let drawn = (world.start..=world.end)
                .filter(|&f| {
                    crate::screen_shader::progress(*window, *hold, &spec.ease, f as f64 / fps)
                        .is_some()
                })
                .count();
            (drawn > 0).then(|| (k, spec.name.clone(), drawn))
        })
        .collect();
    Ok(Rendered {
        exposure_gain: ctx.exposure_gain,
        publish_s,
        png_write_s: ctx.png_write_us.into_inner() as f64 / 1e6,
        readabilities,
        probe: ctx.first_probe.into_inner(),
        volumetric_scale: ctx.volumetric_scale,
        ext_fragments,
        sensors,
        exposure,
        ui,
        screen_rows,
        gpu_profile: ctx.gpu_profile.and_then(|p| p.get().cloned()),
        frame_done: ctx
            .frame_done
            .and_then(|m| m.into_inner().ok())
            .unwrap_or_default(),
    })
}

/// Renders and publishes every output; returns the finished `frames_report` and sheet path, the `ui`
/// contrast measure and `result.auto.exposure`.
#[allow(clippy::too_many_arguments)]
fn write_shot(
    ctx: &mut FrameCtx,
    frames: Option<&Frames>,
    renderer: &mut Renderer,
    movies: &mut [Movie],
    staged: Vec<Sealed>,
    files: &mut Vec<std::path::PathBuf>,
    readabilities: &mut Vec<crate::readability::FrameReadability>,
    publish_s: &mut f64,
) -> R<(Option<FramesReport>, Option<J>, Option<J>)> {
    let mut pending = Vec::new();
    let mut ui = crate::ui::UiMeasure::default();
    let mut exposure = None;
    if let Some(frames) = frames {
        let lease = match renderer {
            Renderer::Gpu { lease, .. } => {
                Some(lease.as_ref().ok_or("GPU lease already released")?)
            }
            Renderer::Cpu { .. } => None,
        };
        if ctx.scene.auto.temporal
            && (lease.is_none() || !ctx.scene.render_names.iter().any(|n| n == "rgb"))
        {
            return fail("auto.exposure temporal requires a GPU shot with an rgb pass");
        }
        if let Some(cfg) = ctx.scene.auto.exposure {
            exposure = meter_exposure(ctx, frames, lease, cfg)?;
        }
        ui = match lease {
            Some(lease) => {
                let (ui, last_gain) =
                    render_gpu(ctx, frames, lease, movies, &mut pending, readabilities)?;
                if ctx.scene.auto.temporal {
                    exposure = Some(obj([
                        ("mode", st("temporal")),
                        ("last_gain", J::Num(last_gain)),
                    ]));
                }
                ui
            }
            None => render_cpu(ctx, frames, movies, &mut pending, readabilities)?,
        };
        // All GPU frames have been read back. The next shot can start while FFmpeg finishes.
        if !movies.is_empty()
            && let Renderer::Gpu { lease, .. } = renderer
        {
            drop(lease.take());
        }
    }
    let scene = ctx.scene;
    let mut ui = scene
        .ui
        .as_ref()
        .and_then(|u| crate::ui::report(Some(u), &ui, &scene.chapters, scene.w, scene.h, false));
    if let Some(mut file) = ctx.facts.take() {
        let report = ui.get_or_insert_with(|| obj([]));
        let scope = &mut report["sampling"];
        if *scope == J::Null {
            *scope = obj([]);
        }
        scope["fps"] = J::Num(scene.fps);
        scope["window"] = arr([num(ctx.world.start), num(ctx.world.end)]);
        std::mem::take(ctx.changes.get_mut().unwrap()).finish(report, scene.fps);
        ctx.tags.finish(report);
        file.file.write_all(report.dump().as_bytes())?;
        pending.push(file.seal()?);
    }
    if let Some(probe) = ctx.jsonl.take() {
        pending.push(probe.seal()?);
    }
    // the sheet publishes with the outputs, so a failed shot leaves none
    let sensors = match ctx.sensors.take() {
        Some(s) => {
            let (report, sheet) = s.finish()?;
            let sheet = sheet.map(|(path, sealed)| {
                pending.push(sealed);
                path
            });
            Some((report, sheet))
        }
        None => None,
    };
    for m in movies.iter_mut() {
        m.finish()?;
    }
    for m in movies.iter_mut() {
        let o = m.out.take().unwrap();
        let p = o.path.clone();
        o.finish()?;
        files.push(p)
    }
    let publish_start = std::time::Instant::now();
    for image in pending.into_iter().chain(staged) {
        let path = image.path.clone();
        image.publish()?;
        files.push(path);
    }
    *publish_s = publish_start.elapsed().as_secs_f64();
    Ok((sensors, ui, exposure))
}

/// Meter readings per shot at most: each one renders the meter frame at the gain so far.
const METER_PASSES: usize = 3;

/// `auto.exposure`: renders the meter frame through the frame path (no screen passes; the CPU frame
/// carries its chapters), meters the `hero_mask` pixels and multiplies `ctx.exposure_gain` by the
/// gain; again at the new gain while the median is outside the band (`METER_PASSES`), since one
/// reading stops at the meter's gain limit and reads a dark frame in coarse 8-bit steps. Returns
/// `result.auto.exposure` (`meter` = [first Y, Y predicted after the last gain]); None when the
/// first median is inside the band or nothing is pooled.
fn meter_exposure(
    ctx: &mut FrameCtx,
    frames: &Frames,
    lease: Option<&GpuLease>,
    cfg: crate::film::auto::ExposureCfg,
) -> R<Option<J>> {
    let World { start, end, .. } = *ctx.world;
    let f = cfg.meter_frame.unwrap_or(start);
    if !(start..=end).contains(&f) {
        return fail(&format!(
            "auto.exposure.meter_frame: got {f}, accepted {start}..={end} (the rendered frames)"
        ));
    }
    let i = f - start;
    let scene = ctx.scene;
    let film = &scene.film;
    let mut metered: Option<[f64; 2]> = None;
    let photo = film.pbr && !film.npr.active() && film.outline.is_none() && !film.transparent;
    let mut first = None;
    let mut last = None;
    for pass in 0..METER_PASSES {
        let (images, hero) = match lease {
            Some(lease) => {
                let (setup, static_map) = gpu_setup(ctx, frames);
                let mut session = crate::gpu::GpuSession::start(setup, lease)?;
                let (mut input, _, _) =
                    gpu_frame(ctx, i, &static_map, &dynamic_meshes(ctx), false)?;
                input.screen.clear();
                let mut outs = session.submit_frame(input)?;
                outs.extend(session.finish()?);
                let out = outs
                    .pop()
                    .ok_or("auto.exposure: the GPU returned no meter frame")?
                    .unpack(true);
                (out.images, out.hero_mask)
            }
            None => {
                let frame = cpu_frame(ctx, i)?;
                (frame.images, frame.hero_mask)
            }
        };
        let Some((_, rgb)) = images.iter().find(|(n, _)| n == "rgb") else {
            break;
        };
        let probe = photo.then(|| meter::Probe::read(rgb)).flatten();
        let mut correction = meter::meter(rgb, &hero, cfg.band, film);
        if let Some(sample) = probe {
            first.get_or_insert(sample);
            last = Some(sample);
            // The implicit photographic default meters the composition, not the
            // first actor (often a small prop). Explicit requests retain hero weighting.
            if ctx.implicit_meter {
                correction = if sample.tails[0] + sample.tails[1] >= 1. {
                    None
                } else {
                    meter::adjust(sample.median, cfg.band, film)
                };
            }
            if pass == 0 {
                if film.balance().is_none() && sample.balance != [1.; 3] {
                    ctx.balance_gain = Some(sample.balance);
                }
                if correction.is_none() && ctx.implicit_meter {
                    let gain = sample.protect(sample.median, cfg.band, film);
                    if gain != 1. {
                        correction = Some((gain, [sample.median; 2]));
                    }
                }
            }
            // Reserve the final implicit probe for a measured result.
            if ctx.implicit_meter && (pass + 1 == METER_PASSES || correction.is_none()) {
                metered = Some([first.unwrap().median, sample.median]);
                if pass == 0 && ctx.balance_gain.is_some() {
                    continue;
                }
                break;
            }
        }
        let Some((gain, [y, after])) = correction else {
            if pass == 0 && ctx.balance_gain.is_some() {
                continue;
            }
            break;
        };
        ctx.exposure_gain *= gain;
        metered = Some([metered.map_or(y, |m| m[0]), after]);
    }
    if metered.is_none() && ctx.balance_gain.is_some() {
        metered = first.zip(last).map(|(a, b)| [a.median, b.median]);
    }
    Ok(metered.map(|y| {
        let mut report = obj([
            (
                "value",
                J::Num((film.exposure * ctx.exposure_gain * 1000.).round() / 1000.),
            ),
            ("meter", nums(y)),
            ("frame", num(f)),
        ]);
        if let Some((a, b)) = first.zip(last) {
            report["black_white_before"] = nums(a.tails);
            report["black_white_last_probe"] = nums(b.tails);
        }
        if let Some(gain) = ctx.balance_gain {
            report["balance_gain"] = nums(gain.map(f64::from));
        }
        report
    }))
}

/// The shot's GPU setup and static mesh map with the values this file owns (volumetric scale, hero,
/// `frames_report` slot table).
fn gpu_setup(ctx: &FrameCtx, frames: &Frames) -> (crate::gpu::GpuShotSetup, ShotStaticMap) {
    let scene = ctx.scene;
    let (sw, sh) = scene.render_size();
    let (center, radius) = bounds_sphere(scene.lo, scene.hi);
    let (mut setup, static_map) = build_gpu_shot_setup(
        scene.w,
        scene.h,
        sw,
        sh,
        matches!(frames, Frames::Video(_)),
        matches!(frames, Frames::Sequence { .. }),
        &scene.render_names,
        &scene.film,
        ctx.lighting.style,
        &scene.actors,
        scene.terrain_built.as_ref(),
        &scene.instance_groups,
        &ctx.vfx.effects,
        center,
        radius,
        scene.lo[1],
        &ctx.ext_passes,
    );
    setup.volumetric_scale = ctx.volumetric_scale;
    if let Some(gain) = ctx.balance_gain {
        setup.film.balance = Some([[1.; 3], [1.; 3], gain]);
    }
    setup.hero_node_offset = ctx.hero_offset;
    if let Some(s) = &ctx.sensors {
        (setup.slot_ids, setup.actor_id_max) = s.slot_ids();
    }
    setup.screen_shaders = scene.screen.iter().map(|s| s.0.clone()).collect();
    if ctx.facts.is_some() {
        for spec in &mut setup.screen_shaders {
            if spec.source.contains("ff_tag") || spec.source.contains("ff_trace") {
                spec.tags = Some(ctx.tags.clone());
            }
        }
    }
    setup.screen_pictures = scene.screen_pictures.clone();
    (setup, static_map)
}

fn dynamic_meshes(ctx: &FrameCtx) -> Vec<Vec<bool>> {
    (0..ctx.scene.actors.len())
        .map(|ai| ctx.world.world_fx.dynamic(ai))
        .collect()
}

/// The GPU input of frame `start + i` (worker threads): local and effect lights, `measure` on
/// `frames_report` rows, the screen passes with progress at that output second, the meter gain.
fn gpu_frame(
    ctx: &FrameCtx,
    i: usize,
    static_map: &ShotStaticMap,
    dynamic_meshes: &[Vec<bool>],
    need_pose2d: bool,
) -> R<(crate::gpu::GpuFrameInput, Option<Image>, [Vec<usize>; 2])> {
    let FrameCtx {
        scene,
        world,
        vfx,
        cameras,
        lighting,
        ref ext_passes,
        ..
    } = *ctx;
    let Scene {
        w,
        h,
        ref film,
        ref actors,
        ref labels,
        lo,
        hi,
        fps,
        ..
    } = *scene;
    let (_, radius) = bounds_sphere(lo, hi);
    let World {
        ref clock,
        start,
        ref world_fx,
        ..
    } = *world;
    let Vfx {
        fluid: ref fluid_system,
        ref effects,
    } = *vfx;
    let views = &cameras.views;
    let f = start + i;
    let view = views[i];
    let local = ctx.local_lights(i)?;
    let is_cut = i > 0 && is_camera_cut(&views[i - 1], &views[i], radius);
    let prev_view = if i > 0 {
        (!is_cut).then(|| views[i - 1])
    } else if film.has_actor_motion_blur() && f > 0 {
        Some(view)
    } else {
        None
    };
    let actor_motions = if film.has_actor_motion_blur() {
        compute_actor_motion_spans(actors, f, start, fps, clock, is_cut)
    } else {
        Vec::new()
    };
    let t = f as f64 / fps;
    let screen = (scene.screen.iter().enumerate())
        .filter_map(|(k, (spec, window, hold, to))| {
            crate::screen_shader::progress(*window, *hold, &spec.ease, t).map(|p| (k, p, *to))
        })
        .collect();
    let (mut input, pose2d, dropped) = prepare_gpu_frame(
        f,
        i,
        start,
        fps,
        w,
        h,
        film,
        lighting.style,
        view,
        prev_view,
        actor_motions,
        local,
        actors,
        labels,
        effects,
        fluid_system,
        clock,
        static_map,
        need_pose2d,
        world_fx,
        dynamic_meshes,
        ext_passes,
        ctx.sensors.as_ref().is_some_and(|s| s.is_row(f)),
        screen,
    )?;
    input.lights.exposure *= ctx.exposure_gain as f32;
    Ok((input, pose2d, dropped))
}

/// `ui` over the delivered rgb (and alpha when the film is transparent) of output frame `f`, after
/// the chapters: one contrast measure per painted image. Empty without `ui`.
fn paint_ui(scene: &Scene, images: &mut [(String, Image)], f: usize) -> Vec<crate::ui::UiFrame> {
    if let Some(lut) = &scene.lut {
        for (_, img) in images.iter_mut().filter(|(name, _)| name == "rgb") {
            lut.apply(&mut img.rgb);
        }
    }
    let Some(ui) = &scene.ui else {
        return Vec::new();
    };
    (images.iter_mut())
        .filter(|(n, _)| n == "rgb" || (scene.film.transparent && n == "alpha"))
        .map(|(n, image)| {
            let target = if n == "alpha" {
                crate::ui::Target::Alpha
            } else {
                crate::ui::Target::Rgb
            };
            ui.paint(image, f, target)
        })
        .collect()
}

fn render_gpu(
    ctx: &FrameCtx,
    frames: &Frames,
    lease: &GpuLease,
    movies: &mut [Movie],
    pending: &mut Vec<Sealed>,
    readabilities: &mut Vec<crate::readability::FrameReadability>,
) -> R<(crate::ui::UiMeasure, f64)> {
    let FrameCtx {
        scene,
        world,
        cameras,
        readability,
        ref sensors,
        ..
    } = *ctx;
    let Scene {
        w,
        h,
        ref names,
        ref render_names,
        ref film,
        ref fp_cfg,
        ref chapters,
        fps,
        ..
    } = *scene;
    let World { start, end, .. } = *world;
    let Views {
        ref views,
        ref fp_views,
        ..
    } = *cameras;
    let count = end - start + 1;
    let (mut setup, static_map) = gpu_setup(ctx, frames);
    setup.gpu_profile = ctx.gpu_profile.clone();
    let dynamic_meshes = dynamic_meshes(ctx);
    let mut session = crate::gpu::GpuSession::start(setup, lease)?;
    let frame_workspace = 1usize;
    let completed = std::sync::Mutex::new(0usize);
    let mut ui_measure = crate::ui::UiMeasure::default();
    let temporal = scene.auto.temporal.then(|| meter::Temporal::new(film, fps));
    let mut gain = 1.0_f64;
    let mut last_gain = gain;
    let mut flush_gpu_output = |gpu_out: crate::gpu::GpuFrameOutput,
                                pose2d: Option<Image>,
                                applied: f64,
                                current: &mut f64|
     -> R<()> {
        let out_frame = gpu_out.frame;
        let gpu_out = gpu_out.unpack(out_frame == start || readability);
        if let Some(meter) = &temporal
            && !gpu_out.is_impact_flash
            && let Some((_, image)) = gpu_out.images.iter().find(|(name, _)| name == "rgb")
        {
            *current = meter.update(image, applied, *current);
        }
        let time = out_frame as f64 / fps;
        if readability && (gpu_out.is_impact_flash || !gpu_out.hero_mask.is_empty()) {
            let has_rgb_img = gpu_out
                .images
                .iter()
                .find(|(n, _)| n == "rgb")
                .map(|(_, im)| im);
            if let Some(rgb_im) = has_rgb_img {
                // readability reads the cover over the subject only, as the CPU compositor records it
                let over_subject: Vec<u8> = gpu_out
                    .vfx_cover
                    .iter()
                    .zip(&gpu_out.hero_mask)
                    .map(|(&c, &h)| if h == 1 { c } else { 0 })
                    .collect();
                readabilities.push(crate::readability::analyze_frame(
                    out_frame,
                    rgb_im,
                    &gpu_out.hero_mask,
                    &over_subject,
                    &gpu_out.z_nonzero,
                    film.backdrop_near_white(),
                    gpu_out.is_impact_flash,
                ));
            }
        }
        let mut map: std::collections::BTreeMap<String, Image> =
            gpu_out.images.into_iter().collect();
        if let Some(p2d) = pose2d {
            map.insert("pose2d".into(), p2d);
        }
        let mut ordered_imgs: Vec<(String, Image)> = render_names
            .iter()
            .filter_map(|n| map.remove(n).map(|im| (n.clone(), im)))
            .collect();
        if fp_cfg.show_gizmo
            && let Some(idx) = out_frame.checked_sub(start)
            && let Some(Some(fp_v)) = fp_views.get(idx)
            && let Some(third_v) = views.get(idx)
        {
            let ss_inv = 1.0 / film.ss.max(1) as f64;
            let out_third = View {
                focal: third_v.focal * ss_inv,
                w,
                h,
                ..*third_v
            };
            for (name, image) in &mut ordered_imgs {
                if name == "rgb" {
                    camera::draw_fp_camera_gizmo(
                        image,
                        out_third,
                        *fp_v,
                        fp_cfg.gizmo_frustum_len,
                        fp_cfg.gizmo_gaze_len,
                    );
                }
            }
        }
        if !chapters.is_empty() {
            for (name, image) in &mut ordered_imgs {
                if name == "rgb" || (film.transparent && name == "alpha") {
                    for chapter in chapters {
                        chapter.paint(image, time, name == "alpha");
                    }
                }
            }
        }
        for u in paint_ui(scene, &mut ordered_imgs, out_frame) {
            ui_measure.add(u);
        }
        let alpha = if film.transparent {
            ordered_imgs
                .iter()
                .find(|(n, _)| n == "alpha")
                .map(|(_, im)| im)
        } else {
            None
        };
        ctx.write_probe(ctx.probe(
            out_frame,
            &ordered_imgs,
            &gpu_out.hero_mask,
            &gpu_out.z_nonzero,
        ))?;
        if let (Some(s), Some((_, image))) =
            (sensors, ordered_imgs.iter().find(|(n, _)| n == "rgb"))
        {
            // one count per emitter drawn up to the largest; the report reads one per emitter row
            let mut frags = gpu_out.emitter_frags;
            if s.is_row(out_frame) {
                frags.resize(s.source_count(), 0);
            }
            // no actor slots: no GPU shader writes the slot bits (pipeline.rs slot_ids reach none), so the
            // pixel columns stay unmeasured rather than read as 0
            s.record(out_frame, image, &[], &frags, &gpu_out.vfx_cover)?;
        }
        deliver_frame(
            ctx,
            frames,
            out_frame,
            &ordered_imgs,
            alpha,
            movies,
            pending,
        )?;
        let mut done = completed.lock().unwrap();
        *done += 1;
        crate::system::progress(*done, count);
        Ok(())
    };
    let need_pose2d = names.iter().any(|n| n == "pose2d");
    let mut queued_pose2d: std::collections::VecDeque<(Option<Image>, f64)> =
        std::collections::VecDeque::new();
    // start frames of the flashes / shockwaves the GPU skipped on a frame where a later one was active
    let mut impacts_dropped: [std::collections::BTreeSet<usize>; 2] = Default::default();
    crate::parallel::ordered(
        count,
        frame_workspace,
        |i| gpu_frame(ctx, i, &static_map, &dynamic_meshes, need_pose2d),
        |_index, (mut gpu_in, pose2d, dropped)| {
            crate::system::check_canceled()?;
            for (all, frame_dropped) in impacts_dropped.iter_mut().zip(dropped) {
                all.extend(frame_dropped);
            }
            // GPU readback can lag the submitted frame. Undo the gain that was
            // actually used for each reading, not the gain for the next frame.
            last_gain = gain;
            gpu_in.lights.exposure *= gain as f32;
            queued_pose2d.push_back((pose2d, gain));
            for gpu_out in session.submit_frame(gpu_in)? {
                let (p2d, applied) = queued_pose2d
                    .pop_front()
                    .ok_or("GPU readback without input frame")?;
                flush_gpu_output(gpu_out, p2d, applied, &mut gain)?;
            }
            Ok(())
        },
    )?;
    while let Some(ready) = session.next_submitted()? {
        let (p2d, applied) = queued_pose2d
            .pop_front()
            .ok_or("GPU readback without input frame")?;
        flush_gpu_output(ready, p2d, applied, &mut gain)?;
    }
    // every frame is delivered: this only tears the shot down
    session.finish()?;
    let whys = ["gpu_one_flash_per_frame", "gpu_one_shockwave_per_frame"];
    for (all, why) in impacts_dropped.iter().zip(whys) {
        if !all.is_empty() {
            let start_frames = all.iter().map(|&sf| sf as f64);
            crate::system::adjusted("impact_frames", nums(start_frames), J::Null, why);
        }
    }
    Ok((ui_measure, last_gain))
}

fn render_cpu(
    ctx: &FrameCtx,
    frames: &Frames,
    movies: &mut [Movie],
    pending: &mut Vec<Sealed>,
    readabilities: &mut Vec<crate::readability::FrameReadability>,
) -> R<crate::ui::UiMeasure> {
    let FrameCtx {
        scene,
        world,
        ref cpu_instance_caps,
        ref sensors,
        ..
    } = *ctx;
    let mut ui_measure = crate::ui::UiMeasure::default();
    let Scene {
        w,
        h,
        ref render_names,
        ref film,
        ref actors,
        ref instance_groups,
        ..
    } = *scene;
    for (gi, (ig, &cap)) in instance_groups.iter().zip(cpu_instance_caps).enumerate() {
        let drawn = ig.items.len().min(cap);
        if drawn < ig.items.len() {
            crate::system::adjusted(
                &format!("instances.{gi}"),
                num(ig.items.len()),
                num(drawn),
                "cpu_instance_cap",
            );
        }
    }
    let World { start, end, .. } = *world;
    let count = end - start + 1;
    let frame_workspace = (ctx.cpu_instance_bytes
        + film.working_bytes(w, h, render_names)
        + scene.ui.as_ref().map_or(0, crate::ui::Ui::working_bytes)
        + actors
            .iter()
            .map(|a| {
                a.model
                    .meshes
                    .iter()
                    .map(|m| m.verts.len() * 96)
                    .sum::<usize>()
            })
            .sum::<usize>())
    .max(1);
    if matches!(frames, Frames::Sequence { .. }) && ctx.facts.is_none() {
        let completed = std::sync::Mutex::new(0);
        for (handles, vr, ui, line) in crate::parallel::collect(count, frame_workspace, |i| {
            let mut rendered = cpu_frame(ctx, i)?;
            let ui = paint_ui(scene, &mut rendered.images, start + i);
            let vr = rendered.readability;
            let line = ctx.probe(
                start + i,
                &rendered.images,
                &rendered.hero_mask,
                &rendered.z,
            );
            let images = rendered.images;
            let alpha = images
                .iter()
                .find(|(n, _)| film.transparent && n == "alpha")
                .map(|(_, img)| img);
            if let (Some(s), Some((_, image))) = (sensors, images.iter().find(|(n, _)| n == "rgb"))
            {
                s.record(start + i, image, &rendered.actor_slot, &rendered.frags, &[])?;
            }
            let handles = seq_pngs(ctx, start + i, &images, alpha)?;
            let mut done = completed.lock().unwrap();
            *done += 1;
            crate::system::progress(*done, count);
            Ok((handles, vr, ui, line))
        })? {
            ctx.write_probe(line)?;
            pending.extend(handles);
            if let Some(vr) = vr {
                readabilities.push(vr);
            }
            for u in ui {
                ui_measure.add(u);
            }
        }
    } else {
        crate::parallel::ordered(
            count,
            frame_workspace,
            |i| {
                let mut frame = cpu_frame(ctx, i)?;
                let ui = paint_ui(scene, &mut frame.images, start + i);
                Ok((frame, ui))
            },
            |index, (frame, ui)| {
                crate::system::check_canceled()?;
                for u in ui {
                    ui_measure.add(u);
                }
                if let Some(vr) = frame.readability {
                    readabilities.push(vr);
                }
                let alpha = if film.transparent {
                    Some(&frame.images.iter().find(|(n, _)| n == "alpha").unwrap().1)
                } else {
                    None
                };
                ctx.write_probe(ctx.probe(
                    start + index,
                    &frame.images,
                    &frame.hero_mask,
                    &frame.z,
                ))?;
                if let (Some(s), Some((_, image))) =
                    (sensors, frame.images.iter().find(|(n, _)| n == "rgb"))
                {
                    s.record(start + index, image, &frame.actor_slot, &frame.frags, &[])?;
                }
                deliver_frame(
                    ctx,
                    frames,
                    start + index,
                    &frame.images,
                    alpha,
                    movies,
                    pending,
                )?;
                crate::system::progress(index + 1, count);
                Ok(())
            },
        )?;
    }
    Ok(ui_measure)
}

fn deliver_frame(
    ctx: &FrameCtx,
    frames: &Frames,
    f: usize,
    images: &[(String, Image)],
    alpha: Option<&Image>,
    movies: &mut [Movie],
    pending: &mut Vec<Sealed>,
) -> R<()> {
    let passes = ctx.scene.names.len();
    if ctx.facts.is_some() {
        let (_, image) = images
            .iter()
            .find(|(n, _)| n == "rgb")
            .ok_or("facts_out requires RGB")?;
        ctx.changes.lock().unwrap().push(f, &image.rgb);
    }
    match frames {
        Frames::Sequence { .. } => pending.extend(seq_pngs(ctx, f, images, alpha)?),
        Frames::Video(_) => {
            for (i, (_, image)) in images.iter().take(passes).enumerate() {
                movies[i].write(&image.rgb)?
            }
            // completion = read back (GPU included), painted and handed to the encoder, in frame order
            if let Some(done) = &ctx.frame_done {
                done.lock().unwrap().push(std::time::Instant::now());
            }
        }
        Frames::Stills(paths) => {
            let mut still_passes = Vec::new();
            for (i, (name, image)) in images.iter().take(passes).enumerate() {
                let output = image.staged(&paths[i], alpha.filter(|_| name == "rgb"))?;
                if passes > 1 {
                    still_passes.push(output);
                } else {
                    pending.push(output.seal()?);
                }
            }
            // Issue independent durability barriers together after writing every AOV.
            if !still_passes.is_empty() {
                std::thread::scope(|scope| -> R<()> {
                    let flushes = still_passes
                        .into_iter()
                        .map(|out| scope.spawn(move || out.seal()))
                        .collect::<Vec<_>>();
                    for flush in flushes {
                        pending.push(flush.join().map_err(|_| "PNG flush worker panicked")??);
                    }
                    Ok(())
                })?;
            }
        }
    }
    Ok(())
}

fn seq_pngs(
    ctx: &FrameCtx,
    f: usize,
    images: &[(String, Image)],
    alpha: Option<&Image>,
) -> R<Vec<Sealed>> {
    let begin = std::time::Instant::now();
    let mut handles = Vec::new();
    for (name, image) in images.iter().take(ctx.scene.names.len()) {
        let p = ctx.out.join(format!("{name}_{f:04}.png"));
        handles.push(
            image
                .staged(&p, alpha.filter(|_| name == "rgb"))?
                .seal_buffered()?,
        );
    }
    ctx.png_write_us
        .fetch_add(begin.elapsed().as_micros() as u64, Ordering::Relaxed);
    Ok(handles)
}

fn cpu_frame(ctx: &FrameCtx, i: usize) -> R<Frame> {
    let FrameCtx {
        scene,
        world,
        vfx,
        cameras,
        lighting,
        ref ext_passes,
        ..
    } = *ctx;
    let Scene {
        w,
        h,
        ref names,
        ref render_names,
        ref film,
        ref actors,
        ref fp_cfg,
        ref chapters,
        ref labels,
        ref terrain_built,
        ref instance_groups,
        lo,
        hi,
        fps,
        ..
    } = *scene;
    let (sw, sh) = scene.render_size();
    let (center, radius) = bounds_sphere(lo, hi);
    let World {
        ref clock,
        start,
        ref world_fx,
        ..
    } = *world;
    let Vfx {
        fluid: ref fluid_system,
        ref effects,
    } = *vfx;
    let Views {
        ref views,
        ref fp_views,
        ..
    } = *cameras;
    let style = lighting.style;
    let f = start + i;
    let time = f as f64 / fps;
    let mut view = views[i];
    // the GPU scales the same rig's exposure (`gpu_frame`); the CPU reads it from the view's rig
    if ctx.exposure_gain != 1. {
        let rig = view
            .lights
            .unwrap_or_else(|| Lights::preset(style, film.exposure, view.basis(), film.pbr));
        view.lights = Some(Lights {
            exposure: rig.exposure * ctx.exposure_gain,
            ..rig
        });
    }
    let mut frame = Frame::new(render_names, sw, sh, film);
    frame.hero_offset = ctx.hero_offset;
    let row = ctx.sensors.as_ref().filter(|s| s.is_row(f));
    if let Some(s) = row {
        frame.actor_slot = vec![0; sw * sh];
        frame.frags = vec![0; s.source_count()];
    }
    frame.prepare_environment(view, style, film, time as f32);
    frame.local = ctx.local_lights(i)?;
    let sim_t = clock.at(time);
    // extension passes see every actor's placement, and PreOpaque runs before the actor loop
    let poses: Vec<_> = actors
        .iter()
        .map(|a| a.timeline.at(&a.model, sim_t))
        .collect();
    let ext_actors: Vec<(&str, M)> = labels
        .iter()
        .zip(&poses)
        .map(|(l, (_, place))| (l.as_str(), *place))
        .collect();
    let sample = crate::ext::FrameSample {
        frame: f,
        time_s: sim_t,
        eye: view.eye,
        actors: &ext_actors,
    };
    let run_cpu_ext = |stage: crate::ext::RenderStage, frame: &mut Frame| -> R<()> {
        if ext_passes.is_empty() || frame.hdr.is_empty() {
            return Ok(());
        }
        let rig = view
            .lights
            .unwrap_or_else(|| Lights::preset(style, film.exposure, view.basis(), film.pbr));
        let ext_view = crate::ext::RenderViewUniforms {
            // the GPU path's frame time (`vfx_t`), so both renderers hand passes the same clock
            time: clock.world_at(time) as f32,
            frame: f,
            width: sw,
            height: sh,
            focal: view.focal as f32,
            near: view.near.max(NEAR) as f32,
            far: view.range[1] as f32,
            eye: view.eye.a(),
            view_right: view.right.a().map(|v| v as f32),
            view_up: view.up.a().map(|v| v as f32),
            view_back: view.back.a().map(|v| v as f32),
            key_dir: rig.dir[0].a().map(|v| v as f32),
            key_color: rig.color[0].a().map(|v| v as f32),
            key_intensity: rig.intensity[0] as f32,
            exposure: rig.exposure as f32,
        };
        for p in ext_passes {
            if p.stage() == stage {
                let mut ctx = crate::ext::CpuRenderContext {
                    view: &ext_view,
                    width: sw,
                    height: sh,
                    rgb_linear: &mut frame.hdr,
                    depth: &mut frame.z,
                };
                p.render_cpu(&sample, &mut ctx)?;
            }
        }
        Ok(())
    };
    run_cpu_ext(crate::ext::RenderStage::PreOpaque, &mut frame)?;
    // An extension background keeps its depth for the z-test; the film sees what it painted as sky.
    let background_z = matches!(
        film.background_source,
        crate::film::BackgroundSource::Extension(_)
    )
    .then(|| frame.z.clone());
    let mut geometry = vec![];
    let mut node_offset = 0;
    // The mesh and its material keys both follow the actor clock, including hitstops.
    let key_frame = crate::keys::frame(sim_t, fps);
    // Keys patch the paint this frame draws: the mesh_sequence frame's when the actor has one.
    let frame_paints: Vec<Option<Materials>> = actors
        .iter()
        .enumerate()
        .map(|(ai, a)| {
            let drawn = match &a.sequence {
                Some(seq) => seq
                    .resolve_index(key_frame, fps)
                    .and_then(|sf| seq.frames[sf].1.as_ref()),
                None => a.paint.as_ref(),
            };
            world_fx.paint(ai, f, key_frame, drawn)
        })
        .collect();
    for (ai, (a, (mut world, place))) in actors.iter().zip(poses).enumerate() {
        let state = a.apply_snapshot(i, &mut world, place);
        if names.iter().any(|n| n != "pose2d") {
            if let Some(ref seq) = a.sequence {
                if let Some(sf) = seq.resolve_index(key_frame, fps) {
                    let (ref sm, ref sp) = seq.frames[sf];
                    let sworld = sm.world(&sm.rest);
                    let diag = (!frame.diag_curv.is_empty())
                        .then(|| crate::mesh_qa::vertex_curvature_markers(sm, &sworld, 35.0));
                    for (mid, mesh) in sm.meshes.iter().enumerate() {
                        let mat_mod = a.mat_keys.evaluate(mid, key_frame);
                        if !mat_mod.visible {
                            continue;
                        }
                        let Skin { positions, normals } =
                            Skin::placed(sm, mid, &sworld, place, |n| view.normal(n))?;
                        geometry.push(Geometry {
                            mesh,
                            filtered_tris: None,
                            paint: frame_paints[ai].as_ref().or(sp.as_ref()),
                            mat_mod,
                            tint: None,
                            positions: positions.into(),
                            normals,
                            diag_curv: diag
                                .as_ref()
                                .map(|(c, _)| std::borrow::Cow::Owned(c[mid].clone())),
                            diag_razor: diag
                                .as_ref()
                                .map(|(_, r)| std::borrow::Cow::Owned(r[mid].clone())),
                            mid,
                            offset: node_offset,
                            slot: 0,
                            winding: place.winding() * mesh.winding(&sworld),
                            is_env: false,
                            cast_shadows: true,
                        });
                    }
                }
            } else {
                let diag = (!frame.diag_curv.is_empty())
                    .then(|| crate::mesh_qa::vertex_curvature_markers(&a.model, &world, 35.0));
                for (mid, mesh) in a.model.meshes.iter().enumerate() {
                    let Some((mat_mod, Skin { positions, normals })) =
                        a.drawn_mesh(mid, key_frame, &world, place, state, |n| view.normal(n))?
                    else {
                        continue;
                    };
                    let filtered_tris = a.fp_filtered_tris.get(mid).and_then(|o| o.as_deref());
                    geometry.push(Geometry {
                        mesh,
                        filtered_tris,
                        paint: frame_paints[ai].as_ref().or(a.paint.as_ref()),
                        mat_mod,
                        tint: None,
                        positions: positions.into(),
                        normals,
                        diag_curv: diag
                            .as_ref()
                            .map(|(c, _)| std::borrow::Cow::Owned(c[mid].clone())),
                        diag_razor: diag
                            .as_ref()
                            .map(|(_, r)| std::borrow::Cow::Owned(r[mid].clone())),
                        mid,
                        offset: node_offset,
                        slot: 0,
                        winding: place.winding() * mesh.winding(&world),
                        is_env: false,
                        cast_shadows: true,
                    });
                }
            }
        }
        frame.pose(a, &world, place, view);
        node_offset += a.model.names.len()
    }
    if names.iter().any(|n| n != "pose2d") {
        let p_node_offset = node_offset.max(1);
        for inst in effects.mesh_instances(i) {
            let (ref pm, ref pp) = effects.particle_models()[inst.model_idx];
            let pworld = pm.world(&pm.rest);
            let mat_mod = crate::material::FrameMatMod {
                visible: true,
                opacity: inst.opacity,
                color: Some(inst.color),
                unlit: Some(inst.unlit),
                ..Default::default()
            };
            for (mid, mesh) in pm.meshes.iter().enumerate() {
                let Skin { positions, normals } =
                    Skin::placed(pm, mid, &pworld, inst.transform, |n| view.normal(n))?;
                geometry.push(Geometry {
                    mesh,
                    filtered_tris: None,
                    paint: pp.as_ref(),
                    mat_mod: mat_mod.clone(),
                    tint: None,
                    positions: positions.into(),
                    normals,
                    diag_curv: None,
                    diag_razor: None,
                    mid,
                    offset: p_node_offset,
                    slot: 0,
                    winding: inst.transform.winding() * mesh.winding(&pworld),
                    is_env: false,
                    cast_shadows: true,
                });
            }
        }
    }
    if let Some(tb) = terrain_built {
        let tm = &tb.model.meshes[0];
        let normals = tm.normals.iter().map(|&n| view.normal(n)).collect();
        geometry.push(Geometry {
            mesh: tm,
            filtered_tris: None,
            paint: Some(&tb.paint),
            mat_mod: crate::material::FrameMatMod::default(),
            tint: None,
            positions: std::borrow::Cow::Borrowed(&tm.verts),
            normals,
            diag_curv: None,
            diag_razor: None,
            mid: 0,
            offset: node_offset,
            slot: 0,
            winding: 1.0,
            is_env: true,
            cast_shadows: true,
        });
        node_offset += 1;
    }
    push_instances(
        instance_groups,
        &ctx.cpu_instance_caps,
        view,
        &mut node_offset,
        &mut geometry,
    )?;
    if let Some(s) = row {
        for g in &mut geometry {
            g.slot = s.slot_of_offset(g.offset);
        }
    }
    if !geometry.is_empty() {
        draw(
            &mut frame, &geometry, view, style, film, center, radius, lo[1],
        )
    } else if film.floor {
        // A model-free effects shot still has a light receiver, with no mesh shadow casters.
        let ground = film.floor_y.unwrap_or(lo[1]);
        frame.floor(view, style, center, radius, ground, None, film);
    }
    if names.iter().any(|n| n != "pose2d") {
        for layer in &fluid_system.layers {
            if let Some(Some(snap)) = layer.frames.get(i) {
                frame.draw_fluid_sheet(layer, snap, view);
            }
        }
    }
    frame.draw_ghost_trails(actors, effects, view, f, start, fps, clock)?;
    let vfx_t = clock.world_at(time);
    effects.draw(
        i,
        vfx_t,
        view.right,
        view.up,
        |pt| view.px_world(pt),
        |quad, sprite| frame.effect_quad(quad, sprite, view),
    );
    let is_cut = i > 0 && is_camera_cut(&views[i - 1], &views[i], radius);
    let prev_view = if i > 0 {
        (!is_cut).then(|| views[i - 1])
    } else if film.has_actor_motion_blur() && f > 0 {
        Some(view)
    } else {
        None
    };
    if film.has_actor_motion_blur() {
        frame.actor_motions = compute_actor_motion_spans(actors, f, start, fps, clock, is_cut);
    }
    run_cpu_ext(crate::ext::RenderStage::PostVfx, &mut frame)?;
    if let Some(bz) = background_z {
        for (z, b) in frame.z.iter_mut().zip(bz) {
            if *z == b {
                *z = 0.;
            }
        }
    }
    // as on the GPU: depth that no geometry draw slotted (the floor) is opaque non-actor
    for (slot, &z) in frame.actor_slot.iter_mut().zip(&frame.z) {
        if *slot == 0 && z != 0. {
            *slot = 30;
        }
    }
    frame.resolve(
        film,
        view,
        prev_view,
        f,
        time as f32,
        &geometry,
        style,
        &effects.impacts,
        ctx.readability,
    );
    if let Some(gain) = ctx.balance_gain
        && let Some((_, image)) = frame.images.iter_mut().find(|(n, _)| n == "rgb")
    {
        meter::Probe::apply_cpu(gain, image);
    }
    if fp_cfg.show_gizmo
        && let Some(Some(fp_v)) = fp_views.get(i)
    {
        let ss_inv = 1.0 / film.ss.max(1) as f64;
        let out_third = View {
            focal: view.focal * ss_inv,
            w,
            h,
            ..view
        };
        for (name, image) in &mut frame.images {
            if name == "rgb" {
                camera::draw_fp_camera_gizmo(
                    image,
                    out_third,
                    *fp_v,
                    fp_cfg.gizmo_frustum_len,
                    fp_cfg.gizmo_gaze_len,
                );
            }
        }
    }
    if !chapters.is_empty() {
        for (name, image) in &mut frame.images {
            if name == "rgb" || (film.transparent && name == "alpha") {
                for chapter in chapters {
                    chapter.paint(image, time, name == "alpha");
                }
            }
        }
    }
    Ok(frame)
}

/// The instances of a group the CPU path draws: every `len / cap`-th one, at most `cap` (`instances[].cpu_max_instances`).
fn cpu_instances(
    items: &[crate::environment::InstanceItem],
    cap: usize,
) -> impl Iterator<Item = &crate::environment::InstanceItem> {
    items.iter().step_by((items.len() / cap).max(1)).take(cap)
}

fn push_instances<'g>(
    instance_groups: &'g [crate::environment::InstanceGroupBuilt],
    caps: &[usize],
    view: View,
    node_offset: &mut usize,
    geometry: &mut Vec<Geometry<'g>>,
) -> R<()> {
    for (ig, &cap) in instance_groups.iter().zip(caps) {
        let pworld = ig.model.world(&ig.model.rest);
        let rest_meshes = ig
            .model
            .meshes
            .iter()
            .enumerate()
            .map(|(mid, m)| Ok((Skin::get(&ig.model, mid, &pworld)?, m.winding(&pworld))))
            .collect::<R<Vec<_>>>()?;
        let node_count = ig.model.names.len();
        for (ii, item) in cpu_instances(&ig.items, cap).enumerate() {
            if ii % 256 == 0 {
                crate::tick()?;
            }
            let m = &item.mat;
            let tint = item.tint_seed;
            let has_tint = (tint[0] - 1.0).abs() > 1e-4
                || (tint[1] - 1.0).abs() > 1e-4
                || (tint[2] - 1.0).abs() > 1e-4;
            let m_cof = [
                [
                    (m[5] * m[10] - m[9] * m[6]) as f64,
                    (m[6] * m[8] - m[4] * m[10]) as f64,
                    (m[4] * m[9] - m[5] * m[8]) as f64,
                ],
                [
                    (m[9] * m[2] - m[1] * m[10]) as f64,
                    (m[10] * m[0] - m[8] * m[2]) as f64,
                    (m[8] * m[1] - m[9] * m[0]) as f64,
                ],
                [
                    (m[1] * m[6] - m[5] * m[2]) as f64,
                    (m[2] * m[4] - m[6] * m[0]) as f64,
                    (m[0] * m[5] - m[1] * m[4]) as f64,
                ],
            ];
            let det_pos = f64::from(m[0]) * m_cof[0][0]
                + f64::from(m[1]) * m_cof[0][1]
                + f64::from(m[2]) * m_cof[0][2];
            let w_sign = if det_pos < 0.0 { -1.0 } else { 1.0 };
            for (mid, mesh) in ig.model.meshes.iter().enumerate() {
                let (ref skin, mw) = rest_meshes[mid];
                let positions: Vec<V> = skin
                    .positions
                    .iter()
                    .map(|p| {
                        V(
                            f64::from(m[0]) * p.0
                                + f64::from(m[4]) * p.1
                                + f64::from(m[8]) * p.2
                                + f64::from(m[12]),
                            f64::from(m[1]) * p.0
                                + f64::from(m[5]) * p.1
                                + f64::from(m[9]) * p.2
                                + f64::from(m[13]),
                            f64::from(m[2]) * p.0
                                + f64::from(m[6]) * p.1
                                + f64::from(m[10]) * p.2
                                + f64::from(m[14]),
                        )
                    })
                    .collect();
                let normals: Vec<V> = skin
                    .normals
                    .iter()
                    .map(|n| {
                        let wn = (V(
                            m_cof[0][0] * n.0 + m_cof[1][0] * n.1 + m_cof[2][0] * n.2,
                            m_cof[0][1] * n.0 + m_cof[1][1] * n.1 + m_cof[2][1] * n.2,
                            m_cof[0][2] * n.0 + m_cof[1][2] * n.1 + m_cof[2][2] * n.2,
                        ) * w_sign)
                            .unit();
                        view.normal(wn)
                    })
                    .collect();
                geometry.push(Geometry {
                    mesh,
                    filtered_tris: None,
                    paint: ig.paint.as_ref(),
                    mat_mod: crate::material::FrameMatMod::default(),
                    tint: has_tint.then_some([tint[0], tint[1], tint[2]]),
                    positions: positions.into(),
                    normals,
                    diag_curv: None,
                    diag_razor: None,
                    mid,
                    offset: *node_offset + ii * node_count + 1,
                    slot: 0,
                    winding: w_sign * mw,
                    is_env: true,
                    cast_shadows: ig.cast_shadows,
                });
            }
        }
        *node_offset += ig.items.len().min(cap) * node_count + 1;
    }
    Ok(())
}

pub(super) fn resolve_volumetric_scale(v: &J, w: usize, h: usize) -> R<f32> {
    match v {
        J::Null => Ok(1.0),
        val if val.s().ok() == Some("auto") => Ok(if w.saturating_mul(h) >= 1280 * 720 {
            0.5
        } else {
            1.0
        }),
        val => match val.f()? {
            s if (0.25..=1.0).contains(&s) => Ok(s as f32),
            _ => fail("volumetric_scale must be in 0.25..=1.0 or \"auto\""),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::resolve_volumetric_scale;
    use crate::json::{J, parse};

    #[test]
    fn volumetric_scale_preserves_native_resolution_unless_requested() {
        assert_eq!(resolve_volumetric_scale(&J::Null, 640, 272).unwrap(), 1.0);
        assert_eq!(resolve_volumetric_scale(&J::Null, 1600, 682).unwrap(), 1.0);
        assert_eq!(resolve_volumetric_scale(&J::Null, 7680, 4320).unwrap(), 1.0);
        assert_eq!(
            resolve_volumetric_scale(&parse(br#""auto""#).unwrap(), 1600, 682).unwrap(),
            0.5
        );
        assert_eq!(
            resolve_volumetric_scale(&parse(br#""auto""#).unwrap(), 640, 272).unwrap(),
            1.0
        );
        assert_eq!(
            resolve_volumetric_scale(&parse(br#""auto""#).unwrap(), 1280, 720).unwrap(),
            0.5
        );
        assert_eq!(
            resolve_volumetric_scale(&parse(b"1.0").unwrap(), 1600, 682).unwrap(),
            1.0
        );
    }
}
