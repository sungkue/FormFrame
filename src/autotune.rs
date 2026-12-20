//! CLI layer around a job: `--override` fragments over a read-only scene, `--scope` outputs, `--final`, `--out-patch`,
//! `--allow`, and the `explore` sweep with `--pick-cell`. Lives above the library render path so library callers and
//! tests never touch the explore folder. Fork-join: every worker gets its own shard (sheet, cells).
use crate::contract_types::{ParamSpec, PatchFragment, atomic_write, shard_id_hex};
use crate::explore::{Outcome, axis_values, cell_size, explore, rejected_name, sheet_path};
use crate::image::Image;
use crate::img_decode::decode_png_rgba;
use crate::json::{J, arr, obj, parse, st};
use crate::override_merge::{check_patch, load_overrides, overlay};
use crate::{R, ext, fail, shader_contract};
use std::path::{Path, PathBuf};

/// Numeric job fields that are framing / bookkeeping, not look parameters.
const NOT_TUNABLE: &[&str] = &[
    "width",
    "height",
    "frame",
    "start_frame",
    "end_frame",
    "start",
    "end",
    "fps",
    "seed",
    "samples",
    "threads",
    "pos",
    "target",
    "fov_deg",
    "background",
];

/// One `--explore` axis: a dotted job path (array items by index, hook uniforms as `<field>.<uniform>`), with the
/// caller's values, or None for three around the current value.
pub(crate) struct Axis {
    pub name: String,
    pub values: Option<Vec<J>>,
}

/// `a,b=0.2:0.4:0.8` -> axes. A value parses as JSON, else it is a string (as `--override k=v`).
/// shortcut: values are split on ':', so a value cannot hold one; add another list syntax if paths need sweeping.
pub(crate) fn parse_axes(list: &str) -> R<Vec<Axis>> {
    list.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|item| {
            let Some((name, vals)) = item.split_once('=') else {
                return Ok(Axis {
                    name: item.to_string(),
                    values: None,
                });
            };
            let values: Vec<J> = vals
                .split(':')
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .map(|v| parse(v.as_bytes()).unwrap_or_else(|_| st(v)))
                .collect();
            if values.is_empty() {
                return fail(&format!(
                    "--explore {item}: no values after '='; accepted: name or name=v1:v2:.."
                ));
            }
            Ok(Axis {
                name: name.trim().to_string(),
                values: Some(values),
            })
        })
        .collect()
}

/// CLI options of the layer.
#[derive(Default)]
pub(crate) struct GateOpts {
    pub prefer: Option<String>,
    /// `--final`: replace the shot's existing output (moved aside until the render succeeds).
    pub is_final: bool,
    /// `--allow a,b`: added to a shot's `intent_allow`.
    pub allow: Vec<String>,
    /// `--scope name`: explicit worker shard; default is derived from the overridden param names.
    pub scope: Option<String>,
    /// `--override a.json,b.json,k=v`: fragments overlaid on the read-only scene.
    pub overrides: Option<String>,
    /// `--out-patch path`: export this worker's fragment (or the picked cell's) instead of editing scene.json.
    pub out_patch: Option<PathBuf>,
    /// `--pick-cell N`: with `--out-patch`, export cell N of this shard's last explore sheet; no render.
    pub pick_cell: Option<usize>,
    /// `--explore a[,b..]` / `formframe explore AXES JOB.json`: sweep these axes.
    pub explore: Option<Vec<Axis>>,
}

/// Sheets and cells live outside the working folder: `FORMFRAME_AUTOTUNE_DIR`, else `<temp>/formframe-autotune`.
/// Absolute, because explore cell outputs under it are rendered by the daemon, which resolves paths against its own cwd.
fn root_dir() -> R<PathBuf> {
    let dir = std::env::var_os("FORMFRAME_AUTOTUNE_DIR").filter(|d| !d.is_empty());
    Ok(std::path::absolute(dir.map_or_else(
        || std::env::temp_dir().join("formframe-autotune"),
        PathBuf::from,
    ))?)
}

