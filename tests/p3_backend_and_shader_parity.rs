//! Phase 3 Workstream 2 integration checks:
//! - GLSL shader & tonemap source-level parity constants
//! - `shell` backend execution metadata (`renderer_used`, `renderer`, optional `renderer_fallback`)
//! - `shot` CPU routing metadata (`renderer`, `renderer_fallback`)
//! - `encoding_profile: "legacy"` warning about `-shortest` (audio only, omitted on dry-run)

mod common;

use common::{
    TempDir, bin,
    fixtures::build_action_gltf,
    glb::{PbrMat, SceneGlbBuilder},
    json::{Val, parse_json},
    json_quote,
};
use std::{
    fs,
    io::Write,
    process::{Command, Stdio},
};

fn run_submit(job: &str, extra: &[&str]) -> (i32, String, String) {
    let mut cmd = Command::new(bin());
    cmd.args(["submit", "--standalone", "--cpu-pct", "100", "--json", "-"])
        .args(extra)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().expect("spawn formframe");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(job.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn glsl_tone_and_procedural_constants_match_cpu_sources() {
    let tone = include_str!("../src/gpu/tone.glsl");
    for needle in [
        "0.84248, 0.04233, 0.04238",
        "1.19688, -0.05290, -0.05297",
        "12.47393",
        "16.5",
        "hable_tm(11.2)",
        "rgb * 1.9",
        "2.51 * v + 0.03",
        "2.43 * v + 0.59",
        "0.45 * w",
    ] {
        assert!(tone.contains(needle), "tone.glsl missing {needle}");
    }

    let shaders = include_str!("../src/gpu/shaders.rs");
    for needle in [
        "0x8da6b343u",
        "0xd8163841u",
        "0xcb1ab31fu",
        "0x7feb352du",
        "0x9e3779b9u",
        "0xc2b2ae3du",
        "0x165667b1u",
        "0xbf58476du",
        "ff_noise(p * 2.03)",
        "ff_noise(p * 4.11)",
        "1.75",
        // WeatheredMetal constants
        "abs(u / 1.4 - round(u / 1.4)) * 1.4",
        "abs(v / 1.8 - round(v / 1.8)) * 1.8",
        "0.012",
        "vec3(0.44, 0.40, 0.34)",
        // Terrain constants
        "16.0 * sin(world_p.x * 0.0019)",
        "10.0 * sin(world_p.z * 0.0016)",
        "vec3(0.70, 0.72, 0.76)",
        // Foliage constants
        "world_p * 4.5 + vec3(1.3, 0.7, -2.1)",
        "0.82 + 0.36 * h0",
        // InteriorWindow constants
        "0.54 * clamp(wear, 0.0, 1.0)",
        "0.08 / d.z",
        "0.06 / d.z",
    ] {
        assert!(shaders.contains(needle), "shaders.rs missing {needle}");
    }
}

#[test]
fn renderer_metadata_is_discoverable_before_running_a_job() {
    for (op, extra) in [
        ("shell", &["renderer_used"][..]),
        (
            "shot",
            &[
                "frame_pacing",
                "gpu_profile",
                "physics_links",
                "trajectory_out",
                "vfx_effects",
            ][..],
        ),
    ] {
        let out = Command::new(bin())
            .args(["tool", "index", "--op", op, "--with-result", "--json"])
            .output()
            .unwrap();
        assert!(out.status.success());
        let index = parse_json(std::str::from_utf8(&out.stdout).unwrap());
        let fields = index.get("result").as_arr();
        for &field in ["renderer", "renderer_fallback"].iter().chain(extra) {
            assert!(fields.iter().any(|f| f.as_str() == field), "{op}.{field}");
        }
    }
}

#[test]
fn shell_reports_unified_renderer_metadata() {
    let tmp = TempDir::new("p3_shell_meta");
    let glb = tmp.path().join("ball.glb");
    let mut b = SceneGlbBuilder::new();
    b.add_sphere(
        [0.0, 0.0, 0.0],
        0.5,
        10,
        14,
        &PbrMat::new("fur", [0.45, 0.35, 0.25], 0.0, 0.5),
    );
    fs::write(&glb, b.build()).unwrap();

    let out_png = tmp.path().join("shell_cpu.png");
    let cmd = Command::new(bin())
        .args([
            "shell",
            glb.to_str().unwrap(),
            "--fast",
            "--renderer",
            "cpu",
            "--output",
            out_png.to_str().unwrap(),
            "--standalone",
            "--cpu-pct",
            "100",
            "--json",
        ])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&cmd.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&cmd.stderr).into_owned();
    assert!(cmd.status.success(), "shell cpu failed: {stdout}\n{stderr}");
    let val = parse_json(&stdout);
    let result = val.get("result");
    assert_eq!(result.get("renderer_used").as_str(), "cpu");
    assert_eq!(result.get("renderer").as_str(), "cpu");
    assert_eq!(*result.get("renderer_fallback"), Val::Null);
}

#[test]
fn shot_diag_pass_routes_to_cpu_with_fallback_metadata() {
    let tmp = TempDir::new("p3_shot_diag_route");
    build_action_gltf(tmp.path(), "actor", [0.7, 0.5, 0.4, 1.0], 1.0);
    let model = tmp.path().join("actor.gltf");
    let out = tmp.path().join("diag.png");
    let job = format!(
        r#"{{"op":"shot","model":{},"renderer":"auto","passes":["rgb","zebra"],"frame":0,"width":64,"height":64,"output":{}}}"#,
        json_quote(&model.to_string_lossy()),
        json_quote(&out.to_string_lossy()),
    );
    let (code, stdout, stderr) = run_submit(&job, &[]);
    assert_eq!(code, 0, "diag shot failed: {stdout}\n{stderr}");
    let val = parse_json(&stdout);
    let result = val.get("result");
    assert_eq!(result.get("renderer").as_str(), "cpu");
    assert!(
        result
            .get("renderer_fallback")
            .as_str()
            .contains("zebra/curvature"),
        "missing diag fallback: {result:?}"
    );
}

#[test]
fn encoding_profile_legacy_warns_only_where_the_audio_end_can_vary() {
    let has_ffmpeg = Command::new("ffmpeg")
        .arg("-version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if !has_ffmpeg {
        eprintln!("Skipping legacy encoding warning test (ffmpeg unavailable)");
        return;
    }

    let tmp = TempDir::new("p3_legacy_warn");
    build_action_gltf(tmp.path(), "actor", [0.7, 0.5, 0.4, 1.0], 1.0);
    let path = |name: &str| json_quote(&tmp.path().join(name).to_string_lossy());
    let (code, stdout, stderr) = run_submit(
        &format!(
            r#"{{"op":"sound","duration_s":0.25,"layers":[{{"id":"cue","preset":"impact"}}],"output":{}}}"#,
            path("cue.wav")
        ),
        &[],
    );
    assert_eq!(code, 0, "sound failed: {stdout}\n{stderr}");
    let warnings = |clip: &str, extra: &str, args: &[&str]| {
        let job = format!(
            r#"{{"op":"shot","model":{},"renderer":"cpu","width":64,"height":64,"fps":12,"start_frame":0,"end_frame":1,"output":{}{extra}}}"#,
            path("actor.gltf"),
            path(clip),
        );
        let (code, stdout, stderr) = run_submit(&job, args);
        assert_eq!(code, 0, "legacy shot failed: {stdout}\n{stderr}");
        parse_json(&stdout).get("metrics").get("warnings").clone()
    };

    let legacy = r#","encoding_profile":"legacy""#;
    let audio = format!(r#"{legacy},"audio":{}"#, path("cue.wav"));
    // -shortest is the only legacy flag whose result can vary, and only audio uses it
    let warned = warnings("audio.mp4", &audio, &[]);
    let rows = warned.as_arr_or_empty();
    assert!(
        rows.len() == 1 && rows[0].as_str().contains("-shortest"),
        "{warned:?}"
    );
    assert_eq!(warnings("silent.mp4", legacy, &[]), Val::Null);
    assert_eq!(
        warnings("dry.mp4", &format!(r#"{audio},"dry_run":true"#), &[]),
        Val::Null
    );
    // the setting --prefer speed picks for a silent clip
    assert_eq!(warnings("speed.mp4", "", &["--prefer", "speed"]), Val::Null);
}
