//! Wave 3, R2-03 (callers of the body model): contact-detect keeps its old numbers, spring chains
//! take snake_case keys with the same result as PascalCase, inspect reports the resolved body in
//! every mode, and the motion_diff snap patch is offered only when the popping detection is named.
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

/// `job` through `exe` in `dir`: (exit ok, parsed stdout).
fn submit(exe: &str, dir: &Path, job: &str) -> (bool, Val) {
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
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    (out.status.success(), parse_json(&stdout))
}

fn run(dir: &Path, job: &str) -> Val {
    let (ok, reply) = submit(common::bin(), dir, job);
    assert!(ok, "{reply:?}");
    reply
}

fn error(dir: &Path, job: &str) -> String {
    let (ok, reply) = submit(common::bin(), dir, job);
    assert!(!ok, "{reply:?}");
    reply.get("error").as_str().to_owned()
}

fn baseline() -> Option<String> {
    let base = std::env::var_os("FORMFRAME_BASELINE_EXE");
    if base.is_none() {
        eprintln!("FORMFRAME_BASELINE_EXE not set: compare with the pre-wave build skipped");
    }
    base.map(|b| b.to_string_lossy().into_owned())
}

fn walker(tag: &str) -> TempDir {
    let tmp = TempDir::new(tag);
    build_action_gltf(tmp.path(), "walk", [0.7, 0.7, 0.7, 1.0], 3.0);
    tmp
}

fn flags(v: &Val) -> Vec<bool> {
    v.as_arr().iter().map(Val::as_bool).collect()
}

fn spans(v: &Val) -> Vec<[f64; 2]> {
    v.as_arr()
        .iter()
        .map(|s| [s.as_arr()[0].as_f64(), s.as_arr()[1].as_f64()])
        .collect()
}

/// One point, up axis z, 10 fps, 1 unit = 1 cm: heights 0 0 3.5 3.6 10 10 0 0 0 0, then two 6 cm
/// steps. Contact = within 0.035 m of the floor and at most 0.6 m/s, both bounds inclusive.
const TRACKS: &str = r#"{"fps":10,"joints":{"p":[[0,0,0],[0,0,0],[0,0,3.5],[0,0,3.6],[0,0,10],[0,0,10],[0,0,0],[0,0,0],[6,0,0],[12,0,0]]}}"#;
const CONTACT: &str = r#"{"op":"contact-detect","tracks":"tracks.json","points":{"foot":"p"},"meters_per_unit":0.01}"#;

#[test]
fn contact_detect_keeps_its_numbers() {
    let dir = TempDir::new("r2_03_contact");
    fs::write(dir.path().join("tracks.json"), TRACKS).unwrap();
    let reply = run(dir.path(), CONTACT);
    let r = reply.get("result");
    // floor = 5th percentile height 0; frame 2 sits on the height bound, frames 8-9 on the speed
    // bound, frame 6 lands at 1 m/s
    let on = [
        true, true, true, false, false, false, false, true, true, true,
    ];
    assert_eq!(flags(r.get("contacts").get("foot")), on, "{r:?}");
    assert_eq!(
        spans(r.get("contact_spans").get("foot")),
        [[0., 2.], [7., 9.]]
    );
    assert_eq!(r.get("contact_ground").get("foot").as_f64(), 0.);
    assert_eq!(r.get("contact_ground_rule").as_str(), "point_height_p5");

    // a given ground 1 cm up: frame 3 is 2.6 cm above it, in contact
    let grounded = run(
        dir.path(),
        &CONTACT.replace(r#""meters_per_unit""#, r#""ground":1,"meters_per_unit""#),
    );
    let g = grounded.get("result");
    let on = [
        true, true, true, true, false, false, false, true, true, true,
    ];
    assert_eq!(flags(g.get("contacts").get("foot")), on, "{g:?}");
    assert_eq!(g.get("contact_ground").get("foot").as_f64(), 1.);
    assert_eq!(g.get("contact_ground_rule").as_str(), "request.ground");

    let Some(base) = baseline() else { return };
    let base_dir = TempDir::new("r2_03_contact_base");
    fs::write(base_dir.path().join("tracks.json"), TRACKS).unwrap();
    let (ok, old) = submit(&base, base_dir.path(), CONTACT);
    assert!(ok, "{old:?}");
    for (key, value) in old.get("result").as_obj() {
        assert_eq!(r.get(key), value, "result.{key}");
    }
}

const PASCAL: &str = r#"{"Bones":["hand.R"],"Hz":4,"Zeta":0.3,"Inertia":1.2,"Drag":0.1,"WindDrag":0.2,"WindMode":"gain","MaxBendDeg":60,"LeafLen":0.05,"SwayAmp":0.1,"SwayRate":1.5,"Seed":7}"#;
const SNAKE: &str = r#"{"bones":["hand.R"],"hz":4,"zeta":0.3,"inertia":1.2,"drag":0.1,"wind_drag":0.2,"wind_mode":"gain","max_bend_deg":60,"leaf_len":0.05,"sway_amp":0.1,"sway_rate":1.5,"seed":7}"#;

fn bake_job(chain: &str) -> String {
    format!(
        r#"{{"op":"clip-edit","model":"walk.gltf","source_clip":"Action","clip":"Baked","output":"out.glb",
        "bake_physics":{{"spring_chains":[{chain}],"wind":[0,0,-3]}}}}"#
    )
}

