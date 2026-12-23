#![allow(clippy::unnecessary_cast)]
mod common;
use common::{TempDir, json::parse_json, json_quote, run_cli};
use std::{fs, time::Instant};

fn submit_ok(job: &str) -> common::json::Val {
    let out = run_cli(&["submit", "--standalone", "--json", "-"], Some(job), None);
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(
        out.status.success(),
        "make-model failed:\nstdout: {stdout}\nstderr: {stderr}"
    );
    parse_json(&stdout)
}

fn submit_err(job: &str) -> common::json::Val {
    let out = run_cli(&["submit", "--standalone", "--json", "-"], Some(job), None);
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        !out.status.success(),
        "expected failure but succeeded:\nstdout: {stdout}"
    );
    parse_json(&stdout)
}

#[test]
fn modeling_workflow_is_discoverable_and_reports_a_failed_mesh_check() {
    let tmp = TempDir::new("mm_workflow");
    let run = |cmd: &str, input: Option<&str>| {
        let args: Vec<_> = cmd.split_whitespace().collect();
        assert_eq!(args[0], "formframe");
        let out = run_cli(&args[1..], input, Some(tmp.path()));
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    let spec = run("formframe make-model spec", None);
    for (name, signature) in [
        ("box", "box(w,h,d"),
        ("lathe", "revolve("),
        ("mat", "steel"),
    ] {
        let topic = run(&format!("formframe make-model help {name}"), None);
        assert!(topic.contains(signature) && spec.contains(topic.trim()));
        assert!(!topic.contains("## eval"));
    }
    let card = run("formframe tool domain modeling --json", None);
    let card = formframe::parse(card.as_bytes()).unwrap();
    let cmd = card["workflow_cmd"].s().unwrap();
    assert!(run("formframe make-model help", None).contains(cmd));
    let workflow = formframe::parse(run(cmd, None).as_bytes()).unwrap();
    let steps = &workflow["steps"];
    assert_eq!(workflow["start"].s().unwrap(), "brief");
    for name in steps.obj().unwrap().keys() {
        let cmd = workflow["help"].s().unwrap().replace("<step>", name);
        assert!(run(&cmd, None).starts_with(&format!("## {name}")));
    }
    fs::write(
        tmp.path().join("model.mm"),
        "_a = patch([[(0,0,0),(0,1,0)],[(1,0,0),(1,1,0)]])\n\
         _b = patch([[(1,0,0),(1,1,0)],[(2,0,.1),(2,1,.1)]])\n\
         panel = merge([_a,_b])",
    )
    .unwrap();
    run(steps["form"]["run"].s().unwrap(), None);
    let evidence = &steps["evidence"];
    let qa = run(
        evidence["run"].s().unwrap(),
        Some(&evidence["jobs"]["mesh"].dump()),
    );
    let result = parse_json(&qa);
    let result = result.get("result");
    assert!(!result.get("passed").as_bool());
    let issue = &result.get("topology").get("part_issues").as_arr()[0];
    assert_eq!(issue.get("part").as_str(), "panel");
    let seam = result.get("surface_flow").get("normal_seams");
    assert_eq!(seam.get("checked_edges").as_f64(), 1.0);
    assert_eq!(seam.get("split_edges").as_f64(), 1.0);
    assert_eq!(seam.get("max_angle_deg").as_f64(), 5.71);
    assert_eq!(seam.get("worst").get("part").as_str(), "panel");
    assert_eq!(steps["accept"]["if_failed"].s().unwrap(), "repair");
    assert_eq!(steps["repair"]["next"].s().unwrap(), "form");
}

#[test]
fn mesh_qa_reports_the_affected_parts_instead_of_the_first_node() {
    let tmp = TempDir::new("mm_parts");
    let code = "base = box(1,1,1)\n\
                panel = patch([[(0,0,1),(0,1,1)],[(1,0,1),(1,1,1)]])\n\
                spark = merge([box(.01,.01,.01),box(.01,.01,.01) | move(.01,.01,0)])";
    fs::write(tmp.path().join("parts.mm"), code).unwrap();
    let built = run_cli(
        &["make-model", "eval", "parts.mm", "-o", "parts.glb"],
        None,
        Some(tmp.path()),
    );
    assert!(built.status.success(), "{built:?}");
    let output = submit_ok(&format!(
        r#"{{"op":"mesh-qa","model":{},"stage":4}}"#,
        json_quote(&tmp.path().join("parts.glb").to_string_lossy())
    ));
    let result = output.get("result");
    let topology = result.get("topology");
    let parts = topology.get("part_issues").as_arr();
    assert_eq!(parts.len(), 2, "{parts:?}");
    let panel = parts
        .iter()
        .find(|p| p.get("part").as_str() == "panel")
        .unwrap();
    assert_eq!(panel.get("boundary_edges").as_f64(), 4.0);
    let spark = parts
        .iter()
        .find(|p| p.get("part").as_str() == "spark")
        .unwrap();
    let count = spark.get("non_manifold_edges").as_f64();
    assert_eq!(count, 1.0); // Four faces share the boxes' common edge.
    assert_eq!(topology.get("non_manifold_edges").as_f64(), count);
    let fixes = result.get("gate").get("suggested_patches").as_arr();
    for (check, part) in [("NON_MANIFOLD", "spark"), ("NOT_WATERTIGHT", "panel")] {
        let fix = fixes
            .iter()
            .find(|p| p.get("check").as_str() == check)
            .unwrap();
        assert_eq!(fix.get("part").as_str(), part);
    }
}

#[test]
fn surface_hit_measures_layers_and_builds_details_without_copying_the_base() {
    let tmp = TempDir::new("mm_surface");
    let eval = |code: &str, flags: &[&str]| {
        fs::write(tmp.path().join("part.mm"), code).unwrap();
        let mut args = vec!["make-model", "eval", "part.mm"];
        args.extend_from_slice(flags);
        run_cli(&args, None, Some(tmp.path()))
    };
    let base = eval(
        "back = box(2,2,2)\nfront = box(1,1,0.5) | move(0,0,1.5)",
        &["-o", "base.glb"],
    );
    assert!(base.status.success(), "{base:?}");
    let original = fs::read(tmp.path().join("base.glb")).unwrap();
    let flags = ["--surface", "base.glb"];
    let code =
        "p,n = surface_hit((0,0,3),(0,0,-2))\nset_landmark('tip',p)\nset_landmark('normal',n)";
    let report = eval(code, &flags);
    assert!(report.status.success(), "{report:?}");
    let doc = parse_json(std::str::from_utf8(&report.stdout).unwrap());
    let marks = doc.get("rig").get("landmarks");
    assert_eq!(marks.get("tip").as_arr()[2].as_f64(), 1.75);
    assert_eq!(marks.get("normal").as_arr()[2].as_f64(), 1.0);
    let detail = eval(
        &format!("{code}\nstud = sphere(0.05) | move(p)"),
        &["--surface", "base.glb", "-o", "detail.glb"],
    );
    assert!(detail.status.success(), "{detail:?}");
    let doc = parse_json(std::str::from_utf8(&detail.stdout).unwrap());
    assert_eq!(doc.get("totals").get("parts").as_f64(), 1.0);
    assert!(tmp.path().join("detail.glb").is_file());
    for invalid in [
        "surface_hit((2,0,3),(0,0,-1))",
        "surface_hit((0,0,3),(0,0,0))",
        "surface_hit((0,0,3),(0,0,1))",
    ] {
        let out = eval(
            &format!("p,n = {invalid}\na = sphere(0.1) | move(p)"),
            &flags,
        );
        assert!(!out.status.success());
        assert!(format!("{out:?}").contains("surface_hit"));
    }
    let write = eval(
        "a = box(1,1,1)",
        &["--surface", "base.glb", "-o", "./base.glb"],
    );
    assert!(!write.status.success());
    assert_eq!(fs::read(tmp.path().join("base.glb")).unwrap(), original);
}

#[test]
fn dense_surface_placement_and_pattern_match_across_thread_counts() {
    let tmp = TempDir::new("mm_dense_surface");
    let job = r#"{
        "op":"make-model", "output":"model.glb", "overwrite":true,
        "parts":{
            "orb":{"sphere":{"r":0.4,"segs":128,"rings":80},"mat":"stone"},
            "badge":{"sphere":{"r":0.02},"on":{"surface":"orb","near":"orb.front"},"mat":"gold"},
            "studs":{"pattern":{"rows":{"on":"orb","from":-0.1,"to":0.1,"rows":2,"count_per_row":8}},
                     "item":{"sphere":{"r":0.01,"segs":8,"rings":4}},"mat":"brass"}
        }
    }"#;
    let run = |threads| {
        let reply = common::run_cli_checked(tmp.path(), Some(threads), job);
        let result = reply.get("result");
        assert!(result.get("parts").get("orb").get("tris").as_f64() > 16_000.0);
        assert_eq!(result.get("contacts").as_arr().len(), 2);
        (
            result.clone(),
            fs::read(tmp.path().join("model.glb")).unwrap(),
        )
    };
    let (serial, glb) = run(1);
    let (parallel, other) = run(4);
    assert_eq!(serial, parallel);
    assert!(glb == other, "parallel projection changed the GLB");
}

