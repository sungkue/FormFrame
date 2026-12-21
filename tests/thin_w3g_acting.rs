//! w3g acting, staging and coverage (`script`, `actors[].stage`, `actors[].gaze`, `coverage`) through the release
//! binary. Expected values come from the w3g formulas (speech rates, sound travel 343 m/s, level falloff, proxemic
//! distances, thin-lens lens/aperture, the 180-degree rule), never from a previous run.
mod common;
use common::{
    TempDir,
    glb::{PbrMat, SceneGlbBuilder},
    json::{Val, parse_json},
    run_cli, run_cli_checked,
};
use std::{collections::HashMap, fs, path::Path};

const FPS: f64 = 24.;
const A: &str = r#"{"label":"A","model":"human.glb"}"#;
/// B 2.4 m in front of A (+Z), turned to face A.
const B: &str = r#"{"label":"B","model":"human.glb","offset":[0,0,2.4],"rot_deg":[0,180,0]}"#;

fn append_box(
    verts: &mut Vec<[f32; 3]>,
    tris: &mut Vec<[u16; 3]>,
    lo: [f32; 3],
    hi: [f32; 3],
    segs: usize,
) {
    let ([x0, y0, z0], [x1, y1, z1]) = (lo, hi);
    let base = verts.len() as u16;
    for k in 0..=segs {
        let y = y0 + (y1 - y0) * (k as f32 / segs as f32);
        verts.extend_from_slice(&[[x0, y, z0], [x1, y, z0], [x1, y, z1], [x0, y, z1]]);
    }
    tris.push([base, base + 1, base + 2]);
    tris.push([base, base + 2, base + 3]);
    for k in 0..segs {
        let r0 = base + (k * 4) as u16;
        for e in 0..4u16 {
            let n = (e + 1) % 4;
            tris.push([r0 + e, r0 + 4 + e, r0 + 4 + n]);
            tris.push([r0 + e, r0 + 4 + n, r0 + n]);
        }
    }
    let top = base + (segs * 4) as u16;
    tris.push([top, top + 2, top + 1]);
    tris.push([top, top + 3, top + 2]);
}

/// `human.glb`: box humanoid 1.78 m (torso, head, T-pose arms, legs), auto-rigged; no eye, jaw or finger bones.
fn human(dir: &Path) {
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
    for i in tris.iter().flatten() {
        bin.extend_from_slice(&i.to_le_bytes());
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
        "accessors":[{{"bufferView":0,"componentType":5126,"count":{},"type":"VEC3","min":{lo:?},"max":{hi:?}}},
        {{"bufferView":1,"componentType":5123,"count":{},"type":"SCALAR"}}]}}"#,
        bin.len(),
        verts.len(),
        tris.len() * 3
    );
    fs::write(dir.join("human.gltf"), gltf).unwrap();
    run_cli_checked(
        dir,
        Some(1),
        r#"{"op":"rig","model":"human.gltf","output":"human.glb","skeleton":"humanoid","voxel_res":40}"#,
    );
}

/// `<name>.glb`: one static box of `size` m standing on y = 0.
fn block(dir: &Path, name: &str, size: [f32; 3]) {
    let mut b = SceneGlbBuilder::new();
    b.add_box(
        [0., size[1] / 2., 0.],
        size,
        &PbrMat::new(name, [0.6, 0.6, 0.6], 0., 0.5),
    );
    fs::write(dir.join(format!("{name}.glb")), b.build()).unwrap();
}

fn scene(name: &str) -> TempDir {
    let dir = TempDir::new(name);
    human(dir.path());
    dir
}

/// Tracks-only shot (no pixels) of `seconds` at 24 fps with `actors` and the extra top-level `fields`; writes
/// `<out>.cam.json` and `<out>.traj.json` (each job its own: outputs are never replaced). Returns the whole reply.
fn shot(dir: &Path, out: &str, actors: &[&str], seconds: f64, fields: &str) -> Val {
    let job = format!(
        r#"{{"op":"shot","renderer":"cpu","width":128,"height":72,"fps":24,"start_frame":0,"end_frame":{},
          "passes":[],"camera_out":"{out}.cam.json","trajectory_out":"{out}.traj.json","actors":[{}]{fields}}}"#,
        (seconds * FPS).round(),
        actors.join(",")
    );
    run_cli_checked(dir, Some(1), &job)
}

/// A tracks-only shot that would be valid but for `actors` / `fields`: the error it returns.
fn refused(dir: &Path, actors: &[&str], fields: &str) -> String {
    let job = format!(
        r#"{{"op":"shot","width":64,"height":36,"fps":24,"start_frame":0,"end_frame":48,"passes":[],"camera_out":"refused.cam.json","actors":[{}]{fields}}}"#,
        actors.join(",")
    );
    let out = run_cli(
        &["submit", "--standalone", "--json", "-"],
        Some(&job),
        Some(dir),
    );
    let v = parse_json(&String::from_utf8_lossy(&out.stdout));
    match v.get("error") {
        Val::Str(e) => e.clone(),
        other => panic!("{job}\nshould fail, got {other:?}"),
    }
}

fn read(dir: &Path, file: &str) -> Val {
    parse_json(&fs::read_to_string(dir.join(file)).unwrap())
}

/// Rows of a {cols, rows} table, each as column -> cell.
fn rows(t: &Val) -> Vec<HashMap<String, Val>> {
    let cols = t.get("cols").as_arr();
    let row = |r: &Val| {
        cols.iter()
            .map(|c| c.as_str().to_owned())
            .zip(r.as_arr().iter().cloned())
            .collect()
    };
    t.get("rows").as_arr_or_empty().iter().map(row).collect()
}

fn near(got: f64, want: f64, tol: f64, what: &str) {
    assert!(
        (got - want).abs() <= tol,
        "{what}: got {got}, want {want} +-{tol}"
    );
}

fn xz_dist(a: &Val, b: &Val) -> f64 {
    let (a, b) = (a.as_arr(), b.as_arr());
    (a[0].as_f64() - b[0].as_f64()).hypot(a[2].as_f64() - b[2].as_f64())
}

