use crate::{R, fail, json::*};
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

use crate::pal::resource::{self, ChildMeters, ChildRef, GpuPeak, physical_ram_bytes};
pub use crate::pal::resource::{job_cpu_cap, trim_working_set, warm_gpu_counter};

#[derive(Default)]
pub struct JobContext {
    cancel: AtomicBool,
    children: Mutex<Vec<ChildRef>>,
    outputs: Mutex<Vec<PathBuf>>,
    pub progress: Mutex<Option<(usize, usize)>>,
}
impl JobContext {
    pub fn canceled(&self) -> bool {
        self.cancel.load(Ordering::Acquire)
    }
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Release);
        for h in self.children.lock().unwrap().iter() {
            resource::terminate(h);
        }
    }
    pub fn finish(&self, canceled: bool) {
        self.children.lock().unwrap().clear();
        for p in self.outputs.lock().unwrap().drain(..).rev() {
            if canceled {
                let _ = std::fs::remove_file(p);
            }
        }
    }
}
thread_local! {static CONTEXT:RefCell<Option<Arc<JobContext>>>=const{RefCell::new(None)};}
pub fn context() -> Option<Arc<JobContext>> {
    CONTEXT.with(|c| c.borrow().clone())
}
pub fn with_context<T>(ctx: Option<Arc<JobContext>>, run: impl FnOnce() -> T) -> T {
    let old = CONTEXT.replace(ctx);
    struct Restore(Option<Arc<JobContext>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            CONTEXT.replace(self.0.take());
        }
    }
    let _restore = Restore(old);
    run()
}
pub fn check_canceled() -> R<()> {
    if CONTEXT.with(|v| v.borrow().as_ref().is_some_and(|c| c.canceled())) {
        return fail("job canceled");
    }
    Ok(())
}
fn record_output(path: &Path) {
    if let Some(c) = context() {
        c.outputs.lock().unwrap().push(path.to_owned());
    }
}
pub fn publish(tmp: &Path, path: &Path) -> R<()> {
    check_canceled()?;
    std::fs::hard_link(tmp, path)?;
    record_output(path);
    Ok(())
}
pub(crate) fn publish_staged(tmp: &mut std::path::PathBuf, path: &Path) -> R<()> {
    check_canceled()?;
    if resource::move_new(tmp, path) {
        tmp.clear();
        record_output(path);
        return Ok(());
    }
    publish(tmp, path)
}
pub fn publish_replace(tmp: &Path, path: &Path) -> R<()> {
    check_canceled()?;
    std::fs::rename(tmp, path)?;
    Ok(())
}
pub fn keep_receipt(files: &[PathBuf], receipt: &Path) {
    if let Some(c) = context() {
        let committed = files
            .iter()
            .map(|p| p.as_path())
            .chain([receipt])
            .collect::<std::collections::BTreeSet<_>>();
        c.outputs
            .lock()
            .unwrap()
            .retain(|p| !committed.contains(p.as_path()));
    }
}
pub fn progress(done: usize, total: usize) {
    if let Some(c) = context() {
        *c.progress.lock().unwrap() = Some((done, total));
    }
}

#[allow(dead_code)]
const DEFAULT_CPU_PCT: usize = 80;
static CPU_LIMIT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(2);
const DEFAULT_MEM_BUDGET: usize = 280_000_000;
static MEM_BUDGET: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(DEFAULT_MEM_BUDGET);

pub fn threads() -> usize {
    CPU_LIMIT.load(std::sync::atomic::Ordering::Relaxed).max(1)
}
pub fn mem_budget_bytes() -> usize {
    MEM_BUDGET.load(std::sync::atomic::Ordering::Relaxed)
}
/// Per-daemon retention budget, independent of per-job working memory.
/// FORMFRAME_CACHE_MB overrides the default quarter of physical RAM.
pub struct CacheBudget {
    pub shared: usize,
    pub gpu_resident: usize,
}
pub fn cache_budget() -> CacheBudget {
    let shared = std::env::var("FORMFRAME_CACHE_MB")
        .ok()
        .and_then(|s| s.trim().parse::<usize>().ok())
        .map_or_else(default_cache_bytes, |mb| mb.saturating_mul(1 << 20));
    // VRAM has its own pressure and device limits in gpu::resident_cache.
    CacheBudget {
        shared,
        gpu_resident: shared,
    }
}
/// One cache's state, reported as `metrics.cache.<name>_{bytes,entries,evictions}` (budgets in `job-list`);
/// `evictions` counts every entry dropped (cap, idle TTL, changed file) since the process started.
pub struct CacheUsage {
    pub bytes: usize,
    pub entries: usize,
    pub evictions: u64,
    pub budget: usize,
}
fn default_cache_bytes() -> usize {
    static BYTES: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *BYTES.get_or_init(|| {
        // Keep the former small-daemon budget if the OS cannot report RAM.
        physical_ram_bytes()
            .filter(|&bytes| bytes > 0)
            .map_or(220_000_000, |bytes| {
                (bytes / 4).min(usize::MAX as u64) as usize
            })
    })
}

