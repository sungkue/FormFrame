#![allow(dead_code)]
mod common;
use common::fixtures::Fx;
use common::fixtures::cup_reach;
use common::fixtures::fx_cup;
use common::fixtures::grip_status;
use common::fixtures::v3;
use common::json::parse_result;

use common::{
    TempDir, dist, esc_path,
    glb::{Gltf, build_glb, mat4_trans, qx, qz},
    json::Val,
};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

fn run_json(job: &str) -> String {
    let out = common::run_cli(
        &["submit", "--standalone", "--cpu-pct", "100", "--json", "-"],
        Some(job),
        None,
    );
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(
        out.status.success(),
        "formframe failed:\nstdout: {stdout}\nstderr: {stderr}"
    );
    stdout
}

// ---------------------------------------------------------------------------------------------
// Stage 3 fixture: small Mixamo-named humanoid (glTF Y-up, faces +Z, character RIGHT side = -X).
//
// Rest pose has identity rotations everywhere; the pose is defined purely by node translations:
//   Hips (0.50,0.95,0) -> Spine -> Spine1 -> Spine2 (y=1.29) -> RightShoulder (0.46,1.39,0)
//   -> RightArm (0.35,1.39,0) -> RightForeArm (0.32,1.11,0) -> RightHand (0.30,0.855,0.06)
// upper arm 0.2816 m, forearm 0.2627 m (elbow bent ~13 deg forward), total ~0.544 m.
// The hand bone points down (-Y); fingers extend along hand-local -Y; the right palm faces +X.
// ---------------------------------------------------------------------------------------------

const FPS: u32 = 30;
const NF: usize = 51;
const HIPS_X: f32 = 0.50;

/// RightHand skinned box: 3 cm thick along hand-local X (palm normal = +X for the right hand),
/// 10 cm long along -Y (finger direction), 8 cm wide along Z.
const HAND_LO: [f32; 3] = [-0.015, -0.10, -0.04];
const HAND_HI: [f32; 3] = [0.015, 0.0, 0.04];

