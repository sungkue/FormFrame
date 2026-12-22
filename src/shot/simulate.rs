use super::{
    Actor, Scene,
    output_plan::{Frames, OutputPlan},
    world::World,
};
use crate::{R, fail, json::*, math::*, vfx::Clock};

pub(super) struct Vfx {
    pub(super) fluid: crate::fluid2d::FluidSystem,
    pub(super) effects: crate::vfx::Effects,
    /// One `result.drape` row per loose sheet.
    pub(super) drapes: Vec<J>,
    /// What went wrong with them.
    pub(super) drape_faults: Vec<String>,
}

/// 120 Hz ticks between two poses a loose sheet is solved against.
fn sheet_interval(fps: f64) -> usize {
    ((120. / fps).round() as usize).clamp(1, 5)
}

/// Lets every `actors[].drape` sheet fall on the other actors, over the whole performance up to
/// `end`, and keeps its shape of each output frame. `springs` holds the spring bones of each actor at
/// every `sheet_interval`.
fn drape(
    scene: &mut Scene,
    (start, end): (usize, usize),
    clock: &Clock,
    springs: &[Vec<crate::physics::State>],
) -> R<(Vec<J>, Vec<String>)> {
    let fps = scene.fps;
    let interval = sheet_interval(fps);
    let (mut rows, mut faults) = (vec![], vec![]);
    for id in 0..scene.actors.len() {
        if !scene.actors[id].physics.has_sheet() {
            continue;
        }
        let mut snapshots = std::mem::take(&mut scene.actors[id].snapshots);
        let spec = &scene.specs[id]["drape"]["collide"];
        let on: Vec<usize> = if *spec == J::Null {
            (0..scene.actors.len()).filter(|&i| i != id).collect()
        } else {
            let list = spec.items()?.iter();
            list.map(|v| super::sensors::actor_ref(v, &scene.labels, "drape.collide"))
                .collect::<R<_>>()?
        };
        // a sheet does not rest on another sheet, whose shape is not in its pose
        let on: Vec<usize> = (on.into_iter())
            .filter(|&i| !scene.actors[i].physics.has_sheet())
            .collect();
        let names: Vec<String> = on.iter().map(|&i| scene.labels[i].clone()).collect();
        let on: Vec<(&Actor, &[crate::physics::State])> = on
            .iter()
            .map(|&i| (&scene.actors[i], &springs[i][..]))
            .collect();
        let pose = |t: f64| -> Vec<V> {
            let mut out = vec![];
            for (a, springs) in &on {
                let (mut world, place) = a.timeline.at(&a.model, t);
                let key = (t * 120.).round() as usize / interval;
                if let Some(state) = springs.get(key).or(springs.last()) {
                    a.physics.pose(state, &mut world, place);
                }
                for mesh in &a.model.meshes {
                    out.extend(mesh.skin(&world).into_iter().map(|p| place.pt(p)));
                }
            }
            out
        };
        let mut base = 0;
        let mut groups = vec![];
        for (a, _) in &on {
            let mut tris = vec![];
            for mesh in &a.model.meshes {
                tris.extend(mesh.triangles.iter().map(|t| t.map(|i| base + i)));
                base += mesh.verts.len();
            }
            groups.push(tris);
        }
        let mut colliders = crate::physics::drape::Colliders::new(groups, &pose(0.));
        let own = &scene.actors[id];
        let placed = |t: f64| -> Vec<Vec<V>> {
            let (world, place) = own.timeline.at(&own.model, t);
            let skins = own.model.meshes.iter().map(|m| m.skin(&world));
            skins
                .map(|s| s.into_iter().map(|p| place.pt(p)).collect())
                .collect()
        };
        let times: Vec<f64> = (start..=end).map(|f| clock.at(f as f64 / fps)).collect();
        let (world, place) = own.timeline.at(&own.model, 0.);
        let mirror = place.winding() * own.model.meshes[0].winding(&world);
        let film = &scene.film;
        let stage = crate::physics::drape::Stage {
            times: &times,
            interval,
            names: &names,
            floor: film.floor_y.unwrap_or(scene.lo[1]),
            wind: None,
            mirrored: mirror < 0.,
            placed: &placed,
            pose: &pose,
        };
        let row = own.physics.drape(&mut colliders, &stage, &mut snapshots);
        scene.actors[id].snapshots = snapshots;
        let (mut row, wrong) = row?;
        let label = &scene.labels[id];
        faults.extend(
            (wrong.into_iter()).map(|(i, w)| format!("drape '{label}' (frame {}): {w}", start + i)),
        );
        row["actor"] = st(label);
        rows.push(row);
    }
    Ok((rows, faults))
}

