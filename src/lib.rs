mod anim_layers;
mod assemble;
mod audio;
mod autorig;
mod autostart;
mod autotune;
mod bake;
mod batch;
mod buffers;
mod clip_edit;
mod constraints;
pub mod contract_types;
pub mod discovery;
mod dynamics;
mod edit;
mod environment;
pub mod explore;
pub mod ext;
pub mod film;
mod fluid2d;
mod forma;
mod framing;
pub mod gate;
pub mod gpu;
mod grip_qa;
pub mod image;
pub mod img_decode;
mod jobs;
pub mod json;
pub mod ledger;
mod kinematics;
mod landmarks;
mod material;
pub mod math;
mod mesh_bvh;
mod mesh_health;
mod mesh_polish;
mod mesh_qa;
mod mesh_simplify;
mod micro_motion;
pub mod model;
mod motion;
mod motion_diff;
mod motion_sheet;
mod multiview;
pub mod noise;
mod observation;
pub mod override_merge;
pub mod ops;
pub mod parallel;
mod physics;
pub mod probe;
mod pose_synth;
pub mod quality;
mod reach;
mod readability;
mod reference;
mod render;
mod render_types;
mod replay;
mod retopo;
pub mod rig;
pub mod server;
mod shadow;
pub mod shader_contract;
mod shape_diff;
mod shell;
pub mod shot;
pub mod shot_beats;
mod shot_world;
mod silhouette;
mod stages;
mod surface;
pub mod system;
mod take;
mod text;
mod timeline;
pub mod tracks;
mod trails;
mod tx;
pub mod validate;
mod vfx;
mod video;

pub use dynamics::flight_trajectory;
pub use ext::{GateScoreHook as GateTelemetryHook, PhysicsStepHook as PhysicsSubstepHook};
pub use json::{J, arr, num, nums, obj, parse, st};
pub use math::{M, Q, Tr, V};
pub use model::{Model, World};

use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};
use validate::request as validate;

