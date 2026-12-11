//! R3-07 vfx-B: the new particle fields at their neutral values draw today's sprites byte for byte.
mod common;

use common::{TempDir, fixtures::build_action_gltf, run_cli};
use std::{fs, path::Path};

fn p(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// CPU still of `effects` at frame 8; the png bytes.
fn still(dir: &Path, name: &str, effects: &str) -> Vec<u8> {
    let model = p(&dir.join("hero.gltf"));
    let out = dir.join(format!("{name}.png"));
    let job = format!(
        r#"{{"op":"shot","model":"{model}","width":160,"height":90,"fps":30,"frame":8,"renderer":"cpu","output":"{}",{effects}}}"#,
        p(&out)
    );
    let run = run_cli(&["submit", "--standalone", "--json", "-"], Some(&job), None);
    assert!(
        run.status.success(),
        "{job}\n{}",
        String::from_utf8_lossy(&run.stdout)
    );
    fs::read(out).unwrap()
}

#[test]
fn neutral_new_fields_keep_todays_sprites() {
    let dir = TempDir::new("r3_07_neutral");
    build_action_gltf(dir.path(), "hero", [0.75, 0.45, 0.35, 1.0], 1.0);
    // a bolt with forks, smoke, sparks and a decal: every sprite profile the new fields touch
    let layers = |bolt: &str, smoke: &str, decal: &str| {
        format!(
            r#""vfx_particles":[
{{"kind":"bolt","pos":[0,1.6,0.4],"target":[0.4,0.1,0.4],"jitter":0.15,"branches":3,"sub_branches":2,"t0":0,"life_s":1{bolt}}},
{{"kind":"smoke","pos":[0.2,0.4,0.3],"count":12,"t0":0,"t1":0.2,"life_s":1,"seed":5{smoke}}},
{{"kind":"sparks","pos":[0,0.8,0.5],"count":24,"t0":0.1,"life_s":0.6,"gravity":9}},
{{"kind":"decal","pos":[0,0.02,0.5],"size":[1,1.2],"t0":0,"life_s":2,"blend":"alpha"{decal}}}]"#
        )
    };
    let today = still(dir.path(), "today", &layers("", "", ""));
    let neutral = still(
        dir.path(),
        "neutral",
        &format!(
            r#""vfx_sort":"emission",{}"#,
            layers(
                r#","segments":16,"beam_core":0,"scroll_hz":0"#,
                r#","shading":"flat","blend":"alpha""#,
                ""
            )
        ),
    );
    assert!(today == neutral, "neutral new fields changed the frame");
}
