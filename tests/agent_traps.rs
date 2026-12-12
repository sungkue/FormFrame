//! CLI traps LLM agents hit: a missing input names its resolved path, a frameless image output is
//! refused with the field that fixes it, and lighting guesses list real lighting fields.
mod common;

use common::{
    TempDir,
    glb::{PbrMat, SceneGlbBuilder},
    json::{Val, parse_json},
    run_cli,
};
use std::fs;

fn reply(out: &std::process::Output) -> Val {
    parse_json(&String::from_utf8_lossy(&out.stdout))
}

#[test]
fn missing_relative_model_names_its_resolved_path() {
    let tmp = TempDir::new("trap_missing");
    fs::create_dir_all(tmp.path().join("work")).unwrap();
    fs::write(
        tmp.path().join("work/shot1.json"),
        r#"{"op":"shot","model":"out/village.glb","output":"out/village_shot1.png","frame":0}"#,
    )
    .unwrap();
    let out = run_cli(
        &[
            "shot",
            "--standalone",
            "--no-autotune",
            "--json",
            "work/shot1.json",
        ],
        None,
        Some(tmp.path()),
    );
    assert!(!out.status.success());
    // Relative paths resolve from the job file's folder, so the model is looked up under work/.
    let model = std::path::absolute(tmp.path().join("work/out/village.glb")).unwrap();
    assert_eq!(
        reply(&out).get("error").as_str(),
        format!(
            "shot.model: file not found: {} (relative paths in a job file resolve from the job file's folder; stdin '-' resolves from the current folder)",
            model.display()
        )
    );

    let failed = run_cli(
        &[
            "submit",
            "--standalone",
            "--out-patch",
            "fragment.json",
            "work/shot1.json",
        ],
        None,
        Some(tmp.path()),
    );
    assert!(!failed.status.success());
    let error = reply(&failed);
    assert_eq!(error.get("error"), reply(&out).get("error"));
    assert!(
        error
            .get("metrics")
            .get("process_lifetime_peak_bytes")
            .as_f64()
            > 0.
    );
    assert!(!tmp.path().join("fragment.json").exists());
}

#[test]
fn frameless_image_output_is_refused_with_the_frame_fix() {
    let tmp = TempDir::new("trap_still");
    let mut glb = SceneGlbBuilder::new();
    glb.add_box(
        [0.0, 0.5, 0.0],
        [1.0, 1.0, 1.0],
        &PbrMat::new("clay", [0.7, 0.6, 0.5], 0.0, 0.8),
    );
    fs::write(tmp.path().join("box.glb"), glb.build()).unwrap();
    fs::write(
        tmp.path().join("shot.json"),
        r#"{"op":"shot","model":"box.glb","output":"still.png","width":32,"height":32}"#,
    )
    .unwrap();
    let out = run_cli(
        &[
            "shot",
            "--standalone",
            "--no-autotune",
            "--renderer",
            "cpu",
            "--json",
            "shot.json",
        ],
        None,
        Some(tmp.path()),
    );
    // A shot never guesses a frame: the error names the field that makes one still.
    assert!(!out.status.success());
    let error = reply(&out).get("error").as_str().to_owned();
    assert!(error.contains(r#"add "frame": N"#), "{error}");
    assert!(!tmp.path().join("still.png").exists());
}

#[test]
fn lighting_guess_lists_real_lighting_fields() {
    let describe = |op: &str, field: &str| {
        let out = run_cli(
            &["tool", "describe", "--op", op, "--fields", field, "--json"],
            None,
            None,
        );
        assert!(!out.status.success());
        reply(&out).get("error").as_str().to_owned()
    };
    let sun = describe("shot", "sun");
    for field in [
        "look_preset",
        "lighting",
        "default_lights",
        "rim_light",
        "point_lights",
        "spot_lights",
        "background",
        "aerial_fog",
    ] {
        assert!(sun.contains(field), "{field} missing: {sun}");
    }
    assert!(!sun.contains("ssr"), "{sun}");
    // Other typos, and ops without lighting fields, keep the closest-name suggestion.
    assert!(
        describe("shot", "look_preest").contains("did you mean 'look_preset'?"),
        "typo hint changed"
    );
    assert!(!describe("inspect", "sun").contains("lighting fields"));
}
