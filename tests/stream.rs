mod common;
use common::{TempDir, run_cli};
use formframe::{J, parse, st};

#[test]
fn inspect_fields_are_stable_after_loading_a_large_model() {
    let dir = TempDir::new("stream_inspect");
    common::fixtures::build_action_gltf(dir.path(), "demo", [1.; 4], 1.);
    let path = dir.path().join("demo.gltf");
    let mut data = std::fs::read(&path).unwrap();
    data.resize(513 * 1024, b' ');
    std::fs::write(path, data).unwrap();
    let query = r#"{"defaults":{"op":"inspect","model":"demo.gltf"},"jobs":[{},{"compact":true,"deep":false}]}"#;
    let deep = r#"{"op":"inspect","model":"demo.gltf","deep":true}"#;
    let lines = format!("{query}\n{deep}\n{query}\n");
    let output = run_cli(
        &["stream", "--threads", "2"],
        Some(&lines),
        Some(dir.path()),
    );
    assert!(output.status.success());
    let rows = output
        .stdout
        .split(|&b| b == b'\n')
        .filter(|s| !s.is_empty())
        .map(|s| parse(s).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(rows.len(), 3);
    assert!(
        rows[1]["rows"].items().unwrap()[0]["result"]["mesh_health"]
            .obj()
            .is_ok()
    );
    for (cold, warm) in rows[0]["rows"]
        .items()
        .unwrap()
        .iter()
        .zip(rows[2]["rows"].items().unwrap())
    {
        assert_eq!(cold["result"]["fast_path"], J::Bool(true));
        assert_eq!(cold["result"], warm["result"]);
    }
}

#[test]
fn stream_groups_preserve_order_failures_nulls_and_full_results() {
    let dir = TempDir::new("stream");
    let input = r#"{"jobs":[{"output":"blocked.glb"},{"output":"./blocked.glb"}]}
{"jobs":[{"op":"make-model","output":"blocked.glb"},{"op":"inspect","model":"blocked.glb"}]}
{"defaults":{"op":"make-model","parts":{"cube":{"box":{"size":[1,2,3]},"mat":"steel"}}},"jobs":[{"output":"a.glb"},{"output":"b.glb"}],"pick":["bbox.size_m","missingField"]}
{"get":0}
{"defaults":{"op":"inspect"},"jobs":[{"model":"a.glb"},{"model":"bad.glb"},{"model":"b.glb"}],"pick":["nodes.0.parent","nodes.0.name","nodes.1.name"]}
{"get":2,"pick":["materials.0.name"]}
broken
{"get":0}
{"jobs":[{"tool":["index","--op","shot","--fields","direct","--json"]},{"tool":["template","inspect","--minimal"]}]}
{"jobs":[{"op":"make-model","preview":"dup.png"},{"op":"make-model","render":"dup.png"}]}
{"jobs":[{"op":"shot","facts_out":"stats.json"},{"tool":["facts","stats.json"]}]}
{"jobs":[{"op":"shot","facts_out":"stats.json"},{"tool":["facts","a.json","palette","--diff","stats.json"]}]}
{"jobs":[{"op":"shot","format":"png_seq","output":"series"},{"op":"batch","actions":[{"steps":[{"op":"shot","ui":{"layers":[{"image":{"file":"series/rgb_0007.png"}}]}}]}]}]}
{"jobs":[{"op":"shot","ui":{"subtitles":{"srt_out":"sub.srt"}}},{"op":"shot","ui":{"subtitles":{"srt_out":"sub.srt"}}}]}
{"jobs":[{"op":"shot","facts_out":"stats.json"},{"op":"make-model","script_file":"stats.json","output":"model.glb"}]}
"#;
    let out = run_cli(
        &["stream", "--threads", "4", "--json"],
        Some(input),
        Some(dir.path()),
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let lines = out
        .stdout
        .split(|&b| b == b'\n')
        .filter(|s| !s.is_empty())
        .map(|s| parse(s).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(lines.len(), 15);
    for r in lines[..2].iter().chain(&lines[9..]) {
        assert!(r["error"].s().unwrap().contains("separate lines"));
    }
    assert!(!dir.path().join("blocked.glb").exists());
    assert_eq!(lines[2]["retained"], J::Bool(true));
    for row in lines[2]["rows"].items().unwrap() {
        assert_eq!(row["result"]["bbox.size_m"].dump(), "[1,2,3]");
        assert_eq!(row["missing"].dump(), r#"["missingField"]"#);
    }
    assert_eq!(lines[3]["result"]["bbox"]["size_m"].dump(), "[1,2,3]");
    let inspect = lines[4]["rows"].items().unwrap();
    assert_eq!(inspect[0]["result"]["nodes.0.name"], st("cube"));
    assert!(
        inspect[0]["result"]
            .obj()
            .unwrap()
            .contains_key("nodes.0.parent")
    );
    assert_eq!(inspect[0]["result"]["nodes.0.parent"], J::Null);
    assert_eq!(inspect[0]["missing"].dump(), r#"["nodes.1.name"]"#);
    assert!(inspect[1]["error"].s().unwrap().contains("bad.glb"));
    assert_eq!(inspect[2]["result"], inspect[0]["result"]);
    assert_eq!(lines[5]["result"]["materials.0.name"], st("steel"));
    assert!(lines[6]["error"].s().is_ok());
    assert_eq!(
        lines[3]["metrics"]["server_pid"].u().unwrap(),
        lines[7]["metrics"]["server_pid"].u().unwrap()
    );
    let tools = lines[8]["rows"].items().unwrap();
    assert_eq!(tools[0]["result"]["op"], st("shot"));
    assert_eq!(tools[1]["result"]["op"], st("inspect"));
    let dry = run_cli(
        &["stream", "--dry-run"],
        Some(r#"{"op":"inspect","model":"a.glb"}"#),
        Some(dir.path()),
    );
    assert_eq!(
        parse(&dry.stdout).unwrap()["rows"].items().unwrap()[0]["result"]["status"],
        st("planned")
    );
}

#[test]
fn cached_keyframes_can_reference_an_inactive_layer() {
    let dir = TempDir::new("stream_keyframes");
    let lines = r#"{"save":"base","job":{"op":"shot","width":96,"height":54,"fps":10,"format":"png_seq","end_frame":2,"renderer":"cpu","frames_report":false,"output":"base","ui":{"layers":[{"name":"box","shape":{"rect":{"w":0.25,"h":0.25}},"t1":0.1},{"shape":{"ellipse":{"w":0.12,"h":0.12}},"opacity":{"keys":[{"t":0,"v":0},{"t":"layer:box:end","v":1}]}}]}}}
{"use":"base","frame_cache":"cache","patch":{"output":"cached"}}
{"use":"base","frame_cache":"cache","patch":{"output":"warm"}}
"#;
    let out = run_cli(&["stream", "--threads", "2"], Some(lines), Some(dir.path()));
    assert!(out.status.success());
    let warm = parse(
        out.stdout
            .trim_ascii()
            .rsplit(|&b| b == b'\n')
            .next()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        warm["rows"].items().unwrap()[0]["result"]["cached_frames"],
        J::Num(3.),
        "{}",
        warm.dump()
    );
    for f in 0..3 {
        let read = |name: &str| {
            std::fs::read(dir.path().join(name).join(format!("rgb_{f:04}.png"))).unwrap()
        };
        assert_eq!(read("base"), read("cached"));
        assert_eq!(read("base"), read("warm"));
    }
}

#[test]
fn pick_and_get_resolve_dotted_layer_ids_without_losing_group_segments() {
    let dir = TempDir::new("stream_dotted");
    std::fs::write(
        dir.path().join("ui.json"),
        r#"{"exposure":{"cols":["id","frame","contrast_p10"],"rows":[["ui.layers.1",9,5],["ui.layers.1.group.2",12,7]]}}"#,
    )
    .unwrap();
    let lines = r#"{"jobs":[{"tool":["facts","ui.json"]}],"pick":["exposure.by_id.ui.layers.1.contrast_p10"]}
{"get":0,"pick":["exposure.by_id.ui.layers.1.group.2.contrast_p10.1","exposure.by_id.ui.layers.10"]}
"#;
    let out = run_cli(&["stream", "--threads", "2"], Some(lines), Some(dir.path()));
    assert!(out.status.success());
    let rows: Vec<_> = out
        .stdout
        .split(|&b| b == b'\n')
        .filter(|s| !s.is_empty())
        .map(|s| parse(s).unwrap())
        .collect();
    let first = &rows[0]["rows"].items().unwrap()[0]["result"];
    assert_eq!(
        first["exposure.by_id.ui.layers.1.contrast_p10"].dump(),
        "[5,9,5,9,1]"
    );
    assert_eq!(
        rows[1]["result"]["exposure.by_id.ui.layers.1.group.2.contrast_p10.1"]
            .u()
            .unwrap(),
        12
    );
    assert_eq!(
        rows[1]["missing"].dump(),
        r#"["exposure.by_id.ui.layers.10"]"#
    );
}

#[test]
fn saved_patches_cannot_alias_an_array_slot() {
    let dir = TempDir::new("stream_patch");
    let lines = r#"{"save":"base","job":{"op":"shot","frame":0,"output":"a.png","ui":{"layers":[{"shape":{"rect":{"w":0.25,"h":0.25}}}]}}}
{"use":"base","patch":{"ui.layers.0.opacity":0,"ui.layers.+0.opacity":1}}
{"use":"base","patch":{"ui.layers.0.opacity":0,"ui.layers.00.opacity":1}}
{"use":"base","patch":{"ui.layers.0.opacity":0}}
"#;
    let out = run_cli(&["stream", "--dry-run"], Some(lines), Some(dir.path()));
    assert!(out.status.success());
    let rows = out
        .stdout
        .split(|&b| b == b'\n')
        .filter(|s| !s.is_empty())
        .map(|s| parse(s).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(rows[0]["saved"], st("base"));
    for row in &rows[1..3] {
        assert!(row["error"].s().unwrap().contains("patch path"));
    }
    assert_eq!(
        rows[3]["rows"].items().unwrap()[0]["result"]["status"],
        st("planned")
    );
}

#[test]
fn array_edits_use_updated_indices_and_failed_changes_do_not_replace_a_save() {
    let dir = TempDir::new("stream_splice");
    let lines = r#"{"save":"a","job":{"op":"edit","fps":24,"output":"out.mp4","width":64,"height":64,"clips":[{"duration_s":1,"color":[0,0,0]},{"duration_s":2,"color":[0,0,0]}]}}
{"use":"a","unset":["fps"],"splice":[["clips",0,1,[]],["clips",1,0,[{"duration_s":4,"color":[0,0,0]}]]],"patch":{"clips.0.duration_s":3},"save":"b","pick":["preview.clip_starts_s","preview.duration_s","preview.fps"]}
{"use":"b","save":"b","splice":[["clips",0,1,[]],["clips",1,1,[]]]}
{"use":"b","save":"b","splice":[["clips",0,2,[]]]}
{"use":"b","unset":["op"]}
{"use":"b","unset":["clips.00.color"]}
{"use":"b","splice":[["clips",0.5,0,[]]]}
{"use":"b","splice":[["clips.01.color",0,1,[0]]]}
{"use":"b","splice":[["clips",0,1,[{"duration_s":5,"color":[1,2,3]}]]],"pick":["preview.duration_s"]}
{"use":"a","pick":["preview.duration_s","preview.fps"]}
{"use":"a","splice":[["clips",3,0,[]]]}
{"get":0}
{"use":"a","pick":["preview.duration_s"]}
not-json
{"get":0}
"#;
    let out = run_cli(&["stream", "--dry-run"], Some(lines), Some(dir.path()));
    assert!(out.status.success());
    let rows: Vec<_> = out
        .stdout
        .split(|&b| b == b'\n')
        .filter(|s| !s.is_empty())
        .map(|s| parse(s).unwrap())
        .collect();
    assert_eq!(rows.len(), 15);
    let result = |n: usize| &rows[n]["rows"].items().unwrap()[0]["result"];
    assert_eq!(rows[1]["saved"], st("b"));
    assert_eq!(result(1)["preview.clip_starts_s"].dump(), "[0,3]");
    assert_eq!(result(1)["preview.duration_s"].u().unwrap(), 7);
    assert_eq!(result(1)["preview.fps"].u().unwrap(), 30);
    assert!(rows[2]["error"].s().unwrap().contains("splice[1]"));
    assert_ne!(rows[3]["rows"].items().unwrap()[0]["error"], J::Null);
    assert!(rows[4]["error"].s().unwrap().contains("op is read-only"));
    for row in &rows[4..8] {
        assert_ne!(row["error"], J::Null);
    }
    assert_eq!(result(8)["preview.duration_s"].u().unwrap(), 9);
    assert_eq!(result(9)["preview.duration_s"].u().unwrap(), 3);
    assert_eq!(result(9)["preview.fps"].u().unwrap(), 24);
    assert_eq!(rows[11]["error"], st("row not retained"));
    assert_eq!(result(12)["preview.duration_s"].u().unwrap(), 3);
    assert_eq!(rows[13]["retained_previous"], J::Bool(true));
    assert_eq!(rows[14]["result"]["preview"]["duration_s"].u().unwrap(), 3);
}

#[test]
fn retained_shot_distinguishes_occlusion_offscreen_and_missing_measurements() {
    let dir = TempDir::new("stream_visibility");
    let input = r#"{"jobs":[{"op":"make-model","parts":{"body":{"mat":"steel","box":{"size":[1,1,1]}}},"output":"box.glb"},{"op":"make-model","parts":{"body":{"mat":"steel","box":{"size":[3,3,0.2]}}},"output":"wall.glb"}],"pick":["bbox.size_m"]}
{"jobs":[{"op":"shot","renderer":"cpu","width":160,"height":90,"fps":24,"frame":0,"floor":false,"passes":["rgb"],"camera":{"pos":[0,0,5],"target":[0,0,0],"fov_deg":60},"actors":[{"model":"box.glb","label":"box"},{"model":"box.glb","label":"far","offset":[1000,0,0]},{"model":"wall.glb","label":"wall","offset":[0,0,2.5]}],"frames_report":{"subject":"box","actors":["far","wall"]},"output":"shot.png"}],"pick":["frames_report.f","frames_report.actors.cols","frames_report.actors.box.0","frames_report.actors.far.0","frames_report.occ"]}
{"get":0,"pick":["frames_report.world.actors.far.0","frames_report.span.far","preview.frames_report"]}
{"get":0}
"#;
    let out = run_cli(
        &["stream", "--threads", "2", "--json"],
        Some(input),
        Some(dir.path()),
    );
    assert!(out.status.success());
    let rows: Vec<_> = out
        .stdout
        .split(|&b| b == b'\n')
        .filter(|s| !s.is_empty())
        .map(|s| parse(s).unwrap())
        .collect();
    let shot = &rows[1]["rows"].items().unwrap()[0];
    let picked = &shot["result"];
    let cols = picked["frames_report.actors.cols"].items().unwrap();
    for name in ["cov", "vis"] {
        let col = cols.iter().position(|v| *v == st(name)).unwrap();
        assert_eq!(
            picked["frames_report.actors.box.0"].items().unwrap()[col],
            J::Num(0.)
        );
    }
    assert_eq!(
        picked["frames_report.occ"].dump(),
        r#"[[0,"box","wall",1]]"#
    );
    assert_eq!(
        picked.obj().unwrap().get("frames_report.actors.far.0"),
        Some(&J::Null)
    );
    assert_eq!(
        rows[2]["result"]["frames_report.span.far"]["off"].dump(),
        "[[0,0]]"
    );
    assert_eq!(
        rows[2]["result"]["frames_report.world.actors.far.0"].dump(),
        "[[1000,0,0],0]"
    );
    assert_eq!(rows[2]["missing"].dump(), r#"["preview.frames_report"]"#);
    assert_eq!(
        rows[3]["result"]["frames_report"]["f"],
        picked["frames_report.f"]
    );
    assert_eq!(rows[3]["ms"], shot["ms"]);
    assert!(rows[3]["metrics"]["wall_s"].f().is_ok());
}
