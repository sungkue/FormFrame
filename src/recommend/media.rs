use crate::{J, arr, num, obj, st};

pub(super) fn choices(op: &str, j: &J) -> Option<(J, J)> {
    let mut quality = obj([]);
    let mut speed = obj([]);
    match op {
        "start" | "sheet" | "compare" => {
            quality["ssaa"] = num(2);
            speed["ssaa"] = num(1);
            speed["texture_max"] = num(j["texture_max"].opt_u(1024).ok()?.min(1024));
            let enhanced = matches!(j["quality"].s(), Ok("high" | "balanced"));
            if j["shadows"] == J::Bool(true) || (j["shadows"] == J::Null && enhanced) {
                let size = j["shadow_size"]
                    .opt_u(if j["quality"].s().ok() == Some("high") {
                        1024
                    } else {
                        512
                    })
                    .ok()?;
                quality["shadow_size"] = num(size.max(2048));
                speed["shadow_size"] = num(size.min(512));
            }
            if op == "compare" && j["codec"].s().ok() == Some("libx264") {
                speed["codec"] = st("h264");
            }
        }
        "edit" => {
            quality["encoding_profile"] = st("quality");
            // Edit inputs may contain audio even without audio_tracks. The legacy
            // profile also changes AAC settings, so leave that choice to the caller.
            // Hardware H.264 below can still speed up a software encode.
            if j["codec"].s().ok() == Some("libx264") {
                speed["codec"] = st("h264");
            }
        }
        "shell" => {
            // Changing fast/hero would also resize the view grid.
            let n = j["layers"].opt_u(24).ok()?;
            quality["layers"] = num(n.max(48));
            speed["layers"] = num(n.min(12));
        }
        "silhouette-fit" => {
            let n = j["iterations"].opt_u(2).ok()?;
            quality["iterations"] = num(n.max(4));
            speed["iterations"] = num(1);
            if j["pyramid"] == J::Null {
                let size = j["work_size"].opt_u(96).ok()?;
                quality["work_size"] = num(size.max(256));
                speed["work_size"] = num(size.min(96));
            }
        }
        "calibrate-camera" if j["pyramid"] == J::Null => {
            quality["pyramid"] = arr([num(96), num(256), num(384)]);
            speed["pyramid"] = arr([num(96)]);
        }
        "sound" if j["sample_rate"] == J::Null => {
            // Preserve explicit delivery rates and reject invalid filter cutoffs.
            let mut preview = j.clone();
            preview["sample_rate"] = num(32000);
            preview["dry_run"] = J::Bool(true);
            crate::sound::check(&preview).ok()?;
            quality["sample_rate"] = num(48000);
            speed["sample_rate"] = num(32000);
        }
        _ => return None,
    }
    Some((quality, speed))
}

#[test]
fn preserves_requested_dimensions_and_explicit_solver_grids() {
    let j = obj([("size", num(640)), ("shadows", J::Bool(false))]);
    let (q, s) = choices("sheet", &j).unwrap();
    for p in [q, s] {
        assert_eq!(p["size"], J::Null);
        assert_eq!(p["shadow_size"], J::Null);
    }
    let grid = obj([("pyramid", arr([num(128)]))]);
    assert_eq!(
        choices("silhouette-fit", &grid).unwrap().0["work_size"],
        J::Null
    );
    assert!(choices("sound", &obj([("sample_rate", num(44100))])).is_none());
}

#[test]
fn edit_speed_does_not_downgrade_muxed_audio() {
    let (_, speed) = choices("edit", &obj([("codec", st("libx264"))])).unwrap();
    assert_eq!(speed["codec"], st("h264"));
    assert_eq!(speed["encoding_profile"], J::Null);
}
