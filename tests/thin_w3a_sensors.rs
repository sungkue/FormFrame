//! `frames_report`: rows chosen before rendering, column tables of screen numbers, spans over the whole shot, and the
//! contact sheet beside the output. Geometry is checked against a 1 m box 5 m in front of a 60 deg camera.
mod common;
use common::{
    TempDir,
    glb::{PbrMat, SceneGlbBuilder},
    json::{Val, parse_json},
    png::decode_stored_png_rgb,
    run_cli, run_cli_parsed,
};
use std::{fs, path::Path};

/// A 1 m box centred on the origin.
fn write_box(dir: &Path, name: &str, size: [f32; 3]) {
    let mut b = SceneGlbBuilder::new();
    b.add_box(
        [0.0, 0.0, 0.0],
        size,
        &PbrMat::new("body", [0.7, 0.7, 0.7], 0.0, 0.5),
    );
    fs::write(dir.join(name), b.build()).unwrap();
}

/// `box` at the origin and `far` 1000 m to the side.
const ACTORS: &str = r#""actors":[{"model":"box.glb","label":"box"},
    {"model":"box.glb","label":"far","offset":[1000,0,0]}]"#;

/// A 160x90 cpu shot of `actors`, seen from 5 m on +Z with a 60 deg vfov: (raw reply, parsed reply).
fn shot_of(dir: &Path, actors: &str, frames: &str, extra: &str) -> (String, Val) {
    write_box(dir, "box.glb", [1.0; 3]);
    run_cli_parsed(
        dir,
        Some(2),
        &format!(
            r#"{{"op":"shot","renderer":"cpu","width":160,"height":90,"fps":24,{frames},"floor":false,
            "passes":["rgb"],"camera":{{"pos":[0,0,5],"target":[0,0,0],"fov_deg":60}},{actors}{extra}}}"#
        ),
    )
}

fn shot(dir: &Path, frames: &str, extra: &str) -> Val {
    shot_of(dir, ACTORS, frames, extra).1
}

/// Bytes of the `frames_report` value in the raw reply (labels hold no brackets).
fn report_bytes(reply: &str) -> usize {
    let key = "\"frames_report\":";
    let body = &reply[reply.find(key).expect("frames_report in the reply") + key.len()..];
    let mut depth = 0;
    for (i, c) in body.char_indices() {
        match c {
            '{' | '[' => depth += 1,
            '}' | ']' => {
                depth -= 1;
                if depth == 0 {
                    return i + 1;
                }
            }
            _ => {}
        }
    }
    panic!("unterminated frames_report: {reply}")
}

fn nums(v: &Val) -> Vec<f64> {
    v.as_arr().iter().map(Val::as_f64).collect()
}

fn strs(v: &Val) -> Vec<&str> {
    v.as_arr().iter().map(Val::as_str).collect()
}

