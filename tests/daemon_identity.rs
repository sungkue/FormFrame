//! Unnamed daemons are bound to one executable build, and the shot gate keeps its state in the client's
//! `FORMFRAME_AUTOTUNE_DIR` even when the render runs in the daemon.
mod common;

use common::{TempDir, bin, json::parse_json};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
};

/// Every child sees the default pipe (no name, no test namespace) and a private temp folder.
fn cmd(exe: &Path, temp: &Path) -> Command {
    let mut c = Command::new(exe);
    c.env_remove("FORMFRAME_PIPE")
        .env_remove("FORMFRAME_TEST_NAMESPACE")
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
fn unnamed_daemon_answers_only_its_own_build() {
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
    let other =
        submit(&exe_b, tmp, &[], PING).expect_err("a copy elsewhere must not reach A's daemon");
    assert!(
        other.contains("start formframe serve or use --auto-start"),
        "{other}"
    );

    // Rebuilt in place: same path, new mtime. A running image can be renamed but not overwritten on Windows.
    let old = a.path().join("previous.bin");
    fs::rename(&exe_a, &old).unwrap();
    fs::copy(&old, &exe_a).unwrap();
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
    fs::File::options()
        .write(true)
        .open(&exe_a)
        .unwrap()
        .set_modified(later)
        .unwrap();
    assert!(
        submit(&exe_a, tmp, &[], PING).is_err(),
        "a rebuilt executable must not reach the old daemon"
    );
    drop(daemon);

    // An explicit name is shared on purpose, across builds.
    let name = format!("ident-{}", std::process::id());
    let named = serve(&exe_a, tmp, &["--pipe", &name]);
    assert_eq!(
        submit(&exe_b, tmp, &["--pipe", &name], PING),
        Ok(named.0.id())
    );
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
    let ledgers = fs::read_dir(tune.join("ledger")).unwrap().count();
    assert!(
        ledgers >= 1,
        "no ledger under the client's FORMFRAME_AUTOTUNE_DIR"
    );
    assert!(Path::new(&sheet).starts_with(&tune), "{sheet}");
    let shard = fs::read_dir(tune.join("explore"))
        .unwrap()
        .flatten()
        .find(|e| e.path().is_dir())
        .unwrap()
        .path();
    assert!(shard.join("step-1.png").is_file(), "checkpoint missing");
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
