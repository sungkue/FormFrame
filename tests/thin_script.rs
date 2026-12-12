mod common;
use common::glb::{PbrMat, SceneGlbBuilder};
use common::{TempDir, run_cli};
use formframe::{J, parse};
use std::{fs, path::Path};

fn actor(dir: &Path) {
    let mut b = SceneGlbBuilder::new();
    b.add_box(
        [0.0, 0.9, 0.0],
        [0.5, 1.8, 0.3],
        &PbrMat::new("body", [0.6, 0.6, 0.6], 0.0, 0.7),
    );
    fs::write(dir.join("actor.glb"), b.build()).unwrap();
}
/// stdout, stderr and success of one CLI call in `dir`.
fn cli(dir: &Path, args: &[&str]) -> (String, String, bool) {
    let out = run_cli(args, None, Some(dir));
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
        out.status.success(),
    )
}
/// The reply of `<op> --dry-run` for a job file, without its run metrics.
fn dry(dir: &Path, op: &str, file: &str) -> J {
    let (out, _, _) = cli(dir, &[op, "--standalone", "--dry-run", "--json", file]);
    let mut reply = parse(out.lines().last().unwrap().as_bytes()).unwrap();
    if let J::Obj(m) = &mut reply {
        m.remove("metrics");
    }
    reply
}
fn error(reply: &J) -> String {
    reply["error"].s().unwrap_or_default().to_owned()
}
/// The request a job file evaluates to (`tool script FILE`).
fn request(dir: &Path, file: &str) -> Result<J, String> {
    let (out, err, ok) = cli(dir, &["tool", "script", file]);
    if ok {
        Ok(parse(out.trim().as_bytes()).unwrap())
    } else {
        Err(out + &err)
    }
}

#[test]
fn a_flat_script_and_its_json_twin_get_the_same_dry_run_reply() {
    let tmp = TempDir::new("script_flat");
    let dir = tmp.path();
    actor(dir);
    fs::write(
        dir.join("a.ff"),
        "\u{feff}# CRLF and a BOM are fine\r\nw = 640\r\nshot(model=\"actor.glb\", output=\"a.png\", frame=0, width=w, height=w * 9 / 16,\r\n     camera=dict(fov_deg=40), quality=\"fast\")\r\n",
    )
    .unwrap();
    fs::write(
        dir.join("a.json"),
        r#"{"op":"shot","model":"actor.glb","output":"a.png","frame":0,"width":640,"height":360,"camera":{"fov_deg":40},"quality":"fast"}"#,
    )
    .unwrap();
    let (script, json) = (dry(dir, "shot", "a.ff"), dry(dir, "shot", "a.json"));
    assert_eq!(
        script["result"]["status"],
        J::Str("planned".into()),
        "{}",
        script.dump()
    );
    assert_eq!(script.dump(), json.dump());
    // the same rule on stdin: not starting with `{` is a script
    let out = run_cli(
        &["tool", "script", "-"],
        Some("dict(op='shot', fps=24)"),
        Some(dir),
    );
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        r#"{"fps":24,"op":"shot"}"#
    );
}

#[test]
fn a_loop_and_a_def_build_every_keyframe_from_the_formula() {
    let tmp = TempDir::new("script_keys");
    let dir = tmp.path();
    fs::write(
        dir.join("k.ff"),
        "fps = 30\n\ndef swing(f, amp=10):\n    return amp * sin(tau * f / fps)\n\nkeys = []\nfor f in range(90):\n    keys += [dict(frame=f, bone_rot_deg={\"upperarm.L\": [0, 0, swing(f)], \"thigh.R\": [swing(f, amp=-4), 0, 0]})]\nclip_edit(model=\"actor.glb\", clip=\"Wave\", output=\"w.glb\", frames=90, keyposes=keys)\n",
    )
    .unwrap();
    let j = request(dir, "k.ff").unwrap();
    assert_eq!(j["op"], J::Str("clip-edit".into()));
    let keys = j["keyposes"].items().unwrap();
    assert_eq!(keys.len(), 90);
    for (f, key) in keys.iter().enumerate() {
        let s = (std::f64::consts::TAU * f as f64 / 30.0).sin();
        assert_eq!(key["frame"], J::Num(f as f64));
        assert_eq!(
            key["bone_rot_deg"]["upperarm.L"].numbers::<3>().unwrap(),
            [0.0, 0.0, 10.0 * s]
        );
        assert_eq!(
            key["bone_rot_deg"]["thigh.R"].numbers::<3>().unwrap(),
            [-4.0 * s, 0.0, 0.0]
        );
    }
}

