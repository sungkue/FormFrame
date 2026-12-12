mod common;
use common::{TempDir, fixtures::build_action_gltf, json::parse_json, run_cli, run_cli_checked};

fn camera(dir: &TempDir, args: &[&str], ok: bool) -> common::json::Val {
    let mut command = vec!["tool", "camera-motion", "one take.json", "--json"];
    command.extend(args);
    let out = run_cli(&command, None, Some(dir.path()));
    let text = String::from_utf8(out.stdout).unwrap();
    assert_eq!(out.status.success(), ok, "{command:?} {text}");
    let result = parse_json(&text);
    if !ok {
        assert!(!result.get("error").as_str().is_empty());
    }
    result
}

#[test]
fn splits_absolute_frames_before_measuring_speed_reversal_rotation_and_zoom() {
    let dir = TempDir::new("camera_motion");
    std::fs::write(
        dir.path().join("one take.json"),
        r#"{"fps":2,"frames":[
        {"frame":10,"time_s":5,"pos":[0,0,0],"rot_quat":[0,0,0,1],"fov_deg":60},
        {"frame":11,"time_s":5.5,"pos":[3,4,0],"rot_quat":[0,0,0,-2],"fov_deg":60},
        {"frame":12,"time_s":6,"pos":[0,0,0],"rot_quat":[0,1,0,1],"fov_deg":55},
        {"frame":13,"time_s":6.5,"pos":[0,0,1],"rot_quat":[0,-1,0,-1],"fov_deg":55},
        {"frame":14,"time_s":7,"pos":[99,0,0],"rot_quat":[0,0,0,1],"fov_deg":90},
        {"frame":15,"time_s":7.5,"pos":[99,0,0],"rot_quat":[0,0,0,1],"fov_deg":90},
        {"frame":16,"time_s":8,"pos":[-99,0,0],"rot_quat":[0,0,0,1],"fov_deg":40}
    ]}"#,
    )
    .unwrap();
    let out = camera(&dir, &["--cuts", "14,16"], true);
    assert_eq!(
        out,
        parse_json(
            r#"{"fps":2,"shots":[
        {"start":10,"end":13,"distance_m":11,"entry_m_s":10,"exit_m_s":2,
         "peak_speed_m_s":{"frame":11,"value":10},"peak_accel_m_s2":{"frame":11,"value":40},
         "peak_rotation_deg_s":{"frame":12,"value":180},"peak_fov_deg_s":{"frame":12,"value":10}},
        {"start":14,"end":15,"distance_m":0,"entry_m_s":0,"exit_m_s":0,
         "peak_speed_m_s":{"frame":15,"value":0},"peak_accel_m_s2":null,
         "peak_rotation_deg_s":{"frame":15,"value":0},"peak_fov_deg_s":{"frame":15,"value":0}},
        {"start":16,"end":16,"distance_m":0,"entry_m_s":null,"exit_m_s":null,
         "peak_speed_m_s":null,"peak_accel_m_s2":null,"peak_rotation_deg_s":null,"peak_fov_deg_s":null}
    ]}"#
        )
    );
    for cuts in ["10", "9", "17", "12,12", "13,12", "11,", "x"] {
        camera(&dir, &["--cuts", cuts], false);
    }
}

#[test]
fn detail_uses_absolute_frames_and_neighbors_within_the_shot() {
    let dir = TempDir::new("camera_detail");
    std::fs::write(
        dir.path().join("one take.json"),
        r#"{"fps":2,"frames":[
        {"frame":10,"time_s":5,"pos":[0,0,0],"rot_quat":[0,0,0,1],"fov_deg":60},
        {"frame":11,"time_s":5.5,"pos":[3,4,0],"rot_quat":[0,1,0,1],"fov_deg":55},
        {"frame":12,"time_s":6,"pos":[0,0,0],"rot_quat":[0,1,0,1],"fov_deg":55},
        {"frame":13,"time_s":6.5,"pos":[99,0,0],"rot_quat":[0,0,0,1],"fov_deg":90}
    ]}"#,
    )
    .unwrap();
    let detail = camera(&dir, &["--frames", "11,11", "--cuts", "13"], true);
    assert_eq!(
        detail,
        parse_json(
            r#"{"fps":2,"frames":[
        {"frame":11,"time_s":5.5,"is_cut":false,"speed_m_s":10,"accel_m_s2":40,"rotation_deg_s":180,"fov_deg_s":10}
    ]}"#
        )
    );
    let all = camera(&dir, &["--cuts", "13", "--frames", "10,13"], true);
    let frames = all.get("frames").as_arr();
    assert!(!frames[0].get("is_cut").as_bool());
    assert_eq!(frames[2].get("accel_m_s2"), &common::json::Val::Null);
    assert_eq!(frames[2].get("rotation_deg_s").as_f64(), 0.);
    assert!(frames[3].get("is_cut").as_bool());
    assert_eq!(frames[3].get("speed_m_s"), &common::json::Val::Null);
    for range in ["9,10", "11,14", "13,11", "1,2,3", "1,36001"] {
        camera(&dir, &["--frames", range], false);
    }
    camera(&dir, &["--frames", "11,11", "--frames", "12,12"], false);
}

#[test]
fn reads_a_real_shot_track_without_rendering_images() {
    let dir = TempDir::new("camera_out");
    build_action_gltf(dir.path(), "hero", [1.; 4], 1.);
    run_cli_checked(
        dir.path(),
        Some(1),
        r#"{"op":"shot","model":"hero.gltf","width":64,"height":64,"start_frame":5,"end_frame":7,
        "fps":24,"passes":[],"camera_out":"one take.json","track_space":"unity",
        "camera_keys":[{"frame":5,"pos":[0,1,5],"target":[0,1,0],"fov_deg":50},
                       {"frame":7,"pos":[0,1,3],"target":[0,1,0],"fov_deg":50}]}"#,
    );
    let result = camera(&dir, &[], true);
    let shot = &result.get("shots").as_arr()[0];
    assert_eq!(shot.get("start").as_f64(), 5.);
    assert_eq!(shot.get("end").as_f64(), 7.);
    assert_eq!(shot.get("distance_m").as_f64(), 2.);
    assert_eq!(shot.get("peak_speed_m_s").get("value").as_f64(), 24.);
}

#[test]
fn rejects_malformed_camera_tracks() {
    let dir = TempDir::new("bad_camera");
    let row = r#"{"frame":0,"time_s":0,"pos":[0,0,0],"rot_quat":[0,0,0,1],"fov_deg":55}"#;
    for frames in [
        String::new(),
        format!("{row},{row}"),
        format!(
            "{row},{}",
            row.replace("frame\":0", "frame\":2")
                .replace("time_s\":0", "time_s\":1")
        ),
        row.replace("\"time_s\":0", "\"time_s\":1"),
        row.replace("[0,0,0,1]", "[0,0,0,0]"),
        row.replace("[0,0,0]", "[0,0]"),
        row.replace("55", "180"),
        row.replace("55", "1e999"),
        row.replace("55", "55,\"projection\":\"ortho\""),
    ] {
        std::fs::write(
            dir.path().join("one take.json"),
            format!(r#"{{"fps":2,"frames":[{frames}]}}"#),
        )
        .unwrap();
        camera(&dir, &[], false);
    }
}
