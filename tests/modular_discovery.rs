mod common;
use common::json::{Val, parse_json};

use std::{
    collections::{BTreeMap, BTreeSet},
    io::Write,
    process::{Command, Stdio},
};

const REQUIRED_DOMAINS: &[&str] = &[
    "modeling",
    "rigging",
    "motion",
    "lookdev",
    "cinematic",
    "pipeline",
];

fn run_cli(args: &[&str], stdin_data: Option<&str>) -> (i32, String) {
    let mut cmd = Command::new(common::bin());
    cmd.args(args)
        .env("FORMFRAME_CPU_PCT", "100")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if stdin_data.is_some() {
        cmd.stdin(Stdio::piped());
    } else {
        cmd.stdin(Stdio::null());
    }
    let mut child = cmd.spawn().expect("spawn formframe");
    if let Some(input) = stdin_data {
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
    }
    let out = child.wait_with_output().unwrap();
    let code = out.status.code().unwrap_or(-1);
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    (code, stdout)
}

fn collect_refs(v: &Val, out: &mut Vec<String>) {
    match v {
        Val::Arr(items) => {
            for x in items {
                collect_refs(x, out);
            }
        }
        Val::Obj(m) => {
            if let Some(Val::Str(r)) = m.get("$ref")
                && let Some(key) = r.strip_prefix("#/$defs/")
            {
                out.push(key.to_owned());
            }
            for x in m.values() {
                collect_refs(x, out);
            }
        }
        _ => {}
    }
}

