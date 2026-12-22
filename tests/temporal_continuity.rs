//! Temporal continuity & world interaction: multi-GLB `beats` + `chain_root`, `state_out` →
//! `initial_state`, `material_keys` (CPU + GPU when available), `proximity_triggers` + `events_out`,
//! `actors[].ik_targets` / `clip-edit` `ik_targets`, trigger-driven `look_at`, and `sample_fps`.
mod common;
use common::{
    dist,
    json::{Val, parse_json},
    png::decode_stored_png_rgb as decode_png_rgb,
    run_cli,
};

use std::{
    fs,
    path::{Path, PathBuf},
};

trait Vec3 {
    fn v3(&self) -> [f64; 3];
}
impl Vec3 for Val {
    fn v3(&self) -> [f64; 3] {
        let a = self.as_arr();
        [a[0].as_f64(), a[1].as_f64(), a[2].as_f64()]
    }
}

fn read_json(p: &Path) -> Val {
    parse_json(&fs::read_to_string(p).unwrap())
}

fn run_raw(cwd: &Path, json: &str) -> (i32, Val) {
    let out = run_cli(
        &["submit", "--standalone", "--json", "-"],
        Some(json),
        Some(cwd),
    );
    let stdout = String::from_utf8(out.stdout).unwrap();
    (out.status.code().unwrap_or(1), parse_json(&stdout))
}
fn run(cwd: &Path, json: &str) -> Val {
    let (code, v) = run_raw(cwd, json);
    assert_eq!(code, 0, "formframe failed for job {json}\n -> {v:?}");
    assert_eq!(v.get("error"), &Val::Null, "unexpected error: {v:?}");
    v.get("result").clone()
}

fn center_luma(path: &Path) -> f64 {
    let (w, h, px) = decode_png_rgb(path);
    let mut sum = 0.;
    let mut n = 0.;
    for y in h * 3 / 8..h * 5 / 8 {
        for x in w * 3 / 8..w * 5 / 8 {
            let p = px[y * w + x];
            sum += 0.2126 * p[0] as f64 + 0.7152 * p[1] as f64 + 0.0722 * p[2] as f64;
            n += 1.;
        }
    }
    sum / n
}
// ---------------------------------------------------------------------------------------------
// Minimal glTF writer: skinned boxes per bone + translation/rotation animations, or a static prop.
struct Bone {
    name: &'static str,
    parent: Option<usize>,
    t: [f32; 3],
}
struct Chan {
    bone: usize,
    path: &'static str,
    times: Vec<f32>,
    vals: Vec<Vec<f32>>,
}
struct Anim {
    name: &'static str,
    chans: Vec<Chan>,
}
struct Bin(Vec<u8>, Vec<String>, Vec<String>);
impl Bin {
    fn view(&mut self, bytes: &[u8]) -> usize {
        while !self.0.len().is_multiple_of(4) {
            self.0.push(0);
        }
        let off = self.0.len();
        self.0.extend_from_slice(bytes);
        self.1.push(format!(
            r#"{{"buffer":0,"byteOffset":{off},"byteLength":{}}}"#,
            bytes.len()
        ));
        self.1.len() - 1
    }
    fn acc(&mut self, bytes: &[u8], ctype: u32, count: usize, ty: &str, extra: &str) -> usize {
        let v = self.view(bytes);
        self.2.push(format!(
            r#"{{"bufferView":{v},"componentType":{ctype},"count":{count},"type":"{ty}"{extra}}}"#
        ));
        self.2.len() - 1
    }
}
fn f32s(v: impl IntoIterator<Item = f32>) -> Vec<u8> {
    v.into_iter().flat_map(f32::to_le_bytes).collect()
}
fn box_verts(lo: [f32; 3], hi: [f32; 3], base: u16, out: &mut Vec<[f32; 3]>, tris: &mut Vec<u16>) {
    let [x0, y0, z0] = lo;
    let [x1, y1, z1] = hi;
    out.extend([
        [x0, y0, z0],
        [x1, y0, z0],
        [x1, y0, z1],
        [x0, y0, z1],
        [x0, y1, z0],
        [x1, y1, z0],
        [x1, y1, z1],
        [x0, y1, z1],
    ]);
    for t in [
        [0, 2, 1],
        [0, 3, 2],
        [4, 5, 6],
        [4, 6, 7],
        [0, 1, 5],
        [0, 5, 4],
        [1, 2, 6],
        [1, 6, 5],
        [2, 3, 7],
        [2, 7, 6],
        [3, 0, 4],
        [3, 4, 7],
    ] {
        tris.extend(t.map(|i| base + i));
    }
}
fn write_gltf(
    dir: &Path,
    name: &str,
    bones: &[Bone],
    parts: &[(usize, [f32; 3], [f32; 3])],
    anims: &[Anim],
    material: &str,
    color: [f32; 3],
) {
    let world = |i: usize| {
        let mut p = [0f32; 3];
        let mut k = Some(i);
        while let Some(b) = k {
            for c in 0..3 {
                p[c] += bones[b].t[c];
            }
            k = bones[b].parent;
        }
        p
    };
    let (mut verts, mut tris, mut joints, mut weights) = (vec![], vec![], vec![], vec![]);
    for &(bone, lo, hi) in parts {
        let base = verts.len() as u16;
        box_verts(lo, hi, base, &mut verts, &mut tris);
        for _ in 0..8 {
            joints.push([bone as u8, 0, 0, 0]);
            weights.push([1f32, 0., 0., 0.]);
        }
    }
    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    for v in &verts {
        for c in 0..3 {
            lo[c] = lo[c].min(v[c]);
            hi[c] = hi[c].max(v[c]);
        }
    }
    let mut bin = Bin(vec![], vec![], vec![]);
    let pos = bin.acc(
        &f32s(verts.iter().flatten().copied()),
        5126,
        verts.len(),
        "VEC3",
        &format!(
            r#","min":[{},{},{}],"max":[{},{},{}]"#,
            lo[0], lo[1], lo[2], hi[0], hi[1], hi[2]
        ),
    );
    let jnt = bin.acc(&joints.concat(), 5121, verts.len(), "VEC4", "");
    let wgt = bin.acc(
        &f32s(weights.iter().flatten().copied()),
        5126,
        verts.len(),
        "VEC4",
        "",
    );
    let idx = bin.acc(
        &tris
            .iter()
            .flat_map(|i| i.to_le_bytes())
            .collect::<Vec<_>>(),
        5123,
        tris.len(),
        "SCALAR",
        "",
    );
    let ibm = bin.acc(
        &f32s((0..bones.len()).flat_map(|i| {
            let w = world(i);
            [
                1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., -w[0], -w[1], -w[2], 1.,
            ]
        })),
        5126,
        bones.len(),
        "MAT4",
        "",
    );
    let mut anim_json = vec![];
    for a in anims {
        let mut samplers = vec![];
        let mut channels = vec![];
        for (ci, c) in a.chans.iter().enumerate() {
            let tmax = c.times.iter().cloned().fold(0f32, f32::max);
            let input = bin.acc(
                &f32s(c.times.iter().copied()),
                5126,
                c.times.len(),
                "SCALAR",
                &format!(r#","min":[0],"max":[{tmax}]"#),
            );
            let ty = if c.path == "rotation" { "VEC4" } else { "VEC3" };
            let output = bin.acc(
                &f32s(c.vals.iter().flatten().copied()),
                5126,
                c.vals.len(),
                ty,
                "",
            );
            samplers.push(format!(
                r#"{{"input":{input},"output":{output},"interpolation":"LINEAR"}}"#
            ));
            channels.push(format!(
                r#"{{"sampler":{ci},"target":{{"node":{},"path":"{}"}}}}"#,
                c.bone + 1,
                c.path
            ));
        }
        anim_json.push(format!(
            r#"{{"name":"{}","samplers":[{}],"channels":[{}]}}"#,
            a.name,
            samplers.join(","),
            channels.join(",")
        ));
    }
    let mut nodes = vec![r#"{"name":"Body","mesh":0,"skin":0}"#.to_owned()];
    for (i, b) in bones.iter().enumerate() {
        let kids: Vec<String> = bones
            .iter()
            .enumerate()
            .filter(|(_, c)| c.parent == Some(i))
            .map(|(k, _)| (k + 1).to_string())
            .collect();
        nodes.push(format!(
            r#"{{"name":"{}","translation":[{},{},{}]{}}}"#,
            b.name,
            b.t[0],
            b.t[1],
            b.t[2],
            if kids.is_empty() {
                String::new()
            } else {
                format!(r#","children":[{}]"#, kids.join(","))
            }
        ));
    }
    let roots: Vec<String> = std::iter::once("0".to_owned())
        .chain(
            bones
                .iter()
                .enumerate()
                .filter(|(_, b)| b.parent.is_none())
                .map(|(i, _)| (i + 1).to_string()),
        )
        .collect();
    let bin_name = format!("{name}.bin");
    let gltf = format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[{}]}}],"nodes":[{}],
"skins":[{{"joints":[{}],"inverseBindMatrices":{ibm}}}],
"materials":[{{"name":"{material}","pbrMetallicRoughness":{{"baseColorFactor":[{},{},{},1],"metallicFactor":0,"roughnessFactor":0.8}}}}],
"meshes":[{{"name":"{name}_mesh","primitives":[{{"attributes":{{"POSITION":{pos},"JOINTS_0":{jnt},"WEIGHTS_0":{wgt}}},"indices":{idx},"material":0}}]}}],
"animations":[{}],
"buffers":[{{"byteLength":{},"uri":"{bin_name}"}}],"bufferViews":[{}],"accessors":[{}]}}"#,
        roots.join(","),
        nodes.join(","),
        (1..=bones.len())
            .map(|i| i.to_string())
            .collect::<Vec<_>>()
            .join(","),
        color[0],
        color[1],
        color[2],
        anim_json.join(","),
        bin.0.len(),
        bin.1.join(","),
        bin.2.join(","),
    );
    fs::write(dir.join(&bin_name), &bin.0).unwrap();
    fs::write(dir.join(format!("{name}.gltf")), gltf).unwrap();
}

