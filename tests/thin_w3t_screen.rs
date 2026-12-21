//! Shot `screen_shaders`: full-screen passes in the gl-transitions contract. Expected values come
//! from the contract (progress 0 = `from`, 1 = `to`; uv (0,0) = bottom-left; t = output frame / fps;
//! the readback alpha passes through), not from a run. GPU cases skip without an OpenGL GPU.
mod common;
use common::{
    TempDir, esc_path,
    glb::{PbrMat, SceneGlbBuilder},
    json::{Val, parse_json},
    png::decode_stored_png_rgb,
    run_cli,
};
use std::{fs, path::Path};

const W: usize = 192;
const H: usize = 108;

/// A grey box filling part of the frame, as `scene.glb` in `dir`.
fn scene(dir: &Path) {
    let mut b = SceneGlbBuilder::new();
    b.add_box(
        [0.0; 3],
        [1.0, 1.6, 1.0],
        &PbrMat::new("grey", [0.5; 3], 0.0, 0.8),
    );
    fs::write(dir.join("scene.glb"), b.build()).unwrap();
}

/// A still of output frame `frame` at fps 10 (t = frame / 10 s) written to `out`; `extra` adds
/// request fields (`,"key":...`). Returns the whole reply.
fn still(dir: &Path, out: &str, frame: u32, renderer: &str, extra: &str) -> Val {
    let job = format!(
        r#"{{"op":"shot","model":"{}","renderer":"{renderer}","frame":{frame},"fps":10,"width":{W},"height":{H},"output":"{}"{extra}}}"#,
        esc_path(&dir.join("scene.glb")),
        esc_path(&dir.join(out))
    );
    let o = run_cli(&["submit", "--standalone", "--json", "-"], Some(&job), None);
    parse_json(&String::from_utf8_lossy(&o.stdout))
}

fn ok(reply: Val) -> Val {
    assert_eq!(reply.get("error"), &Val::Null, "{reply:?}");
    reply.get("result").clone()
}

fn pixels(dir: &Path, out: &str) -> Vec<[u8; 3]> {
    let (w, h, px) = decode_stored_png_rgb(&dir.join(out));
    assert_eq!((w, h), (W, H));
    px
}

/// True when `renderer: auto` picks the GPU; otherwise prints why `test` skips.
fn gpu(dir: &Path, test: &str) -> bool {
    let r = ok(still(dir, "probe.png", 0, "auto", ""));
    let gpu = r.get("renderer") == &Val::Str("gpu".into());
    if !gpu {
        common::gpu_skip(format!("Skipping {test} (no hardware OpenGL GPU active)"));
    }
    gpu
}

fn file(dir: &Path, name: &str, src: &str) -> String {
    fs::write(dir.join(name), src).unwrap();
    esc_path(&dir.join(name))
}

#[test]
#[ignore = "needs the round 2-3 screen_shaders wiring (scene parse, GPU passes, reply rows)"]
fn fold_into_white_turns_every_pixel_white_at_t1() {
    let tmp = TempDir::new("screen_fold_white");
    scene(tmp.path());
    if !gpu(tmp.path(), "fold_into_white") {
        return;
    }
    // frame 10 at fps 10 is t = 1 s = t1: progress 1 shows `to` everywhere
    let pass = r#","screen_shaders":[{"preset":"fold","t0":0,"t1":1,"to":[255,255,255]}]"#;
    ok(still(tmp.path(), "white.png", 10, "gpu", pass));
    let px = pixels(tmp.path(), "white.png");
    assert!(px.iter().all(|p| p.iter().all(|&c| c >= 250)));
}

#[test]
#[ignore = "needs the round 2-3 screen_shaders wiring (scene parse, GPU passes, reply rows)"]
fn frames_before_t0_equal_the_shot_without_passes() {
    let tmp = TempDir::new("screen_before_t0");
    scene(tmp.path());
    if !gpu(tmp.path(), "before_t0") {
        return;
    }
    let plain = ok(still(tmp.path(), "plain.png", 4, "gpu", ""));
    let pass = r#","screen_shaders":[{"preset":"iris","t0":0.5,"t1":1,"to":[0,0,0]}]"#;
    let r = ok(still(tmp.path(), "before.png", 4, "gpu", pass));
    assert_eq!(
        pixels(tmp.path(), "plain.png"),
        pixels(tmp.path(), "before.png")
    );
    assert_eq!(r.get("screen_shaders"), &Val::Null, "no pass drew");
    assert_eq!(plain.get("screen_shaders"), &Val::Null);
}

