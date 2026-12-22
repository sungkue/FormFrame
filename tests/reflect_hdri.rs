//! The real GPU path, without external fixtures. The mirror must keep the left/right
//! orientation and clip a green box between the virtual camera and the red box.
mod common;
use common::{
    TempDir, esc_path, extract_str,
    glb::{PbrMat, SceneGlbBuilder, build_glb, push_f32, push_pad4, push_u16},
    png::{decode_stored_png_rgb, write_png_rgba},
    run_json,
};
use std::fs;

/// Planar antialiasing softens the textures of a wet floor only; a floor too rough to
/// reflect keeps its texture detail.
#[test]
fn planar_antialias_leaves_dry_rough_floor_textures_alone() {
    let tmp = TempDir::new("planar_aa_dry");
    let png = tmp.path().join("grain.png");
    let rgba: Vec<u8> = (0..64u32 * 64)
        .flat_map(|i| {
            let v = (i.wrapping_mul(2_654_435_761) >> 24) as u8;
            [v, v, v, 255]
        })
        .collect();
    write_png_rgba(&png, 64, 64, &rgba);
    let png = fs::read(&png).unwrap();

    let mut bin = Vec::new();
    let mut views = vec![
        push_f32(
            &mut bin,
            &[-5., 0., 3., 5., 0., 3., 5., 0., -3., -5., 0., -3.],
        ),
        push_f32(&mut bin, &[0., 1., 0.].repeat(4)),
        push_f32(&mut bin, &[0., 0., 10., 0., 10., 6., 0., 6.]),
        push_u16(&mut bin, &[0, 1, 2, 0, 2, 3]),
    ];
    let png_at = push_pad4(&mut bin);
    bin.extend_from_slice(&png);
    views.push((png_at, png.len()));
    push_pad4(&mut bin);
    let views = views
        .iter()
        .map(|(o, l)| format!(r#"{{"buffer":0,"byteOffset":{o},"byteLength":{l}}}"#))
        .collect::<Vec<_>>()
        .join(",");

    let render = |name: &str, rough: f64, extra: &str| {
        let model = tmp.path().join(format!("floor_{rough}.glb"));
        let doc = format!(
            r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],
            "nodes":[{{"name":"Floor","mesh":0}}],"buffers":[{{"byteLength":{}}}],"bufferViews":[{views}],
            "accessors":[{{"bufferView":0,"componentType":5126,"count":4,"type":"VEC3","min":[-5,0,-3],"max":[5,0,3]}},
              {{"bufferView":1,"componentType":5126,"count":4,"type":"VEC3"}},
              {{"bufferView":2,"componentType":5126,"count":4,"type":"VEC2"}},
              {{"bufferView":3,"componentType":5123,"count":6,"type":"SCALAR"}}],
            "images":[{{"bufferView":4,"mimeType":"image/png"}}],"textures":[{{"source":0}}],
            "materials":[{{"name":"Floor","pbrMetallicRoughness":{{"baseColorTexture":{{"index":0}},"metallicFactor":0,"roughnessFactor":{rough}}}}}],
            "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0,"NORMAL":1,"TEXCOORD_0":2}},"indices":3,"material":0}}]}}]}}"#,
            bin.len()
        );
        fs::write(&model, build_glb(&doc, &bin)).unwrap();
        let out = tmp.path().join(format!("{name}.png"));
        let report = run_json(&format!(
            r#"{{"op":"shot","model":"{}","renderer":"auto","frame":0,
            "width":128,"height":128,"floor":false,"pbr":true,"tonemap":true,
            "camera":{{"pos":[0,1.2,4],"target":[0,0,0],"fov_deg":52}},
            {extra}"output":"{}"}}"#,
            esc_path(&model),
            esc_path(&out)
        ));
        (report, decode_stored_png_rgb(&out).2)
    };
    // planar_reflection fails without a GPU, so probe with a plain shot.
    if extract_str(&render("probe", 0.9, "").0, "renderer") != Some("gpu") {
        common::gpu_skip("Skip planar antialias GPU test on CPU fallback");
        return;
    }
    let off = r#""planar_reflection":{"y":0},"#;
    let on = r#""planar_reflection":{"y":0,"antialias":true},"#;
    assert!(
        render("dry_off", 0.9, off).1 == render("dry_on", 0.9, on).1,
        "dry floor texture was filtered"
    );
    assert!(
        render("wet_off", 0.08, off).1 != render("wet_on", 0.08, on).1,
        "wet floor lost its filtering"
    );
}

