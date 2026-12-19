#![allow(
    dead_code,
    clippy::manual_is_multiple_of,
    clippy::type_complexity,
    clippy::redundant_closure
)]
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_formframe")
}

struct TempDir(PathBuf);
impl TempDir {
    fn new(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!(
            "formframe_p3_{name}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&p).unwrap();
        Self(p)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run_json(job: &str) -> String {
    let mut child = Command::new(bin())
        .args(["submit", "--standalone", "--cpu-pct", "100", "--json", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(job.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(
        out.status.success(),
        "formframe failed:\nstdout: {stdout}\nstderr: {stderr}"
    );
    stdout
}

#[derive(Clone, Debug, PartialEq)]
enum Val {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Val>),
    Obj(BTreeMap<String, Val>),
}

impl Val {
    fn get(&self, k: &str) -> &Val {
        match self {
            Val::Obj(m) => m.get(k).unwrap_or(&Val::Null),
            _ => &Val::Null,
        }
    }
    fn as_f64(&self) -> f64 {
        match self {
            Val::Num(n) => *n,
            _ => panic!("expected number, got {self:?}"),
        }
    }
    fn as_str(&self) -> &str {
        match self {
            Val::Str(s) => s,
            _ => panic!("expected str, got {self:?}"),
        }
    }
    fn as_arr(&self) -> &[Val] {
        match self {
            Val::Arr(a) => a,
            _ => panic!("expected arr, got {self:?}"),
        }
    }
}

struct Parser<'a> {
    b: &'a [u8],
    i: usize,
}
impl<'a> Parser<'a> {
    fn ws(&mut self) {
        while self.i < self.b.len() && self.b[self.i].is_ascii_whitespace() {
            self.i += 1;
        }
    }
    fn str(&mut self) -> String {
        self.i += 1;
        let mut s = Vec::new();
        while self.i < self.b.len() {
            let c = self.b[self.i];
            self.i += 1;
            if c == b'"' {
                break;
            }
            if c == b'\\' {
                let esc = self.b[self.i];
                self.i += 1;
                match esc {
                    b'"' => s.push(b'"'),
                    b'\\' => s.push(b'\\'),
                    b'/' => s.push(b'/'),
                    b'n' => s.push(b'\n'),
                    b'r' => s.push(b'\r'),
                    b't' => s.push(b'\t'),
                    _ => s.push(esc),
                }
            } else {
                s.push(c);
            }
        }
        String::from_utf8(s).unwrap()
    }
    fn val(&mut self) -> Val {
        self.ws();
        match self.b[self.i] {
            b'{' => {
                self.i += 1;
                let mut m = BTreeMap::new();
                self.ws();
                if self.b[self.i] == b'}' {
                    self.i += 1;
                    return Val::Obj(m);
                }
                loop {
                    self.ws();
                    let k = self.str();
                    self.ws();
                    assert_eq!(self.b[self.i], b':');
                    self.i += 1;
                    let v = self.val();
                    m.insert(k, v);
                    self.ws();
                    if self.b[self.i] == b',' {
                        self.i += 1;
                    } else {
                        assert_eq!(self.b[self.i], b'}');
                        self.i += 1;
                        break;
                    }
                }
                Val::Obj(m)
            }
            b'[' => {
                self.i += 1;
                let mut a = Vec::new();
                self.ws();
                if self.b[self.i] == b']' {
                    self.i += 1;
                    return Val::Arr(a);
                }
                loop {
                    a.push(self.val());
                    self.ws();
                    if self.b[self.i] == b',' {
                        self.i += 1;
                    } else {
                        assert_eq!(self.b[self.i], b']');
                        self.i += 1;
                        break;
                    }
                }
                Val::Arr(a)
            }
            b'"' => Val::Str(self.str()),
            b't' => {
                self.i += 4;
                Val::Bool(true)
            }
            b'f' => {
                self.i += 5;
                Val::Bool(false)
            }
            b'n' => {
                self.i += 4;
                Val::Null
            }
            _ => {
                let start = self.i;
                while self.i < self.b.len()
                    && (self.b[self.i].is_ascii_digit()
                        || matches!(self.b[self.i], b'-' | b'+' | b'.' | b'e' | b'E'))
                {
                    self.i += 1;
                }
                Val::Num(
                    std::str::from_utf8(&self.b[start..self.i])
                        .unwrap()
                        .parse()
                        .unwrap(),
                )
            }
        }
    }
}

fn parse_result(s: &str) -> Val {
    let mut p = Parser {
        b: s.as_bytes(),
        i: 0,
    };
    let root = p.val();
    let res = root.get("result");
    if *res != Val::Null { res.clone() } else { root }
}

fn result_slice(s: &str) -> &str {
    if let Some(idx) = s.find(r#""result":"#) {
        let rest = &s[idx + 9..];
        let mut depth = 0i32;
        let mut in_str = false;
        let mut esc = false;
        for (i, ch) in rest.char_indices() {
            if in_str {
                if esc {
                    esc = false;
                } else if ch == '\\' {
                    esc = true;
                } else if ch == '"' {
                    in_str = false;
                }
                continue;
            }
            match ch {
                '"' => in_str = true,
                '{' | '[' => depth += 1,
                '}' | ']' => {
                    depth -= 1;
                    if depth == 0 {
                        return &rest[..=i];
                    }
                }
                _ => {}
            }
        }
    }
    s
}

fn esc_path(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "\\\\")
}

fn build_glb(doc_json: &str, bin_raw: &[u8]) -> Vec<u8> {
    let mut json_bytes = doc_json.as_bytes().to_vec();
    while json_bytes.len() % 4 != 0 {
        json_bytes.push(b' ');
    }
    let mut bin_bytes = bin_raw.to_vec();
    while bin_bytes.len() % 4 != 0 {
        bin_bytes.push(0);
    }
    let total_len = 12 + 8 + json_bytes.len() + 8 + bin_bytes.len();
    let mut out = Vec::with_capacity(total_len);
    out.extend_from_slice(&0x46546C67u32.to_le_bytes());
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total_len as u32).to_le_bytes());
    out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x4E4F534Au32.to_le_bytes());
    out.extend_from_slice(&json_bytes);
    out.extend_from_slice(&(bin_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x004E4942u32.to_le_bytes());
    out.extend_from_slice(&bin_bytes);
    out
}

fn push_pad4(buf: &mut Vec<u8>) -> usize {
    while buf.len() % 4 != 0 {
        buf.push(0);
    }
    buf.len()
}

fn push_f32(buf: &mut Vec<u8>, vals: &[f32]) -> (usize, usize) {
    let off = push_pad4(buf);
    for &v in vals {
        buf.extend_from_slice(&v.to_le_bytes());
    }
    (off, vals.len() * 4)
}

fn push_u16(buf: &mut Vec<u8>, vals: &[u16]) -> (usize, usize) {
    let off = push_pad4(buf);
    for &v in vals {
        buf.extend_from_slice(&v.to_le_bytes());
    }
    (off, vals.len() * 2)
}

fn mat4_trans(t: [f32; 3]) -> [f32; 16] {
    [
        1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., t[0], t[1], t[2], 1.,
    ]
}

/// Generates a closed watertight 8-vertex / 12-triangle box with shared corners and outward CCW winding.
fn closed_box_data(
    lo: [f32; 3],
    hi: [f32; 3],
) -> (Vec<f32>, Vec<f32>, Vec<u16>, [f32; 3], [f32; 3]) {
    let pos_arr = [
        [lo[0], lo[1], lo[2]],
        [hi[0], lo[1], lo[2]],
        [hi[0], hi[1], lo[2]],
        [lo[0], hi[1], lo[2]],
        [lo[0], lo[1], hi[2]],
        [hi[0], lo[1], hi[2]],
        [hi[0], hi[1], hi[2]],
        [lo[0], hi[1], hi[2]],
    ];
    let mut pos = Vec::with_capacity(24);
    let mut nrm = Vec::with_capacity(24);
    for p in pos_arr {
        pos.extend_from_slice(&p);
        let cx = p[0] - 0.5 * (lo[0] + hi[0]);
        let cy = p[1] - 0.5 * (lo[1] + hi[1]);
        let cz = p[2] - 0.5 * (lo[2] + hi[2]);
        let l = (cx * cx + cy * cy + cz * cz).sqrt().max(1e-6);
        nrm.extend_from_slice(&[cx / l, cy / l, cz / l]);
    }
    let idx = vec![
        0, 2, 1, 0, 3, 2, // -Z
        4, 5, 6, 4, 6, 7, // +Z
        0, 1, 5, 0, 5, 4, // -Y
        2, 3, 7, 2, 7, 6, // +Y
        1, 2, 6, 1, 6, 5, // +X
        3, 0, 4, 3, 4, 7, // -X
    ];
    (pos, nrm, idx, lo, hi)
}

// ---------------------------------------------------------------------------------------------
// Stage 3 fixture: small Mixamo-named humanoid (glTF Y-up, faces +Z, character RIGHT side = -X).
//
// Rest pose has identity rotations everywhere; the pose is defined purely by node translations:
//   Hips (0.50,0.95,0) -> Spine -> Spine1 -> Spine2 (y=1.29) -> RightShoulder (0.46,1.39,0)
//   -> RightArm (0.35,1.39,0) -> RightForeArm (0.32,1.11,0) -> RightHand (0.30,0.855,0.06)
// upper arm 0.2816 m, forearm 0.2627 m (elbow bent ~13 deg forward), total ~0.544 m.
// The hand bone points down (-Y); fingers extend along hand-local -Y; the right palm faces +X.
// ---------------------------------------------------------------------------------------------

const FPS: u32 = 30;
const NF: usize = 51;
const HIPS_X: f32 = 0.50;

struct PropDef {
    name: &'static str,
    pos: [f32; 3],
    lo: [f32; 3],
    hi: [f32; 3],
    children: Vec<(&'static str, [f32; 3])>,
}

struct Fx {
    /// Z of the Hips (the whole character is moved so goals sit at a comfortable reach).
    hips_z: f32,
    props: Vec<PropDef>,
    /// Non-skinned helper nodes parented under RightHand.
    hand_children: Vec<(&'static str, [f32; 3])>,
}

/// RightHand skinned box: 3 cm thick along hand-local X (palm normal = +X for the right hand),
/// 10 cm long along -Y (finger direction), 8 cm wide along Z.
const HAND_LO: [f32; 3] = [-0.015, -0.10, -0.04];
const HAND_HI: [f32; 3] = [0.015, 0.0, 0.04];

/// Cup box 8 x 10 x 8 cm whose node origin is the center of its -X face (the outer side, where the right hand arrives),
/// so the grip anchor [0,0,0] has world position == `pos`.
fn fx_cup_at(pos: [f32; 3]) -> Fx {
    Fx {
        hips_z: 0.20,
        props: vec![PropDef {
            name: "Cup",
            pos,
            lo: [0.0, -0.05, -0.04],
            hi: [0.08, 0.05, 0.04],
            children: vec![],
        }],
        hand_children: vec![],
    }
}

fn fx_cup() -> Fx {
    fx_cup_at(CUP_GOAL)
}

struct Gltf {
    bin: Vec<u8>,
    bvs: Vec<String>,
    accs: Vec<String>,
}

impl Gltf {
    fn view(&mut self, (o, l): (usize, usize)) -> usize {
        self.bvs.push(format!(
            r#"{{"buffer":0,"byteOffset":{o},"byteLength":{l}}}"#
        ));
        self.bvs.len() - 1
    }
    fn f32s(
        &mut self,
        v: &[f32],
        ty: &str,
        count: usize,
        mm: Option<([f32; 3], [f32; 3])>,
    ) -> usize {
        let bv = push_f32(&mut self.bin, v);
        let bv = self.view(bv);
        let mm = mm
            .map(|(lo, hi)| {
                format!(
                    r#","min":[{},{},{}],"max":[{},{},{}]"#,
                    lo[0], lo[1], lo[2], hi[0], hi[1], hi[2]
                )
            })
            .unwrap_or_default();
        self.accs.push(format!(
            r#"{{"bufferView":{bv},"componentType":5126,"count":{count},"type":"{ty}"{mm}}}"#
        ));
        self.accs.len() - 1
    }
    fn u16s(&mut self, v: &[u16], ty: &str, count: usize) -> usize {
        let bv = push_u16(&mut self.bin, v);
        let bv = self.view(bv);
        self.accs.push(format!(
            r#"{{"bufferView":{bv},"componentType":5123,"count":{count},"type":"{ty}"}}"#
        ));
        self.accs.len() - 1
    }
    /// Returns the mesh JSON; `joint` Some => skinned, all vertices 100% weighted to that joint.
    fn mesh(&mut self, lo: [f32; 3], hi: [f32; 3], joint: Option<u16>) -> String {
        let (p, n, i, mn, mx) = closed_box_data(lo, hi);
        let pa = self.f32s(&p, "VEC3", 8, Some((mn, mx)));
        let na = self.f32s(&n, "VEC3", 8, None);
        let ia = self.u16s(&i, "SCALAR", 36);
        match joint {
            None => format!(
                r#"{{"primitives":[{{"attributes":{{"POSITION":{pa},"NORMAL":{na}}},"indices":{ia}}}]}}"#
            ),
            Some(j) => {
                let mut js = Vec::new();
                let mut ws = Vec::new();
                for _ in 0..8 {
                    js.extend_from_slice(&[j, 0, 0, 0]);
                    ws.extend_from_slice(&[1.0f32, 0.0, 0.0, 0.0]);
                }
                let ja = self.u16s(&js, "VEC4", 8);
                let wa = self.f32s(&ws, "VEC4", 8, None);
                format!(
                    r#"{{"primitives":[{{"attributes":{{"POSITION":{pa},"NORMAL":{na},"JOINTS_0":{ja},"WEIGHTS_0":{wa}}},"indices":{ia}}}]}}"#
                )
            }
        }
    }
}

fn qx(a: f32) -> [f32; 4] {
    [(a / 2.0).sin(), 0.0, 0.0, (a / 2.0).cos()]
}
fn qz(a: f32) -> [f32; 4] {
    [0.0, 0.0, (a / 2.0).sin(), (a / 2.0).cos()]
}

fn build_humanoid(fx: &Fx) -> Vec<u8> {
    // (name, parent, local translation)
    let mut nodes: Vec<(String, Option<usize>, [f32; 3])> = Vec::new();
    fn add(
        n: &mut Vec<(String, Option<usize>, [f32; 3])>,
        name: &str,
        parent: Option<usize>,
        t: [f32; 3],
    ) -> usize {
        n.push((name.to_string(), parent, t));
        n.len() - 1
    }
    let hips = add(
        &mut nodes,
        "mixamorig:Hips",
        None,
        [HIPS_X, 0.95, fx.hips_z],
    );
    let spine = add(&mut nodes, "mixamorig:Spine", Some(hips), [0.0, 0.10, 0.0]);
    let spine1 = add(
        &mut nodes,
        "mixamorig:Spine1",
        Some(spine),
        [0.0, 0.12, 0.0],
    );
    let spine2 = add(
        &mut nodes,
        "mixamorig:Spine2",
        Some(spine1),
        [0.0, 0.12, 0.0],
    );
    let neck = add(&mut nodes, "mixamorig:Neck", Some(spine2), [0.0, 0.17, 0.0]);
    add(&mut nodes, "mixamorig:Head", Some(neck), [0.0, 0.10, 0.0]);
    let mut right_hand = 0;
    for (side, sx) in [("Right", -1.0f32), ("Left", 1.0f32)] {
        let p = |s: &str| format!("mixamorig:{side}{s}");
        let sh = add(
            &mut nodes,
            &p("Shoulder"),
            Some(spine2),
            [sx * 0.04, 0.10, 0.0],
        );
        let arm = add(&mut nodes, &p("Arm"), Some(sh), [sx * 0.11, 0.0, 0.0]);
        let fore = add(
            &mut nodes,
            &p("ForeArm"),
            Some(arm),
            [sx * 0.03, -0.28, 0.0],
        );
        let hand = add(
            &mut nodes,
            &p("Hand"),
            Some(fore),
            [sx * 0.02, -0.255, 0.06],
        );
        if side == "Right" {
            right_hand = hand;
        }
        // (finger, base offset in hand space)
        for (fname, base) in [
            ("Thumb", [-sx * 0.01, -0.03, 0.03]),
            ("Index", [0.0, -0.095, 0.025]),
            ("Middle", [0.0, -0.10, 0.0]),
            ("Ring", [0.0, -0.095, -0.02]),
            ("Pinky", [0.0, -0.09, -0.04]),
        ] {
            let seg = if fname == "Thumb" {
                [0.0, -0.03, 0.015]
            } else {
                [0.0, -0.035, 0.0]
            };
            let f1 = add(&mut nodes, &p(&format!("Hand{fname}1")), Some(hand), base);
            let f2 = add(&mut nodes, &p(&format!("Hand{fname}2")), Some(f1), seg);
            add(
                &mut nodes,
                &p(&format!("Hand{fname}3")),
                Some(f2),
                [0.0, seg[1] * 0.7, seg[2] * 0.7],
            );
        }
        let up = add(&mut nodes, &p("UpLeg"), Some(hips), [sx * 0.09, -0.10, 0.0]);
        let leg = add(&mut nodes, &p("Leg"), Some(up), [0.0, -0.425, 0.0]);
        add(&mut nodes, &p("Foot"), Some(leg), [0.0, -0.425, 0.0]);
    }
    let n_bones = nodes.len();
    let find = |nodes: &Vec<(String, Option<usize>, [f32; 3])>, name: &str| {
        nodes
            .iter()
            .position(|n| n.0 == name)
            .unwrap_or_else(|| panic!("no node {name}"))
    };

    let mut world: Vec<[f32; 3]> = Vec::new();
    for (_, par, t) in &nodes {
        let base = par.map(|p| world[p]).unwrap_or([0.0; 3]);
        world.push([base[0] + t[0], base[1] + t[1], base[2] + t[2]]);
    }

    // Meshes: 0 = torso (Spine2), 1 = right hand (RightHand), 2.. = props.
    let mut g = Gltf {
        bin: Vec::new(),
        bvs: Vec::new(),
        accs: Vec::new(),
    };
    let mut meshes = vec![
        g.mesh(
            [HIPS_X - 0.14, 1.05, fx.hips_z - 0.08],
            [HIPS_X + 0.14, 1.50, fx.hips_z + 0.08],
            Some(spine2 as u16),
        ),
        g.mesh(
            [
                HAND_LO[0] + world[right_hand][0],
                HAND_LO[1] + world[right_hand][1],
                HAND_LO[2] + world[right_hand][2],
            ],
            [
                HAND_HI[0] + world[right_hand][0],
                HAND_HI[1] + world[right_hand][1],
                HAND_HI[2] + world[right_hand][2],
            ],
            Some(right_hand as u16),
        ),
    ];
    let torso_node = add(&mut nodes, "TorsoMesh", None, [0.0; 3]);
    let hand_mesh_node = add(&mut nodes, "RightHandMesh", None, [0.0; 3]);
    let mut mesh_of: BTreeMap<usize, usize> =
        BTreeMap::from([(torso_node, 0), (hand_mesh_node, 1)]);
    for pd in &fx.props {
        meshes.push(g.mesh(pd.lo, pd.hi, None));
        let ni = add(&mut nodes, pd.name, None, pd.pos);
        mesh_of.insert(ni, meshes.len() - 1);
        for (cn, ct) in &pd.children {
            add(&mut nodes, cn, Some(ni), *ct);
        }
    }
    for (cn, ct) in &fx.hand_children {
        add(&mut nodes, cn, Some(right_hand), *ct);
    }

    // Skin: every bone is a joint; IBM = translate(-rest world position).
    let mut ibms = Vec::new();
    for w in &world {
        ibms.extend_from_slice(&mat4_trans([-w[0], -w[1], -w[2]]));
    }
    let ibm_acc = g.f32s(&ibms, "MAT4", n_bones, None);

    // Animations (LINEAR, 30 fps, 51 frames).
    let times: Vec<f32> = (0..NF).map(|f| f as f32 / FPS as f32).collect();
    let t_acc = g.f32s(
        &times,
        "SCALAR",
        NF,
        Some(([0.0, 0.0, 0.0], [times[NF - 1], 0.0, 0.0])),
    );
    // min/max for SCALAR must be 1-wide: patch the string we just pushed.
    g.accs[t_acc] = format!(
        r#"{{"bufferView":{},"componentType":5126,"count":{NF},"type":"SCALAR","min":[0],"max":[{}]}}"#,
        g.bvs.len() - 1,
        times[NF - 1]
    );
    let two_pi = std::f32::consts::TAU;
    let ph = |f: usize, period: f32| (two_pi * f as f32 / period).sin();
    let mut anims = Vec::new();
    let mut anim = |g: &mut Gltf, name: &str, tracks: Vec<(usize, &str, Vec<f32>)>| {
        let mut samplers = Vec::new();
        let mut channels = Vec::new();
        for (i, (node, path, data)) in tracks.into_iter().enumerate() {
            let ty = if path == "rotation" { "VEC4" } else { "VEC3" };
            let out = g.f32s(&data, ty, NF, None);
            samplers.push(format!(
                r#"{{"input":{t_acc},"output":{out},"interpolation":"LINEAR"}}"#
            ));
            channels.push(format!(
                r#"{{"sampler":{i},"target":{{"node":{node},"path":"{path}"}}}}"#
            ));
        }
        anims.push(format!(
            r#"{{"name":"{name}","samplers":[{}],"channels":[{}]}}"#,
            samplers.join(","),
            channels.join(",")
        ));
    };
    let r_arm = find(&nodes, "mixamorig:RightArm");
    let l_arm = find(&nodes, "mixamorig:LeftArm");
    let r_fore = find(&nodes, "mixamorig:RightForeArm");
    let track =
        |f: &dyn Fn(usize) -> [f32; 4]| -> Vec<f32> { (0..NF).flat_map(|i| f(i)).collect() };
    let walk: Vec<f32> = (0..NF)
        .flat_map(|f| [HIPS_X + f as f32 / 30., 0.95, fx.hips_z])
        .collect();
    anim(&mut g, "Walk", vec![(hips, "translation", walk)]);
    // Idle: breathing sway + small arm swing.
    anim(
        &mut g,
        "Idle",
        vec![
            (spine1, "rotation", track(&|f| qz(0.14 * ph(f, 50.0)))),
            (r_fore, "rotation", track(&|f| qx(0.2 * f as f32 / 50.0))),
            (r_arm, "rotation", track(&|f| qx(0.08 * ph(f, 25.0)))),
            (l_arm, "rotation", track(&|f| qx(-0.08 * ph(f, 25.0)))),
        ],
    );
    // Swing: RightArm +-50 deg about X, RightForeArm bends (-34 deg +- 23 deg), left arm opposes.
    let a50 = 50f32.to_radians();
    anim(
        &mut g,
        "Swing",
        vec![
            (r_arm, "rotation", track(&|f| qx(a50 * ph(f, 50.0)))),
            (
                r_fore,
                "rotation",
                track(&|f| qx(-(0.6 + 0.4 * (two_pi * f as f32 / 50.0 + 1.0).sin()))),
            ),
            (l_arm, "rotation", track(&|f| qx(-a50 * ph(f, 50.0)))),
        ],
    );
    // Jerky: RightArm flips +-8.6 deg every frame => jitter far above the default 150 m/s^2 warn.
    anim(
        &mut g,
        "Jerky",
        vec![(
            r_arm,
            "rotation",
            track(&|f| qx(if f % 2 == 0 { 0.15 } else { -0.15 })),
        )],
    );
    // Broken: RightForeArm translates away from its parent => bone-length QA must fire (negative control).
    let fore_rest = nodes[r_fore].2;
    let tr: Vec<f32> = (0..NF)
        .flat_map(|f| {
            [
                fore_rest[0] + 0.10 * f as f32 / 50.0,
                fore_rest[1],
                fore_rest[2],
            ]
        })
        .collect();
    anim(&mut g, "Broken", vec![(r_fore, "translation", tr)]);

    // Assemble JSON.
    let mut children: Vec<Vec<usize>> = vec![vec![]; nodes.len()];
    for (i, (_, par, _)) in nodes.iter().enumerate() {
        if let Some(p) = par {
            children[*p].push(i);
        }
    }
    let node_json: Vec<String> = nodes
        .iter()
        .enumerate()
        .map(|(i, (name, _, t))| {
            let mut s = format!(
                r#"{{"name":"{name}","translation":[{},{},{}]"#,
                t[0], t[1], t[2]
            );
            if !children[i].is_empty() {
                let c: Vec<String> = children[i].iter().map(|c| c.to_string()).collect();
                s += &format!(r#","children":[{}]"#, c.join(","));
            }
            if let Some(m) = mesh_of.get(&i) {
                s += &format!(r#","mesh":{m}"#);
                if *m < 2 {
                    s += r#","skin":0"#;
                }
            }
            s + "}"
        })
        .collect();
    let roots: Vec<String> = nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| n.1.is_none())
        .map(|(i, _)| i.to_string())
        .collect();
    let joints: Vec<String> = (0..n_bones).map(|i| i.to_string()).collect();
    let doc = format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[{}]}}],"nodes":[{}],"skins":[{{"joints":[{}],"inverseBindMatrices":{ibm_acc}}}],"buffers":[{{"byteLength":{}}}],"bufferViews":[{}],"accessors":[{}],"meshes":[{}],"animations":[{}]}}"#,
        roots.join(","),
        node_json.join(","),
        joints.join(","),
        g.bin.len(),
        g.bvs.join(","),
        g.accs.join(","),
        meshes.join(","),
        anims.join(",")
    );
    build_glb(&doc, &g.bin)
}

