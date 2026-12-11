//! Request paths (w3b 2.8): relative paths resolve against the job file's folder, or the cwd for stdin. A file
//! job's input missing in its folder and present in the cwd comes from the cwd, and the reply's `adjusted` says
//! so; outputs never move. `tool shader-prelude screen` prints the screen-pass contract.
mod common;
use common::glb::{Gltf, build_glb};
use common::json::{Val, parse_json};
use common::{TempDir, run_cli};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// `dir/boxes.glb`: one box node called `name`.
fn write_box(dir: &Path, name: &str) {
    let mut g = Gltf {
        bin: Vec::new(),
        bvs: Vec::new(),
        accs: Vec::new(),
    };
    let mesh = g.mesh([-0.2, 0.0, -0.2], [0.2, 0.4, 0.2], None);
    let doc = format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],
"nodes":[{{"name":"{name}","mesh":0}}],"meshes":[{mesh}],"buffers":[{{"byteLength":{}}}],"bufferViews":[{}],"accessors":[{}]}}"#,
        g.bin.len(),
        g.bvs.join(","),
        g.accs.join(",")
    );
    fs::create_dir_all(dir).unwrap();
    fs::write(dir.join("boxes.glb"), build_glb(&doc, &g.bin)).unwrap();
}

/// `formframe <args[0]> --standalone --json <args[1..]>` run in `cwd`; the parsed reply.
fn run(cwd: &Path, args: &[&str], stdin: Option<&str>) -> Val {
    let mut all = vec![args[0], "--standalone", "--json"];
    all.extend_from_slice(&args[1..]);
    let out = run_cli(&all, stdin, Some(cwd));
    parse_json(&String::from_utf8(out.stdout).unwrap())
}

fn node_names(r: &Val) -> Vec<&str> {
    assert_eq!(r.get("error"), &Val::Null, "{r:?}");
    r.get("result")
        .get("nodes")
        .as_arr()
        .iter()
        .map(|n| n.get("name").as_str())
        .collect()
}

fn canon(p: impl AsRef<Path>) -> PathBuf {
    fs::canonicalize(p).unwrap()
}

/// The one `adjusted` row of a reply.
fn only_row(r: &Val) -> &Val {
    let rows = r.get("adjusted").as_arr();
    assert_eq!(rows.len(), 1, "{rows:?}");
    &rows[0]
}

