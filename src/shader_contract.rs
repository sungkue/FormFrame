//! Zero-annotation uniform reflection, `// @param` / `// @mask` overrides, include merge and fast shader-check.
use crate::R;
use crate::contract_types::{CostTier, ExpectedShape, MaskSpec, ParamSpec};
use crate::json::J;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const SYSTEM_UNIFORMS: [&str; 13] = [
    "time",
    "itime",
    "dt",
    "delta_time",
    "resolution",
    "iresolution",
    "aspect",
    "frame",
    "iframe",
    "mouse",
    "near",
    "far",
    "exposure",
];

/// Source with comments blanked (newlines kept for line numbers) plus the `@param` / `@mask` comment bodies.
struct Scan {
    code: String,
    annots: Vec<String>,
    unterminated: bool,
}

struct Decl {
    name: String,
    initial: Option<f64>,
}

fn is_id(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

fn clampf(v: f32, lo: f32, hi: f32) -> f32 {
    v.max(lo).min(hi)
}

fn scan(src: &str) -> Scan {
    let b = src.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut annots = Vec::new();
    let mut unterminated = false;
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'/' && b.get(i + 1) == Some(&b'/') {
            let end = src[i..].find('\n').map_or(b.len(), |p| i + p);
            let t = src[i + 2..end].trim();
            if t.starts_with("@param") || t.starts_with("@mask") {
                annots.push(t.to_string());
            }
            i = end;
        } else if b[i] == b'/' && b.get(i + 1) == Some(&b'*') {
            let end = match src[i + 2..].find("*/") {
                Some(p) => i + 2 + p + 2,
                None => {
                    unterminated = true;
                    b.len()
                }
            };
            out.extend(b[i..end].iter().filter(|&&c| c == b'\n'));
            out.push(b' ');
            i = end;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    // Only ASCII-delimited comment regions were removed, so UTF-8 stays valid.
    Scan {
        code: String::from_utf8(out).unwrap_or_default(),
        annots,
        unterminated,
    }
}

/// `uniform float a, b = 1.5;` declarations (scalars only; arrays skipped).
fn uniforms(code: &str) -> Vec<Decl> {
    let mut out = Vec::new();
    for (p, _) in code.match_indices("uniform") {
        let rest = &code[p + 7..];
        if (p > 0 && is_id(code.as_bytes()[p - 1]))
            || rest.as_bytes().first().is_some_and(|&c| is_id(c))
        {
            continue;
        }
        let mut stmt = rest[..rest.find(';').unwrap_or(rest.len())].trim_start();
        for q in ["highp", "mediump", "lowp"] {
            if let Some(r) = stmt
                .strip_prefix(q)
                .filter(|r| r.starts_with(char::is_whitespace))
            {
                stmt = r.trim_start();
            }
        }
        let Some(list) = stmt
            .strip_prefix("float")
            .filter(|r| r.starts_with(char::is_whitespace))
        else {
            continue;
        };
        for item in list.split(',') {
            let item = item.trim();
            let n = item.bytes().take_while(|&c| is_id(c)).count();
            let (name, tail) = item.split_at(n);
            let tail = tail.trim();
            if name.is_empty() || tail.starts_with('[') {
                continue;
            }
            let initial = tail
                .strip_prefix('=')
                .and_then(|v| v.trim().trim_end_matches(['f', 'F']).parse::<f64>().ok());
            out.push(Decl {
                name: name.to_string(),
                initial,
            });
        }
    }
    out
}

fn is_system(name: &str) -> bool {
    let b = name.as_bytes();
    let stripped = if let Some(r) = name.strip_prefix("u_") {
        r
    } else if b.len() > 1 && b[0] == b'u' && b[1].is_ascii_uppercase() {
        &name[1..]
    } else {
        name
    };
    SYSTEM_UNIFORMS.contains(&stripped.to_ascii_lowercase().as_str())
}

/// Name-heuristic spec for one scalar (also used for numeric job fields).
pub fn heuristic(name: &str, initial: Option<f64>) -> ParamSpec {
    let n = name.to_ascii_lowercase();
    let has = |keys: &[&str]| keys.iter().any(|k| n.contains(k));
    let (min, max, default, jnd, log_scale);
    // multiplicative light scales; `exposure` before the `exp`onent class below, which it would otherwise match
    if has(&["gain", "intensity", "emission", "density", "exposure"]) {
        default = initial.map_or(1.0, |v| v as f32);
        (min, max, jnd, log_scale) = (0.1, 8.0, 0.1 * default, true);
    } else if has(&["exp", "power", "sharpness", "falloff"]) {
        default = initial.map_or(2.0, |v| v as f32);
        (min, max, jnd, log_scale) = (1.0, 12.0, 0.4, false);
    } else {
        match initial.map(|v| v as f32).filter(|v| *v != 0.0) {
            Some(v) => {
                (min, max, default, jnd) = (
                    (0.25 * v).min(4.0 * v),
                    (0.25 * v).max(4.0 * v),
                    v,
                    0.05 * v.abs(),
                );
            }
            None => {
                (min, max, default, jnd) =
                    (0.0, 2.0, if initial.is_some() { 0.0 } else { 1.0 }, 0.05)
            }
        }
        log_scale = false;
    }
    ParamSpec {
        name: name.to_string(),
        min,
        max,
        default: clampf(default, min, max),
        jnd_step: jnd,
        log_scale,
        cost: CostTier::UniformHot,
        auto_inferred: true,
    }
}

fn params_from(sc: &Scan, init: &J, decls: &[Decl]) -> Vec<ParamSpec> {
    let initial = |name: &str, inline: Option<f64>| match &init[name] {
        J::Num(n) => Some(*n),
        _ => inline,
    };
    let mut out: Vec<ParamSpec> = Vec::new();
    for d in decls {
        if !is_system(&d.name) && !out.iter().any(|p| p.name == d.name) {
            out.push(heuristic(&d.name, initial(&d.name, d.initial)));
        }
    }
    let num = |v: &str| v.parse::<f32>().ok();
    for rest in sc.annots.iter().filter_map(|a| a.strip_prefix("@param")) {
        let mut it = rest.split_whitespace();
        let Some(name) = it.next() else { continue };
        let idx = match out.iter().position(|p| p.name == name) {
            Some(i) => i,
            None => {
                out.push(heuristic(name, initial(name, None)));
                out.len() - 1
            }
        };
        let p = &mut out[idx];
        p.auto_inferred = false;
        let mut default_set = false;
        for t in it {
            match t.split_once('=') {
                Some(("min", v)) => p.min = num(v).unwrap_or(p.min),
                Some(("max", v)) => p.max = num(v).unwrap_or(p.max),
                Some(("jnd", v)) => p.jnd_step = num(v).unwrap_or(p.jnd_step),
                Some(("default", v)) => {
                    if let Some(x) = num(v) {
                        p.default = x;
                        default_set = true;
                    }
                }
                Some(("cost", v)) => {
                    p.cost = if v == "bake" {
                        CostTier::SimBake
                    } else {
                        CostTier::UniformHot
                    }
                }
                None if t == "log" => p.log_scale = true,
                _ => {}
            }
        }
        if !default_set {
            p.default = clampf(p.default, p.min, p.max);
        }
    }
    out
}

fn masks_from(sc: &Scan) -> Vec<MaskSpec> {
    let mut out = Vec::new();
    for rest in sc.annots.iter().filter_map(|a| a.strip_prefix("@mask")) {
        let mut it = rest.split_whitespace();
        let (Some(id), Some(name)) = (it.next().and_then(|s| s.parse::<u16>().ok()), it.next())
        else {
            continue;
        };
        let (mut shape, mut aniso, mut spill) = ("", 2.5f32, 6.0f32);
        for t in it {
            match t.split_once('=') {
                Some(("shape", v)) => shape = v,
                Some(("aniso", v)) => aniso = v.parse().unwrap_or(aniso),
                Some(("spill", v)) => spill = v.parse().unwrap_or(spill),
                _ => {}
            }
        }
        let shape = match shape {
            "solid" => ExpectedShape::SolidHero,
            "cone" => ExpectedShape::DirectionalCone {
                min_anisotropy: aniso,
            },
            "volume" => ExpectedShape::BoundedVolume { max_spill: spill },
            _ => ExpectedShape::AutoPassInferred,
        };
        out.push(MaskSpec {
            mask_id: id,
            name: name.to_string(),
            shape,
            max_spill: spill,
        });
    }
    out
}

/// Scans `uniform float <name>` (+ optional initial values from `init`, an object name->number) into ParamSpecs,
/// skipping system uniforms, then applies `// @param` overrides.
pub fn infer_params(src: &str, init: &J) -> Vec<ParamSpec> {
    let sc = scan(src);
    params_from(&sc, init, &uniforms(&sc.code))
}

/// Parses `// @mask` declarations.
pub fn parse_masks(src: &str) -> Vec<MaskSpec> {
    masks_from(&scan(src))
}

/// Recursively inlines `#include "..."` relative to the including file; cycles are an error.
pub fn resolve_includes(path: &Path) -> R<String> {
    resolve(path, &mut Vec::new())
}

fn resolve(path: &Path, stack: &mut Vec<PathBuf>) -> R<String> {
    let canon = match path.canonicalize() {
        Ok(p) => p,
        Err(e) => return crate::fail(&format!("include not found: {} ({e})", path.display())),
    };
    if let Some(at) = stack.iter().position(|p| *p == canon) {
        let chain: Vec<String> = stack[at..]
            .iter()
            .chain([&canon])
            .map(|p| p.display().to_string())
            .collect();
        return crate::fail(&format!("include cycle: {}", chain.join(" -> ")));
    }
    let text = match std::fs::read_to_string(&canon) {
        Ok(t) => t,
        Err(e) => return crate::fail(&format!("cannot read include: {} ({e})", canon.display())),
    };
    stack.push(canon.clone());
    let dir = canon.parent().map(Path::to_path_buf).unwrap_or_default();
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        let rel = line
            .trim()
            .strip_prefix("#include")
            .and_then(|r| r.trim().strip_prefix('"')?.strip_suffix('"'));
        match rel {
            Some(rel) => out.push_str(&resolve(&dir.join(rel), stack)?),
            None => {
                out.push_str(line);
                out.push('\n');
            }
        }
    }
    stack.pop();
    Ok(out)
}

#[derive(Clone, Debug, PartialEq)]
pub struct ShaderCheck {
    pub params: Vec<ParamSpec>,
    pub masks: Vec<MaskSpec>,
    pub errors: Vec<String>,
}

/// One linear pass: bracket balance, leftover `#include`, identifier counts, `void main`.
fn lint(code: &str) -> (Vec<String>, HashMap<&str, u32>, bool) {
    let b = code.as_bytes();
    let mut errors = Vec::new();
    let mut idents: HashMap<&str, u32> = HashMap::new();
    let mut stack: Vec<(u8, usize)> = Vec::new();
    let (mut line, mut i, mut prev, mut has_main) = (1usize, 0usize, "", false);
    while i < b.len() {
        let c = b[i];
        match c {
            b'\n' => {
                line += 1;
                i += 1;
            }
            b'{' | b'(' | b'[' => {
                stack.push((c, line));
                i += 1;
            }
            b'}' | b')' | b']' => {
                let open = match c {
                    b'}' => b'{',
                    b')' => b'(',
                    _ => b'[',
                };
                if stack.last().map(|s| s.0) == Some(open) {
                    stack.pop();
                } else {
                    errors.push(format!("line {line}: unbalanced '{}'", c as char));
                }
                i += 1;
            }
            b'#' if code[i..].starts_with("#include") => {
                errors.push(format!("line {line}: unresolved #include"));
                i += 8;
            }
            _ if c.is_ascii_digit() => {
                while i < b.len() && (is_id(b[i]) || b[i] == b'.') {
                    i += 1;
                }
                prev = "";
            }
            _ if c.is_ascii_alphabetic() || c == b'_' => {
                let s = i;
                while i < b.len() && is_id(b[i]) {
                    i += 1;
                }
                let w = &code[s..i];
                *idents.entry(w).or_insert(0) += 1;
                has_main |= prev == "void" && w == "main";
                prev = w;
            }
            _ => {
                if !c.is_ascii_whitespace() {
                    prev = "";
                }
                i += 1;
            }
        }
    }
    for (c, l) in stack {
        errors.push(format!(
            "line {l}: unbalanced '{}' (never closed)",
            c as char
        ));
    }
    (errors, idents, has_main)
}

/// Pre-GPU syntax / uniform consistency check, budget 50 ms.
pub fn shader_check_source(src: &str, init: &J) -> ShaderCheck {
    let sc = scan(src);
    let (mut errors, idents, has_main) = lint(&sc.code);
    if sc.unterminated {
        errors.push("unterminated block comment".to_string());
    }
    if !has_main {
        errors.push("missing `void main`".to_string());
    }
    let decls = uniforms(&sc.code);
    for (k, d) in decls.iter().enumerate() {
        if decls[..k].iter().any(|x| x.name == d.name) {
            errors.push(format!("duplicate uniform {}", d.name));
            continue;
        }
        let declared = decls.iter().filter(|x| x.name == d.name).count() as u32;
        if idents.get(d.name.as_str()).copied().unwrap_or(0) <= declared {
            errors.push(format!("unused uniform {}", d.name));
        }
    }
    let params = params_from(&sc, init, &decls);
    for p in &params {
        if p.min > p.max {
            errors.push(format!("param {}: min {} > max {}", p.name, p.min, p.max));
        } else if p.default < p.min || p.default > p.max {
            errors.push(format!(
                "param {}: default {} outside [{}, {}]",
                p.name, p.default, p.min, p.max
            ));
        }
    }
    ShaderCheck {
        params,
        masks: masks_from(&sc),
        errors,
    }
}

/// What a global GLSL declaration introduces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlslKind {
    Uniform,
    In,
    Out,
    Variable,
    Function,
    Struct,
}

