//! Motion ops report the values they pick and the clamps they apply, and accept the curves and
//! ranges they can execute.
mod common;
use common::{TempDir, fixtures::build_action_gltf, json::Val, run_cli_parsed};

use std::{fs, path::Path};

// Box humanoid for `rig` (the static_hero fixture of motion_synth_physics_ramp.rs).
fn append_subdivided_box(
    verts: &mut Vec<[f32; 3]>,
    tris: &mut Vec<[u16; 3]>,
    lo: [f32; 3],
    hi: [f32; 3],
    segs_y: usize,
) {
    let base = verts.len() as u16;
    let [x0, y0, z0] = lo;
    let [x1, y1, z1] = hi;
    for k in 0..=segs_y {
        let y = y0 + (y1 - y0) * (k as f32 / segs_y as f32);
        verts.push([x0, y, z0]);
        verts.push([x1, y, z0]);
        verts.push([x1, y, z1]);
        verts.push([x0, y, z1]);
    }
    for k in 0..segs_y {
        let r0 = base + (k as u16) * 4;
        let r1 = r0 + 4;
        for side_i in 0..4u16 {
            let next = (side_i + 1) % 4;
            tris.push([r0 + side_i, r1 + next, r0 + next]);
            tris.push([r0 + side_i, r1 + side_i, r1 + next]);
        }
    }
    tris.push([base, base + 1, base + 2]);
    tris.push([base, base + 2, base + 3]);
    let top = base + (segs_y as u16) * 4;
    tris.push([top, top + 2, top + 1]);
    tris.push([top, top + 3, top + 2]);
}

fn build_static_humanoid_gltf(dir: &Path, name: &str) {
    let mut verts = Vec::new();
    let mut tris = Vec::new();
    for (lo, hi, segs) in [
        ([-0.18, 0.80, -0.09], [0.18, 1.52, 0.09], 4),
        ([-0.09, 1.52, -0.08], [0.09, 1.78, 0.08], 2),
        ([0.18, 1.34, -0.05], [0.66, 1.48, 0.05], 2),
        ([-0.66, 1.34, -0.05], [-0.18, 1.48, 0.05], 2),
        ([0.05, 0.00, -0.07], [0.17, 0.82, 0.07], 4),
        ([-0.17, 0.00, -0.07], [-0.05, 0.82, 0.07], 4),
    ] {
        append_subdivided_box(&mut verts, &mut tris, lo, hi, segs);
    }
    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    let mut bin = Vec::new();
    for p in &verts {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
            bin.extend(p[k].to_le_bytes());
        }
    }
    let pos_len = bin.len();
    for t in &tris {
        for &idx in t {
            bin.extend(idx.to_le_bytes());
        }
    }
    let idx_len = bin.len() - pos_len;
    let bin_name = format!("{name}.bin");
    fs::write(dir.join(&bin_name), &bin).unwrap();
    let gltf = format!(
        r#"{{
  "asset": {{"version": "2.0"}},
  "scene": 0,
  "scenes": [{{"nodes": [0]}}],
  "nodes": [{{"name": "Body", "mesh": 0}}],
  "meshes": [{{"primitives": [{{"attributes": {{"POSITION": 0}}, "indices": 1}}]}}],
  "buffers": [{{"byteLength": {}, "uri": "{bin_name}"}}],
  "bufferViews": [
    {{"buffer": 0, "byteOffset": 0, "byteLength": {pos_len}}},
    {{"buffer": 0, "byteOffset": {pos_len}, "byteLength": {idx_len}}}
  ],
  "accessors": [
    {{"bufferView": 0, "componentType": 5126, "count": {}, "type": "VEC3", "min": [{},{},{}], "max": [{},{},{}]}},
    {{"bufferView": 1, "componentType": 5123, "count": {}, "type": "SCALAR"}}
  ]
}}"#,
        bin.len(),
        verts.len(),
        lo[0],
        lo[1],
        lo[2],
        hi[0],
        hi[1],
        hi[2],
        tris.len() * 3,
    );
    fs::write(dir.join(format!("{name}.gltf")), gltf).unwrap();
}

// Two-frame stepping humanoid (the autorig_pipeline.rs retarget tracks).
const TRACKS: &str = r#"{
  "fps": 30,
  "joints": {
    "hip.L": [[0.08,0.82,0],[0.08,0.82,0]],
    "hip.R": [[-0.08,0.82,0],[-0.08,0.82,0]],
    "knee.L": [[0.08,0.44,0.02],[0.08,0.48,0.18]],
    "knee.R": [[-0.08,0.44,0.02],[-0.08,0.44,0.02]],
    "ankle.L": [[0.08,0.04,0],[0.08,0.12,0.05]],
    "ankle.R": [[-0.08,0.04,0],[-0.08,0.04,0]],
    "shoulder.L": [[0.20,1.40,0],[0.20,1.40,0]],
    "shoulder.R": [[-0.20,1.40,0],[-0.20,1.40,0]],
    "elbow.L": [[0.42,1.40,0],[0.40,1.40,0.08]],
    "elbow.R": [[-0.42,1.40,0],[-0.42,1.40,0]],
    "wrist.L": [[0.62,1.40,0],[0.55,1.42,0.18]],
    "wrist.R": [[-0.62,1.40,0],[-0.62,1.40,0]],
    "ear.L": [[0.06,1.65,0.02],[0.06,1.65,0.02]],
    "ear.R": [[-0.06,1.65,0.02],[-0.06,1.65,0.02]]
  }
}"#;

