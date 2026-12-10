//! R2-01 timeline: beats/IK/look_at shots keep their bytes, a state file's own root bone still
//! chains, `rig_roles` reaches the actor timeline, `locomotion` is the actor's base pose.
mod common;
use common::{
    dist,
    json::{Val, parse_json},
    run_cli,
};

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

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

fn f32s(v: impl IntoIterator<Item = f32>) -> Vec<u8> {
    v.into_iter().flat_map(f32::to_le_bytes).collect()
}

/// Skinned boxes (one bone each) plus LINEAR animations, as `<name>.gltf` + `<name>.bin`.
fn write_gltf(
    dir: &Path,
    name: &str,
    bones: &[Bone],
    parts: &[(usize, [f32; 3], [f32; 3])],
    anims: &[(&str, Vec<Chan>)],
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
    let (mut verts, mut tris, mut joints) = (Vec::<[f32; 3]>::new(), Vec::<u16>::new(), vec![]);
    for &(bone, [x0, y0, z0], [x1, y1, z1]) in parts {
        let base = verts.len() as u16;
        verts.extend([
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
            tris.extend(t.map(|i: u16| base + i));
        }
        joints.extend([[bone as u8, 0, 0, 0]; 8]);
    }
    let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
    for v in &verts {
        for c in 0..3 {
            lo[c] = lo[c].min(v[c]);
            hi[c] = hi[c].max(v[c]);
        }
    }
    let (mut bin, mut views, mut accs) = (Vec::<u8>::new(), vec![], vec![]);
    let mut acc = |bytes: &[u8], ctype: u32, count: usize, ty: &str, extra: &str| {
        while bin.len() % 4 != 0 {
            bin.push(0);
        }
        views.push(format!(
            r#"{{"buffer":0,"byteOffset":{},"byteLength":{}}}"#,
            bin.len(),
            bytes.len()
        ));
        bin.extend_from_slice(bytes);
        accs.push(format!(
            r#"{{"bufferView":{},"componentType":{ctype},"count":{count},"type":"{ty}"{extra}}}"#,
            views.len() - 1
        ));
        accs.len() - 1
    };
    let pos = acc(
        &f32s(verts.iter().flatten().copied()),
        5126,
        verts.len(),
        "VEC3",
        &format!(
            r#","min":[{},{},{}],"max":[{},{},{}]"#,
            lo[0], lo[1], lo[2], hi[0], hi[1], hi[2]
        ),
    );
    let jnt = acc(&joints.concat(), 5121, verts.len(), "VEC4", "");
    let wgt = acc(
        &f32s((0..verts.len()).flat_map(|_| [1f32, 0., 0., 0.])),
        5126,
        verts.len(),
        "VEC4",
        "",
    );
    let idx = acc(
        &tris
            .iter()
            .flat_map(|i| i.to_le_bytes())
            .collect::<Vec<_>>(),
        5123,
        tris.len(),
        "SCALAR",
        "",
    );
    let ibm = acc(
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
    for (aname, chans) in anims {
        let (mut samplers, mut channels) = (vec![], vec![]);
        for (ci, c) in chans.iter().enumerate() {
            let tmax = c.times.iter().copied().fold(0f32, f32::max);
            let input = acc(
                &f32s(c.times.iter().copied()),
                5126,
                c.times.len(),
                "SCALAR",
                &format!(r#","min":[0],"max":[{tmax}]"#),
            );
            let ty = if c.path == "rotation" { "VEC4" } else { "VEC3" };
            let output = acc(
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
            r#"{{"name":"{aname}","samplers":[{}],"channels":[{}]}}"#,
            samplers.join(","),
            channels.join(",")
        ));
    }
    let mut nodes = vec![r#"{"name":"Body","mesh":0,"skin":0}"#.to_owned()];
    for (i, b) in bones.iter().enumerate() {
        let kids: Vec<String> = (0..bones.len())
            .filter(|&k| bones[k].parent == Some(i))
            .map(|k| (k + 1).to_string())
            .collect();
        let children = if kids.is_empty() {
            String::new()
        } else {
            format!(r#","children":[{}]"#, kids.join(","))
        };
        nodes.push(format!(
            r#"{{"name":"{}","translation":[{},{},{}]{children}}}"#,
            b.name, b.t[0], b.t[1], b.t[2]
        ));
    }
    let roots: Vec<String> = std::iter::once("0".to_owned())
        .chain(
            (0..bones.len())
                .filter(|&i| bones[i].parent.is_none())
                .map(|i| (i + 1).to_string()),
        )
        .collect();
    let joint_ids: Vec<String> = (1..=bones.len()).map(|i| i.to_string()).collect();
    let gltf = format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[{}]}}],"nodes":[{}],
"skins":[{{"joints":[{}],"inverseBindMatrices":{ibm}}}],
"materials":[{{"name":"{name}_mat","pbrMetallicRoughness":{{"baseColorFactor":[0.7,0.55,0.45,1],"metallicFactor":0,"roughnessFactor":0.8}}}}],
"meshes":[{{"name":"{name}_mesh","primitives":[{{"attributes":{{"POSITION":{pos},"JOINTS_0":{jnt},"WEIGHTS_0":{wgt}}},"indices":{idx},"material":0}}]}}],
"animations":[{}],
"buffers":[{{"byteLength":{},"uri":"{name}.bin"}}],"bufferViews":[{}],"accessors":[{}]}}"#,
        roots.join(","),
        nodes.join(","),
        joint_ids.join(","),
        anim_json.join(","),
        bin.len(),
        views.join(","),
        accs.join(","),
    );
    fs::write(dir.join(format!("{name}.bin")), &bin).unwrap();
    fs::write(dir.join(format!("{name}.gltf")), gltf).unwrap();
}

