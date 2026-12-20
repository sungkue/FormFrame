//! Time expressions, marks and binds (w3b): resolved at the request boundary to the numbers a
//! plain request would carry, reported in `result.marks`, refused with one line naming the field.
mod common;
use common::{
    TempDir,
    fixtures::build_action_gltf,
    glb::{build_glb, push_f32, push_u16},
    json::{Val, parse_json},
};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

/// `job` in `dir`: (exit ok, parsed stdout).
fn submit(dir: &Path, job: &str, dry: bool) -> (bool, Val) {
    let mut args = vec!["submit", "--standalone"];
    if dry {
        args.push("--dry-run");
    }
    args.extend(["--json", "-"]);
    let mut child = Command::new(common::bin())
        .args(&args)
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
    (
        out.status.success(),
        parse_json(&String::from_utf8_lossy(&out.stdout)),
    )
}

fn run(dir: &Path, job: &str, dry: bool) -> Val {
    let (ok, reply) = submit(dir, job, dry);
    assert!(ok, "{reply:?}");
    reply
}

fn error(dir: &Path, job: &str) -> String {
    let (ok, reply) = submit(dir, job, false);
    assert!(!ok, "expected an error: {reply:?}");
    reply.get("error").as_str().to_owned()
}

/// `marks.rows` as (name, frame); frame None = pending.
fn rows(table: &Val) -> Vec<(String, Option<f64>)> {
    table
        .get("rows")
        .as_arr()
        .iter()
        .map(|r| {
            let r = r.as_arr();
            let frame = match &r[1] {
                Val::Null => None,
                v => Some(v.as_f64()),
            };
            (r[0].as_str().to_owned(), frame)
        })
        .collect()
}

fn has(table: &Val, name: &str, frame: f64) -> bool {
    rows(table)
        .iter()
        .any(|(n, f)| n == name && f.is_some_and(|f| (f - frame).abs() < 1e-6))
}

/// The fixture hero, its Action clip (1 s) carrying a clip-edit event `hit` at clip frame 12 of 30 fps.
fn hero(dir: &Path) {
    build_action_gltf(dir, "hero", [0.75, 0.45, 0.35, 1.0], 1.0);
    let p = dir.join("hero.gltf");
    let gltf = fs::read_to_string(&p).unwrap().replacen(
        "\"name\": \"Action\",",
        "\"name\": \"Action\", \"extras\": {\"formframe_events\": {\"hit_frame\": 12, \"fps\": 30}},",
        1,
    );
    fs::write(p, gltf).unwrap();
}

const VIEW: &str = r#""width":64,"height":64,"renderer":"cpu","camera":{"pos":[0,1.2,3.5],"target":[0,1,0],"fov_deg":40}"#;

fn still(out: &str, times: &str) -> String {
    format!(
        r#"{{"op":"shot","model":"hero.gltf","clip":"Action","frame":31,{VIEW},"output":"{out}","point_lights":[{{"id":"lamp","color":[0,2,0],"range":4,"pos":[0,1.5,1]}}],{times}}}"#
    )
}

const NAMED: &str = r#""marks":{"hit":"30f"},"hitstops":[{"t":"hit","duration_s":"3f","mark":"stop"}],"light_keys":[{"frame":"hit","point_lights":[{"id":"lamp","intensity":5}]}]"#;
const NUMBERS: &str = r#""hitstops":[{"t":1,"duration_s":0.1}],"light_keys":[{"frame":30,"point_lights":[{"id":"lamp","intensity":5}]}]"#;

/// Named times render the pixels of their numeric twin (30f = 1 s = frame 30, 3f = 0.1 s) and the
/// reply lists the marks at their output frames.
#[test]
fn named_times_render_like_their_numbers() {
    let dir = TempDir::new("w3b_twins");
    hero(dir.path());
    let named = run(dir.path(), &still("named.png", NAMED), false);
    run(dir.path(), &still("plain.png", NUMBERS), false);
    let a = fs::read(dir.path().join("named.png")).unwrap();
    let b = fs::read(dir.path().join("plain.png")).unwrap();
    assert!(a == b, "named and numeric twins differ");
    assert_eq!(named.get("adjusted"), &Val::Null, "{named:?}");
    let marks = named.get("result").get("marks");
    assert_eq!(marks.get("fps").as_f64(), 30.);
    assert_eq!(marks.get("window"), &parse_json("[31,31]"));
    assert!(
        has(marks, "hit", 30.) && has(marks, "stop", 30.) && has(marks, "stop:end", 33.),
        "{marks:?}"
    );
    // a leaf dry run resolves the same table
    let plan = run(dir.path(), &still("dry.png", NAMED), true);
    assert_eq!(plan.get("result").get("status").as_str(), "planned");
    assert!(has(plan.get("result").get("marks"), "hit", 30.), "{plan:?}");
}

