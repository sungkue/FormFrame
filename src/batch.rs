use crate::{
    Output, R, fail,
    gate::{Verdict, verdict_of},
    json::*,
    ops::CamerasOut,
};
use std::{collections::BTreeMap, fs, io::Write, path::Path, sync::Mutex};
mod mograph;
mod revision;
pub(crate) mod sha256;
use sha256::{Hash, file_hashes, hash_file};
pub fn save(p: &Path, j: &J) -> R<()> {
    let mut f = Output::new(p)?;
    f.file.write_all(j.dump().as_bytes())?;
    f.finish()
}
fn part(s: &str) -> R<&str> {
    let upper = s.to_ascii_uppercase();
    if s.is_empty()
        || s.len() > 96
        || !s
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '-')
        || ["CON", "PRN", "NUL", "AUX", "COM1", "LPT1"].contains(&upper.as_str())
        || upper.starts_with("COM") && upper[3..].parse::<u32>().is_ok()
        || upper.starts_with("LPT") && upper[3..].parse::<u32>().is_ok()
    {
        return fail("use a unique action/version/step name made of letters, digits, _ or -");
    }
    Ok(s)
}
/// What `@id` (the step's product) or `@id.a.b` names in a finished step's record; null if absent.
fn referenced<'a>(s: &str, done: &'a Done) -> R<&'a J> {
    let mut path = s[1..].split('.').peekable();
    let id = path.next().unwrap();
    let mut value = done
        .get(id)
        .ok_or_else(|| format!("unknown previous step @{id}"))?;
    if path.peek().is_none() {
        return Ok(&value["product"]);
    }
    for k in path {
        value = match value {
            J::Arr(items) => k
                .parse::<usize>()
                .ok()
                .and_then(|i| items.get(i))
                .unwrap_or(&J::Null),
            _ => &value[k],
        }
    }
    Ok(value)
}
fn substitute(j: &mut J, done: &Done, dry: bool) -> R<()> {
    match j {
        J::Str(s) if s.starts_with('@') && s != "@rest" => {
            let value = referenced(s, done)?;
            if *value == J::Null && !dry {
                return fail(&format!("step reference {s} has no value"));
            }
            if *value != J::Null {
                *j = value.clone()
            }
        }
        J::Obj(m) => {
            for v in m.values_mut() {
                substitute(v, done, dry)?
            }
        }
        J::Arr(v) => {
            for x in v {
                substitute(x, done, dry)?
            }
        }
        _ => {}
    }
    Ok(())
}
pub(crate) fn digest(job: &J) -> R<String> {
    digest_as(job, job)
}
/// The running executable, opened once. The handle keeps the image a daemon runs readable after an
/// update removes or replaces the file. Linux names that image directly; elsewhere the path is only
/// certain at start, so `server::serve` calls this before it accepts work.
pub(crate) fn engine_image() -> R<&'static Mutex<fs::File>> {
    static IMAGE: std::sync::OnceLock<Mutex<fs::File>> = std::sync::OnceLock::new();
    if let Some(image) = IMAGE.get() {
        return Ok(image);
    }
    let running = cfg!(target_os = "linux")
        .then(|| fs::File::open("/proc/self/exe").ok())
        .flatten();
    let file = match running {
        Some(file) => file,
        None => fs::File::open(std::env::current_exe()?)?,
    };
    Ok(IMAGE.get_or_init(|| Mutex::new(file)))
}
/// The handle has one read position, also after a hash that was canceled halfway: start at 0.
fn engine_digest() -> R<String> {
    use std::io::Seek;
    let mut image = engine_image()?.lock().unwrap();
    image.rewind()?;
    let len = image.metadata()?.len();
    sha256::stream_digest(&*image, len)
}
// A previous version may use different batch-owned paths. Always hash the current
// request's actual files even when comparing to the earlier JSON description.
fn digest_as(job: &J, description: &J) -> R<String> {
    static ENGINE: Mutex<Option<String>> = Mutex::new(None);
    let mut hash = Hash::new()?;
    // Concurrent first steps share one read. A canceled hash leaves the next caller free to retry.
    {
        let mut engine = ENGINE.lock().unwrap();
        if engine.is_none() {
            *engine = Some(engine_digest()?);
        }
        hash.add(engine.as_ref().unwrap().as_bytes())?;
    }
    hash.add(description.dump().as_bytes())?;
    // Shared by batch receipts, cross-version reuse and --frame-cache. Built-ins
    // are covered by the executable above. External defaults live outside it.
    if let Some(signature) = crate::preset_pack::signature(job)? {
        hash.add(b"\0formframe:presets:v1\0")?;
        hash.add(signature.as_bytes())?;
    }
    fn hash_input_path(h: &mut Hash, p: &str) -> R<()> {
        // Built-in meshes are part of the executable already hashed above.
        if p.starts_with('@') || p.starts_with("builtin:") {
            return Ok(());
        }
        let path = Path::new(p);
        if !path.is_file() {
            return fail(&format!("missing input: {p}"));
        }
        let ext = path.extension().unwrap_or_default();
        let digest = if ext.eq_ignore_ascii_case("gltf") {
            // Keep the existing rig validation, including short buffers and required extensions.
            crate::model::Model::load_cached(path, false)?.1
        } else if ext.eq_ignore_ascii_case("glb") {
            crate::model::Model::source_digest(path)?
        } else {
            hash_file(path)?
        };
        h.add(digest.as_bytes())
    }
    fn walk_view_paths(h: &mut Hash, j: &J) -> R<()> {
        match j {
            J::Str(p) => hash_input_path(h, p)?,
            J::Obj(m) => {
                for v in m.values() {
                    walk_view_paths(h, v)?;
                }
            }
            J::Arr(a) => {
                for v in a {
                    walk_view_paths(h, v)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
    let op = job["op"].s()?;
    let metadata = crate::ops::lookup(op).map(|o| o.meta()).unwrap_or_default();
    // Multiple actors can use the same file. The job hash already records all their paths.
    let mut seen = std::collections::BTreeSet::new();
    for (_, p) in crate::validate::collect_input_paths(job)? {
        if !seen.contains(&p) {
            hash_input_path(&mut hash, &p)?;
            seen.insert(p);
        }
    }
    if let Some(guard) = crate::ext::current().and_then(|reg| reg.batch_guard) {
        for path in guard(job, None)? {
            if !seen.contains(&path) {
                hash_input_path(&mut hash, &path)?;
                seen.insert(path);
            }
        }
    }
    if metadata.needs_tool_hash && job["mode"].s().ok() == Some("instant_meshes") {
        hash.add(hash_file(&crate::retopo::tool_path(job)?)?.as_bytes())?
    }
    // script_file is not a validated input (it may be a pipe), but its text decides the GLB.
    if op == "make-model"
        && let Ok(p) = job["script_file"].s()
    {
        hash_input_path(&mut hash, p)?;
    }
    if matches!(op, "score" | "overlay" | "trails")
        && job["views2d"].s().is_ok_and(|p| {
            !Path::new(p)
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("npz"))
        })
    {
        walk_view_paths(&mut hash, &crate::stages::named_views(job, "views2d")?)?
    }
    if job["views"].s().is_ok() {
        walk_view_paths(&mut hash, &crate::stages::view_sources(job)?)?;
    }
    let shot_still_without_ffmpeg = op == "shot"
        && (crate::shot::tracks_only(job)
            || ((job["frame"] != J::Null || job["format"].s().ok() == Some("png_seq"))
                && job["background"]["image"] == J::Null
                && job["audio"] == J::Null
                && !["vfx_trails", "ribbon_trails"].iter().any(|k| {
                    job[*k]
                        .list()
                        .is_ok_and(|l| l.iter().any(|x| x["texture"] != J::Null))
                })
                && !job["vfx_particles"]
                    .list()
                    .is_ok_and(|l| l.iter().any(|x| x["texture"] != J::Null))));
    if (metadata.needs_ffmpeg_hash || (op == "score" && job["video"] != J::Null))
        && !shot_still_without_ffmpeg
        && (op != "trails" || job["video"] != J::Null)
    {
        let ffprobe = (op != "beat-detect").then(crate::media::ffprobe);
        for exe in std::iter::once(crate::media::ffmpeg()).chain(ffprobe) {
            // a bare "ffmpeg" fallback (none on PATH) is not a file and adds nothing;
            // metadata, not content: hashing a 227 MB ffmpeg build costs ~1 s per batch
            if exe.is_file() {
                hash.add(crate::media::exe_identity(exe)?.as_bytes())?
            }
        }
    }
    hash.finish()
}
fn pathval(p: &Path) -> J {
    st(&p.to_string_lossy())
}
type Done = BTreeMap<String, J>;
type ActionResult = (J, Vec<String>);
pub(crate) fn dependencies(step: &J) -> std::collections::BTreeSet<String> {
    fn walk(j: &J, out: &mut std::collections::BTreeSet<String>) {
        match j {
            J::Str(s) if s.starts_with('@') && s != "@rest" => {
                out.insert(s[1..].split('.').next().unwrap().to_owned());
            }
            J::Obj(m) => m.values().for_each(|v| walk(v, out)),
            J::Arr(v) => v.iter().for_each(|x| walk(x, out)),
            _ => {}
        }
    }
    let mut out = Default::default();
    walk(step, &mut out);
    out
}
type Comparison = fn(&f64, &f64) -> bool;
const COMPARISONS: [(&str, Comparison); 6] = [
    ("<", f64::lt),
    ("<=", f64::le),
    (">", f64::gt),
    (">=", f64::ge),
    ("==", f64::eq),
    ("!=", f64::ne),
];
/// One `only_if` condition: the number at `path` compared with `value`.
#[derive(Clone, Debug)]
struct Condition {
    path: String,
    op: &'static str,
    holds: Comparison,
    value: f64,
}
/// `only_if` is one `[reference, comparison, number]` triple or an array of them.
fn conditions(v: &J) -> R<Vec<Condition>> {
    let Ok(list) = v.items() else {
        return fail(&shape_error(v));
    };
    let triples = if list.first().is_some_and(|c| c.items().is_ok()) {
        list
    } else {
        std::slice::from_ref(v)
    };
    triples
        .iter()
        .map(|c| {
            let parsed = match c.items() {
                Ok([path, op, value]) => (path.s(), op.s(), value.f()),
                _ => return fail(&shape_error(c)),
            };
            let (Ok(path), Ok(op), Ok(value)) = parsed else {
                return fail(&shape_error(c));
            };
            match COMPARISONS.iter().find(|(name, _)| *name == op) {
                Some(&(op, holds)) if path.starts_with('@') && path != "@rest" => Ok(Condition {
                    path: path.to_owned(),
                    op,
                    holds,
                    value,
                }),
                _ => fail(&shape_error(c)),
            }
        })
        .collect()
}
fn shape_error(got: &J) -> String {
    format!(
        "expected [\"@step.result.<path>\", one of {}, number] or an array of them, got {}",
        COMPARISONS.map(|(name, _)| name).join(" "),
        got.dump()
    )
}
/// Per step: the ids it waits for and its parsed `only_if`.
fn graph(steps: &[J]) -> R<Vec<(std::collections::BTreeSet<String>, Vec<Condition>)>> {
    let mut seen = BTreeMap::new();
    let mut writers = BTreeMap::<&str, &str>::new();
    let mut ids = std::collections::BTreeSet::new();
    let mut graph = Vec::new();
    for s in steps {
        let id = part(s["id"].s()?)?;
        if !ids.insert(id.to_lowercase()) {
            return fail(&format!(
                "duplicate step id '{id}' (ids are case-insensitive); rename one of the steps"
            ));
        }
        let mut deps = dependencies(s);
        // A literal path to a preceding step's side output also orders the steps. Input errors
        // are reported by the step itself, alongside the other errors of a dry run.
        if !writers.is_empty()
            && let Ok(inputs) = crate::validate::collect_input_paths(s)
        {
            for (_, path) in inputs {
                if let Some(&writer) = writers.get(path.as_str()) {
                    deps.insert(writer.to_owned());
                }
            }
        }
        for path in side_outputs(s) {
            if !path.starts_with('@') {
                writers.insert(path, id);
            }
        }
        if s["only_if_pass"] != J::Null {
            deps.insert(
                part(
                    s["only_if_pass"]
                        .s()?
                        .strip_prefix('@')
                        .ok_or("only_if_pass requires @step")?,
                )?
                .to_owned(),
            );
        }
        let only_if = if s["only_if"] == J::Null {
            Vec::new()
        } else {
            conditions(&s["only_if"]).map_err(|e| format!("step {id}: only_if: {e}"))?
        };
        for d in &deps {
            let background = seen.get(d.as_str()).ok_or_else(|| {
                let all = steps.iter().filter_map(|s| s["id"].s().ok());
                if d == id {
                    format!("step {id}: a step cannot reference itself (@{d})")
                } else if all.clone().any(|other| other == d.as_str()) {
                    format!(
                        "step {id}: unknown previous step @{d}: '{d}' is defined later; a step can only reference steps above it, so move '{d}' before '{id}'"
                    )
                } else {
                    format!(
                        "step {id}: unknown previous step @{d}{}",
                        crate::discovery::name_help(d, all)
                    )
                }
            })?;
            if *background && s["async"] != J::Bool(true) {
                return fail(&format!(
                    "synchronous step cannot depend on async step @{d}"
                ));
            }
        }
        seen.insert(id, s["async"] == J::Bool(true));
        graph.push((deps, only_if))
    }
    Ok(graph)
}
fn unique_actions(j: &J) -> R<&[J]> {
    let mut actions = std::collections::BTreeSet::new();
    let mut writers = BTreeMap::new();
    for action in j["actions"].items()? {
        let key = (
            part(action["name"].s()?)?.to_lowercase(),
            part(action["version"].s()?)?.to_lowercase(),
        );
        if action["reuse_from"] != J::Null
            && part(action["reuse_from"].s()?)?.to_lowercase() == key.1
        {
            return fail("reuse_from must name another version of this action");
        }
        if !actions.insert(key) {
            return fail(&format!(
                "duplicate action/version {}/{} (case-insensitive); give one a new version",
                action["name"].s()?,
                action["version"].s()?
            ));
        }
        // Separate actions can run concurrently, so check before any lane starts writing.
        for step in action["steps"].items()? {
            for path in side_outputs(step) {
                if path.starts_with('@') {
                    continue;
                }
                let id = step["id"].s()?;
                let key = crate::pal::paths::text_key(path);
                if let Some(first) = writers.insert(key, id) {
                    return fail(&format!(
                        "step {id}: duplicate output path: {path} (already written by step {first})"
                    ));
                }
            }
        }
    }
    j["actions"].items()
}
/// The actions with the batch-level `output_mode`, `max_issues` and `marks` each one leaves out.
fn actions(j: &J) -> R<Vec<J>> {
    Ok(unique_actions(j)?
        .iter()
        .cloned()
        .map(|mut a| {
            for k in ["output_mode", "max_issues", "marks"] {
                if a[k] == J::Null && j[k] != J::Null {
                    a[k] = j[k].clone();
                }
            }
            a
        })
        .collect())
}
pub fn preflight(j: &J) -> R<()> {
    for action in actions(j)? {
        let steps = action["steps"].items()?;
        graph(steps)?;
        let mut planned = std::collections::BTreeSet::new();
        for s in steps {
            let mut spec = s.clone();
            if let J::Obj(m) = &mut spec {
                for k in ["id", "only_if_pass", "only_if"] {
                    m.remove(k);
                }
            }
            let op = s["op"].s()?;
            let outputs = owned_outputs(&spec, s["id"].s()?, op, crate::ops::lookup(op))?;
            if op == "shot" || outputs.product_dir.is_some() {
                spec["output"] = st("@planned");
            }
            if outputs.cameras == CamerasOut::Field {
                spec["cameras"] = st("@planned");
            }
            crate::validate::request_template(&spec)?;
            crate::validate::async_inputs(&spec, &planned)?;
            planned.extend(side_outputs(&spec).into_iter().map(str::to_owned));
        }
    }
    Ok(())
}
pub(crate) fn side_outputs(step: &J) -> Vec<&str> {
    let mut paths = Vec::new();
    match step["op"].s().ok() {
        Some("shot") => {
            paths.extend(
                crate::shot::TRACK_OUTPUTS
                    .into_iter()
                    .filter_map(|k| step[k].s().ok()),
            );
            paths.extend(crate::shot::sidecars(step));
        }
        Some("make-model") => {
            paths.extend(step["preview"].s().or_else(|_| step["render"].s()).ok());
            paths.extend(step["shot"].s().ok());
            if (step["script"] != J::Null || step["script_file"] != J::Null)
                && (step["ref_depth"] != J::Null || step["ref_normal"] != J::Null)
            {
                paths.extend(step["ref_diff"].s().ok());
            }
        }
        Some("shape-diff") => paths.extend(step["output_overlay"].s().ok()),
        _ => {}
    }
    paths
}
struct StepOutputs {
    product_dir: Option<(&'static str, &'static str)>,
    render: bool,
    cameras: CamerasOut,
}
impl StepOutputs {
    fn assigns_output(&self) -> bool {
        self.product_dir.is_some() || self.render
    }
}
/// Check ownership before rig auto can resolve to a read-only step.
fn owned_outputs(step: &J, id: &str, op: &str, found: Option<crate::ops::Op>) -> R<StepOutputs> {
    let outputs = StepOutputs {
        product_dir: found.as_ref().and_then(|o| o.batch_product(&step["mode"])),
        render: op == "shot" && !crate::shot::tracks_only(step),
        cameras: crate::ops::camera_role(found.as_ref()),
    };
    if outputs.assigns_output() && step["output"] != J::Null {
        return fail(&format!(
            "batch assigns step outputs; remove \"output\" from step {id}; the path is in steps[].product"
        ));
    }
    if step["op"].s().ok() == Some("start") && step["cameras"] != J::Null {
        return fail(&format!(
            "batch assigns step cameras; remove \"cameras\" from step {id}; use @{id}.cameras"
        ));
    }
    if step["output_json"] != J::Null {
        return fail("batch assigns intermediate output paths");
    }
    Ok(outputs)
}
fn target_lock(path: &Path) -> std::sync::Arc<Mutex<()>> {
    use std::sync::{Arc, Weak};
    static LOCKS: Mutex<BTreeMap<String, Weak<Mutex<()>>>> = Mutex::new(BTreeMap::new());
    let mut locks = LOCKS.lock().unwrap();
    locks.retain(|_, v| v.strong_count() > 0);
    let key = path.to_string_lossy().to_lowercase();
    if let Some(lock) = locks.get(&key).and_then(Weak::upgrade) {
        return lock;
    }
    let lock = Arc::new(Mutex::new(()));
    locks.insert(key, Arc::downgrade(&lock));
    lock
}
struct StepBudget {
    extra: std::sync::atomic::AtomicUsize,
}
impl StepBudget {
    fn new(max_extra: usize) -> Self {
        Self {
            extra: std::sync::atomic::AtomicUsize::new(max_extra),
        }
    }
    fn try_take(&self) -> Option<StepPermit<'_>> {
        let mut cur = self.extra.load(std::sync::atomic::Ordering::Relaxed);
        while cur > 0 {
            match self.extra.compare_exchange_weak(
                cur,
                cur - 1,
                std::sync::atomic::Ordering::AcqRel,
                std::sync::atomic::Ordering::Relaxed,
            ) {
                Ok(_) => return Some(StepPermit(self)),
                Err(actual) => cur = actual,
            }
        }
        None
    }
}
struct StepPermit<'a>(&'a StepBudget);
impl Drop for StepPermit<'_> {
    fn drop(&mut self) {
        self.0
            .extra
            .fetch_add(1, std::sync::atomic::Ordering::Release);
    }
}

