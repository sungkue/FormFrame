mod common;
use common::glb::{Gltf, append_box_bone, build_glb, mat4_trans};
use common::json::{Val, parse_json};
use common::{TempDir, run_cli};
use std::{fs, path::Path};

/// Writes `name`: nodes `(name, parent, world position)` listed parents first, every node a
/// skin joint, and a skinned box per `(lo, hi, joint)`.
fn write_rig(
    dir: &Path,
    name: &str,
    nodes: &[(&str, Option<usize>, [f32; 3])],
    boxes: &[([f32; 3], [f32; 3], u8)],
) {
    let (mut verts, mut joints, mut weights, mut tris) = (vec![], vec![], vec![], vec![]);
    for &(lo, hi, j) in boxes {
        append_box_bone(&mut verts, &mut joints, &mut weights, &mut tris, lo, hi, j);
    }
    let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
    for p in &verts {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    let mut g = Gltf {
        bin: vec![],
        bvs: vec![],
        accs: vec![],
    };
    let flat: Vec<f32> = verts.iter().flatten().copied().collect();
    let pos = g.f32s(&flat, "VEC3", verts.len(), Some((lo, hi)));
    let flat: Vec<u16> = joints.iter().flatten().map(|&j| j as u16).collect();
    let jnt = g.u16s(&flat, "VEC4", joints.len());
    let flat: Vec<f32> = weights.iter().flatten().copied().collect();
    let wgt = g.f32s(&flat, "VEC4", weights.len(), None);
    let flat: Vec<u16> = tris.iter().flatten().copied().collect();
    let idx = g.u16s(&flat, "SCALAR", flat.len());
    let flat: Vec<f32> = nodes
        .iter()
        .flat_map(|n| mat4_trans(n.2.map(|x| -x)))
        .collect();
    let ibm = g.f32s(&flat, "MAT4", nodes.len(), None);
    let node_json: Vec<String> = nodes
        .iter()
        .enumerate()
        .map(|(i, (name, parent, w))| {
            let base = parent.map_or([0.; 3], |p| nodes[p].2);
            let kids: Vec<String> = (0..nodes.len())
                .filter(|&k| nodes[k].1 == Some(i))
                .map(|k| k.to_string())
                .collect();
            format!(
                r#"{{"name":"{name}","translation":[{},{},{}],"children":[{}]}}"#,
                w[0] - base[0],
                w[1] - base[1],
                w[2] - base[2],
                kids.join(",")
            )
        })
        .collect();
    let n = nodes.len();
    let doc = format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0,{n}]}}],
"nodes":[{},{{"name":"Body","mesh":0,"skin":0}}],
"meshes":[{{"primitives":[{{"attributes":{{"POSITION":{pos},"JOINTS_0":{jnt},"WEIGHTS_0":{wgt}}},"indices":{idx}}}]}}],
"skins":[{{"joints":[{}],"inverseBindMatrices":{ibm}}}],
"buffers":[{{"byteLength":{}}}],"bufferViews":[{}],"accessors":[{}]}}"#,
        node_json.join(","),
        (0..n).map(|i| i.to_string()).collect::<Vec<_>>().join(","),
        g.bin.len(),
        g.bvs.join(","),
        g.accs.join(",")
    );
    fs::write(dir.join(name), build_glb(&doc, &g.bin)).unwrap();
}

