use crate::{R, fail, json::*};
use std::{borrow::Cow, sync::OnceLock};

/// Preset name -> one-line `description`, `defaults` (deep-filled under the job's own values) and optional
/// `shot_defaults` (filled the same way, only when `op` is `shot`).
pub(crate) fn look_presets() -> &'static J {
    static PRESETS: OnceLock<J> = OnceLock::new();
    PRESETS.get_or_init(|| {
        parse(include_bytes!("look_presets.json")).expect("embedded look_presets.json must parse")
    })
}

pub fn apply_look_preset(j: &J) -> R<Cow<'_, J>> {
    let mut out = Cow::Borrowed(j);
    fill_look_preset(&mut out)?;
    Ok(out)
}

pub(crate) fn fill_look_preset(j: &mut Cow<'_, J>) -> R<()> {
    if j["look_preset"] == J::Null {
        return Ok(());
    }
    let preset = &look_presets()[j["look_preset"].s()?];
    if *preset == J::Null {
        return fail("unknown look_preset; check tool describe");
    }
    let out = j.to_mut();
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
                fill(&mut out[k.as_str()], v);
            }
        }
    }
    Ok(())
}

/// The job's value wins: objects merge key by key, a null slot takes the preset value, and anything
/// else (scalar, array, `false`) replaces the preset value whole.
pub(crate) fn fill(job: &mut J, preset: &J) {
    match (&mut *job, preset) {
        (J::Null, _) => *job = preset.clone(),
        (J::Obj(own), J::Obj(defaults)) => {
            for (k, v) in defaults {
                fill(own.entry(k.clone()).or_default(), v);
            }
        }
        _ => {}
    }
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
    fn job_groups_deep_merge_over_the_preset() {
        let lens = &look_presets()["cine_golden_hour"]["defaults"]["lens"];
        let plain = apply_look_preset(&obj([
            ("op", st("shot")),
            ("look_preset", st("cine_golden_hour")),
        ]))
        .unwrap()
        .into_owned();
        // Restating a preset value (what `--override lens.edge_blur=3.5` builds) changes nothing.
        let same = parse(
            format!(
                r#"{{"op":"shot","look_preset":"cine_golden_hour","lens":{{"edge_blur":{}}}}}"#,
                lens["edge_blur"].dump()
            )
            .as_bytes(),
        )
        .unwrap();
        assert_eq!(apply_look_preset(&same).unwrap().into_owned(), plain);

        let job = parse(
            br#"{"op":"shot","look_preset":"cine_golden_hour","lens":{"edge_blur":9,"grade":{"contrast":0.2}},"light_keys":[{"frame":0}]}"#,
        )
        .unwrap();
        let out = apply_look_preset(&job).unwrap();
        assert_eq!(out["lens"]["edge_blur"].f().unwrap(), 9.0);
        assert_eq!(out["lens"]["halation"], lens["halation"]);
        assert_eq!(out["lens"]["motion_blur"], lens["motion_blur"]);
        assert_eq!(out["lens"]["grade"]["contrast"].f().unwrap(), 0.2);
        assert_eq!(
            out["lens"]["grade"]["saturation"],
            lens["grade"]["saturation"]
        );
        assert_eq!(
            out["light_keys"].items().unwrap().len(),
            1,
            "arrays replace"
        );
        assert_eq!(
            out["light_keys"].items().unwrap()[0].obj().unwrap().len(),
            1
        );

        // `false` switches a preset block off.
        let off = parse(
            br#"{"op":"shot","look_preset":"cine_epic_exterior","atmosphere":false,"god_rays":false}"#,
        )
        .unwrap();
        let out = apply_look_preset(&off).unwrap();
        assert_eq!(out["atmosphere"], J::Bool(false));
        assert_eq!(out["god_rays"], J::Bool(false));
        assert_eq!(
            out["lens"],
            look_presets()["cine_epic_exterior"]["defaults"]["lens"]
        );
    }

    #[test]
    fn every_embedded_look_preset_fills_only_missing_fields() {
        for (name, preset) in look_presets().obj().unwrap() {
            let groups = preset.obj().unwrap();
            assert!(
                groups
                    .keys()
                    .all(|g| g == "description" || g == "defaults" || g == "shot_defaults"),
                "{name}"
            );
            assert!(
                preset["description"].s().is_ok_and(|d| !d.is_empty()),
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
