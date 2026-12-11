//! Shared types of probe, shader_contract, explore and the CLI fork-join layer.
use crate::R;
use crate::json::{J, arr, obj, st};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CostTier {
    UniformHot,
    SimBake,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ExpectedShape {
    SolidHero,
    DirectionalCone { min_anisotropy: f32 },
    BoundedVolume { max_spill: f32 },
    AutoPassInferred,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ParamSpec {
    pub name: String,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    pub jnd_step: f32,
    pub log_scale: bool,
    pub cost: CostTier,
    pub auto_inferred: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MaskSpec {
    pub mask_id: u16,
    pub name: String,
    pub shape: ExpectedShape,
    pub max_spill: f32,
}

/// Empty `depth` / `mask_id` slices mean "buffer absent": the measurements that need them are left out.
pub struct FrameAovView<'a> {
    pub width: u32,
    pub height: u32,
    pub linear_hdr_rgba: &'a [f32],
    pub depth: &'a [f32],
    pub mask_id: &'a [u16],
}

/// A measurement outside the range the request's `probe_thresholds` gave it; `code` is the measurement's name.
#[derive(Clone, Debug, PartialEq)]
pub struct ProbeViolation {
    pub code: &'static str,
}

/// First-frame probe of a shot (`result.probe`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProbeReport {
    /// (name, value) per measurement, 4 significant digits; one whose region this frame lacks is absent.
    pub numbers: Vec<(&'static str, f64)>,
    /// Filled only by `probe::judge`, from the request's thresholds.
    pub violations: Vec<ProbeViolation>,
    /// Threshold names with no number on this frame (they produce no code).
    pub unmeasured: Vec<String>,
}

impl ProbeReport {
    /// `{"probe":{<name>: value, .., "codes": [..], "unmeasured": [..]}}`; the two lists only when non-empty.
    pub fn to_json(&self) -> J {
        let mut p = J::Obj(
            self.numbers
                .iter()
                .map(|(k, v)| (k.to_string(), J::Num(*v)))
                .collect(),
        );
        if !self.violations.is_empty() {
            p["codes"] = arr(self.violations.iter().map(|v| st(v.code)));
        }
        if !self.unmeasured.is_empty() {
            p["unmeasured"] = arr(self.unmeasured.iter().map(|n| st(n)));
        }
        obj([("probe", p)])
    }
}

/// Probe codes the author declared intentional (`--allow` / `"intent_allow"`), matched case-insensitively.
pub fn is_allowed(code: &str, allowed_codes: &[String]) -> bool {
    allowed_codes.iter().any(|a| a.eq_ignore_ascii_case(code))
}

/// A shot's `"intent_allow"` probe codes.
pub(crate) fn intent_allow(job: &J) -> Vec<String> {
    job["intent_allow"].items().map_or_else(
        |_| Vec::new(),
        |c| {
            c.iter()
                .filter_map(|c| c.s().ok())
                .map(String::from)
                .collect()
        },
    )
}

/// Domains bind automatically: both methods default to "nothing declared", so callers fall back to inference.
pub trait TunableDomain {
    fn params(&self) -> Vec<ParamSpec> {
        Vec::new()
    }
    fn masks(&self) -> Vec<MaskSpec> {
        Vec::new()
    }
}

/// FNV-1a 64: stable across Rust versions, so it is safe for persisted keys and file names.
pub fn fnv1a64(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ *b as u64).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Parallel-worker isolation key (16 hex): scene stem + explicit `--scope`, else the sorted names of the params
/// this worker overrides. Workers touching different parts of one scene never share explore sheets or cells.
pub fn shard_id_hex(scene_stem: &str, scope: Option<&str>, axes: &[String]) -> String {
    let mut axes = axes.to_vec();
    axes.sort();
    axes.dedup();
    let key = match scope {
        Some(s) => format!("{scene_stem}\0scope\0{s}"),
        None => format!("{scene_stem}\0axes\0{}", axes.join("\0")),
    };
    format!("{:016x}", fnv1a64(key.as_bytes()))
}

/// Non-destructive scene edit: dotted param paths and their values, exported instead of rewriting scene.json.
#[derive(Clone, Debug, PartialEq)]
pub struct PatchFragment {
    pub scope: String,
    pub params: Vec<(String, J)>,
}

impl PatchFragment {
    pub fn to_json(&self) -> J {
        J::Obj(
            [
                ("scope".to_string(), st(&self.scope)),
                (
                    "params".to_string(),
                    J::Obj(self.params.iter().cloned().collect()),
                ),
            ]
            .into_iter()
            .collect(),
        )
    }
    pub fn from_json(j: &J) -> R<Self> {
        Ok(Self {
            scope: j["scope"].s()?.to_string(),
            params: j["params"]
                .obj()?
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
        })
    }
}

/// Retry delay for attempt `n` (0-based): 5, 10, 20, then 40 ms.
pub fn backoff_ms(n: u32) -> u64 {
    5 << n.min(3)
}

/// Writes to `<path>.<pid>.<nanos>.<seq>.tmp` then renames over `path`, retrying the rename 8x with `backoff_ms`.
/// Concurrent writers never leave a torn file (last writer wins).
pub fn atomic_write(path: &Path, bytes: &[u8]) -> R<()> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    // Threads of one process can share a nanosecond; the counter keeps their temp names apart.
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(".{}.{nanos}.{seq}.tmp", std::process::id()));
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, bytes)?;
    let mut res = std::fs::rename(&tmp, path);
    for n in 0..8 {
        if res.is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(backoff_ms(n)));
        res = std::fs::rename(&tmp, path);
    }
    let Err(e) = res else { return Ok(()) };
    // Windows refuses a rename over a file another process holds open; the direct overwrite trades tear-safety for not losing the write.
    let res = if e.kind() == std::io::ErrorKind::PermissionDenied {
        std::fs::write(path, bytes)
    } else {
        Err(e)
    };
    let _ = std::fs::remove_file(&tmp);
    res.map_err(|e| format!("atomic_write {}: {e}", path.display()).into())
}