/// A biped whose `.L` bones sit at -X while its feet boxes reach +Z: the labels say front -Z,
/// the feet say +Z.
fn mirrored(dir: &Path) {
    let nodes = [
        ("root", None, [0., 0., 0.]),
        ("pelvis", Some(0), [0., 0.9, 0.]),
        ("thigh.L", Some(1), [-0.1, 0.85, 0.]),
        ("shin.L", Some(2), [-0.1, 0.45, 0.]),
        ("foot.L", Some(3), [-0.1, 0.08, 0.]),
        ("thigh.R", Some(1), [0.1, 0.85, 0.]),
        ("shin.R", Some(5), [0.1, 0.45, 0.]),
        ("foot.R", Some(6), [0.1, 0.08, 0.]),
        ("spine", Some(1), [0., 1.1, 0.]),
        ("upper.L", Some(8), [-0.2, 1.4, 0.]),
        ("fore.L", Some(9), [-0.4, 1.2, 0.]),
        ("hand.L", Some(10), [-0.5, 1.0, 0.]),
        ("upper.R", Some(8), [0.2, 1.4, 0.]),
        ("fore.R", Some(12), [0.4, 1.2, 0.]),
        ("hand.R", Some(13), [0.5, 1.0, 0.]),
        ("head", Some(8), [0., 1.6, 0.]),
    ];
    let boxes = [
        ([-0.15, 0.0, -0.05], [-0.05, 0.1, 0.25], 4),
        ([0.05, 0.0, -0.05], [0.15, 0.1, 0.25], 7),
        ([-0.15, 0.8, -0.1], [0.15, 1.2, 0.1], 1),
        ([-0.1, 1.5, -0.1], [0.1, 1.8, 0.1], 15),
    ];
    write_rig(dir, "mirrored.glb", &nodes, &boxes);
}

/// A quadruped facing -Z with `.L` at -X: a static `Hips` above `pelvis` (which parents both
/// thighs), a ribcage parenting both clavicles, a `Head` with eyes and jaw, and a tail.
fn quad(dir: &Path) {
    let nodes = [
        ("Root", None, [0., 0., 0.]),
        ("Hips", Some(0), [0., 0.8, 0.3]),
        ("pelvis", Some(1), [0., 0.8, 0.3]),
        ("thigh.L", Some(2), [-0.15, 0.75, 0.3]),
        ("shin.L", Some(3), [-0.15, 0.4, 0.35]),
        ("foot.L", Some(4), [-0.15, 0.05, 0.3]),
        ("thigh.R", Some(2), [0.15, 0.75, 0.3]),
        ("shin.R", Some(6), [0.15, 0.4, 0.35]),
        ("foot.R", Some(7), [0.15, 0.05, 0.3]),
        ("spine", Some(2), [0., 0.85, 0.]),
        ("ribcage", Some(9), [0., 0.85, -0.3]),
        ("clavicle.L", Some(10), [-0.12, 0.8, -0.35]),
        ("upperarm.L", Some(11), [-0.15, 0.7, -0.35]),
        ("forearm.L", Some(12), [-0.15, 0.4, -0.35]),
        ("hand.L", Some(13), [-0.15, 0.05, -0.35]),
        ("clavicle.R", Some(10), [0.12, 0.8, -0.35]),
        ("upperarm.R", Some(15), [0.15, 0.7, -0.35]),
        ("forearm.R", Some(16), [0.15, 0.4, -0.35]),
        ("hand.R", Some(17), [0.15, 0.05, -0.35]),
        ("neck", Some(10), [0., 0.9, -0.45]),
        ("Head", Some(19), [0., 0.95, -0.6]),
        ("Head_LEye", Some(20), [-0.05, 1.0, -0.7]),
        ("Head_REye", Some(20), [0.05, 1.0, -0.7]),
        ("Head_jaw", Some(20), [0., 0.88, -0.68]),
        ("tail", Some(2), [0., 0.85, 0.45]),
        ("tail_1", Some(24), [0., 0.8, 0.7]),
    ];
    let boxes = [
        ([-0.2, 0.7, -0.4], [0.2, 0.95, 0.4], 9),
        ([-0.08, 0.85, -0.75], [0.08, 1.05, -0.5], 20),
        ([-0.2, 0.0, 0.25], [-0.1, 0.1, 0.35], 5),
        ([0.1, 0.0, 0.25], [0.2, 0.1, 0.35], 8),
        ([-0.2, 0.0, -0.4], [-0.1, 0.1, -0.3], 14),
        ([0.1, 0.0, -0.4], [0.2, 0.1, -0.3], 18),
    ];
    write_rig(dir, "quad.glb", &nodes, &boxes);
}

fn run(dir: &Path, job: &str) -> Val {
    let out = run_cli(
        &["submit", "--standalone", "--threads", "1", "--json", "-"],
        Some(job),
        Some(dir),
    );
    parse_json(&String::from_utf8(out.stdout).unwrap())
}
fn names(v: &Val) -> Vec<&str> {
    v.as_arr().iter().map(Val::as_str).collect()
}
fn vec3(v: &Val) -> Vec<f64> {
    v.as_arr().iter().map(Val::as_f64).collect()
}

