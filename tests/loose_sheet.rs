//! `actors[].drape`: a blanket on a box through the whole `shot` path. The solver's own behaviour is tested in
//! `src/physics/drape.rs`.
mod common;
use common::{
    TempDir,
    glb::{PbrMat, SceneGlbBuilder},
    json::Val,
    run_cli, run_cli_checked,
};
use std::{fs, path::Path};

/// `bed.glb`, a 1 m wide and 0.4 m high box on the ground, and the guide's own `blanket.glb` job.
fn models(dir: &Path) {
    let mut b = SceneGlbBuilder::new();
    let wood = PbrMat::new("wood", [0.7, 0.7, 0.7], 0.0, 0.5);
    b.add_box([0.0, 0.2, 0.0], [1.0, 0.4, 1.4], &wood);
    fs::write(dir.join("bed.glb"), b.build()).unwrap();
    let guide = include_str!("../docs/GUIDE.md").replace("\r\n", "\n");
    let topic = guide.split("## Blankets and loose sheets").nth(1).unwrap();
    let job = topic.split("```json\n").nth(1).unwrap();
    run_cli_checked(dir, None, job.split("```").next().unwrap());
    assert!(dir.join("blanket.glb").is_file());
}

fn job(blanket: &str, extra: &str) -> String {
    format!(
        r#"{{"op":"shot","renderer":"cpu","width":160,"height":90,"fps":24,"floor":true,
        "camera":{{"pos":[0,1.2,5],"target":[0,0.4,0],"fov_deg":40}},
        "actors":[{{"model":"bed.glb","label":"bed"}},
        {{"model":"blanket.glb","label":"blanket",{blanket}}}],{extra}}}"#
    )
}

#[test]
fn a_blanket_lies_on_the_bed_the_same_for_any_thread_count() {
    let tmp = TempDir::new("loose_sheet");
    let dir = tmp.path();
    models(dir);
    let shot = |threads, drape: &str, frames: &str, out: &str| -> (Val, Vec<u8>) {
        let extra = format!(r#"{frames},"output":"{out}""#);
        let r = run_cli_checked(
            dir,
            Some(threads),
            &job(&format!(r#""drape":{drape}"#), &extra),
        );
        (r, fs::read(dir.join(out)).unwrap())
    };
    let (r, one) = shot(1, "{}", r#""frame":6"#, "one.png");
    let row = &r.get("result").get("drape").as_arr()[0];
    assert_eq!(row.get("actor").as_str(), "blanket");
    assert_eq!(row.get("inside_max").as_f64(), 0.0, "{row:?}");
    assert!(row.get("stretch_pct").as_f64() < 5.0, "{row:?}");
    assert!(row.get("rest_speed_mps").as_f64() < 0.01, "{row:?}");
    assert!(one == shot(4, "{}", r#""frame":6"#, "four.png").1);
    // it has come down: the picture is not the one of the sheet as it was laid out
    let up = shot(4, r#"{"settle_s":0}"#, r#""frame":0"#, "up.png").1;
    assert!(one != up);
}

#[test]
fn a_blanket_that_cannot_work_says_why() {
    let tmp = TempDir::new("loose_sheet_errors");
    let dir = tmp.path();
    models(dir);
    for (blanket, said) in [
        (
            r#""offset":[0,-1.0,0],"drape":{}"#,
            "start inside bed; lay the sheet flat above everything it should cover",
        ),
        (
            r#""drape":{},"cloth_sway":{"material":"any"}"#,
            "drape and cloth_sway",
        ),
        (r#""drape":{"collide":["sofa"]}"#, "sofa"),
    ] {
        let job = job(blanket, r#""frame":0,"output":"no.png""#);
        let out = run_cli(
            &["submit", "--standalone", "--json", "-"],
            Some(&job),
            Some(dir),
        );
        let reply = String::from_utf8_lossy(&out.stdout) + String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success() && reply.contains(said),
            "{blanket}: {reply}"
        );
        assert!(!dir.join("no.png").exists(), "{blanket}");
    }
}
