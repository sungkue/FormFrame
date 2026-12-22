#![allow(
    clippy::let_and_return,
    clippy::needless_range_loop,
    clippy::needless_borrow,
    clippy::cloned_ref_to_slice_refs
)]
//! `locomotion` (clip-edit base-pose source and shot actor field): planted gait, COM, turns, actions and
//! their measurements. Expected values come from the stated physics (Froude similarity, centripetal
//! acceleration, ballistic flight) and from the rig's own rest geometry, never from a previous run.
mod common;
use common::{
    TempDir,
    json::{Val, parse_json},
    run_cli,
};
use std::{fs, path::Path};

const G: f64 = 9.81;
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

/// Writes `<name>.gltf` (one static mesh) and rigs it into `<name>.glb` with the given skeleton.
fn rigged(dir: &Path, name: &str, boxes: &[([f32; 3], [f32; 3], usize)], skeleton: &str) -> String {
    let (mut verts, mut tris) = (vec![], vec![]);
    for &(lo, hi, segs) in boxes {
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
    fs::write(dir.join(format!("{name}.bin")), &bin).unwrap();
    let gltf = format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],"nodes":[{{"name":"Body","mesh":0}}],
        "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}},"indices":1}}]}}],
        "buffers":[{{"byteLength":{},"uri":"{name}.bin"}}],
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
    fs::write(dir.join(format!("{name}.gltf")), gltf).unwrap();
    ok(
        dir,
        &format!(
            r#"{{"op":"rig","model":"{name}.gltf","output":"{name}.glb","skeleton":"{skeleton}","voxel_res":40}}"#
        ),
    );
    format!("{name}.glb")
}

/// Box beast (autorig_pipeline.rs): body, neck/head toward +Z, four 0.5 m legs.
fn quad(dir: &Path) -> String {
    rigged(
        dir,
        "quad",
        &[
            ([-0.20, 0.45, -0.50], [0.20, 0.85, 0.50], 6),
            ([-0.10, 0.70, 0.48], [0.10, 1.00, 0.82], 3),
            ([0.06, 0.00, 0.25], [0.18, 0.50, 0.40], 6),
            ([-0.18, 0.00, 0.25], [-0.06, 0.50, 0.40], 6),
            ([0.06, 0.00, -0.45], [0.18, 0.50, -0.30], 6),
            ([-0.18, 0.00, -0.45], [-0.06, 0.50, -0.30], 6),
        ],
        "quadruped",
    )
}

/// Box humanoid: torso, head, T-pose arms, legs 0.82 m.
fn human(dir: &Path) -> String {
    rigged(
        dir,
        "human",
        &[
            ([-0.18, 0.80, -0.09], [0.18, 1.52, 0.09], 8),
            ([-0.09, 1.52, -0.08], [0.09, 1.78, 0.08], 3),
            ([0.18, 1.34, -0.05], [0.66, 1.48, 0.05], 2),
            ([-0.66, 1.34, -0.05], [-0.18, 1.48, 0.05], 2),
            ([0.04, 0.00, -0.07], [0.16, 0.82, 0.07], 12),
            ([-0.16, 0.00, -0.07], [-0.04, 0.82, 0.07], 12),
        ],
        "humanoid",
    )
}

fn submit(dir: &Path, job: &str) -> Val {
    let out = run_cli(
        &["submit", "--standalone", "--json", "-"],
        Some(job),
        Some(dir),
    );
    parse_json(&String::from_utf8_lossy(&out.stdout))
}

fn ok(dir: &Path, job: &str) -> Val {
    let v = submit(dir, job);
    assert_eq!(v.get("error"), &Val::Null, "{job}\n-> {v:?}");
    v
}

fn error(dir: &Path, job: &str) -> String {
    let v = submit(dir, job);
    match v.get("error") {
        Val::Str(e) => e.clone(),
        other => panic!("{job} should fail, got {other:?}"),
    }
}

/// clip-edit with `locomotion` (fps 30) into `<clip>.glb`; returns the whole reply.
fn walk(dir: &Path, model: &str, clip: &str, loco: &str) -> Val {
    ok(
        dir,
        &format!(
            r#"{{"op":"clip-edit","model":"{model}","clip":"{clip}","output":"{clip}.glb","fps":30,"locomotion":{loco}}}"#
        ),
    )
}

