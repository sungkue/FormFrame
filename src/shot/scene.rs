use super::{
    Actor, MeshSequenceData, SeqMode, camera, dimensions, expand_mesh_sequence, initial_anchors,
};
use crate::{R, fail, film::Film, json::*, material::Materials, math::*, model::Model};
use std::{path::Path, sync::Arc};

pub(super) struct Scene<'j> {
    pub(super) w: usize,
    pub(super) h: usize,
    pub(super) names: Vec<String>,
    pub(super) render_names: Vec<String>,
    pub(super) camera_keys: &'j [J],
    pub(super) fp_cfg: camera::FirstPersonConfig,
    pub(super) explicit_camera: bool,
    pub(super) film: Film,
    pub(super) fps: f64,
    pub(super) mem_limit: usize,
    /// Working-memory estimate so far; later stages keep adding to it.
    pub(super) budget: usize,
    pub(super) chapters: Vec<crate::text::Chapter>,
    pub(super) actors: Vec<Actor>,
    pub(super) actor_shell_cfgs: Vec<Option<crate::shell::ShellDynamicsConfig>>,
    pub(super) specs: Vec<&'j J>,
    pub(super) labels: Vec<String>,
    pub(super) flight_solve_ms: Option<f64>,
    pub(super) lo: [f64; 3],
    pub(super) hi: [f64; 3],
    pub(super) terrain_built: Option<Arc<crate::environment::TerrainBuilt>>,
    pub(super) instance_groups: Arc<[crate::environment::InstanceGroupBuilt]>,
    pub(super) has_optics: bool,
    pub(super) env_far: f64,
    /// `shot.auto` parsed from the job as written (all off without `auto`).
    pub(super) auto: crate::film::auto::AutoSwitch,
    /// Actors with motion (`MOTION_FIELDS` or a skinned mesh); every actor when none has motion.
    pub(super) subjects: Vec<usize>,
    /// Per actor, its part of `lo`/`hi` (infinite when the actor does not frame the shot).
    pub(super) actor_bounds: Vec<(V, V)>,
    pub(super) physics_facts: J,
    pub(super) script: Option<crate::acting::Script>,
    /// `result.acting.stage` table (J::Null without `stage`).
    pub(super) stage_rows: J,
    pub(super) ui: Option<crate::ui::Ui>,
    pub(super) lut: Option<super::direct::Lut>,
    /// `screen_shaders`: (pass, [t0, t1] output s, hold, to).
    pub(super) screen: Vec<(
        crate::screen_shader::ScreenShaderSpec,
        [f64; 2],
        bool,
        crate::screen_shader::ScreenTo,
    )>,
    /// `to` image paths of `screen`; `ScreenTo::Image` indexes them.
    pub(super) screen_pictures: Vec<String>,
}

/// Actor fields that move an actor (w3l subject rule); a skinned mesh counts too.
const MOTION_FIELDS: [&str; 6] = [
    "clip",
    "beats",
    "motion_6dof",
    "flight_6dof",
    "ik_targets",
    "locomotion",
];

/// The shot's working-memory refusal: `what` brought the estimate to `need` bytes, over `limit` (`--mem-mb`).
pub(super) fn over_budget<T>(what: &str, need: usize, limit: usize) -> R<T> {
    let mb = |b: usize| b as f64 / (1 << 20) as f64;
    fail(&format!(
        "{what} brings the working-memory estimate to {:.0} MB, over the {:.0} MB working-memory budget; raise --mem-mb",
        mb(need),
        mb(limit)
    ))
}

/// Charges an actor's model right after it loads: mesh_sequence frame `fi` at its footprint, else
/// the actor's `model` with its skinning scratch. The staging pre-pass and the actor loop share it,
/// so each model is charged once, with one estimate and one refusal text.
fn charge_model(
    m: &Model,
    frame: Option<usize>,
    label: &str,
    budget: &mut usize,
    limit: usize,
) -> R<()> {
    *budget += m.footprint()
        + match frame {
            Some(_) => 0,
            None => m.meshes.iter().map(|m| m.verts.len() * 96).sum::<usize>(),
        };
    if *budget > limit {
        let what = match frame {
            Some(fi) => format!("actor {label} mesh_sequence frame {fi}"),
            None => format!("actor {label} model"),
        };
        return over_budget(&what, *budget, limit);
    }
    Ok(())
}