fn build_humanoid(fx: &Fx) -> Vec<u8> {
    // (name, parent, local translation)
    let mut nodes: Vec<(String, Option<usize>, [f32; 3])> = Vec::new();
    fn add(
        n: &mut Vec<(String, Option<usize>, [f32; 3])>,
        name: &str,
        parent: Option<usize>,
        t: [f32; 3],
    ) -> usize {
        n.push((name.to_string(), parent, t));
        n.len() - 1
    }
    let hips = add(
        &mut nodes,
        "mixamorig:Hips",
        None,
        [HIPS_X, 0.95, fx.hips_z],
    );
    let spine = add(&mut nodes, "mixamorig:Spine", Some(hips), [0.0, 0.10, 0.0]);
    let spine1 = add(
        &mut nodes,
        "mixamorig:Spine1",
        Some(spine),
        [0.0, 0.12, 0.0],
    );
    let spine2 = add(
        &mut nodes,
        "mixamorig:Spine2",
        Some(spine1),
        [0.0, 0.12, 0.0],
    );
    let neck = add(&mut nodes, "mixamorig:Neck", Some(spine2), [0.0, 0.17, 0.0]);
    add(&mut nodes, "mixamorig:Head", Some(neck), [0.0, 0.10, 0.0]);
    let mut right_hand = 0;
    for (side, sx) in [("Right", -1.0f32), ("Left", 1.0f32)] {
        let p = |s: &str| format!("mixamorig:{side}{s}");
        let sh = add(
            &mut nodes,
            &p("Shoulder"),
            Some(spine2),
            [sx * 0.04, 0.10, 0.0],
        );
        let arm = add(&mut nodes, &p("Arm"), Some(sh), [sx * 0.11, 0.0, 0.0]);
        let fore = add(
            &mut nodes,
            &p("ForeArm"),
            Some(arm),
            [sx * 0.03, -0.28, 0.0],
        );
        let hand = add(
            &mut nodes,
            &p("Hand"),
            Some(fore),
            [sx * 0.02, -0.255, 0.06],
        );
        if side == "Right" {
            right_hand = hand;
        }
        // (finger, base offset in hand space)
        for (fname, base) in [
            ("Thumb", [-sx * 0.01, -0.03, 0.03]),
            ("Index", [0.0, -0.095, 0.025]),
            ("Middle", [0.0, -0.10, 0.0]),
            ("Ring", [0.0, -0.095, -0.02]),
            ("Pinky", [0.0, -0.09, -0.04]),
        ] {
            let seg = if fname == "Thumb" {
                [0.0, -0.03, 0.015]
            } else {
                [0.0, -0.035, 0.0]
            };
            let f1 = add(&mut nodes, &p(&format!("Hand{fname}1")), Some(hand), base);
            let f2 = add(&mut nodes, &p(&format!("Hand{fname}2")), Some(f1), seg);
            add(
                &mut nodes,
                &p(&format!("Hand{fname}3")),
                Some(f2),
                [0.0, seg[1] * 0.7, seg[2] * 0.7],
            );
        }
        let up = add(&mut nodes, &p("UpLeg"), Some(hips), [sx * 0.09, -0.10, 0.0]);
        let leg = add(&mut nodes, &p("Leg"), Some(up), [0.0, -0.425, 0.0]);
        add(&mut nodes, &p("Foot"), Some(leg), [0.0, -0.425, 0.0]);
    }
    let n_bones = nodes.len();
    let find = |nodes: &Vec<(String, Option<usize>, [f32; 3])>, name: &str| {
        nodes
            .iter()
            .position(|n| n.0 == name)
            .unwrap_or_else(|| panic!("no node {name}"))
    };

    let mut world: Vec<[f32; 3]> = Vec::new();
    for (_, par, t) in &nodes {
        let base = par.map(|p| world[p]).unwrap_or([0.0; 3]);
        world.push([base[0] + t[0], base[1] + t[1], base[2] + t[2]]);
    }

    // Meshes: 0 = torso (Spine2), 1 = right hand (RightHand), 2.. = props.
    let mut g = Gltf {
        bin: Vec::new(),
        bvs: Vec::new(),
        accs: Vec::new(),
    };
    let mut meshes = vec![
        g.mesh(
            [HIPS_X - 0.14, 1.05, fx.hips_z - 0.08],
            [HIPS_X + 0.14, 1.50, fx.hips_z + 0.08],
            Some(spine2 as u16),
        ),
        g.mesh(
            [
                HAND_LO[0] + world[right_hand][0],
                HAND_LO[1] + world[right_hand][1],
                HAND_LO[2] + world[right_hand][2],
            ],
            [
                HAND_HI[0] + world[right_hand][0],
                HAND_HI[1] + world[right_hand][1],
                HAND_HI[2] + world[right_hand][2],
            ],
            Some(right_hand as u16),
        ),
    ];
    let torso_node = add(&mut nodes, "TorsoMesh", None, [0.0; 3]);
    let hand_mesh_node = add(&mut nodes, "RightHandMesh", None, [0.0; 3]);
    let mut mesh_of: BTreeMap<usize, usize> =
        BTreeMap::from([(torso_node, 0), (hand_mesh_node, 1)]);
    for pd in &fx.props {
        meshes.push(g.mesh(pd.lo, pd.hi, None));
        let ni = add(&mut nodes, pd.name, None, pd.pos);
        mesh_of.insert(ni, meshes.len() - 1);
        for (cn, ct) in &pd.children {
            add(&mut nodes, cn, Some(ni), *ct);
        }
    }
    for (cn, ct) in &fx.hand_children {
        add(&mut nodes, cn, Some(right_hand), *ct);
    }

    // Skin: every bone is a joint; IBM = translate(-rest world position).
    let mut ibms = Vec::new();
    for w in &world {
        ibms.extend_from_slice(&mat4_trans([-w[0], -w[1], -w[2]]));
    }
    let ibm_acc = g.f32s(&ibms, "MAT4", n_bones, None);

    // Animations (LINEAR, 30 fps, 51 frames).
    let times: Vec<f32> = (0..NF).map(|f| f as f32 / FPS as f32).collect();
    let t_acc = g.f32s(
        &times,
        "SCALAR",
        NF,
        Some(([0.0, 0.0, 0.0], [times[NF - 1], 0.0, 0.0])),
    );
    // min/max for SCALAR must be 1-wide: patch the string we just pushed.
    g.accs[t_acc] = format!(
        r#"{{"bufferView":{},"componentType":5126,"count":{NF},"type":"SCALAR","min":[0],"max":[{}]}}"#,
        g.bvs.len() - 1,
        times[NF - 1]
    );
    let two_pi = std::f32::consts::TAU;
    let ph = |f: usize, period: f32| (two_pi * f as f32 / period).sin();
    let mut anims = Vec::new();
    let mut anim = |g: &mut Gltf, name: &str, tracks: Vec<(usize, &str, Vec<f32>)>| {
        let mut samplers = Vec::new();
        let mut channels = Vec::new();
        for (i, (node, path, data)) in tracks.into_iter().enumerate() {
            let ty = if path == "rotation" { "VEC4" } else { "VEC3" };
            let out = g.f32s(&data, ty, NF, None);
            samplers.push(format!(
                r#"{{"input":{t_acc},"output":{out},"interpolation":"LINEAR"}}"#
            ));
            channels.push(format!(
                r#"{{"sampler":{i},"target":{{"node":{node},"path":"{path}"}}}}"#
            ));
        }
        anims.push(format!(
            r#"{{"name":"{name}","samplers":[{}],"channels":[{}]}}"#,
            samplers.join(","),
            channels.join(",")
        ));
    };
    let r_arm = find(&nodes, "mixamorig:RightArm");
    let l_arm = find(&nodes, "mixamorig:LeftArm");
    let r_fore = find(&nodes, "mixamorig:RightForeArm");
    let track =
        |f: &dyn Fn(usize) -> [f32; 4]| -> Vec<f32> { (0..NF).flat_map(|i| f(i)).collect() };
    let walk: Vec<f32> = (0..NF)
        .flat_map(|f| [HIPS_X + f as f32 / 30., 0.95, fx.hips_z])
        .collect();
    anim(&mut g, "Walk", vec![(hips, "translation", walk)]);
    // Idle: breathing sway + small arm swing.
    anim(
        &mut g,
        "Idle",
        vec![
            (spine1, "rotation", track(&|f| qz(0.14 * ph(f, 50.0)))),
            (r_fore, "rotation", track(&|f| qx(0.2 * f as f32 / 50.0))),
            (r_arm, "rotation", track(&|f| qx(0.08 * ph(f, 25.0)))),
            (l_arm, "rotation", track(&|f| qx(-0.08 * ph(f, 25.0)))),
        ],
    );
    // Swing: RightArm +-50 deg about X, RightForeArm bends (-34 deg +- 23 deg), left arm opposes.
    let a50 = 50f32.to_radians();
    anim(
        &mut g,
        "Swing",
        vec![
            (r_arm, "rotation", track(&|f| qx(a50 * ph(f, 50.0)))),
            (
                r_fore,
                "rotation",
                track(&|f| qx(-(0.6 + 0.4 * (two_pi * f as f32 / 50.0 + 1.0).sin()))),
            ),
            (l_arm, "rotation", track(&|f| qx(-a50 * ph(f, 50.0)))),
        ],
    );
    // Jerky: RightArm flips +-8.6 deg every frame => jitter far above the default 150 m/s^2 warn.
    anim(
        &mut g,
        "Jerky",
        vec![(
            r_arm,
            "rotation",
            track(&|f| qx(if f % 2 == 0 { 0.15 } else { -0.15 })),
        )],
    );
    // Broken: RightForeArm translates away from its parent => bone-length QA must fire (negative control).
    let fore_rest = nodes[r_fore].2;
    let tr: Vec<f32> = (0..NF)
        .flat_map(|f| {
            [
                fore_rest[0] + 0.10 * f as f32 / 50.0,
                fore_rest[1],
                fore_rest[2],
            ]
        })
        .collect();
    anim(&mut g, "Broken", vec![(r_fore, "translation", tr)]);

    // Assemble JSON.
    let mut children: Vec<Vec<usize>> = vec![vec![]; nodes.len()];
    for (i, (_, par, _)) in nodes.iter().enumerate() {
        if let Some(p) = par {
            children[*p].push(i);
        }
    }
    let node_json: Vec<String> = nodes
        .iter()
        .enumerate()
        .map(|(i, (name, _, t))| {
            let mut s = format!(
                r#"{{"name":"{name}","translation":[{},{},{}]"#,
                t[0], t[1], t[2]
            );
            if !children[i].is_empty() {
                let c: Vec<String> = children[i].iter().map(|c| c.to_string()).collect();
                s += &format!(r#","children":[{}]"#, c.join(","));
            }
            if let Some(m) = mesh_of.get(&i) {
                s += &format!(r#","mesh":{m}"#);
                if *m < 2 {
                    s += r#","skin":0"#;
                }
            }
            s + "}"
        })
        .collect();
    let roots: Vec<String> = nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| n.1.is_none())
        .map(|(i, _)| i.to_string())
        .collect();
    let joints: Vec<String> = (0..n_bones).map(|i| i.to_string()).collect();
    let doc = format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[{}]}}],"nodes":[{}],"skins":[{{"joints":[{}],"inverseBindMatrices":{ibm_acc}}}],"buffers":[{{"byteLength":{}}}],"bufferViews":[{}],"accessors":[{}],"meshes":[{}],"animations":[{}]}}"#,
        roots.join(","),
        node_json.join(","),
        joints.join(","),
        g.bin.len(),
        g.bvs.join(","),
        g.accs.join(","),
        meshes.join(","),
        anims.join(",")
    );
    build_glb(&doc, &g.bin)
}