#[test]
fn relational_placement_gap_and_parent_resize() {
    let tmp = TempDir::new("mm_rel");
    let glb1 = tmp.path().join("rel1.glb");
    let glb2 = tmp.path().join("rel2.glb");
    let job_file = tmp.path().join("job.json");

    let job = format!(
        r#"{{
            "op": "make-model",
            "output": {},
            "compact": false,
            "parts": {{
                "pedestal": {{"cyl": {{"r": "20cm", "h": "40cm"}}, "mat": "stone"}},
                "column": {{
                    "box": {{"size": ["16cm", "50cm", "16cm"]}},
                    "attach": {{"to": "pedestal.top", "own": "bottom", "gap": "0m"}},
                    "mat": "stone"
                }},
                "orb": {{
                    "sphere": {{"r": "10cm"}},
                    "attach": {{"to": "column.top", "own": "bottom", "gap": "2.5cm"}},
                    "mat": "brass"
                }},
                "badge": {{
                    "sphere": {{"r": "2cm"}},
                    "on": {{"surface": "column", "near": "column.front", "sink": "0m"}},
                    "mat": "gold"
                }}
            }}
        }}"#,
        json_quote(&glb1.to_string_lossy())
    );
    fs::write(&job_file, &job).unwrap();

    let res1 = submit_ok(&job);
    let r1 = res1.get("result");
    let ped_top_y = r1
        .get("parts")
        .get("pedestal")
        .get("anchors")
        .get("top")
        .as_arr()[1]
        .as_f64();
    let col_bot_y = r1
        .get("parts")
        .get("column")
        .get("anchors")
        .get("bottom")
        .as_arr()[1]
        .as_f64();
    let col_top_y = r1
        .get("parts")
        .get("column")
        .get("anchors")
        .get("top")
        .as_arr()[1]
        .as_f64();
    let orb_bot_y = r1
        .get("parts")
        .get("orb")
        .get("anchors")
        .get("bottom")
        .as_arr()[1]
        .as_f64();

    assert!((ped_top_y - 0.20).abs() < 1e-4, "ped_top_y={ped_top_y}");
    assert!((col_bot_y - ped_top_y).abs() < 1e-4, "0 gap contact failed");
    assert!(
        ((orb_bot_y - col_top_y) - 0.025).abs() < 1e-4,
        "2.5cm gap failed: {}",
        orb_bot_y - col_top_y
    );

    // Resize parent pedestal height from 40cm -> 80cm (+20cm top shift) via --override!
    let out2 = run_cli(
        &[
            "make-model",
            "--standalone",
            "--override",
            &format!(
                "parts.pedestal.cyl.h=80cm,output={}",
                glb2.to_string_lossy()
            ),
            "--json",
            &job_file.to_string_lossy(),
        ],
        None,
        None,
    );
    assert!(
        out2.status.success(),
        "override run failed: {}",
        String::from_utf8_lossy(&out2.stdout)
    );
    let r2 = parse_json(&String::from_utf8_lossy(&out2.stdout))
        .get("result")
        .clone();
    let orb_bot_y2 = r2
        .get("parts")
        .get("orb")
        .get("anchors")
        .get("bottom")
        .as_arr()[1]
        .as_f64();
    // Pedestal centered at 0 grew from h=0.40 (top=0.20) to h=0.80 (top=0.40): +0.20m shift!
    assert!(
        ((orb_bot_y2 - orb_bot_y) - 0.20).abs() < 1e-4,
        "child did not track parent resize: {orb_bot_y} -> {orb_bot_y2}"
    );
}

#[test]
fn unit_conversion_h_hd_cm_mm() {
    let tmp = TempDir::new("mm_units");
    let glb = tmp.path().join("units.glb");
    // H = 1.80m, real_7_5 => hd = 1.80 / 7.5 = 0.24m
    // Box size: [1.5hd = 0.36m, 0.5H = 0.90m, 3cm = 0.03m], gap = 8mm = 0.008m
    let job = format!(
        r#"{{
            "op": "make-model",
            "output": {},
            "units": {{"H": "1.80m", "proportion": "real_7_5"}},
            "parts": {{
                "base": {{"box": {{"size": ["1.5hd", "0.5H", "3cm"]}}, "mat": "steel"}},
                "cap": {{
                    "box": {{"size": ["10cm", "2cm", "3cm"]}},
                    "attach": {{"to": "base.top", "own": "bottom", "gap": "8mm"}},
                    "mat": "brass"
                }}
            }}
        }}"#,
        json_quote(&glb.to_string_lossy())
    );
    let res = submit_ok(&job);
    let r = res.get("result");
    let bmin = r.get("parts").get("base").get("bbox").get("min").as_arr();
    let bmax = r.get("parts").get("base").get("bbox").get("max").as_arr();
    let dx = bmax[0].as_f64() - bmin[0].as_f64();
    let dy = bmax[1].as_f64() - bmin[1].as_f64();
    let dz = bmax[2].as_f64() - bmin[2].as_f64();
    assert!((dx - 0.36).abs() < 1e-4, "1.5hd expected 0.36m, got {dx}");
    assert!((dy - 0.90).abs() < 1e-4, "0.5H expected 0.90m, got {dy}");
    assert!((dz - 0.03).abs() < 1e-4, "3cm expected 0.03m, got {dz}");

    let cap_min_y = r.get("parts").get("cap").get("bbox").get("min").as_arr()[1].as_f64();
    assert!(
        ((cap_min_y - bmax[1].as_f64()) - 0.008).abs() < 1e-4,
        "8mm gap expected 0.008m"
    );
}

#[test]
fn numeric_feedback_contact_gap_and_zero_verdict_fields() {
    let tmp = TempDir::new("mm_feedback");
    let glb = tmp.path().join("head_ear.glb");
    // Deliberately float ear.L 0.8 cm (8mm) off head.left!
    let job_dry = r#"{
        "op": "make-model",
        "output": "unused_dry.glb",
        "dry_run": true,
        "parts": {
            "head_proxy": {"sphere": {"r": "10cm"}, "mat": "skin"},
            "ear.L": {
                "sphere": {"r": "2cm"},
                "attach": {"to": "head_proxy.left", "own": "right", "gap": "0.8cm"},
                "mat": "skin",
                "mirror": true
            }
        }
    }"#;
    let dry_res = submit_ok(job_dry);
    // Top-level server dry-run envelope has status="planned", preview=<op output>
    let preview = dry_res.get("result").get("preview");
    for forbidden in ["status", "pass", "passed", "ok", "failed_checks"] {
        assert!(
            !preview.as_obj().contains_key(forbidden),
            "dry-run preview must not contain judgment field '{forbidden}'"
        );
    }

    let job_run = format!(
        r#"{{
            "op": "make-model",
            "output": {},
            "parts": {{
                "head_proxy": {{"sphere": {{"r": "10cm", "segs": 32, "rings": 24}}, "mat": "skin"}},
                "ear.L": {{
                    "sphere": {{"r": "2cm", "segs": 24, "rings": 16}},
                    "attach": {{"to": "head_proxy.left", "own": "right", "gap": "0.8cm"}},
                    "mat": "skin",
                    "mirror": true
                }}
            }}
        }}"#,
        json_quote(&glb.to_string_lossy())
    );
    let run_res = submit_ok(&job_run);
    let r = run_res.get("result");
    for forbidden in ["status", "pass", "passed", "ok", "failed_checks"] {
        assert!(
            !r.as_obj().contains_key(forbidden),
            "result must not contain judgment field '{forbidden}'"
        );
    }
    let contacts = r.get("contacts").as_arr();
    let ear_contact = contacts
        .iter()
        .find(|c| {
            let p = c.get("pair").as_arr();
            (p[0].as_str() == "ear.L" && p[1].as_str() == "head_proxy")
                || (p[0].as_str() == "head_proxy" && p[1].as_str() == "ear.L")
        })
        .expect("ear.L <-> head_proxy contact entry");
    let gap_cm = ear_contact.get("gap_cm").as_f64();
    assert!(
        (gap_cm - 0.8).abs() < 0.06,
        "expected ~0.8 cm measured gap, got {gap_cm} cm"
    );
}

