mod common;

use common::{TempDir, run_cli};
use formframe::json::*;
use std::fs;

fn submit(dir: &TempDir, input: &str) -> J {
    let o = run_cli(
        &["submit", "--standalone", "--json", "-"],
        Some(input),
        Some(dir.path()),
    );
    assert!(
        o.status.success(),
        "{} {}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    parse(&o.stdout).unwrap()["result"].clone()
}

fn cube(label: &str) -> TempDir {
    let dir = TempDir::new(label);
    submit(
        &dir,
        r#"{"op":"make-model","parts":{"cube":{"mat":"steel","box":{"size":[1,1,1]}}},"output":"cube.glb"}"#,
    );
    dir
}

#[test]
fn physical_defaults_reach_render_and_preserve_explicit_rules() {
    let dir = cube("physical_render");
    let rgb = |name: &str, rules: &str| {
        let job = format!(
            r#"{{"op":"shot","renderer":"cpu","model":"cube.glb","clip":"@rest","width":96,"height":54,"floor":false,"frame":0,"camera":{{"pos":[1.6,1.3,2.5],"target":[0,0,0]}},"output":"{name}.png",{rules}}}"#
        );
        submit(&dir, &job);
        common::png::decode_stored_png_rgb(&dir.path().join(format!("{name}.png"))).2
    };
    let wood = rgb("wood", r#""physical_material":"wood""#);
    let glass = rgb("glass", r#""physical_material":"glass""#);
    assert_ne!(wood, glass);
    assert_eq!(
        wood,
        rgb(
            "manual",
            r#""material_overrides":[{"actor":0,"match":"*","preset":"warm_wood"}]"#
        )
    );
    let modified = rgb(
        "modified",
        r#""physical_material":"wood","material_overrides":[{"match":"*","color":[0.9,0.01,0.01]}]"#,
    );
    assert_ne!(modified, wood);
    assert_eq!(
        modified,
        rgb(
            "manual_color",
            r#""material_overrides":[{"actor":0,"match":"*","preset":"warm_wood","color":[0.9,0.01,0.01]}]"#
        )
    );
}

#[test]
fn final_replaces_only_requested_tracks_and_restores_them_on_failure() {
    let dir = cube("replace_tracks");
    let wd = dir.path();
    let job = r#"{"op":"shot","renderer":"cpu","actors":[{"model":"cube.glb","offset":[0,2,0]}],
        "passes":[],"trajectory_out":"poses.json","events_out":"hits.json","end_frame":30,
        "direct":{"physics":{"restitution":0}}}"#;
    let paths = [wd.join("poses.json"), wd.join("hits.json")];
    for p in &paths {
        fs::write(p, "old").unwrap();
    }
    let run = |input: &str, flags: &[&str]| {
        let mut args = vec!["submit", "--standalone", "--json", "-"];
        args.extend_from_slice(flags);
        run_cli(&args, Some(input), Some(wd))
    };
    let refused = run(job, &[]);
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stdout).contains("--override trajectory_out="));
    assert!(!run(job, &["--dry-run", "--final"]).status.success());
    assert!(
        !run(&job.replace("cube.glb", "missing.glb"), &["--final"])
            .status
            .success()
    );
    for p in &paths {
        assert_eq!(fs::read(p).unwrap(), b"old");
    }
    let out = run(job, &["--final"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    for p in &paths {
        parse(&fs::read(p).unwrap()).unwrap();
    }
    assert_eq!(fs::read_dir(wd).unwrap().count(), 3);
}

#[test]
fn repeated_actor_models_are_loaded_once_per_shot() {
    let dir = cube("physical_shared_model");
    let job = parse(
        br#"{"op":"shot","renderer":"cpu","actors":[{"label":"A","model":"cube.glb","clip":"@rest","offset":[0,2,0]},{"label":"B","model":"cube.glb","clip":"@rest","offset":[3,2,0]}],"passes":[],"fps":12,"end_frame":24,"applied":true,"framing_qa":true,"direct":{"physics":{"restitution":false}}}"#,
    )
    .unwrap();
    let calls = std::cell::Cell::new(0);
    for shot in 1..=2 {
        let result = formframe::shot::execute(&job, |path| {
            calls.set(calls.get() + 1);
            Ok(std::sync::Arc::new(formframe::Model::load(
                &dir.path().join(path),
            )?))
        })
        .unwrap();
        assert_eq!(calls.get(), shot);
        assert_eq!(result["applied"]["physics"]["contacts"], num(2));
    }
}

#[test]
fn material_inheritance_mass_and_impact_surface_match() {
    let dir = cube("physical_defaults");
    let result = submit(
        &dir,
        r#"{"op":"shot","renderer":"cpu","physical_material":"glass","actors":[{"label":"A","model":"cube.glb","clip":"@rest","offset":[0,2,0]},{"label":"B","model":"cube.glb","clip":"@rest","offset":[3,2,0],"physical_material":"wood"}],"passes":[],"fps":12,"end_frame":24,"applied":true,"events_out":"hits.json","direct":{"physics":{"gravity":true,"restitution":false,"friction":true}}}"#,
    );
    let p = &result["applied"]["physics"];
    assert_eq!(p["method"], st("aabb"));
    assert_eq!(p["gravity"], nums([0., -9.81, 0.]));
    assert_eq!(p["floor_enabled"], J::Bool(true));
    assert_eq!(p["contacts_enabled"], J::Bool(true));
    assert_eq!(p["contacts"], num(2));
    assert_eq!(p["impacts"], num(2));
    let bodies = p["bodies"].items().unwrap();
    assert_eq!(
        bodies[0],
        arr([
            num(0),
            st("glass"),
            st("glass"),
            num(2500),
            num(2500),
            J::Num(0.3),
            num(0)
        ])
    );
    assert_eq!(
        bodies[1],
        arr([
            num(1),
            st("wood"),
            st("wood"),
            num(650),
            num(650),
            J::Num(0.5),
            num(0)
        ])
    );
    let data = parse(&fs::read(dir.path().join("hits.json")).unwrap()).unwrap();
    let events = data["events"].items().unwrap();
    for (actor, preset) in [("A", "impact_glass"), ("B", "impact_wood")] {
        assert!(
            events
                .iter()
                .any(|e| e["actor"] == st(actor) && e["impact_preset"] == st(preset))
        );
    }
}

#[test]
fn collider_stops_motion_and_explicit_overrides_win() {
    let dir = cube("physical_collider");
    let job = r#"{"op":"shot","renderer":"cpu","actors":[{"label":"A","model":"cube.glb","clip":"@rest","offset":[0,2,0],"physical_material":"steel"}],"passes":[],"fps":12,"end_frame":24,"applied":true,"events_out":"hits.json","trajectory_out":"track.json","direct":{"physics":{"gravity":false,"velocity":[2,0,0],"density":42,"friction":false,"restitution":0,"surfaces":["wood"],"colliders":[{"min":[1.5,0,-1],"max":[2.5,4,1],"surface":"glass"}]}}}"#;
    let result = submit(&dir, job);
    let p = &result["applied"]["physics"];
    assert_eq!(p["contacts"], num(1));
    assert_eq!(p["gravity"], nums([0.; 3]));
    assert_eq!(
        p["bodies"].items().unwrap()[0],
        arr([
            num(0),
            st("steel"),
            st("wood"),
            num(42),
            num(42),
            num(0),
            num(0)
        ])
    );
    let track = parse(&fs::read(dir.path().join("track.json")).unwrap()).unwrap();
    assert_eq!(
        track["frames"].items().unwrap()[24]["actors"]["A"]["pos"],
        nums([1., 2., 0.])
    );
    let data = parse(&fs::read(dir.path().join("hits.json")).unwrap()).unwrap();
    let impacts = data["events"].items().unwrap();
    assert_eq!(impacts.len(), 1);
    assert_eq!(impacts[0]["other"], st("collider:0"));
    assert_eq!(impacts[0]["surfaces"], arr([st("wood"), st("glass")]));
    assert_eq!(impacts[0]["impulse_ns"], num(84));
    let event = &formframe::discovery::schema()["$defs"]["shot_event"]["properties"];
    for key in impacts[0].obj().unwrap().keys() {
        assert_ne!(event[key.as_str()], J::Null, "missing shot_event.{key}");
    }
    assert!(
        event["kind"]["enum"]
            .items()
            .unwrap()
            .contains(&impacts[0]["kind"])
    );
    let sphere = job
        .replace(r#""density":42"#, r#""density":42,"sphere_radius_m":0.5"#)
        .replace("hits.json", "sphere-hits.json")
        .replace("track.json", "sphere-track.json");
    let applied = submit(&dir, &sphere);
    let physics = &applied["applied"]["physics"];
    assert_eq!(physics["method"], st("sphere"));
    assert_eq!(physics["radius_m"], J::Num(0.5));
    let mass = 7. * std::f64::consts::PI;
    // The CLI reply prints six significant digits. The event file retains full precision.
    assert_eq!(
        physics["bodies"].items().unwrap()[0].items().unwrap()[4],
        J::Num(21.9911)
    );
    let hits = parse(&fs::read(dir.path().join("sphere-hits.json")).unwrap()).unwrap();
    let impact = &hits["events"].items().unwrap()[0];
    assert!(
        (impact["impulse_ns"].f().unwrap() / impact["speed_mps"].f().unwrap() - mass).abs() < 1e-10
    );
    assert!(
        (hits["events"].items().unwrap()[0]["impulse_ns"]
            .f()
            .unwrap()
            - 2. * mass)
            .abs()
            < 1e-10
    );
    let both = sphere.replace(r#""density":42"#, r#""density":42,"liquid_radius_m":0.5"#);
    let out = run_cli(
        &["submit", "--standalone", "--json", "-"],
        Some(&both),
        Some(dir.path()),
    );
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("choose sphere_radius_m"));
    let bad = job.replace("[2.5,4,1]", "[1.5,4,1]");
    let out = run_cli(
        &["submit", "--standalone", "--json", "-"],
        Some(&bad),
        Some(dir.path()),
    );
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("min < max"));
}

#[test]
fn high_speed_sphere_against_thin_static_box() {
    let dir = cube("thin_collider");
    let run = |n: usize, sweep: bool| {
        let job = format!(
            r#"{{"op":"shot","actors":[{{"model":"cube.glb","label":"ball","offset":[0,1.12,0]}}],"passes":[],"fps":60,"end_frame":1,"applied":true,"events_out":"{n}.json","direct":{{"physics":{{"gravity":false,"floor":false,"sphere_radius_m":0.12,"velocity":[0,-1000,0],"restitution":0.6,"substeps":{n},"colliders":[{{"min":[-1,0.19,-1],"max":[1,0.2,1]}}]}}}}}}"#
        );
        let job = job.replace(
            r#""sphere_radius_m":0.12"#,
            &format!(r#""sphere_radius_m":0.12,"sweep_static":{sweep}"#),
        );
        submit(&dir, &job)
    };
    let coarse = run(16, false);
    assert!(coarse["applied"]["physics"]["max_step_m"].f().unwrap() > 1.);
    let fine = run(512, false);
    let facts = &fine["applied"]["physics"];
    assert!(facts["max_step_m"].f().unwrap() < 0.033);
    assert_eq!(facts["impacts"], num(1));
    let event = &fine["events"].items().unwrap()[0];
    assert_eq!(event["other"], st("collider:0"));
    assert!((event["time_s"].f().unwrap() - 0.0008).abs() <= facts["step_s"].f().unwrap());
    assert_eq!(
        facts["last_velocity_mps"].items().unwrap()[0],
        nums([0., 600., 0.])
    );
    let swept = run(1, true);
    assert_eq!(swept["applied"]["physics"]["impacts"], num(1));
    let events = parse(&fs::read(dir.path().join("1.json")).unwrap()).unwrap();
    let event = &events["events"].items().unwrap()[0];
    assert_eq!(event["frame"], num(0));
    assert!((event["time_s"].f().unwrap() - 0.0008).abs() < 1e-10);
    assert!((event["pos"].items().unwrap()[1].f().unwrap() - 0.2).abs() < 1e-10);
    assert_eq!(
        swept["applied"]["physics"]["last_velocity_mps"]
            .items()
            .unwrap()[0],
        nums([0., 600., 0.])
    );
    let tangent = submit(
        &dir,
        r#"{"op":"shot","actors":[{"model":"cube.glb","offset":[0.92,1.12,0]}],"passes":[],"events_out":"tangent.json","fps":60,"end_frame":1,"applied":true,"direct":{"physics":{"gravity":false,"floor":false,"sphere_radius_m":0.12,"sweep_static":true,"velocity":[0,-1000,0],"substeps":64,"colliders":[{"min":[-0.8,0.19,-1],"max":[0.8,0.2,1]}]}}}"#,
    );
    let facts = &tangent["applied"]["physics"];
    assert_eq!(facts["contacts"], num(0));
    assert_eq!(
        facts["last_velocity_mps"].items().unwrap()[0],
        nums([0., -1000., 0.])
    );
    let out = run_cli(
        &["submit", "--standalone", "--json", "-"],
        Some(
            r#"{"op":"shot","actors":[{"model":"cube.glb","offset":[0,0.26,0]}],"passes":[],"events_out":"overlap.json","end_frame":1,"direct":{"physics":{"sphere_radius_m":0.12,"sweep_static":true,"colliders":[{"min":[-1,0.19,-1],"max":[1,0.2,1]}]}}}"#,
        ),
        Some(dir.path()),
    );
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("starts inside collider:0 by"));
}

#[test]
fn ground_and_body_contacts_switch_independently() {
    let dir = cube("physics_switches");
    for (floor, contacts) in [(false, false), (true, false), (false, true)] {
        let path = format!("{floor}_{contacts}.json");
        let job = format!(
            r#"{{"op":"shot","renderer":"cpu","actors":[{{"label":"A","model":"cube.glb","clip":"@rest","offset":[0,3,0]}},{{"label":"B","model":"cube.glb","clip":"@rest","offset":[0.75,3,0]}}],"passes":[],"fps":12,"end_frame":12,"applied":true,"trajectory_out":"{path}","direct":{{"physics":{{"gravity":[0,-8,0],"density":42,"restitution":false,"floor":{floor},"contacts":{contacts},"colliders":[{{"min":[-2,1,-2],"max":[2,1.5,2]}}]}}}}}}"#
        );
        let result = submit(&dir, &job);
        let p = &result["applied"]["physics"];
        assert_eq!(p["floor_enabled"], J::Bool(floor));
        assert_eq!(p["contacts_enabled"], J::Bool(contacts));
        assert_eq!(p["colliders"], num(usize::from(contacts)));
        let track = parse(&fs::read(dir.path().join(path)).unwrap()).unwrap();
        let [x, y, _] = track["frames"].items().unwrap()[12]["actors"]["A"]["pos"]
            .numbers::<3>()
            .unwrap();
        if contacts {
            assert!(x < 0.);
            assert_eq!(y, 2.);
        } else {
            assert_eq!(x, 0.);
            if floor {
                assert_eq!(y, 0.5);
            } else {
                assert!(y < 0.);
                assert_eq!(p["contacts"], num(0));
                assert_eq!(p["impacts"], num(0));
                assert_eq!(
                    p["last_velocity_mps"],
                    arr([nums([0., -8., 0.]), nums([0., -8., 0.])])
                );
                assert_eq!(p["last_kinetic_j"], nums([1344., 1344.]));
            }
        }
    }
}

#[test]
fn simultaneous_impacts_do_not_kick_the_middle_ball_sideways() {
    let dir = cube("symmetric_impacts");
    // Two mirrored corners reflect the outer steel balls toward the lighter glass ball.
    let mut job = parse(br#"{
        "op":"shot","renderer":"cpu","fps":120,"start_frame":1,"end_frame":84,
        "applied":true,"framing_qa":true,"passes":[],
        "actors":[
            {"label":"A","model":"cube.glb","offset":[-0.7134,0.12,-0.000001],"physical_material":"steel"},
            {"label":"B","model":"cube.glb","offset":[0,0.12,-0.473401],"physical_material":"glass"},
            {"label":"C","model":"cube.glb","offset":[0.7134,0.12,-0.000001],"physical_material":"steel"}
        ],
        "direct":{"physics":{"floor":false,"gravity":false,"friction":false,"restitution":1,
            "sphere_radius_m":0.12,"velocity":[0,0,1.2],"sweep_static":true,"colliders":[
                {"min":[0.7982528137423858,0,0.0848528137423857],"max":[0.88,0.25,0.17]},
                {"min":[-0.88,0,0.0848528137423857],"max":[-0.7982528137423858,0.25,0.17]}
            ]}}
    }"#).unwrap();
    for order in [[0, 1, 2], [2, 1, 0]] {
        job["direct"]["physics"]["actors"] = arr(order.map(num));
        let r = submit(&dir, &job.dump());
        let facts = &r["applied"]["physics"];
        let v = facts["last_velocity_mps"].items().unwrap();
        assert!(v[1].numbers::<3>().unwrap()[0].abs() < 1e-8, "{v:?}");
        let hits = r["events"].items().unwrap();
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0]["impulse_ns"], hits[1]["impulse_ns"]);
        let before: f64 = facts["bodies"]
            .items()
            .unwrap()
            .iter()
            .map(|row| 0.5 * row.items().unwrap()[4].f().unwrap() * 1.2_f64.powi(2))
            .sum();
        let after: f64 = facts["last_kinetic_j"].numbers::<3>().unwrap().iter().sum();
        assert!((before - after).abs() < 0.001);
    }
}

