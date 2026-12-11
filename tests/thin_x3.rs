//! Thin-engine behavior of framing-qa and edit: measurements without default judgment, no
//! suggested camera guesses, word-boundary bone roles, open transitions, events by video_s.
mod common;
use common::{
    TempDir, esc_path,
    glb::{Gltf, build_glb},
    json::{Val, parse_json},
    run_cli, run_cli_checked,
};
use std::{fs, path::Path, process::Command};

/// Static (unskinned) model: a `Hips` box and a `LeftElbow` box, as named nodes.
fn write_boxes(dir: &Path) {
    let mut g = Gltf {
        bin: Vec::new(),
        bvs: Vec::new(),
        accs: Vec::new(),
    };
    let hips = g.mesh([-0.2, -0.1, -0.1], [0.2, 0.1, 0.1], None);
    let elbow = g.mesh([-0.05, -0.15, -0.05], [0.05, 0.15, 0.05], None);
    let doc = format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0,1]}}],
"nodes":[{{"name":"Hips","mesh":0,"translation":[0,0.9,0]}},{{"name":"LeftElbow","mesh":1,"translation":[0.4,1.3,0]}}],
"meshes":[{hips},{elbow}],"buffers":[{{"byteLength":{}}}],"bufferViews":[{}],"accessors":[{}]}}"#,
        g.bin.len(),
        g.bvs.join(","),
        g.accs.join(",")
    );
    fs::write(dir.join("boxes.glb"), build_glb(&doc, &g.bin)).unwrap();
}

#[test]
fn elbow_is_not_a_weapon_and_framing_has_no_suggested_patches() {
    let dir = TempDir::new("x3_elbow");
    write_boxes(dir.path());
    // The camera looks away from the model, so every bone is out of frame and listed with its role.
    let r = run_cli_checked(
        dir.path(),
        Some(1),
        r#"{"op":"framing-qa","model":"boxes.glb","frame":0,"width":64,"height":64,
            "camera":{"pos":[0,1,3],"target":[0,1,6]}}"#,
    );
    let r = r.get("result");
    let spans = r.get("out_of_frame_spans").as_arr();
    let elbow = spans
        .iter()
        .find(|s| s.get("bone").as_str() == "LeftElbow")
        .expect("LeftElbow is behind the camera");
    assert_eq!(elbow.get("role").as_str(), "body", "{elbow:?}");
    assert_eq!(r.get("status").as_str(), "warn");
    assert_eq!(r.get("suggested_patches"), &Val::Null, "{r:?}");

    // bone_roles wins over the name rule.
    let r = run_cli_checked(
        dir.path(),
        Some(1),
        r#"{"op":"framing-qa","model":"boxes.glb","frame":0,"width":64,"height":64,
            "camera":{"pos":[0,1,3],"target":[0,1,6]},"bone_roles":{"LeftElbow":"hand"}}"#,
    );
    let role = r
        .get("result")
        .get("out_of_frame_spans")
        .as_arr()
        .iter()
        .find(|s| s.get("bone").as_str() == "LeftElbow")
        .map(|s| s.get("role").as_str().to_owned());
    assert_eq!(role.as_deref(), Some("hand"));
}

