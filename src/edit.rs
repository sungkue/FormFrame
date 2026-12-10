use crate::{Output, R, fail, json::*, system::child_output};
use std::{io::Write, path::Path, process::Command};

fn probe(path: &str) -> R<J> {
    let out = child_output(Command::new(crate::render_types::ffprobe()).args([
        "-v",
        "error",
        "-show_entries",
        "stream=codec_type,width,height,avg_frame_rate,duration:format=duration",
        "-of",
        "json",
        "-i",
        path,
    ]))?;
    if !out.status.success() {
        return fail(&format!(
            "ffprobe {path}: {}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    parse(&out.stdout)
}

fn stream<'a>(info: &'a J, kind: &str) -> Option<&'a J> {
    info["streams"]
        .items()
        .ok()?
        .iter()
        .find(|s| s["codec_type"].s().ok() == Some(kind))
}

fn trim(item: &J, info: &J, kind: &str) -> R<(f64, f64)> {
    let s = stream(info, kind).ok_or_else(|| format!("missing {kind} stream"))?;
    let duration = [&s["duration"], &info["format"]["duration"]]
        .into_iter()
        .find_map(|v| v.s().ok()?.parse::<f64>().ok())
        .ok_or("missing media duration")?;
    let [start, end] = if item["trim"] == J::Null {
        [0., duration]
    } else {
        item["trim"].numbers()?
    };
    if !duration.is_finite() || start < 0. || end <= start || end > duration + 0.001 {
        return fail("invalid trim for source duration");
    }
    Ok((start, end - start))
}

fn fades(item: &J, duration: f64, audio: bool) -> R<String> {
    let mut filters = String::new();
    for (field, kind) in [("fade_in_s", "in"), ("fade_out_s", "out")] {
        let len = item[field].opt_f(0.)?;
        if len > duration {
            return fail("fade exceeds segment duration");
        }
        if len > 0. {
            let start = if kind == "out" { duration - len } else { 0. };
            let prefix = if audio { "a" } else { "" };
            filters.push_str(&format!(",{prefix}fade=t={kind}:st={start}:d={len}"));
        }
    }
    Ok(filters)
}

struct Graph {
    filters: Vec<String>,
    total: f64,
    video: String,
    audio: Option<String>,
}
impl Graph {
    fn build(j: &J, media: &[J], w: usize, h: usize, fps: f64) -> R<Self> {
        let clips = j["clips"].items()?;
        let keep = j["audio_tracks"] == J::Null
            && media[..clips.len()]
                .iter()
                .any(|m| stream(m, "audio").is_some());
        let mut g = Self {
            filters: vec![],
            total: 0.,
            video: String::new(),
            audio: None,
        };
        let mut prev: f64 = 0.;
        for (i, c) in clips.iter().enumerate() {
            let (start, dur) = trim(c, &media[i], "video")?;
            let fade = fades(c, dur, false)?;
            g.filters.push(format!("[{i}:v:0]trim=start={start}:duration={dur},setpts=PTS-STARTPTS,scale={w}:{h}:force_original_aspect_ratio=decrease,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2,setsar=1,fps={fps},format=yuv444p,settb=AVTB{fade}[v{i}]"));
            if keep {
                let src = if stream(&media[i], "audio").is_some() {
                    format!(
                        "[{i}:a:0]atrim=start={start}:duration={dur},asetpts=PTS-STARTPTS,aresample=48000,aformat=channel_layouts=stereo,apad"
                    )
                } else {
                    "anullsrc=r=48000:cl=stereo".into()
                };
                g.filters.push(format!("{src},atrim=duration={dur}[a{i}]"));
            }
            let tr = &c["transition"];
            let overlap = tr["duration_s"].opt_f(0.)?;
            if *tr != J::Null && (i == 0 || overlap <= 0. || overlap >= prev.min(dur)) {
                return fail("transition duration must be shorter than both adjacent clips");
            }
            if *tr != J::Null
                && !matches!(
                    tr["type"].s()?,
                    "fade" | "dissolve" | "fadeblack" | "wipeleft" | "wiperight"
                )
            {
                return fail("unsupported edit transition");
            }
            if i == 0 {
                g.video = "v0".into();
                if keep {
                    g.audio = Some("a0".into())
                }
            } else {
                let join = if overlap > 0. {
                    format!(
                        "xfade=transition={}:duration={overlap}:offset={}",
                        tr["type"].s()?,
                        g.total - overlap
                    )
                } else {
                    format!("concat=n=2:v=1:a=0,fps={fps},settb=AVTB")
                };
                g.filters.push(format!("[{}][v{i}]{join}[cut{i}]", g.video));
                g.video = format!("cut{i}");
                if let Some(last) = &g.audio {
                    let join = if overlap > 0. {
                        format!("acrossfade=d={overlap}")
                    } else {
                        "concat=n=2:v=0:a=1".into()
                    };
                    g.filters.push(format!("[{last}][a{i}]{join}[mix{i}]"));
                    g.audio = Some(format!("mix{i}"));
                }
            }
            g.total += dur - overlap;
            prev = dur;
        }
        let mut labels = String::new();
        for (k, t) in j["audio_tracks"].list()?.iter().enumerate() {
            let i = k + clips.len();
            let (start, len) = trim(t, &media[i], "audio")?;
            let delay = t["start_s"].opt_f(0.)?;
            let available = (g.total - delay).max(0.);
            if available == 0. {
                continue;
            }
            let looping = t["loop"] == J::Bool(true);
            let dur = if looping {
                available
            } else {
                len.min(available)
            };
            let repeat = if looping && len < available {
                format!(
                    ",aloop=loop=-1:size={}",
                    (len * 48000.).round().max(1.) as usize
                )
            } else {
                String::new()
            };
            let fade = fades(t, dur, true)?;
            let vol = t["volume"].opt_f(1.)?;
            g.filters.push(format!("[{i}:a:0]atrim=start={start}:duration={len},asetpts=PTS-STARTPTS,aresample=48000,aformat=channel_layouts=stereo{repeat},atrim=duration={dur},volume={vol}{fade},adelay={}S:all=1[t{k}]",(delay*48000.).round() as usize));
            labels.push_str(&format!("[t{k}]"));
        }
        let n = labels.matches('[').count();
        if n > 0 {
            g.filters.push(format!(
                "{labels}amix=inputs={n}:normalize=0,apad,atrim=duration={}[sound]",
                g.total
            ));
            g.audio = Some("sound".into())
        }
        if n == 0 && !j["audio_tracks"].list()?.is_empty() {
            g.filters.push(format!(
                "anullsrc=r=48000:cl=stereo,atrim=duration={}[sound]",
                g.total
            ));
            g.audio = Some("sound".into());
        }
        Ok(g)
    }
}

pub fn execute(j: &J) -> R<J> {
    let clips = j["clips"].items()?;
    let tracks = j["audio_tracks"].list()?;
    let mut cmd = Command::new(crate::render_types::ffmpeg());
    cmd.args(["-nostdin", "-v", "error", "-filter_complex_threads", "1"]);
    let mut media = vec![];
    for (item, key) in clips
        .iter()
        .map(|v| (v, "video"))
        .chain(tracks.iter().map(|v| (v, "audio")))
    {
        let p = item[key].s()?;
        media.push(probe(p)?);
        cmd.args(["-threads", "1", "-i", p]);
    }
    let first = stream(&media[0], "video").ok_or("first clip lacks video")?;
    let w = j["width"].opt_u(first["width"].u()?)?;
    let h = j["height"].opt_u(first["height"].u()?)?;
    if w == 0 || h == 0 || w % 2 != 0 || h % 2 != 0 {
        return fail("edit MP4 needs positive even dimensions");
    }
    crate::render_types::dimensions(w, h)?;
    let (n, d) = first["avg_frame_rate"]
        .s()?
        .split_once('/')
        .ok_or("invalid source fps")?;
    let fps = j["fps"].opt_f(n.parse::<f64>()? / d.parse::<f64>()?)?;
    if !fps.is_finite() || fps <= 0. {
        return fail("invalid edit fps");
    }
    let graph = Graph::build(j, &media, w, h, fps)?;
    let codec = crate::render_types::codec_for(
        j["codec"].s().unwrap_or("h264"),
        w,
        h,
        crate::system::default_renderer() != "cpu",
    )?;
    let path = j["output"].s()?;
    if j["dry_run"] != J::Bool(true) {
        let out = Output::new(Path::new(path))?;
        let mut script = Output::staged(Path::new(path), "graph")?;
        script.file.write_all(graph.filters.join(";").as_bytes())?;
        script.file.flush()?;
        cmd.arg(crate::render_types::ffmpeg_filter_complex_file_flag())
            .arg(&script.tmp)
            .args(["-map", &format!("[{}]", graph.video)]);
        if let Some(label) = graph.audio {
            cmd.args(["-map", &format!("[{label}]"), "-c:a", "aac"]);
        } else {
            cmd.arg("-an");
        }
        let res = child_output(
            cmd.arg("-c:v")
                .args(codec)
                .args(["-threads", "1", "-pix_fmt", "yuv420p", "-f", "mp4", "-y"])
                .arg(&out.tmp),
        )?;
        if !res.status.success() {
            crate::render_types::invalidate_encoder_cache();
            return fail(&format!(
                "edit encoding failed: {}",
                String::from_utf8_lossy(&res.stderr)
            ));
        }
        out.finish()?;
    }
    Ok(obj([
        ("output", st(path)),
        ("encoder", st(codec[0])),
        ("width", num(w)),
        ("height", num(h)),
        ("fps", J::Num(fps)),
        ("duration_s", J::Num(graph.total)),
        ("clips", num(clips.len())),
        ("audio_tracks", num(tracks.len())),
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transition_offsets_follow_accumulated_duration() -> R<()> {
        let job =
            parse(br#"{"clips":[{},{"transition":{"type":"fadeblack","duration_s":0.2}},{}]}"#)?;
        let m = parse(br#"{"streams":[{"codec_type":"video","duration":"1"}]}"#)?;
        let g = Graph::build(&job, &[m.clone(), m.clone(), m], 64, 64, 30.)?;
        assert!(g.filters.join(";").contains("duration=0.2:offset=0.8"));
        assert_eq!(g.total, 2.8);
        Ok(())
    }
}
