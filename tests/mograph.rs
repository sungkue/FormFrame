mod common;

use common::{
    TempDir,
    json::{Val, parse_json},
    png::decode_stored_png_rgb,
    run_cli, run_cli_checked,
};
use std::{fs, path::Path};

fn dry(dir: &Path, job: &str) -> Result<Val, String> {
    let out = run_cli(
        &["submit", "--standalone", "--json", "--dry-run", "-"],
        Some(job),
        Some(dir),
    );
    let stdout = String::from_utf8(out.stdout).unwrap();
    if !out.status.success() {
        return Err(stdout + &String::from_utf8_lossy(&out.stderr));
    }
    let reply = parse_json(&stdout);
    Ok(reply.get("result").get("preview").get("ui").clone())
}

fn cell<'a>(table: &'a Val, id: &str, col: &str) -> &'a Val {
    let cols = table.get("cols").as_arr();
    let index = |name: &str| {
        cols.iter()
            .position(|v| v.as_str() == name)
            .unwrap_or_else(|| panic!("missing {name} in {cols:?}"))
    };
    let key = index("id");
    let row = table
        .get("rows")
        .as_arr()
        .iter()
        .find(|row| row.as_arr()[key].as_str() == id)
        .unwrap_or_else(|| panic!("missing {id} in {table:?}"));
    assert_eq!(cols.len(), row.as_arr().len());
    &row.as_arr()[index(col)]
}

#[test]
fn dry_run_measures_named_time_motion_and_camera_space_without_writing_frames() {
    let dir = TempDir::new("mograph_camera");
    let ui = dry(
        dir.path(),
        r#"{
        "op":"shot","renderer":"cpu","width":400,"height":200,"fps":20,
        "start_frame":0,"end_frame":39,"format":"png_seq","output":"frames",
        "marks":{"cue":1.2},
        "ui":{
            "report":["layout","sync","motion"],"report_at":["cue"],
            "camera":{"zoom":2,"pan":[0.1,0]},
            "layers":[
                {"name":"panel","shape":{"rect":{"w":0.2,"h":0.1}},
                 "t0":"cue-0.3s","t1":"cue+0.6s",
                 "offset":{"keys":[{"t":"cue-0.3s","v":[-0.2,0]},{"t":"cue+0.3s","v":[0.2,0]}]}},
                {"icon":"check","t0":"layer:panel:end","offset":[0.15,0]}
            ]
        }
    }"#,
    )
    .unwrap();
    assert!(!dir.path().join("frames").exists());
    let sync = ui.get("sync");
    let id = "ui.layers.0";
    assert_eq!(cell(sync, id, "mark").as_str(), "cue");
    assert_eq!(cell(sync, id, "mark_t").as_f64(), 1.2);
    assert_eq!(cell(sync, id, "t").as_f64(), 0.9);
    assert_eq!(cell(sync, id, "d_ms").as_f64(), -300.);
    assert_eq!(cell(sync, "ui.layers.1", "t").as_f64(), 1.8);
    let boxes = ui.get("layout").get("boxes");
    assert_eq!(cell(boxes, id, "t").as_f64(), 1.2);
    assert_eq!(
        ["x0", "y0", "x1", "y1"].map(|col| cell(boxes, id, col).as_f64()),
        [120., 80., 200., 120.]
    );
    let tracks = ui.get("motion").get("tracks");
    assert_eq!(cell(tracks, id, "range").as_f64(), 0.4);
    assert!(!ui.get("cols").as_arr().contains(&Val::Str("pass".into())));
}

