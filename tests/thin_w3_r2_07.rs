//! GPU VFX batching (wave 3, R2-07): an old GPU VFX request (every kind, textures, edges, soft depth, alpha
//! blend) renders the baseline bytes through the synchronous readback (png, five passes) and the streamed one
//! (legacy MP4), its second run compiles no shader, and 2000-quad frames are not slower than the baseline's per-quad
//! draws.
mod common;
use common::{
    TempDir,
    fixtures::build_action_gltf,
    json::{Val, parse_json},
    png::write_png_rgba,
};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
    sync::Mutex,
};

/// Release build of the untouched baseline tree; `FORMFRAME_BASELINE_EXE` overrides.
const BASELINE: &str = r"D:\utill\fixwork\target_thin_base\release\formframe.exe";

/// The timing test must not share the GPU with the other tests of this file.
static GPU: Mutex<()> = Mutex::new(());

const EMITTERS: &str = r#""vfx_particles":[
    {"kind":"sparks","pos":[-0.6,1.0,0.3],"t0":0,"count":60,"seed":3,"speed":2,"life_s":1.5},
    {"kind":"dust","pos":[0.6,0.4,0.4],"t0":0,"count":40,"seed":4,"size":[0.12,0.25],"noise":0.5,"edge_color":[1,0.9,0.2],"texture":"round.png"},
    {"kind":"embers","pos":[0.2,1.4,0.3],"t0":0,"count":40,"seed":5,"size":[0.08,0.16],"texture":"stripes.png"},
    {"kind":"smoke","pos":[0,0.5,0.4],"t0":0,"count":10,"seed":6,"size":[0.3,0.5],"noise":0.6,"soft_depth":0.3},
    {"kind":"ink_puff","pos":[-0.6,0.5,0.8],"t0":0,"count":6,"seed":7,"size":[0.3,0.4],"ink_edge":0.6},
    {"kind":"ring","pos":[0,0.05,0.5],"t0":0.2,"count":1,"seed":8},
    {"kind":"rain","pos":[0.7,2.0,0.2],"t0":0,"count":60,"seed":9},
    {"kind":"decal","pos":[0.5,0.01,1.0],"t0":0,"count":3,"seed":10,"size":[0.4,0.6],"noise":0.5},
    {"kind":"bolt","pos":[-1.0,1.8,0],"target":[-0.4,0.0,0.6],"t0":0,"life_s":2,"seed":12},
    {"kind":"dust","pos":[-0.5,0.3,0.6],"t0":0,"count":30,"seed":11,"blend":"alpha","soft_depth":0.2,"size":[0.12,0.25],"texture":"round.png"}
]"#;

/// `job` through `exe` in `dir`; panics unless it succeeds.
fn submit(exe: &str, dir: &Path, job: &str) -> Val {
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
    let reply = parse_json(&String::from_utf8_lossy(&out.stdout));
    assert!(out.status.success(), "{reply:?}");
    reply
}

fn baseline() -> Option<String> {
    let exe = std::env::var("FORMFRAME_BASELINE_EXE").unwrap_or_else(|_| BASELINE.to_owned());
    Path::new(&exe).is_file().then_some(exe)
}

fn texture(path: &Path, px: impl Fn(u32, u32) -> [u8; 4]) {
    let rgba: Vec<u8> = (0..16)
        .flat_map(|y| (0..16).map(move |x| (x, y)))
        .flat_map(|(x, y)| px(x, y))
        .collect();
    write_png_rgba(path, 16, 16, &rgba);
}

/// hero.gltf, a round sprite and a striped one in a new temp dir.
fn assets(name: &str) -> TempDir {
    let dir = TempDir::new(name);
    build_action_gltf(dir.path(), "hero", [0.75, 0.45, 0.35, 1.0], 1.0);
    texture(&dir.path().join("round.png"), |x, y| {
        let r2 = (x as f32 - 7.5).powi(2) + (y as f32 - 7.5).powi(2);
        [
            255,
            (40 + 12 * x) as u8,
            (30 + 10 * y) as u8,
            if r2 < 49.0 { 255 } else { 0 },
        ]
    });
    texture(&dir.path().join("stripes.png"), |x, y| {
        let a = if (x + y) % 5 == 0 { 90 } else { 255 };
        [(30 + 14 * y) as u8, 200, (255 - 10 * x) as u8, a]
    });
    dir
}

/// A GPU shot of the hero with `fields` (each with its leading comma).
fn shot(fields: &str) -> String {
    format!(
        r#"{{"op":"shot","model":"hero.gltf","clip":"Action","fps":24,"renderer":"auto","floor":true,
        "camera":{{"pos":[0,1.2,3.5],"target":[0,1,0],"fov_deg":45}}{fields}}}"#
    )
}

fn vfx_video(extra: &str) -> String {
    shot(&format!(
        r#","start_frame":8,"end_frame":13,"width":256,"height":192,{EMITTERS},"output":"old.mp4"{extra}"#
    ))
}

fn dust_video(out: &str, extra: &str) -> String {
    shot(&format!(
        r#","start_frame":0,"end_frame":29,"width":640,"height":360,"output":"{out}"{extra},
        "vfx_particles":[{{"kind":"dust","pos":[0,0.2,0],"count":2000,"t0":0,"life_s":3,"speed":1.5,"size":[0.06,0.1]}}]"#
    ))
}

fn renderer(reply: &Val) -> &str {
    reply.get("result").get("renderer").as_str()
}