/// A biped, `.L` at +X, facing +Z (feet boxes reach forward). `hips` parents both thighs, so the
/// old and the new root pick agree on it.
fn hero_bones(tail: bool) -> Vec<Bone> {
    let b = |name, parent, t| Bone { name, parent, t };
    let mut v = vec![
        b("hips", None, [0., 1., 0.]),
        b("spine", Some(0), [0., 0.2, 0.]),
        b("chest", Some(1), [0., 0.2, 0.]),
        b("neck", Some(2), [0., 0.15, 0.]),
        b("head", Some(3), [0., 0.12, 0.]),
        b("upper_arm.R", Some(2), [-0.2, 0.05, 0.]),
        b("forearm.R", Some(5), [-0.3, 0., 0.]),
        b("hand.R", Some(6), [-0.25, 0., 0.]),
        b("upper_arm.L", Some(2), [0.2, 0.05, 0.]),
        b("thigh.L", Some(0), [0.1, -0.05, 0.]),
        b("shin.L", Some(9), [0., -0.45, 0.]),
        b("foot.L", Some(10), [0., -0.45, 0.]),
        b("thigh.R", Some(0), [-0.1, -0.05, 0.]),
        b("shin.R", Some(12), [0., -0.45, 0.]),
        b("foot.R", Some(13), [0., -0.45, 0.]),
    ];
    if tail {
        v.push(b("tail", Some(0), [0., -0.05, -0.15]));
    }
    v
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
        (9, [0.05, 0.5, -0.05], [0.15, 0.95, 0.05]),
        (10, [0.05, 0.1, -0.05], [0.15, 0.5, 0.05]),
        (11, [0.04, 0., -0.05], [0.16, 0.1, 0.2]),
        (12, [-0.15, 0.5, -0.05], [-0.05, 0.95, 0.05]),
        (13, [-0.15, 0.1, -0.05], [-0.05, 0.5, 0.05]),
        (14, [-0.16, 0., -0.05], [-0.04, 0.1, 0.2]),
    ]
}

