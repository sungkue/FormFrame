use crate::{R, fail, json::*, math::*};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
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
}
pub const LIGHT_FIELDS: [[&str; 3]; 3] = [
    ["key_dir", "key_color", "key_intensity"],
    ["fill_dir", "fill_color", "fill_intensity"],
    ["rim_dir", "rim_color", "rim_intensity"],
];
impl Lights {
    pub fn pbr_ambient(style: Style) -> f64 {
        if style.lighting == "dramatic" {
            0.33 * 0.45
        } else {
            0.33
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
pub fn dimensions(w: usize, h: usize) -> R<()> {
    if w * h > 8_388_608 {
        return fail("image exceeds 8 megapixel working frame budget");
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
/// `(ffmpeg, ffprobe)` chosen once per process. The first PATH ffmpeg can be a minimal build
/// without hardware encoders, so PATH is scanned for the most capable one unless
/// `FORMFRAME_FFMPEG` names it; ffprobe is its sibling when present.
fn ff_tools() -> &'static (PathBuf, PathBuf) {
    static TOOLS: OnceLock<(PathBuf, PathBuf)> = OnceLock::new();
    TOOLS.get_or_init(|| {
        let exe = |name: &str| format!("{name}{}", std::env::consts::EXE_SUFFIX);
        let ffmpeg = match std::env::var_os("FORMFRAME_FFMPEG").filter(|p| !p.is_empty()) {
            Some(p) => PathBuf::from(p),
            None => {
                let found: Vec<PathBuf> =
                    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
                        .map(|d| d.join(exe("ffmpeg")))
                        .filter(|p| p.is_file())
                        .collect();
                let listings: Vec<String> = found
                    .iter()
                    .map(|p| {
                        Command::new(p)
                            .args(["-nostdin", "-hide_banner", "-encoders"])
                            .stdin(Stdio::null())
                            .stderr(Stdio::null())
                            .output()
                            .ok()
                            .filter(|o| o.status.success())
                            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
                            .unwrap_or_default()
                    })
                    .collect();
                pick_ffmpeg(&listings).map_or_else(|| "ffmpeg".into(), |i| found[i].clone())
            }
        };
        let sibling = ffmpeg
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(|_| ffmpeg.with_file_name(exe("ffprobe")));
        let ffprobe = match sibling {
            Some(p) if p.is_file() => p,
            _ => "ffprobe".into(),
        };
        (ffmpeg, ffprobe)
    })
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
        let out = Command::new(ffmpeg())
            .args(["-nostdin", "-version"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default();
        filter_complex_file_flag_from_version(&out)
    })
}
/// `-c:v` args for `name`; `"h264"` picks the probed hardware encoder when `allow_hw` is true
/// and dimensions are at least `160x64` (hardware H.264 encoders such as NVENC reject tiny frames),
/// otherwise the software H.264 chain (`libx264` -> `h264_mf` -> `mpeg4`).
pub fn codec_for(name: &str, w: usize, h: usize, allow_hw: bool) -> R<&'static [&'static str]> {
    let query_encoders = || -> R<String> {
        let info = crate::system::child_output(Command::new(ffmpeg()).args([
            "-nostdin",
            "-hide_banner",
            "-encoders",
        ]))?;
        if !info.status.success() {
            return fail("ffmpeg encoder query failed");
        }
        Ok(String::from_utf8_lossy(&info.stdout).into_owned())
    };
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
/// `-c:v` args for `name`; `"h264"` is the auto chooser (probed hardware encoder, else libx264).
pub fn codec(name: &str) -> R<&'static [&'static str]> {
    codec_for(name, 256, 256, true)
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
