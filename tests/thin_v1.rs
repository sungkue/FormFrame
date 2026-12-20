//! thin v1 (validate): a request is refused before work starts, a dry run refuses what the run
//! refuses, and only what cannot run is refused.
mod common;

use common::{
    TempDir, bin,
    fixtures::build_action_gltf,
    json::{Val, parse_json, parse_result},
    run_cli,
};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Child, Command, Stdio},
};

fn esc(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

const DRY: [&str; 5] = ["submit", "--standalone", "--dry-run", "--json", "-"];
const RUN: [&str; 4] = ["submit", "--standalone", "--json", "-"];

/// The `error` of a refused request.
fn refused(args: &[&str], job: &str) -> String {
    let out = run_cli(args, Some(job), None);
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(!out.status.success(), "accepted: {text}");
    parse_json(&text).get("error").as_str().to_owned()
}

#[test]
fn an_existing_output_is_refused_alike_by_a_dry_run_and_a_run_before_any_load() {
    // Passes once src/server.rs calls validate::fresh_output for leaf requests (evaluate when
    // !in_batch, and the async submit); see the thin v1 report.
    let tmp = TempDir::new("thin_v1_exists");
    let dir = tmp.path();
    // not a model: a load would fail with a parse error, so the refusal must come first
    let model = dir.join("not_a_model.glb");
    fs::write(&model, b"not a glb").unwrap();
    let out = dir.join("taken.png");
    fs::write(&out, b"old").unwrap();
    let job = format!(
        r#"{{"op":"shot","model":"{}","output":"{}","frame":0}}"#,
        esc(&model),
        esc(&out)
    );
    let dry = refused(&DRY, &job);
    let run = refused(&RUN, &job);
    assert!(
        dry.contains("output already exists")
            && dry.contains("taken.png")
            && dry.contains("--final"),
        "{dry}"
    );
    assert_eq!(dry, run);
    assert_eq!(fs::read(&out).unwrap(), b"old");
}

/// A dry run that succeeds for `job` (the `result`).
fn planned(job: &str) -> Val {
    let out = run_cli(&DRY, Some(job), None);
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(out.status.success(), "{text}");
    let result = parse_result(&text);
    assert_eq!(result.get("status").as_str(), "planned", "{text}");
    result
}

#[test]
fn a_dry_run_that_writes_only_its_trajectory_ignores_an_existing_output() {
    let tmp = TempDir::new("thin_v1_traj");
    let dir = tmp.path();
    build_action_gltf(dir, "hero", [0.75, 0.45, 0.35, 1.0], 1.0);
    let out = dir.join("taken.mp4");
    fs::write(&out, b"old").unwrap();
    planned(&format!(
        r#"{{"op":"shot","model":"{}","output":"{}","width":32,"height":32,"start_frame":0,"end_frame":4,"trajectory_out":"{}"}}"#,
        esc(&dir.join("hero.gltf")),
        esc(&out),
        esc(&dir.join("traj.json"))
    ));
    assert!(dir.join("traj.json").is_file());
    assert_eq!(fs::read(&out).unwrap(), b"old");
}

#[test]
fn a_render_reuses_only_an_identical_preview_trajectory() {
    let tmp = TempDir::new("thin_v1_replay");
    let dir = tmp.path();
    build_action_gltf(dir, "hero", [0.75, 0.45, 0.35, 1.0], 1.0);
    let track = dir.join("track.json");
    let job = |name: &str| {
        format!(
            r#"{{"op":"shot","renderer":"cpu","model":"{}","frame":0,"width":32,"height":32,"output":"{}","trajectory_out":"{}"}}"#,
            esc(&dir.join("hero.gltf")),
            esc(&dir.join(name)),
            esc(&track)
        )
    };
    planned(&job("render.png"));
    let prior = fs::read(&track).unwrap();
    let modified = track.metadata().unwrap().modified().unwrap();
    planned(&job("render.png"));
    assert!(!dir.join("render.png").exists());
    let out = run_cli(&RUN, Some(&job("render.png")), None);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    assert!(dir.join("render.png").is_file());
    assert_eq!(fs::read(&track).unwrap(), prior);
    assert_eq!(track.metadata().unwrap().modified().unwrap(), modified);
    let tracks_only = job("unused.png").replace(r#""frame":0"#, r#""frame":0,"passes":[]"#);
    let out = run_cli(&RUN, Some(&tracks_only), None);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains(r#""trajectory_reused":true"#));
    assert_eq!(track.metadata().unwrap().modified().unwrap(), modified);
    assert!(!dir.join("unused.png").exists());
    for changed in [
        prior[1..].to_vec(),
        prior[..prior.len() - 1].to_vec(),
        [prior.as_slice(), b" "].concat(),
    ] {
        fs::write(&track, &changed).unwrap();
        assert!(refused(&DRY, &job("other.png")).contains("trajectory_out already exists"));
        assert!(refused(&RUN, &job("other.png")).contains("trajectory_out already exists"));
        let error = refused(&RUN, &tracks_only);
        assert!(error.contains("content differs") && error.contains("--override trajectory_out="));
        assert_eq!(fs::read(&track).unwrap(), changed);
        assert!(!dir.join("other.png").exists());
    }
}

#[test]
fn a_particle_field_its_kind_does_not_draw_is_not_refused() {
    let tmp = TempDir::new("thin_v1_particle");
    let dir = tmp.path();
    build_action_gltf(dir, "hero", [0.75, 0.45, 0.35, 1.0], 1.0);
    planned(&format!(
        r#"{{"op":"shot","model":"{}","output":"{}","frame":0,"vfx_particles":[{{"kind":"sparks","pos":[0,1,0],"normal":[0,1,0]}}]}}"#,
        esc(&dir.join("hero.gltf")),
        esc(&dir.join("sparks.png"))
    ));
}

#[test]
fn a_shot_past_36000_frames_is_planned() {
    let tmp = TempDir::new("thin_v1_long");
    let dir = tmp.path();
    build_action_gltf(dir, "hero", [0.75, 0.45, 0.35, 1.0], 1.0);
    let job = format!(
        r#"{{"op":"shot","model":"{}","output":"{}","start_frame":0,"end_frame":40000}}"#,
        esc(&dir.join("hero.gltf")),
        esc(&dir.join("long.mp4"))
    );
    planned(&job);
}

#[test]
fn fov_deg_out_of_range_is_refused_at_validation_naming_the_field() {
    // Passes once the lead applies D:\utill\fixwork\thin\schema\v1.json (fov_deg bounds).
    let tmp = TempDir::new("thin_v1_fov");
    let dir = tmp.path();
    build_action_gltf(dir, "hero", [0.75, 0.45, 0.35, 1.0], 1.0);
    for (extra, field) in [
        (r#""fov_deg":200"#, "shot.fov_deg"),
        (r#""camera":{"fov_deg":200}"#, "shot.camera.fov_deg"),
    ] {
        let job = format!(
            r#"{{"op":"shot","model":"{}","output":"{}","frame":0,{extra}}}"#,
            esc(&dir.join("hero.gltf")),
            esc(&dir.join("fov.png"))
        );
        let e = refused(&DRY, &job);
        assert!(
            e.contains(field) && e.contains("got 200") && e.contains("< 179"),
            "{e}"
        );
    }
}

/// A `serve` child on its own pipe, killed on drop.
struct Daemon {
    child: Child,
    pipe: String,
}
impl Daemon {
    fn cmd() -> Command {
        let mut c = Command::new(bin());
        c.env_remove("FORMFRAME_PIPE")
            .env("FORMFRAME_TEST_NAMESPACE", "pipes");
        c
    }
    fn start() -> Self {
        let pipe = format!("thin-v1-{}", std::process::id());
        let mut child = Self::cmd()
            .args(["serve", "--pipe", &pipe])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(child.stderr.take().unwrap()).lines();
        let ready = lines.next().unwrap().unwrap();
        assert!(ready.starts_with("ready "), "{ready}");
        std::thread::spawn(move || lines.for_each(drop));
        Self { child, pipe }
    }
    fn submit(&self, job: &str) -> Val {
        let mut c = Self::cmd()
            .args(["submit", "--pipe", &self.pipe, "--json", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        c.stdin.take().unwrap().write_all(job.as_bytes()).unwrap();
        let out = c.wait_with_output().unwrap();
        parse_json(&String::from_utf8_lossy(&out.stdout))
    }
}
impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn an_async_job_keeps_its_adjusted_rows() {
    let tmp = TempDir::new("thin_v1_async_adjusted");
    let dir = tmp.path();
    build_action_gltf(dir, "hero", [0.75, 0.45, 0.35, 1.0], 1.0);
    let daemon = Daemon::start();
    // skin_aware retopo does not read voxel_size: one `not_used_by_mode` row
    let queued = daemon.submit(&format!(
        r#"{{"op":"retopo","model":"{}","output":"{}","mode":"skin_aware","ratio":0.85,"voxel_size":0.05,"async":true}}"#,
        esc(&dir.join("hero.gltf")),
        esc(&dir.join("low.glb"))
    ));
    let id = queued.get("result").get("job_id").as_str().to_owned();
    let waited = daemon.submit(&format!(
        r#"{{"op":"job-wait","job_id":"{id}","timeout_ms":300000}}"#
    ));
    let job = &waited.get("result").get("jobs").as_arr()[0];
    let rows = job.get("adjusted").as_arr();
    assert!(
        rows.iter().any(|r| r.get("field").as_str() == "voxel_size"
            && r.get("why").as_str() == "not_used_by_mode"),
        "{job:?}"
    );
    // A simple dry run never renders the coverage, so only validation reports this adjustment.
    let model = esc(&dir.join("hero.gltf"));
    let queued = daemon.submit(&format!(
        r#"{{"op":"shot","actors":[{{"label":"A","model":"{model}"}},{{"label":"B","model":"{model}"}}],
            "coverage":{{"pair":["A","B"],"cuts":[{{"shot":"master","size":"medium"}}]}},
            "output":"{}","format":"png_seq","end_frame":2,"dry_run":true,"async":true}}"#,
        esc(&dir.join("coverage"))
    ));
    let id = queued.get("result").get("job_id").as_str();
    let waited = daemon.submit(&format!(
        r#"{{"op":"job-wait","job_id":"{id}","timeout_ms":300000}}"#
    ));
    let job = &waited.get("result").get("jobs").as_arr()[0];
    assert!(
        job.get("adjusted")
            .as_arr()
            .iter()
            .any(|r| r.get("field").as_str() == "coverage.cuts.0.size"
                && r.get("why").as_str() == "not_used_by_shot"),
        "{job:?}"
    );
}
