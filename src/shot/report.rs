use super::{
    Actor, Scene,
    frames::Rendered,
    output_plan::{Frames, OutputPlan},
    renderer::Renderer,
    simulate::Vfx,
    views::Views,
    world::World,
};
use crate::{R, film::Film, json::*, model::Model};

// Compact applied values share the same extrema as the named auto measurements.
fn measurement(mut values: impl Iterator<Item = f64>, source: Option<&str>) -> J {
    let Some(first) = values.next() else {
        return J::Null;
    };
    let (lo, hi) = values.fold((first, first), |(lo, hi), v| (lo.min(v), hi.max(v)));
    let Some(source) = source else {
        return if lo == hi {
            J::Num(first)
        } else {
            nums([lo, hi])
        };
    };
    let mut entry = obj([("value", J::Num(first)), ("source", st(source))]);
    if hi > lo {
        entry["range"] = nums([lo, hi]);
    }
    entry
}

pub(super) fn applied(j: &J, scene: &Scene, cameras: &Views, result: &mut J, gain: f64) {
    if j["applied"] != J::Bool(true) {
        return;
    }
    let f = &scene.film;
    let dry = j["dry_run"] == J::Bool(true);
    let rgb = !dry && scene.names.iter().any(|n| n == "rgb");
    let gpu = result["renderer"].s().ok() == Some("gpu");
    let views = &cameras.views;
    let mut a = obj([
        (
            "stage",
            st(if dry {
                "preview"
            } else if rgb {
                "rgb"
            } else {
                "non_rgb"
            }),
        ),
        ("frames", num(views.len())),
        ("pbr", J::Bool(f.pbr)),
        ("tonemap", J::Bool(f.tone)),
        ("shadow_px", num(f.shadow)),
        ("contact_shadows", J::Bool(f.contact())),
        ("floor", J::Bool(f.floor)),
        ("ssaa", num(f.ss)),
        ("bloom", J::Bool(f.bloom().is_some())),
        ("aerial_fog", J::Bool(f.aerial_fog.is_some())),
        ("god_rays", J::Bool(f.god_rays.is_some())),
        ("ao", J::Num(if f.ao { f.ao_strength() } else { 0. })),
        ("ssr", J::Num(f.ssr.unwrap_or(0.))),
        ("ssgi", J::Num(f.ssgi.unwrap_or(0.))),
        (
            "exposure",
            measurement(
                views
                    .iter()
                    .map(|v| v.lights.map_or(f.exposure, |l| l.exposure) * gain),
                None,
            ),
        ),
        ("fov_deg", measurement(views.iter().map(|v| v.fov), None)),
        ("atmosphere", J::Bool(f.atmosphere.is_some())),
        ("background", st(&f.background_source.label())),
        ("chromatic_aberration", J::Num(f.ca().unwrap_or(0.))),
        ("sharpen", J::Num(f.sharpen().unwrap_or(0.))),
        ("grain", J::Num(f.grain().map_or(0., |v| v[0] as f64))),
        ("vignette", J::Num(f.vignette().map_or(0., |v| v[0] as f64))),
        ("lens", J::Bool(f.lens.is_some())),
        ("fog", J::Bool(false)),
        ("dof", J::Bool(false)),
        ("motion_blur", J::Bool(false)),
        ("physics", J::Bool(false)),
    ]);
    if !dry {
        a["renderer"] = result["renderer"].clone();
    }
    if f.floor {
        a["floor_y"] = f.floor_y.map_or_else(|| st("geometry_min"), J::Num);
    }
    if j["physical_material"] != J::Null
        || scene
            .specs
            .iter()
            .any(|v| v["physical_material"] != J::Null)
    {
        a["material_defaults"] = arr(scene.specs.iter().map(|v| {
            if v["physical_material"] == J::Null {
                j["physical_material"].clone()
            } else {
                v["physical_material"].clone()
            }
        }));
    }
    if result["renderer_fallback"] != J::Null {
        a["fallback"] = result["renderer_fallback"].clone();
    }
    if dry && scene.auto.exposure.is_some() {
        a["metered"] = J::Bool(false);
    }
    if f.ssr.is_some() || f.ssgi.is_some() {
        a["ssr_ssgi_method"] = st("screen_space");
    }
    if let Some((_, start, end, density)) = f.fog() {
        a["fog"] = obj([
            ("start_m", J::Num(start)),
            ("end_m", J::Num(end)),
            ("density", J::Num(density)),
        ]);
    }
    if let Some((fixed, aperture)) = f.dof() {
        let thin = j["direct"]["camera"]["dof"] == J::Bool(true);
        let mut d = obj([
            (
                "method",
                st(if thin {
                    "thin_lens_screen_space"
                } else {
                    "screen_space"
                }),
            ),
            (
                "focus_m",
                measurement(views.iter().map(|v| fixed.unwrap_or(v.focus)), None),
            ),
            (
                "source",
                st(if fixed.is_some() {
                    "focus_distance"
                } else {
                    cameras.focus_source.name()
                }),
            ),
        ]);
        if thin || rgb {
            let scale = f.dof_scale(gpu);
            let radii = views.iter().map(|v| {
                scale
                    * if v.aperture > 0. {
                        v.aperture
                    } else {
                        aperture
                    }
            });
            d["uncapped_radius_at_infinity_px"] = measurement(radii, None);
            if rgb {
                d["cap_px"] = num(if f.lens.is_some_and(|l| l.edge_blur > 0.) {
                    24
                } else if scale == 8. {
                    16
                } else {
                    12
                });
            }
        } else {
            d["aperture"] = J::Num(aperture);
        }
        a["dof"] = d;
    }
    if let Some(m) = f.lens.and_then(|l| l.motion_blur) {
        a["motion_blur"] = obj([
            ("method", st("reprojection")),
            ("shutter_frames", J::Num(m.shutter as f64)),
            ("max_px", J::Num(m.max_px as f64)),
            ("samples", num(m.samples)),
            ("actor_scale", J::Num(m.actor_scale as f64)),
        ]);
        if result["auto"]["motion_blur_cut_frames"]["value"] != J::Null {
            a["motion_blur"]["cut_frames"] =
                result["auto"]["motion_blur_cut_frames"]["value"].clone();
        }
    }
    if scene.physics_facts != J::Null {
        a["physics"] = scene.physics_facts.clone();
    }
    if let Some(mut optics) = crate::material::optics_report(j) {
        if !dry {
            optics["matched"] = J::Bool(scene.has_optics);
        }
        a["optics"] = optics;
    }
    if j["wind"] != J::Null {
        a["wind"] = j["wind"].clone();
    }
    if j["shell_dynamics"] != J::Null || scene.actor_shell_cfgs.iter().any(Option::is_some) {
        a["shell_actors"] = arr(scene
            .actor_shell_cfgs
            .iter()
            .enumerate()
            .filter(|(_, c)| c.is_some_and(|cfg| cfg.enabled))
            .map(|(i, _)| num(i)));
    }
    result["applied"] = a;
}

