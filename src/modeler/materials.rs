//! Semantic material names: one name means one look. Colors are given in sRGB and stored linear.
use super::types::ResolvedMaterial;
use crate::{J, R, discovery::suggest, fail_hint};
use std::collections::{BTreeMap, BTreeSet};

/// `(name, default sRGB hex, metallic, roughness, wear, nearest shot material preset)`.
pub const VOCAB: [(&str, &str, f64, f64, f64, &str); 24] = [
    ("brass", "#b08d3c", 1.0, 0.35, 0.40, "hero_metal"),
    ("gold", "#d4a83a", 1.0, 0.25, 0.20, "hero_metal"),
    ("steel", "#9ea3a8", 1.0, 0.30, 0.20, "brushed_steel"),
    ("iron", "#6e6f71", 1.0, 0.50, 0.40, "hero_metal"),
    ("iron_dark", "#3b3c3e", 0.9, 0.55, 0.45, "hero_metal"),
    ("bronze", "#9a6b3a", 1.0, 0.40, 0.45, "hero_metal"),
    ("copper", "#b8734a", 1.0, 0.35, 0.35, "hero_metal"),
    ("lacquer", "#1c1411", 0.0, 0.20, 0.15, "painted_steel"),
    ("lacquer_red", "#8a1c17", 0.0, 0.22, 0.15, "painted_steel"),
    ("lacquer_cloth", "#7a1a14", 0.0, 0.45, 0.20, "matte_fabric"),
    ("leather", "#6b4528", 0.0, 0.60, 0.35, "matte_fabric"),
    ("leather_dark", "#2a1d15", 0.0, 0.55, 0.35, "matte_fabric"),
    ("cloth", "#8c8478", 0.0, 0.90, 0.10, "matte_fabric"),
    ("navy_cloth", "#1d2840", 0.0, 0.88, 0.10, "matte_fabric"),
    ("silk", "#d9cfbf", 0.0, 0.35, 0.05, "matte_fabric"),
    ("skin", "#c58c68", 0.0, 0.55, 0.00, "plaster_clean"),
    ("hair", "#1a1411", 0.0, 0.45, 0.00, "matte_fabric"),
    ("wood", "#8a5a30", 0.0, 0.60, 0.25, "warm_wood"),
    ("dark_wood", "#3e2a1a", 0.0, 0.55, 0.25, "dark_wood"),
    ("stone", "#8b8881", 0.0, 0.85, 0.30, "plaster_clean"),
    ("jade", "#5e9c78", 0.0, 0.25, 0.05, "clear_glass"),
    ("gem", "#9b1b30", 0.0, 0.05, 0.00, "clear_glass"),
    ("bone", "#e0d6c2", 0.0, 0.60, 0.15, "plaster_clean"),
    ("ivory", "#eee4cf", 0.0, 0.35, 0.10, "plaster_clean"),
];

const DEF_KEYS: [&str; 14] = [
    "look",
    "srgb",
    "color",
    "metallic",
    "metal",
    "roughness",
    "rough",
    "wear",
    "alpha",
    "double_sided",
    "emissive",
    "emissive_srgb",
    "grain",
    "grain_scale",
];
const SRGB_HINT: &str = "Use \"#RRGGBB\", \"#RGB\" or [r, g, b] with sRGB values in 0..1.";

