//! `shot.auto` (opt-in; w3l 2.0-2.4): which look choices the engine fills where the job left them open (camera,
//! stage, exposure), the auto stage rigs and the job fields they fill, the exterior sun and fog sized from the camera,
//! and the fields a look_preset filled.
use super::{apply_look_preset, look_presets};
use crate::{
    R, fail,
    json::*,
    math::*,
    render_types::{LIGHT_FIELDS, Lights},
};

/// The auto stage: the measured studio target, or the exterior set (sun as the key, depth haze `haze` > 0, 1 = the
/// measured default; larger = less haze).
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum StageKind {
    Studio,
    Exterior { haze: f64 },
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
}

/// `camera` keys that modify whatever framing applies and so leave the framing to `auto`.
const CAMERA_MODIFIERS: [&str; 2] = ["move", "handheld_drift"];
/// Job fields that place the camera themselves.
const CAMERA_FIELDS: [&str; 4] = ["camera_keys", "follow_actor", "follow_bone", "coverage"];
/// Job fields that choose the stage themselves (a look_preset brings its own rig).
const STAGE_FIELDS: [&str; 12] = [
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

impl AutoSwitch {
    /// `j["auto"]` of `j`, the shot job as the request wrote it (before its look_preset is merged: a preset's values
    /// are not the request's). Absent or `false`: all off. `true`: every component. An object names them: `camera`
    /// bool (true), `stage` "studio" | "exterior" | bool | {"kind", "haze"} (true = "studio"), `exposure` bool |
    /// {"band", "meter_frame"} (true). A component applies only where the job leaves it open:
    /// - camera: none of `camera_keys`, `follow_actor`, `follow_bone`, `coverage`, `camera_mode: "first_person"`,
    ///   and `camera` holds no key but `move` and `handheld_drift`;
    /// - stage: none of `STAGE_FIELDS` written and no `alpha` pass;
    /// - exposure: neither the job nor a `light_keys` entry writes `exposure`.
    ///
    /// A component the object names (not false) that is not open is listed as `adjusted("auto.<component>", given,
    /// false, "<component>_not_open")`. An open stage is listed as `adjusted("auto.stage", kind, "stage_fields_only",
    /// "not_wired")`: its fields fill, its rig and exterior sun and haze do not apply yet. Job thread.
    pub(crate) fn parse(j: &J) -> R<Self> {
        let auto = &j["auto"];
        let (camera, stage, exposure) = match auto {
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
        let kind = |name: &J, haze: Option<f64>| -> R<StageKind> {
            match (name.s(), haze) {
                (Ok("studio"), None) => Ok(StageKind::Studio),
                (Ok("exterior"), haze) => Ok(StageKind::Exterior {
                    haze: haze.unwrap_or(1.),
                }),
                (Ok("studio"), Some(_)) => {
                    fail("auto.stage.haze: applies to kind \"exterior\" only")
                }
                _ => fail(&format!(
                    "auto.stage: got {}, accepted \"studio\", \"exterior\", false or {{kind, haze}}",
                    name.got()
                )),
            }
        };
        let want_stage = match stage {
            J::Null | J::Bool(true) => Some(StageKind::Studio),
            J::Bool(false) => None,
            J::Obj(_) => {
                let haze = (stage["haze"] != J::Null)
                    .then(|| stage["haze"].f())
                    .transpose()?;
                Some(kind(&stage["kind"], haze)?)
            }
            name => Some(kind(name, None)?),
        };
        let want_exposure = match exposure {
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
            if !is_open && *given != J::Null {
                crate::system::adjusted(
                    &format!("auto.{name}"),
                    given.clone(),
                    J::Bool(false),
                    &format!("{name}_not_open"),
                );
            }
            is_open
        };
        let applied = want_stage.filter(|_| open("stage", stage, stage_open));
        if let Some(kind) = applied {
            // shortcut: only `StageKind::fields` fill; the rig (`Lights::auto`) and the exterior's camera-sized sun and
            // haze (`Film::set_exterior`) have no caller yet. Drop this row once `Views::shoot` and `shot::execute` wire them.
            let name = match kind {
                StageKind::Studio => "studio",
                StageKind::Exterior { .. } => "exterior",
            };
            crate::system::adjusted("auto.stage", st(name), st("stage_fields_only"), "not_wired");
        }
        Ok(Self {
            camera: want_camera && open("camera", camera, camera_open),
            stage: applied,
            exposure: want_exposure.filter(|_| open("exposure", exposure, exposure_open)),
        })
    }
}

/// Exterior stage: sun elevation (deg), key intensity, and the sun's azimuth offset from the camera yaw (deg; minus =
/// toward the camera's left, so the sun keys the subject from the front-left).
const SUN_ELEVATION_DEG: f64 = 35.0;
const SUN_INTENSITY: f64 = 1.8;
const SUN_FROM_CAMERA_DEG: f64 = -35.0;

impl StageKind {
    /// The job fields this stage fills where the job left them absent (merge with `crate::film::fill`, the job
    /// wins). Both: `quality` balanced, `contact_shadows`, `floor`. Studio: light grey gradient backdrop (sRGB) and a
    /// floor (linear) at the backdrop-bottom luma, so the floor's fade edge does not show. Exterior: `atmosphere` (sun
    /// key at 35 deg elevation, intensity 1.8) and a warm floor; its sun azimuth and `aerial_fog` come from the
    /// camera (`exterior`).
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
            Self::Exterior { .. } => {
                f["atmosphere"] = obj([
                    ("sun_elevation_deg", J::Num(SUN_ELEVATION_DEG)),
                    ("sun_intensity", J::Num(SUN_INTENSITY)),
                ]);
                f["floor_color"] = nums([0.09, 0.08, 0.065]);
            }
        }
        f
    }

    /// `result.auto.stage` (<= 60 B): `{"kind":"studio"}`, or `{"kind":"exterior","sun_az":deg,"fog":[m, m, m]}` for
    /// the camera `cam_dist` m from its target at yaw `cam_yaw_deg` at the shot's start.
    pub(crate) fn entry(self, cam_dist: f64, cam_yaw_deg: f64) -> J {
        match self {
            Self::Studio => obj([("kind", st("studio"))]),
            Self::Exterior { haze } => {
                let (az, fog) = exterior(haze, cam_dist, cam_yaw_deg);
                obj([
                    ("kind", st("exterior")),
                    ("sun_az", J::Num((az * 10.).round() / 10.)),
                    ("fog", nums(fog.map(|x| (x * 100.).round() / 100.))),
                ])
            }
        }
    }
}

