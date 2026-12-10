use crate::{R, fail, json::*};
use std::{borrow::Cow, sync::OnceLock};

/// Preset name -> `defaults` (fill fields the job leaves null) and optional
/// `shot_defaults` (filled the same way, only when `op` is `shot`).
fn look_presets() -> &'static J {
    static PRESETS: OnceLock<J> = OnceLock::new();
    PRESETS.get_or_init(|| {
        parse(include_bytes!("look_presets.json")).expect("embedded look_presets.json must parse")
    })
}

pub fn apply_look_preset(j: &J) -> R<Cow<'_, J>> {
    if j["look_preset"] == J::Null {
        return Ok(Cow::Borrowed(j));
    }
    let preset = &look_presets()[j["look_preset"].s()?];
    if *preset == J::Null {
        return fail("unknown look_preset; check tool describe");
    }
    let mut out = j.clone();
    out["look_preset"] = J::Null;
    let groups: &[&str] = if out["op"].s().ok() == Some("shot") {
        &["defaults", "shot_defaults"]
    } else {
        &["defaults"]
    };
    let suppress_default_lights = out["default_lights"] == J::Bool(false);
    for group in groups {
        if let J::Obj(fields) = &preset[*group] {
            for (k, v) in fields {
                if suppress_default_lights && k == "light_keys" {
                    continue;
                }
                if out[k.as_str()] == J::Null {
                    out[k.as_str()] = v.clone();
                }
            }
        }
    }
    Ok(Cow::Owned(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn look_preset_expands_defaults_and_respects_explicit_overrides() {
        let shot =
            parse(br#"{"op":"shot","look_preset":"night_interior","ssr":false,"exposure":1.25}"#)
                .unwrap();
        let expanded = apply_look_preset(&shot).unwrap();
        assert_eq!(expanded["tonemap_mode"].s().unwrap(), "agx");
        assert_eq!(expanded["ssgi"].f().unwrap(), 0.5);
        assert_eq!(expanded["ssr"], J::Bool(false));
        assert_eq!(expanded["exposure"].f().unwrap(), 1.25);
        assert_eq!(expanded["light_keys"].items().unwrap().len(), 1);
        assert_eq!(expanded["look_preset"], J::Null);

        let sheet = parse(br#"{"op":"sheet","look_preset":"night_interior"}"#).unwrap();
        let expanded_sheet = apply_look_preset(&sheet).unwrap();
        assert_eq!(expanded_sheet["tonemap_mode"].s().unwrap(), "agx");
        assert_eq!(expanded_sheet["light_keys"], J::Null);

        for name in [
            "ink_wash_drama",
            "stylized_cel",
            "dark_fantasy_rim",
            "modeling_catchlight",
            "cine_golden_hour",
            "cine_anamorphic",
            "cine_storm",
            "cine_epic_exterior",
        ] {
            let mut j = obj([("op", st("shot")), ("look_preset", st(name))]);
            if name == "ink_wash_drama" {
                j["outline"] = J::Bool(false);
            }
            let exp = apply_look_preset(&j).unwrap();
            assert_eq!(exp["look_preset"], J::Null);
            if name == "ink_wash_drama" {
                assert_eq!(exp["outline"], J::Bool(false));
            }
        }

        let bad = parse(br#"{"op":"shot","look_preset":"nonexistent"}"#).unwrap();
        assert!(apply_look_preset(&bad).is_err());

        let dark = parse(br#"{"op":"shot","look_preset":"night_interior","default_lights":false}"#)
            .unwrap();
        let exp_dark = apply_look_preset(&dark).unwrap();
        assert_eq!(exp_dark["light_keys"], J::Null);

        let dark_keyed = parse(
            br#"{"op":"shot","look_preset":"night_interior","default_lights":false,"light_keys":[{"frame":0,"key_intensity":2.0}]}"#,
        )
        .unwrap();
        let exp_dark_keyed = apply_look_preset(&dark_keyed).unwrap();
        assert_eq!(exp_dark_keyed["light_keys"].items().unwrap().len(), 1);
    }

    #[test]
    fn every_embedded_look_preset_fills_only_missing_fields() {
        for (name, preset) in look_presets().obj().unwrap() {
            let groups = preset.obj().unwrap();
            assert!(
                groups
                    .keys()
                    .all(|g| g == "defaults" || g == "shot_defaults"),
                "{name}"
            );
            let defaults = groups["defaults"].obj().unwrap();
            let shot_only = preset["shot_defaults"].obj().map_or(0, |o| o.len());
            for op in ["shot", "sheet"] {
                let job = obj([("op", st(op)), ("look_preset", st(name))]);
                let filled = apply_look_preset(&job).unwrap();
                let expected = defaults.len() + if op == "shot" { shot_only } else { 0 };
                assert_eq!(filled.obj().unwrap().len(), 2 + expected, "{name} {op}");
                for (k, v) in defaults {
                    assert_eq!(&filled[k.as_str()], v, "{name} {op} {k}");
                }

                let mut user = job.clone();
                for k in defaults.keys() {
                    user[k.as_str()] = st("user");
                }
                let kept = apply_look_preset(&user).unwrap();
                for k in defaults.keys() {
                    assert_eq!(kept[k.as_str()], st("user"), "{name} {op} {k}");
                }
            }
        }
    }
}