impl Vfx {
    pub(super) fn simulate(
        j: &J,
        scene: &mut Scene,
        world: &World,
        plan: &OutputPlan,
        load: crate::ops::Load<'_>,
    ) -> R<Self> {
        let World {
            ref clock,
            start,
            end,
            ..
        } = *world;
        let (fps, mem_limit) = (scene.fps, scene.mem_limit);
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
            actors
                .get(actor)
                .map_or_else(Vec::new, |a| crate::vfx::contact_bones(&a.model))
        };
        // built on the first `spawn.shape: "mesh"` draw of each (actor, match)
        let tables: std::cell::RefCell<
            std::collections::BTreeMap<(usize, Option<String>), Surface>,
        > = Default::default();
        let surface =
            |actor: usize, pattern: Option<&str>, t: f64, seed: u32| -> Option<(V, V, f64, f64)> {
                let a = actors.get(actor)?;
                let mut tables = tables.borrow_mut();
                let (rest, table) = tables
                    .entry((actor, pattern.map(str::to_owned)))
                    .or_insert_with(|| surface_table(&a.model, pattern));
                let total = table.last()?.2;
                if total <= 0. {
                    return None;
                }
                let mut s = seed;
                let pick = crate::vfx::random(&mut s) * total;
                let (mid, ti, _) =
                    table[table.partition_point(|e| e.2 <= pick).min(table.len() - 1)];
                // uniform on the triangle
                let (r1, r2) = (
                    crate::vfx::random(&mut s).sqrt(),
                    crate::vfx::random(&mut s),
                );
                let blend =
                    |p: [V; 3]| p[0] * (1. - r1) + p[1] * (r1 * (1. - r2)) + p[2] * (r1 * r2);
                let mesh = &a.model.meshes[mid];
                let tri = mesh.triangles[ti];
                let actor_t = clock.world_to_actor(t);
                let (world, place) = a.timeline.at(&a.model, actor_t);
                let posed = mesh.skin_indices(&world, tri.into_iter());
                let p = [posed[0], posed[1], posed[2]];
                let normal = place.normal((p[1] - p[0]).cross(p[2] - p[0]));
                let (h, th) = a.paint.as_ref().map_or((0., 0.), |m| {
                    let h = m.erosion_noise(mid).map_or(0., |n| {
                        crate::material::erosion_field(blend(tri.map(|i| rest[mid][i])), n)
                    });
                    let keyed = a
                        .mat_keys
                        .evaluate(mid, crate::keys::frame(actor_t, fps))
                        .erosion;
                    let paint = m.paint_desc(mid);
                    // the cut-off material.rs erodes at: th = e(1 + 2 soft) - soft
                    let soft = paint.erosion_softness.max(1e-4);
                    (h, keyed.unwrap_or(paint.erosion) * (1. + 2. * soft) - soft)
                });
                Some((place.pt(blend(p)), normal, h, th))
            };
        let mut fluid_cfgs = crate::fluid2d::FluidSystem::parse(j, &resolve_bone)?;
        if !zero
            && !scene.has_optics
            && j["dry_run"] != J::Bool(true)
            && j["renderer"]
                .s()
                .ok()
                .unwrap_or_else(|| crate::system::default_renderer())
                != "cpu"
        {
            for layer in &mut fluid_cfgs {
                layer.compute_allowed = layer.volumetric;
            }
        }
        let fluid_system = if fluid_cfgs.is_empty() {
            crate::fluid2d::FluidSystem::empty()
        } else {
            let terra = world.physics.passes.get("terra_fsi").filter(|_| {
                j["physics_link"] != J::Bool(false)
                    && (j["terra_fsi"]["smoke"] != J::Null || j["terra_fsi"]["wind"] != J::Null)
            });
            let sample_air = |t, p| terra.and_then(|pass| pass.fluid_air(t, p));
            crate::fluid2d::FluidSystem::simulate(
                fluid_cfgs,
                start,
                end,
                fps,
                clock,
                &mut remaining,
                sample_world,
                terra.map(|_| &sample_air as _),
            )?
        };
        let mut effects = crate::vfx::Effects::new(
            j,
            (&scene.labels, &world.impacts),
            start,
            end,
            fps,
            clock,
            &mut remaining,
            resolve_bone,
            sample_world,
            auto_bones,
            surface,
            load,
        )?;
        if video && mem_limit - remaining + plan.encoder_bytes > scene.video_limit() {
            return fail("VFX and encoder exceed working memory estimate");
        }
        let springs = bake_physics(&mut scene.actors, &mut effects, start, end, fps, clock)?;
        let (drapes, drape_faults) = drape(scene, (start, end), clock, &springs)?;
        if !zero && scene.actors.iter().any(|a| a.shell_meta.is_some()) {
            let frame_times: Vec<f64> = (start..=end).map(|f| f as f64 / fps).collect();
            for (a, dyn_cfg_opt) in scene.actors.iter_mut().zip(scene.actor_shell_cfgs.iter()) {
                let (Some(meta), Some(dyn_cfg)) = (a.shell_meta, dyn_cfg_opt) else {
                    continue;
                };
                a.shell_states = crate::shell::simulate_shell_dynamics(
                    &a.model,
                    &meta,
                    dyn_cfg,
                    |t| {
                        let (world, place) = a.timeline.at(&a.model, clock.at(t));
                        if let Some(fm) = a.model.meshes.first() {
                            place.mul(world[fm.node])
                        } else {
                            place
                        }
                    },
                    &frame_times,
                )?;
            }
        }
        effects.simulate(start, end, fps, clock)?;
        scene.budget = mem_limit - remaining;
        Ok(Self {
            fluid: fluid_system,
            effects,
            drapes,
            drape_faults,
        })
    }
}

