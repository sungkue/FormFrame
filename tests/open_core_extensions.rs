use formframe::{
    R, arr,
    ext::{
        CpuRenderContext, CustomOpHandler, CustomOpSpec, ExtensionRegistry, GateScoreEvent,
        GateScoreHook, GpuRenderPassState, PRO_LICENSE_REQUIRED_MSG, PhysicsActorState,
        PhysicsFrameSample, PhysicsStepHook, PhysicsStepResult, PreparedRenderShot, RenderPassHook,
        RenderStage, RenderViewUniforms, SceneSynthesisHook, with_test_registry,
    },
    gate::GateIssue,
    gpu::gl::{GLuint, Gl},
    json::parse,
    model::Model,
    num, obj, st,
};
use std::{
    any::Any,
    io::Write,
    path::Path,
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_formframe")
}

fn run_cli_raw(args: &[&str], stdin_json: Option<&str>) -> (bool, String, String) {
    let mut cmd = Command::new(bin());
    cmd.args(args);
    if stdin_json.is_some() {
        cmd.stdin(Stdio::piped());
    }
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().unwrap();
    if let Some(body) = stdin_json {
        child.stdin.take().unwrap().write_all(body.as_bytes()).unwrap();
    }
    let out = child.wait_with_output().unwrap();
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
    let push_f32 = |buf: &mut Vec<u8>, data: &[f32]| -> (usize, usize) {
        let off = buf.len();
        for v in data {
            buf.extend_from_slice(&v.to_le_bytes());
        }
        (off, buf.len() - off)
    };
    let push_u16 = |buf: &mut Vec<u8>, data: &[u16]| -> (usize, usize) {
        let off = buf.len();
        for v in data {
            buf.extend_from_slice(&v.to_le_bytes());
        }
        while buf.len() % 4 != 0 {
            buf.push(0);
        }
        (off, buf.len() - off)
    };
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
    let mut jb = doc.into_bytes();
    while jb.len() % 4 != 0 {
        jb.push(b' ');
    }
    while bin_buf.len() % 4 != 0 {
        bin_buf.push(0);
    }
    let total = 12 + 8 + jb.len() + 8 + bin_buf.len();
    let mut glb = Vec::with_capacity(total);
    glb.extend_from_slice(&0x46546C67u32.to_le_bytes());
    glb.extend_from_slice(&2u32.to_le_bytes());
    glb.extend_from_slice(&(total as u32).to_le_bytes());
    glb.extend_from_slice(&(jb.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x4E4F534Au32.to_le_bytes());
    glb.extend_from_slice(&jb);
    glb.extend_from_slice(&(bin_buf.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x004E4942u32.to_le_bytes());
    glb.extend_from_slice(&bin_buf);
    std::fs::write(path, glb).unwrap();
}

#[test]
fn community_binary_rejects_pro_ops_and_fields_cleanly() {
    assert_eq!(
        PRO_LICENSE_REQUIRED_MSG,
        "PRO_LICENSE_REQUIRED: This simulation feature requires FormFrame Pro."
    );
    for op in ["cosmos", "terra_fsi", "terra-fsi", "fsi_2way", "fsi-2way"] {
        let job = format!(r#"{{"op":"{op}"}}"#);
        let (ok, stdout, stderr) = run_cli_raw(&["submit", "--standalone", "--json", "-"], Some(&job));
        assert!(!ok, "community binary should reject pro op {op}");
        let msg = format!("{stdout}{stderr}");
        assert!(
            msg.contains(PRO_LICENSE_REQUIRED_MSG),
            "expected PRO_LICENSE_REQUIRED for {op}, got: {msg}"
        );
    }

    for open_op in ["world", "pro-world", "pro_world", "crowd_nav"] {
        let job = format!(r#"{{"op":"{open_op}"}}"#);
        let (ok, stdout, stderr) = run_cli_raw(&["submit", "--standalone", "--json", "-"], Some(&job));
        assert!(!ok, "unregistered op {open_op} should fail schema validation");
        let msg = format!("{stdout}{stderr}");
        assert!(
            !msg.contains(PRO_LICENSE_REQUIRED_MSG),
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
    assert!(
        format!("{stdout}{stderr}").contains(PRO_LICENSE_REQUIRED_MSG),
        "shot.cosmos should return PRO_LICENSE_REQUIRED in Community build"
    );

    let world_shot = format!(
        r#"{{"op":"shot","model":"{}","world":{{"preset":"meadow"}},"output":"{}"}}"#,
        glb.to_string_lossy().replace('\\', "/"),
        tmp.join("world.png").to_string_lossy().replace('\\', "/"),
    );
    let (ok, stdout, stderr) =
        run_cli_raw(&["submit", "--standalone", "--json", "-"], Some(&world_shot));
    assert!(!ok);
    assert!(
        !format!("{stdout}{stderr}").contains(PRO_LICENSE_REQUIRED_MSG),
        "shot.world should not return PRO_LICENSE_REQUIRED in Community build: {stdout}{stderr}"
    );
    assert!(!tmp.join("world.png").exists());

    for op in ["cosmos", "terra-fsi"] {
        let (ok_desc, out_d, err_d) =
            run_cli_raw(&["tool", "describe", "--op", op, "--json"], None);
        assert!(!ok_desc);
        assert!(format!("{out_d}{err_d}").contains(PRO_LICENSE_REQUIRED_MSG));
    }

    let (ok_world_desc, out_wd, err_wd) =
        run_cli_raw(&["tool", "describe", "--op", "world", "--json"], None);
    assert!(!ok_world_desc);
    assert!(!format!("{out_wd}{err_wd}").contains(PRO_LICENSE_REQUIRED_MSG));
    let _ = std::fs::remove_dir_all(&tmp);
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
        assert_eq!(synthesized.load(Ordering::Relaxed), 1, "hook must not run without its field");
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
        _sample: &PhysicsFrameSample,
        _actors: &[PhysicsActorState<'_>],
    ) -> R<PhysicsStepResult> {
        self.0.fetch_add(1, Ordering::Relaxed);
        Ok(PhysicsStepResult::default())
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
    fn create_gpu_state(&self, _gl: &Gl, _fullscreen_vs: &str) -> Result<Box<dyn GpuRenderPassState>, String> {
        Ok(Box::new(MockGpuState))
    }
    fn prepare_frame(&self, _frame: usize, _eye: formframe::V) -> Box<dyn Any + Send + Sync> {
        Box::new(())
    }
    fn render_cpu(&self, _frame: usize, ctx: &mut CpuRenderContext<'_>) -> R<()> {
        self.0.store(true, Ordering::Relaxed);
        if let Some(px) = ctx.rgb_linear.first_mut() {
            px[0] = (px[0] + 0.05).min(1.0);
        }
        Ok(())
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
}

struct MockGate;
impl GateScoreHook for MockGate {
    fn name(&self) -> &str {
        "mock_fsi_gate"
    }
    fn evaluate(&self, _m: &Model, _job: &formframe::J, _fps: f64, _frames: usize) -> R<Vec<GateScoreEvent>> {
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
            summary: Some(obj([("name", st("mock_fsi")), ("peak_cm", formframe::J::Num(4.2))])),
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

    let base_ops = formframe::discovery::index().unwrap()["total_ops"].u().unwrap();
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
        formframe::shot::execute(&shot_job, |p| Ok(Arc::new(Model::load(p)?))).unwrap();
        assert!(phys_calls.load(Ordering::Relaxed) >= 1);
        assert!(render_called.load(Ordering::Relaxed));
        assert!(png.is_file());

        let m = Model::load(&glb).unwrap();
        let gate_job =
            parse(format!(r#"{{"op":"score","model":"{}","clip":"idle","output_mode":"gate"}}"#, glb.to_string_lossy().replace('\\', "/")).as_bytes())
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
