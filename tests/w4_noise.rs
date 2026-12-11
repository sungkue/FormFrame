//! Replies are read by an LLM: a non-integer prints with at most 6 significant digits, integers
//! exactly; files the tool writes for later machine use keep every bit. Daemon constants
//! (cache budgets, job history) are named by `job-list`, not by every reply.
mod common;

use common::{
    TempDir, esc_path,
    glb::{PbrMat, SceneGlbBuilder},
    run_cli,
};
use formframe::json::{J, parse};
use std::fs;

fn submit(job: &str) -> String {
    let out = run_cli(&["submit", "--standalone", "--json", "-"], Some(job), None);
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        out.status.success(),
        "{stdout}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    stdout
}

/// Number tokens of JSON text, outside strings.
fn number_tokens(text: &str) -> Vec<&str> {
    let (b, mut out, mut i) = (text.as_bytes(), Vec::new(), 0);
    while i < b.len() {
        match b[i] {
            b'"' => {
                i += 1;
                while b[i] != b'"' {
                    i += if b[i] == b'\\' { 2 } else { 1 };
                }
                i += 1;
            }
            b'-' | b'0'..=b'9' => {
                let start = i;
                while i < b.len() && matches!(b[i], b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9')
                {
                    i += 1;
                }
                out.push(&text[start..i]);
            }
            _ => i += 1,
        }
    }
    out
}

/// Significant digits of a non-integer token (`0.000123` -> 3, `1.5e-6` -> 2).
fn significant(token: &str) -> usize {
    let mantissa = token.split(['e', 'E']).next().unwrap();
    mantissa
        .trim_start_matches('-')
        .replace('.', "")
        .trim_start_matches('0')
        .len()
}

fn round6(x: f64) -> f64 {
    format!("{x:.5e}").parse().unwrap()
}

/// Every number of the reply is the file's number: the same integer, or the file's non-integer
/// at 6 significant digits. Returns how many file numbers needed more than 6 digits.
fn compare(reply: &J, file: &J, path: &str) -> usize {
    match (reply, file) {
        (J::Num(r), J::Num(f)) if f.fract() == 0. => {
            assert_eq!(r, f, "{path}: an integer prints exactly");
            0
        }
        (J::Num(r), J::Num(f)) => {
            assert_eq!(*r, round6(*f), "{path}: reply {r} vs file {f}");
            usize::from(round6(*f) != *f)
        }
        (J::Arr(r), J::Arr(f)) => {
            assert_eq!(r.len(), f.len(), "{path}");
            r.iter()
                .zip(f)
                .enumerate()
                .map(|(i, (r, f))| compare(r, f, &format!("{path}[{i}]")))
                .sum()
        }
        (J::Obj(r), J::Obj(f)) => {
            assert_eq!(
                r.keys().collect::<Vec<_>>(),
                f.keys().collect::<Vec<_>>(),
                "{path}"
            );
            r.iter()
                .map(|(k, v)| compare(v, &f[k], &format!("{path}.{k}")))
                .sum()
        }
        (r, f) => {
            assert_eq!(r, f, "{path}");
            0
        }
    }
}

#[test]
fn reply_numbers_carry_six_digits_while_written_files_keep_every_bit() {
    let tmp = TempDir::new("w4_noise_digits");
    let dir = tmp.path();
    let glb = dir.join("box.glb");
    let mut b = SceneGlbBuilder::new();
    b.add_box(
        [0.0, 0.5, 0.0],
        [0.6, 1.0, 0.6],
        &PbrMat::new("body", [0.7, 0.7, 0.7], 0.0, 0.5),
    );
    fs::write(&glb, b.build()).unwrap();
    let (traj, saved) = (dir.join("traj.json"), dir.join("result.json"));
    let x = 0.123456789012;
    let stdout = submit(&format!(
        r#"{{"op":"shot","model":"{glb}","renderer":"cpu","width":16,"height":16,"fps":30,
        "start_frame":0,"end_frame":11,"format":"png_seq","output":"{out}",
        "trajectory_out":"{traj}","output_json":"{saved}",
        "camera":{{"pos":[{x},1.3,3.7],"target":[0,0.5,0]}}}}"#,
        glb = esc_path(&glb),
        out = esc_path(&dir.join("frames")),
        traj = esc_path(&traj),
        saved = esc_path(&saved),
    ));
    for token in number_tokens(&stdout) {
        if token.contains(['.', 'e', 'E']) {
            assert!(significant(token) <= 6, "{token} in {stdout}");
        }
    }
    // the trajectory file holds the exact time of frame 11 and the requested camera x
    let t = parse(&fs::read(&traj).unwrap()).unwrap();
    let row = &t["frames"].items().unwrap()[11];
    assert_eq!(row["time_s"], J::Num(11.0 / 30.0));
    assert_eq!(row["camera"]["pos"].items().unwrap()[0], J::Num(x));
    // the same result, saved by `output_json` and printed in the reply
    let reply = parse(stdout.as_bytes()).unwrap();
    let file = parse(&fs::read(&saved).unwrap()).unwrap();
    let longer = compare(&reply["result"], &file, "result");
    assert!(longer > 0, "the file holds numbers past 6 digits: {file:?}");
}

#[test]
fn cache_budgets_and_job_history_are_named_by_job_list_not_by_every_reply() {
    let tmp = TempDir::new("w4_noise_metrics");
    let reply = parse(
        submit(&format!(
            r#"{{"op":"sound","duration_s":0.2,"output":"{}","layers":[{{"id":"hit","preset":"impact"}}]}}"#,
            esc_path(&tmp.path().join("s.wav"))
        ))
        .as_bytes(),
    )
    .unwrap();
    let m = &reply["metrics"];
    assert!(m["wall_s"].f().unwrap() > 0.);
    for k in [
        "model_budget_bytes",
        "gpu_resident_budget_bytes",
        "job_history_budget_bytes",
        "job_history_entries",
    ] {
        assert_eq!(m["cache"][k], J::Null, "{k} in {}", reply.dump());
    }
    assert_eq!(
        m["warnings"],
        J::Null,
        "no warnings, no key: {}",
        reply.dump()
    );
    let list = parse(submit(r#"{"op":"job-list"}"#).as_bytes()).unwrap();
    let cache = &list["result"]["cache"];
    assert!(
        cache["model_budget_bytes"].f().unwrap() > 0.,
        "{}",
        list.dump()
    );
    assert!(
        cache["job_history_budget_bytes"].f().unwrap() > 0.,
        "{}",
        list.dump()
    );
    assert_eq!(
        list["metrics"]["cache"],
        J::Null,
        "named once, in the result"
    );
}

#[test]
fn adjusted_rows_keep_their_exact_numbers() {
    let row = parse(br#"{"adjusted":[{"got":1.0000001,"used":1}],"x":1.0000001}"#).unwrap();
    assert_eq!(
        row.reply_text(),
        r#"{"adjusted":[{"got":1.0000001,"used":1}],"x":1}"#
    );
    let n = |x: f64| J::Num(x).reply_text();
    assert_eq!(n(0.49999999999999994), "0.5");
    assert_eq!(n(0.0000017), "1.7e-6");
    assert_eq!(n(-0.0), "0");
    assert_eq!(n(603979776.0), "603979776");
    assert_eq!(n(14.720371900796392), "14.7204");
    // never coarser than 0.001: a far position keeps its value
    assert_eq!(n(1234567890.5), "1234567890.5");
}