#[test]
fn every_template_and_any_json_job_round_trip_through_script_text() {
    let tmp = TempDir::new("script_templates");
    let dir = tmp.path();
    let (list, _, _) = cli(dir, &["tool", "template", "list", "--json"]);
    let list = parse(list.trim().as_bytes()).unwrap();
    let mut names: Vec<String> = list["workflows"]
        .items()
        .unwrap()
        .iter()
        .map(|n| n.s().unwrap().to_owned())
        .collect();
    for ops in list["ops_by_domain"].obj().unwrap().values() {
        names.extend(
            ops.items()
                .unwrap()
                .iter()
                .map(|n| n.s().unwrap().to_owned()),
        );
    }
    assert!(names.len() > 40, "{names:?}");
    for name in &names {
        let (json, _, ok) = cli(dir, &["tool", "template", name, "--json"]);
        assert!(ok, "{name}: {json}");
        let (text, _, ok) = cli(dir, &["tool", "template", name, "--script"]);
        assert!(ok, "{name}: {text}");
        fs::write(dir.join("t.ff"), &text).unwrap();
        let back = request(dir, "t.ff").unwrap_or_else(|e| panic!("{name}: {e}\n{text}"));
        assert_eq!(
            back.dump(),
            parse(json.trim().as_bytes()).unwrap().dump(),
            "{name}:\n{text}"
        );
    }
    // JSON -> script -> JSON for a job no template has: keys that are not names, escapes, null
    let job = r#"{"op":"clip-edit","rig_roles":{"mixamorig:Hips":"pelvis","for":"x"},"note":"a\"b\\c\nd\u0007","n":[-0.5,1e-7,123456789.125],"x":null,"t":true}"#;
    fs::write(dir.join("j.json"), job).unwrap();
    let (text, _, ok) = cli(dir, &["tool", "script", "j.json", "--script"]);
    assert!(ok && text.starts_with("clip_edit("), "{text}");
    fs::write(dir.join("j.ff"), &text).unwrap();
    assert_eq!(
        request(dir, "j.ff").unwrap().dump(),
        parse(job.as_bytes()).unwrap().dump()
    );
}

#[test]
fn script_errors_are_one_line_with_the_line_number() {
    let tmp = TempDir::new("script_errors");
    let dir = tmp.path();
    let cases = [
        ("syntax.ff", "a = 1\nb = (a +\n\nc = 2\n", "script line 2: "),
        (
            "runtime.ff",
            "a = [1, 2]\nb = 3\nc = a[b]\ndict(op='shot')\n",
            "script line 3: list index 3 out of range",
        ),
        (
            "while.ff",
            "x = 1\nwhile x:\n    x = 0\n",
            "script line 2: `while` is not supported",
        ),
        (
            "import.ff",
            "import math\n",
            "script line 1: `import` is not supported",
        ),
        (
            "slice.ff",
            "a = [1, 2, 3]\nb = a[0:2]\n",
            "script line 2: `slicing a[i:j]` is not supported",
        ),
        (
            "list.ff",
            "[1, 2]\n",
            "script line 1: the last expression statement gives a list",
        ),
    ];
    for (file, src, want) in cases {
        fs::write(dir.join(file), src).unwrap();
        let reply = dry(dir, "submit", file);
        let e = error(&reply);
        assert!(e.starts_with(want) && !e.contains('\n'), "{file}: {e}");
    }
    let e = error(&dry(dir, "submit", "while.ff"));
    assert!(
        e.contains("formframe tool template shot --minimal --script"),
        "{e}"
    );
    let (example, _, ok) = cli(dir, &["tool", "template", "shot", "--minimal", "--script"]);
    assert!(ok && example.starts_with("shot("), "{example}");
}

