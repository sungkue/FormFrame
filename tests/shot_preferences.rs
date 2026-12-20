mod common;
use common::{
    TempDir, TestDaemon,
    json::{Val, parse_json},
    run_cli,
};

#[test]
fn dry_run_checks_gpu_features_before_recommending_cpu_shots() {
    let tmp = TempDir::new("shot_cpu_features");
    let daemon = TestDaemon::configured(Some(1), None, &[("FORMFRAME_RENDERER", "cpu".as_ref())]);
    let dry = |fields: &str| {
        let job = format!(
            r#"{{"op":"shot","frame":0,"width":64,"height":64,"output":"preview.png",
            "camera":{{"pos":[0,1,4],"target":[0,0,0]}},{fields}}}"#
        );
        daemon.submit_with(&job, Some(tmp.path()), &["--dry-run"])
    };
    for (fields, feature) in [
        (r#""planar_reflection":true"#, "planar_reflection"),
        (
            r#""renderer":"cpu","frames_report":true,"planar_reflection":{"y":0}"#,
            "planar_reflection",
        ),
        (r#""vfx_combustion":{"pos":[0,0,0]}"#, "vfx_combustion"),
        (
            r#""screen_shaders":[{"preset":"fold","t0":0,"t1":1}]"#,
            "screen_shaders",
        ),
        (
            r#""point_lights":[{"pos":[0,1,1],"glow":{"radius":0.8}}]"#,
            "point_lights.glow",
        ),
    ] {
        let out = dry(fields);
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        let doc = parse_json(std::str::from_utf8(&out.stdout).unwrap());
        assert!(
            doc.get("error")
                .as_str()
                .starts_with(&format!("{feature} requires GPU")),
            "{out:?}"
        );
    }
    for fields in [
        r#""planar_reflection":false"#,
        r#""planar_reflection":{"strength":0}"#,
        r#""renderer":"auto","planar_reflection":true"#,
        r#""renderer":"gpu","planar_reflection":true"#,
    ] {
        let out = dry(fields);
        assert!(out.status.success(), "{out:?}");
    }
    assert!(!tmp.path().join("preview.png").exists());
}

#[test]
fn preferences_are_optional_preserve_effects_and_yield_to_overrides() {
    let tmp = TempDir::new("shot_preference");
    let shot = r#"{"op":"shot","frame":0,"output":"preview.png","width":128,"height":128,
        "camera":{"pos":[0,1,4],"target":[0,0,0]},"renderer":"gpu","ssaa":1,"shadows":true,"shadow_size":1536,"pbr":true,
        "planar_reflection":{"scale":0.75,"wet_film":true,"stretch":1.25}}"#;
    let dry = |opts: &[&str]| {
        let mut args = vec!["submit", "--standalone", "--dry-run", "--json", "-"];
        args.extend_from_slice(opts);
        let r = run_cli(&args, Some(shot), Some(tmp.path()));
        assert!(r.status.success(), "{r:?}");
        parse_json(&String::from_utf8(r.stdout).unwrap())
            .get("result")
            .clone()
    };
    let raw = dry(&[]);
    let options = raw.get("recommendations");
    for (mode, ss, scale, shadow) in [("quality", 2., 1., 2048.), ("speed", 1., 0.5, 1024.)] {
        let patch = options.get(mode);
        assert_eq!(patch.get("ssaa").as_f64(), ss);
        assert_eq!(patch.get("shadow_size").as_f64(), shadow);
        assert_eq!(patch.get("width"), &Val::Null);
        let plane = patch.get("planar_reflection");
        assert_eq!(plane.get("scale").as_f64(), scale);
        assert!(plane.get("wet_film").as_bool());
        assert_eq!(plane.get("stretch").as_f64(), 1.25);
        let applied = dry(&["--prefer", mode]);
        assert_eq!(
            applied.get("cost").get("render").get("pixels").as_f64(),
            128. * 128. * ss * ss
        );
    }
    let overridden = dry(&["--prefer", "quality", "--override", "ssaa=1"]);
    assert_eq!(
        raw.get("cost").get("render"),
        overridden.get("cost").get("render")
    );
    assert!(!tmp.path().join("preview.png").exists());
}

#[test]
fn video_advice_is_conditional_and_rejects_unknown_preferences() {
    let tmp = TempDir::new("video_preference");
    let video = r#"{"op":"shot","output":"clip.mp4","start_frame":0,"end_frame":23,
        "camera":{"pos":[0,1,4],"target":[0,0,0]},"codec":"libx264",
        "shadows":false,"planar_reflection":false}"#;
    let mut args = vec!["submit", "--standalone", "--dry-run", "--json", "-"];
    let run = |args: &[&str]| run_cli(args, Some(video), Some(tmp.path()));
    let out = run(&args);
    assert!(out.status.success(), "{out:?}");
    let doc = parse_json(&String::from_utf8(out.stdout).unwrap());
    let choices = doc.get("result").get("recommendations");
    let speed = choices.get("speed");
    assert_eq!(speed.get("codec").as_str(), "h264");
    assert_eq!(speed.get("encoding_profile").as_str(), "legacy");
    assert_eq!(
        choices.get("quality").get("encoding_profile").as_str(),
        "quality"
    );
    for patch in [speed, choices.get("quality")] {
        for field in [
            "planar_reflection",
            "shadow_size",
            "renderer",
            "fps",
            "end_frame",
        ] {
            assert_eq!(patch.get(field), &Val::Null);
        }
    }
    args.extend(["--prefer", "unknown"]);
    assert!(!run(&args).status.success());
}