fn adjusted<'a>(response: &'a Val, field: &str) -> Option<&'a Val> {
    response
        .get("adjusted")
        .as_arr_or_empty()
        .iter()
        .find(|r| r.get("field").as_str() == field)
}

#[test]
fn retarget_reports_its_smoothing_sigma_and_look_at_its_clamped_frames() {
    let dir = TempDir::new("thin_k2_retarget");
    let d = dir.path();
    build_static_humanoid_gltf(d, "static_hero");
    run_cli_parsed(
        d,
        Some(2),
        r#"{"op":"rig","model":"static_hero.gltf","output":"rigged.glb","voxel_res":44}"#,
    );
    fs::write(d.join("tracks.json"), TRACKS).unwrap();

    // auto mapping smooths rotations by default: the sigma is in the result and in `adjusted`
    let (_, auto) = run_cli_parsed(
        d,
        Some(1),
        r#"{"op":"retarget","model":"rigged.glb","tracks":"tracks.json","clip":"Step","output":"auto.glb","fps":30}"#,
    );
    let frames = auto.get("result").get("frames").as_f64() as usize;
    let sigma = auto.get("result").get("rotation_sigma").as_f64();
    assert!(sigma > 0.0, "{auto:?}");
    let row = adjusted(&auto, "rotation_sigma").unwrap_or_else(|| panic!("{auto:?}"));
    assert_eq!(row.get("got"), &Val::Null, "{row:?}");
    assert_eq!(row.get("used").as_f64(), sigma, "{row:?}");

    // rotation_sigma 0 switches it off, and a value the caller set is not an adjustment
    let (_, off) = run_cli_parsed(
        d,
        Some(1),
        r#"{"op":"retarget","model":"rigged.glb","tracks":"tracks.json","clip":"Step","output":"off.glb","fps":30,"rotation_sigma":0}"#,
    );
    assert_eq!(
        off.get("result").get("rotation_sigma").as_f64(),
        0.0,
        "{off:?}"
    );
    assert!(adjusted(&off, "rotation_sigma").is_none(), "{off:?}");

    // a target straight above the head asks for ~90 deg pitch, past the default 35 deg, on every frame
    let (_, look) = run_cli_parsed(
        d,
        Some(1),
        r#"{"op":"clip-edit","model":"auto.glb","source_clip":"Step","clip":"Look","output":"look.glb","fps":30,"look_at":{"target":[0,10,0]}}"#,
    );
    let row = adjusted(&look, "look_at.max_pitch_deg").unwrap_or_else(|| panic!("{look:?}"));
    assert_eq!(row.get("used").as_f64(), 35.0, "{row:?}");
    assert_eq!(
        row.get("got").get("frames").as_str(),
        format!("0-{}", frames - 1),
        "{row:?}"
    );
    assert!(
        row.get("got").get("max_requested_deg").as_f64() > 80.0,
        "{row:?}"
    );
}

#[test]
fn bezier_curve_with_y_above_one_overshoots_the_key() {
    let dir = TempDir::new("thin_k2_bezier");
    let d = dir.path();
    build_action_gltf(d, "hero", [0.75, 0.45, 0.35, 1.0], 1.0);
    // y1 = y2 = 1.6 with symmetric x: halfway through the interval the curve is at 1.325
    run_cli_parsed(
        d,
        Some(1),
        r#"{"op":"clip-edit","model":"hero.gltf","clip":"Over","output":"over.glb","frames":11,"fps":10,
            "keyposes":[{"frame":0,"curve":[0.3,1.6,0.7,1.6]},{"frame":10,"root_offset":[0,0,1]}]}"#,
    );
    let (_, sample) = run_cli_parsed(
        d,
        Some(1),
        r#"{"op":"sample","model":"over.glb","clip":"Over","bones":["hips"],"frames":[0,5,10],"fps":10}"#,
    );
    let rows = sample.get("result").as_arr();
    let z = |i: usize| rows[i].get("hips").as_arr()[2].as_f64();
    assert!((z(1) - z(0) - 1.325).abs() < 1e-3, "{rows:?}");
    assert!((z(2) - z(0) - 1.0).abs() < 1e-3, "{rows:?}");
}
