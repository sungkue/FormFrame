use super::*;
use crate::jobs::{Lane, PerLane};
#[cfg(any(unix, test))]
use std::fs;
#[cfg(windows)]
use std::{
    ffi::c_void,
    fs::{File, OpenOptions},
    os::windows::io::{AsRawHandle, FromRawHandle},
};
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex},
    time::SystemTime,
};
#[cfg(windows)]
const PIPE: &str = r"\\.\pipe\formframe-v1";
#[cfg(windows)]
#[repr(C)]
struct Security {
    length: u32,
    descriptor: *mut c_void,
    inherit: i32,
}
#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateNamedPipeW(
        name: *const u16,
        open: u32,
        mode: u32,
        count: u32,
        out: u32,
        input: u32,
        timeout: u32,
        sec: *mut Security,
    ) -> *mut c_void;
    fn ConnectNamedPipe(pipe: *mut c_void, ov: *mut c_void) -> i32;
    fn WaitNamedPipeW(name: *const u16, ms: u32) -> i32;
    fn LocalFree(p: *mut c_void) -> *mut c_void;
}
#[cfg(windows)]
#[link(name = "advapi32")]
unsafe extern "system" {
    fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
        s: *const u16,
        version: u32,
        out: *mut *mut c_void,
        len: *mut u32,
    ) -> i32;
}
/// Compatible clients share one endpoint; another edition, version or schema gets its own.
fn endpoint_id(name: Option<&str>, namespace: &str, identity: u64) -> R<String> {
    // Only test harnesses get private engines. Legacy pipe names are aliases.
    Ok(match namespace {
        "pipes" => format!("test-{}", name.ok_or("test pipe required")?),
        id if id.len() == 32 && id.bytes().all(|c| c.is_ascii_hexdigit()) => format!("test.{id}"),
        _ => format!("shared-{identity:016x}"),
    })
}
pub fn pipe_name(name: Option<&str>) -> R<String> {
    if let Some(name) = name
        && (name.is_empty()
            || name.len() > 48
            || !name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_')))
    {
        return fail("pipe name must be 1..=48 ASCII letters, digits, - or _");
    }
    let namespace = std::env::var("FORMFRAME_TEST_NAMESPACE").unwrap_or_default();
    let id = endpoint_id(name, &namespace, identity())?;
    #[cfg(windows)]
    return Ok(format!("{PIPE}.{id}"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, MetadataExt};
        unsafe extern "C" {
            fn geteuid() -> u32;
        }
        let uid = unsafe { geteuid() };
        let dir = PathBuf::from(format!("/tmp/ff-{uid}"));
        if let Err(e) = fs::DirBuilder::new().mode(0o700).create(&dir)
            && e.kind() != std::io::ErrorKind::AlreadyExists
        {
            return Err(e.into());
        }
        let meta = dir.symlink_metadata()?;
        if !meta.is_dir() || meta.uid() != uid || meta.mode() & 0o077 != 0 {
            return fail("unsafe FormFrame socket directory");
        }
        Ok(dir
            .join(format!("{id}.sock"))
            .to_string_lossy()
            .into_owned())
    }
}

fn lock_file(name: &str, kind: &str) -> R<std::fs::File> {
    #[cfg(windows)]
    let path = std::env::temp_dir().join(format!("formframe{}.{}", &name[PIPE.len()..], kind));
    #[cfg(unix)]
    let path = Path::new(name).with_extension(kind);
    Ok(std::fs::File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)?)
}

#[cfg(windows)]
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
#[cfg(windows)]
fn pipe(name: &str, first: bool) -> R<File> {
    unsafe {
        let mut descriptor = std::ptr::null_mut();
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            wide("D:P(A;;GA;;;OW)").as_ptr(),
            1,
            &mut descriptor,
            std::ptr::null_mut(),
        ) == 0
        {
            return Err(std::io::Error::last_os_error().into());
        }
        let mut sec = Security {
            length: std::mem::size_of::<Security>() as u32,
            descriptor,
            inherit: 0,
        };
        let h = CreateNamedPipeW(
            wide(name).as_ptr(),
            3 | if first { 0x80000 } else { 0 },
            8,
            255,
            65536,
            65536,
            10000,
            &mut sec,
        );
        let err = std::io::Error::last_os_error();
        LocalFree(descriptor);
        if h as isize == -1 {
            return Err(format!("local motion pipe: {err}").into());
        }
        Ok(File::from_raw_handle(h))
    }
}
pub(crate) const MAX_IPC_BYTES: usize = 8 << 20;

fn read_frame<T: Read>(f: &mut T) -> R<J> {
    let mut header = [0; 4];
    f.read_exact(&mut header)?;
    let n = u32::from_le_bytes(header) as usize;
    if n > MAX_IPC_BYTES {
        return fail("IPC frame exceeds 8 MiB");
    }
    let mut b = vec![0; n];
    f.read_exact(&mut b)?;
    parse(&b)
}
fn write_frame<T: Write>(f: &mut T, j: &J) -> R<()> {
    let s = j.dump();
    if s.len() > MAX_IPC_BYTES {
        return fail("IPC response exceeds 8 MiB");
    }
    f.write_all(&(s.len() as u32).to_le_bytes())?;
    f.write_all(s.as_bytes())?;
    Ok(())
}
#[cfg(windows)]
fn connect(name: &str) -> R<Option<File>> {
    for retry in 0..=64 {
        match OpenOptions::new().read(true).write(true).open(name) {
            Ok(f) => return Ok(Some(f)),
            Err(e) if e.raw_os_error() == Some(2) => return Ok(None),
            Err(e) if e.raw_os_error() == Some(5) && retry < 16 => {
                std::thread::sleep(std::time::Duration::from_millis(
                    crate::contract_types::backoff_ms(retry),
                ));
            }
            Err(e) if e.raw_os_error() == Some(231) => {
                if unsafe { WaitNamedPipeW(wide(name).as_ptr(), 30000) } == 0 {
                    return fail("worker pipe busy or offline");
                }
            }
            Err(e) => return Err(e.into()),
        }
    }
    fail("worker pipe busy")
}
#[cfg(unix)]
fn connect(name: &str) -> R<Option<std::os::unix::net::UnixStream>> {
    use std::io::ErrorKind;
    loop {
        match std::os::unix::net::UnixStream::connect(name) {
            Ok(s) => return Ok(Some(s)),
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::ConnectionRefused) => {
                return Ok(None);
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.into()),
        }
    }
}

// Do not silently run a Pro or different-schema job on an incompatible engine.
fn schema_fingerprint() -> u64 {
    // Additive fields can change while the public schema major stays the same.
    // A client must not silently dispatch new fields to an older resident engine.
    static ID: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *ID.get_or_init(|| {
        crate::contract_types::fnv1a64(include_bytes!(concat!(env!("OUT_DIR"), "/job.schema.json")))
    })
}

fn identity() -> u64 {
    crate::contract_types::fnv1a64(
        concat!(
            env!("CARGO_PKG_VERSION"),
            "/",
            env!("FORMFRAME_SCHEMA_VERSION")
        )
        .as_bytes(),
    ) ^ schema_fingerprint()
        ^ crate::ext::current().map_or(0, |r| r.op_identity())
}