fn write_fixture(tmp: &TempDir, name: &str, fx: &Fx) -> PathBuf {
    let p = tmp.path().join(name);
    fs::write(&p, build_humanoid(fx)).unwrap();
    p
}

// ------------------------------------------------------------------ helpers over the CLI

type V3 = [f64; 3];

fn sample(glb: &Path, clip: &str, bones: &[&str], frames: &[usize]) -> Vec<BTreeMap<String, V3>> {
    let b: Vec<String> = bones.iter().map(|s| format!("\"{s}\"")).collect();
    let f: Vec<String> = frames.iter().map(|s| s.to_string()).collect();
    let out = run_json(&format!(
        r#"{{"op":"sample","model":"{}","clip":"{clip}","fps":{FPS},"bones":[{}],"frames":[{}]}}"#,
        esc_path(glb),
        b.join(","),
        f.join(",")
    ));
    let rows = parse_result(&out);
    rows.as_arr()
        .iter()
        .map(|r| {
            bones
                .iter()
                .map(|b| (b.to_string(), v3(r.get(b))))
                .collect()
        })
        .collect()
}

// Jitter silenced (as in Stage 2); bone length kept at the strict engine defaults (warn 0.1 %, fail 1 %).
const QUIET: &str = r#""thresholds":{"jitter_m_s2":{"warn":50000,"fail":100000,"direction":"max"},"bone_length_change_pct":{"warn":0.1,"fail":1.0,"direction":"max"}},"config":{"floor_y":0.0}"#;

