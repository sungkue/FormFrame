#![allow(dead_code)]

pub mod fixtures;
pub mod glb;
pub mod json;
pub mod png;

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

pub fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_formframe")
}

pub struct TempDir(PathBuf);
impl TempDir {
    pub fn new(name: &str) -> Self {
        // the clock alone repeats between tests started in the same tick
        static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let p = std::env::temp_dir().join(format!(
            "formframe_{name}_{}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        fs::create_dir_all(&p).unwrap();
        Self(p)
    }
    pub fn path(&self) -> &Path {
        &self.0
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub fn run_cli(args: &[&str], stdin: Option<&str>, cwd: Option<&Path>) -> Output {
    let mut cmd = Command::new(bin());
    cmd.args(args).stdout(Stdio::piped()).stderr(Stdio::piped());
    if let Some(cwd) = cwd {
        cmd.current_dir(cwd);
    }
    if stdin.is_some() {
        cmd.stdin(Stdio::piped());
    }
    let mut child = cmd.spawn().unwrap();
    if let Some(input) = stdin {
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
    }
    child.wait_with_output().unwrap()
}

pub fn run_json(job: &str) -> String {
    let out = run_cli(&["submit", "--standalone", "--json", "-"], Some(job), None);
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(
        out.status.success(),
        "formframe failed:\nstdout: {stdout}\nstderr: {stderr}"
    );
    stdout
}

pub fn json_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

pub fn extract_str<'a>(json: &'a str, key: &str) -> Option<&'a str> {
    let pat = format!("\"{key}\":\"");
    let idx = json.find(&pat)? + pat.len();
    let end = json[idx..].find('"')?;
    Some(&json[idx..idx + end])
}

pub fn mae_rgb(a: &[u8], b: &[u8]) -> f64 {
    assert_eq!(a.len(), b.len());
    a.iter()
        .zip(b)
        .map(|(&x, &y)| (x as f64 - y as f64).abs())
        .sum::<f64>()
        / a.len() as f64
}

pub fn dist(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

pub fn esc_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "\\\\")
}

pub fn run_cli_parsed(dir: &Path, threads: Option<usize>, job_json: &str) -> (String, json::Val) {
    let thread_count = threads.map(|t| t.to_string());
    let mut args = vec!["submit", "--standalone"];
    if let Some(ref t) = thread_count {
        args.extend(["--threads", t.as_str()]);
    }
    args.extend(["--json", "-"]);
    let out = run_cli(&args, Some(job_json), Some(dir));
    let stdout = String::from_utf8(out.stdout).unwrap();
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(
        out.status.success(),
        "formframe failed:\nstdout={stdout}\nstderr={stderr}"
    );
    let parsed = json::parse_json(&stdout);
    (stdout, parsed)
}

pub fn run_cli_checked(cwd: &Path, threads: Option<usize>, json: &str) -> json::Val {
    let thread_count = threads.map(|t| t.to_string());
    let mut args = vec!["submit", "--standalone", "--json", "-"];
    if let Some(ref t) = thread_count {
        args.extend(["--threads", t.as_str()]);
    }
    let out = run_cli(&args, Some(json), Some(cwd));
    let stdout = String::from_utf8(out.stdout).unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    let code = out.status.code().unwrap_or(1);
    assert_eq!(
        code, 0,
        "formframe failed:\nstdout={stdout}\nstderr={stderr}"
    );
    let v = json::parse_json(&stdout);
    assert_eq!(v.get("error"), &json::Val::Null, "unexpected error: {v:?}");
    v
}

pub fn run_json_res(job: &str) -> (bool, String, String) {
    let out = run_cli(&["submit", "--standalone", "--json", "-"], Some(job), None);
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

pub fn temp_dir(path: PathBuf) -> PathBuf {
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}
