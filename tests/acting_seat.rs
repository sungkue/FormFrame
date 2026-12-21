//! `shot.actors[].seat`: an auto-rigged box humanoid sits on a box seat between `from_s` and
//! `until_s` and stands again afterwards. Heights come from the seat and rig geometry.
mod common;
use common::{
    TempDir,
    json::{Val, parse_json},
    run_cli,
};
use std::path::Path;

fn submit(dir: &Path, job: &str) -> Val {
    let out = run_cli(
        &["submit", "--standalone", "--json", "-"],
        Some(job),
        Some(dir),
    );
    let v = parse_json(&String::from_utf8_lossy(&out.stdout));
    assert_eq!(v.get("error"), &Val::Null, "{job}\n-> {v:?}");
    v
}

const SEAT_TOP: f64 = 0.45;
const SEAT_Z: f64 = 0.45;

#[test]
fn an_actor_sits_on_the_named_seat_and_stands_up_after_until_s() {
    let tmp = TempDir::new("acting_seat");
    let d = tmp.path();
    // legs 0.82 m, hips at about 0.9 m
    submit(
        d,
        r#"{"op":"make-model","output":"body.glb","script":"torso = box(0.36, 0.55, 0.2) | move(0, 1.2, 0)\npelvis = box(0.32, 0.16, 0.19) | move(0, 0.88, 0)\nhead = sphere(0.11) | move(0, 1.62, 0)\nlegl = box(0.12, 0.82, 0.12) | move(0.09, 0.41, 0)\nlegr = box(0.12, 0.82, 0.12) | move(-0.09, 0.41, 0)\narml = box(0.62, 0.09, 0.09) | move(0.49, 1.42, 0)\narmr = box(0.62, 0.09, 0.09) | move(-0.49, 1.42, 0)"}"#,
    );
    submit(
        d,
        r#"{"op":"rig","model":"body.glb","output":"human.glb","skeleton":"humanoid","mode":"auto"}"#,
    );
    submit(
        d,
        &format!(
            r#"{{"op":"make-model","output":"seat.glb","script":"seat = box(0.5, {SEAT_TOP}, 0.5) | align_ymin(0)"}}"#
        ),
    );
    let reply = submit(
        d,
        &format!(
            r#"{{"op":"shot","renderer":"cpu","width":160,"height":90,"fps":30,"start_frame":0,"end_frame":120,
            "output":"seat.mp4","camera":{{"pos":[3,1.2,2],"target":[0,0.8,0.3]}},
            "actors":[{{"label":"seat","model":"seat.glb","offset":[0,0,{SEAT_Z}]}},
            {{"label":"A","model":"human.glb","seat":{{"on":"seat","from_s":0.5,"until_s":2.5,"blend_s":0.4}}}}]}}"#
        ),
    );
    let report = reply.get("result").get("frames_report");
    let frames = report.get("f").as_arr();
    let rows = report.get("world").get("actors").get("A").as_arr();
    assert_eq!(frames.len(), rows.len());
    let at = |i: usize| {
        let p = rows[i].as_arr()[0].as_arr();
        (p[0].as_f64(), p[1].as_f64(), p[2].as_f64())
    };
    let standing = at(0).1;
    assert!(standing > 0.8, "standing hip height {standing}");
    let (mut sat, mut stood_again) = (0, false);
    for (i, f) in frames.iter().enumerate() {
        let f = f.as_f64();
        let (x, y, z) = at(i);
        // fully seated: from_s + blend_s .. until_s
        if (27.0..=75.0).contains(&f) {
            sat += 1;
            assert!(
                y > SEAT_TOP && y < standing - 0.25,
                "frame {f}: hips at {y} m, seat top {SEAT_TOP} m, standing {standing} m"
            );
            assert!(
                x.abs() < 0.05 && (z - SEAT_Z).abs() < 0.05,
                "frame {f}: hips at x {x}, z {z}, seat centre z {SEAT_Z}"
            );
        }
        // past until_s + blend_s the actor stands where it started
        if f >= 100. {
            stood_again = true;
            assert!(
                (y - standing).abs() < 0.03,
                "frame {f}: hips {y} m, standing {standing} m"
            );
        }
    }
    assert!(
        sat > 0,
        "no sampled frame inside the seated span: {frames:?}"
    );
    assert!(
        stood_again,
        "no sampled frame after the actor stood: {frames:?}"
    );
}
