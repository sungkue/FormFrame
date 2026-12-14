mod common;

use common::{TempDir, run_cli};
use formframe::json::*;

fn stream(dir: &TempDir, input: &str) -> Vec<J> {
    let output = run_cli(&["stream", "--threads", "2"], Some(input), Some(dir.path()));
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output
        .stdout
        .split(|&b| b == b'\n')
        .filter(|s| !s.is_empty())
        .map(|s| parse(s).unwrap())
        .collect()
}
fn row(line: &J) -> &J {
    &line["rows"].items().unwrap()[0]
}

#[test]
fn switches_resolve_without_render_and_track_focus_per_frame() {
    let dir = TempDir::new("controls");
    let r = stream(
        &dir,
        r##"{"tool":["controls"]}
{"tool":["search","중력,마찰,충돌,굴절,점성,모션 블러,음향 차폐","--compact"]}
{"save":"camera","job":{"op":"shot","width":160,"height":96,"frame":0,"renderer":"cpu","dry_run":true,"frames_report":false,"output":"a.png","applied":true,"direct":{"camera":{"focal_mm":50,"f_number":2,"exposure":false,"motion_blur":false,"dof":true}},"dof":{"focus_distance":2.05},"lens":false,"exposure":false,"ui":{"layers":[{"shape":{"ellipse":{"w":0.1,"h":0.2}},"fill":"#ff0011"}]}}}
{"use":"camera","save":"camera","patch":{"direct.camera.f_number":0}}
{"use":"camera","patch":{"direct.camera.f_number":4},"pick":["preview.applied.dof"]}
{"use":"camera","patch":{"direct.camera":false,"direct.camera.f_number":4}}
{"use":"camera","patch":{"ui.layers.1.fill":"#fff"}}
{"use":"other"}
{"use":"camera","patch":{"dry_run":false}}
{"use":"camera","patch":{"dry_run":false,"output":"b.png","direct.camera":false,"dof":true,"fog":true,"wind":true,"shell_dynamics":true,"grain":true,"vignette":true,"sharpen":true,"chromatic_aberration":true,"atmosphere":true,"lens":true,"exposure":true}}
{"use":"camera","patch":{"dry_run":false,"output":"c.png","direct.camera":false,"dof":false,"fog":false,"wind":false,"shell_dynamics":false,"grain":false,"vignette":false,"sharpen":false,"chromatic_aberration":false,"atmosphere":false,"lens":false,"exposure":false}}
"##,
    );
    let controls = &row(&r[0])["result"]["switches"];
    assert_eq!(controls["direct.camera"]["dof"], st("boolean"));
    assert_eq!(controls["$"]["dof"], st("boolean|object"));
    assert_eq!(controls["direct.physics"]["floor"], st("boolean"));
    let found = &row(&r[1])["result"];
    for path in found.obj().unwrap().values() {
        assert_eq!(path.items().unwrap().len(), 1);
    }
    assert_eq!(
        found["음향 차폐"],
        arr([st("sound.layers.space.occluders")])
    );
    assert_eq!(r[2]["saved"], st("camera"), "{}", r[2].dump());
    let a = &row(&r[2])["result"]["preview"]["applied"];
    assert_eq!(a["stage"], st("preview"));
    assert_eq!(a["renderer"], J::Null);
    assert_eq!(a["exposure"], num(1));
    assert_eq!(a["motion_blur"], J::Bool(false));
    assert!(row(&r[3])["error"].s().unwrap().contains("f_number"));
    assert_eq!(r[3]["saved"], J::Null);
    let half = &row(&r[4])["result"]["preview.applied.dof"]["uncapped_radius_at_infinity_px"];
    assert!((half.f().unwrap() - 0.625).abs() < 1e-6);
    for e in &r[5..8] {
        assert!(e["error"].s().is_ok(), "{}", e.dump());
    }
    let render = &row(&r[8])["result"]["applied"];
    assert_eq!(render["stage"], st("rgb"), "{}", r[8].dump());
    assert_eq!(render["dof"]["cap_px"], num(12));
    assert!((render["dof"]["uncapped_radius_at_infinity_px"].f().unwrap() - 1.25).abs() < 1e-6);
    let on = &row(&r[9])["result"]["applied"];
    let off = &row(&r[10])["result"]["applied"];
    assert_eq!(
        on["motion_blur"]["shutter_frames"],
        J::Num(0.5),
        "{}",
        r[9].dump()
    );
    assert_eq!(on["fog"]["end_m"], num(20));
    assert_eq!(on["wind"], nums([1., 0., 0.]));
    for k in ["fog", "atmosphere", "motion_blur", "dof", "lens"] {
        assert_ne!(on[k], J::Bool(false));
        assert_eq!(off[k], J::Bool(false));
    }
    for k in ["grain", "vignette", "sharpen", "chromatic_aberration"] {
        assert!(on[k].f().unwrap() > 0.);
        assert_eq!(off[k], num(0));
    }
}

#[test]
fn preview_includes_cut_frames_in_applied_motion_blur() {
    let dir = TempDir::new("controls_cut");
    let r = stream(
        &dir,
        r##"{"op":"shot","look_preset":"cine_anamorphic","renderer":"cpu","format":"png_seq","dry_run":true,"frames_report":false,"applied":true,"end_frame":2,"width":64,"height":36,"ui":{"layers":[{"shape":{"ellipse":{"w":0.1,"h":0.2}},"fill":"#ff0011"}]},"camera_keys":[{"frame":0,"yaw_deg":0,"distance":6},{"frame":1,"yaw_deg":90,"distance":6}],"output":"cut"}"##,
    );
    let preview = &row(&r[0])["result"]["preview"];
    assert_eq!(preview["auto"]["motion_blur_cut_frames"]["value"], num(1));
    assert_eq!(preview["applied"]["motion_blur"]["cut_frames"], num(1));
}

#[test]
fn saved_scene_patch_reuses_only_unchanged_intervals() {
    let dir = TempDir::new("stream_frames");
    let r = stream(
        &dir,
        r##"{"save":"base","frame_cache":"cache","job":{"op":"shot","width":96,"height":54,"fps":10,"format":"png_seq","end_frame":9,"renderer":"cpu","frames_report":false,"output":"base","ui":{"layers":[{"shape":{"rect":{"w":0.25,"h":0.25}},"t0":0.2,"t1":0.5,"fill":"#ffffff"}]}}}
{"use":"base","patch":{"ui.layers.0.fill":"#ff0011","output":"v2"},"frame_cache":"cache","pick":["cached_frames","rendered_ranges"]}
{"use":"base","patch":{"output":"v3"},"frame_cache":"cache"}
"##,
    );
    assert_eq!(r[0]["saved"], st("base"), "{}", r[0].dump());
    assert_eq!(
        row(&r[1])["result"]["cached_frames"],
        num(7),
        "{}",
        r[1].dump()
    );
    assert_eq!(
        row(&r[1])["result"]["rendered_ranges"],
        arr([nums([2., 4.])])
    );
    assert_eq!(row(&r[2])["result"]["cached_frames"], num(10));
    let read = |name: &str| std::fs::read(dir.path().join(name).join("rgb_0003.png")).unwrap();
    assert_ne!(read("base"), read("v2"));
    assert_eq!(read("base"), read("v3"));
}
