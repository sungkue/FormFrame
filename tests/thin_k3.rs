//! Physics and 6-DOF limits: spring parameters past the old caps run and stay finite, clamps the
//! bake applies are counted in `guards`, and 6-DOF values are used as given or rejected by name.
mod common;

use common::{
    TempDir, esc_path,
    fixtures::{build_action_gltf, v3},
    glb::{PbrMat, SceneGlbBuilder},
    json::{Val, parse_json},
    run_cli,
};
use std::{fs, path::Path};

fn submit(dir: &Path, job: &str) -> Result<Val, String> {
    let out = run_cli(
        &["submit", "--standalone", "--json", "-"],
        Some(job),
        Some(dir),
    );
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    if out.status.success() {
        Ok(parse_json(&stdout))
    } else {
        Err(stdout)
    }
}

/// `build_action_gltf` model `walk` (bones hips > ankle.L, hand.R; material HeroMat), 3 s clip.
fn walker(tag: &str) -> TempDir {
    let tmp = TempDir::new(tag);
    build_action_gltf(tmp.path(), "walk", [0.7, 0.7, 0.7, 1.0], 3.0);
    tmp
}

fn bake(dir: &Path, out: &str, extra: &str, physics: &str) -> Result<Val, String> {
    submit(
        dir,
        &format!(
            r#"{{"op":"clip-edit","model":"walk.gltf","source_clip":"Action","clip":"Baked",
            "output":"{out}.glb"{extra},"bake_physics":{physics}}}"#
        ),
    )
    .map(|v| v.get("result").get("physics_baked").clone())
}

#[test]
fn springs_past_the_old_caps_bake_finite() {
    let tmp = walker("k3_stiff");
    // Hz 15, Zeta 2, Inertia 10 and Drag 5 were the caps; the implicit step stays finite past them.
    let baked = bake(
        tmp.path(),
        "stiff",
        "",
        r#"{"spring_chains":[
            {"Bones":["hand.R"],"Hz":200,"Zeta":3,"Inertia":12,"Drag":6,"WindDrag":6},
            {"Bones":["ankle.L"],"Hz":60,"WindMode":"relative_air","WindDrag":0.05}],
            "wind":[0,0,-3]}"#,
    )
    .unwrap();
    assert!(baked.get("stable").as_bool(), "{baked:?}");
    assert_eq!(baked.get("spring_bones").as_f64(), 2.0);
    assert!(baked.get("ticks_120hz").as_f64() > 300.0, "{baked:?}");
    assert!(baked.get("posed_bone_frames").as_f64() > 0.0, "{baked:?}");
    let guards = baked.get("guards");
    assert_eq!(
        guards.get("nonfinite_bone_frames").as_f64(),
        0.0,
        "{baked:?}"
    );
    // relative_air reads one coefficient for wind and motion, so the body-motion one is refused
    let e = bake(
        tmp.path(),
        "refused",
        "",
        r#"{"spring_chains":[{"Bones":["hand.R"],"WindMode":"relative_air","Drag":0.04}]}"#,
    )
    .unwrap_err();
    assert!(
        e.contains("WindMode relative_air does not read Drag"),
        "{e}"
    );
}

