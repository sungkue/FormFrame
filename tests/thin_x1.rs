//! VFX particles: a partial frame range draws what the full range draws, caps that only bounded
//! cost are gone, and alpha_keys drive alpha over life.
mod common;

use common::{
    TempDir, esc_path,
    glb::{PbrMat, SceneGlbBuilder},
    json::{Val, parse_result},
    png::decode_stored_png_rgb,
    run_cli, run_cli_checked,
};
use std::{fs, path::Path};

fn write_box(path: &Path) {
    let mut b = SceneGlbBuilder::new();
    b.add_box(
        [0.0, 0.5, 0.0],
        [0.6, 1.0, 0.6],
        &PbrMat::new("body", [0.7, 0.7, 0.7], 0.0, 0.5),
    );
    fs::write(path, b.build()).unwrap();
}

fn shot(glb: &Path, range: &str, out: &Path, extra: &str) -> String {
    format!(
        r#"{{"op":"shot","model":"{glb}","renderer":"cpu","width":96,"height":72,"fps":30,{range},
        "output":"{out}","background":{{"top":[20,20,24],"bottom":[10,10,12]}},
        "camera":{{"pos":[0,1,4],"target":[0,0.9,0]}}{extra}}}"#,
        glb = esc_path(glb),
        out = esc_path(out),
    )
}