#[allow(clippy::too_many_arguments)]
pub(super) fn report(
    j: &J,
    scene: &Scene,
    world: &World,
    plan: &OutputPlan,
    codec: &[&str],
    renderer: &Renderer,
    vfx: &Vfx,
    cameras: &Views,
    rendered: &Rendered,
    track_result: &J,
    world_result: &J,
) -> R<J> {
    let Scene {
        w,
        h,
        ref names,
        ref film,
        ref actors,
        lo,
        fps,
        flight_solve_ms,
        ..
    } = *scene;
    let World {
        ref clock,
        start,
        end,
        ..
    } = *world;
    let mut result = obj([
        ("frames", num(end - start + 1)),
        ("encoder", st(codec[0])),
        (
            "renderer",
            st(if renderer.is_gpu() { "gpu" } else { "cpu" }),
        ),
        ("width", num(w)),
        ("height", num(h)),
        ("passes", arr(names.iter().map(|n| st(n)))),
        ("background_source", st(&film.background_source.label())),
        (
            "outputs",
            match &plan.frames {
                Some(Frames::Sequence { .. }) => arr([st(&plan.out.to_string_lossy())]),
                Some(Frames::Stills(paths) | Frames::Video(paths)) => {
                    arr(paths.iter().map(|p| st(&p.to_string_lossy())))
                }
                None => arr([]),
            },
        ),
    ]);
    if let Renderer::Gpu { caps, .. } = renderer {
        result["gpu_device"] = st(&format!("{} ({})", caps.renderer, caps.version));
        result["depth_mode"] = st(caps.depth_mode.name());
    }
    if let Some(ms) = flight_solve_ms {
        result["flight_solve_ms"] = J::Num(ms);
    }
    if renderer.is_gpu() {
        // process-cumulative (a resident `serve` shows hits climbing across submits), so a metric
        let (sc, rc) = (
            crate::gpu::shader_cache::stats(),
            crate::gpu::resident_cache::stats(),
        );
        crate::system::set_gpu_cache(obj([
            ("shader_mem_hits", J::Num(sc.mem_hits as f64)),
            ("shader_disk_hits", J::Num(sc.disk_hits as f64)),
            ("shader_misses", J::Num(sc.misses as f64)),
            ("resident_hits", J::Num(rc.hits as f64)),
            ("resident_uploads", J::Num(rc.uploads as f64)),
        ]));
        result["volumetric_scale"] = J::Num(rendered.volumetric_scale as f64);
    }
    if let Renderer::Cpu {
        fallback: Some(reason),
    } = renderer
    {
        result["renderer_fallback"] = st(reason);
        // `auto` (given or the default) chose; only a `gpu` request was not honoured
        if j["renderer"].s().ok() == Some("gpu") {
            crate::system::adjusted("renderer", st("gpu"), st("cpu"), "renderer_fallback");
        }
    }
    if let Some(c) = film.combustion
        && plan.frames.is_some()
        && names.iter().any(|n| n == "rgb")
    {
        let n = c.resolution;
        result["vfx_combustion"] = obj([
            ("grid", arr([n, 2 * n, n].map(num))),
            ("steps", num(c.steps)),
            ("hz", num(60)),
        ]);
    }
    if !rendered.screen_rows.is_empty() {
        let rows = rendered
            .screen_rows
            .iter()
            .map(|(i, name, frames)| arr([num(*i), st(name), num(*frames)]));
        result["screen_shaders"] = obj([
            ("cols", arr(["i", "name", "frames"].map(st))),
            ("rows", arr(rows)),
        ]);
    }
    film.report_scene(renderer.is_gpu(), &cameras.views);
    if let Some(Frames::Sequence { .. }) = plan.frames {
        crate::system::png_times(rendered.png_write_s, rendered.publish_s);
    }
    if clock.has_speed_ramp() {
        let (min_s, max_s) = clock.scale_bounds();
        result["time_warp"] = obj([
            ("integrated_duration_s", J::Num(clock.at(end as f64 / fps))),
            ("min_scale", J::Num(min_s)),
            ("max_scale", J::Num(max_s)),
        ]);
    }
    if j["readability_report"] == J::Bool(true) && !rendered.readabilities.is_empty() {
        let mut vr = crate::readability::summarize(&rendered.readabilities);
        crate::readability::judge(&mut vr, &j["readability_thresholds"]);
        result["visual_readability"] = vr;
    }
    if rendered.probe.is_some() || j["probe_thresholds"].obj().is_ok_and(|t| !t.is_empty()) {
        let mut r = rendered.probe.clone().unwrap_or_default();
        if rendered.probe.is_some() {
            r.numbers
                .extend(subject_defocus(scene, world, cameras, renderer.is_gpu()));
        }
        crate::probe::judge(
            &mut r,
            &j["probe_thresholds"],
            &crate::contract_types::intent_allow(j),
        );
        result["probe"] = r.to_json()["probe"].clone();
    }
    let mut auto = auto(scene, cameras);
    if let Some(e) = &rendered.exposure {
        auto.get_or_insert_with(|| obj([]))["exposure"] = e.clone();
    }
    if let Some(auto) = auto {
        // a preset's motion blur is not the request's value
        if auto["motion_blur_cut_frames"] != J::Null && j["lens"]["motion_blur"] != J::Null {
            // the count is result.auto.motion_blur_cut_frames
            crate::system::adjusted(
                "lens.motion_blur",
                j["lens"]["motion_blur"].clone(),
                J::Null,
                "camera_cut",
            );
        }
        result["auto"] = auto;
    }
    if let Some(tr) = vfx.effects.trigger_summary() {
        result["vfx_triggers"] = tr;
    }
    if let Some(rows) = vfx.effects.emitter_summary(start, end, fps, clock) {
        result["vfx_emitters"] = rows;
    }
    if let Some((report, sheet)) = &rendered.sensors {
        result["frames_report"] = report.clone();
        if let Some(path) = sheet {
            result["sheet"] = st(path);
        }
    }
    if j["framing_qa"] == J::Bool(true) {
        let floor_y = if film.floor || j["floor_y"] != J::Null {
            Some(film.floor_y.unwrap_or(lo[1]))
        } else {
            None
        };
        let actor_refs: Vec<(&Model, &crate::shot_beats::Timeline)> = actors
            .iter()
            .map(|a| (a.model.as_ref(), &a.timeline))
            .collect();
        result["framing_qa"] =
            crate::framing::analyze_shot(&actor_refs, &cameras.qa_samples, fps, clock, floor_y, j)?;
    }
    if let Some(cov) = &cameras.coverage {
        let cast: Vec<crate::acting::CastRef> = actors
            .iter()
            .zip(&scene.labels)
            .map(|(a, label)| crate::acting::CastRef {
                label: label.as_str(),
                model: a.model.as_ref(),
                timeline: &a.timeline,
            })
            .collect();
        // measured on the pose that was rendered (physics, mesh sequence)
        let drawn = |f: usize| {
            actors
                .iter()
                .map(|a| {
                    super::actor_framing_at(
                        a,
                        f,
                        start,
                        fps,
                        clock,
                        crate::coverage::MEASURE_SAMPLES,
                    )
                    .geometry
                })
                .collect()
        };
        result["coverage"] = cov.report(&cameras.views, &cast, clock, start, &drawn);
    }
    // the shot's own model is actor 0 when it has one (`Scene::load`); its fields have no `actors.<k>.` prefix
    let own = usize::from(scene.specs.first().is_some_and(|s| std::ptr::eq(*s, j)));
    let mut loco = Vec::new();
    for (ai, (a, label)) in actors.iter().zip(&scene.labels).enumerate() {
        let Some((report, rows)) = a.timeline.locomotion() else {
            continue;
        };
        let mut row = report.clone();
        row["actor"] = st(label);
        loco.push(row);
        for (field, got, used, why) in rows {
            let field = match ai.checked_sub(own) {
                None => field.clone(),
                Some(k) => format!("actors.{k}.{field}"),
            };
            crate::system::adjusted(&field, got.clone(), used.clone(), why);
        }
    }
    if !loco.is_empty() {
        result["locomotion_report"] = arr(loco);
    }
    for (k, v) in track_result.obj()? {
        result[k.as_str()] = v.clone();
    }
    for (k, v) in world_result.obj()? {
        result[k.as_str()] = v.clone();
    }
    solve_reports(scene, world, &mut result)?;
    let mut guards = Vec::new();
    for (a, label) in actors.iter().zip(&scene.labels) {
        let mut row = obj([("actor", st(label))]);
        for (k, v) in a.physics.guards().obj()? {
            if *v != J::Num(0.) {
                row[k.as_str()] = v.clone();
            }
        }
        if row.obj()?.len() > 1 {
            guards.push(row);
        }
    }
    if !guards.is_empty() {
        result["physics_guards"] = arr(guards);
    }
    let frames = Some(end - start + 1);
    let mut cost = Vec::new();
    if !names.is_empty() {
        cost.push(("render", render_cost(w, h, film.ss, frames)));
        let atmosphere_us = film
            .atmosphere_us
            .load(std::sync::atomic::Ordering::Relaxed);
        let atmosphere_s = (!renderer.is_gpu()).then_some(atmosphere_us as f64 / 1e6);
        cost.extend(volumetric_cost(film, w, h, frames, atmosphere_s));
        cost.extend(shell_cost(actors).map(|e| ("shell", e)));
    }
    cost.extend(vfx.fluid.cost().map(|e| ("fluid_2d", e)));
    cost.extend(vfx.effects.cost().map(|e| ("particles", e)));
    let physics = crate::physics::Physics::cost(actors.iter().map(|a| &a.physics));
    cost.extend(physics.map(|e| ("physics", e)));
    crate::cost::attach(&mut result, cost);
    Ok(result)
}

