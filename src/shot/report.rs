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
        ("clarity", J::Bool(j["clarity"] == J::Bool(true))),
        ("sharpen", J::Num(f.sharpen().unwrap_or(0.))),
        ("grain", J::Num(f.grain().map_or(0., |v| v[0] as f64))),
        ("vignette", J::Num(f.vignette().map_or(0., |v| v[0] as f64))),
        ("lens", J::Bool(f.lens.is_some())),
        ("fog", J::Bool(false)),
        ("dof", J::Bool(false)),
        ("motion_blur", J::Bool(false)),
        ("physics", J::Bool(false)),
    ]);
    if f.cinematic {
        a["render_profile"] = st("cinematic");
        a["frame_budget_ms"] = J::Num(1000. / scene.fps);
    }
    if !dry {
        a["renderer"] = result["renderer"].clone();
    }
    if let Some(af) = f.aerial_fog {
        a["aerial_fog_range_m"] = nums([af.near_start, af.mid_dist, af.far_end]);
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
    if scene.auto.temporal {
        a["exposure_mode"] = st("temporal");
    }
    if dry && (scene.auto.temporal || scene.auto.exposure.is_some()) {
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
        if f.fog_exp2 {
            a["fog"]["mode"] = st("exp2");
        }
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
    let requested_raw = j["renderer"].s().ok();
    let requested = requested_raw
        .and_then(|s| crate::gpu::parse_renderer_mode(s).ok())
        .unwrap_or_else(|| {
            crate::gpu::parse_renderer_mode(crate::system::default_renderer())
                .unwrap_or(crate::gpu::RendererMode::Auto)
        });
    let exec_meta = match renderer {
        Renderer::Gpu { caps, .. } => crate::backend_caps::RenderExecutionMeta {
            requested,
            executed: crate::backend_caps::BackendId::OpenGl,
            fallback_reason: None,
            gpu_device: Some(format!("{} ({})", caps.renderer, caps.version)),
            depth_mode: Some(caps.depth_mode.name()),
        },
        Renderer::Cpu { fallback } => crate::backend_caps::RenderExecutionMeta {
            requested,
            executed: crate::backend_caps::BackendId::Cpu,
            fallback_reason: fallback.clone(),
            gpu_device: None,
            depth_mode: None,
        },
    };
    exec_meta.write_shot_fields(requested_raw, &mut result);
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
            ("combustion_restores", J::Num(rc.combustion_restores as f64)),
        ]));
        result["volumetric_scale"] = J::Num(rendered.volumetric_scale as f64);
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
    if let Some(profile) = &rendered.gpu_profile {
        result["gpu_profile"] = profile.clone();
    }
    if let Some(pacing) = frame_pacing(&rendered.frame_done, fps) {
        result["frame_pacing"] = pacing;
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
        locomotion_verdict(&loco, &mut result)?;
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
    let mut hash_cache: std::collections::BTreeMap<std::path::PathBuf, Option<String>> =
        std::collections::BTreeMap::new();
    let prov_actors =
        actors
            .iter()
            .zip(&scene.specs)
            .zip(&scene.labels)
            .map(|((a, spec), label)| {
                let sha = a.source.as_ref().and_then(|src| {
                    hash_cache
                        .entry(src.clone())
                        .or_insert_with(|| crate::batch::sha256::hash_file(src).ok())
                        .clone()
                });
                obj([
                    ("actor", st(label)),
                    ("model", spec["model"].clone()),
                    ("model_sha256", sha.map_or(J::Null, |h| st(&h))),
                    ("clip", spec["clip"].clone()),
                ])
            });
    result["provenance"] = obj([
        ("fps", J::Num(fps)),
        ("frame_range", arr([num(start), num(end)])),
        ("actors", arr(prov_actors)),
    ]);
    Ok(result)
}

