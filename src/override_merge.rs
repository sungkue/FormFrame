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

/// `--override` list: comma separated `*.json` fragment files and inline `dotted.key=value` items
/// (inline items form one fragment named `inline_scope`).
pub fn load_overrides(list: &str, inline_scope: &str) -> R<Vec<PatchFragment>> {
    let mut frags = Vec::new();
    let mut inline = Vec::new();
    for item in list.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        match item.split_once('=').filter(|_| !item.ends_with(".json")) {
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
