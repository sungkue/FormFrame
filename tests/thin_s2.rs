//! Film and lights report what the engine picked (`adjusted`): the shading path a field implied, the optical depth
//! cap an atmosphere reaches, the automatic floor. Caps that only changed the look are open.
mod common;

use common::{
    TempDir,
    glb::{PbrMat, SceneGlbBuilder},
    json::{Val, parse_json},
    run_cli,
};
use std::{fs, path::Path};

/// The whole response (`result`, `adjusted`), or the error text.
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
        Err(stdout + &String::from_utf8_lossy(&out.stderr))
    }
}

/// One CPU frame of a 1 m box at `z` m ahead of a camera at the origin; `fields` start with a comma.
fn shot(dir: &Path, name: &str, z: f64, fields: &str) -> Result<Val, String> {
    let mut glb = SceneGlbBuilder::new();
    glb.add_box(
        [0.0, 0.0, 0.0],
        [1.0, 1.0, 1.0],
        &PbrMat::new("hull", [0.8, 0.2, 0.15], 0.0, 0.6),
    );
    fs::write(dir.join("box.glb"), glb.build()).unwrap();
    submit(
        dir,
        &format!(
            r#"{{"op":"shot","renderer":"cpu","frame":0,"width":32,"height":18,
            "actors":[{{"model":"box.glb","offset":[0,0,{z}]}}],
            "camera":{{"pos":[0,0,0],"target":[0,0,-1],"fov_deg":30}}{fields},
            "output":"{name}.png"}}"#
        ),
    )
}

/// The `adjusted` row for `field` and `why` (a field can have rows for several reasons).
fn row<'a>(response: &'a Val, field: &str, why: &str) -> Option<&'a Val> {
    response
        .get("adjusted")
        .as_arr_or_empty()
        .iter()
        .find(|r| r.get("field").as_str() == field && r.get("why").as_str() == why)
}

#[test]
fn a_field_that_implies_pbr_reports_the_shading_path() {
    let tmp = TempDir::new("thin_s2_pbr");
    let r = shot(tmp.path(), "vig", -4.0, r#","vignette":0.3"#).unwrap();
    let pbr = row(&r, "pbr", "implied_by_vignette").unwrap_or_else(|| panic!("{r:?}"));
    assert_eq!(*pbr.get("got"), Val::Null, "{r:?}");
    assert_eq!(*pbr.get("used"), Val::Bool(true), "{r:?}");
    let pbr_rows = |v: &Val| {
        v.get("adjusted")
            .as_arr_or_empty()
            .iter()
            .filter(|r| r.get("field").as_str() == "pbr")
            .count()
    };

    // nothing that implies it: nothing reported
    let plain = shot(tmp.path(), "plain", -4.0, "").unwrap();
    assert_eq!(pbr_rows(&plain), 0, "{plain:?}");

    // the caller decides: an explicit pbr is not reported, and pbr false next to a PBR-only field is refused
    let own = shot(tmp.path(), "own", -4.0, r#","vignette":0.3,"pbr":true"#).unwrap();
    assert_eq!(pbr_rows(&own), 0, "{own:?}");
    let err = shot(tmp.path(), "conflict", -4.0, r#","vignette":0.3,"pbr":false"#).unwrap_err();
    assert!(err.contains("pbr false") && err.contains("vignette"), "{err}");

    // pbr false under quality high renders on the legacy path with high's shadows, SSAO and bloom
    let legacy = shot(tmp.path(), "legacy", -4.0, r#","quality":"high","pbr":false"#).unwrap();
    assert_eq!(pbr_rows(&legacy), 0, "{legacy:?}");
    assert_eq!(legacy.get("result").get("outputs").as_arr().len(), 1, "{legacy:?}");
}

#[test]
fn dense_haze_is_accepted_and_its_optical_depth_cap_is_reported() {
    let tmp = TempDir::new("thin_s2_haze");
    // 0.2 per metre over ~90 m is an optical depth far past the per-pixel cap of 8
    let r = shot(tmp.path(), "haze", -90.0, r#","atmosphere":{"haze_density":0.2}"#).unwrap();
    let cap = row(&r, "atmosphere", "optical_depth_cap").unwrap_or_else(|| panic!("{r:?}"));
    assert!(cap.get("got").as_f64() > 8.0, "{r:?}");
    assert_eq!(cap.get("used").as_f64(), 8.0, "{r:?}");
}

#[test]
fn the_automatic_floor_is_reported() {
    let tmp = TempDir::new("thin_s2_floor");
    // balanced turns shadows on with studio lighting, which adds a floor at the scene's lowest point
    let r = shot(tmp.path(), "floor", -4.0, r#","quality":"balanced""#).unwrap();
    let why = "shadows_with_studio_or_dramatic_lighting";
    let floor = row(&r, "floor", why).unwrap_or_else(|| panic!("{r:?}"));
    assert_eq!(*floor.get("got"), Val::Null, "{r:?}");
    // the box spans y -0.5..0.5
    assert!((floor.get("used").as_f64() + 0.5).abs() < 0.05, "{r:?}");

    // a floor the job asks for is not the engine's choice
    let own = shot(tmp.path(), "own_floor", -4.0, r#","quality":"balanced","floor":true"#).unwrap();
    assert!(row(&own, "floor", why).is_none(), "{own:?}");
}
