use crate::{R, color::Space, fail, image::Image, json::*, math::V, render_types::EnvSource};
use std::process::{Command, Stdio};

pub mod atmosphere;
pub(crate) mod auto;
pub(crate) mod combustion;
pub mod hdri;
mod presets;
mod sky;
pub use atmosphere::AtmosphereConfig;
pub use presets::apply_look_preset;
pub(crate) use presets::{fill, fill_look_preset, look_presets};
use sky::Sky;
#[derive(Clone, Copy)]
pub enum OutlineColor {
    Fixed([f32; 3]),
    Auto,
}
pub(crate) const AUTO_OUTLINE_SHADE: f32 = 0.12;

pub struct OutlineConfig {
    pub ink: bool,
    pub color: OutlineColor,
    pub width_px: f64,
    pub depth_threshold: f64,
    pub normal_threshold: f64,
    pub curvature_strength: f64,
    pub distance_falloff: f64,
    pub light_taper: f64,
    pub dry_brush: f64,
    pub ink_noise: f64,
    pub opacity: f64,
}

#[derive(Clone, Copy)]
pub struct AerialFogConfig {
    pub(crate) relative: bool,
    pub near_start: f64,
    pub mid_dist: f64,
    pub far_end: f64,
    pub near_color: [f32; 3],
    pub mid_color: [f32; 3],
    pub far_color: [f32; 3],
    pub density: f64,
    pub desaturate_mid: f64,
    pub desaturate_far: f64,
    pub height_falloff: f64,
}

impl Default for AerialFogConfig {
    /// `aerial_fog: true`: warm near, cool far.
    fn default() -> Self {
        let linear = srgb_table();
        Self {
            relative: true,
            near_start: 0.,
            mid_dist: 0.,
            far_end: 0.,
            near_color: [245, 226, 200].map(|v| linear[v as usize]),
            mid_color: [165, 185, 210].map(|v| linear[v as usize]),
            far_color: [120, 148, 195].map(|v| linear[v as usize]),
            density: 1.4,
            desaturate_mid: 0.25,
            desaturate_far: 0.65,
            height_falloff: 0.0,
        }
    }
}

impl AerialFogConfig {
    pub(crate) fn has_distances(a: &J) -> bool {
        ["near_start", "mid_dist", "far_end"]
            .iter()
            .any(|k| a[*k] != J::Null)
    }

    pub(crate) fn fit(&mut self, focus: f64, scene_far: f64) {
        // A shallow scene must not turn opaque immediately behind the subject.
        self.near_start = focus;
        self.far_end = scene_far.max(focus + focus);
        self.mid_dist = focus.sqrt() * self.far_end.sqrt();
        self.relative = false;
    }
}

