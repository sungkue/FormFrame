use super::*;
use crate::json::arr;
use std::{
    collections::BTreeMap,
    io::{BufRead, Write},
    sync::{Mutex, OnceLock},
    time::Instant,
};

pub(super) fn help() -> J {
    obj([
        (
            "usage",
            st("formframe stream [--threads auto] [--renders N] [--dry-run] < jobs.jsonl"),
        ),
        (
            "line",
            st(
                r#"One job or {jobs:[...],defaults:{...},pick:["frames","ui.layers.0.id"]}. Paths inside result, omit "result.". Shallow defaults. Independent jobs run concurrently, rows in input order. Check each row for error even on exit 0. Separate dependent groups by newline. Wait for async outputs with job-wait. Files relative to cwd."#,
            ),
        ),
        (
            "tool",
            obj([("tool", arr([st("index"), st("--op"), st("shot")]))]),
        ),
        (
            "get",
            st(
                "{get:0,pick:[...]} reads a zero-based row of the last retained group without rerunning. Rejected groups clear rows. Unparseable lines keep previous rows (retained_previous). Omit pick for full reply. Dotted paths accept array indices and layer IDs, e.g. ui.exposure.by_id.ui.layers.0.contrast_p10. Check error, missing and adjusted.",
            ),
        ),
        (
            "edit",
            st(
                r##"{"save":"a","job":{...}} then {"use":"a","patch":{"ui.layers.0.fill":"#ffffff","output":"v2.png"}}. Optional pick, frame_cache (UI PNG sequence directory), save (store on success). Inputs only, process-local, 64 MiB total."##,
            ),
        ),
        (
            "changes",
            st(
                r#"Order: unset ["frame"] removes existing object keys, splice [["ui.layers",2,1,[]]] edits arrays in order [path,start,delete_count,items], then patch sets dotted paths using the resulting indices. Zero-based. Insert with count 0, append at length. Up to 256 unsets and 256 splices. Check saved before reuse."#,
            ),
        ),
        (
            "limits",
            st(
                "4 MiB per line, 256 jobs, 64 MiB retained for one group. EOF waits for async jobs.",
            ),
        ),
    ])
}

fn elapsed(start: Instant) -> J {
    J::Num(start.elapsed().as_micros() as f64 / 1000.)
}
fn error(e: Box<dyn std::error::Error + Send + Sync>) -> J {
    obj([("error", st(&e.to_string()))])
}

fn tool_args(job: &J) -> R<Vec<String>> {
    let mut args = job["tool"]
        .items()?
        .iter()
        .map(|s| s.s().map(str::to_owned))
        .collect::<R<Vec<_>>>()?;
    args.retain(|s| s != "--json");
    Ok(args)
}

fn execute(
    mut job: J,
    rt: &server::Runtime,
    dir: &Path,
    dry: bool,
    renderer: Option<&str>,
    cache: Option<&Path>,
) -> R<J> {
    if job.obj()?.contains_key("tool") && job["op"] == J::Null {
        if job.obj()?.len() != 1 {
            return fail("tool takes only an argument array");
        }
        return Ok(obj([("result", tool_value(&tool_args(&job)?)?)]));
    }
    job["op"].s()?;
    if dry {
        job["dry_run"] = J::Bool(true);
    }
    let notes = ops::resolve(&mut job, dir)?;
    with_renderer(&mut job, renderer);
    let mut send = |j: &J| Ok(server::response(j, rt, 0.));
    let reply = match cache {
        Some(folder) => super::frame_cache::run(&job, folder, &mut send)?,
        None => send(&job)?,
    };
    with_notes(reply, notes)
}

fn fields(pick: &J) -> R<Vec<&str>> {
    let keys = pick.list()?.iter().map(J::s).collect::<R<Vec<_>>>()?;
    if keys.len() > 256
        || keys
            .iter()
            .any(|k| k.len() > 1024 || k.split('.').any(str::is_empty))
    {
        return fail("pick expects up to 256 nonempty result paths of at most 1024 bytes each");
    }
    Ok(keys)
}

fn picked<'a>(mut node: &'a J, mut path: &str) -> Option<&'a J> {
    loop {
        let mut key = path.split('.').next()?;
        node = match node {
            J::Obj(map) => {
                // Prefer ordinary traversal, then the longest literal dotted ID.
                if let Some(value) = map.get(key) {
                    value
                } else {
                    key = path;
                    loop {
                        if let Some(value) = map.get(key) {
                            break value;
                        }
                        key = key.rsplit_once('.')?.0;
                    }
                }
            }
            J::Arr(items) => items.get(key.parse::<usize>().ok()?)?,
            _ => return None,
        };
        if key.len() == path.len() {
            return Some(node);
        }
        path = &path[key.len() + 1..];
    }
}

