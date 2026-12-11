//! R3-03 beats-2: an actor without a script performance or gaze keeps today's pose path.
mod common;
use common::{TempDir, json::parse_json};

use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

fn submit(exe: &str, dir: &Path, job: &str) {
    let mut child = Command::new(exe)
        .args(["submit", "--standalone", "--json", "-"])
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(job.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{exe} failed for {job}: {:?}",
        parse_json(&String::from_utf8_lossy(&out.stdout))
    );
}

/// A clip with an additive layer and no look_at/script writes the same actor poses (state and
/// trajectory files) as the pre-wave-3 build.
#[test]
fn actor_without_a_performance_keeps_its_pose_bytes() {
    let base = std::env::var("FORMFRAME_BASELINE_EXE")
        .unwrap_or_else(|_| r"D:\utill\fixwork\target_thin_base\release\formframe.exe".to_owned());
    if !Path::new(&base).exists() {
        eprintln!("skipped: no baseline executable (set FORMFRAME_BASELINE_EXE)");
        return;
    }
    let dir = TempDir::new("thin_w3_r3_03_old");
    common::fixtures::build_action_gltf(dir.path(), "hero", [0.75, 0.45, 0.35, 1.0], 1.0);
    let job = |tag: &str| {
        format!(
            r#"{{"op":"shot","passes":[],"fps":30,"start_frame":0,"end_frame":20,"camera_out":"{tag}_cam.json",
            "trajectory_out":"{tag}_traj.json","state_out":"{tag}_state.json",
            "actors":[{{"model":"hero.gltf","label":"hero","clip":"Action",
              "additive_layers":[{{"clip":"Action","ref":"@rest","weight":0.5}}]}}]}}"#
        )
    };
    submit(&base, dir.path(), &job("base"));
    submit(common::bin(), dir.path(), &job("new"));
    for file in ["state", "traj"] {
        let read = |tag: &str| fs::read(dir.path().join(format!("{tag}_{file}.json"))).unwrap();
        assert!(
            read("base") == read("new"),
            "{file} differs from the baseline"
        );
    }
}
