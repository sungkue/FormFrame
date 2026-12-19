use crate::timeline::ease;
use crate::{
    R, fail,
    image::{Image, Png},
    json::*,
    model::{Model, export},
    tracks::rate,
};
use std::{
    io::{BufRead, BufReader, Read},
    path::Path,
    process::{Command, Stdio},
};
/// Presentation time of every frame of the first video stream, ascending: the packets' times
/// (no decode; packets come in decode order, hence the sort), or the decoded frames' times when a
/// packet has none.
pub(crate) fn timestamps(path: &Path) -> R<Vec<f64>> {
    let pts = match probe_times(path, true)? {
        Some(mut pts) => {
            pts.sort_by(f64::total_cmp);
            pts
        }
        None => {
            probe_times(path, false)?.ok_or("reference frame missing presentation timestamp")?
        }
    };
    if pts.windows(2).any(|w| w[1] <= w[0]) {
        return fail("reference timestamps must be increasing");
    }
    Ok(pts)
}
/// One ffprobe pass: packet `pts_time` (discarded packets left out) or decoded frame
/// `best_effort_timestamp_time`; `None` at the first time that is `N/A`.
fn probe_times(path: &Path, packets: bool) -> R<Option<Vec<f64>>> {
    let (section, entries) = if packets {
        ("-show_packets", "packet=pts_time,flags")
    } else {
        ("-show_frames", "frame=best_effort_timestamp_time")
    };
    let mut p = Command::new(crate::media::ffprobe())
        .args(["-v", "error", "-select_streams", "v:0", section])
        .args(["-show_entries", entries, "-of", "csv=p=0"])
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(crate::media::launch_error)?;
    let result = (|| -> R<Option<Vec<f64>>> {
        crate::system::encoder(&p)?;
        let mut pts = vec![];
        for line in BufReader::new(p.stdout.take().ok_or("ffprobe output")?).lines() {
            let line = line?;
            let mut cells = line.split(',');
            let cell = cells.next().unwrap_or("").trim();
            if cell.is_empty() || cell.starts_with("side_data") {
                continue;
            }
            if packets && cells.next().is_some_and(|flags| flags.contains('D')) {
                continue;
            }
            let Ok(t) = cell.parse::<f64>() else {
                if cell == "N/A" {
                    return Ok(None);
                }
                continue;
            };
            if !t.is_finite() {
                return fail("reference timestamps must be increasing");
            }
            pts.push(t);
            if pts.len() % 60 == 0 {
                // past the old fixed cap (MAX_FRAMES timestamps) the list must fit the budget
                if pts.len() > crate::validate::MAX_FRAMES {
                    crate::dynamics::check_track_size(
                        "reference timestamps",
                        pts.len() as f64,
                        std::mem::size_of::<f64>(),
                        "trim the video",
                    )?;
                }
                crate::tick()?
            }
        }
        if pts.is_empty() {
            return fail("no video frames");
        }
        Ok(Some(pts))
    })();
    // stopped early (error or a time that is N/A): its exit status says nothing
    let stopped = !matches!(result, Ok(Some(_)));
    if stopped {
        let _ = p.kill();
    }
    let status = p.wait()?;
    let r = result?;
    if !stopped && !status.success() {
        return crate::fail_hint("ffprobe failed", crate::media::FF_HINT);
    }
    Ok(r)
}
fn frames(j: &J, pts: &[f64]) -> R<Vec<usize>> {
    let n = pts.len();
    let v = if j["frames"] != J::Null {
        j["frames"]
            .items()?
            .iter()
            .map(J::u)
            .collect::<R<Vec<_>>>()?
    } else {
        let c = 12.min(n);
        (0..c).map(|i| i * (n - 1) / (c - 1).max(1)).collect()
    };
    if v.is_empty() || v.iter().any(|i| *i >= n) || v.windows(2).any(|p| p[1] <= p[0]) {
        return fail("frames must contain distinct increasing reference indices");
    }
    Ok(v)
}
fn mean_change(rgb: &[u8], previous: &[u8]) -> f64 {
    rgb.iter()
        .zip(previous)
        .map(|(a, b)| u64::from(a.abs_diff(*b)))
        .sum::<u64>() as f64
        / rgb.len() as f64
}