pub fn execute(j: &J, runtime: &crate::server::Runtime) -> R<J> {
    let root = Path::new(j["root_dir"].s()?);
    let dry = j["dry_run"] == J::Bool(true);
    let actions = actions(j)?;
    let max = j["max_parallel"].opt_u(crate::system::threads().min(256))?;
    if !(1..=256).contains(&max) {
        return fail("max_parallel must be 1..=256");
    }
    let lanes = max.min(actions.len()).max(1);
    let extra_steps = StepBudget::new(if dry {
        0
    } else {
        crate::system::threads().saturating_mul(2)
    });
    let compare = j["mograph_compare"] == J::Bool(true);
    let run =
        |a: usize, action: &J| run_action(a, action, root, dry, &extra_steps, runtime, compare);
    let results = if lanes == 1 {
        actions
            .iter()
            .enumerate()
            .map(|(a, action)| run(a, action))
            .collect::<R<Vec<_>>>()?
    } else {
        let pending = Mutex::new(actions.iter().enumerate());
        std::thread::scope(|scope| -> R<Vec<ActionResult>> {
            let mut workers = Vec::new();
            for _ in 0..lanes {
                let ctx = crate::system::worker_context();
                let pending = &pending;
                workers.push(scope.spawn(move || {
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        ctx.run(|| -> R<Vec<(usize, ActionResult)>> {
                            let mut results = Vec::new();
                            loop {
                                let Some((i, action)) = pending.lock().unwrap().next() else {
                                    break;
                                };
                                crate::system::check_canceled()?;
                                results.push((i, run(i, action)?));
                            }
                            Ok(results)
                        })
                    }))
                    .unwrap_or_else(|_| fail("batch action worker panicked"))
                }));
            }
            let mut ordered = vec![(J::Null, vec![]); actions.len()];
            for worker in workers {
                for (i, value) in worker
                    .join()
                    .map_err(|_| "batch action worker panicked")??
                {
                    ordered[i] = value;
                }
            }
            Ok(ordered)
        })?
    };
    let (results, errors): (Vec<J>, Vec<Vec<String>>) = results.into_iter().unzip();
    let errors = errors.concat();
    let mut reply = obj([("actions", arr(results))]);
    if dry {
        reply["recommendations"] = crate::recommend::choices(j);
    }
    if compare {
        mograph::compare(&mut reply);
    }
    if !errors.is_empty() {
        return Err(Box::new(PlanErrors {
            lines: errors,
            plan: reply,
        }));
    }
    Ok(reply)
}

