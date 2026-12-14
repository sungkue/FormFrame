use super::Actor;
use crate::{
    R,
    ext::{self, PhysicsActorState, PhysicsFrameSample, PhysicsMotion, PhysicsStepHook},
    fail,
    json::*,
    math::*,
    physics::Physics,
    vfx::Clock,
};
use std::{collections::BTreeMap, ops::RangeInclusive, sync::Arc};

#[derive(Default)]
pub(super) struct Output {
    pub passes: BTreeMap<String, Arc<dyn ext::PreparedRenderShot>>,
    pub telemetry: Vec<(String, J)>,
}

/// Sample on the actor clock. A held output frame never advances a spring or consumes another impulse.
fn sample(a: &Actor, spec: &J, fps: f64, count: usize, budget: usize) -> R<PhysicsMotion> {
    let model = a.model.clone();
    let vertices = model.meshes.iter().map(|m| m.verts.len()).sum::<usize>();
    let stride = vertices.div_ceil(budget.max(1)).max(1);
    let mut frames = Vec::with_capacity(count);
    let mut skin = Vec::new();
    let mut springs = a
        .physics
        .active()
        .then(|| Physics::new(spec, &model))
        .transpose()?;
    let mut tick = 0;
    for f in 0..count {
        crate::system::check_canceled()?;
        let t = f as f64 / fps;
        let (mut pose, place) = a.timeline.at(&model, t);
        let secondary = if let Some(s) = springs.as_mut() {
            while tick as f64 * crate::physics::DT <= t + 1e-10 {
                let at = tick as f64 * crate::physics::DT;
                let (w, p) = a.timeline.at(&model, at);
                s.advance(at, &w, p, &model)?;
                tick += 1;
            }
            let state = s.snapshot();
            s.pose(&state, &mut pose, place);
            Some((s, state))
        } else {
            None
        };
        if budget > 0 {
            let mut points = Vec::with_capacity(budget.min(vertices));
            let mut base = 0;
            for (mid, mesh) in model.meshes.iter().enumerate() {
                let first = (stride - base % stride) % stride;
                let indices = (first..mesh.verts.len()).step_by(stride);
                if let Some((p, state)) = &secondary
                    && spec["cloth_sway"] != J::Null
                {
                    let mut verts = mesh.skin(&pose);
                    for v in &mut verts {
                        *v = place.pt(*v);
                    }
                    p.cloth(state, mid, &pose, place, &mut verts);
                    points.extend(indices.map(|i| verts[i]));
                } else {
                    points.extend(
                        mesh.skin_indices(&pose, indices)
                            .into_iter()
                            .map(|x| place.pt(x)),
                    );
                }
                base += mesh.verts.len();
            }
            skin.push(points);
        }
        frames.push((pose, place));
    }
    Ok(PhysicsMotion {
        model,
        frames,
        skin,
    })
}

pub(super) fn solve(
    j: &J,
    actors: &mut [Actor],
    specs: &[&J],
    labels: &[String],
    fps: f64,
    clock: &Clock,
    range: RangeInclusive<usize>,
) -> R<Output> {
    let mut out = Output::default();
    let Some(reg) = ext::current() else {
        return Ok(out);
    };
    let (motion, live): (Vec<_>, Vec<_>) = reg
        .physics_hooks()
        .iter()
        .filter(|h| !h.anchors_only())
        .filter(|h| h.shot_field().is_none_or(|k| j[k] != J::Null))
        .partition(|h| h.uses_motion());
    if !motion.is_empty() {
        let count = ((clock.at(*range.end() as f64 / fps) * fps).ceil() as usize).saturating_add(1);
        let mut bytes = 0usize;
        let mut cast = Vec::with_capacity(actors.len());
        for (i, actor) in actors.iter().enumerate() {
            let samples = motion
                .iter()
                .map(|h| h.skin_budget(j, i))
                .max()
                .unwrap_or(0);
            let per_pose = actor.model.rest.len() * size_of::<M>()
                + 192
                + samples.saturating_mul(size_of::<V>());
            bytes = bytes.saturating_add(per_pose.saturating_mul(count));
            if bytes > crate::system::mem_budget_bytes() / 2 {
                return fail("coupled pose samples exceed the shot memory budget");
            }
            cast.push(Arc::new(sample(actor, specs[i], fps, count, samples)?));
        }
        ext::with_motion(cast, || -> R<()> {
            for h in motion {
                let prepared = h.prepare_motion(j, labels, fps)?;
                for (a, b) in actors.iter_mut().zip(prepared.actors) {
                    if let Some(delta) = b.correction {
                        a.timeline.apply_correction(delta);
                    }
                    if b.pose.is_some() {
                        a.timeline.physics_pose = b.pose;
                    }
                    if b.air.is_some() {
                        a.physics.coupled_air = b.air;
                    }
                }
                if let (Some(field), Some(pass)) = (h.shot_field(), prepared.render) {
                    out.passes.insert(field.to_owned(), pass);
                }
            }
            Ok(())
        })?;
    }
    if !live.is_empty() {
        out.telemetry = step(j, actors, labels, fps, clock, range, &live)?;
    }
    Ok(out)
}