#[test]
fn expanded_chart_labels_report_each_other_only_when_their_boxes_overlap() {
    let dir = TempDir::new("mograph_label_hits");
    let job = r#"{"op":"shot","renderer":"cpu","width":400,"height":200,"frame":0,"output":"labels.png",
        "ui":{"report":["expanded","layout","layout_runs"],"layers":[{"chart":{"kind":"bar",
        "values":[1,2],"labels":["MMMM","WWWW"],"w":0.2,"h":0.4,"label_size":0.06}}]}}"#;
    let ui = dry(dir.path(), job).unwrap();
    let spaced = dry(dir.path(), &job.replace("0.2,", "1.4,")).unwrap();
    let (a, b) = ("ui.layers.0.chart.2", "ui.layers.0.chart.4");
    for (id, other) in [(a, b), (b, a)] {
        let hits = cell(ui.get("expanded"), id, "hits");
        assert_eq!(hits.as_arr(), &[Val::Str(other.into())]);
        assert_eq!(cell(spaced.get("expanded"), id, "hits"), &Val::Null);
    }
    assert_eq!(cell(&ui, "ui.layers.0", "hits"), &Val::Null);
    assert!(
        ui.get("layout")
            .get("overlaps")
            .get("rows")
            .as_arr()
            .is_empty()
    );
    assert_eq!(ui.get("layout_runs").get("overlaps").get("n").as_f64(), 0.);
}

#[test]
fn expanded_scatter_ignores_markers_and_bounds_dense_label_hits() {
    let dir = TempDir::new("mograph_dense_labels");
    let zeros = ["0"; 128].join(",");
    let labels = [r#""M""#; 128].join(",");
    for text in [false, true] {
        let names = if text {
            format!(r#","labels":[{labels}]"#)
        } else {
            String::new()
        };
        let chart =
            format!(r#"{{"chart":{{"kind":"scatter","x":[{zeros}],"values":[{zeros}]{names}}}}}"#);
        let charts = vec![chart; 6].join(",");
        let job = format!(
            r#"{{"op":"shot","renderer":"cpu","width":400,"height":200,"frame":0,
            "output":"plot.png","ui":{{"report":["expanded"],"layers":[{charts}]}}}}"#
        );
        let ui = dry(dir.path(), &job).unwrap();
        let table = ui.get("expanded");
        if text {
            assert!(table.get("hits_truncated").as_bool());
            let hits = cell(table, "ui.layers.0.chart.1", "hits").as_arr();
            assert_eq!(hits.len(), 127);
            assert!(
                hits.iter()
                    .all(|id| id.as_str().starts_with("ui.layers.0.chart."))
            );
        } else {
            let rows = table.get("rows").as_arr();
            assert_eq!(rows.len(), 6 * 129);
            assert!(rows.iter().all(|r| r.as_arr()[11] == Val::Null));
            assert_eq!(table.get("hits_truncated"), &Val::Null);
        }
    }
}

#[test]
fn timing_edge_binds_a_visible_marker_to_a_waveform_in_one_shot() {
    let dir = TempDir::new("mograph_timing");
    let result = run_cli_checked(
        dir.path(),
        Some(1),
        r#"{
        "op":"shot","renderer":"cpu","width":400,"height":200,"fps":20,
        "frame":30,"output":"diagram.png",
        "ui":{
            "report":["sync","expanded","layout"],"report_at":[1.5],
            "layers":[
                {"shape":{"rect":{"w":2.1,"h":1.1}},"fill":[255,255,255]},
                {"name":"bus","t0":0.5,"timing":{"w":0.6,"h":0.3,"x_span_s":3,"draw_s":1.5,"signals":[
                    {"name":"CLK","clock":{"period_s":1}},
                    {"name":"D","bits":"01001","step_s":0.6},
                    {"name":"Q","of":["dff","D","CLK"]}
                ]}},
                {"name":"pulse","shape":{"ellipse":{"w":0.05,"h":0.05}},"fill":[235,48,36],
                 "at":"bus.edge2","t0":"layer:bus:edge2"},
                {"gate":{"kind":"and","inputs":["a","b"]},"name":"g","offset":[0.62,0]},
                {"shape":{"ellipse":{"w":0.023,"h":0.023}},"at":"g.pin.a","fill":[30,95,220]}
            ]
        }
    }"#,
    );
    let ui = result.get("result").get("ui");
    assert_eq!(cell(ui.get("sync"), "ui.layers.2", "mark_t").as_f64(), 1.);
    assert!(!ui.get("expanded").get("rows").as_arr().is_empty());
    let (w, _, px) = decode_stored_png_rgb(&dir.path().join("diagram.png"));
    assert_eq!(px[80 * w + 180], [235, 48, 36]);
}

