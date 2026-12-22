//! FFmpeg tool discovery, persistent probe cache and encoder selection.
use crate::{R, json::*};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// True when an `ffmpeg -encoders` listing has encoder `enc`.
fn lists_encoder(listing: &str, enc: &str) -> bool {
    listing
        .lines()
        .any(|l| l.split_whitespace().nth(1) == Some(enc))
}
/// Index of the ffmpeg to use among PATH candidates' `-encoders` listings, in PATH order:
/// first with h264_nvenc, else first with libx264, else the first one.
fn pick_ffmpeg(listings: &[String]) -> Option<usize> {
    let with = |enc| listings.iter().position(|l| lists_encoder(l, enc));
    with("h264_nvenc")
        .or_else(|| with("libx264"))
        .or((!listings.is_empty()).then_some(0))
}
fn exe_name(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}
/// The `-encoders` listing of one ffmpeg; None when it does not run.
fn encoders_of(ffmpeg: &Path) -> Option<String> {
    Command::new(ffmpeg)
        .args(["-nostdin", "-hide_banner", "-encoders"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
}
/// The ffmpeg files on PATH in PATH order, each with its identity (null when unreadable).
fn path_ffmpegs() -> Vec<(PathBuf, J)> {
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
        .map(|d| d.join(exe_name("ffmpeg")))
        .filter(|p| p.is_file())
        .map(|p| {
            let id = exe_identity(&p).map_or(J::Null, |s| st(&s));
            (p, id)
        })
        .collect()
}
/// `(ffmpeg, ffprobe)` chosen once per process. The first PATH ffmpeg can be a minimal build
/// without hardware encoders, so PATH is scanned for the most capable one unless
/// `FORMFRAME_FFMPEG` names it; ffprobe is its sibling when present. The choice is cached across
/// processes, keyed on `FORMFRAME_FFMPEG` and the ordered PATH ffmpeg files with their identities, so a
/// PATH edit that leaves those files alone still hits.
fn ff_tools() -> &'static (PathBuf, PathBuf) {
    static TOOLS: OnceLock<(PathBuf, PathBuf)> = OnceLock::new();
    TOOLS.get_or_init(|| {
        let env_var = std::env::var_os("FORMFRAME_FFMPEG").filter(|p| !p.is_empty());
        let env = env_var
            .as_ref()
            .map_or(J::Null, |p| st(&p.to_string_lossy()));
        // a named FORMFRAME_FFMPEG leaves PATH out of the choice
        let found = if env_var.is_some() {
            Vec::new()
        } else {
            path_ffmpegs()
        };
        let key = arr(found
            .iter()
            .map(|(p, id)| obj([("path", st(&p.to_string_lossy())), ("id", id.clone())])));
        if let Some(doc) = std::fs::read(ff_cache_file())
            .ok()
            .and_then(|b| valid_ff_cache(&b, &env, &key, &|p| exe_identity(p).ok()))
        {
            let tools = (
                PathBuf::from(doc["ffmpeg"].s().unwrap_or("ffmpeg")),
                PathBuf::from(doc["ffprobe"].s().unwrap_or("ffprobe")),
            );
            *FF_CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Some(doc);
            return tools;
        }
        let (ffmpeg, encoders) = match env_var {
            Some(p) => (PathBuf::from(p), None),
            None => {
                let mut listings: Vec<String> = found
                    .iter()
                    .map(|(p, _)| encoders_of(p).unwrap_or_default())
                    .collect();
                match pick_ffmpeg(&listings) {
                    Some(i) => (found[i].0.clone(), Some(listings.swap_remove(i))),
                    None => ("ffmpeg".into(), None),
                }
            }
        };
        let sibling = ffmpeg
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(|_| ffmpeg.with_file_name(exe_name("ffprobe")));
        let ffprobe = match sibling {
            Some(p) if p.is_file() => p,
            _ => "ffprobe".into(),
        };
        // a bare "ffmpeg" fallback has no identity to validate later, so it is not cached
        if let Ok(id) = exe_identity(&ffmpeg) {
            let mut doc = obj([
                ("env", env),
                ("found", key),
                ("ffmpeg", st(&ffmpeg.to_string_lossy())),
                ("ffmpeg_id", st(&id)),
                ("ffprobe", st(&ffprobe.to_string_lossy())),
                (
                    "ffprobe_id",
                    exe_identity(&ffprobe).map_or(J::Null, |s| st(&s)),
                ),
            ]);
            // the scan already listed the chosen ffmpeg's encoders; `ff_encoders` reuses that listing
            if let Some(listing) = encoders.filter(|l| !l.is_empty()) {
                doc["encoders"] = st(&listing);
            }
            let _ = crate::contract_types::atomic_write(&ff_cache_file(), doc.dump().as_bytes());
            *FF_CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Some(doc);
        }
        (ffmpeg, ffprobe)
    })
}
/// `<canonical path>|<len>|<mtime unix nanos>`: identifies an external tool without hashing
/// its (possibly 200+ MB) content.
pub(crate) fn exe_identity(p: &Path) -> R<String> {
    let canon = std::fs::canonicalize(p)?;
    let meta = std::fs::metadata(&canon)?;
    let mtime = meta
        .modified()?
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    Ok(identity_string(&canon, meta.len(), mtime))
}
fn identity_string(canon: &Path, len: u64, mtime_ns: u128) -> String {
    format!("{}|{len}|{mtime_ns}", canon.display())
}
fn ff_cache_file() -> PathBuf {
    std::env::temp_dir().join("formframe-ffmpeg-cache-v2.json")
}
/// This process's copy of the cross-process ffmpeg cache; `None` when it must not be written.
static FF_CACHE: Mutex<Option<J>> = Mutex::new(None);
/// The cache doc in `bytes` when it was written for this `FORMFRAME_FFMPEG` (`env`) and the same
/// ordered PATH ffmpeg files with the same identities (`found`, `[{path, id}]`), and the chosen
/// ffmpeg/ffprobe still have the recorded identity (`id`); anything else (corrupt JSON too) misses.
fn valid_ff_cache(
    bytes: &[u8],
    env: &J,
    found: &J,
    id: &dyn Fn(&Path) -> Option<String>,
) -> Option<J> {
    let doc = parse(bytes).ok()?;
    let ff = Path::new(doc["ffmpeg"].s().ok()?);
    let fp = doc["ffprobe"].s().ok()?;
    // the temp dir can be shared (/tmp): spawn only paths this resolver itself could pick
    let resolvable = match env.s() {
        Ok(e) => ff == Path::new(e),
        Err(_) => found
            .list()
            .ok()?
            .iter()
            .any(|f| f["path"].s().is_ok_and(|p| Path::new(p) == ff)),
    } && (fp == "ffprobe"
        || Path::new(fp) == ff.with_file_name(exe_name("ffprobe")));
    let ok = resolvable
        && doc["env"] == *env
        && doc["found"] == *found
        && doc["ffmpeg_id"].s().is_ok()
        && ["ffmpeg", "ffprobe"].iter().all(|k| {
            doc[*k].s().is_ok_and(|p| {
                id(Path::new(p)).as_deref() == doc[format!("{k}_id").as_str()].s().ok()
            })
        });
    ok.then_some(doc)
}
/// A value remembered in the ffmpeg cache for the current tools (e.g. `"h264"`).
fn ff_cached(key: &str) -> Option<String> {
    ff_tools(); // loads the cache; must run before taking the lock (its init locks too)
    let guard = FF_CACHE.lock().ok()?;
    guard.as_ref()?[key].s().ok().map(str::to_owned)
}
fn ff_remember(key: &str, val: &str) {
    ff_tools();
    // Concurrent profile probes must publish their snapshots in lock order.
    let mut guard = FF_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(doc) = guard.as_mut() else { return };
    doc[key] = st(val);
    let _ = crate::contract_types::atomic_write(&ff_cache_file(), doc.dump().as_bytes());
}
/// The chosen ffmpeg's `-encoders` listing: the cached one (the PATH scan keeps it), else one run that
/// is then cached; None when ffmpeg does not run.
fn ff_encoders() -> Option<String> {
    if let Some(listing) = ff_cached("encoders") {
        return Some(listing);
    }
    let listing = encoders_of(ffmpeg())?;
    ff_remember("encoders", &listing);
    Some(listing)
}
type EncoderChoice = Mutex<Option<&'static [&'static str]>>;

