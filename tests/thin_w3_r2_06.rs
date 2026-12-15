//! Film and lights (wave 3, R2-06): a fog/bloom/DOF shot without new fields renders the baseline bytes, keyed
//! fog/bloom equal to the static values render the same bytes, a fog key moves the fog ramp, a height layer thins
//! the fog above its base, fog keys need the fog block, and the ffmpeg choice survives a PATH edit (cache v2).
mod common;
use common::{
    TempDir,
    fixtures::build_action_gltf,
    json::{Val, parse_json},
    png::decode_stored_png_rgb,
};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

/// `job` through `exe` in `dir`: (exit ok, parsed stdout).
fn submit(exe: &str, dir: &Path, job: &str) -> (bool, Val) {
    let mut cmd = Command::new(exe);
    cmd.args(["submit", "--standalone", "--json", "-"])
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(job.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    (out.status.success(), parse_json(&stdout))
}

fn run(dir: &Path, job: &str) -> Val {
    let (ok, reply) = submit(common::bin(), dir, job);
    assert!(ok, "{reply:?}");
    reply
}

fn hero(dir: &Path) {
    build_action_gltf(dir, "hero", [0.75, 0.45, 0.35, 1.0], 1.0);
}

/// A 96x64 CPU still of the hero with `fields` (each with its leading comma) into `out`.
fn still(fields: &str, out: &str) -> String {
    format!(
        r#"{{"op":"shot","model":"hero.gltf","clip":"Action","frame":3,"width":96,"height":64,"renderer":"cpu",
        "camera":{{"pos":[0,1.2,3.5],"target":[0,1,0],"fov_deg":40}}{fields},"output":"{out}"}}"#
    )
}

fn pixels(dir: &Path, out: &str) -> Vec<[u8; 3]> {
    decode_stored_png_rgb(&dir.join(out)).2
}

fn mae(a: &[[u8; 3]], b: &[[u8; 3]]) -> f64 {
    let sum: f64 = a
        .iter()
        .zip(b)
        .flat_map(|(p, q)| (0..3).map(move |k| (f64::from(p[k]) - f64::from(q[k])).abs()))
        .sum();
    sum / (a.len() * 3) as f64
}

/// Mean of `r + b - 2g`: how far the frame leans to the magenta fog colour.
fn magenta(px: &[[u8; 3]]) -> f64 {
    px.iter()
        .map(|p| f64::from(p[0]) + f64::from(p[2]) - 2. * f64::from(p[1]))
        .sum::<f64>()
        / px.len() as f64
}

const FOG: &str = r#","fog":{"color":[255,0,255],"start":0,"end":10,"density":2}"#;
const BLOOM: &str = r#","bloom":{"threshold":0.6,"intensity":0.5,"radius":6}"#;

/// Release build of the untouched baseline tree; `FORMFRAME_BASELINE_EXE` overrides.
const BASELINE: &str = r"D:\utill\fixwork\target_thin_base\release\formframe.exe";

/// Old request unchanged: CPU fog, bloom and DOF without any new field give the pre-wave bytes.
#[test]
fn fog_bloom_dof_shot_without_new_fields_matches_the_baseline() {
    let job = still(
        &format!(r#"{FOG}{BLOOM},"dof":{{"aperture":3}}"#),
        "old.png",
    );
    let dir = TempDir::new("r2_06_old");
    hero(dir.path());
    run(dir.path(), &job);
    let base = std::env::var("FORMFRAME_BASELINE_EXE").unwrap_or_else(|_| BASELINE.to_owned());
    if !Path::new(&base).is_file() {
        eprintln!("skipped: no baseline executable (set FORMFRAME_BASELINE_EXE)");
        return;
    }
    let base_dir = TempDir::new("r2_06_old_base");
    hero(base_dir.path());
    let (ok, old) = submit(&base, base_dir.path(), &job);
    assert!(ok, "{old:?}");
    assert_eq!(
        fs::read(dir.path().join("old.png")).unwrap(),
        fs::read(base_dir.path().join("old.png")).unwrap()
    );
}

/// Keys that name the static fog and bloom values change nothing.
#[test]
fn keyed_fog_and_bloom_equal_to_the_static_values_render_the_same_bytes() {
    let dir = TempDir::new("r2_06_keys_same");
    hero(dir.path());
    run(
        dir.path(),
        &still(
            &format!(r#"{FOG}{BLOOM},"light_keys":[{{"frame":0}}]"#),
            "static.png",
        ),
    );
    let keyed = r#","light_keys":[{"frame":0,"fog_start":0,"fog_end":10,"fog_density":2,
        "bloom_threshold":0.6,"bloom_intensity":0.5}]"#;
    run(
        dir.path(),
        &still(&format!("{FOG}{BLOOM}{keyed}"), "keyed.png"),
    );
    assert_eq!(
        fs::read(dir.path().join("static.png")).unwrap(),
        fs::read(dir.path().join("keyed.png")).unwrap()
    );
}

