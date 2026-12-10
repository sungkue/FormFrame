//! Two-tier GLSL program cache: Tier 1 per-context VRAM map, Tier 2 on-disk program binaries.
use super::gl::{GLuint, Gl};
use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Once;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

/// Bump to invalidate every existing key and disk entry.
const FORMAT_VERSION: u32 = 1;
const MAGIC: &[u8; 4] = b"FFSC";
const HEADER_LEN: usize = 4 + 4 + 4 + 8 + 8;
const BIN_MAX_AGE: Duration = Duration::from_secs(30 * 24 * 3600);
const TMP_MAX_AGE: Duration = Duration::from_secs(3600);

static MEM_HITS: AtomicU64 = AtomicU64::new(0);
static DISK_HITS: AtomicU64 = AtomicU64::new(0);
static MISSES: AtomicU64 = AtomicU64::new(0);
static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);
static PRUNE_ONCE: Once = Once::new();

/// Process-wide counters (one GL worker thread per process), read by `shot` metrics.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ShaderCacheStats {
    pub mem_hits: u64,
    pub disk_hits: u64,
    pub misses: u64,
}

/// Tier 1: per-context map `key -> GLuint` (lives inside `Gl`, so it dies with its context).
#[derive(Default)]
pub struct ShaderCache {
    programs: HashMap<u128, GLuint>,
    owned: HashSet<GLuint>,
    driver_id: Option<String>,
}

impl ShaderCache {
    /// True when `prog` is cache-owned; `Gl::delete_program` then leaves it resident.
    pub fn owns(&self, prog: GLuint) -> bool {
        self.owned.contains(&prog)
    }

    fn insert(&mut self, key: u128, prog: GLuint) {
        self.programs.insert(key, prog);
        self.owned.insert(prog);
    }
}

fn fnv128(parts: &[&[u8]]) -> u128 {
    const PRIME: u128 = 0x0000000001000000000000000000013B;
    let mut h: u128 = 0x6c62272e07bb014262b821756295c58d;
    let mut feed = |bytes: &[u8]| {
        for &b in bytes {
            h ^= b as u128;
            h = h.wrapping_mul(PRIME);
        }
    };
    feed(&FORMAT_VERSION.to_le_bytes());
    for p in parts {
        feed(&(p.len() as u64).to_le_bytes());
        feed(p);
    }
    h
}