fn score(glb: &Path, clip: &str, extra: &str) -> Val {
    parse_result(&run_json(&format!(
        r#"{{"op":"score","model":"{}","clip":"{clip}","fps":{FPS},{QUIET}{extra}}}"#,
        esc_path(glb)
    )))
}

const CUP_GOAL: [f32; 3] = [0.35, 1.05, 0.40];
const ROT_PALM_FWD: &str = "[0,0,0,1]";
// The grip anchor is the center of the cup's outer (-X) face; the cup body lies BEYOND the goal (+X), so the hand
// arrives from the outside and its blend arc never has to sweep through the cup. The palm point sits 0.5 cm
// in front of the palm face (hand-local +X), so the palm face hovers 0.5 cm short of the cup while grip distance ~0.
const CUP_GRIP: &str = r#"{"id":"cup_grip","hand_bone":"RightHand","prop":"Cup","prop_anchor":[0,0,0],"hand_offset":[0.02,-0.05,0],"active_frames":[20,40],"max_distance_cm":0.05}"#;

// ------------------------------------------------------------------------------- tests

fn rotations(
    path: &Path,
    clip: &str,
    bone: &str,
    frames: std::ops::RangeInclusive<usize>,
) -> Vec<formframe::Q> {
    let model = formframe::model::Model::load(path).unwrap();
    let id = model.id(bone).unwrap();
    let clip = model.clip(clip).unwrap();
    frames
        .map(|f| clip.pose(&model, f as f64 / FPS as f64)[id].q)
        .collect()
}