#[test]
fn impact_time_is_in_output_seconds_even_with_a_speed_ramp() {
    let dir = TempDir::new("w3b_impact_clock");
    hero(dir.path());
    let render = |name: &str, t0: &str| {
        let job = format!(
            r#"{{"op":"shot","model":"hero.gltf","clip":"Action","frame":10,"fps":10,{VIEW},"output":"{name}.png",
                "marks":{{"cue":1}},"time_scale_keys":[{{"t":0,"scale":0.5}}],
                "impact_frames":[{{"kind":"impact_flash","mode":"invert","t0":{t0},"duration_frames":1,"strength":1}}]}}"#
        );
        run(dir.path(), &job, false);
        fs::read(dir.path().join(format!("{name}.png"))).unwrap()
    };
    let numeric = render("numeric", "1");
    assert!(numeric != render("earlier", "0.5"));
    assert!(numeric == render("literal", r#""1s""#));
    assert!(numeric == render("named", r#""cue""#));
}

/// A clip event plays once per pass of its clip: the base clip at 0.4 s, the beat from 0.5 s at
/// 0.9 s (actor clock). A hitstop at 0.2 s for 0.1 s moves both 0.1 s later on the output clock; a
/// hitstop named at the second event starts there (1.0 s); an offset that lands between frames
/// rounds and says so.
#[test]
fn clip_events_are_marks() {
    let dir = TempDir::new("w3b_events");
    hero(dir.path());
    let job = format!(
        r#"{{"op":"shot","model":"hero.gltf","clip":"Action","beats":[{{"clip":"Action","t0":0.5,"t1":1.5}}],"start_frame":0,"end_frame":45,{VIEW},"output":"ev.mp4",
            "hitstops":[{{"t":0.2,"duration_s":0.1}},{{"t":"0:hit#2","duration_s":0.1,"mark":"stop"}}],
            "camera_keys":[{{"frame":0,"target":[0,1,0]}},{{"frame":"0:hit#2+0.25s","target":[0,1,0]}}]}}"#
    );
    let reply = run(dir.path(), &job, true);
    let marks = reply.get("result").get("marks");
    for (name, frame) in [
        ("0:hit", 15.),
        ("0:hit", 30.),
        ("stop", 30.),
        ("stop:end", 33.),
    ] {
        assert!(has(marks, name, frame), "{name} at {frame}: {marks:?}");
    }
    // 1.0 s + 0.25 s = frame 37.5 on the world clock (no time_scale_keys): rounds to 38
    let adjusted = reply.get("adjusted").as_arr();
    assert!(
        adjusted
            .iter()
            .any(|a| a.get("field").as_str() == "camera_keys.1.frame"
                && a.get("got").as_str() == "0:hit#2+0.25s"
                && a.get("used").as_f64() == 38.
                && a.get("why").as_str() == "rounded_to_frame"),
        "{reply:?}"
    );
}

/// Each refusal names the field, the value and what is accepted.
#[test]
fn bad_times_are_refused_in_one_line() {
    let dir = TempDir::new("w3b_errors");
    hero(dir.path());
    let with = |times: &str| still("e.png", times);
    let e = error(
        dir.path(),
        &with(r#""marks":{"hit":"30f"},"light_keys":[{"frame":"hit+2"}]"#),
    );
    assert!(
        e.contains("'hit+2' is not a time: offset '+2' needs a unit s or f; accepted: number"),
        "{e}"
    );
    let e = error(
        dir.path(),
        &with(r#""marks":{"hit":"30f"},"light_keys":[{"frame":"hitt"}]"#),
    );
    assert!(
        e.starts_with("light_keys[0].frame: 'hitt' is not a mark; marks: ") && e.contains("hit"),
        "{e}"
    );
    let e = error(
        dir.path(),
        &with(r#""marks":{"hit":"30f"},"hitstops":[{"t":1,"duration_s":"hit"}]"#),
    );
    assert!(
        e.contains(
            "'hit' names a mark but this field is a length; accepted: number, \"<n>s\", \"<n>f\""
        ),
        "{e}"
    );
    let e = error(dir.path(), &with(r#""marks":{"a":"b","b":"a"}"#));
    assert!(
        e.contains("depends on itself: ")
            && e.ends_with("replace one link with a number or a request mark"),
        "{e}"
    );
    let e = error(dir.path(), &with(r#""light_keys":[{"frame":"0f-1f"}]"#));
    assert_eq!(
        e,
        "light_keys[0].frame: '0f-1f' resolves to -0.033 s, before frame 0"
    );
    let e = error(
        dir.path(),
        &with(r#""time_scale_keys":[{"t":"0:hit","scale":0.5}]"#),
    );
    assert!(
        e.starts_with("time_scale_keys[0].t: '0:hit' needs the clock this field defines"),
        "{e}"
    );
}

/// Actor labels and mark names share one namespace; a bind names a real actor and bone.
#[test]
fn names_and_binds_are_checked() {
    let dir = TempDir::new("w3b_names");
    hero(dir.path());
    let actor = format!(
        r#"{{"op":"shot","actors":[{{"model":"hero.gltf","label":"hero","clip":"Action"}}],"frame":3,{VIEW},"output":"n.png","marks":{{"hero":"1s"}}}}"#
    );
    assert_eq!(
        error(dir.path(), &actor),
        "mark 'hero' is defined twice: actor label and marks.hero"
    );
    let cam = |target: &str| {
        format!(
            r#"{{"op":"shot","model":"hero.gltf","clip":"Action","frame":3,"width":64,"height":64,"renderer":"cpu","camera":{{"pos":[0,1.2,3.5],"target":{target},"fov_deg":40}},"output":"b.png"}}"#
        )
    };
    let e = error(dir.path(), &cam(r#"{"actor":"tiger","at":"0f"}"#));
    assert_eq!(
        e,
        "camera.target.actor: 'tiger' is not an actor; actors: 0 0"
    );
    let e = error(dir.path(), &cam(r#"{"actor":0,"bone":"nose","at":"0f"}"#));
    assert!(e.starts_with("camera.target.bone: "), "{e}");
    // frozen on the hips at frame 0: a plain point by the time the camera reads it
    run(
        dir.path(),
        &cam(r#"{"actor":0,"bone":"hips","at":"0f"}"#),
        false,
    );
    assert!(dir.path().join("b.png").is_file());
}

struct GlbChannel {
    node_name: String,
    path: String,
    times: Vec<f32>,
    values: Vec<f32>,
}

fn read_f32_accessor(doc: &Val, bin: &[u8], acc_idx: usize) -> Vec<f32> {
    let acc = &doc.get("accessors").as_arr()[acc_idx];
    let bv_idx = acc.get("bufferView").as_f64() as usize;
    let bv = &doc.get("bufferViews").as_arr()[bv_idx];
    let bv_off = match bv.get("byteOffset") {
        Val::Num(n) => *n as usize,
        _ => 0,
    };
    let acc_off = match acc.get("byteOffset") {
        Val::Num(n) => *n as usize,
        _ => 0,
    };
    let count = acc.get("count").as_f64() as usize;
    let comps = match acc.get("type").as_str() {
        "SCALAR" => 1,
        "VEC2" => 2,
        "VEC3" => 3,
        "VEC4" => 4,
        other => panic!("unexpected accessor type {other}"),
    };
    let start = bv_off + acc_off;
    let total = count * comps;
    (0..total)
        .map(|i| {
            let o = start + i * 4;
            f32::from_le_bytes([bin[o], bin[o + 1], bin[o + 2], bin[o + 3]])
        })
        .collect()
}

fn read_glb_clip_channels(path: &Path, clip_name: &str) -> Vec<GlbChannel> {
    let bytes = fs::read(path).unwrap();
    assert_eq!(&bytes[0..4], b"glTF");
    let json_len = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]) as usize;
    let json_str = std::str::from_utf8(&bytes[20..20 + json_len]).unwrap();
    let doc = parse_json(json_str);
    let bin_hdr = 20 + json_len;
    let bin_len = u32::from_le_bytes([
        bytes[bin_hdr],
        bytes[bin_hdr + 1],
        bytes[bin_hdr + 2],
        bytes[bin_hdr + 3],
    ]) as usize;
    let bin = &bytes[bin_hdr + 8..bin_hdr + 8 + bin_len];
    let nodes = doc.get("nodes").as_arr();
    let anim = doc
        .get("animations")
        .as_arr()
        .iter()
        .find(|a| a.get("name").as_str() == clip_name)
        .unwrap_or_else(|| panic!("clip {clip_name} not found"));
    let samplers = anim.get("samplers").as_arr();
    anim.get("channels")
        .as_arr()
        .iter()
        .map(|c| {
            let s = &samplers[c.get("sampler").as_f64() as usize];
            let target = c.get("target");
            let node_idx = target.get("node").as_f64() as usize;
            GlbChannel {
                node_name: nodes[node_idx].get("name").as_str().to_owned(),
                path: target.get("path").as_str().to_owned(),
                times: read_f32_accessor(&doc, bin, s.get("input").as_f64() as usize),
                values: read_f32_accessor(&doc, bin, s.get("output").as_f64() as usize),
            }
        })
        .collect()
}

fn sample_linear_vec(times: &[f32], values: &[f32], width: usize, t: f32) -> Vec<f32> {
    let hi = times.partition_point(|&x| x <= t).min(times.len() - 1);
    let lo = if t >= times[hi] {
        hi
    } else {
        hi.saturating_sub(1)
    };
    let dt = times[hi] - times[lo];
    let u = if dt > 0.0 {
        ((t - times[lo]) / dt).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (0..width)
        .map(|k| values[lo * width + k] + (values[hi * width + k] - values[lo * width + k]) * u)
        .collect()
}

/// Build a GLB with node 0 `Pivot` (translation) and node 1 `Marker` (morph mesh with 1 or 2 targets).
/// `clips`: list of `(name, times, translations, weights_flat)`.
fn write_morph_pivot_glb(path: &Path, two_targets: bool, clips: &[(&str, &[f32], &[f32], &[f32])]) {
    let mut bin = Vec::new();
    let mut bvs = Vec::new();
    let mut accs = Vec::new();
    let mut push_bv = |off_len: (usize, usize)| -> usize {
        bvs.push(format!(
            r#"{{"buffer":0,"byteOffset":{},"byteLength":{}}}"#,
            off_len.0, off_len.1
        ));
        bvs.len() - 1
    };
    let base_pos: [f32; 9] = [-0.2, 0.0, 0.0, 0.2, 0.0, 0.0, 0.0, 0.3, 0.0];
    let base_nrm: [f32; 9] = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0];
    let d0: [f32; 9] = [0.0, 0.5, 0.0, 0.0, 0.5, 0.0, 0.0, 0.5, 0.0];
    let d1: [f32; 9] = [0.5, 0.0, 0.0, 0.5, 0.0, 0.0, 0.5, 0.0, 0.0];
    let idx: [u16; 3] = [0, 1, 2];
    let joints0: [u16; 12] = [0; 12];
    let weights0: [f32; 12] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0];
    let ibm: [f32; 16] = [
        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
    ];

    let bv_p = push_bv(push_f32(&mut bin, &base_pos));
    accs.push(format!(
        r#"{{"bufferView":{bv_p},"componentType":5126,"count":3,"type":"VEC3","min":[-0.2,0,0],"max":[0.2,0.3,0]}}"#
    ));
    let bv_n = push_bv(push_f32(&mut bin, &base_nrm));
    accs.push(format!(
        r#"{{"bufferView":{bv_n},"componentType":5126,"count":3,"type":"VEC3"}}"#
    ));
    let bv_d0 = push_bv(push_f32(&mut bin, &d0));
    accs.push(format!(
        r#"{{"bufferView":{bv_d0},"componentType":5126,"count":3,"type":"VEC3","min":[0,0.5,0],"max":[0,0.5,0]}}"#
    ));
    let bv_i = push_bv(push_u16(&mut bin, &idx));
    accs.push(format!(
        r#"{{"bufferView":{bv_i},"componentType":5123,"count":3,"type":"SCALAR"}}"#
    ));
    let bv_j = push_bv(push_u16(&mut bin, &joints0));
    accs.push(format!(
        r#"{{"bufferView":{bv_j},"componentType":5123,"count":3,"type":"VEC4"}}"#
    ));
    let bv_sw = push_bv(push_f32(&mut bin, &weights0));
    accs.push(format!(
        r#"{{"bufferView":{bv_sw},"componentType":5126,"count":3,"type":"VEC4"}}"#
    ));
    let bv_ibm = push_bv(push_f32(&mut bin, &ibm));
    accs.push(format!(
        r#"{{"bufferView":{bv_ibm},"componentType":5126,"count":1,"type":"MAT4"}}"#
    ));
    let (targets_json, defaults_json) = if two_targets {
        let bv_d1 = push_bv(push_f32(&mut bin, &d1));
        accs.push(format!(
            r#"{{"bufferView":{bv_d1},"componentType":5126,"count":3,"type":"VEC3","min":[0.5,0,0],"max":[0.5,0,0]}}"#
        ));
        (r#"[{"POSITION":2},{"POSITION":7}]"#, "[0.0,0.0]")
    } else {
        (r#"[{"POSITION":2}]"#, "[0.0]")
    };

    let mut anims = Vec::new();
    for &(name, times, trans, weights) in clips {
        let min_t = times.iter().copied().fold(f32::INFINITY, f32::min);
        let max_t = times.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        let bv_t = push_bv(push_f32(&mut bin, times));
        let acc_t = accs.len();
        accs.push(format!(
            r#"{{"bufferView":{bv_t},"componentType":5126,"count":{},"type":"SCALAR","min":[{min_t}],"max":[{max_t}]}}"#,
            times.len()
        ));
        let bv_tr = push_bv(push_f32(&mut bin, trans));
        let acc_tr = accs.len();
        accs.push(format!(
            r#"{{"bufferView":{bv_tr},"componentType":5126,"count":{},"type":"VEC3"}}"#,
            times.len()
        ));
        let bv_w = push_bv(push_f32(&mut bin, weights));
        let acc_w = accs.len();
        accs.push(format!(
            r#"{{"bufferView":{bv_w},"componentType":5126,"count":{},"type":"SCALAR"}}"#,
            weights.len()
        ));
        anims.push(format!(
            r#"{{"name":"{name}","samplers":[{{"input":{acc_t},"output":{acc_tr},"interpolation":"LINEAR"}},{{"input":{acc_t},"output":{acc_w},"interpolation":"LINEAR"}}],"channels":[{{"sampler":0,"target":{{"node":0,"path":"translation"}}}},{{"sampler":1,"target":{{"node":1,"path":"weights"}}}}]}}"#
        ));
    }

    let doc = format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0,1]}}],"nodes":[{{"name":"Pivot","translation":[0,0,0]}},{{"name":"Marker","mesh":0,"skin":0,"weights":{defaults_json}}}],"skins":[{{"joints":[0],"inverseBindMatrices":6}}],"meshes":[{{"weights":{defaults_json},"primitives":[{{"attributes":{{"POSITION":0,"NORMAL":1,"JOINTS_0":4,"WEIGHTS_0":5}},"indices":3,"targets":{targets_json}}}]}}],"buffers":[{{"byteLength":{}}}],"bufferViews":[{}],"accessors":[{}],"animations":[{}]}}"#,
        bin.len(),
        bvs.join(","),
        accs.join(","),
        anims.join(",")
    );
    fs::write(path, build_glb(&doc, &bin)).unwrap();
}

fn has_edit(reply: &Val, name: &str) -> bool {
    reply
        .get("result")
        .get("applied_edits")
        .as_arr()
        .iter()
        .any(|e| e.as_str() == name)
}

/// Issue #63: retime without explicit morph_keys must resample weight tracks to match the retimed
/// duration and must not report "morph_keys" in applied_edits.
#[test]
fn clip_edit_retime_resamples_morph_weights_without_morph_keys() {
    let dir = TempDir::new("w3b_issue63_retime");
    let src = dir.path().join("src.glb");
    let out = dir.path().join("out.glb");
    write_morph_pivot_glb(
        &src,
        false,
        &[(
            "Main",
            &[0.0, 1.0, 2.0],
            &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 2.0, 0.0, 0.0],
            &[0.0, 1.0, 0.0],
        )],
    );
    let job = r#"{"op":"clip-edit","model":"src.glb","source_clip":"Main","clip":"Out","output":"out.glb","fps":24,"retime":[[0,0],[24,24]],"verify_with_gate":true}"#;
    let reply = run(dir.path(), job, false);
    assert_eq!(reply.get("result").get("frames").as_f64(), 25.0);
    assert!(has_edit(&reply, "retime"), "{reply:?}");
    assert!(!has_edit(&reply, "morph_keys"), "{reply:?}");
    assert_ne!(reply.get("result").get("gate"), &Val::Null, "{reply:?}");

    let channels = read_glb_clip_channels(&out, "Out");
    let pos = channels
        .iter()
        .find(|c| c.node_name == "Pivot" && c.path == "translation")
        .unwrap();
    let wt = channels
        .iter()
        .find(|c| c.node_name == "Marker" && c.path == "weights")
        .unwrap();
    let dur = channels
        .iter()
        .map(|c| *c.times.last().unwrap())
        .fold(0.0f32, f32::max);
    assert!(
        (pos.times.last().unwrap() - 1.0).abs() < 1e-5,
        "{:?}",
        pos.times
    );
    assert!(
        (wt.times.last().unwrap() - 1.0).abs() < 1e-5,
        "{:?}",
        wt.times
    );
    assert!((dur - 1.0).abs() < 1e-5, "clip duration {dur}");
    assert_eq!(wt.values.len(), 25);
    assert!((wt.values[0] - 0.0).abs() < 1e-5);
    assert!((wt.values[12] - 0.5).abs() < 1e-5);
    assert!((wt.values[24] - 1.0).abs() < 1e-5);
}

/// Piecewise speed ramp retime must sample morph weights at the exact same source instant as poses.
#[test]
fn clip_edit_piecewise_retime_syncs_morph_weights_with_pose() {
    let dir = TempDir::new("w3b_issue63_ramp");
    let src = dir.path().join("src.glb");
    let out = dir.path().join("out.glb");
    write_morph_pivot_glb(
        &src,
        false,
        &[(
            "Main",
            &[0.0, 1.0, 2.0],
            &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 2.0, 0.0, 0.0],
            &[0.0, 1.0, 0.0],
        )],
    );
    let job = r#"{"op":"clip-edit","model":"src.glb","source_clip":"Main","clip":"Out","output":"out.glb","fps":24,"retime":[[0,0],[12,24],[48,36]]}"#;
    let reply = run(dir.path(), job, false);
    assert_eq!(reply.get("result").get("frames").as_f64(), 37.0);
    assert!(has_edit(&reply, "retime"), "{reply:?}");
    assert!(!has_edit(&reply, "morph_keys"), "{reply:?}");

    let channels = read_glb_clip_channels(&out, "Out");
    let pos = channels
        .iter()
        .find(|c| c.node_name == "Pivot" && c.path == "translation")
        .unwrap();
    let wt = channels
        .iter()
        .find(|c| c.node_name == "Marker" && c.path == "weights")
        .unwrap();
    assert!((pos.times.last().unwrap() - 1.5).abs() < 1e-5);
    assert!((wt.times.last().unwrap() - 1.5).abs() < 1e-5);
    assert_eq!(wt.values.len(), 37);
    for f in 0..=36 {
        let t = f as f32 / 24.0;
        let src_f = if f <= 24 {
            f as f32 * 0.5
        } else {
            12.0 + (f - 24) as f32 * 3.0
        };
        let src_t = src_f / 24.0;
        let expected_w = if src_t <= 1.0 { src_t } else { 2.0 - src_t };
        let got_pos = sample_linear_vec(&pos.times, &pos.values, 3, t)[0];
        assert!(
            (got_pos - src_t).abs() < 1e-4,
            "frame {f}: pos {got_pos} != {src_t}"
        );
        assert!(
            (wt.values[f] - expected_w).abs() < 1e-4,
            "frame {f}: w {} != {expected_w}",
            wt.values[f]
        );
    }
}

/// Retime + explicit morph_keys editing only target 0 must keep target 1 retimed from the source.
#[test]
fn clip_edit_retime_with_partial_morph_keys_preserves_retimed_sibling() {
    let dir = TempDir::new("w3b_issue63_partial_keys");
    let src = dir.path().join("src.glb");
    let out = dir.path().join("out.glb");
    write_morph_pivot_glb(
        &src,
        true,
        &[(
            "Main",
            &[0.0, 1.0, 2.0],
            &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 2.0, 0.0, 0.0],
            &[0.0, 0.2, 1.0, 0.8, 0.0, 0.2],
        )],
    );
    let job = r#"{"op":"clip-edit","model":"src.glb","source_clip":"Main","clip":"Out","output":"out.glb","fps":24,"retime":[[0,0],[24,24]],"morph_keys":[{"node":"Marker","target":0,"keys":[[0,0.9],[24,0.1]]}]}"#;
    let reply = run(dir.path(), job, false);
    assert!(has_edit(&reply, "retime"), "{reply:?}");
    assert!(has_edit(&reply, "morph_keys"), "{reply:?}");

    let channels = read_glb_clip_channels(&out, "Out");
    let wt = channels
        .iter()
        .find(|c| c.node_name == "Marker" && c.path == "weights")
        .unwrap();
    assert!((wt.times.last().unwrap() - 1.0).abs() < 1e-5);
    assert_eq!(wt.values.len(), 25 * 2);
    // Target 0: authored override 0.9 -> 0.5 -> 0.1
    assert!((wt.values[0] - 0.9).abs() < 1e-5);
    assert!((wt.values[12 * 2] - 0.5).abs() < 1e-5);
    assert!((wt.values[24 * 2] - 0.1).abs() < 1e-5);
    // Target 1: retimed source 0.2 -> 0.5 -> 0.8
    assert!((wt.values[1] - 0.2).abs() < 1e-5);
    assert!((wt.values[12 * 2 + 1] - 0.5).abs() < 1e-5);
    assert!((wt.values[24 * 2 + 1] - 0.8).abs() < 1e-5);
}

/// append_clips + loop_blend_frames must extend morph weight tracks to match output frames and blend
/// trailing weights smoothly toward frame 0.
#[test]
fn clip_edit_append_clips_and_loop_blend_morph_weights() {
    let dir = TempDir::new("w3b_issue63_append_loop");
    let src = dir.path().join("src.glb");
    let out = dir.path().join("out.glb");
    write_morph_pivot_glb(
        &src,
        false,
        &[
            (
                "Main",
                &[0.0, 1.0],
                &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0],
                &[0.0, 0.8],
            ),
            (
                "Tail",
                &[0.0, 0.5],
                &[1.0, 0.0, 0.0, 0.5, 0.0, 0.0],
                &[0.8, 0.4],
            ),
        ],
    );
    let job = r#"{"op":"clip-edit","model":"src.glb","source_clip":"Main","clip":"Out","output":"out.glb","fps":24,"append_clips":[{"clip":"Tail"}],"loop_blend_frames":6}"#;
    let reply = run(dir.path(), job, false);
    assert_eq!(reply.get("result").get("frames").as_f64(), 37.0);
    assert!(has_edit(&reply, "append_clips"), "{reply:?}");
    assert!(has_edit(&reply, "loop_blend"), "{reply:?}");
    assert!(!has_edit(&reply, "morph_keys"), "{reply:?}");

    let channels = read_glb_clip_channels(&out, "Out");
    let wt = channels
        .iter()
        .find(|c| c.node_name == "Marker" && c.path == "weights")
        .unwrap();
    assert!((wt.times.last().unwrap() - 1.5).abs() < 1e-5);
    assert_eq!(wt.values.len(), 37);
    assert!((wt.values[0] - 0.0).abs() < 1e-5);
    assert!((wt.values[24] - 0.8).abs() < 1e-5);
    assert!((wt.values[30] - 0.6).abs() < 1e-5);
    // At frame 33 (k=2, w=smoothstep(0.5)=0.5): raw tail weight is 0.5, blended halfway toward 0.0 -> 0.25.
    assert!((wt.values[33] - 0.25).abs() < 1e-4, "f33={}", wt.values[33]);
    // At final frame 36 (k=5, w=smoothstep(1.0)=1.0): blends completely to frame 0 (0.0).
    assert!((wt.values[36] - 0.0).abs() < 1e-5, "f36={}", wt.values[36]);
}