fn read_request(f: &mut impl Read) -> R<J> {
    let mut header = [0; 8];
    f.read_exact(&mut header)?;
    let job = read_frame(f)?;
    if u64::from_le_bytes(header) != identity() {
        return fail(
            "incompatible FormFrame daemon version, schema or edition; restart it after active jobs finish",
        );
    }
    Ok(job)
}

pub fn request(j: &J, opts: crate::autostart::LaunchOptions<'_>) -> R<J> {
    // An already-running daemon may still advertise a retired module.
    crate::ext::check_community_pro_request(j)?;
    let name = pipe_name(opts.pipe)?;
    let mut conn = if let Some(conn) = connect(&name)? {
        conn
    } else {
        // Serialize cold starts only. Recheck after waiting and release before sending work.
        let startup = lock_file(&name, "startup")?;
        startup.lock()?;
        if let Some(conn) = connect(&name)? {
            conn
        } else {
            crate::autostart::launch(opts)?;
            connect(&name)?.ok_or("daemon startup failed; inspect formframe-server.jsonl")?
        }
    };
    conn.write_all(&identity().to_le_bytes())?;
    write_frame(&mut conn, j)?;
    read_frame(&mut conn)
}
/// Only the requesting client waits. Other clients may still have work in flight.
pub fn wait_for(id: &str, opts: crate::autostart::LaunchOptions<'_>) -> R<()> {
    let wait = obj([("op", st("job-wait")), ("job_id", st(id))]);
    let reply = request(&wait, opts)?;
    if let Ok(error) = reply["error"].s() {
        // A finished record can leave the history before a long stream reaches EOF.
        let same_daemon = reply["metrics"]["server_pid"]
            .u()
            .is_ok_and(|pid| id.starts_with(&format!("j-{pid:x}-")));
        if !same_daemon || error != format!("unknown job {id}") {
            return fail(error);
        }
    }
    Ok(())
}

pub fn print_response(j: &J, mut res: J) -> R<()> {
    // Advise at the CLI boundary, even when an older daemon handled the job.
    // Leave persisted results, job inputs and individual batch steps untouched.
    if res["error"] == J::Null && matches!(res["result"], J::Obj(_)) {
        crate::recommend::pro::attach(j, &mut res);
    }
    if std::env::args().any(|a| a == "--human") {
        eprintln!(
            "{} · {} · {:.3} s · {:.1} MB",
            j["op"].s().unwrap_or("request"),
            if res["error"] == J::Null {
                "완료"
            } else {
                "실패"
            },
            res["metrics"]["wall_s"].f().unwrap_or(0.),
            res["metrics"]["process_lifetime_peak_bytes"]
                .f()
                .unwrap_or(0.)
                / 1e6
        );
    }
    println!("{}", res.reply_text());
    if res["error"] != J::Null {
        std::process::exit(1);
    }
    Ok(())
}
/// Numbers for a file read back by another op (`events_out`): every number parses back to its own
/// value (1500000.125, 11/30 as 0.36666666666666664), except a non-integer that is exactly an f32
/// and that 10 significant digits do not hold, which prints as that f32's shortest form
/// (2.2199999690055847 -> 2.22); -0 prints as 0. Replies print with `J::reply_text`.
pub(crate) fn shaped(j: &J) -> J {
    match j {
        J::Num(x) if *x == 0. => J::Num(0.),
        J::Num(x)
            if x.fract() != 0.
                && (*x as f32) as f64 == *x
                && format!("{x:.9e}").parse::<f64>().ok() != Some(*x) =>
        {
            J::Num((*x as f32).to_string().parse().unwrap_or(*x))
        }
        J::Arr(a) => J::Arr(a.iter().map(shaped).collect()),
        J::Obj(o) => J::Obj(o.iter().map(|(k, v)| (k.clone(), shaped(v))).collect()),
        other => other.clone(),
    }
}
struct CacheEntry {
    path: PathBuf,
    digest: String,
    raw_bin: Option<std::ops::Range<usize>>,
    modified: SystemTime,
    len: u64,
    last_used: std::time::Instant,
    model: crate::retention::Ticket<Arc<model::Model>>,
}
/// Local source validation index. The shared pool owns the parsed models.
struct Cache {
    entries: Mutex<std::collections::VecDeque<CacheEntry>>,
    loading: Mutex<std::collections::HashMap<PathBuf, std::sync::Weak<Mutex<()>>>>,
    events: Mutex<std::collections::BTreeMap<&'static str, u64>>,
}
impl Cache {
    fn new() -> Self {
        Self {
            entries: Default::default(),
            loading: Default::default(),
            events: Default::default(),
        }
    }

    /// The cached model of canonical `p` when the file and its external buffers are unchanged;
    /// a hit becomes the most recently used entry.
    fn hit(&self, p: &Path, modified: SystemTime, len: u64) -> Option<Arc<model::Model>> {
        let (model, digest, raw_bin) = {
            let entries = self.entries.lock().unwrap();
            let entry = entries
                .iter()
                .find(|e| e.path == p && e.modified == modified && e.len == len)?;
            (
                entry.model.peek()?.as_ref().clone(),
                entry.digest.clone(),
                entry.raw_bin.clone(),
            )
        };
        let unchanged = if let Some(raw) = raw_bin {
            raw.end as u64 == len && model.matches_glb(p, raw, &digest).ok()?
        } else if model.deps.is_empty() {
            model::Model::digest_sources(p, &J::Null).ok()? == digest
        } else {
            // Re-resolve external URIs outside the LRU lock, including replaced symlinks.
            model::Model::source_digest(p).ok()? == digest
        };
        if !unchanged {
            return None;
        }
        let mut entries = self.entries.lock().unwrap();
        let i = entries.iter().position(|e| {
            e.model
                .peek()
                .is_some_and(|v| Arc::ptr_eq(v.as_ref(), &model))
        })?;
        let mut entry = entries.remove(i)?;
        entry.model.touch();
        entry.last_used = std::time::Instant::now();
        entries.push_back(entry);
        self.event("model_hit");
        Some(model)
    }

    fn peek(&self, p: &Path) -> Option<(Arc<model::Model>, u64)> {
        let p = p.canonicalize().ok()?;
        let meta = p.metadata().ok()?;
        self.hit(&p, meta.modified().ok()?, meta.len())
            .map(|m| (m, meta.len()))
    }

    fn get(&self, p: &Path) -> R<Arc<model::Model>> {
        self.get_with(p, |p| model::Model::load_cached(p, true))
    }

