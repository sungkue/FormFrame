//! Integration tests for Phase 3 Workstream 1:
//! - DualClock hitstop hold with `time_scale_keys` (actor pose held while camera track advances)
//! - `pt_export` `--inspect` & FFT1/FFT2 static scene parity through `StaticSceneIR`

mod common;

use common::glb::{Gltf, build_glb, closed_box_data};
use common::json::parse_json;
use std::fs;

fn write_moving_box_glb(path: &std::path::Path) {
    let (pos, nrm, idx, lo, hi) = closed_box_data([-0.5, 0.0, -0.5], [0.5, 1.0, 0.5]);
    let mut g = Gltf {
        bin: Vec::new(),
        bvs: Vec::new(),
        accs: Vec::new(),
    };
    let p = g.f32s(&pos, "VEC3", 8, Some((lo, hi)));
    let n = g.f32s(&nrm, "VEC3", 8, None);
    let i = g.u16s(&idx, "SCALAR", idx.len());
    let times = g.f32s(&[0.0, 1.0], "SCALAR", 2, None);
    let trans = g.f32s(&[0.0, 0.0, 0.0, 4.0, 0.0, 0.0], "VEC3", 2, None);
    let doc = format!(
        r#"{{
            "asset": {{"version": "2.0"}},
            "scene": 0,
            "scenes": [{{"nodes": [0]}}],
            "nodes": [{{"name": "box", "mesh": 0}}],
            "materials": [{{"name": "mat_box", "pbrMetallicRoughness": {{"baseColorFactor": [0.4, 0.6, 0.8, 1.0], "roughnessFactor": 0.5}}}}],
            "meshes": [{{"name": "box_mesh", "primitives": [{{"attributes": {{"POSITION": {p}, "NORMAL": {n}}}, "indices": {i}, "material": 0}}]}}],
            "animations": [{{
                "name": "slide",
                "samplers": [{{"input": {times}, "output": {trans}, "interpolation": "LINEAR"}}],
                "channels": [{{"sampler": 0, "target": {{"node": 0, "path": "translation"}}}}]
            }}],
            "buffers": [{{"byteLength": {}}}],
            "bufferViews": [{}],
            "accessors": [{}]
        }}"#,
        g.bin.len(),
        g.bvs.join(","),
        g.accs.join(","),
    );
    fs::write(path, build_glb(&doc, &g.bin)).unwrap();
}

#[test]
fn dual_clock_holds_actor_during_hitstop_while_camera_advances() {
    let tmp = common::TempDir::new("p3_dual_clock");
    let model = tmp.path().join("box.glb");
    write_moving_box_glb(&model);
    let traj = tmp.path().join("traj.json");
    let job = format!(
        r#"{{
            "op": "shot",
            "model": "box.glb",
            "output": "out.mp4",
            "beats": [{{"t0": 0, "t1": 1, "clip": "@rest", "from": [0, 0, 0, 0], "to": [4, 0, 0, 0]}}],
            "fps": 30,
            "start_frame": 0,
            "end_frame": 18,
            "width": 64,
            "height": 64,
            "dry_run": true,
            "trajectory_out": "{}",
            "hitstops": [{{"t": 0.2, "duration_s": 0.2}}],
            "time_scale_keys": [
                {{"t": 0.0, "scale": 1.0, "curve": "linear"}},
                {{"t": 1.0, "scale": 2.0, "curve": "linear"}}
            ],
            "camera_keys": [
                {{"frame": 0, "pos": [0.0, 1.0, 6.0], "target": [0.0, 0.5, 0.0]}},
                {{"frame": 18, "pos": [6.0, 1.0, 6.0], "target": [0.0, 0.5, 0.0]}}
            ]
        }}"#,
        traj.file_name().unwrap().to_str().unwrap()
    );
    let out = common::run_cli(
        &["submit", "--standalone", "--json", "-"],
        Some(&job),
        Some(tmp.path()),
    );
    assert!(
        out.status.success(),
        "stderr: {}\nstdout: {}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );
    let doc = parse_json(&fs::read_to_string(&traj).unwrap());
    let frames = doc.get("frames").as_arr();
    assert_eq!(frames.len(), 19);

    let cam_x = |f: usize| frames[f].get("camera").get("pos").as_arr()[0].as_f64();
    let actor_x = |f: usize| frames[f].get("actors").get("0").get("pos").as_arr()[0].as_f64();

    // Hitstop covers t in [0.2, 0.4] => frames 6..=12 at 30 fps.
    let cx6 = cam_x(6);
    let cx9 = cam_x(9);
    let cx12 = cam_x(12);
    assert!(
        cx9 > cx6,
        "camera should advance during hitstop: {cx6} -> {cx9}"
    );
    assert!(
        cx12 > cx9,
        "camera should continue advancing during hitstop: {cx9} -> {cx12}"
    );

    // Actor root moves before hitstop, holds bit-identically during hitstop, and resumes after.
    let ax0 = actor_x(0);
    let ax6 = actor_x(6);
    let ax9 = actor_x(9);
    let ax12 = actor_x(12);
    let ax15 = actor_x(15);
    assert!(
        ax6 > ax0,
        "actor should move before hitstop: {ax0} -> {ax6}"
    );
    assert_eq!(
        ax6.to_bits(),
        ax9.to_bits(),
        "actor pos held during hitstop"
    );
    assert_eq!(
        ax9.to_bits(),
        ax12.to_bits(),
        "actor pos held during hitstop"
    );
    assert!(
        ax15 > ax12,
        "actor should resume after hitstop: {ax12} -> {ax15}"
    );
}