#[test]
fn make_model_to_rig_e2e_batch_and_downstream_refs() {
    let tmp = TempDir::new("mm_rig_batch");
    let batch_file = tmp.path().join("batch.json");
    let root_dir = tmp.path().join("results");
    let batch_json = format!(
        r#"{{
            "op": "batch",
            "root_dir": {},
            "actions": [
                {{
                    "name": "hero_rig",
                    "version": "v1",
                    "steps": [
                        {{
                            "id": "m",
                            "op": "make-model",
                            "units": {{"H": "1.75m", "proportion": "real_7_5"}},
                            "parts": {{
                                "body": {{
                                    "skin": {{
                                        "radii": {{
                                            "head": "0.48hd",
                                            "neck": "0.24hd",
                                            "chest": "0.75hd",
                                            "pelvis": "0.70hd",
                                            "upper_arm.L": "0.24hd",
                                            "forearm.L": "0.20hd",
                                            "thigh.L": "0.34hd",
                                            "shin.L": "0.25hd"
                                        }},
                                        "voxel": "12mm"
                                    }},
                                    "mat": "skin"
                                }}
                            }}
                        }},
                        {{
                            "id": "rigged",
                            "op": "rig",
                            "model": "@m",
                            "landmark_space": "world",
                            "landmarks": "@m.result.rig.landmarks",
                            "binding": "euclidean"
                        }},
                        {{
                            "id": "info",
                            "op": "inspect",
                            "model": "@rigged",
                            "compact": true
                        }}
                    ]
                }}
            ]
        }}"#,
        json_quote(&root_dir.to_string_lossy())
    );
    fs::write(&batch_file, &batch_json).unwrap();

    let out = run_cli(
        &[
            "batch",
            "--standalone",
            "--json",
            &batch_file.to_string_lossy(),
        ],
        None,
        None,
    );
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(
        out.status.success(),
        "batch make-model -> rig failed:\nstdout: {stdout}\nstderr: {stderr}"
    );
    let rigged_glb = root_dir
        .join("hero_rig")
        .join("v1")
        .join("assets")
        .join("rigged.glb");
    assert!(rigged_glb.is_file(), "rigged.glb missing");
}

#[test]
fn determinism_and_partial_edit_cache_in_daemon() {
    let tmp = TempDir::new("mm_cache_det");
    let daemon = common::TestDaemon::start(None);
    let g1 = tmp.path().join("run1.glb");
    let g2 = tmp.path().join("run2.glb");
    let g3 = tmp.path().join("run3_leaf.glb");
    let g4 = tmp.path().join("run4_parent.glb");

    let make_job = |out_p: &std::path::Path, finial_r: &str, bowl_h: &str| -> String {
        format!(
            r#"{{
                "op": "make-model",
                "output": {},
                "parts": {{
                    "pedestal": {{"cyl": {{"r": "25cm", "h": "10cm"}}, "mat": "stone"}},
                    "pillar": {{
                        "cyl": {{"r": "10cm", "h": "40cm"}},
                        "attach": {{"to": "pedestal.top", "own": "bottom"}},
                        "mat": "stone"
                    }},
                    "bowl": {{
                        "cyl": {{"r": "14cm", "h": {}}},
                        "attach": {{"to": "pillar.top", "own": "bottom"}},
                        "mat": "iron_dark"
                    }},
                    "brim": {{
                        "torus": {{"r": "16cm", "tube": "1cm"}},
                        "attach": {{"to": "bowl.bottom", "own": "center"}},
                        "mat": "brass"
                    }},
                    "finial": {{
                        "sphere": {{"r": {}}},
                        "attach": {{"to": "bowl.top", "own": "bottom"}},
                        "mat": "gold"
                    }}
                }}
            }}"#,
            json_quote(&out_p.to_string_lossy()),
            json_quote(bowl_h),
            json_quote(finial_r),
        )
    };

    let run_daemon = |job: &str| -> common::json::Val {
        let out = daemon.submit(job, None);
        let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(
            out.status.success(),
            "daemon submit failed:\nstdout: {stdout}\nstderr: {stderr}"
        );
        parse_json(&stdout)
    };

    // 1. Cold run: all 5 parts recomputed
    let r1 = run_daemon(&make_job(&g1, "3cm", "12cm"));
    assert_eq!(
        r1.get("result").get("totals").get("recomputed").as_f64(),
        5.0
    );
    assert_eq!(r1.get("result").get("totals").get("cached").as_f64(), 0.0);

    // 2. Identical input -> 0 recomputed, 5 cached, AND 100% byte-identical GLB!
    let r2 = run_daemon(&make_job(&g2, "3cm", "12cm"));
    assert_eq!(
        r2.get("result").get("totals").get("recomputed").as_f64(),
        0.0
    );
    assert_eq!(r2.get("result").get("totals").get("cached").as_f64(), 5.0);
    assert_eq!(
        fs::read(&g1).unwrap(),
        fs::read(&g2).unwrap(),
        "GLB bytes must be 100% deterministic"
    );

    // 3. Edit leaf part `finial` only -> 1 recomputed (`finial`), 4 cached!
    let r3 = run_daemon(&make_job(&g3, "4.5cm", "12cm"));
    assert_eq!(
        r3.get("result").get("totals").get("recomputed").as_f64(),
        1.0
    );
    assert_eq!(r3.get("result").get("totals").get("cached").as_f64(), 4.0);

    // 4. Edit `bowl` height -> `bowl` changes + `finial` (attached to `bowl.top`, which moved!) + `brim` (attached to `bowl.bottom`, which moved!) = 3 recomputed, 2 cached (`pedestal`, `pillar`)!
    let r4 = run_daemon(&make_job(&g4, "4.5cm", "20cm"));
    assert_eq!(
        r4.get("result").get("totals").get("recomputed").as_f64(),
        3.0
    );
    assert_eq!(r4.get("result").get("totals").get("cached").as_f64(), 2.0);
}

#[test]
fn actionable_errors_and_hints_on_invalid_inputs() {
    // 1. Missing required height on cyl
    let e1 = submit_err(
        r#"{"op":"make-model","output":"a.glb","parts":{"p":{"cyl":{"r":"3cm"},"mat":"steel"}}}"#,
    );
    assert!(
        e1.get("hint").as_str().contains("\"h\""),
        "missing height hint: {:?}",
        e1
    );

    // 2. Unknown material name suggests closest vocabulary entry
    let e2 = submit_err(
        r#"{"op":"make-model","output":"a.glb","parts":{"p":{"box":{"size":[1,1,1]},"mat":"brss"}}}"#,
    );
    assert!(
        e2.get("hint").as_str().contains("brass"),
        "material typo hint: {:?}",
        e2
    );

    // 3. Unknown anchor lists available anchors on target part
    let e3 = submit_err(
        r#"{
            "op":"make-model","output":"a.glb",
            "parts":{
                "a":{"box":{"size":[1,1,1]},"mat":"steel"},
                "b":{"box":{"size":[1,1,1]},"attach":{"to":"a.nonexistent"},"mat":"brass"}
            }
        }"#,
    );
    assert!(
        e3.get("hint").as_str().contains("top") && e3.get("hint").as_str().contains("bottom"),
        "anchor list hint: {:?}",
        e3
    );

    // 4. Cyclic dependency prints cycle path
    let e4 = submit_err(
        r#"{
            "op":"make-model","output":"a.glb",
            "parts":{
                "a":{"box":{"size":[1,1,1]},"attach":{"to":"b.top"},"mat":"steel"},
                "b":{"box":{"size":[1,1,1]},"attach":{"to":"c.top"},"mat":"steel"},
                "c":{"box":{"size":[1,1,1]},"attach":{"to":"a.top"},"mat":"steel"}
            }
        }"#,
    );
    assert!(
        e4.get("hint").as_str().contains("a -> b -> c -> a"),
        "cycle path hint: {:?}",
        e4
    );

    // 5. Empty pattern produces error + hint
    let e5 = submit_err(
        r#"{
            "op":"make-model","output":"a.glb",
            "parts":{
                "coat":{"cyl":{"r":"20cm","h":"40cm"},"mat":"cloth"},
                "studs":{
                    "pattern":{"rows":{"on":"coat","from":"0m","to":"10cm","rows":2,"count_per_row":0}},
                    "item":{"sphere":{"r":"5mm"}},
                    "mat":"brass"
                }
            }
        }"#,
    );
    assert!(
        !e5.get("hint").as_str().is_empty(),
        "empty pattern hint: {:?}",
        e5
    );
}

