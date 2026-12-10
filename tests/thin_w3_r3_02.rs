//! R3-02 world: a shot without `script` or `stage` takes today's path: no `result.acting`.
mod common;
use common::{TempDir, json::Val, run_cli_checked};

#[test]
fn shot_without_script_or_stage_has_no_acting_key() {
    let work = TempDir::new("r3_02_old");
    common::fixtures::build_action_gltf(work.path(), "hero", [0.75, 0.45, 0.35, 1.0], 1.0);
    let job = r#"{"op":"shot","passes":[],"trajectory_out":"traj.json","fps":30,"end_frame":6,
        "actors":[{"model":"hero.gltf","label":"hero","clip":"Action"}]}"#;
    let v = run_cli_checked(work.path(), None, job);
    let result = v.get("result");
    assert_eq!(result.get("acting"), &Val::Null, "{v:?}");
    assert!(work.path().join("traj.json").exists());
}
