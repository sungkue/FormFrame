//! R2-12 frames_report wiring: the default-on report writes every output byte that `frames_report: false`
//! writes, its CPU rows carry pixel slots, a png_seq contact sheet lands beside the folder, and a dry run that
//! asks for the field previews the geometric columns.
mod common;
use common::{
    TempDir,
    glb::{PbrMat, SceneGlbBuilder},
    json::Val,
    run_cli_checked,
};
use std::{fs, path::Path};

/// A 1 m cube standing on y = 0.
fn write_box(dir: &Path) {
    let mut b = SceneGlbBuilder::new();
    b.add_box(
        [0.0, 0.5, 0.0],
        [1.0, 1.0, 1.0],
        &PbrMat::new("grey", [0.6, 0.6, 0.6], 0.0, 0.8),
    );
    fs::write(dir.join("box.glb"), b.build()).unwrap();
}

/// Front view, orthographic, frame height 2 m on a square frame: the cube's 1 m front face is the middle
/// quarter of the frame, uv box [0.25, 0.25, 0.75, 0.75].
fn shot(dir: &Path, fields: &str) -> Val {
    run_cli_checked(
        dir,
        Some(1),
        &format!(
            r#"{{"op": "shot", "actors": [{{"model": "box.glb", "label": "box"}}], "width": 64, "height": 64,
                "camera": {{"pos": [0, 0.5, 5], "target": [0, 0.5, 0], "projection": "ortho", "ortho_scale": 2}},
                {fields}}}"#
        ),
    )
}

fn col(cols: &Val, name: &str) -> usize {
    cols.as_arr()
        .iter()
        .position(|c| c.as_str() == name)
        .unwrap_or_else(|| panic!("no column {name} in {cols:?}"))
}

/// Old request unchanged: a still with the report on (default) writes the same PNG bytes as with it off; the
/// default still has one row and no sheet, `false` has no key.
#[test]
fn still_bytes_equal_with_and_without_report() {
    let tmp = TempDir::new("thin_w3_r2_12_still");
    let dir = tmp.path();
    write_box(dir);
    for renderer in ["cpu", "auto"] {
        let on = shot(
            dir,
            &format!(r#""renderer": "{renderer}", "frame": 3, "output": "{renderer}_on.png""#),
        );
        let off = shot(
            dir,
            &format!(
                r#""renderer": "{renderer}", "frame": 3, "output": "{renderer}_off.png", "frames_report": false"#
            ),
        );
        assert_eq!(
            fs::read(dir.join(format!("{renderer}_on.png"))).unwrap(),
            fs::read(dir.join(format!("{renderer}_off.png"))).unwrap(),
            "{renderer}: the report changed the rendered still"
        );
        let report = on.get("result").get("frames_report");
        let rows: Vec<f64> = report.get("f").as_arr().iter().map(Val::as_f64).collect();
        assert_eq!(rows, [3.0], "{renderer}: {report:?}");
        assert_eq!(on.get("result").get("sheet"), &Val::Null);
        assert!(!dir.join(format!("{renderer}_on.sheet.png")).exists());
        assert_eq!(off.get("result").get("frames_report"), &Val::Null);
    }
}

/// Old request unchanged for an image sequence (both renderers when a GPU exists), and the default writes the
/// contact sheet as `<dir>.sheet.png` beside the folder, never inside it.
#[test]
fn png_seq_bytes_equal_and_sheet_beside_folder() {
    let tmp = TempDir::new("thin_w3_r2_12_seq");
    let dir = tmp.path();
    write_box(dir);
    for renderer in ["cpu", "auto"] {
        let (on_dir, off_dir) = (format!("{renderer}_on"), format!("{renderer}_off"));
        let seq = |out: &str, extra: &str| {
            shot(
                dir,
                &format!(
                    r#""renderer": "{renderer}", "start_frame": 0, "end_frame": 7, "format": "png_seq",
                       "output": "{out}"{extra}"#
                ),
            )
        };
        let on = seq(&on_dir, "");
        let off = seq(&off_dir, r#", "frames_report": false"#);
        for f in 0..8 {
            let name = format!("rgb_{f:04}.png");
            assert_eq!(
                fs::read(dir.join(&on_dir).join(&name)).unwrap(),
                fs::read(dir.join(&off_dir).join(&name)).unwrap(),
                "{renderer}: frame {f} differs with the report on"
            );
        }
        assert_eq!(fs::read_dir(dir.join(&on_dir)).unwrap().count(), 8);
        let sheet = on.get("result").get("sheet").as_str().to_owned();
        assert!(sheet.ends_with(&format!("{on_dir}.sheet.png")), "{sheet}");
        assert!(dir.join(format!("{on_dir}.sheet.png")).is_file());
        let rows: Vec<f64> = on
            .get("result")
            .get("frames_report")
            .get("f")
            .as_arr()
            .iter()
            .map(Val::as_f64)
            .collect();
        assert_eq!((rows[0], rows[rows.len() - 1]), (0.0, 7.0), "{rows:?}");
        assert_eq!(off.get("result").get("frames_report"), &Val::Null);
        assert_eq!(off.get("result").get("sheet"), &Val::Null);
        assert!(!dir.join(format!("{off_dir}.sheet.png")).exists());
    }
}

/// CPU rows measure pixel slots, also through the ssaa 2 downsample: the cube's front face is a quarter of the
/// frame (`cov` 0.25) and every on-screen sample point sees the cube (`vis` 1).
#[test]
fn cpu_rows_carry_actor_coverage() {
    let tmp = TempDir::new("thin_w3_r2_12_cov");
    let dir = tmp.path();
    write_box(dir);
    for ssaa in [1, 2] {
        let v = shot(
            dir,
            &format!(r#""renderer": "cpu", "ssaa": {ssaa}, "frame": 0, "output": "c{ssaa}.png""#),
        );
        let actors = v.get("result").get("frames_report").get("actors");
        let cols = actors.get("cols");
        let row = &actors.get("box").as_arr()[0];
        let at = |name: &str| row.as_arr()[col(cols, name)].as_f64();
        assert!((at("cov") - 0.25).abs() < 0.03, "ssaa {ssaa}: {actors:?}");
        assert!(at("vis") > 0.9, "ssaa {ssaa}: {actors:?}");
        for (name, want) in [("x0", 0.25), ("y0", 0.25), ("x1", 0.75), ("y1", 0.75)] {
            assert!(
                (at(name) - want).abs() < 0.02,
                "ssaa {ssaa} {name}: {actors:?}"
            );
        }
    }
}

/// A dry run that names `frames_report` evaluates without rendering and previews the geometric columns only;
/// without the field (and without trajectory_out) it stays plan-only. Needs the R2-08 server dry-run gate.
#[test]
fn dry_run_previews_geometric_columns() {
    let tmp = TempDir::new("thin_w3_r2_12_dry");
    let dir = tmp.path();
    write_box(dir);
    let planned = shot(
        dir,
        r#""dry_run": true, "start_frame": 0, "end_frame": 23, "output": "d.mp4", "frames_report": {}"#,
    );
    let preview = planned.get("result").get("preview");
    let cols = preview.get("frames_report").get("actors").get("cols");
    col(cols, "x0");
    assert!(
        cols.as_arr().iter().all(|c| c.as_str() != "cov"),
        "{preview:?}"
    );
    assert!(!dir.join("d.mp4").exists());
    let plain = shot(
        dir,
        r#""dry_run": true, "start_frame": 0, "end_frame": 23, "output": "d.mp4""#,
    );
    assert_eq!(plain.get("result").get("preview"), &Val::Null);
}