#[test]
fn fifty_part_yi_sunsin_builds_under_one_second_in_release() {
    let tmp = TempDir::new("mm_yi_perf");
    let glb = tmp.path().join("yi_50parts.glb");
    // 52-part Admiral Yi Sun-sin assembly (including kit & mirror expansions!):
    // - 2-tier pedestal kit (2 parts)
    // - 5mm full-body SDF skin (1 part)
    // - Layered shells: coat (with front slit & flare), hem, belt, collar, boot.L/R, bracer.L/R (8 parts)
    // - Surface pattern: 7 rows of brass dujeong studs merged into 1 node (1 part)
    // - 3-tier mirrored shoulder pauldrons + 3-tier brass rims (12 parts)
    // - Chest mirror plate + rim + belt buckle + 2 sashes (5 parts)
    // - Head details: nose, eye.L/R, pupil.L/R, brow.L/R, mustache.L/R, beard_center, sideburn.L/R, ear.L/R, lips (15 parts)
    // - Joseon cheomju helmet: bowl, brim, band_low, band_high, crest, finial, plume, neck_flap (8 parts)
    // - Sword: scabbard, scabbard_chape, grip, guard, pommel (5 parts)
    // Total = 57 parts!
    let job = format!(
        r##"{{
            "op": "make-model",
            "output": {},
            "units": {{"H": "1.78m", "proportion": "real_7_5"}},
            "materials": {{
                "coat": {{"look": "lacquer_cloth", "srgb": "#7a1a14"}},
                "trim": {{"look": "navy_cloth", "srgb": "#0e1a3a"}},
                "brass": {{"look": "brass"}},
                "armor": {{"look": "iron_dark"}},
                "skin": {{"look": "skin", "srgb": "#b98463"}},
                "hair": {{"look": "hair", "srgb": "#16110e"}},
                "boot": {{"look": "leather_dark", "srgb": "#14100e"}},
                "tassel": {{"look": "silk", "srgb": "#a81414"}},
                "stone": {{"look": "stone"}}
            }},
            "skeleton": {{
                "preset": "humanoid",
                "pose": "a_pose",
                "ground_y": "12cm",
                "adjust": {{"chest": {{"width": "1.9hd"}}, "pelvis": {{"width": "1.6hd"}}}}
            }},
            "kits": {{
                "plinth": {{"kit": "pedestal_two_tier", "r": "46cm", "h": "7cm", "top_h_scale": 0.7142857, "mat": "stone"}}
            }},
            "parts": {{
                "plinth_low": {{"at": {{"pos": [0, 0, 0], "own": "bottom"}}}},
                "body": {{
                    "skin": {{
                        "radii": {{
                            "head": "0.48hd", "neck": "0.28hd", "chest": "0.82hd", "spine": "0.74hd", "pelvis": "0.76hd",
                            "upper_arm.L": "0.28hd", "forearm.L": "0.24hd", "hand.L": "0.18hd",
                            "thigh.L": "0.38hd", "shin.L": "0.27hd", "foot.L": "0.20hd"
                        }},
                        "blend": "0.12hd",
                        "voxel": "5mm"
                    }},
                    "mat": "skin",
                    "mirror": true
                }},
                "coat": {{
                    "shell": {{
                        "of": "body", "from": "neck", "to": "shin.L@0.45",
                        "offset": "1.4cm", "thickness": "6mm",
                        "flare": {{"at": "end", "scale": 1.28}},
                        "openings": [{{"dir": "front", "width": "4.5cm", "from": "shin.L@0.45", "to": "pelvis"}}],
                        "voxel": "7mm"
                    }},
                    "mat": "coat", "deform": "cloth"
                }},
                "hem": {{
                    "shell": {{"of": "coat", "from": "coat.end@-4.5cm", "to": "coat.end", "offset": "2mm", "thickness": "4mm", "voxel": "7mm"}},
                    "mat": "trim", "deform": "cloth"
                }},
                "belt": {{
                    "shell": {{"of": "coat", "from": "pelvis@0.15", "to": "pelvis@0.65", "offset": "3mm", "thickness": "5mm", "voxel": "7mm"}},
                    "mat": "boot", "deform": "cloth"
                }},
                "collar": {{
                    "torus": {{"r": "0.36hd", "tube": "1.2cm"}},
                    "attach": {{"to": "neck.center", "own": "center"}},
                    "mat": "trim"
                }},
                "boot.L": {{
                    "shell": {{"of": "body", "from": "foot.L", "to": "shin.L@0.55", "offset": "5mm", "thickness": "5mm", "voxel": "7mm"}},
                    "mat": "boot", "mirror": true
                }},
                "bracer.L": {{
                    "shell": {{"of": "body", "from": "forearm.L@0.35", "to": "hand.L", "offset": "4mm", "thickness": "4mm", "voxel": "7mm"}},
                    "mat": "boot", "mirror": true
                }},
                "studs": {{
                    "pattern": {{
                        "rows": {{"on": "coat", "from": "pelvis@-0.6hd", "to": "chest@0.7", "rows": 7, "spacing": "4.8cm", "sink": 0.35}}
                    }},
                    "item": {{"sphere": {{"r": "8mm", "segs": 10, "rings": 6}}}},
                    "mat": "brass"
                }},
                "pauldron1.L": {{
                    "sphere": {{"r": "0.56hd", "scale": [1.05, 0.65, 0.95], "segs": 20, "rings": 12}},
                    "slice": "upper_half",
                    "attach": {{"to": "upper_arm.L.head", "own": "center", "gap": "1cm"}},
                    "align": {{"up": "out"}},
                    "mat": "armor", "deform": "rigid", "mirror": true
                }},
                "pauldron2.L": {{
                    "sphere": {{"r": "0.50hd", "scale": [1.0, 0.62, 0.90], "segs": 20, "rings": 12}},
                    "slice": "upper_half",
                    "attach": {{"to": "upper_arm.L@0.28", "own": "center", "gap": "1cm"}},
                    "align": {{"up": "out"}},
                    "mat": "armor", "deform": "rigid", "mirror": true
                }},
                "pauldron3.L": {{
                    "sphere": {{"r": "0.44hd", "scale": [0.96, 0.60, 0.86], "segs": 20, "rings": 12}},
                    "slice": "upper_half",
                    "attach": {{"to": "upper_arm.L@0.52", "own": "center", "gap": "1cm"}},
                    "align": {{"up": "out"}},
                    "mat": "armor", "deform": "rigid", "mirror": true
                }},
                "pauldron1_rim.L": {{
                    "torus": {{"r": "0.55hd", "tube": "4mm", "segs": 20, "tube_segs": 8}},
                    "attach": {{"to": "pauldron1.L.center", "own": "center"}},
                    "align": {{"up": "out"}},
                    "mat": "brass", "mirror": true
                }},
                "pauldron2_rim.L": {{
                    "torus": {{"r": "0.49hd", "tube": "4mm", "segs": 20, "tube_segs": 8}},
                    "attach": {{"to": "pauldron2.L.center", "own": "center"}},
                    "align": {{"up": "out"}},
                    "mat": "brass", "mirror": true
                }},
                "pauldron3_rim.L": {{
                    "torus": {{"r": "0.43hd", "tube": "3.5mm", "segs": 20, "tube_segs": 8}},
                    "attach": {{"to": "pauldron3.L.center", "own": "center"}},
                    "align": {{"up": "out"}},
                    "mat": "brass", "mirror": true
                }},
                "mirror_plate": {{
                    "cyl": {{"r": "6.2cm", "h": "1.4cm", "axis": "front", "segs": 24}},
                    "on": {{"surface": "coat", "near": "chest.front", "sink": "3mm"}},
                    "mat": "armor"
                }},
                "mirror_rim": {{
                    "torus": {{"r": "6.3cm", "tube": "5mm", "axis": "front", "segs": 24, "tube_segs": 8}},
                    "attach": {{"to": "mirror_plate.front", "own": "center"}},
                    "mat": "brass"
                }},
                "buckle": {{
                    "box": {{"size": ["6cm", "5cm", "1.6cm"], "bevel": "3mm"}},
                    "on": {{"surface": "belt", "near": "pelvis.front", "sink": "3mm"}},
                    "mat": "brass"
                }},
                "sash.L": {{
                    "box": {{"size": ["4.5cm", "28cm", "1.4cm"], "bevel": "3mm"}},
                    "attach": {{"to": "buckle.bottom", "own": "top", "offset": ["3.5cm", 0, "4mm"]}},
                    "mat": "trim", "mirror": true
                }},
                "nose": {{
                    "cone": {{"r": "1.6cm", "r_top": "5mm", "h": "4.2cm", "axis": "front", "segs": 14}},
                    "attach": {{"to": "head.front", "own": "center", "offset": [0, "-1cm", "-1cm"]}},
                    "mat": "skin"
                }},
                "ear.L": {{
                    "sphere": {{"r": "1.8cm", "scale": [0.45, 1.1, 0.7], "segs": 12, "rings": 8}},
                    "attach": {{"to": "head.left", "own": "center", "offset": ["-4mm", "-1cm", "-1cm"]}},
                    "mat": "skin", "mirror": true
                }},
                "eye.L": {{
                    "sphere": {{"r": "9mm", "scale": [1.3, 0.75, 0.7], "segs": 12, "rings": 8}},
                    "attach": {{"to": "head.front", "own": "center", "offset": ["3.4cm", "1.2cm", "-1.4cm"]}},
                    "mat": "ivory", "mirror": true
                }},
                "pupil.L": {{
                    "sphere": {{"r": "5mm", "segs": 10, "rings": 6}},
                    "attach": {{"to": "eye.L.front", "own": "center", "gap": "-2mm"}},
                    "mat": "hair", "mirror": true
                }},
                "brow.L": {{
                    "box": {{"size": ["3.4cm", "6mm", "8mm"], "bevel": "2mm"}},
                    "attach": {{"to": "eye.L.top", "own": "bottom", "gap": "3mm"}},
                    "rot_deg": [0, 0, -8],
                    "mat": "hair", "mirror": true
                }},
                "lips": {{
                    "box": {{"size": ["3.6cm", "9mm", "1cm"], "bevel": "3mm"}},
                    "attach": {{"to": "nose.bottom", "own": "top", "offset": [0, "-6mm", "-1cm"]}},
                    "mat": "coat"
                }},
                "mustache.L": {{
                    "tube": {{
                        "path": [["4mm", 0, 0], ["3.2cm", "-6mm", "-2mm"], ["6.4cm", "-2.8cm", "-8mm"]],
                        "r_start": "7mm", "r_end": "2.5mm", "segs": 10
                    }},
                    "attach": {{"to": "nose.bottom", "own": "origin", "offset": [0, "-2mm", "-8mm"]}},
                    "mat": "hair", "mirror": true
                }},
                "beard": {{
                    "cone": {{"r": "3.8cm", "r_top": "6mm", "h": "14cm", "segs": 16}},
                    "rot_deg": [180, 0, 0],
                    "attach": {{"to": "lips.bottom", "own": "bottom", "offset": [0, "-1cm", "-1.2cm"]}},
                    "mat": "hair"
                }},
                "sideburn.L": {{
                    "box": {{"size": ["1.2cm", "7cm", "2.2cm"], "bevel": "4mm"}},
                    "attach": {{"to": "ear.L.front", "own": "center", "offset": ["-4mm", "-2cm", "1cm"]}},
                    "mat": "hair", "mirror": true
                }},
                "helmet_bowl": {{
                    "revolve": {{
                        "profile": [[0, "0.0hd"], ["0.56hd", "0.0hd"], ["0.52hd", "0.34hd"], ["0.28hd", "0.58hd"], [0, "0.66hd"]],
                        "segs": 32
                    }},
                    "attach": {{"to": "head.top", "own": "bottom", "gap": "-0.24hd"}},
                    "mat": "armor"
                }},
                "helmet_brim": {{
                    "torus": {{"r": "0.60hd", "tube": "7mm", "segs": 32, "tube_segs": 10}},
                    "attach": {{"to": "helmet_bowl.bottom", "own": "center"}},
                    "mat": "brass"
                }},
                "helmet_band_mid": {{
                    "torus": {{"r": "0.46hd", "tube": "5mm", "segs": 28, "tube_segs": 8}},
                    "attach": {{"to": "helmet_bowl.center", "own": "center"}},
                    "mat": "brass"
                }},
                "helmet_crest": {{
                    "box": {{"size": ["1.8cm", "9cm", "1.4cm"], "bevel": "3mm"}},
                    "attach": {{"to": "helmet_bowl.front", "own": "center", "gap": "2mm"}},
                    "mat": "brass"
                }},
                "finial": {{
                    "revolve": {{
                        "profile": [[0, 0], ["2.2cm", "1.5cm"], ["8mm", "11cm"], ["1.6cm", "13cm"], [0, "14.5cm"]],
                        "segs": 20
                    }},
                    "attach": {{"to": "helmet_bowl.top", "own": "bottom"}},
                    "mat": "brass"
                }},
                "plume": {{
                    "revolve": {{
                        "profile": [[0, 0], ["4.8cm", "2cm"], ["3.6cm", "8cm"], [0, "11cm"]],
                        "segs": 18
                    }},
                    "attach": {{"to": "finial.top", "own": "top", "gap": "-2cm"}},
                    "mat": "tassel"
                }},
                "helmet_flap": {{
                    "revolve": {{
                        "profile": [["0.54hd", "-18cm"], ["0.62hd", "-18cm"], ["0.56hd", "0cm"], ["0.50hd", "0cm"]],
                        "angle_deg": 230,
                        "segs": 28
                    }},
                    "rot_deg": [0, 165, 0],
                    "attach": {{"to": "helmet_bowl.bottom", "own": "top"}},
                    "mat": "trim"
                }},
                "sword_grip": {{
                    "cyl": {{"r": "1.8cm", "h": "22cm", "segs": 16}},
                    "attach": {{"to": "hand.R.grip", "own": "center"}},
                    "align": {{"up": "up"}},
                    "mat": "coat"
                }},
                "sword_guard": {{
                    "cyl": {{"r": "5.2cm", "h": "1.8cm", "segs": 24}},
                    "attach": {{"to": "sword_grip.bottom", "own": "top"}},
                    "mat": "brass"
                }},
                "sword_pommel": {{
                    "sphere": {{"r": "2.6cm", "segs": 16, "rings": 12}},
                    "attach": {{"to": "sword_grip.top", "own": "bottom"}},
                    "mat": "brass"
                }},
                "sword_scabbard": {{
                    "loft": {{
                        "along": "up",
                        "sections": [["-82cm", "ellipse 4.2cm 2.4cm"], ["0cm", "ellipse 4.8cm 2.8cm"]]
                    }},
                    "attach": {{"to": "sword_guard.bottom", "own": "top"}},
                    "mat": "lacquer"
                }},
                "sword_chape": {{
                    "box": {{"size": ["4.8cm", "6cm", "3.0cm"], "bevel": "4mm"}},
                    "attach": {{"to": "sword_scabbard.bottom", "own": "bottom"}},
                    "mat": "brass"
                }}
            }}
        }}"##,
        json_quote(&glb.to_string_lossy())
    );

    // This job builds a GLB only. Keep GPU and video encoder warm-up out of its timed CPU work.
    let daemon = common::TestDaemon::configured(
        None,
        None,
        &[("FORMFRAME_RENDERER", std::ffi::OsStr::new("cpu"))],
    );
    let t0 = Instant::now();
    let out = daemon.submit(&job, None);
    let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(
        out.status.success(),
        "50-part Yi Sun-sin failed:\nstdout: {stdout}\nstderr: {stderr}"
    );
    let parsed = parse_json(&stdout);
    let wall_ms = parsed.get("metrics").get("wall_s").as_f64() * 1000.0;
    let total_parts = parsed.get("result").get("totals").get("parts").as_f64() as usize;
    let total_tris = parsed.get("result").get("totals").get("tris").as_f64() as usize;
    println!(
        "50+ part Yi Sun-sin ({total_parts} parts, {total_tris} tris): engine wall = {wall_ms:.1} ms, client roundtrip = {elapsed_ms:.1} ms"
    );
    assert!(total_parts >= 50, "expected >= 50 parts, got {total_parts}");
    if !cfg!(debug_assertions) {
        assert!(
            wall_ms < 1000.0,
            "50-part Yi Sun-sin exceeded 1,000 ms target in release: {wall_ms:.1} ms"
        );
    }
}

