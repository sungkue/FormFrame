mod common;

use common::{
    TempDir,
    json::{Val, parse_json},
    run_cli,
};
use std::{fs, process::Command};

fn fixture() -> TempDir {
    let dir = TempDir::new("screening");
    let mut bytes = b"YUV4MPEG2 W64 H36 F10:1 Ip A1:1 Cmono XCOLORRANGE=FULL\n".to_vec();
    for (index, luma) in [32, 32, 32, 200, 32, 120, 32, 32, 32, 32]
        .into_iter()
        .enumerate()
    {
        bytes.extend_from_slice(b"FRAME\n");
        let mut row = [luma; 64];
        if index == 8 {
            row[21] = 64;
            row[22] = 0;
        }
        bytes.extend_from_slice(&row.repeat(36));
    }
    fs::write(dir.path().join("one take.y4m"), bytes).unwrap();
    dir
}

fn screening(dir: &TempDir, args: &[&str], success: bool) -> Val {
    let mut cmd = vec!["tool", "screening", "--json"];
    cmd.extend(args);
    let out = run_cli(&cmd, None, Some(dir.path()));
    assert_eq!(out.status.success(), success, "{cmd:?} {out:?}");
    let result = parse_json(&String::from_utf8(out.stdout).unwrap());
    if !success {
        assert!(!result.get("error").as_str().is_empty());
    }
    result
}

