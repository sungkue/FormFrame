use crate::{
    Output, R, fail,
    json::*,
    media::child_output,
    motion_diff::round2,
    system::adjusted,
    video::{probe, stream},
};
use std::{
    io::Write,
    path::{Path, PathBuf},
    process::Command,
};

/// A clip's picture: a media file, or a still (picture file or flat sRGB colour) held `duration_s`.
enum Picture<'a> {
    Video(&'a str),
    Image(&'a str, f64),
    Color([u8; 3], f64),
}
impl<'a> Picture<'a> {
    fn parse(c: &'a J, i: usize) -> R<Self> {
        match (&c["video"], &c["image"], &c["color"], &c["duration_s"]) {
            (J::Str(p), J::Null, J::Null, J::Null) => Ok(Self::Video(p)),
            (J::Null, J::Str(p), J::Null, J::Num(d)) if *d > 0. => Ok(Self::Image(p, *d)),
            (J::Null, J::Null, J::Arr(_), J::Num(d)) if *d > 0. => {
                Ok(Self::Color(c["color"].numbers::<3>()?.map(|x| x as u8), *d))
            }
            _ => fail(&format!(
                "clips[{i}]: give exactly one of video (a media file), image (a picture file) or color ([r,g,b] 0..255); image and color also need duration_s (seconds > 0), video takes none"
            )),
        }
    }
}

/// The probe of a still clip: one video stream of `w`x`h` px lasting `d` s.
fn still(w: usize, h: usize, d: f64) -> J {
    obj([(
        "streams",
        arr([obj([
            ("codec_type", st("video")),
            ("width", num(w)),
            ("height", num(h)),
            ("duration", st(&d.to_string())),
        ])]),
    )])
}

/// Transition names that say what they look like, and the xfade transitions that draw them.
const ALIASES: [(&str, &str); 7] = [
    ("crossfade", "fade"),
    ("dip_black", "fadeblack"),
    ("dip_white", "fadewhite"),
    ("push_left", "slideleft"),
    ("push_right", "slideright"),
    ("push_up", "slideup"),
    ("push_down", "slidedown"),
];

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

/// A row of `result.audio_sources`.
struct Source {
    /// Request path: `clips.<i>`, `audio_tracks.<k>`, or an event's `field`.
    from: String,
    start: f64,
    len: SourceLen,
    volume: f64,
}

enum SourceLen {
    Seconds(f64),
    /// An untrimmed event sound plays its whole file, probed in `execute`.
    File(String),
}

type Marks = Vec<(String, f64)>;

/// An events source, inline or the path of a JSON file. A marks table (a shot's `result.marks`)
/// becomes `{name, video_s}` rows and also comes back as its (name, video_s) rows.
fn events_doc(source: &J, field: &str) -> R<(J, Option<Marks>)> {
    let doc = match source {
        J::Str(path) => crate::read_config(Path::new(path))?,
        _ => source.clone(),
    };
    if doc["cols"] == J::Null {
        return Ok((doc, None));
    }
    let rows = crate::bind::table_rows(&doc, field)?;
    let events = arr(rows
        .iter()
        .map(|(name, s)| obj([("name", st(name)), ("video_s", J::Num(*s))])));
    Ok((events, Some(rows)))
}

/// `doc` comes from `events_doc`; `field` is its request path (`clips.<i>.events` or
/// `event_audio.events`).
fn collect_events(
    doc: &J,
    config: &J,
    fps: f64,
    clip: Option<(f64, f64, f64)>,
    field: &str,
    out: &mut Vec<EventSound>,
) -> R<()> {
    if *doc == J::Null {
        return Ok(());
    }
    let (events, event_fps) = match doc {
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
    /// Input seek in whole seconds. All marks and events use the original trim.
    seeks: Vec<f64>,
    /// Sources in the output audio: clips whose own audio stream is used, audio_tracks placed.
    clip_audio: usize,
    tracks: usize,
    sources: Vec<Source>,
    /// Trimmed clip marks in edit order, followed by the edit's own named times.
    marks: Option<Marks>,
    /// `text` cards in order, each a still input overlaid on the video.
    cards: Vec<Card>,
}

/// One `text` entry drawn as a still: premultiplied colour and coverage (grey) images, its top-left
/// corner on the output frame and the output seconds it shows (up to, not including, the second).
struct Card {
    rgb: crate::image::Image,
    alpha: crate::image::Image,
    x: i64,
    y: i64,
    pos: Position,
    t: (f64, f64),
}

#[derive(Clone, Copy, PartialEq)]
enum Position {
    Bottom,
    Top,
    Center,
}

/// Default card text height: the frame height over this.
const TEXT_HEIGHT_DIV: f64 = 18.;

/// `text[k]` as a card on a `w` x `h` frame of `total` s.
fn card(t: &J, k: usize, w: usize, h: usize, total: f64) -> R<Card> {
    let f = format!("text[{k}]");
    let s = t["text"].s().map_err(|e| format!("{f}.text: {e}"))?;
    if s.trim().is_empty() || s.contains('\n') {
        return fail(&format!(
            "{f}.text: give one non-empty line; add another text entry for a second line"
        ));
    }
    let (t0, t1) = (t["start_s"].opt_f(0.)?, t["end_s"].opt_f(total)?);
    if !(t0 >= 0. && t1 > t0) {
        return fail(&format!(
            "{f}: start_s {t0} and end_s {t1} must satisfy 0 <= start_s < end_s"
        ));
    }
    let px = t["size_px"].opt_f((h as f64 / TEXT_HEIGHT_DIV).round().max(8.))?;
    if !(px >= 4. && px <= h as f64) {
        return fail(&format!(
            "{f}.size_px: got {px}; use 4 to the frame height ({h})"
        ));
    }
    let color = match &t["color"] {
        J::Null => [255u8; 3],
        v => {
            let c = v.numbers::<3>().map_err(|e| format!("{f}.color: {e}"))?;
            if c.iter().any(|x| !(0. ..=255.).contains(x)) {
                return fail(&format!("{f}.color: give [r, g, b] in 0..255"));
            }
            c.map(|x| x.round() as u8)
        }
    };
    let backing = match &t["box"] {
        J::Null => true,
        J::Bool(b) => *b,
        v => return fail(&format!("{f}.box: expected true or false, got {}", v.got())),
    };
    let run = crate::text::text_run(
        s,
        &crate::text::FontReq {
            family: t["font"].s().ok(),
            weight: if t["bold"] == J::Bool(true) { 700 } else { 400 },
            px: px as f32,
        },
        true,
    )?;
    if run.m.missing.iter().any(|&m| m) {
        adjusted(
            &format!("text.{k}.text"),
            st(s),
            J::Null,
            "glyphs_missing_in_font",
        );
    }
    let pad = if backing {
        (px * 0.3).round() as usize
    } else {
        0
    };
    let (cw, ch) = (run.w + 2 * pad, run.h + 2 * pad);
    if cw > w || ch > h {
        return fail(&format!(
            "{f}: the text is {cw}x{ch} px and does not fit the {w}x{h} frame; shorten it or lower size_px"
        ));
    }
    let mut rgb = crate::image::Image::new(cw, ch);
    let mut alpha = crate::image::Image::new(cw, ch);
    // backing 55% black, text over it
    let under = if backing { 0.55 } else { 0. };
    for y in 0..ch {
        for x in 0..cw {
            let c = match (x.checked_sub(pad), y.checked_sub(pad)) {
                (Some(cx), Some(cy)) if cx < run.w && cy < run.h => run.cov[cy * run.w + cx],
                _ => 0.,
            } as f64;
            let a = c + under * (1. - c);
            let i = 3 * (y * cw + x);
            for (k, &v) in color.iter().enumerate() {
                rgb.rgb[i + k] = (v as f64 * c).round() as u8;
                alpha.rgb[i + k] = (a * 255.).round() as u8;
            }
        }
    }
    let margin = (h as f64 * 0.06).round() as i64;
    let x = (w as i64 - cw as i64) / 2;
    let (pos, y) = match t["position"].s().unwrap_or("bottom") {
        "bottom" => (Position::Bottom, h as i64 - ch as i64 - margin),
        "top" => (Position::Top, margin),
        "center" => (Position::Center, (h as i64 - ch as i64) / 2),
        other => {
            return fail(&format!(
                "{f}.position: got {other:?}; accepted: bottom, top, center"
            ));
        }
    };
    Ok(Card {
        rgb,
        alpha,
        x,
        y: y.max(0),
        pos,
        t: (t0, t1.min(total)),
    })
}

/// Moves the cards that share a position and some time apart. Cards that start together read in
/// list order from top to bottom; others take the free place nearest the edge, so a row of
/// subtitles that overlap a little does not climb. A card shown alone does not move.
fn stack(cards: &mut [Card], h: usize) -> R<()> {
    let h = h as i64;
    let height = |c: &Card| c.rgb.h as i64;
    let meet = |a: &Card, b: &Card| a.t.0 < b.t.1 && b.t.0 < a.t.1;
    for pos in [Position::Bottom, Position::Top, Position::Center] {
        let mut order: Vec<usize> = (0..cards.len()).filter(|&i| cards[i].pos == pos).collect();
        if pos == Position::Bottom {
            order.reverse();
        }
        // distance of each card's near edge from the edge its position keeps to
        let mut near = vec![0i64; cards.len()];
        let mut placed: Vec<usize> = vec![];
        for &i in &order {
            let mut others: Vec<usize> = placed
                .iter()
                .copied()
                .filter(|&k| meet(&cards[i], &cards[k]))
                .collect();
            others.sort_by_key(|&k| near[k] + height(&cards[k]));
            for k in others {
                let far = near[k] + height(&cards[k]);
                if near[i] < far
                    && (near[i] + height(&cards[i]) > near[k] || cards[i].t.0 == cards[k].t.0)
                {
                    near[i] = far;
                }
            }
            placed.push(i);
        }
        if pos == Position::Center {
            // Centre each run of cards linked by shared time as one block.
            order.sort_by(|&a, &b| cards[a].t.0.total_cmp(&cards[b].t.0));
            let mut rest = &order[..];
            while let Some(&first) = rest.first() {
                let mut end = cards[first].t.1;
                let n = rest
                    .iter()
                    .take_while(|&&i| {
                        let linked = i == first || cards[i].t.0 < end;
                        end = if linked { end.max(cards[i].t.1) } else { end };
                        linked
                    })
                    .count();
                let (block, tail) = rest.split_at(n);
                let tall = block
                    .iter()
                    .map(|&i| near[i] + height(&cards[i]))
                    .max()
                    .unwrap_or(0);
                for &i in block {
                    cards[i].y = (h - tall) / 2 + near[i];
                }
                rest = tail;
            }
        } else {
            for &i in &order {
                cards[i].y += if pos == Position::Bottom {
                    -near[i]
                } else {
                    near[i]
                };
            }
        }
        for &i in &order {
            let c = &cards[i];
            if c.y < 0 || near[i] > 0 && c.y + height(c) > h {
                return fail(&format!(
                    "text[{i}]: the cards shown with it in the same position leave no room on the {h} px high frame; lower size_px, move one to another position or show fewer at once"
                ));
            }
        }
    }
    Ok(())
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
            seeks: vec![],
            clip_audio: if clip_audio {
                media[..clips.len()]
                    .iter()
                    .filter(|m| stream(m, "audio").is_some())
                    .count()
            } else {
                0
            },
            tracks: 0,
            sources: vec![],
            marks: None,
            cards: vec![],
        };
        let keep = g.clip_audio > 0;
        let fit = match j["fit"].s().unwrap_or("pad") {
            "pad" => format!(
                "scale={w}:{h}:force_original_aspect_ratio=decrease,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2"
            ),
            "crop" => format!("scale={w}:{h}:force_original_aspect_ratio=increase,crop={w}:{h}"),
            "stretch" => format!("scale={w}:{h}"),
            other => {
                return fail(&format!("fit: got {other:?}; accepted: pad, crop, stretch"));
            }
        };
        let mut prev: f64 = 0.;
        let mut events = Vec::new();
        // shot seconds kept by the clips that gave a marks table, for a mark no clip plays
        let mut windows = vec![];
        // A named edit time may itself depend on a clip mark.
        let named = |t: &J| t["start_s"].s().is_ok();
        let has_marks = j["marks"] != J::Null && !j["marks"].obj()?.is_empty();
        let read =
            j["event_audio"] != J::Null || has_marks || j["audio_tracks"].list()?.iter().any(named);
        // Round cumulative boundaries once. Rounding each duration independently
        // accumulates A/V drift. Absorb floating-point noise at half-frame ties.
        let frame = |s: f64| (s * fps + 1e-9).round() as i64;
        for (i, c) in clips.iter().enumerate() {
            let (start, dur) = trim(c, &media[i], "video", &format!("clips[{i}]"))?;
            let fade = fades(c, dur, false)?;
            let raw = c["filter"].s().map(|f| format!("{f},")).unwrap_or_default();
            // Seek to a keyframe before the cut. Whole seconds preserve MP4 tick
            // boundaries. Keep preroll for decoding and leave retained AAC untouched.
            let seek = if start >= 2.
                && c["video"] != J::Null
                && raw.is_empty()
                && !(keep && stream(&media[i], "audio").is_some())
                && media[i]["format"]["format_name"].s().ok() == Some("mov,mp4,m4a,3gp,3g2,mj2")
            {
                start.floor() - 1.
            } else {
                0.
            };
            g.seeks.push(seek);
            let from = start - seek;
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
            let end = offset + dur;
            if !end.is_finite() || end * fps.max(1e6) >= i64::MAX as f64 {
                return fail(&format!(
                    "clips[{i}]: timeline exceeds FFmpeg timestamp range"
                ));
            }
            let first = frame(offset);
            let frames = frame(end) - first;
            let overlap_frames = frame(g.total) - first;
            let mut preroll = "";
            let mut limit = String::new();
            if raw.is_empty() {
                if frames <= 0 {
                    return fail(&format!(
                        "clips[{i}]: {dur} s maps to zero frames at {fps} fps; lengthen the clip or increase fps"
                    ));
                }
                // A trim can start inside the last source frame. Keep its image available.
                if from > 0. {
                    preroll = "tpad=stop_mode=clone:stop=1,";
                }
                limit = format!(",tpad=stop_mode=clone:stop=-1,trim=end_frame={frames}");
            }
            // Keep fps's exact frame time base across xfade chains. Converting to
            // microseconds can move an NTSC cut a tick past the last frame.
            g.filters.push(format!("[{i}:v:0]{preroll}trim=start={from}:duration={dur},setpts=PTS-STARTPTS,{raw}{fit},setsar=1,fps={fps},format=yuv444p{limit}{fade}[v{i}]"));
            if keep {
                // Retain leading silence when the source audio starts after the video.
                let src = if stream(&media[i], "audio").is_some() {
                    format!(
                        "[{i}:a:0]atrim=start={start}:end={},asetpts=PTS-{start}/TB,aresample=48000:first_pts=0,aformat=channel_layouts=stereo,apad",
                        start + dur
                    )
                } else {
                    "anullsrc=r=48000:cl=stereo".into()
                };
                g.filters.push(format!("{src},atrim=duration={dur}[a{i}]"));
            }
            g.starts.push(offset);
            if keep && stream(&media[i], "audio").is_some() {
                g.sources.push(Source {
                    from: format!("clips.{i}"),
                    start: offset,
                    len: SourceLen::Seconds(dur),
                    volume: 1.,
                });
            }
            let (doc, table) = match &c["events"] {
                J::Str(_) if !read => (J::Null, None),
                v => events_doc(v, &format!("clips[{i}].events"))?,
            };
            if let Some(rows) = table {
                windows.push(format!("{start:.2}-{:.2}", start + dur));
                g.marks.get_or_insert_default().extend(
                    rows.into_iter()
                        .filter(|(_, s)| (start - 1e-6..=start + dur + 1e-6).contains(s))
                        .map(|(name, s)| (name, offset + (s - start).max(0.))),
                );
            }
            if j["event_audio"] != J::Null {
                collect_events(
                    &doc,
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
                let join = if let Ok(raw) = tr["filter"].s() {
                    raw.to_string()
                } else if overlap_frames > 0 {
                    let ty = tr["type"].s()?;
                    let ty = ALIASES.iter().find(|a| a.0 == ty).map_or(ty, |a| a.1);
                    let duration = overlap_frames as f64 / fps;
                    let at = first as f64 / fps;
                    format!("xfade=transition={ty}:duration={duration}:offset={at}")
                } else {
                    if overlap > 0. {
                        adjusted(
                            &format!("clips.{i}.transition.duration_s"),
                            J::Num(overlap),
                            num(0),
                            "subframe_video_cut",
                        );
                    }
                    // concat infers zero duration for a single-frame segment.
                    format!("concat=n=2:v=1:a=0,setpts=N/({fps}*TB),fps={fps}")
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
            g.total = end;
            prev = dur;
        }
        if has_marks {
            crate::bind::edit_marks(&j["marks"], g.marks.get_or_insert_default(), fps, g.total)?;
        }
        if j["event_audio"] != J::Null {
            collect_events(
                &events_doc(&j["event_audio"]["events"], "event_audio.events")?.0,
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
        g.sources.extend(events.iter().map(|e| Source {
            from: e.field.clone(),
            start: e.time,
            len: e.trim.map_or_else(
                || SourceLen::File(e.path.clone()),
                |(s, end)| SourceLen::Seconds(end - s),
            ),
            volume: e.volume,
        }));
        let mut labels = String::new();
        for (k, t) in j["audio_tracks"].list()?.iter().enumerate() {
            let i = k + clips.len();
            let (start, len) = trim(t, &media[i], "audio", &format!("audio_tracks[{k}]"))?;
            let delay = match &t["start_s"] {
                // Clip marks, edit marks and edit boundaries are all in output seconds.
                v @ J::Str(_) => crate::bind::edit_time(
                    v,
                    g.marks.as_deref().unwrap_or_default(),
                    fps,
                    g.total,
                    &format!("audio_tracks[{k}].start_s"),
                )
                .map_err(|e| {
                    if windows.is_empty() {
                        e.to_string()
                    } else {
                        format!("{e} (clips keep {} s of their shots)", windows.join(", "))
                    }
                })?,
                v => v.opt_f(0.)?,
            };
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
            if !looping && len > available {
                adjusted(
                    &format!("audio_tracks.{k}.trim"),
                    nums([start, start + len]),
                    nums([start, start + dur].map(|x| (x * 1000.).round() / 1000.)),
                    "after_timeline_end",
                );
            }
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
            g.sources.push(Source {
                from: format!("audio_tracks.{k}"),
                start: delay,
                len: SourceLen::Seconds(dur),
                volume: vol,
            });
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
        // text cards: still inputs after the event sounds, overlaid in order
        let first = clips.len() + j["audio_tracks"].list()?.len() + g.sound_files.len();
        for (k, t) in j["text"].list()?.iter().enumerate() {
            g.cards.push(card(t, k, w, h, g.total)?);
        }
        stack(&mut g.cards, h)?;
        for (k, c) in g.cards.iter().enumerate() {
            let label = format!("text{k}");
            // Up to, not including, the end: the next card can start on that frame. Half a
            // millisecond early, since times are usually frame times rounded to the ms.
            let mut shown = format!("gte(t,{})", c.t.0 - 0.0005);
            if c.t.1 < g.total {
                shown.push_str(&format!("*lt(t,{})", c.t.1 - 0.0005));
            }
            g.filters.push(format!(
                "[{}][{}:v]overlay=x={}:y={}:format=yuv444:enable='{shown}'[{label}]",
                g.video,
                first + k,
                c.x,
                c.y,
            ));
            g.video = label;
        }
        Ok(g)
    }
}

pub fn execute(j: &J) -> R<J> {
    let clips = j["clips"].items()?;
    let tracks = j["audio_tracks"].list()?;
    let requested_threads = j["threads"].opt_u(0)?;
    let pictures = clips
        .iter()
        .enumerate()
        .map(|(i, c)| Picture::parse(c, i))
        .collect::<R<Vec<_>>>()?;
    // Multiple cuts and track placements can reference the same input.
    // Verify the content once per edit, even on a shared probe cache hit.
    let mut probes = std::collections::HashMap::<String, J>::new();
    let mut input = |path: &str| -> R<J> {
        if let Some(info) = probes.get(path) {
            return Ok(info.clone());
        }
        let info = probe(Path::new(path))?;
        probes.insert(path.to_owned(), info.clone());
        Ok(info)
    };
    // a colour clip's probe waits for the output size (J::Null until then)
    let mut media = vec![];
    for (i, p) in pictures.iter().enumerate() {
        media.push(match *p {
            Picture::Video(p) => input(p)?,
            Picture::Image(p, d) => {
                let info = input(p)?;
                let s = stream(&info, "video")
                    .ok_or_else(|| format!("clips[{i}].image: no picture in {p}"))?;
                still(s["width"].u()?, s["height"].u()?, d)
            }
            Picture::Color(..) => J::Null,
        });
    }
    for t in tracks {
        media.push(input(t["audio"].s()?)?);
    }
    let first = match media[..clips.len()].iter().find(|m| **m != J::Null) {
        Some(m) => Some(stream(m, "video").ok_or("first clip lacks video")?),
        None => None,
    };
    let size = |key: &str| match (&j[key], first) {
        (J::Null, Some(s)) => s[key].u(),
        (J::Null, None) => fail(&format!(
            "{key}: colour clips have no size of their own; give width and height"
        )),
        (v, _) => v.u(),
    };
    let (w, h) = (size("width")?, size("height")?);
    if w == 0 || h == 0 {
        return fail(&format!("edit MP4 needs positive dimensions: got {w}x{h}"));
    }
    crate::validate::mp4_even(w, h)?;
    crate::render_types::dimensions(w, h)?;
    let rate = match (&pictures[0], first) {
        (Picture::Video(_), Some(s)) => {
            let (n, d) = s["avg_frame_rate"]
                .s()?
                .split_once('/')
                .ok_or("invalid source fps")?;
            n.parse::<f64>()? / d.parse::<f64>()?
        }
        // a still has no frame rate of its own
        _ => 30.,
    };
    let fps = j["fps"].opt_f(rate)?;
    if !fps.is_finite() || fps <= 0. {
        return fail("invalid edit fps");
    }
    for (m, p) in media.iter_mut().zip(&pictures) {
        if let Picture::Color(_, d) = *p {
            *m = still(w, h, d);
        }
    }
    let graph = Graph::build(j, &media, w, h, fps)?;
    let mut file_s = vec![];
    for path in &graph.sound_files {
        let info = input(path)?;
        if stream(&info, "audio").is_none() {
            return fail("event sound lacks audio stream");
        }
        // a file without a duration still plays; its audio_sources length is unknown (null)
        file_s.push(trim(&J::Null, &info, "audio", path).ok().map(|t| t.1));
    }
    let profile = crate::media::EncodingProfile::from_job(j);
    let codec = crate::media::codec_for(
        j["codec"].s().unwrap_or("h264"),
        w,
        h,
        crate::system::default_renderer() != "cpu",
        profile,
    )?;
    let path = j["output"].s()?;
    let mut audio_meter = J::Null;
    if j["dry_run"] != J::Bool(true) {
        let out = Output::new(Path::new(path))?;
        // FFmpeg creates separate thread pools for each input, the filter
        // graph and the encoder. Share the daemon's idle lanes across them.
        let pools = pictures.len() + tracks.len() + graph.sound_files.len() + graph.cards.len() + 2;
        let permits = if j["threads"] == J::Null {
            crate::parallel::take_extra_permits(crate::system::threads() - 1)
        } else {
            vec![]
        };
        let threads = if j["threads"] == J::Null {
            ((permits.len() + 1) / pools).max(1)
        } else {
            requested_threads
        }
        .to_string();
        let mut cmd = Command::new(crate::media::ffmpeg());
        cmd.args([
            "-nostdin",
            "-v",
            "error",
            "-filter_complex_threads",
            &threads,
        ]);
        // colour clips are PPM stills next to the output, removed when dropped (after ffmpeg)
        let mut stills = vec![];
        let rate = fps.to_string();
        for (p, seek) in pictures.iter().zip(&graph.seeks) {
            cmd.args(["-threads", &threads]);
            let (file, d) = match *p {
                Picture::Video(p) => {
                    if *seek > 0. {
                        cmd.args(["-noaccurate_seek", "-ss", &seek.to_string()]);
                    }
                    cmd.args(["-i", p]);
                    continue;
                }
                Picture::Image(p, d) => (PathBuf::from(p), d),
                Picture::Color(c, d) => {
                    let mut f = Output::staged(Path::new(path), "ppm")?;
                    f.file.write_all(format!("P6\n{w} {h}\n255\n").as_bytes())?;
                    f.file.write_all(&c.repeat(w * h))?;
                    f.file.flush()?;
                    let file = f.tmp.clone();
                    stills.push(f);
                    (file, d)
                }
            };
            let t = d.to_string();
            cmd.args(["-loop", "1", "-framerate", &rate, "-t", &t, "-i"])
                .arg(file);
        }
        for t in tracks {
            cmd.args(["-threads", &threads, "-i", t["audio"].s()?]);
        }
        for p in &graph.sound_files {
            cmd.args(["-threads", &threads, "-i", p]);
        }
        // text cards are RGBA PNG stills next to the output, removed when dropped (after ffmpeg)
        for (k, c) in graph.cards.iter().enumerate() {
            let png = c
                .rgb
                .staged(Path::new(&format!("{path}.text{k}.png")), Some(&c.alpha))?;
            cmd.args(["-f", "png_pipe", "-i"]).arg(&png.tmp);
            stills.push(png);
        }
        let mut script = Output::staged(Path::new(path), "graph")?;
        script.file.write_all(graph.filters.join(";").as_bytes())?;
        script.file.flush()?;
        cmd.arg(crate::media::ffmpeg_filter_complex_file_flag())
            .arg(&script.tmp)
            .args(["-map", &format!("[{}]", graph.video)]);
        if let Some(label) = &graph.audio {
            cmd.args(["-map", &format!("[{label}]")])
                .args(profile.aac());
        } else {
            cmd.arg("-an");
        }
        let res = child_output(
            cmd.arg("-c:v")
                .args(codec)
                .args([
                    "-threads", &threads, "-pix_fmt", "yuv420p", "-f", "mp4", "-y",
                ])
                .arg(&out.tmp),
        )?;
        drop(permits);
        if !res.status.success() {
            crate::media::invalidate_encoder_cache(profile);
            return crate::fail_hint(
                format!(
                    "edit encoding failed: {}",
                    String::from_utf8_lossy(&res.stderr)
                ),
                crate::media::FF_HINT,
            );
        }
        out.finish()?;
        if j["audio_meter"] == J::Bool(true) && graph.audio.is_some() {
            let res = child_output(Command::new(crate::media::ffmpeg()).args([
                "-nostdin", "-v", "error", "-i", path, "-map", "0:a:0", "-ac", "2", "-ar", "48000",
                "-f", "f32le", "pipe:1",
            ]))?;
            if !res.status.success() {
                return crate::fail_hint(
                    format!(
                        "audio_meter: decoding {path} failed: {}",
                        String::from_utf8_lossy(&res.stderr)
                    ),
                    crate::media::FF_HINT,
                );
            }
            audio_meter = crate::sound::meter::measure_pcm(&res.stdout, 2, 48000)?;
        }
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
        ("text_cards", num(graph.cards.len())),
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
    if j["audio_meter"] == J::Bool(true) {
        if audio_meter == J::Null {
            let why = if j["dry_run"] == J::Bool(true) {
                "dry_run"
            } else {
                "no_audio"
            };
            adjusted("audio_meter", J::Bool(true), J::Null, why);
        } else {
            result["audio_meter"] = audio_meter;
        }
    }
    if graph.audio.is_some() && !graph.sources.is_empty() {
        let rows = graph.sources.iter().map(|s| {
            let len = match &s.len {
                SourceLen::Seconds(x) => Some(*x),
                // sound_files holds every placed event's file
                SourceLen::File(p) => {
                    file_s[graph.sound_files.iter().position(|f| f == p).unwrap()]
                }
            };
            arr([
                st(&s.from),
                J::Num(round2(s.start)),
                len.map_or(J::Null, |l| J::Num(round2(l.min(graph.total - s.start)))),
                J::Num(s.volume),
            ])
        });
        result["audio_sources"] = obj([
            ("cols", arr(["from", "start_s", "dur_s", "volume"].map(st))),
            ("rows", arr(rows)),
        ]);
    }
    if let Some(marks) = &graph.marks {
        let rows = marks
            .iter()
            .map(|(name, s)| arr([st(name), J::Num((s * 1000.).round() / 1000.)]));
        result["marks"] = obj([("cols", arr(["name", "s"].map(st))), ("rows", arr(rows))]);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn seek_only_trimmed_mp4_video_without_retained_audio() -> R<()> {
        let job = parse(br#"{"clips":[{"video":"clip.mp4","trim":[7.25,8]}]}"#)?;
        let mut media = parse(br#"{"format":{"format_name":"mov,mp4,m4a,3gp,3g2,mj2"},"streams":[{"codec_type":"video","duration":"10"},{"codec_type":"audio"}]}"#)?;
        let build = |m: &J| Graph::build(&job, std::slice::from_ref(m), 64, 64, 30.);
        let with_audio = build(&media)?;
        assert_eq!(with_audio.seeks, [0.]);
        assert!(with_audio.filters[0].contains("trim=start=7.25:duration=0.75"));
        assert!(
            with_audio.filters[1]
                .contains("atrim=start=7.25:end=8,asetpts=PTS-7.25/TB,aresample=48000:first_pts=0")
        );
        media["streams"] = arr([media["streams"].items()?[0].clone()]);
        let video = build(&media)?;
        assert_eq!(video.seeks, [6.]);
        assert!(video.filters[0].contains("trim=start=1.25:duration=0.75"));
        assert_eq!(video.total, with_audio.total);
        media["format"] = J::Null;
        assert_eq!(build(&media)?.seeks, [0.]);
        Ok(())
    }
    #[test]
    fn one_frame_cuts_and_fractional_durations_keep_their_pictures() -> R<()> {
        let dir = std::env::temp_dir().join(format!("formframe-edit-cuts-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let output = dir.join("cuts.mp4");
        let path = output.to_str().ok_or("invalid test path")?;
        let clips = [1. / 30., 1. / 30., 0.15, 0.15]
            .into_iter()
            .enumerate()
            .map(|(i, d)| {
                let color = if i % 2 == 0 {
                    [0., 0., 255.]
                } else {
                    [255., 0., 0.]
                };
                obj([("color", nums(color)), ("duration_s", J::Num(d))])
            });
        let mut job = obj([
            ("op", st("edit")),
            ("clips", arr(clips)),
            ("output", st(path)),
            ("width", num(64)),
            ("height", num(64)),
            ("fps", num(30)),
            ("threads", num(1)),
            ("codec", st("mpeg4")),
        ]);
        execute(&job)?;
        let decoded = child_output(Command::new(crate::media::ffmpeg()).args([
            "-nostdin",
            "-v",
            "error",
            "-i",
            path,
            "-vf",
            "scale=1:1",
            "-fps_mode",
            "passthrough",
            "-threads",
            "1",
            "-pix_fmt",
            "rgb24",
            "-f",
            "rawvideo",
            "-",
        ]))?;
        let _ = std::fs::remove_file(output);
        assert!(decoded.status.success());
        let colors: String = decoded
            .stdout
            .as_chunks::<3>()
            .0
            .iter()
            .map(|p| if p[0] > p[2] { 'R' } else { 'B' })
            .collect();
        assert_eq!(colors, "BRBBBBBRRRR");
        let ntsc = dir.join("ntsc.mp4");
        job["output"] = st(ntsc.to_str().ok_or("invalid test path")?);
        job["fps"] = J::Num(30000. / 1001.);
        job["clips"] = arr((0..7).map(|i| {
            let mut clip = obj([("color", nums([0.; 3])), ("duration_s", J::Num(0.12))]);
            if i > 0 {
                clip["transition"] = obj([("type", st("fade")), ("duration_s", J::Num(0.04))]);
            }
            clip
        }));
        execute(&job)?;
        let info = probe(&ntsc)?;
        let _ = std::fs::remove_file(ntsc);
        let _ = std::fs::remove_dir(dir);
        let duration = stream(&info, "video").ok_or("no NTSC video")?["duration"]
            .s()?
            .parse::<f64>()?;
        assert!((duration - 18. * 1001. / 30000.).abs() < 1e-5, "{duration}");
        Ok(())
    }
    #[test]
    fn fractional_crossfades_share_the_clip_frame_grid() -> R<()> {
        let job = parse(br#"{"clips":[{},{"transition":{"type":"fade","duration_s":0.03}},{"transition":{"type":"fade","duration_s":0.01}}]}"#)?;
        let media = std::array::from_fn::<_, 3, _>(|_| still(64, 64, 0.15));
        let graph = Graph::build(&job, &media, 64, 64, 20.)?;
        let filters = graph.filters.join(";");
        assert!(filters.contains("trim=end_frame=3[v0]"));
        assert!(filters.contains("trim=end_frame=3[v1]"));
        assert!(filters.contains("xfade=transition=fade:duration=0.05:offset=0.1"));
        assert!(filters.contains("concat=n=2:v=1:a=0"));
        let one = parse(br#"{"clips":[{}]}"#)?;
        for d in [0.0, -0.5, 0.001, 1e20] {
            assert!(Graph::build(&one, &[still(64, 64, d)], 64, 64, 30.).is_err());
        }
        let raw = parse(br#"{"clips":[{"filter":"setpts=2*PTS"}]}"#)?;
        let graph = Graph::build(&raw, &[still(64, 64, 1.)], 64, 64, 30.)?;
        assert!(graph.filters[0].contains("setpts=2*PTS"));
        assert!(!graph.filters[0].contains("trim=end_frame="));
        Ok(())
    }
    #[test]
    fn edit_marks_bind_tracks_after_clip_placement() -> R<()> {
        let mut job = parse(br#"{"clips":[{"events":{"cols":["name","s"],"rows":[["hit",0.5]]}},{"events":{"cols":["name","s"],"rows":[["hit",0.5]]}}],"marks":{"cue":"hit#2","line":{"at":"cue-3f","dur":"3f"}},"audio_tracks":[{"start_s":"after:line"}]}"#)?;
        let track = parse(br#"{"streams":[{"codec_type":"audio","duration":"0.2"}]}"#)?;
        let media = [still(64, 64, 1.), still(64, 64, 1.), track];
        let build = |job: &J| Graph::build(job, &media, 64, 64, 30.);
        for t in [st("hit#2"), J::Num(1.5), st("45f"), st("end-0.5s")] {
            job["marks"]["cue"] = t;
            let graph = build(&job)?;
            assert!(graph.filters.join(";").contains("adelay=72000S:all=1"));
            assert!(graph.marks.unwrap().contains(&("cue".into(), 1.5)));
        }
        job["audio_tracks"] = J::Null;
        for invalid in [r#"{"hit":1}"#, r#"{"cue":"unknown"}"#, r#"{"cue":"cue"}"#] {
            job["marks"] = parse(invalid.as_bytes())?;
            assert!(build(&job).is_err());
        }
        Ok(())
    }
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
            let job = parse(
                format!(r#"{{"clips":[{{}},{{}}],"audio_tracks":[{{}}]{extra}}}"#).as_bytes(),
            )?;
            let media = [clip.clone(), clip.clone(), track.clone()];
            Ok(Graph::build(&job, &media, 64, 64, 30.)?.filters.join(";"))
        };
        let replaced = mix("")?;
        assert!(
            !replaced.contains("[a0]") && replaced.contains("[t0]amix=inputs=1:"),
            "{replaced}"
        );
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
    fn text_cards_show_only_between_their_times_and_reject_what_does_not_fit() -> R<()> {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "formframe-edit-text-{}-{unique}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir)?;
        let out = dir.join("out.mp4");
        let out_path = out.to_str().ok_or("invalid path")?;
        let job = |text: J| -> J {
            obj([
                ("op", st("edit")),
                (
                    "clips",
                    arr([obj([
                        ("color", nums([0., 0., 0.])),
                        ("duration_s", J::Num(2.)),
                    ])]),
                ),
                ("width", num(320)),
                ("height", num(180)),
                ("fps", J::Num(10.)),
                ("output", st(out_path)),
                ("text", text),
            ])
        };
        let one = |extra: &[(&str, J)]| {
            let mut t = obj([
                ("text", st("HELLO 123")),
                ("start_s", J::Num(1.)),
                ("end_s", J::Num(2.)),
            ]);
            for (k, v) in extra {
                t[*k] = v.clone();
            }
            arr([t])
        };
        let e = execute(&job(one(&[("size_px", J::Num(170.))]))).unwrap_err();
        assert!(e.to_string().contains("does not fit"), "{e}");
        let e = execute(&job(one(&[("position", st("left"))]))).unwrap_err();
        assert!(e.to_string().contains("text[0].position"), "{e}");
        let res = execute(&job(one(&[("box", J::Bool(false))])))?;
        assert_eq!(res["text_cards"], num(1));
        // brightest luma of the lower third at 0.5 s (before the card) and 1.5 s (on it)
        let luma = |at: &str| -> R<u8> {
            let r = child_output(Command::new(crate::media::ffmpeg()).args([
                "-nostdin",
                "-v",
                "error",
                "-ss",
                at,
                "-i",
                out_path,
                "-frames:v",
                "1",
                "-vf",
                "crop=320:60:0:120,format=gray",
                "-f",
                "rawvideo",
                "pipe:1",
            ]))?;
            if !r.status.success() || r.stdout.is_empty() {
                return fail(&String::from_utf8_lossy(&r.stderr));
            }
            Ok(r.stdout.iter().copied().max().unwrap_or(0))
        };
        let (before, on) = (luma("0.5")?, luma("1.5")?);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(before < 20, "no text before start_s: {before}");
        assert!(on > 150, "white text in the lower third: {before} -> {on}");
        Ok(())
    }
    /// The decoded grey frames (320x180) of a 2 s grey edit with these `text` entries.
    fn text_frames(name: &str, fps: f64, text: &str) -> R<Vec<Vec<u8>>> {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "formframe-edit-{name}-{}-{unique}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir)?;
        let out = dir.join("out.mp4");
        let run = || -> R<Vec<Vec<u8>>> {
            let mut job = parse(
                format!(
                    r#"{{"op":"edit","clips":[{{"color":[128,128,128],"duration_s":2}}],"width":320,"height":180,"fps":{fps},"text":{text}}}"#
                )
                .as_bytes(),
            )?;
            job["output"] = st(out.to_str().ok_or("invalid path")?);
            execute(&job)?;
            let r = child_output(
                Command::new(crate::media::ffmpeg())
                    .args(["-nostdin", "-v", "error", "-i"])
                    .arg(&out)
                    .args(["-f", "rawvideo", "-pix_fmt", "gray", "pipe:1"]),
            )?;
            if !r.status.success() {
                return fail(&String::from_utf8_lossy(&r.stderr));
            }
            Ok(r.stdout
                .chunks_exact(320 * 180)
                .map(<[u8]>::to_vec)
                .collect())
        };
        let frames = run();
        let _ = std::fs::remove_dir_all(&dir);
        frames
    }
    /// Width per row of what is darker than the grey clip: a card's box, its light text included.
    fn dark(frame: &[u8]) -> Vec<usize> {
        frame
            .chunks_exact(320)
            .map(|row| {
                let hit = |&v: &u8| v < 100;
                let ends = row.iter().position(hit).zip(row.iter().rposition(hit));
                ends.map_or(0, |(a, b)| b - a + 1)
            })
            .collect()
    }
    #[test]
    fn a_card_is_gone_on_the_frame_the_next_one_starts() -> R<()> {
        for fps in [10., 24., 29.97, 30.] {
            let frames = text_frames(
                "next",
                fps,
                r#"[{"text":"HHHHHHHHHH","end_s":1},{"text":"I","start_s":1}]"#,
            )?;
            // first frame at or after 1 s
            let at = (fps - 1e-6).ceil() as usize;
            let width = |k: usize| dark(&frames[k]).into_iter().max().unwrap();
            assert!(width(at - 1) > 60, "{fps} fps: the long line until 1 s");
            assert!(
                (1..30).contains(&width(at)),
                "{fps} fps: only the short line from 1 s, got {} px",
                width(at)
            );
        }
        Ok(())
    }
    #[test]
    fn cards_shown_together_stack_in_list_order() -> R<()> {
        for pos in ["bottom", "top", "center"] {
            let one = text_frames(
                "one",
                10.,
                &format!(r#"[{{"text":"HH","position":"{pos}"}}]"#),
            )?;
            let two = text_frames(
                "two",
                10.,
                &format!(
                    r#"[{{"text":"HHHHHHHHHH","position":"{pos}","start_s":0.5,"end_s":1.5}},{{"text":"HH","position":"{pos}"}}]"#
                ),
            )?;
            // rows of a frame that are part of a wide or a narrow box, as (first, last)
            let rows = |f: &[u8], wide: bool| {
                let d = dark(f);
                let hit = |&y: &usize| {
                    if wide {
                        d[y] > 60
                    } else {
                        (15..=60).contains(&d[y])
                    }
                };
                (0..180).find(hit).zip((0..180).rfind(hit))
            };
            let (w, n) = (rows(&two[10], true), rows(&two[10], false));
            let (Some(w), Some(n)) = (w, n) else {
                panic!("{pos}: one card covers the other: {w:?} {n:?}");
            };
            assert!(w.1 < n.0, "{pos}: the first entry is above: {w:?} {n:?}");
            let single = rows(&one[10], false).unwrap();
            let edge = match pos {
                "bottom" => (single.1, n.1),
                "top" => (single.0, w.0),
                _ => (single.0 + single.1, w.0 + n.1),
            };
            assert!(
                edge.0.abs_diff(edge.1) <= 2,
                "{pos}: the stack stays at its position: {single:?} {w:?} {n:?}"
            );
        }
        Ok(())
    }
    #[test]
    fn a_line_of_subtitles_that_overlap_a_little_does_not_climb() -> R<()> {
        // Each line ends 0.1 s into the next one: the third is back at the bottom.
        let f = text_frames(
            "chain",
            10.,
            r#"[{"text":"HH","end_s":0.6},{"text":"HH","start_s":0.5,"end_s":1.1},{"text":"HH","start_s":1,"end_s":1.6},{"text":"HH","start_s":1.5}]"#,
        )?;
        let top = |k: usize| dark(&f[k]).iter().position(|&n| n > 15).unwrap();
        assert!(top(3).abs_diff(top(13)) <= 1, "{} {}", top(3), top(13));
        assert!(top(8).abs_diff(top(18)) <= 1, "{} {}", top(8), top(18));
        Ok(())
    }
    #[test]
    fn a_stack_that_leaves_the_frame_names_its_entry() {
        let line = r#"{"text":"HH","size_px":60}"#;
        let e = text_frames("tall", 10., &format!("[{line},{line}]"))
            .map(|f| f.len())
            .unwrap_err();
        assert!(e.to_string().contains("text[0]"), "{e}");
    }
    #[test]
    fn a_clip_has_one_picture_and_a_still_has_a_length() -> R<()> {
        let pic = |s: &[u8]| -> R<&'static str> {
            Ok(match Picture::parse(&parse(s)?, 2)? {
                Picture::Video(_) => "video",
                Picture::Image(..) => "image",
                Picture::Color(..) => "color",
            })
        };
        assert_eq!(pic(br#"{"video":"a.mp4"}"#)?, "video");
        assert_eq!(pic(br#"{"image":"a.png","duration_s":2}"#)?, "image");
        assert_eq!(pic(br#"{"color":[255,0,0],"duration_s":1}"#)?, "color");
        for bad in [
            &br#"{"color":[255,0,0]}"#[..],
            br#"{"video":"a.mp4","image":"b.png","duration_s":1}"#,
            br#"{"video":"a.mp4","duration_s":1}"#,
            br#"{}"#,
        ] {
            let e = pic(bad).unwrap_err().to_string();
            assert!(e.starts_with("clips[2]: give exactly one of video"), "{e}");
        }
        Ok(())
    }
    #[test]
    fn marks_tables_map_across_cuts_and_aliases_name_the_xfade() -> R<()> {
        let table = r#"{"fps":30,"window":[0,90],"cols":["name","frame","video_s"],"rows":[["hit",30,1],["late",80,2.667]]}"#;
        let job = parse(format!(r#"{{"clips":[{{"trim":[0.5,1.5],"events":{table}}},{{"trim":[0,2],"events":{table},"transition":{{"type":"crossfade","duration_s":0.5}}}}],"event_audio":{{"sounds":{{"hit":"hit.wav"}}}}}}"#).as_bytes())?;
        let m = parse(br#"{"streams":[{"codec_type":"video","duration":"3"}]}"#)?;
        let g = Graph::build(&job, &[m.clone(), m], 64, 64, 30.)?;
        // clip 0 keeps 0.5-1.5 s of the shot from 0 s; clip 1 keeps 0-2 s from 0.5 s
        let hit = |s: f64| ("hit".to_string(), s);
        assert_eq!(g.marks, Some(vec![hit(0.5), hit(1.5)]));
        assert_eq!(g.event_sounds.len(), 2);
        let filters = g.filters.join(";");
        assert!(filters.contains("xfade=transition=fade:duration=0.5:offset=0.5"));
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
                Ok((
                    e["trigger_id"].s()?.into(),
                    e["time_s"].f()?,
                    e["audio"].s()?.into(),
                ))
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
        let mk_clip = child_output(Command::new(crate::media::ffmpeg()).args([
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
        let decoded = child_output(Command::new(crate::media::ffmpeg()).args([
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