/// One name declared at global scope (outside every `{}` and `()`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GlslGlobal {
    pub kind: GlslKind,
    /// Type with its array suffix (`vec4`, `float[3]`); a function's return type; empty for a struct.
    pub ty: String,
    pub name: String,
    /// 1-based line in the source.
    pub line: usize,
}

impl std::fmt::Display for GlslGlobal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (ty, name) = (&self.ty, &self.name);
        match self.kind {
            GlslKind::Uniform => write!(f, "uniform {ty} {name}"),
            GlslKind::In => write!(f, "in {ty} {name}"),
            GlslKind::Out => write!(f, "out {ty} {name}"),
            GlslKind::Variable => write!(f, "global {ty} {name}"),
            GlslKind::Function => write!(f, "function {ty} {name}()"),
            GlslKind::Struct => write!(f, "struct {name}"),
        }
    }
}

/// Identifiers, numbers and the punctuation a declaration needs, with lines; `#` lines are skipped
/// (GLSL has no string literals, quotes only appear in those lines).
// shortcut: `#if 0`/`#else` branches are read as live code and macros are not expanded (`uniform
// VEC u_x;` keeps type `VEC`); run a real preprocessor pass if user files start relying on either.
fn tokens(code: &str) -> Vec<(&str, usize)> {
    let b = code.as_bytes();
    let (mut out, mut i, mut line, mut line_start) = (Vec::new(), 0, 1, true);
    while i < b.len() {
        let c = b[i];
        if c == b'\n' {
            (line, line_start, i) = (line + 1, true, i + 1);
        } else if c.is_ascii_whitespace() {
            i += 1;
        } else if c == b'#' && line_start {
            // to the end of the line; a `\` before the newline continues it
            let continued = |i: usize| code[..i].trim_end_matches('\r').ends_with('\\');
            while i < b.len() && (b[i] != b'\n' || continued(i)) {
                line += usize::from(b[i] == b'\n');
                i += 1;
            }
        } else {
            line_start = false;
            let s = i;
            if c.is_ascii_digit() {
                while i < b.len() && (is_id(b[i]) || b[i] == b'.') {
                    i += 1;
                }
            } else if is_id(c) {
                while i < b.len() && is_id(b[i]) {
                    i += 1;
                }
            } else {
                i += 1;
                if !b";{}()[],=".contains(&c) {
                    continue;
                }
            }
            out.push((&code[s..i], line));
        }
    }
    out
}