fn write_fixture(tmp: &TempDir, name: &str, fx: &Fx) -> PathBuf {
    let p = tmp.path().join(name);
    fs::write(&p, build_humanoid(fx)).unwrap();
    p
}

// ------------------------------------------------------------------ helpers over the CLI

type V3 = [f64; 3];

fn v3(v: &Val) -> V3 {
    let a = v.as_arr();
    [a[0].as_f64(), a[1].as_f64(), a[2].as_f64()]
}
fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn len(a: V3) -> f64 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}
fn dist(a: V3, b: V3) -> f64 {
    len(sub(a, b))
}
/// World positions of `bones` at `frames`: rows[i][bone].
fn sample(glb: &Path, clip: &str, bones: &[&str], frames: &[usize]) -> Vec<BTreeMap<String, V3>> {
    let b: Vec<String> = bones.iter().map(|s| format!("\"{s}\"")).collect();
    let f: Vec<String> = frames.iter().map(|s| s.to_string()).collect();
    let out = run_json(&format!(
        r#"{{"op":"sample","model":"{}","clip":"{clip}","fps":{FPS},"bones":[{}],"frames":[{}]}}"#,
        esc_path(glb),
        b.join(","),
        f.join(",")
    ));
    let rows = parse_result(&out);
    rows.as_arr()
        .iter()
        .map(|r| {
            bones
                .iter()
                .map(|b| (b.to_string(), v3(r.get(b))))
                .collect()
        })
        .collect()
}