type Decoded = std::collections::BTreeMap<usize, Arc<crate::material::Texture>>;

/// The glTF images this shot already decoded for `m`. The model cache hands one `Arc` per file
/// (canonical path, mtime, length), so `Arc` identity is file identity; holding it rules out a reused address.
fn decoded_for<'a>(memo: &'a mut Vec<(Arc<Model>, Decoded)>, m: &Arc<Model>) -> &'a mut Decoded {
    let i = match memo.iter().position(|(k, _)| Arc::ptr_eq(k, m)) {
        Some(i) => i,
        None => {
            memo.push((m.clone(), Decoded::new()));
            memo.len() - 1
        }
    };
    &mut memo[i].1
}

pub(super) fn bounds_sphere(lo: [f64; 3], hi: [f64; 3]) -> (V, f64) {
    let center = V::from(lo).lerp(hi.into(), 0.5);
    (center, (V::from(hi) - center).len().max(0.01))
}

impl<'j> Scene<'j> {
    pub(super) fn load(
        j: &'j J,
        state_in: Option<&J>,
        load: &impl Fn(&Path) -> R<Arc<Model>>,
        auto: crate::film::auto::AutoSwitch,
    ) -> R<Self> {
        let (w, h) = dimensions(j)?;
        let names: Vec<String> = if j["passes"] == J::Null {
            vec!["rgb".into()]
        } else {
            j["passes"]
                .items()?
                .iter()
                .map(|v| Ok(v.s()?.to_owned()))
                .collect::<R<_>>()?
        };
        if names.iter().any(|n| {
            !matches!(
                n.as_str(),
                "rgb" | "alpha" | "depth" | "mask" | "normal" | "pose2d" | "zebra" | "curvature"
            )
        }) {
            return fail("unknown shot pass");
        }
        if names
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len()
            != names.len()
        {
            return fail("shot needs distinct passes");
        }
        let zero = names.is_empty();
        let camera_keys = j["camera_keys"].list()?;
        let complete = |key: &J| {
            key["target"] != J::Null && (key["pos"] != J::Null || key["distance"] != J::Null)
        };
        let has_rig = j["camera"]["shot_size"] != J::Null
            || j["camera"]["orbit_arc"] != J::Null
            || j["camera"]["dolly_zoom"] != J::Null
            || camera_keys.iter().any(|k| k["shot_size"] != J::Null);
        let fp_cfg = camera::FirstPersonConfig::parse(j)?;
        let explicit_camera = j["direct"]["physics"] == J::Null
            && j["direct"]["motion"] == J::Null
            && !fp_cfg.active
            && !has_rig
            && j["framing_qa"] != J::Bool(true)
            && (complete(&j["camera"])
                || (!camera_keys.is_empty() && camera_keys.iter().all(complete)))
            && std::iter::once(&j["camera"]).chain(camera_keys).all(|k| {
                k["projection"].s().ok() != Some("ortho")
                    || k["ortho_scale"] != J::Null
                    || j["camera"]["ortho_scale"] != J::Null
            });
        let mut film = if zero {
            Film::new(j, 1, 1)?
        } else {
            Film::new(j, w, h)?
        };
        if film.combustion.is_some() && !names.iter().any(|n| n == "rgb") {
            return fail("vfx_combustion requires the rgb pass");
        }
        let terrain_cfg = crate::environment::TerrainConfig::parse(&j["terrain"])?;
        if terrain_cfg.is_some() && j["floor"] == J::Null {
            film.floor = false;
        }
        let mut render_names = names.clone();
        if film.transparent && !names.iter().any(|n| n == "alpha") {
            render_names.push("alpha".into())
        }
        let fps = crate::tracks::rate(&j["fps"], 30.)?;
        let mem_limit = crate::system::mem_budget_bytes();
        let mut glyph_budget = mem_limit;
        let chapters = j["chapters"]
            .list()?
            .iter()
            .map(|j| crate::text::Chapter::new(j, &mut glyph_budget))
            .collect::<R<Vec<_>>>()?;
        let mut actors = vec![];
        let mut actor_shell_cfgs: Vec<Option<crate::shell::ShellDynamicsConfig>> = vec![];
        let shot_shell_dyn = crate::shell::parse_shell_dynamics(j, None)?;
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        let mut budget = mem_limit - glyph_budget
            + if zero {
                0
            } else {
                film.working_bytes(w, h, &render_names)
            };
        if budget > mem_limit {
            return over_budget("the frame buffers and glyphs", budget, mem_limit);
        }
        let specs: Vec<&J> = std::iter::once(j)
            .filter(|j| j["model"] != J::Null || j["mesh_sequence"] != J::Null)
            .chain(j["actors"].list()?)
            .collect();
        let labels: Vec<String> = specs
            .iter()
            .enumerate()
            .map(|(i, a)| a["label"].s().map_or_else(|_| i.to_string(), str::to_owned))
            .collect();
        let (mut anchored, mut flights, flight_solve_ms) =
            initial_anchors(j, &specs, &labels, fps, false)?;
        let all_anchored = anchored.iter().all(Option::is_some);
        // One decision for model and mesh_sequence actors: drawn Materials take material_keys color and
        // emissive as a paint patch, clay surfaces take them as FrameMatMod.
        let draws_paint = !zero && j["appearance"].s().unwrap_or("material") == "material";
        // Validate every rule once, including those targeting another actor.
        let rules = if draws_paint {
            crate::material::Rule::parse(j)?
        } else {
            vec![]
        };
        // Share one full model per exact path in this scene. Memory is still charged per actor.
        let mut models = std::collections::BTreeMap::new();
        let mut actor_model = |src: &'j str| -> R<Arc<Model>> {
            if let Some(model) = models.get(src) {
                return Ok(Arc::clone(model));
            }
            let model = load(Path::new(src))?;
            models.insert(src, model.clone());
            Ok(model)
        };
        // Staging and the script place actors from rest geometry: their full models load and are charged
        // here, in actor order, and the actor loop reuses them uncharged. Only a timeline reads the
        // patched spec; other readers keep the request.
        let (rest_models, timeline_specs, stage_rows, script) =
            if j["script"] == J::Null && specs.iter().all(|a| a["stage"] == J::Null) {
                (vec![], vec![], J::Null, None)
            } else {
                let models = specs
                    .iter()
                    .zip(&labels)
                    .map(|(a, label)| {
                        let (m, frame) = match &a["model"] {
                            J::Null => (
                                load(&expand_mesh_sequence(&a["mesh_sequence"])?[0])?,
                                Some(0),
                            ),
                            src => (actor_model(src.s()?)?, None),
                        };
                        charge_model(&m, frame, label, &mut budget, mem_limit)?;
                        Ok(m)
                    })
                    .collect::<R<Vec<_>>>()?;
                let (mut patched, rows) = crate::staging::resolve(&specs, &labels, &models)?;
                let places = specs
                    .iter()
                    .zip(&patched)
                    .map(|(a, p)| Ok(crate::assemble::transform(p.as_ref().unwrap_or(*a))?.mat()))
                    .collect::<R<Vec<M>>>()?;
                let script = {
                    let rest: Vec<(&Model, M)> = models
                        .iter()
                        .map(|m| &**m)
                        .zip(places.iter().copied())
                        .collect();
                    crate::acting::Script::resolve(j, &labels, &rest, None)?
                };
                if let Some(s) = &script {
                    let mut walks = s.walks();
                    if j["character_contacts"] != J::Bool(false) && !walks.is_empty() {
                        crate::acting::approach::clip(&mut walks, &models, &places, &specs, s);
                    }
                    walks.sort_by_key(|w| w.actor);
                    for mine in walks.chunk_by(|x, y| x.actor == y.actor) {
                        let ai = mine[0].actor;
                        let spec = patched[ai].get_or_insert_with(|| specs[ai].clone());
                        let locomotion =
                            crate::staging::walk_spec(mine, places[ai], spec["clip"].s().ok());
                        spec["locomotion"] = locomotion;
                        if let J::Obj(o) = spec {
                            o.remove("clip");
                        }
                    }
                }
                (models, patched, rows, script)
            };
        let mut subjects = vec![];
        let mut actor_bounds = Vec::with_capacity(specs.len());
        // actors load one after another here, so a plain local map cannot decode twice
        let mut decoded: Vec<(Arc<Model>, Decoded)> = vec![];
        for (ai, a) in specs.iter().copied().enumerate() {
            let sequence = if a["mesh_sequence"] != J::Null {
                let ms = &a["mesh_sequence"];
                let paths = expand_mesh_sequence(ms)?;
                let seq_fps = if ms["fps"] != J::Null {
                    crate::tracks::rate(&ms["fps"], fps)?
                } else {
                    fps
                };
                let offset_frame = ms["offset_frame"].opt_f(0.0)?.round() as i64;
                let mode = match ms["mode"].s().unwrap_or("hide") {
                    "hide" => SeqMode::Hide,
                    "clamp" => SeqMode::Clamp,
                    "loop" => SeqMode::Loop,
                    other => return fail(&format!("unknown mesh_sequence mode '{other}'")),
                };
                let need_mat_uv = a["material_keys"] != J::Null || j["material_keys"] != J::Null;
                let mut frames = Vec::with_capacity(paths.len());
                for (fi, p) in paths.iter().enumerate() {
                    let sm = if zero && explicit_camera && fi > 0 {
                        continue;
                    } else if let Some(m) = rest_models
                        .get(ai)
                        .filter(|_| fi == 0 && a["model"] == J::Null)
                    {
                        m.clone()
                    } else {
                        let sm = if zero && explicit_camera {
                            Arc::new(Model::rig(p)?)
                        } else {
                            load(p)?
                        };
                        charge_model(&sm, Some(fi), &labels[ai], &mut budget, mem_limit)?;
                        sm
                    };
                    let sp = if draws_paint {
                        let mat = Materials::load_with_rules(
                            &sm,
                            j,
                            Some(ai),
                            mem_limit - budget,
                            need_mat_uv,
                            decoded_for(&mut decoded, &sm),
                            &rules,
                        )?;
                        budget += mat.footprint();
                        if budget > mem_limit {
                            return over_budget(
                                &format!("actor {} mesh_sequence frame {fi} textures", labels[ai]),
                                budget,
                                mem_limit,
                            );
                        }
                        Some(mat)
                    } else {
                        None
                    };
                    frames.push((sm, sp));
                }
                Some(MeshSequenceData {
                    frames,
                    fps: seq_fps,
                    offset_frame,
                    mode,
                })
            } else {
                None
            };
            let has_explicit_model = a["model"] != J::Null;
            let model = if let Some(m) = rest_models.get(ai) {
                m.clone()
            } else if has_explicit_model {
                let src = a["model"].s()?;
                let m = if zero && explicit_camera {
                    Arc::new(Model::rig(Path::new(src))?)
                } else {
                    actor_model(src)?
                };
                charge_model(&m, None, &labels[ai], &mut budget, mem_limit)?;
                m
            } else {
                sequence.as_ref().unwrap().frames[0].0.clone()
            };
            let tl_spec = timeline_specs.get(ai).and_then(Option::as_ref).unwrap_or(a);
            let mut timeline =
                crate::shot_beats::Timeline::with_loader(tl_spec, &model, &mut |p: &Path| load(p))?;
            timeline.set_fps(&model, fps);
            let is_anchored = anchored[ai].is_some();
            if let Some(anchor) = anchored[ai].take() {
                timeline.anchor_to(anchor);
            }
            if a["inherit_state"] == J::Bool(true) {
                let state = state_in.ok_or("actors[].inherit_state requires initial_state")?;
                let (root, yaw, ground, bone) =
                    crate::shot_world::inherit_actor(state, &labels[ai], ai)?;
                timeline.inherit(&model, root, yaw, ground, bone);
            }
            let physics = crate::physics::Physics::new(a, &model)?;
            let mat_keys = crate::material::MaterialKeys::parse(j, a, &model, !draws_paint)?;
            let paint = if has_explicit_model && draws_paint {
                let material = Materials::load_with_rules(
                    &model,
                    j,
                    Some(ai),
                    mem_limit - budget,
                    !mat_keys.is_empty(),
                    decoded_for(&mut decoded, &model),
                    &rules,
                )?;
                Some(material)
            } else {
                None
            };
            budget += paint.as_ref().map_or(0, |p| {
                p.footprint()
                    + model
                        .meshes
                        .iter()
                        .enumerate()
                        .filter(|(id, _)| p.is_blend(*id) || mat_keys.may_blend(*id))
                        .map(|(_, m)| {
                            m.triangles.len() * std::mem::size_of::<(f64, usize, usize)>()
                        })
                        .sum::<usize>()
            });
            if budget > mem_limit {
                let what = format!("actor {} textures", labels[ai]);
                return over_budget(&what, budget, mem_limit);
            }
            let (mut alo, mut ahi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
            if !(zero && explicit_camera) && (!is_anchored || all_anchored) {
                if let Some(ref seq) = sequence {
                    for (sm, _) in &seq.frames {
                        let world = sm.world(&sm.rest);
                        for mesh in &sm.meshes {
                            for p in mesh.skin(&world) {
                                timeline.bounds(p, &mut alo, &mut ahi);
                            }
                        }
                    }
                } else {
                    let world = model.world(&model.rest);
                    for mesh in &model.meshes {
                        for p in mesh.skin(&world) {
                            timeline.bounds(p, &mut alo, &mut ahi);
                        }
                    }
                }
                for i in 0..3 {
                    lo[i] = lo[i].min(alo[i]);
                    hi[i] = hi[i].max(ahi[i]);
                }
            } else if zero && explicit_camera {
                lo = [0.; 3];
                hi = [0.; 3];
            }
            actor_bounds.push((V::from(alo), V::from(ahi)));
            if MOTION_FIELDS.iter().any(|k| tl_spec[*k] != J::Null)
                || model
                    .meshes
                    .iter()
                    .any(|m| !m.binds.is_empty() && !m.weights.is_empty())
            {
                subjects.push(ai);
            }
            let mut joints = std::collections::BTreeSet::new();
            if names.iter().any(|n| n == "pose2d") {
                for skin in model.doc["skins"].list()? {
                    for j in skin["joints"].items()? {
                        let i = j.u()?;
                        if i >= model.names.len() {
                            return fail("invalid skeleton joint");
                        }
                        joints.insert(i);
                    }
                }
            }
            let skeleton = joints
                .iter()
                .map(|&i| {
                    (
                        i,
                        std::iter::successors(model.parent[i], |p| model.parent[*p])
                            .find(|p| joints.contains(p)),
                    )
                })
                .collect();
            let actor_shell_dyn = crate::shell::parse_shell_dynamics(a, Some(shot_shell_dyn))?;
            let shell_meta = if actor_shell_dyn.enabled {
                crate::shell::parse_shell_asset_meta(&model)
            } else {
                None
            };
            actor_shell_cfgs.push(shell_meta.map(|_| actor_shell_dyn));
            actors.push(Actor {
                skeleton,
                source: a["model"].s().ok().map(std::path::PathBuf::from),
                model,
                timeline,
                physics,
                snapshots: vec![],
                paint,
                mat_keys,
                sequence,
                flight: flights[ai].take(),
                shell_meta,
                shell_states: vec![],
                fp_hide_mesh: vec![],
                fp_filtered_tris: vec![],
            });
        }
        if subjects.is_empty() {
            subjects = (0..actors.len()).collect();
        }
        let ui = if j["ui"] == J::Null {
            None
        } else {
            // I8: the script's `say` lines in output seconds, for `ui.subtitles.from: "script"`
            let mut said = vec![];
            if let Some(s) = &script {
                for i in s
                    .items
                    .iter()
                    .filter(|i| i.verb == crate::acting::Verb::Say)
                {
                    said.push((
                        labels[i.who].as_str(),
                        i.spec["say"].s()?,
                        s.out_s(i.start)?,
                        s.out_s(i.main_end)?,
                    ));
                }
            }
            crate::ui::Ui::parse(&j["ui"], w, h, fps, &said, j["dry_run"] != J::Bool(true))?
        };
        let mut screen_pictures = Vec::new();
        let screen = j["screen_shaders"]
            .list()?
            .iter()
            .enumerate()
            .map(|(i, e)| {
                crate::screen_shader::parse_shot(
                    e,
                    &format!("screen_shaders.{i}"),
                    &mut screen_pictures,
                )
            })
            .collect::<R<Vec<_>>>()?;
        if !lo[0].is_finite() {
            // A VFX plate or end card has no actor bounds. Reject empty supplied models.
            if !specs.is_empty() || (ui.is_none() && !explicit_camera) {
                return fail("shot requires drawable actors");
            }
            (lo, hi) = ([-0.5; 3], [0.5; 3]);
        }
        let center = bounds_sphere(lo, hi).0;
        let terrain_sun_dir = film
            .atmosphere
            .map_or([-0.55f32, 0.45, -0.70], |a| a.sun_dir);
        let terrain_built = terrain_cfg.as_ref().map(|t| {
            Arc::new(crate::environment::build_terrain_mesh(
                t,
                [center.0, center.2],
                terrain_sun_dir,
            ))
        });
        let instance_groups: Arc<[crate::environment::InstanceGroupBuilt]> = if !zero {
            Arc::from(crate::environment::parse_instance_groups(
                j,
                terrain_cfg.as_ref().zip(terrain_built.as_deref()),
                [center.0, center.2],
                &mut |p| load(p),
                mem_limit,
                &mut budget,
            )?)
        } else {
            Arc::from([])
        };
        let has_optics = actors.iter().any(|a| {
            a.paint.as_ref().is_some_and(Materials::has_optics)
                || a.sequence.as_ref().is_some_and(|s| {
                    s.frames
                        .iter()
                        .any(|(_, p)| p.as_ref().is_some_and(Materials::has_optics))
                })
        }) || instance_groups
            .iter()
            .any(|g| g.paint.as_ref().is_some_and(Materials::has_optics));
        if has_optics && !zero && render_names.iter().any(|name| name == "rgb") {
            budget = budget.saturating_add(w * h * film.ss * film.ss * 16);
            if budget > mem_limit {
                return over_budget("the optical HDR and depth buffers", budget, mem_limit);
            }
        }
        let mut env_far = terrain_cfg.map_or(0.0f64, |t| t.radius * 1.45);
        for ig in instance_groups.iter() {
            let sx = f64::from(ig.crown_center_ext[3]) * 2.0 + 50.0;
            for it in &ig.items {
                let dx = f64::from(it.mat[12]) - center.0;
                let dz = f64::from(it.mat[14]) - center.2;
                env_far = env_far.max((dx * dx + dz * dz).sqrt() + sx);
            }
        }
        Ok(Self {
            w,
            h,
            names,
            render_names,
            camera_keys,
            fp_cfg,
            explicit_camera,
            film,
            fps,
            mem_limit,
            budget,
            chapters,
            actors,
            actor_shell_cfgs,
            specs,
            labels,
            flight_solve_ms,
            lo,
            hi,
            terrain_built,
            instance_groups,
            has_optics,
            env_far,
            auto,
            subjects,
            actor_bounds,
            physics_facts: J::Null,
            script,
            stage_rows,
            lut: j["direct"]["lut"]
                .s()
                .ok()
                .map(super::direct::Lut::load)
                .transpose()?,
            ui,
            screen,
            screen_pictures,
        })
    }

    pub(super) fn render_size(&self) -> (usize, usize) {
        (self.w * self.film.ss, self.h * self.film.ss)
    }

    pub(super) fn video_limit(&self) -> usize {
        self.mem_limit.saturating_add(40 << 20).max(320 << 20)
    }

    /// `name`: a node name (exact match first, as before), else a body role (`head`, `hand.R`, ...).
    pub(super) fn resolve_bone(&self, actor: usize, name: Option<&str>) -> R<Option<usize>> {
        let a = self
            .actors
            .get(actor)
            .ok_or("attachment actor out of range")?;
        name.map(|n| {
            a.model.id(n).or_else(|_| {
                let path = format!("actor {}", self.labels[actor]);
                a.timeline.body.bone(&a.model, n, &path)
            })
        })
        .transpose()
    }
}
