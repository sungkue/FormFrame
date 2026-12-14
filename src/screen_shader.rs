//! Full-screen passes in the gl-transitions contract (`vec4 transition(vec2 uv)`, `progress`, `ratio`,
//! `getFromColor`, `getToColor`): request parsing, the built-in presets and the fragment source.
use crate::json::J;
use crate::material::CustomUniformVal;
use crate::shader_contract::{GlslGlobal, GlslKind, glsl_globals};
use crate::{R, fail};
use std::collections::BTreeMap;

/// Declarations compiled before every pass file; `tool shader-prelude screen` prints it.
pub(crate) const PRELUDE: &str = concat!(
    include_str!("gpu/screen/prelude.glsl"),
    "\n",
    include_str!("gpu/reconstruct.glsl"),
    "\n// Bounded RGB reconstruction for warped screen coordinates (bottom-left origin).\n",
    "vec3 ff_from_cubic(vec2 uv) { return ff_cubic_rgb(u_from, vec2(uv.x, 1.0-uv.y)); }\n",
);
/// Appended after the file: calls `transition` and keeps the alpha byte of `u_from` (readback bits).
pub(crate) const MAIN: &str = include_str!("gpu/screen/main.glsl");
/// Built-in passes, written in the same contract as user files.
pub(crate) const PRESETS: [(&str, &str); 4] = [
    ("fold", include_str!("gpu/screen/fold.glsl")),
    ("page_turn", include_str!("gpu/screen/page_turn.glsl")),
    ("iris", include_str!("gpu/screen/iris.glsl")),
    ("solid", include_str!("gpu/screen/solid.glsl")),
];

#[derive(Clone, Debug)]
pub(crate) struct ScreenShaderSpec {
    pub tags: Option<Tags>,
    pub lighting: bool,
    /// Preset name or the file stem.
    pub name: String,
    pub source: String,
    /// The file's `// = ` defaults, then the request `uniforms`: every key is set on every draw.
    pub uniforms: BTreeMap<String, CustomUniformVal>,
    pub textures: [Option<String>; 4],
    pub ease: Ease,
}

/// Progress curve: the request `ease`, any `$defs/curve` value (`crate::timeline::ease`, y handles 0..1).
#[derive(Clone, Debug)]
pub(crate) struct Ease(J);

impl Ease {
    /// Eased progress at linear progress `x`, clamped to 0..1 first.
    pub(crate) fn at(&self, x: f32) -> f32 {
        crate::timeline::ease(&self.0, f64::from(x.clamp(0.0, 1.0)))
            .expect("curve checked in parse") as f32
    }
}

/// What `getToColor` reads in a shot pass.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ScreenTo {
    /// No `to`: the picture under the pass.
    From,
    /// Display sRGB 0..255.
    Color([u8; 3]),
    /// Index into the shot's `to` image paths (`parse_shot`'s `pictures`).
    Image(usize),
}

pub(crate) fn preset_source(name: &str) -> Option<&'static str> {
    PRESETS.iter().find(|p| p.0 == name).map(|p| p.1)
}