#[test]
fn line_of_action_crossing_is_data_unless_the_rule_is_asked_for() {
    let dir = TempDir::new("x3_loa");
    write_boxes(dir.path());
    let job = |rule: &str| {
        format!(
            r#"{{"op":"framing-qa","width":320,"height":180{rule},
            "actors":[{{"model":"boxes.glb","offset":[-1.5,0,0]}},{{"model":"boxes.glb","offset":[1.5,0,0]}}],
            "cuts":[{{"frame":0,"camera":{{"pos":[0,1.4,3.2],"target":[0,1.1,0]}}}},
                    {{"frame":0,"camera":{{"pos":[0,1.4,-3.2],"target":[0,1.1,0]}}}}]}}"#
        )
    };
    let r = run_cli_checked(dir.path(), Some(1), &job(""));
    let r = r.get("result");
    let loa = r.get("line_of_action_violations").as_arr();
    assert_eq!(loa.len(), 1, "{r:?}");
    assert_eq!(loa[0].get("from_frame").as_f64(), 0.0);
    assert_eq!(loa[0].get("to_frame").as_f64(), 1.0);
    assert_ne!(
        loa[0].get("side_before").as_f64(),
        loa[0].get("side_after").as_f64()
    );
    assert_ne!(r.get("status").as_str(), "fail", "{r:?}");
    assert_eq!(r.get("suggested_patches"), &Val::Null, "{r:?}");

    let r = run_cli_checked(dir.path(), Some(1), &job(r#","line_of_action_rule":true"#));
    assert_eq!(r.get("result").get("status").as_str(), "fail");
}

#[test]
fn framing_qa_runs_fields_it_cannot_honour_and_lists_them() {
    let dir = TempDir::new("x3_unsupported");
    write_boxes(dir.path());
    // The baseline ran these requests and ignored both fields.
    let r = run_cli_checked(
        dir.path(),
        Some(1),
        r#"{"op":"framing-qa","model":"boxes.glb","frame":0,"camera_mode":"first_person",
            "camera":{"pos":[0,1,3],"target":[0,1,0],"show_fp_camera":false}}"#,
    );
    assert_eq!(r.get("result").get("frames_checked").as_f64(), 1.0, "{r:?}");
    let rows = r.get("adjusted").as_arr();
    for field in ["camera_mode", "camera.show_fp_camera"] {
        let row = rows
            .iter()
            .find(|a| a.get("field").as_str() == field)
            .unwrap_or_else(|| panic!("no adjusted row for {field}: {rows:?}"));
        assert_eq!(
            row.get("why").as_str(),
            "unsupported_in_framing_qa",
            "{row:?}"
        );
        assert_eq!(row.get("used"), &Val::Null, "{row:?}");
    }
}

/// A 1 s 64x64 30 fps clip and a 0.1 s tone; None when no ffmpeg is on PATH.
fn media(dir: &Path) -> Option<()> {
    Command::new("ffmpeg").arg("-version").output().ok()?;
    let raw = dir.join("clip.rgb");
    fs::write(&raw, vec![40u8; 64 * 64 * 3 * 30]).unwrap();
    let made = Command::new("ffmpeg")
        .current_dir(dir)
        .args([
            "-nostdin", "-v", "error", "-f", "rawvideo", "-pix_fmt", "rgb24", "-s", "64x64", "-r",
            "30", "-i", "clip.rgb", "-c:v", "mpeg4", "-pix_fmt", "yuv420p", "-y", "clip.mp4",
        ])
        .status()
        .unwrap();
    assert!(made.success());
    // 48 kHz 16-bit mono PCM WAV
    let (rate, n) = (48_000u32, 4_800u32);
    let mut wav = Vec::new();
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + n * 2).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&rate.to_le_bytes());
    wav.extend_from_slice(&(rate * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&(n * 2).to_le_bytes());
    for i in 0..n {
        let s = (std::f64::consts::TAU * 1000.0 * i as f64 / rate as f64).sin() * 20_000.0;
        wav.extend_from_slice(&(s as i16).to_le_bytes());
    }
    fs::write(dir.join("tone.wav"), wav).unwrap();
    Some(())
}

/// `edit --dry-run` response of `job` run in `dir`; the preview is `result.preview`.
fn edit_preview(dir: &Path, job: &str) -> Val {
    let out = run_cli(
        &["submit", "--standalone", "--dry-run", "--json", "-"],
        Some(job),
        Some(dir),
    );
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(out.status.success(), "{text}");
    let v = parse_json(&text);
    assert_eq!(v.get("error"), &Val::Null, "{text}");
    v
}

