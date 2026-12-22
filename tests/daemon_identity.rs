//! Compatible clients share one daemon, and the shot gate keeps its state in the client's
//! `FORMFRAME_AUTOTUNE_DIR` even when the render runs in the daemon.
mod common;

use common::{TempDir, bin, json::parse_json};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
};

/// One isolated endpoint per test, independent of client path, temp folder and pipe alias.
fn cmd(exe: &Path, temp: &Path) -> Command {
    let endpoint = match temp.file_name().unwrap().to_str() {
        Some("client-tmp" | "daemon-tmp") => 1,
        Some("engine-tmp") => 4,
        _ => 0,
    };
    let mut c = Command::new(exe);
    c.env_remove("FORMFRAME_PIPE")
        .env_remove("FORMFRAME_NO_DAEMON")
        .env(
            "FORMFRAME_TEST_NAMESPACE",
            format!("{:016x}{endpoint:016x}", std::process::id()),
        )
        .env_remove("FORMFRAME_AUTOTUNE_DIR")
        .env_remove("FORMFRAME_AUTOTUNE")
        .env("FORMFRAME_RENDERER", "cpu")
        .env("FORMFRAME_THREADS", "1")
        .env("FORMFRAME_RENDERS", "1")
        .env("FORMFRAME_NO_PIN", "1")
        .envs([("TEMP", temp), ("TMP", temp), ("TMPDIR", temp)]);
    c
}

fn copy_exe(dir: &Path) -> PathBuf {
    let exe = dir.join(Path::new(bin()).file_name().unwrap());
    fs::copy(bin(), &exe).unwrap();
    exe
}

struct Daemon(Child);
impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn serve(exe: &Path, temp: &Path, args: &[&str]) -> Daemon {
    let mut child = cmd(exe, temp)
        .arg("serve")
        .args(args)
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
    Daemon(child)
}

/// Returns the daemon pid that answered, or the error text.
fn submit(exe: &Path, temp: &Path, args: &[&str], job: &str) -> Result<u32, String> {
    let mut child = cmd(exe, temp)
        .arg("submit")
        .args(args)
        .args(["--json", "-"])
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
    if !out.status.success() {
        return Err(stdout + &String::from_utf8_lossy(&out.stderr));
    }
    Ok(parse_json(&stdout)
        .get("metrics")
        .get("server_pid")
        .as_f64() as u32)
}

const PING: &str = r#"{"op":"job-list"}"#;

