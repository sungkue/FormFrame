//! Phase 1 differential parity and throughput tests for the precompiled `SchemaSpec` validator
//! against raw `job.schema.json`.
use formframe::{
    J, parse,
    spec::OPS,
    validate::{request, request_template},
};
use std::time::Instant;

fn op_error(job: &str, allow_refs: bool) -> String {
    let v = parse(job.as_bytes()).expect("valid JSON test input");
    let res = if allow_refs {
        request_template(&v)
    } else {
        request(&v)
    };
    res.unwrap_err().to_string()
}

fn minimal_valid_requests() -> Vec<(&'static str, J)> {
    // Representative minimal valid payloads across all 42 built-in ops.
    let raw: &[(&str, &str)] = &[
        (
            "make-model",
            r#"{"op":"make-model","script":"b = box(1,1,1)","output":"m.glb"}"#,
        ),
        (
            "mesh-polish",
            r#"{"op":"mesh-polish","model":"a.glb","output":"b.glb"}"#,
        ),
        (
            "retopo",
            r#"{"op":"retopo","model":"a.glb","output":"b.glb"}"#,
        ),
        (
            "bake-maps",
            r#"{"op":"bake-maps","high":"h.glb","low":"l.glb","output":"b.glb"}"#,
        ),
        (
            "assemble",
            r#"{"op":"assemble","model":"a.glb","output":"b.glb"}"#,
        ),
        ("mesh-qa", r#"{"op":"mesh-qa","model":"a.glb"}"#),
        (
            "shape-diff",
            r#"{"op":"shape-diff","model":"a.glb","reference":"ref.png"}"#,
        ),
        ("inspect", r#"{"op":"inspect","model":"a.glb"}"#),
        ("rig", r#"{"op":"rig","model":"a.glb","output":"r.glb"}"#),
        ("sample", r#"{"op":"sample","model":"a.glb","clip":"Idle"}"#),
        (
            "contact-detect",
            r#"{"op":"contact-detect","tracks":"t.json"}"#,
        ),
        ("mirror-fix", r#"{"op":"mirror-fix","tracks":"t.json"}"#),
        (
            "retarget",
            r#"{"op":"retarget","model":"a.glb","tracks":"t.json","clip":"Walk","output":"b.glb"}"#,
        ),
        (
            "align",
            r#"{"op":"align","model":"a.glb","video":"v.mp4","source_clip":"Idle","clip":"Walk","keys":[{"video_frame":0,"clip_frame":0}],"output":"b.glb"}"#,
        ),
        (
            "game-timing",
            r#"{"op":"game-timing","timing":{"tell_s":0.2,"hit_s":0.1,"recovery_s":0.2},"source_tell":2,"source_hit":5,"source_end":10}"#,
        ),
        (
            "root-motion",
            r#"{"op":"root-motion","model":"a.glb","source_clip":"Walk","clip":"Walk_RM","bone":"hips","mode":"extract","output":"b.glb"}"#,
        ),
        (
            "clip-edit",
            r#"{"op":"clip-edit","model":"a.glb","source_clip":"@rest","clip":"Walk","output":"b.glb"}"#,
        ),
        ("undo", r#"{"op":"undo","model":"a.glb","output":"b.glb"}"#),
        (
            "sync-check",
            r#"{"op":"sync-check","views":{"cam0":"v0.mp4","cam1":"v1.mp4"},"events":[{"joint":"r_foot","kind":"apex"}]}"#,
        ),
        (
            "triangulate",
            r#"{"op":"triangulate","views":{"cam0":"v0.mp4"},"cameras":"c.json","output_json":"t.json"}"#,
        ),
        (
            "calibrate-camera",
            r#"{"op":"calibrate-camera","model":"a.glb","video":"v.mp4","output":"c.json"}"#,
        ),
        (
            "silhouette-fit",
            r#"{"op":"silhouette-fit","model":"a.glb","video":"v.mp4","cameras":"c.json","clip":"Walk","output":"b.glb"}"#,
        ),
        (
            "start",
            r#"{"op":"start","model":"a.glb","cameras":"c.json","output":"s.png"}"#,
        ),
        (
            "shot",
            r#"{"op":"shot","model":"a.glb","output":"s.png","frame":0}"#,
        ),
        (
            "sheet",
            r#"{"op":"sheet","model":"a.glb","clip":"Idle","output":"s.png"}"#,
        ),
        (
            "motion-sheet",
            r#"{"op":"motion-sheet","model":"a.glb","clip":"Idle","output":"s.png"}"#,
        ),
        (
            "compare",
            r#"{"op":"compare","model":"a.glb","clips":[{"clip":"Idle"}],"output":"c.mp4"}"#,
        ),
        (
            "trails",
            r#"{"op":"trails","model":"a.glb","clip":"Idle","output":"t.png"}"#,
        ),
        (
            "shell",
            r#"{"op":"shell","model":"a.glb","output":"s.png"}"#,
        ),
        ("framing-qa", r#"{"op":"framing-qa","model":"a.glb"}"#),
        ("beat-detect", r#"{"op":"beat-detect","audio":"a.wav"}"#),
        (
            "edit",
            r#"{"op":"edit","clips":[{"video":"a.mp4"}],"output":"e.mp4"}"#,
        ),
        (
            "sound",
            r#"{"op":"sound","output":"s.wav","duration_s":1.0,"layers":[{"id":"l1","preset":"impact","at_s":0.0}]}"#,
        ),
        (
            "reference",
            r#"{"op":"reference","video":"v.mp4","output":"r.png"}"#,
        ),
        (
            "overlay",
            r#"{"op":"overlay","video":"v.mp4","views2d":"v2d.json","edges":[["a","b"]],"source_size":[640,480],"output":"o.png"}"#,
        ),
        (
            "batch",
            r#"{"op":"batch","root_dir":"out","actions":[{"name":"a","version":"v1","steps":[{"id":"s1","op":"inspect","model":"a.glb"}]}]}"#,
        ),
        ("score", r#"{"op":"score","model":"a.glb","clip":"Idle"}"#),
        (
            "diff",
            r#"{"op":"diff","model":"a.glb","clips":["Walk","Idle"]}"#,
        ),
        ("job-status", r#"{"op":"job-status","job_id":"j1"}"#),
        ("job-wait", r#"{"op":"job-wait","job_id":"j1"}"#),
        ("job-cancel", r#"{"op":"job-cancel","job_id":"j1"}"#),
        ("job-list", r#"{"op":"job-list"}"#),
    ];
    raw.iter()
        .map(|&(op, s)| (op, parse(s.as_bytes()).expect(op)))
        .collect()
}

#[test]
fn examples_all_validate_cleanly() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
    let mut count = 0usize;
    let mut entries: Vec<_> = std::fs::read_dir(&dir)
        .expect("examples dir")
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    entries.sort();
    assert!(!entries.is_empty(), "no example JSON files found");
    for path in entries {
        let bytes = std::fs::read(&path).expect("read example");
        let job = parse(&bytes).expect("parse example");
        request(&job).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        count += 1;
    }
    assert!(count >= 5, "expected at least 5 examples, got {count}");
}

#[test]
fn adversarial_validator_contracts_hold() {
    // 1. @step_id vs @rest
    assert!(
        request_template(
            &parse(br#"{"op":"shot","model":"@prev","output":"@out","frame":"@f"}"#).unwrap()
        )
        .is_ok()
    );
    let e = op_error(
        r#"{"op":"shot","model":"a.glb","output":"f.png","frame":"@invalid"}"#,
        false,
    );
    assert!(e.contains("shot.frame"), "{e}");
    assert!(
        request(
            &parse(br#"{"op":"shot","model":"a.glb","clip":"@rest","output":"f.png","frame":0}"#)
                .unwrap()
        )
        .is_ok()
    );

    // 2. oneOf type mismatch, best-matching object shape, multi-shape tie
    let e = op_error(
        r#"{"op":"shot","model":"a.glb","output":"f.png","frame":0,"vignette":"x"}"#,
        false,
    );
    assert_eq!(
        e,
        r#"shot.vignette: expected boolean or number or object, got string "x""#
    );
    let e = op_error(
        r#"{"op":"shot","model":"a.glb","output":"f.png","frame":0,"background":{"top":[1,2,3],"bottom":[1,2,3],"bogus":1}}"#,
        false,
    );
    assert!(e.contains("shot.background: unknown field 'bogus'"), "{e}");
    let e = op_error(
        r#"{"op":"shot","model":"a.glb","output":"f.png","frame":0,"follow_actor":{"actor":0,"fov_deg":179}}"#,
        false,
    );
    assert!(
        e.contains("shot.follow_actor.fov_deg") && e.contains("< 179"),
        "{e}"
    );

    // 3. unknown fields with typo & nested-field hints (closed & open)
    let e = op_error(
        r#"{"op":"shot","model":"a.glb","output":"f.png","frame":0,"radial_blur":{"strength":0.2}}"#,
        false,
    );
    assert!(e.contains("did you mean 'lens.radial_blur'?"), "{e}");
    let e = op_error(
        r#"{"op":"mesh-polish","model":"a.glb","output":"b.glb","bevel_raduis":0.01}"#,
        false,
    );
    assert!(
        e.contains("bevel_radius") && e.contains("tool describe --op mesh-polish"),
        "{e}"
    );
    let e = op_error(r#"{"op":"mesh-polsh","model":"a.glb"}"#, false);
    assert!(e.contains("mesh-polish") && e.contains("tool index"), "{e}");

    // 4. enum typo + description
    let e = op_error(
        r#"{"op":"shot","model":"a.glb","output":"f.png","frame":0,"tonemap_mode":"agxx"}"#,
        false,
    );
    assert!(
        e.contains("did you mean 'agx'?") && e.contains("choose one of"),
        "{e}"
    );

    // 5. numeric bounds (min, exclusiveMin, max, exclusiveMax)
    let e = op_error(
        r#"{"op":"shot","model":"a.glb","output":"f.png","frame":-1}"#,
        false,
    );
    assert!(e.contains(">= 0"), "{e}");
    let e = op_error(
        r#"{"op":"shot","model":"a.glb","output":"f.png","frame":0,"grain":{"size":0}}"#,
        false,
    );
    assert!(e.contains(">= 1"), "{e}");
    let e = op_error(
        r#"{"op":"shot","model":"a.glb","output":"f.png","frame":0,"actors":[{"model":"b.glb","beats":[{"clip":"Idle","t0":0,"t1":0}]}]}"#,
        false,
    );
    assert!(e.contains("> 0"), "{e}");
    let e = op_error(
        r#"{"op":"shot","model":"a.glb","output":"f.png","frame":0,"material_overrides":[{"match":"wall","roughness":1.1}]}"#,
        false,
    );
    assert!(e.contains("<= 1"), "{e}");

    // 6. minLength with multi-byte UTF-8
    let e = op_error(
        r#"{"op":"shot","model":"a.glb","output":"f.png","frame":0,"material_overrides":[{"match":"","shader":"wood_plank"}]}"#,
        false,
    );
    assert!(e.contains("string too short"), "{e}");
    assert!(
        request(
            &parse(
                r#"{"op":"shot","model":"a.glb","output":"f.png","frame":0,"material_overrides":[{"match":"한","shader":"wood_plank"}]}"#.as_bytes()
            )
            .unwrap()
        )
        .is_ok()
    );

    // 7. minItems / maxItems / uniqueItems
    let e = op_error(
        r#"{"op":"shot","model":"a.glb","output":"f.png","frame":0,"color_balance":{"gamma":[1,0]}}"#,
        false,
    );
    assert!(e.contains("exactly 3"), "{e}");
    let e = op_error(
        r#"{"op":"shot","model":"a.glb","output":"f.png","frame":0,"passes":["rgb","rgb"]}"#,
        false,
    );
    assert!(e.contains("duplicate items"), "{e}");

    // 8. required
    let e = op_error(r#"{"op":"score"}"#, false);
    assert!(e.contains("supply required field model"), "{e}");

    // 9. x-time valid/invalid & x-pos object bind
    assert!(
        request(
            &parse(
                br#"{"op":"shot","model":"a.glb","output":"f.mp4","hitstops":[{"t":"0.5s","duration_s":0.1}]}"#
            )
            .unwrap()
        )
        .is_ok()
    );
    let e = op_error(
        r#"{"op":"shot","model":"a.glb","output":"f.mp4","hitstops":[{"t":"@@bad!!","duration_s":0.1}]}"#,
        false,
    );
    assert!(e.contains("hitstops[0].t"), "{e}");
    assert!(
        request(
            &parse(
                br#"{"op":"shot","model":"a.glb","output":"f.png","frame":0,"point_lights":[{"pos":{"actor":0,"bone":"head"}}]}"#
            )
            .unwrap()
        )
        .is_ok()
    );

    // 10. job.schema.json parity check on emitted root op count
    let raw_schema = parse(include_bytes!("../job.schema.json")).expect("job.schema.json");
    let raw_ops = raw_schema["oneOf"].items().expect("oneOf").len();
    assert_eq!(raw_ops, OPS.len(), "op count matches job.schema.json");
}

#[test]
fn precompiled_validator_throughput_benchmark() {
    let jobs = minimal_valid_requests();
    let batch_bytes = std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/cutscene-vfx-batch.json"),
    )
    .unwrap();
    let batch = parse(&batch_bytes).unwrap();
    let explainer_bytes = std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/mograph-explainer.json"),
    )
    .unwrap();
    let explainer = parse(&explainer_bytes).unwrap();

    // Verify every payload in the benchmark is valid first (note: some minimal samples
    // intentionally omit op-specific combos; we only assert schema acceptance via request_template).
    let mut accepted = Vec::with_capacity(jobs.len());
    for (op, j) in jobs {
        match request_template(&j) {
            Ok(()) => accepted.push((op, j)),
            Err(e) => eprintln!("SKIP {op}: {e}"),
        }
    }
    assert_eq!(
        accepted.len(),
        OPS.len(),
        "expected all {} minimal requests accepted, got {}",
        OPS.len(),
        accepted.len()
    );
    request(&batch).expect("cutscene-vfx-batch");
    request(&explainer).expect("mograph-explainer");

    const ITERS: usize = 100;
    let t0 = Instant::now();
    for _ in 0..ITERS {
        for (_, j) in &accepted {
            let _ = request_template(j);
        }
        let _ = request(&batch);
        let _ = request(&explainer);
    }
    let elapsed = t0.elapsed();
    let total_validations = ITERS * (accepted.len() + 2);
    let us_per_val = elapsed.as_secs_f64() * 1_000_000.0 / total_validations as f64;
    let vals_per_sec = total_validations as f64 / elapsed.as_secs_f64();
    eprintln!(
        "p1_validator_bench: {total_validations} validations ({} ops + batch + explainer x {ITERS}) in {:.2} ms ({us_per_val:.2} us/op, {vals_per_sec:.0} ops/s)",
        accepted.len(),
        elapsed.as_secs_f64() * 1000.0
    );
    assert!(
        elapsed.as_secs() < 30,
        "validator benchmark unexpectedly slow: {elapsed:?}"
    );
}