#[test]
fn png_seq_reports_even_rows_trimmed_columns_spans_and_a_sheet() {
    let dir = TempDir::new("w3a_sensors_seq");
    let (reply, r) = shot_of(
        dir.path(),
        ACTORS,
        r#""start_frame":0,"end_frame":15,"format":"png_seq","output":"frames""#,
        "",
    );
    let fr = r.get("result").get("frames_report");
    // the trimmed default for 2 actors stays near the planned ~1.3 KB with head_in, h_frac, fg_cover
    assert!(
        report_bytes(&reply) <= 1600,
        "{} B: {reply}",
        report_bytes(&reply)
    );
    // 7 rows over 15 frames: k * 15 / 6 rounded half away from zero
    assert_eq!(nums(fr.get("f")), [0., 3., 5., 8., 10., 13., 15.], "{fr:?}");
    assert_eq!(fr.get("src").as_str(), "eeeeeee");
    assert_eq!(
        strs(fr.get("actors").get("cols")),
        // no head_in: the boxes have no head
        [
            "x0", "y0", "x1", "y1", "cov", "vis", "face", "h_frac", "fg_cover"
        ]
    );
    assert_eq!(
        strs(fr.get("frame").get("cols")),
        ["mean", "black", "white", "hf"]
    );
    assert_eq!(fr.get("cam"), &Val::Null, "cam is a full column");
    // focal 45 / tan 30 deg = 77.94 px; the near face (4.5 m) half-size 0.5 / 4.5 * 77.94 = 8.66 px
    let rows = fr.get("actors").get("box").as_arr();
    assert_eq!(rows.len(), 7);
    for row in rows {
        let row = nums(row);
        assert_eq!(row[..4], [0.45, 0.4, 0.55, 0.6], "{row:?}");
        // an 17.3 px square of 160 x 90
        assert!((0.012..0.03).contains(&row[4]), "cov {row:?}");
        assert!(row[5] >= 0.9, "every corner is drawn: {row:?}");
        assert_eq!(row[6], 0.0, "the camera is on the actor's +Z front");
        assert_eq!(row[7], 0.19, "h_frac: the near face, 17.3 px of 90");
        assert_eq!(row[8], 0.0, "fg_cover: `far` is no nearer than the box");
    }
    for row in fr.get("frame").get("rows").as_arr() {
        let row = nums(row);
        assert!(row.iter().all(|x| x.is_finite() && *x >= 0.0), "{row:?}");
    }
    // `far` is in front of the eye but never inside the frame
    assert_eq!(
        fr.get("span").get("far").get("off"),
        &parse_json("[[0,15]]")
    );
    // with no sample inside the frame it has no row
    assert!(
        fr.get("actors")
            .get("far")
            .as_arr()
            .iter()
            .all(|r| *r == Val::Null)
    );
    // world space on every row, `far` too: the eye 5 m out on +Z looking toward -Z (yaw 180, level)
    let world = fr.get("world");
    let cam = world.get("cam").get("rows").as_arr()[0].as_arr();
    assert_eq!(nums(&cam[0]), [0., 0., 5.]);
    assert_eq!((cam[1].as_f64().abs(), cam[2].as_f64()), (180., 0.));
    for (label, x) in [("box", 0.), ("far", 1000.)] {
        let row = world.get("actors").get(label).as_arr()[6].as_arr();
        assert_eq!(nums(&row[0]), [x, 0., 0.], "{label} pos_m");
        assert_eq!(row[1].as_f64(), 0., "{label} faces +Z");
    }
    // 7 cells of 160 x 90 in 3 columns
    let sheet = r.get("result").get("sheet").as_str().replace('\\', "/");
    assert!(sheet.ends_with("frames.sheet.png"), "{sheet}");
    let (w, h, _) = decode_stored_png_rgb(&dir.path().join("frames.sheet.png"));
    assert_eq!((w, h), (480, 270));
}

#[test]
fn an_existing_sheet_is_kept_and_named() {
    let dir = TempDir::new("w3a_sensors_exists");
    let old = dir.path().join("frames.sheet.png");
    fs::write(&old, b"keep").unwrap();
    let r = shot(
        dir.path(),
        r#""start_frame":0,"end_frame":7,"format":"png_seq","output":"frames""#,
        "",
    );
    let res = r.get("result");
    assert_eq!(
        res.get("frames_report").get("sheet_skip").as_str(),
        "exists"
    );
    assert_eq!(res.get("sheet"), &Val::Null);
    assert_eq!(fs::read(&old).unwrap(), b"keep");
}

#[test]
fn a_still_has_one_row_points_and_no_sheet_and_the_switch_changes_no_pixel() {
    let dir = TempDir::new("w3a_sensors_still");
    let r = shot(
        dir.path(),
        r#""frame":0,"output":"a.png""#,
        r#","frames_report":{"points":[{"id":"aim","pos":[0,0,0]},{"id":"back","pos":[0,0,9]}]}"#,
    );
    let res = r.get("result");
    let fr = res.get("frames_report");
    assert_eq!(nums(fr.get("f")), [0.]);
    assert_eq!(res.get("sheet"), &Val::Null);
    assert_eq!(
        nums(&fr.get("points").get("aim").as_arr()[0]),
        [0.5, 0.5, 5.]
    );
    assert_eq!(
        fr.get("points").get("back").as_arr()[0],
        Val::Null,
        "behind the eye"
    );
    let off = shot(
        dir.path(),
        r#""frame":0,"output":"b.png""#,
        r#","frames_report":false"#,
    );
    assert_eq!(off.get("result").get("frames_report"), &Val::Null);
    assert_eq!(
        fs::read(dir.path().join("a.png")).unwrap(),
        fs::read(dir.path().join("b.png")).unwrap()
    );
}