#[test]
fn concurrent_aliases_and_copies_share_one_daemon() {
    let (a, b, temp) = (
        TempDir::new("ident_a"),
        TempDir::new("ident_b"),
        TempDir::new("ident_tmp"),
    );
    let (exe_a, exe_b) = (copy_exe(a.path()), copy_exe(b.path()));
    let tmp = temp.path();
    let daemon = serve(&exe_a, tmp, &[]);
    let pid = daemon.0.id();

    assert_eq!(submit(&exe_a, tmp, &[], PING), Ok(pid));
    if cfg!(windows) {
        // Same file, other spelling.
        let shouted = PathBuf::from(exe_a.to_string_lossy().to_uppercase());
        assert_eq!(submit(&shouted, tmp, &[], PING), Ok(pid));
    }
    std::thread::scope(|scope| {
        for i in 0..12 {
            let exe = &exe_b;
            scope.spawn(move || {
                let alias = format!("agent-{i}");
                if i % 3 == 0 {
                    let mut client = cmd(exe, tmp)
                        .args(["stream", "--pipe", &alias, "--threads", "3"])
                        .stdin(Stdio::piped())
                        .stdout(Stdio::piped())
                        .spawn()
                        .unwrap();
                    writeln!(
                        client.stdin.take().unwrap(),
                        r#"{{"jobs":[{PING},{PING}]}}"#
                    )
                    .unwrap();
                    let out = client.wait_with_output().unwrap();
                    assert!(out.status.success());
                    let rows = parse_json(&String::from_utf8(out.stdout).unwrap());
                    let rows = rows.get("rows").as_arr();
                    assert_eq!(rows.len(), 2);
                    for row in rows {
                        assert_eq!(row.get("metrics").get("server_pid").as_f64() as u32, pid);
                    }
                } else {
                    let flag = if i % 3 == 1 {
                        "--standalone"
                    } else {
                        "--auto-start"
                    };
                    assert_eq!(submit(exe, tmp, &["--pipe", &alias, flag], PING), Ok(pid));
                }
            });
        }
    });
    // A shared daemon outlives its clients, so EOF must explicitly drain this stream's jobs.
    for mode in ["stream", "submit"] {
        let mut command = cmd(&exe_b, tmp);
        command.current_dir(tmp).arg(mode).arg("--json");
        if mode == "submit" {
            command.args(["--standalone", "-"]);
        }
        let mut client = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        writeln!(client.stdin.take().unwrap(),
            r#"{{"op":"sound","async":true,"duration_s":1,"layers":[{{"id":"cue","preset":"impact"}}],"output":"{mode}.wav"}}"#
        ).unwrap();
        let out = client.wait_with_output().unwrap();
        let text = String::from_utf8(out.stdout).unwrap();
        assert!(out.status.success(), "{text}");
        let reply = parse_json(&text);
        let row = if mode == "stream" {
            &reply.get("rows").as_arr()[0]
        } else {
            &reply
        };
        assert_eq!(row.get("metrics").get("server_pid").as_f64() as u32, pid);
        assert!(tmp.join(format!("{mode}.wav")).is_file(), "{text}");
    }
    let mut other = Daemon(
        cmd(&exe_b, tmp)
            .args(["serve", "--pipe", "other"])
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut first = String::new();
    BufReader::new(other.0.stderr.take().unwrap())
        .read_line(&mut first)
        .unwrap();
    assert!(!first.starts_with("ready "), "second daemon started");
    assert!(!other.0.wait().unwrap().success());
    assert_eq!(submit(&exe_b, tmp, &[], PING), Ok(pid));
}

/// Default endpoints keep editions apart; the handshake still refuses one that gets through.
#[test]
fn a_foreign_identity_is_refused_and_the_daemon_keeps_serving() {
    let temp = TempDir::new("ident_foreign");
    // `cmd` gives every ordinary temp folder of this process one endpoint; this test needs its own.
    let namespace = format!("{:016x}{:016x}", std::process::id(), 2);
    let mut child = cmd(Path::new(bin()), temp.path())
        .env("FORMFRAME_TEST_NAMESPACE", &namespace)
        .arg("serve")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let pid = child.id();
    let mut lines = BufReader::new(child.stderr.take().unwrap()).lines();
    let _daemon = Daemon(child);
    let ready = lines.next().unwrap().unwrap();
    std::thread::spawn(move || lines.for_each(drop));
    assert!(ready.starts_with("ready "), "{ready}");
    let endpoint = ready.split(' ').nth(1).unwrap();

    #[cfg(windows)]
    let mut conn = fs::File::options()
        .read(true)
        .write(true)
        .open(endpoint)
        .unwrap();
    #[cfg(unix)]
    let mut conn = std::os::unix::net::UnixStream::connect(endpoint).unwrap();
    conn.write_all(&0u64.to_le_bytes()).unwrap();
    conn.write_all(&(PING.len() as u32).to_le_bytes()).unwrap();
    conn.write_all(PING.as_bytes()).unwrap();
    let mut len = [0; 4];
    conn.read_exact(&mut len).unwrap();
    let mut reply = vec![0; u32::from_le_bytes(len) as usize];
    conn.read_exact(&mut reply).unwrap();
    let reply = String::from_utf8(reply).unwrap();
    assert!(reply.contains("incompatible FormFrame daemon"), "{reply}");

    let job = temp.path().join("ping.json");
    fs::write(&job, PING).unwrap();
    let out = cmd(Path::new(bin()), temp.path())
        .env("FORMFRAME_TEST_NAMESPACE", &namespace)
        .args(["submit", "--json"])
        .arg(&job)
        .output()
        .unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(out.status.success(), "{text}");
    let served = parse_json(&text);
    assert_eq!(served.get("metrics").get("server_pid").as_f64() as u32, pid);
}

#[test]
fn client_autotune_dir_holds_the_gate_state_of_daemon_renders() {
    let (bin_dir, work) = (TempDir::new("tune_bin"), TempDir::new("tune_work"));
    let (daemon_tmp, client_tmp) = (
        work.path().join("daemon-tmp"),
        work.path().join("client-tmp"),
    );
    fs::create_dir_all(&daemon_tmp).unwrap();
    fs::create_dir_all(&client_tmp).unwrap();
    let exe = copy_exe(bin_dir.path());
    let daemon = serve(&exe, &daemon_tmp, &[]);
    common::fixtures::build_action_gltf(work.path(), "hero", [0.75, 0.45, 0.35, 1.0], 1.0);
    let job = work.path().join("scene.json");
    fs::write(
        &job,
        r#"{"op":"shot","model":"hero.gltf","clip":"Action","camera":{"pos":[0,1,3],"target":[0,0.5,0],"fov_deg":40},"bloom":{"intensity":0.4},"frame":0,"width":32,"height":32,"output":"out.png"}"#,
    )
    .unwrap();
    // A relative root: the client resolves it, so daemon-rendered cells land there too.
    let run = |args: &[&str]| {
        let out = cmd(&exe, &client_tmp)
            .env("FORMFRAME_AUTOTUNE_DIR", "tune")
            .current_dir(work.path())
            .args(args)
            .arg(&job)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(
            out.status.success(),
            "{stdout}{}",
            String::from_utf8_lossy(&out.stderr)
        );
        parse_json(&stdout)
    };
    let shot = run(&["shot", "--autotune", "--json"]);
    assert_eq!(
        shot.get("metrics").get("server_pid").as_f64() as u32,
        daemon.0.id()
    );
    let explored = run(&["explore", "bloom.intensity", "--json"]);
    let sheet = explored
        .get("result")
        .get("auto_explore")
        .get("sheet")
        .as_str()
        .to_owned();

    let tune = work.path().join("tune");
    // macOS exposes the same temporary directory as both /var and /private/var.
    assert!(
        Path::new(&sheet)
            .canonicalize()
            .unwrap()
            .starts_with(tune.canonicalize().unwrap()),
        "{sheet}"
    );
    let shard = fs::read_dir(tune.join("explore"))
        .unwrap()
        .flatten()
        .find(|e| e.path().is_dir())
        .unwrap()
        .path();
    assert!(
        shard.join("cell-1.png").is_file(),
        "daemon-rendered cell missing"
    );
    for tmp in [&daemon_tmp, &client_tmp] {
        assert!(
            !tmp.join("formframe-autotune").exists(),
            "gate state leaked into {}",
            tmp.display()
        );
    }
}

#[test]
fn no_daemon_flag_and_env_run_in_process_without_spawning_daemon() {
    let temp = TempDir::new("ident_nodaemon");
    let namespace = format!("{:016x}{:016x}", std::process::id(), 3);
    let run = |args: &[&str], env_no_daemon: Option<&str>, job: &str| {
        let mut c = cmd(Path::new(bin()), temp.path());
        c.current_dir(temp.path())
            .env("FORMFRAME_TEST_NAMESPACE", &namespace)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(v) = env_no_daemon {
            c.env("FORMFRAME_NO_DAEMON", v);
        } else {
            c.env_remove("FORMFRAME_NO_DAEMON");
        }
        let mut child = c.spawn().unwrap();
        let pid = child.id();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(job.as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        (pid, out)
    };

    for (args, env_val) in [
        (&["submit", "--no-daemon", "--json", "-"][..], None),
        (&["submit", "--json", "-"][..], Some("1")),
    ] {
        let (pid, out) = run(args, env_val, PING);
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(
            out.status.success(),
            "{text}{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let reply = parse_json(&text);
        assert!(
            reply.get("result").get("jobs").as_arr().is_empty(),
            "{text}"
        );
        assert_eq!(reply.get("metrics").get("server_pid").as_f64() as u32, pid);
    }

    let (pid, out) = run(
        &["submit", "--no-daemon", "--json", "-"],
        None,
        r#"{"op":"sound","duration_s":0.25,"layers":[{"id":"cue","preset":"impact"}],"output":"nd.wav"}"#,
    );
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        out.status.success(),
        "{text}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let reply = parse_json(&text);
    assert_eq!(reply.get("metrics").get("server_pid").as_f64() as u32, pid);
    assert!(temp.path().join("nd.wav").is_file(), "{text}");

    let (_, bad) = run(
        &["submit", "--no-daemon", "--json", "-"],
        None,
        r#"{"op":"job-status","job_id":"j-1"}"#,
    );
    assert!(!bad.status.success(), "{bad:?}");
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&bad.stdout),
        String::from_utf8_lossy(&bad.stderr)
    );
    assert!(combined.contains("--no-daemon"), "{combined}");
}

/// A package update or a rebuild removes or replaces the file a running daemon was started from.
/// The daemon keeps answering batches, and its receipts name the engine it runs: an unreplaced
/// daemon of the same build reuses the product.
#[cfg(unix)]
#[test]
fn a_daemon_whose_executable_is_gone_runs_batches_and_names_its_own_engine() {
    for replaced in [false, true] {
        let (a, b, work) = (
            TempDir::new("engine_a"),
            TempDir::new("engine_b"),
            TempDir::new("engine_work"),
        );
        let (exe_a, exe_b) = (copy_exe(a.path()), copy_exe(b.path()));
        let tmp = work.path().join("engine-tmp");
        fs::create_dir_all(&tmp).unwrap();
        let job = work.path().join("batch.json");
        fs::write(
            &job,
            r#"{"op":"batch","root_dir":"out","actions":[{"name":"cue","version":"v1","steps":[{"id":"hit","op":"sound","duration_s":0.25,"layers":[{"id":"cue","preset":"impact"}]}]}]}"#,
        )
        .unwrap();
        let step = || {
            let out = cmd(&exe_b, &tmp)
                .args(["submit", "--json"])
                .arg(&job)
                .output()
                .unwrap();
            let text = String::from_utf8_lossy(&out.stdout).into_owned();
            assert!(out.status.success(), "replaced={replaced}: {text}");
            let reply = parse_json(&text);
            let actions = reply.get("result").get("actions").as_arr();
            (
                reply.get("metrics").get("server_pid").as_f64() as u32,
                actions[0].get("steps").as_arr()[0]
                    .get("status")
                    .as_str()
                    .to_owned(),
            )
        };

        let daemon = serve(&exe_a, &tmp, &[]);
        if replaced {
            let next = a.path().join("next");
            let mut bytes = fs::read(&exe_a).unwrap();
            bytes.push(0);
            fs::write(&next, bytes).unwrap();
            fs::rename(&next, &exe_a).unwrap();
        } else {
            fs::remove_file(&exe_a).unwrap();
        }
        assert_eq!(step(), (daemon.0.id(), "executed".to_owned()));
        drop(daemon);
        let intact = serve(&exe_b, &tmp, &[]);
        assert_eq!(step(), (intact.0.id(), "cached".to_owned()));
    }
}
