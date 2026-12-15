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

#[cfg(windows)]
use std::os::windows::io::{AsHandle, AsRawHandle, OwnedHandle};

#[cfg(windows)]
type ChildRef = OwnedHandle;
#[cfg(unix)]
type ChildRef = u32;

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
            #[cfg(windows)]
            unsafe {
                win::TerminateProcess(h.as_raw_handle(), 1);
                win::WaitForSingleObject(h.as_raw_handle(), 2000);
            }
            #[cfg(unix)]
            unsafe {
                unix::kill(*h as i32, 9);
            }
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
    #[cfg(windows)]
    {
        check_canceled()?;
        if win::move_new(tmp, path) {
            tmp.clear();
            record_output(path);
            return Ok(());
        }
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

#[cfg(windows)]
fn physical_ram_bytes() -> Option<u64> {
    #[repr(C)]
    #[derive(Default)]
    struct MemoryStatusEx {
        length: u32,
        load: u32,
        total_phys: u64,
        remaining: [u64; 6],
    }
    unsafe extern "system" {
        fn GlobalMemoryStatusEx(status: *mut MemoryStatusEx) -> i32;
    }
    let mut status = MemoryStatusEx {
        length: std::mem::size_of::<MemoryStatusEx>() as u32,
        ..Default::default()
    };
    (unsafe { GlobalMemoryStatusEx(&mut status) } != 0).then_some(status.total_phys)
}

#[cfg(target_os = "macos")]
fn physical_ram_bytes() -> Option<u64> {
    use std::ffi::{c_char, c_void};
    unsafe extern "C" {
        fn sysctlbyname(
            name: *const c_char,
            old: *mut c_void,
            len: *mut usize,
            new: *mut c_void,
            newlen: usize,
        ) -> i32;
    }
    let mut bytes = 0u64;
    let mut len = std::mem::size_of_val(&bytes);
    let rc = unsafe {
        sysctlbyname(
            c"hw.memsize".as_ptr(),
            (&raw mut bytes).cast(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    (rc == 0 && len == std::mem::size_of_val(&bytes)).then_some(bytes)
}

#[cfg(not(any(windows, target_os = "macos")))]
fn physical_ram_bytes() -> Option<u64> {
    std::fs::read_to_string("/proc/meminfo")
        .ok()?
        .lines()
        .find_map(|line| line.strip_prefix("MemTotal:"))?
        .split_whitespace()
        .next()?
        .parse::<u64>()
        .ok()?
        .checked_mul(1024)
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

#[cfg(windows)]
mod win {
    use super::*;
    use std::{
        ffi::c_void,
        mem::{size_of, zeroed},
        ptr::{null, null_mut},
    };
    pub type Handle = *mut c_void;

    // Both paths are siblings. Flags zero forbids replacement and cross-volume copying.
    pub(super) fn move_new(tmp: &Path, path: &Path) -> bool {
        use std::os::windows::ffi::OsStrExt;
        let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
        let from = wide(tmp);
        let to = wide(path);
        if from[..from.len() - 1].contains(&0) || to[..to.len() - 1].contains(&0) {
            return false;
        }
        unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 0) != 0 }
    }

    #[repr(C)]
    struct Limits {
        a: i64,
        b: i64,
        flags: u32,
        min: usize,
        max: usize,
        active: u32,
        aff: usize,
        priority: u32,
        sched: u32,
    }
    #[repr(C)]
    struct Extended {
        basic: Limits,
        io: [u64; 6],
        proc_mem: usize,
        job_mem: usize,
        peak_p: usize,
        peak_j: usize,
    }
    #[repr(C)]
    pub struct Memory {
        pub size: u32,
        pub faults: u32,
        pub peak: usize,
        pub current: usize,
        pub other: [usize; 6],
    }
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct ProcessorInfo {
        mask: usize,
        relationship: u32,
        reserved: [u64; 2],
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn MoveFileExW(source: *const u16, target: *const u16, flags: u32) -> i32;
        pub fn TerminateProcess(p: Handle, code: u32) -> i32;
        pub fn WaitForSingleObject(p: Handle, ms: u32) -> u32;
        fn CreateJobObjectW(sec: Handle, name: *const u16) -> Handle;
        fn SetInformationJobObject(j: Handle, kind: u32, v: *const c_void, len: u32) -> i32;
        fn QueryInformationJobObject(
            j: Handle,
            kind: u32,
            v: *mut c_void,
            len: u32,
            written: *mut u32,
        ) -> i32;
        fn AssignProcessToJobObject(j: Handle, p: Handle) -> i32;
        pub fn GetCurrentProcess() -> Handle;
        fn GetProcessTimes(p: Handle, c: *mut u64, e: *mut u64, k: *mut u64, u: *mut u64) -> i32;
        fn GetCurrentProcessorNumber() -> u32;
        fn GetLogicalProcessorInformation(buffer: *mut ProcessorInfo, size: *mut u32) -> i32;
        fn GetProcessAffinityMask(p: Handle, a: *mut usize, b: *mut usize) -> i32;
        fn SetProcessAffinityMask(p: Handle, mask: usize) -> i32;
        pub fn K32GetProcessMemoryInfo(p: Handle, v: *mut Memory, size: u32) -> i32;
        fn K32EmptyWorkingSet(p: Handle) -> i32;
    }
    #[repr(C)]
    struct CounterValue {
        status: u32,
        value: i64,
    }
    #[repr(C)]
    struct Item {
        name: *const u16,
        value: CounterValue,
    }
    #[link(name = "pdh")]
    unsafe extern "system" {
        fn PdhOpenQueryW(source: *const u16, user: usize, q: *mut Handle) -> u32;
        fn PdhAddEnglishCounterW(q: Handle, path: *const u16, user: usize, c: *mut Handle) -> u32;
        fn PdhCollectQueryData(q: Handle) -> u32;
        fn PdhGetFormattedCounterArrayW(
            c: Handle,
            fmt: u32,
            len: *mut u32,
            items: *mut u32,
            out: *mut Item,
        ) -> u32;
        fn PdhCloseQuery(q: Handle) -> u32;
    }
    pub fn trim_working_set() {
        unsafe {
            K32EmptyWorkingSet(GetCurrentProcess());
        }
    }
    pub fn job_cpu_cap() -> Option<u32> {
        let mut rate = [0u32; 2];
        let ok = unsafe {
            QueryInformationJobObject(
                null_mut(),
                15,
                rate.as_mut_ptr().cast(),
                size_of_val(&rate) as u32,
                null_mut(),
            )
        };
        (ok != 0 && rate[0] & 5 == 5).then_some(rate[1] / 100)
    }
    pub fn init(threads: usize, pin: bool, cpu_pct: Option<usize>, mem_mb: Option<usize>) -> R<()> {
        MEM_BUDGET.store(compute_mem_budget(threads, mem_mb), Ordering::Relaxed);
        unsafe {
            let p = GetCurrentProcess();
            if !pin || threads > 64 {
                if threads == 0 {
                    return fail("invalid CPU affinity");
                }
                CPU_LIMIT.store(threads, Ordering::Relaxed);
            } else {
                let (mut allowed, mut all) = (0, 0);
                if threads == 0 || GetProcessAffinityMask(p, &mut allowed, &mut all) == 0 {
                    return fail("invalid CPU affinity");
                }
                let mut size = 0;
                GetLogicalProcessorInformation(null_mut(), &mut size);
                let mut topology =
                    vec![ProcessorInfo::default(); size as usize / size_of::<ProcessorInfo>()];
                let mut preferred = 0usize;
                if !topology.is_empty()
                    && GetLogicalProcessorInformation(topology.as_mut_ptr(), &mut size) != 0
                {
                    for core in topology.iter().filter(|c| c.relationship == 0) {
                        let available = core.mask & allowed;
                        preferred |= available.isolate_lowest_one();
                    }
                }
                let mut mask = 0usize;
                let start = GetCurrentProcessorNumber();
                for candidates in [preferred, allowed & !preferred] {
                    let mut candidates = candidates.rotate_right(start);
                    while candidates != 0 && (mask.count_ones() as usize) < threads {
                        let bit = candidates.isolate_lowest_one();
                        mask |= bit.rotate_left(start);
                        candidates ^= bit;
                    }
                }
                CPU_LIMIT.store(
                    mask.count_ones() as usize,
                    std::sync::atomic::Ordering::Relaxed,
                );
                if SetProcessAffinityMask(p, mask) == 0 {
                    return Err(std::io::Error::last_os_error().into());
                }
            }
        }
        let cap = effective_cpu_cap(cpu_pct);
        join_job(cap).map_err(Into::into)
    }
    fn join_job(cap: Option<usize>) -> Result<(), String> {
        use std::os::windows::io::FromRawHandle;
        let step = |call: &str| format!("{call}: {}", std::io::Error::last_os_error());
        unsafe {
            let j = CreateJobObjectW(null_mut(), null());
            if j.is_null() {
                return Err(step("CreateJobObjectW"));
            }
            let handle = OwnedHandle::from_raw_handle(j);
            {
                let mut info: Extended = zeroed();
                info.basic.flags = 0x2000;
                if SetInformationJobObject(
                    j,
                    9,
                    (&raw const info).cast(),
                    size_of::<Extended>() as u32,
                ) == 0
                {
                    return Err(step("SetInformationJobObject(limits)"));
                }
            }
            if let Some(pct) = cap {
                let rate = [0x1u32 | 0x4, pct as u32 * 100];
                if SetInformationJobObject(j, 15, rate.as_ptr().cast(), size_of_val(&rate) as u32)
                    == 0
                {
                    return Err(step("SetInformationJobObject(cpu rate)"));
                }
            }
            if AssignProcessToJobObject(j, GetCurrentProcess()) == 0 {
                return Err(step("AssignProcessToJobObject"));
            }
            std::mem::forget(handle);
        }
        Ok(())
    }
    struct Gpu {
        query: Handle,
        counter: Handle,
        prefix: String,
    }
    unsafe impl Send for Gpu {}
    static QUERY: std::sync::OnceLock<Mutex<Option<Gpu>>> = std::sync::OnceLock::new();
    /// Opens the GPU memory counter on the calling thread (1-5 s on a loaded machine).
    pub fn warm_gpu_counter() {
        QUERY.get_or_init(|| {
            let counter = Gpu::open();
            // The first PDH collection can also block. Prime before publishing the query.
            if let Some(gpu) = &counter {
                let _ = gpu.read(&[]);
            }
            Mutex::new(counter)
        });
    }
    /// `None` while the counter is still opening: a sample never waits for it.
    pub fn gpu_sample(children: &[(OwnedHandle, Option<String>)]) -> Option<usize> {
        let Some(query) = QUERY.get() else {
            static OPENING: std::sync::Once = std::sync::Once::new();
            OPENING.call_once(|| {
                let _ = std::thread::Builder::new()
                    .name("gpu-counter".into())
                    .spawn(warm_gpu_counter);
            });
            return None;
        };
        query.lock().unwrap().as_ref()?.read(children)
    }
    impl Gpu {
        fn open() -> Option<Self> {
            unsafe {
                let (mut q, mut c) = (null_mut(), null_mut());
                if PdhOpenQueryW(null(), 0, &mut q) != 0 {
                    return None;
                }
                let s: Vec<u16> = r"\GPU Process Memory(*)\Dedicated Usage"
                    .encode_utf16()
                    .chain([0])
                    .collect();
                if PdhAddEnglishCounterW(q, s.as_ptr(), 0, &mut c) != 0 {
                    PdhCloseQuery(q);
                    return None;
                }
                Some(Self {
                    query: q,
                    counter: c,
                    prefix: format!("pid_{}_", std::process::id()),
                })
            }
        }
        fn read(&self, children: &[(OwnedHandle, Option<String>)]) -> Option<usize> {
            unsafe {
                if PdhCollectQueryData(self.query) != 0 {
                    return None;
                }
                let (mut len, mut count) = (0, 0);
                let rc = PdhGetFormattedCounterArrayW(
                    self.counter,
                    0x400,
                    &mut len,
                    &mut count,
                    null_mut(),
                );
                if rc != 0x800007d2 || len == 0 {
                    return None;
                }
                let mut buf = vec![0u64; (len as usize).div_ceil(8)];
                if PdhGetFormattedCounterArrayW(
                    self.counter,
                    0x400,
                    &mut len,
                    &mut count,
                    buf.as_mut_ptr().cast(),
                ) != 0
                {
                    return None;
                }
                let mut total = 0;
                for i in std::slice::from_raw_parts(buf.as_ptr().cast::<Item>(), count as usize) {
                    if i.name.is_null() {
                        continue;
                    }
                    let mut n = 0;
                    while *i.name.add(n) != 0 {
                        n += 1
                    }
                    let name = String::from_utf16_lossy(std::slice::from_raw_parts(i.name, n));
                    if name.starts_with(&self.prefix)
                        || children
                            .iter()
                            .any(|(_, p)| p.as_ref().is_some_and(|prefix| name.starts_with(prefix)))
                    {
                        if i.value.status > 1 {
                            return None;
                        }
                        total += i.value.value.max(0) as usize
                    }
                }
                Some(total)
            }
        }
    }
    impl Drop for Gpu {
        fn drop(&mut self) {
            unsafe {
                PdhCloseQuery(self.query);
            }
        }
    }
    pub fn process_cpu(h: Handle) -> f64 {
        unsafe {
            let (mut c, mut e, mut k, mut u) = (0, 0, 0, 0);
            GetProcessTimes(h, &mut c, &mut e, &mut k, &mut u);
            (k + u) as f64 / 1e7
        }
    }
    pub fn cpu() -> f64 {
        process_cpu(unsafe { GetCurrentProcess() })
    }
}

#[cfg(unix)]
mod unix {
    use super::*;
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct TimeVal {
        tv_sec: i64,
        #[cfg(target_os = "macos")]
        tv_usec: i32,
        #[cfg(target_os = "macos")]
        _pad: i32,
        #[cfg(not(target_os = "macos"))]
        tv_usec: i64,
    }
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct RUsage {
        ru_utime: TimeVal,
        ru_stime: TimeVal,
        ru_maxrss: isize,
        _rest: [isize; 13],
    }
    unsafe extern "C" {
        pub fn kill(pid: i32, sig: i32) -> i32;
        fn getrusage(who: i32, usage: *mut RUsage) -> i32;
    }
    pub fn trim_working_set() {}
    pub fn job_cpu_cap() -> Option<u32> {
        None
    }
    pub fn init(
        threads: usize,
        _pin: bool,
        _cpu_pct: Option<usize>,
        mem_mb: Option<usize>,
    ) -> R<()> {
        if threads == 0 {
            return fail("invalid CPU affinity");
        }
        MEM_BUDGET.store(compute_mem_budget(threads, mem_mb), Ordering::Relaxed);
        CPU_LIMIT.store(threads, Ordering::Relaxed);
        Ok(())
    }
    fn usage(who: i32) -> RUsage {
        let mut ru = RUsage::default();
        unsafe {
            let _ = getrusage(who, &mut ru);
        }
        ru
    }
    pub fn cpu() -> f64 {
        let s = usage(0); // RUSAGE_SELF
        let c = usage(-1); // RUSAGE_CHILDREN
        let tv = |t: TimeVal| t.tv_sec as f64 + t.tv_usec as f64 * 1e-6;
        tv(s.ru_utime) + tv(s.ru_stime) + tv(c.ru_utime) + tv(c.ru_stime)
    }
    pub fn ram_bytes() -> (usize, usize) {
        let to_bytes = |v: isize| -> usize {
            let n = v.max(0) as usize;
            #[cfg(target_os = "macos")]
            {
                n
            }
            #[cfg(not(target_os = "macos"))]
            {
                n.saturating_mul(1024)
            }
        };
        (to_bytes(usage(0).ru_maxrss), to_bytes(usage(-1).ru_maxrss))
    }
}

#[cfg(unix)]
pub use unix::{init, job_cpu_cap, trim_working_set};
#[cfg(windows)]
pub use win::{init, job_cpu_cap, trim_working_set, warm_gpu_counter};

#[cfg(windows)]
#[derive(Default)]
struct ChildSamples {
    handles: Vec<(OwnedHandle, Option<String>)>,
    cpu_at_join: f64,
}
#[cfg(windows)]
type ChildMeters = Arc<Mutex<ChildSamples>>;
#[cfg(unix)]
type ChildMeters = Arc<Mutex<Vec<u32>>>;

/// One meter's `adjusted` rows, shared with the helper threads `worker_context` starts.
type Adjusted = Arc<Mutex<Vec<J>>>;

thread_local! {static INHERITED:RefCell<Option<(ChildMeters, Adjusted)>>=const{RefCell::new(None)};}
pub struct WorkerContext(Option<Arc<JobContext>>, Option<(ChildMeters, Adjusted)>);
pub fn worker_context() -> WorkerContext {
    WorkerContext(
        context(),
        M.with(|m| {
            m.borrow()
                .as_ref()
                .map(|m| (m.children.clone(), m.adjusted.clone()))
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
    child_ram: usize,
    start: Instant,
    previous: Instant,
    initial: f64,
    last: f64,
    peak: f64,
    peak_window_s: f64,
    ram: usize,
    os_peak: usize,
    gpu: bool,
    gpu_active: bool,
    gpu_peak: GpuPeak,
    cache_events: std::collections::BTreeMap<&'static str, usize>,
    stages: std::collections::BTreeMap<&'static str, f64>,
}
/// What the GPU memory counter told the job meter (`metrics.gpu_dedicated_sample_peak_bytes`).
#[derive(Clone, Copy, PartialEq, Debug)]
#[cfg_attr(not(windows), allow(dead_code))]
enum GpuPeak {
    Unsampled,
    /// sampled only while the job used no GPU
    Idle,
    /// the job used the GPU before the counter gave its first reading: unknown, not 0
    Unread,
    Bytes(usize),
}
impl GpuPeak {
    /// A sample while the job uses the GPU; `read` is None while the counter opens or where it is missing.
    fn active(self, read: Option<usize>) -> Self {
        match (self, read) {
            (Self::Bytes(b), n) => Self::Bytes(n.map_or(b, |n| n.max(b))),
            (_, Some(n)) => Self::Bytes(n),
            (_, None) => Self::Unread,
        }
    }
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
pub fn mark_gpu_active() {
    M.with(|v| {
        if let Some(meter) = v.borrow_mut().as_mut() {
            meter.gpu_active = true;
        }
    });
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
fn current_cpu() -> f64 {
    #[cfg(windows)]
    {
        win::cpu()
    }
    #[cfg(unix)]
    {
        unix::cpu()
    }
}
pub fn begin(full: bool) {
    let t = Instant::now();
    let c = current_cpu();
    M.with(|v| {
        *v.borrow_mut() = Some(Meter {
            queue_wait_s: 0.,
            gpu_wait_s: 0.,
            png_times: None,
            input_warnings: Vec::new(),
            adjusted: Default::default(),
            gpu_cache: None,
            children: Default::default(),
            child_ram: 0,
            start: t,
            previous: t,
            initial: c,
            last: c,
            peak: 0.,
            peak_window_s: 0.,
            ram: 0,
            os_peak: 0,
            gpu: full,
            gpu_active: false,
            gpu_peak: GpuPeak::Unsampled,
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
    #[cfg(unix)]
    let _ = may_use_gpu;
    if let Some(c) = context() {
        let mut children = c.children.lock().unwrap();
        check_canceled()?;
        #[cfg(windows)]
        children.push(child.as_handle().try_clone_to_owned()?);
        #[cfg(unix)]
        children.push(child.id());
    }
    let parent = M
        .with(|v| v.borrow().as_ref().map(|m| m.children.clone()))
        .or_else(|| INHERITED.with(|v| v.borrow().as_ref().map(|i| i.0.clone())));
    if let Some(m) = parent {
        #[cfg(windows)]
        {
            let handle = child.as_handle().try_clone_to_owned()?;
            let mut children = m.lock().unwrap();
            children.cpu_at_join += win::process_cpu(handle.as_raw_handle());
            children
                .handles
                .push((handle, may_use_gpu.then(|| format!("pid_{}_", child.id()))));
        }
        #[cfg(unix)]
        m.lock().unwrap().push(child.id());
        M.with(|v| {
            if let Some(m) = v.borrow_mut().as_mut() {
                sample(m, true);
            }
        });
    }
    Ok(())
}
fn total_cpu(m: &Meter) -> (f64, f64) {
    #[cfg(windows)]
    {
        let children = m.children.lock().unwrap();
        let cpu = children
            .handles
            .iter()
            .map(|(c, _)| win::process_cpu(c.as_raw_handle()))
            .sum::<f64>();
        (win::cpu() + cpu, children.cpu_at_join)
    }
    #[cfg(unix)]
    {
        let _ = m;
        (unix::cpu(), 0.)
    }
}
#[cfg(windows)]
fn force_gpu_sample() -> bool {
    static FORCE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *FORCE.get_or_init(|| {
        std::env::var("FORMFRAME_GPU_SAMPLE")
            .ok()
            .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
    })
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
    record_cpu(m, total_cpu(m), Instant::now());
    #[cfg(windows)]
    {
        unsafe {
            let mut mem: win::Memory = std::mem::zeroed();
            mem.size = std::mem::size_of::<win::Memory>() as u32;
            if win::K32GetProcessMemoryInfo(win::GetCurrentProcess(), &mut mem, mem.size) != 0 {
                m.ram = m.ram.max(mem.current);
                m.os_peak = mem.peak;
                for (c, _) in &m.children.lock().unwrap().handles {
                    if win::K32GetProcessMemoryInfo(c.as_raw_handle(), &mut mem, mem.size) != 0 {
                        m.child_ram = m.child_ram.max(mem.peak)
                    }
                }
            }
        }
        if m.gpu {
            let children = m.children.lock().unwrap();
            let handles = &children.handles;
            if m.gpu_active || force_gpu_sample() || handles.iter().any(|(_, p)| p.is_some()) {
                m.gpu_peak = m.gpu_peak.active(win::gpu_sample(handles));
            } else if m.gpu_peak == GpuPeak::Unsampled {
                m.gpu_peak = GpuPeak::Idle;
            }
        }
    }
    #[cfg(unix)]
    {
        let (self_peak, child_peak) = unix::ram_bytes();
        m.ram = m.ram.max(self_peak);
        m.os_peak = m.os_peak.max(self_peak);
        m.child_ram = m.child_ram.max(child_peak);
        if m.gpu {
            m.gpu_peak = GpuPeak::Idle;
        }
    }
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
    let metrics = end();
    match &previous {
        Some(outer) => add_rows(&mut outer.adjusted.lock().unwrap(), rows),
        None => STAGED.set(rows),
    }
    M.with(|v| *v.borrow_mut() = previous);
    (r, metrics)
}
pub fn end() -> J {
    M.with(|v| {
        let Some(mut m) = v.borrow_mut().take() else {
            return J::Null;
        };
        sample(&mut m, true);
        let (cpu, _) = total_cpu(&m);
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
            ("encoder_peak_bytes", num(m.child_ram)),
            #[cfg(windows)]
            ("cpu_scope", st("process+registered_children")),
            #[cfg(unix)]
            ("cpu_scope", st("process+waited_children")),
            ("cpu_avg_core_pct", J::Num(avg)),
            ("cpu_peak_sample_core_pct", J::Num(m.peak.max(avg))),
            ("cpu_peak_window_s", J::Num(window)),
            ("working_set_sample_peak_bytes", num(m.ram)),
            ("process_lifetime_peak_bytes", num(m.os_peak)),
            ("gpu_dedicated_sample_peak_bytes", m.gpu_peak.reply()),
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

    #[test]
    fn default_cpu_cap_protects_desktop_and_allows_override() {
        assert_eq!(effective_cpu_cap(None), Some(80));
        assert_eq!(effective_cpu_cap(Some(50)), Some(50));
        assert_eq!(effective_cpu_cap(Some(100)), None);
    }
}