// Jitter silenced (as in Stage 2); bone length kept at the strict engine defaults (warn 0.1 %, fail 1 %).
const QUIET: &str = r#""thresholds":{"jitter_m_s2":{"warn":50000,"fail":100000,"direction":"max"},"bone_length_change_pct":{"warn":0.1,"fail":1.0,"direction":"max"}},"config":{"floor_y":0.0}"#;

fn score(glb: &Path, clip: &str, extra: &str) -> Val {
    parse_result(&run_json(&format!(
        r#"{{"op":"score","model":"{}","clip":"{clip}","fps":{FPS},{QUIET}{extra}}}"#,
        esc_path(glb)
    )))
}

fn grip_status(res: &Val, i: usize) -> String {
    res.get("grip_checks").as_arr()[i]
        .get("status")
        .as_str()
        .to_string()
}

const CUP_GOAL: [f32; 3] = [0.35, 1.05, 0.40];
const ROT_PALM_FWD: &str = "[0,0,0,1]";
// The grip anchor is the center of the cup's outer (-X) face; the cup body lies BEYOND the goal (+X), so the hand
// arrives from the outside and its blend arc never has to sweep through the cup. The palm point sits 0.5 cm
// in front of the palm face (hand-local +X), so the palm face hovers 0.5 cm short of the cup while grip distance ~0.
const CUP_GRIP: &str = r#"{"id":"cup_grip","hand_bone":"RightHand","prop":"Cup","prop_anchor":[0,0,0],"hand_offset":[0.02,-0.05,0],"active_frames":[20,40],"max_distance_cm":0.05}"#;