#[test]
fn masks_mattes_blending_and_typed_components_match_at_one_and_four_threads() {
    let dir = TempDir::new("mograph_composite");
    let job = r##"{
        "op":"shot","renderer":"cpu","width":400,"height":200,"frame":0,"output":"out.png",
        "ui":{
            "style":{"tokens":{"color":{"base":"#141E28","red":[220,100,80]}}},
            "defs":{"spot":{"params":{"tint":"color"},"layers":[
                {"shape":{"rect":{"w":0.8,"h":0.6}},"fill":"$tint","mask":{"shape":{"ellipse":{"w":0.4,"h":0.4}}}}
            ]}},
            "layers":[
                {"shape":{"rect":{"w":2.1,"h":1.1}},"fill":"$base"},
                {"use":"spot","with":{"tint":"$red"}},
                {"shape":{"rect":{"w":0.1,"h":0.1}},"fill":[0,50,100],"blend":"add"},
                {"shape":{"ellipse":{"w":0.2,"h":0.2}},"name":"cut","offset":[0.5,0]},
                {"shape":{"rect":{"w":0.42,"h":0.42}},"offset":[0.5,0],
                 "matte":{"layer":"cut","mode":"alpha"},"fill":[40,230,160]},
                {"path":"M-0.9 -0.1 C-0.7 -0.45 -0.4 0.3 -0.3 0.1","stroke":{"color":[250,230,190],"w":0.026,"cap":"round"},"trim":0.8}
            ]
        }
    }"##;
    run_cli_checked(dir.path(), Some(1), job);
    run_cli_checked(dir.path(), Some(4), &job.replace("out.png", "parallel.png"));
    let file = dir.path().join("out.png");
    assert!(fs::read(&file).unwrap() == fs::read(dir.path().join("parallel.png")).unwrap());
    let (w, _, px) = decode_stored_png_rgb(&file);
    let at = |x: usize| px[100 * w + x];
    assert_eq!(at(200), [220, 150, 180]);
    assert_eq!(at(225), [220, 100, 80]);
    assert_eq!(at(255), [20, 30, 40]);
    assert_eq!(at(300), [40, 230, 160]);
    assert_eq!(at(330), [20, 30, 40]);
}

#[test]
fn word_alignment_disambiguates_occurrence_and_reports_the_signed_lead() {
    let dir = TempDir::new("mograph_words");
    fs::write(
        dir.path().join("words.json"),
        r#"[{"w":"한번","t0":0.2,"t1":0.5},{"w":"한번","t0":1.2,"t1":1.6}]"#,
    )
    .unwrap();
    let ui = dry(
        dir.path(),
        r#"{
        "op":"shot","renderer":"cpu","width":400,"height":200,"fps":20,
        "start_frame":0,"end_frame":39,"format":"png_seq","output":"word-frames",
        "ui":{"speech":{"words_file":"words.json","keywords":{"again":"한번#2"}},
              "report":["sync","read"],
              "layers":[{"text":"한번","t0":"again-0.1s","t1":"w2:end"}]}
    }"#,
    )
    .unwrap();
    let sync = ui.get("sync");
    assert_eq!(cell(sync, "ui.layers.0", "src").as_str(), "file");
    assert_eq!(cell(sync, "ui.layers.0", "mark_t").as_f64(), 1.2);
    assert_eq!(cell(sync, "ui.layers.0", "d_ms").as_f64(), -100.);
}