fn encoder_choice(profile: EncodingProfile) -> &'static EncoderChoice {
    static QUALITY: EncoderChoice = Mutex::new(None);
    static LEGACY: EncoderChoice = Mutex::new(None);
    match profile {
        EncodingProfile::Quality => &QUALITY,
        EncodingProfile::Legacy => &LEGACY,
    }
}

/// Always take the profile lock before FF_CACHE, as in resolve_h264.
/// Forget a failed choice for both daemon retries and subsequent invocations.
pub(crate) fn invalidate_encoder_cache(profile: EncodingProfile) {
    let mut chosen = encoder_choice(profile)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    *chosen = None;
    let key = profile.cache_key();
    let mut guard = FF_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(J::Obj(doc)) = guard.as_mut() {
        doc.remove(key);
    }
    // the file can hold another process's newer doc: edit the one that is there
    let path = ff_cache_file();
    if let Some(J::Obj(mut doc)) = std::fs::read(&path).ok().and_then(|b| parse(&b).ok())
        && doc.remove(key).is_some()
    {
        let _ = crate::contract_types::atomic_write(&path, J::Obj(doc).dump().as_bytes());
    }
}
pub(crate) fn ffmpeg() -> &'static Path {
    &ff_tools().0
}
pub(crate) fn ffprobe() -> &'static Path {
    // Apply the explicit override after discovery, including on a persistent cache hit.
    static PROBE: OnceLock<PathBuf> = OnceLock::new();
    PROBE.get_or_init(|| {
        std::env::var_os("FORMFRAME_FFPROBE")
            .filter(|p| !p.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| ff_tools().1.clone())
    })
}

