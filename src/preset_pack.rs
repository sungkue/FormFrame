//! Immutable process snapshot. Schema, expansion, IPC identity and cache keys see the same data.
use crate::{J, R, batch::sha256::Hash, fail, fail_hint, parse};
use std::{collections::BTreeMap, fs, path::Path, sync::OnceLock};

const LOOK: &str = "look_preset";
const MATERIAL: &str = "material_preset";
type Packs = BTreeMap<String, BTreeMap<String, J>>;
fn builtin(family: &str) -> J {
    let bytes: &[u8] = match family {
        LOOK => include_bytes!("film/look_presets.json"),
        MATERIAL => include_bytes!("material/material_presets.json"),
        _ => unreachable!(),
    };
    parse(bytes).expect("embedded preset JSON")
}

// Deliberately exclude jobs, external inputs, recursive preset references and user shader code.
fn allowed(family: &str, key: &str) -> bool {
    match family {
        LOOK => matches!(
            key,
            "aerial_fog"
                | "ao_strength"
                | "atmosphere"
                | "background"
                | "bloom"
                | "cel_ramp"
                | "chromatic_aberration"
                | "contact_shadows"
                | "exposure"
                | "floor"
                | "fog"
                | "god_rays"
                | "grain"
                | "ink_wash"
                | "lens"
                | "lighting"
                | "outline"
                | "quality"
                | "rim_light"
                | "shading"
                | "shadows"
                | "ssaa"
                | "ssao"
                | "ssgi"
                | "ssr"
                | "sss_wrap"
                | "tonemap"
                | "tonemap_mode"
                | "vignette"
                | "color_balance"
                | "sharpen"
        ),
        MATERIAL => matches!(
            key,
            "shader"
                | "roughness"
                | "metallic"
                | "sheen"
                | "bump_strength"
                | "bump_scale"
                | "wear"
                | "wetness"
                | "dado_height"
                | "glint_cap"
                | "color"
                | "secondary_color"
                | "emissive"
                | "edge_color"
        ),
        _ => false,
    }
}
fn insert(packs: &mut Packs, doc: J) -> R<()> {
    let J::Obj(doc) = doc else {
        return fail("expected a preset pack object");
    };
    if doc.is_empty() {
        return fail("empty preset pack");
    }
    for (family, entries) in doc {
        let group = match family.as_str() {
            LOOK => "defaults",
            MATERIAL => "fields",
            _ => return Err(format!("unknown preset family {family}").into()),
        };
        let J::Obj(entries) = entries else {
            return Err(format!("{family} must be an object of named presets").into());
        };
        let existing = builtin(&family);
        let target = packs.entry(family.clone()).or_default();
        for (name, entry) in entries {
            if name.is_empty()
                || name.len() > 96
                || !name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
                || existing[&name] != J::Null
                || target.contains_key(&name)
            {
                return Err(format!("invalid or duplicate {family} name {name}").into());
            }
            for (k, v) in entry.obj()? {
                if k == "description" {
                    v.s()?;
                } else if k != group {
                    return Err(format!("unexpected {family}.{name}.{k}").into());
                }
            }
            let fields = entry[group]
                .obj()
                .map_err(|_| format!("{family}.{name} needs a {group} object"))?;
            if fields.is_empty() {
                return fail("empty preset fields");
            }
            for (key, v) in fields {
                if !allowed(&family, key) {
                    return Err(format!("unsupported {family}.{name}.{key}").into());
                }
                crate::validate::preset_field(&family, key, v)
                    .map_err(|e| format!("{name}: {e}"))?;
            }
            target.insert(name, entry);
        }
    }
    Ok(())
}
fn load(dir: &Path) -> R<Packs> {
    let mut files = fs::read_dir(dir)?.collect::<Result<Vec<_>, _>>()?;
    files.sort_by_key(|f| f.file_name());
    let mut packs = Packs::new();
    for file in files {
        let path = file.path();
        if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("json"))
            && file.file_type()?.is_file()
        {
            crate::read_json(&path)
                .and_then(|j| insert(&mut packs, j))
                .map_err(|e| format!("{}: {e}", path.display()))?;
        }
    }
    Ok(packs)
}
fn snapshot() -> &'static Result<Packs, String> {
    static PACKS: OnceLock<Result<Packs, String>> = OnceLock::new();
    PACKS.get_or_init(|| match std::env::var_os("FORMFRAME_PRESETS_DIR") {
        Some(p) if !p.is_empty() => load(Path::new(&p))
            .map_err(|e| format!("FORMFRAME_PRESETS_DIR {}: {e}", p.to_string_lossy())),
        _ => Ok(Packs::new()),
    })
}
pub(crate) fn check() -> R<()> {
    match snapshot() {
        Ok(_) => Ok(()),
        Err(e) => fail_hint(
            e,
            "Fix the JSON preset pack or unset FORMFRAME_PRESETS_DIR. See docs/ARCHITECTURE.md.",
        ),
    }
}
fn entries(family: &str) -> Option<&'static BTreeMap<String, J>> {
    snapshot().as_ref().ok()?.get(family)
}
pub(crate) fn names(family: &str) -> Vec<&'static str> {
    entries(family)
        .into_iter()
        .flat_map(|m| m.keys().map(String::as_str))
        .collect()
}
pub(crate) fn merged(family: &str) -> J {
    let mut result = builtin(family);
    if let Some(map) = entries(family) {
        for (name, value) in map {
            result[name] = value.clone();
        }
    }
    result
}
pub(crate) fn identity() -> u64 {
    static ID: OnceLock<u64> = OnceLock::new();
    *ID.get_or_init(|| {
        let Ok(packs) = snapshot() else { return 0 };
        if packs.is_empty() {
            return 0;
        }
        let doc = J::Obj(
            packs
                .iter()
                .map(|(k, v)| (k.clone(), J::Obj(v.clone())))
                .collect(),
        );
        crate::contract_types::fnv1a64(doc.dump().as_bytes())
    })
}
pub(crate) fn signature(job: &J) -> R<Option<String>> {
    fn visit(v: &J, material_rule: bool, used: &mut BTreeMap<String, &'static J>) {
        match v {
            J::Obj(obj) => {
                for (key, value) in obj {
                    let family = match key.as_str() {
                        // Terrain, hands and audio have independent preset namespaces.
                        "preset" if material_rule => MATERIAL,
                        LOOK => LOOK,
                        _ => {
                            visit(value, key == "material_overrides", used);
                            continue;
                        }
                    };
                    if let Ok(name) = value.s()
                        && let Some(bundle) = entries(family).and_then(|m| m.get(name))
                    {
                        used.insert(format!("{family}/{name}"), bundle);
                    }
                }
            }
            J::Arr(items) => {
                for item in items {
                    visit(item, material_rule, used)
                }
            }
            _ => {}
        }
    }
    check()?;
    if snapshot().as_ref().is_ok_and(Packs::is_empty) {
        return Ok(None);
    }
    let mut used = BTreeMap::new();
    visit(job, false, &mut used);
    if used.is_empty() {
        return Ok(None);
    }
    let mut hash = Hash::new()?;
    for (key, entry) in used {
        hash.add_source(&[key.as_bytes(), entry.dump().as_bytes()])?;
    }
    Ok(Some(hash.finish()?))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn strict_pack() {
        let mut packs = Packs::new();
        let valid = br#"{"look_preset":{"cool":{"defaults":{"exposure":1.2}}}}"#;
        insert(&mut packs, parse(valid).unwrap()).unwrap();
        assert!(insert(&mut packs, parse(valid).unwrap()).is_err());
        for invalid in [
            r#"{"look_preset":{"studio_pbr":{"defaults":{"exposure":1}}}}"#,
            r#"{"look_preset":{"x":{"defaults":{"exposure":"bad"}}}}"#,
            r#"{"material_preset":{"x":{"fields":{"roughness":2}}}}"#,
            r#"{"material_preset":{"x":{"fields":{"custom_shader":"evil"}}}}"#,
            r#"{"look_preset":{"x":{"defaults":{"op":"shot"}}}}"#,
            r#"{"script":"evil"}"#,
        ] {
            assert!(
                insert(&mut Packs::new(), parse(invalid.as_bytes()).unwrap()).is_err(),
                "{invalid}"
            );
        }
    }
}