/// Index after the `)` / `]` closing the bracket at `stmt[open]`.
fn close(stmt: &[(&str, usize)], open: usize) -> usize {
    let mut depth = 0i32;
    for (k, (t, _)) in stmt.iter().enumerate().skip(open) {
        depth += match *t {
            "(" | "[" => 1,
            ")" | "]" => -1,
            _ => 0,
        };
        if depth == 0 {
            return k + 1;
        }
    }
    stmt.len()
}

/// `[N]` at `stmt[at]` as text, and the index after it.
fn array_suffix(stmt: &[(&str, usize)], at: usize) -> (String, usize) {
    if stmt.get(at).is_none_or(|t| t.0 != "[") {
        return (String::new(), at);
    }
    let end = close(stmt, at);
    (stmt[at..end].iter().map(|t| t.0).collect(), end)
}

/// The names one global statement (tokens before its `;` or `{`) declares.
fn declare(stmt: &[(&str, usize)], out: &mut Vec<GlslGlobal>) {
    let mut kind = GlslKind::Variable;
    let mut i = 0;
    while let Some(&(t, _)) = stmt.get(i) {
        match t {
            "precision" => return,
            "uniform" => kind = GlslKind::Uniform,
            "in" | "varying" | "attribute" => kind = GlslKind::In,
            "out" => kind = GlslKind::Out,
            "layout" => {
                i = close(stmt, i + 1);
                continue;
            }
            "const" | "flat" | "smooth" | "noperspective" | "centroid" | "sample" | "invariant"
            | "precise" | "highp" | "mediump" | "lowp" => {}
            _ => break,
        }
        i += 1;
    }
    let rest = &stmt[i..];
    let ident = |at: usize| {
        rest.get(at).copied().filter(|t| {
            let c = t.0.as_bytes()[0];
            c.is_ascii_alphabetic() || c == b'_'
        })
    };
    let mut push = |kind, ty, name: &str, line| {
        out.push(GlslGlobal {
            kind,
            ty,
            name: name.to_string(),
            line,
        })
    };
    if rest.first().is_some_and(|t| t.0 == "struct") {
        if let Some((name, line)) = ident(1) {
            push(GlslKind::Struct, String::new(), name, line);
        }
        return;
    }
    let Some((ty, _)) = ident(0) else { return };
    let (arr, mut j) = array_suffix(rest, 1);
    let ty = format!("{ty}{arr}");
    // shortcut: members of a uniform/interface block (`uniform B { .. };`) and the instance names
    // of `struct S { .. } s;` are not listed; parse them if user files start declaring those.
    while let Some((name, line)) = ident(j) {
        if rest.get(j + 1).is_some_and(|t| t.0 == "(") {
            push(GlslKind::Function, ty, name, line);
            return;
        }
        let (arr, k) = array_suffix(rest, j + 1);
        push(kind, format!("{ty}{arr}"), name, line);
        // skip `= init` up to the next declarator of a comma list
        j = k;
        let mut depth = 0i32;
        while let Some(&(t, _)) = rest.get(j) {
            j += 1;
            match t {
                "(" | "[" => depth += 1,
                ")" | "]" => depth -= 1,
                "," if depth == 0 => break,
                _ => {}
            }
        }
    }
}

