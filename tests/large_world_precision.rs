//! Large world coordinates: a scene translated far from the world origin renders like the same
//! scene at the origin. The CPU path (f64 throughout) is the reference; the GPU path subtracts a
//! camera-relative render origin before every f32 cast.
mod common;

use common::{
    TempDir, esc_path, extract_str,
    glb::{PbrMat, SceneGlbBuilder},
    mae_rgb,
    png::decode_stored_png_rgb,
    run_cli,
};
use std::{fs, path::Path};

fn run(job: &str) -> String {
    let out = run_cli(
        &["submit", "--standalone", "--no-autotune", "--json", "-"],
        Some(job),
        None,
    );
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        out.status.success(),
        "formframe failed:\nstdout: {stdout}\nstderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    stdout
}

/// A 10 m block with a 2 m cap and a 1.5 m ball (dyadic local coordinates), on the floor, lit by
/// the key light and a shadowing point light, seen from 30 m.
fn block_glb(dir: &Path) -> String {
    let glb = dir.join("block.glb");
    if !glb.exists() {
        let mut b = SceneGlbBuilder::new();
        b.add_box(
            [0.0; 3],
            [10.0; 3],
            &PbrMat::new("stone", [0.55, 0.55, 0.6], 0.0, 0.8),
        );
        b.add_box(
            [0.0, 6.0, 0.0],
            [2.0; 3],
            &PbrMat::new("cap", [0.85, 0.3, 0.2], 0.0, 0.6),
        );
        b.add_sphere(
            [3.5, 6.0, 3.5],
            1.5,
            16,
            32,
            &PbrMat::new("ball", [0.2, 0.6, 0.85], 0.0, 0.4),
        );
        fs::write(&glb, b.build()).unwrap();
    }
    esc_path(&glb)
}

/// Renders the block scene with everything offset by `t`; returns (rgb, mask cover, stdout).
fn render(dir: &Path, renderer: &str, t: [f64; 3]) -> (Vec<[u8; 3]>, Vec<bool>, String) {
    let model = block_glb(dir);
    let stem = format!("{renderer}_{}_{}_{}", t[0], t[1], t[2]);
    let out_p = dir.join(format!("{stem}.png"));
    let at = |d: [f64; 3]| format!("[{},{},{}]", t[0] + d[0], t[1] + d[1], t[2] + d[2]);
    let stdout = run(&format!(
        r#"{{"op":"shot","renderer":"{renderer}","frame":0,"width":160,"height":120,"floor":true,
        "camera":{{"pos":{},"target":{},"fov_deg":40}},
        "point_lights":[{{"id":"key","pos":{},"color":[1,0.9,0.8],"intensity":6,"range":30,"cast_shadows":true,"shadow_size":256}}],
        "passes":["rgb","mask"],"output":"{}",
        "actors":[{{"model":"{model}","offset":{}}}]}}"#,
        at([18.0, 12.0, 21.0]),
        at([0.0; 3]),
        at([8.0, 10.0, 8.0]),
        esc_path(&out_p),
        at([0.0; 3]),
    ));
    let (_, _, rgb) = decode_stored_png_rgb(&out_p);
    let (_, _, mask) = decode_stored_png_rgb(&dir.join(format!("{stem}_mask.png")));
    (rgb, mask.iter().map(|p| *p != [0, 0, 0]).collect(), stdout)
}

fn gpu_active(dir: &Path) -> bool {
    let (_, _, out) = render(dir, "auto", [0.0; 3]);
    let gpu = extract_str(&out, "renderer") == Some("gpu");
    if !gpu {
        common::gpu_skip("Skipping GPU large-world test (no hardware OpenGL GPU active)");
    }
    gpu
}

/// V3: translated by 1e3 .. 1e9 along x, the image matches the scene at the origin within
/// MAE 0.5/255 and 0.1% mask XOR.
fn assert_translation_invariant(renderer: &str) {
    let tmp = TempDir::new(&format!("{renderer}_large_world"));
    if renderer == "gpu" && !gpu_active(tmp.path()) {
        return;
    }
    let (rgb0, mask0, _) = render(tmp.path(), renderer, [0.0; 3]);
    assert!(
        mask0.iter().filter(|&&c| c).count() > 2000,
        "the block must fill the frame"
    );
    for t in [1e3, 1e5, 1e7, 1e9] {
        let (rgb, mask, _) = render(tmp.path(), renderer, [t, 0.0, 0.0]);
        let mae = mae_rgb(rgb0.as_flattened(), rgb.as_flattened());
        let xor =
            mask0.iter().zip(&mask).filter(|(a, b)| a != b).count() as f64 / mask.len() as f64;
        eprintln!(
            "{renderer} translated {t:e} m: MAE {mae:.3}/255, mask XOR {:.3}%",
            xor * 100.0
        );
        assert!(mae <= 0.5, "{renderer} at {t:e} m: MAE {mae:.3}/255 > 0.5");
        assert!(
            xor <= 0.001,
            "{renderer} at {t:e} m: mask XOR {xor:.4} > 0.1%"
        );
    }
}

#[test]
fn cpu_scene_far_from_the_origin_renders_like_at_the_origin() {
    assert_translation_invariant("cpu");
}

#[test]
fn gpu_scene_far_from_the_origin_renders_like_at_the_origin() {
    assert_translation_invariant("gpu");
}

/// V4: the render origin is the eye snapped to a 4096 m grid and is 0 within 2048 m, so shifting
/// the whole scene (camera, actors, lights, floor) by whole cells gives the same GPU inputs and the
/// same bytes as the scene near the origin.
#[test]
fn gpu_shift_by_whole_render_origin_cells_is_byte_identical() {
    let tmp = TempDir::new("gpu_origin_cells");
    if !gpu_active(tmp.path()) {
        return;
    }
    let (rgb0, mask0, _) = render(tmp.path(), "gpu", [0.0; 3]);
    for k in [1.0, 2441.0, 244_141.0] {
        let t = 4096.0 * k;
        let (rgb, mask, _) = render(tmp.path(), "gpu", [t, 0.0, -t]);
        assert!(rgb == rgb0, "shift by {k} cells ({t} m) changed the image");
        assert!(mask == mask0, "shift by {k} cells ({t} m) changed the mask");
    }
}