mod diagnostic;
pub(crate) use diagnostic::{FF_HINT, launch_error};

pub(crate) fn child_output(cmd: &mut Command) -> R<std::process::Output> {
    crate::system::child_output(cmd).map_err(|e| {
        if e.is::<std::io::Error>() {
            Box::new(launch_error(format!(
                "{}: {e}",
                cmd.get_program().to_string_lossy()
            ))) as _
        } else {
            e
        }
    })
}

#[test]
fn missing_media_executable_has_structured_hint() {
    let path = std::env::temp_dir().join(format!("absent-formframe-media-{}", std::process::id()));
    let err = child_output(&mut Command::new(&path)).unwrap_err();
    let hint = err.downcast_ref::<crate::HintError>().unwrap();
    assert!(hint.hint.contains("FORMFRAME_FFPROBE"));
    assert!(hint.hint.contains("FORMFRAME_FFMPEG"));
    assert!(hint.error.contains(&*path.to_string_lossy()));
}
/// Parses `ffmpeg -version` output to choose between `-/filter_complex` (FFmpeg 7.0+ /
/// `libavfilter` major >= 10) and `-filter_complex_script` (FFmpeg < 7.0, removed in 8+/9+).
fn filter_complex_file_flag_from_version(version_out: &str) -> &'static str {
    for line in version_out.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("libavfilter")
            && let Some(major) = rest
                .trim_start()
                .split('.')
                .next()
                .and_then(|s| s.trim().parse::<u32>().ok())
        {
            return if major >= 10 {
                "-/filter_complex"
            } else {
                "-filter_complex_script"
            };
        }
    }
    if let Some(first) = version_out.lines().next()
        && let Some(rest) = first.trim().strip_prefix("ffmpeg version ")
        && let Some(major) = rest
            .split(|c: char| !c.is_ascii_digit())
            .next()
            .filter(|s| !s.is_empty())
            .and_then(|s| s.parse::<u32>().ok())
    {
        return if major >= 7 {
            "-/filter_complex"
        } else {
            "-filter_complex_script"
        };
    }
    "-/filter_complex"
}
/// Cached filter-graph script flag for the active `ffmpeg` binary (`-/filter_complex` on 7+,
/// `-filter_complex_script` on 5/6).
pub(crate) fn ffmpeg_filter_complex_file_flag() -> &'static str {
    static FLAG: OnceLock<&'static str> = OnceLock::new();
    FLAG.get_or_init(|| {
        match ff_cached("filter_flag").as_deref() {
            Some("-/filter_complex") => return "-/filter_complex",
            Some("-filter_complex_script") => return "-filter_complex_script",
            _ => {}
        }
        let out = Command::new(ffmpeg())
            .args(["-nostdin", "-version"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default();
        let flag = filter_complex_file_flag_from_version(&out);
        ff_remember("filter_flag", flag);
        flag
    })
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum EncodingProfile {
    Quality,
    Legacy,
}

impl EncodingProfile {
    pub(crate) fn from_job(j: &J) -> Self {
        if j["encoding_profile"].s().ok() == Some("legacy") {
            // `edit` has no top-level audio and never passes -shortest
            if j["audio"] != J::Null && j["dry_run"] != J::Bool(true) {
                crate::system::input_warning(
                    "encoding_profile 'legacy' ends the audio with FFmpeg -shortest, so its length can vary between runs; 'quality' sets an exact length".into(),
                );
            }
            Self::Legacy
        } else {
            Self::Quality
        }
    }

    fn cache_key(self) -> &'static str {
        match self {
            Self::Quality => "h264_hq",
            Self::Legacy => "h264_legacy",
        }
    }

    pub(crate) fn aac(self) -> &'static [&'static str] {
        match self {
            Self::Quality => &["-c:a", "aac", "-b:a", "256k"],
            Self::Legacy => &["-c:a", "aac"],
        }
    }

    fn video(self, args: &'static [&'static str]) -> &'static [&'static str] {
        if self == Self::Quality {
            return args;
        }
        match args[0] {
            "h264_nvenc" => &[
                "h264_nvenc",
                "-preset",
                "p4",
                "-rc",
                "vbr",
                "-cq",
                "19",
                "-b:v",
                "0",
            ],
            "h264_qsv" => &["h264_qsv", "-global_quality", "20"],
            "h264_amf" => &["h264_amf", "-rc", "cqp", "-qp_i", "20", "-qp_p", "20"],
            "h264_mf" => &["h264_mf", "-rate_control", "quality", "-quality", "80"],
            "h264_videotoolbox" => &["h264_videotoolbox", "-q:v", "65"],
            "libx264" => &["libx264", "-crf", "20"],
            "mpeg4" => &["mpeg4", "-q:v", "3"],
            _ => args,
        }
    }
}

