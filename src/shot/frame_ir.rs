//! Zero-copy `StaticSceneIR` (shared `Arc` handles for models, materials, terrain, and instance
//! groups) and per-frame `FrameIR` evaluated once per rendered frame and consumed by both CPU and
//! GPU render paths without cloning or eagerly transforming static mesh vertices.

use super::{
    Scene, compute_actor_motion_spans,
    frames::FrameCtx,
    is_camera_cut,
    mat_eval::{self, ActorFrameMaterial},
    scene::bounds_sphere,
};
use crate::{
    R,
    environment::{InstanceGroupBuilt, TerrainBuilt},
    film::ActorMotionSpan,
    material::Materials,
    math::M,
    model::Model,
    physics::State as PhysicsState,
    render_types::{LocalLight, View},
    screen_shader::ScreenTo,
    shell::ShellAssetMeta,
    vfx::MeshParticleInstance,
};
use std::{path::PathBuf, sync::Arc};

/// Zero-copy static asset bundle for a single actor/model.
#[derive(Clone)]
#[allow(dead_code)]
pub(crate) struct StaticActorIR {
    pub(crate) model: Arc<Model>,
    pub(crate) source: Option<PathBuf>,
    pub(crate) paint: Option<Arc<Materials>>,
    pub(crate) shell_meta: Option<ShellAssetMeta>,
}

/// Zero-copy static scene representation reusable across `shot` and `pt_export`.
///
/// All heavy geometry and texture payloads stay behind `Arc` pointers so cloning or passing
/// `StaticSceneIR` never copies vertices, indices, or decoded images.
#[derive(Clone)]
#[allow(dead_code)]
pub(crate) struct StaticSceneIR {
    pub(crate) actors: Vec<StaticActorIR>,
    pub(crate) terrain: Option<Arc<TerrainBuilt>>,
    pub(crate) instance_groups: Arc<[InstanceGroupBuilt]>,
    pub(crate) lo: [f64; 3],
    pub(crate) hi: [f64; 3],
}

impl StaticSceneIR {
    /// Builds a `StaticSceneIR` from pre-loaded static components (e.g. `pt_export` or tests)
    /// without pulling in shot animation timelines.
    pub(crate) fn from_static_parts(
        actors: Vec<StaticActorIR>,
        terrain: Option<Arc<TerrainBuilt>>,
        instance_groups: Arc<[InstanceGroupBuilt]>,
        lo: [f64; 3],
        hi: [f64; 3],
    ) -> Self {
        Self {
            actors,
            terrain,
            instance_groups,
            lo,
            hi,
        }
    }

    /// Shares a shot `Scene`'s `Arc`-backed models, terrain, and instance groups zero-copy.
    ///
    /// Note: `Actor::paint` remains `Option<Materials>` in Stage 1 because `shot/renderer.rs`
    /// expects `&Materials` without cross-file edits; `StaticActorIR::paint` is therefore left
    /// `None` here rather than cloning materials.
    #[allow(dead_code)]
    pub(super) fn from_scene_handles(scene: &Scene<'_>) -> Self {
        let actors = scene
            .actors
            .iter()
            .map(|a| StaticActorIR {
                model: Arc::clone(&a.model),
                source: a.source.clone(),
                paint: None,
                shell_meta: a.shell_meta,
            })
            .collect();
        Self {
            actors,
            terrain: scene.terrain_built.as_ref().map(Arc::clone),
            instance_groups: Arc::clone(&scene.instance_groups),
            lo: scene.lo,
            hi: scene.hi,
        }
    }
}

/// Per-frame posed & material-resolved state for one actor.
/// Holds zero cloned mesh vertices; skinning remains lazy per backend via `Skin::get`/`Skin::placed`.
pub(crate) struct ActorFrameSlice<'a> {
    pub(crate) actor_idx: usize,
    pub(crate) label: &'a str,
    pub(crate) world: crate::model::World,
    pub(crate) place: M,
    pub(crate) state: Option<&'a PhysicsState>,
    pub(crate) material: ActorFrameMaterial<'a>,
}

/// Complete per-frame evaluation consumed identically by CPU and GPU render backends.
pub(crate) struct FrameIR<'a> {
    pub(crate) tick: super::clock::FrameTick,
    pub(crate) frame_index: usize,
    pub(crate) view: View,
    pub(crate) prev_view: Option<View>,
    #[allow(dead_code)]
    pub(crate) is_cut: bool,
    pub(crate) actor_motions: Vec<ActorMotionSpan>,
    pub(crate) local_lights: Vec<LocalLight>,
    pub(crate) actors: Vec<ActorFrameSlice<'a>>,
    pub(crate) particle_instances: Vec<MeshParticleInstance>,
    pub(crate) screen_passes: Vec<(usize, f32, ScreenTo)>,
}

