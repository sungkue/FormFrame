//! A request is refused once with all its schema-level errors, one `path: what` line each.
use formframe::{parse, validate::request};

fn refuse(job: &str) -> String {
    request(&parse(job.as_bytes()).unwrap())
        .unwrap_err()
        .to_string()
}

#[test]
fn every_schema_error_of_a_request_comes_in_one_refusal() {
    // an unknown top-level field, an unknown nested field, a wrong type, an out-of-range value
    let e = refuse(
        r#"{"op":"shot","model":"a.glb","output":"a.png","frame":0,
            "bogus_top":1,
            "vignette":{"strength":9},
            "exposure":"bright",
            "background":{"top":[1,2,3],"bottom":[1,2,3],"bogus_bg":1}}"#,
    );
    let lines: Vec<&str> = e.lines().collect();
    assert!(lines[0].starts_with("4 errors"), "{e}");
    for want in [
        "shot: unknown field 'bogus_top'",
        "shot.vignette.strength: value outside documented range",
        "shot.exposure:",
        "shot.background: unknown field 'bogus_bg'",
    ] {
        assert_eq!(
            lines.iter().filter(|l| l.contains(want)).count(),
            1,
            "{want}: {e}"
        );
    }
}

#[test]
fn missing_required_fields_are_listed_with_the_other_errors() {
    let e = refuse(r#"{"op":"mesh-polish","bevel_raduis":0.01}"#);
    assert!(e.contains("supply required field model"), "{e}");
    assert!(
        e.contains("unknown field 'bevel_raduis'") && e.contains("bevel_radius"),
        "{e}"
    );
}

#[test]
fn one_error_is_one_line_as_before() {
    let e = refuse(r#"{"op":"mesh-polish","model":"a.glb","output":"b.glb","bevel_raduis":0.01}"#);
    assert_eq!(e.lines().count(), 1, "{e}");
    assert!(
        e.starts_with("mesh-polish: unknown field 'bevel_raduis'"),
        "{e}"
    );
}

#[test]
fn a_long_list_is_capped_and_counts_the_rest() {
    let extra: String = (0..30).map(|i| format!(r#","bogus_{i}":1"#)).collect();
    let e = refuse(&format!(
        r#"{{"op":"shot","model":"a.glb","output":"a.png","frame":0{extra}}}"#
    ));
    let lines: Vec<&str> = e.lines().collect();
    assert!(lines[0].starts_with("30 errors"), "{e}");
    assert_eq!(
        lines
            .iter()
            .filter(|l| l.contains("unknown field 'bogus_"))
            .count(),
        20,
        "{e}"
    );
    assert!(lines.last().unwrap().contains("and 10 more"), "{e}");
}

#[test]
fn a_large_request_is_still_refused_without_work() {
    // ~20 KB: 400 particles, each with one unknown field
    let parts: Vec<String> = (0..400)
        .map(|i| format!(r#"{{"kind":"sparks","pos":[0,1,0],"count":10,"bogus_{i}":0}}"#))
        .collect();
    let job = format!(
        r#"{{"op":"shot","model":"a.glb","output":"a.png","frame":0,"vfx_particles":[{}]}}"#,
        parts.join(",")
    );
    assert!(job.len() > 20_000);
    let t = std::time::Instant::now();
    let e = refuse(&job);
    let ms = t.elapsed().as_secs_f64() * 1e3;
    eprintln!("validation of {} B: {ms:.1} ms", job.len());
    assert!(
        e.starts_with("400 errors") && e.contains("and 380 more"),
        "{e}"
    );
    assert!(ms < 500., "{ms} ms");
}
