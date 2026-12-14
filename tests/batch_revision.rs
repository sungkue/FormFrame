mod common;
use common::{TempDir, fixtures::build_action_gltf, json::Val, run_cli_checked};
use std::fs;

#[test]
fn only_changed_assets_are_rendered_again() {
    let dir = TempDir::new("media_revision");
    let root = dir.path();
    build_action_gltf(root, "hero", [0.6, 0.4, 0.3, 1.], 1.);
    let run = |version: &str, reuse: &str| -> Vec<Val> {
        let job = format!(
            r#"{{"op":"batch","root_dir":"out","max_parallel":2,"actions":[{{
            "name":"dialogue","version":"{version}",{reuse}
            "steps":[
                {{"id":"actor","op":"shot","model":"hero.gltf","frame":0,"renderer":"cpu","size":64}},
                {{"id":"cue","op":"sound","duration_s":1,"layers":[{{"id":"tone","preset":"impact"}}]}}
            ]}}]}}"#
        );
        let reply = run_cli_checked(root, None, &job);
        reply.get("result").get("actions").as_arr()[0]
            .get("steps")
            .as_arr()
            .to_vec()
    };
    let source = run("v1", "");
    let version = run("v2", r#""reuse_from":"v1","#);
    assert_eq!(version.len(), 2);
    for (a, b) in source.iter().zip(&version) {
        assert_eq!(a.get("status").as_str(), "executed");
        assert_eq!(b.get("status").as_str(), "cached");
        assert_eq!(b.get("reused_from").as_str(), "v1");
        assert_ne!(a.get("product"), b.get("product"));
        assert_eq!(
            fs::read(a.get("product").as_str()).unwrap(),
            fs::read(b.get("product").as_str()).unwrap()
        );
    }
    // Replacing the input under the original name must invalidate only its consumers.
    build_action_gltf(root, "hero", [0.1, 0.4, 0.3, 1.], 1.);
    let changed = run("v3", r#""reuse_from":"v2","#);
    assert_eq!(changed[0].get("status").as_str(), "executed");
    assert_eq!(changed[1].get("status").as_str(), "cached");
}
