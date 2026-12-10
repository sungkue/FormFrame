//! R3-06 report wiring: a request that asks for none of coverage, locomotion, vfx_effects or auto keeps its reply
//! keys; `result.auto` holds only the values it derived before.
mod common;
use common::{
    TempDir,
    glb::{PbrMat, SceneGlbBuilder},
    run_cli_checked,
};
use std::fs;

#[test]
fn old_request_has_no_new_report_keys() {
    let tmp = TempDir::new("thin_w3_r3_06_old");
    let dir = tmp.path();
    let mut b = SceneGlbBuilder::new();
    b.add_box(
        [0.0, 0.5, 0.0],
        [1.0, 1.0, 1.0],
        &PbrMat::new("grey", [0.6, 0.6, 0.6], 0.0, 0.8),
    );
    fs::write(dir.join("box.glb"), b.build()).unwrap();
    let reply = run_cli_checked(
        dir,
        Some(1),
        r#"{"op": "shot", "actors": [{"model": "box.glb", "label": "box"}], "width": 64, "height": 64,
            "renderer": "cpu", "frame": 0, "output": "still.png", "dof": {"aperture": 2},
            "camera": {"pos": [0, 0.5, 5], "target": [0, 0.5, 0]}}"#,
    );
    let result = reply.get("result");
    for key in ["coverage", "locomotion_report", "vfx_effects"] {
        assert_eq!(result.get(key), &common::json::Val::Null, "{key} appeared");
    }
    let auto: Vec<&str> = result
        .get("auto")
        .as_obj()
        .keys()
        .map(String::as_str)
        .collect();
    for key in ["camera", "stage", "exposure"] {
        assert!(!auto.contains(&key), "auto.{key} appeared: {auto:?}");
    }
    assert!(auto.contains(&"dof_focus_m"), "{auto:?}");
}