#[test]
fn liquid_cohesion_and_viscosity_conserve_mixed_mass_momentum() {
    let dir = cube("liquid_momentum");
    let r = submit(
        &dir,
        r#"{"op":"shot","renderer":"cpu","fps":60,"end_frame":60,
        "passes":[],"applied":true,"framing_qa":true,
        "actors":[{"model":"cube.glb","offset":[-0.15,1,0],"physical_material":"steel"},
                  {"model":"cube.glb","offset":[0.15,1,0],"physical_material":"glass"}],
        "direct":{"physics":{"floor":false,"gravity":false,"liquid_radius_m":0.1,"cohesion":0.1,"viscosity":0.08}}}"#,
    );
    let v = r["applied"]["physics"]["last_velocity_mps"]
        .items()
        .unwrap();
    let [a, b] = [0, 1].map(|i| v[i].numbers::<3>().unwrap()[0]);
    assert!(a > 0. && b < 0.);
    assert!((a * 7850. + b * 2500.).abs() < 0.001);
}

#[test]
fn touching_rack_transfers_momentum_without_order_dependent_impacts() {
    let dir = cube("touching_rack");
    // Reflect only the cue on a fixed wall. The other spheres translate together,
    // touching without relative velocity until the cue reaches the rack.
    let mut job = parse(
        br#"{
        "op":"shot","renderer":"cpu","fps":240,"end_frame":170,"passes":[],"applied":true,
        "direct":{"physics":{"floor":false,"gravity":false,"friction":false,"restitution":1,
            "sphere_radius_m":0.028575,"density":1739.4085274556103,"velocity":[0,0,0.6],
            "sweep_static":true,"min_speed":0.001,"colliders":[
                {"min":[-0.1,-0.05,0.5885750000000001],"max":[0.1,0.12,0.628575]}
            ]}}
    }"#,
    )
    .unwrap();
    let r = 0.028575;
    let h = r * 3_f64.sqrt();
    let rack = [
        ("cue", 0., 0.56),
        ("front", 0., 0.),
        ("left", -r, -h),
        ("right", r, -h),
        ("wingL", -2. * r, -2. * h),
        ("middle", 0., -2. * h),
        ("wingR", 2. * r, -2. * h),
    ];
    for steps in [8, 32] {
        for reverse in [false, true] {
            let mut actors = rack;
            if reverse {
                actors.reverse();
            }
            job["actors"] = arr(actors.map(|(id, x, z)| {
                obj([
                    ("label", st(id)),
                    ("model", st("cube.glb")),
                    ("offset", nums([x, r, z])),
                ])
            }));
            job["direct"]["physics"]["substeps"] = num(steps);
            job["events_out"] = st(&format!("hits-{steps}-{reverse}.json"));
            let result = submit(&dir, &job.dump());
            let p = &result["applied"]["physics"];
            let v = p["last_velocity_mps"].items().unwrap();
            let mut momentum = [0.; 3];
            for ((_, x, _), row) in actors.iter().zip(v) {
                let velocity = row.numbers::<3>().unwrap();
                if *x == 0. {
                    assert!(velocity[0].abs() < 1e-8, "{v:?}");
                }
                for (sum, component) in momentum.iter_mut().zip(velocity) {
                    *sum += 0.17 * component;
                }
            }
            assert!(momentum[0].abs() < 1e-6 && (momentum[2] - 5. * 0.17 * 0.6).abs() < 1e-6);
            let energy: f64 = p["last_kinetic_j"].numbers::<7>().unwrap().iter().sum();
            assert!((energy - 7. * 0.5 * 0.17 * 0.6_f64.powi(2)).abs() < 1e-6);
            // Only the wall and cue contacts begin during this shot.
            assert_eq!(p["impacts"], num(2));
        }
    }
}