/// The locomotion posture verdicts (`locomotion_report[].qa`, always measured) reach the shot's
/// result: a warning per actor that is not ok, and a `framing_qa` the request asked for is no
/// better than the worst of them (`locomotion_qa` names the actors), so a body lying on the floor
/// never passes as ok.
fn locomotion_verdict(loco: &[J], result: &mut J) -> R<()> {
    let rank = |s: &str| match s.to_ascii_lowercase().as_str() {
        "fail" => 2,
        "warn" => 1,
        _ => 0,
    };
    let mut worst = 0;
    let mut named = vec![];
    for row in loco {
        let qa = &row["qa"];
        let status = qa["status"].s().unwrap_or("ok");
        if rank(status) == 0 {
            continue;
        }
        worst = worst.max(rank(status));
        let actor = match &row["actor"] {
            J::Str(a) => a.clone(),
            other => other.dump(),
        };
        let mut what = vec![];
        for f in qa["faults"]["rows"].items().unwrap_or(&[]) {
            let c = f.items()?;
            let span = match (&c[3], &c[4]) {
                (a, J::Null) => format!("{}s", a.dump()),
                (a, b) => format!("{}-{}s", a.dump(), b.dump()),
            };
            what.push(format!(
                "{} {} at {span} (move {}: {} vs bound {})",
                c[0].s().unwrap_or(""),
                c[1].s().unwrap_or(""),
                c[2].dump(),
                c[5].dump(),
                c[6].dump()
            ));
        }
        result["warnings"].push(st(&format!(
            "actor '{actor}' locomotion posture {status}: {}; see locomotion_report qa",
            what.join("; ")
        )))?;
        named.push(obj([("actor", st(&actor)), ("status", st(status))]));
    }
    let fq = &mut result["framing_qa"];
    if worst > 0 && *fq != J::Null {
        let cur = fq["status"].s().unwrap_or("ok").to_string();
        if rank(&cur) < worst {
            let lower = if worst == 2 { "fail" } else { "warn" };
            fq["status"] = st(&if cur.chars().all(|c| c.is_ascii_uppercase()) {
                lower.to_ascii_uppercase()
            } else {
                lower.to_string()
            });
        }
        fq["locomotion_qa"] = arr(named);
    }
    Ok(())
}

/// Nearest-rank percentile of ascending, non-empty `sorted`: always an observed value, never interpolated.
fn percentile(sorted: &[f64], pct: usize) -> f64 {
    sorted[(pct * sorted.len()).div_ceil(100).max(1) - 1]
}

#[test]
fn percentile_is_nearest_rank() {
    let v: Vec<f64> = (1..=100).map(f64::from).collect();
    assert_eq!(
        [50, 95, 99, 100].map(|p| percentile(&v, p)),
        [50., 95., 99., 100.]
    );
    // few samples: the tail is the slowest observed frame
    assert_eq!(
        [50, 95, 99].map(|p| percentile(&[10., 20., 90.], p)),
        [20., 90., 90.]
    );
    assert_eq!(percentile(&[7.], 50), 7.);
}

/// `result.frame_pacing`: wall-clock intervals between consecutive frame completions (`frames.rs`
/// stamps each frame at handoff to the bounded encoder queue). Everything before the first finished frame (GPU
/// session start, shader compiles, uploads) is outside every interval. None below two frames.
fn frame_pacing(done: &[std::time::Instant], fps: f64) -> Option<J> {
    let mut ms: Vec<f64> = done
        .windows(2)
        .map(|w| (w[1] - w[0]).as_secs_f64() * 1e3)
        .collect();
    if ms.is_empty() {
        return None;
    }
    let worst = ms.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1))?.0 + 1;
    ms.sort_by(f64::total_cmp);
    let budget = 1e3 / fps;
    let over = ms.iter().filter(|&&v| v > budget).count();
    // Compare ordered RGB handoffs to a fixed-rate timeline starting at the first handoff.
    let late = done
        .iter()
        .enumerate()
        .skip(1)
        .filter(|(i, t)| (**t - done[0]).as_secs_f64() * 1e3 > *i as f64 * budget)
        .count();
    Some(obj([
        ("clock", st("cpu_monotonic_frame_completion")),
        ("stage", st("encoder_queue_input")),
        ("late_since_first", num(late)),
        ("worst_frame_offset", num(worst)),
        ("count", num(ms.len())),
        ("p50_ms", J::Num(percentile(&ms, 50))),
        ("p95_ms", J::Num(percentile(&ms, 95))),
        ("p99_ms", J::Num(percentile(&ms, 99))),
        ("max_ms", J::Num(ms[ms.len() - 1])),
        ("target_fps", J::Num(fps)),
        ("budget_ms", J::Num(budget)),
        (
            "over_budget_fraction",
            J::Num(over as f64 / ms.len() as f64),
        ),
    ]))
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
        let first_cut = cameras
            .before_start
            .as_ref()
            .is_some_and(|v| super::is_camera_cut(v, &views[0], radius));
        let cuts = views
            .windows(2)
            .filter(|v| super::is_camera_cut(&v[0], &v[1], radius))
            .count()
            + usize::from(first_cut);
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
    if let Some(w) = crate::text::chapter_warning(&scene.chapters, crate::text::BACKEND) {
        out["warnings"].push(st(w))?;
    }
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

