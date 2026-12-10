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
                frags.push(
                    PatchFragment::from_json(&j).map_err(|e| format!("override {item}: {e}"))?,
                );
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