/// `result.auto`: values the shot derives instead of reading them from a field (a `camera.target` placed only to aim
/// also sets the DOF focus). Each entry has the first frame's `value`, the `range` over the shot when it moves, and
/// the `source` that set it.
pub(super) fn auto(scene: &Scene, cameras: &Views) -> Option<J> {
    let (film, views) = (&scene.film, &cameras.views);
    if views.is_empty() {
        return None;
    }
    let view_source = cameras.focus_source.name();
    let mut out = obj([]);
    if let Some((distance, _)) = film.dof() {
        let source = if distance.is_some() {
            "focus_distance"
        } else {
            view_source
        };
        let focus = views.iter().map(|v| distance.unwrap_or(v.focus));
        out["dof_focus_m"] = measurement(focus, Some(source));
    }
    if !scene.names.is_empty() {
        let first = views[0].range;
        let span = views
            .iter()
            .fold(first, |s, v| [s[0].min(v.range[0]), s[1].max(v.range[1])]);
        let mut e = obj([("value", nums(first)), ("source", st("scene_bounds"))]);
        if span != first {
            e["range"] = nums(span);
        }
        out["depth_range_m"] = e;
    }
    if film.shadow > 0 {
        let far = views.iter().map(|v| v.shadow_far());
        out["shadow_far_m"] = measurement(far, Some("scene_bounds"));
    }
    // a frame cut from the one before renders without motion blur
    if film.lens.is_some_and(|l| l.motion_blur.is_some()) {
        let radius = super::scene::bounds_sphere(scene.lo, scene.hi).1;
        let cuts = views
            .windows(2)
            .filter(|v| super::is_camera_cut(&v[0], &v[1], radius))
            .count();
        if cuts > 0 {
            out["motion_blur_cut_frames"] =
                obj([("value", num(cuts)), ("source", st("camera_cut"))]);
        }
    }
    if let Some(camera) = &cameras.auto {
        out["camera"] = camera.clone();
    }
    if let Some(stage) = scene.auto.stage {
        out["stage"] = stage.entry();
    }
    (out != obj([])).then_some(out)
}