fn cup_reach(reach_start: u32, contact_start: u32) -> String {
    format!(
        r#"{{"id":"cup","arm":"right_arm","prop":"Cup","prop_anchor":[0,0,0],"hand_offset":[0.02,-0.05,0],"target_rotation":{ROT_PALM_FWD},"reach_start":{reach_start},"contact_start":{contact_start},"contact_end":40,"release_end":48}}"#
    )
}

// ------------------------------------------------------------------------------- tests

fn rotations(
    path: &Path,
    clip: &str,
    bone: &str,
    frames: std::ops::RangeInclusive<usize>,
) -> Vec<formframe::Q> {
    let model = formframe::model::Model::load(path).unwrap();
    let id = model.id(bone).unwrap();
    let clip = model.clip(clip).unwrap();
    frames
        .map(|f| clip.pose(&model, f as f64 / FPS as f64)[id].q)
        .collect()
}

fn angle(a: formframe::Q, b: formframe::Q) -> f64 {
    2. * a.dot(b).abs().clamp(0., 1.).acos()
}

#[test]
fn append_and_shot_transition() {
    let dir = TempDir::new("transition");
    let source = write_fixture(&dir, "source.glb", &fx_cup());
    let snap = dir.path().join("snap.glb");
    let inert = dir.path().join("inert.glb");
    for (output, mode) in [(&snap, "snap"), (&inert, "inertialize")] {
        run_json(&format!(
            r#"{{"op":"clip-edit","model":"{}","source_clip":"Idle","clip":"Out","output":"{}","fps":30,"append_clips":[{{"clip":"Swing","transition_mode":"{mode}","transition_frames":8}}]}}"#,
            esc_path(&source),
            esc_path(output)
        ));
    }
    let bone = "mixamorig:RightForeArm";
    let a = rotations(&snap, "Out", bone, 48..=60);
    let b = rotations(&inert, "Out", bone, 48..=100);
    let speeds = |q: &[formframe::Q]| q.windows(2).map(|w| angle(w[0], w[1])).collect::<Vec<_>>();
    let sa = speeds(&a);
    let sb = speeds(&b);
    assert!(sa[2] > 30f64.to_radians());
    assert!(sb.iter().copied().fold(0., f64::max) <= sa.iter().copied().fold(0., f64::max) * 0.35);
    let source_a = rotations(&source, "Idle", bone, 49..=50);
    let source_speed = angle(source_a[0], source_a[1]);
    // Quintic decay keeps x0 and v0; its start jerk adds at most 10*x0/T^3 per frame
    // (x0 = seam jump sa[2], T = 8 frames) on top of A's speed.
    let jerk_bound = 10. * sa[2] / 8f64.powi(3);
    assert!((sb[2] - source_speed).abs() < jerk_bound + 0.1f64.to_radians());
    assert!(sb[1..=3].iter().all(|speed| *speed >= source_speed * 0.5));
    let original = rotations(&source, "Swing", bone, 8..=50);
    for (actual, expected) in b[10..].iter().zip(original) {
        assert!(angle(*actual, expected) < 1e-4);
    }
    let snap_clip = formframe::model::Model::load(&snap).unwrap();
    let inert_clip = formframe::model::Model::load(&inert).unwrap();
    assert!((snap_clip.clip("Out").unwrap().duration * FPS as f64 - 101.).abs() < 1e-4);
    assert!((inert_clip.clip("Out").unwrap().duration * FPS as f64 - 100.).abs() < 1e-4);
    let output = dir.path().join("shot.png");
    run_json(&format!(
        r#"{{"op":"shot","output":"{}","width":32,"height":32,"fps":30,"frame":30,"actors":[{{"model":"{}","beats":[{{"clip":"Idle","t0":0,"t1":1}},{{"clip":"Swing","t0":1,"t1":2,"transition_mode":"inertialize","transition_frames":8}}]}}]}}"#,
        esc_path(&output),
        esc_path(&source)
    ));
}

