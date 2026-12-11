mod common;
use common::glb::{PbrMat, SceneGlbBuilder};
use common::json::{Val, parse_json};
use common::run_cli_parsed;

use std::{fs, path::Path};

const BONES: &str = r#"[{"name":"zork","head":[0,0.1,0],"tail":[0,0.5,0]},{"name":"blip","parent":"zork","head":[0,0.5,0],"tail":[0,0.9,0]}]"#;

/// A static 0.2 x 1.0 x 0.2 pillar and the same pillar bound to an unconventionally named
/// two-bone custom skeleton (euclidean binding: no voxel grid).
fn pillar(dir: &Path) -> Val {
    let mut b = SceneGlbBuilder::new();
    b.add_box(
        [0.0, 0.5, 0.0],
        [0.2, 1.0, 0.2],
        &PbrMat::new("m", [0.5, 0.5, 0.5], 0.0, 0.5),
    );
    fs::write(dir.join("pillar.glb"), b.build()).unwrap();
    let (_, r) = run_cli_parsed(
        dir,
        Some(1),
        &format!(
            r#"{{"op":"rig","model":"pillar.glb","output":"rigged.glb","skeleton":"custom","bones":{BONES},"binding":"euclidean","rig_qa":true,"branches":{{"blip":"arm.L"}}}}"#
        ),
    );
    r
}

fn rejected(dir: &Path, job: &str) -> String {
    let out = common::run_cli(
        &["submit", "--standalone", "--threads", "1", "--json", "-"],
        Some(job),
        Some(dir),
    );
    assert!(!out.status.success(), "expected rejection of {job}");
    parse_json(&String::from_utf8(out.stdout).unwrap())
        .get("error")
        .as_str()
        .to_string()
}

#[test]
fn rig_qa_measures_without_verdict_and_names_branch_sources() {
    let tmp = common::TempDir::new("thin_m4_qa");
    let dir = tmp.path();
    let r = pillar(dir);
    // no `front` in the request: the +Z default, not read from the mesh
    assert_eq!(
        r.get("result").get("front"),
        &parse_json("[0,0,1]"),
        "{r:?}"
    );
    assert_eq!(
        r.get("result").get("front_source").as_str(),
        "default",
        "{r:?}"
    );
    let qa = r.get("result").get("rig_qa");
    // numbers only: no thresholds, so no status and no patches
    assert!(
        qa.get("total_opposite_pull_verts").as_f64() >= 0.0,
        "{qa:?}"
    );
    assert!(qa.get("max_volume_collapse_pct").as_f64() >= 0.0, "{qa:?}");
    assert!(qa.get("weight_spike_pct").as_f64() >= 0.0, "{qa:?}");
    assert_eq!(qa.get("status"), &Val::Null, "{qa:?}");
    assert_eq!(r.get("result").get("suggested_patches"), &Val::Null);
    assert!(!qa.get("problem_joints").as_arr().is_empty(), "{qa:?}");
    // an unreadable bone name is reported as the torso fallback, the mapped one as caller
    let src = qa.get("branch_source");
    assert_eq!(
        src.get("fallback").as_arr(),
        &[Val::Str("zork".into())],
        "{qa:?}"
    );
    assert_eq!(
        src.get("caller").as_arr(),
        &[Val::Str("blip".into())],
        "{qa:?}"
    );

    // thresholds given: status and the joints past a warn bound
    let (_, judged) = run_cli_parsed(
        dir,
        Some(1),
        r#"{"op":"rig","model":"rigged.glb","mode":"qa_only","thresholds":{"max_volume_collapse_pct":{"warn":-1,"fail":1000}}}"#,
    );
    let qa = judged.get("result").get("rig_qa");
    assert_eq!(qa.get("status").as_str(), "warn", "{qa:?}");
    for p in qa.get("problem_joints").as_arr() {
        assert_eq!(
            p.get("over").as_arr(),
            &[Val::Str("volume_collapse_pct".into())]
        );
    }
}

fn adjusted<'a>(r: &'a Val, field: &str) -> &'a Val {
    r.get("adjusted")
        .as_arr()
        .iter()
        .find(|a| a.get("field").as_str() == field)
        .unwrap_or_else(|| panic!("no adjusted row for {field}: {r:?}"))
}

