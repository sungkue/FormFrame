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
    pool: Arc<Pool>,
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
        let pool = Arc::new(Pool::default());
        for _ in 0..workers {
            let p = pool.clone();
            std::thread::spawn(move || p.worker());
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
    pub fn enqueue(
        self: &Arc<Self>,
        op: &str,
        output: J,
        bytes: usize,
        run: impl FnOnce() -> R<J> + Send + 'static,
    ) -> R<J> {
        self.enqueue_after(op, output, &[], bytes, run)
    }
    pub fn enqueue_after(
        self: &Arc<Self>,
        op: &str,
        output: J,
        deps: &[&str],
        bytes: usize,
        run: impl FnOnce() -> R<J> + Send + 'static,
    ) -> R<J> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = format!(
            "j-{:x}-{:x}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let info = obj([
            ("job_id", st(&id)),
            ("op", st(op)),
            ("status", st("queued")),
            ("planned_output", output),
        ]);
        let ctx = Arc::new(system::JobContext::default());
        let entry = Arc::new(Mutex::new(Entry {
            bytes,
            parent: system::context().as_ref().map(Arc::downgrade),
            info: info.clone(),
            start: Instant::now(),
            elapsed: None,
            ctx: ctx.clone(),
        }));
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
            e.info["status"] = st(status);
            e.elapsed = Some(e.start.elapsed().as_secs_f64());
            e.bytes = e.info.footprint();
            drop(e);
            drop(entry);
            // the record grew by its result; best effort, a full history of unfinished jobs stays
            registry.make_room(&mut history, 0, 0);
            registry.pool.wake();
            registry.changed.notify_all();
        };
        self.pool.queue.held().0.push_back(Pending {
            id,
            deps,
            run: Box::new(task),
        });
        self.pool.ready.notify_one();
        Ok(info)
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
            self.pool
                .queue
                .held()
                .0
                .retain(|p| !canceled.contains(&p.id));
            self.pool.wake();
            self.changed.notify_all();
        }
        Ok(targets[0].held().snapshot(false))
    }
}

impl Drop for Registry {
    fn drop(&mut self) {
        self.pool.queue.held().1 = true;
        self.pool.ready.notify_all();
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
        let running = r.enqueue("inspect", J::Null, 0, move || {
            ready.send(())?;
            hold.recv()?;
            system::check_canceled()?;
            Ok(J::Null)
        })?;
        started.recv_timeout(Duration::from_secs(5))?;
        let queued = r.enqueue("inspect", J::Null, 0, || panic!("canceled task executed"))?;
        let control =
            |op: &str, j: &J| r.control(&obj([("op", st(op)), ("job_id", j["job_id"].clone())]));
        assert!(r.enqueue("inspect", J::Null, 0, || Ok(J::Null)).is_err());
        assert_eq!(control("job-cancel", &queued)?["status"], st("canceled"));
        control("job-cancel", &running)?;
        release.send(())?;
        assert_eq!(
            control("job-wait", &running)?["jobs"].items()?[0]["status"],
            st("canceled")
        );
        let next = r.enqueue("sample", J::Null, 0, || Ok(num(7)))?;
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
        r.enqueue("inspect", J::Null, 0, move || {
            ready.send(())?;
            hold.recv()?;
            Ok(J::Null)
        })?;
        started.recv_timeout(Duration::from_secs(5))?;
        let behind = r.enqueue("sample", J::Null, 0, || Ok(J::Null))?;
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
}
