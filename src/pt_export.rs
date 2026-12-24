//! Static or clip-evaluated (`time_s`), opaque, double-sided metallic/roughness interchange for the Path workers.
//! Source values are glTF linear factors and unconverted RGBA8 maps, not preview lighting.
//! FFT2 is FFT1 plus a tail of instance groups: a u32 group count, then per group u32 first face,
//! face count and transform count, and the transforms as column-major f32 4x4 matrices. Each group's
//! model is stored once, in its own space, after every static face.
use crate::{
    R,
    environment::{TerrainBuilt, TerrainConfig, build_terrain_mesh, parse_instance_groups},
    fail,
    json::{J, arr, num, obj, parse, st},
    material::{GpuPaintDesc, Materials, Texture},
    math::{M, Tr, V},
    model::{Clip, Model, World},
};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, hash_map::Entry},
    fs::File,
    io::{BufWriter, Write},
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

mod foliage;
mod terrain;

const NATIVE_EXTENSIONS: &[&str] = &[
    "KHR_mesh_quantization",
    "KHR_materials_emissive_strength",
    "KHR_materials_specular",
];
const HARD_BLOCKED_EXTENSIONS: &[&str] = &[
    "KHR_draco_mesh_compression",
    "EXT_meshopt_compression",
    "KHR_texture_basisu",
    "EXT_texture_webp",
];

pub fn export(job: &Path, out: &Path) -> Result<(), String> {
    export_at(job, out, 0.0)
}

pub fn export_at(job: &Path, out: &Path, time_s: f64) -> Result<(), String> {
    if !time_s.is_finite() || time_s < 0. {
        return Err("path: time must be a finite non-negative number".into());
    }
    write_scene_inner(job, Some(out), time_s, &[])
        .map(|_| ())
        .map_err(|e| e.to_string())
}

pub fn export_sequence(job: &Path, out: &Path, times_file: &Path) -> Result<J, String> {
    let inner = || -> R<J> {
        let budget = crate::system::mem_budget_bytes();
        let parsed = parse(&crate::buffers::read_file(times_file, budget as u64)?)?;
        let items = parsed.items()?;
        if items.is_empty() {
            return fail("path: --times-file must contain at least one time");
        }
        let mut times = Vec::with_capacity(items.len());
        for v in items {
            let t = v.f()?;
            if !t.is_finite() || t < 0.0 {
                return fail("path: --times-file entries must be finite non-negative seconds");
            }
            times.push(t);
        }
        write_scene_inner(job, Some(out), times[0], &times[1..])
    };
    inner().map_err(|e| e.to_string())
}

pub fn inspect(job: &Path) -> R<J> {
    write_scene_inner(job, None, 0.0, &[])
}

pub fn patch_dof_cameras(
    job: &Path,
    cams: &Path,
    first: usize,
    count: usize,
    step: usize,
) -> Result<(), String> {
    let inner = || -> R<()> {
        let budget = crate::system::mem_budget_bytes();
        let j = parse(&crate::buffers::read_file(job, budget as u64)?)?;
        let mut unsupported = Vec::new();
        validate_dof(&j, &mut unsupported)?;
        if !unsupported.is_empty() {
            return fail(&format!(
                "path: unsupported fields {}",
                unsupported.join(", ")
            ));
        }
        let d = &j["dof"];
        if *d == J::Null || *d == J::Bool(false) {
            return Ok(());
        }
        let (aperture, focus_distance, focus_keys) = if *d == J::Bool(true) {
            (2.0, None, &[][..])
        } else {
            (
                d["aperture"].opt_f(2.0)?,
                (d["focus_distance"] != J::Null)
                    .then(|| d["focus_distance"].f())
                    .transpose()?,
                d["focus_keys"].list()?,
            )
        };
        if aperture <= 0.0 {
            return Ok(());
        }
        let mut bytes = std::fs::read(cams)?;
        let expected = 4usize
            .checked_add(count.checked_mul(32).ok_or("camera byte overflow")?)
            .ok_or("camera byte overflow")?;
        if bytes.len() != expected {
            return fail(&format!(
                "path: expected {expected} camera bytes in {}, got {}",
                cams.display(),
                bytes.len()
            ));
        }
        let hdr_count = u32::from_le_bytes(bytes[0..4].try_into().unwrap()) as usize;
        if hdr_count != count {
            return fail("path: camera file count mismatch");
        }
        let rd_f32 = |at: usize| f32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as f64;
        let mut pairs = Vec::with_capacity(count);
        let mut any_blur = false;
        for i in 0..count {
            let base = 4 + i * 32;
            let eye = V(rd_f32(base), rd_f32(base + 4), rd_f32(base + 8));
            let target = V(rd_f32(base + 12), rd_f32(base + 16), rd_f32(base + 20));
            let fov_deg = rd_f32(base + 24);
            let frame = first
                .checked_add(i.checked_mul(step).ok_or("frame overflow")?)
                .ok_or("frame overflow")?;
            let focus_m = if !focus_keys.is_empty() {
                crate::shot::direct::focus(focus_keys, frame)?
            } else if let Some(fd) = focus_distance {
                fd
            } else {
                (eye - target).len().max(1e-3)
            };
            let lens_radius_m =
                aperture * (8.0 / 540.0) * focus_m * (fov_deg.to_radians() * 0.5).tan();
            if !focus_m.is_finite() || focus_m <= 0.0 || !lens_radius_m.is_finite() {
                return fail("path: invalid computed DOF parameters");
            }
            if lens_radius_m > 0.0 {
                any_blur = true;
            }
            pairs.push((focus_m as f32, lens_radius_m as f32));
        }
        if any_blur {
            bytes.reserve(count * 8);
            for (focus_m, lens_radius_m) in pairs {
                bytes.extend(focus_m.to_le_bytes());
                bytes.extend(lens_radius_m.to_le_bytes());
            }
            std::fs::write(cams, bytes)?;
        }
        Ok(())
    };
    inner().map_err(|e| e.to_string())
}

fn overrides(j: &J) -> R<BTreeMap<&str, &J>> {
    let mut rules = BTreeMap::new();
    let Some(rows) = j.obj()?.get("path_materials") else {
        return Ok(rules);
    };
    for row in rows.items()? {
        let name = row["name"].s()?;
        if name.trim().is_empty() || rules.insert(name, row).is_some() {
            return fail("path_materials: empty or duplicate name");
        }
        if row.obj()?.len() == 1 {
            return fail("path_materials: expected one or more factors");
        }
        for (k, v) in row.obj()? {
            let valid = match k.as_str() {
                "name" => true,
                "base" => v.numbers::<3>()?.iter().all(|x| (0.0..=1.0).contains(x)),
                "emission" => v
                    .numbers::<3>()?
                    .iter()
                    .all(|x| (0.0..=f32::MAX as f64).contains(x)),
                "roughness" | "metallic" | "diffuse_transmission" => (0.0..=1.0).contains(&v.f()?),
                _ => false,
            };
            if !valid {
                return fail(&format!("path_materials: invalid {k} for {name}"));
            }
        }
    }
    Ok(rules)
}

// Preserve the 48-byte record. Below -1 the low byte of -(slot+2)
// is 0 for a closed scattering volume or 1..255 for a thin sheet.
fn normal_slot(index: i32, name: &str, photo: bool, explicit: Option<f64>) -> R<i32> {
    let fraction = if let Some(value) = explicit {
        let q = (value * 255.).round() as i64;
        if q == 0 {
            return Ok(index);
        }
        q
    } else if photo {
        let lower = name.to_ascii_lowercase();
        let mut words = lower.split(|c: char| !c.is_alphabetic());
        if words.clone().any(|w| {
            matches!(
                w,
                "bark"
                    | "branch"
                    | "trunk"
                    | "wood"
                    | "stem"
                    | "fruit"
                    | "apple"
                    | "orange"
                    | "banana"
                    | "grape"
                    | "peach"
                    | "peel"
                    | "나무껍질"
                    | "과일"
                    | "껍질"
            )
        }) {
            return Ok(index);
        }
        if words.clone().any(|w| {
            matches!(
                w,
                "leaf" | "leaves" | "foliage" | "petal" | "petals" | "나뭇잎" | "잎" | "꽃잎"
            )
        }) {
            89 // 35% diffuse transmission
        } else if words.any(|w| {
            matches!(
                w,
                "wax" | "beeswax" | "skin" | "왁스" | "밀랍" | "피부" | "살결" | "얼굴피부"
            )
        }) {
            0
        } else {
            return Ok(index);
        }
    } else {
        return Ok(index);
    };
    Ok(i32::try_from(-2 - (i64::from(index) + 1) * 256 - fraction)?)
}

