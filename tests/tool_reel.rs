mod common;

use common::{TempDir, json::parse_json, run_cli};

fn reel(frames: impl IntoIterator<Item = [u8; 2]>) -> TempDir {
    let dir = TempDir::new("reel");
    let mut bytes = b"YUV4MPEG2 W64 H36 F24:1 Ip A1:1 Cmono XCOLORRANGE=FULL\n".to_vec();
    for halves in frames {
        bytes.extend_from_slice(b"FRAME\n");
        for sample in halves {
            bytes.extend_from_slice(&[sample; 64 * 18]);
        }
    }
    std::fs::write(dir.path().join("one take.y4m"), bytes).unwrap();
    dir
}

#[test]
fn reports_cut_pairs_and_within_shot_changes_in_decoded_order() {
    let dir = reel([0, 0, 255, 255, 255, 255, 180, 120, 180].map(|g| [g; 2]));
    let out = run_cli(
        &["tool", "reel", "one take.y4m", "--cuts", "2,4", "--json"],
        None,
        Some(dir.path()),
    );
    let json = String::from_utf8(out.stdout).unwrap();
    assert!(out.status.success(), "{json} {:?}", out.stderr);
    assert_eq!(
        parse_json(&json),
        parse_json(
            r#"{
        "frames":9,
        "darkest":{"frame":0,"luma":0},
        "brightest":{"frame":2,"luma":255},
        "cuts":[{"frame":2,"before":0,"after":255,"mad":255},
                {"frame":4,"before":255,"after":255,"mad":0}],
        "largest_uncut":[{"frame":6,"before":255,"after":180,"mad":75},
                         {"frame":7,"before":180,"after":120,"mad":60},
                         {"frame":8,"before":120,"after":180,"mad":60}],
        "longest_hold":{"start":0,"end":1}
    }"#
        )
    );
}

#[test]
fn detail_reports_every_pair_including_declared_cuts_and_holds() {
    let dir = reel([4, 8, 8, 12, 6].map(|g| [g; 2]));
    let out = run_cli(
        &[
            "tool",
            "reel",
            "one take.y4m",
            "--frames",
            "1,3",
            "--cuts",
            "3",
            "--json",
        ],
        None,
        Some(dir.path()),
    );
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        parse_json(&String::from_utf8(out.stdout).unwrap()),
        parse_json(
            r#"{
        "total_frames":5,"frames":[
        {"frame":1,"is_cut":false,"luma":8,"mad":4},
        {"frame":2,"is_cut":false,"luma":8,"mad":0},
        {"frame":3,"is_cut":true,"luma":12,"mad":4}
    ]}"#
        )
    );
    let first = run_cli(
        &["tool", "reel", "one take.y4m", "--frames", "0,0", "--json"],
        None,
        Some(dir.path()),
    );
    assert!(first.status.success(), "{first:?}");
    assert_eq!(
        parse_json(&String::from_utf8(first.stdout).unwrap())
            .get("frames")
            .as_arr()[0]
            .get("mad"),
        &common::json::Val::Null
    );
    for extra in [
        ["--frames", "1,5"],
        ["--frames", "4,2"],
        ["--frames", "1,36001"],
    ] {
        let mut args = vec!["tool", "reel", "one take.y4m", "--json"];
        args.extend(extra);
        let out = run_cli(&args, None, Some(dir.path()));
        assert!(!out.status.success(), "{out:?}");
        assert!(
            !parse_json(&String::from_utf8(out.stdout).unwrap())
                .get("error")
                .as_str()
                .is_empty()
        );
    }
}

#[test]
fn equal_mean_motion_is_not_a_hold() {
    let dir = reel([[0, 200], [200, 0]].repeat(4));
    let out = run_cli(
        &["tool", "reel", "one take.y4m", "--json"],
        None,
        Some(dir.path()),
    );
    assert!(out.status.success(), "{out:?}");
    let json = parse_json(&String::from_utf8(out.stdout).unwrap());
    let changes = json.get("largest_uncut").as_arr();
    assert_eq!(changes.len(), 5);
    assert_eq!(changes[4].get("frame").as_f64(), 5.);
    assert_eq!(changes[4].get("mad").as_f64(), 200.);
    assert_eq!(json.get("longest_hold"), &common::json::Val::Null);
}

#[test]
fn rejects_bad_cut_lists_and_absent_or_undecodable_video() {
    let dir = reel([[0; 2]; 2]);
    std::fs::write(dir.path().join("empty.mp4"), []).unwrap();
    std::fs::write(dir.path().join("broken.mp4"), b"not a movie").unwrap();
    for args in [
        vec!["one take.y4m", "--cuts"],
        vec!["one take.y4m", "--cuts", "1,"],
        vec!["one take.y4m", "--cuts", "0"],
        vec!["one take.y4m", "--cuts", "1,1"],
        vec!["one take.y4m", "--cuts", "2"],
        vec!["absent.mp4"],
        vec!["empty.mp4"],
        vec!["broken.mp4"],
    ] {
        let mut command = vec!["tool", "reel", "--json"];
        command.extend(args);
        let out = run_cli(&command, None, Some(dir.path()));
        assert!(!out.status.success(), "{command:?}");
        assert!(
            !parse_json(&String::from_utf8(out.stdout).unwrap())
                .get("error")
                .as_str()
                .is_empty()
        );
    }
}
