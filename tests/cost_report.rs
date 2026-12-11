//! `cost`: a dry run counts the heavy work its job fields fix, a run reports the same counts plus
//! the measured `sim_s`, and heavy work comes with the ratio each halved field buys.
mod common;

use common::{
    TempDir, esc_path,
    glb::{PbrMat, SceneGlbBuilder},
    json::{Val, parse_result},
    run_cli,
};
use std::{fs, path::Path};

fn submit(dry: bool, job: &str) -> Val {
    let mut args = vec!["submit", "--standalone", "--json"];
    if dry {
        args.push("--dry-run");
    }
    args.push("-");
    let out = run_cli(&args, Some(job), None);
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        out.status.success(),
        "formframe failed:\nstdout: {stdout}\nstderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    parse_result(&stdout)
}

fn write_box(path: &Path) {
    let mut b = SceneGlbBuilder::new();
    b.add_box(
        [0.0, 0.5, 0.0],
        [0.6, 1.0, 0.6],
        &PbrMat::new("body", [0.7, 0.7, 0.7], 0.0, 0.5),
    );
    fs::write(path, b.build()).unwrap();
}

#[test]
fn dry_run_and_run_report_the_same_fluid_counts() {
    let tmp = TempDir::new("cost_fluid");
    let dir = tmp.path();
    let glb = dir.join("box.glb");
    write_box(&glb);
    let job = format!(
        r#"{{"op":"shot","model":"{glb}","renderer":"cpu","width":16,"height":16,"fps":24,
        "start_frame":0,"end_frame":3,"format":"png_seq","output":"{out}",
        "camera":{{"pos":[0,2,6],"target":[0,0.5,0]}},
        "vfx_fluid_2d":[{{"vel_n":16,"gas_n":32,"jacobi":2,"substeps":2,"rows":8,"size_m":4,
          "vents":[{{"from":[-0.5,0.05,0],"to":[0.5,0.05,0]}}]}}]}}"#,
        glb = esc_path(&glb),
        out = esc_path(&dir.join("frames")),
    );

    let dry = submit(true, &job);
    assert_eq!(dry.get("status").as_str(), "planned");
    let fluid = dry.get("cost").get("fluid_2d");
    // 4 frames: one grid step on the first, `substeps` (2) on each later one
    assert_eq!(fluid.get("steps").as_f64(), 7.0);
    assert_eq!(fluid.get("vel_cells").as_f64(), 16.0 * 16.0);
    assert_eq!(fluid.get("gas_cells").as_f64(), 32.0 * 32.0);
    assert_eq!(fluid.get("vents").as_f64(), 1.0);
    // each step: every velocity cell jacobi + 2 times, every gas cell once
    assert_eq!(fluid.get("work").as_f64(), 7.0 * (256.0 * 4.0 + 1024.0));
    assert_eq!(fluid.get("unit").as_str(), "cell_updates");
    assert_eq!(
        fluid.get("halve").get("substeps").as_f64(),
        0.571,
        "(1 + 3) / 7 steps"
    );
    assert_eq!(*fluid.get("sim_s"), Val::Null, "a dry run measures nothing");
    let render = dry.get("cost").get("render");
    assert_eq!(render.get("pixels").as_f64(), 256.0);
    assert_eq!(render.get("work").as_f64(), 256.0 * 4.0);
    assert_eq!(*dry.get("warnings"), Val::Null, "small work does not warn");
    assert!(!dir.join("frames").exists(), "a dry run renders nothing");

    let run = submit(false, &job);
    let measured = run.get("cost").get("fluid_2d");
    for k in [
        "steps",
        "vel_cells",
        "gas_cells",
        "vents",
        "frames",
        "work",
        "unit",
        "halve",
    ] {
        assert_eq!(
            measured.get(k),
            fluid.get(k),
            "run and dry run differ on {k}"
        );
    }
    assert!(measured.get("sim_s").as_f64() >= 0.0);
    assert_eq!(
        run.get("cost").get("render").get("work"),
        render.get("work")
    );
}

#[test]
fn heavy_dry_runs_name_the_field_to_halve() {
    let tmp = TempDir::new("cost_heavy");
    let dir = tmp.path();
    let glb = dir.join("box.glb");
    write_box(&glb);
    // 3840x2160 over 600 frames is far past 10x a default 512x512, 300-frame shot
    let shot = submit(
        true,
        &format!(
            r#"{{"op":"shot","model":"{}","width":3840,"height":2160,"start_frame":0,
            "end_frame":599,"output":"{}"}}"#,
            esc_path(&glb),
            esc_path(&dir.join("big.mp4")),
        ),
    );
    let render = shot.get("cost").get("render");
    assert_eq!(render.get("work").as_f64(), 3840.0 * 2160.0 * 600.0);
    assert_eq!(render.get("frames").as_f64(), 600.0);
    let warnings = shot.get("warnings").as_arr();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    let w = warnings[0].as_str();
    assert!(w.starts_with("render needs"), "{w}");
    assert!(w.contains("width x0.5") && w.contains("frames x0.5"), "{w}");

    // every bake input is a job field: rays per texel = 2 cage projections + ao + 16 cavity
    let bake = submit(
        true,
        &format!(
            r#"{{"op":"bake-maps","high":"{glb}","low":"{glb}","output":"{}","size":256,
            "ao_samples":8,"maps":["normal","ao","cavity"]}}"#,
            esc_path(&dir.join("baked.glb")),
            glb = esc_path(&glb),
        ),
    );
    let cost = bake.get("cost").get("bake_maps");
    assert_eq!(cost.get("texels").as_f64(), 65536.0);
    assert_eq!(cost.get("rays_per_texel").as_f64(), 26.0);
    assert_eq!(cost.get("work").as_f64(), 65536.0 * 26.0);
    assert_eq!(cost.get("halve").get("size").as_f64(), 0.25);
    assert_eq!(
        cost.get("halve").get("ao_samples").as_f64(),
        0.846,
        "(26 - 4) / 26"
    );
    assert!(!dir.join("baked.glb").exists());
}