/// Every global declaration of `src`, comments and `#` lines skipped.
pub fn glsl_globals(src: &str) -> Vec<GlslGlobal> {
    let sc = scan(src);
    let (mut out, mut stmt, mut depth) = (Vec::new(), Vec::new(), 0usize);
    for (t, line) in tokens(&sc.code) {
        match (depth, t) {
            (0, ";" | "{") => {
                declare(&stmt, &mut out);
                stmt.clear();
                depth = usize::from(t == "{");
            }
            (0, "}") => stmt.clear(),
            (0, _) => stmt.push((t, line)),
            (_, "{") => depth += 1,
            (_, "}") => depth -= 1,
            _ => {}
        }
    }
    out
}

/// Every identifier `src` names outside comments, `#` lines included (a macro body can use a
/// global); numbers such as `1e4` are not identifiers.
pub fn glsl_identifiers(src: &str) -> std::collections::BTreeSet<String> {
    let code = scan(src).code;
    let b = code.as_bytes();
    let (mut out, mut i) = (std::collections::BTreeSet::new(), 0);
    while i < b.len() {
        let s = i;
        while i < b.len() && is_id(b[i]) {
            i += 1;
        }
        if i == s {
            i += 1;
        } else if !b[s].is_ascii_digit() && (s == 0 || b[s - 1] != b'.') {
            out.insert(code[s..i].to_string());
        }
    }
    out
}

