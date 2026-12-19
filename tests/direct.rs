mod common;

use common::{TempDir, run_cli};
use formframe::json::*;
use std::fs;

fn call(dir: &TempDir, args: &[&str], input: Option<&str>) -> J {
    let o = run_cli(args, input, Some(dir.path()));
    assert!(
        o.status.success(),
        "{} {}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    parse(&o.stdout).unwrap()
}
fn submit(dir: &TempDir, input: &str) -> J {
    call(dir, &["submit", "--standalone", "--json", "-"], Some(input))["result"].clone()
}

#[test]
fn layout_excludes_matte_sources_and_clips_children_to_ancestors() {
    let dir = TempDir::new("layout_matte");
    let job = r##"{"op":"shot","renderer":"cpu","width":96,"height":54,"fps":12,"end_frame":2,"format":"png_seq","frames_report":false,"output":"rgb","ui":{"report":["layout_runs","layout","kinematics"],"measure":{"all":true},"layers":[{"name":"cut","group":{"layers":[{"name":"mapchild","shape":{"rect":{"w":0.9,"h":0.5}},"fill":"#ffffff"}]}},{"name":"visible","shape":{"rect":{"w":0.2,"h":0.2}},"fill":"#138dab","matte":{"layer":"cut","mode":"alpha"}},{"group":{"layers":[{"name":"hidden","offset":[0.24,0],"shape":{"rect":{"w":0.2,"h":0.2}},"fill":"#0000ff"}]},"mask":{"shape":{"rect":{"w":0.05,"h":0.05}}}},{"name":"peer","offset":[0.24,0],"shape":{"rect":{"w":0.2,"h":0.2}},"fill":"#ff0000"}]},"dry_run":true}"##;
    let result = submit(&dir, job);
    let ui = &result["preview"]["ui"];
    assert_eq!(ui["layout_runs"]["boxes"]["n"], num(6));
    assert_eq!(ui["layout_runs"]["overlaps"]["n"], num(0));
    assert_eq!(ui["layout"]["overlaps"]["rows"], arr([]));
    let boxes = ui["layout"]["boxes"]["rows"].items().unwrap();
    assert_eq!(boxes.len(), 6);
    for row in boxes {
        let cells = row.items().unwrap();
        assert!(matches!(
            cells[0].s().unwrap(),
            "ui.layers.1" | "ui.layers.3"
        ));
    }
}

#[test]
fn layout_preserves_frame_boundaries_and_only_requested_samples() {
    let dir = TempDir::new("layout_boundary");
    let job = r##"{"op":"shot","renderer":"cpu","width":64,"height":40,"fps":10,"end_frame":2,"dry_run":true,"output":"out","format":"png_seq","compact":true,"ui":{"report":["layout"],"measure":{"all":true},"report_at":[0.0999999995,0.1,0.1],"layers":[{"shape":{"rect":{"w":0.25,"h":0.25}},"fill":"#fff111"},{"shape":{"rect":{"w":0.25,"h":0.25}},"fill":"#111111","t0":0.1}]}}"##;
    let result = submit(&dir, job);
    let layout = &result["preview"]["ui"]["layout"];
    assert_eq!(layout["overlaps"]["n"], num(2));
    assert_eq!(layout["boxes"]["n"], num(5));
    assert_eq!(layout["boxes"]["off_frame_n"], num(1));
    let later = submit(&dir, &job.replace("\"t0\":0.1", "\"t0\":0.100000005"));
    let overlap = &later["preview"]["ui"]["layout"]["overlaps"];
    assert_eq!(overlap["n"], num(1));
    assert_eq!(overlap["off_frame_n"], J::Null);
}

#[test]
fn layout_limits_apply_to_real_rows_not_inactive_pairs() {
    let dir = TempDir::new("sparse_layout");
    let mut job = parse(br#"{"op":"shot","renderer":"cpu","width":64,"height":40,"fps":10,"end_frame":143,"dry_run":true,"output":"out","format":"png_seq","compact":true,"ui":{"report":["layout"],"measure":{"all":true}}}"#).unwrap();
    let layer = parse(br##"{"shape":{"rect":{"w":0.25,"h":0.25}},"fill":"#abcdef"}"##).unwrap();
    job["ui"]["layers"] = arr((0..98).map(|i| {
        let mut l = layer.clone();
        l["name"] = st(&format!("dot{i}"));
        l["t0"] = J::Num(i as f64 / 10.);
        l["t1"] = J::Num((i + 1) as f64 / 10.);
        l
    }));
    let result = submit(&dir, &job.dump());
    let layout = &result["preview"]["ui"]["layout"];
    assert_eq!(layout["boxes"]["n"], num(98));
    assert_eq!(layout["overlaps"]["n"], num(0));
    job["ui"]["layers"] = arr((0..98).map(|_| layer.clone()));
    let o = run_cli(
        &["submit", "--standalone", "--json", "-"],
        Some(&job.dump()),
        Some(dir.path()),
    );
    assert!(!o.status.success());
    assert!(String::from_utf8(o.stdout).unwrap().contains("300000"));
}

#[test]
fn layout_runs_keep_disjoint_intervals_and_filter_both_pair_ids() {
    let dir = TempDir::new("layout_runs");
    let job = r##"{"op":"shot","renderer":"cpu","width":64,"height":40,"fps":10,"start_frame":1,"end_frame":6,"output":"out","format":"png_seq","frames_report":false,"facts_out":"facts.json","compact":true,"ui":{"report":["layout_runs","layout"],"report_at":[0.2999999999,0.1,0.2,0.4],"measure":{"layers":["a"],"frames":[1]},"layers":[{"name":"a","shape":{"rect":{"w":0.25,"h":0.25}},"fill":"#abcdef"},{"name":"b","shape":{"rect":{"w":0.25,"h":0.25}},"fill":"#111111","opacity":{"keys":[{"t":0,"v":1},{"t":0.2,"v":1},{"t":0.3,"v":0},{"t":0.4,"v":1},{"t":0.5,"v":1},{"t":0.6,"v":0}]}},{"name":"c","at":[0,0.5],"shape":{"rect":{"w":0.5,"h":0.25}},"fill":"#334455"},{"name":"d","t0":1,"shape":{"rect":{"w":0.1,"h":0.1}},"fill":"#334455"}]}}"##;
    let result = submit(&dir, job);
    let runs = &result["ui"]["layout_runs"];
    assert_eq!(runs["window"], arr([num(1), num(6)]));
    assert_eq!(runs["overlaps"]["n"], num(4));
    assert_eq!(runs["clip"]["n"], num(6));
    assert_eq!(runs["boxes"]["n"], num(16));
    let rows = runs["overlaps"]["rows"].items().unwrap();
    assert_eq!(rows.len(), 2);
    for (row, (first, last)) in rows.iter().zip([(1, 2), (4, 5)]) {
        assert_eq!(
            row,
            &arr([
                st("ui.layers.0"),
                st("ui.layers.1"),
                num(first),
                num(last),
                num(first),
                num(100)
            ])
        );
    }
    for id in ["ui.layers.0", "ui.layers.1"] {
        let slice = |table: &str| {
            call(
                &dir,
                &["tool", "facts", "facts.json", table, "2:3", id, "--json"],
                None,
            )["rows"]
                .clone()
        };
        assert_eq!(slice("layout_runs.overlaps"), arr([rows[0].clone()]));
        assert_eq!(slice("layout.overlaps").items().unwrap().len(), 1);
    }
}

#[test]
fn discover_then_measure_and_query_the_tail() {
    let dir = TempDir::new("measure_tail");
    let short = call(
        &dir,
        &[
            "tool",
            "search",
            "초점 이동,배광,지도,회전,없는항목",
            "--compact",
            "--json",
        ],
        None,
    );
    assert_eq!(short["초점 이동"], arr([st("shot.dof.focus_keys")]));
    assert_eq!(short["배광"], arr([st("shot.spot_lights.ies")]));
    assert_eq!(short["지도"], arr([st("shot.ui.layers.path.geojson")]));
    assert_eq!(short["회전"], arr([st("shot.direct.motion")]));
    assert_eq!(short["없는항목"], arr([]));
    let fields = call(
        &dir,
        &[
            "tool",
            "search",
            "반사,ff_lit,D flip flop,분해,초점 이동",
            "--limit",
            "1",
            "--json",
        ],
        None,
    );
    for (query, field) in [
        ("반사", "ssr"),
        ("ff_lit", "screen_shaders"),
        ("D flip flop", "ui.layers.timing"),
        ("분해", "direct.motion"),
        ("초점 이동", "dof.focus_keys"),
    ] {
        assert_eq!(fields[query]["matched_path"], st(field));
    }
    let result = submit(
        &dir,
        r##"{"op":"shot","renderer":"cpu","width":96,"height":54,"fps":30,"end_frame":299,"format":"png_seq","output":"out","facts_out":"detail.json","frames_report":false,"compact":true,"ui":{"report":["layout","kinematics"],"measure":{"all":true},"layers":[{"name":"dot","shape":{"ellipse":{"w":0.2,"h":0.2}},"fill":"#EE2233"},{"name":"block","shape":{"rect":{"w":0.2,"h":0.2}},"fill":"#113355","t0":9.2,"t1":10}]}}"##,
    );
    let ui = &result["ui"];
    assert_eq!(ui["sampling"]["n"], num(300));
    assert_eq!(ui["sampling"]["last"], num(299));
    assert_eq!(ui["pixel_changes"]["n"], num(300));
    assert_eq!(ui["pixels"]["longest_equal"], nums([0., 275.]));
    let delta = call(
        &dir,
        &[
            "tool",
            "facts",
            "detail.json",
            "pixel_changes",
            "275:277",
            "--json",
        ],
        None,
    );
    let rows = delta["rows"].items().unwrap();
    assert_eq!(rows[0].items().unwrap()[1], num(0));
    assert!(rows[1].items().unwrap()[1].u().unwrap() > 0);
    assert_eq!(rows[2].items().unwrap()[1], num(0));
    assert_eq!(
        ui["layout"]["overlaps"]["runs_first8"],
        arr([arr([num(276), num(299)])])
    );
    let rows = call(
        &dir,
        &[
            "tool",
            "facts",
            "detail.json",
            "layout.overlaps",
            "298:299",
            "--json",
        ],
        None,
    );
    assert_eq!(rows["rows"].items().unwrap().len(), 2);
    let diff = call(
        &dir,
        &[
            "tool",
            "facts",
            "detail.json",
            "kinematics",
            "297:299",
            "ui.layers.0",
            "--diff",
            "detail.json",
            "--json",
        ],
        None,
    );
    assert_eq!(diff["rows"], arr([]));
    assert_eq!(diff["removed"], arr([]));
}

#[test]
fn marked_edges_keep_the_same_output_frames_as_decimal_seconds() {
    let dir = TempDir::new("marked_edges");
    let job = r##"{"op":"shot","width":64,"height":40,"renderer":"cpu","fps":10,"start_frame":2,"end_frame":4,"marks":{"base":0.1},"output":"test","format":"png_seq","dry_run":true,"compact":true,"ui":{"report":["layout_runs","kinematics"],"measure":{"frames":[1,2,3,4,5]},"layers":[{"name":"tick","shape":{"rect":{"w":0.25,"h":0.25}},"fill":"#ffffff","t0":0.3,"t1":0.4},{"name":"prev","shape":{"rect":{"w":0.25,"h":0.25}},"fill":"#111111","t0":0.2,"t1":0.3}]}}"##;
    let result = submit(&dir, job);
    let ui = &result["preview"]["ui"];
    for edge in [r#""base+0.2s""#, r#""base+2f""#, r#""0.7s-0.4s""#] {
        let marked = submit(&dir, &job.replace("0.3", edge));
        assert_eq!(marked["preview"]["ui"]["layout_runs"], ui["layout_runs"]);
    }
    let later = submit(&dir, &job.replace("0.3", r#""base+0.2000000001s""#));
    assert_ne!(later["preview"]["ui"]["layout_runs"], ui["layout_runs"]);
    assert_eq!(ui["sampling"]["all_frames"], J::Bool(true));
    assert_eq!(ui["sampling"]["outside_window"], nums([1., 5.]));
}

#[test]
fn measurement_stride_preserves_phase_and_expanded_spans_can_be_queried() {
    let dir = TempDir::new("sample_phase");
    let job = r##"{"op":"shot","width":160,"height":80,"renderer":"cpu","fps":10,"start_frame":2,"end_frame":6,"frames_report":false,"output":"seq","format":"png_seq","facts_out":"data.json","ui":{"report":["expanded","exposure","kinematics"],"measure":{"start_frame":1,"stride_frames":2},"layers":[{"name":"bars","chart":{"kind":"bar","w":0.8,"h":0.4,"values":[1,2]},"t0":0.4}]}}"##;
    let raw = submit(&dir, job);
    let ui = &raw["ui"];
    assert_eq!(ui["sampling"]["frames"], nums([3., 5.]));
    assert_eq!(ui["sampling"]["stride_frames"], num(2));
    for table in ["exposure", "kinematics"] {
        let rows = ui[table]["rows"].items().unwrap();
        assert_eq!(rows.len(), 2);
        for (row, frame) in rows.iter().zip([3, 5]) {
            assert_eq!(row.items().unwrap()[1], num(frame));
        }
    }
    let rows = |range: &str| {
        call(
            &dir,
            &["tool", "facts", "data.json", "expanded", range, "--json"],
            None,
        )["rows"]
            .clone()
    };
    assert_eq!(rows("2:3"), arr([]));
    assert_ne!(rows("4:4"), arr([]));
    assert_eq!(rows("6:6"), ui["expanded"]["rows"]);
}

#[test]
fn exposure_contrast_uses_only_visible_opaque_pixels() {
    let dir = TempDir::new("visible_contrast");
    let job = r##"{"op":"shot","width":160,"height":80,"renderer":"cpu","frame":0,"background":[0,0,0],"output":"frame.png","ui":{"report":["exposure","read"],"measure":{"layers":["ink"]},"layers":[{"shape":{"rect":{"w":0.5,"h":0.5}},"offset":[-0.25,0],"fill":"#ffffff"},{"name":"ink","shape":{"rect":{"w":1,"h":0.5}},"fill":"#ffffff"},{"shape":{"rect":{"w":0.5,"h":0.5}},"offset":[-0.25,0],"fill":"#000000"}]}}"##;
    let visible = submit(&dir, job);
    let row = visible["ui"]["exposure"]["rows"].items().unwrap()[0]
        .items()
        .unwrap();
    assert_eq!(row[5], J::Num(0.5));
    assert!(row[7].f().unwrap() > 20.99);
    let multiply = submit(
        &dir,
        &job.replace("frame.png", "multiply.png")
            .replace(r#""name":"ink""#, r#""name":"ink","blend":"multiply""#),
    );
    let row = multiply["ui"]["exposure"]["rows"].items().unwrap()[0]
        .items()
        .unwrap();
    assert_eq!(row[5], J::Num(0.5));
    assert_eq!(row[7], num(1));
    let blend_above = submit(
        &dir,
        &job.replace("frame.png", "blend-above.png").replace(
            r##""fill":"#000000""##,
            r##""fill":"#ffffff","blend":"multiply""##,
        ),
    );
    let row = blend_above["ui"]["exposure"]["rows"].items().unwrap()[0]
        .items()
        .unwrap();
    assert!(row[3].f().unwrap() > 0.);
    assert_eq!(row[4], J::Null);
    assert_eq!(row[7], J::Null);
    let hidden = submit(
        &dir,
        &job.replace("frame.png", "hidden.png")
            .replace(r#""w":0.5"#, r#""w":1.6"#),
    );
    let row = hidden["ui"]["exposure"]["rows"].items().unwrap()[0]
        .items()
        .unwrap();
    assert_eq!(row[4], num(0));
    assert_eq!(row[7], J::Null);
}

#[test]
fn report_times_and_output_frame_samples_are_distinct() {
    let dir = TempDir::new("sample_times");
    let job = r##"{"op":"shot","width":64,"height":40,"renderer":"cpu","fps":10,"end_frame":2,"frames_report":false,"compact":true,"output":"test","format":"png_seq","facts_out":"data.json","ui":{"report":["layout","exposure"],"measure":{"all":true},"report_at":[0.042,0.5],"layers":[{"shape":{"rect":{"w":0.25,"h":0.25}},"fill":"#ffffff"},{"shape":{"rect":{"w":0.25,"h":0.25}},"fill":"#111111","t0":0.041,"t1":0.043}]}}"##;
    let result = submit(&dir, job);
    let overlaps = &result["ui"]["layout"]["overlaps"];
    assert_eq!(overlaps["n"], num(0));
    assert_eq!(overlaps["off_frame_n"], num(1));
    let rows = |range: &str| {
        call(
            &dir,
            &[
                "tool",
                "facts",
                "data.json",
                "layout.overlaps",
                range,
                "--json",
            ],
            None,
        )["rows"]
            .clone()
    };
    assert_eq!(rows("0:2"), arr([]));
    let full = call(
        &dir,
        &["tool", "facts", "data.json", "layout.overlaps", "--json"],
        None,
    );
    assert_eq!(full["rows"].items().unwrap().len(), 1);
    let empty = submit(
        &dir,
        &job.replace("\"all\":true", "\"frames\":[6]")
            .replace("data.json", "empty.json")
            .replace("\"test\"", "\"empty\""),
    );
    assert_eq!(empty["ui"]["sampling"]["n"], num(0));
    assert_eq!(empty["ui"]["sampling"]["all_frames"], J::Bool(false));
    assert_eq!(empty["ui"]["sampling"]["outside_window"], arr([num(6)]));
    let layout = submit(
        &dir,
        &job.replace("\"layout\",\"exposure\"", "\"layout\"")
            .replace("\"compact\":true", "\"compact\":true,\"dry_run\":true")
            .replace("data.json", "dry.json")
            .replace("\"test\"", "\"dry\""),
    );
    assert_eq!(layout["preview"]["ui"]["sampling"]["n"], num(3));
    assert_eq!(
        layout["preview"]["ui"]["sampling"]["window"],
        nums([0., 2.])
    );
}

#[test]
fn contact_events_are_onsets_in_their_output_windows() {
    let dir = TempDir::new("contact_windows");
    submit(
        &dir,
        r#"{"op":"make-model","parts":{"cube":{"mat":"steel","box":{"size":[1,1,1]}}},"output":"cube.glb"}"#,
    );
    let events = |start: usize, end: usize, fps: usize, y: &[f64]| {
        let file = format!("e{start}-{end}.json");
        let actors = arr(y.iter().enumerate().map(|(i, &h)| {
            obj([
                ("label", st(&format!("P{i}"))),
                ("model", st("cube.glb")),
                ("clip", st("@rest")),
                ("offset", nums([0., h, 0.])),
            ])
        }));
        let job = obj([
            ("op", st("shot")),
            ("renderer", st("cpu")),
            ("actors", actors),
            ("passes", arr([])),
            ("fps", num(fps)),
            ("start_frame", num(start)),
            ("end_frame", num(end)),
            ("direct", obj([("physics", J::Bool(true))])),
            ("events_out", st(&file)),
        ]);
        submit(&dir, &job.dump());
        let data = parse(&fs::read(dir.path().join(file)).unwrap()).unwrap();
        data["events"]
            .items()
            .unwrap()
            .iter()
            .map(|e| {
                let t = e["video_s"].f().unwrap();
                assert!((0.0..(end + 1 - start) as f64 / fps as f64).contains(&t));
                e["time_s"].f().unwrap()
            })
            .collect::<Vec<_>>()
    };
    assert!(events(0, 30, 30, &[0.5, 1.5, 2.5]).is_empty());
    let mut parts = events(0, 6, 12, &[2.]);
    assert_eq!(parts, vec![0.5625]);
    parts.extend(events(7, 16, 12, &[2.]));
    assert_eq!(parts, events(0, 16, 12, &[2.]));
    let job = r#"{"op":"shot","renderer":"cpu","actors":[{"model":"cube.glb","label":"fall","offset":[0,2,0]},{"model":"cube.glb","label":"still","offset":[3,0.5,0]}],"fps":12,"end_frame":20,"passes":[],"direct":{"physics":true},"events_out":"impacts.json","vfx_particles":[{"kind":"sparks","count":3,"trigger":{"kind":"on_impact","actor":0}},{"kind":"sparks","count":3,"trigger":{"kind":"on_impact","actor":1}}]}"#;
    let rendered = submit(&dir, job);
    let triggers = rendered["vfx_triggers"].items().unwrap();
    let impacts = parse(&fs::read(dir.path().join("impacts.json")).unwrap()).unwrap();
    let expected = arr(impacts["events"]
        .items()
        .unwrap()
        .iter()
        .map(|e| e["frame"].clone()));
    assert!(expected.items().unwrap().len() > 1);
    assert_eq!(triggers[0]["kind"], st("on_impact"));
    assert_eq!(triggers[0]["fired_frames"], expected);
    assert_eq!(triggers[1]["fired_frames"], arr([]));
    // A prop named "floor" is distinct from the static collision plane.
    let named_floor = submit(
        &dir,
        &job.replace("still", "floor")
            .replace("impacts.json", "floor.json"),
    );
    assert_eq!(named_floor["vfx_triggers"], rendered["vfx_triggers"]);
}

#[test]
fn extruded_actor_movement_focus_and_contacts() {
    let dir = TempDir::new("direct_motion");
    let r = submit(
        &dir,
        r##"{"op":"make-model","parts":{"panel":{"mat":"steel","extrude2d":{"layer":{"shape":{"rect":{"w":0.5,"h":0.4}},"fill":"#ffffff"},"depth":0.06,"resolution":48}}},"output":"panel.glb"}"##,
    );
    assert!((r["bbox"]["size_m"].numbers::<3>().unwrap()[2] - 0.06).abs() < 1e-6);
    let r = submit(
        &dir,
        r#"{"op":"shot","renderer":"cpu","actors":[{"label":"A","model":"panel.glb","clip":"@rest","offset":[0,2,0]}],"camera":{"pos":[1,2,6],"target":[0,1,0]},"passes":[],"fps":12,"end_frame":24,"trajectory_out":"track.json","dof":{"focus_keys":[{"frame":0,"m":1},{"frame":24,"m":4}]},"direct":{"camera":{"iso":100,"focal_mm":45},"motion":[{"kind":"explode","t1":1,"by":[0,1,0]},{"kind":"assemble","t0":1,"t1":2},{"kind":"rotate","by":[0,90,0],"t1":2}]}}"#,
    );
    assert_eq!(r["auto"]["dof_focus_m"]["range"], nums([1., 4.]));
    let track = parse(&fs::read(dir.path().join("track.json")).unwrap()).unwrap();
    let frames = track["frames"].items().unwrap();
    for (f, y) in [(0, 2.), (12, 3.), (24, 2.)] {
        let pos = frames[f]["actors"]["A"]["pos"].numbers::<3>().unwrap();
        assert!((pos[1] - y).abs() < 1e-5);
    }
    let q = frames[24]["actors"]["A"]["rot_xyzw"]
        .numbers::<4>()
        .unwrap();
    assert!((q[1].abs() - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-5);
    submit(
        &dir,
        r#"{"op":"shot","renderer":"cpu","actors":[{"label":"A","model":"panel.glb","clip":"@rest","offset":[0,2,0]}],"passes":[],"events_out":"hits.json","fps":12,"end_frame":24,"direct":{"physics":{"surfaces":["glass"],"floor_surface":"stone"}}}"#,
    );
    let hits = parse(&fs::read(dir.path().join("hits.json")).unwrap()).unwrap();
    let first = &hits["events"].items().unwrap()[0];
    assert_eq!(first["impact_preset"], st("impact_glass"));
    assert!(first["impulse_ns"].f().unwrap() > 0.);
    assert!(first["time_s"].f().unwrap() > 0.);
    let planned = submit(
        &dir,
        r#"{"op":"sound","shots":[{"events":"hits.json"}],"duration_s":2.1,"layers":[{"id":"contacts","impact_ref_ns":1000}],"output":"dry.wav","dry_run":true}"#,
    );
    let events = planned["preview"]["events"].items().unwrap();
    assert_eq!(events.len(), hits["events"].items().unwrap().len());
    assert_eq!(events[0].items().unwrap()[0], st("contacts_impact_glass"));
    assert!(!dir.path().join("dry.wav").exists());
    submit(
        &dir,
        r#"{"op":"shot","actors":[{"label":"A","model":"panel.glb","offset":[-2,0,0],"clip":"@rest"},{"label":"B","model":"panel.glb","clip":"@rest"},{"label":"C","model":"panel.glb","offset":[2,0,0],"clip":"@rest"}],"fps":12,"passes":[],"end_frame":24,"trajectory_out":"snap.json","direct":{"motion":[{"kind":"snap","target":2,"actors":[0],"face":"+Z","avoid":[1],"clearance_m":0.1,"t1":2}]}}"#,
    );
    let snap = parse(&fs::read(dir.path().join("snap.json")).unwrap()).unwrap();
    let rows = snap["frames"].items().unwrap();
    let [x, _, z] = rows[24]["actors"]["A"]["pos"].numbers::<3>().unwrap();
    assert!((x - 2.).abs() < 1e-5 && (z - 0.16).abs() < 1e-5);
    for f in rows {
        let [x, y, z] = f["actors"]["A"]["pos"].numbers::<3>().unwrap();
        assert!(x.abs() >= 0.5999 || y.abs() >= 0.4999 || z.abs() >= 0.1599);
    }
}

#[test]
fn projected_geojson_crosses_dateline_by_short_arc() {
    let dir = TempDir::new("geojson_dateline");
    let r = submit(
        &dir,
        r##"{"op":"shot","renderer":"cpu","width":320,"height":180,"frame":0,"output":"map.png","ui":{"report":["exposure"],"measure":{"all":true},"layers":[{"name":"island","path":{"geojson":{"type":"Polygon","coordinates":[[[170,25],[-170,25],[-170,-25],[170,-25],[170,25]]]},"projection":"mercator","center_deg":[180,0],"world_h":4},"fill":"#f09e18"}]}}"##,
    );
    let row = r["ui"]["exposure"]["rows"].items().unwrap()[0]
        .items()
        .unwrap();
    assert_eq!(row[6], nums([140., 38., 180., 142.]));
}

#[test]
fn ies_and_lut_reach_the_rgb_renderer() {
    let dir = TempDir::new("ies_lut");
    fs::write(
        dir.path().join("beam.ies"),
        "IESNA:LM-63-2002\nTILT=NONE\n1 1000 1 4 1 1 2 0 0 0\n1 1 10\n0 6 18 90\n0\n1000 540 0 0\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("invert.cube"),
        "LUT_3D_SIZE 2\n1 1 1\n0 1 1\n1 0 1\n0 0 1\n1 1 0\n0 1 0\n1 0 0\n0 0 0\n",
    )
    .unwrap();
    submit(
        &dir,
        r#"{"op":"make-model","parts":{"panel":{"mat":"steel","box":{"size":[1.5,0.8,0.85],"bevel":0.07}}},"output":"case.glb"}"#,
    );
    let base = r#"{"op":"shot","renderer":"cpu","model":"case.glb","clip":"@rest","width":96,"height":54,"floor":false,"frame":0,"camera":{"pos":[1.6,1.3,2.5],"target":[0,0,0]},"pbr":true,"spot_lights":[{"pos":[0.2,2,0.5],"target":[0,0,0],"range":6,"intensity":12,"inner_deg":75,"outer_deg":80}],"output":"base.png"}"#;
    submit(&dir, base);
    submit(
        &dir,
        &base
            .replace("base.png", "beam.png")
            .replace("\"inner_deg\"", "\"ies\":\"beam.ies\",\"inner_deg\""),
    );
    submit(
        &dir,
        &base.replace("base.png", "inverse.png").replace(
            "\"floor\"",
            "\"direct\":{\"lut\":\"invert.cube\"},\"floor\"",
        ),
    );
    let read = |s: &str| common::png::decode_stored_png_rgb(&dir.path().join(s)).2;
    let pixels = read("base.png");
    assert_ne!(pixels, read("beam.png"));
    assert!(
        pixels
            .into_iter()
            .zip(read("inverse.png"))
            .all(|(a, b)| a == b.map(|v| 255 - v))
    );
}

#[test]
fn tube_avoids_inflated_box_and_rejects_trapped_endpoint() {
    let dir = TempDir::new("route");
    let job = r#"{"op":"make-model","parts":{"wire":{"mat":"steel","tube":{"path":[[-2,0,0],[2,0,0]],"avoid":[[[-0.8,-0.5,-0.3],[0.8,0.5,0.3]]],"clearance":0.1,"r":0.05}}},"output":"wire.glb"}"#;
    let r = submit(&dir, job);
    let [_, y, z] = r["bbox"]["size_m"].numbers().unwrap();
    assert!(y >= 0.65 || z >= 0.45);
    let invalid = job
        .replace("[-2,0,0]", "[0,0,0]")
        .replace("wire.glb", "bad.glb");
    let o = run_cli(
        &["submit", "--standalone", "--json", "-"],
        Some(&invalid),
        Some(dir.path()),
    );
    assert!(!o.status.success());
    assert!(!dir.path().join("bad.glb").exists());
}

#[test]
fn cache_reuses_only_inactive_windows_and_matches_clean_render() {
    let dir = TempDir::new("frame_cache");
    let base = r##"{"op":"shot","format":"png_seq","end_frame":23,"fps":12,"width":96,"height":54,"renderer":"cpu","frames_report":false,"output":"first","ui":{"layers":[{"shape":{"ellipse":{"w":0.22,"h":0.22}},"fill":"#10933d","t0":0.5,"t1":1.5},{"shape":{"rect":{"w":0.08,"h":0.05}},"fill":"#ff0011","offset":[0.2,0]}]}}"##;
    let cached = |job: &str| {
        call(
            &dir,
            &[
                "shot",
                "--standalone",
                "--frame-cache",
                "cache",
                "--json",
                "-",
            ],
            Some(job),
        )["result"]
            .clone()
    };
    assert_eq!(cached(base)["cached_frames"], num(0));
    let edit = base.replace("first", "edit").replace("#10933d", "#ffaa00");
    let r = cached(&edit);
    assert_eq!(r["cached_frames"], num(12));
    assert_eq!(r["rendered_ranges"], arr([arr([num(6), num(17)])]));
    assert_eq!(
        cached(&edit.replace("edit", "again"))["cached_frames"],
        num(24)
    );
    let original = fs::read(dir.path().join("edit/rgb_0007.png")).unwrap();
    fs::write(dir.path().join("again/rgb_0007.png"), b"edited output").unwrap();
    assert_eq!(
        fs::read(dir.path().join("edit/rgb_0007.png")).unwrap(),
        original
    );
    assert_eq!(
        cached(&edit.replace("\"edit\"", "\"short\",\"compact\":true"))["cached_frames"],
        num(24)
    );
    assert_eq!(
        fs::read(dir.path().join("short/rgb_0007.png")).unwrap(),
        original
    );
    let bad = base
        .replace("\"t1\":1.5", "\"t1\":0.3")
        .replace("first", "bad");
    let o = run_cli(
        &[
            "shot",
            "--standalone",
            "--frame-cache",
            "cache",
            "--json",
            "-",
        ],
        Some(&bad),
        Some(dir.path()),
    );
    assert!(!o.status.success());
    assert!(!dir.path().join("bad").exists());
    let literal = r##"{"op":"shot","format":"png_seq","end_frame":1,"width":96,"height":54,"renderer":"cpu","frames_report":false,"output":"literal","ui":{"layers":[{"text":"@FormFrame","size":0.1,"color":"#ffffff"}]}}"##;
    assert_eq!(cached(literal)["cached_frames"], num(0));
    submit(&dir, &literal.replace("literal", "raw"));
    assert_eq!(
        fs::read(dir.path().join("literal/rgb_0000.png")).unwrap(),
        fs::read(dir.path().join("raw/rgb_0000.png")).unwrap()
    );
    submit(&dir, &edit.replace("edit", "clean"));
    for f in 0..24 {
        let read =
            |name: &str| fs::read(dir.path().join(name).join(format!("rgb_{f:04}.png"))).unwrap();
        assert_eq!(read("edit"), read("clean"));
        assert_eq!(read("edit") != read("first"), (6..18).contains(&f));
    }
    // The key includes both edges of a range. Moving either edge also splits
    // the adjacent inactive range; moving both leaves no original range intact.
    for (name, start, end, reused, fresh) in [
        ("later", 9, 18, 6, "[[0,8],[9,17]]"),
        ("earlier", 6, 15, 6, "[[6,14],[15,23]]"),
        ("wider", 3, 21, 0, "[[0,2],[3,20],[21,23]]"),
    ] {
        let job = edit
            .replace("edit", name)
            .replace("\"t0\":0.5", &format!("\"t0\":{}", start as f64 / 12.))
            .replace("\"t1\":1.5", &format!("\"t1\":{}", end as f64 / 12.));
        let r = cached(&job);
        assert_eq!(r["cached_frames"], num(reused), "{name}");
        assert_eq!(
            r["rendered_ranges"],
            parse(fresh.as_bytes()).unwrap(),
            "{name}"
        );
        let clean = format!("{name}_clean");
        let repeat = format!("{name}_repeat");
        submit(&dir, &job.replace(name, &clean));
        let hit = cached(&job.replace(name, &repeat));
        assert_eq!(hit["cached_frames"], num(24));
        assert_eq!(hit["rendered_ranges"], arr([]));
        for f in 0..24 {
            let read = |folder: &str| {
                fs::read(dir.path().join(folder).join(format!("rgb_{f:04}.png"))).unwrap()
            };
            let expected = read(&clean);
            assert_eq!(read(name), expected, "{name} frame {f}");
            assert_eq!(read(&repeat), expected, "{repeat} frame {f}");
            assert_eq!(
                expected != read("edit"),
                (6..18).contains(&f) != (start..end).contains(&f),
                "{name} frame {f}"
            );
        }
    }
    let pins = r#"{"op":"shot","format":"png_seq","end_frame":23,"fps":12,"width":160,"height":90,"renderer":"cpu","frames_report":false,"output":"pins","ui":{"layers":[{"gate":{"kind":"and","inputs":["a","b"]},"name":"g","offset":[0.32,0],"t0":0.5,"t1":1.5},{"shape":{"ellipse":{"w":0.023,"h":0.023}},"at":"g.pin.a","fill":[30,95,220],"t0":0.25,"t1":1.75}]}}"#;
    assert_eq!(
        cached(pins)["rendered_ranges"],
        arr([arr([num(0), num(23)])])
    );
    submit(&dir, &pins.replace("pins", "plain"));
    for f in 0..24 {
        let file = format!("rgb_{f:04}.png");
        assert_eq!(
            fs::read(dir.path().join("pins").join(&file)).unwrap(),
            fs::read(dir.path().join("plain").join(&file)).unwrap()
        );
    }
}