/// One `$defs/screen_shader` object. `field` is the dotted request path the errors name.
pub(crate) fn parse(j: &J, field: &str) -> R<ScreenShaderSpec> {
    let names = PRESETS.map(|p| p.0).join(", ");
    let (name, label, source) = match (j["glsl"] != J::Null, j["preset"] != J::Null) {
        (true, false) => {
            let path = j["glsl"].s()?;
            let raw = std::fs::read(path).map_err(|e| format!("{field}.glsl '{path}': {e}"))?;
            let source = String::from_utf8(raw)
                .map_err(|_| format!("{field}.glsl '{path}' is not valid UTF-8"))?;
            let stem = std::path::Path::new(path)
                .file_stem()
                .map_or_else(|| path.to_owned(), |s| s.to_string_lossy().into_owned());
            (stem, format!("{field}.glsl '{path}'"), source)
        }
        (false, true) => {
            let p = j["preset"].s()?;
            let Some(source) = preset_source(p) else {
                return fail(&format!("{field}.preset: unknown '{p}'; accepted: {names}"));
            };
            (
                p.to_owned(),
                format!("{field}.preset '{p}'"),
                source.to_owned(),
            )
        }
        _ => {
            return fail(&format!(
                "{field}: give exactly one of glsl (a .glsl file path) or preset ({names})"
            ));
        }
    };
    // the prelude starts with #version 330 core; the rest are not GL 3.3 core
    for banned in [
        "#version",
        "GL_ARB_bindless_texture",
        "GL_NV_bindless_texture",
        "GL_ARB_shader_image_load_store",
        "imageStore",
        "atomicCounter",
    ] {
        if source.contains(banned) {
            return fail(&format!(
                "{label} contains forbidden directive/token '{banned}'"
            ));
        }
    }
    let globals = glsl_globals(&source);
    if !globals
        .iter()
        .any(|g| g.kind == GlslKind::Function && g.name == "transition")
    {
        return fail(&format!("{label} must define vec4 transition(vec2 uv)"));
    }
    let mut uniforms = file_defaults(&source, &globals);
    if j["uniforms"] != J::Null {
        for (key, v) in j["uniforms"].obj()? {
            uniform_key(key, field)?;
            let v =
                CustomUniformVal::parse(v).map_err(|e| format!("{field}.uniforms.{key}: {e}"))?;
            if j["preset"].s().ok() == Some("solid") {
                let valid = uniforms
                    .get(key)
                    .is_some_and(|d| d.glsl_type() == v.glsl_type())
                    && v.as_slice().iter().all(|&x| {
                        x.is_finite()
                            && match key.as_str() {
                                "size" => x > 0.,
                                "bevel" => x >= 0.,
                                "albedo" | "metallic" | "roughness" => (0.0..=1.).contains(&x),
                                "bounces" => x.fract() == 0. && (0.0..=4.).contains(&x),
                                "glass" => x == 0. || x == 1.,
                                "ior_rgb" => x >= 1.,
                                _ => true,
                            }
                    });
                if !valid {
                    return fail(&format!(
                        "{field}.uniforms.{key}: invalid solid parameter, see screen_shaders.preset"
                    ));
                }
            }
            uniforms.insert(key.clone(), v);
        }
    }
    let ids = crate::shader_contract::glsl_identifiers(&source);
    let lighting = [
        "ff_lit",
        "ff_lit_at",
        "ff_env",
        "ff_glass",
        "ff_display",
        "ff_particles",
        "ff_trace",
    ]
    .iter()
    .any(|&id| {
        ids.contains(id)
            && !uniforms.contains_key(id)
            && !glsl_globals(&source).iter().any(|g| g.name == id)
    });
    let mut engine = vec![PRELUDE, MAIN];
    if lighting {
        engine.push(crate::gpu::screen_lighting());
    }
    crate::shader_contract::check_user_glsl(
        &source,
        &engine,
        uniforms.iter().map(|(n, v)| (n.as_str(), v.glsl_type())),
        &format!("{field}.uniforms"),
    )
    .map_err(|e| {
        format!("{label}: {e} (formframe tool shader-prelude screen prints the engine source)")
    })?;
    crate::timeline::ease(&j["ease"], 0.5).map_err(|e| format!("{field}.ease: {e}"))?;
    Ok(ScreenShaderSpec {
        tags: None,
        lighting,
        name,
        source,
        uniforms,
        textures: textures(&j["textures"], field)?,
        ease: Ease(j["ease"].clone()),
    })
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Tags(std::sync::Arc<std::sync::Mutex<Vec<J>>>);

impl Tags {
    pub(crate) fn record(&self, pass: usize, frame: usize, width: usize, raw: &[u8]) -> R<()> {
        use crate::json::{arr, num, st};
        // Nine JSON values, the row and pass/object/material string, plus map storage.
        let row_bytes = 10 * size_of::<J>() + 48;
        let cell_bytes =
            size_of::<((u32, u32), (usize, usize, usize, usize, usize, f32, f32))>() * 2;
        let budget = crate::system::mem_budget_bytes();
        let mut cells = BTreeMap::new();
        for (i, px) in raw.as_chunks::<16>().0.iter().enumerate() {
            let read = |k: usize| f32::from_ne_bytes(px[k..k + 4].try_into().unwrap());
            if read(12) == 0. {
                continue;
            }
            let (object, mat, z) = (read(0), read(4), read(8));
            if !(0.0..=16777215.0).contains(&object)
                || !(0.0..=16777215.0).contains(&mat)
                || !z.is_finite()
                || z < 0.
            {
                return fail(
                    "ff_tag requires nonnegative 24-bit IDs and finite nonnegative view depth",
                );
            }
            let (x, y) = (i % width, i / width);
            let entry = cells
                .entry((object as u32, mat as u32))
                .or_insert((0usize, x, y, x, y, z, z));
            entry.0 += 1;
            entry.1 = entry.1.min(x);
            entry.2 = entry.2.min(y);
            entry.3 = entry.3.max(x);
            entry.4 = entry.4.max(y);
            entry.5 = entry.5.min(z);
            entry.6 = entry.6.max(z);
            if cells.len() > budget / (row_bytes + cell_bytes) {
                return fail("ff_tag coverage exceeds working memory");
            }
        }
        let mut rows = self.0.lock().unwrap();
        if rows.len() > (budget - cells.len() * (row_bytes + cell_bytes)) / row_bytes {
            return fail("shader_objects exceeds working memory, split the range");
        }
        for ((o, m), (n, x0, y0, x1, y1, lo, hi)) in cells {
            rows.push(arr([
                num(frame),
                st(&format!("{pass}/{o}/{m}")),
                num(n),
                num(x0),
                num(y0),
                num(x1),
                num(y1),
                J::Num(lo as f64),
                J::Num(hi as f64),
            ]));
        }
        Ok(())
    }
    pub(crate) fn finish(&self, data: &mut J) {
        use crate::json::{arr, obj, st};
        let rows = std::mem::take(&mut *self.0.lock().unwrap());
        if !rows.is_empty() {
            data["shader_objects"] = obj([
                (
                    "cols",
                    arr([
                        "frame", "id", "px", "x0", "y0", "x1", "y1", "z_min_m", "z_max_m",
                    ]
                    .map(st)),
                ),
                ("rows", arr(rows)),
            ]);
            data["shader_scope"] = st(
                "pass/object/material. Inclusive top-left bounds before later passes, chapters and UI",
            );
        }
    }
}

/// One shot `screen_shaders` item: the shader, the window `[t0, t1]` in output seconds from frame 0
/// (numbers once marks are resolved), `hold` (default true) and `to`. A `to` path is added to
/// `pictures` once; `ScreenTo::Image` indexes it.
pub(crate) fn parse_shot(
    j: &J,
    field: &str,
    pictures: &mut Vec<String>,
) -> R<(ScreenShaderSpec, [f64; 2], bool, ScreenTo)> {
    let spec = parse(j, field)?;
    let t0 = j["t0"].f().map_err(|e| format!("{field}.t0: {e}"))?;
    let t1 = j["t1"]
        .f()
        .map_err(|e| format!("{field}.t1: {e}; give t1 in seconds, or t0 as a span mark name"))?;
    if t1 <= t0 {
        return fail(&format!(
            "{field}: t1 {t1} s is not after t0 {t0} s; accepted: t1 > t0"
        ));
    }
    let hold = j["hold"] == J::Null || j["hold"].flag()?;
    let to = match &j["to"] {
        J::Null => ScreenTo::From,
        J::Str(p) => ScreenTo::Image(match pictures.iter().position(|q| q == p) {
            Some(i) => i,
            None => {
                pictures.push(p.clone());
                pictures.len() - 1
            }
        }),
        // the schema admits 3 integers 0..255 here
        c => ScreenTo::Color(c.numbers::<3>()?.map(|x| x as u8)),
    };
    Ok((spec, [t0, t1], hold, to))
}

/// Eased progress of a pass at output second `t`: `None` before `t0`, and after `t1` unless `hold`.
pub(crate) fn progress(window: [f64; 2], hold: bool, ease: &Ease, t: f64) -> Option<f32> {
    let [t0, t1] = window;
    if t < t0 || (t > t1 && !hold) {
        return None;
    }
    Some(ease.at(((t - t0) / (t1 - t0)) as f32))
}

/// The fragment source of a pass (PRELUDE, one uniform line per `uniforms` key the file does not
/// declare, the file, MAIN) and the expanded line of the file's first line, for compile logs.
pub(crate) fn build_screen_fs(spec: &ScreenShaderSpec) -> (String, usize) {
    let own = glsl_globals(&spec.source);
    let mut src = String::from(PRELUDE);
    if spec.lighting {
        src.push_str(crate::gpu::screen_lighting());
    }
    for (name, v) in &spec.uniforms {
        if !own.iter().any(|g| g.name == *name) {
            src.push_str(&format!("uniform {} {name};\n", v.glsl_type()));
        }
    }
    src.push('\n');
    let trace = spec.lighting
        && crate::shader_contract::glsl_identifiers(&spec.source).contains("ff_trace")
        && !own.iter().any(|g| g.name == "ff_trace");
    if trace {
        src.push_str("vec4 ff_trace(vec2,float,vec3,float,float,int);\n");
    }
    let start = src.lines().count() + 1;
    src.push_str(&spec.source);
    if trace {
        src.push('\n');
        src.push_str(include_str!("gpu/screen/trace.glsl"));
    }
    src.push_str(MAIN);
    (src, start)
}

/// A `uniforms` key: a GLSL identifier, not `gl_*`, not a name the prelude or main() declare.
fn uniform_key(name: &str, field: &str) -> R<()> {
    let ident = name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !ident || name.starts_with("gl_") {
        return fail(&format!(
            "{field}.uniforms: '{name}' is not a GLSL identifier; accepted: letters, digits and _, not starting with a digit or gl_"
        ));
    }
    if let Some(g) = [PRELUDE, MAIN]
        .iter()
        .flat_map(|s| glsl_globals(s))
        .find(|g| g.name == name)
    {
        return fail(&format!(
            "{field}.uniforms.{name} collides with the engine's {g}; rename the key"
        ));
    }
    Ok(())
}

/// `uniform <float|vec2-vec4> <name>; // = <value>` (the gl-transitions convention): a number, or
/// `<type>(numbers)` where one number fills every component. Other types and forms keep GLSL's 0.
fn file_defaults(src: &str, globals: &[GlslGlobal]) -> BTreeMap<String, CustomUniformVal> {
    let lines: Vec<&str> = src.lines().collect();
    let value = |g: &GlslGlobal| -> Option<CustomUniformVal> {
        let n = match g.ty.as_str() {
            "float" => 1,
            "vec2" => 2,
            "vec3" => 3,
            "vec4" => 4,
            _ => return None,
        };
        let text = lines
            .get(g.line - 1)?
            .split_once("//")?
            .1
            .trim()
            .strip_prefix('=')?
            .trim();
        let inner = if n == 1 {
            text
        } else {
            text.strip_prefix(g.ty.as_str())?
                .trim_start()
                .strip_prefix('(')?
                .strip_suffix(')')?
        };
        let xs = inner
            .split(',')
            .map(|x| {
                let x = x.trim().trim_end_matches(['f', 'F']).parse::<f32>().ok()?;
                x.is_finite().then_some(x)
            })
            .collect::<Option<Vec<f32>>>()?;
        let c = |i: usize| if xs.len() == 1 { xs[0] } else { xs[i] };
        (xs.len() == 1 || xs.len() == n).then(|| match n {
            1 => CustomUniformVal::F1(c(0)),
            2 => CustomUniformVal::F2([c(0), c(1)]),
            3 => CustomUniformVal::F3([c(0), c(1), c(2)]),
            _ => CustomUniformVal::F4([c(0), c(1), c(2), c(3)]),
        })
    };
    globals
        .iter()
        .filter(|g| g.kind == GlslKind::Uniform)
        .filter_map(|g| Some((g.name.clone(), value(g)?)))
        .collect()
}

/// `textures`: up to 4 paths, an array in slot order or an object whose keys `0`-`3` / `u_tex0`-`u_tex3`
/// pick the slot (other keys fill the free slots in key order), as in `custom_shader`.
fn textures(v: &J, field: &str) -> R<[Option<String>; 4]> {
    let mut slots: [Option<String>; 4] = Default::default();
    match v {
        J::Null => {}
        // the schema caps the array at 4 items
        J::Arr(a) => {
            for (slot, p) in slots.iter_mut().zip(a) {
                *slot = Some(p.s()?.to_owned());
            }
        }
        J::Obj(m) => {
            let mut unnamed = Vec::new();
            for (k, p) in m {
                let p = p.s()?.to_owned();
                let slot = match k.as_str() {
                    "0" | "u_tex0" => 0,
                    "1" | "u_tex1" => 1,
                    "2" | "u_tex2" => 2,
                    "3" | "u_tex3" => 3,
                    _ => {
                        unnamed.push(p);
                        continue;
                    }
                };
                if slots[slot].is_some() {
                    return fail(&format!("{field}.textures: slot {slot} given twice"));
                }
                slots[slot] = Some(p);
            }
            for p in unnamed {
                let Some(free) = slots.iter_mut().find(|s| s.is_none()) else {
                    return fail(&format!(
                        "{field}.textures: {} paths; accepted: at most 4 (u_tex0..u_tex3)",
                        m.len()
                    ));
                };
                *free = Some(p);
            }
        }
        _ => {
            return fail(&format!(
                "{field}.textures: expected array or object, got {}",
                v.got()
            ));
        }
    }
    Ok(slots)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::{nums, obj, st};

    #[test]
    fn tags_keep_more_than_1024_visible_objects() {
        let tags = Tags::default();
        let raw = (0..1025)
            .flat_map(|id| [id as f32, 0., 1., 1.])
            .flat_map(f32::to_ne_bytes)
            .collect::<Vec<_>>();
        tags.record(0, 0, 1025, &raw).unwrap();
        assert_eq!(tags.0.lock().unwrap().len(), 1025);
    }

    fn preset(name: &str) -> J {
        obj([("preset", st(name))])
    }

    fn err(r: R<impl std::fmt::Debug>) -> String {
        r.expect_err("must be refused").to_string()
    }

    fn user_file(name: &str, src: &str) -> String {
        let p = std::env::temp_dir().join(format!("ff_screen_{}_{name}.glsl", std::process::id()));
        std::fs::write(&p, src).unwrap();
        p.to_string_lossy().into_owned()
    }

    #[test]
    fn every_preset_parses_and_takes_its_file_defaults() {
        for (name, src) in PRESETS {
            assert_eq!(preset_source(name), Some(src));
            let s = parse(&preset(name), "screen_shaders.0").unwrap();
            assert_eq!(s.name, name);
            assert!(!s.uniforms.is_empty(), "{name}");
        }
        let fold = parse(&preset("fold"), "p").unwrap().uniforms;
        assert_eq!(fold["u_back"], CustomUniformVal::F3([1.0; 3]));
        assert_eq!(fold["u_shade"], CustomUniformVal::F1(0.25));
        let iris = parse(&preset("iris"), "p").unwrap().uniforms;
        assert_eq!(iris["u_center"], CustomUniformVal::F2([0.5, 0.5]));
        assert_eq!(iris["u_mode"], CustomUniformVal::F1(0.0));
        let turn = parse(&preset("page_turn"), "p").unwrap().uniforms;
        assert_eq!(turn["u_back"], CustomUniformVal::F3([0.95, 0.94, 0.9]));
        assert_eq!(preset_source("wipe"), None);
    }

    #[test]
    fn unknown_preset_and_source_count_are_refused() {
        let e = err(parse(&preset("wipe"), "screen_shaders.1"));
        assert!(
            e.contains("screen_shaders.1.preset") && e.contains("fold, page_turn, iris"),
            "{e}"
        );
        assert!(err(parse(&obj([]), "s")).contains("exactly one of glsl"));
        let both = obj([("preset", st("fold")), ("glsl", st("x.glsl"))]);
        assert!(err(parse(&both, "s")).contains("exactly one of glsl"));
    }

    #[test]
    fn request_uniforms_replace_defaults_and_must_match_the_declared_type() {
        let j = obj([
            ("preset", st("fold")),
            ("uniforms", obj([("u_shade", J::Num(0.6))])),
        ]);
        assert_eq!(
            parse(&j, "s").unwrap().uniforms["u_shade"],
            CustomUniformVal::F1(0.6)
        );
        let j = obj([
            ("preset", st("fold")),
            ("uniforms", obj([("u_shade", nums([1.0, 2.0]))])),
        ]);
        let e = err(parse(&j, "s"));
        assert!(
            e.contains("s.uniforms.u_shade") && e.contains("float"),
            "{e}"
        );
    }

    #[test]
    fn engine_names_and_non_identifiers_are_refused_as_keys() {
        for key in ["progress", "u_from", "getToColor", "ff_depth", "main"] {
            let j = obj([
                ("preset", st("iris")),
                ("uniforms", obj([(key, J::Num(1.0))])),
            ]);
            let e = err(parse(&j, "s"));
            assert!(e.contains(&format!("s.uniforms.{key} collides")), "{e}");
        }
        for key in ["2x", "gl_x", "a-b", ""] {
            let j = obj([
                ("preset", st("iris")),
                ("uniforms", obj([(key, J::Num(1.0))])),
            ]);
            assert!(
                err(parse(&j, "s")).contains("not a GLSL identifier"),
                "{key}"
            );
        }
        // names of the mesh prelude are free here
        let j = obj([
            ("preset", st("iris")),
            ("uniforms", obj([("u_view_size", J::Num(1.0))])),
        ]);
        assert!(parse(&j, "s").is_ok());
    }

    #[test]
    fn user_files_follow_the_contract() {
        let ok = user_file(
            "ok",
            "vec4 transition(vec2 uv) { return mix(getFromColor(uv), getToColor(uv), progress); }\n",
        );
        let s = parse(&obj([("glsl", st(&ok))]), "s").unwrap();
        assert!(
            s.name.starts_with("ff_screen_") && s.name.ends_with("_ok"),
            "{}",
            s.name
        );
        let no_entry = user_file("noentry", "vec4 shade(vec2 uv) { return vec4(1.0); }\n");
        assert!(
            err(parse(&obj([("glsl", st(&no_entry))]), "s"))
                .contains("must define vec4 transition")
        );
        let main = user_file(
            "main",
            "vec4 transition(vec2 uv) { return vec4(1.0); }\nvoid main() {}\n",
        );
        assert!(err(parse(&obj([("glsl", st(&main))]), "s")).contains("line 2 declares"));
        let redecl = user_file(
            "redecl",
            "uniform float progress;\nvec4 transition(vec2 uv) { return vec4(progress); }\n",
        );
        assert!(err(parse(&obj([("glsl", st(&redecl))]), "s")).contains("line 1 declares"));
        let ver = user_file(
            "ver",
            "#version 330 core\nvec4 transition(vec2 uv) { return vec4(1.0); }\n",
        );
        assert!(err(parse(&obj([("glsl", st(&ver))]), "s")).contains("'#version'"));
        let missing = err(parse(&obj([("glsl", st("Z:/no/such/file.glsl"))]), "s"));
        assert!(
            missing.starts_with("s.glsl 'Z:/no/such/file.glsl'"),
            "{missing}"
        );
        for p in [ok, no_entry, main, redecl, ver] {
            std::fs::remove_file(p).unwrap();
        }
    }

    #[test]
    fn file_defaults_read_the_gl_transitions_literal_forms() {
        let src = "uniform float a; // = 0.\nuniform float b; // = .6\nuniform float c;// = 1e-3\n\
                   uniform vec2 d; // = vec2(1.0)\nuniform vec4 e; // = vec4(0.,0.,0.,.6)\n\
                   uniform vec3 f; // = vec3(1.0, 2.0)\nuniform int g; // = 30\nuniform float h; // weight\n\
                   uniform float i; // = 2.5f\n";
        let d = file_defaults(src, &glsl_globals(src));
        assert_eq!(d["a"], CustomUniformVal::F1(0.0));
        assert_eq!(d["b"], CustomUniformVal::F1(0.6));
        assert_eq!(d["c"], CustomUniformVal::F1(1e-3));
        assert_eq!(d["d"], CustomUniformVal::F2([1.0, 1.0]));
        assert_eq!(d["e"], CustomUniformVal::F4([0.0, 0.0, 0.0, 0.6]));
        assert_eq!(d["i"], CustomUniformVal::F1(2.5));
        for absent in ["f", "g", "h"] {
            assert!(!d.contains_key(absent), "{absent}");
        }
    }

    #[test]
    fn ease_is_the_bounded_timing_curve() {
        let s = parse(&preset("fold"), "s").unwrap();
        assert_eq!(s.ease.at(0.3), 0.3);
        assert_eq!((s.ease.at(-1.0), s.ease.at(2.0)), (0.0, 1.0));
        let j = obj([("preset", st("fold")), ("ease", st("ease_in_out"))]);
        let e = parse(&j, "s").unwrap().ease;
        assert_eq!((e.at(0.0), e.at(1.0)), (0.0, 1.0));
        assert!((e.at(0.5) - 0.5).abs() < 1e-6 && e.at(0.25) < 0.25);
        let over = obj([
            ("preset", st("fold")),
            ("ease", nums([0.3, -0.2, 0.7, 1.2])),
        ]);
        assert!(err(parse(&over, "s")).starts_with("s.ease: "));
        let unknown = obj([("preset", st("fold")), ("ease", st("smooth"))]);
        assert!(err(parse(&unknown, "s")).contains("unknown timing curve"));
    }

    #[test]
    fn window_progress_and_hold() {
        let lin = Ease(J::Null);
        let w = [2.0, 4.0];
        assert_eq!(progress(w, true, &lin, 1.99), None);
        assert_eq!(progress(w, true, &lin, 2.0), Some(0.0));
        assert_eq!(progress(w, true, &lin, 3.0), Some(0.5));
        assert_eq!(progress(w, false, &lin, 4.0), Some(1.0));
        assert_eq!(progress(w, true, &lin, 9.0), Some(1.0));
        assert_eq!(progress(w, false, &lin, 4.01), None);
    }

    #[test]
    fn shot_items_parse_window_hold_and_to() {
        let mut pics = Vec::new();
        let item = |extra: [(&str, J); 2]| {
            let mut j = obj([
                ("preset", st("fold")),
                ("t0", J::Num(1.0)),
                ("t1", J::Num(2.0)),
            ]);
            for (k, v) in extra {
                j[k] = v;
            }
            j
        };
        let (_, win, hold, to) = parse_shot(
            &item([
                ("to", nums([255.0, 255.0, 255.0])),
                ("hold", J::Bool(false)),
            ]),
            "s",
            &mut pics,
        )
        .unwrap();
        assert_eq!(
            (win, hold, to),
            ([1.0, 2.0], false, ScreenTo::Color([255; 3]))
        );
        let a = parse_shot(
            &item([("to", st("D:/a.png")), ("hold", J::Null)]),
            "s",
            &mut pics,
        )
        .unwrap();
        let b = parse_shot(
            &item([("to", st("D:/a.png")), ("hold", J::Null)]),
            "s",
            &mut pics,
        )
        .unwrap();
        assert_eq!(
            (a.2, a.3, b.3),
            (true, ScreenTo::Image(0), ScreenTo::Image(0))
        );
        assert_eq!(pics, ["D:/a.png"]);
        let plain =
            parse_shot(&item([("to", J::Null), ("hold", J::Null)]), "s", &mut pics).unwrap();
        assert_eq!(plain.3, ScreenTo::From);
        let mut back = item([("to", J::Null), ("hold", J::Null)]);
        back["t1"] = J::Num(1.0);
        assert!(err(parse_shot(&back, "s", &mut pics)).contains("accepted: t1 > t0"));
        let mut open = item([("to", J::Null), ("hold", J::Null)]);
        open["t1"] = J::Null;
        assert!(err(parse_shot(&open, "s", &mut pics)).starts_with("s.t1: "));
    }

    #[test]
    fn fragment_source_declares_each_uniform_once_and_maps_the_first_file_line() {
        let j = obj([
            ("preset", st("fold")),
            ("uniforms", obj([("u_extra", nums([1.0, 2.0]))])),
        ]);
        let spec = parse(&j, "s").unwrap();
        let (src, start) = build_screen_fs(&spec);
        assert_eq!(src.lines().nth(start - 1), spec.source.lines().next());
        assert_eq!(src.matches("uniform vec3 u_back").count(), 1);
        assert_eq!(src.matches("uniform vec2 u_extra;").count(), 1);
        assert!(src.starts_with("#version 330 core"));
        assert!(src.contains("texture(u_from, v_uv).a)"));
        let names: Vec<String> = glsl_globals(&src).into_iter().map(|g| g.name).collect();
        for n in &names {
            assert_eq!(
                names.iter().filter(|m| *m == n).count(),
                1,
                "{n} declared twice"
            );
        }
    }
}
