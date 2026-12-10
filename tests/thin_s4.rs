mod common;
use common::{
    TempDir,
    glb::{PbrMat, SceneGlbBuilder},
    json::{Val, parse_json},
    run_cli, run_cli_checked,
};
use std::{fs, path::Path};

fn write_box(dir: &Path) {
    let mut b = SceneGlbBuilder::new();
    b.add_box(
        [0.0, 0.5, 0.0],
        [0.5, 1.0, 0.5],
        &PbrMat::new("grey", [0.6, 0.6, 0.6], 0.0, 0.8),
    );
    fs::write(dir.join("box.glb"), b.build()).unwrap();
}

fn track_positions(dir: &Path, file: &str) -> Vec<Vec<f64>> {
    parse_json(&fs::read_to_string(dir.join(file)).unwrap())
        .get("frames")
        .as_arr()
        .iter()
        .map(|row| row.get("pos").as_arr().iter().map(Val::as_f64).collect())
        .collect()
}

/// An explicit camera with handheld_drift moves at the request's fps in `shot`, as `framing-qa` reports it.
#[test]
fn explicit_camera_drift_follows_fps_like_framing_qa() {
    let tmp = TempDir::new("thin_s4_drift");
    let dir = tmp.path();
    write_box(dir);
    let common = r#""model": "box.glb", "fps": 24, "start_frame": 0, "end_frame": 12,
        "width": 64, "height": 64,
        "camera": {"pos": [0, 1, 4], "target": [0, 0.5, 0]},
        "handheld_drift": {"amplitude": 0.05, "frequency_hz": 1.0, "seed": 3}"#;
    run_cli_checked(
        dir,
        Some(1),
        &format!(r#"{{"op": "shot", {common}, "passes": [], "camera_out": "shot_cam.json"}}"#),
    );
    run_cli_checked(
        dir,
        Some(1),
        &format!(r#"{{"op": "framing-qa", {common}, "camera_out": "qa_cam.json"}}"#),
    );
    let shot = track_positions(dir, "shot_cam.json");
    let qa = track_positions(dir, "qa_cam.json");
    assert_eq!(shot.len(), 13);
    assert_eq!(shot.len(), qa.len());
    for (f, (s, q)) in shot.iter().zip(&qa).enumerate() {
        let err = s.iter().zip(q).map(|(a, b)| (a - b).abs()).fold(0., f64::max);
        assert!(err < 1e-9, "frame {f}: shot {s:?} vs framing-qa {q:?}");
    }
    assert!(
        shot[0] != shot[12],
        "handheld_drift should move the eye: {:?}",
        shot[12]
    );
}

/// The CPU path draws at most `cpu_max_instances` (default 256) per group and says so in `adjusted`.
#[test]
fn cpu_instance_thinning_is_reported() {
    let tmp = TempDir::new("thin_s4_instances");
    let dir = tmp.path();
    write_box(dir);
    let render = |name: &str, cap: &str| {
        run_cli_checked(
            dir,
            Some(1),
            &format!(
                r#"{{"op": "shot", "model": "box.glb", "renderer": "cpu", "frame": 0,
                    "width": 16, "height": 16, "output": "{name}.png",
                    "instances": [{{"model": "box.glb", {cap}
                        "scatter": {{"count": 300, "radius": 6, "seed": 1}}}}]}}"#
            ),
        )
    };
    let thinned = render("default_cap", "");
    let row = thinned
        .get("adjusted")
        .as_arr()
        .iter()
        .find(|r| r.get("field").as_str() == "instances.0")
        .unwrap_or_else(|| panic!("no instances.0 row: {thinned:?}"))
        .clone();
    assert_eq!(row.get("got").as_f64(), 300.0);
    assert_eq!(row.get("used").as_f64(), 256.0);
    assert_eq!(row.get("why").as_str(), "cpu_instance_cap");

    let full = render("raised_cap", r#""cpu_max_instances": 300,"#);
    assert!(
        full.get("adjusted")
            .as_arr_or_empty()
            .iter()
            .all(|r| r.get("field").as_str() != "instances.0"),
        "{full:?}"
    );
}

/// A shot over the working-memory budget is refused with the estimate and the limit in MB.
#[test]
fn memory_refusal_prints_estimate_and_limit() {
    let tmp = TempDir::new("thin_s4_memory");
    let dir = tmp.path();
    write_box(dir);
    // 2896 x 2896 is just under the 8 MP frame limit; five passes put the frame buffers over 280 MB.
    let out = run_cli(
        &[
            "submit",
            "--standalone",
            "--threads",
            "1",
            "--mem-mb",
            "256",
            "--json",
            "-",
        ],
        Some(
            r#"{"op": "shot", "model": "box.glb", "frame": 0, "width": 2896, "height": 2896,
                "passes": ["rgb", "depth", "normal", "mask", "alpha"], "output": "big.png"}"#,
        ),
        Some(dir),
    );
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(!out.status.success(), "expected a refusal: {stdout}");
    let error = parse_json(&stdout).get("error").as_str().to_owned();
    assert!(error.contains("--mem-mb"), "{error}");
    // "... estimate to <need> MB, over the <limit> MB working-memory budget ..."
    let mbs: Vec<f64> = error
        .split(" MB")
        .filter_map(|before| before.rsplit(' ').next()?.parse().ok())
        .collect();
    assert_eq!(mbs.len(), 2, "{error}");
    assert!(mbs[0] > mbs[1], "estimate should exceed the limit: {error}");
    assert!(mbs[1] >= 256.0, "limit: {error}");
}
