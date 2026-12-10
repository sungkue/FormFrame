use super::{
    Scene,
    frames::Rendered,
    output_plan::{Frames, OutputPlan},
    renderer::Renderer,
    simulate::Vfx,
    views::Views,
    world::World,
};
use crate::{R, json::*, model::Model};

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
        ref motion_reports,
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
        // process-cumulative: a resident `serve` shows hits climbing across submits
        let (sc, rc) = (
            crate::gpu::shader_cache::stats(),
            crate::gpu::resident_cache::stats(),
        );
        result["gpu_cache"] = obj([
            ("shader_mem_hits", J::Num(sc.mem_hits as f64)),
            ("shader_disk_hits", J::Num(sc.disk_hits as f64)),
            ("shader_misses", J::Num(sc.misses as f64)),
            ("resident_hits", J::Num(rc.hits as f64)),
            ("resident_uploads", J::Num(rc.uploads as f64)),
        ]);
        result["volumetric_scale"] = J::Num(rendered.volumetric_scale as f64);
    }
    if let Renderer::Cpu {
        fallback: Some(reason),
    } = renderer
    {
        result["renderer_fallback"] = st(reason);
    }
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
        let vr = crate::readability::summarize(&rendered.readabilities);
        crate::system::set_visual_readability(vr.clone());
        result["visual_readability"] = vr;
    }
    if let Some(r) = &rendered.probe {
        result["probe"] = r.to_json()["probe"].clone();
    }
    if let Some(tr) = vfx.effects.trigger_summary() {
        result["vfx_triggers"] = tr;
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
        result["framing_qa"] = crate::framing::analyze_shot(
            &actor_refs,
            &cameras.qa_samples,
            fps,
            &clock,
            floor_y,
            j,
        )?;
    }
    for (k, v) in track_result.obj()? {
        result[k.as_str()] = v.clone();
    }
    for (k, v) in world_result.obj()? {
        result[k.as_str()] = v.clone();
    }
    for (k, v) in motion_reports.obj()? {
        result[k.as_str()] = v.clone();
    }
    Ok(result)
}
