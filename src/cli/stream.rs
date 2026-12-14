use super::*;
use crate::json::arr;
use std::{
    collections::BTreeMap,
    io::{BufRead, Write},
    sync::{Mutex, mpsc},
    time::Instant,
};

pub(super) fn help() -> J {
    obj([
        (
            "usage",
            st(
                "formframe stream [--pipe NAME] [--threads auto] [--renders N] [--dry-run] < jobs.jsonl",
            ),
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
                r##"{"save":"a","job":{...}} then {"use":"a","patch":{"ui.layers.0.fill":"#ffffff","output":"v2.png"}}. Optional pick, frame_cache (UI PNG sequence directory), save (store on success). Inputs only, process-local, charged to the client memory budget."##,
            ),
        ),
        (
            "changes",
            st(
                r#"Order: unset ["frame"] removes existing object keys, splice [["ui.layers",2,1,[]]] edits arrays in order [path,start,delete_count,items], then patch sets dotted paths using the resulting indices. Zero-based. Insert with count 0, append at length. Check saved before reuse."#,
            ),
        ),
        (
            "limits",
            st(
                "4 MiB per line. Expanded defaults, saved inputs and retained rows use the client work budget. If retained is false, retained_count reports how many rows still support get by their original index. Jobs share the daemon. EOF waits only for this stream’s async jobs.",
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
    opts: autostart::LaunchOptions<'_>,
    dir: &Path,
    dry: bool,
    renderer: Option<&str>,
    cache: Option<&Path>,
    prefer: Option<&str>,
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
    if let Some(name) = prefer {
        crate::recommend::apply(&mut job, name)?;
    }
    let mut send = |j: &J| server::request(j, opts);
    let reply = match cache {
        Some(folder) => super::frame_cache::run(&job, folder, &mut send)?,
        None => send(&job)?,
    };
    with_notes(reply, notes)
}

fn fields(pick: &J) -> R<Vec<&str>> {
    let keys = pick.list()?.iter().map(J::s).collect::<R<Vec<_>>>()?;
    if keys.iter().any(|k| k.split('.').any(str::is_empty)) {
        return fail("pick expects nonempty result paths");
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

fn select(row: &J, keys: &[&str], mut budget: usize) -> R<J> {
    let mut out = obj([]);
    let mut result = obj([]);
    for &k in keys {
        if row["error"] != J::Null && row["result"] == J::Null {
            break;
        }
        if result.obj()?.contains_key(k) {
            continue;
        }
        if let Some(v) = picked(&row["result"], k) {
            // Overlapping paths and array-index aliases can multiply a large subtree.
            budget = budget
                .checked_sub(v.footprint())
                .ok_or("picked fields exceed stream budget")?;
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
    Ok(out)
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
    if path.split('.').count() > 100 || path.split('.').any(str::is_empty) {
        return fail("invalid patch path: expected 1..100 nonempty parts");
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
        if name.is_empty() {
            return fail("save expects a nonempty name");
        }
    }
    Ok(job)
}

struct Client<'a> {
    opts: autostart::LaunchOptions<'a>,
    workers: usize,
    prefer: Option<&'a str>,
    pending: Mutex<Vec<String>>,
}

fn line(
    input: J,
    client: &Client<'_>,
    dir: &Path,
    dry: bool,
    renderer: Option<&str>,
    session: &mut Session,
    out: &mut impl Write,
) -> R<()> {
    let start = Instant::now();
    let budget = system::compute_mem_budget(client.workers, client.opts.mem_mb);
    let last = &mut session.last;
    if let Ok(m) = input.obj()
        && m.contains_key("get")
        && !m.contains_key("op")
    {
        if m.keys().any(|k| !matches!(k.as_str(), "get" | "pick")) {
            return fail("get accepts only get and pick");
        }
        let row = last
            .get(input["get"].u()?)
            .filter(|r| **r != J::Null)
            .ok_or("row not retained")?;
        let pick = fields(&input["pick"])?;
        let text = if pick.is_empty() {
            row.dump()
        } else {
            select(row, &pick, budget)?.dump()
        };
        return Ok(writeln!(out, "{text}")?);
    }
    // A failed edit must not let get return an unrelated earlier measurement.
    *last = Vec::new();
    let saved_bytes = session
        .saved
        .iter()
        .map(|(name, job)| name.len() + job.footprint())
        .sum::<usize>();
    let mut left = budget.saturating_sub(saved_bytes);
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
        if list.is_empty() {
            return fail("stream expects at least one job");
        }
        let base = &options["defaults"];
        for job in &list {
            left = left
                .checked_sub(job.footprint())
                .ok_or("stream jobs exceed budget")?;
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
                        // Same object-entry estimate as J::footprint, only for missing keys.
                        left = left
                            .checked_sub(64 + k.len() + v.footprint())
                            .ok_or("expanded stream defaults exceed budget")?;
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
    let mut saving = if let Ok(name) = options["save"].s() {
        let replaced = session
            .saved
            .get(name)
            .map_or(0, |old| name.len() + old.footprint());
        let remaining = (left + replaced)
            .checked_sub(name.len() + jobs[0].footprint())
            .ok_or("saved jobs exceed stream budget")?;
        Some((name, jobs[0].clone(), remaining))
    } else {
        None
    };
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
    let workers = count.min(client.workers);
    let run_job = |job: J| {
        let t = Instant::now();
        let background = job["async"] == J::Bool(true);
        let mut res = execute(job, client.opts, dir, dry, renderer, cache, client.prefer)
            .unwrap_or_else(error);
        if background && let Ok(id) = res["result"]["job_id"].s() {
            client.pending.lock().unwrap().push(id.to_owned());
        }
        res["ms"] = elapsed(t);
        res
    };
    let mut retained = 0;
    let mut saved_name = String::new();
    last.reserve_exact(count);
    write!(out, "{{\"rows\":[")?;
    let mut emit = |mut res: J| -> R<()> {
        if !last.is_empty() {
            write!(out, ",")?;
        }
        if let Some((name, job, remaining)) = saving.take()
            && res["error"] == J::Null
            && res["result"]["error"] == J::Null
            && res["result"]["ok"] != J::Bool(false)
        {
            session.saved.insert(name.into(), job);
            left = remaining;
            saved_name = format!("\"saved\":{},", st(name).dump());
        }
        let text = if pick.is_empty() {
            res.dump()
        } else {
            match select(&res, &pick, budget) {
                Ok(selected) => selected.dump(),
                Err(e) => {
                    res["pick_error"] = st(&e.to_string());
                    res.dump()
                }
            }
        };
        out.write_all(text.as_bytes())?;
        if let Some(remaining) = left.checked_sub(res.footprint()) {
            left = remaining;
            retained += 1;
            last.push(res);
        } else {
            last.push(J::Null);
        }
        Ok(())
    };
    if workers == 1 {
        for job in jobs {
            emit(run_job(job))?;
        }
    } else {
        // Enqueue receivers in input order. Each worker holds at most one unsent reply.
        let queue = Mutex::new(jobs.into_iter());
        let (order, replies) = mpsc::sync_channel(workers);
        std::thread::scope(|s| -> R<()> {
            for _ in 0..workers {
                let order = order.clone();
                let queue = &queue;
                s.spawn(move || {
                    loop {
                        let (tx, rx) = mpsc::sync_channel(0);
                        let job = {
                            let mut queue = queue.lock().unwrap();
                            let Some(job) = queue.next() else { break };
                            if order.send(rx).is_err() {
                                break;
                            }
                            job
                        };
                        if tx.send(run_job(job)).is_err() {
                            break;
                        }
                    }
                });
            }
            drop(order);
            for reply in replies {
                emit(reply.recv()?)?;
            }
            Ok(())
        })?;
    }
    if retained == 0 {
        last.clear();
    }
    writeln!(
        out,
        "],{saved_name}\"ms\":{},\"retained\":{},\"retained_count\":{retained}}}",
        elapsed(start).dump(),
        retained == count
    )?;
    Ok(())
}

pub(super) fn run(
    opts: autostart::LaunchOptions<'_>,
    workers: usize,
    dry: bool,
    renderer: Option<&str>,
    prefer: Option<&str>,
) -> R<()> {
    let client = Client {
        opts,
        workers,
        prefer,
        pending: Mutex::default(),
    };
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
                Ok(j) => match line(j, &client, &dir, dry, renderer, &mut session, &mut out) {
                    Ok(()) => {
                        out.flush()?;
                        continue;
                    }
                    Err(e) if e.is::<std::io::Error>() => return Err(e),
                    Err(e) => error(e).dump(),
                },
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
    for id in client.pending.into_inner().unwrap() {
        server::wait_for(&id, opts)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streams_more_than_256_jobs_and_only_charges_missing_defaults() {
        let client = Client {
            opts: autostart::LaunchOptions {
                mem_mb: Some(256),
                ..Default::default()
            },
            workers: 3,
            prefer: None,
            pending: Mutex::default(),
        };
        let mut session = Session::default();
        let mut out = vec![];
        let jobs =
            arr((0..257).map(|i| obj([("tool", arr([st("describe"), st(&format!("row_{i}"))]))])));
        let input = obj([
            ("jobs", jobs),
            ("defaults", obj([("tool", st(&"a".repeat(1 << 20)))])),
        ]);
        line(
            input,
            &client,
            Path::new("."),
            false,
            None,
            &mut session,
            &mut out,
        )
        .unwrap();
        let result = parse(&out).unwrap();
        assert_eq!(result["rows"].items().unwrap().len(), 257);
        assert_eq!(result["retained_count"], num(257));
        for (i, row) in result["rows"].items().unwrap().iter().enumerate() {
            assert!(row["error"].s().unwrap().contains(&format!("'row_{i}'")));
        }
        let pick = arr((0..257).map(|i| st(&i.to_string())));
        assert_eq!(fields(&pick).unwrap().len(), 257);
        assert!(select(&obj([("result", obj([("a", num(1))]))]), &["a"], 0).is_err());
    }
}