#[test]
fn edit_accepts_any_documented_xfade_transition() {
    let dir = TempDir::new("x3_xfade");
    if media(dir.path()).is_none() {
        return;
    }
    let out = esc_path(&dir.path().join("out.mp4"));
    let r = edit_preview(
        dir.path(),
        &format!(
            r#"{{"op":"edit","output":"{out}","clips":[{{"video":"clip.mp4"}},
            {{"video":"clip.mp4","transition":{{"type":"circleopen","duration_s":0.2}}}}]}}"#
        ),
    );
    let p = r.get("result").get("preview");
    assert!((p.get("duration_s").as_f64() - 1.8).abs() < 0.01, "{p:?}");
    let starts = p.get("clip_starts_s").as_arr();
    assert!((starts[1].as_f64() - 0.8).abs() < 0.01, "{p:?}");
}

#[test]
fn edit_places_events_by_video_s() {
    let dir = TempDir::new("x3_video_s");
    if media(dir.path()).is_none() {
        return;
    }
    let out = esc_path(&dir.path().join("out.mp4"));
    // time_s counts from shot frame 0 and lies past this 1 s clip; video_s is inside it.
    let r = edit_preview(
        dir.path(),
        &format!(
            r#"{{"op":"edit","output":"{out}","clips":[{{"video":"clip.mp4","events":[
                {{"trigger_id":"hit","time_s":5.0,"video_s":0.5}},
                {{"trigger_id":"hit","time_s":5.0}}]}}],
            "event_audio":{{"sounds":{{"hit":"tone.wav"}}}}}}"#
        ),
    );
    let p = r.get("result").get("preview");
    assert_eq!(p.get("event_sfx").as_f64(), 1.0, "{p:?}");
    let placed = p.get("event_sounds").as_arr();
    assert_eq!(placed.len(), 1, "{p:?}");
    assert_eq!(placed[0].get("trigger_id").as_str(), "hit");
    assert!(
        (placed[0].get("time_s").as_f64() - 0.5).abs() < 1e-9,
        "{p:?}"
    );
    // the request's input paths reach the reply resolved, as `output` does
    assert!(
        placed[0].get("audio").as_str().ends_with("tone.wav"),
        "{p:?}"
    );
    // the clip has no audio stream: the output's audio is the one event sound
    let audio = p.get("audio");
    assert_eq!(audio.get("stream"), &Val::Bool(true), "{p:?}");
    assert_eq!(
        [
            audio.get("clip_audio").as_f64(),
            audio.get("tracks").as_f64(),
            audio.get("event_sounds").as_f64()
        ],
        [0.0, 0.0, 1.0],
        "{p:?}"
    );
}

#[test]
fn edit_drops_events_before_the_video_start() {
    let dir = TempDir::new("x3_before_start");
    if media(dir.path()).is_none() {
        return;
    }
    // events_out of a shot with start_frame 9 at 30 fps: the first event fired before it
    fs::write(
        dir.path().join("events.json"),
        r#"{"fps":30,"events":[{"frame":3,"time_s":0.1,"video_s":-0.2,"trigger_id":"hit","kind":"enter"},
            {"frame":15,"time_s":0.5,"video_s":0.2,"trigger_id":"hit","kind":"enter"}]}"#,
    )
    .unwrap();
    let out = esc_path(&dir.path().join("out.mp4"));
    let r = edit_preview(
        dir.path(),
        &format!(
            r#"{{"op":"edit","output":"{out}","clips":[{{"video":"clip.mp4"}}],
            "event_audio":{{"events":"events.json","sounds":{{"hit":"tone.wav"}}}}}}"#
        ),
    );
    let placed = r.get("result").get("preview").get("event_sounds").as_arr();
    assert_eq!(placed.len(), 1, "{r:?}");
    assert!(
        (placed[0].get("time_s").as_f64() - 0.2).abs() < 1e-9,
        "{r:?}"
    );
    let rows = r.get("adjusted").as_arr();
    let row = rows
        .iter()
        .find(|a| a.get("field").as_str() == "event_audio.events.0")
        .unwrap_or_else(|| panic!("no adjusted row for the early event: {rows:?}"));
    assert_eq!(row.get("why").as_str(), "before_video_start");
}