#[test]
fn a_shot_without_the_new_fields_has_no_acting_or_coverage() {
    let dir = scene("w3g_old");
    let v = shot(dir.path(), "old", &[A, B], 0.5, "");
    let r = v.get("result");
    assert_eq!(r.get("acting"), &Val::Null, "{r:?}");
    assert_eq!(r.get("coverage"), &Val::Null, "{r:?}");
}

#[test]
fn lines_last_their_units_over_the_speech_rate_and_chain_with_the_turn_gap() {
    let dir = scene("w3g_say");
    let v = shot(
        dir.path(),
        "say",
        &[A, B],
        8.,
        r#","script":[
          {"who":"A","say":"가나다라마바사아자차","effort":0,"id":"l1"},
          {"who":"B","say":"가나다라마바사아자차","effort":0,"rate_sps":5,"id":"l2"},
          {"who":"A","say":"가나, 다라.","effort":0,"id":"l3"},
          {"who":"A","say":"hello world","effort":0,"id":"l4","at":"l1:end+0.5s"}]"#,
    );
    let lines = rows(v.get("result").get("acting").get("lines"));
    let span = |id: &str| {
        let l = lines.iter().find(|l| l["id"].as_str() == id).unwrap();
        (l["start"].as_f64(), l["end"].as_f64())
    };
    let (l1, l2, l3, l4) = (span("l1"), span("l2"), span("l3"), span("l4"));
    // Hangul 6 syllables/s at effort 0; rate_sps overrides; a comma pauses 0.25 s; Latin 4.5 vowel groups/s
    near(l1.1 - l1.0, 10. / 6., 0.011, "10 Hangul syllables");
    near(l2.1 - l2.0, 10. / 5., 0.011, "rate_sps 5");
    near(
        l3.1 - l3.0,
        4. / 6. + 0.25,
        0.011,
        "4 syllables + one comma",
    );
    near(l4.1 - l4.0, 3. / 4.5, 0.011, "hello world = 3 vowel groups");
    near(l1.0, 0., 0.011, "first item starts at 0");
    near(l2.0 - l1.1, 0.25, 0.011, "no at: previous end + gap 0.25 s");
    near(l3.0 - l2.1, 0.25, 0.011, "chained again");
    near(l4.0 - l1.1, 0.5, 0.011, "at l1:end+0.5s");
}

#[test]
fn a_sound_reaction_waits_for_the_sound_and_scales_with_its_received_level() {
    let dir = scene("w3g_sound");
    // A's head is near (0, 1.65, 0): the source is 343 m away; B's is 100 m from B at 110 dB
    let v = shot(
        dir.path(),
        "sound",
        &[A, B],
        3.,
        r#","marks":{"boom":1},"script":[
          {"who":"A","do":"startle","on":"boom","src":{"pos":[0,1.65,-343],"level_db":110}},
          {"who":"B","do":"startle","on":"boom","src":{"pos":[100,1.65,2.4],"level_db":110}}]"#,
    );
    let items = rows(v.get("result").get("acting").get("items"));
    let row = |who: &str| items.iter().find(|r| r["who"].as_str() == who).unwrap();
    near(
        row("A")["t"].as_f64(),
        1. + 343. / 343. + 0.10,
        1. / FPS,
        "mark + travel + startle latency",
    );
    near(
        row("B")["t"].as_f64(),
        1. + 100. / 343. + 0.10,
        1. / FPS,
        "100 m source",
    );
    // received 110 - 20 log10(100) = 70 dB -> e = (70 - 50) / 40
    near(
        row("B")["e"].as_f64(),
        0.5,
        0.01,
        "effort from the received level",
    );
    let quiet = (110. - 20. * 343f64.log10() - 50.) / 40.;
    near(
        row("A")["e"].as_f64(),
        quiet.max(0.15),
        0.01,
        "343 m source",
    );
}

#[test]
fn look_reaches_a_target_60_degrees_aside_and_reports_the_missing_eyes() {
    let dir = scene("w3g_look");
    let b = r#"{"label":"B","model":"human.glb","offset":[1.732,0,1],"rot_deg":[0,240,0]}"#;
    let v = shot(
        dir.path(),
        "look",
        &[A, b],
        3.,
        r#","script":[{"who":"A","do":"look","to":"B"}]"#,
    );
    let acting = v.get("result").get("acting");
    let items = rows(acting.get("items"));
    // the engine measures it where the look has settled (main-phase end, R1-04), not at the first frame on target
    let err = items[0]["gaze_err_deg"].as_f64();
    assert!(err <= 3., "gaze error {err} deg once the look has arrived");
    let roles = rows(acting.get("roles"));
    let a = roles
        .iter()
        .find(|r| r["who"].as_str() == "A")
        .expect("A lacks eye roles");
    assert!(a["missing"].as_str().contains("eye"), "{:?}", a["missing"]);
    assert_eq!(
        v.get("adjusted")
            .as_arr_or_empty()
            .iter()
            .filter(|r| r.get("why").as_str() == "no_eye_role")
            .count(),
        0
    );
}

#[test]
fn point_lands_the_hand_and_anticipates_half_the_action_at_effort_half() {
    let dir = scene("w3g_point");
    let v = shot(
        dir.path(),
        "point",
        &[A, B],
        3.,
        r#","script":[{"who":"A","do":"point","to":"B","effort":0.5}]"#,
    );
    let items = rows(v.get("result").get("acting").get("items"));
    let p = &items[0];
    // measured at main-phase end + settle_s, after the overshoot has died out (not at the action end)
    let err = p["hand_err_m"].as_f64();
    assert!(err <= 0.02, "hand {err} m from its goal after the settle");
    // T_ant = T_act (0.25 + 0.5 e)
    near(
        p["antic_s"].as_f64(),
        0.5 * p["act_s"].as_f64(),
        0.011,
        "anticipation share",
    );
}