#[test]
fn gravity_stack_settles_without_hidden_speed_or_repeated_impacts() {
    let dir = cube("settled_stack");
    let mut job = parse(
        br#"{
        "op":"shot","renderer":"cpu","fps":30,"passes":[],"applied":true,
        "direct":{"physics":{"sphere_radius_m":0.08}}
    }"#,
    )
    .unwrap();
    job["actors"] = arr((0..5).map(|i| {
        obj([
            ("model", st("cube.glb")),
            ("label", st(&format!("b{i}"))),
            ("offset", nums([0., 1.2 + 0.176 * i as f64, 0.])),
        ])
    }));
    let mut counts = None;
    for end in [90, 119] {
        let file = format!("stack-{end}.json");
        job["end_frame"] = num(end);
        job["trajectory_out"] = st(&file);
        let result = submit(&dir, &job.dump());
        let p = &result["applied"]["physics"];
        let current = (p["contacts"].u().unwrap(), p["impacts"].u().unwrap());
        assert_eq!(*counts.get_or_insert(current), current);
        let tr = parse(&fs::read(dir.path().join(file)).unwrap()).unwrap();
        let poses = &tr["frames"].items().unwrap().last().unwrap()["actors"];
        for (i, row) in p["last_velocity_mps"].items().unwrap().iter().enumerate() {
            assert_eq!(row.numbers::<3>().unwrap(), [0.; 3]);
            let y = poses[format!("b{i}").as_str()]["pos"]
                .numbers::<3>()
                .unwrap()[1];
            assert!((y - (0.08 + 0.16 * i as f64)).abs() < 1e-8, "{i}: {y}");
        }
    }
}

