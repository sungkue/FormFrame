use crate::{R, fail, json::*, math::*};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
mod lighting;
mod view;
pub use lighting::{EnvSource, Environment, LocalLight, LocalLights};
pub(crate) use view::NEAR;
pub use view::View;
#[derive(Clone, Copy)]
pub(crate) struct Camera {
    pub(crate) name: &'static str,
    pub(crate) projection: Option<crate::math::Projection>,
    pub(crate) r: V,
    pub(crate) u: V,
    pub(crate) back: V,
    pub(crate) center: V,
    pub(crate) ppm: f64,
    pub(crate) w: usize,
    pub(crate) h: usize,
}
fn blender(v: V) -> J {
    nums([v.0, -v.2, v.1])
}
impl Camera {
    pub(crate) fn project(&self, p: V) -> (f64, f64, f64) {
        if let Some(matrix) = &self.projection {
            return crate::math::projected(matrix, p).map_or(
                (f64::NAN, f64::NAN, f64::NAN),
                |(x, y, w)| {
                    (
                        x,
                        y,
                        if matrix[2][..3] == [0.; 3] {
                            p.dot(self.back)
                        } else {
                            1. / w
                        },
                    )
                },
            );
        }
        let d = p - self.center;
        (
            self.w as f64 / 2. + self.ppm * d.dot(self.r),
            self.h as f64 / 2. - self.ppm * d.dot(self.u),
            d.dot(self.back),
        )
    }
    pub(crate) fn calibration(&self, x: usize) -> J {
        let pp = self.ppm;
        let cx = self.w as f64 / 2.;
        let cy = self.h as f64 / 2.;
        let eye = self.center + self.back * 20.;
        let row = |v: V, t: f64| nums([v.0, v.1, v.2, t]);
        let last = nums([0., 0., 0., 1.]);
        obj([
            ("name", st(self.name)),
            ("x0", num(x)),
            ("w", num(self.w)),
            ("right", blender(self.r)),
            ("up", blender(self.u)),
            ("centre", blender(self.center)),
            ("px_per_m", J::Num(pp)),
            (
                "K_ortho",
                arr([
                    nums([pp, 0., 0., cx]),
                    nums([0., -pp, 0., cy]),
                    last.clone(),
                ]),
            ),
            (
                "world_to_camera",
                arr([
                    row(self.r, -eye.dot(self.r)),
                    row(self.u, -eye.dot(self.u)),
                    row(-self.back, eye.dot(self.back)),
                    last.clone(),
                ]),
            ),
            (
                "P_pixel",
                arr([
                    row(self.r * pp, cx - pp * self.r.dot(self.center)),
                    row(self.u * (-pp), cy + pp * self.u.dot(self.center)),
                    last,
                ]),
            ),
        ])
    }
}
#[derive(Clone, Copy)]
pub struct Style<'a> {
    pub lighting: &'a str,
    pub shading: &'a str,
}
impl<'a> Style<'a> {
    pub fn legacy() -> Self {
        Self {
            lighting: "legacy",
            shading: "flat",
        }
    }
    pub fn from(j: &'a J, shot: bool) -> Self {
        Self {
            lighting: j["lighting"].s().unwrap_or(
                if shot || matches!(j["quality"].s(), Ok("balanced" | "high")) {
                    "studio"
                } else {
                    "legacy"
                },
            ),
            shading: j["shading"].s().unwrap_or(
                if shot || matches!(j["quality"].s(), Ok("balanced" | "high")) {
                    "smooth"
                } else {
                    "flat"
                },
            ),
        }
    }
    pub fn light(self, n: V) -> f64 {
        let key = n.dot(V(-0.50, 0.75, 0.45).unit()).max(0.);
        let fill = n.dot(V(0.85, 0.25, 0.45)).max(0.);
        let rim = n.dot(V(0.35, 0.75, -0.55)).max(0.);
        let shade = match self.lighting {
            "legacy" => 0.48 + 0.52 * key,
            "dramatic" => 0.12 + 0.88 * key + 0.06 * fill + 0.32 * rim,
            _ => 0.25 + 0.10 * n.1 + 0.52 * key + 0.24 * fill + 0.18 * rim,
        };
        if self.shading == "toon" || self.lighting == "toon" {
            (shade * 4.).round().max(1.) / 4.
        } else {
            shade
        }
    }
}
#[derive(Clone, Copy)]
pub struct Lights {
    pub dir: [V; 3],
    pub color: [V; 3],
    pub intensity: [f64; 3],
    pub ambient: V,
    pub exposure: f64,
    /// Keyed film fog `[start, end, density]` (`light_keys[].fog_*`); None = the film's static `fog`.
    pub fog: Option<[f64; 3]>,
    /// Keyed bloom `[threshold, intensity]` (`light_keys[].bloom_*`); None = the film's static `bloom`.
    pub bloom: Option<[f64; 2]>,
}
pub const LIGHT_FIELDS: [[&str; 3]; 3] = [
    ["key_dir", "key_color", "key_intensity"],
    ["fill_dir", "fill_color", "fill_intensity"],
    ["rim_dir", "rim_color", "rim_intensity"],
];
/// `light_keys` fields of the film fog, in `Lights::fog` order.
pub(crate) const FOG_KEYS: [&str; 3] = ["fog_start", "fog_end", "fog_density"];
/// `light_keys` fields of the bloom, in `Lights::bloom` order.
pub(crate) const BLOOM_KEYS: [&str; 2] = ["bloom_threshold", "bloom_intensity"];
/// Keyed values between two keys; until a key first sets them they stay unset (the film's static value).
fn lerp_key<const N: usize>(a: Option<[f64; N]>, b: Option<[f64; N]>, t: f64) -> Option<[f64; N]> {
    match (a, b) {
        (Some(a), Some(b)) => Some(std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)),
        _ => a,
    }
}
/// `base` with the values a key names; a key naming only some of them needs a base for the rest.
fn key_values<const N: usize>(
    j: &J,
    names: [&str; N],
    base: Option<[f64; N]>,
) -> R<Option<[f64; N]>> {
    if names.iter().all(|k| j[*k] == J::Null) {
        return Ok(base);
    }
    let mut out = [0.; N];
    for (i, k) in names.into_iter().enumerate() {
        out[i] = match (&j[k], base) {
            (J::Null, Some(b)) => b[i],
            (J::Null, None) => {
                return fail(&format!(
                    "light_keys: {k} has no value to start from; give it in this key or set the film block it keys"
                ));
            }
            (v, _) => v.f()?,
        };
    }
    Ok(Some(out))
}
impl Lights {
    pub fn pbr_ambient(style: Style) -> f64 {
        if style.lighting == "dramatic" {
            0.33 * 0.45
        } else {
            0.33
        }
    }
    pub fn zero(exposure: f64, basis: M) -> Self {
        Self {
            dir: [
                V(-0.5, 0.75, 0.45),
                V(0.85, 0.25, 0.45),
                V(0.35, 0.75, -0.55),
            ]
            .map(|d| basis.dir(d).unit()),
            color: [V(1., 1., 1.); 3],
            intensity: [0., 0., 0.],
            ambient: V::default(),
            exposure,
            fog: None,
            bloom: None,
        }
    }
    pub fn preset(style: Style, exposure: f64, basis: M, pbr: bool) -> Self {
        let (ambient, intensity) = if pbr {
            (Self::pbr_ambient(style), [1.6, 0., 0.])
        } else {
            match style.lighting {
                "legacy" => (0.48, [0.52, 0., 0.]),
                "dramatic" => (0.12, [0.88, 0.06, 0.32]),
                _ => (0.25, [0.52, 0.24, 0.18]),
            }
        };
        Self {
            dir: [
                V(-0.5, 0.75, 0.45),
                V(0.85, 0.25, 0.45),
                V(0.35, 0.75, -0.55),
            ]
            .map(|d| basis.dir(d).unit()),
            color: [V(1., 1., 1.); 3],
            intensity,
            ambient: [ambient; 3].into(),
            exposure,
            fog: None,
            bloom: None,
        }
    }
    fn keyed(mut self, j: &J) -> R<Self> {
        for (i, [dir, color, intensity]) in LIGHT_FIELDS.iter().copied().enumerate() {
            if j[dir] != J::Null {
                self.dir[i] = V::from(j[dir].numbers::<3>()?).unit();
                if self.dir[i].len() < 0.99 {
                    return fail("zero light direction");
                }
            }
            if j[color] != J::Null {
                self.color[i] = j[color].numbers::<3>()?.into();
            }
            self.intensity[i] = j[intensity].opt_f(self.intensity[i])?;
        }
        if j["ambient"] != J::Null {
            self.ambient = j["ambient"].numbers::<3>()?.into();
        }
        self.exposure = j["exposure"].opt_f(self.exposure)?;
        self.fog = key_values(j, FOG_KEYS, self.fog)?;
        self.bloom = key_values(j, BLOOM_KEYS, self.bloom)?;
        Ok(self)
    }
    pub fn evaluate(self, keys: &[J], frame: usize) -> R<Self> {
        if keys.is_empty() {
            return Ok(self);
        }
        let next = keys.partition_point(|k| k["frame"].u().unwrap() <= frame);
        let mut a = self;
        for k in &keys[..next] {
            a = a.keyed(k)?;
        }
        let (start, curve) = if next == 0 {
            (0, &J::Null)
        } else {
            let key = &keys[next - 1];
            (key["frame"].u()?, &key["curve"])
        };
        let Some(key) = keys.get(next) else {
            return Ok(a);
        };
        let b = a.keyed(key)?;
        let t = crate::timeline::ease(
            curve,
            (frame - start) as f64 / (key["frame"].u()? - start) as f64,
        )?;
        Ok(Self {
            dir: std::array::from_fn(|i| {
                Q::default()
                    .slerp(Q::arc(a.dir[i], b.dir[i]), t)
                    .rot(a.dir[i])
                    .unit()
            }),
            color: std::array::from_fn(|i| a.color[i].lerp(b.color[i], t)),
            intensity: std::array::from_fn(|i| {
                a.intensity[i] + (b.intensity[i] - a.intensity[i]) * t
            }),
            ambient: a.ambient.lerp(b.ambient, t),
            exposure: a.exposure + (b.exposure - a.exposure) * t,
            fog: lerp_key(a.fog, b.fog, t),
            bloom: lerp_key(a.bloom, b.bloom, t),
        })
    }
    pub fn irradiance(self, n: V, visibility: f64, toon: bool) -> V {
        let mut light = self.ambient;
        for i in 0..3 {
            let mut nl = n.dot(self.dir[i]).max(0.);
            if toon {
                nl = (nl * 4.).round() / 4.;
            }
            light = light
                + self.color[i] * (self.intensity[i] * nl * if i == 0 { visibility } else { 1. });
        }
        light
    }
}
/// What a `lighting` name stands for (`tool preset`): the built-in key/fill/rim rig light_keys start from, on
/// each shading path (`pbr`). Directions are view axes (x right, y up, z toward the camera): the rig turns with
/// the camera. The atmosphere sun, when present in a shot, replaces the key.
pub(crate) fn lighting_fields(name: &str) -> R<J> {
    if !matches!(name, "legacy" | "studio" | "dramatic" | "toon") {
        return fail(&format!(
            "lighting: got {name:?}, expected legacy, studio, dramatic or toon"
        ));
    }
    let style = Style {
        lighting: name,
        shading: "smooth",
    };
    let rig = |pbr: bool| {
        let l = Lights::preset(style, 1., Tr::default().mat(), pbr);
        let mut out = obj([("ambient", nums(l.ambient.a()))]);
        for (i, [dir, color, intensity]) in LIGHT_FIELDS.iter().copied().enumerate() {
            out[dir] = nums(l.dir[i].a());
            out[color] = nums(l.color[i].a());
            out[intensity] = J::Num(l.intensity[i]);
        }
        out
    };
    Ok(obj([
        ("legacy", rig(false)),
        ("pbr", rig(true)),
        ("toon_steps", J::Num(if name == "toon" { 4. } else { 0. })),
    ]))
}
pub fn dimensions(w: usize, h: usize) -> R<()> {
    if w * h > 8_388_608 {
        return fail(&format!(
            "image exceeds 8 megapixel working frame budget: got {w}x{h} = {} pixels, limit 8388608",
            w * h
        ));
    }
    Ok(())
}
/// True when an `ffmpeg -encoders` listing has encoder `enc`.
pub(crate) fn lists_encoder(listing: &str, enc: &str) -> bool {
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
pub(crate) fn ff_cached(key: &str) -> Option<String> {
    ff_tools(); // loads the cache; must run before taking the lock (its init locks too)
    let guard = FF_CACHE.lock().ok()?;
    guard.as_ref()?[key].s().ok().map(str::to_owned)
}
pub(crate) fn ff_remember(key: &str, val: &str) {
    ff_tools();
    let bytes = {
        let mut guard = FF_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        let Some(doc) = guard.as_mut() else { return };
        doc[key] = st(val);
        doc.dump()
    };
    let _ = crate::contract_types::atomic_write(&ff_cache_file(), bytes.as_bytes());
}
/// The chosen ffmpeg's `-encoders` listing: the cached one (the PATH scan keeps it), else one run that
/// is then cached; None when ffmpeg does not run.
pub(crate) fn ff_encoders() -> Option<String> {
    if let Some(listing) = ff_cached("encoders") {
        return Some(listing);
    }
    let listing = encoders_of(ffmpeg())?;
    ff_remember("encoders", &listing);
    Some(listing)
}
/// Drops only the `h264` choice from the cross-process ffmpeg cache, so the next process re-probes the
/// h264 encoder while the tool pick and the encoder listing stay. Call when an encode with the cached
/// `h264` choice fails: the cached hardware encoder may be stale. This process keeps its pick
/// (OnceLock), so an in-process retry must name `libx264` explicitly.
pub fn invalidate_encoder_cache() {
    if let Some(J::Obj(doc)) = FF_CACHE.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        doc.remove("h264");
    }
    // the file can hold another process's newer doc: edit the one that is there
    let path = ff_cache_file();
    if let Some(J::Obj(mut doc)) = std::fs::read(&path).ok().and_then(|b| parse(&b).ok())
        && doc.remove("h264").is_some()
    {
        let _ = crate::contract_types::atomic_write(&path, J::Obj(doc).dump().as_bytes());
    }
}
pub fn ffmpeg() -> &'static Path {
    &ff_tools().0
}
pub fn ffprobe() -> &'static Path {
    &ff_tools().1
}
/// Parses `ffmpeg -version` output to choose between `-/filter_complex` (FFmpeg 7.0+ /
/// `libavfilter` major >= 10) and `-filter_complex_script` (FFmpeg < 7.0, removed in 8+/9+).
pub(crate) fn filter_complex_file_flag_from_version(version_out: &str) -> &'static str {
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
pub fn ffmpeg_filter_complex_file_flag() -> &'static str {
    static FLAG: OnceLock<&'static str> = OnceLock::new();
    *FLAG.get_or_init(|| {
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
/// `-c:v` args for `name`; `"h264"` picks the probed hardware encoder when `allow_hw` is true
/// and dimensions are at least `160x64` (hardware H.264 encoders such as NVENC reject tiny frames),
/// otherwise the software H.264 chain (`libx264` -> `h264_mf` -> `mpeg4`).
pub fn codec_for(name: &str, w: usize, h: usize, allow_hw: bool) -> R<&'static [&'static str]> {
    let query_encoders = || ff_encoders().ok_or("ffmpeg encoder query failed");
    match name {
        "h264" => {
            if !allow_hw || w < 160 || h < 64 {
                Ok(crate::gpu::resident_cache::resolve_cpu_h264_encoder())
            } else {
                Ok(crate::gpu::resident_cache::resolve_optimal_h264_encoder())
            }
        }
        "h264_nvenc" => {
            let encoders = query_encoders()?;
            if lists_encoder(&encoders, "h264_nvenc") {
                Ok(&["h264_nvenc", "-preset", "p4", "-cq", "20"])
            } else {
                fail("requested encoder 'h264_nvenc' is unavailable in ffmpeg")
            }
        }
        "h264_mf" => {
            let encoders = query_encoders()?;
            if lists_encoder(&encoders, "h264_mf") {
                Ok(&["h264_mf", "-rate_control", "quality", "-quality", "80"])
            } else {
                fail("requested encoder 'h264_mf' is unavailable in ffmpeg")
            }
        }
        "h264_videotoolbox" => {
            let encoders = query_encoders()?;
            if lists_encoder(&encoders, "h264_videotoolbox") {
                Ok(&["h264_videotoolbox", "-q:v", "65"])
            } else {
                fail("requested encoder 'h264_videotoolbox' is unavailable in ffmpeg")
            }
        }
        "libx264" => {
            let encoders = query_encoders()?;
            if lists_encoder(&encoders, "libx264") {
                Ok(&["libx264", "-crf", "20"])
            } else {
                fail("requested encoder 'libx264' is unavailable in ffmpeg")
            }
        }
        _ => Ok(&["mpeg4", "-q:v", "3"]),
    }
}
#[cfg(test)]
mod encoder_tests {
    use super::*;
    #[test]
    fn pick_ffmpeg_prefers_nvenc_then_libx264_then_first() {
        let l = |encs: &[&str]| -> String {
            encs.iter()
                .map(|e| format!(" V....D {e}  desc\n"))
                .collect()
        };
        let minimal = l(&["h264_mf", "mpeg4"]);
        let x264 = l(&["libx264"]);
        let full = l(&["libx264", "h264_nvenc"]);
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
    #[test]
    fn fog_and_bloom_keys_interpolate_from_the_base_and_need_it_when_partial() {
        let keys = vec![
            parse(br#"{"frame":0,"fog_density":0}"#).unwrap(),
            parse(br#"{"frame":10,"fog_density":1,"bloom_intensity":2}"#).unwrap(),
        ];
        let mut base = Lights::zero(1., Tr::default().mat());
        assert!(base.evaluate(&keys, 5).is_err());
        base.fog = Some([2., 12., 0.5]);
        base.bloom = Some([0.85, 0.]);
        let mid = base.evaluate(&keys, 5).unwrap();
        assert_eq!(mid.fog, Some([2., 12., 0.5]));
        assert_eq!(mid.bloom, Some([0.85, 1.]));
        assert_eq!(base.evaluate(&keys, 10).unwrap().fog, Some([2., 12., 1.]));
        // a key that names every value needs no base
        let full =
            vec![parse(br#"{"frame":0,"fog_start":1,"fog_end":9,"fog_density":3}"#).unwrap()];
        let zero = Lights::zero(1., Tr::default().mat());
        assert_eq!(zero.evaluate(&full, 4).unwrap().fog, Some([1., 9., 3.]));
        assert_eq!(zero.evaluate(&[], 4).unwrap().fog, None);
    }
    #[test]
    fn light_keys_carry_forward_omitted_directional_properties() {
        let base = Lights::preset(Style::legacy(), 1., Tr::default().mat(), true);
        let keys = vec![
            parse(br#"{"frame":0,"key_intensity":4.0}"#).unwrap(),
            parse(br#"{"frame":20,"ambient":[0.5,0.5,0.5]}"#).unwrap(),
        ];
        let at_10 = base.evaluate(&keys, 10).unwrap();
        let at_20 = base.evaluate(&keys, 20).unwrap();
        assert!((at_10.intensity[0] - 4.0).abs() < 1e-6);
        assert!((at_20.intensity[0] - 4.0).abs() < 1e-6);
        assert!((at_20.ambient.0 - 0.5).abs() < 1e-6);
    }
}
