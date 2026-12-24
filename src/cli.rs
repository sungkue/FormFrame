use crate::{
    J, R, autostart, autotune, buffers, discovery, ext, fail, job_script, num, obj, ops, parse,
    server, shell, st, system,
};
use std::{
    io::Read,
    path::{Path, PathBuf},
};

mod beat_review;
mod camera_motion;
mod frame_cache;
mod reel;
mod region;
mod screening;
mod stream;
mod vfx_review;

/// The first non-whitespace byte after a BOM is `{`, or there is none: the job is JSON.
fn json_first(b: &[u8]) -> bool {
    let text = b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(b);
    matches!(
        text.iter().find(|b| !b.is_ascii_whitespace()),
        None | Some(b'{')
    )
}
/// A job's request, the folder its relative paths start from, and the script lines of its paths.
/// The first non-whitespace byte after a BOM decides the form: `{` (or nothing) is JSON, read exactly
/// as before; anything else is a job script, whose source map is empty for JSON.
fn load_job(path: &Path, op: Option<&str>) -> R<(PathBuf, J, job_script::SourceMap)> {
    let stdin = path == Path::new("-");
    let (dir, b, abs) = if stdin {
        let mut b = vec![];
        std::io::stdin().take((4 << 20) + 1).read_to_end(&mut b)?;
        if b.len() > 4 << 20 {
            return fail("job exceeds 4 MiB");
        }
        if b.trim_ascii().is_empty() {
            return fail("empty input: expected a JSON job on stdin");
        }
        (std::env::current_dir()?, b, None)
    } else {
        let abs = std::path::absolute(path)?;
        // a model or image here gets the job to write, before its size could matter
        let mut head = [0u8; 512];
        let n = std::fs::File::open(&abs)
            .and_then(|mut f| f.read(&mut head))
            .map_err(|e| format!("{}: {e}", abs.display()))?;
        if !json_first(&head[..n])
            && (head[..n].contains(&0)
                || std::str::from_utf8(&head[..n]).is_err_and(|e| e.error_len().is_some()))
        {
            return fail(&input_file_hint(path, op));
        }
        let script = !json_first(&head[..n]);
        let b = buffers::read_file(&abs, 4 << 20).map_err(|e| {
            // a large text input file (OBJ, BVH, PLY) here also gets the job to write
            if script && path.extension().is_none_or(|x| x != "ff") {
                input_file_hint(path, op).into()
            } else {
                e
            }
        })?;
        (
            abs.parent().ok_or("invalid job path")?.to_owned(),
            b,
            Some(abs),
        )
    };
    if json_first(&b) {
        let j = parse(&b).map_err(|e| match &abs {
            Some(abs) => format!("{}: {e}", abs.display()).into(),
            None => e,
        })?;
        return Ok((dir, j, Default::default()));
    }
    let Some(src) = std::str::from_utf8(&b).ok().filter(|s| !s.contains('\0')) else {
        return fail(&if stdin {
            "the job on stdin is neither JSON nor a UTF-8 job script".to_owned()
        } else {
            input_file_hint(path, op)
        });
    };
    let (j, lines) = job_script::eval(src).map_err(|e| {
        if stdin || path.extension().is_some_and(|x| x == "ff") {
            e
        } else {
            format!("{e} (read as a job script because it does not start with '{{'; if it is an input file: {})", input_file_hint(path, op))
        }
    })?;
    Ok((dir, j, lines))
}
/// The job and the path notes of `ops::resolve`.
fn read_job(
    path: &Path,
    operation: Option<&str>,
    dry: bool,
) -> R<(J, Vec<J>, job_script::SourceMap)> {
    let (dir, mut j, lines) = load_job(path, operation)?;
    if !matches!(j, J::Obj(_)) {
        return fail("job must be a JSON object");
    }
    if let Some(op) = operation {
        if j["op"] != J::Null && j["op"].s()? != op {
            return fail("operation and input op disagree");
        }
        j["op"] = st(op)
    }
    if j["op"]
        .s()
        .ok()
        .and_then(ops::lookup)
        .and_then(|o| o.def())
        .is_some_and(|d| d.compact_flag)
        && std::env::args().any(|a| a == "--compact")
    {
        j["compact"] = J::Bool(true)
    }
    if dry {
        j["dry_run"] = J::Bool(true)
    }
    let op = j["op"].s().unwrap_or("").to_owned();
    let notes = ops::resolve(&mut j, &dir).map_err(|e| lines.decorate(&e.to_string(), &op))?;
    Ok((j, notes, lines))
}
/// `ops::resolve` runs in this process, outside the server's `adjusted` meter: its notes join the reply here,
/// beside `result` only, as the server's rows do.
fn with_notes(mut response: J, notes: Vec<J>) -> R<J> {
    if response["error"] == J::Null {
        for n in notes {
            response["adjusted"].push(n)?;
        }
    }
    Ok(response)
}
/// The positional argument is the job file. A model, image or other input there gets the job to
/// write instead of a parser error.
fn input_file_hint(given: &Path, op: Option<&str>) -> String {
    let field = op
        .and_then(|name| match ops::lookup(name)? {
            ops::Op::Builtin(spec) => spec
                .schema
                .required
                .iter()
                .copied()
                .find(|k| ops::INPUT_FIELDS.contains(k))
                .map(str::to_owned),
            ops::Op::Ext(h) => h.spec().schema["required"]
                .list()
                .ok()?
                .iter()
                .filter_map(|k| k.s().ok())
                .find(|k| ops::INPUT_FIELDS.contains(k))
                .map(str::to_owned),
        })
        .unwrap_or_else(|| "model".into());
    let op = op.unwrap_or("<op>");
    let job = obj([
        ("op", st(op)),
        (field.as_str(), st(&given.to_string_lossy())),
    ])
    .dump();
    format!(
        "{} is not a job JSON file: the last argument is the path of a job JSON object, and input files go inside the job. Write {job} to job.json and run: formframe {op} --json job.json (or pipe it: formframe submit --json -); fields: formframe tool describe --op {op}",
        given.display()
    )
}
/// The schema of a built-in or extension op, for help text and argument guidance.
fn op_schema(op: &str) -> Option<J> {
    match ops::lookup(op)? {
        ops::Op::Ext(h) => Some(h.spec().schema),
        // with the extension fields the op takes; an extension op keeps its self-contained schema
        ops::Op::Builtin(_) => {
            Some(ext::job_schema()["$defs"][format!("op_{op}").as_str()].clone())
        }
    }
}
/// `formframe <op> --help`: what to supply and where the rest is, not the schema.
fn op_usage_parts(op: &str, required: &[&str], has_dry_run: bool) -> String {
    let dry = if has_dry_run { " [--dry-run]" } else { "" };
    let mut out = format!(
        "formframe {op} [--auto-start|--standalone]{dry} [--json] JOB.json|-\n  required: {}\n",
        if required.is_empty() {
            "(none besides op)".to_owned()
        } else {
            required.join(", ")
        }
    );
    if op == "shot" {
        out.push_str(PHOTO_HELP);
    }
    if let Ok(example) = discovery::template(Some(op), true) {
        out.push_str(&format!(
            "  example:  formframe {op} --json job.json   with job.json = {}\n",
            example.dump()
        ));
    }
    out.push_str(&format!(
        "  fields:   formframe tool describe --op {op} --json   (--fields a.b expands one, --full gives all)\n  skeleton: formframe tool template {op} --minimal --json\n  schema:   formframe {op} --schema   (full JSON schema of this op)"
    ));
    out
}
fn op_usage(op: &str, schema: &J) -> String {
    let required: Vec<&str> = schema["required"]
        .list()
        .unwrap_or_default()
        .iter()
        .filter_map(|k| k.s().ok())
        .filter(|k| *k != "op")
        .collect();
    op_usage_parts(op, &required, schema["properties"]["dry_run"] != J::Null)
}
/// `--renderer` goes into a job whose op schema takes `renderer` and that sets none.
fn with_renderer(job: &mut J, mode: Option<&str>) {
    if let Some(mode) = mode
        && job["renderer"] == J::Null
        && job["op"].s().ok().is_some_and(|op| match ops::lookup(op) {
            Some(ops::Op::Builtin(spec)) => spec.has_field("renderer"),
            Some(ops::Op::Ext(h)) => h.spec().schema["properties"]["renderer"] != J::Null,
            None => false,
        })
    {
        job["renderer"] = st(mode);
    }
}
fn split_list(s: &str) -> Vec<String> {
    s.split(',')
        .map(|c| c.trim().to_string())
        .filter(|c| !c.is_empty())
        .collect()
}
pub(crate) fn option_value<'a>(flag: &str, value: Option<&'a String>) -> R<&'a String> {
    value
        .filter(|s| {
            !s.trim().is_empty()
                && !s.starts_with("--")
                && !matches!(s.as_str(), "-" | "-o" | "-H" | "-h")
        })
        .ok_or_else(|| format!("missing {flag} value").into())
}

