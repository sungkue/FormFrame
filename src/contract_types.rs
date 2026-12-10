//! Shared zero-config tuning contract: ledger, probe, shader_contract and explore speak only these types.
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

/// Inferred from render pass / blend mode when nothing is declared.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PassTag {
    OpaqueHero,
    AdditiveDirectional,
    AdditiveOmni,
    AlphaVolume,
    Background,
}

/// Empty `depth` / `mask_id` slices mean "buffer absent"; the probe then falls back to whole-frame checks.
pub struct FrameAovView<'a> {
    pub width: u32,
    pub height: u32,
    pub linear_hdr_rgba: &'a [f32],
    pub depth: &'a [f32],
    pub mask_id: &'a [u16],
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProbeViolation {
    pub code: &'static str,
    pub score: f32,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SuggestedPatch {
    pub param: String,
    pub from: f32,
    pub to: f32,
    pub reason: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProbeReport {
    pub violations: Vec<ProbeViolation>,
    /// At most 2.
    pub suggested_patches: Vec<SuggestedPatch>,
}

impl ProbeReport {
    pub fn is_ok(&self) -> bool {
        self.violations.is_empty()
    }
    /// Silent pass: `{"probe":"ok"}`; otherwise `{"probe":{CODE: score}}` plus at most 2 patches when there are any.
    pub fn to_json(&self) -> J {
        if self.is_ok() {
            return obj([("probe", st("ok"))]);
        }
        let patch = |p: &SuggestedPatch| {
            obj([
                ("param", st(&p.param)),
                ("from", J::Num(p.from as f64)),
                ("to", J::Num(p.to as f64)),
                ("reason", st(&p.reason)),
            ])
        };
        let mut out = obj([(
            "probe",
            J::Obj(
                self.violations
                    .iter()
                    .map(|v| (v.code.to_owned(), J::Num(v.score as f64)))
                    .collect(),
            ),
        )]);
        if !self.suggested_patches.is_empty() {
            out["suggested_patches"] = arr(self.suggested_patches.iter().take(2).map(patch));
        }
        out
    }
}

/// One finished single-shot render, recorded by the CLI layer after the probe ran.
#[derive(Clone, Debug, PartialEq)]
pub struct RenderAttempt {
    pub scene_key: String,
    /// Hash of the scene / shader text with numeric literals masked: changes only when structure (formula, layers, layout) changes.
    pub structure_hash: u64,
    pub params: Vec<(String, f32)>,
    /// Mean abs per-channel difference vs the previous frame of this scene, in [0,1]; None on the first render.
    pub residual: Option<f32>,
    /// Higher is better (visibility).
    pub objective: f32,
    /// Higher is worse (spill / chroma skew).
    pub side_effect: f32,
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

#[derive(Clone, Debug, PartialEq)]
pub enum LedgerVerdict {
    Proceed,
    AutoEscalateExplore { axes: Vec<String>, reason: String },
    SubJndLocked { best_step: u32, reason: String },
    OscillationLocked { best_step: u32, reason: String },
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
/// this worker overrides. Workers touching different parts of one scene never share ledger or sheet files.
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
