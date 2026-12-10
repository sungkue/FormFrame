//! `motion_6dof` and `flight_6dof` place an actor by one rule:
//! world = translate(offset) * solve(t) * scale, with the actor `rot_deg` as the solve's initial
//! attitude. World-frame inputs (force_world, launch_dir, gravity) stay world axes, and a solve that
//! does not move leaves the actor exactly where the same static actor stands.
mod common;

use common::{
    TempDir, esc_path,
    fixtures::v3,
    glb::{PbrMat, SceneGlbBuilder},
    json::{Val, parse_json},
    run_cli,
};
use std::fs;

/// Dry-run shot (fps 10, frames 0..=20, so frame 20 is t = 2 s) with `actors` (`@GLB` is a box
/// model); returns the `trajectory_out` file, or the error output when the job fails.
fn trajectory(tag: &str, actors: &str) -> Result<Val, String> {
    let tmp = TempDir::new(tag);
    let dir = tmp.path();
    let glb = dir.join("box.glb");
    let mut b = SceneGlbBuilder::new();
    b.add_box(
        [0.0, 0.0, 0.0],
        [0.4, 1.0, 0.4],
        &PbrMat::new("hull", [0.7, 0.7, 0.7], 0.0, 0.5),
    );
    fs::write(&glb, b.build()).unwrap();
    let traj = dir.join("traj.json");
    let job = format!(
        r#"{{"op":"shot","width":16,"height":16,"fps":10,"start_frame":0,"end_frame":20,
        "format":"png_seq","output":"{out}","trajectory_out":"{traj}",
        "camera":{{"pos":[0,5,40],"target":[0,0,0]}},"actors":[{actors}]}}"#,
        out = esc_path(&dir.join("frames")),
        traj = esc_path(&traj),
        actors = actors.replace("@GLB", &esc_path(&glb)),
    );
    let out = run_cli(
        &["submit", "--standalone", "--dry-run", "--json", "-"],
        Some(&job),
        None,
    );
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    if !out.status.success() {
        return Err(stdout);
    }
    Ok(parse_json(&fs::read_to_string(traj).unwrap()))
}

fn pos(t: &Val, label: &str, frame: usize) -> [f64; 3] {
    v3(t.get("frames").as_arr()[frame]
        .get("actors")
        .get(label)
        .get("pos"))
}

fn rot(t: &Val, label: &str, frame: usize) -> [f64; 4] {
    let a = t.get("frames").as_arr()[frame]
        .get("actors")
        .get(label)
        .get("rot_xyzw")
        .as_arr()
        .iter()
        .map(Val::as_f64)
        .collect::<Vec<_>>();
    [a[0], a[1], a[2], a[3]]
}

fn near(a: [f64; 3], b: [f64; 3], tol: f64) -> bool {
    (0..3).all(|i| (a[i] - b[i]).abs() < tol)
}

/// Same rotation (q and -q are one rotation).
fn same_rot(a: [f64; 4], b: [f64; 4]) -> bool {
    (0..4).map(|i| a[i] * b[i]).sum::<f64>().abs() > 1.0 - 1e-9
}

#[test]
fn a_solve_that_does_not_move_keeps_the_static_placement() {
    let place = r#""offset":[1,2,3],"rot_deg":[10,20,30],"scale":[2,2,2]"#;
    let t = trajectory(
        "sixdof_static",
        &format!(
            r#"{{"model":"@GLB","label":"still",{place}}},
            {{"model":"@GLB","label":"motion",{place},"motion_6dof":{{"kind":"free_6dof","duration_s":2}}}},
            {{"model":"@GLB","label":"flight",{place},"flight_6dof":{{"duration_s":2,"dry_mass_kg":1}}}}"#
        ),
    )
    .unwrap();
    for label in ["motion", "flight"] {
        for frame in [0, 20] {
            assert!(
                near(pos(&t, label, frame), pos(&t, "still", frame), 1e-9),
                "{label} frame {frame}: {:?}",
                pos(&t, label, frame)
            );
            assert!(
                same_rot(rot(&t, label, frame), rot(&t, "still", frame)),
                "{label} frame {frame}"
            );
        }
    }
}

