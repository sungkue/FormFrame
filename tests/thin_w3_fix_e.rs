//! Locomotion `moves` rows measured on the posed skeleton: leg length, hip drop, knee flexion, root
//! shift, end split and the time spent turning in place. Expected values are re-measured from the
//! output clip with `sample` and from the rig's rest pose, never copied from a previous run.
mod common;
use common::{
    TempDir,
    json::{Val, parse_json},
    run_cli,
};
use std::{fs, path::Path};

const FPS: f64 = 30.;

fn append_box(
    verts: &mut Vec<[f32; 3]>,
    tris: &mut Vec<[u16; 3]>,
    lo: [f32; 3],
    hi: [f32; 3],
    segs: usize,
) {
    let [x0, y0, z0] = lo;
    let [x1, y1, z1] = hi;
    let base = verts.len() as u16;
    for k in 0..=segs {
        let y = y0 + (y1 - y0) * (k as f32 / segs as f32);
        verts.extend_from_slice(&[[x0, y, z0], [x1, y, z0], [x1, y, z1], [x0, y, z1]]);
    }
    tris.push([base, base + 1, base + 2]);
    tris.push([base, base + 2, base + 3]);
    for k in 0..segs {
        let r0 = base + (k * 4) as u16;
        let r1 = r0 + 4;
        for e in 0..4u16 {
            let n = (e + 1) % 4;
            tris.push([r0 + e, r1 + e, r1 + n]);
            tris.push([r0 + e, r1 + n, r0 + n]);
        }
    }
    let top = base + (segs * 4) as u16;
    tris.push([top, top + 2, top + 1]);
    tris.push([top, top + 3, top + 2]);
}

/// Box humanoid (thin_w3p_locomotion.rs): torso, head, T-pose arms, legs 0.82 m.
fn human(dir: &Path) -> String {
    let boxes: [([f32; 3], [f32; 3], usize); 6] = [
        ([-0.18, 0.80, -0.09], [0.18, 1.52, 0.09], 8),
        ([-0.09, 1.52, -0.08], [0.09, 1.78, 0.08], 3),
        ([0.18, 1.34, -0.05], [0.66, 1.48, 0.05], 2),
        ([-0.66, 1.34, -0.05], [-0.18, 1.48, 0.05], 2),
        ([0.04, 0.00, -0.07], [0.16, 0.82, 0.07], 12),
        ([-0.16, 0.00, -0.07], [-0.04, 0.82, 0.07], 12),
    ];
    let (mut verts, mut tris) = (vec![], vec![]);
    for (lo, hi, segs) in boxes {
        append_box(&mut verts, &mut tris, lo, hi, segs);
    }
    let mut bin = Vec::new();
    let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
    for v in &verts {
        for k in 0..3 {
            bin.extend_from_slice(&v[k].to_le_bytes());
            lo[k] = lo[k].min(v[k]);
            hi[k] = hi[k].max(v[k]);
        }
    }
    let pos_len = bin.len();
    for t in &tris {
        for i in t {
            bin.extend_from_slice(&i.to_le_bytes());
        }
    }
    let idx_len = bin.len() - pos_len;
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    fs::write(dir.join("human.bin"), &bin).unwrap();
    let gltf = format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],"nodes":[{{"name":"Body","mesh":0}}],
        "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}},"indices":1}}]}}],
        "buffers":[{{"byteLength":{},"uri":"human.bin"}}],
        "bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":{pos_len}}},{{"buffer":0,"byteOffset":{pos_len},"byteLength":{idx_len}}}],
        "accessors":[{{"bufferView":0,"componentType":5126,"count":{},"type":"VEC3","min":[{},{},{}],"max":[{},{},{}]}},
        {{"bufferView":1,"componentType":5123,"count":{},"type":"SCALAR"}}]}}"#,
        bin.len(),
        verts.len(),
        lo[0],
        lo[1],
        lo[2],
        hi[0],
        hi[1],
        hi[2],
        tris.len() * 3
    );
    fs::write(dir.join("human.gltf"), gltf).unwrap();
    ok(
        dir,
        r#"{"op":"rig","model":"human.gltf","output":"human.glb","skeleton":"humanoid","voxel_res":40}"#,
    );
    "human.glb".into()
}

fn ok(dir: &Path, job: &str) -> Val {
    let out = run_cli(
        &["submit", "--standalone", "--json", "-"],
        Some(job),
        Some(dir),
    );
    let v = parse_json(&String::from_utf8_lossy(&out.stdout));
    assert_eq!(v.get("error"), &Val::Null, "{job}\n-> {v:?}");
    v
}

/// clip-edit with `locomotion` at 30 fps into `<clip>.glb`; returns `result.locomotion`.
fn walk(dir: &Path, clip: &str, loco: &str) -> Val {
    walk_result(dir, clip, loco).get("locomotion").clone()
}