fn script_job(script: &str) -> String {
    format!(
        r#"{{"op": "make-model", "script": {}, "dry_run": true}}"#,
        json_quote(script)
    )
}

/// Dry-run report of an inline `.mm` script: per-part `bbox` and `alerts`.
fn eval_mm(script: &str) -> common::json::Val {
    submit_ok(&script_job(script))
        .get("result")
        .get("preview")
        .clone()
}

fn bbox_of(rep: &common::json::Val, part: &str) -> ([f64; 3], [f64; 3]) {
    let bb = rep.get("parts").get(part).get("bbox");
    let corner = |k: &str| {
        let a = bb.get(k).as_arr();
        [a[0].as_f64(), a[1].as_f64(), a[2].as_f64()]
    };
    (corner("min"), corner("max"))
}

fn center_of(rep: &common::json::Val, part: &str) -> [f64; 3] {
    let (lo, hi) = bbox_of(rep, part);
    [0, 1, 2].map(|i| (lo[i] + hi[i]) * 0.5)
}

fn near(a: [f64; 3], b: [f64; 3], tol: f64) -> bool {
    a.iter().zip(&b).all(|(x, y)| (x - y).abs() <= tol)
}

#[test]
fn script_dimensions_follow_named_parameters_and_default_axes() {
    let rep = eval_mm(
        r#"
cone_named = cone(r_bottom=0.5, r_top=0.05, h=1)
cone_pos = cone(0.5, 0.05, 1)
cone_mixed = cone(0.5, 0.05, h=1)
tile = extrude(rect2d(2,1), 0.25)
tile_y = extrude(rect2d(2,1), 0.25, axis="y")
panel = extrude(poly2d=rect2d(2,1), from_v=-0.25, to_v=0.5)
panel_cm = extrude(rect2d(2,1), "-25cm", "50cm")
back = box(2,4,6) | move(0,7,12) | align_z0()
loop_pos = torus(1,0.05,90,16,8,"back")
loop_kw = torus(1,0.05,90,16,8,facing="back")
arc_pos = revolve([(1,0),(1,2)],16,90,"back")
arc_kw = revolve([(1,0),(1,2)],16,90,facing="back")
"#,
    );
    let bb = |name| bbox_of(&rep, name);
    assert_eq!(bb("cone_named"), ([-0.5; 3], [0.5; 3]));
    assert_eq!(bb("cone_named"), bb("cone_pos"));
    assert_eq!(bb("cone_mixed"), bb("cone_pos"));
    assert_eq!(bb("tile").1, [1.0, 0.5, 0.125]);
    assert_eq!(bb("tile_y").1, [1.0, 0.125, 0.5]);
    assert_eq!(bb("panel"), ([-1.0, -0.5, -0.25], [1.0, 0.5, 0.5]));
    assert_eq!(bb("panel"), bb("panel_cm"));
    assert_eq!(bb("back"), ([-1.0, 5.0, 0.0], [1.0, 9.0, 6.0]));
    assert_eq!(bb("loop_pos"), bb("loop_kw"));
    assert_eq!(bb("arc_pos"), bb("arc_kw"));
    assert!(bb("loop_pos").1[2] < 0.0 && bb("arc_pos").0[2] < 0.0);
}