#[test]
fn a_partial_range_draws_particles_a_trigger_fired_before_it() {
    let tmp = TempDir::new("thin_x1_partial");
    let dir = tmp.path();
    let glb = dir.join("box.glb");
    write_box(&glb);
    let vfx = r#","hitstops":[{"t":0.5,"duration_s":0.1}],
        "vfx_particles":[{"kind":"embers","pos":[0,1,0.6],"count":30,"life_s":1.5,"speed":1,
          "seed":3,"trigger":{"kind":"on_hitstop"}}]"#;
    let run = |name: &str, range: &str, extra: &str| -> (Val, Vec<u8>) {
        let out = dir.join(name);
        fs::create_dir_all(&out).unwrap();
        let reply = run_cli_checked(
            dir,
            None,
            &shot(
                &glb,
                &format!(r#""start_frame":{range},"format":"png_seq""#),
                &out,
                extra,
            ),
        );
        (reply, fs::read(out.join("rgb_0018.png")).unwrap())
    };
    let (full, full_png) = run("full", r#"0,"end_frame":20"#, vfx);
    // The hitstop starts at frame 15, before this range.
    let (part, part_png) = run("part", r#"17,"end_frame":20"#, vfx);
    let (_, bare_png) = run("bare", r#"17,"end_frame":18"#, "");
    let triggers = part.get("result").get("vfx_triggers");
    assert_eq!(full.get("result").get("vfx_triggers"), triggers);
    let fired = triggers.as_arr()[0].get("fired_frames").as_arr();
    assert_eq!(fired.len(), 1);
    assert_eq!(
        fired[0].as_f64(),
        15.0,
        "shot-absolute frame of t 0.5 at 30 fps"
    );
    assert_eq!(
        full_png, part_png,
        "frame 18 must not depend on the start frame"
    );
    assert_ne!(
        part_png, bare_png,
        "the particles are on screen at frame 18"
    );
}

#[test]
fn a_dry_run_accepts_5000_particles() {
    let tmp = TempDir::new("thin_x1_count");
    let dir = tmp.path();
    let glb = dir.join("box.glb");
    write_box(&glb);
    let job = shot(
        &glb,
        r#""frame":0"#,
        &dir.join("out.png"),
        r#","vfx_particles":[{"kind":"sparks","pos":[0,1,0],"count":5000}]"#,
    );
    let out = run_cli(
        &["submit", "--standalone", "--json", "--dry-run", "-"],
        Some(&job),
        None,
    );
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(out.status.success(), "dry run failed: {stdout}");
    assert_eq!(parse_result(&stdout).get("status").as_str(), "planned");
}

#[test]
fn t1_before_t0_renders_one_burst_and_is_listed_in_adjusted() {
    let tmp = TempDir::new("thin_x1_t1");
    let dir = tmp.path();
    let glb = dir.join("box.glb");
    write_box(&glb);
    // The baseline rendered t1 < t0 with t1 raised to t0.
    let render = |name: &str, t1: &str| -> (Val, Vec<u8>) {
        let out = dir.join(format!("{name}.png"));
        let particles = format!(
            r#","vfx_particles":[{{"kind":"sparks","pos":[0,1,0.6],"t0":0.2{t1},"count":8,"seed":2}}]"#
        );
        let reply = run_cli_checked(dir, None, &shot(&glb, r#""frame":7"#, &out, &particles));
        (reply, fs::read(&out).unwrap())
    };
    let (early, early_png) = render("early", r#","t1":0.1"#);
    let (_, burst_png) = render("burst", "");
    assert_eq!(early_png, burst_png, "t1 before t0 draws the t1 = t0 burst");
    let rows = early.get("adjusted").as_arr();
    let row = rows
        .iter()
        .find(|a| a.get("field").as_str() == "vfx_particles[0].t1")
        .unwrap_or_else(|| panic!("no adjusted row for t1: {rows:?}"));
    assert_eq!(row.get("got").as_f64(), 0.1, "{row:?}");
    assert_eq!(row.get("used").as_f64(), 0.2, "{row:?}");
    assert_eq!(row.get("why").as_str(), "before_t0");
}

#[test]
fn a_field_the_kind_does_not_read_renders_as_before_and_is_listed() {
    let tmp = TempDir::new("thin_x1_ignored");
    let dir = tmp.path();
    let glb = dir.join("box.glb");
    write_box(&glb);
    let render = |name: &str, extra: &str| -> (Val, Vec<u8>) {
        let out = dir.join(format!("{name}.png"));
        let particles = format!(
            r#","vfx_particles":[{{"kind":"sparks","pos":[0,1,0.6],"count":8,"seed":2{extra}}}]"#
        );
        let reply = run_cli_checked(dir, None, &shot(&glb, r#""frame":3"#, &out, &particles));
        (reply, fs::read(&out).unwrap())
    };
    // only ring and decal sprites read normal
    let (with, with_png) = render("with", r#","normal":[0,0,1]"#);
    let (_, without_png) = render("without", "");
    assert_eq!(with_png, without_png);
    let rows = with.get("adjusted").as_arr();
    let row = rows
        .iter()
        .find(|a| a.get("field").as_str() == "vfx_particles[0].normal")
        .unwrap_or_else(|| panic!("no adjusted row for normal: {rows:?}"));
    assert_eq!(row.get("why").as_str(), "ignored_by_kind");
}

#[test]
fn alpha_keys_set_alpha_over_life() {
    let tmp = TempDir::new("thin_x1_alpha");
    let dir = tmp.path();
    let glb = dir.join("box.glb");
    write_box(&glb);
    // Frame 15 at 30 fps is half way through a 1 s life: default alpha 1 - u = 0.5.
    let render = |name: &str, keys: &str| -> Vec<[u8; 3]> {
        let out = dir.join(format!("{name}.png"));
        let particles = if keys == "none" {
            String::new()
        } else {
            format!(
                r#","vfx_particles":[{{"kind":"embers","pos":[0,1,0.6],"count":40,"life_s":1,
                "speed":0.6,"seed":7{keys}}}]"#
            )
        };
        run_cli_checked(dir, None, &shot(&glb, r#""frame":15"#, &out, &particles));
        decode_stored_png_rgb(&out).2
    };
    let sum = |px: &[[u8; 3]]| -> u64 { px.iter().flatten().map(|&c| u64::from(c)).sum() };
    let none = render("none", "none");
    let fading = render("fading", "");
    let held = render("held", r#","alpha_keys":[[0,1],[1,1]]"#);
    let hidden = render("hidden", r#","alpha_keys":[[0,0],[1,0]]"#);
    assert!(sum(&fading) > sum(&none));
    assert!(
        sum(&hidden) < sum(&fading),
        "alpha 0 over the whole life is darker"
    );
    assert!(
        sum(&held) > sum(&fading),
        "alpha held at 1 is brighter than 1 - u at u = 0.5"
    );
}