pub fn compute_mem_budget(threads: usize, mem_mb: Option<usize>) -> usize {
    match mem_mb {
        Some(mb) => mb.max(256).saturating_mul(1 << 20),
        // Keep room for other jobs and retained assets on small hosts.
        None => threads
            .saturating_mul(128 << 20)
            .min(default_cache_bytes())
            .max(DEFAULT_MEM_BUDGET),
    }
}

#[allow(dead_code)]
pub fn effective_cpu_cap(cpu_pct: Option<usize>) -> Option<usize> {
    Some(cpu_pct.unwrap_or(DEFAULT_CPU_PCT)).filter(|pct| *pct < 100)
}

/// `--cpu-pct` is a Windows job-object rate cap. Other platforms only size the worker pool from it.
const CPU_PCT_NOT_ENFORCED: &str = "--cpu-pct is enforced only on Windows; on this platform it sizes the worker pool but does not cap CPU time. Use --threads to limit parallelism.";
fn cpu_pct_warning(cpu_pct: Option<usize>, windows: bool) -> Option<&'static str> {
    (!windows && cpu_pct.is_some_and(|pct| pct < 100)).then_some(CPU_PCT_NOT_ENFORCED)
}

static LIMIT_WARNING: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
pub fn init(threads: usize, pin: bool, cpu_pct: Option<usize>, mem_mb: Option<usize>) -> R<()> {
    let (count, warning) = resource::init(threads, pin, effective_cpu_cap(cpu_pct))?;
    let warning = warning.or_else(|| cpu_pct_warning(cpu_pct, cfg!(windows)));
    CPU_LIMIT.store(count, Ordering::Relaxed);
    MEM_BUDGET.store(compute_mem_budget(threads, mem_mb), Ordering::Relaxed);
    if let Some(msg) = warning {
        let _ = LIMIT_WARNING.set(msg);
    }
    Ok(())
}

/// One meter's `adjusted` rows, shared with the helper threads `worker_context` starts.
type Adjusted = Arc<Mutex<Vec<J>>>;

/// The parts of a job's meter that its helper threads write to: children, `adjusted` rows, GPU use.
type Shared = (ChildMeters, Adjusted, Arc<AtomicBool>);
thread_local! {static INHERITED:RefCell<Option<Shared>>=const{RefCell::new(None)};}
pub struct WorkerContext(Option<Arc<JobContext>>, Option<Shared>);
pub fn worker_context() -> WorkerContext {
    WorkerContext(
        context(),
        M.with(|m| {
            m.borrow()
                .as_ref()
                .map(|m| (m.children.clone(), m.adjusted.clone(), m.gpu_active.clone()))
        })
        .or_else(|| INHERITED.with(|v| v.borrow().clone())),
    )
}
impl WorkerContext {
    pub fn run<T>(self, f: impl FnOnce() -> T) -> T {
        INHERITED.replace(self.1);
        with_context(self.0, f)
    }
}
// GPU-first by default: `shot` falls back to CPU (reporting `renderer_fallback`) when the probe fails.
static DEFAULT_RENDERER: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(2);
pub fn set_default_renderer(mode: &str) -> R<()> {
    let code = match mode {
        "cpu" => 0,
        "gpu" => 1,
        "auto" => 2,
        _ => return fail("--renderer / FORMFRAME_RENDERER must be cpu, gpu, or auto"),
    };
    DEFAULT_RENDERER.store(code, std::sync::atomic::Ordering::Relaxed);
    Ok(())
}
pub fn default_renderer() -> &'static str {
    match DEFAULT_RENDERER.load(std::sync::atomic::Ordering::Relaxed) {
        0 => "cpu",
        1 => "gpu",
        _ => "auto",
    }
}