/// A dry run's step errors (its message, one line each) with the plan of every step, so the
/// reply carries both.
#[derive(Debug)]
pub struct PlanErrors {
    lines: Vec<String>,
    pub plan: J,
}
impl std::fmt::Display for PlanErrors {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.lines.join("\n"))
    }
}
impl std::error::Error for PlanErrors {}

/// `a`: the action's index in the request's `actions`. Returns the action's reply and, in a dry
/// run, every step's error as `<name>/<version>/<id>: <the step's own error>` (a run stops at the
/// first instead).
fn run_action(
    a: usize,
    action: &J,
    root: &Path,
    dry: bool,
    extra_steps: &StepBudget,
    runtime: &crate::server::Runtime,
    compare: bool,
) -> R<ActionResult> {
    let name = action["name"].s()?;
    let version = action["version"].s()?;
    let folder = root.join(name).join(version);
    let mut done = Done::new();

    let mut planned = std::collections::BTreeSet::new();
    let mut steps = action["steps"].items()?.to_vec();
    let mut extra = vec![];
    for s in &steps {
        if crate::ops::lookup(s["op"].s()?)
            .and_then(|o| o.def())
            .is_some_and(|d| d.metrics_sidecar(s, &action["config"]))
        {
            let id = s["id"].s()?;
            let model = format!("@{id}");
            if !steps
                .iter()
                .any(|v| v["op"].s().ok() == Some("score") && v["model"].s().ok() == Some(&model))
            {
                let mut score = obj([
                    ("id", st(&format!("score_{id}"))),
                    ("op", st("score")),
                    ("model", st(&model)),
                    (
                        "clip",
                        if s["op"].s()? == "root-motion" {
                            st(crate::stages::root_output_clip(s)?)
                        } else {
                            s["clip"].clone()
                        },
                    ),
                ]);
                if action["config"] != J::Null {
                    score["config"] = action["config"].clone()
                }
                if action["thresholds"] != J::Null {
                    score["thresholds"] = action["thresholds"].clone()
                }
                for k in ["output_mode", "max_issues", "humanoid_rig"] {
                    if action[k] != J::Null {
                        score[k] = action[k].clone();
                    }
                }
                crate::quality::QaExemptions::propagate_batch_score(action, s, &mut score);
                if s["async"] == J::Bool(true) {
                    score["async"] = J::Bool(true);
                }
                extra.push(score)
            }
        }
    }
    steps.extend(extra);
    let deps = graph(&steps)?;
    let first_score = steps.iter().position(|s| s["op"].s().ok() == Some("score"));
    let mut ordered = vec![J::Null; steps.len()];
    let mut errors = vec![];
    std::thread::scope(|scope| -> R<()> {
        let (send, recv) = std::sync::mpsc::channel();
        let mut launched = vec![false; steps.len()];
        let mut active = 0;
        let mut first_pending = 0;
        while done.len() < steps.len() {
            crate::system::check_canceled()?;
            while first_pending < steps.len() && launched[first_pending] {
                first_pending += 1;
            }
            for (i, step) in steps.iter().enumerate().skip(first_pending) {
                if dry && active >= 1 {
                    break;
                }
                if launched[i] || !deps[i].0.iter().all(|d| done.contains_key(d)) {
                    continue;
                }
                let step_permit = if active == 0 {
                    None
                } else if !dry {
                    let Some(p) = extra_steps.try_take() else {
                        break;
                    };
                    Some(p)
                } else {
                    break;
                };
                launched[i] = true;
                active += 1;
                let inputs = deps[i]
                    .0
                    .iter()
                    .map(|id| (id.clone(), done[id].clone()))
                    .collect::<Done>();
                let only_if = deps[i].1.clone();
                // A dry run visits one step at a time. Live workers never populate this set.
                let mut paths = std::mem::take(&mut planned);
                let send = send.clone();
                let folder = &folder;
                let work = move || {
                    let _permit = step_permit;
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        step_run(
                            step.clone(),
                            action,
                            folder,
                            inputs,
                            &mut paths,
                            dry,
                            first_score == Some(i),
                            runtime,
                            true,
                            compare,
                            only_if,
                            format!("actions.{a}.steps.{i}"),
                        )
                    }))
                    .unwrap_or_else(|_| fail("batch worker panicked"));
                    let _ = send.send((i, result, paths));
                };
                if dry || steps.len() == 1 {
                    work();
                } else {
                    let ctx = crate::system::worker_context();
                    scope.spawn(move || ctx.run(work));
                }
            }
            let (i, result, paths) = recv.recv()?;
            planned = paths;
            active -= 1;
            let (entry, outcome) = match result {
                // an empty record: steps reading this one stay pending and list it in `needs`
                Err(e) if dry => {
                    let (id, e) = (steps[i]["id"].s()?, e.to_string());
                    let prefix = format!("{name}/{version}/{id}: ");
                    // some step errors already carry the prefix
                    let text = e.strip_prefix(&prefix).unwrap_or(&e);
                    errors.push(format!("{prefix}{text}"));
                    let row = obj([
                        ("id", st(id)),
                        ("op", steps[i]["op"].clone()),
                        ("status", st("error")),
                        ("error", st(text)),
                    ]);
                    (obj([]), row)
                }
                result => result?,
            };
            done.insert(steps[i]["id"].s()?.to_owned(), entry);
            ordered[i] = outcome;
        }
        Ok(())
    })?;

    if compare {
        mograph::retain(&mut ordered, &mut done);
    }
    Ok((
        obj([
            ("name", st(name)),
            ("version", st(version)),
            ("steps", arr(ordered)),
        ]),
        errors,
    ))
}