/// IEC 61966-2-1 sRGB transfer function, inverse direction (encoded 0..1 -> linear 0..1).
pub fn srgb_to_linear_channel(c: f64) -> f64 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Parses an sRGB color; returns the 0..1 channels and the normalized `#rrggbb` text.
pub fn parse_srgb(v: &J, ctx: &str) -> R<([f64; 3], String)> {
    let rgb = match v {
        J::Str(s) => {
            let hex = s.trim().strip_prefix('#').unwrap_or("");
            let digits: Option<Vec<u32>> = hex.chars().map(|c| c.to_digit(16)).collect();
            match (hex.len(), digits) {
                (6, Some(d)) => [0, 2, 4].map(|i| (d[i] * 16 + d[i + 1]) as f64 / 255.0),
                (3, Some(d)) => [0, 1, 2].map(|i| (d[i] * 17) as f64 / 255.0),
                _ => return fail_hint(format!("{ctx}: cannot read color {s:?}"), SRGB_HINT),
            }
        }
        J::Arr(a) if a.len() == 3 && a.iter().all(|x| matches!(x, J::Num(_))) => {
            let c = [0, 1, 2].map(|i| a[i].f().unwrap_or(f64::NAN));
            if c.iter().any(|x| !(0.0..=1.0).contains(x)) {
                return fail_hint(
                    format!("{ctx}: sRGB channels must be in 0..1, got {}", v.dump()),
                    "Divide 0..255 values by 255, or write \"#RRGGBB\".",
                );
            }
            c
        }
        _ => return fail_hint(format!("{ctx}: cannot read color {}", v.dump()), SRGB_HINT),
    };
    let byte = |c: f64| (c * 255.0).round() as u8;
    let hex = format!(
        "#{:02x}{:02x}{:02x}",
        byte(rgb[0]),
        byte(rgb[1]),
        byte(rgb[2])
    );
    Ok((rgb, hex))
}

pub fn vocab_names() -> Vec<&'static str> {
    VOCAB.iter().map(|e| e.0).collect()
}

fn vocab(name: &str) -> Option<&'static (&'static str, &'static str, f64, f64, f64, &'static str)> {
    VOCAB.iter().find(|e| e.0 == name)
}

fn did_you_mean<'a>(query: &str, candidates: impl IntoIterator<Item = &'a str>) -> String {
    // up to three close names: the shared ranking puts a substring (`lacquer`) before a typo fix (`lacquer_cloth`)
    let close: Vec<String> = suggest(query, candidates)
        .iter()
        .map(|c| format!("{c:?}"))
        .collect();
    if close.is_empty() {
        String::new()
    } else {
        format!("Did you mean {}? ", close.join(", "))
    }
}

fn unit_number(v: &J, ctx: &str, default: f64) -> R<f64> {
    match v {
        J::Null => Ok(default),
        J::Num(x) if (0.0..=1.0).contains(x) => Ok(*x),
        other => fail_hint(
            format!("{ctx} must be a number in 0..1, got {}", other.dump()),
            "Omit it to use the look's value, or give 0..1.",
        ),
    }
}

/// Resolves every defined material plus every vocabulary name a part uses directly.
/// Undefined names, unknown looks and a vocabulary name redefined with another look are errors.
pub fn resolve_materials(
    materials_j: &J,
    used_names: &BTreeSet<String>,
) -> R<BTreeMap<String, ResolvedMaterial>> {
    let empty = BTreeMap::new();
    let defs = match materials_j {
        J::Null => &empty,
        J::Obj(o) => o,
        other => {
            return fail_hint(
                format!(
                    "materials must be an object keyed by material name, got {}",
                    other.dump()
                ),
                "Example: \"materials\": {\"coat\": {\"look\": \"lacquer_cloth\", \"srgb\": \"#7a1a14\"}}",
            );
        }
    };
    let mut out = BTreeMap::new();
    for (name, def) in defs {
        out.insert(name.clone(), resolve_def(name, def)?);
    }
    for name in used_names {
        if out.contains_key(name) {
            continue;
        }
        if vocab(name).is_none() {
            let known = defs.keys().map(String::as_str).chain(vocab_names());
            return fail_hint(
                format!("material {name:?} is not defined"),
                format!(
                    "{}Define it as \"materials\": {{\"{name}\": {{\"look\": \"cloth\", \"srgb\": \"#808080\"}}}} or use a vocabulary name: {}.",
                    did_you_mean(name, known),
                    vocab_names().join(", ")
                ),
            );
        }
        out.insert(name.clone(), resolve_def(name, &J::Null)?);
    }
    Ok(out)
}

