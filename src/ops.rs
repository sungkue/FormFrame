use crate::{R, json::*};
use std::path::Path;

#[derive(Default)]
pub struct OpMeta {
    pub uses_render_slot: bool,
    pub needs_ffmpeg_hash: bool,
    pub needs_forma_hash: bool,
    pub batch_product: Option<(&'static str, &'static str)>,
    pub writes_metrics_sidecar: bool,
}

pub fn meta(op: &str) -> Option<OpMeta> {
    Some(match op {
        "job-status" | "job-wait" | "job-list" | "job-cancel" | "inspect" | "mesh-qa"
        | "sample" | "score" | "diff" | "batch" | "triangulate" | "sync-check"
        | "contact-detect" | "mirror-fix" | "game-timing" | "framing-qa" | "undo" => {
            OpMeta::default()
        }
        "shape-diff" => OpMeta {
            uses_render_slot: true,
            needs_ffmpeg_hash: true,
            ..Default::default()
        },
        "beat-detect" => OpMeta {
            needs_ffmpeg_hash: true,
            ..Default::default()
        },
        "forma" => OpMeta {
            uses_render_slot: true,
            needs_forma_hash: true,
            ..Default::default()
        },
        "retopo" => OpMeta {
            uses_render_slot: true,
            needs_forma_hash: true,
            batch_product: Some(("assets", "glb")),
            ..Default::default()
        },
        "mesh-polish" => OpMeta {
            uses_render_slot: true,
            batch_product: Some(("assets", "glb")),
            ..Default::default()
        },
        "rig" => OpMeta {
            batch_product: Some(("assets", "glb")),
            ..Default::default()
        },
        "bake-maps" => OpMeta {
            uses_render_slot: true,
            needs_ffmpeg_hash: true,
            batch_product: Some(("assets", "glb")),
            ..Default::default()
        },
        "assemble" => OpMeta {
            uses_render_slot: true,
            batch_product: Some(("clip", "glb")),
            ..Default::default()
        },
        "calibrate-camera" => OpMeta {
            needs_ffmpeg_hash: true,
            uses_render_slot: true,
            batch_product: Some(("assets", "json")),
            ..Default::default()
        },
        "silhouette-fit" => OpMeta {
            needs_ffmpeg_hash: true,
            uses_render_slot: true,
            batch_product: Some(("clip", "glb")),
            ..Default::default()
        },
        "align" => OpMeta {
            needs_ffmpeg_hash: true,
            writes_metrics_sidecar: true,
            batch_product: Some(("clip", "glb")),
            ..Default::default()
        },
        "retarget" | "clip-edit" | "root-motion" => OpMeta {
            writes_metrics_sidecar: true,
            batch_product: Some(("clip", "glb")),
            ..Default::default()
        },
        "reference" | "overlay" | "start" | "trails" => OpMeta {
            uses_render_slot: true,
            needs_ffmpeg_hash: true,
            batch_product: Some(("sheets", "png")),
            ..Default::default()
        },
        "sheet" | "motion-sheet" | "shell" => OpMeta {
            uses_render_slot: true,
            batch_product: Some(("sheets", "png")),
            ..Default::default()
        },
        "compare" | "edit" => OpMeta {
            uses_render_slot: true,
            needs_ffmpeg_hash: true,
            batch_product: Some(("video", "mp4")),
            ..Default::default()
        },
        "shot" => OpMeta {
            uses_render_slot: true,
            needs_ffmpeg_hash: true,
            ..Default::default()
        },
        _ => {
            if let Some(reg) = crate::ext::current()
                && let Some(h) = reg.find_op(op)
            {
                let spec = h.spec();
                return Some(OpMeta {
                    uses_render_slot: spec.uses_render_slot,
                    batch_product: spec.batch_product,
                    ..Default::default()
                });
            }
            return None;
        }
    })
}

pub fn metrics_sidecar(op: &str, job: &J, inherited_config: &J) -> bool {
    meta(op).is_some_and(|m| m.writes_metrics_sidecar)
        && job["mode"].s().ok() != Some("extract")
        && (op != "clip-edit" || job["config"] != J::Null || *inherited_config != J::Null)
}

pub fn batch_product(op: &str, mode: &J) -> Option<(&'static str, &'static str)> {
    if (op == "root-motion" && mode.s().ok() == Some("extract"))
        || (op == "rig" && mode.s().ok() == Some("qa_only"))
    {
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
        assert!(def_ops.len() >= 33);
        for &name in &def_ops {
            assert!(meta(name).is_some(), "missing metadata for {name}");
        }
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
