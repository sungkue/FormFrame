//! A long-lived `serve` daemon fed a stream of new model files keeps its caches inside the
//! `FORMFRAME_CACHE_MB` budget, reports their size and evictions, and splits waiting from running.
mod common;

use common::{TempDir, bin, glb::build_glb, json::Val, json::parse_json, json_quote};
use std::{
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Child, Command, Stdio},
};

const PAD: usize = 200 << 10;

fn cmd(cache_mb: usize, renderer: &str) -> Command {
    let mut c = Command::new(bin());
    c.env_remove("FORMFRAME_PIPE")
        .env("FORMFRAME_TEST_NAMESPACE", "pipes")
        .env_remove("FORMFRAME_CACHE_TTL_S")
        .env("FORMFRAME_CACHE_MB", cache_mb.to_string())
        .env("FORMFRAME_RENDERER", renderer)
        .env("FORMFRAME_THREADS", "1")
        .env("FORMFRAME_RENDERS", "1")
        .env("FORMFRAME_NO_PIN", "1");
    c
}

/// A `serve` child on its own `--pipe`; dropping it kills only that child.
struct Daemon {
    child: Child,
    pipe: String,
    cache_mb: usize,
    renderer: &'static str,
}
impl Daemon {
    fn start(tag: &str, cache_mb: usize, renderer: &'static str) -> Self {
        let pipe = format!("cache-{tag}-{}", std::process::id());
        let mut child = cmd(cache_mb, renderer)
            .args(["serve", "--pipe", &pipe])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(child.stderr.take().unwrap()).lines();
        let ready = lines.next().unwrap().unwrap();
        assert!(ready.starts_with("ready "), "{ready}");
        // Drain the per-request log so the daemon never blocks on a full stderr pipe.
        std::thread::spawn(move || lines.for_each(drop));
        Self {
            child,
            pipe,
            cache_mb,
            renderer,
        }
    }

