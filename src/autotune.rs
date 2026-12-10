//! CLI-layer zero-config gate around `shot`: shader check + reflection, ledger verdicts, auto 3x3 explore, frame probe.
//! Lives above the library render path so library callers and tests never touch `tmp/`.
//! Fork-join: every worker gets its own shard (ledger, sheets, cells); `--override` fragments overlay a read-only scene.
use crate::contract_types::{
    LedgerVerdict, ParamSpec, PatchFragment, ProbeReport, ProbeViolation, RenderAttempt,
    atomic_write, shard_id_hex,
};
use crate::explore::{
    CellEval, PATCH_REJECTED, RENDER_FAILED, cell_size, explore, rejected_name, sheet_path,
};
use crate::image::Image;
use crate::img_decode::decode_png_rgba;
use crate::json::{J, arr, obj, st};
use crate::ledger::{SessionLedger, compute_structure_hash, ledger_path, scene_key};
use crate::override_merge::{check_patch, load_overrides, overlay};
use crate::{R, ext, fail, probe, shader_contract};
use std::path::{Path, PathBuf};

/// Shards idle longer than this are pruned on the next run.
const STALE: std::time::Duration = std::time::Duration::from_secs(3600);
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
    /// `--autotune` (or `FORMFRAME_AUTOTUNE=1`): ledger verdicts, auto sweep and probe on repeated renders. Default is a plain render.
    pub autotune: bool,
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
    let (mut job, conflicts) = overlay(job, &fragments);
    // Fork workers and the join share one scene.json: a scoped shot writes `<stem>.<scope>.<ext>` unless output was overridden.
    let explicit_output = fragments
        .iter()
        .flat_map(|f| &f.params)
        .any(|(k, _)| k == "output");
    let new_output = match (job["output"].s().ok().map(Path::new), opts.scope.as_deref()) {
        // Overrides skip `ops::resolve`; a relative `output=` means the caller's folder, not the daemon's.
        (Some(p), _) if explicit_output => Some(std::path::absolute(p)?),
        (Some(p), Some(scope)) if job["op"].s().ok() == Some("shot") => {
            Some(scoped_output(p, scope))
        }
        _ => None,
    };
    if let Some(out) = new_output {
        job["output"] = st(&out.to_string_lossy());
    }
    let moved = if opts.is_final {
        move_aside(&job)
    } else {
        Vec::new()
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

/// `--final` may replace a shot's existing files (output, `<stem>_<pass>.<ext>` siblings, track/world side files):
/// they are renamed to `<path>.<pid>.bak` before the render instead of deleted, so a failed render loses nothing.
fn move_aside(job: &J) -> Vec<(PathBuf, PathBuf)> {
    let Some(out) = job["output"]
        .s()
        .ok()
        // shortcut: an async shot returns before it writes, so it keeps the exists-check; upgrade if --final async is needed.
        .filter(|_| {
            job["op"].s().ok() == Some("shot")
                && job["dry_run"] != J::Bool(true)
                && job["async"] != J::Bool(true)
        })
        .map(Path::new)
    else {
        return Vec::new();
    };
    let (stem, ext) = (
        out.file_stem().unwrap_or_default().to_string_lossy(),
        out.extension().unwrap_or_default().to_string_lossy(),
    );
    let siblings = job["passes"]
        .items()
        .unwrap_or_default()
        .iter()
        .skip(1)
        .filter_map(|n| n.s().ok())
        .map(|n| out.with_file_name(format!("{stem}_{n}.{ext}")));
    let side_files = [
        "camera_out",
        "light_track_out",
        "events_out",
        "state_out",
        "trajectory_out",
    ]
    .iter()
    .filter_map(|f| job[*f].s().ok().map(PathBuf::from));
    let mut moved = Vec::new();
    for p in std::iter::once(out.to_path_buf())
        .chain(siblings)
        .chain(side_files)
        .filter(|p| p.is_file())
    {
        let mut bak = p.clone().into_os_string();
        bak.push(format!(".{}.bak", std::process::id()));
        // A file that cannot be moved stays put, and the shot's own exists-check refuses it.
        if std::fs::rename(&p, &bak).is_ok() {
            moved.push((p, PathBuf::from(bak)));
        }
    }
    moved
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
            let why = std::fs::read_to_string(dir.join(rejected_name(cell)));
            match (why, cell_count(&dir)) {
                (Ok(why), _) => format!("explore cell {cell} has no patch: {why}"),
                (_, Some(k)) if cell > k => format!(
                    "invalid cell {cell}: last explore sweep for this scene/scope has cells 1..={k}"
                ),
                (_, Some(_)) => {
                    format!("explore cell {cell} unreadable ({}): {e}", src.display())
                }
                (_, None) => "no explore sweep for this scene/scope yet; run explore first".to_string(),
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
    if opts.explore.is_none() && !(opts.autotune || env_flag("FORMFRAME_AUTOTUNE")) {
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
    let (specs, mut integers) = tunable_specs(job)?;
    let hash = structure_hash(job);
    let params: Vec<(String, f32)> = specs.iter().map(|s| (s.name.clone(), s.default)).collect();
    let key = scene_key(&scene);
    let ledger_file = ledger_path(root, &shard);
    let mut book = SessionLedger::load(&ledger_file)?;
    let explore_axes: Option<Vec<ParamSpec>> = match &opts.explore {
        Some(names) => {
            // Axes may also name fields the look_preset fills: cells patch only the axes into the raw job,
            // and the preset merges under them.
            let (pool, pool_integers) =
                tunable_specs(crate::film::apply_look_preset(job)?.as_ref())?;
            integers = pool_integers;
            Some(
                names
                    .iter()
                    .map(|n| {
                        pool.iter()
                            .find(|s| &s.name == n)
                            .cloned()
                            .ok_or_else(|| unknown_axis(n, &pool))
                    })
                    .collect::<R<_>>()?,
            )
        }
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
    let mut report = shot_verdict(&res).unwrap_or_default();
    report.suggested_patches = suggest(job, &report, &specs, &integers);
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
        side_effect: probe::severity(&report),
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

/// The shot's own probe verdict, judged in-process on its frame buffers.
fn shot_verdict(res: &J) -> Option<ProbeReport> {
    Some(ProbeReport {
        violations: probe::parse_violations(&res["result"]["probe"])?,
        suggested_patches: Vec::new(),
    })
}

/// Probe patches for the tunable params that `job` can take (`check_patch`); integer fields get whole values.
fn suggest(
    job: &J,
    report: &ProbeReport,
    specs: &[ParamSpec],
    integers: &[String],
) -> Vec<crate::contract_types::SuggestedPatch> {
    let params: Vec<(ParamSpec, f32)> = specs.iter().map(|s| (s.clone(), s.default)).collect();
    let admit = |name: &str, to: f32| {
        let to = if integers.iter().any(|n| n == name) {
            to.round()
        } else {
            to
        };
        let patch = [(name.to_string(), J::Num(to as f64))];
        check_patch(job, &patch, &crate::validate::request)
            .is_ok()
            .then_some(to)
    };
    probe::suggest_patches(&report.violations, &params, &admit)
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
    // An earlier sweep's cells would trip the shot's exists-check and leave stale patches for --pick-cell.
    for n in 1..=9 {
        let _ = std::fs::remove_file(dir.join(format!("cell-{n}.png")));
        let _ = std::fs::remove_file(dir.join(format!("cell-{n}.patch.json")));
        let _ = std::fs::remove_file(dir.join(rejected_name(n)));
    }
    let snap = |name: &str, v: f32| {
        if integers.iter().any(|n| n == name) {
            v.round()
        } else {
            v
        }
    };
    let tile = cell_size(
        job["width"].f().unwrap_or(960.0),
        job["height"].f().unwrap_or(540.0),
    );
    let failed = |code, detail| CellEval {
        report: ProbeReport {
            violations: vec![ProbeViolation {
                code,
                score: 1.0,
                detail,
            }],
            suggested_patches: vec![],
        },
        objective: f32::MIN,
        thumb: None,
    };
    let mut cell = 0usize;
    let mut eval = |params: &[(String, f32)]| -> CellEval {
        cell += 1;
        // The cell renders exactly job + its exported patch (the axis values), after the patch rule passes.
        let patch: Vec<(String, J)> = params
            .iter()
            .filter(|(k, _)| axes.iter().any(|a| &a.name == k))
            .map(|(k, v)| (k.clone(), J::Num(snap(k, *v) as f64)))
            .collect();
        let mut j = match check_patch(job, &patch, &crate::validate::request) {
            Ok(j) => j,
            Err(why) => return failed(PATCH_REJECTED, why),
        };
        j["width"] = J::Num(tile.0 as f64);
        j["height"] = J::Num(tile.1 as f64);
        j["output"] = st(&dir.join(format!("cell-{cell}.png")).to_string_lossy());
        let shot = send(&j)
            .ok()
            .and_then(|r| Some((shot_verdict(&r)?, load_frame(&first_png(&r)?).ok()?)));
        let Some((report, f)) = shot else {
            return failed(RENDER_FAILED, String::new());
        };
        let mut thumb = Image::new(f.w, f.h);
        thumb.rgb = f
            .rgba
            .chunks_exact(4)
            .flat_map(|p| [p[0], p[1], p[2]])
            .collect();
        CellEval {
            report,
            objective: luma_contrast(&f),
            thumb: Some(thumb),
        }
    };
    let mut result = explore(base, axes, tile, &mut eval);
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
        parse(br#"{"op":"shot","model":"m.glb","width":64,"height":64,"exhaust_glow":{"glow_gain":3.0,"falloff_exp":2.0},"bloom":{"intensity":0.45}}"#).unwrap()
    }

    #[test]
    fn undeclared_hook_glsl_is_reflected_and_shot_halo_verdict_gets_patches() {
        let mut reg = ExtensionRegistry::new();
        reg.register_render(Exhaust(GLSL));
        let j = shot_to(Path::new("o.png"));
        with_test_registry(reg, || {
            let (specs, integers) = tunable_specs(&j).unwrap();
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
            let res = parse(
                br#"{"result":{"probe":{"CHROMATIC_SKEW":0.4,"ISOTROPIC_HALO_BLEED":1.1}}}"#,
            )
            .unwrap();
            let report = shot_verdict(&res).unwrap();
            let codes: Vec<&str> = report.violations.iter().map(|v| v.code).collect();
            assert!(
                codes.contains(&"CHROMATIC_SKEW") && codes.contains(&"ISOTROPIC_HALO_BLEED"),
                "{codes:?}"
            );
            let patches = suggest(&j, &report, &specs, &integers);
            assert!(!patches.is_empty() && patches.len() <= 2, "{patches:?}");
        });
    }

    #[test]
    fn probe_patches_go_where_the_job_takes_them() {
        // exposure is keyed from frame 0, so the static value never renders: the patch goes to the key
        let j = parse(
            br#"{"op":"shot","model":"m.glb","output":"o.png","frame":0,"exposure":1.5,
            "light_keys":[{"frame":0,"exposure":1.5}],"bloom":{"radius":9}}"#,
        )
        .unwrap();
        let (specs, integers) = tunable_specs(&j).unwrap();
        let res =
            parse(br#"{"result":{"probe":{"HIGHLIGHT_CLIPPED":0.3,"ISOTROPIC_HALO_BLEED":1.1}}}"#)
                .unwrap();
        let patches = suggest(&j, &shot_verdict(&res).unwrap(), &specs, &integers);
        let params: Vec<&str> = patches.iter().map(|p| p.param.as_str()).collect();
        // the halo rule's `exp` (an exponent) no longer raises exposure; it shrinks the radius instead
        assert_eq!(params, ["light_keys.0.exposure", "bloom.radius"]);
        assert!(patches[0].to < patches[0].from);
        // an integer field is offered a whole value the job accepts (9 x 0.75 = 6.75 -> 7)
        assert_eq!(patches[1].to, 7.0);
    }

    #[test]
    fn exposure_sweeps_one_stop_each_way() {
        // #AN: exposure 0.58 used to sweep 0.145 / 2.12 / 4.10 (a linear exponent axis from 0.145 to 12)
        let j = parse(br#"{"op":"shot","model":"m.glb","output":"o.png","exposure":0.58,"bloom":{"intensity":0.4}}"#)
            .unwrap();
        let (specs, _) = tunable_specs(&j).unwrap();
        let exposure = specs.iter().find(|s| s.name == "exposure").unwrap();
        assert!(exposure.log_scale, "{exposure:?}");
        let r = explore(&[], std::slice::from_ref(exposure), (16, 16), &mut |_| CellEval {
            report: ProbeReport::default(),
            objective: 0.0,
            thumb: None,
        });
        let v = r.axis_values[0];
        assert!((v[0] - 0.29).abs() < 1e-5 && v[1] == 0.58 && (v[2] - 1.16).abs() < 1e-5, "{v:?}");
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
        crate::override_merge::set_path(&mut j, "exhaust_glow.glow_gain", J::Num(1.5));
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