fn walk_result(dir: &Path, clip: &str, loco: &str) -> Val {
    let r = ok(
        dir,
        &format!(
            r#"{{"op":"clip-edit","model":"human.glb","clip":"{clip}","output":"{clip}.glb","fps":30,"locomotion":{loco}}}"#
        ),
    );
    r.get("result").clone()
}

fn sample(
    dir: &Path,
    model: &str,
    clip: &str,
    bones: &[&str],
    frames: impl Iterator<Item = usize>,
) -> Vec<Val> {
    let bones: Vec<String> = bones.iter().map(|b| format!("\"{b}\"")).collect();
    let frames: Vec<String> = frames.map(|f| f.to_string()).collect();
    let r = ok(
        dir,
        &format!(
            r#"{{"op":"sample","model":"{model}","clip":"{clip}","fps":30,"bones":[{}],"frames":[{}]}}"#,
            bones.join(","),
            frames.join(",")
        ),
    );
    r.get("result").as_arr().to_vec()
}

fn p3(v: &Val) -> [f64; 3] {
    let a = v.as_arr();
    [a[0].as_f64(), a[1].as_f64(), a[2].as_f64()]
}

/// Column `name` of `moves` row `i`.
fn col<'a>(moves: &'a Val, i: usize, name: &str) -> &'a Val {
    let c = moves
        .get("cols")
        .as_arr()
        .iter()
        .position(|c| c.as_str() == name);
    &moves.get("rows").as_arr()[i].as_arr()
        [c.unwrap_or_else(|| panic!("no column {name} in {moves:?}"))]
}

fn f(moves: &Val, i: usize, name: &str) -> f64 {
    col(moves, i, name).as_f64()
}

/// 2 significant digits of rounding.
fn near2(got: f64, want: f64, what: &str) {
    assert!(
        (got - want).abs() <= 0.06 * want.abs() + 2e-3,
        "{what}: reported {got}, measured {want}"
    );
}

const LEGS: [&str; 6] = ["thigh.L", "shin.L", "foot.L", "thigh.R", "shin.R", "foot.R"];

/// The fixture stands on y = 0; the rest height of each hip joint above it.
fn rest_hips(d: &Path) -> (f64, [f64; 2]) {
    let r = &sample(d, "human.glb", "@rest", &LEGS, 0..1)[0];
    (0., [p3(r.get("thigh.L"))[1], p3(r.get("thigh.R"))[1]])
}

#[test]
fn a_walk_row_reports_leg_length_hip_drop_and_knee_flexion_of_the_posed_skeleton() {
    let tmp = TempDir::new("fix_e_walk");
    let d = tmp.path();
    human(d);
    let loco = walk(
        d,
        "w",
        r#"{"moves":[{"do":"walk","dist_m":2},{"do":"stop"}]}"#,
    );
    let m = loco.get("moves");
    let (ground, hip) = rest_hips(d);
    let h = 0.5 * (hip[0] + hip[1]);
    // the gait's leg length is the rig's rest hip height; stride is stated against it
    near2(f(m, 0, "leg_m"), h, "leg_m");
    near2(
        f(m, 0, "stride_leg"),
        f(m, 0, "stride_m") / f(m, 0, "leg_m"),
        "stride_leg",
    );
    // straight ahead: no turn in place, so the mean speed is over the whole move
    assert_eq!(f(m, 0, "turn_s"), 0.);
    near2(
        f(m, 0, "v_mean"),
        f(m, 0, "dist_m") / (f(m, 0, "t1") - f(m, 0, "t0")),
        "v_mean",
    );

    // hip_drop and knee flexion re-measured on the output clip, frame by frame
    let (t0, t1) = (f(m, 0, "t0"), f(m, 0, "t1"));
    let frames: Vec<usize> = ((t0 * FPS).ceil() as usize..=(t1 * FPS).floor() as usize).collect();
    let fr = sample(d, "w.glb", "w", &LEGS, frames.iter().copied());
    let rest = &sample(d, "human.glb", "@rest", &LEGS, 0..1)[0];
    let flex = |row: &Val, s: &str| {
        let [a, b, c] = ["thigh", "shin", "foot"].map(|n| p3(row.get(&format!("{n}.{s}"))));
        let (u, v) = (
            [b[0] - a[0], b[1] - a[1], b[2] - a[2]],
            [c[0] - b[0], c[1] - b[1], c[2] - b[2]],
        );
        let n = |x: [f64; 3]| (x[0] * x[0] + x[1] * x[1] + x[2] * x[2]).sqrt();
        ((u[0] * v[0] + u[1] * v[1] + u[2] * v[2]) / n(u) / n(v))
            .clamp(-1., 1.)
            .acos()
            .to_degrees()
    };
    let (mut drop, mut drop_f, mut knee) = (f64::MIN, 0, 0f64);
    for (row, &fi) in fr.iter().zip(&frames) {
        for (k, s) in ["L", "R"].iter().enumerate() {
            let x = (hip[k] - (p3(row.get(&format!("thigh.{s}")))[1] - ground)) / h;
            if x > drop {
                (drop, drop_f) = (x, fi);
            }
            knee = knee.max(flex(row, s) - flex(rest, s));
        }
    }
    near2(f(m, 0, "hip_drop"), drop, "hip_drop");
    assert!(
        (f(m, 0, "hip_drop_at_s") - drop_f as f64 / FPS).abs() <= 1.5 / FPS,
        "hip_drop_at_s {m:?}"
    );
    // planted knees only: never more than the largest flexion of any knee
    assert!(
        f(m, 0, "knee_max_deg") <= knee + 1.,
        "knee_max_deg {} > any knee {knee}",
        f(m, 0, "knee_max_deg")
    );
    let at = f(m, 0, "knee_max_at_s");
    assert!(
        at >= t0 - 1e-9 && at <= t1 + 1e-9,
        "knee_max_at_s {at} outside [{t0}, {t1}]"
    );
    assert!(
        f(m, 0, "root_shift_m") >= 0. && f(m, 0, "tilt_max_deg") >= 0.,
        "{m:?}"
    );
}

