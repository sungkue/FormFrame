mod common;
use common::TempDir;
use common::fixtures::build_action_gltf;

use std::{fs, path::Path};

// Builds a skinned dash + stomp + slash glTF character ("hips", "ankle.L", "hand.R")
// Sequence over [0.0 .. 1.0]s:
// - `hips`: pauses at x=-0.8 until t=0.40s, dashes rapidly to x=0.9 by t=0.80s
// - `ankle.L`: starts raised at world y=0.35, stomps & plants at world y=0.02 during t=0.20..0.34s, then lifts
// - `hand.R`: holds until t=0.42s, whips fast across [-0.5..+0.9] during t=0.42..0.65s

fn temp() -> TempDir {
    let dir = TempDir::new("ribbon");
    fs::create_dir_all(dir.path().join("frames")).unwrap();
    build_action_gltf(dir.path(), "hero", [0.75, 0.45, 0.35, 1.0], 1.0);
    dir
}

fn submit(dir: &Path, extra_fields: &str) -> std::process::Output {
    let job = format!(
        r#"{{"op":"shot","model":"hero.gltf","clip":"Action","fps":30,"start_frame":16,"end_frame":18,"width":160,"height":90,"quality":"fast",{extra_fields},"format":"png_seq","output":"frames"}}"#
    );
    common::run_cli(
        &[
            "submit",
            "--standalone",
            "--cpu-pct",
            "100",
            "--renderer",
            "cpu",
            "--json",
            "-",
        ],
        Some(&job),
        Some(dir),
    )
}

fn assert_frames_written(dir: &Path) {
    for frame in 16..=18 {
        assert!(
            dir.join("frames")
                .join(format!("rgb_{frame:04}.png"))
                .is_file()
        );
    }
}

#[test]
fn ribbon_cpu_shot_creates_three_frames() {
    let tmp = temp();
    let output = submit(
        tmp.path(),
        r#""ribbon_trails":[{"bone":"hand.R","base_offset":[0,0,0],"tip_offset":[0,0,1],"color":[2,1,0.5],"subdivisions":4}]"#,
    );
    assert!(
        output.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_frames_written(tmp.path());
}

#[test]
fn sub_emitters_cpu_shot_creates_three_frames() {
    let tmp = temp();
    let output = submit(
        tmp.path(),
        r#""vfx_particles":[{"kind":"sparks","pos":[0,0.3,0],"t0":0.3,"count":8,"speed":2,"gravity":-9,"life_s":0.5,"sub_emitters":[{"on":"collision","emitter":{"kind":"dust","count":4,"life_s":0.3},"inherit_velocity":0.3},{"on":"expire","emitter":{"kind":"embers","count":3},"probability":0.5}]}]"#,
    );
    assert!(
        output.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_frames_written(tmp.path());
}

#[test]
fn nested_sub_emitters_are_rejected() {
    let tmp = temp();
    let output = submit(
        tmp.path(),
        r#""vfx_particles":[{"kind":"sparks","pos":[0,0.3,0],"sub_emitters":[{"on":"expire","emitter":{"kind":"dust","pos":[0,0,0]}}]}]"#,
    );
    assert!(!output.status.success());
    assert!(!tmp.path().join("frames").join("rgb_0016.png").exists());
}
