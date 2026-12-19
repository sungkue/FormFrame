use crate::{
    R, bake_cache::BakeCache, fail, image::Image, json::*, math::V, reference::timestamps, system,
    timeline::ease,
};
use std::{
    io::Read,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::Arc,
};
pub struct Video {
    decoder: Command,
    process: Option<Child>,
    _decoder_permits: Vec<crate::parallel::Permit>,
    decoded: usize,
    image: Option<Arc<Image>>,
    size: usize,
    key: Option<Arc<DecodeKey>>,
    pub frames: Vec<usize>,
    pub count: usize,
    next: usize,
    pub panel_offset: f64,
    pub scale: (f64, f64),
    pub scaled: (usize, usize),
    pub pad: (usize, usize),
}
fn frame_map(j: &J, pts: &[f64], fps: f64) -> R<Vec<usize>> {
    let supplied = ["retime", "keys", "source_frames"]
        .iter()
        .filter(|k| j[**k] != J::Null)
        .count();
    if supplied > 1 {
        return fail("video uses one of retime, keys or source_frames");
    }
    if j["source_frames"] != J::Null {
        let values = j["source_frames"]
            .items()?
            .iter()
            .map(|v| v.f())
            .collect::<R<Vec<_>>>()?;
        if values.is_empty()
            || values.windows(2).any(|p| p[0] > p[1])
            || values
                .iter()
                .any(|v| *v < 0. || *v > (pts.len() - 1) as f64)
        {
            return fail("source_frames must be increasing within video");
        }
        return Ok(values.iter().map(|v| v.round() as usize).collect());
    }
    if supplied > 0 {
        return anchor_map(j, pts.len(), |a, b, t| {
            if a == b {
                a
            } else {
                nearest(pts, pts[a] + (pts[b] - pts[a]) * t)
            }
        });
    }
    let end = ((pts[pts.len() - 1] - pts[0]) * fps).round() as usize;
    output_frames("video comparison", end, std::mem::size_of::<usize>())?;
    Ok((0..=end)
        .map(|i| nearest(pts, pts[0] + i as f64 / fps))
        .collect())
}
pub(crate) fn anchor_map<T>(
    j: &J,
    source_len: usize,
    sample: impl Fn(usize, usize, f64) -> T,
) -> R<Vec<T>> {
    let mut pins = vec![];
    if j["retime"] != J::Null {
        let curves = j["curves"].list()?;
        let keys = j["retime"].items()?;
        if !curves.is_empty() && curves.len() + 1 != keys.len() {
            return fail("video retime needs one curve per interval");
        }
        for (i, key) in keys.iter().enumerate() {
            let p = key.items()?;
            if p.len() != 2 {
                return fail("invalid video retime key");
            }
            pins.push((p[0].u()?, p[1].u()?, curves.get(i).unwrap_or(&J::Null)))
        }
    } else {
        for key in j["keys"].items()? {
            pins.push((
                key["video_frame"].u()?,
                key["clip_frame"].u()?,
                &key["curve"],
            ))
        }
    }
    if pins.is_empty()
        || pins[0].1 != 0
        || pins.iter().any(|k| k.0 >= source_len)
        || pins.windows(2).any(|p| p[1].1 <= p[0].1 || p[1].0 < p[0].0)
    {
        return fail("video keys must advance from output zero within the source video");
    }
    output_frames(
        "video keys",
        pins[pins.len() - 1].1,
        std::mem::size_of::<T>(),
    )?;
    let mut frames = vec![sample(pins[0].0, pins[0].0, 0.)];
    for pair in pins.windows(2) {
        let (a, x, curve) = pair[0];
        let (b, y, _) = pair[1];
        for i in x + 1..=y {
            let t = ease(curve, (i - x) as f64 / (y - x) as f64)?;
            frames.push(sample(a, b, t))
        }
    }
    Ok(frames)
}
/// Output frames 0..=`last` held as one `bytes`-sized entry each: refused only past the old
/// `MAX_FRAMES` cap and then only when they exceed the working-memory budget (--mem-mb).
fn output_frames(what: &str, last: usize, bytes: usize) -> R<()> {
    if last <= crate::validate::MAX_FRAMES {
        return Ok(());
    }
    crate::dynamics::check_track_size(
        &format!("{what} (output frames)"),
        last as f64 + 1.,
        bytes,
        "lower the last output frame",
    )
}
fn nearest(pts: &[f64], t: f64) -> usize {
    let hi = pts.partition_point(|p| *p < t).min(pts.len() - 1);
    if hi > 0 && (pts[hi - 1] - t).abs() <= (pts[hi] - t).abs() {
        hi - 1
    } else {
        hi
    }
}
// Streams and source timestamps are independent of cut points. A decoded
// frame additionally depends on the decoder and the exact crop/scale filter.
#[derive(Eq, PartialEq, Hash)]
struct Source {
    path: PathBuf,
    modified: std::time::SystemTime,
    len: u64,
    digest: String,
    probe: String,
}
impl Source {
    fn key(path: &Path) -> Option<Arc<Self>> {
        let file = path.metadata().ok()?;
        // The digest streams through a bounded buffer even for multi-GB inputs.
        if !file.is_file() || path.to_str()?.contains('%') {
            return None;
        }
        Some(Arc::new(Self {
            path: path.to_owned(),
            modified: file.modified().ok()?,
            len: file.len(),
            probe: crate::media::exe_identity(crate::media::ffprobe()).ok()?,
            digest: crate::batch::sha256::hash_file(path).ok()?,
        }))
    }
    fn check(&self) -> R<()> {
        let file = self.path.metadata()?;
        if file.modified()? != self.modified || file.len() != self.len {
            return fail("media input changed during processing");
        }
        Ok(())
    }
    fn bytes(&self) -> usize {
        size_of::<Self>() + self.path.capacity() + self.digest.capacity() + self.probe.capacity()
    }
}
#[derive(Eq, PartialEq, Hash)]
struct DecodeKey {
    source: Arc<Source>,
    decoder: String,
    filter: String,
    threads: usize,
}