#[test]
fn a_heavy_load_stays_on_light_sliding_supports_in_either_order() {
    let dir = cube("vertical_load");
    // Each leg is only 2.34 kg. Pushing it out of the slab after each free
    // pair solve used to let the 3265.6 kg beam sink through nearly 25 cm.
    let mut job = parse(
        br#"{
        "op":"shot","renderer":"cpu","fps":60,"end_frame":90,"passes":[],"applied":true,
        "actors":[
            {"model":"cube.glb","label":"L","offset":[-0.65,1.125,0],"scale":[0.12,0.25,0.12],"physical_material":"wood"},
            {"model":"cube.glb","label":"R","offset":[ 0.65,1.125,0],"scale":[0.12,0.25,0.12],"physical_material":"wood"},
            {"model":"cube.glb","label":"beam","offset":[0,2.4,0],"scale":[2,0.32,0.65],"physical_material":"steel"}
        ],
        "direct":{"physics":{"gravity":true,"floor":false,"friction":0,"restitution":0,
            "velocity":[0.1,0,0],"colliders":[{"min":[-2,0,-1],"max":[2,1,1]}]}}
    }"#,
    )
    .unwrap();
    for (i, order) in [[0, 1, 2], [2, 1, 0]].into_iter().enumerate() {
        job["direct"]["physics"]["actors"] = arr(order.map(num));
        for drop in [false, true] {
            let J::Arr(actors) = &mut job["actors"] else {
                unreachable!()
            };
            actors[2]["offset"] = nums([0., if drop { 2.4 } else { 1.41 }, 0.]);
            let path = format!("beam-{i}-{drop}");
            job["trajectory_out"] = st(&format!("{path}.json"));
            job["events_out"] = st(&format!("{path}-hits.json"));
            let result = submit(&dir, &job.dump());
            let physics = &result["applied"]["physics"];
            let track = parse(&fs::read(dir.path().join(format!("{path}.json"))).unwrap()).unwrap();
            for row in track["frames"].items().unwrap() {
                let frame = row["frame"].u().unwrap();
                let actors = &row["actors"];
                let [x, y, _] = actors["beam"]["pos"].numbers::<3>().unwrap();
                assert!((x - 0.1 * frame as f64 / 60.).abs() < 1e-9);
                assert!(y >= 1.41 - 1e-9, "frame {frame}, y {y}");
                if !drop || frame >= 28 {
                    assert!((y - 1.41).abs() < 1e-9);
                }
                for leg in ["L", "R"] {
                    assert!((actors[leg]["pos"].numbers::<3>().unwrap()[1] - 1.125).abs() < 1e-9);
                }
            }
            for row in physics["last_velocity_mps"].items().unwrap() {
                assert_eq!(row.numbers::<3>().unwrap(), [0.1, 0., 0.]);
            }
            let hits =
                parse(&fs::read(dir.path().join(format!("{path}-hits.json"))).unwrap()).unwrap();
            let events = hits["events"].items().unwrap();
            assert_eq!(events.len(), if drop { 2 } else { 0 });
            for event in events {
                assert!(event["actor"] == st("beam") || event["other"] == st("beam"));
                let effective_mass =
                    event["impulse_ns"].f().unwrap() / event["speed_mps"].f().unwrap();
                assert!((effective_mass - 3265.6 / 2.).abs() < 1e-8);
            }
        }
    }
}