fn select(row: &J, keys: &[&str]) -> J {
    let mut out = obj([]);
    let mut result = obj([]);
    for &k in keys {
        if row["error"] != J::Null && row["result"] == J::Null {
            break;
        }
        if let Some(v) = picked(&row["result"], k) {
            result[k] = v.clone()
        } else {
            out["missing"].push(st(k)).unwrap();
        }
    }
    out["result"] = result;
    out["ms"] = row["ms"].clone();
    for k in ["error", "hint", "adjusted"] {
        if row[k] != J::Null {
            out[k] = row[k].clone()
        }
    }
    if row["metrics"]["warnings"] != J::Null {
        out["warnings"] = row["metrics"]["warnings"].clone()
    }
    for k in [
        "warnings",
        "renderer_fallback",
        "unchecked",
        "status",
        "job_id",
        "ok",
        "errors",
        "error",
        "adjusted",
        "timed_out",
        "all_done",
    ] {
        if row["result"][k] != J::Null {
            out["result"][k] = row["result"][k].clone()
        }
    }
    out
}

fn path_key(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    let path = PathBuf::from(path.to_string_lossy().to_lowercase());
    path
}

fn inputs(job: &J) -> Vec<String> {
    if job["tool"] != J::Null && job["op"] == J::Null {
        let mut args = tool_args(job).unwrap_or_default();
        if args.first().is_some_and(|s| s == "facts") {
            let old = option(&mut args, "--diff").ok().flatten();
            return args.into_iter().skip(1).take(1).chain(old).collect();
        }
        return vec![];
    }
    let steps = job["actions"]
        .list()
        .unwrap_or_default()
        .iter()
        .flat_map(|a| a["steps"].list().unwrap_or_default());
    std::iter::once(job)
        .chain(steps)
        .flat_map(|j| {
            // script_file may be a pipe, so file validation deliberately skips it.
            let script = j["script_file"].s().ok().map(str::to_owned);
            crate::validate::collect_input_paths(j)
                .unwrap_or_default()
                .into_iter()
                .map(|(_, path)| path)
                .chain(script)
        })
        .collect()
}

#[derive(Default)]
struct Session {
    last: Vec<J>,
    saved: BTreeMap<String, J>,
}

fn editable(path: &str) -> R<()> {
    if path.split('.').next() == Some("op") {
        return fail("op is read-only; submit a new job to change operations");
    }
    if path.len() > 1024 || path.split('.').count() > 64 || path.split('.').any(str::is_empty) {
        return fail("invalid patch path: expected 1..64 nonempty parts and at most 1024 bytes");
    }
    Ok(())
}

fn existing<'a>(mut node: &'a mut J, path: &str) -> Option<&'a mut J> {
    for part in path.split('.') {
        node = match node {
            J::Obj(fields) => fields.get_mut(part)?,
            J::Arr(items) if !part.starts_with('+') && (part == "0" || !part.starts_with('0')) => {
                items.get_mut(part.parse::<usize>().ok()?)?
            }
            _ => return None,
        };
    }
    Some(node)
}

fn splice(job: &mut J, row: &J) -> R<()> {
    let [path, start, count, insert] = row.items()? else {
        return fail("expected [path,start,delete_count,items]");
    };
    let path = path.s()?;
    let (start, count, insert) = (start.u()?, count.u()?, insert.items()?);
    editable(path)?;
    if let Some(J::Arr(items)) = existing(job, path) {
        if start > items.len() || count > items.len() - start {
            return fail(&format!(
                "{path}: start {start}, delete {count}, length {}",
                items.len()
            ));
        }
        items.splice(start..start + count, insert.iter().cloned());
        Ok(())
    } else {
        fail(&format!("expected an existing array at {path}"))
    }
}

