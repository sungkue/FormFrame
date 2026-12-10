//! clip-edit keyposes and micro-motion on the body resolver: an old keypose / breathing / sway /
//! look_at request keeps its GLB bytes; keyposes gain character-frame `turn_deg`, `move_m` and
//! `ik[].move_m`; `look_at.target_bone`; a built clip carries `config.hit_frame` as its events.
mod common;
use common::{
    TempDir, esc_path,
    glb::{Gltf, build_glb, mat4_trans},
    json::{Val, parse_json},
    run_cli_parsed,
};
use std::{fs, path::Path};

/// (name, parent, local translation); node 0 is a non-joint root, `.L` sits at +X, the feet point +Z.
const BONES: [(&str, Option<usize>, [f32; 3]); 18] = [
    ("Armature", None, [0.0, 0.0, 0.0]),
    ("hips", Some(0), [0.0, 0.95, 0.0]),
    ("spine", Some(1), [0.0, 0.15, 0.0]),
    ("chest", Some(2), [0.0, 0.2, 0.0]),
    ("neck", Some(3), [0.0, 0.2, 0.0]),
    ("head", Some(4), [0.0, 0.1, 0.0]),
    ("upper_arm.L", Some(3), [0.18, 0.12, 0.0]),
    ("forearm.L", Some(6), [0.28, 0.0, 0.0]),
    ("hand.L", Some(7), [0.25, 0.0, 0.0]),
    ("upper_arm.R", Some(3), [-0.18, 0.12, 0.0]),
    ("forearm.R", Some(9), [-0.28, 0.0, 0.0]),
    ("hand.R", Some(10), [-0.25, 0.0, 0.0]),
    ("thigh.L", Some(1), [0.1, -0.05, 0.0]),
    ("shin.L", Some(12), [0.0, -0.42, 0.0]),
    ("foot.L", Some(13), [0.0, -0.42, 0.0]),
    ("thigh.R", Some(1), [-0.1, -0.05, 0.0]),
    ("shin.R", Some(15), [0.0, -0.42, 0.0]),
    ("foot.R", Some(16), [0.0, -0.42, 0.0]),
];

/// (node, lo, hi) skinned boxes in world space; the right side mirrors the left.
const BOXES: [(usize, [f32; 3], [f32; 3]); 9] = [
    (1, [-0.15, 0.85, -0.1], [0.15, 1.1, 0.1]),
    (3, [-0.17, 1.1, -0.1], [0.17, 1.45, 0.1]),
    (5, [-0.1, 1.5, -0.1], [0.1, 1.75, 0.12]),
    (6, [0.18, 1.38, -0.04], [0.46, 1.46, 0.04]),
    (7, [0.46, 1.38, -0.04], [0.71, 1.46, 0.04]),
    (8, [0.71, 1.38, -0.03], [0.8, 1.46, 0.03]),
    (12, [0.05, 0.48, -0.05], [0.15, 0.9, 0.05]),
    (13, [0.05, 0.07, -0.05], [0.15, 0.48, 0.05]),
    (14, [0.05, 0.0, -0.03], [0.15, 0.07, 0.16]),
];

fn humanoid(dir: &Path) -> String {
    let mut world = [[0f32; 3]; BONES.len()];
    for (i, (_, parent, t)) in BONES.iter().enumerate() {
        let p = parent.map_or([0.0; 3], |p| world[p]);
        world[i] = [p[0] + t[0], p[1] + t[1], p[2] + t[2]];
    }
    let mut g = Gltf {
        bin: vec![],
        bvs: vec![],
        accs: vec![],
    };
    let ibm: Vec<f32> = (1..BONES.len())
        .flat_map(|i| mat4_trans(world[i].map(|x| -x)))
        .collect();
    let ibm = g.f32s(&ibm, "MAT4", BONES.len() - 1, None);
    let mut meshes = vec![];
    for &(node, lo, hi) in &BOXES {
        meshes.push(g.mesh(lo, hi, Some(node as u16 - 1)));
        if node >= 6 {
            // .L bones 6..=8 mirror to 9..=11, 12..=14 to 15..=17
            let other = node + 3;
            meshes.push(g.mesh(
                [-hi[0], lo[1], lo[2]],
                [-lo[0], hi[1], hi[2]],
                Some(other as u16 - 1),
            ));
        }
    }
    let mut nodes: Vec<String> = BONES
        .iter()
        .enumerate()
        .map(|(i, (name, _, t))| {
            let kids: Vec<String> = BONES
                .iter()
                .enumerate()
                .filter(|(_, b)| b.1 == Some(i))
                .map(|(k, _)| k.to_string())
                .collect();
            let kids = if kids.is_empty() {
                String::new()
            } else {
                format!(r#","children":[{}]"#, kids.join(","))
            };
            format!(
                r#"{{"name":"{name}","translation":[{},{},{}]{kids}}}"#,
                t[0], t[1], t[2]
            )
        })
        .collect();
    let mut roots = vec!["0".to_string()];
    for k in 0..meshes.len() {
        roots.push(nodes.len().to_string());
        nodes.push(format!(r#"{{"name":"skin{k}","mesh":{k},"skin":0}}"#));
    }
    let joints: Vec<String> = (1..BONES.len()).map(|i| i.to_string()).collect();
    let doc = format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[{}]}}],"nodes":[{}],"meshes":[{}],"skins":[{{"joints":[{}],"inverseBindMatrices":{ibm}}}],"accessors":[{}],"bufferViews":[{}],"buffers":[{{"byteLength":{}}}]}}"#,
        roots.join(","),
        nodes.join(","),
        meshes.join(","),
        joints.join(","),
        g.accs.join(","),
        g.bvs.join(","),
        g.bin.len()
    );
    let path = dir.join("rig.glb");
    fs::write(&path, build_glb(&doc, &g.bin)).unwrap();
    esc_path(&path)
}

