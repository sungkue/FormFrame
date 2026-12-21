mod common;
use common::{
    TempDir, esc_path, extract_str,
    glb::{PbrMat, SceneGlbBuilder},
    png::decode_stored_png_rgb,
    run_json, run_json_res,
};

#[test]
fn point_glow_obeys_depth_and_leaves_no_residue() {
    let tmp = TempDir::new("point_glow");
    let model = tmp.path().join("wall.glb");
    let mut scene = SceneGlbBuilder::new();
    scene.add_box(
        [0., 0., 0.],
        [6., 6., 0.2],
        &PbrMat::new("wall", [0.02; 3], 0., 0.95),
    );
    std::fs::write(&model, scene.build()).unwrap();
    let request = |renderer: &str, z: i32, gain: i32| {
        let image = tmp.path().join(format!("{renderer}-{z}-{gain}.png"));
        let job = format!(
            r#"{{"op":"shot","model":"{}","renderer":"{renderer}","frame":0,
            "width":128,"height":128,"floor":false,"pbr":true,
            "camera":{{"pos":[0,0,4],"target":[0,0,0],"fov_deg":52}},
            "point_lights":[{{"pos":[0,0,{z}],"color":[1,0,0],"intensity":0,
              "glow":{{"radius":0.9,"intensity":{gain}}}}}],"output":"{}"}}"#,
            esc_path(&model),
            esc_path(&image)
        );
        (job, image)
    };
    let (ok, out, err) = run_json_res(&request("cpu", 1, 1).0);
    assert!(!ok && format!("{out}{err}").contains("point_lights.glow"));
    let render = |z, gain| {
        let (job, image) = request("gpu", z, gain);
        let report = run_json(&job);
        assert_eq!(extract_str(&report, "renderer"), Some("gpu"));
        decode_stored_png_rgb(&image).2
    };
    let (probe, _) = request("auto", 1, 0);
    let (ok, out, err) = run_json_res(&probe);
    if !ok && (out.contains("requires GPU") || err.contains("requires GPU")) {
        eprintln!("No GPU available");
        return;
    }
    assert!(ok, "{out} {err}");
    let off = render(1, 0);
    let lit = render(1, 1);
    let hidden = render(-1, 1);
    let center = 64 * 128 + 64;
    assert!(
        lit[center][0] > off[center][0].saturating_add(50),
        "{:?} vs {:?}",
        lit[center],
        off[center]
    );
    assert_eq!(off[center], hidden[center]);
    assert_eq!(off[0], lit[0]);
}

#[test]
fn planar_receiver_reflects_only_visible_glow() {
    let tmp = TempDir::new("mirror_glow");
    let model = tmp.path().join("floor.glb");
    let mut scene = SceneGlbBuilder::new();
    scene.add_box(
        [0., -0.1, 0.],
        [12., 0.2, 12.],
        &PbrMat::new("floor", [0.047; 3], 0., 0.06),
    );
    scene.add_box(
        [0., 1., -1.],
        [6., 2., 0.1],
        &PbrMat::new("wall", [0.02; 3], 0., 0.95),
    );
    std::fs::write(&model, scene.build()).unwrap();
    let render = |z: i32, gain: i32| {
        let image = tmp.path().join(format!("floor-{z}-{gain}.png"));
        let job = format!(
            r#"{{"op":"shot","model":"{}","renderer":"gpu","frame":0,
            "width":160,"height":160,"floor":false,"pbr":true,
            "camera":{{"pos":[0,1,5],"target":[0,0,0],"fov_deg":60}},
            "planar_reflection":{{"y":0,"stretch":1,"scale":1,"wet_film":true}},
            "point_lights":[{{"pos":[0,1,{z}],"color":[1,0,0],"intensity":0,
              "glow":{{"radius":0.6,"intensity":{gain}}}}}],"output":"{}"}}"#,
            esc_path(&model),
            esc_path(&image)
        );
        let (ok, out, err) = run_json_res(&job);
        // Explicit GPU requests fail at device setup before the feature checks used by auto.
        if gain == 0
            && !ok
            && extract_str(&out, "error")
                .is_some_and(|e| e.starts_with("GPU renderer unavailable: "))
        {
            assert!(!image.exists());
            common::gpu_skip(format!("No GPU for planar glow: {out}"));
            return None;
        }
        assert!(ok, "{out} {err}");
        assert_eq!(extract_str(&out, "renderer"), Some("gpu"));
        Some(decode_stored_png_rgb(&image).2)
    };
    let Some(off) = render(0, 0) else { return };
    let lit = render(0, 3).unwrap();
    let hidden = render(-2, 3).unwrap();
    // The light itself is above the centre line. Only its reflection reaches these pixels.
    let floor = 90 * 160..130 * 160;
    assert!(
        floor
            .clone()
            .any(|i| lit[i][0] > off[i][0].saturating_add(15))
    );
    assert!(off[floor.clone()] == hidden[floor]);
}