#[test]
fn scattering_materials() {
    for index in [-1, 0, 22] {
        for name in [
            "bark_broadleaf_26",
            "fruit_skin",
            "apple_wax",
            "나무껍질_피부",
        ] {
            assert_eq!(normal_slot(index, name, true, None).unwrap(), index);
        }
        let closed = -2 - (index + 1) * 256;
        for name in ["Wax.001", "Body_Skin", "밀랍", "피부"] {
            assert_eq!(normal_slot(index, name, true, None).unwrap(), closed);
            assert_eq!(normal_slot(index, name, false, None).unwrap(), index);
            assert_eq!(normal_slot(index, name, true, Some(0.)).unwrap(), index);
            assert_eq!(
                normal_slot(index, name, false, Some(0.35)).unwrap(),
                closed - 89
            );
        }
        assert_eq!(
            normal_slot(index, "leaf_pine_sun_27", true, None).unwrap(),
            closed - 89
        );
    }
}

// Match entire words, including DCC prefixes, CamelCase and numbered copies.
fn material_key(name: &str) -> String {
    let mut key = String::new();
    let mut lower = false;
    for c in name.chars() {
        #[allow(clippy::collapsible_if)]
        if !c.is_alphabetic() || (lower && c.is_uppercase()) {
            if !key.is_empty() && !key.ends_with('_') {
                key.push('_');
            }
        }
        if c.is_alphabetic() {
            key.extend(c.to_lowercase());
        }
        lower = c.is_lowercase();
    }
    key.truncate(key.trim_end_matches('_').len());
    key
}

fn lamp(key: &str, color: [f64; 3]) -> Option<[f64; 3]> {
    let has = |word| key.split('_').any(|w| w == word);
    let ends = |suffix: &str| {
        key.strip_suffix(suffix)
            .is_some_and(|p| p.is_empty() || p.ends_with('_'))
    };
    if [
        "off", "unlit", "broken", "housing", "frame", "pole", "post", "mount", "socket", "wire",
        "cable", "shade", "bracket", "fixture", "지주", "기둥",
    ]
    .iter()
    .any(|w| has(*w))
    {
        return None;
    }
    let last = key.rsplit('_').next()?;
    Some(match last {
        "streetlight" | "가로등" | "街灯" => [42., 35., 24.],
        "lamp" | "light" if has("street") => [42., 35., 24.],
        "backlight" | "백라이트" | "バックライト" => color.map(|x| 1.4 * x),
        "light" if has("back") => color.map(|x| 1.4 * x),
        "간판등" | "看板灯" => [3., 1.6, 0.8],
        "light" if has("sign") => [3., 1.6, 0.8],
        "점등창" => [0.16, 0.10, 0.055],
        "window" if ends("lit_window") => [0.16, 0.10, 0.055],
        "형광등" | "蛍光灯" | "fluorescent" => [14., 18., 21.],
        "light" | "tube" if has("fluor") || has("fluorescent") || has("cool") => [14., 18., 21.],
        "bulb" | "전구" | "電球" => [14., 7.9, 3.9],
        "light" if has("warm") || has("pendant") || has("ceiling") => [14., 7.9, 3.9],
        "led" | "neon" | "네온" | "ネオン" | "headlight" | "headlamp" | "taillight"
        | "taillamp" | "downlight" | "spotlight" => color.map(|x| 14. * x),
        "lamp" | "light" if has("head") || has("tail") || has("brake") => color.map(|x| 14. * x),
        // A turn signal is off unless the scene says otherwise.
        "amber" | "yellow" if has("indicator") => return None,
        "red" | "green" | "blue" | "amber" | "yellow"
            if has("signal") || has("indicator") || has("warning") || has("led") =>
        {
            match last {
                "red" => [42., 0.8, 0.3],
                "green" => [0.5, 24., 2.],
                "blue" => [0.4, 3., 28.],
                _ => [25., 9., 0.8],
            }
        }
        _ => return None,
    })
}

fn photo_defaults(
    mat: &J,
    name: &str,
    night: bool,
    vertex_color: bool,
    p: &mut crate::material::GpuPaintDesc,
) -> R<Option<f64>> {
    use crate::modeler::materials::{VOCAB, parse_srgb, srgb_to_linear_channel};
    let key = material_key(name);
    let has = |word| key.split('_').any(|w| w == word);
    let mr = &mat["pbrMetallicRoughness"];
    let presets = crate::material::material_presets();
    let preset = if presets[&key[..]] != J::Null {
        &key[..]
    } else {
        key.split('_')
            .rev()
            .find_map(|word| {
                Some(match word {
                    "wood" | "cedar" | "oak" | "timber" | "walnut" | "목재" | "나무" | "木材" => {
                        if has("dark") {
                            "dark_wood"
                        } else {
                            "warm_wood"
                        }
                    }
                    "concrete" | "cement" | "콘크리트" | "コンクリート" => {
                        if has("wet") {
                            "concrete_wet"
                        } else {
                            "concrete_dry"
                        }
                    }
                    "steel" | "stainless" | "강철" | "스테인리스" | "metal" | "aluminum"
                    | "aluminium" | "金属" | "금속" => {
                        if has("painted") {
                            "painted_steel"
                        } else {
                            "brushed_steel"
                        }
                    }
                    "stone" | "rock" | "돌" | "石材" => "rough_stone",
                    "fabric" | "cloth" | "cotton" | "직물" | "布" => "matte_fabric",
                    "leaf" | "leaves" | "잎" | "foliage" | "葉" => "foliage",
                    "soil" | "earth" | "dirt" | "토양" | "土" => "packed_earth",
                    "plaster" | "stucco" | "석고" => "plaster_clean",
                    _ => return None,
                })
            })
            .unwrap_or("")
    };
    let fields = &presets[preset]["fields"];
    let defaults = if *fields != J::Null {
        let color = if fields["color"] == J::Null {
            [0.09, 0.21, 0.035]
        } else {
            fields["color"].numbers()?
        };
        Some((
            color,
            fields["metallic"].opt_f(0.)?,
            fields["roughness"].f()?,
        ))
    } else if let Some(v) = VOCAB.iter().find(|v| v.0 == key || has(v.0)) {
        Some((
            parse_srgb(&st(v.1), name)?.0.map(srgb_to_linear_channel),
            v.2,
            v.3,
        ))
    } else if has("rubber") || has("고무") || has("ゴム") {
        Some(([0.025; 3], 0., 0.75))
    } else if has("plastic") || has("플라스틱") || has("樹脂") {
        Some(([0.45; 3], 0., 0.38))
    } else if has("ceramic") || has("도자기") || has("陶器") {
        Some(([0.76, 0.74, 0.70], 0., 0.18))
    } else if has("asphalt") || has("아스팔트") || has("アスファルト") {
        Some(([0.055; 3], 0., if has("wet") { 0.27 } else { 0.9 }))
    } else {
        None
    };
    if let Some((color, metal, rough)) = defaults {
        if !vertex_color && mr["baseColorFactor"] == J::Null && mr["baseColorTexture"] == J::Null {
            p.factor[..3].copy_from_slice(&color);
        }
        if mr["metallicRoughnessTexture"] == J::Null {
            if mr["roughnessFactor"] == J::Null {
                p.rough = rough;
            }
            if mr["metallicFactor"] == J::Null {
                p.metallic = metal;
            }
        }
    }
    #[allow(clippy::collapsible_if)]
    if night && mat["emissiveFactor"] == J::Null && p.emission == [0.; 3] {
        if let Some(rgb) = lamp(&key, [p.factor[0], p.factor[1], p.factor[2]]) {
            p.emission = rgb;
        }
    }
    // A thin printed diffuser transmits the light behind it without washing out its artwork.
    let diffuser = night
        && mr["baseColorTexture"] != J::Null
        && mat["doubleSided"] == J::Bool(true)
        && (has("backlit")
            || has("lightbox")
            || has("display")
            || has("diffuser")
            || (key.ends_with("_face") && p.rough < 0.2 && !has("skin") && !has("head")));
    Ok(diffuser.then_some(0.75))
}

fn validate_dof(j: &J, unsupported: &mut Vec<String>) -> R<()> {
    let d = &j["dof"];
    match d {
        J::Null | J::Bool(_) => return Ok(()),
        J::Obj(_) => {}
        _ => return fail("path: dof must be a boolean or object"),
    }
    for key in ["focus_actor", "focus_bone"] {
        if d[key] != J::Null {
            unsupported.push(format!("dof.{key}"));
        }
    }
    let aperture = d["aperture"].opt_f(2.0)?;
    if !aperture.is_finite() || aperture < 0.0 {
        return fail("path: dof.aperture must be finite and >= 0");
    }
    if d["focus_distance"] != J::Null {
        let fd = d["focus_distance"].f()?;
        if !fd.is_finite() || fd <= 0.0 {
            return fail("path: dof.focus_distance must be finite and > 0");
        }
    }
    let keys = d["focus_keys"].list()?;
    if !keys.is_empty() {
        if ["focus_distance", "focus_actor", "focus_bone"]
            .iter()
            .any(|k| d[k] != J::Null)
        {
            return fail("dof.focus_keys conflicts with fixed or actor focus");
        }
        for k in keys {
            let m = k["m"].f()?;
            if !m.is_finite() || m <= 0.0 {
                return fail("path: dof.focus_keys m must be finite and > 0");
            }
            crate::timeline::ease(&k["ease"], 0.5)?;
        }
        for pair in keys.windows(2) {
            if pair[0]["frame"].u()? >= pair[1]["frame"].u()? {
                return fail("dof.focus_keys: frames must increase");
            }
        }
    }
    Ok(())
}