fn edit(input: &J, saved: &BTreeMap<String, J>) -> R<J> {
    let m = input.obj()?;
    if m.keys().any(|k| {
        !matches!(
            k.as_str(),
            "job" | "use" | "unset" | "splice" | "patch" | "pick" | "frame_cache" | "save"
        )
    }) || m.contains_key("use") == m.contains_key("job")
    {
        return fail(
            "stream edit expects job or use, optional unset, splice, patch, pick, frame_cache and save",
        );
    }
    let base = if m.contains_key("use") {
        saved.get(input["use"].s()?).ok_or("unknown saved job")?
    } else {
        &input["job"]
    };
    base["op"].s()?;
    let mut job = base.clone();
    if let Some(unset) = m.get("unset") {
        let keys = unset.items()?;
        if keys.len() > 256 {
            return fail("unset expects at most 256 paths");
        }
        for key in keys {
            let path = key.s()?;
            editable(path)?;
            let (parent, field) = match path.rsplit_once('.') {
                Some((prefix, field)) => (existing(&mut job, prefix), field),
                None => (Some(&mut job), path),
            };
            if let Some(J::Obj(map)) = parent
                && map.remove(field).is_some()
            {
                continue;
            }
            return fail(&format!("unset expects an existing object key: {path}"));
        }
    }
    if let Some(changes) = m.get("splice") {
        let changes = changes.items()?;
        if changes.len() > 256 {
            return fail("splice expects at most 256 array edits");
        }
        for (i, change) in changes.iter().enumerate() {
            splice(&mut job, change).map_err(|e| format!("splice[{i}]: {e}"))?;
        }
    }
    if let Some(patch) = m.get("patch") {
        let fields = patch.obj()?;
        for (key, value) in fields {
            editable(key)?;
            if key
                .match_indices('.')
                .any(|(i, _)| fields.contains_key(&key[..i]))
                || !crate::override_merge::set_path(&mut job, key, value.clone())
            {
                return fail(&format!("invalid or conflicting patch path: {key}"));
            }
        }
    }
    if let Some(name) = m.get("save") {
        let name = name.s()?;
        if name.is_empty() || name.len() > 128 {
            return fail("save expects a name of 1..128 bytes");
        }
        let used: usize = saved
            .iter()
            .filter(|(k, _)| *k != name)
            .map(|(k, v)| k.len() + v.footprint())
            .sum();
        if used + name.len() + job.footprint() > system::mem_budget_bytes().min(64 << 20) {
            return fail("saved jobs exceed stream budget");
        }
    }
    Ok(job)
}

