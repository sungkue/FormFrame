mod common;
use common::glb::{PbrMat, SceneGlbBuilder};
use common::json::parse_json;
use common::{TempDir, run_cli_checked};
use std::fs;

fn vec3(v: &common::json::Val) -> [f64; 3] {
    let a = v.as_arr();
    [a[0].as_f64(), a[1].as_f64(), a[2].as_f64()]
}

/// A request without `auto`, `coverage`, `camera.move` or kicks keeps its camera: `orbit_arc` puts the
/// eye at target + 4 m x (sin yaw cos p, sin p, cos yaw cos p), yaw -60 -> 120 deg linear over frames
/// 0..30, p = 10 deg; the legacy `shake` object adds (sin(2.31 a + 1), cos(3.7 a), 0) x 0.05 x
/// (1 - a / 10) m to the eye for a = frame - 5 in 0..10 (CONTRACT camera order, unchanged by wave 3).
#[test]
fn orbit_arc_and_legacy_shake_object_keep_their_camera() {
    let tmp = TempDir::new("thin_w3_r3_01_old");
    let mut b = SceneGlbBuilder::new();
    b.add_box(
        [0.0, 0.5, 0.0],
        [0.5, 1.0, 0.5],
        &PbrMat::new("grey", [0.5, 0.5, 0.5], 0.0, 0.8),
    );
    fs::write(tmp.path().join("box.glb"), b.build()).unwrap();
    run_cli_checked(
        tmp.path(),
        Some(1),
        r#"{"op":"shot","model":"box.glb","fps":30,"start_frame":0,"end_frame":30,
          "width":64,"height":64,"passes":[],"camera_out":"cam.json",
          "camera":{"target":[0,1,0],"orbit_arc":{"yaw_start_deg":-60,"yaw_end_deg":120,
            "pitch_deg":10,"distance":4,"start_frame":0,"end_frame":30,"curve":"linear"}},
          "shake":{"frame":5,"duration_f":10,"amplitude":0.05}}"#,
    );
    let track = parse_json(&fs::read_to_string(tmp.path().join("cam.json")).unwrap());
    let frames = track.get("frames").as_arr();
    assert_eq!(frames.len(), 31);
    for (f, row) in frames.iter().enumerate() {
        let (yaw, p) = ((-60.0 + 6.0 * f as f64).to_radians(), 10f64.to_radians());
        let a = f as f64 - 5.0;
        let w = if (0.0..10.0).contains(&a) {
            0.05 * (1.0 - a / 10.0)
        } else {
            0.0
        };
        let shake = [(a * 2.31 + 1.0).sin() * w, (a * 3.7).cos() * w, 0.0];
        let want = [
            4.0 * yaw.sin() * p.cos() + shake[0],
            1.0 + 4.0 * p.sin() + shake[1],
            4.0 * yaw.cos() * p.cos() + shake[2],
        ];
        let (pos, target) = (vec3(row.get("pos")), vec3(row.get("target")));
        for k in 0..3 {
            assert!(
                (pos[k] - want[k]).abs() < 1e-9,
                "frame {f} pos {pos:?}, want {want:?}"
            );
            assert!(
                (target[k] - [0.0, 1.0, 0.0][k]).abs() < 1e-12,
                "frame {f} target {target:?}"
            );
        }
        let got = vec3(row.get("shake_offset"));
        for k in 0..3 {
            assert!(
                (got[k] - shake[k]).abs() < 1e-9,
                "frame {f} shake {got:?}, want {shake:?}"
            );
        }
    }
}
