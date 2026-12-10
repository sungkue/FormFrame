mod common;
use common::glb::{Gltf, append_box_bone, build_glb, mat4_trans};
use common::json::{Val, parse_json};
use common::{TempDir, run_cli_checked};
use std::{fs, path::Path};

/// Unit quaternion [x, y, z, w] turning `deg` about `axis` (0 = X, 1 = Y).
fn quat(axis: usize, deg: f32) -> [f32; 4] {
    let h = deg.to_radians() / 2.0;
    let mut q = [0.0, 0.0, 0.0, h.cos()];
    q[axis] = h.sin();
    q
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn rot(q: [f32; 4], v: [f32; 3]) -> [f32; 3] {
    let [x, y, z, w] = q;
    let t = [
        2.0 * (y * v[2] - z * v[1]),
        2.0 * (z * v[0] - x * v[2]),
        2.0 * (x * v[1] - y * v[0]),
    ];
    [
        v[0] + w * t[0] + (y * t[2] - z * t[1]),
        v[1] + w * t[1] + (z * t[0] - x * t[2]),
        v[2] + w * t[2] + (x * t[1] - y * t[0]),
    ]
}

/// `rig.glb`: a skinned biped at rest, feet on y = 0, one closed box per joint. `hips` turns the
/// `Hips` joint; its children carry the inverse turn, so every other joint keeps the world axes and
/// the mesh does not move. `left` is the x sign of the `.L` joints, `toes` the z sign the feet and
/// toes point to (the measured front: labels and feet agree).
fn biped(dir: &Path, hips: [f32; 4], left: f32, toes: f32) {
    let x = 0.1 * left;
    let joints: [(&str, Option<usize>, [f32; 3]); 11] = [
        ("Hips", None, [0.0, 0.95, 0.0]),
        ("Chest", Some(0), [0.0, 1.35, 0.0]),
        ("Head", Some(1), [0.0, 1.65, 0.0]),
        ("thigh.L", Some(0), [x, 0.9, 0.0]),
        ("shin.L", Some(3), [x, 0.5, 0.0]),
        ("foot.L", Some(4), [x, 0.08, 0.0]),
        ("toe.L", Some(5), [x, 0.02, 0.14 * toes]),
        ("thigh.R", Some(0), [-x, 0.9, 0.0]),
        ("shin.R", Some(7), [-x, 0.5, 0.0]),
        ("foot.R", Some(8), [-x, 0.08, 0.0]),
        ("toe.R", Some(9), [-x, 0.02, 0.14 * toes]),
    ];
    let z = |a: f32, b: f32| if toes > 0.0 { [a, b] } else { [-b, -a] };
    let (mut verts, mut js, mut ws, mut tris) = (vec![], vec![], vec![], vec![]);
    for (k, &(name, _, p)) in joints.iter().enumerate() {
        let (lo, hi) = match name {
            "Hips" => ([-0.15, 0.85, -0.1], [0.15, 1.05, 0.1]),
            "Chest" => ([-0.18, 1.05, -0.1], [0.18, 1.5, 0.1]),
            "Head" => ([-0.1, 1.5, -0.1], [0.1, 1.75, 0.1]),
            n if n.starts_with("thigh") => ([p[0] - 0.06, 0.5, -0.06], [p[0] + 0.06, 0.9, 0.06]),
            n if n.starts_with("shin") => ([p[0] - 0.05, 0.12, -0.05], [p[0] + 0.05, 0.5, 0.05]),
            n if n.starts_with("foot") => {
                let [z0, z1] = z(-0.04, 0.1);
                ([p[0] - 0.05, 0.0, z0], [p[0] + 0.05, 0.12, z1])
            }
            _ => {
                let [z0, z1] = z(0.1, 0.18);
                ([p[0] - 0.04, 0.0, z0], [p[0] + 0.04, 0.05, z1])
            }
        };
        append_box_bone(&mut verts, &mut js, &mut ws, &mut tris, lo, hi, k as u8);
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
    let flat_pos: Vec<f32> = verts.iter().flatten().copied().collect();
    let pos = g.f32s(&flat_pos, "VEC3", verts.len(), Some((lo, hi)));
    let flat_jnt: Vec<u16> = js.iter().flatten().map(|&j| j as u16).collect();
    let jnt = g.u16s(&flat_jnt, "VEC4", js.len());
    let flat_wgt: Vec<f32> = ws.iter().flatten().copied().collect();
    let wgt = g.f32s(&flat_wgt, "VEC4", ws.len(), None);
    let flat_idx: Vec<u16> = tris.iter().flatten().copied().collect();
    let idx = g.u16s(&flat_idx, "SCALAR", flat_idx.len());
    let back = [-hips[0], -hips[1], -hips[2], hips[3]];
    let mut ibm: Vec<f32> = vec![];
    let mut nodes: Vec<String> = vec![];
    for (k, &(name, parent, p)) in joints.iter().enumerate() {
        let (t, r) = match parent {
            None => (p, hips),
            Some(0) => (rot(back, sub(p, joints[0].2)), back),
            Some(q) => (sub(p, joints[q].2), [0.0, 0.0, 0.0, 1.0]),
        };
        if k == 0 {
            // inverse bind = (turn^-1, -turn^-1 * position), column-major
            for c in [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]] {
                let c = rot(back, c);
                ibm.extend([c[0], c[1], c[2], 0.0]);
            }
            let o = rot(back, p);
            ibm.extend([-o[0], -o[1], -o[2], 1.0]);
        } else {
            ibm.extend(mat4_trans([-p[0], -p[1], -p[2]]));
        }
        let kids: Vec<String> = (0..joints.len())
            .filter(|&c| joints[c].1 == Some(k))
            .map(|c| c.to_string())
            .collect();
        let kids = if kids.is_empty() {
            String::new()
        } else {
            format!(r#","children":[{}]"#, kids.join(","))
        };
        nodes.push(format!(
            r#"{{"name":"{name}","translation":[{},{},{}],"rotation":[{},{},{},{}]{kids}}}"#,
            t[0], t[1], t[2], r[0], r[1], r[2], r[3]
        ));
    }
    let ibm = g.f32s(&ibm, "MAT4", joints.len(), None);
    let doc = format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0,11]}}],
