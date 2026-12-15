mod common;

use common::{TempDir, run_cli};
use formframe::{J, parse};
use std::fs;

#[test]
fn summaries_keep_full_reports_and_do_not_change_assets() {
    let dir = TempDir::new("summary");
    let path = dir.path();
    let run = |args: &[&str], stdin: Option<&str>| {
        let out = run_cli(args, stdin, Some(path));
        assert!(out.status.success(), "{out:?}");
        parse(&out.stdout).unwrap()
    };
    let read = |name: &str| fs::read(path.join(name)).unwrap();
    fs::write(
        path.join("test.mm"),
        "base = box(1,1,1)\ninner = box(0.1,0.1,0.1)\n",
    )
    .unwrap();
    let model = ["make-model", "eval", "test.mm", "-o", "base.glb"];
    let expected = run(&model, None);
    let glb = read("base.glb");
    let actual = run(
        &[&model[..], &["--summary", "model.json", "--overwrite"]].concat(),
        None,
    );
    assert_eq!(read("base.glb"), glb);
    assert_eq!(parse(&read("model.json")).unwrap(), expected);
    assert_eq!(actual["alerts"], expected["alerts"]);
    assert_eq!(actual["bbox"], expected["bbox"]);
    assert_ne!(actual["parts_omitted"], J::Null);
    assert_eq!(actual["full_report"].s().unwrap(), "model.json");
    let dry = [&model[..3], &["--dry-run", "--summary", "dry.json"]].concat();
    let plan = run(&dry, None);
    assert_eq!(plan["totals"], expected["totals"]);
    assert_eq!(plan["alerts"], expected["alerts"]);
    assert_eq!(plan["parts_omitted"], actual["parts_omitted"]);
    assert_eq!(plan["full_report"], J::Null);
    assert!(!path.join("dry.json").exists());
    let job = r#"{"op":"shot","auto":true,"model":"base.glb","frame":0,"width":128,"height":128,"output":"a.png"}"#;
    let shot = ["submit", "--standalone", "--renderer", "cpu", "--json", "-"];
    let full = run(&shot, Some(job));
    let short = [&shot[..], &["--summary", "shot.json"]].concat();
    let view = run(&short, Some(&job.replace("a.png", "b.png")));
    let raw = parse(&read("shot.json")).unwrap();
    assert_eq!(read("a.png"), read("b.png"));
    assert_eq!(full["result"]["probe"], raw["result"]["probe"]);
    assert_eq!(view["result"]["warnings"], raw["result"]["warnings"]);
    assert_eq!(view["adjusted"], raw["adjusted"]);
    assert_eq!(view["full_report"].s().unwrap(), "shot.json");
    let blocked = run_cli(&short, Some(&job.replace("a.png", "c.png")), Some(path));
    assert!(!blocked.status.success() && !path.join("c.png").exists());
    assert_eq!(parse(&read("shot.json")).unwrap(), raw);
}
