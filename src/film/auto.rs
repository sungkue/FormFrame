//! `shot.auto` (opt-in; w3l 2.0-2.4): which look choices the engine fills where the job left them open (camera,
//! stage, exposure), the job fields each auto stage fills, and the fields a look_preset filled.
use super::{apply_look_preset, look_presets};
use crate::{R, fail, json::*};

/// The auto stage: which job fields it fills (`StageKind::fields`).
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum StageKind {
    Studio,
    Exterior,
}

/// Auto exposure: the display-luma band (0..1) the subject's median is brought into, and the frame metered
/// (None = the shot's first frame).
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct ExposureCfg {
    pub band: [f64; 2],
    pub meter_frame: Option<usize>,
}

impl ExposureCfg {
    const DEFAULT: Self = Self {
        band: [0.33, 0.65],
        meter_frame: None,
    };
}

/// What `shot.auto` fills for this job: each component is on only when the request asked for it and the job left
/// that choice open. `Default` = all off (no `auto`, or `auto: false`).
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub(crate) struct AutoSwitch {
    pub camera: bool,
    pub stage: Option<StageKind>,
    pub exposure: Option<ExposureCfg>,
    pub temporal: bool,
}

/// `camera` keys that modify whatever framing applies and so leave the framing to `auto`.
const CAMERA_MODIFIERS: [&str; 2] = ["move", "handheld_drift"];
/// Job fields that place the camera themselves.
const CAMERA_FIELDS: [&str; 4] = ["camera_keys", "follow_actor", "follow_bone", "coverage"];
/// Job fields that choose the stage themselves (a look_preset brings its own rig).
const STAGE_FIELDS: [&str; 13] = [
    "hdri",
    "background",
    "atmosphere",
    "floor",
    "floor_color",
    "terrain",
    "lighting",
    "light_keys",
    "default_lights",
    "look_preset",
    "fog",
    "aerial_fog",
    "pbr",
];

/// Physical shots inherit photographic defaults. Keep diagnostic and authored looks exact.
pub(crate) fn photographic(j: &J) -> bool {
    (j["render_profile"].s().ok() == Some("cinematic")
        || (j["quality"].s().ok() == Some("high") && j["pbr"] == J::Bool(true)))
        && j["auto"] != J::Bool(false)
        && j["pbr"] != J::Bool(false)
        && j["quality"].s().ok() != Some("fast")
        && j["lighting"].s().ok() != Some("legacy")
        && j["default_lights"] != J::Bool(false)
        && j["tonemap"] != J::Bool(false)
        && ["look_preset", "npr", "outline", "passes"]
            .iter()
            .all(|k| j[*k] == J::Null)
}

impl AutoSwitch {
    /// `j["auto"]` of `j`, the shot job as the request wrote it (before its look_preset is merged: a preset's values
    /// are not the request's). Absent: meter photographic shots only. `false`: all off. `true`: every component. An object names them: `camera`
    /// bool (true), `stage` "studio" | "exterior" | bool (true = "studio"), `exposure` bool |
    /// {"band", "meter_frame"} (true), or "temporal" for adaptive gain over a GPU shot. A component applies only where the job leaves it open:
    /// - camera: none of `camera_keys`, `follow_actor`, `follow_bone`, `coverage`, `camera_mode: "first_person"`,
    ///   and `camera` holds no key but `move` and `handheld_drift`;
    /// - stage: none of `STAGE_FIELDS` written and no `alpha` pass;
    /// - exposure: neither the job nor a `light_keys` entry writes `exposure`.
    ///
    /// A component the object names (not false) that is not open is listed as `adjusted("auto.<component>", given,
    /// false, "<component>_not_open")`. Job thread.
    pub(crate) fn parse(j: &J) -> R<Self> {
        Self::resolve(j, true)
    }

    pub(crate) fn estimate_stage(j: &J) -> R<Option<StageKind>> {
        Ok(Self::resolve(j, false)?.stage)
    }