#[test]
fn cloth_rejects_obsolete_spring_controls_before_starting_nedo() {
    let tmp = walker("k3_cloth_legacy");
    for key in ["SkirtHz", "SleeveSag", "TwistMax", "YawRateMax"] {
        let physics = format!(r#"{{"cloth_sway":{{"material":"HeroMat","{key}":1}}}}"#);
        let e = bake(tmp.path(), key, "", &physics).unwrap_err();
        assert!(e.contains(key), "{e}");
        assert!(!tmp.path().join(format!("{key}.glb")).exists());
    }
}

#[test]
fn nedo_validates_inputs_before_starting_the_solver() {
    let tmp = walker("k3_cloth_inputs");
    for (options, needle) in [
        (r#""gravity":-1"#, "gravity"),
        (r#""WindMode":"relative_air","SkirtDrag":0.04"#, "SkirtDrag"),
        (r#""forearm_l":"missing_arm""#, "missing_arm"),
    ] {
        let physics = format!(r#"{{"cloth_sway":{{"material":"HeroMat",{options}}}}}"#);
        let e = bake(tmp.path(), "invalid", "", &physics).unwrap_err();
        assert!(e.contains(needle), "{e}");
    }
}

#[test]
#[ignore = "requires the NeDO runtime"]
fn nedo_bakes_motion_to_explicit_secondary_bones() {
    let tmp = walker("k3_nedo");
    let baked = bake(
        tmp.path(),
        "garment",
        "",
        r#"{"cloth_sway":{"material":"HeroMat","gravity":9.81,"WindMode":"relative_air"},
            "skirt_bones":["ankle.L"],"wind":[2,0,0]}"#,
    )
    .unwrap();
    assert_eq!(baked.get("cloth_backend").as_str(), "nedo");
    assert_eq!(baked.get("cloth_bones").as_f64(), 1.0);
    assert!(baked.get("posed_bone_frames").as_f64() > 0.0, "{baked:?}");
    let guards = baked.get("guards").as_obj();
    assert!(guards.contains_key("cloth_clamped_bone_frames"));
    assert!(!guards.contains_key("yaw_rate_capped_steps"));
    assert!(!guards.contains_key("cloth_nonfinite_steps"));
    assert!(tmp.path().join("garment.glb").is_file());
}

/// Dry-run shot (fps 10, frames 0..=20) with `actors` (`@GLB` is a box); the trajectory file, or
/// the error output.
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
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    Ok(parse_json(&fs::read_to_string(traj).unwrap()))
}

fn end_pos(t: &Val, label: &str) -> [f64; 3] {
    v3(t.get("frames").as_arr()[20]
        .get("actors")
        .get(label)
        .get("pos"))
}

#[test]
fn six_dof_values_are_used_as_given_or_rejected_by_name() {
    // throttle was clamped to 2: 4 now pushes twice as hard, so the coast from rest goes twice as far
    let push = |label: &str, throttle: f64| {
        format!(
            r#"{{"model":"@GLB","label":"{label}","motion_6dof":{{"duration_s":2,"mass":100,
            "commands":[{{"t":0,"throttle":{throttle}}}]}}}}"#
        )
    };
    let t = trajectory(
        "k3_throttle",
        &format!("{},{}", push("two", 2.0), push("four", 4.0)),
    )
    .unwrap();
    let (two, four) = (end_pos(&t, "two"), end_pos(&t, "four"));
    assert!(two[2] < -1.0, "two {two:?}");
    assert!(
        (four[2] / two[2] - 2.0).abs() < 1e-6,
        "two {two:?} four {four:?}"
    );
    // a thrust past f64 range is refused by name instead of writing a NaN track
    let e = trajectory(
        "k3_inf_thrust",
        r#"{"model":"@GLB","motion_6dof":{"duration_s":2,"mass":100,"commands":[{"t":0,"throttle":1e308}]}}"#,
    )
    .unwrap_err();
    assert!(
        e.contains("6dof trajectory became non-finite at t = "),
        "{e}"
    );

    // eccentricity was clamped to 0.95: an open orbit runs with mu given ...
    let open = r#"{"model":"@GLB","label":"comet","motion_6dof":{"kind":"orbital","duration_s":2,
        "mu":40000,"orbit_radius":20,"body_radius":5,"eccentricity":1.5}}"#;
    trajectory("k3_open_orbit", open).unwrap();
    // ... and has no period-derived mu, which needs a closed orbit
    let e = trajectory(
        "k3_period_orbit",
        r#"{"model":"@GLB","motion_6dof":{"kind":"orbital","duration_s":2,"eccentricity":1.5}}"#,
    )
    .unwrap_err();
    assert!(
        e.contains("eccentricity must be >= 0 and < 1 when mu comes from orbit_period_s"),
        "{e}"
    );
}
