use crate::{J, R, fail, num, obj, parse, render_types, system, video};
use std::{
    io::{BufRead, BufReader},
    path::Path,
    process::{ChildStdout, Command, Stdio},
};

fn pipe<T>(cmd: &mut Command, read: impl FnOnce(BufReader<ChildStdout>) -> R<T>) -> R<T> {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(crate::media::launch_error)?;
    let result = system::encoder(&child).and_then(|_| {
        read(BufReader::new(
            child.stdout.take().ok_or("missing media pipe")?,
        ))
    });
    if result.is_err() {
        let _ = child.kill();
    }
    let status = child.wait()?;
    let measured = result?;
    if !status.success() {
        return crate::fail_hint(
            format!(
                "{} failed to decode input",
                cmd.get_program().to_string_lossy()
            ),
            crate::media::FF_HINT,
        );
    }
    Ok(measured)
}

#[derive(Default)]
struct Clock {
    count: usize,
    first: i64,
    last: i64,
    duration: Option<i64>,
    min: (usize, i64),
    max: (usize, i64),
}

impl Clock {
    fn add(&mut self, pts: i64, duration: Option<i64>) -> R<()> {
        if self.count == 0 {
            self.first = pts;
        } else {
            let delta = pts.checked_sub(self.last).ok_or("timestamp overflow")?;
            if self.count == 1 || delta < self.min.1 {
                self.min = (self.count, delta);
            }
            if self.count == 1 || delta > self.max.1 {
                self.max = (self.count, delta);
            }
        }
        self.last = pts;
        self.duration = duration;
        self.count += 1;
        Ok(())
    }

    fn span(&self, stream: &J) -> R<(f64, f64, f64)> {
        let (n, d) = stream["time_base"]
            .s()?
            .split_once('/')
            .ok_or("missing time base")?;
        let tick = n.parse::<f64>()? / d.parse::<f64>()?;
        if self.count == 0 || !tick.is_finite() || tick <= 0. {
            return fail("empty stream or invalid time base");
        }
        let start = self.first as f64 * tick;
        let duration = match self.duration {
            Some(ticks) if ticks > 0 => (self.last as f64 + ticks as f64) * tick - start,
            _ => stream["duration"]
                .s()
                .map_err(|_| "missing final frame duration")?
                .parse()?,
        };
        if !duration.is_finite() || duration <= 0. {
            return fail("invalid stream duration");
        }
        Ok((start, duration, tick))
    }
}

fn decode(path: &Path) -> Command {
    let mut cmd = Command::new(crate::media::ffmpeg());
    cmd.args([
        "-nostdin",
        "-hide_banner",
        "-nostats",
        "-xerror",
        "-protocol_whitelist",
        "file",
        "-noautorotate",
        "-i",
    ])
    .arg(path);
    cmd
}

fn level(text: &str) -> R<J> {
    match text.trim() {
        "-inf" => Ok(J::Null),
        value => {
            let db = value.parse::<f64>()?;
            if !db.is_finite() {
                return fail("invalid audio measurement");
            }
            Ok(J::Num(db))
        }
    }
}

fn sound(path: &Path, channels: usize) -> R<J> {
    let out = crate::media::child_output(decode(path).args([
        "-map",
        "0:a:0",
        "-af",
        "astats=measure_overall=none:measure_perchannel=RMS_level,loudnorm=print_format=json",
        "-f",
        "null",
        "-",
    ]))?;
    let log = String::from_utf8_lossy(&out.stderr);
    if !out.status.success() {
        return fail(&format!("audio analysis failed: {log}"));
    }
    let rms = log
        .lines()
        .filter(|line| line.starts_with("[Parsed_astats_"))
        .filter_map(|line| line.split_once("RMS level dB:"))
        .map(|(_, value)| level(value))
        .collect::<R<Vec<_>>>()?;
    if rms.len() != channels {
        return fail("missing channel RMS measurement");
    }
    let balance = match &rms[..] {
        [J::Num(left), J::Num(right)] => J::Num(left - right),
        _ => J::Null,
    };
    let summary = log
        .rsplit_once("[Parsed_loudnorm_")
        .ok_or("missing loudnorm summary")?
        .1;
    let begin = summary.find('{').ok_or("missing loudnorm JSON")?;
    let end = summary[begin..]
        .find('}')
        .ok_or("incomplete loudnorm JSON")?;
    let levels = parse(&summary.as_bytes()[begin..=begin + end])?;
    Ok(obj([
        ("channels", num(channels)),
        ("integrated_lufs", level(levels["input_i"].s()?)?),
        ("true_peak_dbtp", level(levels["input_tp"].s()?)?),
        ("rms_dbfs", J::Arr(rms)),
        ("left_minus_right_db", balance),
    ]))
}