#[test]
fn falling_stack_transfers_its_whole_impulse_once() {
    let dir = cube("stack_impulse");
    // At 100 Hz the first step takes both kg from -1 m/s to -1.1 m/s.
    // Only the bottom cube starts a new contact. Later resting loads must
    // not contribute to the impact recorded for this first step.
    for (name, initial, expected) in [
        ("floor", r#"{"floor_y":0}"#, 2.2),
        (
            "sphere",
            r#"{"floor_y":0,"sphere_radius_m":0.5,"sweep_static":true}"#,
            2.2 * std::f64::consts::PI / 6.,
        ),
    ] {
        let mut physics = parse(initial.as_bytes()).unwrap();
        physics["density"] = num(1);
        physics["substeps"] = num(1);
        physics["gravity"] = nums([0., -10., 0.]);
        physics["velocity"] = nums([0., -1., 0.]);
        physics["restitution"] = num(0);
        let job = format!(
            r#"{{
            "op":"shot","renderer":"cpu","fps":100,"end_frame":15,"passes":[],"applied":true,
            "events_out":"{name}.json","direct":{{"physics":{}}},
            "actors":[{{"model":"cube.glb","offset":[0,0.505,0]}},
                      {{"model":"cube.glb","offset":[0,1.505,0]}}]
        }}"#,
            physics.dump()
        );
        let result = submit(&dir, &job);
        let p = &result["applied"]["physics"];
        assert_eq!(p["last_kinetic_j"], nums([0., 0.]));
        let hits = parse(&fs::read(dir.path().join(format!("{name}.json"))).unwrap()).unwrap();
        let hits = hits["events"].items().unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0]["other"], st("floor"));
        assert!((hits[0]["impulse_ns"].f().unwrap() - expected).abs() < 1e-10);
    }
}

