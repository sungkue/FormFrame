//! `serve`-resident GPU asset store + auto hardware H.264 encoder.
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, UNIX_EPOCH};

/// File identity + content fingerprint of the derived GPU data (`variant`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AssetKey {
    pub path: PathBuf,
    pub size: u64,
    pub mtime_ns: u128,
    pub variant: u64,
}

/// (size, mtime in ns since the epoch) of `path`; `None` when it cannot be stat'ed.
fn stat_file(path: &Path) -> Option<(u64, u128)> {
    let md = std::fs::metadata(path).ok()?;
    let mtime_ns = md
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_nanos();
    Some((md.len(), mtime_ns))
}

impl AssetKey {
    /// Stats `path` (canonicalized); `None` when it cannot be read.
    pub fn from_file(path: &Path, variant: u64) -> Option<Self> {
        let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let (size, mtime_ns) = stat_file(&path)?;
        Some(Self {
            path,
            size,
            mtime_ns,
            variant,
        })
    }
}

#[inline]
fn mix(a: u64, b: u64) -> u64 {
    let p = (a as u128).wrapping_mul(b as u128);
    (p as u64) ^ ((p >> 64) as u64)
}

/// Fast 64-bit fingerprint of raw bytes (content part of `AssetKey::variant`).
pub fn fingerprint(bytes: &[u8]) -> u64 {
    const K0: u64 = 0xa076_1d64_78bd_642f;
    const K1: u64 = 0xe703_7ed1_a0b4_28db;
    const K2: u64 = 0x8ebc_6af0_9c88_c6e3;
    let mut h = K0 ^ (bytes.len() as u64).wrapping_mul(K2);
    let mut chunks = bytes.chunks_exact(8);
    for c in &mut chunks {
        let w = u64::from_le_bytes(c.try_into().unwrap());
        h = mix(h ^ w, K1);
    }
    let mut tail = 0u64;
    for (i, &b) in chunks.remainder().iter().enumerate() {
        tail |= (b as u64) << (8 * i);
    }
    h = mix(h ^ tail, K2);
    // avalanche
    h ^= h >> 32;
    h = h.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    h ^ (h >> 29)
}

