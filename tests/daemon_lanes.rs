//! One `serve` daemon runs a heavy sequence while light requests (1-frame stills, a dry run)
//! arrive: the lights wait only for each other and a frame boundary of the sequence, never for
//! the whole sequence. A synchronous request is a job while it runs: listed, cancelable, and
//! its result is kept when its client left.
mod common;

use common::{TempDir, bin, json::Val, json::parse_json, json_quote};
use std::{
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

fn cmd(renderer: &str) -> Command {
    let mut c = Command::new(bin());
    c.env_remove("FORMFRAME_PIPE")
        .env("FORMFRAME_TEST_NAMESPACE", "pipes")
        .env_remove("FORMFRAME_LIGHT_FRAMES")
        .env("FORMFRAME_RENDERER", renderer)
        // one render slot and one root thread: before lanes every light request queued behind
        // the sequence for all of it
        .env("FORMFRAME_THREADS", "1")
        .env("FORMFRAME_RENDERS", "1")
        .env("FORMFRAME_NO_PIN", "1");
    c
}

/// A `serve` child on its own `--pipe`; dropping it kills only that child.
struct Daemon {
    child: Child,
    pipe: String,
    renderer: &'static str,
}
impl Daemon {
    fn start(tag: &str, renderer: &'static str) -> Self {
        let pipe = format!("lanes-{tag}-{}", std::process::id());
        let mut child = cmd(renderer)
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
            renderer,
        }
    }

    fn client(&self, job: &str) -> Child {
        let mut child = cmd(self.renderer)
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
        child
    }

    /// The reply; a request error is a reply too (`error`), a client failure is not.
    fn submit(&self, job: &str) -> Val {
        let out = self.client(job).wait_with_output().unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
        let res = parse_json(&stdout);
        assert!(
            res.get("metrics").get("server_pid").as_f64() as u32 == self.child.id(),
            "{stdout}{}",
            String::from_utf8_lossy(&out.stderr)
        );
        res
    }

    fn control(&self, op: &str, job_id: &str) -> Val {
        let wait = if op == "job-wait" {
            r#","timeout_ms":300000"#
        } else {
            ""
        };
        self.submit(&format!(
            r#"{{"op":"{op}","job_id":{}{wait}}}"#,
            json_quote(job_id)
        ))
    }

    /// The first running record of `op` that has rendered at least one frame.
    fn wait_running(&self, op: &str) -> String {
        let deadline = Instant::now() + Duration::from_secs(120);
        loop {
            let list = self.submit(r#"{"op":"job-list","status":"running"}"#);
            let found = list.get("result").get("jobs").as_arr().iter().find(|j| {
                j.get("op").as_str() == op
                    && matches!(j.get("progress"), Val::Obj(_))
                    && j.get("progress").get("done").as_f64() >= 1.0
            });
            if let Some(j) = found {
                return j.get("job_id").as_str().to_owned();
            }
            assert!(Instant::now() < deadline, "no running {op} listed");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn listed(&self, job_id: &str) -> bool {
        self.submit(r#"{"op":"job-list"}"#)
            .get("result")
            .get("jobs")
            .as_arr()
            .iter()
            .any(|j| j.get("job_id").as_str() == job_id)
    }
}
impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn shot(model: &Path, out: &Path, size: [usize; 2], frames: &str) -> String {
    format!(
        r#"{{"op":"shot","model":{},"clip":"Action","fps":24,"width":{},"height":{},"quality":"fast","passes":["rgb"],"camera":{{"pos":[0,1,3],"target":[0,0.8,0],"fov_deg":40}},{frames},"output":{}}}"#,
        json_quote(&model.to_string_lossy()),
        size[0],
        size[1],
        json_quote(&out.to_string_lossy())
    )
}

fn sequence(model: &Path, out: &Path, size: [usize; 2], frames: usize) -> String {
    shot(
        model,
        out,
        size,
        &format!(
            r#""format":"png_seq","start_frame":0,"end_frame":{}"#,
            frames - 1
        ),
    )
}

fn metric(res: &Val, key: &str) -> f64 {
    match res.get("metrics").get(key) {
        Val::Null => 0.0,
        v => v.as_f64(),
    }
}

/// The PNG frames in `dir` by name.
fn frames_of(dir: &Path) -> Vec<(std::ffi::OsString, Vec<u8>)> {
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "png"))
        .map(|p| {
            (
                p.file_name().unwrap().to_owned(),
                std::fs::read(&p).unwrap(),
            )
        })
        .collect();
    files.sort();
    files
}

/// Frames of the short sequence that times one heavy frame.
const PROBE_FRAMES: usize = 60;
/// How many times the window a light-request bound needs the heavy sequence runs for.
const LENGTH_MARGIN: f64 = 3.;
/// Upper limit of the heavy sequence, so a slow machine cannot make the test run for hours.
const MAX_FRAMES: usize = 6000;

/// Length of the heavy sequence: the base length of the lane, or longer when the four light
/// requests (`light_s` each, measured alone) and the bound's margin would not fit
/// `LENGTH_MARGIN` times in half the sequence at `frame_s` per frame.
fn sequence_frames(on: &str, light_s: f64, frame_s: f64) -> usize {
    let base = if on == "cpu" { 720 } else { 360 };
    // the final check: walls + 2 frames + 0.5 s < sequence / 2
    let window = 2. * (4. * light_s + 0.5) + 4. * frame_s;
    let need = (LENGTH_MARGIN * window / frame_s.max(1e-4)).ceil() as usize;
    need.clamp(base, MAX_FRAMES)
}

#[test]
fn the_heavy_sequence_grows_on_fast_machines_and_keeps_its_base_length_on_slow_ones() {
    // the Windows runner that failed: 720 frames in 4.16 s; lights about 0.3 s each
    let fast = sequence_frames("cpu", 0.3, 4.16 / 720.);
    assert!(fast as f64 * 4.16 / 720. >= 3. * (2. * 1.7), "{fast}");
    assert_eq!(sequence_frames("cpu", 0.05, 0.05), 720);
    assert_eq!(sequence_frames("gpu", 0.05, 0.05), 360);
    assert_eq!(sequence_frames("cpu", 5., 1e-6), MAX_FRAMES);
}

/// Renders a sequence alone, then again while three stills and a dry run arrive; skips when the
/// stills do not render on `on` under `FORMFRAME_RENDERER=renderer`.
fn lights_beside_heavy(
    renderer: &'static str,
    on: &str,
    light_size: [usize; 2],
    heavy_size: [usize; 2],
) {
    let work = TempDir::new(&format!("daemon_lanes_{on}"));
    common::fixtures::build_action_gltf(work.path(), "hero", [0.75, 0.45, 0.35, 1.0], 1.0);
    let model = work.path().join("hero.gltf");
    let daemon = Daemon::start(on, renderer);
    let still = |i: usize| {
        shot(
            &model,
            &work.path().join(format!("still{i}.png")),
            light_size,
            r#""frame":0"#,
        )
    };
    // warm the model cache, so the stills below measure scheduling and not a first load
    let solo = daemon.submit(&still(99));
    assert_eq!(solo.get("error"), &Val::Null, "{solo:?}");
    if solo.get("result").get("renderer").as_str() != on {
        if on == "gpu" {
            common::gpu_skip("gpu lanes (no gpu renderer active)");
        } else {
            eprintln!("Skipping {on} lanes (no {on} renderer active)");
        }
        return;
    }
    // The sequence must outlast the light requests several times over, or the bound below cannot
    // tell lanes from none. Its length comes from this machine's speed: a warm still and a short
    // sequence time one light request and one frame, and the sequence then runs for at least
    // LENGTH_MARGIN times the window the bound needs (fixed lengths ended too early on fast
    // runners: 720 frames took 4.2 s on a Windows runner).
    let warm = daemon.submit(&still(98));
    assert_eq!(warm.get("error"), &Val::Null, "{warm:?}");
    let light_s = metric(&warm, "wall_s");
    let probe = daemon.submit(&sequence(
        &model,
        &work.path().join("probe"),
        heavy_size,
        PROBE_FRAMES,
    ));
    assert_eq!(probe.get("error"), &Val::Null, "{probe:?}");
    let probe_frame_s = metric(&probe, "wall_s") / PROBE_FRAMES as f64;
    let frames = sequence_frames(on, light_s, probe_frame_s);
    let alone = daemon.submit(&sequence(
        &model,
        &work.path().join("alone"),
        heavy_size,
        frames,
    ));
    assert_eq!(alone.get("error"), &Val::Null, "{alone:?}");
    let frame_s = metric(&alone, "wall_s") / frames as f64;

    let heavy = daemon.client(&sequence(
        &model,
        &work.path().join("seq"),
        heavy_size,
        frames,
    ));
    let heavy_id = daemon.wait_running("shot");
    let plan = sequence(&model, &work.path().join("plan"), heavy_size, frames);
    let lights: Vec<String> = (0..3)
        .map(still)
        .chain([plan.replacen('{', r#"{"dry_run":true,"#, 1)])
        .collect();
    let replies: Vec<Val> = std::thread::scope(|s| {
        let sent: Vec<_> = lights
            .iter()
            .map(|job| s.spawn(|| daemon.submit(job)))
            .collect();
        sent.into_iter().map(|h| h.join().unwrap()).collect()
    });
    // every light reply came while the sequence still ran
    let status = daemon.control("job-status", &heavy_id);
    assert_eq!(
        status.get("result").get("status").as_str(),
        "running",
        "the sequence ended before the lights: {status:?}"
    );
    let out = heavy.wait_with_output().unwrap();
    let heavy_res = parse_json(&String::from_utf8_lossy(&out.stdout));
    assert_eq!(heavy_res.get("error"), &Val::Null, "{heavy_res:?}");
    let heavy_wall = metric(&heavy_res, "wall_s");
    let walls: f64 = replies.iter().map(|r| metric(r, "wall_s")).sum();
    for res in &replies {
        assert_eq!(res.get("error"), &Val::Null, "{res:?}");
        // A light request waits for the lights ahead of it in its own lane (one render slot, so
        // at most all the other lights' run time) and for the sequence to reach a frame boundary
        // (it lends the GPU there): two frames cover the frame in flight and the one being read
        // back. 0.5 s covers process and pipe scheduling.
        let bound = (walls - metric(res, "wall_s")) + 2.0 * frame_s + 0.5;
        let waited = metric(res, "queue_wait_s") + metric(res, "gpu_wait_s");
        assert!(
            waited <= bound,
            "light request waited {waited:.2}s, bound {bound:.2}s (sequence {heavy_wall:.2}s): {res:?}"
        );
        // waits for the root thread are not metered; the run time shows them
        let wall = metric(res, "wall_s");
        assert!(
            wall < heavy_wall / 2.0,
            "light request took {wall:.2}s of {heavy_wall:.2}s"
        );
    }
    // the bound must be far below a whole sequence, or the test cannot tell lanes from none
    assert!(
        walls + 2.0 * frame_s + 0.5 < heavy_wall / 2.0,
        "sequence too short ({heavy_wall:.2}s) to tell"
    );
    if on == "gpu" {
        // the sequence did lend the GPU: it waited for the stills between two frames
        assert!(metric(&heavy_res, "gpu_wait_s") > 0.0, "{heavy_res:?}");
    }
    // lending ends the shot and begins it again from the same setup: the frames are the same
    let (a, b) = (
        frames_of(&work.path().join("alone")),
        frames_of(&work.path().join("seq")),
    );
    assert!(
        a.len() == b.len() && a.len() >= frames,
        "{} and {} frames",
        a.len(),
        b.len()
    );
    for ((name, x), (_, y)) in a.iter().zip(&b) {
        assert!(x == y, "{name:?} differs after lending the GPU");
    }
}

#[test]
fn light_requests_do_not_wait_for_a_cpu_sequence() {
    lights_beside_heavy("cpu", "cpu", [160, 96], [480, 270]);
}

#[test]
fn light_stills_borrow_the_gpu_between_frames_of_a_gpu_sequence() {
    // 1280x720 makes `auto` wait for a busy GPU instead of falling back to CPU at once
    lights_beside_heavy("auto", "gpu", [1280, 720], [1280, 720]);
}

#[test]
fn a_synchronous_request_is_a_job_while_it_runs() {
    let work = TempDir::new("daemon_lanes_sync_job");
    common::fixtures::build_action_gltf(work.path(), "hero", [0.75, 0.45, 0.35, 1.0], 1.0);
    let model = work.path().join("hero.gltf");
    let daemon = Daemon::start("sync", "cpu");

    // listed with its progress, and job-cancel stops it
    let canceled = daemon.client(&sequence(&model, &work.path().join("a"), [480, 270], 2000));
    let id = daemon.wait_running("shot");
    let status = daemon.control("job-status", &id).get("result").clone();
    assert_eq!(status.get("status").as_str(), "running", "{status:?}");
    assert!(
        status.get("progress").get("total").as_f64() >= 2000.0,
        "{status:?}"
    );
    daemon.control("job-cancel", &id);
    let out = canceled.wait_with_output().unwrap();
    let reply = parse_json(&String::from_utf8_lossy(&out.stdout));
    assert_ne!(reply.get("error"), &Val::Null, "{reply:?}");
    // the reply reached its client, so the record is gone
    assert!(!daemon.listed(&id));

    // a client that left does not stop the request; its result waits in the registry
    let mut left = daemon.client(&sequence(&model, &work.path().join("b"), [160, 96], 240));
    let id = daemon.wait_running("shot");
    left.kill().unwrap();
    let _ = left.wait();
    let waited = daemon.control("job-wait", &id);
    let job = &waited.get("result").get("jobs").as_arr()[0];
    assert_eq!(job.get("status").as_str(), "done", "{waited:?}");
    assert_ne!(job.get("result"), &Val::Null, "{waited:?}");
    assert!(work.path().join("b").is_dir());
    // listed again once the server found the client gone
    let deadline = Instant::now() + Duration::from_secs(10);
    while !daemon.listed(&id) {
        assert!(
            Instant::now() < deadline,
            "the undelivered reply was not kept"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}