/// Runs one job through the layer. `send` executes a job and returns the server response.
pub(crate) fn run(
    job: &J,
    job_path: Option<&Path>,
    opts: &GateOpts,
    send: &mut dyn FnMut(&J) -> R<J>,
) -> R<J> {
    let fragments = match &opts.overrides {
        Some(list) => load_overrides(list, opts.scope.as_deref().unwrap_or("inline"))?,
        None => Vec::new(),
    };
    let (mut patched, mut conflicts) = overlay(job, &fragments);
    if patched["op"] != job["op"] {
        return fail("--override cannot change the operation");
    }
    if job["dry_run"] == J::Bool(true) && patched["dry_run"] != J::Bool(true) {
        return fail("--override cannot disable dry_run");
    }
    if let Some(name) = opts.prefer.as_deref() {
        // Recommendations depend on overridden inputs; the second overlay keeps `--override` the winner.
        crate::recommend::apply(&mut patched, name)?;
        (patched, conflicts) = overlay(&patched, &fragments);
    }
    let dry = patched["dry_run"] == J::Bool(true);
    if dry && opts.pick_cell.is_some() {
        return fail("--pick-cell writes a patch and cannot be combined with dry_run");
    }
    let mut job = patched;
    if !fragments.is_empty() {
        crate::ops::resolve_overrides(&mut job)?;
    }
    // Fork workers and the join share one scene.json: a scoped shot writes `<stem>.<scope>.<ext>` unless output was overridden.
    let explicit_output = fragments
        .iter()
        .flat_map(|f| &f.params)
        .any(|(k, _)| k == "output");
    if !explicit_output
        && job["op"].s().ok() == Some("shot")
        && let (Ok(p), Some(scope)) = (job["output"].s(), opts.scope.as_deref())
    {
        job["output"] = st(&scoped_output(Path::new(p), scope).to_string_lossy());
    }
    if job["op"].s().ok() == Some("shot") {
        for code in &opts.allow {
            // a non-array intent_allow stays as written, for validation to refuse
            let _ = job["intent_allow"].push(st(code));
        }
    }
    let moved = if dry {
        Vec::new()
    } else {
        prepare_outputs(&job, job_path, opts)?
    };
    let res = gate(&job, job_path, opts, &fragments, send);
    for (orig, bak) in moved {
        // A run that wrote no new output (failed render, explore, pick-cell) gets the old one back.
        let _ = if orig.exists() {
            std::fs::remove_file(&bak)
        } else {
            std::fs::rename(&bak, &orig)
        };
    }
    let mut res = res?;
    if !conflicts.is_empty() {
        res["merge_conflicts"] = arr(conflicts.iter().map(|c| c.to_json()));
    }
    Ok(res)
}

/// `out.png` + scope `plume` -> `out.plume.png`; a png_seq directory without extension -> `out.plume`.
fn scoped_output(out: &Path, scope: &str) -> PathBuf {
    let stem = out.file_stem().unwrap_or_default().to_string_lossy();
    out.with_file_name(match out.extension() {
        Some(e) => format!("{stem}.{scope}.{}", e.to_string_lossy()),
        None => format!("{stem}.{scope}"),
    })
}

fn shot_paths(job: &J) -> Vec<PathBuf> {
    // A tracks-only shot has no primary image or video path.
    let mut paths: Vec<_> = crate::batch::side_outputs(job)
        .into_iter()
        .map(PathBuf::from)
        .collect();
    if !crate::shot::tracks_only(job)
        && let Ok(output) = job["output"].s()
    {
        let out = Path::new(output);
        let seq = crate::shot::output_ext(job).is_none();
        if !seq {
            paths.push(out.to_path_buf());
            for (i, pass) in job["passes"]
                .items()
                .unwrap_or_default()
                .iter()
                .enumerate()
                .skip(1)
            {
                if let Ok(p) = pass.s().and_then(|n| crate::shot::path(out, n, i)) {
                    paths.push(p);
                }
            }
        }
        paths.push(crate::shot::sheet_path(out, seq));
    }
    paths
}