/// Root fields that `render.py --photoreal` handles itself. Keep in step with its `job.pop` calls.
fn photoreal_field(key: &str, value: &J) -> bool {
    match key {
        "lighting" | "ev" | "auto_exposure" | "look_preset" | "size" | "width" | "height"
        | "fps" | "start_frame" | "end_frame" | "frame" | "output" => true,
        "atmosphere" => matches!(value, J::Obj(_)),
        "auto" => *value == J::Bool(true),
        "renderer" => value.s().is_ok_and(|v| v == "gpu"),
        _ => false,
    }
}

/// `path_materials` for `tool describe` and `tool search`. It is not in the shot schema because the
/// normal renderer does not read it. `overrides` below checks it.
pub(crate) fn path_materials_schema() -> &'static J {
    static SCHEMA: std::sync::LazyLock<J> = std::sync::LazyLock::new(|| {
        parse(br#"{"type":"array","description":"Photoreal only (formframe shot JOB.json --photoreal on). The normal renderer rejects it and uses material_overrides. Factors for the GLB material of this exact name. List names with: formframe path --inspect JOB.json","items":{"type":"object","required":["name"],"additionalProperties":false,"properties":{"name":{"type":"string","description":"GLB material name, exact."},"base":{"type":"array","items":{"type":"number"},"minItems":3,"maxItems":3,"description":"Linear RGB base color factor, 0..1."},"metallic":{"type":"number","minimum":0,"maximum":1},"roughness":{"type":"number","minimum":0,"maximum":1},"emission":{"type":"array","items":{"type":"number","minimum":0},"minItems":3,"maxItems":3,"description":"Linear RGB radiance, for example [12,6,2]. Values above 1 are allowed."},"diffuse_transmission":{"type":"number","minimum":0,"maximum":1,"description":"Light passed through a thin sheet such as a leaf."}}}}"#)
            .expect("path_materials schema")
    });
    &SCHEMA
}

fn validate(a: &J, root: bool, unsupported: &mut Vec<String>, prefix: &str) -> R<()> {
    for k in a.obj()?.keys() {
        if !matches!(
            k.as_str(),
            "model" | "clip" | "offset" | "rot_deg" | "scale" | "label"
        ) && !(root
            && matches!(
                k.as_str(),
                "op" | "actors"
                    | "camera"
                    | "camera_keys"
                    | "path_materials"
                    | "terrain"
                    | "instances"
                    | "dof"
                    | "allow_extension_fallback"
            ))
        {
            unsupported.push(format!("{prefix}{k}"));
        }
    }
    if root && a["op"] != J::Null && a["op"].s()? != "shot" {
        return fail("path: expected shot");
    }
    if root && a["allow_extension_fallback"] != J::Null {
        a["allow_extension_fallback"].flag()?;
    }
    if a["clip"] != J::Null && a["clip"].s()?.trim().is_empty() {
        return fail(&format!("path: empty {prefix}clip"));
    }
    Ok(())
}

fn pack_mr_emissive(mr: i32, em: i32) -> R<i32> {
    if em < 0 {
        return Ok(mr);
    }
    if !(-1..=0x7ffe).contains(&mr) || em > 0x7fff {
        return fail("path: texture index exceeds packed emissive/mrMap range");
    }
    let packed = ((mr + 1) & 0x7fff) | ((em & 0x7fff) << 15);
    Ok(-2 - packed)
}

fn append_vertex(out: &mut Vec<u8>, pos: V, normal: V, uv: [f64; 2], color: [f32; 3]) -> R<()> {
    for v in pos
        .a()
        .into_iter()
        .chain(normal.unit().a())
        .chain(uv)
        .map(|v| v as f32)
        .chain(color)
    {
        if !v.is_finite() {
            return fail("path: invalid vertex");
        }
        out.extend(v.to_le_bytes());
    }
    Ok(())
}

struct DynamicActor {
    model: Arc<Model>,
    paints: Arc<Materials>,
    place: M,
    clip: Clip,
    uv_sets: Vec<Option<usize>>,
    v_start: u32,
    v_count: u32,
}

fn append_actor_vertices(out: &mut Vec<u8>, actor: &DynamicActor, world: &World) -> R<()> {
    for (mid, m) in actor.model.meshes.iter().enumerate() {
        let uv = actor.uv_sets[mid].and_then(|set| actor.paints.uv_set(mid, set));
        let points = m.skin(world);
        for (idx, (pos, n)) in points.into_iter().zip(m.skin_normals(world)).enumerate() {
            let color = m.colors.get(idx).copied().unwrap_or([1.; 4]);
            append_vertex(
                out,
                actor.place.pt(pos),
                actor.place.normal(n),
                uv.map_or([0.; 2], |u| u[idx]),
                [color[0], color[1], color[2]],
            )?;
        }
    }
    Ok(())
}

/// The scene sections in file order. `keep` is false for `--inspect`, which only counts.
#[derive(Default)]
struct Scene<'a> {
    keep: bool,
    photo: bool,
    night: bool,
    allow_fallback: bool,
    rules: BTreeMap<&'a str, &'a J>,
    names: BTreeMap<String, Vec<usize>>,
    warnings: Vec<String>,
    vertices: usize,
    triangles: usize,
    textures: i32,
    verts: Vec<u8>,
    faces: Vec<u8>,
    mats: Vec<u8>,
    image_ids: HashMap<Arc<Texture>, i32>,
    images: Vec<Arc<Texture>>,
    lo: [f64; 3],
    hi: [f64; 3],
}

