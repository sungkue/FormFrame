//! CLI-layer zero-config gate around `shot`: shader check + reflection, ledger verdicts, auto 3x3 explore, frame probe.
//! Lives above the library render path so library callers and tests never touch `tmp/`.
//! Fork-join: every worker gets its own shard (ledger, sheets, cells); `--override` fragments overlay a read-only scene.
use crate::contract_types::{
    LedgerVerdict, ParamSpec, PatchFragment, ProbeReport, ProbeViolation, RenderAttempt,
    atomic_write, shard_id_hex,
};
use crate::explore::{CellEval, explore, sheet_path};
use crate::image::Image;
use crate::img_decode::decode_png_rgba;
use crate::json::{J, arr, obj, st};
use crate::ledger::{SessionLedger, compute_structure_hash, ledger_path, scene_key};
use crate::override_merge::{load_overrides, overlay, set_path};
use crate::{R, ext, fail, probe, shader_contract};
use std::path::{Path, PathBuf};

/// Long edge of a coarse-proxy explore cell (sheet tiles are 256 px wide).
const PROXY_EDGE: f64 = 256.0;
/// Shards idle longer than this are pruned on the next run.
const STALE: std::time::Duration = std::time::Duration::from_secs(3600);
/// Numeric job fields that are framing / bookkeeping, not look parameters.
const NOT_TUNABLE: &[&str] = &[
    "width",
    "height",
    "frame",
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

/// CLI options of the gate.
#[derive(Default)]
pub(crate) struct GateOpts {
    /// `--final`: skip ledger verdicts and render once.
    pub is_final: bool,
    /// `--allow a,b`: probe codes the author declared intentional.
    pub allow: Vec<String>,
    /// `--scope name`: explicit worker shard; default is derived from the overridden param names.
    pub scope: Option<String>,
    /// `--override a.json,b.json,k=v`: fragments overlaid on the read-only scene.
    pub overrides: Option<String>,
    /// `--out-patch path`: export this worker's fragment (or the picked cell's) instead of editing scene.json.
    pub out_patch: Option<PathBuf>,
    /// `--pick-cell N`: with `--out-patch`, export cell N of this shard's last explore sheet; no render.
    pub pick_cell: Option<usize>,
    /// `--explore a[,b]` / `formframe explore a[,b] JOB.json`: sweep these params now, without cold renders first.
    pub explore: Option<Vec<String>>,
    /// `--no-autotune` (or `FORMFRAME_NO_AUTOTUNE=1`): plain render, no ledger, probe or auto sweep.
    pub no_autotune: bool,
}

/// Ledger, sheets and checkpoints live outside the working folder: `FORMFRAME_AUTOTUNE_DIR`, else `<temp>/formframe-autotune`.
/// Absolute, because explore cell outputs under it are rendered by the daemon, which resolves paths against its own cwd.
fn root_dir() -> R<PathBuf> {
    let dir = std::env::var_os("FORMFRAME_AUTOTUNE_DIR").filter(|d| !d.is_empty());
    Ok(std::path::absolute(dir.map_or_else(
        || std::env::temp_dir().join("formframe-autotune"),
        PathBuf::from,
    ))?)
}

fn env_flag(name: &str) -> bool {
    std::env::var(name).is_ok_and(|v| !v.is_empty() && v != "0")
}

/// Drops shards idle for over an hour: ledger, explore dir, sheets, and stray temp files.
fn prune_stale(root: &Path) {
    let stale = |p: &Path| {
        p.metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > STALE)
    };
    let Ok(entries) = std::fs::read_dir(root.join("ledger")) else {
        return;
    };
    let explore = root.join("explore");
    for p in entries.flatten().map(|e| e.path()).filter(|p| stale(p)) {
        let _ = std::fs::remove_file(&p);
        let Some(shard) = p
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.strip_suffix(".json"))
        else {
            continue;
        };
        let _ = std::fs::remove_dir_all(explore.join(shard));
        let prefix = format!("sheet_{shard}_");
        for sheet in std::fs::read_dir(&explore).into_iter().flatten().flatten() {
            if sheet.file_name().to_string_lossy().starts_with(&prefix) {
                let _ = std::fs::remove_file(sheet.path());
            }
        }
    }
}