/// Time a request spent blocked instead of running; reported apart in `metrics`.
pub enum Wait {
    /// Async pool before a worker took the job, and compute/render/batch slots, all per lane
    /// (`jobs::lane`): a light request counts only the light requests ahead of it.
    Queue,
    /// The GPU lease held by another shot (`FORMFRAME_GPU_WAIT_S` bounds the `auto` wait), and
    /// for a heavy shot the pauses in which it lends the GPU to light requests between frames.
    Gpu,
}
pub fn waited(kind: Wait, d: std::time::Duration) {
    M.with(|v| {
        if let Some(m) = v.borrow_mut().as_mut() {
            *match kind {
                Wait::Queue => &mut m.queue_wait_s,
                Wait::Gpu => &mut m.gpu_wait_s,
            } += d.as_secs_f64();
        }
    });
}
struct Meter {
    queue_wait_s: f64,
    gpu_wait_s: f64,
    png_times: Option<(f64, f64)>,
    input_warnings: Vec<String>,
    adjusted: Adjusted,
    gpu_cache: Option<J>,
    children: ChildMeters,
    peaks: resource::Peaks,
    start: Instant,
    previous: Instant,
    initial: f64,
    last: f64,
    peak: f64,
    peak_window_s: f64,
    gpu: bool,
    gpu_active: Arc<AtomicBool>,
    cache_events: std::collections::BTreeMap<&'static str, usize>,
    stages: std::collections::BTreeMap<&'static str, f64>,
}
impl GpuPeak {
    fn reply(self) -> J {
        match self {
            Self::Unsampled | Self::Unread => J::Null,
            Self::Idle => num(0),
            Self::Bytes(n) => num(n),
        }
    }
}
thread_local! {static M:RefCell<Option<Meter>>=const{RefCell::new(None)};}
/// Adds the time since `since` to `metrics.stages_ms.<stage>` of the job metered on this thread
/// (summed over calls; whole ms; a stage under 1 ms is left out). Nothing on other threads.
pub(crate) fn stage_ms(stage: &'static str, since: Instant) {
    M.with(|v| {
        if let Some(m) = v.borrow_mut().as_mut() {
            *m.stages.entry(stage).or_default() += since.elapsed().as_secs_f64() * 1e3;
        }
    });
}
/// Per-request counts include operations too brief to appear in stages_ms.
pub fn cache_event(name: &'static str) {
    M.with(|v| {
        if let Some(m) = v.borrow_mut().as_mut() {
            *m.cache_events.entry(name).or_default() += 1;
        }
    });
}
/// The job uses the GPU. Recorded from its own thread and, like `adjusted`, from its helper threads.
pub fn mark_gpu_active() {
    let flag = M
        .with(|v| v.borrow().as_ref().map(|m| m.gpu_active.clone()))
        .or_else(|| INHERITED.with(|v| v.borrow().as_ref().map(|i| i.2.clone())));
    if let Some(flag) = flag {
        flag.store(true, Ordering::Relaxed);
    }
}
pub fn png_times(write_worker_s: f64, publish_s: f64) {
    M.with(|v| {
        if let Some(meter) = v.borrow_mut().as_mut() {
            meter.png_times = Some((write_worker_s, publish_s));
        }
    });
}
/// Advice about the job's own input: a value that parses but likely means something else.
/// Listed once in metrics.warnings.
pub fn input_warning(msg: String) {
    M.with(|v| {
        if let Some(meter) = v.borrow_mut().as_mut()
            && !meter.input_warnings.contains(&msg)
        {
            meter.input_warnings.push(msg);
        }
    });
}
/// One change the engine made to what the request asked: `field` is the dotted request path,
/// `got` what the request said, `used` what ran, `why` a fixed snake_case code. Kept once per
/// (field, why) in the current job and returned as the response's top-level `adjusted` array. Recorded from the
/// job's own thread and from helper threads started through `worker_context().run`; dropped on a
/// thread with neither (the `formframe-gpu` worker, threads spawned without a `WorkerContext`).
pub fn adjusted(field: &str, got: J, used: J, why: &str) {
    let rows = M
        .with(|v| v.borrow().as_ref().map(|m| m.adjusted.clone()))
        .or_else(|| INHERITED.with(|v| v.borrow().as_ref().map(|i| i.1.clone())));
    if let Some(rows) = rows {
        let row = obj([
            ("field", st(field)),
            ("got", got),
            ("used", used),
            ("why", st(why)),
        ]);
        add_rows(&mut rows.lock().unwrap(), [row]);
    }
}
fn add_rows(rows: &mut Vec<J>, new: impl IntoIterator<Item = J>) {
    for row in new {
        if !rows
            .iter()
            .any(|r| r["field"] == row["field"] && r["why"] == row["why"])
        {
            rows.push(row);
        }
    }
}
// Rows of the last `stage` that ended on this thread with no meter around it (a batch step thread,
// an async job worker); overwritten by the next such stage.
thread_local! {static STAGED:RefCell<Vec<J>>=const{RefCell::new(Vec::new())};}
/// Drains the `adjusted` rows of the current meter, which keeps recording; on a thread without one,
/// the rows of the last `stage` that ended here, so a caller reads a stage's rows after it returns.
pub fn take_adjusted() -> Vec<J> {
    M.with(|v| {
        v.borrow()
            .as_ref()
            .map(|m| std::mem::take(&mut *m.adjusted.lock().unwrap()))
    })
    .unwrap_or_else(|| STAGED.take())
}
/// `metrics.gpu_cache`: the process-wide shader and resident-asset counters after this job.
pub fn set_gpu_cache(counters: J) {
    M.with(|v| {
        if let Some(meter) = v.borrow_mut().as_mut() {
            meter.gpu_cache = Some(counters);
        }
    });
}
/// Set by `server::serve`: the process is the daemon, whose stderr is its JSONL log.
pub(crate) static SERVING: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
/// Only the daemon logs request metrics to stderr.
pub(crate) fn log_line(v: &J) {
    if SERVING.load(std::sync::atomic::Ordering::Relaxed) {
        eprintln!("{}", v.dump());
    }
}