#[test]
fn inspect_accepts_rig_roles_and_rejects_an_unknown_role() {
    let dir = TempDir::new("w3k_body_schema");
    quad(dir.path());
    let ok = run(
        dir.path(),
        r#"{"op":"inspect","model":"quad.glb","rig_roles":{"head":"Head","front":[0,0,-1]}}"#,
    );
    assert_eq!(ok.get("error"), &Val::Null, "{ok:?}");
    let bad = run(
        dir.path(),
        r#"{"op":"inspect","model":"quad.glb","rig_roles":{"wing.L":["Head"]}}"#,
    );
    let e = bad.get("error").as_str();
    assert!(e.contains("rig_roles") && e.contains("wing.L"), "{e}");
}

#[test]
fn inspect_quad_reports_its_body_in_every_mode() {
    let dir = TempDir::new("w3k_body_quad");
    quad(dir.path());
    for extra in ["", r#","deep":true"#, r#","compact":true"#] {
        let v = run(
            dir.path(),
            &format!(r#"{{"op":"inspect","model":"quad.glb"{extra}}}"#),
        );
        let b = v.get("result").get("body");
        assert_eq!(b.get("plan").as_str(), "quadruped", "{extra}: {v:?}");
        assert_eq!(b.get("roles").get("pelvis").as_str(), "pelvis");
        assert_eq!(b.get("roles").get("chest").as_str(), "ribcage");
        assert_eq!(b.get("roles").get("head").as_str(), "Head");
        assert_eq!(b.get("roles").get("eye.L").as_str(), "Head_LEye");
        assert_eq!(vec3(b.get("front")), [0., 0., -1.]);
        assert_eq!(b.get("front_src").as_str(), "names");
        assert_eq!(
            names(b.get("chains").get("front_leg.L")),
            ["clavicle.L", "upperarm.L", "forearm.L", "hand.L"]
        );
        assert_eq!(names(b.get("chains").get("tail")), ["tail", "tail_1"]);
    }
}

#[test]
fn inspect_mirrored_takes_the_front_from_the_feet() {
    let dir = TempDir::new("w3k_body_mirrored");
    mirrored(dir.path());
    let v = run(dir.path(), r#"{"op":"inspect","model":"mirrored.glb"}"#);
    let b = v.get("result").get("body");
    assert_eq!(vec3(b.get("front")), [0., 0., 1.], "{v:?}");
    assert_eq!(b.get("front_src").as_str(), "geometry");
    assert!(b.get("mirrored").as_bool());
    assert_eq!(
        names(b.get("chains").get("arm.L")),
        ["upper.L", "fore.L", "hand.L"]
    );
    let rows = b.get("votes").get("rows").as_arr();
    let feet = rows
        .iter()
        .find(|r| r.as_arr()[0].as_str() == "feet_mesh")
        .expect("feet_mesh vote");
    let yaw = feet.as_arr()[1].as_f64();
    assert!(yaw.min(360. - yaw) < 1., "feet_mesh yaw {yaw}");
    // an override wins and is reported as such
    let v = run(
        dir.path(),
        r#"{"op":"inspect","model":"mirrored.glb","rig_roles":{"front":[0,0,-1]}}"#,
    );
    let b = v.get("result").get("body");
    assert_eq!(
        (vec3(b.get("front")), b.get("front_src").as_str()),
        (vec![0., 0., -1.], "override")
    );
}

#[test]
fn a_bad_rig_roles_bone_names_its_field() {
    let dir = TempDir::new("w3k_body_bad_bone");
    mirrored(dir.path());
    let v = run(
        dir.path(),
        r#"{"op":"inspect","model":"mirrored.glb","rig_roles":{"arm.L":["upper.L","elbow.L","hand.L"]}}"#,
    );
    let e = v.get("error").as_str();
    assert!(
        e.starts_with("rig_roles.arm.L[1]: missing bone elbow.L"),
        "{e}"
    );
}
