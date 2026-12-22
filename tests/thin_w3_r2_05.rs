//! R2-05 vfx-A: today's particle requests keep their bytes (frozen from the baseline build), the new
//! fields at their defaults change nothing, and spawn, floor, prewarm and the result rows act as the
//! request documents them.
mod common;

use common::{TempDir, fixtures::build_action_gltf, json::Val, json::parse_json, run_cli};
use std::{fs, path::Path};

fn p(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// FNV-1a 64 of a file.
fn fnv(path: &Path) -> u64 {
    fs::read(path)
        .unwrap()
        .iter()
        .fold(0xcbf2_9ce4_8422_2325, |h, &b| {
            (h ^ b as u64).wrapping_mul(0x0100_0000_01b3)
        })
}

/// (succeeded, reply) of one standalone job.
fn submit(job: &str) -> (bool, Val) {
    let out = run_cli(&["submit", "--standalone", "--json", "-"], Some(job), None);
    (
        out.status.success(),
        parse_json(&String::from_utf8_lossy(&out.stdout)),
    )
}

fn reply(job: &str) -> Val {
    let (ok, reply) = submit(job);
    assert!(ok, "{job}\n{reply:?}");
    reply
}

fn result(job: &str) -> Val {
    reply(job).get("result").clone()
}

fn refused(job: &str) -> String {
    let (ok, reply) = submit(job);
    assert!(!ok, "accepted: {job}");
    reply.get("error").as_str().to_owned()
}

/// The animated test actor (hips, ankle.L stomping at 0.20..0.34 s, hand.R) in `dir`.
fn hero(dir: &Path) -> String {
    build_action_gltf(dir, "hero", [0.75, 0.45, 0.35, 1.0], 1.0);
    p(&dir.join("hero.gltf"))
}

/// The `vfx_explosion` template's effects (ring, sparks, decal, fluid, shockwave, shake).
const EXPLOSION: &str = r#""impact_frames":[{"duration_frames":3,"kind":"shockwave_warp","radius_end":0.8,"radius_start":0.05,"ring_width":0.12,"strength":0.7,"t0":0.1}],
"shake":{"amplitude":0.05,"duration_f":7,"frame":3},
"vfx_fluid_2d":[{"center":[0,0.5],"color":[0.18,0.14,0.14],"erode":0.35,"floor_y":0,"gas_n":96,"opacity":0.85,"rows":24,"size_m":6,"vel_n":48,"vents":[{"dose":1.5,"from":[0,0.35,0.5],"radius":0.55,"t0":0.08,"t1":0.32,"to":[0,1.35,0.5],"vel":[0,2.2]}],"vorticity":1.8}],
"vfx_particles":[{"blend":"add","color":[[1,0.95,0.8],[1,0.45,0.1]],"intensity":3.4,"kind":"ring","life_s":0.28,"pos":[0,0.8,0.5],"size":[0.25,2.2],"t0":0.1},{"color":[[1,0.9,0.6],[1,0.3,0.05]],"count":42,"gravity":11,"intensity":3.2,"kind":"sparks","life_s":0.65,"pos":[0,0.85,0.5],"size":[0.02,0.05],"t0":0.1},{"blend":"alpha","color":[[0.18,0.12,0.1],[0.06,0.06,0.06]],"kind":"decal","life_s":2,"opacity":0.65,"pos":[0,0.02,0.5],"size":[1.4,1.6],"soft_depth":0.5,"t0":0.14}]"#;

/// Attached mesh debris with a floor bounce, contact-triggered sparks with collision children,
/// smoke with expire children, splatting debris and a bone trail.
const ATTACHED: &str = r#""clip":"Action",
"vfx_trails":[{"bone":"hand.R","t0":0,"trail_s":0.2}],
"vfx_particles":[
{"kind":"mesh","model":"{model}","scale_range":[0.05,0.08],"attach":{"bone":"hand.R","offset":[0,0.1,0]},"dir":[0,1,0.3],"speed":2.5,"count":8,"t0":0.05,"t1":0.2,"life_s":1.0,"floor_mode":"bounce","seed":3},
{"kind":"sparks","trigger":{"kind":"on_contact"},"count":20,"life_s":0.5,"seed":7,"sub_emitters":[{"on":"collision","emitter":{"kind":"embers","count":2,"life_s":0.3}}]},
{"kind":"smoke","pos":[0.3,0.5,0.2],"count":10,"t0":0,"t1":0.3,"life_s":0.8,"sub_emitters":[{"on":"expire","emitter":{"kind":"dust","count":3,"life_s":0.4,"speed":0.6}}]},
{"kind":"mesh","model":"{model}","scale_range":[0.03,0.05],"pos":[-0.3,1.2,0.3],"count":5,"gravity":-9.8,"life_s":1.0,"floor_mode":"splat","seed":11}]"#;

fn still(model: &str, effects: &str, frame: usize, out: &Path) -> String {
    format!(
        r#"{{"op":"shot","model":"{model}","width":192,"height":108,"fps":30,"frame":{frame},"renderer":"cpu","output":"{}",{}}}"#,
        p(out),
        effects.replace("{model}", model)
    )
}

#[test]
fn todays_effects_keep_their_cpu_bytes() {
    let dir = TempDir::new("r2_05_frozen");
    let model = hero(dir.path());
    // (effects, frame, FNV-1a 64 of the PNG, particles born) from the baseline build
    for (name, effects, frame, hash, born) in [
        ("explosion", EXPLOSION, 6, 0x9a6b_4715_97b5_f939_u64, 44.),
        ("explosion", EXPLOSION, 14, 0x9ec8_086d_67e1_b0a8, 43.),
        ("attached", ATTACHED, 12, 0x56f2_07d7_7ac5_a3aa, 43.),
        ("attached", ATTACHED, 20, 0xdf78_46dd_fdfd_a485, 43.),
    ] {
        let out = dir.path().join(format!("{name}{frame}.png"));
        let res = result(&still(&model, effects, frame, &out));
        assert_eq!(
            res.get("cost").get("particles").get("particles").as_f64(),
            born,
            "{name} {frame}"
        );
        assert_eq!(fnv(&out), hash, "{name} frame {frame}: bytes changed");
    }
}

#[test]
fn new_fields_at_their_defaults_change_no_byte() {
    let dir = TempDir::new("r2_05_twin");
    let model = hero(dir.path());
    let plain = r#""clip":"Action","vfx_particles":[
{"kind":"sparks","pos":[0,1,0.3],"count":30,"life_s":0.6,"seed":2,"t0":0,"t1":0.2},
{"kind":"smoke","pos":[0.2,0.6,0.2],"count":8,"life_s":0.8,"t0":0,"t1":0.3},
{"kind":"dust","attach":{"bone":"hand.R","offset":[0,0.1,0]},"count":12,"life_s":0.5,"t0":0.05}]"#;
    let explicit = r#""clip":"Action","vfx_particles":[
{"kind":"sparks","pos":[0,1,0.3],"count":30,"life_s":0.6,"seed":2,"t0":0,"t1":0.2,"size_jitter":0,"life_jitter":0,"color_jitter":0,"tail_fade":0,"prewarm_s":0,"velocity":"dir","floor_mode":"none","spawn":{"shape":"point"},"opacity_keys":[[0,1]]},
{"kind":"smoke","pos":[0.2,0.6,0.2],"count":8,"life_s":0.8,"t0":0,"t1":0.3,"roll":false,"stretch_s":0},
{"kind":"dust","attach":{"bone":"hand.R","offset":[0,0.1,0],"space":"bone"},"count":12,"life_s":0.5,"t0":0.05}]"#;
    for frame in [4, 9] {
        let a = dir.path().join(format!("plain{frame}.png"));
        let b = dir.path().join(format!("explicit{frame}.png"));
        let plain_reply = reply(&still(&model, plain, frame, &a));
        let explicit_reply = reply(&still(&model, explicit, frame, &b));
        assert_eq!(
            fs::read(&a).unwrap(),
            fs::read(&b).unwrap(),
            "frame {frame}"
        );
        assert_eq!(
            explicit_reply.get("adjusted"),
            plain_reply.get("adjusted"),
            "frame {frame}"
        );
    }
}

