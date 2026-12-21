//! `shot.ui`: texts, subtitles and cards are laid out inside the safe area, drawn only inside the boxes
//! `result.ui` reports, and measured (lines, overflow, contrast, reading rate, missing glyphs).
mod common;

use common::{
    TempDir,
    glb::{PbrMat, SceneGlbBuilder},
    json::{Val, parse_json},
    json_quote,
    png::decode_stored_png_rgb,
    run_cli,
};
use std::{fs, path::Path};

/// The whole response, or the error text.
fn submit(dir: &Path, job: &str) -> Result<Val, String> {
    let out = run_cli(
        &["submit", "--standalone", "--json", "-"],
        Some(job),
        Some(dir),
    );
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    if out.status.success() {
        Ok(parse_json(&stdout))
    } else {
        Err(stdout + &String::from_utf8_lossy(&out.stderr))
    }
}

/// Frame 0 of a 640x360 CPU shot of a small box in the middle on a flat `bg` background; `ui` is the
/// `ui` value or empty for none.
fn shot(dir: &Path, name: &str, bg: u8, ui: &str) -> Result<Val, String> {
    let mut glb = SceneGlbBuilder::new();
    glb.add_box(
        [0.0, 0.0, 0.0],
        [0.4, 0.4, 0.4],
        &PbrMat::new("m", [0.5, 0.5, 0.5], 0.0, 0.6),
    );
    fs::write(dir.join("box.glb"), glb.build()).unwrap();
    let ui = if ui.is_empty() {
        String::new()
    } else {
        format!(r#","ui":{ui}"#)
    };
    submit(
        dir,
        &format!(
            r#"{{"op":"shot","renderer":"cpu","frame":0,"width":640,"height":360,
            "actors":[{{"model":"box.glb","offset":[0,0,-5]}}],"background":[{bg},{bg},{bg}],
            "camera":{{"pos":[0,0,0],"target":[0,0,-1],"fov_deg":40}}{ui},"output":"{name}.png"}}"#
        ),
    )
}

/// The `result.ui` row with id `id`, as column name -> value.
fn row<'a>(reply: &'a Val, id: &str) -> Vec<(&'a str, &'a Val)> {
    let ui = reply.get("result").get("ui");
    let cols: Vec<&str> = ui.get("cols").as_arr().iter().map(Val::as_str).collect();
    let r = ui
        .get("rows")
        .as_arr()
        .iter()
        .find(|r| r.as_arr()[0].as_str() == id)
        .unwrap_or_else(|| panic!("no result.ui row {id}"));
    cols.into_iter().zip(r.as_arr()).collect()
}
fn cell<'a>(r: &[(&str, &'a Val)], col: &str) -> &'a Val {
    r.iter().find(|c| c.0 == col).unwrap().1
}
fn quad(v: &Val) -> [f64; 4] {
    let a = v.as_arr();
    [a[0].as_f64(), a[1].as_f64(), a[2].as_f64(), a[3].as_f64()]
}
const SAFE: [f64; 4] = [32., 18., 608., 342.];
fn inside(b: [f64; 4], r: [f64; 4]) -> bool {
    b[0] >= r[0] && b[1] >= r[1] && b[2] <= r[2] && b[3] <= r[3]
}

#[test]
fn a_long_korean_subtitle_wraps_inside_the_safe_area() {
    let tmp = TempDir::new("thin_w3t_ui_wrap");
    let reply = shot(
        tmp.path(),
        "a",
        40,
        r#"{"subtitles":{"size":0.08,"fade_in_s":0,"lines":[{"t0":0,"t1":3,
          "text":"왜 여기까지 들어왔느냐! 여긴 네가 감당할 곳이 아니다, 어서 돌아가라!"}]}}"#,
    )
    .unwrap();
    let r = row(&reply, "ui.subtitles.lines.0");
    assert!(cell(&r, "lines").as_arr().len() >= 2);
    assert_eq!(*cell(&r, "over"), Val::Null);
    assert_eq!(*cell(&r, "clip"), Val::Null);
    let b = quad(cell(&r, "box"));
    assert!(inside(b, SAFE), "{b:?}");
    // no line ends before a closing mark or starts with one
    for l in cell(&r, "lines").as_arr() {
        assert!(!l.as_str().starts_with(['!', ',']), "{}", l.as_str());
    }
}