#[test]
fn an_actor_behind_a_wall_reports_its_occluder() {
    let dir = TempDir::new("w3a_sensors_occ");
    // 3 x 3 m at 2.5 m from the eye covers the whole frame height and the middle of its width
    write_box(dir.path(), "wall.glb", [3.0, 3.0, 0.2]);
    let (_, r) = shot_of(
        dir.path(),
        r#""actors":[{"model":"box.glb","label":"box"},{"model":"wall.glb","label":"wall","offset":[0,0,2.5]}]"#,
        r#""frame":0,"output":"a.png""#,
        r#","frames_report":{"subject":"box","actors":["wall"]}"#,
    );
    let fr = r.get("result").get("frames_report");
    let row = nums(&fr.get("actors").get("box").as_arr()[0]);
    // default columns x0, y0, x1, y1, cov, vis, face
    assert_eq!(row[4..6], [0.0, 0.0], "cov, vis {fr:?}");
    assert_eq!(fr.get("occ"), &parse_json(r#"[[0,"box","wall",1]]"#));
}

#[test]
fn a_dry_run_reports_the_geometric_columns() {
    let dir = TempDir::new("w3a_sensors_dry");
    let r = shot(
        dir.path(),
        r#""start_frame":0,"end_frame":15,"format":"png_seq","output":"frames","dry_run":true"#,
        r#","frames_report":{}"#,
    );
    let fr = r.get("result").get("preview").get("frames_report");
    assert_eq!(
        strs(fr.get("actors").get("cols")),
        [
            "x0", "y0", "x1", "y1", "on", "dist", "face", "mv", "h_frac", "fg_cover"
        ],
        "{fr:?}"
    );
    assert_eq!(fr.get("frame"), &Val::Null);
    // dist: eye 5 m from the box centre (mv of the first row is null)
    assert_eq!(
        fr.get("actors").get("box").as_arr()[0].as_arr()[5].as_f64(),
        5.0
    );
    assert!(!dir.path().join("frames.sheet.png").exists());
}

#[test]
fn a_row_outside_the_shot_is_refused() {
    let dir = TempDir::new("w3a_sensors_refused");
    write_box(dir.path(), "box.glb", [1.0; 3]);
    let out = run_cli(
        &["submit", "--standalone", "--json", "-"],
        Some(
            r#"{"op":"shot","renderer":"cpu","width":32,"height":18,"frame":0,"floor":false,"passes":["rgb"],
            "output":"a.png","model":"box.glb","frames_report":{"frames":[3]}}"#,
        ),
        Some(dir.path()),
    );
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(!out.status.success(), "{text}");
    assert!(
        text.contains("frames_report.frames[0]: 3 is outside the shot frames 0..=0"),
        "{text}"
    );
    assert!(!dir.path().join("a.png").exists());
}

/// The described text of `field` (dots walk nested properties) in a `$defs` entry.
fn described(def: &str, field: &[&str]) -> String {
    let mut at = &formframe::discovery::schema()["$defs"][def]["properties"]["frames_report"];
    for k in field {
        // the object form of the boolean-or-object field
        at = &at["oneOf"].items().unwrap()[1]["properties"][*k];
    }
    at["description"].s().unwrap().to_owned()
}

/// An actor in view, one 5 m in front of the eye plane but beside the frame, one cut by the right edge, one
/// hidden, a point past the edge and an emitter whose sprites cross it.
const EDGE_SCENE: &str = r#""actors":[{"model":"box.glb","label":"box"},
    {"model":"box.glb","label":"side","offset":[12,0,0]},
    {"model":"box.glb","label":"edge","offset":[4.9,0,0]},
    {"model":"box.glb","label":"gone","offset":[-2,0,0],
     "material_keys":[{"match":"body","frame":0,"visible":false}]}],
    "vfx_particles":[{"kind":"sparks","t0":0,"count":20,"life_s":1,"pos":[4.9,0,0],"size":[0.4,0.6]}]"#;