    fn submit(&self, job: &str) -> Val {
        let mut child = cmd(self.cache_mb, self.renderer)
            .args(["submit", "--pipe", &self.pipe, "--json", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(job.as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(
            out.status.success(),
            "{stdout}{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let res = parse_json(&stdout);
        assert_eq!(
            res.get("metrics").get("server_pid").as_f64() as u32,
            self.child.id()
        );
        res
    }
}
impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A one-node GLB with a known minimum retained size.
fn padded_glb(path: &Path, salt: usize, bytes: usize) {
    let doc = format!(
        r#"{{"asset":{{"version":"2.0"}},"buffers":[{{"byteLength":{bytes}}}],"nodes":[{{"name":"v{salt}"}}]}}"#
    );
    let mut bin = vec![0u8; bytes];
    bin[0] = salt as u8;
    std::fs::write(path, build_glb(&doc, &bin)).unwrap();
}

#[test]
fn unique_models_stay_inside_the_cache_budget_and_waits_are_reported() {
    let work = TempDir::new("cache_bounds");
    let cache_mb = 1;
    let daemon = Daemon::start("models", cache_mb, "cpu");
    let budget = (cache_mb << 20) as f64;
    let versions = 10;
    let mut last = None;
    for v in 0..versions {
        // a new file per version, as a client exporting a temporary GLB per revision does
        let model = work.path().join(format!("rev{v}.glb"));
        padded_glb(&model, v, PAD);
        let res = daemon.submit(&format!(
            r#"{{"op":"inspect","model":{},"deep":true,"compact":true}}"#,
            json_quote(&model.to_string_lossy())
        ));
        let metrics = res.get("metrics");
        let wall = metrics.get("wall_s").as_f64();
        for wait in ["queue_wait_s", "gpu_wait_s"] {
            let s = metrics.get(wait).as_f64();
            assert!((0.0..=wall).contains(&s), "{wait} {s} vs wall_s {wall}");
        }
        let cache = metrics.get("cache");
        // the budgets do not change from job to job: `job-list` names them, the reply does not
        assert_eq!(*cache.get("model_budget_bytes"), Val::Null, "{cache:?}");
        let list = daemon.submit(r#"{"op":"job-list"}"#);
        let budgets = list.get("result").get("cache");
        assert_eq!(budgets.get("shared_budget_bytes").as_f64(), budget);
        assert_eq!(budgets.get("model_budget_bytes").as_f64(), budget);
        assert_eq!(budgets.get("gpu_resident_budget_bytes").as_f64(), budget);
        assert!(budgets.get("job_history_budget_bytes").as_f64() >= (64 << 20) as f64);
        let bytes = cache.get("model_bytes").as_f64();
        let shared = budgets.get("shared_bytes").as_f64();
        assert!(bytes <= shared && shared <= budget, "{budgets:?}");
        assert!(cache.get("model_entries").as_f64() >= 1.0, "{cache:?}");
        last = Some(budgets.clone());
    }
    let cache = last.unwrap();
    let entries = cache.get("model_entries").as_f64() as usize;
    assert!((3..=5).contains(&entries), "{cache:?}");
    assert_eq!(
        cache.get("shared_evictions").as_f64() as usize,
        versions - entries
    );
}

#[test]
fn a_large_model_can_displace_cached_parts_and_be_reused() {
    let work = TempDir::new("cache_shared");
    let daemon = Daemon::start("shared", 1, "cpu");
    let make = |file: &str, radius: f64| {
        let output = json_quote(&work.path().join(file).to_string_lossy());
        let res = daemon.submit(&format!(
            r#"{{"op":"make-model","output":{output},"parts":{{"orb":{{"sphere":{{"r":{radius},"segs":64,"rings":48}},"mat":"stone"}}}}}}"#
        ));
        res.get("result").get("totals").get("cached").as_f64()
    };
    assert_eq!(make("first.glb", 0.4), 0.0);
    assert_eq!(make("copy.glb", 0.4), 1.0);
    assert_eq!(make("edited.glb", 0.5), 0.0);
    let list = daemon.submit(r#"{"op":"job-list"}"#);
    let cache = list.get("result").get("cache");
    assert!(cache.get("parts_bytes").as_f64() > (128 << 10) as f64);
    let hits = cache.get("shared_hits").as_f64();
    assert!(hits >= 1.0);

    // A single model larger than the old model allowance needs space held by parts.
    let path = work.path().join("large.glb");
    padded_glb(&path, 7, 896 << 10);
    let inspect = format!(
        r#"{{"op":"inspect","model":{},"deep":true,"compact":true}}"#,
        json_quote(&path.to_string_lossy())
    );
    for event in ["model_load", "model_hit"] {
        let res = daemon.submit(&inspect);
        assert_eq!(
            res.get("metrics").get("cache_events").get(event).as_f64(),
            1.0
        );
    }
    let list = daemon.submit(r#"{"op":"job-list"}"#);
    let cache = list.get("result").get("cache");
    assert!(cache.get("shared_hits").as_f64() > hits);
    assert!(cache.get("shared_evictions").as_f64() >= 1.0);
    assert!(cache.get("model_bytes").as_f64() >= (896 << 10) as f64);
    assert!(cache.get("shared_bytes").as_f64() <= (1 << 20) as f64);
    assert_eq!(*cache.get("parts_entries"), Val::Null, "{cache:?}");
    assert_eq!(make("again.glb", 0.4), 0.0);
}

#[test]
fn a_single_worker_reuses_twenty_four_models_and_reloads_one_change() {
    let work = TempDir::new("cache_reuse");
    let daemon = Daemon::start("reuse", 1024, "cpu");
    for pass in 0..2 {
        for i in 0..24 {
            let model = work.path().join(format!("tile{i}.glb"));
            if pass == 0 || i == 13 {
                padded_glb(&model, i + pass * 24, PAD);
            }
            let res = daemon.submit(&format!(
                r#"{{"op":"inspect","model":{},"deep":true,"compact":true}}"#,
                json_quote(&model.to_string_lossy())
            ));
            let events = res.get("metrics").get("cache_events");
            let event = if pass == 0 || i == 13 {
                "model_load"
            } else {
                "model_hit"
            };
            assert_eq!(events.get(event).as_f64(), 1.0, "{res:?}");
        }
    }
    let list = daemon.submit(r#"{"op":"job-list"}"#);
    let cache = list.get("result").get("cache");
    assert_eq!(cache.get("model_entries").as_f64(), 24.0);
    let events = cache.get("model_events");
    assert_eq!(events.get("model_load").as_f64(), 25.0);
    assert_eq!(events.get("model_hit").as_f64(), 23.0);
    assert_eq!(events.get("model_evict_changed").as_f64(), 1.0);
}

#[test]
fn gpu_resident_assets_of_new_files_do_not_outlive_a_zero_budget() {
    let work = TempDir::new("cache_bounds_gpu");
    let daemon = Daemon::start("gpu", 0, "auto");
    for v in 0..3 {
        let name = format!("rev{v}");
        common::fixtures::build_action_gltf(work.path(), &name, [0.75, 0.45, 0.35, 1.0], 1.0);
        let model = work.path().join(format!("{name}.gltf"));
        let out = work.path().join(format!("{name}.png"));
        let res = daemon.submit(&format!(
            r#"{{"op":"shot","model":{},"clip":"Action","renderer":"auto","camera":{{"pos":[0,1,3],"target":[0,0.5,0],"fov_deg":40}},"frame":0,"width":64,"height":64,"output":{}}}"#,
            json_quote(&model.to_string_lossy()),
            json_quote(&out.to_string_lossy())
        ));
        let list = daemon.submit(r#"{"op":"job-list"}"#);
        let budgets = list.get("result").get("cache");
        for key in ["shared_bytes", "shared_entries", "model_entries"] {
            assert_eq!(*budgets.get(key), Val::Null, "{budgets:?}");
        }
        let result = res.get("result");
        if result.get("renderer") != &Val::Str("gpu".into()) {
            common::gpu_skip("Skipping GPU resident cache bound (no hardware OpenGL GPU active)");
            return;
        }
        let metrics = res.get("metrics");
        let cache = metrics.get("cache");
        // a cache field that is 0 is left out
        let n = |k: &str| match cache.get(k) {
            Val::Null => 0.0,
            v => v.as_f64(),
        };
        assert_eq!(
            *budgets.get("gpu_resident_budget_bytes"),
            Val::Null,
            "0 is left out"
        );
        // every upload is freed when its shot ends, so nothing stays resident
        assert_eq!(n("gpu_resident_entries"), 0.0, "{cache:?}");
        assert_eq!(n("gpu_resident_bytes"), 0.0, "{cache:?}");
        let uploads = metrics.get("gpu_cache").get("resident_uploads").as_f64();
        assert!(uploads >= 1.0, "{metrics:?}");
        assert!(
            n("gpu_resident_evictions") >= uploads,
            "{cache:?} vs {uploads} uploads"
        );
    }
}