impl Scene<'_> {
    // Match dimensions and pixels, never a GLB-local texture index. The worker
    // still selects linear or sRGB sampling independently for each material slot.
    fn image(&mut self, tex: &Arc<Texture>) -> R<i32> {
        let vacant = match self.image_ids.entry(tex.clone()) {
            Entry::Occupied(found) => return Ok(*found.get()),
            Entry::Vacant(vacant) => vacant,
        };
        let id = self.textures;
        self.textures = id.checked_add(1).ok_or("too many textures")?;
        vacant.insert(id);
        if self.keep {
            self.images.push(tex.clone());
        }
        Ok(id)
    }

    fn pack_base_spec(&mut self, base: i32, spec_rgb: [f64; 3], name: &str) -> i32 {
        if spec_rgb.iter().all(|&x| x == 1.0) {
            return base;
        }
        if base < -1 || base + 1 >= 1024 {
            self.warnings.push(format!(
                "path: specular factor on material '{name}' omitted because baseMap index {base} exceeds packed 10-bit slot"
            ));
            return base;
        }
        let q: [i32; 3] =
            std::array::from_fn(|c| (spec_rgb[c] * 64.0).round().clamp(0.0, 127.0) as i32);
        let packed = ((base + 1) & 0x3ff) | (q[0] << 10) | (q[1] << 17) | (q[2] << 24);
        match i32::try_from(-2i64 - i64::from(packed)) {
            Ok(slot) => slot,
            Err(_) => {
                self.warnings.push(format!(
                    "path: specular factor on material '{name}' omitted due to packed baseMap overflow"
                ));
                base
            }
        }
    }

    /// `maps`: base color, metallic-roughness, normal and emissive image, -1 for none.
    fn material(
        &mut self,
        name: &str,
        mut p: GpuPaintDesc,
        mut thin: Option<f64>,
        [base, mr, normal, emissive]: [i32; 4],
        spec_rgb: [f64; 3],
    ) -> R<u32> {
        let id = self.mats.len() / 48;
        self.names.entry(name.into()).or_default().push(id);
        if let Some(rule) = self.rules.get(name) {
            if rule["diffuse_transmission"] != J::Null {
                thin = Some(rule["diffuse_transmission"].f()?);
            }
            if rule["base"] != J::Null {
                p.factor[..3].copy_from_slice(&rule["base"].numbers::<3>()?);
            }
            if rule["emission"] != J::Null {
                p.emission = rule["emission"].numbers()?;
            }
            p.metallic = rule["metallic"].opt_f(p.metallic)?;
            p.rough = rule["roughness"].opt_f(p.rough)?;
        }
        // The worker rejects these too, but without a name and only after the export.
        for (field, value) in [("metallicFactor", p.metallic), ("roughnessFactor", p.rough)] {
            if !(0.0..=1.0).contains(&value) {
                return fail(&format!(
                    "path: material '{name}': {field} {value} is outside 0..1"
                ));
            }
        }
        for f in [
            p.factor[0],
            p.factor[1],
            p.factor[2],
            p.metallic,
            p.rough,
            p.scale,
        ] {
            self.mats.extend((f as f32).to_le_bytes());
        }
        let base_packed = self.pack_base_spec(base, spec_rgb, name);
        let mr_packed = pack_mr_emissive(mr, emissive)?;
        for index in [
            base_packed,
            mr_packed,
            normal_slot(normal, name, self.photo, thin)?,
        ] {
            self.mats.extend(index.to_le_bytes());
        }
        for f in p.emission {
            self.mats.extend((f as f32).to_le_bytes());
        }
        Ok(u32::try_from(id)?)
    }

    fn vertex(&mut self, pos: V, normal: V, uv: [f64; 2], color: [f32; 3]) -> R<()> {
        append_vertex(&mut self.verts, pos, normal, uv, color)
    }

    fn triangle(&mut self, base: u32, corners: [usize; 3], material: u32) -> R<()> {
        for idx in corners {
            self.faces.extend(
                base.checked_add(u32::try_from(idx)?)
                    .ok_or("path index overflow")?
                    .to_le_bytes(),
            );
        }
        self.faces.extend(material.to_le_bytes());
        Ok(())
    }

    /// Evaluated geometry of one model. `tint` marks an instance prototype, which also takes the
    /// finish of its group's material overrides.
    #[allow(clippy::too_many_arguments)]
    fn model(
        &mut self,
        path: &Path,
        model: &Model,
        paints: &Materials,
        place: M,
        animated: Option<World>,
        tint: Option<[f32; 3]>,
        pixels_per_unit: Option<f64>,
    ) -> R<Vec<Option<usize>>> {
        let rest = model.world(&model.rest);
        let world = animated.as_ref().unwrap_or(&rest);
        let winding = place.winding();
        let mut ids = BTreeMap::new();
        for (id, tex) in paints.image_entries() {
            ids.insert(id, self.image(tex)?);
        }
        let mut uv_sets = Vec::with_capacity(model.meshes.len());
        for (mid, m) in model.meshes.iter().enumerate() {
            let mut p = paints.paint_desc(mid);
            let mut name = "";
            let mut thin = None;
            let mut spec_rgb = [1.0f64; 3];
            if let Some(id) = m.material {
                let mat = &model.doc["materials"].items()?[id];
                name = mat["name"].s().unwrap_or("");
                let ext = &mat["extensions"];
                if ext["KHR_materials_emissive_strength"] != J::Null {
                    let strength =
                        ext["KHR_materials_emissive_strength"]["emissiveStrength"].opt_f(1.0)?;
                    if !strength.is_finite() || strength < 0.0 {
                        return fail(&format!(
                            "path: invalid emissiveStrength on material {id} of {}",
                            path.display()
                        ));
                    }
                    for c in &mut p.emission {
                        *c *= strength;
                    }
                }
                if ext["KHR_materials_specular"] != J::Null {
                    let sp = &ext["KHR_materials_specular"];
                    if sp["specularTexture"] != J::Null || sp["specularColorTexture"] != J::Null {
                        let msg = format!(
                            "path: KHR_materials_specular texture on material {id} of {}",
                            path.display()
                        );
                        if self.allow_fallback {
                            self.warnings.push(format!("{msg} falling back to factors"));
                        } else if self.keep {
                            return fail(&msg);
                        }
                    }
                    let sf = sp["specularFactor"].opt_f(1.0)?;
                    if !sf.is_finite() || sf < 0.0 {
                        return fail(&format!(
                            "path: invalid specularFactor on material {id} of {}",
                            path.display()
                        ));
                    }
                    let sf = sf.clamp(0.0, 1.0);
                    let sc = if sp["specularColorFactor"] != J::Null {
                        let vals = sp["specularColorFactor"].numbers::<3>()?;
                        if vals.iter().any(|x| !x.is_finite() || *x < 0.0) {
                            return fail(&format!(
                                "path: invalid specularColorFactor on material {id} of {}",
                                path.display()
                            ));
                        }
                        vals
                    } else {
                        [1.0; 3]
                    };
                    for c in 0..3 {
                        spec_rgb[c] = (sf * sc[c]).clamp(0.0, 1.984375);
                    }
                }
                if self.photo {
                    thin = photo_defaults(mat, name, self.night, !m.colors.is_empty(), &mut p)?;
                }
                if mat["alphaMode"] != J::Null && mat["alphaMode"].s()? != "OPAQUE" || p.unlit {
                    return fail(&format!(
                        "path: unsupported alpha or unlit material {id} on {}",
                        path.display()
                    ));
                }
            }
            if tint.is_some() {
                if p.unlit
                    || p.erosion_image.is_some()
                    || p.alpha_bands.is_some()
                    || p.back_image.is_some()
                    || p.custom_shader_idx.is_some()
                    || paints.optics(mid).is_some()
                {
                    return fail(&format!(
                        "path: unsupported unlit, erosion, alpha, texture, shader or optics override on {}",
                        path.display()
                    ));
                }
                // shortcut: patterned finishes keep their constants only, bake them like the
                // terrain when close-up instances need the pattern
                if let Some(finish) = p.finish {
                    if let Some(color) = finish.color {
                        p.factor[..3].copy_from_slice(&color);
                        p.maps[0] = None;
                    }
                    // One map holds both channels. A lone constant can only scale its channel.
                    if finish.rough.is_some() && finish.metal.is_some() {
                        p.maps[2] = None;
                    }
                    p.rough = finish.rough.unwrap_or(p.rough);
                    p.metallic = finish.metal.unwrap_or(p.metallic);
                    p.emission = finish.emission.unwrap_or(p.emission);
                    if finish.shader_id == 14 {
                        // Foliage transmits light, with the fraction photo mode gives named leaves.
                        thin = thin.or(Some(0.35));
                    }
                }
            }
            let mut maps = [-1; 4];
            let mut uv_set = None;
            for (index, slot) in maps.iter_mut().zip([0, 2, 1, 4]) {
                if let Some(map) = p.maps[slot] {
                    if map.wrap != [10497; 2] || uv_set.is_some_and(|set| set != map.uv) {
                        return fail(&format!(
                            "path: unsupported sampler or multiple UV sets on mesh {mid}"
                        ));
                    }
                    uv_set = Some(map.uv);
                    *index = *ids.get(&map.image).ok_or("missing path texture")?;
                }
            }
            let uv = uv_set.and_then(|set| paints.uv_set(mid, set));
            if uv_set.is_some() && uv.is_none_or(|v| v.len() != m.verts.len()) {
                return fail("path: invalid UVs");
            }
            uv_sets.push(uv_set);
            let material = self.material(name, p, thin, maps, spec_rgb)?;
            let base = u32::try_from(self.vertices)?;
            self.vertices += m.verts.len();
            let points = m.skin(world);
            let reduced =
                pixels_per_unit.and_then(|px| foliage::reduce(name, &m.triangles, &points, px));
            let triangles = reduced.as_deref().unwrap_or(&m.triangles);
            self.triangles += triangles.len();
            // Keep terrain and scatter anchored even when a clip moves its actor.
            let rest_points = animated.as_ref().map(|_| m.skin(&rest));
            for point in rest_points.as_ref().unwrap_or(&points) {
                for (i, v) in place.pt(*point).a().into_iter().enumerate() {
                    self.lo[i] = self.lo[i].min(v);
                    self.hi[i] = self.hi[i].max(v);
                }
            }
            if !self.keep {
                continue;
            }
            let tint = tint.unwrap_or([1.; 3]);
            for (idx, (pos, n)) in points.into_iter().zip(m.skin_normals(world)).enumerate() {
                let color = m.colors.get(idx).copied().unwrap_or([1.; 4]);
                self.vertex(
                    place.pt(pos),
                    place.normal(n),
                    uv.map_or([0.; 2], |u| u[idx]),
                    std::array::from_fn(|k| color[k] * tint[k]),
                )?;
            }
            for &corners in triangles {
                self.triangle(base, M::orient_tri(winding, corners), material)?;
            }
        }
        Ok(uv_sets)
    }

    /// Core's polygons and normals. The finish varies per pixel, and the workers only read maps.
    fn terrain(&mut self, cfg: &TerrainConfig, built: &TerrainBuilt) -> R<()> {
        let grid = terrain::Grid::new(cfg, built);
        let mut maps = [-1; 4];
        for (index, (side, pixel)) in maps.iter_mut().take(3).zip(terrain::MAPS) {
            *index = self.textures;
            self.textures = self.textures.checked_add(1).ok_or("too many textures")?;
            if self.keep {
                let tex = Texture::from_rgba(side, side, grid.bake(side, pixel));
                self.images.push(Arc::new(tex));
            }
        }
        let mut p = built.paint.paint_desc(0);
        p.factor = [1.; 4];
        p.rough = 1.;
        let material = self.material("terrain", p, None, maps, [1.0; 3])?;
        let (verts, faces) = grid.mesh();
        let base = u32::try_from(self.vertices)?;
        self.vertices += verts.len();
        self.triangles += faces.len();
        if self.keep {
            let mesh = &built.model.meshes[0];
            for (i, uv) in verts {
                self.vertex(mesh.verts[i], mesh.normals[i], uv, [1.; 3])?;
            }
            for corners in faces {
                self.triangle(base, corners, material)?;
            }
        }
        Ok(())
    }
}