/// `defocus_ratio` (`probe::defocus`) on the first frame, the frame the rest of the probe measures: the DOF blur at
/// the sharpest depth of the camera subject against its on-screen size. None without `dof`, with the subject out of
/// frame, or under a first-person camera (it rides on the subject).
fn subject_defocus(
    scene: &Scene,
    world: &World,
    cameras: &Views,
    gpu: bool,
) -> Option<(&'static str, f64)> {
    let (film, view) = (&scene.film, cameras.views.first()?);
    let (distance, _) = film.dof()?;
    if scene.fp_cfg.active {
        return None;
    }
    let ss = film.ss as f64;
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    // a model-less end card has no subject
    let subject = scene.actors.get(cameras.subject)?;
    let (start, fps) = (world.start, scene.fps);
    for p in super::actor_samples_at(subject, start, start, fps, &world.clock, 64) {
        let v = view.space(p);
        if v.2 <= view.near {
            continue;
        }
        let s = view.project(v);
        for (i, x) in [s.0 / ss, s.1 / ss, v.2].into_iter().enumerate() {
            lo[i] = lo[i].min(x);
            hi[i] = hi[i].max(x);
        }
    }
    // the part on screen is what can be lost
    let size = [
        hi[0].min(scene.w as f64) - lo[0].max(0.0),
        hi[1].min(scene.h as f64) - lo[1].max(0.0),
    ];
    if !(size[0] > 0.0 && size[1] > 0.0) {
        return None;
    }
    let focus = distance.unwrap_or(view.focus);
    let blur = film.dof_blur_px(focus, focus.clamp(lo[2], hi[2]), gpu, view.aperture)?;
    crate::probe::defocus(blur, size)
}