/// The exterior sun azimuth (`atmosphere.sun_azimuth_deg`: camera yaw - 35) and `aerial_fog` [near_start, mid_dist,
/// far_end] = D x [1, 1 + 1.5 / haze, 1 + 7 / haze] for the camera D = `cam_dist` m from its target at yaw
/// `cam_yaw_deg` at the shot's start: haze relative to the framing at any scene scale.
pub(crate) fn exterior(haze: f64, cam_dist: f64, cam_yaw_deg: f64) -> (f64, [f64; 3]) {
    (
        cam_yaw_deg + SUN_FROM_CAMERA_DEG,
        [
            cam_dist,
            cam_dist * (1. + 1.5 / haze),
            cam_dist * (1. + 7. / haze),
        ],
    )
}

impl Lights {
    /// The auto stage rig. Directions are view axes (x right, y up, z toward the camera) like `Lights::preset`, so
    /// the rig turns with the camera: the measured target's world-space keys seen from its camera (yaw 25, pitch 10).
    /// Studio: key 2.2 front-left-high, fill 0.45 front-right, cool rim 1.1 behind, ambient [0.16, 0.17, 0.19].
    /// Exterior: the atmosphere sun replaces the key (as for every shot with `atmosphere`), no fill, rim 0.6, the PBR
    /// default ambient 0.33.
    pub(crate) fn auto(stage: StageKind, basis: M, exposure: f64) -> Self {
        let (fill, rim, ambient) = match stage {
            StageKind::Studio => (0.45, 1.1, V(0.16, 0.17, 0.19)),
            StageKind::Exterior { .. } => (0., 0.6, V(0.33, 0.33, 0.33)),
        };
        Self {
            dir: [
                V(-0.744, 0.54, 0.393),
                V(0.497, 0.052, 0.866),
                V(0.601, 0.642, -0.476),
            ]
            .map(|d| basis.dir(d).unit()),
            color: [V(1., 1., 1.), V(1., 1., 1.), V(0.9, 0.95, 1.05)],
            intensity: [2.2, fill, rim],
            ambient,
            exposure,
            fog: None,
            bloom: None,
        }
    }
}

