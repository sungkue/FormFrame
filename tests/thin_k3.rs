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
fn a_yaw_rate_over_yaw_rate_max_is_counted_in_guards() {
    let tmp = walker("k3_yaw");
    // The hips turn 90 deg about Y over 24 frames (0.8 s): about 2 rad/s, peak about 3 rad/s.
    let turn = r#","deltas":[{"bone":"hips","rot_deg":[0,90,0],"from_frame":6,"to_frame":90,"ease_in_f":24}]"#;
    let cloth = |yaw: &str| {
        format!(
            r#"{{"cloth_sway":{{"material":"HeroMat","forearm_l":"hips","hand_l":"hand.R",
            "forearm_r":"hips","hand_r":"hand.R"{yaw}}}}}"#
        )
    };
    let steps = |b: &Val| b.get("guards").get("yaw_rate_capped_steps").as_f64();
    let default = bake(tmp.path(), "default", turn, &cloth("")).unwrap();
    assert_eq!(steps(&default), 0.0, "{default:?}");
    let slow = bake(tmp.path(), "slow", turn, &cloth(r#","YawRateMax":1"#)).unwrap();
    assert!(steps(&slow) > 0.0, "{slow:?}");
    // past the old 100 rad/s cap: the 3 rad/s turn is never held
    let fast = bake(tmp.path(), "fast", turn, &cloth(r#","YawRateMax":200"#)).unwrap();
    assert_eq!(steps(&fast), 0.0, "{fast:?}");
}

#[test]
fn cloth_past_f64_range_restarts_at_rest_and_is_counted() {
    let tmp = walker("k3_cloth_hz");
    let cloth = |extra: &str| {
        format!(
            r#"{{"cloth_sway":{{"material":"HeroMat","forearm_l":"hips","hand_l":"hand.R",
            "forearm_r":"hips","hand_r":"hand.R"{extra}}}}}"#
        )
    };
    let steps = |b: &Val| b.get("guards").get("cloth_nonfinite_steps").as_f64();
    let calm = bake(tmp.path(), "calm", "", &cloth("")).unwrap();
    assert_eq!(steps(&calm), 0.0, "{calm:?}");
    // (2 pi Hz)^2 overflows f64 past about 1.9e153 Hz, so every driven step is non-finite
    let wild = bake(
        tmp.path(),
        "wild",
        "",
        &cloth(r#","SkirtHz":1e200,"SleeveHz":1e200,"TwistHz":1e200"#),
    )
    .unwrap();
    assert!(steps(&wild) > 0.0, "{wild:?}");
    // a huge displacement cap is only a cap: it runs
    bake(tmp.path(), "loose", "", &cloth(r#","SkirtMax":1e160"#)).unwrap();
    // a belt hang whose square overflows f64 cannot give finite vertices: refused by name
    let e = bake(tmp.path(), "huge", "", &cloth(r#","BeltAboveHips":1e160"#)).unwrap_err();
    assert!(e.contains("BeltAboveHips) below 1e153 m"), "{e}");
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
