use super::{Scene, View, views::Lighting, views_of};
use crate::{
    R, fail,
    json::*,
    material::Materials,
    model::Model,
    output::{Output, Sealed},
};
use std::{io::Write, path::Path};

pub(super) struct World {
    pub(super) clock: crate::vfx::Clock,
    pub(super) single: Option<usize>,
    pub(super) start: usize,
    pub(super) end: usize,
    pub(super) world_fx: crate::shot_world::WorldFx,
    pub(super) motion_reports: J,
}

pub(super) struct WorldOutputs {
    pub(super) result: J,
    pub(super) files: Vec<Sealed>,
}

impl World {
    pub(super) fn animate(j: &J, scene: &mut Scene, state_in: Option<&J>) -> R<Self> {
        let fps = scene.fps;
        let Scene {
            actors,
            specs,
            labels,
            ..
        } = scene;
        let duration = actors
            .iter()
            .map(|a| a.timeline.duration())
            .fold(0., f64::max);
        let clock = crate::vfx::Clock::from_job(j)?;
        let duration = clock.duration_checked(duration)?;
        let single = j["frame"].u().ok();
        let start = single.unwrap_or(j["start_frame"].opt_u(0)?);
        let end = single.unwrap_or(j["end_frame"].opt_u((duration * fps).ceil() as usize)?);
        if end < start || end - start > 36000 {
            return fail("invalid shot frame range");
        }
        // World continuity: IK goals, proximity triggers and trigger-driven gaze (pre-render, CPU/GPU shared).
        let fx_models: Vec<&Model> = actors.iter().map(|a| a.model.as_ref()).collect();
        let mut world_fx = crate::shot_world::WorldFx::parse(j, labels.clone(), &fx_models)?;
        drop(fx_models);
        let sim_times: Vec<f64> = (0..=end + 1).map(|f| clock.at(f as f64 / fps)).collect();
        if specs.iter().any(|a| a["ik_targets"] != J::Null) {
            let goals =
                crate::shot_world::ik_goals(&views_of(&actors, &specs, &labels), &sim_times)?;
            for (a, g) in actors.iter_mut().zip(goals) {
                a.timeline.post.fps = fps;
                a.timeline.post.iks = g;
            }
        }
        if !world_fx.triggers.is_empty() {
            let seeds = state_in.map_or(J::Null, |s| s["triggers"].clone());
            let actors_ref = &actors;
            let clock_ref = &clock;
            world_fx.run(end, fps, &seeds, |trig, f| {
                let a = &actors_ref[trig.actor];
                let (world, place) = a.timeline.at(&a.model, clock_ref.at(f as f64 / fps));
                let bone = trig
                    .bone
                    .as_deref()
                    .map(|b| a.model.id(b))
                    .transpose()?
                    .or(a.timeline.root());
                Ok(place.pt(bone.map_or(trig.offset, |b| world[b].pt(trig.offset))))
            })?;
        }
        if specs.iter().any(|a| a["look_at"] != J::Null) {
            let looks = crate::shot_world::look_goals(
                &views_of(&actors, &specs, &labels),
                &sim_times,
                &world_fx,
                |ti| match world_fx.fire(ti) {
                    None => None,
                    Some(None) => Some(f64::NEG_INFINITY),
                    Some(Some(f)) => Some(clock.at(f as f64 / fps)),
                },
            )?;
            for (a, l) in actors.iter_mut().zip(looks) {
                if l.is_some() {
                    a.timeline.post.fps = fps;
                    a.timeline.post.look = l;
                }
            }
        }
        let motion_reports = crate::shot_world::reports(
            &views_of(&actors, &specs, &labels),
            start,
            end,
            fps,
            &clock,
        );
        Ok(Self {
            clock,
            single,
            start,
            end,
            world_fx,
            motion_reports,
        })
    }

    pub(super) fn write_outputs(
        &self,
        j: &J,
        scene: &Scene,
        lighting: &Lighting,
    ) -> R<WorldOutputs> {
        let World {
            ref clock,
            end,
            ref world_fx,
            ..
        } = *self;
        let Scene {
            ref actors,
            ref specs,
            ref labels,
            fps,
            ..
        } = *scene;
        let mut world_outputs = vec![];
        let mut world_result = obj([]);
        if !world_fx.triggers.is_empty() {
            world_result["events"] = world_fx.events_json();
        }
        if let Ok(p) = j["events_out"].s() {
            let mut file = Output::new(Path::new(p))?;
            let doc = obj([("fps", J::Num(fps)), ("events", world_fx.events_json())]);
            file.file.write_all(doc.dump().as_bytes())?;
            file.file.flush()?;
            world_result["events_out"] = st(&file.path.to_string_lossy());
            world_outputs.push(file.into_sealed());
        }
        if let Ok(p) = j["state_out"].s() {
            let paints: Vec<Option<&Materials>> = actors.iter().map(|a| a.paint.as_ref()).collect();
            let snap = crate::shot_world::snapshot(
                &views_of(&actors, &specs, &labels),
                &world_fx,
                &paints,
                &lighting.local_at(scene, self, end)?,
                end,
                fps,
                clock.at(end as f64 / fps),
            );
            let mut file = Output::new(Path::new(p))?;
            file.file.write_all(snap.dump().as_bytes())?;
            file.file.flush()?;
            world_result["state_out"] = st(&file.path.to_string_lossy());
            world_outputs.push(file.into_sealed());
        }
        Ok(WorldOutputs {
            result: world_result,
            files: world_outputs,
        })
    }

    /// `trajectory_out`: per-frame actor roots and camera from the same timeline and views the
    /// renderer reads, so the numbers match the rendered frames.
    pub(super) fn write_trajectory(&self, p: &str, scene: &Scene, views: &[View]) -> R<Sealed> {
        let fps = scene.fps;
        let mut file = Output::new(Path::new(p))?;
        write!(
            file.file,
            "{{\"units\":{{\"pos\":\"m\",\"rot\":\"quat_xyzw\",\"up\":\"+Y\",\"time\":\"s\"}},\"space\":\"gltf\",\"fps\":{fps},\"frames\":["
        )?;
        for (i, view) in views.iter().enumerate() {
            let f = self.start + i;
            let sim_t = self.clock.at(f as f64 / fps);
            let mut actors = obj([]);
            for (a, label) in scene.actors.iter().zip(&scene.labels) {
                let place = a.timeline.at(&a.model, sim_t).1;
                actors[label.as_str()] = obj([
                    ("pos", nums(place.1.a())),
                    ("rot_xyzw", nums(place.decomp().q.a())),
                ]);
            }
            let row = obj([
                ("frame", num(f)),
                ("time_s", J::Num(f as f64 / fps)),
                ("actors", actors),
                (
                    "camera",
                    obj([("pos", nums(view.eye.a())), ("target", nums(view.target.a()))]),
                ),
            ]);
            write!(file.file, "{}{}", if i == 0 { "" } else { "," }, row.dump())?;
        }
        write!(file.file, "]}}")?;
        file.file.flush()?;
        Ok(file.into_sealed())
    }
}