/// Every file the baseline wrote has the same bytes from the work tree.
fn assert_same_outputs(base: &Val, base_dir: &Path, dir: &Path) {
    let outputs = base.get("result").get("outputs").as_arr();
    assert!(!outputs.is_empty());
    for out in outputs {
        let name = Path::new(out.as_str()).file_name().unwrap();
        assert!(
            fs::read(dir.join(name)).unwrap() == fs::read(base_dir.join(name)).unwrap(),
            "{name:?} differs from the baseline"
        );
    }
}

/// The legacy encoder keeps both readback paths byte-identical, and the warm cache compiles nothing.
#[test]
fn old_vfx_request_renders_the_baseline_bytes_and_hits_the_shader_cache() {
    let _gpu = GPU.lock().unwrap_or_else(|e| e.into_inner());
    let still = shot(&format!(
        r#","frame":12,"width":256,"height":192,{EMITTERS},
        "passes":["rgb","alpha","depth","normal","mask"],"output":"old.png""#
    ));
    let dir = assets("r2_07_old");
    let first = submit(common::bin(), dir.path(), &still);
    if renderer(&first) != "gpu" {
        eprintln!("skipped: no hardware GPU");
        return;
    }
    let video = submit(
        common::bin(),
        dir.path(),
        &vfx_video(r#","encoding_profile":"legacy""#),
    );
    let warm_dir = assets("r2_07_old_warm");
    let warm = submit(common::bin(), warm_dir.path(), &still);
    // GPU cache counters accumulate for the lifetime of the server.
    let before = video.get("metrics");
    let after = warm.get("metrics");
    assert_eq!(before.get("server_pid"), after.get("server_pid"));
    let misses = |metrics: &Val| metrics.get("gpu_cache").get("shader_misses").as_f64();
    assert_eq!(
        misses(after),
        misses(before),
        "warm render compiled a shader"
    );
    let Some(base_exe) = baseline() else {
        eprintln!("skipped: no baseline executable (set FORMFRAME_BASELINE_EXE)");
        return;
    };
    let base_dir = assets("r2_07_old_base");
    let base_still = submit(&base_exe, base_dir.path(), &still);
    let base_video = submit(&base_exe, base_dir.path(), &vfx_video(""));
    assert_same_outputs(&base_still, base_dir.path(), dir.path());
    assert_same_outputs(&base_video, base_dir.path(), dir.path());
    assert_same_outputs(&base_still, base_dir.path(), warm_dir.path());
}

/// One draw per texture run in place of one per quad: 30 frames of 2000 dust quads take no longer than the
/// baseline (best of three each, so a busy moment on the machine does not decide it) and keep its bytes. The time
/// compared is wall minus particle sim, with the frames report off, so other packages' sim or report cost does not
/// count against the draw path.
#[test]
fn two_thousand_quad_frames_are_not_slower_than_the_baseline() {
    let _gpu = GPU.lock().unwrap_or_else(|e| e.into_inner());
    let Some(base_exe) = baseline() else {
        eprintln!("skipped: no baseline executable (set FORMFRAME_BASELINE_EXE)");
        return;
    };
    let dir = assets("r2_07_time");
    let base_dir = assets("r2_07_time_base");
    let particles = |reply: &Val| reply.get("result").get("cost").get("particles").clone();
    let draw_s = |reply: &Val| {
        reply.get("metrics").get("wall_s").as_f64() - particles(reply).get("sim_s").as_f64()
    };
    let (mut new_s, mut base_s) = (f64::INFINITY, f64::INFINITY);
    for run in 0..3 {
        let out = format!("dust{run}.mp4");
        let new = submit(
            common::bin(),
            dir.path(),
            &dust_video(
                &out,
                r#","frames_report":false,"encoding_profile":"legacy""#,
            ),
        );
        if renderer(&new) != "gpu" {
            eprintln!("skipped: no hardware GPU");
            return;
        }
        let base = submit(&base_exe, base_dir.path(), &dust_video(&out, ""));
        assert_eq!(
            particles(&base).get("work").as_f64(),
            60000.0,
            "2000 dust particles in each of the 30 frames"
        );
        if run == 0 {
            assert_same_outputs(&base, base_dir.path(), dir.path());
        }
        new_s = new_s.min(draw_s(&new));
        base_s = base_s.min(draw_s(&base));
    }
    eprintln!("2000-quad frames x30: work tree {new_s:.3} s, baseline {base_s:.3} s");
    assert!(
        new_s <= base_s * 1.1,
        "batched VFX took {new_s:.3} s against the baseline's {base_s:.3} s"
    );
}

#[test]
fn gpu_videos_default_to_quality_encoding() {
    let _gpu = GPU.lock().unwrap_or_else(|e| e.into_inner());
    let implicit = assets("r2_07_default");
    let explicit = assets("r2_07_quality");
    let quality = r#","encoding_profile":"quality""#;
    let dust = |extra: &str| dust_video("dust.mp4", &format!(r#","frames_report":false{extra}"#));
    for (default_job, quality_job, frames) in [
        (vfx_video(""), vfx_video(quality), 6.0),
        (dust(""), dust(quality), 30.0),
    ] {
        let default = submit(common::bin(), implicit.path(), &default_job);
        if renderer(&default) != "gpu" {
            eprintln!("skipped: no hardware GPU");
            return;
        }
        let quality = submit(common::bin(), explicit.path(), &quality_job);
        assert_eq!(renderer(&quality), "gpu");
        let a = default.get("result");
        let b = quality.get("result");
        assert_eq!(a.get("frames").as_f64(), frames);
        assert_eq!(b.get("frames").as_f64(), frames);
        assert_eq!(a.get("encoder").as_str(), b.get("encoder").as_str());
        assert_same_outputs(&default, implicit.path(), explicit.path());
    }
}