    fn get_with(
        &self,
        p: &Path,
        load: impl FnOnce(&Path) -> R<model::CachedModel>,
    ) -> R<Arc<model::Model>> {
        let p = p
            .canonicalize()
            .map_err(|e| format!("cannot open {}: {e}", p.display()))?;
        let meta = p.metadata()?;
        let time = meta.modified()?;
        if let Some(model) = self.hit(&p, time, meta.len()) {
            return Ok(model);
        }
        // Only misses on this path wait. Never hold the shared map during I/O.
        let gate = {
            let mut loading = self.loading.lock().unwrap();
            loading.retain(|_, weak| weak.strong_count() > 0);
            let slot = loading.entry(p.clone()).or_default();
            slot.upgrade().unwrap_or_else(|| {
                let lock = Arc::new(Mutex::new(()));
                *slot = Arc::downgrade(&lock);
                lock
            })
        };
        let _loading = match gate.try_lock() {
            Ok(guard) => guard,
            Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => {
                let start = std::time::Instant::now();
                self.event("model_wait");
                let guard = gate.lock().unwrap_or_else(|e| e.into_inner());
                system::stage_ms("model_wait", start);
                guard
            }
        };
        system::check_canceled()?;
        let meta = p.metadata()?;
        let time = meta.modified()?;
        if let Some(model) = self.hit(&p, time, meta.len()) {
            return Ok(model);
        }
        let start = std::time::Instant::now();
        self.event("model_load");
        let (model, digest, raw_bin) = load(&p)?;
        system::check_canceled()?;
        if let Some(raw) = &raw_bin {
            let current = p.metadata()?;
            if current.len() != raw.end as u64 || current.modified()? != time {
                return fail("model changed while loading");
            }
        }
        let model = Arc::new(model);
        system::stage_ms("model_load", start);
        let size = model
            .footprint()
            .saturating_add(size_of::<CacheEntry>() + p.as_os_str().len() + digest.len());
        let mut entries = self.entries.lock().unwrap();
        if let Some(i) = entries.iter().position(|e| e.path == p) {
            entries.remove(i);
            self.event("model_evict_changed");
        }
        if let Some(ticket) = crate::retention::Ticket::new(model.clone(), size, start.elapsed()) {
            crate::model::register_motion_source(&model);
            entries.push_back(CacheEntry {
                path: p,
                digest,
                raw_bin,
                modified: time,
                len: meta.len(),
                last_used: std::time::Instant::now(),
                model: ticket,
            });
        } else {
            self.event("model_oversize");
        }
        self.prune(&mut entries);
        Ok(model)
    }

    fn prune(&self, entries: &mut std::collections::VecDeque<CacheEntry>) {
        entries.retain(|e| {
            if e.model.live() {
                return true;
            }
            self.event("model_evict_bytes");
            false
        });
    }

    fn evict_expired(&self, ttl: std::time::Duration) -> usize {
        let mut entries = self.entries.lock().unwrap();
        let before = entries.len();
        entries.retain(|e| e.last_used.elapsed() < ttl);
        let expired = before - entries.len();
        for _ in 0..expired {
            self.event("model_evict_idle");
        }
        expired
    }

    fn invalidate(&self, p: &Path) {
        if let Ok(canon) = p.canonicalize() {
            let mut entries = self.entries.lock().unwrap();
            let before = entries.len();
            entries.retain(|e| e.path != canon);
            if before != entries.len() {
                self.event("model_evict_invalidated");
            }
        }
    }

    fn event(&self, name: &'static str) {
        system::cache_event(name);
        *self.events.lock().unwrap().entry(name).or_default() += 1;
    }