fn bytes_of<T>(data: &[T]) -> &[u8] {
    // SAFETY: only instantiated below with padding-free u32 / u64 / [f32; N] slices.
    unsafe { std::slice::from_raw_parts(data.as_ptr().cast::<u8>(), std::mem::size_of_val(data)) }
}
pub fn fingerprint_u32s(d: &[u32]) -> u64 {
    fingerprint(bytes_of(d))
}
pub fn fingerprint_u64s(d: &[u64]) -> u64 {
    fingerprint(bytes_of(d))
}
pub fn fingerprint_f32s<const N: usize>(d: &[[f32; N]]) -> u64 {
    fingerprint(bytes_of(d))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ResidentStats {
    pub hits: u64,
    pub uploads: u64,
}

struct Slot<V> {
    value: V,
    last: Instant,
    bytes: usize,
}

/// GL-free bookkeeping: callers own the GL calls and `glDelete*` whatever `insert`/`evict`/`trim`
/// return, on the GL thread, while no shot draws from them.
pub struct ResidentGpuStore<V> {
    entries: HashMap<AssetKey, Slot<V>>,
    bytes: usize,
    evictions: u64,
}

impl<V> Default for ResidentGpuStore<V> {
    fn default() -> Self {
        Self {
            entries: HashMap::new(),
            bytes: 0,
            evictions: 0,
        }
    }
}

impl<V> ResidentGpuStore<V> {
    pub fn get(&mut self, key: &AssetKey, now: Instant) -> Option<&V> {
        let e = self.entries.get_mut(key)?;
        e.last = now;
        Some(&e.value)
    }
    fn remove_all(&mut self, keys: Vec<AssetKey>) -> Vec<V> {
        let out: Vec<V> = keys
            .iter()
            .filter_map(|k| self.entries.remove(k))
            .map(|e| {
                self.bytes -= e.bytes;
                e.value
            })
            .collect();
        self.evictions += out.len() as u64;
        out
    }
    /// Inserts `v` (`bytes` of GPU memory); returns values displaced (same key, or same path with
    /// a different size/mtime).
    pub fn insert(&mut self, key: AssetKey, v: V, bytes: usize, now: Instant) -> Vec<V> {
        let stale = self
            .entries
            .keys()
            .filter(|k| k.path == key.path && k.variant == key.variant)
            .cloned()
            .collect();
        let out = self.remove_all(stale);
        self.bytes += bytes;
        self.entries.insert(
            key,
            Slot {
                value: v,
                last: now,
                bytes,
            },
        );
        out
    }
    /// Removes entries idle longer than `ttl` (`ttl == 0` disables idle expiry) or whose
    /// file changed / vanished on disk.
    pub fn evict(&mut self, now: Instant, ttl: Duration) -> Vec<V> {
        let dead = self
            .entries
            .iter()
            .filter(|(k, e)| {
                let idle = !ttl.is_zero() && now.saturating_duration_since(e.last) > ttl;
                idle || stat_file(&k.path) != Some((k.size, k.mtime_ns))
            })
            .map(|(k, _)| k.clone())
            .collect();
        self.remove_all(dead)
    }
    /// Removes least recently used entries until the rest hold at most `budget` bytes.
    pub fn trim(&mut self, budget: usize) -> Vec<V> {
        let mut by_age: Vec<(Instant, AssetKey)> = self
            .entries
            .iter()
            .map(|(k, e)| (e.last, k.clone()))
            .collect();
        by_age.sort_by_key(|(last, _)| *last);
        let mut over = self.bytes.saturating_sub(budget);
        let mut oldest = Vec::new();
        for (_, k) in by_age {
            if over == 0 {
                break;
            }
            over = over.saturating_sub(self.entries[&k].bytes);
            oldest.push(k);
        }
        self.remove_all(oldest)
    }
    pub fn drain(&mut self) -> Vec<V> {
        self.bytes = 0;
        self.entries.drain().map(|(_, e)| e.value).collect()
    }
    /// Publishes this store's size for `metrics.cache` (one GL worker per process).
    pub fn publish(&self) {
        BYTES.store(self.bytes as u64, Ordering::Relaxed);
        ENTRIES.store(self.entries.len() as u64, Ordering::Relaxed);
        EVICTIONS.store(self.evictions, Ordering::Relaxed);
    }
}

/// `FORMFRAME_CACHE_TTL_S` (default 1800 s), shared with the server's model cache.
pub fn cache_ttl() -> Duration {
    let s = std::env::var("FORMFRAME_CACHE_TTL_S")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(1800);
    Duration::from_secs(s)
}

static HITS: AtomicU64 = AtomicU64::new(0);
static UPLOADS: AtomicU64 = AtomicU64::new(0);
static BYTES: AtomicU64 = AtomicU64::new(0);
static ENTRIES: AtomicU64 = AtomicU64::new(0);
static EVICTIONS: AtomicU64 = AtomicU64::new(0);

pub fn stats() -> ResidentStats {
    ResidentStats {
        hits: HITS.load(Ordering::Relaxed),
        uploads: UPLOADS.load(Ordering::Relaxed),
    }
}
pub fn usage() -> crate::system::CacheUsage {
    crate::system::CacheUsage {
        bytes: BYTES.load(Ordering::Relaxed) as usize,
        entries: ENTRIES.load(Ordering::Relaxed) as usize,
        evictions: EVICTIONS.load(Ordering::Relaxed),
        budget: crate::system::cache_budget().gpu_resident,
    }
}
pub fn record_hit() {
    HITS.fetch_add(1, Ordering::Relaxed);
}
pub fn record_upload() {
    UPLOADS.fetch_add(1, Ordering::Relaxed);
}

const LIBX264: &[&str] = &["libx264", "-crf", "20"];

/// Candidate chain; the bool marks hardware encoders that need a real probe.
const CHAIN: &[(&[&str], bool)] = &[
    (
        &[
            "h264_nvenc",
            "-preset",
            "p4",
            "-rc",
            "vbr",
            "-cq",
            "19",
            "-b:v",
            "0",
        ] as &[&str],
        true,
    ),
    (&["h264_videotoolbox", "-q:v", "65"] as &[&str], true),
    (&["h264_qsv", "-global_quality", "20"] as &[&str], true),
    (
        &["h264_amf", "-rc", "cqp", "-qp_i", "20", "-qp_p", "20"] as &[&str],
        true,
    ),
    (LIBX264, false),
    (
        &["h264_mf", "-rate_control", "quality", "-quality", "80"] as &[&str],
        false,
    ),
];

/// Pure chooser: first candidate listed in `encoders_listing` whose `works` probe passes.
pub fn pick_h264_encoder(
    encoders_listing: &str,
    works: &mut dyn FnMut(&[&str]) -> bool,
) -> &'static [&'static str] {
    for &(args, hw) in CHAIN {
        if crate::render_types::lists_encoder(encoders_listing, args[0]) && (!hw || works(args)) {
            return args;
        }
    }
    &["mpeg4", "-q:v", "3"]
}

