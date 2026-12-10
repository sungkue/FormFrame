//! Shot core wiring (wave 3, R3-04): a request without `ui`, `screen_shaders` or `vfx_effects` renders the
//! same pixels as the pre-wave build and gets no `ui` / `vfx_effects` key.
mod common;
use common::{
    TempDir,
    fixtures::build_action_gltf,
    json::{Val, parse_json},
};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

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

/// CPU still with sparks in front of the actor: the sprite path that now counts fragments.
const STILL: &str = r#"{"op":"shot","model":"hero.gltf","clip":"Action","frame":6,"width":96,"height":64,"renderer":"cpu","camera":{"pos":[0,1.2,3.5],"target":[0,1,0],"fov_deg":40},"vfx_particles":[{"kind":"sparks","pos":[0,1,0.5],"t0":0,"count":40,"speed":2,"life_s":0.5,"seed":3}],"output":"still.png"}"#;

const BASELINE: &str = r"D:\utill\fixwork\target_thin_base\release\formframe.exe";

#[test]
fn old_cpu_still_with_sprites_is_unchanged() {
    let dir = TempDir::new("r3_04_old");
    build_action_gltf(dir.path(), "hero", [0.75, 0.45, 0.35, 1.0], 1.0);
    let reply = submit(common::bin(), dir.path(), STILL);
    for key in ["ui", "vfx_effects", "screen_shaders"] {
        assert_eq!(reply.get("result").get(key), &Val::Null, "result.{key}");
    }
    let base = std::env::var("FORMFRAME_BASELINE_EXE").unwrap_or_else(|_| BASELINE.to_owned());
    if !Path::new(&base).is_file() {
        eprintln!("skipped: no baseline executable (set FORMFRAME_BASELINE_EXE)");
        return;
    }
    let base_dir = TempDir::new("r3_04_old_base");
    build_action_gltf(base_dir.path(), "hero", [0.75, 0.45, 0.35, 1.0], 1.0);
    submit(&base, base_dir.path(), STILL);
    assert_eq!(
        fs::read(dir.path().join("still.png")).unwrap(),
        fs::read(base_dir.path().join("still.png")).unwrap()
    );
}