/// Only dense measurement rows are reduced. Sparse rows, events, spans and warnings
/// stay intact. Frame numbers are read from the sample axis, not the row index.
pub(crate) fn summarize_shot(result: &mut J) {
    let J::Obj(res) = result else { return };
    let Some(J::Obj(fr)) = res.get_mut("frames_report") else {
        return;
    };
    let Some(J::Arr(axis)) = fr.get("f") else {
        return;
    };
    let axis = axis.clone();
    for key in ["frame", "actors", "points", "fx"] {
        compact_tables(fr.get_mut(key), &axis);
    }
    if let Some(J::Obj(world)) = fr.get_mut("world") {
        for key in ["cam", "actors"] {
            compact_tables(world.get_mut(key), &axis);
        }
    }
}

fn compact_tables(table: Option<&mut J>, axis: &[J]) {
    let Some(J::Obj(m)) = table else { return };
    let Some(J::Arr(cols)) = m.get("cols") else {
        return;
    };
    let width = cols.len();
    for (k, rows) in m {
        if k != "cols"
            && k != "f"
            && let Some(short) = summarize_rows(rows, width, axis)
            && short.dump().len() < rows.dump().len()
        {
            *rows = short;
        }
    }
}

#[test]
fn summary_uses_sample_frames_and_leaves_missing_rows_visible() {
    let axis = [0, 5, 8, 19, 30].map(num);
    let mut rows = arr([3, 1, 2, 9, 7].map(|x| arr([num(x), num(4)])));
    let short = summarize_rows(&rows, 2, &axis).unwrap();
    assert_eq!(
        short["constant_or_min_frame_max_frame"],
        arr([arr([1, 5, 9, 19].map(num)), num(4)])
    );
    if let J::Arr(values) = &mut rows {
        values[1] = J::Null;
    }
    assert!(summarize_rows(&rows, 2, &axis).is_none());
}

fn summarize_rows(rows: &J, width: usize, axis: &[J]) -> Option<J> {
    let data = rows.items().ok()?;
    if data.len() != axis.len() || data.len() < 5 {
        return None;
    }
    // Each column holds a scalar or fixed-size vector. Keep the original column order.
    let mut ranges = Vec::new();
    for c in 0..width {
        let cell = |row: usize| data[row].items().ok().filter(|r| r.len() == width)?.get(c);
        let extrema = |component: Option<usize>| -> Option<J> {
            let value = |i| match component {
                Some(j) => cell(i)?.items().ok()?.get(j)?.f().ok(),
                None => cell(i)?.f().ok(),
            };
            let (mut lo, mut hi) = (0, 0);
            for i in 1..data.len() {
                let x = value(i)?;
                if x < value(lo)? {
                    lo = i;
                }
                if x > value(hi)? {
                    hi = i;
                }
            }
            if lo == hi {
                return Some(J::Num(value(lo)?));
            }
            Some(arr([
                J::Num(value(lo)?),
                axis[lo].clone(),
                J::Num(value(hi)?),
                axis[hi].clone(),
            ]))
        };
        ranges.push(match cell(0)? {
            J::Arr(v) if !v.is_empty() => {
                for i in 1..data.len() {
                    if cell(i)?.items().ok()?.len() != v.len() {
                        return None;
                    }
                }
                J::Arr(
                    (0..v.len())
                        .map(|j| extrema(Some(j)))
                        .collect::<Option<_>>()?,
                )
            }
            J::Num(_) => extrema(None)?,
            _ => return None,
        });
    }
    Some(obj([
        ("samples", num(data.len())),
        ("constant_or_min_frame_max_frame", J::Arr(ranges)),
    ]))
}

fn estimate_film(j: &J, w: usize, h: usize) -> R<Film> {
    let mut job = super::direct::camera(j)?;
    let stage = crate::film::auto::AutoSwitch::estimate_stage(&job)?;
    super::direct::clarity(&mut job)?;
    super::prepare_look(&mut job, stage)?;
    // Never decode the background image when estimating work.
    if job["background"] != J::Null {
        job.to_mut()["background"] = J::Null;
    }
    if job["hdri"] != J::Null {
        job.to_mut()["hdri"] = J::Null;
    }
    Film::new(&job, w, h)
}

