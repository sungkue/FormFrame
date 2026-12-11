use crate::{R, fail, json::*, system};
use std::{
    collections::VecDeque,
    path::Path,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

trait PoisonSafe<T> {
    fn held(&self) -> std::sync::MutexGuard<'_, T>;
}
impl<T> PoisonSafe<T> for Mutex<T> {
    fn held(&self) -> std::sync::MutexGuard<'_, T> {
        self.lock().unwrap_or_else(|e| e.into_inner())
    }
}

pub fn planned(job: &J) -> R<J> {
    if job["op"].s()? == "forma" {
        for pair in job["args"].items()?.windows(2) {
            if matches!(pair[0].s(), Ok("-o" | "--out" | "--render" | "--draw")) {
                return Ok(st(&Path::new(job["cwd"].s()?)
                    .join(pair[1].s()?)
                    .to_string_lossy()));
            }
        }
    }
    if crate::shot::tracks_only(job) && job["op"].s()? == "shot" {
        return Ok(crate::shot::track_output(job).map_or(J::Null, st));
    }
    Ok(if job["output"] == J::Null {
        &job["output_json"]
    } else {
        &job["output"]
    }
    .clone())
}

/// How a request waits for slots, async workers and the GPU (see [`lane`]). Each lane has its own
/// slots and workers, and a heavy shot lends the GPU to waiting light requests between frames, so
/// a light request never waits behind a heavy one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Lane {
    Light,
    Heavy,
}

/// One `T` per lane.
#[derive(Default)]
pub(crate) struct PerLane<T> {
    pub(crate) light: T,
    pub(crate) heavy: T,
}
impl<T> PerLane<T> {
    pub(crate) fn of(&self, lane: Lane) -> &T {
        match lane {
            Lane::Light => &self.light,
            Lane::Heavy => &self.heavy,
        }
    }
    pub(crate) fn of_mut(&mut self, lane: Lane) -> &mut T {
        match lane {
            Lane::Light => &mut self.light,
            Lane::Heavy => &mut self.heavy,
        }
    }
    fn both(&self) -> [&T; 2] {
        [&self.light, &self.heavy]
    }
}

/// Frames a request may render and stay light, `FORMFRAME_LIGHT_FRAMES` (default 1, 0 = no
/// render is light). A heavy shot lends the GPU at frame boundaries, and a light one does not
/// lend at all, so a light request waits about one frame of whatever holds the GPU; with N it
/// waits up to N frames of the light request ahead of it. One frame makes every still light, the
/// unit the scheduler cannot split further.
fn light_frames() -> usize {
    static N: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *N.get_or_init(|| {
        std::env::var("FORMFRAME_LIGHT_FRAMES")
            .ok()
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(1)
    })
}

/// The submit-time cost of `j`: core entries ([`crate::cost::estimate`]) and extension hook
/// entries in one `cost` object, with `warnings` by the one rule of [`crate::cost::attach`];
/// `None` when an extension estimate fails (the run reports that error).
pub(crate) fn cost_plan(j: &J) -> Option<J> {
    let mut plan = obj([]);
    crate::cost::attach(&mut plan, crate::cost::estimate(j));
    crate::ext::merge_hook_costs(j, &mut plan).ok()?;
    Some(plan)
}

/// The one lane rule. Light: what takes no slot (dry runs, `fast` ops such as `inspect`, job
/// control) and any request whose cost entries ([`cost_plan`], extension hooks included) all
/// count at most [`light_frames`] frames, i.e. a still. Heavy: everything else, including any
/// request whose cost is unknown (no entry, an entry without frames, frames the clip length
/// decides, or a failed extension estimate).
pub(crate) fn lane(j: &J) -> Lane {
    let def = j["op"]
        .s()
        .ok()
        .and_then(crate::ops::lookup)
        .and_then(|o| o.def());
    let slot_free = def.is_some_and(|d| d.fast || matches!(d.exec, crate::ops::Exec::JobControl));
    let few_frames = || {
        cost_plan(j).is_some_and(|plan| {
            plan["cost"].obj().is_ok_and(|entries| {
                !entries.is_empty()
                    && entries
                        .values()
                        .all(|e| e["frames"].u().is_ok_and(|n| n <= light_frames()))
            })
        })
    };
    if j["dry_run"] == J::Bool(true) || slot_free || few_frames() {
        Lane::Light
    } else {
        Lane::Heavy
    }
}