"nodes":[{},{{"name":"Body","mesh":0,"skin":0}}],
"meshes":[{{"primitives":[{{"attributes":{{"POSITION":{pos},"JOINTS_0":{jnt},"WEIGHTS_0":{wgt}}},"indices":{idx}}}]}}],
"skins":[{{"joints":[0,1,2,3,4,5,6,7,8,9,10],"inverseBindMatrices":{ibm}}}],
"buffers":[{{"byteLength":{}}}],"bufferViews":[{}],"accessors":[{}]}}"#,
        nodes.join(","),
        g.bin.len(),
        g.bvs.join(","),
        g.accs.join(",")
    );
    fs::write(dir.join("rig.glb"), build_glb(&doc, &g.bin)).unwrap();
}

/// Frame 0 of `camera_out` for a tracks-only shot of `rig.glb` with `camera.shot_size = size`.
fn framed(dir: &Path, size: &str) -> Val {
    run_cli_checked(
        dir,
        Some(1),
        &format!(
            r#"{{"op":"shot","model":"rig.glb","fps":30,"start_frame":0,"end_frame":0,
              "width":64,"height":64,"passes":[],"camera_out":"{size}.json","camera":{{"shot_size":"{size}"}}}}"#
        ),
    );
    parse_json(&fs::read_to_string(dir.join(format!("{size}.json"))).unwrap())
        .get("frames")
        .as_arr()[0]
        .clone()
}

fn vec3(v: &Val) -> [f64; 3] {
    let a = v.as_arr();
    [a[0].as_f64(), a[1].as_f64(), a[2].as_f64()]
}

/// Camera yaw about +Y seen from the target (0 = eye on +Z, + toward +X) and pitch, in degrees.
fn eye_angles(frame: &Val) -> (f64, f64) {
    let (p, t) = (vec3(frame.get("pos")), vec3(frame.get("target")));
    let d = [p[0] - t[0], p[1] - t[1], p[2] - t[2]];
    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    let yaw = d[0].atan2(d[2]).to_degrees();
    (yaw, (d[1] / len).asin().to_degrees())
}

fn assert_yaw(got: f64, want: f64, what: &str) {
    let diff = (got - want + 540.0).rem_euclid(360.0) - 180.0;
    assert!(diff.abs() < 1e-3, "{what}: yaw {got}, want {want}");
}

