//! R3-05 frames wiring: an old request (no `auto`, `ui`, `screen_shaders`) writes the same frames with the
//! default `frames_report` (GPU row frames measure slots and emitter fragments) as with it off, and gains no
//! reply keys of the opt-in features.
mod common;
use common::{
    TempDir,
    glb::{PbrMat, SceneGlbBuilder},
    json::Val,
    run_cli_checked,
};
use std::fs;

#[test]
fn old_request_frames_equal_with_and_without_report() {
    let tmp = TempDir::new("thin_w3_r3_05_old");
    let dir = tmp.path();
    let mut b = SceneGlbBuilder::new();
    b.add_box(
        [0.0, 0.5, 0.0],
        [1.0, 1.0, 1.0],
        &PbrMat::new("grey", [0.6, 0.6, 0.6], 0.0, 0.8),
    );
    fs::write(dir.join("box.glb"), b.build()).unwrap();
    for renderer in ["cpu", "auto"] {
        let seq = |out: &str, extra: &str| {
            run_cli_checked(
                dir,
                Some(1),
                &format!(
                    r#"{{"op": "shot", "actors": [{{"model": "box.glb", "label": "box"}}], "width": 64,
                        "height": 64, "renderer": "{renderer}", "start_frame": 0, "end_frame": 7,
                        "format": "png_seq", "output": "{out}",
                        "camera": {{"pos": [0, 0.5, 5], "target": [0, 0.5, 0]}}{extra}}}"#
                ),
            )
        };
        let (on_dir, off_dir) = (format!("{renderer}_on"), format!("{renderer}_off"));
        let on = seq(&on_dir, "");
        seq(&off_dir, r#", "frames_report": false"#);
        for f in 0..8 {
            let name = format!("rgb_{f:04}.png");
            assert_eq!(
                fs::read(dir.join(&on_dir).join(&name)).unwrap(),
                fs::read(dir.join(&off_dir).join(&name)).unwrap(),
                "{renderer}: frame {f} differs with the report on"
            );
        }
        for key in ["ui", "screen_shaders"] {
            assert_eq!(
                on.get("result").get(key),
                &Val::Null,
                "{renderer}: {key} without the field"
            );
        }
        // result.auto already carries depth_range_m for a depth pass; the opt-in look adds these
        for key in ["camera", "stage", "exposure"] {
            assert_eq!(
                on.get("result").get("auto").get(key),
                &Val::Null,
                "{renderer}: auto.{key} without the field"
            );
        }
    }
}