#[test]
fn single_model_shot_accepts_transition_and_additive_layers() {
    let dir = TempDir::new("single_shot_layers");
    let source = write_fixture(&dir, "source.glb", &fx_cup());
    run_json(&format!(
        r#"{{"op":"shot","model":"{}","output":"{}","width":32,"height":32,"fps":30,"frame":30,"beats":[{{"clip":"Idle","t0":0,"t1":1}},{{"clip":"Swing","t0":1,"t1":2,"transition_mode":"inertialize","transition_frames":8}}],"additive_layers":[{{"clip":"Idle"}}]}}"#,
        esc_path(&source),
        esc_path(&dir.path().join("frame.png"))
    ));
}

#[test]
fn chained_inertial_root_has_no_seam_jump() {
    let dir = TempDir::new("chain_root");
    let source = write_fixture(&dir, "source.glb", &fx_cup());
    let mut positions = Vec::new();
    for frame in [29, 30, 31] {
        let state = dir.path().join(format!("state{frame}.json"));
        run_json(&format!(
            r#"{{"op":"shot","output":"{}","state_out":"{}","width":32,"height":32,"fps":30,"frame":{},"actors":[{{"model":"{}","beats":[{{"clip":"Walk","t0":0,"t1":1}},{{"clip":"Walk","t0":1,"t1":2,"chain_root":true,"transition_mode":"inertialize","transition_frames":8}}]}}]}}"#,
            esc_path(&dir.path().join(format!("frame{frame}.png"))),
            esc_path(&state),
            frame,
            esc_path(&source)
        ));
        let state = fs::read_to_string(state).unwrap();
        let row = parse_result(&state);
        positions.push(
            row.get("actors").as_arr()[0]
                .get("root")
                .get("pos")
                .as_arr()[0]
                .as_f64(),
        );
    }
    for pair in positions.windows(2) {
        assert!((pair[1] - pair[0]).abs() < 0.07, "{positions:?}");
    }
}

