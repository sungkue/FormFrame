use crate::{J, R, fail, num, obj};
use std::{
    io::{BufRead, BufReader},
    path::Path,
    process::{Command, Stdio},
};

const PIXELS: usize = 64 * 36;

pub(super) fn numbers<const N: usize>(text: &str, flag: &str) -> R<[usize; N]> {
    let mut parts = text.split(',');
    let mut values = [0; N];
    for value in &mut values {
        *value = parts
            .next()
            .and_then(|s| s.trim().parse::<u32>().ok())
            .ok_or_else(|| format!("{flag} expects {N} nonnegative integers"))?
            as usize;
    }
    if parts.next().is_some() {
        return fail(&format!("{flag} expects {N} nonnegative integers"));
    }
    Ok(values)
}

pub(super) fn frame_range(text: &str) -> R<[usize; 2]> {
    let [first, last] = numbers(text, "--frames")?;
    if first > last {
        return fail("--frames expects an ordered interval");
    }
    // Allow space for the decoded per-frame statistics, report and serialized output.
    let row = obj([
        ("frame", num(last)),
        ("is_cut", J::Null),
        ("luma", J::Null),
        ("mad", J::Null),
    ]);
    let bytes = (last - first)
        .saturating_add(1)
        .saturating_mul(row.footprint() * 3);
    if bytes > crate::system::mem_budget_bytes() {
        return fail("--frames report exceeds working memory, split the interval");
    }
    Ok([first, last])
}

#[test]
fn ranges_use_report_memory_instead_of_a_fixed_duration() {
    assert_eq!(frame_range("1,36001").unwrap(), [1, 36001]);
    assert!(frame_range("0,4294967295").is_err());
}

fn cuts(value: &str) -> R<Vec<usize>> {
    let mut frames = vec![];
    for item in value.split(',') {
        let frame = item
            .trim()
            .parse::<usize>()
            .map_err(|_| format!("--cuts expects comma-separated frame numbers, got '{item}'"))?;
        if frame <= frames.last().copied().unwrap_or(0) {
            return fail("--cuts must be strictly increasing, starting at frame 1 or later");
        }
        frames.push(frame);
    }
    Ok(frames)
}

pub(super) struct Query<'a> {
    pub file: &'a str,
    pub cuts: Vec<usize>,
    pub frames: Option<[usize; 2]>,
}

pub(super) fn query(args: &[String]) -> R<Query<'_>> {
    let usage = "expected FILE [--cuts 24,72] [--frames first,last] --json";
    let Some((file, options)) = args.split_first() else {
        return fail(usage);
    };
    if file.starts_with('-') {
        return fail(usage);
    }
    let mut q = Query {
        file,
        cuts: vec![],
        frames: None,
    };
    for pair in options.chunks(2) {
        match pair {
            [flag, list] if flag == "--cuts" && q.cuts.is_empty() => q.cuts = cuts(list)?,
            [flag, range] if flag == "--frames" && q.frames.is_none() => {
                q.frames = Some(frame_range(range)?);
            }
            _ => return fail(usage),
        }
    }
    Ok(q)
}