fn edge_score([a, b, c]: &[Vec<u8>; 3], width: usize, residual: &mut [i16]) -> u64 {
    // The signed excursion beyond both neighbours cancels a monotone fade. Spatial differences cancel a uniform flash.
    for (((&x, &y), &z), r) in a.iter().zip(b).zip(c).zip(residual.iter_mut()) {
        *r = i16::from(y) - i16::from(y.clamp(x.min(z), x.max(z)));
    }
    let difference = |x: &[i16], y: &[i16]| -> u64 {
        x.iter()
            .zip(y)
            .map(|(p, q)| u64::from(p.abs_diff(*q)))
            .sum()
    };
    let vertical = difference(residual, &residual[width..]);
    let horizontal = residual
        .chunks_exact(width)
        .map(|row| difference(row, &row[1..]))
        .sum::<u64>();
    vertical + horizontal
}

fn shots(
    mut input: impl BufRead,
    w: usize,
    h: usize,
    frames: usize,
    q: &super::reel::Query<'_>,
    mut result: Vec<J>,
) -> R<J> {
    let pixels = w * h;
    let edges = 2 * pixels - w - h;
    let mut window = std::array::from_fn(|_| vec![0u8; pixels]);
    let mut residual = vec![0i16; pixels];
    let mut first = 0;
    for &end in q.cuts.iter().chain([&frames]) {
        let mut sums = [0u64; 3];
        let mut pumping = (0, 0);
        let mut shimmer = (0, 0);
        for frame in first..end {
            window.rotate_left(1);
            input
                .read_exact(&mut window[2])
                .map_err(|e| format!("decode frame {frame}: {e}"))?;
            if q.frames.is_some_and(|[lo, hi]| {
                frame < lo.saturating_sub(1) || frame > hi.saturating_add(1)
            }) {
                continue;
            }
            sums.rotate_left(1);
            sums[2] = window[2].iter().map(|&v| u64::from(v)).sum();
            if frame >= first + 2 {
                let center = frame - 1;
                if q.frames
                    .is_some_and(|[lo, hi]| !(lo..=hi).contains(&center))
                {
                    continue;
                }
                let [a, b, c] = sums;
                let luma = b.abs_diff(b.clamp(a.min(c), a.max(c)));
                let edge = edge_score(&window, w, &mut residual);
                if let Some([lo, _]) = q.frames {
                    let row = &mut result[center - lo];
                    row["pumping"] = J::Num(luma as f64 / pixels as f64);
                    if edges > 0 {
                        row["edge_shimmer"] = J::Num(edge as f64 / edges as f64);
                    }
                    continue;
                }
                if luma > pumping.1 {
                    pumping = (frame - 1, luma);
                }
                if edge > shimmer.1 {
                    shimmer = (frame - 1, edge);
                }
            }
        }
        let peak = |(frame, score): (usize, u64), count: usize| {
            if score == 0 {
                J::Null
            } else {
                obj([
                    ("frame", num(frame)),
                    ("score", J::Num(score as f64 / count as f64)),
                ])
            }
        };
        if q.frames.is_none() {
            result.push(obj([
                ("first", num(first)),
                ("last", num(end - 1)),
                ("pumping", peak(pumping, pixels)),
                ("edge_shimmer", peak(shimmer, edges)),
            ]));
        }
        first = end;
    }
    if !input.fill_buf()?.is_empty() {
        return fail("more decoded video frames than timestamps");
    }
    Ok(J::Arr(result))
}