const HIPS: usize = 0;
const UPPER: usize = 5;
fn hero_bones(extra_tail: bool) -> Vec<Bone> {
    let mut b = vec![
        Bone {
            name: "hips",
            parent: None,
            t: [0., 1., 0.],
        },
        Bone {
            name: "spine",
            parent: Some(0),
            t: [0., 0.2, 0.],
        },
        Bone {
            name: "chest",
            parent: Some(1),
            t: [0., 0.2, 0.],
        },
        Bone {
            name: "neck",
            parent: Some(2),
            t: [0., 0.15, 0.],
        },
        Bone {
            name: "head",
            parent: Some(3),
            t: [0., 0.12, 0.],
        },
        Bone {
            name: "upper_arm.R",
            parent: Some(2),
            t: [-0.2, 0.05, 0.],
        },
        Bone {
            name: "forearm.R",
            parent: Some(5),
            t: [-0.3, 0., 0.],
        },
        Bone {
            name: "hand.R",
            parent: Some(6),
            t: [-0.25, 0., 0.],
        },
        Bone {
            name: "upper_arm.L",
            parent: Some(2),
            t: [0.2, 0.05, 0.],
        },
    ];
    if extra_tail {
        b.push(Bone {
            name: "tail",
            parent: Some(0),
            t: [0., -0.05, -0.15],
        });
    }
    b
}
fn hero_parts() -> Vec<(usize, [f32; 3], [f32; 3])> {
    vec![
        (0, [-0.15, 0.85, -0.1], [0.15, 1.2, 0.1]),
        (2, [-0.18, 1.2, -0.1], [0.18, 1.5, 0.1]),
        (4, [-0.1, 1.5, -0.1], [0.1, 1.75, 0.12]),
        (5, [-0.5, 1.42, -0.04], [-0.2, 1.48, 0.04]),
        (6, [-0.75, 1.42, -0.04], [-0.5, 1.48, 0.04]),
        (7, [-0.85, 1.41, -0.05], [-0.75, 1.49, 0.05]),
        (8, [0.2, 1.42, -0.04], [0.5, 1.48, 0.04]),
    ]
}
/// hero.gltf: "Walk" moves hips +Z 0→1 m over 1 s; arm hangs at rest (horizontal).
/// pack.gltf (extra `tail` bone → name-mapped retarget path): "Strafe" moves hips +X 0→0.5 m
/// and raises upper_arm.R 60° about +Z.
fn build_assets(dir: &Path) {
    write_gltf(
        dir,
        "hero",
        &hero_bones(false),
        &hero_parts(),
        &[Anim {
            name: "Walk",
            chans: vec![Chan {
                bone: HIPS,
                path: "translation",
                times: vec![0., 1.],
                vals: vec![vec![0., 1., 0.], vec![0., 1., 1.]],
            }],
        }],
        "HeroMat",
        [0.7, 0.55, 0.45],
    );
    let (s, c) = (30f32.to_radians().sin(), 30f32.to_radians().cos());
    write_gltf(
        dir,
        "pack",
        &hero_bones(true),
        &hero_parts(),
        &[Anim {
            name: "Strafe",
            chans: vec![
                Chan {
                    bone: HIPS,
                    path: "translation",
                    times: vec![0., 1.],
                    vals: vec![vec![0., 1., 0.], vec![0.5, 1., 0.]],
                },
                Chan {
                    bone: UPPER,
                    path: "rotation",
                    times: vec![0., 1.],
                    vals: vec![vec![0., 0., -s, c], vec![0., 0., -s, c]],
                },
            ],
        }],
        "HeroMat",
        [0.7, 0.55, 0.45],
    );
    // Static lamp prop (one bone, no clip) with the emissive target material.
    write_gltf(
        dir,
        "lamp",
        &[Bone {
            name: "lamp_root",
            parent: None,
            t: [0., 0., 0.],
        }],
        &[(0, [-0.4, 0.1, -0.4], [0.4, 0.9, 0.4])],
        &[],
        "lamp_diff_3",
        [0.16, 0.17, 0.17],
    );
}
fn state_shot(dir: &Path, name: &str, end: usize, body: &str) -> Val {
    let state = format!("{name}.json");
    let res = run(
        dir,
        &format!(
            r#"{{"op":"shot","passes":[],"camera_out":"{name}_cam.json","fps":30,"start_frame":0,"end_frame":{end},"state_out":"{state}",{body}}}"#
        ),
    );
    assert!(res.get("state_out").as_str().ends_with(&state));
    read_json(&dir.join(state))
}
fn actor<'a>(state: &'a Val, key: &str) -> &'a Val {
    state
        .get("actors")
        .as_arr()
        .iter()
        .find(|a| a.get("key").as_str() == key)
        .unwrap_or_else(|| panic!("actor {key} missing in {state:?}"))
}
fn bone(state: &Val, key: &str, name: &str) -> [f64; 3] {
    actor(state, key).get("bones").get(name).v3()
}

