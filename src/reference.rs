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
    let mut p = Command::new(crate::render_types::ffprobe())
        .args(["-v", "error", "-select_streams", "v:0", section])
        .args(["-show_entries", entries, "-of", "csv=p=0"])
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()?;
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
        return fail("ffprobe failed");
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
    if v.is_empty()
        || v.len() > 256
        || v.iter().any(|i| *i >= n)
        || v.windows(2).any(|p| p[1] <= p[0])
    {
        return fail("frames must be 1..256 distinct increasing reference indices");
    }
    Ok(v)
}
pub fn review(j: &J) -> R<J> {
    let path = Path::new(j["video"].s()?);
    let pts = timestamps(path)?;
    let selected = frames(j, &pts)?;
    let side = j["size"].opt_u(192)?;
    let cols = j["columns"].opt_u(4)?.min(selected.len());
    if !(32..=1024).contains(&side) || cols == 0 || cols > 16 || side * side * cols > 8_388_608 {
        return fail(&format!(
            "{}: size {side} must be 32..=1024 px, columns {cols} 1..=16, and size x size x columns <= 8388608",
            j["op"].s()?
        ));
    }
    let overlay = if j["op"].s()? == "overlay" {
        let d = if let Ok(s) = j["views2d"].s() {
            crate::landmarks::read(Path::new(s), j)?
        } else {
            j["views2d"].clone()
        };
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
                if d["joints"][k.as_str()].items()?.len() != pts.len() {
                    return fail("overlay detection and decoded video length differ");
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
    let rows = selected.len().div_ceil(cols);
    let mut png = Png::new(Path::new(j["output"].s()?), cols * side, rows * side)?;
    // the decoder's own thread count (bit-exact at any count); scaling stays single-threaded
    let mut proc=Command::new(crate::render_types::ffmpeg()).args(["-hide_banner","-loglevel","error","-nostdin","-i"]).arg(path).args(["-map","0:v:0","-an","-sn","-vf",&format!("scale={side}:{side}:force_original_aspect_ratio=decrease,pad={side}:{side}:(ow-iw)/2:(oh-ih)/2"),"-filter_threads","1","-threads","1","-fps_mode","passthrough","-pix_fmt","rgb24","-f","rawvideo","pipe:1"]).stdin(Stdio::null()).stdout(Stdio::piped()).spawn()?;
    let decoded = (|| -> R<(Vec<J>, Vec<J>)> {
        crate::system::encoder(&proc)?;
        let mut reader = BufReader::new(proc.stdout.take().ok_or("ffmpeg output")?);
        let mut band = Image::new(cols * side, side);
        let mut frame = Image::new(side, side);
        let mut prev = vec![0u8; frame.rgb.len()];
        let mut idx = 0;
        let mut motion = vec![];
        let mut evidence = vec![];
        for (i, &t) in pts.iter().enumerate() {
            reader
                .read_exact(&mut frame.rgb)
                .map_err(|e| format!("decode frame {i}: {e}"))?;
            let delta = if i == 0 {
                0.
            } else {
                frame
                    .rgb
                    .iter()
                    .step_by(12)
                    .zip(prev.iter().step_by(12))
                    .map(|(a, b)| a.abs_diff(*b) as f64)
                    .sum::<f64>()
                    / frame.rgb.len().div_ceil(12) as f64
            };
            motion.push(delta);
            prev.copy_from_slice(&frame.rgb);
            if selected.get(idx) == Some(&i) {
                if let Some((d, edges, k, ox, oy)) = &overlay {
                    for (a, b) in edges {
                        let pt = |key: &str| -> R<Option<(f64, f64)>> {
                            let row = &d["joints"][key].items()?[i];
                            if *row == J::Null {
                                return Ok(None);
                            }
                            let v = row.items()?;
                            if v.len() < 2 || v.len() > 3 {
                                return fail("bad overlay pixel point");
                            }
                            if v.len() == 3 && v[2].f()? <= 0. {
                                return Ok(None);
                            }
                            Ok(Some((ox + k * v[0].f()?, oy + k * v[1].f()?)))
                        };
                        if let (Some(a), Some(b)) = (pt(a)?, pt(b)?) {
                            frame.line(a, b, [51, 244, 186]);
                            for o in -1..=1 {
                                frame.put(a.0 as i32 + o, a.1 as i32, [255, 100, 54]);
                                frame.put(a.0 as i32, a.1 as i32 + o, [255, 100, 54])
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
                    band = Image::new(cols * side, side)
                }
            }
            crate::tick()?
        }
        let mut tail = [0u8; 1];
        if reader.read(&mut tail)? != 0 {
            return fail("decoded frame count disagrees with ffprobe");
        }
        let mut peaks = (1..motion.len())
            .filter(|&i| {
                motion[i] > 0.1
                    && motion[i] >= motion[i - 1]
                    && motion.get(i + 1).is_none_or(|x| motion[i] >= *x)
            })
            .collect::<Vec<_>>();
        peaks.sort_by(|a, b| motion[*b].total_cmp(&motion[*a]));
        let mut chosen: Vec<usize> = vec![];
        for i in peaks {
            if chosen.iter().all(|k| (pts[i] - pts[*k]).abs() >= 0.10) {
                chosen.push(i);
                if chosen.len() == 8 {
                    break;
                }
            }
        }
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
        return fail("ffmpeg reference decode failed");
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
    let source_fps = clip.source_fps();
    let sfps = rate(&j["source_fps"], source_fps.unwrap_or(30.))?;
    let fps = rate(&j["fps"], sfps)?;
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
        ("source_fps", J::Num(sfps)),
        (
            "source_fps_inferred",
            J::Bool(j["source_fps"] == J::Null && clip.fps_is_inferred()),
        ),
        ("output_fps", J::Num(fps)),
        ("anchors", arr(report)),
    ]))
}
