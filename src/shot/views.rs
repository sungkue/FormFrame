use super::{
    Scene, SubjectFrame, View, camera, camera::light_track, evaluate_posed_camera, track_vec,
    world::World,
};
use crate::{
    R, fail,
    json::*,
    math::*,
    output::{Output, Sealed},
    render_types::{Lights, LocalLight, LocalLights, NEAR, Style},
};
use std::{io::Write, path::Path};

#[derive(Clone, Copy, PartialEq, Eq)]
enum FollowMode {
    Fixed,
    /// `follow_bone` without `follow_actor`: a three-frame average around the bone.
    Legacy,
    Damped,
    Chase,
}

/// `follow_actor` and `dof` focus, parsed before the effects so their errors come first.
#[derive(Clone, Copy)]
pub(super) struct CameraRig<'j> {
    actor: usize,
    bone: Option<usize>,
    mode: FollowMode,
    damping: f64,
    axes: [bool; 3],
    offset: V,
    chase_offset: V,
    chase_look_offset: V,
    chase_frame: &'j str,
    spring_hz: f64,
    spring_zeta: f64,
    chase_fov: f64,
    focus: Option<(usize, Option<usize>)>,
}

impl<'j> CameraRig<'j> {
    pub(super) fn parse(j: &'j J, scene: &Scene) -> R<Self> {
        let actors = &scene.actors;
        let tracking = &j["follow_actor"];
        let actor_index = tracking.u().ok().unwrap_or(tracking["actor"].opt_u(0)?);
        let bone_name = tracking["bone"].s().or_else(|_| j["follow_bone"].s()).ok();
        let following = *tracking != J::Null || bone_name.is_some();
        // a shot without actors (X17 end card) follows nothing
        let tracked = match actors.get(actor_index) {
            None if following || !actors.is_empty() => return fail("invalid follow_actor index"),
            t => t,
        };
        let bone = bone_name
            .zip(tracked)
            .map(|(n, t)| t.model.id(n))
            .transpose()?;
        let legacy = bone.is_some() && *tracking == J::Null && j["follow_damping_s"] == J::Null;
        let damping = tracking["damping_s"].opt_f(j["follow_damping_s"].opt_f(0.15)?)?;
        if damping < 0. {
            return fail("negative follow damping");
        }
        let mut axes = [true; 3];
        if tracking["axes"] != J::Null {
            let values = tracking["axes"].items()?;
            if values.len() != 3 {
                return fail("follow_actor axes needs three booleans");
            }
            for (a, v) in axes.iter_mut().zip(values) {
                *a = v.flag()?;
            }
        }
        let offset = if tracking["offset"] == J::Null {
            V::default()
        } else {
            tracking["offset"].numbers::<3>()?.into()
        };
        let has_chase = tracking["chase_offset"] != J::Null;
        let chase_offset: V = if has_chase {
            tracking["chase_offset"].numbers::<3>()?.into()
        } else {
            V::default()
        };
        let chase_look_offset: V = if tracking["look_offset"] != J::Null {
            tracking["look_offset"].numbers::<3>()?.into()
        } else {
            V::default()
        };
        let chase_frame = tracking["chase_frame"].s().unwrap_or("heading");
        if has_chase && !matches!(chase_frame, "world" | "heading" | "body") {
            return fail("follow_actor.chase_frame must be 'world', 'heading', or 'body'");
        }
        let spring_hz = tracking["spring_hz"].opt_f(3.5)?;
        let spring_zeta = tracking["spring_zeta"].opt_f(0.95)?;
        let chase_fov = tracking["fov_deg"].opt_f(32.0)?;
        let dof = &j["dof"];
        let focus = if dof["focus_actor"] != J::Null || dof["focus_bone"] != J::Null {
            let id = dof["focus_actor"].opt_u(0)?;
            Some((id, scene.resolve_bone(id, dof["focus_bone"].s().ok())?))
        } else {
            None
        };
        let mode = if has_chase {
            FollowMode::Chase
        } else if legacy {
            FollowMode::Legacy
        } else if following {
            FollowMode::Damped
        } else {
            FollowMode::Fixed
        };
        Ok(Self {
            actor: actor_index,
            bone,
            mode,
            damping,
            axes,
            offset,
            chase_offset,
            chase_look_offset,
            chase_frame,
            spring_hz,
            spring_zeta,
            chase_fov,
            focus,
        })
    }
}

