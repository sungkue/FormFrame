//! w3l look floor: `shot.auto` (opt-in) and `camera.move`, checked through the reply, the camera track and the
//! decoded pixels only.
mod common;
use common::{
    TempDir,
    fixtures::build_action_gltf,
    glb::{PbrMat, SceneGlbBuilder},
    json::{Val, parse_json},
    png::decode_stored_png_rgb,
    run_cli, run_cli_checked,
};
use std::{fs, path::Path, process::Command};

const HERO: &str = r#"{"model":"hero.gltf","clip":"Action"}"#;

fn stage_dir(name: &str) -> TempDir {
    let dir = TempDir::new(name);
    build_action_gltf(dir.path(), "hero", [0.75, 0.45, 0.35, 1.0], 1.0);
    let mut b = SceneGlbBuilder::new();
    b.add_box(
        [0.0, 0.5, 0.0],
        [1.0, 1.0, 1.0],
        &PbrMat::new("set", [0.5, 0.5, 0.5], 0.0, 0.8),
    );
    fs::write(dir.path().join("set.glb"), b.build()).unwrap();
    dir
}

/// One CPU still of frame 0 at 320x180 into `out`; `fields` are extra top-level job fields (leading comma included).
fn still(dir: &Path, actors: &str, out: &str, fields: &str) -> Val {
    run_cli_checked(
        dir,
        None,
        &format!(
            r#"{{"op":"shot","renderer":"cpu","width":320,"height":180,"frame":0,"actors":[{actors}],"output":"{out}"{fields}}}"#
        ),
    )
}

fn luma(p: [u8; 3]) -> f64 {
    0.2126 * f64::from(p[0]) + 0.7152 * f64::from(p[1]) + 0.0722 * f64::from(p[2])
}

fn quantile(mut v: Vec<f64>, q: f64) -> f64 {
    v.sort_by(f64::total_cmp);
    v[((v.len() - 1) as f64 * q).round() as usize]
}

