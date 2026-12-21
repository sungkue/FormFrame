#![allow(clippy::redundant_closure, clippy::chunks_exact_to_as_chunks)]
mod common;

use common::{
    TempDir, extract_str,
    glb::{PbrMat, SceneGlbBuilder},
    png::decode_png_rgb24,
    run_json, run_json_res,
};
use formframe::json::{J, parse};
use std::{collections::HashMap, fs, path::Path};

fn scene(dir: &Path) -> String {
    let glb = dir.join("box.glb");
    let mut b = SceneGlbBuilder::new();
    b.add_box(
        [0.0, 0.5, 0.0],
        [1.0, 1.0, 1.0],
        &PbrMat::new("clay", [0.6, 0.6, 0.6], 0.0, 0.8),
    );
    fs::write(&glb, b.build()).unwrap();
    glb.to_string_lossy().replace('\\', "\\\\")
}

fn shot(dir: &Path, model: &str, name: &str, extra: &str) -> (bool, J, Vec<u8>) {
    let out = dir.join(format!("{name}.png"));
    let (ok, stdout, stderr) = run_json_res(&format!(
        r#"{{"op":"shot","model":"{model}","frame":0,"width":64,"height":48,"output":"{}",{extra}}}"#,
        out.to_string_lossy().replace('\\', "\\\\")
    ));
    let reply = parse(stdout.as_bytes()).unwrap_or_else(|e| panic!("{e}: {stdout} {stderr}"));
    let png = if ok {
        decode_png_rgb24(&out)
    } else {
        Vec::new()
    };
    (ok, reply, png)
}

fn warnings(reply: &J) -> Vec<String> {
    // an empty list is left out of the reply
    let w = &reply["metrics"]["warnings"];
    w.list()
        .unwrap()
        .iter()
        .map(|x| x.s().unwrap().to_owned())
        .collect()
}