const LIBX264: &[&str] = &["libx264", "-preset", "slow", "-crf", "14"];
const NVENC: &[&str] = &[
    "h264_nvenc",
    "-preset",
    "p7",
    "-rc",
    "vbr",
    "-cq",
    "14",
    "-b:v",
    "0",
];
const MEDIA_FOUNDATION: &[&str] = &["h264_mf", "-rate_control", "quality", "-quality", "95"];
const VIDEO_TOOLBOX: &[&str] = &["h264_videotoolbox", "-q:v", "85"];
const MPEG4: &[&str] = &["mpeg4", "-q:v", "2"];

/// Candidate chain; the bool marks hardware encoders that need a real probe.
const CHAIN: &[(&[&str], bool)] = &[
    (NVENC, true),
    (VIDEO_TOOLBOX, true),
    (&["h264_qsv", "-global_quality", "14"] as &[&str], true),
    (
        &[
            "h264_amf", "-rc", "cqp", "-qp_i", "14", "-qp_p", "14", "-qp_b", "14",
        ] as &[&str],
        true,
    ),
    (LIBX264, false),
    (MEDIA_FOUNDATION, false),
];

/// Tells the job meter that `codec` runs on the GPU: the FFmpeg child does it, so no renderer reports it.
pub(crate) fn mark_encoder(codec: &[&str]) {
    if CHAIN.iter().any(|&(args, hw)| hw && args[0] == codec[0]) {
        crate::system::mark_gpu_active();
    }
}

