//! Non-destructive fork-join overlay: N patch fragments over a read-only scene, with key conflicts reported, never silently overwritten.
use crate::R;
use crate::contract_types::PatchFragment;
use crate::json::{J, arr, obj, parse, st};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq)]
pub struct MergeConflict {
    pub key: String,
    /// (earlier scope, later scope)
    pub scopes: (String, String),
    /// (earlier value, later value)
    pub values: (J, J),
}

impl MergeConflict {
    pub fn to_json(&self) -> J {
        obj([
            ("key", st(&self.key)),
            ("scopes", arr([st(&self.scopes.0), st(&self.scopes.1)])),
            (
                "values",
                arr([self.values.0.clone(), self.values.1.clone()]),
            ),
        ])
    }
}

/// Read-only walk: can every segment be followed (or created) without touching a scalar / missing array slot?
fn reachable(j: &J, segs: &[&str]) -> bool {
    let Some((s, rest)) = segs.split_first() else {
        return true;
    };
    match j {
        J::Null => true,
        J::Obj(m) => m.get(*s).is_none_or(|c| reachable(c, rest)),
        // Conflict checks compare paths as strings. An array slot must have one spelling.
        J::Arr(_) if s.starts_with('+') || (s.len() > 1 && s.starts_with('0')) => false,
        J::Arr(a) => s
            .parse::<usize>()
            .ok()
            .and_then(|i| a.get(i))
            .is_some_and(|c| reachable(c, rest)),
        _ => false,
    }
}

/// Sets a dotted path (`a.b.0.c`), creating missing objects; array indexes must exist. Returns false when unreachable.
pub fn set_path(j: &mut J, path: &str, v: J) -> bool {
    let segs: Vec<&str> = path.split('.').collect();
    if path.is_empty() || segs.iter().any(|s| s.is_empty()) || !reachable(j, &segs) {
        return false;
    }
    let mut cur = j;
    for s in segs {
        if *cur == J::Null {
            *cur = J::Obj(BTreeMap::new());
        }
        cur = match cur {
            J::Obj(m) => m.entry(s.to_string()).or_default(),
            J::Arr(a) => &mut a[s.parse::<usize>().unwrap_or(0)], // checked by `reachable`
            _ => return false,
        };
    }
    *cur = v;
    true
}

/// The one rule for every patch made for a job (explore cells, extension gate fixes): applied to
/// a copy of the job it was made for, each dotted path must exist there, must reach the render (no key track overrides
/// it, see `keyed_over`), and the patched job must pass `validate`, the check the job itself passes at submit. Core
/// passes `validate::request`; an extension passes its own parse, which knows its modes (pro-cosmos: `frame_keys`
/// excludes `camera`, so a `camera.look_at` fix on a keyed cosmos is refused). Ok is the patched job; Err says why
/// the patch is not offered.
pub fn check_patch(
    job: &J,
    params: &[(String, J)],
    validate: &dyn Fn(&J) -> R<()>,
) -> Result<J, String> {
    let seen = crate::film::apply_look_preset(job).map_err(|e| e.to_string())?;
    let mut out = job.clone();
    for (path, v) in params {
        if let Some(key) = keyed_over(&seen, path) {
            return Err(format!("{path}: {key} overrides it from the first frame"));
        }
        if !set_path(&mut out, path, v.clone()) {
            return Err(format!("{path}: no such place in the job"));
        }
    }
    validate(&out).map_err(|e| e.to_string())?;
    Ok(out)
}

/// The key that sets the static field `path` from the shot's first frame on, so a patch to it never reaches the
/// render although the job validates: the core form of a mode mismatch. Key 0 of `camera_keys` applies from frame 0
/// (`shot_size` resets the framing fields); a `light_keys` key at or before the first rendered frame replaces the
/// field for good, since later keys carry it forward.
/// shortcut: knows camera_keys and light_keys (`exposure`, `point_lights` / `spot_lights` by id or index); add a
/// track here when another key list gets a static twin.
fn keyed_over(job: &J, path: &str) -> Option<String> {
    let segs: Vec<&str> = path.split('.').collect();
    if let ["camera", field] = segs[..] {
        let key = job["camera_keys"].list().ok()?.first()?;
        let framing = [
            "pos",
            "target",
            "distance",
            "yaw_deg",
            "pitch_deg",
            "fov_deg",
        ];
        let by = if key[field] != J::Null {
            field
        } else if key["shot_size"] != J::Null && framing.contains(&field) {
            "shot_size"
        } else {
            return None;
        };
        return Some(format!("camera_keys[0].{by}"));
    }
    let first = job["frame"].u().or(job["start_frame"].u()).unwrap_or(0);
    let key = job["light_keys"].list().ok()?.first()?;
    if key["frame"].u().ok()? > first {
        return None;
    }
    match segs[..] {
        ["exposure"] => (key["exposure"] != J::Null).then(|| "light_keys[0].exposure".to_string()),
        [group @ ("point_lights" | "spot_lights"), index, field] => {
            let index: usize = index.parse().ok()?;
            let id = &job[group].list().ok()?.get(index)?["id"];
            // a keyed light names its target by id, else by position (as `LocalLights::parse` matches it)
            let keyed = key[group].list().ok()?;
            let k = keyed.iter().enumerate().position(|(n, p)| {
                if p["id"] == J::Null {
                    n == index
                } else {
                    p["id"] == *id
                }
            })?;
            (keyed[k][field] != J::Null).then(|| format!("light_keys[0].{group}[{k}].{field}"))
        }
        _ => None,
    }
}