/// Check the entire write set before moving a single file. Both --final and
/// --out-patch may replace files that the CLI has already finished reading.
fn prepare_outputs(job: &J, source: Option<&Path>, opts: &GateOpts) -> R<Vec<(PathBuf, PathBuf)>> {
    use crate::pal::paths::canonical_key;
    let render =
        job["op"].s().ok() == Some("shot") && opts.explore.is_none() && opts.pick_cell.is_none();
    let patch = opts
        .out_patch
        .as_deref()
        .filter(|_| render || opts.pick_cell.is_some());
    // Async shots return before they write and must keep the exists-check.
    let replace = render && opts.is_final && job["async"] != J::Bool(true);
    if !replace && patch.is_none() {
        return Ok(Vec::new());
    }
    let mut paths = if render { shot_paths(job) } else { Vec::new() };
    paths.retain(|p| patch.is_some() || p.is_file());
    let mut targets = std::collections::BTreeSet::new();
    for p in paths.iter().map(PathBuf::as_path).chain(patch) {
        if !targets.insert(canonical_key(p)?) {
            return fail(&format!("shot: duplicate output path: {}", p.display()));
        }
    }
    if targets.is_empty() {
        return Ok(Vec::new());
    }
    let inputs = crate::validate::collect_input_paths(job)?;
    let overrides = crate::override_merge::override_items(opts.overrides.as_deref().unwrap_or(""))
        .filter(|item| !item.contains('='))
        .map(Path::new);
    for p in source
        .into_iter()
        .chain(overrides)
        .chain(inputs.iter().map(|(_, s)| Path::new(s)))
    {
        if p.is_file() && targets.contains(&canonical_key(p)?) {
            return fail(&format!(
                "shot: output would replace input {}; choose a different output path",
                p.display()
            ));
        }
    }
    if !replace {
        return Ok(Vec::new());
    }
    let mut moved = Vec::new();
    for p in paths.into_iter().filter(|p| patch.is_none() || p.is_file()) {
        let mut bak = p.clone().into_os_string();
        bak.push(format!(".{}.bak", std::process::id()));
        // A file that cannot be moved stays put, and the shot's own exists-check refuses it.
        if !Path::new(&bak).exists() && std::fs::rename(&p, &bak).is_ok() {
            moved.push((p, PathBuf::from(bak)));
        }
    }
    Ok(moved)
}

/// Highest `N` among `dir/cell-N.patch.json`: the cell count of the shard's last sweep.
fn cell_count(dir: &Path) -> Option<usize> {
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter_map(|e| {
            e.file_name()
                .to_str()?
                .strip_prefix("cell-")?
                .strip_suffix(".patch.json")?
                .parse()
                .ok()
        })
        .max()
}

fn gate(
    job: &J,
    job_path: Option<&Path>,
    opts: &GateOpts,
    fragments: &[PatchFragment],
    send: &mut dyn FnMut(&J) -> R<J>,
) -> R<J> {
    let scene = scene_name(job, job_path);
    // A worker's own output path is plumbing, not part of the look it hands to the join.
    let worker_params: Vec<(String, J)> = fragments
        .iter()
        .flat_map(|f| f.params.iter().filter(|(k, _)| k != "output").cloned())
        .collect();
    let overridden: Vec<String> = worker_params.iter().map(|(k, _)| k.clone()).collect();
    let shard = shard_id_hex(&scene, opts.scope.as_deref(), &overridden);
    let scope = opts.scope.clone().unwrap_or_else(|| shard.clone());
    let root = &root_dir()?;
    let dir = root.join("explore").join(&shard);
    if let Some(cell) = opts.pick_cell {
        let Some(out) = &opts.out_patch else {
            return fail("--pick-cell needs --out-patch <path>");
        };
        let src = dir.join(format!("cell-{cell}.patch.json"));
        let bytes = std::fs::read(&src).map_err(|e| {
            let why = std::fs::read_to_string(dir.join(rejected_name(cell)));
            match (why, cell_count(&dir)) {
                (Ok(why), _) => format!("explore cell {cell} has no patch: {why}"),
                (_, Some(k)) if cell > k => format!(
                    "invalid cell {cell}: last explore sweep for this scene/scope has cells 1..={k}"
                ),
                (_, Some(_)) => {
                    format!("explore cell {cell} unreadable ({}): {e}", src.display())
                }
                (_, None) => {
                    "no explore sweep for this scene/scope yet; run explore first".to_string()
                }
            }
        })?;
        atomic_write(out, &bytes)?;
        return Ok(obj([(
            "result",
            obj([
                ("patch", st(&out.to_string_lossy())),
                ("cell", J::Num(cell as f64)),
            ]),
        )]));
    }
    if job["op"].s().ok() != Some("shot") || job["dry_run"] == J::Bool(true) {
        return send(job);
    }
    if let Some(axes) = &opts.explore {
        return run_explore(job, &dir, &sheet_path(root, &shard), &scope, axes, send);
    }
    let mut res = send(job)?;
    if let Some(out) = &opts.out_patch
        && res["error"] == J::Null
    {
        let frag = PatchFragment {
            scope,
            params: worker_params,
        };
        atomic_write(out, frag.to_json().dump().as_bytes())?;
        res["patch"] = st(&out.to_string_lossy());
    }
    Ok(res)
}

