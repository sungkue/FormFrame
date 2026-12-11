//! The response channel: a standalone call prints once, on stdout; numbers print at the precision
//! they carry; measurements of the request sit in `result` once; what the engine changed is listed
//! in a top-level `adjusted` array that is absent when nothing changed.
mod common;
use common::{
    TempDir, esc_path,
    fixtures::build_action_gltf,
    glb::{build_glb, push_f32, push_u16},
    json::{Val, parse_json},
    run_cli,
};
use std::{fs, path::Path, process::Output};

fn standalone(job: &str, cwd: Option<&Path>) -> Output {
    run_cli(&["submit", "--standalone", "--json", "-"], Some(job), cwd)
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

/// One triangle whose f32 vertices reach y = 1.2, moved by a node translation of 1500000.125 m on
/// x (exactly an f32) and 1500000.123 m on z (not one).
fn far_triangle(dir: &Path) -> String {
    let mut bin = Vec::new();
    let (po, pl) = push_f32(&mut bin, &[0., 0., 0., 1., 0., 0., 0., 1.2, 0.]);
    let (io, il) = push_u16(&mut bin, &[0, 1, 2]);
    let doc = format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],"nodes":[{{"name":"far","mesh":0,"translation":[1500000.125,0,1500000.123]}}],"meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}},"indices":1}}]}}],"buffers":[{{"byteLength":{}}}],"bufferViews":[{{"buffer":0,"byteOffset":{po},"byteLength":{pl}}},{{"buffer":0,"byteOffset":{io},"byteLength":{il}}}],"accessors":[{{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1.2,0]}},{{"bufferView":1,"componentType":5123,"count":3,"type":"SCALAR"}}]}}"#,
        bin.len()
    );
    let path = dir.join("far.glb");
    fs::write(&path, build_glb(&doc, &bin)).unwrap();
    esc_path(&path)
}

#[test]
fn a_standalone_call_prints_its_reply_once_on_stdout_at_the_precision_it_carries() {
    let dir = TempDir::new("thin_r1_print");
    let model = far_triangle(dir.path());
    let out = standalone(
        &format!(r#"{{"op":"inspect","model":"{model}","deep":true,"compact":true}}"#),
        None,
    );
    let (stdout, stderr) = (text(&out.stdout), text(&out.stderr));
    assert!(out.status.success(), "stdout: {stdout}\nstderr: {stderr}");
    assert_eq!(stderr, "", "a standalone success writes nothing to stderr");
    assert_eq!(stdout.trim().lines().count(), 1, "{stdout}");
    let reply = parse_json(&stdout);
    let result = reply.get("result");
    let (lo, hi) = (
        result.get("bounds_min").as_arr(),
        result.get("bounds_max").as_arr(),
    );
    // an f32 vertex prints as its f32 (1.2), not as the f64 it widens to (1.2000000476837158)
    assert_eq!(hi[1].as_f64(), 1.2, "{stdout}");
    assert!(!stdout.contains("1.2000000476"), "{stdout}");
    // large-world coordinates keep their millimetres, an f32-exact one included
    assert_eq!(lo[0].as_f64(), 1500000.125, "{stdout}");
    assert_eq!(hi[0].as_f64(), 1500001.125, "{stdout}");
    assert_eq!(lo[2].as_f64(), 1500000.123, "{stdout}");
    assert_eq!(
        reply.get("adjusted"),
        &Val::Null,
        "nothing was changed: {stdout}"
    );

    let missing = esc_path(&dir.path().join("missing.glb"));
    let out = standalone(&format!(r#"{{"op":"inspect","model":"{missing}"}}"#), None);
    let (stdout, stderr) = (text(&out.stdout), text(&out.stderr));
    assert!(!out.status.success(), "{stdout}");
    assert_eq!(stderr, "", "the error is printed once, on stdout");
    let reply = parse_json(&stdout);
    assert!(
        reply.get("error").as_str().contains("missing.glb"),
        "{stdout}"
    );
    assert_eq!(reply.get("hint"), &Val::Null, "{stdout}");
}

#[test]
fn readability_is_reported_once_and_a_renderer_fallback_is_an_adjusted_row() {
    let dir = TempDir::new("thin_r1_shot");
    build_action_gltf(dir.path(), "hero", [0.06, 0.06, 0.07, 1.0], 1.0);
    let shot = |extra: &str, output: &str| {
        let out = standalone(
            &format!(
                r#"{{"op":"shot","model":"hero.gltf","clip":"Action","frame":5,"width":128,"height":96,"floor":false,
                "camera_keys":[{{"frame":0,"pos":[0.35,1.25,2.4],"target":[-0.8,0.9,0.0]}}],{extra},"output":"{output}"}}"#
            ),
            Some(dir.path()),
        );
        let stdout = text(&out.stdout);
        assert!(
            out.status.success(),
            "stdout: {stdout}\nstderr: {}",
            text(&out.stderr)
        );
        stdout
    };

    let stdout = shot(
        r#""renderer":"cpu","readability_report":true,"passes":["rgb"]"#,
        "readable.png",
    );
    assert_eq!(
        stdout.matches("\"visual_readability\"").count(),
        1,
        "{stdout}"
    );
    let reply = parse_json(&stdout);
    assert_ne!(reply.get("result").get("visual_readability"), &Val::Null);
    assert_eq!(reply.get("metrics").get("visual_readability"), &Val::Null);

    // diagnostic passes route `auto` and `gpu` to the CPU on every host
    let renderer_row = |reply: &Val| {
        reply
            .get("adjusted")
            .as_arr_or_empty()
            .iter()
            .find(|r| r.get("field").as_str() == "renderer")
            .cloned()
    };
    // `auto` chose: the result names the fallback, no request value was changed
    let stdout = shot(r#""renderer":"auto","passes":["rgb","zebra"]"#, "auto.png");
    let reply = parse_json(&stdout);
    assert_eq!(reply.get("result").get("renderer").as_str(), "cpu");
    assert_ne!(reply.get("result").get("renderer_fallback"), &Val::Null);
    assert!(renderer_row(&reply).is_none(), "{stdout}");

    let stdout = shot(
        r#""renderer":"gpu","passes":["rgb","zebra"]"#,
        "fallback.png",
    );
    let reply = parse_json(&stdout);
    assert_eq!(reply.get("result").get("renderer").as_str(), "cpu");
    assert_ne!(reply.get("result").get("renderer_fallback"), &Val::Null);
    let row = renderer_row(&reply).unwrap_or_else(|| panic!("no renderer row: {stdout}"));
    let keys: Vec<&str> = row.as_obj().keys().map(String::as_str).collect();
    assert_eq!(keys, ["field", "got", "used", "why"], "{stdout}");
    assert_eq!(row.get("got").as_str(), "gpu");
    assert_eq!(row.get("used").as_str(), "cpu");
    assert_eq!(row.get("why").as_str(), "renderer_fallback");
}