#[test]
fn empty_append_reports_warning_instead_of_applied() {
    let dir = TempDir::new("empty_append");
    let source = write_fixture(&dir, "source.glb", &fx_cup());
    let result = parse_result(&run_json(&format!(
        r#"{{"op":"clip-edit","model":"{}","source_clip":"Idle","clip":"Out","output":"{}","fps":30,"append_clips":[{{"clip":"@rest","transition_mode":"inertialize"}}]}}"#,
        esc_path(&source),
        esc_path(&dir.path().join("out.glb"))
    )));
    assert!(
        !result
            .get("applied_edits")
            .as_arr()
            .iter()
            .any(|v| *v == Val::Str("append_clips".into()))
    );
    assert!(!result.get("warnings").as_arr().is_empty());
}

#[test]
fn additive_ik_and_grip() {
    let dir = TempDir::new("grip");
    let source = write_fixture(&dir, "source.glb", &fx_cup());
    let with = dir.path().join("with.glb");
    let without = dir.path().join("without.glb");
    let target = [0.72, 1.15, 0.40];
    for (output, additive) in [
        (
            &with,
            r#", "additive_layers":[{"clip":"Idle","ref":"@rest","bones":["mixamorig:Spine1"],"loop":false}]"#,
        ),
        (&without, ""),
    ] {
        let result = run_json(&format!(
            r#"{{"op":"clip-edit","model":"{}","source_clip":"Idle","clip":"Out","output":"{}","fps":30,"ik_targets":[{{"bones":["mixamorig:LeftArm","mixamorig:LeftForeArm","mixamorig:LeftHand"],"target_pos":[{},{},{}],"from_frame":20,"to_frame":40}}],"reach_ik":[{}]{} }}"#,
            esc_path(&source),
            esc_path(output),
            target[0],
            target[1],
            target[2],
            cup_reach(10, 20),
            additive
        ));
        let result = parse_result(&result);
        assert!(
            result.get("reach_report").as_arr()[0]
                .get("max_error_cm")
                .as_f64()
                < 0.05
        );
    }
    let report = score(&with, "Out", &format!(r#", "grip_checks":[{CUP_GRIP}]"#));
    assert_eq!(grip_status(&report, 0), "PASS");
    let frames: Vec<usize> = (20..=40).collect();
    for row in sample(&with, "Out", &["mixamorig:LeftHand"], &frames) {
        assert!(dist(row["mixamorig:LeftHand"], target) < 0.0005);
    }
    let a = rotations(&with, "Out", "mixamorig:Spine1", 10..=10);
    let b = rotations(&without, "Out", "mixamorig:Spine1", 10..=10);
    assert!(angle(a[0], b[0]) > 3f64.to_radians());
}

// ---------------------------------------------------------------------------------------------
// chain_root + inertialize fixture: Blender/Mixamo-style rig whose root bone sits under non-joint
// ancestor nodes and whose Hips rest orientation is rolled (bone-local Y is NOT world Y).
//
//   ResidentRealRig (scene root, identity)
//     -> Armature (rest rotation +90 deg about X: the Blender Z-up -> glTF Y-up armature rotation)
//          -> mixamorig:Hips (rolled world rest orientation; the only skinned root)
//               -> mixamorig:Spine, mixamorig:LeftUpLeg, mixamorig:RightUpLeg
//
// Clips (LINEAR, 30 fps, 51 frames):
//   RigWalk  - the ANCESTORS carry the root motion: ResidentRealRig +X 1 m/s, Armature world +Z 0.5 m/s.
//   HipsTurn - Hips turns 3 deg/frame about WORLD +Y (90 deg at frame 30), in place and upright.
// ---------------------------------------------------------------------------------------------

const RIG_ROOT: &str = "ResidentRealRig";
const RIG_ARMATURE: &str = "Armature";
const RIG_HIPS: &str = "mixamorig:Hips";
const RIG_SPINE: &str = "mixamorig:Spine";
const RIG_LEFT_LEG: &str = "mixamorig:LeftUpLeg";
const RIG_RIGHT_LEG: &str = "mixamorig:RightUpLeg";
/// World displacement per frame of the `RigWalk` clip.
const RIG_WALK_STEP: V3 = [1. / 30., 0., 0.5 / 30.];
/// World-Y turn per frame of the `HipsTurn` clip.
const RIG_TURN_DEG: f64 = 3.;

fn axis_q(axis: [f64; 3], deg: f64) -> formframe::Q {
    let (s, c) = (deg.to_radians() * 0.5).sin_cos();
    formframe::Q(formframe::V(axis[0] * s, axis[1] * s, axis[2] * s), c)
}

fn build_nested_root_rig() -> Vec<u8> {
    use formframe::{Q, V};
    let armature_q = axis_q([1., 0., 0.], 90.);
    // World up is (0.64, 0.72, -0.26) in Hips-local axes: no local axis lines up with world Y.
    let hips_q = (axis_q([0., 0., 1.], 40.) * axis_q([1., 0., 0.], 20.)).unit();
    // (name, parent, world rest position, world rest orientation)
    let rig: [(&str, Option<usize>, V, Q); 6] = [
        (RIG_ROOT, None, V(0., 0., 0.), Q::default()),
        (RIG_ARMATURE, Some(0), V(0., 0., 0.), armature_q),
        (RIG_HIPS, Some(1), V(0., 0.95, 0.), hips_q),
        (RIG_SPINE, Some(2), V(0., 1.20, 0.), hips_q),
        (RIG_LEFT_LEG, Some(2), V(0.09, 0.85, 0.), hips_q),
        (RIG_RIGHT_LEG, Some(2), V(-0.09, 0.85, 0.), hips_q),
    ];
    let (root, armature, hips) = (0, 1, 2);
    let joints = [2usize, 3, 4, 5];
    let local = |i: usize| -> (V, Q) {
        let (_, parent, pos, q) = rig[i];
        match parent {
            None => (pos, q),
            Some(p) => {
                let inv = rig[p].3.inv();
                (inv.rot(pos - rig[p].2), (inv * q).unit())
            }
        }
    };

    let mut g = Gltf {
        bin: Vec::new(),
        bvs: Vec::new(),
        accs: Vec::new(),
    };
    // Torso box in world rest space, fully weighted to skin joint 0 (Hips).
    let mesh = g.mesh([-0.14, 0.80, -0.08], [0.14, 1.25, 0.08], Some(0));
    // Inverse bind matrix = inverse of the rigid world rest transform (column-major).
    let mut ibms = Vec::new();
    for &j in &joints {
        let inv = rig[j].3.inv();
        let cols = [
            inv.rot(V(1., 0., 0.)),
            inv.rot(V(0., 1., 0.)),
            inv.rot(V(0., 0., 1.)),
            inv.rot(-rig[j].2),
        ];
        for (k, c) in cols.iter().enumerate() {
            let w = if k == 3 { 1. } else { 0. };
            ibms.extend_from_slice(&[c.0 as f32, c.1 as f32, c.2 as f32, w]);
        }
    }
    let ibm_acc = g.f32s(&ibms, "MAT4", joints.len(), None);

    let times: Vec<f32> = (0..NF).map(|f| f as f32 / FPS as f32).collect();
    let bv = push_f32(&mut g.bin, &times);
    let bv = g.view(bv);
    g.accs.push(format!(
        r#"{{"bufferView":{bv},"componentType":5126,"count":{NF},"type":"SCALAR","min":[0],"max":[{}]}}"#,
        times[NF - 1]
    ));
    let t_acc = g.accs.len() - 1;

    let mut anims = Vec::new();
    let mut anim = |g: &mut Gltf, name: &str, tracks: Vec<(usize, &str, Vec<f32>)>| {
        let mut samplers = Vec::new();
        let mut channels = Vec::new();
        for (i, (node, path, data)) in tracks.into_iter().enumerate() {
            let ty = if path == "rotation" { "VEC4" } else { "VEC3" };
            let out = g.f32s(&data, ty, NF, None);
            samplers.push(format!(
                r#"{{"input":{t_acc},"output":{out},"interpolation":"LINEAR"}}"#
            ));
            channels.push(format!(
                r#"{{"sampler":{i},"target":{{"node":{node},"path":"{path}"}}}}"#
            ));
        }
        anims.push(format!(
            r#"{{"name":"{name}","samplers":[{}],"channels":[{}]}}"#,
            samplers.join(","),
            channels.join(",")
        ));
    };
    let root_walk: Vec<f32> = (0..NF)
        .flat_map(|f| [(RIG_WALK_STEP[0] * f as f64) as f32, 0., 0.])
        .collect();
    // The Armature translation lives in ResidentRealRig space, which is world-aligned.
    let armature_walk: Vec<f32> = (0..NF)
        .flat_map(|f| [0., 0., (RIG_WALK_STEP[2] * f as f64) as f32])
        .collect();
    anim(
        &mut g,
        "RigWalk",
        vec![
            (root, "translation", root_walk),
            (armature, "translation", armature_walk),
        ],
    );
    // World orientation = yaw(3 deg * f) * rest, written as the Hips rotation local to the Armature.
    let hips_turn: Vec<f32> = (0..NF)
        .flat_map(|f| {
            let world = axis_q([0., 1., 0.], RIG_TURN_DEG * f as f64) * hips_q;
            let q = (armature_q.inv() * world).unit();
            [q.0.0 as f32, q.0.1 as f32, q.0.2 as f32, q.1 as f32]
        })
        .collect();
    anim(&mut g, "HipsTurn", vec![(hips, "rotation", hips_turn)]);

    let mut node_json: Vec<String> = (0..rig.len())
        .map(|i| {
            let (t, q) = local(i);
            let mut s = format!(
                r#"{{"name":"{}","translation":[{},{},{}],"rotation":[{},{},{},{}]"#,
                rig[i].0, t.0, t.1, t.2, q.0.0, q.0.1, q.0.2, q.1
            );
            let children: Vec<String> = (0..rig.len())
                .filter(|&c| rig[c].1 == Some(i))
                .map(|c| c.to_string())
                .collect();
            if !children.is_empty() {
                s += &format!(r#","children":[{}]"#, children.join(","));
            }
            s + "}"
        })
        .collect();
    let mesh_node = node_json.len();
    node_json.push(r#"{"name":"TorsoMesh","mesh":0,"skin":0}"#.to_string());
    let joints: Vec<String> = joints.iter().map(|j| j.to_string()).collect();
    let doc = format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[{root},{mesh_node}]}}],"nodes":[{}],"skins":[{{"joints":[{}],"inverseBindMatrices":{ibm_acc}}}],"buffers":[{{"byteLength":{}}}],"bufferViews":[{}],"accessors":[{}],"meshes":[{mesh}],"animations":[{}]}}"#,
        node_json.join(","),
        joints.join(","),
        g.bin.len(),
        g.bvs.join(","),
        g.accs.join(","),
        anims.join(",")
    );
    build_glb(&doc, &g.bin)
}

