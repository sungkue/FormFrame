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
    const RESERVED: &[&str] = &[
        "u_time",
        "u_frame",
        "u_view_eye",
        "u_view_right",
        "u_view_up",
        "u_view_back",
        "u_view_focal",
        "u_view_size",
        "u_view_ortho",
        "u_view_range",
        "u_depth_bias_m",
        "u_mat_opacity",
        "u_uv_offset",
        "u_uv_scale",
        "u_mat_color",
        "u_mat_emit",
        "u_base_tex",
        "u_has_base_tex",
        "u_tex0",
        "u_tex1",
        "u_tex2",
        "u_tex3",
        "u_has_custom_tex",
        "u_scene_rt1",
        "u_pbr",
        "u_is_blend",
        "u_mask_rgb",
        "u_mask_id",
        "u_hero_mask",
        "u_is_emitter",
    ];
    if RESERVED.contains(&name) {
        return fail(&format!(
            "custom uniform '{name}' collides with reserved built-in uniform"
        ));
    }
    Ok(())
}

#[derive(Clone, Debug)]
pub(crate) struct CustomShaderSpec {
    pub source_path: String,
    pub source: String,
    pub blend: CustomBlend,
    pub depth_write: bool,
    pub uniforms: BTreeMap<String, CustomUniformVal>,
    pub textures: [Option<String>; 4],
}