#[test]
fn landing_legs_do_not_punch_through_a_co_moving_deck() {
    let dir = cube("deck_landing");
    for (name, scale, gravity, bounce, order) in [
        ("wood", 0.175, -10., 0.25, "0,1,2"),
        ("reversed", 0.175, -10., 0.25, "2,1,0"),
        ("elastic", 0.5, 0., 1., "1,0,2"),
        ("stop", 0.5, 0., 0., "0,1,2"),
    ] {
        let job = format!(
            r#"{{
            "op":"shot","renderer":"cpu","fps":60,"end_frame":60,"passes":[],"applied":true,
            "actors":[
                {{"model":"cube.glb","label":"L","physical_material":"wood","offset":[-1,1.75,0],"scale":[{scale},1,{scale}]}},
                {{"model":"cube.glb","label":"R","physical_material":"wood","offset":[1,1.75,0],"scale":[{scale},1,{scale}]}},
                {{"model":"cube.glb","label":"top","physical_material":"steel","offset":[0,2.30,0],"scale":[3.2,0.10,1.3]}}
            ],
            "trajectory_out":"{name}.json","events_out":"{name}-events.json",
            "direct":{{"physics":{{"actors":[{order}],"floor_y":0,"gravity":[0,{gravity},0],
                "velocity":[0,{},0],"substeps":4,"friction":0,"restitution":{bounce}}}}}
        }}"#,
            if gravity == 0. { -4 } else { 0 }
        );
        let result = submit(&dir, &job);
        let tr = parse(&fs::read(dir.path().join(format!("{name}.json"))).unwrap()).unwrap();
        for frame in tr["frames"].items().unwrap() {
            let y = |id: &str| frame["actors"][id]["pos"].numbers::<3>().unwrap()[1];
            for leg in ["L", "R"] {
                let gap = y("top") - y(leg) - 0.55;
                assert!(gap.abs() < 1e-7, "{name} {:?}: {gap}", frame["frame"]);
            }
        }
        let p = &result["applied"]["physics"];
        let mass: f64 = p["bodies"]
            .items()
            .unwrap()
            .iter()
            .map(|row| row.items().unwrap()[4].f().unwrap())
            .sum();
        let hits = result["events"].items().unwrap();
        for hit in &hits[..2] {
            let expected = 0.5 * mass * (1. + bounce) * hit["speed_mps"].f().unwrap();
            assert_eq!(hit["other"], st("floor"));
            assert!((hit["impulse_ns"].f().unwrap() - expected).abs() < expected * 1e-5);
        }
    }
}