pub(super) struct Tracks<'j> {
    light_keys: &'j [J],
    unity: bool,
    files: Vec<(&'static str, Output)>,
}

pub(super) struct TrackFiles {
    pub(super) result: J,
    pub(super) sealed: Vec<Sealed>,
}

impl<'j> Tracks<'j> {
    pub(super) fn open(j: &'j J, scene: &Scene) -> R<Self> {
        let (w, h, fps) = (scene.w, scene.h, scene.fps);
        let light_keys = j["light_keys"].list()?;
        for field in ["camera_keys", "light_keys"] {
            let mut previous = None;
            for key in j[field].list()? {
                let frame = key["frame"].u()?;
                if previous.is_some_and(|p| p >= frame) {
                    return fail(&format!("{field} frames must increase"));
                }
                previous = Some(frame);
            }
        }
        let space = j["track_space"].s().unwrap_or("gltf");
        let unity = match space {
            "unity" => true,
            "gltf" => false,
            _ => return fail("track_space must be gltf or unity"),
        };
        let mut tracks = Vec::new();
        for (field, name) in [
            ("camera_out", "camera_track"),
            ("light_track_out", "light_track"),
        ] {
            // a dry run writes only `trajectory_out`
            if let Ok(p) = j[field].s()
                && j["dry_run"] != J::Bool(true)
            {
                let mut file = Output::new(Path::new(p))?;
                write!(file.file, "{{\"space\":\"{space}\",\"fps\":{fps},")?;
                if field == "camera_out" {
                    write!(file.file, "\"width\":{w},\"height\":{h},")?;
                }
                write!(file.file, "\"frames\":[")?;
                tracks.push((name, file));
            }
        }
        Ok(Self {
            light_keys,
            unity,
            files: tracks,
        })
    }

    pub(super) fn close(self, j: &J, views: &[View]) -> R<TrackFiles> {
        let unity = self.unity;
        let fov_range = views
            .iter()
            .fold([f64::INFINITY, f64::NEG_INFINITY], |r, v| {
                [r[0].min(v.fov), r[1].max(v.fov)]
            });
        let mut track_result = obj([]);
        let mut staged_tracks = vec![];
        for (name, mut file) in self.files {
            write!(file.file, "]}}")?;
            track_result[name] = st(&file.path.to_string_lossy());
            file.file.flush()?;
            staged_tracks.push(file.into_sealed());
        }
        if j["camera_out"] != J::Null {
            track_result["camera_summary"] = obj([
                ("start_pos", nums(track_vec(views[0].eye, unity).a())),
                (
                    "end_pos",
                    nums(track_vec(views.last().unwrap().eye, unity).a()),
                ),
                ("fov_range", nums(fov_range)),
            ]);
        }
        Ok(TrackFiles {
            result: track_result,
            sealed: staged_tracks,
        })
    }
}

pub(super) struct Subject {
    index: usize,
    fp_rig: Option<(usize, bool, V, V)>,
}

impl Subject {
    pub(super) fn rig(j: &J, scene: &mut Scene) -> R<Self> {
        let Scene { actors, fp_cfg, .. } = scene;
        let subj_idx = j["camera"]["subject_actor"].opt_u(0)?;
        let first_person = fp_cfg.active || fp_cfg.show_gizmo || !fp_cfg.hide_meshes.is_empty();
        // X17 end card: no actor, no subject; the default camera frames the scene box
        if actors.is_empty() && j["camera"]["subject_actor"] == J::Null && !first_person {
            return Ok(Self {
                index: 0,
                fp_rig: None,
            });
        }
        if subj_idx >= actors.len() {
            return fail(&format!(
                "camera.subject_actor out of range: got {subj_idx}, the shot has {} actors (0..={})",
                actors.len(),
                actors.len().saturating_sub(1)
            ));
        }
        let fp_rig_info = if first_person {
            let (fp_bone, fp_is_eye) = camera::resolve_fp_bone(&actors[subj_idx].model, fp_cfg)?;
            let (def_fwd, def_up) = camera::fp_default_local_axes(&actors[subj_idx].model, fp_bone);
            if fp_cfg.active || !fp_cfg.hide_meshes.is_empty() {
                let (hide_m, filt_t) = camera::compute_fp_cull_masks(
                    &actors[subj_idx].model,
                    fp_bone,
                    fp_cfg.cull_self_head,
                    &fp_cfg.hide_meshes,
                );
                actors[subj_idx].fp_hide_mesh = hide_m;
                actors[subj_idx].fp_filtered_tris = filt_t;
            }
            Some((fp_bone, fp_is_eye, def_fwd, def_up))
        } else {
            None
        };
        Ok(Self {
            index: subj_idx,
            fp_rig: fp_rig_info,
        })
    }
}

