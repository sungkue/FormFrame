use super::{
    Frame, Geometry, Movie, Scene, View, build_gpu_shot_setup, camera, compute_actor_motion_spans,
    draw, frame_probe, is_camera_cut, node_starts,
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
    image::Image,
    json::*,
    material::Materials,
    math::*,
    output::Sealed,
    render_types::{Lights, NEAR},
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
    jsonl: Option<frame_probe::FrameProbe>,
    first_probe: OnceLock<crate::contract_types::ProbeReport>,
    png_write_us: AtomicU64,
    volumetric_scale: f32,
    /// `readability_report: true`: the per-frame readability analysis runs only then.
    readability: bool,
    /// `instances[].cpu_max_instances` per group: how many instances the CPU path draws at most.
    cpu_instance_caps: Vec<usize>,
    /// Node offset of the `hero_actor` draws (`node_starts`).
    hero_offset: usize,
    /// `frames_report`; `write_shot` takes it to finish before publishing.
    sensors: Option<Sensors>,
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
    pub(super) fn prepare(j: &J, scene: &Scene, renderer: &Renderer) -> R<Self> {
        let mut out = Self::default();
        if let Some(reg) = crate::ext::current() {
            for hook in reg.render_hooks() {
                if let Some(prepared) = hook.prepare_shot(j)? {
                    if hook.requires_gpu(j) && !renderer.is_gpu() && !scene.names.is_empty() {
                        return fail(&hook.gpu_required_error());
                    }
                    out.passes.push(Arc::from(prepared));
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

pub(super) struct Rendered {
    pub(super) publish_s: f64,
    pub(super) png_write_s: f64,
    pub(super) readabilities: Vec<crate::readability::FrameReadability>,
    pub(super) probe: Option<crate::contract_types::ProbeReport>,
    pub(super) volumetric_scale: f32,
    /// `(hook name, fragment)` for [`crate::ext::merge_fragment`]: pass reports and physics telemetry.
    pub(super) ext_fragments: Vec<(String, J)>,
    /// `result.frames_report` and the contact sheet path when one was written.
    pub(super) sensors: Option<(J, Option<String>)>,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render(
    j: &J,
    scene: &Scene,
    world: &World,
    plan: &OutputPlan,
    codec: &[&str],
    renderer: &Renderer,
    vfx: &Vfx,
    cameras: &Views,
    lighting: &Lighting,
    ext: ExtPasses,
    staged: Vec<Sealed>,
) -> R<Rendered> {
    let (w, h, fps) = (scene.w, scene.h, scene.fps);
    let hero_offset = node_starts(&scene.actors)[crate::readability::hero_actor(j, &scene.labels)?];
    let sensors = Sensors::plan(j, scene, world, vfx, cameras, plan)?;
    let jsonl = j["probe_json"]
        .s()
        .ok()
        .map(frame_probe::FrameProbe::open)
        .transpose()?;
    // The response probe judges the first frame only: one verdict per shot keeps the response small.
    let first_probe = std::sync::OnceLock::new();
    let mut movies = vec![];
    if let Some(Frames::Video(paths)) = &plan.frames {
        for (i, p) in paths.iter().enumerate() {
            movies.push(Movie::open(p, j, w, h, fps, i == 0, codec)?)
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
    let mut ext_fragments = Vec::new();
    if let Some(reg) = crate::ext::current() {
        let physics: Vec<_> = reg
            .physics_hooks()
            .iter()
            .filter(|h| h.shot_field().is_none_or(|f| j[f] != J::Null))
            .cloned()
            .collect();
        ext_fragments = step_physics(j, scene, world, &physics)?;
    }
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
        first_probe,
        png_write_us: AtomicU64::new(0),
        volumetric_scale,
        readability: j["readability_report"] == J::Bool(true),
        cpu_instance_caps: j["instances"]
            .list()?
            .iter()
            .map(|g| g["cpu_max_instances"].opt_u(256))
            .collect::<R<_>>()?,
        hero_offset,
        sensors,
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
    let sensors = match written {
        Ok(sensors) => sensors,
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
    Ok(Rendered {
        publish_s,
        png_write_s: ctx.png_write_us.into_inner() as f64 / 1e6,
        readabilities,
        probe: ctx.first_probe.into_inner(),
        volumetric_scale: ctx.volumetric_scale,
        ext_fragments,
        sensors,
    })
}

/// Steps the physics hooks once per shot frame in time order, before either renderer runs, and
/// returns each hook's telemetry as `(name, {"telemetry":{<name>:[{"frame","data"}]}})`.
fn step_physics(
    j: &J,
    scene: &Scene,
    world: &World,
    hooks: &[Arc<dyn crate::ext::PhysicsStepHook>],
) -> R<Vec<(String, J)>> {
    if hooks.is_empty() {
        return Ok(Vec::new());
    }
    let mut telemetry = vec![J::Null; hooks.len()];
    let fps = scene.fps;
    let no_verts: Vec<V> = Vec::new();
    for f in world.start..=world.end {
        crate::system::check_canceled()?;
        let time = world.clock.at(f as f64 / fps);
        let sample = crate::ext::PhysicsFrameSample {
            frame: f,
            time_s: time,
            dt_s: time - world.clock.at((f as f64 - 1.0) / fps),
            substep_hz: fps,
        };
        let actors: Vec<_> = scene
            .actors
            .iter()
            .zip(&scene.labels)
            .map(|(a, label)| crate::ext::PhysicsActorState {
                label,
                world_verts: &no_verts,
                rest_verts: &no_verts,
                root_transform: a.timeline.at(&a.model, time).1,
            })
            .collect();
        for (hook, frames) in hooks.iter().zip(&mut telemetry) {
            if let Some(data) = hook.step(j, &sample, &actors)?.telemetry {
                frames.push(obj([("frame", num(f)), ("data", data)]))?;
            }
        }
    }
    Ok(hooks
        .iter()
        .zip(telemetry)
        .filter(|(_, frames)| *frames != J::Null)
        .map(|(h, frames)| {
            let name = h.name();
            (name.to_owned(), obj([("telemetry", obj([(name, frames)]))]))
        })
        .collect())
}

/// Renders and publishes every output; returns the finished `frames_report` and sheet path.
#[allow(clippy::too_many_arguments)]
fn write_shot(
    ctx: &mut FrameCtx,
    frames: Option<&Frames>,
    renderer: &Renderer,
    movies: &mut [Movie],
    staged: Vec<Sealed>,
    files: &mut Vec<std::path::PathBuf>,
    readabilities: &mut Vec<crate::readability::FrameReadability>,
    publish_s: &mut f64,
) -> R<Option<(J, Option<String>)>> {
    let mut pending = Vec::new();
    if let Some(frames) = frames {
        match renderer {
            Renderer::Gpu { lease, .. } => {
                render_gpu(ctx, frames, lease, movies, &mut pending, readabilities)?
            }
            Renderer::Cpu { .. } => render_cpu(ctx, frames, movies, &mut pending, readabilities)?,
        }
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
        drop(m.child.stdin.take());
        if !m.child.wait()?.success() {
            // a stale cached hardware encoder must not fail every later run
            crate::render_types::invalidate_encoder_cache();
            return fail(
                "shot encoding failed; check codec and audio availability (encoder cache cleared, retry re-probes)",
            );
        }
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
    Ok(sensors)
}

fn render_gpu(
    ctx: &FrameCtx,
    frames: &Frames,
    lease: &crate::gpu::GpuLease,
    movies: &mut [Movie],
    pending: &mut Vec<Sealed>,
    readabilities: &mut Vec<crate::readability::FrameReadability>,
) -> R<()> {
    let FrameCtx {
        scene,
        world,
        vfx,
        cameras,
        lighting,
        ref ext_passes,
        ref jsonl,
        ref first_probe,
        volumetric_scale,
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
        end,
        ref world_fx,
        ..
    } = *world;
    let has_ramp = clock.has_speed_ramp();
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
    let count = end - start + 1;
    let (mut setup, static_map) = build_gpu_shot_setup(
        w,
        h,
        sw,
        sh,
        matches!(frames, Frames::Video(_)),
        matches!(frames, Frames::Sequence { .. }),
        &render_names,
        &film,
        style,
        &actors,
        terrain_built.as_ref(),
        &instance_groups,
        &effects,
        center,
        radius,
        lo[1],
        &ext_passes,
    );
    setup.volumetric_scale = volumetric_scale;
    setup.hero_node_offset = ctx.hero_offset;
    let dynamic_meshes: Vec<Vec<bool>> = (0..actors.len()).map(|ai| world_fx.dynamic(ai)).collect();
    let mut session = crate::gpu::GpuSession::start(setup, lease)?;
    let frame_workspace = 1usize;
    let completed = std::sync::Mutex::new(0usize);
    let mut flush_gpu_output =
        |gpu_out: crate::gpu::GpuFrameOutput, pose2d: Option<Image>| -> R<()> {
            let gpu_out = gpu_out.unpack();
            let out_frame = gpu_out.frame;
            let time = out_frame as f64 / fps;
            if readability && (gpu_out.is_impact_flash || !gpu_out.hero_mask.is_empty()) {
                let has_rgb_img = gpu_out
                    .images
                    .iter()
                    .find(|(n, _)| n == "rgb")
                    .map(|(_, im)| im);
                if let Some(rgb_im) = has_rgb_img {
                    readabilities.push(crate::readability::analyze_frame(
                        out_frame,
                        rgb_im,
                        &gpu_out.hero_mask,
                        &gpu_out.vfx_cover,
                        &gpu_out.z_nonzero,
                        film.backdrop_near_white(),
                        gpu_out.is_impact_flash,
                    ));
                }
            }
            if out_frame == start
                && let Some((_, rgb_im)) = gpu_out.images.iter().find(|(n, _)| n == "rgb")
            {
                let _ = first_probe.set(frame_probe::report(
                    rgb_im,
                    &gpu_out.hero_mask,
                    &gpu_out.z_nonzero,
                ));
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
            let alpha = if film.transparent {
                ordered_imgs
                    .iter()
                    .find(|(n, _)| n == "alpha")
                    .map(|(_, im)| im)
            } else {
                None
            };
            if let (Some(pr), Some((_, image))) =
                (&jsonl, ordered_imgs.iter().find(|(n, _)| n == "rgb"))
            {
                pr.record(out_frame, image)?;
            }
            if let (Some(s), Some((_, image))) =
                (sensors, ordered_imgs.iter().find(|(n, _)| n == "rgb"))
            {
                s.record(out_frame, image, &[], &[])?;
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
    let mut queued_pose2d: std::collections::VecDeque<Option<Image>> =
        std::collections::VecDeque::new();
    // start frames of the flashes / shockwaves the GPU skipped on a frame where a later one was active
    let mut impacts_dropped: [std::collections::BTreeSet<usize>; 2] = Default::default();
    crate::parallel::ordered(
        count,
        frame_workspace,
        |i| {
            let f = start + i;
            let view = views[i];
            let mut local = lighting.local_at(scene, world, f)?;
            local.extend(
                effects
                    .lights_at(i)
                    .iter()
                    .map(crate::render_types::LocalLight::emitter),
            );
            let is_cut = i > 0 && is_camera_cut(&views[i - 1], &views[i], radius);
            let prev_view = if i > 0 {
                (!is_cut).then(|| views[i - 1])
            } else if film.has_actor_motion_blur() && f > 0 {
                Some(view)
            } else {
                None
            };
            let actor_motions = if film.has_actor_motion_blur() {
                compute_actor_motion_spans(&actors, f, start, fps, &clock, is_cut)
            } else {
                Vec::new()
            };
            prepare_gpu_frame(
                f,
                i,
                start,
                fps,
                w,
                h,
                &film,
                style,
                view,
                prev_view,
                actor_motions,
                local,
                &actors,
                &labels,
                &effects,
                &fluid_system,
                &clock,
                has_ramp,
                &static_map,
                need_pose2d,
                &world_fx,
                &dynamic_meshes,
                &ext_passes,
            )
        },
        |_index, (gpu_in, pose2d, dropped)| {
            crate::system::check_canceled()?;
            for (all, frame_dropped) in impacts_dropped.iter_mut().zip(dropped) {
                all.extend(frame_dropped);
            }
            queued_pose2d.push_back(pose2d);
            for gpu_out in session.submit_frame(gpu_in)? {
                let p2d = queued_pose2d.pop_front().unwrap_or(None);
                flush_gpu_output(gpu_out, p2d)?;
            }
            Ok(())
        },
    )?;
    for trailing in session.finish()? {
        let p2d = queued_pose2d.pop_front().unwrap_or(None);
        flush_gpu_output(trailing, p2d)?;
    }
    let whys = ["gpu_one_flash_per_frame", "gpu_one_shockwave_per_frame"];
    for (all, why) in impacts_dropped.iter().zip(whys) {
        if !all.is_empty() {
            let start_frames = all.iter().map(|&sf| sf as f64);
            crate::system::adjusted("impact_frames", nums(start_frames), J::Null, why);
        }
    }
    Ok(())
}

fn render_cpu(
    ctx: &FrameCtx,
    frames: &Frames,
    movies: &mut [Movie],
    pending: &mut Vec<Sealed>,
    readabilities: &mut Vec<crate::readability::FrameReadability>,
) -> R<()> {
    let FrameCtx {
        scene,
        world,
        ref jsonl,
        ref first_probe,
        ref cpu_instance_caps,
        ref sensors,
        ..
    } = *ctx;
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
        let drawn = cpu_instances(&ig.items, cap).count();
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
    let frame_workspace = (film.working_bytes(w, h, &render_names)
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
    if let Frames::Sequence { .. } = frames {
        let completed = std::sync::Mutex::new(0);
        for (handles, vr) in crate::parallel::collect(count, frame_workspace, |i| {
            let rendered = cpu_frame(ctx, i)?;
            let vr = rendered.readability;
            if i == 0
                && let Some((_, rgb_im)) = rendered.images.iter().find(|(n, _)| n == "rgb")
            {
                let _ = first_probe.set(frame_probe::report(
                    rgb_im,
                    &rendered.hero_mask,
                    &rendered.z,
                ));
            }
            let images = rendered.images;
            let alpha = images
                .iter()
                .find(|(n, _)| film.transparent && n == "alpha")
                .map(|(_, img)| img);
            if let (Some(pr), Some((_, image))) = (&jsonl, images.iter().find(|(n, _)| n == "rgb"))
            {
                pr.record(start + i, image)?;
            }
            if let (Some(s), Some((_, image))) = (sensors, images.iter().find(|(n, _)| n == "rgb"))
            {
                s.record(start + i, image, &rendered.actor_slot, &[])?;
            }
            let handles = seq_pngs(ctx, start + i, &images, alpha)?;
            let mut done = completed.lock().unwrap();
            *done += 1;
            crate::system::progress(*done, count);
            Ok((handles, vr))
        })? {
            pending.extend(handles);
            if let Some(vr) = vr {
                readabilities.push(vr);
            }
        }
    } else {
        crate::parallel::ordered(
            count,
            frame_workspace,
            |i| cpu_frame(ctx, i),
            |index, frame| {
                crate::system::check_canceled()?;
                if let Some(vr) = frame.readability {
                    readabilities.push(vr);
                }
                let alpha = if film.transparent {
                    Some(&frame.images.iter().find(|(n, _)| n == "alpha").unwrap().1)
                } else {
                    None
                };
                if index == 0
                    && let Some((_, rgb_im)) = frame.images.iter().find(|(n, _)| n == "rgb")
                {
                    let _ = first_probe.set(frame_probe::report(
                        rgb_im,
                        &frame.hero_mask,
                        &frame.z,
                    ));
                }
                if let (Some(pr), Some((_, image))) =
                    (&jsonl, frame.images.iter().find(|(n, _)| n == "rgb"))
                {
                    pr.record(start + index, image)?;
                }
                if let (Some(s), Some((_, image))) =
                    (sensors, frame.images.iter().find(|(n, _)| n == "rgb"))
                {
                    s.record(start + index, image, &frame.actor_slot, &[])?;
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
    Ok(())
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
    match frames {
        Frames::Sequence { .. } => pending.extend(seq_pngs(ctx, f, images, alpha)?),
        Frames::Video(_) => {
            for (i, (_, image)) in images.iter().take(passes).enumerate() {
                movies[i]
                    .child
                    .stdin
                    .as_mut()
                    .ok_or("encoder closed")?
                    .write_all(&image.rgb)?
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
    let has_ramp = clock.has_speed_ramp();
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
    let view = views[i];
    let mut frame = Frame::new(&render_names, sw, sh, &film);
    frame.hero_offset = ctx.hero_offset;
    let row = ctx.sensors.as_ref().filter(|s| s.is_row(f));
    if row.is_some() {
        frame.actor_slot = vec![0; sw * sh];
    }
    frame.prepare_environment(view, style, &film, time as f32);
    frame.local = lighting.local_at(scene, world, f)?;
    frame.local.extend(
        effects
            .lights_at(i)
            .iter()
            .map(crate::render_types::LocalLight::emitter),
    );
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
    let eval_frame = if has_ramp {
        clock.at(time) * fps
    } else {
        f as f64
    };
    // Material keys follow the actor clock (clips, beats, hitstops), in both paint and shading paths.
    let key_frame = crate::keys::frame(clock.at(time), fps);
    // Keys patch the paint this frame draws: the mesh_sequence frame's when the actor has one.
    let frame_paints: Vec<Option<Materials>> = actors
        .iter()
        .enumerate()
        .map(|(ai, a)| {
            let drawn = match &a.sequence {
                Some(seq) => seq
                    .resolve_index(eval_frame, fps)
                    .and_then(|sf| seq.frames[sf].1.as_ref()),
                None => a.paint.as_ref(),
            };
            world_fx.paint(ai, f, key_frame, drawn)
        })
        .collect();
    for (ai, (a, (mut world, place))) in actors.iter().zip(poses).enumerate() {
        let state = a.snapshots.get(i);
        if let Some(state) = state {
            a.physics.pose(state, &mut world, place);
        }
        if names.iter().any(|n| n != "pose2d") {
            if let Some(ref seq) = a.sequence {
                if let Some(sf) = seq.resolve_index(eval_frame, fps) {
                    let (ref sm, ref sp) = seq.frames[sf];
                    let sworld = sm.world(&sm.rest);
                    let diag = (!frame.diag_curv.is_empty())
                        .then(|| crate::mesh_qa::vertex_curvature_markers(sm, &sworld, 35.0));
                    for (mid, mesh) in sm.meshes.iter().enumerate() {
                        let mat_mod = a.mat_keys.evaluate(mid, key_frame);
                        if !mat_mod.visible {
                            continue;
                        }
                        let positions = mesh
                            .skin(&sworld)
                            .into_iter()
                            .map(|p| place.pt(p))
                            .collect::<Vec<_>>();
                        let normals = mesh
                            .skin_normals(&sworld)
                            .into_iter()
                            .map(|n| view.normal(place.normal(n)))
                            .collect::<Vec<_>>();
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
                        });
                    }
                }
            } else {
                let diag = (!frame.diag_curv.is_empty())
                    .then(|| crate::mesh_qa::vertex_curvature_markers(&a.model, &world, 35.0));
                for (mid, mesh) in a.model.meshes.iter().enumerate() {
                    if a.fp_hide_mesh.get(mid).copied() == Some(true) {
                        continue;
                    }
                    let mat_mod = a.mat_keys.evaluate(mid, key_frame);
                    if !mat_mod.visible {
                        continue;
                    }
                    let mut positions = mesh
                        .skin(&world)
                        .into_iter()
                        .map(|p| place.pt(p))
                        .collect::<Vec<_>>();
                    if let Some(state) = state {
                        a.physics.cloth(state, mid, &world, place, &mut positions);
                    }
                    let normals = mesh
                        .skin_normals(&world)
                        .into_iter()
                        .map(|n| view.normal(place.normal(n)))
                        .collect::<Vec<_>>();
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
                let positions = mesh
                    .skin(&pworld)
                    .into_iter()
                    .map(|p| inst.transform.pt(p))
                    .collect::<Vec<_>>();
                let normals = mesh
                    .skin_normals(&pworld)
                    .into_iter()
                    .map(|n| view.normal(inst.transform.normal(n)))
                    .collect::<Vec<_>>();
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
        });
        node_offset += 1;
    }
    push_instances(instance_groups, &ctx.cpu_instance_caps, view, &mut node_offset, &mut geometry);
    if let Some(s) = row {
        for g in &mut geometry {
            g.slot = s.slot_of_offset(g.offset);
        }
    }
    if !geometry.is_empty() {
        draw(
            &mut frame, &geometry, view, style, &film, center, radius, lo[1],
        )
    }
    if names.iter().any(|n| n != "pose2d") {
        for layer in &fluid_system.layers {
            if let Some(Some(snap)) = layer.frames.get(i) {
                frame.draw_fluid_sheet(layer, snap, view);
            }
        }
    }
    frame.draw_ghost_trails(&actors, &effects, view, f, start, fps, &clock);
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
        frame.actor_motions = compute_actor_motion_spans(&actors, f, start, fps, &clock, is_cut);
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
        &film,
        view,
        prev_view,
        f,
        time as f32,
        &geometry,
        style,
        &effects.impacts,
        ctx.readability,
    );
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
) {
    for (ig, &cap) in instance_groups.iter().zip(caps) {
        let pworld = ig.model.world(&ig.model.rest);
        let rest_meshes: Vec<(Vec<V>, Vec<V>, f64)> = ig
            .model
            .meshes
            .iter()
            .map(|m| (m.skin(&pworld), m.skin_normals(&pworld), m.winding(&pworld)))
            .collect();
        for (ii, item) in cpu_instances(&ig.items, cap).enumerate() {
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
                let (ref rverts, ref rnorms, mw) = rest_meshes[mid];
                let positions: Vec<V> = rverts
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
                let normals: Vec<V> = rnorms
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
                    offset: *node_offset + ii + 1,
                    slot: 0,
                    winding: w_sign * mw,
                    is_env: true,
                });
            }
        }
        *node_offset += ig.items.len() + 1;
    }
}

pub(super) fn resolve_volumetric_scale(v: &J, w: usize, h: usize) -> R<f32> {
    match v {
        J::Null => Ok(if w * h >= 1280 * 720 { 0.5 } else { 1.0 }),
        val if val.s().ok() == Some("auto") => Ok(if w * h >= 1280 * 720 { 0.5 } else { 1.0 }),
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
    fn volumetric_scale_defaults_to_auto_by_resolution() {
        assert_eq!(resolve_volumetric_scale(&J::Null, 640, 272).unwrap(), 1.0);
        assert_eq!(resolve_volumetric_scale(&J::Null, 1600, 682).unwrap(), 0.5);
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
