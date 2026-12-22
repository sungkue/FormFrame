#![allow(clippy::chunks_exact_to_as_chunks)]
//! R2-10 edit and text: a legacy-encoded edit or an unchanged chapter writes the baseline build's
//! bytes (same ffmpeg for both builds); colour, image and marks-table clips, transition aliases,
//! `audio_sources` / `audio_meter`, and sound events from a marks table, checked against the
//! arithmetic of the request (trim, offsets, overlaps), not against a run.
mod common;
use common::{
    TempDir,
    json::{Val, parse_json},
    png::{decode_png_rgb24, write_png_rgba},
    run_cli, run_cli_checked,
};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

/// The first ffmpeg on PATH, given to both builds so their encodes can match byte for byte.
fn ffmpeg() -> Option<PathBuf> {
    let found = std::env::split_paths(&std::env::var_os("PATH")?)
        .flat_map(|d| [d.join("ffmpeg.exe"), d.join("ffmpeg")])
        .find(|p| p.is_file());
    if found.is_none() {
        eprintln!("skipped: no ffmpeg on PATH");
    }
    found
}

fn baseline() -> Option<PathBuf> {
    let p = std::env::var_os("FORMFRAME_BASELINE_EXE").map(PathBuf::from);
    match p {
        Some(p) if p.is_file() => Some(p),
        _ => {
            eprintln!("skipped: no baseline executable (set FORMFRAME_BASELINE_EXE)");
            None
        }
    }
}