pub(super) struct Lighting<'j> {
    pub(super) style: Style<'j>,
    pub(super) default_lights: bool,
    local: LocalLights,
}

impl<'j> Lighting<'j> {
    pub(super) fn parse(j: &'j J) -> R<Self> {
        Ok(Self {
            style: Style::from(j, true),
            default_lights: if j["default_lights"] == J::Null {
                true
            } else {
                j["default_lights"].flag()?
            },
            local: LocalLights::parse(j)?,
        })
    }

    pub(super) fn local_at(&self, scene: &Scene, world: &World, f: usize) -> R<Vec<LocalLight>> {
        let (actors, fps) = (&scene.actors, scene.fps);
        let tick = world.dual_clock(fps).tick(f);
        let mut poses = std::collections::BTreeMap::new();
        // the same frame as the directional light of these light_keys (`Views::shoot`)
        let key_f = tick.fx_key_frame.round() as usize;
        let mut lights = self.local.resolve(key_f, |index, bone| {
            let actor = actors.get(index).ok_or("light attach_actor out of range")?;
            let (world, place) = poses
                .entry(index)
                .or_insert_with(|| actor.timeline.at(&actor.model, tick.sim_t));
            if let Some(bone) = bone {
                let id = actor.model.id(bone)?;
                Ok(place.mul(world[id]))
            } else {
                Ok(*place)
            }
        })?;
        world.world_fx.apply_lights(f, &mut lights);
        Ok(lights)
    }
}

pub(super) struct Views {
    /// For motion blur only, never an exported or measured frame.
    pub(super) before_start: Option<View>,
    pub(super) views: Vec<View>,
    pub(super) fp_views: Vec<Option<View>>,
    pub(super) qa_samples: Vec<crate::framing::FrameCameraSample>,
    /// `camera.subject_actor`.
    pub(super) subject: usize,
    pub(super) focus_source: FocusSource,
    /// `result.auto.camera` (`camera_moves::auto_entry`), only when the auto camera framed the shot.
    pub(super) auto: Option<J>,
    pub(super) coverage: Option<crate::coverage::Coverage>,
}

/// What set `View::focus`, the DOF focus unless `dof.focus_distance` is given. Reported in `result.auto.dof_focus_m`.
#[derive(Clone, Copy)]
pub(super) enum FocusSource {
    Track,
    /// Distance from the eye to the point it aims at: `camera.target`, or the auto-framing target.
    CameraTarget,
    /// Distance to the `follow_actor.look_offset` point of the chase camera.
    FollowActor,
    /// Fixed 1 m in front of the first-person eye.
    FirstPerson,
    /// Depth of `dof.focus_actor` (at `dof.focus_bone`), every frame.
    FocusActor,
    /// The coverage cut's subject (and `rack`), set after every other camera stage.
    Coverage,
}

impl FocusSource {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::CameraTarget => "camera.target",
            Self::Track => "focus_keys",
            Self::FollowActor => "follow_actor",
            Self::FirstPerson => "first_person",
            Self::FocusActor => "focus_actor",
            Self::Coverage => "coverage",
        }
    }
}