pub(crate) fn option(args: &mut Vec<String>, flag: &str) -> R<Option<String>> {
    let Some(i) = args.iter().position(|s| s == flag) else {
        return Ok(None);
    };
    option_value(flag, args.get(i + 1))?;
    Ok(args.drain(i..=i + 1).nth(1))
}
pub(crate) fn setting(cli: Option<String>, env: &str) -> R<Option<String>> {
    match cli {
        Some(value) => Ok(Some(value)),
        None => std::env::var_os(env)
            .map(|s| s.into_string().map_err(|_| format!("invalid {env}").into()))
            .transpose(),
    }
}
fn limit_auto(
    args: &mut Vec<String>,
    flag: &str,
    env: &str,
    min: usize,
    max: usize,
    auto_val: usize,
) -> R<Option<usize>> {
    setting(option(args, flag)?, env)?
        .map(|s| {
            let trimmed = s.trim();
            if trimmed.eq_ignore_ascii_case("auto") {
                return Ok(auto_val.clamp(min, max));
            }
            trimmed
                .parse::<usize>()
                .ok()
                .filter(|n| (min..=max).contains(n))
                .ok_or_else(|| format!("{flag} / {env} must be {min}..={max} or auto").into())
        })
        .transpose()
}
fn limit(
    args: &mut Vec<String>,
    flag: &str,
    env: &str,
    min: usize,
    max: usize,
) -> R<Option<usize>> {
    setting(option(args, flag)?, env)?
        .map(|s| {
            s.parse::<usize>()
                .ok()
                .filter(|n| (min..=max).contains(n))
                .ok_or_else(|| format!("{flag} / {env} must be {min}..={max}").into())
        })
        .transpose()
}
/// Publish the exact report before reducing only the CLI view, never the job or daemon reply.
/// A dry run passes no file: its view is reduced and nothing is written.
pub(crate) fn summarize(
    response: &mut J,
    file: Option<crate::Output>,
    op: &str,
    overwrite: bool,
) -> R<()> {
    use std::io::Write;
    let mut saved = None;
    if let Some(mut file) = file {
        saved = Some(file.path.clone());
        file.file.write_all(response.dump().as_bytes())?;
        if overwrite {
            file.finish_replace()?;
        } else {
            file.finish()?;
        }
    }
    let mut result = if response.obj()?.contains_key("result") {
        &mut response["result"]
    } else {
        &mut *response
    };
    // A plan nests the op's data here; a finished make-model holds an image path instead.
    if matches!(result["preview"], J::Obj(_)) {
        result = &mut result["preview"];
    }
    match op {
        "make-model" => crate::modeler::summarize_parts(result),
        "shot" => crate::shot::summarize_shot(result),
        _ => unreachable!(),
    }
    if let J::Obj(root) = &mut *response
        && let Some(J::Obj(metrics)) = root.get_mut("metrics")
    {
        metrics.retain(|key, _| {
            matches!(
                key.as_str(),
                "wall_s" | "process_lifetime_peak_bytes" | "warnings"
            )
        });
    }
    if let Some(path) = saved {
        response["full_report"] = st(&path.to_string_lossy());
    }
    Ok(())
}