fn fnv64(data: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in data {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// 128-bit key over (driver id, final VS source, final FS source).
pub fn cache_key(driver_id: &str, vs: &str, fs: &str) -> u128 {
    fnv128(&[driver_id.as_bytes(), vs.as_bytes(), fs.as_bytes()])
}

fn entry_path(dir: &Path, key: u128) -> PathBuf {
    dir.join(format!("{key:032x}.bin"))
}

fn write_entry(dir: &Path, key: u128, format: u32, data: &[u8]) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let mut buf = Vec::with_capacity(HEADER_LEN + data.len());
    buf.extend_from_slice(MAGIC);
    buf.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
    buf.extend_from_slice(&format.to_le_bytes());
    buf.extend_from_slice(&(data.len() as u64).to_le_bytes());
    buf.extend_from_slice(&fnv64(data).to_le_bytes());
    buf.extend_from_slice(data);
    let n = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp = dir.join(format!("{key:032x}.{}.{n}.tmp", std::process::id()));
    let res = std::fs::write(&tmp, &buf).and_then(|_| std::fs::rename(&tmp, entry_path(dir, key)));
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    res
}

fn read_entry(dir: &Path, key: u128) -> Option<(u32, Vec<u8>)> {
    let buf = std::fs::read(entry_path(dir, key)).ok()?;
    if buf.len() < HEADER_LEN || &buf[0..4] != MAGIC {
        return None;
    }
    let u32_at = |i: usize| u32::from_le_bytes(buf[i..i + 4].try_into().unwrap());
    let u64_at = |i: usize| u64::from_le_bytes(buf[i..i + 8].try_into().unwrap());
    if u32_at(4) != FORMAT_VERSION {
        return None;
    }
    let format = u32_at(8);
    let len = usize::try_from(u64_at(12)).ok()?;
    let data = &buf[HEADER_LEN..];
    if data.len() != len || fnv64(data) != u64_at(20) {
        return None;
    }
    Some((format, data.to_vec()))
}

fn prune(dir: &Path, now: SystemTime) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let path = e.path();
        let max_age = match path.extension().and_then(|x| x.to_str()) {
            Some("bin") => BIN_MAX_AGE,
            Some("tmp") => TMP_MAX_AGE,
            _ => continue,
        };
        let age = e
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| now.duration_since(t).ok());
        if age.is_some_and(|a| a > max_age) {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn cache_dir() -> PathBuf {
    std::env::temp_dir().join("formframe-shader-cache")
}

/// Tier 1 hit -> same handle; else Tier 2 disk binary; else compile from source and store both tiers.
pub fn get_or_compile(gl: &Gl, vs: &str, fs: &str) -> Result<GLuint, String> {
    // never hold the RefCell borrow across gl.* calls (delete_program borrows it)
    let cached_driver = gl.shader_cache().borrow().driver_id.clone();
    let driver = match cached_driver {
        Some(d) => d,
        None => {
            let d = gl.driver_id();
            gl.shader_cache().borrow_mut().driver_id = Some(d.clone());
            d
        }
    };
    let key = cache_key(&driver, vs, fs);
    if let Some(&p) = gl.shader_cache().borrow().programs.get(&key) {
        MEM_HITS.fetch_add(1, Ordering::Relaxed);
        return Ok(p);
    }

    let use_disk = gl.program_binary_supported();
    let dir = cache_dir();
    if use_disk {
        PRUNE_ONCE.call_once(|| prune(&dir, SystemTime::now()));
        if let Some((fmt, data)) = read_entry(&dir, key) {
            if let Some(p) = gl.load_program_binary(fmt as _, &data) {
                DISK_HITS.fetch_add(1, Ordering::Relaxed);
                gl.shader_cache().borrow_mut().insert(key, p);
                return Ok(p);
            }
        }
    }

    MISSES.fetch_add(1, Ordering::Relaxed);
    let p = gl.compile_program_uncached(vs, fs)?;
    if use_disk {
        if let Some((fmt, data)) = gl.get_program_binary(p) {
            let _ = write_entry(&dir, key, fmt as u32, &data);
        }
    }
    gl.shader_cache().borrow_mut().insert(key, p);
    Ok(p)
}

pub fn stats() -> ShaderCacheStats {
    ShaderCacheStats {
        mem_hits: MEM_HITS.load(Ordering::Relaxed),
        disk_hits: DISK_HITS.load(Ordering::Relaxed),
        misses: MISSES.load(Ordering::Relaxed),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ff-sc-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn key_is_deterministic_and_sensitive() {
        let k = cache_key("d", "vs", "fs");
        assert_eq!(k, cache_key("d", "vs", "fs"));
        assert_ne!(k, cache_key("d", "vs", "fS"));
        assert_ne!(k, cache_key("d2", "vs", "fs"));
        assert_ne!(cache_key("d", "ab", "c"), cache_key("d", "a", "bc"));
    }

    #[test]
    fn uniform_value_change_keeps_key() {
        // uniform values are not part of the GLSL text, so identical sources -> identical key
        let fs = "uniform float u_gain; void main(){}";
        assert_eq!(
            cache_key("d", "v", fs),
            cache_key("d", "v", &fs.to_string())
        );
    }

    #[test]
    fn no_collisions_over_10k_sources() {
        let mut seen = HashSet::new();
        for i in 0..10_000 {
            assert!(seen.insert(cache_key("d", &format!("vs{i}"), &format!("fs{}", i * 7))));
        }
    }

    #[test]
    fn entry_roundtrip_and_no_tmp_left() {
        let d = tmp_dir("rt");
        write_entry(&d, 42, 0x8E21, &[1, 2, 3, 4]).unwrap();
        assert_eq!(read_entry(&d, 42), Some((0x8E21, vec![1, 2, 3, 4])));
        let tmps = std::fs::read_dir(&d)
            .unwrap()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "tmp"))
            .count();
        assert_eq!(tmps, 0);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn truncated_and_corrupt_entries_rejected() {
        let d = tmp_dir("bad");
        write_entry(&d, 1, 7, &[9; 64]).unwrap();
        let p = entry_path(&d, 1);
        let good = std::fs::read(&p).unwrap();
        std::fs::write(&p, &good[..good.len() - 5]).unwrap();
        assert_eq!(read_entry(&d, 1), None);
        let mut bad = good.clone();
        *bad.last_mut().unwrap() ^= 0xFF;
        std::fs::write(&p, &bad).unwrap();
        assert_eq!(read_entry(&d, 1), None);
        std::fs::write(&p, b"FF").unwrap();
        assert_eq!(read_entry(&d, 1), None);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn prune_removes_old_keeps_fresh() {
        let d = tmp_dir("prune");
        write_entry(&d, 1, 0, &[1]).unwrap();
        write_entry(&d, 2, 0, &[2]).unwrap();
        let old = SystemTime::now() - Duration::from_secs(31 * 24 * 3600);
        std::fs::File::options()
            .write(true)
            .open(entry_path(&d, 1))
            .unwrap()
            .set_modified(old)
            .unwrap();
        prune(&d, SystemTime::now());
        assert!(!entry_path(&d, 1).exists());
        assert!(entry_path(&d, 2).exists());
        let _ = std::fs::remove_dir_all(&d);
    }
}
