use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CustomBlend {
    Opaque,
    Alpha,
    Add,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum CustomUniformVal {
    F1(f32),
    F2([f32; 2]),
    F3([f32; 3]),
    F4([f32; 4]),
}

impl CustomUniformVal {
    pub(crate) fn parse(v: &J) -> R<Self> {
        match v {
            J::Num(x) => {
                if !x.is_finite() {
                    return fail("custom uniform scalar must be finite");
                }
                Ok(Self::F1(*x as f32))
            }
            J::Arr(arr) => {
                if !(2..=4).contains(&arr.len()) {
                    return fail("custom uniform array must have 2, 3, or 4 finite floats");
                }
                let mut out = [0.0f32; 4];
                for (i, item) in arr.iter().enumerate() {
                    let x = item.f()?;
                    if !x.is_finite() {
                        return fail("custom uniform array element must be finite");
                    }
                    out[i] = x as f32;
                }
                Ok(match arr.len() {
                    2 => Self::F2([out[0], out[1]]),
                    3 => Self::F3([out[0], out[1], out[2]]),
                    4 => Self::F4(out),
                    _ => unreachable!(),
                })
            }
            _ => fail("custom uniform value must be a finite number or float array (len 2..=4)"),
        }
    }

    pub(crate) fn as_slice(&self) -> &[f32] {
        match self {
            Self::F1(v) => std::slice::from_ref(v),
            Self::F2(v) => v.as_slice(),
            Self::F3(v) => v.as_slice(),
            Self::F4(v) => v.as_slice(),
        }
    }

    pub(crate) fn glsl_type(&self) -> &'static str {
        match self {
            Self::F1(_) => "float",
            Self::F2(_) => "vec2",
            Self::F3(_) => "vec3",
            Self::F4(_) => "vec4",
        }
    }

    pub(crate) fn lerp(&self, other: &Self, u: f64) -> Option<Self> {
        let t = u as f32;
        match (self, other) {
            (Self::F1(a), Self::F1(b)) => Some(Self::F1(a + (b - a) * t)),
            (Self::F2(a), Self::F2(b)) => Some(Self::F2([
                a[0] + (b[0] - a[0]) * t,
                a[1] + (b[1] - a[1]) * t,
            ])),
            (Self::F3(a), Self::F3(b)) => Some(Self::F3([
                a[0] + (b[0] - a[0]) * t,
                a[1] + (b[1] - a[1]) * t,
                a[2] + (b[2] - a[2]) * t,
            ])),
            (Self::F4(a), Self::F4(b)) => Some(Self::F4([
                a[0] + (b[0] - a[0]) * t,
                a[1] + (b[1] - a[1]) * t,
                a[2] + (b[2] - a[2]) * t,
                a[3] + (b[3] - a[3]) * t,
            ])),
            _ => None,
        }
    }
}

/// `material_overrides[].preset` name -> `description` and the override `fields` it stands for.
pub(crate) fn material_presets() -> &'static J {
    static PRESETS: std::sync::OnceLock<J> = std::sync::OnceLock::new();
    PRESETS.get_or_init(|| crate::preset_pack::merged("material_preset"))
}
pub(crate) fn validate_custom_uniform_name(name: &str) -> R<()> {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return fail("custom uniform name must not be empty");
    };
    if !(first.is_ascii_alphabetic() || first == '_')
        || !chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return fail(&format!("invalid GLSL uniform identifier '{name}'"));
    }
    if name.starts_with("gl_") {
        return fail(&format!("custom uniform '{name}' must not start with gl_"));
    }
    // every name the engine compiles around the file, so a new built-in is reserved with no second list
    let reserved = [crate::gpu::CUSTOM_FS_PRELUDE, crate::gpu::CUSTOM_FS_MAIN]
        .iter()
        .flat_map(|s| crate::shader_contract::glsl_globals(s))
        .find(|g| g.name == name);
    if let Some(g) = reserved {
        return fail(&format!(
            "custom uniform '{name}' collides with reserved built-in {g}"
        ));
    }
    Ok(())
}

#[derive(Clone, Debug)]
pub(crate) struct CustomShaderSpec {
    pub source_path: String,
    pub source: String,
    pub blend: CustomBlend,
    /// The request wrote `blend` (false: `alpha` is the default).
    pub blend_given: bool,
    pub depth_write: bool,
    pub double_sided: Option<bool>,
    pub depth_test: bool,
    pub uniforms: BTreeMap<String, CustomUniformVal>,
    pub textures: [Option<String>; 4],
}

#[derive(Clone, Copy, Default)]
enum Shader {
    #[default]
    Standard,
    /// Rain over the mesh's own PBR maps; `porosity` (0..1) is the share of water the substrate drinks.
    RainFilm {
        porosity: f64,
    },
    Wood,
    Plaster,
    Fabric,
    Glass,
    Mirror,
    Concrete,
    WetConcrete,
    /// `WetConcrete` without the slab joints.
    WetAsphalt,
    WeatheredWall,
    BrushedMetal,
    PaintedMetal,
    BuildingFacade,
    WeatheredMetal,
    Terrain,
    Foliage,
    /// Lit room behind glass (interior mapping): `secondary_color` light, `wear` curtain closure.
    InteriorWindow,
}
impl Shader {
    fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "standard" => Self::Standard,
            "wood_plank" => Self::Wood,
            "plaster" => Self::Plaster,
            "fabric" => Self::Fabric,
            "glass" => Self::Glass,
            "mirror" => Self::Mirror,
            "concrete" => Self::Concrete,
            "wet_concrete" => Self::WetConcrete,
            "wet_asphalt" => Self::WetAsphalt,
            "weathered_wall" => Self::WeatheredWall,
            "brushed_metal" => Self::BrushedMetal,
            "painted_metal" => Self::PaintedMetal,
            "building_facade" => Self::BuildingFacade,
            "weathered_metal" => Self::WeatheredMetal,
            "terrain" => Self::Terrain,
            "foliage" => Self::Foliage,
            "interior_window" => Self::InteriorWindow,
            _ => return None,
        })
    }
    /// (roughness, metallic, bump_strength, sheen) when the override leaves them out; `None` keeps
    /// the mesh's own glTF roughness / metallic.
    fn defaults(self) -> (Option<f64>, Option<f64>, f64, f64) {
        match self {
            Self::Standard | Self::RainFilm { .. } => (None, None, 0., 0.),
            Self::Glass => (Some(0.06), Some(0.), 0., 0.),
            Self::Mirror => (Some(0.025), Some(1.), 0., 0.),
            Self::Wood => (Some(0.45), Some(0.), 0.18, 0.),
            Self::Plaster => (Some(0.88), Some(0.), 0.12, 0.),
            Self::Fabric => (Some(0.9), Some(0.), 0.28, 0.35),
            Self::Concrete => (Some(0.84), Some(0.), 0.22, 0.),
            Self::WetConcrete | Self::WetAsphalt => (Some(0.76), Some(0.), 0.18, 0.),
            Self::WeatheredWall => (Some(0.82), Some(0.), 0.24, 0.),
            Self::BrushedMetal => (Some(0.28), Some(0.92), 0.08, 0.),
            Self::PaintedMetal => (Some(0.42), Some(0.38), 0.30, 0.02),
            Self::BuildingFacade => (Some(0.88), Some(0.04), 0.30, 0.),
            Self::WeatheredMetal => (Some(0.32), Some(0.55), 0.18, 0.),
            Self::Terrain => (Some(0.88), Some(0.0), 0.38, 0.),
            Self::Foliage => (Some(0.58), Some(0.0), 0.08, 0.15),
            Self::InteriorWindow => (Some(0.05), Some(0.0), 0., 0.),
        }
    }
    /// Draws a pattern (reads bump, bump_scale and the shader's own fields); the others only set
    /// roughness, metallic and sheen.
    fn patterned(self) -> bool {
        !matches!(self, Self::Standard | Self::Glass | Self::Mirror)
    }
    fn default_wear(self) -> f64 {
        if matches!(self, Self::BuildingFacade) {
            0.15
        } else {
            0.45
        }
    }
    /// `dado_height` when absent: the weathered_wall paint split; terrain has no snow line.
    fn default_dado(self) -> f64 {
        if matches!(self, Self::Terrain) {
            0.
        } else {
            1.12
        }
    }
}
const DEFAULT_BUMP_SCALE: f64 = 1.;
const DEFAULT_WETNESS: f64 = 0.55;
const DEFAULT_TERRAIN_ROCK: [f64; 3] = [0.34, 0.30, 0.25];
/// `interior_window` room light when `secondary_color` is absent: warm tungsten, linear HDR.
const DEFAULT_INTERIOR_LIGHT: [f64; 3] = [1.6, 1.0, 0.5];
/// The values a built-in `material_overrides[].shader` uses for each field a request can override and
/// the shader reads (null: the mesh's own glTF value), keyed by request field. `None` for an unknown
/// name and for `terrain`.
pub(crate) fn shader_defaults(name: &str) -> Option<J> {
    let shader = Shader::parse(name).filter(|s| !matches!(s, Shader::Terrain))?;
    let (rough, metal, bump, sheen) = shader.defaults();
    let mut out = obj([
        ("roughness", rough.map_or(J::Null, J::Num)),
        ("metallic", metal.map_or(J::Null, J::Num)),
        ("sheen", J::Num(sheen)),
    ]);
    if shader.patterned() {
        out["bump_strength"] = J::Num(bump);
        out["bump_scale"] = J::Num(DEFAULT_BUMP_SCALE);
    }
    if !matches!(
        shader,
        Shader::Standard
            | Shader::Glass
            | Shader::Mirror
            | Shader::Wood
            | Shader::Plaster
            | Shader::Fabric
    ) {
        out["wear"] = J::Num(shader.default_wear());
    }
    if matches!(shader, Shader::WetConcrete | Shader::WetAsphalt) {
        out["wetness"] = J::Num(DEFAULT_WETNESS);
    }
    Some(out)
}
#[derive(Clone, Default)]
pub(super) struct Finish {
    shader: Shader,
    pub(super) optics: Option<super::optics::Optics>,
    pub(super) color: Option<[f64; 3]>,
    secondary_color: Option<[f64; 3]>,
    pub(super) rough: Option<f64>,
    metal: Option<f64>,
    pub(super) emission: Option<[f64; 3]>,
    strength: Option<f64>,
    scale: Option<f64>,
    sheen: Option<f64>,
    wear: Option<f64>,
    wetness: Option<f64>,
    dado_height: Option<f64>,
    glint_cap: Option<f64>,
    pub(super) unlit: Option<bool>,
    pub(super) erosion_src: Option<ErosionSrc>,
    pub(super) erosion: Option<f64>,
    pub(super) erosion_softness: Option<f64>,
    pub(super) edge_color: Option<[f64; 3]>,
    pub(super) edge_width: Option<f64>,
    pub(super) alpha_bands: Option<[f64; 3]>,
    pub(super) depth_bias_m: Option<f64>,
    pub(super) back_texture: Option<String>,
    pub(super) custom_shader: Option<CustomShaderSpec>,
    npr: NprOverride,
}
/// Where a mesh's erosion image comes from; a later rule's source replaces an earlier one.
#[derive(Clone)]
pub(super) enum ErosionSrc {
    /// `erosion_map`: a PNG path.
    Map(String),
    /// `erosion_noise`: baked into UV0 when the model loads.
    Noise(ErosionSpec),
}
/// `material_overrides[].erosion_noise` as written; `resolve` adds what the model decides.
#[derive(Clone)]
pub(super) struct ErosionSpec {
    scale_m: Option<f64>,
    seed: u32,
    octaves: u32,
    dir: V,
    dir_weight: f64,
    pub(super) res: usize,
}
impl ErosionSpec {
    fn parse(j: &J) -> R<Self> {
        let bad = |k: &str, ok: &str| -> R<Self> {
            fail(&format!(
                "material_overrides[].erosion_noise.{k}: got {}; accepted: {ok}",
                j[k].dump()
            ))
        };
        let scale_m = match &j["scale_m"] {
            J::Null => None,
            v => Some(v.f()?),
        };
        if scale_m.is_some_and(|x| x <= 0.) {
            return bad("scale_m", "> 0");
        }
        // J::u() already caps at u32::MAX
        let seed = u32::try_from(j["seed"].opt_u(0)?)?;
        let octaves = u32::try_from(j["octaves"].opt_u(4)?)?;
        if octaves == 0 {
            return bad("octaves", ">= 1");
        }
        let res = j["res"].opt_u(512)?;
        if res == 0 {
            return bad("res", ">= 1");
        }
        let dir = V::from(match &j["dir"] {
            J::Null => [0., 1., 0.],
            v => v.numbers::<3>()?,
        });
        if dir.len() == 0. {
            return bad("dir", "a nonzero vector");
        }
        let dir_weight = j["dir_weight"].opt_f(0.)?;
        if !(0.0..=1.0).contains(&dir_weight) {
            return bad("dir_weight", "0..1");
        }
        Ok(Self {
            scale_m,
            seed,
            octaves,
            dir: dir.unit(),
            dir_weight,
            res,
        })
    }
    /// The field for a model whose rest-pose bounds are `lo..hi`: centre, half extent along `dir`, and the
    /// default `scale_m` = 0.15 x the longest side.
    pub(super) fn resolve(&self, lo: V, hi: V) -> ErosionNoise {
        let half = (hi - lo) * 0.5;
        let d = self.dir;
        ErosionNoise {
            scale_m: self.scale_m.unwrap_or(0.3 * half.0.max(half.1).max(half.2)),
            seed: self.seed,
            octaves: self.octaves,
            dir: d,
            dir_weight: self.dir_weight,
            center: (lo + hi) * 0.5,
            extent: d.0.abs() * half.0 + d.1.abs() * half.1 + d.2.abs() * half.2,
        }
    }
}
/// `material_overrides[].erosion_noise` resolved for one model. Points are in the model's rest pose
/// (`Model::world(&rest)`, skinned; metres, before actor offset/rotation/scale).
#[derive(Clone, Debug)]
pub(crate) struct ErosionNoise {
    pub scale_m: f64,
    pub seed: u32,
    pub octaves: u32,
    /// Unit sweep direction, model space.
    pub dir: V,
    pub dir_weight: f64,
    /// Centre of the model's rest-pose bounds.
    pub center: V,
    /// Half the rest-pose bounds' extent along `dir`.
    pub extent: f64,
}
/// The erosion height h (0..1) at rest-pose point `p_rest`; a texel erodes once the keyed `erosion`
/// threshold passes its h. h = (1 - w) * n + w * clamp(dot(p - center, dir) / (2 * extent) + 0.5, 0, 1),
/// w = dir_weight. n spreads the value-noise fbm f = sum_i 0.5^i noise(p / scale_m * 2.03^i + o_i) / sum_i 0.5^i
/// (o_i offsets 0..1024 from seed and octave i) to about uniform 0..1:
/// n = 1 / (1 + exp(-1.702 (f - 0.5) / sd)), sd = 0.186 sqrt(sum_i 0.25^i) / sum_i 0.5^i (measured spread of
/// one octave, 0.186).
pub(crate) fn erosion_field(p_rest: V, cfg: &ErosionNoise) -> f64 {
    // fractional offsets: a flat model on an integer plane (z = 0) would otherwise read 2D noise
    let offset = |k: u32| {
        f64::from(
            cfg.seed
                .wrapping_mul(0x9e37_79b9)
                .wrapping_add(k.wrapping_mul(0x85eb_ca6b))
                >> 16,
        ) / 64.
    };
    let q = p_rest * (1. / cfg.scale_m);
    let (mut sum, mut amp, mut freq, mut norm, mut norm2) = (0., 1., 1., 0., 0.);
    for i in 0..cfg.octaves {
        let k = i.wrapping_mul(3);
        let o = V(offset(k), offset(k + 1), offset(k + 2));
        sum += amp * noise(q * freq + o);
        norm += amp;
        norm2 += amp * amp;
        amp *= 0.5;
        freq *= 2.03;
    }
    let sd = 0.186 * f64::sqrt(norm2) / norm;
    let n = 1. / (1. + (-1.702 * (sum / norm - 0.5) / sd).exp());
    // a model flat across `dir` has no sweep: the ramp stays at its middle
    let ramp = if cfg.extent > 0. {
        ((p_rest - cfg.center).dot(cfg.dir) / (2. * cfg.extent) + 0.5).clamp(0., 1.)
    } else {
        0.5
    };
    (1. - cfg.dir_weight) * n + cfg.dir_weight * ramp
}
#[derive(Clone)]
pub(crate) struct Rule<'a> {
    pattern: String,
    fields: &'a J,
    preset_default: bool,
    /// `actor`: the only shot actor index the rule reaches; `None` reaches every model.
    pub(super) actor: Option<usize>,
}
impl<'a> Rule<'a> {
    pub(crate) fn parse(j: &'a J) -> R<Vec<Self>> {
        j["material_overrides"]
            .list()?
            .iter()
            .map(|fields| {
                let pattern = fields["match"].s()?.to_lowercase();
                if pattern.is_empty() {
                    return fail("empty material match");
                }
                Finish::default().update(fields)?;
                let preset_default = fields["_preset_default"] == J::Bool(true);
                let actor = match &fields["actor"] {
                    J::Null => None,
                    a => Some(a.u()?),
                };
                Ok(Self {
                    pattern,
                    fields,
                    preset_default,
                    actor,
                })
            })
            .collect()
    }
}
pub(crate) fn matches(pattern: &str, s: &str) -> bool {
    if !pattern.contains(['*', '?']) {
        return s.contains(pattern);
    }
    let (p, s) = (
        pattern.chars().collect::<Vec<_>>(),
        s.chars().collect::<Vec<_>>(),
    );
    let (mut i, mut j, mut back) = (0, 0, None);
    while j < s.len() {
        if p.get(i) == Some(&'*') {
            i += 1;
            back = Some((i, j));
        } else if p.get(i) == Some(&s[j]) || p.get(i) == Some(&'?') {
            i += 1;
            j += 1;
        } else if let Some((star, old)) = back {
            i = star;
            j = old + 1;
            back = Some((i, j));
        } else {
            return false;
        }
    }
    p[i..].iter().all(|&c| c == '*')
}
#[derive(Clone, Copy)]
pub(crate) struct GpuFinishDesc {
    pub shader_id: u8,
    pub color: Option<[f64; 3]>,
    pub secondary_color: Option<[f64; 3]>,
    pub rough: Option<f64>,
    pub metal: Option<f64>,
    pub emission: Option<[f64; 3]>,
    pub strength: f64,
    pub scale: f64,
    pub sheen: f64,
    pub wear: f64,
    pub wetness: f64,
    pub dado_height: f64,
    pub glint_cap: Option<f64>,
    pub npr: NprOverride,
}
impl Finish {
    pub(super) fn rain(look: &str, wetness: f64) -> Option<Self> {
        if wetness <= 0. {
            return None;
        }
        let porosity = match look {
            "formframe:bark" => 0.95,
            "formframe:timber" => 0.75,
            "formframe:concrete" => 0.6,
            "formframe:rock" => 0.35,
            "formframe:tile" => 0.15,
            "formframe:metal" => 0.,
            _ => return None,
        };
        Some(Self {
            shader: Shader::RainFilm { porosity },
            wetness: Some(wetness),
            ..Self::default()
        })
    }
    pub(super) fn is_rain(&self) -> bool {
        matches!(self.shader, Shader::RainFilm { .. })
    }
    pub(super) fn is_foliage(&self) -> bool {
        matches!(self.shader, Shader::Foliage)
    }
    #[cfg(test)]
    /// The same film with only `exposure` (0..=1) of the rain reaching it.
    pub(super) fn sheltered(&self, exposure: f64) -> Self {
        Self {
            wetness: Some(self.wetness.unwrap_or(DEFAULT_WETNESS) * exposure),
            ..self.clone()
        }
    }
    pub(super) fn generated(look: &str) -> Option<Self> {
        let shader = match look {
            "formframe:foliage" => Shader::Foliage,
            "formframe:glass" => Shader::Glass,
            "formframe:weathered_wall" | "formframe:plaster" => Shader::WeatheredWall,
            "formframe:interior_window" => Shader::InteriorWindow,
            // timber/concrete/bark/tile/metal ship PBR textures; a procedural shader would replace them.
            _ => return None,
        };
        Some(Self {
            shader,
            ..Self::default()
        })
    }