pub struct GodRaysConfig {
    pub intensity: f64,
    pub decay: f64,
    pub density: f64,
    pub samples: usize,
    pub threshold: f64,
    pub color: [f32; 3],
    pub light_pos: Option<[f64; 2]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToneMode {
    Aces = 0,
    Agx = 1,
    Hable = 2,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MotionBlurConfig {
    pub shutter: f32,
    pub samples: usize,
    pub max_px: f32,
    pub actor_scale: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ActorMotionSpan {
    pub id_lo: u16,
    pub id_hi: u16,
    pub world_delta: [f32; 3],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RadialBlurConfig {
    pub strength: f32,
    pub center: [f32; 2],
    pub inner_radius: f32,
    pub samples: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CineGradeConfig {
    pub split_tone: bool,
    pub warm_highlights: [f32; 3],
    pub cool_shadows: [f32; 3],
    pub shadow_strength: f32,
    pub black_lift: f32,
    pub contrast: f32,
    pub saturation: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LensConfig {
    pub motion_blur: Option<MotionBlurConfig>,
    pub radial_blur: Option<RadialBlurConfig>,
    pub halation: f32,
    pub distortion: f32,
    pub anamorphic_streaks: f32,
    pub anamorphic_ghosts: f32,
    pub dof_anamorphic: f32,
    pub edge_blur: f32,
    pub grade: Option<CineGradeConfig>,
}

#[derive(Clone, Copy, Debug)]
pub struct CameraBasis {
    pub eye: V,
    pub right: V,
    pub up: V,
    pub back: V,
    pub focal: f64,
    pub ortho: bool,
}

type SkyHdrCache = std::sync::Mutex<Option<(usize, usize, Vec<[f32; 3]>)>>;

#[derive(Clone, Copy, Debug)]
pub struct PlanarReflection {
    pub y: f64,
    pub strength: f64,
    pub scale: f64,
    pub roughness_cutoff: f64,
    pub stretch: f64,
    pub wet_film: bool,
    pub antialias: bool,
    pub tolerance: f64,
}

impl PlanarReflection {
    pub(crate) fn parse(j: &J) -> R<Option<Self>> {
        if configured(j).is_none() {
            return Ok(None);
        }
        if !matches!(j, J::Obj(_) | J::Bool(true)) {
            return fail("planar_reflection must be a boolean or object");
        }
        let p = Self {
            y: j["y"].opt_f(0.)?,
            strength: j["strength"].opt_f(1.)?,
            scale: j["scale"].opt_f(0.5)?,
            stretch: j["stretch"].opt_f(0.)?,
            wet_film: flag(&j["wet_film"], false)?,
            antialias: flag(&j["antialias"], false)?,
            roughness_cutoff: j["roughness_cutoff"].opt_f(0.65)?,
            tolerance: j["tolerance"].opt_f(0.01)?,
        };
        if !(p.y as f32).is_finite()
            || !(0.0..=4.0).contains(&p.strength)
            || !(0.125..=1.0).contains(&p.scale)
            || !(0.0..=4.0).contains(&p.stretch)
            || !(0.01..=1.0).contains(&p.roughness_cutoff)
            || !(0.00001..=1.0).contains(&p.tolerance)
        {
            return fail(
                "planar_reflection requires finite y, strength 0..4, scale 0.125..1, roughness_cutoff 0.01..1, stretch 0..4, tolerance 0.00001..1",
            );
        }
        Ok((p.strength > 0.).then_some(p))
    }
}

#[derive(Clone)]
pub struct Hdri {
    pub image: std::sync::Arc<hdri::Image>,
    pub rotation_deg: f64,
    pub intensity: f64,
    pub background: bool,
    pub background_intensity: f64,
}

impl Hdri {
    fn parse(j: &J) -> R<Self> {
        let path = j["path"]
            .s()
            .map_err(|_| "hdri.path must name a Radiance HDR file")?;
        let rotation_deg = j["rotation_deg"].opt_f(0.)?.rem_euclid(360.);
        let intensity = j["intensity"].opt_f(1.)?;
        let background_intensity = j["background_intensity"].opt_f(1.)?;
        let background = flag(&j["background"], true)?;
        if !(0.0..=1000.0).contains(&intensity) || !(0.0..=1000.0).contains(&background_intensity) {
            return fail("hdri.intensity and hdri.background_intensity must be in 0..1000");
        }
        let image = hdri::Image::load(std::path::Path::new(path), rotation_deg)
            .map_err(|e| format!("hdri.path {path}: {e}"))?;
        Ok(Self {
            image: std::sync::Arc::new(image),
            rotation_deg,
            intensity,
            background,
            background_intensity,
        })
    }
}

pub struct Film {
    pub cinematic: bool,
    pub ss: usize,
    pub shadow: usize,
    pub ao: bool,
    ao_strength: f64,
    contact: bool,
    pub floor: bool,
    pub floor_y: Option<f64>,
    pub floor_color: Option<[f64; 3]>,
    pub pbr: bool,
    pub(crate) combustion: Option<combustion::Combustion>,
    pub tone: bool,
    tone_without_atmosphere: bool,
    tone_mode: ToneMode,
    pub exposure: f64,
    pub transparent: bool,
    /// `background: "vacuum"`: black backdrop and a vacuum/planetshine reflection environment
    vacuum: bool,
    pub planar_reflection: Option<PlanarReflection>,
    pub hdri: Option<Hdri>,
    pub ssr: Option<f64>,
    pub ssgi: Option<f64>,
    pub npr: crate::material::NprStyle,
    pub outline: Option<OutlineConfig>,
    pub aerial_fog: Option<AerialFogConfig>,
    pub god_rays: Option<GodRaysConfig>,
    ca: Option<f64>,
    sharpen: Option<f64>,
    gradient: Option<[[u8; 3]; 2]>,
    sky: Option<Sky>,
    sky_probes: std::sync::Mutex<
        std::collections::VecDeque<(AtmosphereConfig, i64, crate::render_types::Environment)>,
    >,
    sky_rgb_cache: std::sync::Mutex<Option<(usize, usize, Vec<u8>)>>,
    sky_hdr_cache: SkyHdrCache,
    background: Option<Image>,
    fog: Option<([u8; 3], f64, f64, f64)>,
    pub(crate) fog_exp2: bool,
    /// `fog.height`: `(base_y, falloff_m)`.
    fog_height: Option<(f64, f64)>,
    /// `fog.noise`: `(scale_m, amount, wind [x, z] m/s)`.
    fog_noise: Option<(f64, f64, [f64; 2])>,
    bloom: Option<(f64, f64, usize)>,
    dof: Option<(Option<f64>, f64)>,
    balance: Option<[[f32; 3]; 3]>,
    vignette: Option<[f32; 3]>,
    grain: Option<[f32; 2]>,
    pub lens: Option<LensConfig>,
    pub atmosphere: Option<AtmosphereConfig>,
    /// Who paints the pixels no mesh covers; a shot settles it once its extension passes exist.
    pub background_source: BackgroundSource,
    /// Microseconds the CPU atmosphere pass took, summed over frames, for the shot cost report.
    pub(crate) atmosphere_us: std::sync::atomic::AtomicU64,
}

/// Who paints the pixels no mesh covers (`result.background_source`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BackgroundSource {
    /// A render extension pass that draws the background, by its shot field (e.g. `cosmos`).
    Extension(String),
    Hdri,
    /// The `atmosphere` physical sky.
    Atmosphere,
    /// The `background` field: `transparent`, `vacuum`, `color`, `gradient`, `sky` or `image`.
    Backdrop(&'static str),
    /// Nothing configured: the core grey gradient.
    Default,
}
impl BackgroundSource {
    /// The pixels it leaves without depth hold scene-referred radiance, tonemapped like meshes;
    /// a backdrop is display-referred and keeps its RGB.
    pub fn scene_referred(&self) -> bool {
        matches!(self, Self::Extension(_) | Self::Atmosphere | Self::Hdri)
    }
    /// The film applies exposure to this sky; an extension's radiance already carries it.
    pub fn takes_exposure(&self) -> bool {
        matches!(self, Self::Atmosphere | Self::Hdri)
    }
    pub fn label(&self) -> String {
        match self {
            Self::Extension(field) => format!("extension:{field}"),
            Self::Atmosphere => "atmosphere".into(),
            Self::Hdri => "hdri".into(),
            Self::Backdrop(kind) => format!("background:{kind}"),
            Self::Default => "default".into(),
        }
    }
}

/// The background fields the job wrote itself, before a look_preset filled in the rest.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Declared {
    background: bool,
    atmosphere: bool,
    floor: bool,
}
impl Declared {
    pub(crate) fn of(j: &J) -> Self {
        Self {
            background: j["background"] != J::Null,
            atmosphere: configured(&j["atmosphere"]).is_some(),
            floor: j["floor"] == J::Bool(true),
        }
    }
}

/// The one background rule: an extension pass that draws the background owns it; otherwise what the
/// job wrote beats what a look_preset filled in, `background` before `atmosphere` when both are
/// written (or both filled), else the core gradient. Also returns why each field the job wrote is not
/// drawn. `backdrop` is the configured `background` kind.
fn background_owner(
    backdrop: Option<&'static str>,
    atmosphere: bool,
    declared: Declared,
    ext: Option<&str>,
) -> R<(BackgroundSource, Vec<String>)> {
    let mut hidden = Vec::new();
    let source = if let Some(field) = ext {
        if backdrop == Some("transparent") {
            // the alpha output would still cut away what the extension paints
            return fail(&format!(
                "background \"transparent\" and {field} both decide the background; remove one"
            ));
        }
        // vacuum is the documented space setup: it only sets the reflection environment
        if let Some(kind) = backdrop.filter(|&k| declared.background && k != "vacuum") {
            hidden.push(format!(
                "background ({kind}) is not drawn: {field} draws the background; remove one"
            ));
        }
        if atmosphere && declared.atmosphere {
            hidden.push(format!(
                "atmosphere sky is not drawn: {field} draws the background (the atmosphere still lights and hazes meshes; extensions may use the same sun direction)"
            ));
        }
        if declared.floor {
            hidden.push(format!(
                "floor is not drawn: {field} draws the background; use terrain or a ground actor"
            ));
        }
        BackgroundSource::Extension(field.into())
    } else {
        match (backdrop, atmosphere) {
            (Some(_), true) if declared.atmosphere && !declared.background => {
                BackgroundSource::Atmosphere
            }
            (Some(kind), true) => {
                if declared.background && declared.atmosphere {
                    hidden.push(format!(
                        "atmosphere sky is not drawn: background ({kind}) is the background; remove one"
                    ));
                }
                BackgroundSource::Backdrop(kind)
            }
            (Some(kind), false) => BackgroundSource::Backdrop(kind),
            (None, true) => BackgroundSource::Atmosphere,
            (None, false) => BackgroundSource::Default,
        }
    };
    Ok((source, hidden))
}
/// An optional effect block that is absent or `false` is not configured; `false` also beats a look_preset's
/// block, since the merge keeps the job's value (`presets::fill`). Blocks whose absence means an engine
/// default (bloom under quality high) or whose `true` means defaults match `J::Null | J::Bool(false)` themselves.
pub(crate) fn configured(j: &J) -> Option<&J> {
    (!matches!(j, J::Null | J::Bool(false))).then_some(j)
}
fn flag(j: &J, default: bool) -> R<bool> {
    if *j == J::Null { Ok(default) } else { j.flag() }
}
fn color(j: &J, field: &str) -> R<[u8; 3]> {
    Ok(crate::color::parse(j, Space::Srgb8, field)?.map(|x| x.round() as u8))
}
pub fn hdr_options(j: &J) -> bool {
    hdr_trigger(j, None).is_some()
}
/// The first field that runs only on the PBR path, or None; `skip` is left out of the search.
fn hdr_trigger(j: &J, skip: Option<&str>) -> Option<&'static str> {
    const SET: [&str; 7] = [
        "vfx_combustion",
        "look_preset",
        "tonemap_mode",
        "color_balance",
        "material_overrides",
        "point_lights",
        "spot_lights",
    ];
    const ON: [&str; 17] = [
        "hdri",
        "planar_reflection",
        "ssr",
        "ssgi",
        "bloom",
        "outline",
        "atmosphere",
        "lens",
        "grain",
        "vignette",
        "aerial_fog",
        "god_rays",
        "terrain",
        "cel_ramp",
        "ink_wash",
        "rim_light",
        "sss_wrap",
    ];
    let local_keys = j["light_keys"].list().is_ok_and(|keys| {
        keys.iter()
            .any(|k| k["point_lights"] != J::Null || k["spot_lights"] != J::Null)
    });
    // Keep legacy sprite jobs on their chosen path unless they request calibrated light or haze.
    let emitter_light = |e: &J| {
        let l = &e["light"];
        l["reference_energy"] != J::Null || matches!(l["scatter"], J::Num(v) if v > 0.)
    };
    SET.into_iter()
        .find(|&k| j[k] != J::Null)
        .or_else(|| {
            ON.into_iter()
                .find(|&k| Some(k) != skip && configured(&j[k]).is_some())
        })
        .or((j["contact_shadows"] == J::Bool(true)).then_some("contact_shadows"))
        .or((!j["instances"].list().unwrap_or(&[]).is_empty()).then_some("instances"))
        .or((j["default_lights"] == J::Bool(false)).then_some("default_lights"))
        .or(local_keys.then_some("light_keys"))
        .or_else(|| {
            j["vfx_particles"]
                .list()
                .ok()?
                .iter()
                .any(|e| {
                    emitter_light(e)
                        || e["sub_emitters"]
                            .list()
                            .is_ok_and(|subs| subs.iter().any(|s| emitter_light(&s["emitter"])))
                })
                .then_some("vfx_particles")
        })
}
/// What `quality` stands for when no other field is set (`tool preset`): film defaults the other fields
/// override. `conditional` lists defaults that also depend on other fields.
pub(crate) fn quality_fields(name: &str) -> R<J> {
    let (enhanced, high) = quality_tier(name)?;
    let bloom = if high {
        obj([
            ("radius", num(6)),
            ("threshold", J::Num(0.85)),
            ("intensity", J::Num(0.14)),
        ])
    } else {
        J::Bool(false)
    };
    Ok(obj([
        (
            "fields",
            obj([
                ("lighting", st(if enhanced { "studio" } else { "legacy" })),
                ("pbr", J::Bool(enhanced)),
                ("tonemap", J::Bool(enhanced)),
                ("shadows", J::Bool(enhanced)),
                ("shadow_size", num(SHADOW_SIZE[usize::from(high)])),
                ("ssao", J::Bool(high)),
                ("contact_shadows", J::Bool(high)),
                ("bloom", bloom),
                ("floor", J::Bool(enhanced)),
            ]),
        ),
        (
            "conditional",
            obj([
                ("contact_shadows", st("only with shadows")),
                (
                    "floor",
                    st(
                        "shadows and lighting studio, dramatic or absent; at the scene's lowest point",
                    ),
                ),
                (
                    "shading",
                    st("smooth under balanced or high or in shot, else flat"),
                ),
            ]),
        ),
    ]))
}
/// Directional shadow map side in texels when `shadow_size` is absent: `[fast and balanced, high]`.
const SHADOW_SIZE: [usize; 2] = [512, 1024];
/// `(balanced or high, high)` for a `quality` name.
fn quality_tier(name: &str) -> R<(bool, bool)> {
    match name {
        "fast" => Ok((false, false)),
        "balanced" => Ok((true, false)),
        "high" => Ok((true, true)),
        _ => fail(&format!(
            "quality: got {name:?}, expected fast, balanced or high"
        )),
    }
}
/// Fog share 0..1 at a pixel `d` m deep on the view axis: the `start`..`end` ramp of `ramp`
/// `[start, end, density]`, shaped by `density` (flat fog) or, with `height` `(base_y, falloff_m)`, by
/// the layer's optical depth tau = density x d x (e^-h(o) - e^-h(p)) / (h(p) - h(o)) (e^-h at h(p) = h(o)),
/// h(y) = (y - base_y) / falloff_m floored at -40 (finite tau), along the ray `o` -> `p` (`ray`, world points);
/// `noise` `(scale_m, amount <= 1, wind)` scales the optical depth by 1 + amount (2 fbm(q) - 1),
/// q = ((p.x - wind.x t) / scale_m, 0, (p.z - wind.z t) / scale_m) with `fbm` = `material::fbm`
/// (GLSL `ff_fbm`), at time `t` s. Flat fog f becomes 1 - (1 - f)^n under noise n.
/// Exp2 mode uses squared optical depth over the clamped range instead of the normalized ramp.
fn fog_share(
    exp2: bool,
    ramp: [f64; 3],
    d: f64,
    height: Option<(f64, f64)>,
    noise: Option<(f64, f64, [f64; 2])>,
    ray: Option<(V, V)>,
    t: f64,
) -> f64 {
    let [a, b, density] = ramp;
    let u = ((d - a) / (b - a)).clamp(0., 1.);
    let n = match (noise, ray) {
        (Some((scale, amount, wind)), Some((_, p))) => {
            let q = V((p.0 - wind[0] * t) / scale, 0., (p.2 - wind[1] * t) / scale);
            1. + amount * (2. * crate::material::fbm(q) - 1.)
        }
        _ => 1.,
    };
    let mut layer = 1.;
    if let (Some((base, falloff)), Some((o, p))) = (height, ray) {
        let h = |y: f64| ((y - base) / falloff).max(-40.);
        let (ho, hp) = (h(o.1), h(p.1));
        let x = hp - ho;
        let shape = if x.abs() < 1e-4 {
            (-(ho + hp) * 0.5).exp()
        } else {
            ((-ho).exp() - (-hp).exp()) / x
        };
        if !exp2 {
            return u * -(-density * d * shape * n).exp_m1();
        }
        layer = shape;
    }
    if exp2 {
        let tau = density * (d - a).clamp(0., b - a) * layer * n;
        return -(-tau * tau).exp_m1();
    }
    let f = if density > 0. {
        (1. - (-u * density).exp()) / (1. - (-density).exp())
    } else {
        u
    };
    if n == 1. { f } else { 1. - (1. - f).powf(n) }
}
/// World ray origin and surface point of pixel (`x`, `y`) of a `w` x `h` frame `d` m deep on the view axis.
fn pixel_ray(cam: &CameraBasis, x: usize, y: usize, w: usize, h: usize, d: f64) -> (V, V) {
    let sx = (x as f64 + 0.5 - w as f64 * 0.5) / cam.focal;
    let sy = (h as f64 * 0.5 - (y as f64 + 0.5)) / cam.focal;
    let lateral = cam.right * sx + cam.up * sy;
    if cam.ortho {
        let o = cam.eye + lateral;
        (o, o - cam.back * d)
    } else {
        (cam.eye, cam.eye + (lateral - cam.back) * d)
    }
}
impl Film {
    pub fn new(j: &J, w: usize, h: usize) -> R<Self> {
        let own = j;
        let declared = Declared::of(j);
        let j = apply_look_preset(j)?;
        let j = j.as_ref();
        let _ = flag(&j["default_lights"], true)?;
        let (enhanced, high) = quality_tier(j["quality"].s().unwrap_or("fast"))?;
        let ss = j["ssaa"].opt_u(1)?;
        if !matches!(ss, 1 | 2) {
            return fail("ssaa must be 1 or 2");
        }
        crate::render_types::dimensions(w * ss, h * ss)?;
        let shadows = flag(&j["shadows"], enhanced)?;
        let lighting = j["lighting"]
            .s()
            .unwrap_or(if enhanced { "studio" } else { "legacy" });
        let tone_mode = match j["tonemap_mode"].s().unwrap_or("aces") {
            "aces" => ToneMode::Aces,
            "agx" => ToneMode::Agx,
            "hable" => ToneMode::Hable,
            _ => return fail("unknown tonemap_mode"),
        };
        // The shading path: `pbr` decides; absent, lighting other than legacy or a field below that asks for
        // it does.
        let advanced = hdr_trigger(j, None);
        let lit = lighting != "legacy";
        let needs_pbr = (j["tonemap"] == J::Bool(true))
            .then_some("tonemap")
            .or(configured(&j["exposure"]).map(|_| "exposure"))
            .or(advanced);
        let pbr = if j["pbr"] == J::Null {
            lit || needs_pbr.is_some()
        } else {
            let pbr = j["pbr"].flag()?;
            if let Some(field) = needs_pbr.filter(|_| !pbr) {
                // a field the look_preset filled in is named as the preset's
                let by = if own[field] == J::Null {
                    "the look_preset's"
                } else {
                    "the job's"
                };
                return fail(&format!(
                    "pbr false conflicts with {by} {field}: {field} runs only on the PBR path; drop one"
                ));
            }
            pbr
        };
        let tone = flag(&j["tonemap"], pbr && (lit || advanced.is_some()))?;
        // an extension that draws the background hides the atmosphere sky, so the atmosphere alone does
        // not turn the tonemap on there (`settle_background`)
        let tone_without_atmosphere = flag(
            &j["tonemap"],
            pbr && (lit || hdr_trigger(j, Some("atmosphere")).is_some()),
        )?;
        let contact = flag(&j["contact_shadows"], high && shadows)?;
        let exposure = configured(&j["exposure"])
            .map(J::f)
            .transpose()?
            .unwrap_or(1.);
        if exposure < 0. {
            return fail("exposure must be nonnegative");
        }
        let planar_reflection = PlanarReflection::parse(&j["planar_reflection"])?;
        let hdri = if let Some(h) = configured(&j["hdri"]) {
            if configured(&j["atmosphere"]).is_some() {
                return fail("hdri and atmosphere cannot both supply environment lighting");
            }
            if j["background"] != J::Null && flag(&h["background"], true)? {
                return fail("set hdri.background to false to keep a separate background");
            }
            if crate::shot::tracks_only(j) {
                None
            } else {
                Some(Hdri::parse(h)?)
            }
        } else {
            None
        };
        let mut gradient = None;
        let mut sky = None;
        let mut background = None;
        let mut transparent = false;
        let mut vacuum = false;
        match if crate::shot::tracks_only(j) {
            &J::Null
        } else {
            &j["background"]
        } {
            J::Null => (),
            J::Str(s) if s == "transparent" => {
                transparent = true;
                gradient = Some([[0; 3]; 2])
            }
            J::Str(s) if s == "vacuum" => {
                vacuum = true;
                gradient = Some([[0; 3]; 2])
            }
            c @ J::Arr(_) => gradient = Some([color(c, "background")?; 2]),
            b @ J::Obj(_) if b["image"] != J::Null => {
                let mut child = Command::new(crate::media::ffmpeg())
                    .args([
                        "-nostdin",
                        "-v",
                        "error",
                        "-threads",
                        "1",
                        "-max_pixels",
                        "16777216",
                        "-i",
                        b["image"].s()?,
                        "-frames:v",
                        "1",
                        "-filter_threads",
                        "1",
                        "-vf",
                        &format!("crop=w='max(1,min(iw,ih*{w}/{h}))':h='max(1,min(ih,iw*{h}/{w}))':exact=1,scale={w}:{h}"),
                        "-threads",
                        "1",
                        "-pix_fmt",
                        "rgb24",
                        "-f",
                        "rawvideo",
                        "pipe:1",
                    ])
                    .stdout(Stdio::piped())
                    .spawn().map_err(crate::media::launch_error)?;
                if let Err(e) = crate::system::encoder(&child) {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(e);
                }
                let out = child.wait_with_output()?;
                if !out.status.success() || out.stdout.len() != w * h * 3 {
                    return crate::fail_hint(
                        "background image decode failed",
                        crate::media::FF_HINT,
                    );
                }
                background = Some(Image {
                    w,
                    h,
                    rgb: out.stdout,
                });
            }
            b @ J::Obj(_) => {
                gradient = Some([
                    color(&b["top"], "background.top")?,
                    color(&b["bottom"], "background.bottom")?,
                ]);
                sky = Sky::parse(b)?;
            }
            _ => return fail("invalid background"),
        }
        let fog_exp2 = match &j["fog"]["mode"] {
            J::Null => false,
            J::Str(mode) if mode == "ramp" => false,
            J::Str(mode) if mode == "exp2" => true,
            _ => return fail("fog.mode must be ramp or exp2"),
        };
        let (fog, fog_height, fog_noise) = if let Some(f) = configured(&j["fog"]) {
            let (a, b) = if fog_exp2 {
                (f["start"].opt_f(0.)?, f["end"].opt_f(1_000_000.)?)
            } else {
                (f["start"].f()?, f["end"].f()?)
            };
            if b <= a {
                return fail(&format!("fog.end ({b}) must exceed fog.start ({a})"));
            }
            let height = configured(&f["height"])
                .map(|l| -> R<(f64, f64)> {
                    Ok((l["base_y"].opt_f(0.)?, l["falloff_m"].opt_f(1.)?))
                })
                .transpose()?;
            // with a height layer density is the extinction per metre at base_y; 3/(end-start) fogs 95 % by `end`
            let density = f["density"].opt_f(if fog_exp2 {
                0.017
            } else if height.is_some() {
                3. / (b - a)
            } else {
                0.
            })?;
            let noise = configured(&f["noise"])
                .map(|n| -> R<(f64, f64, [f64; 2])> {
                    let wind = if n["wind"] == J::Null {
                        [0.; 2]
                    } else {
                        n["wind"].numbers::<2>()?
                    };
                    Ok((n["scale_m"].opt_f(4.)?, n["amount"].opt_f(0.5)?, wind))
                })
                .transpose()?;
            (
                Some((color(&f["color"], "fog.color")?, a, b, density)),
                height,
                noise,
            )
        } else {
            (None, None, None)
        };
        // a malformed light_keys fails where the keys are read (views)
        let keys = j["light_keys"].list().unwrap_or_default();
        let keyed = |names: &[&str]| {
            keys.iter()
                .position(|k| names.iter().any(|n| k[*n] != J::Null))
        };
        if let Some(i) = keyed(&crate::render_types::FOG_KEYS) {
            let Some((_, mut start, mut end, _)) = fog else {
                return fail(&format!(
                    "light_keys[{i}]: fog_start, fog_end and fog_density key the fog block; add fog (color, start, end)"
                ));
            };
            // keys carry omitted values forward, so every key's pair must stay ordered
            for (i, k) in keys.iter().enumerate() {
                start = k["fog_start"].opt_f(start)?;
                end = k["fog_end"].opt_f(end)?;
                if end <= start {
                    return fail(&format!(
                        "light_keys[{i}]: fog_end ({end}) must exceed fog_start ({start})"
                    ));
                }
            }
        }
        let bloom = match &j["bloom"] {
            J::Null if !high => None,
            J::Bool(false) => None,
            b => {
                let r = b["radius"].opt_u(6)?;
                let t = b["threshold"].opt_f(0.85)?;
                let i = b["intensity"].opt_f(if *b == J::Null { 0.14 } else { 0.35 })?;
                Some((t, i, r))
            }
        }
        // keyed bloom without a bloom starts from no halo (intensity 0) at radius 6
        .or_else(|| keyed(&crate::render_types::BLOOM_KEYS).map(|_| (0.85, 0., 6)));
        let dof = if j["dof"] == J::Bool(false) {
            None
        } else if j["dof"] != J::Null {
            let d = &j["dof"];
            let on_actor = d["focus_actor"] != J::Null || d["focus_bone"] != J::Null;
            if on_actor && d["focus_distance"] != J::Null {
                return fail(
                    "dof.focus_distance and dof.focus_actor/focus_bone both set the focus; keep one",
                );
            }
            // without either, the shot views focus at the camera.target distance (shot/views.rs FocusSource)
            let focus = d["focus_distance"].f().ok();
            let aperture = d["aperture"].opt_f(2.)?;
            Some((focus, aperture))
        } else if configured(&j["coverage"]).is_some() {
            // coverage sets each cut's aperture on its view (`View::aperture`); this runs the DOF pass for them
            Some((None, 0.))
        } else {
            None
        };
        let balance = if j["color_balance"] != J::Null {
            let mut b = [[1.; 3]; 3];
            for (i, key) in ["lift", "gamma", "gain"].iter().enumerate() {
                let v = &j["color_balance"][key];
                if *v != J::Null {
                    b[i] = v.numbers::<3>()?.map(|c| c as f32);
                }
                if b[i].iter().any(|&c| !c.is_finite()) {
                    return fail(&format!("color_balance.{key} must be finite"));
                }
            }
            Some(b)
        } else {
            None
        };
        let ao_strength = j["ao_strength"].opt_f(1.)?;
        let ssr = match &j["ssr"] {
            J::Null | J::Bool(false) => None,
            J::Bool(true) => Some(0.75),
            J::Num(v) => (*v != 0.).then_some(*v),
            _ => return fail("invalid ssr value"),
        };
        let ssgi = match &j["ssgi"] {
            J::Null | J::Bool(false) => None,
            J::Bool(true) => Some(0.75),
            J::Num(v) => (*v != 0.).then_some(*v),
            _ => return fail("invalid ssgi value"),
        };
        let ca = match &j["chromatic_aberration"] {
            J::Null => None,
            J::Num(v) => (*v != 0.).then_some(*v),
            _ => return fail("invalid chromatic_aberration value"),
        };
        let sharpen = match &j["sharpen"] {
            // Scale the standard half-strength gain by the linear sampling improvement.
            J::Null if j["clarity"] == J::Bool(true) => Some(0.5 * (ss as f64).sqrt()),
            J::Null => None,
            J::Num(v) => (*v != 0.).then_some(*v),
            _ => return fail("invalid sharpen value"),
        };
        let vignette = if let Some(v) = configured(&j["vignette"]) {
            let strength = if let J::Num(n) = v {
                *n
            } else {
                v["strength"].opt_f(0.3)?
            };
            let radius = v["radius"].opt_f(0.55)?;
            let softness = v["softness"].opt_f(0.45)?;
            Some([strength, radius, softness].map(|x| x as f32))
        } else {
            None
        };
        let grain = if let Some(v) = configured(&j["grain"]) {
            let strength = v["strength"].opt_f(0.02)?;
            let size = v["size"].opt_f(1.)?;
            Some([strength as f32, size as f32])
        } else {
            None
        };
        let npr = crate::material::NprStyle::parse(j)?;
        let linear = srgb_table();
        let lin_color = |c: &J, field: &str, def: [u8; 3]| -> R<[f32; 3]> {
            let rgb = if *c == J::Null { def } else { color(c, field)? };
            Ok(rgb.map(|v| linear[v as usize]))
        };
        let outline = match &j["outline"] {
            J::Null | J::Bool(false) => None,
            J::Bool(true) => Some(OutlineConfig {
                ink: false,
                color: OutlineColor::Fixed([5, 5, 8].map(|v| linear[v as usize])),
                width_px: 1.5,
                depth_threshold: 0.14,
                normal_threshold: 0.45,
                curvature_strength: 0.4,
                distance_falloff: 0.5,
                light_taper: 0.35,
                dry_brush: 0.0,
                ink_noise: 0.0,
                opacity: 0.92,
            }),
            o @ J::Obj(_) => {
                let ink = match o["mode"].s().unwrap_or("cel") {
                    "cel" => false,
                    "ink" => true,
                    _ => return fail("outline mode must be cel or ink"),
                };
                let width_px = o["width_px"].opt_f(if ink { 2.2 } else { 1.5 })?;
                let depth_threshold = o["depth_threshold"].opt_f(0.14)?;
                let normal_threshold = o["normal_threshold"].opt_f(0.45)?;
                let curvature_strength = o["curvature_strength"].opt_f(0.4)?;
                let distance_falloff = o["distance_falloff"].opt_f(0.5)?;
                let light_taper = o["light_taper"].opt_f(if ink { 0.5 } else { 0.35 })?;
                let dry_brush = o["dry_brush"].opt_f(if ink { 0.45 } else { 0.0 })?;
                let ink_noise = o["ink_noise"].opt_f(if ink { 0.35 } else { 0.0 })?;
                let opacity = o["opacity"].opt_f(0.92)?;
                // the edge search steps `width_px` x the per-pixel scales, kept within 0.5..=10 px
                let step = width_px.clamp(0.5, 10.0);
                if step != width_px {
                    crate::system::adjusted(
                        "outline.width_px",
                        J::Num(width_px),
                        J::Num(step),
                        "outline_step_range",
                    );
                }
                Some(OutlineConfig {
                    ink,
                    color: match &o["color"] {
                        J::Str(s) if s == "auto" => OutlineColor::Auto,
                        c => OutlineColor::Fixed(lin_color(c, "outline.color", [6, 6, 8])?),
                    },
                    width_px,
                    depth_threshold,
                    normal_threshold,
                    curvature_strength,
                    distance_falloff,
                    light_taper,
                    dry_brush,
                    ink_noise,
                    opacity,
                })
            }
            _ => return fail("invalid outline value"),
        };
        let aerial_fog = match &j["aerial_fog"] {
            J::Null | J::Bool(false) => None,
            J::Bool(true) => Some(AerialFogConfig::default()),
            a @ J::Obj(_) => {
                let near_start = a["near_start"].opt_f(4.0)?;
                let mid_dist = a["mid_dist"].opt_f(18.0)?;
                let far_end = a["far_end"].opt_f(65.0)?;
                let density = a["density"].opt_f(1.4)?;
                let desaturate_mid = a["desaturate_mid"].opt_f(0.25)?;
                let desaturate_far = a["desaturate_far"].opt_f(0.65)?;
                let height_falloff = a["height_falloff"].opt_f(0.0)?;
                if mid_dist <= near_start || far_end <= mid_dist {
                    return fail(&format!(
                        "aerial_fog needs near_start < mid_dist < far_end: got {near_start}, {mid_dist}, {far_end}"
                    ));
                }
                Some(AerialFogConfig {
                    relative: !AerialFogConfig::has_distances(a),
                    near_start,
                    mid_dist,
                    far_end,
                    near_color: lin_color(
                        &a["near_color"],
                        "aerial_fog.near_color",
                        [245, 226, 200],
                    )?,
                    mid_color: lin_color(&a["mid_color"], "aerial_fog.mid_color", [165, 185, 210])?,
                    far_color: lin_color(&a["far_color"], "aerial_fog.far_color", [120, 148, 195])?,
                    density,
                    desaturate_mid,
                    desaturate_far,
                    height_falloff,
                })
            }
            _ => return fail("invalid aerial_fog value"),
        };
        let god_rays = match &j["god_rays"] {
            J::Null | J::Bool(false) => None,
            J::Bool(true) => Some(GodRaysConfig {
                intensity: 0.45,
                decay: 0.94,
                density: 0.85,
                samples: 32,
                threshold: 0.4,
                color: [255, 232, 195].map(|v| linear[v as usize]),
                light_pos: None,
            }),
            g @ J::Obj(_) => {
                let intensity = g["intensity"].opt_f(0.45)?;
                let decay = g["decay"].opt_f(0.94)?;
                let density = g["density"].opt_f(0.85)?;
                let samples = g["samples"].opt_u(32)?;
                let threshold = g["threshold"].opt_f(0.4)?;
                let light_pos = if g["light_pos"] == J::Null {
                    None
                } else {
                    Some(g["light_pos"].numbers::<2>()?)
                };
                Some(GodRaysConfig {
                    intensity,
                    decay,
                    density,
                    samples,
                    threshold,
                    color: lin_color(&g["color"], "god_rays.color", [255, 232, 195])?,
                    light_pos,
                })
            }
            _ => return fail("invalid god_rays value"),
        };
        let floor_color = (j["floor_color"] != J::Null)
            .then(|| crate::color::parse(&j["floor_color"], Space::Unit01, "floor_color"))
            .transpose()?;
        let lens = if let Some(l) = configured(&j["lens"]) {
            if !matches!(l, J::Obj(_)) {
                return fail("lens must be an object");
            }
            let motion_blur = match &l["motion_blur"] {
                J::Bool(true) => Some(MotionBlurConfig {
                    shutter: 0.5,
                    samples: 16,
                    max_px: 56.,
                    actor_scale: 0.,
                }),
                J::Null | J::Bool(false) => None,
                J::Num(v) => {
                    if !v.is_finite() || !(0.0..=8.0).contains(v) {
                        return fail("lens.motion_blur must be 0..=8");
                    }
                    (*v > 0.0).then_some(MotionBlurConfig {
                        shutter: *v as f32,
                        samples: 16,
                        max_px: 56.0,
                        actor_scale: 0.0,
                    })
                }
                mb @ J::Obj(_) => {
                    let shutter = mb["shutter"].opt_f(1.0)?;
                    let samples = mb["samples"].opt_u(16)?;
                    let max_px = mb["max_px"].opt_f(56.0)?;
                    let actor_vel_flag = if mb["actor_velocity"] == J::Null {
                        false
                    } else {
                        mb["actor_velocity"].flag()?
                    };
                    let actor_scale = if mb["actor_scale"] != J::Null {
                        mb["actor_scale"].f()?
                    } else if actor_vel_flag {
                        1.0
                    } else {
                        0.0
                    };
                    if !shutter.is_finite()
                        || !(0.0..=8.0).contains(&shutter)
                        || !(4..=32).contains(&samples)
                        || !max_px.is_finite()
                        || !(1.0..=128.0).contains(&max_px)
                        || !actor_scale.is_finite()
                        || !(0.0..=4.0).contains(&actor_scale)
                    {
                        return fail("invalid lens.motion_blur parameters");
                    }
                    (shutter > 0.0).then_some(MotionBlurConfig {
                        shutter: shutter as f32,
                        samples,
                        max_px: max_px as f32,
                        actor_scale: actor_scale as f32,
                    })
                }
                _ => return fail("invalid lens.motion_blur value"),
            };
            let radial_blur = match &l["radial_blur"] {
                J::Null | J::Bool(false) => None,
                J::Bool(true) => Some(RadialBlurConfig {
                    strength: 0.15,
                    center: [0.5, 0.5],
                    inner_radius: 0.0,
                    samples: 16,
                }),
                J::Num(v) => {
                    if !v.is_finite() {
                        return fail("lens.radial_blur must be finite");
                    }
                    (*v > 0.0).then_some(RadialBlurConfig {
                        strength: *v as f32,
                        center: [0.5, 0.5],
                        inner_radius: 0.0,
                        samples: 16,
                    })
                }
                rb @ J::Obj(_) => {
                    let strength = rb["strength"].opt_f(0.15)?;
                    let center = if rb["center"] != J::Null {
                        rb["center"].numbers::<2>()?
                    } else {
                        [0.5, 0.5]
                    };
                    let inner_radius = rb["inner_radius"].opt_f(0.0)?;
                    let samples = rb["samples"].opt_u(16)?;
                    if !strength.is_finite()
                        || center.iter().any(|c| !c.is_finite())
                        || !inner_radius.is_finite()
                    {
                        return fail(
                            "lens.radial_blur strength, center and inner_radius must be finite",
                        );
                    }
                    (strength > 0.0).then_some(RadialBlurConfig {
                        strength: strength as f32,
                        center: [center[0] as f32, center[1] as f32],
                        inner_radius: inner_radius as f32,
                        samples,
                    })
                }
                _ => return fail("invalid lens.radial_blur value"),
            };
            let halation = l["halation"].opt_f(0.0)?;
            let distortion = l["distortion"].opt_f(0.0)?;
            let anamorphic_streaks = l["anamorphic_streaks"].opt_f(0.0)?;
            let anamorphic_ghosts = l["anamorphic_ghosts"].opt_f(0.0)?;
            let dof_anamorphic = l["dof_anamorphic"].opt_f(1.0)?;
            let edge_blur = l["edge_blur"].opt_f(0.0)?;
            if [
                halation,
                distortion,
                anamorphic_streaks,
                anamorphic_ghosts,
                dof_anamorphic,
                edge_blur,
            ]
            .iter()
            .any(|v| !v.is_finite())
            {
                return fail(
                    "lens halation, distortion, anamorphic_streaks, anamorphic_ghosts, dof_anamorphic and edge_blur must be finite",
                );
            }
            let grade = if let Some(g) = configured(&l["grade"]) {
                let split_tone = flag(&g["split_tone"], true)?;
                let hdr = Space::LinearHdr(f64::INFINITY);
                let warm_highlights = crate::color::parse_or(
                    &g["warm_highlights"],
                    hdr,
                    "lens.grade.warm_highlights",
                    [1.045, 1.0, 0.91],
                )?
                .map(|v| v as f32);
                let cool_shadows = crate::color::parse_or(
                    &g["cool_shadows"],
                    hdr,
                    "lens.grade.cool_shadows",
                    [0.90, 0.985, 1.10],
                )?
                .map(|v| v as f32);
                let shadow_strength = g["shadow_strength"].opt_f(0.65)?;
                let black_lift = g["black_lift"].opt_f(0.0)?;
                let contrast = g["contrast"].opt_f(0.0)?;
                let saturation = g["saturation"].opt_f(1.0)?;
                Some(CineGradeConfig {
                    split_tone,
                    warm_highlights,
                    cool_shadows,
                    shadow_strength: shadow_strength as f32,
                    black_lift: black_lift as f32,
                    contrast: contrast as f32,
                    saturation: saturation as f32,
                })
            } else {
                None
            };
            let active = motion_blur.is_some()
                || radial_blur.is_some()
                || halation > 0.0
                || distortion.abs() > 1e-6
                || anamorphic_streaks > 0.0
                || anamorphic_ghosts > 0.0
                || dof_anamorphic < 0.999
                || edge_blur > 0.0
                || grade.is_some();
            active.then_some(LensConfig {
                motion_blur,
                radial_blur,
                halation: halation as f32,
                distortion: distortion as f32,
                anamorphic_streaks: anamorphic_streaks as f32,
                anamorphic_ghosts: anamorphic_ghosts as f32,
                dof_anamorphic: dof_anamorphic as f32,
                edge_blur: edge_blur as f32,
                grade,
            })
        } else {
            None
        };
        let atmosphere = AtmosphereConfig::parse(&j["atmosphere"])?;
        let shadow_size = j["shadow_size"].opt_u(SHADOW_SIZE[usize::from(high)])?;
        if !shadows && j["shadow_size"] != J::Null {
            crate::system::adjusted(
                "shadow_size",
                j["shadow_size"].clone(),
                J::Null,
                "shadows_off",
            );
        }
        let mut film = Self {
            cinematic: j["render_profile"].s().ok() == Some("cinematic"),
            ss,
            shadow: if shadows { shadow_size } else { 0 },
            ao: flag(&j["ssao"], high)?,
            ao_strength,
            contact,
            floor: flag(
                &j["floor"],
                shadows && matches!(j["lighting"].s().unwrap_or("studio"), "studio" | "dramatic"),
            )?,
            floor_y: j["floor_y"].f().ok(),
            floor_color,
            pbr,
            combustion: combustion::Combustion::parse(&j["vfx_combustion"])?,
            tone,
            tone_without_atmosphere,
            tone_mode,
            exposure,
            transparent,
            vacuum,
            planar_reflection,
            hdri,
            ssr,
            ssgi,
            npr,
            outline,
            aerial_fog,
            god_rays,
            ca,
            sharpen,
            gradient,
            sky,
            sky_probes: Default::default(),
            sky_rgb_cache: std::sync::Mutex::new(None),
            sky_hdr_cache: std::sync::Mutex::new(None),
            background,
            fog,
            fog_exp2,
            fog_height,
            fog_noise,
            bloom,
            dof,
            balance,
            vignette,
            grain,
            lens,
            atmosphere,
            background_source: BackgroundSource::Default,
            atmosphere_us: Default::default(),
        };
        film.background_source = if film.hdri.as_ref().is_some_and(|h| h.background) {
            BackgroundSource::Hdri
        } else {
            background_owner(film.backdrop_kind(), atmosphere.is_some(), declared, None)?.0
        };
        // a shot lights PBR reflections from the image reduced to `environment_source`'s two-colour gradient
        if film.pbr
            && film.hdri.is_none()
            && film.background.is_some()
            && j["op"].s().ok() == Some("shot")
            && let EnvSource::Gradient([top, bottom]) = film.environment_source()
        {
            crate::system::adjusted(
                "background.image",
                j["background"]["image"].clone(),
                obj([("env_top", nums(top.a())), ("env_bottom", nums(bottom.a()))]),
                "image_light_two_color_gradient",
            );
        }
        Ok(film)
    }
    /// Reports what this film changes that depends on the renderer and the scene, once per shot on the job
    /// thread: DOF on the CPU renderer's 3x3 kernel, and an atmosphere whose optical depth can pass its
    /// per-pixel cap of 8 at the far end of a view's depth range, with haze and fog at their densest
    /// altitude that view can see (the lower of the eye and world Y=0).
    pub(crate) fn report_scene(&self, gpu: bool, views: &[crate::render_types::View]) {
        use crate::system::adjusted;
        // coverage cuts carry their own aperture (`View::aperture`); the widest one is the kernel's worst case
        if let Some((_, aperture)) = self
            .dof
            .map(|(f, a)| (f, views.iter().map(|v| v.aperture).fold(a, f64::max)))
            && !gpu
            && aperture > 0.
            && !self
                .lens
                .is_some_and(|l| l.dof_anamorphic < 0.999 || l.edge_blur > 0.0)
        {
            adjusted(
                "dof.aperture",
                J::Num(aperture),
                obj([
                    ("scale", J::Num(1.)),
                    ("max_px", J::Num(12.)),
                    ("kernel", st("3x3")),
                ]),
                "cpu_dof_kernel",
            );
        }
        if let Some(a) = self.atmosphere {
            let optical = views
                .iter()
                .map(|v| {
                    let low = a.observer_altitude(v.eye.1.min(0.));
                    let haze = a.haze_density * crate::film::atmosphere::density_terms(low)[0];
                    let fog = a.height_fog_density
                        * (-(low - a.height_fog_base_y).max(0.) * a.height_fog_falloff).exp();
                    f64::from(haze + fog) * v.range[1]
                })
                .fold(0., f64::max);
            if optical > 8. {
                adjusted(
                    "atmosphere",
                    J::Num(optical),
                    J::Num(8.),
                    "optical_depth_cap",
                );
            }
        }
    }
    /// Settles who draws the background once the shot knows its extension passes: `declared` comes
    /// from the job before its look_preset, `ext` is the shot field of the pass that draws the
    /// background. That pass also hides the core floor. Fields the job wrote that lose are warned.
    pub(crate) fn settle_background(&mut self, declared: Declared, ext: Option<&str>) -> R<()> {
        if self.hdri.as_ref().is_some_and(|h| h.background) {
            if let Some(field) = ext {
                return fail(&format!(
                    "set hdri.background to false when {field} draws the background"
                ));
            }
            self.background_source = BackgroundSource::Hdri;
            return Ok(());
        }
        let (source, hidden) = background_owner(
            self.backdrop_kind(),
            self.atmosphere.is_some(),
            declared,
            ext,
        )?;
        for msg in hidden {
            crate::system::input_warning(msg);
        }
        if matches!(source, BackgroundSource::Extension(_)) {
            self.floor = false;
            self.tone = self.tone_without_atmosphere;
        }
        self.background_source = source;
        Ok(())
    }
    fn backdrop_kind(&self) -> Option<&'static str> {
        if self.transparent {
            Some("transparent")
        } else if self.vacuum {
            Some("vacuum")
        } else if self.background.is_some() {
            Some("image")
        } else if self.sky.is_some() {
            Some("sky")
        } else {
            self.gradient
                .map(|[top, bottom]| if top == bottom { "color" } else { "gradient" })
        }
    }
    pub fn has_actor_motion_blur(&self) -> bool {
        self.lens
            .and_then(|l| l.motion_blur)
            .is_some_and(|mb| mb.actor_scale > 0.0)
    }
    pub fn working_bytes(&self, w: usize, h: usize, passes: &[String]) -> usize {
        let has_rgb = passes.iter().any(|p| p == "rgb");
        let has_n = self.ao || self.ssr.is_some() || self.ssgi.is_some() || self.outline.is_some();
        let mut channels = 4
            + 3 * usize::from(has_n)
            + 2 * usize::from(self.ssr.is_some())
            + 3 * usize::from(self.ssgi.is_some())
            + 2 * usize::from(self.outline.is_some() || self.has_actor_motion_blur());
        for p in passes {
            channels += match p.as_str() {
                "rgb" if self.pbr => 12,
                "depth" | "alpha" => 1,
                _ => 3,
            }
        }
        let raster = channels * self.ss * self.ss + 10 * usize::from(self.ss > 1);
        let post = 7
            + 3 * passes.len()
            + if has_rgb {
                14 + 12 * usize::from(self.dof.is_some() || self.bloom.is_some())
                    + 12 * usize::from(self.occludes() || self.outline.is_some())
                    + usize::from(self.god_rays.is_some())
            } else {
                0
            };
        w * h * (raster.max(post) + 3 * usize::from(self.background.is_some()))
            + self.shadow * self.shadow * 4
    }
    pub fn occludes(&self) -> bool {
        self.ao || self.contact
    }
    pub(crate) fn ao_strength(&self) -> f64 {
        self.ao_strength
    }
    pub(crate) fn contact(&self) -> bool {
        self.contact
    }
    pub(crate) fn tone_mode(&self) -> ToneMode {
        self.tone_mode
    }
    pub(crate) fn ca(&self) -> Option<f64> {
        self.ca
    }
    pub(crate) fn sharpen(&self) -> Option<f64> {
        self.sharpen
    }
    pub(crate) fn fog(&self) -> Option<([u8; 3], f64, f64, f64)> {
        self.fog
    }
    pub(crate) fn bloom(&self) -> Option<(f64, f64, usize)> {
        self.bloom
    }
    /// `fog.height`: `(base_y, falloff_m)`.
    pub(crate) fn fog_height(&self) -> Option<(f64, f64)> {
        self.fog_height
    }
    /// `fog.noise`: `(scale_m, amount, wind [x, z])`.
    pub(crate) fn fog_noise(&self) -> Option<(f64, f64, [f64; 2])> {
        self.fog_noise
    }
    /// Rec.709 luma (0..1) of the display value a grey scene-linear `scene_grey` gets through this film's tone curve
    /// and the sRGB encode, before exposure; non-decreasing in `scene_grey`.
    pub(crate) fn display_luma(&self, scene_grey: f64) -> f64 {
        let [r, g, b] = self
            .tone_color([scene_grey as f32; 3])
            .map(|c| crate::material::encode(f64::from(c.clamp(0., 1.))));
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }
    pub(crate) fn dof(&self) -> Option<(Option<f64>, f64)> {
        self.dof
    }
    /// DOF blur radius `[x, y]` in output pixels at `depth_m` with focus at `focus_m`, by the pass this film runs on
    /// that renderer: the lens pass (`apply_anamorphic_dof`, DOF_ANAMORPHIC_FS) and GPU DOF_FS scale the defocus by
    /// 8, the CPU 3x3 pass below does not. None without `dof`.
    pub(crate) fn dof_blur_px(
        &self,
        focus_m: f64,
        depth_m: f64,
        gpu: bool,
        view_aperture: f64,
    ) -> Option<[f64; 2]> {
        let (_, aperture) = self.dof?;
        let aperture = if view_aperture > 0. {
            view_aperture
        } else {
            aperture
        };
        let defocus = (depth_m - focus_m).abs() / depth_m.max(0.1) * aperture;
        let lens = self
            .lens
            .filter(|l| l.dof_anamorphic < 0.999 || l.edge_blur > 0.0);
        Some(match lens {
            Some(l) => {
                let r = (defocus * 8.0).min(if l.edge_blur > 0.0 { 24.0 } else { 16.0 });
                [r * f64::from(l.dof_anamorphic), r]
            }
            None if gpu => [(defocus * 8.0).min(16.0); 2],
            None => [defocus.min(12.0); 2],
        })
    }
    pub(crate) fn dof_scale(&self, gpu: bool) -> f64 {
        if gpu
            || self
                .lens
                .is_some_and(|l| l.dof_anamorphic < 0.999 || l.edge_blur > 0.)
        {
            8.
        } else {
            1.
        }
    }
    pub(crate) fn balance(&self) -> Option<[[f32; 3]; 3]> {
        self.balance
    }
    pub(crate) fn vignette(&self) -> Option<[f32; 3]> {
        self.vignette
    }
    pub(crate) fn grain(&self) -> Option<[f32; 2]> {
        self.grain
    }
    /// The atmosphere when its physical sky is the background.
    pub fn sky_atmosphere(&self) -> Option<AtmosphereConfig> {
        self.atmosphere
            .filter(|_| self.background_source == BackgroundSource::Atmosphere)
    }
    /// The core draws a display-referred backplate (colour, gradient, sky, image or the default grey).
    pub fn backplate(&self) -> bool {
        !self.transparent
            && matches!(
                self.background_source,
                BackgroundSource::Backdrop(_) | BackgroundSource::Default
            )
    }
    pub fn backdrop_near_white(&self) -> bool {
        self.sky.is_none()
            && self.background.is_none()
            && !self.transparent
            && self
                .gradient
                .is_some_and(|[a, b]| a.iter().all(|&c| c >= 245) && b.iter().all(|&c| c >= 245))
    }
    fn tone_color(&self, rgb: [f32; 3]) -> [f32; 3] {
        if !self.tone {
            return rgb;
        }
        match self.tone_mode {
            ToneMode::Agx => agx(rgb),
            ToneMode::Hable => hable(rgb),
            ToneMode::Aces => rgb.map(|v| {
                let v = v.clamp(0., 1e15);
                (v * (2.51 * v + 0.03) / (v * (2.43 * v + 0.59) + 0.14)).clamp(0., 1.)
            }),
        }
    }

    fn cached_sky_rgb(&self, sky: Sky, w: usize, h: usize) -> Vec<u8> {
        let mut guard = self.sky_rgb_cache.lock().unwrap();
        if let Some((cw, ch, data)) = guard.as_ref()
            && *cw == w
            && *ch == h
        {
            return data.clone();
        }
        let rgb = sky.render_rgb(self.gradient.unwrap_or([[42, 48, 57]; 2]), w, h);
        *guard = Some((w, h, rgb.clone()));
        rgb
    }

    pub fn backdrop(&self, img: &mut Image) {
        if let Some(sky) = self.sky {
            let rgb = self.cached_sky_rgb(sky, img.w, img.h);
            img.rgb.copy_from_slice(&rgb);
            return;
        }
        let (w, h) = (img.w, img.h);
        for y in 0..h {
            if let Some(b) = &self.background {
                let row = &b.rgb[y * b.h / h * b.w * 3..];
                for x in 0..w {
                    let k = x * b.w / w * 3;
                    let i = 3 * (y * w + x);
                    img.rgb[i..i + 3].copy_from_slice(&[row[k], row[k + 1], row[k + 2]]);
                }
            } else {
                let [a, b] = self.gradient.unwrap_or([[42, 48, 57]; 2]);
                let t = y as f64 / (h - 1).max(1) as f64;
                let color: [u8; 3] = std::array::from_fn(|k| {
                    (a[k] as f64 * (1. - t) + b[k] as f64 * t).round() as u8
                });
                for x in 0..w {
                    let i = 3 * (y * w + x);
                    img.rgb[i..i + 3].copy_from_slice(&color);
                }
            }
        }
    }
    pub fn hdr_backdrop(&self, w: usize, h: usize) -> Vec<[f32; 3]> {
        let linear = srgb_table();
        if let Some(sky) = self.sky {
            let mut guard = self.sky_hdr_cache.lock().unwrap();
            if let Some((cw, ch, data)) = guard.as_ref()
                && *cw == w
                && *ch == h
            {
                return data.clone();
            }
            let rgb = self.cached_sky_rgb(sky, w, h);
            let mut hdr = vec![[0.; 3]; w * h];
            crate::parallel::rows(&mut hdr, w, |y, row| {
                let src = &rgb[y * w * 3..(y + 1) * w * 3];
                for (dst, c) in row.iter_mut().zip(src.as_chunks::<3>().0) {
                    *dst = c.map(|v| linear[v as usize]);
                }
            });
            *guard = Some((w, h, hdr.clone()));
            return hdr;
        }
        let mut hdr = vec![[0.; 3]; w * h];
        for y in 0..h {
            if let Some(b) = &self.background {
                let row = &b.rgb[y * b.h / h * b.w * 3..];
                for x in 0..w {
                    let k = x * b.w / w * 3;
                    hdr[y * w + x] = [row[k], row[k + 1], row[k + 2]].map(|v| linear[v as usize]);
                }
            } else {
                let [a, b] = self.gradient.unwrap_or([[42, 48, 57]; 2]);
                let t = y as f64 / (h - 1).max(1) as f64;
                let color = std::array::from_fn(|k| {
                    linear[(a[k] as f64 * (1. - t) + b[k] as f64 * t).round() as usize]
                });
                for x in 0..w {
                    hdr[y * w + x] = color;
                }
            }
        }
        hdr
    }
    pub(crate) fn reflections(
        &self,
        rig: crate::render_types::Lights,
        time: f32,
    ) -> crate::render_types::Environment {
        use crate::render_types::Environment;
        let Some(atmo) = self
            .sky_atmosphere()
            .filter(|_| !self.transparent && !self.vacuum && self.hdri.is_none())
        else {
            return Environment::new(rig, self.environment_source());
        };
        // Fixed world probe. Interpolate successive cloud positions spaced one angular texel apart.
        let speed = atmo.clouds.map_or(0., |c| c.speed.abs());
        let rate = speed * 18.0 / (1400.0 * std::f32::consts::TAU / 64.0);
        let phase = time * rate;
        let k = phase.floor() as i64;
        let frac = phase - phase.floor();
        let mut cache = self.sky_probes.lock().unwrap_or_else(|e| e.into_inner());
        for i in [k, k.saturating_add(1)] {
            if i != k && frac == 0. {
                break;
            }
            if !cache.iter().any(|(a, n, _)| *a == atmo && *n == i) {
                let t = if rate > 0. { i as f32 / rate } else { 0. };
                let sky = Environment::sky(&atmo, t);
                #[allow(clippy::collapsible_if)]
                if cache.len() >= 4 {
                    if let Some(j) = cache
                        .iter()
                        .position(|(a, n, _)| *a != atmo || (*n != k && *n != k.saturating_add(1)))
                    {
                        cache.remove(j);
                    }
                }
                cache.push_back((atmo, i, sky));
            }
        }
        let at = |i| {
            &cache
                .iter()
                .find(|(a, n, _)| *a == atmo && *n == i)
                .unwrap()
                .2
        };
        if frac > 0. {
            at(k).blend(at(k.saturating_add(1)), frac)
        } else {
            at(k).clone()
        }
    }
    pub fn environment_source(&self) -> EnvSource {
        if self.vacuum {
            return EnvSource::Vacuum;
        }
        if self.transparent {
            return EnvSource::STUDIO;
        }
        let linear = srgb_table();
        if let Some(ends) = self.gradient {
            return EnvSource::Gradient(
                ends.map(|rgb| rgb.map(|v| linear[v as usize] as f64).into()),
            );
        }
        self.background.as_ref().map_or(EnvSource::STUDIO, |img| {
            EnvSource::Gradient([0, img.h - 1].map(|y| {
                let mut sum = [0.; 3];
                for x in 0..16 {
                    let i = 3 * (y * img.w + (2 * x + 1) * img.w / 32);
                    for k in 0..3 {
                        sum[k] += linear[img.rgb[i + k] as usize] as f64 / 16.;
                    }
                }
                sum.into()
            }))
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn post(
        &self,
        img: &mut Image,
        hdr: &mut Vec<[f32; 3]>,
        z: &[f32],
        normals: &[[i8; 3]],
        mask_id: &[u16],
        emission: &[[f32; 3]],
        view: FilmView,
    ) {
        let (w, h) = (img.w, img.h);
        let need_hdr = !hdr.is_empty()
            || self.ao
            || self.fog.is_some()
            || self.aerial_fog.is_some()
            || self.outline.is_some()
            || self.bloom.is_some()
            || self.dof.is_some()
            || self.lens.is_some()
            || self.atmosphere.is_some();
        if need_hdr {
            if hdr.is_empty() {
                let linear = srgb_table();
                *hdr = img
                    .rgb
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .map(|c| [c[0], c[1], c[2]].map(|v| linear[v as usize]))
                    .collect();
            }
            let fog = self.fog.map(|(c, a, b, density)| {
                let ramp = view.fog_key.unwrap_or([a, b, density]);
                (c.map(|v| srgb_table()[v as usize]), ramp)
            });
            let layered = self.fog_height.is_some() || self.fog_noise.is_some();
            let mut aerial_fog = self.aerial_fog;
            // Review panels have a single camera, without a precomputed shot track.
            if let Some(af) = &mut aerial_fog
                && af.relative
            {
                let focus = self.dof.and_then(|(f, _)| f).unwrap_or(view.focus);
                af.fit(focus, view.center_depth + focus);
            }
            if self.ao || self.contact || fog.is_some() || aerial_fog.is_some() {
                crate::parallel::rows(hdr, w, |y, row| {
                    for (x, color) in row.iter_mut().enumerate() {
                        let i = y * w + x;
                        if z[i] <= 0. {
                            continue;
                        }
                        let d = 1. / z[i] as f64;
                        let mut visibility = 1.;
                        if self.ao && self.ao_strength > 0. {
                            let n = normals[i].map(|v| v as f64 / 127.);
                            let unit = if view.ortho {
                                1. / view.focal
                            } else {
                                d / view.focal
                            };
                            if (self.ao_strength - 1.).abs() < 1e-6 {
                                let radius = (w.min(h) as f64 * 0.013).clamp(2., 16.);
                                for (dx, dy) in [
                                    (1., 0.),
                                    (-0.75, 0.65),
                                    (0.1, -0.92),
                                    (0.46, 0.61),
                                    (-0.56, -0.32),
                                    (0.4, -0.24),
                                    (-0.15, 0.32),
                                    (-0.17, -0.12),
                                ] {
                                    let dx = (radius * dx).round() as isize;
                                    let dy = (radius * dy).round() as isize;
                                    let (xx, yy) = (x as isize + dx, y as isize + dy);
                                    if xx < 0 || yy < 0 || xx >= w as isize || yy >= h as isize {
                                        continue;
                                    }
                                    let iz = z[yy as usize * w + xx as usize];
                                    if iz <= 0. {
                                        continue;
                                    }
                                    let dz = (d - 1. / iz as f64) / unit;
                                    let length = (dx.pow(2) as f64 + dy.pow(2) as f64 + dz * dz)
                                        .sqrt()
                                        .max(0.01);
                                    let facing =
                                        (n[0] * dx as f64 - n[1] * dy as f64 + n[2] * dz) / length;
                                    visibility -= 0.085
                                        * (facing - 0.12).max(0.)
                                        * (1. - length / (radius * 4.)).max(0.);
                                }
                            } else {
                                let ign = (52.9829189_f64
                                    * (0.06711056 * x as f64 + 0.00583715 * y as f64).fract())
                                .fract();
                                let (sin_a, cos_a) = (ign * std::f64::consts::TAU).sin_cos();
                                let r_near = (w.min(h) as f64 * 0.008).clamp(2., 10.);
                                let r_far = (w.min(h) as f64 * 0.026).clamp(5., 34.);
                                let taps = [
                                    (r_near, 1., 0.),
                                    (r_near, -0.5, 0.866),
                                    (r_near, -0.5, -0.866),
                                    (r_near, 0.35, 0.62),
                                    (r_near, -0.68, -0.18),
                                    (r_near, 0.22, -0.71),
                                    (r_far, 0.92, 0.38),
                                    (r_far, -0.78, 0.62),
                                    (r_far, 0.14, -0.98),
                                    (r_far, -0.45, -0.89),
                                    (r_far, 0.64, -0.55),
                                    (r_far, -0.95, -0.12),
                                ];
                                for (radius, ox, oy) in taps {
                                    let rx = ox * cos_a - oy * sin_a;
                                    let ry = ox * sin_a + oy * cos_a;
                                    let dx = (radius * rx).round() as isize;
                                    let dy = (radius * ry).round() as isize;
                                    if dx == 0 && dy == 0 {
                                        continue;
                                    }
                                    let (xx, yy) = (x as isize + dx, y as isize + dy);
                                    if xx < 0 || yy < 0 || xx >= w as isize || yy >= h as isize {
                                        continue;
                                    }
                                    let iz = z[yy as usize * w + xx as usize];
                                    if iz <= 0. {
                                        continue;
                                    }
                                    let dz = (d - 1. / iz as f64) / unit;
                                    let length = (dx.pow(2) as f64 + dy.pow(2) as f64 + dz * dz)
                                        .sqrt()
                                        .max(0.01);
                                    let facing =
                                        (n[0] * dx as f64 - n[1] * dy as f64 + n[2] * dz) / length;
                                    visibility -= 0.055
                                        * self.ao_strength
                                        * (facing - 0.10).max(0.)
                                        * (1. - length / (radius * 4.)).max(0.);
                                }
                                visibility = visibility.clamp(0.14, 1.);
                            }
                        }
                        if self.contact {
                            let n_opt = normals.get(i).map(|n| V::from(n.map(|v| v as f64 / 127.)));
                            visibility *= contact_factor(z, w, h, x, y, d, n_opt, &view);
                        }
                        let (fog_rgb, t) = fog.map_or(([0.; 3], 0.), |(c, ramp)| {
                            let ray = view
                                .cur_cam
                                .filter(|_| layered)
                                .map(|cam| pixel_ray(&cam, x, y, w, h, d));
                            let f = fog_share(
                                self.fog_exp2,
                                ramp,
                                d,
                                self.fog_height,
                                self.fog_noise,
                                ray,
                                f64::from(view.time),
                            );
                            (c, f as f32)
                        });
                        let e = emission.get(i).copied().unwrap_or([0.; 3]);
                        for k in 0..3 {
                            color[k] = ((color[k] - e[k]).max(0.) * visibility as f32 + e[k])
                                * (1. - t)
                                + fog_rgb[k] * t;
                        }
                        if let Some(af) = &aerial_fog {
                            let u =
                                ((d - af.near_start) / (af.far_end - af.near_start)).clamp(0., 1.);
                            if u > 0. {
                                let optical = if af.density > 0. {
                                    (1. - (-u * af.density).exp()) / (1. - (-af.density).exp())
                                } else {
                                    u
                                };
                                let mid_u = ((af.mid_dist - af.near_start)
                                    / (af.far_end - af.near_start))
                                    .clamp(0.01, 0.99);
                                let (af_rgb, desat): ([f32; 3], f64) = if u <= mid_u {
                                    let k = (u / mid_u).clamp(0., 1.);
                                    (
                                        std::array::from_fn(|c| {
                                            af.near_color[c]
                                                + (af.mid_color[c] - af.near_color[c]) * k as f32
                                        }),
                                        af.desaturate_mid * k,
                                    )
                                } else {
                                    let k = ((u - mid_u) / (1.0 - mid_u)).clamp(0., 1.);
                                    (
                                        std::array::from_fn(|c| {
                                            af.mid_color[c]
                                                + (af.far_color[c] - af.mid_color[c]) * k as f32
                                        }),
                                        af.desaturate_mid
                                            + (af.desaturate_far - af.desaturate_mid) * k,
                                    )
                                };
                                let h_mod = if af.height_falloff > 0. {
                                    let ny = ((h as f64 - 1.0 - y as f64) / h.max(1) as f64)
                                        .clamp(0., 1.);
                                    (-ny * af.height_falloff).exp()
                                } else {
                                    1.0
                                };
                                let ft = (optical * h_mod).clamp(0., 1.) as f32;
                                let luma =
                                    0.2126 * color[0] + 0.7152 * color[1] + 0.0722 * color[2];
                                let ds = (desat * optical).clamp(0., 1.) as f32;
                                for c in 0..3 {
                                    let base_c = color[c] + (luma - color[c]) * ds;
                                    color[c] = (base_c - e[c]).max(0.) * (1. - ft)
                                        + e[c] * (1. - ft * 0.5)
                                        + af_rgb[c] * ft;
                                }
                            }
                        }
                    }
                });
            }
            if let Some(atmo) = self.atmosphere
                && let Some(cur_cam) = view.cur_cam
            {
                let started = std::time::Instant::now();
                atmosphere::apply_atmosphere_cpu(
                    hdr,
                    z,
                    emission,
                    w,
                    h,
                    &atmo,
                    &cur_cam,
                    view.time,
                    aerial_fog.as_ref(),
                );
                let us = started.elapsed().as_micros() as u64;
                self.atmosphere_us
                    .fetch_add(us, std::sync::atomic::Ordering::Relaxed);
            }
            if let Some(ol) = &self.outline {
                apply_outline(hdr, z, normals, mask_id, w, h, &view, ol);
            }
            let dof = self
                .dof
                .map(|(f, a)| (f, if view.aperture > 0. { view.aperture } else { a }));
            if self
                .lens
                .is_some_and(|l| l.dof_anamorphic < 0.999 || l.edge_blur > 0.0)
            {
                let l = self.lens.unwrap();
                apply_anamorphic_dof(hdr, z, w, h, dof, &view, l.dof_anamorphic, l.edge_blur);
            } else if let Some((f, aperture)) = dof
                && aperture > 0.
            {
                let src = hdr.clone();
                let focus = f.unwrap_or(view.focus);
                crate::parallel::rows(hdr, w, |y, row| {
                    for (x, pixel) in row.iter_mut().enumerate() {
                        let i = y * w + x;
                        let r = ((1. - focus * z[i] as f64).abs() * aperture)
                            .min(12.)
                            .round() as isize;
                        if r < 1 {
                            continue;
                        }
                        let mut sum = [0.; 3];
                        let mut count = 0;
                        for dy in -1..=1 {
                            for dx in -1..=1 {
                                let xx = x as isize + dx * r;
                                let yy = y as isize + dy * r;
                                if xx < 0 || yy < 0 || xx >= w as isize || yy >= h as isize {
                                    continue;
                                }
                                let j = yy as usize * w + xx as usize;
                                if z[j] > z[i] * 1.1 + 0.0001 {
                                    continue;
                                }
                                count += 1;
                                for k in 0..3 {
                                    sum[k] += src[j][k];
                                }
                            }
                        }
                        *pixel = sum.map(|c| c / count as f32);
                    }
                });
            }
            if let Some(mb) = self.lens.and_then(|l| l.motion_blur)
                && let (Some(cur_cam), Some(prev_cam)) = (view.cur_cam, view.prev_cam)
                && ((!cur_cam.ortho && !prev_cam.ortho) || mb.actor_scale > 0.0)
            {
                apply_motion_blur(
                    hdr,
                    z,
                    mask_id,
                    w,
                    h,
                    cur_cam,
                    prev_cam,
                    mb,
                    &view.actor_motions,
                );
            }
            if let Some(rb) = self.lens.and_then(|l| l.radial_blur) {
                apply_radial_blur(hdr, w, h, rb);
            }
            if self.pbr && (view.exposure - 1.0).abs() > 1e-9 {
                let exp = view.exposure as f32;
                let sky = self.background_source.takes_exposure();
                crate::parallel::rows(hdr, w, |y, row| {
                    for (x, pixel) in row.iter_mut().enumerate() {
                        if sky || z[y * w + x] > 0. {
                            *pixel = pixel.map(|v| v * exp);
                        }
                    }
                });
            }
            let tm_sky = self.background_source.scene_referred();
            if let Some(l) = self.lens
                && (l.anamorphic_streaks > 0.0 || l.anamorphic_ghosts > 0.0)
                && w >= 2
                && h >= 2
            {
                apply_anamorphic_streaks(
                    hdr,
                    z,
                    w,
                    h,
                    l.anamorphic_streaks,
                    l.anamorphic_ghosts,
                    tm_sky,
                    |halo| self.tone_color(halo),
                );
            }
            let halation = self.lens.map_or(0.0f32, |l| l.halation);
            let bloom = self.bloom.map(|(threshold, intensity, radius)| {
                let [threshold, intensity] = view.bloom_key.unwrap_or([threshold, intensity]);
                (threshold, intensity, radius)
            });
            let bloom_params = match bloom {
                Some((threshold, intensity, radius)) if intensity > 0. || halation > 0.0 => {
                    Some((threshold as f32, intensity as f32, radius))
                }
                _ if halation > 0.0 => Some((1.0f32, 0.0f32, 6usize)),
                _ => None,
            };
            if let Some((threshold, intensity, radius)) = bloom_params {
                let hal_tint = [1.0f32, 0.33, 0.12];
                bloom_core(hdr, w, h, threshold, radius, |i, raw_halo| {
                    let mut halo = [0.0f32; 3];
                    if intensity > 0.0 {
                        for k in 0..3 {
                            halo[k] += raw_halo[k] * intensity;
                        }
                    }
                    if halation > 0.0 {
                        for k in 0..3 {
                            halo[k] += hal_tint[k] * (raw_halo[k] - 0.35).max(0.0) * halation;
                        }
                    }
                    if z[i] > 0. || tm_sky {
                        halo
                    } else {
                        self.tone_color(halo)
                    }
                });
            }
            let cine_grade = self.lens.and_then(|l| l.grade);
            img.rgb.resize(w * h * 3, 0);
            crate::parallel::rows(&mut img.rgb, w * 3, |y, row| {
                for (x, dst) in row.as_chunks_mut::<3>().0.iter_mut().enumerate() {
                    let i = y * w + x;
                    let mut c = hdr[i];
                    // Backplates are already display-referred and their supplied RGB must round-trip.
                    if z[i] > 0. || tm_sky {
                        c = self.tone_color(c);
                    }
                    if let Some([lift, gamma, gain]) = self.balance {
                        for k in 0..3 {
                            c[k] = (c[k] + (lift[k] - 1.) * (1. - c[k]))
                                .max(0.)
                                .powf(1. / gamma[k])
                                * gain[k];
                        }
                    }
                    if let Some(g) = cine_grade {
                        apply_cine_grade(&mut c, &g);
                    }
                    if let Some([strength, radius, softness]) = self.vignette {
                        let dx = (2. * (x as f32 + 0.5) / w as f32) - 1.;
                        let dy = (2. * (y as f32 + 0.5) / h as f32) - 1.;
                        let t = ((0.5 * (dx * dx + dy * dy)).sqrt() - radius) / softness;
                        let t = t.clamp(0., 1.);
                        c = c.map(|v| v * (1. - strength * t * t * (3. - 2. * t)));
                    }
                    if let Some([strength, size]) = self.grain {
                        let mut h = (x as f32 / size) as u32
                            ^ ((y as f32 / size) as u32).wrapping_mul(0x85ebca6b)
                            ^ (view.frame as u32).wrapping_mul(0xc2b2ae35);
                        h ^= h >> 16;
                        h = h.wrapping_mul(0x7feb352d);
                        h ^= h >> 15;
                        h = h.wrapping_mul(0x846ca68b);
                        h ^= h >> 16;
                        let noise = (h as f32 / u32::MAX as f32 - 0.5) * strength;
                        c = c.map(|v| v + noise * v.max(0.).sqrt());
                    }
                    dst.copy_from_slice(&c.map(|v| crate::material::display(v as f64)));
                }
            });
            *hdr = Vec::new();
        }
        let distortion = self.lens.map_or(0.0f32, |l| l.distortion);
        if distortion.abs() > 1e-5 && w > 1 && h > 1 {
            apply_barrel_distortion(&mut img.rgb, w, h, distortion as f64);
        }
        if let Some(ca) = self.ca
            && ca > 0.
            && w > 1
            && h > 1
        {
            let src = img.rgb.clone();
            let sample = |fx: f64, fy: f64, ch: usize| -> u8 {
                let x = fx.clamp(0., (w - 1) as f64);
                let y = fy.clamp(0., (h - 1) as f64);
                let x0 = x.floor() as usize;
                let y0 = y.floor() as usize;
                let x1 = (x0 + 1).min(w - 1);
                let y1 = (y0 + 1).min(h - 1);
                let tx = x - x0 as f64;
                let ty = y - y0 as f64;
                let c00 = src[(y0 * w + x0) * 3 + ch] as f64;
                let c10 = src[(y0 * w + x1) * 3 + ch] as f64;
                let c01 = src[(y1 * w + x0) * 3 + ch] as f64;
                let c11 = src[(y1 * w + x1) * 3 + ch] as f64;
                let v =
                    (c00 * (1. - tx) + c10 * tx) * (1. - ty) + (c01 * (1. - tx) + c11 * tx) * ty;
                v.round().clamp(0., 255.) as u8
            };
            let cx = w as f64 * 0.5;
            let cy = h as f64 * 0.5;
            crate::parallel::rows(&mut img.rgb, w * 3, |y, row| {
                let dy = (y as f64 + 0.5 - cy) / cy;
                for (x, dst) in row.as_chunks_mut::<3>().0.iter_mut().enumerate() {
                    let dx = (x as f64 + 0.5 - cx) / cx;
                    let r2 = dx * dx + dy * dy;
                    let sx = dx * r2 * ca * 1.4;
                    let sy = dy * r2 * ca * 1.4;
                    dst[0] = sample(x as f64 - sx, y as f64 - sy, 0);
                    dst[2] = sample(x as f64 + sx, y as f64 + sy, 2);
                }
            });
        }
        if let Some(sharp) = self.sharpen
            && sharp > 0.
            && w > 2
            && h > 2
        {
            let src = img.rgb.clone();
            let gain = sharp as f32 * 0.85;
            let lum = |i: usize| -> f32 {
                0.2126 * src[i * 3] as f32
                    + 0.7152 * src[i * 3 + 1] as f32
                    + 0.0722 * src[i * 3 + 2] as f32
            };
            crate::parallel::rows(&mut img.rgb, w * 3, |y, row| {
                let ym = y.saturating_sub(1);
                let yp = (y + 1).min(h - 1);
                for (x, dst) in row.as_chunks_mut::<3>().0.iter_mut().enumerate() {
                    let xm = x.saturating_sub(1);
                    let xp = (x + 1).min(w - 1);
                    let lc = lum(y * w + x);
                    let n = [
                        lum(ym * w + x),
                        lum(yp * w + x),
                        lum(y * w + xm),
                        lum(y * w + xp),
                    ];
                    let avg = 0.25 * n.iter().sum::<f32>();
                    let lo = n.into_iter().fold(lc, f32::min);
                    let hi = n.into_iter().fold(lc, f32::max);
                    let delta = ((lc - avg) * gain)
                        .clamp(-28.0, 28.0)
                        .clamp(lo - lc, hi - lc);
                    for ch in 0..3 {
                        dst[ch] = (src[(y * w + x) * 3 + ch] as f32 + delta)
                            .round()
                            .clamp(0., 255.) as u8;
                    }
                }
            });
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum ContactLight {
    Off,
    Directional(V),
    Local(V),
}

pub struct FilmView {
    pub focus: f64,
    /// `View::aperture`: this view's DOF aperture, 0 = the film's `dof.aperture`.
    pub aperture: f64,
    /// `Lights::fog`: keyed `[start, end, density]` of the film fog.
    pub fog_key: Option<[f64; 3]>,
    /// `Lights::bloom`: keyed `[threshold, intensity]` of the bloom.
    pub bloom_key: Option<[f64; 2]>,
    /// `View::center_depth`: the depth where outlines keep their width.
    pub center_depth: f64,
    pub focal: f64,
    pub ortho: bool,
    pub key: V,
    pub contact_light: Option<ContactLight>,
    pub exposure: f64,
    pub frame: usize,
    pub time: f32,
    pub cur_cam: Option<CameraBasis>,
    pub prev_cam: Option<CameraBasis>,
    pub actor_motions: Vec<ActorMotionSpan>,
}

fn srgb_table() -> &'static [f32; 256] {
    static LUT: std::sync::OnceLock<[f32; 256]> = std::sync::OnceLock::new();
    LUT.get_or_init(|| std::array::from_fn(|i| crate::material::decode(i as f64 / 255.) as f32))
}

fn smoothstep(e0: f64, e1: f64, x: f64) -> f64 {
    let t = ((x - e0) / (e1 - e0)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn contact_factor(
    z: &[f32],
    w: usize,
    h: usize,
    x: usize,
    y: usize,
    depth: f64,
    normal: Option<V>,
    view: &FilmView,
) -> f64 {
    let light = view
        .contact_light
        .unwrap_or(ContactLight::Directional(view.key));
    if matches!(light, ContactLight::Off) {
        return 1.;
    }
    let scale = if view.ortho { 1. } else { depth };
    let cx = w as f64 * 0.5;
    let cy = h as f64 * 0.5;
    let px_w = scale / view.focal;
    let p_v = V(
        (x as f64 + 0.5 - cx) * px_w,
        (cy - y as f64 - 0.5) * px_w,
        -depth,
    );
    let (ray_dir, max_dist) = match light {
        ContactLight::Off => return 1.,
        ContactLight::Directional(d) => (d, 1e9),
        ContactLight::Local(lpos) => {
            let to_l = lpos - p_v;
            let dist_l = to_l.len();
            if dist_l <= 1e-4 {
                return 1.;
            }
            (to_l * (1. / dist_l), dist_l)
        }
    };
    let Some(n_raw) = normal else {
        let step = (8. * px_w).clamp(0.025, 0.22).min(max_dist * 0.9) / 6.;
        for i in 1..=6 {
            let t = step * i as f64;
            let q = p_v + ray_dir * t;
            let ray_depth = -q.2;
            if ray_depth <= 0.001 {
                break;
            }
            let f = if view.ortho {
                view.focal
            } else {
                view.focal / ray_depth
            };
            let sx = (cx + q.0 * f).floor() as isize;
            let sy = (cy - q.1 * f).floor() as isize;
            if sx < 0 || sy < 0 || sx >= w as isize || sy >= h as isize {
                break;
            }
            if sx as usize == x && sy as usize == y {
                continue;
            }
            let iz = z[sy as usize * w + sx as usize];
            if iz > 0. {
                let gap = ray_depth - 1. / iz as f64;
                if gap > step * 0.35 && gap < step * 3. {
                    return 0.72;
                }
            }
        }
        return 1.;
    };
    let n_v = if n_raw.len() > 1e-4 {
        n_raw.unit()
    } else {
        V(0., 0., 1.)
    };
    let ndl = smoothstep(0.08, 0.32, n_v.dot(ray_dir));
    if ndl <= 0. {
        return 1.;
    }
    let len_c = (8. * px_w).clamp(0.025, 0.22).min(max_dist * 0.9);
    if len_c <= 1e-4 {
        return 1.;
    }
    let step = len_c / 8.;
    let o_v = p_v + n_v * (step * 0.65).max(px_w * 1.5);
    let slope_bias = px_w * (1. - n_v.2.abs()) / n_v.2.abs().max(0.25);
    let min_gap = (step * 0.4).max(px_w * 1.2 + slope_bias * 0.75);
    let max_gap = (step * 4.).max(len_c * 0.6);
    for i in 1..=8 {
        let tc = step * i as f64;
        let q = o_v + ray_dir * tc;
        let ray_depth = -q.2;
        if ray_depth <= 0.001 {
            break;
        }
        let f = if view.ortho {
            view.focal
        } else {
            view.focal / ray_depth
        };
        let sx = (cx + q.0 * f).floor() as isize;
        let sy = (cy - q.1 * f).floor() as isize;
        if sx < 0 || sy < 0 || sx >= w as isize || sy >= h as isize {
            break;
        }
        if sx as usize == x && sy as usize == y {
            continue;
        }
        let iz = z[sy as usize * w + sx as usize];
        if iz > 0. {
            let gap = ray_depth - 1. / iz as f64;
            if gap > min_gap && gap < max_gap {
                return 1. - 0.28 * ndl * (1. - tc / (len_c * 1.15));
            }
        }
    }
    1.
}

#[cfg(test)]
fn contact_hit(
    z: &[f32],
    w: usize,
    h: usize,
    x: usize,
    y: usize,
    depth: f64,
    view: &FilmView,
) -> bool {
    contact_factor(z, w, h, x, y, depth, None, view) < 1.
}

fn hable_curve(x: f32) -> f32 {
    let a = 0.15;
    let b = 0.50;
    let c = 0.10;
    let d = 0.20;
    let e = 0.02;
    let f = 0.30;
    ((x * (a * x + c * b) + d * e) / (x * (a * x + b) + d * f)) - e / f
}

fn hable(rgb: [f32; 3]) -> [f32; 3] {
    let white = hable_curve(11.2);
    rgb.map(|v| {
        let x = (v * 1.9).clamp(0.0, 1e15);
        (hable_curve(x) / white).clamp(0.0, 1.0)
    })
}

fn smoothstep_f32(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn apply_cine_grade(c: &mut [f32; 3], g: &CineGradeConfig) {
    let l = (0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]).clamp(0.0, 1.0);
    if g.split_tone {
        let hi_t = smoothstep_f32(0.12, 0.70, l);
        let sh_t = (1.0 - smoothstep_f32(0.0, 0.38, l)) * g.shadow_strength;
        for k in 0..3 {
            let warm = 1.0 + (g.warm_highlights[k] - 1.0) * hi_t;
            c[k] *= warm;
            c[k] = c[k] * (1.0 - sh_t) + (c[k] * g.cool_shadows[k]) * sh_t;
        }
    }
    if g.black_lift > 0.0 {
        let tint = [0.9, 1.0, 1.2];
        for k in 0..3 {
            c[k] = c[k] * (1.0 - g.black_lift) + g.black_lift * tint[k];
        }
    }
    if g.contrast > 0.0 {
        for ch in c.iter_mut() {
            let v = ch.clamp(0.0, 1.0);
            let sc = v * v * (3.0 - 2.0 * v);
            *ch = *ch * (1.0 - g.contrast) + sc * g.contrast;
        }
    }
    if (g.saturation - 1.0).abs() > 1e-5 {
        let l2 = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
        for ch in c.iter_mut() {
            *ch = l2 + (*ch - l2) * g.saturation;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_anamorphic_dof(
    hdr: &mut [[f32; 3]],
    z: &[f32],
    w: usize,
    h: usize,
    dof: Option<(Option<f64>, f64)>,
    view: &FilmView,
    oval_x: f32,
    edge_blur: f32,
) {
    if w == 0 || h == 0 {
        return;
    }
    let src = hdr.to_vec();
    let max_rad = if edge_blur > 0.0 { 24.0 } else { 16.0 };
    let focus = dof.and_then(|(f, _)| f).unwrap_or(view.focus);
    const SAMPLES: usize = 32;
    const GOLDEN_ANGLE: f64 = 2.399_963_229_728_653_5;
    crate::parallel::rows(hdr, w, |y, row| {
        let ny = 2.0 * (y as f64 + 0.5) / h as f64 - 1.0;
        for (x, pixel) in row.iter_mut().enumerate() {
            let i = y * w + x;
            let nx = 2.0 * (x as f64 + 0.5) / w as f64 - 1.0;
            let r2_e = nx * nx + ny * ny * 0.26;
            let te = ((r2_e - 0.28) / (1.22 - 0.28)).clamp(0.0, 1.0);
            // Relative inverse depth: zero through the focus plane, one at infinity.
            // Only the extra edge softness is gated; intentional lens defocus remains.
            let far = smoothstep_f32(0., 1., 1. - focus as f32 * z[i].abs());
            let edge_coc = edge_blur as f64 * te * te * (3.0 - 2.0 * te) * f64::from(far);
            let d0 = if z[i] > 0.0 { 1.0 / z[i] as f64 } else { 1e6 };
            let dof_coc = if let Some((_, ap)) = dof
                && ap > 0.0
                && z[i] > 0.0
            {
                ((d0 - focus).abs() * ap * 8.0 / d0.max(0.1)).max(0.0)
            } else {
                0.0
            };
            let coc = (dof_coc + edge_coc).min(max_rad);
            if coc < 0.35 {
                continue;
            }
            let mut sum = src[i];
            let mut wt = 1.0f32;
            for k in 0..SAMPLES {
                let frac = ((k as f64 + 0.5) / SAMPLES as f64).sqrt();
                let ang = k as f64 * GOLDEN_ANGLE;
                let (sa, ca) = ang.sin_cos();
                let xx = (x as f64 + ca * oval_x as f64 * coc * frac).round() as isize;
                let yy = (y as f64 + sa * coc * frac).round() as isize;
                if xx < 0 || yy < 0 || xx >= w as isize || yy >= h as isize {
                    continue;
                }
                let j = yy as usize * w + xx as usize;
                let ds = if z[j] > 0.0 { 1.0 / z[j] as f64 } else { 1e6 };
                if ds < d0 - 0.1 {
                    continue;
                }
                for ch in 0..3 {
                    sum[ch] += src[j][ch];
                }
                wt += 1.0;
            }
            *pixel = sum.map(|v| v / wt);
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn apply_motion_blur(
    hdr: &mut [[f32; 3]],
    z: &[f32],
    mask_id: &[u16],
    w: usize,
    h: usize,
    cur: CameraBasis,
    prev: CameraBasis,
    mb: MotionBlurConfig,
    actor_motions: &[ActorMotionSpan],
) {
    if w == 0 || h == 0 {
        return;
    }
    let src = hdr.to_vec();
    let cx = w as f64 * 0.5;
    let cy = h as f64 * 0.5;
    let max_px = mb.max_px as f64;
    let samples = mb.samples.max(4);
    let actor_active = mb.actor_scale > 0.0;
    crate::parallel::rows(hdr, w, |y, row| {
        let sy = cy - (y as f64 + 0.5);
        for (x, pixel) in row.iter_mut().enumerate() {
            let i = y * w + x;
            let sx = x as f64 + 0.5 - cx;
            let iz = z[i].abs();
            let d0 = if iz > 0.0 { 1.0 / iz as f64 } else { 1.0 };
            let ray = if cur.ortho {
                cur.right * (sx / cur.focal) + cur.up * (sy / cur.focal) - cur.back * d0
            } else {
                (cur.right * (sx / cur.focal) + cur.up * (sy / cur.focal) - cur.back) * d0
            };
            let mut dp = ray
                + if iz > 0.0 {
                    cur.eye - prev.eye
                } else {
                    V::default()
                };
            if actor_active && iz > 0.0 && i < mask_id.len() {
                let mid = mask_id[i];
                if mid > 0 {
                    for span in actor_motions {
                        if mid >= span.id_lo && mid <= span.id_hi {
                            let s = mb.actor_scale as f64;
                            dp = dp
                                - V(
                                    span.world_delta[0] as f64 * s,
                                    span.world_delta[1] as f64 * s,
                                    span.world_delta[2] as f64 * s,
                                );
                            break;
                        }
                    }
                }
            }
            let px = dp.dot(prev.right);
            let py = dp.dot(prev.up);
            let pz = -dp.dot(prev.back);
            let (prev_sx, prev_sy) = if actor_active && prev.ortho {
                (cx + px * prev.focal, cy - py * prev.focal)
            } else {
                if pz <= if iz > 0.0 { 0.01 } else { 0.0 } {
                    continue;
                }
                (cx + px * prev.focal / pz, cy - py * prev.focal / pz)
            };
            let mut vx = ((x as f64 + 0.5) - prev_sx) * mb.shutter as f64;
            let mut vy = ((y as f64 + 0.5) - prev_sy) * mb.shutter as f64;
            let vlen = (vx * vx + vy * vy).sqrt();
            if vlen < 0.35 {
                continue;
            }
            if vlen > max_px {
                let scale = max_px / vlen;
                vx *= scale;
                vy *= scale;
            }
            let ign =
                (52.9829189_f64 * (0.06711056 * x as f64 + 0.00583715 * y as f64).fract()).fract();
            let mut acc = [0.0f32; 3];
            let mut ws = 0.0f32;
            for s in 0..samples {
                let t = (s as f64 + ign) / samples as f64 - 0.5;
                let sx2 = ((x as f64 + 0.5) + vx * t).floor() as isize;
                let sy2 = ((y as f64 + 0.5) + vy * t).floor() as isize;
                if sx2 < 0 || sy2 < 0 || sx2 >= w as isize || sy2 >= h as isize {
                    continue;
                }
                let j = sy2 as usize * w + sx2 as usize;
                let sz = z[j].abs();
                if sz > iz / 0.93 {
                    continue;
                }
                for ch in 0..3 {
                    acc[ch] += src[j][ch];
                }
                ws += 1.0;
            }
            if ws > 0.5 {
                *pixel = acc.map(|v| v / ws);
            }
        }
    });
}

fn apply_radial_blur(hdr: &mut [[f32; 3]], w: usize, h: usize, rb: RadialBlurConfig) {
    if w == 0 || h == 0 {
        return;
    }
    let src = hdr.to_vec();
    let wf = w as f32;
    let hf = h as f32;
    let aspect = wf / h.max(1) as f32;
    let max_dim = w.max(h) as f32;
    let samples = rb.samples.clamp(4, 32);
    let inv_samples = 1.0 / samples as f32;
    let denom = (1.0 - rb.inner_radius.min(0.95)).max(0.05);
    crate::parallel::rows(hdr, w, |y, row| {
        let y_top_f = y as f32;
        let v = (y_top_f + 0.5) / hf;
        let dv = rb.center[1] - v;
        for (x, pixel) in row.iter_mut().enumerate() {
            let x_f = x as f32;
            let u = (x_f + 0.5) / wf;
            let du = rb.center[0] - u;
            let dua = du * aspect;
            let dist = (dua * dua + dv * dv).sqrt();
            let eff = if dist <= rb.inner_radius {
                0.0
            } else {
                ((dist - rb.inner_radius) / denom).min(1.5)
            };
            let span = rb.strength * eff;
            if span * max_dim < 0.35 {
                continue;
            }
            let ign = (52.982_918_f32 * (0.06711056_f32 * x_f + 0.00583715_f32 * y_top_f).fract())
                .fract();
            let mut acc = [0.0f32; 3];
            for s in 0..samples {
                let t = (s as f32 + ign) * inv_samples;
                let su = (u + du * span * t).clamp(0.0, 1.0 - 1e-6);
                let sv = (v + dv * span * t).clamp(0.0, 1.0 - 1e-6);
                let sx = ((su * wf).floor() as isize).clamp(0, w as isize - 1) as usize;
                let sy = ((sv * hf).floor() as isize).clamp(0, h as isize - 1) as usize;
                let c = src[sy * w + sx];
                acc[0] += c[0];
                acc[1] += c[1];
                acc[2] += c[2];
            }
            *pixel = acc.map(|c| c * inv_samples);
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn apply_anamorphic_streaks(
    hdr: &mut [[f32; 3]],
    z: &[f32],
    w: usize,
    h: usize,
    streaks: f32,
    ghosts: f32,
    tonemap_sky: bool,
    tone_sky: impl Fn([f32; 3]) -> [f32; 3] + Sync,
) {
    let hw = w.div_ceil(2).max(1);
    let hh = h.div_ceil(2).max(1);
    let mut hi = vec![[0.0f32; 3]; hw * hh];
    crate::parallel::rows(&mut hi, hw, |y, row| {
        for (x, p) in row.iter_mut().enumerate() {
            let mut sum = [0.0f32; 3];
            let mut cnt = 0.0f32;
            for sy in 2 * y..(2 * y + 2).min(h) {
                for sx in 2 * x..(2 * x + 2).min(w) {
                    let c = hdr[sy * w + sx];
                    let clamped = c.map(|v| v.clamp(0.0, 14.0));
                    let peak = clamped[0].max(clamped[1]).max(clamped[2]);
                    let gain = (1.0 - 1.6 / peak.max(1e-12)).max(0.0);
                    for k in 0..3 {
                        sum[k] += clamped[k] * gain;
                    }
                    cnt += 1.0;
                }
            }
            *p = sum.map(|v| v / cnt.max(1.0));
        }
    });
    let mut streak_buf = hi.clone();
    if streaks > 0.0 {
        let mut tmp = vec![[0.0f32; 3]; hw * hh];
        for step in [1usize, 3, 9, 27] {
            crate::parallel::rows(&mut tmp, hw, |y, row| {
                let row_off = y * hw;
                for (x, p) in row.iter_mut().enumerate() {
                    let xl = x.saturating_sub(step);
                    let xr = (x + step).min(hw - 1);
                    let xl2 = x.saturating_sub(step * 2);
                    let xr2 = (x + step * 2).min(hw - 1);
                    for k in 0..3 {
                        p[k] = 0.12 * streak_buf[row_off + xl2][k]
                            + 0.22 * streak_buf[row_off + xl][k]
                            + 0.32 * streak_buf[row_off + x][k]
                            + 0.22 * streak_buf[row_off + xr][k]
                            + 0.12 * streak_buf[row_off + xr2][k];
                    }
                }
            });
            std::mem::swap(&mut streak_buf, &mut tmp);
        }
    }
    let sample_hi = |buf: &[[f32; 3]], fx: f32, fy: f32| -> [f32; 3] {
        let x = fx.clamp(0.0, (hw - 1) as f32);
        let y = fy.clamp(0.0, (hh - 1) as f32);
        let x0 = x.floor() as usize;
        let y0 = y.floor() as usize;
        let x1 = (x0 + 1).min(hw - 1);
        let y1 = (y0 + 1).min(hh - 1);
        let tx = x - x0 as f32;
        let ty = y - y0 as f32;
        std::array::from_fn(|k| {
            let a = buf[y0 * hw + x0][k] * (1.0 - tx) + buf[y0 * hw + x1][k] * tx;
            let b = buf[y1 * hw + x0][k] * (1.0 - tx) + buf[y1 * hw + x1][k] * tx;
            a * (1.0 - ty) + b * ty
        })
    };
    let streak_tint = [0.86f32, 0.94, 1.12];
    let g_tint1 = [0.68f32, 0.92, 1.18];
    let g_tint2 = [1.15f32, 0.84, 0.66];
    crate::parallel::rows(hdr, w, |y, row| {
        let fy = (y as f32 + 0.5) * 0.5 - 0.5;
        let ny = (y as f32 + 0.5) / h as f32 - 0.5;
        for (x, pixel) in row.iter_mut().enumerate() {
            let fx = (x as f32 + 0.5) * 0.5 - 0.5;
            let nx = (x as f32 + 0.5) / w as f32 - 0.5;
            let mut add = [0.0f32; 3];
            if streaks > 0.0 {
                let s = sample_hi(&streak_buf, fx, fy);
                for k in 0..3 {
                    add[k] += s[k] * streak_tint[k] * streaks;
                }
            }
            if ghosts > 0.0 {
                let r2 = nx * nx + ny * ny;
                let vig = (1.0 - r2 * 2.2).clamp(0.0, 1.0);
                let g1x = (0.5 - nx * 0.65) * hw as f32 - 0.5;
                let g1y = (0.5 - ny * 0.65) * hh as f32 - 0.5;
                let g2x = (0.5 - nx * 1.25) * hw as f32 - 0.5;
                let g2y = (0.5 - ny * 1.25) * hh as f32 - 0.5;
                let s1 = sample_hi(&hi, g1x, g1y);
                let s2 = sample_hi(&hi, g2x, g2y);
                for k in 0..3 {
                    add[k] += (s1[k] * g_tint1[k] + s2[k] * g_tint2[k] * 0.7) * vig * ghosts;
                }
            }
            let i = y * w + x;
            let fin = if z[i] > 0.0 || tonemap_sky {
                add
            } else {
                tone_sky(add)
            };
            for k in 0..3 {
                pixel[k] += fin[k];
            }
        }
    });
}

// Same bounded Catmull-Rom reconstruction as gpu/reconstruct.glsl.
fn cubic_axis([a, b, c, d]: [f64; 4], t: f64) -> f64 {
    let v =
        b + 0.5 * t * ((c - a) + t * ((2. * a - 5. * b + 4. * c - d) + t * (3. * (b - c) + d - a)));
    v.clamp(b.min(c), b.max(c))
}

fn apply_barrel_distortion(rgb: &mut [u8], w: usize, h: usize, k: f64) {
    let src = rgb.to_vec();
    let cx = w as f64 * 0.5;
    let cy = h as f64 * 0.5;
    // k > 0 samples outward: dividing by the corner scale (r2 = 1.26) keeps every sample in the
    // frame, so clamped edge pixels never smear into a band (k <= 0 already samples inward)
    let fit = 1.0 + k.max(0.0) * 1.26;
    crate::parallel::rows(rgb, w * 3, |y, row| {
        let dy = (y as f64 + 0.5 - cy) / cy;
        for (x, dst) in row.as_chunks_mut::<3>().0.iter_mut().enumerate() {
            let dx = (x as f64 + 0.5 - cx) / cx;
            let r2 = dx * dx + dy * dy * 0.26;
            let scale = (1.0 + k * r2) / fit;
            let fx = (cx + dx * scale * cx - 0.5).clamp(0.0, (w - 1) as f64);
            let fy = (cy + dy * scale * cy - 0.5).clamp(0.0, (h - 1) as f64);
            let x0 = fx.floor() as usize;
            let y0 = fy.floor() as usize;
            let xs = [
                x0.saturating_sub(1),
                x0,
                (x0 + 1).min(w - 1),
                (x0 + 2).min(w - 1),
            ];
            let ys = [
                y0.saturating_sub(1),
                y0,
                (y0 + 1).min(h - 1),
                (y0 + 2).min(h - 1),
            ];
            let tx = fx - x0 as f64;
            let ty = fy - y0 as f64;
            for ch in 0..3 {
                let rows =
                    ys.map(|iy| cubic_axis(xs.map(|ix| src[(iy * w + ix) * 3 + ch] as f64), tx));
                dst[ch] = cubic_axis(rows, ty).round() as u8;
            }
        }
    });
}

fn agx(rgb: [f32; 3]) -> [f32; 3] {
    // AgX's inset primaries and log range compress bright colors toward neutral.
    let dot = |row: [f32; 3], c: [f32; 3]| row[0] * c[0] + row[1] * c[1] + row[2] * c[2];
    let inset = [
        [0.84248, 0.07843, 0.07922],
        [0.04233, 0.87847, 0.07917],
        [0.04238, 0.07843, 0.87914],
    ];
    let outset = [
        [1.19688, -0.09802, -0.09903],
        [-0.05290, 1.15190, -0.09896],
        [-0.05297, -0.09804, 1.15107],
    ];
    let sigmoid = inset.map(|row| {
        let x = ((dot(row, rgb).max(1e-10).log2() + 12.47393) / 16.5).clamp(0., 1.);
        let x2 = x * x;
        let x4 = x2 * x2;
        15.5 * x4 * x2 - 40.14 * x4 * x + 31.96 * x4 - 6.868 * x2 * x + 0.4298 * x2 + 0.1191 * x
            - 0.00232
    });
    outset.map(|row| dot(row, sigmoid).max(0.).powf(2.2))
}

/// Read-only tonemap evaluation matching `src/gpu/tone.glsl` for parity tests.
#[allow(dead_code)]
pub(crate) fn eval_tonemap_sample(mode: ToneMode, cine_shoulder: bool, rgb: [f32; 3]) -> [f32; 3] {
    match mode {
        ToneMode::Agx => agx(rgb),
        ToneMode::Hable => hable(rgb),
        ToneMode::Aces => {
            let v = rgb.map(|c| c.clamp(0., 1e15));
            let pc =
                v.map(|c| (c * (2.51 * c + 0.03) / (c * (2.43 * c + 0.59) + 0.14)).clamp(0., 1.));
            if !cine_shoulder {
                return pc;
            }
            let m = v[0].max(v[1]).max(v[2]);
            let tm = (m * (2.51 * m + 0.03) / (m * (2.43 * m + 0.59) + 0.14)).clamp(0., 1.);
            let ratio = tm / m.max(1e-6);
            let hp = v.map(|c| c * ratio);
            let w = smoothstep_f32(0.5, 0.85, tm) * (1.0 - smoothstep_f32(0.93, 1.0, tm));
            let mix_t = 0.45 * w;
            std::array::from_fn(|k| (pc[k] + (hp[k] - pc[k]) * mix_t).clamp(0., 1.))
        }
    }
}

fn vnoise2(x: f64, y: f64, seed: u32) -> f64 {
    let hash2 = |ix: i32, iy: i32| -> f64 {
        let mut v = (ix as u32).wrapping_mul(0x9e3779b1)
            ^ (iy as u32).wrapping_mul(0x85ebca6b)
            ^ seed.wrapping_mul(0xc2b2ae35);
        v ^= v >> 16;
        v = v.wrapping_mul(0x7feb352d);
        v ^= v >> 15;
        v as f64 / u32::MAX as f64
    };
    let ix = x.floor() as i32;
    let iy = y.floor() as i32;
    let fx = x - ix as f64;
    let fy = y - iy as f64;
    let ux = fx * fx * (3.0 - 2.0 * fx);
    let uy = fy * fy * (3.0 - 2.0 * fy);
    let a = hash2(ix, iy) * (1.0 - ux) + hash2(ix + 1, iy) * ux;
    let b = hash2(ix, iy + 1) * (1.0 - ux) + hash2(ix + 1, iy + 1) * ux;
    a * (1.0 - uy) + b * uy
}

#[allow(clippy::too_many_arguments)]
fn apply_outline(
    hdr: &mut [[f32; 3]],
    z: &[f32],
    normals: &[[i8; 3]],
    mask_id: &[u16],
    w: usize,
    h: usize,
    view: &FilmView,
    ol: &OutlineConfig,
) {
    if hdr.len() != w * h || z.len() != w * h || w < 2 || h < 2 || ol.opacity <= 0.0 {
        return;
    }
    let has_n = normals.len() == w * h;
    let has_m = mask_id.len() == w * h;
    let source = hdr.to_vec();
    let d = std::f64::consts::FRAC_1_SQRT_2;
    let dirs = [
        (1.0_f64, 0.0_f64),
        (-1.0, 0.0),
        (0.0, 1.0),
        (0.0, -1.0),
        (d, d),
        (-d, d),
        (d, -d),
        (-d, -d),
    ];
    let n_at = |idx: usize| -> [f64; 3] {
        let r = normals[idx];
        let v = [
            r[0] as f64 / 127.0,
            r[1] as f64 / 127.0,
            r[2] as f64 / 127.0,
        ];
        let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-6);
        [v[0] / len, v[1] / len, v[2] / len]
    };

    crate::parallel::rows(hdr, w, |y, row| {
        for (x, pixel) in row.iter_mut().enumerate() {
            let i = y * w + x;
            let zc = z[i].abs();
            let mc = if has_m { mask_id[i] } else { 0 };
            let mut light = if zc > 0.0 {
                source[i].iter().copied().fold(0.0_f32, f32::max)
            } else {
                0.0
            };
            let nc = if zc > 0.0 && has_n {
                n_at(i)
            } else {
                [0.0, 0.0, 1.0]
            };

            let mut eff_w = ol.width_px;
            if zc > 0.0 {
                let dist_scale = (view.center_depth * zc as f64)
                    .powf(ol.distance_falloff)
                    .clamp(0.45, 1.55);
                eff_w *= dist_scale;
                if has_n && ol.light_taper > 0.0 {
                    let nl = nc[0] * view.key.0 + nc[1] * view.key.1 + nc[2] * view.key.2;
                    eff_w *= (1.0 + ol.light_taper * (-nl)).clamp(0.4, 1.8);
                }
            }
            if ol.ink_noise > 0.0 {
                let n = vnoise2(x as f64 * 0.22, y as f64 * 0.22, 17) - 0.5;
                eff_w = (eff_w * (1.0 + n * ol.ink_noise * 1.1)).max(0.4);
            }

            let step = eff_w.clamp(0.5, 10.0);
            let mut max_edge = 0.0_f64;
            let mut stroke_dir = (0.0_f64, 1.0_f64);
            // Pixel whose surface owns the strongest edge; curvature edges stay on the centre.
            let mut owner = i;

            if zc > 0.0 && has_n && ol.curvature_strength > 0.0 {
                let mut curv = 0.0;
                let mut cnt = 0usize;
                for &(dx, dy) in &[(1isize, 0isize), (-1, 0), (0, 1), (0, -1)] {
                    let nx = x as isize + dx;
                    let ny = y as isize + dy;
                    if nx >= 0 && ny >= 0 && nx < w as isize && ny < h as isize {
                        let j = ny as usize * w + nx as usize;
                        if z[j].abs() > 0.0 && (!has_m || mask_id[j] == mc) {
                            let nn = n_at(j);
                            let dot =
                                (nc[0] * nn[0] + nc[1] * nn[1] + nc[2] * nn[2]).clamp(-1.0, 1.0);
                            curv += 1.0 - dot;
                            cnt += 1;
                        }
                    }
                }
                if cnt > 0 {
                    let c_edge =
                        ((curv / cnt as f64 - 0.12) * ol.curvature_strength * 3.0).clamp(0.0, 1.0);
                    if c_edge > max_edge {
                        max_edge = c_edge;
                    }
                }
            }

            for &(dx, dy) in &dirs {
                let sx = (x as f64 + dx * step).round() as isize;
                let sy = (y as f64 + dy * step).round() as isize;
                if sx < 0 || sy < 0 || sx >= w as isize || sy >= h as isize {
                    continue;
                }
                let j = sy as usize * w + sx as usize;
                let zn = z[j].abs();
                if zn > 0.0 {
                    light = light.max(source[j].iter().copied().fold(0.0_f32, f32::max));
                }
                let mut e = 0.0_f64;
                if zc > 0.0 {
                    if zn <= 0.0 || (has_m && mask_id[j] != mc) {
                        e = 1.0;
                    } else {
                        let dc = 1.0 / zc as f64;
                        let dn = 1.0 / zn as f64;
                        let graz = 1.0 + 3.0 * (1.0 - nc[2].abs());
                        let dz = (dc - dn).abs() / (dc.min(dn) * ol.depth_threshold * graz);
                        if dz > 1.0 {
                            e = (dz - 1.0).clamp(0.0, 1.0);
                        }
                        if has_n {
                            let nn = n_at(j);
                            let nd = 1.0 - (nc[0] * nn[0] + nc[1] * nn[1] + nc[2] * nn[2]);
                            if nd > ol.normal_threshold {
                                e = e.max(
                                    ((nd - ol.normal_threshold)
                                        / (1.0 - ol.normal_threshold).max(0.05)
                                        * 2.2)
                                        .clamp(0.0, 1.0),
                                );
                            }
                        }
                    }
                } else if zn > 0.0 && eff_w >= 1.2 {
                    e = ((eff_w - 0.8) * 0.45).clamp(0.0, 0.85);
                }
                if e > max_edge {
                    max_edge = e;
                    stroke_dir = (-dy, dx);
                    // z is inverse depth: the larger value is the nearer surface.
                    owner = if zn > zc { j } else { i };
                }
            }

            if max_edge <= 1e-4 {
                continue;
            }
            let mut alpha = max_edge * ol.opacity;
            if ol.dry_brush > 0.0 {
                let tc = x as f64 * stroke_dir.0 + y as f64 * stroke_dir.1;
                let nc_p = x as f64 * -stroke_dir.1 + y as f64 * stroke_dir.0;
                let bristle = vnoise2(tc * 0.14, nc_p * 1.15, 73);
                let cut = ol.dry_brush * 0.72;
                let brush = ((bristle - cut * 0.5) / (1.0 - cut * 0.5).max(0.1)).clamp(0.0, 1.0);
                alpha *= (1.0 - ol.dry_brush) + ol.dry_brush * brush;
            }
            if ol.ink && zc > 0.0 {
                let fade = (view.center_depth * zc as f64 * 1.2).clamp(0.45, 1.0);
                alpha *= fade;
            }
            let a = alpha.clamp(0.0, 1.0) as f32;
            let line = match ol.color {
                OutlineColor::Fixed(c) => c,
                OutlineColor::Auto => source[owner].map(|v| v * AUTO_OUTLINE_SHADE),
            };
            for c in 0..3 {
                pixel[c] = pixel[c] * (1.0 - a) + line[c] * a * (light * 16.0).min(1.0);
            }
        }
    });
}

#[cfg(test)]
fn bloom(
    hdr: &mut [[f32; 3]],
    w: usize,
    h: usize,
    threshold: f32,
    intensity: f32,
    radius: usize,
    composite: impl Fn(usize, [f32; 3]) -> [f32; 3] + Sync,
) {
    bloom_core(hdr, w, h, threshold, radius, |i, raw| {
        composite(i, raw.map(|v| v * intensity))
    });
}

fn bloom_core(
    hdr: &mut [[f32; 3]],
    w: usize,
    h: usize,
    threshold: f32,
    radius: usize,
    composite: impl Fn(usize, [f32; 3]) -> [f32; 3] + Sync,
) {
    let mut levels: Vec<(usize, usize, Vec<[f32; 3]>)> = Vec::new();
    let max_levels = (1 + radius.ilog2() as usize).min(4);
    for level in 0..max_levels {
        let (sw, sh, src) = levels
            .last()
            .map_or((w, h, &*hdr), |(w, h, p)| (*w, *h, p.as_slice()));
        let (dw, dh) = (sw.div_ceil(2), sh.div_ceil(2));
        let mut down = vec![[0.; 3]; dw * dh];
        crate::parallel::rows(&mut down, dw, |y, row| {
            for (x, p) in row.iter_mut().enumerate() {
                let mut sum = [0.; 3];
                for sy in 2 * y..(2 * y + 2).min(sh) {
                    for sx in 2 * x..(2 * x + 2).min(sw) {
                        let c = src[sy * sw + sx];
                        let gain = if level == 0 {
                            let peak = c[0].max(c[1]).max(c[2]);
                            (1. - threshold / peak.max(1e-12)).max(0.)
                        } else {
                            1.
                        };
                        for k in 0..3 {
                            sum[k] += c[k] * gain;
                        }
                    }
                }
                let n = (2.min(sh - 2 * y) * 2.min(sw - 2 * x)) as f32;
                *p = sum.map(|v| v / n);
            }
        });
        let stride = (radius >> max_levels).max(1);
        let mut tmp = vec![[0.; 3]; dw * dh];
        crate::parallel::rows(&mut tmp, dw, |y, row| {
            for (x, p) in row.iter_mut().enumerate() {
                let index = y * dw;
                *p = std::array::from_fn(|k| {
                    0.25 * (down[index + x.saturating_sub(stride)][k]
                        + 2. * down[index + x][k]
                        + down[index + (x + stride).min(dw - 1)][k])
                });
            }
        });
        crate::parallel::rows(&mut down, dw, |y, row| {
            for (x, p) in row.iter_mut().enumerate() {
                *p = std::array::from_fn(|k| {
                    0.25 * (tmp[y.saturating_sub(stride) * dw + x][k]
                        + 2. * tmp[y * dw + x][k]
                        + tmp[(y + stride).min(dh - 1) * dw + x][k])
                });
            }
        });
        levels.push((dw, dh, down));
        if dw == 1 && dh == 1 {
            break;
        }
    }
    let gain = 1.0 / levels.len() as f32;
    while let Some((sw, sh, src)) = levels.pop() {
        let final_level = levels.is_empty();
        let (dw, dh, dst, factor) = match levels.last_mut() {
            Some((w, h, p)) => (*w, *h, p.as_mut_slice(), 1.),
            None => (w, h, &mut *hdr, gain),
        };
        crate::parallel::rows(dst, dw, |y, row| {
            let sy = ((y as f32 + 0.5) * sh as f32 / dh as f32 - 0.5).clamp(0., (sh - 1) as f32);
            let top = sy as usize;
            let bottom = (top + 1).min(sh - 1);
            let ty = sy - top as f32;
            for (x, p) in row.iter_mut().enumerate() {
                let sx =
                    ((x as f32 + 0.5) * sw as f32 / dw as f32 - 0.5).clamp(0., (sw - 1) as f32);
                let left = sx as usize;
                let right = (left + 1).min(sw - 1);
                let tx = sx - left as f32;
                let halo = std::array::from_fn(|k| {
                    let a = src[top * sw + left][k] * (1. - tx) + src[top * sw + right][k] * tx;
                    let b =
                        src[bottom * sw + left][k] * (1. - tx) + src[bottom * sw + right][k] * tx;
                    factor * (a * (1. - ty) + b * ty)
                });
                let halo = if final_level {
                    composite(y * dw + x, halo)
                } else {
                    halo
                };
                for k in 0..3 {
                    p[k] += halo[k];
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outline_color_accepts_auto_and_rejects_other_strings() {
        let film = |o: &str| {
            Film::new(
                &parse(format!(r#"{{"outline":{o}}}"#).as_bytes()).unwrap(),
                8,
                8,
            )
        };
        assert!(matches!(
            film(r#"{"color":"auto"}"#).unwrap().outline.unwrap().color,
            OutlineColor::Auto
        ));
        assert!(film(r#"{"color":"bogus"}"#).is_err());
    }
    #[test]
    fn auto_outline_takes_the_nearer_part_colour_and_fixed_keeps_its_colour() {
        // Red part (mask 1) left, nearer (inverse depth 0.5); blue part (mask 2) right, farther.
        let (w, h) = (8, 4);
        let red = [1.0, 0.0, 0.0];
        let blue = [0.0, 0.0, 1.0];
        let left = |i: usize| i % w < w / 2;
        let rgb: Vec<[f32; 3]> = (0..w * h)
            .map(|i| if left(i) { red } else { blue })
            .collect();
        let z: Vec<f32> = (0..w * h)
            .map(|i| if left(i) { 0.5 } else { 0.25 })
            .collect();
        let mask: Vec<u16> = (0..w * h).map(|i| if left(i) { 1 } else { 2 }).collect();
        let draw = |color: &str| {
            let j = format!(
                r#"{{"outline":{{"color":{color},"width_px":1.0,"distance_falloff":0.0,"opacity":1.0}}}}"#
            );
            let f = Film::new(&parse(j.as_bytes()).unwrap(), w, h).unwrap();
            let mut hdr = rgb.clone();
            apply_outline(
                &mut hdr,
                &z,
                &[],
                &mask,
                w,
                h,
                &view(0),
                f.outline.as_ref().unwrap(),
            );
            hdr
        };
        let close = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-5);
        let row = w; // second row, away from the image border
        let (red_edge, blue_edge) = (row + w / 2 - 1, row + w / 2);

        let auto = draw(r#""auto""#);
        let dark_red = red.map(|v| v * AUTO_OUTLINE_SHADE);
        assert!(close(auto[red_edge], dark_red), "{:?}", auto[red_edge]);
        assert!(close(auto[blue_edge], dark_red), "{:?}", auto[blue_edge]);
        assert!(close(auto[row], red), "interior must stay unlined");

        let fixed = draw("[0, 255, 0]");
        assert!(
            close(fixed[red_edge], [0.0, 1.0, 0.0]),
            "{:?}",
            fixed[red_edge]
        );
        assert!(
            close(fixed[blue_edge], [0.0, 1.0, 0.0]),
            "{:?}",
            fixed[blue_edge]
        );
    }
    fn view(frame: usize) -> FilmView {
        FilmView {
            focus: 1.,
            aperture: 0.,
            fog_key: None,
            bloom_key: None,
            center_depth: 1.,
            focal: 80.,
            ortho: false,
            key: V(1., 0., 0.),
            contact_light: None,
            exposure: 1.,
            frame,
            time: 0.0,
            cur_cam: None,
            prev_cam: None,
            actor_motions: Vec::new(),
        }
    }
    fn process(options: &str, rgb: Vec<[f32; 3]>, w: usize, z: &[f32], frame: usize) -> Vec<u8> {
        let h = rgb.len() / w;
        let mut im = Image::new(w, h);
        let f = Film::new(&parse(options.as_bytes()).unwrap(), w, h).unwrap();
        let mut hdr = rgb;
        f.post(&mut im, &mut hdr, z, &[], &[], &[], view(frame));
        im.rgb
    }
    #[test]
    fn hdr_bloom_uses_scene_threshold_and_wide_colored_halo() {
        let (w, h) = (65, 63);
        let mut hdr = vec![[1.; 3]; w * h];
        let i = (h / 2) * w + w / 2;
        let mut white = hdr.clone();
        bloom(&mut white, w, h, 1.5, 1., 12, |_, c| c);
        assert_eq!(white, hdr);
        hdr[i] = [16., 0., 0.];
        bloom(&mut hdr, w, h, 1.5, 1., 12, |_, c| c);
        assert!(hdr[i][0] > 16. && hdr[i + 6][0] > 1. && hdr[i + 12][0] > 1.);
        assert_eq!(hdr[i + 12][1..], [1., 1.]);
    }
    #[test]
    fn agx_rolls_off_hdr_and_desaturates_bright_red() {
        let radiance = vec![
            [0.; 3],
            [0.18; 3],
            [1.; 3],
            [2.; 3],
            [8., 0., 0.],
            [64., 0., 0.],
        ];
        let z = [1.; 6];
        let agx = process(r#"{"tonemap_mode":"agx"}"#, radiance.clone(), 6, &z, 0);
        let hable = process(r#"{"tonemap_mode":"hable"}"#, radiance.clone(), 6, &z, 0);
        let aces = process(r#"{"tonemap_mode":"aces"}"#, radiance, 6, &z, 0);
        assert_eq!(agx[0], 0);
        assert!(agx[3] > agx[0] && agx[6] > agx[3] && agx[9] > agx[6]);
        assert!(agx[16] > agx[13] && agx[17] > agx[14]);
        assert_ne!(agx, aces);
        assert_eq!(hable[0], 0);
        assert!(hable[3] > hable[0] && hable[6] > hable[3]);
        assert_ne!(hable, aces);
    }

    #[test]
    fn eval_tonemap_sample_matches_gpu_tone_glsl() {
        let glsl = include_str!("gpu/tone.glsl");
        for needle in [
            "0.84248, 0.04233, 0.04238",
            "0.07843, 0.87847, 0.07843",
            "0.07922, 0.07917, 0.87914",
            "1.19688, -0.05290, -0.05297",
            "12.47393",
            "16.5",
            "15.5 * v4 * v2 - 40.14 * v4 * v + 31.96 * v4 - 6.868 * v2 * v + 0.4298 * v2 + 0.1191 * v - 0.00232",
            "hable_tm(11.2)",
            "rgb * 1.9",
            "2.51 * v + 0.03",
            "2.43 * v + 0.59",
            "smoothstep(0.5, 0.85, tm) * (1.0 - smoothstep(0.93, 1.0, tm))",
            "0.45 * w",
        ] {
            assert!(glsl.contains(needle), "tone.glsl missing {needle}");
        }

        let samples: [[f32; 3]; 10] = [
            [0.0, 0.0, 0.0],
            [0.18, 0.18, 0.18],
            [1.0, 1.0, 1.0],
            [4.0, 4.0, 4.0],
            [16.0, 16.0, 16.0],
            [0.0, 0.18, 1.0],
            [4.0, 0.5, 0.0],
            [16.0, 1.0, 0.25],
            [0.18, 1.0, 4.0],
            [1.0, 16.0, 0.18],
        ];
        // Verify GPU GLSL mirror matches CPU eval_tonemap_sample within 1e-5.
        let dot = |r: [f32; 3], c: [f32; 3]| r[0] * c[0] + r[1] * c[1] + r[2] * c[2];
        let inset = [
            [0.84248_f32, 0.07843, 0.07922],
            [0.04233, 0.87847, 0.07917],
            [0.04238, 0.07843, 0.87914],
        ];
        let outset = [
            [1.19688_f32, -0.09802, -0.09903],
            [-0.05290, 1.15190, -0.09896],
            [-0.05297, -0.09804, 1.15107],
        ];
        let glsl_agx = |rgb: [f32; 3]| -> [f32; 3] {
            let sig = inset.map(|row| {
                let v = ((dot(row, rgb).max(1e-10).log2() + 12.47393) / 16.5).clamp(0.0, 1.0);
                let v2 = v * v;
                let v4 = v2 * v2;
                15.5 * v4 * v2 - 40.14 * v4 * v + 31.96 * v4 - 6.868 * v2 * v
                    + 0.4298 * v2
                    + 0.1191 * v
                    - 0.00232
            });
            outset.map(|row| dot(row, sig).max(0.0).powf(2.2))
        };
        let glsl_hable = |x: f32| {
            ((x * (0.15 * x + 0.05) + 0.004) / (x * (0.15 * x + 0.50) + 0.06)) - 0.02 / 0.30
        };
        for rgb in samples {
            let a_cpu = eval_tonemap_sample(ToneMode::Agx, false, rgb);
            let a_gpu = glsl_agx(rgb);
            let h_cpu = eval_tonemap_sample(ToneMode::Hable, false, rgb);
            let w = glsl_hable(11.2);
            let h_gpu = rgb.map(|c| (glsl_hable((c * 1.9).clamp(0.0, 1e15)) / w).clamp(0.0, 1.0));
            let c_cpu = eval_tonemap_sample(ToneMode::Aces, false, rgb);
            let c_sh = eval_tonemap_sample(ToneMode::Aces, true, rgb);
            for k in 0..3 {
                assert!(
                    (a_cpu[k] - a_gpu[k]).abs() <= 1e-5,
                    "agx mismatch {rgb:?}[{k}]: {a_cpu:?} vs {a_gpu:?}"
                );
                assert!(
                    (h_cpu[k] - h_gpu[k]).abs() <= 1e-5,
                    "hable mismatch {rgb:?}[{k}]: {h_cpu:?} vs {h_gpu:?}"
                );
                assert!((0.0..=1.0).contains(&c_cpu[k]) && (0.0..=1.0).contains(&c_sh[k]));
            }
            // Neutrals map identically with or without cine shoulder.
            if rgb[0] == rgb[1] && rgb[1] == rgb[2] {
                for k in 0..3 {
                    assert!(
                        (c_cpu[k] - c_sh[k]).abs() <= 1e-6,
                        "neutral shoulder {rgb:?}"
                    );
                }
            }
        }
        // Saturated bright orange shifts less toward clipped yellow with cine shoulder enabled.
        let orange = [4.0_f32, 0.5, 0.0];
        let pc = eval_tonemap_sample(ToneMode::Aces, false, orange);
        let sh = eval_tonemap_sample(ToneMode::Aces, true, orange);
        assert!(
            sh[1] < pc[1],
            "shoulder should preserve hue vs plain ACES: {sh:?} vs {pc:?}"
        );
    }
    #[test]
    fn cine_lens_grade_halation_distortion_streaks_and_motion_blur() {
        // Halation produces warm red-orange bleed around a bright cluster
        let (w, h) = (33, 33);
        let mut hdr = vec![[0.05; 3]; w * h];
        let z = vec![1.0f32; w * h];
        for dy in -1isize..=1 {
            for dx in -1isize..=1 {
                let py = (h as isize / 2 + dy) as usize;
                let px = (w as isize / 2 + dx) as usize;
                hdr[py * w + px] = [40.0, 40.0, 40.0];
            }
        }
        let base = process(r#"{"tonemap_mode":"hable"}"#, hdr.clone(), w, &z, 0);
        let hal = process(
            r#"{"tonemap_mode":"hable","lens":{"halation":0.8}}"#,
            hdr.clone(),
            w,
            &z,
            0,
        );
        let n_idx = ((h / 2) * w + w / 2 + 2) * 3;
        assert!(hal[n_idx] > base[n_idx], "expected red halation bleed");
        assert!(hal[n_idx] > hal[n_idx + 2], "halation should skew warm");

        // Anamorphic streaks + grade + distortion run cleanly and produce distinct output
        let graded = process(
            r#"{"tonemap_mode":"hable","lens":{"anamorphic_streaks":0.35,"anamorphic_ghosts":0.05,"distortion":0.08,"dof_anamorphic":0.6,"edge_blur":6.0,"grade":{"split_tone":true,"contrast":0.45,"black_lift":0.01,"saturation":1.1}}}"#,
            hdr,
            w,
            &z,
            0,
        );
        assert_ne!(graded, base);

        // Motion blur depth gate: foreground object should NOT smear onto distant sky pixel
        let (mw, mh) = (24, 16);
        let mut m_hdr = vec![[0.05, 0.08, 0.14]; mw * mh];
        let mut m_z = vec![0.0f32; mw * mh];
        for y in 4..12 {
            for x in 8..16 {
                m_hdr[y * mw + x] = [2.0, 0.1, 0.1];
                m_z[y * mw + x] = 0.5; // d = 2.0 m
            }
        }
        let cam_cur = CameraBasis {
            eye: V(0.0, 0.0, 5.0),
            right: V(1.0, 0.0, 0.0),
            up: V(0.0, 1.0, 0.0),
            back: V(0.0, 0.0, 1.0),
            focal: 40.0,
            ortho: false,
        };
        let cam_prev = CameraBasis {
            eye: V(-0.6, 0.0, 5.0),
            ..cam_cur
        };
        let f_mb = Film::new(
            &parse(br#"{"tonemap_mode":"hable","lens":{"motion_blur":{"shutter":1.5,"samples":16,"max_px":32}}}"#).unwrap(),
            mw,
            mh,
        )
        .unwrap();
        let mut im_mb = Image::new(mw, mh);
        let mut hdr_copy = m_hdr.clone();
        f_mb.post(
            &mut im_mb,
            &mut hdr_copy,
            &m_z,
            &[],
            &[],
            &[],
            FilmView {
                cur_cam: Some(cam_cur),
                prev_cam: Some(cam_prev),
                ..view(1)
            },
        );
        // Sky pixel adjacent to moving red foreground must stay blue sky (no red bleed)
        let sky_px = (8 * mw + 6) * 3;
        assert!(
            im_mb.rgb[sky_px] <= 66 && im_mb.rgb[sky_px + 2] > im_mb.rgb[sky_px],
            "sky pixel leaked foreground red: {:?}",
            &im_mb.rgb[sky_px..sky_px + 3]
        );
    }
    #[test]
    fn balance_vignette_and_grain_are_frame_deterministic() {
        let w = 41;
        let plane = vec![[0.25; 3]; w * w];
        let z = vec![1.; plane.len()];
        let cv = r#"{"vignette":{"strength":0.8,"radius":0.2,"softness":0.4},"color_balance":{"gain":[0.5,1,1.5],"gamma":[1,1,2],"lift":[1,1,1.1]}}"#;
        let base = process(cv, plane.clone(), w, &z, 7);
        let middle = 3 * (w / 2 * w + w / 2);
        assert!(
            base[0] < base[middle]
                && base[middle] < base[middle + 1]
                && base[middle + 1] < base[middle + 2]
        );
        let g = r#"{"grain":{"strength":0.2,"size":2}}"#;
        let a = process(g, plane.clone(), w, &z, 7);
        assert_eq!(a, process(g, plane.clone(), w, &z, 7));
        assert_ne!(a, process(g, plane, w, &z, 8));
        assert_eq!(&a[0..3], &a[3..6]);
    }
    #[test]
    fn contact_ray_hits_nearby_occluders_towards_light_only() {
        let w = 64;
        let mut z = vec![1.; w * w];
        let i = 32 * w + 32;
        z[i + 4] = 1. / 0.98;
        assert!(contact_hit(&z, w, w, 32, 32, 1., &view(0)));
        let mut left = view(0);
        left.key = -left.key;
        assert!(!contact_hit(&z, w, w, 32, 32, 1., &left));
        z[i + 4] = 1. / 0.2;
        assert!(!contact_hit(&z, w, w, 32, 32, 1., &view(0)));
    }
    #[test]
    fn uncovered_backplate_preserves_display_bytes() {
        let f = Film::new(
            &parse(br#"{"background":[255,1,37],"quality":"balanced"}"#).unwrap(),
            3,
            1,
        )
        .unwrap();
        let mut im = Image::new(3, 1);
        let mut hdr = f.hdr_backdrop(3, 1);
        f.post(&mut im, &mut hdr, &[0.; 3], &[], &[], &[], view(0));
        assert_eq!(im.rgb, [255, 1, 37].repeat(3));
    }
    #[test]
    fn zero_exposure_removes_emitter_halo_from_display_backplate() {
        let w = 25;
        let film = Film::new(&parse(br#"{"tonemap_mode":"agx","background":[32,16,4],"bloom":{"threshold":1,"radius":8,"intensity":4}}"#).unwrap(),w,1).unwrap();
        let mut hdr = film.hdr_backdrop(w, 1);
        let mut z = vec![0.; w];
        hdr[w / 2] = [16., 0., 0.];
        z[w / 2] = 1.;
        let mut off = Image::new(w, 1);
        let mut on = Image::new(w, 1);
        film.post(&mut on, &mut hdr.clone(), &z, &[], &[], &[], view(0));
        film.post(
            &mut off,
            &mut hdr,
            &z,
            &[],
            &[],
            &[],
            FilmView {
                exposure: 0.,
                ..view(0)
            },
        );
        assert_eq!(&off.rgb[w / 2 * 3..w / 2 * 3 + 3], &[0; 3]);
        assert_eq!(&off.rgb[(w / 2 + 1) * 3..(w / 2 + 2) * 3], &[32, 16, 4]);
        assert!(on.rgb[(w / 2 + 1) * 3] > 32);
    }
    #[test]
    fn exposure_scales_physical_sky_once_and_spares_extensions_and_backdrops() {
        let render = |source: BackgroundSource, radiance: f32, exposure: f64| {
            let mut f = Film::new(&parse(br#"{"tonemap_mode":"agx"}"#).unwrap(), 1, 1).unwrap();
            f.background_source = source;
            let mut im = Image::new(1, 1);
            f.post(
                &mut im,
                &mut vec![[radiance; 3]],
                &[0.],
                &[],
                &[],
                &[],
                FilmView {
                    exposure,
                    ..view(0)
                },
            );
            im.rgb
        };
        for sky in [BackgroundSource::Atmosphere, BackgroundSource::Hdri] {
            let exposed = render(sky.clone(), 0.1, 2.);
            assert_eq!(exposed, render(sky.clone(), 0.2, 1.));
            assert_ne!(exposed, render(sky, 0.1, 1.));
        }
        for fixed in [
            BackgroundSource::Extension("space".into()),
            BackgroundSource::Backdrop("color"),
            BackgroundSource::Default,
        ] {
            assert_eq!(render(fixed.clone(), 0.1, 2.), render(fixed, 0.1, 1.));
        }
    }
    #[test]
    fn contact_preserves_emission_while_shading_reflected_light() {
        let w = 64;
        let f = Film::new(
            &parse(br#"{"contact_shadows":true,"tonemap":false}"#).unwrap(),
            w,
            w,
        )
        .unwrap();
        let mut im = Image::new(w, w);
        let mut hdr = vec![[0.25, 0.25, 0.]; w * w];
        let mut z = vec![1.; w * w];
        let i = 32 * w + 32;
        z[i + 4] = 1. / 0.98;
        let mut emission = vec![[0.; 3]; w * w];
        emission[i] = [0.25, 0., 0.];
        f.post(&mut im, &mut hdr, &z, &[], &[], &emission, view(0));
        assert_eq!(im.rgb[3 * i], crate::material::display(0.25));
        assert!(im.rgb[3 * i + 1] < im.rgb[3 * i]);
    }
    #[test]
    fn procedural_sky_and_exp_fog_vary_across_backdrop_and_depth() {
        let f = Film::new(
            &parse(
                br#"{
                "tonemap":false,
                "exposure":1.0,
                "background":{"top":[4,8,18],"bottom":[16,24,42],"horizon":[40,56,82],"horizon_y":0.6,"clouds":0.5,"stars":0.6,"seed":1.2},
                "fog":{"color":[30,45,70],"start":10.0,"end":60.0,"density":2.5}
            }"#,
            )
            .unwrap(),
            64,
            64,
        )
        .unwrap();
        let mut im = Image::new(64, 64);
        f.backdrop(&mut im);
        let top_row_min = (0..64).map(|x| im.rgb[x * 3 + 2]).min().unwrap();
        let top_row_max = (0..64).map(|x| im.rgb[x * 3 + 2]).max().unwrap();
        let hor_blue = im.rgb[(38 * 64 + 32) * 3 + 2];
        assert!(top_row_max > top_row_min);
        assert!(hor_blue > 45);
        let mut hdr = vec![[0.01, 0.01, 0.01]; 4];
        let z = [1. / 10.0_f32, 1. / 35.0_f32, 1. / 60.0_f32, 0.0];
        let mut out = Image::new(4, 1);
        f.post(&mut out, &mut hdr, &z, &[], &[], &[], view(0));
        assert!(out.rgb[3 + 2] > out.rgb[2]);
        assert!(out.rgb[6 + 2] >= out.rgb[3 + 2]);
    }
    #[test]
    fn pre_tonemap_exposure_and_fast_post_fx_and_sky_cache() {
        // Issue #3.1: High emitter under AgX at exposure=0.5 still reaches near-white
        let f = Film::new(&parse(br#"{"tonemap_mode":"agx"}"#).unwrap(), 1, 1).unwrap();
        let mut im = Image::new(1, 1);
        let mut hdr = vec![[100., 100., 100.]];
        f.post(
            &mut im,
            &mut hdr,
            &[1.],
            &[],
            &[],
            &[],
            FilmView {
                exposure: 0.5,
                ..view(0)
            },
        );
        assert!(
            im.rgb[0] >= 245 && im.rgb[1] >= 245 && im.rgb[2] >= 245,
            "expected near-white pre-tonemap exposure, got {:?}",
            im.rgb
        );

        // Issue #3.3: ca and sharpen run in fast/non-HDR mode without early return
        let ca_film = Film::new(
            &parse(br#"{"quality":"fast","chromatic_aberration":4.0,"sharpen":1.0}"#).unwrap(),
            8,
            8,
        )
        .unwrap();
        let mut im_ca = Image::new(8, 8);
        for y in 0..8 {
            for x in 0..8 {
                let i = (y * 8 + x) * 3;
                im_ca.rgb[i] = if x < 4 { 20 } else { 230 };
                im_ca.rgb[i + 1] = 120;
                im_ca.rgb[i + 2] = if x < 4 { 220 } else { 30 };
            }
        }
        let orig = im_ca.rgb.clone();
        ca_film.post(
            &mut im_ca,
            &mut Vec::new(),
            &[0.; 64],
            &[],
            &[],
            &[],
            view(0),
        );
        assert_ne!(im_ca.rgb, orig);

        // Issue #4.4: cached parallel sky backdrop matches across calls
        let sf = Film::new(
            &parse(br#"{"background":{"top":[10,20,40],"bottom":[30,40,60],"horizon":[70,90,110],"clouds":0.6,"stars":0.5}}"#).unwrap(),
            32,
            24,
        )
        .unwrap();
        let mut b1 = Image::new(32, 24);
        let mut b2 = Image::new(32, 24);
        sf.backdrop(&mut b1);
        sf.backdrop(&mut b2);
        assert_eq!(b1.rgb, b2.rgb);
        assert_eq!(sf.hdr_backdrop(32, 24), sf.hdr_backdrop(32, 24));
    }
    #[test]
    fn high_quality_and_cine_preset_default_ssaa_to_one() {
        let high = Film::new(&parse(br#"{"quality":"high"}"#).unwrap(), 16, 16).unwrap();
        assert_eq!(high.ss, 1);
        let explicit =
            Film::new(&parse(br#"{"quality":"high","ssaa":2}"#).unwrap(), 16, 16).unwrap();
        assert_eq!(explicit.ss, 2);
        let cine = Film::new(
            &parse(br#"{"look_preset":"cine_golden_hour"}"#).unwrap(),
            16,
            16,
        )
        .unwrap();
        assert_eq!(cine.ss, 1);
    }
    #[test]
    fn cubic_reconstruction_keeps_edges_without_ringing() {
        for i in 0..=16 {
            let t = f64::from(i) / 16.;
            assert_eq!(cubic_axis([0., 1., 1., 0.], t), 1.);
            assert_eq!(cubic_axis([1., 0., 0., 1.], t), 0.);
            assert_eq!(cubic_axis([0., 1., 2., 3.], t), 1. + t);
        }
        assert!(cubic_axis([0., 0., 1., 1.], 0.25) < 0.25);
    }

    #[test]
    fn barrel_distortion_never_smears_frame_edges() {
        // R ramps along x, G along y: a clamped (smeared) edge repeats the same value
        let (w, h) = (100, 60);
        for k in [0.08, 0.5, -0.1] {
            let mut rgb: Vec<u8> = (0..w * h)
                .flat_map(|i| [((i % w) * 2) as u8, ((i / w) * 4) as u8, 0])
                .collect();
            apply_barrel_distortion(&mut rgb, w, h, k);
            let px = |x: usize, y: usize| &rgb[(y * w + x) * 3..(y * w + x) * 3 + 2];
            for y in [0, h / 2, h - 1] {
                assert_ne!(
                    px(0, y)[0],
                    px(1, y)[0],
                    "k {k}: left edge smeared, row {y}"
                );
                assert_ne!(
                    px(w - 1, y)[0],
                    px(w - 2, y)[0],
                    "k {k}: right edge, row {y}"
                );
            }
            for x in [0, w / 2, w - 1] {
                assert_ne!(
                    px(x, 0)[1],
                    px(x, 1)[1],
                    "k {k}: top edge smeared, column {x}"
                );
                assert_ne!(
                    px(x, h - 1)[1],
                    px(x, h - 2)[1],
                    "k {k}: bottom edge, column {x}"
                );
            }
        }
    }

    #[test]
    fn false_turns_every_preset_block_off() {
        // Every object a look_preset can switch on, collected from the preset source itself.
        fn blocks(v: &J, path: String, out: &mut std::collections::BTreeSet<String>) {
            if let J::Obj(m) = v {
                if !path.is_empty() {
                    out.insert(path.clone());
                }
                for (k, c) in m {
                    let p = if path.is_empty() {
                        k.clone()
                    } else {
                        format!("{path}.{k}")
                    };
                    blocks(c, p, out);
                }
            }
        }
        let mut paths = std::collections::BTreeSet::new();
        for preset in look_presets().obj().unwrap().values() {
            for group in ["defaults", "shot_defaults"] {
                blocks(&preset[group], String::new(), &mut paths);
            }
        }
        assert!(paths.contains("lens.grade") && paths.contains("atmosphere.clouds"));
        for path in &paths {
            for (name, preset) in look_presets().obj().unwrap() {
                let mut on = obj([]);
                for group in ["defaults", "shot_defaults"] {
                    if let J::Obj(m) = &preset[group] {
                        for (k, v) in m {
                            on[k.as_str()] = v.clone();
                        }
                    }
                }
                let preset_has_it = path
                    .split('.')
                    .try_fold(&on, |n, k| Some(&n[k]).filter(|c| **c != J::Null))
                    .is_some();
                if !preset_has_it {
                    continue;
                }
                let mut job =
                    parse(br#"{"op":"shot","model":"robot.glb","frame":0,"output":"shot.png"}"#)
                        .unwrap();
                job["look_preset"] = st(name);
                assert!(crate::override_merge::set_path(
                    &mut job,
                    path,
                    J::Bool(false)
                ));
                crate::validate::request(&job).unwrap_or_else(|e| panic!("{name} {path}: {e}"));
                let off = Film::new(&job, 16, 16).unwrap_or_else(|e| panic!("{name} {path}: {e}"));
                let gone = match path.as_str() {
                    "lens" => off.lens.is_none(),
                    "lens.grade" => off.lens.as_ref().is_some_and(|l| l.grade.is_none()),
                    "lens.motion_blur" => {
                        off.lens.as_ref().is_some_and(|l| l.motion_blur.is_none())
                    }
                    "atmosphere" => off.atmosphere.is_none(),
                    "atmosphere.clouds" => {
                        off.atmosphere.as_ref().is_some_and(|a| a.clouds.is_none())
                    }
                    "aerial_fog" => off.aerial_fog.is_none(),
                    "god_rays" => off.god_rays.is_none(),
                    "outline" => off.outline.is_none(),
                    "bloom" => off.bloom.is_none(),
                    "vignette" => off.vignette.is_none(),
                    "grain" => off.grain.is_none(),
                    // NPR shading blocks resolve per material; parsing `false` is what is checked here.
                    _ => true,
                };
                assert!(gone, "{name}: {path}:false left the block on");
            }
        }
        assert!(
            Film::new(&parse(br#"{"fog":false}"#).unwrap(), 16, 16)
                .unwrap()
                .fog
                .is_none()
        );
        assert!(AtmosphereConfig::parse(&J::Bool(true)).is_err());
    }

    #[test]
    fn quality_fields_are_what_film_new_uses() {
        for name in ["fast", "balanced", "high"] {
            let f = &quality_fields(name).unwrap()["fields"];
            let film = Film::new(&obj([("quality", st(name))]), 16, 16).unwrap();
            let shadows = f["shadows"] == J::Bool(true);
            assert_eq!(
                film.shadow,
                if shadows {
                    f["shadow_size"].u().unwrap()
                } else {
                    0
                }
            );
            assert_eq!(J::Bool(film.ao), f["ssao"], "{name}");
            assert_eq!(J::Bool(film.contact), f["contact_shadows"], "{name}");
            assert_eq!(J::Bool(film.pbr), f["pbr"], "{name}");
            assert_eq!(J::Bool(film.tone), f["tonemap"], "{name}");
            assert_eq!(J::Bool(film.floor), f["floor"], "{name}");
            let bloom = film.bloom.map(|(t, i, r)| {
                obj([
                    ("radius", num(r)),
                    ("threshold", J::Num(t)),
                    ("intensity", J::Num(i)),
                ])
            });
            assert_eq!(bloom.unwrap_or(J::Bool(false)), f["bloom"], "{name}");
        }
        assert!(quality_fields("ultra").is_err());
    }

    #[test]
    fn explicit_pbr_overrides_the_implied_path() {
        let film = |s: &str| Film::new(&parse(s.as_bytes()).unwrap(), 16, 16);
        assert!(film(r#"{"vignette":0.3}"#).unwrap().pbr);
        let legacy = film(r#"{"quality":"high","pbr":false}"#).unwrap();
        assert!(!legacy.pbr && !legacy.tone);
        assert!(film(r#"{"pbr":true}"#).unwrap().pbr);
        let err = film(r#"{"pbr":false,"vignette":0.3}"#)
            .err()
            .unwrap()
            .to_string();
        assert!(err.contains("vignette"), "{err}");
    }

    #[test]
    fn calibrated_and_scattering_emitters_request_pbr() {
        let pbr = |s: &str| {
            Film::new(&parse(s.as_bytes()).unwrap(), 16, 16)
                .unwrap()
                .pbr
        };
        assert!(!pbr(r#"{"vfx_particles":[{"light":{"intensity":1}}]}"#));
        assert!(pbr(
            r#"{"vfx_particles":[{"light":{"reference_energy":1}}]}"#
        ));
        assert!(pbr(
            r#"{"vfx_particles":[{"sub_emitters":[{"emitter":{"light":{"scatter":0.5}}}]}]}"#
        ));
    }

    #[test]
    fn aerial_fog_follows_scale_unless_distances_are_explicit() {
        let fog = |s: &str| {
            Film::new(&parse(s.as_bytes()).unwrap(), 16, 16)
                .unwrap()
                .aerial_fog
                .unwrap()
        };
        for scale in [0.125, 1., 128.] {
            let mut af = fog(r#"{"aerial_fog":true}"#);
            assert!(af.relative);
            af.fit(2. * scale, 18. * scale);
            assert_eq!(af.near_start, 2. * scale);
            assert!((af.mid_dist / scale - 6.).abs() < 1e-10);
            assert_eq!(af.far_end, 18. * scale);
            assert!(!af.relative);
        }
        assert!(fog(r#"{"aerial_fog":{"density":1}}"#).relative);
        assert!(!fog(r#"{"aerial_fog":{"near_start":1}}"#).relative);
    }

    #[test]
    fn edge_blur_tracks_focus_across_scene_scales_without_disabling_dof() {
        let mut src = vec![[0.; 3]; 64 * 32];
        src[16 * 64 + 2] = [1.; 3];
        let render = |focus: f64, depth: f32, dof| {
            let mut img = src.clone();
            let mut camera = view(0);
            camera.focus = focus;
            let z = vec![depth.recip(); img.len()];
            apply_anamorphic_dof(&mut img, &z, 64, 32, dof, &camera, 1., 8.);
            img
        };
        let far = render(1., 4., None);
        assert_ne!(far, src);
        for scale in [0.125_f32, 1., 128.] {
            let focus = f64::from(scale);
            assert_eq!(render(focus, scale * 0.5, None), src);
            assert_eq!(render(focus, scale, None), src);
            assert_eq!(render(focus, scale * 4., None), far);
        }
        assert_eq!(render(1., 4., Some((Some(4.), 1.))), src);
        assert_ne!(render(1., 0.5, Some((None, 1.))), src);
    }

    #[test]
    fn exp2_fog_uses_squared_view_depth_and_optional_bounds() {
        let j = parse(br#"{"fog":{"mode":"exp2","color":[129,130,153]}}"#).unwrap();
        let film = Film::new(&j, 16, 16).unwrap();
        let (_, a, b, density) = film.fog().unwrap();
        assert!(film.fog_exp2);
        let f = fog_share(true, [a, b, density], 20., None, None, None, 0.);
        assert!((f - (1. - (-0.34_f64 * 0.34).exp())).abs() < 1e-9);
        let bounded = |d| fog_share(true, [2., 22., density], d, None, None, None, 0.);
        assert_eq!(bounded(1.), 0.);
        assert_eq!(bounded(70.), f);
    }

    #[test]
    fn height_fog_thins_with_altitude_and_keys_override_the_ramp() {
        let level = |y: f64| Some((V(0., 0., 0.), V(0., y, -8.)));
        let at_base = fog_share(
            false,
            [0., 4., 0.5],
            8.,
            Some((0., 1.)),
            None,
            level(0.),
            0.,
        );
        assert!((at_base - (1. - (-0.5f64 * 8.).exp())).abs() < 1e-9);
        let up = fog_share(
            false,
            [0., 4., 0.5],
            8.,
            Some((0., 1.)),
            None,
            level(3.),
            0.,
        );
        let down = fog_share(
            false,
            [0., 4., 0.5],
            8.,
            Some((0., 1.)),
            None,
            level(-3.),
            0.,
        );
        assert!(up < at_base && at_base < down && down <= 1.);
        // far below the layer and no density: finite, no fog
        let deep = Some((V(0., -900., 0.), V(0., -900., -8.)));
        assert_eq!(
            fog_share(false, [0., 4., 0.], 8., Some((0., 1.)), None, deep, 0.),
            0.
        );
        let calm = fog_share(
            false,
            [0., 4., 0.5],
            2.,
            None,
            Some((4., 0., [1., 0.])),
            level(0.),
            2.,
        );
        assert_eq!(
            calm,
            fog_share(false, [0., 4., 0.5], 2., None, None, None, 0.)
        );

        let f = Film::new(
            &parse(br#"{"tonemap":false,"fog":{"color":[255,255,255],"start":0,"end":10}}"#)
                .unwrap(),
            1,
            1,
        )
        .unwrap();
        let shade = |fog_key| {
            let mut im = Image::new(1, 1);
            let mut hdr = vec![[0.; 3]];
            f.post(
                &mut im,
                &mut hdr,
                &[0.2],
                &[],
                &[],
                &[],
                FilmView { fog_key, ..view(0) },
            );
            im.rgb[0]
        };
        assert_eq!(shade(None), shade(Some([0., 10., 0.])));
        assert_eq!(shade(Some([0., 5., 0.])), 255);
        assert!(shade(None) < 255);
    }

    #[test]
    fn keyed_fog_needs_the_fog_block_and_keyed_bloom_turns_bloom_on() {
        let film = |s: &str| Film::new(&parse(s.as_bytes()).unwrap(), 16, 16);
        let err = film(r#"{"light_keys":[{"frame":0},{"frame":5,"fog_density":1}]}"#)
            .err()
            .unwrap()
            .to_string();
        assert!(
            err.starts_with("light_keys[1]:") && err.contains("fog"),
            "{err}"
        );
        let fog = r#""fog":{"color":[9,9,9],"start":1,"end":5}"#;
        let err = film(&format!(
            r#"{{{fog},"light_keys":[{{"frame":0,"fog_start":6}}]}}"#
        ))
        .err()
        .unwrap()
        .to_string();
        assert!(
            err.contains("fog_end (5) must exceed fog_start (6)"),
            "{err}"
        );
        let bloom = film(r#"{"light_keys":[{"frame":0,"bloom_intensity":2}]}"#).unwrap();
        assert_eq!(bloom.bloom(), Some((0.85, 0., 6)));
        assert_eq!(film("{}").unwrap().bloom(), None);
        assert_eq!(film(r#"{"coverage":{}}"#).unwrap().dof(), Some((None, 0.)));
    }

    #[test]
    fn display_luma_is_monotone() {
        let f = Film::new(
            &parse(br#"{"atmosphere":{"sun_elevation_deg":35}}"#).unwrap(),
            8,
            8,
        )
        .unwrap();
        let lumas: Vec<f64> = [0., 0.05, 0.18, 1., 8.].map(|g| f.display_luma(g)).into();
        assert!(lumas.windows(2).all(|p| p[0] <= p[1]), "{lumas:?}");
        assert!(lumas[0] >= 0. && lumas[4] <= 1. + 1e-9);
    }
}
