//! Same-GLB actors (wave 3, R3-12): actors on one textured GLB share one decode of its images and still
//! render the baseline's bytes.
mod common;
use common::{
    TempDir,
    glb::{build_glb, closed_box_data, push_f32, push_pad4, push_u16},
    json::{Val, parse_json},
    png::write_png_rgba,
};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

/// Release build of the untouched baseline tree; `FORMFRAME_BASELINE_EXE` overrides.
const BASELINE: &str = r"D:\utill\fixwork\target_thin_base\release\formframe.exe";

/// `job` through `exe` in `dir`; panics unless it succeeds.
fn submit(exe: &str, dir: &Path, job: &str) -> Val {
    let mut child = Command::new(exe)
        .args(["submit", "--standalone", "--json", "-"])
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(job.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let reply = parse_json(&String::from_utf8_lossy(&out.stdout));
    assert!(out.status.success(), "{reply:?}");
    reply
}

/// `box.glb` in `dir`: a box with TEXCOORD_0 and an embedded 16x16 PNG base colour texture.
fn textured_box(dir: &Path) {
    let rgba: Vec<u8> = (0..16u32)
        .flat_map(|y| (0..16u32).flat_map(move |x| [(16 * x) as u8, (16 * y) as u8, 200, 255]))
        .collect();
    let png = dir.join("tex.png");
    write_png_rgba(&png, 16, 16, &rgba);
    let png = fs::read(&png).unwrap();
    let (pos, nrm, idx, lo, hi) = closed_box_data([-0.4, 0.0, -0.4], [0.4, 0.8, 0.4]);
    let uv: Vec<f32> = pos
        .chunks(3)
        .flat_map(|p| [p[0] + 0.5, p[1] + 0.5 * p[2]])
        .collect();
    let mut bin = Vec::new();
    let mut views = vec![
        push_f32(&mut bin, &pos),
        push_f32(&mut bin, &nrm),
        push_f32(&mut bin, &uv),
        push_u16(&mut bin, &idx),
    ];
    let png_at = push_pad4(&mut bin);
    bin.extend_from_slice(&png);
    views.push((png_at, png.len()));
    push_pad4(&mut bin);
    let views = views
        .iter()
        .map(|(o, l)| format!(r#"{{"buffer":0,"byteOffset":{o},"byteLength":{l}}}"#))
        .collect::<Vec<_>>()
        .join(",");
    let doc = format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],
        "nodes":[{{"name":"Box","mesh":0}}],"buffers":[{{"byteLength":{}}}],"bufferViews":[{views}],
        "accessors":[{{"bufferView":0,"componentType":5126,"count":8,"type":"VEC3","min":{lo:?},"max":{hi:?}}},
          {{"bufferView":1,"componentType":5126,"count":8,"type":"VEC3"}},
          {{"bufferView":2,"componentType":5126,"count":8,"type":"VEC2"}},
          {{"bufferView":3,"componentType":5123,"count":{},"type":"SCALAR"}}],
        "images":[{{"bufferView":4,"mimeType":"image/png"}}],"textures":[{{"source":0}}],
        "materials":[{{"name":"Tex","pbrMetallicRoughness":{{"baseColorTexture":{{"index":0}},"metallicFactor":0.0,"roughnessFactor":0.7}}}}],
        "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0,"NORMAL":1,"TEXCOORD_0":2}},"indices":3,"material":0}}]}}]}}"#,
        bin.len(),
        idx.len()
    );
    fs::write(dir.join("box.glb"), build_glb(&doc, &bin)).unwrap();
}

/// Old request unchanged: three actors on one GLB (the work tree decodes its texture once for all three)
/// write the same PNG bytes as the baseline, which decodes it once per actor.
#[test]
fn three_actors_on_one_glb_render_the_baseline_bytes() {
    let exe = std::env::var("FORMFRAME_BASELINE_EXE").unwrap_or_else(|_| BASELINE.to_owned());
    if !Path::new(&exe).is_file() {
        eprintln!("skipped: no baseline executable (set FORMFRAME_BASELINE_EXE)");
        return;
    }
    let job = r#"{"op":"shot","frame":0,"width":160,"height":96,"floor":true,
        "camera":{"pos":[0,1.4,4],"target":[0,0.4,0],"fov_deg":45},
        "actors":[{"model":"box.glb","offset":[-1.2,0,0]},{"model":"box.glb"},{"model":"box.glb","offset":[1.2,0,0]}],
        "output":"three.png"}"#;
    let (dir, base_dir) = (TempDir::new("r3_12"), TempDir::new("r3_12_base"));
    textured_box(dir.path());
    textured_box(base_dir.path());
    let new = submit(common::bin(), dir.path(), job);
    let base = submit(&exe, base_dir.path(), job);
    assert_eq!(
        new.get("result").get("renderer").as_str(),
        base.get("result").get("renderer").as_str()
    );
    assert!(
        fs::read(dir.path().join("three.png")).unwrap()
            == fs::read(base_dir.path().join("three.png")).unwrap(),
        "three.png differs from the baseline"
    );
}
