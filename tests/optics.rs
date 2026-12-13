mod common;

use common::{TempDir, png::decode_stored_png_rgb, run_cli};
use formframe::json::{J, nums, parse, st};

#[test]
fn optics_refracts_the_scene_and_rejects_unsupported_backends() {
    let dir = TempDir::new("scene_glass");
    let run = |job: &str| {
        run_cli(
            &["submit", "--standalone", "--json", "-"],
            Some(job),
            Some(dir.path()),
        )
    };
    let submit = |job: &str| {
        let result = run(job);
        assert!(
            result.status.success(),
            "{} {}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
    };
    submit(
        r#"{"op":"make-model","parts":{"box":{"mat":"steel","box":{"size":[1,1,1]}}},"output":"cube.glb"}"#,
    );
    let scene = r#"{"op":"shot","renderer":"cpu","frame":0,"width":96,"height":96,"floor":false,"shadows":false,"camera":{"pos":[0,0,4],"target":[0,0,0]},"actors":[{"model":"cube.glb","clip":"@rest"},{"model":"cube.glb","clip":"@rest","offset":[0.3,0,-1.6]}],"material_overrides":[{"actor":0,"match":"*","color":[1,1,1],"shader":"glass"},{"actor":1,"match":"*","emissive":[1,0,0]}],"output":"out.png"}"#;
    let job = |name: &str, opt: &str| {
        scene
            .replace("out.png", &format!("{name}.png"))
            .replace(r#""shader":"glass""#, &format!(r#""shader":"glass"{opt}"#))
    };
    let render = |name: &str, opt: &str| {
        submit(&job(name, opt));
        decode_stored_png_rgb(&dir.path().join(format!("{name}.png"))).2
    };
    let old = render("old", "");
    assert_eq!(old, render("off", r#","optics":false"#));
    let clear = render("clear", r#","optics":{"ior":1}"#);
    let red = clear[48 * 96 + 48];
    assert!(red[0] > red[1] && red[0] > red[2], "{red:?}");
    let behind = job("green", r#","optics":{"ior":1}"#)
        .replace(r#""emissive":[1,0,0]"#, r#""emissive":[0,1,0]"#);
    submit(&behind);
    let green = decode_stored_png_rgb(&dir.path().join("green.png")).2[48 * 96 + 48];
    assert!(green[1] > green[0] && green[1] > green[2], "{green:?}");
    let thin = render("thin", r#","optics":true"#);
    submit(&job("auto", r#","optics":true"#).replace(r#""cpu""#, r#""auto""#));
    assert_eq!(thin, decode_stored_png_rgb(&dir.path().join("auto.png")).2);
    let thick = render("thick", r#","optics":{"thickness_m":0.7}"#);
    assert_ne!(thin, thick);
    let cube = std::fs::read(dir.path().join("cube.glb")).unwrap();
    let end = 20 + u32::from_le_bytes(cube[12..16].try_into().unwrap()) as usize;
    let mut doc = parse(&cube[20..end]).unwrap();
    for (name, mode, alpha, visible) in [
        ("opaque", "OPAQUE", 0., true),
        ("masked", "MASK", 0.75, true),
        ("cut", "MASK", 0.25, false),
        ("blend", "BLEND", 0., false),
    ] {
        let J::Arr(mats) = &mut doc["materials"] else {
            panic!("cube materials")
        };
        mats[0]["alphaMode"] = st(mode);
        mats[0]["pbrMetallicRoughness"]["baseColorFactor"] = nums([1., 1., 1., alpha]);
        let model = format!("{name}.glb");
        std::fs::write(
            dir.path().join(&model),
            common::glb::build_glb(&doc.dump(), &cube[end + 8..]),
        )
        .unwrap();
        submit(&job(name, r#","optics":{"thickness_m":0.7}"#).replacen("cube.glb", &model, 1));
        let pixels = decode_stored_png_rgb(&dir.path().join(format!("{name}.png"))).2;
        assert_eq!(pixels == thick, visible, "{mode} alpha={alpha}");
    }
    assert_ne!(
        thick,
        render("prism", r#","optics":{"thickness_m":0.7,"dispersion":0.1}"#)
    );
    assert_ne!(thin, render("coated", r#","optics":{"film_nm":310}"#));
    for invalid in [
        job("gpu", r#","optics":true"#).replace(r#""cpu""#, r#""gpu""#),
        job("range", r#","optics":{"ior":1,"dispersion":0.5}"#),
    ] {
        let error = run(&invalid);
        assert!(!error.status.success());
        assert!(String::from_utf8_lossy(&error.stdout).contains("optics"));
    }
}
