#![allow(dead_code)]
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Instant,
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
        .args(["submit", "--standalone", "--json", "-"])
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

fn fx_bottle() -> Fx {
    Fx {
        hips_z: 0.0,
        props: vec![PropDef {
            name: "Bottle",
            pos: [0.20, 1.00, 0.30],
            lo: [-0.03, -0.12, -0.03],
            hi: [0.03, 0.12, 0.03],
            children: vec![("BottleGrip", [0.0, -0.05, 0.0])],
        }],
        hand_children: vec![("RightHandGripPoint", [0.0, -0.08, 0.03])],
    }
}

/// 40 x 30 x 30 cm crate (x: 0.37..0.77, y: 0.80..1.10, z: 0.10..0.40) beside the torso; its -X face (x = 0.37) is gripped.
fn fx_crate() -> Fx {
    Fx {
        hips_z: 0.0,
        props: vec![PropDef {
            name: "Crate",
            pos: [0.57, 0.95, 0.25],
            lo: [-0.20, -0.15, -0.15],
            hi: [0.20, 0.15, 0.15],
            children: vec![],
        }],
        hand_children: vec![],
    }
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
    // Idle: breathing sway + small arm swing.
    anim(
        &mut g,
        "Idle",
        vec![
            (spine1, "rotation", track(&|f| qz(0.03 * ph(f, 50.0)))),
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
fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Rotate `v` by unit quaternion `q = [x,y,z,w]`.
fn qrot(q: [f64; 4], v: V3) -> V3 {
    let u = [q[0], q[1], q[2]];
    let w = q[3];
    let c = |a: V3, b: V3| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let t = c(u, v);
    let t = [2.0 * t[0], 2.0 * t[1], 2.0 * t[2]];
    let ut = c(u, t);
    [
        v[0] + w * t[0] + ut[0],
        v[1] + w * t[1] + ut[1],
        v[2] + w * t[2] + ut[2],
    ]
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

fn gate(glb: &Path, clip: &str, extra: &str) -> Val {
    score(glb, clip, &format!(r#","output_mode":"gate"{extra}"#))
}

fn has_failure(gate: &Val, metric: &str) -> bool {
    gate.get("failures")
        .as_arr_or_empty()
        .iter()
        .any(|f| f.get("metric").as_str() == metric)
}

impl Val {
    fn as_arr_or_empty(&self) -> &[Val] {
        match self {
            Val::Arr(a) => a,
            _ => &[],
        }
    }
}

fn grip_status(res: &Val, i: usize) -> String {
    res.get("grip_checks").as_arr()[i]
        .get("status")
        .as_str()
        .to_string()
}

/// Run `clip-edit` (+ optional gate) and return (full result, wall ms).
fn clip_edit(
    src: &Path,
    out: &Path,
    source_clip: &str,
    new_clip: &str,
    reach: &str,
    verify: bool,
) -> (Val, f64) {
    let t0 = Instant::now();
    let s = run_json(&format!(
        r#"{{"op":"clip-edit","model":"{}","source_clip":"{source_clip}","clip":"{new_clip}","output":"{}","fps":{FPS},"reach_ik":[{reach}],"verify_with_gate":{verify}}}"#,
        esc_path(src),
        esc_path(out)
    ));
    let ms = t0.elapsed().as_secs_f64() * 1000.0;
    let res = parse_result(&s);
    assert!(
        res.get("applied_edits")
            .as_arr()
            .iter()
            .any(|e| e.as_str() == "reach_ik"),
        "reach_ik not applied: {s}"
    );
    (res, ms)
}

/// Fixture self-check: goal must be comfortably reachable (< 90 % of arm length) over `frames`.
/// Returns (arm_length, worst ratio). `goal(frame)` is the world goal for the palm point;
/// `ho_len` is |hand_offset| (the wrist may sit that far from the goal in the worst case).
fn assert_reachable(
    src: &Path,
    clip: &str,
    goal: V3,
    ho_len: f64,
    frames: std::ops::RangeInclusive<usize>,
) -> (f64, f64) {
    let fr: Vec<usize> = frames.collect();
    let rows = sample(
        src,
        clip,
        &[
            "mixamorig:RightArm",
            "mixamorig:RightForeArm",
            "mixamorig:RightHand",
        ],
        &fr,
    );
    let arm_len = dist(
        rows[0]["mixamorig:RightArm"],
        rows[0]["mixamorig:RightForeArm"],
    ) + dist(
        rows[0]["mixamorig:RightForeArm"],
        rows[0]["mixamorig:RightHand"],
    );
    let mut worst = 0.0f64;
    for r in &rows {
        worst = worst.max((dist(r["mixamorig:RightArm"], goal) + ho_len) / arm_len);
    }
    assert!(
        worst < 0.9,
        "goal not comfortably reachable: {:.1}% of arm length {arm_len:.4}",
        worst * 100.0
    );
    (arm_len, worst)
}

fn add3(a: V3, b: [f32; 3]) -> V3 {
    [a[0] + b[0] as f64, a[1] + b[1] as f64, a[2] + b[2] as f64]
}

const CUP_GOAL: [f32; 3] = [0.35, 1.05, 0.40];
fn cup_goal() -> V3 {
    add3([0.0; 3], CUP_GOAL)
}
// Palm faces +X (toward the body / the prop): that is the rest orientation of the right hand, so the
// blend from the idle pose to the grasp is (almost) a pure translation of an upright hand.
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

// Crate: grip on its outer -X face (x = 0.37) at y = 1.05, z = 0.20; palm faces +X onto it.
fn crate_reach_base() -> String {
    format!(
        r#""arm":"right_arm","prop":"Crate","prop_anchor":[-0.20,0.10,-0.05],"target_rotation":{ROT_PALM_FWD},"pole_target":[0.15,1.20,0.0],"grip_pose":{{"preset":"box_support"}},"reach_start":5,"contact_start":15,"contact_end":40,"release_end":48"#
    )
}

// ------------------------------------------------------------------------------- tests

/// Fixture validation that needs no reach_ik: skinning/bone-length oracle is live, grip oracle fails on source clips.
#[test]
fn fixture_selfcheck() {
    let tmp = TempDir::new("selfcheck");
    let cup = write_fixture(&tmp, "cup.glb", &fx_cup());
    let (arm_len, ratio) =
        assert_reachable(&cup, "Idle", cup_goal(), len([0.02, -0.05, 0.0]), 0..=50);
    eprintln!(
        "cup goal {:?}: arm length {arm_len:.4} m, worst (dist+|offset|)/arm = {:.1}%",
        cup_goal(),
        ratio * 100.0
    );

    // Bone-length oracle must measure the arm: Broken clip fails, Idle does not.
    let ok = gate(&cup, "Idle", "");
    assert!(
        !has_failure(&ok, "bone_length_change_pct"),
        "Idle must not trip bone length: {ok:?}"
    );
    let bad = gate(&cup, "Broken", "");
    assert!(
        has_failure(&bad, "bone_length_change_pct"),
        "negative control: translated RightForeArm not detected: {bad:?}"
    );

    // Source clips: grips fail (hand is nowhere near the prop).
    let g = score(&cup, "Idle", &format!(r#","grip_checks":[{CUP_GRIP}]"#));
    assert_eq!(grip_status(&g, 0), "FAIL", "{g:?}");

    let bottle = write_fixture(&tmp, "bottle.glb", &fx_bottle());
    let g = score(
        &bottle,
        "Swing",
        r#","grip_checks":[{"hand_bone":"RightHand","prop":"Bottle","prop_anchor":[0,-0.05,0],"hand_offset":[0,-0.08,0.03],"active_frames":[10,40],"max_distance_cm":0.01}]"#,
    );
    assert_eq!(grip_status(&g, 0), "FAIL", "{g:?}");

    let crate_glb = write_fixture(&tmp, "crate.glb", &fx_crate());
    let goal = [0.37, 1.05, 0.20];
    let (_, ratio) = assert_reachable(&crate_glb, "Idle", goal, len([0.01, -0.05, 0.0]), 0..=50);
    eprintln!(
        "crate goal {goal:?}: worst (dist+|offset|)/arm = {:.1}%",
        ratio * 100.0
    );
    // Rotation helper sanity: hand-local +X (palm normal) -> world +Z, fingers (-Y) stay -Y.
    // Source clip: hand mesh does not touch the crate, so the penetration negative controls below are caused by the edit.
    let s = score(&crate_glb, "Idle", r#","mesh_penetration":true"#);
    assert!(
        s.get("mesh_penetrations")
            .as_arr_or_empty()
            .iter()
            .all(|p| !p.get("pair").as_str().contains("Crate")),
        "source clip already penetrates crate: {s:?}"
    );
}

#[test]
fn reach_accuracy_and_bone_length() {
    let tmp = TempDir::new("reach_a");
    let src = write_fixture(&tmp, "cup.glb", &fx_cup());
    assert_reachable(&src, "Idle", cup_goal(), len([0.02, -0.05, 0.0]), 0..=50);
    let out = tmp.path().join("cup_reach.glb");

    let (res, ms) = clip_edit(&src, &out, "Idle", "IdleReach", &cup_reach(10, 20), true);
    eprintln!("clip-edit reach_ik + verify_with_gate, 51 frames: {ms:.1} ms");
    let rep = res.get("reach_report").as_arr();
    assert_eq!(rep.len(), 1);
    assert!(rep[0].get("max_error_cm").as_f64() < 0.05, "{rep:?}");
    // Reported only when the goal was out of reach; the fixture goal is at ~75 % of arm length.
    assert!(
        rep[0].get("unreachable_deficit_cm") == &Val::Null,
        "goal is reachable: {rep:?}"
    );
    let g = res.get("gate");
    eprintln!("clip-edit gate: {g:?}");
    assert_eq!(
        g.get("status").as_str(),
        "PASS",
        "clip-edit verify_with_gate: {g:?}"
    );
    assert_eq!(
        g.get("frames_checked").as_arr()[1].as_f64() as usize + 1,
        NF,
        "{g:?}"
    );

    // Independent oracle: Stage 2 grip check, 0.05 cm over the whole hold window (unrounded compare).
    let grip = score(
        &out,
        "IdleReach",
        &format!(r#","grip_checks":[{CUP_GRIP}]"#),
    );
    assert_eq!(grip_status(&grip, 0), "PASS", "{grip:?}");
    let gt = gate(
        &out,
        "IdleReach",
        &format!(r#","grip_checks":[{CUP_GRIP}]"#),
    );
    assert!(
        !has_failure(&gt, "bone_length_change_pct"),
        "IK must not stretch bones: {gt:?}"
    );
    assert!(!has_failure(&gt, "grip_drift_cm"), "{gt:?}");

    // Negative control: same oracle on the unedited clip fails.
    let neg = score(&src, "Idle", &format!(r#","grip_checks":[{CUP_GRIP}]"#));
    assert_eq!(grip_status(&neg, 0), "FAIL", "oracle is vacuous: {neg:?}");
}

/// Smoothness metric over frames 8..=22: returns (max |d speed| / D, max |d elbow angular velocity| / A)
/// where D = |wrist(22) - wrist(8)| and A = |elbow(22) - elbow(8)|.
/// A smoothstep ramp of N=10 frames has |d speed| <= ~6 D / N^2 = 0.06 D (IK nonlinearity: allow 4x -> 0.25 D bound);
/// a hard snap moves the wrist by ~D in a single frame, i.e. |d speed| ~ D >> 0.25 D.
fn blend_metrics(glb: &Path, clip: &str) -> (f64, f64) {
    let fr: Vec<usize> = (8..=22).collect();
    let rows = sample(
        glb,
        clip,
        &[
            "mixamorig:RightArm",
            "mixamorig:RightForeArm",
            "mixamorig:RightHand",
        ],
        &fr,
    );
    let wrist: Vec<V3> = rows.iter().map(|r| r["mixamorig:RightHand"]).collect();
    let elbow: Vec<f64> = rows
        .iter()
        .map(|r| {
            let up = sub(r["mixamorig:RightArm"], r["mixamorig:RightForeArm"]);
            let lo = sub(r["mixamorig:RightHand"], r["mixamorig:RightForeArm"]);
            (dot(up, lo) / (len(up) * len(lo)))
                .clamp(-1.0, 1.0)
                .acos()
                .to_degrees()
        })
        .collect();
    let speed: Vec<f64> = wrist.windows(2).map(|w| dist(w[0], w[1])).collect();
    let omega: Vec<f64> = elbow.windows(2).map(|w| w[1] - w[0]).collect();
    let d = dist(wrist[0], wrist[wrist.len() - 1]);
    let a = (elbow[elbow.len() - 1] - elbow[0]).abs();
    assert!(
        d > 0.15,
        "fixture: wrist must travel a clear distance in 8..22, got {d}"
    );
    assert!(
        a > 30.0,
        "fixture: elbow must change a clear angle in 8..22, got {a}"
    );
    let ds = speed
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0, f64::max)
        / d;
    let dw = omega
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0, f64::max)
        / a;
    (ds, dw)
}

#[test]
fn blend_in_no_popping() {
    let tmp = TempDir::new("blend_b");
    let src = write_fixture(&tmp, "cup.glb", &fx_cup());
    let smooth = tmp.path().join("smooth.glb");
    let snap = tmp.path().join("snap.glb");
    clip_edit(&src, &smooth, "Idle", "Smooth", &cup_reach(10, 20), false);
    // Negative control: hard snap (reach_start == contact_start == 15).
    clip_edit(&src, &snap, "Idle", "Snap", &cup_reach(15, 15), false);

    const BOUND: f64 = 0.25;
    let (ds, dw) = blend_metrics(&smooth, "Smooth");
    eprintln!("smooth: max dSpeed/D = {ds:.4}, max dOmega/A = {dw:.4} (bound {BOUND})");
    assert!(ds <= BOUND, "wrist speed pops during blend-in: {ds}");
    assert!(
        dw <= BOUND,
        "elbow angular velocity pops during blend-in: {dw}"
    );

    let (ss, sw) = blend_metrics(&snap, "Snap");
    eprintln!("snap:   max dSpeed/D = {ss:.4}, max dOmega/A = {sw:.4}");
    assert!(
        ss > 2.0 * BOUND,
        "negative control: snap should violate the wrist bound, got {ss}"
    );
    assert!(
        sw > 2.0 * BOUND,
        "negative control: snap should violate the elbow bound, got {sw}"
    );
}

#[test]
fn prop_to_hand_tracking() {
    let tmp = TempDir::new("p2h_c");
    let src = write_fixture(&tmp, "bottle.glb", &fx_bottle());
    let out = tmp.path().join("bottle_edit.glb");
    let reach = r#"{"id":"bottle","arm":"right_arm","mode":"prop_to_hand","prop":"Bottle","prop_anchor":[0,-0.05,0],"hand_offset":[0,-0.08,0.03],"grab_frame":10,"release_frame":40,"attach_blend_frames":2,"after_release":"hold","grip_pose":{"preset":"cylinder_grip","curl_strength":0.8}}"#;
    clip_edit(&src, &out, "Swing", "SwingBottle", reach, false);

    let grip = r#","grip_checks":[{"hand_bone":"RightHand","prop":"Bottle","prop_anchor":[0,-0.05,0],"hand_offset":[0,-0.08,0.03],"active_frames":[10,40],"max_distance_cm":0.01}]"#;
    let g = score(&out, "SwingBottle", grip);
    assert_eq!(grip_status(&g, 0), "PASS", "{g:?}");
    let neg = score(&src, "Swing", grip);
    assert_eq!(grip_status(&neg, 0), "FAIL", "oracle is vacuous: {neg:?}");

    // Cross-check: hand grip point and the prop's anchor child coincide on 10..=40.
    let names = ["BottleGrip", "RightHandGripPoint", "Bottle"];
    let fr: Vec<usize> = (10..=50).collect();
    let rows = sample(&out, "SwingBottle", &names, &fr);
    for (i, r) in rows.iter().enumerate().take(31) {
        let d = dist(r["BottleGrip"], r["RightHandGripPoint"]);
        assert!(d < 1e-4, "frame {}: grip point mismatch {d} m", 10 + i);
    }
    // The hand really moves (the prop follows a swinging hand, not a static pose).
    assert!(
        dist(rows[0]["Bottle"], rows[30]["Bottle"]) > 0.1,
        "bottle should travel with the swing"
    );
    // after_release = hold: frames 41..=50 stay at the release-frame (40) pose.
    for (i, r) in rows.iter().enumerate().skip(31) {
        for n in ["Bottle", "BottleGrip"] {
            let d = dist(r[n], rows[30][n]);
            assert!(
                d < 1e-4,
                "frame {}: {n} drifted {d} m after release",
                10 + i
            );
        }
    }

    // grip_pose: fingers curl (distance wrist -> Index3 changes vs. the uncurled source), synced to the grab.
    let fingers = ["mixamorig:RightHand", "mixamorig:RightHandIndex3"];
    let reach_d = |p: &Path, c: &str, f: usize| {
        let r = &sample(p, c, &fingers, &[f])[0];
        dist(r[fingers[0]], r[fingers[1]])
    };
    let rest = reach_d(&src, "Swing", 25);
    let curled = reach_d(&out, "SwingBottle", 25);
    assert!(
        (rest - curled).abs() > 0.02,
        "cylinder_grip must curl fingers: {rest} vs {curled}"
    );
}

fn overlapping(ranges: &str, a: u32, b: u32) -> bool {
    ranges.split(',').any(|r| {
        let mut it = r.trim().split('-');
        let lo: u32 = it.next().unwrap().parse().unwrap();
        let hi: u32 = it.next().map(|h| h.parse().unwrap()).unwrap_or(lo);
        lo <= b && hi >= a
    })
}

/// Deepest hand-vs-Crate penetration (cm) among entries overlapping frames a..=b; 0 if none.
fn crate_penetration(res: &Val, a: u32, b: u32) -> f64 {
    res.get("mesh_penetrations")
        .as_arr_or_empty()
        .iter()
        .filter(|p| {
            let pair = p.get("pair").as_str();
            pair.contains("Crate")
                && pair.contains("RightHand")
                && overlapping(p.get("frame_ranges").as_str(), a, b)
        })
        .map(|p| p.get("max_depth_cm").as_f64())
        .fold(0.0, f64::max)
}

#[test]
fn box_support_no_penetration() {
    let tmp = TempDir::new("box_d");
    let src = write_fixture(&tmp, "crate.glb", &fx_crate());
    let pen = r#","mesh_penetration":true"#;

    // Palm center 0.5 cm inside the palm face; goal is pushed 1.5 cm off the crate face =>
    // palm face hovers 1.0 cm in front of the surface.
    let base = crate_reach_base();
    let good =
        format!(r#"{{"id":"box","hand_offset":[0.01,-0.05,0],"palm_clearance_cm":1.5,{base}}}"#);
    let out = tmp.path().join("crate_good.glb");
    let (res, _) = clip_edit(&src, &out, "Idle", "CrateGood", &good, true);
    let g = res.get("gate");
    eprintln!("crate clip-edit gate: {g:?}");
    assert_eq!(
        g.get("status").as_str(),
        "PASS",
        "clip-edit verify_with_gate: {g:?}"
    );

    // Elbow and wrist stay outside the crate (x < 0.37) while in contact: the arm does not sweep through it.
    let fr: Vec<usize> = (15..=40).collect();
    for r in sample(
        &out,
        "CrateGood",
        &["mixamorig:RightForeArm", "mixamorig:RightHand"],
        &fr,
    ) {
        assert!(
            r["mixamorig:RightForeArm"][0] < 0.37 && r["mixamorig:RightHand"][0] < 0.37,
            "arm enters crate: {r:?}"
        );
    }
    // Whole clip (approach and return too) must be penetration-free.
    let s = score(&out, "CrateGood", pen);
    assert_eq!(
        crate_penetration(&s, 0, 50),
        0.0,
        "hand penetrates crate: {s:?}"
    );

    // Negative control: no clearance and palm point 2.5 cm behind the palm face => face 2.5 cm inside the crate.
    let bad =
        format!(r#"{{"id":"box","hand_offset":[-0.01,-0.05,0],"palm_clearance_cm":0,{base}}}"#);
    let out_bad = tmp.path().join("crate_bad.glb");
    clip_edit(&src, &out_bad, "Idle", "CrateBad", &bad, false);
    let sb = score(&out_bad, "CrateBad", pen);
    let depth = crate_penetration(&sb, 15, 40);
    assert!(
        depth > 1.5,
        "negative control: expected ~2.5 cm penetration, got {depth}: {sb:?}"
    );
}

#[test]
fn describe_schema() {
    let out = Command::new(bin())
        .args(["tool", "describe", "--op", "clip-edit", "--json"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let s = String::from_utf8_lossy(&out.stdout);
    for kw in [
        "\"reach_ik\"",
        "\"prop_to_hand\"",
        "\"palm_clearance_cm\"",
        "\"grip_pose\"",
        "\"verify_with_gate\"",
        "\"ik_weight\"",
        "\"elbow_swivel_deg\"",
        "\"blend_in_frames\"",
        "\"hold_frames\"",
        "\"blend_out_frames\"",
        "\"finger_overrides\"",
        "\"bake_to_clip\"",
        "\"auto_apply_safe\"",
    ] {
        assert!(s.contains(kw), "clip-edit schema missing {kw}");
    }
}

/// Raw gate on a clip: default thresholds (no jitter silencing).
fn gate_default(glb: &Path, clip: &str) -> Val {
    parse_result(&run_json(&format!(
        r#"{{"op":"score","model":"{}","clip":"{clip}","fps":{FPS},"output_mode":"gate","config":{{"floor_y":0.0}}}}"#,
        esc_path(glb)
    )))
}

/// Controls for the `verify_with_gate` filter: it must keep failures the edit owns and drop ones it doesn't.
#[test]
fn gate_filter_controls() {
    let tmp = TempDir::new("gate_filter");

    // (a) Unreachable goal (~1.25 m from the shoulder): the auto grip check must fail, the deficit is reported,
    // and the solver must not stretch bones to cheat.
    let far = write_fixture(&tmp, "far.glb", &fx_cup_at([0.35, 1.05, 1.40]));
    let out = tmp.path().join("far_reach.glb");
    let (res, _) = clip_edit(&far, &out, "Idle", "FarReach", &cup_reach(10, 20), true);
    let g = res.get("gate");
    eprintln!("unreachable gate: {g:?}");
    assert_eq!(g.get("status").as_str(), "FAIL", "{g:?}");
    assert!(
        g.get("failures")
            .as_arr_or_empty()
            .iter()
            .any(|f| f.get("metric").as_str().starts_with("grip_")),
        "expected a grip_* failure: {g:?}"
    );
    assert!(!has_failure(g, "bone_length_change_pct"), "{g:?}");
    let deficit = res.get("reach_report").as_arr()[0]
        .get("unreachable_deficit_cm")
        .as_f64();
    eprintln!("unreachable_deficit_cm = {deficit}");
    assert!(deficit > 0.0);

    // (b) Source clip with a problem the edit does not own (jitter): plain gate fails on it, the edit's gate passes.
    let cup = write_fixture(&tmp, "cup.glb", &fx_cup());
    let plain = gate_default(&cup, "Jerky");
    assert!(
        has_failure(&plain, "jitter_m_s2"),
        "fixture: Jerky must fail jitter by default: {plain:?}"
    );
    let out = tmp.path().join("jerky_reach.glb");
    let (res, _) = clip_edit(&cup, &out, "Jerky", "JerkyReach", &cup_reach(10, 20), true);
    let g = res.get("gate");
    eprintln!("jerky gate: {g:?}");
    assert_eq!(g.get("status").as_str(), "PASS", "{g:?}");
    assert!(!has_failure(g, "jitter_m_s2"), "{g:?}");
}

fn delta_edit(src: &Path, out: &Path, clip: &str, reach: &str, options: &str) -> Val {
    parse_result(&run_json(&format!(
        r#"{{"op":"clip-edit","model":"{}","source_clip":"Idle","clip":"{clip}","output":"{}","fps":{FPS},"reach_ik":[{reach}]{options}}}"#,
        esc_path(src),
        esc_path(out)
    )))
}
fn baked(out: &Path) -> Val {
    let bytes = fs::read(out.with_extension("reach_keys.json")).unwrap();
    Parser { b: &bytes, i: 0 }.val()
}
fn baked_q(data: &Val, bone: &str, frame: usize) -> [f64; 4] {
    let node = data.get("nodes").get(bone);
    let start = node.get("frames").as_arr()[0].as_f64() as usize;
    let row = node.get("rotation").as_arr()[frame - start].as_arr();
    [
        row[0].as_f64(),
        row[1].as_f64(),
        row[2].as_f64(),
        row[3].as_f64(),
    ]
}
fn qdot(a: [f64; 4], b: [f64; 4]) -> f64 {
    a.iter()
        .zip(b)
        .map(|(x, y)| x * y)
        .sum::<f64>()
        .abs()
        .min(1.)
}
fn qangle(a: [f64; 4], b: [f64; 4]) -> f64 {
    2. * qdot(a, b).acos()
}
fn midpoint(a: [f64; 4], mut b: [f64; 4]) -> [f64; 4] {
    let dot: f64 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    if dot < 0. {
        for x in &mut b {
            *x = -*x;
        }
    }
    let mut q = [0.; 4];
    for i in 0..4 {
        q[i] = a[i] + b[i];
    }
    let norm = q.iter().map(|x| x * x).sum::<f64>().sqrt();
    for x in &mut q {
        *x /= norm;
    }
    q
}
fn expect_job_error(job: &str) {
    let mut child = Command::new(bin())
        .args(["submit", "--standalone", "--json", "-"])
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
    assert!(!child.wait_with_output().unwrap().status.success());
}

#[test]
fn ik_weight_half_is_exact_midpoint() {
    let tmp = TempDir::new("weight_delta");
    let src = write_fixture(&tmp, "cup.glb", &fx_cup());
    let mut data = Vec::new();
    for (i, w) in [0., 0.5, 1.].iter().enumerate() {
        let out = tmp.path().join(format!("w{i}.glb"));
        let reach = cup_reach(10, 20).replace(
            "\"id\":\"cup\"",
            &format!("\"ik_weight\":{w},\"id\":\"cup\""),
        );
        let r = delta_edit(
            &src,
            &out,
            &format!("Weight{i}"),
            &reach,
            r#", "bake_to_clip":true"#,
        );
        if i == 2 {
            assert!(
                r.get("reach_report").as_arr()[0]
                    .get("max_error_cm")
                    .as_f64()
                    < 0.05
            );
        }
        data.push(baked(&out));
    }
    let mut changed = false;
    for bone in [
        "mixamorig:RightArm",
        "mixamorig:RightForeArm",
        "mixamorig:RightHand",
    ] {
        for f in 20..=40 {
            let a = baked_q(&data[0], bone, f);
            let b = baked_q(&data[1], bone, f);
            let c = baked_q(&data[2], bone, f);
            let total = qangle(a, c);
            changed |= total > 5f64.to_radians();
            assert!((qangle(a, b) - total / 2.).abs() < 1e-6);
            assert!((qangle(b, c) - total / 2.).abs() < 1e-6);
            assert!(qdot(b, midpoint(a, c)) > 1. - 1e-9);
        }
    }
    assert!(changed);
}

#[test]
fn duration_timing_matches_absolute_and_swivel() {
    let tmp = TempDir::new("duration_delta");
    let src = write_fixture(&tmp, "cup.glb", &fx_cup());
    let absolute = cup_reach(10, 20);
    let duration = absolute.replace(
        "\"contact_start\":20,\"contact_end\":40,\"release_end\":48",
        "\"blend_in_frames\":10,\"hold_frames\":20,\"blend_out_frames\":8",
    );
    let mut data = Vec::new();
    for (i, reach) in [absolute.as_str(), duration.as_str()].iter().enumerate() {
        let out = tmp.path().join(format!("timing{i}.glb"));
        let r = delta_edit(
            &src,
            &out,
            &format!("Timing{i}"),
            reach,
            r#", "bake_to_clip":true"#,
        );
        assert_eq!(
            r.get("reach_report").as_arr()[0]
                .get("frames")
                .as_arr()
                .iter()
                .map(Val::as_f64)
                .collect::<Vec<_>>(),
            vec![10., 20., 40., 48.]
        );
        data.push(baked(&out));
    }
    for bone in [
        "mixamorig:RightArm",
        "mixamorig:RightForeArm",
        "mixamorig:RightHand",
    ] {
        for f in 10..=48 {
            for (a, b) in baked_q(&data[0], bone, f)
                .iter()
                .zip(baked_q(&data[1], bone, f))
            {
                assert!((a - b).abs() <= 1e-12);
            }
        }
    }
    let invalid = duration.replace(
        "\"hold_frames\":20",
        "\"hold_frames\":20,\"contact_start\":20",
    );
    expect_job_error(&format!(
        r#"{{"op":"clip-edit","model":"{}","source_clip":"Idle","clip":"Invalid","output":"{}","fps":30,"reach_ik":[{invalid}]}}"#,
        esc_path(&src),
        esc_path(&tmp.path().join("invalid.glb"))
    ));
    let mut outputs = Vec::new();
    for deg in [0, 30] {
        let out = tmp.path().join(format!("swivel{deg}.glb"));
        let reach = absolute.replace(
            "\"id\":\"cup\"",
            &format!("\"id\":\"cup\",\"elbow_swivel_deg\":{deg}"),
        );
        let r = delta_edit(&src, &out, &format!("Swivel{deg}"), &reach, "");
        assert!(
            r.get("reach_report").as_arr()[0]
                .get("max_error_cm")
                .as_f64()
                < 0.05
        );
        outputs.push(out);
    }
    let frames: Vec<_> = (20..=40).collect();
    let names = [
        "mixamorig:RightArm",
        "mixamorig:RightForeArm",
        "mixamorig:RightHand",
    ];
    let one = sample(&outputs[0], "Swivel0", &names, &frames);
    let two = sample(&outputs[1], "Swivel30", &names, &frames);
    for (a, b) in one.iter().zip(two.iter()) {
        let projection = |r: &BTreeMap<String, V3>| {
            let axis = sub(r[names[2]], r[names[0]]);
            let v = sub(r[names[1]], r[names[0]]);
            let scale = dot(v, axis) / dot(axis, axis);
            [
                v[0] - scale * axis[0],
                v[1] - scale * axis[1],
                v[2] - scale * axis[2],
            ]
        };
        let x = projection(a);
        let y = projection(b);
        let ang = (dot(x, y) / (len(x) * len(y)))
            .clamp(-1., 1.)
            .acos()
            .to_degrees();
        assert!((ang - 30.).abs() < 0.5, "angle {ang}");
    }
}

#[test]
fn finger_override_beats_box_support_preset() {
    let tmp = TempDir::new("override_delta");
    let src = write_fixture(&tmp, "crate.glb", &fx_crate());
    let base = crate_reach_base();
    let mut data = Vec::new();
    for i in 0..2 {
        let out = tmp.path().join(format!("finger{i}.glb"));
        let over = if i == 1 {
            r#", "finger_overrides":[{"bone":"mixamorig:RightHandIndex1","rotation":[0.3420201433256687,0,0,0.9396926207859084]}]"#
        } else {
            ""
        };
        let reach = format!(
            r#"{{"id":"box","hand_offset":[0.01,-0.05,0],"palm_clearance_cm":1.5,{base}{over}}}"#
        );
        let r = delta_edit(
            &src,
            &out,
            &format!("Finger{i}"),
            &reach,
            r#", "bake_to_clip":true, "verify_with_gate":true"#,
        );
        assert_eq!(r.get("gate").get("status").as_str(), "PASS");
        data.push(baked(&out));
    }
    let q = [0.3420201433256687, 0., 0., 0.9396926207859084];
    for f in 15..=40 {
        assert!(qdot(baked_q(&data[1], "mixamorig:RightHandIndex1", f), q) > 1. - 1e-9);
        let middle = baked_q(&data[1], "mixamorig:RightHandMiddle1", f);
        assert!(qdot(middle, baked_q(&data[0], "mixamorig:RightHandMiddle1", f)) > 1. - 1e-9);
        assert!(qangle(middle, q) > 5f64.to_radians());
        assert!(qangle(baked_q(&data[0], "mixamorig:RightHandIndex1", f), q) > 5f64.to_radians());
    }
}

#[test]
fn auto_apply_safe_fixes_penetration_only_when_enabled() {
    let tmp = TempDir::new("auto_delta");
    let src = write_fixture(&tmp, "crate.glb", &fx_crate());
    let reach = format!(
        r#"{{"id":"box","hand_offset":[0.01,-0.05,0],"palm_clearance_cm":0,{}}}"#,
        crate_reach_base()
    );
    let bad = tmp.path().join("bad.glb");
    let res = delta_edit(&src, &bad, "Bad", &reach, r#", "verify_with_gate":true"#);
    assert_ne!(res.get("gate").get("status").as_str(), "PASS");
    assert!(!res.get("suggested_patches").as_arr().is_empty());
    assert_eq!(res.get("auto_corrections"), &Val::Null);
    assert!(crate_penetration(&score(&bad, "Bad", r#", "mesh_penetration":true"#), 0, 50) > 0.);
    let good = tmp.path().join("good.glb");
    let res = delta_edit(
        &src,
        &good,
        "Good",
        &reach,
        r#", "verify_with_gate":true,"auto_apply_safe":true"#,
    );
    eprintln!(
        "auto_apply_safe 51 frames: total_ms {:.1} (reach_solve_ms {:.2}), {} correction step(s)",
        res.get("total_ms").as_f64(),
        res.get("reach_solve_ms").as_f64(),
        res.get("auto_corrections").as_arr().len()
    );
    assert_eq!(res.get("gate").get("status").as_str(), "PASS");
    let steps = res.get("auto_corrections").as_arr();
    assert!((1..=3).contains(&steps.len()));
    assert!(
        steps.last().unwrap().get("entries").as_arr()[0]
            .get("palm_clearance_cm")
            .as_f64()
            <= 3.
    );
    assert_eq!(
        crate_penetration(&score(&good, "Good", r#", "mesh_penetration":true"#), 0, 50),
        0.
    );
    assert!(good.exists());
    assert!(
        !fs::read_dir(tmp.path()).unwrap().any(|x| x
            .unwrap()
            .file_name()
            .to_string_lossy()
            .contains(".auto"))
    );
    expect_job_error(&format!(
        r#"{{"op":"clip-edit","model":"{}","source_clip":"Idle","clip":"Invalid","output":"{}","fps":30,"reach_ik":[{reach}],"auto_apply_safe":true}}"#,
        esc_path(&src),
        esc_path(&tmp.path().join("invalid.glb"))
    ));
    // The pre-rename reach field `weight` must fail loudly instead of silently running at full weight.
    let stray = reach.replace("\"id\":\"box\"", "\"id\":\"box\",\"weight\":0.5");
    expect_job_error(&format!(
        r#"{{"op":"clip-edit","model":"{}","source_clip":"Idle","clip":"Stray","output":"{}","fps":30,"reach_ik":[{stray}]}}"#,
        esc_path(&src),
        esc_path(&tmp.path().join("stray.glb"))
    ));
    // A failure no micro step can fix (unreachable cup, no penetration) must not burn retries.
    let far = write_fixture(&tmp, "far.glb", &fx_cup_at([0.35, 1.05, 1.40]));
    let res = delta_edit(
        &far,
        &tmp.path().join("far_auto.glb"),
        "FarAuto",
        &cup_reach(10, 20),
        r#", "verify_with_gate":true,"auto_apply_safe":true"#,
    );
    assert_eq!(res.get("gate").get("status").as_str(), "FAIL", "{res:?}");
    assert!(
        res.get("auto_corrections").as_arr_or_empty().is_empty(),
        "{res:?}"
    );
    // Same edit as a batch step: temp attempts stay out of the published outputs.
    let root = tmp.path().join("batch_root");
    let job = format!(
        r#"{{"op":"batch","root_dir":"{}","actions":[{{"name":"crate","version":"v1","steps":[{{"id":"fix","op":"clip-edit","model":"{}","source_clip":"Idle","clip":"Batch","output":"batch_auto.glb","fps":30,"reach_ik":[{reach}],"verify_with_gate":true,"auto_apply_safe":true,"bake_to_clip":true}}]}}]}}"#,
        esc_path(&root),
        esc_path(&src)
    );
    let out = Command::new(bin())
        .args(["batch", "--standalone", "--json", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .and_then(|mut c| {
            c.stdin.take().unwrap().write_all(job.as_bytes()).unwrap();
            c.wait_with_output()
        })
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "batch failed: {stdout}
{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        stdout.contains(r#""status":"executed""#),
        "batch step: {stdout}"
    );
    let mut files = vec![];
    let mut dirs = vec![root];
    while let Some(d) = dirs.pop() {
        for e in fs::read_dir(d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                dirs.push(p)
            } else {
                files.push(p.file_name().unwrap().to_string_lossy().into_owned())
            }
        }
    }
    assert!(
        // batch renames the product to clip/<step id>.glb; the sidecar follows it.
        files.iter().any(|f| f == "fix.glb") && files.iter().any(|f| f == "fix.reach_keys.json"),
        "{files:?}"
    );
    assert!(
        !files.iter().any(|f| f.contains(".auto")),
        "temp attempts left behind: {files:?}"
    );
}