#[test]
#[ignore = "needs the round 2-3 screen_shaders wiring (scene parse, GPU passes, reply rows)"]
fn uv_origin_is_the_bottom_left_of_the_picture() {
    let tmp = TempDir::new("screen_uv");
    scene(tmp.path());
    if !gpu(tmp.path(), "uv_origin") {
        return;
    }
    let f = file(
        tmp.path(),
        "uv.glsl",
        "vec4 transition(vec2 uv) { return vec4(uv, 0.0, 1.0); }\n",
    );
    let pass = format!(r#","screen_shaders":[{{"glsl":"{f}","t0":0,"t1":1}}]"#);
    ok(still(tmp.path(), "uv.png", 0, "gpu", &pass));
    let px = pixels(tmp.path(), "uv.png");
    // pixel (x, y), row 0 at the top, has uv ((x + 0.5) / W, 1 - (y + 0.5) / H)
    for (x, y) in [
        (0, 0),
        (W - 1, H - 1),
        (W - 1, 0),
        (0, H - 1),
        (W / 2, H / 3),
    ] {
        let want = [
            (x as f64 + 0.5) / W as f64 * 255.0,
            (1.0 - (y as f64 + 0.5) / H as f64) * 255.0,
            0.0,
        ];
        let got = px[y * W + x];
        for c in 0..3 {
            assert!(
                (got[c] as f64 - want[c]).abs() <= 1.0,
                "pixel ({x},{y}): got {got:?}, want {want:?}"
            );
        }
    }
}

#[test]
#[ignore = "needs the round 2-3 screen_shaders wiring (scene parse, GPU passes, reply rows)"]
fn an_identity_pass_keeps_pixels_and_readback_masks() {
    let tmp = TempDir::new("screen_identity");
    scene(tmp.path());
    if !gpu(tmp.path(), "identity_pass") {
        return;
    }
    let f = file(
        tmp.path(),
        "same.glsl",
        "vec4 transition(vec2 uv) { return getFromColor(uv); }\n",
    );
    let report = r#","readability_report":true"#;
    let plain = ok(still(tmp.path(), "plain.png", 0, "gpu", report));
    let pass = format!(r#"{report},"screen_shaders":[{{"glsl":"{f}","t0":0,"t1":1}}]"#);
    let with = ok(still(tmp.path(), "same.png", 0, "gpu", &pass));
    assert_eq!(
        pixels(tmp.path(), "plain.png"),
        pixels(tmp.path(), "same.png")
    );
    assert_ne!(plain.get("visual_readability"), &Val::Null);
    assert_eq!(
        plain.get("visual_readability"),
        with.get("visual_readability")
    );
}

#[test]
#[ignore = "needs the round 2-3 screen_shaders wiring (scene parse, GPU passes, reply rows)"]
fn reply_rows_list_the_passes_that_drew() {
    let tmp = TempDir::new("screen_rows");
    scene(tmp.path());
    if !gpu(tmp.path(), "reply_rows") {
        return;
    }
    let f = file(
        tmp.path(),
        "tint.glsl",
        "uniform vec3 k; // = vec3(1.0)\nvec4 transition(vec2 uv) { return vec4(getFromColor(uv).rgb * k, 1.0); }\n",
    );
    // window [0.5, 0.7] s without hold: frame 6 (0.6 s) draws, frame 9 (0.9 s) does not;
    // the second pass holds from 0.5 s on
    let passes = format!(
        r#","screen_shaders":[{{"preset":"fold","t0":0.5,"t1":0.7,"hold":false}},{{"glsl":"{f}","t0":0.5,"t1":0.6}}]"#
    );
    let r = ok(still(tmp.path(), "a.png", 6, "gpu", &passes));
    let rows = r.get("screen_shaders");
    assert_eq!(rows.get("cols"), &parse_json(r#"["i","name","frames"]"#));
    assert_eq!(
        rows.get("rows"),
        &parse_json(r#"[[0,"fold",1],[1,"tint",1]]"#)
    );
    let r = ok(still(tmp.path(), "b.png", 9, "gpu", &passes));
    assert_eq!(
        r.get("screen_shaders").get("rows"),
        &parse_json(r#"[[1,"tint",1]]"#)
    );
}

#[test]
#[ignore = "needs the round 2-3 screen_shaders wiring (scene parse, GPU passes, reply rows)"]
fn compile_errors_name_the_line_of_the_file() {
    let tmp = TempDir::new("screen_compile");
    scene(tmp.path());
    if !gpu(tmp.path(), "compile_errors") {
        return;
    }
    let f = file(
        tmp.path(),
        "broken.glsl",
        "vec4 transition(vec2 uv) {\n    float a = progress;\n    return vec4(a * no_such_name);\n}\n",
    );
    let pass = format!(r#","screen_shaders":[{{"glsl":"{f}","t0":0,"t1":1}}]"#);
    let r = still(tmp.path(), "x.png", 0, "gpu", &pass);
    let e = r.get("error").as_str();
    assert!(e.contains("line 3"), "{e}");
}

#[test]
#[ignore = "needs the round 2-3 screen_shaders wiring (scene parse, GPU passes, reply rows)"]
fn the_cpu_renderer_refuses_screen_passes() {
    let tmp = TempDir::new("screen_cpu");
    scene(tmp.path());
    let pass = r#","screen_shaders":[{"preset":"fold","t0":0,"t1":1}]"#;
    let r = still(tmp.path(), "cpu.png", 0, "cpu", pass);
    let e = r.get("error").as_str();
    assert!(
        e.contains(r#"screen_shaders requires GPU renderer (set renderer: "gpu" or "auto" with an OpenGL 3.3+ GPU)"#),
        "{e}"
    );
    assert!(!tmp.path().join("cpu.png").exists());
}

#[test]
#[ignore = "needs the round 2-3 screen_shaders wiring (scene parse, GPU passes, reply rows)"]
fn a_window_must_end_after_it_starts() {
    let tmp = TempDir::new("screen_window");
    scene(tmp.path());
    let pass = r#","screen_shaders":[{"preset":"fold","t0":2,"t1":2}]"#;
    let e = still(tmp.path(), "w.png", 0, "auto", pass);
    let e = e.get("error").as_str();
    assert!(
        e.contains("screen_shaders.0") && e.contains("t1 > t0"),
        "{e}"
    );
}

#[test]
fn the_schema_refuses_an_out_of_range_colour_and_an_unknown_preset() {
    let tmp = TempDir::new("screen_schema");
    scene(tmp.path());
    let colour = r#","screen_shaders":[{"preset":"fold","t0":0,"t1":1,"to":[256,0,0]}]"#;
    let r = still(tmp.path(), "c.png", 0, "auto", colour);
    let e = r.get("error").as_str();
    assert!(
        e.contains("screen_shaders[0].to") && e.contains("256"),
        "{e}"
    );
    let preset = r#","screen_shaders":[{"preset":"folds","t0":0,"t1":1}]"#;
    let r = still(tmp.path(), "p.png", 0, "auto", preset);
    let e = r.get("error").as_str();
    assert!(
        e.contains("screen_shaders[0].preset") && e.contains("fold"),
        "{e}"
    );
}

#[test]
#[ignore = "needs the round 2-3 screen_shaders wiring (scene parse, GPU passes, reply rows)"]
fn the_screen_prelude_is_printed() {
    let o = run_cli(&["tool", "shader-prelude", "screen"], None, None);
    let text = String::from_utf8_lossy(&o.stdout);
    assert!(o.status.success(), "{text}");
    for name in [
        "vec4 getFromColor(vec2 uv)",
        "vec4 getToColor(vec2 uv)",
        "uniform float progress;",
        "uniform float ratio;",
        "transition(uv)",
    ] {
        assert!(text.contains(name), "{name}");
    }
}

#[test]
fn world_rays_hit_box_at_pixel_centers_in_both_projections() {
    let tmp = TempDir::new("screen_world_ray");
    let dir = tmp.path();
    scene(dir);
    if !gpu(dir, "screen_world_ray") {
        return;
    }
    let shader = file(
        dir,
        "ray.glsl",
        r#"vec4 transition(vec2 uv) {
    float d = ff_depth(uv);
    if (d == 0.0) return vec4(0.0);
    vec3 p = ff_world_at(uv, d);
    return vec4(p.xy + 0.5, p.z, 1.0);
}"#,
    );
    // The front face lies at z=0.5, 3.5 metres from the camera. Both lenses span
    // 3.5 metres vertically there, at different supersampling rates.
    for (projection, ssaa) in [("perspective", 1), ("ortho", 2)] {
        let extra = format!(
            r#","floor":false,"ssaa":{ssaa},"camera":{{"pos":[0,0,4],"target":[0,0,0],"projection":"{projection}","fov_deg":53.130102,"ortho_scale":3.5}},"screen_shaders":[{{"glsl":"{shader}","t0":0,"t1":1}}]"#
        );
        let name = format!("{projection}.png");
        ok(still(dir, &name, 0, "gpu", &extra));
        let rgb = pixels(dir, &name);
        assert_eq!(rgb[0], [0; 3]);
        for (x, y) in [(W / 2 + 8, H / 2 - 12), (W / 2 - 9, H / 2 + 11)] {
            let scale = 3.5 / H as f64;
            let u = (x as f64 + 0.5 - W as f64 / 2.) * scale;
            let v = (H as f64 / 2. - y as f64 - 0.5) * scale;
            let expected = [u + 0.5, v + 0.5, 0.5].map(|c| (c * 255.).round() as u8);
            let got = rgb[y * W + x];
            for (a, b) in got.into_iter().zip(expected) {
                assert!(a.abs_diff(b) <= 1, "{projection} {got:?} vs {expected:?}");
            }
        }
    }
}
