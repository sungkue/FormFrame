//! 6-DOF reports carry the body's measured orientation: the extremes of its rot_deg angles with
//! their times and the peak angular rate, so a tilt or a spin can be judged from the reply.
mod common;

use common::{
    TempDir,
    fixtures::build_action_gltf,
    json::{Val, parse_json},
    run_cli,
};

fn report(solver: &str, block: &str) -> Val {
    let tmp = TempDir::new(&format!("w4_phys_{solver}"));
    build_action_gltf(tmp.path(), "walk", [0.7, 0.7, 0.7, 1.0], 3.0);
    let job = format!(
        r#"{{"op":"shot","passes":[],"trajectory_out":"t.json","fps":24,"start_frame":0,"end_frame":48,
        "actors":[{{"model":"walk.gltf","{solver}":{block}}}]}}"#
    );
    let out = run_cli(
        &["submit", "--standalone", "--json", "-"],
        Some(&job),
        Some(tmp.path()),
    );
    let reply = parse_json(&String::from_utf8_lossy(&out.stdout));
    assert!(out.status.success(), "{reply:?}");
    reply
        .get("result")
        .get(&format!("{solver}_report"))
        .as_arr()[0]
        .clone()
}

/// (min_deg, min_t_s, max_deg, max_t_s) of one rot_deg axis.
fn axis(att: &Val, name: &str) -> [f64; 4] {
    let row = att
        .get("rows")
        .as_arr()
        .iter()
        .find(|r| r.as_arr()[0].as_str() == name)
        .unwrap_or_else(|| panic!("no {name} row: {att:?}"))
        .as_arr();
    [1, 2, 3, 4].map(|i| row[i].as_f64())
}

#[test]
fn a_free_spin_reports_its_yaw_sweep_and_rate() {
    // 30 deg/s about +Y for 2 s with no torque: rot_deg.y goes 0 -> 60, x and z stay 0.
    let r = report(
        "motion_6dof",
        r#"{"kind":"free_6dof","duration_s":2,"gravity":[0,0,0],"omega_deg_s":[0,30,0]}"#,
    );
    let att = r.get("attitude");
    let y = axis(att, "y");
    assert!(y[0].abs() < 0.05 && y[1] < 0.05, "{att:?}");
    assert!(
        (y[2] - 60.).abs() < 0.1 && (y[3] - 2.).abs() < 0.02,
        "{att:?}"
    );
    for a in ["x", "z"] {
        let v = axis(att, a);
        assert!(v[0].abs() < 0.05 && v[2].abs() < 0.05, "{a}: {att:?}");
    }
    assert!(
        (att.get("peak_rate_deg_s").as_f64() - 30.).abs() < 0.1,
        "{att:?}"
    );
}

#[test]
fn a_horizon_pitch_command_shows_as_a_measured_nose_up_tilt() {
    // +z nose held 10 deg above the horizon from t = 0: the nose-up turn is a negative rot_deg.x
    // (Rx(a) takes +z toward -y), settling near -10 deg; yaw and roll stay 0.
    let r = report(
        "motion_6dof",
        r#"{"kind":"free_6dof","duration_s":4,"gravity":[0,0,0],"mass":500,"forward_axis":"+z",
        "attitude_mode":"horizon","commands":[{"t":0,"pitch_deg":10}]}"#,
    );
    let att = r.get("attitude");
    let x = axis(att, "x");
    assert!(x[0] < -9. && x[0] > -11.5, "{att:?}");
    assert!(x[2].abs() < 0.05, "{att:?}");
    assert!(att.get("peak_rate_deg_s").as_f64() > 1., "{att:?}");
    for a in ["y", "z"] {
        let v = axis(att, a);
        assert!(v[0].abs() < 0.05 && v[2].abs() < 0.05, "{a}: {att:?}");
    }
}

#[test]
fn a_flight_report_carries_the_attitude_too() {
    // rot_deg [0,0,-90] turns the +Y nose onto +X and nothing turns it after: z stays -90.
    let r = report(
        "flight_6dof",
        r#"{"duration_s":2,"dry_mass_kg":1,"fuel_mass_kg":1,"thrust_n":10,"rot_deg":[0,0,-90]}"#,
    );
    let att = r.get("attitude");
    let z = axis(att, "z");
    assert!(
        (z[0] + 90.).abs() < 0.05 && (z[2] + 90.).abs() < 0.05,
        "{att:?}"
    );
    assert!(att.get("peak_rate_deg_s").as_f64() < 0.05, "{att:?}");
}
