//! R2-11 scene: a shot without the wave-3 scene fields (`script`, `stage`, `ui`, `screen_shaders`,
//! `auto`) builds the same scene, so it writes the baseline build's bytes; bone names resolve as
//! before, with body role names as the fallback (PLAN I1: exact node names first).
mod common;
use common::{
    TempDir, esc_path,
    json::{Val, parse_json},
    run_cli, run_cli_checked,
};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

const ASSETS: &str = "D:/utill/fieldtest/assets";
/// Release build of the untouched baseline tree (no wave 1-3 changes); `FORMFRAME_BASELINE_EXE` overrides.
const BASELINE: &str = "D:/utill/fixwork/target_thin_base/release/formframe.exe";

/// Field-test asset `name`, or None when this machine does not have it.
fn asset(name: &str) -> Option<PathBuf> {
    let p = Path::new(ASSETS).join(name);
    if p.exists() {
        Some(p)
    } else {
        eprintln!("skipped: {} is not on this machine", p.display());
        None
    }
}

/// The baseline exe, or None when this machine does not have it.
fn baseline() -> Option<PathBuf> {
    let p = std::env::var_os("FORMFRAME_BASELINE_EXE")
        .map_or_else(|| PathBuf::from(BASELINE), PathBuf::from);
    if p.exists() {
        Some(p)
    } else {
        eprintln!("skipped: {} is not on this machine", p.display());
        None
    }
}

/// Runs `job` on the baseline exe `exe` in `dir` and returns its stdout; panics on a failed job.
fn run_baseline(exe: &Path, dir: &Path, job: &str) -> String {
    let mut child = Command::new(exe)
        .args(["submit", "--standalone", "--json", "-"])
        .current_dir(dir)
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
    assert!(out.status.success(), "baseline failed: {stdout}");
    stdout
}

/// Two actors (an animated character and a static second model placed by offset/rot_deg), an
/// explicit camera and the CPU renderer: the scene build is the only shared path that differs.
#[test]
fn shot_without_new_fields_writes_the_baseline_bytes() {
    let (Some(hero), Some(grunt), Some(exe)) = (asset("hero.glb"), asset("grunt.glb"), baseline())
    else {
        return;
    };
    let tmp = TempDir::new("thin_w3_r2_11_old");
    let job = |out: &Path| {
        format!(
            r#"{{"op":"shot","renderer":"cpu","width":160,"height":90,"frame":6,"model":"{}","clip":"idle","actors":[{{"label":"set","model":"{}","offset":[1.2,0,-0.4],"rot_deg":[0,30,0]}}],"camera":{{"pos":[0.6,1.4,4.5],"target":[0.6,0.9,0]}},"output":"{}"}}"#,
            esc_path(&hero),
            esc_path(&grunt),
            esc_path(out)
        )
    };
    let (new, old) = (tmp.path().join("new.png"), tmp.path().join("old.png"));
    run_cli_checked(tmp.path(), None, &job(&new));
    run_baseline(&exe, tmp.path(), &job(&old));
    assert!(
        fs::read(&new).unwrap() == fs::read(&old).unwrap(),
        "the shot without wave-3 fields changed its pixels"
    );
}

/// `dof.focus_bone` "head" names no node of this rig (its node is "Head"), only the body role:
/// it focuses where the node name does. A name that is neither stays refused and is named.
#[test]
fn a_body_role_name_resolves_where_no_node_has_that_name() {
    let Some(rig) = asset("Taldokkaebi.glb") else {
        return;
    };
    let tmp = TempDir::new("thin_w3_r2_11_role");
    let job = |bone: &str, out: &str| {
        format!(
            r#"{{"op":"shot","renderer":"cpu","width":96,"height":54,"frame":0,"model":"{}","dof":{{"focus_bone":"{bone}"}},"output":"{}"}}"#,
            esc_path(&rig),
            esc_path(&tmp.path().join(out))
        )
    };
    let focus = |bone: &str, out: &str| -> Val {
        run_cli_checked(tmp.path(), None, &job(bone, out))
            .get("result")
            .get("auto")
            .get("dof_focus_m")
            .clone()
    };
    let by_node = focus("Head", "node.png");
    assert_ne!(by_node, Val::Null);
    assert_eq!(focus("head", "role.png"), by_node);

    let out = run_cli(
        &["submit", "--standalone", "--json", "-"],
        Some(&job("no_such_bone", "none.png")),
        None,
    );
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(!out.status.success(), "{text}");
    let error = parse_json(&text).get("error").as_str().to_owned();
    assert!(error.contains("no_such_bone"), "{error}");
}

/// Both placements stop as soon as the frame buffers or the first model exceed the budget.
#[test]
fn a_staged_shot_over_the_memory_budget_is_refused_like_an_unstaged_one() {
    let (Some(hero), Some(grunt)) = (asset("hero.glb"), asset("grunt.glb")) else {
        return;
    };
    let tmp = TempDir::new("thin_w3_r2_11_mem");
    let refusal = |height: usize, place: &str| {
        let job = format!(
            r#"{{"op":"shot","renderer":"cpu","width":2880,"height":{height},"frame":0,"passes":["rgb","depth","normal","mask","curvature"],"actors":[{{"label":"A","model":"{}"}},{{"label":"B","model":"{}",{place}}}],"output":"{}"}}"#,
            esc_path(&hero),
            esc_path(&grunt),
            esc_path(&tmp.path().join("mem.png"))
        );
        let out = run_cli(
            &["submit", "--standalone", "--mem-mb", "256", "--json", "-"],
            Some(&job),
            None,
        );
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(!out.status.success(), "{text}");
        assert!(tmp.path().read_dir().unwrap().next().is_none(), "{text}");
        let response = parse_json(&text);
        let loaded = response
            .get("metrics")
            .as_obj()
            .get("cache")
            .map(|cache| cache.get("model_entries").as_f64());
        (response.get("error").as_str().to_owned(), loaded)
    };
    // CONTRACT 6: an explicit --mem-mb is floored at 280 MB; the message counts MiB
    let budget = format!(
        "over the {:.0} MB working-memory budget; raise --mem-mb",
        (256usize << 20).max(280_000_000) as f64 / (1 << 20) as f64
    );
    // At 36 bytes per pixel the shorter frame leaves only 64,000 bytes for actor A.
    for (height, source, loaded) in [
        (2880, "the frame buffers and glyphs", None),
        (2700, "actor A model", Some(1.0)),
    ] {
        let unstaged = refusal(height, r#""offset":[2.4,0,0]"#);
        assert!(
            unstaged
                .0
                .starts_with(&format!("{source} brings the working-memory estimate to "))
                && unstaged.0.ends_with(&budget),
            "{unstaged:?}"
        );
        assert_eq!(unstaged.1, loaded, "height {height}");
        assert_eq!(refusal(height, r#""stage":{"from":"A"}"#), unstaged);
    }
}