/// clip-edit `extra` (JSON members after the common ones) into `<clip>.glb`; returns the result.
fn clip_edit(dir: &Path, clip: &str, extra: &str) -> Val {
    let model = humanoid(dir);
    let out = esc_path(&dir.join(format!("{clip}.glb")));
    let job = format!(
        r#"{{"op":"clip-edit","model":"{model}","clip":"{clip}","output":"{out}","fps":30,{extra}}}"#
    );
    run_cli_parsed(dir, Some(1), &job).1
}

fn glb_doc(path: &Path) -> Val {
    let bytes = fs::read(path).unwrap();
    let len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    parse_json(std::str::from_utf8(&bytes[20..20 + len]).unwrap())
}

/// World position of `bones` at frame 0 of `clip` in `<clip>.glb` (legacy `sample`).
fn sample0(dir: &Path, clip: &str, bones: &[&str]) -> Vec<[f64; 3]> {
    let model = esc_path(&dir.join(format!("{clip}.glb")));
    let names: Vec<String> = bones.iter().map(|b| format!("\"{b}\"")).collect();
    let job = format!(
        r#"{{"op":"sample","model":"{model}","clip":"{clip}","bones":[{}],"frames":[0],"fps":30}}"#,
        names.join(",")
    );
    let v = run_cli_parsed(dir, Some(1), &job).1;
    let row = &v.get("result").as_arr()[0];
    bones
        .iter()
        .map(|b| {
            let p = row.get(b).as_arr();
            [p[0].as_f64(), p[1].as_f64(), p[2].as_f64()]
        })
        .collect()
}

fn near(a: [f64; 3], b: [f64; 3], tol: f64) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() <= tol)
}

fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

const OLD_REQUEST: &str = r#""keyposes":[{"frame":0,"root_offset":[0,0.02,0],"torso_tilt_deg":[5,10,-3],"ik":[{"chain":"arm.L","offset":[-0.15,-0.1,0.1]}]},{"frame":12,"root_rot_deg":[0,30,0],"bone_rot_deg":{"head":[10,-20,0]},"curve":"ease","ik":[{"chain":"arm.L","offset":[-0.2,-0.15,0.2]}]},{"frame":24}],"breathing":{"chest_deg":3},"idle_sway":{},"look_at":{"target_keys":[[0,0.5,1.6,1.5],[24,-0.8,1.4,1.0]],"lag_s":0.1}"#;

#[test]
fn old_keypose_breathing_sway_look_at_request_keeps_its_glb_bytes() {
    let tmp = TempDir::new("w3_r2_02_old");
    let res = clip_edit(tmp.path(), "Old", OLD_REQUEST);
    let r = res.get("result");
    let bytes = fs::read(tmp.path().join("Old.glb")).unwrap();
    // length and FNV-1a of Old.glb written by the pre-wave build
    // (D:\utill\fixwork\target_thin_base\release\formframe.exe) for this fixture and request
    assert_eq!((bytes.len(), fnv(&bytes)), (OLD_LEN, OLD_FNV), "{r:?}");
    // the facing axis now names the resolver that chose it (was "rest_derived")
    assert_eq!(r.get("look_at").get("forward_source").as_str(), "names");
    let row = r.get("keypose_facing").get("rows").as_arr()[1].as_arr();
    assert!((row[2].as_f64() - 30.).abs() < 1e-6, "{r:?}");
}
const OLD_LEN: usize = 27288;
const OLD_FNV: u64 = 18323971156198189076;