#[test]
fn stage_places_by_proxemic_distance_and_steps_behind_a_set_piece() {
    let dir = scene("w3g_stage");
    block(dir.path(), "wall", [1., 1., 1.]);
    let b = r#"{"label":"B","model":"human.glb"}"#;
    let a = r#"{"label":"A","model":"human.glb","stage":{"from":"B","dist":"social"}}"#;
    let v = shot(
        dir.path(),
        "social",
        &[b, a],
        0.5,
        r#","script":[{"who":"A","say":"Hi"}]"#,
    );
    let traj = read(dir.path(), "social.traj.json");
    let f0 = traj.get("frames").as_arr()[0].get("actors");
    near(
        xz_dist(f0.get("A").get("pos"), f0.get("B").get("pos")),
        2.40,
        0.02,
        "social distance",
    );
    let stage = rows(v.get("result").get("acting").get("stage"));
    let face = stage.iter().find(|r| r["who"].as_str() == "A").unwrap()["face_err_deg"].as_f64();
    assert!(face <= 1., "A faces B within {face} deg");

    // a 1 m box 3 m ahead of B: 3.2 m lands inside it, so A goes to its far face (3.5 m) + gap 0.6 m
    let wall = r#"{"label":"wall","model":"wall.glb","offset":[0,0,3]}"#;
    let a = r#"{"label":"A","model":"human.glb","stage":{"from":"B","dist":3.2,"behind":"wall"}}"#;
    let v = shot(dir.path(), "behind", &[b, a, wall], 0.5, "");
    let traj = read(dir.path(), "behind.traj.json");
    let f0 = traj.get("frames").as_arr()[0].get("actors");
    near(
        xz_dist(f0.get("A").get("pos"), f0.get("B").get("pos")),
        3.5 + 0.6,
        0.02,
        "behind the set piece",
    );
    let adjusted = v.get("adjusted").as_arr_or_empty();
    assert!(
        adjusted
            .iter()
            .any(|r| r.get("field").as_str() == "actors.1.stage.dist"
                && r.get("why").as_str() == "inside_set_piece"),
        "{adjusted:?}"
    );
}

#[test]
fn a_vacuum_throw_reaches_the_catcher_at_the_predicted_contact() {
    let dir = scene("w3g_throw");
    block(dir.path(), "charm", [0.06, 0.06, 0.06]);
    let b = r#"{"label":"B","model":"human.glb","offset":[0,0,4],"rot_deg":[0,180,0]}"#;
    let charm = r#"{"label":"charm","model":"charm.glb","offset":[0.4,1,0]}"#;
    let v = shot(
        dir.path(),
        "throw",
        &[A, b, charm],
        4.,
        r#","script":[{"who":"A","do":"throw","prop":"charm","to":"B","aero":false,"at":0.5}]"#,
    );
    let throws = rows(v.get("result").get("acting").get("throws"));
    let t = &throws[0];
    assert_eq!(t["with"].as_str(), "B", "caught by B");
    let miss = t["miss_m"].as_f64();
    assert!(miss <= 0.05, "missed by {miss} m");
    near(
        t["contact_t"].as_f64(),
        t["contact_pred_t"].as_f64(),
        1. / FPS,
        "contact at the predicted time",
    );
}

#[test]
fn low_fps_throw_still_meets_the_receiver() {
    let dir = scene("w3g_fast_contact");
    block(dir.path(), "charm", [0.06; 3]);
    let v = run_cli_checked(
        dir.path(),
        Some(1),
        r#"{
        "op":"shot","renderer":"cpu","fps":12,"end_frame":48,"passes":[],"trajectory_out":"catch.json",
        "actors":[{"label":"A","model":"human.glb"},
          {"label":"B","model":"human.glb","offset":[0,0,4],"rot_deg":[0,180,0]},
          {"label":"charm","model":"charm.glb","offset":[0.4,1,0]}],
        "script":[{"who":"A","do":"throw","prop":"charm","to":"B","aero":false,"at":0.5,"effort":1}]}"#,
    );
    let throws = rows(v.get("result").get("acting").get("throws"));
    assert_eq!(throws[0]["with"].as_str(), "B");
}