#[test]
fn script_pivots_preserve_part_geometry_and_shift_the_scene_once() {
    let tmp = TempDir::new("mm_pivot");
    let path = tmp.path().join("part.glb");
    let script = json_quote(
        "tile = box(2,4,6) | set_pivot(0,2,3) | move(0,7,12)\nset_landmark('tip',tile.top)",
    );
    let report = submit_ok(&format!(
        r#"{{"op":"make-model","script":{script},"pivot":"tile.center","output":{}}}"#,
        json_quote(&path.to_string_lossy())
    ));
    let result = report.get("result");
    assert_eq!(center_of(result, "tile"), [0.0; 3]);
    assert_eq!(
        result.get("rig").get("landmarks").get("tip"),
        &parse_json("[0,2,0]")
    );
    let (doc, bin) = read_glb(&path);
    let node = &doc.get("nodes").as_arr()[0];
    assert_eq!(node.get("translation"), &parse_json("[0,2,3]"));
    let prim = &doc.get("meshes").as_arr()[0].get("primitives").as_arr()[0];
    let pos = accessor(
        &doc,
        &bin,
        prim.get("attributes").get("POSITION").as_f64() as usize,
    );
    let min = [0, 1, 2].map(|i| pos.iter().map(|v| v[i]).fold(f64::INFINITY, f64::min));
    assert_eq!(min, [-1.0, -4.0, -6.0]);
    let plan = |pivot| {
        format!(r#"{{"op":"make-model","script":{script},"pivot":"{pivot}","dry_run":true}}"#)
    };
    let positioned = submit_ok(&plan("tile@0.25"));
    assert_eq!(
        center_of(positioned.get("result").get("preview"), "tile"),
        [0.0, 1.0, 0.0]
    );
    for invalid in ["tile.missing", "missing.top", "tile@1.5"] {
        assert!(
            submit_err(&plan(invalid))
                .get("error")
                .as_str()
                .contains("pivot")
        );
    }
    let shifted = eval_mm("tile = box(2,4,6)\nset_pivot(0,2,3)");
    assert_eq!(center_of(&shifted, "tile"), [0.0, -2.0, -3.0]);
}

#[test]
fn script_landmarks_can_place_a_mesh_and_retain_explicit_overrides() {
    let rep = eval_mm(
        r#"
set_landmark("wrist.R", (0,1,0))
joints = humanoid_landmarks(H=2)
tile = box(1,1,1) | move(joints["pelvis"])
rail = sweep(section=rect2d(0.1,0.1), path=[(0,0,0),(0,1,0)])
"#,
    );
    assert_eq!(center_of(&rep, "tile"), [0.0, 1.06, 0.0]);
    assert_eq!(
        rep.get("rig").get("landmarks").get("wrist.R"),
        &parse_json("[0,1,0]")
    );
    assert_eq!(bbox_of(&rep, "rail").1[1], 1.0);
}

#[test]
fn dry_script_never_writes_previews_but_eval_can_preview_without_a_glb() {
    let tmp = TempDir::new("mm_preview_plan");
    let png = tmp.path().join("quad.png");
    let script = "tile = box(2,4,6)";
    let response = submit_ok(&format!(
        r#"{{"op":"make-model","script":{},"preview":{},"dry_run":true}}"#,
        json_quote(script),
        json_quote(&png.to_string_lossy())
    ));
    assert_eq!(response.get("result").get("status").as_str(), "planned");
    assert!(!png.exists());
    fs::write(tmp.path().join("tile.mm"), script).unwrap();
    for flag in [
        "--preview",
        "--shot",
        "--pipe",
        "--preset",
        "--renderer",
        "-o",
    ] {
        let bad = run_cli(
            &[
                "make-model",
                "eval",
                "tile.mm",
                "-o",
                "tile.glb",
                flag,
                "--dry-run",
            ],
            None,
            Some(tmp.path()),
        );
        assert!(!bad.status.success(), "{flag}: {bad:?}");
        assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 1, "{flag}");
    }
    let mut args = vec![
        "make-model",
        "eval",
        "tile.mm",
        "--preview",
        "quad.png",
        "--dry-run",
    ];
    let dry = run_cli(&args, None, Some(tmp.path()));
    assert!(dry.status.success() && !png.exists(), "{dry:?}");
    args.pop();
    let real = run_cli(&args, None, Some(tmp.path()));
    assert!(real.status.success() && png.is_file(), "{real:?}");
}

#[test]
fn snap_to_slides_only_along_dir_onto_the_target_surface() {
    // Slab faces: front z = 0.10, +X x = 0.20. Default sink 2 mm, so a r = 1 cm pin centers 8 mm out.
    let rep = eval_mm(
        r#"
slab = box(0.4, 0.4, 0.2) | move(0, 1.0, 0) | mat("stone")
pin = sphere(0.01) | move(0.07, 1.05, 0.5) | snap_to(slab, dir="front") | mat("brass")
pin_inside = sphere(0.01) | move(-0.05, 0.9, -0.03) | snap_to(slab, dir="front") | mat("brass")
stud_front = sphere(0.01) | move(0, 1.0, 0.5) | snap_to(slab) | mat("brass")
stud_side = sphere(0.01) | move(0.6, 1.0, 0) | snap_to(slab) | mat("brass")
head = sphere(0.1, scale=(0.86, 1.06, 0.94), segs=96, rings=64) | move(0, 1.6, 0) | mat("skin")
eye_L = sphere(0.012) | move(0.035, 1.62, 0.2) | snap_to(head, dir="front") | mat("hair")
eye_R = sphere(0.012) | move(-0.035, 1.62, 0.2) | snap_to(head, dir="front") | mat("hair")
"#,
    );
    for (part, want) in [
        ("pin", [0.07, 1.05, 0.108]),
        ("pin_inside", [-0.05, 0.9, 0.108]),
        ("stud_front", [0.0, 1.0, 0.108]),
        ("stud_side", [0.208, 1.0, 0.0]),
    ] {
        let got = center_of(&rep, part);
        assert!(
            near(got, want, 1e-4),
            "{part}: center {got:?}, want {want:?}"
        );
    }
    // Eyes keep their X/Y and sit in the ellipsoid head (semi-axes 8.6, 10.6, 9.4 cm): the back
    // reaches behind the head surface on the eye's own line (touching), the center stays in front.
    for (eye, x) in [("eye_L", 0.035), ("eye_R", -0.035)] {
        let c = center_of(&rep, eye);
        assert!(
            near([c[0], c[1], 0.0], [x, 1.62, 0.0], 1e-4),
            "{eye} drifted to {c:?}"
        );
        let (lo, _) = bbox_of(&rep, eye);
        let surface_z = 0.094 * (1.0 - (x / 0.086_f64).powi(2) - (0.02 / 0.106_f64).powi(2)).sqrt();
        assert!(
            lo[2] < surface_z && c[2] > surface_z,
            "{eye} z {}..{} vs head surface z {surface_z}",
            lo[2],
            c[2]
        );
    }
    let buried = rep.get("alerts").get("completely_buried");
    assert!(
        buried.as_arr_or_empty().is_empty(),
        "completely_buried: {buried:?}"
    );
}

#[test]
fn snap_to_stops_at_first_touch_then_sinks_sink_further_along_dir() {
    // slab: 2 cm thick, tilted 30 deg about X around (0, 1, 0), so its front face normal n has
    // n.z = cos30 and the face is the plane n.(p - (0, 1, 0)) = 0.01. Default sink 2 mm along dir.
    let rep = eval_mm(
        r#"
slab = box(0.4, 0.4, 0.02) | rot_x(30) | move(0, 1.0, 0) | mat("stone")
cube = box(0.02, 0.02, 0.02) | move(0.05, 1.0, 0.5) | snap_to(slab, dir="front") | mat("brass")
tile = box(0.03, 0.01, 0.03) | move(-0.05, 1.0, 0.5) | snap_to(slab, dir="front", align_normal=True) | mat("brass")
knob = sphere(0.02) | move(0, 0.5, 0) | mat("steel")
plate = box(0.2, 0.2, 0.01) | move(0, 0.5, 0.3) | snap_to(knob, dir="front") | mat("brass")
ball = sphere(0.1, segs=96, rings=64) | move(1, 1.6, 0) | mat("skin")
eye = sphere(0.012) | move(1.05, 1.62, 0.3) | snap_to(ball, dir="front") | mat("hair")
"#,
    );
    let (sin30, cos30) = (0.5, 0.75_f64.sqrt());
    // At y = 1 a center at distance d in front of the face sits at z = (0.01 + d) / cos30. First
    // touch: the cube's corner (d = 1 cm * (sin30 + cos30)), the aligned tile's back face
    // (d = half thickness 5 mm); sinking 2 mm along z then takes 2 mm * cos30 off d.
    for (part, x, d) in [
        ("cube", 0.05, 0.01 * (sin30 + cos30)),
        ("tile", -0.05, 0.005),
    ] {
        let want = [x, 1.0, (0.01 + d - 0.002 * cos30) / cos30];
        let got = center_of(&rep, part);
        assert!(
            near(got, want, 2e-5),
            "{part}: center {got:?}, want {want:?}"
        );
    }
    // The plate's corners miss the knob: its flat back still stops on the knob's front, 2 mm in.
    // (Report bboxes are rounded to 10 um.)
    let (_, knob_hi) = bbox_of(&rep, "knob");
    let (plate_lo, _) = bbox_of(&rep, "plate");
    let plate_c = center_of(&rep, "plate");
    assert!(
        near(plate_c, [0.0, 0.5, plate_c[2]], 2e-5)
            && (plate_lo[2] - (knob_hi[2] - 0.002)).abs() < 2e-5,
        "plate center {plate_c:?}, back z {} vs knob front z {}",
        plate_lo[2],
        knob_hi[2]
    );
    // Sphere on sphere: first touch when the centers are R + r apart, then 2 mm along z.
    let want_z = ((0.1_f64 + 0.012).powi(2) - 0.05_f64.powi(2) - 0.02_f64.powi(2)).sqrt() - 0.002;
    let eye = center_of(&rep, "eye");
    assert!(
        near(eye, [1.05, 1.62, want_z], 2e-4),
        "eye center {eye:?}, want z {want_z}"
    );
}