thread_local! {static LANE:std::cell::Cell<Lane>=const{std::cell::Cell::new(Lane::Heavy)};}
/// The lane of the request this thread evaluates (heavy outside one); the GPU lease reads it.
pub(crate) fn current_lane() -> Lane {
    LANE.with(|l| l.get())
}
/// Runs the rest of a request in `lane` until the guard drops (nested requests restore it).
pub(crate) fn enter_lane(lane: Lane) -> LaneGuard {
    LaneGuard(LANE.with(|l| l.replace(lane)))
}
pub(crate) struct LaneGuard(Lane);
impl Drop for LaneGuard {
    fn drop(&mut self) {
        LANE.with(|l| l.set(self.0));
    }
}

type Task = Box<dyn FnOnce() + Send>;
/// Least room for job records, so async jobs stay admissible under a tiny `FORMFRAME_CACHE_MB`.
const HISTORY_BYTES: usize = 64 << 20;
struct Entry {
    bytes: usize,
    parent: Option<std::sync::Weak<system::JobContext>>,
    info: J,
    start: Instant,
    elapsed: Option<f64>,
    ctx: Arc<system::JobContext>,
}
impl Entry {
    fn snapshot(&self, compact: bool) -> J {
        let mut out = if compact {
            obj(["job_id", "op", "status", "planned_output"].map(|k| (k, self.info[k].clone())))
        } else {
            self.info.clone()
        };
        out["elapsed_s"] = J::Num(
            self.elapsed
                .unwrap_or_else(|| self.start.elapsed().as_secs_f64()),
        );
        if let Some((done, total)) = *self.ctx.progress.held() {
            out["progress"] = obj([("done", num(done)), ("total", num(total))]);
        }
        out
    }
}
struct Pending {
    id: String,
    deps: Vec<Arc<Mutex<Entry>>>,
    run: Task,
}
#[derive(Default)]
struct Pool {
    queue: Mutex<(VecDeque<Pending>, bool)>,
    ready: Condvar,
}
impl Pool {
    fn worker(&self) {
        loop {
            let mut q = self.queue.held();
            let p = loop {
                if q.1 {
                    return;
                }
                if let Some(i) =
                    q.0.iter()
                        .position(|p| p.deps.iter().all(|v| v.held().elapsed.is_some()))
                {
                    break q.0.remove(i).unwrap();
                }
                q = self.ready.wait(q).unwrap_or_else(|e| e.into_inner());
            };
            drop(q);
            (p.run)();
        }
    }
    fn wake(&self) {
        let _guard = self.queue.held();
        self.ready.notify_all();
    }
}
pub struct Registry {
    capacity: usize,
    /// Queued, running and finished records together; finished ones go oldest first to make room.
    history_bytes: usize,
    evictions: AtomicU64,
    entries: Mutex<VecDeque<Arc<Mutex<Entry>>>>,
    changed: Condvar,
    /// `workers` threads per lane, so a light job never waits for a heavy one to finish.
    pool: Arc<PerLane<Pool>>,
}
impl Registry {
    pub fn new(workers: usize) -> Arc<Self> {
        let capacity = workers.saturating_mul(32).clamp(1024, 4096);
        let history_bytes = system::cache_budget().job_history.max(HISTORY_BYTES);
        Self::bounded_with(workers, capacity, history_bytes)
    }
    #[cfg(test)]
    fn bounded(workers: usize, capacity: usize) -> Arc<Self> {
        Self::bounded_with(workers, capacity, HISTORY_BYTES)
    }
    fn bounded_with(workers: usize, capacity: usize, history_bytes: usize) -> Arc<Self> {
        let pool = Arc::new(PerLane::<Pool>::default());
        for lane in [Lane::Light, Lane::Heavy] {
            for _ in 0..workers {
                let p = pool.clone();
                std::thread::spawn(move || p.of(lane).worker());
            }
        }
        Arc::new(Self {
            capacity,
            history_bytes,
            evictions: AtomicU64::new(0),
            entries: Default::default(),
            changed: Condvar::new(),
            pool,
        })
    }
    pub(crate) fn enqueue(
        self: &Arc<Self>,
        op: &str,
        lane: Lane,
        output: J,
        bytes: usize,
        run: impl FnOnce() -> R<J> + Send + 'static,
    ) -> R<J> {
        self.enqueue_after(op, lane, output, &[], bytes, run)
    }
    pub(crate) fn enqueue_after(
        self: &Arc<Self>,
        op: &str,
        lane: Lane,
        output: J,
        deps: &[&str],
        bytes: usize,
        run: impl FnOnce() -> R<J> + Send + 'static,
    ) -> R<J> {
        let (id, entry) = record(op, "queued", output, bytes);
        let (info, ctx) = {
            let e = entry.held();
            (e.info.clone(), e.ctx.clone())
        };
        let registry = self.clone();
        let mut entries = self.entries.held();
        system::check_canceled()?;
        let deps = deps
            .iter()
            .map(|id| {
                entries
                    .iter()
                    .find(|v| v.held().info["job_id"].s().ok() == Some(id))
                    .cloned()
                    .ok_or("async prerequisite expired")
            })
            .collect::<Result<Vec<_>, _>>()?;
        if bytes > self.history_bytes {
            return fail("job exceeds queue memory budget");
        }
        if !self.make_room(&mut entries, 1, bytes) {
            return fail("job queue full");
        }
        entries.push_back(entry.clone());
        let task = move || {
            let queued = {
                let mut e = entry.held();
                if e.elapsed.is_some() {
                    return;
                }
                e.info["status"] = st("running");
                e.start.elapsed()
            };
            let (result, metrics) = system::with_context(Some(ctx.clone()), || {
                system::stage(|| {
                    system::waited(system::Wait::Queue, queued);
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(run))
                        .unwrap_or_else(|_| fail("job worker panicked"))
                })
            });
            // the rows of the stage that just ended on this thread
            let adjusted = system::take_adjusted();
            let mut history = registry.entries.held();
            if ctx.canceled() {
                history = registry
                    .changed
                    .wait_while(history, |entries| {
                        entries.iter().any(|v| {
                            let e = v.held();
                            e.elapsed.is_none()
                                && e.parent
                                    .as_ref()
                                    .and_then(|p| p.upgrade())
                                    .is_some_and(|p| Arc::ptr_eq(&p, &ctx))
                        })
                    })
                    .unwrap_or_else(|e| e.into_inner());
            }
            let mut e = entry.held();
            let canceled = ctx.canceled();
            let status = if canceled {
                "canceled"
            } else {
                match result {
                    Ok(v) if v["exit_code"].u().is_ok_and(|n| n != 0) => {
                        e.info["error"] = v["stderr"].clone();
                        e.info["result"] = v;
                        "failed"
                    }
                    Ok(v) => {
                        e.info["result"] = v;
                        "done"
                    }
                    Err(err) => {
                        e.info["error"] = st(&err.to_string());
                        "failed"
                    }
                }
            };
            ctx.finish(status != "done");
            e.info["metrics"] = metrics;
            if !adjusted.is_empty() {
                e.info["adjusted"] = arr(adjusted);
            }
            e.info["status"] = st(status);
            e.elapsed = Some(e.start.elapsed().as_secs_f64());
            e.bytes = e.info.footprint();
            drop(e);
            drop(entry);
            // the record grew by its result; best effort, a full history of unfinished jobs stays
            registry.make_room(&mut history, 0, 0);
            // a job of either lane may have waited on this one
            for pool in registry.pool.both() {
                pool.wake();
            }
            registry.changed.notify_all();
        };
        let pool = self.pool.of(lane);
        pool.queue.held().0.push_back(Pending {
            id,
            deps,
            run: Box::new(task),
        });
        pool.ready.notify_one();
        Ok(info)
    }
    /// Lists a synchronous request while it runs; `None` when the registry is full (the request
    /// then runs unlisted). See [`Tracked`].
    pub(crate) fn track(self: &Arc<Self>, op: &str, output: J) -> Option<Tracked> {
        let (_, entry) = record(op, "running", output, 0);
        let mut entries = self.entries.held();
        if !self.make_room(&mut entries, 1, 0) {
            return None;
        }
        entries.push_back(entry.clone());
        Some(Tracked {
            registry: self.clone(),
            entry,
        })
    }
    /// Drops the oldest finished records nobody is waiting on until `items` more records of `bytes`
    /// fit both caps; false when unfinished or watched records alone fill them.
    fn make_room(
        &self,
        entries: &mut VecDeque<Arc<Mutex<Entry>>>,
        items: usize,
        bytes: usize,
    ) -> bool {
        let mut retained = entries.iter().map(|v| v.held().bytes).sum::<usize>();
        while entries.len() + items > self.capacity
            || retained.saturating_add(bytes) > self.history_bytes
        {
            let Some(i) = entries
                .iter()
                .position(|v| Arc::strong_count(v) == 1 && v.held().elapsed.is_some())
            else {
                return false;
            };
            retained -= entries.remove(i).unwrap().held().bytes;
            self.evictions.fetch_add(1, Ordering::Relaxed);
        }
        true
    }
    pub fn usage(&self) -> system::CacheUsage {
        let entries = self.entries.held();
        system::CacheUsage {
            bytes: entries.iter().map(|v| v.held().bytes).sum(),
            entries: entries.len(),
            evictions: self.evictions.load(Ordering::Relaxed),
            budget: self.history_bytes,
        }
    }
    pub fn wait_until_idle(&self) {
        drop(
            self.changed
                .wait_while(self.entries.held(), |jobs| {
                    jobs.iter().any(|job| job.held().elapsed.is_none())
                })
                .unwrap_or_else(|e| e.into_inner()),
        );
    }
    pub fn control(&self, j: &J) -> R<J> {
        let mut entries = self.entries.held();
        let op = j["op"].s()?;
        if op == "job-list" {
            let status = j["status"].s().ok();
            return Ok(obj([(
                "jobs",
                arr(entries.iter().rev().filter_map(|v| {
                    let e = v.held();
                    (status.is_none() || e.info["status"].s().ok() == status)
                        .then(|| e.snapshot(true))
                })),
            )]));
        }
        let ids = if op == "job-wait" && j["job_ids"] != J::Null {
            if j["job_id"] != J::Null {
                return fail("supply job_id or job_ids");
            }
            j["job_ids"]
                .items()?
                .iter()
                .map(J::s)
                .collect::<R<Vec<_>>>()?
        } else {
            vec![j["job_id"].s()?]
        };
        let targets = ids
            .iter()
            .map(|id| {
                entries
                    .iter()
                    .find(|v| v.held().info["job_id"].s().ok() == Some(id))
                    .cloned()
                    .ok_or_else(|| format!("unknown job {id}").into())
            })
            .collect::<R<Vec<_>>>()?;
        if op == "job-wait" {
            let any = j["any"] == J::Bool(true);
            let pending = |_: &mut VecDeque<_>| {
                let mut unfinished = targets.iter().map(|t| t.held().elapsed.is_none());
                if any {
                    unfinished.all(|v| v)
                } else {
                    unfinished.any(|v| v)
                }
            };
            if let Ok(ms) = j["timeout_ms"].u() {
                entries = self
                    .changed
                    .wait_timeout_while(entries, Duration::from_millis(ms as u64), pending)
                    .unwrap_or_else(|e| e.into_inner())
                    .0;
            } else {
                entries = self
                    .changed
                    .wait_while(entries, pending)
                    .unwrap_or_else(|e| e.into_inner());
            }
            let completed: Vec<_> = targets
                .iter()
                .zip(&ids)
                .filter(|(t, _)| t.held().elapsed.is_some())
                .map(|(_, id)| st(id))
                .collect();
            let all_done = completed.len() == targets.len();
            let timed_out = if any { completed.is_empty() } else { !all_done };
            let jobs = arr(targets.iter().map(|t| t.held().snapshot(false)));
            drop(entries);
            return Ok(obj([
                ("timed_out", J::Bool(timed_out)),
                ("completed_ids", arr(completed)),
                ("all_done", J::Bool(all_done)),
                ("jobs", jobs),
            ]));
        }
        if op == "job-cancel" && targets[0].held().elapsed.is_none() {
            let parent = targets[0].held().ctx.clone();
            let mut canceled = std::collections::BTreeSet::new();
            for entry in entries.iter() {
                let mut e = entry.held();
                if e.elapsed.is_some()
                    || !(Arc::ptr_eq(&parent, &e.ctx)
                        || e.parent
                            .as_ref()
                            .and_then(|v| v.upgrade())
                            .is_some_and(|p| p.canceled()))
                {
                    continue;
                }
                e.ctx.cancel();
                if e.info["status"].s()? == "queued" {
                    e.info["status"] = st("canceled");
                    e.elapsed = Some(e.start.elapsed().as_secs_f64());
                    canceled.insert(e.info["job_id"].s()?.to_owned());
                }
            }
            for pool in self.pool.both() {
                pool.queue.held().0.retain(|p| !canceled.contains(&p.id));
                pool.wake();
            }
            self.changed.notify_all();
        }
        Ok(targets[0].held().snapshot(false))
    }
}