#[test]
fn multi_glb_beats_chain_root_continuity_and_blend() {
    let dir = common::temp_dir(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test_temporal_continuity")
            .join("chain"),
    );
    build_assets(&dir);
    let beats = |chain: bool, fade: f64| {
        format!(
            r#""actors":[{{"model":"hero.gltf","label":"hero","beats":[{{"t0":0,"t1":1,"clip":"Walk"}},{{"t0":1,"t1":2,"clip":"Strafe","model":"pack.gltf","chain_root":{chain},"crossfade_s":{fade}}}]}}]"#
        )
    };
    let hips = |end: usize, chain: bool, fade: f64, tag: &str| {
        let s = state_shot(
            &dir,
            &format!("chain_{tag}_{end}"),
            end,
            &beats(chain, fade),
        );
        (actor(&s, "hero").get("root").get("pos").v3(), s)
    };
    // Hard cut (no crossfade): the chained origin continues exactly from the Walk end point.
    let (p29, _) = hips(29, true, 0., "hard");
    let (p30, s30) = hips(30, true, 0., "hard");
    let (p31, _) = hips(31, true, 0., "hard");
    let (p60, s60) = hips(60, true, 0., "hard");
    assert!(dist(p29, [0., 1., 29. / 30.]) < 1e-4, "p29={p29:?}");
    assert!(dist(p30, [0., 1., 1.]) < 1e-4, "p30={p30:?}");
    assert!(dist(p31, [0.5 / 30., 1., 1.]) < 1e-4, "p31={p31:?}");
    assert!(dist(p60, [0.5, 1., 1.]) < 1e-4, "p60={p60:?}");
    assert!(dist(p29, p30) < 0.05 && dist(p30, p31) < 0.05);
    assert_eq!(actor(&s30, "hero").get("clip").as_str(), "Strafe");
    assert_eq!(actor(&s60, "hero").get("clip").as_str(), "Strafe");
    // Control: without chain_root the second beat restarts at the origin (1 m pop).
    let (c29, _) = hips(29, false, 0., "ctrl");
    let (c30, _) = hips(30, false, 0., "ctrl");
    assert!(
        dist(c29, c30) > 0.9,
        "control should jump: {c29:?} -> {c30:?}"
    );

    // Crossfaded chain: root stays continuous and the external-GLB arm pose blends in smoothly.
    let mut hand_y = vec![];
    let mut roots = vec![];
    let frames = [29usize, 30, 33, 36, 40];
    for end in frames {
        let (p, s) = hips(end, true, 0.2, "fade");
        roots.push(p);
        hand_y.push(bone(&s, "hero", "hand.R")[1]);
    }
    // Max authored root speed is 1 m/s (1/30 m per frame); allow that per elapsed frame.
    for (k, w) in roots.windows(2).enumerate() {
        let gap = (frames[k + 1] - frames[k]) as f64;
        assert!(
            dist(w[0], w[1]) <= gap / 30. + 1e-6,
            "root pop during crossfade: {roots:?}"
        );
    }
    assert!(
        (hand_y[0] - 1.45).abs() < 1e-3,
        "walk arm at rest: {hand_y:?}"
    );
    assert!(
        hand_y[1] < hand_y[2] && hand_y[2] < hand_y[3],
        "arm must rise monotonically during the crossfade: {hand_y:?}"
    );
    // Fully blended: arm raised 60° → hand 0.55*sin60 above the shoulder.
    let raised = 1.45 + 0.55 * 60f64.to_radians().sin();
    assert!(
        (hand_y[3] - raised).abs() < 1e-3 && (hand_y[4] - raised).abs() < 1e-3,
        "{hand_y:?}"
    );
}

#[test]
fn state_out_initial_state_inherit_continuity() {
    let dir = common::temp_dir(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test_temporal_continuity")
            .join("state"),
    );
    build_assets(&dir);
    let scene = r#""point_lights":[{"id":"lamp","pos":[0,2,1],"range":6}],
        "light_keys":[{"frame":0,"point_lights":[{"id":"lamp","intensity":1.0,"color":[1,1,1]}]},{"frame":30,"point_lights":[{"id":"lamp","intensity":7.5,"color":[1,0.5,0.2]}]}],
        "material_keys":[{"frame":0,"match":"lamp_diff_3","emissive":[0,0,0]},{"frame":30,"match":"lamp_diff_3","emissive":[2,1,0]}],
        "proximity_triggers":[{"id":"door","actor":"hero","pos":[0,1,1],"radius":0.3,"actions":[{"light_id":"lamp","intensity":7.5}]}]"#;
    // Cut A renders pixels (materials loaded) and saves the world at its last frame.
    let a = run(
        &dir,
        &format!(
            r#"{{"op":"shot","output":"cut_a.png","frame":30,"size":48,"fps":30,"quality":"fast","lighting":"studio",
            "state_out":"cut_a_state.json","events_out":"cut_a_events.json",
            "actors":[{{"model":"hero.gltf","label":"hero","clip":"Walk"}},{{"model":"lamp.gltf","label":"lamp","offset":[1.5,0,1]}}],{scene}}}"#
        ),
    );
    assert!(a.get("state_out").as_str().ends_with("cut_a_state.json"));
    let sa = read_json(&dir.join("cut_a_state.json"));
    let root_a = actor(&sa, "hero").get("root").get("pos").v3();
    assert!(dist(root_a, [0., 1., 1.]) < 1e-4, "{root_a:?}");
    let light = |s: &Val| {
        s.get("lights")
            .as_arr()
            .iter()
            .find(|l| l.get("id").as_str() == "lamp")
            .unwrap()
            .clone()
    };
    assert!((light(&sa).get("intensity").as_f64() - 7.5).abs() < 1e-9);
    let mat = |s: &Val| {
        s.get("materials")
            .as_arr()
            .iter()
            .find(|m| m.get("match").as_str() == "lamp_diff_3")
            .unwrap()
            .get("emissive")
            .v3()
    };
    assert!(dist(mat(&sa), [2., 1., 0.]) < 1e-9, "{:?}", mat(&sa));
    let trig_a = &sa.get("triggers").as_arr()[0];
    assert_eq!(trig_a.get("inside"), &Val::Bool(true));

    // Cut B: no light intensity/colour, no material_keys → inherited; hero continues from cut A.
    let body_b = r#""initial_state":"cut_a_state.json",
        "actors":[{"model":"hero.gltf","label":"hero","clip":"Walk","inherit_state":true},{"model":"lamp.gltf","label":"lamp","offset":[1.5,0,1]}],
        "point_lights":[{"id":"lamp","pos":[0,2,1],"range":6}],
        "proximity_triggers":[{"id":"door","actor":"hero","pos":[0,1,1],"radius":0.3,"actions":[{"light_id":"lamp","intensity":7.5}]}],
        "events_out":"cut_b_events.json""#;
    let b0 = state_shot(&dir, "cut_b0", 0, body_b);
    let root_b = actor(&b0, "hero").get("root").get("pos").v3();
    assert!(
        dist(root_a, root_b) < 1e-6,
        "cut boundary pop: {root_a:?} vs {root_b:?}"
    );
    assert!((light(&b0).get("intensity").as_f64() - 7.5).abs() < 1e-9);
    assert!(dist(light(&b0).get("color").v3(), [1., 0.5, 0.2]) < 1e-9);
    let b0_mats = b0.get("materials").as_arr();
    assert!(
        b0_mats
            .iter()
            .any(|m| m.get("match").as_str() == "lamp_diff_3"
                && dist(m.get("emissive").v3(), [2., 1., 0.]) < 1e-9),
        "material emission must be inherited: {b0_mats:?}"
    );
    let trig_b = &b0.get("triggers").as_arr()[0];
    assert_eq!(trig_b.get("inside"), &Val::Bool(true));
    assert!((trig_b.get("level").as_f64() - 1.).abs() < 1e-9);
    // Already inside at the cut: no duplicate "enter" event (no double click SFX).
    let ev_b = read_json(&dir.join("cut_b_events.json"));
    assert!(
        ev_b.get("events")
            .as_arr()
            .iter()
            .all(|e| e.get("kind").as_str() != "enter")
    );
    // Continues walking: after one more second the hips advanced another metre.
    let b30 = state_shot(
        &dir,
        "cut_b30",
        30,
        &body_b.replace("cut_b_events", "cut_b30_events"),
    );
    let root_b30 = actor(&b30, "hero").get("root").get("pos").v3();
    assert!(dist(root_b30, [0., 1., 2.]) < 1e-4, "{root_b30:?}");
    // inherit_state without initial_state is rejected with a hint.
    let (code, v) = run_raw(
        &dir,
        r#"{"op":"shot","passes":[],"camera_out":"x.json","actors":[{"model":"hero.gltf","inherit_state":true}]}"#,
    );
    assert_eq!(code, 1);
    assert!(v.get("error").as_str().contains("initial_state"), "{v:?}");
}