/// Renders frame `frame` of `clip` (0..1 s) chained into `clip` again (1..2 s, `chain_root`) with the
/// given `transition_mode`, and returns the world positions of the rig bones from `state_out`.
fn chained_rig_state(
    dir: &TempDir,
    glb: &Path,
    clip: &str,
    mode: &str,
    frame: usize,
) -> BTreeMap<String, V3> {
    let transition = match mode {
        "inertialize" => r#""transition_mode":"inertialize","transition_frames":8"#,
        _ => r#""transition_mode":"crossfade""#,
    };
    let tag = format!("{clip}_{mode}_{frame}");
    let state = dir.path().join(format!("state_{tag}.json"));
    run_json(&format!(
        r#"{{"op":"shot","output":"{}","state_out":"{}","width":32,"height":32,"fps":30,"frame":{frame},"actors":[{{"model":"{}","beats":[{{"clip":"{clip}","t0":0,"t1":1}},{{"clip":"{clip}","t0":1,"t1":2,"chain_root":true,{transition}}}]}}]}}"#,
        esc_path(&dir.path().join(format!("frame_{tag}.png"))),
        esc_path(&state),
        esc_path(glb)
    ));
    let state = parse_result(&fs::read_to_string(state).unwrap());
    let actor = &state.get("actors").as_arr()[0];
    // The chained root must be the Hips bone, i.e. the moving nodes of `RigWalk` are its ancestors.
    assert_eq!(actor.get("root").get("bone").as_str(), RIG_HIPS);
    [RIG_HIPS, RIG_SPINE, RIG_LEFT_LEG, RIG_RIGHT_LEG]
        .iter()
        .map(|b| (b.to_string(), v3(actor.get("bones").get(b))))
        .collect()
}