fn inspect(path: &Path) -> R<(J, Option<Arc<Source>>)> {
    static CACHE: BakeCache<Arc<Source>, (Vec<u8>, bool)> = BakeCache::new();
    let limit = system::cache_budget().shared;
    let Some(key) = (limit != 0).then(|| Source::key(path)).flatten() else {
        return Ok((parse(&probe_bytes(path)?)?, None));
    };
    let (cached, hit) = CACHE.get_or_bake(
        key.clone(),
        limit,
        || {
            let bytes = probe_bytes(path)?;
            let info = parse(&bytes)?;
            // A playlist can be unchanged even though its segments have changed.
            let standalone = matches!(
                info["format"]["format_name"].s().ok(),
                Some(
                    "mov,mp4,m4a,3gp,3g2,mj2"
                        | "matroska,webm"
                        | "avi"
                        | "flac"
                        | "wav"
                        | "mp3"
                        | "ogg"
                        | "png_pipe"
                        | "jpeg_pipe"
                        | "webp_pipe"
                        | "yuv4mpegpipe"
                        | "gif"
                )
            );
            key.check()?;
            Ok((bytes, standalone))
        },
        |k, (data, standalone)| {
            if *standalone {
                k.bytes() + data.capacity()
            } else {
                usize::MAX
            }
        },
    )?;
    if hit {
        key.check()?;
    }
    if cached.1 {
        system::cache_event(if hit {
            "media_probe_hit"
        } else {
            "media_probe_miss"
        });
    }
    Ok((parse(&cached.0)?, cached.1.then_some(key)))
}

