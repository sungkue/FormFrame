use crate::{
    Output, R, fail,
    json::*,
    system::{adjusted, child_output},
    video::{probe, stream},
};
use std::{io::Write, path::Path, process::Command};

fn trim(item: &J, info: &J, kind: &str, field: &str) -> R<(f64, f64)> {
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
        return fail(&format!(
            "{field}.trim: invalid trim for source duration: got [{start}, {end}], source is {duration:.3} s; trim is [start_s, end_s] in seconds (not frames) with 0 <= start_s < end_s <= {duration:.3}"
        ));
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

struct EventSound {
    path: String,
    time: f64,
    volume: f64,
    trim: Option<(f64, f64)>,
    /// Request path of the event (`clips.2.events.0`) and its name, to report it when dropped.
    field: String,
    name: String,
}

/// `field` is the request path of `source` (`clips.<i>.events` or `event_audio.events`).
fn collect_events(
    source: &J,
    config: &J,
    fps: f64,
    clip: Option<(f64, f64, f64)>,
    field: &str,
    out: &mut Vec<EventSound>,
) -> R<()> {
    if *source == J::Null {
        return Ok(());
    }
    let doc = match source {
        J::Str(path) => crate::read_config(Path::new(path))?,
        _ => source.clone(),
    };
    let (events, event_fps) = match &doc {
        J::Arr(events) => (events.as_slice(), fps),
        J::Obj(_) => (doc["events"].items()?, doc["fps"].opt_f(fps)?),
        _ => return fail("invalid event source"),
    };
    if !event_fps.is_finite() || event_fps <= 0. {
        return fail("invalid event fps");
    }
    let only = if config["only_kind"] == J::Null {
        "enter"
    } else {
        config["only_kind"].s()?
    };
    if !matches!(only, "enter" | "exit" | "all") {
        return fail("invalid event kind filter");
    }
    let shorthand = config["sounds"] == J::Null;
    let sounds = if shorthand {
        config.obj()?
    } else {
        config["sounds"].obj()?
    };
    for (k, event) in events.iter().enumerate() {
        let name = ["trigger_id", "event", "id", "name"]
            .iter()
            .find_map(|key| event[*key].s().ok());
        let Some(name) = name else { continue };
        let kind = event["kind"].s().ok();
        let specific = kind.and_then(|kind| sounds.get(&format!("{name}:{kind}")));
        let sound = specific.or_else(|| {
            if shorthand && matches!(name, "events" | "only_kind" | "sounds") {
                return None;
            }
            let sound = sounds.get(name)?;
            // a sound object's own only_kind wins over event_audio.only_kind
            let only = sound["only_kind"].s().unwrap_or(only);
            (kind.is_none() || only == "all" || kind == Some(only)).then_some(sound)
        });
        let Some(sound) = sound else { continue };
        // video_s (shot events_out) is the time inside the rendered video; time_s and frame count
        // from frame 0 of the shot, which is later in the video when the shot starts past frame 0.
        let time = if event["video_s"] != J::Null {
            event["video_s"].f()?
        } else if event["time_s"] != J::Null {
            event["time_s"].f()?
        } else {
            event["frame"].f()? / event_fps
        };
        if !time.is_finite() {
            return fail("invalid event time");
        }
        let at = |t: f64| obj([("name", st(name)), ("time_s", J::Num(t))]);
        let field = format!("{field}.{k}");
        let timeline = if let Some((start, duration, offset)) = clip {
            if time < start - 1e-6 || time > start + duration + 1e-6 {
                adjusted(&field, at(time), J::Null, "outside_clip_trim");
                continue;
            }
            offset + (time - start).max(0.)
        } else if time < 0. {
            // a shot events_out event before its start_frame (negative video_s) is not in the video
            adjusted(&field, at(time), J::Null, "before_video_start");
            continue;
        } else {
            time
        };
        let (path, volume, delay, trim) = match sound {
            J::Str(path) => (path.as_str(), 1., 0., None),
            J::Obj(_) => {
                let trim = if sound["trim"] == J::Null {
                    None
                } else {
                    let [start, end] = sound["trim"].numbers()?;
                    if !start.is_finite() || !end.is_finite() || start < 0. || end <= start {
                        return fail("invalid event sound trim");
                    }
                    Some((start, end))
                };
                (
                    sound["audio"].s()?,
                    sound["volume"].opt_f(1.)?,
                    sound["delay_s"].opt_f(0.)?,
                    trim,
                )
            }
            _ => return fail("invalid event sound"),
        };
        if !volume.is_finite() || volume < 0. || !delay.is_finite() {
            return fail("invalid event sound volume or delay");
        }
        let time = timeline + delay;
        if time < 0. {
            adjusted(&field, at(time), J::Num(0.), "before_timeline_start");
        }
        out.push(EventSound {
            path: path.into(),
            time: time.max(0.),
            volume,
            trim,
            field,
            name: name.into(),
        });
    }
    Ok(())
}

struct Graph {
    filters: Vec<String>,
    total: f64,
    video: String,
    audio: Option<String>,
    sound_files: Vec<String>,
    /// Placed event sounds: trigger_id, time_s on the output timeline, audio file.
    event_sounds: Vec<J>,
    /// Output-timeline second where each clip starts (the xfade offset for clips with a transition).
    starts: Vec<f64>,
    /// Sources in the output audio: clips whose own audio stream is used, audio_tracks placed.
    clip_audio: usize,
    tracks: usize,
}
impl Graph {
    fn build(j: &J, media: &[J], w: usize, h: usize, fps: f64) -> R<Self> {
        let clips = j["clips"].items()?;
        // audio_tracks replace the clips' own audio unless keep_clip_audio mixes both.
        let clip_audio = j["audio_tracks"] == J::Null || j["keep_clip_audio"] == J::Bool(true);
        let mut g = Self {
            filters: vec![],
            total: 0.,
            video: String::new(),
            audio: None,
            sound_files: vec![],
            event_sounds: vec![],
            starts: vec![],
            clip_audio: if clip_audio {
                media[..clips.len()]
                    .iter()
                    .filter(|m| stream(m, "audio").is_some())
                    .count()
            } else {
                0
            },
            tracks: 0,
        };
        let keep = g.clip_audio > 0;
        let fit = match j["fit"].s().unwrap_or("pad") {
            "pad" => format!(
                "scale={w}:{h}:force_original_aspect_ratio=decrease,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2"
            ),
            "crop" => format!("scale={w}:{h}:force_original_aspect_ratio=increase,crop={w}:{h}"),
            "stretch" => format!("scale={w}:{h}"),
            other => {
                return fail(&format!(
                    "fit: got {other:?}; accepted: pad, crop, stretch"
                ));
            }
        };
        let mut prev: f64 = 0.;
        let mut events = Vec::new();
        for (i, c) in clips.iter().enumerate() {
            let (start, dur) = trim(c, &media[i], "video", &format!("clips[{i}]"))?;
            let fade = fades(c, dur, false)?;
            let raw = c["filter"].s().map(|f| format!("{f},")).unwrap_or_default();
            // A clip filter can change the size, so only the unfiltered source is compared.
            if j["fit"] == J::Null
                && raw.is_empty()
                && let Some(s) = stream(&media[i], "video")
                && let (Ok(iw), Ok(ih)) = (s["width"].u(), s["height"].u())
                && iw * h != ih * w
            {
                adjusted(
                    &format!("clips.{i}"),
                    nums([iw as f64, ih as f64]),
                    nums([w as f64, h as f64]),
                    "aspect_padded",
                );
            }
            g.filters.push(format!("[{i}:v:0]trim=start={start}:duration={dur},setpts=PTS-STARTPTS,{raw}{fit},setsar=1,fps={fps},format=yuv444p,settb=AVTB{fade}[v{i}]"));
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
            if !clip_audio && stream(&media[i], "audio").is_some() {
                adjusted(
                    &format!("clips.{i}"),
                    st("audio"),
                    J::Null,
                    "replaced_by_audio_tracks",
                );
            }
            let tr = &c["transition"];
            let overlap = tr["duration_s"].opt_f(0.)?;
            if *tr != J::Null && i == 0 {
                return fail(
                    "clips[0].transition: the first clip has no previous clip to blend from; move the transition to clips[1] or later",
                );
            }
            if *tr != J::Null && (overlap <= 0. || overlap >= prev.min(dur)) {
                return fail(&format!(
                    "clips[{i}].transition: transition duration must be shorter than both adjacent clips: got duration_s {overlap}, clips[{}] is {prev:.3} s and clips[{i}] is {dur:.3} s; use 0 < duration_s < {:.3}",
                    i - 1,
                    prev.min(dur)
                ));
            }
            if *tr != J::Null && (tr["type"] == J::Null) == (tr["filter"] == J::Null) {
                return fail(&format!(
                    "clips[{i}].transition: give exactly one of type (an ffmpeg xfade transition name) or filter (a raw two-input ffmpeg filter)"
                ));
            }
            let offset = if i == 0 { 0. } else { g.total - overlap };
            g.starts.push(offset);
            if j["event_audio"] != J::Null {
                collect_events(
                    &c["events"],
                    &j["event_audio"],
                    fps,
                    Some((start, dur, offset)),
                    &format!("clips.{i}.events"),
                    &mut events,
                )?;
            }
            if i == 0 {
                g.video = "v0".into();
                if keep {
                    g.audio = Some("a0".into())
                }
            } else {
                let join = if overlap > 0. {
                    match tr["filter"].s() {
                        Ok(raw) => raw.to_string(),
                        Err(_) => format!(
                            "xfade=transition={}:duration={overlap}:offset={offset}",
                            tr["type"].s()?
                        ),
                    }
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
        if j["event_audio"] != J::Null {
            collect_events(
                &j["event_audio"]["events"],
                &j["event_audio"],
                fps,
                None,
                "event_audio.events",
                &mut events,
            )?;
        }
        events.retain(|e| {
            let inside = e.time < g.total;
            if !inside {
                adjusted(
                    &e.field,
                    obj([("name", st(&e.name)), ("time_s", J::Num(e.time))]),
                    J::Null,
                    "after_timeline_end",
                );
            }
            inside
        });
        g.event_sounds = events
            .iter()
            .map(|e| {
                obj([
                    ("trigger_id", st(&e.name)),
                    ("time_s", J::Num(e.time)),
                    ("audio", st(&e.path)),
                ])
            })
            .collect();
        let mut labels = String::new();
        for (k, t) in j["audio_tracks"].list()?.iter().enumerate() {
            let i = k + clips.len();
            let (start, len) = trim(t, &media[i], "audio", &format!("audio_tracks[{k}]"))?;
            let delay = t["start_s"].opt_f(0.)?;
            let available = (g.total - delay).max(0.);
            if available == 0. {
                adjusted(
                    &format!("audio_tracks.{k}.start_s"),
                    J::Num(delay),
                    J::Null,
                    "after_timeline_end",
                );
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
            let raw = t["filter"].s().map(|f| format!(",{f}")).unwrap_or_default();
            g.filters.push(format!("[{i}:a:0]atrim=start={start}:duration={len},asetpts=PTS-STARTPTS,aresample=48000,aformat=channel_layouts=stereo{raw}{repeat},atrim=duration={dur},volume={vol}{fade},adelay={}S:all=1[t{k}]",(delay*48000.).round() as usize));
            labels.push_str(&format!("[t{k}]"));
            g.tracks += 1;
        }
        // Clip audio joins the mix when something is mixed with it (event sounds or audio_tracks).
        if (!events.is_empty() || !labels.is_empty())
            && let Some(audio) = &g.audio
        {
            labels.push_str(&format!("[{audio}]"));
        }
        if !events.is_empty() {
            for event in &events {
                if !g.sound_files.contains(&event.path) {
                    g.sound_files.push(event.path.clone());
                }
            }
            for (file_index, path) in g.sound_files.iter().enumerate() {
                let instances: Vec<_> = events
                    .iter()
                    .enumerate()
                    .filter(|(_, e)| &e.path == path)
                    .collect();
                let input = clips.len() + j["audio_tracks"].list()?.len() + file_index;
                if instances.len() > 1 {
                    let outputs: String = instances
                        .iter()
                        .map(|(i, _)| format!("[sfxsrc{i}]"))
                        .collect();
                    g.filters
                        .push(format!("[{input}:a:0]asplit={}{outputs}", instances.len()));
                }
                let split = instances.len() > 1;
                for (i, event) in instances {
                    let source = if split {
                        format!("[sfxsrc{i}]")
                    } else {
                        format!("[{input}:a:0]")
                    };
                    let trim = event
                        .trim
                        .map(|(start, end)| format!("atrim=start={start}:end={end},"))
                        .unwrap_or_default();
                    g.filters.push(format!("{source}{trim}asetpts=PTS-STARTPTS,aresample=48000,aformat=channel_layouts=stereo,volume={},adelay={}S:all=1[sfx{i}]", event.volume, (event.time * 48000.).round() as usize));
                    labels.push_str(&format!("[sfx{i}]"));
                }
            }
        }
        let n = labels.matches('[').count();
        if n > 0 {
            let dropout = if events.is_empty() {
                ""
            } else {
                ":dropout_transition=0"
            };
            g.filters.push(format!(
                "{labels}amix=inputs={n}{dropout}:normalize=0,apad,atrim=duration={}[sound]",
                g.total
            ));
            g.audio = Some("sound".into())
        }
        if n == 0 && g.audio.is_none() && !j["audio_tracks"].list()?.is_empty() {
            g.filters.push(format!(
                "anullsrc=r=48000:cl=stereo,atrim=duration={}[sound]",
                g.total
            ));
            g.audio = Some("sound".into());
        }
        // amix sums at normalize=0 (the volumes stay as given) with no limiter; this is the hook for one.
        if let Ok(raw) = j["audio_filter"].s()
            && let Some(last) = g.audio.take()
        {
            g.filters.push(format!("[{last}]{raw}[master]"));
            g.audio = Some("master".into());
        }
        Ok(g)
    }
}

pub fn execute(j: &J) -> R<J> {
    let clips = j["clips"].items()?;
    let tracks = j["audio_tracks"].list()?;
    let threads = j["threads"].opt_u(1)?.to_string();
    let mut cmd = Command::new(crate::render_types::ffmpeg());
    cmd.args(["-nostdin", "-v", "error", "-filter_complex_threads", &threads]);
    let mut media = vec![];
    for (item, key) in clips
        .iter()
        .map(|v| (v, "video"))
        .chain(tracks.iter().map(|v| (v, "audio")))
    {
        let p = item[key].s()?;
        media.push(probe(Path::new(p))?);
        cmd.args(["-threads", &threads, "-i", p]);
    }
    let first = stream(&media[0], "video").ok_or("first clip lacks video")?;
    let w = j["width"].opt_u(first["width"].u()?)?;
    let h = j["height"].opt_u(first["height"].u()?)?;
    if w == 0 || h == 0 {
        return fail(&format!("edit MP4 needs positive dimensions: got {w}x{h}"));
    }
    crate::validate::mp4_even(w, h)?;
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
    for path in &graph.sound_files {
        let info = probe(Path::new(path))?;
        if stream(&info, "audio").is_none() {
            return fail("event sound lacks audio stream");
        }
        cmd.args(["-threads", &threads, "-i", path]);
    }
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
        if let Some(label) = &graph.audio {
            cmd.args(["-map", &format!("[{label}]"), "-c:a", "aac"]);
        } else {
            cmd.arg("-an");
        }
        let res = child_output(
            cmd.arg("-c:v")
                .args(codec)
                .args(["-threads", &threads, "-pix_fmt", "yuv420p", "-f", "mp4", "-y"])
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
    let mut result = obj([
        ("output", st(path)),
        ("encoder", st(codec[0])),
        // every encoder FormFrame picks is an H.264 one but the mpeg4 fallback
        (
            "video_codec",
            st(if codec[0].contains("264") {
                "h264"
            } else {
                codec[0]
            }),
        ),
        ("width", num(w)),
        ("height", num(h)),
        ("fps", J::Num(fps)),
        ("duration_s", J::Num(graph.total)),
        ("clip_starts_s", nums(graph.starts.iter().copied())),
        ("clips", num(clips.len())),
        ("audio_tracks", num(tracks.len())),
        (
            "audio",
            obj([
                ("stream", J::Bool(graph.audio.is_some())),
                ("clip_audio", num(graph.clip_audio)),
                ("tracks", num(graph.tracks)),
                ("event_sounds", num(graph.event_sounds.len())),
            ]),
        ),
    ]);
    if j["event_audio"] != J::Null {
        result["event_sfx"] = num(graph.event_sounds.len());
        result["event_sounds"] = arr(graph.event_sounds);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn trim_and_transition_errors_name_clip_lengths_and_units() -> R<()> {
        let m = parse(br#"{"streams":[{"codec_type":"video","duration":"1"}]}"#)?;
        let err = |job: &[u8]| {
            let n = parse(job).unwrap()["clips"].items().unwrap().len();
            Graph::build(&parse(job).unwrap(), &vec![m.clone(); n], 64, 64, 30.)
                .err()
                .unwrap()
                .to_string()
        };
        let frames = err(br#"{"clips":[{},{"trim":[6,24]}]}"#);
        for part in ["clips[1].trim", "1.000 s", "seconds"] {
            assert!(frames.contains(part), "{frames}");
        }
        let long = err(br#"{"clips":[{},{"transition":{"type":"fade","duration_s":1.2}}]}"#);
        for part in ["clips[1].transition", "1.2", "clips[0] is 1.000 s"] {
            assert!(long.contains(part), "{long}");
        }
        let first = err(br#"{"clips":[{"transition":{"type":"fade","duration_s":0.2}},{}]}"#);
        assert!(first.contains("first clip has no previous clip"), "{first}");
        Ok(())
    }
    #[test]
    fn keep_clip_audio_mixes_clip_audio_with_tracks() -> R<()> {
        let clip = parse(
            br#"{"streams":[{"codec_type":"video","duration":"1"},{"codec_type":"audio","duration":"1"}]}"#,
        )?;
        let track = parse(br#"{"streams":[{"codec_type":"audio","duration":"2"}]}"#)?;
        let mix = |extra: &str| -> R<String> {
            let job = parse(format!(r#"{{"clips":[{{}},{{}}],"audio_tracks":[{{}}]{extra}}}"#).as_bytes())?;
            let media = [clip.clone(), clip.clone(), track.clone()];
            Ok(Graph::build(&job, &media, 64, 64, 30.)?.filters.join(";"))
        };
        let replaced = mix("")?;
        assert!(!replaced.contains("[a0]") && replaced.contains("[t0]amix=inputs=1:"), "{replaced}");
        let kept = mix(r#","keep_clip_audio":true"#)?;
        assert!(kept.contains("[t0][mix1]amix=inputs=2:"), "{kept}");
        Ok(())
    }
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
    #[test]
    fn event_sounds_follow_trim_and_crossfade() -> R<()> {
        let job = parse(br#"{"clips":[{"trim":[0.2,1.2],"events":[{"trigger_id":"hit","time_s":0.4},{"trigger_id":"hit","time_s":0.1}]},{"trim":[0.5,1.5],"transition":{"type":"fade","duration_s":0.2},"events":[{"trigger_id":"hit","time_s":0.7},{"trigger_id":"bell","time_s":0.8}]}],"event_audio":{"sounds":{"hit":{"audio":"hit.wav","volume":0.5,"delay_s":0.1},"bell":"bell.wav"}}}"#)?;
        let media = parse(br#"{"streams":[{"codec_type":"video","duration":"2"}]}"#)?;
        let graph = Graph::build(&job, &[media.clone(), media], 64, 64, 30.)?;
        let filters = graph.filters.join(";");
        assert_eq!(graph.event_sounds.len(), 3);
        assert!(filters.contains("asplit=2"));
        assert!(filters.contains("volume=0.5,adelay=14400S:all=1"));
        assert!(filters.contains("volume=0.5,adelay=52800S:all=1"));
        assert!(filters.contains("volume=1,adelay=52800S:all=1"));
        assert!(filters.contains("amix=inputs=3:dropout_transition=0:normalize=0"));
        Ok(())
    }

    #[test]
    fn sound_only_kind_overrides_the_event_audio_filter() -> R<()> {
        let job = parse(
            br#"{"clips":[{}],"event_audio":{"events":[
                {"trigger_id":"launch","kind":"exit","time_s":0.1},
                {"trigger_id":"launch","kind":"enter","time_s":0.2},
                {"trigger_id":"landing","kind":"enter","time_s":0.3},
                {"trigger_id":"landing","kind":"exit","time_s":0.4}],
              "sounds":{"launch":{"audio":"a.wav","only_kind":"exit"},"landing":"b.wav"}}}"#,
        )?;
        let media = parse(br#"{"streams":[{"codec_type":"video","duration":"1"}]}"#)?;
        let g = Graph::build(&job, &[media], 64, 64, 30.)?;
        let placed = g
            .event_sounds
            .iter()
            .map(|e| -> R<(String, f64, String)> {
                Ok((e["trigger_id"].s()?.into(), e["time_s"].f()?, e["audio"].s()?.into()))
            })
            .collect::<R<Vec<_>>>()?;
        assert_eq!(
            placed,
            [
                ("launch".to_string(), 0.1, "a.wav".to_string()),
                ("landing".to_string(), 0.3, "b.wav".to_string())
            ]
        );
        Ok(())
    }

    #[test]
    fn event_audio_is_audible_in_rendered_video() -> R<()> {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "formframe-edit-sfx-{}-{unique}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir)?;
        let raw = dir.join("clip.rgb");
        let clip = dir.join("clip.mp4");
        let sound = dir.join("tone.wav");
        let output = dir.join("output.mp4");
        let events = dir.join("events.json");
        std::fs::write(&raw, vec![24u8; 64 * 64 * 3 * 30])?;
        let raw_path = raw.to_str().ok_or("invalid path")?;
        let clip_path = clip.to_str().ok_or("invalid path")?;
        let sound_path = sound.to_str().ok_or("invalid path")?;
        let output_path = output.to_str().ok_or("invalid path")?;
        let mk_clip = child_output(Command::new(crate::render_types::ffmpeg()).args([
            "-nostdin", "-v", "error", "-f", "rawvideo", "-pix_fmt", "rgb24", "-s", "64x64", "-r",
            "30", "-i", raw_path, "-c:v", "mpeg4", "-pix_fmt", "yuv420p", "-y", clip_path,
        ]))?;
        if !mk_clip.status.success() {
            let _ = std::fs::remove_dir_all(&dir);
            return fail(&format!(
                "test ffmpeg: {}",
                String::from_utf8_lossy(&mk_clip.stderr)
            ));
        }
        // Pure-Rust synthetic 48 kHz 16-bit mono PCM WAV (0.1 s 1000 Hz sine wave)
        let sr = 48_000u32;
        let samples = 4_800u32;
        let data_bytes = samples * 2;
        let mut wav = Vec::with_capacity(44 + data_bytes as usize);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&sr.to_le_bytes());
        wav.extend_from_slice(&(sr * 2).to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_bytes.to_le_bytes());
        for s in 0..samples {
            let phase = std::f64::consts::TAU * 1000.0 * (s as f64 / sr as f64);
            let amp = (phase.sin() * 22_000.0).round() as i16;
            wav.extend_from_slice(&amp.to_le_bytes());
        }
        std::fs::write(&sound, wav)?;
        std::fs::write(
            &events,
            br#"{"fps":30.0,"events":[{"frame":15,"time_s":0.5,"trigger_id":"clang","kind":"enter"}]}"#,
        )?;
        let job = obj([
            ("op", st("edit")),
            (
                "clips",
                arr([
                    obj([("video", st(clip_path))]),
                    obj([("video", st(clip_path))]),
                ]),
            ),
            (
                "event_audio",
                obj([
                    ("events", st(events.to_str().ok_or("invalid path")?)),
                    ("sounds", obj([("clang", st(sound_path))])),
                ]),
            ),
            ("output", st(output_path)),
        ]);
        crate::validate::request(&job)?;
        let result = execute(&job)?;
        assert_eq!(result["event_sfx"], num(1));
        assert!(output.is_file());
        assert!(stream(&probe(Path::new(output_path))?, "audio").is_some());
        let decoded = child_output(Command::new(crate::render_types::ffmpeg()).args([
            "-nostdin",
            "-v",
            "error",
            "-i",
            output_path,
            "-map",
            "0:a:0",
            "-ac",
            "1",
            "-ar",
            "48000",
            "-f",
            "s16le",
            "-",
        ]))?;
        let _ = std::fs::remove_dir_all(&dir);
        assert!(decoded.status.success());
        let energy = |start: usize, end: usize| -> u64 {
            decoded.stdout[start * 2..end * 2]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&b| i16::from_le_bytes(b).unsigned_abs() as u64)
                .sum()
        };
        assert!(decoded.stdout.len() >= 32000 * 2);
        assert!(energy(24000, 28800) > energy(9600, 14400) + 10000);
        Ok(())
    }
}