pub(crate) fn override_items(list: &str) -> impl Iterator<Item = &str> {
    list.split(',').map(str::trim).filter(|s| !s.is_empty())
}

/// `--override` list: comma separated `*.json` fragment files and inline `dotted.key=value` items
/// (inline items form one fragment named `inline_scope`).
pub fn load_overrides(list: &str, inline_scope: &str) -> R<Vec<PatchFragment>> {
    let mut frags = Vec::new();
    let mut inline = Vec::new();
    for item in override_items(list) {
        // Any `=` makes a key=value pair, even when the value names a `.json` output file.
        match item.split_once('=') {
            Some((k, v)) => {
                let v = v.trim();
                inline.push((
                    k.trim().to_string(),
                    parse(v.as_bytes()).unwrap_or_else(|_| st(v)),
                ));
            }
            None => {
                let bytes = std::fs::read(item).map_err(|e| format!("override {item}: {e}"))?;
                let j = parse(&bytes).map_err(|e| format!("override {item}: {e}"))?;
                frags.push(file_fragment(&j, item).map_err(|e| format!("override {item}: {e}"))?);
            }
        }
    }
    if !inline.is_empty() {
        frags.push(PatchFragment {
            scope: inline_scope.to_string(),
            params: inline,
        });
    }
    Ok(frags)
}

/// An `--out-patch` wrapper (`{"params":{..}}` plus optional `"scope"`), else a plain flat-dotted or nested
/// object flattened to leaf paths (arrays are leaves). Without a `scope`, the file stem names the fragment.
fn file_fragment(j: &J, item: &str) -> R<PatchFragment> {
    fn leaves(j: &J, path: String, out: &mut Vec<(String, J)>) {
        match j {
            J::Obj(m) => m
                .iter()
                .for_each(|(k, v)| leaves(v, format!("{path}.{k}"), out)),
            _ => out.push((path, j.clone())),
        }
    }
    let m = j.obj()?;
    let stem = std::path::Path::new(item)
        .file_stem()
        .map_or_else(|| item.to_string(), |s| s.to_string_lossy().into_owned());
    if m.contains_key("params") && m.keys().all(|k| k == "params" || k == "scope") {
        let scope = match &j["scope"] {
            J::Null => stem,
            s => s.s()?.to_string(),
        };
        let params = j["params"].obj()?;
        return Ok(PatchFragment {
            scope,
            params: params.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
        });
    }
    let mut params = Vec::new();
    for (k, v) in m {
        leaves(v, k.clone(), &mut params);
    }
    Ok(PatchFragment {
        scope: stem,
        params,
    })
}