/// Pure chooser: first candidate listed in `encoders_listing` whose `works` probe passes.
fn pick_h264_encoder(
    encoders_listing: &str,
    works: &mut dyn FnMut(&'static [&'static str]) -> bool,
) -> &'static [&'static str] {
    for &(args, hw) in CHAIN {
        if lists_encoder(encoders_listing, args[0]) && (!hw || works(args)) {
            return args;
        }
    }
    MPEG4
}

/// Pure software/OS chooser for `--renderer cpu` (0-VRAM) or small frames where hardware
/// encoders (such as `h264_nvenc` below ~145x49) cannot initialize.
fn pick_cpu_h264_encoder(encoders_listing: &str) -> &'static [&'static str] {
    pick_h264_encoder(encoders_listing, &mut |_| false)
}

/// Real tiny encode; true when ffmpeg exits successfully within ~25 s.
/// Frames come raw on stdin because minimal ffmpeg builds lack the lavfi input.
fn probe_encoder(args: &[&str], any_timed_out: &mut bool) -> bool {
    let child = Command::new(ffmpeg())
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

/// Probed once per process unless invalidated (real tiny encode), then cached. Time spent here (the probe, or the
/// wait for the daemon's warm-up thread probing) is `metrics.stages_ms.ffmpeg_probe`.
pub(crate) fn resolve_optimal_h264_encoder() -> &'static [&'static str] {
    resolve_h264(EncodingProfile::Quality)
}

fn resolve_h264(profile: EncodingProfile) -> &'static [&'static str] {
    let start = Instant::now();
    let mut cache = encoder_choice(profile)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let chosen = *cache.get_or_insert_with(|| {
        // cross-process cache: skips the `-encoders` listing and the ~0.5 s NVENC probe
        if let Some(name) = ff_cached(profile.cache_key())
            && let Some(&(args, _)) = CHAIN.iter().find(|(a, _)| a[0] == name)
        {
            return profile.video(args);
        }
        match ff_encoders() {
            Some(listing) => {
                let mut timed_out = false;
                let args = pick_h264_encoder(&listing, &mut |a| {
                    probe_encoder(profile.video(a), &mut timed_out)
                });
                let is_hw = CHAIN.iter().any(|&(a, hw)| hw && a[0] == args[0]);
                if is_hw || !timed_out {
                    ff_remember(profile.cache_key(), args[0]);
                }
                profile.video(args)
            }
            // ffmpeg problems surface later, at encode time.
            None => profile.video(LIBX264),
        }
    });
    crate::system::stage_ms("ffmpeg_probe", start);
    chosen
}

/// Cached software H.264 encoder for CPU mode (0 VRAM) and small frames.
fn resolve_cpu_h264_encoder() -> &'static [&'static str] {
    static CHOSEN: OnceLock<&'static [&'static str]> = OnceLock::new();
    let start = Instant::now();
    let chosen =
        CHOSEN.get_or_init(|| ff_encoders().map_or(LIBX264, |l| pick_cpu_h264_encoder(&l)));
    crate::system::stage_ms("ffmpeg_probe", start);
    chosen
}