#[test]
fn invalid_layer_data_names_the_token_cycle_or_malformed_input() {
    let dir = TempDir::new("mograph_invalid");
    for (fields, pattern) in [
        (r#""layers":[{"text":"x","color":"$accnet"}]"#, "accnet"),
        (
            r#""defs":{"a":{"layers":[{"use":"b"}]},"b":{"layers":[{"use":"a"}]}},"layers":[{"use":"a"}]"#,
            "cycle",
        ),
        (
            r#""layers":[{"chart":{"values":[1,2],"labels":["A"]}}]"#,
            "labels",
        ),
        (r#""layers":[{"icon":"check","text":"x"}]"#, "ui.layers.0"),
        (
            r#""layers":[{"shape":{"rect":{"w":0.1,"h":0.1}},"scale":{"keys":[{"t":1,"v":1},{"t":1,"v":2}]}}]"#,
            "scale",
        ),
    ] {
        let job = format!(
            r#"{{"op":"shot","frame":0,"renderer":"cpu","output":"bad.png","ui":{{"report":["layout"],{fields}}}}}"#
        );
        let err = dry(dir.path(), &job).unwrap_err();
        assert!(err.contains(pattern), "{err}");
    }
}

#[test]
fn explainer_example_is_a_self_contained_measurable_shot() {
    let dir = TempDir::new("mograph_example");
    let ui = dry(
        dir.path(),
        include_str!("../examples/mograph-explainer.json"),
    )
    .unwrap();
    assert!(!dir.path().join("mograph-explainer.mp4").exists());
    for key in ["sync", "layout", "motion", "read"] {
        assert_ne!(*ui.get(key), Val::Null, "missing {key}");
    }
    assert_eq!(cell(&ui, "ui.layers.2", "name").as_str(), "booking");
    assert_eq!(cell(ui.get("sync"), "ui.layers.3", "mark").as_str(), "week");
}

#[test]
fn audio_reaction_uses_measured_energy_and_padding_ends_at_the_shot_boundary() {
    let dir = TempDir::new("mograph_audio");
    // Mono 16-bit PCM with an active first half and a silent second half.
    let mut wave = b"RIFF".to_vec();
    wave.extend(16036u32.to_le_bytes());
    wave.extend(b"WAVEfmt ");
    wave.extend(16u32.to_le_bytes());
    wave.extend(1u16.to_le_bytes());
    wave.extend(1u16.to_le_bytes());
    wave.extend(16000u32.to_le_bytes());
    wave.extend(32000u32.to_le_bytes());
    wave.extend(2u16.to_le_bytes());
    wave.extend(16u16.to_le_bytes());
    wave.extend(b"data");
    wave.extend(16000u32.to_le_bytes());
    for i in 0..8000 {
        let signal: i16 = if i >= 4000 {
            0
        } else if i % 2 == 0 {
            8192
        } else {
            -8192
        };
        wave.extend(signal.to_le_bytes());
    }
    fs::write(dir.path().join("signal.wav"), wave).unwrap();
    let reply = run_cli_checked(
        dir.path(),
        Some(2),
        r#"{
        "op":"shot","renderer":"cpu","width":160,"height":100,"fps":24,
        "start_frame":0,"end_frame":23,"audio":"signal.wav","output":"timed.mp4",
        "ui":{"speech":{"audio":"signal.wav"},"report":["layout","audio"],"report_at":[0.1,0.4],
              "layers":[{"shape":{"rect":{"w":0.4,"h":0.2}},"audio_react":{"prop":"scale","gain":2}}]}
    }"#,
    );
    let ui = reply.get("result").get("ui");
    let rows = ui.get("layout").get("boxes").get("rows").as_arr();
    let widths: Vec<f64> = rows
        .iter()
        .map(|r| r.as_arr()[4].as_f64() - r.as_arr()[2].as_f64())
        .collect();
    assert_eq!(widths, [60., 40.]);
    let probe = std::process::Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "stream=duration",
            "-of",
            "csv=p=0",
        ])
        .arg(dir.path().join("timed.mp4"))
        .output()
        .unwrap();
    assert!(probe.status.success());
    let durations: Vec<f64> = String::from_utf8(probe.stdout)
        .unwrap()
        .lines()
        .map(|x| x.parse().unwrap())
        .collect();
    assert_eq!(durations.len(), 2);
    assert!(
        durations.iter().all(|s| (s - 1.).abs() <= 0.001),
        "{durations:?}"
    );
}

