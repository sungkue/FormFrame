use super::{Scene, View, views::Lighting, views_of};
use crate::{
    R,
    json::*,
    material::Materials,
    model::Model,
    output::{Output, Sealed},
};
use std::{
    fs::File,
    io::{self, BufRead, BufReader, Write},
    path::Path,
};

// Compare a preview as it is regenerated. Never stage, replace or own an existing file.
struct Preview(BufReader<File>);
impl Write for Preview {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let prior = self.0.fill_buf()?;
        let n = prior.len().min(bytes.len());
        if n == 0 && !bytes.is_empty() || prior[..n] != bytes[..n] {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "content differs",
            ));
        }
        self.0.consume(n);
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Files a `passes: []` shot writes instead of frames; the first one set is its batch product.
pub const TRACK_OUTPUTS: [&str; 5] = [
    "camera_out",
    "light_track_out",
    "trajectory_out",
    "state_out",
    "events_out",
];

pub fn track_output(j: &J) -> Option<&str> {
    TRACK_OUTPUTS.iter().find_map(|k| j[*k].s().ok())
}

/// The cast as `acting` reads it, in scene order.
fn cast<'a>(actors: &'a [super::Actor], labels: &'a [String]) -> Vec<crate::acting::CastRef<'a>> {
    actors
        .iter()
        .zip(labels)
        .map(|(a, label)| crate::acting::CastRef {
            label: label.as_str(),
            model: a.model.as_ref(),
            timeline: &a.timeline,
        })
        .collect()
}

/// Report the deepest torso overlap per pair without rewriting a staged
/// embrace or other intentional contact. Hip spacing sets the capsule diameter.
fn torso_overlaps(
    cast: &[crate::acting::CastRef],
    frames: std::ops::RangeInclusive<usize>,
    fps: f64,
    clock: &crate::vfx::Clock,
) -> Vec<J> {
    let rigs: Vec<_> = cast
        .iter()
        .filter_map(|a| {
            let b = &a.timeline.body;
            Some((
                a,
                b.pelvis?,
                b.chest.or_else(|| b.spine.last().copied())?,
                b.legs[0].as_ref()?.upper?,
                b.legs[1].as_ref()?.upper?,
            ))
        })
        .collect();
    if rigs.len() < 2 {
        return Vec::new();
    }
    let mut peaks = std::collections::BTreeMap::new();
    let mut poses = Vec::with_capacity(rigs.len());
    for frame in frames {
        let t = clock.at(frame as f64 / fps);
        poses.clear();
        for &(a, pelvis, chest, left, right) in &rigs {
            let (w, place) = a.timeline.at(a.model, t);
            let bone = |i: usize| place.pt(w[i].1);
            poses.push((
                bone(pelvis),
                bone(chest),
                (bone(left) - bone(right)).len() * 0.5,
            ));
        }
        for (i, &(a, b, r)) in poses.iter().enumerate() {
            for (j, &(c, d, s)) in poses[..i].iter().enumerate() {
                let depth = r + s - crate::motion_diff::seg_seg_dist(a, b, c, d);
                if depth > 0. {
                    let peak = peaks.entry((j, i)).or_insert((frame, depth));
                    if depth > peak.1 {
                        *peak = (frame, depth);
                    }
                }
            }
        }
    }
    peaks
        .into_iter()
        .map(|((a, b), (frame, depth))| {
            obj([
                ("actors", arr([st(rigs[a].0.label), st(rigs[b].0.label)])),
                ("frame", num(frame)),
                ("capsule_depth_m", J::Num(crate::motion_diff::round4(depth))),
            ])
        })
        .collect()
}

pub(super) struct World {
    pub(super) physics: super::coupled::Output,
    pub(super) clock: crate::vfx::Clock,
    pub(super) start: usize,
    pub(super) end: usize,
    pub(super) world_fx: crate::shot_world::WorldFx,
    pub(super) impacts: Vec<J>,
    pub(super) motion_reports: J,
}

pub(super) struct WorldOutputs {
    pub(super) result: J,
    pub(super) files: Vec<Sealed>,
}