#[test]
fn two_buttons_sit_side_by_side_centred_in_the_safe_area() {
    let tmp = TempDir::new("thin_w3t_ui_card");
    let reply = shot(
        tmp.path(),
        "a",
        40,
        r#"{"cards":[{"fade_in_s":0,"gap":0.04,"col":[
            {"text":"체험판을 플레이해 주셔서 감사합니다","size":0.06},
            {"gap":0.04,"row":[
              {"pad":[0.035,0.016],"bg":[36,36,44],"radius":0.012,"row":[{"text":"다시 하기"}]},
              {"pad":[0.035,0.016],"bg":[120,120,130],"radius":0.012,"row":[{"text":"찜하기"}]}]}]}]}"#,
    )
    .unwrap();
    let a = quad(cell(&row(&reply, "ui.cards.0.col.1.row.0"), "box"));
    let b = quad(cell(&row(&reply, "ui.cards.0.col.1.row.1"), "box"));
    assert!(a[2] <= b[0], "{a:?} {b:?}");
    assert_eq!(a[1], b[1]);
    assert!(((a[0] + b[2]) / 2. - 320.).abs() <= 2., "{a:?} {b:?}");
    assert!(inside(a, SAFE) && inside(b, SAFE));
    assert_eq!(
        *cell(&row(&reply, "ui.cards.0.col.1.row.0"), "hits"),
        Val::Null
    );
}

#[test]
fn ui_draws_only_inside_its_reported_boxes() {
    let tmp = TempDir::new("thin_w3t_ui_boxes");
    let plain = shot(tmp.path(), "plain", 40, "").unwrap();
    assert_eq!(*plain.get("result").get("ui"), Val::Null);
    let reply = shot(
        tmp.path(),
        "ui",
        40,
        r#"{"style":{"fade_in_s":0,"box":true,"shadow":true},
           "texts":[{"text":"Thanks for playing","at":[0,0]},{"text":"오른쪽 아래","at":[1,1]}]}"#,
    )
    .unwrap();
    let boxes = ["ui.texts.0", "ui.texts.1"].map(|id| quad(cell(&row(&reply, id), "box")));
    let (w, _, before) = decode_stored_png_rgb(&tmp.path().join("plain.png"));
    let (_, _, after) = decode_stored_png_rgb(&tmp.path().join("ui.png"));
    let mut changed = 0;
    for (i, (p, q)) in before.iter().zip(&after).enumerate() {
        let (x, y) = ((i % w) as f64, (i / w) as f64);
        let boxed = boxes
            .iter()
            .any(|b| x >= b[0] && x < b[2] && y >= b[1] && y < b[3]);
        if p != q {
            assert!(
                boxed,
                "pixel {x},{y} changed outside every ui box {boxes:?}"
            );
            changed += 1;
        }
    }
    assert!(changed > 1000, "{changed}");
}

#[test]
fn contrast_is_measured_against_the_pixels_under_the_fill() {
    let tmp = TempDir::new("thin_w3t_ui_contrast");
    let text = |outline: bool| {
        format!(
            r#"{{"texts":[{{"text":"HELLO","size":0.1,"at":[0.5,0],"fade_in_s":0,"outline":{outline}}}]}}"#
        )
    };
    let white = shot(tmp.path(), "w", 255, &text(false)).unwrap();
    let r = row(&white, "ui.texts.0");
    assert!(
        cell(&r, "contrast").as_f64() < 1.5,
        "{:?}",
        cell(&r, "contrast")
    );
    let outlined = shot(tmp.path(), "o", 255, &text(true)).unwrap();
    let r = row(&outlined, "ui.texts.0");
    assert!(
        cell(&r, "contrast").as_f64() > 10.,
        "{:?}",
        cell(&r, "contrast")
    );
    assert!(
        cell(&r, "bg_contrast").as_f64() < 1.5,
        "{:?}",
        cell(&r, "bg_contrast")
    );
    let black = shot(tmp.path(), "b", 0, &text(false)).unwrap();
    assert!(cell(&row(&black, "ui.texts.0"), "contrast").as_f64() > 15.);
}

