//! Pure 4-tier material precedence resolver for shots and per-frame actor shading.
//!
//! Precedence order (lowest -> highest):
//! 1. `look_preset` — fills shot-level defaults without overwriting authored values.
//! 2. `material_overrides` — static per-material rules applied during `Materials::load_with_rules`.
//! 3. `material_keys` — animated key tracks (shot-level first, then actor-level; later wins per field).
//! 4. `proximity_triggers` — runtime trigger actions patched on top of `material_keys` via `WorldFx::paint`.

use super::{Actor, clock::FrameTick, direct};
use crate::{
    R,
    json::*,
    material::{FrameMatMod, Materials},
    shot_world::WorldFx,
};
use std::borrow::Cow;

/// Applies `look_preset` defaults, stage fields, photographic auto-defaults, and boolean switches.
/// Kept as a separate entry point so `report::estimate_film` can reuse it without running
/// `direct::physical_materials`.
pub(in crate::shot) fn prepare_look(
    j: &mut Cow<'_, J>,
    stage: Option<crate::film::auto::StageKind>,
) -> R<()> {
    let photo = crate::film::auto::photographic(j);
    crate::film::fill_look_preset(j)?;
    if let Some(stage) = stage {
        crate::film::fill(j.to_mut(), &stage.fields());
    }
    if photo {
        let job = j.to_mut();
        if job["terrain"] != J::Null
            && ["hdri", "background", "atmosphere", "light_keys", "lighting"]
                .iter()
                .all(|k| job[*k] == J::Null)
        {
            job["atmosphere"] = obj([]);
        }
        let daylight = &crate::film::look_presets()["daylight_exterior"]["defaults"];
        crate::film::fill(&mut job["ssgi"], &daylight["ssgi"]);
        if matches!(job["atmosphere"], J::Obj(_) | J::Bool(true))
            && job["fog"] == J::Null
            && job["atmosphere"]["haze_density"] == J::Null
        {
            crate::film::fill(&mut job["aerial_fog"], &J::Bool(true));
        }
    }
    direct::switches(j);
    Ok(())
}

/// Unifies tier-1 job look resolution (`prepare_look`) and physical material default expansion
/// (`direct::physical_materials`) in the exact order used by `shot::execute`.
pub(crate) fn resolve_job_look_and_materials(
    j: &mut Cow<'_, J>,
    stage: Option<crate::film::auto::StageKind>,
) -> R<()> {
    prepare_look(j, stage)?;
    direct::physical_materials(j)?;
    Ok(())
}

/// Resolved per-frame material state for one actor, shared identically by CPU and GPU render paths.
pub(crate) struct ActorFrameMaterial<'a> {
    pub(crate) active_seq_frame: Option<usize>,
    pub(crate) base_paint: Option<&'a Materials>,
    pub(crate) frame_paint: Option<Materials>,
    eval_key_frame: f64,
}

impl<'a> ActorFrameMaterial<'a> {
    /// Returns the patched per-frame materials when `material_keys`/`proximity_triggers` modified
    /// the paint on this frame, otherwise the actor's (or active sequence frame's) base materials.
    #[inline]
    pub(crate) fn effective_paint(&self) -> Option<&Materials> {
        self.frame_paint.as_ref().or(self.base_paint)
    }

    /// Evaluates tier-3 `FrameMatMod` visibility and shading keys for mesh `mid` at the actor's
    /// simulated key frame. Sequence frames do not apply first-person mesh hiding.
    #[inline]
    pub(crate) fn eval_mesh_mod(
        &self,
        actor: &Actor,
        mid: usize,
        is_seq: bool,
    ) -> Option<FrameMatMod> {
        if is_seq {
            Some(actor.mat_keys.evaluate(mid, self.eval_key_frame)).filter(|m| m.visible)
        } else {
            actor.visible_mod(mid, self.eval_key_frame)
        }
    }
}

