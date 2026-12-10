use super::{
    Actor, Scene,
    output_plan::{Frames, OutputPlan},
    world::World,
};
use crate::{R, fail, json::*, math::*, vfx::Clock};

pub(super) struct Vfx {
    pub(super) fluid: crate::fluid2d::FluidSystem,
    pub(super) effects: crate::vfx::Effects,
}

impl Vfx {
    pub(super) fn simulate(j: &J, scene: &mut Scene, world: &World, plan: &OutputPlan) -> R<Self> {
        let World {
            ref clock,
            start,
            end,
            ..
        } = *world;
        let (w, h, fps, mem_limit) = (scene.w, scene.h, scene.fps, scene.mem_limit);
        let zero = scene.names.is_empty();
        let video = matches!(plan.frames, Some(Frames::Video(_)));
        let actors = &scene.actors;
        let resolve_bone = |actor: usize, name: Option<&str>| scene.resolve_bone(actor, name);
        let mut remaining = mem_limit - scene.budget;
        let sample_world = |actor: usize, bone: Option<usize>, offset: V, sim_t: f64| -> V {
            let Some(a) = actors.get(actor) else {
                return offset;
            };
            let (world, place) = a.timeline.at(&a.model, sim_t);
            place.pt(bone.map_or(offset, |b| world[b].pt(offset)))
        };
        let auto_bones = |actor: usize| -> Vec<usize> {
            let Some(a) = actors.get(actor) else {
                return Vec::new();
            };
            let feet: Vec<usize> = a
                .model
                .names
                .iter()
                .enumerate()
                .filter(|(_, n)| {
                    let l = n.to_ascii_lowercase();
                    l.contains("ankle")
                        || l.contains("foot")
                        || l.contains("paw")
                        || l.contains("toe")
                        || l.contains("heel")
                })
                .map(|(i, _)| i)
                .collect();
            if !feet.is_empty() {
                return feet;
            }
            a.model
                .names
                .iter()
                .enumerate()
                .filter(|(_, n)| {
                    let l = n.to_ascii_lowercase();
                    l.contains("hand") || l.contains("wrist")
                })
                .map(|(i, _)| i)
                .collect()
        };
        let fluid_cfgs = crate::fluid2d::FluidSystem::parse(j, &resolve_bone)?;
        let fluid_system = if fluid_cfgs.is_empty() {
            crate::fluid2d::FluidSystem::empty()
        } else {
            crate::fluid2d::FluidSystem::simulate(
                fluid_cfgs,
                start,
                end,
                fps,
                &clock,
                &mut remaining,
                sample_world,
            )?
        };
        let mut effects = crate::vfx::Effects::new(
            j,
            start,
            end,
            fps,
            &clock,
            &mut remaining,
            resolve_bone,
            sample_world,
            auto_bones,
        )?;
        if video
            && mem_limit - remaining + scene.names.len() * (w * h * 12 + (12 << 20))
                > scene.video_limit()
        {
            return fail("VFX and encoder exceed working memory estimate");
        }
        bake_physics(&mut scene.actors, &mut effects, start, end, fps, clock)?;
        if !zero && scene.actors.iter().any(|a| a.shell_meta.is_some()) {
            let frame_times: Vec<f64> = (start..=end).map(|f| f as f64 / fps).collect();
            for (a, dyn_cfg_opt) in scene.actors.iter_mut().zip(scene.actor_shell_cfgs.iter()) {
                let (Some(meta), Some(dyn_cfg)) = (a.shell_meta, dyn_cfg_opt) else {
                    continue;
                };
                let clock_ref = &clock;
                a.shell_states = crate::shell::simulate_shell_dynamics(
                    &a.model,
                    &meta,
                    dyn_cfg,
                    |t| {
                        let (world, place) = a.timeline.at(&a.model, clock_ref.at(t));
                        if let Some(fm) = a.model.meshes.first() {
                            place.mul(world[fm.node])
                        } else {
                            place
                        }
                    },
                    &frame_times,
                );
            }
        }
        effects.simulate(start, end, fps, &clock)?;
        Ok(Self {
            fluid: fluid_system,
            effects,
        })
    }
}

fn bake_physics(
    actors: &mut [Actor],
    effects: &mut crate::vfx::Effects,
    start: usize,
    end: usize,
    fps: f64,
    clock: &Clock,
) -> R<()> {
    let has_ramp = clock.has_speed_ramp();
    for (id, a) in actors.iter_mut().enumerate() {
        let mut requests = (0..effects.points.len())
            .filter(|&i| effects.points[i].actor == id)
            .collect::<Vec<_>>();
        requests.sort_unstable_by(|&i, &j| effects.points[i].t.total_cmp(&effects.points[j].t));
        let active = a.physics.active();
        if active {
            a.snapshots.reserve_exact(end - start + 1)
        }
        let mut next = requests.into_iter().peekable();
        let mut frame = if active { Some(start) } else { None };
        let mut tick = 0usize;
        while frame.is_some() || next.peek().is_some() {
            crate::tick()?;
            let ft = frame.map_or(f64::INFINITY, |f| {
                if has_ramp {
                    clock.at(f as f64 / fps)
                } else {
                    f as f64 / fps
                }
            });
            let pt = next.peek().map_or(f64::INFINITY, |&i| effects.points[i].t);
            let t = ft.min(pt);
            let actor_time = if has_ramp { t } else { clock.at(t) };
            if active {
                let last = (actor_time * 120. + 1e-10).floor() as usize;
                while tick <= last {
                    crate::tick()?;
                    let time = tick as f64 * crate::physics::DT;
                    let (world, place) = a.timeline.at(&a.model, time);
                    a.physics.advance(time, &world, place);
                    tick += 1;
                }
            }
            if pt == t {
                let (mut world, place) = a.timeline.at(&a.model, actor_time);
                if active {
                    a.physics.pose(&a.physics.snapshot(), &mut world, place);
                }
                while let Some(&i) = next.peek() {
                    let req = &mut effects.points[i];
                    if req.t != t {
                        break;
                    }
                    req.pos = place.pt(req.bone.map_or(req.offset, |b| world[b].pt(req.offset)));
                    req.frame = req.bone.map_or(place, |b| place.mul(world[b]));
                    next.next();
                }
            }
            if ft == t {
                a.snapshots.push(a.physics.snapshot());
                frame = frame.filter(|&f| f < end).map(|f| f + 1);
            }
        }
    }
    Ok(())
}