pub type R<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;
pub fn fail<T>(s: &str) -> R<T> {
    Err(s.to_string().into())
}
pub(crate) fn read_config(p: &Path) -> R<J> {
    parse(&buffers::read_file(p, 48 << 20)?)
}
pub fn read_json(p: &Path) -> R<J> {
    parse(&buffers::read_file(p, 4 << 20)?)
}
static NEXT: AtomicUsize = AtomicUsize::new(0);
struct RemoveOnDrop(PathBuf);
impl Drop for RemoveOnDrop {
    fn drop(&mut self) {
        if !self.0.as_os_str().is_empty() {
            for attempt in 0..10 {
                match fs::remove_file(&self.0) {
                    Ok(()) => break,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
                    Err(_) if attempt < 9 => {
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        }
    }
}
pub struct Output {
    file: File,
    path: PathBuf,
    tmp: PathBuf,
    cleanup: RemoveOnDrop,
}
impl Output {
    fn new(p: &Path) -> R<Self> {
        Self::staged(p, "part")
    }
    fn staged(p: &Path, extension: &str) -> R<Self> {
        Self::staged_with(p, extension, false)
    }
    pub(crate) fn staged_replace(p: &Path, extension: &str) -> R<Self> {
        Self::staged_with(p, extension, true)
    }
    fn staged_with(p: &Path, extension: &str, allow_existing: bool) -> R<Self> {
        if !allow_existing && p.exists() {
            return fail(&format!("output already exists: {}", p.display()));
        }
        let name = p.file_name().ok_or("missing filename")?.to_string_lossy();
        let tmp = p.with_file_name(format!(
            ".{name}.{}.{}.{extension}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let file = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        Ok(Self {
            file,
            path: p.into(),
            cleanup: RemoveOnDrop(tmp.clone()),
            tmp,
        })
    }
    fn finish(self) -> R<()> {
        self.seal()?.publish()
    }
    pub(crate) fn finish_replace(self) -> R<()> {
        self.seal()?.publish_replace()
    }
    fn seal(mut self) -> R<Sealed> {
        self.file.flush()?;
        self.file.sync_all()?;
        Ok(self.into_sealed())
    }
    fn seal_buffered(mut self) -> R<Sealed> {
        if std::env::var_os("FORMFRAME_FSYNC").as_deref() == Some(std::ffi::OsStr::new("1")) {
            return self.seal();
        }
        self.file.flush()?;
        Ok(self.into_sealed())
    }
    fn into_sealed(mut self) -> Sealed {
        self.cleanup.0.clear();
        Sealed {
            path: std::mem::take(&mut self.path),
            tmp: std::mem::take(&mut self.tmp),
        }
    }
}
struct Sealed {
    path: PathBuf,
    tmp: PathBuf,
}
impl Sealed {
    fn publish(self) -> R<()> {
        system::publish(&self.tmp, &self.path)
    }
    fn publish_replace(self) -> R<()> {
        system::publish_replace(&self.tmp, &self.path)
    }
}
impl Drop for Sealed {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.tmp);
    }
}
fn tick() -> R<()> {
    system::tick()
}
pub(crate) fn run(j: &J, m: &model::Model) -> R<J> {
    let op = j["op"].s()?;
    if let Some(reg) = ext::current()
        && let Some(handler) = reg.find_op(op)
    {
        return handler.execute(j);
    }
    match op {
        "retopo" => retopo::execute(m, j),
        "rig" => autorig::execute(m, j),
        "align" => reference::align(m, j),
        "score" => quality::score(m, j),
        "diff" => quality::diff(m, j),
        "root-motion" => stages::root(m, j),
        "inspect" if j["compact"] == J::Bool(true) => m.compact(),
        "inspect" => m.inspect(),
        "mesh-qa" => mesh_qa::execute(m, j),
        "mesh-polish" => mesh_polish::execute(m, j),
        "shape-diff" => shape_diff::execute(m, j),
        "shell" => shell::execute(m, j),
        "calibrate-camera" => silhouette::calibrate(m, j),
        "silhouette-fit" => silhouette::fit(m, j),
        "clip-edit" => clip_edit::edit(m, j),
        "motion-sheet" => motion_sheet::execute(m, j),
        "retarget" => motion::retarget(m, j),
        "start" | "compare" | "sheet" | "trails" => render::render(m, j),
        "sample" => {
            let clip = m.clip(j["clip"].s()?)?;
            let fps = tracks::rate(&j["fps"], 30.)?;
            let mut rows = vec![];
            let bones = j["bones"]
                .items()?
                .iter()
                .map(|b| m.id(b.s()?))
                .collect::<R<Vec<_>>>()?;
            for t in j["frames"].items()? {
                let w = m.world(&clip.pose(m, t.f()? / fps));
                let mut row = obj([]);
                for (k, &id) in j["bones"].items()?.iter().zip(&bones) {
                    row[k.s()?] = nums(w[id].1.a())
                }
                rows.push(row);
                tick()?
            }
            Ok(arr(rows))
        }
        _ => {
            if ext::current().is_none() && ext::is_reserved_pro_op(op) {
                ext::pro_required_error()
            } else {
                fail("unknown op")
            }
        }
    }
}
fn read_job(path: &Path, operation: Option<&str>, dry: bool) -> R<J> {
    let (dir, mut j) = if path == Path::new("-") {
        let mut b = vec![];
        std::io::stdin().take((4 << 20) + 1).read_to_end(&mut b)?;
        if b.len() > 4 << 20 {
            return fail("job exceeds 4 MiB");
        }
        (std::env::current_dir()?, parse(&b)?)
    } else {
        let path = std::path::absolute(path)?;
        (
            path.parent().ok_or("invalid job path")?.to_owned(),
            read_json(&path)?,
        )
    };
    if !matches!(j, J::Obj(_)) {
        return fail("job must be a JSON object");
    }
    if let Some(op) = operation {
        if j["op"] != J::Null && j["op"].s()? != op {
            return fail("operation and input op disagree");
        }
        j["op"] = st(op)
    }
    if matches!(
        j["op"].s().ok(),
        Some("inspect" | "mesh-qa" | "mesh-polish" | "shape-diff")
    ) && std::env::args().any(|a| a == "--compact")
    {
        j["compact"] = J::Bool(true)
    }
    if dry {
        j["dry_run"] = J::Bool(true)
    }
    ops::resolve(&mut j, &dir)?;
    Ok(j)
}
fn split_list(s: &str) -> Vec<String> {
    s.split(',').map(|c| c.trim().to_string()).filter(|c| !c.is_empty()).collect()
}
fn option(args: &mut Vec<String>, flag: &str) -> R<Option<String>> {
    let Some(i) = args.iter().position(|s| s == flag) else {
        return Ok(None);
    };
    if i + 1 == args.len() {
        return Err(format!("missing {flag} value").into());
    }
    Ok(args.drain(i..=i + 1).nth(1))
}
fn setting(cli: Option<String>, env: &str) -> R<Option<String>> {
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
fn entry() -> R<()> {
    const MAX_WORKERS: usize = 256;
    let mut args = std::env::args().skip(1).collect::<Vec<_>>();
    if ext::current().is_none()
        && args
            .first()
            .is_some_and(|a| ext::is_reserved_pro_op(a.as_str()))
    {
        return ext::pro_required_error();
    }
    if args.first().map(String::as_str) == Some("forma")
        && !matches!(
            args.get(1).map(String::as_str),
            Some(
                "--json"
                    | "--auto-start"
                    | "--dry-run"
                    | "--pipe"
                    | "--standalone"
                    | "--threads"
                    | "--renders"
                    | "--cpu-pct"
                    | "--pin"
                    | "--no-pin"
                    | "--mem-mb"
                    | "--renderer"
            )
        )
    {
        return forma::cli(&args[1..]);
    }
    let ready_event = args
        .iter()
        .find_map(|a| a.strip_prefix("--ready-event="))
        .map(str::parse::<u32>)
        .transpose()?
        .map(autostart::prepare)
        .transpose()?;
    args.retain(|a| !a.starts_with("--ready-event="));
    if args.is_empty() || args.iter().any(|a| a == "--help" || a == "-h") {
        if args.first().map(String::as_str) == Some("tool") {
            println!(
                "FormFrame Progressive Tool Discovery:\n  formframe tool index --json\n  formframe tool domain <domain> --json\n  formframe tool describe [--op <op>] [--domain <domain>] [--fields f1,f2] [--with-result] --json\n  formframe tool template [list|<op>|<workflow>] [--minimal] --json"
            );
            return Ok(());
        }
        let schema = discovery::schema();
        if let Some(op) = args.first().filter(|s| !s.starts_with('-')) {
            if let Some(reg) = ext::current()
                && let Some(h) = reg.find_op(op)
            {
                println!("{}", h.spec().schema.dump());
                return Ok(());
            }
            let op = &schema["$defs"][format!("op_{op}").as_str()];
            if *op != J::Null {
                println!("{}", op.dump());
                return Ok(());
            }
        }
        if args.iter().any(|s| s == "--json") {
            println!("{}", schema["x-cli"].dump())
        } else {
            println!(
                "FormFrame — Headless cross-platform motion and modeling CLI (Windows / macOS / Linux)\n  formframe forma --help  |  formframe forma spec  |  formframe forma eval [OPTIONS] FILE\n  formframe tool index --json  |  formframe tool domain <domain> --json  |  formframe tool describe --op <op> [--fields a,b] --json  |  formframe tool template <op|workflow> --json\n  formframe serve [--cpu-pct N] [--threads N|auto] [--renders N|auto] [--mem-mb N] [--renderer cpu|gpu|auto] [--pin|--no-pin] [--pipe NAME]\n  formframe <command>|submit [--auto-start] [--pipe NAME] [--cpu-pct N] [--mem-mb N] [--renderer cpu|gpu|auto] [--standalone [--threads N|auto] [--renders N|auto] [--pin|--no-pin]] [--dry-run] [--json] [shot gate: --explore a[,b] --allow codes --final --no-autotune --scope NAME --override f.json,k=v --out-patch P [--pick-cell N]] JOB.json|-\n  formframe explore a[,b] JOB.json|-   (= shot --explore)\n  Environment: FORMFRAME_THREADS, FORMFRAME_RENDERS (1..=256|auto), FORMFRAME_CPU_PCT (10..=100, default 80 on Windows), FORMFRAME_MEM_MB (256..=65536), FORMFRAME_RENDERER (cpu|gpu|auto, default auto = GPU first with CPU fallback), FORMFRAME_CACHE_TTL_S (default 300, 0=off), FORMFRAME_FORMA_BIN, FORMFRAME_PIPE, FORMFRAME_PIN=1, FORMFRAME_NO_PIN=1, FORMFRAME_NO_AUTOTUNE=1, FORMFRAME_AUTOTUNE_DIR\n  formframe <command> --help  |  formframe tool describe --json"
            );
            let mut cmds: Vec<String> = schema["$defs"]
                .obj()?
                .keys()
                .filter_map(|k| k.strip_prefix("op_").map(str::to_owned))
                .collect();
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
    let standalone = args.iter().any(|s| s == "--standalone");
    let pin = if args.iter().any(|s| s == "--no-pin") {
        false
    } else {
        args.iter().any(|s| s == "--pin")
            || (std::env::var("FORMFRAME_PIN").as_deref() == Ok("1")
                && std::env::var("FORMFRAME_NO_PIN").as_deref() != Ok("1"))
    };
    let pipe = setting(option(&mut args, "--pipe")?, "FORMFRAME_PIPE")?;
    let mut gate = autotune::GateOpts {
        // Intentional looks exempted from the shot probe, e.g. `--allow chromatic_skew,hero_occlusion`.
        allow: option(&mut args, "--allow")?.map(|s| split_list(&s)).unwrap_or_default(),
        scope: option(&mut args, "--scope")?,
        overrides: option(&mut args, "--override")?,
        out_patch: option(&mut args, "--out-patch")?.map(PathBuf::from),
        pick_cell: option(&mut args, "--pick-cell")?
            .map(|n| n.parse::<usize>().ok().filter(|n| (1..=9).contains(n)).ok_or("--pick-cell expects 1..9"))
            .transpose()?,
        explore: option(&mut args, "--explore")?.map(|s| split_list(&s)),
        ..Default::default()
    };
    let renderer = setting(option(&mut args, "--renderer")?, "FORMFRAME_RENDERER")?;
    if let Some(ref mode) = renderer {
        system::set_default_renderer(mode)?;
    }
    args.retain(|s| s != "--standalone");
    let local = standalone || args.first().is_some_and(|s| s == "serve");
    let auto_start = args.iter().any(|s| s == "--auto-start");
    let cpu_pct = if local || auto_start {
        limit(&mut args, "--cpu-pct", "FORMFRAME_CPU_PCT", 10, 100)?
    } else {
        None
    };
    let mem_mb = if local || auto_start {
        limit(&mut args, "--mem-mb", "FORMFRAME_MEM_MB", 256, 65536)?
    } else {
        None
    };
    if local || auto_start {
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
    let limits = if local || auto_start {
        let cores = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4);
        let auto_threads = cores.clamp(1, MAX_WORKERS);
        let default_threads = cpu_pct.map_or_else(
            || (cores * 3 / 4).clamp(2, 32),
            |pct| (cores.saturating_mul(pct) / 100).clamp(1, 128),
        );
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
        matches!(
            s.as_str(),
            "inspect" | "mesh-qa" | "mesh-polish" | "shape-diff" | "submit"
        )
    }) {
        args.retain(|s| s != "--compact")
    }
    let dry = args.iter().any(|a| a == "--dry-run");
    gate.is_final = args.iter().any(|a| a == "--final");
    gate.no_autotune = args.iter().any(|a| a == "--no-autotune");
    args.retain(|a| {
        a != "--dry-run"
            && a != "--final"
            && a != "--no-autotune"
            && a != "--json"
            && a != "--human"
            && a != "--auto-start"
            && a != "--notify-ready"
    });
    // `formframe explore a[,b] JOB.json` = `formframe shot --explore a[,b] JOB.json`.
    if args.first().map(String::as_str) == Some("explore") && args.len() == 3 {
        gate.explore = Some(split_list(&args[1]));
        args = vec!["shot".into(), args.remove(2)];
    }
    if args.first().map(String::as_str) == Some("tool") {
        return run_tool(&args[1..]);
    }
    // One runtime per standalone process, reused when the autotune gate renders explore cells.
    let mut runtime = None;
    let mut send = |j: &J| -> R<J> {
        if !standalone {
            return server::request(j, auto_start, launch_opts);
        }
        if runtime.is_none() {
            if pipe.is_some() {
                server::pipe_name(pipe.as_deref())?;
            }
            let (threads, renders) = limits.unwrap();
            system::init(threads, pin, cpu_pct, standalone, mem_mb)?;
            runtime = Some(server::Runtime::new(threads, renders));
        }
        let rt = runtime.as_ref().unwrap();
        let response = server::response(j, rt, 0.0);
        rt.jobs.wait_until_idle();
        Ok(response)
    };
    match args.first().map(String::as_str) {
        Some("schema") if args.len() == 1 => {
            println!("{}", discovery::full_schema_json());
            Ok(())
        }
        Some("serve") if args.len() == 1 && !standalone => {
            let (threads, renders) = limits.unwrap();
            system::init(threads, pin, cpu_pct, standalone, mem_mb)?;
            server::serve(threads, renders, ready_event, pipe.as_deref())
        }
        Some("shell")
            if args.len() >= 2
                && args[1] != "-"
                && !args[1].to_ascii_lowercase().ends_with(".json") =>
        {
            let mut job = shell::parse_cli(&args[1..])?;
            if dry {
                job["dry_run"] = J::Bool(true);
            }
            ops::resolve(&mut job, &std::env::current_dir()?)?;
            let response = autotune::run(&job, None, &gate, &mut send)?;
            server::print_response(&job, response)
        }
        Some(_) if args.len() == 2 || (standalone && args.len() == 1) => {
            let operation = (args.len() == 2 && args[0] != "submit").then(|| args[0].as_str());
            let job = read_job(Path::new(args.last().unwrap()), operation, dry)?;
            let job_path = Path::new(args.last().unwrap());
            let response = autotune::run(&job, (job_path != Path::new("-")).then_some(job_path), &gate, &mut send)?;
            server::print_response(&job, response)
        }
        _ => fail(
            "formframe serve [--cpu-pct N] [--threads N|auto] [--renders N|auto] [--mem-mb N] [--renderer auto|gpu|cpu] [--pin|--no-pin] [--pipe NAME] | submit JOB.json|- | tool index|domain|describe|template | schema",
        ),
    }
}
fn run_tool(args: &[String]) -> R<()> {
    match args.first().map(String::as_str) {
        Some("index") if args.len() == 1 => {
            println!("{}", discovery::index()?.dump());
            Ok(())
        }
        Some("domain") if args.len() == 2 => {
            println!("{}", discovery::domain(&args[1])?.dump());
            Ok(())
        }
        Some("describe") if args.len() == 1 => {
            println!("{}", discovery::full_schema_json());
            Ok(())
        }
        Some("describe") => {
            let mut op: Option<String> = None;
            let mut domain: Option<String> = None;
            let mut fields: Option<Vec<String>> = None;
            let mut with_result = false;
            let mut i = 1;
            while i < args.len() {
                let flag = args[i].as_str();
                if flag == "--with-result" {
                    with_result = true;
                    i += 1;
                } else if let Some(val) = flag.strip_prefix("--op=") {
                    op = Some(val.to_owned());
                    i += 1;
                } else if flag == "--op" {
                    i += 1;
                    op = Some(args.get(i).ok_or("missing --op value")?.clone());
                    i += 1;
                } else if let Some(val) = flag.strip_prefix("--domain=") {
                    domain = Some(val.to_owned());
                    i += 1;
                } else if flag == "--domain" {
                    i += 1;
                    domain = Some(args.get(i).ok_or("missing --domain value")?.clone());
                    i += 1;
                } else if let Some(val) = flag.strip_prefix("--fields=") {
                    fields = Some(
                        val.split(',')
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_owned)
                            .collect(),
                    );
                    i += 1;
                } else if flag == "--fields" {
                    i += 1;
                    let val = args.get(i).ok_or("missing --fields value")?;
                    fields = Some(
                        val.split(',')
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_owned)
                            .collect(),
                    );
                    i += 1;
                } else {
                    return fail(&format!("unknown tool describe argument '{flag}'"));
                }
            }
            if op.is_some() && domain.is_some() {
                return fail("cannot combine --op and --domain in tool describe");
            }
            if let Some(op_name) = op {
                let res = discovery::describe_op(&op_name, fields.as_deref(), with_result)?;
                println!("{}", res.dump());
                Ok(())
            } else if let Some(dom) = domain {
                if fields.is_some() {
                    return fail("--fields requires --op");
                }
                let res = discovery::describe_domain(&dom, with_result)?;
                println!("{}", res.dump());
                Ok(())
            } else if with_result || fields.is_some() {
                fail("--fields and --with-result require --op (or --domain for --with-result)")
            } else {
                println!("{}", discovery::full_schema_json());
                Ok(())
            }
        }
        Some("template") => {
            let mut target: Option<&str> = None;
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
            println!("{}", discovery::template(target, minimal)?.dump());
            Ok(())
        }
        _ => fail(
            "usage: formframe tool [index | domain <domain> | describe [--op <op> [--fields a,b]] [--domain <domain>] [--with-result] | template [list|<op|workflow>] [--minimal]]",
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
        let msg = obj([
            ("error", st(&e.to_string())),
            (
                "hint",
                st("Check command/fields with: formframe tool index | formframe tool describe --op <op>."),
            ),
        ])
        .dump();
        if std::env::args().any(|a| a == "--json") {
            println!("{msg}");
        } else {
            eprintln!("{msg}");
        }
        std::process::exit(1)
    }
}