/// Declared hook params win; otherwise GLSL uniform reflection; otherwise every numeric job leaf with name heuristics.
/// Also returns the params the shot schema types as integers (sweep values are rounded for them).
fn tunable_specs(job: &J) -> R<(Vec<ParamSpec>, Vec<String>)> {
    let mut specs = Vec::new();
    if let Some(reg) = ext::current() {
        for h in reg.render_hooks() {
            let field = h.shot_field();
            if job[field] == J::Null {
                continue;
            }
            let declared = h.tunable().params();
            let found = match h.glsl_source() {
                Some(src) if declared.is_empty() => shader_contract::infer_params(src, &job[field]),
                _ => declared,
            };
            specs.extend(found.into_iter().map(|mut s| {
                if let Ok(v) = job[field][s.name.as_str()].f() {
                    s.default = v as f32;
                }
                s.name = format!("{field}.{}", s.name);
                s
            }));
        }
    }
    let schema = crate::discovery::describe_op("shot", None, false).ok();
    let mut integers = Vec::new();
    let mut leaves = Vec::new();
    numeric_leaves(job, "", &mut leaves);
    for (name, v) in leaves {
        if !specs.iter().any(|s| s.name == name) {
            let mut s = shader_contract::heuristic(
                name.rsplit('.').next().unwrap_or(&name),
                Some(v as f64),
            );
            (s.name, s.default) = (name.clone(), v); // keep the real current value, even outside the heuristic range
            // Widen the heuristic range so the sweep can still move both ways around an out-of-range value.
            if v > s.max {
                s.max = v * 4.0;
            }
            if v < s.min {
                s.min = if v > 0.0 {
                    v / 4.0
                } else {
                    v - (s.max - s.min)
                };
            }
            s.jnd_step = s
                .jnd_step
                .max(if s.log_scale { 0.1 * v.abs() } else { 0.0 });
            // The shot schema's own limits win, so no sweep cell is rejected by validation (e.g. ink_wash.bands <= 12).
            if let Some(b) = schema.as_ref().and_then(|d| schema_bounds(d, &name)) {
                (s.min, s.max) = (s.min.max(b.min), s.max.min(b.max));
                if s.min > s.max {
                    (s.min, s.max) = (b.min.max(v.min(s.max)), b.max.min(v.max(s.min)));
                }
                if b.integer {
                    s.jnd_step = s.jnd_step.max(1.0);
                    integers.push(name.clone());
                }
            }
            specs.push(s);
        }
    }
    Ok((specs, integers))
}

struct Bounds {
    min: f32,
    max: f32,
    integer: bool,
}

/// Numeric limits of a dotted shot field from `tool describe --op shot` (follows `$ref`, `oneOf`, array `items`).
fn schema_bounds(desc: &J, path: &str) -> Option<Bounds> {
    let deref = |n: &J| -> J {
        match n["$ref"].s().ok().and_then(|r| r.strip_prefix("#/$defs/")) {
            Some(name) => desc["$defs"][name].clone(),
            None => n.clone(),
        }
    };
    // Picks the oneOf variant of the wanted JSON type ("object", "array" or a number type).
    let variant = |n: J, want: &[&str]| -> J {
        let n = deref(&n);
        match n["oneOf"].items() {
            Ok(vs) => vs
                .iter()
                .map(&deref)
                .find(|v| v["type"].s().is_ok_and(|t| want.contains(&t)))
                .unwrap_or(n.clone()),
            Err(_) => n,
        }
    };
    let mut node = desc["schema"].clone();
    for seg in path.split('.') {
        node = if seg.parse::<usize>().is_ok() {
            variant(node, &["array"])["items"].clone()
        } else {
            variant(node, &["object"])["properties"][seg].clone()
        };
        if node == J::Null {
            return None;
        }
    }
    let leaf = variant(node, &["number", "integer"]);
    let num = |k: &str| leaf[k].f().ok().map(|x| x as f32);
    let min = num("minimum").or_else(|| num("exclusiveMinimum").map(|x| x + 1e-3));
    let max = num("maximum").or_else(|| num("exclusiveMaximum").map(|x| x - 1e-3));
    let integer = leaf["type"].s().ok() == Some("integer");
    (min.is_some() || max.is_some() || integer).then(|| Bounds {
        min: min.unwrap_or(f32::MIN),
        max: max.unwrap_or(f32::MAX),
        integer,
    })
}

fn unknown_axis(name: &str, specs: &[ParamSpec]) -> Box<dyn std::error::Error + Send + Sync> {
    let names: Vec<&str> = specs.iter().take(12).map(|s| s.name.as_str()).collect();
    format!(
        "unknown --explore axis {name}: no numeric value there to sweep around; give values (name=v1:v2:..) or one of: {}",
        names.join(", ")
    )
    .into()
}

