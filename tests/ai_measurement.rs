mod common;
use common::{
    TempDir,
    json::{Val, parse_json},
    run_cli, run_cli_checked,
};
use std::fs;

const PLATE: &str =
    r#""op":"shot","camera":{"pos":[0,0,3],"target":[0,0,0]},"width":48,"height":32"#;

#[test]
fn probe_lines_belong_to_the_job_and_follow_output_frames() {
    let tmp = TempDir::new("probe_order");
    let dir = tmp.path().join("work");
    fs::create_dir(&dir).unwrap();
    let job = format!(
        r#"{{{PLATE},"renderer":"cpu","format":"png_seq","start_frame":7,"end_frame":23,"output":"seq","probe_json":"stats.jsonl"}}"#
    );
    fs::write(dir.join("scene.json"), job).unwrap();
    let out = run_cli(
        &[
            "shot",
            "--standalone",
            "--threads",
            "4",
            "--json",
            "work/scene.json",
        ],
        None,
        Some(tmp.path()),
    );
    assert!(out.status.success(), "{out:?}");
    assert!(!tmp.path().join("stats.jsonl").exists());
    let lines = fs::read_to_string(dir.join("stats.jsonl")).unwrap();
    let frames: Vec<_> = lines
        .lines()
        .map(|l| parse_json(l).get("frame").as_f64() as usize)
        .collect();
    assert_eq!(frames, (7..=23).collect::<Vec<_>>());
}

#[test]
fn refused_shots_preserve_probe_and_image_together() {
    let tmp = TempDir::new("probe_error");
    let dir = tmp.path();
    let image = dir.join("still.png");
    let log = dir.join("stats.jsonl");
    let run = |extra: &str, flags: &[&str]| {
        let job = format!(
            r#"{{{PLATE},"renderer":"cpu","frame":0,"output":"still.png","probe_json":"stats.jsonl"{extra}}}"#
        );
        let mut args = vec!["submit", "--standalone", "--json"];
        args.extend(flags);
        args.push("-");
        let out = run_cli(&args, Some(&job), Some(dir));
        assert!(!out.status.success(), "{out:?}");
        parse_json(&String::from_utf8(out.stdout).unwrap())
            .get("error")
            .as_str()
            .to_owned()
    };
    let bad = r#","auto":{"exposure":{"meter_frame":15}}"#;
    assert!(run(bad, &[]).contains("meter_frame"));
    assert!(!log.exists() && !image.exists());
    assert!(run(r#","passes":["depth"]"#, &["--dry-run"]).contains("probe_json"));
    assert!(run(r#","camera_out":"stats.jsonl""#, &[]).contains("duplicate output path"));
    assert!(run("", &["--explore", "exposure=0:1"]).contains("probe_json"));
    assert!(!log.exists() && !image.exists());
    fs::write(&log, "saved").unwrap();
    assert!(run("", &[]).contains("stats.jsonl"));
    assert!(!image.exists());
    fs::write(&image, b"original").unwrap();
    assert!(run(bad, &["--final"]).contains("meter_frame"));
    assert_eq!(fs::read(&image).unwrap(), b"original");
    assert_eq!(fs::read(&log).unwrap(), b"saved");
}

#[test]
fn a_missing_rgb_pass_leaves_bounded_values_unmeasured() {
    let tmp = TempDir::new("probe_no_rgb");
    let job = format!(
        r#"{{{PLATE},"renderer":"cpu","frame":0,"passes":["depth"],"output":"depth.png","probe_thresholds":{{"black":{{"max":0.2}}}}}}"#
    );
    let r = run_cli_checked(tmp.path(), Some(1), &job);
    let probe = r.get("result").get("probe");
    assert_eq!(
        probe.get("unmeasured").as_arr(),
        &[Val::Str("black".into())]
    );
    assert_eq!(probe.get("codes"), &Val::Null);
    assert_eq!(probe.get("black"), &Val::Null);
}

#[test]
fn first_probe_counts_the_text_in_the_delivered_frame() {
    let tmp = TempDir::new("probe_composite");
    let job = r#"{"op":"shot","renderer":"auto","frame":0,"width":320,"height":160,
        "camera":{"pos":[0,0,3],"target":[0,0,0]},"background":[0,0,0],
        "ui":{"texts":[{"text":"HELLO","size":0.15,"at":[0.5,0.5],"fade_in_s":0,"outline":false}]},
        "output":"frame.png","probe_thresholds":{"black":{"max":0.9999}}}"#;
    let reply = run_cli_checked(tmp.path(), Some(1), job);
    let probe = reply.get("result").get("probe");
    let (_, _, pixels) = common::png::decode_stored_png_rgb(&tmp.path().join("frame.png"));
    let clipped = pixels
        .iter()
        .filter(|p| p.iter().all(|&c| c >= 250))
        .count();
    assert!(clipped > 0);
    let expected = clipped as f64 / pixels.len() as f64;
    assert!((probe.get("clipped").as_f64() - expected).abs() < 0.00005);
    assert_eq!(probe.get("codes"), &Val::Null);
}