    fn resolve(j: &J, report: bool) -> R<Self> {
        let auto = &j["auto"];
        let (camera, stage, exposure) = match auto {
            J::Null if photographic(j) => (&J::Bool(false), &J::Bool(false), &J::Null),
            J::Null | J::Bool(false) => return Ok(Self::default()),
            J::Bool(true) => (&J::Null, &J::Null, &J::Null),
            J::Obj(_) => (&auto["camera"], &auto["stage"], &auto["exposure"]),
            other => {
                return fail(&format!(
                    "auto: got {}, accepted true, false or an object {{camera, stage, exposure}}",
                    other.got()
                ));
            }
        };
        let want_camera = *camera == J::Null || camera.flag()?;
        let want_stage = match stage {
            J::Null | J::Bool(true) => Some(StageKind::Studio),
            J::Bool(false) => None,
            name => match name.s() {
                Ok("studio") => Some(StageKind::Studio),
                Ok("exterior") => Some(StageKind::Exterior),
                _ => {
                    return fail(&format!(
                        "auto.stage: got {}, accepted \"studio\", \"exterior\" or a bool",
                        name.got()
                    ));
                }
            },
        };
        let temporal = exposure.s().ok() == Some("temporal");
        let want_exposure = match exposure {
            _ if temporal => None,
            J::Null => Some(ExposureCfg::DEFAULT),
            J::Obj(_) => {
                let band = if exposure["band"] == J::Null {
                    ExposureCfg::DEFAULT.band
                } else {
                    exposure["band"].numbers::<2>()?
                };
                if band[0] > band[1] {
                    return fail(&format!(
                        "auto.exposure.band: got [{}, {}], accepted [lo, hi] with lo <= hi",
                        band[0], band[1]
                    ));
                }
                let meter_frame = (exposure["meter_frame"] != J::Null)
                    .then(|| exposure["meter_frame"].u())
                    .transpose()?;
                Some(ExposureCfg { band, meter_frame })
            }
            flag => flag.flag()?.then_some(ExposureCfg::DEFAULT),
        };

        let written = |k: &&str| j[*k] != J::Null;
        let camera_open = !CAMERA_FIELDS.iter().any(written)
            && j["camera_mode"].s().ok() != Some("first_person")
            && match &j["camera"] {
                J::Null => true,
                J::Obj(c) => c.keys().all(|k| CAMERA_MODIFIERS.contains(&k.as_str())),
                _ => false,
            };
        let stage_open = !STAGE_FIELDS.iter().any(written)
            && !j["passes"].list()?.iter().any(|p| *p == st("alpha"));
        let exposure_open = j["exposure"] == J::Null
            && !j["light_keys"]
                .list()?
                .iter()
                .any(|k| k["exposure"] != J::Null);
        let open = |name: &str, given: &J, is_open: bool| {
            if report && !is_open && *given != J::Null {
                crate::system::adjusted(
                    &format!("auto.{name}"),
                    given.clone(),
                    J::Bool(false),
                    &format!("{name}_not_open"),
                );
            }
            is_open
        };
        Ok(Self {
            camera: want_camera && open("camera", camera, camera_open),
            stage: want_stage.filter(|_| open("stage", stage, stage_open)),
            temporal,
            exposure: want_exposure.filter(|_| open("exposure", exposure, exposure_open)),
        })
    }
}

/// Exterior stage: sun elevation (deg) and key intensity.
const SUN_ELEVATION_DEG: f64 = 35.0;
const SUN_INTENSITY: f64 = 1.8;

impl StageKind {
    /// The job fields this stage fills where the job left them absent (merge with `crate::film::fill`, the job
    /// wins). Both: `quality` balanced, `contact_shadows`, `floor`. Studio: light grey gradient backdrop (sRGB) and a
    /// floor (linear) at the backdrop-bottom luma, so the floor's fade edge does not show. Exterior: `atmosphere` (sun
    /// key at 35 deg elevation, intensity 1.8) and a warm floor.
    pub(crate) fn fields(self) -> J {
        let mut f = obj([
            ("quality", st("balanced")),
            ("contact_shadows", J::Bool(true)),
            ("floor", J::Bool(true)),
        ]);
        match self {
            Self::Studio => {
                f["background"] = obj([
                    ("top", nums([96., 104., 118.])),
                    ("bottom", nums([52., 54., 60.])),
                ]);
                f["floor_color"] = nums([0.05, 0.05, 0.055]);
            }
            Self::Exterior => {
                f["atmosphere"] = obj([
                    ("sun_elevation_deg", J::Num(SUN_ELEVATION_DEG)),
                    ("sun_intensity", J::Num(SUN_INTENSITY)),
                ]);
                f["floor_color"] = nums([0.09, 0.08, 0.065]);
            }
        }
        f
    }

    /// `result.auto.stage`: `{"kind": "studio" | "exterior"}`, the stage whose fields filled.
    pub(crate) fn entry(self) -> J {
        let kind = match self {
            Self::Studio => "studio",
            Self::Exterior => "exterior",
        };
        obj([("kind", st(kind))])
    }
}