/// The one rule for user GLSL the engine compiles between its own source. `engine` is source
/// always compiled with the file (prelude, main()): the file must not declare any of its global
/// names. `optional` uniforms `(name, GLSL type)` are declared by the engine only when the file
/// does not; the file may declare one only as a uniform of that type. `optional_path` names their
/// JSON object in errors. Line numbers in errors are lines of `user`.
pub fn check_user_glsl<'a>(
    user: &str,
    engine: &[&str],
    optional: impl IntoIterator<Item = (&'a str, &'a str)>,
    optional_path: &str,
) -> R<()> {
    let user = glsl_globals(user);
    let engine: Vec<GlslGlobal> = engine.iter().flat_map(|s| glsl_globals(s)).collect();
    for g in &user {
        if let Some(e) = engine.iter().find(|e| e.name == g.name) {
            return crate::fail(&format!(
                "line {} declares {g}, but the engine already declares {e}; remove or rename it",
                g.line
            ));
        }
    }
    for (name, ty) in optional {
        let Some(g) = user.iter().find(|g| g.name == name) else {
            continue;
        };
        if g.kind != GlslKind::Uniform {
            return crate::fail(&format!(
                "{optional_path}.{name} is declared by the engine as uniform {ty}, but line {} of the shader declares {g}; rename one",
                g.line
            ));
        }
        if g.ty != ty {
            return crate::fail(&format!(
                "{optional_path}.{name} is {ty} in JSON but the shader declares it {} (line {})",
                g.ty, g.line
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::time::Instant;

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-5
    }

    const PLAIN: &str = "uniform float time;\nuniform vec2 resolution;\nuniform float glow_gain;\nuniform float falloff_exp;\nuniform float tint_shift;\nvoid main() { }\n";

    #[test]
    fn plain_glsl_infers_without_annotations() {
        let init = J::Obj(BTreeMap::from([("tint_shift".to_string(), J::Num(2.0))]));
        let ps = infer_params(PLAIN, &init);
        let names: Vec<&str> = ps.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["glow_gain", "falloff_exp", "tint_shift"]);
        assert!(
            ps[0].log_scale
                && near(ps[0].min, 0.1)
                && near(ps[0].max, 8.0)
                && near(ps[0].default, 1.0)
                && near(ps[0].jnd_step, 0.1)
        );
        assert!(
            !ps[1].log_scale
                && near(ps[1].min, 1.0)
                && near(ps[1].max, 12.0)
                && near(ps[1].jnd_step, 0.4)
                && near(ps[1].default, 2.0)
        );
        assert!(
            near(ps[2].min, 0.5)
                && near(ps[2].max, 8.0)
                && near(ps[2].default, 2.0)
                && near(ps[2].jnd_step, 0.1)
        );
        assert!(
            ps.iter()
                .all(|p| p.auto_inferred && p.cost == CostTier::UniformHot)
        );
    }

    #[test]
    fn param_annotation_overrides_and_creates() {
        let src = "// @param glow_gain min=0.2 max=4 default=1 jnd=0.05 log cost=bake\n// @param ghost max=3\nuniform float glow_gain;\nvoid main(){ glow_gain; }";
        let ps = infer_params(src, &J::Null);
        assert_eq!(ps.len(), 2);
        let g = &ps[0];
        assert!(!g.auto_inferred && g.log_scale && g.cost == CostTier::SimBake);
        assert!(
            near(g.min, 0.2) && near(g.max, 4.0) && near(g.default, 1.0) && near(g.jnd_step, 0.05)
        );
        assert!(ps[1].name == "ghost" && !ps[1].auto_inferred && near(ps[1].max, 3.0));
    }

    #[test]
    fn mask_annotations_parse() {
        let src = "// @mask 3 beam shape=cone aniso=3.5 spill=4\n// @mask 7 rock shape=solid\n// @mask 9 fog shape=volume\n// @mask 11 misc\n";
        let ms = parse_masks(src);
        assert_eq!(ms.len(), 4);
        assert_eq!((ms[0].mask_id, ms[0].name.as_str()), (3, "beam"));
        assert_eq!(
            ms[0].shape,
            ExpectedShape::DirectionalCone {
                min_anisotropy: 3.5
            }
        );
        assert!(near(ms[0].max_spill, 4.0));
        assert_eq!(ms[1].shape, ExpectedShape::SolidHero);
        assert_eq!(ms[2].shape, ExpectedShape::BoundedVolume { max_spill: 6.0 });
        assert_eq!(ms[3].shape, ExpectedShape::AutoPassInferred);
    }

    #[test]
    fn check_flags_unbalanced_and_unused_and_passes_clean() {
        let bad = shader_check_source(
            "uniform float unused_k;\nvoid main() {\n float a = 1.0;\n",
            &J::Null,
        );
        assert!(
            bad.errors.iter().any(|e| e.contains("unbalanced '{'")),
            "{:?}",
            bad.errors
        );
        assert!(
            bad.errors
                .iter()
                .any(|e| e.starts_with("unused uniform unused_k")),
            "{:?}",
            bad.errors
        );
        let ok = shader_check_source(
            "uniform float glow_gain; // used below\nvoid main() { float a = glow_gain * 2.0; }\n",
            &J::Null,
        );
        assert!(ok.errors.is_empty(), "{:?}", ok.errors);
        assert_eq!(ok.params.len(), 1);
    }

    #[test]
    fn check_stays_fast_on_100kb() {
        let mut src = String::from("uniform float glow_gain;\nvoid main() { }\n");
        let mut i = 0;
        while src.len() < 100_000 {
            src.push_str(&format!(
                "float f{i}(float x) {{ return x * glow_gain + 1.0; }} // line {i}\n"
            ));
            i += 1;
        }
        let t = Instant::now();
        let r = shader_check_source(&src, &J::Null);
        assert!(t.elapsed().as_millis() < 50, "took {:?}", t.elapsed());
        assert!(r.errors.is_empty(), "{:?}", r.errors);
    }

    #[test]
    fn glsl_globals_lists_global_declarations_only() {
        let src = "#define K 2 \\\n  uniform float not_a_decl;\n\
                   // uniform vec4 in_line_comment;\n\
                   /* uniform vec4 in_block\n comment; */ uniform highp vec4 u_a, u_b[K] = vec4[K](vec4(1.0, 2.0), vec4(0.0));\n\
                   layout(location = 1) out vec4 o; flat in int v_id;\n\
                   const float uniformity = 1.0;\n\
                   struct Light { vec3 dir; };\n\
                   vec3 f(in vec3 v, out float t) { float local = 1.0; t = local; return v; }\n\
                   float g(float x);\n\
                   precision highp float;\n";
        let got: Vec<String> = glsl_globals(src)
            .iter()
            .map(|g| format!("{}@{}", g, g.line))
            .collect();
        assert_eq!(
            got,
            [
                "uniform vec4 u_a@5",
                "uniform vec4[K] u_b@5",
                "out vec4 o@6",
                "in int v_id@6",
                "global float uniformity@7",
                "struct Light@8",
                "function vec3 f()@9",
                "function float g()@10",
            ]
        );
    }

    #[test]
    fn glsl_identifiers_skip_comments_numbers_and_members() {
        let src = "#define LIT(n) ff_lit(vec3(1.0), 0.5, 0.0, n)\n\
                   // u_in_comment\n/* u_in_block */ float x = 1e4 + 2.5e-3 + v.xyz.x;\n";
        let got: Vec<String> = glsl_identifiers(src).into_iter().collect();
        assert_eq!(
            got,
            ["LIT", "define", "ff_lit", "float", "n", "v", "vec3", "x"]
        );
    }

    #[test]
    fn user_glsl_may_declare_an_engine_optional_uniform_only_with_its_type() {
        let engine = [
            "uniform float u_time;\nlayout(location = 0) out vec4 out_rt0;\n",
            "void main() { }\n",
        ];
        let opt = [("u_xtra", "vec4")];
        let check = |user: &str| check_user_glsl(user, &engine, opt, "custom_shader.uniforms");
        assert!(check("uniform vec4 u_xtra;\nvec4 shade() { return u_xtra; }").is_ok());
        // a commented-out declaration and a local that shadows an engine name are not declarations
        assert!(
            check("// uniform float u_xtra;\nvec4 shade() { float u_time = 1.0; return vec4(u_time); }")
                .is_ok()
        );
        let e = check("\nuniform float u_xtra;").unwrap_err().to_string();
        assert!(
            e.contains(
                "custom_shader.uniforms.u_xtra is vec4 in JSON but the shader declares it float"
            ) && e.contains("line 2"),
            "{e}"
        );
        let e = check("vec4 u_xtra() { return vec4(0.0); }")
            .unwrap_err()
            .to_string();
        assert!(
            e.contains("custom_shader.uniforms.u_xtra") && e.contains("function"),
            "{e}"
        );
        for (user, name) in [
            ("uniform float u_time;", "u_time"),
            ("out vec4 out_rt0;", "out_rt0"),
            ("void main() { }", "main"),
        ] {
            let e = check(user).unwrap_err().to_string();
            assert!(
                e.contains(name) && e.contains("engine already declares"),
                "{user}: {e}"
            );
        }
    }

    #[test]
    fn include_cycle_and_nesting() {
        let dir = std::env::temp_dir().join(format!("ff_shader_contract_{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("a.glsl"), "A\n#include \"sub/b.glsl\"\n").unwrap();
        std::fs::write(
            dir.join("sub").join("b.glsl"),
            "B\n#include \"../a.glsl\"\n",
        )
        .unwrap();
        let err = resolve_includes(&dir.join("a.glsl"))
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("cycle") && err.contains("a.glsl") && err.contains("b.glsl"),
            "{err}"
        );
        std::fs::write(dir.join("sub").join("b.glsl"), "B\n").unwrap();
        assert_eq!(resolve_includes(&dir.join("a.glsl")).unwrap(), "A\nB\n");
        let missing = resolve_includes(&dir.join("nope.glsl"))
            .unwrap_err()
            .to_string();
        assert!(missing.contains("nope.glsl"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