fn material_key_job(renderer: &str, out: &str, lighting: &str) -> String {
    format!(
        r#"{{"op":"shot","renderer":"{renderer}","output":"{out}","format":"png_seq","start_frame":0,"end_frame":3,"fps":30,"size":64,
        "quality":"fast","lighting":"{lighting}","floor":false,
        "actors":[{{"model":"lamp.gltf"}}],
        "camera":{{"pos":[0,0.5,2.2],"target":[0,0.5,0],"fov_deg":40}},
        "material_keys":[{{"frame":0,"match":"lamp_diff_3","emissive":[0,0,0],"color":[0.16,0.17,0.17],"curve":"step"}},
                         {{"frame":2,"match":"lamp_diff_3","emissive":[6,6,5],"color":[0.16,0.17,0.17]}}]}}"#
    )
}
#[test]
fn material_keys_drive_emission_cpu_and_gpu() {
    let dir = common::temp_dir(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test_temporal_continuity")
            .join("material_keys"),
    );
    build_assets(&dir);
    let check = |res: &Val, out: &str| {
        let l: Vec<f64> = (0..4)
            .map(|f| center_luma(&dir.join(out).join(format!("rgb_{f:04}.png"))))
            .collect();
        assert!(
            (l[0] - l[1]).abs() < 1.0,
            "step key holds frame 0 value: {l:?}"
        );
        assert!(
            l[2] > l[0] + 60.,
            "emission must light the lamp at frame 2: {l:?}"
        );
        assert!((l[2] - l[3]).abs() < 1.0, "{l:?}");
        assert!(res.get("frames").as_f64() == 4.);
        eprintln!(
            "material_keys {} ({:?}) center luma per frame: {l:?}",
            res.get("renderer").as_str(),
            res.get("gpu_device")
        );
        l
    };
    // An unchanged key (frame 0 repeats the authored glTF values) must not alter the look.
    let baseline = |renderer: &str, lighting: &str| -> (String, f64) {
        let out = format!("base_{renderer}_{lighting}.png");
        let res = run(
            &dir,
            &format!(
                r#"{{"op":"shot","renderer":"{renderer}","output":"{out}","frame":0,"size":64,"quality":"fast","lighting":"{lighting}",
                "floor":false,"actors":[{{"model":"lamp.gltf"}}],"camera":{{"pos":[0,0.5,2.2],"target":[0,0.5,0],"fov_deg":40}}}}"#
            ),
        );
        (
            res.get("renderer").as_str().to_owned(),
            center_luma(&dir.join(out)),
        )
    };
    for lighting in ["studio", "legacy"] {
        let cpu_out = format!("cpu_{lighting}");
        let cpu = run(&dir, &material_key_job("cpu", &cpu_out, lighting));
        assert_eq!(cpu.get("renderer").as_str(), "cpu");
        let cpu_l = check(&cpu, &cpu_out);
        let (_, cpu_base) = baseline("cpu", lighting);
        assert!(
            (cpu_l[0] - cpu_base).abs() < 0.5,
            "unchanged key altered the CPU look ({lighting}): {cpu_base} vs {cpu_l:?}"
        );
        let gpu_out = format!("gpu_{lighting}");
        let gpu = run(&dir, &material_key_job("auto", &gpu_out, lighting));
        if gpu.get("renderer").as_str() == "gpu" {
            let gpu_l = check(&gpu, &gpu_out);
            let (r, gpu_base) = baseline("gpu", lighting);
            assert_eq!(r, "gpu");
            assert!(
                (gpu_l[0] - gpu_base).abs() < 0.5,
                "unchanged key altered the GPU look ({lighting}): {gpu_base} vs {gpu_l:?}"
            );
            if lighting == "studio" {
                for (c, g) in cpu_l.iter().zip(&gpu_l) {
                    assert!(
                        (c - g).abs() < 12.,
                        "CPU/GPU emission parity: {cpu_l:?} vs {gpu_l:?}"
                    );
                }
            }
        } else {
            common::gpu_skip(format!(
                "GPU unavailable ({:?}); material_keys GPU check skipped",
                gpu.get("renderer_fallback")
            ));
        }
    }
}