#[test]
fn mirror_and_hdri_affect_their_own_surfaces_and_do_not_leak_into_the_next_shot() {
    let tmp = TempDir::new("mirror_hdri");
    let model = tmp.path().join("scene.glb");
    let mut scene = SceneGlbBuilder::new();
    scene.add_box(
        [0., -0.05, 0.],
        [10., 0.1, 7.],
        &PbrMat::new("mirror", [0.85; 3], 1., 0.08),
    );
    for (x, name, color) in [(-0.65, "red", [0.9, 0., 0.]), (0.65, "grey", [0.25; 3])] {
        scene.add_box(
            [x, 0.76, 0.],
            [0.8, 1.1, 0.32],
            &PbrMat::new(name, color, 0., 0.8),
        );
    }
    scene.add_box(
        [-0.2, -0.6, 2.8],
        [0.6, 0.6, 0.2],
        &PbrMat::new("underwater", [0., 1., 0.], 0., 0.8),
    );
    for (x, name, rough) in [(-1.9, "gloss", 0.05), (1.9, "matte", 0.6)] {
        scene.add_box(
            [x, 0.005, -1.7],
            [1.2, 0.01, 2.5],
            &PbrMat::new(name, [0.; 3], 0., rough),
        );
    }
    fs::write(&model, scene.build()).unwrap();
    let path = tmp.path().join("blue.hdr");
    let mut rgbe = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 2 +X 4\n".to_vec();
    rgbe.extend([0, 0, 192, 130].repeat(8));
    fs::write(&path, rgbe).unwrap();

    let render_at = |name: &str, renderer: &str, extra: &str, x: f64| {
        let out = tmp.path().join(format!("{name}.png"));
        let report = run_json(&format!(
            r#"{{"op":"shot","model":"{}","renderer":"{renderer}","frame":0,
            "width":128,"height":128,"floor":false,"pbr":true,"tonemap":true,
            "camera":{{"pos":[{x},1.2,4],"target":[0,0,0],"fov_deg":52}},
            {extra}"output":"{}"}}"#,
            esc_path(&model),
            esc_path(&out)
        ));
        (report, decode_stored_png_rgb(&out).2)
    };
    let render = |name, renderer, extra: &str| render_at(name, renderer, extra, 0.);
    let (report, plain) = render("default", "auto", "");
    if extract_str(&report, "renderer") != Some("gpu") {
        common::gpu_skip("Skip planar and HDRI GPU test on CPU fallback");
        return;
    }

    let mirror = r#""planar_reflection":{"y":0,"scale":1},"#;
    let hdri = |background: bool| {
        format!(
            r#""hdri":{{"path":"{}","background":{background}}},"#,
            esc_path(&path)
        )
    };
    let reflected = render("reflected", "gpu", mirror).1;
    // A flat, fully metallic receiver has no diffuse film darkening. At this
    // cutoff both passes have full mirror weight, even as the camera moves.
    let wet = r#""planar_reflection":{"scale":1,"wet_film":true,"roughness_cutoff":0.8},"#;
    for x in [-0.7, 0.7] {
        let dry_view = render_at(&format!("dry{x}"), "gpu", mirror, x).1;
        let wet_view = render_at(&format!("wet{x}"), "gpu", wet, x).1;
        let region = 75 * 128..106 * 128;
        let changed = dry_view[region.clone()]
            .iter()
            .zip(&wet_view[region])
            .filter(|(a, b)| a[0].abs_diff(b[0]) > 2)
            .count();
        assert_eq!(changed, 0, "wet film displaced the reflection at eye x={x}");
    }
    let options = r#""planar_reflection":{"y":0,"scale":1,"antialias":true,"stretch":4},"#;
    let stretched = render("stretched", "gpu", options).1;
    assert_eq!(reflected, render("reset_mirror", "gpu", mirror).1);
    let lit = render("lit", "gpu", &hdri(false)).1;
    let both = render("both", "gpu", &format!("{mirror}{}", hdri(true))).1;
    // Projected centres (128 square, 52 degrees): red box, grey box and the red box reflected across y=0.
    let red = 40 * 128 + 42;
    let grey = 40 * 128 + 86;
    let reflection = 86 * 128 + 44;
    let sky = 8 * 128 + 8;
    let warmth = |p: [u8; 3]| i16::from(p[0]) - i16::from(p[1]);
    assert!(warmth(plain[red]) > 30, "fixture {:?}", plain[red]);
    assert_eq!(plain[red], reflected[red]);
    assert_eq!(stretched[red], reflected[red]);
    // The red box's reflection should spread beyond its original edges.
    let spread = (70..115)
        .map(|y| y * 128 + 44)
        .filter(|&i| warmth(stretched[i]) > warmth(reflected[i]) + 2)
        .count();
    assert!(spread >= 2, "insufficient reflection spread: {spread}");
    for image in [&reflected, &both] {
        assert!(
            warmth(image[reflection]) > warmth(plain[reflection]) + 25,
            "reflected {:?}, default {:?}",
            image[reflection],
            plain[reflection]
        );
    }
    assert_eq!(lit[sky], plain[sky]);
    assert!(
        lit[grey][2] > plain[grey][2].saturating_add(10),
        "grey {:?} -> {:?}",
        plain[grey],
        lit[grey]
    );
    assert!(
        both[sky][2] > both[sky][0].saturating_add(80),
        "sky {:?}",
        both[sky]
    );
    assert!(
        plain == render("reset", "gpu", "").1,
        "state leaked across shots"
    );

    // Black dielectric strips at equal grazing angles, red horizon under a blue sky.
    // The rough strip should reflect less light and favour the upper hemisphere.
    let dusk = tmp.path().join("dusk.hdr");
    let mut rgbe = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 64 +X 128\n".to_vec();
    rgbe.extend([0, 0, 192, 129].repeat(24 * 128));
    rgbe.extend([192, 0, 0, 129].repeat(40 * 128));
    fs::write(&dusk, rgbe).unwrap();
    let extra = format!(
        r#""default_lights":false,"hdri":{{"path":"{}","background":false}},"#,
        esc_path(&dusk)
    );
    let strips = render("strips", "gpu", &extra).1;
    let gloss = strips[52 * 128 + 20];
    let matte = strips[52 * 128 + 107];
    assert!(
        gloss[0] > matte[0].saturating_add(40) && matte[2] > matte[0],
        "gloss {gloss:?}, matte {matte:?}"
    );
}