/// What `auto.stage` `name` fills (`tool preset auto_stage <name>`): the job `fields`, the light `rig` (view axes),
/// and for the exterior the camera-derived sun azimuth and fog.
pub(crate) fn auto_stage_fields(name: &str) -> R<J> {
    let stage = match name {
        "studio" => StageKind::Studio,
        "exterior" => StageKind::Exterior { haze: 1. },
        _ => {
            return fail(&format!(
                "auto_stage: got {name:?}, expected studio or exterior"
            ));
        }
    };
    let l = Lights::auto(stage, Tr::default().mat(), 1.);
    let mut rig = obj([("ambient", nums(l.ambient.a()))]);
    for (i, [dir, color, intensity]) in LIGHT_FIELDS.iter().copied().enumerate() {
        rig[dir] = nums(l.dir[i].a());
        rig[color] = nums(l.color[i].a());
        rig[intensity] = J::Num(l.intensity[i]);
    }
    let mut out = obj([("fields", stage.fields()), ("rig", rig)]);
    if let StageKind::Exterior { .. } = stage {
        out["from_camera"] = obj([
            ("sun_azimuth_deg", st("camera yaw at start - 35")),
            (
                "aerial_fog",
                st("D x [1, 1 + 1.5/haze, 1 + 7/haze], D = camera distance at start"),
            ),
        ]);
    }
    Ok(out)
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
    fn auto_is_off_unless_the_request_writes_it() -> R<()> {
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
            r#"{"op":"shot","auto":{"camera":false,"stage":{"kind":"exterior","haze":2},"exposure":{"band":[0.4,0.5],"meter_frame":3}}}"#,
        ))?;
        assert!(!d.camera);
        assert_eq!(d.stage, Some(StageKind::Exterior { haze: 2. }));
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
            (
                r#"{"auto":{"stage":{"kind":"studio","haze":2}}}"#,
                "auto.stage.haze",
            ),
            (r#"{"auto":3}"#, "auto:"),
        ] {
            let err = AutoSwitch::parse(&job(s)).unwrap_err().to_string();
            assert!(err.starts_with(field), "{s}: {err}");
        }
    }

    #[test]
    fn exterior_fog_scales_with_the_camera_distance() {
        let (az, fog) = exterior(1., 4.6, 15.);
        assert_eq!(az, -20.);
        assert_eq!(fog, [4.6, 4.6 * 2.5, 4.6 * 8.]);
        let e = StageKind::Exterior { haze: 1. }.entry(4.6, 15.);
        assert_eq!(e["fog"], nums([4.6, 11.5, 36.8]));
        assert_eq!(
            StageKind::Studio.entry(1., 2.).dump(),
            r#"{"kind":"studio"}"#
        );
    }

    #[test]
    fn studio_rig_turns_with_the_camera() {
        let basis = Tr::default().mat();
        let l = Lights::auto(StageKind::Studio, basis, 1.3);
        assert_eq!(l.exposure, 1.3);
        assert_eq!(l.intensity, [2.2, 0.45, 1.1]);
        assert!(
            l.dir[0].0 < 0. && l.dir[0].1 > 0. && l.dir[0].2 > 0.,
            "key front-left-high"
        );
        assert!(l.dir[2].2 < 0., "rim behind");
        assert!(l.dir.iter().all(|d| (d.len() - 1.).abs() < 1e-12));
        assert!(auto_stage_fields("exterior").is_ok() && auto_stage_fields("night").is_err());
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