/// Runs `job` on `exe` with `FORMFRAME_FFMPEG` = `ff`; the parsed reply, failing on an error.
fn run_with(exe: &Path, ff: &Path, dir: &Path, job: &str) -> Val {
    let mut child = Command::new(exe)
        .args(["submit", "--standalone", "--json", "-"])
        .env("FORMFRAME_FFMPEG", ff)
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(job.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(out.status.success(), "{}: {text}", exe.display());
    parse_json(text.lines().last().unwrap())
}

fn ff(ff: &Path, dir: &Path, args: &[&str]) {
    let out = Command::new(ff)
        .current_dir(dir)
        .args(["-nostdin", "-v", "error", "-y"])
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// 0.5 s 16-bit mono 48 kHz sine `tone.wav`; `a.mp4` (1.5 s, 64x64, 30 fps, with that audio) and
/// `b.mp4` (1.5 s, no audio).
fn media(f: &Path, d: &Path) {
    let n = 24_000u32;
    let mut wav = b"RIFF".to_vec();
    wav.extend((36 + 2 * n).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    for v in [16u32, 1 | (1 << 16), 48_000, 96_000, 2 | (16 << 16)] {
        wav.extend(v.to_le_bytes());
    }
    wav.extend(b"data");
    wav.extend((2 * n).to_le_bytes());
    for i in 0..n {
        wav.extend((((i as f64 * 0.0654).sin() * 9000.) as i16).to_le_bytes());
    }
    fs::write(d.join("tone.wav"), wav).unwrap();
    for (name, px) in [("a", [40u8, 80, 160]), ("b", [200, 120, 30])] {
        fs::write(d.join(format!("{name}.rgb")), px.repeat(64 * 64 * 45)).unwrap();
    }
    let raw = [
        "-f", "rawvideo", "-pix_fmt", "rgb24", "-s", "64x64", "-r", "30", "-i",
    ];
    let enc = ["-c:v", "mpeg4", "-pix_fmt", "yuv420p"];
    ff(
        f,
        d,
        &[
            &raw[..],
            &["a.rgb", "-i", "tone.wav"],
            &enc,
            &["-c:a", "aac", "a.mp4"],
        ]
        .concat(),
    );
    ff(f, d, &[&raw[..], &["b.rgb"], &enc, &["b.mp4"]].concat());
}

/// The RGB of the frame at `t_s` of `video`.
fn frame_at(f: &Path, video: &Path, t_s: f64) -> Vec<u8> {
    let out = Command::new(f)
        .args(["-nostdin", "-v", "error", "-ss", &t_s.to_string(), "-i"])
        .arg(video)
        .args([
            "-frames:v",
            "1",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "pipe:1",
        ])
        .output()
        .unwrap();
    assert!(out.status.success());
    out.stdout
}

/// The error of `job` piped from `dir` (a piped job has no folder: relative inputs come from `dir`).
fn refused(dir: &Path, job: &str) -> String {
    let out = run_cli(
        &["submit", "--standalone", "--json", "-"],
        Some(job),
        Some(dir),
    );
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(!out.status.success(), "{text}");
    parse_json(&text).get("error").as_str().to_owned()
}

fn edit_inputs(f: &Path, d: &Path) {
    media(f, d);
    fs::write(
        d.join("ev.json"),
        r#"{"fps":30,"events":[{"trigger_id":"clang","kind":"enter","frame":12},{"trigger_id":"clang","kind":"enter","time_s":1.2}]}"#,
    )
    .unwrap();
}

fn edit_job(out: &str, extra: &str) -> String {
    format!(
        r#"{{"op":"edit","clips":[{{"video":"a.mp4","trim":[0.1,1.4],"fade_in_s":0.2,"events":"ev.json"}},{{"video":"b.mp4","transition":{{"type":"fade","duration_s":0.4}},"fade_out_s":0.3}},{{"video":"a.mp4","transition":{{"type":"dissolve","duration_s":0.3}}}}],"audio_tracks":[{{"audio":"tone.wav","start_s":0.3,"volume":0.8,"loop":true,"fade_out_s":0.2}}],"event_audio":{{"sounds":{{"clang":{{"audio":"tone.wav","volume":0.5,"delay_s":0.05,"trim":[0,0.2]}}}}}},"width":64,"height":64,"fps":30,"codec":"mpeg4","output":"{out}"{extra}}}"#
    )
}

/// Old request: trims, fades, events from a file, `fade` and `dissolve`, a looped audio track and
/// event sounds. Legacy encoding keeps the baseline MP4 bytes; the new `audio_sources` reply lists
/// the track and the two event sounds where the request puts them, and no replaced clip audio.
#[test]
fn an_edit_without_new_fields_writes_the_baseline_bytes() {
    let Some(f) = ffmpeg() else {
        return;
    };
    let tmp = TempDir::new("thin_w3_r2_10_old");
    let d = tmp.path();
    edit_inputs(&f, d);
    let new = run_with(
        Path::new(common::bin()),
        &f,
        d,
        &edit_job("new.mp4", r#","encoding_profile":"legacy""#),
    );
    if let Some(exe) = baseline() {
        run_with(&exe, &f, d, &edit_job("old.mp4", ""));
        assert!(
            fs::read(d.join("new.mp4")).unwrap() == fs::read(d.join("old.mp4")).unwrap(),
            "the legacy edit changed its bytes"
        );
    }
    let r = new.get("result");
    assert_eq!(r.get("marks"), &Val::Null);
    // 1.3 s + (1.5 - 0.4) s + (1.5 - 0.3) s; frame 12 / 30 fps = 0.4 s, 1.2 s, minus trim 0.1 s, plus delay 0.05 s
    let rows: Vec<(String, [f64; 3])> = r
        .get("audio_sources")
        .get("rows")
        .as_arr()
        .iter()
        .map(|row| {
            let c = row.as_arr();
            (
                c[0].as_str().to_owned(),
                [c[1].as_f64(), c[2].as_f64(), c[3].as_f64()],
            )
        })
        .collect();
    let want = [
        ("clips.0.events.0", [0.35, 0.2, 0.5]),
        ("clips.0.events.1", [1.15, 0.2, 0.5]),
        ("audio_tracks.0", [0.3, 3.3, 0.8]),
    ];
    assert_eq!(rows.len(), want.len(), "{rows:?}");
    for ((from, got), (name, w)) in rows.iter().zip(want) {
        assert_eq!(from, name);
        assert!(
            got.iter().zip(w).all(|(g, w)| (g - w).abs() < 0.006),
            "{from}: {got:?}"
        );
    }
}

#[test]
fn edits_default_to_quality_encoding() {
    let Some(f) = ffmpeg() else {
        return;
    };
    let tmp = TempDir::new("thin_w3_r2_10_quality");
    let d = tmp.path();
    edit_inputs(&f, d);
    // Other edits on the shared daemon can change the idle permits between
    // encodes. Compare profiles with the same FFmpeg and the same worker pool.
    let daemon = common::TestDaemon::configured(None, None, &[("FORMFRAME_FFMPEG", f.as_os_str())]);
    let encode = |name, extra| {
        let out = daemon.submit(&edit_job(name, extra), Some(d));
        let text = std::str::from_utf8(&out.stdout).unwrap();
        assert!(out.status.success(), "{text}");
        parse_json(text)
    };
    let default = encode("default.mp4", "");
    let quality = encode("quality.mp4", r#","encoding_profile":"quality""#);
    let a = default.get("result");
    let b = quality.get("result");
    assert_eq!(a.get("encoder").as_str(), "mpeg4");
    assert!(a.get("audio").get("stream").as_bool());
    for field in [
        "encoder",
        "duration_s",
        "audio",
        "audio_sources",
        "event_sounds",
    ] {
        assert_eq!(a.get(field), b.get(field), "{field}");
    }
    assert!(
        fs::read(d.join("default.mp4")).unwrap() == fs::read(d.join("quality.mp4")).unwrap(),
        "default and explicit quality edit bytes differ"
    );
}

/// A triangle seen by an explicit camera with two chapters (Hangul, descenders, a subtitle, a
/// glyph the default font lacks): the pixels the chapters change are the baseline build's.
#[test]
fn chapters_keep_their_pixels() {
    let (Some(f), Some(exe)) = (ffmpeg(), baseline()) else {
        return;
    };
    let tmp = TempDir::new("thin_w3_r2_10_chapter");
    let d = tmp.path();
    fs::write(
        d.join("tri.gltf"),
        r#"{"asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],"nodes":[{"mesh":0}],"meshes":[{"primitives":[{"attributes":{"POSITION":0},"indices":1}]}],"buffers":[{"byteLength":44,"uri":"data:application/octet-stream;base64,AAAAAAAAAAAAAAAAAACAPwAAAAAAAAAAAAAAAAAAgD8AAAAAAAABAAIAAAA="}],"bufferViews":[{"buffer":0,"byteOffset":0,"byteLength":36},{"buffer":0,"byteOffset":36,"byteLength":6}],"accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]},{"bufferView":1,"componentType":5123,"count":3,"type":"SCALAR"}]}"#,
    )
    .unwrap();
    let chapters = r#","chapters":[{"t0":0,"t1":1,"text":"제1장 시작 Chapter jgpqy","subtitle":"아버지 😀","size":20,"fade_s":0.05},{"t0":0,"t1":1,"text":"Top 한글","position":"top-left","size":14}]"#;
    let job = |out: &str, ch: &str| {
        format!(
            r#"{{"op":"shot","renderer":"cpu","model":"tri.gltf","fps":10,"frame":1,"width":320,"height":180,"floor":false,"camera":{{"pos":[0,0.5,4],"target":[0,0.5,0]}},"output":"{out}"{ch}}}"#
        )
    };
    let new = Path::new(common::bin());
    run_with(new, &f, d, &job("new.png", chapters));
    run_with(new, &f, d, &job("new_plain.png", ""));
    run_with(&exe, &f, d, &job("old.png", chapters));
    run_with(&exe, &f, d, &job("old_plain.png", ""));
    let px = |name: &str| decode_png_rgb24(&d.join(name));
    let (new, new_plain, old, old_plain) = (
        px("new.png"),
        px("new_plain.png"),
        px("old.png"),
        px("old_plain.png"),
    );
    let px3 = |v: &Vec<u8>| v.chunks_exact(3).map(<[u8]>::to_vec).collect::<Vec<_>>();
    let (new, new_plain, old, old_plain) = (px3(&new), px3(&new_plain), px3(&old), px3(&old_plain));
    let mut text = 0;
    for k in 0..old.len() {
        if old[k] == old_plain[k] {
            assert_eq!(new[k], new_plain[k], "pixel {k} gained ink");
        } else if new_plain[k] == old_plain[k] {
            // where the picture under the text is the same in both builds, the text over it is too
            text += 1;
            assert_eq!(new[k], old[k], "chapter pixel {k} changed");
        }
    }
    assert!(text > 300, "{text} text pixels over an unchanged picture");
}

/// Red 1 s then blue 1 s with `crossfade` 0.5 s: 1.5 s long, and the middle of the blend
/// (0.75 s) is the half-way mix (128, 0, 128). A colour-only edit has no size of its own.
#[test]
fn colour_clips_crossfade_through_the_half_way_mix() {
    let Some(f) = ffmpeg() else {
        return;
    };
    let tmp = TempDir::new("thin_w3_r2_10_colour");
    let d = tmp.path();
    let r = run_cli_checked(
        d,
        None,
        r#"{"op":"edit","width":64,"height":48,"clips":[{"color":[255,0,0],"duration_s":1},{"color":[0,0,255],"duration_s":1,"transition":{"type":"crossfade","duration_s":0.5}}],"output":"c.mp4"}"#,
    );
    let r = r.get("result");
    assert!((r.get("duration_s").as_f64() - 1.5).abs() < 1e-9, "{r:?}");
    assert_eq!(r.get("fps").as_f64(), 30.);
    let rgb = frame_at(&f, &d.join("c.mp4"), 0.75);
    let p = &rgb[(24 * 64 + 32) * 3..][..3];
    assert!(
        p[0].abs_diff(128) <= 12 && p[1] <= 12 && p[2].abs_diff(128) <= 12,
        "{p:?}"
    );
    let leftovers: Vec<_> = fs::read_dir(d)
        .unwrap()
        .filter_map(|e| Some(e.ok()?.file_name().to_string_lossy().into_owned()))
        .filter(|n| n.starts_with('.'))
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
    let e = refused(
        d,
        r#"{"op":"edit","clips":[{"color":[0,0,0],"duration_s":1}],"output":"none.mp4","dry_run":true}"#,
    );
    assert!(e.contains("give width and height"), "{e}");
    let e = refused(
        d,
        r#"{"op":"edit","width":64,"height":48,"clips":[{"color":[0,0,0]}],"output":"none.mp4","dry_run":true}"#,
    );
    assert!(e.contains("clips[0]") && e.contains("duration_s"), "{e}");
}

/// A still picture lasts its `duration_s` at the picture's size; a shot's marks table on the next
/// clip places event sounds and `audio_tracks[].start_s` at marks mapped across the cut; the
/// measured output comes back as `audio_meter`, which a dry run lists in `adjusted`.
#[test]
fn image_and_marks_table_clips_place_sounds_at_shot_marks() {
    let Some(f) = ffmpeg() else {
        return;
    };
    let tmp = TempDir::new("thin_w3_r2_10_marks");
    let d = tmp.path();
    media(&f, d);
    write_png_rgba(&d.join("g.png"), 32, 32, &[0, 200, 0, 255].repeat(32 * 32));
    let table = r#"{"fps":30,"window":[0,45],"cols":["name","frame","video_s"],"rows":[["hit",30,1],["hit",45,1.5],["late",44,1.467]]}"#;
    let job = format!(
        r#"{{"op":"edit","width":64,"height":64,"clips":[{{"image":"g.png","duration_s":1.2}},{{"video":"a.mp4","trim":[0.5,1.45],"events":{table},"transition":{{"type":"dip_white","duration_s":0.4}}}}],"audio_tracks":[{{"audio":"tone.wav","start_s":"hit-0.5s"}}],"keep_clip_audio":true,"event_audio":{{"sounds":{{"hit":"tone.wav"}}}},"audio_meter":true,"output":"m.mp4"}}"#
    );
    let r = run_cli_checked(d, None, &job);
    let r = r.get("result");
    // clip 1 starts at 1.2 - 0.4 = 0.8 s and keeps 0.5-1.45 s: hit 1 -> 1.3, hit 1.5 and late are cut
    let marks = r.get("marks").get("rows").as_arr();
    assert_eq!(marks.len(), 1, "{marks:?}");
    assert_eq!(marks[0].as_arr()[0].as_str(), "hit");
    assert!((marks[0].as_arr()[1].as_f64() - 1.3).abs() < 1e-6);
    let sounds = r.get("event_sounds").as_arr();
    assert_eq!(sounds.len(), 1);
    assert!((sounds[0].get("time_s").as_f64() - 1.3).abs() < 1e-6);
    let track = r
        .get("audio_sources")
        .get("rows")
        .as_arr()
        .iter()
        .find(|row| row.as_arr()[0].as_str() == "audio_tracks.0")
        .unwrap()
        .clone();
    assert!(
        (track.as_arr()[1].as_f64() - 0.8).abs() < 0.006,
        "{track:?}"
    );
    assert!(r.get("audio_meter").get("total").get("lufs_i").as_f64() > -70.);
    let green = frame_at(&f, &d.join("m.mp4"), 0.2);
    assert!(
        green[1] > 170 && green[0] < 40 && green[2] < 40,
        "{:?}",
        &green[..3]
    );

    let dry = run_cli_checked(
        d,
        None,
        &job.replace("\"m.mp4\"", "\"dry.mp4\",\"dry_run\":true"),
    );
    let listed =
        dry.get("adjusted").as_arr().iter().any(|a| {
            a.get("field").as_str() == "audio_meter" && a.get("why").as_str() == "dry_run"
        });
    assert!(listed, "{dry:?}");
    let e = refused(
        d,
        &job.replace("hit-0.5s", "roar")
            .replace("\"m.mp4\"", "\"x.mp4\""),
    );
    assert!(e.contains("roar") && e.contains("0.50-1.45"), "{e}");
}

/// The sound op takes a shot's marks table as `shots[].events`: each mark is an event of its
/// name at its `video_s`, plus the shot's `offset_s`.
#[test]
fn sound_events_come_from_a_marks_table() {
    let tmp = TempDir::new("thin_w3_r2_10_sound");
    let job = r#"{"op":"sound","dry_run":true,"duration_s":3,"shots":[{"offset_s":1,"events":{"fps":30,"window":[30,90],"cols":["name","frame","video_s"],"rows":[["0:hit",45,0.5],["line1",60,1],["0:hit",75,1.5]]}}],"layers":[{"id":"hit","on":{"match":"0:hit"},"source":{"noise":"white"},"env":{"a":0.001,"d":0.1,"s":0}}]}"#;
    let r = run_cli_checked(tmp.path(), None, job);
    let p = r.get("result").get("preview");
    let t = p
        .get("event_cols")
        .as_arr()
        .iter()
        .position(|c| c.as_str() == "t_s")
        .unwrap();
    let times: Vec<f64> = p
        .get("events")
        .as_arr()
        .iter()
        .map(|e| e.as_arr()[t].as_f64())
        .collect();
    assert_eq!(times, [1.5, 2.5]);
}

/// A stand-in FFmpeg that lists `h264_nvenc` and encodes it as `mpeg4`: the encoder FormFrame picks
/// is a hardware one, whose memory macOS and Linux cannot read. That is null, not 0, also when the
/// frames were rendered on the CPU. A CPU-only job keeps 0.
#[cfg(unix)]
#[test]
fn a_hardware_encoder_leaves_gpu_memory_unmeasured() {
    use std::os::unix::fs::PermissionsExt;
    let Some(f) = ffmpeg() else {
        return;
    };
    let tmp = TempDir::new("thin_w3_r2_10_hw");
    let d = tmp.path();
    let bin = d.join("bin");
    fs::create_dir(&bin).unwrap();
    let fake = bin.join("ffmpeg");
    fs::write(
        &fake,
        format!(
            r#"#!/bin/sh
case " $* " in *" -encoders "*)
    "{0}" "$@"; echo " V....D h264_nvenc stand-in"; exit;;
esac
skip=
for a; do
    shift
    if [ -n "$skip" ]; then skip=; continue; fi
    case "$a" in
        h264_nvenc) set -- "$@" mpeg4;;
        -preset|-rc|-cq|-b:v) skip=1;;
        *) set -- "$@" "$a";;
    esac
done
exec "{0}" "$@"
"#,
            f.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&fake, fs::Permissions::from_mode(0o755)).unwrap();
    ff(
        &f,
        d,
        &[
            "-f",
            "lavfi",
            "-i",
            "color=red:s=192x128:r=10:d=0.5",
            "-c:v",
            "mpeg4",
            "in.mp4",
        ],
    );
    let edit = r#"{"op":"edit","clips":[{"video":"in.mp4"}],"width":192,"height":128,"fps":10,"output":"edit-MODE.mp4"}"#;
    let shot = r#"{"op":"shot","camera":{"pos":[0,1,4],"target":[0,0,0]},"start_frame":0,"end_frame":1,"width":192,"height":128,"output":"shot-MODE.mp4"}"#;
    for job in [edit, shot] {
        for (renderer, unmeasured) in [("auto", true), ("cpu", false)] {
            let mut child = Command::new(common::bin())
                .args(["submit", "--no-daemon", "--json", "-"])
                .env("FORMFRAME_FFMPEG", &fake)
                .env("FORMFRAME_RENDERER", renderer)
                // the FFmpeg cache of this stand-in stays out of the shared one
                .env("TMPDIR", d)
                .current_dir(d)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let mut stdin = child.stdin.take().unwrap();
            stdin
                .write_all(job.replace("MODE", renderer).as_bytes())
                .unwrap();
            drop(stdin);
            let out = child.wait_with_output().unwrap();
            let text = String::from_utf8_lossy(&out.stdout).into_owned();
            assert!(out.status.success(), "{text}");
            let reply = parse_json(text.lines().last().unwrap());
            let encoder = reply.get("result").get("encoder").as_str();
            assert_eq!(encoder == "h264_nvenc", unmeasured, "{text}");
            let want = if unmeasured { Val::Null } else { Val::Num(0.) };
            let peak = reply.get("metrics").get("gpu_dedicated_sample_peak_bytes");
            assert_eq!(peak, &want, "{renderer}: {text}");
        }
    }
}