#[test]
fn a_walk_to_a_goal_behind_the_shoulder_reports_its_turn_apart_from_the_travel() {
    let tmp = TempDir::new("fix_e_turn");
    let d = tmp.path();
    human(d);
    // the rig faces +Z; a goal on +X starts with a 90 degree turn in place
    let m = walk(
        d,
        "side",
        r#"{"moves":[{"do":"walk","to":[2,0]},{"do":"stop"}]}"#,
    )
    .get("moves")
    .clone();
    let turn = f(&m, 0, "turn_s");
    // the same turn requested on its own (facing the same goal) takes the same time
    let alone = walk(
        d,
        "turn",
        r#"{"moves":[{"do":"turn","face":[2,0]},{"do":"walk","dist_m":2},{"do":"stop"}]}"#,
    );
    let a = alone.get("moves");
    assert!(turn > 0., "{m:?}");
    assert!(
        (turn - (f(a, 0, "t1") - f(a, 0, "t0"))).abs() <= 0.02,
        "walk turn_s {turn} vs turn move {a:?}"
    );
    assert_eq!(f(a, 0, "turn_s"), f(a, 0, "t1") - f(a, 0, "t0"));
    assert_eq!(col(a, 0, "v_mean"), &Val::Null, "a turn has no travel time");
    // the travel speed excludes the turn
    near2(
        f(&m, 0, "v_mean"),
        f(&m, 0, "dist_m") / (f(&m, 0, "t1") - f(&m, 0, "t0") - turn),
        "v_mean",
    );
}

#[test]
fn end_split_is_the_feet_distance_at_the_move_end_minus_the_rest_stance() {
    let tmp = TempDir::new("fix_e_split");
    let d = tmp.path();
    human(d);
    for (clip, loco) in [
        ("arrive", r#"{"moves":[{"do":"walk","dist_m":2}]}"#),
        (
            "stopped",
            r#"{"moves":[{"do":"walk","dist_m":2},{"do":"stop"}]}"#,
        ),
    ] {
        let result = walk_result(d, clip, loco);
        // A foot can roll about its toe. Compare the actual contact nodes, not the ankles.
        let limbs = result.get("locomotion").get("body").get("limbs");
        let ci = limbs
            .get("cols")
            .as_arr()
            .iter()
            .position(|c| c.as_str() == "contact")
            .unwrap();
        let feet: Vec<_> = limbs
            .get("rows")
            .as_arr()
            .iter()
            .map(|r| r.as_arr()[ci].as_str())
            .collect();
        assert_eq!(feet.len(), 2);
        let rest = &sample(d, "human.glb", "@rest", &feet, 0..1)[0];
        let gap = |row: &Val| {
            let (a, b) = (p3(row.get(feet[0])), p3(row.get(feet[1])));
            (a[0] - b[0]).hypot(a[2] - b[2])
        };
        let m = result.get("locomotion").get("moves").clone();
        let last = m.get("rows").as_arr().len() - 1;
        // The rounded move time can miss the final sample.
        let fe = result.get("frames").as_f64() as usize - 1;
        let end = &sample(d, &format!("{clip}.glb"), clip, &feet, [fe].into_iter())[0];
        near2(
            f(&m, last, "end_split_m"),
            gap(end) - gap(rest),
            &format!("{clip} end_split_m"),
        );
    }
    // a stop squares the stance: each foot within square_frac (0.15) of a leg length of its spot
    let m = walk(
        d,
        "stopped2",
        r#"{"moves":[{"do":"walk","dist_m":2},{"do":"stop"}]}"#,
    )
    .get("moves")
    .clone();
    assert!(
        f(&m, 1, "end_split_m").abs() <= 0.3 * f(&m, 1, "leg_m"),
        "{m:?}"
    );
}