#[derive(Clone, Copy, Default)]
enum Shader {
    #[default]
    Standard,
    Wood,
    Plaster,
    Fabric,
    Glass,
    Mirror,
    Concrete,
    WetConcrete,
    WeatheredWall,
    BrushedMetal,
    PaintedMetal,
    BuildingFacade,
    WeatheredMetal,
    Terrain,
    Foliage,
}
#[derive(Clone, Default)]
pub(super) struct Finish {
    shader: Shader,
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
    pub(super) erosion_map: Option<String>,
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
pub(super) struct Rule<'a> {
    pattern: String,
    fields: &'a J,
    preset_default: bool,
}
impl<'a> Rule<'a> {
    pub(super) fn parse(j: &'a J) -> R<Vec<Self>> {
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
                Ok(Self {
                    pattern,
                    fields,
                    preset_default,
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
    pub strength: Option<f64>,
    pub scale: Option<f64>,
    pub sheen: Option<f64>,
    pub wear: Option<f64>,
    pub wetness: Option<f64>,
    pub dado_height: Option<f64>,
    pub glint_cap: Option<f64>,
    pub npr: NprOverride,
}
impl Finish {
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
        };
        GpuFinishDesc {
            shader_id,
            color: self.color,
            secondary_color: self.secondary_color,
            rough: self.rough,
            metal: self.metal,
            emission: self.emission,
            strength: self.strength,
            scale: self.scale,
            sheen: self.sheen,
            wear: self.wear,
            wetness: self.wetness,
            dado_height: self.dado_height,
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
        Self::matched_with_priority(rules, names, false, None)
    }
    pub(super) fn matched_with_priority(
        rules: &[Rule],
        names: [&str; 3],
        has_gltf_material: bool,
        override_material: Option<bool>,
    ) -> R<Option<Self>> {
        if override_material == Some(false) && has_gltf_material {
            return Ok(None);
        }
        let mut finish = None;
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
            match j["preset"].s()? {
                "concrete_dry" => {
                    self.shader = Shader::Concrete;
                    self.color = Some([0.42, 0.42, 0.41]);
                    self.rough = Some(0.84);
                    self.strength = Some(0.22);
                    self.scale = Some(1.2);
                    self.wear = Some(0.35);
                }
                "concrete_wet" => {
                    self.shader = Shader::WetConcrete;
                    self.color = Some([0.18, 0.19, 0.19]);
                    self.rough = Some(0.45);
                    self.strength = Some(0.26);
                    self.scale = Some(1.5);
                    self.wear = Some(0.55);
                    self.wetness = Some(0.65);
                }
                "weathered_plaster" => {
                    self.shader = Shader::WeatheredWall;
                    self.color = Some([0.58, 0.57, 0.54]);
                    self.secondary_color = Some([0.24, 0.25, 0.24]);
                    self.rough = Some(0.84);
                    self.strength = Some(0.24);
                    self.scale = Some(1.4);
                    self.wear = Some(0.45);
                }
                "plaster_clean" => {
                    self.shader = Shader::Plaster;
                    self.color = Some([0.78, 0.77, 0.74]);
                    self.rough = Some(0.86);
                    self.strength = Some(0.10);
                    self.scale = Some(1.2);
                }
                "brushed_steel" => {
                    self.shader = Shader::BrushedMetal;
                    self.color = Some([0.62, 0.64, 0.66]);
                    self.rough = Some(0.28);
                    self.metal = Some(0.92);
                    self.strength = Some(0.08);
                    self.scale = Some(2.0);
                    self.wear = Some(0.20);
                }
                "painted_steel" => {
                    self.shader = Shader::PaintedMetal;
                    self.color = Some([0.26, 0.30, 0.32]);
                    self.rough = Some(0.46);
                    self.metal = Some(0.35);
                    self.strength = Some(0.06);
                    self.scale = Some(1.5);
                    self.wear = Some(0.30);
                }
                "warm_wood" => {
                    self.shader = Shader::Wood;
                    self.color = Some([0.42, 0.27, 0.16]);
                    self.rough = Some(0.46);
                    self.strength = Some(0.18);
                    self.scale = Some(1.2);
                }
                "dark_wood" => {
                    self.shader = Shader::Wood;
                    self.color = Some([0.18, 0.11, 0.07]);
                    self.rough = Some(0.40);
                    self.strength = Some(0.16);
                    self.scale = Some(1.2);
                }
                "clear_glass" => {
                    self.shader = Shader::Glass;
                    self.color = Some([0.88, 0.94, 0.95]);
                    self.rough = Some(0.05);
                }
                "frosted_glass" => {
                    self.shader = Shader::Glass;
                    self.color = Some([0.82, 0.87, 0.88]);
                    self.rough = Some(0.32);
                }
                "mirror" => {
                    self.shader = Shader::Mirror;
                    self.color = Some([0.95, 0.96, 0.97]);
                    self.rough = Some(0.025);
                    self.metal = Some(1.0);
                }
                "matte_fabric" => {
                    self.shader = Shader::Fabric;
                    self.color = Some([0.32, 0.31, 0.30]);
                    self.rough = Some(0.90);
                    self.strength = Some(0.26);
                    self.scale = Some(2.5);
                    self.sheen = Some(0.35);
                }
                "hero_metal" => {
                    self.shader = Shader::WeatheredMetal;
                    self.color = Some([0.46, 0.49, 0.53]);
                    self.rough = Some(0.32);
                    self.metal = Some(0.55);
                    self.strength = Some(0.18);
                    self.scale = Some(1.5);
                    self.wear = Some(0.45);
                    self.glint_cap = Some(3.2);
                }
                "foliage" => {
                    self.shader = Shader::Foliage;
                    self.rough = Some(0.58);
                    self.metal = Some(0.0);
                    self.sheen = Some(0.15);
                    self.strength = Some(0.08);
                    self.scale = Some(1.0);
                    self.wear = Some(0.45);
                    self.npr.sss = Some((0.35, [0.55, 0.85, 0.25]));
                }
                _ => return fail("unknown material preset; check tool describe"),
            }
        }
        if j["shader"] != J::Null {
            self.shader = match j["shader"].s()? {
                "standard" => Shader::Standard,
                "wood_plank" => Shader::Wood,
                "plaster" => Shader::Plaster,
                "fabric" => Shader::Fabric,
                "glass" => Shader::Glass,
                "mirror" => Shader::Mirror,
                "concrete" => Shader::Concrete,
                "wet_concrete" => Shader::WetConcrete,
                "weathered_wall" => Shader::WeatheredWall,
                "brushed_metal" => Shader::BrushedMetal,
                "painted_metal" => Shader::PaintedMetal,
                "building_facade" => Shader::BuildingFacade,
                "weathered_metal" => Shader::WeatheredMetal,
                "terrain" => Shader::Terrain,
                "foliage" => Shader::Foliage,
                _ => return fail("unknown material shader"),
            };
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
                let x = j[key].f()?;
                if x < 0.
                    || (key == "bump_scale" && x == 0.)
                    || (key == "glint_cap" && x > 32.)
                    || (matches!(key, "roughness" | "metallic" | "sheen" | "wear" | "wetness")
                        && x > 1.)
                {
                    return fail("invalid material override scalar");
                }
                *slot = Some(x);
            }
        }
        for (key, slot) in [
            ("color", &mut self.color),
            ("secondary_color", &mut self.secondary_color),
            ("emissive", &mut self.emission),
            ("edge_color", &mut self.edge_color),
        ] {
            if j[key] != J::Null {
                let c = j[key].numbers::<3>()?;
                if c.iter().any(|&x| !x.is_finite() || x < 0.) {
                    return fail("material override color must be nonnegative");
                }
                *slot = Some(c);
            }
        }
        if j["unlit"] != J::Null {
            self.unlit = Some(j["unlit"].flag()?);
        }
        if j["erosion_map"] != J::Null {
            let s = j["erosion_map"].s()?;
            if s.is_empty() {
                return fail("erosion_map must not be empty");
            }
            self.erosion_map = Some(s.to_owned());
        }
        if j["back_texture"] != J::Null {
            let s = j["back_texture"].s()?;
            if s.is_empty() {
                return fail("back_texture must not be empty");
            }
            self.back_texture = Some(s.to_owned());
        }
        if j["erosion"] != J::Null {
            let x = j["erosion"].f()?;
            if !x.is_finite() || !(0.0..=1.0).contains(&x) {
                return fail("erosion must be in 0..=1");
            }
            self.erosion = Some(x);
        }
        if j["erosion_softness"] != J::Null {
            let x = j["erosion_softness"].f()?;
            if !x.is_finite() || !(0.001..=0.5).contains(&x) {
                return fail("erosion_softness must be in 0.001..=0.5");
            }
            self.erosion_softness = Some(x);
        }
        if j["edge_width"] != J::Null {
            let x = j["edge_width"].f()?;
            if !x.is_finite() || !(0.0..=0.5).contains(&x) {
                return fail("edge_width must be in 0..=0.5");
            }
            self.edge_width = Some(x);
        }
        if j["depth_bias_m"] != J::Null {
            let x = j["depth_bias_m"].f()?;
            if !x.is_finite() || !(-5.0..=5.0).contains(&x) {
                return fail("depth_bias_m must be in -5..=5");
            }
            self.depth_bias_m = Some(x);
        }
        if j["alpha_bands"] != J::Null {
            let b = j["alpha_bands"].numbers::<3>()?;
            if b.iter()
                .any(|&v| !v.is_finite() || !(0.0..=1.0).contains(&v))
                || b[0] > b[1]
                || b[1] > b[2]
            {
                return fail("alpha_bands must be 3 non-decreasing values in 0..=1");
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
            let raw = std::fs::read(glsl_path)
                .map_err(|e| format!("custom_shader.glsl '{glsl_path}': {e}"))?;
            if raw.len() > 256 * 1024 {
                return fail(&format!(
                    "custom_shader.glsl '{glsl_path}' exceeds 256 KiB limit"
                ));
            }
            let src = std::str::from_utf8(&raw)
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
            let mut uniforms = BTreeMap::new();
            if cs["uniforms"] != J::Null {
                for (uname, uval) in cs["uniforms"].obj()? {
                    validate_custom_uniform_name(uname)?;
                    uniforms.insert(uname.clone(), CustomUniformVal::parse(uval)?);
                }
            }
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
                source: src.to_owned(),
                blend,
                depth_write,
                uniforms,
                textures,
            });
        }
        Ok(())
    }
    pub(super) fn apply(&self, surface: &mut Surface, p: V, n: &mut V) {
        self.npr.apply_to(&mut surface.npr);
        if let Some(c) = self.color {
            surface.base = c;
        }
        if let Some(c) = self.emission {
            surface.emission = c;
        }
        let (rough, metal, bump, sheen) = match self.shader {
            Shader::Standard => (surface.rough, surface.metal, 0., 0.),
            Shader::Glass => {
                surface.dielectric = 0.08;
                (0.06, 0., 0., 0.)
            }
            Shader::Mirror => (0.025, 1., 0., 0.),
            Shader::Wood => (0.45, 0., 0.18, 0.),
            Shader::Plaster => (0.88, 0., 0.12, 0.),
            Shader::Fabric => (0.9, 0., 0.28, 0.35),
            Shader::Concrete => (0.84, 0., 0.22, 0.),
            Shader::WetConcrete => (0.76, 0., 0.18, 0.),
            Shader::WeatheredWall => (0.82, 0., 0.24, 0.),
            Shader::BrushedMetal => (0.28, 0.92, 0.08, 0.),
            Shader::PaintedMetal => (0.42, 0.38, 0.30, 0.02),
            Shader::BuildingFacade => (0.88, 0.04, 0.30, 0.),
            Shader::WeatheredMetal => (0.32, 0.55, 0.18, 0.),
            Shader::Terrain => (0.88, 0.0, 0.38, 0.),
            Shader::Foliage => (0.58, 0.0, 0.08, 0.15),
        };
        surface.rough = self.rough.unwrap_or(rough);
        surface.metal = self.metal.unwrap_or(metal);
        surface.sheen = self.sheen.unwrap_or(sheen);
        if let Some(gc) = self.glint_cap {
            surface.glint_cap = gc;
        }
        if !matches!(
            self.shader,
            Shader::Wood
                | Shader::Plaster
                | Shader::Fabric
                | Shader::Concrete
                | Shader::WetConcrete
                | Shader::WeatheredWall
                | Shader::BrushedMetal
                | Shader::PaintedMetal
                | Shader::BuildingFacade
                | Shader::WeatheredMetal
                | Shader::Terrain
                | Shader::Foliage
        ) {
            return;
        }
        let scale = self.scale.unwrap_or(1.);
        let world_p = p;
        let p = p * scale;
        let orig_n = *n;
        let base_color = surface.base;
        let base_rough = surface.rough;
        let base_metal = surface.metal;
        let wear = self
            .wear
            .unwrap_or(if matches!(self.shader, Shader::BuildingFacade) {
                0.15
            } else {
                0.45
            });
        let wetness = self.wetness.unwrap_or(0.55);
        let is_horiz = orig_n.1.abs() > 0.72;
        let [x, y, z] = n.a().map(f64::abs);
        let axis = if x > y && x > z {
            V(0., 0., 1.)
        } else {
            V(1., 0., 0.)
        };
        let t = (axis - *n * n.dot(axis)).unit();
        let b = n.cross(t);
        let axes = if y >= x && y >= z {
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
        let cell_hash = |bx: i64, by: i64, bz: i64| -> f64 {
            let mut h = (bx as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
                ^ (by as u64).wrapping_mul(0xc2b2_ae3d_27d4_eb4f)
                ^ (bz as u64).wrapping_mul(0x1656_67b1_9e37_79f9);
            h ^= h >> 30;
            h = h.wrapping_mul(0xbf58_476d_1ce4_e5b9);
            h ^= h >> 27;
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
                let (grain, g_grain) = fbm_grad(V(up * 2.2, v * 45. + row * 13., q.1 * 2.));
                let tone = (0.78 + grain * 0.42) * (0.58 + 0.42 * joint);
                let dh_dq = if need_bump {
                    let dh_grain = axes.0 * (g_grain.0 * 2.2 / 1.3)
                        + axes.1 * (g_grain.1 * 45.)
                        + V::Y * (g_grain.2 * 2.);
                    let j_dt = (joint_at(q + t * eps) - joint) / eps;
                    let j_db = (joint_at(q + b * eps) - joint) / eps;
                    dh_grain * 0.0025 + (t * j_dt + b * j_db) * 0.003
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
            Shader::Concrete | Shader::WetConcrete => {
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
                    let uu = qq.dot(axes.0);
                    let vv = qq.dot(axes.1);
                    let joint_u = ((uu / 1.8) - (uu / 1.8).round()).abs() * 1.8;
                    let joint_v = ((vv / 2.2) - (vv / 2.2).round()).abs() * 2.2;
                    (joint_u.min(joint_v) / 0.006).clamp(0., 1.)
                };
                let seam = seam_at(q);
                let mold_mask = smoothstep(0.42, 0.76, blotch);
                let mold = 1. - wear * 0.44 * mold_mask;
                let crack_dark = 1. - wear * 0.42 * crack;
                let mut dry_tone =
                    (0.78 + 0.22 * blotch + 0.14 * mottle + 0.08 * sand + 0.04 * grit)
                        * mold
                        * crack_dark
                        * (0.64 + 0.36 * seam);
                let y_w = q.1 / scale;
                if !matches!(self.shader, Shader::WetConcrete) {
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
                let mut rough_val =
                    (base_rough + (0.60 - blotch) * 0.14 + 0.08 * crack).clamp(0.10, 0.98);
                let base_h = 0.0018 * sand + 0.0007 * grit + 0.0014 * mottle - 0.0042 * crack
                    + 0.0020 * seam;
                let mut dh_dq = if need_bump {
                    let seam_dt = (seam_at(q + t * eps) - seam) / eps;
                    let seam_db = (seam_at(q + b * eps) - seam) / eps;
                    let crack_g = crack_raw_g * (smoothstep_deriv(0.75, 0.94, crack_raw) * 1.75);
                    sand_g * (0.0018 * 28.) + grit_g * (0.0007 * 64.) + mottle_g * (0.0014 * 3.4)
                        - crack_g * 0.0042
                        + (t * seam_dt + b * seam_db) * 0.0020
                } else {
                    V::default()
                };
                if matches!(self.shader, Shader::WetConcrete) {
                    let pw_off = warp(q * 0.62) * 0.42;
                    let pw = q + pw_off;
                    let pf_arg = V(pw.0 * 0.50 + 2.4, pw.1 * 0.28, pw.2 * 0.58 - 1.3);
                    let (puddle_field, pf_raw_g) = if need_bump {
                        fbm5_grad(pf_arg)
                    } else {
                        (fbm5(pf_arg), V::default())
                    };
                    let thresh = 0.61 - wetness * 0.35;
                    let wet_core = smoothstep(thresh, thresh + 0.22, puddle_field);
                    let damp_film = smoothstep(thresh - 0.22, thresh + 0.12, puddle_field);
                    let wet_rim = damp_film * (1. - wet_core);
                    let gutter_grime = smoothstep(0.86, 1.24, world_p.0.abs());
                    let track = 1. - wear * 0.18 * (1. - smoothstep(0.0, 0.85, world_p.0.abs()));
                    let water_darken = (1.
                        - 0.30 * wet_core
                        - 0.16 * damp_film
                        - 0.10 * wet_rim
                        - 0.18 * gutter_grime)
                        * track;
                    rgb = [
                        rgb[0] * water_darken,
                        rgb[1] * water_darken * (1. - 0.04 * gutter_grime),
                        rgb[2] * water_darken * (1. - 0.08 * gutter_grime),
                    ];
                    let damp_rough =
                        (rough_val + (0.34 - rough_val) * damp_film + (0.5 - mottle) * 0.10)
                            .clamp(0.18, 0.94);
                    rough_val = damp_rough + (0.045 - damp_rough) * wet_core;
                    if need_bump {
                        let pf_g = V(pf_raw_g.0 * 0.50, pf_raw_g.1 * 0.28, pf_raw_g.2 * 0.58);
                        let wc_g = pf_g * smoothstep_deriv(thresh, thresh + 0.22, puddle_field);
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
                let _ = (fine, grit_w);
                let flake_signal = macro_peel + (fracture - 0.5) * 0.30 + (chip_teeth - 0.5) * 0.14;
                let dado_y = self.dado_height.unwrap_or(1.12);
                let is_dado =
                    self.secondary_color.is_some() && y_w < dado_y + (macro_peel - 0.5) * 0.035;
                let damp_zone = (1. - smoothstep(0.0, 0.42, y_w.max(0.))) * 0.16
                    + (1. - smoothstep(0.0, 0.13, (y_w - dado_y).abs())) * 0.13
                    + smoothstep(2.35, 2.75, y_w) * 0.12;
                let cut = (0.83 - wear * 0.13 - damp_zone).clamp(0.55, 0.90);
                let peel = smoothstep(cut, cut + 0.022, flake_signal);
                let lip_lo = smoothstep(cut - 0.024, cut, flake_signal);
                let lip = lip_lo * (1. - peel);
                let undercut = smoothstep(cut, cut + 0.032, flake_signal)
                    * (1. - smoothstep(cut + 0.032, cut + 0.068, flake_signal));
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
                        * (1. - stain_k * (1. - stain_tint[i]) * 0.75)
                        * drip
                        * crack_dark
                        + 0.04 * lip * paint_rgb[i].max(0.15);
                    let under = exposed_base[i]
                        * mortar_grit
                        * crack_dark
                        * rising_damp
                        * (1. - 0.34 * undercut);
                    rgb[i] = (coated + (under - coated) * peel).clamp(0., 1.);
                }
                let coat_rough = if is_dado {
                    (base_rough * 0.66).clamp(0.28, 0.88)
                } else {
                    base_rough
                };
                let rough_val =
                    (coat_rough + (0.94 - coat_rough) * peel + 0.12 * (1. - drip) + 0.08 * crack)
                        .clamp(0.05, 1.);
                let dh_dq = if need_bump {
                    let stain_g = V(
                        stain_raw_g.0 * 1.15,
                        stain_raw_g.1 * 0.34,
                        stain_raw_g.2 * 1.15,
                    );
                    let mp_g = V(mp_raw_g.0 * 1.45, mp_raw_g.1 * 1.65, mp_raw_g.2 * 1.45);
                    let crack_g = crack_raw_g * (smoothstep_deriv(0.77, 0.95, crack_raw) * 2.2);
                    let flake_g = mp_g + frac_raw_g * (0.30 * 3.6) + teeth_g * (0.14 * 36.);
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
                    let peel_g = d_peel_arg * smoothstep_deriv(cut, cut + 0.022, flake_signal);
                    let lip_lo_g = d_peel_arg * smoothstep_deriv(cut - 0.024, cut, flake_signal);
                    let lip_g = lip_lo_g * (1. - peel) - peel_g * lip_lo;
                    fine_g * (0.0011 * 38.) + grit_g * (0.0005 * 92.) - peel_g * 0.0024
                        + lip_g * 0.0018
                        - crack_g * 0.0022
                        + stain_g * 0.0007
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
                let rock_src = self.secondary_color.unwrap_or([0.34, 0.30, 0.25]);
                let varnish = 1.0
                    - 0.24
                        * smoothstep(0.60, 0.90, steep)
                        * smoothstep(
                            0.45,
                            0.80,
                            noise(V(world_p.0 * 0.08, world_p.1 * 0.01, world_p.2 * 0.08)),
                        );
                let rock_rgb = rock_src.map(|c| c * band_mod * varnish);
                let mut rgb =
                    std::array::from_fn(|k| soil_rgb[k] + (rock_rgb[k] - soil_rgb[k]) * steep);
                let mut rough_val = base_rough + steep * 0.05;
                let snow_line = self.dado_height.unwrap_or(0.0);
                if snow_line > 1.0 {
                    let ragged = (fbm(V(world_p.0 * 0.006, 0.0, world_p.2 * 0.006)) - 0.5) * 45.0;
                    let snow_h = snow_line + ragged;
                    let snow = smoothstep(snow_h - 14.0, snow_h + 18.0, world_p.1)
                        * smoothstep(0.42, 0.72, orig_n.1);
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
}