fn write_scene_inner(job: &Path, out: Option<&Path>, time_s: f64, extra_times: &[f64]) -> R<J> {
    let budget = crate::system::mem_budget_bytes();
    let j = parse(&crate::buffers::read_file(job, budget as u64)?)?;
    let mut unsupported = Vec::new();
    validate(&j, true, &mut unsupported, "")?;
    // `--photoreal on` takes these off before the export. Inspection reads the job as written.
    let mut photoreal_fields = Vec::new();
    if out.is_none() {
        unsupported.retain(|field| {
            let handled = photoreal_field(field, &j[field.as_str()]);
            if handled {
                photoreal_fields.push(field.clone());
            }
            !handled
        });
    }
    validate_dof(&j, &mut unsupported)?;
    for (i, a) in j["actors"].list()?.iter().enumerate() {
        validate(a, false, &mut unsupported, &format!("actors[{i}]."))?;
    }
    if out.is_some() && !unsupported.is_empty() {
        return fail(&format!(
            "path: unsupported fields {}",
            unsupported.join(", ")
        ));
    }
    let allow_fallback = match j["allow_extension_fallback"] {
        J::Null => false,
        ref v => v.flag()?,
    };
    // Only terrain and instances come from the job, so Core's own request check names bad ones.
    let mut surroundings = obj([
        ("op", st("shot")),
        ("model", st("scene.glb")),
        ("frame", num(0)),
        ("output", st("scene.png")),
        ("quality", st("high")),
    ]);
    let fields = ["terrain", "instances"].map(|key| (key, &j[key]));
    if fields.iter().any(|(_, v)| **v != J::Null) {
        for (key, v) in fields {
            if *v != J::Null {
                surroundings[key] = v.clone();
            }
        }
        crate::validate::request(&surroundings)?;
    }
    let mut scene = Scene {
        keep: out.is_some(),
        photo: std::env::var("FORMFRAME_PT_PHOTO").as_deref() == Ok("1"),
        night: std::env::var("FORMFRAME_PT_NIGHT").as_deref() == Ok("1"),
        allow_fallback,
        rules: overrides(&j)?,
        lo: [f64::INFINITY; 3],
        hi: [f64::NEG_INFINITY; 3],
        ..Default::default()
    };
    let options = obj([("quality", st("high"))]);
    let folder = job.parent().unwrap_or(Path::new("."));
    let mut extensions_used = BTreeSet::new();
    let mut extensions_required = BTreeSet::new();
    let mut unsupported_extensions = BTreeSet::new();
    let mut blocking_extensions = BTreeSet::new();
    let mut ext_warnings = Vec::new();
    let mut load = |path: &Path| -> R<Model> {
        let model = Model::load(&folder.join(path))?;
        for item in model.doc["extensionsRequired"].list()? {
            let ext = item.s()?;
            extensions_required.insert(ext.to_string());
            if !NATIVE_EXTENSIONS.contains(&ext) {
                unsupported_extensions.insert(ext.to_string());
                blocking_extensions.insert(ext.to_string());
            }
        }
        for item in model.doc["extensionsUsed"].list()? {
            let ext = item.s()?;
            extensions_used.insert(ext.to_string());
            if NATIVE_EXTENSIONS.contains(&ext) {
                continue;
            }
            unsupported_extensions.insert(ext.to_string());
            if HARD_BLOCKED_EXTENSIONS.contains(&ext) {
                blocking_extensions.insert(ext.to_string());
            } else if allow_fallback {
                ext_warnings.push(format!(
                    "path: extension {ext} on {} falling back to base PBR",
                    path.display()
                ));
            } else {
                blocking_extensions.insert(ext.to_string());
            }
        }
        Ok(model)
    };
    let mut static_actors = Vec::new();
    let mut animated_actors = Vec::new();
    let mut dyn_actors = Vec::new();
    for (actor_idx, a) in std::iter::once(&j)
        .chain(j["actors"].list()?)
        .enumerate()
        .filter(|(i, a)| *i != 0 || a["model"] != J::Null)
    {
        let path = Path::new(a["model"].s()?);
        let place = crate::assemble::transform(a)?.mat();
        let model = Arc::new(load(path)?);
        let mut active_clip = None;
        let animated = if a["clip"] == J::Null || a["clip"].s()? == "@rest" {
            None
        } else {
            let actor_tag = if actor_idx == 0 {
                "root".to_string()
            } else {
                format!("actors[{}]", actor_idx - 1)
            };
            let clip_name = a["clip"].s()?;
            let clip = model
                .clip(clip_name)
                .map_err(|e| format!("path: {actor_tag} ({}): {e}", path.display()))?;
            animated_actors.push(obj([
                ("actor", st(&actor_tag)),
                ("model", st(a["model"].s()?)),
                ("clip", st(clip_name)),
                ("duration_s", J::Num(clip.duration)),
            ]));
            let world = clip.world(&model, time_s);
            active_clip = Some(clip);
            Some(world)
        };
        let paints = Arc::new(Materials::load_budget(&model, &options, budget)?);
        let v_start = u32::try_from(scene.vertices)?;
        let uv_sets = scene.model(path, &model, &paints, place, animated, None, None)?;
        let v_count = u32::try_from(scene.vertices)? - v_start;
        if let Some(clip) = active_clip
            && !extra_times.is_empty()
        {
            dyn_actors.push(DynamicActor {
                model: Arc::clone(&model),
                paints: Arc::clone(&paints),
                place,
                clip,
                uv_sets,
                v_start,
                v_count,
            });
        }
        static_actors.push(crate::shot::StaticActorIR {
            model,
            source: Some(path.to_owned()),
            paint: Some(paints),
            shell_meta: None,
        });
    }
    // Core centers terrain and scatter on the actors' rest bounds, or on the origin without any.
    let center = if scene.lo[0].is_finite() {
        V::from(scene.lo).lerp(scene.hi.into(), 0.5)
    } else {
        V::default()
    };
    let center = [center.0, center.2];
    let mut ground = None;
    if let Some(mut cfg) = TerrainConfig::parse(&j["terrain"])? {
        cfg.bake_shadows = false; // the workers trace them
        let built = Arc::new(build_terrain_mesh(&cfg, center, [0., 1., 0.]));
        scene.terrain(&cfg, &built)?;
        ground = Some((cfg, built));
    }
    let mut prototypes = HashMap::new();
    let groups = parse_instance_groups(
        &surroundings,
        ground.as_ref().map(|(cfg, built)| (cfg, built.as_ref())),
        center,
        &mut |path| {
            if let Some(model) = prototypes.get(path) {
                return Ok(Arc::clone(model));
            }
            let model = Arc::new(load(path)?);
            prototypes.insert(path.to_owned(), Arc::clone(&model));
            Ok(model)
        },
        budget,
        &mut 0,
    )?;
    scene.warnings.extend(ext_warnings);
    if out.is_some() && !blocking_extensions.is_empty() {
        let list: Vec<_> = blocking_extensions.into_iter().collect();
        return fail(&format!(
            "path: unsupported glTF extensions {}",
            list.join(", ")
        ));
    }
    for (i, group) in j["instances"].list()?.iter().enumerate() {
        let ignored: Vec<&str> = [
            ("wind_sway", group["wind_sway"].opt_f(0.)? != 0.),
            ("cast_shadows", group["cast_shadows"] == J::Bool(false)),
            ("crown_shadow", group["crown_shadow"] == J::Bool(true)),
        ]
        .into_iter()
        .filter_map(|(key, set)| set.then_some(key))
        .collect();
        if !ignored.is_empty() {
            scene.warnings.push(format!(
                "path: instances[{i}]: {} not supported in photoreal renders. Plants stay still and always cast shadows",
                ignored.join(", ")
            ));
        }
    }
    let static_ir = crate::shot::StaticSceneIR::from_static_parts(
        static_actors,
        ground.as_ref().map(|(_, built)| Arc::clone(built)),
        Arc::from(groups),
        scene.lo,
        scene.hi,
    );
    let view = foliage::View::for_shot(&j, scene.photo);
    let mut tail = Vec::new();
    if !static_ir.instance_groups.is_empty() {
        tail.extend(u32::try_from(static_ir.instance_groups.len())?.to_le_bytes());
    }
    for (group, spec) in static_ir.instance_groups.iter().zip(j["instances"].list()?) {
        let path = Path::new(spec["model"].s()?);
        let paints = group
            .paint
            .as_ref()
            .ok_or("path: instances need materials")?;
        // shortcut: the format has no per-instance color, so a group shares its mean tint
        let tint = std::array::from_fn(|k| {
            let sum: f64 = group.items.iter().map(|i| f64::from(i.tint_seed[k])).sum();
            (sum / group.items.len() as f64) as f32
        });
        let first = scene.triangles;
        let px = view.as_ref().and_then(|v| v.group(group));
        scene.model(
            path,
            &group.model,
            paints,
            Tr::default().mat(),
            None,
            Some(tint),
            px,
        )?;
        if scene.triangles == first {
            return fail(&format!("path: no triangles in {}", path.display()));
        }
        for n in [first, scene.triangles - first, group.items.len()] {
            tail.extend(u32::try_from(n)?.to_le_bytes());
        }
        for v in group.items.iter().flat_map(|i| i.mat) {
            if !v.is_finite() {
                return fail("path: invalid instance transform");
            }
            tail.extend(v.to_le_bytes());
        }
    }
    if let Some(name) = scene
        .rules
        .keys()
        .find(|name| !scene.names.contains_key(**name))
    {
        return fail(&format!("path_materials: unknown material {name}"));
    }
    if scene.triangles == 0 {
        return fail("path: no triangles");
    }
    let materials = scene.mats.len() / 48;
    let counts = [
        if static_ir.instance_groups.is_empty() {
            0x31544646 // "FFT1"
        } else {
            0x32544646 // "FFT2"
        },
        u32::try_from(scene.vertices)?,
        u32::try_from(scene.triangles)?,
        u32::try_from(materials)?,
        scene.textures as u32,
    ];
    let Some(out) = out else {
        let supported = unsupported.is_empty() && blocking_extensions.is_empty();
        let mut summary = obj([
            ("supported", J::Bool(supported)),
            ("unsupported_fields", arr(unsupported.iter().map(|s| st(s)))),
            (
                "extensions_used",
                arr(extensions_used.iter().map(|s| st(s))),
            ),
            (
                "extensions_required",
                arr(extensions_required.iter().map(|s| st(s))),
            ),
            (
                "unsupported_extensions",
                arr(unsupported_extensions.iter().map(|s| st(s))),
            ),
            ("warnings", arr(scene.warnings.iter().map(|s| st(s)))),
            ("animated", J::Bool(!animated_actors.is_empty())),
            ("animated_actors", arr(animated_actors)),
            ("vertices", num(scene.vertices)),
            ("triangles", num(scene.triangles)),
            ("material_count", num(materials)),
            ("textures", num(scene.textures as usize)),
            (
                "materials",
                arr(scene.names.into_iter().map(|(name, indices)| {
                    obj([
                        ("name", st(&name)),
                        ("indices", arr(indices.into_iter().map(num))),
                    ])
                })),
            ),
        ]);
        if !photoreal_fields.is_empty() {
            summary["photoreal_fields"] = arr(photoreal_fields.iter().map(|s| st(s)));
            summary["command"] = st("formframe shot JOB.json --photoreal on");
        }
        if !supported {
            summary["fallback"] = st("formframe shot JOB.json --photoreal off");
        }
        return Ok(summary);
    };
    for warning in &scene.warnings {
        eprintln!("{warning}");
    }
    let mut w = BufWriter::new(File::create_new(out)?);
    for n in counts {
        w.write_all(&n.to_le_bytes())?;
    }
    for bytes in [scene.verts, scene.faces, scene.mats] {
        w.write_all(&bytes)?;
    }
    for image in scene.images {
        let (width, height, pixels) = image.dims_rgba();
        w.write_all(&u32::try_from(width)?.to_le_bytes())?;
        w.write_all(&u32::try_from(height)?.to_le_bytes())?;
        w.write_all(pixels)?;
    }
    w.write_all(&tail)?;
    w.flush()?;
    drop(w);
    if extra_times.is_empty() {
        return Ok(J::Null);
    }
    let static_fft_bytes = std::fs::metadata(out)?.len();
    let dyn_vert_bytes: u64 = dyn_actors.iter().map(|a| u64::from(a.v_count) * 44).sum();
    let t_deltas = Instant::now();
    let mut delta_bytes_total = 0u64;
    let mut buf = Vec::with_capacity(8 + dyn_actors.len() * 8 + dyn_vert_bytes as usize);
    for (idx, &t) in extra_times.iter().enumerate() {
        let frame_i = idx + 1;
        buf.clear();
        buf.extend(0x31565450u32.to_le_bytes()); // "PTV1"
        buf.extend(u32::try_from(dyn_actors.len())?.to_le_bytes());
        for actor in &dyn_actors {
            let world = actor.clip.world(&actor.model, t);
            buf.extend(actor.v_start.to_le_bytes());
            buf.extend(actor.v_count.to_le_bytes());
            let before = buf.len();
            append_actor_vertices(&mut buf, actor, &world)?;
            debug_assert_eq!(buf.len() - before, actor.v_count as usize * 44);
        }
        let delta_path = PathBuf::from(format!("{}.{frame_i:04}.verts", out.display()));
        let mut dw = BufWriter::new(File::create_new(&delta_path)?);
        dw.write_all(&buf)?;
        dw.flush()?;
        delta_bytes_total = delta_bytes_total.saturating_add(buf.len() as u64);
    }
    let static_reused_bytes = static_fft_bytes
        .saturating_sub(dyn_vert_bytes)
        .saturating_mul(extra_times.len() as u64);
    Ok(obj([
        ("frames", num(1 + extra_times.len())),
        ("static_fft_bytes", num(static_fft_bytes as usize)),
        ("delta_bytes_total", num(delta_bytes_total as usize)),
        ("static_reused_bytes", num(static_reused_bytes as usize)),
        ("frame_export_s", J::Num(t_deltas.elapsed().as_secs_f64())),
    ]))
}

