//! `trajectory_out`: per-frame actor roots and camera without rendering (`--dry-run`), with the
//! same numbers a real render writes.
mod common;

use common::{
    TempDir, dist, esc_path,
    fixtures::v3,
    glb::{PbrMat, SceneGlbBuilder},
    json::{Val, parse_json, parse_result},
    run_cli,
};
use std::fs;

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

#[test]
fn dry_run_trajectory_matches_rendered_flight_6dof_state() {
    let tmp = TempDir::new("trajectory_out");
    let dir = tmp.path();
    let glb = dir.join("ship.glb");
    let mut b = SceneGlbBuilder::new();
    b.add_box(
        [0.0, 0.0, 0.0],
        [0.4, 1.2, 0.4],
        &PbrMat::new("hull", [0.7, 0.7, 0.75], 0.8, 0.3),
    );
    fs::write(&glb, b.build()).unwrap();
    let job = |traj: &str| {
        format!(
            r#"{{"op":"shot","width":32,"height":32,"fps":24,"start_frame":0,"end_frame":12,
            "renderer":"cpu","format":"png_seq","output":"{out}","state_out":"{state}",
            "trajectory_out":"{traj}","camera":{{"pos":[0,2,14],"target":[0,1,0]}},
            "actors":[{{"model":"{glb}","label":"ship","flight_6dof":{{"duration_s":1,"dt_s":0.01,
            "dry_mass_kg":1000,"fuel_mass_kg":200,"thrust_n":30000,"isp_s":300,
            "gravity":[0,-9.81,0],"velocity":[3,0,0]}}}}]}}"#,
            out = esc_path(&dir.join("frames")),
            state = esc_path(&dir.join("state.json")),
            traj = esc_path(&dir.join(traj)),
            glb = esc_path(&glb),
        )
    };

    let dry = submit(true, &job("dry.json"));
    let preview = dry.get("preview");
    assert!(preview.get("trajectory_out").as_str().ends_with("dry.json"));
    assert_eq!(preview.get("frames").as_f64(), 13.0);
    assert!(
        !dir.join("frames").exists(),
        "dry run must not render frames"
    );
    assert!(
        !dir.join("state.json").exists(),
        "dry run writes only the trajectory"
    );
    let dry_text = fs::read_to_string(dir.join("dry.json")).unwrap();
    let traj = parse_json(&dry_text);
    let units = traj.get("units");
    assert_eq!(units.get("pos").as_str(), "m");
    assert_eq!(units.get("rot").as_str(), "quat_xyzw");
    assert_eq!(units.get("up").as_str(), "+Y");
    let frames = traj.get("frames").as_arr();
    assert_eq!(frames.len(), 13);
    for (i, f) in frames.iter().enumerate() {
        assert_eq!(f.get("frame").as_f64(), i as f64);
        assert_eq!(
            f.get("actors").get("ship").get("rot_xyzw").as_arr().len(),
            4
        );
        assert_eq!(f.get("camera").get("pos").as_arr().len(), 3);
    }
    let ship = |i: usize| v3(frames[i].get("actors").get("ship").get("pos"));
    assert!(
        ship(0) != ship(12),
        "the 6-DOF ship should move: {:?}",
        ship(0)
    );
    for f in frames {
        let cam = f.get("camera");
        assert_eq!(cam.get("up").as_arr().len(), 3);
        assert!(cam.get("fov_deg").as_f64() > 0.);
        let scale = v3(f.get("actors").get("ship").get("scale"));
        assert!(dist(scale, [1., 1., 1.]) < 1e-9, "scale {scale:?}");
    }
    // the flight solver state: launch velocity, then the burn spends fuel between dry and wet mass
    let flight = |i: usize| frames[i].get("actors").get("ship").get("flight").clone();
    assert_eq!(v3(flight(0).get("vel_mps")), [3., 0., 0.]);
    let mass = |i: usize| flight(i).get("mass_kg").as_f64();
    assert!((mass(0) - 1200.).abs() < 1e-9, "wet mass {}", mass(0));
    assert!(
        mass(12) < mass(6) && mass(6) < mass(0) && mass(12) > 1000.,
        "fuel burn"
    );
    for i in [0, 6, 12] {
        let throttle = flight(i).get("throttle").as_f64();
        assert!((0. ..=1.).contains(&throttle), "throttle {throttle}");
        assert_eq!(flight(i).get("rcs").as_arr().len(), 6);
    }

    let real = submit(false, &job("real.json"));
    assert!(real.get("trajectory_out").as_str().ends_with("real.json"));
    assert_eq!(
        fs::read_to_string(dir.join("real.json")).unwrap(),
        dry_text,
        "the dry trajectory must equal the one written while rendering"
    );
    let state = parse_json(&fs::read_to_string(dir.join("state.json")).unwrap());
    let rendered = state
        .get("actors")
        .as_arr()
        .iter()
        .find(|a| a.get("key").as_str() == "ship")
        .expect("ship in state_out");
    assert_eq!(v3(rendered.get("pos")), ship(12));
    // no target and no bodies: a report row without a verdict, and nothing to warn about
    for out in [preview, &real] {
        let row = &out.get("flight_6dof_report").as_arr()[0];
        assert_eq!(row.get("actor").as_str(), "ship");
        assert_eq!(*row.get("shoot_converged"), Val::Null);
        assert!(out.get("warnings").as_arr_or_empty().is_empty(), "{out:?}");
    }
}