#[test]
fn a_request_error_names_the_script_line_that_built_the_value() {
    let tmp = TempDir::new("script_srcmap");
    let dir = tmp.path();
    actor(dir);
    fs::write(
        dir.join("s.ff"),
        "def body(label):\n    return dict(label=label, model=\"actor.glb\",\n                bogus=1)\n\ncast = [body(\"A\")]\nshot(model=\"actor.glb\", output=\"o.png\", frame=0,\n     actors=cast)\n",
    )
    .unwrap();
    let e = error(&dry(dir, "shot", "s.ff"));
    assert!(
        e.contains("actors[0]: unknown field 'bogus'") && e.ends_with("(script line 2)"),
        "{e}"
    );
    fs::write(
        dir.join("t.ff"),
        "fps = 'x'\n\nshot(model=\"actor.glb\", output=\"o.png\", frame=0, fps=fps)\n",
    )
    .unwrap();
    let e = error(&dry(dir, "shot", "t.ff"));
    assert!(
        e.contains("fps: expected number") && e.ends_with("(script line 3)"),
        "{e}"
    );
}

#[test]
fn the_step_cap_stops_a_huge_loop_with_one_line() {
    let tmp = TempDir::new("script_steps");
    let dir = tmp.path();
    fs::write(dir.join("loop.ff"), "x = 0\nfor i in range(100000):\n    for j in range(100000):\n        x = j\ndict(op='shot')\n").unwrap();
    // growing a list one item at a time stays linear in the step budget
    fs::write(
        dir.join("grow.ff"),
        "xs = []\nfor i in range(50000):\n    xs += [i]\ndict(op='shot', n=len(xs))\n",
    )
    .unwrap();
    assert_eq!(request(dir, "grow.ff").unwrap()["n"], J::Num(50000.0));
    let e = error(&dry(dir, "submit", "loop.ff"));
    assert!(
        e.starts_with("script line ") && e.contains("20000000 steps") && !e.contains('\n'),
        "{e}"
    );
}

#[test]
fn a_json_job_is_read_as_before() {
    let tmp = TempDir::new("script_json");
    let dir = tmp.path();
    actor(dir);
    fs::write(
        dir.join("j.json"),
        r#"  {"op":"shot","model":"actor.glb","output":"o.png","frame":0,"fps":"x"}"#,
    )
    .unwrap();
    let e = error(&dry(dir, "shot", "j.json"));
    assert!(
        e.starts_with("shot.fps: expected number") && !e.contains("script"),
        "{e}"
    );
}

#[test]
fn a_large_binary_input_file_still_gets_the_job_to_write() {
    let tmp = TempDir::new("script_binary");
    let dir = tmp.path();
    let mut glb = b"glTF".to_vec();
    glb.resize(5 << 20, 0);
    fs::write(dir.join("big.glb"), glb).unwrap();
    let e = error(&dry(dir, "inspect", "big.glb"));
    assert!(
        e.contains("is not a job JSON file") && e.contains("\"model\":\"big.glb\""),
        "{e}"
    );
}

#[test]
fn a_large_text_input_file_still_gets_the_job_to_write() {
    let tmp = TempDir::new("script_text_input");
    let dir = tmp.path();
    fs::write(dir.join("big.obj"), "v 1 2 3\n".repeat(700_000)).unwrap();
    let e = error(&dry(dir, "inspect", "big.obj"));
    assert!(
        e.contains("is not a job JSON file") && e.contains("\"model\":\"big.obj\""),
        "{e}"
    );
}