impl Views {
    pub(super) fn shoot(
        j: &J,
        scene: &Scene,
        world: &World,
        (rig, subject): (CameraRig, Subject),
        lighting: &Lighting,
        tracks: &mut Tracks,
        kicks: &[crate::vfx::Kick],
    ) -> R<Self> {
        let Scene {
            ref actors,
            ref film,
            ref fp_cfg,
            camera_keys,
            explicit_camera,
            fps,
            lo,
            hi,
            env_far,
            ..
        } = *scene;
        let (center, radius) = super::scene::bounds_sphere(lo, hi);
        let (sw, sh) = scene.render_size();
        let World {
            ref clock,
            start,
            end,
            ..
        } = *world;
        let CameraRig {
            actor: actor_index,
            bone,
            mode,
            damping,
            axes,
            offset,
            chase_offset,
            chase_look_offset,
            chase_frame,
            spring_hz,
            spring_zeta,
            chase_fov,
            focus,
        } = rig;
        let keys_focus = j["dof"]["focus_keys"].list()?;
        let (subj_idx, fp_rig_info) = (subject.index, subject.fp_rig);
        let (style, keys, unity) = (lighting.style, tracks.light_keys, tracks.unity);
        let tracking = &j["follow_actor"];
        let chase_near = camera::near_clip(&j["camera"], NEAR)?;
        let mut views = Vec::with_capacity(end - start + 1);
        let mut fp_views: Vec<Option<View>> = Vec::with_capacity(end - start + 1);
        let mut qa_samples = Vec::with_capacity(end - start + 1);
        let mut prev_dir: Option<V> = None;
        let scene_bounds = (V::from(lo), V::from(hi));
        let sh_idx_opt = if j["camera"]["shoulder_actor"] != J::Null {
            let idx = j["camera"]["shoulder_actor"].u()?;
            if idx >= actors.len() {
                return fail(&format!(
                    "camera.shoulder_actor out of range: got {idx}, the shot has {} actors",
                    actors.len()
                ));
            }
            Some(idx)
        } else if actors.len() > 1 && subj_idx == 0 {
            Some(1)
        } else if actors.len() > 1 {
            Some(0)
        } else {
            None
        };
        // CameraRig::parse checked the index whenever the camera follows (the only callers below)
        let position = |f: usize| {
            let tracked = &actors[actor_index];
            let (world, place) = tracked
                .timeline
                .at(&tracked.model, clock.at(f as f64 / fps));
            place.pt(bone.map_or(V::default(), |id| world[id].1))
        };
        let origin = if mode != FollowMode::Fixed {
            position(0)
        } else {
            V::default()
        };
        // I9 camera order: auto start framing (camera open), camera.move, legacy shake, kicks, coverage focus
        let (auto_frame, moves, track) = {
            use super::camera_moves::{MoveKind, default_framing, default_move, follow_track};
            let framed: Vec<usize> = if scene.auto.camera {
                let finite = |s: &&usize| scene.actor_bounds[**s].0.0.is_finite();
                scene.subjects.iter().filter(finite).copied().collect()
            } else {
                vec![]
            };
            let pose = |s: usize, f: usize| {
                let a = &actors[s];
                a.timeline.at(&a.model, clock.at(f as f64 / fps))
            };
            let mut moves = super::camera_moves::parse_moves(&j["camera"]["move"], start, end)?;
            // the followed actor (the first auto subject, else camera.subject_actor): its floor path, pelvis else
            // placement, frames start..=end; only an auto camera or a follow move reads it
            let lead = framed
                .first()
                .copied()
                .or((!actors.is_empty()).then_some(subj_idx));
            let path: Vec<V> = match lead {
                Some(s)
                    if !framed.is_empty() || moves.iter().any(|m| m.kind == MoveKind::Follow) =>
                {
                    (start..=end)
                        .map(|f| {
                            let (w, place) = pose(s, f);
                            let p = actors[s]
                                .timeline
                                .body
                                .pelvis
                                .map_or(place.1, |i| place.pt(w[i].1));
                            V(p.0, 0., p.2)
                        })
                        .collect()
                }
                _ => vec![],
            };
            if let ([s0, ..], true) = (framed.as_slice(), moves.is_empty()) {
                let travel = path.iter().map(|p| (*p - path[0]).len()).fold(0., f64::max);
                let (lo, hi) = scene.actor_bounds[*s0];
                moves.extend(default_move(
                    travel,
                    (hi.1 - lo.1).max(0.25),
                    start,
                    end,
                    fps,
                ));
            }
            let track = follow_track(&moves, &path, start, fps);
            let fr = if framed.is_empty() {
                None
            } else {
                let fov = j["fov_deg"].opt_f(38.)?;
                // each subject's posed box over the shot's frames, in the frame the follow carries
                let frames: Vec<SubjectFrame> = framed
                    .iter()
                    .map(|&s| {
                        let mut bounds = None;
                        for f in start..=end {
                            crate::system::check_canceled()?;
                            let (w, place) = pose(s, f);
                            let (lo, hi) = crate::coverage::mesh_box(&actors[s].model, &w, place);
                            let off = track.get(f - start).copied().unwrap_or_default();
                            bounds = crate::coverage::hull(
                                bounds
                                    .into_iter()
                                    .flat_map(|(a, b)| [a, b])
                                    .chain([lo - off, hi - off]),
                            );
                        }
                        let (lo, hi) = bounds.unwrap_or(scene.actor_bounds[s]);
                        let (w, place) = pose(s, start);
                        let a = &actors[s];
                        Ok(SubjectFrame::from_actor(
                            &a.model,
                            &a.timeline.body,
                            &w,
                            place,
                            lo,
                            hi,
                            None,
                        ))
                    })
                    .collect::<R<_>>()?;
                let aspect = sw.max(1) as f64 / sh.max(1) as f64;
                Some(default_framing(&frames, aspect, fov, None))
            };
            (fr.map(|fr| (fr, framed)), moves, track)
        };
        let coverage = crate::coverage::Coverage::parse(j, &scene.labels, fps)?;
        let cast: Vec<crate::acting::CastRef> = if coverage.is_some() {
            actors
                .iter()
                .zip(&scene.labels)
                .map(|(a, label)| crate::acting::CastRef {
                    label: label.as_str(),
                    model: &a.model,
                    timeline: &a.timeline,
                })
                .collect()
        } else {
            Vec::new()
        };
        let subject_at = |t| {
            SubjectFrame::at(
                j,
                subj_idx,
                sh_idx_opt,
                t,
                &scene.actor_bounds,
                scene_bounds,
                |i| (&actors[i].model, &actors[i].timeline),
            )
        };
        let box_subject = SubjectFrame::from_bounds(center, radius);
        let camera_at = |f, eval_f, follow, subject: &SubjectFrame, auto| {
            evaluate_posed_camera(
                j,
                eval_f,
                fps,
                subject,
                follow,
                sw,
                sh,
                auto,
                &moves,
                &|i| {
                    actors
                        .get(i)
                        .map(|a| super::actor_pose_at(a, f, start, fps, clock))
                },
            )
        };
        let follow_reference =
            if *tracking != J::Null && !explicit_camera && mode == FollowMode::Damped {
                camera_at(0, 0., V::default(), &subject_at(clock.at(0.))?, None)?.target
            } else if *tracking != J::Null {
                camera_at(0, 0., V::default(), &box_subject, None)?.target
            } else {
                origin
            };
        let mut damped = origin;
        let mut prev_follow_frame = 0.;
        let mut chase_ticks = 0;
        let lock_axes = |p: V, initial: V| {
            let (a, b) = (p.a(), initial.a());
            V::from(std::array::from_fn(|k| if axes[k] { a[k] } else { b[k] }))
        };
        let chase_desired = |f: usize| -> (V, V) {
            let tracked = &actors[actor_index];
            let (world, place) = tracked
                .timeline
                .at(&tracked.model, clock.at(f as f64 / fps));
            let anchor = place.pt(bone.map_or(V::default(), |id| world[id].1));
            let q_actor =
                bone.map_or_else(|| place.decomp().q, |id| place.mul(world[id]).decomp().q);
            let rot_vec = |v: V| -> V {
                match chase_frame {
                    "world" => v,
                    "body" => q_actor.rot(v),
                    _ => {
                        let f_w = q_actor.rot(V(0.0, 0.0, -1.0));
                        let f_xz = V(f_w.0, 0.0, f_w.2);
                        let fwd = if f_xz.len() > 1e-4 {
                            f_xz.unit()
                        } else {
                            V(0.0, 0.0, -1.0)
                        };
                        let right = fwd.cross(V::Y).unit();
                        right * v.0 + V::Y * v.1 + (-fwd) * v.2
                    }
                }
            };
            (
                anchor + rot_vec(chase_offset),
                anchor + rot_vec(chase_look_offset),
            )
        };
        let (init_eye, init_tgt) = if mode == FollowMode::Chase {
            chase_desired(0)
        } else {
            (V::default(), V::default())
        };
        let mut eye_spring = crate::physics::Spring {
            u: init_eye,
            du: V::default(),
        };
        let mut tgt_spring = crate::physics::Spring {
            u: init_tgt,
            du: V::default(),
        };
        let first_view = if film.lens.is_some_and(|lens| lens.motion_blur.is_some()) {
            start.saturating_sub(1)
        } else {
            start
        };
        let mut before_start = None;
        let dual_clock = world.dual_clock(fps);
        for f in (if matches!(mode, FollowMode::Damped | FollowMode::Chase) {
            0
        } else {
            first_view
        })..=end
        {
            crate::system::check_canceled()?;
            let tick = dual_clock.tick(f);
            let eval_f = tick.fx_key_frame;
            let follow = match mode {
                FollowMode::Chase => {
                    if f > 0 {
                        let (d_eye, d_tgt) = chase_desired(f);
                        // Count whole world-clock ticks once. Rounding each frame up advances
                        // the spring even at zero speed and adds ticks at fractional rates.
                        let ticks =
                            crate::keys::frame(eval_f / fps, 1. / crate::physics::DT) as usize;
                        for _ in chase_ticks..ticks {
                            eye_spring.drive(d_eye, V::default(), spring_hz, spring_zeta, 0.0);
                            tgt_spring.drive(
                                d_tgt,
                                V::default(),
                                spring_hz * 1.15,
                                spring_zeta,
                                0.0,
                            );
                        }
                        chase_ticks = ticks;
                    }
                    V::default()
                }
                FollowMode::Legacy => {
                    (position(f.saturating_sub(1))
                        + position(f) * 2.
                        + position(f.saturating_add(1)))
                        * 0.25
                        - origin
                }
                FollowMode::Damped => {
                    let alpha =
                        crate::framing::follow_alpha(eval_f - prev_follow_frame, fps, damping);
                    prev_follow_frame = eval_f;
                    damped = damped.lerp(position(f), alpha);
                    lock_axes(damped - follow_reference, V::default()) + offset
                }
                FollowMode::Fixed => V::default(),
            };
            if f < first_view {
                continue;
            }
            let sample_view = || -> R<_> {
                let fp_view_opt = if let Some((fp_bone, fp_is_eye, def_fwd, def_up)) = fp_rig_info {
                    let (ws_fp, ps_fp) =
                        super::actor_pose_at(&actors[subj_idx], f, start, fps, clock);
                    Some(camera::evaluate_first_person(
                        &ws_fp, ps_fp, fp_bone, fp_is_eye, fp_cfg, def_fwd, def_up, center, radius,
                        sw, sh,
                    )?)
                } else {
                    None
                };
                let mut coverage_cut = false;
                let follow = track
                    .get(f.saturating_sub(start))
                    .map_or(follow, |&t| follow + t);
                let view = if fp_cfg.active {
                    fp_view_opt.unwrap()
                } else if let Some(cov) = &coverage {
                    let (v, cut) =
                        cov.view(f, clock, &cast, sw, sh, chase_near, end, center, radius)?;
                    coverage_cut = cut;
                    if moves.is_empty() {
                        v
                    } else {
                        let (eye, target) = super::camera_moves::apply_moves(
                            &moves,
                            v.eye,
                            v.target,
                            eval_f,
                            fps,
                            &box_subject,
                        )?;
                        let (eye, target) = (eye + follow, target + follow);
                        camera::look_at(eye, target, V::Y, v.fov, v.near, center, radius, sw, sh)?
                    }
                } else if mode == FollowMode::Chase {
                    camera::look_at(
                        lock_axes(eye_spring.u, init_eye),
                        lock_axes(tgt_spring.u, init_tgt),
                        V::Y,
                        chase_fov,
                        chase_near,
                        center,
                        radius,
                        sw,
                        sh,
                    )?
                } else if !explicit_camera && !actors.is_empty() {
                    let subj = subject_at(tick.sim_t)?;
                    let auto = auto_frame.as_ref().map(|(fr, _)| fr);
                    camera_at(f, eval_f, follow, &subj, auto)?.fit_depth(center, radius, 0.)
                } else {
                    camera_at(f, eval_f, follow, &box_subject, None)?
                };
                Ok((view, fp_view_opt, coverage_cut))
            };
            let (mut view, fp_view_opt, coverage_cut) = match sample_view() {
                // The preceding camera is optional. Only requested frames need a valid view.
                Err(_) if f < start => continue,
                result => result?,
            };
            for k in kicks {
                k.apply(&mut view, tick.fx_t, fps);
            }
            if f < start {
                before_start = Some(view);
                continue;
            }
            let step_cut = camera_keys
                .iter()
                .any(|k| k["frame"].u().ok() == Some(f) && k["curve"].s().ok() == Some("step"))
                || camera_keys.windows(2).any(|kw| {
                    kw[0]["curve"].s().ok() == Some("step") && kw[1]["frame"].u().ok() == Some(f)
                });
            let cur_dir = (view.target - view.eye).unit();
            let angle_cut =
                prev_dir.is_some_and(|pd| pd.dot(cur_dir).clamp(-1.0, 1.0).acos() > 0.61);
            prev_dir = Some(cur_dir);
            qa_samples.push(crate::framing::FrameCameraSample {
                frame: f,
                source_frame: f,
                view,
                cut_before: f > start && (step_cut || angle_cut || coverage_cut),
            });
            if let Some(cov) = &coverage {
                cov.focus(&mut view, f, clock, &cast)?;
            }

            if let Some((id, bone)) = focus {
                let (world, place) = super::actor_pose_at(&actors[id], f, start, fps, clock);
                view.focus = view
                    .space(place.pt(bone.map_or(V::default(), |id| world[id].1)))
                    .2
                    .max(NEAR);
            }
            if !keys_focus.is_empty() {
                view.focus = super::direct::focus(keys_focus, f)?;
            }
            let light_f = eval_f.round() as usize;
            let mut base = if lighting.default_lights {
                Lights::preset(style, film.exposure, view.basis(), film.pbr)
            } else {
                Lights::zero(film.exposure, view.basis())
            };
            // The sun replaces the key light under the keys, so keys that leave the key light alone keep it.
            if let Some(atmo) = film.atmosphere {
                let v = |c: [f32; 3]| V(f64::from(c[0]), f64::from(c[1]), f64::from(c[2]));
                let alt = atmo.observer_altitude(view.eye.1);
                base.dir[0] = v(atmo.sun_dir).unit();
                base.color[0] = v(atmo.sun_color_at(alt));
                base.intensity[0] = atmo.sun_intensity_at(alt);
                // PBR ambient scales the sky probe; stylized rigs and other backdrops keep their own fill.
                if film.pbr && film.sky_atmosphere().is_some() {
                    base.ambient = base.ambient * atmo.fill_scale_at(alt);
                }
            }
            let rig = base.evaluate(keys, light_f)?;
            // Without keys or sun the default rig is rebuilt from the view at render time.
            if !lighting.default_lights || film.atmosphere.is_some() || !keys.is_empty() {
                view.lights = Some(rig);
            }
            for (name, file) in &mut tracks.files {
                let time = f as f64 / fps;
                let row = if *name == "camera_track" {
                    view.track(f, time, unity)
                } else {
                    let mut row = light_track(rig, f, time, unity);
                    LocalLights::write_track(&lighting.local_at(scene, world, f)?, &mut row, unity);
                    row
                };
                write!(
                    file.file,
                    "{}{}",
                    if f == start { "" } else { "," },
                    row.dump()
                )?;
            }
            if env_far > 0.0 {
                view = view.fit_depth(center, radius, env_far);
            }
            views.push(view);
            fp_views.push(fp_view_opt);
        }
        // the same precedence as the view choice above, with the focus actor applied last
        let focus_source = if !keys_focus.is_empty() {
            FocusSource::Track
        } else if coverage.is_some() {
            FocusSource::Coverage
        } else if focus.is_some() {
            FocusSource::FocusActor
        } else if fp_cfg.active {
            FocusSource::FirstPerson
        } else if mode == FollowMode::Chase {
            FocusSource::FollowActor
        } else {
            FocusSource::CameraTarget
        };
        let auto = auto_frame
            .map(|(fr, framed)| super::camera_moves::auto_entry(&fr, &framed, &moves, &views, fps));
        Ok(Self {
            before_start,
            views,
            fp_views,
            qa_samples,
            subject: subj_idx,
            focus_source,
            auto,
            coverage,
        })
    }
}
