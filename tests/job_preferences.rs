mod common;
use common::{TempDir, json::parse_json, run_cli};

#[test]
fn preferences_reach_direct_jobs_and_batch_steps() {
    let tmp = TempDir::new("job_preferences");
    let sound = r#"{"op":"sound","duration_s":1,"layers":[{"id":"tone","preset":"impact"}],"output":"cue.wav"}"#;
    let plan = |op: &str, input: &str, flags: &[&str]| {
        let mut args = vec![op, "--standalone", "--dry-run", "--json", "-"];
        args.extend_from_slice(flags);
        let r = run_cli(&args, Some(input), Some(tmp.path()));
        assert!(r.status.success(), "{r:?}");
        parse_json(&String::from_utf8(r.stdout).unwrap())
            .get("result")
            .clone()
    };
    let raw = plan("submit", sound, &[]);
    for (mode, rate) in [("speed", 32000.), ("quality", 48000.)] {
        assert_eq!(
            raw.get("recommendations")
                .get(mode)
                .get("sample_rate")
                .as_f64(),
            rate
        );
        let applied = plan("sound", sound, &["--prefer", mode]);
        assert_eq!(applied.get("preview").get("sr").as_f64(), rate);
    }
    let explicit = plan(
        "submit",
        sound,
        &["--prefer", "speed", "--override", "sample_rate=44100"],
    );
    assert_eq!(explicit.get("preview").get("sr").as_f64(), 44100.);
    let batch = r#"{"op":"batch","root_dir":"out","actions":[{"name":"one","version":"v1","steps":[{"id":"cue","op":"sound","duration_s":1,"layers":[{"id":"tone","preset":"impact"}]}]}]}"#;
    let b = plan("submit", batch, &[]);
    let step = &b.get("actions").as_arr()[0].get("steps").as_arr()[0];
    assert_eq!(step.get("recommendations"), raw.get("recommendations"));
    assert!(!tmp.path().join("cue.wav").exists());
}