pub(super) fn report(args: &[String]) -> R<J> {
    let q = super::reel::query(args)?;
    let path = std::path::absolute(q.file)?;
    if !path.is_file() {
        return fail(&format!("expected a local video file: {}", path.display()));
    }
    let probe = || {
        let mut cmd = Command::new(crate::media::ffprobe());
        cmd.args(["-v", "error", "-protocol_whitelist", "file", "-i"])
            .arg(&path);
        cmd
    };
    let out = crate::media::child_output(probe().args([
        "-show_entries",
        "stream=index,codec_type,width,height,time_base,duration,channels",
        "-of",
        "json",
    ]))?;
    if !out.status.success() {
        return crate::fail_hint(
            format!("ffprobe failed: {}", String::from_utf8_lossy(&out.stderr)),
            crate::media::FF_HINT,
        );
    }
    let info = parse(&out.stdout)?;
    let video = video::stream(&info, "video").ok_or("no video stream")?;
    let audio = video::stream(&info, "audio");
    let (w, h) = (video["width"].u()?, video["height"].u()?);
    if w == 0 || h == 0 || w.checked_mul(h).is_none() {
        return fail("invalid video dimensions");
    }
    render_types::dimensions(w, h)?;
    let video_index = video["index"].u()?;
    let audio_index = audio.map(|s| s["index"].u()).transpose()?;
    let (mut v, mut a) = (Clock::default(), Clock::default());
    let mut timestamps = Vec::new();
    pipe(
        probe().args([
            "-show_entries",
            "frame=stream_index,best_effort_timestamp,duration,pkt_duration:frame_side_data=",
            "-of",
            "compact=p=0:nk=1",
        ]),
        |input| {
            for line in input.lines() {
                let line = line?;
                let mut fields = line.split('|');
                let Some(index) = fields.next().and_then(|field| field.parse::<usize>().ok())
                else {
                    continue;
                };
                let clock = if index == video_index {
                    &mut v
                } else if Some(index) == audio_index {
                    &mut a
                } else {
                    continue;
                };
                let pts = fields.next().ok_or("missing timestamp")?.parse()?;
                if index == video_index
                    && q.frames
                        .is_some_and(|[lo, hi]| (lo..=hi).contains(&clock.count))
                {
                    timestamps.push((clock.count, pts));
                }
                clock.add(pts, fields.next().and_then(|field| field.parse().ok()))?;
            }
            Ok(())
        },
    )?;
    let (start, duration, tick) = v.span(video)?;
    if let Some(cut) = q.cuts.last().filter(|&&cut| cut >= v.count) {
        return fail(&format!("cut {cut} outside {} decoded frames", v.count));
    }
    if let Some([_, last]) = q.frames
        && last >= v.count
    {
        return fail(&format!("frame {last} outside {} decoded frames", v.count));
    }
    let rows = timestamps
        .into_iter()
        .map(|(frame, pts)| {
            obj([
                ("frame", num(frame)),
                ("time_s", J::Num(pts as f64 * tick)),
                ("is_cut", J::Bool(q.cuts.binary_search(&frame).is_ok())),
                ("pumping", J::Null),
                ("edge_shimmer", J::Null),
            ])
        })
        .collect();
    let shots = pipe(
        decode(&path).args([
            "-v",
            "error",
            "-map",
            "0:v:0",
            "-filter_threads",
            "1",
            "-threads",
            "1",
            "-fps_mode",
            "passthrough",
            "-pix_fmt",
            "gray",
            "-f",
            "rawvideo",
            "pipe:1",
        ]),
        |input| shots(input, w, h, v.count, &q, rows),
    )?;
    let interval = |(frame, ticks): (usize, i64)| {
        if frame == 0 {
            J::Null
        } else {
            obj([
                ("frame", num(frame)),
                ("ms", J::Num(ticks as f64 * tick * 1000.)),
            ])
        }
    };
    let picture = obj([
        ("width", num(w)),
        ("height", num(h)),
        ("frames", num(v.count)),
        ("fps", J::Num(v.count as f64 / duration)),
        ("start_s", J::Num(start)),
        ("duration_s", J::Num(duration)),
        ("min_interval", interval(v.min)),
        ("max_interval", interval(v.max)),
    ]);
    let audio = if let Some(stream) = audio {
        let (at, length, _) = a.span(stream)?;
        let mut report = sound(&path, stream["channels"].u()?)?;
        report["start_s"] = J::Num(at);
        report["duration_s"] = J::Num(length);
        report["start_offset_ms"] = J::Num((at - start) * 1000.);
        report["end_offset_ms"] = J::Num((at + length - start - duration) * 1000.);
        report
    } else {
        J::Null
    };
    Ok(obj([
        ("video", picture),
        ("audio", audio),
        (
            if q.frames.is_some() {
                "frames"
            } else {
                "shots"
            },
            shots,
        ),
    ]))
}