    fn usage(&self) -> system::CacheUsage {
        let mut entries = self.entries.lock().unwrap();
        self.prune(&mut entries);
        system::CacheUsage {
            bytes: entries.iter().map(|e| e.model.bytes()).sum(),
            entries: entries.len(),
            evictions: self
                .events
                .lock()
                .unwrap()
                .iter()
                .filter(|(k, _)| k.starts_with("model_evict_"))
                .map(|(_, v)| *v)
                .sum(),
            budget: system::cache_budget().shared,
        }
    }
}
/// `max` permits per lane: a light request waits only for other light requests.
struct Slots {
    used: Mutex<PerLane<usize>>,
    available: Condvar,
    max: usize,
}
struct Permit(Arc<Slots>, Lane);
impl Slots {
    fn new(max: usize) -> Arc<Self> {
        Arc::new(Self {
            used: Default::default(),
            available: Condvar::new(),
            max,
        })
    }
    fn wake(&self) {
        let _guard = self.used.lock().unwrap();
        self.available.notify_all();
    }
    fn take(self: &Arc<Self>, lane: Lane) -> R<Permit> {
        let start = std::time::Instant::now();
        let mut used = self
            .available
            .wait_while(self.used.lock().unwrap(), |v| {
                *v.of(lane) >= self.max && system::check_canceled().is_ok()
            })
            .unwrap();
        system::waited(system::Wait::Queue, start.elapsed());
        system::check_canceled()?;
        *used.of_mut(lane) += 1;
        Ok(Permit(self.clone(), lane))
    }
}
impl Drop for Permit {
    fn drop(&mut self) {
        *self.0.used.lock().unwrap().of_mut(self.1) -= 1;
        // waiters of both lanes share the condvar, so one wakeup could reach the wrong lane
        self.0.available.notify_all()
    }
}
#[derive(Clone)]
pub struct Runtime {
    cache: Arc<Cache>,
    compute: Arc<Slots>,
    batches: Arc<Slots>,
    slots: Arc<Slots>,
    pub jobs: Arc<crate::jobs::Registry>,
    tx: Arc<Mutex<crate::tx::TxStore>>,
}
impl Runtime {
    pub fn new(threads: usize, renders: usize) -> Self {
        let runtime = Self::standalone(threads, renders);
        runtime.jobs.start_workers();
        runtime
    }
    // One-shot synchronous jobs never enqueue work. Async batches still start both lanes.
    pub(crate) fn standalone(threads: usize, renders: usize) -> Self {
        Self {
            cache: Arc::new(Cache::new()),
            compute: Slots::new(threads),
            batches: Slots::new(threads.max(renders).saturating_mul(2).clamp(8, 512)),
            slots: Slots::new(renders),
            jobs: crate::jobs::Registry::new(threads.max(renders)),
            tx: Arc::new(Mutex::new(crate::tx::TxStore::default())),
        }
    }
    fn submit(&self, j: &J) -> R<J> {
        crate::validate(j)?;
        let op = j["op"].s()?;
        let exec = crate::ops::lookup(op)
            .and_then(|o| o.def())
            .map(|d| &d.exec);
        let batch = matches!(exec, Some(crate::ops::Exec::Batch));
        if matches!(exec, Some(crate::ops::Exec::JobControl)) {
            if j["dry_run"] == J::Bool(true) {
                return Ok(obj([
                    ("status", st("planned")),
                    ("op", st(op)),
                    ("recommendations", crate::recommend::choices(j)),
                ]));
            }
            let mut result = self.jobs.control(j);
            if op == "job-list"
                && let Ok(list) = &mut result
            {
                list["cache"] = self.cache_metrics(true);
            }
            if op == "job-cancel" {
                self.slots.wake();
                self.compute.wake();
                self.batches.wake();
            }
            return result;
        }
        if j["async"] == J::Bool(true) {
            crate::validate::async_inputs(j, &Default::default())?;
            if batch {
                crate::batch::preflight(j)?;
            }
            let runtime = self.clone();
            let job = j.clone();
            crate::validate::fresh_output(j)?;
            let output = crate::jobs::planned(j)?;
            let lane = crate::jobs::lane(j);
            return self
                .jobs
                .enqueue(op, lane, output, job.footprint(), move || {
                    runtime.execute(&job, batch)
                });
        }
        self.execute(j, batch)
    }
    fn execute(&self, j: &J, batch: bool) -> R<J> {
        if batch {
            // Coordinators wait for leaf permits, so they need a separate limit.
            let _batch = (j["dry_run"] != J::Bool(true))
                .then(|| self.batches.take(crate::jobs::lane(j)))
                .transpose()?;
            let result = crate::batch::execute(j, self)?;
            if j["async"] == J::Bool(true)
                && let Ok(p) = j["output_json"].s()
            {
                crate::batch::save(Path::new(p), &result)?;
            }
            Ok(result)
        } else if j["async"] == J::Bool(true) {
            // Worker and submitter keep separate adjustment reports.
            self.evaluate(j, false)
        } else {
            // The synchronous request is unchanged since submit validated it.
            system::check_canceled()?;
            self.evaluate_validated(j, false)
        }
    }
    /// Size, entry count and evictions of the model and GPU-resident caches kept between requests
    /// (`metrics.cache` of every reply); with `daemon` also each byte budget and the job history,
    /// which do not change from job to job (`result.cache` of `job-list`). A field that is 0 is
    /// left out.
    fn cache_metrics(&self, daemon: bool) -> J {
        let mut out = obj([]);
        let (shared, hits, saved_us) = crate::retention::metrics();
        if daemon {
            out["shared_hits"] = J::Num(hits as f64);
            out["shared_saved_us"] = J::Num(saved_us as f64);
            out["model_events"] = J::Obj(
                self.cache
                    .events
                    .lock()
                    .unwrap()
                    .iter()
                    .map(|(&k, &v)| (k.to_owned(), J::Num(v as f64)))
                    .collect(),
            );
            if let Some(bytes) = crate::gpu::resident_cache::last_limit() {
                out["gpu_last_limit_bytes"] = J::Num(bytes as f64);
            }
            out["motion"] = crate::model::motion_cache_metrics();
            out["physics_budget_bytes"] = J::Num(shared.budget as f64);
        }
        let mut report = |name: &str, u: system::CacheUsage| {
            for (field, n) in [
                ("bytes", u.bytes as f64),
                ("entries", u.entries as f64),
                ("evictions", u.evictions as f64),
                ("budget_bytes", if daemon { u.budget as f64 } else { 0. }),
            ] {
                if n != 0. {
                    out[&format!("{name}_{field}")] = J::Num(n);
                }
            }
        };
        report("shared", shared);
        report("model", self.cache.usage());
        report("gpu_resident", crate::gpu::resident_cache::usage());
        if daemon {
            report("job_history", self.jobs.usage());
            report("parts", crate::modeler::cache::usage());
            let shadow_usage = crate::shadow::cache_usage();
            if shadow_usage.entries > 0 || shadow_usage.bytes > 0 || shadow_usage.evictions > 0 {
                report("static_shadow", shadow_usage);
            }
            let bvh_usage = crate::surface::cache_usage();
            if bvh_usage.entries > 0 || bvh_usage.bytes > 0 || bvh_usage.evictions > 0 {
                report("static_bvh", bvh_usage);
            }
        }
        out
    }
    pub(crate) fn score(&self, job: &J) -> R<J> {
        let m = self.cache.get(Path::new(job["model"].s()?))?;
        let load = |p: &Path| self.cache.get(p);
        crate::quality::score_with_loader(&m, job, &load)
    }
    pub(crate) fn undo(&self, job: &J) -> R<J> {
        let m = self.cache.get(Path::new(job["model"].s()?))?;
        let (res, invalidated) = crate::tx::execute_undo(job, m, &self.tx)?;
        if let Some(p) = invalidated {
            self.cache.invalidate(&p);
        }
        Ok(res)
    }
    pub(crate) fn model(&self, path: &Path) -> R<Arc<model::Model>> {
        self.cache.get(path)
    }
    pub(crate) fn inspect(&self, job: &J) -> R<J> {
        let src_path = Path::new(job["model"].s()?);
        let compact = job["compact"] == J::Bool(true);
        let deep = match &job["deep"] {
            J::Bool(b) => Some(*b),
            _ => None,
        };
        let roles = &job["rig_roles"];
        // Inspection fields must not depend on whether a previous job loaded the mesh.
        if deep == Some(false) {
            return model::Model::inspect_fast(src_path, compact, roles);
        }
        let m = if let Some((m, len)) = self.cache.peek(src_path) {
            if deep.is_none() && model::Model::fast_inspection(&m.doc, len)? {
                return model::Model::inspect_fast(src_path, compact, roles);
            }
            m
        } else {
            system::check_canceled()?;
            if deep.is_none()
                && let Some(result) = model::Model::inspect_auto(src_path, compact, roles)?
            {
                return Ok(result);
            }
            self.cache.get(src_path)?
        };
        if compact {
            m.compact(roles)
        } else {
            m.inspect(roles)
        }
    }
    pub fn evaluate(&self, job: &J, in_batch: bool) -> R<J> {
        system::check_canceled()?;
        crate::validate(job)?;
        self.evaluate_validated(job, in_batch)
    }
    fn evaluate_validated(&self, job: &J, in_batch: bool) -> R<J> {
        let kind = job["op"].s()?;
        let op = crate::ops::lookup(kind).ok_or("unknown op")?;
        let dry = job["dry_run"] == J::Bool(true);
        let load = |p: &Path| self.cache.get(p);
        // Time expressions, marks and position binds become the plain values the op reads, before
        // any check reads them. A batch sends a dry step here only once all its inputs exist.
        let bound = if matches!(op, crate::ops::Op::Builtin(_)) {
            let start = std::time::Instant::now();
            let bound = crate::bind::resolve(job, crate::bind::Mode::Full, &load)?;
            system::stage_ms("bind", start);
            bound
        } else {
            None
        };
        // `checked`: the plan's copy with 0 where a value waits for an earlier step
        let (job, checked, marks) = match &bound {
            Some((resolved, copy, marks)) => {
                let checked = copy.as_ref().unwrap_or(resolved);
                // `validate` left the op checks of a request with expressions to the plain values
                crate::validate::op_check(checked)?;
                (resolved, checked, marks.as_ref())
            }
            None => (job, job, None),
        };
        // A batch plan must leave the trajectory path free for the step that owns it.
        let mut preview;
        let job = if dry && in_batch && kind == "shot" && job["trajectory_out"] != J::Null {
            preview = job.clone();
            preview["trajectory_out"] = J::Null;
            &preview
        } else {
            job
        };
        // a leaf shot dry run with trajectory_out or frames_report simulates motion and camera:
        // compute, no render
        let dry_trajectory = dry
            && kind == "shot"
            && (job["trajectory_out"] != J::Null
                || job["applied"] == J::Bool(true)
                || job["ui"]["report"] != J::Null
                || job["ui"]["measure"]["all"] == J::Bool(true)
                || matches!(job["frames_report"], J::Bool(true) | J::Obj(_)));
        let uses_render_slot = (op.meta().uses_render_slot
            || (kind == "score" && job["video"] != J::Null))
            && !(kind == "shot" && (crate::shot::tracks_only(job) || dry));
        let def = op.def();
        use crate::ops::Exec;
        // every op names the missing field before any work
        crate::validate::inputs(checked, &Default::default())?;
        crate::validate::pre_run(checked)?;
        // a batch owns its step outputs (receipts, cached versions); its dry run must not refuse them
        if !in_batch {
            crate::validate::fresh_output(job)?;
        }
        let fast = (dry && !dry_trajectory) || def.is_some_and(|d| d.fast);
        // slots here and the GPU lease further down read the same lane
        let lane = crate::jobs::lane(job);
        let _lane = crate::jobs::enter_lane(lane);
        let _permit = if fast {
            None
        } else if uses_render_slot {
            Some(self.slots.take(lane)?)
        } else {
            Some(self.compute.take(lane)?)
        };
        let _work = (!fast).then(crate::parallel::enter_job);
        if dry {
            let mut plan = obj([("status", st("planned")), ("op", st(kind))]);
            let data = match def.map(|d| &d.exec) {
                Some(Exec::Job { run, preview: true }) => Some(run(job)?),
                Some(Exec::Runtime { run, preview: true }) => Some(run(self, job)?),
                Some(Exec::Loader(run)) if dry_trajectory => Some(run(job, &load)?),
                Some(Exec::Model(spec))
                    if spec.preview
                        && (spec.analysis_mode.is_none() || spec.is_analysis(&job["mode"])) =>
                {
                    let m = self.cache.get(Path::new(job["model"].s()?))?;
                    Some((spec.run)(&m, job)?)
                }
                _ => None,
            };
            if let Some(data) = data {
                // one list to read before running: the preview's (result-shaped, so it keeps its
                // own for batch) ahead of the cost lines attached next
                if let Ok(lines) = data["warnings"].items()
                    && !lines.is_empty()
                {
                    plan["warnings"] = arr(lines.iter().cloned());
                }
                plan["preview"] = data
            }
            if let Some(table) = marks {
                plan["marks"] = table.clone();
            }
            crate::cost::attach(&mut plan, crate::cost::estimate(job));
            plan["recommendations"] = crate::recommend::choices(job);
            // extension costs merge into the core cost object, so they come after it
            crate::ext::merge_hook_costs(job, &mut plan)?;
            return Ok(plan);
        }
        let def = match op {
            crate::ops::Op::Ext(handler) => return handler.execute(job),
            crate::ops::Op::Builtin(def) => def,
        };
        let standalone_score = !in_batch && def.metrics_sidecar(job, &J::Null);
        let score_path = if standalone_score {
            let p = Path::new(job["output"].s()?).with_extension("metrics.json");
            if p.exists() {
                return fail("quality file already exists; choose a new output stem");
            }
            Some(p)
        } else {
            None
        };
        let mut result = match &def.exec {
            Exec::Job { run, .. } => run(job)?,
            Exec::Loader(run) => run(job, &load)?,
            Exec::Runtime { run, .. } => run(self, job)?,
            Exec::Batch | Exec::JobControl => {
                return fail(&format!("{kind} cannot run as a leaf job"));
            }
            Exec::Model(spec) => self.evaluate_model(spec, kind, job)?,
        };
        // replaces the op's default clip-event rows
        if let Some(table) = marks
            && let J::Obj(fields) = &mut result
        {
            fields.insert("marks".into(), table.clone());
        }
        if let Some(p) = score_path {
            let output = Path::new(job["output"].s()?);
            let scored = (|| -> R<()> {
                let saved = self.cache.get(output)?;
                let mut spec = obj([
                    (
                        "clip",
                        if job["clip"] == J::Null {
                            result["clip"].clone()
                        } else {
                            job["clip"].clone()
                        },
                    ),
                    ("config", job["config"].clone()),
                    ("thresholds", job["thresholds"].clone()),
                    ("fps", result["fps"].clone()),
                ]);
                if spec["fps"] == J::Null {
                    spec["fps"] = job["fps"].clone()
                }
                let load_fn = |p: &Path| self.cache.get(p);
                let quality = crate::quality::score_with_loader(&saved, &spec, &load_fn)?;
                crate::batch::save(&p, &quality)?;
                result["quality_file"] = st(&p.to_string_lossy());
                Ok(())
            })();
            if let Err(e) = scored {
                let _ = std::fs::remove_file(output);
                return Err(e);
            }
        }
        if let Ok(path) = job["output_json"].s() {
            crate::batch::save(Path::new(path), &result)?;
        }
        Ok(result)
    }

