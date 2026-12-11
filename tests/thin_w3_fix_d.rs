//! Fix D through the release binary: a light plate thrown past its reach, its dry run, the throw's
//! release direction and the facing rows of a staged pair. Expected values come from the requirements
//! (finite flight, same row planned and run, hand leaving along the launch, measured facing), never
//! from a previous run.
mod common;
use common::{
    TempDir,
    glb::{PbrMat, SceneGlbBuilder},
    json::{Val, parse_json},
    run_cli, run_cli_checked,
};
use std::{collections::HashMap, fs, path::Path};

const A: &str = r#"{"label":"A","model":"human.glb"}"#;

fn append_box(
    verts: &mut Vec<[f32; 3]>,
    tris: &mut Vec<[u16; 3]>,
    lo: [f32; 3],
    hi: [f32; 3],
    segs: usize,
) {
    let ([x0, y0, z0], [x1, y1, z1]) = (lo, hi);
    let base = verts.len() as u16;
    for k in 0..=segs {
        let y = y0 + (y1 - y0) * (k as f32 / segs as f32);
        verts.extend_from_slice(&[[x0, y, z0], [x1, y, z0], [x1, y, z1], [x0, y, z1]]);
    }
    tris.push([base, base + 1, base + 2]);
    tris.push([base, base + 2, base + 3]);
    for k in 0..segs {
        let r0 = base + (k * 4) as u16;
        for e in 0..4u16 {
            let n = (e + 1) % 4;
            tris.push([r0 + e, r0 + 4 + e, r0 + 4 + n]);
            tris.push([r0 + e, r0 + 4 + n, r0 + n]);
        }
    }
    let top = base + (segs * 4) as u16;
    tris.push([top, top + 2, top + 1]);
    tris.push([top, top + 3, top + 2]);
}

/// `human.glb`: box humanoid 1.78 m facing +Z (torso, head, T-pose arms, legs), auto-rigged.
fn scene(name: &str) -> TempDir {
    let t = TempDir::new(name);
    let dir = t.path();
    let boxes: [([f32; 3], [f32; 3], usize); 6] = [
        ([-0.18, 0.80, -0.09], [0.18, 1.52, 0.09], 8),
        ([-0.09, 1.52, -0.08], [0.09, 1.78, 0.08], 3),
        ([0.18, 1.34, -0.05], [0.66, 1.48, 0.05], 2),
        ([-0.66, 1.34, -0.05], [-0.18, 1.48, 0.05], 2),
        ([0.04, 0.00, -0.07], [0.16, 0.82, 0.07], 12),
        ([-0.16, 0.00, -0.07], [-0.04, 0.82, 0.07], 12),
    ];
    let (mut verts, mut tris) = (vec![], vec![]);
    for (lo, hi, segs) in boxes {
        append_box(&mut verts, &mut tris, lo, hi, segs);
    }
    let mut bin = Vec::new();
    let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
    for v in &verts {
        for k in 0..3 {
            bin.extend_from_slice(&v[k].to_le_bytes());
            lo[k] = lo[k].min(v[k]);
            hi[k] = hi[k].max(v[k]);
        }
    }
    let pos_len = bin.len();
    for i in tris.iter().flatten() {
        bin.extend_from_slice(&i.to_le_bytes());
    }
    let idx_len = bin.len() - pos_len;
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    fs::write(dir.join("human.bin"), &bin).unwrap();
    let gltf = format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],"nodes":[{{"name":"Body","mesh":0}}],
        "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}},"indices":1}}]}}],
        "buffers":[{{"byteLength":{},"uri":"human.bin"}}],
        "bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":{pos_len}}},{{"buffer":0,"byteOffset":{pos_len},"byteLength":{idx_len}}}],
        "accessors":[{{"bufferView":0,"componentType":5126,"count":{},"type":"VEC3","min":{lo:?},"max":{hi:?}}},
        {{"bufferView":1,"componentType":5123,"count":{},"type":"SCALAR"}}]}}"#,
        bin.len(),
        verts.len(),
        tris.len() * 3
    );
    fs::write(dir.join("human.gltf"), gltf).unwrap();
    run_cli_checked(
        dir,
        Some(1),
        r#"{"op":"rig","model":"human.gltf","output":"human.glb","skeleton":"humanoid","voxel_res":40}"#,
    );
    t
}