/// hero.gltf: "Walk" moves hips +Z 0 -> 1 m over 1 s. pack.gltf (extra `tail` bone, so beats
/// retarget it by name): "Strafe" moves hips +X 0 -> 0.5 m and raises upper_arm.R 60 deg.
/// tall.gltf: a static `Hips` above `Pelv`, which parents both thighs 0.2 m forward of `Hips`.
fn build_assets(dir: &Path) {
    let walk = Chan {
        bone: 0,
        path: "translation",
        times: vec![0., 1.],
        vals: vec![vec![0., 1., 0.], vec![0., 1., 1.]],
    };
    write_gltf(
        dir,
        "hero",
        &hero_bones(false),
        &hero_parts(),
        &[("Walk", vec![walk])],
    );
    let (s, c) = (30f32.to_radians().sin(), 30f32.to_radians().cos());
    let strafe = vec![
        Chan {
            bone: 0,
            path: "translation",
            times: vec![0., 1.],
            vals: vec![vec![0., 1., 0.], vec![0.5, 1., 0.]],
        },
        Chan {
            bone: 5,
            path: "rotation",
            times: vec![0., 1.],
            vals: vec![vec![0., 0., -s, c], vec![0., 0., -s, c]],
        },
    ];
    write_gltf(
        dir,
        "pack",
        &hero_bones(true),
        &hero_parts(),
        &[("Strafe", strafe)],
    );
    let b = |name, parent, t| Bone { name, parent, t };
    let tall = [
        b("Hips", None, [0., 1., 0.]),
        b("Pelv", Some(0), [0., 0., 0.2]),
        b("spine", Some(1), [0., 0.2, 0.]),
        b("chest", Some(2), [0., 0.2, 0.]),
        b("neck", Some(3), [0., 0.15, 0.]),
        b("head", Some(4), [0., 0.12, 0.]),
        b("thigh.L", Some(1), [0.1, -0.05, 0.]),
        b("shin.L", Some(6), [0., -0.45, 0.]),
        b("foot.L", Some(7), [0., -0.45, 0.]),
        b("thigh.R", Some(1), [-0.1, -0.05, 0.]),
        b("shin.R", Some(9), [0., -0.45, 0.]),
        b("foot.R", Some(10), [0., -0.45, 0.]),
    ];
    let tall_parts: [(usize, [f32; 3], [f32; 3]); 10] = [
        (0, [-0.05, 0.95, -0.05], [0.05, 1.05, 0.05]),
        (1, [-0.15, 0.85, 0.1], [0.15, 1.2, 0.3]),
        (3, [-0.18, 1.2, 0.1], [0.18, 1.5, 0.3]),
        (5, [-0.1, 1.5, 0.1], [0.1, 1.75, 0.32]),
        (6, [0.05, 0.5, 0.15], [0.15, 0.95, 0.25]),
        (7, [0.05, 0.1, 0.15], [0.15, 0.5, 0.25]),
        (8, [0.04, 0., 0.15], [0.16, 0.1, 0.4]),
        (9, [-0.15, 0.5, 0.15], [-0.05, 0.95, 0.25]),
        (10, [-0.15, 0.1, 0.15], [-0.05, 0.5, 0.25]),
        (11, [-0.16, 0., 0.15], [-0.04, 0.1, 0.4]),
    ];
    write_gltf(dir, "tall", &tall, &tall_parts, &[]);
}

fn assets(name: &str) -> PathBuf {
    let dir = common::temp_dir(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test_thin_w3_r2_01")
            .join(name),
    );
    build_assets(&dir);
    dir
}