#[test]
fn material_keys_hold_omitted_fields_the_same_in_both_forms() {
    let dir = common::temp_dir(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test_temporal_continuity")
            .join("material_hold"),
    );
    build_assets(&dir);
    // Key 10 omits color and key 20 omits emissive: each holds the previous key's value.
    let keys = [
        r#"{"frame":0,"emissive":[1,0,0],"color":[0.2,0.2,0.2],"roughness":0.3}"#,
        r#"{"frame":10,"emissive":[0,1,0]}"#,
        r#"{"frame":20,"color":[0.6,0.6,0.6]}"#,
    ];
    let flat = keys
        .iter()
        .map(|k| k.replacen('{', r#"{"match":"lamp_diff_3","#, 1))
        .collect::<Vec<_>>()
        .join(",");
    let grouped = format!(r#"{{"match":"lamp_diff_3","keys":[{}]}}"#, keys.join(","));
    for (form, list) in [("flat", flat), ("grouped", grouped)] {
        // Frame 10: color still 0.2 (held from key 0), then linear to 0.6 at frame 20.
        for (end, color) in [(10, 0.2), (15, 0.4)] {
            let s = state_shot(
                &dir,
                &format!("hold_{form}_{end}"),
                end,
                &format!(
                    r#""actors":[{{"model":"lamp.gltf","label":"lamp"}}],"material_keys":[{list}]"#
                ),
            );
            let mats = s.get("materials").as_arr();
            let m = mats
                .iter()
                .find(|m| m.get("match").as_str() == "lamp_diff_3")
                .unwrap_or_else(|| panic!("{form} frame {end}: no lamp_diff_3 in {mats:?}"));
            assert!(
                dist(m.get("color").v3(), [color; 3]) < 1e-9,
                "{form} frame {end}: {m:?}"
            );
            assert!(
                dist(m.get("emissive").v3(), [0., 1., 0.]) < 1e-9,
                "{form} frame {end}: {m:?}"
            );
            assert!(
                (m.get("roughness").as_f64() - 0.3).abs() < 1e-9,
                "{form} frame {end}: {m:?}"
            );
        }
    }
}

#[test]
fn material_keys_reach_actors_from_either_level_and_form() {
    let dir = common::temp_dir(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test_temporal_continuity")
            .join("material_scope"),
    );
    build_assets(&dir);
    let render = |name: &str, actor_keys: &str, shot_keys: &str| {
        lamp_luma(&dir, name, r#""model":"lamp.gltf""#, actor_keys, shot_keys)
    };
    let shown = render("shown", "", "");
    // A flat key inside actors[] and a grouped key on a shot without its own model both reach the lamp.
    let actor_flat = render(
        "actor_flat",
        r#","material_keys":[{"frame":0,"match":"lamp_diff_3","visible":false}]"#,
        "",
    );
    let shot_grouped = render(
        "shot_grouped",
        "",
        r#","material_keys":[{"match":"lamp_diff_3","keys":[{"frame":0,"visible":false}]}]"#,
    );
    assert!(
        (actor_flat - shown).abs() > 20. && (actor_flat - shot_grouped).abs() < 1.,
        "visible:false must hide the lamp in both: shown {shown}, actor flat {actor_flat}, shot grouped {shot_grouped}"
    );
    // With appearance clay no Materials are drawn; color keys still set the clay surface, from either level and form.
    let clay = r#","appearance":"clay""#;
    let clay_plain = render("clay_plain", "", clay);
    let clay_actor = render(
        "clay_actor",
        r#","material_keys":[{"frame":0,"match":"lamp_diff_3","color":[0.02,0.02,0.02]}]"#,
        clay,
    );
    let clay_shot = render(
        "clay_shot",
        "",
        &format!(
            r#"{clay},"material_keys":[{{"match":"lamp_diff_3","keys":[{{"frame":0,"color":[0.02,0.02,0.02]}}]}}]"#
        ),
    );
    assert!(
        clay_plain - clay_actor > 40. && (clay_actor - clay_shot).abs() < 1.,
        "a dark color key must darken the clay lamp in both: plain {clay_plain}, actor {clay_actor}, shot {clay_shot}"
    );
    // A mesh_sequence actor draws its frame's Materials; color keys patch those too.
    let seq = r#""mesh_sequence":{"pattern":"lamp.gltf","start":0,"end":0,"mode":"clamp"}"#;
    let seq_plain = lamp_luma(&dir, "seq_plain", seq, "", "");
    let seq_dark = lamp_luma(
        &dir,
        "seq_dark",
        seq,
        r#","material_keys":[{"frame":0,"match":"lamp_diff_3","color":[0.02,0.02,0.02]}]"#,
        "",
    );
    assert!(
        seq_plain - seq_dark > 20.,
        "a dark color key must darken the mesh_sequence lamp: plain {seq_plain}, keyed {seq_dark}"
    );
}

/// Centre luma of one CPU frame of the lamp; `actor` is the actor's model or mesh_sequence field.
fn lamp_luma(dir: &Path, name: &str, actor: &str, actor_keys: &str, shot: &str) -> f64 {
    lamp_luma_at(dir, name, 0, actor, actor_keys, shot)
}

fn lamp_luma_at(
    dir: &Path,
    name: &str,
    frame: usize,
    actor: &str,
    actor_keys: &str,
    shot: &str,
) -> f64 {
    let out = format!("{name}.png");
    run(
        dir,
        &format!(
            r#"{{"op":"shot","renderer":"cpu","output":"{out}","frame":{frame},"size":48,"quality":"fast","floor":false,
            "background":[255,255,255],"camera":{{"pos":[0,0.5,2.2],"target":[0,0.5,0],"fov_deg":40}},
            "actors":[{{{actor}{actor_keys}}}]{shot}}}"#
        ),
    );
    center_luma(&dir.join(out))
}

#[test]
fn material_keys_follow_the_actor_clock() {
    let dir = common::temp_dir(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test_temporal_continuity")
            .join("material_clock"),
    );
    build_assets(&dir);
    // White until key frame 10, then dark (hold = step).
    let keys = r#","material_keys":[{"match":"lamp_diff_3","keys":[{"frame":0,"color":[1,1,1],"curve":"hold"},{"frame":10,"color":[0.02,0.02,0.02]}]}]"#;
    let half_speed = format!(r#"{keys},"time_scale_keys":[{{"t":0,"scale":0.5,"curve":"hold"}}]"#);
    let lamp = r#""model":"lamp.gltf""#;
    let normal_10 = lamp_luma_at(&dir, "normal_10", 10, lamp, "", keys);
    let slow_0 = lamp_luma_at(&dir, "slow_0", 0, lamp, "", &half_speed);
    let slow_10 = lamp_luma_at(&dir, "slow_10", 10, lamp, "", &half_speed);
    let slow_20 = lamp_luma_at(&dir, "slow_20", 20, lamp, "", &half_speed);
    // At half speed, output frame 10 is clock frame 5 (still white) and output frame 20 is clock frame 10.
    assert!(
        (slow_10 - slow_0).abs() < 1.
            && slow_10 - slow_20 > 20.
            && (slow_20 - normal_10).abs() < 1.,
        "material keys must run on the actor clock: slow 0 {slow_0}, slow 10 {slow_10}, slow 20 {slow_20}, normal 10 {normal_10}"
    );
}

#[test]
fn proximity_triggers_events_lights_and_emission() {
    let dir = common::temp_dir(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test_temporal_continuity")
            .join("triggers"),
    );
    build_assets(&dir);
    let scene = r#""fps":30,
        "actors":[{"model":"hero.gltf","label":"ghost","clip":"Walk"},{"model":"lamp.gltf","label":"lamp","offset":[0,0,-1.6]}],
        "point_lights":[{"id":"lamp3_pt","pos":[0,2,0.5],"range":5,"intensity":0}],
        "spot_lights":[{"id":"lamp3_spot","pos":[0,2.5,0.5],"dir":[0,-1,0],"intensity":0}],
        "proximity_triggers":[{"id":"lamp3_auto","actor":"ghost","bone":"hips","pos":[0,1,0.5],"radius":0.15,"hysteresis":0.05,
            "hold_s":0.2,"attack_s":0.06,"decay_s":0.2,"overshoot":1.35,
            "actions":[{"light_id":"lamp3_pt","intensity":16,"color":[0.6,1,0.96]},{"light_id":"lamp3_spot","intensity":30},
                       {"material_match":"lamp_diff_3","emissive":[0.6,1,0.96],"emissive_scale":12}]}]"#;
    let res = run(
        &dir,
        &format!(
            r#"{{"op":"shot","passes":[],"light_track_out":"lights.json","events_out":"events.json","start_frame":0,"end_frame":45,{scene}}}"#
        ),
    );
    // Events: enter at frame 11 (z=0.367), exit at frame 22 (z=0.733 > radius+hysteresis).
    let events = res.get("events").as_arr();
    assert_eq!(events.len(), 2, "{events:?}");
    let (enter, exit) = (&events[0], &events[1]);
    assert_eq!(enter.get("kind").as_str(), "enter");
    assert_eq!(enter.get("frame").as_f64(), 11.);
    assert!((enter.get("time_s").as_f64() - 11. / 30.).abs() < 1e-6);
    assert_eq!(enter.get("trigger_id").as_str(), "lamp3_auto");
    assert_eq!(enter.get("actor").as_str(), "ghost");
    assert!(dist(enter.get("pos").v3(), [0., 1., 11. / 30.]) < 1e-6);
    assert_eq!(exit.get("kind").as_str(), "exit");
    assert_eq!(exit.get("frame").as_f64(), 22.);
    let file = read_json(&dir.join("events.json"));
    // the file carries every digit, the reply 6 significant
    fn same(a: &Val, b: &Val) -> bool {
        match (a, b) {
            (Val::Num(x), Val::Num(y)) => (x - y).abs() <= 1e-5 * x.abs().max(1e-3),
            (Val::Arr(x), Val::Arr(y)) => {
                x.len() == y.len() && x.iter().zip(y).all(|(p, q)| same(p, q))
            }
            (Val::Obj(x), Val::Obj(y)) => {
                x.len() == y.len() && x.iter().all(|(k, p)| y.get(k).is_some_and(|q| same(p, q)))
            }
            _ => a == b,
        }
    }
    assert!(
        same(file.get("events"), res.get("events")),
        "events_out == result.events: {:?} vs {:?}",
        file.get("events"),
        res.get("events")
    );
    assert_eq!(file.get("start_frame").as_f64(), 0.);
    for e in events {
        assert_eq!(
            e.get("video_s"),
            e.get("time_s"),
            "a shot from frame 0: {e:?}"
        );
    }
    // The hips pass straight through pos at frame 15 (z = 0.5).
    let rep = &res.get("proximity_report").as_arr()[0];
    assert_eq!(rep.get("id").as_str(), "lamp3_auto");
    assert_eq!(rep.get("enter_count").as_f64(), 1.);
    assert_eq!(rep.get("min_distance_frame").as_f64(), 15., "{rep:?}");
    assert!(rep.get("min_distance_m").as_f64() < 1e-6, "{rep:?}");
    assert!(dist(rep.get("min_distance_pos").v3(), [0., 1., 0.5]) < 1e-6);

    // A shot starting at frame 10: frames and time_s count from frame 0, video_s from the
    // shot's first frame.
    let late = run(
        &dir,
        &format!(
            r#"{{"op":"shot","passes":[],"light_track_out":"lights_late.json","events_out":"events_late.json","start_frame":10,"end_frame":45,{scene}}}"#
        ),
    );
    let ev = late.get("events").as_arr();
    assert_eq!(ev.len(), 2, "{ev:?}");
    assert_eq!(ev[0].get("frame").as_f64(), 11.);
    assert!((ev[0].get("time_s").as_f64() - 11. / 30.).abs() < 1e-6);
    assert!(
        (ev[0].get("video_s").as_f64() - 1. / 30.).abs() < 1e-6,
        "{ev:?}"
    );
    assert!(
        (ev[1].get("video_s").as_f64() - 12. / 30.).abs() < 1e-6,
        "{ev:?}"
    );
    let late_file = read_json(&dir.join("events_late.json"));
    assert_eq!(late_file.get("start_frame").as_f64(), 10.);
    assert!(
        same(late_file.get("events"), late.get("events")),
        "{late_file:?} vs {late:?}"
    );

    // Starting inside the radius fires enter at frame 0 unless ignore_start_inside, which arms
    // the trigger only after the point first leaves (here it never comes back).
    let at_start = |extra: &str, out: &str| {
        run(
            &dir,
            &format!(
                r#"{{"op":"shot","passes":[],"light_track_out":"{out}","start_frame":0,"end_frame":45,{}}}"#,
                scene.replace(r#""pos":[0,1,0.5]"#, &format!(r#""pos":[0,1,0]{extra}"#))
            ),
        )
    };
    let fired = at_start("", "lights_start.json");
    let ev = fired.get("events").as_arr();
    assert_eq!(ev[0].get("kind").as_str(), "enter");
    assert_eq!(ev[0].get("frame").as_f64(), 0.);
    let quiet = at_start(r#","ignore_start_inside":true"#, "lights_quiet.json");
    assert!(quiet.get("events").as_arr().is_empty(), "{quiet:?}");
    let rep = &quiet.get("proximity_report").as_arr()[0];
    assert_eq!(rep.get("enter_count").as_f64(), 0.);
    assert_eq!(rep.get("min_distance_frame").as_f64(), 0.);

    // Lights follow the envelope: off → overshoot → 16 while inside → hold → decay to 0.
    let track = read_json(&dir.join("lights.json"));
    let intensity = |f: usize, id: &str| {
        let row = &track.get("frames").as_arr()[f];
        row.get("point_lights")
            .as_arr()
            .iter()
            .chain(row.get("spot_lights").as_arr())
            .find(|l| l.get("id").as_str() == id)
            .unwrap()
            .get("intensity")
            .as_f64()
    };
    for f in 0..=11 {
        assert_eq!(intensity(f, "lamp3_pt"), 0., "frame {f}");
    }
    assert!(intensity(12, "lamp3_pt") > 16.5, "overshoot expected");
    for f in 13..=28 {
        assert!((intensity(f, "lamp3_pt") - 16.).abs() < 1e-9, "frame {f}");
        assert!((intensity(f, "lamp3_spot") - 30.).abs() < 1e-9, "frame {f}");
    }
    assert!(intensity(31, "lamp3_pt") < 16. && intensity(31, "lamp3_pt") > 0.);
    assert_eq!(intensity(40, "lamp3_pt"), 0.);

    // Emission rises automatically with the trigger (CPU pixels + state snapshot).
    let shot = |frame: usize, name: &str| {
        run(
            &dir,
            &format!(
                r#"{{"op":"shot","output":"{name}.png","frame":{frame},"size":64,"quality":"fast","lighting":"studio",
                "state_out":"{name}_state.json","camera":{{"pos":[0,0.5,0.8],"target":[0,0.5,-1.6],"fov_deg":30}},{scene}}}"#
            ),
        );
        let s = read_json(&dir.join(format!("{name}_state.json")));
        let em = s
            .get("materials")
            .as_arr()
            .iter()
            .find(|m| m.get("match").as_str() == "lamp_diff_3")
            .map(|m| m.get("emissive").v3());
        (center_luma(&dir.join(format!("{name}.png"))), em)
    };
    let (off_l, off_e) = shot(5, "lamp_off");
    let (on_l, on_e) = shot(16, "lamp_on");
    // State records only material changes. An inactive trigger leaves the unlit lamp untouched.
    assert_eq!(off_e, None);
    let on_e = on_e.expect("active trigger must export the lamp emission");
    assert!(dist(on_e, [7.2, 12., 11.52]) < 1e-6, "{on_e:?}");
    assert!(
        on_l > off_l + 40.,
        "lamp must glow when triggered: {off_l} -> {on_l}"
    );
}

#[test]
fn ik_targets_shot_and_clip_edit_and_triggered_look_at() {
    let dir = common::temp_dir(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test_temporal_continuity")
            .join("ik_look"),
    );
    build_assets(&dir);
    // Actor placed with offset + yaw: shoulder world = R(30°)·(-0.2,1.45,0) + (0.3,0,-0.2).
    let yaw = 30f64.to_radians();
    let shoulder = [-0.2 * yaw.cos() + 0.3, 1.45, 0.2 * yaw.sin() - 0.2];
    let target = [shoulder[0], 1.2, shoulder[2] + 0.3];
    let body = format!(
        r#""actors":[{{"model":"hero.gltf","label":"hero","offset":[0.3,0,-0.2],"rot_deg":[0,30,0],
            "ik_targets":[{{"bones":["upper_arm.R","forearm.R","hand.R"],"target_pos":[{},{},{}],"from_frame":0,"to_frame":20,"ease_out_f":4}}]}}]"#,
        target[0], target[1], target[2]
    );
    let s = state_shot(&dir, "ik_shot", 10, &body);
    let hand = bone(&s, "hero", "hand.R");
    assert!(
        dist(hand, target) < 0.02,
        "shot IK miss: {hand:?} vs {target:?}"
    );
    let res = run(
        &dir,
        &format!(
            r#"{{"op":"shot","passes":[],"camera_out":"ik_cam2.json","fps":30,"start_frame":0,"end_frame":16,{body}}}"#
        ),
    );
    let rep = &res.get("ik_report").as_arr()[0];
    assert!(rep.get("frames_checked").as_f64() >= 16.);
    assert!(rep.get("max_error_m").as_f64() < 0.02, "{rep:?}");
    // Outside the window the arm returns to the authored pose.
    let s_after = state_shot(&dir, "ik_after", 25, &body);
    assert!((bone(&s_after, "hero", "hand.R")[1] - 1.45).abs() < 1e-6);

    // clip-edit: bake the same reach into a clip (model space; hips walk +Z).
    let ce = run(
        &dir,
        r#"{"op":"clip-edit","model":"hero.gltf","source_clip":"Walk","clip":"WalkReach","output":"reach.glb",
           "ik_targets":[{"bones":["upper_arm.R","forearm.R","hand.R"],"target_pos":[-0.45,1.2,0.5],"from_frame":5,"to_frame":25}]}"#,
    );
    assert!(
        ce.get("applied_edits")
            .as_arr()
            .iter()
            .any(|e| e.as_str() == "ik_targets"),
        "{ce:?}"
    );
    assert!(ce.get("ik_report").as_arr()[0].get("max_error_m").as_f64() < 0.02);
    let sample = run(
        &dir,
        r#"{"op":"sample","model":"reach.glb","clip":"WalkReach","bones":["hand.R"],"frames":[5,15,25]}"#,
    );
    for row in sample.as_arr() {
        let p = row.get("hand.R").v3();
        assert!(
            dist(p, [-0.45, 1.2, 0.5]) < 0.02,
            "clip-edit IK miss: {p:?}"
        );
    }
    // A goal 2 m ahead of a 0.55 m arm: clamped at full extension and reported in its row.
    let far = run(
        &dir,
        r#"{"op":"clip-edit","model":"hero.gltf","source_clip":"Walk","clip":"WalkFar","output":"reach_far.glb",
           "ik_targets":[{"bones":["upper_arm.R","forearm.R","hand.R"],"target_pos":[-0.45,1.2,2.5],"from_frame":5,"to_frame":25}]}"#,
    );
    let row = &far.get("ik_report").as_arr()[0];
    assert!(row.get("unreachable_deficit_m").as_f64() > 1.0, "{row:?}");
    assert!(
        row.get("unreachable_frames").as_str().starts_with('5'),
        "{row:?}"
    );

    // look_at on_trigger: weight 0 until the trigger's enter (frame 11), then the head turns.
    let look = r#""actors":[{"model":"hero.gltf","label":"hero","clip":"Walk",
            "look_at":{"on_trigger":"near","target":[2,1.6,0.5],"duration_s":0.2}}],
        "proximity_triggers":[{"id":"near","actor":"hero","pos":[0,1,0.5],"radius":0.15}]"#;
    let before = run(
        &dir,
        &format!(
            r#"{{"op":"shot","passes":[],"camera_out":"look_a.json","fps":30,"start_frame":0,"end_frame":10,{look}}}"#
        ),
    );
    let rb = &before.get("look_at_report").as_arr()[0];
    assert!(
        rb.get("max_turn_deg").as_f64() < 1e-6,
        "no gaze before the trigger: {rb:?}"
    );
    let after = run(
        &dir,
        &format!(
            r#"{{"op":"shot","passes":[],"camera_out":"look_b.json","fps":30,"start_frame":0,"end_frame":40,{look}}}"#
        ),
    );
    let ra = &after.get("look_at_report").as_arr()[0];
    assert!(
        (ra.get("fire_time_s").as_f64() - 11. / 30.).abs() < 1e-6,
        "{ra:?}"
    );
    let first = ra.get("first_turn_frame").as_f64();
    assert!((11. ..=13.).contains(&first), "{ra:?}");
    assert!(
        ra.get("end_turn_deg").as_f64() > 20.,
        "head should face the trigger target: {ra:?}"
    );
    assert_eq!(ra.get("on_trigger").as_str(), "near");
    // Head turns toward +X (target side) once triggered.
    let s_look = state_shot(&dir, "look_state", 40, look);
    let head = bone(&s_look, "hero", "head");
    let neck = bone(&s_look, "hero", "neck");
    assert!(head[0] - neck[0] >= -1e-9);
}