#[test]
fn stdin_job_resolves_against_the_cwd_and_reports_nothing() {
    // old request unchanged: same file, same error text, no `adjusted` key
    let d = TempDir::new("r209_stdin");
    write_box(d.path(), "CwdBox");
    write_box(&d.path().join("jobs"), "JobBox");
    let r = run(
        d.path(),
        &["submit", "-"],
        Some(r#"{"op":"inspect","model":"boxes.glb"}"#),
    );
    assert!(node_names(&r).contains(&"CwdBox"), "{r:?}");
    assert_eq!(r.get("adjusted"), &Val::Null);

    let r = run(
        d.path(),
        &["submit", "-"],
        Some(r#"{"op":"inspect","model":"nope.glb"}"#),
    );
    let e = r.get("error").as_str();
    let path = e
        .strip_prefix("model: missing input ")
        .and_then(|s| s.strip_suffix("; provide an existing file"))
        .unwrap_or_else(|| panic!("{e}"));
    assert!(path.ends_with("nope.glb"), "{e}");
    assert_eq!(canon(Path::new(path).parent().unwrap()), canon(d.path()));
}

#[test]
fn file_job_takes_a_missing_input_from_the_cwd() {
    let d = TempDir::new("r209_cwd");
    write_box(d.path(), "CwdBox");
    let jobs = d.path().join("jobs");
    fs::create_dir_all(&jobs).unwrap();
    fs::write(
        jobs.join("job.json"),
        r#"{"op":"inspect","model":"boxes.glb"}"#,
    )
    .unwrap();
    let r = run(d.path(), &["inspect", "jobs/job.json"], None);
    assert!(node_names(&r).contains(&"CwdBox"), "{r:?}");
    let row = only_row(&r);
    assert_eq!(row.get("field").as_str(), "model");
    assert_eq!(row.get("got").as_str(), "boxes.glb");
    assert_eq!(row.get("why").as_str(), "resolved_from_cwd");
    assert_eq!(
        canon(row.get("used").as_str()),
        canon(d.path().join("boxes.glb"))
    );
}

#[test]
fn file_job_keeps_its_own_folder_when_both_exist() {
    let d = TempDir::new("r209_both");
    write_box(d.path(), "CwdBox");
    let jobs = d.path().join("jobs");
    write_box(&jobs, "JobBox");
    fs::write(
        jobs.join("job.json"),
        r#"{"op":"inspect","model":"boxes.glb"}"#,
    )
    .unwrap();
    let r = run(d.path(), &["inspect", "jobs/job.json"], None);
    let names = node_names(&r);
    assert!(
        names.contains(&"JobBox") && !names.contains(&"CwdBox"),
        "{names:?}"
    );
    let row = only_row(&r);
    assert_eq!(row.get("field").as_str(), "model");
    assert_eq!(row.get("why").as_str(), "ambiguous_relative_path");
    assert_eq!(
        canon(row.get("used").as_str()),
        canon(jobs.join("boxes.glb"))
    );
}

#[test]
fn file_job_output_stays_in_the_job_folder() {
    let d = TempDir::new("r209_out");
    write_box(d.path(), "CwdBox");
    let jobs = d.path().join("jobs");
    fs::create_dir_all(jobs.join("out")).unwrap();
    fs::create_dir_all(d.path().join("out")).unwrap();
    fs::write(
        jobs.join("shot.json"),
        r#"{"op":"shot","model":"boxes.glb","frame":0,"width":32,"height":32,"renderer":"cpu","output":"out/a.png"}"#,
    )
    .unwrap();
    let r = run(d.path(), &["shot", "jobs/shot.json"], None);
    assert_eq!(r.get("error"), &Val::Null, "{r:?}");
    assert!(jobs.join("out").join("a.png").is_file());
    assert!(!d.path().join("out").join("a.png").exists());
    let rows = r.get("adjusted").as_arr();
    assert!(
        rows.iter().any(|row| row.get("field").as_str() == "model"
            && row.get("why").as_str() == "resolved_from_cwd"),
        "{rows:?}"
    );
    assert!(
        rows.iter().all(|row| row.get("field").as_str() != "output"),
        "{rows:?}"
    );
}

#[test]
fn batch_step_reading_an_earlier_steps_file_ignores_a_cwd_copy() {
    // step q reads the file step s writes; a stale copy in the cwd must not stand in for it
    let d = TempDir::new("r209_batch");
    let jobs = d.path().join("jobs");
    write_box(&jobs, "JobBox");
    fs::create_dir_all(d.path().join("st")).unwrap();
    fs::write(d.path().join("st").join("m.glb"), "stale").unwrap();
    fs::write(
        jobs.join("b.json"),
        r#"{"op":"batch","root_dir":"build","actions":[{"name":"a","version":"v1","steps":[
 {"id":"s","op":"shot","model":"boxes.glb","passes":[],"frame":0,"state_out":"st/m.glb"},
 {"id":"q","op":"inspect","model":"st/m.glb"}]}]}"#,
    )
    .unwrap();
    let r = run(d.path(), &["batch", "--dry-run", "jobs/b.json"], None);
    assert_eq!(r.get("error"), &Val::Null, "{r:?}");
    let rows = r.get("adjusted").as_arr_or_empty();
    assert!(
        !rows
            .iter()
            .any(|row| row.get("field").as_str().starts_with("actions.0.steps.1")),
        "{rows:?}"
    );
    let steps = r.get("result").get("actions").as_arr()[0]
        .get("steps")
        .as_arr();
    // the state file is written under the job folder (`jobs/st/m.glb`)
    let product = Path::new(steps[0].get("product").as_str());
    assert!(product.ends_with("st/m.glb"), "{product:?}");
    assert_eq!(
        canon(product.parent().unwrap().parent().unwrap()),
        canon(&jobs)
    );
    assert_eq!(steps[1].get("status").as_str(), "planned");
}

#[test]
fn screen_prelude_prints_the_transition_contract() {
    let out = run_cli(&["tool", "shader-prelude", "screen"], None, None);
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains("transition(vec2 uv)"), "{text}");
    assert!(text.contains("uniform sampler2D u_from"), "{text}");
}