fn angle(a: formframe::Q, b: formframe::Q) -> f64 {
    2. * a.dot(b).abs().clamp(0., 1.).acos()
}

#[test]
fn append_and_shot_transition() {
    let dir = TempDir::new("transition");
    let source = write_fixture(&dir, "source.glb", &fx_cup());
    let snap = dir.path().join("snap.glb");
    let inert = dir.path().join("inert.glb");
    for (output, mode) in [(&snap, "snap"), (&inert, "inertialize")] {
        run_json(&format!(
            r#"{{"op":"clip-edit","model":"{}","source_clip":"Idle","clip":"Out","output":"{}","fps":30,"append_clips":[{{"clip":"Swing","transition_mode":"{mode}","transition_frames":8}}]}}"#,
            esc_path(&source),
            esc_path(output)
        ));
    }
    let bone = "mixamorig:RightForeArm";
    let a = rotations(&snap, "Out", bone, 48..=60);
    let b = rotations(&inert, "Out", bone, 48..=100);
    let speeds = |q: &[formframe::Q]| q.windows(2).map(|w| angle(w[0], w[1])).collect::<Vec<_>>();
    let sa = speeds(&a);
    let sb = speeds(&b);
    assert!(sa[2] > 30f64.to_radians());
    assert!(sb.iter().copied().fold(0., f64::max) <= sa.iter().copied().fold(0., f64::max) * 0.35);
    let source_a = rotations(&source, "Idle", bone, 49..=50);
    let source_speed = angle(source_a[0], source_a[1]);
    // Quintic decay keeps x0 and v0; its start jerk adds at most 10*x0/T^3 per frame
    // (x0 = seam jump sa[2], T = 8 frames) on top of A's speed.
    let jerk_bound = 10. * sa[2] / 8f64.powi(3);
    assert!((sb[2] - source_speed).abs() < jerk_bound + 0.1f64.to_radians());
    assert!(sb[1..=3].iter().all(|speed| *speed >= source_speed * 0.5));
    let original = rotations(&source, "Swing", bone, 8..=50);
    for (actual, expected) in b[10..].iter().zip(original) {
        assert!(angle(*actual, expected) < 1e-4);
    }
    let snap_clip = formframe::model::Model::load(&snap).unwrap();
    let inert_clip = formframe::model::Model::load(&inert).unwrap();
    assert!((snap_clip.clip("Out").unwrap().duration * FPS as f64 - 101.).abs() < 1e-4);
    assert!((inert_clip.clip("Out").unwrap().duration * FPS as f64 - 100.).abs() < 1e-4);
    let output = dir.path().join("shot.png");
    run_json(&format!(
        r#"{{"op":"shot","output":"{}","width":32,"height":32,"fps":30,"frame":30,"actors":[{{"model":"{}","beats":[{{"clip":"Idle","t0":0,"t1":1}},{{"clip":"Swing","t0":1,"t1":2,"transition_mode":"inertialize","transition_frames":8}}]}}]}}"#,
        esc_path(&output),
        esc_path(&source)
    ));
}

#[test]
fn single_model_shot_accepts_transition_and_additive_layers() {
    let dir = TempDir::new("single_shot_layers");
    let source = write_fixture(&dir, "source.glb", &fx_cup());
    run_json(&format!(
        r#"{{"op":"shot","model":"{}","output":"{}","width":32,"height":32,"fps":30,"frame":30,"beats":[{{"clip":"Idle","t0":0,"t1":1}},{{"clip":"Swing","t0":1,"t1":2,"transition_mode":"inertialize","transition_frames":8}}],"additive_layers":[{{"clip":"Idle"}}]}}"#,
        esc_path(&source),
        esc_path(&dir.path().join("frame.png"))
    ));
}