#[allow(clippy::too_many_arguments)]
fn step_run(
    mut step: J,
    action: &J,
    folder: &Path,
    mut done: Done,
    planned: &mut std::collections::BTreeSet<String>,
    dry: bool,
    first_score: bool,
    runtime: &crate::server::Runtime,
    allow_queue: bool,
    compare: bool,
    only_if: Vec<Condition>,
    // the step's request path, `actions.N.steps.M`
    at: String,
) -> R<(J, J)> {
    let id = part(step["id"].s()?)?.to_owned();
    let op = step["op"].s()?.to_owned();
    let background = step["async"] == J::Bool(true);
    let original = if allow_queue && background && !dry {
        step.clone()
    } else {
        J::Null
    };
    let blocked = done.values().any(|d| d["job_id"] != J::Null);
    if !allow_queue {
        for (name, dep) in done.iter_mut().filter(|(_, d)| d["job_id"] != J::Null) {
            let waited = runtime.jobs.control(&obj([
                ("op", st("job-wait")),
                ("job_id", dep["job_id"].clone()),
            ]))?;
            let snap = &waited["jobs"].items()?[0];
            if snap["status"].s()? != "done" {
                return fail("async prerequisite did not complete");
            }
            dep["result"] = snap["result"].clone();
            // A queued rig auto cannot choose GLB vs QA JSON until its input exists.
            if dep["product"] == J::Null && dep["result"]["status"].s().ok() != Some("skipped") {
                let receipt = folder.join("steps").join(format!("{name}.receipt.json"));
                dep["product"] = crate::read_config(&receipt)?["product"].clone();
            }
        }
    }
    // the only_if_pass reference when its step carries no verdict: this step runs and says so
    let mut no_verdict = None;
    if (!blocked || !allow_queue) && !dry {
        let skip = |reason: String, checked: J| -> R<(J, J)> {
            let mut s = obj([
                ("id", st(&id)),
                ("op", st(&op)),
                ("status", st("skipped")),
                ("reason", st(&reason)),
            ]);
            if checked != J::Null {
                s["only_if"] = checked;
            }
            Ok((s.clone(), s))
        };
        // a skipped step has no result; run async, its job result is the skip record
        let skipped =
            |d: &J| d["status"] == st("skipped") || d["result"]["status"] == st("skipped");
        if let Ok(reference) = step["only_if_pass"].s() {
            let dep = done
                .get(&reference[1..])
                .ok_or("unknown conditional step")?;
            let result = &dep["result"];
            match verdict_of(result) {
                Some(Verdict::Pass) => {}
                None if !skipped(dep) => no_verdict = Some(reference.to_owned()),
                _ => {
                    let status = result["status"]
                        .s()
                        .or_else(|_| dep["status"].s())
                        .unwrap_or("fail");
                    return skip(
                        format!("only_if_pass: {reference} status was {status}"),
                        J::Null,
                    );
                }
            }
        }
        if !only_if.is_empty() {
            let mut checked = vec![];
            let mut unmet = vec![];
            for c in &only_if {
                let dep_id = c.path[1..].split('.').next().unwrap();
                if done.get(dep_id).is_some_and(skipped) {
                    return skip(format!("only_if: @{dep_id} was skipped"), J::Null);
                }
                let got = match referenced(&c.path, &done)? {
                    J::Num(x) => *x,
                    J::Null => {
                        return fail(&format!("step {id}: only_if: {} has no value", c.path));
                    }
                    other => {
                        return fail(&format!(
                            "step {id}: only_if: {} is {}, expected a number",
                            c.path,
                            other.got()
                        ));
                    }
                };
                let holds = (c.holds)(&got, &c.value);
                if !holds {
                    unmet.push(format!("{} {} {} (got {got})", c.path, c.op, c.value));
                }
                checked.push(obj([
                    ("ref", st(&c.path)),
                    ("op", st(c.op)),
                    ("value", J::Num(c.value)),
                    ("got", J::Num(got)),
                    ("holds", J::Bool(holds)),
                ]));
            }
            if !unmet.is_empty() {
                return skip(
                    format!("only_if: {} is false", unmet.join(", ")),
                    arr(checked),
                );
            }
        }
    }
    if let J::Obj(a) = &mut step {
        for k in ["id", "async", "only_if_pass", "only_if"] {
            a.remove(k);
        }
    }
    let found = crate::ops::lookup(&op);
    let def = found.as_ref().and_then(|o| o.def());
    for &k in def.map_or(&[][..], |d| d.batch_defaults) {
        if step[k] == J::Null && action[k] != J::Null {
            step[k] = action[k].clone();
        }
    }
    // batch-level marks reach every op that takes marks; the step's own entries win
    if let Ok(shared) = action["marks"].obj()
        && crate::spec::find_op(&op).is_some_and(|s| s.has_field("marks"))
    {
        let mut marks = shared.clone();
        marks.extend(step["marks"].obj().cloned().unwrap_or_default());
        step["marks"] = J::Obj(marks);
    }
    // the reply row carries a shot step's report, so a batch shot samples 3 rows unless it says
    if op == "shot" && step["frames_report"] == J::Null && !crate::shot::tracks_only(&step) {
        step["frames_report"] = obj([("rows", num(3))]);
    }
    if def.is_some_and(|d| matches!(d.exec, crate::ops::Exec::Batch)) {
        return fail("nested batches unsupported");
    }
    substitute(&mut step, &done, dry || (blocked && allow_queue))?;
    // Comparison needs sample rows. Without a sidecar the receipt must keep them
    // too, while @step.result still exposes the requested compact fields.
    let compare_compact = compare
        && op == "shot"
        && step["compact"] == J::Bool(true)
        && step["ui"] != J::Null
        && (dry || !background);
    if compare_compact && step["facts_out"] == J::Null {
        step["compact"] = J::Bool(false);
    }
    let mut outputs = owned_outputs(&step, &id, &op, found)?;
    // A skinned model can make rig auto a read-only QA step with a JSON product.
    let auto_rig =
        def.is_some_and(|d| d.name == "rig") && step["mode"].s().unwrap_or("auto") == "auto";
    if auto_rig
        && !(blocked && allow_queue)
        && let Ok(path) = step["model"].s()
        && Path::new(path).is_file()
        && crate::autorig::auto_mode(runtime.model(Path::new(path))?.as_ref(), &step, true)
            == "qa_only"
    {
        outputs.product_dir = None;
    }
    let receipt = folder.join("steps").join(format!("{id}.receipt.json"));
    let product = if op == "shot" {
        if !outputs.render {
            std::path::PathBuf::from(crate::shot::track_output(&step).ok_or_else(|| {
                format!(
                    "a shot step with empty passes needs one of {}",
                    crate::shot::TRACK_OUTPUTS.join(", ")
                )
            })?)
        } else {
            crate::shot::batch_path(&step, folder, &id)
        }
    } else if let Some((dir, ext)) = outputs.product_dir {
        folder.join(dir).join(format!("{id}.{ext}"))
    } else if op == "score" && first_score {
        folder.join("metrics.json")
    } else {
        folder.join("steps").join(format!("{id}.json"))
    };
    let mut files = vec![product.clone()];
    if op == "bake-maps" && step["export_pngs"] == J::Bool(true) {
        for map in crate::bake::exported_maps(&step)? {
            files.push(crate::bake::png_path(&product, map));
        }
    }
    let assigned = outputs.assigns_output();
    // For a tracks-only shot the first track is already the product.
    let skip = usize::from(op == "shot" && !assigned);
    for p in side_outputs(&step).into_iter().skip(skip) {
        if files.iter().any(|f| f == Path::new(p)) {
            return fail(&format!("step {id}: duplicate output path: {p}"));
        }
        files.push(p.into());
    }
    if assigned {
        step["output"] = pathval(&product)
    }
    if outputs.cameras == CamerasOut::Field {
        let p = folder.join("sheets").join(format!("{id}.cameras.json"));
        step["cameras"] = pathval(&p);
        files.push(p)
    }
    let checked = if dry || (blocked && allow_queue) {
        crate::validate::request_template(&step)
    } else {
        crate::validate(&step)
    };
    checked.map_err(|e| {
        let name = action["name"].s().unwrap_or("?");
        let version = action["version"].s().unwrap_or("?");
        format!("{name}/{version}/{id}: {e}")
    })?;
    let mut entry = obj([
        ("product", pathval(&product)),
        (
            "cameras",
            match outputs.cameras {
                CamerasOut::None => J::Null,
                CamerasOut::Field => step["cameras"].clone(),
                CamerasOut::Product => pathval(&product),
            },
        ),
    ]);
    if op == "shot" {
        for (name, field) in [
            ("camera_track", "camera_out"),
            ("light_track", "light_track_out"),
        ] {
            entry[name] = step[field].clone();
        }
    }
    if allow_queue && background && !dry && (blocked || !receipt.is_file()) {
        if !blocked {
            crate::validate::async_inputs(&step, planned)?;
        }
        let folder = folder.to_owned();
        let action = obj([
            "name",
            "version",
            "reuse_from",
            "config",
            "thresholds",
            "output_mode",
            "max_issues",
            "marks",
        ]
        .map(|k| (k, action[k].clone())));
        let rt = runtime.clone();
        let dep_ids = done
            .values()
            .filter_map(|d| d["job_id"].s().ok().map(str::to_owned))
            .collect::<Vec<_>>();
        if auto_rig && blocked {
            entry["product"] = J::Null;
        }
        let q = runtime.jobs.enqueue_after(
            &op,
            crate::jobs::lane(&step),
            entry["product"].clone(),
            &dep_ids.iter().map(String::as_str).collect::<Vec<_>>(),
            action.footprint()
                + original.footprint()
                + done.values().map(J::footprint).sum::<usize>(),
            move || {
                let (entry, outcome) = step_run(
                    original,
                    &action,
                    &folder,
                    done,
                    &mut Default::default(),
                    false,
                    first_score,
                    &rt,
                    false,
                    false,
                    only_if,
                    at,
                )?;
                // the queued job's own meter: its response is where an async step's rows land
                for row in outcome["adjusted"].list()? {
                    crate::system::adjusted(
                        row["field"].s()?,
                        row["got"].clone(),
                        row["used"].clone(),
                        row["why"].s()?,
                    );
                }
                Ok(if entry["result"] == J::Null {
                    entry
                } else {
                    entry["result"].clone()
                })
            },
        )?;
        entry["job_id"] = q["job_id"].clone();
        let mut out = q;
        out["id"] = st(&id);
        out["product"] = entry["product"].clone();
        out["receipt"] = pathval(&receipt);
        return Ok((entry, out));
    }
    let lock = (!dry).then(|| target_lock(&receipt));
    let _guard = lock.as_ref().map(|lock| lock.lock().unwrap());
    let dispatch = |j: &J| runtime.evaluate(j, true);
    let name = action["name"].s()?;
    let version = action["version"].s()?;
    let mut adjusted = Vec::new();
    let mut warnings;
    let mut marks = J::Null;
    let mut cost = J::Null;
    let mut recommendations = J::Null;
    // the inputs a dry run cannot check yet: `@` references and files earlier steps write
    let mut needs = std::collections::BTreeSet::new();
    // the checks a dry run skipped because they read those inputs
    let mut unchecked = vec![];
    // What a run checks in the step folder before any work. Some: an earlier run's record for
    // these inputs (`signature`; None skips that comparison) whose files are unchanged.
    let prior = |signature: Option<&str>, files: &[std::path::PathBuf]| -> R<Option<J>> {
        if !receipt.is_file() {
            if files.iter().any(|p| p.exists()) {
                return fail(&format!(
                    "{id}: unowned or incomplete output exists; select a new version"
                ));
            }
            return Ok(None);
        }
        let r = crate::read_config(&receipt)?;
        if let Some(signature) = signature
            && r["sha256"].s()? != signature
        {
            return fail(&format!(
                "{name}/{version}/{id}: input changed; select a new version"
            ));
        }
        let shot_files;
        let files = if op == "shot" {
            shot_files = crate::shot::products(&product, &step, &r["result"])?;
            shot_files.as_slice()
        } else {
            files
        };
        if files.iter().any(|p| !p.is_file()) {
            return fail(&format!(
                "{id}: cached output changed; select a new version"
            ));
        }
        for (p, hash) in files.iter().zip(file_hashes(files)?) {
            if r["files"][p.to_string_lossy().as_ref()].s().ok() != Some(hash.as_str()) {
                return fail(&format!(
                    "{id}: cached output changed; select a new version"
                ));
            }
        }
        Ok(Some(r))
    };
    let mut reused_from = None;
    let status = if dry {
        for path in &files {
            let p = path.to_string_lossy();
            if planned.contains(p.as_ref()) {
                return fail(&format!("step {id}: duplicate output path: {p}"));
            }
        }
        crate::validate::inputs(&step, planned)?;
        fn pending(
            v: &J,
            planned: &std::collections::BTreeSet<String>,
            out: &mut std::collections::BTreeSet<String>,
        ) {
            match v {
                J::Str(s) if (s.starts_with('@') && s != "@rest") || planned.contains(s) => {
                    out.insert(s.clone());
                }
                J::Arr(v) => v.iter().for_each(|v| pending(v, planned, out)),
                J::Obj(v) => v.values().for_each(|v| pending(v, planned, out)),
                _ => {}
            }
        }
        pending(&step, planned, &mut needs);
        let plan = if needs.is_empty() {
            // the step's own dry run, as a single `<op> --dry-run` makes it
            let mut preview = step.clone();
            preview["dry_run"] = J::Bool(true);
            if compare_compact {
                preview["compact"] = J::Bool(false);
            }
            let (plan, _) = crate::system::stage(|| {
                dispatch(&preview).map(|p| (p, crate::system::take_adjusted()))
            });
            let (plan, rows) = plan?;
            adjusted = rows;
            entry["result"] = plan["preview"].clone();
            plan
        } else {
            // job fields alone: the cost, and the marks that need no earlier product
            unchecked.push("op_dry_run");
            let mut plan = obj([]);
            crate::cost::attach(&mut plan, crate::cost::estimate(&step));
            let load = |p: &Path| runtime.model(p);
            if dependencies(&step).is_empty()
                && let Some((_, _, Some(table))) =
                    crate::bind::resolve(&step, crate::bind::Mode::Plan, &load)?
            {
                plan["marks"] = table;
            }
            plan
        };
        recommendations = if plan["recommendations"] == J::Null {
            crate::recommend::choices(&step)
        } else {
            plan["recommendations"].clone()
        };
        marks = plan["marks"].clone();
        cost = plan["cost"].clone();
        warnings = plan["warnings"].clone();
        let signature = match (receipt.is_file(), needs.is_empty()) {
            (true, true) => Some(digest(&step)?),
            (true, false) => {
                unchecked.push("receipt_inputs");
                None
            }
            (false, _) => None,
        };
        prior(signature.as_deref(), &files)?;
        planned.extend(files.iter().map(|p| p.to_string_lossy().into_owned()));
        "planned"
    } else {
        let signature = digest(&step)?;
        let mut cached = prior(Some(&signature), &files)?;
        let mut staged = None;
        if cached.is_none()
            && assigned
            && files.len() == 1
            && let Ok(source) = action["reuse_from"].s()
            && let Some((record, output)) =
                revision::stage(folder, source, &id, &step, &product, &signature, &done)?
        {
            reused_from = Some(source);
            cached = Some(record);
            staged = Some(output);
        }
        if let Some(r) = cached {
            if let Some(reg) = crate::ext::current() {
                if let Some(guard) = reg.batch_guard {
                    guard(&step, Some(&r["result"]))?;
                } else if reg.find_op(&op).is_some()
                    || step.obj()?.keys().any(|key| reg.allows_extra_field(key))
                {
                    return fail(&format!(
                        "{id}: cannot verify extension reuse; select a new version"
                    ));
                }
            }
            entry["result"] = r["result"].clone();
            adjusted = r["adjusted"].list()?.to_vec();
            warnings = r["resources"]["warnings"].clone();
            if let Some(output) = staged {
                crate::system::check_canceled()?;
                output.finish()?;
                save(&receipt, &r)?;
                if allow_queue {
                    crate::system::keep_receipt(&files, &receipt);
                }
            }
            "cached"
        } else {
            for d in ["assets", "audio", "clip", "sheets", "video", "steps"] {
                fs::create_dir_all(folder.join(d))?
            }
            let (result, mut resources) = crate::system::stage(|| {
                // the stage's meter ends with it, so its rows are taken here
                dispatch(&step).map(|r| (r, crate::system::take_adjusted()))
            });
            crate::system::log_line(&obj([
                ("op", st(&op)),
                ("step", st(&id)),
                ("metrics", resources.clone()),
            ]));
            let (result, rows) = result.map_err(|e| format!("{name}/{version}/{id}: {e}"))?;
            adjusted = rows;
            warnings = resources["warnings"].clone();
            if outputs.product_dir.is_none() && op != "shot" {
                save(&product, &result)?
            }
            if op == "shot" {
                files = crate::shot::products(&product, &step, &result)?
            }
            let mut hashes = obj([]);
            let begin = std::time::Instant::now();
            for (p, hash) in files.iter().zip(file_hashes(&files)?) {
                hashes[p.to_string_lossy().as_ref()] = st(&hash)
            }
            resources["receipt_hash_s"] = J::Num(begin.elapsed().as_secs_f64());
            let mut record = obj([
                ("sha256", st(&signature)),
                ("product", pathval(&product)),
                ("resources", resources),
                ("files", hashes),
                ("result", result.clone()),
            ]);
            // a cache hit reports what the run that made the product adjusted
            if !adjusted.is_empty() {
                record["adjusted"] = arr(adjusted.clone());
            }
            save(&receipt, &record)?;
            if allow_queue {
                crate::system::keep_receipt(&files, &receipt);
            }
            entry["result"] = result;
            "executed"
        }
    };

    // The condition is evaluated for this request, even when the product came from a receipt.
    if let Some(reference) = no_verdict {
        adjusted.push(obj([
            ("field", st(&format!("{at}.only_if_pass"))),
            ("got", st(&reference)),
            ("used", J::Null),
            ("why", st("dependency_has_no_verdict")),
        ]));
    }
    let mut outcome = obj([
        ("id", st(&id)),
        ("op", st(&op)),
        ("status", st(status)),
        ("product", pathval(&product)),
        ("receipt", pathval(&receipt)),
    ]);
    if let Some(source) = reused_from {
        outcome["reused_from"] = st(source);
    }
    if compare_compact && entry["result"]["ui"] != J::Null {
        let ui = &mut entry["result"]["ui"];
        outcome["_mograph"] = if !dry && let Ok(path) = step["facts_out"].s() {
            crate::read_config(Path::new(path))?
        } else {
            let summary = crate::shot::facts::summarize(ui)?;
            std::mem::replace(ui, summary)
        };
    }
    if !adjusted.is_empty() {
        outcome["adjusted"] = arr(adjusted);
    }
    // what the step is judged by, inline, so the caller opens no receipt
    for k in ["frames_report", "sheet"] {
        if entry["result"][k] != J::Null {
            outcome[k] = entry["result"][k].clone();
        }
    }
    // Dry plans already include solver warnings. Preserve those same measurements on a cache hit.
    if !dry && let Ok(lines) = entry["result"]["warnings"].items() {
        for line in lines {
            warnings.push(line.clone())?;
        }
    }
    if warnings.list().is_ok_and(|w| !w.is_empty()) {
        outcome["warnings"] = warnings;
    }
    if marks != J::Null {
        outcome["marks"] = marks;
    }
    if recommendations != J::Null {
        outcome["recommendations"] = recommendations;
    }
    if cost != J::Null {
        outcome["cost"] = cost;
    }
    if !needs.is_empty() {
        outcome["needs"] = arr(needs.into_iter().map(|s| st(&s)));
        outcome["unchecked"] = arr(unchecked.into_iter().map(st));
    }
    Ok((entry, outcome))
}

