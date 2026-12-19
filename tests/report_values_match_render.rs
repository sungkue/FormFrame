#![allow(clippy::chunks_exact_to_as_chunks)]
//! Every value a shot reports (state_out, trajectory_out, camera_out, light_track_out,
//! events_out) is the value its frame was rendered with: a moving job renders and reports, and
//! a static job rebuilt only from the reported numbers renders the same pixels.
mod common;

use common::{
    TempDir, dist,
    fixtures::v3,
    glb::{PbrMat, SceneGlbBuilder},
    json::{Val, parse_json, parse_result},
    json_quote, mae_rgb,
    png::decode_stored_png_rgb,
    run_cli,
};
use std::{fs, path::Path};

fn submit(dir: &Path, job: &str) -> Val {
    let out = run_cli(
        &["submit", "--standalone", "--json", "-"],
        Some(job),
        Some(dir),
    );
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        out.status.success(),
        "formframe failed for {job}\nstdout: {stdout}\nstderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    parse_result(&stdout)
}

fn read(dir: &Path, name: &str) -> Val {
    parse_json(&fs::read_to_string(dir.join(name)).unwrap())
}

/// A reported value as JSON text, every digit kept.
fn text(v: &Val) -> String {
    match v {
        Val::Num(n) => format!("{n:?}"),
        Val::Str(s) => json_quote(s),
        Val::Arr(a) => format!("[{}]", a.iter().map(text).collect::<Vec<_>>().join(",")),
        other => panic!("unexpected reported value {other:?}"),
    }
}

fn pixels(path: &Path) -> Vec<u8> {
    decode_stored_png_rgb(path).2.concat()
}

const END: usize = 9;
const LOOK: &str = r#""op":"shot","renderer":"cpu","width":64,"height":48,"fps":24,"quality":"fast","lighting":"studio","floor":false"#;
const GATE: [f64; 3] = [0.48, 0.03, -0.2];
const RADIUS: f64 = 0.12;

/// An asymmetric two-colour prop, so any rotation error shows in the pixels.
fn write_prop(dir: &Path) {
    let mut glb = SceneGlbBuilder::new();
    glb.add_box(
        [0., 0.3, 0.],
        [0.6, 0.6, 0.3],
        &PbrMat::new("body", [0.8, 0.2, 0.15], 0., 0.7),
    );
    glb.add_box(
        [0.25, 0.75, 0.1],
        [0.2, 0.3, 0.5],
        &PbrMat::new("fin", [0.15, 0.4, 0.85], 0., 0.7),
    );
    fs::write(dir.join("prop.glb"), glb.build()).unwrap();
}

#[test]
fn state_events_and_trajectory_run_without_render_or_camera_out() {
    let tmp = TempDir::new("report_values_tracks_only");
    let dir = tmp.path();
    write_prop(dir);
    let res = submit(
        dir,
        &format!(
            r#"{{"op":"shot","passes":[],"fps":24,"start_frame":0,"end_frame":{END},
            "state_out":"state.json","events_out":"events.json","trajectory_out":"traj.json",
            "actors":[{{"model":"prop.glb","label":"prop",
              "beats":[{{"t0":0,"t1":0.5,"clip":"@rest","from":[0,0,0,0],"to":[0.6,0,0,0]}}]}}],
            "proximity_triggers":[{{"id":"gate","actor":"prop","pos":[0.6,0,0],"radius":0.1}}]}}"#
        ),
    );
    for (key, file) in [
        ("state_out", "state.json"),
        ("events_out", "events.json"),
        ("trajectory_out", "traj.json"),
    ] {
        assert!(res.get(key).as_str().ends_with(file), "{key}: {res:?}");
        assert!(dir.join(file).is_file(), "{file} written");
    }
    assert_eq!(res.get("passes").as_arr().len(), 0);
    let frames = read(dir, "traj.json").get("frames").as_arr().len();
    assert_eq!(frames, END + 1);
    // without a camera_out, light_track_out or framing_qa it still names what it needs
    let out = run_cli(
        &["submit", "--standalone", "--json", "-"],
        Some(r#"{"op":"shot","passes":[],"actors":[{"model":"prop.glb"}]}"#),
        Some(dir),
    );
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stdout);
    assert!(
        err.contains("state_out") && err.contains("trajectory_out"),
        "{err}"
    );
}