#[test]
fn srgb_fields_given_unit_values_warn_and_keep_their_result() {
    let tmp = TempDir::new("color_srgb_warn");
    let model = scene(tmp.path());
    let cpu = r#""renderer":"cpu""#;
    let (ok, reply, unit) = shot(
        tmp.path(),
        &model,
        "unit",
        &format!(
            r#"{cpu},"background":[0.9,0.9,0.9],"fog":{{"color":[0.5,0.5,0.5],"start":1,"end":9}}"#
        ),
    );
    assert!(ok, "{}", reply.dump());
    let w = warnings(&reply);
    let has = |s: &str| w.iter().any(|x| x.contains(s));
    assert!(
        has(
            "background: this field is 0..255 sRGB; [0.9,0.9,0.9] looks like 0..1 - did you mean [230,230,230]?"
        ),
        "{w:?}"
    );
    assert!(
        has("fog.color: this field is 0..255 sRGB; [0.5,0.5,0.5] looks like 0..1"),
        "{w:?}"
    );
    // the value is still read as 0..255 and rounded, as before the warning existed
    let (_, _, ones) = shot(
        tmp.path(),
        &model,
        "ones",
        &format!(r#"{cpu},"background":[1,1,1],"fog":{{"color":[1,1,1],"start":1,"end":9}}"#),
    );
    assert_eq!(unit, ones);

    let (ok, reply, _) = shot(
        tmp.path(),
        &model,
        "plain",
        &format!(r#"{cpu},"background":[0,0,0],"fog":{{"color":[10,20,30],"start":1,"end":9}}"#),
    );
    assert!(ok);
    assert!(
        !warnings(&reply).iter().any(|x| x.contains("looks like")),
        "{}",
        reply.dump()
    );
}

#[test]
fn linear_field_given_0_255_values_fails_with_the_linear_value() {
    let tmp = TempDir::new("color_linear_err");
    let model = scene(tmp.path());
    let (ok, reply, _) = shot(tmp.path(), &model, "floor", r#""floor_color":[200,100,50]"#);
    assert!(!ok);
    let e = reply["error"].s().unwrap();
    assert!(
        e.contains("floor_color: this field is linear 0..1; [200,100,50] looks like 0..255 sRGB - did you mean [0.578,0.127,0.032]?"),
        "{e}"
    );
    let (ok, reply, _) = shot(
        tmp.path(),
        &model,
        "floor_ok",
        r#""renderer":"cpu","floor_color":[0.5,0.2,0.1]"#,
    );
    assert!(ok, "{}", reply.dump());
}

/// Every RGB field states its space: "sRGB 0..255", or a linear range, or at least "not 0..255".
#[test]
fn every_color_field_names_its_space_in_the_schema() {
    let text = fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/job.schema.json")).unwrap();
    let schema = parse(&text).unwrap();
    let defs = &schema["$defs"];
    let deref = |n: &'_ J| -> J {
        match n["$ref"].s() {
            Ok(r) => defs[r.trim_start_matches("#/$defs/")].clone(),
            Err(_) => n.clone(),
        }
    };
    let rgb_array = |n: &J| {
        let n = deref(n);
        n["type"].s().ok() == Some("array")
            && (n["maxItems"].u().ok() == Some(3)
                || deref(&n["items"])["maxItems"].u().ok() == Some(3))
    };
    // a tagged colour is a oneOf with the plain [r, g, b] array as one branch
    let is_rgb = |n: &J| {
        rgb_array(n) || matches!(&deref(n)["oneOf"], J::Arr(b) if b.iter().any(|b| rgb_array(b)))
    };
    let named = |k: &str| {
        k != "color_balance"
            && (k.contains("color")
                || k.contains("tint")
                || matches!(k, "top" | "bottom" | "horizon" | "emissive")
                || matches!(k, "warm_highlights" | "cool_shadows"))
    };
    let mut missing = Vec::new();
    let mut seen = 0;
    fn walk(n: &J, path: &str, f: &mut dyn FnMut(&str, &J)) {
        match n {
            J::Obj(m) => {
                for (k, v) in m {
                    let p = format!("{path}/{k}");
                    f(&p, v);
                    walk(v, &p, f);
                }
            }
            J::Arr(a) => a
                .iter()
                .enumerate()
                .for_each(|(i, v)| walk(v, &format!("{path}/{i}"), f)),
            _ => {}
        }
    }
    walk(&schema, "", &mut |path, v| {
        let Some((parent, key)) = path.rsplit_once('/') else {
            return;
        };
        if !parent.ends_with("/properties") || !named(key) || !is_rgb(v) {
            return;
        }
        seen += 1;
        let d = match v["description"].s() {
            Ok(d) => d.to_owned(),
            Err(_) => deref(v)["description"].s().unwrap_or("").to_owned(),
        };
        if !(d.contains("sRGB 0..255") || d.contains("linear") || d.contains("not 0..255")) {
            missing.push(path.to_owned());
        }
    });
    assert!(seen > 40, "color field walk found only {seen}");
    assert!(
        missing.is_empty(),
        "color fields without a space/range: {missing:#?}"
    );
}

#[test]
fn describe_shows_the_space_of_a_shared_color_def() {
    let fields = ["floor_color".to_owned(), "fog.color".to_owned()];
    let d = formframe::discovery::describe_op_brief("shot", Some(&fields), false).unwrap();
    let desc = |f: &str| d["fields"][f]["description"].s().unwrap_or("").to_owned();
    assert!(desc("floor_color").contains("linear 0..1"), "{}", d.dump());
    assert!(desc("fog.color").contains("sRGB 0..255"), "{}", d.dump());
}

/// Legacy (non-PBR) GPU frames hold display sRGB; fog must still mix in linear and land on the requested color.
#[test]
fn legacy_fog_color_matches_on_cpu_and_gpu() {
    let tmp = TempDir::new("color_fog_parity");
    let model = scene(tmp.path());
    let probe = run_json(&format!(
        r#"{{"op":"shot","model":"{model}","renderer":"auto","frame":0,"width":64,"height":48,"output":"{}"}}"#,
        tmp.path()
            .join("probe.png")
            .to_string_lossy()
            .replace('\\', "\\\\")
    ));
    if extract_str(&probe, "renderer") != Some("gpu") {
        common::gpu_skip(format!("no GPU; skipping legacy fog parity: {probe}"));
        return;
    }
    let fogged = |r: &str| {
        let extra = format!(
            r#""renderer":"{r}","background":[20,20,20],"fog":{{"color":[128,128,128],"start":0.01,"end":0.02}}"#
        );
        let (ok, reply, png) = shot(tmp.path(), &model, &format!("fog_{r}"), &extra);
        assert!(ok, "{}", reply.dump());
        let mut count = HashMap::<[u8; 3], usize>::new();
        for px in png.chunks_exact(3).filter(|p| *p != [20, 20, 20]) {
            *count.entry([px[0], px[1], px[2]]).or_default() += 1;
        }
        count.into_iter().max_by_key(|(_, n)| *n).unwrap().0
    };
    let (cpu, gpu) = (fogged("cpu"), fogged("gpu"));
    assert_eq!(cpu, [128; 3]);
    assert!(
        gpu.iter().all(|&v| v.abs_diff(128) <= 2),
        "gpu fogged pixel {gpu:?}, cpu {cpu:?}"
    );
}