#[cfg(test)]
mod tests {
    use super::*;
    /// One handle serves every attempt, so a second read must not continue where the first stopped.
    #[test]
    fn engine_digest_covers_the_whole_image_every_time() -> R<()> {
        let whole = hash_file(&std::env::current_exe()?)?;
        assert_eq!(engine_digest()?, whole);
        assert_eq!(engine_digest()?, whole);
        Ok(())
    }
    #[test]
    fn action_order_and_unique_folders() -> R<()> {
        let rt = crate::server::Runtime::new(2, 1);
        let mut spec = parse(br#"{"root_dir":".","max_parallel":4,"actions":[]}"#)?;
        let action = |name: &str| {
            obj([
                ("name", st(name)),
                ("version", st("v1")),
                ("steps", arr([])),
            ])
        };
        spec["actions"] = arr(["z", "a", "m", "b"].map(action));
        assert_eq!(execute(&spec, &rt)?["actions"], spec["actions"]);
        spec["actions"] = arr(["x", "X"].map(action));
        assert!(
            execute(&spec, &rt)
                .unwrap_err()
                .to_string()
                .contains("duplicate action/version")
        );
        Ok(())
    }
    #[test]
    fn compact_plan_compares_all_samples_in_action_order() -> R<()> {
        let rt = crate::server::Runtime::new(2, 1);
        let mut spec =
            parse(br#"{"root_dir":".","dry_run":true,"max_parallel":2,"mograph_compare":true}"#)?;
        let shot = parse(br#"{"id":"test","op":"shot","width":96,"height":54,"end_frame":2,"compact":true,"frames_report":false,"ui":{"report":["kinematics"],"measure":{"all":true},"layers":[{"name":"dot","shape":{"ellipse":{"w":0.2,"h":0.2}}}]}}"#)?;
        spec["actions"] = arr(["second", "first"].map(|name| {
            let mut step = shot.clone();
            if name == "first" {
                step["facts_out"] = st("comparison.facts.json");
            }
            obj([
                ("name", st(name)),
                ("version", st("v1")),
                ("steps", arr([step])),
            ])
        }));
        let result = execute(&spec, &rt)?;
        let rows = result["mograph_compare"]["kinematics"]["rows"].items()?;
        assert_eq!(rows.len(), 6);
        assert_eq!(rows[0].items()?[0], st("second"));
        assert_eq!(rows[3].items()?[0], st("first"));
        Ok(())
    }
    #[test]
    fn nested_references_and_conditions_form_dependencies() -> R<()> {
        let manifest=parse(br#"[{"id":"model"},{"id":"qa"},{"id":"video","async":true,"only_if_pass":"@qa","actors":[{"model":"@model.product","clip":"@rest"}]}]"#)?;
        let mut steps = manifest.items()?.to_vec();
        assert_eq!(
            graph(&steps)?[2]
                .0
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            ["model", "qa"]
        );
        steps.push(obj([("id", st("sync")), ("input", st("@video"))]));
        assert!(
            graph(&steps)
                .unwrap_err()
                .to_string()
                .contains("synchronous step cannot depend on async step @video")
        );
        Ok(())
    }
    #[test]
    fn only_if_takes_one_triple_or_a_list_and_names_the_accepted_shape() -> R<()> {
        let steps =
            |c: &str| parse(format!(r#"[{{"id":"qa"}},{{"id":"x","only_if":{c}}}]"#).as_bytes());
        let one = steps(r#"["@qa.result.n","<",3]"#)?;
        let deps = graph(one.items()?)?;
        assert_eq!(
            deps[1].0.iter().map(String::as_str).collect::<Vec<_>>(),
            ["qa"]
        );
        assert_eq!(deps[1].1.len(), 1);
        let list = steps(r#"[["@qa.result.n",">=",1],["@qa.result.m","!=",0]]"#)?;
        assert_eq!(graph(list.items()?)?[1].1.len(), 2);
        for bad in [
            r#"["@qa.result.n","~",3]"#,
            r#"["@qa.result.n","<","3"]"#,
            r#"["qa.result.n","<",3]"#,
            "[]",
            r#""@qa""#,
        ] {
            let job = steps(bad)?;
            let err = graph(job.items()?).unwrap_err().to_string();
            assert!(err.contains("step x: only_if: expected"), "{bad}: {err}");
        }
        Ok(())
    }
    #[test]
    fn step_reference_errors_tell_typo_from_order_and_name_ids() -> R<()> {
        let err = |json: &[u8]| {
            graph(parse(json).unwrap().items().unwrap())
                .unwrap_err()
                .to_string()
        };
        let later = err(br#"[{"id":"qa","input":"@raw"},{"id":"raw"}]"#);
        assert!(
            later.contains("defined later") && later.contains("qa"),
            "{later}"
        );
        let typo = err(br#"[{"id":"raw"},{"id":"qa","input":"@rwa"}]"#);
        assert!(
            typo.contains("'raw'") && !typo.contains("defined later"),
            "{typo}"
        );
        let dup = err(br#"[{"id":"raw"},{"id":"RAW"}]"#);
        assert!(dup.contains("duplicate step id 'RAW'"), "{dup}");
        Ok(())
    }
    #[test]
    fn edit_collects_nested_media_dependencies() -> R<()> {
        let step = parse(br#"{"op":"edit","clips":[{"video":"@s1"},{"video":"@s2"}],"audio_tracks":[{"audio":"@music"}]}"#)?;
        assert_eq!(
            dependencies(&step).into_iter().collect::<Vec<_>>(),
            ["music", "s1", "s2"]
        );
        Ok(())
    }
    #[test]
    fn vfx_texture_products_are_dependencies() -> R<()> {
        let step=parse(br#"{"op":"shot","vfx_trails":[{"texture":"@ribbon"}],"vfx_particles":[{"texture":"@stamp"}]}"#)?;
        assert_eq!(
            dependencies(&step).into_iter().collect::<Vec<_>>(),
            ["ribbon", "stamp"]
        );
        Ok(())
    }
    #[test]
    fn step_output_is_rejected_where_batch_assigns_it() -> R<()> {
        let job = parse(
            br#"{"op":"batch","root_dir":".","actions":[{"name":"a","version":"v1","steps":[{"id":"fix","op":"clip-edit","model":"a.glb","clip":"Out","output":"mine.glb"}]}]}"#,
        )?;
        let err = preflight(&job).unwrap_err().to_string();
        assert!(err.contains(r#"remove "output" from step fix"#), "{err}");
        Ok(())
    }

    #[test]
    fn max_parallel_above_64_accepted() -> R<()> {
        let rt = crate::server::Runtime::new(2, 1);
        let mut spec = parse(br#"{"root_dir":".","max_parallel":128,"actions":[]}"#)?;
        spec["actions"] = arr(["a", "b", "c"].map(|name| {
            obj([
                ("name", st(name)),
                ("version", st("v1")),
                ("steps", arr([])),
            ])
        }));
        assert_eq!(execute(&spec, &rt)?["actions"], spec["actions"]);
        spec["max_parallel"] = num(257);
        assert!(execute(&spec, &rt).is_err());
        Ok(())
    }
    #[test]
    fn cached_step_rechecks_permission_and_extension_files() -> R<()> {
        use crate::ext::{ExtensionRegistry, with_test_registry};

        let dir = std::env::temp_dir().join(format!("batch-guard-{}", std::process::id()));
        fs::create_dir(&dir)?;
        let input = dir.join("external.bin");
        fs::write(&input, [1])?;
        let mut job = parse(br#"{"op":"batch","max_parallel":1,"actions":[{"name":"check","version":"v1","steps":[{"id":"cube","op":"make-model","script":"part = box(1,1,1)"}]}]}"#)?;
        job["root_dir"] = pathval(&dir);
        let rt = crate::server::Runtime::standalone(1, 1);
        let run = |allow: bool, dry: bool| -> R<String> {
            let mut reg = ExtensionRegistry::new();
            fn files(job: &J, _: Option<&J>) -> R<Vec<String>> {
                assert_eq!(job["op"].s()?, "make-model");
                let root = std::env::temp_dir().join(format!("batch-guard-{}", std::process::id()));
                Ok(vec![
                    root.join("external.bin").to_string_lossy().into_owned(),
                ])
            }
            reg.register_batch_guard(if allow {
                files
            } else {
                |job, result| {
                    if result.is_some() {
                        return fail("permission denied on cache hit");
                    }
                    files(job, result)
                }
            });
            let mut request = job.clone();
            request["dry_run"] = J::Bool(dry);
            let reply = with_test_registry(reg, || execute(&request, &rt))?;
            Ok(reply["actions"].items()?[0]["steps"].items()?[0]["status"]
                .s()?
                .to_owned())
        };
        assert_eq!(run(true, false)?, "executed");
        assert_eq!(run(true, false)?, "cached");
        assert_eq!(run(false, true)?, "planned");
        assert!(
            run(false, false)
                .unwrap_err()
                .to_string()
                .contains("permission denied on cache hit")
        );
        assert_eq!(run(true, false)?, "cached");
        fs::write(input, [2])?;
        assert!(
            run(true, false)
                .unwrap_err()
                .to_string()
                .contains("input changed")
        );
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn digest_tracks_only_referenced_external_presets() -> R<()> {
        // Each child sees one immutable pack without changing the test runner's environment.
        const CHILD: &str = "FORMFRAME_TEST_PRESET_DIGEST";
        if std::env::var_os(CHILD).is_some() {
            let job = parse(br#"{"op":"shot","frame":0,"look_preset":"my_look","material_overrides":[{"match":"*","preset":"valley"}]}"#)?;
            let look = crate::discovery::preset(&["look", "my_look"])?;
            let mat = crate::discovery::preset(&["material", "valley"])?;
            let applied = crate::film::apply_look_preset(&job)?;
            assert_eq!(applied["exposure"].f()?, look["defaults"]["exposure"].f()?);
            assert_eq!(
                mat["fields"]["roughness"].f()?,
                crate::material::material_presets()["valley"]["fields"]["roughness"].f()?
            );
            let terrain = parse(br#"{"terrain":{"preset":"valley"}}"#)?;
            assert_eq!(crate::preset_pack::signature(&terrain)?, None);
            let nested = parse(
                br#"{"instances":[{"material_overrides":[{"match":"*","preset":"valley"}]}]}"#,
            )?;
            assert!(crate::preset_pack::signature(&nested)?.is_some());
            println!("\nkey={}", digest(&job)?);
            return Ok(());
        }
        let dir =
            std::env::temp_dir().join(format!("formframe-preset-digest-{}", std::process::id()));
        fs::create_dir_all(&dir)?;
        let key = |exposure: f64, roughness: f64, unused: f64| -> R<String> {
            let pack = format!(
                r#"{{
                "look_preset":{{
                    "my_look":{{"defaults":{{"exposure":{exposure}}}}},
                    "unused_look":{{"defaults":{{"exposure":{unused}}}}}
                }},
                "material_preset":{{"valley":{{"fields":{{"roughness":{roughness}}}}}}}
            }}"#
            );
            fs::write(dir.join("pack.json"), pack)?;
            let output = std::process::Command::new(std::env::current_exe()?)
                .args([
                    "--exact",
                    "batch::tests::digest_tracks_only_referenced_external_presets",
                    "--nocapture",
                ])
                .env(CHILD, "1")
                .env("FORMFRAME_PRESETS_DIR", &dir)
                .output()?;
            let stdout = String::from_utf8(output.stdout)?;
            assert!(
                output.status.success(),
                "{stdout}{}",
                String::from_utf8_lossy(&output.stderr)
            );
            Ok(stdout
                .lines()
                .find_map(|line| line.strip_prefix("key="))
                .expect("child digest")
                .to_owned())
        };
        let base = key(1.5, 0.2, 1.0)?;
        assert_ne!(base, key(1.6, 0.2, 1.0)?);
        assert_ne!(base, key(1.5, 0.3, 1.0)?);
        assert_eq!(base, key(1.5, 0.2, 2.0)?);
        fs::remove_file(dir.join("pack.json"))?;
        fs::remove_dir(dir)?;
        Ok(())
    }
    #[test]
    fn digest_ignores_non_file_strings_and_hashes_relative_inputs() -> R<()> {
        let dir =
            std::env::temp_dir().join(format!("formframe-digest-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir)?;
        let res = (|| -> R<()> {
            let vid = dir.join("clip.mp4");
            fs::write(&vid, b"dummy-video-v1")?;
            let step = obj([
                ("op", st("edit")),
                ("clips", arr([obj([("video", pathval(&vid))])])),
                (
                    "chapters",
                    arr([
                        obj([("frame", num(0)), ("label", st("C:\\NotAFile\\Act1"))]),
                        obj([("frame", num(10)), ("label", st("/Act 2"))]),
                    ]),
                ),
            ]);
            let d1 = digest(&step)?;
            let d1_cached = digest(&step)?;
            assert_eq!(d1, d1_cached);

            let stamp = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(86400);
            let replace = |byte| -> R<()> {
                fs::write(&vid, [byte; 16384])?;
                fs::File::options()
                    .write(true)
                    .open(&vid)?
                    .set_modified(stamp)?;
                Ok(())
            };
            replace(1)?;
            let original = digest(&step)?;
            let outputs = file_hashes(std::slice::from_ref(&vid))?;
            replace(2)?;
            assert_ne!(original, digest(&step)?);
            assert_ne!(outputs, file_hashes(std::slice::from_ref(&vid))?);

            // Relative input path must still be hashed and reflect content changes
            let rel_name = format!("rel_clip_{}.mp4", std::process::id());
            let rel_path = Path::new(&rel_name);
            fs::write(rel_path, b"rel-bytes-v1")?;
            let rel_step = obj([
                ("op", st("edit")),
                ("clips", arr([obj([("video", st(&rel_name))])])),
            ]);
            let rd1 = digest(&rel_step)?;
            fs::write(rel_path, b"rel-bytes-v2-changed")?;
            let rd2 = digest(&rel_step)?;
            let _ = fs::remove_file(rel_path);
            assert_ne!(rd1, rd2);
            Ok(())
        })();
        let _ = fs::remove_dir_all(&dir);
        res
    }
}