#[test]
fn dialogue_reports_intersecting_torsos_but_not_separated_actors() {
    let dir = scene("w3g_torsos");
    let line = r#","script":[{"who":"A","say":"Hello"}]"#;
    let other = r#"{"label":"B","model":"human.glb"}"#;
    let v = shot(
        dir.path(),
        "together",
        &[A, other],
        1.,
        &format!(r#"{line},"character_contacts":false"#),
    );
    let hits = v.get("result").get("acting").get("torso_overlaps").as_arr();
    assert_eq!(hits.len(), 1);
    assert!(hits[0].get("capsule_depth_m").as_f64() > 0.);
    let v = shot(dir.path(), "resolved", &[A, other], 1., line);
    let acting = v.get("result").get("acting");
    assert!(acting.get("contacts").get("max_shift_m").as_f64() > 0.);
    assert_eq!(acting.get("torso_overlaps"), &Val::Null);
    let v = shot(dir.path(), "apart", &[A, B], 1., line);
    assert_eq!(
        v.get("result").get("acting").get("torso_overlaps"),
        &Val::Null
    );
}

/// `coverage` with `cuts`, `side` and the 180-degree check on: (reply, camera_out frames).
fn covered(dir: &Path, out: &str, coverage: &str) -> (Val, Vec<Val>) {
    let v = shot(
        dir,
        out,
        &[A, B],
        2.,
        &format!(r#","framing_qa":true,"coverage":{coverage}"#),
    );
    let frames = read(dir, &format!("{out}.cam.json"))
        .get("frames")
        .as_arr()
        .to_vec();
    (v, frames)
}

#[test]
fn coverage_keeps_the_line_unless_a_cut_crosses_it_on_purpose() {
    let dir = scene("w3g_cover");
    let (v, _) = covered(
        dir.path(),
        "keep",
        r#"{"pair":["A","B"],"side":"right","cuts":[{"shot":"ots","on":"B","over":"A"},{"at":1,"shot":"ots","on":"A","over":"B"}]}"#,
    );
    let r = v.get("result");
    let loa = r
        .get("framing_qa")
        .get("line_of_action_violations")
        .as_arr_or_empty();
    assert!(loa.is_empty(), "{loa:?}");
    let cov = r.get("coverage");
    let cuts = rows(cov);
    assert_eq!(cuts.len(), 2, "{cov:?}");
    let (x0, x1) = (cuts[0]["look_x"].as_f64(), cuts[1]["look_x"].as_f64());
    assert!(
        x0 * x1 < 0.,
        "reverse shots look across the frame toward each other: {x0}, {x1}"
    );
    assert_eq!(cov.get("side_source").as_str(), "request");
    assert!(cov.get("eyeline_flips").as_arr().is_empty(), "{cov:?}");
    // ab_x: A and B keep their screen sides
    assert_eq!(cuts[0]["ab_x"].as_f64(), cuts[1]["ab_x"].as_f64());

    let (v, _) = covered(
        dir.path(),
        "cross",
        r#"{"pair":["A","B"],"side":"right","cuts":[{"shot":"ots","on":"B","over":"A"},{"at":1,"shot":"ots","on":"A","over":"B","side":"left"}]}"#,
    );
    let r = v.get("result");
    assert_eq!(
        r.get("framing_qa")
            .get("line_of_action_violations")
            .as_arr_or_empty()
            .len(),
        1,
        "{r:?}"
    );
    let cuts = rows(r.get("coverage"));
    assert_eq!(cuts[1]["side"].as_str(), "left");
    assert_ne!(
        cuts[0]["ab_x"].as_f64(),
        cuts[1]["ab_x"].as_f64(),
        "crossing swaps A and B on screen"
    );
}

#[test]
fn coverage_lens_sets_the_vertical_fov_and_the_thin_lens_aperture() {
    let dir = scene("w3g_lens");
    let (v, frames) = covered(
        dir.path(),
        "lens",
        r#"{"pair":["A","B"],"cuts":[{"shot":"master","angle_deg":20},{"at":1,"shot":"single","on":"A","size":"closeup","lens_mm":85}]}"#,
    );
    let adjusted = v.get("adjusted").as_arr_or_empty();
    assert!(
        adjusted
            .iter()
            .any(|r| r.get("field").as_str() == "coverage.cuts.0.angle_deg"
                && r.get("why").as_str() == "not_used_by_shot"),
        "a field the shot does not read is reported: {adjusted:?}"
    );
    let vfov = |mm: f64| 2. * (12. / mm).atan().to_degrees();
    near(
        frames[0].get("fov_deg").as_f64(),
        vfov(28.),
        0.1,
        "master default 28 mm",
    );
    near(frames[30].get("fov_deg").as_f64(), 16.1, 0.1, "85 mm");
    let cuts = rows(v.get("result").get("coverage"));
    assert_eq!(
        (cuts[0]["lens_mm"].as_f64(), cuts[0]["f_stop"].as_f64()),
        (28., 5.6)
    );
    assert_eq!(
        (cuts[1]["lens_mm"].as_f64(), cuts[1]["f_stop"].as_f64()),
        (85., 2.)
    );
    // shader blur |d-s| a 8/d px = the thin-lens circle of confusion on a 24 mm sensor H render px high:
    // a = f^2 H / (16 N (s - f) 0.024), so every cut gives the same H, a whole multiple of the 72 px output
    let h: Vec<f64> = cuts
        .iter()
        .map(|c| {
            let (f, n, s) = (
                c["lens_mm"].as_f64() / 1000.,
                c["f_stop"].as_f64(),
                c["dist_m"].as_f64(),
            );
            c["aperture"].as_f64() * 16. * n * (s - f) * 0.024 / (f * f)
        })
        .collect();
    near(
        h[0],
        h[1],
        0.03 * h[1],
        "render height from each cut's aperture",
    );
    near(
        h[1] / 72.,
        (h[1] / 72.).round().max(1.),
        0.03,
        "render height = output height x supersampling",
    );
    // no side given: derived from the pair's facing (they face each other: a tie)
    assert_eq!(
        v.get("result").get("coverage").get("side_source").as_str(),
        "tie"
    );
}

#[test]
fn impossible_requests_name_their_field() {
    let dir = scene("w3g_err");
    let d = dir.path();
    let e = refused(
        d,
        &[A, B],
        r#","marks":{"m":1},"script":[{"who":"A","say":"x","at":1,"on":"m"}]"#,
    );
    assert!(
        e.starts_with("script[0]") && e.contains("at") && e.contains("on"),
        "{e}"
    );
    let e = refused(d, &[A, B], r#","script":[{"who":"A","do":"dance"}]"#);
    assert!(e.contains("script[0].do"), "{e}");
    let e = refused(
        d,
        &[A, B],
        r#","coverage":{"pair":["A","B"]},"camera_keys":[{"frame":0,"pos":[0,1,4],"target":[0,1,0]}]"#,
    );
    assert!(
        e.starts_with("coverage") && e.contains("camera_keys"),
        "{e}"
    );
    let staged = r#"{"label":"A","model":"human.glb","offset":[1,0,0],"stage":{"from":"B"}}"#;
    let e = refused(d, &[staged, B], "");
    assert!(e.contains("stage") && e.contains("offset"), "{e}");
    let e = refused(
        d,
        &[A, B],
        r#","script":[{"who":"A","say":"x","id":"p","at":"q:end"},{"who":"B","say":"y","id":"q","at":"p:end"}]"#,
    );
    assert!(e.starts_with("script[") && e.contains(".at"), "{e}");
    let e = refused(
        d,
        &[A, B],
        r#","coverage":{"pair":["A","B"],"cuts":[{"shot":"single"}]}"#,
    );
    assert!(e.starts_with("coverage.cuts[0].on"), "{e}");
}

#[test]
fn give_transfers_the_prop_to_the_receivers_palm() {
    let dir = scene("w3g_give");
    // Centre the mesh on its root so trajectory positions are grasp points.
    let mut mesh = SceneGlbBuilder::new();
    mesh.add_box([0.; 3], [0.06; 3], &PbrMat::new("charm", [0.6; 3], 0., 0.5));
    fs::write(dir.path().join("charm.glb"), mesh.build()).unwrap();
    let b = r#"{"label":"B","model":"human.glb","offset":[0,0,0.9],"rot_deg":[0,180,0]}"#;
    let charm = r#"{"label":"charm","model":"charm.glb"}"#;
    let marker = r#"{"label":"marker","model":"charm.glb"}"#;
    shot(
        dir.path(),
        "give",
        &[A, b, charm, marker],
        4.,
        r#","script":[
            {"who":"B","do":"hold","prop":"marker","side":"L","at":0},
            {"who":"A","do":"take","prop":"charm","side":"R","at":0,"dur_s":0.4},
            {"who":"A","do":"give","prop":"charm","to":"B:hand.L","side":"R","at":0.8,"dur_s":0.4}
        ]"#,
    );
    let traj = read(dir.path(), "give.traj.json");
    let actors = traj.get("frames").as_arr().last().unwrap().get("actors");
    let pos = |id: &str| actors.get(id).get("pos").as_arr();
    let gap = pos("charm")
        .iter()
        .zip(pos("marker"))
        .map(|(x, y)| (x.as_f64() - y.as_f64()).powi(2))
        .sum::<f64>()
        .sqrt();
    assert!(gap < 1e-5, "received prop is {gap} m from the held marker");
}

#[test]
fn give_keeps_the_receiving_hand_for_the_next_throw() {
    let dir = scene("w3g_give_throw");
    block(dir.path(), "charm", [0.06, 0.06, 0.06]);
    let charm = r#"{"label":"charm","model":"charm.glb"}"#;
    let release = |name: &str, side: &str| {
        let v = shot(
            dir.path(),
            name,
            &[A, B, charm],
            3.,
            &format!(
                r#","script":[
                {{"who":"A","do":"give","prop":"charm","to":"B:hand.L","at":0}},
                {{"who":"B","do":"throw","prop":"charm","to":[3,1,0],"at":1.5{side}}}
            ]"#
            ),
        );
        let throws = rows(v.get("result").get("acting").get("throws"));
        throws[0]["release_pos_m"].clone()
    };
    let automatic = release("auto", "");
    let explicit = release("left", r#","side":"L""#);
    assert!(
        xz_dist(&automatic, &explicit) < 1e-5,
        "{automatic:?} vs {explicit:?}"
    );
}

#[test]
fn take_reports_the_gap_before_attachment_but_initial_hold_does_not() {
    let dir = scene("w3g_take_gap");
    block(dir.path(), "charm", [0.06; 3]);
    let charm = r#"{"label":"charm","model":"charm.glb","offset":[0,1,5]}"#;
    let v = shot(
        dir.path(),
        "gap",
        &[A, charm],
        4.,
        r#","script":[{"who":"A","do":"take","prop":"charm","at":0}]"#,
    );
    let missed = |r: &&Val| {
        r.get("why").as_str() == "target_not_reached" && r.get("field").as_str() == "script.0.prop"
    };
    let gap = v
        .get("adjusted")
        .as_arr_or_empty()
        .iter()
        .find(missed)
        .expect("missing pre-grab distance");
    assert!(gap.get("used").get("miss_m").as_f64() > 3.);
    let held = shot(
        dir.path(),
        "held",
        &[A, charm],
        1.,
        r#","script":[{"who":"A","do":"hold","prop":"charm","at":0}]"#,
    );
    assert!(
        !held
            .get("adjusted")
            .as_arr_or_empty()
            .iter()
            .any(|r| missed(&r))
    );
}

#[test]
fn opposing_approaches_stop_before_exchanging_sides() {
    let dir = scene("opposing");
    let v = shot(
        dir.path(),
        "meeting",
        &[A, B],
        4.,
        r#","script":[
        {"who":"A","do":"approach","to":[0,0,3],"stop":0.1,"at":0},
        {"who":"B","do":"approach","to":[0,0,-1],"stop":0.1,"at":0}]"#,
    );
    let changes = v
        .get("adjusted")
        .as_arr_or_empty()
        .iter()
        .filter(|a| a.get("why").as_str() == "contact_stop")
        .count();
    assert_eq!(changes, 2);
    let result = v.get("result").get("acting");
    assert_eq!(result.get("torso_overlaps"), &Val::Null);
}

#[test]
fn low_take_lifts_a_floor_card_without_a_teleport() {
    let dir = scene("w3g_floor_card");
    block(dir.path(), "card", [0.09, 0.003, 0.055]);
    let card = r#"{"label":"card","model":"card.glb","offset":[-0.24,0,0.43]}"#;
    shot(
        dir.path(),
        "floor_card",
        &[A, card],
        3.,
        r#","script":[{"who":"A","do":"take","prop":"card","at":0.15,"side":"R","timing":{"act_s":1.15,"hold_s":1.2}}]"#,
    );
    let t = read(dir.path(), "floor_card.traj.json");
    let y: Vec<_> = t
        .get("frames")
        .as_arr()
        .iter()
        .map(|f| f.get("actors").get("card").get("pos").as_arr()[1].as_f64())
        .collect();
    assert!(y[24].abs() < 0.01 && y[62] > 0.45, "{y:?}");
    assert!(y.windows(2).all(|v| (v[1] - v[0]).abs() < 0.15), "{y:?}");
}

#[test]
fn take_over_counter_obstacle_keeps_hand_and_card_above_surface() {
    let dir = scene("w3g_counter_card");
    block(dir.path(), "counter_top", [3.21, 0.06, 0.463]);
    block(dir.path(), "card", [0.157, 0.009, 0.089]);
    let haru = r#"{"label":"haru","model":"human.glb","offset":[0.16,0,-0.42]}"#;
    let guest =
        r#"{"label":"guest","model":"human.glb","offset":[-0.5,0,0.65],"rot_deg":[0,180,0]}"#;
    let counter = r#"{"label":"counter_top","model":"counter_top.glb","offset":[0,0.62,0],"contact_role":"obstacle"}"#;
    let card = r#"{"label":"card","model":"card.glb","offset":[0.16,0.7025,0.107]}"#;
    let v = shot(
        dir.path(),
        "counter_card_on",
        &[haru, guest, counter, card],
        3.5,
        r#","character_contacts":true,"script":[{"who":"haru","do":"take","prop":"card","side":"R","at":0.5,"timing":{"act_s":1.06,"hold_s":0.18}}]"#,
    );
    let contacts = v.get("result").get("acting").get("contacts");
    let pen = contacts.get("max_hand_obstacle_penetration_m").as_f64();
    assert!(
        pen <= 0.002,
        "hand/card penetrated counter top by {pen} m: {contacts:?}"
    );
    let unmet = v
        .get("adjusted")
        .as_arr_or_empty()
        .iter()
        .any(|a| a.get("why").as_str() == "obstacle_clearance_unmet");
    assert!(!unmet, "unexpected obstacle_clearance_unmet: {v:?}");

    let traj = read(dir.path(), "counter_card_on.traj.json");
    let counter_top_y = 0.68;
    for (f, frame) in traj.get("frames").as_arr().iter().enumerate() {
        let pos = frame.get("actors").get("card").get("pos").as_arr();
        let (x, y, z) = (pos[0].as_f64(), pos[1].as_f64(), pos[2].as_f64());
        if x.abs() <= 1.605 && z.abs() <= 0.2315 {
            assert!(
                y >= counter_top_y - 0.005,
                "frame {f}: card centre dipped below counter top ({y} < {counter_top_y})"
            );
        }
    }
}

#[test]
fn take_reports_diagnostic_when_obstacle_clearance_cannot_be_met() {
    let dir = scene("w3g_counter_unmet");
    block(dir.path(), "high_shelf", [3.21, 0.06, 0.463]);
    block(dir.path(), "card", [0.157, 0.009, 0.089]);
    let haru = r#"{"label":"haru","model":"human.glb","offset":[0.16,0,-0.32]}"#;
    let shelf = r#"{"label":"high_shelf","model":"high_shelf.glb","offset":[0,2.04,0],"contact_role":"obstacle"}"#;
    let card = r#"{"label":"card","model":"card.glb","offset":[0.16,2.12,0.107]}"#;
    let v = shot(
        dir.path(),
        "counter_unmet",
        &[haru, shelf, card],
        3.,
        r#","character_contacts":true,"script":[{"who":"haru","do":"take","prop":"card","side":"R","at":0.5,"timing":{"act_s":0.8,"hold_s":0.2}}]"#,
    );
    let contacts = v.get("result").get("acting").get("contacts");
    assert!(
        contacts.get("max_hand_obstacle_penetration_m").as_f64() > 0.002,
        "expected unmet penetration > 2mm: {contacts:?}"
    );
    let diag = v
        .get("adjusted")
        .as_arr_or_empty()
        .iter()
        .find(|a| a.get("why").as_str() == "obstacle_clearance_unmet")
        .expect("expected obstacle_clearance_unmet diagnostic");
    assert_eq!(diag.get("used").get("obstacle").as_str(), "high_shelf");
}

#[test]
fn single_actor_clip_reports_wrist_adjustments_and_preserve_hands_locks_pose() {
    let dir = scene("w3g_preserve_hands");
    let insp = run_cli_checked(
        dir.path(),
        None,
        r#"{"op":"inspect","model":"human.glb","compact":true}"#,
    );
    let res = insp.get("result");
    let r_hand_name = res
        .get("key_bones")
        .get("hand.R")
        .get("name")
        .as_str()
        .to_owned();
    let r_upper_name = res
        .get("limb_axes")
        .get("upper_arm.R")
        .get("bone")
        .as_str()
        .to_owned();
    // Create a clip whose right arm intentionally folds toward the torso so character_contacts reacts.
    run_cli_checked(
        dir.path(),
        None,
        &format!(
            r#"{{"op":"clip-edit","model":"human.glb","keyposes":[{{"frame":0,"bone_rot_deg":{{}}}},{{"frame":12,"bone_rot_deg":{{"{r_upper_name}":[90,90,90],"{r_hand_name}":[120,110,0]}}}}],"clip":"BentArm","output":"bent.glb"}}"#
        ),
    );
    let actor = r#"{"label":"A","model":"bent.glb","clip":"BentArm"}"#;
    shot(
        dir.path(),
        "off",
        &[actor],
        0.5,
        r#","character_contacts":false,"state_out":"off_state.json""#,
    );
    let on = shot(
        dir.path(),
        "on",
        &[actor],
        0.5,
        r#","character_contacts":true,"state_out":"on_state.json""#,
    );
    let adj = on
        .get("result")
        .get("acting")
        .get("contacts")
        .get("wrist_adjustments")
        .as_arr();
    let right_adj = adj
        .iter()
        .find(|r| r.get("actor").as_str() == "A" && r.get("side").as_str() == "R")
        .expect("expected right wrist adjustment report");
    assert!(
        right_adj.get("max_pos_m").as_f64() > 1e-3 || right_adj.get("max_rot_deg").as_f64() > 0.1,
        "expected measurable wrist adjustment: {right_adj:?}"
    );
    assert!(
        !right_adj.get("reasons").as_arr().is_empty(),
        "expected adjustment reasons: {right_adj:?}"
    );

    let preserved = shot(
        dir.path(),
        "preserved",
        &[actor],
        0.5,
        r#","character_contacts":true,"preserve_hands":["R"],"state_out":"preserved_state.json""#,
    );
    let p_adj = preserved
        .get("result")
        .get("acting")
        .get("contacts")
        .get("wrist_adjustments")
        .as_arr();
    assert!(
        !p_adj
            .iter()
            .any(|r| r.get("actor").as_str() == "A" && r.get("side").as_str() == "R"),
        "preserved right hand should report zero adjustment: {p_adj:?}"
    );
    let scope = preserved.get("result").get("contact_scope");
    let p_rows = scope.get("preserved_hands").as_arr();
    assert!(
        p_rows.iter().any(|r| {
            r.get("actor").as_str() == "A"
                && r.get("reason").as_str() == "preserve_hands"
                && r.get("sides").as_arr().iter().any(|s| s.as_str() == "R")
        }),
        "expected preserved_hands in contact_scope: {scope:?}"
    );

    let off_state = read(dir.path(), "off_state.json");
    let pre_state = read(dir.path(), "preserved_state.json");
    let off_bones = &off_state.get("actors").as_arr()[0].get("bones");
    let pre_bones = &pre_state.get("actors").as_arr()[0].get("bones");
    let p_off = off_bones.get(&r_hand_name).as_arr();
    let p_pre = pre_bones.get(&r_hand_name).as_arr();
    let diff: f64 = p_off
        .iter()
        .zip(p_pre)
        .map(|(a, b)| (a.as_f64() - b.as_f64()).powi(2))
        .sum::<f64>()
        .sqrt();
    assert!(
        diff < 1e-6,
        "preserved right hand moved by {diff} m vs character_contacts=false"
    );
}

#[test]
fn contact_scope_reports_disabled_and_ignored_actors_without_failing() {
    let dir = scene("w3g_contact_scope");
    // Multi-node set GLB with 3 meshes.
    {
        use common::glb::{build_glb, closed_box_data, push_f32, push_u16};
        let mut bin = Vec::new();
        let boxes = [
            ("Sheet_Bottom", [-0.5, 0.50, -0.5], [0.5, 0.80, 0.5]),
            ("Blanket_Top", [-0.5, 0.72, -0.5], [0.5, 0.86, 0.5]),
            ("Pillow_Decor", [-0.2, 0.86, -0.2], [0.2, 0.96, 0.2]),
        ];
        let mut bvs = Vec::new();
        let mut accs = Vec::new();
        let mut meshes = Vec::new();
        let mut nodes = Vec::new();
        for (idx, &(name, lo, hi)) in boxes.iter().enumerate() {
            let (p, n, i, bmin, bmax) = closed_box_data(lo, hi);
            let pbv = push_f32(&mut bin, &p);
            let nbv = push_f32(&mut bin, &n);
            let ibv = push_u16(&mut bin, &i);
            let base = bvs.len();
            bvs.extend_from_slice(&[pbv, nbv, ibv]);
            accs.push(format!(
                r#"{{"bufferView":{base},"componentType":5126,"count":8,"type":"VEC3","min":[{},{},{}],"max":[{},{},{}]}}"#,
                bmin[0], bmin[1], bmin[2], bmax[0], bmax[1], bmax[2]
            ));
            accs.push(format!(
                r#"{{"bufferView":{},"componentType":5126,"count":8,"type":"VEC3"}}"#,
                base + 1
            ));
            accs.push(format!(
                r#"{{"bufferView":{},"componentType":5123,"count":36,"type":"SCALAR"}}"#,
                base + 2
            ));
            meshes.push(format!(
                r#"{{"primitives":[{{"attributes":{{"POSITION":{},"NORMAL":{}}},"indices":{}}}]}}"#,
                base,
                base + 1,
                base + 2
            ));
            nodes.push(format!(r#"{{"name":"{name}","mesh":{idx}}}"#));
        }
        let bv_json: Vec<String> = bvs
            .iter()
            .map(|&(o, l)| format!(r#"{{"buffer":0,"byteOffset":{o},"byteLength":{l}}}"#))
            .collect();
        let doc = format!(
            r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0,1,2]}}],"nodes":[{}],"buffers":[{{"byteLength":{}}}],"bufferViews":[{}],"accessors":[{}],"meshes":[{}]}}"#,
            nodes.join(","),
            bin.len(),
            bv_json.join(","),
            accs.join(","),
            meshes.join(",")
        );
        fs::write(dir.path().join("bedding_set.glb"), build_glb(&doc, &bin)).unwrap();
    }

    let set_actor = r#"{"label":"bedding","model":"bedding_set.glb","contact_role":"ignore"}"#;
    let off = shot(
        dir.path(),
        "scope_off",
        &[A, set_actor],
        0.5,
        r#","character_contacts":false"#,
    );
    let scope_off = off.get("result").get("contact_scope");
    assert_eq!(scope_off.get("status").as_str(), "disabled");
    assert_eq!(scope_off.get("character_contacts"), &Val::Bool(false));
    assert!(scope_off.get("checked_pairs").as_arr().is_empty());
    let unc_off = scope_off.get("unchecked").as_arr();
    let bed_off = unc_off
        .iter()
        .find(|u| u.get("actor").as_str() == "bedding")
        .expect("missing bedding in unchecked");
    assert_eq!(bed_off.get("reason").as_str(), "character_contacts=false");
    assert_eq!(bed_off.get("nodes").as_arr().len(), 3);

    let on = shot(
        dir.path(),
        "scope_on",
        &[A, set_actor],
        0.5,
        r#","character_contacts":true"#,
    );
    let scope_on = on.get("result").get("contact_scope");
    assert_eq!(scope_on.get("status").as_str(), "partial");
    assert_eq!(scope_on.get("character_contacts"), &Val::Bool(true));
    let bed_on = scope_on
        .get("unchecked")
        .as_arr()
        .iter()
        .find(|u| u.get("actor").as_str() == "bedding")
        .expect("missing ignored bedding");
    assert_eq!(bed_on.get("reason").as_str(), "contact_role=ignore");
    assert!(
        bed_on
            .get("nodes")
            .as_arr()
            .iter()
            .any(|n| n.as_str() == "Blanket_Top")
    );
}