/// `-c:v` args for `name`; `"h264"` picks the probed hardware encoder when `allow_hw` is true
/// and dimensions are at least `160x64` (hardware H.264 encoders such as NVENC reject tiny frames),
/// otherwise the software H.264 chain (`libx264` -> `h264_mf` -> `mpeg4`).
pub(crate) fn codec_for(
    name: &str,
    w: usize,
    h: usize,
    allow_hw: bool,
    profile: EncodingProfile,
) -> R<&'static [&'static str]> {
    let args: &'static [&str] = match name {
        "h264" if !allow_hw || w < 160 || h < 64 => {
            return Ok(profile.video(resolve_cpu_h264_encoder()));
        }
        "h264" => return Ok(resolve_h264(profile)),
        "h264_nvenc" => NVENC,
        "h264_mf" => MEDIA_FOUNDATION,
        "h264_videotoolbox" => VIDEO_TOOLBOX,
        "libx264" => LIBX264,
        _ => return Ok(profile.video(MPEG4)),
    };
    let Some(encoders) = ff_encoders() else {
        return crate::fail_hint("ffmpeg encoder query failed", FF_HINT);
    };
    if !lists_encoder(&encoders, name) {
        return crate::fail_hint(
            format!("requested encoder '{name}' is unavailable in ffmpeg"),
            FF_HINT,
        );
    }
    // Forced NVENC historically used CQ 20, distinct from automatic NVENC.
    if profile == EncodingProfile::Legacy && name == "h264_nvenc" {
        return Ok(&["h264_nvenc", "-preset", "p4", "-cq", "20"]);
    }
    Ok(profile.video(args))
}
#[cfg(test)]
mod encoder_tests {
    use super::*;
    #[test]
    fn encoding_profiles_keep_quality_defaults_and_separate_probes() {
        let quality = EncodingProfile::from_job(&obj([]));
        let legacy = EncodingProfile::from_job(&obj([("encoding_profile", st("legacy"))]));
        assert_ne!(quality.cache_key(), legacy.cache_key());
        assert_eq!(quality.aac(), &["-c:a", "aac", "-b:a", "256k"]);
        assert_eq!(legacy.aac(), &["-c:a", "aac"]);
        assert_eq!(quality.video(MPEG4), &["mpeg4", "-q:v", "2"]);
        assert_eq!(legacy.video(MPEG4), &["mpeg4", "-q:v", "3"]);
        assert_eq!(
            quality.video(LIBX264),
            &["libx264", "-preset", "slow", "-crf", "14"]
        );
        assert_eq!(legacy.video(LIBX264), &["libx264", "-crf", "20"]);
        assert_eq!(
            quality.video(NVENC),
            &[
                "h264_nvenc",
                "-preset",
                "p7",
                "-rc",
                "vbr",
                "-cq",
                "14",
                "-b:v",
                "0"
            ]
        );
        assert_eq!(
            legacy.video(NVENC),
            &[
                "h264_nvenc",
                "-preset",
                "p4",
                "-rc",
                "vbr",
                "-cq",
                "19",
                "-b:v",
                "0"
            ]
        );
    }