#[test]
fn a_flight_into_a_body_is_reported_and_warned_by_the_dry_run_and_the_run() {
    let tmp = TempDir::new("trajectory_out_impact");
    let dir = tmp.path();
    let glb = dir.join("probe.glb");
    let mut b = SceneGlbBuilder::new();
    b.add_box(
        [0.0, 0.0, 0.0],
        [0.4, 0.4, 0.4],
        &PbrMat::new("hull", [0.7, 0.7, 0.75], 0.8, 0.3),
    );
    fs::write(&glb, b.build()).unwrap();
    // Radial fall from rest at r = 20 m onto a radius-10 body (mu 4000): the surface is crossed at
    // sqrt(r0^3 / (2 mu)) * (sqrt(1/4) + acos(sqrt(1/2))) = 1.285 s. The target point at r = 15 is
    // passed through (hit), but it lies above the surface, so going below it is a crash.
    let job = |traj: &str| {
        format!(
            r#"{{"op":"shot","width":16,"height":16,"fps":10,"start_frame":0,"end_frame":14,
            "renderer":"cpu","format":"png_seq","output":"{out}","trajectory_out":"{traj}",
            "camera":{{"pos":[0,10,80],"target":[0,10,0]}},
            "actors":[{{"model":"{glb}","label":"probe","flight_6dof":{{"duration_s":1.4,"dt_s":0.01,
            "dry_mass_kg":1,"position":[0,20,0],"bodies":[{{"mu":4000,"radius_m":10}}],
            "target":{{"position":[0,15,0]}}}}}}]}}"#,
            out = esc_path(&dir.join("frames")),
            traj = esc_path(&dir.join(traj)),
            glb = esc_path(&glb),
        )
    };
    let dry = submit(true, &job("dry.json"));
    let real = submit(false, &job("real.json"));
    for out in [dry.get("preview"), &real] {
        let row = &out.get("flight_6dof_report").as_arr()[0];
        assert_eq!(row.get("actor").as_str(), "probe");
        assert!(row.get("shoot_converged").as_bool(), "{row:?}");
        assert!(row.get("target_miss_m").as_f64() <= row.get("target_tolerance_m").as_f64());
        let body = &row.get("bodies").as_arr()[0];
        assert!(body.get("min_altitude_m").as_f64() < 0., "{body:?}");
        let impact = body.get("impact_t_s").as_f64();
        assert!((impact - 1.285).abs() < 0.02, "impact at {impact} s");
        let warnings = out.get("warnings").as_arr();
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(
            warnings[0].as_str().starts_with(
                "actor 'probe' flight_6dof: the track goes below the surface of body 0"
            ),
            "{warnings:?}"
        );
    }
    // the dry-run plan lists the preview's warnings with its own, so one list is read before running
    assert_eq!(
        dry.get("warnings").as_arr()[0],
        dry.get("preview").get("warnings").as_arr()[0],
        "{dry:?}"
    );
}