/// Solver outcomes (`ik_report`, `look_at_report`, `flight_6dof_report`, `motion_6dof_report`)
/// and their result warnings, written alike into a run's result and a dry run's preview.
pub(super) fn solve_reports(scene: &Scene, world: &World, out: &mut J) -> R<()> {
    for (k, v) in world.motion_reports.obj()? {
        if k == "warnings" {
            for w in v.items()? {
                out["warnings"].push(w.clone())?;
            }
        } else {
            out[k.as_str()] = v.clone();
        }
    }
    let (mut flights, mut motions, mut warnings) = (vec![], vec![], vec![]);
    for (a, label) in scene.actors.iter().zip(&scene.labels) {
        if let Some(track) = &a.flight {
            let (mut row, w) = track.report(&format!("actor '{label}' flight_6dof"));
            row["actor"] = st(label);
            flights.push(row);
            warnings.extend(w);
        }
        if let Some(m6) = a.timeline.motion_6dof() {
            let mut row = m6.report.clone();
            row["actor"] = st(label);
            motions.push(row);
            warnings.extend(m6.warnings(&format!("actor '{label}' motion_6dof")));
        }
    }
    if !flights.is_empty() {
        out["flight_6dof_report"] = arr(flights);
    }
    if !motions.is_empty() {
        out["motion_6dof_report"] = arr(motions);
    }
    for w in warnings {
        out["warnings"].push(st(&w))?;
    }
    Ok(())
}