/// Pure software/OS chooser for `--renderer cpu` (0-VRAM) or small frames where hardware
/// encoders (such as `h264_nvenc` below ~145x49) cannot initialize.
pub fn pick_cpu_h264_encoder(encoders_listing: &str) -> &'static [&'static str] {
    for &(args, hw) in CHAIN {
        if !hw && crate::render_types::lists_encoder(encoders_listing, args[0]) {
            return args;
        }
    }
    &["mpeg4", "-q:v", "3"]
}

/// Real tiny encode; true when ffmpeg exits successfully within ~25 s.
/// Frames come raw on stdin because minimal ffmpeg builds lack the lavfi input.
fn probe_encoder(args: &[&str], any_timed_out: &mut bool) -> bool {
    let child = Command::new(crate::render_types::ffmpeg())
        .args([
            "-nostdin",
            "-hide_banner",
            "-v",
            "error",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "yuv420p",
        ])
        .args(["-s", "256x256", "-r", "30", "-i", "pipe:0"])
        .args(["-frames:v", "2", "-c:v"])
        .args(args)
        .args(["-f", "null", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut child) = child else { return false };
    let mut stdin = child.stdin.take().unwrap();
    // writer thread: a hung ffmpeg would block a direct write and defeat the timeout below
    std::thread::spawn(move || {
        let _ = stdin.write_all(&[0u8; 2 * 256 * 256 * 3 / 2]);
    });
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(st)) => return st.success(),
            Ok(None) if start.elapsed() < Duration::from_secs(25) => {
                std::thread::sleep(Duration::from_millis(20));
            }
            _ => {
                *any_timed_out = true;
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
    }
}