/// `<name>.glb`: one static box of `size` m standing on y = 0.
fn block(dir: &Path, name: &str, size: [f32; 3]) {
    let mut b = SceneGlbBuilder::new();
    b.add_box(
        [0., size[1] / 2., 0.],
        size,
        &PbrMat::new(name, [0.6, 0.6, 0.6], 0., 0.5),
    );
    fs::write(dir.join(format!("{name}.glb")), b.build()).unwrap();
}

/// Tracks-only shot (no pixels) of 3 s at 24 fps; `fields` are extra top-level fields.
fn job(out: &str, actors: &[&str], fields: &str) -> String {
    format!(
        r#"{{"op":"shot","renderer":"cpu","width":128,"height":72,"fps":24,"start_frame":0,"end_frame":72,
          "passes":[],"camera_out":"{out}.cam.json","trajectory_out":"{out}.traj.json","actors":[{}]{fields}}}"#,
        actors.join(",")
    )
}

/// Rows of a {cols, rows} table, each as column -> cell.
fn rows(t: &Val) -> Vec<HashMap<String, Val>> {
    let cols = t.get("cols").as_arr();
    let row = |r: &Val| {
        cols.iter()
            .map(|c| c.as_str().to_owned())
            .zip(r.as_arr().iter().cloned())
            .collect()
    };
    t.get("rows").as_arr_or_empty().iter().map(row).collect()
}

fn out_of_reach(v: &Val) -> Option<Val> {
    v.get("adjusted")
        .as_arr_or_empty()
        .iter()
        .find(|r| {
            r.get("field").as_str() == "script.0.to"
                && r.get("why").as_str() == "target_not_reached"
        })
        .cloned()
}

/// A 0.2 x 0.01 x 0.12 m plate (1.9 g at 80 g/m²) thrown at B 9 m away.
fn plate_throw(dir: &Path, out: &str, extra: &str) -> String {
    block(dir, "charm", [0.2, 0.01, 0.12]);
    let b = r#"{"label":"B","model":"human.glb","offset":[0,0,9],"rot_deg":[0,180,0]}"#;
    let charm = r#"{"label":"charm","model":"charm.glb","offset":[0.4,1,0]}"#;
    job(
        out,
        &[A, b, charm],
        &format!(
            r#","script":[{{"who":"A","do":"throw","prop":"charm","to":"B","at":0.5}}]{extra}"#
        ),
    )
}

#[test]
fn a_light_plate_past_its_reach_flies_and_reports_the_miss() {
    let dir = scene("fixd_plate");
    let v = run_cli_checked(dir.path(), Some(1), &plate_throw(dir.path(), "plate", ""));
    let t = &rows(v.get("result").get("acting").get("throws"))[0];
    let (miss, launch) = (t["miss_m"].as_f64(), t["launch_mps"].as_f64());
    assert!(
        miss.is_finite() && miss > 1.,
        "a 1.9 g plate cannot carry 9 m: miss {miss}"
    );
    assert!(launch.is_finite(), "{t:?}");
    // the row holds what was reached: the closest approach and the launch speed used
    let row = out_of_reach(&v).expect("target_not_reached row");
    assert_eq!(row.get("got").as_str(), "B");
    assert!(
        (row.get("used").get("miss_m").as_f64() - miss).abs() <= 0.01,
        "{row:?}"
    );
    assert!(
        (row.get("used").get("launch_mps").as_f64() - launch).abs() <= 0.01,
        "{row:?}"
    );
}