#[test]
fn turn_deg_root_pivots_at_the_pelvis_after_move_m() {
    let tmp = TempDir::new("w3_r2_02_turn");
    let d = tmp.path();
    let res = clip_edit(
        d,
        "Turn",
        r#""keyposes":[{"frame":0,"move_m":{"fwd":0.5},"turn_deg":{"root":{"yaw":90}}},{"frame":1}]"#,
    );
    // yaw+ turns the front (+Z) toward the character's left (+X)
    let row = res.get("result").get("keypose_facing").get("rows").as_arr()[0].as_arr();
    assert!((row[2].as_f64() - 90.).abs() < 1e-6, "{res:?}");
    assert!((row[3].as_f64() - 90.).abs() < 1e-6, "{res:?}");
    let p = sample0(d, "Turn", &["hips", "hand.L"]);
    // the pelvis moved 0.5 m forward and stayed there through the turn; the left hand swung behind
    assert!(near(p[0], [0.0, 0.95, 0.5], 1e-4), "{p:?}");
    assert!(near(p[1], [0.0, 1.42, -0.21], 1e-3), "{p:?}");
}

#[test]
fn ik_move_m_moves_the_end_from_its_posed_spot_in_the_heading_frame() {
    let tmp = TempDir::new("w3_r2_02_ikmove");
    let d = tmp.path();
    clip_edit(
        d,
        "Reach",
        r#""keyposes":[{"frame":0,"ik":[{"chain":"arm.L","move_m":{"fwd":0.15,"right":0.1}}]},{"frame":1}]"#,
    );
    // right is -X on this rig: the hand at [0.71,1.42,0] goes to [0.61,1.42,0.15]
    let p = sample0(d, "Reach", &["hand.L"]);
    assert!(near(p[0], [0.61, 1.42, 0.15], 2e-3), "{p:?}");
}

#[test]
fn config_hit_and_tell_frames_become_the_clip_events() {
    let tmp = TempDir::new("w3_r2_02_events");
    let d = tmp.path();
    let keys = r#""keyposes":[{"frame":0},{"frame":20}]"#;
    let res = clip_edit(
        d,
        "Hit",
        &format!(r#"{keys},"config":{{"hit_frame":12,"tell_frames":5}}"#),
    );
    assert_eq!(res.get("adjusted"), &Val::Null, "{res:?}");
    let doc = glb_doc(&d.join("Hit.glb"));
    let anim = &doc.get("animations").as_arr()[0];
    let ev = anim.get("extras").get("formframe_events");
    assert_eq!(ev.get("hit_frame").as_f64(), 12., "{ev:?}");
    assert_eq!(ev.get("tell_end_frame").as_f64(), 5., "{ev:?}");
    assert!((ev.get("hit_s").as_f64() - 0.4).abs() < 1e-12, "{ev:?}");
    assert_eq!(ev.get("fps").as_f64(), 30.);

    // a hit past the last frame is reported and writes no events
    let res = clip_edit(d, "Late", &format!(r#"{keys},"config":{{"hit_frame":40}}"#));
    let rows = res.get("adjusted").as_arr();
    assert!(
        rows.iter()
            .any(|r| r.get("field").as_str() == "config.hit_frame"
                && r.get("why").as_str() == "outside_clip"),
        "{res:?}"
    );
    let doc = glb_doc(&d.join("Late.glb"));
    assert_eq!(doc.get("animations").as_arr()[0].get("extras"), &Val::Null);
}

#[test]
fn look_at_target_bone_aims_at_the_own_hand_and_explicit_additive_is_the_default() {
    let tmp = TempDir::new("w3_r2_02_look");
    let d = tmp.path();
    let keys = r#""keyposes":[{"frame":0},{"frame":4}]"#;
    let res = clip_edit(
        d,
        "Bone",
        &format!(
            r#"{keys},"look_at":{{"target_bone":"hand.L","mode":"aim","lag_s":0,"max_yaw_deg":120,"max_pitch_deg":60}}"#
        ),
    );
    let look = res.get("result").get("look_at");
    assert_eq!(look.get("head_bone").as_str(), "head");
    // every frame reaches its aim
    assert_eq!(look.get("off_spans"), &Val::Null, "{res:?}");

    let target = r#""target":[0.4,1.7,1.0],"lag_s":0"#;
    let other = TempDir::new("w3_r2_02_look_additive");
    clip_edit(d, "Look", &format!(r#"{keys},"look_at":{{{target}}}"#));
    clip_edit(
        other.path(),
        "Look",
        &format!(r#"{keys},"look_at":{{{target},"mode":"additive"}}"#),
    );
    let read = |dir: &Path| fs::read(dir.join("Look.glb")).unwrap();
    assert!(
        read(d) == read(other.path()),
        "mode additive is the default"
    );
}