#[test]
fn l1_l2_l3_discovery_and_templates_dramatically_reduce_payload() {
    let (c_idx, out_idx) = run_cli(&["tool", "index", "--json"], None);
    assert_eq!(c_idx, 0, "tool index failed: {out_idx}");
    assert!(
        out_idx.trim_end().len() <= 2_560,
        "L1 index too large: {} bytes",
        out_idx.len()
    );
    let idx = parse_json(&out_idx);
    assert!(idx.get("shot").as_str().contains("physics"));
    let (code, init) = run_cli(&["init"], None);
    assert_eq!(code, 0);
    assert!(init.contains("formframe tool index --json") && init.contains("formframe guide"));
    let (code, guide) = run_cli(&["guide", "all"], None);
    assert_eq!(code, 0);
    assert_eq!(guide, include_str!("../docs/GUIDE.md"));
    let (code, first) = run_cli(&["guide"], None);
    assert_eq!(code, 0);
    assert!(first.starts_with("## Start here") && first.len() * 4 < guide.len());
    assert_ne!(run_cli(&["guide", "smoke"], None).0, 0);
    assert_ne!(run_cli(&["init", "unexpected"], None).0, 0);
    let mut domains = BTreeMap::new();
    let mut listed_ops = BTreeSet::new();
    for domain in idx.get("domains").as_arr() {
        let id = domain.get("id").as_str();
        let ops = domain.get("ops").as_arr();
        assert!(
            !id.is_empty() && !ops.is_empty(),
            "empty domain: {domain:?}"
        );
        assert!(domains.insert(id, ops).is_none(), "duplicate domain: {id}");
        for op in ops {
            let op = op.as_str();
            assert!(listed_ops.insert(op), "duplicate op: {op}");
        }
    }
    for &id in REQUIRED_DOMAINS {
        assert!(domains.contains_key(id), "missing domain: {id}");
    }
    assert_eq!(idx.get("total_ops").as_f64(), listed_ops.len() as f64);
    let modeling_ops = domains["modeling"].len();

    let (c_dom, out_dom) = run_cli(&["tool", "domain", "modeling", "--json"], None);
    assert_eq!(c_dom, 0, "tool domain modeling failed: {out_dom}");
    assert!(
        out_dom.len() < 10_000,
        "L2 modeling domain card too large: {} bytes",
        out_dom.len()
    );
    let dom = parse_json(&out_dom);
    assert_eq!(dom.get("doc").as_str(), "formframe make-model spec");
    let (code, spec) = run_cli(&["make-model", "spec"], None);
    assert_eq!(code, 0, "{spec}");
    assert!(spec.contains("box"));
    assert_eq!(dom.get("ops").as_arr().len(), modeling_ops);

    let (c_pol, out_pol) = run_cli(
        &[
            "tool",
            "describe",
            "--op",
            "mesh-polish",
            "--full",
            "--json",
        ],
        None,
    );
    assert_eq!(c_pol, 0, "tool describe --op mesh-polish failed: {out_pol}");
    assert!(
        out_pol.len() < 20_000,
        "L3 mesh-polish schema too large: {} bytes",
        out_pol.len()
    );
    let pol = parse_json(&out_pol);
    assert_eq!(pol.get("op").as_str(), "mesh-polish");
    let mut refs = Vec::new();
    collect_refs(pol.get("schema"), &mut refs);
    let defs = pol.get("$defs").as_obj();
    for r in &refs {
        assert!(defs.contains_key(r), "dangling $ref {r}");
    }

    let (c_shot, out_shot) = run_cli(
        &[
            "tool",
            "describe",
            "--op",
            "shot",
            "--fields",
            "look_preset,camera,terrain",
            "--full",
            "--json",
        ],
        None,
    );
    assert_eq!(c_shot, 0, "filtered shot schema failed: {out_shot}");
    assert!(
        out_shot.len() < 20_000,
        "L3 filtered shot schema too large: {} bytes",
        out_shot.len()
    );
    let shot_s = parse_json(&out_shot);
    let shot_props = shot_s.get("schema").get("properties").as_obj();
    assert!(shot_props.contains_key("look_preset"));
    assert!(shot_props.contains_key("camera"));
    assert!(shot_props.contains_key("terrain"));
    assert!(!shot_props.contains_key("vfx_fluid_2d"));

    // Default L3 is a one-level summary: a nested field names its field count; `more` names the
    // dotted-path syntax that expands it.
    let (c_act, out_act) = run_cli(
        &[
            "tool", "describe", "--op", "shot", "--fields", "actors", "--json",
        ],
        None,
    );
    assert_eq!(c_act, 0, "actors summary failed: {out_act}");
    assert!(
        out_act.trim_end().len() <= 2_500,
        "actors summary too large: {} bytes",
        out_act.len()
    );
    let act = parse_json(&out_act);
    let cloth = act
        .get("fields")
        .get("actors")
        .get("fields")
        .get("cloth_sway")
        .as_str();
    assert!(cloth.contains(" fields)"), "got: {cloth}");
    let more = act.get("more").as_str();
    assert!(more.contains("--fields <field>[.<sub>]"), "got: {more}");

    let (c_sub, out_sub) = run_cli(
        &[
            "tool",
            "describe",
            "--op",
            "shot",
            "--fields",
            "actors.cloth_sway",
            "--json",
        ],
        None,
    );
    assert_eq!(c_sub, 0, "actors.cloth_sway failed: {out_sub}");
    let sub = parse_json(&out_sub);
    let sway = sub.get("fields").get("actors.cloth_sway");
    let fields = sway.get("fields").as_obj();
    assert!(fields.contains_key("material"));
    assert!(fields.contains_key("gravity"));
    assert!(fields.contains_key("SkirtWindDrag"));
    assert!(!fields.contains_key("SkirtHz"));
    assert!(!fields.contains_key("SleeveSag"));
    assert!(!fields.contains_key("YawRateMax"));
    assert!(out_sub.contains("NeDO"), "{out_sub}");
    assert!(
        sway.get("required")
            .as_arr()
            .iter()
            .any(|r| r.as_str() == "material")
    );

    let (c_typo, out_typo) = run_cli(
        &[
            "tool",
            "describe",
            "--op",
            "shot",
            "--fields",
            "actors.cloth_swya",
            "--json",
        ],
        None,
    );
    assert_ne!(c_typo, 0);
    assert!(
        out_typo.contains("actors.cloth_sway"),
        "missing suggestion: {out_typo}"
    );

    let (code, vfx) = run_cli(
        &[
            "tool",
            "describe",
            "--op",
            "shot",
            "--fields",
            "vfx_combustion,vfx_particles.light,vfx_sort,ribbon_trails.soft_depth,vfx_trails.soft_depth,vfx_particles.soft_depth",
            "--with-result",
            "--json",
        ],
        None,
    );
    assert_eq!(code, 0, "{vfx}");
    let doc = parse_json(&vfx);
    assert_eq!(
        doc.get("doc").as_str(),
        "formframe tool template vfx_action_shot --json"
    );
    let (code, example) = run_cli(&["tool", "template", "vfx_action_shot", "--json"], None);
    assert_eq!(code, 0, "{example}");
    assert_eq!(parse_json(&example).get("op").as_str(), "shot");
    let fields = doc.get("fields");
    let light = fields.get("vfx_particles.light").get("fields").as_obj();
    assert!(light.contains_key("scatter") && light.contains_key("reference_energy"));
    assert!(
        doc.get("result")
            .get("fields")
            .as_obj()
            .contains_key("vfx_combustion")
    );

    let (c_top, out_top) = run_cli(&["tool", "describe", "--op", "shot", "--json"], None);
    assert_eq!(c_top, 0, "shot summary failed: {out_top}");
    assert!(
        out_top.len() < 12_500,
        "shot summary too large: {} bytes",
        out_top.len()
    );
    let top = parse_json(&out_top);
    assert!(
        top.get("schema")
            .get("fields")
            .as_obj()
            .contains_key("actors")
    );
    // a summary line carries the field's bounds
    let frame = top.get("schema").get("fields").get("frame").as_str();
    assert!(frame.starts_with("int 0.."), "{frame}");

    let (c_ds, out_ds) = run_cli(
        &["tool", "describe", "--domain", "modeling", "--json"],
        None,
    );
    assert_eq!(c_ds, 0, "tool describe --domain modeling failed: {out_ds}");
    let ds = parse_json(&out_ds);
    assert_eq!(ds.get("oneOf").as_arr().len(), modeling_ops);

    let (c_tl, out_tl) = run_cli(&["tool", "template", "list", "--json"], None);
    assert_eq!(c_tl, 0);
    assert!(!parse_json(&out_tl).get("workflows").as_arr().is_empty());

    for wf in ["master_modeling", "retopo_bake"] {
        let (cw, outw) = run_cli(&["tool", "template", wf, "--json"], None);
        assert_eq!(cw, 0, "template {wf} failed: {outw}");
        assert_eq!(parse_json(&outw).get("op").as_str(), "batch");
    }

    for wf in [
        "vfx_slash",
        "vfx_water_wave",
        "vfx_explosion",
        "vfx_beam",
        "vfx_aura",
    ] {
        let (cw, outw) = run_cli(&["tool", "template", wf, "--json"], None);
        assert_eq!(cw, 0, "vfx template {wf} failed: {outw}");
        assert!(
            outw.len() < 3_000,
            "vfx template {wf} too large: {} bytes",
            outw.len()
        );
        assert_eq!(parse_json(&outw).get("op").as_str(), "shot");
    }

    let (cm, outm) = run_cli(
        &["tool", "template", "mesh-polish", "--minimal", "--json"],
        None,
    );
    assert_eq!(cm, 0);
    assert_eq!(parse_json(&outm).get("op").as_str(), "mesh-polish");

    // Backward compatibility: legacy `tool describe --json` still outputs the full schema.
    let (c_full, out_full) = run_cli(&["tool", "describe", "--json"], None);
    assert_eq!(c_full, 0);
    let full = parse_json(&out_full);
    let entries = full.get("oneOf").as_arr();
    assert_eq!(entries.len(), listed_ops.len());
    let defs = full.get("$defs").as_obj();
    let mut schema_ops = BTreeSet::new();
    for entry in entries {
        let reference = entry.get("$ref").as_str();
        let key = reference.strip_prefix("#/$defs/").expect("local op schema");
        let op = defs[key].get("properties").get("op").get("const").as_str();
        assert!(schema_ops.insert(op), "duplicate schema op: {op}");
    }
    assert_eq!(listed_ops, schema_ops);
    assert_eq!(
        full.get("x-workflows")
            .get("master_modeling")
            .get("stages")
            .as_arr()
            .len(),
        5
    );
}