#[test]
fn cpu_clouds_follow_world_time_during_a_speed_ramp() {
    let tmp = common::TempDir::new("p3_cloud_clock");
    write_moving_box_glb(&tmp.path().join("box.glb"));
    let render = |frame, scale| {
        let output = format!("sky_{frame}_{scale}.png");
        let job = format!(
            r#"{{"op":"shot","model":"box.glb","renderer":"cpu","output":"{output}",
            "frame":{frame},"fps":24,"width":64,"height":64,"floor":false,"pbr":true,
            "camera":{{"pos":[0,0,4],"target":[0,3,0]}},
            "atmosphere":{{"clouds":{{"coverage":0.65,"speed":60,"seed":1.7}}}},
            "time_scale_keys":[{{"t":0,"scale":{scale}}}]}}"#
        );
        common::run_cli_checked(tmp.path(), None, &job);
        fs::read(tmp.path().join(output)).unwrap()
    };
    let half_second = render(12, 1.0);
    assert!(
        half_second != render(24, 1.0),
        "fixture needs moving clouds"
    );
    assert!(
        half_second == render(24, 0.5),
        "clouds ignored time_scale_keys"
    );
}

#[test]
fn implicit_exposure_excludes_fixed_backdrops() {
    let tmp = common::TempDir::new("p3_backdrop_meter");
    write_moving_box_glb(&tmp.path().join("box.glb"));
    for code in [0, 255] {
        let job = format!(
            r#"{{"op":"shot","model":"box.glb","renderer":"cpu","output":"bg{code}.png",
            "frame":0,"width":96,"height":96,"floor":false,"pbr":true,"quality":"high",
            "camera":{{"pos":[0,0.5,9],"target":[0,0.5,0]}},
            "background":[{code},{code},{code}]}}"#
        );
        let doc = common::run_cli_checked(tmp.path(), None, &job);
        let meter = doc.get("result").get("auto").get("exposure").get("meter");
        let measured = meter.as_arr()[1].as_f64();
        assert!((0.25..=0.75).contains(&measured), "bg={code}, {meter:?}");
        let path = tmp.path().join(format!("bg{code}.png"));
        let (w, h, pixels) = common::png::decode_stored_png_rgb(&path);
        assert_eq!(pixels[0], [code; 3]);
        let center = pixels[h / 2 * w + w / 2];
        assert!((40..=230).contains(&center[1]), "bg={code}, {center:?}");
    }
}

#[test]
fn pt_export_inspect_static_scene_ir_parity() {
    let tmp = common::TempDir::new("p3_pt_static_ir");
    let model = tmp.path().join("box.glb");
    write_moving_box_glb(&model);
    let job_path = tmp.path().join("scene.json");
    fs::write(
        &job_path,
        r#"{
            "op": "shot",
            "model": "box.glb",
            "offset": [1.0, 0.0, 2.0],
            "instances": [
                {"model": "box.glb", "transforms": [{"pos": [2, 0, 0]}, {"pos": [4, 0, 0]}]}
            ]
        }"#,
    )
    .unwrap();
    let out = std::process::Command::new(common::bin())
        .args(["path", "--inspect"])
        .arg(&job_path)
        .current_dir(tmp.path())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr: {}\nstdout: {}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );
    let doc = parse_json(std::str::from_utf8(&out.stdout).unwrap());
    assert!(doc.get("supported").as_bool());
    // 1 actor box (8 verts, 12 tris) + 1 instance prototype box (8 verts, 12 tris)
    assert_eq!(doc.get("vertices").as_f64() as usize, 16);
    assert_eq!(doc.get("triangles").as_f64() as usize, 24);
    assert_eq!(doc.get("material_count").as_f64() as usize, 2);
}