    #[test]
    fn pick_ffmpeg_prefers_nvenc_then_libx264_then_first() {
        let minimal = listing(&["h264_mf", "mpeg4"]);
        let x264 = listing(&["libx264"]);
        let full = listing(&["libx264", "h264_nvenc"]);
        assert_eq!(
            pick_ffmpeg(&[minimal.clone(), x264.clone(), full.clone()]),
            Some(2)
        );
        assert_eq!(pick_ffmpeg(&[minimal.clone(), x264]), Some(1));
        assert_eq!(pick_ffmpeg(&[minimal, String::new()]), Some(0));
        assert_eq!(pick_ffmpeg(&[]), None);
    }
    #[test]
    fn exe_identity_changes_with_len_or_mtime() {
        let p = Path::new("C:/ff/ffmpeg.exe");
        let base = identity_string(p, 100, 5);
        assert_ne!(base, identity_string(p, 101, 5));
        assert_ne!(base, identity_string(p, 100, 6));
        assert_eq!(base, identity_string(p, 100, 5));
    }
    #[test]
    fn ff_cache_hits_only_for_same_env_path_ffmpegs_and_tool_identity() {
        let exe = |dir: &str, n: &str| Path::new(dir).join(exe_name(n));
        let (ff, fp) = (exe("/bin", "ffmpeg"), exe("/bin", "ffprobe"));
        let ids = |len: u64, mtime: u128| {
            move |p: &Path| match p.file_stem()?.to_str()? {
                "ffmpeg" => Some(identity_string(p, len, mtime)),
                "ffprobe" => Some(identity_string(p, 7, 7)),
                _ => None,
            }
        };
        let row = |p: &Path, id: &str| obj([("path", st(&p.to_string_lossy())), ("id", st(id))]);
        let doc = |found: &J| {
            obj([
                ("env", J::Null),
                ("found", found.clone()),
                ("ffmpeg", st(&ff.to_string_lossy())),
                ("ffmpeg_id", st(&identity_string(&ff, 100, 5))),
                ("ffprobe", st(&fp.to_string_lossy())),
                ("ffprobe_id", st(&identity_string(&fp, 7, 7))),
                ("h264", st("h264_nvenc")),
            ])
            .dump()
        };
        let bin = arr([row(&ff, &identity_string(&ff, 100, 5))]);
        let d = doc(&bin);
        let b = d.as_bytes();
        assert_eq!(
            valid_ff_cache(b, &J::Null, &bin, &ids(100, 5)).unwrap()["h264"],
            st("h264_nvenc")
        );
        assert!(valid_ff_cache(b, &J::Null, &bin, &ids(101, 5)).is_none());
        assert!(valid_ff_cache(b, &J::Null, &bin, &ids(100, 6)).is_none());
        let env = st(&ff.to_string_lossy());
        assert!(valid_ff_cache(b, &env, &bin, &ids(100, 5)).is_none());
        // another ffmpeg ahead on PATH changes the key
        let usr = exe("/usr", "ffmpeg");
        let both = arr([
            row(&usr, "/usr/ffmpeg|1|1"),
            row(&ff, &identity_string(&ff, 100, 5)),
        ]);
        assert!(valid_ff_cache(b, &J::Null, &both, &ids(100, 5)).is_none());
        // a recorded ffmpeg missing from the PATH list is never spawned, even if the doc claims that list
        let elsewhere = arr([row(&usr, "/usr/ffmpeg|1|1")]);
        assert!(
            valid_ff_cache(
                doc(&elsewhere).as_bytes(),
                &J::Null,
                &elsewhere,
                &ids(100, 5)
            )
            .is_none()
        );
        assert!(valid_ff_cache(&b[..b.len() / 2], &J::Null, &bin, &ids(100, 5)).is_none());
        assert!(valid_ff_cache(b"not json", &J::Null, &bin, &ids(100, 5)).is_none());
    }
    #[test]
    fn filter_complex_file_flag_matches_ffmpeg_version() {
        assert_eq!(
            filter_complex_file_flag_from_version(
                "ffmpeg version 5.1.6\nlibavfilter      8. 44.100 /  8. 44.100\n"
            ),
            "-filter_complex_script"
        );
        assert_eq!(
            filter_complex_file_flag_from_version(
                "ffmpeg version 6.1.1-3ubuntu5\nlibavfilter      9. 12.100 /  9. 12.100\n"
            ),
            "-filter_complex_script"
        );
        assert_eq!(
            filter_complex_file_flag_from_version(
                "ffmpeg version 7.0.2\nlibavfilter     10.  1.100 / 10.  1.100\n"
            ),
            "-/filter_complex"
        );
        assert_eq!(
            filter_complex_file_flag_from_version(
                "ffmpeg version 8.0\nlibavfilter     11.  4.100 / 11.  4.100\n"
            ),
            "-/filter_complex"
        );
        assert_eq!(
            filter_complex_file_flag_from_version(
                "ffmpeg version 9.0.2 Copyright (c) 2000-2026\nlibavfilter     12.  1.102 / 12.  1.102\n"
            ),
            "-/filter_complex"
        );
        assert_eq!(
            filter_complex_file_flag_from_version(
                "ffmpeg version N-118000-gabcdef\nlibavfilter     10.  4.100 / 10.  4.100\n"
            ),
            "-/filter_complex"
        );
        assert_eq!(
            filter_complex_file_flag_from_version("ffmpeg version 6.1.1\n"),
            "-filter_complex_script"
        );
        assert_eq!(
            filter_complex_file_flag_from_version("ffmpeg version 7.1\n"),
            "-/filter_complex"
        );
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