/// Deep overlay of `fragments` (in order) onto a clone of `base`. The same key set to different values by two
/// fragments is a conflict: the later value is applied and the conflict is listed.
pub fn overlay(base: &J, fragments: &[PatchFragment]) -> (J, Vec<MergeConflict>) {
    let mut out = base.clone();
    let mut conflicts = Vec::new();
    let mut seen: BTreeMap<&str, (&str, &J)> = BTreeMap::new();
    for f in fragments {
        for (key, value) in &f.params {
            if let Some((scope, prev)) = seen.get(key.as_str()).filter(|(_, p)| *p != value) {
                conflicts.push(MergeConflict {
                    key: key.clone(),
                    scopes: (scope.to_string(), f.scope.clone()),
                    values: ((*prev).clone(), value.clone()),
                });
            }
            seen.insert(key, (&f.scope, value));
            if !set_path(&mut out, key, value.clone()) {
                conflicts.push(MergeConflict {
                    key: format!("unreachable:{key}"),
                    scopes: (f.scope.clone(), f.scope.clone()),
                    values: (J::Null, value.clone()),
                });
            }
        }
    }
    (out, conflicts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::J::Num;

    fn base() -> J {
        parse(br#"{"bodies":{"n":1},"ship":{"yaw":0},"plume":{"gain":1,"layers":[{"gain":1},{"gain":2}]}}"#).unwrap()
    }
    fn frag(scope: &str, p: &[(&str, J)]) -> PatchFragment {
        PatchFragment {
            scope: scope.into(),
            params: p.iter().map(|(k, v)| (k.to_string(), v.clone())).collect(),
        }
    }

    #[test]
    fn three_worker_patches_merge() {
        let b = base();
        let before = b.clone();
        let fs = [
            frag("bodies", &[("bodies.n", Num(5.))]),
            frag(
                "ship",
                &[("ship.yaw", Num(0.5)), ("ship.extra.deep", Num(1.))],
            ),
            frag("plume", &[("plume.layers.0.gain", Num(9.))]),
        ];
        let (out, conflicts) = overlay(&b, &fs);
        assert!(conflicts.is_empty());
        assert_eq!(out["bodies"]["n"], Num(5.));
        assert_eq!(out["ship"]["yaw"], Num(0.5));
        assert_eq!(out["ship"]["extra"]["deep"], Num(1.));
        assert_eq!(out["plume"]["layers"].items().unwrap()[0]["gain"], Num(9.));
        assert_eq!(b, before);
    }

    #[test]
    fn same_key_conflict_is_reported() {
        let b = base();
        let (out, c) = overlay(
            &b,
            &[
                frag("a", &[("plume.gain", Num(2.))]),
                frag("b", &[("plume.gain", Num(3.))]),
            ],
        );
        assert_eq!(out["plume"]["gain"], Num(3.));
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].scopes, ("a".to_string(), "b".to_string()));
        assert_eq!(c[0].values, (Num(2.), Num(3.)));
        assert_eq!(
            c[0].to_json().dump(),
            r#"{"key":"plume.gain","scopes":["a","b"],"values":[2,3]}"#
        );
        let (_, c) = overlay(
            &b,
            &[
                frag("a", &[("plume.gain", Num(2.))]),
                frag("b", &[("plume.gain", Num(2.))]),
            ],
        );
        assert!(c.is_empty());
    }

    #[test]
    fn inline_and_file_overrides() {
        let dir =
            std::env::temp_dir().join(format!("ff_override_{}_{}", std::process::id(), line!()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("file.json");
        std::fs::write(&file, frag("f", &[("ship.yaw", Num(1.))]).to_json().dump()).unwrap();
        let list = format!("{}, ship.yaw=0.5,ship.name=hero,", file.display());
        let fs = load_overrides(&list, "inline").unwrap();
        assert_eq!(fs.len(), 2);
        assert_eq!(fs[0].scope, "f");
        assert_eq!(fs[1].scope, "inline");
        assert_eq!(
            fs[1].params,
            vec![
                ("ship.yaw".to_string(), Num(0.5)),
                ("ship.name".to_string(), st("hero"))
            ]
        );
        assert!(load_overrides(&dir.join("missing.json").display().to_string(), "inline").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn plain_override_files_merge_per_leaf() {
        let dir =
            std::env::temp_dir().join(format!("ff_override_{}_{}", std::process::id(), line!()));
        std::fs::create_dir_all(&dir).unwrap();
        let write = |name: &str, body: &str| {
            let p = dir.join(name);
            std::fs::write(&p, body).unwrap();
            p.display().to_string()
        };
        let flat = write("flat.json", r#"{"ship.yaw":2,"plume.layers.1.gain":7}"#);
        let nested = write(
            "nested.json",
            r#"{"camera":{"fov_deg":30},"plume":{"gain":4}}"#,
        );
        let wrapped = write("wrapped.json", r#"{"params":{"bodies.n":3}}"#);
        let fs = load_overrides(&format!("{flat},{nested},{wrapped},ship.yaw=2"), "cli").unwrap();
        let scopes: Vec<&str> = fs.iter().map(|f| f.scope.as_str()).collect();
        assert_eq!(scopes, ["flat", "nested", "wrapped", "cli"]);
        let mut b = base();
        set_path(
            &mut b,
            "camera",
            parse(br#"{"fov_deg":50,"pos":[0,1,2]}"#).unwrap(),
        );
        let (out, c) = overlay(&b, &fs);
        assert!(c.is_empty(), "{c:?}");
        assert_eq!(out["ship"]["yaw"], Num(2.));
        assert_eq!(out["plume"]["layers"].items().unwrap()[1]["gain"], Num(7.));
        assert_eq!(out["camera"]["fov_deg"], Num(30.));
        assert_eq!(out["camera"]["pos"], b["camera"]["pos"], "siblings survive");
        assert_eq!(out["plume"]["gain"], Num(4.));
        assert_eq!(out["bodies"]["n"], Num(3.));

        let other = write("other.json", r#"{"plume":{"gain":5}}"#);
        let fs = load_overrides(&format!("{nested},{other}"), "cli").unwrap();
        let (_, c) = overlay(&base(), &fs);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].key, "plume.gain");
        assert_eq!(c[0].scopes, ("nested".to_string(), "other".to_string()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn shot(extra: &str) -> J {
        parse(
            format!(r#"{{"op":"shot","model":"m.glb","output":"o.png","frame":0,"bloom":{{"intensity":0.4}}{extra}}}"#)
                .as_bytes(),
        )
        .unwrap()
    }

    fn one(k: &str, v: J) -> Vec<(String, J)> {
        vec![(k.to_string(), v)]
    }

    #[test]
    fn a_patch_must_validate_and_reach_the_render() {
        let request = &crate::validate::request;
        let ok = check_patch(&shot(""), &one("bloom.intensity", Num(0.2)), request).unwrap();
        assert_eq!(ok["bloom"]["intensity"], Num(0.2));
        // the job's own submit check refuses it: the reason names the field
        let e = check_patch(&shot(""), &one("exposure", Num(-1.)), request).unwrap_err();
        assert!(e.contains("exposure"), "{e}");
        let e = check_patch(&shot(""), &one("bloom.intensity.deep", Num(1.)), request).unwrap_err();
        assert!(e.contains("no such place"), "{e}");

        // mode: a key track owns the static field from the first frame on
        let keyed = shot(r#","camera":{"distance":4},"camera_keys":[{"frame":10,"distance":6}]"#);
        let e = check_patch(&keyed, &one("camera.distance", Num(3.)), request).unwrap_err();
        assert!(e.contains("camera_keys[0].distance"), "{e}");
        assert!(check_patch(&keyed, &one("camera.yaw_deg", Num(30.)), request).is_ok());
        let lit = shot(
            r#","exposure":1,
            "point_lights":[{"id":"lamp","pos":[0,1,0],"intensity":2},{"pos":[1,1,0],"intensity":2}],
            "light_keys":[{"frame":0,"exposure":0.5,"point_lights":[{"id":"lamp","intensity":4}]}]"#,
        );
        let e = check_patch(&lit, &one("exposure", Num(2.)), request).unwrap_err();
        assert!(e.contains("light_keys[0].exposure"), "{e}");
        let e = check_patch(&lit, &one("point_lights.0.intensity", Num(1.)), request).unwrap_err();
        assert!(e.contains("light_keys[0].point_lights[0].intensity"), "{e}");
        assert!(check_patch(&lit, &one("point_lights.1.intensity", Num(1.)), request).is_ok());
        assert!(check_patch(&lit, &one("light_keys.0.exposure", Num(0.4)), request).is_ok());
        // a key after the first rendered frame leaves the static value live until then
        let later = shot(r#","exposure":1,"light_keys":[{"frame":12,"exposure":0.5}]"#);
        assert!(check_patch(&later, &one("exposure", Num(2.)), request).is_ok());

        // an extension passes its own parse, which rules out its own mode conflict
        let cosmos = parse(br#"{"frame_keys":[{"frame":0}]}"#).unwrap();
        let parse_cosmos = |c: &J| -> R<()> {
            if c["frame_keys"] != J::Null && c["camera"] != J::Null {
                crate::fail("cosmos: use either frame_keys or camera, not both")
            } else {
                Ok(())
            }
        };
        let e = check_patch(
            &cosmos,
            &one("camera.look_at", st("jupiter")),
            &parse_cosmos,
        )
        .unwrap_err();
        assert!(e.contains("not both"), "{e}");
    }

    #[test]
    fn unreachable_key_is_listed() {
        let b = base();
        let (out, c) = overlay(
            &b,
            &[frag(
                "x",
                &[("plume.layers.7.gain", Num(1.)), ("ship.yaw.deep", Num(1.))],
            )],
        );
        assert_eq!(out, b);
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].key, "unreachable:plume.layers.7.gain");
    }
}
