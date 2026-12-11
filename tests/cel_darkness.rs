mod common;

use common::{
    glb::{PbrMat, SceneGlbBuilder},
    json::parse_json,
    png::decode_stored_png_rgb,
    run_cli,
};
use std::{
    fs,
    time::{SystemTime, UNIX_EPOCH},
};

#[test]
fn all_look_presets_are_black_without_light_on_cpu_and_gpu() {
    let dir = std::env::temp_dir().join(format!(
        "formframe_darkness_{}_{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).unwrap();
    let mut scene = SceneGlbBuilder::new();
    scene.add_box(
        [0.0, 0.0, 0.0],
        [1.3, 1.8, 1.0],
        &PbrMat::new("surface", [0.7, 0.45, 0.25], 0.0, 0.65),
    );
    fs::write(dir.join("scene.glb"), scene.build()).unwrap();
    let listing = run_cli(
        &["tool", "preset", "look", "--standalone", "--json"],
        None,
        Some(&dir),
    );
    assert!(listing.status.success());
    let listing = parse_json(std::str::from_utf8(&listing.stdout).unwrap());
    let probe = run_cli(
        &["submit", "--standalone", "--json", "-"],
        Some(
            r#"{"op":"shot","model":"scene.glb","renderer":"auto","frame":0,"width":16,"height":16,"output":"probe.png"}"#,
        ),
        Some(&dir),
    );
    let gpu = String::from_utf8_lossy(&probe.stdout).contains(r#""renderer":"gpu""#);
    let renderers: &[&str] = if gpu { &["cpu", "gpu"] } else { &["cpu"] };
    if !gpu {
        eprintln!("no GPU: checking the CPU renderer only");
    }
    let mut failures = Vec::new();
    for preset in listing.get("names").as_arr() {
        let name = preset.get("name").as_str();
        for &renderer in renderers {
            let output = format!("{name}_{renderer}.png");
            let job = format!(
                r#"{{"op":"shot","model":"scene.glb","frame":0,"width":48,"height":36,"ssaa":1,"look_preset":"{name}","default_lights":false,"atmosphere":false,"aerial_fog":false,"god_rays":false,"lens":false,"point_lights":[],"spot_lights":[],"light_keys":[{{"frame":0,"ambient":[0,0,0],"key_intensity":0,"fill_intensity":0,"rim_intensity":0}}],"background":[0,0,0],"camera":{{"pos":[2,1.5,4],"target":[0,0,0],"fov_deg":40}},"output":"{output}"}}"#
            );
            let result = run_cli(
                &[
                    "submit",
                    "--standalone",
                    "--renderer",
                    renderer,
                    "--threads",
                    "2",
                    "--json",
                    "-",
                ],
                Some(&job),
                Some(&dir),
            );
            if !result.status.success() {
                failures.push(format!(
                    "{name}/{renderer}: {}",
                    String::from_utf8_lossy(&result.stdout)
                ));
                continue;
            }
            let reply = parse_json(std::str::from_utf8(&result.stdout).unwrap());
            if reply.get("result").get("renderer").as_str() != renderer {
                failures.push(format!("{name}/{renderer}: unexpected renderer"));
                continue;
            }
            let (_, _, pixels) = decode_stored_png_rgb(&dir.join(output));
            let nonzero = pixels.iter().filter(|p| **p != [0, 0, 0]).count();
            if nonzero != 0 {
                failures.push(format!("{name}/{renderer}: {nonzero} nonzero pixels"));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