/// A new record of `op` in `status`, a child of the job this thread runs (if any).
fn record(op: &str, status: &str, output: J, bytes: usize) -> (String, Arc<Mutex<Entry>>) {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let id = format!(
        "j-{:x}-{:x}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    let info = obj([
        ("job_id", st(&id)),
        ("op", st(op)),
        ("status", st(status)),
        ("planned_output", output),
    ]);
    let entry = Arc::new(Mutex::new(Entry {
        bytes,
        parent: system::context().as_ref().map(Arc::downgrade),
        info,
        start: Instant::now(),
        elapsed: None,
        ctx: Default::default(),
    }));
    (id, entry)
}

/// A synchronous request's record while it runs, as an async job's: job-list, job-status and
/// job-wait see it with its progress, job-cancel stops it. A request never stops because its
/// client left: once finished the record leaves the list as the reply goes out, and
/// [`Finished::undelivered`] puts it back with the reply, so a client that timed out finds the
/// result with job-list and job-status.
pub(crate) struct Tracked {
    registry: Arc<Registry>,
    entry: Arc<Mutex<Entry>>,
}
impl Tracked {
    /// Run the request in this context, so cancel, progress and child jobs reach the record.
    pub(crate) fn context(&self) -> Arc<system::JobContext> {
        self.entry.held().ctx.clone()
    }
    pub(crate) fn job_id(&self) -> J {
        self.entry.held().info["job_id"].clone()
    }
    /// Shown by job-status while the request runs (the submit-time cost warnings as `metrics`).
    pub(crate) fn note(&self, key: &str, value: J) {
        self.entry.held().info[key] = value;
    }
    /// Records the reply (`result` or `error`, `metrics`) as the finished job and takes it off
    /// the list, before the reply is written.
    pub(crate) fn finish(self, reply: &J) -> Finished {
        let mut e = self.entry.held();
        let canceled = e.ctx.canceled();
        let status = if canceled {
            "canceled"
        } else if reply["error"] != J::Null {
            "failed"
        } else {
            "done"
        };
        for key in ["result", "error", "metrics", "adjusted"] {
            if reply[key] != J::Null {
                e.info[key] = reply[key].clone();
            }
        }
        // as for async jobs, a canceled request leaves no published output behind
        e.ctx.finish(canceled);
        e.info["status"] = st(status);
        e.elapsed = Some(e.start.elapsed().as_secs_f64());
        e.bytes = e.info.footprint();
        drop(e);
        Finished {
            registry: self.registry.clone(),
            entry: self.entry.clone(),
        }
    }
}
impl Drop for Tracked {
    fn drop(&mut self) {
        let mut entries = self.registry.entries.held();
        entries.retain(|v| !Arc::ptr_eq(v, &self.entry));
        drop(entries);
        self.registry.changed.notify_all();
    }
}
/// A finished synchronous request whose reply is being written.
pub(crate) struct Finished {
    registry: Arc<Registry>,
    entry: Arc<Mutex<Entry>>,
}
impl Finished {
    /// The reply did not reach the client: list the record again for job-status.
    pub(crate) fn undelivered(self) {
        let mut entries = self.registry.entries.held();
        let bytes = self.entry.held().bytes;
        if self.registry.make_room(&mut entries, 1, bytes) {
            entries.push_back(self.entry);
        }
    }
}