#[test]
fn loaded_supports_share_friction_and_release_at_the_edge() {
    let dir = cube("ledge");
    for (x, vx, expected) in [(0.625, 1., 0.95), (0.9995, 0., 0.), (1.001, 0., 0.)] {
        for order in ["0,1,2", "1,0,2"] {
            let job = format!(
                r#"{{
                "op":"shot","renderer":"cpu","fps":100,"end_frame":1,"passes":[],"applied":true,
                "events_out":"ledge-{x}-{order}.json",
                "actors":[{{"model":"cube.glb","offset":[-{x},0.5,0]}},
                          {{"model":"cube.glb","offset":[{x},0.5,0]}},
                          {{"model":"cube.glb","offset":[0,1.5,0]}}],
                "direct":{{"physics":{{"actors":[{order}],"density":1,"gravity":[0,-10,0],
                    "velocity":[{vx},0,0],"substeps":1,"friction":0.5,"restitution":0}}}}
            }}"#
            );
            let result = submit(&dir, &job);
            let v = result["applied"]["physics"]["last_velocity_mps"]
                .items()
                .unwrap();
            for (i, row) in v.iter().enumerate() {
                let [u, y, _] = row.numbers::<3>().unwrap();
                // Coulomb deceleration is mu*g for all three co-moving crates.
                assert!((u - expected).abs() < 1e-9, "{v:?}");
                assert_eq!(y, if x > 1. && i == 2 { -0.1 } else { 0. });
            }
        }
    }
}

#[test]
fn falling_box_uses_the_face_it_entered_even_on_a_narrow_ledge() {
    let dir = cube("edge_entry");
    let mut job = parse(
        br#"{
        "op":"shot","renderer":"cpu","fps":60,"end_frame":60,"passes":[],
        "actors":[{"model":"cube.glb","label":"box","offset":[0,2,0],"scale":[0.5,0.5,0.5]},
                  {"model":"cube.glb","label":"deck","offset":[0,0.5,0],"scale":[4,1,2]}],
        "direct":{"physics":{"gravity":true,"friction":0,"restitution":0,
           "actors":[0],"colliders":[{"min":[-2,0,-1],"max":[2,1,1]}]}}
    }"#,
    )
    .unwrap();
    for dynamic in [false, true] {
        if dynamic {
            job["direct"]["physics"]["actors"] = arr([num(1), num(0)]);
            job["direct"]["physics"]["colliders"] = J::Arr(vec![]);
        }
        for (steps, x) in [
            (4, 2.24),
            (4, -2.24999),
            (64, 2.24),
            (4, 2.25),
            (4, 2.250001),
        ] {
            let name = format!("edge-{dynamic}-{steps}-{x}");
            let J::Arr(actors) = &mut job["actors"] else {
                unreachable!()
            };
            actors[0]["offset"] = nums([x, 2., 0.]);
            job["direct"]["physics"]["substeps"] = num(steps);
            job["trajectory_out"] = st(&format!("{name}.json"));
            job["events_out"] = st(&format!("{name}-events.json"));
            let result = submit(&dir, &job.dump());
            let track = parse(&fs::read(dir.path().join(format!("{name}.json"))).unwrap()).unwrap();
            let frames = track["frames"].items().unwrap();
            let y = if x.abs() < 2.25 { 1.25 } else { 0.25 };
            let pos = &frames[60]["actors"]["box"]["pos"];
            assert_eq!(pos.numbers::<3>().unwrap(), [x, y, 0.], "{name}");
            let hits = result["events"].items().unwrap();
            assert_eq!(hits.len(), 1, "{name}");
            assert_eq!(hits[0]["pos"].numbers::<3>().unwrap()[1], y - 0.25);
        }
    }
}