#[test]
fn reading_rate_and_the_srt_sidecar() {
    let tmp = TempDir::new("thin_w3t_ui_srt");
    let srt = tmp.path().join("lines.srt");
    let ui = format!(
        r#"{{"subtitles":{{"srt_out":{},"speakers":{{"f":{{"label":"아버지"}}}},"lines":[
            {{"speaker":"f","t0":0,"t1":2,"text":"가나다라마바사아자차카타파하가나다라마바"}},
            {{"t0":2.5,"t1":3.5,"text":"abc def"}}]}}}}"#,
        json_quote(srt.to_str().unwrap())
    );
    let reply = shot(tmp.path(), "a", 40, &ui).unwrap();
    // "아버지: " + 20 Hangul = 24 non-space clusters in 2 s
    assert_eq!(
        cell(&row(&reply, "ui.subtitles.lines.0"), "cps").as_f64(),
        12.
    );
    assert_eq!(
        fs::read_to_string(&srt).unwrap(),
        "1\n00:00:00,000 --> 00:00:02,000\n아버지: 가나다라마바사아자차카타파하가나다라마바\n\n\
         2\n00:00:02,500 --> 00:00:03,500\nabc def\n\n"
    );
}

#[test]
fn thresholds_add_a_pass_column() {
    let tmp = TempDir::new("thin_w3t_ui_pass");
    let reply = shot(
        tmp.path(),
        "a",
        40,
        r#"{"thresholds":{"cps_max":5},"subtitles":{"lines":[{"t0":0,"t1":1,"text":"abcdefghij"}]}}"#,
    )
    .unwrap();
    assert_eq!(
        *cell(&row(&reply, "ui.subtitles.lines.0"), "pass"),
        Val::Bool(false)
    );
    let none = shot(tmp.path(), "b", 40, r#"{"texts":[{"text":"x"}]}"#).unwrap();
    assert!(row(&none, "ui.texts.0").iter().all(|c| c.0 != "pass"));
}

#[test]
fn a_char_the_face_lacks_is_reported() {
    let tmp = TempDir::new("thin_w3t_ui_missing");
    // Linux searches every installed face, and DejaVu Sans has the emoji: use a private-use
    // code point that no font maps.
    let lacked = if cfg!(target_os = "linux") {
        '\u{10FFFD}'
    } else {
        '\u{1F600}'
    };
    let reply = shot(
        tmp.path(),
        "a",
        40,
        &format!(r#"{{"texts":[{{"text":"A{lacked}"}}]}}"#),
    )
    .unwrap();
    if reply.get("result").get("ui").get("backend").as_str() == "boxes" {
        return;
    }
    assert_eq!(
        cell(&row(&reply, "ui.texts.0"), "missing").as_str(),
        lacked.to_string()
    );
    let adjusted = reply.get("adjusted").as_arr_or_empty();
    assert!(
        adjusted
            .iter()
            .any(|r| r.get("field").as_str() == "ui.texts.0.text"
                && r.get("why").as_str() == "glyph_missing")
    );
}

#[test]
fn a_size_that_does_not_fit_is_shrunk_and_reported() {
    let tmp = TempDir::new("thin_w3t_ui_shrink");
    let long = "가나다라마바사아자차카타파하 ".repeat(6);
    let reply = shot(
        tmp.path(),
        "a",
        40,
        &format!(r#"{{"texts":[{{"text":"{long}","size":0.3}}]}}"#),
    )
    .unwrap();
    let r = row(&reply, "ui.texts.0");
    assert_eq!(*cell(&r, "over"), Val::Null);
    assert!(cell(&r, "px").as_f64() < 0.3 * 360.);
    let adjusted = reply.get("adjusted").as_arr_or_empty();
    assert!(
        adjusted
            .iter()
            .any(|r| r.get("field").as_str() == "ui.texts.0.size"
                && r.get("why").as_str() == "shrunk_to_fit")
    );
}

#[test]
fn refusals_name_the_field() {
    let tmp = TempDir::new("thin_w3t_ui_errors");
    let e = shot(
        tmp.path(),
        "a",
        40,
        r#"{"style":{"font":"C:/Windows/Fonts/malgun.ttf"},"texts":[{"text":"a"}]}"#,
    )
    .unwrap_err();
    assert!(
        e.contains("ui.style.font: font files need the built-in rasteriser (not in this build); give a family name"),
        "{e}"
    );
    let e = shot(
        tmp.path(),
        "b",
        40,
        r#"{"cards":[{"col":[{"text":"a","row":[]}]}]}"#,
    )
    .unwrap_err();
    assert!(
        e.contains(
            "ui.cards.0.col.0: a node takes exactly one of text, row, col, space; got text, row"
        ),
        "{e}"
    );
}