fn submit(exe: &str, dir: &Path, job: &str) -> (i32, Val) {
    let mut child = Command::new(exe)
        .args(["submit", "--standalone", "--json", "-"])
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(job.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let stdout = String::from_utf8(out.stdout).unwrap();
    (out.status.code().unwrap_or(1), parse_json(&stdout))
}
fn run(dir: &Path, job: &str) -> Val {
    let (code, v) = submit(common::bin(), dir, job);
    assert_eq!(code, 0, "formframe failed for {job}\n -> {v:?}");
    v.get("result").clone()
}
fn error(dir: &Path, job: &str) -> String {
    let out = run_cli(
        &["submit", "--standalone", "--json", "-"],
        Some(job),
        Some(dir),
    );
    assert!(!out.status.success(), "expected a rejection of {job}");
    parse_json(&String::from_utf8(out.stdout).unwrap())
        .get("error")
        .as_str()
        .to_owned()
}
fn v3(v: &Val) -> [f64; 3] {
    let a = v.as_arr();
    [a[0].as_f64(), a[1].as_f64(), a[2].as_f64()]
}
/// `state_out` of a pixel-less shot over frames 0..=end (`end` None = the actor duration).
fn state(dir: &Path, name: &str, end: Option<usize>, actors: &str, extra: &str) -> Val {
    let window = end.map_or(String::new(), |e| {
        format!(r#""start_frame":0,"end_frame":{e},"#)
    });
    run(
        dir,
        &format!(
            r#"{{"op":"shot","passes":[],"camera_out":"{name}_cam.json","fps":30,{window}"state_out":"{name}.json",{extra}"actors":[{actors}]}}"#
        ),
    );
    parse_json(&fs::read_to_string(dir.join(format!("{name}.json"))).unwrap())
}
fn actor0(s: &Val) -> &Val {
    &s.get("actors").as_arr()[0]
}

/// The pre-wave-3 executable that the byte comparison runs against.
fn baseline_exe() -> Option<String> {
    let exe = std::env::var("FORMFRAME_BASELINE_EXE")
        .unwrap_or_else(|_| r"D:\utill\fixwork\target_thin_base\release\formframe.exe".to_owned());
    Path::new(&exe).exists().then_some(exe)
}

fn files(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut v: Vec<(String, Vec<u8>)> = fs::read_dir(dir)
        .unwrap()
        .map(|e| {
            let p = e.unwrap().path();
            (
                p.file_name().unwrap().to_string_lossy().into_owned(),
                fs::read(&p).unwrap(),
            )
        })
        .collect();
    v.sort();
    v
}

/// A request without the new fields (chained multi-GLB beats with a crossfade, an IK window, a
/// look_at) writes the same frames and state as the pre-wave-3 build and reports the same IK and
/// gaze measurements.
#[test]
fn beats_ik_look_at_shot_matches_the_baseline_bytes() {
    let Some(base) = baseline_exe() else {
        eprintln!("skipped: no baseline executable (set FORMFRAME_BASELINE_EXE)");
        return;
    };
    let dir = assets("old");
    let job = |out: &str| {
        format!(
            r#"{{"op":"shot","renderer":"cpu","output":"{out}","format":"png_seq","start_frame":24,"end_frame":40,"fps":30,"size":48,
            "quality":"fast","lighting":"studio","floor":false,"state_out":"{out}.json",
            "camera":{{"pos":[2.6,1.3,1.4],"target":[0,1.1,0.9],"fov_deg":50}},
            "actors":[{{"model":"hero.gltf","label":"hero",
              "beats":[{{"t0":0,"t1":1,"clip":"Walk"}},{{"t0":1,"t1":2,"clip":"Strafe","model":"pack.gltf","chain_root":true,"crossfade_s":0.2}}],
              "ik_targets":[{{"bones":["upper_arm.R","forearm.R","hand.R"],"target_pos":[-0.3,1.2,1.4],"from_frame":26,"to_frame":36,"ease_in_f":3,"ease_out_f":3}}],
              "look_at":{{"target":[2,1.6,1.2]}}}}]}}"#
        )
    };
    let (code, old) = submit(&base, &dir, &job("base"));
    assert_eq!(code, 0, "baseline failed: {old:?}");
    let new = run(&dir, &job("new"));
    let (old_frames, new_frames) = (files(&dir.join("base")), files(&dir.join("new")));
    assert_eq!(old_frames.len(), 17);
    assert!(
        old_frames == new_frames,
        "rendered frames differ from the baseline"
    );
    assert_eq!(
        fs::read(dir.join("base.json")).unwrap(),
        fs::read(dir.join("new.json")).unwrap(),
        "state_out differs from the baseline"
    );
    let old = old.get("result");
    for key in ["ik_report", "look_at_report"] {
        let (a, b) = (old.get(key).as_arr(), new.get(key).as_arr());
        assert_eq!(a.len(), b.len(), "{key}");
        for (ra, rb) in a.iter().zip(b) {
            for (k, va) in ra.as_obj() {
                match (va, rb.get(k)) {
                    // the baseline prints every digit, the reply now 6 significant
                    (Val::Num(x), Val::Num(y)) => {
                        assert!((x - y).abs() <= 1e-5 * x.abs(), "{key}.{k}: {x} vs {y}")
                    }
                    (va, vb) => assert_eq!(va, vb, "{key}.{k}"),
                }
            }
        }
    }
}