fn numeric_leaves(j: &J, path: &str, out: &mut Vec<(String, f32)>) {
    let key = |k: &str| {
        if path.is_empty() {
            k.to_string()
        } else {
            format!("{path}.{k}")
        }
    };
    match j {
        J::Num(v) if !path.is_empty() => out.push((path.to_string(), *v as f32)),
        J::Obj(m) => {
            for (k, v) in m {
                if !NOT_TUNABLE.contains(&k.as_str()) {
                    numeric_leaves(v, &key(k), out);
                }
            }
        }
        J::Arr(a) => {
            for (i, v) in a.iter().enumerate() {
                numeric_leaves(v, &key(&i.to_string()), out);
            }
        }
        _ => {}
    }
}

fn scene_name(job: &J, job_path: Option<&Path>) -> String {
    match job_path {
        Some(p) => p.to_string_lossy().into_owned(),
        None => Path::new(job["output"].s().unwrap_or("stdin"))
            .file_stem()
            .map_or("stdin".into(), |s| s.to_string_lossy().into_owned()),
    }
}

/// The first PNG a shot response lists, decoded; None when there is none or this process cannot read it.
fn thumb(res: &J) -> Option<Image> {
    let png = res["result"]["outputs"]
        .items()
        .ok()?
        .iter()
        .filter_map(|o| o.s().ok())
        .find(|p| p.to_ascii_lowercase().ends_with(".png"))?;
    let d = decode_png_rgba(&std::fs::read(png).ok()?).ok()?;
    let mut img = Image::new(d.w, d.h);
    img.rgb = d
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|&[r, g, b, _]| [r, g, b])
        .collect();
    Some(img)
}

/// Each axis with its values: the caller's as given, else `explore::axis_values` around the current value on the
/// range `tunable_specs` infers (whole values for integer fields), written in the shortest form that is the same f32.
fn resolve(job: &J, axes: &[Axis]) -> R<Vec<(String, Vec<J>)>> {
    let (specs, integers) = if axes.iter().any(|a| a.values.is_none()) {
        // Axes may also name fields the look_preset fills: cells patch only the axes into the raw job,
        // and the preset merges under them.
        tunable_specs(crate::film::apply_look_preset(job)?.as_ref())?
    } else {
        Default::default()
    };
    axes.iter()
        .map(|a| {
            let values = match &a.values {
                Some(v) => v.clone(),
                None => {
                    let spec = specs
                        .iter()
                        .find(|s| s.name == a.name)
                        .ok_or_else(|| unknown_axis(&a.name, &specs))?;
                    let whole = integers.contains(&a.name);
                    axis_values(spec, spec.default)
                        .iter()
                        .map(|&v| {
                            let v = if whole { v.round() } else { v };
                            J::Num(v.to_string().parse().unwrap_or(v as f64))
                        })
                        .collect()
                }
            };
            Ok((a.name.clone(), values))
        })
        .collect()
}