fn alpha(path: &Path) -> Vec<u8> {
    let out = Command::new("ffmpeg")
        .args(["-nostdin", "-v", "error", "-i"])
        .arg(path)
        .args([
            "-vf",
            "alphaextract",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "gray",
            "pipe:1",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "ffmpeg alpha decode failed for {path:?}"
    );
    out.stdout
}

/// Signed a - b in degrees, in (-180, 180].
fn turn(a: f64, b: f64) -> f64 {
    180. - (b - a + 180.).rem_euclid(360.)
}

fn camera(res: &Val) -> &Val {
    res.get("result").get("auto").get("camera")
}

#[test]
fn a_request_without_auto_renders_as_before() {
    let dir = stage_dir("w3l_off");
    let runs = [
        "",
        r#","auto":false"#,
        r#","auto":{"camera":false,"stage":false,"exposure":false}"#,
    ];
    // the output name is the only thing the three requests may differ in
    fn scrub(v: &Val) -> Val {
        match v {
            Val::Str(s) if s.contains("off") && s.ends_with(".png") => Val::Null,
            Val::Arr(a) => Val::Arr(a.iter().map(scrub).collect()),
            Val::Obj(m) => Val::Obj(m.iter().map(|(k, x)| (k.clone(), scrub(x))).collect()),
            x => x.clone(),
        }
    }
    let mut seen = Vec::new();
    for (i, fields) in runs.iter().enumerate() {
        let out = format!("off{i}.png");
        let res = still(dir.path(), HERO, &out, fields);
        let auto = res.get("result").get("auto");
        for k in ["camera", "stage", "exposure"] {
            assert_eq!(auto.get(k), &Val::Null, "{fields}: {res:?}");
        }
        let rows = res.get("adjusted").as_arr_or_empty();
        assert!(
            rows.iter()
                .all(|r| !r.get("field").as_str().starts_with("auto")),
            "{fields}: {rows:?}"
        );
        seen.push((
            fs::read(dir.path().join(out)).unwrap(),
            scrub(res.get("result")),
            res.get("adjusted").clone(),
        ));
    }
    assert!(
        seen.iter().all(|s| *s == seen[0]),
        "auto off must not change a byte, a result key or an adjusted row"
    );
}

#[test]
fn the_auto_camera_sees_the_subject_face() {
    let dir = TempDir::new("w3l_face");
    let mut b = SceneGlbBuilder::new();
    b.add_box(
        [0.0, 0.9, 0.0],
        [0.6, 1.8, 0.4],
        &PbrMat::new("body", [0.5, 0.5, 0.5], 0.0, 0.8),
    );
    // the face: a red plate on the model's +Z side, its front
    b.add_box(
        [0.0, 1.5, 0.21],
        [0.4, 0.3, 0.02],
        &PbrMat::new("face", [0.9, 0.03, 0.03], 0.0, 0.6),
    );
    fs::write(dir.path().join("face.glb"), b.build()).unwrap();
    for rot in [0, 180] {
        let out = format!("face{rot}.png");
        still(
            dir.path(),
            &format!(r#"{{"model":"face.glb","rot_deg":[0,{rot},0]}}"#),
            &out,
            r#","auto":{"stage":false,"exposure":false}"#,
        );
        let (_, _, px) = decode_stored_png_rgb(&dir.path().join(out));
        let red = px
            .iter()
            .filter(|p| p[0] > 90 && u16::from(p[0]) > 2 * u16::from(p[1].max(p[2])))
            .count();
        assert!(red >= 100, "rot {rot}: {red} face pixels");
    }
}

#[test]
fn auto_studio_frames_the_subject_from_the_front_in_a_readable_exposure() {
    let dir = stage_dir("w3l_studio");
    let res = still(dir.path(), HERO, "studio.png", r#","auto":true"#);
    let auto = res.get("result").get("auto");
    assert_eq!(auto.get("stage").get("kind").as_str(), "studio", "{res:?}");
    assert_eq!(camera(&res).get("pitch").as_f64(), 8.);
    assert_eq!(camera(&res).get("subjects"), &Val::Arr(vec![Val::Num(0.)]));
    let (_, _, px) = decode_stored_png_rgb(&dir.path().join("studio.png"));
    let y: Vec<f64> = px.iter().map(|&p| luma(p)).collect();
    let clip = y.iter().filter(|&&v| !(0.5..=254.5).contains(&v)).count() as f64 / y.len() as f64;
    let (p1, p50, p99) = (
        quantile(y.clone(), 0.01),
        quantile(y.clone(), 0.5),
        quantile(y, 0.99),
    );
    assert!((60.0..=170.0).contains(&p50), "luma p50 {p50}");
    assert!(p99 - p1 >= 60., "luma p1 {p1} p99 {p99}");
    assert!(clip <= 0.02, "clipped {clip}");

    // the same auto camera over a transparent backdrop: the subject's share of the frame
    let bare = still(
        dir.path(),
        HERO,
        "studio_alpha.png",
        r#","auto":true,"background":"transparent""#,
    );
    assert_eq!(camera(&bare).get("yaw"), camera(&res).get("yaw"));
    assert_eq!(
        bare.get("result").get("auto").get("stage"),
        &Val::Null,
        "a backdrop closes the stage"
    );
    let a = alpha(&dir.path().join("studio_alpha.png"));
    let cover = a.iter().filter(|&&v| v >= 128).count() as f64 / a.len() as f64;
    assert!((0.04..=0.6).contains(&cover), "subject coverage {cover}");
}

#[test]
fn the_auto_camera_turns_with_the_subject_facing() {
    let dir = stage_dir("w3l_facing");
    let yaw = |rot: f64| {
        let actor = format!(r#"{{"model":"hero.gltf","clip":"Action","rot_deg":[0,{rot},0]}}"#);
        let res = still(
            dir.path(),
            &actor,
            &format!("face{rot}.png"),
            r#","auto":{"stage":false,"exposure":false}"#,
        );
        camera(&res).get("yaw").as_f64()
    };
    let y0 = yaw(0.);
    assert!(turn(yaw(180.), y0).abs() > 179., "turned 180");
    assert!((turn(yaw(90.), y0) - 90.).abs() < 1., "turned 90");
}

#[test]
fn moving_actors_are_the_subjects_and_two_are_seen_square_to_their_line() {
    let dir = stage_dir("w3l_pair");
    let a = r#"{"model":"hero.gltf","clip":"Action","offset":[-1.2,0,0],"rot_deg":[0,90,0]}"#;
    let b = r#"{"model":"hero.gltf","clip":"Action","offset":[1.2,0,0],"rot_deg":[0,-90,0]}"#;
    let set = r#"{"model":"set.glb","offset":[0,0,-3]}"#;
    let fields = r#","auto":{"stage":false,"exposure":false}"#;
    let ab = still(dir.path(), &format!("{a},{b},{set}"), "ab.png", fields);
    let ba = still(dir.path(), &format!("{b},{a},{set}"), "ba.png", fields);
    let pair = Val::Arr(vec![Val::Num(0.), Val::Num(1.)]);
    assert_eq!(
        camera(&ab).get("subjects"),
        &pair,
        "the static set is not a subject: {ab:?}"
    );
    assert_eq!(camera(&ba).get("subjects"), &pair);
    let (yab, yba) = (
        camera(&ab).get("yaw").as_f64(),
        camera(&ba).get("yaw").as_f64(),
    );
    assert!(
        turn(yab, yba).abs() < 0.1,
        "order of the actors must not move the camera: {yab} vs {yba}"
    );
}

#[test]
fn auto_exposure_lifts_a_dark_subject_into_the_band() {
    let dir = stage_dir("w3l_meter");
    let dark = r#","auto":true,"background":"transparent","light_keys":[{"frame":0,"key_intensity":0.05,"fill_intensity":0,"rim_intensity":0,"ambient":[0.01,0.01,0.01]}]"#;
    let res = still(dir.path(), HERO, "dark.png", dark);
    let value = res
        .get("result")
        .get("auto")
        .get("exposure")
        .get("value")
        .as_f64();
    assert!(value > 1., "{res:?}");
    let rows = res.get("adjusted").as_arr_or_empty();
    assert!(
        rows.iter().all(|r| r.get("field").as_str() != "exposure"),
        "a filled value is not an adjustment: {rows:?}"
    );
    let path = dir.path().join("dark.png");
    let (_, _, px) = decode_stored_png_rgb(&path);
    let subject: Vec<f64> = px
        .iter()
        .zip(alpha(&path))
        .filter(|(_, a)| *a >= 250)
        .map(|(&p, _)| luma(p))
        .collect();
    assert!(!subject.is_empty());
    let median = quantile(subject, 0.5);
    assert!(median >= 0.30 * 255., "subject median luma {median}");

    let written = still(
        dir.path(),
        HERO,
        "dark_written.png",
        &format!("{dark},\"exposure\":1"),
    );
    assert_eq!(
        written.get("result").get("auto").get("exposure"),
        &Val::Null,
        "a written exposure is the request's"
    );
}

#[test]
fn camera_moves_reach_their_amount_at_the_end_frame() {
    let dir = stage_dir("w3l_move");
    let track = |name: &str, mv: &str| {
        run_cli_checked(
            dir.path(),
            None,
            &format!(
                r#"{{"op":"shot","renderer":"cpu","width":96,"height":54,"fps":24,"start_frame":0,"end_frame":12,"actors":[{HERO}],"camera":{{"target":[0,0.9,0],"yaw_deg":0,"pitch_deg":5,"distance":4,"move":{mv}}},"camera_out":"{name}.json","format":"png_seq","output":"{name}"}}"#
            ),
        );
        let cam = parse_json(&fs::read_to_string(dir.path().join(format!("{name}.json"))).unwrap());
        let at = |i: usize| {
            let f = &cam.get("frames").as_arr()[i];
            let p: Vec<f64> = f.get("pos").as_arr().iter().map(Val::as_f64).collect();
            let t: Vec<f64> = f.get("target").as_arr().iter().map(Val::as_f64).collect();
            [p[0] - t[0], p[1] - t[1], p[2] - t[2]]
        };
        (at(0), at(12))
    };
    let len = |v: [f64; 3]| v.iter().map(|x| x * x).sum::<f64>().sqrt();
    let (s, e) = track("push", r#"{"kind":"push_in","amount":0.2}"#);
    assert!(
        (len(e) / len(s) - 0.8).abs() < 0.008,
        "push_in 0.2: {} -> {}",
        len(s),
        len(e)
    );
    let (s, e) = track("orbit", r#"{"kind":"orbit","amount":30}"#);
    let yaw = |v: [f64; 3]| v[0].atan2(v[2]).to_degrees();
    assert!(
        (turn(yaw(e), yaw(s)) - 30.).abs() < 0.5,
        "orbit 30: {} -> {}",
        yaw(s),
        yaw(e)
    );
}

#[test]
fn a_look_preset_reports_what_it_filled() {
    let dir = stage_dir("w3l_preset");
    let res = still(
        dir.path(),
        HERO,
        "gold.png",
        r#","look_preset":"cine_golden_hour""#,
    );
    let preset = res.get("result").get("look_preset");
    assert_eq!(preset.get("name").as_str(), "cine_golden_hour");
    let filled = |v: &Val| -> Vec<String> {
        v.get("filled")
            .as_arr()
            .iter()
            .map(|s| s.as_str().to_owned())
            .collect()
    };
    assert!(filled(preset).iter().any(|k| k == "lens"), "{preset:?}");
    let own = still(
        dir.path(),
        HERO,
        "gold_own.png",
        r#","look_preset":"cine_golden_hour","exposure":1.2"#,
    );
    assert!(
        !filled(own.get("result").get("look_preset"))
            .iter()
            .any(|k| k == "exposure")
    );
}

#[test]
#[ignore = "auto stage rig is not wired"]
fn the_exterior_stage_sizes_its_haze_from_the_camera() {
    let dir = stage_dir("w3l_exterior");
    let set = r#"{"model":"set.glb","offset":[2,0,-2]}"#;
    let res = still(
        dir.path(),
        &format!("{HERO},{set}"),
        "ext.png",
        r#","auto":{"stage":"exterior"}"#,
    );
    let stage = res.get("result").get("auto").get("stage");
    assert_eq!(stage.get("kind").as_str(), "exterior", "{res:?}");
    let d = camera(&res).get("dist").as_f64();
    for (got, k) in stage.get("fog").as_arr().iter().zip([1., 2.5, 8.]) {
        assert!(
            (got.as_f64() / (d * k) - 1.).abs() < 0.01,
            "fog {got:?} vs {d} x {k}"
        );
    }
    let yaw = camera(&res).get("yaw").as_f64();
    assert!(
        turn(stage.get("sun_az").as_f64(), yaw - 35.).abs() < 0.2,
        "{stage:?} yaw {yaw}"
    );
    let (_, _, px) = decode_stored_png_rgb(&dir.path().join("ext.png"));
    let y: Vec<f64> = px.iter().map(|&p| luma(p)).collect();
    let clip = y.iter().filter(|&&v| !(0.5..=254.5).contains(&v)).count() as f64 / y.len() as f64;
    let p50 = quantile(y, 0.5);
    assert!(
        clip <= 0.05 && (60.0..=200.0).contains(&p50),
        "clip {clip} p50 {p50}"
    );
}

#[test]
fn a_stage_asked_for_where_the_job_chose_one_is_listed() {
    let dir = stage_dir("w3l_closed");
    let res = still(
        dir.path(),
        HERO,
        "closed.png",
        r#","auto":{"stage":"exterior"},"background":{"top":[90,90,90],"bottom":[40,40,40]}"#,
    );
    assert_eq!(res.get("result").get("auto").get("stage"), &Val::Null);
    let rows = res.get("adjusted").as_arr_or_empty();
    assert!(
        rows.iter().any(|r| r.get("field").as_str() == "auto.stage"
            && r.get("why").as_str() == "stage_not_open"),
        "{rows:?}"
    );
}

#[test]
fn a_reversed_exposure_band_is_rejected_with_its_field() {
    let dir = stage_dir("w3l_band");
    let job = format!(
        r#"{{"op":"shot","renderer":"cpu","width":64,"height":36,"frame":0,"actors":[{HERO}],"output":"b.png","auto":{{"exposure":{{"band":[0.7,0.3]}}}}}}"#
    );
    let out = run_cli(
        &["submit", "--standalone", "--json", "-"],
        Some(&job),
        Some(dir.path()),
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(!out.status.success(), "{stdout}");
    assert!(
        parse_json(&stdout)
            .get("error")
            .as_str()
            .contains("auto.exposure.band"),
        "{stdout}"
    );
}