/// Probed once per process (real tiny encode), then cached.
pub fn resolve_optimal_h264_encoder() -> &'static [&'static str] {
    static CHOSEN: OnceLock<&'static [&'static str]> = OnceLock::new();
    CHOSEN.get_or_init(|| {
        // cross-process cache: skips the `-encoders` listing and the ~0.5 s NVENC probe
        if let Some(name) = crate::render_types::ff_cached("h264")
            && let Some(&(args, _)) = CHAIN.iter().find(|(a, _)| a[0] == name)
        {
            return args;
        }
        let out = Command::new(crate::render_types::ffmpeg())
            .args(["-nostdin", "-hide_banner", "-encoders"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output();
        match out {
            Ok(o) if o.status.success() => {
                let mut timed_out = false;
                let args = pick_h264_encoder(&String::from_utf8_lossy(&o.stdout), &mut |a| {
                    probe_encoder(a, &mut timed_out)
                });
                let is_hw = CHAIN.iter().any(|&(a, hw)| hw && a[0] == args[0]);
                if is_hw || !timed_out {
                    crate::render_types::ff_remember("h264", args[0]);
                }
                args
            }
            // ffmpeg problems surface later, at encode time.
            _ => LIBX264,
        }
    })
}

/// Cached software H.264 encoder for CPU mode (0 VRAM) and small frames.
pub fn resolve_cpu_h264_encoder() -> &'static [&'static str] {
    static CHOSEN: OnceLock<&'static [&'static str]> = OnceLock::new();
    CHOSEN.get_or_init(|| {
        let out = Command::new(crate::render_types::ffmpeg())
            .args(["-nostdin", "-hide_banner", "-encoders"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output();
        match out {
            Ok(o) if o.status.success() => {
                pick_cpu_h264_encoder(&String::from_utf8_lossy(&o.stdout))
            }
            _ => LIBX264,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    static N: AtomicUsize = AtomicUsize::new(0);

    fn temp_file(content: &[u8]) -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "ff_resident_{}_{}.bin",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed) as u64
        ));
        std::fs::write(&p, content).unwrap();
        p
    }

    fn key(path: &str, variant: u64) -> AssetKey {
        AssetKey {
            path: PathBuf::from(path),
            size: 1,
            mtime_ns: 1,
            variant,
        }
    }

    #[test]
    fn get_after_insert_hits_and_variant_misses() {
        let mut s = ResidentGpuStore::<u32>::default();
        let now = Instant::now();
        let k = AssetKey::from_file(&temp_file(b"abc"), 7).unwrap();
        assert!(s.insert(k.clone(), 5, 1, now).is_empty());
        assert_eq!(s.get(&k, now), Some(&5));
        let other = AssetKey { variant: 8, ..k };
        assert_eq!(s.get(&other, now), None);
    }

    #[test]
    fn ttl_expiry_returns_value_and_zero_disables() {
        let mut s = ResidentGpuStore::<u32>::default();
        let t0 = Instant::now();
        let k = AssetKey::from_file(&temp_file(b"abc"), 1).unwrap();
        s.insert(k.clone(), 9, 1, t0);
        let late = t0 + Duration::from_secs(1000);
        assert!(s.evict(late, Duration::ZERO).is_empty());
        assert!(s.get(&k, late).is_some());
        let later = late + Duration::from_secs(1000);
        assert_eq!(s.evict(later, Duration::from_secs(300)), vec![9]);
        assert!(s.get(&k, later).is_none());
    }

    #[test]
    fn modified_file_changes_key_and_displaces_old_entry() {
        let mut s = ResidentGpuStore::<u32>::default();
        let now = Instant::now();
        let p = temp_file(b"abc");
        let k1 = AssetKey::from_file(&p, 3).unwrap();
        s.insert(k1.clone(), 1, 1, now);
        std::fs::write(&p, b"abcdefgh").unwrap();
        let k2 = AssetKey::from_file(&p, 3).unwrap();
        assert_ne!(k1, k2);
        assert_eq!(s.insert(k2.clone(), 2, 1, now), vec![1]);
        assert!(s.get(&k1, now).is_none());
        assert_eq!(s.get(&k2, now), Some(&2));
    }

    #[test]
    fn evict_removes_deleted_file_entry() {
        let mut s = ResidentGpuStore::<u32>::default();
        let now = Instant::now();
        let p = temp_file(b"abc");
        let k = AssetKey::from_file(&p, 1).unwrap();
        s.insert(k, 4, 1, now);
        std::fs::remove_file(&p).unwrap();
        assert_eq!(s.evict(now, Duration::ZERO), vec![4]);
    }

    #[test]
    fn drain_empties_store() {
        let mut s = ResidentGpuStore::<u32>::default();
        let now = Instant::now();
        s.insert(key("a", 1), 1, 1, now);
        s.insert(key("b", 1), 2, 1, now);
        let mut d = s.drain();
        d.sort();
        assert_eq!(d, vec![1, 2]);
        assert!(s.drain().is_empty());
    }

    #[test]
    fn trim_drops_least_recently_used_until_the_bytes_fit() {
        let mut s = ResidentGpuStore::<u32>::default();
        let t0 = Instant::now();
        let at = |n: u64| t0 + Duration::from_secs(n);
        for i in 0..4 {
            s.insert(key(&format!("m{i}.glb"), 1), i as u32, 100, at(i));
        }
        // a hit refreshes the oldest entry, so the next oldest goes first
        assert_eq!(s.get(&key("m0.glb", 1), at(9)), Some(&0));
        assert!(s.trim(400).is_empty());
        let mut dropped = s.trim(250);
        dropped.sort();
        assert_eq!(dropped, vec![1, 2]);
        assert_eq!((s.bytes, s.entries.len(), s.evictions), (200, 2, 2));
        assert!(s.get(&key("m0.glb", 1), at(9)).is_some());
        assert!(s.get(&key("m3.glb", 1), at(9)).is_some());
        // an entry bigger than the whole budget does not stay
        s.insert(key("huge.glb", 1), 9, 1000, at(10));
        assert_eq!(s.trim(500).len(), 3);
        assert_eq!((s.bytes, s.entries.len()), (0, 0));
    }

    #[test]
    fn from_file_none_when_missing() {
        assert!(AssetKey::from_file(Path::new("definitely/not/here.bin"), 0).is_none());
    }

    #[test]
    fn fingerprint_properties() {
        let a: Vec<u8> = (0..1003u32).map(|i| (i * 7) as u8).collect();
        assert_eq!(fingerprint(&a), fingerprint(&a.clone()));
        let mut b = a.clone();
        b[500] ^= 1;
        assert_ne!(fingerprint(&a), fingerprint(&b));
        let mut c = a.clone();
        *c.last_mut().unwrap() ^= 1; // tail byte
        assert_ne!(fingerprint(&a), fingerprint(&c));
        assert_ne!(fingerprint(&a), fingerprint(&a[..1002]));
        assert_ne!(fingerprint(&[0u8; 8]), fingerprint(&[0u8; 9]));
    }

    fn listing(names: &[&str]) -> String {
        names
            .iter()
            .map(|n| format!(" V....D {n:<18} some codec\n"))
            .collect()
    }

    #[test]
    fn nvenc_listed_and_working() {
        let l = listing(&["libx264", "h264_nvenc"]);
        assert_eq!(pick_h264_encoder(&l, &mut |_| true)[0], "h264_nvenc");
    }

    #[test]
    fn nvenc_failing_falls_to_qsv() {
        let l = listing(&["h264_nvenc", "h264_qsv", "libx264"]);
        let r = pick_h264_encoder(&l, &mut |args| args[0] == "h264_qsv");
        assert_eq!(r[0], "h264_qsv");
    }

    #[test]
    fn no_hardware_gives_libx264_without_probe() {
        let l = listing(&["libx264", "libx264rgb", "mpeg4"]);
        let mut calls = 0;
        let r = pick_h264_encoder(&l, &mut |_| {
            calls += 1;
            true
        });
        assert_eq!(r, LIBX264);
        assert_eq!(calls, 0);
    }

    #[test]
    fn cpu_h264_skips_hardware_encoders() {
        let l = listing(&["h264_nvenc", "h264_qsv", "libx264", "h264_mf"]);
        assert_eq!(pick_cpu_h264_encoder(&l), LIBX264);
        assert_eq!(
            pick_cpu_h264_encoder(&listing(&["h264_nvenc", "h264_mf"]))[0],
            "h264_mf"
        );
        assert_eq!(pick_cpu_h264_encoder(&listing(&["h264_nvenc"]))[0], "mpeg4");
    }

    #[test]
    fn libx264rgb_is_not_libx264() {
        let r = pick_h264_encoder(&listing(&["libx264rgb", "h264_mf"]), &mut |_| true);
        assert_eq!(r[0], "h264_mf");
        let r = pick_h264_encoder(&listing(&["libx264rgb"]), &mut |_| true);
        assert_eq!(r[0], "mpeg4");
    }

    #[test]
    #[ignore = "needs ffmpeg"]
    fn resolve_is_cached() {
        let a = resolve_optimal_h264_encoder();
        let t = Instant::now();
        let b = resolve_optimal_h264_encoder();
        assert!(std::ptr::eq(a, b));
        assert!(t.elapsed() < Duration::from_millis(50));
    }
}