impl<'a> FrameIR<'a> {
    /// Evaluates dual clocks, camera continuity, lights, actor poses, physics snapshots,
    /// material precedence, mesh particle instances, and screen shader progress once for frame `i`.
    pub(super) fn evaluate(ctx: &'a FrameCtx<'_>, i: usize) -> R<Self> {
        let scene = ctx.scene;
        let world = ctx.world;
        let fps = scene.fps;
        let f = world.start + i;
        let tick = world.dual_clock(fps).tick(f);
        let (_, radius) = bounds_sphere(scene.lo, scene.hi);
        let views = &ctx.cameras.views;
        let view = views[i];
        let is_cut = i > 0 && is_camera_cut(&views[i - 1], &views[i], radius);
        let prev_view = if i > 0 {
            (!is_cut).then(|| views[i - 1])
        } else if scene.film.has_actor_motion_blur() && f > 0 {
            Some(view)
        } else {
            None
        };
        let actor_motions = if scene.film.has_actor_motion_blur() {
            compute_actor_motion_spans(&scene.actors, f, world.start, fps, &world.clock, is_cut)
        } else {
            Vec::new()
        };
        let local_lights = ctx.local_lights(i)?;
        let mut actors = Vec::with_capacity(scene.actors.len());
        for ((actor_idx, a), label) in scene.actors.iter().enumerate().zip(&scene.labels) {
            let (mut pose_world, place) = a.timeline.at(&a.model, tick.sim_t);
            let state = a.apply_snapshot(i, &mut pose_world, place);
            let material =
                mat_eval::resolve_actor_frame_material(a, actor_idx, tick, fps, &world.world_fx);
            actors.push(ActorFrameSlice {
                actor_idx,
                label: label.as_str(),
                world: pose_world,
                place,
                state,
                material,
            });
        }
        let particle_instances = ctx.vfx.effects.mesh_instances(i);
        let screen_passes = scene
            .screen
            .iter()
            .enumerate()
            .filter_map(|(k, (spec, window, hold, to))| {
                crate::screen_shader::progress(*window, *hold, &spec.ease, tick.out_s)
                    .map(|p| (k, p, *to))
            })
            .collect();
        Ok(Self {
            tick,
            frame_index: i,
            view,
            prev_view,
            is_cut,
            actor_motions,
            local_lights,
            actors,
            particle_instances,
            screen_passes,
        })
    }

    /// Borrowed `(label, placement)` table handed to extension render passes.
    #[inline]
    pub(crate) fn ext_actors(&self) -> Vec<(&'a str, M)> {
        self.actors.iter().map(|s| (s.label, s.place)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        environment::{TerrainConfig, build_terrain_mesh},
        json::parse,
        math::V,
        model::Mesh,
    };

    fn stub_model() -> Arc<Model> {
        Arc::new(Model {
            deps: vec![],
            doc: parse(br#"{"asset":{"version":"2.0"}}"#).unwrap(),
            bin: vec![],
            names: vec!["root".into()],
            parent: vec![None],
            order: vec![0],
            rest: vec![],
            meshes: vec![Mesh {
                targets: vec![],
                defaults: vec![],
                material: None,
                double_sided: false,
                uv: vec![],
                node: 0,
                verts: vec![V(0., 0., 0.), V(1., 0., 0.), V(0., 1., 0.)],
                normals: vec![V(0., 0., 1.); 3],
                colors: vec![],
                shell_mask: vec![],
                triangles: vec![[0, 1, 2]],
                weights: vec![],
                binds: vec![],
            }],
        })
    }

    #[test]
    fn static_scene_ir_shares_arc_handles_zero_copy() {
        let model = stub_model();
        let paint = Arc::new(Materials::for_terrain(
            1,
            [0.2, 0.3, 0.1],
            [0.4, 0.4, 0.4],
            0.5,
            20.0,
        ));
        let mut tcfg =
            TerrainConfig::parse(&parse(br#"{"preset":"alpine","rings":4,"sectors":8}"#).unwrap())
                .unwrap()
                .unwrap();
        tcfg.bake_shadows = false;
        let terrain = Arc::new(build_terrain_mesh(&tcfg, [0., 0.], [0., 1., 0.]));
        let groups: Arc<[InstanceGroupBuilt]> = Arc::from(vec![InstanceGroupBuilt {
            model: Arc::clone(&model),
            paint: None,
            items: vec![],
            wind_sway: 0.0,
            crown_shadow: false,
            cast_shadows: true,
            crown_center_ext: [0.0; 4],
        }]);
        let ir = StaticSceneIR::from_static_parts(
            vec![StaticActorIR {
                model: Arc::clone(&model),
                source: None,
                paint: Some(Arc::clone(&paint)),
                shell_meta: None,
            }],
            Some(Arc::clone(&terrain)),
            Arc::clone(&groups),
            [-1.0; 3],
            [1.0; 3],
        );
        let cloned = ir.clone();
        assert!(Arc::ptr_eq(&ir.actors[0].model, &model));
        assert!(Arc::ptr_eq(&cloned.actors[0].model, &ir.actors[0].model));
        assert!(Arc::ptr_eq(ir.actors[0].paint.as_ref().unwrap(), &paint));
        assert!(Arc::ptr_eq(
            cloned.terrain.as_ref().unwrap(),
            ir.terrain.as_ref().unwrap()
        ));
        assert!(Arc::ptr_eq(&cloned.instance_groups, &ir.instance_groups));
        assert_eq!(ir.lo, [-1.0; 3]);
        assert_eq!(ir.hi, [1.0; 3]);
    }
}