/// `result.look_preset.filled`: the top-level fields the job's `look_preset` filled (absent in the job, or an object
/// the preset extended), in preset order. `j` is the job as the request wrote it; empty without a look_preset.
pub(crate) fn preset_filled(j: &J) -> R<Vec<&'static str>> {
    let Ok(name) = j["look_preset"].s() else {
        return Ok(Vec::new());
    };
    let merged = apply_look_preset(j)?;
    let preset = &look_presets()[name];
    let mut filled = Vec::new();
    for group in ["defaults", "shot_defaults"] {
        if let J::Obj(fields) = &preset[group] {
            for k in fields.keys().map(String::as_str) {
                if merged[k] != j[k] && !filled.contains(&k) {
                    filled.push(k);
                }
            }
        }
    }
    Ok(filled)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(s: &str) -> J {
        parse(s.as_bytes()).unwrap()
    }

    #[test]
    fn photo_defaults_respect_authored_exposure() -> R<()> {
        let mut j = job(r#"{"render_profile":"cinematic"}"#);
        let a = AutoSwitch::parse(&j)?;
        assert!(a.exposure.is_some() && !a.camera && a.stage.is_none());
        j["light_keys"] = job(r#"[{"exposure":0.5}]"#);
        assert!(AutoSwitch::parse(&j)?.exposure.is_none());
        j["light_keys"] = J::Null;
        j["auto"] = J::Bool(false);
        assert!(!photographic(&j));
        assert!(AutoSwitch::parse(&j)?.exposure.is_none());
        Ok(())
    }

    #[test]
    fn auto_is_off_for_plain_jobs_unless_requested() -> R<()> {
        assert_eq!(
            AutoSwitch::parse(&job(r#"{"op":"shot"}"#))?,
            AutoSwitch::default()
        );
        assert_eq!(
            AutoSwitch::parse(&job(r#"{"op":"shot","auto":false}"#))?,
            AutoSwitch::default()
        );
        let on = AutoSwitch::parse(&job(r#"{"op":"shot","auto":true}"#))?;
        assert!(on.camera);
        assert_eq!(on.stage, Some(StageKind::Studio));
        assert_eq!(on.exposure, Some(ExposureCfg::DEFAULT));
        Ok(())
    }

    #[test]
    fn each_component_applies_only_where_the_job_left_it_open() -> R<()> {
        let a = AutoSwitch::parse(&job(
            r#"{"op":"shot","auto":true,"camera":{"move":{"kind":"orbit"}},"look_preset":"cine_golden_hour"}"#,
        ))?;
        assert!(a.camera, "a camera holding only `move` stays open");
        assert_eq!(a.stage, None, "a look_preset brings its own rig");
        assert!(
            a.exposure.is_some(),
            "the preset's exposure is not the request's"
        );
        let b = AutoSwitch::parse(&job(
            r#"{"op":"shot","auto":true,"camera":{"yaw_deg":10},"light_keys":[{"frame":0,"exposure":2}]}"#,
        ))?;
        assert!(!b.camera);
        assert_eq!(b.stage, None);
        assert_eq!(b.exposure, None);
        let c = AutoSwitch::parse(&job(
            r#"{"op":"shot","auto":true,"passes":["rgb","alpha"]}"#,
        ))?;
        assert_eq!(c.stage, None);
        let d = AutoSwitch::parse(&job(
            r#"{"op":"shot","auto":{"camera":false,"stage":"exterior","exposure":{"band":[0.4,0.5],"meter_frame":3}}}"#,
        ))?;
        let moving = AutoSwitch::parse(&job(
            r#"{"op":"shot","auto":{"exposure":"temporal"},"exposure":1.03}"#,
        ))?;
        assert!(moving.temporal && moving.exposure.is_none());
        assert!(!d.camera);
        assert_eq!(d.stage, Some(StageKind::Exterior));
        assert_eq!(
            d.exposure,
            Some(ExposureCfg {
                band: [0.4, 0.5],
                meter_frame: Some(3)
            })
        );
        Ok(())
    }

    #[test]
    fn malformed_auto_is_rejected_with_the_field() {
        for (s, field) in [
            (
                r#"{"auto":{"exposure":{"band":[0.7,0.3]}}}"#,
                "auto.exposure.band",
            ),
            (r#"{"auto":{"stage":"night"}}"#, "auto.stage"),
            (r#"{"auto":3}"#, "auto:"),
        ] {
            let err = AutoSwitch::parse(&job(s)).unwrap_err().to_string();
            assert!(err.starts_with(field), "{s}: {err}");
        }
    }

    #[test]
    fn preset_filled_lists_what_the_job_left_to_the_preset() -> R<()> {
        let plain = preset_filled(&job(r#"{"op":"shot","look_preset":"cine_golden_hour"}"#))?;
        assert!(
            plain.contains(&"lens") && plain.contains(&"exposure"),
            "{plain:?}"
        );
        let own = preset_filled(&job(
            r#"{"op":"shot","look_preset":"cine_golden_hour","exposure":1.4,"lens":{"edge_blur":0}}"#,
        ))?;
        assert!(!own.contains(&"exposure"), "{own:?}");
        assert!(own.contains(&"lens"), "a merged object counts: {own:?}");
        assert!(preset_filled(&job(r#"{"op":"shot"}"#))?.is_empty());
        Ok(())
    }
}