impl Drop for Registry {
    fn drop(&mut self) {
        for pool in self.pool.both() {
            pool.queue.held().1 = true;
            pool.ready.notify_all();
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    #[test]
    fn cancel_and_evict_completed_entries() -> R<()> {
        let r = Registry::bounded(1, 2);
        let (ready, started) = mpsc::channel();
        let (release, hold) = mpsc::channel();
        let running = r.enqueue("inspect", Lane::Heavy, J::Null, 0, move || {
            ready.send(())?;
            hold.recv()?;
            system::check_canceled()?;
            Ok(J::Null)
        })?;
        started.recv_timeout(Duration::from_secs(5))?;
        let queued = r.enqueue("inspect", Lane::Heavy, J::Null, 0, || {
            panic!("canceled task executed")
        })?;
        let control =
            |op: &str, j: &J| r.control(&obj([("op", st(op)), ("job_id", j["job_id"].clone())]));
        assert!(
            r.enqueue("inspect", Lane::Heavy, J::Null, 0, || Ok(J::Null))
                .is_err()
        );
        assert_eq!(control("job-cancel", &queued)?["status"], st("canceled"));
        control("job-cancel", &running)?;
        release.send(())?;
        assert_eq!(
            control("job-wait", &running)?["jobs"].items()?[0]["status"],
            st("canceled")
        );
        let next = r.enqueue("sample", Lane::Heavy, J::Null, 0, || Ok(num(7)))?;
        assert!(control("job-status", &running).is_err());
        assert_eq!(
            control("job-wait", &next)?["jobs"].items()?[0]["result"],
            num(7)
        );
        assert!(r.usage().evictions >= 1);
        Ok(())
    }
    #[test]
    fn a_job_behind_a_busy_worker_reports_its_queue_wait_apart_from_its_run_time() -> R<()> {
        let r = Registry::bounded(1, 4);
        let (ready, started) = mpsc::channel();
        let (release, hold) = mpsc::channel();
        r.enqueue("inspect", Lane::Heavy, J::Null, 0, move || {
            ready.send(())?;
            hold.recv()?;
            Ok(J::Null)
        })?;
        started.recv_timeout(Duration::from_secs(5))?;
        let behind = r.enqueue("sample", Lane::Heavy, J::Null, 0, || Ok(J::Null))?;
        let held = Duration::from_millis(200);
        std::thread::sleep(held);
        release.send(())?;
        let done = r.control(&obj([
            ("op", st("job-wait")),
            ("job_id", behind["job_id"].clone()),
        ]))?;
        let metrics = &done["jobs"].items()?[0]["metrics"];
        assert!(
            metrics["queue_wait_s"].f()? >= held.as_secs_f64(),
            "{}",
            metrics.dump()
        );
        assert!(
            metrics["wall_s"].f()? < held.as_secs_f64(),
            "{}",
            metrics.dump()
        );
        assert_eq!(metrics["gpu_wait_s"].f()?, 0.0);
        Ok(())
    }
    #[test]
    fn stills_plans_and_slot_free_ops_are_light_and_sequences_or_unknown_costs_heavy() -> R<()> {
        let lane_of = |job: &str| lane(&parse(job.as_bytes()).unwrap());
        for light in [
            r#"{"op":"shot","frame":12,"width":3840,"height":2160}"#,
            r#"{"op":"shot","start_frame":5,"end_frame":5,"atmosphere":{}}"#,
            r#"{"op":"shot","end_frame":299,"dry_run":true}"#,
            r#"{"op":"retopo","dry_run":true}"#,
            r#"{"op":"inspect","model":"a.glb"}"#,
            r#"{"op":"job-wait","job_id":"j-1"}"#,
        ] {
            assert_eq!(lane_of(light), Lane::Light, "{light}");
        }
        for heavy in [
            r#"{"op":"shot","end_frame":1}"#,
            r#"{"op":"shot","end_frame":299,"width":64,"height":64}"#,
            // the clip length decides the frame count
            r#"{"op":"shot","model":"a.glb","clip":"run"}"#,
            r#"{"op":"bake-maps"}"#,
            r#"{"op":"retopo","model":"a.glb"}"#,
            r##"{"op":"compare","model":"a.glb","clips":["#0"]}"##,
            r#"{"op":"batch","actions":[]}"#,
        ] {
            assert_eq!(lane_of(heavy), Lane::Heavy, "{heavy}");
        }
        Ok(())
    }
    #[test]
    fn an_extension_cost_without_a_frame_count_makes_a_still_heavy() -> R<()> {
        use crate::ext::{ExtensionRegistry, PreparedRenderShot, RenderPassHook};
        /// A pass that simulates before the frame (as a steam bake does) unless `frames` is set.
        struct Bake;
        impl RenderPassHook for Bake {
            fn name(&self) -> &str {
                "bake"
            }
            fn shot_field(&self) -> &str {
                "bake_fx"
            }
            fn prepare_shot(&self, _job: &J) -> R<Option<Box<dyn PreparedRenderShot>>> {
                Ok(None)
            }
            fn cost(&self, job: &J) -> R<Option<J>> {
                let frames = job["bake_fx"]["frames"].clone();
                Ok(Some(crate::cost::entry(
                    &[("frames", frames)],
                    1e6,
                    "cells",
                    &[],
                    None,
                )))
            }
        }
        let mut reg = ExtensionRegistry::new();
        reg.register_render(Bake);
        crate::ext::with_test_registry(reg, || -> R<()> {
            let lane_of = |job: &[u8]| -> R<Lane> { Ok(lane(&parse(job)?)) };
            let still = br#"{"op":"shot","frame":0,"width":64,"height":64}"#;
            assert_eq!(lane_of(still)?, Lane::Light);
            let baked = br#"{"op":"shot","frame":0,"width":64,"height":64,"bake_fx":{}}"#;
            assert_eq!(lane_of(baked)?, Lane::Heavy);
            let one = br#"{"op":"shot","frame":0,"width":64,"height":64,"bake_fx":{"frames":1}}"#;
            assert_eq!(lane_of(one)?, Lane::Light);
            Ok(())
        })
    }
    #[test]
    fn a_light_job_runs_while_every_heavy_worker_is_busy() -> R<()> {
        let r = Registry::bounded(1, 8);
        let (ready, started) = mpsc::channel();
        let (release, hold) = mpsc::channel::<()>();
        let heavy = r.enqueue("shot", Lane::Heavy, J::Null, 0, move || {
            ready.send(())?;
            hold.recv()?;
            Ok(J::Null)
        })?;
        started.recv_timeout(Duration::from_secs(5))?;
        let behind = r.enqueue("shot", Lane::Heavy, J::Null, 0, || Ok(J::Null))?;
        let light = r.enqueue("shot", Lane::Light, J::Null, 0, || Ok(num(1)))?;
        let wait = |j: &J| {
            r.control(&obj([
                ("op", st("job-wait")),
                ("job_id", j["job_id"].clone()),
                ("timeout_ms", num(5000)),
            ]))
        };
        let done = wait(&light)?;
        assert_eq!(done["timed_out"], J::Bool(false), "{}", done.dump());
        assert_eq!(done["jobs"].items()?[0]["result"], num(1));
        let status = |j: &J| {
            r.control(&obj([
                ("op", st("job-status")),
                ("job_id", j["job_id"].clone()),
            ]))
            .map(|s| s["status"].clone())
        };
        assert_eq!(status(&heavy)?, st("running"));
        assert_eq!(status(&behind)?, st("queued"));
        release.send(())?;
        assert_eq!(wait(&behind)?["all_done"], J::Bool(true));
        Ok(())
    }
}