pub fn begin(full: bool) {
    begin_with_warning(full, LIMIT_WARNING.get().copied());
}
fn begin_with_warning(full: bool, warning: Option<&str>) {
    let t = Instant::now();
    let c = resource::current_cpu();
    M.with(|v| {
        *v.borrow_mut() = Some(Meter {
            queue_wait_s: 0.,
            gpu_wait_s: 0.,
            png_times: None,
            input_warnings: warning.into_iter().map(str::to_owned).collect(),
            adjusted: Default::default(),
            gpu_cache: None,
            children: Default::default(),
            peaks: Default::default(),
            start: t,
            previous: t,
            initial: c,
            last: c,
            peak: 0.,
            peak_window_s: 0.,
            gpu: full,
            gpu_active: Default::default(),
            cache_events: Default::default(),
            stages: Default::default(),
        })
    });
    sample_meter()
}
pub fn encoder(child: &std::process::Child) -> R<()> {
    track_child(child, true)
}

pub(crate) fn track_child(child: &std::process::Child, may_use_gpu: bool) -> R<()> {
    if let Some(c) = context() {
        let mut children = c.children.lock().unwrap();
        check_canceled()?;
        children.push(resource::child_ref(child)?);
    }
    let parent = M
        .with(|v| v.borrow().as_ref().map(|m| m.children.clone()))
        .or_else(|| INHERITED.with(|v| v.borrow().as_ref().map(|i| i.0.clone())));
    if let Some(m) = parent {
        resource::register(&m, child, may_use_gpu)?;
        M.with(|v| {
            if let Some(m) = v.borrow_mut().as_mut() {
                sample(m, true);
            }
        });
    }
    Ok(())
}
fn record_cpu(m: &mut Meter, (cpu, at_join): (f64, f64), t: Instant) {
    let dt = t.duration_since(m.previous).as_secs_f64();
    // Forced memory samples at child registration and shutdown can be closer than
    // one Windows CPU accounting tick. Keep those deltas in the next CPU window.
    if dt >= 0.1 {
        // Only the first window can contain all work done before registration.
        // Later windows measure increments since each child joined the meter.
        let observed = cpu - at_join;
        let c = if m.previous == m.start { cpu } else { observed };
        let rate = (c - m.last) * 100. / dt;
        if rate > m.peak {
            m.peak = rate;
            m.peak_window_s = dt;
        }
        m.previous = t;
        m.last = observed;
    }
}
fn sample(m: &mut Meter, last: bool) {
    if !last && m.previous.elapsed().as_secs_f64() < 0.1 {
        return;
    }
    record_cpu(m, resource::total_cpu(&m.children), Instant::now());
    let gpu_active = m.gpu_active.load(Ordering::Relaxed);
    resource::sample(&mut m.peaks, &m.children, m.gpu, gpu_active);
}
pub fn tick() -> R<()> {
    check_canceled()?;
    sample_meter();
    Ok(())
}
fn sample_meter() {
    M.with(|v| {
        if let Some(m) = v.borrow_mut().as_mut() {
            sample(m, false)
        }
    })
}
pub fn stage<T>(run: impl FnOnce() -> R<T>) -> (R<T>, J) {
    let previous = M.with(|v| v.borrow_mut().take());
    begin(true);
    let r = run();
    let rows = take_adjusted();
    let used_gpu = M.with(|v| {
        let meter = v.borrow();
        meter
            .as_ref()
            .is_some_and(|m| m.gpu_active.load(Ordering::Relaxed))
    });
    let metrics = end();
    match &previous {
        Some(outer) => add_rows(&mut outer.adjusted.lock().unwrap(), rows),
        None => STAGED.set(rows),
    }
    M.with(|v| *v.borrow_mut() = previous);
    // the request around the stage used the GPU too: a batch must not report 0 for its steps
    if used_gpu {
        mark_gpu_active();
    }
    (r, metrics)
}
pub fn end() -> J {
    M.with(|v| {
        let Some(mut m) = v.borrow_mut().take() else {
            return J::Null;
        };
        sample(&mut m, true);
        let (cpu, _) = resource::total_cpu(&m.children);
        let dt = m.start.elapsed().as_secs_f64();
        let avg = (cpu - m.initial) * 100. / dt.max(1e-6);
        let window = if m.peak > avg { m.peak_window_s } else { dt };
        // CPU, RAM and GPU are the numbers below (GPU null: no counter), not threshold lines
        let warnings = m.input_warnings.iter().map(|w| st(w));
        let mut metrics = obj([
            ("wall_s", J::Num(dt)),
            // slot and GPU waits fall inside wall_s; an async job's pool wait comes before it
            ("queue_wait_s", J::Num(m.queue_wait_s)),
            ("gpu_wait_s", J::Num(m.gpu_wait_s)),
            ("server_pid", num(std::process::id() as usize)),
            ("encoder_peak_bytes", num(m.peaks.child_ram)),
            ("cpu_scope", st(resource::CPU_SCOPE)),
            ("cpu_avg_core_pct", J::Num(avg)),
            ("cpu_peak_sample_core_pct", J::Num(m.peak.max(avg))),
            ("cpu_peak_window_s", J::Num(window)),
            ("working_set_sample_peak_bytes", num(m.peaks.ram)),
            ("process_lifetime_peak_bytes", num(m.peaks.os_peak)),
            ("gpu_dedicated_sample_peak_bytes", m.peaks.gpu_peak.reply()),
            ("warnings", arr(warnings)),
        ]);
        if let Some((write, publish)) = m.png_times {
            metrics["png_encode_write_worker_s"] = J::Num(write);
            metrics["png_publish_s"] = J::Num(publish);
        }
        if let Some(counters) = m.gpu_cache {
            metrics["gpu_cache"] = counters;
        }
        if !m.cache_events.is_empty() {
            metrics["cache_events"] = J::Obj(
                m.cache_events
                    .into_iter()
                    .map(|(name, n)| (name.to_owned(), J::Num(n as f64)))
                    .collect(),
            );
        }
        let stages: std::collections::BTreeMap<String, J> = m
            .stages
            .iter()
            .filter(|&(_, &ms)| ms >= 1.)
            .map(|(&name, ms)| (name.to_owned(), J::Num(ms.round())))
            .collect();
        if !stages.is_empty() {
            metrics["stages_ms"] = J::Obj(stages);
        }
        metrics
    })
}