    fn evaluate_model(&self, spec: &crate::ops::ModelExec, kind: &str, job: &J) -> R<J> {
        let src_path = Path::new(job["model"].s()?);
        let m = self.cache.get(src_path)?;
        let motion = spec.motion;
        let pending = if motion != crate::ops::MotionEdit::None
            && !spec.is_analysis(&job["mode"])
            && let Ok(output) = job["output"].s()
        {
            let out_p = Path::new(output);
            let mut store = self.tx.lock().unwrap();
            let parent_cp = store.latest_checkpoint_for(src_path)?;
            let seq = store.next_seq_for(out_p)?;
            let snap =
                crate::tx::DeltaSnapshot::capture(&m, src_path, out_p, kind, parent_cp, seq)?;
            Some((out_p, snap))
        } else {
            None
        };

        let mut res = (spec.run)(&m, job)?;
        let Some((out_p, snap)) = pending else {
            return Ok(res);
        };
        // The edit is already on disk. Keep it undoable even if comparison fails.
        let cp_id = self.tx.lock().unwrap().commit(snap).map_err(|e| {
            format!(
                "edit saved to {}, but undo journal failed: {e}",
                out_p.display()
            )
        })?;
        res["checkpoint_id"] = st(&cp_id);
        let saved = self.cache.get(out_p)?;
        let before_clip = if motion == crate::ops::MotionEdit::FromSourceClip {
            job["source_clip"].s().ok()
        } else {
            None
        };
        let after_clip = job["clip"]
            .s()
            .ok()
            .or_else(|| res["clip"].s().ok())
            .unwrap_or("#0");
        let fps = res["fps"]
            .f()
            .or_else(|_| job["fps"].opt_f(30.0))
            .unwrap_or(30.0);
        let analysis =
            crate::motion_diff::analyze_clip(Some(&m), before_clip, &saved, after_clip, fps, job)?;
        res["motion_diff"] = analysis.diff_json;
        Ok(res)
    }
}
/// The reply to `j` and, for a synchronous request, its finished record, off the job list until
/// `undelivered` puts it back. The serve loop logs it as JSONL lines on stderr (`system::log_line`).
fn reply(j: &J, runtime: &Runtime, sync_warn_s: f64) -> (J, Option<crate::jobs::Finished>) {
    let op = j["op"].s().unwrap_or("?");
    let job_control = crate::ops::lookup(op)
        .and_then(|o| o.def())
        .is_some_and(|d| matches!(d.exec, crate::ops::Exec::JobControl));
    let synchronous = !job_control && j["async"] != J::Bool(true);
    // dry runs and job control get none: a plan carries its own cost
    let estimated = if job_control || j["dry_run"] == J::Bool(true) {
        J::Null
    } else {
        crate::jobs::cost_plan(j).map_or(J::Null, |p| p["warnings"].clone())
    };
    let tracked = synchronous
        .then(|| {
            runtime
                .jobs
                .track(op, crate::jobs::planned(j).unwrap_or(J::Null))
        })
        .flatten();
    if let Some(t) = &tracked
        && estimated != J::Null
    {
        // before the run: the caller of a synchronous request sees nothing until it ends
        t.note("metrics", obj([("warnings", estimated.clone())]));
        system::log_line(&obj([
            ("op", st(op)),
            ("job_id", t.job_id()),
            ("status", st("running")),
            ("warnings", estimated.clone()),
        ]));
    }
    system::begin(synchronous);
    // untracked (a full registry) keeps the context of whatever runs it
    let context = tracked
        .as_ref()
        .map(|t| t.context())
        .or_else(system::context);
    let result = system::with_context(context, || runtime.submit(j));
    let adjusted = system::take_adjusted();
    let mut metrics = system::end();
    let mut response = obj([]);
    match result {
        Ok(v) => response["result"] = v,
        // Each error message carries its own fix; there is no catch-all hint.
        Err(e) => {
            if let Some(p) = e.downcast_ref::<crate::batch::PlanErrors>() {
                response["result"] = p.plan.clone();
            }
            response["error"] = st(&e.to_string());
            if let Some(he) = e.downcast_ref::<crate::HintError>() {
                response["hint"] = st(&he.hint);
                if let Some(dym) = &he.did_you_mean {
                    response["did_you_mean"] = st(dym);
                }
            }
        }
    }
    // an async submit returns at once, so its caller reads the estimate before the job runs
    if !synchronous && let Ok(warnings) = estimated.items() {
        for w in warnings {
            metrics["warnings"]
                .push(w.clone())
                .expect("metrics warnings array");
        }
    }
    let cache = runtime.cache_metrics(false);
    if !job_control && cache != obj([]) {
        metrics["cache"] = cache;
    }
    if metrics["warnings"] == arr([])
        && let J::Obj(m) = &mut metrics
    {
        m.remove("warnings");
    }
    let mut line = obj([
        ("op", st(op)),
        ("error", response["error"].clone()),
        ("metrics", metrics.clone()),
    ]);
    // the reply carries wall_s; the log names a request that held its caller this long
    if synchronous
        && sync_warn_s > 0.0
        && let Ok(wall) = metrics["wall_s"].f()
        && wall >= sync_warn_s
    {
        line["warning"] = st(&format!("synchronous request took {wall:.2}s"));
    }
    system::log_line(&line);
    response["metrics"] = metrics;
    // beside `result` only: a failed request replies `{error, metrics}`
    if response["error"] == J::Null && !adjusted.is_empty() {
        response["adjusted"] = arr(adjusted);
    }
    let finished = tracked.map(|t| t.finish(&response));
    (response, finished)
}
pub fn serve(
    threads: usize,
    renders: usize,
    ready_event: Option<u32>,
    suffix: Option<&str>,
) -> R<()> {
    let name = pipe_name(suffix)?;
    #[cfg(windows)]
    let mut next = pipe(&name, true)?;
    #[cfg(unix)]
    let owner = lock_file(&name, "owner")?;
    #[cfg(unix)]
    owner
        .try_lock()
        .map_err(|e| format!("daemon already running or unavailable: {e}"))?;
    #[cfg(unix)]
    let listener = {
        use std::os::unix::{
            fs::PermissionsExt,
            net::{UnixListener, UnixStream},
        };
        if UnixStream::connect(&name).is_ok() {
            return fail("local motion pipe: already in use");
        }
        let _ = fs::remove_file(&name);
        let l = UnixListener::bind(&name).map_err(|e| format!("local motion pipe: {e}"))?;
        fs::set_permissions(&name, fs::Permissions::from_mode(0o600))?;
        l
    };
    let sync_warn_s = std::env::var("FORMFRAME_SYNC_WARN_S")
        .ok()
        .and_then(|s| s.parse::<f64>().ok())
        .filter(|s| s.is_finite())
        .unwrap_or(crate::cost::HEAVY_S);
    let connections = Slots::new(threads.saturating_mul(4).clamp(255, 512));
    let runtime = Runtime::new(threads, renders);
    let ttl = crate::gpu::resident_cache::cache_ttl();
    if !ttl.is_zero() {
        let cache = runtime.cache.clone();
        let interval = ttl.min(std::time::Duration::from_secs(30));
        let _ = std::thread::Builder::new()
            .name("idle-cache-reaper".into())
            .spawn(move || {
                loop {
                    std::thread::sleep(interval);
                    if cache.evict_expired(ttl) > 0 {
                        crate::system::trim_working_set();
                    }
                }
            });
    }
    if let Some(pid) = ready_event {
        crate::autostart::ready(pid)?
    }
    if std::env::args().any(|a| a == "--notify-ready") {
        println!("ready")
    }
    eprintln!(
        "ready {} workers={threads} render_limit={renders} cpu_cap_pct={:?}",
        name,
        crate::system::job_cpu_cap()
    );
    system::SERVING.store(true, std::sync::atomic::Ordering::Relaxed);
    // one-time initialisers, so the first shot does not pay for them; a request arriving meanwhile
    // waits for the same result
    if system::default_renderer() != "cpu" {
        let _ = std::thread::Builder::new()
            .name("warm-up".into())
            .spawn(|| {
                let _ = crate::gpu::probe();
                crate::media::resolve_optimal_h264_encoder();
                #[cfg(windows)]
                system::warm_gpu_counter();
            });
    }
    #[cfg(windows)]
    loop {
        let ok = unsafe { ConnectNamedPipe(next.as_raw_handle(), std::ptr::null_mut()) };
        let error = std::io::Error::last_os_error();
        let fresh = pipe(&name, false)?;
        let client = std::mem::replace(&mut next, fresh);
        if ok == 0 && error.raw_os_error() != Some(535) {
            if error.raw_os_error() == Some(232) {
                continue;
            }
            return Err(error.into());
        }
        // the request is not read yet: every connection counts in one lane
        let permit = connections.take(Lane::Heavy)?;
        let runtime = runtime.clone();
        std::thread::Builder::new().spawn(move || {
            let _permit = permit;
            let mut f = client;
            let (res, finished) = match read_request(&mut f) {
                Ok(job) => reply(&job, &runtime, sync_warn_s),
                Err(e) => (obj([("error", st(&e.to_string()))]), None),
            };
            if let Err(e) = write_frame(&mut f, &res)
                && write_frame(&mut f, &obj([("error", st(&e.to_string()))])).is_err()
                && let Some(finished) = finished
            {
                // the client left (timeout, kill): job-list and job-status keep the reply
                finished.undelivered();
            }
        })?;
    }
    #[cfg(unix)]
    {
        for incoming in listener.incoming() {
            let mut client = match incoming {
                Ok(s) => s,
                Err(_) => continue,
            };
            let permit = connections.take(Lane::Heavy)?;
            let runtime = runtime.clone();
            std::thread::Builder::new().spawn(move || {
                let _permit = permit;
                let (res, finished) = match read_request(&mut client) {
                    Ok(job) => reply(&job, &runtime, sync_warn_s),
                    Err(e) => (obj([("error", st(&e.to_string()))]), None),
                };
                if let Err(e) = write_frame(&mut client, &res)
                    && write_frame(&mut client, &obj([("error", st(&e.to_string()))])).is_err()
                    && let Some(finished) = finished
                {
                    // the client left (timeout, kill): job-list and job-status keep the reply
                    finished.undelivered();
                }
            })?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn retry_backoff_doubles_from_5_ms_and_caps_at_40() {
        let seq: Vec<u64> = (0..8).map(crate::contract_types::backoff_ms).collect();
        assert_eq!(seq, [5, 10, 20, 40, 40, 40, 40, 40]);
        assert_eq!(crate::contract_types::backoff_ms(u32::MAX), 40);
    }
    #[test]
    fn an_extension_op_with_a_builtin_name_replaces_the_builtin() -> R<()> {
        struct Sample;
        impl crate::ext::CustomOpHandler for Sample {
            fn spec(&self) -> crate::ext::CustomOpSpec {
                crate::ext::CustomOpSpec {
                    op: "sample",
                    domain: "pipeline",
                    summary: "",
                    schema: parse(br#"{"type":"object","required":["steps"],"additionalProperties":false,"properties":{"op":{},"steps":{"type":"integer"},"dry_run":{}}}"#).unwrap(),
                    result_schema: Some(parse(br#"{"type":"string"}"#).unwrap()),
                    uses_render_slot: false,
                    batch_product: None,
                }
            }
            fn execute(&self, _: &J) -> R<J> {
                Ok(st("extension ran"))
            }
        }
        let builtin_job = parse(
            br#"{"op":"sample","model":"a.glb","clip":"idle","bones":["Hips"],"frames":[0]}"#,
        )?;
        let ext_job = parse(br#"{"op":"sample","steps":3}"#)?;
        crate::validate::request(&builtin_job)?;
        assert!(crate::validate::request(&ext_job).is_err());
        let mut reg = crate::ext::ExtensionRegistry::new();
        reg.register_op(Sample);
        crate::ext::with_test_registry(reg, || -> R<()> {
            crate::validate::request(&ext_job)?;
            assert!(crate::validate::request(&builtin_job).is_err());
            let described = crate::discovery::describe_op("sample", None, true)?;
            assert_eq!(described["domain"], st("pipeline"));
            assert_eq!(described["schema"]["required"], parse(br#"["steps"]"#)?);
            assert_eq!(described["result_schema"], parse(br#"{"type":"string"}"#)?);
            let rt = Runtime::new(1, 1);
            assert_eq!(rt.evaluate(&ext_job, false)?, st("extension ran"));
            let mut dry = ext_job.clone();
            dry["dry_run"] = J::Bool(true);
            // the built-in would preview by opening job.model
            let preview = rt.evaluate(&dry, false)?;
            assert_eq!(preview["status"], st("planned"));
            assert_eq!(preview["op"], st("sample"));
            for mode in ["speed", "quality"] {
                assert_eq!(preview["recommendations"][mode], parse(b"{}")?);
            }
            Ok(())
        })
    }
    #[test]
    fn a_synchronous_request_is_listed_while_it_runs_and_kept_when_its_reply_is_undelivered()
    -> R<()> {
        struct Steps;
        impl crate::ext::CustomOpHandler for Steps {
            fn spec(&self) -> crate::ext::CustomOpSpec {
                crate::ext::CustomOpSpec {
                    op: "steps",
                    domain: "pipeline",
                    summary: "",
                    schema: parse(br#"{"type":"object","required":["steps"],"additionalProperties":false,"properties":{"op":{},"steps":{"type":"integer"}}}"#).unwrap(),
                    result_schema: None,
                    uses_render_slot: false,
                    batch_product: None,
                }
            }
            fn execute(&self, j: &J) -> R<J> {
                let steps = j["steps"].u()?;
                for i in 0..steps {
                    system::progress(i, steps);
                    system::check_canceled()?;
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                Ok(st("ran"))
            }
        }
        let mut reg = crate::ext::ExtensionRegistry::new();
        reg.register_op(Steps);
        crate::ext::with_test_registry(reg, || -> R<()> {
            let rt = Runtime::new(1, 1);
            let jobs = rt.jobs.clone();
            let control = move |j: &str| jobs.control(&parse(j.as_bytes()).unwrap());
            let list = control.clone();
            // another client: finds the running request with its progress, then cancels it
            let watcher = std::thread::spawn(move || -> R<J> {
                loop {
                    let running = list(r#"{"op":"job-list","status":"running"}"#)?;
                    if let Some(job) = running["jobs"].items()?.first()
                        && job["progress"] != J::Null
                    {
                        let id = job["job_id"].s()?;
                        list(&format!(r#"{{"op":"job-cancel","job_id":"{id}"}}"#))?;
                        return Ok(job.clone());
                    }
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
            });
            let long = parse(br#"{"op":"steps","steps":100000}"#)?;
            let (canceled, finished) = reply(&long, &rt, 0.0);
            let seen = watcher.join().unwrap()?;
            assert_eq!(seen["op"], st("steps"));
            assert_ne!(canceled["error"], J::Null, "{}", canceled.dump());
            // the reply reached its client: nothing is left listed
            drop(finished);
            let all = r#"{"op":"job-list"}"#;
            assert!(control(all)?["jobs"].items()?.is_empty());

            let (done, finished) = reply(&parse(br#"{"op":"steps","steps":1}"#)?, &rt, 0.0);
            assert_eq!(done["result"], st("ran"));
            finished
                .expect("a synchronous request is tracked")
                .undelivered();
            let kept = control(all)?;
            let job = &kept["jobs"].items()?[0];
            assert_eq!(job["status"], st("done"));
            let id = job["job_id"].s()?;
            let status = control(&format!(r#"{{"op":"job-status","job_id":"{id}"}}"#))?;
            assert_eq!(status["result"], st("ran"));
            Ok(())
        })
    }
    #[test]
    fn printed_numbers_keep_the_precision_they_carry() {
        let printed = |x: f64| shaped(&J::Num(x)).dump();
        assert_eq!(printed(2.22f32 as f64), "2.22");
        assert_eq!(printed((1.0f32 / 3.0) as f64), "0.33333334");
        assert_eq!(printed(1500000.125), "1500000.125");
        assert_eq!(printed(1500000.123), "1500000.123");
        // a time on a frame boundary reads back to the same frame
        assert_eq!(printed(11.0 / 30.0), "0.36666666666666664");
        assert_eq!(printed(1.0 / 3.0), "0.3333333333333333");
        assert_eq!(printed(0.1 + 0.2), "0.30000000000000004");
        assert_eq!(printed(12345678901234.0), "12345678901234");
        let nested = parse(br#"{"a":[-0.0,2.5,{"b":-0}]}"#).unwrap();
        assert_eq!(shaped(&nested).dump(), r#"{"a":[0,2.5,{"b":0}]}"#);
    }
    #[test]
    fn pipe_suffix_validation() {
        for name in ["", "a/b", "a.b", "é", &"x".repeat(49)] {
            assert!(pipe_name(Some(name)).is_err());
        }
        for name in ["alpha-1_B", &"x".repeat(48)] {
            assert!(pipe_name(Some(name)).is_ok());
        }
        assert!(pipe_name(Some(&"x".repeat(48))).unwrap().len() < 104);
    }
    #[test]
    fn incompatible_editions_get_their_own_default_endpoint() -> R<()> {
        let community = identity();
        let pro = crate::ext::with_test_registry(crate::ext::ExtensionRegistry::new(), identity);
        let shared = endpoint_id(None, "", community)?;
        assert_eq!(shared, format!("shared-{community:016x}"));
        assert_ne!(shared, endpoint_id(None, "", pro)?);
        // `--pipe` stays an alias, and a malformed namespace is not a private engine.
        assert_eq!(shared, endpoint_id(Some("agent-1"), "", community)?);
        assert_eq!(shared, endpoint_id(None, "nope", community)?);
        // Test namespaces do not depend on the edition.
        let hex = "0123456789abcdef0123456789ABCDEF";
        for id in [community, pro] {
            assert_eq!(endpoint_id(Some("a"), hex, id)?, format!("test.{hex}"));
            assert_eq!(endpoint_id(Some("a"), "pipes", id)?, "test-a");
        }
        assert!(endpoint_id(None, "pipes", community).is_err());
        // macOS limits a socket path to 104 bytes, NUL included.
        let path = format!(
            "/tmp/ff-{}/{}.sock",
            u32::MAX,
            endpoint_id(None, "", u64::MAX)?
        );
        assert!(path.len() < 104, "{path}");
        Ok(())
    }
    #[test]
    fn cache_checks_glb_prefix_and_entire_bin_with_restored_mtime() -> R<()> {
        let path = std::env::temp_dir().join("formframe-cache-bin.glb");
        let doc =
            parse(br#"{"asset":{"version":"2.0"},"buffers":[{}],"nodes":[{"name":"reed"}]}"#)?;
        let file = model::write_glb_replace(doc, &vec![0; (256 << 10) + 4], &[], &path)?;
        let p = &file.tmp;
        let stamp = p.metadata()?.modified()?;
        let cache = Cache::new();
        let first = cache.get(p)?;
        assert!(cache.entries.lock().unwrap()[0].raw_bin.is_some());
        assert!(Arc::ptr_eq(&first, &cache.get(p)?));
        let rewrite = |bytes: &[u8]| -> R<()> {
            fs::write(p, bytes)?;
            fs::File::options()
                .write(true)
                .open(p)?
                .set_modified(stamp)?;
            assert_eq!(p.metadata()?.modified()?, stamp);
            Ok(())
        };
        let mut bytes = fs::read(p)?;
        *bytes.last_mut().unwrap() = 1;
        rewrite(&bytes)?;
        assert_eq!(cache.get(p)?.bin.last(), Some(&1));
        let pos = bytes.windows(4).position(|w| w == b"reed").unwrap();
        bytes[pos..pos + 4].copy_from_slice(b"beam");
        rewrite(&bytes)?;
        assert_eq!(cache.get(p)?.names[0], "beam");
        Ok(())
    }
    #[test]
    fn simultaneous_misses_load_one_model() -> R<()> {
        let path = std::env::temp_dir().join("formframe-shared.glb");
        let doc = parse(br#"{"asset":{"version":"2.0"},"buffers":[{}],"nodes":[{}]}"#)?;
        let file = model::write_glb_replace(doc, &[0; 4], &[], &path)?;
        let cache = Cache::new();
        let barrier = std::sync::Barrier::new(8);
        let loads = std::sync::atomic::AtomicUsize::new(0);
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    barrier.wait();
                    cache
                        .get_with(&file.tmp, |path| {
                            loads.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            std::thread::sleep(std::time::Duration::from_millis(20));
                            model::Model::load_cached(path, true)
                        })
                        .unwrap();
                });
            }
        });
        assert_eq!(loads.into_inner(), 1);
        Ok(())
    }

    #[test]
    fn cache_promotes_hits_and_invalidates_external_buffers() -> R<()> {
        let folder = std::env::temp_dir().join(format!("formframe-cache-{}", std::process::id()));
        fs::create_dir(&folder)?;
        let outcome = (|| -> R<()> {
            let cache = Cache::new();
            let path = |i: usize| folder.join(format!("{i}.gltf"));
            let buffer = folder.join("source.bin");
            fs::write(&buffer, [1])?;
            for i in 0..7 {
                fs::write(
                    path(i),
                    r#"{"asset":{"version":"2.0"},"buffers":[{"byteLength":1,"uri":"source.bin"}],"nodes":[{}]}"#,
                )?;
            }
            let first = cache.get_with(&path(0), |path| {
                assert!(
                    cache.entries.try_lock().is_ok(),
                    "model loading held the LRU mutex"
                );
                model::Model::load_cached(path, true)
            })?;
            for i in 1..6 {
                cache.get(&path(i))?;
            }
            assert!(Arc::ptr_eq(&first, &cache.get(&path(0))?));
            cache.get(&path(6))?;
            assert_eq!(cache.entries.lock().unwrap().len(), 7);
            assert!(
                cache
                    .entries
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|e| e.path.ends_with("1.gltf"))
            );
            let stamp = buffer.metadata()?.modified()?;
            fs::write(&buffer, [4])?;
            fs::File::options()
                .write(true)
                .open(&buffer)?
                .set_modified(stamp)?;
            assert!(cache.peek(&path(0)).is_none());
            fs::write(&buffer, [1])?;
            fs::File::options()
                .write(true)
                .open(&buffer)?
                .set_modified(stamp)?;
            assert!(Arc::ptr_eq(&first, &cache.get(&path(0))?));
            let file = path(0);
            let stamp = file.metadata()?.modified()?;
            let updated = fs::read_to_string(&file)?.replace("2.0", "1.0");
            fs::write(&file, &updated)?;
            fs::File::options()
                .write(true)
                .open(&file)?
                .set_modified(stamp)?;
            assert!(cache.get(&file).is_err());
            fs::write(&file, updated.replace("1.0", "2.0"))?;
            fs::write(buffer, [2, 3])?;
            let fresh = cache.get(&path(0))?;
            assert!(!Arc::ptr_eq(&first, &fresh));
            assert_eq!(fresh.bin[0], 2);
            // Verify idle TTL eviction removes only expired entries.
            {
                let mut guard = cache.entries.lock().unwrap();
                if let Some(oldest) = guard.front_mut() {
                    oldest.last_used = std::time::Instant::now()
                        .checked_sub(std::time::Duration::from_secs(600))
                        .unwrap();
                }
            }
            assert_eq!(cache.evict_expired(std::time::Duration::from_secs(300)), 1);
            assert_eq!(cache.entries.lock().unwrap().len(), 6);
            // The stale copy of 0.gltf and the idle one.
            let usage = cache.usage();
            assert_eq!((usage.entries, usage.evictions), (6, 2));
            assert!(usage.bytes <= usage.budget);
            Ok(())
        })();
        for item in fs::read_dir(&folder)? {
            fs::remove_file(item?.path())?;
        }
        fs::remove_dir(folder)?;
        outcome
    }
}