#[test]
fn the_dry_run_carries_the_runs_out_of_reach_row() {
    let dir = scene("fixd_dry");
    // no trajectory_out: the dry run only plans (it does not simulate the shot)
    let job = plate_throw(dir.path(), "dry", r#","dry_run":true"#)
        .replace(r#""trajectory_out":"dry.traj.json","#, "");
    let out = run_cli(
        &["submit", "--standalone", "--json", "-"],
        Some(&job),
        Some(dir.path()),
    );
    let v = parse_json(&String::from_utf8_lossy(&out.stdout));
    assert_eq!(v.get("result").get("status").as_str(), "planned", "{v:?}");
    assert!(out_of_reach(&v).is_some(), "{v:?}");
}

#[test]
fn a_throw_leaves_the_hand_along_the_launch() {
    let dir = scene("fixd_dir");
    block(dir.path(), "charm", [0.06, 0.06, 0.06]);
    let b = r#"{"label":"B","model":"human.glb","offset":[0,0,4],"rot_deg":[0,180,0]}"#;
    let charm = r#"{"label":"charm","model":"charm.glb","offset":[0.4,1,0]}"#;
    // vacuum and under drag: the swing delivers the launch the prop is aimed with
    for (out, aero) in [("dir", r#","aero":false"#), ("dir_aero", "")] {
        let script = format!(
            r#","script":[{{"who":"A","do":"throw","prop":"charm","to":"B"{aero},"at":0.5}}]"#
        );
        let v = run_cli_checked(dir.path(), Some(1), &job(out, &[A, b, charm], &script));
        let t = &rows(v.get("result").get("acting").get("throws"))[0];
        // A faces B: the hand's release velocity points along the aimed launch at its speed (the
        // swing is sampled per frame, so the hand's speed over the release frame falls a little short)
        let (hand, launch, err) = (
            t["hand_mps"].as_f64(),
            t["launch_mps"].as_f64(),
            t["dir_err_deg"].as_f64(),
        );
        assert!(err <= 15., "{out}: release {err} deg off the launch: {t:?}");
        assert!(
            t["face_err_deg"].as_f64() <= 15.,
            "{out}: A faces B at the release: {t:?}"
        );
        assert!(
            (hand / launch - 1.).abs() <= 0.3,
            "{out}: hand {hand} m/s for a {launch} m/s launch"
        );
        assert_eq!(t["with"].as_str(), "B", "{out}: {t:?}");
    }
}

#[test]
fn both_actors_of_a_staged_pair_get_a_measured_facing_row() {
    let dir = scene("fixd_stage");
    let b = r#"{"label":"B","model":"human.glb","stage":{"from":"A","dist":"social","bearing_deg":90}}"#;
    let v = run_cli_checked(
        dir.path(),
        Some(1),
        &job("stage", &[A, b], r#","script":[{"who":"A","say":"Hi"}]"#),
    );
    let stage = rows(v.get("result").get("acting").get("stage"));
    let who = |w: &str| {
        stage
            .iter()
            .find(|r| r["who"].as_str() == w)
            .unwrap_or_else(|| panic!("{stage:?}"))
    };
    // B was staged to A's side facing A; A keeps its own yaw, so it faces 90 deg away from B
    assert!(who("B")["face_err_deg"].as_f64() <= 1., "{stage:?}");
    assert_eq!(who("B")["staged_from"].as_str(), "A");
    // no heading was asked in degrees
    assert_eq!(who("B")["heading_err_deg"], Val::Null, "{stage:?}");
    let a = who("A");
    assert!((a["face_err_deg"].as_f64() - 90.).abs() <= 1., "{stage:?}");
    assert_eq!(
        (a["partner"].as_str(), a["staged_from"].clone()),
        ("B", Val::Null)
    );
    assert!((a["dist_m"].as_f64() - 2.4).abs() <= 0.02, "{stage:?}");
}