#[test]
fn coverage_uses_rendered_masks_and_nearer_alpha() {
    let dir = TempDir::new("mg_exposure");
    let reply = run_cli_checked(
        dir.path(),
        Some(2),
        r##"{
        "op":"shot","renderer":"cpu","width":200,"height":100,"frame":0,"output":"ink.png",
        "ui":{"report":["exposure","palette","kinematics"],"measure":{"layers":["label"]},
              "layers":[
                 {"group":{"layers":[{"name":"label","shape":{"rect":{"w":0.8,"h":0.4}},"fill":"#ffffff"}]},
                    "opacity":0.5,"mask":{"shape":{"rect":{"w":0.6,"h":0.4}}}},
                 {"shape":{"rect":{"w":0.4,"h":0.4}},"offset":[0.2,0],"fill":"#ff0000"}
              ]}
    }"##,
    );
    let ui = reply.get("result").get("ui");
    let x = ui.get("exposure");
    let id = "ui.layers.0.group.layers.0";
    assert_eq!(cell(x, id, "alpha_px").as_f64(), 3200.);
    assert_eq!(cell(x, id, "visible_alpha_px").as_f64(), 600.);
    assert_eq!(cell(x, id, "visible_fraction").as_f64(), 0.1875);
    let blockers = cell(x, id, "blockers").as_arr();
    assert_eq!(blockers.len(), 1);
    assert_eq!(blockers[0].as_arr()[0].as_str(), "ui.layers.1");
    assert_eq!(blockers[0].as_arr()[2].as_f64(), 600.);
    assert_eq!(ui.get("palette").get("rows").as_arr().len(), 1);
}

#[test]
fn camera_projection_and_frame_differences_sample_adjacent_frames() {
    let dir = TempDir::new("mg_velocity");
    let ui=dry(dir.path(),r#"{
        "op":"shot","renderer":"cpu","width":200,"height":100,"fps":10,"start_frame":0,"end_frame":10,"output":"anim.mp4",
        "ui":{"report":["kinematics","effects"],"measure":{"layers":["p"],"frames":[3]},
            "camera":{"focal":1,"aperture":0.08,"focus":0},
            "layers":[{"name":"p","shape":{"ellipse":{"w":0.2,"h":0.2}},"z":1,
            "offset":{"keys":[{"t":0,"v":[0,0]},{"t":1,"v":[0.4,0]}]}}]}
    }"#).unwrap();
    let ks = ui.get("kinematics");
    let id = "ui.layers.0";
    for (field, x) in [
        ("origin_px", 106.),
        ("velocity_px_s", 20.),
        ("acceleration_px_s2", 0.),
        ("jerk_px_s3", 0.),
    ] {
        assert!(
            (cell(ks, id, field).as_arr()[0].as_f64() - x).abs() < 1e-8,
            "{field}"
        );
    }
    assert_eq!(cell(ui.get("effects"), id, "defocus_px").as_f64(), 4.);
    assert!(!dir.path().join("anim.mp4").exists());
}

#[test]
fn syllable_timing_source_and_measured_tracking_are_preserved() {
    let dir = TempDir::new("mg_syllables");
    fs::write(
        dir.path().join("voice.json"),
        r#"[{"w":"한글","t0":0.2,"t1":0.8}]"#,
    )
    .unwrap();
    let ui=dry(dir.path(),r#"{
        "op":"shot","renderer":"cpu","width":400,"height":200,"fps":20,"start_frame":0,"end_frame":20,"output":"timed.mp4",
        "ui":{"report":["sync","read"],"report_at":[0.5],
            "speech":{"syllables":true,"words_file":"voice.json"},
            "layers":[{"text":"글","t0":"s2","tracking":{"keys":[{"t":0,"v":0},{"t":1,"v":0.2}]}}]}
    }"#).unwrap();
    let sync = ui.get("sync");
    assert_eq!(cell(sync, "ui.layers.0", "mark_t").as_f64(), 0.5);
    assert_eq!(
        cell(sync, "ui.layers.0", "src").as_str(),
        "cluster_estimated"
    );
    assert_eq!(sync.get("syllables").get("rows").as_arr().len(), 2);
    assert_eq!(
        cell(ui.get("read").get("samples"), "ui.layers.0", "tracking_em").as_f64(),
        0.1
    );
}

