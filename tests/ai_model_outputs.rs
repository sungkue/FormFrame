mod common;

use common::{TempDir, png::write_png_rgba, run_cli};
use std::{fs, path::Path};

fn submit(dir: &Path, fields: &str, dry: bool, ok: bool) {
    let job = format!(r#"{{"op":"make-model","output":"new.glb","dry_run":{dry},{fields}}}"#);
    let out = run_cli(
        &["submit", "--standalone", "--json", "-"],
        Some(&job),
        Some(dir),
    );
    assert_eq!(out.status.success(), ok, "{job}: {out:?}");
    if !ok {
        assert!(formframe::parse(&out.stdout).unwrap()["error"].s().is_ok());
    }
}

#[test]
fn all_model_paths_are_checked_before_publishing_any_output() {
    let tmp = TempDir::new("model_paths");
    let dir = tmp.path();
    fs::write(dir.join("taken.png"), b"keep").unwrap();
    fs::write(dir.join("shape.mm"), b"tile = box(1, 1, 1)").unwrap();
    for dry in [true, false] {
        for fields in [
            r#""script_file":"shape.mm","preview":"taken.png""#,
            r#""parts":{"tile":{"box":{"size":[1,1,1]},"mat":"steel"}},"render":"taken.png""#,
            r#""script_file":"shape.mm","preview":"new.png","shot":"taken.png""#,
            r#""script_file":"shape.mm","preview":"new.png","render":"other.png""#,
            r#""script_file":"shape.mm","preview":"new.png","shot":"./new.png","overwrite":true"#,
            r#""script_file":"shape.mm","preview":"new.glb","overwrite":true"#,
            r#""script_file":"shape.mm","preview":"shape.mm","overwrite":true"#,
            r#""script_file":"shape.mm","ref_diff":"new.png""#,
            r#""parts":{"tile":{"box":{"size":[1,1,1]},"mat":"steel"}},"ref_depth":"taken.png""#,
        ] {
            submit(dir, fields, dry, false);
            assert_eq!(fs::read(dir.join("taken.png")).unwrap(), b"keep");
            assert_eq!(
                fs::read(dir.join("shape.mm")).unwrap(),
                b"tile = box(1, 1, 1)"
            );
            assert_eq!(fs::read_dir(dir).unwrap().count(), 2, "{fields}");
        }
    }
}

#[test]
fn reference_inputs_survive_overwrite_and_diff_replacement_is_explicit() {
    let tmp = TempDir::new("model_ref");
    let dir = tmp.path();
    let mut rgba = vec![0; 32 * 32 * 4];
    for y in 4..28 {
        rgba[(32 * y + 4) * 4..(32 * y + 28) * 4].fill(255);
    }
    let source = dir.join("ref.png");
    write_png_rgba(&source, 32, 32, &rgba);
    let original = fs::read(&source).unwrap();
    let diff = dir.join("diff.png");
    fs::write(&diff, b"keep").unwrap();
    let base = r#""script":"tile = box(1,1,1)","ref_depth":"ref.png","preview":"new.png","preview_size":384"#;
    for fields in [
        r#""ref_diff":"diff.png""#,
        r#""ref_diff":"./ref.png","overwrite":true"#,
        r#""ref_diff":"new.png","overwrite":true"#,
    ] {
        submit(dir, &format!("{base},{fields}"), false, false);
        assert_eq!(fs::read(&source).unwrap(), original);
        assert_eq!(fs::read(&diff).unwrap(), b"keep");
        assert!(!dir.join("new.png").exists() && !dir.join("new.glb").exists());
    }
    submit(
        dir,
        &format!(r#"{base},"ref_diff":"diff.png","overwrite":true"#),
        false,
        true,
    );
    assert_eq!(fs::read(&source).unwrap(), original);
    assert!(fs::read(&diff).unwrap().starts_with(b"\x89PNG"));
}

#[test]
fn preview_only_eval_respects_no_overwrite() {
    let tmp = TempDir::new("model_eval");
    let dir = tmp.path();
    fs::write(dir.join("shape.mm"), b"tile = box(1,1,1)").unwrap();
    let png = dir.join("preview.png");
    fs::write(&png, b"keep").unwrap();
    for flag in ["--no-overwrite", "--overwrite"] {
        let out = run_cli(
            &[
                "make-model",
                "eval",
                "shape.mm",
                "--preview",
                "preview.png",
                "--size",
                "384",
                flag,
            ],
            None,
            Some(dir),
        );
        assert_eq!(out.status.success(), flag == "--overwrite", "{out:?}");
        let bytes = fs::read(&png).unwrap();
        if flag == "--overwrite" {
            assert!(bytes.starts_with(b"\x89PNG"));
        } else {
            assert_eq!(bytes, b"keep");
        }
    }
}