#[test]
fn dry_summary_reduces_the_preview_and_keeps_warnings() -> R<()> {
    let rows = crate::arr((0..20).map(|k| crate::arr([num(k), num(4)])));
    let table = obj([("cols", crate::arr([st("a"), st("b")])), ("rows", rows)]);
    let report = obj([("f", crate::arr((0..20).map(num))), ("frame", table)]);
    let warnings = crate::arr([st("atmosphere sky is not drawn")]);
    let mut view = obj([
        (
            "result",
            obj([
                ("status", st("planned")),
                ("preview", obj([("frames_report", report)])),
            ]),
        ),
        (
            "metrics",
            obj([("warnings", warnings.clone()), ("cpu_s", num(1))]),
        ),
    ]);
    summarize(&mut view, None, "shot", false)?;
    let rows = &view["result"]["preview"]["frames_report"]["frame"]["rows"];
    assert_eq!(rows["samples"], num(20));
    assert_eq!(view["metrics"], obj([("warnings", warnings)]));
    assert_eq!(view["full_report"], J::Null);
    Ok(())
}

const PHOTO_HELP: &str = "  Photoreal request: formframe shot JOB.json --photoreal on (off = normal). GLB (static or clip-animated) + camera motion, installed RTX or experimental Apple Silicon Metal Path runtime. Check package files with formframe path --runtime. AI agents: run formframe guide photoreal before asking the user.\n";

/// Quality options of pathtrace/render.py that no job field covers.
const PHOTO_OPTIONS: [&str; 6] = [
    "--spp",
    "--depth",
    "--seed",
    "--denoise",
    "--glass",
    "--ior",
];