/// Applies the job's `materials` to the materials a script already made. A key changes only what it
/// names, so a role or grain from `mat()` stays. A name no part uses is an error, not a silent skip.
pub fn override_materials(
    materials_j: &J,
    made: &mut BTreeMap<String, ResolvedMaterial>,
    used: &BTreeSet<&str>,
) -> R<()> {
    if *materials_j == J::Null {
        return Ok(());
    }
    // A row may name only what it changes, so the colour a definition must have is filled in here.
    let mut defs = materials_j.clone();
    if let J::Obj(rows) = &mut defs {
        for row in rows.values_mut() {
            if let J::Obj(keys) = row
                && ["look", "srgb", "color"]
                    .iter()
                    .all(|k| !keys.contains_key(*k))
            {
                keys.insert("look".into(), crate::st("cloth"));
            }
        }
    }
    for (name, new) in resolve_materials(&defs, &BTreeSet::new())? {
        let Some(old) = made.get_mut(&name).filter(|_| used.contains(name.as_str())) else {
            return fail_hint(
                format!("materials.{name}: the model has no material of this name"),
                format!(
                    "{}Material names: {}.",
                    did_you_mean(&name, used.iter().copied()),
                    used.iter().copied().collect::<Vec<_>>().join(", ")
                ),
            );
        };
        let def = &materials_j[name.as_str()];
        let given = |keys: &[&str]| keys.iter().any(|k| def[*k] != J::Null);
        let look = matches!(def, J::Str(_)) || given(&["look"]);
        if look {
            old.look = new.look;
            old.shot_preset = new.shot_preset;
        }
        if look || given(&["srgb", "color"]) {
            (old.srgb, old.srgb_hex) = (new.srgb, new.srgb_hex);
            old.linear_rgba[..3].copy_from_slice(&new.linear_rgba[..3]);
        }
        if given(&["alpha"]) {
            old.linear_rgba[3] = new.linear_rgba[3];
        }
        if look || given(&["metallic", "metal"]) {
            old.metallic = new.metallic;
        }
        if look || given(&["roughness", "rough"]) {
            old.roughness = new.roughness;
        }
        if look || given(&["wear"]) {
            old.wear = new.wear;
        }
        if given(&["double_sided"]) {
            old.double_sided = new.double_sided;
        }
        if given(&["emissive", "emissive_srgb"]) {
            old.emissive_linear = new.emissive_linear;
        }
        if given(&["grain"]) {
            old.grain = new.grain;
        } else if given(&["grain_scale"]) {
            let Some((_, scale)) = &mut old.grain else {
                return fail_hint(
                    format!("materials.{name}.grain_scale: this material has no grain"),
                    "Add \"grain\": \"cloth\", \"leather\", \"hammered\", \"brushed\", or \"wood\".",
                );
            };
            *scale = def["grain_scale"].f()?;
        }
    }
    Ok(())
}