#[test]
fn sample_fps_quantizes_actor_pose() {
    let dir = common::temp_dir(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test_temporal_continuity")
            .join("stopmotion"),
    );
    build_assets(&dir);
    let render = |extra: &str, out: &str| {
        run(
            &dir,
            &format!(
                r#"{{"op":"shot","output":"{out}","format":"png_seq","start_frame":0,"end_frame":6,"fps":30,"size":64,"quality":"fast",
                "camera":{{"pos":[2.5,1.2,0.5],"target":[0,1.1,0.5],"fov_deg":45}},
                "actors":[{{"model":"hero.gltf","clip":"Walk"{extra}}}]}}"#
            ),
        );
        (0..=6)
            .map(|f| decode_png_rgb(&dir.join(out).join(format!("rgb_{f:04}.png"))).2)
            .collect::<Vec<_>>()
    };
    let stop = render(r#","sample_fps":6"#, "stop");
    for f in 1..5 {
        assert!(
            stop[f] == stop[0],
            "frames 0..4 share the 6 fps sample (frame {f})"
        );
    }
    assert!(stop[5] != stop[4], "frame 5 starts the next 6 fps sample");
    assert!(stop[6] == stop[5]);
    let smooth = render("", "smooth");
    assert!(smooth[1] != smooth[0], "control actor moves every frame");
    // State: clip time is quantized to the 1/6 s grid; the bones match inside the bucket.
    let body = r#""actors":[{"model":"hero.gltf","label":"g","clip":"Walk","sample_fps":6}]"#;
    let s1 = state_shot(&dir, "q1", 1, body);
    let s4 = state_shot(&dir, "q4", 4, body);
    let s5 = state_shot(&dir, "q5", 5, body);
    assert_eq!(actor(&s1, "g").get("clip_time_s").as_f64(), 0.);
    assert_eq!(bone(&s1, "g", "hand.R"), bone(&s4, "g", "hand.R"));
    assert!((actor(&s5, "g").get("clip_time_s").as_f64() - 1. / 6.).abs() < 1e-9);
    assert!(dist(bone(&s5, "g", "hips"), [0., 1., 1. / 6.]) < 1e-9);
}