/// The columns of `table` by name.
fn cols(table: &Val) -> Vec<&str> {
    strs(table.get("cols"))
}

#[test]
fn the_schema_text_states_what_the_report_returns() {
    let dir = TempDir::new("w3a_sensors_text");
    let report = |output: &str, extra: &str| {
        let frames =
            format!(r#""start_frame":0,"end_frame":6,"format":"png_seq","output":"{output}""#);
        let (_, r) = shot_of(dir.path(), EDGE_SCENE, &frames, extra);
        r.get("result").clone()
    };
    let points = r#""points":[{"id":"past","pos":[5.4,0,0]}]"#;
    let base = report(
        "base",
        &format!(r#","frames_report":{{"sheet":false,{points}}}"#),
    );
    let full = report(
        "full",
        &format!(r#","frames_report":{{"sheet":false,"full":true,{points}}}"#),
    );
    let (base, full) = (base.get("frames_report"), full.get("frames_report"));
    let (request, reply) = (described("op_shot", &[]), described("result_shot", &[]));

    // a row is null when no sample is in the frame, in front of the eye or not
    let actors = base.get("actors");
    assert!(actors.get("side").as_arr().iter().all(|r| *r == Val::Null));
    assert!(reply.contains("null if none in frame"), "{reply}");
    assert!(!reply.contains("behind eye"), "{reply}");

    // actor boxes stop at the frame edge; points and emitter boxes do not
    assert_eq!(nums(&actors.get("edge").as_arr()[0])[2], 1.0);
    let past = nums(&base.get("points").get("past").as_arr()[0]);
    assert!(past[0] > 1.0, "{past:?}");
    let emitters = full.get("emitters");
    let peak_box = cols(emitters).iter().position(|c| *c == "peak_box");
    let row = emitters.get("rows").as_arr()[0].as_arr();
    assert!(nums(&row[peak_box.unwrap()])[2] > 1.0, "{row:?}");
    assert!(
        request
            .contains("actor boxes are clipped to the frame, points and emitter peak_box are not"),
        "{request}"
    );
    let text = described("op_shot", &["points"]);
    assert!(text.contains("unclipped"), "{text}");

    // seven report rows, one emitter: one row, named by its request path
    assert_eq!(base.get("f").as_arr().len(), 7);
    let table = base.get("emitters");
    assert_eq!(table.get("rows").as_arr().len(), 1, "{table:?}");
    assert_eq!(cols(table)[0], "path");
    let text = described("op_shot", &["emitters"]);
    assert!(
        text.contains("one summary row per emitter") && text.contains("path = "),
        "{text}"
    );

    // the text of `full` names exactly the columns it adds
    let text = described("op_shot", &["full"]);
    let said: Vec<&str> = text
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .collect();
    let mut added = vec!["cam"];
    for table in ["frame", "actors", "emitters"] {
        let short = cols(base.get(table));
        added.extend(cols(full.get(table)).iter().filter(|c| !short.contains(c)));
        for c in short {
            assert!(!said.contains(&c), "{c} is there without full: {text}");
        }
    }
    for c in &added {
        assert!(said.contains(c), "{c} missing in: {text}");
    }
    assert_eq!(base.get("cam"), &Val::Null);
    assert_ne!(full.get("cam"), &Val::Null);
    for gone in ["x0", "y0", "x1", "y1", "lum"] {
        assert!(!said.contains(&gone), "{gone}: {text}");
    }

    // nothing opaque drawn at an actor's samples: vis 0 and no occluder row
    let vis = cols(actors).iter().position(|c| *c == "vis").unwrap();
    assert_eq!(nums(&actors.get("gone").as_arr()[0])[vis], 0.0);
    assert_eq!(base.get("occ"), &Val::Null, "{:?}", base.get("occ"));
    assert!(reply.contains("occluder(label/env/other)"), "{reply}");
}

#[test]
fn a_dry_run_reports_only_when_the_request_asks() {
    let dir = TempDir::new("w3a_sensors_dry_ask");
    let preview = |extra: &str| {
        let frames = r#""frame":0,"output":"a.png","dry_run":true"#;
        let r = shot(dir.path(), frames, extra);
        r.get("result").get("preview").get("frames_report").clone()
    };
    assert_eq!(preview(""), Val::Null);
    assert_eq!(preview(r#","frames_report":false"#), Val::Null);
    assert_ne!(preview(r#","frames_report":true"#), Val::Null);
    assert_ne!(preview(r#","frames_report":{}"#), Val::Null);
    let text = described("op_shot", &[]);
    assert!(
        text.contains("result.preview.frames_report only when this field is true or an object"),
        "{text}"
    );

    // a batch asks for its shot steps, dry or not
    let step = |extra: &str, dry: bool| {
        let r = run_cli_parsed(
            dir.path(),
            Some(2),
            &format!(
                r#"{{"op":"batch","root_dir":"out","dry_run":{dry},"actions":[{{"name":"a","version":"v1","steps":[
                {{"id":"s","op":"shot","model":"box.glb","renderer":"cpu","width":96,"height":54,"fps":24,
                "start_frame":0,"end_frame":9,"passes":["rgb"],
                "camera":{{"pos":[0,0,5],"target":[0,0,0]}}{extra}}}]}}]}}"#
            ),
        )
        .1;
        let action = r.get("result").get("actions").as_arr()[0].clone();
        action.get("steps").as_arr()[0].get("frames_report").clone()
    };
    assert_eq!(step("", true).get("f").as_arr().len(), 3);
    assert_eq!(step(r#","frames_report":false"#, true), Val::Null);
    assert_eq!(step("", false).get("f").as_arr().len(), 3);
    assert!(
        text.contains(
            "A batch shot step without this field reports 3 rows as result.actions[].steps[].frames_report, also in a dry run"
        ),
        "{text}"
    );
}

#[test]
fn the_guide_names_the_columns_a_default_render_leaves_out() {
    let dir = TempDir::new("w3a_sensors_guide");
    let of = |output: &str, extra: &str| {
        let r = shot(
            dir.path(),
            &format!(r#""frame":0,"output":"{output}""#),
            extra,
        );
        let r = r.get("result");
        let r = match r.get("frames_report") {
            Val::Null => r.get("preview").get("frames_report").clone(),
            r => r.clone(),
        };
        let names = cols(r.get("actors")).into_iter().map(str::to_owned);
        names.collect::<Vec<_>>()
    };
    let dry = of("a.png", r#","dry_run":true,"frames_report":true"#);
    let short = of("b.png", "");
    let full = of("c.png", r#","frames_report":{"full":true}"#);
    let left_out: Vec<&String> = dry.iter().filter(|c| !short.contains(c)).collect();
    assert_eq!(left_out, ["on", "dist", "mv"]);
    assert!(dry.iter().all(|c| full.contains(c)), "{full:?}");

    let guide = include_str!("../docs/GUIDE.md");
    let (_, topic) = guide.split_once("## Measure before you render").unwrap();
    let (topic, _) = topic.split_once("\n## ").unwrap();
    // every column has its explanation, and the sentence on `full` lists the ones it brings back
    let head = "head_in".to_owned(); // these boxes have no head
    for c in full.iter().chain([&head]) {
        assert!(topic.contains(&format!("`{c}`")), "{c} is not explained");
    }
    let after = topic.split_once("\nAfter a render").unwrap().1;
    let after = after.split_once('\n').unwrap().0;
    let (back, pixels) = after.split_once("CPU renderer").expect(after);
    assert!(back.contains(r#""frames_report":{"full":true}"#), "{after}");
    for c in left_out {
        assert!(back.contains(&format!("`{c}`")), "{c}: {after}");
    }
    for c in ["cov", "vis"] {
        assert!(!dry.iter().any(|d| d == c));
        assert!(pixels.contains(&format!("`{c}`")), "{c}: {after}");
    }
}
