mod common;
use common::{
    TempDir, esc_path, extract_str,
    glb::{PbrMat, SceneGlbBuilder},
    png::decode_stored_png_rgb,
    run_json,
};

/// A water film absorbs only light scattered by the substrate.
#[test]
fn wet_film_darkens_diffuse_but_not_highlights_or_emission() {
    let tmp = TempDir::new("wet_film_energy");
    let model = tmp.path().join("floor.glb");
    let mut scene = SceneGlbBuilder::new();
    // Smooth enough that the mirror has full weight with and without the film.
    scene.add_box(
        [0., -0.1, 0.],
        [12., 0.2, 12.],
        &PbrMat::new("floor", [0.5; 3], 0., 0.06),
    );
    std::fs::write(&model, scene.build()).unwrap();
    let render = |renderer: &str, material: &str, wet: bool| {
        let name = format!("{renderer}-{}-{wet}.png", material.len());
        let image = tmp.path().join(name);
        let report = run_json(&format!(
            r#"{{"op":"shot","model":"{}","renderer":"{renderer}","frame":0,
            "width":160,"height":160,"floor":false,"pbr":true,"tonemap":true,
            "camera":{{"pos":[0,1,5],"target":[0,0,0],"fov_deg":60}},
            "point_lights":[{{"pos":[0,1,0],"color":[0,1,0],"intensity":2,"range":12}}],
            "material_overrides":[{{"match":"*",{material}}}],
            {}"output":"{}"}}"#,
            esc_path(&model),
            if renderer == "gpu" {
                format!(r#""planar_reflection":{{"y":0,"scale":1,"wet_film":{wet}}},"#)
            } else {
                String::new()
            },
            esc_path(&image)
        ));
        let pixels = decode_stored_png_rgb(&image).2;
        (report, pixels[90 * 160..130 * 160].to_vec())
    };
    let grey = r#""color":[0.5,0.5,0.5]"#;
    if extract_str(&render("auto", grey, false).0, "renderer") != Some("gpu") {
        common::gpu_skip("Skip wet film GPU test on CPU fallback");
        return;
    }

    // A black dielectric scatters nothing, so highlight, emission and reflection must survive.
    let black = r#""color":[0,0,0],"emissive":[0.1,0.1,0.1]"#;
    let dry = render("gpu", black, false).1;
    let wet = render("gpu", black, true).1;
    assert!(
        dry.iter().any(|p| p[1] > p[0].saturating_add(15)),
        "fixture has no green light highlight"
    );
    let worst = dry
        .iter()
        .zip(&wet)
        .flat_map(|(a, b)| (0..3).map(move |c| a[c].abs_diff(b[c])))
        .max()
        .unwrap();
    assert!(worst <= 2, "film changed non-diffuse light by {worst}");

    let sum = |pixels: &[[u8; 3]]| pixels.iter().flatten().map(|&c| u64::from(c)).sum::<u64>();
    let dry = sum(&render("gpu", grey, false).1);
    let wet = sum(&render("gpu", grey, true).1);
    assert!(wet < dry, "film did not darken diffuse: {dry} -> {wet}");
}

/// Light the film reflects at grazing angles never reaches the substrate, whatever the streak length.
#[test]
fn wet_film_blocks_grazing_diffuse_without_stretch() {
    let tmp = TempDir::new("wet_film_grazing");
    let model = tmp.path().join("floor.glb");
    let mut scene = SceneGlbBuilder::new();
    scene.add_box(
        [0., -0.1, 0.],
        [12., 0.2, 12.],
        &PbrMat::new("floor", [0.5; 3], 0., 0.06),
    );
    std::fs::write(&model, scene.build()).unwrap();
    let render = |renderer: &str, color: f64, stretch: u32| {
        let image = tmp.path().join(format!("{renderer}-{color}-{stretch}.png"));
        let plane = if renderer == "gpu" {
            format!(
                r#""planar_reflection":{{"y":0,"scale":1,"wet_film":true,"stretch":{stretch}}},"#
            )
        } else {
            String::new()
        };
        let report = run_json(&format!(
            r#"{{"op":"shot","model":"{}","renderer":"{renderer}","frame":0,
            "width":160,"height":160,"floor":false,"pbr":true,"tonemap":true,
            "camera":{{"pos":[0,0.4,4],"target":[0,0,0],"fov_deg":10}},
            "material_overrides":[{{"match":"*","color":[{color},{color},{color}]}}],
            {plane}"output":"{}"}}"#,
            esc_path(&model),
            esc_path(&image)
        ));
        let pixels = decode_stored_png_rgb(&image).2;
        let sum = pixels[80 * 160..120 * 160]
            .iter()
            .flatten()
            .map(|&c| i64::from(c))
            .sum::<i64>();
        (report, sum)
    };
    if extract_str(&render("auto", 0.5, 0).0, "renderer") != Some("gpu") {
        common::gpu_skip("Skip wet film grazing GPU test on CPU fallback");
        return;
    }
    // The black floor holds only the reflection, so the difference is the diffuse share.
    let diffuse = |stretch| render("gpu", 0.5, stretch).1 - render("gpu", 0., stretch).1;
    let (plain, streaked) = (diffuse(0), diffuse(1));
    assert!(streaked > 0, "fixture has no diffuse light");
    assert!(
        plain * 100 < streaked * 115,
        "film passes reflected light to the substrate: {plain} vs {streaked}"
    );
}