pub fn child_output(cmd: &mut std::process::Command) -> R<std::process::Output> {
    use std::process::Stdio;
    check_canceled()?;
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    if let Err(e) = encoder(&child) {
        let _ = child.kill();
        let _ = child.wait();
        return Err(e);
    }
    Ok(child.wait_with_output()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_job_access_denied_reaches_request_warnings() {
        let warning = resource::assignment_failure(std::io::Error::from_raw_os_error(5)).unwrap();
        assert!(warning.unwrap().contains("os error 5"));
        begin_with_warning(false, warning);
        input_warning("other".into());
        assert_eq!(end()["warnings"], arr([st(warning.unwrap()), st("other")]));
        assert!(resource::assignment_failure(std::io::Error::from_raw_os_error(6)).is_err());
    }
    #[test]
    fn forced_samples_accumulate_until_a_full_cpu_window() {
        use std::time::Duration;
        begin(false);
        let mut m = M.with(|v| v.borrow_mut().take().unwrap());
        let start = m.start;
        let initial = m.initial;
        record_cpu(
            &mut m,
            (initial + 0.015625, 0.),
            start + Duration::from_millis(11),
        );
        assert_eq!(m.previous, start);
        record_cpu(
            &mut m,
            (initial + 0.09375, 0.),
            start + Duration::from_millis(100),
        );
        assert!((m.peak - 93.75).abs() < 1e-6);
        assert_eq!(m.peak_window_s, 0.1);
    }

    #[test]
    fn cpu_before_child_registration_does_not_jump_into_a_later_sample() {
        use std::time::Duration;
        begin(false);
        let mut m = M.with(|v| v.borrow_mut().take().unwrap());
        let start = m.start;
        let initial = m.initial;
        record_cpu(&mut m, (initial, 0.), start + Duration::from_millis(250));
        record_cpu(
            &mut m,
            (initial + 0.35, 0.35),
            start + Duration::from_millis(350),
        );
        assert!(m.peak < 1e-6);
        record_cpu(
            &mut m,
            (initial + 0.65, 0.35),
            start + Duration::from_millis(650),
        );
        assert!((m.peak - 100.).abs() < 1e-6);
    }

    #[test]
    fn renderer_defaults_to_auto() {
        assert_eq!(
            crate::gpu::parse_renderer_mode(default_renderer()).unwrap(),
            crate::gpu::RendererMode::Auto
        );
    }

    #[test]
    fn default_cache_uses_one_quarter_of_physical_ram() {
        let ram = physical_ram_bytes().expect("physical RAM");
        assert!(ram > 0);
        assert_eq!(
            default_cache_bytes() as u64,
            (ram / 4).min(usize::MAX as u64)
        );
    }

    #[test]
    fn memory_budget_scales_with_threads_and_override() {
        assert_eq!(compute_mem_budget(1, None), DEFAULT_MEM_BUDGET);
        assert_eq!(compute_mem_budget(2, None), DEFAULT_MEM_BUDGET);
        let auto = compute_mem_budget(128, None);
        assert!(auto <= default_cache_bytes().max(DEFAULT_MEM_BUDGET));
        assert!(auto >= compute_mem_budget(48, None));
        assert_eq!(compute_mem_budget(2, Some(2048)), 2048 << 20);
        assert_eq!(compute_mem_budget(8, Some(256)), 256 << 20);
    }

    #[test]
    fn adjusted_rows_reach_the_job_from_helper_threads_and_from_a_finished_stage() {
        let fields = |rows: Vec<J>| {
            rows.iter()
                .map(|r| r["field"].s().unwrap().to_owned())
                .collect::<Vec<_>>()
        };
        begin(false);
        adjusted("a", J::Null, num(1), "x");
        let ctx = worker_context();
        std::thread::spawn(move || {
            ctx.run(|| {
                adjusted("b", num(2), num(3), "y");
                adjusted("b", num(4), num(5), "y");
            })
        })
        .join()
        .unwrap();
        assert_eq!(fields(take_adjusted()), ["a", "b"]);
        // the meter keeps recording after a take
        adjusted("c", J::Null, J::Null, "z");
        assert_eq!(fields(take_adjusted()), ["c"]);
        end();
        // a step thread reads its stage's rows after the stage returns
        std::thread::spawn(move || {
            let (r, _) = stage(|| {
                adjusted("s", J::Null, J::Null, "w");
                Ok(())
            });
            r.unwrap();
            assert_eq!(fields(take_adjusted()), ["s"]);
            assert!(take_adjusted().is_empty());
        })
        .join()
        .unwrap();
    }

    #[test]
    fn stages_sum_per_name_and_leave_out_those_under_one_ms() {
        let ago = |ms: u64| Instant::now() - std::time::Duration::from_millis(ms);
        begin(false);
        stage_ms("model_load", ago(4));
        stage_ms("model_load", ago(3));
        stage_ms("bind", Instant::now());
        let metrics = end();
        let load = metrics["stages_ms"]["model_load"].f().unwrap();
        assert!((7.0..50.0).contains(&load), "{}", metrics.dump());
        assert_eq!(metrics["stages_ms"]["bind"], J::Null);
        // no meter: nothing is kept
        stage_ms("model_load", ago(5));
        begin(false);
        assert_eq!(end()["stages_ms"], J::Null);
    }

    #[test]
    fn gpu_peak_is_null_until_the_counter_reads_while_the_job_uses_the_gpu() {
        use GpuPeak::*;
        assert_eq!(Unsampled.reply(), J::Null);
        assert_eq!(Idle.reply(), num(0));
        // the GPU was used while the counter opened: unknown, not the idle 0
        assert_eq!(Idle.active(None).reply(), J::Null);
        assert_eq!(Idle.active(None).active(Some(5)).reply(), num(5));
        assert_eq!(Bytes(7).active(Some(5)).active(None).reply(), num(7));
        assert_eq!(Bytes(0).active(None).reply(), num(0));
    }

    /// macOS and Linux have no counter: 0 says the job used no GPU, null that the value is unknown.
    #[cfg(unix)]
    #[test]
    fn gpu_peak_without_a_counter_is_null_once_the_job_uses_the_gpu() {
        let mut peaks = resource::Peaks::default();
        let children = ChildMeters::default();
        for (gpu, active, want) in [
            (false, false, J::Null),
            (true, false, num(0)),
            (true, true, J::Null),
            // a later idle sample does not turn unknown back into 0
            (true, false, J::Null),
        ] {
            resource::sample(&mut peaks, &children, gpu, active);
            assert_eq!(peaks.gpu_peak.reply(), want, "gpu {gpu}, active {active}");
        }
    }

    /// A batch runs its steps as stages, some on step threads. Its own reply is unknown when one of
    /// them used the GPU and 0 when none did.
    #[cfg(unix)]
    #[test]
    fn a_stage_that_uses_the_gpu_leaves_the_request_around_it_unmeasured() {
        let step = |gpu: bool| {
            let (r, metrics) = stage(|| {
                if gpu {
                    mark_gpu_active();
                }
                Ok(())
            });
            r.unwrap();
            metrics["gpu_dedicated_sample_peak_bytes"].clone()
        };
        for on_a_thread in [false, true] {
            for (gpu, want) in [(false, num(0)), (true, J::Null)] {
                begin(true);
                if on_a_thread {
                    let ctx = worker_context();
                    std::thread::scope(|s| {
                        let reply = s.spawn(move || ctx.run(|| step(gpu))).join().unwrap();
                        assert_eq!(reply, want);
                    });
                } else {
                    assert_eq!(step(gpu), want);
                }
                // a later step without the GPU does not turn unknown back into 0
                assert_eq!(step(false), num(0));
                let reply = end()["gpu_dedicated_sample_peak_bytes"].clone();
                assert_eq!(reply, want, "gpu {gpu}, thread {on_a_thread}");
            }
        }
    }

    #[test]
    fn default_cpu_cap_protects_desktop_and_allows_override() {
        assert_eq!(effective_cpu_cap(None), Some(80));
        assert_eq!(effective_cpu_cap(Some(50)), Some(50));
        assert_eq!(effective_cpu_cap(Some(100)), None);
    }

    #[test]
    fn cpu_pct_warns_only_where_it_is_not_enforced() {
        assert_eq!(cpu_pct_warning(Some(80), false), Some(CPU_PCT_NOT_ENFORCED));
        // no explicit request, no cap requested, or Windows: nothing to warn about
        assert_eq!(cpu_pct_warning(None, false), None);
        assert_eq!(cpu_pct_warning(Some(100), false), None);
        assert_eq!(cpu_pct_warning(Some(80), true), None);
    }
}