/// `result.vfx_emitters` of one sparks emitter over frames 0..=24 with `extra` fields.
fn falling(model: &str, dir: &Path, extra: &str) -> Val {
    let out = dir.join(format!("seq{}", fs::read_dir(dir).unwrap().count()));
    let job = format!(
        r#"{{"op":"shot","model":"{model}","format":"png_seq","start_frame":0,"end_frame":24,"width":64,"height":36,"renderer":"cpu","output":"{}",
"vfx_particles":[{{"kind":"sparks","pos":[0,1,0],"dir":[1,0,0],"spread_deg":20,"speed":1,"gravity":-9.8,"count":8,"life_s":1,"seed":5{extra}}}]}}"#,
        p(&out)
    );
    result(&job).get("vfx_emitters").as_arr()[0].clone()
}

#[test]
fn floor_modes_hold_particles_at_the_floor() {
    let dir = TempDir::new("r2_05_floor");
    let model = hero(dir.path());
    let through = falling(&model, dir.path(), "");
    assert!(through.get("y_min").as_f64() < -0.5, "{through:?}");
    for mode in ["slide", "bounce", "kill"] {
        let row = falling(&model, dir.path(), &format!(r#","floor_mode":"{mode}""#));
        // centres between 120 Hz steps may sit one step below the plane
        assert!(row.get("y_min").as_f64() >= -0.1, "{mode}: {row:?}");
        assert!(row.get("y_max").as_f64() < 1.05, "{mode}: {row:?}");
    }
    let slide = falling(
        &model,
        dir.path(),
        r#","floor_mode":"slide","floor_y":0.25"#,
    );
    assert_eq!(slide.get("y_min").as_f64(), 0.25, "{slide:?}");
}

#[test]
fn spawn_shapes_and_prewarm_place_births() {
    let dir = TempDir::new("r2_05_spawn");
    let model = hero(dir.path());
    let row = |fields: &str, frame: usize| {
        let out = dir.path().join(format!(
            "s{}.png",
            fs::read_dir(dir.path()).unwrap().count()
        ));
        let job = format!(
            r#"{{"op":"shot","model":"{model}","width":64,"height":36,"frame":{frame},"renderer":"cpu","output":"{}","vfx_particles":[{{"kind":"dust","count":64,"speed":0,"gravity":0,"life_s":2,"size":[0.02,0.02]{fields}}}]}}"#,
            p(&out)
        );
        result(&job).get("vfx_emitters").as_arr()[0].clone()
    };
    let point = row(r#","pos":[0,1,0]"#, 2);
    let sphere = row(r#","pos":[0,1,0],"spawn":{"shape":"sphere","radius":1}"#, 2);
    let side = |r: &Val| {
        r.get("box_m")
            .as_arr()
            .iter()
            .map(Val::as_f64)
            .fold(0., f64::max)
    };
    assert!(side(&point) < 0.1, "{point:?}");
    // a radius-1 sphere of births spans more than 1.2 m on its widest side
    assert!(side(&sphere) > 1.2, "{sphere:?}");
    assert!(sphere.get("y_min").as_f64() >= -1e-9 && sphere.get("y_max").as_f64() <= 2.0 + 1e-9);
    // births lie on the hips -> hand.R segment, 0.15 m tall until the hand moves at 0.42 s
    let bones = row(r#","spawn":{"shape":"bones","bones":["hips","hand.R"]}"#, 2);
    let rise = bones.get("y_max").as_f64() - bones.get("y_min").as_f64();
    assert!((0.1..=0.151).contains(&rise), "{bones:?}");
    // the body mesh spans y 0.27..1.55 m at rest, which the clip keeps at t 0
    let mesh = row(r#","spawn":{"shape":"mesh","match":"Body"}"#, 2);
    let (lo, hi) = (mesh.get("y_min").as_f64(), mesh.get("y_max").as_f64());
    assert!(
        lo >= 0.27 - 1e-3 && hi <= 1.55 + 1e-3 && hi - lo > 0.5,
        "{mesh:?}"
    );
    // at frame 3 (0.1 s) births 1 s before t0 have risen >= 0.65·1.1 m (speed jitter 0.65..1.35)
    let smoke = |extra: &str| {
        let out = dir.path().join(format!(
            "m{}.png",
            fs::read_dir(dir.path()).unwrap().count()
        ));
        let job = format!(
            r#"{{"op":"shot","model":"{model}","width":64,"height":36,"fps":30,"frame":3,"renderer":"cpu","output":"{}","vfx_particles":[{{"kind":"smoke","pos":[0,0.5,0],"speed":1,"spread_deg":0,"drag":0,"gravity":0,"count":6,"life_s":2,"t0":0{extra}}}]}}"#,
            p(&out)
        );
        result(&job).get("vfx_emitters").as_arr()[0]
            .get("y_max")
            .as_f64()
    };
    assert!(smoke("") < 0.5 + 0.14);
    assert!(smoke(r#","prewarm_s":1"#) > 0.5 + 0.7);
}

#[test]
fn result_rows_report_contact_speed_and_model_size() {
    let dir = TempDir::new("r2_05_rows");
    let model = hero(dir.path());
    let out = dir.path().join("rows.png");
    let job = format!(
        r#"{{"op":"shot","model":"{model}","clip":"Action","width":64,"height":36,"frame":10,"renderer":"cpu","output":"{}","vfx_particles":[
{{"kind":"sparks","trigger":{{"kind":"on_contact"}},"count":6,"life_s":0.5}},
{{"kind":"mesh","model":"builtin:rock","pos":[0,1,0],"speed":0,"gravity":0,"count":4,"t0":0,"life_s":2,"scale_range":[0.1,0.2]}}]}}"#,
        p(&out)
    );
    let res = result(&job);
    let trig = &res.get("vfx_triggers").as_arr()[0];
    let fired = trig.get("fired_frames").as_arr().len();
    let approach = trig.get("approach_mps").as_arr();
    assert!(fired > 0 && approach.len() == fired, "{trig:?}");
    assert!(approach.iter().all(|s| s.as_f64() > 0.), "{trig:?}");
    let rows = res.get("vfx_emitters").as_arr();
    let mesh = rows
        .iter()
        .find(|r| r.get("kind").as_str() == "mesh")
        .unwrap();
    // builtin:rock: about 1 m across, so its rest diagonal is 1.4..2.2 m, times scale 0.2
    let model_m = mesh.get("model_m").as_f64();
    assert!((0.25..0.5).contains(&model_m), "{mesh:?}");
    let sides = mesh.get("box_m").as_arr();
    // the old diagonal bound 0.5 * 0.1 * 1.4 m, as the side of a cube
    assert!(
        sides
            .iter()
            .all(|x| x.as_f64() >= 0.5 * 0.1 * 1.4 / 3f64.sqrt() - 1e-3),
        "{mesh:?}"
    );
    for r in rows {
        assert!(r.get("y_min").as_f64() <= r.get("y_max").as_f64(), "{r:?}");
    }
}

#[test]
fn out_of_range_effect_fields_are_refused_with_their_path() {
    let dir = TempDir::new("r2_05_refuse");
    let model = hero(dir.path());
    let out = p(&dir.path().join("x.png"));
    let job = |particle: &str| {
        format!(
            r#"{{"op":"shot","model":"{model}","frame":0,"width":32,"height":18,"renderer":"cpu","output":"{out}","vfx_particles":[{{{particle}}}]}}"#
        )
    };
    for (particle, says) in [
        (
            r#""kind":"smoke","pos":[0,1,0],"lit":{"scatter_g":1}"#,
            "scatter_g",
        ),
        (
            r#""kind":"embers","pos":[0,1,0],"temperature":[0,1200]"#,
            "temperature",
        ),
        (
            r#""kind":"embers","pos":[0,1,0],"emission":2"#,
            "temperature",
        ),
        (
            r#""kind":"sparks","attach":{"bone":"hand.R","space":"camera"}"#,
            "space",
        ),
        (
            r#""kind":"dust","pos":[0,1,0],"spawn":{"shape":"disc","radius":1,"bones":["hips"]}"#,
            "bones",
        ),
        (
            r#""kind":"dust","spawn":{"shape":"mesh","match":"nothing_here"}"#,
            "nothing_here",
        ),
        (
            r#""kind":"smoke","pos":[0,1,0],"flipbook":{"cols":2,"rows":3,"frames":7}"#,
            "flipbook",
        ),
        (
            r#""kind":"sparks","pos":[0,1,0],"size_jitter":1.5"#,
            "size_jitter",
        ),
        (
            r#""kind":"decal","pos":[0,0,0],"pattern":"cracks","radial":-0.5"#,
            "radial",
        ),
    ] {
        let err = refused(&job(particle));
        assert!(err.contains(says), "{particle}: {err}");
    }
}

#[test]
fn an_emitter_that_never_lives_has_a_null_peak_frame_as_the_schema_says() {
    let dir = TempDir::new("r2_05_never");
    let model = hero(dir.path());
    // frames 0..=24 end at 1 s
    let never = falling(&model, dir.path(), r#","t0":2"#);
    assert_eq!(never.get("alive_peak").as_f64(), 0.0, "{never:?}");
    assert_eq!(never.get("alive_peak_frame"), &Val::Null, "{never:?}");
    let lives = falling(&model, dir.path(), "");
    assert!(lives.get("alive_peak_frame").as_f64() >= 0.0, "{lives:?}");
    let field = &formframe::discovery::schema()["$defs"]["result_shot"]["properties"]["vfx_emitters"]
        ["items"]["properties"]["alive_peak_frame"];
    let types: Vec<&str> = match field["type"].items() {
        Ok(list) => list.iter().map(|t| t.s().unwrap()).collect(),
        Err(_) => vec![field["type"].s().unwrap()],
    };
    assert_eq!(types, ["integer", "null"]);
    let text = field["description"].s().unwrap();
    assert!(text.contains("null when alive_peak is 0"), "{text}");
}
