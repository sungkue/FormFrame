//! The DOF focus a shot uses is reported with what set it (`result.auto.dof_focus_m`), and the probe measures how far
//! the focus blurs the subject against its own on-screen size (`probe.defocus_ratio`); a code comes only from a
//! `probe_thresholds` bound. The depth range and the shadow fit come from the scene bounds, not from where
//! `camera.target` sits.
mod common;

use common::{
    TempDir,
    glb::{PbrMat, SceneGlbBuilder},
    json::{Val, parse_result},
    png::decode_stored_png_rgb,
    run_cli,
};
use std::{fs, path::Path};

fn submit(dir: &Path, job: &str) -> Result<Val, String> {
    let out = run_cli(
        &["submit", "--standalone", "--json", "-"],
        Some(job),
        Some(dir),
    );
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    if out.status.success() {
        Ok(parse_result(&stdout))
    } else {
        Err(stdout + &String::from_utf8_lossy(&out.stderr))
    }
}

/// `box.glb`: a 1 m box around its origin.
fn write_box(dir: &Path) {
    let mut glb = SceneGlbBuilder::new();
    glb.add_box(
        [0.0, 0.0, 0.0],
        [1.0, 1.0, 1.0],
        &PbrMat::new("hull", [0.8, 0.2, 0.15], 0.0, 0.6),
    );
    fs::write(dir.join("box.glb"), glb.build()).unwrap();
}

/// A `size` m box 90 m down -Z, seen by a camera at the origin whose target only sets the direction (1 m ahead);
/// `fields` are more job fields, each with its leading comma.
fn shot(dir: &Path, size: f64, fields: &str) -> Result<Val, String> {
    write_box(dir);
    submit(
        dir,
        &format!(
            r#"{{"op":"shot","look_preset":"cine_anamorphic","renderer":"cpu","frame":0,"width":160,"height":90,
            "actors":[{{"model":"box.glb","offset":[0,0,-90],"scale":[{size},{size},{size}]}}],
            "camera":{{"pos":[0,0,0],"target":[0,0,-1],"fov_deg":30}}{fields},
            "output":"out_{}.png"}}"#,
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ),
    )
}

/// The blur diameter at the subject over its on-screen size; 1 or more loses the subject.
fn defocus(result: &Val) -> f64 {
    result.get("probe").get("defocus_ratio").as_f64()
}

/// Whether the probe judged the ratio against a request bound.
fn flagged(result: &Val) -> bool {
    result
        .get("probe")
        .get("codes")
        .as_arr_or_empty()
        .contains(&Val::Str("defocus_ratio".into()))
}

/// Flags a subject the blur covers past its own size.
const BOUND: &str = r#","probe_thresholds":{"defocus_ratio":{"max":1}}"#;