/// (physics_baked, output bytes) of one bake in a fresh folder.
fn bake(exe: &str, tag: &str, chain: &str) -> (Val, Vec<u8>) {
    let dir = walker(tag);
    let (ok, reply) = submit(exe, dir.path(), &bake_job(chain));
    assert!(ok, "{reply:?}");
    let baked = reply.get("result").get("physics_baked").clone();
    (baked, fs::read(dir.path().join("out.glb")).unwrap())
}

#[test]
fn snake_case_spring_keys_bake_the_same_bytes() {
    let (pascal, pascal_glb) = bake(common::bin(), "r2_03_pascal", PASCAL);
    assert!(pascal.get("stable").as_bool(), "{pascal:?}");
    let (snake, snake_glb) = bake(common::bin(), "r2_03_snake", SNAKE);
    assert_eq!(snake, pascal);
    assert!(snake_glb == pascal_glb, "snake_case keys baked other bytes");

    let Some(base) = baseline() else { return };
    let (old, old_glb) = bake(&base, "r2_03_pascal_base", PASCAL);
    for (key, value) in old.as_obj() {
        assert_eq!(pascal.get(key), value, "physics_baked.{key}");
    }
    assert!(pascal_glb == old_glb, "PascalCase bake changed bytes");
}

#[test]
fn both_spellings_of_a_spring_key_are_refused_by_name() {
    let dir = walker("r2_03_both");
    let e = error(
        dir.path(),
        &bake_job(r#"{"Bones":["hand.R"],"Hz":4,"hz":4}"#),
    );
    assert!(
        e.contains("spring_chains[0]: give Hz or hz, not both"),
        "{e}"
    );
}

#[test]
fn inspect_reports_the_body_in_every_mode() {
    let dir = walker("r2_03_inspect");
    for extra in [
        "",
        r#","deep":true"#,
        r#","deep":false"#,
        r#","compact":true"#,
        r#","compact":true,"deep":true"#,
        r#","compact":true,"deep":false"#,
    ] {
        let v = run(
            dir.path(),
            &format!(r#"{{"op":"inspect","model":"walk.gltf"{extra}}}"#),
        );
        let r = v.get("result");
        let body = r.get("body");
        assert!(!body.get("plan").as_str().is_empty(), "{extra}: {v:?}");
        assert_eq!(body.get("roles").get("pelvis").as_str(), "hips", "{extra}");
        assert_ne!(r.get("auto_rig"), &Val::Null, "{extra}");
        if extra.contains("compact") && !extra.contains("false") {
            assert_eq!(
                r.get("key_bones").get("pelvis").get("name").as_str(),
                "hips",
                "{extra}: {v:?}"
            );
        }
    }
    // the request's rig_roles reach every mode
    for extra in ["", r#","compact":true"#, r#","deep":false"#] {
        let e = error(
            dir.path(),
            &format!(
                r#"{{"op":"inspect","model":"walk.gltf","rig_roles":{{"arm.L":["hips","nope","hand.R"]}}{extra}}}"#
            ),
        );
        assert!(e.starts_with("rig_roles.arm.L[1]"), "{extra}: {e}");
    }
}

/// hand.R turns 130 deg for frame 5 only: a hyperextension snap.
fn snap_clip(dir: &Path, out: &str, extra: &str) -> Val {
    run(
        dir,
        &format!(
            r#"{{"op":"clip-edit","model":"walk.gltf","clip":"Snap","output":"{out}.glb","frames":10,"fps":30,
            "keyposes":[{{"frame":0}},{{"frame":9}}],
            "deltas":[{{"bone":"hand.R","from_frame":5,"to_frame":5,"rot_deg":[0,130,0]}}]{extra}}}"#
        ),
    )
    .get("result")
    .get("motion_diff")
    .clone()
}

fn snap_patches(md: &Val) -> usize {
    md.get("suggested_patches")
        .as_arr_or_empty()
        .iter()
        .filter(|p| p.get("issue").as_str() == "non_hit_angular_pop")
        .count()
}

#[test]
fn the_snap_patch_answers_only_a_named_popping_detection() {
    let dir = walker("r2_03_snap");
    let plain = snap_clip(dir.path(), "plain", "");
    let snap = plain
        .get("warnings")
        .as_arr()
        .iter()
        .find(|w| w.get("type").as_str() == "self_collision_or_hyperextension")
        .cloned()
        .unwrap_or_else(|| panic!("no snap warning: {plain:?}"));
    assert_eq!(snap.get("kind").as_str(), "hyperextension_snap");
    assert_eq!(snap.get("bone").as_str(), "hand.R");
    assert_eq!(snap.get("frame").as_f64(), 5.);
    assert_eq!(snap_patches(&plain), 0, "{plain:?}");

    // naming the popping detection asks for its patch; another bound does not
    let asked = snap_clip(
        dir.path(),
        "asked",
        r#","thresholds":{"popping_min_deg":10}"#,
    );
    assert_eq!(snap_patches(&asked), 1, "{asked:?}");
    let other = snap_clip(
        dir.path(),
        "other",
        r#","thresholds":{"balance_offset_m":5}"#,
    );
    assert_eq!(snap_patches(&other), 0, "{other:?}");
}