/// World positions per frame of `bones` in `clip` (`sample` at 30 fps).
fn sample(
    dir: &Path,
    model: &str,
    clip: &str,
    bones: &[String],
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

fn rows(t: &Val) -> &[Val] {
    t.get("rows").as_arr_or_empty()
}

fn cell<'a>(t: &'a Val, row: &'a Val, name: &str) -> &'a Val {
    let i = t
        .get("cols")
        .as_arr()
        .iter()
        .position(|c| c.as_str() == name);
    &row.as_arr()[i.unwrap_or_else(|| panic!("no column {name} in {t:?}"))]
}

/// Limb rows of `result.locomotion.body.limbs`: (key, end bone, contact node).
fn limbs(loco: &Val) -> Vec<(String, String, String)> {
    let t = loco.get("body").get("limbs");
    rows(t)
        .iter()
        .map(|r| {
            let s = |c| cell(t, r, c).as_str().to_owned();
            (s("key"), s("end"), s("contact"))
        })
        .collect()
}

/// The upper joint of a fixture leg chain from its end bone.
fn upper(end: &str) -> String {
    if end.contains("paw") {
        end.replace("paw", "upper_leg")
    } else {
        end.replace("foot", "thigh")
    }
}

/// Rest ground (lowest contact) and mean hip height h of the support limbs, from the rig itself.
fn rest_h(dir: &Path, model: &str, limbs: &[(String, String, String)]) -> (f64, f64) {
    let mut bones: Vec<String> = limbs.iter().map(|l| l.2.clone()).collect();
    bones.extend(limbs.iter().map(|l| upper(&l.1)));
    let r = &sample(dir, model, "@rest", &bones, 0..1)[0];
    let ground = limbs
        .iter()
        .map(|l| p3(r.get(&l.2))[1])
        .fold(f64::INFINITY, f64::min);
    let h = limbs
        .iter()
        .map(|l| p3(r.get(&upper(&l.1)))[1] - ground)
        .sum::<f64>()
        / limbs.len() as f64;
    (ground, h)
}

/// The row of a per-move table (`balance`, `peaks`) for move `i`.
fn row_i(t: &Val, i: usize) -> &Val {
    let found = rows(t)
        .iter()
        .find(|r| cell(t, r, "i").as_f64() == i as f64);
    found.unwrap_or_else(|| panic!("no row for move {i} in {t:?}"))
}

fn last_t1(loco: &Val) -> f64 {
    let t = loco.get("moves");
    cell(t, rows(t).last().unwrap(), "t1").as_f64()
}

fn near(got: f64, want: f64, rel: f64, what: &str) {
    assert!(
        (got - want).abs() <= rel * want.abs(),
        "{what}: got {got}, want {want} +-{}%",
        rel * 100.
    );
}

fn heading(from: [f64; 3], to: [f64; 3]) -> f64 {
    (to[0] - from[0]).atan2(to[2] - from[2]).to_degrees()
}

fn centroid(row: &Val, nodes: &[String]) -> [f64; 2] {
    let n = nodes.len() as f64;
    let s = nodes.iter().fold([0., 0.], |s, b| {
        let p = p3(row.get(b));
        [s[0] + p[0] / n, s[1] + p[2] / n]
    });
    s
}

#[test]
fn quadruped_walk_follows_froude_similarity_and_plants_its_feet() {
    let tmp = TempDir::new("w3p_quad_walk");
    let d = tmp.path();
    let model = quad(d);
    let r = walk(
        d,
        &model,
        "walk",
        r#"{"moves":[{"do":"walk","to":[0,3]},{"do":"stop"}],"cycle_clips":false}"#,
    );
    let loco = r.get("result").get("locomotion");
    assert_eq!(
        loco.get("body").get("plan").as_str(),
        "quadruped",
        "{loco:?}"
    );
    let legs = limbs(loco);
    assert_eq!(legs.len(), 4);
    let (_, h) = rest_h(d, &model, &legs);

    // Froude similarity at Fr 0.2: v = sqrt(Fr g h), stride 2.3 h Fr^0.3 (Alexander 1976, Alexander & Jayes 1983)
    let gait = loco.get("derived").get("gaits").get("walk");
    near(
        gait.get("speed_mps").as_f64(),
        (0.2 * G * h).sqrt(),
        0.01,
        "walk speed",
    );
    near(
        gait.get("stride_m").as_f64(),
        2.3 * h * 0.2f64.powf(0.3),
        0.01,
        "walk stride",
    );
    let moves = loco.get("moves");
    near(
        cell(moves, &rows(moves)[0], "v_peak").as_f64(),
        (0.2 * G * h).sqrt(),
        0.01,
        "cruise speed",
    );
    assert_eq!(cell(moves, &rows(moves)[0], "src").as_str(), "proc");

    // lateral-sequence walk: each new footfall is the next limb of HL -> FL -> HR -> FR
    let steps = loco.get("steps");
    let walk_end = cell(moves, &rows(moves)[0], "t1").as_f64();
    let order = ["HL", "FL", "HR", "FR"];
    let mut falls: Vec<(f64, usize)> = rows(steps)
        .iter()
        .map(|s| {
            (
                cell(steps, s, "td").as_f64(),
                order
                    .iter()
                    .position(|k| *k == cell(steps, s, "limb").as_str())
                    .unwrap(),
            )
        })
        .filter(|&(td, _)| td > 0. && td <= walk_end)
        .collect();
    falls.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert!(falls.len() >= 8, "{steps:?}");
    for w in falls.windows(2) {
        assert_eq!((w[1].1 + 4 - w[0].1) % 4, 1, "footfall order {falls:?}");
    }

    // every planted contact sits on its planned foothold through its stance (2 mm; one frame kept off each end)
    let n = (last_t1(loco) * FPS).floor() as usize;
    let nodes: Vec<String> = legs.iter().map(|l| l.2.clone()).collect();
    let mut bones = nodes.clone();
    bones.push("pelvis".into());
    let frames = sample(d, "walk.glb", "walk", &bones, 0..=n);
    for s in rows(steps) {
        let key = cell(steps, s, "limb").as_str();
        let node = &legs.iter().find(|l| l.0 == key).unwrap().2;
        let (x, z) = (cell(steps, s, "x").as_f64(), cell(steps, s, "z").as_f64());
        let a = (cell(steps, s, "td").as_f64() * FPS).ceil() as usize + 1;
        let b = ((cell(steps, s, "lo").as_f64() * FPS).floor() as usize).min(n + 1);
        for f in a..b {
            let p = p3(frames[f].get(node));
            assert!(
                (p[0] - x).hypot(p[2] - z) <= 0.002,
                "{key} frame {f}: {p:?} vs step [{x}, {z}]"
            );
        }
    }
    assert!(
        rows(loco.get("slide")).is_empty(),
        "{:?}",
        loco.get("slide")
    );

    // the feet end around the goal and the body moved with them (squaring leaves each foot within 0.15 len)
    let leg_len = rows(loco.get("body").get("limbs"))
        .iter()
        .map(|r| cell(loco.get("body").get("limbs"), r, "len_m").as_f64())
        .fold(f64::INFINITY, f64::min);
    let (c0, c1) = (centroid(&frames[0], &nodes), centroid(&frames[n], &nodes));
    assert!(
        c1[0].hypot(c1[1] - 3.) <= 0.02 + 0.15 * leg_len,
        "feet centre {c0:?} -> {c1:?}, goal [0, 3]"
    );
    let (p0, p1) = (p3(frames[0].get("pelvis")), p3(frames[n].get("pelvis")));
    let feet_moved = [c1[0] - c0[0], c1[1] - c0[1]];
    assert!(
        (p1[0] - p0[0] - feet_moved[0]).hypot(p1[2] - p0[2] - feet_moved[1])
            <= 0.02 + 0.15 * leg_len,
        "pelvis {p0:?} -> {p1:?}"
    );

    // GLB events: one foot_contacts span per planted stance, in frames of the steps table
    let glb = fs::read(d.join("walk.glb")).unwrap();
    let len = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
    let doc = parse_json(std::str::from_utf8(&glb[20..20 + len]).unwrap());
    let names: Vec<&str> = doc
        .get("nodes")
        .as_arr()
        .iter()
        .map(|n| match n.get("name") {
            Val::Str(s) => s.as_str(),
            _ => "",
        })
        .collect();
    let anim = doc
        .get("animations")
        .as_arr()
        .iter()
        .find(|a| a.get("name").as_str() == "walk")
        .unwrap();
    let ev = anim.get("extras").get("formframe_events");
    assert_eq!(ev.get("fps").as_f64(), FPS);
    for (key, _, node) in &legs {
        let idx = names.iter().position(|n| n == node).unwrap();
        let spans = ev.get("foot_contacts").get(&format!("#{idx}")).as_arr();
        let planned: Vec<&Val> = rows(steps)
            .iter()
            .filter(|s| cell(steps, s, "limb").as_str() == key)
            .collect();
        assert_eq!(
            spans.len(),
            planned.len(),
            "{key}: {spans:?} vs {planned:?}"
        );
        for (span, s) in spans.iter().zip(planned) {
            let [a, b] = [span.as_arr()[0].as_f64(), span.as_arr()[1].as_f64()];
            assert!(
                (a - cell(steps, s, "td").as_f64() * FPS).abs() <= 1.,
                "{key} {span:?}"
            );
            assert!(
                (b - cell(steps, s, "lo").as_f64() * FPS).abs() <= 1.,
                "{key} {span:?}"
            );
        }
    }
}

#[test]
fn biped_shifts_its_weight_over_the_stance_foot_before_the_first_liftoff() {
    let tmp = TempDir::new("w3p_biped_start");
    let d = tmp.path();
    let model = human(d);
    let r = walk(d, &model, "go", r#"{"moves":[{"do":"walk","dist_m":2}]}"#);
    let loco = r.get("result").get("locomotion");
    assert_eq!(loco.get("body").get("plan").as_str(), "biped");
    let legs = limbs(loco);
    let steps = loco.get("steps");
    // the first limb to lift off a stance it held from the start
    let (lo, key) = rows(steps)
        .iter()
        .filter(|s| cell(steps, s, "td").as_f64() == 0.)
        .map(|s| {
            (
                cell(steps, s, "lo").as_f64(),
                cell(steps, s, "limb").as_str().to_owned(),
            )
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .unwrap();
    let stance = &legs.iter().find(|l| l.0 != key).unwrap().2;
    let f = (lo * FPS).floor() as usize;
    let fr = sample(
        d,
        "go.glb",
        "go",
        &[stance.clone(), "pelvis".into()],
        [0, f].into_iter(),
    );
    let (p0, p1, foot) = (
        p3(fr[0].get("pelvis")),
        p3(fr[1].get("pelvis")),
        p3(fr[0].get(stance)),
    );
    let toward = (foot[0] - p0[0]).signum();
    assert!(
        (p1[0] - p0[0]) * toward > 0.01,
        "pelvis x {} -> {} before liftoff at {lo} s, stance foot x {}",
        p0[0],
        p1[0],
        foot[0]
    );
}

#[test]
fn walking_arc_banks_inward_and_measures_its_centripetal_acceleration() {
    let tmp = TempDir::new("w3p_arc");
    let d = tmp.path();
    let model = human(d);
    // arc of 2 m turning 90 deg: r = 2 / (pi/2)
    let r = walk(
        d,
        &model,
        "arc",
        r#"{"moves":[{"do":"walk","dist_m":2},{"do":"walk","dist_m":2},{"do":"walk","dist_m":2,"turn_deg":90},{"do":"walk","dist_m":1},{"do":"stop"}]}"#,
    );
    let loco = r.get("result").get("locomotion");
    let (moves, peaks) = (loco.get("moves"), loco.get("peaks"));
    let arc = &rows(moves)[2];
    let v = cell(moves, arc, "v_mean").as_f64();
    let radius = 2. / std::f64::consts::FRAC_PI_2;
    let centripetal = v * v / radius;
    // peak |a_h| on the arc = centripetal plus the gait's own sway (row 1: same gait on a straight)
    let sway = cell(peaks, row_i(peaks, 1), "a_h").as_f64();
    let a_arc = cell(peaks, row_i(peaks, 2), "a_h").as_f64();
    assert!(
        a_arc >= 0.85 * (centripetal - sway) && a_arc <= 1.15 * (centripetal + sway),
        "a_h {a_arc}, v^2/r {centripetal}, sway {sway}"
    );

    // bank atan(a/g): over the middle half of the arc the head sits inside the pelvis by L sin(bank)
    let (t0, t1) = (
        cell(moves, arc, "t0").as_f64(),
        cell(moves, arc, "t1").as_f64(),
    );
    let span = ((t0 + 0.25 * (t1 - t0)) * FPS).ceil() as usize
        ..=((t1 - 0.25 * (t1 - t0)) * FPS).floor() as usize;
    let bones = ["head".to_owned(), "pelvis".to_owned()];
    let rest = &sample(d, &model, "@rest", &bones, 0..1)[0];
    let l = p3(rest.get("head"))[1] - p3(rest.get("pelvis"))[1];
    let fr = sample(d, "arc.glb", "arc", &bones, span.clone());
    // facing +Z, yaw +90 deg at constant speed: heading psi = 90 deg (t - t0) / (t1 - t0), direction
    // (sin psi, cos psi), so the centre of curvature lies along (cos psi, -sin psi)
    let lean = span
        .zip(&fr)
        .map(|(f, row)| {
            let psi = std::f64::consts::FRAC_PI_2 * (f as f64 / FPS - t0) / (t1 - t0);
            let (hd, pv) = (p3(row.get("head")), p3(row.get("pelvis")));
            (hd[0] - pv[0]) * psi.cos() - (hd[2] - pv[2]) * psi.sin()
        })
        .sum::<f64>()
        / fr.len() as f64;
    let want = l * (centripetal / G).atan().sin();
    assert!(
        lean > 0.5 * want && lean < 1.5 * want,
        "mean inward lean {lean} m, want {want}"
    );
}

#[test]
fn turn_in_place_rotates_the_body_without_travel_or_slide() {
    let tmp = TempDir::new("w3p_turn");
    let d = tmp.path();
    let model = quad(d);
    let r = walk(
        d,
        &model,
        "turn",
        r#"{"moves":[{"do":"turn","turn_deg":180}]}"#,
    );
    let loco = r.get("result").get("locomotion");
    let legs = limbs(loco);
    let n = (last_t1(loco) * FPS).floor() as usize;
    let nodes: Vec<String> = legs.iter().map(|l| l.2.clone()).collect();
    let mut bones = nodes.clone();
    bones.extend(["head".to_owned(), "pelvis".to_owned()]);
    let fr = sample(d, "turn.glb", "turn", &bones, [0, n].into_iter());
    let (c0, c1) = (centroid(&fr[0], &nodes), centroid(&fr[1], &nodes));
    assert!(
        (c1[0] - c0[0]).hypot(c1[1] - c0[1]) < 0.03,
        "support centre {c0:?} -> {c1:?}"
    );
    let yaw = |row: &Val| heading(p3(row.get("pelvis")), p3(row.get("head")));
    let turned = (yaw(&fr[1]) - yaw(&fr[0])).rem_euclid(360.);
    assert!(
        (turned - 180.).abs() <= 2.,
        "head-pelvis yaw turned {turned} deg"
    );
    // ceil(180 / 30) gait cycles: at least 6 footfalls per limb
    let steps = loco.get("steps");
    for (key, _, _) in &legs {
        let falls = rows(steps)
            .iter()
            .filter(|s| {
                cell(steps, s, "limb").as_str() == key && cell(steps, s, "td").as_f64() > 0.
            })
            .count();
        assert!(falls >= 6, "{key}: {falls} footfalls");
    }
    assert!(
        rows(loco.get("slide")).is_empty(),
        "{:?}",
        loco.get("slide")
    );
}

#[test]
fn a_corner_under_a_lateral_limit_reports_the_speed_it_could_not_reach() {
    let tmp = TempDir::new("w3p_corner");
    let d = tmp.path();
    let model = quad(d);
    // 0.6 m path segments around a 90 deg corner: tangent arc r <= 0.3 m, so v <= sqrt(0.5 * 0.3) < 0.9 everywhere
    let r = walk(
        d,
        &model,
        "corner",
        r#"{"moves":[{"do":"walk","via":[[0,0.6]],"to":[0.6,0.6],"speed_mps":0.9},{"do":"stop"}],"limits":{"lat_accel_mps2":0.5}}"#,
    );
    let limits = r.get("result").get("locomotion").get("limits");
    assert!(
        rows(limits)
            .iter()
            .any(|row| cell(limits, row, "what").as_str() == "corner"),
        "{limits:?}"
    );
    let adjusted = r.get("adjusted").as_arr();
    assert!(
        adjusted.iter().any(
            |a| a.get("field").as_str() == "locomotion.moves.0.speed_mps"
                && a.get("why").as_str() == "lateral_accel_limit"
        ),
        "{adjusted:?}"
    );
    // the same speed on a straight 4 m is reached: nothing adjusted
    let r = walk(
        d,
        &model,
        "straight",
        r#"{"moves":[{"do":"walk","to":[0,4],"speed_mps":0.9}],"limits":{"lat_accel_mps2":0.5}}"#,
    );
    assert_eq!(r.get("adjusted"), &Val::Null, "{:?}", r.get("adjusted"));
}

#[test]
fn a_clip_named_walk_drives_the_walk_unless_cycle_clips_is_false() {
    let tmp = TempDir::new("w3p_cycle_clip");
    let d = tmp.path();
    let model = quad(d);
    // a looping "walk" clip: one gait period cut from the cruise of a procedural walk
    let r = walk(
        d,
        &model,
        "gen",
        r#"{"moves":[{"do":"walk","dist_m":4}],"cycle_clips":false}"#,
    );
    let loco = r.get("result").get("locomotion");
    let period = FPS
        / loco
            .get("derived")
            .get("gaits")
            .get("walk")
            .get("cadence_hz")
            .as_f64();
    let m = loco.get("moves");
    let (t0, t1) = (
        cell(m, &rows(m)[0], "t0").as_f64(),
        cell(m, &rows(m)[0], "t1").as_f64(),
    );
    let a = (0.5 * (t0 + t1) * FPS).round();
    assert!((a + period) / FPS < t1, "4 m holds no cruise period: {m:?}");
    ok(
        d,
        &format!(
            r#"{{"op":"clip-edit","model":"gen.glb","source_clip":"gen","clip":"walk","output":"cyc.glb","fps":30,"retime":[[{a},0],[{},{}]]}}"#,
            a + period,
            period.round()
        ),
    );
    // each request writes its own `<clip>.glb`: the engine never overwrites an output
    let src = |clip: &str, loco: &str| {
        let r = walk(d, "cyc.glb", clip, loco);
        let loco = r.get("result").get("locomotion");
        let m = loco.get("moves");
        (
            cell(m, &rows(m)[0], "src").as_str().to_owned(),
            loco.get("derived").get("cycle_clips").clone(),
        )
    };
    let (auto, used) = src("stroll", r#"{"moves":[{"do":"walk","dist_m":2}]}"#);
    assert_eq!(auto, "clip:walk");
    assert_eq!(used.get("walk").as_str(), "walk", "{used:?}");
    assert_eq!(
        src(
            "stroll_proc",
            r#"{"moves":[{"do":"walk","dist_m":2}],"cycle_clips":false}"#
        )
        .0,
        "proc"
    );
}

#[test]
fn an_act_that_lifts_a_front_paw_frees_that_limb_and_keeps_the_others_planted() {
    let tmp = TempDir::new("w3p_act");
    let d = tmp.path();
    let model = quad(d);
    let r = walk(
        d,
        &model,
        "swipe",
        r#"{"moves":[{"do":"act","keyposes":[{"frame":0},{"frame":15,"bone_rot_deg":{"front_upper_leg.L":[-60,0,0]}},{"frame":30}]}]}"#,
    );
    let loco = r.get("result").get("locomotion");
    let legs = limbs(loco);
    let lifted = legs.iter().find(|l| l.1 == "front_paw.L").unwrap();
    let (moves, steps) = (loco.get("moves"), loco.get("steps"));
    let (t0, t1) = (
        cell(moves, &rows(moves)[0], "t0").as_f64(),
        cell(moves, &rows(moves)[0], "t1").as_f64(),
    );
    let mid = 0.5 * (t0 + t1);
    // no planted stance of the lifted limb covers the key that raises it
    for s in rows(steps)
        .iter()
        .filter(|s| cell(steps, s, "limb").as_str() == lifted.0)
    {
        assert!(
            !(cell(steps, s, "td").as_f64() <= mid && cell(steps, s, "lo").as_f64() >= mid),
            "{s:?}"
        );
    }
    let (ground, h) = rest_h(d, &model, &legs);
    let p = p3(&sample(
        d,
        "swipe.glb",
        "swipe",
        &[lifted.2.clone()],
        [(mid * FPS).round() as usize].into_iter(),
    )[0]
    .get(&lifted.2));
    assert!(p[1] > ground + 0.04 * h, "lifted paw at {p:?}");
    assert!(
        rows(loco.get("slide"))
            .iter()
            .all(|s| cell(loco.get("slide"), s, "limb").as_str() == lifted.0),
        "{:?}",
        loco.get("slide")
    );
}

#[test]
fn a_pounce_flies_the_ballistic_time_and_lands_its_front_paws_at_the_goal() {
    let tmp = TempDir::new("w3p_pounce");
    let d = tmp.path();
    let model = quad(d);
    let dist = 1.5;
    let r = walk(
        d,
        &model,
        "pounce",
        &format!(r#"{{"moves":[{{"do":"pounce","by":[0,{dist}]}}]}}"#),
    );
    let loco = r.get("result").get("locomotion");
    // takeoff 25 deg: v0 = sqrt(g D / sin 50), flight 2 v0 sin 25 / g
    let v0 = (G * dist / 50f64.to_radians().sin()).sqrt();
    let flight = 2. * v0 * 25f64.to_radians().sin() / G;
    let balance = loco.get("balance");
    near(
        cell(balance, row_i(balance, 0), "flight_s").as_f64(),
        flight,
        0.1,
        "flight_s",
    );
    // the body centre lands on the goal with the front pair, which stays planted to the end of the move: front paws move by D
    let front: Vec<String> = limbs(loco)
        .into_iter()
        .filter(|l| l.0.starts_with('F'))
        .map(|l| l.2)
        .collect();
    let m = loco.get("moves");
    let n = (cell(m, &rows(m)[0], "t1").as_f64() * FPS).floor() as usize;
    let fr = sample(d, "pounce.glb", "pounce", &front, [0, n].into_iter());
    let (c0, c1) = (centroid(&fr[0], &front), centroid(&fr[1], &front));
    assert!(
        (c1[0] - c0[0]).hypot(c1[1] - c0[1] - dist) <= 0.05,
        "front paws {c0:?} -> {c1:?}"
    );
}

#[test]
fn shot_actor_locomotion_sets_the_length_and_reports_compact_rows() {
    let tmp = TempDir::new("w3p_shot");
    let d = tmp.path();
    let model = quad(d);
    let r = ok(
        d,
        &format!(
            r#"{{"op":"shot","actors":[{{"model":"{model}","label":"tiger","locomotion":{{"moves":[{{"do":"walk","dist_m":0.5}}],"report":"compact"}}}}],
            "width":64,"height":36,"fps":10,"renderer":"cpu","format":"png_seq","output":"frames"}}"#
        ),
    );
    let reports = r.get("result").get("locomotion_report").as_arr();
    assert_eq!(reports.len(), 1);
    let rep = &reports[0];
    assert_eq!(rep.get("actor").as_str(), "tiger");
    for k in rep.as_obj().keys() {
        assert!(
            ["actor", "moves", "limits", "slide", "reach"].contains(&k.as_str()),
            "compact has {k}"
        );
    }
    // the clip is as long as the plan: frames 0..=ceil(duration fps)
    let t = last_t1(rep);
    let pngs = fs::read_dir(d.join("frames"))
        .unwrap()
        .filter(|e| {
            e.as_ref()
                .unwrap()
                .path()
                .extension()
                .is_some_and(|x| x == "png")
        })
        .count();
    let want = t * 10. + 1.;
    assert!(
        pngs as f64 >= want - 0.01 && pngs as f64 <= want + 1.01,
        "{pngs} frames for a {t} s plan"
    );
}

#[test]
fn impossible_locomotion_requests_are_rejected_by_field() {
    let tmp = TempDir::new("w3p_errors");
    let d = tmp.path();
    let (q, h) = (quad(d), human(d));
    let e = error(
        d,
        &format!(
            r#"{{"op":"clip-edit","model":"{h}","clip":"x","output":"x.glb","locomotion":{{"moves":[{{"do":"trot","dist_m":1}}]}}}}"#
        ),
    );
    assert!(
        e.contains("locomotion.moves.0.do") && e.contains("walk"),
        "{e}"
    );
    let e = error(
        d,
        &format!(
            r#"{{"op":"clip-edit","model":"{q}","clip":"x","output":"x.glb","keyposes":[{{"frame":0}}],"locomotion":{{"moves":[{{"do":"walk","dist_m":1}}]}}}}"#
        ),
    );
    assert!(e.contains("locomotion") && e.contains("keyposes"), "{e}");
    let e = error(
        d,
        &format!(
            r#"{{"op":"shot","actors":[{{"model":"{q}","beats":[{{"t0":0,"t1":1,"clip":"@rest"}}],"locomotion":{{"moves":[{{"do":"walk","dist_m":1}}]}}}}],"width":16,"height":16,"frame":0,"output":"x.png"}}"#
        ),
    );
    assert!(e.contains("locomotion") && e.contains("beats"), "{e}");
    let e = error(
        d,
        &format!(
            r#"{{"op":"clip-edit","model":"{q}","clip":"x","output":"x.glb","locomotion":{{"moves":[{{"do":"walk","speed":1}}]}}}}"#
        ),
    );
    assert!(e.contains("unknown field 'speed'"), "{e}");
    let e = error(
        d,
        &format!(
            r#"{{"op":"clip-edit","model":"{q}","clip":"x","output":"x.glb","locomotion":{{"moves":[{{"do":"hop"}}]}}}}"#
        ),
    );
    // the schema names array items `moves[0]`, the parser `moves.0`
    assert!(
        e.contains("locomotion.moves") && e.contains("do") && e.contains("walk"),
        "{e}"
    );
}

#[test]
fn a_walk_off_keeps_the_steady_gait_height_through_the_last_frame() {
    let tmp = TempDir::new("w5_loco_walk_off");
    let d = tmp.path();
    let model = human(d);
    let spec = r#"{"moves":[{"do":"walk","to":[0,3.0],"face":0,"speed_mps":1.3}]}"#;
    let clip = walk(d, &model, "off", spec);
    let n = clip.get("result").get("frames").as_f64() as usize;
    let frames = sample(d, "off.glb", "off", &["pelvis".into()], 0..n);
    let low = |rows: &[Val]| {
        rows.iter()
            .map(|f| p3(f.get("pelvis"))[1])
            .fold(f64::INFINITY, f64::min)
    };
    let steady = low(&frames[n / 2..3 * n / 4]);
    let late = low(&frames[3 * n / 4..]);
    assert!(
        late >= steady - 0.02,
        "lowest pelvis height {late} m, mid-walk {steady} m"
    );
}

#[test]
fn a_lunge_that_collapses_the_hips_is_reported_but_a_plain_walk_is_not() {
    let tmp = TempDir::new("w3p_lunge_collapse");
    let d = tmp.path();
    let model = human(d);
    // the report's collapse table names the move
    let collapse = |r: &Val| {
        let t = r.get("result").get("locomotion").get("collapse");
        rows(t)
            .iter()
            .any(|row| cell(t, row, "do").as_str() == "lunge")
    };
    let plain = walk(d, &model, "go", r#"{"moves":[{"do":"walk","dist_m":2}]}"#);
    assert!(!collapse(&plain), "{:?}", plain.get("metrics"));
    // a lunge asked to end 0.7 hip heights lower folds the legs all the way
    let lunge = walk(
        d,
        &model,
        "lunge",
        r#"{"moves":[{"do":"walk","dist_m":2},{"do":"lunge","by":[0,0.6]},{"do":"stop"}],"tuning":{"lunge_depth":0.7}}"#,
    );
    assert!(
        collapse(&lunge),
        "{:?}\n{:?}",
        lunge.get("result").get("locomotion").get("collapse"),
        lunge.get("result").get("locomotion").get("moves")
    );
}

/// Positions of `bones` in every frame of the clip a `walk` reply describes.
fn track(d: &Path, clip: &str, reply: &Val, bones: &[&str]) -> Vec<Vec<[f64; 3]>> {
    let names: Vec<String> = bones.iter().map(|b| b.to_string()).collect();
    let n = reply.get("result").get("frames").as_f64() as usize;
    sample(d, &format!("{clip}.glb"), clip, &names, 0..n)
        .iter()
        .map(|r| names.iter().map(|b| p3(r.get(b))).collect())
        .collect()
}

/// A named cell of move `i` in the report's `moves` table.
fn move_num(reply: &Val, i: usize, name: &str) -> f64 {
    let t = reply.get("result").get("locomotion").get("moves");
    cell(t, row_i(t, i), name).as_f64()
}

/// Largest vertical step of a joint between two frames, m.
fn biggest_step(ys: impl Iterator<Item = f64> + Clone) -> f64 {
    ys.clone()
        .zip(ys.skip(1))
        .map(|(a, b)| (a - b).abs())
        .fold(0., f64::max)
}

fn has_adjusted(reply: &Val, field: &str, why: &str) -> bool {
    reply
        .get("adjusted")
        .as_arr_or_empty()
        .iter()
        .any(|a| a.get("field").as_str() == field && a.get("why").as_str() == why)
}

fn table_rows(reply: &Val, table: &str) -> usize {
    rows(reply.get("result").get("locomotion").get(table)).len()
}

#[test]
fn a_lunge_sinks_into_a_lunge_stance_at_its_goal_whatever_its_length() {
    let tmp = TempDir::new("w3p_lunge");
    let d = tmp.path();
    let model = human(d);
    for by in [0.3, 0.6, 1.0, 1.5] {
        let clip = format!("lunge{by}");
        let r = walk(
            d,
            &model,
            &clip,
            &format!(r#"{{"moves":[{{"do":"lunge","by":[0,{by}]}},{{"do":"hold","s":0.3}}]}}"#),
        );
        // the issue asks 0.2 to 0.35 hip heights
        let drop = move_num(&r, 0, "hip_drop");
        let most = if by > 1.2 { 0.4 } else { 0.35 };
        assert!((0.2..=most).contains(&drop), "{by} m: hip_drop {drop}");
        // within the friction limit the trunk leans at most atan(0.8) = 38.7 degrees
        assert!(move_num(&r, 0, "tilt_max_deg") < 39.);
        assert_eq!(table_rows(&r, "collapse"), 0, "{by} m");
        // a planted foot stays where it is, to the millimetres the report rounds to
        let slide = r.get("result").get("locomotion").get("slide");
        for row in rows(slide) {
            let cm = cell(slide, row, "slide_cm").as_f64();
            assert!(cm < 0.5, "{by} m: a foot slides {cm} cm");
        }
        assert!(has_adjusted(
            &r,
            "locomotion.tuning.push_t",
            "friction_limit"
        ));
        // past what the planted leg reaches the rear foot comes along, and the reply says so
        assert_eq!(
            has_adjusted(&r, "locomotion.moves.0.do", "rear_foot_out_of_reach"),
            by > 0.9,
            "{by} m"
        );
        let f = track(d, &clip, &r, &["pelvis", "foot.L", "foot.R"]);
        let (first, last) = (&f[0], &f[f.len() - 1]);
        let step = biggest_step(f.iter().map(|x| x[0][1]));
        assert!(step < 0.1, "{by} m: the hips jump {step} m in one frame");
        // The lunge ends with the hips at its goal (the centre of mass is exactly there). In the
        // hold the weight then settles between the feet, which a rear foot left at the start of a
        // one-step lunge puts up to 0.11 m short of the goal.
        let done = (move_num(&r, 0, "t1") * FPS) as usize;
        let (end, rest) = (f[done][0][2] - first[0][2], last[0][2] - first[0][2]);
        assert!((end - by).abs() < 0.07, "{by} m: hips at {end}");
        assert!((rest - by).abs() < 0.12, "{by} m: hips settle at {rest}");
        // one foot well ahead of the hips and the other well behind
        let ahead = [1, 2].map(|k| last[k][2] - last[0][2]);
        assert!(
            ahead[0].max(ahead[1]) > 0.2 && ahead[0].min(ahead[1]) < -0.2,
            "{by} m: feet at {ahead:?} from the hips"
        );
    }
    // the next move stands up out of it
    let r = walk(
        d,
        &model,
        "up",
        r#"{"moves":[{"do":"lunge","by":[0,0.6]},{"do":"walk","dist_m":2},{"do":"stop"}]}"#,
    );
    assert_eq!(table_rows(&r, "collapse"), 0);
    let f = track(d, "up", &r, &["pelvis", "foot.L", "foot.R"]);
    let last = &f[f.len() - 1];
    assert!((last[0][1] - 0.979).abs() < 0.01, "{last:?}");
    // out of the metre-long stance; `stop` leaves the feet of a plain walk 0.07 m apart as well
    assert!((last[1][2] - last[2][2]).abs() < 0.15, "{last:?}");
}

#[test]
fn a_quadruped_keeps_its_shoulders_off_the_ground_in_a_trot_a_gallop_and_a_short_lunge() {
    let tmp = TempDir::new("w3p_quad_low");
    let d = tmp.path();
    let model = quad(d);
    let r = walk(d, &model, "names", r#"{"moves":[{"do":"hold","s":0.1}]}"#);
    let l = limbs(r.get("result").get("locomotion"));
    // hind left, hind right, front left, front right
    let ends = [upper(&l[2].1), upper(&l[0].1), "chest".into()];
    let ends: Vec<&str> = ends.iter().map(String::as_str).collect();
    for (clip, mv) in [
        ("trot", r#"{"do":"trot","to":[0,4]}"#),
        ("gallop", r#"{"do":"gallop","to":[0,8]}"#),
        ("short", r#"{"do":"lunge","by":[0,0.15]}"#),
        ("lunge", r#"{"do":"lunge","by":[0,0.3]}"#),
        ("long", r#"{"do":"lunge","by":[0,0.5]}"#),
    ] {
        let r = walk(
            d,
            &model,
            clip,
            &format!(r#"{{"moves":[{mv},{{"do":"stop"}}]}}"#),
        );
        let drop = move_num(&r, 0, "hip_drop");
        assert!(drop < 0.5, "{clip}: hip_drop {drop}");
        assert_eq!(table_rows(&r, "collapse"), 0, "{clip}");
        let f = track(d, clip, &r, &ends);
        let rest = &f[f.len() - 1];
        for (k, bone) in ends.iter().enumerate() {
            let low = f.iter().map(|x| x[k][1]).fold(f64::INFINITY, f64::min);
            assert!(
                low > 0.5 * rest[k][1],
                "{clip}: {bone} sinks to {low} m of {}",
                rest[k][1]
            );
            // the clip starts from the standing pose
            assert!(
                (f[0][k][1] - rest[k][1]).abs() < 0.03,
                "{clip}: {bone} starts at {}",
                f[0][k][1]
            );
        }
    }
}

#[test]
fn a_person_pounces_without_folding_flat_or_dropping_the_hips_in_one_frame() {
    let tmp = TempDir::new("w3p_human_pounce");
    let d = tmp.path();
    let model = human(d);
    for by in [0.5, 1.0, 2.0] {
        let clip = format!("pounce{by}");
        let r = walk(
            d,
            &model,
            &clip,
            &format!(r#"{{"moves":[{{"do":"pounce","by":[0,{by}]}},{{"do":"stop"}}]}}"#),
        );
        let (drop, tilt) = (move_num(&r, 0, "hip_drop"), move_num(&r, 0, "tilt_max_deg"));
        assert!(drop < 0.5 && tilt < 50., "{by} m: drop {drop} tilt {tilt}");
        let f = track(d, &clip, &r, &["pelvis"]);
        let step = biggest_step(f.iter().map(|x| x[0][1]));
        assert!(step < 0.15, "{by} m: the hips jump {step} m in one frame");
    }
}

#[test]
fn a_steady_walk_carries_the_trunk_at_an_even_speed_and_pitch() {
    let tmp = TempDir::new("w3p_even");
    let d = tmp.path();
    let model = human(d);
    // the constant-speed middle of a 1.4 m/s walk
    let middle = |clip: &str, style: &str| {
        let r = walk(
            d,
            &model,
            clip,
            &format!(
                r#"{{"moves":[{{"do":"walk","to":[0,6],"speed_mps":1.4}},{{"do":"stop"}}]{style}}}"#
            ),
        );
        let f = track(d, clip, &r, &["pelvis", "chest"]);
        f[f.len() / 4..3 * f.len() / 4].to_vec()
    };
    let pitch = |x: &Vec<[f64; 3]>| (x[1][2] - x[0][2]).atan2(x[1][1] - x[0][1]).to_degrees();
    // slowest and fastest hip speed, m/s
    let range = |f: &[Vec<[f64; 3]>]| {
        f.windows(2)
            .map(|w| (w[1][0][2] - w[0][0][2]) * FPS)
            .fold((f64::INFINITY, 0f64), |(lo, hi), v| (lo.min(v), hi.max(v)))
    };
    let mid = middle("even", "");
    // The hips give way to the legs' own swing in every step. Leaning may not add to that: a
    // steady walk has no acceleration to lean into.
    let (lo, hi) = range(&mid);
    let (lo0, hi0) = range(&middle("upright", r#","style":{"pitch_lean":0,"bank":0}"#));
    assert!(
        lo > lo0 - 0.1 && hi < hi0 + 0.1,
        "hips at {lo}..{hi} m/s, {lo0}..{hi0} m/s without any lean"
    );
    for w in mid.windows(2) {
        let (a, b) = (pitch(&w[0]), pitch(&w[1]));
        assert!(
            (a - b).abs() < 3.,
            "trunk pitch {a} -> {b} deg in one frame"
        );
    }
    // a run bounces, and no longer folds
    let r = walk(
        d,
        &model,
        "run",
        r#"{"moves":[{"do":"run","to":[0,8]},{"do":"stop"}]}"#,
    );
    assert_eq!(table_rows(&r, "collapse"), 0);
}

#[test]
fn feet_keep_their_own_side_in_sidesteps_arcs_and_corners() {
    let tmp = TempDir::new("w3p_feet_apart");
    let d = tmp.path();
    let model = human(d);
    for (clip, moves) in [
        ("left", r#"{"do":"walk","by":[1.5,0],"face":"keep"}"#),
        ("right", r#"{"do":"walk","by":[-1.5,0],"face":"keep"}"#),
        ("diagonal", r#"{"do":"walk","by":[1.2,1.2],"face":"keep"}"#),
        ("run_side", r#"{"do":"run","by":[3,0],"face":"keep"}"#),
        (
            "corner",
            r#"{"do":"walk","to":[0,2]},{"do":"walk","to":[2,2]}"#,
        ),
        (
            "arc",
            r#"{"do":"walk","dist_m":1.5},{"do":"walk","dist_m":1.57,"turn_deg":90},{"do":"walk","dist_m":1}"#,
        ),
        (
            "tight",
            r#"{"do":"walk","dist_m":1.5},{"do":"walk","dist_m":1.57,"turn_deg":180},{"do":"walk","dist_m":1}"#,
        ),
        ("turn", r#"{"do":"turn","turn_deg":180}"#),
    ] {
        let r = walk(
            d,
            &model,
            clip,
            &format!(r#"{{"moves":[{moves},{{"do":"stop"}}]}}"#),
        );
        let f = track(d, clip, &r, &["foot.L", "toe.L", "foot.R", "toe.R"]);
        let rest = (f[0][0][0] - f[0][2][0]).hypot(f[0][0][2] - f[0][2][2]);
        for (k, x) in f.iter().enumerate() {
            // closest approach of the two foot segments (ankle to toe) on the ground plane
            let at = |a: [f64; 3], b: [f64; 3], w: f64| {
                [a[0] + (b[0] - a[0]) * w, a[2] + (b[2] - a[2]) * w]
            };
            let mut near = f64::INFINITY;
            for i in 0..=10 {
                for j in 0..=10 {
                    let p = at(x[0], x[1], i as f64 / 10.);
                    let q = at(x[2], x[3], j as f64 / 10.);
                    near = near.min((p[0] - q[0]).hypot(p[1] - q[1]));
                }
            }
            // half of the rest spacing is a shoe's width
            assert!(
                near > 0.5 * rest,
                "{clip} frame {k}: feet {near} m apart, {rest} m at rest"
            );
        }
        assert_eq!(table_rows(&r, "collapse"), 0, "{clip}");
    }
    let r = walk(
        d,
        &model,
        "slow",
        r#"{"moves":[{"do":"walk","by":[1.5,0],"face":"keep"},{"do":"stop"}]}"#,
    );
    assert!(has_adjusted(
        &r,
        "locomotion.moves.0.speed_mps",
        "sidestep_limit"
    ));
}