/// Resolves an actor's active mesh-sequence frame, base materials, and tier-3/tier-4 patched paint
/// for one frame tick.
pub(crate) fn resolve_actor_frame_material<'a>(
    actor: &'a Actor,
    actor_idx: usize,
    tick: FrameTick,
    fps: f64,
    world_fx: &WorldFx,
) -> ActorFrameMaterial<'a> {
    let active_seq_frame = actor
        .sequence
        .as_ref()
        .and_then(|seq| seq.resolve_index(tick.sim_key_frame, fps));
    let base_paint = match (&actor.sequence, active_seq_frame) {
        (Some(seq), Some(sf)) => seq.frames[sf].1.as_ref(),
        (Some(_), None) => None,
        (None, _) => actor.paint.as_ref(),
    };
    let frame_paint = world_fx.paint(actor_idx, tick.frame, tick.sim_key_frame, base_paint);
    ActorFrameMaterial {
        active_seq_frame,
        base_paint,
        frame_paint,
        eval_key_frame: tick.sim_key_frame,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        json::parse,
        material::MaterialKeys,
        math::V,
        model::{Mesh, Model},
        vfx::Clock,
    };
    use std::{collections::BTreeMap, sync::Arc};

    fn test_model(name: &str) -> Arc<Model> {
        Arc::new(Model {
            deps: vec![],
            doc: parse(
                br#"{
                    "asset": {"version": "2.0"},
                    "materials": [{"name": "body", "pbrMetallicRoughness": {"baseColorFactor": [0.1, 0.1, 0.1, 1.0], "roughnessFactor": 0.9}}],
                    "meshes": [{"name": "body", "primitives": [{"material": 0}]}],
                    "nodes": [{"name": "body", "mesh": 0}]
                }"#,
            )
            .unwrap(),
            bin: vec![],
            names: vec![name.to_owned()],
            parent: vec![None],
            order: vec![0],
            rest: vec![crate::math::Tr::default()],
            meshes: vec![Mesh {
                targets: vec![],
                defaults: vec![],
                material: Some(0),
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

    fn test_actor(model: Arc<Model>, paint: Option<Materials>, mat_keys: MaterialKeys) -> Actor {
        let timeline = crate::shot_beats::Timeline::new(&obj([]), &model).unwrap();
        let physics = crate::physics::Physics::new(&obj([]), &model).unwrap();
        Actor {
            model,
            source: None,
            timeline,
            physics,
            snapshots: vec![],
            paint,
            mat_keys,
            sequence: None,
            flight: None,
            skeleton: vec![],
            shell_meta: None,
            shell_states: vec![],
            fp_hide_mesh: vec![],
            fp_filtered_tris: vec![],
        }
    }

    #[test]
    fn four_tier_material_precedence_and_job_look_resolution() {
        // Tier 1: look_preset fills defaults without overwriting authored values.
        let base_job = parse(
            br#"{
                "look_preset": "daylight_exterior",
                "model": "dummy.glb",
                "ssgi": 0.123,
                "material_overrides": [
                    {"match": "body", "color": [0.2, 0.3, 0.4], "roughness": 0.7}
                ],
                "material_keys": [
                    {"match": "body", "frame": 0, "color": [0.5, 0.4, 0.2], "opacity": 0.8}
                ],
                "actors": [
                    {
                        "label": "hero",
                        "model": "dummy.glb",
                        "material_keys": [
                            {"match": "body", "frame": 0, "color": [0.8, 0.1, 0.1], "opacity": 0.6}
                        ]
                    }
                ],
                "proximity_triggers": [
                    {
                        "id": "glow",
                        "actor": 0,
                        "pos": [0, 0, 0],
                        "radius": 2.0,
                        "attack_s": 0.0,
                        "actions": [
                            {"material_match": "body", "color": [0.95, 0.9, 0.05], "emissive": [1.5, 0.5, 0.0]}
                        ]
                    }
                ]
            }"#,
        )
        .unwrap();
        let mut resolved = Cow::Borrowed(&base_job);
        resolve_job_look_and_materials(&mut resolved, None).unwrap();
        assert_eq!(resolved["ssgi"].f().unwrap(), 0.123);

        let model = test_model("body");
        let rules = crate::material::Rule::parse(&resolved).unwrap();
        let mut decoded = BTreeMap::new();
        // Tier 2: material_overrides beats base glTF material factor.
        let paint = Materials::load_with_rules(
            &model,
            &resolved,
            Some(0),
            16 << 20,
            false,
            &mut decoded,
            &rules,
        )
        .unwrap();
        assert!((paint.base_color(0)[0] - 0.2).abs() < 1e-6);
        assert!((paint.base_rough(0) - 0.7).abs() < 1e-6);

        // Tier 3: shot material_keys then actor material_keys (actor wins).
        let actor_spec = &resolved["actors"].list().unwrap()[0];
        let mat_keys = MaterialKeys::parse(&resolved, actor_spec, &model, false).unwrap();
        let actor = test_actor(Arc::clone(&model), Some(paint), mat_keys);
        let clock_job = parse(br#"{}"#).unwrap();
        let clock = Clock::from_job(&clock_job).unwrap();
        let tick = super::super::clock::DualClock::new(&clock, 30.0).tick(0);

        // Tier 3 only (no trigger fired yet).
        let fx_keys = WorldFx::parse(
            &parse(
                br#"{
                    "material_keys": [
                        {"match": "body", "frame": 0, "color": [0.5, 0.4, 0.2]}
                    ],
                    "actors": [
                        {
                            "material_keys": [
                                {"match": "body", "frame": 0, "color": [0.8, 0.1, 0.1]}
                            ]
                        }
                    ]
                }"#,
            )
            .unwrap(),
            vec!["a".into(), "hero".into()],
            &[model.as_ref(), model.as_ref()],
        )
        .unwrap();
        let mat_t3 = resolve_actor_frame_material(&actor, 1, tick, 30.0, &fx_keys);
        assert!(mat_t3.frame_paint.is_some());
        let p3 = mat_t3.effective_paint().unwrap().base_color(0);
        assert!((p3[0] - 0.8).abs() < 1e-6);
        let mmod = mat_t3.eval_mesh_mod(&actor, 0, false).unwrap();
        assert!((mmod.opacity - 0.6).abs() < 1e-6);

        // Tier 4: proximity_triggers overrides tier 3 color & adds emission on matching meshes.
        let mut fx_all = WorldFx::parse(
            &resolved,
            vec!["a".into(), "hero".into()],
            &[model.as_ref(), model.as_ref()],
        )
        .unwrap();
        fx_all
            .run(1, 30.0, &J::Null, |_, _| Ok(V(0., 0., 0.)))
            .unwrap();
        let mat_t4 = resolve_actor_frame_material(&actor, 1, tick, 30.0, &fx_all);
        let p4 = mat_t4.effective_paint().unwrap();
        let p4_color = p4.base_color(0);
        let p4_emission = p4.base_emission(0);
        assert!(p4_color[0] > 0.9, "got {p4_color:?}");
        assert!(p4_emission[0] > 1.4, "got {p4_emission:?}");

        // fp_hide_mesh suppresses non-sequence meshes but not sequence meshes.
        let mut hidden_actor = test_actor(
            Arc::clone(&model),
            None,
            MaterialKeys::parse(&resolved, actor_spec, &model, false).unwrap(),
        );
        hidden_actor.fp_hide_mesh = vec![true];
        let mat_hidden = resolve_actor_frame_material(&hidden_actor, 0, tick, 30.0, &fx_keys);
        assert!(mat_hidden.eval_mesh_mod(&hidden_actor, 0, false).is_none());
        assert!(mat_hidden.eval_mesh_mod(&hidden_actor, 0, true).is_some());
    }
}