/// Tune sampling, detail preservation and encoding without replacing authored controls.
pub(crate) fn recommendations(j: &J) -> R<J> {
    let (w, h) = super::dimensions(j)?;
    let mut film = estimate_film(j, w, h)?;
    let passes = match &j["passes"] {
        J::Arr(p) => p
            .iter()
            .map(|v| v.s().map(str::to_owned))
            .collect::<R<Vec<_>>>()?,
        _ => vec!["rgb".to_owned()],
    };
    if passes.is_empty() {
        return crate::fail("shot has no render passes to tune");
    }
    let cap = crate::material::texture_cap(j)?;
    let mut speed = obj([("ssaa", num(1))]);
    let mut quality = obj([("ssaa", num(film.ss))]);
    // Avoid forcing a slow software encoder for previews. The existing H.264
    // selector probes the device and falls back to software when necessary.
    if super::output_ext(j) == Some("mp4") {
        if j["codec"].s().ok() == Some("libx264") {
            speed["codec"] = st("h264");
        }
        if j["audio"] == J::Null {
            speed["encoding_profile"] = st("legacy");
        }
        quality["encoding_profile"] = st("quality");
    }
    let budget = crate::system::mem_budget_bytes();
    if film.shadow > 0 {
        let old = film.shadow;
        speed["shadow_size"] = num(old.min(1024));
        film.shadow = old.max(2048);
        if film.working_bytes(w, h, &passes) > budget {
            film.shadow = old;
        }
        quality["shadow_size"] = num(film.shadow);
    }
    if let Some(mirror) = film.planar_reflection {
        for (patch, scale) in [(&mut speed, mirror.scale.min(0.5)), (&mut quality, 1.)] {
            let mut plane = match &j["planar_reflection"] {
                J::Obj(_) => j["planar_reflection"].clone(),
                _ => obj([]),
            };
            plane["scale"] = J::Num(scale);
            patch["planar_reflection"] = plane;
        }
    }
    if ["model", "actors", "instances", "mesh_sequence"]
        .iter()
        .any(|&k| j[k] != J::Null)
    {
        speed["texture_max"] = num(if cap == 0 { 1024 } else { cap.min(1024) });
        if j["clarity"] == J::Null
            && film.pbr
            && matches!(film.npr.ramp, crate::material::RampMode::None)
            && passes.iter().any(|p| p == "rgb")
        {
            quality["clarity"] = J::Bool(true);
        }
    }
    // Frame-buffer estimate only. Assets and GPU capacity still need validation.
    film.ss = 2;
    if !film.cinematic
        && crate::render_types::dimensions(w * 2, h * 2).is_ok()
        && film.working_bytes(w, h, &passes) <= budget
    {
        quality["ssaa"] = num(2);
    }
    Ok(obj([("quality", quality), ("speed", speed)]))
}

#[test]
fn cinematic_sampling_respects_authored_values() -> R<()> {
    let mut job = parse(br#"{"op":"shot","model":"a.glb","render_profile":"cinematic","fps":24}"#)?;
    let film = estimate_film(&job, 128, 128)?;
    assert!(film.cinematic && film.pbr && film.sharpen().is_some());
    assert_eq!(film.ss, 1);
    assert_eq!(recommendations(&job)?["quality"]["ssaa"], num(1));
    job["ssaa"] = num(2);
    job["clarity"] = J::Bool(false);
    assert_eq!(recommendations(&job)?["quality"]["ssaa"], num(2));
    assert_eq!(estimate_film(&job, 128, 128)?.sharpen(), None);
    job["render_profile"] = st("unknown");
    assert!(estimate_film(&job, 128, 128).is_err());
    Ok(())
}

#[test]
fn clarity_preserves_authored_controls_and_uses_final_sampling() -> R<()> {
    let mut j =
        parse(br#"{"op":"shot","model":"a.glb","pbr":true,"look_preset":"cine_epic_exterior"}"#)?;
    let options = recommendations(&j)?;
    assert_eq!(options["quality"]["clarity"], J::Bool(true));
    assert_eq!(options["speed"]["clarity"], J::Null);
    j["passes"] = arr([st("depth")]);
    assert_eq!(recommendations(&j)?["quality"]["clarity"], J::Null);
    j["passes"] = arr([st("rgb")]);
    j["clarity"] = J::Bool(false);
    assert_eq!(recommendations(&j)?["quality"]["clarity"], J::Null);
    assert!(estimate_film(&j, 64, 64)?.lens.unwrap().distortion > 0.);
    j["clarity"] = J::Bool(true);
    j["ssaa"] = num(1);
    let one = estimate_film(&j, 64, 64)?;
    assert!(one.grain().is_none() && one.ca().is_none());
    let lens = one.lens.as_ref().unwrap();
    assert_eq!(lens.distortion, 0.);
    assert_eq!(lens.edge_blur, 0.);
    assert!(lens.motion_blur.is_none());
    assert_eq!(lens.grade.as_ref().unwrap().black_lift, 0.);
    j["ssaa"] = num(2);
    assert!(estimate_film(&j, 64, 64)?.sharpen() > one.sharpen());
    j["lens"] = parse(br#"{"distortion":0.04,"grade":{"black_lift":0.1}}"#)?;
    j["sharpen"] = J::Bool(false);
    let custom = estimate_film(&j, 64, 64)?;
    assert_eq!(custom.sharpen(), None);
    let lens = custom.lens.unwrap();
    assert_eq!(lens.distortion, 0.04);
    assert_eq!(lens.grade.unwrap().black_lift, 0.1);
    Ok(())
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