fn resolve_def(name: &str, def: &J) -> R<ResolvedMaterial> {
    let ctx = format!("materials.{name}");
    let empty = BTreeMap::new();
    let (look, o) = match def {
        J::Null => (None, &empty),
        J::Str(look) => (Some(look.as_str()), &empty),
        J::Obj(o) => {
            if let Some(k) = o.keys().find(|k| !DEF_KEYS.contains(&k.as_str())) {
                let extra = if k == "color" {
                    "Use \"srgb\" (e.g. \"#7a1a14\" or [r, g, b]) instead of \"color\". "
                } else {
                    ""
                };
                return fail_hint(
                    format!("{ctx}: unknown key {k:?}"),
                    format!(
                        "{extra}{}Allowed keys: {}.",
                        did_you_mean(k, DEF_KEYS),
                        DEF_KEYS.join(", ")
                    ),
                );
            }
            let look = match o.get("look") {
                None | Some(J::Null) => None,
                Some(J::Str(s)) => Some(s.as_str()),
                Some(other) => {
                    return fail_hint(
                        format!("{ctx}.look must be a string, got {}", other.dump()),
                        format!("Use one of: {}.", vocab_names().join(", ")),
                    );
                }
            };
            (look, o)
        }
        other => {
            return fail_hint(
                format!(
                    "{ctx}: expected an object or a look name, got {}",
                    other.dump()
                ),
                format!("Example: \"{name}\": {{\"look\": \"leather\", \"srgb\": \"#2a1d15\"}}"),
            );
        }
    };
    let color_val = o
        .get("srgb")
        .filter(|v| **v != J::Null)
        .or_else(|| o.get("color").filter(|v| **v != J::Null));
    let look = match (look, vocab(name)) {
        (Some(l), _) => l,
        (None, Some(own)) => own.0,
        (None, None) if color_val.is_some() => "cloth",
        (None, None) => {
            return fail_hint(
                format!("{ctx}: missing look or color"),
                format!(
                    "Add \"color\"/\"srgb\" or \"look\": one of {}.",
                    vocab_names().join(", ")
                ),
            );
        }
    };
    let Some(&(look, hex, metallic, roughness, wear, preset)) = vocab(look) else {
        return fail_hint(
            format!("{ctx}: unknown look {look:?}"),
            format!(
                "{}Looks: {}.",
                did_you_mean(look, vocab_names()),
                vocab_names().join(", ")
            ),
        );
    };
    let (srgb, srgb_hex) = match color_val {
        None => parse_srgb(&crate::st(hex), &ctx)?,
        Some(c) => parse_srgb(c, &format!("{ctx}.color"))?,
    };
    let emissive_val = o
        .get("emissive")
        .filter(|v| **v != J::Null)
        .or_else(|| o.get("emissive_srgb").filter(|v| **v != J::Null));
    let emissive_linear = match emissive_val {
        None => None,
        Some(c) => Some(
            parse_srgb(c, &format!("{ctx}.emissive"))?
                .0
                .map(srgb_to_linear_channel),
        ),
    };
    let double_sided = match o.get("double_sided") {
        None | Some(J::Null) => false,
        Some(J::Bool(b)) => *b,
        Some(other) => {
            return fail_hint(
                format!(
                    "{ctx}.double_sided must be true or false, got {}",
                    other.dump()
                ),
                "Use true for thin cloth or single-layer shells seen from both sides.",
            );
        }
    };
    let lin = srgb.map(srgb_to_linear_channel);
    let alpha = unit_number(
        o.get("alpha").unwrap_or(&J::Null),
        &format!("{ctx}.alpha"),
        1.0,
    )?;
    let metal_v = o
        .get("metallic")
        .filter(|v| **v != J::Null)
        .or_else(|| o.get("metal"))
        .unwrap_or(&J::Null);
    let rough_v = o
        .get("roughness")
        .filter(|v| **v != J::Null)
        .or_else(|| o.get("rough"))
        .unwrap_or(&J::Null);
    let grain = match o.get("grain") {
        None | Some(J::Null) => None,
        Some(J::Str(gs)) => {
            let gk = super::grain::GrainKind::parse(gs)?;
            let gscale = o
                .get("grain_scale")
                .filter(|v| **v != J::Null)
                .map(|v| v.opt_f(gk.default_scale()))
                .transpose()?
                .unwrap_or_else(|| gk.default_scale());
            Some((gk, gscale))
        }
        Some(other) => {
            return fail_hint(
                format!("{ctx}.grain must be a string, got {}", other.dump()),
                "Choose grain from: \"cloth\", \"leather\", \"hammered\", \"brushed\", or \"wood\".",
            );
        }
    };
    Ok(ResolvedMaterial {
        name: name.to_owned(),
        look: look.to_owned(),
        srgb,
        srgb_hex,
        linear_rgba: [lin[0], lin[1], lin[2], alpha],
        metallic: unit_number(metal_v, &format!("{ctx}.metallic"), metallic)?,
        roughness: unit_number(rough_v, &format!("{ctx}.roughness"), roughness)?,
        wear: unit_number(
            o.get("wear").unwrap_or(&J::Null),
            &format!("{ctx}.wear"),
            wear,
        )?,
        shot_preset: preset,
        double_sided,
        emissive_linear,
        grain,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modeler::units::tests::err_parts;
    use crate::{parse, st};

    fn used(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn srgb_transfer_matches_iec_61966_2_1() {
        assert_eq!(srgb_to_linear_channel(0.0), 0.0);
        assert!((srgb_to_linear_channel(1.0) - 1.0).abs() < 1e-12);
        assert!((srgb_to_linear_channel(0.04045) - 0.04045 / 12.92).abs() < 1e-12);
        assert!((srgb_to_linear_channel(0.5) - 0.214_041_140_5).abs() < 1e-9);
        assert!((srgb_to_linear_channel(128.0 / 255.0) - 0.215_860_500_9).abs() < 1e-9);
    }

    #[test]
    fn colors_parse_from_hex_and_unit_arrays() {
        let (c, hex) = parse_srgb(&st("#7A1a14"), "t").unwrap();
        assert_eq!(hex, "#7a1a14");
        assert!((c[0] - 122.0 / 255.0).abs() < 1e-12);
        assert_eq!(
            parse_srgb(&st("#fff"), "t").unwrap(),
            ([1.0; 3], "#ffffff".into())
        );
        let (_, hex) = parse_srgb(&parse(b"[0.5, 0.25, 1]").unwrap(), "t").unwrap();
        assert_eq!(hex, "#8040ff");
        let (_, h) = err_parts(parse_srgb(&parse(b"[255, 0, 0]").unwrap(), "t"));
        assert!(h.contains("255"), "{h}");
        assert!(parse_srgb(&st("#12345"), "t").is_err());
        assert!(parse_srgb(&st("red"), "t").is_err());
    }

    #[test]
    fn materials_resolve_to_linear_base_color() {
        let defs = parse(br##"{"coat":{"look":"lacquer_cloth","srgb":"#808080"},"skin":{"srgb":"#b98463"},"trim":"cloth"}"##).unwrap();
        let m = resolve_materials(&defs, &used(&["coat", "brass", "trim"])).unwrap();
        assert_eq!(
            m.keys().collect::<Vec<_>>(),
            ["brass", "coat", "skin", "trim"]
        );
        let coat = &m["coat"];
        assert_eq!(
            (coat.look.as_str(), coat.shot_preset),
            ("lacquer_cloth", "matte_fabric")
        );
        assert!((coat.linear_rgba[0] - 0.215_860_500_9).abs() < 1e-9);
        assert_eq!(coat.linear_rgba[3], 1.0);
        assert_eq!(m["skin"].srgb_hex, "#b98463");
        assert_eq!(m["skin"].look, "skin");
        assert_eq!(m["brass"].srgb_hex, "#b08d3c");
        assert_eq!((m["brass"].metallic, m["brass"].wear), (1.0, 0.40));
        assert_eq!(m["trim"].look, "cloth");
        for (_, _, _, _, _, preset) in VOCAB {
            assert!(
                [
                    "hero_metal",
                    "brushed_steel",
                    "painted_steel",
                    "warm_wood",
                    "dark_wood",
                    "clear_glass",
                    "matte_fabric",
                    "plaster_clean"
                ]
                .contains(&preset)
            );
        }
    }

    #[test]
    fn material_mistakes_explain_the_fix() {
        let (e, h) = err_parts(resolve_materials(&J::Null, &used(&["brss"])));
        assert!(e.contains("brss") && h.contains("\"brass\""), "{e} / {h}");
        let defs = parse(br#"{"coat":{"look":"lacquer_clth"}}"#).unwrap();
        let (_, h) = err_parts(resolve_materials(&defs, &used(&["coat"])));
        assert!(h.contains("\"lacquer_cloth\""), "{h}");
        let defs = parse(
            br##"{"coat":{"srgb":"#123456"},"alt":{"color":"#abcdef","metal":0.4,"rough":0.3}}"##,
        )
        .unwrap();
        let custom = resolve_materials(&defs, &used(&["coat", "alt"])).unwrap();
        assert_eq!(custom["coat"].srgb_hex, "#123456");
        assert_eq!(custom["alt"].srgb_hex, "#abcdef");
        let defs = parse(br#"{"coat":{"look":"cloth","roughness":2}}"#).unwrap();
        assert!(resolve_materials(&defs, &used(&[])).is_err());
    }
}
