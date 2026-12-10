//! The DOF focus a shot uses is reported with what set it (`result.auto.dof_focus_m`), and a subject the focus
//! blurs past its own on-screen size is flagged by the probe (`SUBJECT_DEFOCUSED`) instead of vanishing silently.
mod common;

use common::{
    TempDir,
    glb::{PbrMat, SceneGlbBuilder},
    json::{Val, parse_result},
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

/// A `size` m box 90 m down -Z, seen by a camera at the origin whose target only sets the direction (1 m ahead);
/// `fields` are more job fields, each with its leading comma.
fn shot(dir: &Path, size: f64, fields: &str) -> Result<Val, String> {
    let mut glb = SceneGlbBuilder::new();
    glb.add_box(
        [0.0, 0.0, 0.0],
        [1.0, 1.0, 1.0],
        &PbrMat::new("hull", [0.8, 0.2, 0.15], 0.0, 0.6),
    );
    fs::write(dir.join("box.glb"), glb.build()).unwrap();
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

fn defocused(result: &Val) -> bool {
    *result.get("probe").get("SUBJECT_DEFOCUSED") != Val::Null
}

#[test]
fn aim_only_target_sets_the_focus_and_a_lost_subject_is_flagged() {
    let tmp = TempDir::new("dof_focus_aim");
    let r = shot(tmp.path(), 3.0, r#","dof":{"aperture":2}"#).unwrap();
    let focus = r.get("auto").get("dof_focus_m");
    assert_eq!(focus.get("source").as_str(), "camera.target", "{r:?}");
    assert!((focus.get("value").as_f64() - 1.0).abs() < 1e-9, "{r:?}");
    // the same aim point ends the shadow fit at twice its distance: the subject 90 m away is outside it
    let shadow = r.get("auto").get("shadow_far_m");
    assert_eq!(shadow.get("source").as_str(), "camera.target", "{r:?}");
    assert!((shadow.get("value").as_f64() - 2.0).abs() < 1e-9, "{r:?}");
    assert!(
        r.get("probe").get("SUBJECT_DEFOCUSED").as_f64() >= 1.0,
        "{r:?}"
    );

    // declared intent silences the code
    let allowed = shot(
        tmp.path(),
        3.0,
        r#","dof":{"aperture":2},"intent_allow":["subject_defocused"]"#,
    )
    .unwrap();
    assert!(!defocused(&allowed), "{allowed:?}");

    // a subject wider than the blur keeps a sharp core and is not flagged
    let big = shot(tmp.path(), 20.0, r#","dof":{"aperture":2}"#).unwrap();
    assert!(!defocused(&big), "{big:?}");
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
    assert!(!defocused(&on_actor), "{on_actor:?}");

    let fixed = shot(
        tmp.path(),
        3.0,
        r#","dof":{"aperture":2,"focus_distance":90}"#,
    )
    .unwrap();
    let focus = fixed.get("auto").get("dof_focus_m");
    assert_eq!(focus.get("source").as_str(), "focus_distance", "{fixed:?}");
    assert_eq!(focus.get("value").as_f64(), 90.0, "{fixed:?}");
    assert!(!defocused(&fixed), "{fixed:?}");

    let both = shot(
        tmp.path(),
        3.0,
        r#","dof":{"aperture":2,"focus_distance":90,"focus_actor":0}"#,
    )
    .unwrap_err();
    assert!(both.contains("focus_distance"), "{both}");
}

#[test]
fn no_dof_reports_no_focus() {
    let tmp = TempDir::new("dof_focus_none");
    let r = shot(tmp.path(), 3.0, "").unwrap();
    assert_eq!(*r.get("auto").get("dof_focus_m"), Val::Null, "{r:?}");
    assert!(!defocused(&r), "{r:?}");
}