#[test]
fn beats_clip_t0_and_actors_bounds_clamp() {
    let dir = common::temp_dir(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test_temporal_continuity")
            .join("clip_t0_bounds_clamp"),
    );
    build_assets(&dir);

    // (a) beats[].clip_t0 / clip_t1: non-loop, loop: true, and chain_root + inertialize.
    let ref_body = r#""actors":[{"model":"hero.gltf","label":"hero","beats":[{"t0":0,"t1":1,"clip":"Walk"}]}]"#;
    let s_ref_15 = state_shot(&dir, "ref_15", 15, ref_body);
    let ref_root_15 = actor(&s_ref_15, "hero").get("root").get("pos").v3();
    assert!(dist(ref_root_15, [0., 1., 0.5]) < 1e-5, "{ref_root_15:?}");

    let off_body = r#""actors":[{"model":"hero.gltf","label":"hero","beats":[{"t0":0,"t1":1,"clip":"Walk","clip_t0":0.5}]}]"#;
    let s_off_0 = state_shot(&dir, "off_0", 0, off_body);
    assert!(
        dist(
            actor(&s_off_0, "hero").get("root").get("pos").v3(),
            ref_root_15
        ) < 1e-6
    );
    assert!((actor(&s_off_0, "hero").get("clip_time_s").as_f64() - 0.5).abs() < 1e-9);
    let s_off_9 = state_shot(&dir, "off_9", 9, off_body);
    assert!(
        dist(
            actor(&s_off_9, "hero").get("root").get("pos").v3(),
            [0., 1., 0.8]
        ) < 1e-5
    );
    let s_off_24 = state_shot(&dir, "off_24", 24, off_body);
    assert!(
        dist(
            actor(&s_off_24, "hero").get("root").get("pos").v3(),
            [0., 1., 1.0]
        ) < 1e-5
    );
    assert!((actor(&s_off_24, "hero").get("clip_time_s").as_f64() - 1.0).abs() < 1e-9);

    // Optional clip_t1 clamps non-loop playback and defines loop sub-windows.
    let sub_body = r#""actors":[{"model":"hero.gltf","label":"hero","beats":[{"t0":0,"t1":1,"clip":"Walk","clip_t0":0.2,"clip_t1":0.7}]}]"#;
    let s_sub_24 = state_shot(&dir, "sub_24", 24, sub_body);
    assert!((actor(&s_sub_24, "hero").get("clip_time_s").as_f64() - 0.7).abs() < 1e-9);
    assert!(
        dist(
            actor(&s_sub_24, "hero").get("root").get("pos").v3(),
            [0., 1., 0.7]
        ) < 1e-5
    );

    let loop_body = r#""actors":[{"model":"hero.gltf","label":"hero","beats":[{"t0":0,"t1":1,"clip":"Walk","clip_t0":0.5,"loop":true}]}]"#;
    let s_loop_0 = state_shot(&dir, "loop_0", 0, loop_body);
    assert!(
        dist(
            actor(&s_loop_0, "hero").get("root").get("pos").v3(),
            [0., 1., 0.5]
        ) < 1e-5
    );
    let s_loop_18 = state_shot(&dir, "loop_18", 18, loop_body);
    assert!((actor(&s_loop_18, "hero").get("clip_time_s").as_f64() - 0.1).abs() < 1e-9);
    assert!(
        dist(
            actor(&s_loop_18, "hero").get("root").get("pos").v3(),
            [0., 1., 0.1]
        ) < 1e-5
    );

    let subloop_body = r#""actors":[{"model":"hero.gltf","label":"hero","beats":[{"t0":0,"t1":1,"clip":"Walk","clip_t0":0.2,"clip_t1":0.7,"loop":true}]}]"#;
    let s_subloop_18 = state_shot(&dir, "subloop_18", 18, subloop_body);
    assert!((actor(&s_subloop_18, "hero").get("clip_time_s").as_f64() - 0.3).abs() < 1e-9);
    assert!(
        dist(
            actor(&s_subloop_18, "hero").get("root").get("pos").v3(),
            [0., 1., 0.3]
        ) < 1e-5
    );

    // chain_root + inertialize into a clip_t0 beat: zero root pop and smooth upper-body transition.
    let inert_body = r#""actors":[{"model":"hero.gltf","label":"hero","beats":[
        {"t0":0,"t1":1,"clip":"Walk"},
        {"t0":1,"t1":2,"clip":"Strafe","model":"pack.gltf","clip_t0":0.5,"chain_root":true,"transition_mode":"inertialize","transition_frames":6}
    ]}]"#;
    let s_i29 = state_shot(&dir, "inert_29", 29, inert_body);
    let s_i30 = state_shot(&dir, "inert_30", 30, inert_body);
    let s_i33 = state_shot(&dir, "inert_33", 33, inert_body);
    let s_i45 = state_shot(&dir, "inert_45", 45, inert_body);
    let p29 = actor(&s_i29, "hero").get("root").get("pos").v3();
    let p30 = actor(&s_i30, "hero").get("root").get("pos").v3();
    let p45 = actor(&s_i45, "hero").get("root").get("pos").v3();
    assert!(dist(p29, [0., 1., 29. / 30.]) < 1e-4, "p29={p29:?}");
    assert!(dist(p30, [0., 1., 1.0]) < 1e-4, "p30={p30:?}");
    assert!((actor(&s_i30, "hero").get("clip_time_s").as_f64() - 0.5).abs() < 1e-9);
    assert!(dist(p45, [0.25, 1., 1.0]) < 1e-4, "p45={p45:?}");
    let hy30 = bone(&s_i30, "hero", "hand.R")[1];
    let hy33 = bone(&s_i33, "hero", "hand.R")[1];
    let hy45 = bone(&s_i45, "hero", "hand.R")[1];
    let raised = 1.45 + 0.55 * 60f64.to_radians().sin();
    assert!((hy30 - 1.45).abs() < 1e-3, "hy30={hy30}");
    assert!(
        hy30 < hy33 && hy33 < hy45,
        "inertial rise: {hy30} -> {hy33} -> {hy45}"
    );
    assert!((hy45 - raised).abs() < 1e-3, "hy45={hy45} vs {raised}");

    let (code_t1, err_t1) = run_raw(
        &dir,
        r#"{"op":"shot","passes":[],"camera_out":"bad_t1_cam.json","actors":[{"model":"hero.gltf","beats":[{"t0":0,"t1":1,"clip":"Walk","clip_t0":0.6,"clip_t1":0.4}]}]}"#,
    );
    assert_eq!(code_t1, 1);
    assert!(
        err_t1.get("error").as_str().contains("clip_t1"),
        "{err_t1:?}"
    );

    // (b) actors[].bounds_clamp (max_x + margin + soft_zone + oblique wall) applied BEFORE ik_targets & look_at.
    let bc_body = r#""actors":[{"model":"hero.gltf","label":"hero",
        "beats":[{"t0":0,"t1":1,"clip":"@rest","from":[0,0,0,0],"to":[1.8,0,1.2,0]}],
        "bounds_clamp":{
            "max_x":1.2,"margin":0.2,"soft_zone":0.3,
            "walls":[{"point":[0.9,0,0.9],"normal":[-1,0,-1],"margin":0.25,"soft_zone":0.35}]
        },
        "ik_targets":[{"bones":["upper_arm.R","forearm.R","hand.R"],"target_pos":[0.65,1.25,0.70],"from_frame":28,"to_frame":30}],
        "look_at":{"target":[1.10,1.67,1.20],"duration_s":0.0}
    }]"#;
    let wall_dist = |p: [f64; 3]| ((0.9 - p[0]) + (0.9 - p[2])) / 2.0_f64.sqrt();
    let mut bc_roots = Vec::new();
    let mut s_bc_30 = Val::Null;
    for f in [0usize, 14, 20, 25, 30] {
        let s = state_shot(&dir, &format!("bc_f{f}"), f, bc_body);
        let r = actor(&s, "hero").get("root").get("pos").v3();
        assert!(
            r[0] <= 1.2 - 0.2 + 1e-9,
            "frame {f} crossed max_x - margin: {r:?}"
        );
        assert!(
            wall_dist(r) >= 0.25 - 1e-9,
            "frame {f} crossed wall.margin: {r:?}, d={}",
            wall_dist(r)
        );
        assert!((r[1] - 1.0).abs() < 1e-6, "frame {f} altered Y: {r:?}");
        bc_roots.push(r);
        if f == 30 {
            s_bc_30 = s;
        }
    }
    assert!(
        dist(bc_roots[0], [0., 1., 0.]) < 1e-6,
        "frame 0 untouched: {:?}",
        bc_roots[0]
    );
    // At frame 14, raw root [0.84, 1.0, 0.56] is inside soft_zone and already smoothly pushed back.
    assert!(
        bc_roots[1][0] < 0.84 - 1e-3 && bc_roots[1][2] < 0.56 - 1e-3,
        "expected soft_zone pushback at frame 14: {:?}",
        bc_roots[1]
    );
    // IK and look_at solve in the clamped world space (target [0.65,1.25,0.70] is only reachable from clamped root).
    let hand_30 = bone(&s_bc_30, "hero", "hand.R");
    assert!(
        dist(hand_30, [0.65, 1.25, 0.70]) < 0.03,
        "clamped IK miss: {hand_30:?}"
    );
    let head_30 = bone(&s_bc_30, "hero", "head");
    let neck_30 = bone(&s_bc_30, "hero", "neck");
    assert!(
        head_30[0] - neck_30[0] >= -1e-9,
        "head pivot must stay aligned above neck while rotating toward +X: head={head_30:?}, neck={neck_30:?}"
    );
    let rep = run(
        &dir,
        &format!(
            r#"{{"op":"shot","passes":[],"camera_out":"bc_report_cam.json","fps":30,"start_frame":28,"end_frame":30,{bc_body}}}"#
        ),
    );
    assert!(
        rep.get("ik_report").as_arr()[0].get("max_error_m").as_f64() < 0.03,
        "{rep:?}"
    );
    // The goal is 0.36-0.38 m from the shoulder of a 0.55 m arm: in reach, though look_at turns the
    // chest after the solve and moves the hand off it, so there is no out-of-reach verdict.
    assert_eq!(
        rep.get("ik_report").as_arr()[0].get("unreachable_deficit_m"),
        &Val::Null,
        "{rep:?}"
    );
    assert!(
        rep.get("look_at_report").as_arr()[0]
            .get("end_turn_deg")
            .as_f64()
            > 10.0,
        "{rep:?}"
    );

    // Top-level shot.bounds_clamp hard clamp (soft_zone == 0) clamps strictly to max_x - margin.
    let top_body = r#""model":"hero.gltf","beats":[{"t0":0,"t1":1,"clip":"@rest","from":[0,0,0,0],"to":[2.5,0,0,0]}],"bounds_clamp":{"max_x":1.5,"margin":0.25,"soft_zone":0.0}"#;
    let s_top = state_shot(&dir, "bc_top_30", 30, top_body);
    let r_top = actor(&s_top, "0").get("root").get("pos").v3();
    assert!(
        (r_top[0] - 1.25).abs() < 1e-6,
        "top-level hard clamp: {r_top:?}"
    );

    let (code_bc, err_bc) = run_raw(
        &dir,
        r#"{"op":"shot","passes":[],"camera_out":"bad_bc_cam.json","actors":[{"model":"hero.gltf","bounds_clamp":{"min_x":0.0,"max_x":0.3,"margin":0.2}}]}"#,
    );
    assert_eq!(code_bc, 1);
    assert!(
        err_bc.get("error").as_str().contains("bounds_clamp"),
        "{err_bc:?}"
    );
}