const SEAM_FRAMES: [usize; 3] = [29, 30, 31];

#[test]
fn chained_inertial_ancestor_root_motion_has_no_seam_jump() {
    let dir = TempDir::new("chain_ancestor");
    let glb = dir.path().join("rig.glb");
    fs::write(&glb, build_nested_root_rig()).unwrap();
    let hips = |mode: &str| {
        SEAM_FRAMES.map(|f| chained_rig_state(&dir, &glb, "RigWalk", mode, f)[RIG_HIPS])
    };
    let inert = hips("inertialize");
    let cross = hips("crossfade");
    // chain_root already absorbed the ancestors' world XZ travel into the beat origin, so the
    // inertial offset must not replay it: every frame advances by exactly one clip step.
    for pair in inert.windows(2) {
        let step = sub(pair[1], pair[0]);
        assert!(
            dist(step, RIG_WALK_STEP) < 1e-4,
            "seam step {step:?}, root track {inert:?}"
        );
    }
    // Source and target differ by root travel only, so inertialize must equal the chained hard cut.
    for (f, (a, b)) in SEAM_FRAMES.iter().zip(inert.iter().zip(&cross)) {
        assert!(
            dist(*a, *b) < 1e-4,
            "frame {f}: inertialize {a:?} vs crossfade {b:?}"
        );
    }
}

#[test]
fn chained_inertial_rolled_hips_turn_stays_upright() {
    let dir = TempDir::new("chain_rolled_hips");
    let glb = dir.path().join("rig.glb");
    fs::write(&glb, build_nested_root_rig()).unwrap();
    let rows = |mode: &str| SEAM_FRAMES.map(|f| chained_rig_state(&dir, &glb, "HipsTurn", mode, f));
    let inert = rows("inertialize");
    let cross = rows("crossfade");
    let mut yaw = Vec::new();
    for (f, row) in SEAM_FRAMES.iter().zip(&inert) {
        // Hips -> Spine is the body's up axis; RightUpLeg -> LeftUpLeg is its lateral axis.
        let up = sub(row[RIG_SPINE], row[RIG_HIPS]);
        let lateral = sub(row[RIG_LEFT_LEG], row[RIG_RIGHT_LEG]);
        let tilt = up[0].hypot(up[2]).atan2(up[1]).to_degrees();
        let roll = lateral[1].atan2(lateral[0].hypot(lateral[2])).to_degrees();
        assert!(tilt.abs() < 0.1, "frame {f}: spine tilted {tilt} deg");
        assert!(roll.abs() < 0.1, "frame {f}: hips rolled {roll} deg");
        yaw.push((-lateral[2]).atan2(lateral[0]).to_degrees());
    }
    // The ~90 deg turn is carried by the chained origin only: heading keeps advancing 3 deg/frame.
    for pair in yaw.windows(2) {
        let step = (pair[1] - pair[0] + 180.).rem_euclid(360.) - 180.;
        assert!(
            (step - RIG_TURN_DEG).abs() < 0.1,
            "heading step {step} deg, headings {yaw:?}"
        );
    }
    // Source and target differ by world yaw only, so inertialize must equal the chained hard cut.
    for (f, (a, b)) in SEAM_FRAMES.iter().zip(inert.iter().zip(&cross)) {
        for bone in [RIG_HIPS, RIG_SPINE, RIG_LEFT_LEG, RIG_RIGHT_LEG] {
            assert!(
                dist(a[bone], b[bone]) < 1e-4,
                "frame {f} {bone}: inertialize {:?} vs crossfade {:?}",
                a[bone],
                b[bone]
            );
        }
    }
}