impl World {
    pub(super) fn dual_clock(&self, fps: f64) -> super::clock::DualClock<'_> {
        super::clock::DualClock::new(&self.clock, fps)
    }

    pub(super) fn animate(j: &J, scene: &mut Scene, state_in: Option<&J>) -> R<Self> {
        let (direct_duration, impacts) = super::direct::animate(j, scene)?;
        let fps = scene.fps;
        let Scene {
            actors,
            specs,
            labels,
            script,
            stage_rows,
            film,
            lo,
            ..
        } = scene;
        let duration = actors
            .iter()
            .map(|a| a.timeline.duration())
            .fold(direct_duration, f64::max);
        let clock = crate::vfx::Clock::from_job(j)?;
        let duration = clock.duration_checked(duration)?;
        let single = j["frame"].u().ok();
        let start = single.unwrap_or(j["start_frame"].opt_u(0)?);
        let end = single.unwrap_or(j["end_frame"].opt_u((duration * fps).ceil() as usize)?);
        crate::validate::frame_span("shot", start, end)?;
        // World continuity: IK goals, proximity triggers and trigger-driven gaze (pre-render, CPU/GPU shared).
        let fx_models: Vec<&Model> = actors.iter().map(|a| a.model.as_ref()).collect();
        let mut world_fx = crate::shot_world::WorldFx::parse(j, labels.clone(), &fx_models)?;
        drop(fx_models);
        let dual_clock = super::clock::DualClock::new(&clock, fps);
        let sim_times = dual_clock.sim_times(end + 1);
        if specs.iter().any(|a| a["ik_targets"] != J::Null) {
            let goals = crate::shot_world::ik_goals(&views_of(actors, specs, labels), &sim_times)?;
            for (a, g) in actors.iter_mut().zip(goals) {
                a.timeline.post.fps = fps;
                a.timeline.post.iks = g;
            }
        }
        // Script performances go on after the actors' own IK goals; props follow the final hands.
        let mut acting = obj([]);
        if let Some(script) = script.as_mut() {
            let (perfs, rows) = crate::acting::animate(
                script,
                &cast(actors.as_slice(), labels.as_slice()),
                fps,
                end,
            )?;
            acting = rows;
            for (a, p) in actors.iter_mut().zip(perfs) {
                a.timeline.set_performance(p);
            }
        }
        let contacts_ran = j["character_contacts"] != J::Bool(false)
            && (script.is_some()
                || *stage_rows != J::Null
                || specs
                    .iter()
                    .any(|s| s["seat"] != J::Null || s["locomotion"] != J::Null)
                || j["character_contacts"] == J::Bool(true));
        if contacts_ran {
            let (tracks, report) = crate::acting::contact::plan(
                &cast(actors, labels),
                specs,
                script.as_ref(),
                &j["preserve_hands"],
                fps,
                end,
            )?;
            for (a, track) in actors.iter_mut().zip(tracks) {
                a.timeline.post.contact = track;
            }
            if report != J::Null {
                acting["contacts"] = report;
            }
        }
        if let Some(script) = script.as_mut() {
            let floor_y = film.floor_y.unwrap_or(lo[1]);
            for (i, pickup) in crate::acting::handling::pickups(script, &cast(actors, labels)) {
                if let Some(c) = &mut actors[i].timeline.post.contact {
                    c.pickups.push(pickup);
                }
            }
            let (anchors, throws, grips) = crate::acting::handling::install_props(
                script,
                &cast(actors.as_slice(), labels.as_slice()),
                fps,
                end,
                floor_y,
            )?;
            for (i, anchor) in anchors {
                actors[i].timeline.anchor_to(anchor);
            }
            for (i, grip) in grips {
                if let Some(c) = &mut actors[i].timeline.post.contact {
                    c.grips.push(grip);
                }
            }
            crate::acting::measure(
                script,
                &cast(actors.as_slice(), labels.as_slice()),
                &mut acting,
            );
            crate::acting::contact::audit_hand_obstacles(
                &cast(actors.as_slice(), labels.as_slice()),
                script,
                fps,
                start,
                end,
                &mut acting,
            );
            let c = cast(actors.as_slice(), labels.as_slice());
            for w in crate::acting::handling::unanswered_hits(script, &c, &throws)
                .into_iter()
                .chain(crate::acting::rest_arm_warnings(script, &c))
            {
                crate::system::input_warning(w);
            }
            if throws != J::Null {
                acting["throws"] = throws;
            }
        }
        if *stage_rows != J::Null {
            acting["stage"] = stage_rows.clone();
        }
        let physics = super::coupled::solve(j, actors, specs, labels, fps, &clock, start..=end)?;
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
                &views_of(actors, specs, labels),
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
        let mut motion_reports =
            crate::shot_world::reports(&views_of(actors, specs, labels), start, end, fps, &clock);
        if contacts_ran {
            crate::acting::contact::audit_wrist_adjustments(
                &cast(actors.as_slice(), labels.as_slice()),
                j["character_contacts"] == J::Bool(true),
                fps,
                start,
                end,
                &mut acting,
            );
        }
        if let Some(scope) = crate::acting::contact::build_contact_scope(
            j,
            &cast(actors.as_slice(), labels.as_slice()),
            specs,
            script.as_ref(),
            contacts_ran,
        ) {
            motion_reports["contact_scope"] = scope;
        }
        if (script.is_some() || *stage_rows != J::Null)
            && (j["trajectory_out"] != J::Null || j["framing_qa"] == J::Bool(true))
        {
            let overlaps = torso_overlaps(&cast(actors, labels), start..=end, fps, &clock);
            if !overlaps.is_empty() {
                acting["torso_overlaps"] = arr(overlaps);
            }
        }
        if acting != obj([]) {
            motion_reports["acting"] = acting;
        }
        Ok(Self {
            physics,
            clock,
            start,
            end,
            world_fx,
            impacts,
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
            start,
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
        let mut events = world_fx.events_json(start, fps);
        for impact in &self.impacts {
            if (start..=end).contains(&impact["frame"].u()?) {
                let mut e = impact.clone();
                if let Ok(id) = e["other"].u() {
                    e["other"] = st(&labels[id]);
                }
                e["video_s"] = J::Num(e["time_s"].f()? - start as f64 / fps);
                events.push(e)?;
            }
        }
        if !world_fx.triggers.is_empty() || !self.impacts.is_empty() {
            if let J::Arr(rows) = &mut events
                && !self.impacts.is_empty()
            {
                rows.sort_by_key(|e| e["frame"].u().unwrap_or_default());
            }
            world_result["events"] = events.clone();
        }
        if !world_fx.triggers.is_empty() {
            world_result["proximity_report"] = world_fx.proximity_report();
        }
        if let Ok(p) = j["events_out"].s() {
            let mut file = Output::new(Path::new(p))?;
            let doc = obj([
                ("fps", J::Num(fps)),
                ("start_frame", num(start)),
                ("events", events),
            ]);
            // same number printing as the reply, so a value read from either compares equal
            file.file
                .write_all(crate::server::shaped(&doc).dump().as_bytes())?;
            file.file.flush()?;
            world_result["events_out"] = st(&file.path.to_string_lossy());
            world_outputs.push(file.into_sealed());
        }
        if let Ok(p) = j["state_out"].s() {
            let paints: Vec<Option<&Materials>> = actors.iter().map(|a| a.paint.as_ref()).collect();
            // Final bone transforms include the baked spring chains.
            let poses: Vec<_> = actors
                .iter()
                .map(|a| super::actor_pose_at(a, end, start, fps, clock))
                .collect();
            let snap = crate::shot_world::snapshot(
                &views_of(actors, specs, labels),
                &poses,
                world_fx,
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
        if let Ok(bake) = j["bake_out"].obj() {
            let clip = "shot";
            let mut rows = vec![];
            for (label, path) in bake {
                let Some(ai) = labels.iter().position(|l| l == label) else {
                    return crate::fail(&format!(
                        "bake_out.{label}: no actor has that label; labels: {}",
                        labels.join(", ")
                    ));
                };
                let a = &actors[ai];
                if a.sequence.is_some() {
                    return crate::fail(&format!(
                        "bake_out.{label}: a mesh_sequence actor has no joints to bake"
                    ));
                }
                let path = path.s().map_err(|e| format!("bake_out.{label}: {e}"))?;
                let m = a.model.as_ref();
                // the pose the renderer draws, its placement folded into the top-level nodes
                let mut weights = vec![];
                let poses: Vec<Vec<crate::math::Tr>> = (start..=end)
                    .map(|f| {
                        let (w, place) = super::actor_pose_at(a, f, start, fps, clock);
                        let mut local = crate::acting::verbs::locals(m, &w);
                        for (i, tr) in local.iter_mut().enumerate() {
                            if m.parent[i].is_none() {
                                *tr = place.mul(w[i]).decomp();
                            }
                        }
                        weights.push(w.morph.clone());
                        local
                    })
                    .collect();
                // morph weights the render used (lips, blinks, source clips), frame-major per node
                let mut morph = std::collections::BTreeMap::new();
                let nodes: std::collections::BTreeSet<usize> =
                    weights.iter().flat_map(|w| w.keys().copied()).collect();
                for node in nodes {
                    let defaults = m.morph_defaults(node)?;
                    let values: Vec<f32> = weights
                        .iter()
                        .flat_map(|w| w.get(&node).unwrap_or(&defaults).clone())
                        .map(|v| v as f32)
                        .collect();
                    if !defaults.is_empty() && values.len() == poses.len() * defaults.len() {
                        morph.insert(node, values);
                    }
                }
                let (_, keys, file) = crate::model::export_animation_staged(
                    m,
                    clip,
                    (fps, None),
                    &poses,
                    false,
                    Path::new(path),
                    crate::model::AnimationOptions {
                        keep_static_bones: true,
                        morph,
                        ..Default::default()
                    },
                )
                .map_err(|e| format!("bake_out.{label}: {e}"))?;
                rows.push(arr([
                    st(label),
                    st(path),
                    st(clip),
                    num(poses.len()),
                    num(keys),
                ]));
                world_outputs.push(file.seal()?);
            }
            world_result["bake_out"] = obj([
                (
                    "cols",
                    arr(["actor", "glb", "clip", "frames", "keys"].map(st)),
                ),
                ("rows", arr(rows)),
            ]);
        }
        Ok(WorldOutputs {
            result: world_result,
            files: world_outputs,
        })
    }

    /// `trajectory_out`: per-frame actor roots and camera from the same timeline and views the
    /// renderer reads, so the numbers match the rendered frames.
    pub(super) fn write_trajectory(
        &self,
        p: &str,
        scene: &Scene,
        views: &[View],
    ) -> R<Option<Sealed>> {
        let path = Path::new(p);
        if path.symlink_metadata().is_ok_and(|m| m.is_file()) {
            let mut prior = Preview(BufReader::new(File::open(path)?));
            self.encode_trajectory(&mut prior, scene, views)
                .map_err(|e| {
                    format!(
                        "trajectory_out already exists: {p}; cannot reuse ({e}), choose a new path with --override trajectory_out=<new_path>"
                    )
                })?;
            if !prior.0.fill_buf()?.is_empty() {
                return crate::fail(&format!(
                    "trajectory_out already exists: {p}; content differs, choose a new path with --override trajectory_out=<new_path>"
                ));
            }
            return Ok(None);
        }
        let mut file = Output::new(path)?;
        self.encode_trajectory(&mut file.file, scene, views)?;
        Ok(Some(file.seal_buffered()?))
    }

    fn encode_trajectory(&self, file: &mut dyn Write, scene: &Scene, views: &[View]) -> R<()> {
        let fps = scene.fps;
        write!(
            file,
            "{{\"units\":{{\"pos\":\"m\",\"rot\":\"quat_xyzw\",\"up\":\"+Y\",\"time\":\"s\"}},\"space\":\"gltf\",\"fps\":{fps},\"frames\":["
        )?;
        for (i, view) in views.iter().enumerate() {
            let f = self.start + i;
            let tick = self.dual_clock(fps).tick(f);
            let time = tick.out_s;
            let sim_t = tick.sim_t;
            let mut actors = obj([]);
            for (a, label) in scene.actors.iter().zip(&scene.labels) {
                let place = a.timeline.at(&a.model, sim_t).1;
                let tr = place.decomp();
                let mut row = obj([
                    ("pos", nums(place.1.a())),
                    ("rot_xyzw", nums(tr.q.a())),
                    ("scale", nums(tr.s.a())),
                ]);
                if let Some(track) = &a.flight {
                    // the solver state at the time the anchor was sampled (`Timeline::at` quantizes)
                    let s = track.sample(a.timeline.quantize(sim_t));
                    row["flight"] = obj([
                        ("vel_mps", nums(s.vel.a())),
                        ("mass_kg", J::Num(s.mass)),
                        ("throttle", J::Num(s.thrust)),
                        ("rcs", nums(s.rcs_thruster_weights)),
                    ]);
                }
                actors[label.as_str()] = row;
            }
            // the camera_out row (one definition of the reported camera), minus its frame keys
            let mut camera = view.track(f, time, false);
            if let J::Obj(m) = &mut camera {
                m.remove("frame");
                m.remove("time_s");
            }
            let row = obj([
                ("frame", num(f)),
                ("time_s", J::Num(time)),
                ("actors", actors),
                ("camera", camera),
            ]);
            write!(file, "{}{}", if i == 0 { "" } else { "," }, row.dump())?;
        }
        write!(file, "]}}")?;
        Ok(())
    }
}