#[test]
fn snap_to_errors_when_its_line_misses_the_target() {
    let e = submit_err(&script_job(
        "slab = box(0.4, 0.4, 0.2) | mat(\"stone\")\npin = sphere(0.01) | move(0.5, 0, 0.5) | snap_to(slab, dir=\"front\") | mat(\"brass\")\n",
    ));
    assert!(e.get("error").as_str().contains("snap_to"), "{e:?}");
}

#[test]
fn aim_rotates_about_the_origin_and_never_moves_the_part() {
    // ring axis +Y (h = 3 cm, r = 5 cm); aim((0, 1, 0), (1, 0, 0)) lays that axis along +X.
    let rep = eval_mm(
        r#"
cuff = ring(0.05, 0.04, 0.03) | aim((0, 1, 0), (1, 0, 0)) | mat("gold")
guard = ring(0.05, 0.04, 0.03) | aim((0, 1, 0), (1, 0, 0)) | move(0.4, 0.7, 0.0) | mat("gold")
"#,
    );
    for (part, c) in [("cuff", [0.0, 0.0, 0.0]), ("guard", [0.4, 0.7, 0.0])] {
        let (lo, hi) = bbox_of(&rep, part);
        let half = [0.015, 0.05, 0.05];
        assert!(
            near(lo, [0, 1, 2].map(|i| c[i] - half[i]), 1e-4)
                && near(hi, [0, 1, 2].map(|i| c[i] + half[i]), 1e-4),
            "{part}: bbox {lo:?}..{hi:?}"
        );
    }
}

#[test]
fn capsules_are_closed_two_manifold_meshes() {
    let rep = eval_mm(
        r#"
hilt = capsule((0.195, 1.08, 0.135), (0.17, 1.22, 0.21), 0.016) | mat("leather")
scabbard = capsule((0.20, 1.05, 0.12), (0.32, 0.30, -0.20), 0.022, 0.018) | mat("leather")
limb = capsule_chain([(0, 0, 0, 0.03), (0, 0.3, 0.1, 0.02)]) | mat("skin")
rod = capsule((0, 0, 0), (0, 1, 0), 0.1, 0.05) | move(1, 0, 0) | mat("steel")
"#,
    );
    let alerts = rep.get("alerts");
    for key in ["non_manifold_parts", "open_edge_parts"] {
        assert_eq!(
            *alerts.get(key),
            common::json::Val::Null,
            "{key}: {alerts:?}"
        );
    }
    // Hemispherical caps end ra below `a` and rb above `b`.
    let (lo, hi) = bbox_of(&rep, "rod");
    assert!(
        near(lo, [0.9, -0.1, -0.1], 1e-4) && near(hi, [1.1, 1.05, 0.1], 1e-4),
        "rod bbox {lo:?}..{hi:?}"
    );
}

/// GLB JSON chunk and BIN chunk.
fn read_glb(path: &std::path::Path) -> (common::json::Val, Vec<u8>) {
    let bytes = fs::read(path).unwrap();
    assert_eq!(&bytes[..4], b"glTF");
    let json_len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let doc = parse_json(std::str::from_utf8(&bytes[20..20 + json_len]).unwrap());
    (doc, bytes[20 + json_len + 8..].to_vec())
}

/// Accessor `i` as rows of `f64` (float, u16 and u32 components).
fn accessor(doc: &common::json::Val, bin: &[u8], i: usize) -> Vec<Vec<f64>> {
    let a = &doc.get("accessors").as_arr()[i];
    let view = &doc.get("bufferViews").as_arr()[a.get("bufferView").as_f64() as usize];
    let offset = |v: &common::json::Val| match v.get("byteOffset") {
        common::json::Val::Num(n) => *n as usize,
        _ => 0,
    };
    let n = match a.get("type").as_str() {
        "SCALAR" => 1,
        "VEC2" => 2,
        "VEC3" => 3,
        t => panic!("unexpected accessor type {t}"),
    };
    let size = if a.get("componentType").as_f64() as u32 == 5123 {
        2
    } else {
        4
    };
    let stride = match view.get("byteStride") {
        common::json::Val::Num(s) => *s as usize,
        _ => n * size,
    };
    let start = offset(view) + offset(a);
    (0..a.get("count").as_f64() as usize)
        .map(|row| {
            (0..n)
                .map(|k| {
                    let at = start + row * stride + k * size;
                    match a.get("componentType").as_f64() as u32 {
                        5126 => f32::from_le_bytes(bin[at..at + 4].try_into().unwrap()) as f64,
                        5125 => u32::from_le_bytes(bin[at..at + 4].try_into().unwrap()) as f64,
                        5123 => u16::from_le_bytes(bin[at..at + 2].try_into().unwrap()) as f64,
                        c => panic!("unexpected component type {c}"),
                    }
                })
                .collect()
        })
        .collect()
}