/// ffprobe of `path`: `streams[]` with codec_type, width, height, avg_frame_rate, duration and
/// `format.duration`, as ffprobe's JSON.
pub(crate) fn probe(path: &Path) -> R<J> {
    Ok(inspect(path)?.0)
}
fn probe_bytes(path: &Path) -> R<Vec<u8>> {
    let out = crate::media::child_output(
        Command::new(crate::media::ffprobe())
            .args([
                "-v",
                "error",
                "-show_entries",
                "stream=codec_type,width,height,avg_frame_rate,duration:format=duration,format_name",
                "-of",
                "json",
                "-i",
            ])
            .arg(path),
    )?;
    if !out.status.success() {
        return crate::fail_hint(
            format!(
                "ffprobe {}: {}",
                path.display(),
                String::from_utf8_lossy(&out.stderr)
            ),
            crate::media::FF_HINT,
        );
    }
    Ok(out.stdout)
}
/// First stream of `kind` ("video", "audio") in a `probe` result.
pub(crate) fn stream<'a>(info: &'a J, kind: &str) -> Option<&'a J> {
    info["streams"]
        .items()
        .ok()?
        .iter()
        .find(|s| s["codec_type"].s().ok() == Some(kind))
}
impl Video {
    pub fn dimensions(path: &Path) -> R<(usize, usize)> {
        Self::dimensions_of(path, &probe(path)?)
    }
    fn dimensions_of(path: &Path, info: &J) -> R<(usize, usize)> {
        let s = stream(info, "video")
            .ok_or_else(|| format!("ffprobe {}: no video stream", path.display()))?;
        Ok((s["width"].u()?, s["height"].u()?))
    }
    pub fn open(j: &J, size: usize, fps: f64) -> R<Self> {
        Self::open_panel(j, size, fps, None)
    }
    pub fn open_panel(j: &J, size: usize, fps: f64, panel: Option<[usize; 2]>) -> R<Self> {
        let path = Path::new(j["video"].s()?);
        static TIMES: BakeCache<Arc<Source>, Vec<f64>> = BakeCache::new();
        let (info, source) = inspect(path)?;
        let pts = if let Some(key) = &source {
            let (pts, hit) = TIMES.get_or_bake(
                key.clone(),
                system::cache_budget().shared,
                || {
                    let pts = timestamps(path)?;
                    key.check()?;
                    Ok(pts)
                },
                |k, v| k.bytes() + v.capacity() * size_of::<f64>(),
            )?;
            system::cache_event(if hit {
                "media_times_hit"
            } else {
                "media_times_miss"
            });
            pts
        } else {
            Arc::new(timestamps(path)?)
        };
        let frames = frame_map(j, &pts, fps)?;
        let (w, h) = Self::dimensions_of(path, &info)?;
        let panel = panel.map(|[x, width]| [if w == width { 0 } else { x }, width]);
        let crop = if j["crop"] != J::Null {
            let a = j["crop"].items()?;
            if a.len() != 2 {
                return fail("crop needs [x0,width]");
            }
            [a[0].u()?, a[1].u()?]
        } else if let Some(bounds) = panel {
            bounds
        } else {
            match j["panel"].s().unwrap_or("full") {
                "full" => [0, w],
                v @ ("side" | "q45" | "front") => {
                    let k = match v {
                        "side" => 0,
                        "q45" => 1,
                        _ => 2,
                    };
                    [k * (w / 3) + k.min(w % 3), w / 3 + usize::from(k < w % 3)]
                }
                _ => return fail("video panel must be full/side/q45/front"),
            }
        };
        let [x, cw] = crop;
        if cw == 0 || h == 0 || x.checked_add(cw).is_none_or(|end| end > w) {
            return fail("video crop outside the image");
        }
        let ratio = size as f64 / cw.max(h) as f64;
        let sw = ((cw as f64 * ratio).round() as usize).clamp(1, size);
        let sh = ((h as f64 * ratio).round() as usize).clamp(1, size);
        let pad = ((size - sw) / 2, (size - sh) / 2);
        let filter = format!(
            "crop={cw}:{h}:{x}:0:exact=1,scale={sw}:{sh},format=rgb24,pad={size}:{size}:{}:{}",
            pad.0, pad.1
        );
        let mut decoder = Command::new(crate::media::ffmpeg());
        // Cooperate with other panels and jobs. Each added decoder lane
        // must have room for a source frame and conversion workspace.
        let frame_bytes = w.saturating_mul(h).saturating_mul(8).max(1);
        let lanes = system::mem_budget_bytes() / frame_bytes;
        let permits = crate::parallel::take_extra_permits(lanes.saturating_sub(1));
        let threads = permits.len() + 1;
        decoder
            .args([
                "-nostdin",
                "-v",
                "error",
                "-threads",
                &threads.to_string(),
                "-noautorotate",
                "-i",
            ])
            .arg(path)
            .args([
                "-map",
                "0:v:0",
                "-an",
                "-sn",
                "-filter_threads",
                "1",
                "-vf",
                &filter,
                "-threads",
                "1",
                "-fps_mode",
                "passthrough",
                "-pix_fmt",
                "rgb24",
                "-f",
                "rawvideo",
                "pipe:1",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped());
        let key = source.and_then(|source| {
            Some(Arc::new(DecodeKey {
                source,
                decoder: crate::media::exe_identity(crate::media::ffmpeg()).ok()?,
                filter,
                threads,
            }))
        });
        Ok(Self {
            decoder,
            process: None,
            _decoder_permits: permits,
            decoded: 0,
            image: None,
            size,
            key,
            frames,
            count: pts.len(),
            next: 0,
            panel_offset: panel.map_or(0., |bounds| bounds[0] as f64 - x as f64),
            scale: (sw as f64 / cw as f64, sh as f64 / h as f64),
            scaled: (sw, sh),
            pad,
        })
    }
    fn decode(&mut self, source: usize) -> R<Image> {
        if self.process.is_none() {
            self.process = Some(self.decoder.spawn().map_err(crate::media::launch_error)?);
            system::encoder(self.process.as_ref().unwrap())?;
        }
        let process = self.process.as_mut().unwrap();
        let stream = process.stdout.as_mut().ok_or("missing decoder pipe")?;
        let mut image = self
            .image
            .take()
            .and_then(Arc::into_inner)
            .unwrap_or_else(|| Image::new(self.size, self.size));
        while self.decoded <= source {
            stream
                .read_exact(&mut image.rgb)
                .map_err(|e| format!("video decode frame {}: {e}", self.decoded))?;
            self.decoded += 1;
        }
        if self.decoded == self.count && !process.wait()?.success() {
            return crate::fail_hint("video decoder failed", crate::media::FF_HINT);
        }
        Ok(image)
    }
    pub fn at(&mut self, source: usize) -> R<&Image> {
        static FRAMES: BakeCache<(Arc<DecodeKey>, usize), Image> = BakeCache::new();
        if source >= self.count || source + 1 < self.next {
            return fail("video sample outside monotone decode");
        }
        if source >= self.next {
            // Spawn FFmpeg only on the first miss. A later miss still reads
            // from the real decoder cursor, including any skipped cache hits.
            let frame = if let Some(key) = self.key.clone() {
                let (frame, hit) = FRAMES.get_or_bake(
                    (key.clone(), source),
                    system::cache_budget().shared,
                    || {
                        let frame = self.decode(source)?;
                        key.source.check()?;
                        Ok(frame)
                    },
                    |(k, _), frame| {
                        size_of::<DecodeKey>()
                            + k.source.bytes()
                            + k.filter.capacity()
                            + k.decoder.capacity()
                            + frame.rgb.capacity()
                    },
                )?;
                system::cache_event(if hit {
                    "media_frame_hit"
                } else {
                    "media_frame_miss"
                });
                frame
            } else {
                Arc::new(self.decode(source)?)
            };
            self.image = Some(frame);
            self.next = source + 1;
        }
        self.image
            .as_deref()
            .ok_or_else(|| "missing decoded video frame".into())
    }
}
impl Drop for Video {
    fn drop(&mut self) {
        if let Some(process) = &mut self.process {
            let _ = process.kill();
            let _ = process.wait();
        }
    }
}
pub fn exposure(j: &J, clip: Image, fps: f64) -> R<(Image, usize)> {
    let (ds, bounds) = if j["cameras"] != J::Null {
        let cams = crate::input_doc(j, "cameras")?;
        let panel = if let Some(name) = j["panel"].s().ok().filter(|s| *s != "full") {
            crate::stages::panel(&cams, name)?
        } else if let [single] = cams["panels"].items()? {
            single
        } else {
            return fail("select a camera panel for video exposure");
        };
        (
            crate::landmarks::video_track(j, panel["name"].s().ok())?,
            Some([panel["x0"].opt_u(0)?, panel["w"].u()?]),
        )
    } else {
        (crate::landmarks::video_track(j, None)?, None)
    };
    let mut v = Video::open_panel(j, clip.w, fps, bounds)?;
    let joints = ds["joints"].obj()?;
    let names = if j["video_joints"] == J::Null {
        joints.keys().map(String::as_str).collect()
    } else {
        j["video_joints"]
            .items()?
            .iter()
            .map(J::s)
            .collect::<R<Vec<_>>>()?
    };
    let paths = names
        .iter()
        .map(|name| ds["joints"][*name].items())
        .collect::<R<Vec<_>>>()?;
    if paths.is_empty() || paths.iter().any(|p| p.len() != v.count) {
        return fail("video trails require matching pixel tracks for every source frame");
    }
    let samples: Vec<_> = (0..v.count).collect();
    let mut sum = vec![0u32; clip.rgb.len()];
    let sz = clip.w;
    for &f in &samples {
        for (s, p) in sum.iter_mut().zip(&v.at(f)?.rgb) {
            *s += *p as u32
        }
        crate::tick()?
    }
    let mut avg = Image::new(sz, sz);
    for (p, s) in avg.rgb.iter_mut().zip(sum) {
        *p = (s / samples.len() as u32) as u8
    }
    for path in &paths {
        let mut prev = None;
        for (i, &f) in samples.iter().enumerate() {
            let pos = crate::stages::points(&path[f])?.map(|(u, y, _)| {
                (
                    u * v.scale.0 + v.pad.0 as f64,
                    y * v.scale.1 + v.pad.1 as f64,
                )
            });
            let t = i as f64 / samples.len().saturating_sub(1).max(1) as f64;
            let tint = V(45., 110., 248.)
                .lerp(V(255., 55., 68.), t)
                .a()
                .map(|c| c as u8);
            if let (Some(a), Some(b)) = (prev, pos) {
                avg.line(a, b, tint)
            }
            prev = pos
        }
    }
    if let Ok(hit) = j["hit_frame"].u() {
        let f = v.frames[hit.min(v.frames.len() - 1)];
        for path in &paths {
            if let Some((u, y, _)) = crate::stages::points(&path[f])? {
                let (x, y) = (
                    u * v.scale.0 + v.pad.0 as f64,
                    y * v.scale.1 + v.pad.1 as f64,
                );
                avg.line((x - 3., y), (x + 3., y), [255, 235, 55]);
                avg.line((x, y - 3.), (x, y + 3.), [255, 235, 55])
            }
        }
    }
    avg.label(4, 4, "H3");
    let mut both = Image::new(sz * 2, sz);
    both.paste(0, 0, &avg);
    both.paste(sz, 0, &clip);
    Ok((both, samples.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_frames_survive_retiming_but_not_replacement() -> R<()> {
        let path = std::env::temp_dir().join(format!(
            "formframe-video-{}-{}.y4m",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        // Three raw YUV frames. The replacement preserves both size and mtime.
        let write = |middle| {
            let mut bytes = b"YUV4MPEG2 W16 H16 F24:1 Ip A1:1 C420jpeg\n".to_vec();
            for gray in [24, middle, 200] {
                bytes.extend_from_slice(b"FRAME\n");
                bytes.extend([gray; 256]);
                bytes.extend([128; 128]);
            }
            std::fs::write(&path, bytes)
        };
        write(92)?;
        let modified = path.metadata()?.modified()?;
        let mut job = obj([("video", st(path.to_str().unwrap()))]);
        let first = Video::open(&job, 16, 24.)?.at(1)?.rgb.clone();
        job["source_frames"] = arr([num(1), num(2)]);
        {
            let mut cached = Video::open(&job, 16, 24.)?;
            assert_eq!(cached.at(1)?.rgb, first);
            if cached.key.is_some() && system::cache_budget().shared > 1 << 20 {
                assert!(
                    cached.process.is_none(),
                    "unchanged frame should skip decode"
                );
            }
            assert!(cached.at(2)?.rgb[0] > first[0] + 50);
            assert!(cached.at(1).is_err());
        }
        write(32)?;
        std::fs::File::options()
            .write(true)
            .open(&path)?
            .set_modified(modified)?;
        let replaced = Video::open(&job, 16, 24.)?.at(1)?.rgb.clone();
        std::fs::remove_file(path)?;
        assert_ne!(replaced, first);
        Ok(())
    }
}
