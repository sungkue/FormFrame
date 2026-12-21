mod common;

use common::{
    TempDir, esc_path, extract_str,
    glb::{PbrMat, SceneGlbBuilder},
    png::decode_stored_png_rgb,
    run_cli,
};
use std::fs;

#[test]
fn moving_telephoto_camera_does_not_create_isolated_dark_pixels_on_a_cylinder() {
    let tmp = TempDir::new("telephoto_speck");
    let model = tmp.path().join("cylinder.glb");
    let mut builder = SceneGlbBuilder::new();
    builder.add_cylinder(
        [0.0; 3],
        9.0,
        120.0,
        96,
        &PbrMat::new("hull", [0.7, 0.7, 0.7], 0.0, 0.7),
    );
    fs::write(&model, builder.build()).unwrap();
    let mut frames = Vec::new();
    for (frame, x) in [0.0, 0.6].into_iter().enumerate() {
        let output = tmp.path().join(format!("frame{frame}.png"));
        let job = format!(
            r#"{{"op":"shot","renderer":"auto","frame":{frame},"width":960,"height":540,"quality":"high","shadows":true,"floor":false,"passes":["rgb","mask"],"camera":{{"pos":[{x},180,2493.5],"target":[0,0,0],"fov_deg":3.8}},"actors":[{{"model":"{}"}}],"output":"{}"}}"#,
            esc_path(&model),
            esc_path(&output)
        );
        let result = run_cli(
            &["submit", "--standalone", "--no-autotune", "--json", "-"],
            Some(&job),
            None,
        );
        let stdout = String::from_utf8_lossy(&result.stdout);
        assert!(
            result.status.success(),
            "{stdout} {}",
            String::from_utf8_lossy(&result.stderr)
        );
        if extract_str(&stdout, "renderer") != Some("gpu") {
            common::gpu_skip("Skipping GPU telephoto test: no GPU renderer");
            return;
        }
        let mask = decode_stored_png_rgb(&tmp.path().join(format!("frame{frame}_mask.png"))).2;
        assert!(mask.iter().filter(|p| **p != [0, 0, 0]).count() > 2000);
        frames.push(decode_stored_png_rgb(&output).2);
    }
    let brightness = |pixel: [u8; 3]| -> i32 {
        (i32::from(pixel[0]) * 299 + i32::from(pixel[1]) * 587 + i32::from(pixel[2]) * 114) / 1000
    };
    let mut isolated = 0;
    for y in 2..538 {
        for x in 2..958 {
            let i = y * 960 + x;
            let c = brightness(frames[1][i]);
            if brightness(frames[0][i]) - c < 25 {
                continue;
            }
            let mut brighter = 0;
            for dy in -2..=2 {
                for dx in -2..=2 {
                    if dx != 0 || dy != 0 {
                        let neighbor = ((y as isize + dy) * 960 + x as isize + dx) as usize;
                        brighter += usize::from(brightness(frames[1][neighbor]) >= c + 25);
                    }
                }
            }
            isolated += usize::from(brighter >= 20);
        }
    }
    assert_eq!(isolated, 0, "isolated dark pixels in the moving shot");
}
