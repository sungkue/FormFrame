#![allow(clippy::manual_range_contains)]
mod common;
use common::{
    TempDir, esc_path as path,
    glb::{build_glb, push_f32, push_u16},
};

use formframe::{Model, json::J};
use std::{fs, path::Path};

fn run(job: &str, success: bool) -> J {
    let o = common::run_cli(
        &["submit", "--standalone", "--cpu-pct", "100", "--json", "-"],
        Some(job),
        None,
    );
    assert_eq!(
        o.status.success(),
        success,
        "{} {}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    let x = formframe::parse(&o.stdout).unwrap();
    if success { x["result"].clone() } else { x }
}
fn fixture(p: &Path, cylinder: bool) -> (Vec<[f32; 3]>, usize) {
    fixture_with_morph(p, cylinder, false)
}
fn fixture_with_morph(p: &Path, cylinder: bool, morph: bool) -> (Vec<[f32; 3]>, usize) {
    let (w, h) = if cylinder {
        (48usize, 32usize)
    } else {
        (16, 16)
    };
    let mut pos = Vec::new();
    let mut normal = Vec::new();
    let mut uv = Vec::new();
    let mut joints = Vec::new();
    let mut weights = Vec::new();
    let mut original = Vec::new();
    for y in 0..=h {
        for x in 0..=w {
            let (px, pz) = if cylinder {
                if x == w {
                    (1.0, 0.0)
                } else {
                    let a = x as f32 * std::f32::consts::TAU / w as f32;
                    (a.cos(), a.sin())
                }
            } else {
                (x as f32, 0.0)
            };
            let py = y as f32 / h as f32;
            let v = [px, py, pz];
            original.push(v);
            pos.extend(v);
            normal.extend(if cylinder {
                [px, 0.0, pz]
            } else {
                [0.0, 0.0, 1.0]
            });
            uv.extend([x as f32 / w as f32, py]);
            joints.extend([0u16, 1, 2, 0]);
            weights.extend([0.25f32, 0.5, 0.25, 0.0]);
        }
    }
    let mut indices = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let a = (y * (w + 1) + x) as u16;
            let b = a + 1;
            let c = a + (w + 1) as u16;
            indices.extend([a, b, c, b, c + 1, c]);
        }
    }
    let mut bin = Vec::new();
    let blocks = [
        push_f32(&mut bin, &pos),
        push_f32(&mut bin, &normal),
        push_f32(&mut bin, &uv),
        push_u16(&mut bin, &joints),
        push_f32(&mut bin, &weights),
        push_u16(&mut bin, &indices),
        push_f32(&mut bin, &[0.0, 1.0]),
        push_f32(
            &mut bin,
            &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.38268343, 0.9238795],
        ),
    ];
    let views = blocks
        .iter()
        .map(|(o, n)| format!(r#"{{"buffer":0,"byteOffset":{o},"byteLength":{n}}}"#))
        .collect::<Vec<_>>()
        .join(",");
    let count = pos.len() / 3;
    let accessors = [
        (0, 5126, count, "VEC3"),
        (1, 5126, count, "VEC3"),
        (2, 5126, count, "VEC2"),
        (3, 5123, count, "VEC4"),
        (4, 5126, count, "VEC4"),
        (5, 5123, indices.len(), "SCALAR"),
        (6, 5126, 2, "SCALAR"),
        (7, 5126, 2, "VEC4"),
    ]
    .iter()
    .map(|(v, t, n, k)| {
        format!(r#"{{"bufferView":{v},"componentType":{t},"count":{n},"type":"{k}"}}"#)
    })
    .collect::<Vec<_>>()
    .join(",");
    let targets = if morph {
        r#", "targets":[{"POSITION":0}]"#
    } else {
        ""
    };
    let node_weights = if morph { r#", "weights":[0]"# } else { "" };
    let sampler = if morph {
        r#"{"input":6,"output":6},"#
    } else {
        ""
    };
    let channel = if morph {
        r#",{"sampler":0,"target":{"node":0,"path":"weights"}}"#
    } else {
        ""
    };
    let rotation_sampler = usize::from(morph);
    let doc = format!(
        r#"{{"asset":{{"version":"2.0"}},"buffers":[{{"byteLength":{}}}],"bufferViews":[{}],"accessors":[{}],"meshes":[{{"primitives":[{{"attributes":{{"POSITION":0,"NORMAL":1,"TEXCOORD_0":2,"JOINTS_0":3,"WEIGHTS_0":4}},"indices":5{targets}}}]}}],"nodes":[{{"mesh":0,"skin":0{node_weights}}},{{"children":[2]}},{{"children":[3]}},{{}}],"skins":[{{"joints":[1,2,3]}}],"animations":[{{"name":"turn","samplers":[{sampler}{{"input":6,"output":7}}],"channels":[{{"sampler":{rotation_sampler},"target":{{"node":2,"path":"rotation"}}}}{channel}]}}],"scenes":[{{"nodes":[0,1]}}],"scene":0}}"#,
        bin.len(),
        views,
        accessors
    );
    fs::write(p, build_glb(&doc, &bin)).unwrap();
    (original, indices.len() / 3)
}
#[test]
fn morph_animation_is_removed_with_simplified_targets() {
    let tmp = TempDir::new("qem");
    let dir = tmp.path();
    let input = dir.join("morph.glb");
    let output = dir.join("out.glb");
    fixture_with_morph(&input, true, true);
    Model::load(&input).unwrap().clip("turn").unwrap();
    run(
        &format!(
            r#"{{"op":"mesh-polish","model":"{}","output":"{}","simplify_target_ratio":0.5}}"#,
            path(&input),
            path(&output)
        ),
        true,
    );
    let model = Model::load(&output).unwrap();
    assert_eq!(model.doc["nodes"].items().unwrap()[0]["weights"], J::Null);
    let animations = model.doc["animations"].items().unwrap();
    assert!(
        animations[0]["channels"]
            .items()
            .unwrap()
            .iter()
            .all(|c| c["target"]["path"].s().unwrap() != "weights")
    );
    let image = dir.join("frame.png");
    run(
        &format!(
            r#"{{"op":"shot","model":"{}","clip":"turn","frame":15,"fps":30,"width":64,"height":64,"output":"{}"}}"#,
            path(&output),
            path(&image)
        ),
        true,
    );
    assert!(image.is_file());
}
#[test]
fn skinned_seams_cache_and_conflict() {
    let tmp = TempDir::new("qem");
    let dir = tmp.path();
    let input = dir.join("cylinder.glb");
    let output = dir.join("result.glb");
    let (_, before) = fixture(&input, true);
    let req = format!(
        r#"{{"op":"mesh-polish","model":"{}","output":"{}","simplify_target_ratio":0.25}}"#,
        path(&input),
        path(&output)
    );
    let result = run(&req, true);
    assert!(result["summary"].s().unwrap().contains("ACMR="));
    let after = result["faces_after"].u().unwrap();
    assert!(
        after * 100 <= before * 30 && after * 100 >= before * 15,
        "{before}->{after}"
    );
    assert!(result["acmr_after"].f().unwrap() <= result["acmr_before"].f().unwrap() + 1e-12);
    let image = dir.join("frame.png");
    run(
        &format!(
            r#"{{"op":"shot","model":"{}","clip":"turn","frame":15,"fps":30,"width":64,"height":64,"output":"{}"}}"#,
            path(&output),
            path(&image)
        ),
        true,
    );
    assert!(image.is_file());
    let m = Model::load(&output).unwrap();
    assert!(m.bin.len() < Model::load(&input).unwrap().bin.len());
    let mesh = &m.meshes[0];
    for row in &mesh.weights {
        assert!((row.iter().map(|p| p.1).sum::<f64>() - 1.0).abs() < 1e-4);
        assert!(row.iter().all(|p| p.0 < 3));
    }
    let prim = &m.doc["meshes"].items().unwrap()
        [m.doc["nodes"].items().unwrap()[mesh.node]["mesh"]
            .u()
            .unwrap()]["primitives"]
        .items()
        .unwrap()[0];
    let (_, uv) = m
        .attribute(
            prim["attributes"]["TEXCOORD_0"].u().unwrap(),
            mesh.verts.len(),
        )
        .unwrap();
    let (_, joints) = m
        .attribute(
            prim["attributes"]["JOINTS_0"].u().unwrap(),
            mesh.verts.len(),
        )
        .unwrap();
    let (_, weights) = m
        .attribute(
            prim["attributes"]["WEIGHTS_0"].u().unwrap(),
            mesh.verts.len(),
        )
        .unwrap();
    for (joints, weights) in joints.iter().zip(&weights) {
        assert!(joints.iter().all(|&j| j >= 0.0 && j < 3.0));
        assert!((weights.iter().sum::<f64>() - 1.0).abs() < 1e-4);
    }
    for y in 0..=32 {
        let py = y as f64 / 32.0;
        let ids: Vec<_> = mesh
            .verts
            .iter()
            .enumerate()
            .filter(|(_, p)| {
                (p.0 - 1.0).abs() < 1e-6 && (p.1 - py).abs() < 1e-6 && p.2.abs() < 1e-6
            })
            .map(|(i, _)| i)
            .collect();
        assert!(
            ids.iter().any(|&i| uv[i][0] == 0.0) && ids.iter().any(|&i| uv[i][0] == 1.0),
            "missing seam y={y}"
        );
    }
    run(
        &format!(
            r#"{{"op":"inspect","model":"{}","compact":true}}"#,
            path(&output)
        ),
        true,
    );
    let bad = run(
        &format!(
            r#"{{"op":"mesh-polish","model":"{}","output":"{}","simplify_target_ratio":0.25,"segments":2}}"#,
            path(&input),
            path(&dir.join("bad.glb"))
        ),
        false,
    );
    assert!(bad["error"] != J::Null);
}
#[test]
fn borders_are_retained() {
    let tmp = TempDir::new("qem");
    let dir = tmp.path();
    let input = dir.join("plane.glb");
    let output = dir.join("out.glb");
    let (original, _) = fixture(&input, false);
    run(
        &format!(
            r#"{{"op":"mesh-polish","model":"{}","output":"{}","simplify_target_ratio":0.25,"lock_borders":true}}"#,
            path(&input),
            path(&output)
        ),
        true,
    );
    let m = Model::load(&output).unwrap();
    for y in 0..=16 {
        for x in 0..=16 {
            if x == 0 || y == 0 || x == 16 || y == 16 {
                let p = original[y * 17 + x];
                assert!(
                    m.meshes[0]
                        .verts
                        .iter()
                        .any(|v| (v.0 - p[0] as f64).abs() < 1e-6
                            && (v.1 - p[1] as f64).abs() < 1e-6
                            && (v.2 - p[2] as f64).abs() < 1e-6)
                );
            }
        }
    }
}

#[test]
fn ratio_below_the_old_bound_runs() {
    let tmp = TempDir::new("qem");
    let dir = tmp.path();
    let input = dir.join("cylinder.glb");
    let output = dir.join("out.glb");
    let (_, before) = fixture(&input, true);
    // 0.02 was rejected by a 0.05 lower bound; simplify_max_tris already allowed 1.
    let result = run(
        &format!(
            r#"{{"op":"mesh-polish","model":"{}","output":"{}","simplify_target_ratio":0.02}}"#,
            path(&input),
            path(&output)
        ),
        true,
    );
    assert_eq!(
        result["target_faces"].u().unwrap(),
        (before as f64 * 0.02).round() as usize
    );
    let bad = run(
        &format!(
            r#"{{"op":"mesh-polish","model":"{}","output":"{}","simplify_target_ratio":0}}"#,
            path(&input),
            path(&dir.join("bad.glb"))
        ),
        false,
    );
    assert!(
        bad["error"].s().unwrap().contains("simplify_target_ratio"),
        "{bad:?}"
    );
}

#[test]
fn zero_error_prevents_movement() {
    let tmp = TempDir::new("qem");
    let dir = tmp.path();
    let input = dir.join("input.glb");
    let output = dir.join("out.glb");
    let (_, before) = fixture(&input, false);
    let result = run(
        &format!(
            r#"{{"op":"mesh-polish","model":"{}","output":"{}","simplify_target_ratio":0.25,"max_geometric_error":0,"lock_borders":false}}"#,
            path(&input),
            path(&output)
        ),
        true,
    );
    assert_eq!(result["faces_after"].u().unwrap(), before);
    assert_eq!(result["max_error_used"].f().unwrap(), 0.0);
    let m = Model::load(&output).unwrap();
    // Five vertex attributes, indices, animation times and rotations.
    assert_eq!(m.doc["accessors"].items().unwrap().len(), 8);
    let views = m.doc["bufferViews"].items().unwrap();
    assert_eq!(views.len(), 8);
    let bytes: usize = views.iter().map(|v| v["byteLength"].u().unwrap()).sum();
    assert_eq!(m.bin.len(), bytes);
    m.clip("turn").unwrap();
    // nothing could collapse, so the 25% target is reported missed, not passed over
    assert_eq!(
        result["target_faces"].u().unwrap(),
        (before as f64 * 0.25).round() as usize
    );
    assert_eq!(result["target_reached"], J::Bool(false));
    let warnings = result["warnings"].items().unwrap();
    assert!(
        warnings.iter().any(|w| w
            .s()
            .unwrap()
            .starts_with("mesh-polish simplification: missed its target by")),
        "{warnings:?}"
    );
}

#[test]
fn opaque_references_keep_original_buffer_views() {
    let tmp = TempDir::new("qem");
    let input = tmp.path().join("input.glb");
    fixture(&input, false);
    let original = Model::load(&input).unwrap();
    for (key, data) in [
        ("extensions", r#"{"VENDOR_data":{"bufferView":0}}"#),
        ("extras", r#"{"bufferView":0}"#),
    ] {
        let mut doc = original.doc.clone();
        doc["asset"][key] = formframe::parse(data.as_bytes()).unwrap();
        let output = tmp.path().join(format!("{key}.glb"));
        fs::write(&input, build_glb(&doc.dump(), &original.bin)).unwrap();
        run(
            &format!(
                r#"{{"op":"mesh-polish","model":"{}","output":"{}","simplify_target_ratio":0.5}}"#,
                path(&input),
                path(&output)
            ),
            true,
        );
        let saved = Model::load(&output).unwrap();
        assert_eq!(saved.doc["asset"][key], doc["asset"][key]);
        assert_eq!(
            saved.doc["bufferViews"].items().unwrap()[0],
            doc["bufferViews"].items().unwrap()[0]
        );
        assert!(saved.bin.starts_with(&original.bin));
    }
}