#[test]
fn flight_actor_rot_deg_is_the_initial_attitude_and_offset_only_translates() {
    // 10 N on 2 kg for 2 s moves about 10 m along the nose.
    let burn =
        r#""duration_s":2,"dt_s":0.01,"dry_mass_kg":1,"fuel_mass_kg":1,"thrust_n":10,"isp_s":300"#;
    let t = trajectory(
        "sixdof_flight",
        &format!(
            r#"{{"model":"@GLB","label":"still","rot_deg":[0,0,-90]}},
            {{"model":"@GLB","label":"turned","rot_deg":[0,0,-90],"flight_6dof":{{{burn}}}}},
            {{"model":"@GLB","label":"moved","offset":[3,0,0],"flight_6dof":{{{burn},"launch_dir":[1,0,0]}}}},
            {{"model":"@GLB","label":"scaled","scale":[2,2,2],"flight_6dof":{{{burn},"launch_dir":[1,0,0]}}}},
            {{"model":"@GLB","label":"plain","flight_6dof":{{{burn},"launch_dir":[1,0,0]}}}}"#
        ),
    )
    .unwrap();
    assert!(same_rot(rot(&t, "turned", 0), rot(&t, "still", 0)));
    let end = pos(&t, "plain", 20);
    assert!(
        end[0] > 9.0 && near([0.0, end[1], end[2]], [0.0; 3], 1e-6),
        "plain {end:?}"
    );
    // The +Y nose turned by rot_deg Z -90 points +X, so the burn goes there.
    assert!(
        near(pos(&t, "turned", 20), end, 1e-6),
        "turned {:?}",
        pos(&t, "turned", 20)
    );
    assert!(near(
        pos(&t, "moved", 20),
        [end[0] + 3.0, end[1], end[2]],
        1e-6
    ));
    assert!(
        near(pos(&t, "scaled", 20), end, 1e-9),
        "scale must not stretch the path"
    );
}

#[test]
fn motion_world_force_ignores_actor_rotation_and_scale() {
    // force_world 100 N on 100 kg for 2 s: x = 0.5 * 1 * 2^2 = 2 m.
    let m6 = r#""motion_6dof":{"kind":"free_6dof","duration_s":2,"mass":100,"commands":[{"t":0,"force_world":[100,0,0]}]}"#;
    let t = trajectory(
        "sixdof_motion",
        &format!(
            r#"{{"model":"@GLB","label":"plain",{m6}}},
            {{"model":"@GLB","label":"turned","rot_deg":[0,90,0],{m6}}},
            {{"model":"@GLB","label":"scaled","scale":[2,2,2],{m6}}}"#
        ),
    )
    .unwrap();
    for label in ["plain", "turned", "scaled"] {
        assert!(
            near(pos(&t, label, 20), [2.0, 0.0, 0.0], 1e-3),
            "{label}: {:?}",
            pos(&t, label, 20)
        );
    }
}

#[test]
fn the_same_offset_only_translates_both_moving_solves() {
    // Both coast at 2 m/s along -Z for 2 s from the same offset and attitude, the motion one also
    // spinning 90 deg/s about Y: the offset stays a world translation and turns with neither attitude.
    let place = r#""offset":[5,0,0],"rot_deg":[0,90,0]"#;
    let t = trajectory(
        "sixdof_same_offset",
        &format!(
            r#"{{"model":"@GLB","label":"motion",{place},"motion_6dof":{{"duration_s":2,"vel":[0,0,-2],"omega_deg_s":[0,90,0]}}}},
            {{"model":"@GLB","label":"flight",{place},"flight_6dof":{{"duration_s":2,"dry_mass_kg":1,"velocity":[0,0,-2]}}}}"#
        ),
    )
    .unwrap();
    for label in ["motion", "flight"] {
        for (frame, z) in [(0, 0.0), (10, -2.0), (20, -4.0)] {
            assert!(
                near(pos(&t, label, frame), [5.0, 0.0, z], 1e-6),
                "{label} frame {frame}: {:?}",
                pos(&t, label, frame)
            );
        }
    }
}

#[test]
fn conflicting_6dof_placement_is_rejected() {
    let both_rot = trajectory(
        "sixdof_rot_twice",
        r#"{"model":"@GLB","rot_deg":[0,90,0],"motion_6dof":{"duration_s":1,"rot_deg":[0,0,10]}}"#,
    )
    .unwrap_err();
    assert!(
        both_rot.contains("give the initial attitude once"),
        "{both_rot}"
    );
    let both_solves = trajectory(
        "sixdof_two_solves",
        r#"{"model":"@GLB","motion_6dof":{"duration_s":1},"flight_6dof":{"duration_s":1,"dry_mass_kg":1}}"#,
    )
    .unwrap_err();
    assert!(both_solves.contains("not both"), "{both_solves}");
}