fn estimate_film(j: &J, w: usize, h: usize) -> R<Film> {
    let mut job = super::direct::camera(j)?;
    let stage = crate::film::auto::AutoSwitch::estimate_stage(&job)?;
    super::prepare_look(&mut job, stage)?;
    // Never decode the background image when estimating work.
    if job["background"] != J::Null {
        job.to_mut()["background"] = J::Null;
    }
    Film::new(&job, w, h)
}

/// Dry-run entries: what the job fields fix before any model loads (see `crate::cost`).
pub(crate) fn estimate(j: &J) -> Vec<(&'static str, J)> {
    let frames = if j["frame"] != J::Null {
        Some(1)
    } else {
        match (j["start_frame"].opt_u(0), j["end_frame"].u()) {
            (Ok(s), Ok(e)) if e >= s => Some(e - s + 1),
            // the clip length decides; it needs the model
            _ => None,
        }
    };
    let mut out = Vec::new();
    let renders = j["passes"].items().map_or(true, |p| !p.is_empty());
    if renders
        && let Ok((w, h)) = super::dimensions(j)
        && let Ok(film) = estimate_film(j, w, h)
    {
        out.push(("render", render_cost(w, h, film.ss, frames)));
        out.extend(volumetric_cost(&film, w, h, frames, None));
    }
    if let Ok(layers) = crate::fluid2d::FluidSystem::parse(j, &|_, _| Ok(None))
        && !layers.is_empty()
    {
        let last = if j["frame"] != J::Null {
            j["frame"].u()
        } else {
            j["end_frame"].u()
        };
        let cost = (|| {
            let fps = crate::tracks::rate(&j["fps"], 30.0)?;
            let clock = crate::vfx::Clock::from_job(j)?;
            crate::fluid2d::estimate_cost(&layers, last.ok(), fps, &clock)
        })();
        match cost {
            Ok(Some(entry)) => out.push(("fluid_2d", entry)),
            Ok(None) => {}
            Err(err) => out.push(("fluid_2d", obj([("error", st(&err.to_string()))]))),
        }
    }
    out
}