/// The root bone is the bone that parents both thighs; a state file names the bone its root
/// position belongs to, and that bone continues when the model has it.
#[test]
fn state_files_chain_the_root_bone_they_name() {
    let dir = assets("state");
    let s = state(
        &dir,
        "plain",
        Some(0),
        r#"{"model":"tall.gltf","label":"t"}"#,
        "",
    );
    assert_eq!(actor0(&s).get("root").get("bone").as_str(), "Pelv", "{s:?}");

    let inherit = |name: &str, bone: &str| {
        fs::write(
            dir.join(format!("{name}_in.json")),
            format!(
                r#"{{"formframe_state":1,"actors":[{{"key":"t","index":0,"pos":[2,0,3],"root":{{"bone":"{bone}","pos":[2,1,3],"yaw_deg":90}}}}]}}"#
            ),
        )
        .unwrap();
        state(
            &dir,
            name,
            Some(0),
            r#"{"model":"tall.gltf","label":"t","inherit_state":true}"#,
            &format!(r#""initial_state":"{name}_in.json","#),
        )
    };
    // A state written when `Hips` was the root pick: Hips continues at the saved point; yaw 90
    // turns the rig's +Z toward +X, so Pelv (0.2 m ahead of Hips) sits 0.2 m along +X.
    let old = inherit("old", "Hips");
    let bones = actor0(&old).get("bones");
    assert!(dist(v3(bones.get("Hips")), [2., 1., 3.]) < 1e-6, "{old:?}");
    assert!(dist(v3(bones.get("Pelv")), [2.2, 1., 3.]) < 1e-6, "{old:?}");
    // A state naming the current root continues that bone.
    let new = inherit("new", "Pelv");
    let bones = actor0(&new).get("bones");
    assert!(dist(v3(bones.get("Pelv")), [2., 1., 3.]) < 1e-6, "{new:?}");
    assert!(dist(v3(bones.get("Hips")), [1.8, 1., 3.]) < 1e-6, "{new:?}");
}

/// `actors[].rig_roles` reaches the actor timeline: the root that chains and snapshots follows it.
#[test]
fn rig_roles_choose_the_actor_root() {
    let dir = assets("roles");
    let s = state(
        &dir,
        "roles",
        Some(0),
        r#"{"model":"tall.gltf","label":"t","rig_roles":{"pelvis":"Hips"}}"#,
        "",
    );
    assert_eq!(actor0(&s).get("root").get("bone").as_str(), "Hips", "{s:?}");
}

/// `locomotion` replaces the clip as the actor's base pose: one source per actor, and the root
/// travels the planned distance along the rig's front (+Z).
#[test]
fn locomotion_is_the_actor_base_pose() {
    let dir = assets("loco");
    let e = error(
        &dir,
        r#"{"op":"shot","passes":[],"camera_out":"c.json","actors":[{"model":"hero.gltf","clip":"Walk","locomotion":{"moves":[{"do":"walk","dist_m":1}]}}]}"#,
    );
    assert!(e.contains("locomotion") && e.contains("clip"), "{e}");

    let start = state(
        &dir,
        "rest",
        Some(0),
        r#"{"model":"hero.gltf","label":"h"}"#,
        "",
    );
    let walked = state(
        &dir,
        "walk",
        None,
        r#"{"model":"hero.gltf","label":"h","locomotion":{"moves":[{"do":"walk","dist_m":1}]}}"#,
        "",
    );
    assert_eq!(actor0(&walked).get("clip").as_str(), "@locomotion");
    let (a, b) = (
        v3(actor0(&start).get("root").get("pos")),
        v3(actor0(&walked).get("root").get("pos")),
    );
    assert!((b[2] - a[2] - 1.).abs() < 0.15, "{a:?} -> {b:?}");
    assert!((b[0] - a[0]).abs() < 0.1, "{a:?} -> {b:?}");
}