/// The shot_size yaw is measured from the subject's facing (`tool preset shot_size`: `full` 15 deg,
/// `medium` 12 deg). A hips forward within 45 deg of the measured front is kept, so this rig frames
/// exactly as before: hips turned 30 deg toward +X, labels and feet facing +Z.
#[test]
fn hips_forward_near_the_measured_front_frames_as_before() {
    let tmp = TempDir::new("thin_w3_r2_13_old");
    biped(tmp.path(), quat(1, 30.0), 1.0, 1.0);
    let full = framed(tmp.path(), "full");
    let (yaw, pitch) = eye_angles(&full);
    assert_yaw(yaw, 45.0, "full");
    assert!((pitch - 4.0).abs() < 1e-6, "full pitch {pitch}");
    // `medium` also aims between the chest and hips joints; the numbers are the pre-wave build's.
    let medium = framed(tmp.path(), "medium");
    assert_yaw(eye_angles(&medium).0, 42.0, "medium");
    for (key, want) in [("pos", MEDIUM_POS), ("target", MEDIUM_TARGET)] {
        let got = vec3(medium.get(key));
        let err = (0..3).map(|i| (got[i] - want[i]).abs()).fold(0.0, f64::max);
        assert!(err < 1e-9, "medium {key}: got {got:?}, before {want:?}");
    }
}

const MEDIUM_POS: [f64; 3] = [1.0966762413108597, 1.3158941204446726, 1.2179823491282666];
const MEDIUM_TARGET: [f64; 3] = [0.0, 1.2300000279999999, 0.0];

/// Hips whose +Z axis is vertical (as on rigs exported with an axis swap) say nothing about facing:
/// the camera takes the measured front. Labels and feet face -Z, so `full` sits at 180 + 15 deg (the
/// pre-wave build fell back to +Z: 15 deg).
#[test]
fn vertical_hips_take_the_measured_front() {
    let tmp = TempDir::new("thin_w3_r2_13_vertical");
    biped(tmp.path(), quat(0, -90.0), -1.0, -1.0);
    let (yaw, pitch) = eye_angles(&framed(tmp.path(), "full"));
    assert_yaw(yaw, 195.0, "full");
    assert!((pitch - 4.0).abs() < 1e-6, "full pitch {pitch}");
}

/// Hips turned 180 deg away from the measured front (+Z): the camera takes the measured front (the
/// pre-wave build framed this rig from behind, at -165 deg).
#[test]
fn hips_facing_away_take_the_measured_front() {
    let tmp = TempDir::new("thin_w3_r2_13_away");
    biped(tmp.path(), quat(1, 180.0), 1.0, 1.0);
    assert_yaw(eye_angles(&framed(tmp.path(), "full")).0, 15.0, "full");
}

/// Today's `shake` object keeps its camera numbers now that `shake` also takes kick entries:
/// eye += (sin(2.31 t + 1), cos(3.7 t), 0) x amplitude x (1 - t / duration_f), t = frames since
/// `shake.frame` (the pre-wave build's formula, identical numbers).
#[test]
fn legacy_shake_object_keeps_its_camera() {
    let tmp = TempDir::new("thin_w3_r2_13_shake");
    biped(tmp.path(), quat(1, 30.0), 1.0, 1.0);
    run_cli_checked(
        tmp.path(),
        Some(1),
        r#"{"op":"shot","model":"rig.glb","fps":30,"start_frame":0,"end_frame":3,"width":64,"height":64,
          "passes":[],"camera_out":"shake.json","camera":{"pos":[0,1.2,4],"target":[0,1,0]},
          "shake":{"frame":1,"duration_f":2,"amplitude":0.1}}"#,
    );
    let track = parse_json(&fs::read_to_string(tmp.path().join("shake.json")).unwrap());
    for (f, row) in track.get("frames").as_arr().iter().enumerate() {
        let t = f as f64 - 1.0;
        let k = if (0.0..2.0).contains(&t) {
            0.1 * (1.0 - t / 2.0)
        } else {
            0.0
        };
        let want = [(t * 2.31 + 1.0).sin() * k, (t * 3.7).cos() * k, 0.0];
        let got = vec3(row.get("shake_offset"));
        let err = (0..3).map(|i| (got[i] - want[i]).abs()).fold(0.0, f64::max);
        assert!(err < 1e-12, "frame {f}: {got:?}, want {want:?}");
    }
}