fn motion_peaks(motion: &[f64], pts: &[f64], report_bytes: usize) -> R<Vec<usize>> {
    let mut peaks = (1..motion.len())
        .filter(|&i| {
            motion[i] > 0.1
                && motion[i] >= motion[i - 1]
                && motion.get(i + 1).is_none_or(|x| motion[i] >= *x)
        })
        .collect::<Vec<_>>();
    peaks.sort_by(|a, b| motion[*b].total_cmp(&motion[*a]));
    // Timestamps increase with frame index. Only the nearest accepted frame
    // on each side can be too close to this peak.
    let mut accepted = std::collections::BTreeSet::<usize>::new();
    let mut chosen = vec![];
    for i in peaks {
        if accepted
            .range(..i)
            .next_back()
            .is_some_and(|&k| pts[i] - pts[k] < 0.10)
            || accepted
                .range(i..)
                .next()
                .is_some_and(|&k| pts[k] - pts[i] < 0.10)
        {
            continue;
        }
        if chosen.len() >= report_bytes / 1024 {
            return fail("motion peak report exceeds working memory, trim the video");
        }
        accepted.insert(i);
        chosen.push(i);
    }
    Ok(chosen)
}

pub fn review(j: &J) -> R<J> {
    let path = Path::new(j["video"].s()?);
    let pts = timestamps(path)?;
    let selected = frames(j, &pts)?;
    let side = j["size"].opt_u(192)?;
    let cols = j["columns"].opt_u(4)?.min(selected.len());
    if side < 32 || cols == 0 {
        return fail("reference and overlay need size >= 32 px and at least one column");
    }
    let rows = selected.len().div_ceil(cols);
    let width = cols.saturating_mul(side);
    let height = rows.saturating_mul(side);
    if width.max(height) > i32::MAX as usize {
        return fail("contact sheet dimensions exceed the PNG format");
    }
    // The PNG writer streams tile rows. Budget one band, two RGB tiles,
    // scanline buffers and the per-frame analysis rather than the whole sheet.
    let workspace = side
        .saturating_mul(side)
        .saturating_mul(3)
        .saturating_mul(cols + 2)
        .saturating_add(width.saturating_mul(12))
        .saturating_add(4 << 20)
        .saturating_add(pts.len().saturating_mul(64))
        .saturating_add(selected.len().saturating_mul(1024));
    let Some(report_bytes) = crate::system::mem_budget_bytes().checked_sub(workspace) else {
        return fail(
            "contact sheet exceeds working memory, reduce size, columns or selected frames",
        );
    };
    let overlay = if j["op"].s()? == "overlay" {
        let d = crate::landmarks::video_track(j, None)?;
        let [w, h] = j["source_size"].numbers::<2>()?;
        if w <= 0. || h <= 0. {
            return fail("source_size must be positive");
        }
        let scale = side as f64 / w.max(h);
        let mut edges = vec![];
        for e in j["edges"].items()? {
            let e = e.items()?;
            if e.len() != 2 {
                return fail("edge needs two joint names");
            }
            let a = e[0].s()?.to_owned();
            let b = e[1].s()?.to_owned();
            for k in [&a, &b] {
                let count = d["joints"][k.as_str()]
                    .items()
                    .map_err(|_| format!("overlay: missing views2d joint {k}"))?
                    .len();
                if count != pts.len() {
                    return fail(&format!(
                        "overlay: joint {k} has {count} frames, video has {}",
                        pts.len()
                    ));
                }
            }
            edges.push((a, b))
        }
        Some((
            d,
            edges,
            scale,
            (side as f64 - w * scale) / 2.,
            (side as f64 - h * scale) / 2.,
        ))
    } else {
        None
    };
    if j["dry_run"] == J::Bool(true) {
        return Ok(obj([
            ("source_frames", num(pts.len())),
            ("selected_frames", num(selected.len())),
        ]));
    }
    let mut png = Png::new(Path::new(j["output"].s()?), width, height)?;
    // the decoder's own thread count (bit-exact at any count); scaling stays single-threaded
    let mut proc=Command::new(crate::media::ffmpeg()).args(["-hide_banner","-loglevel","error","-nostdin","-i"]).arg(path).args(["-map","0:v:0","-an","-sn","-vf",&format!("scale={side}:{side}:force_original_aspect_ratio=decrease,pad={side}:{side}:(ow-iw)/2:(oh-ih)/2"),"-filter_threads","1","-threads","1","-fps_mode","passthrough","-pix_fmt","rgb24","-f","rawvideo","pipe:1"]).stdin(Stdio::null()).stdout(Stdio::piped()).spawn().map_err(crate::media::launch_error)?;
    let decoded = (|| -> R<(Vec<J>, Vec<J>)> {
        crate::system::encoder(&proc)?;
        let mut reader = BufReader::new(proc.stdout.take().ok_or("ffmpeg output")?);
        let mut band = Image::new(cols * side, side);
        let mut frame = Image::new(side, side);
        let mut prev = vec![0u8; frame.rgb.len()];
        let mut idx = 0;
        let mut motion = Vec::with_capacity(pts.len());
        let mut evidence = vec![];
        for (i, &t) in pts.iter().enumerate() {
            reader
                .read_exact(&mut frame.rgb)
                .map_err(|e| format!("decode frame {i}: {e}"))?;
            let delta = if i == 0 {
                0.
            } else {
                mean_change(&frame.rgb, &prev)
            };
            motion.push(delta);
            prev.copy_from_slice(&frame.rgb);
            if selected.get(idx) == Some(&i) {
                if let Some((d, edges, k, ox, oy)) = &overlay {
                    for (a, b) in edges {
                        let pt = |key: &str| -> R<Option<(f64, f64)>> {
                            Ok(crate::stages::points(&d["joints"][key].items()?[i])?
                                .map(|(x, y, _)| (ox + k * x, oy + k * y)))
                        };
                        if let (Some(a), Some(b)) = (pt(a)?, pt(b)?) {
                            frame.line(a, b, [51, 244, 186]);
                            for o in -1..=1 {
                                frame.put(
                                    (a.0 as i32).saturating_add(o),
                                    a.1 as i32,
                                    [255, 100, 54],
                                );
                                frame.put(
                                    a.0 as i32,
                                    (a.1 as i32).saturating_add(o),
                                    [255, 100, 54],
                                )
                            }
                        }
                    }
                }
                frame.label(4, 4, &format!("F{i}  {t:.3} S"));
                let col = idx % cols;
                band.paste(col * side, 0, &frame);
                evidence.push(obj([
                    ("frame", num(i)),
                    ("pts_s", J::Num(t)),
                    ("row", num(idx / cols)),
                    ("column", num(col)),
                ]));
                idx += 1;
                if col + 1 == cols || idx == selected.len() {
                    png.rows(&band)?;
                    band.rgb.as_chunks_mut::<3>().0.fill([42, 48, 57]);
                }
            }
            crate::tick()?
        }
        let mut tail = [0u8; 1];
        if reader.read(&mut tail)? != 0 {
            return fail("decoded frame count disagrees with ffprobe");
        }
        let chosen = motion_peaks(&motion, &pts, report_bytes)?;
        Ok((
            evidence,
            chosen
                .into_iter()
                .map(|i| {
                    obj([
                        ("frame", num(i)),
                        ("pts_s", J::Num(pts[i])),
                        ("mean_pixel_change_0_255", J::Num(motion[i])),
                    ])
                })
                .collect(),
        ))
    })();
    if decoded.is_err() {
        let _ = proc.kill();
    }
    let status = proc.wait()?;
    let (evidence, peaks) = decoded?;
    if !status.success() {
        return crate::fail_hint("ffmpeg reference decode failed", crate::media::FF_HINT);
    }
    png.finish()?;
    Ok(obj([
        ("source_frames", num(pts.len())),
        ("selected", arr(evidence)),
        ("motion_peaks", arr(peaks)),
    ]))
}
pub fn align(m: &Model, j: &J) -> R<J> {
    let pts = timestamps(Path::new(j["video"].s()?))?;
    let clip = m.clip(j["source_clip"].s()?)?;
    let sfps = rate(&j["source_fps"], 30.)?;
    let fps = rate(&j["fps"], 30.)?;
    let mut pins = vec![];
    let mut report = vec![];
    let mut first = 0.;
    for k in j["keys"].items()? {
        let f = k["video_frame"].u()?;
        let t = *pts.get(f).ok_or("reference frame out of range")?;
        let src = k["clip_frame"].f()?;
        if src < 0. || src / sfps > clip.duration + 0.5 / sfps {
            return fail("source key outside clip");
        }
        if pins.is_empty() {
            first = t
        }
        let out = ((t - first) * fps).round() as usize;
        if pins.last().is_some_and(|&(s, o, _)| src < s || out <= o) {
            return fail("anchors must advance in video/output time and not reverse source time");
        }
        ease(&k["curve"], 0.5)?;
        pins.push((src, out, &k["curve"]));
        report.push(obj([
            ("video_frame", num(f)),
            ("clip_frame", J::Num(src)),
            ("pts_s", J::Num(t)),
            ("output_frame", num(out)),
            (
                "quantization_ms",
                J::Num(1000. * (out as f64 / fps - (t - first))),
            ),
        ]))
    }
    if pins.len() < 2 {
        return fail("align needs at least two anchors");
    }
    let count = pins.last().unwrap().1 + 1;
    // past the old fixed cap (36001 frames, 1e6 frames x bones) the poses and their export copy
    // must fit the budget
    if count > 36001 || count.saturating_mul(m.names.len()) > 1_000_000 {
        crate::dynamics::check_track_size(
            "align poses (frames x bones)",
            count as f64 * m.names.len() as f64,
            2 * std::mem::size_of::<crate::math::Tr>(),
            "use fewer output frames (anchor video_frame span or fps)",
        )?;
    }
    let mut poses = Vec::with_capacity(count);
    poses.push(clip.pose(m, pins[0].0 / sfps));
    for pair in pins.windows(2) {
        let (a, start, curve) = pair[0];
        let (b, end, _) = pair[1];
        for f in start + 1..=end {
            let u = ease(curve, (f - start) as f64 / (end - start) as f64)?;
            poses.push(clip.pose(m, (a + (b - a) * u) / sfps));
            crate::tick()?
        }
    }
    export(
        m,
        j["clip"].s()?,
        fps,
        &poses,
        false,
        Path::new(j["output"].s()?),
        j["keep_static_bones"] == J::Bool(true),
    )?;
    Ok(obj([
        ("frames", num(count)),
        ("fps", J::Num(fps)),
        ("anchors", arr(report)),
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn motion_uses_all_channels_and_reports_all_separated_peaks() -> R<()> {
        for channel in 0..3 {
            let mut rgb = [0; 6];
            rgb[3 + channel] = 180;
            assert_eq!(mean_change(&rgb, &[0; 6]), 30.);
        }
        let pts: Vec<_> = (0..21).map(|i| i as f64 * 0.08).collect();
        let motion: Vec<_> = (0..21).map(|i| if i % 2 == 1 { 1. } else { 0. }).collect();
        assert_eq!(
            motion_peaks(&motion, &pts, usize::MAX)?,
            (1..21).step_by(2).collect::<Vec<_>>()
        );
        assert_eq!(
            motion_peaks(&[0., 2., 0., 5.], &[0., 0.1, 0.12, 0.16], usize::MAX)?,
            vec![3]
        );
        assert!(motion_peaks(&motion, &pts, 0).is_err());
        Ok(())
    }
    #[test]
    fn contact_sheet_accepts_more_than_256_frames() -> R<()> {
        let job = obj([("frames", arr((0..257).map(num)))]);
        assert_eq!(frames(&job, &[0.; 257])?.len(), 257);
        Ok(())
    }
}