#[test]
fn aim_only_target_sets_the_focus_and_a_lost_subject_is_flagged() {
    let tmp = TempDir::new("dof_focus_aim");
    let r = shot(tmp.path(), 3.0, r#","dof":{"aperture":2}"#).unwrap();
    let focus = r.get("auto").get("dof_focus_m");
    assert_eq!(focus.get("source").as_str(), "camera.target", "{r:?}");
    assert!((focus.get("value").as_f64() - 1.0).abs() < 1e-9, "{r:?}");
    assert!(defocus(&r) >= 1.0, "{r:?}");
    // measured, not judged, without a bound
    assert!(!flagged(&r), "{r:?}");

    let bound = shot(
        tmp.path(),
        3.0,
        &format!(r#","dof":{{"aperture":2}}{BOUND}"#),
    )
    .unwrap();
    assert!(flagged(&bound), "{bound:?}");

    // declared intent silences the code and keeps the number
    let allowed = shot(
        tmp.path(),
        3.0,
        &format!(r#","dof":{{"aperture":2}}{BOUND},"intent_allow":["defocus_ratio"]"#),
    )
    .unwrap();
    assert!(!flagged(&allowed), "{allowed:?}");
    assert_eq!(defocus(&allowed), defocus(&bound), "{allowed:?}");

    // a subject wider than the blur keeps a sharp core and stays inside the bound
    let big = shot(
        tmp.path(),
        20.0,
        &format!(r#","dof":{{"aperture":2}}{BOUND}"#),
    )
    .unwrap();
    assert!(defocus(&big) < 1.0 && !flagged(&big), "{big:?}");
}

#[test]
fn explicit_focus_reports_its_source_and_keeps_the_subject() {
    let tmp = TempDir::new("dof_focus_explicit");
    let on_actor = shot(tmp.path(), 3.0, r#","dof":{"aperture":2,"focus_actor":0}"#).unwrap();
    let focus = on_actor.get("auto").get("dof_focus_m");
    assert_eq!(focus.get("source").as_str(), "focus_actor", "{on_actor:?}");
    assert!(
        (focus.get("value").as_f64() - 90.0).abs() < 1e-6,
        "{on_actor:?}"
    );
    assert!(defocus(&on_actor) < 1.0, "{on_actor:?}");

    let fixed = shot(
        tmp.path(),
        3.0,
        r#","dof":{"aperture":2,"focus_distance":90}"#,
    )
    .unwrap();
    let focus = fixed.get("auto").get("dof_focus_m");
    assert_eq!(focus.get("source").as_str(), "focus_distance", "{fixed:?}");
    assert_eq!(focus.get("value").as_f64(), 90.0, "{fixed:?}");
    assert!(defocus(&fixed) < 1.0, "{fixed:?}");

    let both = shot(
        tmp.path(),
        3.0,
        r#","dof":{"aperture":2,"focus_distance":90,"focus_actor":0}"#,
    )
    .unwrap_err();
    assert!(both.contains("focus_distance"), "{both}");
}

fn rgb(path: &Val) -> Vec<[u8; 3]> {
    decode_stored_png_rgb(Path::new(path.as_str())).2
}

#[test]
fn aim_only_target_keeps_the_depth_aov_and_the_shadow_of_a_far_subject() {
    let tmp = TempDir::new("dof_focus_bounds");
    // a 20 m box spanning 80..100 m deep, standing on the floor
    let fields =
        |shadows: bool| format!(r#","floor":true,"shadows":{shadows},"passes":["rgb","depth"]"#);
    let lit = shot(tmp.path(), 20.0, &fields(true)).unwrap();
    let auto = lit.get("auto");
    let depth = auto.get("depth_range_m");
    assert_eq!(depth.get("source").as_str(), "scene_bounds", "{lit:?}");
    let span = depth.get("value").as_arr();
    assert!(
        span[0].as_f64() <= 80.0 && span[1].as_f64() >= 100.0,
        "{lit:?}"
    );
    let shadow = auto.get("shadow_far_m");
    assert_eq!(shadow.get("source").as_str(), "scene_bounds", "{lit:?}");
    assert!(shadow.get("value").as_f64() >= 100.0, "{lit:?}");

    // the depth AOV gives the subject a depth instead of clamping it to the background
    let outputs = lit.get("outputs").as_arr();
    assert_ne!(rgb(&outputs[1])[45 * 160 + 80], [0; 3], "{lit:?}");

    // the shadow map reaches the subject, so its shadow darkens the floor
    let unlit = shot(tmp.path(), 20.0, &fields(false)).unwrap();
    let (on, off) = (rgb(&outputs[0]), rgb(&unlit.get("outputs").as_arr()[0]));
    let shaded = on
        .iter()
        .zip(&off)
        .filter(|(a, b)| a.iter().zip(b.iter()).any(|(x, y)| x.abs_diff(*y) > 8))
        .count();
    assert!(shaded > 30, "{shaded} shaded pixels");
}

#[test]
fn a_camera_cut_reports_the_frames_left_without_motion_blur() {
    let tmp = TempDir::new("dof_focus_cut");
    write_box(tmp.path());
    // three frames under the preset's lens.motion_blur; the camera turns by `yaw` between the first two
    let cuts = |yaw: u32| {
        let job = format!(
            r#"{{"op":"shot","look_preset":"cine_anamorphic","renderer":"cpu","format":"png_seq",
            "start_frame":0,"end_frame":2,"width":64,"height":36,"actors":[{{"model":"box.glb"}}],
            "camera_keys":[{{"frame":0,"yaw_deg":0,"distance":6}},{{"frame":1,"yaw_deg":{yaw},"distance":6}}],
            "output":"cut_{yaw}.png"}}"#
        );
        let r = submit(tmp.path(), &job).unwrap();
        r.get("auto").get("motion_blur_cut_frames").clone()
    };
    let cut = cuts(90);
    assert_eq!(cut.get("value").as_f64(), 1.0, "{cut:?}");
    assert_eq!(cut.get("source").as_str(), "camera_cut", "{cut:?}");
    assert_eq!(cuts(5), Val::Null);
}

#[test]
fn no_dof_reports_no_focus() {
    let tmp = TempDir::new("dof_focus_none");
    let r = shot(tmp.path(), 3.0, "").unwrap();
    assert_eq!(*r.get("auto").get("dof_focus_m"), Val::Null, "{r:?}");
    // without dof there is no blur to measure
    assert_eq!(*r.get("probe").get("defocus_ratio"), Val::Null, "{r:?}");
}