#[test]
fn reported_values_rebuild_the_rendered_frame() {
    let tmp = TempDir::new("report_values");
    let dir = tmp.path();
    write_prop(dir);

    // A moving prop (multi-axis rot_deg, non-uniform scale, a beat), a dollying camera with a fov
    // key, a keyed key light and a point light that a proximity trigger brightens. The camera
    // looks down -Z with +Y up, so light directions read the same in world and camera space.
    let moving = format!(
        r#"{{{LOOK},"output":"moving","format":"png_seq","start_frame":0,"end_frame":{END},
        "state_out":"state.json","trajectory_out":"traj.json","camera_out":"cam.json",
        "light_track_out":"light.json","events_out":"events.json",
        "actors":[{{"model":"prop.glb","label":"prop","offset":[0.2,0.1,0],"rot_deg":[20,35,-15],
          "scale":[1.3,0.8,1.1],"beats":[{{"t0":0,"t1":0.5,"clip":"@rest","from":[0,0,0,0],"to":[0.6,0,0,0]}}]}}],
        "camera_keys":[{{"frame":0,"pos":[0.4,0.5,4],"target":[0.4,0.5,0],"fov_deg":45}},
          {{"frame":12,"pos":[0.4,0.5,3],"target":[0.4,0.5,0],"fov_deg":35}}],
        "light_keys":[{{"frame":0,"key_intensity":1,"key_dir":[-0.5,0.75,0.45]}},
          {{"frame":12,"key_intensity":2,"key_dir":[0.6,0.6,0.5],"ambient":[0.1,0.12,0.15]}}],
        "point_lights":[{{"id":"lamp","pos":[0.8,1,0.8],"color":[1,0.8,0.6],"intensity":0.5,"range":4}}],
        "proximity_triggers":[{{"id":"gate","actor":"prop","pos":{GATE:?},"radius":{RADIUS},
          "actions":[{{"light_id":"lamp","intensity":3}}]}}]}}"#
    );
    submit(dir, &moving);

    let state = read(dir, "state.json");
    let traj = read(dir, "traj.json");
    let frames = traj.get("frames").as_arr();
    assert_eq!(frames.len(), END + 1);
    let last = &frames[END];
    let prop = &state.get("actors").as_arr()[0];

    // state_out: the full rotation in the actors[].rot_deg convention, and the scale.
    let rot = v3(prop.get("rot_deg"));
    assert!(dist(rot, [20., 35., -15.]) < 1e-9, "rot_deg {rot:?}");
    assert!(dist(v3(prop.get("scale")), [1.3, 0.8, 1.1]) < 1e-9);
    assert_eq!(prop.get("rot_xyzw").as_arr().len(), 4);
    assert!(
        state
            .get("units")
            .get("rot_deg")
            .as_str()
            .contains("Rz(z)*Ry(y)*Rx(x)")
    );

    // state_out and trajectory_out describe the same last frame.
    let traj_prop = last.get("actors").get("prop");
    for k in ["pos", "rot_xyzw", "scale"] {
        assert_eq!(
            prop.get(k),
            traj_prop.get(k),
            "state_out vs trajectory_out {k}"
        );
    }
    // trajectory_out's camera is camera_out's.
    let cams = read(dir, "cam.json");
    let cam = &cams.get("frames").as_arr()[END];
    let traj_cam = last.get("camera");
    for k in ["pos", "target", "up", "rot_quat", "fov_deg", "shake_offset"] {
        assert_ne!(traj_cam.get(k), &Val::Null, "trajectory camera {k}");
        assert_eq!(
            traj_cam.get(k),
            cam.get(k),
            "trajectory_out vs camera_out {k}"
        );
    }
    // events_out: the enter event is the first frame the reported position is inside the gate.
    let events = read(dir, "events.json");
    let enter = events
        .get("events")
        .as_arr()
        .iter()
        .find(|e| e.get("kind").as_str() == "enter")
        .expect("the prop passes through the gate");
    let f = enter.get("frame").as_f64() as usize;
    let at = |i: usize| v3(frames[i].get("actors").get("prop").get("pos"));
    assert!(
        dist(v3(enter.get("pos")), at(f)) < 1e-9,
        "event pos vs trajectory"
    );
    assert!(f > 0 && dist(at(f), GATE) <= RADIUS && dist(at(f - 1), GATE) > RADIUS);
    // light_track_out and state_out agree on the trigger-driven lamp.
    let lights = read(dir, "light.json");
    let light = &lights.get("frames").as_arr()[END];
    let lamp = &light.get("point_lights").as_arr()[0];
    let state_lamp = state
        .get("lights")
        .as_arr()
        .iter()
        .find(|l| l.get("id").as_str() == "lamp")
        .unwrap();
    assert_eq!(state_lamp.get("intensity"), lamp.get("intensity"));
    assert!(
        lamp.get("intensity").as_f64() > 0.5,
        "the trigger brightens the lamp"
    );

    // Rebuild the last frame from reported numbers only: a static prop, an explicit camera, one
    // light key holding the whole reported rig and the reported lamp.
    let mut rig = String::from(r#""frame":0"#);
    for (k, v) in light.as_obj() {
        if !matches!(
            k.as_str(),
            "frame" | "time_s" | "point_lights" | "spot_lights"
        ) {
            rig += &format!(",{}:{}", json_quote(k), text(v));
        }
    }
    let rebuilt = |name: &str, rot_deg: &str| {
        let job = format!(
            r#"{{{LOOK},"output":"{name}.png","frame":0,
            "actors":[{{"model":"prop.glb","label":"prop","offset":{pos},"rot_deg":{rot_deg},"scale":{scale}}}],
            "camera":{{"pos":{cpos},"target":{ctarget},"up":{cup},"fov_deg":{fov}}},
            "light_keys":[{{{rig}}}],
            "point_lights":[{{"id":"lamp","pos":{lpos},"color":{lcolor},"intensity":{lint},"range":{lrange}}}]}}"#,
            pos = text(prop.get("pos")),
            scale = text(prop.get("scale")),
            cpos = text(cam.get("pos")),
            ctarget = text(cam.get("target")),
            cup = text(cam.get("up")),
            fov = text(cam.get("fov_deg")),
            lpos = text(lamp.get("pos")),
            lcolor = text(lamp.get("color")),
            lint = text(lamp.get("intensity")),
            lrange = text(lamp.get("range")),
        );
        submit(dir, &job);
        pixels(&dir.join(format!("{name}.png")))
    };
    let rendered = pixels(&dir.join("moving").join(format!("rgb_{END:04}.png")));
    let background = &rendered[..3];
    let covered = rendered
        .chunks_exact(3)
        .filter(|p| *p != background)
        .count();
    assert!(
        covered > 100,
        "the prop must fill part of the frame: {covered} px"
    );
    let same = mae_rgb(&rendered, &rebuilt("rebuilt", &text(prop.get("rot_deg"))));
    assert!(same < 0.25, "reported values rebuild the frame: MAE {same}");
    // Control: the yaw-only rot_deg older builds reported does not.
    let [x, y, z, w] = [0, 1, 2, 3].map(|i| prop.get("rot_xyzw").as_arr()[i].as_f64());
    let heading = (2. * (x * z + w * y))
        .atan2(1. - 2. * (x * x + y * y))
        .to_degrees();
    let yaw_only = mae_rgb(
        &rendered,
        &rebuilt("yaw_only", &format!("[0,{heading:?},0]")),
    );
    assert!(yaw_only > 2., "the control must differ: MAE {yaw_only}");
}
