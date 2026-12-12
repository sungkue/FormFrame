mod common;

use common::{TempDir, json::parse_json, run_cli};

fn video() -> TempDir {
    let dir = TempDir::new("region");
    let mut bytes = b"YUV4MPEG2 W4 H2 F24:1 Ip A1:1 C444 XCOLORRANGE=LIMITED\n".to_vec();
    for (a, b, outside) in [(16, 16, 16), (20, 40, 50), (40, 20, 50), (40, 20, 200)] {
        bytes.extend_from_slice(b"FRAME\n");
        bytes.extend_from_slice(&[outside, outside, outside, outside, outside, a, b, outside]);
        bytes.extend_from_slice(&[128; 16]);
    }
    std::fs::write(dir.path().join("one take.y4m"), bytes).unwrap();
    dir
}

fn region(dir: &TempDir, rect: &str, frames: &str, ok: bool) -> common::json::Val {
    let out = run_cli(
        &[
            "tool",
            "region",
            "one take.y4m",
            "--rect",
            rect,
            "--frames",
            frames,
            "--json",
        ],
        None,
        Some(dir.path()),
    );
    assert_eq!(out.status.success(), ok, "{out:?}");
    let value = parse_json(&String::from_utf8(out.stdout).unwrap());
    if !ok {
        assert!(!value.get("error").as_str().is_empty());
    }
    value
}

#[test]
fn reports_pixel_differences_at_equal_mean_and_ignores_changes_outside() {
    let dir = video();
    assert_eq!(
        region(&dir, "1,1,2,1", "1,3", true),
        parse_json(
            r#"{"rect":[1,1,2,1],"frames":[
            {"frame":1,"luma":30,"mad":null},
            {"frame":2,"luma":30,"mad":20},
            {"frame":3,"luma":30,"mad":0}]}"#
        )
    );
    assert_eq!(
        region(&dir, "3,1,1,1", "3,3", true),
        parse_json(r#"{"rect":[3,1,1,1],"frames":[{"frame":3,"luma":200,"mad":null}]}"#)
    );
}

#[test]
fn accepts_the_frame_range_before_the_rectangle() {
    let dir = video();
    let out = run_cli(
        &[
            "tool",
            "region",
            "one take.y4m",
            "--frames",
            "1,3",
            "--rect",
            "1,1,2,1",
            "--json",
        ],
        None,
        Some(dir.path()),
    );
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        parse_json(&String::from_utf8(out.stdout).unwrap()),
        region(&dir, "1,1,2,1", "1,3", true)
    );
}

#[test]
fn rejects_clamped_rectangles_and_incomplete_windows() {
    let dir = video();
    for rect in [
        "3,0,2,1",
        "0,1,1,2",
        "1,1,0,1",
        "-1,0,1,1",
        "0,0,1",
        "0,0,1,1,vflip",
    ] {
        region(&dir, rect, "1,2", false);
    }
    for frames in ["2,1", "0,4", "4,4", "1,2,3", "0,-1"] {
        region(&dir, "1,1,2,1", frames, false);
    }
}
