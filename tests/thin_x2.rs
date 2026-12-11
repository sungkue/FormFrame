//! Thin-engine behavior of the shot sensors and the 2D fluid: readability reports numbers only
//! without thresholds, a fluid shot starting after frame 0 shows what a render from 0 shows, and
//! the fluid's minimum radius is reported in `adjusted`.
mod common;
use common::{
    TempDir,
    fixtures::build_action_gltf,
    glb::{PbrMat, SceneGlbBuilder},
    json::Val,
    run_cli_checked,
};
use std::{fs, path::Path};

fn write_box(dir: &Path) {
    let mut b = SceneGlbBuilder::new();
    b.add_box(
        [0.0, 0.5, 0.0],
        [0.6, 1.0, 0.6],
        &PbrMat::new("body", [0.7, 0.7, 0.7], 0.0, 0.5),
    );
    fs::write(dir.join("box.glb"), b.build()).unwrap();
}

#[test]
fn readability_reports_numbers_and_no_verdict_by_default() {
    let dir = TempDir::new("x2_readability");
    build_action_gltf(dir.path(), "hero", [0.75, 0.45, 0.35, 1.0], 1.0);
    let r = run_cli_checked(
        dir.path(),
        Some(2),
        r#"{"op":"shot","renderer":"cpu","readability_report":true,"model":"hero.gltf","clip":"Action",
            "frame":5,"width":64,"height":48,"floor":false,"passes":["rgb"],"output":"hero.png",
            "camera_keys":[{"frame":0,"pos":[0.35,1.25,2.4],"target":[-0.8,0.9,0.0]}]}"#,
    );
    let vr = r.get("result").get("visual_readability");
    assert_eq!(vr.get("frames_measured").as_f64(), 1.0, "{vr:?}");
    assert_eq!(vr.get("impact_flash_frames_excluded").as_f64(), 0.0);
    assert_eq!(vr.get("frames_without_hero").as_f64(), 0.0);
    for k in [
        "figure_ground_contrast",
        "vfx_occlusion_ratio",
        "highlight_clipping_pct",
    ] {
        assert!(matches!(vr.get(k), Val::Num(_)), "{k}: {vr:?}");
    }
    for k in ["status", "warnings", "hints", "worst_frames"] {
        assert_eq!(vr.get(k), &Val::Null, "{k} without thresholds: {vr:?}");
    }
}

const FLUID: &str = r#""vfx_fluid_2d":[{"vel_n":16,"gas_n":32,"jacobi":2,"rows":8,"size_m":4,
    "thin":0,"erode":0,"color":[0.02,0.02,0.02],"opacity":1,
    "vents":[{"from":[-1.2,0.05,0.8],"to":[1.2,0.05,0.8],"t0":0,"t1":0.5,"dose":2,"radius":0.5}]}]"#;

fn fluid_shot(dir: &Path, out: &str, start: usize, fluid: bool) {
    run_cli_checked(
        dir,
        Some(2),
        &format!(
            r#"{{"op":"shot","model":"box.glb","renderer":"cpu","width":32,"height":32,"fps":24,
            "start_frame":{start},"end_frame":16,"format":"png_seq","passes":["rgb"],"output":"{out}",
            "camera":{{"pos":[0,3,3],"target":[0,0,0.4]}}{}}}"#,
            if fluid {
                format!(",{FLUID}")
            } else {
                String::new()
            }
        ),
    );
}

#[test]
fn fluid_partial_render_matches_full_render() {
    let dir = TempDir::new("x2_fluid_warmup");
    write_box(dir.path());
    // The vent closes at 0.5 s (frame 12): a render from frame 14 shows ink only when the fluid
    // was stepped from frame 0.
    fluid_shot(dir.path(), "full", 0, true);
    fluid_shot(dir.path(), "part", 14, true);
    fluid_shot(dir.path(), "bare", 14, false);
    let frame = |out: &str| fs::read(dir.path().join(out).join("rgb_0016.png")).unwrap();
    let full = frame("full");
    assert!(full != frame("bare"), "the ink is visible at frame 16");
    assert!(
        full == frame("part"),
        "frame 16 of a render from 14 equals frame 16 of a render from 0"
    );
}

#[test]
fn fluid_floors_are_reported_in_adjusted() {
    let dir = TempDir::new("x2_fluid_adjusted");
    write_box(dir.path());
    // fps 10: one frame (0.1 s) is longer than the default max_frame_dt (1/15 s)
    let r = run_cli_checked(
        dir.path(),
        Some(2),
        r#"{"op":"shot","model":"box.glb","renderer":"cpu","width":16,"height":16,"fps":10,
            "start_frame":0,"end_frame":2,"format":"png_seq","passes":["rgb"],"output":"frames",
            "camera":{"pos":[0,3,3],"target":[0,0,0]},
            "vfx_fluid_2d":[{"vel_n":16,"gas_n":32,"jacobi":2,"rows":8,"size_m":4,
              "vents":[{"from":[-0.5,0.05,0],"to":[0.5,0.05,0],"radius":0.01}]}]}"#,
    );
    let rows = r.get("adjusted").as_arr();
    let row = |field: &str| {
        rows.iter()
            .find(|a| a.get("field").as_str() == field)
            .unwrap_or_else(|| panic!("no adjusted row for {field}: {rows:?}"))
    };
    let radius = row("vfx_fluid_2d.0.vents.0.radius");
    assert!(
        (radius.get("got").as_f64() - 0.01).abs() < 1e-12,
        "{radius:?}"
    );
    assert!(
        (radius.get("used").as_f64() - 0.02).abs() < 1e-12,
        "{radius:?}"
    );
    assert_eq!(radius.get("why").as_str(), "below_minimum");
    // the default cap changes no value the request gave: no row
    assert!(
        rows.iter()
            .all(|a| a.get("field").as_str() != "vfx_fluid_2d.0.max_frame_dt"),
        "{rows:?}"
    );
}