#[test]
fn walking_away_while_looking_back_keeps_the_held_prop_on_one_shoulder() {
    // B holds a charm, looks at A and walks away from A almost straight: A sits right behind B, so the wanted
    // gaze yaw swings across +-180 deg with every step. The turn has to stay over one shoulder; a flip moves the
    // chest, arm and charm to the other side within a frame.
    let dir = scene("w3g_look_back");
    let mut mesh = SceneGlbBuilder::new();
    mesh.add_box([0.; 3], [0.06; 3], &PbrMat::new("charm", [0.6; 3], 0., 0.5));
    fs::write(dir.path().join("charm.glb"), mesh.build()).unwrap();
    let charm = r#"{"label":"charm","model":"charm.glb"}"#;
    shot(
        dir.path(),
        "back",
        &[A, B, charm],
        5.,
        r#","script":[
            {"who":"B","do":"hold","prop":"charm","side":"R","at":0},
            {"who":"B","do":"look","to":"A","at":0},
            {"who":"B","do":"approach","to":[0.03,0,8],"stop":0,"speed_mps":1.4,"at":0.5}
        ]"#,
    );
    let traj = read(dir.path(), "back.traj.json");
    let frames = traj.get("frames").as_arr();
    let at = |f: &Val, id: &str| -> [f64; 3] {
        let a = f.get("actors").get(id);
        let p = match a.get("root").get("pos") {
            Val::Arr(_) if id == "B" => a.get("root").get("pos").as_arr(),
            _ => a.get("pos").as_arr(),
        };
        [p[0].as_f64(), p[1].as_f64(), p[2].as_f64()]
    };
    // the charm relative to B's walking root: arm swing and the gaze turn move it a few cm a frame at most
    let rel: Vec<[f64; 3]> = frames
        .iter()
        .map(|f| {
            let (c, b) = (at(f, "charm"), at(f, "B"));
            [c[0] - b[0], c[1] - b[1], c[2] - b[2]]
        })
        .collect();
    let walked = at(frames.last().unwrap(), "B")[2] - at(&frames[0], "B")[2];
    assert!(walked > 3., "B walked {walked} m away from A");
    let worst = rel
        .windows(2)
        .map(|w| {
            let d = [w[1][0] - w[0][0], w[1][1] - w[0][1], w[1][2] - w[0][2]];
            (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
        })
        .fold(0., f64::max);
    assert!(
        worst < 0.12,
        "the held charm jumps {worst} m in one frame relative to B"
    );
}