fn run_explore(
    job: &J,
    dir: &Path,
    sheet: &Path,
    scope: &str,
    axes: &[Axis],
    send: &mut dyn FnMut(&J) -> R<J>,
) -> R<J> {
    if let Some(path) = crate::shot::TRACK_OUTPUTS
        .into_iter()
        .filter_map(|k| job[k].s().ok())
        .chain(crate::shot::sidecars(job))
        .next()
    {
        return fail(&format!(
            "explore cells would share output {path}; remove track, probe_json and subtitle output paths for the sweep"
        ));
    }
    let axes = resolve(job, axes)?;
    // An earlier sweep's cells would trip the shot's exists-check and leave stale patches for --pick-cell.
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir)?;
    let tile = cell_size(
        job["width"].f().unwrap_or(960.0),
        job["height"].f().unwrap_or(540.0),
        axes.first().map_or(1, |(_, v)| v.len()),
    );
    // shortcut: cells render one after another through `send` (FnMut, one connection at a time); render them
    // concurrently when `send` can be shared across threads.
    let mut eval = |n: usize, params: &[(String, J)]| -> (Outcome, Option<Image>) {
        // The cell renders exactly job + its exported patch (the axis values), after the patch rule passes.
        let mut j = match check_patch(job, params, &crate::validate::request) {
            Ok(j) => j,
            Err(why) => return (Outcome::Rejected(why), None),
        };
        j["width"] = J::Num(tile.0 as f64);
        j["height"] = J::Num(tile.1 as f64);
        j["output"] = st(&dir.join(format!("cell-{n}.png")).to_string_lossy());
        match send(&j) {
            Err(e) => (Outcome::Failed(e.to_string()), None),
            Ok(res) => match res["error"].s() {
                Ok(e) => (Outcome::Failed(e.to_string()), None),
                Err(_) => {
                    let probe = res["result"]["probe"].clone();
                    let adjusted = res["adjusted"].clone();
                    (Outcome::Rendered { probe, adjusted }, thumb(&res))
                }
            },
        }
    };
    let result = explore(&axes, tile, &mut eval);
    if let Some(parent) = sheet.parent() {
        std::fs::create_dir_all(parent)?;
    }
    result.sheet.save(sheet)?;
    // Every cell is exported as a fragment so `--pick-cell N --out-patch P` never needs to edit scene.json.
    result.write_cell_patches(dir, scope)?;
    Ok(obj([(
        "result",
        obj([(
            "auto_explore",
            result.to_json(&sheet.to_string_lossy(), &dir.to_string_lossy()),
        )]),
    )]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ext::{ExtensionRegistry, PreparedRenderShot, RenderPassHook, with_test_registry};

    /// Stand-in for a Pro exhaust pass (e.g. cosmos): plain GLSL, no @param / @mask, no TunableDomain impl.
    struct Exhaust(&'static str);
    impl RenderPassHook for Exhaust {
        fn name(&self) -> &str {
            "exhaust"
        }
        fn shot_field(&self) -> &str {
            "exhaust_glow"
        }
        fn prepare_shot(&self, _job: &J) -> R<Option<Box<dyn PreparedRenderShot>>> {
            Ok(None)
        }
        fn glsl_source(&self) -> Option<&str> {
            Some(self.0)
        }
    }
    const GLSL: &str = "uniform float time;\nuniform float glow_gain;\nuniform float falloff_exp;\nvoid main() { float a = glow_gain * pow(time, falloff_exp); }\n";

    fn job() -> J {
        parse(br#"{"op":"shot","model":"m.glb","width":64,"height":64,"exhaust_glow":{"glow_gain":3.0,"falloff_exp":2.0},"bloom":{"intensity":0.45}}"#).unwrap()
    }

    #[test]
    fn undeclared_hook_glsl_is_reflected() {
        let mut reg = ExtensionRegistry::new();
        reg.register_render(Exhaust(GLSL));
        let j = shot_to(Path::new("o.png"));
        with_test_registry(reg, || {
            let (specs, _) = tunable_specs(&j).unwrap();
            let gain = specs
                .iter()
                .find(|s| s.name == "exhaust_glow.glow_gain")
                .expect("reflected uniform");
            assert!(gain.log_scale && gain.default == 3.0);
            assert!(!specs.iter().any(|s| s.name.ends_with("time")));
            assert!(
                specs.iter().any(|s| s.name == "bloom.intensity"),
                "job leaves are tunable too"
            );
        });
    }

    #[test]
    fn explore_axes_take_the_callers_values() {
        let a = parse_axes(
            "bloom.intensity, look_preset=cine_golden_hour:studio_pbr ,exposure=0.5:1:2",
        )
        .unwrap();
        assert_eq!(a.len(), 3);
        assert!(a[0].name == "bloom.intensity" && a[0].values.is_none());
        assert_eq!(a[1].name, "look_preset");
        assert_eq!(
            a[1].values.as_deref(),
            Some(&[st("cine_golden_hour"), st("studio_pbr")][..])
        );
        assert_eq!(
            a[2].values.as_deref(),
            Some(&[J::Num(0.5), J::Num(1.0), J::Num(2.0)][..])
        );
        assert!(parse_axes("exposure=").is_err());
        // given values need no inferred range: any path the job can take is an axis
        let j =
            parse(br#"{"op":"shot","model":"m.glb","output":"o.png","exposure":0.58}"#).unwrap();
        let axes = resolve(&j, &parse_axes("vignette=0:0.5,exposure").unwrap()).unwrap();
        assert_eq!(axes[0].1, vec![J::Num(0.0), J::Num(0.5)]);
        assert!(resolve(&j, &parse_axes("vignette").unwrap()).is_err());
    }

    #[test]
    fn exposure_sweeps_one_stop_each_way() {
        // #AN: exposure 0.58 used to sweep 0.145 / 2.12 / 4.10 (a linear exponent axis from 0.145 to 12)
        let j = parse(br#"{"op":"shot","model":"m.glb","output":"o.png","exposure":0.58,"bloom":{"intensity":0.4}}"#)
            .unwrap();
        let axes = resolve(&j, &parse_axes("exposure").unwrap()).unwrap();
        let v: Vec<f64> = axes[0].1.iter().map(|x| x.f().unwrap()).collect();
        assert!(
            (v[0] - 0.29).abs() < 1e-5 && v[1] == 0.58 && (v[2] - 1.16).abs() < 1e-5,
            "{v:?}"
        );
    }

    #[test]
    fn param_paths_round_trip_into_the_job() {
        let mut j = job();
        let mut leaves = Vec::new();
        numeric_leaves(&j, "", &mut leaves);
        assert!(leaves.iter().all(|(n, _)| n != "width"));
        crate::override_merge::set_path(&mut j, "exhaust_glow.glow_gain", J::Num(1.5));
        assert_eq!(j["exhaust_glow"]["glow_gain"].f().unwrap(), 1.5);
    }

    #[test]
    fn schema_limits_bound_job_leaves() {
        let (specs, integers) = tunable_specs(&job()).unwrap();
        let radius = parse(br#"{"op":"shot","bloom":{"radius":40,"intensity":0.45}}"#).unwrap();
        let (rs, ri) = tunable_specs(&radius).unwrap();
        let r = rs.iter().find(|s| s.name == "bloom.radius").unwrap();
        assert!(r.min >= 1.0, "{r:?}");
        assert_eq!(ri, vec!["bloom.radius".to_string()]);
        // a schema maximum bounds the sweep (the heuristic alone reaches 4 x 10)
        let bands = parse(br#"{"op":"shot","ink_wash":{"bands":10}}"#).unwrap();
        let (bs, bi) = tunable_specs(&bands).unwrap();
        let b = bs.iter().find(|s| s.name == "ink_wash.bands").unwrap();
        assert!(b.max <= 12.0 && b.min >= 2.0, "{b:?}");
        assert_eq!(bi, vec!["ink_wash.bands".to_string()]);
        let i = specs.iter().find(|s| s.name == "bloom.intensity").unwrap();
        assert!(i.min >= 0.0);
        assert!(integers.is_empty());
    }

    fn temp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ff_gate_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn shot_to(out: &Path) -> J {
        let mut j = job();
        j["output"] = st(&out.to_string_lossy());
        j
    }

    #[test]
    fn cli_allow_codes_join_the_shots_intent_allow() {
        let mut sent = Vec::new();
        let mut send = |j: &J| -> R<J> {
            sent.push(j["intent_allow"].clone());
            Ok(obj([("result", obj([]))]))
        };
        let opts = GateOpts {
            allow: vec!["clipped".into()],
            ..Default::default()
        };
        let mut j = shot_to(Path::new("o.png"));
        run(&j, None, &opts, &mut send).unwrap();
        j["intent_allow"] = arr([st("black")]);
        run(&j, None, &opts, &mut send).unwrap();
        assert_eq!(
            sent,
            vec![arr([st("clipped")]), arr([st("black"), st("clipped")])]
        );
    }

    #[test]
    fn preferences_are_computed_from_the_overridden_job() {
        let j = parse(br#"{"op":"shot","output":"o.png","direct":{"physics":{"contacts":false,"floor":false}},"vfx_combustion":{"pos":[0,0,0]}}"#).unwrap();
        let sent = |prefer: &str, overrides: &str| {
            let mut sent = J::Null;
            let opts = GateOpts {
                prefer: Some(prefer.into()),
                overrides: Some(overrides.into()),
                ..Default::default()
            };
            run(&j, None, &opts, &mut |j| {
                sent = j.clone();
                Ok(obj([("result", obj([]))]))
            })
            .unwrap();
            sent
        };
        let quality = sent("quality", "vfx_combustion.resolution=128");
        assert_eq!(quality["vfx_combustion"]["steps"], J::Num(384.0));
        // enabling contacts must lift the coarse contact-free substeps
        let speed = sent("speed", "direct.physics.contacts=true");
        assert_eq!(speed["direct"]["physics"]["substeps"], J::Num(4.0));
        let explicit = sent("speed", "direct.physics.substeps=3");
        assert_eq!(explicit["direct"]["physics"]["substeps"], J::Num(3.0));
    }

    #[test]
    fn scoped_shot_writes_beside_the_original_unless_output_is_overridden() {
        let d = temp("scope");
        let out = d.join("scene.png");
        let mut sent = Vec::new();
        let mut send = |j: &J| -> R<J> {
            sent.push(j["output"].s()?.to_string());
            Ok(obj([("result", obj([]))]))
        };
        let mut opts = GateOpts {
            scope: Some("plume".into()),
            ..Default::default()
        };
        run(&shot_to(&out), None, &opts, &mut send).unwrap();
        let explicit = d.join("mine.png").to_string_lossy().into_owned();
        opts.overrides = Some(format!("output={explicit}"));
        run(&shot_to(&out), None, &opts, &mut send).unwrap();
        assert_eq!(
            sent,
            vec![
                d.join("scene.plume.png").to_string_lossy().into_owned(),
                explicit
            ]
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn overridden_tracks_and_inputs_are_resolved_before_daemon_dispatch() {
        let opts = GateOpts {
            overrides: Some("trajectory_out=path.json,events_out=hits.json,model=ball.glb".into()),
            ..Default::default()
        };
        run(&job(), None, &opts, &mut |j| {
            for (k, path) in [
                ("trajectory_out", "path.json"),
                ("events_out", "hits.json"),
                ("model", "ball.glb"),
            ] {
                assert_eq!(Path::new(j[k].s()?), std::path::absolute(path)?);
            }
            Ok(obj([("result", obj([]))]))
        })
        .unwrap();
    }

    #[test]
    fn final_and_out_patch_cannot_replace_inputs_or_each_other() {
        let d = temp("protect");
        let scene = d.join("job.json");
        let model = d.join("ball.glb");
        let patch = d.join("settings.json");
        let track = d.join("track.json");
        for p in [&scene, &model, &patch, &track] {
            std::fs::write(p, "{}").unwrap();
        }
        let mut j = job();
        j["passes"] = arr([]);
        j["model"] = st(&model.to_string_lossy());
        j["trajectory_out"] = st(&track.to_string_lossy());
        for (dest, out_patch) in [
            (&scene, None),
            (&patch, None),
            (&model, None),
            (&track, Some(&scene)),
            (&track, Some(&model)),
            (&track, Some(&track)),
        ] {
            j["state_out"] = if out_patch.is_none() {
                st(&dest.to_string_lossy())
            } else {
                J::Null
            };
            let opts = GateOpts {
                is_final: out_patch.is_none(),
                overrides: Some(patch.to_string_lossy().into_owned()),
                out_patch: out_patch.cloned(),
                ..Default::default()
            };
            let err = run(&j, Some(&scene), &opts, &mut |_| {
                panic!("must refuse before dispatch")
            })
            .unwrap_err();
            assert!(err.to_string().contains("output"), "{err}");
            for p in [&scene, &model, &patch, &track] {
                assert_eq!(std::fs::read(p).unwrap(), b"{}");
            }
        }
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 4);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn final_replaces_an_existing_output_and_a_failed_render_keeps_it() {
        let d = temp("final");
        let out = d.join("scene.png");
        std::fs::write(&out, "old").unwrap();
        let opts = GateOpts {
            is_final: true,
            ..Default::default()
        };
        let mut failing = |_: &J| -> R<J> { fail("render failed") };
        assert!(run(&shot_to(&out), None, &opts, &mut failing).is_err());
        assert_eq!(std::fs::read_to_string(&out).unwrap(), "old");
        let mut render = |j: &J| -> R<J> {
            let p = Path::new(j["output"].s()?);
            assert!(!p.exists(), "the shot must not see the old output");
            std::fs::write(p, "new")?;
            Ok(obj([("result", obj([]))]))
        };
        run(&shot_to(&out), None, &opts, &mut render).unwrap();
        assert_eq!(std::fs::read_to_string(&out).unwrap(), "new");
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1, "no backup left");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn pick_cell_reports_the_last_sweep_range() {
        let d = temp("pick");
        let scene = d.join("scene.json");
        let opts = |cell| GateOpts {
            scope: Some("t".into()),
            pick_cell: Some(cell),
            out_patch: Some(d.join("picked.json")),
            ..Default::default()
        };
        let mut send = |_: &J| -> R<J> { fail("pick-cell must not render") };
        let err = run(&job(), Some(scene.as_path()), &opts(2), &mut send).unwrap_err();
        assert_eq!(
            err.to_string(),
            "no explore sweep for this scene/scope yet; run explore first"
        );
        let shard = shard_id_hex(&scene.to_string_lossy(), Some("t"), &[]);
        let cells = root_dir().unwrap().join("explore").join(shard);
        std::fs::create_dir_all(&cells).unwrap();
        for n in 1..=3 {
            std::fs::write(cells.join(format!("cell-{n}.patch.json")), "{}").unwrap();
        }
        let err = run(&job(), Some(scene.as_path()), &opts(5), &mut send).unwrap_err();
        assert_eq!(
            err.to_string(),
            "invalid cell 5: last explore sweep for this scene/scope has cells 1..=3"
        );
        run(&job(), Some(scene.as_path()), &opts(2), &mut send).unwrap();
        assert_eq!(
            std::fs::read_to_string(d.join("picked.json")).unwrap(),
            "{}"
        );
        let _ = std::fs::remove_dir_all(&cells);
        let _ = std::fs::remove_dir_all(&d);
    }
}