fn step(
    j: &J,
    actors: &mut [Actor],
    labels: &[String],
    fps: f64,
    clock: &Clock,
    range: RangeInclusive<usize>,
    hooks: &[&Arc<dyn PhysicsStepHook>],
) -> R<Vec<(String, J)>> {
    let mut telemetry = vec![J::Null; hooks.len()];
    let rest: Vec<Vec<V>> = actors
        .iter()
        .map(|a| {
            let w = a.model.world(&a.model.rest);
            a.model.meshes.iter().flat_map(|m| m.skin(&w)).collect()
        })
        .collect();
    let mut velocity = vec![V::default(); actors.len()];
    let mut offset = velocity.clone();
    let mut paths = vec![Vec::new(); actors.len()];
    for f in 0..=*range.end() {
        crate::system::check_canceled()?;
        let t = clock.at(f as f64 / fps);
        let dt = if f == 0 {
            0.
        } else {
            (t - clock.at((f - 1) as f64 / fps)).max(0.)
        };
        let frame = PhysicsFrameSample {
            frame: f,
            time_s: t,
            dt_s: dt,
            substep_hz: fps,
        };
        let mut verts = Vec::with_capacity(actors.len());
        let mut roots = Vec::with_capacity(actors.len());
        for (i, a) in actors.iter().enumerate() {
            offset[i] = offset[i] + velocity[i] * dt;
            if dt > 0. || f == 0 {
                paths[i].push((t, offset[i]));
            }
            let (w, mut root) = a.timeline.at(&a.model, t);
            root.1 = root.1 + offset[i];
            roots.push(root);
            verts.push(
                a.model
                    .meshes
                    .iter()
                    .flat_map(|m| m.skin(&w))
                    .map(|v| root.pt(v))
                    .collect::<Vec<_>>(),
            );
        }
        let states: Vec<_> = labels
            .iter()
            .enumerate()
            .map(|(i, label)| PhysicsActorState {
                label,
                world_verts: &verts[i],
                rest_verts: &rest[i],
                root_transform: roots[i],
            })
            .collect();
        for (h, records) in hooks.iter().zip(&mut telemetry) {
            let result = h.step(j, &frame, &states)?;
            if range.contains(&f)
                && let Some(data) = result.telemetry
            {
                records.push(obj([("frame", num(f)), ("data", data)]))?;
            }
            if dt == 0. && f != 0 {
                continue;
            }
            for (i, impulse) in result.actor_impulses {
                if i >= actors.len() || !impulse.len().is_finite() {
                    return fail("invalid actor impulse");
                }
                let mass = h.mass_kg(i);
                if !mass.is_finite() || mass <= 0. {
                    return fail("invalid actor mass");
                }
                velocity[i] = velocity[i] + impulse * (1. / mass);
            }
        }
    }
    for (a, path) in actors.iter_mut().zip(paths) {
        if !path.iter().any(|(_, d)| d.len() > 0.) {
            continue;
        }
        a.timeline.apply_correction(Arc::new(move |t| {
            let k = path.partition_point(|(at, _)| *at < t).min(path.len() - 1);
            let (s, p) = path[k.saturating_sub(1)];
            let (e, q) = path[k];
            let u = ((t - s) / (e - s).max(1e-12)).clamp(0., 1.);
            Tr {
                t: p.lerp(q, u),
                ..Default::default()
            }
            .mat()
        }));
    }
    Ok(hooks
        .iter()
        .zip(telemetry)
        .filter(|(_, v)| *v != J::Null)
        .map(|(h, rows)| {
            (
                h.name().to_owned(),
                obj([("telemetry", obj([(h.name(), rows)]))]),
            )
        })
        .collect())
}
