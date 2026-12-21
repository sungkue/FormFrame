//! OS process limits, accounting and cancellation. No job or CLI state.
use crate::{R, fail};
#[cfg(windows)]
use std::os::windows::io::{AsHandle, AsRawHandle, OwnedHandle};
use std::{
    path::Path,
    process::Child,
    sync::{Arc, Mutex},
};

#[cfg(windows)]
pub(crate) type ChildRef = OwnedHandle;
#[cfg(unix)]
pub(crate) type ChildRef = u32;

pub(crate) fn child_ref(child: &Child) -> R<ChildRef> {
    #[cfg(windows)]
    {
        Ok(child.as_handle().try_clone_to_owned()?)
    }
    #[cfg(unix)]
    {
        Ok(child.id())
    }
}
pub(crate) fn terminate(h: &ChildRef) {
    #[cfg(windows)]
    // SAFETY: OwnedHandle keeps this child process handle valid across both calls.
    unsafe {
        win::TerminateProcess(h.as_raw_handle(), 1);
        win::WaitForSingleObject(h.as_raw_handle(), 2000);
    }
    #[cfg(unix)]
    // SAFETY: Child::id is a positive PID, so SIGKILL cannot address a process group.
    unsafe {
        unix::kill(*h as i32, 9);
    }
}
#[cfg(unix)]
pub(crate) fn move_new(_: &Path, _: &Path) -> bool {
    false
}

#[cfg(windows)]
pub(crate) use win::move_new;
#[cfg(unix)]
pub(crate) const CPU_SCOPE: &str = "process+waited_children";
#[cfg(windows)]
pub(crate) const CPU_SCOPE: &str = "process+registered_children";

#[cfg(windows)]
pub(crate) fn physical_ram_bytes() -> Option<u64> {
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
    // SAFETY: status is writable MEMORYSTATUSEX storage with dwLength set to its full size.
    (unsafe { GlobalMemoryStatusEx(&mut status) } != 0).then_some(status.total_phys)
}