/// Runs one job through the gate. `send` executes a job and returns the server response.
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
    let (job, conflicts) = overlay(job, &fragments);
    let mut res = gate(&job, job_path, opts, &fragments, send)?;
    if !conflicts.is_empty() {
        res["merge_conflicts"] = arr(conflicts.iter().map(|c| c.to_json()));
    }
    Ok(res)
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
    let axes: Vec<String> = worker_params.iter().map(|(k, _)| k.clone()).collect();
    let shard = shard_id_hex(&scene, opts.scope.as_deref(), &axes);
    let scope = opts.scope.clone().unwrap_or_else(|| shard.clone());
    let root = &root_dir()?;
    let dir = root.join("explore").join(&shard);
    if let Some(cell) = opts.pick_cell {
        let Some(out) = &opts.out_patch else {
            return fail("--pick-cell needs --out-patch <path>");
        };
        let src = dir.join(format!("cell-{cell}.patch.json"));
        let bytes = std::fs::read(&src).map_err(|e| {
            format!(
                "no explore cell {cell} for this scene/scope ({}): {e}",
                src.display()
            )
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
    let export = |res: &mut J| -> R<()> {
        if let Some(out) = &opts.out_patch {
            let frag = PatchFragment {
                scope: scope.clone(),
                params: worker_params.clone(),
            };
            atomic_write(out, frag.to_json().dump().as_bytes())?;
            res["patch"] = st(&out.to_string_lossy());
        }
        Ok(())
    };
    if opts.explore.is_none() && (opts.no_autotune || env_flag("FORMFRAME_NO_AUTOTUNE")) {
        let mut res = send(job)?;
        export(&mut res)?;
        return Ok(res);
    }
    prune_stale(root);
    let mut allow = opts.allow.clone();
    if let Ok(codes) = job["intent_allow"].items() {
        allow.extend(codes.iter().filter_map(|c| c.s().ok()).map(String::from));
    }
    let job = &mut job.clone();
    if !allow.is_empty() {
        // shot judges the probe itself, so the CLI --allow codes travel with the job.
        job["intent_allow"] = arr(allow.iter().map(|c| st(c)));
    }
    let job = &*job;
    let (specs, integers) = tunable_specs(job)?;
    let hash = structure_hash(job);
    let params: Vec<(String, f32)> = specs.iter().map(|s| (s.name.clone(), s.default)).collect();
    let key = scene_key(&scene);
    let ledger_file = ledger_path(root, &shard);
    let mut book = SessionLedger::load(&ledger_file)?;
    let explore_axes: Option<Vec<ParamSpec>> = match &opts.explore {
        Some(names) => Some(
            names
                .iter()
                .map(|n| {
                    specs
                        .iter()
                        .find(|s| &s.name == n)
                        .cloned()
                        .ok_or_else(|| unknown_axis(n, &specs))
                })
                .collect::<R<_>>()?,
        ),
        None if opts.is_final => None,
        None => match book.check(&key, hash, &params, &specs) {
            LedgerVerdict::Proceed => None,
            LedgerVerdict::AutoEscalateExplore { axes, .. } => Some(
                axes.iter()
                    .filter_map(|a| specs.iter().find(|s| &s.name == a).cloned())
                    .collect(),
            ),
            LedgerVerdict::SubJndLocked { best_step, reason } => {
                return Ok(locked("sub_jnd", best_step, &reason, &dir));
            }
            LedgerVerdict::OscillationLocked { best_step, reason } => {
                return Ok(locked("oscillation", best_step, &reason, &dir));
            }
        },
    };
    if let Some(axis_specs) = explore_axes {
        let sheet = sheet_path(root, &shard, book.steps(&key));
        let res = run_explore(
            job,
            &dir,
            &sheet,
            &scope,
            &params,
            &axis_specs,
            &integers,
            send,
        )?;
        book.mark_explored(&key, hash);
        book.save(&ledger_file)?;
        return Ok(res);
    }
    let mut res = send(job)?;
    export(&mut res)?;
    let Some(png) = first_png(&res) else {
        return Ok(res);
    };
    // An output this process cannot read (e.g. a server-relative path) skips the probe instead of failing the render.
    let Ok(frame) = load_frame(&png) else {
        return Ok(res);
    };
    let report = shot_report(&res, &specs).unwrap_or_default();
    if !report.suggested_patches.is_empty() {
        res["suggested_patches"] = report.to_json()["suggested_patches"].clone();
    }
    // An identical re-render is not a tuning step: recording it would log a zero residual and lock the next real change.
    if book.last_params(&key) == Some(params.as_slice())
        && book.last_structure_hash(&key) == Some(hash)
    {
        return Ok(res);
    }
    let prev = book.steps(&key);
    let residual = load_frame(&dir.join(format!("step-{prev}.png")))
        .ok()
        .and_then(|p| residual(&p, &frame));
    let step = book.record(RenderAttempt {
        scene_key: key.clone(),
        structure_hash: hash,
        params,
        residual,
        objective: luma_contrast(&frame),
        side_effect: report.violations.iter().map(|v| v.score).sum(),
    });
    std::fs::create_dir_all(&dir)?;
    if step == prev {
        // History was trimmed from the front: shift checkpoints so step-N keeps matching ledger step N.
        for n in 2..=step {
            let _ = std::fs::rename(
                dir.join(format!("step-{n}.png")),
                dir.join(format!("step-{}.png", n - 1)),
            );
        }
    }
    std::fs::copy(&png, dir.join(format!("step-{step}.png")))?;
    book.save(&ledger_file)?;
    Ok(res)
}

/// Declared hook params win; otherwise GLSL reflection; otherwise every numeric job leaf with name heuristics.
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
                Some(src) => {
                    let check = shader_contract::shader_check_source(src, &job[field]);
                    if let Some(e) = check
                        .errors
                        .iter()
                        .find(|e| !e.starts_with("unused uniform"))
                    {
                        return fail(&format!("shader-check {field}: {e}"));
                    }
                    if declared.is_empty() {
                        check.params
                    } else {
                        declared
                    }
                }
                None => declared,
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
            // The shot schema's own limits win, so no sweep cell is rejected by validation (e.g. bloom.radius <= 64).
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
        "unknown --explore axis {name}; tunable: {}",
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

fn first_png(res: &J) -> Option<PathBuf> {
    res["result"]["outputs"]
        .items()
        .ok()?
        .iter()
        .filter_map(|o| o.s().ok())
        .find(|p| p.to_ascii_lowercase().ends_with(".png"))
        .map(PathBuf::from)
}

struct Frame {
    w: usize,
    h: usize,
    rgba: Vec<u8>,
}

fn load_frame(p: &Path) -> R<Frame> {
    let d = decode_png_rgba(&std::fs::read(p)?)?;
    Ok(Frame {
        w: d.w,
        h: d.h,
        rgba: d.rgba,
    })
}

/// The shot's own probe verdict (judged in-process on its frame buffers) plus patches for the tunable params.
fn shot_report(res: &J, specs: &[ParamSpec]) -> Option<ProbeReport> {
    let violations = probe::parse_violations(&res["result"]["probe"])?;
    let params: Vec<(ParamSpec, f32)> = specs.iter().map(|s| (s.clone(), s.default)).collect();
    let suggested_patches = probe::suggest_patches(&violations, &params);
    Some(ProbeReport {
        violations,
        suggested_patches,
    })
}

fn residual(a: &Frame, b: &Frame) -> Option<f32> {
    (a.w == b.w && a.h == b.h).then(|| {
        let sum: u64 = a
            .rgba
            .iter()
            .zip(&b.rgba)
            .map(|(x, y)| x.abs_diff(*y) as u64)
            .sum();
        sum as f32 / (a.rgba.len().max(1) as f32 * 255.0)
    })
}

/// Visibility objective: luma standard deviation in [0,1].
fn luma_contrast(f: &Frame) -> f32 {
    let l: Vec<f32> = f
        .rgba
        .chunks_exact(4)
        .map(|p| (0.2126 * p[0] as f32 + 0.7152 * p[1] as f32 + 0.0722 * p[2] as f32) / 255.0)
        .collect();
    let n = l.len().max(1) as f32;
    let m = l.iter().sum::<f32>() / n;
    (l.iter().map(|x| (x - m) * (x - m)).sum::<f32>() / n).sqrt()
}

fn locked(kind: &str, best_step: u32, reason: &str, dir: &Path) -> J {
    let checkpoint = dir.join(format!("step-{best_step}.png"));
    obj([(
        "result",
        obj([
            ("locked", st(kind)),
            ("best_step", J::Num(best_step as f64)),
            ("checkpoint", st(&checkpoint.to_string_lossy())),
            ("reason", st(reason)),
            ("hint", st("accept the checkpoint; --final forces a render")),
        ]),
    )])
}

/// Numbers masked, output path dropped: only formula / layer / layout edits change it. Hook GLSL is included.
fn structure_hash(job: &J) -> u64 {
    let mut j = job.clone();
    if let J::Obj(m) = &mut j {
        m.remove("output");
    }
    let mut text = j.dump();
    if let Some(reg) = ext::current() {
        for h in reg.render_hooks() {
            if job[h.shot_field()] != J::Null {
                text.push_str(h.glsl_source().unwrap_or(""));
            }
        }
    }
    compute_structure_hash(&text)
}

#[allow(clippy::too_many_arguments)]
fn run_explore(
    job: &J,
    dir: &Path,
    sheet: &Path,
    scope: &str,
    base: &[(String, f32)],
    axes: &[ParamSpec],
    integers: &[String],
    send: &mut dyn FnMut(&J) -> R<J>,
) -> R<J> {
    std::fs::create_dir_all(dir)?;
    let snap = |name: &str, v: f32| {
        if integers.iter().any(|n| n == name) {
            v.round()
        } else {
            v
        }
    };
    let (w, h) = (
        job["width"].f().unwrap_or(960.0),
        job["height"].f().unwrap_or(540.0),
    );
    let s = (PROXY_EDGE / w.max(h)).min(1.0);
    let mut cell = 0usize;
    let mut eval = |params: &[(String, f32)]| -> CellEval {
        cell += 1;
        let mut j = job.clone();
        for (k, v) in params {
            set_path(&mut j, k, J::Num(snap(k, *v) as f64));
        }
        j["width"] = J::Num((w * s).round().max(16.0));
        j["height"] = J::Num((h * s).round().max(16.0));
        j["output"] = st(&dir.join(format!("cell-{cell}.png")).to_string_lossy());
        let shot = send(&j)
            .ok()
            .and_then(|r| Some((shot_report(&r, axes)?, load_frame(&first_png(&r)?).ok()?)));
        let Some((report, f)) = shot else {
            let report = ProbeReport {
                violations: vec![ProbeViolation {
                    code: "RENDER_FAILED",
                    score: 1.0,
                    detail: String::new(),
                }],
                suggested_patches: vec![],
            };
            return CellEval {
                report,
                score: f32::MIN,
                thumb: None,
            };
        };
        let score = luma_contrast(&f) - report.violations.iter().map(|v| v.score).sum::<f32>();
        let mut thumb = Image::new(f.w, f.h);
        thumb.rgb = f
            .rgba
            .chunks_exact(4)
            .flat_map(|p| [p[0], p[1], p[2]])
            .collect();
        CellEval {
            report,
            score,
            thumb: Some(thumb),
        }
    };
    let mut result = explore(base, axes, &mut eval);
    // Report exactly what was rendered: integer schema fields were snapped for each cell.
    for cell in &mut result.cells {
        for (k, v) in cell.iter_mut() {
            *v = snap(k, *v);
        }
    }
    for (name, vals) in result.axes.iter().zip(result.axis_values.iter_mut()) {
        *vals = vals.map(|v| snap(name, v));
    }
    if let Some(parent) = sheet.parent() {
        std::fs::create_dir_all(parent)?;
    }
    result.sheet.save(sheet)?;
    // Every cell is exported as a fragment so `--pick-cell N --out-patch P` never needs to edit scene.json.
    result.write_cell_patches(dir, scope)?;
    Ok(obj([(
        "result",
        obj([("auto_explore", result.to_json(&sheet.to_string_lossy()))]),
    )]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ext::{ExtensionRegistry, PreparedRenderShot, RenderPassHook, with_test_registry};
    use crate::json::parse;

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
        parse(br#"{"op":"shot","width":64,"height":64,"exhaust_glow":{"glow_gain":3.0,"falloff_exp":2.0},"bloom":{"intensity":0.45}}"#).unwrap()
    }

    #[test]
    fn undeclared_hook_glsl_is_reflected_and_shot_halo_verdict_gets_patches() {
        let mut reg = ExtensionRegistry::new();
        reg.register_render(Exhaust(GLSL));
        let (specs, _) = with_test_registry(reg, || tunable_specs(&job()).unwrap());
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
        let res =
            parse(br#"{"result":{"probe":{"CHROMATIC_SKEW":0.4,"ISOTROPIC_HALO_BLEED":1.1}}}"#)
                .unwrap();
        let report = shot_report(&res, &specs).unwrap();
        let codes: Vec<&str> = report.violations.iter().map(|v| v.code).collect();
        assert!(
            codes.contains(&"CHROMATIC_SKEW") && codes.contains(&"ISOTROPIC_HALO_BLEED"),
            "{codes:?}"
        );
        assert!(!report.suggested_patches.is_empty() && report.suggested_patches.len() <= 2);
    }

    #[test]
    fn broken_hook_glsl_fails_before_gpu() {
        let mut reg = ExtensionRegistry::new();
        reg.register_render(Exhaust(
            "uniform float glow_gain;\nvoid main() { float a = glow_gain;\n",
        ));
        assert!(with_test_registry(reg, || tunable_specs(&job())).is_err());
    }

    #[test]
    fn param_paths_round_trip_into_the_job() {
        let mut j = job();
        let mut leaves = Vec::new();
        numeric_leaves(&j, "", &mut leaves);
        assert!(leaves.iter().all(|(n, _)| n != "width"));
        set_path(&mut j, "exhaust_glow.glow_gain", J::Num(1.5));
        assert_eq!(j["exhaust_glow"]["glow_gain"].f().unwrap(), 1.5);
    }

    #[test]
    fn schema_limits_bound_job_leaves() {
        let (specs, integers) = tunable_specs(&job()).unwrap();
        let radius = parse(br#"{"op":"shot","bloom":{"radius":40,"intensity":0.45}}"#).unwrap();
        let (rs, ri) = tunable_specs(&radius).unwrap();
        let r = rs.iter().find(|s| s.name == "bloom.radius").unwrap();
        assert!(r.max <= 64.0 && r.min >= 1.0, "{r:?}");
        assert_eq!(ri, vec!["bloom.radius".to_string()]);
        let i = specs.iter().find(|s| s.name == "bloom.intensity").unwrap();
        assert!(i.min >= 0.0);
        assert!(integers.is_empty());
    }
}
