mod common;
use common::{
    TempDir,
    glb::build_glb,
    json::{Val, parse_json},
    run_cli,
};
use std::fs;

#[test]
fn separates_contact_drift_flight_camera_and_render_clock_without_editing() {
    let work = TempDir::new("beats");
    let dir = work.path();
    let doc = r#"{"asset":{"version":"2.0"},"nodes":[{"name":"toe"}],
    "buffers":[{"byteLength":48}],
    "bufferViews":[{"buffer":0,"byteLength":12},{"buffer":0,"byteOffset":12,"byteLength":36}],
    "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"SCALAR"},{"bufferView":1,"componentType":5126,"count":3,"type":"VEC3"}],
    "animations":[{"name":"hop","channels":[{"sampler":0,"target":{"node":0,"path":"translation"}}],"samplers":[{"input":0,"output":1}]}]}"#;
    let bin = [0f32, 0.5, 1., 0., 0., 0., 0., 0.625, 0.5, 0., 0., 1.]
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect::<Vec<_>>();
    let glb = build_glb(doc, &bin);
    fs::write(dir.join("a.glb"), &glb).unwrap();
    for name in ["clean", "fx"] {
        fs::create_dir(dir.join(name)).unwrap();
        for f in 0..3 {
            let mut image = formframe::image::Image::new(2, 1);
            image.rgb.fill(if name == "fx" && f == 2 { 200 } else { 0 });
            image
                .save(&dir.join(format!("{name}/rgb_{f:04}.png")))
                .unwrap();
        }
    }
    let job = r#"{"model":"a.glb","meters_per_unit":2,"fps":2,"view_deg":[0,0],"beats":[{"clip":"hop","track":["toe"],"range":[0,2],"hit_f":1,"flight":["toe",0,2,10],"plants":[["toe",0,1]],"vfx":["clean","fx"]}]}"#;
    let run = |s: &str, ok| {
        fs::write(dir.join("job.json"), s).unwrap();
        let output = run_cli(
            &["tool", "beat-review", "job.json", "--json"],
            None,
            Some(dir),
        );
        let text = String::from_utf8(output.stdout).unwrap();
        assert_eq!(output.status.success(), ok, "{text}");
        parse_json(&text)
    };
    let result = run(job, true);
    let row = &result.get("beats").as_arr()[0];
    assert_eq!(
        row.get("plants"),
        &parse_json(r#"[["toe",0,1,100,1,125,1]]"#)
    );
    assert_eq!(row.get("flight").get("max_error_cm").as_f64(), 0.);
    assert_eq!(row.get("tracks").as_arr()[0].as_arr()[2].as_f64(), 2.5);
    assert_eq!(row.get("tracks").as_arr()[0].as_arr()[5].as_f64(), 10.);
    assert_eq!(row.get("vfx").get("peak_minus_hit_f").as_f64(), 1.);
    assert_eq!(row.get("vfx").get("cover_at_hit").as_f64(), 0.);
    let pinned = run(
        &job.replace(r#""model":"#, r#""pin_xz":"toe","model":"#)
            .replace(r#""fx""#, r#""clean""#)
            .replace(",2,10]", ",2,8]"),
        true,
    );
    let p = &pinned.get("beats").as_arr()[0];
    assert_eq!(p.get("plants").as_arr()[0].as_arr()[3].as_f64(), 0.);
    assert_eq!(p.get("flight").get("max_error_cm").as_f64(), 25.);
    assert_eq!(p.get("vfx").get("peak_f"), &Val::Null);
    for bad in [
        job.replace("hit_f", "hit"),
        job.replace("[0,2]", "[0,3]"),
        job.replace("toe", "missing"),
        job.replace("0,2,10", "0,1,10"),
        job.replace("[0,2]", "[1,2]").replace("0,2,10", "1,2,10"),
    ] {
        assert_ne!(run(&bad, false).get("error"), &Val::Null);
    }
    assert_eq!(fs::read(dir.join("a.glb")).unwrap(), glb);
}