#[test]
fn a_give_brings_the_receivers_hand_and_the_prop_changes_hands_without_a_jump() {
    // A hands a charm to B, 1.1 m away, who has no take of their own: B reaches for A's hand so the charm
    // moves from palm to palm instead of jumping to B's hanging hand at the give.
    let dir = scene("w3g_give_reach");
    let mut mesh = SceneGlbBuilder::new();
    mesh.add_box([0.; 3], [0.06; 3], &PbrMat::new("charm", [0.6; 3], 0., 0.5));
    fs::write(dir.path().join("charm.glb"), mesh.build()).unwrap();
    let b = r#"{"label":"B","model":"human.glb","offset":[0,0,1.1],"rot_deg":[0,180,0]}"#;
    let charm = r#"{"label":"charm","model":"charm.glb"}"#;
    let v = shot(
        dir.path(),
        "handover",
        &[A, b, charm],
        4.,
        r#","script":[
            {"who":"A","do":"hold","prop":"charm","side":"R","at":0},
            {"id":"give","who":"A","do":"give","prop":"charm","to":"B","at":0.5}
        ]"#,
    );
    let missed: Vec<&Val> = v
        .get("adjusted")
        .as_arr_or_empty()
        .iter()
        .filter(|a| a.get("why").as_str() == "target_not_reached")
        .collect();
    assert!(missed.is_empty(), "the hands do not meet: {missed:?}");
    let items = rows(v.get("result").get("acting").get("items"));
    let recv = items
        .iter()
        .find(|r| r["id"].as_str() == "give:receive")
        .expect("no receiving reach");
    assert_eq!(recv["who"].as_str(), "B");
    assert_eq!(recv["verb"].as_str(), "reach");
    let traj = read(dir.path(), "handover.traj.json");
    let pos: Vec<[f64; 3]> = traj
        .get("frames")
        .as_arr()
        .iter()
        .map(|f| {
            let p = f.get("actors").get("charm").get("pos").as_arr();
            [p[0].as_f64(), p[1].as_f64(), p[2].as_f64()]
        })
        .collect();
    let worst = pos
        .windows(2)
        .map(|w| {
            ((w[1][0] - w[0][0]).powi(2)
                + (w[1][1] - w[0][1]).powi(2)
                + (w[1][2] - w[0][2]).powi(2))
            .sqrt()
        })
        .fold(0., f64::max);
    // a hand moves well under 0.1 m a frame at 24 fps; the old snap moved the charm ~0.4 m at once
    assert!(worst < 0.1, "the charm jumps {worst} m in one frame");
    // B ends up with it: nearer B than A at the end
    let last = pos.last().unwrap();
    assert!(
        last[2] > 0.55,
        "the charm ends at z {} (B stands at 1.1)",
        last[2]
    );
}