#[test]
fn tall_stack_slides_as_one_until_it_stops() {
    let dir = cube("tall_slide");
    let mut job = parse(
        br#"{
            "op":"shot","renderer":"cpu","fps":100,"end_frame":30,"passes":[],"applied":true,
            "trajectory_out":"slide.json","direct":{"physics":{"density":1,"substeps":1,
            "gravity":[0,-10,0],"velocity":[1,0,0],"friction":0.5,"restitution":0}}
        }"#,
    )
    .unwrap();
    job["actors"] = arr((0..12).map(|i| {
        obj([
            ("model", st("cube.glb")),
            ("label", st(&format!("box{i}"))),
            ("offset", nums([0., 0.5 + i as f64, 0.])),
        ])
    }));
    let result = submit(&dir, &job.dump());
    let p = &result["applied"]["physics"];
    assert_eq!(p["impacts"], num(0));
    let track = parse(&fs::read(dir.path().join("slide.json")).unwrap()).unwrap();
    for row in track["frames"].items().unwrap() {
        // The discrete solver moves with the pre-friction velocity for each step.
        let n = row["frame"].u().unwrap().min(20) as f64;
        let expected = 0.01 * n * (1. - 0.025 * (n - 1.));
        for i in 0..12 {
            let [x, y, _] = row["actors"][format!("box{i}").as_str()]["pos"]
                .numbers::<3>()
                .unwrap();
            assert!((x - expected).abs() < 1e-9 && (y - 0.5 - i as f64).abs() < 1e-9);
        }
    }
}

#[test]
fn slow_horizontal_bounce_on_a_floor_keeps_restitution() {
    let dir = cube("horizontal_bounce");
    // The leading ball reflects off a wall at -0.008 m/s. The trailing
    // ball still travels at +0.02 m/s when the equal masses meet.
    let result = submit(
        &dir,
        r#"{
        "op":"shot","renderer":"cpu","fps":120,"end_frame":1,"passes":[],"applied":true,"events_out":"rebounds.json",
        "actors":[{"model":"cube.glb","offset":[0,0.08,0]},
                  {"model":"cube.glb","offset":[-0.16006,0.08,0]}],
        "direct":{"physics":{"floor_y":0,"substeps":1,"sphere_radius_m":0.08,
            "friction":false,"restitution":0.4,"velocity":[0.02,0,0],"sweep_static":true,
            "colliders":[{"min":[0.0801,-0.1,-0.2],"max":[0.2,0.3,0.2]}]}}
    }"#,
    );
    let v = result["applied"]["physics"]["last_velocity_mps"]
        .items()
        .unwrap();
    for (row, expected) in v.iter().zip([0.0116, 0.0004]) {
        let [x, y, _] = row.numbers::<3>().unwrap();
        assert!((x - expected).abs() < 1e-9 && y == 0., "{v:?}");
    }
}

#[test]
fn offset_box_impact_lies_on_both_faces() {
    let dir = cube("impact_patch");
    submit(
        &dir,
        r#"{"op":"make-model","parts":{"cap":{"mat":"steel","box":{"size":[0.1,0.2,0.2]}}},"output":"cap.glb"}"#,
    );
    let result = submit(
        &dir,
        r#"{"op":"shot","renderer":"cpu","fps":60,"end_frame":36,
        "passes":[],"events_out":"hits.json",
        "actors":[{"model":"cube.glb","offset":[0,0.5,0]},
                  {"model":"cap.glb","label":"cap","offset":[0.325,1.5,0]}],
        "direct":{"physics":{"restitution":0,"friction":false}},
        "vfx_particles":[{"kind":"sparks","count":3,"trigger":{"kind":"on_impact","actor":1}}]}"#,
    );
    let event = &result["events"].items().unwrap()[0];
    assert_eq!(event["other"], st("cap"));
    let [x, y, _] = event["pos"].numbers::<3>().unwrap();
    assert!((x - 0.325).abs() < 1e-5 && (y - 1.).abs() < 0.001);
    assert_eq!(
        result["vfx_triggers"].items().unwrap()[0]["fired_frames"],
        arr([event["frame"].clone()])
    );
}

#[test]
fn overflow_rejects_unrepresentable_facts_before_writing_events() {
    let dir = cube("physics_finite");
    for (name, options, error) in [
        (
            "kinetic",
            r#""gravity":false,"velocity":[3,0,0]"#,
            "non-finite kinetic energy",
        ),
        ("impact", r#""restitution":false"#, "non-finite impact"),
    ] {
        let job = format!(
            r#"{{"op":"shot","renderer":"cpu","actors":[{{"model":"cube.glb","clip":"@rest","offset":[0,2,0]}}],"passes":[],"fps":12,"end_frame":12,"applied":true,"events_out":"{name}.json","direct":{{"physics":{{"density":1e308,{options}}}}}}}"#
        );
        let out = run_cli(
            &["submit", "--standalone", "--json", "-"],
            Some(&job),
            Some(dir.path()),
        );
        assert!(!out.status.success());
        let reply = parse(&out.stdout).unwrap();
        assert!(
            reply["error"].s().unwrap().contains(error),
            "{}",
            reply.dump()
        );
        assert!(!dir.path().join(format!("{name}.json")).exists());
    }
}