#[test]
fn compare_template_shares_columns_across_shots_without_rendering() {
    let dir = TempDir::new("mg_compare");
    let template = run_cli(
        &["tool", "template", "mograph_compare", "--json"],
        None,
        Some(dir.path()),
    );
    assert!(template.status.success());
    let job = String::from_utf8(template.stdout).unwrap();
    let reply = run_cli(
        &["submit", "--standalone", "--dry-run", "--json", "-"],
        Some(&job),
        Some(dir.path()),
    );
    let stdout = String::from_utf8(reply.stdout).unwrap();
    assert!(reply.status.success(), "{stdout}");
    let parsed = parse_json(&stdout);
    let compare = parsed.get("result").get("mograph_compare");
    let rows = compare.get("kinematics").get("rows").as_arr();
    assert_eq!(rows.len(), 10);
    assert_eq!(rows[0].as_arr()[2].as_str(), "smooth");
    assert_eq!(rows[5].as_arr()[2].as_str(), "spring");
    assert_eq!(compare.get("tracks").get("rows").as_arr().len(), 2);
}

#[test]
fn studio_example_samples_named_layers_with_one_request() {
    let dir = TempDir::new("mg_studio");
    let ui = dry(dir.path(), include_str!("../examples/mograph-studio.json")).unwrap();
    assert_eq!(ui.get("kinematics").get("rows").as_arr().len(), 28);
    assert_eq!(ui.get("effects").get("rows").as_arr().len(), 28);
    assert!(!dir.path().join("mograph-studio.mp4").exists());
}

#[test]
fn temporal_and_masked_groups_keep_their_input_coverage() {
    let dir = TempDir::new("mg_group_coverage");
    let job = r##"{
        "op":"shot","renderer":"cpu","width":200,"height":100,"frame":10,"fps":10,"output":"groups.png",
        "ui":{"report":["exposure"],"measure":{"layers":["trail","boolean","deform"]},
        "layers":[
            {"name":"trail","group":{"layers":[
                {"shape":{"rect":{"w":0.1,"h":0.1}},"fill":"#ffffff",
                "offset":{"keys":[{"t":0,"v":[-0.5,0]},{"t":1,"v":[0.5,0]}]},
                "echo":{"count":1,"delay_s":0.5,"decay":1}}
            ]}},
            {"name":"boolean","offset":[-0.5,0],"group":{"combine":"intersect","layers":[
                {"name":"cut","shape":{"rect":{"w":0.3,"h":0.3}}},
                {"shape":{"rect":{"w":0.3,"h":0.3}},"matte":{"layer":"cut"}}
            ]}},
            {"name":"deform","shape":{"rect":{"w":0.12,"h":0.12}},
             "mask":{"shape":{"rect":{"w":0.12,"h":0.12}},"offset":[0.2,0]},
             "fx":{"mesh":{"offsets":[[[0.2,0],[0.2,0]],[[0.2,0],[0.2,0]]]}}}
        ]}
    }"##;
    let reply = run_cli_checked(dir.path(), Some(1), job);
    let exposure = reply.get("result").get("ui").get("exposure");
    for (id, expected) in [
        ("ui.layers.0", 200.),
        ("ui.layers.1", 900.),
        ("ui.layers.2", 144.),
    ] {
        assert_eq!(cell(exposure, id, "alpha_px").as_f64(), expected, "{id}");
    }
}

#[test]
fn repeating_ancestor_never_counts_as_still_text() {
    let dir = TempDir::new("mg_moving_text");
    let ui = dry(dir.path(),r#"{
      "op":"shot","width":400,"height":200,"fps":20,"start_frame":0,"end_frame":39,"output":"loop.mp4",
      "ui":{"report":["read"],"layers":[
        {"rotate":{"keys":[{"t":0,"v":0},{"t":0.4,"v":360}],"loop":"repeat"},
         "group":{"layers":[{"text":"계속","offset":[0.2,0]}]}}
      ]}
    }"#).unwrap();
    assert_eq!(
        cell(ui.get("read"), "ui.layers.0.group.layers.0", "still_s").as_f64(),
        0.
    );
}