#[test]
fn typo_and_validation_errors_suggest_closest_field_and_op_command() {
    let (code, out) = run_cli(
        &["mesh-polish", "--standalone", "--json", "-"],
        Some(r#"{"op":"mesh-polish","model":"a.glb","output":"b.glb","bevel_raduis":0.01}"#),
    );
    assert_ne!(code, 0, "expected error exit code for invalid field");
    assert!(
        out.contains("bevel_radius"),
        "missing typo suggestion: {out}"
    );
    assert!(
        out.contains("tool describe --op mesh-polish"),
        "missing op-scoped help hint: {out}"
    );
}

#[test]
fn unknown_describe_fields_say_where_they_are_and_fail_together() {
    let (code, out) = run_cli(
        &[
            "tool",
            "describe",
            "--op",
            "shot",
            "--fields",
            "retopo,shot_size,bevel_radius,camera.fov_dg,camera",
            "--json",
        ],
        None,
    );
    assert_ne!(code, 0, "{out}");
    for hint in [
        "'retopo' is an op: formframe tool describe --op retopo",
        "did you mean 'camera.shot_size'",
        "formframe tool describe --op mesh-polish --fields bevel_radius",
        "did you mean 'camera.fov_deg'?",
    ] {
        assert!(out.contains(hint), "missing {hint}: {out}");
    }
    // --full checks the whole dotted path, not only its first segment
    let (code, out) = run_cli(
        &[
            "tool",
            "describe",
            "--op",
            "shot",
            "--fields",
            "camera.fov_dg",
            "--full",
            "--json",
        ],
        None,
    );
    assert_ne!(code, 0, "{out}");
    assert!(out.contains("did you mean 'camera.fov_deg'?"), "{out}");
}

#[test]
fn templates_and_domain_guidance_do_not_prescribe_checks() {
    for wf in [
        "master_modeling",
        "auto_rig_and_inspect",
        "multiview_mocap",
        "beat_sync_cutscene",
        "async_batch",
    ] {
        let (code, out) = run_cli(&["tool", "template", wf, "--json"], None);
        assert_eq!(code, 0, "template {wf} failed: {out}");
        for banned in [
            "only_if_pass",
            "mesh-qa",
            "\"score\"",
            "framing-qa",
            "rig_qa",
        ] {
            assert!(
                !out.contains(banned),
                "template {wf} still contains {banned}"
            );
        }
    }
    let (code, _) = run_cli(
        &["tool", "template", "async_qa_gated_batch", "--json"],
        None,
    );
    assert_ne!(code, 0, "old template name must be gone");
    for &domain in REQUIRED_DOMAINS {
        let (code, out) = run_cli(&["tool", "domain", domain, "--json"], None);
        assert_eq!(code, 0, "{out}");
        for banned in [
            "master gate",
            "Always ",
            "before final",
            "async_qa_gated_batch",
            "Use compact",
            "during iteration",
            "Chain >=2",
            "Preserve combat",
            "\"pipelines\"",
        ] {
            assert!(
                !out.contains(banned),
                "domain {domain} still contains {banned}"
            );
        }
    }
}

/// The guide is all that an agent without a checkout has, so its first jobs and template names must work.
#[test]
fn the_guide_start_works_in_an_empty_folder() {
    // a Windows checkout has CRLF line ends
    let guide = include_str!("../docs/GUIDE.md").replace("\r\n", "\n");
    let dir = std::env::temp_dir().join(format!("formframe_guide_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let start = guide.split("## Start here").nth(1).unwrap();
    let start = start.split("\n## ").next().unwrap();
    for (name, block) in ["model.json", "shot.json"]
        .iter()
        .zip(start.split("```json\n").skip(1))
    {
        let job = dir.join(name);
        std::fs::write(&job, block.split("```").next().unwrap()).unwrap();
        let job = job.to_string_lossy().into_owned();
        let (code, out) = run_cli(&["submit", "--standalone", "--json", &job], None);
        assert_eq!(code, 0, "{name}: {out}");
    }
    assert!(dir.join("rock.glb").is_file() && dir.join("rock.png").is_file());
    let scene = guide.split("## Compose a scene").nth(1).unwrap();
    let mut jobs = scene
        .split("```json\n")
        .skip(1)
        .map(|b| b.split("```").next().unwrap());
    for (name, dry) in [("yard.json", false), ("morning.json", true)] {
        let job = dir.join(name);
        std::fs::write(&job, jobs.next().unwrap()).unwrap();
        let job = job.to_string_lossy().into_owned();
        let mut args = vec!["submit", "--standalone", "--json"];
        args.extend(dry.then_some("--dry-run"));
        args.push(&job);
        let (code, out) = run_cli(&args, None);
        assert_eq!(code, 0, "{name}: {out}");
    }
    let measure = guide.split("## Measure before you render").nth(1).unwrap();
    let line = measure.split("```json\n").nth(1).unwrap();
    let line = line.split("```").next().unwrap().replace(
        "yard.glb",
        &dir.join("yard.glb").to_string_lossy().replace('\\', "/"),
    );
    let (code, out) = run_cli(&["stream", "--dry-run"], Some(&line));
    assert_eq!(code, 0, "{out}");
    let rows = parse_json(&out);
    let rows = rows.get("rows").as_arr();
    assert_eq!(rows.len(), 3, "{out}");
    for row in rows {
        let framing = row.get("result").get("preview.frames_report.actors.0.0");
        assert!(framing.as_arr().len() >= 9, "{out}");
    }
    let _ = std::fs::remove_dir_all(&dir);

    let named = guide
        .split("formframe tool template ")
        .skip(1)
        .filter_map(|s| s.split([' ', '`']).next())
        .filter(|s| *s != "NAME");
    let goals = start
        .lines()
        .filter(|l| l.starts_with("| ") && !l.starts_with("| Goal"))
        .filter_map(|l| l.split('|').nth(3))
        .flat_map(|cell| cell.split(", ").filter(|s| !s.contains("topic ")))
        .map(|s| s.trim().trim_matches('`'));
    for name in named.chain(goals) {
        let (code, out) = run_cli(&["tool", "template", name, "--minimal", "--json"], None);
        assert_eq!(code, 0, "template '{name}' in the guide: {out}");
    }
}