pub(super) fn report(args: &[String], ffmpeg: &Path) -> R<J> {
    let q = query(args)?;
    let path = std::path::absolute(q.file)?;
    if !path.is_file() {
        return fail(&format!("expected a local video file: {}", path.display()));
    }
    let mut child = Command::new(ffmpeg)
        .args([
            "-nostdin",
            "-v",
            "error",
            "-xerror",
            "-protocol_whitelist",
            "file",
            "-i",
        ])
        .arg(path)
        .args([
            "-map",
            "0:v:0",
            "-vf",
            "scale=64:36:flags=area",
            "-filter_threads",
            "1",
        ])
        .args([
            "-threads",
            "1",
            "-fps_mode",
            "passthrough",
            "-pix_fmt",
            "gray",
            "-f",
            "rawvideo",
            "pipe:1",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| crate::media::launch_error(format!("{}: {e}", ffmpeg.display())))?;
    let decoded = measure(
        BufReader::new(child.stdout.take().ok_or("ffmpeg output")?),
        &q,
    );
    if decoded.is_err() {
        let _ = child.kill();
    }
    let status = child.wait()?;
    let result = decoded?;
    if !status.success() {
        return crate::fail_hint("ffmpeg reel decode failed", crate::media::FF_HINT);
    }
    Ok(result)
}

struct Change {
    frame: usize,
    before: usize,
    after: usize,
    delta: usize,
}

fn mean(sum: usize) -> J {
    J::Num(sum as f64 / PIXELS as f64)
}

fn changes(rows: Vec<Change>) -> J {
    J::Arr(
        rows.into_iter()
            .map(|c| {
                obj([
                    ("frame", num(c.frame)),
                    ("before", mean(c.before)),
                    ("after", mean(c.after)),
                    ("mad", mean(c.delta)),
                ])
            })
            .collect(),
    )
}

fn measure(mut input: impl BufRead, q: &Query<'_>) -> R<J> {
    let mut rows = vec![];
    let (mut prev, mut pixels) = ([0u8; PIXELS], [0u8; PIXELS]);
    let (mut frame, mut before) = (0, 0);
    let (mut darkest, mut brightest) = ((0, usize::MAX), (0, 0));
    let (mut start, mut longest) = (0, (0, 0));
    let (mut boundaries, mut largest): (Vec<Change>, Vec<Change>) = (vec![], vec![]);
    while !input.fill_buf()?.is_empty() {
        input
            .read_exact(&mut pixels)
            .map_err(|e| format!("decode frame {frame}: {e}"))?;
        let after = pixels.iter().map(|&p| p as usize).sum();
        if after < darkest.1 {
            darkest = (frame, after);
        }
        if after > brightest.1 {
            brightest = (frame, after);
        }
        let delta = || {
            pixels
                .iter()
                .zip(&prev)
                .map(|(a, b)| a.abs_diff(*b) as usize)
                .sum()
        };
        if let Some([first, last]) = q.frames {
            if (first..=last).contains(&frame) {
                rows.push(obj([
                    ("frame", num(frame)),
                    ("is_cut", J::Bool(q.cuts.binary_search(&frame).is_ok())),
                    ("luma", mean(after)),
                    ("mad", if frame == 0 { J::Null } else { mean(delta()) }),
                ]));
            }
        } else if frame > 0 {
            let delta = delta();
            let change = Change {
                frame,
                before,
                after,
                delta,
            };
            if q.cuts.get(boundaries.len()) == Some(&frame) {
                boundaries.push(change);
                start = frame;
            } else if delta > 0 {
                let pos = largest.partition_point(|c| c.delta >= delta);
                largest.insert(pos, change);
                largest.truncate(5);
                start = frame;
            } else if frame - start > longest.1 - longest.0 {
                longest = (start, frame);
            }
        }
        std::mem::swap(&mut prev, &mut pixels);
        before = after;
        frame += 1;
    }
    if frame == 0 {
        return fail("no decoded video frames");
    }
    if let Some(cut) = q.cuts.iter().find(|&&cut| cut >= frame) {
        return fail(&format!("cut {cut} outside {frame} decoded frames"));
    }
    if let Some([_, last]) = q.frames {
        if last >= frame {
            return fail(&format!("frame {last} outside {frame} decoded frames"));
        }
        return Ok(obj([
            ("total_frames", num(frame)),
            ("frames", J::Arr(rows)),
        ]));
    }
    let sample = |(i, sum)| obj([("frame", num(i)), ("luma", mean(sum))]);
    Ok(obj([
        ("frames", num(frame)),
        ("darkest", sample(darkest)),
        ("brightest", sample(brightest)),
        ("cuts", changes(boundaries)),
        ("largest_uncut", changes(largest)),
        (
            "longest_hold",
            if longest.1 > longest.0 {
                obj([("start", num(longest.0)), ("end", num(longest.1))])
            } else {
                J::Null
            },
        ),
    ]))
}