/// Photo-role UVs repeat or leave 0..1, so one baked atlas would smear them: refused in a dry run
/// and before the preview or GLB is written.
#[test]
fn edge_wear_refuses_repeating_photo_uvs_before_writing() {
    let tmp = TempDir::new("mm_wear_photo");
    let out = tmp.path().join("slab.glb");
    let preview = tmp.path().join("slab.png");
    let job = |extra: &str| {
        format!(
            r##"{{"op":"make-model","script":"slab = box(0.6, 3, 0.3) | mat(\"slab\", color=\"#808080\", role=\"rock\")","output":{},"preview":{}{extra}}}"##,
            json_quote(&out.to_string_lossy()),
            json_quote(&preview.to_string_lossy())
        )
    };
    for extra in [
        r#","edge_wear":0.6"#,
        r#","wear":0.6,"dry_run":true"#,
        // the role keeps its metric UVs without the photo maps
        r#","edge_wear":0.6,"photo_materials":"off""#,
    ] {
        let e = submit_err(&job(extra));
        assert!(
            e.get("error").as_str().contains("edge_wear"),
            "{extra}: {e:?}"
        );
        assert!(!out.exists() && !preview.exists(), "{extra} left files");
    }
    submit_ok(&job(r#","edge_wear":0,"dry_run":true"#));
}

#[test]
fn shot_camera_is_checked_before_the_model_is_built() {
    let tmp = TempDir::new("mm_shot_camera");
    let out = tmp.path().join("cube.glb");
    let job = |camera: &str, extra: &str| {
        format!(
            r#"{{"op":"make-model","script":"cube = box(1, 1, 1)","output":{},"shot":{},"shot_camera":{camera}{extra}}}"#,
            json_quote(&out.to_string_lossy()),
            json_quote(&tmp.path().join("cube.png").to_string_lossy())
        )
    };
    let e = submit_err(&job(r#"{"fov":30}"#, ""));
    let message = e.get("error").as_str();
    assert!(
        message.contains("make-model.shot_camera") && message.contains("'fov'"),
        "{message}"
    );
    assert!(!out.exists(), "a refused camera left a GLB");
    submit_ok(&job(
        r#"{"pos":[2,2,4],"target":[0,0,0],"fov_deg":30}"#,
        r#","dry_run":true"#,
    ));
}

/// `--wear` adds highlights on creases only:the faces keep the material colour, also where a
/// part's UVs overlap (a CSG union of a thin rod and a block), and a `capsule_chain` faces
/// outward (an inside-out part bakes and renders black).
#[test]
fn edge_wear_keeps_face_colours_and_capsule_chains_face_outward() {
    let tmp = TempDir::new("mm_wear");
    let script = tmp.path().join("wear.mm");
    let out = tmp.path().join("wear.glb");
    fs::write(
        &script,
        "slab = box(0.6, 0.4, 0.3) | mat(\"slab\", color=\"#a31c18\", roughness=0.7)\n\
         arm = capsule_chain([(0.6, 0.0, 0.0, 0.06), (0.6, 0.3, 0.05, 0.05), (0.6, 0.6, 0.0, 0.04)]) \
         | mat(\"sleeve\", color=\"#a31c18\", roughness=0.7)\n\
         _rod = box(0.001, 0.001, 0.6) | move(-0.6, 0, 0)\n\
         _block = box(0.4, 0.4, 0.4) | move(-1.0, 0, 0)\n\
         plate = union_all([_rod, _block]) | mat(\"plate\", color=\"#a31c18\", roughness=0.7)\n",
    )
    .unwrap();
    submit_ok(&format!(
        r#"{{"op":"make-model","script_file":{},"output":{},"edge_wear":0.6}}"#,
        json_quote(&script.to_string_lossy()),
        json_quote(&out.to_string_lossy())
    ));
    let (doc, bin) = read_glb(&out);
    let material = [0xa3, 0x1c, 0x18];
    let meshes = doc
        .get("nodes")
        .as_arr()
        .iter()
        .filter(|n| *n.get("mesh") != common::json::Val::Null);
    for node in meshes {
        let name = node.get("name").as_str();
        let prim = &doc.get("meshes").as_arr()[node.get("mesh").as_f64() as usize]
            .get("primitives")
            .as_arr()[0];
        let attr = |k: &str| accessor(&doc, &bin, prim.get("attributes").get(k).as_f64() as usize);
        let (pos, uv) = (attr("POSITION"), attr("TEXCOORD_0"));
        let tris: Vec<[usize; 3]> = accessor(&doc, &bin, prim.get("indices").as_f64() as usize)
            .chunks(3)
            .map(|t| [t[0][0] as usize, t[1][0] as usize, t[2][0] as usize])
            .collect();
        let volume: f64 = tris
            .iter()
            .map(|t| {
                let [a, b, c] = t.map(|i| &pos[i]);
                (a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0])
                    + a[2] * (b[0] * c[1] - b[1] * c[0]))
                    / 6.0
            })
            .sum();
        assert!(volume > 0.0, "{name} faces inward (signed volume {volume})");

        let mat = &doc.get("materials").as_arr()[prim.get("material").as_f64() as usize];
        let tex = mat
            .get("pbrMetallicRoughness")
            .get("baseColorTexture")
            .get("index")
            .as_f64() as usize;
        let image = &doc.get("images").as_arr()
            [doc.get("textures").as_arr()[tex].get("source").as_f64() as usize];
        let view = &doc.get("bufferViews").as_arr()[image.get("bufferView").as_f64() as usize];
        let at = match view.get("byteOffset") {
            common::json::Val::Num(n) => *n as usize,
            _ => 0,
        };
        let png = tmp.path().join(format!("{name}_base_color.png"));
        fs::write(
            &png,
            &bin[at..at + view.get("byteLength").as_f64() as usize],
        )
        .unwrap();
        let (w, h, px) = common::png::decode_stored_png_rgb(&png);
        let texel = |u: f64, v: f64| {
            px[((v * h as f64) as usize).min(h - 1) * w + ((u * w as f64) as usize).min(w - 1)]
        };
        let face_ok = tris
            .iter()
            .filter(|t| {
                let c = (0..2)
                    .map(|k| t.iter().map(|&i| uv[i][k]).sum::<f64>() / 3.0)
                    .collect::<Vec<_>>();
                let got = texel(c[0], c[1]);
                (0..3).all(|k| (got[k] as i32 - material[k] as i32).abs() <= 4)
            })
            .count();
        assert!(
            face_ok * 10 >= tris.len() * 9,
            "{name}: only {face_ok}/{} face centres keep the material colour",
            tris.len()
        );
        if name == "slab" {
            let range = |k: usize, n: usize| {
                let lo = uv.iter().map(|t| t[k]).fold(1.0, f64::min);
                let hi = uv.iter().map(|t| t[k]).fold(0.0, f64::max);
                (lo * n as f64).ceil() as usize..(hi * n as f64).floor() as usize
            };
            let brightest = range(1, h)
                .flat_map(|y| range(0, w).map(move |x| (x, y)))
                .map(|(x, y)| px[y * w + x].iter().map(|&c| c as i32).sum::<i32>())
                .max()
                .unwrap();
            let face = material.iter().map(|&c| c as i32).sum::<i32>();
            assert!(
                brightest > face + 60,
                "slab creases show no wear highlight ({brightest} vs {face})"
            );
        }
    }
}

#[test]
fn eval_shot_help_names_png_and_refuses_json_even_with_overwrite() {
    let help = run_cli(&["make-model", "help", "eval"], None, None);
    let help_text = String::from_utf8_lossy(&help.stdout);
    assert!(help.status.success(), "{help_text}");
    assert!(help_text.contains("[--shot OUT.png]"), "{help_text}");
    assert!(!help_text.contains("[--shot JOB.json]"), "{help_text}");

    let tmp = TempDir::new("mm_shot_ext");
    fs::write(tmp.path().join("cube.mm"), "cube = box(1, 1, 1)").unwrap();
    let existing = tmp.path().join("existing.json");
    let original = br#"{"keep":true}"#;
    fs::write(&existing, original).unwrap();
    let out_glb = tmp.path().join("cube.glb");
    let res = run_cli(
        &[
            "make-model",
            "eval",
            "cube.mm",
            "-o",
            "cube.glb",
            "--shot",
            "existing.json",
            "--overwrite",
        ],
        None,
        Some(tmp.path()),
    );
    assert!(!res.status.success(), "{res:?}");
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&res.stdout),
        String::from_utf8_lossy(&res.stderr)
    );
    assert!(combined.contains(".png"), "{combined}");
    assert_eq!(fs::read(&existing).unwrap(), original);
    assert!(!out_glb.exists());
}

#[test]
fn a_closed_revolve_profile_keeps_its_hole() {
    let ring = "[(1,0),(1.2,0),(1.2,.5),(1,.5),(1,0)]";
    let reversed = "[(1,0),(1,.5),(1.2,.5),(1.2,0),(1,0)]";
    for (profile, angle) in [(ring, 360), (reversed, 360), (ring, 90), (reversed, 90)] {
        let v = submit_ok(&format!(
            r#"{{"op":"make-model","script":"a = revolve({profile},segs=32,angle_deg={angle})","dry_run":true}}"#
        ));
        let r = v.get("result").get("preview");
        // Four walls of two triangles per segment, plus two square end caps on an open sweep.
        let want = if angle == 360 {
            4. * 2. * 32.
        } else {
            4. * 2. * 32. + 2. * 2.
        };
        assert_eq!(
            r.get("parts").get("a").get("tris").as_f64(),
            want,
            "{profile} {angle}: {r:?}"
        );
        let alerts = format!("{:?}", r.get("alerts"));
        for key in ["non_manifold_parts", "open_edge_parts", "inward"] {
            assert!(!alerts.contains(key), "{profile} {angle}: {alerts}");
        }
    }
}

#[test]
fn job_materials_reach_script_parts_and_unused_names_are_errors() {
    let tmp = TempDir::new("mm_script_materials");
    let out = tmp.path().join("a.glb");
    let job = |materials: &str| {
        format!(
            r##"{{"op":"make-model","script":"a = box(1,1,1) | mat(\"lamp\",color=\"#204080\",roughness=.3)","materials":{materials},"output":{}}}"##,
            json_quote(&out.to_string_lossy())
        )
    };
    let v = submit_ok(&job(r##"{"lamp":{"emissive":"#ff0000","alpha":0.4}}"##));
    assert!(out.is_file(), "{v:?}");
    let glb = fs::read(&out).unwrap();
    let len = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
    let doc = formframe::parse(&glb[20..20 + len]).unwrap();
    let m = &doc["materials"].items().unwrap()[0];
    assert_eq!(m["emissiveFactor"].numbers::<3>().unwrap(), [1., 0., 0.]);
    let pbr = &m["pbrMetallicRoughness"];
    let base = pbr["baseColorFactor"].numbers::<4>().unwrap();
    // The colour and roughness of `mat()` stay: the job named neither.
    assert!(
        base[2] > base[1] && base[1] > base[0] && base[3] == 0.4,
        "{base:?}"
    );
    assert_eq!(pbr["roughnessFactor"].f().unwrap(), 0.3);

    fs::remove_file(&out).unwrap();
    let missing = format!("{:?}", submit_err(&job(r##"{"lampp":{"color":"#fff"}}"##)));
    assert!(
        missing.contains("lampp") && missing.contains("Did you mean"),
        "{missing}"
    );
    let bad_key = format!("{:?}", submit_err(&job(r#"{"lamp":{"nonsense":5}}"#)));
    assert!(bad_key.contains("nonsense"), "{bad_key}");
}

#[test]
fn a_job_can_change_only_the_grain_scale_of_a_script_material() {
    let tmp = TempDir::new("mm_script_grain");
    let build = |file: &str, mat: &str, materials: &str| {
        let out = tmp.path().join(file);
        let job = format!(
            r#"{{"op":"make-model","script":"a = box(1,1,1) | mat(\"m\",{mat})","materials":{materials},"output":{}}}"#,
            json_quote(&out.to_string_lossy())
        );
        (job, out)
    };
    let glb = |file: &str, mat: &str, materials: &str| {
        let (job, out) = build(file, mat, materials);
        submit_ok(&job);
        fs::read(out).unwrap()
    };
    let wood = "grain=\\\"wood\\\"";
    let scaled = glb("a.glb", wood, r#"{"m":{"grain_scale":5}}"#);
    assert_ne!(scaled, glb("b.glb", wood, "{}"));
    assert_eq!(scaled, glb("c.glb", &format!("{wood},grain_scale=5"), "{}"));
    let (job, _) = build("d.glb", "roughness=.5", r#"{"m":{"grain_scale":5}}"#);
    let error = format!("{:?}", submit_err(&job));
    assert!(error.contains("this material has no grain"), "{error}");
}
