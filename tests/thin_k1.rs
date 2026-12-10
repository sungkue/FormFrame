//! clip-edit: reach_ik rejects fields its mode does not read; retime moves the clip's event frames.
mod common;
use common::{
    TempDir, esc_path,
    fixtures::build_action_gltf,
    json::{Val, parse_json, parse_result},
    run_json, run_json_res,
};
use std::{fs, path::Path};

fn hero(tmp: &TempDir) -> std::path::PathBuf {
    build_action_gltf(tmp.path(), "hero", [0.75, 0.45, 0.35, 1.0], 1.0);
    tmp.path().join("hero.gltf")
}

fn glb_doc(path: &Path) -> Val {
    let bytes = fs::read(path).unwrap();
    let len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    assert_eq!(&bytes[16..20], b"JSON");
    parse_json(std::str::from_utf8(&bytes[20..20 + len]).unwrap())
}

#[test]
fn prop_to_hand_rejects_palm_clearance_naming_field_and_mode() {
    let tmp = TempDir::new("k1_modes");
    let model = hero(&tmp);
    let out = tmp.path().join("out.glb");
    let (ok, stdout, stderr) = run_json_res(&format!(
        r#"{{"op":"clip-edit","model":"{}","source_clip":"Action","clip":"Carry","output":"{}","fps":30,"reach_ik":[{{"arm":"right_arm","mode":"prop_to_hand","prop":"hips","grab_frame":5,"palm_clearance_cm":1}}]}}"#,
        esc_path(&model),
        esc_path(&out)
    ));
    assert!(!ok, "{stdout}");
    assert!(
        stdout.contains(
            "reach_ik[0]: mode 'prop_to_hand' ignores field 'palm_clearance_cm' (read only by hand_to_prop)"
        ),
        "{stdout}{stderr}"
    );
    assert!(!out.exists());
}

#[test]
fn retime_moves_hit_frame() {
    let tmp = TempDir::new("k1_retime");
    let model = hero(&tmp);
    let text = fs::read_to_string(&model).unwrap();
    let tagged = text.replacen(
        r#""name": "Action","#,
        r#""name": "Action", "extras": {"formframe_events": {"fps": 30, "hit_frame": 10}},"#,
        1,
    );
    assert_ne!(tagged, text, "fixture anchor moved");
    fs::write(&model, tagged).unwrap();
    let out = tmp.path().join("slow.glb");
    // Source frames 0..30 play over output frames 0..60: source frame 10 shows at output frame 20.
    let res = parse_result(&run_json(&format!(
        r#"{{"op":"clip-edit","model":"{}","source_clip":"Action","clip":"Slow","output":"{}","fps":30,"retime":[[0,0],[30,60]]}}"#,
        esc_path(&model),
        esc_path(&out)
    )));
    assert_eq!(res.get("frames").as_f64(), 61., "{res:?}");
    let doc = glb_doc(&out);
    let anim = doc
        .get("animations")
        .as_arr()
        .iter()
        .find(|a| a.get("name").as_str() == "Slow")
        .expect("Slow clip written");
    let events = anim.get("extras").get("formframe_events");
    assert_eq!(events.get("hit_frame").as_f64(), 20., "{events:?}");
    assert!((events.get("hit_s").as_f64() - 20. / 30.).abs() < 1e-9, "{events:?}");
}

#[test]
fn keypose_rotation_reports_world_facing_and_stage_times() {
    let tmp = TempDir::new("k1_facing");
    let model = hero(&tmp);
    let out = tmp.path().join("turn.glb");
    // +90 about the root's local Y (identity at rest here): the rest forward +Z turns to +X.
    let res = parse_result(&run_json(&format!(
        r#"{{"op":"clip-edit","model":"{}","clip":"Turn","output":"{}","fps":30,"keyposes":[{{"frame":0,"root_rot_deg":[0,90,0]}},{{"frame":10}}]}}"#,
        esc_path(&model),
        esc_path(&out)
    )));
    let facing = res.get("keypose_facing");
    let cols: Vec<&str> = facing.get("cols").as_arr().iter().map(Val::as_str).collect();
    assert_eq!(cols, ["keypose", "frame", "root_yaw_deg", "head_yaw_deg"], "{res:?}");
    let rows = facing.get("rows").as_arr();
    assert_eq!(rows.len(), 1, "only the keypose that sets a rotation: {res:?}");
    let row = rows[0].as_arr();
    assert_eq!(row[0].as_f64(), 0.);
    assert!((row[2].as_f64() - 90.).abs() < 1e-6, "{res:?}");
    for stage in ["keyposes", "export"] {
        assert!(res.get("stage_ms").get(stage).as_f64() >= 0., "{stage}: {res:?}");
    }
}