/// Rest-skinned points of every mesh, and per triangle of the meshes `match` selects (all without
/// one): (mesh, triangle, running rest area in m²).
type Surface = (Vec<Vec<V>>, Vec<(usize, usize, f64)>);

fn surface_table(m: &crate::model::Model, pattern: Option<&str>) -> Surface {
    let rest_world = m.world(&m.rest);
    let rest: Vec<Vec<V>> = m.meshes.iter().map(|me| me.skin(&rest_world)).collect();
    let names = crate::material::Materials::mesh_names(m);
    let mut table = Vec::new();
    let mut total = 0.;
    for (mid, mesh) in m.meshes.iter().enumerate() {
        if pattern.is_some_and(|p| !crate::material::Materials::name_matches(p, &names[mid])) {
            continue;
        }
        for (ti, tri) in mesh.triangles.iter().enumerate() {
            let [a, b, c] = tri.map(|i| rest[mid][i]);
            total += (b - a).cross(c - a).len() * 0.5;
            table.push((mid, ti, total));
        }
    }
    (rest, table)
}

/// Fills the snapshots of `start..=end`. Returns the spring bones of each actor at every
/// `sheet_interval` from time 0 when a loose sheet needs them.
fn bake_physics(
    actors: &mut [Actor],
    effects: &mut crate::vfx::Effects,
    start: usize,
    end: usize,
    fps: f64,
    clock: &Clock,
) -> R<Vec<Vec<crate::physics::State>>> {
    let sheets = actors.iter().any(|a| a.physics.has_sheet());
    let interval = sheet_interval(fps);
    let mut springs = vec![vec![]; actors.len()];
    for (id, a) in actors.iter_mut().enumerate() {
        let keep = sheets && a.physics.has_springs();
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
            // frames and VFX point requests meet on world time; the actor is posed at its own clock
            let ft = frame.map_or(f64::INFINITY, |f| clock.world_at(f as f64 / fps));
            let pt = next.peek().map_or(f64::INFINITY, |&i| effects.points[i].t);
            let t = ft.min(pt);
            let actor_time = clock.world_to_actor(t);
            if active {
                let last = (actor_time * 120. + 1e-10).floor() as usize;
                while tick <= last {
                    crate::tick()?;
                    let time = tick as f64 * crate::physics::DT;
                    let (world, place) = a.timeline.at(&a.model, time);
                    a.physics.advance(time, &world, place, &a.model)?;
                    if keep && tick.is_multiple_of(interval) {
                        springs[id].push(a.physics.springs());
                    }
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
                    req.pos = match req.space {
                        crate::bind::Space::Bone => {
                            place.pt(req.bone.map_or(req.offset, |b| world[b].pt(req.offset)))
                        }
                        space => crate::bind::place_point(
                            &world, place, req.bone, req.offset, space, None,
                        ),
                    };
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
    Ok(springs)
}