#[test]
fn trajectory_out_follows_an_approach_and_events_out_lists_its_footfalls() {
    // A walks 2 m toward a point. The actor's placement stays where it was staged; trajectory_out's
    // root follows the walk, and events_out has one footfall per planted step with the foot's position.
    let dir = scene("w3g_traj_walk");
    let v = shot(
        dir.path(),
        "walk",
        &[A],
        4.,
        r#","events_out":"walk.events.json","script":[{"who":"A","do":"approach","to":[0,0,2.5],"stop":0.5,"speed_mps":1.2,"at":0.2}]"#,
    );
    assert!(v.get("error") == &Val::Null, "{v:?}");
    let traj = read(dir.path(), "walk.traj.json");
    let frames = traj.get("frames").as_arr();
    let root = |f: &Val| -> [f64; 3] {
        let p = f.get("actors").get("A").get("root").get("pos").as_arr();
        [p[0].as_f64(), p[1].as_f64(), p[2].as_f64()]
    };
    let (first, last) = (root(&frames[0]), root(frames.last().unwrap()));
    near(first[2], 0., 0.1, "root z before the walk");
    near(
        last[2],
        2.0,
        0.15,
        "root z at the stop point (2.5 - stop 0.5)",
    );
    // the staged placement itself does not move
    let pos = frames
        .last()
        .unwrap()
        .get("actors")
        .get("A")
        .get("pos")
        .as_arr();
    near(pos[2].as_f64(), 0., 1e-9, "placement z");
    let events = read(dir.path(), "walk.events.json");
    let steps: Vec<&Val> = events
        .get("events")
        .as_arr()
        .iter()
        .filter(|e| e.get("event").as_str() == "footfall")
        .collect();
    assert!(
        steps.len() >= 3,
        "{} footfalls over a 2 m walk",
        steps.len()
    );
    let mut prev = -1.;
    for e in &steps {
        assert_eq!(e.get("actor").as_str(), "A");
        let f = e.get("frame").as_f64();
        assert!(f > prev, "footfalls in frame order");
        prev = f;
        let p = e.get("pos").as_arr();
        assert!(
            p[1].as_f64() < 0.15,
            "a footfall at height {}",
            p[1].as_f64()
        );
        assert!(
            (-0.2..=2.3).contains(&p[2].as_f64()),
            "a footfall at z {}",
            p[2].as_f64()
        );
    }
}