/// As on the baseline, auto on a skinned model runs the QA and writes nothing to `output`.
#[test]
fn auto_on_skinned_model_runs_qa_and_writes_nothing() {
    let tmp = common::TempDir::new("thin_m4_auto");
    let dir = tmp.path();
    pillar(dir);
    let (_, r) = run_cli_parsed(
        dir,
        Some(1),
        r#"{"op":"rig","model":"rigged.glb","output":"copy.glb"}"#,
    );
    assert_eq!(r.get("result").get("mode").as_str(), "qa_only", "{r:?}");
    assert_eq!(r.get("result").get("output_written"), &Val::Null, "{r:?}");
    let mode = adjusted(&r, "mode");
    assert_eq!(mode.get("got").as_str(), "auto");
    assert_eq!(mode.get("used").as_str(), "qa_only");
    assert_eq!(mode.get("why").as_str(), "model_already_skinned");
    let output = adjusted(&r, "output");
    assert_eq!(output.get("used"), &Val::Null, "{r:?}");
    assert_eq!(output.get("why").as_str(), "qa_only_mode");
    assert!(!dir.join("copy.glb").exists());
}

/// output_mode gate without thresholds returns the baseline gate report; with a bound the rows
/// carry the bound they crossed.
#[test]
fn rig_gate_without_thresholds_returns_the_gate_report() {
    let tmp = common::TempDir::new("thin_m4_gate");
    let dir = tmp.path();
    pillar(dir);
    let (_, r) = run_cli_parsed(
        dir,
        Some(1),
        r#"{"op":"rig","model":"rigged.glb","mode":"qa_only","output_mode":"gate"}"#,
    );
    // the baseline answer for this pillar, byte for byte
    assert_eq!(
        r.get("result"),
        &parse_json(r#"{"frames_checked":[0,0],"status":"PASS"}"#),
        "{r:?}"
    );
    assert_eq!(r.get("adjusted"), &Val::Null, "{r:?}");

    let (_, r) = run_cli_parsed(
        dir,
        Some(1),
        r#"{"op":"rig","model":"rigged.glb","mode":"qa_only","output_mode":"gate","thresholds":{"max_volume_collapse_pct":{"warn":-1,"fail":1000}}}"#,
    );
    let g = r.get("result");
    assert_eq!(g.get("status").as_str(), "WARN", "{g:?}");
    let rows = g.get("failures").as_arr();
    assert!(!rows.is_empty(), "{g:?}");
    for row in rows {
        assert_eq!(row.get("threshold").as_f64(), -1.0, "{row:?}");
    }
}

/// rig_qa only needs a facing for its bend axes: a vertical front runs with +Z, as on the baseline.
#[test]
fn qa_with_a_vertical_front_runs_with_plus_z() {
    let tmp = common::TempDir::new("thin_m4_front");
    let dir = tmp.path();
    pillar(dir);
    let (_, r) = run_cli_parsed(
        dir,
        Some(1),
        r#"{"op":"rig","model":"rigged.glb","mode":"qa_only","front":[0,1,0]}"#,
    );
    assert_eq!(r.get("result").get("mode").as_str(), "qa_only", "{r:?}");
    let row = adjusted(&r, "front");
    assert_eq!(row.get("why").as_str(), "front_not_horizontal");
    assert_eq!(row.get("used"), &parse_json("[0,0,1]"), "{row:?}");
}

#[test]
fn caller_weights_and_memory_limit_are_exact() {
    let tmp = common::TempDir::new("thin_m4_weights");
    let dir = tmp.path();
    pillar(dir);
    // caller-authored weights replace the binding when every joint maps to a bone by name
    let (_, r) = run_cli_parsed(
        dir,
        Some(1),
        &format!(
            r#"{{"op":"rig","model":"pillar.glb","output":"reuse.glb","skeleton":"custom","bones":{BONES},"weights_from":"rigged.glb"}}"#
        ),
    );
    assert_eq!(r.get("result").get("binding").as_str(), "weights_from");
    assert_eq!(r.get("result").get("voxel_res"), &Val::Null);

    let renamed = BONES.replace("zork", "root_bone");
    let err = rejected(
        dir,
        &format!(
            r#"{{"op":"rig","model":"pillar.glb","output":"bad.glb","skeleton":"custom","bones":{renamed},"weights_from":"rigged.glb"}}"#
        ),
    );
    assert!(err.contains("joint 'zork' is not a rig bone"), "{err}");

    let err = rejected(
        dir,
        &format!(
            r#"{{"op":"rig","model":"pillar.glb","output":"huge.glb","skeleton":"custom","bones":{BONES},"voxel_res":5000}}"#
        ),
    );
    assert!(err.contains("voxel_res 5000: 2 bone fields x"), "{err}");
    assert!(err.contains("MB working-memory budget"), "{err}");
    assert!(!dir.join("huge.glb").exists());
}
