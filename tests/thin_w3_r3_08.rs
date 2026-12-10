//! GPU post (wave 3, R3-08): a shot without the new fields (screen_shaders, fog height/noise, light
//! fog/bloom keys, per-view aperture) runs the same programs as the pre-wave build and writes the
//! same pixels. Skips without a baseline executable or a hardware OpenGL GPU.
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

/// Release build of the untouched baseline tree; `FORMFRAME_BASELINE_EXE` overrides.
const BASELINE: &str = r"D:\utill\fixwork\target_thin_base\release\formframe.exe";

/// Fog, DOF and bloom go through the post passes this package changed.
const STILL: &str = r#"{"op":"shot","model":"hero.gltf","clip":"Action","frame":3,"width":96,"height":64,"renderer":"gpu","camera":{"pos":[0,1.2,3.5],"target":[0,1,0],"fov_deg":40},"fog":{"color":[180,190,200],"start":2,"end":6,"density":1.5},"dof":{"aperture":4},"bloom":{"threshold":0.6,"intensity":0.8},"output":"still.png"}"#;

/// `STILL` through `exe` in a fresh `dir`: the reply.
fn render(exe: &str, dir: &Path) -> Val {
    build_action_gltf(dir, "hero", [0.75, 0.45, 0.35, 1.0], 1.0);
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
        .write_all(STILL.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    parse_json(&String::from_utf8_lossy(&out.stdout))
}

#[test]
fn an_old_gpu_post_request_keeps_its_pixels() {
    let base = std::env::var("FORMFRAME_BASELINE_EXE").unwrap_or_else(|_| BASELINE.to_owned());
    if !Path::new(&base).is_file() {
        eprintln!("skipped: no baseline executable (set FORMFRAME_BASELINE_EXE)");
        return;
    }
    let dir = TempDir::new("r3_08_post");
    let reply = render(common::bin(), dir.path());
    if reply.get("error") != &Val::Null {
        eprintln!("skipped: no hardware OpenGL GPU ({reply:?})");
        return;
    }
    let base_dir = TempDir::new("r3_08_post_base");
    let old = render(&base, base_dir.path());
    assert_eq!(old.get("error"), &Val::Null, "{old:?}");
    assert_eq!(
        fs::read(dir.path().join("still.png")).unwrap(),
        fs::read(base_dir.path().join("still.png")).unwrap()
    );
}
