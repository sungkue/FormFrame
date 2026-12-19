mod common;

use formframe::{
    R, arr,
    ext::{
        CpuRenderContext, CustomOpHandler, CustomOpSpec, ExtensionRegistry, FrameSample,
        GateScoreEvent, GateScoreHook, GpuRenderPassState, PRO_INSTALL, PRO_PURCHASE,
        PhysicsActorState, PhysicsFrameSample, PhysicsStepHook, PhysicsStepResult,
        PreparedRenderShot, PresetFamilySpec, PresetSpec, RenderPassHook, RenderStage,
        RenderViewUniforms, SceneSynthesisHook, with_test_registry,
    },
    gate::GateIssue,
    gpu::gl::{GLuint, Gl},
    json::parse,
    model::Model,
    num, obj, st,
};
use std::{
    any::Any,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

fn run_cli_raw(args: &[&str], stdin_json: Option<&str>) -> (bool, String, String) {
    let out = common::run_cli(args, stdin_json, None);
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn make_temp_dir(tag: &str) -> std::path::PathBuf {
    let p = std::env::temp_dir().join(format!(
        "ff_opencore_{tag}_{}_{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).unwrap();
    p
}

fn write_minimal_rig_glb(path: &Path) {
    let mut bin_buf = Vec::new();
    use common::glb::{push_f32, push_u16};
    let verts = [
        -0.1f32, 0.0, -0.1, 0.1, 0.0, -0.1, 0.1, 1.0, -0.1, -0.1, 1.0, -0.1,
    ];
    let norms = [0.0f32, 0.0, 1.0].repeat(4);
    let idx = [0u16, 1, 2, 0, 2, 3];
    let jnts = [0u16, 0, 0, 0].repeat(4);
    let wts = [1.0f32, 0.0, 0.0, 0.0].repeat(4);
    let ibm = [
        1.0f32, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
    ];
    let times = [0.0f32, 1.0f32];
    let rot = [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
    let bvs = [
        push_f32(&mut bin_buf, &verts),
        push_f32(&mut bin_buf, &norms),
        push_u16(&mut bin_buf, &idx),
        push_u16(&mut bin_buf, &jnts),
        push_f32(&mut bin_buf, &wts),
        push_f32(&mut bin_buf, &ibm),
        push_f32(&mut bin_buf, &times),
        push_f32(&mut bin_buf, &rot),
    ];
    let bv_json: Vec<String> = bvs
        .iter()
        .map(|&(o, l)| format!(r#"{{"buffer":0,"byteOffset":{o},"byteLength":{l}}}"#))
        .collect();
    let doc = format!(
        r#"{{
  "asset":{{"version":"2.0"}},
  "scene":0,
  "scenes":[{{"nodes":[0,1]}}],
  "nodes":[{{"name":"Hips","translation":[0,0,0]}},{{"name":"BodyMesh","mesh":0,"skin":0}}],
  "skins":[{{"joints":[0],"inverseBindMatrices":5}}],
  "buffers":[{{"byteLength":{}}}],
  "bufferViews":[{}],
  "accessors":[
    {{"bufferView":0,"componentType":5126,"count":4,"type":"VEC3","min":[-0.1,0,-0.1],"max":[0.1,1,0.1]}},
    {{"bufferView":1,"componentType":5126,"count":4,"type":"VEC3"}},
    {{"bufferView":2,"componentType":5123,"count":6,"type":"SCALAR"}},
    {{"bufferView":3,"componentType":5123,"count":4,"type":"VEC4"}},
    {{"bufferView":4,"componentType":5126,"count":4,"type":"VEC4"}},
    {{"bufferView":5,"componentType":5126,"count":1,"type":"MAT4"}},
    {{"bufferView":6,"componentType":5126,"count":2,"type":"SCALAR","min":[0],"max":[1]}},
    {{"bufferView":7,"componentType":5126,"count":2,"type":"VEC4"}}
  ],
  "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0,"NORMAL":1,"JOINTS_0":3,"WEIGHTS_0":4}},"indices":2}}]}}],
  "animations":[{{"name":"idle","samplers":[{{"input":6,"output":7}}],"channels":[{{"sampler":0,"target":{{"node":0,"path":"rotation"}}}}]}}]
}}"#,
        bin_buf.len(),
        bv_json.join(",")
    );
    std::fs::write(path, common::glb::build_glb(&doc, &bin_buf)).unwrap();
}

/// A paid name in the community build: `PRO_LICENSE_REQUIRED[<module>]`, then what the add-in adds,
/// where to buy it, how to install the key and the free path.
fn assert_offer(msg: &str, module: &str) {
    assert!(
        msg.contains(&format!("PRO_LICENSE_REQUIRED[{module}]")),
        "expected PRO_LICENSE_REQUIRED[{module}], got: {msg}"
    );
    assert!(msg.contains(PRO_PURCHASE), "no purchase contact: {msg}");
    assert!(msg.contains(PRO_INSTALL), "no install command: {msg}");
    assert!(
        msg.contains("Free alternative:"),
        "no free alternative: {msg}"
    );
    assert!(
        !msg.contains("did you mean"),
        "paid name read as a typo: {msg}"
    );
}

#[test]
fn community_binary_rejects_pro_ops_and_fields_cleanly() {
    for (op, module) in [
        ("cosmos", "cosmos"),
        ("terra_fsi", "terra_fsi"),
        ("terra-fsi", "terra_fsi"),
        ("fsi_2way", "terra_fsi"),
        ("fsi-2way", "terra_fsi"),
    ] {
        let job = format!(r#"{{"op":"{op}"}}"#);
        let (ok, stdout, stderr) =
            run_cli_raw(&["submit", "--standalone", "--json", "-"], Some(&job));
        assert!(!ok, "community binary should reject pro op {op}");
        assert_offer(&format!("{stdout}{stderr}"), module);
    }

    for open_op in ["pro-world", "pro_world", "crowd_nav"] {
        let job = format!(r#"{{"op":"{open_op}"}}"#);
        let (ok, stdout, stderr) =
            run_cli_raw(&["submit", "--standalone", "--json", "-"], Some(&job));
        assert!(
            !ok,
            "unregistered op {open_op} should fail schema validation"
        );
        let msg = format!("{stdout}{stderr}");
        assert!(
            !msg.contains("PRO_LICENSE_REQUIRED"),
            "{open_op} should not be blocked by PRO_LICENSE_REQUIRED: {msg}"
        );
    }

    let tmp = make_temp_dir("comm_guard");
    let glb = tmp.join("rig.glb");
    write_minimal_rig_glb(&glb);
    let shot_job = format!(
        r#"{{"op":"shot","model":"{}","cosmos":{{"frame_keys":[{{"frame":0,"origin":[0,0,0],"quat":[0,0,0,1]}}]}},"output":"{}"}}"#,
        glb.to_string_lossy().replace('\\', "/"),
        tmp.join("out.png").to_string_lossy().replace('\\', "/"),
    );
    let (ok, stdout, stderr) =
        run_cli_raw(&["submit", "--standalone", "--json", "-"], Some(&shot_job));
    assert!(!ok);
    assert_offer(&format!("{stdout}{stderr}"), "cosmos");

    for job in [
        r#"{"op":"world"}"#,
        r#"{"op":"shot","world":{"preset":"meadow"}}"#,
        r#"{"op":"score","world":{}}"#,
        r#"{"op":"batch","actions":[{"steps":[{"op":"world"}]}]}"#,
    ] {
        let (ok, out, err) = run_cli_raw(&["submit", "--standalone", "--json", "-"], Some(job));
        let message = format!("{out}{err}");
        assert!(!ok && message.contains("WORLD_RETIRED"), "{message}");
        assert!(message.contains("shot.terrain") && !message.contains(PRO_PURCHASE));
    }

    for (op, module) in [("cosmos", "cosmos"), ("terra-fsi", "terra_fsi")] {
        let (ok_desc, out_d, err_d) =
            run_cli_raw(&["tool", "describe", "--op", op, "--json"], None);
        assert!(!ok_desc);
        assert_offer(&format!("{out_d}{err_d}"), module);
        let (ok_tpl, out_t, err_t) = run_cli_raw(&["tool", "template", op, "--json"], None);
        assert!(!ok_tpl);
        assert_offer(&format!("{out_t}{err_t}"), module);
    }

    // a paid shot field in --fields names its license (summary and --full alike), not "unknown field"
    for extra in [None, Some("--full")] {
        let mut args = vec![
            "tool",
            "describe",
            "--op",
            "shot",
            "--fields",
            "material_overrides.match,cosmos.starfield",
            "--json",
        ];
        args.extend(extra);
        let (ok, out, err) = run_cli_raw(&args, None);
        assert!(!ok);
        assert_offer(&format!("{out}{err}"), "cosmos");
    }

    // `auth <KEY>` belongs to the Pro build; here it must not be read as a job file path
    let (ok_auth, out_a, err_a) = run_cli_raw(&["auth", "not-a-key"], None);
    assert!(!ok_auth);
    let auth = format!("{out_a}{err_a}");
    assert!(
        auth.contains("FormFrame Pro build") && auth.contains(PRO_PURCHASE),
        "{auth}"
    );

    // discovery shows the add-ins as license required in one index line, which names the command
    // that prints each one's full offer; domain cards carry no add-in entries
    let index = formframe::discovery::index().unwrap();
    let line = index["addins"].s().unwrap();
    assert!(line.starts_with("license required:"), "{line}");
    assert!(line.contains("formframe tool describe --op <id>"), "{line}");
    assert!(!line.contains("world="), "{line}");
    for id in ["cosmos", "terra_fsi"] {
        assert!(line.contains(&format!("{id}=")), "{line}");
        let (ok, out, err) = run_cli_raw(&["tool", "describe", "--op", id, "--json"], None);
        assert!(!ok);
        assert_offer(&format!("{out}{err}"), id);
    }
    for domain in ["modeling", "lookdev", "motion"] {
        assert_eq!(
            formframe::discovery::domain(domain).unwrap()["addins"],
            formframe::J::Null
        );
    }
    let _ = std::fs::remove_dir_all(&tmp);
}

/// A paid add-in as the Pro build registers it: an op whose object is also a shot field.
struct MockAddinOp(&'static str);
impl CustomOpHandler for MockAddinOp {
    fn spec(&self) -> CustomOpSpec {
        let schema = format!(
            r##"{{"type":"object","required":["op","starfield"],"description":"Mock add-in.","properties":{{
                "op":{{"const":"{}"}},
                "starfield":{{"type":"object","properties":{{"seed":{{"type":"integer"}},"tint":{{"$ref":"#/$defs/rgb"}}}},"allOf":[{{"properties":{{"halo":{{"type":"number"}}}}}}]}}}},
                "$defs":{{"rgb":{{"type":"array","items":{{"type":"number"}},"minItems":3,"maxItems":3}}}}}}"##,
            self.0
        );
        CustomOpSpec {
            op: self.0,
            domain: "lookdev",
            summary: "Mock paid add-in op.",
            schema: parse(schema.as_bytes()).unwrap(),
            result_schema: Some(obj([("type", st("object"))])),
            uses_render_slot: false,
            batch_product: None,
        }
    }
    fn execute(&self, _job: &formframe::J) -> R<formframe::J> {
        Ok(obj([]))
    }
    fn cost(&self, _job: &formframe::J) -> R<Option<formframe::J>> {
        Ok(Some(obj([("stars", num(5))])))
    }
}

#[test]
fn discovery_lists_extension_defined_domains() {
    use formframe::discovery::{describe_domain, describe_op, domain, index, search, template};

    assert_eq!(formframe::EXT_API_VERSION, 1);
    struct CustomDomain;
    impl CustomOpHandler for CustomDomain {
        fn spec(&self) -> CustomOpSpec {
            CustomOpSpec {
                domain: "studio",
                ..MockAddinOp("star-map").spec()
            }
        }
        fn execute(&self, _: &formframe::J) -> R<formframe::J> {
            Ok(obj([]))
        }
    }
    let base = index().unwrap()["total_ops"].u().unwrap();
    let mut reg = ExtensionRegistry::new();
    reg.register_op(CustomDomain)
        .register_op(MockAddinOp("star-map"));
    with_test_registry(reg, || {
        let idx = index().unwrap();
        assert_eq!(idx["total_ops"].u().unwrap(), base + 1);
        let studio = idx["domains"].items().unwrap().last().unwrap();
        assert_eq!(studio["id"], st("studio"));
        assert_eq!(studio["ops"], arr([st("star-map")]));
        assert_eq!(
            domain("studio").unwrap()["ops"].items().unwrap()[0]["op"],
            st("star-map")
        );
        assert_eq!(
            describe_domain("studio", false).unwrap()["oneOf"]
                .items()
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            describe_op("star-map", None, false).unwrap()["domain"],
            st("studio")
        );
        assert_eq!(
            template(Some("star-map"), true).unwrap()["op"],
            st("star-map")
        );
        search(&["star".into()], Some("star-map"), 1).unwrap();
    });
}

#[test]
fn discovery_lists_overrides_once_in_the_dispatch_domain() {
    use formframe::discovery::{describe_domain, domain, index, template};

    let base = index().unwrap()["total_ops"].u().unwrap();
    let mut reg = ExtensionRegistry::new();
    reg.register_op(MockAddinOp("shot"))
        .register_op(MockAddinOp("inspect"))
        .register_op(MockAddinOp("mock-pro-sim"))
        .register_op(MockOp {
            calls: Arc::new(AtomicUsize::new(0)),
        });
    with_test_registry(reg, || {
        let idx = index().unwrap();
        let templates = template(None, false).unwrap();
        let job = template(Some("mock-pro-sim"), true).unwrap();
        assert!(job["starfield"].obj().is_ok());
        formframe::validate::request(&job).unwrap();
        let mut listed = 0;
        for d in idx["domains"].items().unwrap() {
            let id = d["id"].s().unwrap();
            let names = d["ops"].items().unwrap();
            listed += names.len();
            let card = domain(id).unwrap();
            let schema = describe_domain(id, false).unwrap();
            assert_eq!(templates["ops_by_domain"][id], d["ops"]);
            assert_eq!(
                arr(card["ops"]
                    .items()
                    .unwrap()
                    .iter()
                    .map(|row| row["op"].clone())),
                d["ops"]
            );
            assert_eq!(
                arr(schema["oneOf"]
                    .items()
                    .unwrap()
                    .iter()
                    .map(|row| st(row["$ref"]
                        .s()
                        .unwrap()
                        .strip_prefix("#/$defs/op_")
                        .unwrap()))),
                d["ops"]
            );
            for op in ["shot", "inspect", "mock-pro-sim"] {
                assert_eq!(
                    names.iter().filter(|name| name.s().unwrap() == op).count(),
                    usize::from(id == "lookdev"),
                    "{op} in {id}"
                );
            }
        }
        assert_eq!(listed, base + 1);
        assert_eq!(idx["total_ops"].u().unwrap(), listed);
    });
}

#[test]
fn templates_and_results_follow_the_first_override() {
    use formframe::discovery::{describe_op, describe_op_brief, template};

    struct ShotWithoutResult;
    impl CustomOpHandler for ShotWithoutResult {
        fn spec(&self) -> CustomOpSpec {
            CustomOpSpec {
                result_schema: None,
                ..MockAddinOp("shot").spec()
            }
        }
        fn execute(&self, _: &formframe::J) -> R<formframe::J> {
            unreachable!()
        }
    }

    let mut reg = ExtensionRegistry::new();
    reg.register_op(ShotWithoutResult)
        .register_op(MockAddinOp("shot"))
        .register_op(MockAddinOp("inspect"));
    with_test_registry(reg, || {
        for op in ["shot", "inspect"] {
            for minimal in [true, false] {
                let job = template(Some(op), minimal).unwrap();
                assert_eq!(job["op"], st(op));
                formframe::validate::request_template(&job).unwrap();
            }
        }
        let full = describe_op("shot", None, true).unwrap();
        let brief = describe_op_brief("shot", None, true).unwrap();
        assert!(!full.obj().unwrap().contains_key("result_schema"));
        assert!(!brief.obj().unwrap().contains_key("result"));
        let domain = formframe::discovery::domain("lookdev").unwrap();
        let ops = domain["ops"].items().unwrap();
        let shot = ops.iter().find(|row| row["op"] == st("shot")).unwrap();
        assert!(!shot["has_result_schema"].flag().unwrap());
        let inspect = describe_op("inspect", None, true).unwrap();
        assert_eq!(inspect["result_schema"], obj([("type", st("object"))]));
    });
}

struct MockAddinField(&'static str);
impl PhysicsStepHook for MockAddinField {
    fn name(&self) -> &str {
        self.0
    }
    fn shot_field(&self) -> Option<&str> {
        Some(self.0)
    }
    fn validate(&self, job: &formframe::J) -> R<()> {
        if job[self.0]["starfield"]["seed"] == num(13) {
            return formframe::fail(&format!("{}: seed 13 is reserved", self.0));
        }
        Ok(())
    }
}

#[test]
fn alias_search_lists_only_registered_addin_paths() {
    let search = |op| formframe::discovery::search(&["fsi_2way".into()], op, 10).unwrap();
    let mut reg = ExtensionRegistry::new();
    reg.register_op(MockAddinOp("terra-fsi"));
    with_test_registry(reg, || {
        let found = search(None);
        let ops = found["ops"].items().unwrap();
        assert_eq!(ops.len(), 1);
        assert_eq!(ops[0]["op"], st("terra-fsi"));
        assert_eq!(found["fields"], arr([]));
    });
    let mut reg = ExtensionRegistry::new();
    reg.register_physics(MockAddinField("terra_fsi"));
    with_test_registry(reg, || {
        assert_eq!(search(None)["ops"], arr([]));
        for op in ["shot", "score"] {
            let found = search(Some(op));
            let fields = found["fields"].items().unwrap();
            assert_eq!(fields.len(), 1);
            assert_eq!(fields[0]["ops"], arr([st(op)]));
            assert_eq!(fields[0]["path"], st("terra_fsi"));
        }
    });
}

#[test]
fn community_controls_report_unregistered_addins() {
    let world = formframe::discovery::search(&["world".into()], Some("rig"), 10).unwrap();
    assert!(
        world["fields"]
            .items()
            .unwrap()
            .iter()
            .any(|f| f["path"] == st("landmark_space"))
    );
    let result = formframe::discovery::search(&["terra_fsi".into()], None, 10).unwrap();
    assert_eq!(result["fields"], arr([]));
    assert_eq!(result["ops"], arr([]));
    assert!(result["more"].s().unwrap().contains("one-way"));
    let (ok, out, err) = run_cli_raw(&["tool", "controls", "--json"], None);
    assert!(ok, "{out}{err}");
    let controls = parse(out.as_bytes()).unwrap();
    for addon in formframe::ext::ADDINS {
        let info = &controls["addins"][addon.id];
        assert!(!info["registered"].flag().unwrap());
        assert_eq!(info["error"], st("PRO_LICENSE_REQUIRED"));
    }
}

#[test]
fn extension_shot_fields_join_describe_template_and_validation() {
    use formframe::discovery::{describe_op, describe_op_brief};
    let paths = |p: &[&str]| -> Vec<String> { p.iter().map(|s| s.to_string()).collect() };
    let t_fields = paths(&["material_overrides.match", "cosmos.starfield"]);
    // community build: the paid field names its license instead of being an unknown field
    let e = describe_op_brief("shot", Some(&t_fields), false).unwrap_err();
    assert_offer(&e.to_string(), "cosmos");

    let mut reg = ExtensionRegistry::new();
    reg.register_op(MockAddinOp("cosmos"))
        .register_op(MockAddinOp("terra-fsi"))
        .register_physics(MockAddinField("cosmos"))
        .register_physics(MockAddinField("terra_fsi"))
        .register_physics(MockAddinField("mock_tide"));
    with_test_registry(reg, || {
        let invalid = parse(
            br#"{"op":"shot","model":"a.glb","frame":0,"output":"f.png","slow_motion":true}"#,
        )
        .unwrap();
        let err = formframe::validate::request(&invalid).unwrap_err();
        let hint = err.downcast_ref::<formframe::HintError>().unwrap();
        assert_eq!(hint.did_you_mean.as_deref(), Some("time_scale_keys"));
        assert!(hint.error.contains("did you mean 'time_scale_keys'"));
        assert!(hint.hint.contains(r#""t":0"#));
        // shot takes cosmos: --fields expands it next to a core field, in the summary and --full
        let brief = describe_op_brief("shot", Some(&t_fields), false).unwrap();
        let star = &brief["fields"]["cosmos.starfield"]["fields"];
        assert!(
            star["seed"].s().unwrap().starts_with("int"),
            "{}",
            brief.dump()
        );
        assert!(
            star["tint"].s().unwrap().starts_with("array<number>[3]"),
            "{}",
            brief.dump()
        );
        assert!(brief["fields"]["material_overrides.match"] != formframe::J::Null);
        // a field declared in an allOf part expands like any other
        let halo =
            describe_op_brief("shot", Some(&paths(&["cosmos.starfield.halo"])), false).unwrap();
        let halo = halo["fields"]["cosmos.starfield.halo"]
            .s()
            .unwrap()
            .to_owned();
        assert!(halo.starts_with("number"), "{halo}");
        // --full --fields keys each path's own subtree by the path
        let whole = describe_op("shot", Some(&paths(&["cosmos"])), false).unwrap();
        let cosmos = &whole["schema"]["properties"]["cosmos"];
        assert_eq!(
            cosmos["properties"]["op"],
            formframe::J::Null,
            "the field is the op object without op"
        );
        assert_eq!(cosmos["properties"]["dry_run"], formframe::J::Null);
        assert_eq!(
            cosmos["required"],
            formframe::J::Null,
            "a standalone job's required keys"
        );
        assert!(
            cosmos["description"]
                .s()
                .unwrap()
                .contains("formframe tool describe --op cosmos")
        );
        // the op's own defs come along under a name of their own
        let full = describe_op("shot", Some(&t_fields), false).unwrap();
        let starfield = &full["schema"]["properties"]["cosmos.starfield"];
        let tint = &starfield["properties"]["tint"]["$ref"];
        assert_eq!(tint.s().unwrap(), "#/$defs/cosmos.rgb");
        assert!(full["$defs"]["cosmos.rgb"].obj().is_ok());
        // the add-in catalog maps a field to its op: terra_fsi takes the terra-fsi object
        let t = describe_op_brief("shot", Some(&paths(&["terra_fsi.starfield"])), false).unwrap();
        assert!(t["fields"]["terra_fsi.starfield"]["fields"]["seed"] != formframe::J::Null);
        // score takes physics fields too; inspect takes none and points at the op
        describe_op_brief("score", Some(&paths(&["cosmos.starfield"])), false).unwrap();
        let e = describe_op_brief("inspect", Some(&paths(&["cosmos"])), false).unwrap_err();
        assert!(
            e.to_string()
                .contains("formframe tool describe --op cosmos"),
            "{e}"
        );
        let e = describe_op_brief("shot", Some(&paths(&["starfield"])), false).unwrap_err();
        assert!(e.to_string().contains("'cosmos.starfield'"), "{e}");
        // every bad path is named in the one error
        let e = describe_op(
            "shot",
            Some(&paths(&["cosmos.starfeld", "nope_field"])),
            false,
        )
        .unwrap_err()
        .to_string();
        assert!(
            e.contains("'cosmos.starfield'") && e.contains("'nope_field'"),
            "{e}"
        );
        // a field no op describes is free-form
        let tide = describe_op_brief("shot", Some(&paths(&["mock_tide"])), false).unwrap();
        let tide = tide["fields"]["mock_tide"]["description"]
            .s()
            .unwrap()
            .to_owned();
        assert!(tide.starts_with("free-form"), "{tide}");

        // validation reads the same schema: the field's contents are checked like the op's
        let shot = |cosmos: &str| {
            parse(
                format!(r#"{{"op":"shot","model":"a.glb","frame":0,"output":"a.png","cosmos":{cosmos}}}"#)
                    .as_bytes(),
            )
            .unwrap()
        };
        formframe::validate::request(&shot(r#"{"starfield":{"seed":3}}"#)).unwrap();
        formframe::validate::request(&shot("{}")).unwrap();
        let e = formframe::validate::request(&shot(r#"{"starfield":{"seed":"x"}}"#)).unwrap_err();
        assert!(e.to_string().contains("shot.cosmos.starfield.seed"), "{e}");
        // the op's own defs resolve in validation too, and the hook checks the field at submit
        let e = formframe::validate::request(&shot(r#"{"starfield":{"tint":[1,2]}}"#)).unwrap_err();
        assert!(e.to_string().contains("shot.cosmos.starfield.tint"), "{e}");
        let e = formframe::validate::request(&shot(r#"{"starfield":{"halo":"x"}}"#)).unwrap_err();
        assert!(e.to_string().contains("shot.cosmos.starfield.halo"), "{e}");
        let e = formframe::validate::request(&shot(r#"{"starfield":{"seed":13}}"#)).unwrap_err();
        assert!(e.to_string().contains("cosmos: seed 13 is reserved"), "{e}");
        let op_job = parse(br#"{"op":"cosmos","starfield":{"tint":[1,2]}}"#).unwrap();
        let e = formframe::validate::request(&op_job).unwrap_err();
        assert!(e.to_string().contains("cosmos.starfield.tint"), "{e}");
        // an extension op's dry run carries its own cost
        let dry = parse(br#"{"op":"cosmos","starfield":{"seed":1},"dry_run":true}"#).unwrap();
        let plan = formframe::server::Runtime::new(1, 1)
            .evaluate(&dry, false)
            .unwrap();
        assert_eq!(plan["cost"]["cosmos"]["stars"], num(5), "{}", plan.dump());
        let inspect = parse(br#"{"op":"inspect","model":"a.glb","cosmos":{}}"#).unwrap();
        let e = formframe::validate::request(&inspect).unwrap_err();
        assert!(e.to_string().contains("unknown field 'cosmos'"), "{e}");

        // tool template, tool domain and tool describe --json read it as well
        let tpl = formframe::discovery::template(Some("cosmos"), false).unwrap();
        formframe::validate::request_template(&tpl).unwrap();
        let card = formframe::discovery::domain("lookdev").unwrap();
        let shot_card = card["ops"]
            .items()
            .unwrap()
            .iter()
            .find(|o| o["op"] == st("shot"))
            .unwrap();
        assert!(
            shot_card["key_fields"]
                .items()
                .unwrap()
                .contains(&st("cosmos"))
        );
        let all = parse(formframe::discovery::full_schema_json().as_bytes()).unwrap();
        assert!(
            all["$defs"]["op_shot"]["properties"]["cosmos"]
                .obj()
                .is_ok()
        );
        let gaps = formframe::discovery::schema_gaps(&all, |k| k.starts_with("op_"));
        assert!(gaps.is_empty(), "{gaps:?}");
    });
}

struct MockScene {
    validated: Arc<AtomicUsize>,
    synthesized: Arc<AtomicUsize>,
}
impl SceneSynthesisHook for MockScene {
    fn name(&self) -> &str {
        "mock_world"
    }
    fn shot_field(&self) -> &str {
        "mock_world"
    }
    fn validate(&self, job: &formframe::J) -> R<()> {
        self.validated.fetch_add(1, Ordering::Relaxed);
        job["mock_world"]["width"].u()?;
        Ok(())
    }
    fn synthesize(&self, job: &mut formframe::J) -> R<()> {
        self.synthesized.fetch_add(1, Ordering::Relaxed);
        job["width"] = job["mock_world"]["width"].clone();
        Ok(())
    }
}

#[test]
fn scene_synthesis_hook_expands_shot_before_frame_evaluation() {
    let validated = Arc::new(AtomicUsize::new(0));
    let synthesized = Arc::new(AtomicUsize::new(0));
    let tmp = make_temp_dir("scene_hook");
    let glb = tmp.join("rig.glb");
    write_minimal_rig_glb(&glb);
    let job = |field: &str, png: &Path| {
        parse(
            format!(
                r#"{{"op":"shot","model":"{}","clip":"idle","frame":0,"width":64,"height":40,"renderer":"cpu"{field},"output":"{}"}}"#,
                glb.to_string_lossy().replace('\\', "/"),
                png.to_string_lossy().replace('\\', "/"),
            )
            .as_bytes(),
        )
        .unwrap()
    };
    let size = |png: &Path| {
        let img = formframe::img_decode::decode_image_rgba(&std::fs::read(png).unwrap(), 4096)
            .unwrap()
            .unwrap();
        (img.w, img.h)
    };
    let world_png = tmp.join("world.png");
    let world_job = job(r#","mock_world":{"width":48}"#, &world_png);
    // without the hook the field is unknown to the core schema
    assert!(formframe::validate::request(&world_job).is_err());

    let mut reg = ExtensionRegistry::new();
    reg.register_scene(MockScene {
        validated: validated.clone(),
        synthesized: synthesized.clone(),
    });
    with_test_registry(reg, || {
        formframe::validate::request(&world_job).unwrap();
        assert_eq!(validated.load(Ordering::Relaxed), 1);
        let bad = job(r#","mock_world":{}"#, &tmp.join("bad.png"));
        assert!(formframe::validate::request(&bad).is_err());

        formframe::shot::execute(&world_job, |p| Ok(Arc::new(Model::load(p)?))).unwrap();
        assert_eq!(synthesized.load(Ordering::Relaxed), 1);
        assert_eq!(size(&world_png), (48, 40));

        let plain_png = tmp.join("plain.png");
        formframe::shot::execute(&job("", &plain_png), |p| Ok(Arc::new(Model::load(p)?))).unwrap();
        assert_eq!(
            synthesized.load(Ordering::Relaxed),
            1,
            "hook must not run without its field"
        );
        assert_eq!(size(&plain_png), (64, 40));
    });
    let _ = std::fs::remove_dir_all(&tmp);
}

struct MockOp {
    calls: Arc<AtomicUsize>,
}
impl CustomOpHandler for MockOp {
    fn spec(&self) -> CustomOpSpec {
        CustomOpSpec {
            op: "mock-pro-sim",
            domain: "lookdev",
            summary: "Mock custom op verifying schema merge and dispatch.",
            schema: obj([
                ("type", st("object")),
                ("required", arr([st("op")])),
                (
                    "properties",
                    obj([
                        ("op", obj([("const", st("mock-pro-sim"))])),
                        ("steps", obj([("type", st("integer")), ("minimum", num(1))])),
                    ]),
                ),
                ("additionalProperties", formframe::J::Bool(false)),
            ]),
            result_schema: Some(obj([("type", st("object"))])),
            uses_render_slot: false,
            batch_product: None,
        }
    }
    fn presets(&self) -> Vec<PresetFamilySpec> {
        vec![PresetFamilySpec {
            id: "mock_biome",
            field: "mock-pro-sim.biome",
            summary: "Mock biome bundles.",
            presets: vec![PresetSpec {
                name: "mock_meadow".into(),
                description: "Grass and flowers.".into(),
                fields: obj([("grass", num(3))]),
            }],
        }]
    }
    fn execute(&self, job: &formframe::J) -> R<formframe::J> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        Ok(obj([
            ("status", st("ok")),
            ("steps", num(job["steps"].u().unwrap_or(1))),
        ]))
    }
}

struct MockPhysics(Arc<AtomicUsize>);
impl PhysicsStepHook for MockPhysics {
    fn name(&self) -> &str {
        "mock_fsi"
    }
    fn shot_field(&self) -> Option<&str> {
        Some("mock_fsi")
    }
    fn step(
        &self,
        _job: &formframe::J,
        sample: &PhysicsFrameSample,
        _actors: &[PhysicsActorState<'_>],
    ) -> R<PhysicsStepResult> {
        self.0.fetch_add(1, Ordering::Relaxed);
        Ok(PhysicsStepResult {
            telemetry: Some(obj([("seen", num(sample.frame))])),
            ..Default::default()
        })
    }
}

struct MockPreparedRender(Arc<AtomicBool>);
struct MockGpuState;
impl GpuRenderPassState for MockGpuState {
    fn stage(&self) -> RenderStage {
        RenderStage::PostVfx
    }
    fn draw(
        &self,
        _gl: &Gl,
        _view: &RenderViewUniforms,
        _frame_payload: Option<&dyn Any>,
        _empty_vao: GLuint,
    ) {
    }
    fn destroy(&self, _gl: &Gl) {}
}
impl PreparedRenderShot for MockPreparedRender {
    fn stage(&self) -> RenderStage {
        RenderStage::PostVfx
    }
    fn create_gpu_state(
        &self,
        _gl: &Gl,
        _fullscreen_vs: &str,
    ) -> Result<Box<dyn GpuRenderPassState>, String> {
        Ok(Box::new(MockGpuState))
    }
    fn prepare_frame(&self, _s: &FrameSample<'_>) -> Box<dyn Any + Send + Sync> {
        Box::new(())
    }
    fn render_cpu(&self, _s: &FrameSample<'_>, ctx: &mut CpuRenderContext<'_>) -> R<()> {
        self.0.store(true, Ordering::Relaxed);
        if let Some(px) = ctx.rgb_linear.first_mut() {
            px[0] = (px[0] + 0.05).min(1.0);
        }
        Ok(())
    }
    fn report(&self) -> Option<formframe::J> {
        Some(obj([
            ("mock_vol", obj([("layers", num(2))])),
            ("frames", num(999)),
            ("warnings", arr([st("mock_vol: thin volume")])),
        ]))
    }
}

struct MockRender(Arc<AtomicBool>);
impl RenderPassHook for MockRender {
    fn name(&self) -> &str {
        "mock_vol"
    }
    fn shot_field(&self) -> &str {
        "mock_vol"
    }
    fn prepare_shot(&self, job: &formframe::J) -> R<Option<Box<dyn PreparedRenderShot>>> {
        if job["mock_vol"] != formframe::J::Null {
            Ok(Some(Box::new(MockPreparedRender(self.0.clone()))))
        } else {
            Ok(None)
        }
    }
    fn cost(&self, _job: &formframe::J) -> R<Option<formframe::J>> {
        Ok(Some(obj([("samples", num(64))])))
    }
    fn validate(&self, job: &formframe::J) -> R<()> {
        if job["mock_vol"]["layers"] == num(0) {
            return formframe::fail("mock_vol: layers must be positive");
        }
        Ok(())
    }
}

struct MockGate;
impl GateScoreHook for MockGate {
    fn name(&self) -> &str {
        "mock_fsi_gate"
    }
    fn evaluate(
        &self,
        _m: &Model,
        _job: &formframe::J,
        _fps: f64,
        _frames: usize,
    ) -> R<Vec<GateScoreEvent>> {
        Ok(vec![GateScoreEvent {
            name: "mock_fsi".into(),
            issue: Some(GateIssue::target(
                "fsi_instability",
                "cloth_patch",
                80.0,
                4.2,
                3,
                vec![3, 4],
                Some([0.0, 1.0, 0.0]),
            )),
            summary: Some(obj([
                ("name", st("mock_fsi")),
                ("peak_cm", formframe::J::Num(4.2)),
            ])),
        }])
    }
}

#[test]
fn extension_registry_hooks_and_schema_merge() {
    let op_calls = Arc::new(AtomicUsize::new(0));
    let phys_calls = Arc::new(AtomicUsize::new(0));
    let render_called = Arc::new(AtomicBool::new(false));

    let mut reg = ExtensionRegistry::new();
    reg.register_op(MockOp {
        calls: op_calls.clone(),
    })
    .register_physics(MockPhysics(phys_calls.clone()))
    .register_render(MockRender(render_called.clone()))
    .register_gate(MockGate);

    let tmp = make_temp_dir("ext_hooks");
    let glb = tmp.join("rig.glb");
    write_minimal_rig_glb(&glb);
    let png = tmp.join("mock_shot.png");

    let base_ops = formframe::discovery::index().unwrap()["total_ops"]
        .u()
        .unwrap();
    with_test_registry(reg, || {
        let idx = formframe::discovery::index().unwrap();
        assert_eq!(idx["total_ops"].u().unwrap(), base_ops + 1);
        let desc = formframe::discovery::describe_op("mock-pro-sim", None, true).unwrap();
        assert_eq!(desc["op"].s().unwrap(), "mock-pro-sim");
        let full = parse(formframe::discovery::full_schema_json().as_bytes()).unwrap();
        assert!(full["$defs"]["op_mock-pro-sim"].obj().is_ok());

        let custom_job = parse(br#"{"op":"mock-pro-sim","steps":7}"#).unwrap();
        formframe::validate::request(&custom_job).unwrap();
        let rt = formframe::server::Runtime::new(2, 1);
        let res = rt.evaluate(&custom_job, false).unwrap();
        assert_eq!(res["steps"].u().unwrap(), 7);
        assert_eq!(op_calls.load(Ordering::Relaxed), 1);

        let shot_job = parse(
            format!(
                r#"{{"op":"shot","model":"{}","clip":"idle","frame":0,"width":64,"height":64,"quality":"high","renderer":"cpu","mock_fsi":{{}},"mock_vol":{{}},"output":"{}"}}"#,
                glb.to_string_lossy().replace('\\', "/"),
                png.to_string_lossy().replace('\\', "/"),
            )
            .as_bytes(),
        )
        .unwrap();
        formframe::validate::request(&shot_job).unwrap();
        let mut bad_vol = shot_job.clone();
        bad_vol["mock_vol"] = obj([("layers", num(0))]);
        let e = formframe::validate::request(&bad_vol).unwrap_err();
        assert!(
            e.to_string().contains("mock_vol: layers must be positive"),
            "{e}"
        );
        let mut dry = shot_job.clone();
        dry["dry_run"] = formframe::J::Bool(true);
        let plan = rt.evaluate(&dry, false).unwrap();
        assert_eq!(plan["cost"]["mock_vol"]["samples"].u().unwrap(), 64);
        assert!(!png.exists(), "a dry run renders nothing");

        let result =
            formframe::shot::execute(&shot_job, |p| Ok(Arc::new(Model::load(p)?))).unwrap();
        assert!(phys_calls.load(Ordering::Relaxed) >= 1);
        assert!(render_called.load(Ordering::Relaxed));
        assert!(png.is_file());
        // the pass report joins the result; it cannot rewrite a core value
        assert_eq!(result["mock_vol"]["layers"].u().unwrap(), 2);
        assert_eq!(result["frames"].u().unwrap(), 1);
        let warnings: Vec<&str> = result["warnings"]
            .items()
            .unwrap()
            .iter()
            .map(|w| w.s().unwrap())
            .collect();
        assert!(warnings.contains(&"mock_vol: thin volume"), "{warnings:?}");
        assert!(
            warnings
                .iter()
                .any(|w| w.contains("'frames'") && w.contains("dropped")),
            "{warnings:?}"
        );
        // physics telemetry is no longer thrown away: one entry per shot frame
        let telemetry = result["telemetry"]["mock_fsi"].items().unwrap();
        assert_eq!(telemetry.len(), 1);
        assert_eq!(telemetry[0]["frame"].u().unwrap(), 0);
        assert_eq!(telemetry[0]["data"]["seen"].u().unwrap(), 0);

        // an extension preset family joins `tool preset`
        let all = formframe::discovery::preset(&[]).unwrap();
        assert!(
            all["families"]
                .items()
                .unwrap()
                .iter()
                .any(|f| f["family"].s().ok() == Some("mock_biome"))
        );
        let shown = formframe::discovery::preset(&["mock_biome", "mock_meadow"]).unwrap();
        assert_eq!(shown["fields"]["grass"].u().unwrap(), 3);
        assert_eq!(shown["field"].s().unwrap(), "mock-pro-sim.biome");
        let by_name = formframe::discovery::preset(&["mock_meadow"]).unwrap();
        assert_eq!(by_name["family"].s().unwrap(), "mock_biome");

        let m = Model::load(&glb).unwrap();
        let gate_job = parse(
            format!(
                r#"{{"op":"score","model":"{}","clip":"idle","output_mode":"gate"}}"#,
                glb.to_string_lossy().replace('\\', "/")
            )
            .as_bytes(),
        )
        .unwrap();
        let gate = formframe::quality::score(&m, &gate_job).unwrap();
        assert_eq!(gate["status"].s().unwrap(), "FAIL");
        assert!(
            gate["failures"]
                .items()
                .unwrap()
                .iter()
                .any(|f| f["metric"].s().ok() == Some("fsi_instability"))
        );
    });
    let _ = std::fs::remove_dir_all(&tmp);
}

/// One recorded `FrameSample`: frame, sim time, eye and `(label, place)` per actor.
type Seen = (usize, f64, formframe::V, Vec<(String, formframe::M)>);

struct CtxPass(Arc<Mutex<Vec<Seen>>>);
impl PreparedRenderShot for CtxPass {
    fn stage(&self) -> RenderStage {
        RenderStage::PreOpaque
    }
    fn create_gpu_state(
        &self,
        _gl: &Gl,
        _fullscreen_vs: &str,
    ) -> Result<Box<dyn GpuRenderPassState>, String> {
        Ok(Box::new(MockGpuState))
    }
    fn prepare_frame(&self, _s: &FrameSample<'_>) -> Box<dyn Any + Send + Sync> {
        Box::new(())
    }
    fn render_cpu(&self, s: &FrameSample<'_>, _ctx: &mut CpuRenderContext<'_>) -> R<()> {
        let actors = s.actors.iter().map(|&(l, m)| (l.to_owned(), m)).collect();
        self.0
            .lock()
            .unwrap()
            .push((s.frame, s.time_s, s.eye, actors));
        Ok(())
    }
}

struct CtxHook(Arc<Mutex<Vec<Seen>>>);
impl RenderPassHook for CtxHook {
    fn name(&self) -> &str {
        "mock_ctx"
    }
    fn shot_field(&self) -> &str {
        "mock_ctx"
    }
    fn prepare_shot(&self, job: &formframe::J) -> R<Option<Box<dyn PreparedRenderShot>>> {
        Ok((job["mock_ctx"] != formframe::J::Null)
            .then(|| Box::new(CtxPass(self.0.clone())) as Box<dyn PreparedRenderShot>))
    }
}

#[test]
fn contact_impulses_move_skinned_vertices_and_the_exported_actor() {
    struct Anchors;
    impl PhysicsStepHook for Anchors {
        fn name(&self) -> &str {
            "anchors"
        }
        fn anchors_only(&self) -> bool {
            true
        }
        fn step(
            &self,
            _: &formframe::J,
            _: &PhysicsFrameSample,
            _: &[PhysicsActorState<'_>],
        ) -> R<PhysicsStepResult> {
            panic!("anchor providers must skip the skinning pass")
        }
    }
    struct Contact;
    impl PhysicsStepHook for Contact {
        fn name(&self) -> &str {
            "contact"
        }
        fn mass_kg(&self, _: usize) -> f64 {
            2.
        }
        fn step(
            &self,
            _: &formframe::J,
            sample: &PhysicsFrameSample,
            actors: &[PhysicsActorState<'_>],
        ) -> R<PhysicsStepResult> {
            let actor = &actors[0];
            assert!(!actor.world_verts.is_empty());
            assert_eq!(actor.rest_verts.len(), actor.world_verts.len());
            let dx = actor.world_verts[0].0 - actor.rest_verts[0].0;
            assert!((dx - actor.root_transform.1.0).abs() < 1e-7);
            Ok(PhysicsStepResult {
                actor_impulses: if sample.frame == 0 {
                    vec![(0, formframe::V(4., 0., 0.))]
                } else {
                    Vec::new()
                },
                ..Default::default()
            })
        }
    }
    let tmp = make_temp_dir("coupled_impulse");
    let glb = tmp.join("rig.glb");
    let track = tmp.join("motion.json");
    write_minimal_rig_glb(&glb);
    let mut reg = ExtensionRegistry::new();
    reg.register_physics(Anchors);
    reg.register_physics(Contact);
    let mut job = parse(br#"{"op":"shot","dry_run":true,"format":"png_seq","width":32,"height":32,"start_frame":0,"end_frame":12,"fps":24,"time_scale_keys":[{"t":0,"scale":0.5}],"camera":{"pos":[0,1,8],"target":[0,1,0]},"actors":[{"label":"piece"}]}"#).unwrap();
    let path = |p: &Path| st(&p.to_string_lossy().replace('\\', "/"));
    job["output"] = path(&tmp.join("frames"));
    job["trajectory_out"] = path(&track);
    if let formframe::J::Arr(actors) = &mut job["actors"] {
        actors[0]["model"] = path(&glb);
    }
    with_test_registry(reg, || {
        formframe::shot::execute(&job, |p| Ok(Arc::new(Model::load(p)?))).unwrap();
    });
    let output = parse(&std::fs::read(track).unwrap()).unwrap();
    let last = output["frames"].items().unwrap().last().unwrap();
    let pos = last["actors"]["piece"]["pos"].numbers::<3>().unwrap();
    assert!((pos[0] - 0.5).abs() < 1e-7, "{pos:?}");
}

#[test]
fn render_passes_see_sim_time_and_actor_places_of_the_flight_track() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut reg = ExtensionRegistry::new();
    reg.register_render(CtxHook(seen.clone()));
    let tmp = make_temp_dir("frame_ctx");
    let glb = tmp.join("rig.glb");
    write_minimal_rig_glb(&glb);
    let flight = r#"{"duration_s":1,"dt_s":0.01,"dry_mass_kg":1000,"fuel_mass_kg":200,"thrust_n":30000,"isp_s":300,"gravity":[0,-9.81,0],"velocity":[3,0,0]}"#;
    let (fps, last) = (24.0, 6usize);
    let job = parse(
        format!(
            r#"{{"op":"shot","width":32,"height":32,"fps":{fps},"start_frame":0,"end_frame":{last},
            "renderer":"cpu","exposure":1,"format":"png_seq","output":"{}",
            "camera":{{"pos":[0,2,14],"target":[0,1,0]}},"time_scale_keys":[{{"t":0,"scale":0.5}}],
            "actors":[{{"model":"{}","label":"ship","flight_6dof":{flight}}}],"mock_ctx":{{}}}}"#,
            tmp.join("frames").to_string_lossy().replace('\\', "/"),
            glb.to_string_lossy().replace('\\', "/"),
        )
        .as_bytes(),
    )
    .unwrap();
    with_test_registry(reg, || {
        formframe::validate::request(&job).unwrap();
        formframe::shot::execute(&job, |p| Ok(Arc::new(Model::load(p)?))).unwrap();
    });
    let (track, _, _) = formframe::ext::flight_anchor(&parse(flight.as_bytes()).unwrap()).unwrap();
    let mut seen = seen.lock().unwrap().clone();
    seen.sort_by_key(|s| s.0);
    assert_eq!(
        seen.iter().map(|s| s.0).collect::<Vec<_>>(),
        (0..=last).collect::<Vec<_>>()
    );
    let close = |a: formframe::V, b: formframe::V| (a - b).len() < 1e-9;
    for (frame, time_s, eye, actors) in &seen {
        // sim time runs on the shot clock: half speed here
        assert!(
            (time_s - 0.5 * *frame as f64 / fps).abs() < 1e-12,
            "{frame}: {time_s}"
        );
        assert!(close(*eye, formframe::V(0., 2., 14.)), "{frame}: {eye:?}");
        let [(label, place)] = &actors[..] else {
            panic!("one actor expected: {actors:?}")
        };
        assert_eq!(label, "ship");
        // no offset / rot_deg / scale: the actor's world transform is the flight track itself
        let want = track(*time_s);
        assert!(close(place.1, want.1), "{frame}: {place:?} vs {want:?}");
        for c in 0..3 {
            assert!(
                close(place.0[c], want.0[c]),
                "{frame}: {place:?} vs {want:?}"
            );
        }
    }
    assert!(
        !close(seen[0].3[0].1.1, seen[last].3[0].1.1),
        "the flight should move the actor"
    );
    let _ = std::fs::remove_dir_all(&tmp);
}
