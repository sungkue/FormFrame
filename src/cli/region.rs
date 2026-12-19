use super::reel::{frame_range, numbers};
use crate::{J, R, arr, fail, num, obj};
use std::process::Command;

pub(super) fn report(args: &[String]) -> R<J> {
    let (file, rect, frames) = match args {
        [file, a, rect, b, frames]
            if !file.starts_with('-') && a == "--rect" && b == "--frames" =>
        {
            (file, rect, frames)
        }
        [file, a, frames, b, rect]
            if !file.starts_with('-') && a == "--frames" && b == "--rect" =>
        {
            (file, rect, frames)
        }
        _ => return fail("expected VIDEO --rect x,y,w,h --frames first,last --json"),
    };
    let [x, y, w, h] = numbers(rect, "--rect")?;
    let [first, last] = frame_range(frames)?;
    if w == 0 || h == 0 {
        return fail("--rect width and height must be positive");
    }
    let path = std::path::absolute(file)?;
    if !path.is_file() {
        return fail(&format!("expected a local video file: {}", path.display()));
    }
    // FFmpeg silently clamps crop origins. A zero dimension makes an out-of-bounds crop fail.
    let filter = format!(
        "trim=start_frame={first}:end_frame={},crop='if(gte(iw,{}),{w},0)':'if(gte(ih,{}),{h},0)':{x}:{y}:exact=1,format=yuv444p,metadata=mode=delete,signalstats,metadata=mode=print:file=-",
        last as u64 + 1,
        x as u64 + w as u64,
        y as u64 + h as u64
    );
    let out = crate::media::child_output(
        Command::new(crate::media::ffmpeg())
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
                &filter,
                "-filter_threads",
                "1",
                "-fps_mode",
                "passthrough",
                "-f",
                "null",
                "-",
            ]),
    )?;
    if !out.status.success() {
        return crate::fail_hint(
            format!(
                "region decode failed, check --rect and video: {}",
                String::from_utf8_lossy(&out.stderr)
            ),
            crate::media::FF_HINT,
        );
    }
    let stats = std::str::from_utf8(&out.stdout)?;
    let values = |key: &'static str| stats.lines().filter_map(move |s| s.strip_prefix(key));
    let means = values("lavfi.signalstats.YAVG=");
    let differences = values("lavfi.signalstats.YDIF=");
    let mut rows = Vec::new();
    for (i, (mean, delta)) in means.zip(differences).enumerate() {
        rows.push(obj([
            ("frame", num(first + i)),
            ("luma", J::Num(mean.parse()?)),
            (
                "mad",
                if i == 0 {
                    J::Null
                } else {
                    J::Num(delta.parse()?)
                },
            ),
        ]));
    }
    if rows.len() != last - first + 1 {
        return fail(&format!(
            "expected frames {first}..={last}, measured {} frames",
            rows.len()
        ));
    }
    Ok(obj([
        ("rect", arr([x, y, w, h].map(num))),
        ("frames", J::Arr(rows)),
    ]))
}