#[test]
fn separates_a_flash_from_equal_mean_edge_shimmer_and_ignores_both_sides_of_cuts() {
    let dir = fixture();
    let result = screening(&dir, &["one take.y4m", "--cuts", "3,4,7"], true);
    assert_eq!(result.get("audio"), &Val::Null);
    assert_eq!(result.get("video").get("fps").as_f64(), 10.);
    let shots = result.get("shots").as_arr();
    assert_eq!(shots.len(), 4);
    assert_eq!(shots[0].get("pumping"), &Val::Null);
    assert_eq!(
        shots[1],
        parse_json(r#"{"first":3,"last":3,"pumping":null,"edge_shimmer":null}"#)
    );
    assert_eq!(
        shots[2].get("pumping"),
        &parse_json(r#"{"frame":5,"score":88}"#)
    );
    assert_eq!(shots[2].get("edge_shimmer"), &Val::Null);
    assert_eq!(shots[3].get("pumping"), &Val::Null);
    let shimmer = shots[3].get("edge_shimmer");
    assert_eq!(shimmer.get("frame").as_f64(), 8.);
    assert_eq!(
        shimmer.get("score").as_f64(),
        128. * 36. / (63. * 36. + 64. * 35.)
    );
    let whole = screening(&dir, &["one take.y4m"], true);
    assert_eq!(
        whole.get("shots").as_arr()[0]
            .get("pumping")
            .get("frame")
            .as_f64(),
        3.
    );
}

fn mux(dir: &TempDir, channels: &str, samples: &[u8]) {
    fs::write(dir.path().join("sound.pcm"), samples).unwrap();
    let out = Command::new("ffmpeg")
        .current_dir(dir.path())
        .args([
            "-nostdin",
            "-v",
            "error",
            "-n",
            "-i",
            "one take.y4m",
            "-f",
            "s16le",
            "-ar",
            "48000",
            "-ac",
            channels,
            "-i",
            "sound.pcm",
            "-vf",
            r"setpts=PTS+gte(N\,5)*2",
            "-af",
            "asetpts=N/SR/TB+0.125/TB",
            "-fps_mode",
            "vfr",
            "-c:v",
            "ffv1",
            "-c:a",
            "pcm_s16le",
            "delivery.mkv",
        ])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
}

#[test]
fn measures_presentation_gap_audio_offsets_and_stereo_levels() {
    let dir = fixture();
    let mut pcm = vec![];
    for i in 0..36000 {
        let phase = i as f64 * std::f64::consts::TAU / 48.;
        for amplitude in [16384., 8192.] {
            pcm.extend_from_slice(&((phase.sin() * amplitude).round() as i16).to_le_bytes());
        }
    }
    mux(&dir, "2", &pcm);
    let result = screening(&dir, &["delivery.mkv"], true);
    let video = result.get("video");
    assert_eq!(video.get("frames").as_f64(), 10.);
    assert_eq!(
        video.get("max_interval"),
        &parse_json(r#"{"frame":5,"ms":300}"#)
    );
    assert_eq!(video.get("min_interval").get("ms").as_f64(), 100.);
    assert_eq!(video.get("duration_s").as_f64(), 1.2);
    let audio = result.get("audio");
    assert_eq!(audio.get("start_offset_ms").as_f64(), 125.);
    assert!((audio.get("duration_s").as_f64() - 0.75).abs() < 0.002);
    assert!((audio.get("end_offset_ms").as_f64() + 325.).abs() < 2.);
    assert!((audio.get("left_minus_right_db").as_f64() - 6.02).abs() < 0.01);
    assert!((audio.get("true_peak_dbtp").as_f64() + 6.02).abs() < 0.1);
    assert!((audio.get("integrated_lufs").as_f64() + 8.1).abs() < 0.3);
}

#[test]
fn detail_separates_missing_neighbors_from_zero_and_keeps_actual_timestamps() {
    let dir = fixture();
    let detail = screening(
        &dir,
        &["one take.y4m", "--cuts", "3,4,7", "--frames", "1,8"],
        true,
    );
    let frames = detail.get("frames").as_arr();
    assert_eq!(frames.len(), 8);
    assert_eq!(frames[0].get("pumping").as_f64(), 0.);
    assert_eq!(frames[1].get("pumping"), &Val::Null);
    assert!(frames[2].get("is_cut").as_bool());
    assert_eq!(frames[2].get("edge_shimmer"), &Val::Null);
    assert_eq!(frames[4].get("pumping").as_f64(), 88.);
    assert_eq!(frames[4].get("edge_shimmer").as_f64(), 0.);
    assert!(frames[7].get("edge_shimmer").as_f64() > 0.);
    for range in ["2,1", "-1,0", "0,10", "0,36000"] {
        screening(&dir, &["one take.y4m", "--frames", range], false);
    }
    mux(&dir, "1", &vec![0; 72000]);
    let detail = screening(
        &dir,
        &["delivery.mkv", "--frames", "5,5", "--cuts", "7"],
        true,
    );
    let frame = &detail.get("frames").as_arr()[0];
    assert_eq!(frame.get("frame").as_f64(), 5.);
    assert!((frame.get("time_s").as_f64() - 0.7).abs() < 1e-6);
    assert_eq!(frame.get("pumping").as_f64(), 88.);
    assert_eq!(detail.get("video").get("frames").as_f64(), 10.);
    assert_eq!(detail.get("audio").get("start_offset_ms").as_f64(), 125.);
}

#[test]
fn distinguishes_silent_mono_from_no_audio() {
    let dir = fixture();
    mux(&dir, "1", &vec![0; 72000]);
    let result = screening(&dir, &["delivery.mkv"], true);
    let audio = result.get("audio");
    assert_eq!(audio.get("channels").as_f64(), 1.);
    assert_eq!(audio.get("rms_dbfs").as_arr(), &[Val::Null]);
    for key in ["left_minus_right_db", "integrated_lufs", "true_peak_dbtp"] {
        assert_eq!(audio.get(key), &Val::Null);
    }
}

#[test]
fn rejects_bad_cuts_and_bad_input() {
    let dir = fixture();
    for cuts in ["0", "2,2", "4,2", "1,", "10"] {
        screening(&dir, &["one take.y4m", "--cuts", cuts], false);
    }
    fs::write(dir.path().join("empty.mp4"), []).unwrap();
    for file in ["empty.mp4", "absent.mp4"] {
        screening(&dir, &[file], false);
    }
}