#[test]
fn shared_maps_match_pixels_and_shape_across_models() {
    for keep in [false, true] {
        let mut scene = Scene {
            keep,
            ..Default::default()
        };
        let image = |w, h, v| Arc::new(Texture::from_rgba(w, h, vec![v; 8]));
        assert_eq!(scene.image(&image(2, 1, 4)).unwrap(), 0);
        assert_eq!(scene.image(&image(2, 1, 4)).unwrap(), 0);
        assert_eq!(scene.image(&image(1, 2, 4)).unwrap(), 1);
        assert_eq!(scene.image(&image(2, 1, 5)).unwrap(), 2);
        assert_eq!(scene.textures, 3);
        assert_eq!(scene.images.len(), if keep { 3 } else { 0 });
    }
}

#[test]
fn instances_and_terrain_follow_the_static_scene() {
    let dir = std::env::temp_dir().join(format!("ff-path-groups-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let bin: Vec<u8> = [0f32, 0., 0., 1., 0., 0., 0., 1., 0.]
        .into_iter()
        .chain([0., 0., 1.].repeat(3))
        .flat_map(f32::to_le_bytes)
        .collect();
    std::fs::write(dir.join("blade.bin"), bin).unwrap();
    std::fs::write(
        dir.join("blade.gltf"),
        r#"{"asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],
            "nodes":[{"mesh":0,"translation":[0,0,1]}],"materials":[{"name":"blade"}],
            "meshes":[{"primitives":[{"attributes":{"POSITION":0,"NORMAL":1},"material":0}]}],
            "buffers":[{"uri":"blade.bin","byteLength":72}],
            "bufferViews":[{"buffer":0,"byteLength":36},{"buffer":0,"byteOffset":36,"byteLength":36}],
            "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"},
                         {"bufferView":1,"componentType":5126,"count":3,"type":"VEC3"}]}"#,
    )
    .unwrap();
    let write = |name: &str, extra: &str| {
        let job = dir.join(format!("{name}.json"));
        let body = format!(r#"{{"model":"blade.gltf","offset":[100,0,0]{extra}}}"#);
        std::fs::write(&job, body).unwrap();
        job
    };
    let scene = |name: &str, extra: &str| {
        let out = dir.join(format!("{name}.fft"));
        export(&write(name, extra), &out).unwrap();
        std::fs::read(out).unwrap()
    };
    let word = |data: &[u8], at: usize| u32::from_le_bytes(data[at..at + 4].try_into().unwrap());
    let float = |data: &[u8], at: usize| f32::from_bits(word(data, at));

    let fixed = scene("static", r#","instances":[]"#);
    assert_eq!(&fixed[..4], b"FFT1");
    assert_eq!(fixed.len(), 20 + 3 * 44 + 16 + 48);

    let data = scene(
        "groups",
        r#","instances":[
            {"model":"blade.gltf","material_overrides":[{"match":"blade","color":[0.1,0.2,0.3]}],
             "transforms":[{"pos":[1,2,3],"scale":[1,2,1]},{"pos":[4,5,6],"tint":[0.5,0.5,0.5]}]},
            {"model":"blade.gltf","scatter":{"count":3,"radius":0.5}}]"#,
    );
    assert_eq!(&data[..4], b"FFT2");
    assert_eq!([4, 8, 12, 16].map(|at| word(&data, at)), [9, 3, 3, 0]);
    // The prototype keeps its node transform, not the actor offset, and takes the mean tint.
    let prototype = 20 + 3 * 44;
    assert_eq!(
        [0, 4, 8].map(|at| float(&data, prototype + at)),
        [0., 0., 1.]
    );
    assert_eq!(float(&data, prototype + 32), 0.75);
    let faces = 20 + 9 * 44;
    assert_eq!(
        [0, 4, 8, 12].map(|at| word(&data, faces + 16 + at)),
        [3, 4, 5, 1]
    );
    let mats = faces + 3 * 16;
    assert_eq!(
        [0, 4, 8].map(|at| float(&data, mats + 48 + at)),
        [0.1, 0.2, 0.3]
    );
    let tail = mats + 3 * 48;
    assert_eq!([0, 4, 8, 12].map(|at| word(&data, tail + at)), [2, 1, 1, 2]);
    let matrix: [f32; 16] = std::array::from_fn(|i| float(&data, tail + 16 + 4 * i));
    assert_eq!(
        matrix,
        [
            1., 0., 0., 0., 0., 2., 0., 0., 0., 0., 1., 0., 1., 2., 3., 1.
        ]
    );
    let second = tail + 16 + 2 * 64;
    assert_eq!([0, 4, 8].map(|at| word(&data, second + at)), [2, 1, 3]);
    assert_eq!(data.len(), second + 12 + 3 * 64);
    // Scatter surrounds the actor: its bounds center is x 100.5, z 1.
    for i in 0..3 {
        let at = second + 12 + i * 64;
        let (x, z) = (float(&data, at + 48), float(&data, at + 56));
        assert!((x - 100.5).hypot(z - 1.) < 0.501, "{x} {z}");
    }

    let terrain = r#","terrain":{"preset":"alpine","rings":12,"sectors":24}"#;
    let report = inspect(&write("terrain", terrain)).unwrap();
    assert_eq!(report["triangles"], num(1 + 24 + 2 * 11 * 24));
    assert_eq!(report["textures"], num(2));
    for bad in [
        r#","terrain":{"preset":"alpine","rings":0}"#,
        r#","terrain":{"snowline":3}"#,
        r#","instances":[{"model":"blade.gltf","wind":1,"transforms":[{"pos":[0,0,0]}]}]"#,
    ] {
        assert!(inspect(&write("bad", bad)).is_err(), "{bad}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn validate_accepts_clips_and_transforms() {
    let mut unsupported = vec![];
    assert!(
        validate(
            &parse(br#"{"model":"s.glb","clip":"walk","rot_deg":[0,90,0],"scale":[1,2,1]}"#)
                .unwrap(),
            false,
            &mut unsupported,
            ""
        )
        .is_ok()
    );
    assert!(unsupported.is_empty());
    assert!(
        validate(
            &parse(br#"{"model":"s.glb","clip":"@rest","offset":[0,0,1]}"#).unwrap(),
            false,
            &mut unsupported,
            ""
        )
        .is_ok()
    );
    assert!(
        validate(
            &parse(br#"{"model":"s.glb","clip":"   "}"#).unwrap(),
            false,
            &mut unsupported,
            "actors[0]."
        )
        .is_err()
    );
    assert!(
        validate(
            &parse(br#"{"model":"s.glb","foo":1}"#).unwrap(),
            false,
            &mut unsupported,
            "actors[0]."
        )
        .is_ok()
    );
    assert_eq!(unsupported, vec!["actors[0].foo"]);
}

#[test]
fn animated_clip_exports_distinct_vertices_over_time() {
    let mut bin = Vec::new();
    // Mesh positions (3 verts): (0,0,0), (1,0,0), (0,0,1)
    for f in [0.0f32, 0., 0., 1., 0., 0., 0., 0., 1.] {
        bin.extend(f.to_le_bytes());
    }
    // Morph target delta (+Y 1.0 on all 3 verts)
    for f in [0.0f32, 1., 0., 0., 1., 0., 0., 1., 0.] {
        bin.extend(f.to_le_bytes());
    }
    // Keyframe times: [0.0, 1.0]
    for f in [0.0f32, 1.0] {
        bin.extend(f.to_le_bytes());
    }
    // Node translation outputs: [0,0,0], [2,0,0]
    for f in [0.0f32, 0., 0., 2., 0., 0.] {
        bin.extend(f.to_le_bytes());
    }
    // Morph weight outputs: [0.0, 1.0]
    for f in [0.0f32, 1.0] {
        bin.extend(f.to_le_bytes());
    }

    let tmp = std::env::temp_dir().join(format!("ff_pt_anim_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::write(tmp.join("anim.bin"), &bin).unwrap();

    let gltf = format!(
        r#"{{
  "asset": {{"version": "2.0"}},
  "scene": 0,
  "scenes": [{{"nodes": [0]}}],
  "nodes": [{{"mesh": 0, "translation": [0, 0, 0]}}],
  "buffers": [{{"uri": "anim.bin", "byteLength": {}}}],
  "bufferViews": [
    {{"buffer": 0, "byteOffset": 0, "byteLength": 36}},
    {{"buffer": 0, "byteOffset": 36, "byteLength": 36}},
    {{"buffer": 0, "byteOffset": 72, "byteLength": 8}},
    {{"buffer": 0, "byteOffset": 80, "byteLength": 24}},
    {{"buffer": 0, "byteOffset": 104, "byteLength": 8}}
  ],
  "accessors": [
    {{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0,0,0], "max": [1,0,1]}},
    {{"bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0,1,0], "max": [0,1,0]}},
    {{"bufferView": 2, "componentType": 5126, "count": 2, "type": "SCALAR", "min": [0], "max": [1]}},
    {{"bufferView": 3, "componentType": 5126, "count": 2, "type": "VEC3"}},
    {{"bufferView": 4, "componentType": 5126, "count": 2, "type": "SCALAR"}}
  ],
  "meshes": [{{
    "primitives": [{{
      "attributes": {{"POSITION": 0}},
      "targets": [{{"POSITION": 1}}]
    }}],
    "weights": [0.0]
  }}],
  "animations": [{{
    "name": "Block",
    "samplers": [
      {{"input": 2, "interpolation": "LINEAR", "output": 3}},
      {{"input": 2, "interpolation": "LINEAR", "output": 4}}
    ],
    "channels": [
      {{"sampler": 0, "target": {{"node": 0, "path": "translation"}}}},
      {{"sampler": 1, "target": {{"node": 0, "path": "weights"}}}}
    ]
  }}]
}}"#,
        bin.len()
    );
    std::fs::write(tmp.join("panel.gltf"), gltf).unwrap();

    let move_job = tmp.join("move.json");
    std::fs::write(&move_job, r#"{"model":"panel.gltf","clip":"Block"}"#).unwrap();
    let inspected = inspect(&move_job).unwrap();
    assert_eq!(inspected["supported"], J::Bool(true));
    assert_eq!(inspected["animated"], J::Bool(true));
    assert_eq!(
        inspected["animated_actors"].items().unwrap()[0]["clip"],
        st("Block")
    );

    let read_v0_and_tri = |fft: &Path| {
        let bytes = std::fs::read(fft).unwrap();
        let x = f32::from_le_bytes(bytes[20..24].try_into().unwrap());
        let y = f32::from_le_bytes(bytes[24..28].try_into().unwrap());
        let z = f32::from_le_bytes(bytes[28..32].try_into().unwrap());
        let face_off = 20 + 3 * 44;
        let i0 = u32::from_le_bytes(bytes[face_off..face_off + 4].try_into().unwrap());
        let i1 = u32::from_le_bytes(bytes[face_off + 4..face_off + 8].try_into().unwrap());
        let i2 = u32::from_le_bytes(bytes[face_off + 8..face_off + 12].try_into().unwrap());
        ([x, y, z], [i0, i1, i2])
    };

    let t0 = tmp.join("t0.fft");
    let t05 = tmp.join("t05.fft");
    export_at(&move_job, &t0, 0.0).unwrap();
    export_at(&move_job, &t05, 0.5).unwrap();
    let (v0, _) = read_v0_and_tri(&t0);
    let (v05, _) = read_v0_and_tri(&t05);
    assert!((v0[0] - 0.0).abs() < 1e-5 && (v0[1] - 0.0).abs() < 1e-5);
    assert!((v05[0] - 1.0).abs() < 1e-5 && (v05[1] - 0.5).abs() < 1e-5);

    let rest_job = tmp.join("rest.json");
    std::fs::write(&rest_job, r#"{"model":"panel.gltf","clip":"@rest"}"#).unwrap();
    let rest_fft = tmp.join("rest.fft");
    export_at(&rest_job, &rest_fft, 0.5).unwrap();
    let (vrest, _) = read_v0_and_tri(&rest_fft);
    assert!((vrest[0] - 0.0).abs() < 1e-5 && (vrest[1] - 0.0).abs() < 1e-5);

    let xf_job = tmp.join("xf.json");
    std::fs::write(
        &xf_job,
        r#"{"model":"panel.gltf","clip":"@rest","rot_deg":[0,90,0],"scale":[-1,1,1],"offset":[5,0,0]}"#,
    )
    .unwrap();
    let xf_fft = tmp.join("xf.fft");
    export_at(&xf_job, &xf_fft, 0.0).unwrap();
    let bytes = std::fs::read(&xf_fft).unwrap();
    // Second vertex (1,0,0) scaled (-1,1,1)->(-1,0,0), Ry(90)->(0,0,1), +offset(5,0,0)->(5,0,1)
    let v1x = f32::from_le_bytes(bytes[20 + 44..20 + 48].try_into().unwrap());
    let v1z = f32::from_le_bytes(bytes[20 + 52..20 + 56].try_into().unwrap());
    assert!((v1x - 5.0).abs() < 1e-5 && (v1z - 1.0).abs() < 1e-5);
    let (_, tri) = read_v0_and_tri(&xf_fft);
    assert_eq!(tri, [0, 2, 1]);

    let bad_clip = tmp.join("bad_clip.json");
    std::fs::write(&bad_clip, r#"{"model":"panel.gltf","clip":"Nope"}"#).unwrap();
    let err = inspect(&bad_clip).unwrap_err().to_string();
    assert!(
        err.contains("root") && err.contains("missing clip"),
        "{err}"
    );

    let unsup_job = tmp.join("unsup.json");
    std::fs::write(&unsup_job, r#"{"model":"panel.gltf","lights":[]}"#).unwrap();
    let unsup_ins = inspect(&unsup_job).unwrap();
    assert_eq!(unsup_ins["supported"], J::Bool(false));
    assert_eq!(unsup_ins["unsupported_fields"], arr([st("lights")]));
    assert_eq!(
        unsup_ins["fallback"],
        st("formframe shot JOB.json --photoreal off")
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn generated_cars_light_at_night_except_their_turn_signals() {
    let on = |name: &str| lamp(&material_key(name), [1., 0.5, 0.25]);
    for name in ["beam_headlamp", "car_tail_lamp", "Brake.Light", "headlight"] {
        assert_eq!(on(name), Some([14., 7., 3.5]), "{name}");
    }
    for name in ["car_indicator_amber", "headlamp_housing", "tail_lamp_off"] {
        assert_eq!(on(name), None, "{name}");
    }
    assert!(on("signal_amber").is_some() && on("indicator_green").is_some());
}

#[test]
fn material_factors_outside_gltf_ranges_name_the_material() {
    let paint = |metallic, rough| GpuPaintDesc {
        metallic,
        rough,
        ..Default::default()
    };
    let mut scene = Scene::default();
    let mut add = |p| scene.material("gear_7", p, None, [-1; 4], [1.; 3]);
    assert!(add(paint(0., 1.)).is_ok());
    let e = add(paint(0., 1.3)).unwrap_err().to_string();
    assert_eq!(
        e,
        "path: material 'gear_7': roughnessFactor 1.3 is outside 0..1"
    );
    assert!(
        add(paint(-0.1, 1.))
            .unwrap_err()
            .to_string()
            .contains("metallicFactor")
    );
}

#[test]
fn path_overrides_validate_types_and_ranges() {
    let valid=parse(br#"{"path_materials":[{"name":"Lamp","emission":[5,0,2],"base":[1,0,0],"metallic":0,"roughness":1}]}"#).unwrap();
    assert_eq!(overrides(&valid).unwrap().len(), 1);
    for bad in ["null", "0", "[1,2]", "[1,-1,2]", r#""red""#] {
        let mut j = valid.clone();
        j["path_materials"] = arr([obj([
            ("name", st("Lamp")),
            ("emission", parse(bad.as_bytes()).unwrap()),
        ])]);
        assert!(overrides(&j).is_err());
    }
}

const PATH_HINT: &str = "Set FORMFRAME_PATH_DIR to a complete worker package matching this CLI and check its Python environment with formframe guide photoreal-setup.";

// Resolve from the executable, never from the untrusted scene or working directory.
fn path_runtime(bin: &Path, override_dir: Option<std::ffi::OsString>) -> R<std::path::PathBuf> {
    let mut dirs = Vec::new();
    if let Some(dir) = override_dir {
        if dir.is_empty() {
            return crate::fail_hint(
                "FORMFRAME_PATH_DIR is empty. Unset it or select a complete Path runtime.",
                PATH_HINT,
            );
        }
        dirs.push(std::path::PathBuf::from(dir));
    } else {
        dirs.push(bin.join("pathtrace"));
        // Only use the build checkout for binaries inside that checkout (Core or Pro).
        let core = Path::new(env!("CARGO_MANIFEST_DIR"));
        let pro = core.with_file_name("FormFrame-Pro");
        for root in [core, pro.as_path()] {
            if let Ok(root) = root.canonicalize()
                && root.join("Cargo.toml").is_file()
                && (root.join("bin").canonicalize().is_ok_and(|p| p == bin)
                    || root
                        .join("target")
                        .canonicalize()
                        .is_ok_and(|p| bin.starts_with(p)))
            {
                dirs.push(core.join("pathtrace"));
                break;
            }
        }
    }
    let mut problems = Vec::new();
    for dir in dirs {
        let missing: Vec<_> = [
            "render.py",
            "prepare.py",
            "atmosphere.py",
            "exr.py",
            "movie.py",
            "temporal.py",
            "publish.py",
            "workspace.py",
        ]
        .into_iter()
        .chain(crate::pal::sidecar::PATH_FILES)
        .filter(|name| !dir.join(name).is_file())
        .collect();
        if missing.is_empty() {
            return Ok(dir.canonicalize()?);
        }
        problems.push(format!("{} missing {}", dir.display(), missing.join(", ")));
    }
    crate::fail_hint(
        format!(
            "path: no complete worker package. {}. Set FORMFRAME_PATH_DIR to a matching runtime or run formframe guide photoreal-setup.",
            problems.join(". ")
        ),
        PATH_HINT,
    )
}

#[test]
fn explicit_path_runtime_never_falls_back() {
    let bin = std::env::temp_dir();
    let absent = bin.join(format!("ff-absent-{}", std::process::id()));
    let err = path_runtime(&bin, Some(absent.into_os_string())).unwrap_err();
    assert!(err.to_string().contains("render.py"));
    assert!(
        err.downcast_ref::<crate::HintError>()
            .unwrap()
            .hint
            .contains("FORMFRAME_PATH_DIR")
    );
    assert!(path_runtime(&bin, Some("".into())).is_err());
}

/// Explicit route only. A missing worker must not degrade an offline request to preview.
pub(crate) fn command(args: &[String]) -> R<()> {
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help") {
        println!(
            "formframe path --runtime (check runtime files) | formframe shot JOB.json --photoreal on"
        );
        println!(
            "formframe path --inspect job.json | formframe path job.json env.hdr NEW_DIR [--width W --height H --spp N --depth D --first I --count N --step K --seed S --guide-cell M] [--sky-search] [--video --fps 24 --ev 1.25 --denoise cuda|metal|cpu|off]\nStatic or clip-animated GLB + camera keys, RGB float EXR. --video also streams film.mp4 (OIDN + AgX + FFmpeg). Requires Windows RTX or experimental Apple Silicon Metal worker, Python, numpy, OpenCV. See pathtrace/README.md."
        );
        return Ok(());
    }
    if args[0] == "--inspect" {
        if args.len() != 2 {
            return fail("usage: formframe path --inspect job.json");
        }
        println!("{}", inspect(Path::new(&args[1]))?.dump());
        return Ok(());
    }
    let exe = std::env::current_exe()?.canonicalize()?;
    let dir = path_runtime(
        exe.parent().ok_or("no executable directory")?,
        std::env::var_os("FORMFRAME_PATH_DIR"),
    )?;
    if args[0] == "--runtime" {
        if args.len() != 1 {
            return fail("usage: formframe path --runtime");
        }
        println!(
            "{}",
            obj([
                ("cli", st(&exe.to_string_lossy())),
                ("runtime", st(&dir.to_string_lossy())),
                ("files_present", J::Bool(true)),
            ])
            .dump()
        );
        return Ok(());
    }
    let script = dir.join("render.py");
    let status = crate::pal::sidecar::path_python(&dir)
        .arg(script)
        .args(args)
        .status();
    match status {
        Ok(s) if s.success() => (),
        // The message above names the bad input. The installation is fine.
        Ok(s) if s.code() == Some(2) => {
            return crate::fail_hint(
                "path: the request was rejected, see the message above",
                "Fix the named input, then check it with formframe shot JOB.json --photoreal on --dry-run.",
            );
        }
        Ok(s) => {
            return crate::fail_hint(
                format!("path rendering failed; no preview substituted ({s})"),
                PATH_HINT,
            );
        }
        Err(e) => return crate::fail_hint(format!("path Python launch failed: {e}"), PATH_HINT),
    }
    Ok(())
}