#[test]
fn chained_inertial_root_has_no_seam_jump() {
    let dir = TempDir::new("chain_root");
    let source = write_fixture(&dir, "source.glb", &fx_cup());
    let mut positions = Vec::new();
    for frame in [29, 30, 31] {
        let state = dir.path().join(format!("state{frame}.json"));
        run_json(&format!(
            r#"{{"op":"shot","output":"{}","state_out":"{}","width":32,"height":32,"fps":30,"frame":{},"actors":[{{"model":"{}","beats":[{{"clip":"Walk","t0":0,"t1":1}},{{"clip":"Walk","t0":1,"t1":2,"chain_root":true,"transition_mode":"inertialize","transition_frames":8}}]}}]}}"#,
            esc_path(&dir.path().join(format!("frame{frame}.png"))),
            esc_path(&state),
            frame,
            esc_path(&source)
        ));
        let state = fs::read_to_string(state).unwrap();
        let row = parse_result(&state);
        positions.push(
            row.get("actors").as_arr()[0]
                .get("root")
                .get("pos")
                .as_arr()[0]
                .as_f64(),
        );
    }
    for pair in positions.windows(2) {
        assert!((pair[1] - pair[0]).abs() < 0.07, "{positions:?}");
    }
}

#[test]
fn empty_append_reports_warning_instead_of_applied() {
    let dir = TempDir::new("empty_append");
    let source = write_fixture(&dir, "source.glb", &fx_cup());
    let result = parse_result(&run_json(&format!(
        r#"{{"op":"clip-edit","model":"{}","source_clip":"Idle","clip":"Out","output":"{}","fps":30,"append_clips":[{{"clip":"@rest","transition_mode":"inertialize"}}]}}"#,
        esc_path(&source),
        esc_path(&dir.path().join("out.glb"))
    )));
    assert!(
        !result
            .get("applied_edits")
            .as_arr()
            .iter()
            .any(|v| *v == Val::Str("append_clips".into()))
    );
    assert!(!result.get("warnings").as_arr().is_empty());
}

#[test]
fn additive_ik_and_grip() {
    let dir = TempDir::new("grip");
    let source = write_fixture(&dir, "source.glb", &fx_cup());
    let with = dir.path().join("with.glb");
    let without = dir.path().join("without.glb");
    let target = [0.72, 1.15, 0.40];
    for (output, additive) in [
        (
            &with,
            r#", "additive_layers":[{"clip":"Idle","ref":"@rest","bones":["mixamorig:Spine1"],"loop":false}]"#,
        ),
        (&without, ""),
    ] {
        let result = run_json(&format!(
            r#"{{"op":"clip-edit","model":"{}","source_clip":"Idle","clip":"Out","output":"{}","fps":30,"ik_targets":[{{"bones":["mixamorig:LeftArm","mixamorig:LeftForeArm","mixamorig:LeftHand"],"target_pos":[{},{},{}],"from_frame":20,"to_frame":40}}],"reach_ik":[{}]{} }}"#,
            esc_path(&source),
            esc_path(output),
            target[0],
            target[1],
            target[2],
            cup_reach(10, 20),
            additive
        ));
        let result = parse_result(&result);
        assert!(
            result.get("reach_report").as_arr()[0]
                .get("max_error_cm")
                .as_f64()
                < 0.05
        );
    }
    let report = score(&with, "Out", &format!(r#", "grip_checks":[{CUP_GRIP}]"#));
    assert_eq!(grip_status(&report, 0), "PASS");
    let frames: Vec<usize> = (20..=40).collect();
    for row in sample(&with, "Out", &["mixamorig:LeftHand"], &frames) {
        assert!(dist(row["mixamorig:LeftHand"], target) < 0.0005);
    }
    let a = rotations(&with, "Out", "mixamorig:Spine1", 10..=10);
    let b = rotations(&without, "Out", "mixamorig:Spine1", 10..=10);
    assert!(angle(a[0], b[0]) > 3f64.to_radians());
}
