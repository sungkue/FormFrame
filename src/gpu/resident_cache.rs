//! `serve`-resident GPU asset store.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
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
    let (chunks, remainder) = bytes.as_chunks::<8>();
    for &c in chunks {
        let w = u64::from_le_bytes(c);
        h = mix(h ^ w, K1);
    }
    let mut tail = 0u64;
    for (i, &b) in remainder.iter().enumerate() {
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
    pub combustion_restores: u64,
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
    /// Inserts `v` (`bytes` of GPU memory); returns the value displaced under the same key.
    /// Entries of an older file version wait for `evict`: the shot being set up may use them.
    pub fn insert(&mut self, key: AssetKey, v: V, bytes: usize, now: Instant) -> Vec<V> {
        let out = self.remove_all(vec![key.clone()]);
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
    pub fn trim_after_shot(&mut self, vram: Option<(usize, usize)>, field_bytes: usize) -> Vec<V> {
        let limit = retention_limit(
            crate::system::cache_budget().gpu_resident,
            self.bytes.saturating_add(field_bytes),
            vram,
        )
        .saturating_sub(field_bytes);
        LAST_LIMIT.store(limit as u64, Ordering::Relaxed);
        self.trim(limit)
    }

    /// Removes least recently used entries until the rest hold at most `budget` bytes.
    pub fn trim(&mut self, budget: usize) -> Vec<V> {
        if self.bytes <= budget {
            return Vec::new();
        }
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

/// `FORMFRAME_CACHE_TTL_S` (default off), shared with the server's model cache.
pub fn cache_ttl() -> Duration {
    let s = std::env::var("FORMFRAME_CACHE_TTL_S")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    Duration::from_secs(s)
}

// Retain at most a quarter of dedicated VRAM. Under pressure, release enough
// idle assets to leave an eighth free for the next shot and other applications.
fn retention_limit(configured: usize, retained: usize, vram: Option<(usize, usize)>) -> usize {
    let Some((total, free)) = vram else {
        return configured;
    };
    configured
        .min(total / 4)
        .min(retained.saturating_add(free).saturating_sub(total / 8))
}
static LAST_LIMIT: AtomicU64 = AtomicU64::new(u64::MAX);
pub fn last_limit() -> Option<u64> {
    let bytes = LAST_LIMIT.load(Ordering::Relaxed);
    (bytes != u64::MAX).then_some(bytes)
}
static COMBUSTION_RESTORES: AtomicU64 = AtomicU64::new(0);
pub fn restored_combustion() {
    COMBUSTION_RESTORES.fetch_add(1, Ordering::Relaxed);
}
static HITS: AtomicU64 = AtomicU64::new(0);
static UPLOADS: AtomicU64 = AtomicU64::new(0);
static BYTES: AtomicU64 = AtomicU64::new(0);
static ENTRIES: AtomicU64 = AtomicU64::new(0);
static EVICTIONS: AtomicU64 = AtomicU64::new(0);

pub fn stats() -> ResidentStats {
    ResidentStats {
        combustion_restores: COMBUSTION_RESTORES.load(Ordering::Relaxed),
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

#[cfg(test)]
mod tests {
    #[test]
    fn gpu_retention_honors_pressure_and_the_configured_ceiling() {
        use super::retention_limit as limit;
        assert_eq!(limit(2048, 512, None), 2048);
        assert_eq!(limit(2048, 512, Some((4096, 3000))), 1024);
        assert_eq!(limit(2048, 512, Some((4096, 128))), 128);
        assert_eq!(limit(2048, 100, Some((4096, 0))), 0);
        assert_eq!(limit(0, 512, Some((4096, 3000))), 0);
    }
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
    fn modified_file_keeps_old_entry_until_evict() {
        let mut s = ResidentGpuStore::<u32>::default();
        let now = Instant::now();
        let p = temp_file(b"abc");
        let k1 = AssetKey::from_file(&p, 3).unwrap();
        s.insert(k1.clone(), 1, 1, now);
        std::fs::write(&p, b"abcdefgh").unwrap();
        let k2 = AssetKey::from_file(&p, 3).unwrap();
        assert_ne!(k1, k2);
        // both versions can belong to the shot being set up
        assert!(s.insert(k2.clone(), 2, 1, now).is_empty());
        assert_eq!(s.get(&k1, now), Some(&1));
        assert_eq!(s.evict(now, Duration::ZERO), vec![1]);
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
}