/// Rasterized pixels (`ssaa` squared) on every frame.
fn render_cost(w: usize, h: usize, ss: usize, frames: Option<usize>) -> J {
    let pixels = w * ss * h * ss;
    let mut halve = vec![("width", 0.5), ("height", 0.5)];
    if ss > 1 {
        halve.push(("ssaa", 0.25));
    }
    if frames.is_some() {
        halve.push(("frames", 0.5));
    }
    crate::cost::entry(
        &[
            ("pixels", num(pixels)),
            ("frames", frames.map_or(J::Null, num)),
        ],
        (pixels * frames.unwrap_or(1)) as f64,
        "pixel_frames",
        &halve,
        None,
    )
}

/// Full-screen volumetric passes: the atmosphere marches every pixel of every frame (its step
/// count is a shader constant), god rays take `samples` per pixel. `atmosphere_s` is measured
/// on the CPU renderer only, summed over frames (they render in parallel, so it can exceed the
/// wall time); GPU passes are not timed.
fn volumetric_cost(
    film: &Film,
    w: usize,
    h: usize,
    frames: Option<usize>,
    atmosphere_s: Option<f64>,
) -> Vec<(&'static str, J)> {
    let pixel_frames = w * h * frames.unwrap_or(1);
    let mut halve = vec![("width", 0.5), ("height", 0.5)];
    if frames.is_some() {
        halve.push(("frames", 0.5));
    }
    let counts = [
        ("pixels", num(w * h)),
        ("frames", frames.map_or(J::Null, num)),
    ];
    let mut out = Vec::new();
    if let Some(a) = film.atmosphere {
        let mut c = counts.to_vec();
        c.push(("clouds", J::Bool(a.clouds.is_some())));
        let e = crate::cost::entry(
            &c,
            pixel_frames as f64,
            "pixel_frames",
            &halve,
            atmosphere_s,
        );
        out.push(("atmosphere", e));
    }
    if let Some(g) = &film.god_rays {
        let mut c = counts.to_vec();
        c.push(("samples", num(g.samples)));
        let mut halve = halve.clone();
        halve.push(("god_rays.samples", 0.5));
        let work = (pixel_frames * g.samples) as f64;
        out.push((
            "god_rays",
            crate::cost::entry(&c, work, "pixel_samples", &halve, None),
        ));
    }
    out
}

/// Shell layers drawn over each shell actor's source triangles on every frame.
fn shell_cost(actors: &[Actor]) -> Option<J> {
    let (mut shells, mut layer_triangles, mut frames) = (0, 0, 0);
    for a in actors {
        let Some(state) = a.shell_states.first() else {
            continue;
        };
        let triangles: usize = a.model.meshes.iter().map(|m| m.triangles.len()).sum();
        shells += 1;
        layer_triangles += state.layers * triangles;
        frames = a.shell_states.len();
    }
    (shells > 0).then(|| {
        crate::cost::entry(
            &[
                ("actors", num(shells)),
                ("layer_triangles", num(layer_triangles)),
                ("frames", num(frames)),
            ],
            (layer_triangles * frames) as f64,
            "triangle_frames",
            &[("layers", 0.5), ("frames", 0.5)],
            None,
        )
    })
}
