use crate::model::Model;
use crate::{R, json::*};
use std::{path::Path, sync::Arc};

#[derive(Clone, Copy)]
pub struct OpMeta {
    pub uses_render_slot: bool,
    pub needs_ffmpeg_hash: bool,
    pub needs_forma_hash: bool,
    pub batch_product: Option<(&'static str, &'static str)>,
    pub writes_metrics_sidecar: bool,
}

pub type Load<'a> = &'a dyn Fn(&Path) -> R<Arc<Model>>;

pub enum Exec {
    Job(fn(&J) -> R<J>),
    Loader(fn(&J, Load<'_>) -> R<J>),
    Model(fn(&Model, &J) -> R<J>),
    Runtime,
}

pub struct OpDef {
    pub name: &'static str,
    pub domain: &'static str,
    pub meta: OpMeta,
    pub exec: Exec,
    pub fast: bool,
    pub dry_preview: bool,
    pub analysis_mode: Option<&'static str>,
    pub edits_motion: bool,
    pub compact_flag: bool,
}

impl OpMeta {
    pub const NONE: OpMeta = OpMeta {
        uses_render_slot: false,
        needs_ffmpeg_hash: false,
        needs_forma_hash: false,
        batch_product: None,
        writes_metrics_sidecar: false,
    };
}

impl Default for OpMeta {
    fn default() -> Self {
        Self::NONE
    }
}

const BASE: OpDef = OpDef {
    name: "",
    domain: "",
    meta: OpMeta::NONE,
    exec: Exec::Runtime,
    fast: false,
    dry_preview: false,
    analysis_mode: None,
    edits_motion: false,
    compact_flag: false,
};
pub static OPS: &[OpDef] = &[
    OpDef {
        name: "forma",
        domain: "modeling",
        meta: OpMeta {
            uses_render_slot: true,
            needs_forma_hash: true,
            ..OpMeta::NONE
        },
        ..BASE
    },
    OpDef {
        name: "mesh-polish",
        domain: "modeling",
        meta: OpMeta {
            uses_render_slot: true,
            batch_product: Some(("assets", "glb")),
            ..OpMeta::NONE
        },
        exec: Exec::Model(crate::mesh_polish::execute),
        compact_flag: true,
        ..BASE
    },
    OpDef {
        name: "retopo",
        domain: "modeling",
        meta: OpMeta {
            uses_render_slot: true,
            needs_forma_hash: true,
            batch_product: Some(("assets", "glb")),
            ..OpMeta::NONE
        },
        exec: Exec::Model(crate::retopo::execute),
        ..BASE
    },
    OpDef {
        name: "bake-maps",
        domain: "modeling",
        meta: OpMeta {
            uses_render_slot: true,
            needs_ffmpeg_hash: true,
            batch_product: Some(("assets", "glb")),
            ..OpMeta::NONE
        },
        exec: Exec::Loader(|j, load| crate::bake::execute(j, load)),
        ..BASE
    },
    OpDef {
        name: "assemble",
        domain: "modeling",
        meta: OpMeta {
            uses_render_slot: true,
            batch_product: Some(("clip", "glb")),
            ..OpMeta::NONE
        },
        exec: Exec::Loader(|j, load| crate::assemble::execute(j, load)),
        ..BASE
    },
    OpDef {
        name: "mesh-qa",
        domain: "modeling",
        exec: Exec::Model(crate::mesh_qa::execute),
        fast: true,
        dry_preview: true,
        compact_flag: true,
        ..BASE
    },
    OpDef {
        name: "shape-diff",
        domain: "modeling",
        meta: OpMeta {
            uses_render_slot: true,
            needs_ffmpeg_hash: true,
            ..OpMeta::NONE
        },
        exec: Exec::Model(crate::shape_diff::execute),
        compact_flag: true,
        ..BASE
    },
    OpDef {
        name: "rig",
        domain: "rigging",
        meta: OpMeta {
            batch_product: Some(("assets", "glb")),
            ..OpMeta::NONE
        },
        exec: Exec::Model(crate::autorig::execute),
        dry_preview: true,
        analysis_mode: Some("qa_only"),
        ..BASE
    },
    OpDef {
        name: "inspect",
        domain: "rigging",
        fast: true,
        dry_preview: true,
        compact_flag: true,
        ..BASE
    },
    OpDef {
        name: "sync-check",
        domain: "motion",
        exec: Exec::Job(crate::stages::sync),
        fast: true,
        dry_preview: true,
        ..BASE
    },
    OpDef {
        name: "triangulate",
        domain: "motion",
        exec: Exec::Job(crate::multiview::triangulate),
        dry_preview: true,
        ..BASE
    },
    OpDef {
        name: "contact-detect",
        domain: "motion",
        exec: Exec::Job(crate::stages::clean),
        dry_preview: true,
        ..BASE
    },
    OpDef {
        name: "mirror-fix",
        domain: "motion",
        exec: Exec::Job(crate::stages::clean),
        dry_preview: true,
        ..BASE
    },
    OpDef {
        name: "game-timing",
        domain: "motion",
        exec: Exec::Job(crate::stages::timing),
        fast: true,
        dry_preview: true,
        ..BASE
    },
    OpDef {
        name: "retarget",
        domain: "motion",
        meta: OpMeta {
            batch_product: Some(("clip", "glb")),
            writes_metrics_sidecar: true,
            ..OpMeta::NONE
        },
        exec: Exec::Model(crate::motion::retarget),
        edits_motion: true,
        ..BASE
    },
    OpDef {
        name: "align",
        domain: "motion",
        meta: OpMeta {
            needs_ffmpeg_hash: true,
            batch_product: Some(("clip", "glb")),
            writes_metrics_sidecar: true,
            ..OpMeta::NONE
        },
        exec: Exec::Model(crate::reference::align),
        edits_motion: true,
        ..BASE
    },
    OpDef {
        name: "root-motion",
        domain: "motion",
        meta: OpMeta {
            batch_product: Some(("clip", "glb")),
            writes_metrics_sidecar: true,
            ..OpMeta::NONE
        },
        exec: Exec::Model(crate::stages::root),
        dry_preview: true,
        analysis_mode: Some("extract"),
        edits_motion: true,
        ..BASE
    },
    OpDef {
        name: "clip-edit",
        domain: "motion",
        meta: OpMeta {
            batch_product: Some(("clip", "glb")),
            writes_metrics_sidecar: true,
            ..OpMeta::NONE
        },
        exec: Exec::Model(crate::clip_edit::edit),
        edits_motion: true,
        ..BASE
    },
    OpDef {
        name: "calibrate-camera",
        domain: "motion",
        meta: OpMeta {
            uses_render_slot: true,
            needs_ffmpeg_hash: true,
            batch_product: Some(("assets", "json")),
            ..OpMeta::NONE
        },
        exec: Exec::Model(crate::silhouette::calibrate),
        ..BASE
    },
    OpDef {
        name: "silhouette-fit",
        domain: "motion",
        meta: OpMeta {
            uses_render_slot: true,
            needs_ffmpeg_hash: true,
            batch_product: Some(("clip", "glb")),
            ..OpMeta::NONE
        },
        exec: Exec::Model(crate::silhouette::fit),
        edits_motion: true,
        ..BASE
    },
    OpDef {
        name: "sample",
        domain: "motion",
        exec: Exec::Model(crate::sample),
        fast: true,
        dry_preview: true,
        ..BASE
    },
    OpDef {
        name: "undo",
        domain: "motion",
        fast: true,
        ..BASE
    },
    OpDef {
        name: "shot",
        domain: "lookdev",
        meta: OpMeta {
            uses_render_slot: true,
            needs_ffmpeg_hash: true,
            ..OpMeta::NONE
        },
        exec: Exec::Loader(|j, load| crate::shot::execute(j, load)),
        ..BASE
    },
    OpDef {
        name: "start",
        domain: "lookdev",
        meta: OpMeta {
            uses_render_slot: true,
            needs_ffmpeg_hash: true,
            batch_product: Some(("sheets", "png")),
            ..OpMeta::NONE
        },
        exec: Exec::Model(crate::render::render),
        ..BASE
    },
    OpDef {
        name: "sheet",
        domain: "lookdev",
        meta: OpMeta {
            uses_render_slot: true,
            batch_product: Some(("sheets", "png")),
            ..OpMeta::NONE
        },
        exec: Exec::Model(crate::render::render),
        ..BASE
    },
    OpDef {
        name: "motion-sheet",
        domain: "lookdev",
        meta: OpMeta {
            uses_render_slot: true,
            batch_product: Some(("sheets", "png")),
            ..OpMeta::NONE
        },
        exec: Exec::Model(crate::motion_sheet::execute),
        ..BASE
    },
    OpDef {
        name: "compare",
        domain: "lookdev",
        meta: OpMeta {
            uses_render_slot: true,
            needs_ffmpeg_hash: true,
            batch_product: Some(("video", "mp4")),
            ..OpMeta::NONE
        },
        exec: Exec::Model(crate::render::render),
        ..BASE
    },
    OpDef {
        name: "trails",
        domain: "lookdev",
        meta: OpMeta {
            uses_render_slot: true,
            needs_ffmpeg_hash: true,
            batch_product: Some(("sheets", "png")),
            ..OpMeta::NONE
        },
        exec: Exec::Model(crate::render::render),
        ..BASE
    },
    OpDef {
        name: "shell",
        domain: "lookdev",
        meta: OpMeta {
            uses_render_slot: true,
            batch_product: Some(("sheets", "png")),
            ..OpMeta::NONE
        },
        exec: Exec::Model(crate::shell::execute),
        ..BASE
    },
    OpDef {
        name: "edit",
        domain: "cinematic",
        meta: OpMeta {
            uses_render_slot: true,
            needs_ffmpeg_hash: true,
            batch_product: Some(("video", "mp4")),
            ..OpMeta::NONE
        },
        exec: Exec::Job(crate::edit::execute),
        dry_preview: true,
        ..BASE
    },
    OpDef {
        name: "framing-qa",
        domain: "cinematic",
        exec: Exec::Loader(|j, load| crate::framing::execute(j, load)),
        ..BASE
    },
    OpDef {
        name: "beat-detect",
        domain: "cinematic",
        meta: OpMeta {
            needs_ffmpeg_hash: true,
            ..OpMeta::NONE
        },
        exec: Exec::Job(crate::audio::execute),
        ..BASE
    },
    OpDef {
        name: "reference",
        domain: "cinematic",
        meta: OpMeta {
            uses_render_slot: true,
            needs_ffmpeg_hash: true,
            batch_product: Some(("sheets", "png")),
            ..OpMeta::NONE
        },
        exec: Exec::Job(crate::reference::review),
        ..BASE
    },
    OpDef {
        name: "overlay",
        domain: "cinematic",
        meta: OpMeta {
            uses_render_slot: true,
            needs_ffmpeg_hash: true,
            batch_product: Some(("sheets", "png")),
            ..OpMeta::NONE
        },
        exec: Exec::Job(crate::reference::review),
        ..BASE
    },
    OpDef {
        name: "batch",
        domain: "pipeline",
        ..BASE
    },
    OpDef {
        name: "score",
        domain: "pipeline",
        dry_preview: true,
        ..BASE
    },
    OpDef {
        name: "diff",
        domain: "pipeline",
        exec: Exec::Model(crate::quality::diff),
        dry_preview: true,
        ..BASE
    },
    OpDef {
        name: "job-status",
        domain: "pipeline",
        ..BASE
    },
    OpDef {
        name: "job-wait",
        domain: "pipeline",
        ..BASE
    },
    OpDef {
        name: "job-cancel",
        domain: "pipeline",
        ..BASE
    },
    OpDef {
        name: "job-list",
        domain: "pipeline",
        ..BASE
    },
];
pub fn find(op: &str) -> Option<&'static OpDef> {
    OPS.iter().find(|d| d.name == op)
}
pub fn is_analysis(op: &str, mode: &J) -> bool {
    find(op)
        .and_then(|d| d.analysis_mode)
        .is_some_and(|v| mode.s().ok() == Some(v))
}
pub fn meta(op: &str) -> Option<OpMeta> {
    if let Some(def) = find(op) {
        return Some(def.meta);
    }
    if let Some(reg) = crate::ext::current()
        && let Some(h) = reg.find_op(op)
    {
        let spec = h.spec();
        return Some(OpMeta {
            uses_render_slot: spec.uses_render_slot,
            batch_product: spec.batch_product,
            ..OpMeta::NONE
        });
    }
    None
}

pub fn metrics_sidecar(op: &str, job: &J, inherited_config: &J) -> bool {
    meta(op).is_some_and(|m| m.writes_metrics_sidecar)
        && job["mode"].s().ok() != Some("extract")
        && (op != "clip-edit" || job["config"] != J::Null || *inherited_config != J::Null)
}

pub fn batch_product(op: &str, mode: &J) -> Option<(&'static str, &'static str)> {
    if is_analysis(op, mode) {
        return None;
    }
    meta(op)?.batch_product
}
pub fn resolve(j: &mut J, dir: &Path) -> R<()> {
    let absolute = |s: &str| -> R<J> {
        if s.starts_with('@') {
            Ok(st(s))
        } else {
            Ok(st(&std::path::absolute(dir.join(s))?.to_string_lossy()))
        }
    };
    if j["op"].s().ok() == Some("forma") {
        let cwd = if j["cwd"] == J::Null {
            "."
        } else {
            j["cwd"].s()?
        };
        j["cwd"] = st(&std::path::absolute(dir.join(cwd))?.to_string_lossy());
    }
    for k in [
        "model",
        "high",
        "low",
        "tool_path",
        "tracks",
        "mapping",
        "output",
        "output_overlay",
        "output_json",
        "camera_out",
        "light_track_out",
        "cameras",
        "mask_video",
        "video",
        "views",
        "views2d",
        "config",
        "thresholds",
        "humanoid_rig",
        "contacts",
        "timing",
        "root_dir",
        "audio",
        "export",
        "initial_state",
        "state_out",
        "events_out",
    ] {
        if let Ok(s) = j[k].s() {
            j[k] = absolute(s)?
        }
    }
    if let Ok(s) = j["background"]["image"].s() {
        j["background"]["image"] = absolute(s)?;
    }
    let J::Obj(fields) = j else {
        return crate::fail("expected job object");
    };
    if let Some(ref_val) = fields.get_mut("reference") {
        match ref_val {
            J::Str(s) => {
                *ref_val = absolute(s)?;
            }
            J::Arr(items) => {
                for item in items {
                    if let Ok(s) = item["image"].s() {
                        item["image"] = absolute(s)?;
                    }
                }
            }
            _ => {}
        }
    }
    for key in ["views", "views2d"] {
        if let Some(J::Obj(v)) = fields.get_mut(key) {
            for item in v.values_mut() {
                if let Ok(s) = item.s() {
                    *item = absolute(s)?
                }
            }
        }
    }
    if let Some(layer) = fields.get_mut("layer")
        && let Ok(s) = layer["model"].s()
    {
        layer["model"] = absolute(s)?;
    }
    if let Some(s) = fields
        .get("look_at")
        .and_then(|la| la["target_actor"]["model"].s().ok())
        .map(|s| s.to_owned())
        && let Some(J::Obj(la)) = fields.get_mut("look_at")
        && let Some(J::Obj(ta)) = la.get_mut("target_actor")
    {
        ta.insert("model".into(), absolute(&s)?);
    }
    if let Some(J::Arr(beats)) = fields.get_mut("beats") {
        for b in beats {
            if let Ok(s) = b["model"].s() {
                b["model"] = absolute(s)?;
            }
        }
    }
    if let Some(J::Arr(actors)) = fields.get_mut("actors") {
        for a in actors {
            if let J::Obj(actor) = a
                && let Some(J::Arr(beats)) = actor.get_mut("beats")
            {
                for b in beats {
                    if let Ok(s) = b["model"].s() {
                        b["model"] = absolute(s)?;
                    }
                }
            }
        }
    }
    if let Some(reg) = crate::ext::current() {
        if let Ok(op_name) = j["op"].s().map(str::to_owned)
            && let Some(h) = reg.find_op(&op_name)
        {
            h.resolve(j, dir)?;
        }
        for hook in reg.scene_hooks() {
            hook.resolve_fields(j, dir)?;
        }
        for hook in reg.physics_hooks() {
            hook.resolve_fields(j, dir)?;
        }
        for hook in reg.render_hooks() {
            hook.resolve_fields(j, dir)?;
        }
    }
    let J::Obj(fields) = j else {
        return crate::fail("expected job object");
    };
    for key in [
        "vfx_trails",
        "ribbon_trails",
        "vfx_particles",
        "material_overrides",
    ] {
        if let Some(J::Arr(configs)) = fields.get_mut(key) {
            for c in configs {
                for pk in ["texture", "model", "erosion_map", "back_texture"] {
                    if let Ok(path) = c[pk].s() {
                        c[pk] = absolute(path)?;
                    }
                }
                if let J::Obj(o) = c
                    && let Some(J::Obj(cs)) = o.get_mut("custom_shader")
                {
                    if let Some(p) = cs.get("glsl").and_then(|v| v.s().ok()).map(str::to_owned) {
                        cs.insert("glsl".into(), absolute(&p)?);
                    }
                    if let Some(tex_val) = cs.get_mut("textures") {
                        match tex_val {
                            J::Arr(arr) => {
                                for item in arr {
                                    if let Ok(p) = item.s().map(str::to_owned) {
                                        *item = absolute(&p)?;
                                    }
                                }
                            }
                            J::Obj(map) => {
                                for (_, item) in map.iter_mut() {
                                    if let Ok(p) = item.s().map(str::to_owned) {
                                        *item = absolute(&p)?;
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
    }
    if let Some(ms) = fields.get_mut("mesh_sequence")
        && let Ok(pat) = ms["pattern"].s()
    {
        ms["pattern"] = absolute(pat)?;
    }
    for key in ["attach", "actors", "clips", "audio_tracks", "cuts"] {
        if let Some(J::Arr(cs)) = fields.get_mut(key) {
            for c in cs {
                for k in ["video", "cameras"] {
                    if let Ok(s) = c["overlay"][k].s() {
                        c["overlay"][k] = absolute(s)?
                    }
                }
                for k in ["model", "video", "audio", "camera_out"] {
                    if let Ok(s) = c[k].s() {
                        c[k] = absolute(s)?
                    }
                }
                if let J::Obj(o) = c
                    && let Some(ms) = o.get_mut("mesh_sequence")
                    && let Ok(pat) = ms["pattern"].s()
                {
                    ms["pattern"] = absolute(pat)?;
                }
            }
        }
    }
    if let Some(J::Arr(actions)) = fields.get_mut("actions") {
        for action in actions {
            for key in ["config", "thresholds"] {
                if let Ok(s) = action[key].s() {
                    action[key] = absolute(s)?
                }
            }
            if let J::Arr(steps) = &mut action["steps"] {
                for step in steps {
                    resolve(step, dir)?
                }
            }
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resolving_a_shot_preserves_its_documented_fields() -> R<()> {
        let mut job = parse(br#"{"op":"shot","model":"robot.glb","frame":0,"output":"shot.png","point_lights":[{"id":"led","pos":[0,1,0]}]}"#)?;
        let fields = job.obj()?.keys().cloned().collect::<Vec<_>>();
        resolve(&mut job, &std::env::current_dir()?)?;
        assert!(Path::new(job["model"].s()?).is_absolute());
        assert_eq!(fields, job.obj()?.keys().cloned().collect::<Vec<_>>());
        crate::validate::request(&job)
    }

    #[test]
    fn every_schema_operation_has_metadata() {
        use std::collections::BTreeSet;
        let schema = crate::json::parse(include_bytes!("../job.schema.json")).unwrap();
        let def_ops: BTreeSet<&str> = schema["$defs"]
            .obj()
            .unwrap()
            .keys()
            .filter_map(|s| s.strip_prefix("op_"))
            .collect();
        let names: Vec<&str> = OPS.iter().map(|d| d.name).collect();
        let table_ops: BTreeSet<&str> = names.iter().copied().collect();
        assert_eq!(names.len(), table_ops.len(), "duplicate operation names");
        assert_eq!(table_ops, def_ops, "operation table and schema differ");
        let oneof_ops: BTreeSet<&str> = schema["oneOf"]
            .items()
            .unwrap()
            .iter()
            .filter_map(|entry| entry["$ref"].s().ok()?.strip_prefix("#/$defs/op_"))
            .collect();
        assert_eq!(def_ops, oneof_ops, "root oneOf and $defs/op_* drifted");
        assert!(meta("unknown-operation").is_none());
    }
}