/// A fog key that ends the ramp before the subject fogs it fully; a layer far below the camera leaves the frame as
/// clear as a fog that starts behind the scene, while the same flat fog tints it.
#[test]
fn a_fog_key_moves_the_ramp_and_a_height_layer_thins_above_its_base() {
    let dir = TempDir::new("r2_06_fog");
    hero(dir.path());
    let behind = r#","fog":{"color":[255,0,255],"start":50,"end":60}"#;
    run(dir.path(), &still(behind, "clear.png"));
    run(dir.path(), &still(FOG, "flat.png"));
    let near = r#","light_keys":[{"frame":0,"fog_start":0,"fog_end":0.5,"fog_density":2}]"#;
    run(dir.path(), &still(&format!("{FOG}{near}"), "near.png"));
    let layer = r#","fog":{"color":[255,0,255],"start":0,"end":10,"density":2,"height":{"base_y":-50,"falloff_m":1}}"#;
    run(dir.path(), &still(layer, "layer.png"));
    let [clear, flat, near, layer] =
        ["clear.png", "flat.png", "near.png", "layer.png"].map(|o| pixels(dir.path(), o));
    assert!(
        magenta(&near) > magenta(&flat),
        "{} {}",
        magenta(&near),
        magenta(&flat)
    );
    assert!(mae(&flat, &clear) > 1.5, "flat fog {}", mae(&flat, &clear));
    assert!(
        mae(&layer, &clear) < 0.5,
        "layer far below {}",
        mae(&layer, &clear)
    );
}

#[test]
fn fog_keys_without_a_fog_block_name_the_key() {
    let dir = TempDir::new("r2_06_fog_err");
    hero(dir.path());
    let job = still(r#","light_keys":[{"frame":0,"fog_density":1}]"#, "err.png");
    let (ok, reply) = submit(common::bin(), dir.path(), &job);
    assert!(!ok);
    let err = reply.get("error").as_str();
    assert!(
        err.contains("light_keys[0]: fog_start, fog_end and fog_density key the fog block"),
        "{err}"
    );
}

/// The cross-process ffmpeg cache is written once and still hits after PATH gains a directory without ffmpeg.
#[test]
fn ffmpeg_cache_hits_after_a_path_edit() {
    if Command::new("ffmpeg").arg("-version").output().is_err() {
        eprintln!("skipped: no ffmpeg on PATH");
        return;
    }
    let dir = TempDir::new("r2_06_ffmpeg");
    hero(dir.path());
    let tmp = dir.path().join("tmp");
    let empty = dir.path().join("empty");
    fs::create_dir_all(&tmp).unwrap();
    fs::create_dir_all(&empty).unwrap();
    let job = |out: &str| {
        format!(
            r#"{{"op":"shot","model":"hero.gltf","clip":"Action","start_frame":0,"end_frame":2,"width":64,
            "height":64,"renderer":"cpu","output":"{out}"}}"#
        )
    };
    let mp4 = |out: &str, path: &std::ffi::OsStr| {
        // an empty FORMFRAME_FFMPEG counts as unset: the PATH scan chooses
        // PATH and temp belong to the encoder's server. Start a fresh process per probe.
        let daemon = common::TestDaemon::configured(
            None,
            None,
            &[
                ("TMP", tmp.as_os_str()),
                ("TEMP", tmp.as_os_str()),
                ("TMPDIR", tmp.as_os_str()),
                ("FORMFRAME_FFMPEG", std::ffi::OsStr::new("")),
                ("PATH", path),
            ],
        );
        let reply = daemon.submit(&job(out), Some(dir.path()));
        assert!(reply.status.success(), "{reply:?}");
    };
    let path = std::env::var_os("PATH").unwrap_or_default();
    mp4("a.mp4", &path);
    let cache = tmp.join("formframe-ffmpeg-cache-v2.json");
    let first = fs::read_to_string(&cache).expect("cache v2 written");
    assert!(first.contains("\"found\""), "{first}");
    let stamp = fs::metadata(&cache).unwrap().modified().unwrap();
    let mut edited = std::ffi::OsString::from(empty.as_os_str());
    edited.push(if cfg!(windows) { ";" } else { ":" });
    edited.push(&path);
    mp4("b.mp4", &edited);
    assert_eq!(fs::read_to_string(&cache).unwrap(), first);
    assert_eq!(fs::metadata(&cache).unwrap().modified().unwrap(), stamp);
}