fn line(
    input: J,
    rt: &server::Runtime,
    dir: &Path,
    dry: bool,
    renderer: Option<&str>,
    session: &mut Session,
) -> R<String> {
    let start = Instant::now();
    let last = &mut session.last;
    if let Ok(m) = input.obj()
        && m.contains_key("get")
        && !m.contains_key("op")
    {
        if m.keys().any(|k| !matches!(k.as_str(), "get" | "pick")) {
            return fail("get accepts only get and pick");
        }
        let row = last.get(input["get"].u()?).ok_or("row not retained")?;
        let pick = fields(&input["pick"])?;
        return Ok(if pick.is_empty() {
            row.dump()
        } else {
            select(row, &pick).dump()
        });
    }
    // A failed edit must not let get return an unrelated earlier measurement.
    last.clear();
    let m = input.obj()?;
    let mut jobs;
    let mut options;
    if (m.contains_key("use") || m.contains_key("job")) && !m.contains_key("op") {
        jobs = vec![edit(&input, &session.saved)?];
        options = input;
    } else if m.contains_key("jobs") && !m.contains_key("op") {
        if m.keys()
            .any(|k| !matches!(k.as_str(), "jobs" | "defaults" | "pick"))
        {
            return fail("unexpected stream group field");
        }
        options = input;
        let J::Arr(list) = std::mem::take(&mut options["jobs"]) else {
            return fail("expected array");
        };
        if !(1..=256).contains(&list.len()) {
            return fail("stream expects 1..256 jobs");
        }
        let base = &options["defaults"];
        if base.footprint().saturating_mul(list.len()) > system::mem_budget_bytes().min(64 << 20) {
            return fail("expanded stream defaults exceed budget");
        }
        jobs = list;
        if *base != J::Null {
            let base = base.obj()?;
            for job in &mut jobs {
                let J::Obj(o) = job else {
                    return fail("expected job object");
                };
                for (k, v) in base {
                    if !o.contains_key(k) {
                        o.insert(k.clone(), v.clone());
                    }
                }
            }
        }
    } else {
        jobs = vec![input];
        options = obj([]);
    }
    let pick = fields(&options["pick"])?;
    let cache = options
        .obj()?
        .get("frame_cache")
        .map(J::s)
        .transpose()?
        .map(Path::new);
    let saving = options["save"].s().ok().map(|name| (name, jobs[0].clone()));
    // Resolve explicit destinations before starting any parallel writes.
    if jobs.len() > 1 {
        let mut owners = BTreeMap::new();
        for (i, job) in jobs.iter().enumerate() {
            let mut paths = vec![];
            ops::writes(job, dir, &mut paths)?;
            for path in paths {
                if let Some(first) = owners.insert(path_key(path), i)
                    && first != i
                {
                    return fail(&format!(
                        "jobs {first} and {i} share an output path; use separate lines"
                    ));
                }
            }
        }
        if !owners.is_empty() {
            for (path, i) in &owners {
                if path
                    .ancestors()
                    .skip(1)
                    .any(|p| owners.get(p).is_some_and(|other| other != i))
                {
                    return fail("jobs have overlapping output paths; use separate lines");
                }
            }
            for (i, job) in jobs.iter().enumerate() {
                for input in inputs(job) {
                    let path = path_key(std::path::absolute(dir.join(input))?);
                    if let Some(&writer) = path.ancestors().find_map(|p| owners.get(p))
                        && writer != i
                    {
                        return fail(&format!(
                            "job {i} reads job {writer}'s output; use separate lines"
                        ));
                    }
                }
            }
        }
    }
    let count = jobs.len();
    let budget = system::mem_budget_bytes().min(64 << 20);
    let saved = Mutex::new(Some((budget, vec![J::Null; count])));
    let workers = count.min(system::threads());
    let queue = Mutex::new(jobs.into_iter().enumerate());
    let slots = (0..count).map(|_| OnceLock::new()).collect::<Vec<_>>();
    let work = || loop {
        let Some((i, job)) = queue.lock().unwrap().next() else {
            break;
        };
        let t = Instant::now();
        let mut res = execute(job, rt, dir, dry, renderer, cache).unwrap_or_else(error);
        res["ms"] = elapsed(t);
        let text = if pick.is_empty() {
            res.dump()
        } else {
            select(&res, &pick).dump()
        };
        let ok = res["error"] == J::Null
            && res["result"]["error"] == J::Null
            && res["result"]["ok"] != J::Bool(false);
        let _ = slots[i].set((text, ok));
        let bytes = res.footprint();
        let mut saved = saved.lock().unwrap();
        if let Some((left, rows)) = saved.as_mut() {
            if bytes <= *left {
                *left -= bytes;
                rows[i] = res;
            } else {
                *saved = None;
            }
        }
    };
    std::thread::scope(|s| {
        for _ in 1..workers {
            s.spawn(work);
        }
        work();
    });
    if let Some((_, rows)) = saved.into_inner().unwrap() {
        *last = rows;
    }
    // Saving an input does not depend on its result fitting the retention budget.
    let saved_name = if let Some((name, job)) = saving
        && slots[0].get().unwrap().1
    {
        session.saved.insert(name.into(), job);
        format!("\"saved\":{},", st(name).dump())
    } else {
        String::new()
    };
    let mut text = format!(
        r#"{{{saved_name}"ms":{},"retained":{},"rows":["#,
        elapsed(start).dump(),
        !last.is_empty()
    );
    for (i, slot) in slots.into_iter().enumerate() {
        if i > 0 {
            text.push(',');
        }
        text.push_str(&slot.into_inner().unwrap().0);
    }
    text.push_str("]}");
    Ok(text)
}

pub(super) fn run(rt: &server::Runtime, dry: bool, renderer: Option<&str>) -> R<()> {
    let dir = std::env::current_dir()?;
    let mut session = Session::default();
    let mut input = std::io::stdin().lock();
    let mut out = std::io::stdout().lock();
    let mut buf = vec![];
    loop {
        buf.clear();
        if input
            .by_ref()
            .take((4 << 20) + 1)
            .read_until(b'\n', &mut buf)?
            == 0
        {
            break;
        }
        let response = if buf.len() > 4 << 20 {
            session.last.clear();
            if buf.last() != Some(&b'\n') {
                input.skip_until(b'\n')?;
            }
            obj([("error", st("stream line exceeds 4 MiB"))]).dump()
        } else {
            if buf.iter().all(u8::is_ascii_whitespace) {
                continue;
            }
            match parse(buf.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&buf)) {
                Ok(j) => line(j, rt, &dir, dry, renderer, &mut session)
                    .unwrap_or_else(|e| error(e).dump()),
                Err(e) => {
                    let mut reply = error(e);
                    if !session.last.is_empty() {
                        reply["retained_previous"] = J::Bool(true);
                    }
                    reply.dump()
                }
            }
        };
        writeln!(out, "{response}")?;
        out.flush()?;
    }
    rt.jobs.wait_until_idle();
    Ok(())
}