#[cfg(target_os = "macos")]
pub(crate) fn physical_ram_bytes() -> Option<u64> {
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
    // SAFETY: The NUL-terminated key and writable u64 buffer live through the call, len starts at its capacity.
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
pub(crate) fn physical_ram_bytes() -> Option<u64> {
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
    pub(crate) fn move_new(tmp: &Path, path: &Path) -> bool {
        use std::os::windows::ffi::OsStrExt;
        let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
        let from = wide(tmp);
        let to = wide(path);
        if from[..from.len() - 1].contains(&0) || to[..to.len() - 1].contains(&0) {
            return false;
        }
        // SAFETY: Both UTF-16 buffers are NUL-terminated and remain alive until MoveFileExW returns.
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
        // SAFETY: The pseudo-handle always names this process and is never closed.
        unsafe {
            K32EmptyWorkingSet(GetCurrentProcess());
        }
    }
    pub fn job_cpu_cap() -> Option<u32> {
        let mut rate = [0u32; 2];
        // SAFETY: Class 15 writes two DWORDs to rate, null job selects this process's job.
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
    pub fn init(threads: usize, pin: bool, cap: Option<usize>) -> R<(usize, Option<&'static str>)> {
        let count;
        // SAFETY: Process mask outputs are writable. The topology buffer covers the OS byte count and is read only on success.
        unsafe {
            let p = GetCurrentProcess();
            if !pin || threads > 64 {
                if threads == 0 {
                    return fail("invalid CPU affinity");
                }
                count = threads;
            } else {
                let (mut allowed, mut all) = (0, 0);
                if threads == 0 || GetProcessAffinityMask(p, &mut allowed, &mut all) == 0 {
                    return fail("invalid CPU affinity");
                }
                let mut size = 0;
                GetLogicalProcessorInformation(null_mut(), &mut size);
                let mut topology = vec![
                    ProcessorInfo::default();
                    (size as usize).div_ceil(size_of::<ProcessorInfo>())
                ];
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
                count = mask.count_ones() as usize;
                if SetProcessAffinityMask(p, mask) == 0 {
                    return Err(std::io::Error::last_os_error().into());
                }
            }
        }
        Ok((count, join_job(cap)?))
    }
    fn join_job(cap: Option<usize>) -> Result<Option<&'static str>, String> {
        use std::os::windows::io::FromRawHandle;
        let step = |call: &str| format!("{call}: {}", std::io::Error::last_os_error());
        // SAFETY: CreateJobObjectW returns a new owned handle on success. Classes 9 and 15 borrow correctly sized integer-only limit records until return.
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
                return assignment_failure(std::io::Error::last_os_error());
            }
            // Keep the kill-on-close job alive for the life of this process.
            std::mem::forget(handle);
        }
        Ok(None)
    }
    struct Gpu {
        query: Handle,
        counter: Handle,
        prefix: String,
    }
    // SAFETY: PDH handles have no thread affinity. The owning query is accessed serially under QUERY's mutex after initialization.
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
            // SAFETY: Query/counter outputs are writable and the UTF-16 counter path is terminated. The query owns its counter.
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
            // SAFETY: The live query owns this counter. The second call fills an aligned buffer of at least len bytes. On success its count items and terminated names remain valid while buf lives.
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
            // SAFETY: Gpu uniquely owns the successfully opened query and closes it once.
            unsafe {
                PdhCloseQuery(self.query);
            }
        }
    }
    pub fn process_cpu(h: Handle) -> f64 {
        // SAFETY: h is the current process pseudo-handle or a borrowed live child handle. Each output holds a FILETIME.
        unsafe {
            let (mut c, mut e, mut k, mut u) = (0, 0, 0, 0);
            GetProcessTimes(h, &mut c, &mut e, &mut k, &mut u);
            (k + u) as f64 / 1e7
        }
    }
    pub fn cpu() -> f64 {
        // SAFETY: The current-process pseudo-handle is valid without taking ownership.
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
    /// The CPU cap this process runs under, read back from the kernel (Linux cgroup quota).
    pub fn job_cpu_cap() -> Option<u32> {
        #[cfg(target_os = "linux")]
        {
            super::cgroup::current()
        }
        #[cfg(not(target_os = "linux"))]
        {
            None
        }
    }
    pub fn init(
        threads: usize,
        _pin: bool,
        cpu_pct: Option<usize>,
    ) -> R<(usize, Option<&'static str>)> {
        if threads == 0 {
            return fail("invalid CPU affinity");
        }
        let Some(pct) = cpu_pct else {
            return Ok((threads, None));
        };
        #[cfg(target_os = "linux")]
        let warning = super::cgroup::apply(pct).err().map(|e| {
            &*Box::leak(
                format!(
                    "cpu cap {pct}% not applied: {e}. Continuing with worker limits only; run as root, delegate a cgroup with the cpu controller, or start under systemd-run -p CPUQuota=."
                )
                .into_boxed_str(),
            )
        });
        #[cfg(not(target_os = "linux"))]
        let warning = Some(&*Box::leak(
            format!("cpu cap {pct}% not applied: this OS has no process CPU-rate cap. Continuing with worker limits only.")
                .into_boxed_str(),
        ));
        Ok((threads, warning))
    }
    fn usage(who: i32) -> RUsage {
        let mut ru = RUsage::default();
        // SAFETY: ru provides writable repr(C) rusage storage for RUSAGE_SELF or RUSAGE_CHILDREN.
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

/// Linux CPU cap: the process (and the encoders it starts, which inherit the group) moves into its
/// own cgroup whose CFS quota is `pct`% of the CPUs it could use, the kernel counterpart of the
/// Windows Job Object CPU rate. cgroup v2 is preferred, v1 (`cpu` hierarchy) is the fallback.
#[cfg(target_os = "linux")]
mod cgroup {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::OnceLock;

    const PERIOD_US: u64 = 100_000;
    const PREFIX: &str = "formframe-";

    #[derive(Clone, Copy, PartialEq, Debug)]
    pub(super) enum Ver {
        V1,
        V2,
    }
    /// The cgroup this process joined, its hierarchy, its path as /proc/self/cgroup names it, and
    /// the CPU count the quota is a share of.
    static APPLIED: OnceLock<(PathBuf, Ver, String, usize)> = OnceLock::new();

    /// A cgroup mount: (mount point, mount root).
    pub(super) type Mount = Option<(PathBuf, String)>;
    /// (cgroup2 mount, v1 `cpu` mount) from /proc/self/mountinfo.
    pub(super) fn mounts(info: &str) -> (Mount, Mount) {
        let (mut v2, mut v1) = (None, None);
        for line in info.lines() {
            let Some((head, tail)) = line.split_once(" - ") else {
                continue;
            };
            let f: Vec<&str> = head.split(' ').collect();
            let t: Vec<&str> = tail.split(' ').collect();
            if f.len() < 5 || t.len() < 3 {
                continue;
            }
            let at = (PathBuf::from(f[4].replace("\\040", " ")), f[3].to_string());
            match t[0] {
                "cgroup2" if v2.is_none() => v2 = Some(at),
                "cgroup" if v1.is_none() && t[2].split(',').any(|o| o == "cpu") => v1 = Some(at),
                _ => {}
            }
        }
        (v2, v1)
    }
    /// (v2 path, v1 `cpu` path) of this process from /proc/self/cgroup.
    pub(super) fn paths(cg: &str) -> (Option<String>, Option<String>) {
        let (mut v2, mut v1) = (None, None);
        for line in cg.lines() {
            let mut it = line.splitn(3, ':');
            let (Some(id), Some(ctl), Some(path)) = (it.next(), it.next(), it.next()) else {
                continue;
            };
            if id == "0" && ctl.is_empty() {
                v2 = Some(path.to_string());
            } else if ctl.split(',').any(|c| c == "cpu") {
                v1 = Some(path.to_string());
            }
        }
        (v2, v1)
    }
    /// The directory of cgroup `path` under a mount whose root is `root`.
    pub(super) fn dir(mnt: &Path, root: &str, path: &str) -> Option<PathBuf> {
        let rel = if root == "/" {
            path
        } else {
            path.strip_prefix(root)?
        };
        let rel = rel.trim_start_matches('/');
        Some(if rel.is_empty() {
            mnt.to_path_buf()
        } else {
            mnt.join(rel)
        })
    }
    pub(super) fn quota_us(cpus: usize, pct: usize) -> u64 {
        PERIOD_US * cpus as u64 * pct as u64 / 100
    }
    /// Percent of `cpus` that a `quota period` pair allows; None for `max`/-1 (no quota).
    pub(super) fn pct_of(quota: &str, period: &str, cpus: usize) -> Option<u32> {
        let (q, p) = (
            quota.trim().parse::<f64>().ok()?,
            period.trim().parse::<f64>().ok()?,
        );
        (q > 0. && p > 0. && cpus > 0).then(|| (q * 100. / (p * cpus as f64)).round() as u32)
    }
    fn write(p: &Path, v: &str) -> Result<(), String> {
        fs::write(p, v).map_err(|e| format!("write {}: {e}", p.display()))
    }
    /// Removes empty groups earlier FormFrame processes left (a group cannot be removed while its
    /// own process still runs in it).
    fn sweep(parent: &Path, own: &str) {
        let Ok(rd) = fs::read_dir(parent) else {
            return;
        };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with(PREFIX) && name != own {
                let procs = fs::read_to_string(e.path().join("cgroup.procs")).unwrap_or_default();
                if procs.trim().is_empty() {
                    let _ = fs::remove_dir(e.path());
                }
            }
        }
    }
    /// Creates `parent/formframe-PID`, sets the quota, and moves this process into it.
    fn join(parent: &Path, ver: Ver, quota: u64) -> Result<PathBuf, String> {
        let own = format!("{PREFIX}{}", std::process::id());
        sweep(parent, &own);
        let g = parent.join(&own);
        if let Err(e) = fs::create_dir(&g)
            && e.kind() != std::io::ErrorKind::AlreadyExists
        {
            return Err(format!("create {}: {e}", g.display()));
        }
        let set = || -> Result<(), String> {
            match ver {
                Ver::V2 => write(&g.join("cpu.max"), &format!("{quota} {PERIOD_US}"))?,
                Ver::V1 => {
                    write(&g.join("cpu.cfs_period_us"), &PERIOD_US.to_string())?;
                    write(&g.join("cpu.cfs_quota_us"), &quota.to_string())?;
                }
            }
            write(&g.join("cgroup.procs"), &std::process::id().to_string())
        };
        set().map(|()| g.clone()).inspect_err(|_| {
            let _ = fs::remove_dir(&g);
        })
    }
    fn v2(mnt: &Path, root: &str, path: &str, quota: u64) -> Result<PathBuf, String> {
        let own = dir(mnt, root, path).ok_or("cgroup2 path outside its mount")?;
        // Only the root group may hold processes and enabled controllers at once, so a group of
        // its own goes under the root, or next to the current group.
        let parent = if own == mnt {
            own.clone()
        } else {
            own.parent().ok_or("no parent cgroup")?.to_path_buf()
        };
        let has = |f: &str| {
            fs::read_to_string(parent.join(f))
                .is_ok_and(|s| s.split_whitespace().any(|c| c == "cpu"))
        };
        if !has("cgroup.controllers") {
            return Err("the cgroup2 hierarchy has no cpu controller here".into());
        }
        if !has("cgroup.subtree_control") {
            write(&parent.join("cgroup.subtree_control"), "+cpu")?;
        }
        join(&parent, Ver::V2, quota)
    }
    pub(super) fn apply(pct: usize) -> Result<(), String> {
        if APPLIED.get().is_some() {
            return Ok(());
        }
        let cpus = std::thread::available_parallelism().map_or(1, |n| n.get());
        let quota = quota_us(cpus, pct.clamp(1, 100));
        let info =
            fs::read_to_string("/proc/self/mountinfo").map_err(|e| format!("mountinfo: {e}"))?;
        let cg = fs::read_to_string("/proc/self/cgroup")
            .map_err(|e| format!("/proc/self/cgroup: {e}"))?;
        let ((m2, m1), (p2, p1)) = (mounts(&info), paths(&cg));
        let mut why = vec![];
        if let (Some((mnt, root)), Some(path)) = (&m2, &p2) {
            match v2(mnt, root, path, quota) {
                Ok(g) => {
                    let up = path
                        .trim_end_matches('/')
                        .rsplit_once('/')
                        .map_or("", |x| x.0);
                    let rel = format!("{up}/{PREFIX}{}", std::process::id());
                    let _ = APPLIED.set((g, Ver::V2, rel, cpus));
                    return Ok(());
                }
                Err(e) => why.push(e),
            }
        }
        if let (Some((mnt, root)), Some(path)) = (&m1, &p1) {
            match dir(mnt, root, path)
                .ok_or_else(|| "cgroup v1 path outside its mount".to_string())
                .and_then(|own| join(&own, Ver::V1, quota))
            {
                Ok(g) => {
                    let rel = format!(
                        "{}/{PREFIX}{}",
                        path.trim_end_matches('/'),
                        std::process::id()
                    );
                    let _ = APPLIED.set((g, Ver::V1, rel, cpus));
                    return Ok(());
                }
                Err(e) => why.push(e),
            }
        }
        if why.is_empty() {
            why.push("no cgroup cpu controller is mounted".into());
        }
        Err(why.join("; "))
    }
    /// The applied cap, read back from the kernel, while this process is still in its group.
    pub(super) fn current() -> Option<u32> {
        let (g, ver, rel, cpus) = APPLIED.get()?;
        let cg = fs::read_to_string("/proc/self/cgroup").ok()?;
        let (p2, p1) = paths(&cg);
        if (if *ver == Ver::V2 { p2 } else { p1 }).as_deref() != Some(rel.as_str()) {
            return None;
        }
        match ver {
            Ver::V2 => {
                let s = fs::read_to_string(g.join("cpu.max")).ok()?;
                let (q, p) = s.trim().split_once(' ')?;
                pct_of(q, p, *cpus)
            }
            Ver::V1 => pct_of(
                &fs::read_to_string(g.join("cpu.cfs_quota_us")).ok()?,
                &fs::read_to_string(g.join("cpu.cfs_period_us")).ok()?,
                *cpus,
            ),
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod cgroup_tests {
    use super::cgroup::*;
    use std::path::{Path, PathBuf};

    #[test]
    fn finds_the_cgroup2_and_v1_cpu_mounts_and_this_process_paths() {
        let info = "35 24 0:30 / /sys/fs/cgroup/unified rw,nosuid shared:10 - cgroup2 cgroup2 rw\n\
                    36 24 0:31 / /sys/fs/cgroup/cpu,cpuacct rw,nosuid shared:11 - cgroup cgroup rw,cpu,cpuacct\n\
                    37 24 0:32 / /sys/fs/cgroup/cpuset rw shared:12 - cgroup cgroup rw,cpuset\n";
        let (v2, v1) = mounts(info);
        assert_eq!(
            v2,
            Some((PathBuf::from("/sys/fs/cgroup/unified"), "/".into()))
        );
        assert_eq!(
            v1,
            Some((PathBuf::from("/sys/fs/cgroup/cpu,cpuacct"), "/".into()))
        );
        let cg = "12:cpuset:/\n4:cpu,cpuacct:/user.slice\n0::/user.slice/session-3.scope\n";
        assert_eq!(
            paths(cg),
            (
                Some("/user.slice/session-3.scope".into()),
                Some("/user.slice".into())
            )
        );
    }

    #[test]
    fn resolves_paths_under_a_bind_mounted_root_and_sizes_the_quota() {
        let m = Path::new("/sys/fs/cgroup");
        assert_eq!(dir(m, "/", "/"), Some(m.to_path_buf()));
        assert_eq!(dir(m, "/", "/a/b"), Some(m.join("a/b")));
        assert_eq!(dir(m, "/docker/x", "/docker/x/y"), Some(m.join("y")));
        assert_eq!(dir(m, "/docker/x", "/other"), None);
        // 80 % of 4 CPUs: 3.2 CPUs of CFS time per 100 ms period, read back as 80 %
        assert_eq!(quota_us(4, 80), 320_000);
        assert_eq!(pct_of("320000", "100000", 4), Some(80));
        assert_eq!(pct_of("max", "100000", 4), None);
        assert_eq!(pct_of("-1", "100000", 4), None);
    }
}

#[cfg(unix)]
pub use unix::{init, job_cpu_cap, trim_working_set};
#[cfg(windows)]
pub use win::{init, job_cpu_cap, trim_working_set, warm_gpu_counter};

#[cfg(windows)]
#[derive(Default)]
pub(crate) struct ChildSamples {
    handles: Vec<(OwnedHandle, Option<String>)>,
    cpu_at_join: f64,
}
#[cfg(windows)]
pub(crate) type ChildMeters = Arc<Mutex<ChildSamples>>;
#[cfg(unix)]
pub(crate) type ChildMeters = Arc<Mutex<Vec<u32>>>;

#[cfg(unix)]
pub fn warm_gpu_counter() {}
pub(crate) fn register(m: &ChildMeters, child: &Child, may_use_gpu: bool) -> R<()> {
    #[cfg(unix)]
    let _ = may_use_gpu;
    #[cfg(windows)]
    {
        let handle = child_ref(child)?;
        let mut children = m.lock().unwrap();
        children.cpu_at_join += win::process_cpu(handle.as_raw_handle());
        children
            .handles
            .push((handle, may_use_gpu.then(|| format!("pid_{}_", child.id()))));
    }
    #[cfg(unix)]
    m.lock().unwrap().push(child.id());

    Ok(())
}
pub(crate) fn current_cpu() -> f64 {
    #[cfg(windows)]
    {
        win::cpu()
    }
    #[cfg(unix)]
    {
        unix::cpu()
    }
}
pub(crate) fn total_cpu(m: &ChildMeters) -> (f64, f64) {
    #[cfg(windows)]
    {
        let children = m.lock().unwrap();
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

/// What the GPU memory counter told the job meter (`metrics.gpu_dedicated_sample_peak_bytes`).
#[derive(Clone, Copy, PartialEq, Debug, Default)]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) enum GpuPeak {
    #[default]
    Unsampled,
    /// sampled only while the job used no GPU
    Idle,
    /// the job used the GPU before the counter gave its first reading: unknown, not 0
    Unread,
    Bytes(usize),
}
impl GpuPeak {
    /// A sample while the job uses the GPU; `read` is None while the counter opens or where it is missing.
    #[cfg(any(test, windows))]
    pub(crate) fn active(self, read: Option<usize>) -> Self {
        match (self, read) {
            (Self::Bytes(b), n) => Self::Bytes(n.map_or(b, |n| n.max(b))),
            (_, Some(n)) => Self::Bytes(n),
            (_, None) => Self::Unread,
        }
    }
}
#[derive(Default)]
pub(crate) struct Peaks {
    pub(crate) ram: usize,
    pub(crate) os_peak: usize,
    pub(crate) child_ram: usize,
    pub(crate) gpu_peak: GpuPeak,
}
pub(crate) fn sample(m: &mut Peaks, children: &ChildMeters, gpu: bool, gpu_active: bool) {
    #[cfg(windows)]
    {
        // SAFETY: Memory is an integer-only PROCESS_MEMORY_COUNTERS record. The current pseudo-handle and locked child handles live through each call.
        unsafe {
            let mut mem: win::Memory = std::mem::zeroed();
            mem.size = std::mem::size_of::<win::Memory>() as u32;
            if win::K32GetProcessMemoryInfo(win::GetCurrentProcess(), &mut mem, mem.size) != 0 {
                m.ram = m.ram.max(mem.current);
                m.os_peak = mem.peak;
                for (c, _) in &children.lock().unwrap().handles {
                    if win::K32GetProcessMemoryInfo(c.as_raw_handle(), &mut mem, mem.size) != 0 {
                        m.child_ram = m.child_ram.max(mem.peak)
                    }
                }
            }
        }
        if gpu {
            let children = children.lock().unwrap();
            let handles = &children.handles;
            if gpu_active || force_gpu_sample() || handles.iter().any(|(_, p)| p.is_some()) {
                m.gpu_peak = m.gpu_peak.active(win::gpu_sample(handles));
            } else if m.gpu_peak == GpuPeak::Unsampled {
                m.gpu_peak = GpuPeak::Idle;
            }
        }
    }
    #[cfg(unix)]
    {
        let _ = (children, gpu_active);
        let (self_peak, child_peak) = unix::ram_bytes();
        m.ram = m.ram.max(self_peak);
        m.os_peak = m.os_peak.max(self_peak);
        m.child_ram = m.child_ram.max(child_peak);
        if gpu {
            m.gpu_peak = GpuPeak::Idle;
        }
    }
}

// A parent job may forbid nesting. Only downgrade ERROR_ACCESS_DENIED at assignment;
// an unassigned job is closed by OwnedHandle without killing the current process.
#[cfg(any(windows, test))]
pub(crate) fn assignment_failure(err: std::io::Error) -> Result<Option<&'static str>, String> {
    if err.raw_os_error() == Some(5) {
        Ok(Some(
            "AssignProcessToJobObject: access denied (os error 5, possible nested job). Continuing with worker limits only. FormFrame Job Object CPU cap and kill-on-close are unavailable.",
        ))
    } else {
        Err(format!("AssignProcessToJobObject: {err}"))
    }
}
