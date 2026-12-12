mod common;
use common::{
    TempDir,
    json::{Val, parse_json},
    run_cli, run_cli_checked,
};
use std::path::Path;

fn review(dir: &Path, a: &str, b: &str, ok: bool) -> Val {
    let out = run_cli(&["tool", "vfx-review", a, b, "--json"], None, Some(dir));
    let text = String::from_utf8(out.stdout).unwrap();
    assert_eq!(out.status.success(), ok, "{text}");
    parse_json(&text)
}

#[test]
fn a_model_free_pulse_returns_to_the_clean_plate() {
    let tmp = TempDir::new("vfx_pulse");
    let dir = tmp.path();
    let job = r#"{"op":"shot","camera":{"pos":[0,0,5],"target":[0,0,0]},"renderer":"cpu","width":128,"height":96,"fps":10,"background":[12,18,27],"floor":false,"frame":0,"output":"plate.png"}"#;
    run_cli_checked(dir, Some(1), job);
    let pulse = job.replace(r#""frame":0,"output":"plate.png""#,r#""start_frame":0,"end_frame":2,"format":"png_seq","output":"pulse","vfx_particles":[{"kind":"ring","t0":0.1,"life_s":0.08,"pos":[0,0,0],"size":[0.9,0.9],"color":[[1,0.3,0.05],[1,0.2,0.02]]}]"#);
    run_cli_checked(dir, Some(1), &pulse);
    let r = review(dir, "plate.png", "pulse", true);
    assert_eq!(r.get("peak_f").as_f64(), 1.);
    assert_eq!(r.get("wrap_step").as_f64(), 0.);
    let rows = r.get("rows").as_arr();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].as_arr()[5], Val::Null);
    assert!(rows[1].as_arr()[2].as_f64() > 0.);
    assert!(rows[1].as_arr()[5].as_arr()[0].as_f64() > 0.);
    assert_eq!(rows[1].as_arr()[6], rows[2].as_arr()[6]);
    let same = review(dir, "pulse", "pulse", true);
    assert_eq!(same.get("max_diff").as_f64(), 0.);
    assert_eq!(same.get("peak_f"), &Val::Null);
    assert!(
        review(dir, "pulse", "plate.png", false)
            .get("error")
            .as_str()
            .contains("same frame numbers")
    );
}

#[test]
fn known_pixels_and_bad_pairs() {
    let tmp = TempDir::new("vfx_diff");
    let dir = tmp.path();
    let mut img = formframe::image::Image::new(2, 1);
    img.rgb.fill(0);
    img.save(&dir.join("base.png")).unwrap();
    img.rgb.copy_from_slice(&[255, 255, 255, 12, 0, 0]);
    img.save(&dir.join("fx.png")).unwrap();
    let r = review(dir, "base.png", "fx.png", true);
    let row = r.get("rows").as_arr()[0].as_arr();
    assert_eq!(r.get("max_diff").as_f64(), 255.);
    assert!((row[1].as_f64() - 267. / 510.).abs() < 1e-6);
    assert_eq!(row[2].as_f64(), 1.);
    assert_eq!(row[3].as_f64(), 0.5);
    assert_eq!(row[4].as_f64(), 0.5);
    assert_eq!(row[5], parse_json("[0,0,2,1]"));
    assert_eq!(row[6], Val::Null);
    formframe::image::Image::new(1, 1)
        .save(&dir.join("small.png"))
        .unwrap();
    assert!(
        review(dir, "base.png", "small.png", false)
            .get("error")
            .as_str()
            .contains("dimensions")
    );
    img.save(&dir.join("rgb_0009.png")).unwrap();
    img.save(&dir.join("rgb_0011.png")).unwrap();
    assert!(
        review(dir, "base.png", ".", false)
            .get("error")
            .as_str()
            .contains("gap after frame 9")
    );
}