    pub(super) fn set_terrain(
        &mut self,
        ground: [f64; 3],
        rock: [f64; 3],
        strata: f64,
        snow_line: f64,
    ) {
        self.shader = Shader::Terrain;
        self.color = Some(ground);
        self.secondary_color = Some(rock);
        self.rough = Some(0.88);
        self.metal = Some(0.0);
        self.strength = Some(0.38);
        self.scale = Some(1.0);
        self.wear = Some(strata);
        self.dado_height = Some(snow_line);
    }
    pub(super) fn gpu_desc(&self) -> GpuFinishDesc {
        let shader_id = match self.shader {
            Shader::Standard => 0,
            Shader::RainFilm { .. } => 17,
            Shader::Wood => 1,
            Shader::Plaster => 2,
            Shader::Fabric => 3,
            Shader::Glass => 4,
            Shader::Mirror => 5,
            Shader::Concrete => 6,
            Shader::WetConcrete => 7,
            Shader::WeatheredWall => 8,
            Shader::BrushedMetal => 9,
            Shader::PaintedMetal => 10,
            Shader::BuildingFacade => 11,
            Shader::WeatheredMetal => 12,
            Shader::Terrain => 13,
            Shader::Foliage => 14,
            Shader::WetAsphalt => 15,
            Shader::InteriorWindow => 16,
        };
        let (rough, metal, bump, sheen) = self.shader.defaults();
        GpuFinishDesc {
            shader_id,
            color: self.color,
            secondary_color: self.secondary_color.or(match self.shader {
                Shader::Terrain => Some(DEFAULT_TERRAIN_ROCK),
                Shader::InteriorWindow => Some(DEFAULT_INTERIOR_LIGHT),
                _ => None,
            }),
            rough: self.rough.or(rough),
            metal: self.metal.or(metal),
            emission: self.emission,
            strength: self.strength.unwrap_or(bump),
            scale: self.scale.unwrap_or(DEFAULT_BUMP_SCALE),
            sheen: self.sheen.unwrap_or(sheen),
            // RainFilm has no wear; the slot carries its porosity to eval_proc.
            wear: match self.shader {
                Shader::RainFilm { porosity } => porosity,
                _ => self.wear.unwrap_or(self.shader.default_wear()),
            },
            wetness: self.wetness.unwrap_or(DEFAULT_WETNESS),
            dado_height: self.dado_height.unwrap_or(self.shader.default_dado()),
            glint_cap: self.glint_cap,
            npr: self.npr,
        }
    }
    pub(super) fn set_color(&mut self, c: [f64; 3]) {
        self.color = Some(c);
    }
    pub(super) fn set_rough(&mut self, r: f64) {
        self.rough = Some(r.clamp(0., 1.));
    }
    #[allow(dead_code)]
    pub(super) fn matched(rules: &[Rule], names: [&str; 3]) -> R<Option<Self>> {
        Self::matched_with_priority(rules, names, false, None, None)
    }
    /// Matching rules merge field-by-field over `generated` (the GLB look role's finish).
    pub(super) fn matched_with_priority(
        rules: &[Rule],
        names: [&str; 3],
        has_gltf_material: bool,
        override_material: Option<bool>,
        generated: Option<Self>,
    ) -> R<Option<Self>> {
        if override_material == Some(false) && has_gltf_material {
            return Ok(None);
        }
        let mut finish = generated;
        let names = names.map(str::to_lowercase);
        for r in rules {
            if r.preset_default && has_gltf_material && override_material != Some(true) {
                continue;
            }
            if names.iter().any(|n| matches(&r.pattern, n)) {
                finish.get_or_insert_with(Self::default).update(r.fields)?;
            }
        }
        Ok(finish)
    }
    fn update(&mut self, j: &J) -> R<()> {
        if j["preset"] != J::Null {
            // A preset is a set of ordinary override fields; the rule's own fields merge over them.
            crate::preset_pack::check()?;
            let preset = &material_presets()[j["preset"].s()?];
            if *preset == J::Null {
                return fail("unknown material preset; run: formframe tool preset material");
            }
            let mut merged = j.clone();
            merged["preset"] = J::Null;
            crate::film::fill(&mut merged, &preset["fields"]);
            return self.update(&merged);
        }
        if j["shader"] != J::Null {
            self.shader = Shader::parse(j["shader"].s()?).ok_or("unknown material shader")?;
        }
        if j["optics"] != J::Null {
            self.optics = super::optics::Optics::parse(&j["optics"])?;
        }
        for (key, slot) in [
            ("roughness", &mut self.rough),
            ("metallic", &mut self.metal),
            ("sheen", &mut self.sheen),
            ("bump_strength", &mut self.strength),
            ("bump_scale", &mut self.scale),
            ("wear", &mut self.wear),
            ("wetness", &mut self.wetness),
            ("dado_height", &mut self.dado_height),
            ("glint_cap", &mut self.glint_cap),
        ] {
            if j[key] != J::Null {
                *slot = Some(j[key].f()?);
            }
        }
        for (key, slot) in [
            ("color", &mut self.color),
            ("secondary_color", &mut self.secondary_color),
            ("emissive", &mut self.emission),
            ("edge_color", &mut self.edge_color),
        ] {
            if j[key] != J::Null {
                *slot = Some(crate::color::parse(
                    &j[key],
                    crate::color::Space::LinearHdr(f64::INFINITY),
                    &format!("material_overrides[].{key}"),
                )?);
            }
        }
        if j["unlit"] != J::Null {
            self.unlit = Some(j["unlit"].flag()?);
        }
        match (&j["erosion_map"], &j["erosion_noise"]) {
            (J::Null, J::Null) => {}
            (path, J::Null) => {
                let s = path.s()?;
                if s.is_empty() {
                    return fail("erosion_map must not be empty");
                }
                self.erosion_src = Some(ErosionSrc::Map(s.to_owned()));
            }
            (J::Null, cfg) => self.erosion_src = Some(ErosionSrc::Noise(ErosionSpec::parse(cfg)?)),
            _ => {
                return fail(
                    "material_overrides[]: erosion_map and erosion_noise both set; accepted: one of them",
                );
            }
        }
        if j["back_texture"] != J::Null {
            let s = j["back_texture"].s()?;
            if s.is_empty() {
                return fail("back_texture must not be empty");
            }
            self.back_texture = Some(s.to_owned());
        }
        for (key, slot) in [
            ("erosion", &mut self.erosion),
            ("erosion_softness", &mut self.erosion_softness),
            ("edge_width", &mut self.edge_width),
            ("depth_bias_m", &mut self.depth_bias_m),
        ] {
            if j[key] != J::Null {
                let x = j[key].f()?;
                if !x.is_finite() {
                    return fail(&format!("material_overrides[].{key} must be finite"));
                }
                *slot = Some(x);
            }
        }
        if j["alpha_bands"] != J::Null {
            let b = j["alpha_bands"].numbers::<3>()?;
            if b.iter().any(|v| !v.is_finite()) || b[0] > b[1] || b[1] > b[2] {
                return fail(&format!(
                    "material_overrides[].alpha_bands: got {b:?}, expected 3 finite non-decreasing values"
                ));
            }
            self.alpha_bands = Some(b);
        }
        self.npr.update(j)?;
        if j["custom_shader"] != J::Null {
            let cs = &j["custom_shader"];
            let glsl_path = cs["glsl"].s()?;
            if glsl_path.is_empty() {
                return fail("custom_shader.glsl must not be empty");
            }
            // Dense GLSL can have one token per byte, held in both the scanner
            // and the current statement alongside the raw and stripped source.
            let bytes_per_char = 2 + 2 * std::mem::size_of::<(&str, usize)>();
            let limit = crate::system::mem_budget_bytes() / bytes_per_char;
            let raw = crate::buffers::read_file(std::path::Path::new(glsl_path), limit as u64)
                .map_err(|e| format!("custom_shader.glsl: {e}"))?;
            let src = String::from_utf8(raw)
                .map_err(|_| format!("custom_shader.glsl '{glsl_path}' is not valid UTF-8"))?;
            for banned in [
                "#version",
                "GL_ARB_bindless_texture",
                "GL_NV_bindless_texture",
                "GL_ARB_shader_image_load_store",
                "imageStore",
                "atomicCounter",
            ] {
                if src.contains(banned) {
                    return fail(&format!(
                        "custom_shader.glsl '{glsl_path}' contains forbidden directive/token '{banned}'"
                    ));
                }
            }
            if !src.contains("shade_custom") {
                return fail(&format!(
                    "custom_shader.glsl '{glsl_path}' must define vec4 shade_custom()"
                ));
            }
            let blend_given = cs["blend"] != J::Null;
            let blend = match cs["blend"].s().unwrap_or("alpha") {
                "opaque" => CustomBlend::Opaque,
                "alpha" => CustomBlend::Alpha,
                "add" => CustomBlend::Add,
                other => {
                    return fail(&format!(
                        "custom_shader.blend must be opaque, alpha, or add; got '{other}'"
                    ));
                }
            };
            let depth_write = if cs["depth_write"] != J::Null {
                cs["depth_write"].flag()?
            } else {
                blend == CustomBlend::Opaque
            };
            let double_sided = match &cs["double_sided"] {
                J::Null => None,
                v => Some(v.flag()?),
            };
            let depth_test = cs["depth_test"] == J::Null || cs["depth_test"].flag()?;
            let mut uniforms = BTreeMap::new();
            if cs["uniforms"] != J::Null {
                for (uname, uval) in cs["uniforms"].obj()? {
                    validate_custom_uniform_name(uname)?;
                    uniforms.insert(uname.clone(), CustomUniformVal::parse(uval)?);
                }
            }
            crate::shader_contract::check_user_glsl(
                &src,
                &[crate::gpu::CUSTOM_FS_PRELUDE, crate::gpu::CUSTOM_FS_MAIN],
                uniforms.iter().map(|(n, v)| (n.as_str(), v.glsl_type())),
                "custom_shader.uniforms",
            )
            .map_err(|e| {
                format!(
                    "custom_shader.glsl '{glsl_path}': {e} (formframe tool shader-prelude prints the engine source)"
                )
            })?;
            let mut textures: [Option<String>; 4] = [None, None, None, None];
            match &cs["textures"] {
                J::Null => {}
                J::Arr(arr) => {
                    if arr.len() > 4 {
                        return fail("custom_shader.textures supports at most 4 textures");
                    }
                    for (idx, v) in arr.iter().enumerate() {
                        let p = v.s()?;
                        if p.is_empty() {
                            return fail("custom_shader texture path must not be empty");
                        }
                        textures[idx] = Some(p.to_owned());
                    }
                }
                J::Obj(map) => {
                    if map.len() > 4 {
                        return fail("custom_shader.textures supports at most 4 textures");
                    }
                    let mut unnamed = Vec::new();
                    for (k, v) in map {
                        let p = v.s()?;
                        if p.is_empty() {
                            return fail("custom_shader texture path must not be empty");
                        }
                        let slot_opt = match k.as_str() {
                            "0" | "u_tex0" => Some(0usize),
                            "1" | "u_tex1" => Some(1usize),
                            "2" | "u_tex2" => Some(2usize),
                            "3" | "u_tex3" => Some(3usize),
                            _ => None,
                        };
                        if let Some(slot) = slot_opt {
                            if textures[slot].is_some() {
                                return fail(&format!(
                                    "duplicate custom_shader texture slot {slot}"
                                ));
                            }
                            textures[slot] = Some(p.to_owned());
                        } else {
                            unnamed.push(p.to_owned());
                        }
                    }
                    for p in unnamed {
                        let Some(empty) = textures.iter_mut().find(|s| s.is_none()) else {
                            return fail("custom_shader.textures exceeds 4 slots");
                        };
                        *empty = Some(p);
                    }
                }
                _ => return fail("custom_shader.textures must be object or array"),
            }
            self.custom_shader = Some(CustomShaderSpec {
                source_path: glsl_path.to_owned(),
                source: src,
                blend,
                blend_given,
                depth_write,
                double_sided,
                depth_test,
                uniforms,
                textures,
            });
        }
        Ok(())
    }
    /// `apply_view` seen head-on.
    #[cfg(test)]
    pub(super) fn apply(&self, surface: &mut Surface, p: V, n: &mut V) {
        let eye = *n;
        self.apply_view(surface, p, n, eye);
    }
    /// `eye`: unit direction from `p` toward the camera (only `interior_window` reads it).
    #[cfg(test)]
    pub(super) fn apply_view(&self, surface: &mut Surface, p: V, n: &mut V, eye: V) {
        self.apply_weather(surface, p, n, eye, 1., 0.);
    }
    pub(super) fn apply_weather(
        &self,
        surface: &mut Surface,
        p: V,
        n: &mut V,
        eye: V,
        exposure: f64,
        time: f64,
    ) {
        self.npr.apply_to(&mut surface.npr);
        if let Some(c) = self.color {
            surface.base = c;
        }
        if let Some(c) = self.emission {
            surface.emission = c;
        }
        if matches!(self.shader, Shader::Glass) {
            surface.dielectric = 0.08;
        }
        let (rough, metal, bump, sheen) = self.shader.defaults();
        surface.rough = self.rough.or(rough).unwrap_or(surface.rough);
        surface.metal = self.metal.or(metal).unwrap_or(surface.metal);
        surface.sheen = self.sheen.unwrap_or(sheen);
        if let Some(gc) = self.glint_cap {
            surface.glint_cap = gc;
        }
        if !self.shader.patterned() {
            return;
        }
        let scale = self.scale.unwrap_or(DEFAULT_BUMP_SCALE);
        let world_p = p;
        let p = p * scale;
        let orig_n = *n;
        let base_color = surface.base;
        let base_rough = surface.rough;
        let base_metal = surface.metal;
        let wear = self.wear.unwrap_or(self.shader.default_wear());
        let wetness = self.wetness.unwrap_or(DEFAULT_WETNESS);
        // Mirrors GLSL eval_proc sh == 17.
        if let Shader::RainFilm { porosity } = self.shader {
            let V(x, h, z) = world_p;
            let cloud = noise(V(x * 2.3, h * 0.6, z * 2.3));
            let streak = noise(V(x * 9., h * 1.5, z * 9.));
            let water = (exposure
                * wetness
                * (0.28 + 0.72 * smoothstep(-0.35, 0.85, orig_n.1))
                * (0.60 + 0.40 * cloud))
                .clamp(0., 1.);
            let soak = porosity * smoothstep(0., 0.6, water);
            let edge = 0.05 + 0.65 * porosity;
            let film = smoothstep(edge, edge + 0.5, water * (0.70 + 0.60 * streak))
                * (0.35 + 0.65 * smoothstep(0.35, 0.70, streak));
            let V(nx, ny, nz) = orig_n;
            let mut flow = (1. - 0.85 * smoothstep(0.75, 1., porosity))
                * exposure
                * smoothstep(0., 0.3, wetness)
                * smoothstep(0.2, 0.6, (1. - ny * ny).max(0.).sqrt())
                * smoothstep(-0.5, -0.1, ny)
                * smoothstep(0., 0.15, (nx.abs() - nz.abs()).abs());
            let mut wick = 0.;
            if flow > 0.001 {
                let fx = nx.abs() > nz.abs();
                let cell = if fx { z } else { x } / 0.09;
                let lane = cell.floor();
                let s = h - if fx { x * nx.signum() } else { z * nz.signum() };
                let id = noise(V(lane, if fx { 1. } else { 0. }, 23.));
                let bend = noise(V(s * 3., lane, if fx { 5. } else { 9. }));
                let surge = smoothstep(
                    0.42,
                    0.72,
                    noise(V(
                        (s + time * (0.14 + 0.18 * id)) * 3.6,
                        lane,
                        if fx { 13. } else { 17. },
                    )),
                );
                let lateral = (cell - lane - 0.5 - (bend - 0.5) * 0.48) * 0.09;
                let r = lateral / (0.0015 + 0.0025 * surge);
                wick = flow
                    * smoothstep(0.18, 0.45, id)
                    * surge
                    * (1. - smoothstep(0., 0.006 + 0.015 * wetness, lateral.abs()));
                flow *= smoothstep(0.3, 0.5, id) * (1. - r * r).max(0.) * (0.3 + 0.7 * surge);
                *n = (orig_n + if fx { V(0., 0., 1.) } else { V(1., 0., 0.) } * (0.5 * r * flow))
                    .unit();
            }
            let damp = base_rough * (1. - 0.15 * soak);
            surface.base = base_color.map(|c| {
                c * (1.
                    - (0.40 * soak + porosity * (0.14 * flow + 0.32 * wick)) * (1. - base_metal))
            });
            surface.rough = damp
                + (damp.min(0.16 + 0.46 * porosity - 0.1 * flow) - damp) * film.max(0.85 * flow);
            return;
        }
        let is_horiz = orig_n.1.abs() > 0.72;
        let [x, y, z] = n.a().map(f64::abs);
        let axis = if x > y && x > z {
            V(0., 0., 1.)
        } else {
            V(1., 0., 0.)
        };
        let t = (axis - *n * n.dot(axis)).unit();
        let b = n.cross(t);
        let axes = if matches!(self.shader, Shader::InteriorWindow) && y < 0.999 {
            let up = (V::Y - orig_n * orig_n.1).unit();
            (up.cross(orig_n), up)
        } else if y >= x && y >= z {
            (V(1., 0., 0.), V(0., 0., 1.))
        } else if x > z {
            (V(0., 0., 1.), V::Y)
        } else {
            (V(1., 0., 0.), V::Y)
        };
        struct Eval {
            rgb: [f64; 3],
            rough: f64,
            dh_dq: V,
            metal: Option<f64>,
            emit: Option<[f64; 3]>,
        }
        // Bit-exact port of GLSL ff_cell_hash (32-bit: GLSL 330 has no 64-bit integers), so both
        // renderers light the same windows; `as u32` keeps the low 32 bits like GLSL uint(int).
        let cell_hash = |bx: i64, by: i64, bz: i64| -> f64 {
            let mut h = (bx as u32).wrapping_mul(0x9e37_79b9)
                ^ (by as u32).wrapping_mul(0xc2b2_ae3d)
                ^ (bz as u32).wrapping_mul(0x1656_67b1);
            h ^= h >> 15;
            h = h.wrapping_mul(0xbf58_476d);
            h ^= h >> 13;
            (h & 0x00ff_ffff) as f64 / 16_777_215.0
        };
        let strength = self.strength.unwrap_or(bump);
        let need_bump = strength > 0.;
        let eps = 0.001;
        let q = p;
        let u = q.dot(axes.0);
        let v = q.dot(axes.1);
        let ev = match self.shader {
            Shader::Wood => {
                let row = (v / 0.18).floor();
                let up = u / 1.3 + 0.5 * row.rem_euclid(2.);
                let edge = |x: f64| (x - x.round()).abs();
                let joint_at = |qq: V| {
                    let uu = qq.dot(axes.0);
                    let vv = qq.dot(axes.1);
                    let r = (vv / 0.18).floor();
                    let up_q = uu / 1.3 + 0.5 * r.rem_euclid(2.);
                    let seam = (edge(up_q) * 1.3).min(edge(vv / 0.18) * 0.18);
                    (seam / 0.004).clamp(0., 1.)
                };
                let joint = joint_at(q);
                // Board figure bends the fibres; grain and pores follow them. Bright grain is soft
                // earlywood: more open pores, rougher and lower than the dense dark latewood.
                let plank = noise(V(up.floor() * 1.618 + 0.37, row * 2.414 + 0.61, 0.5));
                let board = row * 13. + plank * 29.;
                let (figure, figure_g) = noise_grad(V(up * 1.1, v * 5. + board, q.1 * 1.5));
                let fiber = v + (figure - 0.5) * 0.03;
                let (grain, grain_g) = fbm_grad(V(up * 2.2, fiber * 45. + board, q.1 * 2.));
                // shortcut: 180/m matches the finest grain octave (no pixel footprint here); go finer with ray differentials.
                let (pore, pore_g) = noise_grad(V(up * 24., fiber * 180. + board, q.1 * 24.));
                let open = pore + 0.3 * (grain - 0.5);
                let pore_k = smoothstep(0.58, 0.86, open);
                let tone = (0.78 + grain * 0.42)
                    * (0.58 + 0.42 * joint)
                    * (0.90 + 0.20 * plank)
                    * (1. - 0.12 * pore_k);
                let dh_dq = if need_bump {
                    let chain = |g: V, along: f64, across: V, rise: f64| {
                        axes.0 * (g.0 * along / 1.3) + across * g.1 + V::Y * (g.2 * rise)
                    };
                    let fiber_q = axes.1 + chain(figure_g, 1.1, axes.1 * 5., 1.5) * 0.03;
                    let grain_q = chain(grain_g, 2.2, fiber_q * 45., 2.);
                    let pore_q = (chain(pore_g, 24., fiber_q * 180., 24.) + grain_q * 0.3)
                        * smoothstep_deriv(0.58, 0.86, open);
                    let j_dt = (joint_at(q + t * eps) - joint) / eps;
                    let j_db = (joint_at(q + b * eps) - joint) / eps;
                    (t * j_dt + b * j_db) * 0.003 - grain_q * 0.0025 - pore_q * 0.0002
                } else {
                    V::default()
                };
                Eval {
                    rgb: base_color.map(|c| c * tone),
                    rough: (base_rough
                        + (1. - joint) * 0.12
                        + (plank - 0.5) * 0.10
                        + (grain - 0.5) * 0.12
                        + 0.10 * pore_k)
                        .clamp(0.02, 1.),
                    dh_dq,
                    metal: None,
                    emit: None,
                }
            }
            Shader::Plaster => {
                let (fine, fine_g) = if need_bump {
                    noise_grad(q * 95.)
                } else {
                    (noise(q * 95.), V::default())
                };
                let _ = fine;
                let tone = 0.94 + 0.12 * fbm(q * 1.7);
                Eval {
                    rgb: base_color.map(|c| c * tone),
                    rough: (base_rough + (1. - tone) * 0.28).clamp(0.02, 1.),
                    dh_dq: fine_g * (95. * 0.0014),
                    metal: None,
                    emit: None,
                }
            }
            Shader::Fabric => {
                let k = std::f64::consts::TAU * 85.;
                let warp_v = (u * k).sin();
                let weft_v = (v * k).sin();
                let tone = 0.95 + 0.05 * warp_v * weft_v;
                let dh_dq = if need_bump {
                    let du = k * (u * k).cos();
                    let dv = k * (v * k).cos();
                    (axes.0 * (du * (1. + weft_v)) + axes.1 * (dv * (1. + warp_v))) * 0.0009
                } else {
                    V::default()
                };
                Eval {
                    rgb: base_color.map(|c| c * tone),
                    rough: (base_rough + (1. - tone) * 0.28).clamp(0.02, 1.),
                    dh_dq,
                    metal: None,
                    emit: None,
                }
            }
            Shader::Concrete | Shader::WetConcrete | Shader::WetAsphalt => {
                let wet = !matches!(self.shader, Shader::Concrete);
                let joints = !matches!(self.shader, Shader::WetAsphalt);
                let cw = q + warp(q * 0.75) * 0.38;
                let blotch = fbm5(cw * 0.85 + V(1.3, 0.7, -2.1));
                let (mottle, mottle_g) = if need_bump {
                    fbm_grad(q * 3.4 + V(-2.3, 1.1, 0.9))
                } else {
                    (fbm(q * 3.4 + V(-2.3, 1.1, 0.9)), V::default())
                };
                let (sand, sand_g) = if need_bump {
                    noise_grad(q * 28.)
                } else {
                    (noise(q * 28.), V::default())
                };
                let (grit, grit_g) = if need_bump {
                    noise_grad(q * 64.)
                } else {
                    (noise(q * 64.), V::default())
                };
                let (crack_raw, crack_raw_g) = if need_bump {
                    ridged_fbm_grad(q * 1.75 + V(-0.9, 1.4, 2.2))
                } else {
                    (ridged_fbm(q * 1.75 + V(-0.9, 1.4, 2.2)), V::default())
                };
                let crack = smoothstep(0.75, 0.94, crack_raw);
                let seam_at = |qq: V| {
                    if !joints {
                        return 1.;
                    }
                    let uu = qq.dot(axes.0);
                    let vv = qq.dot(axes.1);
                    let joint_u = ((uu / 1.8) - (uu / 1.8).round()).abs() * 1.8;
                    let joint_v = ((vv / 2.2) - (vv / 2.2).round()).abs() * 2.2;
                    (joint_u.min(joint_v) / 0.006).clamp(0., 1.)
                };
                let seam = seam_at(q);
                // Asphalt (mirrored in GLSL eval_proc): fine stones in a dark binder, oxidised and resealed patches.
                let asphalt = !joints;
                // shortcut: fades the finest relief by bump scale only (no pixel footprint here); upgrade with ray differentials.
                let micro = if asphalt {
                    (2.0 / scale).clamp(0.35, 1.)
                } else {
                    1.
                };
                let (stones, stones_g) = if asphalt {
                    let agg_arg = q * 44. + V(3.7, -0.4, 1.6);
                    let (agg, agg_g) = if need_bump {
                        noise_grad(agg_arg)
                    } else {
                        (noise(agg_arg), V::default())
                    };
                    let sf = agg * 0.7 + sand * 0.3;
                    (
                        smoothstep(0.56, 0.78, sf),
                        (agg_g * (44. * 0.7) + sand_g * (28. * 0.3))
                            * smoothstep_deriv(0.56, 0.78, sf),
                    )
                } else {
                    (0., V::default())
                };
                let oxid = smoothstep(0.40, 0.80, blotch);
                let reseal = if asphalt {
                    smoothstep(0.64, 0.70, noise(q * 0.45 + V(-4.2, 0.8, 2.9)))
                } else {
                    0.
                };
                let mold_mask = if asphalt {
                    0.
                } else {
                    smoothstep(0.42, 0.76, blotch)
                };
                let mold = 1. - wear * 0.44 * mold_mask;
                let crack_dark = 1. - wear * 0.42 * crack;
                let mut dry_tone = if asphalt {
                    (0.74 + 0.12 * mottle + 0.05 * grit + 0.22 * stones)
                        * (1. + wear * 0.16 * oxid)
                        * (1. - 0.16 * reseal)
                        * (1. - wear * 0.30 * crack)
                } else {
                    (0.78 + 0.22 * blotch + 0.14 * mottle + 0.08 * sand + 0.04 * grit)
                        * mold
                        * crack_dark
                        * (0.64 + 0.36 * seam)
                };
                let y_w = q.1 / scale;
                if !wet {
                    if is_horiz {
                        let leak =
                            smoothstep(0.50, 0.78, fbm5(V(q.0 * 1.1 + 1.9, q.1, q.2 * 0.9 - 1.4)));
                        let pit = smoothstep(0.76, 0.90, noise(q * 18.) * 0.6 + fbm(q * 4.5) * 0.4);
                        dry_tone *= (1. - wear * 0.34 * leak) * (1. - wear * 0.18 * pit);
                    } else {
                        let sw = warp(q * 0.8);
                        let runoff = noise(V(u * 6.5 + sw.0 * 1.5, q.1 * 0.22, v * 0.35));
                        let bottom_grime = 1. - smoothstep(0.0, 0.45, y_w.max(0.));
                        dry_tone *= 1.
                            - wear * (0.30 * smoothstep(0.46, 0.85, runoff) + 0.24 * bottom_grime);
                    }
                }
                let mut rgb = [
                    base_color[0] * dry_tone * (1. - wear * 0.08 * mold_mask),
                    base_color[1] * dry_tone * (1. - wear * 0.04 * mold_mask),
                    base_color[2] * dry_tone * (1. - wear * 0.12 * mold_mask),
                ];
                let mut rough_val = if asphalt {
                    base_rough + wear * 0.08 * oxid - 0.06 * reseal - 0.06 * micro * stones
                        + 0.06 * crack
                } else {
                    base_rough + (0.60 - blotch) * 0.14 + 0.08 * crack
                }
                .clamp(0.10, 0.98);
                let base_h = 0.0018 * sand + 0.0007 * micro * grit + 0.0014 * mottle
                    - 0.0042 * crack
                    + 0.0020 * seam
                    + 0.0016 * micro * stones;
                let mut dh_dq = if need_bump {
                    let seam_dt = (seam_at(q + t * eps) - seam) / eps;
                    let seam_db = (seam_at(q + b * eps) - seam) / eps;
                    let crack_g = crack_raw_g * (smoothstep_deriv(0.75, 0.94, crack_raw) * 1.75);
                    sand_g * (0.0018 * 28.)
                        + grit_g * (0.0007 * 64. * micro)
                        + mottle_g * (0.0014 * 3.4)
                        - crack_g * 0.0042
                        + (t * seam_dt + b * seam_db) * 0.0020
                        + stones_g * (0.0016 * micro)
                } else {
                    V::default()
                };
                if wet {
                    let pw_off = warp(q * 0.62) * 0.42;
                    let pw = q + pw_off;
                    let pf_arg = V(pw.0 * 0.50 + 2.4, pw.1 * 0.28, pw.2 * 0.58 - 1.3);
                    let (pf_raw, pf_raw_g) = if need_bump {
                        fbm5_grad(pf_arg)
                    } else {
                        (fbm5(pf_arg), V::default())
                    };
                    // Ragged shorelines plus a slow regional shift so puddle clusters differ.
                    let edge_arg = q * 11. + V(0.7, -1.9, 3.3);
                    let region_arg = q * 0.17 + V(5.1, -2.7, 1.9);
                    let ((edge_n, edge_g), (region, region_g)) = if need_bump {
                        (noise_grad(edge_arg), noise_grad(region_arg))
                    } else {
                        (
                            (noise(edge_arg), V::default()),
                            (noise(region_arg), V::default()),
                        )
                    };
                    // Asphalt: pools gather in the mottle lows, sparser, only on flat ground.
                    let sink = if asphalt { 0.14 } else { 0. };
                    let puddle_field = pf_raw + (edge_n - 0.5) * 0.10 - (region - 0.5) * 0.16
                        + (0.5 - mottle) * sink;
                    let thresh = if asphalt {
                        0.70 - wetness * 0.32
                    } else {
                        0.61 - wetness * 0.35
                    };
                    let pool_k = if asphalt && !is_horiz { 0. } else { 1. };
                    let wet_core = pool_k * smoothstep(thresh, thresh + 0.22, puddle_field);
                    let damp_film = smoothstep(thresh - 0.22, thresh + 0.12, puddle_field);
                    let wet_rim = damp_film * (1. - wet_core);
                    // Wet asphalt darkens deeply but its shoulder stays diffuse (no glossy bands).
                    let (dk_core, dk_film, film_rough, pool_rough) = if asphalt {
                        (0.26, 0.34, 0.46, 0.05 + 0.05 * edge_n)
                    } else {
                        (0.30, 0.16, 0.34, 0.045)
                    };
                    let water_darken =
                        1. - dk_core * wet_core - dk_film * damp_film - 0.10 * wet_rim;
                    rgb = rgb.map(|c| c * water_darken);
                    let damp_rough = (rough_val
                        + (film_rough - rough_val) * damp_film
                        + (0.5 - mottle) * 0.10
                        + (sand - 0.5) * 0.12)
                        .clamp(0.18, 0.94);
                    rough_val = damp_rough + (pool_rough - damp_rough) * wet_core;
                    if need_bump {
                        let pf_g = V(pf_raw_g.0 * 0.50, pf_raw_g.1 * 0.28, pf_raw_g.2 * 0.58)
                            + edge_g * (11. * 0.10)
                            - region_g * (0.17 * 0.16)
                            - mottle_g * (3.4 * sink);
                        let wc_g =
                            pf_g * (pool_k * smoothstep_deriv(thresh, thresh + 0.22, puddle_field));
                        let df_g =
                            pf_g * smoothstep_deriv(thresh - 0.22, thresh + 0.12, puddle_field);
                        let wr_g = df_g * (1. - wet_core) - wc_g * damp_film;
                        let a = 1. - 0.84 * wet_core;
                        let bm = 1. - 0.32 * damp_film;
                        dh_dq = dh_dq * (a * bm)
                            - wc_g * (0.84 * base_h * bm)
                            - df_g * (0.32 * base_h * a)
                            - wr_g * 0.0005;
                    }
                }
                Eval {
                    rgb,
                    rough: rough_val.clamp(0.03, 1.),
                    dh_dq,
                    metal: None,
                    emit: None,
                }
            }
            Shader::WeatheredWall => {
                let y_w = q.1 / scale;
                let sw = warp(q * 0.85);
                let stain_arg = V(
                    q.0 * 1.15 + sw.0 * 0.42,
                    q.1 * 0.34,
                    q.2 * 1.15 + sw.2 * 0.42,
                );
                let (stain_field, stain_raw_g) = if need_bump {
                    fbm5_grad(stain_arg)
                } else {
                    (fbm5(stain_arg), V::default())
                };
                let streak_b = noise(V(u * 4.8 + sw.0 * 1.2, q.1 * 0.24, v * 0.25));
                let streak_f = noise(V(u * 14. + sw.0 * 1.8, q.1 * 0.40, v * 0.4));
                let (fine, fine_g) = if need_bump {
                    noise_grad(q * 38.)
                } else {
                    (noise(q * 38.), V::default())
                };
                let (grit_w, grit_g) = if need_bump {
                    noise_grad(q * 92.)
                } else {
                    (noise(q * 92.), V::default())
                };
                let (crack_raw, crack_raw_g) = if need_bump {
                    ridged_fbm_grad(q * 2.2 + V(2.1, -0.7, 1.3))
                } else {
                    (ridged_fbm(q * 2.2 + V(2.1, -0.7, 1.3)), V::default())
                };
                let crack = smoothstep(0.77, 0.95, crack_raw);
                let pw_off = warp(q * 0.95) * 0.28;
                let pw = q + pw_off;
                let mp_arg = V(pw.0 * 1.45 + 3.7, pw.1 * 1.65, pw.2 * 1.45 - 2.4);
                let (macro_peel, mp_raw_g) = if need_bump {
                    fbm5_grad(mp_arg)
                } else {
                    (fbm5(mp_arg), V::default())
                };
                let (fracture, frac_raw_g) = if need_bump {
                    ridged_fbm_grad(q * 3.6 + V(-1.2, 0.9, 2.1))
                } else {
                    (ridged_fbm(q * 3.6 + V(-1.2, 0.9, 2.1)), V::default())
                };
                let (chip_teeth, teeth_g) = if need_bump {
                    noise_grad(q * 36.)
                } else {
                    (noise(q * 36.), V::default())
                };
                // Plaster pores: sparse pits from the unused fine grit octave.
                let pore = smoothstep(0.60, 0.82, grit_w);
                // Patchy runoff gate so streaks don't tile the whole wall uniformly.
                let rgate = smoothstep(0.35, 0.70, noise(V(u * 1.9 + 5.3, q.1 * 0.12, v * 0.2)));
                // Fine term ragged-izes peel edges (less cartoon outline).
                let flake_signal = macro_peel
                    + (fracture - 0.5) * 0.30
                    + (chip_teeth - 0.5) * 0.14
                    + (fine - 0.5) * 0.06;
                let dado_y = self.dado_height.unwrap_or(self.shader.default_dado());
                let is_dado =
                    self.secondary_color.is_some() && y_w < dado_y + (macro_peel - 0.5) * 0.035;
                let damp_zone = (1. - smoothstep(0.0, 0.42, y_w.max(0.))) * 0.16
                    + (1. - smoothstep(0.0, 0.13, (y_w - dado_y).abs())) * 0.13
                    + smoothstep(2.35, 2.75, y_w) * 0.12;
                let cut = (0.83 - wear * 0.13 - damp_zone).clamp(0.55, 0.90);
                // Peeling fades in with wear: none at 0, full at 1 (spatially constant).
                let peel_amt = smoothstep(0., 1., wear);
                let peel_raw = smoothstep(cut, cut + 0.030, flake_signal);
                let lip_lo = smoothstep(cut - 0.024, cut, flake_signal);
                let peel = peel_raw * peel_amt;
                let lip = lip_lo * (1. - peel_raw) * peel_amt;
                let undercut = smoothstep(cut, cut + 0.032, flake_signal)
                    * (1. - smoothstep(cut + 0.032, cut + 0.068, flake_signal))
                    * peel_amt;
                let paint_rgb = if is_dado {
                    self.secondary_color.unwrap_or(base_color)
                } else {
                    base_color
                };
                let rising_damp = 1. - wear * 0.32 * (1. - smoothstep(0.0, 0.35, y_w.max(0.)));
                let ceil_soot = 1. - wear * 0.24 * smoothstep(2.38, 2.76, y_w);
                let stain_k = wear * smoothstep(0.46, 0.80, stain_field);
                let drip = (1.
                    - wear
                        * (0.20 * smoothstep(0.46, 0.84, streak_b)
                            + 0.14 * smoothstep(0.48, 0.86, streak_f))
                        * (0.35 + 0.65 * rgate)
                        * (0.65 + 0.35 * (1. - smoothstep(0.0, 1.4, (y_w - 0.5).max(0.)))))
                    * rising_damp
                    * ceil_soot;
                let crack_dark = 1. - wear * 0.30 * crack;
                let exposed_base = if is_dado {
                    [0.18, 0.19, 0.17]
                } else {
                    [0.24, 0.23, 0.20]
                };
                let mortar_grit = 0.72 + 0.26 * fbm(q * 8.5) + 0.14 * noise(q * 52.);
                let mut rgb = [0.; 3];
                let stain_tint = [0.82, 0.80, 0.64];
                for i in 0..3 {
                    let coated = paint_rgb[i]
                        * (0.86 + 0.16 * stain_field)
                        * (0.96 + 0.08 * fine)
                        * (1. - stain_k * (1. - stain_tint[i]) * 0.75)
                        * drip
                        * crack_dark
                        * (1. - 0.07 * pore)
                        + 0.02 * lip * paint_rgb[i].max(0.15);
                    // Paint residue in the exposed plaster softens the flat two-tone look.
                    let under = (exposed_base[i] + (paint_rgb[i] * 0.75 - exposed_base[i]) * 0.35)
                        * mortar_grit
                        * crack_dark
                        * rising_damp
                        * (1. - 0.34 * undercut)
                        * (1. - 0.10 * pore);
                    rgb[i] = (coated + (under - coated) * peel).clamp(0., 1.);
                    if self.color.is_some() {
                        rgb[i] = rgb[i] * 0.85 + base_color[i] * 0.15;
                    }
                }
                let coat_rough = if is_dado {
                    (base_rough * 0.66).clamp(0.28, 0.88)
                } else {
                    base_rough
                };
                let rough_val = (coat_rough
                    + (0.94 - coat_rough) * peel
                    + 0.12 * (1. - drip)
                    + 0.08 * crack
                    + (fine - 0.5) * 0.10
                    + (stain_field - 0.5) * 0.10
                    + (macro_peel - 0.5) * 0.06
                    + 0.05 * pore)
                    .clamp(0.05, 1.);
                let dh_dq = if need_bump {
                    let stain_g = V(
                        stain_raw_g.0 * 1.15,
                        stain_raw_g.1 * 0.34,
                        stain_raw_g.2 * 1.15,
                    );
                    let mp_g = V(mp_raw_g.0 * 1.45, mp_raw_g.1 * 1.65, mp_raw_g.2 * 1.45);
                    let crack_g = crack_raw_g * (smoothstep_deriv(0.77, 0.95, crack_raw) * 2.2);
                    let flake_g = mp_g
                        + frac_raw_g * (0.30 * 3.6)
                        + teeth_g * (0.14 * 36.)
                        + fine_g * (0.06 * 38.);
                    let mut damp_dy = 0.0;
                    if y_w > 0. {
                        damp_dy += -smoothstep_deriv(0.0, 0.42, y_w) * 0.16;
                    }
                    let dy_dado = y_w - dado_y;
                    if dy_dado.abs() > 1e-9 {
                        damp_dy +=
                            -smoothstep_deriv(0.0, 0.13, dy_dado.abs()) * 0.13 * dy_dado.signum();
                    }
                    damp_dy += smoothstep_deriv(2.35, 2.75, y_w) * 0.12;
                    let cut_unclamped = 0.83 - wear * 0.13 - damp_zone;
                    let cut_g = if (0.55..0.90).contains(&cut_unclamped) {
                        V(0., -damp_dy / scale, 0.)
                    } else {
                        V::default()
                    };
                    let d_peel_arg = flake_g - cut_g;
                    let peel_raw_g = d_peel_arg * smoothstep_deriv(cut, cut + 0.030, flake_signal);
                    let lip_lo_g = d_peel_arg * smoothstep_deriv(cut - 0.024, cut, flake_signal);
                    let peel_g = peel_raw_g * peel_amt;
                    let lip_g = (lip_lo_g * (1. - peel_raw) - peel_raw_g * lip_lo) * peel_amt;
                    let pore_g = grit_g * (92. * smoothstep_deriv(0.60, 0.82, grit_w));
                    // Multi-scale relief: trowel undulation (mp), mid render (fracture), pores.
                    fine_g * (0.0011 * 38.) + grit_g * (0.0005 * 92.) - peel_g * 0.0024
                        + lip_g * 0.0018
                        - crack_g * 0.0022
                        + stain_g * 0.0007
                        + mp_g * 0.0009
                        + frac_raw_g * (0.0004 * 3.6)
                        - pore_g * 0.0006
                } else {
                    V::default()
                };
                Eval {
                    rgb,
                    rough: rough_val,
                    dh_dq,
                    metal: None,
                    emit: None,
                }
            }
            Shader::BrushedMetal => {
                let vert_grain = axes.1.1 > 0.5;
                let (bu, bv, ax_u, ax_v) = if vert_grain {
                    (v, u, axes.1, axes.0)
                } else {
                    (u, v, axes.0, axes.1)
                };
                let brush_arg = V(bu * 145. + 0.137, bv * 5.5, q.2 * 14.);
                let (brush, brush_g) = if need_bump {
                    noise_grad(brush_arg)
                } else {
                    (noise(brush_arg), V::default())
                };
                let grain_arg = V(bu * 230. + 0.271, bv * 11., q.0 * 6.);
                let (grain, grain_g) = if need_bump {
                    noise_grad(grain_arg)
                } else {
                    (noise(grain_arg), V::default())
                };
                let _ = grain;
                let sc_arg = V((u + v * 0.65) * 18., (v - u * 0.65) * 2.5, q.2 * 8.);
                let (sc_raw, sc_raw_g) = if need_bump {
                    ridged_grad(sc_arg)
                } else {
                    (ridged(sc_arg), V::default())
                };
                let scratch = smoothstep(0.84, 0.97, sc_raw);
                let smudge = fbm5(q * 2.4 + V(-1.4, 0.8, 2.5));
                let patina = 1. - wear * 0.38 * smoothstep(0.42, 0.78, smudge);
                let tone = (0.84 + 0.20 * brush + 0.06 * grain) * patina * (1. + 0.14 * scratch);
                let rust = wear * 0.30 * smoothstep(0.56, 0.86, smudge);
                let mut rgb = base_color.map(|c| c * tone);
                rgb[0] = (rgb[0] + rust * 0.08).min(1.);
                rgb[1] = (rgb[1] * (1. - rust * 0.24)).max(0.);
                rgb[2] = (rgb[2] * (1. - rust * 0.38)).max(0.);
                let rough_val = (base_rough
                    + (0.5 - brush) * 0.14
                    + wear * 0.24 * smoothstep(0.46, 0.82, smudge)
                    - 0.10 * scratch)
                    .clamp(0.14, 0.68);
                let dh_dq = if need_bump {
                    let b_q = ax_u * (brush_g.0 * 145.)
                        + ax_v * (brush_g.1 * 5.5)
                        + V(0., 0., brush_g.2 * 14.);
                    let g_q = ax_u * (grain_g.0 * 230.)
                        + ax_v * (grain_g.1 * 11.)
                        + V(grain_g.2 * 6., 0., 0.);
                    let sd = smoothstep_deriv(0.84, 0.97, sc_raw);
                    let sc_q = ((axes.0 + axes.1 * 0.65) * (sc_raw_g.0 * 18.)
                        + (axes.1 - axes.0 * 0.65) * (sc_raw_g.1 * 2.5)
                        + V(0., 0., sc_raw_g.2 * 8.))
                        * sd;
                    b_q * 0.0005 + g_q * 0.00025 - sc_q * 0.0009
                } else {
                    V::default()
                };
                Eval {
                    rgb,
                    rough: rough_val,
                    dh_dq,
                    metal: None,
                    emit: None,
                }
            }
            Shader::PaintedMetal => {
                let y_w = q.1 / scale;
                let dust = fbm5(q * 2.3 + V(0.7, -1.5, 2.9));
                let (enamel, enamel_g) = if need_bump {
                    noise_grad(q * 58.)
                } else {
                    (noise(q * 58.), V::default())
                };
                let sw = warp(q * 1.1);
                let rain = noise(V(u * 8. + sw.0 * 1.4, q.1 * 0.35, v * 0.3));
                let handle_smudge = (1. - smoothstep(0.0, 0.38, (y_w - 1.05).abs()))
                    * smoothstep(0.44, 0.78, fbm(q * 4.2));
                let sc_arg = V((u + v * 0.7) * 38., (v - u * 0.7) * 16., q.2 * 12.);
                let (sc_raw, sc_raw_g) = if need_bump {
                    ridged_grad(sc_arg)
                } else {
                    (ridged(sc_arg), V::default())
                };
                let scuff = smoothstep(0.90, 0.985, sc_raw);
                let (cs0, cs0_g) = if need_bump {
                    fbm5_grad(q * 3.2 + V(-2.1, 1.4, 0.8))
                } else {
                    (fbm5(q * 3.2 + V(-2.1, 1.4, 0.8)), V::default())
                };
                let (cs1, cs1_g) = if need_bump {
                    ridged_fbm_grad(q * 5.2 + V(1.3, -0.8, 2.2))
                } else {
                    (ridged_fbm(q * 5.2 + V(1.3, -0.8, 2.2)), V::default())
                };
                let chip_sig = cs0 * 0.74 + cs1 * 0.26;
                let edge_bias = (1. - smoothstep(0.0, 0.22, y_w.max(0.))) * 0.08
                    + (1. - smoothstep(0.0, 0.30, (y_w - 1.0).abs())) * 0.05;
                let chip_cut = (0.83 - wear * 0.10 - edge_bias).clamp(0.62, 0.90);
                let chip = smoothstep(chip_cut, chip_cut + 0.025, chip_sig);
                let dust_k = wear * smoothstep(0.45, 0.78, dust);
                let rust_k = wear * smoothstep(0.56, 0.85, rain) * 0.45;
                let paint_tone = (0.88 + 0.12 * enamel)
                    * (1. - dust_k * 0.26)
                    * (1. - wear * 0.28 * handle_smudge)
                    * (1. - rust_k * 0.45)
                    * (1. + 0.04 * scuff);
                let bare_steel = [0.09, 0.075, 0.068];
                let mut rgb = [0.; 3];
                for i in 0..3 {
                    let coated = (base_color[i] * paint_tone
                        + if i == 0 { rust_k * 0.06 } else { 0. })
                    .clamp(0., 1.);
                    let under = bare_steel[i] * (0.8 + 0.35 * enamel);
                    rgb[i] = coated + (under - coated) * chip;
                }
                let rough_val =
                    (base_rough + dust_k * 0.22 + wear * 0.18 * handle_smudge + chip * 0.26
                        - scuff * 0.05)
                        .clamp(0.14, 0.92);
                let metal_val = (base_metal * (1. - dust_k * 0.45) + chip * 0.38).clamp(0., 1.);
                let dh_dq = if need_bump {
                    let sc_q = ((axes.0 + axes.1 * 0.7) * (sc_raw_g.0 * 38.)
                        + (axes.1 - axes.0 * 0.7) * (sc_raw_g.1 * 16.)
                        + V(0., 0., sc_raw_g.2 * 12.))
                        * smoothstep_deriv(0.90, 0.985, sc_raw);
                    let mut edge_dy = 0.0;
                    if y_w > 0. {
                        edge_dy += -smoothstep_deriv(0.0, 0.22, y_w) * 0.08;
                    }
                    let dy_m = y_w - 1.0;
                    if dy_m.abs() > 1e-9 {
                        edge_dy += -smoothstep_deriv(0.0, 0.30, dy_m.abs()) * 0.05 * dy_m.signum();
                    }
                    let cut_unclamped = 0.83 - wear * 0.10 - edge_bias;
                    let cut_g = if (0.62..0.90).contains(&cut_unclamped) {
                        V(0., -edge_dy / scale, 0.)
                    } else {
                        V::default()
                    };
                    let sig_g = cs0_g * (0.74 * 3.2) + cs1_g * (0.26 * 5.2);
                    let chip_g =
                        (sig_g - cut_g) * smoothstep_deriv(chip_cut, chip_cut + 0.025, chip_sig);
                    enamel_g * (0.0005 * 58.) - chip_g * 0.0014 - sc_q * 0.00035
                } else {
                    V::default()
                };
                Eval {
                    rgb,
                    rough: rough_val,
                    dh_dq,
                    metal: Some(metal_val),
                    emit: None,
                }
            }
            Shader::BuildingFacade => {
                if is_horiz {
                    let (roof_tex, roof_g) = if need_bump {
                        fbm_grad(q * 0.45 + V(1.1, 0.0, -2.3))
                    } else {
                        (fbm(q * 0.45 + V(1.1, 0.0, -2.3)), V::default())
                    };
                    let roof_val = 0.72 + 0.38 * roof_tex;
                    Eval {
                        rgb: base_color.map(|c| c * roof_val),
                        rough: 0.92,
                        dh_dq: roof_g * (0.45 * 0.38 * 0.0015),
                        metal: Some(0.02),
                        emit: None,
                    }
                } else {
                    let bw = 3.2;
                    let fh = 2.85;
                    let facade_geom_h = |qq: V| {
                        let uc = qq.dot(axes.0) / bw;
                        let vc = qq.dot(axes.1) / fh;
                        let lu_q = uc - uc.floor();
                        let lv_q = vc - vc.floor();
                        if lu_q < 0.16 || lu_q > 0.84 || lv_q < 0.24 || lv_q > 0.84 {
                            return (0.010 * (if lv_q < 0.24 { 1.0 } else { 0.85 }), true);
                        }
                        let wuq = (lu_q - 0.16) / 0.68;
                        let wvq = (lv_q - 0.24) / 0.60;
                        if wuq < 0.05
                            || wuq > 0.95
                            || wvq < 0.06
                            || wvq > 0.94
                            || (wuq - 0.50).abs() < 0.025
                            || (wvq - 0.34).abs() < 0.022
                        {
                            (0.002, false)
                        } else {
                            (-0.007, false)
                        }
                    };
                    let u_cell = u / bw;
                    let v_cell = v / fh;
                    let bx = u_cell.floor() as i64;
                    let fy = v_cell.floor() as i64;
                    let lu = u_cell - u_cell.floor();
                    let lv = v_cell - v_cell.floor();
                    let face_id = if orig_n.0.abs() > orig_n.2.abs() {
                        if orig_n.0 > 0. { 1 } else { 2 }
                    } else if orig_n.2 > 0. {
                        3
                    } else {
                        4
                    };
                    let (gh0, on_wall) = facade_geom_h(q);
                    if on_wall {
                        let (w0, w0_g) = if need_bump {
                            fbm_grad(q * 0.55 + V(2.3, 1.1, -1.7))
                        } else {
                            (fbm(q * 0.55 + V(2.3, 1.1, -1.7)), V::default())
                        };
                        let (w1, w1_g) = if need_bump {
                            noise_grad(q * 4.5)
                        } else {
                            (noise(q * 4.5), V::default())
                        };
                        let wall_tex = 0.78 + 0.28 * w0 + 0.08 * w1;
                        let undercut = if lv > 0.76 && lv <= 0.84 && lu > 0.16 && lu < 0.84 {
                            0.62
                        } else {
                            1.0
                        };
                        let dh_dq = if need_bump {
                            let gt = (facade_geom_h(q + t * eps).0 - gh0) / eps;
                            let gb = (facade_geom_h(q + b * eps).0 - gh0) / eps;
                            (w0_g * (0.28 * 0.55) + w1_g * (0.08 * 4.5)) * 0.0012
                                + (t * gt + b * gb)
                        } else {
                            V::default()
                        };
                        Eval {
                            rgb: base_color.map(|c| c * wall_tex * undercut),
                            rough: 0.90,
                            dh_dq,
                            metal: Some(0.04),
                            emit: None,
                        }
                    } else {
                        let wu = (lu - 0.16) / 0.68;
                        let wv = (lv - 0.24) / 0.60;
                        let dh_dq = if need_bump {
                            let gt = (facade_geom_h(q + t * eps).0 - gh0) / eps;
                            let gb = (facade_geom_h(q + b * eps).0 - gh0) / eps;
                            t * gt + b * gb
                        } else {
                            V::default()
                        };
                        if wu < 0.05
                            || wu > 0.95
                            || wv < 0.06
                            || wv > 0.94
                            || (wu - 0.50).abs() < 0.025
                            || (wv - 0.34).abs() < 0.022
                        {
                            Eval {
                                rgb: [0.012, 0.014, 0.018],
                                rough: 0.55,
                                dh_dq,
                                metal: Some(0.35),
                                emit: None,
                            }
                        } else {
                            let h0 = cell_hash(bx, fy, face_id);
                            let h1 = cell_hash(bx + 17, fy * 3 - 5, face_id + 11);
                            let h2 = cell_hash(bx - 29, fy * 7 + 13, face_id + 23);
                            let lit_prob = wear.clamp(0.02, 0.65);
                            if h0 < lit_prob {
                                let tint = if h1 < 0.52 {
                                    [1.00, 0.68, 0.30]
                                } else if h1 < 0.80 {
                                    [0.95, 0.86, 0.64]
                                } else {
                                    [0.42, 0.64, 0.98]
                                };
                                let curtain = 0.70
                                    + 0.30
                                        * ((wu * 9.0 + h2 * std::f64::consts::TAU).sin() * 0.5
                                            + 0.5);
                                let lamp_grad = 0.58 + 0.52 * wv;
                                let power = (0.55 + 0.85 * h2) * curtain * lamp_grad;
                                let em = tint.map(|c| c * power);
                                Eval {
                                    rgb: tint.map(|c| c * 0.24 * curtain),
                                    rough: 0.18,
                                    dh_dq,
                                    metal: Some(0.0),
                                    emit: Some(em),
                                }
                            } else {
                                Eval {
                                    rgb: [0.015, 0.026, 0.045],
                                    rough: 0.14,
                                    dh_dq,
                                    metal: Some(0.10),
                                    emit: None,
                                }
                            }
                        }
                    }
                }
            }
            Shader::WeatheredMetal => {
                let seam_at = |qq: V| {
                    let uu = qq.dot(axes.0);
                    let vv = qq.dot(axes.1);
                    let ju = ((uu / 1.4) - (uu / 1.4).round()).abs() * 1.4;
                    let jv = ((vv / 1.8) - (vv / 1.8).round()).abs() * 1.8;
                    (ju.min(jv) / 0.012).clamp(0.0, 1.0)
                };
                let seam = seam_at(q);
                let row_id = (v / 1.8).floor();
                let below = (v / 1.8 - row_id).clamp(0.0, 1.0);
                let drip = smoothstep(0.54, 0.80, noise(V(u * 4.2, row_id * 2.7, q.2 * 0.5)))
                    * smoothstep(0.65, 0.0, below);
                let rust_run = smoothstep(0.58, 0.78, noise(V(u * 1.1, row_id, 0.4)))
                    * smoothstep(0.75, 0.0, below);
                let rust_bleed = smoothstep(0.62, 0.80, noise(V(u * 6.5, v * 2.1, 1.7)))
                    * smoothstep(0.45, 0.0, below);
                let grime = (wear * (0.45 * drip + 0.25 * (1.0 - seam))).clamp(0.0, 0.85);
                let rust = (wear * (0.72 * rust_run + 0.55 * rust_bleed)).clamp(0.0, 0.90);
                let dust = if orig_n.1 > 0.45 {
                    wear * smoothstep(0.45, 0.75, orig_n.1) * 0.32
                } else {
                    0.0
                };
                let (grain, grain_g) = if need_bump {
                    fbm_grad(q * 6.0)
                } else {
                    (fbm(q * 6.0), V::default())
                };
                let tone = (0.90 + 0.16 * grain) * (0.58 + 0.42 * seam) * (1.0 - grime * 0.50);
                let rust_col = [
                    base_color[0] * 0.68 + 0.22 * rust_bleed,
                    base_color[1] * 0.39 + 0.08 * rust_bleed,
                    base_color[2] * 0.22,
                ];
                let dust_col = [0.44, 0.40, 0.34];
                let rgb = std::array::from_fn(|k| {
                    let c0 = base_color[k] * tone;
                    let c1 = c0 + (rust_col[k] - c0) * rust;
                    (c1 + (dust_col[k] - c1) * dust).clamp(0.0, 1.0)
                });
                let rough_val =
                    (base_rough + rust * 0.52 + grime * 0.25 + dust * 0.40).clamp(0.14, 0.95);
                let metal_val =
                    (base_metal * (1.0 - rust * 0.90) * (1.0 - dust * 0.65)).clamp(0.0, 1.0);
                let dh_dq = if need_bump {
                    let eps = 0.004;
                    let sdt = (seam_at(q + t * eps) - seam) / eps;
                    let sdb = (seam_at(q + b * eps) - seam) / eps;
                    grain_g * (0.0012 * 6.0) + (t * sdt + b * sdb) * 0.0024
                } else {
                    V::default()
                };
                Eval {
                    rgb,
                    rough: rough_val,
                    dh_dq,
                    metal: Some(metal_val),
                    emit: None,
                }
            }
            Shader::Terrain => {
                let steep = smoothstep(0.32, 0.72, 1.0 - orig_n.1);
                let bed_warp = noise(world_p * 0.015) * 6.0;
                let z_bed = world_p.1
                    + 16.0 * (world_p.0 * 0.0019).sin()
                    + 10.0 * (world_p.2 * 0.0016).sin()
                    + bed_warp;
                let form = noise(V(z_bed * 0.0085, world_p.0 * 0.0004, world_p.2 * 0.0004));
                let led = 0.5
                    + 0.5
                        * (std::f64::consts::TAU
                            * (z_bed / 28.0
                                + 0.25 * noise(V(world_p.0 * 0.003, 0.0, world_p.2 * 0.003))))
                        .sin();
                let band_mod = (0.88 + 0.18 * form + (0.08 * led - 0.04)) * wear + (1.0 - wear);
                let soil_det = 0.84 + 0.30 * fbm(world_p * 0.16);
                let soil_rgb = [
                    base_color[0] * soil_det,
                    base_color[1] * soil_det,
                    base_color[2] * soil_det,
                ];
                let rock_src = self.secondary_color.unwrap_or(DEFAULT_TERRAIN_ROCK);
                let varnish = 1.0
                    - 0.24
                        * smoothstep(0.60, 0.90, steep)
                        * smoothstep(
                            0.45,
                            0.80,
                            noise(V(world_p.0 * 0.08, world_p.1 * 0.01, world_p.2 * 0.08)),
                        );
                let rock_rgb = rock_src.map(|c| c * band_mod * varnish);
                let mut rgb = std::array::from_fn(|k| {
                    soil_rgb[k] + (rock_rgb[k] - soil_rgb[k]) * (0.15 + steep * 0.70)
                });
                let mut rough_val = base_rough + steep * 0.05;
                let snow_line = self.dado_height.unwrap_or(self.shader.default_dado());
                if snow_line > 1.0 {
                    let ragged = (fbm(V(world_p.0 * 0.006, 0.0, world_p.2 * 0.006)) - 0.5) * 45.0;
                    let snow_h = snow_line + ragged;
                    let snow = smoothstep(snow_h - 14.0, snow_h + 18.0, world_p.1)
                        * smoothstep(0.42, 0.72, orig_n.1)
                        * 0.5;
                    let snow_col = [0.70, 0.72, 0.76];
                    for (k, c) in rgb.iter_mut().enumerate() {
                        *c = *c + (snow_col[k] - *c) * snow;
                    }
                    rough_val = rough_val + (0.62 - rough_val) * snow;
                }
                let dh_dq = if need_bump {
                    fbm_grad(world_p * 0.24).1 * 0.0018
                } else {
                    V::default()
                };
                Eval {
                    rgb,
                    rough: rough_val.clamp(0.1, 0.98),
                    dh_dq,
                    metal: Some(0.0),
                    emit: None,
                }
            }
            Shader::Foliage => {
                let h0 = noise(world_p * 4.5 + V(1.3, 0.7, -2.1));
                let br = 0.82 + 0.36 * h0;
                let warm = wear * smoothstep(0.55, 0.90, h0) * 0.45;
                let rgb = [
                    (base_color[0] * br * (1.0 + warm * 0.35)).clamp(0.0, 1.0),
                    (base_color[1] * br * (1.0 - warm * 0.12)).clamp(0.0, 1.0),
                    (base_color[2] * br * (1.0 - warm * 0.35)).clamp(0.0, 1.0),
                ];
                let dh_dq = if need_bump {
                    fbm_grad(q * 7.5).1 * 0.0012
                } else {
                    V::default()
                };
                Eval {
                    rgb,
                    rough: (base_rough + (h0 - 0.5) * 0.18).clamp(0.35, 0.92),
                    dh_dq,
                    metal: Some(0.0),
                    emit: None,
                }
            }
            Shader::InteriorWindow => {
                let d = V(
                    -eye.dot(axes.0),
                    -eye.dot(axes.1),
                    eye.dot(orig_n).abs().max(0.05),
                );
                let room = cell_hash(u.floor() as i64, v.floor() as i64, 7);
                let k = interior_window_light(u - u.floor(), v - v.floor(), d, wear, room);
                let light = self.secondary_color.unwrap_or(DEFAULT_INTERIOR_LIGHT);
                Eval {
                    rgb: base_color.map(|c| c * 0.08),
                    rough: base_rough,
                    dh_dq: V::default(),
                    metal: Some(0.0),
                    emit: Some(light.map(|c| c * k)),
                }
            }
            _ => unreachable!(),
        };
        let _ = world_p;
        surface.base = ev.rgb;
        surface.rough = ev.rough;
        if let Some(m) = ev.metal {
            surface.metal = m;
        }
        if self.emission.is_none()
            && let Some(em) = ev.emit
        {
            surface.emission = em;
        }
        if need_bump {
            let dt = (ev.dh_dq.dot(t) * strength).clamp(-0.85, 0.85);
            let db = (ev.dh_dq.dot(b) * strength).clamp(-0.85, 0.85);
            *n = (*n - (t * dt + b * db)).unit();
        }
    }
}
/// `interior_window` light gain at pane cell coords (fu, fv) in 0..1 (v up), looking along `d` =
/// (along u, along v, into the room; d.2 > 0): a 1-cell-deep box room lit from the ceiling, with
/// corner occlusion, a mid-room furniture silhouette, semi-sheer curtains closing from both sides by
/// `curtain` (0..1) hung 0.08 behind the glass, and a recessed cell frame. `room` (0..1) varies
/// brightness and furniture position per cell. Mirrors GLSL eval_proc sh == 16.
fn interior_window_light(fu: f64, fv: f64, d: V, curtain: f64, room: f64) -> f64 {
    let exit = |f: f64, d: f64| {
        if d > 0. {
            (1. - f) / d
        } else if d < 0. {
            -f / d
        } else {
            1e9
        }
    };
    let (tx, ty, tz) = (exit(fu, d.0), exit(fv, d.1), 1. / d.2);
    let t = tx.min(ty).min(tz);
    let (hx, hy, hz) = (fu + d.0 * t, fv + d.1 * t, d.2 * t);
    let wall = if t == tz {
        0.55 * (0.55 + 0.45 * hy)
    } else if t == tx {
        0.4 * (0.6 + 0.4 * hy)
    } else if d.1 > 0. {
        0.7 + 0.6 * (1. - ((hx - 0.5) * (hx - 0.5) + (hz - 0.5) * (hz - 0.5)) * 4.).max(0.)
    } else {
        0.22
    };
    // Room-corner occlusion: the hit's second-nearest box face (window side z=0 is open, not a wall).
    let (ex, ey, ez) = (hx.min(1. - hx), hy.min(1. - hy), 1. - hz);
    let occ_e = ex + ey + ez - ex.min(ey).min(ez) - ex.max(ey).max(ez);
    let mut lit =
        wall * (0.55 + 0.45 * smoothstep(0., 0.35, occ_e)) * (1. - 0.45 * hz) * (0.7 + 0.5 * room);
    // Dim furniture silhouette standing mid-room: a second parallax layer between glass and back wall.
    let tp = 0.45 / d.2;
    if tp < t {
        let (px, py) = (fu + d.0 * tp, fv + d.1 * tp);
        let m = (1. - smoothstep(0.30, 0.32, py))
            * (1. - smoothstep(0.18, 0.20, (px - 0.2 - 0.6 * room).abs()));
        lit += (0.06 + 0.3 * py - lit) * m;
    }
    let cx = (fu + d.0 * (0.08 / d.2)).clamp(0., 1.);
    // 0.54: fully closed panels overlap past the soft 0.04 edge, leaving no centre gap
    let half = 0.54 * curtain.clamp(0., 1.);
    let mask =
        (1. - smoothstep(half - 0.04, half, cx)).max(smoothstep(1. - half, 1. - half + 0.04, cx));
    let fold = 0.8 + 0.2 * (cx * 31. + 2. * (cx * 7.).sin()).sin();
    // Semi-sheer: the fabric glows with scattered backlight yet still transmits ~45% of the room.
    lit = lit * (1. - 0.55 * mask) + 0.22 * fold * mask;
    // Recessed frame: mullion edge at the glass plus its reveal 0.06 deep, which widens off-axis.
    let inset = |x: f64, y: f64| x.min(1. - x).min(y).min(1. - y);
    let reveal = inset(fu + d.0 * (0.06 / d.2), fv + d.1 * (0.06 / d.2));
    let frame = 1. - smoothstep(0.02, 0.04, inset(fu, fv).min(reveal));
    lit * (1. - 0.9 * frame)
}
/// Read-only CPU noise sampler for GPU parity tests.
#[allow(dead_code)]
pub(crate) fn sample_noise(p: V) -> f64 {
    noise(p)
}
/// Read-only CPU 3-octave FBM sampler for GPU parity tests.
#[allow(dead_code)]
pub(crate) fn sample_fbm(p: V) -> f64 {
    fbm(p)
}
/// Read-only CPU interior-window lighting sampler for GPU parity tests.
#[allow(dead_code)]
pub(crate) fn sample_interior_window_light(fu: f64, fv: f64, d: V, curtain: f64, room: f64) -> f64 {
    interior_window_light(fu, fv, d, curtain, room)
}
fn smoothstep(e0: f64, e1: f64, x: f64) -> f64 {
    let t = ((x - e0) / (e1 - e0)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}
fn smoothstep_deriv(e0: f64, e1: f64, x: f64) -> f64 {
    if x <= e0 || x >= e1 {
        0.
    } else {
        let span = e1 - e0;
        let t = (x - e0) / span;
        6. * t * (1. - t) / span
    }
}
fn noise(p: V) -> f64 {
    let [x, y, z] = p.a().map(|c| c.floor() as i64 as u32);
    let [u, v, w] = p.a().map(|c| {
        let f = c - c.floor();
        f * f * (3. - 2. * f)
    });
    let sample = |i: u32, j: u32, k: u32| {
        let mut h = x.wrapping_add(i).wrapping_mul(0x8da6b343)
            ^ y.wrapping_add(j).wrapping_mul(0xd8163841)
            ^ z.wrapping_add(k).wrapping_mul(0xcb1ab31f);
        h = (h ^ (h >> 16)).wrapping_mul(0x7feb352d);
        (h ^ (h >> 15)) as f64 / u32::MAX as f64
    };
    let lerp = |a: f64, b: f64, t: f64| a + (b - a) * t;
    let plane = |k| {
        lerp(
            lerp(sample(0, 0, k), sample(1, 0, k), u),
            lerp(sample(0, 1, k), sample(1, 1, k), u),
            v,
        )
    };
    lerp(plane(0), plane(1), w)
}
fn noise_grad(p: V) -> (f64, V) {
    let [x, y, z] = p.a().map(|c| c.floor() as i64 as u32);
    let [fx, fy, fz] = p.a().map(|c| c - c.floor());
    let u = fx * fx * (3. - 2. * fx);
    let v = fy * fy * (3. - 2. * fy);
    let w = fz * fz * (3. - 2. * fz);
    let du = 6. * fx * (1. - fx);
    let dv = 6. * fy * (1. - fy);
    let dw = 6. * fz * (1. - fz);
    let sample = |i: u32, j: u32, k: u32| {
        let mut h = x.wrapping_add(i).wrapping_mul(0x8da6b343)
            ^ y.wrapping_add(j).wrapping_mul(0xd8163841)
            ^ z.wrapping_add(k).wrapping_mul(0xcb1ab31f);
        h = (h ^ (h >> 16)).wrapping_mul(0x7feb352d);
        (h ^ (h >> 15)) as f64 / u32::MAX as f64
    };
    let lerp = |a: f64, b: f64, t: f64| a + (b - a) * t;
    let c000 = sample(0, 0, 0);
    let c100 = sample(1, 0, 0);
    let c010 = sample(0, 1, 0);
    let c110 = sample(1, 1, 0);
    let c001 = sample(0, 0, 1);
    let c101 = sample(1, 0, 1);
    let c011 = sample(0, 1, 1);
    let c111 = sample(1, 1, 1);
    let x0 = lerp(c000, c100, u);
    let x1 = lerp(c010, c110, u);
    let x2 = lerp(c001, c101, u);
    let x3 = lerp(c011, c111, u);
    let y0 = lerp(x0, x1, v);
    let y1 = lerp(x2, x3, v);
    let val = lerp(y0, y1, w);
    let dx0 = c100 - c000;
    let dx1 = c110 - c010;
    let dx2 = c101 - c001;
    let dx3 = c111 - c011;
    let gx = du * lerp(lerp(dx0, dx1, v), lerp(dx2, dx3, v), w);
    let gy = dv * lerp(x1 - x0, x3 - x2, w);
    let gz = dw * (y1 - y0);
    (val, V(gx, gy, gz))
}
pub(crate) fn fbm(p: V) -> f64 {
    (noise(p) + 0.5 * noise(p * 2.03) + 0.25 * noise(p * 4.11)) / 1.75
}
fn fbm_grad(p: V) -> (f64, V) {
    let (v0, g0) = noise_grad(p);
    let (v1, g1) = noise_grad(p * 2.03);
    let (v2, g2) = noise_grad(p * 4.11);
    (
        (v0 + 0.5 * v1 + 0.25 * v2) / 1.75,
        (g0 + g1 * (0.5 * 2.03) + g2 * (0.25 * 4.11)) * (1. / 1.75),
    )
}
fn fbm5(p: V) -> f64 {
    (noise(p)
        + 0.5 * noise(p * 2.03)
        + 0.25 * noise(p * 4.11)
        + 0.125 * noise(p * 8.17)
        + 0.0625 * noise(p * 16.31))
        / 1.9375
}
fn fbm5_grad(p: V) -> (f64, V) {
    let (v0, g0) = noise_grad(p);
    let (v1, g1) = noise_grad(p * 2.03);
    let (v2, g2) = noise_grad(p * 4.11);
    let (v3, g3) = noise_grad(p * 8.17);
    let (v4, g4) = noise_grad(p * 16.31);
    let val = (v0 + 0.5 * v1 + 0.25 * v2 + 0.125 * v3 + 0.0625 * v4) / 1.9375;
    let g =
        (g0 + g1 * (0.5 * 2.03) + g2 * (0.25 * 4.11) + g3 * (0.125 * 8.17) + g4 * (0.0625 * 16.31))
            * (1. / 1.9375);
    (val, g)
}
fn ridged(p: V) -> f64 {
    (1.0 - (2.0 * noise(p) - 1.0).abs()).powi(2)
}
fn ridged_grad(p: V) -> (f64, V) {
    let (n, g) = noise_grad(p);
    let r = 2.0 * n - 1.0;
    let t = 1.0 - r.abs();
    let s = if r == 0.0 { 0.0 } else { r.signum() };
    (t * t, g * (-4.0 * t * s))
}
fn ridged_fbm(p: V) -> f64 {
    (ridged(p)
        + 0.5 * ridged(p * 2.13 + V(3.7, -1.9, 2.3))
        + 0.25 * ridged(p * 4.31 - V(1.2, 4.1, -0.8)))
        / 1.75
}
fn ridged_fbm_grad(p: V) -> (f64, V) {
    let (v0, g0) = ridged_grad(p);
    let (v1, g1) = ridged_grad(p * 2.13 + V(3.7, -1.9, 2.3));
    let (v2, g2) = ridged_grad(p * 4.31 - V(1.2, 4.1, -0.8));
    (
        (v0 + 0.5 * v1 + 0.25 * v2) / 1.75,
        (g0 + g1 * (0.5 * 2.13) + g2 * (0.25 * 4.31)) * (1. / 1.75),
    )
}
fn warp(p: V) -> V {
    V(
        fbm(p + V(1.7, 9.2, 3.1)) - 0.5,
        fbm(p + V(8.3, 2.8, -4.5)) - 0.5,
        fbm(p + V(-3.4, 5.1, 7.2)) - 0.5,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn window_rays_reveal_different_parts_of_the_room() {
        let j = parse(
            br#"{"material_overrides":[{"match":"pane","shader":"interior_window","wear":0}]}"#,
        )
        .unwrap();
        let rules = Rule::parse(&j).unwrap();
        let pane = Finish::matched(&rules, ["pane", "", ""]).unwrap().unwrap();
        let sample = |eye| {
            let mut s = Surface::clay();
            let mut n = V(0., 0., 1.);
            pane.apply_view(&mut s, V(0.5, 0.5, 0.), &mut n, eye);
            s.emission
        };
        let front = sample(V(0., 0., 1.));
        assert!(front[0] > front[2]);
        assert_ne!(front, sample(V(0., -1., 1.).unit()));
    }

    #[test]
    fn window_room_has_occluded_corners_frame_and_sheer_curtain() {
        let d = V(0., 0., 1.);
        let mid = interior_window_light(0.5, 0.5, d, 0., 0.5);
        assert!(interior_window_light(0.15, 0.5, d, 0., 0.5) < mid);
        assert!(interior_window_light(0.01, 0.5, d, 0., 0.5) < mid * 0.2);
        // a closed sheer curtain still lets the room's brightness through
        assert!(
            interior_window_light(0.5, 0.5, d, 1., 1.) > interior_window_light(0.5, 0.5, d, 1., 0.)
        );
    }

    #[test]
    fn matching_and_uv_free_surface_finishes() {
        assert!(matches("?바닥*", "방바닥01"));
        let j=parse(br#"{"material_overrides":[{"match":"WALL","shader":"plaster","color":[0.6,0.7,0.8]},{"match":"curt?in*","shader":"fabric"},{"match":"floor","shader":"wood_plank"},{"match":"led","emissive":[0,8,2]},{"match":"*screen","shader":"glass"},{"match":"mirror","shader":"mirror"}]}"#).unwrap();
        let rules = Rule::parse(&j).unwrap();
        let sample = |names, p| {
            let f = Finish::matched(&rules, names).unwrap();
            let mut s = Surface::clay();
            let mut n = V::Y;
            f.unwrap().apply(&mut s, p, &mut n);
            (s, n)
        };
        let wall = ["white wall", "", ""];
        let wood = ["", "oak_floor", ""];
        let cloth = ["", "", "curtain.front"];
        for names in [wall, wood, cloth] {
            let pos = V(0.037, 0., -0.052);
            let (a, n) = sample(names, pos);
            let (b, _) = sample(names, pos + V(0.014, 0., 0.019));
            let (repeat, rn) = sample(names, pos);
            assert_ne!(a.base, b.base);
            assert_eq!(a.base, repeat.base);
            assert_eq!(n.a(), rn.a());
            assert!(n.dot(V::Y) < 0.9999999);
        }
        let plank = sample(wood, V(0.2, 0., 0.09)).0;
        let seam = sample(wood, V(0.2, 0., 0.)).0;
        assert!(plank.base[0] > seam.base[0] * 1.1);
        let led = sample(["vacuum_led", "", ""], V::default()).0;
        assert_eq!(led.emission, [0., 8., 2.]);
        let fabric = sample(cloth, V::default()).0;
        assert!(fabric.sheen > 0.);
        let glass = sample(["tv_screen", "", ""], V::default()).0;
        assert!(glass.rough < 0.1 && glass.dielectric > Surface::clay().dielectric);
        let mirror = sample(["mirror", "", ""], V::default()).0;
        assert!(mirror.metal == 1. && mirror.rough < glass.rough);
        assert!(Finish::matched(&rules, ["wood", "", ""]).unwrap().is_none());
    }

    #[test]
    fn wood_imperfections_respect_explicit_roughness_and_bump() {
        let wood = |bump: f64| {
            let j = parse(
                format!(r#"{{"material_overrides":[{{"match":"x","shader":"wood_plank","roughness":0.3,"bump_strength":{bump}}}]}}"#)
                    .as_bytes(),
            )
            .unwrap();
            let rules = Rule::parse(&j).unwrap();
            Finish::matched(&rules, ["x", "", ""]).unwrap().unwrap()
        };
        let (flat, bumped) = (wood(0.), wood(0.18));
        let (mut mean, mut tilted) = (0., false);
        for i in 0..400 {
            let p = V(f64::from(i) * 0.137, 0., f64::from(i) * 0.0931);
            let run = |f: &Finish| {
                let (mut s, mut n) = (Surface::clay(), V::Y);
                f.apply(&mut s, p, &mut n);
                (s, n)
            };
            let ((a, an), (b, bn)) = (run(&flat), run(&bumped));
            // bump only moves the normal; zero leaves it alone
            assert_eq!((a.base, a.rough), (b.base, b.rough));
            assert!(an.dot(V::Y) > 1. - 1e-12);
            tilted |= bn.dot(V::Y) < 0.9999;
            mean += a.rough / 400.;
        }
        assert!(tilted && (mean - 0.3).abs() < 0.05, "{mean}");
    }

    #[test]
    fn generated_roles_merge_under_overrides() {
        let wall = || Finish::generated("formframe:plaster");
        assert!(matches!(wall().unwrap().shader, Shader::WeatheredWall));
        assert!(matches!(
            Finish::generated("formframe:foliage").unwrap().shader,
            Shader::Foliage
        ));
        for textured in ["timber", "concrete", "bark", "tile", "metal"] {
            assert!(Finish::generated(&format!("formframe:{textured}")).is_none());
        }
        let j = parse(br#"{"material_overrides":[{"match":"wall","roughness":0.3},{"match":"stucco","shader":"plaster"}]}"#).unwrap();
        let rules = Rule::parse(&j).unwrap();
        let run = |names, gltf, ov| {
            Finish::matched_with_priority(&rules, names, gltf, ov, wall()).unwrap()
        };
        let partial = run(["wall", "", ""], true, None).unwrap();
        assert!(matches!(partial.shader, Shader::WeatheredWall) && partial.rough == Some(0.3));
        assert!(matches!(
            run(["stucco", "", ""], true, None).unwrap().shader,
            Shader::Plaster
        ));
        assert!(matches!(
            run(["other", "", ""], true, None).unwrap().shader,
            Shader::WeatheredWall
        ));
        assert!(run(["wall", "", ""], true, Some(false)).is_none());
    }

    #[test]
    fn rain_soaks_porous_looks_and_films_smooth_ones() {
        // mean (base, roughness) relative to the dry surface
        let wet = |f: &Finish, normal: V| {
            let dry = Surface::clay();
            let (mut base, mut rough) = (0., 0.);
            for i in 0..400 {
                let (mut s, mut n) = (Surface::clay(), normal);
                let p = V(
                    f64::from(i) * 0.137,
                    1. + f64::from(i % 20) * 0.11,
                    f64::from(i) * 0.093,
                );
                f.apply(&mut s, p, &mut n);
                assert!(s.base[0] <= dry.base[0] && s.rough <= dry.rough && s.rough > 0.);
                base += s.base[0] / dry.base[0] / 400.;
                rough += s.rough / dry.rough / 400.;
            }
            (base, rough)
        };
        let rain = |look: &str| Finish::rain(look, 0.8).unwrap();
        let (bark, tile) = (rain("formframe:bark"), rain("formframe:tile"));
        let side = V(1., 0., 0.);
        let (bark_side, tile_side) = (wet(&bark, side), wet(&tile, side));
        // bark darkens but stays matte; tile keeps its colour and turns glossy
        assert!(bark_side.0 < 0.85 && bark_side.1 > 0.8, "{bark_side:?}");
        assert!(
            tile_side.0 > 0.9 && tile_side.1 < bark_side.1,
            "{tile_side:?}"
        );
        // water stands on upward faces
        assert!(wet(&tile, V::Y).1 < tile_side.1);
        // full shelter is dry, full exposure changes nothing
        assert_eq!(
            wet(&tile.sheltered(0.), V::Y),
            wet(&Finish::default(), V::Y)
        );
        assert_eq!(wet(&tile.sheltered(1.), V::Y), wet(&tile, V::Y));
        // the GPU reads the same porosity; a user's wear does not replace it
        let merged = |fields: &str| {
            let j =
                parse(format!(r#"{{"material_overrides":[{{"match":"x",{fields}}}]}}"#).as_bytes())
                    .unwrap();
            let rules = Rule::parse(&j).unwrap();
            Finish::matched_with_priority(
                &rules,
                ["x", "", ""],
                true,
                None,
                Some(rain("formframe:bark")),
            )
            .unwrap()
            .unwrap()
        };
        let d = merged(r#""wear":0.1,"wetness":0.2"#).gpu_desc();
        assert_eq!(
            (d.shader_id, d.wear, d.wetness),
            (17, bark.gpu_desc().wear, 0.2)
        );
        // explicit overrides win: no water leaves the surface dry, another shader drops the porosity
        assert_eq!(
            wet(&merged(r#""wetness":0"#), V::Y),
            wet(&Finish::default(), V::Y)
        );
        let concrete = merged(r#""shader":"concrete""#).gpu_desc();
        assert_eq!(
            (concrete.shader_id, concrete.wear),
            (6, Shader::Concrete.default_wear())
        );
        assert!(
            Finish::rain("formframe:bark", 0.).is_none()
                && Finish::rain("formframe:foliage", 1.).is_none()
        );
    }

    /// What `surface_rain` says varies the film does, and nearness to the ground does not.
    #[test]
    fn rain_film_depends_on_orientation_and_cover_not_on_height() {
        let tile = Finish::rain("formframe:tile", 0.8).unwrap();
        // mean roughness over a wide patch whose points start `h` metres up
        let rough = |f: &Finish, normal: V, h: f64| {
            let n = 4000;
            (0..n)
                .map(|i| {
                    let (mut s, mut n) = (Surface::clay(), normal);
                    let i = f64::from(i);
                    let p = V(i * 0.137, h + (i % 20.) * 0.11, i * 0.093);
                    f.apply(&mut s, p, &mut n);
                    s.rough
                })
                .sum::<f64>()
                / f64::from(n)
        };
        let dry = rough(&Finish::default(), V::Y, 0.);
        let (low, high) = (rough(&tile, V::Y, 0.), rough(&tile, V::Y, 30.));
        assert!((low - high).abs() < 0.02 * dry, "{low} {high} dry {dry}");
        let side = rough(&tile, V(1., 0., 0.), 0.);
        assert!(side - low > 0.1 * dry, "{side} {low}");
        assert_eq!(rough(&tile.sheltered(0.), V::Y, 0.), dry);
        let text = crate::spec::find_op("shot")
            .and_then(|op| {
                op.schema
                    .properties
                    .iter()
                    .find(|f| f.name == "surface_rain")
            })
            .and_then(|f| f.schema.description)
            .unwrap();
        assert!(!text.contains("ground"), "{text}");
        assert!(
            text.contains("orientation") && text.contains("overhead"),
            "{text}"
        );
    }

    #[test]
    fn architectural_weathered_and_wet_shaders_vary_across_world_space() {
        let j = parse(
            br#"{
            "material_overrides": [
                {"match":"floor","shader":"wet_concrete","color":[0.28,0.29,0.28],"wetness":0.7,"wear":0.6},
                {"match":"wall","shader":"weathered_wall","color":[0.7,0.69,0.65],"secondary_color":[0.18,0.34,0.28],"dado_height":1.1,"wear":0.65},
                {"match":"door","shader":"brushed_metal","color":[0.7,0.72,0.75],"wear":0.4},
                {"match":"column","shader":"concrete","color":[0.5,0.5,0.5],"wear":0.5}
            ]
        }"#,
        )
        .unwrap();
        let rules = Rule::parse(&j).unwrap();
        let eval = |name, p| {
            let mut s = Surface::clay();
            let mut n = V(0., 0., 1.);
            Finish::matched(&rules, [name, "", ""])
                .unwrap()
                .unwrap()
                .apply(&mut s, p, &mut n);
            (s, n)
        };
        let low_wall = eval("wall", V(1.2, 0.4, 0.)).0;
        let high_wall = eval("wall", V(1.2, 1.8, 0.)).0;
        assert!(low_wall.base[1] > low_wall.base[0]);
        assert!(high_wall.base[0] > low_wall.base[0] * 1.5);

        let mut min_r = 1.0_f64;
        let mut max_r = 0.0_f64;
        for i in 0..25 {
            let p = V(i as f64 * 0.43, 0., i as f64 * 0.31);
            let (s, _) = eval("floor", p);
            min_r = min_r.min(s.rough);
            max_r = max_r.max(s.rough);
        }
        assert!(max_r - min_r > 0.25);

        let (metal, mn) = eval("door", V(0.5, 1.0, 0.));
        assert!(metal.metal > 0.9 && mn.dot(V(0., 0., 1.)) < 0.9999999);
        let (conc, cn) = eval("column", V(0.3, 0.7, 0.2));
        assert!(conc.rough > 0.6 && cn.dot(V(0., 0., 1.)) < 0.9999999);
    }

    #[test]
    fn unworn_weathered_wall_has_no_exposed_plaster() {
        let j = parse(br#"{"material_overrides":[{"match":"wall","shader":"weathered_wall","color":[0.7,0.7,0.7],"wear":0}]}"#).unwrap();
        let rules = Rule::parse(&j).unwrap();
        let wall = Finish::matched(&rules, ["wall", "", ""]).unwrap().unwrap();
        for i in 0..400 {
            let p = V((i % 20) as f64 * 0.137, (i / 20) as f64 * 0.14, 0.05);
            let mut s = Surface::clay();
            let mut n = V(0., 0., 1.);
            wall.apply(&mut s, p, &mut n);
            // Exposed plaster sits near 0.3; intact paint stays above ~0.55 of a 0.7 coat.
            assert!(s.base[0] > 0.49, "peel at wear 0 at {i}: {:?}", s.base);
        }
    }

    #[test]
    fn wet_ground_ignores_world_x_and_asphalt_has_no_joints() {
        let eval = |shader: &str, wear: f64, p: V| {
            let j = parse(
                format!(
                    r#"{{"material_overrides":[{{"match":"g","shader":"{shader}","color":[0.5,0.5,0.5],"wear":{wear}}}]}}"#
                )
                .as_bytes(),
            )
            .unwrap();
            let rules = Rule::parse(&j).unwrap();
            let (mut s, mut n) = (Surface::clay(), V::Y);
            Finish::matched(&rules, ["g", "", ""])
                .unwrap()
                .unwrap()
                .apply(&mut s, p, &mut n);
            (s, n)
        };
        // clean grey ground stays grey away from x = 0
        let clean = eval("wet_concrete", 0., V(3., 0., 0.4)).0.base;
        assert!((clean[0] - clean[2]).abs() < 1e-12);
        // wear darkens a strip along x = 0 no more than one elsewhere (the joints cancel in the ratio)
        let worn = |x: f64| {
            (0..400)
                .map(|i| {
                    let p = V(x, 0., i as f64 * 1.37);
                    eval("wet_concrete", 1., p).0.base[0] / eval("wet_concrete", 0., p).0.base[0]
                })
                .sum::<f64>()
                / 400.
        };
        assert!((worn(0.) / worn(5.3) - 1.).abs() < 0.08);
        // a joint line (x = 1.8) darkens concrete on average but not asphalt
        let line = |shader: &str, x: f64| {
            (0..200)
                .map(|i| eval(shader, 0.5, V(x, 0., 0.37 + i as f64 * 0.731)).0.base[0])
                .sum::<f64>()
                / 200.
        };
        assert!(line("wet_concrete", 1.8) / line("wet_concrete", 1.83) < 0.8);
        let a = line("wet_asphalt", 1.8) / line("wet_asphalt", 1.83);
        assert!((a - 1.).abs() < 0.1, "{a}");
        // asphalt: speckled aggregate, sparser pools than concrete, but some
        let samples = |shader: &str| {
            (0..600)
                .map(|i| eval(shader, 0.5, V(i as f64 * 0.517, 0., i as f64 * 0.293)).0)
                .collect::<Vec<_>>()
        };
        let pools = |s: &[Surface]| s.iter().filter(|s| s.rough < 0.15).count();
        let (a, c) = (samples("wet_asphalt"), samples("wet_concrete"));
        assert!(
            pools(&a) > 0 && pools(&a) < pools(&c),
            "{} {}",
            pools(&a),
            pools(&c)
        );
        // no standing water on asphalt walls (curb faces)
        let j =
            parse(br#"{"material_overrides":[{"match":"g","shader":"wet_asphalt","wetness":1}]}"#)
                .unwrap();
        let rules = Rule::parse(&j).unwrap();
        let f = Finish::matched(&rules, ["g", "", ""]).unwrap().unwrap();
        assert!((0..300).all(|i| {
            let (mut s, mut n) = (Surface::clay(), V(1., 0., 0.));
            f.apply(&mut s, V(0., i as f64 * 0.11, i as f64 * 0.37), &mut n);
            s.rough > 0.12
        }));
    }

    #[test]
    fn painted_metal_and_building_facade_vary_and_emit_windows() {
        let j = parse(
            br#"{
            "material_overrides": [
                {"match":"door","shader":"painted_metal","color":[0.14,0.18,0.20],"wear":0.75},
                {"match":"apt","shader":"building_facade","color":[0.08,0.10,0.13],"wear":0.45}
            ]
        }"#,
        )
        .unwrap();
        let rules = Rule::parse(&j).unwrap();
        let mut s_door_a = Surface::clay();
        let mut n_door = V(1., 0., 0.);
        Finish::matched(&rules, ["door", "", ""])
            .unwrap()
            .unwrap()
            .apply(&mut s_door_a, V(1.2, 1.0, 2.0), &mut n_door);
        let mut s_door_b = Surface::clay();
        let mut n_door_b = V(1., 0., 0.);
        Finish::matched(&rules, ["door", "", ""])
            .unwrap()
            .unwrap()
            .apply(&mut s_door_b, V(1.2, 1.8, 3.4), &mut n_door_b);
        assert_ne!(s_door_a.base, s_door_b.base);

        let f_apt = Finish::matched(&rules, ["apt", "", ""]).unwrap().unwrap();
        let mut any_lit = false;
        let mut any_spandrel_dark = false;
        for cell_z in 0..8 {
            for cell_y in 0..4 {
                let mut s_win = Surface::clay();
                let mut nw = V(1., 0., 0.);
                f_apt.apply(
                    &mut s_win,
                    V(
                        -10.0,
                        cell_y as f64 * 2.85 + 1.5,
                        cell_z as f64 * 3.2 + 1.15,
                    ),
                    &mut nw,
                );
                if s_win.emission.iter().any(|&v| v > 0.05) {
                    any_lit = true;
                }
                let mut s_sp = Surface::clay();
                let mut ns = V(1., 0., 0.);
                f_apt.apply(
                    &mut s_sp,
                    V(-10.0, cell_y as f64 * 2.85 + 0.1, cell_z as f64 * 3.2 + 0.2),
                    &mut ns,
                );
                if s_sp.emission == [0., 0., 0.] {
                    any_spandrel_dark = true;
                }
            }
        }
        assert!(any_lit);
        assert!(any_spandrel_dark);
    }

    #[test]
    fn material_preset_applies_defaults_and_respects_overrides() {
        let j = parse(
            br#"{
            "material_overrides": [
                {"match":"*floor*","preset":"concrete_wet","wetness":0.85}
            ]
        }"#,
        )
        .unwrap();
        let rules = Rule::parse(&j).unwrap();
        let f = Finish::matched(&rules, ["wet_floor", "", ""])
            .unwrap()
            .unwrap();
        assert!(matches!(f.shader, Shader::WetConcrete));
        assert_eq!(f.wetness, Some(0.85));
        assert_eq!(f.rough, Some(0.45));
        // Nested preset fields merge per key too: a stronger wrap keeps foliage's green wrap colour.
        let leaf = parse(br#"{"material_overrides":[{"match":"*","preset":"foliage","sss_wrap":{"strength":0.6}}]}"#).unwrap();
        let rules = Rule::parse(&leaf).unwrap();
        let f = Finish::matched(&rules, ["leaf", "", ""]).unwrap().unwrap();
        assert_eq!(f.npr.sss, Some((0.6, [0.55, 0.85, 0.25])));

        let bad =
            parse(br#"{"material_overrides":[{"match":"wall","preset":"unknown"}]}"#).unwrap();
        assert!(Rule::parse(&bad).is_err());
    }

    #[test]
    fn painted_steel_preset_facade_linear_scale_and_noise_grad() {
        // Issue #3.2: painted_steel maps to PaintedMetal
        let j = parse(br#"{"material_overrides":[{"match":"door","preset":"painted_steel"}]}"#)
            .unwrap();
        let rules = Rule::parse(&j).unwrap();
        let f = Finish::matched(&rules, ["door", "", ""]).unwrap().unwrap();
        assert!(matches!(f.shader, Shader::PaintedMetal));

        // BuildingFacade scales linearly with scale rather than quadratically
        let b1 = parse(
            br#"{"material_overrides":[{"match":"b","shader":"building_facade","bump_scale":2.0,"wear":0.0}]}"#,
        )
        .unwrap();
        let r1 = Rule::parse(&b1).unwrap();
        let fb = Finish::matched(&r1, ["b", "", ""]).unwrap().unwrap();
        // With scale=2.0, world x = 0.6 -> scaled u = 1.2 -> lu = 0.375 -> wu = 0.316 (glass pane, not 0.50 mullion).
        let mut s_a = Surface::clay();
        let mut n_a = V(0., 0., 1.);
        fb.apply(&mut s_a, V(0.6, 0.75, 0.0), &mut n_a);
        let mut s_b = Surface::clay();
        let mut n_b = V(0., 0., 1.);
        fb.apply(&mut s_b, V(0.6 + 1.6, 0.75, 0.0), &mut n_b); // shifted by 1 world period (3.2/2.0)
        // Both fall inside window region rather than jumping cell periods quadratically
        assert!(s_a.rough < 0.25 && s_b.rough < 0.25);

        // Issue #4.5: noise_grad matches central finite differences
        let pts = [V(1.23, -0.47, 3.81), V(-4.12, 2.75, -0.63)];
        let eps = 1e-6;
        for p in pts {
            let (v0, g) = noise_grad(p);
            assert!((v0 - noise(p)).abs() < 1e-12);
            let gx = (noise(p + V(eps, 0., 0.)) - noise(p - V(eps, 0., 0.))) / (2. * eps);
            let gy = (noise(p + V(0., eps, 0.)) - noise(p - V(0., eps, 0.))) / (2. * eps);
            let gz = (noise(p + V(0., 0., eps)) - noise(p - V(0., 0., eps))) / (2. * eps);
            assert!((g.0 - gx).abs() < 1e-5, "gx={} vs {}", g.0, gx);
            assert!((g.1 - gy).abs() < 1e-5, "gy={} vs {}", g.1, gy);
            assert!((g.2 - gz).abs() < 1e-5, "gz={} vs {}", g.2, gz);
        }
    }

    #[test]
    fn custom_uniforms_cannot_shadow_any_prelude_uniform() {
        // uniforms, inputs, outputs and main() the engine compiles around the file
        for name in [
            "u_render_origin",
            "u_view_near",
            "u_glint_cap",
            "u_has_custom_tex",
            "u_time",
            "u_tex0",
            "v_world_pos",
            "out_rt0",
            "main",
        ] {
            let e = validate_custom_uniform_name(name).unwrap_err();
            assert!(e.to_string().contains("reserved"), "{name}: {e}");
        }
        assert!(validate_custom_uniform_name("u_view").is_ok());
        assert!(validate_custom_uniform_name("u_glow").is_ok());
    }

    #[test]
    fn procedural_noise_fbm_and_window_light_match_glsl_ports() {
        let hash_u = |x: u32, y: u32, z: u32| -> f32 {
            let mut h = x.wrapping_mul(0x8da6_b343)
                ^ y.wrapping_mul(0xd816_3841)
                ^ z.wrapping_mul(0xcb1a_b31f);
            h = (h ^ (h >> 16)).wrapping_mul(0x7feb_352d);
            (h ^ (h >> 15)) as f32 / 4_294_967_295.0
        };
        let glsl_noise = |p: [f32; 3]| -> f32 {
            let fl = p.map(f32::floor);
            let ip = fl.map(|c| c as i32 as u32);
            let f = [p[0] - fl[0], p[1] - fl[1], p[2] - fl[2]];
            let u = f.map(|c| c * c * (3.0 - 2.0 * c));
            let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
            let [x, y, z] = ip;
            // GLSL uint addition wraps at the lattice cell immediately below zero.
            let [x1, y1, z1] = ip.map(|c| c.wrapping_add(1));
            let p0 = mix(
                mix(hash_u(x, y, z), hash_u(x1, y, z), u[0]),
                mix(hash_u(x, y1, z), hash_u(x1, y1, z), u[0]),
                u[1],
            );
            let p1 = mix(
                mix(hash_u(x, y, z1), hash_u(x1, y, z1), u[0]),
                mix(hash_u(x, y1, z1), hash_u(x1, y1, z1), u[0]),
                u[1],
            );
            mix(p0, p1, u[2])
        };
        let glsl_fbm = |p: [f32; 3]| -> f32 {
            (glsl_noise(p)
                + 0.5 * glsl_noise(p.map(|c| c * 2.03))
                + 0.25 * glsl_noise(p.map(|c| c * 4.11)))
                / 1.75
        };

        for p in [
            V(0.25, 0.5, 0.75),
            V(1.7, -2.3, 4.1),
            V(-3.4, 5.1, -0.6),
            V(12.25, 0.125, -7.875),
        ] {
            let p32 = [p.0 as f32, p.1 as f32, p.2 as f32];
            let dn = (sample_noise(p) - f64::from(glsl_noise(p32))).abs();
            let df = (sample_fbm(p) - f64::from(glsl_fbm(p32))).abs();
            assert!(dn < 1e-6, "noise mismatch at {p:?}: {dn}");
            assert!(df < 1e-6, "fbm mismatch at {p:?}: {df}");
        }

        // Mirror GLSL sh == 16 interior_window_light in f32.
        let glsl_window = |fu: f32, fv: f32, d: [f32; 3], curtain: f32, room: f32| -> f32 {
            let ss = |e0: f32, e1: f32, x: f32| {
                let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
                t * t * (3.0 - 2.0 * t)
            };
            let tx = if d[0] > 0.0 {
                (1.0 - fu) / d[0]
            } else if d[0] < 0.0 {
                -fu / d[0]
            } else {
                1e9
            };
            let ty = if d[1] > 0.0 {
                (1.0 - fv) / d[1]
            } else if d[1] < 0.0 {
                -fv / d[1]
            } else {
                1e9
            };
            let tz = 1.0 / d[2];
            let tt = tx.min(ty).min(tz);
            let hx = fu + d[0] * tt;
            let hy = fv + d[1] * tt;
            let hz = d[2] * tt;
            let wall = if tt == tz {
                0.55 * (0.55 + 0.45 * hy)
            } else if tt == tx {
                0.4 * (0.6 + 0.4 * hy)
            } else if d[1] > 0.0 {
                0.7 + 0.6
                    * (1.0 - ((hx - 0.5) * (hx - 0.5) + (hz - 0.5) * (hz - 0.5)) * 4.0).max(0.0)
            } else {
                0.22
            };
            let (ex, ey, ez) = (hx.min(1.0 - hx), hy.min(1.0 - hy), 1.0 - hz);
            let occ_e = ex + ey + ez - ex.min(ey).min(ez) - ex.max(ey).max(ez);
            let mut lit = wall
                * (0.55 + 0.45 * ss(0.0, 0.35, occ_e))
                * (1.0 - 0.45 * hz)
                * (0.7 + 0.5 * room);
            let tp = 0.45 / d[2];
            if tp < tt {
                let px = fu + d[0] * tp;
                let py = fv + d[1] * tp;
                let m = (1.0 - ss(0.30, 0.32, py))
                    * (1.0 - ss(0.18, 0.20, (px - 0.2 - 0.6 * room).abs()));
                lit += (0.06 + 0.3 * py - lit) * m;
            }
            let cx = (fu + d[0] * (0.08 / d[2])).clamp(0.0, 1.0);
            let half_c = 0.54 * curtain.clamp(0.0, 1.0);
            let mask = (1.0 - ss(half_c - 0.04, half_c, cx)).max(ss(
                1.0 - half_c,
                1.0 - half_c + 0.04,
                cx,
            ));
            let fold = 0.8 + 0.2 * (cx * 31.0 + 2.0 * (cx * 7.0).sin()).sin();
            lit = lit * (1.0 - 0.55 * mask) + 0.22 * fold * mask;
            let rvx = fu + d[0] * (0.06 / d[2]);
            let rvy = fv + d[1] * (0.06 / d[2]);
            let inset = fu
                .min(1.0 - fu)
                .min(fv.min(1.0 - fv))
                .min(rvx.min(1.0 - rvx).min(rvy.min(1.0 - rvy)));
            lit * (1.0 - 0.9 * (1.0 - ss(0.02, 0.04, inset)))
        };

        for (fu, fv, d, curtain, room) in [
            (0.5, 0.5, V(0.0, 0.0, 1.0), 0.2, 0.35),
            (0.25, 0.72, V(0.35, -0.2, 0.85), 0.65, 0.8),
            (0.82, 0.18, V(-0.4, 0.5, 0.7), 0.95, 0.15),
        ] {
            let cpu = sample_interior_window_light(fu, fv, d, curtain, room);
            let gpu = f64::from(glsl_window(
                fu as f32,
                fv as f32,
                [d.0 as f32, d.1 as f32, d.2 as f32],
                curtain as f32,
                room as f32,
            ));
            assert!(
                (cpu - gpu).abs() < 1e-5,
                "interior_window mismatch ({fu},{fv},{d:?}): {cpu} vs {gpu}"
            );
        }
    }
}