fn entry() -> R<()> {
    crate::preset_pack::check()?;
    const MAX_WORKERS: usize = 256;
    let mut args = std::env::args().skip(1).collect::<Vec<_>>();
    if args.first().is_some_and(|s| s == "shot")
        && let Some(mode) = option(&mut args, "--photoreal")?
    {
        if args.iter().any(|s| s == "--photoreal") {
            return fail("duplicate --photoreal");
        }
        match mode.as_str() {
            "off" => {}
            "on" => {
                args.retain(|s| !matches!(s.as_str(), "--standalone" | "--auto-start" | "--json"));
                let dry = args.iter().any(|s| s == "--dry-run");
                args.retain(|s| s != "--dry-run");
                let mut render = Vec::new();
                for name in PHOTO_OPTIONS {
                    if let Some(value) = option(&mut args, name)? {
                        render.extend([name.to_owned(), value]);
                    }
                }
                if let Some(unknown) = args[1..].iter().find(|a| a.starts_with('-') && *a != "-") {
                    return crate::fail_hint(
                        format!("unknown or repeated option {unknown} with --photoreal on"),
                        format!(
                            "Allowed: --dry-run, {}. Set size, frames, ev and output in the job.",
                            PHOTO_OPTIONS.join(", ")
                        ),
                    );
                }
                if args.len() != 2 {
                    return fail(PHOTO_HELP);
                }
                args[0] = "--photoreal".into();
                args.extend(render);
                if dry {
                    args.push("--dry-run".into());
                }
                return crate::pt_export::command(&args);
            }
            _ => return fail("--photoreal expects on or off"),
        }
    }
    if args.first().is_some_and(|s| s == "path") {
        return crate::pt_export::command(&args[1..]);
    }
    if args.first().is_some_and(|s| s == "guide") {
        print!("{}", crate::guide::render(&args[1..])?);
        return Ok(());
    }
    if args.first().is_some_and(|s| s == "init") {
        if args.len() != 1 {
            return fail("usage: formframe init");
        }
        let header = format!(
            "FormFrame: 3D modeling, rigging, motion, physics, rendering, VFX, UI, audio, editing, QA. \
             Discovery: `formframe tool index --json`; First job and topics: `formframe guide`. Query needed fields; verify outputs. \
             {PHOTO_HELP} --dry-run returns result.recommendations; --prefer speed|quality (--override wins). \
             Report relevant quality_gap Core vs Pro difference once, continue free."
        );
        let cap_map = crate::spec::capability::render_capability_map();
        print!("{header}\n{cap_map}");
        return Ok(());
    }
    let streaming = args.first().is_some_and(|s| s == "stream");
    if streaming && args.iter().any(|s| matches!(s.as_str(), "--help" | "-h")) {
        println!("{}", stream::help().dump());
        return Ok(());
    }
    if let Some(name) = args.first() {
        ext::check_addin(name, None)?;
    }
    if args.first().map(String::as_str) == Some("make-model")
        && matches!(
            args.get(1).map(String::as_str),
            Some("eval" | "spec" | "guide" | "help")
        )
    {
        return crate::modeler::cli(&args[1..]);
    }
    let ready_event = args
        .iter()
        .find_map(|a| a.strip_prefix("--ready-event="))
        .map(str::parse::<u32>)
        .transpose()?
        .map(autostart::prepare)
        .transpose()?;
    args.retain(|a| !a.starts_with("--ready-event="));
    if args.is_empty()
        || args
            .iter()
            .any(|a| a == "--help" || a == "-h" || a == "--schema")
    {
        if args.first().map(String::as_str) == Some("tool") {
            if args.iter().any(|a| a == "--json")
                && let Some(tool) = discovery::MEASUREMENTS
                    .iter()
                    .find(|m| args.get(1).is_some_and(|a| a == m.name))
            {
                println!("{}", tool.help().dump());
                return Ok(());
            }
            println!(
                "FormFrame Progressive Tool Discovery:\n  formframe tool controls [--op shot] [--fields direct.physics,lens] --json   (switches and registered add-ins)\n  formframe tool index [--op <op> [--fields path] [--with-result]] --json   (names only)\n  formframe tool domain <domain> --json\n  formframe tool describe [--op <op>] [--domain <domain>] [--fields f1,f2.sub] [--compact|--full] [--with-result] --json   (arrays: actors.beats, maps: reverbs.*.rt60_s)\n  formframe tool search <word>... [--op <op>] [--limit N] [--compact] --json   (comma separates queries, e.g. ff_lit,dff,reflection)\n  formframe tool facts FILE [table [first:last [id]]] [--diff OLD] --json   (shot facts_out, inclusive frames)\n  formframe shot --compact JOB   (UI extrema, ui.measure.all for every frame)\n  formframe shot --frame-cache DIR JOB   (UI png_seq with end_frame and frames_report:false)\n  formframe tool template [list|<op>|<workflow>] [--minimal] [--script] --json\n  formframe tool script JOB [--script]   (the request a job script or JSON job gives, as JSON; --script prints it as a script)\n  formframe tool preset [<family>] [<name>] --json\n  formframe tool vfx-review BASE EFFECT --json   (PNG files or png_seq folders)\n  formframe tool shader-prelude [screen]\n  formframe tool <measurement> --help --json"
            );
            for tool in discovery::MEASUREMENTS {
                println!("  {}", tool.usage());
            }
            return Ok(());
        }
        if args.first().map(String::as_str) == Some("explore") {
            println!(
                "formframe explore [--auto-start|--standalone] [--scope NAME] [--allow names] [--override f.json,k=v] [--json] AXES JOB.json|-
  (= formframe shot --explore AXES JOB.json): renders one cell per combination of the axis values, in a sheet whose
  rows hold the first axis's values; reports each cell's values and probe numbers.
  AXES          comma-separated axes, each a dotted JSON path into the scene, array items by numeric index
                (point_lights.0.intensity), hook uniforms as <field>.<uniform>. name=v1:v2:.. sweeps those values
                (JSON, else a string); a bare name sweeps 3 values around its current number
  --scope NAME  fork-join worker shard: sheet and cells are kept per scope
  --allow names probe_thresholds measurements whose codes are dropped
  --auto-start  shared daemon starts automatically; --standalone waits for its async job on that daemon
Adopt a cell (no render), with the same --scope:
  formframe shot --scope NAME --pick-cell N --out-patch P JOB.json   N = 1..=cells of the last sweep; writes the cell's fragment to P
Examples:
  formframe explore --auto-start point_lights.0.intensity,bloom.intensity=0.2:0.4:0.8 --json scene.json
  formframe shot --auto-start --scope plume --pick-cell 5 --out-patch tmp/patches/plume.json --json scene.json"
            );
            return Ok(());
        }
        if let Some(op) = args.first().filter(|s| !s.starts_with('-'))
            && let Some(found) = ops::lookup(op)
        {
            if args.iter().any(|a| a == "--schema") {
                if let Some(mut spec) = op_schema(op) {
                    if spec["$defs"] == J::Null {
                        let schema = ext::job_schema();
                        let defs = discovery::shake_defs(&[&spec], schema["$defs"].obj()?);
                        if !defs.obj()?.is_empty() {
                            spec["$defs"] = defs;
                        }
                    }
                    println!("{}", spec.dump());
                }
            } else {
                match found {
                    ops::Op::Builtin(spec) => {
                        let required: Vec<&str> = spec
                            .schema
                            .required
                            .iter()
                            .copied()
                            .filter(|k| *k != "op")
                            .collect();
                        println!(
                            "{}",
                            op_usage_parts(op, &required, spec.has_field("dry_run"))
                        );
                    }
                    ops::Op::Ext(h) => {
                        println!("{}", op_usage(op, &h.spec().schema));
                    }
                }
            }
            return Ok(());
        }
        if args.iter().any(|s| s == "--json") {
            println!("{}", crate::spec::shared::CLI_SPEC.to_j().dump())
        } else {
            println!(
                "FormFrame — Headless cross-platform motion and modeling CLI (Windows / macOS / Linux)\n{PHOTO_HELP}  formframe init (print agent instructions only)  |  formframe guide (first job and topics)  |  formframe guide TOPIC\n  jobs: --dry-run shows recommendations, --prefer speed|quality applies one before --override\n  --summary FILE for shot, make-model or make-model eval: save full JSON, print summary\n  formframe make-model help  |  formframe make-model spec  |  formframe make-model eval FILE.mm -o OUT.glb [--preview P.png]\n  formframe tool index [--op <op>] --json  |  formframe tool domain <domain> --json  |  formframe tool describe --op <op> [--fields a,b.c] [--compact|--full] --json  |  formframe tool search <word>... --json  |  formframe tool template <op|workflow> --json  |  formframe tool preset [<family>] [<name>] --json  |  formframe tool shader-prelude [screen]  |  {}\n  formframe serve [--cpu-pct N] [--threads N|auto] [--renders N|auto] [--mem-mb N] [--renderer cpu|gpu|auto] [--pin|--no-pin] [--pipe NAME]\n  formframe <command>|submit [--auto-start] [--no-daemon] [--pipe NAME] [--cpu-pct N] [--mem-mb N] [--renderer cpu|gpu|auto] [--standalone [--threads N|auto] [--renders N|auto] [--pin|--no-pin]] [--dry-run] [--json] [shot: --explore a[=v1:v2..][,b..] --allow names --final --scope NAME --override f.json,k=v --out-patch P [--pick-cell N]] JOB.json|-\n  formframe explore AXES JOB.json|-   (= shot --explore)\n  Jobs automatically share one daemon. --pipe and FORMFRAME_PIPE are legacy aliases. --standalone and stream use the same daemon. --no-daemon (or FORMFRAME_NO_DAEMON=1) runs inline in-process without IPC; IPC PermissionDenied also falls back in-process.\n  Environment: FORMFRAME_THREADS, FORMFRAME_RENDERS (1..=256|auto), FORMFRAME_CPU_PCT (10..=100, default 80 on Windows), FORMFRAME_MEM_MB (at least 256), FORMFRAME_RENDERER (cpu|gpu|auto, default auto = GPU first with CPU fallback), FORMFRAME_CACHE_TTL_S (default 0 = no idle expiry), FORMFRAME_CACHE_MB (one shared RAM cache in MiB, default 25% of physical RAM or 220 MB if unavailable, 0 disables asset caching. GPU residency is subject to separate VRAM limits. See job-list result.cache.shared_budget_bytes), FORMFRAME_FFMPEG (path to a specific ffmpeg; ffprobe from the same folder), FORMFRAME_GPU_WAIT_S (auto waits this long for a busy GPU, default 60), FORMFRAME_LIGHT_FRAMES (a request rendering at most this many frames, default 1, is light: own slots and async workers, and a heavy shot lends it the GPU between frames; dry runs and inspect are always light; 0 = no render is light), FORMFRAME_SYNC_WARN_S (seconds: the serve log line of a synchronous request at least this long names its wall time, default 10, 0 = off), FORMFRAME_PIPE, FORMFRAME_NO_DAEMON (1|true|yes), FORMFRAME_PIN=1, FORMFRAME_NO_PIN=1, FORMFRAME_AUTOTUNE_DIR (explore sheets and cells; default <temp>/formframe-autotune)\n  formframe <command> --help (usage)  |  formframe <command> --schema (full op schema)  |  formframe tool describe --json",
                discovery::MEASUREMENTS
                    .iter()
                    .map(|m| m.usage())
                    .collect::<Vec<_>>()
                    .join("  |  ")
            );
            println!("  {}", crate::spec::shared::CLI_STREAM_HELP);
            let mut cmds: Vec<String> = crate::spec::OPS
                .iter()
                .map(|op| op.name.to_owned())
                .collect();
            cmds.sort();
            if let Some(reg) = ext::current() {
                for h in reg.ops() {
                    let s = h.spec().op;
                    if !cmds.iter().any(|c| c == s) {
                        cmds.push(s.to_owned());
                    }
                }
            }
            println!("Commands: {}", cmds.join(", "));
        }
        return Ok(());
    }
    if let Some(reg) = ext::current() {
        for cli_hook in reg.cli_hooks() {
            if let Some(res) = cli_hook.handle_cli(&args) {
                return res;
            }
        }
    }
    if args.first().map(String::as_str) == Some("playbook") {
        return ext::pro_required_error(&ext::SHORTFORM, "playbook");
    }
    // without the Pro auth hook `auth <KEY>` would be read as a job file path
    if args.first().map(String::as_str) == Some("auth") {
        return fail(&format!(
            "`{}` installs a FormFrame Pro license key and runs only in the FormFrame Pro build; this build has no paid add-ins (formframe tool index --json lists them). Availability and licensing: {}",
            ext::PRO_INSTALL,
            ext::PRO_PURCHASE
        ));
    }
    let no_daemon = args.iter().any(|s| s == "--no-daemon") || server::no_daemon_env();
    server::set_no_daemon(no_daemon);
    let standalone = args.iter().any(|s| s == "--standalone");
    let pin = if args.iter().any(|s| s == "--no-pin") {
        false
    } else {
        args.iter().any(|s| s == "--pin")
            || (std::env::var("FORMFRAME_PIN").as_deref() == Ok("1")
                && std::env::var("FORMFRAME_NO_PIN").as_deref() != Ok("1"))
    };
    let pipe = option(&mut args, "--pipe")?;
    let pipe = setting(pipe, "FORMFRAME_PIPE")?;
    let mut gate = autotune::GateOpts {
        // Measurements whose probe_thresholds codes a shot drops, e.g. `--allow chroma_skew,hero_occlusion`.
        allow: option(&mut args, "--allow")?
            .map(|s| split_list(&s))
            .unwrap_or_default(),
        prefer: option(&mut args, "--prefer")?,
        scope: option(&mut args, "--scope")?,
        overrides: option(&mut args, "--override")?,
        out_patch: option(&mut args, "--out-patch")?.map(PathBuf::from),
        pick_cell: option(&mut args, "--pick-cell")?
            .map(|n| {
                n.parse::<usize>()
                    .ok()
                    .filter(|n| *n >= 1)
                    .ok_or_else(|| format!("--pick-cell {n}: expects a cell number, 1 or more"))
            })
            .transpose()?,
        explore: option(&mut args, "--explore")?
            .map(|s| autotune::parse_axes(&s))
            .transpose()?,
        ..Default::default()
    };
    // The flag is per request: it travels in the job, since a running daemon keeps its own default.
    let renderer_flag = option(&mut args, "--renderer")?;
    let renderer = setting(renderer_flag, "FORMFRAME_RENDERER")?;
    if let Some(ref mode) = renderer {
        system::set_default_renderer(mode)?;
    }
    args.retain(|s| s != "--standalone" && s != "--no-daemon");
    let accepts_limits = standalone
        || no_daemon
        || streaming
        || args.first().is_some_and(|s| s == "serve")
        || args.iter().any(|s| s == "--auto-start");
    if !accepts_limits
        && let Some(i) = args.iter().position(|a| {
            [
                "--threads",
                "--renders",
                "--cpu-pct",
                "--mem-mb",
                "--pin",
                "--no-pin",
            ]
            .contains(&a.as_str())
        })
    {
        let given = match args[i].as_str() {
            flag @ ("--pin" | "--no-pin") => flag.to_owned(),
            flag => format!("{flag} {}", args.get(i + 1).map_or("", String::as_str)),
        };
        return fail(&format!(
            "{given}: a process-wide limit, read only by --standalone, --auto-start (when it starts the daemon) or formframe serve; a running daemon keeps the limits it started with"
        ));
    }
    let cpu_pct = if accepts_limits {
        limit(&mut args, "--cpu-pct", "FORMFRAME_CPU_PCT", 10, 100)?
    } else {
        None
    };
    let mem_mb = if accepts_limits {
        limit(
            &mut args,
            "--mem-mb",
            "FORMFRAME_MEM_MB",
            256,
            usize::MAX >> 20,
        )?
    } else {
        None
    };
    if accepts_limits {
        args.retain(|s| s != "--pin" && s != "--no-pin");
    }
    let mut launch_opts = autostart::LaunchOptions {
        pipe: pipe.as_deref(),
        cpu_pct,
        pin: Some(pin),
        threads: None,
        renders: None,
        mem_mb,
        renderer: renderer.as_deref(),
    };
    let limits = if accepts_limits {
        let cores = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4);
        let auto_threads = cores.clamp(1, MAX_WORKERS);
        let default_threads =
            (cores.saturating_mul(cpu_pct.unwrap_or(75)) / 100).clamp(1, MAX_WORKERS);
        let explicit_threads = limit_auto(
            &mut args,
            "--threads",
            "FORMFRAME_THREADS",
            1,
            MAX_WORKERS,
            auto_threads,
        )?;
        let threads = explicit_threads.unwrap_or(default_threads);
        let explicit_renders = limit_auto(
            &mut args,
            "--renders",
            "FORMFRAME_RENDERS",
            1,
            MAX_WORKERS,
            threads,
        )?;
        let renders = explicit_renders.unwrap_or(threads);
        launch_opts.threads = explicit_threads;
        launch_opts.renders = explicit_renders;
        Some((threads, renders))
    } else {
        None
    };
    if args.first().is_some_and(|s| {
        s == "submit"
            || ops::lookup(s)
                .and_then(|o| o.def())
                .is_some_and(|d| d.compact_flag)
    }) {
        args.retain(|s| s != "--compact")
    }
    let summary = if matches!(
        args.first().map(String::as_str),
        Some("submit" | "shot" | "make-model")
    ) {
        let path = option(&mut args, "--summary")?;
        if args.iter().any(|a| a == "--summary") {
            return fail("--summary given more than once");
        }
        path
    } else {
        None
    };
    let dry = args.iter().any(|a| a == "--dry-run");
    gate.is_final = args.iter().any(|a| a == "--final");
    args.retain(|a| {
        a != "--dry-run"
            && a != "--final"
            && a != "--autotune" // both accepted for old scripts; they change nothing
            && a != "--no-autotune"
            && a != "--json"
            && a != "--human"
            && a != "--auto-start"
            && a != "--notify-ready"
    });
    // `formframe explore AXES JOB.json` = `formframe shot --explore AXES JOB.json`.
    if args.first().map(String::as_str) == Some("explore") && args.len() == 3 {
        gate.explore = Some(autotune::parse_axes(&args[1])?);
        args = vec!["shot".into(), args.remove(2)];
    }
    if let Some(name) = gate.prefer.as_deref()
        && (!matches!(name, "quality" | "speed")
            || !args.first().is_some_and(|a| {
                matches!(a.as_str(), "submit" | "stream") || ops::lookup(a).is_some()
            }))
    {
        return fail("--prefer speed|quality requires a job, submit or stream");
    }
    if args.first().map(String::as_str) == Some("tool") {
        return run_tool(&args[1..]);
    }
    if streaming {
        if args.len() != 1
            || gate.is_final
            || gate.explore.is_some()
            || gate.overrides.is_some()
            || gate.scope.is_some()
            || gate.out_patch.is_some()
            || gate.pick_cell.is_some()
            || !gate.allow.is_empty()
        {
            return fail(
                "stream supports --prefer but not --override or shot gates, see stream --help",
            );
        }
        return stream::run(
            launch_opts,
            limits.unwrap().0,
            dry,
            renderer.as_deref(),
            gate.prefer.as_deref(),
        );
    }
    let cache_dir = if matches!(args.first().map(String::as_str), Some("shot" | "submit")) {
        option(&mut args, "--frame-cache")?
    } else {
        None
    };
    let mut send = |j: &J| -> R<J> {
        let reply = server::request(j, launch_opts)?;
        if (standalone || no_daemon)
            && j["async"] == J::Bool(true)
            && let Ok(id) = reply["result"]["job_id"].s()
        {
            server::wait_for(id, launch_opts)?;
        }
        Ok(reply)
    };
    match args.first().map(String::as_str) {
        Some("schema") if args.len() == 1 => {
            println!("{}", discovery::full_schema_json());
            Ok(())
        }
        Some("serve") if args.len() == 1 && !standalone && !no_daemon => {
            let (threads, renders) = limits.unwrap();
            system::init(threads, pin, cpu_pct, mem_mb)?;
            server::serve(threads, renders, ready_event, pipe.as_deref())
        }
        Some("shell")
            if args.len() >= 2
                && args[1] != "-"
                && !args[1].to_ascii_lowercase().ends_with(".json")
                && !args[1].to_ascii_lowercase().ends_with(".ff") =>
        {
            let mut job = shell::parse_cli(&args[1..])?;
            if dry {
                job["dry_run"] = J::Bool(true);
            }
            let notes = ops::resolve(&mut job, &std::env::current_dir()?)?;
            with_renderer(&mut job, renderer.as_deref());
            let response = autotune::run(&job, None, &gate, &mut send)?;
            server::print_response(&job, with_notes(response, notes)?)
        }
        Some(_) if args.len() == 2 || (standalone && args.len() == 1) => {
            let operation = (args.len() == 2 && args[0] != "submit").then(|| args[0].as_str());
            let (mut job, notes, lines) =
                read_job(Path::new(args.last().unwrap()), operation, dry)?;
            with_renderer(&mut job, renderer.as_deref());
            let job_path = Path::new(args.last().unwrap());
            let op = job["op"].s().unwrap_or("").to_owned();
            let file = (job_path != Path::new("-")).then_some(job_path);
            if summary.is_some() && !matches!(op.as_str(), "shot" | "make-model") {
                return fail("--summary supports shot and make-model only");
            }
            let report = summary
                .map(|p| {
                    (job["dry_run"] != J::Bool(true))
                        .then(|| crate::Output::new(Path::new(&p)))
                        .transpose()
                })
                .transpose()?;
            let response = autotune::run(&job, file, &gate, &mut |resolved| {
                // Only a job file has a directory to explain. Check its paths after overrides.
                if file.is_some() {
                    let (check, metrics) =
                        system::stage(|| crate::validate::top_level_files(resolved));
                    if let Err(e) = check {
                        return Ok(obj([("error", st(&e.to_string())), ("metrics", metrics)]));
                    }
                }
                if let Some(folder) = &cache_dir {
                    frame_cache::run(resolved, Path::new(folder), &mut send)
                } else {
                    send(resolved)
                }
            })
            .map_err(|e| lines.decorate(&e.to_string(), &op))?;
            let mut response = with_notes(response, notes)?;
            if let Ok(e) = response["error"].s() {
                response["error"] = st(&lines.decorate(e, &op));
            }
            if let Some(report) = report
                && response["error"] == J::Null
            {
                summarize(&mut response, report, &op, false)?;
            }
            server::print_response(&job, response)
        }
        _ => fail(
            "formframe serve [--cpu-pct N] [--threads N|auto] [--renders N|auto] [--mem-mb N] [--renderer auto|gpu|cpu] [--pin|--no-pin] [--pipe NAME] | submit JOB.json|- | tool index|domain|describe|template | schema",
        ),
    }
}
fn tool_value(args: &[String]) -> R<J> {
    match args.first().map(String::as_str) {
        Some("facts") => crate::shot::facts::query(&args[1..]),
        Some("index") if args.len() == 1 => discovery::index(),
        Some("domain") if args.len() == 2 => discovery::domain(&args[1]),
        Some(cmd @ ("describe" | "index" | "controls")) => {
            let mut op = None;
            let mut domain = None;
            let mut fields = Vec::new();
            let mut with_result = false;
            let mut full = false;
            let mut compact = false;
            let mut args = args[1..].iter();
            while let Some(arg) = args.next() {
                let (flag, inline) = arg
                    .split_once('=')
                    .map_or((arg.as_str(), None), |(k, v)| (k, Some(v)));
                match flag {
                    "--with-result" if inline.is_none() => with_result = true,
                    "--full" if inline.is_none() && cmd == "describe" => full = true,
                    "--compact" if inline.is_none() && cmd == "describe" => compact = true,
                    "--op" | "--domain" | "--fields" => {
                        let value = match inline {
                            Some(v) if !v.trim().is_empty() => v,
                            Some(_) => return fail(&format!("missing {flag} value")),
                            None => option_value(flag, args.next())?.as_str(),
                        };
                        if flag == "--fields" {
                            for path in value.split(',').map(str::trim) {
                                if path.is_empty() {
                                    return fail("empty path in --fields");
                                }
                                if !fields.iter().any(|p| p == path) {
                                    fields.push(path.to_owned());
                                }
                            }
                        } else {
                            let slot = if flag == "--op" { &mut op } else { &mut domain };
                            if slot.replace(value).is_some() {
                                return fail(&format!("duplicate {flag}"));
                            }
                        }
                    }
                    _ => return fail(&format!("unknown tool {cmd} argument '{arg}'")),
                }
            }
            let fields = (!fields.is_empty()).then_some(fields.as_slice());
            if cmd == "controls" {
                if domain.is_some() || with_result {
                    return fail("tool controls takes --op and --fields");
                }
                return discovery::controls(op.unwrap_or("shot"), fields);
            }
            if cmd == "index" {
                if domain.is_some() {
                    return fail("use tool domain <id> for a domain");
                }
                let op = op.ok_or("tool index --fields and --with-result require --op")?;
                return discovery::field_index(op, fields, with_result);
            }
            if op.is_some() && domain.is_some() {
                return fail("cannot combine --op and --domain in tool describe");
            }
            if compact && op.is_none() {
                return fail("tool describe --compact requires --op");
            }
            if compact && full {
                return fail("cannot combine --compact and --full in tool describe");
            }
            if let Some(op_name) = op {
                if full {
                    discovery::describe_op(op_name, fields, with_result)
                } else {
                    discovery::describe_op_summary(op_name, fields, with_result, compact)
                }
            } else if let Some(dom) = domain {
                if fields.is_some() {
                    return fail("--fields requires --op");
                }
                discovery::describe_domain(dom, with_result)
            } else if with_result || fields.is_some() {
                fail("--fields and --with-result require --op (or --domain for --with-result)")
            } else {
                Ok((*crate::ext::job_schema()).clone())
            }
        }
        Some("search") => {
            let mut words: Vec<String> = Vec::new();
            let mut op: Option<String> = None;
            let compact = args.iter().any(|s| s == "--compact");
            let mut limit = if compact { 1 } else { 20 };
            let mut i = 1;
            while i < args.len() {
                let flag = args[i].as_str();
                let value = |name: &str| -> R<String> {
                    match flag.strip_prefix(&format!("{name}=")) {
                        Some(v) => Ok(v.to_owned()),
                        None => Ok(args
                            .get(i + 1)
                            .ok_or(format!("missing {name} value"))?
                            .clone()),
                    }
                };
                let step = if flag.contains('=') { 1 } else { 2 };
                if flag == "--op" || flag.starts_with("--op=") {
                    op = Some(value("--op")?);
                    i += step;
                } else if flag == "--limit" || flag.starts_with("--limit=") {
                    let v = value("--limit")?;
                    limit = v
                        .parse()
                        .map_err(|_| format!("--limit takes a count, got '{v}'"))?;
                    i += step;
                } else if flag.starts_with('-') {
                    if flag != "--compact" {
                        return fail(&format!("unknown tool search flag '{flag}'"));
                    }
                    i += 1;
                } else {
                    words.push(flag.to_owned());
                    i += 1;
                }
            }
            let input = words.join(" ");
            let result = if input.contains(',') || compact {
                let mut rows = std::collections::BTreeMap::new();
                let mut noted = false;
                for term in input.split(',').map(str::trim) {
                    if rows.contains_key(term) {
                        continue;
                    }
                    if compact
                        && limit == 1
                        && let Some(route) = discovery::compact_route(term, op.as_deref())
                    {
                        rows.insert(term.to_owned(), route);
                        continue;
                    }
                    let mut found = discovery::search(&[term.to_owned()], op.as_deref(), limit)?;
                    if compact {
                        let mut paths = vec![];
                        if let Ok(command) = found["cli"].s() {
                            paths.push(st(command));
                        }
                        for field in found["fields"].items()? {
                            for name in field["ops"].items()? {
                                paths.push(st(&format!("{}.{}", name.s()?, field["path"].s()?)));
                            }
                        }
                        let fields_empty = paths.is_empty();
                        let addin = crate::ext::addin_for(&term.to_lowercase());
                        for item in found["ops"].items()? {
                            let name = item["op"].s()?;
                            if fields_empty || addin.is_some_and(|a| a.ops.contains(&name)) {
                                paths.push(st(item["command"].s().unwrap_or(name)));
                            }
                        }
                        for item in found["tools"].list()? {
                            paths.push(st(&format!("tool {}", item["tool"].s()?)));
                        }
                        let partial = found["partial"] != J::Null;
                        found = crate::arr(paths);
                        if partial {
                            found = obj([("partial", found)]);
                        }
                    }
                    if !compact && found["quality_gap"] != J::Null {
                        if noted && let J::Obj(row) = &mut found {
                            row.remove("quality_gap");
                        }
                        noted = true;
                    }
                    rows.insert(term.to_owned(), found);
                }
                J::Obj(rows)
            } else {
                discovery::search(&words, op.as_deref(), limit)?
            };
            Ok(result)
        }
        Some("preset") if args.len() <= 3 => {
            discovery::preset(&args[1..].iter().map(String::as_str).collect::<Vec<_>>())
        }
        Some("template") => {
            let mut target = None;
            let mut minimal = false;
            for arg in &args[1..] {
                if arg == "--minimal" {
                    minimal = true;
                } else if arg.starts_with('-') {
                    return fail(&format!("unknown tool template flag '{arg}'"));
                } else if target.is_none() {
                    target = Some(arg.as_str());
                } else {
                    return fail("tool template accepts at most one template name");
                }
            }
            discovery::template(target, minimal)
        }
        _ => fail("expected index, controls, domain, describe, search, facts, template or preset"),
    }
}
fn run_tool(args: &[String]) -> R<()> {
    match args.first().map(String::as_str) {
        Some("beat-review") => {
            let [_, file] = args else {
                return fail("usage: formframe tool beat-review JOB.json --json");
            };
            println!("{}", beat_review::report(Path::new(file))?.reply_text());
            Ok(())
        }
        Some("camera-motion") => {
            println!("{}", camera_motion::report(&args[1..])?.dump());
            Ok(())
        }
        Some("region") => {
            println!("{}", region::report(&args[1..])?.dump());
            Ok(())
        }
        Some("screening") => {
            println!("{}", screening::report(&args[1..])?.dump());
            Ok(())
        }
        Some("reel") => {
            let result = reel::report(&args[1..], crate::media::ffmpeg())?;
            println!("{}", result.dump());
            Ok(())
        }
        Some("describe") if args.len() == 1 => {
            println!("{}", discovery::full_schema_json());
            Ok(())
        }
        Some("facts" | "index" | "controls" | "describe" | "search") => {
            println!("{}", tool_value(args)?.dump());
            Ok(())
        }
        Some("domain") if args.len() == 2 => {
            println!("{}", tool_value(args)?.dump());
            Ok(())
        }
        Some("template") => {
            if args.iter().any(|a| a == "--script") {
                let args = args
                    .iter()
                    .filter(|a| *a != "--script")
                    .cloned()
                    .collect::<Vec<_>>();
                print!("{}", job_script::print(&tool_value(&args)?));
            } else {
                println!("{}", tool_value(args)?.dump());
            }
            Ok(())
        }
        // either form in, the request out: JSON on stdout (sizes on stderr), or script text with --script
        Some("script") if args.len() == 2 || (args.len() == 3 && args[2] == "--script") => {
            let (_, request, _) = load_job(Path::new(&args[1]), None)?;
            if args.len() == 3 {
                print!("{}", job_script::print(&request));
                return Ok(());
            }
            let text = request.dump();
            println!("{text}");
            let mut sizes = obj([("request_bytes", num(text.len()))]);
            if let Ok(m) = std::fs::metadata(&args[1]) {
                sizes["input_bytes"] = num(m.len() as usize);
            }
            eprintln!("{}", sizes.dump());
            Ok(())
        }
        Some("preset") if args.len() <= 3 => {
            println!("{}", tool_value(args)?.dump());
            Ok(())
        }
        Some("vfx-review") if args.len() == 3 => {
            let report = vfx_review::review(Path::new(&args[1]), Path::new(&args[2]))?;
            println!("{}", report.dump());
            Ok(())
        }
        Some("shader-prelude") if args.len() == 2 && args[1] == "screen" => {
            print!(
                "{}// screen_shaders[].uniforms: one `uniform <float|vec2|vec3|vec4> <key>;` line per key your file does not declare\n\n// your .glsl file (line 1 = first line of the file)\n{}",
                crate::screen_shader::PRELUDE,
                crate::screen_shader::MAIN
            );
            Ok(())
        }
        Some("shader-prelude") if args.len() == 1 => {
            print!(
                "{}// custom_shader.uniforms: one `uniform <float|vec2|vec3|vec4> <key>;` line per key your file does not declare\n\n// your .glsl file (line 1 = first line of the file)\n{}",
                crate::gpu::CUSTOM_FS_PRELUDE,
                crate::gpu::CUSTOM_FS_MAIN
            );
            Ok(())
        }
        _ => fail(
            "usage: formframe tool [index [--op <op> [--fields path] [--with-result]] | domain <domain> | describe [--op <op> [--fields a,b.c] [--compact|--full]] [--domain <domain>] [--with-result] | search <word>... [--op <op>] [--limit N] | template [list|<op|workflow>] [--minimal] [--script] | script JOB [--script] | vfx-review BASE EFFECT | preset [<family>] [<name>] | shader-prelude [screen] | <measurement> --help --json]. See formframe tool --help",
        ),
    }
}

/// Compatibility name for [`run_cli_with_extensions`].
pub fn run_cli_with_registry(registry: Option<ext::ExtensionRegistry>) {
    run_cli_with_extensions(registry)
}

/// Runs the CLI; `None` is the Community build, `Some` statically links extension hooks.
pub fn run_cli_with_extensions(registry: Option<ext::ExtensionRegistry>) {
    if let Some(reg) = registry {
        ext::install_global(reg);
    }
    if let Err(e) = entry() {
        let mut msg = obj([("error", st(&e.to_string()))]);
        if let Some(he) = e.downcast_ref::<crate::HintError>() {
            msg["hint"] = st(&he.hint);
            if let Some(dym) = &he.did_you_mean {
                msg["did_you_mean"] = st(dym);
            }
        }
        let msg = msg.dump();
        if std::env::args().any(|a| a == "--json") {
            println!("{msg}");
        } else {
            eprintln!("{msg}");
        }
        std::process::exit(1)
    }
}
