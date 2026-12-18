//! Static or clip-evaluated (`time_s`), opaque, double-sided metallic/roughness interchange for the Path workers.
//! Source values are glTF linear factors and unconverted RGBA8 maps, not preview lighting.
use crate::{
    R, fail,
    json::{J, arr, num, obj, parse, st},
    material::Materials,
    model::Model,
};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{BufWriter, Write},
    path::Path,
};

pub fn export(job: &Path, out: &Path) -> Result<(), String> {
    export_at(job, out, 0.0)
}

pub fn export_at(job: &Path, out: &Path, time_s: f64) -> Result<(), String> {
    if !time_s.is_finite() || time_s < 0. {
        return Err("path: time must be a finite non-negative number".into());
    }
    write_scene(job, Some(out), time_s)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

pub fn inspect(job: &Path) -> R<J> {
    write_scene(job, None, 0.0)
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
        "led" | "neon" | "네온" | "ネオン" | "headlight" | "taillight" | "downlight"
        | "spotlight" => color.map(|x| 14. * x),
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

fn validate(a: &J, root: bool, unsupported: &mut Vec<String>, prefix: &str) -> R<()> {
    for k in a.obj()?.keys() {
        if !matches!(
            k.as_str(),
            "model" | "clip" | "offset" | "rot_deg" | "scale" | "label"
        ) && !(root
            && matches!(
                k.as_str(),
                "op" | "actors" | "camera" | "camera_keys" | "path_materials"
            ))
        {
            unsupported.push(format!("{prefix}{k}"));
        }
    }
    if root && a["op"] != J::Null && a["op"].s()? != "shot" {
        return fail("path: expected shot");
    }
    if a["clip"] != J::Null && a["clip"].s()?.trim().is_empty() {
        return fail(&format!("path: empty {prefix}clip"));
    }
    Ok(())
}

fn write_scene(job: &Path, out: Option<&Path>, time_s: f64) -> R<J> {
    let budget = crate::system::mem_budget_bytes();
    let j = parse(&crate::buffers::read_file(job, budget as u64)?)?;
    let mut unsupported = Vec::new();
    validate(&j, true, &mut unsupported, "")?;
    for (i, a) in j["actors"].list()?.iter().enumerate() {
        validate(a, false, &mut unsupported, &format!("actors[{i}]."))?;
    }
    if out.is_some() && !unsupported.is_empty() {
        return fail(&format!(
            "path: unsupported fields {}",
            unsupported.join(", ")
        ));
    }
    let rules = overrides(&j)?;
    let photo = std::env::var("FORMFRAME_PT_PHOTO").as_deref() == Ok("1");
    let night = std::env::var("FORMFRAME_PT_NIGHT").as_deref() == Ok("1");
    let mut names: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    let mut animated_actors = Vec::new();
    let mut nv = 0usize;
    let mut nf = 0usize;
    let mut verts = Vec::new();
    let mut faces = Vec::new();
    let mut mats = Vec::new();
    let mut images = Vec::new();
    let mut nt = 0i32;
    let options = obj([("quality", st("high"))]);
    for (actor_idx, a) in std::iter::once(&j).chain(j["actors"].list()?).enumerate() {
        let actor_tag = if actor_idx == 0 {
            "root".to_string()
        } else {
            format!("actors[{}]", actor_idx - 1)
        };
        let path = job.parent().unwrap_or(Path::new(".")).join(a["model"].s()?);
        let place = crate::assemble::transform(a)?.mat();
        let flip_winding = place.winding() < 0.;
        let model = Model::load(&path)?;
        if !model.doc["extensionsUsed"].list()?.is_empty() {
            return fail(&format!(
                "path: unsupported glTF extensions on {}",
                path.display()
            ));
        }
        let clip_name = if a["clip"] == J::Null {
            "@rest"
        } else {
            a["clip"].s()?
        };
        let world = if clip_name == "@rest" {
            model.world(&model.rest)
        } else {
            let clip = model
                .clip(clip_name)
                .map_err(|e| format!("path: {actor_tag} ({}): {e}", path.display()))?;
            animated_actors.push(obj([
                ("actor", st(&actor_tag)),
                ("model", st(a["model"].s()?)),
                ("clip", st(clip_name)),
                ("duration_s", J::Num(clip.duration)),
            ]));
            clip.world(&model, time_s)
        };
        let paints = Materials::load_budget(&model, &options, budget)?;
        let mut ids = BTreeMap::new();
        for (id, tex) in paints.image_entries() {
            let (w, h, rgba) = tex.dims_rgba();
            if out.is_some() {
                images.extend(u32::try_from(w)?.to_le_bytes());
                images.extend(u32::try_from(h)?.to_le_bytes());
                images.extend_from_slice(rgba);
            }
            ids.insert(id, nt);
            nt = nt.checked_add(1).ok_or("too many textures")?;
        }
        for (mid, m) in model.meshes.iter().enumerate() {
            let mut p = paints.paint_desc(mid);
            let mut name = "";
            let mut thin = None;
            if let Some(id) = m.material {
                let mat = &model.doc["materials"].items()?[id];
                name = mat["name"].s().unwrap_or("");
                if photo {
                    thin = photo_defaults(mat, name, night, !m.colors.is_empty(), &mut p)?;
                }
                if mat["alphaMode"] != J::Null && mat["alphaMode"].s()? != "OPAQUE"
                    || p.maps[4].is_some()
                    || p.unlit
                {
                    return fail(&format!(
                        "path: unsupported alpha, emission map or unlit material {id} on {}",
                        path.display()
                    ));
                }
            }
            let material = u32::try_from(mats.len() / 48)?;
            names
                .entry(name.into())
                .or_default()
                .push(material as usize);
            if let Some(rule) = rules.get(name) {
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
            let base = u32::try_from(nv)?;
            nv += m.verts.len();
            nf += m.triangles.len();
            for f in [
                p.factor[0],
                p.factor[1],
                p.factor[2],
                p.metallic,
                p.rough,
                p.scale,
            ] {
                mats.extend((f as f32).to_le_bytes());
            }
            let mut uv_set = None;
            for slot in [0, 2, 1] {
                let index = if let Some(map) = p.maps[slot] {
                    if map.wrap != [10497; 2] || uv_set.is_some_and(|set| set != map.uv) {
                        return fail(&format!(
                            "path: unsupported sampler or multiple UV sets on mesh {mid}"
                        ));
                    }
                    uv_set = Some(map.uv);
                    *ids.get(&map.image).ok_or("missing path texture")?
                } else {
                    -1i32
                };
                let index = if slot == 1 {
                    normal_slot(index, name, photo, thin)?
                } else {
                    index
                };
                mats.extend(index.to_le_bytes());
            }
            for f in p.emission {
                mats.extend((f as f32).to_le_bytes());
            }
            let uv = uv_set.and_then(|set| paints.uv_set(mid, set));
            if uv_set.is_some() && uv.is_none_or(|v| v.len() != m.verts.len()) {
                return fail("path: invalid UVs");
            }
            if out.is_none() {
                continue;
            }
            for (idx, (pos, n)) in m
                .skin(&world)
                .into_iter()
                .zip(m.skin_normals(&world))
                .enumerate()
            {
                let color = m.colors.get(idx).copied().unwrap_or([1.; 4]);
                for v in place
                    .pt(pos)
                    .a()
                    .into_iter()
                    .chain(place.normal(n).a())
                    .chain(uv.map_or([0.; 2], |u| u[idx]))
                    .map(|v| v as f32)
                    .chain(color[..3].iter().copied())
                {
                    if !v.is_finite() {
                        return fail("path: invalid vertex");
                    }
                    verts.extend(v.to_le_bytes());
                }
            }
            for tri in &m.triangles {
                let ordered = if flip_winding {
                    [tri[0], tri[2], tri[1]]
                } else {
                    *tri
                };
                for idx in ordered {
                    faces.extend(
                        base.checked_add(u32::try_from(idx)?)
                            .ok_or("path index overflow")?
                            .to_le_bytes(),
                    );
                }
                faces.extend(material.to_le_bytes());
            }
        }
    }
    if let Some(name) = rules.keys().find(|name| !names.contains_key(**name)) {
        return fail(&format!("path_materials: unknown material {name}"));
    }
    if nf == 0 {
        return fail("path: no triangles");
    }
    let counts = [
        0x31544646,
        u32::try_from(nv)?,
        u32::try_from(nf)?,
        u32::try_from(mats.len() / 48)?,
        nt as u32,
    ];
    let Some(out) = out else {
        let mut summary = obj([
            ("supported", J::Bool(unsupported.is_empty())),
            ("unsupported_fields", arr(unsupported.iter().map(|s| st(s)))),
            ("animated", J::Bool(!animated_actors.is_empty())),
            ("animated_actors", arr(animated_actors)),
            ("vertices", num(nv)),
            ("triangles", num(nf)),
            ("material_count", num(mats.len() / 48)),
            ("textures", num(nt as usize)),
            (
                "materials",
                arr(names.into_iter().map(|(name, indices)| {
                    obj([
                        ("name", st(&name)),
                        ("indices", arr(indices.into_iter().map(num))),
                    ])
                })),
            ),
        ]);
        if !unsupported.is_empty() {
            summary["fallback"] = st("formframe shot JOB.json --photoreal off");
        }
        return Ok(summary);
    };
    let mut w = BufWriter::new(File::create_new(out)?);
    for n in counts {
        w.write_all(&n.to_le_bytes())?;
    }
    for bytes in [verts, faces, mats, images] {
        w.write_all(&bytes)?;
    }
    w.flush()?;
    Ok(J::Null)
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

// Resolve from the executable, never from the untrusted scene or working directory.
fn path_runtime(bin: &Path, override_dir: Option<std::ffi::OsString>) -> R<std::path::PathBuf> {
    let mut dirs = Vec::new();
    if let Some(dir) = override_dir {
        if dir.is_empty() {
            return fail(
                "FORMFRAME_PATH_DIR is empty. Unset it or select a complete Path runtime.",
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
    let platform = if cfg!(target_os = "macos") {
        ["ff-path", "worker-metal", "path.metal"]
    } else {
        ["ff-path.exe", "worker.exe", "device.ptx"]
    };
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
        .chain(platform)
        .filter(|name| !dir.join(name).is_file())
        .collect();
        if missing.is_empty() {
            return Ok(dir.canonicalize()?);
        }
        problems.push(format!("{} missing {}", dir.display(), missing.join(", ")));
    }
    fail(&format!(
        "path: no complete worker package. {}. Set FORMFRAME_PATH_DIR to a matching runtime or run formframe guide.",
        problems.join(". ")
    ))
}

#[test]
fn explicit_path_runtime_never_falls_back() {
    let bin = std::env::temp_dir();
    let absent = bin.join(format!("ff-absent-{}", std::process::id()));
    let err = path_runtime(&bin, Some(absent.into_os_string())).unwrap_err();
    assert!(err.to_string().contains("render.py"));
    assert!(path_runtime(&bin, Some("".into())).is_err());
}

/// Explicit route only. A missing worker must not degrade an offline request to preview.
pub(crate) fn command(args: &[String]) -> R<()> {
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help") {
        println!(
            "formframe path --runtime (check runtime files) | formframe shot JOB.json --photoreal on"
        );
        println!(
            "formframe path --inspect job.json | formframe path job.json env.hdr NEW_DIR [--width W --height H --spp N --depth D --first I --count N --step K --seed S --guide-cell M] [--sky-search] [--video --fps 24 --ev 1.25 --denoise cuda|metal|cpu|off]\nExperimental GLB (static or clip-animated) + camera keys, RGB float EXR. --video also streams film.mp4 (OIDN + AgX + FFmpeg). Requires Windows RTX or experimental Apple Silicon Metal worker, Python, numpy, OpenCV. See pathtrace/README.md."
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
    #[cfg(target_os = "macos")]
    let python = {
        let venv = dir.join(".venv/bin/python3");
        if venv.is_file() {
            venv
        } else {
            "python3".into()
        }
    };
    #[cfg(not(target_os = "macos"))]
    let python = "python";
    let status = std::process::Command::new(python)
        .arg(script)
        .args(args)
        .status()?;
    if !status.success() {
        return fail("path rendering failed; no preview substituted");
    }
    Ok(())
}
